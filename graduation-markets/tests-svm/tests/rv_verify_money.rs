//! rv_verify_money: the second, independent check of the money review (rv_money.rs).
//!
//! Each finding of that review is tried again here with other numbers or another order of
//! steps, to see whether it survives. Tests named `rv_verify_money_m1_*`, `_l1_*`, `_l2_*`,
//! `_i1_*` belong to the reviewer's findings M-1, L-1, L-2, I-1; tests named
//! `rv_verify_money_missed_*` are things found on the way. Every test PASSES WHEN THE
//! BEHAVIOUR DESCRIBED IN ITS COMMENT IS WHAT THE CHAIN DOES.
//!
//! Nothing here writes account bytes directly. The rent price is moved with the kit's
//! `set_rent_lamports_per_byte` (a sysvar change, as a cluster's rent change would be). The
//! sandbox faucet (`airdrop`) only funds test wallets; every lamport that touches a market,
//! a position or a bettor's wallet afterwards is moved by a real transaction.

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

/// A fresh token, created by a throwaway wallet; returns (mint, created_at).
fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// A System transfer from `from` to `to`.
fn gift(env: &mut Env, from: &Keypair, to: &Address, lamports: u64) {
    send(env, &[ix_transfer_sol(&from.pubkey(), to, lamports)], from, &[])
        .unwrap_or_else(|e| panic!("transfer of {lamports} to {to} failed:\n{e:?}"));
}

/// `settle` sent by a fresh crank; returns the new state.
fn settle_now(env: &mut Env, mint: &Address) -> u8 {
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    market(env, mint).state
}

/// The network fee of a transaction with one signature and no compute-budget instruction
/// (measured, not assumed).
fn base_fee(env: &mut Env) -> u64 {
    let a = wallet(env, SOL);
    let b = wallet(env, SOL);
    send(env, &[ix_transfer_sol(&a.pubkey(), &b.pubkey(), 1)], &a, &[])
        .expect("a plain transfer")
        .fee
}

/// Leaves exactly `target` lamports in `who`'s wallet (0, or at least a wallet's
/// rent-exempt minimum).
fn set_balance_exactly(env: &mut Env, who: &Keypair, target: u64) {
    let fee = base_fee(env);
    if balance(env, &who.pubkey()) < target + fee + 1 {
        airdrop(&mut env.svm, &who.pubkey(), target + SOL).expect("top-up");
    }
    let sink = wallet(env, SOL);
    let excess = balance(env, &who.pubkey()) - fee - target;
    send(env, &[ix_transfer_sol(&who.pubkey(), &sink.pubkey(), excess)], who, &[])
        .expect("moving the excess away");
    assert_eq!(balance(env, &who.pubkey()), target);
}

/// `ComputeBudget::SetComputeUnitPrice` (micro-lamports per compute unit).
fn ix_compute_unit_price(micro_lamports: u64) -> Instruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction { program_id: COMPUTE_BUDGET_PROGRAM_ID, accounts: vec![], data }
}

/// True if the transaction failed with `InsufficientFundsForRent` for the account at
/// `index` of its message.
fn rent_refusal_at(e: &TxErr, index: usize) -> bool {
    format!("{:?}", e.error) == format!("InsufficientFundsForRent {{ account_index: {index} }}")
}

/// The index of `who` in the message of a transaction with `ixs` paid by `payer`.
fn index_of(ixs: &[Instruction], payer: &Address, who: &Address) -> usize {
    tx_account_keys(ixs, payer)
        .iter()
        .position(|k| k == who)
        .expect("the account is in the transaction")
}

// ---------------------------------------------------------------------------------------
// M-1: a bet transaction of the shape checkBetTransaction accepts can carry any fee
// ---------------------------------------------------------------------------------------

/// The reviewer's claim, with other numbers and two more cases:
/// (a) the priority fee is ceil(limit x price / 1,000,000): 1,400,000 units at 500 lamports
///     each make 0.7 SOL on a 0.01 SOL bet; the market still gets only the stake;
/// (b) the fee can be the WHOLE balance: the transaction is processed, the bet itself then
///     fails for lack of funds (System error 1), the fee is kept and the wallet ends at 0;
/// (c) a fee above the balance is not processed and costs nothing;
/// (d) the bound the reviewer proposes (limit 100,000, a small price) does not refuse an
///     honest worst-case bet: the first bet on a market address that already holds SOL.
#[test]
fn rv_verify_money_m1_priority_fee_reaches_the_whole_balance_even_when_the_bet_fails() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let first = wallet(&mut env, SOL);
    bet_ok(&mut env, &first, &mint, NO, MIN_BET);
    let base = base_fee(&mut env);
    let market_addr = market_address(&mint);

    // (a)
    let v = wallet(&mut env, 2 * SOL);
    let ixs = [
        ix_compute_unit_limit(1_400_000),
        ix_compute_unit_price(500_000_000),
        ix_bet(&v.pubkey(), &mint, YES, MIN_BET),
    ];
    let held = balance(&env, &v.pubkey());
    let market_held = balance(&env, &market_addr);
    let tx = send(&mut env, &ixs, &v, &[]).expect("the bet goes through");
    assert_eq!(tx.fee, base + 700_000_000);
    assert_eq!(held - balance(&env, &v.pubkey()), MIN_BET + position_rent(&env) + base + 700_000_000);
    assert_eq!(balance(&env, &market_addr) - market_held, MIN_BET);
    println!("(a) 1,400,000 units x 500 lamports: fee {} on a 0.01 SOL bet", sol(tx.fee));

    // (b)
    let w = wallet(&mut env, SOL / 2);
    let b = balance(&env, &w.pubkey());
    // With a limit of 1,000,000 units the priority fee in lamports equals the price in
    // micro-lamports per unit.
    let ixs = [
        ix_compute_unit_limit(1_000_000),
        ix_compute_unit_price(b - base),
        ix_bet(&w.pubkey(), &mint, YES, MIN_BET),
    ];
    let market_held = balance(&env, &market_addr);
    let pools = market(&env, &mint);
    let e = fails_with(send(&mut env, &ixs, &w, &[]), 1);
    assert_eq!(e.fee, b, "the fee taken is the whole balance");
    assert_eq!(balance(&env, &w.pubkey()), 0, "the wallet is empty");
    assert_eq!(balance(&env, &market_addr), market_held, "the market got nothing");
    assert_eq!(market(&env, &mint), pools);
    assert!(try_position(&env, &mint, &w.pubkey()).is_none(), "no position: the bet did not happen");
    println!("(b) fee = whole balance ({}): bet refused with {:?}, fee kept, wallet at 0", sol(b), e.error);

    // (c)
    let u = wallet(&mut env, SOL / 2);
    let b = balance(&env, &u.pubkey());
    let ixs = [
        ix_compute_unit_limit(1_000_000),
        ix_compute_unit_price(b - base + 1),
        ix_bet(&u.pubkey(), &mint, YES, MIN_BET),
    ];
    let e = send(&mut env, &ixs, &u, &[]).expect_err("a fee above the balance");
    assert_eq!(balance(&env, &u.pubkey()), b, "nothing charged");
    println!("(c) fee one lamport above the balance: {:?}, nothing charged", e.error);

    // (d)
    let (mint2, _) = launch(&mut env);
    let stranger = wallet(&mut env, SOL);
    gift(&mut env, &stranger, &market_address(&mint2), 700_000);
    let x = wallet(&mut env, SOL);
    let ixs = [
        ix_compute_unit_limit(100_000),
        ix_compute_unit_price(10_000),
        ix_bet(&x.pubkey(), &mint2, YES, MIN_BET),
    ];
    let tx = send(&mut env, &ixs, &x, &[]).expect("an honest worst-case bet under the proposed bound");
    assert!(tx.compute_units < 100_000);
    assert_eq!(tx.fee, base + 1_000, "100,000 units x 10,000 micro-lamports = 1,000 lamports");
    println!("(d) worst-case first bet under limit 100,000: {} compute units, fee {}", tx.compute_units, tx.fee);
}

// ---------------------------------------------------------------------------------------
// L-1: a bet that leaves dust in the wallet is refused by the runtime, not with error 1
// ---------------------------------------------------------------------------------------

/// The reviewer showed it for a further bet from an existing position at 5,080 per byte.
/// Here: the FIRST bet (creating market and position), the "cannot pay" case that DESIGN
/// does name (System error 1, one lamport short), the two accepted ends (0 and a wallet's
/// minimum left), and the same at 6,960 per byte, where the window is 1 to 890,879 (so a
/// leftover of 650,240, accepted at 5,080, is refused).
#[test]
fn rv_verify_money_l1_dust_refusal_on_a_first_bet_and_at_another_rent_price() {
    let mut env = setup();
    let base = base_fee(&mut env);
    let stake = 50_000_000;

    for price in [5_080u64, 6_960] {
        set_rent_lamports_per_byte(&mut env.svm, price);
        let wallet_min = rent_for(&env, 0);
        assert_eq!(wallet_min, 128 * price);
        let cost = stake + market_creation_cost(&env) + position_rent(&env) + base;
        let mut refused = vec![1u64, 5_000, wallet_min - 1];
        if price == 6_960 {
            refused.push(128 * 5_080);
        }
        for leftover in refused {
            let (mint, _) = launch(&mut env);
            let x = wallet(&mut env, SOL);
            set_balance_exactly(&mut env, &x, cost + leftover);
            let e = bet(&mut env, &x, &mint, YES, stake).expect_err("a bet that leaves dust");
            assert!(rent_refusal_at(&e, 0), "price {price}, leftover {leftover}: {:?}", e.error);
            assert_eq!(e.custom_code(), None);
            assert!(try_market(&env, &mint).is_none(), "nothing created");
            assert_eq!(balance(&env, &x.pubkey()), cost + leftover - base, "only the fee was charged");
            println!("price {price}: first bet leaving {leftover} in the wallet: {:?}", e.error);
        }
        // One lamport short: the System program's error 1, as DESIGN 2.6 says.
        let (mint, _) = launch(&mut env);
        let x = wallet(&mut env, SOL);
        set_balance_exactly(&mut env, &x, cost - 1);
        fails_with(bet(&mut env, &x, &mint, YES, stake), 1);
        assert!(try_market(&env, &mint).is_none());
        // Exactly 0 left, and exactly a wallet's minimum left: accepted.
        for leftover in [0, wallet_min] {
            let (mint, _) = launch(&mut env);
            let x = wallet(&mut env, SOL);
            set_balance_exactly(&mut env, &x, cost + leftover);
            bet_ok(&mut env, &x, &mint, YES, stake);
            assert_eq!(balance(&env, &x.pubkey()), leftover);
        }
    }
}

// ---------------------------------------------------------------------------------------
// L-2: the market's top-up after a rent rise
// ---------------------------------------------------------------------------------------

/// Another order and other numbers: the rent rises to 10,000 per byte AFTER settle, with
/// three NO winners and 2 lamports of dust. A claim of 0 and the first two winners' claims
/// pass; only the last paying claim is refused, and the refusal names the market's index.
/// The missing amount is 240 x (10,000 - 6,960) minus the dust: 729,598 lamports (0.00073
/// SOL). One lamport less is not enough. "A few thousand" holds only up to 6,980 per byte.
#[test]
fn rv_verify_money_l2_top_up_is_240_x_price_excess_minus_dust_and_only_the_last_paying_claim_waits() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    warp_by(&mut env, 30);
    let n: Vec<Keypair> = (0..3).map(|_| wallet(&mut env, SOL)).collect();
    let y = wallet(&mut env, SOL);
    for w in &n {
        bet_ok(&mut env, w, &mint, NO, 100_000_000);
    }
    bet_ok(&mut env, &y, &mint, YES, 100_000_001);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);

    set_rent_lamports_per_byte(&mut env.svm, 10_000);
    let need = rent_for(&env, MARKET_SIZE);
    assert_eq!(need - MARKET_RESERVE, 240 * (10_000 - 6_960));

    assert_eq!(claim_ok(&mut env, &y, &mint).0, 0, "a claim of 0 passes");
    // floor(100,000,000 x 100,000,001 / 300,000,000) = 33,333,333
    assert_eq!(claim_ok(&mut env, &n[0], &mint).0, 133_333_333);
    assert_eq!(claim_ok(&mut env, &n[1], &mint).0, 133_333_333);

    let market_addr = market_address(&mint);
    let ixs = [ix_claim(&mint, &n[2].pubkey())];
    let market_index = index_of(&ixs, &n[2].pubkey(), &market_addr);
    let e = claim(&mut env, &n[2], &mint).expect_err("the last paying claim waits");
    assert!(rent_refusal_at(&e, market_index), "{:?}", e.error);

    let m = market(&env, &mint);
    let dust = m.yes_pool + m.no_pool - m.paid_out - 133_333_333;
    assert_eq!(dust, 2);
    assert_eq!(balance(&env, &market_addr), MARKET_RESERVE + dust + 133_333_333);
    let missing = need - MARKET_RESERVE - dust;
    assert_eq!(missing, 729_598);

    let stranger = wallet(&mut env, SOL);
    gift(&mut env, &stranger, &market_addr, missing - 1);
    let e = claim(&mut env, &n[2], &mint).expect_err("one lamport short");
    assert!(rent_refusal_at(&e, market_index), "{:?}", e.error);
    gift(&mut env, &stranger, &market_addr, 1);
    assert_eq!(claim_ok(&mut env, &n[2], &mint).0, 133_333_333);
    assert_eq!(balance(&env, &market_addr), need);
    println!("at 10,000 per byte with 2 lamports of dust, the last claim needed {missing} lamports");
    for price in [6_961u64, 6_980, 6_981, 7_000, 7_500, 8_000, 10_000] {
        println!("top-up at {price} per byte (no dust): {}", 240 * (price - 6_960));
    }
}

// ---------------------------------------------------------------------------------------
// I-1 (b): SOL that can never leave
// ---------------------------------------------------------------------------------------

/// The reviewer reasoned (b) from the code. Proved here: SOL sent to the market address of
/// a token that got no bet in its 6 hours, and SOL sent to a position's address after its
/// claim, can be moved by no instruction of the program, also 30 days later. Every attempt
/// is refused and the SOL stays where it is.
#[test]
fn rv_verify_money_i1_sol_at_an_address_that_can_no_longer_become_an_account_is_locked() {
    let mut env = setup();
    let stranger = wallet(&mut env, 5 * SOL);

    // A token without any bet; SOL at its market address; the 6 hours pass.
    let (quiet, tq) = launch(&mut env);
    let quiet_market = market_address(&quiet);
    gift(&mut env, &stranger, &quiet_market, SOL);

    // A two-sided market that ends NO; X (a loser) claims; then SOL to X's closed position.
    let (mint, t0) = launch(&mut env);
    warp_by(&mut env, 30);
    let x = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    bet_ok(&mut env, &x, &mint, YES, MIN_BET);
    bet_ok(&mut env, &z, &mint, NO, MIN_BET);
    warp_to(&mut env, t0.max(tq) + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
    claim_ok(&mut env, &x, &mint);
    let x_pos = position_of(&mint, &x.pubkey());
    gift(&mut env, &stranger, &x_pos, SOL / 10);

    for when in ["after the deadline", "30 days later"] {
        if when == "30 days later" {
            warp_by(&mut env, 30 * 86_400);
        }
        let anyone = wallet(&mut env, SOL);
        gm_fails_with(bet(&mut env, &anyone, &quiet, YES, MIN_BET), gm_err::BETTING_CLOSED_TIME);
        gm_fails_with(observe(&mut env, &anyone, &quiet), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
        gm_fails_with(settle(&mut env, &anyone, &quiet), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
        gm_fails_with(claim(&mut env, &x, &mint), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
        gm_fails_with(bet(&mut env, &x, &mint, YES, MIN_BET), gm_err::MARKET_NOT_OPEN);
        assert_eq!(balance(&env, &quiet_market), SOL);
        assert_eq!(balance(&env, &x_pos), SOL / 10);
        assert_eq!(account_owner(&env.svm, &quiet_market), Some(SYSTEM_PROGRAM_ID));
        assert_eq!(account_owner(&env.svm, &x_pos), Some(SYSTEM_PROGRAM_ID));
        println!("{when}: 1 SOL at a dead market address and 0.1 SOL at a claimed position stay there");
    }
}

// ---------------------------------------------------------------------------------------
// Missed by the reviewer (info): a losing claim into an empty wallet after a large rent rise
// ---------------------------------------------------------------------------------------

/// At the review DESIGN 2.4 said that after a rent rise "every claim" is unaffected (apart
/// from the market's top-up), and 2.12 that `InsufficientFundsForRent` on a claim means the
/// MARKET needs a top-up. Both now name this case: the error's account index says which
/// account needs the lamports. A losing claim pays only the position's rent (217 x the price on the day
/// of the bet: 1,102,360 lamports at 5,080). Into a wallet that holds 0 lamports (a bettor
/// who bet everything, which L-1's fix recommends as one of the two safe ends) that is
/// refused once a wallet's minimum (128 x price) is larger: from 8,613 lamports per byte
/// on. The refusal names the OWNER's index, not the market's. Nothing is lost: anybody can
/// send the owner a wallet's minimum, and then the claim pays in full.
#[test]
fn rv_verify_money_missed_losing_claim_into_an_empty_wallet_after_a_large_rent_rise() {
    let mut env = setup();
    assert_eq!(rent_for(&env, 0), 128 * 5_080, "the sandbox starts at 5,080 per byte");
    let (mint, t0) = launch(&mut env);
    warp_by(&mut env, 30);
    let z = wallet(&mut env, SOL);
    bet_ok(&mut env, &z, &mint, NO, 100_000_000);
    let base = base_fee(&mut env);
    let pos_rent = position_rent(&env);
    assert_eq!(pos_rent, 217 * 5_080);
    let y1 = wallet(&mut env, SOL);
    let y2 = wallet(&mut env, SOL);
    for y in [&y1, &y2] {
        set_balance_exactly(&mut env, y, MIN_BET + pos_rent + base);
        bet_ok(&mut env, y, &mint, YES, MIN_BET);
        assert_eq!(balance(&env, &y.pubkey()), 0);
    }
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
    let relayer = wallet(&mut env, SOL);

    // 8,612: 128 x 8,612 = 1,102,336 <= 1,102,360. Accepted.
    set_rent_lamports_per_byte(&mut env.svm, 8_612);
    send(&mut env, &[ix_claim(&mint, &y1.pubkey())], &relayer, &[&y1]).expect("accepted at 8,612");
    assert_eq!(balance(&env, &y1.pubkey()), pos_rent);

    // 8,613 and 10,000: refused, at the owner's index.
    let ixs = [ix_claim(&mint, &y2.pubkey())];
    let owner_index = index_of(&ixs, &relayer.pubkey(), &y2.pubkey());
    let y2_pos = position_of(&mint, &y2.pubkey());
    let market_addr = market_address(&mint);
    for price in [8_613u64, 10_000] {
        set_rent_lamports_per_byte(&mut env.svm, price);
        let market_held = balance(&env, &market_addr);
        let e = send(&mut env, &ixs, &relayer, &[&y2]).expect_err("refused");
        assert!(rent_refusal_at(&e, owner_index), "price {price}: {:?}", e.error);
        assert_ne!(owner_index, index_of(&ixs, &relayer.pubkey(), &market_addr));
        assert_eq!(balance(&env, &y2_pos), pos_rent, "the position is untouched");
        assert_eq!(balance(&env, &market_addr), market_held);
        assert_eq!(balance(&env, &y2.pubkey()), 0);
        println!("price {price}: a losing claim into an empty wallet: {:?} (owner index {owner_index})", e.error);
    }
    // Anybody sends the owner a wallet's minimum; then the claim goes through.
    let stranger = wallet(&mut env, SOL);
    let wallet_min = rent_for(&env, 0);
    gift(&mut env, &stranger, &y2.pubkey(), wallet_min);
    send(&mut env, &ixs, &relayer, &[&y2]).expect("accepted after the wallet's top-up");
    assert_eq!(balance(&env, &y2.pubkey()), wallet_min + pos_rent);
    assert!(try_position(&env, &mint, &y2.pubkey()).is_none());
}
