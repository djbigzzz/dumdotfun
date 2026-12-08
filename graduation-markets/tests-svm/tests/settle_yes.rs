//! settle_yes (DESIGN.md 3.2): every path to YES. Sell-out in the first minute, settled in
//! the same transaction as the completing purchase; sell-out one second before the deadline;
//! settled only after 30 days; settled after `migrate`; the curve re-opened by a sale after
//! seven days and settled then (`completed_at` unchanged); a halt mark followed by a
//! sell-out in time: YES stands; a one-hour pause at hour 1 and a sell-out at hour 5: YES;
//! a second `settle` refused. Cases the row does not name start with `extra_`.
//!
//! The rule under test (DESIGN 2.6 `settle`, line 2; 2.9): YES when `completed_at` is not 0
//! and `completed_at` < the deadline (`created_at` + the token's limit). Every token here is
//! created after `setup()`, so its limit is 7 days (`OUTCOME_SECONDS`). The YES line comes
//! before the halt line, so a halt never cancels a YES. `settle` moves no SOL and writes
//! only `state` and `settled_at`.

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
/// Tokens sold back to re-open a sold-out curve (1,000 tokens).
const SPECK: u64 = 1_000_000_000;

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
    /// Sends `observe`, `settle` and `migrate`.
    crank: Keypair,
    /// What A paid for the market account (max(rent of 112 bytes, MARKET_RESERVE)).
    market_cost: u64,
}

impl Scene {
    /// The end of the token's limit: `created_at` + 7 days (a new token).
    fn deadline(&self) -> i64 {
        self.t0 + outcome_seconds(self.t0)
    }

    fn bettors(&self) -> [&Keypair; 3] {
        [&self.a, &self.b, &self.c]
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

/// What a `settle` must leave untouched, taken just before it.
struct Snapshot {
    market: MarketAccount,
    market_lamports: u64,
    /// (owner, position, position lamports) of every bettor.
    positions: Vec<(Address, PositionAccount, u64)>,
    config: Option<(u64, Address, Vec<u8>)>,
}

fn snapshot(env: &Env, mint: &Address, bettors: &[&Keypair]) -> Snapshot {
    let market = market(env, mint);
    assert_eq!((market.state, market.settled_at), (STATE_OPEN, 0), "the market is open");
    Snapshot {
        market,
        market_lamports: balance(env, &market_address(mint)),
        positions: bettors
            .iter()
            .map(|k| {
                let me = k.pubkey();
                (me, position(env, mint, &me), balance(env, &position_of(mint, &me)))
            })
            .collect(),
        config: raw(env, &LAUNCHPAD_CONFIG),
    }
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

/// After a successful settle in `tx`: the market changed in `state` (to `state`) and
/// `settled_at` (to the clock) and in nothing else; its lamports, every position and the
/// launchpad's settings are unchanged; `MarketSettled` carries the market, the mint, the
/// state, both pools, the curve's `completed_at` and the time.
fn assert_settled(env: &Env, mint: &Address, before: &Snapshot, tx: &TxOk, state: u8) {
    let t = now(env);
    let after = market(env, mint);
    assert_eq!(
        after,
        MarketAccount { state, settled_at: t, ..before.market.clone() },
        "settle writes the state and settled_at and nothing else"
    );
    assert_eq!(balance(env, &market_address(mint)), before.market_lamports, "settle moves no SOL");
    for (owner, p, lamports) in &before.positions {
        assert_eq!(&position(env, mint, owner), p, "settle does not touch a position");
        assert_eq!(balance(env, &position_of(mint, owner)), *lamports);
    }
    assert_eq!(raw(env, &LAUNCHPAD_CONFIG), before.config, "the launchpad's settings are untouched");

    let ev = settled_event(tx);
    assert_eq!(ev.len(), 8 + 32 + 32 + 1 + 8 + 8 + 8 + 8, "MarketSettled is 105 bytes");
    assert_eq!(read_address(&ev, 8), market_address(mint), "event: market");
    assert_eq!(read_address(&ev, 40), *mint, "event: mint");
    assert_eq!(ev[72], state, "event: state");
    assert_eq!(read_u64(&ev, 73), before.market.yes_pool, "event: yes_pool");
    assert_eq!(read_u64(&ev, 81), before.market.no_pool, "event: no_pool");
    assert_eq!(read_u64(&ev, 89) as i64, curve_fields(env, mint).completed_at, "event: completed_at");
    assert_eq!(read_u64(&ev, 97) as i64, t, "event: timestamp");
}

/// `settle` sent alone by `payer` must succeed with `state`. Also checks that the payer
/// paid only the network fee and that the curve account is untouched.
fn settle_ok(env: &mut Env, payer: &Keypair, mint: &Address, state: u8, bettors: &[&Keypair]) -> TxOk {
    let before = snapshot(env, mint, bettors);
    let curve_before = raw(env, &curve_address(mint));
    let payer_before = balance(env, &payer.pubkey());
    let tx = settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_settled(env, mint, &before, &tx, state);
    assert_eq!(raw(env, &curve_address(mint)), curve_before, "settle does not write the curve");
    assert_eq!(balance(env, &payer.pubkey()), payer_before - tx.fee, "the settler pays only the fee");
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

/// The smallest purchase budget that sells the curve out right now (the launchpad's own
/// quote), for building the completing purchase into a transaction by hand.
fn sell_out_budget(env: &Env, mint: &Address) -> (u64, dumfun::curve::BuyQuote) {
    let completes = |b: u64| matches!(quote_buy_now(env, mint, b), Ok(q) if q.completes);
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    assert!(completes(hi), "1,000 SOL sells any curve out");
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if completes(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    (hi, quote_buy_now(env, mint, hi).unwrap())
}

/// The curve of the scene is sold out at the current time: `completed_at` = now.
fn sell_out_now(s: &mut Scene) -> i64 {
    let when = now(&s.env);
    sell_out(&mut s.env, &s.whale, &s.mint);
    let c = curve_fields(&s.env, &s.mint);
    assert_eq!((c.real_token_reserves, c.completed_at), (0, when));
    when
}

// ---------------------------------------------------------------------------------------
// The cases of the row
// ---------------------------------------------------------------------------------------

/// Bets in the first seconds, then at second 30 ONE transaction: the purchase that sells
/// the curve out, then `settle`. YES is recorded in that transaction, with
/// `settled_at` = `completed_at` = created_at + 30.
#[test]
fn sell_out_in_first_minute_settled_in_same_transaction_as_completing_purchase() {
    let mut s = two_sided(5);
    warp_to(&mut s.env, s.t0 + 30);
    let (budget, q) = sell_out_budget(&s.env, &s.mint);
    assert!(q.completes);
    let whale = s.whale.pubkey();
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(ixs_buy(&whale, &s.mint, budget, q.tokens_out));
    ixs.push(ix_settle(&s.mint));

    let before = snapshot(&s.env, &s.mint, &s.bettors());
    let whale_before = balance(&s.env, &whale);
    let ata_rent = rent_for(&s.env, TOKEN_ACCOUNT_LEN);
    let tx = send(&mut s.env, &ixs, &s.whale, &[])
        .unwrap_or_else(|e| panic!("purchase + settle failed:\n{e:?}"));

    // The purchase: the curve sold out at second 30, the whale paid exactly the quote.
    let c = curve_fields(&s.env, &s.mint);
    assert_eq!((c.real_token_reserves, c.completed_at), (0, s.t0 + 30));
    assert!(c.completed_at < s.t0 + 60, "sold out in the first minute");
    assert_eq!(tokens_of(&s.env, &whale, &s.mint), q.tokens_out);
    assert_eq!(
        whale_before - balance(&s.env, &whale),
        q.sol_to_curve + q.fee + ata_rent + tx.fee,
        "the whale paid the purchase, its token account and the fee, and nothing for settle"
    );
    // The settle in the same transaction: YES.
    assert_settled(&s.env, &s.mint, &before, &tx, STATE_YES_WON);
    let m = market(&s.env, &s.mint);
    assert_eq!(m.settled_at, c.completed_at, "settled in the same second as the sell-out");
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out, m.half_sold_seen, m.halt_seen), (YES_POOL, NO_POOL, 0, 0, 0));
    assert_eq!(balance(&s.env, &market_address(&s.mint)), s.market_cost + YES_POOL + NO_POOL);
}

/// The sell-out one second before the deadline (created_at + 7 days - 1): YES. (The other
/// side of this boundary, a sell-out at exactly the deadline, is NO: settle_no.) A second
/// before the sell-out, settle is still refused.
#[test]
fn sell_out_one_second_before_the_deadline_is_yes() {
    let mut s = two_sided(60);
    let deadline = s.deadline();

    warp_to(&mut s.env, deadline - 2);
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);

    warp_to(&mut s.env, deadline - 1);
    let completed_at = sell_out_now(&mut s);
    assert_eq!(completed_at, s.t0 + OUTCOME_SECONDS - 1);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.settled_at), (STATE_YES_WON, deadline - 1));
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out), (YES_POOL, NO_POOL, 0));
}

/// Sold out at hour 2, nobody settles for 30 days: the result is the same YES. Then every
/// bettor claims: A 0.2 + 0.2 x 0.15 / 0.25 = 0.32 SOL, C 0.05 + 0.03 = 0.08 SOL, B 0.
#[test]
fn sell_out_settled_only_after_30_days_is_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    let completed_at = sell_out_now(&mut s);

    let settle_time = s.t0 + 30 * 86_400;
    warp_to(&mut s.env, settle_time);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.settled_at), (STATE_YES_WON, settle_time));
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, completed_at, "completed_at never moves");

    // extra: the YES pays to the lamport (claim_ok checks each against DESIGN 2.6).
    let (pa, _) = claim_ok(&mut s.env, &s.a, &s.mint);
    let (pb, _) = claim_ok(&mut s.env, &s.b, &s.mint);
    let (pc, _) = claim_ok(&mut s.env, &s.c, &s.mint);
    assert_eq!((pa, pb, pc), (320_000_000, 0, 80_000_000));
    let m = market(&s.env, &s.mint);
    assert_eq!(m.paid_out, YES_POOL + NO_POOL, "these stakes divide exactly: no dust");
    assert_eq!(balance(&s.env, &market_address(&s.mint)), s.market_cost);
}

/// Sold out at hour 2, the crank migrates the token to real Raydium, the pool trades, and
/// only then is the market settled: YES.
#[test]
fn sell_out_settled_after_migrate_is_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    let completed_at = sell_out_now(&mut s);

    warp_by(&mut s.env, 5);
    migrate_to_raydium(&mut s.env, &s.crank, &s.mint);
    warp_by(&mut s.env, 1);
    let whale_tokens = tokens_of(&s.env, &s.whale.pubkey(), &s.mint);
    pool_sell(&mut s.env, &s.whale, &s.mint, whale_tokens / 10);
    warp_by(&mut s.env, 60);

    let state = dumfun::curve_state(&s.env.svm, &s.mint);
    assert!(state.migrated && state.complete);
    assert_eq!(state.completed_at, completed_at, "migrate leaves completed_at as it is");
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    assert_eq!(market(&s.env, &s.mint).settled_at, completed_at + 5 + 1 + 60);
}

/// Sold out at hour 2 and never migrated. The launchpad re-opens a sold-out curve to sales
/// at `completed_at` + 604,800 (launchpad DESIGN 5.4): one second earlier a sale is refused
/// (CurveComplete), at that second it is accepted. The curve is then no longer complete,
/// `completed_at` is unchanged, and settle then gives YES.
#[test]
fn curve_reopened_by_sale_after_seven_days_settled_then_is_yes_with_completed_at_unchanged() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    let completed_at = sell_out_now(&mut s);
    let reopen_at = completed_at + dumfun::REOPEN_DELAY_SECONDS;

    warp_to(&mut s.env, reopen_at - 1);
    fails_with(
        dumfun::sell(&mut s.env.svm, &s.whale, &s.mint, SPECK, 0),
        dumfun::err::CURVE_COMPLETE,
    );
    assert!(dumfun::curve_state(&s.env.svm, &s.mint).complete, "one second early: still sold out");

    warp_to(&mut s.env, reopen_at);
    sell_tokens(&mut s.env, &s.whale, &s.mint, SPECK);
    let state = dumfun::curve_state(&s.env.svm, &s.mint);
    assert!(!state.complete && !state.migrated, "the sale re-opened the curve");
    assert_eq!(state.real_token_reserves, SPECK);
    assert_eq!(state.completed_at, completed_at, "a re-opening sale leaves completed_at as it is");

    let bettors = [&s.a, &s.b, &s.c];
    let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    assert_eq!(read_u64(&settled_event(&tx), 89) as i64, completed_at);
    assert_eq!(market(&s.env, &s.mint).settled_at, reopen_at);
}

/// A halt is shown to the program and marked (`halt_seen` = 1): the guardian holds
/// graduations at hour 1 and the crank observes. While the hold lasts the sell-out is
/// refused; the admin releases the hold at hour 2 and the curve sells out at hour 3. YES
/// stands although `halt_seen` is 1 (line 2 comes before the halt line).
#[test]
fn halt_mark_followed_by_sell_out_in_time_yes_stands() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 3_600);
    let hold_until = hold_by_guardian(&mut s.env);
    assert_eq!(hold_until, s.t0 + 3_600 + dumfun::GRADUATION_HOLD_SECONDS);
    observe(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    let m = market(&s.env, &s.mint);
    assert_eq!((m.halt_seen, m.half_sold_seen, m.state), (1, 0, STATE_OPEN));

    // During the hold the purchase that would sell the curve out is refused.
    warp_by(&mut s.env, 60);
    let (budget, q) = sell_out_budget(&s.env, &s.mint);
    fails_with(
        send(&mut s.env, &ixs_buy(&s.whale.pubkey(), &s.mint, budget, q.tokens_out), &s.whale, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );

    warp_to(&mut s.env, s.t0 + 7_200);
    release_hold(&mut s.env);
    assert!(!config_fields(&s.env).shows_halt(s.t0), "after the release the settings show no halt");
    // Before the sell-out the marked two-sided market cannot be settled yet.
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);

    warp_to(&mut s.env, s.t0 + 10_800);
    sell_out_now(&mut s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.halt_seen, m.settled_at), (STATE_YES_WON, 1, s.t0 + 10_800));
}

/// The admin pauses the launchpad at hour 1 and lifts the pause at once, so trading
/// resumes at hour 2 (a one-hour pause). The curve sells out at hour 5. The settings still
/// show the halt (`paused_at` >= `created_at`) when settle is sent: YES all the same.
#[test]
fn one_hour_pause_at_hour_1_and_sell_out_at_hour_5_is_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    let resume_at = schedule_unpause(&mut s.env);
    assert_eq!(resume_at, s.t0 + 3_600 + dumfun::UNPAUSE_DELAY_SECONDS);
    assert_eq!(resume_at, s.t0 + 7_200);

    // The pause is real: half an hour in, a purchase is refused.
    warp_to(&mut s.env, s.t0 + 5_400);
    fails_with(
        send(&mut s.env, &ixs_buy(&s.whale.pubkey(), &s.mint, SOL, 0), &s.whale, &[]),
        dumfun::err::PAUSED,
    );

    warp_to(&mut s.env, s.t0 + 18_000);
    let completed_at = sell_out_now(&mut s);
    assert_eq!(completed_at, s.t0 + 18_000);
    let cfg = config_fields(&s.env);
    assert_eq!(cfg.paused_at, s.t0 + 3_600);
    assert!(cfg.shows_halt(s.t0), "the settings show the pause");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0);

    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + 18_000);
}

/// After a YES, a second settle is refused with MarketNotOpen, at once and after the
/// deadline and the grace; nothing changes.
#[test]
fn second_settle_refused() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    sell_out_now(&mut s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    let settled = market(&s.env, &s.mint);

    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::MARKET_NOT_OPEN);
    let other = wallet(&mut s.env, SOL);
    settle_refused(&mut s.env, &other, &s.mint, gm_err::MARKET_NOT_OPEN);
    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::MARKET_NOT_OPEN);
    assert_eq!(market(&s.env, &s.mint), settled, "the YES and its settled_at stay");
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// The same two instructions in the other order: `settle` first, then the purchase that
/// sells the curve out. The settle sees no sell-out (TooEarly) and the whole transaction
/// fails: no purchase, no settle.
#[test]
fn extra_settle_before_the_completing_purchase_in_one_transaction_is_refused() {
    let mut s = two_sided(5);
    warp_to(&mut s.env, s.t0 + 30);
    let (budget, q) = sell_out_budget(&s.env, &s.mint);
    let whale = s.whale.pubkey();
    let mut ixs = vec![ix_compute_unit_limit(1_000_000), ix_settle(&s.mint)];
    ixs.extend(ixs_buy(&whale, &s.mint, budget, q.tokens_out));
    let market_before = raw(&s.env, &market_address(&s.mint));
    let curve_before = raw(&s.env, &curve_address(&s.mint));

    gm_fails_with(send(&mut s.env, &ixs, &s.whale, &[]), gm_err::TOO_EARLY);
    assert_eq!(raw(&s.env, &market_address(&s.mint)), market_before);
    assert_eq!(raw(&s.env, &curve_address(&s.mint)), curve_before, "the purchase was undone too");
    assert_eq!(tokens_of(&s.env, &whale, &s.mint), 0);
}

/// The same as the case above with a pause instead of a hold: pause at hour 1, observe
/// (`halt_seen` = 1), the pause lifted (trading resumes at hour 2), sell-out at hour 3: YES.
#[test]
fn extra_pause_marked_then_lifted_then_sell_out_is_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    observe(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
    unpause_and_wait(&mut s.env);
    assert_eq!(now(&s.env), s.t0 + 7_200);

    warp_to(&mut s.env, s.t0 + 10_800);
    sell_out_now(&mut s);
    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
}

/// Sold out at hour 2; then the guardian holds graduations and the admin pauses the
/// launchpad, both still in force when settle is sent: YES. A halt never cancels a YES,
/// and settle is not a launchpad instruction, so a pause does not stop it.
#[test]
fn extra_yes_settled_while_a_pause_and_a_hold_are_in_force() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    sell_out_now(&mut s);
    warp_by(&mut s.env, 10);
    hold_by_guardian(&mut s.env);
    pause(&mut s.env);
    warp_by(&mut s.env, 10);
    let cfg = dumfun::config(&s.env.svm);
    assert!(cfg.is_paused(now(&s.env)) && cfg.graduation_hold_until > now(&s.env));
    assert!(config_fields(&s.env).shows_halt(s.t0));

    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
}

/// Re-opened after seven days and then bought out again: `completed_at` stays the first
/// sell-out's time and the market is YES.
#[test]
fn extra_reopened_then_sold_out_again_still_yes_with_first_completed_at() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    let completed_at = sell_out_now(&mut s);
    warp_to(&mut s.env, completed_at + dumfun::REOPEN_DELAY_SECONDS + 100);
    sell_tokens(&mut s.env, &s.whale, &s.mint, SPECK);
    assert!(!dumfun::curve_state(&s.env.svm, &s.mint).complete);

    warp_by(&mut s.env, 100);
    let buyer = wallet(&mut s.env, 10 * SOL);
    sell_out(&mut s.env, &buyer, &s.mint);
    let state = dumfun::curve_state(&s.env.svm, &s.mint);
    assert!(state.complete);
    assert_eq!(state.completed_at, completed_at, "the second sell-out does not move completed_at");

    let bettors = [&s.a, &s.b, &s.c];
    let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    assert_eq!(read_u64(&settled_event(&tx), 89) as i64, completed_at);
}

/// Who sends settle does not matter: a bettor on the losing side settles the YES himself.
#[test]
fn extra_a_losing_bettor_can_settle_the_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 7_200);
    sell_out_now(&mut s);
    let bettors = [&s.a, &s.b, &s.c];
    let b = s.b.insecure_clone();
    settle_ok(&mut s.env, &b, &s.mint, STATE_YES_WON, &bettors);
}

/// Extra: a YES is never cancelled, also when `settle` is sent after the deadline and the
/// 60 seconds, with the halt mark set and the settings showing a halt at that moment (line
/// 2 of DESIGN 2.6 comes before line 3). Pause at hour 1, `observe` (`halt_seen` = 1), the
/// pause lifted, sell-out at hour 5; an hour after the deadline and its 60 seconds the
/// guardian holds graduations, and only then somebody settles: YES.
#[test]
fn extra_yes_settled_after_the_deadline_with_a_halt_marked_and_showing_is_still_yes() {
    let mut s = two_sided(60);
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    observe(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
    unpause_and_wait(&mut s.env);

    warp_to(&mut s.env, s.t0 + 18_000);
    let completed_at = sell_out_now(&mut s);
    assert_eq!(completed_at, s.t0 + 18_000);

    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS + 3_600);
    let hold_until = hold_by_guardian(&mut s.env);
    assert!(hold_until > now(&s.env));
    assert!(config_fields(&s.env).shows_halt(s.t0), "the settings show a halt");

    let bettors = [&s.a, &s.b, &s.c];
    settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.state, m.halt_seen), (STATE_YES_WON, 1));
}

/// Only a 7-day token passes this: a curve that sells out more than 24 hours and less than
/// 7 days after creation is YES. Three tokens: sold out 25 hours, 3 days, and 7 days minus
/// one second after creation. Before each sell-out, at the moment the old 24-hour limit
/// plus its 60 seconds would have given NO, settle is still refused (`TooEarly`); after the
/// sell-out it records YES.
#[test]
fn extra_sell_out_after_24_hours_and_before_7_days_is_yes() {
    for sold_at in [90_000, 3 * 86_400, OUTCOME_SECONDS - 1] {
        let mut s = two_sided(60);
        assert!(s.t0 >= OLD_LIMIT_BEFORE, "a new token");
        assert_eq!(s.deadline(), s.t0 + 604_800, "its deadline is 7 days after creation");

        warp_to(&mut s.env, s.t0 + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
        settle_refused(&mut s.env, &s.crank, &s.mint, gm_err::TOO_EARLY);

        warp_to(&mut s.env, s.t0 + sold_at);
        let completed_at = sell_out_now(&mut s);
        assert!(completed_at > s.t0 + OLD_OUTCOME_SECONDS && completed_at < s.deadline());
        let bettors = [&s.a, &s.b, &s.c];
        let tx = settle_ok(&mut s.env, &s.crank, &s.mint, STATE_YES_WON, &bettors);
        assert_eq!(read_u64(&settled_event(&tx), 89) as i64, completed_at);
        let m = market(&s.env, &s.mint);
        assert_eq!((m.state, m.settled_at), (STATE_YES_WON, completed_at), "sold out at + {sold_at}");
    }
}
