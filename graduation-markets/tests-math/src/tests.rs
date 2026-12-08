//! Property tests for the payout arithmetic (DESIGN.md 3.1).
//!
//! No external crates: a small deterministic generator drives the random tests, so every
//! run is reproducible. Expected values of the examples were computed by hand and checked
//! independently with big-integer arithmetic.

use crate::payout::*;

// The limits of DESIGN.md 2.3, repeated here because `state.rs` needs Anchor.
const SOL: u64 = 1_000_000_000;
const SIDE_CAP: u64 = SOL;
const WALLET_SIDE_CAP: u64 = 250_000_000;
const MIN_BET: u64 = 10_000_000;

const SETTLED_STATES: [u8; 4] = [
    STATE_YES_WON,
    STATE_NO_WON,
    STATE_CANCELLED_ONE_SIDED,
    STATE_CANCELLED_HALTED,
];

// ---------------------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------------------

/// xorshift64* - deterministic, good enough to explore the input space.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.max(1))
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [0, n).
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
    /// Uniform in [lo, hi].
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        if hi - lo == u64::MAX {
            self.next()
        } else {
            lo + self.below(hi - lo + 1)
        }
    }
    /// Roughly log-uniform in [1, max]: tiny and huge amounts are equally likely.
    fn magnitude(&mut self, max: u64) -> u64 {
        let bits = 64 - max.leading_zeros() as u64;
        let b = self.range(1, bits.max(1));
        let top = if b >= 64 { u64::MAX } else { (1u64 << b) - 1 };
        self.range(1, top.min(max).max(1))
    }
}

/// The payout of a winning stake, written a second time and in 128 bits: the stake plus
/// floor(stake * losing / winning). Requires winning > 0.
fn reference(stake: u64, winning_pool: u64, losing_pool: u64) -> u128 {
    stake as u128 + (stake as u128 * losing_pool as u128) / winning_pool as u128
}

/// Checks the share inside a payout without dividing: it is the one integer with
/// share * W <= stake * L < (share + 1) * W.
fn assert_exact_floor(payout: u64, stake: u64, winning_pool: u64, losing_pool: u64) {
    assert!(payout >= stake, "payout {payout} below the stake {stake}");
    let share = (payout - stake) as u128;
    let w = winning_pool as u128;
    let exact = stake as u128 * losing_pool as u128;
    assert!(
        share * w <= exact,
        "share rounded up: {stake} {winning_pool} {losing_pool}"
    );
    assert!(
        exact < (share + 1) * w,
        "share too small: {stake} {winning_pool} {losing_pool}"
    );
}

#[derive(Clone, Copy, Debug)]
struct Position {
    yes: u64,
    no: u64,
}

/// A market as the program can hold it.
#[derive(Debug)]
struct Book {
    positions: Vec<Position>,
    yes_pool: u64,
    no_pool: u64,
}

impl Book {
    fn total(&self) -> u64 {
        self.yes_pool + self.no_pool
    }
}

/// One bet the program would accept: at least MIN_BET, and within the room that the side
/// cap and the wallet cap leave. 0 if no bet fits. With `small`, most bets are at or just
/// above the minimum, so that a side takes many wallets to fill.
fn one_bet(rng: &mut Rng, pool: u64, held: u64, small: bool) -> u64 {
    let room = (SIDE_CAP - pool).min(WALLET_SIDE_CAP - held);
    if room < MIN_BET {
        return 0;
    }
    let style = if small && rng.below(10) < 9 {
        rng.below(2) * 4
    } else {
        rng.below(6)
    };
    let amount = match style {
        0 => MIN_BET,
        // exactly the room that is left
        1 => room,
        // any lamport amount
        2 => rng.range(MIN_BET, room),
        // a round amount
        3 => rng.range(MIN_BET, room) / MIN_BET * MIN_BET,
        // just above the minimum
        4 => MIN_BET + rng.below((room - MIN_BET).min(1_000) + 1),
        // odd lamports
        _ => rng.range(MIN_BET, room) | 1,
    };
    amount.min(room)
}

/// A random market within the rules: every bet at least 0.01 SOL, each wallet at most
/// 0.25 SOL per side, each side at most 1 SOL, some wallets on both sides. If `two_sided`
/// both pools end above zero.
fn random_book(rng: &mut Rng, two_sided: bool) -> Book {
    let wallets = rng.range(1, 140);
    // Half of the books are made of small bets: many winners, the most rounding.
    let small = rng.below(2) == 0;
    // Some books lean heavily to one side.
    let yes_bias = match rng.below(4) {
        0 => 10,
        1 => 90,
        _ => 50,
    };
    let mut book = Book {
        positions: Vec::new(),
        yes_pool: 0,
        no_pool: 0,
    };
    for _ in 0..wallets {
        let mut p = Position { yes: 0, no: 0 };
        for _ in 0..rng.range(1, 3) {
            if rng.below(100) < yes_bias {
                let amount = one_bet(rng, book.yes_pool, p.yes, small);
                p.yes += amount;
                book.yes_pool += amount;
            } else {
                let amount = one_bet(rng, book.no_pool, p.no, small);
                p.no += amount;
                book.no_pool += amount;
            }
        }
        if p.yes > 0 || p.no > 0 {
            book.positions.push(p);
        }
    }
    if two_sided && book.yes_pool == 0 {
        let amount = one_bet(rng, 0, 0, small);
        book.positions.push(Position { yes: amount, no: 0 });
        book.yes_pool += amount;
    }
    if two_sided && book.no_pool == 0 {
        let amount = one_bet(rng, 0, 0, small);
        book.positions.push(Position { yes: 0, no: amount });
        book.no_pool += amount;
    }
    // The generator itself must respect invariant M1 and M2 of DESIGN.md 2.13.
    assert!(book.yes_pool <= SIDE_CAP && book.no_pool <= SIDE_CAP);
    assert_eq!(
        book.positions.iter().map(|p| p.yes).sum::<u64>(),
        book.yes_pool
    );
    assert_eq!(
        book.positions.iter().map(|p| p.no).sum::<u64>(),
        book.no_pool
    );
    for p in &book.positions {
        assert!(p.yes <= WALLET_SIDE_CAP && p.no <= WALLET_SIDE_CAP);
        assert!(p.yes == 0 || p.yes >= MIN_BET);
        assert!(p.no == 0 || p.no >= MIN_BET);
    }
    book
}

/// Splits `pool` into `parts` stakes of at least one lamport each (parts <= pool).
fn split(rng: &mut Rng, pool: u64, parts: u64) -> Vec<u64> {
    let mut cuts: Vec<u64> = (0..parts - 1).map(|_| rng.range(1, pool - 1)).collect();
    cuts.push(0);
    cuts.push(pool);
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2).map(|w| w[1] - w[0]).collect()
}

// ---------------------------------------------------------------------------------------
// examples computed by hand
// ---------------------------------------------------------------------------------------

#[test]
fn example_of_the_design_document() {
    // DESIGN.md 2.7: YES pool 0.6 SOL, NO pool 0.4 SOL, YES wins. 0.15 SOL on YES gets
    // 0.15 + 0.15 x 0.4 / 0.6 = 0.25 SOL. NO bettors get nothing.
    let (yes_pool, no_pool) = (600_000_000, 400_000_000);
    assert_eq!(
        winner_payout(150_000_000, yes_pool, no_pool),
        Ok(250_000_000)
    );
    assert_eq!(
        claim_amount(STATE_YES_WON, 150_000_000, 0, yes_pool, no_pool),
        Ok(250_000_000)
    );
    assert_eq!(
        claim_amount(STATE_YES_WON, 0, 400_000_000, yes_pool, no_pool),
        Ok(0)
    );
    assert_eq!(
        claim_amount(STATE_YES_WON, 0, 100_000_000, yes_pool, no_pool),
        Ok(0)
    );

    // The same market if NO had won: 0.1 SOL on NO gets 0.1 + 0.1 x 0.6 / 0.4 = 0.25 SOL.
    assert_eq!(
        claim_amount(STATE_NO_WON, 0, 100_000_000, yes_pool, no_pool),
        Ok(250_000_000)
    );
    assert_eq!(
        claim_amount(STATE_NO_WON, 150_000_000, 0, yes_pool, no_pool),
        Ok(0)
    );

    // Cancelled, either kind: every stake comes back in full.
    for state in [STATE_CANCELLED_ONE_SIDED, STATE_CANCELLED_HALTED] {
        assert_eq!(
            claim_amount(state, 150_000_000, 0, yes_pool, no_pool),
            Ok(150_000_000)
        );
        assert_eq!(
            claim_amount(state, 150_000_000, 100_000_000, yes_pool, no_pool),
            Ok(250_000_000)
        );
    }
}

#[test]
fn example_with_pools_that_do_not_divide() {
    // DESIGN.md 3.2 `rounding`: YES stakes of 0.01, 0.233333333 and 0.123456789 SOL
    // against a NO pool of 0.987654321 SOL. YES pool = 366,790,122 lamports.
    //   10,000,000 x 987,654,321 / 366,790,122 =  26,926,960.7..  ->  36,926,960
    //  233,333,333 x 987,654,321 / 366,790,122 = 628,295,749.3..  -> 861,629,082
    //  123,456,789 x 987,654,321 / 366,790,122 = 332,431,610.8..  -> 455,888,399
    let stakes = [10_000_000u64, 233_333_333, 123_456_789];
    let yes_pool: u64 = stakes.iter().sum();
    let no_pool = 987_654_321u64;
    assert_eq!(yes_pool, 366_790_122);
    let expected = [36_926_960u64, 861_629_082, 455_888_399];
    let mut paid = 0;
    for (stake, want) in stakes.iter().zip(expected) {
        assert_eq!(
            claim_amount(STATE_YES_WON, *stake, 0, yes_pool, no_pool),
            Ok(want)
        );
        assert_exact_floor(want, *stake, yes_pool, no_pool);
        paid += want;
    }
    // 1,354,444,441 paid out of 1,354,444,443 staked: 2 lamports of dust, 3 winners.
    assert_eq!(paid, 1_354_444_441);
    assert_eq!(yes_pool + no_pool - paid, 2);
}

#[test]
fn example_no_wins_against_an_odd_pool() {
    // NO stakes of 0.07 and 0.03 SOL, YES pool 0.999999999 SOL, NO wins.
    //   70,000,000 x 999,999,999 / 100,000,000 = 699,999,999.3 -> 769,999,999
    //   30,000,000 x 999,999,999 / 100,000,000 = 299,999,999.7 -> 329,999,999
    let (yes_pool, no_pool) = (999_999_999u64, 100_000_000u64);
    assert_eq!(
        claim_amount(STATE_NO_WON, 0, 70_000_000, yes_pool, no_pool),
        Ok(769_999_999)
    );
    assert_eq!(
        claim_amount(STATE_NO_WON, 0, 30_000_000, yes_pool, no_pool),
        Ok(329_999_999)
    );
    // 1 lamport of dust stays in the market.
    assert_eq!(yes_pool + no_pool - 769_999_999 - 329_999_999, 1);
    // A wallet on both sides: the losing YES stake is gone, the NO stake is paid.
    assert_eq!(
        claim_amount(STATE_NO_WON, 250_000_000, 70_000_000, yes_pool, no_pool),
        Ok(769_999_999)
    );
}

#[test]
fn example_full_market_of_small_and_large_bets() {
    // DESIGN.md 3.2 `rounding`: 100 smallest bets against four bets of 0.25 SOL. Both
    // pools are exactly 1 SOL, so every winner doubles his stake and there is no dust.
    let (yes_pool, no_pool) = (100 * MIN_BET, 4 * WALLET_SIDE_CAP);
    assert_eq!((yes_pool, no_pool), (SIDE_CAP, SIDE_CAP));
    assert_eq!(
        claim_amount(STATE_YES_WON, MIN_BET, 0, yes_pool, no_pool),
        Ok(20_000_000)
    );
    assert_eq!(
        claim_amount(STATE_NO_WON, 0, WALLET_SIDE_CAP, yes_pool, no_pool),
        Ok(500_000_000)
    );
    assert_eq!(100 * 20_000_000, yes_pool + no_pool);
    assert_eq!(4 * 500_000_000, yes_pool + no_pool);
}

#[test]
fn example_tiny_numbers() {
    // Three winners with 1 lamport each, 2 lamports to share: floor(2/3) = 0 each. The
    // 2 lamports stay in the market: less than one lamport per winner.
    assert_eq!(winner_payout(1, 3, 2), Ok(1));
    // One winner with 2 of the 3: 2 + floor(4/3) = 3.
    assert_eq!(winner_payout(2, 3, 2), Ok(3));
    // The only winner takes the whole losing pool.
    assert_eq!(winner_payout(7, 7, 5), Ok(12));
    // Nothing staked on the winning side by this position: nothing paid.
    assert_eq!(winner_payout(0, 7, 5), Ok(0));
    // An empty losing pool: the stake comes back and nothing more.
    assert_eq!(winner_payout(4, 7, 0), Ok(4));
}

// ---------------------------------------------------------------------------------------
// properties over generated markets
// ---------------------------------------------------------------------------------------

/// The payouts of all winners add up to at most `yes_pool + no_pool`, and fall short of it
/// by less than one lamport per winner. A winner never gets less than the stake, a loser
/// gets 0, and every share is the exact floor.
#[test]
fn payouts_of_a_market_add_up() {
    let mut rng = Rng::new(0xD0_0D_F0_0D);
    let mut markets = 0u64;
    let mut claims = 0u64;
    for _ in 0..30_000 {
        let book = random_book(&mut rng, true);
        for state in [STATE_YES_WON, STATE_NO_WON] {
            let (winning_pool, losing_pool) = if state == STATE_YES_WON {
                (book.yes_pool, book.no_pool)
            } else {
                (book.no_pool, book.yes_pool)
            };
            let mut paid: u64 = 0;
            let mut winners: u64 = 0;
            for p in &book.positions {
                let amount = claim_amount(state, p.yes, p.no, book.yes_pool, book.no_pool)
                    .expect("a market within the caps cannot fail");
                let (winning_stake, losing_stake) = if state == STATE_YES_WON {
                    (p.yes, p.no)
                } else {
                    (p.no, p.yes)
                };
                if winning_stake == 0 {
                    assert_eq!(amount, 0, "a loser was paid: {p:?}");
                } else {
                    winners += 1;
                    assert!(amount >= winning_stake, "a winner got less than the stake");
                    assert_exact_floor(amount, winning_stake, winning_pool, losing_pool);
                    assert_eq!(
                        amount as u128,
                        reference(winning_stake, winning_pool, losing_pool)
                    );
                }
                // The losing stake changes nothing.
                let alone = if state == STATE_YES_WON {
                    claim_amount(state, p.yes, 0, book.yes_pool, book.no_pool)
                } else {
                    claim_amount(state, 0, p.no, book.yes_pool, book.no_pool)
                };
                assert_eq!(
                    alone,
                    Ok(amount),
                    "the losing stake {losing_stake} mattered"
                );
                paid += amount;
                claims += 1;
            }
            assert!(winners > 0);
            assert!(
                paid <= book.total(),
                "paid {paid} of {}: {book:?}",
                book.total()
            );
            let dust = book.total() - paid;
            assert!(
                dust < winners,
                "dust {dust} with {winners} winners: {book:?}"
            );
            // Nobody on the winning side is left out: the stakes alone are all returned.
            assert!(paid >= winning_pool);
        }
        markets += 1;
    }
    assert_eq!(markets, 30_000);
    assert!(claims > 1_000_000, "only {claims} claims were checked");
}

/// The same two sums for pools split into arbitrary stakes, down to single lamports: the
/// arithmetic does not lean on the minimum bet or on the wallet cap.
#[test]
fn payouts_add_up_for_any_split_of_the_winning_pool() {
    let mut rng = Rng::new(0xA11_5EED);
    for _ in 0..40_000 {
        let winning_pool = rng.magnitude(SIDE_CAP);
        let losing_pool = if rng.below(10) == 0 {
            0
        } else {
            rng.magnitude(SIDE_CAP)
        };
        let parts = rng.range(1, winning_pool.min(200));
        let stakes = split(&mut rng, winning_pool, parts);
        assert_eq!(stakes.iter().sum::<u64>(), winning_pool);
        let mut paid = 0u64;
        for stake in &stakes {
            let amount = winner_payout(*stake, winning_pool, losing_pool).unwrap();
            assert!(amount >= *stake);
            assert_exact_floor(amount, *stake, winning_pool, losing_pool);
            paid += amount;
        }
        let total = winning_pool + losing_pool;
        assert!(paid <= total);
        assert!(total - paid < stakes.len() as u64);
    }
}

/// Every split of every small pool, exhaustively for two and three winners.
#[test]
fn small_pools_exhaustively() {
    let mut cases = 0u64;
    for winning_pool in 1..=60u64 {
        for losing_pool in 0..=60u64 {
            for a in 0..=winning_pool {
                let pay_a = winner_payout(a, winning_pool, losing_pool).unwrap();
                assert_eq!(pay_a as u128, reference(a, winning_pool, losing_pool));
                for b in 0..=(winning_pool - a) {
                    let c = winning_pool - a - b;
                    let pay_b = winner_payout(b, winning_pool, losing_pool).unwrap();
                    let pay_c = winner_payout(c, winning_pool, losing_pool).unwrap();
                    let paid = pay_a + pay_b + pay_c;
                    let winners = [a, b, c].iter().filter(|s| **s > 0).count() as u64;
                    assert!(paid <= winning_pool + losing_pool);
                    assert!(winning_pool + losing_pool - paid < winners);
                    cases += 1;
                }
            }
        }
    }
    assert!(cases > 1_000_000);
}

/// A larger stake never gets less than a smaller one. In fact it gets more, by at least
/// the difference of the stakes.
#[test]
fn a_larger_stake_never_gets_less() {
    let mut rng = Rng::new(0xB16_B0B);
    for i in 0..200_000u64 {
        // Half of the cases within the caps, half with arbitrary 64-bit pools.
        let limit = if i % 2 == 0 { SIDE_CAP } else { u64::MAX };
        let winning_pool = rng.magnitude(limit);
        let losing_pool = rng.magnitude(limit);
        let a = rng.range(0, winning_pool);
        let b = match rng.below(3) {
            // neighbours: the place where a rounding mistake would show
            0 => a.saturating_add(1).min(winning_pool),
            _ => rng.range(0, winning_pool),
        };
        let (small, large) = (a.min(b), a.max(b));
        let pay_small = winner_payout(small, winning_pool, losing_pool);
        let pay_large = winner_payout(large, winning_pool, losing_pool);
        match (pay_small, pay_large) {
            (Ok(s), Ok(l)) => {
                assert!(l >= s, "{large} got {l}, {small} got {s}");
                assert!(l - s >= large - small);
            }
            // Only far outside the caps: if the smaller stake does not fit in 64 bits,
            // neither does the larger.
            (Err(e), l) => {
                assert!(limit == u64::MAX);
                assert_eq!(e, PayoutError::Overflow);
                assert_eq!(l, Err(PayoutError::Overflow));
            }
            (Ok(_), Err(e)) => {
                assert!(limit == u64::MAX);
                assert_eq!(e, PayoutError::Overflow);
            }
        }
    }
}

/// A cancelled market returns exactly `yes_amount + no_amount` to every position, and so
/// exactly everything that was staked. One-sided markets included.
#[test]
fn a_cancelled_market_returns_every_stake() {
    let mut rng = Rng::new(0xCA_FE);
    let mut one_sided = 0u64;
    for _ in 0..30_000 {
        let book = random_book(&mut rng, false);
        if book.yes_pool == 0 || book.no_pool == 0 {
            one_sided += 1;
        }
        for state in [STATE_CANCELLED_ONE_SIDED, STATE_CANCELLED_HALTED] {
            let mut paid = 0u64;
            for p in &book.positions {
                let amount = claim_amount(state, p.yes, p.no, book.yes_pool, book.no_pool);
                assert_eq!(amount, Ok(p.yes + p.no));
                paid += p.yes + p.no;
            }
            assert_eq!(paid, book.total());
        }
    }
    assert!(
        one_sided > 100,
        "only {one_sided} one-sided markets were generated"
    );
}

// ---------------------------------------------------------------------------------------
// limits
// ---------------------------------------------------------------------------------------

/// No input within the caps overflows or fails, in any settled state, and no claim is
/// larger than the 2 SOL a market can hold.
#[test]
fn nothing_within_the_caps_fails() {
    let mut rng = Rng::new(0x5AFE);
    for _ in 0..200_000 {
        let yes_pool = rng.range(0, SIDE_CAP);
        let no_pool = rng.range(0, SIDE_CAP);
        let yes = rng.range(0, yes_pool.min(WALLET_SIDE_CAP));
        let no = rng.range(0, no_pool.min(WALLET_SIDE_CAP));
        for state in SETTLED_STATES {
            let amount = claim_amount(state, yes, no, yes_pool, no_pool)
                .unwrap_or_else(|e| panic!("{e:?}: {state} {yes} {no} {yes_pool} {no_pool}"));
            assert!(amount <= yes_pool + no_pool);
            assert!(amount <= 2 * SIDE_CAP);
        }
    }
    // The corners.
    for state in SETTLED_STATES {
        for yes_pool in [0, 1, MIN_BET, WALLET_SIDE_CAP, SIDE_CAP - 1, SIDE_CAP] {
            for no_pool in [0, 1, MIN_BET, WALLET_SIDE_CAP, SIDE_CAP - 1, SIDE_CAP] {
                for yes in [0, 1, MIN_BET, WALLET_SIDE_CAP] {
                    for no in [0, 1, MIN_BET, WALLET_SIDE_CAP] {
                        if yes > yes_pool || no > no_pool {
                            continue;
                        }
                        let amount = claim_amount(state, yes, no, yes_pool, no_pool).unwrap();
                        assert!(amount <= yes_pool + no_pool);
                    }
                }
            }
        }
    }
    // The largest claim there can be: one wallet alone on a side takes a full pool.
    assert_eq!(
        claim_amount(STATE_YES_WON, WALLET_SIDE_CAP, 0, WALLET_SIDE_CAP, SIDE_CAP),
        Ok(WALLET_SIDE_CAP + SIDE_CAP)
    );
}

/// Inputs far outside the caps give either the exact number or an error, never a wrong
/// number.
#[test]
fn far_outside_the_caps_the_answer_is_exact_or_an_error() {
    let mut rng = Rng::new(0xFA2_0FF);
    let mut overflows = 0u64;
    let mut exact = 0u64;
    for i in 0..300_000u64 {
        // A third of the cases sit at the very top of the 64-bit range.
        let big = |rng: &mut Rng| {
            if i % 3 == 0 {
                u64::MAX - rng.magnitude(u64::MAX) + 1
            } else {
                rng.magnitude(u64::MAX)
            }
        };
        let winning_pool = big(&mut rng);
        let losing_pool = big(&mut rng);
        let stake = match rng.below(4) {
            0 => winning_pool,
            1 => rng.magnitude(winning_pool),
            _ => rng.range(1, winning_pool),
        };
        let want = reference(stake, winning_pool, losing_pool);
        match winner_payout(stake, winning_pool, losing_pool) {
            Ok(got) => {
                assert_eq!(got as u128, want, "{stake} {winning_pool} {losing_pool}");
                assert_exact_floor(got, stake, winning_pool, losing_pool);
                exact += 1;
            }
            Err(e) => {
                assert_eq!(e, PayoutError::Overflow);
                assert!(want > u64::MAX as u128, "refused although {want} fits");
                overflows += 1;
            }
        }
        // The same through `claim_amount`, for both winners.
        assert_eq!(
            claim_amount(STATE_YES_WON, stake, 0, winning_pool, losing_pool),
            winner_payout(stake, winning_pool, losing_pool)
        );
        assert_eq!(
            claim_amount(STATE_NO_WON, 0, stake, losing_pool, winning_pool),
            winner_payout(stake, winning_pool, losing_pool)
        );
    }
    assert!(
        overflows > 10_000 && exact > 10_000,
        "{overflows} overflows, {exact} exact"
    );

    // The largest inputs there are.
    assert_eq!(
        winner_payout(u64::MAX, u64::MAX, u64::MAX),
        Err(PayoutError::Overflow)
    );
    assert_eq!(winner_payout(u64::MAX, u64::MAX, 0), Ok(u64::MAX));
    assert_eq!(
        winner_payout(u64::MAX, u64::MAX, 1),
        Err(PayoutError::Overflow)
    );
    assert_eq!(winner_payout(1, u64::MAX, u64::MAX), Ok(2));
    assert_eq!(winner_payout(1, 1, u64::MAX), Err(PayoutError::Overflow));
    assert_eq!(winner_payout(1, 1, u64::MAX - 1), Ok(u64::MAX));
    assert_eq!(winner_payout(1, 2, u64::MAX), Ok(1 + u64::MAX / 2));

    // A cancelled market whose two stakes do not fit in 64 bits together.
    for state in [STATE_CANCELLED_ONE_SIDED, STATE_CANCELLED_HALTED] {
        assert_eq!(
            claim_amount(state, u64::MAX, 1, u64::MAX, u64::MAX),
            Err(PayoutError::Overflow)
        );
        assert_eq!(
            claim_amount(state, u64::MAX - 1, 1, u64::MAX, u64::MAX),
            Ok(u64::MAX)
        );
    }
}

/// Numbers the program never stores are refused, not paid: a stake larger than its pool
/// (it would be paid more than the market holds), in every settled state.
#[test]
fn a_stake_above_its_pool_is_refused() {
    let mut rng = Rng::new(0xBAD_5EED);
    for _ in 0..50_000 {
        let pool = rng.magnitude(u64::MAX - 1);
        let other = rng.magnitude(u64::MAX);
        let stake = pool + rng.magnitude(u64::MAX - pool);
        assert_eq!(
            winner_payout(stake, pool, other),
            Err(PayoutError::Inconsistent)
        );
        for state in SETTLED_STATES {
            assert_eq!(
                claim_amount(state, stake, 0, pool, other),
                Err(PayoutError::Inconsistent)
            );
            assert_eq!(
                claim_amount(state, 0, stake, other, pool),
                Err(PayoutError::Inconsistent)
            );
        }
    }
    // A stake against an empty winning pool is the same case.
    assert_eq!(winner_payout(1, 0, 5), Err(PayoutError::Inconsistent));
    assert_eq!(winner_payout(0, 0, 5), Ok(0));
    assert_eq!(
        claim_amount(STATE_YES_WON, 1, 0, 0, 5),
        Err(PayoutError::Inconsistent)
    );
}

/// An open market, or a state byte that does not exist, pays nothing: it is an error.
#[test]
fn only_settled_markets_pay() {
    let mut rng = Rng::new(0x0BE_4);
    for _ in 0..20_000 {
        let book = random_book(&mut rng, false);
        let p = book.positions[rng.below(book.positions.len() as u64) as usize];
        assert_eq!(
            claim_amount(STATE_OPEN, p.yes, p.no, book.yes_pool, book.no_pool),
            Err(PayoutError::NotSettled)
        );
        let unknown = rng.range(5, 255) as u8;
        assert_eq!(
            claim_amount(unknown, p.yes, p.no, book.yes_pool, book.no_pool),
            Err(PayoutError::NotSettled)
        );
    }
    assert_eq!(
        (
            STATE_OPEN,
            STATE_YES_WON,
            STATE_NO_WON,
            STATE_CANCELLED_ONE_SIDED,
            STATE_CANCELLED_HALTED
        ),
        (0, 1, 2, 3, 4)
    );
}
