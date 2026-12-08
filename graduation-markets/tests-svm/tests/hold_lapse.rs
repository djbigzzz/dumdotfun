//! hold_lapse: what happens when a graduation hold runs out by itself long before a
//! token's deadline.
//!
//! With the old 24-hour limit a three-day hold always covered a token's whole window. With
//! the 7-day limit (every token created after `setup()`) a hold raised in the first hour
//! runs out on day 3, four days before the deadline, while `graduation_hold_until` stays
//! recorded in the launchpad's settings, so `settings.show_halt(created_at)` keeps saying
//! "halted". These three tests pin what `settle` then decides:
//! 1. the hold was observed, ran out, and the curve sold out on day 4: YES (the YES line
//!    comes before the halt line), and the YES bettor takes both pools;
//! 2. the hold ran out unreleased and nobody observed, no sell-out: cancelled because of
//!    the halt (state 4) at the deadline + 60 s, refused one second earlier; stakes back;
//! 3. the hold was released on day 2, nobody observed, no sell-out: NO at the deadline +
//!    60 s, refused one second earlier; the NO bettor takes both pools.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

const BETTOR_START: u64 = 2 * SOL;
const WHALE_START: u64 = 200 * SOL;
const YES_STAKE: u64 = 200_000_000;
const NO_STAKE: u64 = 150_000_000;
const DAY: i64 = 86_400;
const HOLD_AT: i64 = 3_600;

/// A fresh token (no purchase yet) with a two-sided market: `yes` bets 0.2 SOL on YES and
/// `no` bets 0.15 SOL on NO in the first minute. Then the guardian raises a graduation hold
/// at t0 + 1 hour.
struct Scene {
    env: Env,
    mint: Address,
    t0: i64,
    yes: Keypair,
    no: Keypair,
    whale: Keypair,
    crank: Keypair,
    hold_until: i64,
}

impl Scene {
    fn deadline(&self) -> i64 {
        self.t0 + outcome_seconds(self.t0)
    }
}

fn scene() -> Scene {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    assert_eq!(outcome_seconds(t0), OUTCOME_SECONDS, "a token created after setup() has the 7-day limit");
    let yes = wallet(&mut env, BETTOR_START);
    let no = wallet(&mut env, BETTOR_START);
    let whale = wallet(&mut env, WHALE_START);
    let crank = wallet(&mut env, SOL);

    warp_to(&mut env, t0 + 30);
    bet_ok(&mut env, &yes, &mint, YES, YES_STAKE);
    warp_by(&mut env, 1);
    bet_ok(&mut env, &no, &mint, NO, NO_STAKE);

    warp_to(&mut env, t0 + HOLD_AT);
    let hold_until = hold_by_guardian(&mut env);
    assert_eq!(hold_until, t0 + HOLD_AT + dumfun::GRADUATION_HOLD_SECONDS);
    assert_eq!(dumfun::GRADUATION_HOLD_SECONDS, 3 * DAY, "a hold lasts three days");
    assert!(config_fields(&env).shows_halt(t0), "the settings show the hold");
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.halt_seen, m.state), (YES_STAKE, NO_STAKE, 0, STATE_OPEN));
    Scene { env, mint, t0, yes, no, whale, crank, hold_until }
}

/// The smallest purchase budget that sells the curve out right now (copied from
/// settle_yes.rs), for sending the completing purchase by hand.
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

/// `settle` must fail with `code` from this program and change nothing in the market.
fn settle_refused(s: &mut Scene, code: u32) {
    let before = market(&s.env, &s.mint);
    gm_fails_with(settle(&mut s.env, &s.crank, &s.mint), code);
    assert_eq!(market(&s.env, &s.mint), before, "a refused settle changes nothing");
}

/// `settle` must succeed with `state`, written now; pools and marks unchanged.
fn settle_to(s: &mut Scene, state: u8) {
    let before = market(&s.env, &s.mint);
    settle(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    let t = now(&s.env);
    assert_eq!(market(&s.env, &s.mint), MarketAccount { state, settled_at: t, ..before }, "settled state");
}

/// Both bettors claim; returns (paid to the YES bettor, paid to the NO bettor).
fn claim_both(s: &mut Scene) -> (u64, u64) {
    let (paid_yes, _) = claim_ok(&mut s.env, &s.yes, &s.mint);
    let (paid_no, _) = claim_ok(&mut s.env, &s.no, &s.mint);
    assert_eq!(market(&s.env, &s.mint).paid_out, paid_yes + paid_no);
    (paid_yes, paid_no)
}

/// The hold is observed (halt_seen = 1) and refuses the sell-out while in force. Nobody
/// renews or releases it; it runs out on day 3 but stays recorded. On day 4 the curve sells
/// out: YES, although the settings still show a halt and the market is marked halted.
#[test]
fn hold_seen_while_betting_then_runs_out_and_a_later_sell_out_is_yes() {
    let mut s = scene();
    observe(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1, "observe marks the halt");

    // While the hold is in force the completing purchase is refused.
    warp_by(&mut s.env, 60);
    assert!(now(&s.env) < s.hold_until);
    let (budget, q) = sell_out_budget(&s.env, &s.mint);
    fails_with(
        send(&mut s.env, &ixs_buy(&s.whale.pubkey(), &s.mint, budget, q.tokens_out), &s.whale, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, 0);

    // Day 4: the hold ran out by itself, but is still recorded.
    let sell_at = s.t0 + 4 * DAY;
    warp_to(&mut s.env, sell_at);
    let cfg = config_fields(&s.env);
    assert_eq!(cfg.graduation_hold_until, s.hold_until, "nobody renewed or released the hold");
    assert!(cfg.graduation_hold_until <= now(&s.env), "the hold has run out");
    assert!(cfg.graduation_hold_until > s.t0, "the hold is still recorded");
    assert!(cfg.shows_halt(s.t0), "the settings still show a halt");
    // Before the sell-out, settle is too early.
    settle_refused(&mut s, gm_err::TOO_EARLY);

    sell_out(&mut s.env, &s.whale, &s.mint);
    let completed_at = curve_fields(&s.env, &s.mint).completed_at;
    let deadline = s.deadline();
    assert_eq!(completed_at, sell_at, "completed_at is the moment of the sell-out");
    assert!(completed_at < deadline, "sold out before the deadline");

    assert!(config_fields(&s.env).shows_halt(s.t0), "the settings still show a halt at settle");
    settle_to(&mut s, STATE_YES_WON);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);

    let (paid_yes, paid_no) = claim_both(&mut s);
    assert_eq!(paid_yes, YES_STAKE + NO_STAKE, "the YES bettor takes both pools");
    assert_eq!(paid_no, 0, "the NO bettor gets nothing");
}

/// The hold runs out by itself on day 3; nobody observes, releases or renews, and the curve
/// never sells out. The settings still record the hold, so at the deadline + 60 s the market
/// is cancelled because of the halt (not NO); a second earlier settle is too early.
#[test]
fn hold_that_ran_out_unreleased_and_unobserved_still_cancels_a_would_be_no() {
    let mut s = scene();
    let deadline = s.deadline();
    assert!(s.hold_until < deadline - 3 * DAY, "the hold runs out days before the deadline");

    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS - 1);
    let cfg = config_fields(&s.env);
    assert_eq!(cfg.graduation_hold_until, s.hold_until, "nobody renewed or released the hold");
    assert!(cfg.graduation_hold_until > s.t0, "the hold is still recorded");
    assert!(cfg.shows_halt(s.t0));
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, 0, "no sell-out");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    settle_refused(&mut s, gm_err::TOO_EARLY);

    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_HALTED);
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed, to the end");

    let (paid_yes, paid_no) = claim_both(&mut s);
    assert_eq!((paid_yes, paid_no), (YES_STAKE, NO_STAKE), "both stakes come back");
}

/// The admin releases the hold on day 2 (`graduation_hold_until` = 0); nobody observed and
/// the curve never sells out: NO at the deadline + 60 s, refused a second earlier.
#[test]
fn hold_released_before_the_deadline_and_never_observed_ends_no() {
    let mut s = scene();
    warp_to(&mut s.env, s.t0 + 2 * DAY);
    assert!(now(&s.env) < s.hold_until, "the hold is still in force when released");
    release_hold(&mut s.env);
    let cfg = config_fields(&s.env);
    assert_eq!(cfg.graduation_hold_until, 0, "a released hold reads 0");
    assert!(!cfg.shows_halt(s.t0), "after the release the settings show no halt");

    let deadline = s.deadline();
    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS - 1);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, 0, "no sell-out");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    settle_refused(&mut s, gm_err::TOO_EARLY);

    warp_to(&mut s.env, deadline + SETTLE_GRACE_SECONDS);
    settle_to(&mut s, STATE_NO_WON);

    let (paid_yes, paid_no) = claim_both(&mut s);
    assert_eq!(paid_yes, 0, "the YES bettor gets nothing");
    assert_eq!(paid_no, YES_STAKE + NO_STAKE, "the NO bettor takes both pools");
}
