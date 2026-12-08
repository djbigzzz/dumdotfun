//! limits (DESIGN.md 3.2): compute units of each instruction, recorded; each fits the
//! default budget; the size of a transaction with one `bet`.
//!
//! Each instruction is measured in its typical case and its worst case and printed (run
//! with --nocapture). The bounds asserted are generous (about three times what was
//! measured when this file was written) so that they catch a real regression, not noise;
//! every instruction must also fit the default budget of 200,000 compute units that a
//! transaction without a compute-budget instruction gets.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// The default compute budget of one instruction when the transaction sets none.
const DEFAULT_BUDGET: u64 = 200_000;
/// Generous upper bounds (measured: first bet about 30,000; the others about 5,000).
const BET_BOUND: u64 = 80_000;
const OTHER_BOUND: u64 = 25_000;

/// `(consumed, budget)` from the line "Program <this program> consumed N of M compute
/// units" of a transaction that holds one instruction of this program.
fn consumed(tx: &TxOk) -> (u64, u64) {
    let prefix = format!("Program {} consumed ", gm_program_id());
    let lines: Vec<&String> = tx.logs.iter().filter(|l| l.starts_with(&prefix)).collect();
    assert_eq!(lines.len(), 1, "one graduation_markets instruction expected:\n{tx:?}");
    let rest = &lines[0][prefix.len()..];
    let mut words = rest.split_whitespace();
    let n: u64 = words.next().unwrap().parse().unwrap();
    assert_eq!(words.next(), Some("of"));
    let m: u64 = words.next().unwrap().parse().unwrap();
    (n, m)
}

/// Records one measurement: prints it and asserts it fits the default budget and `bound`.
fn record(what: &str, tx: &TxOk, bound: u64) -> u64 {
    let (n, m) = consumed(tx);
    println!("{what:<58} {n:>7} compute units");
    assert_eq!(m, DEFAULT_BUDGET, "{what}: the transaction ran on the default budget");
    assert_eq!(n, tx.compute_units, "{what}: the transaction holds only this instruction");
    assert!(n < DEFAULT_BUDGET, "{what}: {n} does not fit the default budget");
    assert!(n <= bound, "{what}: {n} compute units, above the bound of {bound}");
    n
}

fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// Two wallets bet 0.1 SOL on YES and on NO.
fn two_sided(env: &mut Env, mint: &Address) -> (Keypair, Keypair) {
    let y = wallet(env, SOL);
    let n = wallet(env, SOL);
    warp_by(env, 30);
    bet_ok(env, &y, mint, YES, SOL / 10);
    bet_ok(env, &n, mint, NO, SOL / 10);
    (y, n)
}

fn buy_past_half(env: &mut Env, mint: &Address) {
    let buyer = wallet(env, 50 * SOL);
    warp_by(env, 60);
    buy_until_below(env, &buyer, mint, MIN_TOKENS_LEFT);
}

fn sell_the_curve_out(env: &mut Env, mint: &Address) {
    let whale = wallet(env, 100 * SOL);
    warp_by(env, 60);
    sell_out(env, &whale, mint);
}

fn settle_ok(env: &mut Env, mint: &Address) -> TxOk {
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"))
}

fn observe_ok(env: &mut Env, mint: &Address) -> TxOk {
    let crank = wallet(env, SOL);
    observe(env, &crank, mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"))
}

/// `bet`: worst case the first bet, which creates both accounts (also when somebody sent
/// SOL to the market's address first, so creation takes the allocate-and-assign path and
/// two top-up transfers); a bet that creates only a position; typical, a bet into an
/// existing position.
#[test]
fn bet_compute_units_typical_and_worst_case() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (prefunded, _) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    let y = wallet(&mut env, SOL);
    let stranger = wallet(&mut env, SOL);
    warp_by(&mut env, 30);

    let first = bet_ok(&mut env, &x, &mint, YES, SOL / 10);
    let worst = record("bet, first bet: creates market and position (worst)", &first, BET_BOUND);
    send(&mut env, &[ix_transfer_sol(&stranger.pubkey(), &market_address(&prefunded), 700_000)], &stranger, &[])
        .expect("transfer to the market address");
    let tx = bet_ok(&mut env, &x, &prefunded, YES, SOL / 10);
    let worst_prefunded = record("bet, first bet on a market address that holds SOL", &tx, BET_BOUND);
    let tx = bet_ok(&mut env, &y, &mint, NO, SOL / 10);
    let new_position = record("bet, creates a position in an existing market", &tx, BET_BOUND);
    let tx = bet_ok(&mut env, &x, &mint, YES, SOL / 10);
    let typical = record("bet, into an existing position (typical)", &tx, BET_BOUND);
    let tx = bet_ok(&mut env, &x, &mint, NO, SOL / 10);
    record("bet, the other side of an existing position", &tx, BET_BOUND);

    // The same wallet and the same two addresses, so the same bump searches: creating the
    // accounts is what costs more. (Across wallets the numbers move in steps of about
    // 1,500 units with the number of tries the bump search needs for each run's random
    // addresses; the canonical bumps of this run are printed.)
    assert!(typical < worst, "the first bet costs more than a later bet by the same wallet");
    let market_addr = market_address(&mint);
    println!(
        "bumps of this run: market {}, X's position {}, Y's position {}, prefunded market {}",
        market_bump(&mint),
        position_bump(&market_addr, &x.pubkey()),
        position_bump(&market_addr, &y.pubkey()),
        market_bump(&prefunded)
    );
    println!("largest bet of this run: {}", worst.max(worst_prefunded).max(new_position));
}

/// `observe`: one mark (half sold), one mark (halt), both marks in one call (worst).
#[test]
fn observe_compute_units() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    two_sided(&mut env, &mint);
    buy_past_half(&mut env, &mint);
    let tx = observe_ok(&mut env, &mint);
    assert_eq!(market(&env, &mint).half_sold_seen, 1);
    record("observe, sets half_sold_seen", &tx, OTHER_BOUND);

    let mut env = setup();
    let (mint, _) = launch(&mut env);
    two_sided(&mut env, &mint);
    pause(&mut env);
    let tx = observe_ok(&mut env, &mint);
    assert_eq!(market(&env, &mint).halt_seen, 1);
    record("observe, sets halt_seen", &tx, OTHER_BOUND);

    let mut env = setup();
    let (mint, _) = launch(&mut env);
    two_sided(&mut env, &mint);
    buy_past_half(&mut env, &mint);
    pause(&mut env);
    let tx = observe_ok(&mut env, &mint);
    let m = market(&env, &mint);
    assert_eq!((m.half_sold_seen, m.halt_seen), (1, 1));
    record("observe, sets both marks (worst)", &tx, OTHER_BOUND);
}

/// `settle`: each of the four results.
#[test]
fn settle_compute_units() {
    let mut env = setup();
    let (yes, t0) = launch(&mut env);
    let (no, _) = launch(&mut env);
    let (one_sided, _) = launch(&mut env);
    two_sided(&mut env, &yes);
    two_sided(&mut env, &no);
    let lone = wallet(&mut env, SOL);
    bet_ok(&mut env, &lone, &one_sided, YES, SOL / 10);

    sell_the_curve_out(&mut env, &yes);
    let tx = settle_ok(&mut env, &yes);
    assert_eq!(market(&env, &yes).state, STATE_YES_WON);
    record("settle, YES won", &tx, OTHER_BOUND);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    let tx = settle_ok(&mut env, &one_sided);
    assert_eq!(market(&env, &one_sided).state, STATE_CANCELLED_ONE_SIDED);
    record("settle, cancelled: one side had no bets", &tx, OTHER_BOUND);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let tx = settle_ok(&mut env, &no);
    assert_eq!(market(&env, &no).state, STATE_NO_WON);
    record("settle, NO won", &tx, OTHER_BOUND);

    let mut env = setup();
    let (halted, t0) = launch(&mut env);
    two_sided(&mut env, &halted);
    pause(&mut env);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let tx = settle_ok(&mut env, &halted);
    assert_eq!(market(&env, &halted).state, STATE_CANCELLED_HALTED);
    record("settle, cancelled: launchpad halted", &tx, OTHER_BOUND);
}

/// `claim`: a winner, a loser (paid 0, rent back), a position on both sides, a cancelled
/// stake.
#[test]
fn claim_compute_units() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let (one_sided, _) = launch(&mut env);
    let (winner, loser) = two_sided(&mut env, &mint);
    let both = wallet(&mut env, SOL);
    bet_ok(&mut env, &both, &mint, YES, SOL / 20);
    bet_ok(&mut env, &both, &mint, NO, SOL / 20);
    let lone = wallet(&mut env, SOL);
    bet_ok(&mut env, &lone, &one_sided, NO, SOL / 10);
    sell_the_curve_out(&mut env, &mint);
    settle_ok(&mut env, &mint);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    settle_ok(&mut env, &one_sided);

    let (paid, tx) = claim_ok(&mut env, &winner, &mint);
    assert!(paid > 0);
    record("claim, a winner", &tx, OTHER_BOUND);
    let (paid, tx) = claim_ok(&mut env, &loser, &mint);
    assert_eq!(paid, 0);
    record("claim, a loser (rent back only)", &tx, OTHER_BOUND);
    let (_, tx) = claim_ok(&mut env, &both, &mint);
    record("claim, a position on both sides", &tx, OTHER_BOUND);
    let (paid, tx) = claim_ok(&mut env, &lone, &one_sided);
    assert_eq!(paid, SOL / 10);
    record("claim, a cancelled market", &tx, OTHER_BOUND);
}

/// `ComputeBudget::SetComputeUnitPrice`, as wallets add it.
fn ix_compute_unit_price(micro_lamports: u64) -> Instruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction { program_id: COMPUTE_BUDGET_PROGRAM_ID, accounts: vec![], data }
}

/// The size of a transaction with one `bet`, and of the others. One bet, signed by the
/// bettor who pays the fee, is a legacy transaction of exactly 385 bytes:
///   1 (signature count) + 64 (signature)
///   + message: 3 (header) + 1 (key count) + 8 x 32 (bettor, market, position, mint,
///     curve, config, System program, this program) + 32 (blockhash) + 1 (instruction
///     count) + 1 (program index) + 1 (account count) + 7 (account indices) + 1 (data
///     length) + 17 (data: 8 discriminator + 1 side + 8 amount) = 320.
/// The packet limit is 1,232 bytes.
#[test]
fn transaction_sizes() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let me = bettor.pubkey();

    let one_bet = [ix_bet(&me, &mint, YES, SOL / 10)];
    let size = tx_size(&one_bet, &me);
    println!("{:<58} {size:>7} bytes", "transaction with one bet");
    assert_eq!(size, 385);
    assert!(size <= MAX_TX_SIZE);
    // It is a real, accepted transaction of that size.
    send(&mut env, &one_bet, &bettor, &[]).expect("the one-bet transaction");

    // As a wallet sends it: a compute-unit limit and a priority price in front.
    let wallet_style = [ix_compute_unit_limit(BET_BOUND as u32), ix_compute_unit_price(1_000), ix_bet(&me, &mint, YES, SOL / 10)];
    let size = tx_size(&wallet_style, &me);
    println!("{:<58} {size:>7} bytes", "one bet with compute-unit limit and price");
    assert!(size <= MAX_TX_SIZE);
    send(&mut env, &wallet_style, &bettor, &[]).expect("a bet under a compute-unit limit of the bound");

    // A launch, its first purchase and a bet in one transaction (DESIGN 3.2 bet row).
    let creator = Keypair::new();
    let new_mint = Keypair::new().pubkey();
    let mut launch_and_bet = ixs_create_token(&creator.pubkey(), &new_mint, Some(SOL));
    launch_and_bet.push(ix_bet(&creator.pubkey(), &new_mint, YES, SOL / 10));
    let size = tx_size(&launch_and_bet, &creator.pubkey());
    println!("{:<58} {size:>7} bytes", "create_token + first buy + bet");
    assert!(size <= MAX_TX_SIZE);

    for (what, ixs) in [
        ("observe", vec![ix_observe(&mint)]),
        ("settle", vec![ix_settle(&mint)]),
        ("claim", vec![ix_claim(&mint, &me)]),
    ] {
        let size = tx_size(&ixs, &me);
        println!("{:<58} {size:>7} bytes", format!("transaction with one {what}"));
        assert!(size <= MAX_TX_SIZE);
    }
}
