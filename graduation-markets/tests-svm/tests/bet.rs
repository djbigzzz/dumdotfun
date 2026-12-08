//! bet (DESIGN.md 3.2): first bet creates market and position and moves exactly the stake,
//! the rents and the reserve; a second bet adds; bets on both sides from one wallet; a bet
//! in the same transaction as `create_token`. Refusals: side 0 and 3; 0.01 SOL minus one
//! lamport; 6 hours to the second (one second before: accepted); one base unit fewer than
//! half of the curve left (exactly half left: accepted); curve sold out; a side at 1 SOL
//! plus one lamport, for YES and for NO (exactly 1 SOL from four wallets: accepted); a
//! wallet at 0.25 SOL plus one lamport on a side (exactly 0.25: accepted); settled market;
//! bettor without enough SOL; during a pause; during the hour before an unpause takes
//! effect; after a pause has ended; during a hold; after `halt_seen`; after
//! `half_sold_seen` although holders have sold back above half.
//!
//! Tests whose names start with `extra_` are cases the row does not list.
//!
//! Every refusal goes through `refused_bet`, which also checks that nothing changed: the
//! market and position accounts are byte for byte the same (or still absent) and the
//! bettor lost exactly the network fee of the failed transaction.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// Tokens in base units (6 decimals).
const TOKEN: u64 = 1_000_000;

/// A token created now by a fresh creator, without a first purchase; the clock then moves
/// 10 seconds on. Returns the mint and the curve's `created_at`.
fn new_token(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let launched = create_token(env, &creator, None);
    warp_by(env, 10);
    (launched.mint, launched.created_at)
}

/// A fresh wallet that places one bet (which must succeed). Returns the wallet.
fn bettor_with_bet(env: &mut Env, mint: &Address, side: u8, amount: u64) -> Keypair {
    let w = wallet(env, 2 * SOL);
    bet_ok(env, &w, mint, side, amount);
    w
}

/// What a refused bet must leave unchanged.
struct Snapshot {
    market: Option<solana_account::Account>,
    position: Option<solana_account::Account>,
    bettor_lamports: u64,
}

fn snapshot(env: &Env, mint: &Address, bettor: &Address) -> Snapshot {
    Snapshot {
        market: env.svm.get_account(&market_address(mint)),
        position: env.svm.get_account(&position_of(mint, bettor)),
        bettor_lamports: balance(env, bettor),
    }
}

/// Asserts that market and position are as in `before` and that the bettor lost exactly
/// `fee` lamports.
fn assert_unchanged(env: &Env, mint: &Address, bettor: &Address, before: &Snapshot, fee: u64) {
    assert_eq!(
        env.svm.get_account(&market_address(mint)),
        before.market,
        "a refused bet must not change or create the market"
    );
    assert_eq!(
        env.svm.get_account(&position_of(mint, bettor)),
        before.position,
        "a refused bet must not change or create the position"
    );
    assert_eq!(
        balance(env, bettor),
        before.bettor_lamports - fee,
        "a refused bet costs the bettor only the network fee"
    );
}

/// Sends `bet` with the standard accounts and asserts: refused with `code` by a
/// graduation_markets instruction, and nothing changed.
fn refused_bet(env: &mut Env, bettor: &Keypair, mint: &Address, side: u8, amount: u64, code: u32) -> TxErr {
    let me = bettor.pubkey();
    let before = snapshot(env, mint, &me);
    let e = gm_fails_with(bet(env, bettor, mint, side, amount), code);
    assert_unchanged(env, mint, &me, &before, e.fee);
    e
}

/// The network fee of a transaction with one signature (measured, not assumed).
fn one_signature_fee(env: &mut Env) -> u64 {
    let a = wallet(env, SOL);
    let b = wallet(env, SOL);
    send(env, &[ix_transfer_sol(&a.pubkey(), &b.pubkey(), 1)], &a, &[])
        .expect("a plain transfer")
        .fee
}

/// Leaves exactly `target` lamports in `who`'s wallet by sending the rest to a fresh
/// wallet (the transfer's own fee included).
fn set_balance_exactly(env: &mut Env, who: &Keypair, target: u64) {
    let sink = wallet(env, SOL);
    let fee = one_signature_fee(env);
    let held = balance(env, &who.pubkey());
    let excess = held - fee - target;
    let tx = send(env, &[ix_transfer_sol(&who.pubkey(), &sink.pubkey(), excess)], who, &[])
        .expect("moving the excess away");
    assert_eq!(tx.fee, fee);
    assert_eq!(balance(env, &who.pubkey()), target);
}

/// `BetPlaced` of DESIGN 2.12, decoded from the "Program data:" log lines.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BetPlacedEvent {
    market: Address,
    mint: Address,
    bettor: Address,
    side: u8,
    amount: u64,
    yes_pool: u64,
    no_pool: u64,
    timestamp: i64,
}

fn bet_placed_events(tx: &TxOk) -> Vec<BetPlacedEvent> {
    let disc = anchor_event_discriminator("BetPlaced");
    dumfun::log_events(tx)
        .into_iter()
        .filter(|d| d.len() >= 8 && d[..8] == disc)
        .map(|d| {
            assert_eq!(d.len(), 8 + 32 * 3 + 1 + 8 * 4, "BetPlaced has the fields of 2.12");
            BetPlacedEvent {
                market: read_address(&d, 8),
                mint: read_address(&d, 40),
                bettor: read_address(&d, 72),
                side: d[104],
                amount: read_u64(&d, 105),
                yes_pool: read_u64(&d, 113),
                no_pool: read_u64(&d, 121),
                timestamp: read_u64(&d, 129) as i64,
            }
        })
        .collect()
}

/// A market fresh from its first bet, as DESIGN 2.6 effect 1 fills it in.
fn fresh_market(mint: &Address, created_at: i64, yes_pool: u64, no_pool: u64) -> MarketAccount {
    MarketAccount {
        discriminator: MARKET_DISCRIMINATOR,
        mint: *mint,
        created_at,
        yes_pool,
        no_pool,
        paid_out: 0,
        settled_at: 0,
        state: STATE_OPEN,
        bump: market_bump(mint),
        half_sold_seen: 0,
        halt_seen: 0,
        reserved: [0; 28],
    }
}

fn fresh_position(mint: &Address, owner: &Address, yes_amount: u64, no_amount: u64) -> PositionAccount {
    let market = market_address(mint);
    PositionAccount {
        discriminator: POSITION_DISCRIMINATOR,
        market,
        owner: *owner,
        yes_amount,
        no_amount,
        bump: position_bump(&market, owner),
    }
}

/// Fresh wallets, one bet each on `side` (each must succeed).
fn fill_side(env: &mut Env, mint: &Address, side: u8, amounts: &[u64]) -> Vec<Keypair> {
    amounts.iter().map(|amount| bettor_with_bet(env, mint, side, *amount)).collect()
}

fn pool_of(m: &MarketAccount, side: u8) -> u64 {
    if side == YES {
        m.yes_pool
    } else {
        m.no_pool
    }
}

// ---------------------------------------------------------------------------------------
// Bets that are taken
// ---------------------------------------------------------------------------------------

/// The first bet creates the market (owner this program, 112 bytes, every field as in
/// 2.6 effect 1) and the position (89 bytes); the bettor pays exactly the stake, the
/// market's cost (the larger of the rent of 112 bytes and MARKET_RESERVE), the position's
/// rent and the network fee; the market holds exactly its cost plus the stake.
#[test]
fn first_bet_creates_market_and_position_and_moves_exactly_stake_rents_and_reserve() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, 2 * SOL);
    let me = bettor.pubkey();
    let market_addr = market_address(&mint);
    let position_addr = position_of(&mint, &me);
    warp_by(&mut env, 100);

    assert!(try_market(&env, &mint).is_none() && try_position(&env, &mint, &me).is_none());
    assert_eq!((balance(&env, &market_addr), balance(&env, &position_addr)), (0, 0));

    let market_cost = rent_for(&env, MARKET_SIZE).max(MARKET_RESERVE);
    let pos_rent = rent_for(&env, POSITION_SIZE);
    let stake = 123_456_789;
    let tx = bet(&mut env, &bettor, &mint, YES, stake).expect("first bet");

    assert_eq!(balance(&env, &me), 2 * SOL - stake - market_cost - pos_rent - tx.fee, "bettor");
    assert_eq!(balance(&env, &market_addr), market_cost + stake, "market: its cost plus the stake");
    assert!(balance(&env, &market_addr) >= MARKET_RESERVE + stake, "check afterwards of 2.6");
    assert_eq!(balance(&env, &position_addr), pos_rent, "position: its rent");

    let account = env.svm.get_account(&market_addr).unwrap();
    assert_eq!((account.owner, account.data.len()), (env.program_id, MARKET_SIZE));
    let account = env.svm.get_account(&position_addr).unwrap();
    assert_eq!((account.owner, account.data.len()), (env.program_id, POSITION_SIZE));

    // created_at is the curve's, not the clock of the bet.
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, stake, 0));
    assert_ne!(now(&env), t0);
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, stake, 0));

    assert_eq!(
        bet_placed_events(&tx),
        vec![BetPlacedEvent {
            market: market_addr,
            mint,
            bettor: me,
            side: YES,
            amount: stake,
            yes_pool: stake,
            no_pool: 0,
            timestamp: now(&env),
        }]
    );
    println!(
        "first bet: market cost {} (rent of 112 bytes {}), position rent {}, fee {}",
        market_cost,
        rent_for(&env, MARKET_SIZE),
        pos_rent,
        tx.fee
    );
}

/// A second bet by the same wallet on the same side adds to the pool and to the
/// position, and costs only the stake and the network fee. Another wallet's bet on that
/// side adds to the same pool.
#[test]
fn second_bet_adds_to_pool_and_position() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, 2 * SOL);
    let me = bettor.pubkey();
    bet_ok(&mut env, &bettor, &mint, NO, 100_000_000);
    let market_lamports = balance(&env, &market_address(&mint));
    let position_lamports = balance(&env, &position_of(&mint, &me));
    warp_by(&mut env, 30);

    let before = balance(&env, &me);
    let tx = bet_ok(&mut env, &bettor, &mint, NO, 50_000_001);
    assert_eq!(before - balance(&env, &me), 50_000_001 + tx.fee, "the second bet costs stake + fee");
    assert_eq!(balance(&env, &market_address(&mint)), market_lamports + 50_000_001);
    assert_eq!(balance(&env, &position_of(&mint, &me)), position_lamports, "no second rent");
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, 150_000_001));
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, 0, 150_000_001));
    let events = bet_placed_events(&tx);
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].amount, events[0].no_pool, events[0].yes_pool), (50_000_001, 150_000_001, 0));

    let other = bettor_with_bet(&mut env, &mint, NO, 20_000_000);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, 170_000_001));
    assert_eq!(position(&env, &mint, &other.pubkey()), fresh_position(&mint, &other.pubkey(), 0, 20_000_000));
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, 0, 150_000_001));
}

/// One wallet bets on both sides: one position holds both amounts; both pools grow.
#[test]
fn bets_on_both_sides_from_one_wallet() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, 2 * SOL);
    let me = bettor.pubkey();
    bet_ok(&mut env, &bettor, &mint, YES, 200_000_000);
    let position_lamports = balance(&env, &position_of(&mint, &me));
    warp_by(&mut env, 5);
    let tx = bet_ok(&mut env, &bettor, &mint, NO, 150_000_000);
    let events = bet_placed_events(&tx);
    assert_eq!((events[0].side, events[0].yes_pool, events[0].no_pool), (NO, 200_000_000, 150_000_000));
    warp_by(&mut env, 5);
    bet_ok(&mut env, &bettor, &mint, YES, 50_000_000);

    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 250_000_000, 150_000_000));
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, 250_000_000, 150_000_000));
    assert_eq!(balance(&env, &position_of(&mint, &me)), position_lamports, "one position, one rent");
    assert_eq!(
        balance(&env, &market_address(&mint)),
        market_creation_cost(&env) + 400_000_000
    );
}

/// One transaction holds the launchpad's `create_token` and this program's `bet`: the
/// market is created in the second the token is, with the curve's `created_at`.
#[test]
fn bet_in_the_same_transaction_as_create_token() {
    let mut env = setup();
    warp_by(&mut env, 7);
    let creator = wallet(&mut env, 10 * SOL);
    let me = creator.pubkey();
    let mint_keypair = Keypair::new();
    let mint = mint_keypair.pubkey();
    let stake = 100_000_000;
    let market_cost = market_creation_cost(&env);
    let pos_rent = position_rent(&env);

    let mut ixs = ixs_create_token(&me, &mint, None);
    ixs.push(ix_bet(&me, &mint, YES, stake));
    let tx = send(&mut env, &ixs, &creator, &[&mint_keypair]).expect("create_token + bet");

    let t0 = now(&env);
    let curve = curve_fields(&env, &mint);
    assert_eq!(curve.created_at, t0);
    assert_eq!(curve.completed_at, 0);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, stake, 0));
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, stake, 0));
    assert_eq!(balance(&env, &market_address(&mint)), market_cost + stake);
    assert_eq!(balance(&env, &position_of(&mint, &me)), pos_rent);
    let events = bet_placed_events(&tx);
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].timestamp, events[0].amount, events[0].bettor), (t0, stake, me));

    // Everything the creator paid is in the accounts this transaction created and the
    // network fee.
    let created = [
        mint,
        curve_address(&mint),
        dumfun::curve_vault_pda(&mint),
        dumfun::token_vault(&mint),
        metaplex::metadata_pda(&mint),
        market_address(&mint),
        position_of(&mint, &me),
    ];
    let held: u64 = created.iter().map(|a| balance(&env, a)).sum();
    assert_eq!(10 * SOL - balance(&env, &me), held + tx.fee);
    println!("create_token + bet: {} CU", tx.compute_units);
}

/// The same with the creator's first purchase: create_token, buy and bet in one
/// transaction.
#[test]
fn extra_bet_in_the_same_transaction_as_create_token_and_first_buy() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let me = creator.pubkey();
    let mint_keypair = Keypair::new();
    let mint = mint_keypair.pubkey();
    let stake = 250_000_000;
    let quote = dumfun::curve::quote_buy(dumfun::curve::Reserves::initial(), SOL, SETUP_FEE_BPS).unwrap();

    let mut ixs = ixs_create_token(&me, &mint, Some(SOL));
    ixs.push(ix_bet(&me, &mint, NO, stake));
    let tx = send(&mut env, &ixs, &creator, &[&mint_keypair]).expect("create_token + buy + bet");

    let t0 = now(&env);
    assert_eq!(curve_fields(&env, &mint).created_at, t0);
    assert_eq!(curve_fields(&env, &mint).real_token_reserves, quote.reserves_after.real_token);
    assert_eq!(tokens_of(&env, &me, &mint), quote.tokens_out);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, stake));
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, 0, stake));
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env) + stake);
    let created = [
        mint,
        curve_address(&mint),
        dumfun::curve_vault_pda(&mint),
        dumfun::token_vault(&mint),
        metaplex::metadata_pda(&mint),
        ata(&me, &mint),
        market_address(&mint),
        position_of(&mint, &me),
    ];
    let held: u64 = created.iter().map(|a| balance(&env, a)).sum();
    assert_eq!(10 * SOL - balance(&env, &me), held + quote.fee + tx.fee);
}

/// A bet placed before `create_token` in the same transaction finds no curve: refused
/// with InvalidCurve, and the whole transaction (the token too) is undone.
#[test]
fn extra_bet_before_create_token_in_one_transaction_is_refused() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let me = creator.pubkey();
    let mint_keypair = Keypair::new();
    let mint = mint_keypair.pubkey();
    let mut ixs = vec![ix_compute_unit_limit(1_000_000), ix_bet(&me, &mint, YES, MIN_BET)];
    ixs.extend(ixs_create_token(&me, &mint, None).into_iter().skip(1));
    let e = gm_fails_with(send(&mut env, &ixs, &creator, &[&mint_keypair]), gm_err::INVALID_CURVE);
    assert_eq!(e.instruction_error().map(|(i, _)| i), Some(1), "the bet failed");
    assert!(env.svm.get_account(&curve_address(&mint)).map_or(true, |a| a.lamports == 0));
    assert!(env.svm.get_account(&mint).map_or(true, |a| a.lamports == 0));
    assert!(try_market(&env, &mint).is_none());
    assert_eq!(balance(&env, &me), 10 * SOL - e.fee);
}

// ---------------------------------------------------------------------------------------
// side and amount
// ---------------------------------------------------------------------------------------

/// Side 0 is refused (InvalidSide). It is the first bet on the token: nothing is created.
#[test]
fn side_0_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &mint, 0, 100_000_000, gm_err::INVALID_SIDE);
    assert!(try_market(&env, &mint).is_none() && balance(&env, &market_address(&mint)) == 0);
}

/// Side 3 is refused (InvalidSide) on an existing market.
#[test]
fn side_3_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 100_000_000);
    refused_bet(&mut env, &bettor, &mint, 3, 100_000_000, gm_err::INVALID_SIDE);
}

#[test]
fn extra_side_255_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, NO, 100_000_000);
    refused_bet(&mut env, &bettor, &mint, 255, 100_000_000, gm_err::INVALID_SIDE);
}

/// 0.01 SOL minus one lamport is refused (BetTooSmall).
#[test]
fn bet_of_min_bet_minus_one_lamport_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, MIN_BET);
    refused_bet(&mut env, &bettor, &mint, YES, MIN_BET - 1, gm_err::BET_TOO_SMALL);
    // And as the first bet of another wallet on the NO side: nothing created.
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, MIN_BET - 1, gm_err::BET_TOO_SMALL);
}

/// Exactly 0.01 SOL is accepted (the other side of the limit).
#[test]
fn extra_bet_of_exactly_min_bet_is_accepted() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    bet_ok(&mut env, &bettor, &mint, NO, MIN_BET);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, MIN_BET));
}

#[test]
fn extra_bet_of_zero_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &mint, YES, 0, gm_err::BET_TOO_SMALL);
}

// ---------------------------------------------------------------------------------------
// Time: 6 hours to the second
// ---------------------------------------------------------------------------------------

/// One second before the 6 hours end, a bet is accepted (here it also creates the market).
#[test]
fn bet_one_second_before_6_hours_is_accepted() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_to(&mut env, t0 + BETTING_SECONDS - 1);
    let tx = bet_ok(&mut env, &bettor, &mint, YES, 50_000_000);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 50_000_000, 0));
    assert_eq!(bet_placed_events(&tx)[0].timestamp, t0 + 21_599);
}

/// At exactly `created_at` + 21,600 a bet is refused (BettingClosedTime).
#[test]
fn bet_at_exactly_6_hours_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_TIME);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_TIME);
}

/// The first bet on a token at exactly 6 hours: refused, no market is created.
#[test]
fn extra_first_bet_at_exactly_6_hours_creates_nothing() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    refused_bet(&mut env, &bettor, &mint, YES, MIN_BET, gm_err::BETTING_CLOSED_TIME);
    assert!(try_market(&env, &mint).is_none());
}

// ---------------------------------------------------------------------------------------
// Half of the curve. The two limit tests use the one shortcut of 3.2: the curve is first
// brought as close to half as real purchases get, then real_token_reserves is written.
// ---------------------------------------------------------------------------------------

fn curve_near_half(env: &mut Env, mint: &Address) {
    let buyer = wallet(env, 40 * SOL);
    buy_until_left(env, &buyer, mint, MIN_TOKENS_LEFT).expect("a purchase that leaves half");
    let left = curve_fields(env, mint).real_token_reserves;
    assert!(left >= MIN_TOKENS_LEFT);
    println!("real purchases left {} base units above half", left - MIN_TOKENS_LEFT);
}

/// One base unit fewer than half of the curve left: refused (BettingClosedProgress).
#[test]
fn bet_with_one_base_unit_fewer_than_half_left_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    curve_near_half(&mut env, &mint);
    write_real_token_reserves(&mut env, &mint, MIN_TOKENS_LEFT - 1);
    assert_eq!(curve_fields(&env, &mint).real_token_reserves, 396_549_999_999_999);
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_PROGRESS);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_PROGRESS);
}

/// Exactly half of the curve left: accepted.
#[test]
fn bet_with_exactly_half_left_is_accepted() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    curve_near_half(&mut env, &mint);
    write_real_token_reserves(&mut env, &mint, MIN_TOKENS_LEFT);
    assert_eq!(curve_fields(&env, &mint).real_token_reserves, 396_550_000_000_000);
    bet_ok(&mut env, &bettor, &mint, YES, 50_000_000);
    let other = wallet(&mut env, SOL);
    bet_ok(&mut env, &other, &mint, NO, 70_000_000);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 100_000_000, 70_000_000));
}

/// Without the shortcut: a real purchase that leaves the curve below half closes betting
/// at once, before anybody sends `observe`.
#[test]
fn extra_real_purchase_below_half_closes_betting_without_observe() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    let buyer = wallet(&mut env, 40 * SOL);
    buy_until_below(&mut env, &buyer, &mint, MIN_TOKENS_LEFT);
    assert!(curve_fields(&env, &mint).real_token_reserves < MIN_TOKENS_LEFT);
    assert_eq!(market(&env, &mint).half_sold_seen, 0);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_PROGRESS);
}

/// Without the shortcut: the curve as close to half as real purchases get, from above:
/// accepted.
#[test]
fn extra_real_purchase_leaving_half_still_takes_bets() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    curve_near_half(&mut env, &mint);
    let bettor = wallet(&mut env, SOL);
    bet_ok(&mut env, &bettor, &mint, NO, 50_000_000);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, 50_000_000));
}

// ---------------------------------------------------------------------------------------
// Sold out
// ---------------------------------------------------------------------------------------

/// After the sell-out, a bet is refused (BettingClosedSoldOut, the earliest row: the curve
/// is also below half).
#[test]
fn bet_after_sell_out_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    warp_by(&mut env, 60);
    let whale = wallet(&mut env, 100 * SOL);
    sell_out(&mut env, &whale, &mint);
    assert_eq!(curve_fields(&env, &mint).completed_at, now(&env));
    warp_by(&mut env, 1);
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_SOLD_OUT);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_SOLD_OUT);
}

/// A sold-out token without a market: the first bet is refused and creates nothing.
#[test]
fn extra_first_bet_on_a_sold_out_curve_creates_nothing() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let whale = wallet(&mut env, 100 * SOL);
    sell_out(&mut env, &whale, &mint);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &mint, NO, MIN_BET, gm_err::BETTING_CLOSED_SOLD_OUT);
    assert!(try_market(&env, &mint).is_none());
}

/// A curve re-opened by a sale seven days after its sell-out (`complete` false again,
/// more than half unsold) still has `completed_at`: refused (BettingClosedSoldOut).
#[test]
fn extra_bet_on_a_reopened_curve_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    let whale = wallet(&mut env, 100 * SOL);
    sell_out(&mut env, &whale, &mint);
    let completed_at = curve_fields(&env, &mint).completed_at;
    warp_to(&mut env, completed_at + dumfun::REOPEN_DELAY_SECONDS);
    sell_tokens(&mut env, &whale, &mint, 500_000_000 * TOKEN);
    let state = dumfun::curve_state(&env.svm, &mint);
    assert!(!state.complete, "the curve is re-opened");
    assert!(state.real_token_reserves >= MIN_TOKENS_LEFT);
    assert_eq!(curve_fields(&env, &mint).completed_at, completed_at, "never reset");
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_SOLD_OUT);
}

// ---------------------------------------------------------------------------------------
// The side cap: 1 SOL per side
// ---------------------------------------------------------------------------------------

/// Four wallets fill a side to 990,000,001 lamports; a fifth wallet's 0.01 SOL would make
/// it 1 SOL plus one lamport: refused (PoolFull).
fn side_at_one_sol_plus_one_lamport_is_refused(side: u8) {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    fill_side(&mut env, &mint, side, &[250_000_000, 250_000_000, 250_000_000, 240_000_001]);
    assert_eq!(pool_of(&market(&env, &mint), side), SIDE_CAP - MIN_BET + 1);
    let fifth = wallet(&mut env, SOL);
    refused_bet(&mut env, &fifth, &mint, side, MIN_BET, gm_err::POOL_FULL);
}

#[test]
fn yes_side_at_one_sol_plus_one_lamport_is_refused() {
    side_at_one_sol_plus_one_lamport_is_refused(YES);
}

#[test]
fn no_side_at_one_sol_plus_one_lamport_is_refused() {
    side_at_one_sol_plus_one_lamport_is_refused(NO);
}

/// Four wallets of 0.25 SOL fill a side to exactly 1 SOL: accepted.
fn side_at_exactly_one_sol_from_four_wallets_is_accepted(side: u8) {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let wallets = fill_side(&mut env, &mint, side, &[WALLET_SIDE_CAP; 4]);
    let m = market(&env, &mint);
    assert_eq!(pool_of(&m, side), SIDE_CAP);
    let (yes, no) = if side == YES { (SIDE_CAP, 0) } else { (0, SIDE_CAP) };
    assert_eq!(m, fresh_market(&mint, t0, yes, no));
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env) + SIDE_CAP);
    for w in &wallets {
        let (y, n) = if side == YES { (WALLET_SIDE_CAP, 0) } else { (0, WALLET_SIDE_CAP) };
        assert_eq!(position(&env, &mint, &w.pubkey()), fresh_position(&mint, &w.pubkey(), y, n));
    }
}

#[test]
fn yes_side_at_exactly_one_sol_from_four_wallets_is_accepted() {
    side_at_exactly_one_sol_from_four_wallets_is_accepted(YES);
}

#[test]
fn no_side_at_exactly_one_sol_from_four_wallets_is_accepted() {
    side_at_exactly_one_sol_from_four_wallets_is_accepted(NO);
}

/// The other side of the lamport: a side at 990,000,000 takes a fifth wallet's 0.01 SOL
/// and ends at exactly 1 SOL.
#[test]
fn extra_side_reaching_exactly_one_sol_with_a_fifth_wallet_is_accepted() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    fill_side(&mut env, &mint, YES, &[250_000_000, 250_000_000, 250_000_000, 240_000_000]);
    let fifth = wallet(&mut env, SOL);
    bet_ok(&mut env, &fifth, &mint, YES, MIN_BET);
    assert_eq!(market(&env, &mint).yes_pool, SIDE_CAP);
}

/// A full YES side refuses even the smallest bet, and the NO side still takes bets.
#[test]
fn extra_full_side_refuses_the_smallest_bet_and_the_other_side_stays_open() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    fill_side(&mut env, &mint, YES, &[WALLET_SIDE_CAP; 4]);
    let fifth = wallet(&mut env, SOL);
    refused_bet(&mut env, &fifth, &mint, YES, MIN_BET, gm_err::POOL_FULL);
    bet_ok(&mut env, &fifth, &mint, NO, WALLET_SIDE_CAP);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, SIDE_CAP, WALLET_SIDE_CAP));
}

/// An amount that does not fit in 64 bits next to the pool is above the cap like any
/// other: PoolFull (the earliest row; the wallet cap is exceeded too), not Overflow.
#[test]
fn extra_amount_u64_max_is_refused_as_pool_full() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, MIN_BET);
    refused_bet(&mut env, &bettor, &mint, YES, u64::MAX, gm_err::POOL_FULL);
}

// ---------------------------------------------------------------------------------------
// The wallet cap: 0.25 SOL per side
// ---------------------------------------------------------------------------------------

/// A wallet holding 240,000,001 lamports on a side bets 0.01 SOL more: 0.25 SOL plus one
/// lamport, refused (WalletCapReached). The pool (0.24 SOL) has room.
fn wallet_at_cap_plus_one_lamport_is_refused(side: u8) {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, side, 240_000_001);
    refused_bet(&mut env, &bettor, &mint, side, MIN_BET, gm_err::WALLET_CAP_REACHED);
}

#[test]
fn wallet_at_quarter_sol_plus_one_lamport_on_yes_is_refused() {
    wallet_at_cap_plus_one_lamport_is_refused(YES);
}

#[test]
fn wallet_at_quarter_sol_plus_one_lamport_on_no_is_refused() {
    wallet_at_cap_plus_one_lamport_is_refused(NO);
}

/// 240,000,000 plus 0.01 SOL: exactly 0.25 SOL, accepted.
fn wallet_at_exactly_cap_is_accepted(side: u8) {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, side, 240_000_000);
    bet_ok(&mut env, &bettor, &mint, side, MIN_BET);
    let p = position(&env, &mint, &bettor.pubkey());
    let stake = if side == YES { p.yes_amount } else { p.no_amount };
    assert_eq!(stake, WALLET_SIDE_CAP);
    assert_eq!(pool_of(&market(&env, &mint), side), WALLET_SIDE_CAP);
}

#[test]
fn wallet_at_exactly_quarter_sol_on_yes_is_accepted() {
    wallet_at_exactly_cap_is_accepted(YES);
}

#[test]
fn wallet_at_exactly_quarter_sol_on_no_is_accepted() {
    wallet_at_exactly_cap_is_accepted(NO);
}

/// A single first bet of 0.25 SOL plus one lamport: refused (WalletCapReached), nothing
/// created.
#[test]
fn extra_single_bet_of_quarter_sol_plus_one_lamport_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &mint, NO, WALLET_SIDE_CAP + 1, gm_err::WALLET_CAP_REACHED);
    assert!(try_market(&env, &mint).is_none());
}

/// The cap is per side: a wallet at 0.25 SOL on YES still stakes 0.25 SOL on NO.
#[test]
fn extra_wallet_at_cap_on_one_side_can_bet_the_other() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, WALLET_SIDE_CAP);
    refused_bet(&mut env, &bettor, &mint, YES, MIN_BET, gm_err::WALLET_CAP_REACHED);
    bet_ok(&mut env, &bettor, &mint, NO, WALLET_SIDE_CAP);
    let me = bettor.pubkey();
    assert_eq!(position(&env, &mint, &me), fresh_position(&mint, &me, WALLET_SIDE_CAP, WALLET_SIDE_CAP));
}

// ---------------------------------------------------------------------------------------
// Settled market (MarketNotOpen). A settled market always fails a later row too (sold
// out, the deadline past, or a mark); MarketNotOpen is the earliest.
// ---------------------------------------------------------------------------------------

/// YES won (sold out, settled): refused with MarketNotOpen, not BettingClosedSoldOut.
#[test]
fn bet_on_a_market_settled_yes_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    let whale = wallet(&mut env, 100 * SOL);
    sell_out(&mut env, &whale, &mint);
    settle(&mut env, &whale, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::MARKET_NOT_OPEN);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::MARKET_NOT_OPEN);
}

/// NO won (7 days and 60 seconds past): refused with MarketNotOpen.
#[test]
fn bet_on_a_market_settled_no_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &bettor, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_NO_WON);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::MARKET_NOT_OPEN);
}

/// The settled market that fails the fewest other rows: one-sided, cancelled at once
/// after `observe` saw the curve past half, then holders sold back above half. Only the
/// `half_sold_seen` mark and the settled state stand against the bet; within the 6 hours,
/// no sell-out, no halt. Refused with MarketNotOpen.
#[test]
fn bet_on_a_cancelled_market_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    let buyer = wallet(&mut env, 40 * SOL);
    buy_until_below(&mut env, &buyer, &mint, MIN_TOKENS_LEFT);
    observe(&mut env, &buyer, &mint).expect("observe");
    settle(&mut env, &buyer, &mint).expect("settle");
    let m = market(&env, &mint);
    assert_eq!((m.state, m.half_sold_seen, m.settled_at), (STATE_CANCELLED_ONE_SIDED, 1, now(&env)));
    sell_tokens(&mut env, &buyer, &mint, 10_000_000 * TOKEN);
    assert!(curve_fields(&env, &mint).real_token_reserves >= MIN_TOKENS_LEFT);
    assert!(now(&env) < t0 + BETTING_SECONDS);
    assert!(!config_fields(&env).shows_halt(t0));
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::MARKET_NOT_OPEN);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::MARKET_NOT_OPEN);
}

// ---------------------------------------------------------------------------------------
// A bettor without enough SOL: the System transfer inside `bet` fails (the System
// program's error 1, ResultWithNegativeLamports); DESIGN names no code for this case.
// ---------------------------------------------------------------------------------------

/// An existing position; the wallet holds the stake plus the network fee minus one
/// lamport: refused, nothing changed.
#[test]
fn bettor_without_enough_sol_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, MIN_BET);
    let fee = one_signature_fee(&mut env);
    let stake = 100_000_000;
    set_balance_exactly(&mut env, &bettor, stake + fee - 1);
    let e = refused_bet(&mut env, &bettor, &mint, YES, stake, gm_err::SYSTEM_INSUFFICIENT_LAMPORTS);
    assert_eq!(e.fee, fee);
    assert_eq!(balance(&env, &bettor.pubkey()), stake - 1);
}

/// The other side of the lamport: the stake plus the network fee exactly. Accepted, and
/// the wallet ends with 0.
#[test]
fn extra_bettor_with_exactly_stake_and_fee_is_accepted() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, MIN_BET);
    let fee = one_signature_fee(&mut env);
    let stake = 100_000_000;
    set_balance_exactly(&mut env, &bettor, stake + fee);
    bet_ok(&mut env, &bettor, &mint, YES, stake);
    assert_eq!(balance(&env, &bettor.pubkey()), 0);
    assert_eq!(position(&env, &mint, &bettor.pubkey()).yes_amount, MIN_BET + stake);
}

/// The first bettor of a market must pay stake, market cost, position rent and fee. One
/// lamport short: refused, nothing created. Exactly that much: accepted, wallet at 0.
#[test]
fn extra_first_bettor_one_lamport_short_creates_nothing_and_exact_amount_is_accepted() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let fee = one_signature_fee(&mut env);
    let stake = 100_000_000;
    let needed = stake + market_creation_cost(&env) + position_rent(&env) + fee;

    let short = wallet(&mut env, needed - 1);
    refused_bet(&mut env, &short, &mint, NO, stake, gm_err::SYSTEM_INSUFFICIENT_LAMPORTS);
    assert!(try_market(&env, &mint).is_none());
    assert_eq!(balance(&env, &market_address(&mint)), 0);

    let exact = wallet(&mut env, needed);
    bet_ok(&mut env, &exact, &mint, NO, stake);
    assert_eq!(balance(&env, &exact.pubkey()), 0);
    assert_eq!(market(&env, &mint), fresh_market(&mint, t0, 0, stake));
}

// ---------------------------------------------------------------------------------------
// Halts: pause, the hour before an unpause takes effect, after a pause, hold, marks
// ---------------------------------------------------------------------------------------

/// During a pause: refused (BettingClosedHalted).
#[test]
fn bet_during_a_pause_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    pause(&mut env);
    let cfg = dumfun::config(&env.svm);
    assert!(cfg.paused && cfg.is_paused(now(&env)));
    assert!(config_fields(&env).shows_halt(t0));
    warp_by(&mut env, 60);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// The admin has lifted the pause; trading resumes an hour later. In that hour: refused,
/// right after the unpause and one second before trading resumes.
#[test]
fn bet_during_the_hour_before_an_unpause_takes_effect_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    pause(&mut env);
    warp_by(&mut env, 600);
    let resume_at = schedule_unpause(&mut env);
    let cfg = dumfun::config(&env.svm);
    assert!(!cfg.paused && cfg.is_paused(now(&env)) && now(&env) < resume_at);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
    warp_to(&mut env, resume_at - 1);
    assert!(dumfun::config(&env.svm).is_paused(now(&env)));
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// After a pause has ended (trading works again): still refused, `paused_at` is after
/// the token's creation.
#[test]
fn bet_after_a_pause_has_ended_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    pause(&mut env);
    unpause_and_wait(&mut env);
    assert!(!dumfun::config(&env.svm).is_paused(now(&env)));
    let buyer = wallet(&mut env, 2 * SOL);
    buy_sol(&mut env, &buyer, &mint, SOL / 10); // the launchpad trades again
    assert!(config_fields(&env).paused_at >= t0);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// A pause that began in the very second the token was created counts (paused_at >=
/// created_at).
#[test]
fn extra_pause_in_the_second_of_creation_counts_as_halt() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launched = create_token(&mut env, &creator, None);
    pause(&mut env);
    assert_eq!(config_fields(&env).paused_at, launched.created_at);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &launched.mint, YES, MIN_BET, gm_err::BETTING_CLOSED_HALTED);
}

/// A pause that ended before the token was created is no halt for it: accepted.
#[test]
fn extra_pause_that_ended_before_creation_does_not_close_betting() {
    let mut env = setup();
    pause(&mut env);
    let paused_at = config_fields(&env).paused_at;
    unpause_and_wait(&mut env);
    let (mint, t0) = new_token(&mut env);
    assert!(paused_at < t0);
    assert!(!config_fields(&env).shows_halt(t0));
    let bettor = wallet(&mut env, SOL);
    bet_ok(&mut env, &bettor, &mint, YES, MIN_BET);
}

/// During a graduation hold raised by the admin: refused (BettingClosedHalted).
#[test]
fn bet_during_a_hold_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    let hold_until = hold_by_admin(&mut env);
    assert_eq!(hold_until, now(&env) + dumfun::GRADUATION_HOLD_SECONDS);
    assert!(config_fields(&env).shows_halt(t0));
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// The same with a hold raised by the guardian.
#[test]
fn extra_bet_during_a_guardian_hold_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    hold_by_guardian(&mut env);
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// A hold whose end is exactly the token's creation second is no halt for it
/// (graduation_hold_until > created_at is false): accepted.
#[test]
fn extra_hold_ending_at_the_second_of_creation_does_not_close_betting() {
    let mut env = setup();
    let hold_until = hold_by_admin(&mut env);
    warp_to(&mut env, hold_until);
    let creator = wallet(&mut env, 10 * SOL);
    let launched = create_token(&mut env, &creator, None);
    assert_eq!(launched.created_at, hold_until);
    assert_eq!(config_fields(&env).graduation_hold_until, launched.created_at);
    let bettor = wallet(&mut env, SOL);
    bet_ok(&mut env, &bettor, &launched.mint, NO, MIN_BET);
}

/// A hold that ends one second after the token's creation is a halt for it: refused.
#[test]
fn extra_hold_ending_one_second_after_creation_closes_betting() {
    let mut env = setup();
    let hold_until = hold_by_admin(&mut env);
    warp_to(&mut env, hold_until - 1);
    let creator = wallet(&mut env, 10 * SOL);
    let launched = create_token(&mut env, &creator, None);
    assert_eq!(config_fields(&env).graduation_hold_until, launched.created_at + 1);
    let bettor = wallet(&mut env, SOL);
    refused_bet(&mut env, &bettor, &launched.mint, NO, MIN_BET, gm_err::BETTING_CLOSED_HALTED);
}

/// `halt_seen` set during a hold, then the admin released the hold: the settings show no
/// halt any more, the mark still refuses the bet (BettingClosedHalted).
#[test]
fn bet_after_halt_seen_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    warp_by(&mut env, 60);
    hold_by_admin(&mut env);
    observe(&mut env, &bettor, &mint).expect("observe during the hold");
    assert_eq!(market(&env, &mint).halt_seen, 1);
    warp_by(&mut env, 60);
    release_hold(&mut env);
    let cfg = config_fields(&env);
    assert_eq!(cfg.graduation_hold_until, 0);
    assert!(!cfg.shows_halt(t0), "the settings show no halt any more");
    refused_bet(&mut env, &bettor, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_HALTED);
}

/// `half_sold_seen` set, then holders sold back until more than half is unsold: the mark
/// still refuses the bet (BettingClosedProgress).
#[test]
fn bet_after_half_sold_seen_although_holders_sold_back_above_half_is_refused() {
    let mut env = setup();
    let (mint, t0) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    let buyer = wallet(&mut env, 40 * SOL);
    buy_until_below(&mut env, &buyer, &mint, MIN_TOKENS_LEFT);
    observe(&mut env, &buyer, &mint).expect("observe below half");
    assert_eq!(market(&env, &mint).half_sold_seen, 1);
    warp_by(&mut env, 30);
    sell_tokens(&mut env, &buyer, &mint, 10_000_000 * TOKEN);
    let left = curve_fields(&env, &mint).real_token_reserves;
    assert!(left >= MIN_TOKENS_LEFT, "the curve is back above half: {left}");
    assert!(now(&env) < t0 + BETTING_SECONDS && !config_fields(&env).shows_halt(t0));
    assert_eq!(market(&env, &mint).state, STATE_OPEN);
    refused_bet(&mut env, &bettor, &mint, YES, 50_000_000, gm_err::BETTING_CLOSED_PROGRESS);
    let other = wallet(&mut env, SOL);
    refused_bet(&mut env, &other, &mint, NO, 50_000_000, gm_err::BETTING_CLOSED_PROGRESS);
}

// ---------------------------------------------------------------------------------------
// Accounts of `bet` (the 2006 row of 2.6 and Anchor's account types)
// ---------------------------------------------------------------------------------------

/// The market of another mint (and the position under it): Anchor's seed error 2006.
#[test]
fn extra_market_of_another_mint_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let (other_mint, _) = new_token(&mut env);
    let bettor = bettor_with_bet(&mut env, &other_mint, YES, 50_000_000);
    let me = bettor.pubkey();
    let mut accounts = BetAccounts::standard(&me, &mint);
    accounts.market = market_address(&other_mint);
    accounts.position = position_of(&other_mint, &me);
    let before_other = env.svm.get_account(&market_address(&other_mint));
    let before = snapshot(&env, &mint, &me);
    let e = gm_fails_with(
        send(&mut env, &[ix_bet_with(&accounts, YES, 50_000_000)], &bettor, &[]),
        gm_err::ANCHOR_CONSTRAINT_SEEDS,
    );
    assert_unchanged(&env, &mint, &me, &before, e.fee);
    assert_eq!(env.svm.get_account(&market_address(&other_mint)), before_other);
}

/// Another bettor's position: Anchor's seed error 2006.
#[test]
fn extra_position_of_another_bettor_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let first = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    let second = bettor_with_bet(&mut env, &mint, NO, 50_000_000);
    let mut accounts = BetAccounts::standard(&second.pubkey(), &mint);
    accounts.position = position_of(&mint, &first.pubkey());
    let before_first = env.svm.get_account(&accounts.position);
    let before = snapshot(&env, &mint, &second.pubkey());
    let e = gm_fails_with(
        send(&mut env, &[ix_bet_with(&accounts, YES, 50_000_000)], &second, &[]),
        gm_err::ANCHOR_CONSTRAINT_SEEDS,
    );
    assert_unchanged(&env, &mint, &second.pubkey(), &before, e.fee);
    assert_eq!(env.svm.get_account(&accounts.position), before_first);
}

/// The bettor must sign: a bet naming a wallet that did not sign, paid by somebody else,
/// fails with Anchor's 3010 and takes nothing from that wallet.
#[test]
fn extra_bettor_that_did_not_sign_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let victim = bettor_with_bet(&mut env, &mint, YES, 50_000_000);
    let stranger = wallet(&mut env, SOL);
    let mut ix = ix_bet(&victim.pubkey(), &mint, YES, 50_000_000);
    ix.accounts[0].is_signer = false;
    let before = snapshot(&env, &mint, &victim.pubkey());
    let stranger_before = balance(&env, &stranger.pubkey());
    let e = gm_fails_with(send(&mut env, &[ix], &stranger, &[]), gm_err::ANCHOR_ACCOUNT_NOT_SIGNER);
    assert_unchanged(&env, &mint, &victim.pubkey(), &before, 0);
    assert_eq!(balance(&env, &stranger.pubkey()), stranger_before - e.fee);
}

/// Another program in place of the System program: Anchor's 3008.
#[test]
fn extra_wrong_system_program_is_refused() {
    let mut env = setup();
    let (mint, _) = new_token(&mut env);
    let bettor = wallet(&mut env, SOL);
    let mut accounts = BetAccounts::standard(&bettor.pubkey(), &mint);
    accounts.system_program = LAUNCHPAD_ID;
    let before = snapshot(&env, &mint, &bettor.pubkey());
    let e = gm_fails_with(
        send(&mut env, &[ix_bet_with(&accounts, YES, MIN_BET)], &bettor, &[]),
        gm_err::ANCHOR_INVALID_PROGRAM_ID,
    );
    assert_unchanged(&env, &mint, &bettor.pubkey(), &before, e.fee);
}

// ---------------------------------------------------------------------------------------
// Rent price
// ---------------------------------------------------------------------------------------

/// At a rent price where 112 bytes cost more than MARKET_RESERVE (8,000 lamports per
/// byte), the first bettor pays the full rent; at 6,960 the two are equal.
#[test]
fn extra_market_cost_follows_the_larger_of_rent_and_reserve() {
    for (price, expect_rent_wins) in [(6_960u64, false), (8_000, true)] {
        let mut env = setup();
        let (mint, t0) = new_token(&mut env);
        set_rent_lamports_per_byte(&mut env.svm, price);
        let rent = rent_for(&env, MARKET_SIZE);
        if expect_rent_wins {
            assert!(rent > MARKET_RESERVE);
        } else {
            assert_eq!(rent, MARKET_RESERVE, "MARKET_RESERVE is the rent of 112 bytes at 6,960");
        }
        let bettor = wallet(&mut env, SOL);
        bet_ok(&mut env, &bettor, &mint, YES, MIN_BET);
        assert_eq!(balance(&env, &market_address(&mint)), rent.max(MARKET_RESERVE) + MIN_BET);
        assert_eq!(balance(&env, &position_of(&mint, &bettor.pubkey())), rent_for(&env, POSITION_SIZE));
        assert_eq!(market(&env, &mint), fresh_market(&mint, t0, MIN_BET, 0));
    }
}
