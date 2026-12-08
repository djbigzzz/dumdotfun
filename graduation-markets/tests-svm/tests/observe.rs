//! observe (DESIGN.md 3.2, rules in 2.5, 2.6 `observe`, 2.8, 2.11): the two one-way marks.
//!
//! Sets `half_sold_seen` below half, and it stays set when the curve is back above half;
//! sets `halt_seen` during a pause, after a pause has ended, during a hold by the admin and
//! by the guardian; a mark set during a hold stays after the admin has released the hold.
//! Refusals (`NothingToMark`): above half with no halt; both marks already set; a hold
//! released before anybody observed; a hold that ended before the token was created; a
//! pause from before the token was created that lapsed with its flag still set. Refused on
//! a settled market. Tests named `extra_` are cases the row does not list.
//!
//! The launchpad's pause rules used here (launchpad DESIGN and admin.rs / state.rs):
//! `Config` keeps only the latest pause (`paused_at`); a pause is in force at once and
//! lapses by itself `MAX_PAUSE_SECONDS` after it began, with its flag still set; lifting it
//! takes effect `UNPAUSE_DELAY_SECONDS` later. A hold sets `graduation_hold_until` = now +
//! `GRADUATION_HOLD_SECONDS`, blocks only the purchase that would sell a curve out, and a
//! release by the admin writes 0.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use base64::Engine;
use common::*;
use gm::*;

const CREATOR_START: u64 = 10 * SOL;
const BETTOR_START: u64 = SOL;
const CRANK_START: u64 = SOL;
const BUYER_START: u64 = 100 * SOL;
const YES_STAKE: u64 = 100_000_000;
const NO_STAKE: u64 = 50_000_000;
/// One million tokens in base units (6 decimals).
const MILLION_TOKENS: u64 = 1_000_000_000_000;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// A token with an open market: one YES and one NO bet, placed in the launch's second.
struct Open {
    mint: Address,
    created_at: i64,
    crank: Keypair,
}

/// Creates a token (no first purchase) and a two-sided market on it.
fn launch_two_sided(env: &mut Env) -> Open {
    let creator = wallet(env, CREATOR_START);
    let launch = create_token(env, &creator, None);
    let yes = wallet(env, BETTOR_START);
    let no = wallet(env, BETTOR_START);
    bet_ok(env, &yes, &launch.mint, YES, YES_STAKE);
    bet_ok(env, &no, &launch.mint, NO, NO_STAKE);
    let crank = wallet(env, CRANK_START);
    Open { mint: launch.mint, created_at: launch.created_at, crank }
}

/// Creates a token and a market with one YES bet only.
fn launch_one_sided(env: &mut Env) -> Open {
    let creator = wallet(env, CREATOR_START);
    let launch = create_token(env, &creator, None);
    let yes = wallet(env, BETTOR_START);
    bet_ok(env, &yes, &launch.mint, YES, YES_STAKE);
    let crank = wallet(env, CRANK_START);
    Open { mint: launch.mint, created_at: launch.created_at, crank }
}

/// Raw data and lamports of an account (empty / 0 when it does not exist).
fn raw(env: &Env, address: &Address) -> (Vec<u8>, u64) {
    match env.svm.get_account(address) {
        Some(a) => (a.data, a.lamports),
        None => (Vec::new(), 0),
    }
}

/// Payloads (after the 8-byte discriminator) of every Anchor event `name` in the logs.
fn events(logs: &[String], name: &str) -> Vec<Vec<u8>> {
    let disc = anchor_event_discriminator(name);
    logs.iter()
        .filter_map(|l| l.strip_prefix("Program data: "))
        .filter_map(|b64| base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok())
        .filter(|d| d.len() >= 8 && d[..8] == disc)
        .map(|d| d[8..].to_vec())
        .collect()
}

/// `observe` that must succeed and set the marks to `expect` = (half_sold_seen, halt_seen):
/// at least one mark changes, nothing else in the market changes, no SOL moves (the payer
/// pays only the network fee), the launchpad's curve and config are untouched, and one
/// `MarketMarked` event (DESIGN 2.12) carries the new marks and the clock.
fn observe_ok(env: &mut Env, payer: &Keypair, mint: &Address, expect: (u8, u8)) -> TxOk {
    let market_addr = market_address(mint);
    let before = market(env, mint);
    assert_eq!(before.state, STATE_OPEN, "observe_ok needs an open market");
    assert_ne!(
        (before.half_sold_seen, before.halt_seen),
        expect,
        "observe_ok must change a mark"
    );
    let market_lamports = balance(env, &market_addr);
    let payer_lamports = balance(env, &payer.pubkey());
    let curve_before = raw(env, &curve_address(mint));
    let config_before = raw(env, &LAUNCHPAD_CONFIG);

    let tx = observe(env, payer, mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));

    let after = market(env, mint);
    assert_eq!(
        after,
        MarketAccount { half_sold_seen: expect.0, halt_seen: expect.1, ..before.clone() },
        "observe changes the marks and nothing else"
    );
    assert_eq!(balance(env, &market_addr), market_lamports, "observe moves no SOL");
    assert_eq!(balance(env, &payer.pubkey()), payer_lamports - tx.fee, "the payer pays only the fee");
    assert_eq!(raw(env, &curve_address(mint)), curve_before, "the curve is not written");
    assert_eq!(raw(env, &LAUNCHPAD_CONFIG), config_before, "the launchpad config is not written");

    let ev = events(&tx.logs, "MarketMarked");
    assert_eq!(ev.len(), 1, "one MarketMarked event\n{tx:?}");
    let e = &ev[0];
    assert_eq!(e.len(), 32 + 32 + 1 + 1 + 8, "MarketMarked layout");
    assert_eq!(read_address(e, 0), market_addr, "event: market");
    assert_eq!(read_address(e, 32), *mint, "event: mint");
    assert_eq!((e[64], e[65]), expect, "event: marks");
    assert_eq!(read_u64(e, 66) as i64, now(env), "event: timestamp");
    tx
}

/// `observe` that must be refused by this program with `code`: the market account (data
/// and lamports) is unchanged, the payer loses only the network fee, no event is emitted.
fn observe_refused(env: &mut Env, payer: &Keypair, mint: &Address, code: u32) -> TxErr {
    let market_addr = market_address(mint);
    let market_before = raw(env, &market_addr);
    let payer_lamports = balance(env, &payer.pubkey());
    let err = gm_fails_with(observe(env, payer, mint), code);
    assert_eq!(raw(env, &market_addr), market_before, "a refused observe changes nothing");
    assert_eq!(balance(env, &payer.pubkey()), payer_lamports - err.fee, "only the fee is charged");
    assert!(events(&err.logs, "MarketMarked").is_empty(), "no event on a refusal");
    err
}

fn marks(env: &Env, mint: &Address) -> (u8, u8) {
    let m = market(env, mint);
    (m.half_sold_seen, m.halt_seen)
}

/// `settle` that must succeed with `state`; returns nothing else (settle has its own files).
fn settle_to(env: &mut Env, payer: &Keypair, mint: &Address, state: u8) {
    settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    let m = market(env, mint);
    assert_eq!(m.state, state, "settled state");
    assert_eq!(m.settled_at, now(env));
}

/// A fresh wallet's bet that must be refused with `code` (shows that a mark closes betting).
fn bet_refused(env: &mut Env, mint: &Address, side: u8, code: u32) {
    let bettor = wallet(env, BETTOR_START);
    let pools_before = market(env, mint);
    gm_fails_with(bet(env, &bettor, mint, side, MIN_BET), code);
    assert_eq!(market(env, mint), pools_before, "a refused bet changes nothing");
    assert!(try_position(env, mint, &bettor.pubkey()).is_none(), "a refused bet creates nothing");
}

// ---------------------------------------------------------------------------------------
// half_sold_seen
// ---------------------------------------------------------------------------------------

#[test]
fn sets_half_sold_seen_below_half_and_it_stays_when_holders_sell_back_above_half() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let buyer = wallet(&mut env, BUYER_START);

    warp_to(&mut env, m.created_at + 3_600);
    buy_until_below(&mut env, &buyer, &m.mint, MIN_TOKENS_LEFT);
    let left = curve_fields(&env, &m.mint).real_token_reserves;
    assert!(left < MIN_TOKENS_LEFT);
    println!("curve below half: {left} base units left, {} under", MIN_TOKENS_LEFT - left);
    observe_ok(&mut env, &m.crank, &m.mint, (1, 0));

    // The holder sells back until clearly more than half of the curve is unsold again.
    warp_by(&mut env, 60);
    let back = MIN_TOKENS_LEFT - left + 10 * MILLION_TOKENS;
    sell_tokens(&mut env, &buyer, &m.mint, back);
    let left = curve_fields(&env, &m.mint).real_token_reserves;
    assert!(left > MIN_TOKENS_LEFT, "the curve is back above half");
    println!("after the sale: {left} base units left, {} above half", left - MIN_TOKENS_LEFT);

    // The mark stays: nothing new to record, and betting stays closed for good.
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (1, 0));
    bet_refused(&mut env, &m.mint, YES, gm_err::BETTING_CLOSED_PROGRESS);
    bet_refused(&mut env, &m.mint, NO, gm_err::BETTING_CLOSED_PROGRESS);

    // Still set hours later.
    warp_to(&mut env, m.created_at + 5 * 3_600);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (1, 0));
}

#[test]
fn refused_above_half_with_no_halt() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);

    // A fresh curve: nothing sold, no halt.
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);

    // As close to half as a real purchase gets, still at least half unsold.
    warp_by(&mut env, 600);
    let buyer = wallet(&mut env, BUYER_START);
    buy_until_left(&mut env, &buyer, &m.mint, MIN_TOKENS_LEFT).expect("a purchase that leaves half");
    let left = curve_fields(&env, &m.mint).real_token_reserves;
    assert!(left >= MIN_TOKENS_LEFT);
    println!("closest real purchase leaves {} base units above half", left - MIN_TOKENS_LEFT);
    assert!(!config_fields(&env).shows_halt(m.created_at));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

#[test]
fn extra_half_limit_to_the_base_unit_exactly_half_is_not_marked_one_fewer_is() {
    // The one shortcut DESIGN 3.2 allows for the exact "half" limit: write
    // real_token_reserves into the genuine curve, after real purchases brought it close.
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let buyer = wallet(&mut env, BUYER_START);
    buy_until_left(&mut env, &buyer, &m.mint, MIN_TOKENS_LEFT).expect("a purchase that leaves half");

    write_real_token_reserves(&mut env, &m.mint, MIN_TOKENS_LEFT);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));

    write_real_token_reserves(&mut env, &m.mint, MIN_TOKENS_LEFT - 1);
    observe_ok(&mut env, &m.crank, &m.mint, (1, 0));
}

// ---------------------------------------------------------------------------------------
// halt_seen
// ---------------------------------------------------------------------------------------

#[test]
fn sets_halt_seen_during_a_pause() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    pause(&mut env);
    let cfg = dumfun::config(&env.svm);
    assert!(cfg.paused && cfg.paused_at == now(&env), "the pause is in force");
    assert!(config_fields(&env).shows_halt(m.created_at));

    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    bet_refused(&mut env, &m.mint, NO, gm_err::BETTING_CLOSED_HALTED);
}

#[test]
fn extra_sets_halt_seen_in_the_hour_before_an_unpause_takes_effect() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    pause(&mut env);
    warp_by(&mut env, 60);
    let resume_at = schedule_unpause(&mut env);
    assert_eq!(resume_at, now(&env) + dumfun::UNPAUSE_DELAY_SECONDS);
    warp_to(&mut env, resume_at - 1);
    assert!(!dumfun::config(&env.svm).paused, "the flag is cleared, trading not yet resumed");
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
}

#[test]
fn sets_halt_seen_after_a_pause_has_ended() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    pause(&mut env);
    let paused_at = now(&env);
    warp_by(&mut env, 600);
    unpause_and_wait(&mut env);
    let cfg = dumfun::config(&env.svm);
    assert!(!cfg.paused && cfg.resume_at <= now(&env), "trading has resumed");
    assert_eq!(cfg.paused_at, paused_at);

    // Trading works again; the pause still counts as a halt for this token.
    let buyer = wallet(&mut env, BUYER_START);
    buy_sol(&mut env, &buyer, &m.mint, SOL);
    warp_by(&mut env, 600);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
}

#[test]
fn sets_halt_seen_during_a_hold_by_the_admin() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    let hold_until = hold_by_admin(&mut env);
    assert_eq!(hold_until, now(&env) + dumfun::GRADUATION_HOLD_SECONDS);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
}

#[test]
fn sets_halt_seen_during_a_hold_by_the_guardian() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    let hold_until = hold_by_guardian(&mut env);
    assert_eq!(hold_until, now(&env) + dumfun::GRADUATION_HOLD_SECONDS);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
}

#[test]
fn halt_mark_set_during_a_hold_stays_after_the_admin_releases_the_hold() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    hold_by_admin(&mut env);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));

    warp_by(&mut env, 60);
    release_hold(&mut env);
    assert_eq!(config_fields(&env).graduation_hold_until, 0);
    assert!(!config_fields(&env).shows_halt(m.created_at), "the settings no longer show a halt");

    // The mark stays, and betting stays closed although no halt shows now.
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 1));
    bet_refused(&mut env, &m.mint, YES, gm_err::BETTING_CLOSED_HALTED);
    warp_to(&mut env, m.created_at + 5 * 3_600);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 1));
}

#[test]
fn extra_sets_halt_seen_after_a_hold_lapsed_by_time() {
    // A hold that began after the token's creation ends after it too, even once it has run
    // out by itself (graduation_hold_until stays where it was).
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    let hold_until = hold_by_admin(&mut env);
    warp_to(&mut env, hold_until + 1);
    assert_eq!(config_fields(&env).graduation_hold_until, hold_until);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
}

#[test]
fn extra_pause_in_the_same_second_as_the_launch_is_a_halt() {
    // paused_at >= created_at: a pause in the token's own second counts.
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    assert_eq!(now(&env), m.created_at);
    pause(&mut env);
    assert_eq!(config_fields(&env).paused_at, m.created_at);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
}

// ---------------------------------------------------------------------------------------
// Both marks, together and one after the other
// ---------------------------------------------------------------------------------------

#[test]
fn refused_when_both_marks_are_already_set() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let buyer = wallet(&mut env, BUYER_START);
    warp_to(&mut env, m.created_at + 600);
    buy_until_below(&mut env, &buyer, &m.mint, MIN_TOKENS_LEFT);
    hold_by_admin(&mut env);
    // Both facts at once: one observe sets both marks.
    observe_ok(&mut env, &m.crank, &m.mint, (1, 1));

    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    // More halts and more sales change nothing.
    warp_by(&mut env, 600);
    sell_tokens(&mut env, &buyer, &m.mint, 50 * MILLION_TOKENS);
    pause(&mut env);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (1, 1));
}

#[test]
fn extra_second_mark_is_set_when_the_first_is_already_set() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    hold_by_admin(&mut env);
    observe_ok(&mut env, &m.crank, &m.mint, (0, 1));
    // A hold stops only the completing purchase: the curve can still pass half.
    let buyer = wallet(&mut env, BUYER_START);
    buy_until_below(&mut env, &buyer, &m.mint, MIN_TOKENS_LEFT);
    observe_ok(&mut env, &m.crank, &m.mint, (1, 1));
}

#[test]
fn extra_sold_out_curve_gets_the_half_mark_but_never_the_halt_mark() {
    // halt_seen is set only while completed_at = 0 (DESIGN 2.6 observe).
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let whale = wallet(&mut env, BUYER_START);
    warp_to(&mut env, m.created_at + 3_600);
    sell_out(&mut env, &whale, &m.mint);
    assert_ne!(curve_fields(&env, &m.mint).completed_at, 0);

    warp_by(&mut env, 60);
    pause(&mut env);
    assert!(config_fields(&env).shows_halt(m.created_at));
    // The sold-out curve is below half; the pause is not recorded.
    observe_ok(&mut env, &m.crank, &m.mint, (1, 0));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    hold_by_admin(&mut env);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (1, 0));
}

// ---------------------------------------------------------------------------------------
// Halts that do not count for this token
// ---------------------------------------------------------------------------------------

#[test]
fn refused_after_a_hold_released_before_anybody_observed() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 600);
    hold_by_admin(&mut env);
    warp_by(&mut env, 30);
    release_hold(&mut env);
    assert_eq!(config_fields(&env).graduation_hold_until, 0);
    // The stated gap of DESIGN 2.5 / 2.11: the released hold leaves no trace.
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

#[test]
fn refused_for_a_hold_that_ended_before_the_token_was_created() {
    let mut env = setup();
    let hold_until = hold_by_admin(&mut env);
    warp_to(&mut env, hold_until + 60);
    let m = launch_two_sided(&mut env);
    let cfg = config_fields(&env);
    assert_eq!(cfg.graduation_hold_until, hold_until, "the lapsed hold is still in the settings");
    assert!(cfg.graduation_hold_until < m.created_at);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    warp_by(&mut env, 3_600);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

#[test]
fn extra_hold_ending_exactly_at_creation_is_no_halt_one_second_later_is() {
    // graduation_hold_until > created_at, to the second.
    let mut env = setup();
    let hold_until = hold_by_admin(&mut env);

    // Created one second before the hold ends: the settings show a halt for this token,
    // so no bet is taken and no market can come to exist.
    warp_to(&mut env, hold_until - 1);
    let creator = wallet(&mut env, CREATOR_START);
    let early = create_token(&mut env, &creator, None);
    assert_eq!(early.created_at, hold_until - 1);
    let bettor = wallet(&mut env, BETTOR_START);
    gm_fails_with(bet(&mut env, &bettor, &early.mint, YES, MIN_BET), gm_err::BETTING_CLOSED_HALTED);
    assert!(try_market(&env, &early.mint).is_none());

    // Created exactly when the hold ends: no halt.
    warp_to(&mut env, hold_until);
    let m = launch_two_sided(&mut env);
    assert_eq!(m.created_at, hold_until);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

#[test]
fn refused_for_a_pause_from_before_the_token_that_lapsed_with_its_flag_still_set() {
    let mut env = setup();
    pause(&mut env);
    let paused_at = now(&env);
    let lapse_at = paused_at + dumfun::MAX_PAUSE_SECONDS;

    // One second before the lapse the launchpad still refuses a launch (its error Paused).
    warp_to(&mut env, lapse_at - 1);
    let creator = wallet(&mut env, CREATOR_START);
    let mint_kp = Keypair::new();
    let ixs = ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None);
    fails_with(send(&mut env, &ixs, &creator, &[&mint_kp]), dumfun::err::PAUSED);

    // At the lapse the pause is over by itself; the flag is still set.
    warp_to(&mut env, lapse_at);
    let m = launch_two_sided(&mut env);
    let cfg = dumfun::config(&env.svm);
    assert!(cfg.paused, "the flag is still set");
    assert_eq!(cfg.paused_at, paused_at);
    assert!(cfg.paused_at < m.created_at);
    assert!(!config_fields(&env).shows_halt(m.created_at));

    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    warp_by(&mut env, 3_600);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

#[test]
fn extra_pause_lifted_before_the_launch_is_no_halt() {
    // The closest a lifted pause can come to a launch: the launch in the second trading
    // resumes, one hour after the unpause.
    let mut env = setup();
    pause(&mut env);
    let paused_at = now(&env);
    unpause_and_wait(&mut env);
    let m = launch_two_sided(&mut env);
    assert_eq!(m.created_at, paused_at + dumfun::UNPAUSE_DELAY_SECONDS);
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::NOTHING_TO_MARK);
    assert_eq!(marks(&env, &m.mint), (0, 0));
}

// ---------------------------------------------------------------------------------------
// Settled markets
// ---------------------------------------------------------------------------------------

#[test]
fn refused_on_a_market_settled_yes() {
    // Without the settlement, observe would record half_sold_seen (the curve is sold out).
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let whale = wallet(&mut env, BUYER_START);
    warp_to(&mut env, m.created_at + 3_600);
    sell_out(&mut env, &whale, &m.mint);
    settle_to(&mut env, &m.crank, &m.mint, STATE_YES_WON);
    assert_eq!(marks(&env, &m.mint), (0, 0));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::MARKET_NOT_OPEN);
}

#[test]
fn refused_on_a_market_settled_no() {
    // Without the settlement, observe would record the pause that follows it.
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle_to(&mut env, &m.crank, &m.mint, STATE_NO_WON);
    warp_by(&mut env, 60);
    pause(&mut env);
    assert!(config_fields(&env).shows_halt(m.created_at));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::MARKET_NOT_OPEN);
    assert_eq!(market(&env, &m.mint).state, STATE_NO_WON);
}

#[test]
fn refused_on_a_market_cancelled_one_sided() {
    let mut env = setup();
    let m = launch_one_sided(&mut env);
    warp_to(&mut env, m.created_at + BETTING_SECONDS);
    settle_to(&mut env, &m.crank, &m.mint, STATE_CANCELLED_ONE_SIDED);
    warp_by(&mut env, 60);
    pause(&mut env);
    assert!(config_fields(&env).shows_halt(m.created_at));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::MARKET_NOT_OPEN);
    assert_eq!(market(&env, &m.mint).state, STATE_CANCELLED_ONE_SIDED);
}

#[test]
fn refused_on_a_market_cancelled_halted() {
    // Nobody observed the pause; settle cancels on the settings alone. observe would now
    // record the halt, but the market is settled.
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 3_600);
    pause(&mut env);
    warp_to(&mut env, m.created_at + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle_to(&mut env, &m.crank, &m.mint, STATE_CANCELLED_HALTED);
    assert_eq!(marks(&env, &m.mint), (0, 0));
    observe_refused(&mut env, &m.crank, &m.mint, gm_err::MARKET_NOT_OPEN);
}
