//! settle_no (DESIGN.md 3.2): every path to NO. Never sold out; sold out exactly at the
//! deadline; sold out after the deadline and settled later; curve at 99.9% when the limit
//! ends. Boundaries: `settle` at the deadline plus 59 seconds refused (`TooEarly`), at plus
//! 60 accepted; `settle` at any time before, with both sides present and no sell-out,
//! refused. Cases the row does not name start with `extra_`.
//!
//! The rule under test (DESIGN 2.6 `settle`, line 4; 2.9): NO when there is no sell-out
//! before the deadline (`created_at` + the token's limit), the clock is at least the
//! deadline + 60, and no halt has been seen. Every token here is created after `setup()`,
//! so its limit is 7 days (`OUTCOME_SECONDS`). The sandbox's launchpad is never paused or
//! held in these tests, so the halt line never applies (checked before every NO).

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

// ---------------------------------------------------------------------------------------
// The scene every test starts from, and the checks of a settle
// ---------------------------------------------------------------------------------------

const BETTOR_START: u64 = 2 * SOL;
const WHALE_START: u64 = 200 * SOL;
const CRANK_START: u64 = SOL;
/// The three bets of the scene: A YES 0.2 SOL, B NO 0.15 SOL, C YES 0.05 SOL.
const A_YES: u64 = 200_000_000;
const B_NO: u64 = 150_000_000;
const C_YES: u64 = 50_000_000;
const YES_POOL: u64 = A_YES + C_YES;
const NO_POOL: u64 = B_NO;
/// What B is paid when NO wins: 0.15 + floor(0.15 x 0.25 / 0.15) = 0.4 SOL.
const B_PAYOUT_ON_NO: u64 = 400_000_000;

/// A fresh token (no purchase yet) and a two-sided market on it.
struct Scene {
    env: Env,
    mint: Address,
    /// The curve's `created_at`.
    t0: i64,
    a: Keypair,
    b: Keypair,
    c: Keypair,
    /// Holds enough SOL to buy the whole curve.
    whale: Keypair,
    /// Sends `observe` and `settle`.
    crank: Keypair,
    /// What A paid for the market account (max(rent of 112 bytes, MARKET_RESERVE)).
    market_cost: u64,
}

impl Scene {
    /// The end of the token's limit: `created_at` + 7 days (a new token).
    fn deadline(&self) -> i64 {
        self.t0 + outcome_seconds(self.t0)
    }
}

/// Creates a token now and places the three bets `bet_at`, `bet_at + 1` and `bet_at + 2`
/// seconds after its creation, each checked to the lamport by `bet_ok`.
fn two_sided(bet_at: i64) -> Scene {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    assert_eq!(outcome_seconds(t0), OUTCOME_SECONDS, "a token created after setup() has the 7-day limit");
    let a = wallet(&mut env, BETTOR_START);
    let b = wallet(&mut env, BETTOR_START);
    let c = wallet(&mut env, BETTOR_START);
    let whale = wallet(&mut env, WHALE_START);
    let crank = wallet(&mut env, CRANK_START);
    let market_cost = market_creation_cost(&env);

    warp_to(&mut env, t0 + bet_at);
    bet_ok(&mut env, &a, &mint, YES, A_YES);
    warp_by(&mut env, 1);
    bet_ok(&mut env, &b, &mint, NO, B_NO);
    warp_by(&mut env, 1);
    bet_ok(&mut env, &c, &mint, YES, C_YES);

    let m = market(&env, &mint);
    assert_eq!(
        m,
        MarketAccount {
            discriminator: MARKET_DISCRIMINATOR,
            mint,
            created_at: t0,
            yes_pool: YES_POOL,
            no_pool: NO_POOL,
            paid_out: 0,
            settled_at: 0,
            state: STATE_OPEN,
            bump: market_bump(&mint),
            half_sold_seen: 0,
            halt_seen: 0,
            reserved: [0; 28],
        }
    );
    assert_eq!(balance(&env, &market_address(&mint)), market_cost + YES_POOL + NO_POOL);
    assert_eq!(curve_fields(&env, &mint).completed_at, 0);
    Scene { env, mint, t0, a, b, c, whale, crank, market_cost }
}

/// Lamports, owner and data of an account (None when it does not exist).
fn raw(env: &Env, address: &Address) -> Option<(u64, Address, Vec<u8>)> {
    env.svm.get_account(address).map(|a| (a.lamports, a.owner, a.data))
}

/// The one `MarketSettled` event of a transaction (DESIGN 2.12).
fn settled_event(tx: &TxOk) -> Vec<u8> {
    let discriminator = anchor_event_discriminator("MarketSettled");
    let events: Vec<Vec<u8>> = dumfun::log_events(tx)
        .into_iter()
        .filter(|e| e.len() >= 8 && e[..8] == discriminator)
        .collect();
    assert_eq!(events.len(), 1, "exactly one MarketSettled event\n{:#?}", tx.logs);
    events.into_iter().next().unwrap()
}

/// `settle` sent alone by `payer` must succeed with `state`. Checks: the market changed in
/// `state` and `settled_at` (= the clock) and in nothing else; its lamports, every
/// position, the curve and the launchpad's settings are unchanged; the payer paid only the
/// network fee; `MarketSettled` carries the market, the mint, the state, both pools, the
/// curve's `completed_at` and the time.
fn settle_ok(env: &mut Env, payer: &Keypair, mint: &Address, state: u8, bettors: &[&Keypair]) -> TxOk {
    let before = market(env, mint);
    assert_eq!((before.state, before.settled_at), (STATE_OPEN, 0), "the market is open");
    let market_lamports = balance(env, &market_address(mint));
    let positions: Vec<(Address, PositionAccount, u64)> = bettors
        .iter()
        .map(|k| {
            let me = k.pubkey();
            (me, position(env, mint, &me), balance(env, &position_of(mint, &me)))
        })
        .collect();
    let curve_before = raw(env, &curve_address(mint));
    let config_before = raw(env, &LAUNCHPAD_CONFIG);
    let payer_before = balance(env, &payer.pubkey());

    let tx = settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));

    let t = now(env);
    assert_eq!(
        market(env, mint),
        MarketAccount { state, settled_at: t, ..before.clone() },
        "settle writes the state and settled_at and nothing else"
    );
    assert_eq!(balance(env, &market_address(mint)), market_lamports, "settle moves no SOL");
    for (owner, p, lamports) in &positions {
        assert_eq!(&position(env, mint, owner), p, "settle does not touch a position");
        assert_eq!(balance(env, &position_of(mint, owner)), *lamports);
    }
    assert_eq!(raw(env, &curve_address(mint)), curve_before, "settle does not write the curve");
    assert_eq!(raw(env, &LAUNCHPAD_CONFIG), config_before, "nor the launchpad's settings");
    assert_eq!(balance(env, &payer.pubkey()), payer_before - tx.fee, "the settler pays only the fee");

    let ev = settled_event(&tx);
    assert_eq!(ev.len(), 8 + 32 + 32 + 1 + 8 + 8 + 8 + 8, "MarketSettled is 105 bytes");
    assert_eq!(read_address(&ev, 8), market_address(mint), "event: market");
    assert_eq!(read_address(&ev, 40), *mint, "event: mint");
    assert_eq!(ev[72], state, "event: state");
    assert_eq!(read_u64(&ev, 73), before.yes_pool, "event: yes_pool");
    assert_eq!(read_u64(&ev, 81), before.no_pool, "event: no_pool");
    assert_eq!(read_u64(&ev, 89) as i64, curve_fields(env, mint).completed_at, "event: completed_at");
    assert_eq!(read_u64(&ev, 97) as i64, t, "event: timestamp");
    tx
}

/// `settle` must fail with `code` from this program, and the market and the curve must be
/// exactly as before.
fn settle_refused(env: &mut Env, payer: &Keypair, mint: &Address, code: u32) -> TxErr {
    let market_before = raw(env, &market_address(mint));
    let curve_before = raw(env, &curve_address(mint));
    let e = gm_fails_with(settle(env, payer, mint), code);
    assert_eq!(raw(env, &market_address(mint)), market_before, "a refused settle changes nothing");
    assert_eq!(raw(env, &curve_address(mint)), curve_before);
    e
}

/// The launchpad shows no halt for this token: the NO line, not the halt line, decides.
fn assert_no_halt(s: &Scene) {
    assert!(!config_fields(&s.env).shows_halt(s.t0), "the settings show no halt");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0);
}

/// The curve of the scene is sold out at the current time: `completed_at` = now.
fn sell_out_now(s: &mut Scene) -> i64 {
    let when = now(&s.env);
    sell_out(&mut s.env, &s.whale, &s.mint);
    let c = curve_fields(&s.env, &s.mint);
    assert_eq!((c.real_token_reserves, c.completed_at), (0, when));
    when
}

/// settle refused (TooEarly) at deadline + 59, then NO at deadline + 60.
fn too_early_at_59_then_no_at_60(s: &mut Scene) -> TxOk {
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS - 1);
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    assert_no_halt(s);
    let bettors = [&s.a, &s.b, &s.c];
    let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.settled_at), (STATE_NO_WON, deadline + 60));
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out), (YES_POOL, NO_POOL, 0));
    tx
}

// ---------------------------------------------------------------------------------------
// The cases of the row
// ---------------------------------------------------------------------------------------

/// The token trades (a purchase at hour 1, a sale back at hour 2) but never sells out.
/// At the deadline + 60 seconds: NO. Then every bettor claims: B 0.4 SOL, A and C 0.
#[test]
fn never_sold_out_is_no() {
    let mut s = two_sided(60);
    let buyer = wallet(&mut s.env, 50 * SOL);
    warp_to(&mut s.env, s.t0 + 3_600);
    let bought = buy_sol(&mut s.env, &buyer, &s.mint, 5 * SOL);
    warp_to(&mut s.env, s.t0 + 7_200);
    sell_tokens(&mut s.env, &buyer, &s.mint, bought.quote.tokens_out / 2);

    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, 0, "never sold out");
    assert_no_halt(&s);
    let bettors = [&s.a, &s.b, &s.c];
    let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
    assert_eq!(read_u64(&settled_event(&tx), 89), 0, "event: completed_at 0");
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.settled_at, m.paid_out), (STATE_NO_WON, s.deadline() + 60, 0));

    // extra: the NO pays to the lamport (claim_ok checks each against DESIGN 2.6).
    let (pa, _) = claim_ok(&mut s.env, &s.a, &s.mint);
    let (pb, _) = claim_ok(&mut s.env, &s.b, &s.mint);
    let (pc, _) = claim_ok(&mut s.env, &s.c, &s.mint);
    assert_eq!((pa, pb, pc), (0, B_PAYOUT_ON_NO, 0));
    assert_eq!(market(&s.env, &s.mint).paid_out, YES_POOL + NO_POOL);
    assert_eq!(balance(&s.env, &market_address(&s.mint)), s.market_cost);
}

/// The sell-out at exactly the deadline (created_at + 7 days): `completed_at` is not below
/// the deadline, so it is NO. (The other side, a sell-out one second before the deadline,
/// is YES: settle_yes.) In the second of the sell-out and up to the deadline + 59 settle is
/// refused; at the deadline + 60 it records NO.
#[test]
fn sold_out_exactly_at_the_deadline_is_no() {
    let mut s = two_sided(60);
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline);
    let completed_at = sell_out_now(&mut s);
    assert_eq!(completed_at, s.t0 + OUTCOME_SECONDS);

    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);
    let tx = too_early_at_59_then_no_at_60(&mut s);
    assert_eq!(read_u64(&settled_event(&tx), 89) as i64, deadline, "event: completed_at");
}

/// Sold out an hour after the deadline, settled an hour after that: NO.
#[test]
fn sold_out_after_the_deadline_and_settled_later_is_no() {
    let mut s = two_sided(60);
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + 3_600);
    let completed_at = sell_out_now(&mut s);
    assert!(completed_at > deadline);

    warp_to(&mut s.env, deadline + 7_200);
    assert_no_halt(&s);
    let bettors = [&s.a, &s.b, &s.c];
    let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
    assert_eq!(read_u64(&settled_event(&tx), 89) as i64, completed_at);
    assert_eq!(market(&s.env, &s.mint).settled_at, deadline + 7_200);
}

/// At hour 1 a purchase takes the curve to 99.9% sold: as close to 0.1% of the curve
/// (793,100 tokens) left as a real purchase gets. Nothing more happens; when the limit
/// ends the curve is still not sold out. Settle refused at + 59 seconds, NO at + 60.
#[test]
fn curve_at_99_9_percent_when_the_limit_ends_is_no() {
    let mut s = two_sided(60);
    let target = dumfun::CURVE_SUPPLY / 1_000;
    assert_eq!(target, 793_100_000_000);
    warp_to(&mut s.env, s.t0 + 3_600);
    let whale = s.whale.insecure_clone();
    buy_until_left(&mut s.env, &whale, &s.mint, target).expect("a purchase that leaves 0.1%");
    let left = curve_fields(&s.env, &s.mint).real_token_reserves;
    assert!(left >= target && left - target < 1_000_000, "{left} base units left, aimed at {target}");
    println!("curve at 99.9%: {left} base units left ({} above 0.1%)", left - target);

    let deadline = s.deadline();
    warp_to(&mut s.env, deadline);
    let c = curve_fields(&s.env, &s.mint);
    assert_eq!((c.real_token_reserves, c.completed_at), (left, 0), "not sold out when the limit ends");
    too_early_at_59_then_no_at_60(&mut s);
}

/// The grace boundary to the second: settle at the deadline + 59 refused (TooEarly), at
/// the deadline + 60 accepted with NO.
#[test]
fn settle_at_the_deadline_plus_59_seconds_refused_plus_60_accepted() {
    let mut s = two_sided(60);
    too_early_at_59_then_no_at_60(&mut s);
}

/// Both sides present and no sell-out: settle is refused (TooEarly) at every moment before
/// the deadline + 60 seconds: right after the bets, around the end of betting, when the old
/// 24-hour limit plus its grace minute would have ended, mid-way, around the deadline and in
/// the grace minute. Each refusal changes nothing; then NO.
#[test]
fn settle_at_any_time_before_with_both_sides_and_no_sell_out_refused() {
    let mut s = two_sided(60);
    let t0 = s.t0;
    let deadline = s.deadline();
    let moments = [
        t0 + 62,
        t0 + 63,
        t0 + 3_600,
        t0 + BETTING_SECONDS - 1,
        t0 + BETTING_SECONDS,
        t0 + BETTING_SECONDS + 1,
        t0 + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS,
        t0 + OUTCOME_SECONDS / 2,
        deadline - 1,
        deadline,
        deadline + 1,
        deadline + 30,
        deadline + SETTLE_GRACE_SECONDS - 1,
    ];
    let other = wallet(&mut s.env, SOL);
    for (i, when) in moments.into_iter().enumerate() {
        warp_to(&mut s.env, when);
        // Alternate senders: the crank and a stranger get the same answer.
        let payer = if i % 2 == 0 { s.crank.insecure_clone() } else { other.insecure_clone() };
        settle_refused(&mut s.env, &payer, &s.mint, gm_err::TOO_EARLY);
    }
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.settled_at), (STATE_OPEN, 0));
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    assert_no_halt(&s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// A sell-out one second after the deadline is NO as well.
#[test]
fn extra_sold_out_one_second_after_the_deadline_is_no() {
    let mut s = two_sided(60);
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + 1);
    sell_out_now(&mut s);
    too_early_at_59_then_no_at_60(&mut s);
}

/// NO is recorded at + 60 seconds; the curve sells out one second later. Nothing can turn
/// the NO: a second settle is refused (MarketNotOpen) and the market stays as it was; B
/// is paid as a NO winner.
#[test]
fn extra_sell_out_after_no_is_recorded_changes_nothing() {
    let mut s = two_sided(60);
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    assert_no_halt(&s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
    let settled = market(&s.env, &s.mint);

    warp_by(&mut s.env, 1);
    sell_out_now(&mut s);
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::MARKET_NOT_OPEN);
    assert_eq!(market(&s.env, &s.mint), settled);
    let (pb, _) = claim_ok(&mut s.env, &s.b, &s.mint);
    assert_eq!(pb, B_PAYOUT_ON_NO);
}

/// The curve passes half at hour 1 and `half_sold_seen` is marked. That closes betting but
/// does not let a two-sided market settle early: refused at once and at + 59 seconds;
/// NO at + 60.
#[test]
fn extra_half_sold_mark_does_not_allow_an_early_settle() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 3_600);
    let whale = s.whale.insecure_clone();
    buy_until_below(&mut s.env, &whale, &s.mint, MIN_TOKENS_LEFT);
    observe(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(&s.env, &s.mint).half_sold_seen, 1);

    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);
    too_early_at_59_then_no_at_60(&mut s);
    assert_eq!(market(&s.env, &s.mint).half_sold_seen, 1);
}

/// Nobody settles for 30 days and the curve never sells out: NO, with `settled_at` = the
/// moment of the settle.
#[test]
fn extra_no_settled_30_days_late() {
    let mut s = two_sided(60);
    let when = s.t0 + 30 * 86_400;
    warp_to(&mut s.env, when);
    assert_no_halt(&s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_NO_WON, &bettors);
    assert_eq!(market(&s.env, &s.mint).settled_at, when);
}

/// Only a 7-day token passes this: with no sell-out, a NO cannot be recorded when the old
/// 24-hour limit plus its 60 seconds would have ended (`TooEarly`), nor at 7 days plus 59
/// seconds; it is recorded at 7 days plus 60 seconds.
#[test]
fn extra_no_for_a_seven_day_token_refused_at_24_hours_plus_60_and_7_days_plus_59_recorded_at_plus_60() {
    let mut s = two_sided(60);
    assert!(s.t0 >= OLD_LIMIT_BEFORE, "a new token");
    assert_eq!(s.deadline(), s.t0 + 604_800, "its deadline is 7 days after creation");

    warp_to(&mut s.env, s.t0 + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_no_halt(&s);
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);
    // Refused at 7 days + 59 seconds, NO at 7 days + 60 seconds.
    too_early_at_59_then_no_at_60(&mut s);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + 604_800 + 60);
}
