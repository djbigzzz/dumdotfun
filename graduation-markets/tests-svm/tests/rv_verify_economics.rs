//! rv_verify_economics: second, independent check of the economics review (rv_economics.rs).
//!
//! These tests try to REFUTE or qualify the reviewer's findings. Each test passes when the
//! behaviour it names is what the program does today. All states are reached by real
//! launchpad transactions and the clock helpers; no account bytes are written by hand.
//!
//! E-1 (snipe): the reviewer says a 0.01 SOL NO bet at the last second "turns the fans'
//!   refund into a 100-to-1 loss". Checked here:
//!   - an honest 0.01 SOL NO bet placed EARLY has exactly the same effect on the fans when NO
//!     wins: the loss comes from any bet on the empty side, not from the timing;
//!   - the timing removes only the fans' chance to react (hedge with a NO bet of their own);
//!   - "nobody can answer" holds only from the next second: an answer in the same second is
//!     taken;
//!   - the sniper's stake is really at risk: when the token graduates, the fans win it.
//! E-3 (front-run): the smallest single purchase that can be front-run is the one from
//!   exactly half, about 68.1 SOL at today's fee (DESIGN 2.10 first table, row "half").

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// A fresh token whose market has YES bets only: four fans, 0.25 SOL each, five minutes
/// after launch. The YES side is full. Launchpad fee 1% (setup's default).
struct YesOnly {
    env: Env,
    mint: Address,
    t0: i64,
    fans: Vec<Keypair>,
    crank: Keypair,
}

fn yes_only_market() -> YesOnly {
    let mut env = setup();
    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    let crank = wallet(&mut env, SOL);
    warp_to(&mut env, t0 + 300);
    let fans: Vec<Keypair> = (0..4).map(|_| wallet(&mut env, SOL)).collect();
    for f in &fans {
        bet_ok(&mut env, f, &mint, YES, WALLET_SIDE_CAP);
    }
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.state), (SIDE_CAP, 0, STATE_OPEN));
    YesOnly { env, mint, t0, fans, crank }
}

/// E-1, refutation of the "timing" part. Same fans' market; ONE honest NO bet of 0.01 SOL is
/// placed at minute 10 (no snipe, no close), and nobody else bets. When NO wins, the fans
/// are paid exactly what they are paid after the reviewer's last-second snipe: 0 each, and
/// the NO bettor takes the whole YES pool. So the fans' loss is caused by the existence of
/// any NO stake (DESIGN 2.7: a refund only when "nobody could win anything"), not by the
/// last second.
///
/// Second half: what the timing does change. With the NO bet visible at minute 10, a fan
/// can react by betting NO himself (here 0.25 SOL at minute 20). After a snipe at 6 hours
/// minus one second he could not (shown in the next test).
#[test]
fn rv_verify_economics_e1_an_early_honest_no_bet_costs_the_fans_exactly_what_the_snipe_costs() {
    // (1) Early honest NO bet, nobody reacts.
    {
        let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market();
        warp_to(&mut env, t0 + 600);
        let honest = wallet(&mut env, SOL);
        bet_ok(&mut env, &honest, &mint, NO, MIN_BET);
        warp_to(&mut env, t0 + BETTING_SECONDS);
        // Two-sided: no refund at 6 hours, exactly as after the snipe.
        gm_fails_with(settle(&mut env, &crank, &mint), gm_err::TOO_EARLY);
        warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
        settle(&mut env, &crank, &mint).expect("settle NO");
        assert_eq!(market(&env, &mint).state, STATE_NO_WON);
        let (paid, _) = claim_ok(&mut env, &honest, &mint);
        assert_eq!(paid, MIN_BET + SIDE_CAP, "an EARLY 0.01 SOL NO bet also takes the whole YES pool");
        for f in &fans {
            assert_eq!(claim_ok(&mut env, f, &mint).0, 0, "each fan loses his stake, as after the snipe");
        }
        println!(
            "[E-1 early] an honest NO bet of {} at minute 10, nobody reacting: settled NO, the NO bettor \
             is paid {}, each fan 0 (identical to the reviewer's last-second snipe)",
            sol(MIN_BET),
            sol(paid)
        );
    }

    // (2) Early honest NO bet, and one fan reacts with a NO bet of his own at minute 20.
    {
        let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market();
        warp_to(&mut env, t0 + 600);
        let honest = wallet(&mut env, SOL);
        bet_ok(&mut env, &honest, &mint, NO, MIN_BET);
        warp_to(&mut env, t0 + 1_200);
        bet_ok(&mut env, &fans[0], &mint, NO, WALLET_SIDE_CAP);
        let m = market(&env, &mint);
        assert_eq!((m.yes_pool, m.no_pool), (SIDE_CAP, MIN_BET + WALLET_SIDE_CAP));
        warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
        settle(&mut env, &crank, &mint).expect("settle NO");
        let (honest_paid, _) = claim_ok(&mut env, &honest, &mint);
        let (fan0_paid, _) = claim_ok(&mut env, &fans[0], &mint);
        let expected_fan0 = payout_by_table(STATE_NO_WON, WALLET_SIDE_CAP, WALLET_SIDE_CAP, SIDE_CAP, MIN_BET + WALLET_SIDE_CAP);
        assert_eq!(fan0_paid, expected_fan0);
        assert!(fan0_paid > 2 * WALLET_SIDE_CAP, "the fan who reacted ends above his 0.5 SOL staked");
        assert!(honest_paid < MIN_BET + SIDE_CAP / 10, "the early NO bettor's take shrinks to under 0.11 SOL");
        for f in &fans[1..] {
            assert_eq!(claim_ok(&mut env, f, &mint).0, 0);
        }
        println!(
            "[E-1 early, a fan reacts] NO bettor 0.01 SOL is paid {}; the fan who added 0.25 SOL NO \
             is paid {} for 0.50 SOL staked; the three other fans 0. A snipe at the last second \
             takes away exactly this chance to react",
            sol(honest_paid),
            sol(fan0_paid)
        );
    }
}

/// E-1, "nobody can answer": true from the next second, not within the sniper's own second.
/// A fan's NO bet sent in the same clock second as the snipe (6 hours minus one second) is
/// taken; one second later every bet gets BettingClosedTime.
#[test]
fn rv_verify_economics_e1_an_answer_in_the_same_second_as_the_snipe_is_taken() {
    let YesOnly { mut env, mint, t0, fans, .. } = yes_only_market();
    warp_to(&mut env, t0 + BETTING_SECONDS - 1);
    let sniper = wallet(&mut env, SOL);
    bet_ok(&mut env, &sniper, &mint, NO, MIN_BET);
    // Same second: the answer is accepted.
    bet_ok(&mut env, &fans[0], &mint, NO, WALLET_SIDE_CAP);
    assert_eq!(now(&env), t0 + BETTING_SECONDS - 1);
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (SIDE_CAP, MIN_BET + WALLET_SIDE_CAP));
    // Next second: closed for everybody.
    warp_to(&mut env, t0 + BETTING_SECONDS);
    gm_fails_with(bet(&mut env, &fans[1], &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_TIME);
    println!(
        "[E-1 same second] the snipe at 6 h - 1 s and a fan's answer in the same second are both taken \
         (NO pool {}); from 6 h on every bet is refused (BettingClosedTime)"
        , sol(m.no_pool)
    );
}

/// E-1, the sniper's risk. The same snipe at 6 hours minus one second; then the token sells
/// out within its 7 days. YES wins: each fan is paid 0.25 SOL + a quarter of the sniper's
/// 0.01 SOL, the sniper 0. The reviewer's expected value (+0.98 SOL) rests on the share of
/// launches that do not graduate (DESIGN quotes pump.fun's 1-2 in 100); it is not measured.
#[test]
fn rv_verify_economics_e1_the_sniper_loses_his_stake_when_the_token_graduates() {
    let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market();
    warp_to(&mut env, t0 + BETTING_SECONDS - 1);
    let sniper = wallet(&mut env, SOL);
    bet_ok(&mut env, &sniper, &mint, NO, MIN_BET);
    warp_to(&mut env, t0 + 7 * 3_600);
    let buyer = wallet(&mut env, 100 * SOL);
    sell_out(&mut env, &buyer, &mint);
    settle(&mut env, &crank, &mint).expect("settle YES");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    assert_eq!(claim_ok(&mut env, &sniper, &mint).0, 0, "the sniper loses his 0.01 SOL");
    let mut fans_paid = 0;
    for f in &fans {
        let (paid, _) = claim_ok(&mut env, f, &mint);
        assert_eq!(paid, WALLET_SIDE_CAP + MIN_BET / 4);
        fans_paid += paid;
    }
    assert_eq!(fans_paid, SIDE_CAP + MIN_BET);
    println!(
        "[E-1 graduates] after the snipe the token sold out at hour 7: YES; the four fans are paid {} \
         together, the sniper 0",
        sol(fans_paid)
    );
}

/// E-3, its condition. The smallest purchase that can carry front-run YES bets is one that
/// starts with at least half of the curve unsold. From exactly that point (the last purchase
/// that keeps half unsold), a YES bet is still taken, and the purchase of everything left
/// costs about 68.1 SOL at today's 1% fee, the "half" row of DESIGN 2.10. Once a purchase
/// has taken the curve below half, the same bet is refused by the live reserves (no mark
/// needed).
#[test]
fn rv_verify_economics_e3_the_smallest_front_runnable_purchase_is_the_one_from_half() {
    let mut env = setup();
    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    let crank = wallet(&mut env, SOL);
    warp_to(&mut env, t0 + 60);
    let no_side: Vec<Keypair> = (0..4).map(|_| wallet(&mut env, SOL)).collect();
    for w in &no_side {
        bet_ok(&mut env, w, &mint, NO, WALLET_SIDE_CAP);
    }
    let early = wallet(&mut env, 70 * SOL);
    buy_until_left(&mut env, &early, &mint, MIN_TOKENS_LEFT).expect("a purchase that keeps half unsold");
    let left = curve_fields(&env, &mint).real_token_reserves;
    assert!(left >= MIN_TOKENS_LEFT);

    warp_to(&mut env, t0 + 600);
    let front = wallet(&mut env, SOL);
    bet_ok(&mut env, &front, &mint, YES, WALLET_SIDE_CAP);
    let buyer = wallet(&mut env, 100 * SOL);
    let bought = sell_out(&mut env, &buyer, &mint);
    let paid = bought.quote.sol_to_curve + bought.quote.fee;
    assert!(paid > 68 * SOL && paid < 68 * SOL + SOL / 5, "about 68.1 SOL: {}", sol(paid));
    settle(&mut env, &crank, &mint).expect("settle YES");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    let (front_paid, _) = claim_ok(&mut env, &front, &mint);
    assert_eq!(front_paid, WALLET_SIDE_CAP + SIDE_CAP);
    println!(
        "[E-3 condition] {} tokens left (half: {}); a YES bet in front of the purchase of everything \
         left ({} incl. fee) is taken and paid {}",
        left,
        MIN_TOKENS_LEFT,
        sol(paid),
        sol(front_paid)
    );

    // The other side of the condition: a purchase that goes below half; a YES bet in front
    // of the rest of the curve is refused.
    let mut env = setup();
    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    warp_to(&mut env, t0 + 60);
    let n = wallet(&mut env, SOL);
    bet_ok(&mut env, &n, &mint, NO, WALLET_SIDE_CAP);
    let early = wallet(&mut env, 70 * SOL);
    buy_until_below(&mut env, &early, &mint, MIN_TOKENS_LEFT);
    let front = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &front, &mint, YES, WALLET_SIDE_CAP), gm_err::BETTING_CLOSED_PROGRESS);
    println!("[E-3 condition] below half the same front-run bet is refused (BettingClosedProgress)");
}
