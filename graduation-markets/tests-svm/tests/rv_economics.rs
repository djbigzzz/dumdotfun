//! rv_economics: independent review, lens "economics and games".
//!
//! Every test here PASSES WHEN THE PROBLEM EXISTS: it asserts the behaviour an attacker
//! gets, and a comment says what the right behaviour would be. All states are reached by
//! real launchpad transactions (create_token, buy, sell, the admin's fee setting) and the
//! clock helpers; no account bytes are written by hand.
//!
//! After the review (1 December 2026) and its second check (rv_verify_economics.rs): no
//! rule of the market was changed. Each of the four points is a limit that DESIGN.md now
//! states in plain words (1.1, 1.2, 2.7, 2.8, 2.11, 4.2, 4.5 and section 6), so these
//! tests pin documented limits. The second check narrowed two wordings used below: the
//! refund of a one-sided market never was a protection against a bet on the empty side
//! (an honest early bet of 0.01 SOL costs the fans exactly the same), and "nobody can
//! answer" holds only from the second after the snipe.
//!
//! F1 (snipe):  a market with bets on one side only is refunded when betting closes
//!              (DESIGN 1.1 sentence 4, 2.6 settle line 1, section 6 "Thin markets"). One
//!              bet of 0.01 SOL on the empty side, placed one second before the 6-hour close,
//!              turns the fans' refund into a 1 SOL to 0.01 SOL bet that nobody can answer.
//!              The same at ANY moment of the 6 hours: bet 0.01 SOL, buy past half, observe,
//!              sell back, in one transaction (the "close" costs the launchpad's fee twice).
//! F2 (signal): one person with five wallets sets "what the money says" (99% YES), closes
//!              the book in the same way, and gets every staked lamport back whatever the
//!              result (DESIGN 1.2 called the market "a public, money-backed opinion"; it
//!              now adds that one well-funded person can set it).
//! F3 (order):  whoever orders a block puts YES bets in front of a purchase that buys the
//!              curve out from above half; an honest YES bettor's winnings shrink.
//! F4 (demo):   the demo launcher of DESIGN 4.5, as it read at the review, bets on every
//!              demo market and buys some demo tokens out, so it decides the result of a
//!              market it holds a position in. (Since the review it buys out only tokens
//!              in whose market no other wallet has a position: 2.11 and 4.5.)

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use dumfun::curve;
use gm::*;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

fn sol_i(lamports: i128) -> String {
    if lamports < 0 {
        format!("-{}", sol((-lamports) as u64))
    } else {
        sol(lamports as u64)
    }
}

/// Smallest budget for which `pred` holds on the launchpad's own quote (monotone in the
/// budget), searched up to 1,000 SOL.
fn smallest_budget(reserves: curve::Reserves, bps: u16, pred: impl Fn(&curve::BuyQuote) -> bool) -> u64 {
    let holds = |sol_in: u64| matches!(curve::quote_buy(reserves, sol_in, bps), Ok(q) if pred(&q));
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    assert!(holds(hi), "no budget up to 1,000 SOL does it");
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if holds(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// The "close" of section 6: buy just past half, `observe` (sets `half_sold_seen`), sell
/// every token just bought back to the curve, close the token account. Priced with the
/// launchpad's own formulas.
struct Close {
    budget: u64,
    buy: curve::BuyQuote,
    sell: curve::SellQuote,
}

impl Close {
    /// What the round trip costs the closer: paid for the purchase minus got for the sale.
    fn round_trip(&self) -> u64 {
        self.buy.sol_to_curve + self.buy.fee - self.sell.sol_to_seller
    }

    /// Lamports lost to the curve's rounding (buy rounds up, sale rounds down).
    fn rounding(&self) -> i128 {
        self.buy.sol_to_curve as i128 - self.sell.sol_from_curve as i128
    }
}

fn plan_close(env: &Env, mint: &Address) -> Close {
    let reserves = dumfun::curve_state(&env.svm, mint).reserves();
    let bps = dumfun::config(&env.svm).fee_bps;
    let budget = smallest_budget(reserves, bps, |q| q.reserves_after.real_token < MIN_TOKENS_LEFT);
    let buy = curve::quote_buy(reserves, budget, bps).unwrap();
    assert!(!buy.completes, "the close must not sell the curve out");
    let sell = curve::quote_sell(buy.reserves_after, buy.tokens_out, bps).unwrap();
    assert_eq!(sell.reserves_after.real_token, reserves.real_token, "every token goes back");
    Close { budget, buy, sell }
}

/// Instructions of the close, sent by `me` (put a bet in front of them to snipe).
fn close_ixs(me: &Address, mint: &Address, plan: &Close) -> Vec<Instruction> {
    let mut ixs = ixs_buy(me, mint, plan.budget, plan.buy.tokens_out);
    ixs.push(ix_observe(mint));
    ixs.push(ix_sell_tokens(me, mint, plan.buy.tokens_out, plan.sell.sol_to_seller));
    ixs.push(ix_close_token_account(&ata(me, mint), me, me));
    ixs
}

/// A fresh token (no purchase at all) whose market has YES bets only: four fans, 0.25 SOL
/// each, five minutes after launch. The YES side is full. The launchpad fee is `bps`.
struct YesOnly {
    env: Env,
    mint: Address,
    t0: i64,
    fans: Vec<Keypair>,
    crank: Keypair,
}

fn yes_only_market(bps: u16) -> YesOnly {
    let mut env = setup();
    if bps != SETUP_FEE_BPS {
        set_launchpad_fee(&mut env, bps);
    }
    assert_eq!(dumfun::config(&env.svm).fee_bps, bps);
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
    assert_eq!((m.yes_pool, m.no_pool, m.state, m.half_sold_seen, m.halt_seen), (SIDE_CAP, 0, STATE_OPEN, 0, 0));
    YesOnly { env, mint, t0, fans, crank }
}

// ---------------------------------------------------------------------------------------
// F1: the snipe on the empty side
// ---------------------------------------------------------------------------------------

/// F1, at the close. The same fans' market twice: without a snipe it is cancelled at 6 hours
/// and every fan gets 0.25 SOL back; with one bet of 0.01 SOL on NO placed one second before
/// the close, nobody can answer, the market ends NO and the sniper takes the fans' 1 SOL.
///
/// RIGHT BEHAVIOUR: a stake this small against a full side should not turn a refund into a
/// 100-to-1 loss for the other side. E.g. cap a winner's share of the losing pool at k
/// times his stake and return the rest to the losing side (k = 10: the sniper wins 0.1 SOL,
/// the fans get 0.9 back), or make the close moment unknowable in advance. At the least,
/// DESIGN section 6 must say that a one-sided market will not stay one-sided.
#[test]
fn rv_econ_f1_snipe_one_second_before_the_close_takes_the_whole_yes_pool() {
    // Without the snipe: cancelled at 6 hours, every stake returns.
    {
        let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market(SETUP_FEE_BPS);
        warp_to(&mut env, t0 + BETTING_SECONDS - 1);
        gm_fails_with(settle(&mut env, &crank, &mint), gm_err::TOO_EARLY);
        warp_to(&mut env, t0 + BETTING_SECONDS);
        settle(&mut env, &crank, &mint).expect("settle at 6 hours");
        assert_eq!(market(&env, &mint).state, STATE_CANCELLED_ONE_SIDED);
        for f in &fans {
            assert_eq!(claim_ok(&mut env, f, &mint).0, WALLET_SIDE_CAP, "the fan's stake comes back");
        }
        println!("[F1 at the close] without a snipe: cancelled at 6 hours, each of the four fans gets 0.25 SOL back");
    }

    // With the snipe.
    let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market(SETUP_FEE_BPS);
    let sniper = wallet(&mut env, SOL);
    let me = sniper.pubkey();
    let start = balance(&env, &me);
    let mut fees = 0u64;

    warp_to(&mut env, t0 + BETTING_SECONDS - 1);
    fees += bet_ok(&mut env, &sniper, &mint, NO, MIN_BET).fee;
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (SIDE_CAP, MIN_BET));

    // The 6 hours are over: nobody can answer, not even a fan who wants to hedge.
    warp_to(&mut env, t0 + BETTING_SECONDS);
    for f in &fans {
        gm_fails_with(bet(&mut env, f, &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_TIME);
    }
    let late = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &late, &mint, NO, WALLET_SIDE_CAP), gm_err::BETTING_CLOSED_TIME);
    // No refund at 6 hours any more: the market is two-sided.
    gm_fails_with(settle(&mut env, &crank, &mint), gm_err::TOO_EARLY);

    // 7 days, no sell-out (as for ~98-99% of launches): NO.
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &crank, &mint).expect("settle NO");
    assert_eq!(market(&env, &mint).state, STATE_NO_WON);
    let (paid, tx) = claim_ok(&mut env, &sniper, &mint);
    fees += tx.fee;
    assert_eq!(paid, MIN_BET + SIDE_CAP, "0.01 SOL takes the whole YES pool");
    for f in &fans {
        assert_eq!(claim_ok(&mut env, f, &mint).0, 0, "the fan loses his whole stake");
    }
    let net = balance(&env, &me) as i128 - start as i128;
    assert_eq!(net, SIDE_CAP as i128 - fees as i128, "the sniper's SOL: + the YES pool - network fees");
    println!(
        "[F1 at the close] with a snipe of {} on NO at 6 hours minus 1 second: settled NO; the sniper \
         was paid {} for {} at risk; his SOL before {}, after {}, change {} (network fees {}); \
         each fan got 0 instead of 0.25 SOL back",
        sol(MIN_BET),
        sol(paid),
        sol(MIN_BET),
        sol(start),
        sol(balance(&env, &me)),
        sol_i(net),
        sol(fees)
    );
}

/// F1 at any moment: one transaction of the sniper, 30 minutes after launch on a fresh curve:
/// bet 0.01 SOL on NO, buy just past half, `observe`, sell every token back, close the token
/// account. The mark closes betting for good although the curve is full again. Returns the
/// close and the sniper's net result.
///
/// RIGHT BEHAVIOUR: as in the test above; in addition, the price of closing a market's
/// betting at a moment of one's choosing should be written down with its numbers (it is
/// "the launchpad's fee twice" on about 17.6 SOL from a fresh curve, nothing at a fee of 0).
fn snipe_and_close(bps: u16) -> (Close, i128) {
    let YesOnly { mut env, mint, t0, fans, crank } = yes_only_market(bps);
    let sniper = wallet(&mut env, 25 * SOL);
    let me = sniper.pubkey();
    let start = balance(&env, &me);

    warp_to(&mut env, t0 + 1_800);
    let before = dumfun::curve_state(&env.svm, &mint);
    assert_eq!(before.real_token_reserves, dumfun::CURVE_SUPPLY, "nobody has bought: a fresh curve");
    let plan = plan_close(&env, &mint);
    let mut ixs = vec![ix_compute_unit_limit(1_000_000), ix_bet(&me, &mint, NO, MIN_BET)];
    ixs.extend(close_ixs(&me, &mint, &plan));
    let pos_rent = position_rent(&env);
    let tx = send(&mut env, &ixs, &sniper, &[]).unwrap_or_else(|e| panic!("snipe and close refused:\n{e:?}"));
    let mut fees = tx.fee;

    // To the lamport: stake, position rent, the round trip on the curve, the network fee.
    assert_eq!(
        balance(&env, &me) as i128,
        start as i128 - (MIN_BET + pos_rent + plan.round_trip() + tx.fee) as i128
    );
    assert_eq!(tokens_of(&env, &me, &mint), 0);
    assert_eq!(balance(&env, &ata(&me, &mint)), 0, "the token account is closed again");
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.half_sold_seen, m.halt_seen, m.state), (SIDE_CAP, MIN_BET, 1, 0, STATE_OPEN));
    let after = dumfun::curve_state(&env.svm, &mint);
    assert_eq!(after.real_token_reserves, before.real_token_reserves, "the curve holds every token again");
    // Section 6: "for the launchpad's fee twice" (plus a few lamports of rounding).
    assert!((0..=5).contains(&plan.rounding()), "rounding {}", plan.rounding());
    assert_eq!(plan.round_trip() as i128, (plan.buy.fee + plan.sell.fee) as i128 + plan.rounding());

    // Nobody can answer: the fans cannot hedge, newcomers cannot bet, the curve is full.
    warp_by(&mut env, 1);
    for f in &fans {
        gm_fails_with(bet(&mut env, f, &mint, NO, MIN_BET), gm_err::BETTING_CLOSED_PROGRESS);
    }
    let newcomer = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &newcomer, &mint, NO, WALLET_SIDE_CAP), gm_err::BETTING_CLOSED_PROGRESS);
    // Without the 0.01 SOL the close would have cancelled the market at once; now it waits.
    gm_fails_with(settle(&mut env, &crank, &mint), gm_err::TOO_EARLY);

    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &crank, &mint).expect("settle NO");
    assert_eq!(market(&env, &mint).state, STATE_NO_WON);
    let (paid, tx) = claim_ok(&mut env, &sniper, &mint);
    fees += tx.fee;
    assert_eq!(paid, MIN_BET + SIDE_CAP);
    for f in &fans {
        assert_eq!(claim_ok(&mut env, f, &mint).0, 0);
    }
    let net = balance(&env, &me) as i128 - start as i128;
    assert_eq!(net, SIDE_CAP as i128 - plan.round_trip() as i128 - fees as i128);
    println!(
        "[F1 snipe and close, launchpad fee {} bps] one transaction at minute 30: bet {} NO, buy {} \
         ({} to the curve + fee {}) for {} tokens, observe, sell back for {} (fee {}); round trip {} \
         (fees {} + rounding {} lamports); capital needed in the transaction about {}. Settled NO: \
         paid {}. The sniper's SOL before {}, after {}, change {} (network fees {})",
        bps,
        sol(MIN_BET),
        sol(plan.budget),
        sol(plan.buy.sol_to_curve),
        sol(plan.buy.fee),
        plan.buy.tokens_out,
        sol(plan.sell.sol_to_seller),
        sol(plan.sell.fee),
        sol(plan.round_trip()),
        sol(plan.buy.fee + plan.sell.fee),
        plan.rounding(),
        sol(plan.buy.sol_to_curve + plan.buy.fee),
        sol(paid),
        sol(start),
        sol(balance(&env, &me)),
        sol_i(net),
        sol(fees)
    );
    (plan, net)
}

#[test]
fn rv_econ_f1_snipe_and_close_in_one_transaction_at_todays_fee_of_1_percent() {
    let (plan, net) = snipe_and_close(100);
    assert!(net > 0, "the snipe and close pays at 1%: {}", sol_i(net));
    // About 0.36 SOL: 1% of about 17.6 SOL, twice.
    assert!(plan.round_trip() > 300_000_000 && plan.round_trip() < 400_000_000);
}

#[test]
fn rv_econ_f1_snipe_and_close_in_one_transaction_at_the_highest_fee_of_2_percent() {
    let (_, net) = snipe_and_close(200);
    assert!(net > 0, "the snipe and close pays even at the highest fee the admin can set: {}", sol_i(net));
}

#[test]
fn rv_econ_f1_snipe_and_close_in_one_transaction_at_a_fee_of_0() {
    let (plan, net) = snipe_and_close(0);
    assert_eq!((plan.buy.fee, plan.sell.fee), (0, 0));
    assert!(plan.round_trip() <= 5, "closing betting costs nothing but rounding at a fee of 0");
    assert!(net > 990_000_000, "the sniper keeps nearly the whole YES pool: {}", sol_i(net));
}

// ---------------------------------------------------------------------------------------
// F2: "what the money says" set by one person, at no risk
// ---------------------------------------------------------------------------------------

/// F2. A creator with five wallets: four bet 0.25 SOL on YES, one bets 0.01 SOL on NO, then
/// he closes the book (buy past half, observe, sell back). The market shows 1 SOL against
/// 0.01 SOL, "99% YES", and nobody can bet against it. Whatever the result, his wallets are
/// paid exactly what they staked. Shown here with NO; the YES case is computed by the table
/// of DESIGN 2.6 and gives the same total.
///
/// RIGHT BEHAVIOUR: the page and DESIGN 1.2 should not present the pools as "a public,
/// money-backed opinion" while one person can set them for the launchpad's fee twice (at a
/// fee of 0: only the market's reserve and network fees). At the least the page should not
/// show "what the money says" for a market whose betting was closed by a mark, or should
/// show how many distinct wallets and how much independent money stand behind each side.
#[test]
fn rv_econ_f2_one_person_sets_what_the_money_says_and_gets_every_lamport_back() {
    let mut env = setup();
    let creator = wallet(&mut env, 25 * SOL);
    let me = creator.pubkey();
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    let crank = wallet(&mut env, SOL);
    let helpers: Vec<Keypair> = (0..4).map(|_| wallet(&mut env, SOL)).collect();
    let mut mine: Vec<Address> = vec![me];
    mine.extend(helpers.iter().map(|k| k.pubkey()));
    let start: u64 = mine.iter().map(|a| balance(&env, a)).sum();
    let mut fees = 0u64;

    warp_to(&mut env, t0 + 120);
    let market_cost = market_creation_cost(&env);
    fees += bet_ok(&mut env, &creator, &mint, YES, WALLET_SIDE_CAP).fee;
    for h in &helpers[..3] {
        fees += bet_ok(&mut env, h, &mint, YES, WALLET_SIDE_CAP).fee;
    }
    fees += bet_ok(&mut env, &helpers[3], &mint, NO, MIN_BET).fee;
    let plan = plan_close(&env, &mint);
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(close_ixs(&me, &mint, &plan));
    let tx = send(&mut env, &ixs, &creator, &[]).unwrap_or_else(|e| panic!("close refused:\n{e:?}"));
    fees += tx.fee;

    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.half_sold_seen), (SIDE_CAP, MIN_BET, 1));
    let says = m.yes_pool as f64 * 100.0 / (m.yes_pool + m.no_pool) as f64;
    assert!(says > 99.0);

    // Nobody can bet against it, on either side.
    warp_by(&mut env, 1);
    let honest = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &honest, &mint, NO, WALLET_SIDE_CAP), gm_err::BETTING_CLOSED_PROGRESS);
    gm_fails_with(bet(&mut env, &honest, &mint, YES, MIN_BET), gm_err::BETTING_CLOSED_PROGRESS);

    // The YES case by the table: the four YES wallets would be paid 1.01 SOL together.
    let yes_case: u64 = 4 * payout_by_table(STATE_YES_WON, WALLET_SIDE_CAP, 0, SIDE_CAP, MIN_BET);
    assert_eq!(yes_case, SIDE_CAP + MIN_BET);

    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &crank, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_NO_WON);
    let mut paid_total = 0u64;
    let all: Vec<&Keypair> = std::iter::once(&creator).chain(helpers.iter()).collect();
    for k in all {
        let (paid, tx) = claim_ok(&mut env, k, &mint);
        paid_total += paid;
        fees += tx.fee;
    }
    assert_eq!(paid_total, SIDE_CAP + MIN_BET, "every staked lamport comes back to his wallets");
    let end: u64 = mine.iter().map(|a| balance(&env, a)).sum();
    let cost = start as i128 - end as i128;
    assert_eq!(cost, (market_cost + plan.round_trip() + fees) as i128);
    println!(
        "[F2] one person, five wallets: the market shows {:.2}% YES (1 SOL against 0.01 SOL) and \
         takes no more bets; settled NO, his wallets were paid {} of the {} they staked (YES would \
         have paid {}). What it cost him: market reserve {} + round trip on the curve {} + network \
         fees {} = {}",
        says,
        sol(paid_total),
        sol(SIDE_CAP + MIN_BET),
        sol(yes_case),
        sol(market_cost),
        sol(plan.round_trip()),
        sol(fees),
        sol_i(cost)
    );
}

// ---------------------------------------------------------------------------------------
// F3: whoever orders the block bets in front of a completing purchase
// ---------------------------------------------------------------------------------------

/// F3. An honest bettor holds YES 0.25 SOL against a full NO side. A buyer sends one purchase
/// that buys the whole curve from above half (betting is open until it lands). Whoever
/// orders the block (a leader, or anybody the buyer's transaction leaks to) puts three YES
/// bets of 0.25 SOL in front of it, in the same second. YES wins: the honest bettor is paid
/// 0.5 SOL instead of 1.25 SOL; the front-runner is paid 1.5 SOL for 0.75 SOL that were
/// never at risk once the purchase landed.
///
/// RIGHT BEHAVIOUR: this is the "late bettor knows more" weakness of every pool (DESIGN
/// section 6) in its sharpest form; nothing in the program can tell such a bet apart. It
/// should be named in section 6 next to the large holder's detour, with the condition that
/// makes it possible (one purchase of at least half the curve, about 68 SOL or more).
#[test]
fn rv_econ_f3_bets_ordered_in_front_of_a_completing_purchase_take_an_honest_yes_bettors_winnings() {
    let mut env = setup();
    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    let crank = wallet(&mut env, SOL);

    warp_to(&mut env, t0 + 60);
    let honest = wallet(&mut env, SOL);
    bet_ok(&mut env, &honest, &mint, YES, WALLET_SIDE_CAP);
    let no_side: Vec<Keypair> = (0..4).map(|_| wallet(&mut env, SOL)).collect();
    for w in &no_side {
        bet_ok(&mut env, w, &mint, NO, WALLET_SIDE_CAP);
    }
    let would_have_been = payout_by_table(STATE_YES_WON, WALLET_SIDE_CAP, 0, WALLET_SIDE_CAP, SIDE_CAP);

    // The block: three YES bets first, then the buyer's purchase of every token left.
    warp_to(&mut env, t0 + 600);
    let clock = now(&env);
    let front: Vec<Keypair> = (0..3).map(|_| wallet(&mut env, SOL)).collect();
    let front_start: u64 = front.iter().map(|k| balance(&env, &k.pubkey())).sum();
    let mut front_fees = 0u64;
    for w in &front {
        front_fees += bet_ok(&mut env, w, &mint, YES, WALLET_SIDE_CAP).fee;
    }
    let buyer = wallet(&mut env, 100 * SOL);
    let bought = sell_out(&mut env, &buyer, &mint);
    assert_eq!(now(&env), clock, "the same second");
    assert_eq!(curve_fields(&env, &mint).completed_at, clock);

    settle(&mut env, &crank, &mint).expect("settle YES");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    let (honest_paid, _) = claim_ok(&mut env, &honest, &mint);
    assert_eq!(honest_paid, 2 * WALLET_SIDE_CAP);
    assert_eq!(would_have_been, WALLET_SIDE_CAP + SIDE_CAP);
    let mut front_paid = 0u64;
    for w in &front {
        let (paid, tx) = claim_ok(&mut env, w, &mint);
        front_paid += paid;
        front_fees += tx.fee;
    }
    assert_eq!(front_paid, 6 * WALLET_SIDE_CAP);
    let front_end: u64 = front.iter().map(|k| balance(&env, &k.pubkey())).sum();
    let front_net = front_end as i128 - front_start as i128;
    assert_eq!(front_net, 3 * WALLET_SIDE_CAP as i128 - front_fees as i128);
    println!(
        "[F3] a purchase of {} bought the curve out from {} tokens left; three YES bets placed in \
         front of it in the same second were paid {} for {}: change {} (network fees {}). The honest \
         YES bettor was paid {} instead of {}",
        sol(bought.quote.sol_to_curve + bought.quote.fee),
        dumfun::CURVE_SUPPLY,
        sol(front_paid),
        sol(3 * WALLET_SIDE_CAP),
        sol_i(front_net),
        sol(front_fees),
        sol(honest_paid),
        sol(would_have_been)
    );
}

// ---------------------------------------------------------------------------------------
// F4: the demo launcher decides a market it bets on
// ---------------------------------------------------------------------------------------

/// F4. DESIGN 4.5 as it read at the review (the rule is narrowed since, see the top of this
/// file): the demo launcher launches a token, bets 0.05 SOL on YES and 0.05 SOL on
/// NO, and "on some days it also buys one demo token out". A visitor bets 0.25 SOL on NO. The
/// launcher buys that token out: YES. The launcher's position is paid 0.35 SOL for 0.10 SOL
/// staked: the visitor's 0.25 SOL. On devnet the buy-out's exit loss (about 18.7 SOL from a
/// fresh curve, DESIGN 2.10) is paid in free devnet SOL.
///
/// RIGHT BEHAVIOUR: a script run by the team must not hold a position in a market whose
/// result the team decides. The launcher should choose the token it will buy out when it
/// launches it and place no bet on that token (or buy out only tokens nobody else has bet
/// NO on), and DESIGN 2.11 should list the launcher among the actors that can decide a
/// result (today it lists only the crank, which "cannot decide a result").
#[test]
fn rv_econ_f4_demo_launcher_buys_out_a_token_it_holds_a_position_in() {
    let mut env = setup();
    let launcher = wallet(&mut env, 100 * SOL);
    let launch = create_token(&mut env, &launcher, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    let crank = wallet(&mut env, SOL);
    let demo_stake = 50_000_000;

    warp_to(&mut env, t0 + 30);
    bet_ok(&mut env, &launcher, &mint, YES, demo_stake);
    bet_ok(&mut env, &launcher, &mint, NO, demo_stake);
    warp_to(&mut env, t0 + 900);
    let visitor = wallet(&mut env, SOL);
    bet_ok(&mut env, &visitor, &mint, NO, WALLET_SIDE_CAP);

    warp_to(&mut env, t0 + 3_600);
    let bought = sell_out(&mut env, &launcher, &mint);
    settle(&mut env, &crank, &mint).expect("settle YES");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    let (paid, _) = claim_ok(&mut env, &launcher, &mint);
    assert_eq!(paid, demo_stake + WALLET_SIDE_CAP + demo_stake, "0.05 + 0.05 x 0.30 / 0.05");
    assert_eq!(claim_ok(&mut env, &visitor, &mint).0, 0);
    println!(
        "[F4] the launcher staked {} (YES and NO), bought the curve out for {} and was paid {}: \
         the visitor's {} on NO",
        sol(2 * demo_stake),
        sol(bought.quote.sol_to_curve + bought.quote.fee),
        sol(paid),
        sol(WALLET_SIDE_CAP)
    );
}
