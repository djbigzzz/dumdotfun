//! rv_verify_launchpad: the independent check of the launchpad-lens review (rv_launchpad.rs).
//! Each test re-runs one claim of that review with other numbers or another order of steps,
//! or checks a fix it proposes. Every test passes when what its name says is true.
//!
//! Direct writes of account bytes: only in the I-1 test, which runs the devnet binary next
//! to the tested binary against FAKE launchpad accounts (the devnet launchpad is not loaded;
//! its two accounts are written as bytes at the devnet addresses, and the same bytes at the
//! default addresses for the tested binary). Everything else is reached by real launchpad
//! and graduation_markets transactions; the clock is moved with the helper module's warps.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// One million tokens in base units (6 decimals).
const MILLION_TOKENS: u64 = 1_000_000_000_000;
/// DESIGN 4.1: "buy what is left" = the quoted cost plus 0.01 SOL.
const PAGE_MARGIN: u64 = 10_000_000;
/// The launchpad's hard cap on its fee (curve.rs MAX_FEE_BPS).
const LAUNCHPAD_MAX_FEE_BPS: u16 = 200;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// Smallest `sol_in` for which the launchpad's own quote sells the curve out at `fee_bps`.
fn smallest_completing_budget(r: dumfun::curve::Reserves, fee_bps: u16) -> u64 {
    let completes = |b: u64| matches!(dumfun::curve::quote_buy(r, b, fee_bps), Ok(q) if q.completes);
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    assert!(completes(hi));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if completes(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// DESIGN 4.1's "buy what is left", with the budget computed for `budget_fee_bps`: budget =
/// the smallest completing budget at that fee plus 0.01 SOL; `min_tokens_out` = what is left
/// minus 1% (the default slippage). The page uses the fee in force; the fix proposed for L-1
/// uses the launchpad's highest fee.
fn page_params(env: &Env, mint: &Address, budget_fee_bps: u16) -> (u64, u64) {
    let r = dumfun::curve_state(&env.svm, mint).reserves();
    let left = r.real_token;
    (smallest_completing_budget(r, budget_fee_bps) + PAGE_MARGIN, left - left / 100)
}

/// Fewest tokens whose sale back to the curve takes at least `lamports` out of it.
fn tokens_worth(env: &Env, mint: &Address, lamports: u64) -> u64 {
    let r = dumfun::curve_state(&env.svm, mint).reserves();
    let fee = dumfun::config(&env.svm).fee_bps;
    let enough = |t: u64| matches!(dumfun::curve::quote_sell(r, t, fee), Ok(q) if q.sol_from_curve >= lamports);
    let (mut lo, mut hi) = (0u64, (dumfun::CURVE_SUPPLY - r.real_token).min(50 * MILLION_TOKENS));
    assert!(enough(hi));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if enough(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// Fewest tokens whose sale, landing in front, stops a purchase with budget `budget` from
/// selling the curve out (at the fee in force).
fn tokens_that_block(env: &Env, mint: &Address, budget: u64) -> u64 {
    let r = dumfun::curve_state(&env.svm, mint).reserves();
    let fee = dumfun::config(&env.svm).fee_bps;
    let blocks = |t: u64| match dumfun::curve::quote_sell(r, t, fee) {
        Ok(s) => !matches!(dumfun::curve::quote_buy(s.reserves_after, budget, fee), Ok(q) if q.completes),
        Err(_) => false,
    };
    let (mut lo, mut hi) = (0u64, (dumfun::CURVE_SUPPLY - r.real_token).min(50 * MILLION_TOKENS));
    assert!(blocks(hi));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if blocks(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// `settle` that must succeed with `state`.
fn settle_to(env: &mut Env, payer: &Keypair, mint: &Address, state: u8) {
    settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_eq!(market(env, mint).state, state, "settled state");
}

/// The guardian keeps a hold that ends at `end` in force past `until`: a minute before each
/// three-day hold lapses it signs a new one. Returns the end of the last hold. One hold
/// lasts three days and a token's limit is 7 days, so a hold that must stand at a new
/// token's deadline has to be renewed.
fn keep_hold_up_past(env: &mut Env, mut end: i64, until: i64) -> i64 {
    while end <= until {
        warp_to(env, end - 60);
        end = hold_by_guardian(env);
        assert_eq!(end, now(env) + dumfun::GRADUATION_HOLD_SECONDS);
    }
    end
}

/// Whether the launchpad's graduation hold is in force at this moment (not only recorded).
fn hold_in_force(env: &Env) -> bool {
    dumfun::config(&env.svm).graduation_hold_until > now(env)
}

/// A token with a two-sided market (0.25 SOL on YES, 0.25 SOL on NO, bet in the launch
/// second). The NO bettor also bought tokens for `no_holder_buys` lamports at minute 10,
/// like any early buyer. At hour 7 a whale leaves 100 million tokens on the curve and the
/// crank's `observe` records "half sold". A buyer with 100 SOL is ready.
struct Race {
    env: Env,
    mint: Address,
    created_at: i64,
    yes: Keypair,
    no: Keypair,
    crank: Keypair,
    buyer: Keypair,
}

fn race(no_holder_buys: u64) -> Race {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let yes = wallet(&mut env, SOL);
    let no = wallet(&mut env, SOL + 2 * no_holder_buys);
    bet_ok(&mut env, &yes, &launch.mint, YES, 250_000_000);
    bet_ok(&mut env, &no, &launch.mint, NO, 250_000_000);
    warp_to(&mut env, launch.created_at + 600);
    if no_holder_buys > 0 {
        buy_sol(&mut env, &no, &launch.mint, no_holder_buys);
    }
    warp_to(&mut env, launch.created_at + 7 * 3_600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &whale, &launch.mint, 100 * MILLION_TOKENS).expect("100M tokens left");
    let crank = wallet(&mut env, SOL);
    observe(&mut env, &crank, &launch.mint).unwrap();
    assert_eq!(market(&env, &launch.mint).half_sold_seen, 1);
    let buyer = wallet(&mut env, 100 * SOL);
    Race { env, mint: launch.mint, created_at: launch.created_at, yes, no, crank, buyer }
}

/// Sends the page's "buy what is left" with the given parameters; returns whether it was
/// accepted. A refusal must be the launchpad's slippage check.
fn page_buy(s: &mut Race, budget: u64, min_out: u64) -> bool {
    let ixs = ixs_buy(&s.buyer.pubkey(), &s.mint, budget, min_out);
    match send(&mut s.env, &ixs, &s.buyer, &[]) {
        Ok(_) => true,
        Err(e) => {
            assert_eq!(e.custom_code(), Some(dumfun::err::SLIPPAGE_EXCEEDED), "{e:?}");
            false
        }
    }
}

// ---------------------------------------------------------------------------------------
// L-1: the admin's fee raise in front of the completing purchase
// ---------------------------------------------------------------------------------------

/// L-1, against the section 6 row "A race at the deadline": the same effect as the admin's
/// fee raise, with no key at all. The NO bettor, who holds tokens like any early buyer,
/// sells about 0.02 SOL of them in front of each of the page's "buy what is left" purchases
/// in the last three seconds. Every attempt falls short (the curve keeps tokens), and,
/// unlike the fee lever, he can repeat it on every retry. The deadline second's sell-out is
/// a NO. Counterfactual in a twin sandbox: the same purchase at deadline - 3 with nobody in
/// front sells out and the market is YES.
#[test]
fn rv_verify_launchpad_l1_a_no_holder_blocks_every_page_purchase_with_a_small_sale() {
    let mut base = race(300_000_000);
    let d = base.created_at + OUTCOME_SECONDS;
    warp_to(&mut base.env, d - 3);
    let (budget, min_out) = page_params(&base.env, &base.mint, SETUP_FEE_BPS);
    assert!(page_buy(&mut base, budget, min_out));
    assert_eq!(curve_fields(&base.env, &base.mint).completed_at, d - 3);
    settle_to(&mut base.env, &base.crank, &base.mint, STATE_YES_WON);

    let mut s = race(300_000_000);
    assert_eq!(s.created_at, base.created_at);
    let mut fees = 0u64;
    let mut taken = 0u64;
    for t in [d - 3, d - 2, d - 1] {
        warp_to(&mut s.env, t);
        // The page quotes, the buyer signs; the holder's sale lands first.
        let (budget, min_out) = page_params(&s.env, &s.mint, SETUP_FEE_BPS);
        let tokens = tokens_worth(&s.env, &s.mint, 2 * PAGE_MARGIN);
        let sold = sell_tokens(&mut s.env, &s.no, &s.mint, tokens);
        fees += sold.quote.fee;
        taken += sold.quote.sol_to_seller;
        let accepted = page_buy(&mut s, budget, min_out);
        let cf = curve_fields(&s.env, &s.mint);
        assert_eq!(cf.completed_at, 0, "attempt at deadline - {}: not sold out", d - t);
        println!(
            "deadline - {}: holder sold {} base units (0.02 SOL); page purchase {}; {} base units left",
            d - t,
            tokens,
            if accepted { "went through short" } else { "refused (slippage)" },
            cf.real_token_reserves
        );
    }
    println!("the NO holder paid {fees} lamports of launchpad fee and took {taken} lamports out of the curve");
    assert!(fees < 1_000_000, "less than 0.001 SOL of fees for three blocks");

    warp_to(&mut s.env, d);
    sell_out(&mut s.env, &s.buyer, &s.mint);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, d);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s.env, &s.crank, &s.mint, STATE_NO_WON);
    let (no_paid, _) = claim_ok(&mut s.env, &s.no, &s.mint);
    let (yes_paid, _) = claim_ok(&mut s.env, &s.yes, &s.mint);
    assert_eq!((no_paid, yes_paid), (500_000_000, 0));
}

/// L-1, another order of steps: the fee lever used a minute before the deadline. The first
/// page purchase falls short; the page's retry one second later, with the admin's fee raise
/// in front of it again, still sells out (1% of what is left is less than the 0.01 SOL
/// margin): YES. So against the page the lever wins only the very last attempt. Against a
/// client that sends an exact `min_tokens_out`, every attempt is refused outright and the
/// admin can repeat the trick each time (second sandbox).
#[test]
fn rv_verify_launchpad_l1_the_fee_lever_wins_only_the_last_attempt_against_the_page() {
    let mut s = race(0);
    let d = s.created_at + OUTCOME_SECONDS;
    warp_to(&mut s.env, d - 60);
    let (budget, min_out) = page_params(&s.env, &s.mint, SETUP_FEE_BPS);
    set_launchpad_fee(&mut s.env, LAUNCHPAD_MAX_FEE_BPS);
    assert!(page_buy(&mut s, budget, min_out), "goes through short");
    set_launchpad_fee(&mut s.env, SETUP_FEE_BPS);
    let left = curve_fields(&s.env, &s.mint).real_token_reserves;
    assert!(left > 0);
    warp_to(&mut s.env, d - 59);
    let (budget, min_out) = page_params(&s.env, &s.mint, SETUP_FEE_BPS);
    set_launchpad_fee(&mut s.env, LAUNCHPAD_MAX_FEE_BPS);
    assert!(page_buy(&mut s, budget, min_out));
    set_launchpad_fee(&mut s.env, SETUP_FEE_BPS);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, d - 59, "the retry sold out");
    println!("first attempt left {left} base units; the retry sold out despite a second fee raise");
    settle_to(&mut s.env, &s.crank, &s.mint, STATE_YES_WON);

    // A client with an exact min_tokens_out: refused every time.
    let mut x = race(0);
    for t in [d - 3, d - 2, d - 1] {
        warp_to(&mut x.env, t);
        let (budget, _) = page_params(&x.env, &x.mint, SETUP_FEE_BPS);
        let exact = curve_fields(&x.env, &x.mint).real_token_reserves;
        set_launchpad_fee(&mut x.env, LAUNCHPAD_MAX_FEE_BPS);
        assert!(!page_buy(&mut x, budget, exact), "refused at deadline - {}", d - t);
        set_launchpad_fee(&mut x.env, SETUP_FEE_BPS);
    }
    assert_eq!(curve_fields(&x.env, &x.mint).completed_at, 0);
}

/// L-1's proposed fix (b): budget a completing purchase for the launchpad's highest fee (2%).
/// (A) the page's budget today and (B) the larger budget cost the buyer exactly the same
/// lamports: the launchpad charges a completing purchase its exact cost plus the fee at the
/// rate in force. (C) With the larger budget the admin's fee raise in front no longer stops
/// the sell-out (YES; the buyer pays the 2% fee). (D) But a NO holder's sale in front, sized
/// to the larger margin (about 0.31 SOL of tokens, about 0.003 SOL of fee), still makes it
/// fall short: the fix removes the fee lever, not the deadline race.
#[test]
fn rv_verify_launchpad_l1_fix_budget_for_the_highest_fee_costs_nothing_beats_the_fee_lever_not_a_sale() {
    let holder_buys = SOL;
    // A
    let mut a = race(holder_buys);
    let d = a.created_at + OUTCOME_SECONDS;
    warp_to(&mut a.env, d - 1);
    let (budget_a, min_a) = page_params(&a.env, &a.mint, SETUP_FEE_BPS);
    let before = balance(&a.env, &a.buyer.pubkey());
    assert!(page_buy(&mut a, budget_a, min_a));
    let spent_a = before - balance(&a.env, &a.buyer.pubkey());
    assert_eq!(curve_fields(&a.env, &a.mint).completed_at, d - 1);
    // B
    let mut b = race(holder_buys);
    warp_to(&mut b.env, d - 1);
    let (budget_b, min_b) = page_params(&b.env, &b.mint, LAUNCHPAD_MAX_FEE_BPS);
    assert!(budget_b > budget_a + 250_000_000, "the larger budget is about 0.3 SOL larger");
    let before = balance(&b.env, &b.buyer.pubkey());
    assert!(page_buy(&mut b, budget_b, min_b));
    let spent_b = before - balance(&b.env, &b.buyer.pubkey());
    assert_eq!(curve_fields(&b.env, &b.mint).completed_at, d - 1);
    println!("budgets {budget_a} / {budget_b} lamports; spent {spent_a} / {spent_b} lamports");
    assert_eq!(spent_a, spent_b, "the larger budget costs the buyer nothing");
    // C
    let mut c = race(holder_buys);
    warp_to(&mut c.env, d - 1);
    let (budget_c, min_c) = page_params(&c.env, &c.mint, LAUNCHPAD_MAX_FEE_BPS);
    set_launchpad_fee(&mut c.env, LAUNCHPAD_MAX_FEE_BPS);
    assert!(page_buy(&mut c, budget_c, min_c));
    set_launchpad_fee(&mut c.env, SETUP_FEE_BPS);
    assert_eq!(curve_fields(&c.env, &c.mint).completed_at, d - 1, "the fee raise no longer stops it");
    settle_to(&mut c.env, &c.crank, &c.mint, STATE_YES_WON);
    // D
    let mut e = race(holder_buys);
    warp_to(&mut e.env, d - 1);
    let (budget_e, min_e) = page_params(&e.env, &e.mint, LAUNCHPAD_MAX_FEE_BPS);
    let tokens = tokens_that_block(&e.env, &e.mint, budget_e);
    let sold = sell_tokens(&mut e.env, &e.no, &e.mint, tokens);
    let accepted = page_buy(&mut e, budget_e, min_e);
    let cf = curve_fields(&e.env, &e.mint);
    println!(
        "holder sold {tokens} base units for {} lamports (fee {}); purchase {}; {} base units left",
        sold.quote.sol_to_seller,
        sold.quote.fee,
        if accepted { "went through short" } else { "refused" },
        cf.real_token_reserves
    );
    assert_eq!(cf.completed_at, 0, "a sale in front still stops the sell-out");
    assert!(sold.quote.fee < 5_000_000, "for less than 0.005 SOL of fee");
}

// ---------------------------------------------------------------------------------------
// L-2: a long hold released before anybody observed it
// ---------------------------------------------------------------------------------------

/// The reviewer's L-2 scenario up to the moment the curve waits behind the hold: guardian
/// hold at hour 2, the curve filled to its last base units at hour 5, the completing
/// purchase refused with GraduationOnHold. `hold_until` is the end of that one three-day
/// hold (hour 74, long before a new token's 7-day deadline); a test that needs the hold up
/// later renews it with `keep_hold_up_past`.
struct HeldRace {
    env: Env,
    mint: Address,
    created_at: i64,
    hold_until: i64,
    yes: Keypair,
    no: Keypair,
    crank: Keypair,
    buyer: Keypair,
}

fn held_race() -> HeldRace {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let yes = wallet(&mut env, SOL);
    let no = wallet(&mut env, SOL);
    bet_ok(&mut env, &yes, &launch.mint, YES, 250_000_000);
    bet_ok(&mut env, &no, &launch.mint, NO, 250_000_000);
    warp_to(&mut env, launch.created_at + 2 * 3_600);
    let hold_until = hold_by_guardian(&mut env);
    warp_to(&mut env, launch.created_at + 5 * 3_600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &whale, &launch.mint, 1).expect("the last base units");
    let buyer = wallet(&mut env, 10 * SOL);
    let r = dumfun::curve_state(&env.svm, &launch.mint).reserves();
    let budget = smallest_completing_budget(r, SETUP_FEE_BPS);
    fails_with(
        send(&mut env, &ixs_buy(&buyer.pubkey(), &launch.mint, budget, r.real_token), &buyer, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );
    let crank = wallet(&mut env, SOL);
    HeldRace { env, mint: launch.mint, created_at: launch.created_at, hold_until, yes, no, crank, buyer }
}

/// L-2: the protection the document names works for a hold of any length. In both cases
/// the guardian renews the hold before each three-day lapse, so it is in force from hour 2
/// until the admin releases it an hour after the deadline. (1) One `observe` by anybody
/// while the hold is up (here the YES bettor at hour 20) makes the market end cancelled
/// (state 4), not NO, although the admin releases the hold after the deadline and nobody
/// else ever looks. (2) Without any observe, one `settle` while the hold is still up after
/// the deadline (here at deadline + 60, what the crank sends) also cancels. So the
/// reviewer's NO needs all of: the hold covers the deadline, nobody sends observe for its
/// whole length, nobody sends settle between deadline + 60 and the release, and the admin
/// releases it.
#[test]
fn rv_verify_launchpad_l2_one_observe_or_one_settle_while_the_hold_is_up_cancels() {
    // (1)
    let mut s = held_race();
    let d = s.created_at + OUTCOME_SECONDS;
    warp_to(&mut s.env, s.created_at + 20 * 3_600);
    assert!(hold_in_force(&s.env));
    observe(&mut s.env, &s.yes, &s.mint).unwrap();
    assert_eq!(market(&s.env, &s.mint).halt_seen, 1);
    keep_hold_up_past(&mut s.env, s.hold_until, d + 3_600);
    warp_to(&mut s.env, d + 3_600);
    assert!(hold_in_force(&s.env), "the renewed hold is still up an hour after the deadline");
    release_hold(&mut s.env);
    sell_out(&mut s.env, &s.buyer, &s.mint);
    settle_to(&mut s.env, &s.crank, &s.mint, STATE_CANCELLED_HALTED);
    let (y, _) = claim_ok(&mut s.env, &s.yes, &s.mint);
    let (n, _) = claim_ok(&mut s.env, &s.no, &s.mint);
    assert_eq!((y, n), (250_000_000, 250_000_000));

    // (2)
    let mut s = held_race();
    keep_hold_up_past(&mut s.env, s.hold_until, d + 3_600);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    assert!(hold_in_force(&s.env), "the hold is up at deadline + 60");
    assert_eq!(market(&s.env, &s.mint).halt_seen, 0, "nobody observed");
    settle_to(&mut s.env, &s.crank, &s.mint, STATE_CANCELLED_HALTED);
    warp_to(&mut s.env, d + 3_600);
    release_hold(&mut s.env);
    sell_out(&mut s.env, &s.buyer, &s.mint);
    assert_eq!(market(&s.env, &s.mint).state, STATE_CANCELLED_HALTED, "settled for good");
}

/// L-2, another order: the same unobserved hold, renewed by the guardian so that it would
/// still be up at the deadline, released by the admin BEFORE the deadline (an hour before;
/// and in the last second, with the completing purchase in that same second) leaves the
/// market YES. The hold harms the YES side only if it is still up at the deadline (or
/// released too late for anybody to buy in time) and then released before anybody showed
/// it to the program.
#[test]
fn rv_verify_launchpad_l2_a_long_hold_released_before_the_deadline_leaves_yes_possible() {
    for release_at_before_deadline in [3_600i64, 1] {
        let mut s = held_race();
        let d = s.created_at + OUTCOME_SECONDS;
        let last_end = keep_hold_up_past(&mut s.env, s.hold_until, d);
        assert!(last_end > d, "left alone, the hold would stand at the deadline");
        warp_to(&mut s.env, d - release_at_before_deadline);
        assert!(hold_in_force(&s.env));
        release_hold(&mut s.env);
        sell_out(&mut s.env, &s.buyer, &s.mint);
        assert_eq!(curve_fields(&s.env, &s.mint).completed_at, d - release_at_before_deadline);
        assert_eq!(market(&s.env, &s.mint).halt_seen, 0);
        settle_to(&mut s.env, &s.crank, &s.mint, STATE_YES_WON);
    }
}

/// L-2 under the 7-day limit: ONE hold (three days, never renewed, never released) no
/// longer covers a new token's window. The hold raised at hour 2 lapses at hour 74; from
/// then on the launchpad accepts the completing purchase, the curve sells out long before
/// the deadline, and the market is YES. The lapsed hold is still recorded in the config
/// (so the program's halt test still shows it), but a halt never cancels a YES. So the
/// reviewer's NO needs a hold that is renewed until the deadline, not just a long one.
#[test]
fn rv_verify_launchpad_l2_a_single_three_day_hold_lapses_before_the_deadline_and_yes_stays_possible() {
    let mut s = held_race();
    let d = s.created_at + OUTCOME_SECONDS;
    assert_eq!(s.hold_until, s.created_at + 2 * 3_600 + dumfun::GRADUATION_HOLD_SECONDS);
    assert!(s.hold_until < d, "one hold ends days before the deadline");
    warp_to(&mut s.env, s.hold_until);
    assert!(!hold_in_force(&s.env), "the hold has lapsed");
    assert!(config_fields(&s.env).shows_halt(s.created_at), "the lapsed hold is still recorded");
    sell_out(&mut s.env, &s.buyer, &s.mint);
    assert_eq!(curve_fields(&s.env, &s.mint).completed_at, s.hold_until);
    settle_to(&mut s.env, &s.crank, &s.mint, STATE_YES_WON);
}

// ---------------------------------------------------------------------------------------
// L-3: the guardian's renewed hold
// ---------------------------------------------------------------------------------------

/// L-3, the other side: the guardian can renew a hold only as long as the admin lets it.
/// A token launched during a guardian hold is refused bets; the admin removes the guardian
/// (whose next hold is then refused, Unauthorized) and releases the hold; the same token,
/// still inside its 6 hours, takes a bet and gets its market.
#[test]
fn rv_verify_launchpad_l3_the_admin_ends_a_guardian_hold_whenever_it_wants() {
    let mut env = setup();
    hold_by_guardian(&mut env);
    warp_by(&mut env, 3_600);
    let creator = wallet(&mut env, 10 * SOL);
    let t = create_token(&mut env, &creator, None);
    let bettor = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &bettor, &t.mint, YES, MIN_BET), gm_err::BETTING_CLOSED_HALTED);

    warp_by(&mut env, 3_600);
    send_tx(&mut env.svm, &[dumfun::ix_set_guardian(&env.admin.pubkey(), &Address::default())], &env.admin, &[])
        .unwrap();
    let guardian = env.guardian.insecure_clone();
    fails_with(
        send(&mut env, &[dumfun::ix_hold_graduations(&guardian.pubkey())], &guardian, &[]),
        dumfun::err::UNAUTHORIZED,
    );
    release_hold(&mut env);
    assert!(!config_fields(&env).shows_halt(t.created_at));
    bet_ok(&mut env, &bettor, &t.mint, YES, MIN_BET);
    assert_eq!(market(&env, &t.mint).halt_seen, 0);
}

// ---------------------------------------------------------------------------------------
// L-4: a hold and the forcing route when Raydium cannot be used
// ---------------------------------------------------------------------------------------

/// L-4, the case the document's sentence is about: when the watcher's hold comes BEFORE
/// the forcing purchase ("If Raydium cannot be used and nobody has put graduations on
/// hold"), the purchase that would sell the curve out is refused (GraduationOnHold) and the
/// market, which would end NO, is cancelled with full refunds.
///
/// One hold lasts three days and the token's limit is 7 days: after a single hold lapses
/// the forcing purchase would go through and make YES. So here the watcher keeps the hold
/// up, renewing it before each lapse while Raydium stays broken, and the forcing purchase
/// is refused again in the last second before the deadline.
#[test]
fn rv_verify_launchpad_l4_a_hold_before_the_forcing_purchase_blocks_it_and_cancels() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let c = launch.created_at;
    let forcer = wallet(&mut env, 200 * SOL);
    let no = wallet(&mut env, SOL);
    bet_ok(&mut env, &forcer, &launch.mint, YES, 250_000_000);
    bet_ok(&mut env, &no, &launch.mint, NO, 250_000_000);
    warp_to(&mut env, c + 600);
    let crowd = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &crowd, &launch.mint, MIN_TOKENS_LEFT).expect("to half");

    warp_to(&mut env, c + 3_600);
    let first_end = hold_by_guardian(&mut env); // the watcher first
    let r = dumfun::curve_state(&env.svm, &launch.mint).reserves();
    let budget = smallest_completing_budget(r, SETUP_FEE_BPS);
    fails_with(
        send(&mut env, &ixs_buy(&forcer.pubkey(), &launch.mint, budget, r.real_token), &forcer, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );
    let d = c + OUTCOME_SECONDS;
    keep_hold_up_past(&mut env, first_end, d + SETTLE_GRACE_SECONDS);
    warp_to(&mut env, d - 1);
    fails_with(
        send(&mut env, &ixs_buy(&forcer.pubkey(), &launch.mint, budget, r.real_token), &forcer, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );
    warp_to(&mut env, d + SETTLE_GRACE_SECONDS);
    assert!(hold_in_force(&env));
    settle_to(&mut env, &no, &launch.mint, STATE_CANCELLED_HALTED);
    let (y, _) = claim_ok(&mut env, &forcer, &launch.mint);
    let (n, _) = claim_ok(&mut env, &no, &launch.mint);
    assert_eq!((y, n), (250_000_000, 250_000_000));
}

// ---------------------------------------------------------------------------------------
// I-1: the devnet binary next to the tested binary
// ---------------------------------------------------------------------------------------

const DEVNET_PROGRAM_ID: Address = Address::from_str_const("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");
const DEVNET_LAUNCHPAD_ID: Address = Address::from_str_const("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");
const DEVNET_LAUNCHPAD_CONFIG: Address = Address::from_str_const("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");

/// One sandbox with one build of graduation_markets and fake launchpad accounts at the
/// addresses that build reads.
struct World {
    svm: litesvm::LiteSVM,
    program: Address,
    launchpad: Address,
    config: Address,
    /// The other build's config address and launchpad id, for the "wrong account" steps.
    other_config: Address,
    other_launchpad: Address,
}

impl World {
    fn new(devnet: bool) -> World {
        let mut svm = new_svm();
        // The kit's clock starts before the limit changed; the script's fake curves are
        // created "now", so start at SETUP_TIME to make them new tokens (7-day limit).
        warp_to_timestamp(&mut svm, SETUP_TIME);
        // The devnet build comes through gm::devnet_program_elf, which stops with the build
        // command when the file is missing or was not rebuilt after the last change.
        let (program, launchpad, config, other_config, other_launchpad, elf) = if devnet {
            (
                DEVNET_PROGRAM_ID,
                DEVNET_LAUNCHPAD_ID,
                DEVNET_LAUNCHPAD_CONFIG,
                LAUNCHPAD_CONFIG,
                LAUNCHPAD_ID,
                devnet_program_elf(),
            )
        } else {
            (
                gm_program_id(),
                LAUNCHPAD_ID,
                LAUNCHPAD_CONFIG,
                DEVNET_LAUNCHPAD_CONFIG,
                DEVNET_LAUNCHPAD_ID,
                program_elf().to_vec(),
            )
        };
        let label = if devnet { "devnet build" } else { "tested default build" };
        println!("{label}: {} bytes, SHA-256 {}", elf.len(), sha256_hex(&elf));
        svm.add_program(program, &elf).unwrap();
        World { svm, program, launchpad, config, other_config, other_launchpad }
    }

    fn put(&mut self, address: Address, owner: Address, data: Vec<u8>) {
        let lamports = rent_exempt_minimum(&self.svm, data.len());
        self.svm
            .set_account(address, solana_account::Account { lamports, data, owner, executable: false, rent_epoch: 0 })
            .unwrap();
    }

    /// FAKE launchpad Config at this build's config address (277 bytes, the discriminator,
    /// paused_at at 149, graduation_hold_until at 229).
    fn write_config(&mut self, paused_at: i64, hold_until: i64) {
        let mut data = vec![0u8; CONFIG_SIZE];
        data[..8].copy_from_slice(&CONFIG_DISCRIMINATOR);
        data[149..157].copy_from_slice(&paused_at.to_le_bytes());
        data[229..237].copy_from_slice(&hold_until.to_le_bytes());
        let (config, launchpad) = (self.config, self.launchpad);
        self.put(config, launchpad, data);
    }

    fn curve_of(&self, launchpad: &Address, mint: &Address) -> (Address, u8) {
        pda(&[CURVE_SEED, mint.as_ref()], launchpad)
    }

    /// FAKE BondingCurve of `mint` under `launchpad` (220 bytes, the fields of DESIGN 2.5).
    fn write_curve_under(&mut self, launchpad: Address, mint: &Address, left: u64, created_at: i64, completed_at: i64) {
        let (address, bump) = self.curve_of(&launchpad, mint);
        let mut data = vec![0u8; CURVE_SIZE];
        data[..8].copy_from_slice(&CURVE_DISCRIMINATOR);
        data[8..40].copy_from_slice(mint.as_ref());
        data[80..88].copy_from_slice(&left.to_le_bytes());
        data[122..130].copy_from_slice(&created_at.to_le_bytes());
        data[130..138].copy_from_slice(&completed_at.to_le_bytes());
        data[146] = bump;
        self.put(address, launchpad, data);
    }

    fn write_curve(&mut self, mint: &Address, left: u64, created_at: i64, completed_at: i64) {
        let launchpad = self.launchpad;
        self.write_curve_under(launchpad, mint, left, created_at, completed_at);
    }

    fn market(&self, mint: &Address) -> Address {
        pda(&[MARKET_SEED, mint.as_ref()], &self.program).0
    }

    fn position(&self, mint: &Address, owner: &Address) -> Address {
        pda(&[POSITION_SEED, self.market(mint).as_ref(), owner.as_ref()], &self.program).0
    }

    fn ix(&self, discriminator: [u8; 8], args: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
        let mut data = discriminator.to_vec();
        data.extend_from_slice(args);
        Instruction { program_id: self.program, accounts, data }
    }

    fn bet_ix(&self, bettor: &Address, mint: &Address, side: u8, amount: u64, curve: Address, config: Address) -> Instruction {
        let mut args = vec![side];
        args.extend_from_slice(&amount.to_le_bytes());
        self.ix(
            BET_DISCRIMINATOR,
            &args,
            vec![
                AccountMeta::new(*bettor, true),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(curve, false),
                AccountMeta::new_readonly(config, false),
                AccountMeta::new(self.market(mint), false),
                AccountMeta::new(self.position(mint, bettor), false),
                AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
            ],
        )
    }

    fn market_ix(&self, discriminator: [u8; 8], mint: &Address) -> Instruction {
        self.ix(
            discriminator,
            &[],
            vec![
                AccountMeta::new(self.market(mint), false),
                AccountMeta::new_readonly(self.curve_of(&self.launchpad, mint).0, false),
                AccountMeta::new_readonly(self.config, false),
            ],
        )
    }

    fn claim_ix(&self, mint: &Address, owner: &Address) -> Instruction {
        self.ix(
            CLAIM_DISCRIMINATOR,
            &[],
            vec![
                AccountMeta::new(self.market(mint), false),
                AccountMeta::new(self.position(mint, owner), false),
                AccountMeta::new(*owner, true),
            ],
        )
    }

    fn run(&mut self, ix: Instruction, payer: &Keypair) -> String {
        match send_tx(&mut self.svm, &[ix], payer, &[]) {
            Ok(ok) => format!("ok cu={}", ok.compute_units),
            Err(e) => match e.custom_code() {
                Some(code) => format!("err {code} ({}) cu={}", error_name(code), e.compute_units),
                None => format!("err {:?} cu={}", e.error, e.compute_units),
            },
        }
    }

    fn bet(&mut self, bettor: &Keypair, mint: &Address, side: u8, amount: u64) -> String {
        let ix = self.bet_ix(&bettor.pubkey(), mint, side, amount, self.curve_of(&self.launchpad, mint).0, self.config);
        self.run(ix, bettor)
    }

    /// What the step changed, comparable across the two builds: every market's bytes and
    /// lamports, every position's bytes (without its `market` field, an address of this
    /// build) and lamports, and every wallet's lamports.
    fn state(&self, mints: &[Address], wallets: &[&Keypair]) -> Vec<String> {
        let mut out = vec![];
        for m in mints {
            let a = self.svm.get_account(&self.market(m));
            out.push(match a {
                Some(a) if a.lamports > 0 => format!("market {} {}", a.lamports, hex(&a.data)),
                _ => "market none".to_string(),
            });
            for w in wallets {
                let p = self.svm.get_account(&self.position(m, &w.pubkey()));
                out.push(match p {
                    Some(p) if p.lamports > 0 => {
                        let mut d = p.data.clone();
                        d[8..40].fill(0);
                        format!("position {} {}", p.lamports, hex(&d))
                    }
                    _ => "position none".to_string(),
                });
            }
        }
        for w in wallets {
            out.push(format!("wallet {}", self.svm.get_balance(&w.pubkey()).unwrap_or(0)));
        }
        out
    }
}

fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A mint whose market address has bump 255 under both program ids (so `find_program_address`
/// costs the same in both builds).
fn pick_mint() -> Address {
    loop {
        let m = Keypair::new().pubkey();
        if [gm_program_id(), DEVNET_PROGRAM_ID].iter().all(|p| pda(&[MARKET_SEED, m.as_ref()], p).1 == 255) {
            return m;
        }
    }
}

/// A wallet whose positions in all these markets have bump 255 under both program ids.
fn pick_wallet(mints: &[Address]) -> Keypair {
    loop {
        let k = Keypair::new();
        let ok = mints.iter().all(|m| {
            [gm_program_id(), DEVNET_PROGRAM_ID].iter().all(|p| {
                let market = pda(&[MARKET_SEED, m.as_ref()], p).0;
                pda(&[POSITION_SEED, market.as_ref(), k.pubkey().as_ref()], p).1 == 255
            })
        });
        if ok {
            return k;
        }
    }
}

/// One script through every instruction, every settlement line and most refusals, run on
/// a world; returns (step, outcome with compute units, state after).
fn script(w: &mut World, mints: &[Address; 5], k: &[Keypair; 4]) -> Vec<(String, String, Vec<String>)> {
    let [m1, m2, m3, m4, m5] = *mints;
    let [a, b, c, d] = k;
    let wallets: Vec<&Keypair> = k.iter().collect();
    for kp in k.iter() {
        airdrop(&mut w.svm, &kp.pubkey(), 5 * SOL).unwrap();
    }
    let t0 = unix_timestamp(&w.svm);
    assert_eq!(outcome_seconds(t0), OUTCOME_SECONDS, "the script's tokens are new tokens");
    let mut log: Vec<(String, String, Vec<String>)> = vec![];
    macro_rules! step {
        ($name:expr, $outcome:expr) => {{
            let o = $outcome;
            let s = w.state(mints, &wallets);
            log.push(($name.to_string(), o, s));
        }};
    }
    w.write_config(0, 0);
    for m in [&m1, &m2, &m3, &m4] {
        w.write_curve(m, dumfun::CURVE_SUPPLY, t0, 0);
    }
    // m1: refusals, then a hold seen and released, then cancelled for the halt.
    step!("m1 bet a YES 0.1", w.bet(a, &m1, YES, 100_000_000));
    step!("m1 bet b NO 0.2", w.bet(b, &m1, NO, 200_000_000));
    step!("m1 bet side 3", w.bet(a, &m1, 3, MIN_BET));
    step!("m1 bet too small", w.bet(a, &m1, YES, MIN_BET - 1));
    let ix = w.bet_ix(&a.pubkey(), &m1, YES, MIN_BET, w.curve_of(&w.launchpad, &m1).0, w.other_config);
    step!("m1 bet with the other build's config", w.run(ix, a));
    let other = w.other_launchpad;
    w.write_curve_under(other, &m1, dumfun::CURVE_SUPPLY, t0, 0);
    let ix = w.bet_ix(&a.pubkey(), &m1, YES, MIN_BET, w.curve_of(&other, &m1).0, w.config);
    step!("m1 bet with a curve of the other launchpad", w.run(ix, a));
    step!("m1 bet a YES 0.2 over the wallet cap", w.bet(a, &m1, YES, 200_000_000));
    let ix = w.market_ix(OBSERVE_DISCRIMINATOR, &m1);
    step!("m1 observe, nothing to mark", w.run(ix, c));
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m1);
    step!("m1 settle too early", w.run(ix, c));
    let ix = w.claim_ix(&m1, &a.pubkey());
    step!("m1 claim before settle", w.run(ix, a));
    w.write_config(0, t0 + 10);
    step!("m1 bet c under a hold", w.bet(c, &m1, NO, MIN_BET));
    let ix = w.market_ix(OBSERVE_DISCRIMINATOR, &m1);
    step!("m1 observe the hold", w.run(ix, c));
    w.write_config(0, 0);
    step!("m1 bet c after the release", w.bet(c, &m1, NO, MIN_BET));
    // m2: half sold, created_at changed, sold out in time: YES.
    step!("m2 bet a YES 0.25", w.bet(a, &m2, YES, 250_000_000));
    step!("m2 bet b NO 0.25", w.bet(b, &m2, NO, 250_000_000));
    step!("m2 bet c NO 0.25", w.bet(c, &m2, NO, 250_000_000));
    w.write_curve(&m2, MIN_TOKENS_LEFT - 1, t0, 0);
    step!("m2 bet d below half", w.bet(d, &m2, YES, MIN_BET));
    let ix = w.market_ix(OBSERVE_DISCRIMINATOR, &m2);
    step!("m2 observe half sold", w.run(ix, d));
    w.write_curve(&m2, MIN_TOKENS_LEFT - 1, t0 + 1, 0);
    let ix = w.market_ix(OBSERVE_DISCRIMINATOR, &m2);
    step!("m2 observe with another created_at", w.run(ix, d));
    w.write_curve(&m2, 0, t0, t0 + 5_000);
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m2);
    step!("m2 settle YES", w.run(ix, d));
    for (name, kp) in [("a", a), ("b", b), ("c", c)] {
        let ix = w.claim_ix(&m2, &kp.pubkey());
        step!(format!("m2 claim {name}"), w.run(ix, kp));
    }
    let ix = w.claim_ix(&m2, &a.pubkey());
    step!("m2 claim a again", w.run(ix, a));
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m2);
    step!("m2 settle again", w.run(ix, d));
    // m3: a full side, then NO.
    for (name, kp) in [("a", a), ("b", b), ("c", c), ("d", d)] {
        step!(format!("m3 bet {name} YES 0.25"), w.bet(kp, &m3, YES, 250_000_000));
    }
    step!("m3 bet a NO 0.25", w.bet(a, &m3, NO, 250_000_000));
    step!("m3 bet b YES over the side cap", w.bet(b, &m3, YES, MIN_BET));
    // m4: one-sided.
    step!("m4 bet a YES 0.1", w.bet(a, &m4, YES, 100_000_000));
    warp_to_timestamp(&mut w.svm, t0 + BETTING_SECONDS - 1);
    step!("m3 bet b NO at 6h - 1", w.bet(b, &m3, NO, MIN_BET));
    warp_to_timestamp(&mut w.svm, t0 + BETTING_SECONDS);
    step!("m3 bet b NO at 6h", w.bet(b, &m3, NO, MIN_BET));
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m4);
    step!("m4 settle one-sided", w.run(ix, d));
    let ix = w.claim_ix(&m4, &a.pubkey());
    step!("m4 claim a", w.run(ix, a));
    warp_to_timestamp(&mut w.svm, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m3);
    step!("m3 settle at deadline + 59", w.run(ix, d));
    warp_to_timestamp(&mut w.svm, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m3);
    step!("m3 settle NO", w.run(ix, d));
    let ix = w.market_ix(SETTLE_DISCRIMINATOR, &m1);
    step!("m1 settle halted", w.run(ix, d));
    for (name, kp) in [("a", a), ("b", b), ("c", c), ("d", d)] {
        let ix = w.claim_ix(&m3, &kp.pubkey());
        step!(format!("m3 claim {name}"), w.run(ix, kp));
    }
    for (name, kp) in [("a", a), ("b", b)] {
        let ix = w.claim_ix(&m1, &kp.pubkey());
        step!(format!("m1 claim {name}"), w.run(ix, kp));
    }
    // m5: born after a pause; then a pause during its life.
    let t5 = unix_timestamp(&w.svm);
    w.write_config(t5 - 1, 0);
    w.write_curve(&m5, dumfun::CURVE_SUPPLY, t5, 0);
    step!("m5 bet a after an older pause", w.bet(a, &m5, YES, MIN_BET));
    w.write_config(t5, 0);
    step!("m5 bet b in a pause of its own second", w.bet(b, &m5, NO, MIN_BET));
    let ix = w.market_ix(OBSERVE_DISCRIMINATOR, &m5);
    step!("m5 observe the pause", w.run(ix, b));
    log
}

/// I-1: the devnet binary (target/deploy-devnet, never run by any sandbox test before) and
/// the tested default binary run the same script, each against fake launchpad
/// accounts at the addresses it reads (written as bytes: the devnet launchpad is not
/// loaded). Mints and wallets are chosen so that every address this program derives has
/// bump 255 under both program ids, which makes the compute units comparable. Checked for
/// every step: the same outcome (error code), the same compute units, the same market bytes,
/// the same position bytes (except the market address inside them) and the same balances.
#[test]
fn rv_verify_launchpad_i1_devnet_binary_runs_like_the_tested_binary() {
    let mints = [pick_mint(), pick_mint(), pick_mint(), pick_mint(), pick_mint()];
    let wallets = [pick_wallet(&mints), pick_wallet(&mints), pick_wallet(&mints), pick_wallet(&mints)];
    let mut default = World::new(false);
    let mut devnet = World::new(true);
    let a = script(&mut default, &mints, &wallets);
    let b = script(&mut devnet, &mints, &wallets);
    assert_eq!(a.len(), b.len());
    let mut oks = 0;
    for ((name, oa, sa), (_, ob, sb)) in a.iter().zip(b.iter()) {
        println!("{name:45} default: {oa:60} devnet: {ob}");
        assert_eq!(oa, ob, "step {name}: outcome");
        assert_eq!(sa, sb, "step {name}: accounts and balances");
        if oa.starts_with("ok") {
            oks += 1;
        }
    }
    println!("{} steps, {oks} accepted, all identical in outcome, compute units, accounts and balances", a.len());
    assert!(oks >= 25 && a.len() - oks >= 15, "the script exercises both outcomes");
    // The deadline steps do what their names say under the token's limit (7 days).
    let outcome = |step: &str| &a.iter().find(|(n, _, _)| n == step).unwrap_or_else(|| panic!("no step {step}")).1;
    assert!(outcome("m3 settle at deadline + 59").starts_with(&format!("err {}", gm_err::TOO_EARLY)));
    assert!(outcome("m3 settle NO").starts_with("ok"));
    assert!(outcome("m1 settle halted").starts_with("ok"));
}
