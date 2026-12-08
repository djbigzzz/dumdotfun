//! never_trades (DESIGN.md 3.2, rules in 2.6, 2.9, 2.13 M7): a token nobody ever buys.
//!
//! Bets on both sides, the token's limit (7 days for a token created after `setup()`)
//! passes, NO wins and is paid; bets on one side only: stakes
//! return; no bet at all: there is no market account, and `settle` and `observe` fail
//! with Anchor's 3012. Tests named `extra_` are cases the row does not list.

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

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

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

/// The curve has never been traded: every curve token unsold, no SOL in it, never sold out.
fn assert_untouched_curve(env: &Env, mint: &Address) {
    let c = dumfun::curve_state(&env.svm, mint);
    assert_eq!(c.real_token_reserves, dumfun::CURVE_SUPPLY, "no token was ever bought");
    assert_eq!(c.real_sol_reserves, 0, "no SOL in the curve");
    assert_eq!(c.completed_at, 0, "never sold out");
    assert!(!c.complete && !c.migrated);
}

/// A token created without a first purchase; returns (mint, created_at).
fn launch_untraded(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, CREATOR_START);
    let launch = create_token(env, &creator, None);
    assert!(launch.first_buy.is_none());
    assert_eq!(outcome_seconds(launch.created_at), OUTCOME_SECONDS, "a new token: 7 days");
    assert_untouched_curve(env, &launch.mint);
    (launch.mint, launch.created_at)
}

/// `settle` that must succeed with `state`: `state` and `settled_at` = now change and
/// nothing else; no SOL moves (the payer pays only the fee); one `MarketSettled` event
/// (DESIGN 2.12) with the pools, `completed_at` = 0 and the clock.
fn settle_ok(env: &mut Env, payer: &Keypair, mint: &Address, state: u8) -> TxOk {
    let market_addr = market_address(mint);
    let before = market(env, mint);
    assert_eq!(before.state, STATE_OPEN);
    let market_lamports = balance(env, &market_addr);
    let payer_lamports = balance(env, &payer.pubkey());

    let tx = settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));

    let t = now(env);
    assert_eq!(
        market(env, mint),
        MarketAccount { state, settled_at: t, ..before.clone() },
        "settle writes state and settled_at, nothing else"
    );
    assert_eq!(balance(env, &market_addr), market_lamports, "settle moves no SOL");
    assert_eq!(balance(env, &payer.pubkey()), payer_lamports - tx.fee, "the payer pays only the fee");

    let ev = events(&tx.logs, "MarketSettled");
    assert_eq!(ev.len(), 1, "one MarketSettled event\n{tx:?}");
    let e = &ev[0];
    assert_eq!(e.len(), 32 + 32 + 1 + 8 + 8 + 8 + 8, "MarketSettled layout");
    assert_eq!(read_address(e, 0), market_addr);
    assert_eq!(read_address(e, 32), *mint);
    assert_eq!(e[64], state);
    assert_eq!((read_u64(e, 65), read_u64(e, 73)), (before.yes_pool, before.no_pool));
    assert_eq!(read_u64(e, 81) as i64, 0, "completed_at: never sold out");
    assert_eq!(read_u64(e, 89) as i64, t, "timestamp");
    tx
}

/// An instruction of this program that must be refused with `code`; the market address
/// (data and lamports) is unchanged and the payer loses only the network fee.
fn refused(env: &mut Env, payer: &Keypair, mint: &Address, result: impl FnOnce(&mut Env) -> TxResult, code: u32) {
    let market_addr = market_address(mint);
    let before = raw(env, &market_addr);
    let payer_lamports = balance(env, &payer.pubkey());
    let err = gm_fails_with(result(env), code);
    assert_eq!(raw(env, &market_addr), before, "a refusal changes nothing");
    assert_eq!(balance(env, &payer.pubkey()), payer_lamports - err.fee, "only the fee is charged");
}

fn settle_refused(env: &mut Env, payer: &Keypair, mint: &Address, code: u32) {
    refused(env, payer, mint, |env| settle(env, payer, mint), code);
}

fn observe_refused(env: &mut Env, payer: &Keypair, mint: &Address, code: u32) {
    refused(env, payer, mint, |env| observe(env, payer, mint), code);
}

/// A bettor and every network fee he paid.
struct Bettor {
    key: Keypair,
    yes: u64,
    no: u64,
    fees: u64,
    created_market: bool,
}

fn place(env: &mut Env, mint: &Address, yes: u64, no: u64) -> Bettor {
    let key = wallet(env, BETTOR_START);
    let created_market = try_market(env, mint).is_none();
    let mut fees = 0;
    if yes > 0 {
        fees += bet_ok(env, &key, mint, YES, yes).fee;
    }
    if no > 0 {
        fees += bet_ok(env, &key, mint, NO, no).fee;
    }
    Bettor { key, yes, no, fees, created_market }
}

/// Every bettor claims (claim_ok checks each against the table of 2.6); then every final
/// balance is exact, every position is closed, and the market keeps its creation cost
/// plus the dust. Returns the total paid.
fn claim_all_and_check(env: &mut Env, mint: &Address, bettors: &mut [Bettor], expected: &[u64], market_cost: u64) -> u64 {
    let market_addr = market_address(mint);
    let mut total = 0;
    for (b, want) in bettors.iter_mut().zip(expected) {
        warp_by(env, 30);
        let (paid, tx) = claim_ok(env, &b.key, mint);
        assert_eq!(paid, *want, "the hand-computed amount");
        b.fees += tx.fee;
        total += paid;
    }
    let m = market(env, mint);
    assert_eq!(m.paid_out, total);
    assert!(m.paid_out <= m.yes_pool + m.no_pool, "M4");
    let dust = m.yes_pool + m.no_pool - m.paid_out;
    assert_eq!(balance(env, &market_addr), market_cost + dust, "the market keeps its reserve and the dust");
    assert!(balance(env, &market_addr) >= MARKET_RESERVE);
    for (b, paid) in bettors.iter().zip(expected) {
        let me = b.key.pubkey();
        assert!(try_position(env, mint, &me).is_none(), "the position is closed");
        assert_eq!(balance(env, &position_of(mint, &me)), 0);
        let creation = if b.created_market { market_cost } else { 0 };
        assert_eq!(
            balance(env, &me),
            BETTOR_START - b.yes - b.no - creation - b.fees + paid,
            "final balance of a bettor"
        );
    }
    total
}

// ---------------------------------------------------------------------------------------
// Bets on both sides: NO wins
// ---------------------------------------------------------------------------------------

#[test]
fn two_sided_market_on_a_token_nobody_buys_ends_no_and_pays_the_no_side() {
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let market_cost = market_creation_cost(&env);

    // A: YES 0.2. B: NO 0.1. C: YES 0.05 and NO 0.07 (one wallet on both sides).
    // YES pool 0.25 SOL, NO pool 0.17 SOL.
    warp_to(&mut env, t0 + 300);
    let mut bettors = vec![
        place(&mut env, &mint, 200_000_000, 0),
        place(&mut env, &mint, 0, 100_000_000),
        place(&mut env, &mint, 50_000_000, 70_000_000),
    ];
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (250_000_000, 170_000_000));
    assert_eq!(balance(&env, &market_address(&mint)), market_cost + 420_000_000);
    assert_eq!(m.created_at, t0);

    // Nothing ever happens on the curve: observe has nothing to record, settle is early.
    for t in [
        t0 + 3_600,
        t0 + BETTING_SECONDS,
        t0 + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS,
        t0 + OUTCOME_SECONDS - 1,
        t0 + OUTCOME_SECONDS,
    ] {
        warp_to(&mut env, t);
        observe_refused(&mut env, &crank, &mint, gm_err::NOTHING_TO_MARK);
        settle_refused(&mut env, &crank, &mint, gm_err::TOO_EARLY);
    }
    // The deadline (7 days) and 59 seconds: still too early; 60 seconds: NO.
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    settle_refused(&mut env, &crank, &mint, gm_err::TOO_EARLY);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_untouched_curve(&env, &mint);
    settle_ok(&mut env, &crank, &mint, STATE_NO_WON);
    assert_eq!(market(&env, &mint).settled_at, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle_refused(&mut env, &crank, &mint, gm_err::MARKET_NOT_OPEN);

    // By hand, from the table of 2.6 (YES pool 250,000,000, NO pool 170,000,000):
    //   NO 100,000,000: 100,000,000 + floor(100,000,000 x 250,000,000 / 170,000,000)
    //                 = 100,000,000 + 147,058,823 = 247,058,823
    //   NO  70,000,000:  70,000,000 + floor( 70,000,000 x 250,000,000 / 170,000,000)
    //                 =  70,000,000 + 102,941,176 = 172,941,176 (C; C's YES 0.05 is lost)
    //   A (YES only): 0 and the position's rent back. Sum 419,999,999: one lamport dust.
    let expected = [0u64, 247_058_823, 172_941_176];
    let total = claim_all_and_check(&mut env, &mint, &mut bettors, &expected, market_cost);
    assert_eq!(total, 419_999_999);
    let m = market(&env, &mint);
    assert_eq!((m.state, m.yes_pool, m.no_pool), (STATE_NO_WON, 250_000_000, 170_000_000));
    assert_untouched_curve(&env, &mint);
}

#[test]
fn extra_wallet_on_both_sides_of_an_untraded_token_gets_its_no_share_only() {
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let market_cost = market_creation_cost(&env);
    // A: YES 0.1 and NO 0.03; B: NO 0.09. YES pool 0.1, NO pool 0.12.
    let mut bettors = vec![
        place(&mut env, &mint, 100_000_000, 30_000_000),
        place(&mut env, &mint, 0, 90_000_000),
    ];
    let p = position(&env, &mint, &bettors[0].key.pubkey());
    assert_eq!((p.yes_amount, p.no_amount), (100_000_000, 30_000_000));
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS + 3_600);
    settle_ok(&mut env, &crank, &mint, STATE_NO_WON);
    //   A: 30,000,000 + floor(30,000,000 x 100,000,000 / 120,000,000) = 55,000,000
    //   B: 90,000,000 + floor(90,000,000 x 100,000,000 / 120,000,000) = 165,000,000
    let total = claim_all_and_check(&mut env, &mint, &mut bettors, &[55_000_000, 165_000_000], market_cost);
    assert_eq!(total, 220_000_000, "the pools divide exactly: no dust");
}

// ---------------------------------------------------------------------------------------
// Bets on one side only: stakes return
// ---------------------------------------------------------------------------------------

fn one_sided_returns_stakes(side: u8) {
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let market_cost = market_creation_cost(&env);
    let (a, b) = (120_000_000u64, 35_000_000u64);
    let mut bettors = if side == YES {
        vec![place(&mut env, &mint, a, 0), place(&mut env, &mint, b, 0)]
    } else {
        vec![place(&mut env, &mint, 0, a), place(&mut env, &mint, 0, b)]
    };

    // Before betting has closed (6 hours, nothing else happened) a one-sided market waits.
    warp_to(&mut env, t0 + 3_600);
    settle_refused(&mut env, &crank, &mint, gm_err::TOO_EARLY);
    warp_to(&mut env, t0 + BETTING_SECONDS - 1);
    settle_refused(&mut env, &crank, &mint, gm_err::TOO_EARLY);
    // At 6 hours to the second: cancelled, one side had no bets.
    warp_to(&mut env, t0 + BETTING_SECONDS);
    settle_ok(&mut env, &crank, &mint, STATE_CANCELLED_ONE_SIDED);
    assert_eq!(market(&env, &mint).settled_at, t0 + BETTING_SECONDS);

    // Every stake comes back in full.
    let total = claim_all_and_check(&mut env, &mint, &mut bettors, &[a, b], market_cost);
    assert_eq!(total, a + b);
    let m = market(&env, &mint);
    assert_eq!(m.paid_out, m.yes_pool + m.no_pool, "no dust in a cancelled market");
    assert_eq!(balance(&env, &market_address(&mint)), market_cost);
    assert_untouched_curve(&env, &mint);
}

#[test]
fn yes_bets_only_on_a_token_nobody_buys_return_every_stake() {
    one_sided_returns_stakes(YES);
}

#[test]
fn no_bets_only_on_a_token_nobody_buys_return_every_stake() {
    one_sided_returns_stakes(NO);
}

#[test]
fn extra_one_sided_market_settled_after_the_deadline_is_still_cancelled_not_no() {
    // Line 1 of the settle table comes before line 4: NO bets alone never win anything.
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let market_cost = market_creation_cost(&env);
    let mut bettors = vec![place(&mut env, &mint, 0, 80_000_000)];
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS + 86_400);
    settle_ok(&mut env, &crank, &mint, STATE_CANCELLED_ONE_SIDED);
    claim_all_and_check(&mut env, &mint, &mut bettors, &[80_000_000], market_cost);
}

// ---------------------------------------------------------------------------------------
// No bet at all: no market
// ---------------------------------------------------------------------------------------

#[test]
fn no_bet_at_all_no_market_account_and_settle_and_observe_fail_with_3012() {
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let market_addr = market_address(&mint);
    for t in [
        t0,
        t0 + 3_600,
        t0 + BETTING_SECONDS,
        t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS,
        t0 + 30 * 86_400,
    ] {
        warp_to(&mut env, t);
        assert!(env.svm.get_account(&market_addr).map_or(true, |a| a.lamports == 0));
        assert!(try_market(&env, &mint).is_none(), "no market account");
        settle_refused(&mut env, &crank, &mint, gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
        observe_refused(&mut env, &crank, &mint, gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
    }
    assert_eq!(balance(&env, &market_addr), 0);
    assert_untouched_curve(&env, &mint);
}

#[test]
fn extra_no_bet_at_all_claim_fails_with_3012_too() {
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let somebody = wallet(&mut env, CRANK_START);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let me = somebody.pubkey();
    refused(&mut env, &somebody, &mint, |env| claim(env, &somebody, &mint), gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
    assert_eq!(balance(&env, &position_of(&mint, &me)), 0);
}

#[test]
fn extra_a_bet_refused_after_six_hours_creates_no_market() {
    // Nobody bet in time: the first bet after 6 hours is refused and leaves no account
    // behind, so the token stays without a market.
    let mut env = setup();
    let (mint, t0) = launch_untraded(&mut env);
    let crank = wallet(&mut env, CRANK_START);
    let late = wallet(&mut env, BETTOR_START);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    let err = gm_fails_with(bet(&mut env, &late, &mint, YES, MIN_BET), gm_err::BETTING_CLOSED_TIME);
    assert_eq!(balance(&env, &late.pubkey()), BETTOR_START - err.fee, "only the fee is charged");
    assert!(try_market(&env, &mint).is_none());
    assert_eq!(balance(&env, &market_address(&mint)), 0);
    assert_eq!(balance(&env, &position_of(&mint, &late.pubkey())), 0);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle_refused(&mut env, &crank, &mint, gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
}
