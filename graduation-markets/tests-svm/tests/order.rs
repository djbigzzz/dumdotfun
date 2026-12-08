//! order (DESIGN.md 3.2): the ORDER of the refusals of DESIGN 2.6.
//!
//! "The program's checks run in the order in which this section lists them, and the first
//! one that fails gives the error." The other files break one thing at a time, so two
//! checks could change places in the program and no test would notice. Here every test
//! breaks two (or more) rows at once and expects the code of the EARLIER row.
//!
//! - `bet`: for every pair of rows of the table of 2.6 that real states can break together
//!   (all 55 pairs of the 11 rows below), a real state that breaks both and nothing
//!   earlier; then the rows peeled off one by one from "everything broken at once"; and
//!   Anchor's address check (2006) in front of every row.
//! - `settle`: all 16 combinations of the four conditions of its table (one side empty,
//!   sold out in time, a halt, 60 seconds past the deadline): the first line that applies
//!   decides.
//! - `observe` and `settle`: market open, then curve genuine, then config genuine, in a
//!   state in which the instruction would otherwise succeed.
//!
//! Not here, because no real state can break it: the row "the market has the curve's
//! `created_at`" (`InvariantViolated`). Its place in the order is tested in `accounts`,
//! with a hand-made curve.
//!
//! Every state is reached by real transactions on the real launchpad. Nothing is written
//! into an account by hand. The wrong accounts are genuine launchpad accounts of the wrong
//! kind or of another token. Before a bet is sent, the test works out from the chain
//! (market, position, curve, settings, clock) which rows that bet breaks, and stops if the
//! state is not the one it meant to build.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

// ---------------------------------------------------------------------------------------
// The rows of the bet table, in the order of DESIGN 2.6
// ---------------------------------------------------------------------------------------

/// The rows of the bet table of DESIGN 2.6, in the order in which they are checked. (The
/// address row is Anchor's and comes before all of them; the `created_at` row cannot be
/// broken by a real state.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    /// `side` is 1 or 2.
    Side,
    /// `amount` >= MIN_BET.
    Small,
    /// `bonding_curve` is genuine for `mint`.
    Curve,
    /// The config account is genuine.
    Config,
    /// The market, if it exists, is open.
    Settled,
    /// The curve has never sold out.
    SoldOut,
    /// Less than 6 hours since creation.
    Time,
    /// At least half of the curve unsold, and no `half_sold_seen`.
    Progress,
    /// The settings show no halt, and no `halt_seen`.
    Halted,
    /// The pool of that side plus `amount` <= SIDE_CAP.
    PoolFull,
    /// This bettor's stake on that side plus `amount` <= WALLET_SIDE_CAP.
    WalletCap,
}

const ROWS: [Row; 11] = [
    Row::Side,
    Row::Small,
    Row::Curve,
    Row::Config,
    Row::Settled,
    Row::SoldOut,
    Row::Time,
    Row::Progress,
    Row::Halted,
    Row::PoolFull,
    Row::WalletCap,
];

impl Row {
    /// The error of the row (DESIGN 2.6 and 2.12).
    fn code(self) -> u32 {
        match self {
            Row::Side => gm_err::INVALID_SIDE,
            Row::Small => gm_err::BET_TOO_SMALL,
            Row::Curve => gm_err::INVALID_CURVE,
            Row::Config => gm_err::INVALID_CONFIG,
            Row::Settled => gm_err::MARKET_NOT_OPEN,
            Row::SoldOut => gm_err::BETTING_CLOSED_SOLD_OUT,
            Row::Time => gm_err::BETTING_CLOSED_TIME,
            Row::Progress => gm_err::BETTING_CLOSED_PROGRESS,
            Row::Halted => gm_err::BETTING_CLOSED_HALTED,
            Row::PoolFull => gm_err::POOL_FULL,
            Row::WalletCap => gm_err::WALLET_CAP_REACHED,
        }
    }
}

// ---------------------------------------------------------------------------------------
// Building a real state that breaks the wanted rows
// ---------------------------------------------------------------------------------------

/// What the state of the token and its market must break.
#[derive(Clone, Copy, Debug, Default)]
struct Want {
    settled: bool,
    sold: bool,
    time: bool,
    progress: bool,
    halted: bool,
    full: bool,
    wcap: bool,
}

/// The state rows among `rows`. A market is settled only once its betting is over, so
/// "settled" never comes alone: when no other row closes the betting, the 6 hours do.
fn want_for(rows: &[Row]) -> Want {
    let has = |r: Row| rows.contains(&r);
    let mut w = Want {
        settled: has(Row::Settled),
        sold: has(Row::SoldOut),
        time: has(Row::Time),
        progress: has(Row::Progress),
        halted: has(Row::Halted),
        full: has(Row::PoolFull),
        wcap: has(Row::WalletCap),
    };
    if w.settled && !(w.sold || w.time || w.progress || w.halted) {
        w.time = true;
    }
    w
}

struct Scene {
    env: Env,
    /// The token whose market is bet on.
    mint: Address,
    /// Another token of the launchpad, created five seconds earlier: its curve is "the
    /// genuine curve of another mint", and nobody ever bets on it.
    other: Address,
    /// The wallet that sends the bet under test.
    me: Keypair,
}

/// A real state, reached by real transactions only, that breaks what `w` asks for:
/// - full: both sides at exactly 1 SOL, four wallets of 0.25 SOL each (so that also an
///   invalid `side` finds a full pool);
/// - wcap: `me` holds exactly 0.25 SOL on both sides;
/// - neither: one other wallet holds the smallest bet on YES (the market exists and has
///   one side, so it can be cancelled as soon as its betting is over);
/// - progress: a real purchase leaves fewer than half of the curve's tokens;
/// - sold: a real purchase sells the curve out;
/// - halted: the admin pauses the launchpad (after the purchases, which a pause would
///   stop);
/// - time: the clock is at `created_at` + 6 hours;
/// - settled: `settle` is sent as soon as it succeeds for this market.
fn build(w: Want) -> Scene {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let other = create_token(&mut env, &creator, None).mint;
    warp_by(&mut env, 5);
    let launched = create_token(&mut env, &creator, None);
    let (mint, t0) = (launched.mint, launched.created_at);
    let me = wallet(&mut env, 10 * SOL);
    warp_to(&mut env, t0 + 30);

    if w.full {
        for side in [YES, NO] {
            for _ in 0..(if w.wcap { 3 } else { 4 }) {
                let k = wallet(&mut env, SOL);
                bet_ok(&mut env, &k, &mint, side, WALLET_SIDE_CAP);
            }
            if w.wcap {
                bet_ok(&mut env, &me, &mint, side, WALLET_SIDE_CAP);
            }
        }
    } else if w.wcap {
        bet_ok(&mut env, &me, &mint, YES, WALLET_SIDE_CAP);
        bet_ok(&mut env, &me, &mint, NO, WALLET_SIDE_CAP);
    } else {
        let first = wallet(&mut env, SOL);
        bet_ok(&mut env, &first, &mint, YES, MIN_BET);
    }

    let whale = wallet(&mut env, 200 * SOL);
    if w.progress && !w.sold {
        warp_to(&mut env, t0 + 600);
        buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    }
    if w.sold {
        warp_to(&mut env, t0 + 900);
        sell_out(&mut env, &whale, &mint);
    }
    if w.halted {
        warp_to(&mut env, t0 + 1_200);
        pause(&mut env);
    }
    if w.time {
        warp_to(&mut env, t0 + BETTING_SECONDS);
    }
    if w.settled {
        let m = market(&env, &mint);
        let two_sided = m.yes_pool > 0 && m.no_pool > 0;
        let crank = wallet(&mut env, SOL);
        if w.sold {
            // Settled at once: YES, or cancelled when only one side has bets.
        } else if two_sided {
            warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
        } else if !w.time {
            // One side only and inside the 6 hours: betting is over once a mark is set.
            assert!(w.progress || w.halted, "nothing closes the betting of this market");
            observe(&mut env, &crank, &mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
        }
        settle(&mut env, &crank, &mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
        assert_ne!(market(&env, &mint).state, STATE_OPEN);
    }
    Scene { env, mint, other, me }
}

// ---------------------------------------------------------------------------------------
// The bet under test, and which rows it breaks
// ---------------------------------------------------------------------------------------

struct Attempt {
    side: u8,
    amount: u64,
    accounts: BetAccounts,
}

/// The bet of `me`: 0.01 SOL on YES with the standard accounts, changed only where `rows`
/// asks for it: an invalid side; one lamport less than the smallest bet; the genuine curve
/// of the other token as `bonding_curve`; the token's own genuine curve as the config.
fn attempt(s: &Scene, rows: &[Row], invalid_side: u8) -> Attempt {
    let me = s.me.pubkey();
    let mut accounts = BetAccounts::standard(&me, &s.mint);
    if rows.contains(&Row::Curve) {
        accounts.bonding_curve = curve_address(&s.other);
    }
    if rows.contains(&Row::Config) {
        accounts.launchpad_config = curve_address(&s.mint);
    }
    Attempt {
        side: if rows.contains(&Row::Side) { invalid_side } else { YES },
        amount: if rows.contains(&Row::Small) { MIN_BET - 1 } else { MIN_BET },
        accounts,
    }
}

/// Which rows of the table the bet `a` breaks right now, in the table's order, worked out
/// from the chain and from DESIGN 2.6 - not from the program's answer. For an invalid
/// `side` a cap row counts as broken only when it is broken on both sides.
fn broken_rows(s: &Scene, a: &Attempt) -> Vec<Row> {
    let env = &s.env;
    let me = s.me.pubkey();
    let m = try_market(env, &s.mint);
    let p = try_position(env, &s.mint, &me);
    let c = curve_fields(env, &s.mint);
    let cfg = config_fields(env);
    let over = |held: u64, cap: u64| held.checked_add(a.amount).map_or(true, |sum| sum > cap);
    let (yes_pool, no_pool) = m.as_ref().map_or((0, 0), |m| (m.yes_pool, m.no_pool));
    let (yes_stake, no_stake) = p.as_ref().map_or((0, 0), |p| (p.yes_amount, p.no_amount));
    let cap_broken = |yes: u64, no: u64, cap: u64| match a.side {
        YES => over(yes, cap),
        NO => over(no, cap),
        _ => over(yes, cap) && over(no, cap),
    };

    let mut rows = Vec::new();
    if a.side != YES && a.side != NO {
        rows.push(Row::Side);
    }
    if a.amount < MIN_BET {
        rows.push(Row::Small);
    }
    if a.accounts.bonding_curve != curve_address(&s.mint) {
        rows.push(Row::Curve);
    }
    if a.accounts.launchpad_config != LAUNCHPAD_CONFIG {
        rows.push(Row::Config);
    }
    if m.as_ref().map_or(false, |m| m.state != STATE_OPEN) {
        rows.push(Row::Settled);
    }
    if c.completed_at != 0 {
        rows.push(Row::SoldOut);
    }
    if now(env) >= c.created_at + BETTING_SECONDS {
        rows.push(Row::Time);
    }
    if c.real_token_reserves < MIN_TOKENS_LEFT || m.as_ref().map_or(false, |m| m.half_sold_seen == 1) {
        rows.push(Row::Progress);
    }
    if cfg.shows_halt(c.created_at) || m.as_ref().map_or(false, |m| m.halt_seen == 1) {
        rows.push(Row::Halted);
    }
    if cap_broken(yes_pool, no_pool, SIDE_CAP) {
        rows.push(Row::PoolFull);
    }
    if cap_broken(yes_stake, no_stake, WALLET_SIDE_CAP) {
        rows.push(Row::WalletCap);
    }
    rows
}

/// (lamports, owner, data) of each address; `None` for nothing there.
fn raw(env: &Env, addresses: &[Address]) -> Vec<Option<(u64, Address, Vec<u8>)>> {
    addresses
        .iter()
        .map(|a| {
            env.svm
                .get_account(a)
                .filter(|x| x.lamports > 0 || !x.data.is_empty())
                .map(|x| (x.lamports, x.owner, x.data))
        })
        .collect()
}

/// Sends the bet `a` of `me` and requires: refused with `code` by this program, nothing
/// changed (market, both positions `me` could touch, curve, settings), and `me` lost only
/// the network fee.
fn refused(s: &mut Scene, a: &Attempt, code: u32) {
    let me = s.me.pubkey();
    let watch = [
        market_address(&s.mint),
        position_of(&s.mint, &me),
        a.accounts.market,
        a.accounts.position,
        curve_address(&s.mint),
        curve_address(&s.other),
        LAUNCHPAD_CONFIG,
    ];
    let before = raw(&s.env, &watch);
    let held = balance(&s.env, &me);
    let ix = ix_bet_with(&a.accounts, a.side, a.amount);
    let e = gm_fails_with(send(&mut s.env, &[ix], &s.me, &[]), code);
    assert_eq!(raw(&s.env, &watch), before, "a refused bet changes nothing");
    assert_eq!(balance(&s.env, &me), held - e.fee, "the sender lost only the network fee");
}

/// A real state that breaks every row of `rows` and no row before the earliest of them;
/// the bet must be refused with the code of that earliest row. Returns how many bets were
/// sent (two for an invalid side: 0 and 3).
fn check(rows: &[Row]) -> usize {
    let first = *rows.iter().min().expect("at least one row");
    let sides: &[u8] = if rows.contains(&Row::Side) { &[0, 3] } else { &[YES] };
    for &side in sides {
        let mut s = build(want_for(rows));
        let a = attempt(&s, rows, side);
        let broken = broken_rows(&s, &a);
        for r in rows {
            assert!(broken.contains(r), "the state must break {r:?}; it breaks {broken:?}");
        }
        assert_eq!(broken[0], first, "no row before {first:?} may be broken; broken: {broken:?}");
        refused(&mut s, &a, first.code());
        println!(
            "rows broken {broken:?} (side {side}): refused with {} {}",
            first.code(),
            error_name(first.code())
        );
    }
    sides.len()
}

/// `first` together with each later row of the table, one pair at a time.
fn comes_before_every_later_row(first: Row) {
    let later: Vec<Row> = ROWS.iter().copied().filter(|r| *r > first).collect();
    assert!(!later.is_empty());
    for second in later {
        check(&[first, second]);
    }
}

// ---------------------------------------------------------------------------------------
// bet: every pair of rows, the earlier row gives the error
// ---------------------------------------------------------------------------------------

#[test]
fn bet_invalid_side_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Side);
}

#[test]
fn bet_too_small_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Small);
}

#[test]
fn bet_invalid_curve_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Curve);
}

#[test]
fn bet_invalid_config_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Config);
}

#[test]
fn bet_market_not_open_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Settled);
}

#[test]
fn bet_sold_out_comes_before_every_later_row() {
    comes_before_every_later_row(Row::SoldOut);
}

#[test]
fn bet_time_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Time);
}

#[test]
fn bet_progress_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Progress);
}

#[test]
fn bet_halted_comes_before_every_later_row() {
    comes_before_every_later_row(Row::Halted);
}

#[test]
fn bet_pool_full_comes_before_wallet_cap() {
    comes_before_every_later_row(Row::PoolFull);
}

/// The pairs above are all 55 pairs of the 11 rows.
#[test]
fn bet_the_pair_tests_cover_all_55_pairs() {
    let pairs: usize = ROWS.iter().map(|first| ROWS.iter().filter(|r| *r > first).count()).sum();
    assert_eq!(pairs, 55);
    for pair in ROWS.windows(2) {
        assert!(pair[0] < pair[1], "ROWS is in the order of the table");
    }
}

/// Each row alone gives its own code (the premise of the pair tests; `bet` tests each of
/// them with more cases). "Settled" comes with the 6 hours over: see `want_for`.
#[test]
fn bet_each_row_alone_gives_its_own_code() {
    for row in ROWS {
        check(&[row]);
    }
}

/// Every row broken at once: a bet with side 0 (and 3) of 0.01 SOL minus one lamport, with
/// the curve of another token and a curve as config, on a market settled YES whose curve
/// sold out, 6 hours after launch, with the launchpad paused, both pools full and the
/// wallet at its cap on both sides. Then the rows are taken away one by one from the
/// front: each time the first row that is left gives the error.
#[test]
fn bet_rows_peeled_off_one_by_one_from_everything_broken_at_once() {
    for k in 0..ROWS.len() {
        check(&ROWS[k..]);
    }
}

/// Anchor's address check (the address row of the table, error 2006) comes before every
/// row: the bet names the market and the position of another token, and breaks one row
/// of the table as well.
#[test]
fn bet_anchors_address_check_comes_before_every_row() {
    for row in ROWS {
        for side in if row == Row::Side { vec![0u8, 3] } else { vec![YES] } {
            let mut s = build(want_for(&[row]));
            let mut a = attempt(&s, &[row], side);
            assert!(broken_rows(&s, &a).contains(&row), "the state must break {row:?}");
            a.accounts.market = market_address(&s.other);
            a.accounts.position = position_of(&s.other, &s.me.pubkey());
            refused(&mut s, &a, gm_err::ANCHOR_CONSTRAINT_SEEDS);
            println!("wrong market address and {row:?} broken: refused with 2006 ConstraintSeeds");
        }
    }
}

// ---------------------------------------------------------------------------------------
// settle: the first line of the table that applies decides
// ---------------------------------------------------------------------------------------

/// The table of `settle` in DESIGN 2.6 has four conditions. All 16 combinations of them,
/// each reached by real transactions:
/// - one side empty: only YES has a bet (otherwise both sides have one);
/// - sold out in time: a real purchase sells the curve out one hour after launch;
/// - a halt: the admin pauses the launchpad two hours after launch; nobody observes;
/// - past the deadline: `settle` is sent at `deadline` + 60 (otherwise 7 hours after
///   launch, when the betting of a one-sided market is over in every combination).
/// Expected, from the table: line 1 (state 3) whenever one side is empty; else line 2
/// (state 1) whenever the curve sold out in time; else line 3 (state 4) with a halt past
/// the deadline; else line 4 (state 2) past the deadline; else `TooEarly`. So a market in
/// which several lines apply gets the earliest: one-sided and sold out is cancelled, not
/// YES; sold out and halted is YES, not cancelled; halted is cancelled, not NO.
#[test]
fn settle_the_first_line_that_applies_decides_in_all_16_combinations() {
    let mut seen = [0usize; 5];
    for mask in 0..16u8 {
        let (one_sided, sold, halted, grace_over) = (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0);
        let mut env = setup();
        let creator = wallet(&mut env, 10 * SOL);
        let launched = create_token(&mut env, &creator, None);
        let (mint, t0) = (launched.mint, launched.created_at);
        let deadline = t0 + OUTCOME_SECONDS;
        let y = wallet(&mut env, SOL);
        let n = wallet(&mut env, SOL);
        let crank = wallet(&mut env, SOL);
        warp_to(&mut env, t0 + 30);
        bet_ok(&mut env, &y, &mint, YES, 100_000_000);
        if !one_sided {
            bet_ok(&mut env, &n, &mint, NO, 200_000_000);
        }
        if sold {
            warp_to(&mut env, t0 + 3_600);
            let whale = wallet(&mut env, 200 * SOL);
            sell_out(&mut env, &whale, &mint);
        }
        if halted {
            warp_to(&mut env, t0 + 7_200);
            pause(&mut env);
        }
        warp_to(&mut env, if grace_over { deadline + SETTLE_GRACE_SECONDS } else { t0 + BETTING_SECONDS + 3_600 });

        // Which lines apply, from the chain.
        let m = market(&env, &mint);
        let c = curve_fields(&env, &mint);
        let cfg = config_fields(&env);
        let clock = now(&env);
        let betting_over =
            clock >= m.created_at + BETTING_SECONDS || c.completed_at != 0 || m.half_sold_seen == 1 || m.halt_seen == 1;
        let line1 = (m.yes_pool == 0 || m.no_pool == 0) && betting_over;
        let line2 = c.completed_at != 0 && c.completed_at < deadline;
        let past = clock >= deadline + SETTLE_GRACE_SECONDS;
        let line3 = past && (m.halt_seen == 1 || cfg.shows_halt(m.created_at));
        let line4 = past;
        assert_eq!(
            (line1, line2, line3, line4),
            (one_sided, sold, halted && grace_over, grace_over),
            "the state is the one this combination means"
        );
        assert_eq!((m.half_sold_seen, m.halt_seen), (0, 0), "nobody observed");
        let expected = if line1 {
            Some(STATE_CANCELLED_ONE_SIDED)
        } else if line2 {
            Some(STATE_YES_WON)
        } else if line3 {
            Some(STATE_CANCELLED_HALTED)
        } else if line4 {
            Some(STATE_NO_WON)
        } else {
            None
        };

        let market_addr = market_address(&mint);
        let lamports = balance(&env, &market_addr);
        let result = settle(&mut env, &crank, &mint);
        match expected {
            Some(state) => {
                result.unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
                assert_eq!(
                    market(&env, &mint),
                    MarketAccount { state, settled_at: clock, ..m },
                    "one side empty {one_sided}, sold out {sold}, halt {halted}, past the deadline {grace_over}"
                );
                seen[state as usize] += 1;
            }
            None => {
                gm_fails_with(result, gm_err::TOO_EARLY);
                assert_eq!(market(&env, &mint), m, "a refused settle changes nothing");
                seen[0] += 1;
            }
        }
        assert_eq!(balance(&env, &market_addr), lamports, "settle moves no SOL");
        println!(
            "one side empty {one_sided:5}, sold out in time {sold:5}, halt {halted:5}, past the deadline {grace_over:5}: {}",
            match expected {
                Some(state) => format!("state {state}"),
                None => "TooEarly".to_string(),
            }
        );
    }
    // 8 combinations are one-sided (state 3); of the other 8: 4 sold out (state 1), 1
    // halted past the deadline (state 4), 1 past the deadline (state 2), 2 too early.
    assert_eq!(seen, [2, 4, 1, 8, 1], "[TooEarly, state 1, state 2, state 3, state 4]");
}

// ---------------------------------------------------------------------------------------
// observe and settle: market open, then curve, then config
// ---------------------------------------------------------------------------------------

/// DESIGN 2.6: `observe` and `settle` check that the market is open, then the curve, then
/// (with the curve) its `created_at`, then the config. Shown in a state in which both
/// instructions WOULD succeed with the right accounts: a two-sided market whose curve
/// sold out an hour after launch, not yet observed and not yet settled.
/// - open market: a wrong curve and a wrong config together give `InvalidCurve`; a wrong
///   curve alone `InvalidCurve`; a wrong config alone `InvalidConfig`. The wrong curve is
///   the genuine curve of another token, created five seconds earlier: it fails "genuine
///   for this mint" and would also fail "`created_at` equal", and the earlier check gives
///   the error.
/// - with the right accounts `observe` then marks and `settle` then records YES;
/// - settled market: every combination, the right accounts included, gives
///   `MarketNotOpen`.
#[test]
fn observe_and_settle_check_the_market_then_the_curve_then_the_config() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let other = create_token(&mut env, &creator, None);
    warp_by(&mut env, 5);
    let launched = create_token(&mut env, &creator, None);
    let (mint, t0) = (launched.mint, launched.created_at);
    assert_ne!(other.created_at, t0, "the other token has another creation time");
    let y = wallet(&mut env, SOL);
    let n = wallet(&mut env, SOL);
    let crank = wallet(&mut env, SOL);
    warp_to(&mut env, t0 + 30);
    bet_ok(&mut env, &y, &mint, YES, 100_000_000);
    bet_ok(&mut env, &n, &mint, NO, 200_000_000);
    warp_to(&mut env, t0 + 3_600);
    let whale = wallet(&mut env, 200 * SOL);
    sell_out(&mut env, &whale, &mint);

    let standard = MarketAccounts::standard(&mint);
    let wrong_curve = MarketAccounts { bonding_curve: curve_address(&other.mint), ..standard };
    let wrong_config = MarketAccounts { launchpad_config: curve_address(&mint), ..standard };
    let wrong_both = MarketAccounts { launchpad_config: curve_address(&mint), ..wrong_curve };
    let watch = [standard.market, standard.bonding_curve, wrong_curve.bonding_curve, LAUNCHPAD_CONFIG];
    let send_refused = |env: &mut Env, what: &str, ix: Instruction, code: u32| {
        warp_by(env, 1);
        let before = raw(env, &watch);
        let held = balance(env, &crank.pubkey());
        let e = gm_fails_with(send(env, &[ix], &crank, &[]), code);
        assert_eq!(raw(env, &watch), before, "{what}: a refused call changes nothing");
        assert_eq!(balance(env, &crank.pubkey()), held - e.fee, "{what}: only the network fee");
        println!("{what}: refused with {code} {}", error_name(code));
    };

    for (what, accounts, code) in [
        ("open market, wrong curve and wrong config", wrong_both, gm_err::INVALID_CURVE),
        ("open market, wrong curve", wrong_curve, gm_err::INVALID_CURVE),
        ("open market, wrong config", wrong_config, gm_err::INVALID_CONFIG),
    ] {
        send_refused(&mut env, &format!("observe, {what}"), ix_observe_with(&accounts), code);
        send_refused(&mut env, &format!("settle, {what}"), ix_settle_with(&accounts), code);
    }

    // The same two instructions with the right accounts succeed.
    observe(&mut env, &crank, &mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(&env, &mint).half_sold_seen, 1);
    settle(&mut env, &crank, &mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);

    for (what, accounts) in [
        ("settled market, wrong curve and wrong config", wrong_both),
        ("settled market, wrong curve", wrong_curve),
        ("settled market, wrong config", wrong_config),
        ("settled market, right accounts", standard),
    ] {
        send_refused(&mut env, &format!("observe, {what}"), ix_observe_with(&accounts), gm_err::MARKET_NOT_OPEN);
        send_refused(&mut env, &format!("settle, {what}"), ix_settle_with(&accounts), gm_err::MARKET_NOT_OPEN);
    }
}
