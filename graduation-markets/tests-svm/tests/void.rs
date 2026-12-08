//! void (DESIGN.md 3.2): the two kinds of cancelled market.
//!
//! One side only (YES, then NO): `settle` refused before 6 hours, cancels after; cancels at
//! once when sold out within the first hour, when `half_sold_seen` is set, when `halt_seen`
//! is set. Launchpad halted, two-sided, no sell-out, state 4 and never 2: a pause still in
//! force; a pause that ended before the deadline; a hold raised 10 seconds before the
//! deadline that nobody observed; the same hold raised again after the deadline; a hold
//! released by the admin after one `observe`; a halt that begins after the deadline and
//! before `settle`. The stated gap: a hold raised and released before anybody observed
//! gives state 2. A one-sided market plus a halt: state 3. In states 3 and 4 all stakes
//! return in full.
//!
//! Every token here is created after `setup()`, so its limit is 7 days (`OUTCOME_SECONDS`);
//! the deadline is `created_at` + 7 days. A single graduation hold lasts 3 days and a pause
//! at most 30 days; the settings keep showing a halt for this token after a hold lapses
//! (`graduation_hold_until` > `created_at`) or a pause ends (`paused_at` >= `created_at`).
//! Every market here is reached by real launchpad transactions and the clock helpers.
//! Every claim is checked to the lamport, and so is every bettor's final balance.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

const BETTOR_START: u64 = SOL;
const RICH_START: u64 = 100 * SOL;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// A bettor and everything needed to check his balance to the lamport at the end.
struct Bettor {
    kp: Keypair,
    start: u64,
    yes: u64,
    no: u64,
    /// Network fees paid by this wallet.
    fees: u64,
    /// What this wallet paid to create the market (only the first bettor; never returned).
    market_cost: u64,
}

impl Bettor {
    fn key(&self) -> Address {
        self.kp.pubkey()
    }
}

/// A launched token with a market and the wallets around it.
struct Scene {
    env: Env,
    mint: Address,
    t0: i64,
    crank: Keypair,
    crank_start: u64,
    crank_fees: u64,
    bettors: Vec<Bettor>,
}

impl Scene {
    /// The end of the token's limit: `created_at` + 7 days (a new token).
    fn deadline(&self) -> i64 {
        self.t0 + outcome_seconds(self.t0)
    }
}

/// A fresh token (no first purchase) and a crank wallet; no bets yet.
fn launch() -> Scene {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let crank = wallet(&mut env, SOL);
    let launched = create_token(&mut env, &creator, None);
    assert!(try_market(&env, &launched.mint).is_none());
    assert_eq!(outcome_seconds(launched.created_at), OUTCOME_SECONDS, "a new token: 7 days");
    Scene {
        env,
        mint: launched.mint,
        t0: launched.created_at,
        crank,
        crank_start: SOL,
        crank_fees: 0,
        bettors: Vec::new(),
    }
}

/// Adds a bettor holding `BETTOR_START`; returns his index.
fn add_bettor(s: &mut Scene) -> usize {
    let kp = wallet(&mut s.env, BETTOR_START);
    s.bettors.push(Bettor { kp, start: BETTOR_START, yes: 0, no: 0, fees: 0, market_cost: 0 });
    s.bettors.len() - 1
}

/// A bet that must succeed; `bet_ok` checks every lamport and field it moves. Records the
/// stake, the fee and (first bet) the market's creation cost.
fn place(s: &mut Scene, who: usize, side: u8, amount: u64) {
    let creates_market = try_market(&s.env, &s.mint).is_none();
    let cost = if creates_market { market_creation_cost(&s.env) } else { 0 };
    let tx = bet_ok(&mut s.env, &s.bettors[who].kp, &s.mint, side, amount);
    let b = &mut s.bettors[who];
    b.fees += tx.fee;
    b.market_cost += cost;
    if side == YES {
        b.yes += amount;
    } else {
        b.no += amount;
    }
}

/// Two-sided market, one minute after launch: A YES 0.2, B NO 0.15, C YES 0.05 and NO 0.1.
/// Pools: YES 0.25 SOL, NO 0.25 SOL.
fn two_sided() -> Scene {
    let mut s = launch();
    let (a, b, c) = (add_bettor(&mut s), add_bettor(&mut s), add_bettor(&mut s));
    warp_to(&mut s.env, s.t0 + 60);
    place(&mut s, a, YES, 200_000_000);
    warp_by(&mut s.env, 10);
    place(&mut s, b, NO, 150_000_000);
    warp_by(&mut s.env, 10);
    place(&mut s, c, YES, 50_000_000);
    place(&mut s, c, NO, 100_000_000);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.yes_pool, m.no_pool), (250_000_000, 250_000_000));
    assert_eq!(balance(&s.env, &market_address(&s.mint)), market_creation_cost(&s.env) + 500_000_000);
    s
}

/// One-sided market, one minute after launch: A 0.2 and B 0.1, both on `side`.
fn one_sided(side: u8) -> Scene {
    let mut s = launch();
    let (a, b) = (add_bettor(&mut s), add_bettor(&mut s));
    warp_to(&mut s.env, s.t0 + 60);
    place(&mut s, a, side, 200_000_000);
    warp_by(&mut s.env, 10);
    place(&mut s, b, side, 100_000_000);
    let m = market(&s.env, &s.mint);
    let expected = if side == YES { (300_000_000, 0) } else { (0, 300_000_000) };
    assert_eq!((m.yes_pool, m.no_pool), expected);
    s
}

/// Raw lamports and data of the market account.
fn market_raw(s: &Scene) -> (u64, Vec<u8>) {
    let addr = market_address(&s.mint);
    let acc = s.env.svm.get_account(&addr).expect("the market exists");
    (acc.lamports, acc.data)
}

/// `settle` that must be refused with `code`: the market account (lamports and bytes) does
/// not change and the crank pays only the network fee.
fn settle_refused(s: &mut Scene, code: u32) {
    let before = market_raw(s);
    let crank_before = balance(&s.env, &s.crank.pubkey());
    let e = gm_fails_with(settle(&mut s.env, &s.crank, &s.mint), code);
    s.crank_fees += e.fee;
    assert_eq!(market_raw(s), before, "a refused settle changes nothing");
    assert_eq!(balance(&s.env, &s.crank.pubkey()), crank_before - e.fee);
}

/// `settle` that must succeed with `expected` state: `state` and `settled_at` = now change
/// and nothing else in the market; no SOL moves; the crank pays only the network fee. A
/// second `settle` is then refused (`MarketNotOpen`), so the state can never change again.
fn settle_to(s: &mut Scene, expected: u8) {
    let before = market(&s.env, &s.mint);
    assert_eq!(before.state, STATE_OPEN);
    let lamports_before = balance(&s.env, &market_address(&s.mint));
    let crank_before = balance(&s.env, &s.crank.pubkey());
    let tx = settle(&mut s.env, &s.crank, &s.mint)
        .unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    s.crank_fees += tx.fee;
    let after = market(&s.env, &s.mint);
    assert_eq!(
        after,
        MarketAccount { state: expected, settled_at: now(&s.env), ..before },
        "settle writes only state and settled_at"
    );
    assert_eq!(balance(&s.env, &market_address(&s.mint)), lamports_before, "settle moves no SOL");
    assert_eq!(balance(&s.env, &s.crank.pubkey()), crank_before - tx.fee);

    warp_by(&mut s.env, 1);
    settle_refused(s, gm_err::MARKET_NOT_OPEN);
    assert_eq!(market(&s.env, &s.mint).state, expected);
}

/// `observe` that must succeed; returns the marks afterwards.
fn observe_ok(s: &mut Scene) -> (u8, u8) {
    let tx = observe(&mut s.env, &s.crank, &s.mint)
        .unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    s.crank_fees += tx.fee;
    let m = market(&s.env, &s.mint);
    (m.half_sold_seen, m.halt_seen)
}

/// Every bettor of a cancelled market (state 3 or 4) claims: each receives exactly
/// `yes_amount` + `no_amount` plus his position's rent (`claim_ok` checks that to the
/// lamport). Afterwards: `paid_out` = both pools, the market keeps exactly what its creation
/// cost (its reserve) and nothing more, no position is left, and every bettor holds his
/// start balance minus network fees minus the market's creation cost (first bettor only).
fn everybody_claims_full_refund(s: &mut Scene) {
    let m = market(&s.env, &s.mint);
    assert!(
        m.state == STATE_CANCELLED_ONE_SIDED || m.state == STATE_CANCELLED_HALTED,
        "state {} is not a cancelled market",
        m.state
    );
    let market_cost: u64 = s.bettors.iter().map(|b| b.market_cost).sum();
    assert_eq!(market_cost, market_creation_cost(&s.env), "exactly one bettor created the market");
    for i in 0..s.bettors.len() {
        warp_by(&mut s.env, 5);
        let rent = balance(&s.env, &position_of(&s.mint, &s.bettors[i].key()));
        assert_eq!(rent, position_rent(&s.env), "the position holds exactly its rent");
        let held = balance(&s.env, &s.bettors[i].key());
        let (paid, tx) = claim_ok(&mut s.env, &s.bettors[i].kp, &s.mint);
        let b = &mut s.bettors[i];
        b.fees += tx.fee;
        assert_eq!(paid, b.yes + b.no, "bettor {i}: every stake returns in full");
        assert_eq!(balance(&s.env, &b.key()), held + b.yes + b.no + rent - tx.fee);
    }
    let m = market(&s.env, &s.mint);
    assert_eq!(m.paid_out, m.yes_pool + m.no_pool, "everything staked was paid back");
    assert_eq!(
        balance(&s.env, &market_address(&s.mint)),
        market_cost,
        "the market keeps exactly its reserve"
    );
    assert!(balance(&s.env, &market_address(&s.mint)) >= MARKET_RESERVE);
    for (i, b) in s.bettors.iter().enumerate() {
        assert!(try_position(&s.env, &s.mint, &b.key()).is_none(), "position {i} is closed");
        assert_eq!(balance(&s.env, &position_of(&s.mint, &b.key())), 0);
        assert_eq!(
            balance(&s.env, &b.key()),
            b.start - b.fees - b.market_cost,
            "bettor {i}: lost only network fees (and the market's creation cost)"
        );
    }
    assert_eq!(balance(&s.env, &s.crank.pubkey()), s.crank_start - s.crank_fees, "the crank paid only fees");
}

/// The launchpad's settings show a halt for this token right now (DESIGN 2.5).
fn settings_show_halt(s: &Scene) -> bool {
    config_fields(&s.env).shows_halt(s.t0)
}

// ---------------------------------------------------------------------------------------
// One side only: settle refused before 6 hours, cancels after
// ---------------------------------------------------------------------------------------

fn one_sided_cancels_at_six_hours_to_the_second(side: u8) {
    let mut s = one_sided(side);
    // Nothing closes betting before 6 hours: no sell-out, no mark, both sides possible.
    warp_to(&mut s.env, s.t0 + 3_600);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS - 1);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + BETTING_SECONDS);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn one_sided_yes_settle_refused_at_6_hours_minus_1_second_cancels_at_6_hours() {
    one_sided_cancels_at_six_hours_to_the_second(YES);
}

#[test]
fn one_sided_no_settle_refused_at_6_hours_minus_1_second_cancels_at_6_hours() {
    one_sided_cancels_at_six_hours_to_the_second(NO);
}

// ---------------------------------------------------------------------------------------
// One side only: cancels at once when betting closes early
// ---------------------------------------------------------------------------------------

fn one_sided_cancels_at_once_when_sold_out_in_first_hour(side: u8) {
    let mut s = one_sided(side);
    let whale = wallet(&mut s.env, RICH_START);
    warp_to(&mut s.env, s.t0 + 1_800);
    sell_out(&mut s.env, &whale, &s.mint);
    let c = curve_fields(&s.env, &s.mint);
    assert_eq!(c.completed_at, s.t0 + 1_800, "sold out within the first hour");
    // Same moment: line 1 (one-sided, betting over because of the sell-out) comes before
    // line 2, so even a YES-only market is cancelled, not won.
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + 1_800);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn one_sided_yes_cancels_at_once_when_sold_out_within_first_hour() {
    one_sided_cancels_at_once_when_sold_out_in_first_hour(YES);
}

#[test]
fn one_sided_no_cancels_at_once_when_sold_out_within_first_hour() {
    one_sided_cancels_at_once_when_sold_out_in_first_hour(NO);
}

fn one_sided_cancels_at_once_when_half_sold_seen(side: u8) {
    let mut s = one_sided(side);
    let buyer = wallet(&mut s.env, RICH_START);
    warp_to(&mut s.env, s.t0 + 600);
    buy_until_below(&mut s.env, &buyer, &s.mint, MIN_TOKENS_LEFT);
    assert!(curve_fields(&s.env, &s.mint).real_token_reserves < MIN_TOKENS_LEFT);
    // The curve past half is not enough by itself: settle reads only the mark (2.6).
    settle_refused(&mut s, gm_err::TOO_EARLY);
    assert_eq!(observe_ok(&mut s), (1, 0));
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + 600);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn one_sided_yes_cancels_at_once_when_half_sold_seen() {
    one_sided_cancels_at_once_when_half_sold_seen(YES);
}

#[test]
fn one_sided_no_cancels_at_once_when_half_sold_seen() {
    one_sided_cancels_at_once_when_half_sold_seen(NO);
}

fn one_sided_cancels_at_once_when_halt_seen(side: u8) {
    let mut s = one_sided(side);
    warp_to(&mut s.env, s.t0 + 600);
    pause(&mut s.env);
    assert!(settings_show_halt(&s));
    // The halt in the settings is not enough by itself before 6 hours: settle reads only
    // the mark for "betting over" (2.6).
    settle_refused(&mut s, gm_err::TOO_EARLY);
    assert_eq!(observe_ok(&mut s), (0, 1));
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    assert_eq!(market(&s.env, &s.mint).settled_at, s.t0 + 600);
    // The pause is still in force: claims do not depend on the launchpad.
    assert!(dumfun::config(&s.env.svm).paused);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn one_sided_yes_cancels_at_once_when_halt_seen() {
    one_sided_cancels_at_once_when_halt_seen(YES);
}

#[test]
fn one_sided_no_cancels_at_once_when_halt_seen() {
    one_sided_cancels_at_once_when_halt_seen(NO);
}

// ---------------------------------------------------------------------------------------
// Launchpad halted, two-sided, no sell-out: state 4, never 2
// ---------------------------------------------------------------------------------------

#[test]
fn halted_pause_still_in_force_gives_state_4() {
    let mut s = two_sided();
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    let cfg = dumfun::config(&s.env.svm);
    assert!(cfg.paused && cfg.paused_at == s.t0 + 3_600, "the pause is still in force");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, 0);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_pause_that_ended_before_the_deadline_gives_state_4() {
    let mut s = two_sided();
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    warp_to(&mut s.env, s.t0 + 7_200);
    let resume_at = schedule_unpause(&mut s.env);
    assert_eq!(resume_at, s.t0 + 7_200 + dumfun::UNPAUSE_DELAY_SECONDS);
    let d = s.deadline();
    assert!(resume_at < d, "trading resumed long before the deadline");
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    let cfg = dumfun::config(&s.env.svm);
    assert!(!cfg.paused && cfg.resume_at == resume_at && cfg.paused_at == s.t0 + 3_600);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    assert!(settings_show_halt(&s), "paused_at >= created_at stays in the settings");
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_hold_raised_10_seconds_before_deadline_unobserved_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, d - 10);
    let hold_until = hold_by_guardian(&mut s.env);
    assert_eq!(hold_until, d - 10 + dumfun::GRADUATION_HOLD_SECONDS);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    assert!(settings_show_halt(&s));
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_same_hold_raised_again_after_deadline_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, d - 10);
    let first = hold_by_guardian(&mut s.env);
    assert_eq!(first, d - 10 + dumfun::GRADUATION_HOLD_SECONDS);
    warp_to(&mut s.env, d + 20);
    let again = hold_by_admin(&mut s.env);
    assert_eq!(again, d + 20 + dumfun::GRADUATION_HOLD_SECONDS, "the hold was raised again");
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_hold_released_by_admin_after_one_observe_gives_state_4() {
    let mut s = two_sided();
    warp_to(&mut s.env, s.t0 + 3_600);
    hold_by_guardian(&mut s.env);
    warp_by(&mut s.env, 5);
    assert_eq!(observe_ok(&mut s), (0, 1));
    warp_by(&mut s.env, 60);
    release_hold(&mut s.env);
    let cfg = config_fields(&s.env);
    assert_eq!(cfg.graduation_hold_until, 0);
    assert!(!settings_show_halt(&s), "after the release the settings show nothing");
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_pause_beginning_after_the_deadline_before_settle_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    // The NO was fairly won at the deadline; DESIGN 2.9 accepts that a halt before settle
    // still cancels it.
    warp_to(&mut s.env, d + 10);
    pause(&mut s.env);
    assert_eq!(dumfun::config(&s.env.svm).paused_at, d + 10);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn halted_hold_beginning_after_the_deadline_before_settle_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, d + 10);
    let hold_until = hold_by_guardian(&mut s.env);
    assert_eq!(hold_until, d + 10 + dumfun::GRADUATION_HOLD_SECONDS);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

// ---------------------------------------------------------------------------------------
// The stated gap (DESIGN 2.5, 2.11)
// ---------------------------------------------------------------------------------------

/// KNOWN LIMIT, documented on purpose: a hold raised in the last seconds before the deadline
/// and released by the admin before anybody sent `observe` or `settle` leaves no trace in
/// the settings (`graduation_hold_until` is 0 again), so the market ends NO (state 2), not
/// cancelled. DESIGN 2.11 names this as the one way left to make NO win.
#[test]
fn known_gap_hold_raised_and_released_before_anybody_observed_gives_state_2() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, d - 10);
    hold_by_guardian(&mut s.env);
    warp_to(&mut s.env, d + 30);
    release_hold(&mut s.env);
    assert_eq!(config_fields(&s.env).graduation_hold_until, 0);
    assert!(!settings_show_halt(&s));
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_NO_WON);

    // NO won with pools of 0.25 / 0.25: B gets 0.15 + 0.15 = 0.3 SOL, C gets 0.1 + 0.1 =
    // 0.2 SOL (his 0.05 on YES is lost), A gets 0. No dust.
    let expected = [0u64, 300_000_000, 200_000_000];
    let market_cost = market_creation_cost(&s.env);
    for i in 0..3 {
        warp_by(&mut s.env, 5);
        let (paid, tx) = claim_ok(&mut s.env, &s.bettors[i].kp, &s.mint);
        assert_eq!(paid, expected[i], "bettor {i}");
        s.bettors[i].fees += tx.fee;
    }
    let m = market(&s.env, &s.mint);
    assert_eq!(m.paid_out, 500_000_000);
    assert_eq!(balance(&s.env, &market_address(&s.mint)), market_cost);
    for (i, b) in s.bettors.iter().enumerate() {
        assert_eq!(
            balance(&s.env, &b.key()),
            b.start - b.yes - b.no - b.fees - b.market_cost + expected[i],
            "bettor {i}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// A one-sided market plus a halt
// ---------------------------------------------------------------------------------------

#[test]
fn one_sided_market_plus_halt_gives_state_3_not_4() {
    let mut s = one_sided(YES);
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    assert!(dumfun::config(&s.env.svm).paused, "the pause is still in force");
    assert!(settings_show_halt(&s));
    // Line 1 (one-sided, betting over) comes before line 3 (halted).
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    everybody_claims_full_refund(&mut s);
}

#[test]
fn one_sided_no_market_plus_observed_halt_gives_state_3_not_4() {
    let mut s = one_sided(NO);
    warp_to(&mut s.env, s.t0 + 3_600);
    hold_by_guardian(&mut s.env);
    assert_eq!(observe_ok(&mut s), (0, 1));
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    // The 3-day hold has lapsed by now; the mark (`halt_seen` = 1) stays.
    assert!(config_fields(&s.env).graduation_hold_until < now(&s.env), "the hold has lapsed");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    everybody_claims_full_refund(&mut s);
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// A two-sided market with `halt_seen` set early cannot be settled before the deadline
/// plus 60 seconds: betting is over, but it is not one-sided, there is no sell-out, and
/// a cancel for a halt waits like a NO. Refused at +59, state 4 at +60.
#[test]
fn extra_two_sided_halted_market_waits_until_deadline_plus_60_to_the_second() {
    let mut s = two_sided();
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    assert_eq!(observe_ok(&mut s), (0, 1));
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    let d = s.deadline();
    warp_to(&mut s.env, d);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS - 1);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    assert_eq!(market(&s.env, &s.mint).settled_at, d + SETTLE_GRACE_SECONDS);
    everybody_claims_full_refund(&mut s);
}

/// Halts that happened only before the token was created are no evidence for it: a pause
/// that was lifted and a hold that was released before the launch. The market ends NO.
#[test]
fn extra_halts_only_before_the_token_was_created_give_state_2() {
    let mut env = setup();
    pause(&mut env);
    let paused_at = now(&env);
    unpause_and_wait(&mut env);
    hold_by_admin(&mut env);
    warp_by(&mut env, 60);
    release_hold(&mut env);
    warp_by(&mut env, 60);

    let creator = wallet(&mut env, 10 * SOL);
    let crank = wallet(&mut env, SOL);
    let launched = create_token(&mut env, &creator, None);
    assert!(paused_at < launched.created_at);
    let cfg = config_fields(&env);
    assert_eq!(cfg.paused_at, paused_at);
    assert_eq!(cfg.graduation_hold_until, 0);
    assert!(!cfg.shows_halt(launched.created_at));

    let mut s = Scene {
        env,
        mint: launched.mint,
        t0: launched.created_at,
        crank,
        crank_start: SOL,
        crank_fees: 0,
        bettors: Vec::new(),
    };
    let (a, b) = (add_bettor(&mut s), add_bettor(&mut s));
    warp_to(&mut s.env, s.t0 + 60);
    place(&mut s, a, YES, 100_000_000);
    place(&mut s, b, NO, 100_000_000);
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_NO_WON);
    let (paid_a, _) = claim_ok(&mut s.env, &s.bettors[a].kp, &s.mint);
    let (paid_b, _) = claim_ok(&mut s.env, &s.bettors[b].kp, &s.mint);
    assert_eq!((paid_a, paid_b), (0, 200_000_000));
}

/// A cancelled market (state 4) refuses `settle` and `observe` with `MarketNotOpen`, even
/// though a new halt is in the settings, and claims still pay in full afterwards.
#[test]
fn extra_cancelled_market_refuses_settle_and_observe() {
    let mut s = two_sided();
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    warp_by(&mut s.env, 100);
    let before = market_raw(&s);
    let e = gm_fails_with(observe(&mut s.env, &s.crank, &s.mint), gm_err::MARKET_NOT_OPEN);
    s.crank_fees += e.fee;
    let e = gm_fails_with(settle(&mut s.env, &s.crank, &s.mint), gm_err::MARKET_NOT_OPEN);
    s.crank_fees += e.fee;
    assert_eq!(market_raw(&s), before);
    everybody_claims_full_refund(&mut s);
}

/// A one-sided market whose betting window is still open is not cancelled by a halt in
/// the settings that nobody has marked; at 6 hours it is cancelled (state 3). Here the
/// halt (a hold of three days) is still there at 6 hours; the next test is the same with
/// the halt gone again.
#[test]
fn extra_one_sided_unmarked_halt_waits_for_6_hours() {
    let mut s = one_sided(YES);
    warp_to(&mut s.env, s.t0 + 600);
    hold_by_guardian(&mut s.env);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS - 1);
    assert!(settings_show_halt(&s), "the hold is still up");
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    everybody_claims_full_refund(&mut s);
}

/// Extra: the same when the halt is gone again. The guardian's hold of minute 10 is
/// released by the admin at hour 2 and nobody observed it: the settings show no halt any
/// more, `settle` is still `TooEarly` one second before the 6 hours, and at 6 hours the
/// market is cancelled (state 3).
#[test]
fn extra_one_sided_unmarked_halt_that_was_released_waits_for_6_hours_too() {
    let mut s = one_sided(YES);
    warp_to(&mut s.env, s.t0 + 600);
    hold_by_guardian(&mut s.env);
    warp_to(&mut s.env, s.t0 + 7_200);
    release_hold(&mut s.env);
    assert!(!settings_show_halt(&s), "the hold is gone");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS - 1);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    everybody_claims_full_refund(&mut s);
}

/// Extra: line 3 of DESIGN 2.6 does not ask whether the curve sold out later. A pause at
/// hour 1 that was lifted and that nobody showed to the program; the curve sells out an
/// hour after the deadline, too late for YES; the settings still show the pause
/// (`paused_at` >= `created_at`): state 4, not 2. (Without any halt the same market is NO:
/// settle_no.)
#[test]
fn extra_halted_market_whose_curve_sold_out_after_the_deadline_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    unpause_and_wait(&mut s.env);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");

    warp_to(&mut s.env, d + 3_600);
    let whale = wallet(&mut s.env, 100 * SOL);
    sell_out(&mut s.env, &whale, &s.mint);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, d + 3_600);
    assert!(settings_show_halt(&s));
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}

/// Extra: the same with the mark instead of the settings. A hold at hour 1, one `observe`
/// (`halt_seen` = 1), the hold released, so the settings show nothing any more. The curve
/// sells out in the very second of the deadline, which is too late for YES. `settle` is
/// refused until the 60 seconds are over and then gives state 4.
#[test]
fn extra_marked_halt_then_a_sell_out_at_the_deadline_gives_state_4() {
    let mut s = two_sided();
    let d = s.deadline();
    warp_to(&mut s.env, s.t0 + 3_600);
    hold_by_admin(&mut s.env);
    assert_eq!(observe_ok(&mut s), (0, 1));
    release_hold(&mut s.env);
    assert!(!settings_show_halt(&s), "after the release the settings show nothing");

    warp_to(&mut s.env, d);
    let whale = wallet(&mut s.env, 100 * SOL);
    sell_out(&mut s.env, &whale, &s.mint);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, d);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS - 1);
    settle_refused(&mut s, gm_err::TOO_EARLY);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    everybody_claims_full_refund(&mut s);
}
