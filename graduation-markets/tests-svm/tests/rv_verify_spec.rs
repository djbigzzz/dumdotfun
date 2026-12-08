//! rv_verify_spec (second, independent check of the "spec" reviewer's findings).
//!
//! Each test varies a claim of the reviewer (S-1, S-2, S-6) or attacks an item of his
//! "checked and sound" list that he only reasoned (the halt rule against the launchpad's
//! pause state machine). Every state is reached by real launchpad transactions; nothing
//! is written into any account by hand. The devnet-binary check of S-4 is a scratch run
//! (target/scratch/rv_verify_spec), not a test here.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// One token = 10^6 base units (the launchpad's 6 decimals).
const TOKEN: u64 = 1_000_000;

fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

fn one_signature_fee(env: &mut Env) -> u64 {
    let a = wallet(env, SOL);
    let b = wallet(env, SOL);
    send(env, &[ix_transfer_sol(&a.pubkey(), &b.pubkey(), 1)], &a, &[])
        .expect("a plain transfer")
        .fee
}

/// Leaves exactly `target` lamports in `who`'s wallet (the transfer's own fee included).
fn set_balance_exactly(env: &mut Env, who: &Keypair, target: u64) {
    let sink = wallet(env, SOL);
    let fee = one_signature_fee(env);
    let held = balance(env, &who.pubkey());
    let excess = held - fee - target;
    send(env, &[ix_transfer_sol(&who.pubkey(), &sink.pubkey(), excess)], who, &[]).expect("moving the excess away");
    assert_eq!(balance(env, &who.pubkey()), target);
}

// ---------------------------------------------------------------------------------------
// S-1: accounts that 2.6 marks writable, passed read-only
// ---------------------------------------------------------------------------------------

/// S-1 varied: the reviewer used a fresh token for "new position read-only" (market new
/// too). Here: an EXISTING market with a NEW position read-only; a new market whose
/// address already holds more than MARKET_RESERVE (so Anchor sends no lamports and only
/// allocates and assigns); and a new market read-only with side 0 (so the runtime's
/// refusal comes before row 1 of the table). Each is refused with the runtime's
/// PrivilegeEscalation (no custom code, so not 2000) and creates nothing.
#[test]
fn rv_verify_spec_s1_read_only_new_accounts_in_three_more_shapes() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (gifted, _) = launch(&mut env);
    let (fresh, _) = launch(&mut env);
    let first = wallet(&mut env, SOL);
    let newcomer = wallet(&mut env, SOL);
    let giver = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &first, &mint, YES, MIN_BET);
    send(&mut env, &[ix_transfer_sol(&giver.pubkey(), &market_address(&gifted), MARKET_RESERVE + 1)], &giver, &[])
        .expect("gift");

    let cases: Vec<(&str, Address, usize, u8)> = vec![
        ("existing market, new position read-only", mint, 5, YES),
        ("pre-funded new market read-only", gifted, 4, YES),
        ("new market read-only, side 0", fresh, 4, 0),
    ];
    for (what, target, index, side) in cases {
        let mut ix = ix_bet(&newcomer.pubkey(), &target, side, MIN_BET);
        ix.accounts[index].is_writable = false;
        let market_before = env.svm.get_account(&market_address(&target));
        let position_before = env.svm.get_account(&position_of(&target, &newcomer.pubkey()));
        let e = send(&mut env, &[ix], &newcomer, &[]).expect_err(what);
        println!("{what:<45} {:?}", e.error);
        assert_eq!(e.custom_code(), None, "{what}: not a custom code, so not Anchor's 2000");
        assert!(format!("{:?}", e.error).contains("PrivilegeEscalation"), "{what}: {:?}", e.error);
        assert_eq!(env.svm.get_account(&market_address(&target)), market_before, "{what}: market unchanged");
        assert_eq!(env.svm.get_account(&position_of(&target, &newcomer.pubkey())), position_before, "{what}: position unchanged");
    }
    // The same bets with the right flags go through.
    bet_ok(&mut env, &newcomer, &mint, YES, MIN_BET);
    bet_ok(&mut env, &newcomer, &gifted, YES, MIN_BET);
}

// ---------------------------------------------------------------------------------------
// S-2: "half sold closes betting for good", as 0.2, 1.1 and 4.6 step 5 said at the review
// ---------------------------------------------------------------------------------------

/// S-2, shown with real trades only: a purchase takes the curve below half (a bet is
/// refused, 6006), the buyer sells part back (above half again) and the next bet is
/// ACCEPTED: betting re-opened. Only after `observe` has set `half_sold_seen` does no sale
/// re-open it.
#[test]
fn rv_verify_spec_s2_a_sale_back_above_half_reopens_betting_until_observe() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let yes = wallet(&mut env, SOL);
    let no = wallet(&mut env, SOL);
    let crank = wallet(&mut env, SOL);
    let whale = wallet(&mut env, 100 * SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &yes, &mint, YES, MIN_BET);

    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    assert!(curve_fields(&env, &mint).real_token_reserves < MIN_TOKENS_LEFT);
    gm_fails_with(bet(&mut env, &no, &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_PROGRESS);

    sell_tokens(&mut env, &whale, &mint, 5_000_000 * TOKEN);
    assert!(curve_fields(&env, &mint).real_token_reserves >= MIN_TOKENS_LEFT);
    assert_eq!(market(&env, &mint).half_sold_seen, 0, "nobody sent observe");
    bet_ok(&mut env, &no, &mint, NO, 200_000_000);
    println!("bet accepted after the curve had been more than half sold: betting re-opened");

    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    observe(&mut env, &crank, &mint).expect("observe marks half");
    sell_tokens(&mut env, &whale, &mint, 5_000_000 * TOKEN);
    assert!(curve_fields(&env, &mint).real_token_reserves >= MIN_TOKENS_LEFT);
    gm_fails_with(bet(&mut env, &no, &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_PROGRESS);
}

// ---------------------------------------------------------------------------------------
// S-6 (a): which refusal a bettor who cannot pay gets
// ---------------------------------------------------------------------------------------

/// S-6 (a) varied. DESIGN 2.6 says a bettor who cannot pay is refused by the System
/// program's transfer (custom error 1), outside the table. What happens:
/// (i) cannot pay a NEW POSITION on an existing market: error 1 from Anchor's
///     create_account, even with side 0 (before row 1), nothing created;
/// (ii) can pay the position but not the stake: side 0 gets InvalidSide (the table runs
///     first) and a valid bet gets error 1 from the stake transfer (after the table);
/// (iii) can pay everything but would keep a non-zero balance below the rent-exempt
///     minimum of an empty account: refused by the runtime with InsufficientFundsForRent,
///     a transaction error with no custom code, which neither 2.6 nor 2.12 listed at the
///     review (both do now).
#[test]
fn rv_verify_spec_s6a_which_refusal_a_bettor_who_cannot_pay_gets() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let first = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &first, &mint, YES, MIN_BET);
    let fee = one_signature_fee(&mut env);
    let rent = position_rent(&env);

    // (i) one lamport short of the position's rent.
    let poor = wallet(&mut env, SOL);
    set_balance_exactly(&mut env, &poor, rent + fee - 1);
    gm_fails_with(bet(&mut env, &poor, &mint, 0, 0), gm_err::SYSTEM_INSUFFICIENT_LAMPORTS);
    assert!(try_position(&env, &mint, &poor.pubkey()).is_none());

    // (ii) the position's rent, but one lamport short of the smallest stake.
    let short = wallet(&mut env, SOL);
    set_balance_exactly(&mut env, &short, rent + fee + MIN_BET - 1);
    gm_fails_with(bet(&mut env, &short, &mint, 0, MIN_BET), gm_err::INVALID_SIDE);
    gm_fails_with(bet(&mut env, &short, &mint, NO, MIN_BET), gm_err::SYSTEM_INSUFFICIENT_LAMPORTS);
    assert!(try_position(&env, &mint, &short.pubkey()).is_none());

    // (iii) wallets with an existing position, each left after the bet with: 1 lamport,
    // the minimum of an empty account minus one lamport, and exactly that minimum.
    let stake = 100_000_000;
    let keep = rent_for(&env, 0);
    for (left, accepted) in [(1u64, false), (keep - 1, false), (keep, true)] {
        let w = wallet(&mut env, SOL);
        bet_ok(&mut env, &w, &mint, NO, MIN_BET);
        set_balance_exactly(&mut env, &w, stake + fee + left);
        if accepted {
            bet_ok(&mut env, &w, &mint, NO, stake);
            assert_eq!(balance(&env, &w.pubkey()), keep);
            continue;
        }
        let before = position(&env, &mint, &w.pubkey());
        let pool_before = market(&env, &mint).no_pool;
        let e = bet(&mut env, &w, &mint, NO, stake).expect_err("a wallet left with dust");
        println!("wallet left with {left} lamports: {:?}, custom code {:?}", e.error, e.custom_code());
        assert_eq!(e.custom_code(), None, "not the System program's error 1");
        assert!(format!("{:?}", e.error).contains("InsufficientFundsForRent"), "{:?}", e.error);
        assert_eq!(position(&env, &mint, &w.pubkey()), before);
        assert_eq!(market(&env, &mint).no_pool, pool_before);
    }
}

// ---------------------------------------------------------------------------------------
// S-6 (b): SOL sent to a market's address before the market exists
// ---------------------------------------------------------------------------------------

/// S-6 (b) varied: a gift ABOVE MARKET_RESERVE to a market's address before the first
/// bet. The first bettor then pays nothing for the market (only the position's rent and
/// the stake); the market keeps the gift for ever; payouts are those of the table.
#[test]
fn rv_verify_spec_s6b_a_gift_above_the_reserve_makes_the_market_free_for_its_first_bettor() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let giver = wallet(&mut env, SOL);
    let a = wallet(&mut env, SOL);
    let b = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let gift = MARKET_RESERVE + 123_456;
    send(&mut env, &[ix_transfer_sol(&giver.pubkey(), &market_address(&mint), gift)], &giver, &[]).expect("gift");
    let held = balance(&env, &a.pubkey());
    let tx = bet(&mut env, &a, &mint, YES, 100_000_000).expect("first bet");
    assert_eq!(held - balance(&env, &a.pubkey()), 100_000_000 + position_rent(&env) + tx.fee, "no market cost at all");
    bet_ok(&mut env, &b, &mint, NO, 50_000_000);
    assert_eq!(balance(&env, &market_address(&mint)), gift + 150_000_000);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &giver, &mint).expect("settle NO");
    assert_eq!(claim_ok(&mut env, &b, &mint).0, 150_000_000);
    assert_eq!(claim_ok(&mut env, &a, &mint).0, 0);
    assert_eq!(balance(&env, &market_address(&mint)), gift, "the gift stays");
}

// ---------------------------------------------------------------------------------------
// Attack on a reasoned item: the halt rule of 2.5 against the launchpad's pause machine
// ---------------------------------------------------------------------------------------

/// The reviewer reasoned (no test) that "paused_at moves forward only" and that no path
/// makes the halt test miss a pause that touched the token's life. The least obvious path:
/// a pause that LAPSED by itself after 30 days with its flag still set. A token created
/// after the lapse is open for bets (the old pause began before it); the admin lifting the
/// lapsed pause changes nothing; a new pause a day later (the launchpad's minimum open
/// time) writes a new `paused_at`, which the program sees at once: bet refused (6008),
/// observe marks it, and the market, two-sided, ends "cancelled, launchpad halted".
#[test]
fn rv_verify_spec_halt_rule_after_a_pause_that_lapsed_with_its_flag_set() {
    let mut env = setup();
    let p0 = now(&env);
    pause(&mut env);
    let lapse = dumfun::config(&env.svm).paused_at + dumfun::MAX_PAUSE_SECONDS;
    // Create the token one hour before the launchpad would accept a new pause.
    warp_to(&mut env, lapse + dumfun::MAX_REQUIRED_OPEN_SECONDS - 3_600);
    assert!(dumfun::config(&env.svm).paused, "the flag is still set: the pause lapsed by itself");
    let (mint, t0) = launch(&mut env);
    assert!(t0 > p0 && !config_fields(&env).shows_halt(t0), "the old pause began before the token");
    let y = wallet(&mut env, SOL);
    let n = wallet(&mut env, SOL);
    let crank = wallet(&mut env, SOL);
    bet_ok(&mut env, &y, &mint, YES, MIN_BET);

    // The admin lifts the lapsed pause: trading has been open since the lapse; no halt.
    let resume_at = schedule_unpause(&mut env);
    assert_eq!(resume_at, lapse);
    assert!(!config_fields(&env).shows_halt(t0));
    bet_ok(&mut env, &n, &mint, NO, MIN_BET);

    // A new pause as soon as the launchpad allows it.
    warp_to(&mut env, lapse + dumfun::MAX_REQUIRED_OPEN_SECONDS);
    pause(&mut env);
    assert_eq!(config_fields(&env).paused_at, now(&env));
    assert!(config_fields(&env).shows_halt(t0));
    gm_fails_with(bet(&mut env, &n, &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_HALTED);
    observe(&mut env, &crank, &mint).expect("observe marks the halt");
    assert_eq!(market(&env, &mint).halt_seen, 1);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &crank, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_CANCELLED_HALTED);
}
