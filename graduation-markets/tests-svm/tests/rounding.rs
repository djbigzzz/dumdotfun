//! rounding (DESIGN.md 3.2): pools and stakes that do not divide (three YES stakes of 0.01,
//! 0.233333333 and 0.123456789 SOL against a NO pool of 0.987654321 SOL); 100 smallest
//! bets against four bets of 0.25 SOL; after all claims: the sum paid plus the dust left
//! equals the sum staked, the dust is less than one lamport per winner, the market account
//! holds its reserve plus the dust, no position is left, `paid_out` <= pools.
//!
//! Every expected payout below was computed by hand (BigInt, outside this crate) from the
//! table of DESIGN 2.6 and is written out as a number; `claim_ok` also checks each one
//! against `payout_by_table`.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// One bettor and everything his wallet paid and received, to check his final balance.
struct Bettor {
    kp: Keypair,
    start: u64,
    yes: u64,
    no: u64,
    /// Network fees of his bets and his claim.
    fees: u64,
    /// The market's creation cost, if his bet created the market.
    market_cost: u64,
    /// What his claim paid (without the position's rent).
    paid: u64,
}

fn bettor(env: &mut Env, start: u64) -> Bettor {
    Bettor { kp: wallet(env, start), start, yes: 0, no: 0, fees: 0, market_cost: 0, paid: 0 }
}

/// A bet that must succeed (`bet_ok` checks every lamport it moves); books it.
fn place(env: &mut Env, mint: &Address, b: &mut Bettor, side: u8, amount: u64) {
    let creates_market = try_market(env, mint).is_none();
    let cost = if creates_market { market_creation_cost(env) } else { 0 };
    let tx = bet_ok(env, &b.kp, mint, side, amount);
    b.fees += tx.fee;
    b.market_cost += cost;
    if side == YES {
        b.yes += amount;
    } else {
        b.no += amount;
    }
}

/// A fresh token, created by a throwaway wallet; returns (mint, created_at).
fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// YES by a real sell-out (one purchase of the whole curve), then `settle` by a crank.
fn settle_yes_by_sell_out(env: &mut Env, mint: &Address) {
    let whale = wallet(env, 100 * SOL);
    warp_by(env, 60);
    sell_out(env, &whale, mint);
    let completed_at = curve_fields(env, mint).completed_at;
    assert_eq!(completed_at, now(env));
    warp_by(env, 10);
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle (YES) failed:\n{e:?}"));
    let m = market(env, mint);
    assert_eq!((m.state, m.settled_at, m.paid_out), (STATE_YES_WON, now(env), 0));
}

/// NO: the curve never sold out and the clock is at the deadline plus 60 seconds.
fn settle_no_by_time(env: &mut Env, mint: &Address, created_at: i64) {
    warp_to(env, created_at + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle (NO) failed:\n{e:?}"));
    let m = market(env, mint);
    assert_eq!((m.state, m.settled_at, m.paid_out), (STATE_NO_WON, now(env), 0));
    assert_eq!(curve_fields(env, mint).completed_at, 0);
}

/// Every bettor claims (`claim_ok` checks each claim to the lamport); then the checks of
/// the row: each amount equals the hand-computed one; the sum paid plus the dust equals the
/// sum staked; the dust equals `expected_dust` and is less than one lamport per winner; the
/// market holds exactly its creation cost (its reserve) plus the dust; `paid_out` equals the
/// sum paid and is <= the pools; no position is left; every wallet ends exactly where its
/// payments say. Returns the dust.
fn claim_everyone_and_check(
    env: &mut Env,
    mint: &Address,
    bettors: &mut [Bettor],
    expected: &[u64],
    expected_dust: u64,
    market_cost: u64,
) -> u64 {
    assert_eq!(bettors.len(), expected.len());
    let settled = market(env, mint);
    assert_ne!(settled.state, STATE_OPEN);
    let staked: u64 = bettors.iter().map(|b| b.yes + b.no).sum();
    assert_eq!(settled.yes_pool + settled.no_pool, staked, "the pools are the sum of the stakes");
    assert_eq!(settled.yes_pool, bettors.iter().map(|b| b.yes).sum::<u64>());
    assert_eq!(settled.no_pool, bettors.iter().map(|b| b.no).sum::<u64>());
    let winners = bettors
        .iter()
        .filter(|b| match settled.state {
            STATE_YES_WON => b.yes > 0,
            STATE_NO_WON => b.no > 0,
            _ => b.yes + b.no > 0,
        })
        .count() as u64;
    let market_addr = market_address(mint);
    assert_eq!(balance(env, &market_addr), market_cost + staked, "the market before the claims");

    let mut sum_paid = 0u64;
    for (i, b) in bettors.iter_mut().enumerate() {
        warp_by(env, 1);
        let (amount, tx) = claim_ok(env, &b.kp, mint);
        assert_eq!(amount, expected[i], "bettor {i}: the hand-computed payout");
        b.paid = amount;
        b.fees += tx.fee;
        sum_paid += amount;
    }

    let m = market(env, mint);
    assert_eq!(
        m,
        MarketAccount { paid_out: sum_paid, ..settled.clone() },
        "after the claims only paid_out has changed"
    );
    assert!(m.paid_out <= m.yes_pool + m.no_pool, "paid_out <= pools");
    let dust = m.yes_pool + m.no_pool - m.paid_out;
    assert_eq!(sum_paid + dust, staked, "sum paid + dust = sum staked");
    assert_eq!(dust, expected_dust, "the hand-computed dust");
    assert!(dust < winners.max(1), "dust {dust} must be less than one lamport per winner ({winners})");
    assert_eq!(balance(env, &market_addr), market_cost + dust, "the market holds its reserve plus the dust");
    assert!(balance(env, &market_addr) >= MARKET_RESERVE);

    for (i, b) in bettors.iter().enumerate() {
        let me = b.kp.pubkey();
        assert!(try_position(env, mint, &me).is_none(), "position {i} is closed");
        assert_eq!(balance(env, &position_of(mint, &me)), 0, "position {i} holds nothing");
        assert_eq!(
            balance(env, &me),
            b.start - b.yes - b.no - b.market_cost - b.fees + b.paid,
            "bettor {i}: start - stakes - market cost - network fees + payout"
        );
    }
    println!(
        "state {}: YES pool {}, NO pool {}, {} winners, paid {}, dust {} lamport(s)",
        m.state,
        m.yes_pool,
        m.no_pool,
        winners,
        m.paid_out,
        dust
    );
    dust
}

// The example of the row: YES stakes 0.01, 0.233333333, 0.123456789 SOL (pool 366,790,122);
// NO stakes 0.25, 0.25, 0.25, 0.237654321 SOL (pool 987,654,321, four wallets because one
// wallet stakes at most 0.25 SOL per side).
const ODD_YES: [u64; 3] = [10_000_000, 233_333_333, 123_456_789];
const ODD_NO: [u64; 4] = [250_000_000, 250_000_000, 250_000_000, 237_654_321];

/// Bets the example: the first NO bettor creates the market. Returns the bettors (YES
/// first, then NO) and the market's creation cost.
fn bet_the_odd_example(env: &mut Env, mint: &Address) -> (Vec<Bettor>, u64) {
    let mut yes: Vec<Bettor> = (0..3).map(|_| bettor(env, SOL)).collect();
    let mut no: Vec<Bettor> = (0..4).map(|_| bettor(env, SOL)).collect();
    let market_cost = market_creation_cost(env);
    warp_by(env, 30);
    place(env, mint, &mut no[0], NO, ODD_NO[0]);
    for i in 0..3 {
        place(env, mint, &mut yes[i], YES, ODD_YES[i]);
        place(env, mint, &mut no[i + 1], NO, ODD_NO[i + 1]);
    }
    let m = market(env, mint);
    assert_eq!((m.yes_pool, m.no_pool), (366_790_122, 987_654_321));
    yes.extend(no);
    (yes, market_cost)
}

/// YES wins. Each YES bettor gets stake + floor(stake x 987,654,321 / 366,790,122):
///   0.01        -> 10,000,000 + floor(26,926,960.73) =  36,926,960
///   0.233333333 -> 233,333,333 + floor(628,295,749.39) = 861,629,082
///   0.123456789 -> 123,456,789 + floor(332,431,610.88) = 455,888,399
/// Sum 1,354,444,441 of 1,354,444,443 staked: 2 lamports of dust (3 winners).
#[test]
fn three_odd_yes_stakes_against_a_no_pool_of_0_987654321_yes_wins() {
    let mut env = setup();
    let (mint, _t0) = launch(&mut env);
    let (mut bettors, market_cost) = bet_the_odd_example(&mut env, &mint);
    settle_yes_by_sell_out(&mut env, &mint);
    let expected = [36_926_960, 861_629_082, 455_888_399, 0, 0, 0, 0];
    claim_everyone_and_check(&mut env, &mint, &mut bettors, &expected, 2, market_cost);
}

/// The same pools, NO wins. Each NO bettor gets stake + floor(stake x 366,790,122 /
/// 987,654,321): 0.25 -> 342,843,749 (three times), 0.237654321 -> 325,913,194.
/// Sum 1,354,444,441: 2 lamports of dust (4 winners).
#[test]
fn three_odd_yes_stakes_against_a_no_pool_of_0_987654321_no_wins() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let (mut bettors, market_cost) = bet_the_odd_example(&mut env, &mint);
    settle_no_by_time(&mut env, &mint, t0);
    let expected = [0, 0, 0, 342_843_749, 342_843_749, 342_843_749, 325_913_194];
    claim_everyone_and_check(&mut env, &mint, &mut bettors, &expected, 2, market_cost);
}

/// 100 wallets bet the smallest bet (0.01 SOL) on YES, four wallets 0.25 SOL on NO. Both
/// pools are exactly 1 SOL (the side cap, accepted). Returns the bettors (the 100 first)
/// and the market's creation cost.
fn bet_hundred_smallest_against_four_quarters(env: &mut Env, mint: &Address, no_stakes: [u64; 4]) -> (Vec<Bettor>, u64) {
    let mut small: Vec<Bettor> = (0..100).map(|_| bettor(env, SOL / 10)).collect();
    let mut big: Vec<Bettor> = (0..4).map(|_| bettor(env, SOL)).collect();
    let market_cost = market_creation_cost(env);
    warp_by(env, 30);
    place(env, mint, &mut big[0], NO, no_stakes[0]);
    for (i, b) in small.iter_mut().enumerate() {
        place(env, mint, b, YES, MIN_BET);
        if i % 25 == 24 && i / 25 + 1 < 4 {
            place(env, mint, &mut big[i / 25 + 1], NO, no_stakes[i / 25 + 1]);
        }
    }
    let m = market(env, mint);
    assert_eq!(m.yes_pool, 100 * MIN_BET);
    assert_eq!(m.yes_pool, SIDE_CAP, "100 smallest bets fill the YES side exactly");
    assert_eq!(m.no_pool, no_stakes.iter().sum::<u64>());
    small.extend(big);
    (small, market_cost)
}

/// The hundred win: each gets 10,000,000 + floor(10,000,000 x 1 SOL / 1 SOL) = 20,000,000.
/// Nothing is left over.
#[test]
fn one_hundred_smallest_bets_against_four_bets_of_0_25_the_hundred_win() {
    let mut env = setup();
    let (mint, _t0) = launch(&mut env);
    let (mut bettors, market_cost) =
        bet_hundred_smallest_against_four_quarters(&mut env, &mint, [WALLET_SIDE_CAP; 4]);
    settle_yes_by_sell_out(&mut env, &mint);
    let mut expected = vec![20_000_000u64; 100];
    expected.extend([0, 0, 0, 0]);
    claim_everyone_and_check(&mut env, &mint, &mut bettors, &expected, 0, market_cost);
}

/// The four win: each gets 250,000,000 + floor(250,000,000 x 1 SOL / 1 SOL) = 500,000,000.
/// Nothing is left over.
#[test]
fn one_hundred_smallest_bets_against_four_bets_of_0_25_the_four_win() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let (mut bettors, market_cost) =
        bet_hundred_smallest_against_four_quarters(&mut env, &mint, [WALLET_SIDE_CAP; 4]);
    settle_no_by_time(&mut env, &mint, t0);
    let mut expected = vec![0u64; 100];
    expected.extend([500_000_000; 4]);
    claim_everyone_and_check(&mut env, &mint, &mut bettors, &expected, 0, market_cost);
}

/// Extra: the hundred smallest bets against a NO pool of 0.987654321 SOL that does not
/// divide. Each of the hundred gets 10,000,000 + floor(9,876,543.21) = 19,876,543; the
/// 0.21 lost by each adds up to 21 lamports of dust, under the 100 allowed.
#[test]
fn extra_one_hundred_smallest_bets_against_0_987654321_leave_21_lamports_of_dust() {
    let mut env = setup();
    let (mint, _t0) = launch(&mut env);
    let (mut bettors, market_cost) = bet_hundred_smallest_against_four_quarters(&mut env, &mint, ODD_NO);
    settle_yes_by_sell_out(&mut env, &mint);
    let mut expected = vec![19_876_543u64; 100];
    expected.extend([0, 0, 0, 0]);
    let dust = claim_everyone_and_check(&mut env, &mint, &mut bettors, &expected, 21, market_cost);
    assert_eq!(dust, 21);
}

/// Extra: a position on both sides, odd numbers. X: YES 0.123456789 and NO 0.011111111;
/// Y: YES 0.099999999; Z: NO 0.25; W: NO 0.170370371. YES pool 223,456,788, NO pool
/// 431,481,482. NO wins; each NO stake gets stake + floor(stake x 223,456,788 /
/// 431,481,482): X 16,865,362 (his YES 0.123456789 is lost), Z 379,470,671,
/// W 258,602,236; Y 0. Sum 654,938,269: 1 lamport of dust (3 winners).
#[test]
fn extra_a_position_on_both_sides_is_paid_only_its_winning_side() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let mut b: Vec<Bettor> = (0..4).map(|_| bettor(&mut env, SOL)).collect();
    let market_cost = market_creation_cost(&env);
    warp_by(&mut env, 30);
    place(&mut env, &mint, &mut b[0], YES, 123_456_789);
    place(&mut env, &mint, &mut b[1], YES, 99_999_999);
    place(&mut env, &mint, &mut b[2], NO, 250_000_000);
    place(&mut env, &mint, &mut b[0], NO, 11_111_111);
    place(&mut env, &mint, &mut b[3], NO, 170_370_371);
    let p = position(&env, &mint, &b[0].kp.pubkey());
    assert_eq!((p.yes_amount, p.no_amount), (123_456_789, 11_111_111));
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (223_456_788, 431_481_482));
    settle_no_by_time(&mut env, &mint, t0);
    let expected = [16_865_362, 0, 379_470_671, 258_602_236];
    claim_everyone_and_check(&mut env, &mint, &mut b, &expected, 1, market_cost);
}

/// Extra: cancelled markets with odd stakes return every lamport: no dust at all, and the
/// market ends with exactly its reserve. State 3 (YES bets only, settled after 6 hours) and
/// state 4 (both sides, a pause still in force at the deadline plus 60 seconds).
#[test]
fn extra_cancelled_markets_with_odd_stakes_return_every_lamport() {
    // State 3.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let mut b: Vec<Bettor> = (0..3).map(|_| bettor(&mut env, SOL)).collect();
    let market_cost = market_creation_cost(&env);
    warp_by(&mut env, 30);
    for (i, stake) in ODD_YES.into_iter().enumerate() {
        place(&mut env, &mint, &mut b[i], YES, stake);
    }
    place(&mut env, &mint, &mut b[1], YES, 10_000_007); // now 0.243333340, under the wallet cap
    warp_to(&mut env, t0 + BETTING_SECONDS);
    let crank = wallet(&mut env, SOL);
    settle(&mut env, &crank, &mint).expect("settle of a one-sided market after 6 hours");
    assert_eq!(market(&env, &mint).state, STATE_CANCELLED_ONE_SIDED);
    let expected = [10_000_000, 243_333_340, 123_456_789];
    claim_everyone_and_check(&mut env, &mint, &mut b, &expected, 0, market_cost);

    // State 4.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let (mut b, market_cost) = bet_the_odd_example(&mut env, &mint);
    warp_by(&mut env, 600);
    pause(&mut env);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert!(config_fields(&env).shows_halt(t0));
    let crank = wallet(&mut env, SOL);
    settle(&mut env, &crank, &mint).expect("settle of a halted market");
    assert_eq!(market(&env, &mint).state, STATE_CANCELLED_HALTED);
    let expected = [ODD_YES[0], ODD_YES[1], ODD_YES[2], ODD_NO[0], ODD_NO[1], ODD_NO[2], ODD_NO[3]];
    claim_everyone_and_check(&mut env, &mint, &mut b, &expected, 0, market_cost);
}
