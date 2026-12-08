//! golden (DESIGN.md 3.2, row `golden`, and 3.3): the vectors that `client/gradmarket.ts`
//! must reproduce byte for byte.
//!
//! The sandbox runs real transactions (the real launchpad, this program, real Raydium) and
//! this file writes down what they used and what they did, as JSON in `client/golden/`:
//! - `constants.json`: the numbers, discriminators and program ids both programs use;
//! - `addresses.json`: every derived account of both programs for fixed mints and wallets;
//! - `instructions.json`: data and account list (address, signer, writable) of each
//!   instruction, built by the launchpad's kit or by `gm`, recorded only after the sandbox
//!   accepted the transaction that carried it;
//! - `accounts.json`: raw bytes of real `Market`, `Position`, `BondingCurve`, launchpad
//!   `Config` and Metaplex metadata accounts in several states, with their decoded values;
//! - `quotes.json`: purchases and sales the launchpad really made (at several fee settings
//!   and many points of the curve, the last purchase and "buy what is left" included), the
//!   slippage limits and budgets of INTEGRATION.md section 3 and DESIGN.md 4.1;
//! - `market_rules.json`: snapshots of the accounts with what this program then did with a
//!   `bet`, `observe` or `settle`, every claim paid, and payouts predicted before a bet;
//! - `raydium.json`: sales of tokens into a real Raydium pool after a real `migrate`, built
//!   as the launchpad's kit builds them: the pool and fee-tier bytes before, the instruction,
//!   the quoted SOL and the SOL really received;
//! - `shapes.json`: the scripts' multi-instruction transactions (create_token + two bets,
//!   buy what is left + settle, migrate) with the compute units and bytes they used.
//!
//! Each file says in its own `observed` and `specified` fields which values the sandbox
//! observed and which are specified rules that this file only restates.
//!
//! Every input is fixed: keys come from fixed seeds, the sandbox clock starts at the kit's
//! genesis time and only moves by fixed steps, so a run writes the same bytes every time.
//! A file that is missing is written. A stored file that differs from what this run
//! produces fails the test. To replace the stored files on purpose:
//! `GOLDEN_REFRESH=1 cargo test --test golden`.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use dumfun::curve;
use gm::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// "Buy what is left": the quoted cost plus 0.01 SOL (DESIGN.md 4.1).
const BUY_REST_MARGIN: u64 = 10_000_000;
/// The slippage the page uses unless the user chooses another: 1% (DESIGN.md 4.1).
const DEFAULT_SLIPPAGE_BPS: u64 = 100;
/// The loosest slippage gradmarket.ts's `minOut` takes: 10% (review finding client:R3). A
/// looser limit is passed to a builder as an explicit number by a caller who knows why.
const MAX_SLIPPAGE_BPS: u64 = 1_000;
/// The smallest compute-unit limit gradmarket.ts builds and `checkBetTransaction` accepts
/// (client:R1; rv_client.rs shows the heaviest bet fits in it), and the largest any
/// transaction may ask for.
const MIN_COMPUTE_UNIT_LIMIT: u32 = 100_000;
const MAX_COMPUTE_UNIT_LIMIT: u32 = 1_400_000;
/// `checkBetTransaction`'s default ceiling on a bet's priority fee (client:R2, money:M-1).
const DEFAULT_MAX_PRIORITY_FEE_LAMPORTS: u64 = 100_000;
const BPS: u64 = 10_000;

// ---------------------------------------------------------------------------------------
// Fixed keys and small JSON helpers
// ---------------------------------------------------------------------------------------

/// A keypair from a fixed seed: sha256 of a label. Throwaway keys, in memory only.
fn fixed_keypair(label: &str) -> Keypair {
    let seed: [u8; 32] = Sha256::digest(format!("gradmarket golden v1: {label}").as_bytes()).into();
    Keypair::new_from_array(seed)
}

fn fund(env: &mut Env, who: &Keypair, lamports: u64) {
    airdrop(&mut env.svm, &who.pubkey(), lamports).expect("airdrop to a fixed key");
}

fn u(value: u64) -> Value {
    Value::String(value.to_string())
}

fn i(value: i64) -> Value {
    Value::String(value.to_string())
}

fn a(address: &Address) -> Value {
    Value::String(address.to_string())
}

fn ix_json(ix: &Instruction) -> Value {
    json!({
        "programId": a(&ix.program_id),
        "keys": ix.accounts.iter().map(|m| json!({
            "pubkey": a(&m.pubkey),
            "isSigner": m.is_signer,
            "isWritable": m.is_writable,
        })).collect::<Vec<_>>(),
        "data": hex(&ix.data),
    })
}

fn reserves_json(r: curve::Reserves) -> Value {
    json!({ "realSol": u(r.real_sol), "realToken": u(r.real_token) })
}

fn buy_quote_json(q: &curve::BuyQuote) -> Value {
    json!({
        "tokensOut": u(q.tokens_out),
        "solToCurve": u(q.sol_to_curve),
        "fee": u(q.fee),
        "completes": q.completes,
        "reservesAfter": reserves_json(q.reserves_after),
    })
}

fn sell_quote_json(q: &curve::SellQuote) -> Value {
    json!({
        "solFromCurve": u(q.sol_from_curve),
        "fee": u(q.fee),
        "solToSeller": u(q.sol_to_seller),
        "reservesAfter": reserves_json(q.reserves_after),
    })
}

/// The launchpad's error code for a curve error (its `errors.rs`).
fn launchpad_code(e: curve::CurveError) -> u32 {
    match e {
        curve::CurveError::Overflow => dumfun::err::OVERFLOW,
        curve::CurveError::FeeTooHigh => dumfun::err::FEE_TOO_HIGH,
        curve::CurveError::ZeroAmount => dumfun::err::ZERO_AMOUNT,
        curve::CurveError::AmountTooSmall => dumfun::err::AMOUNT_TOO_SMALL,
        curve::CurveError::CurveComplete => dumfun::err::CURVE_COMPLETE,
        curve::CurveError::InsufficientReserves => dumfun::err::INSUFFICIENT_RESERVES,
        curve::CurveError::InvalidState => dumfun::err::INVALID_STATE,
    }
}

/// A slippage limit as DESIGN.md 4.1 and INTEGRATION.md section 3 define it: the quote
/// minus the slippage the user chose. The slippage amount is rounded down, so the limit is
/// never looser than the user asked for. A specified rule, restated here from gradmarket.ts:
/// the sandbox only shows that the launchpad (and Raydium) enforce a limit exactly.
fn min_out(quoted: u64, slippage_bps: u64) -> u64 {
    assert!(slippage_bps <= MAX_SLIPPAGE_BPS, "minOut refuses a slippage above {MAX_SLIPPAGE_BPS} bps");
    quoted - (quoted as u128 * slippage_bps as u128 / BPS as u128) as u64
}

/// DESIGN.md 2.10: what a buyer loses who buys the rest of the curve and sells it into a
/// pool of (S + cost) SOL and 206.9M tokens at once, every fee zero.
fn exit_loss(r: curve::Reserves) -> Value {
    let left = r.real_token as u128;
    let s = r.real_sol as u128;
    let vsol = s + curve::VIRTUAL_SOL_OFFSET as u128;
    let cost = (left * vsol).div_ceil(curve::VIRTUAL_TOKEN_OFFSET as u128);
    let back = (s + cost) * left / (curve::POOL_SUPPLY as u128 + left);
    if left > 0 {
        // `cost` is the launchpad's own price of the last purchase (at a fee of zero).
        let q = curve::quote_buy(r, cost as u64 + BUY_REST_MARGIN, 0).expect("quote of the rest");
        assert!(q.completes && q.sol_to_curve as u128 == cost, "exit_loss cost is the launchpad's price");
    }
    json!({ "cost": u(cost as u64), "back": u(back as u64), "loss": u((cost - back) as u64) })
}

// ---------------------------------------------------------------------------------------
// What a run records
// ---------------------------------------------------------------------------------------

#[derive(Default)]
struct Golden {
    instructions: Vec<Value>,
    accounts: Vec<Value>,
    buys: Vec<Value>,
    sells: Vec<Value>,
    buy_rest: Vec<Value>,
    bet_checks: Vec<Value>,
    observe_checks: Vec<Value>,
    settle_checks: Vec<Value>,
    claims: Vec<Value>,
    predictions: Vec<Value>,
    /// (label, mint, wallets that traded or bet on it)
    mints: Vec<(String, Address, Vec<Address>)>,
    /// The same for scenarios added later (the limit's change): listed after the
    /// 'unlaunched' rows, so the rows written before keep their places.
    later_mints: Vec<(String, Address, Vec<Address>)>,
    /// Sales of tokens into a real Raydium pool after a real `migrate` (raydium.json).
    pool_sales: Vec<Value>,
    /// The scripts' multi-instruction transactions, measured (shapes.json).
    launches: Vec<Value>,
    buy_outs: Vec<Value>,
    migrations: Vec<Value>,
    /// What the first measured launch created, account by account (for the cost model).
    launch_accounts: Value,
    /// The sandbox's Rent sysvar, as raw bytes.
    rent_sysvar: Value,
}

impl Golden {
    /// An instruction vector: the instructions a builder must reproduce, recorded after
    /// the transaction that carried them was accepted.
    fn push_ix(&mut self, kind: &str, inputs: Value, sent_with: &[Instruction], subject: &[Instruction], fee_payer: &Address) {
        self.instructions.push(json!({
            "kind": kind,
            "cluster": "default",
            "inputs": inputs,
            "instructions": subject.iter().map(ix_json).collect::<Vec<_>>(),
            "sentWith": sent_with.iter().map(ix_json).collect::<Vec<_>>(),
            "feePayer": a(fee_payer),
        }));
    }
}

/// Sends `sent_with` followed by `subject` in one transaction; it must be accepted; then
/// records `subject` as an instruction vector.
#[allow(clippy::too_many_arguments)]
fn record_tx(
    g: &mut Golden,
    env: &mut Env,
    kind: &str,
    inputs: Value,
    sent_with: &[Instruction],
    subject: &[Instruction],
    payer: &Keypair,
    signers: &[&Keypair],
) -> TxOk {
    let mut all = sent_with.to_vec();
    all.extend_from_slice(subject);
    let tx = send(env, &all, payer, signers).unwrap_or_else(|e| panic!("{kind} was refused:\n{e:?}"));
    g.push_ix(kind, inputs, sent_with, subject, &payer.pubkey());
    tx
}

fn raw_account(env: &Env, address: &Address) -> solana_account::Account {
    env.svm
        .get_account(address)
        .unwrap_or_else(|| panic!("account {address} does not exist"))
}

fn push_account(g: &mut Golden, env: &Env, kind: &str, label: &str, address: &Address, decoded: Value, derived: Value) {
    let acc = raw_account(env, address);
    g.accounts.push(json!({
        "kind": kind,
        "label": label,
        "address": a(address),
        "owner": a(&acc.owner),
        "lamports": u(acc.lamports),
        "data": hex(&acc.data),
        "decoded": decoded,
        "derived": derived,
    }));
}

fn record_curve(g: &mut Golden, env: &Env, mint: &Address, label: &str) {
    let c = dumfun::curve_state(&env.svm, mint);
    let decoded = json!({
        "mint": a(&c.mint),
        "creator": a(&c.creator),
        "realSolReserves": u(c.real_sol_reserves),
        "realTokenReserves": u(c.real_token_reserves),
        "complete": c.complete,
        "migrated": c.migrated,
        "pool": a(&c.pool),
        "createdAt": i(c.created_at),
        "completedAt": i(c.completed_at),
        "migratedAt": i(c.migrated_at),
        "bump": c.bump,
        "vaultBump": c.vault_bump,
        "vaultReserve": u(c.vault_reserve),
    });
    let derived = json!({ "exitLoss": exit_loss(c.reserves()) });
    push_account(g, env, "bondingCurve", label, &curve_address(mint), decoded, derived);
}

fn record_config(g: &mut Golden, env: &Env, label: &str) {
    let c = dumfun::config(&env.svm);
    let decoded = json!({
        "admin": a(&c.admin),
        "pendingAdmin": a(&c.pending_admin),
        "feeRecipient": a(&c.fee_recipient),
        "raydiumAmmConfig": a(&c.raydium_amm_config),
        "feeBps": c.fee_bps,
        "migrationFee": u(c.migration_fee),
        "paused": c.paused,
        "bump": c.bump,
        "feeVaultBump": c.fee_vault_bump,
        "pausedAt": i(c.paused_at),
        "resumeAt": i(c.resume_at),
        "pendingFeeRecipient": a(&c.pending_fee_recipient),
        "guardian": a(&c.guardian),
        "graduationHoldUntil": i(c.graduation_hold_until),
        "fallbackAmmConfig": a(&c.fallback_amm_config),
    });
    let now = now(env);
    let derived = json!({
        "now": i(now),
        "tradingPaused": c.is_paused(now),
        "graduationsOnHold": now < c.graduation_hold_until,
    });
    push_account(g, env, "launchpadConfig", label, &launchpad_config_address(), decoded, derived);
}

fn market_decoded(m: &MarketAccount) -> Value {
    assert_eq!(m.discriminator, MARKET_DISCRIMINATOR);
    assert_eq!(m.reserved, [0u8; 28]);
    json!({
        "mint": a(&m.mint),
        "createdAt": i(m.created_at),
        "yesPool": u(m.yes_pool),
        "noPool": u(m.no_pool),
        "paidOut": u(m.paid_out),
        "settledAt": i(m.settled_at),
        "state": m.state,
        "bump": m.bump,
        "halfSoldSeen": m.half_sold_seen != 0,
        "haltSeen": m.halt_seen != 0,
    })
}

fn record_market(g: &mut Golden, env: &Env, mint: &Address, label: &str) {
    let m = market(env, mint);
    let yes_share = if m.yes_pool > 0 && m.no_pool > 0 {
        u((m.yes_pool as u128 * BPS as u128 / (m.yes_pool as u128 + m.no_pool as u128)) as u64)
    } else {
        Value::Null
    };
    let derived = json!({ "yesShareBps": yes_share });
    push_account(g, env, "market", label, &market_address(mint), market_decoded(&m), derived);
}

fn record_position(g: &mut Golden, env: &Env, mint: &Address, owner: &Address, label: &str) {
    let p = position(env, mint, owner);
    assert_eq!(p.discriminator, POSITION_DISCRIMINATOR);
    let decoded = json!({
        "market": a(&p.market),
        "owner": a(&p.owner),
        "yesAmount": u(p.yes_amount),
        "noAmount": u(p.no_amount),
        "bump": p.bump,
    });
    push_account(g, env, "position", label, &position_of(mint, owner), decoded, Value::Null);
}

fn record_metadata(g: &mut Golden, env: &Env, mint: &Address, label: &str) {
    let m = metaplex::try_metadata(&env.svm, mint).expect("metadata");
    let decoded = json!({
        "updateAuthority": a(&m.update_authority),
        "mint": a(&m.mint),
        "name": m.name,
        "symbol": m.symbol,
        "uri": m.uri,
    });
    push_account(g, env, "metadata", label, &metaplex::metadata_pda(mint), decoded, Value::Null);
}

/// Raw data of this program's account at `address`, or null when there is none.
fn gm_data(env: &Env, address: &Address) -> Value {
    env.svm
        .get_account(address)
        .filter(|acc| acc.owner == gm_program_id())
        .map(|acc| Value::String(hex(&acc.data)))
        .unwrap_or(Value::Null)
}

/// Everything this program reads when it decides: the clock, the curve, the launchpad's
/// settings, the market and (for a bet) the bettor's position.
fn snapshot(env: &Env, mint: &Address, bettor: Option<&Address>) -> Value {
    json!({
        "now": i(now(env)),
        "curve": hex(&raw_account(env, &curve_address(mint)).data),
        "config": hex(&raw_account(env, &launchpad_config_address()).data),
        "market": gm_data(env, &market_address(mint)),
        "position": bettor.map(|b| gm_data(env, &position_of(mint, b))).unwrap_or(Value::Null),
    })
}

fn refusal(code: u32) -> Value {
    json!({ "accepted": false, "code": code, "name": error_name(code) })
}

// ---------------------------------------------------------------------------------------
// This program's instructions, sent and recorded
// ---------------------------------------------------------------------------------------

/// Room left for `bettor` on `side` (DESIGN.md 2.6 caps): the largest bet the caps allow.
fn room_left(env: &Env, mint: &Address, bettor: &Address, side: u8) -> u64 {
    let pool = try_market(env, mint).map(|m| if side == YES { m.yes_pool } else { m.no_pool }).unwrap_or(0);
    let stake = try_position(env, mint, bettor)
        .map(|p| if side == YES { p.yes_amount } else { p.no_amount })
        .unwrap_or(0);
    (SIDE_CAP - pool).min(WALLET_SIDE_CAP - stake)
}

/// A bet with the accounts as they are; `expect` = None: it must be accepted (and is
/// checked lamport for lamport by `bet_ok`), Some(code): it must be refused with that code
/// by this program.
#[allow(clippy::too_many_arguments)]
fn probe_bet(g: &mut Golden, env: &mut Env, label: &str, bettor: &Keypair, mint: &Address, side: u8, amount: u64, expect: Option<u32>) {
    let me = bettor.pubkey();
    let state = snapshot(env, mint, Some(&me));
    let room = if side == YES || side == NO { u(room_left(env, mint, &me, side)) } else { Value::Null };
    let result = match expect {
        None => {
            bet_ok(env, bettor, mint, side, amount);
            let inputs = json!({ "bettor": a(&me), "mint": a(mint), "side": side, "amount": u(amount) });
            g.push_ix("bet", inputs, &[], &[ix_bet(&me, mint, side, amount)], &me);
            json!({ "accepted": true })
        }
        Some(code) => {
            gm_fails_with(bet(env, bettor, mint, side, amount), code);
            refusal(code)
        }
    };
    g.bet_checks.push(json!({
        "label": label,
        "bettor": a(&me),
        "mint": a(mint),
        "side": side,
        "amount": u(amount),
        "roomLeft": room,
        "state": state,
        "result": result,
    }));
}

/// A bet whose payout if its side wins is predicted from the accounts before it; the claim
/// after the market settles must pay exactly that when no other bet came later.
fn bet_with_prediction(g: &mut Golden, env: &mut Env, label: &str, bettor: &Keypair, mint: &Address, side: u8, amount: u64) -> usize {
    let me = bettor.pubkey();
    let market_before = gm_data(env, &market_address(mint));
    let position_before = gm_data(env, &position_of(mint, &me));
    let (yes_pool, no_pool) = try_market(env, mint).map(|m| (m.yes_pool, m.no_pool)).unwrap_or((0, 0));
    let (yes_stake, no_stake) = try_position(env, mint, &me).map(|p| (p.yes_amount, p.no_amount)).unwrap_or((0, 0));
    let (yes_pool, no_pool, yes_stake, no_stake, won) = if side == YES {
        (yes_pool + amount, no_pool, yes_stake + amount, no_stake, STATE_YES_WON)
    } else {
        (yes_pool, no_pool + amount, yes_stake, no_stake + amount, STATE_NO_WON)
    };
    let predicted = payout_by_table(won, yes_stake, no_stake, yes_pool, no_pool);
    probe_bet(g, env, label, bettor, mint, side, amount, None);
    g.predictions.push(json!({
        "label": label,
        "bettor": a(&me),
        "mint": a(mint),
        "side": side,
        "amount": u(amount),
        "marketBefore": market_before,
        "positionBefore": position_before,
        "payoutIfWins": u(predicted),
        "observedClaim": Value::Null,
    }));
    g.predictions.len() - 1
}

fn probe_observe(g: &mut Golden, env: &mut Env, label: &str, payer: &Keypair, mint: &Address, expect: Option<u32>) {
    let state = snapshot(env, mint, None);
    let result = match expect {
        None => {
            observe(env, payer, mint).unwrap_or_else(|e| panic!("observe ({label}) was refused:\n{e:?}"));
            g.push_ix("observe", json!({ "mint": a(mint) }), &[], &[ix_observe(mint)], &payer.pubkey());
            let m = market(env, mint);
            json!({ "accepted": true, "halfSoldSeen": m.half_sold_seen != 0, "haltSeen": m.halt_seen != 0 })
        }
        Some(code) => {
            gm_fails_with(observe(env, payer, mint), code);
            refusal(code)
        }
    };
    g.observe_checks.push(json!({ "label": label, "mint": a(mint), "state": state, "result": result }));
}

fn probe_settle(g: &mut Golden, env: &mut Env, label: &str, payer: &Keypair, mint: &Address, expect: Result<u8, u32>) {
    let state = snapshot(env, mint, None);
    let result = match expect {
        Ok(expected_state) => {
            settle(env, payer, mint).unwrap_or_else(|e| panic!("settle ({label}) was refused:\n{e:?}"));
            g.push_ix("settle", json!({ "mint": a(mint) }), &[], &[ix_settle(mint)], &payer.pubkey());
            let m = market(env, mint);
            assert_eq!(m.state, expected_state, "settle ({label})");
            assert_eq!(m.settled_at, now(env));
            json!({ "accepted": true, "state": m.state })
        }
        Err(code) => {
            gm_fails_with(settle(env, payer, mint), code);
            refusal(code)
        }
    };
    g.settle_checks.push(json!({ "label": label, "mint": a(mint), "state": state, "result": result }));
}

/// The owner claims; records the accounts before and the amount paid (checked lamport for
/// lamport by `claim_ok` against DESIGN.md 2.6).
fn record_claim(g: &mut Golden, env: &mut Env, label: &str, owner: &Keypair, mint: &Address) -> u64 {
    let me = owner.pubkey();
    let market_before = gm_data(env, &market_address(mint));
    let position_before = gm_data(env, &position_of(mint, &me));
    let (amount, _tx) = claim_ok(env, owner, mint);
    g.push_ix("claim", json!({ "mint": a(mint), "owner": a(&me) }), &[], &[ix_claim(mint, &me)], &me);
    g.claims.push(json!({
        "label": label,
        "owner": a(&me),
        "mint": a(mint),
        "market": market_before,
        "position": position_before,
        "paid": u(amount),
    }));
    amount
}

fn check_prediction(g: &mut Golden, index: usize, claimed: u64) {
    let predicted: u64 = g.predictions[index]["payoutIfWins"].as_str().unwrap().parse().unwrap();
    assert_eq!(claimed, predicted, "the claim pays what was predicted before the bet");
    g.predictions[index]["observedClaim"] = u(claimed);
}

// ---------------------------------------------------------------------------------------
// The launchpad's instructions, sent and recorded
// ---------------------------------------------------------------------------------------

/// A sandbox like `gm::setup()`, with fixed keys: the launchpad (hash-checked) initialized
/// with `fee_bps` and `migration_fee` on Raydium tier 0 (the `initialize` is recorded),
/// optionally the fee recipient handed over and a guardian set, and this program loaded.
fn golden_env(g: &mut Golden, tag: &str, fee_bps: u16, migration_fee: u64, hand_over: bool) -> Env {
    assert_eq!(dumfun::PROGRAM_ID, LAUNCHPAD_ID, "the kit's launchpad id differs from DESIGN 2.3");
    let launchpad = launchpad_elf();
    let program = program_elf();
    let program_id = gm_program_id();
    let mut svm = new_svm();
    let admin = fixed_keypair(&format!("{tag}: launchpad admin"));
    let fee_recipient = fixed_keypair(&format!("{tag}: fee recipient"));
    let guardian = fixed_keypair(&format!("{tag}: guardian"));
    for (who, lamports) in [(&admin, 100 * SOL), (&fee_recipient, SOL), (&guardian, SOL)] {
        airdrop(&mut svm, &who.pubkey(), lamports).expect("airdrop to a fixed key");
    }
    load_program_with_upgrade_authority(&mut svm, &LAUNCHPAD_ID, launchpad, Some(&admin.pubkey()))
        .unwrap_or_else(|e| panic!("STOP: cannot load the launchpad: {e}"));
    svm.add_program(program_id, program)
        .unwrap_or_else(|e| panic!("STOP: cannot load graduation_markets at {program_id}: {e}"));
    let mut env = Env { svm, admin, guardian, fee_recipient, program_id };

    let admin = env.admin.insecure_clone();
    let init = dumfun::ix_initialize(
        &dumfun::InitializeAccounts::standard(&admin.pubkey(), &raydium::AMM_CONFIG_0),
        fee_bps,
        migration_fee,
    );
    let inputs = json!({
        "authority": a(&admin.pubkey()),
        "ammConfig": a(&raydium::AMM_CONFIG_0),
        "feeBps": fee_bps,
        "migrationFee": u(migration_fee),
    });
    record_tx(g, &mut env, "initialize", inputs, &[], &[init], &admin, &[]);
    if hand_over {
        let fee_recipient = env.fee_recipient.insecure_clone();
        dumfun::change_fee_recipient(&mut env.svm, &admin, &fee_recipient).expect("fee recipient hand-over");
        let ix = dumfun::ix_set_guardian(&admin.pubkey(), &env.guardian.pubkey());
        send(&mut env, &[ix], &admin, &[]).expect("set_guardian");
    }
    env
}

/// `create_token` with the kit's standard accounts, recorded; returns `created_at`.
fn launch(g: &mut Golden, env: &mut Env, creator: &Keypair, mint: &Keypair, name: &str, symbol: &str, uri: &str) -> i64 {
    let accounts = dumfun::CreateTokenAccounts::standard(&creator.pubkey(), &mint.pubkey());
    let ix = dumfun::ix_create_token(&accounts, name, symbol, uri);
    let inputs = json!({
        "creator": a(&creator.pubkey()),
        "mint": a(&mint.pubkey()),
        "name": name,
        "symbol": symbol,
        "uri": uri,
    });
    record_tx(g, env, "create_token", inputs, &[ix_compute_unit_limit(1_000_000)], &[ix], creator, &[mint]);
    let c = curve_fields(env, &mint.pubkey());
    assert_eq!(c.created_at, now(env));
    c.created_at
}

/// A purchase of `sol_in` lamports (budget, fee included) with the buyer's token account
/// created if missing in front, as INTEGRATION.md section 3 asks. Records the curve before,
/// the limit sent and what the launchpad really did, and checks it against the kit's
/// `curve.rs`. When the launchpad must refuse the purchase, records the refusal instead.
#[allow(clippy::too_many_arguments)]
fn observed_buy(
    g: &mut Golden,
    env: &mut Env,
    label: &str,
    buyer: &Keypair,
    mint: &Address,
    sol_in: u64,
    slippage_bps: u64,
    probe_limit: bool,
    record_ix: bool,
) -> Option<curve::BuyQuote> {
    let me = buyer.pubkey();
    let before = dumfun::curve_state(&env.svm, mint);
    let fee_bps = dumfun::config(&env.svm).fee_bps;
    let reserves = before.reserves();
    let mut entry = json!({
        "label": label,
        "feeBps": fee_bps,
        "reservesBefore": reserves_json(reserves),
        "solIn": u(sol_in),
        "slippageBps": slippage_bps,
        "exitLossBefore": exit_loss(reserves),
    });
    let quote = match curve::quote_buy(reserves, sol_in, fee_bps) {
        Err(e) => {
            let code = launchpad_code(e);
            fails_with(send(env, &ixs_buy(&me, mint, sol_in, 0), buyer, &[]), code);
            entry["result"] = json!({ "error": format!("{e:?}"), "code": code });
            g.buys.push(entry);
            return None;
        }
        Ok(q) => q,
    };
    let min_tokens_out = min_out(quote.tokens_out, slippage_bps);
    if probe_limit {
        // One token unit more than the quote: the launchpad enforces the limit exactly.
        let refused = send(env, &ixs_buy(&me, mint, sol_in, quote.tokens_out + 1), buyer, &[]);
        fails_with(refused, dumfun::err::SLIPPAGE_EXCEEDED);
        entry["refusedMinTokensOut"] = u(quote.tokens_out + 1);
    }
    let fee_vault = dumfun::fee_vault_pda();
    let curve_vault = dumfun::curve_vault_pda(mint);
    let tokens_before = tokens_of(env, &me, mint);
    let lamports_before = balance(env, &me);
    let fee_vault_before = balance(env, &fee_vault);
    let curve_vault_before = balance(env, &curve_vault);
    let ata_rent = if balance(env, &ata(&me, mint)) == 0 { rent_for(env, TOKEN_ACCOUNT_LEN) } else { 0 };

    let subject = ixs_buy(&me, mint, sol_in, min_tokens_out);
    let tx = send(env, &subject, buyer, &[]).unwrap_or_else(|e| panic!("buy ({label}) was refused:\n{e:?}"));
    if record_ix {
        let inputs = json!({ "buyer": a(&me), "mint": a(mint), "solIn": u(sol_in), "minTokensOut": u(min_tokens_out) });
        g.push_ix("buy", inputs, &[], &subject, &me);
    }

    let after = dumfun::curve_state(&env.svm, mint);
    let observed = curve::BuyQuote {
        tokens_out: tokens_of(env, &me, mint) - tokens_before,
        sol_to_curve: after.real_sol_reserves - before.real_sol_reserves,
        fee: balance(env, &fee_vault) - fee_vault_before,
        completes: after.complete,
        reserves_after: after.reserves(),
    };
    assert_eq!(balance(env, &curve_vault) - curve_vault_before, observed.sol_to_curve, "curve vault");
    assert_eq!(
        lamports_before - balance(env, &me),
        observed.sol_to_curve + observed.fee + ata_rent + tx.fee,
        "the buyer paid the curve, the fee, the token account's rent and the network fee"
    );
    assert_eq!(observed, quote, "the launchpad did what its curve.rs quotes ({label})");
    entry["minTokensOut"] = u(min_tokens_out);
    entry["result"] = buy_quote_json(&observed);
    g.buys.push(entry);
    Some(observed)
}

/// A sale of `tokens_in` back to the curve, recorded like [`observed_buy`].
#[allow(clippy::too_many_arguments)]
fn observed_sell(
    g: &mut Golden,
    env: &mut Env,
    label: &str,
    seller: &Keypair,
    mint: &Address,
    tokens_in: u64,
    slippage_bps: u64,
    probe_limit: bool,
    record_ix: bool,
) -> Option<curve::SellQuote> {
    let me = seller.pubkey();
    let before = dumfun::curve_state(&env.svm, mint);
    let fee_bps = dumfun::config(&env.svm).fee_bps;
    let reserves = before.reserves();
    let mut entry = json!({
        "label": label,
        "feeBps": fee_bps,
        "reservesBefore": reserves_json(reserves),
        "tokensIn": u(tokens_in),
        "slippageBps": slippage_bps,
    });
    let quote = match curve::quote_sell(reserves, tokens_in, fee_bps) {
        Err(e) => {
            let code = launchpad_code(e);
            fails_with(send(env, &[ix_sell_tokens(&me, mint, tokens_in, 0)], seller, &[]), code);
            entry["result"] = json!({ "error": format!("{e:?}"), "code": code });
            g.sells.push(entry);
            return None;
        }
        Ok(q) => q,
    };
    let min_sol_out = min_out(quote.sol_to_seller, slippage_bps);
    if probe_limit {
        let refused = send(env, &[ix_sell_tokens(&me, mint, tokens_in, quote.sol_to_seller + 1)], seller, &[]);
        fails_with(refused, dumfun::err::SLIPPAGE_EXCEEDED);
        entry["refusedMinSolOut"] = u(quote.sol_to_seller + 1);
    }
    let fee_vault = dumfun::fee_vault_pda();
    let curve_vault = dumfun::curve_vault_pda(mint);
    let tokens_before = tokens_of(env, &me, mint);
    let lamports_before = balance(env, &me);
    let fee_vault_before = balance(env, &fee_vault);
    let curve_vault_before = balance(env, &curve_vault);

    let subject = [ix_sell_tokens(&me, mint, tokens_in, min_sol_out)];
    let tx = send(env, &subject, seller, &[]).unwrap_or_else(|e| panic!("sell ({label}) was refused:\n{e:?}"));
    if record_ix {
        let inputs = json!({ "seller": a(&me), "mint": a(mint), "tokensIn": u(tokens_in), "minSolOut": u(min_sol_out) });
        g.push_ix("sell", inputs, &[], &subject, &me);
    }

    let after = dumfun::curve_state(&env.svm, mint);
    let observed = curve::SellQuote {
        sol_from_curve: before.real_sol_reserves - after.real_sol_reserves,
        fee: balance(env, &fee_vault) - fee_vault_before,
        sol_to_seller: balance(env, &me) + tx.fee - lamports_before,
        reserves_after: after.reserves(),
    };
    assert_eq!(tokens_before - tokens_of(env, &me, mint), tokens_in, "seller's tokens");
    assert_eq!(curve_vault_before - balance(env, &curve_vault), observed.sol_from_curve, "curve vault");
    assert_eq!(observed, quote, "the launchpad did what its curve.rs quotes ({label})");
    entry["minSolOut"] = u(min_sol_out);
    entry["result"] = sell_quote_json(&observed);
    g.sells.push(entry);
    Some(observed)
}

/// The cost of everything left on the curve, by the launchpad's formula for the last
/// purchase: `(cost to the curve, fee on it)`.
fn rest_cost(r: curve::Reserves, fee_bps: u16) -> (u64, u64) {
    let (vsol, vtok) = curve::virtual_reserves(r).expect("reserves");
    let left = r.real_token as u128;
    let cost = (left * vsol as u128).div_ceil(vtok as u128 - left);
    let fee = (cost * fee_bps as u128).div_ceil((BPS - fee_bps as u64) as u128);
    (cost as u64, fee as u64)
}

/// "Buy what is left" (INTEGRATION.md section 3, DESIGN.md 4.1): a budget of the quoted
/// cost plus 0.01 SOL and the slippage limit on the tokens left. Recorded twice: as a
/// budget vector, and as the purchase the launchpad really made.
fn observed_buy_rest(g: &mut Golden, env: &mut Env, label: &str, buyer: &Keypair, mint: &Address, record_ix: bool) {
    let reserves = dumfun::curve_state(&env.svm, mint).reserves();
    let fee_bps = dumfun::config(&env.svm).fee_bps;
    let (cost, fee) = rest_cost(reserves, fee_bps);
    let total = cost + fee;
    let budget = total + BUY_REST_MARGIN;
    let q = curve::quote_buy(reserves, budget, fee_bps).expect("quote of the rest");
    assert!(q.completes && q.tokens_out == reserves.real_token && q.sol_to_curve == cost && q.fee == fee);
    let bought = observed_buy(g, env, label, buyer, mint, budget, DEFAULT_SLIPPAGE_BPS, true, record_ix)
        .expect("the purchase of the rest");
    assert!(bought.completes && bought.sol_to_curve + bought.fee == total, "the buyer paid the quoted cost, not the budget");
    g.buy_rest.push(json!({
        "label": label,
        "feeBps": fee_bps,
        "reservesBefore": reserves_json(reserves),
        "tokensOut": u(reserves.real_token),
        "cost": u(cost),
        "fee": u(fee),
        "total": u(total),
        "margin": u(BUY_REST_MARGIN),
        "budget": u(budget),
        "slippageBps": DEFAULT_SLIPPAGE_BPS,
        "minTokensOut": u(min_out(reserves.real_token, DEFAULT_SLIPPAGE_BPS)),
    }));
}

/// `migrate` with the kit's standard accounts on tier 0 and no fallback, with the 400,000
/// compute units INTEGRATION.md asks for; recorded.
fn record_migrate(g: &mut Golden, env: &mut Env, payer: &Keypair, mint: &Address) {
    let accounts = dumfun::MigrateAccounts::standard(&payer.pubkey(), mint, &raydium::AMM_CONFIG_0);
    let inputs = json!({
        "payer": a(&payer.pubkey()),
        "mint": a(mint),
        "ammConfig": a(&raydium::AMM_CONFIG_0),
        "alternativeAmmConfig": Value::Null,
    });
    record_tx(g, env, "migrate", inputs, &[ix_compute_unit_limit(400_000)], &[dumfun::ix_migrate(&accounts)], payer, &[]);
    assert!(dumfun::curve_state(&env.svm, mint).migrated, "migrated");
}

// ---------------------------------------------------------------------------------------
// Scenarios
// ---------------------------------------------------------------------------------------

/// Token A: bets on both sides, every bet refusal of 2.6 that a snapshot can show, the curve
/// past half, observe, a sale back above half, the last purchase, YES, migrate, claims.
/// Token C: one side only, cancelled after 6 hours.
fn scenario_yes(g: &mut Golden) {
    let mut env = golden_env(g, "main", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    record_config(g, &env, "fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set");

    let creator = fixed_keypair("main: creator");
    fund(&mut env, &creator, 10 * SOL);
    let mint_a = fixed_keypair("main: mint A");
    let mint_c = fixed_keypair("main: mint C");
    let a_mint = mint_a.pubkey();
    let c_mint = mint_c.pubkey();
    let t_a = launch(g, &mut env, &creator, &mint_a, "Golden Alpha \u{1F680}", "GALPHA", "https://example.invalid/alpha.json");
    let t_c = launch(g, &mut env, &creator, &mint_c, "Golden Charlie", "GCHAR", "https://example.invalid/charlie.json");
    record_curve(g, &env, &a_mint, "A: new, nothing bought");
    record_metadata(g, &env, &a_mint, "A: a name with a 4-byte character");
    record_metadata(g, &env, &c_mint, "C");

    let b: Vec<Keypair> = (1..=8).map(|n| fixed_keypair(&format!("main: bettor {n}"))).collect();
    for k in &b {
        fund(&mut env, k, 2 * SOL);
    }
    let crank = fixed_keypair("main: crank");
    fund(&mut env, &crank, SOL);

    // ---- bets on A ----
    warp_by(&mut env, 60);
    probe_bet(g, &mut env, "A: first bet creates market and position", &b[0], &a_mint, YES, 250_000_000, None);
    record_market(g, &env, &a_mint, "A: open, one bet");
    record_position(g, &env, &a_mint, &b[0].pubkey(), "A bettor 1: first bet, YES only");
    probe_bet(g, &mut env, "A: a NO bet", &b[1], &a_mint, NO, 100_000_000, None);
    probe_bet(g, &mut env, "A: the same wallet on the other side", &b[0], &a_mint, NO, 50_000_000, None);
    record_position(g, &env, &a_mint, &b[0].pubkey(), "A bettor 1: both sides");
    probe_bet(g, &mut env, "A: an odd amount", &b[2], &a_mint, YES, 123_456_789, None);
    probe_bet(g, &mut env, "A: side 0", &b[3], &a_mint, 0, MIN_BET, Some(gm_err::INVALID_SIDE));
    probe_bet(g, &mut env, "A: side 3", &b[3], &a_mint, 3, MIN_BET, Some(gm_err::INVALID_SIDE));
    probe_bet(g, &mut env, "A: one lamport under the smallest bet", &b[3], &a_mint, YES, MIN_BET - 1, Some(gm_err::BET_TOO_SMALL));
    probe_bet(g, &mut env, "A: wallet already at 0.25 SOL on YES", &b[0], &a_mint, YES, MIN_BET, Some(gm_err::WALLET_CAP_REACHED));
    probe_bet(g, &mut env, "A: 0.25 SOL plus one lamport", &b[3], &a_mint, YES, WALLET_SIDE_CAP + 1, Some(gm_err::WALLET_CAP_REACHED));
    probe_bet(g, &mut env, "A: exactly 0.25 SOL", &b[3], &a_mint, YES, WALLET_SIDE_CAP, None);
    probe_bet(g, &mut env, "A: another 0.25 SOL", &b[4], &a_mint, YES, WALLET_SIDE_CAP, None);
    let room = room_left(&env, &a_mint, &b[5].pubkey(), YES);
    assert!(room < WALLET_SIDE_CAP && room >= MIN_BET);
    probe_bet(g, &mut env, "A: the room left on YES plus one lamport", &b[5], &a_mint, YES, room + 1, Some(gm_err::POOL_FULL));
    let p_yes = bet_with_prediction(g, &mut env, "A: exactly the room left on YES", &b[5], &a_mint, YES, room);
    assert_eq!(market(&env, &a_mint).yes_pool, SIDE_CAP);
    probe_bet(g, &mut env, "A: YES side full", &b[6], &a_mint, YES, MIN_BET, Some(gm_err::POOL_FULL));
    probe_bet(g, &mut env, "A: side full and wallet at 0.25 SOL: the side cap comes first", &b[0], &a_mint, YES, MIN_BET, Some(gm_err::POOL_FULL));
    record_market(g, &env, &a_mint, "A: open, YES side exactly 1 SOL");
    probe_settle(g, &mut env, "A: two-sided, open, nothing decided", &crank, &a_mint, Err(gm_err::TOO_EARLY));
    probe_observe(g, &mut env, "A: nothing to mark", &crank, &a_mint, Some(gm_err::NOTHING_TO_MARK));

    // ---- one side only on C ----
    probe_bet(g, &mut env, "C: first bet, YES", &b[0], &c_mint, YES, 50_000_000, None);
    probe_settle(g, &mut env, "C: one side only, betting still open", &crank, &c_mint, Err(gm_err::TOO_EARLY));

    // ---- A's curve past half, observe, back above half ----
    warp_by(&mut env, 600);
    let buyer = fixed_keypair("main: buyer");
    fund(&mut env, &buyer, 200 * SOL);
    observed_buy(g, &mut env, "A: a purchase of 2 SOL", &buyer, &a_mint, 2 * SOL, DEFAULT_SLIPPAGE_BPS, true, true);
    observed_buy(g, &mut env, "A: a second purchase, token account already there", &buyer, &a_mint, 3 * SOL, 50, false, true);
    let bought = buy_until_below(&mut env, &buyer, &a_mint, MIN_TOKENS_LEFT);
    assert!(!bought.quote.completes);
    record_curve(g, &env, &a_mint, "A: half sold, just under half unsold");
    probe_bet(g, &mut env, "A: curve under half, no mark yet", &b[6], &a_mint, NO, MIN_BET, Some(gm_err::BETTING_CLOSED_PROGRESS));
    probe_observe(g, &mut env, "A: curve under half", &crank, &a_mint, None);
    record_market(g, &env, &a_mint, "A: open, half_sold_seen set");
    let left = curve_fields(&env, &a_mint).real_token_reserves;
    observed_sell(g, &mut env, "A: a sale back above half", &buyer, &a_mint, MIN_TOKENS_LEFT - left + 1_000_000, DEFAULT_SLIPPAGE_BPS, true, true);
    assert!(curve_fields(&env, &a_mint).real_token_reserves >= MIN_TOKENS_LEFT);
    record_curve(g, &env, &a_mint, "A: back above half after a sale");
    probe_bet(g, &mut env, "A: back above half, mark set", &b[6], &a_mint, NO, MIN_BET, Some(gm_err::BETTING_CLOSED_PROGRESS));
    probe_observe(g, &mut env, "A: mark already set, no halt", &crank, &a_mint, Some(gm_err::NOTHING_TO_MARK));
    probe_settle(g, &mut env, "A: betting over, two-sided, not sold out", &crank, &a_mint, Err(gm_err::TOO_EARLY));

    // ---- the last purchase: "buy what is left" ----
    warp_by(&mut env, 600);
    let whale = fixed_keypair("main: whale");
    fund(&mut env, &whale, 200 * SOL);
    observed_buy_rest(g, &mut env, "A: the last purchase, buying what is left", &whale, &a_mint, true);
    record_curve(g, &env, &a_mint, "A: sold out");
    probe_bet(g, &mut env, "A: sold out", &b[6], &a_mint, NO, MIN_BET, Some(gm_err::BETTING_CLOSED_SOLD_OUT));
    observed_buy(g, &mut env, "A: a purchase after the sell-out", &buyer, &a_mint, SOL, DEFAULT_SLIPPAGE_BPS, false, false);
    probe_settle(g, &mut env, "A: sold out in time", &crank, &a_mint, Ok(STATE_YES_WON));
    record_market(g, &env, &a_mint, "A: settled, YES won");
    probe_bet(g, &mut env, "A: settled market", &b[6], &a_mint, NO, MIN_BET, Some(gm_err::MARKET_NOT_OPEN));
    probe_observe(g, &mut env, "A: settled market", &crank, &a_mint, Some(gm_err::MARKET_NOT_OPEN));
    probe_settle(g, &mut env, "A: settled market", &crank, &a_mint, Err(gm_err::MARKET_NOT_OPEN));

    // ---- migrate, then the claims ----
    warp_by(&mut env, 5);
    record_migrate(g, &mut env, &crank, &a_mint);
    record_curve(g, &env, &a_mint, "A: migrated to Raydium");
    warp_by(&mut env, 60);
    record_position(g, &env, &a_mint, &b[0].pubkey(), "A bettor 1: both sides, YES won, before the claim");
    for (n, k) in b.iter().enumerate().take(6) {
        let paid = record_claim(g, &mut env, &format!("A: bettor {}", n + 1), k, &a_mint);
        if n == 5 {
            check_prediction(g, p_yes, paid);
        }
    }
    record_market(g, &env, &a_mint, "A: settled, YES won, every position claimed");

    // ---- C: one side only, cancelled once betting is over ----
    warp_to(&mut env, t_c + BETTING_SECONDS - 1);
    probe_bet(g, &mut env, "C: one second before betting closes", &b[1], &c_mint, YES, MIN_BET, None);
    warp_by(&mut env, 1);
    probe_bet(g, &mut env, "C: betting closed after 6 hours", &b[2], &c_mint, NO, MIN_BET, Some(gm_err::BETTING_CLOSED_TIME));
    probe_settle(g, &mut env, "C: one side only, 6 hours over", &crank, &c_mint, Ok(STATE_CANCELLED_ONE_SIDED));
    record_market(g, &env, &c_mint, "C: cancelled, one side had no bets");
    record_claim(g, &mut env, "C: bettor 1, stake back", &b[0], &c_mint);
    record_claim(g, &mut env, "C: bettor 2, stake back", &b[1], &c_mint);
    assert!(t_a == t_c);

    // ---- no market at all ----
    let mint_z = fixed_keypair("main: mint Z");
    launch(g, &mut env, &creator, &mint_z, "Golden Zulu", "GZULU", "");
    probe_observe(g, &mut env, "Z: no market account", &crank, &mint_z.pubkey(), Some(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED));
    probe_settle(g, &mut env, "Z: no market account", &crank, &mint_z.pubkey(), Err(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED));

    let mut wallets: Vec<Address> = b.iter().map(|k| k.pubkey()).collect();
    wallets.extend([buyer.pubkey(), whale.pubkey(), creator.pubkey()]);
    g.mints.push(("A".into(), a_mint, wallets.clone()));
    g.mints.push(("C".into(), c_mint, wallets[..3].to_vec()));
    g.mints.push(("Z".into(), mint_z.pubkey(), vec![creator.pubkey()]));
}

/// Token B (an old token: 24-hour limit): bets on both sides, never sold out, NO at 24 hours
/// and 60 seconds.
fn scenario_no(g: &mut Golden) {
    let mut env = golden_env(g, "no", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    let creator = fixed_keypair("no: creator");
    fund(&mut env, &creator, 10 * SOL);
    let mint_b = fixed_keypair("no: mint B");
    let b_mint = mint_b.pubkey();
    // The longest name (32 bytes) and symbol (10 bytes) the launchpad takes, and no link.
    let t_b = launch(g, &mut env, &creator, &mint_b, "Golden Bravo: thirty-two bytes!!", "GBRAVO1234", "");
    record_metadata(g, &env, &b_mint, "B: longest name and symbol, empty link");
    observed_buy(g, &mut env, "B: the creator's first purchase", &creator, &b_mint, SOL, DEFAULT_SLIPPAGE_BPS, true, true);
    record_curve(g, &env, &b_mint, "B: after one purchase");

    let n: Vec<Keypair> = (1..=3).map(|k| fixed_keypair(&format!("no: bettor {k}"))).collect();
    for k in &n {
        fund(&mut env, k, 2 * SOL);
    }
    let crank = fixed_keypair("no: crank");
    fund(&mut env, &crank, SOL);

    warp_by(&mut env, 1_800);
    probe_bet(g, &mut env, "B: YES", &n[0], &b_mint, YES, 200_000_000, None);
    probe_bet(g, &mut env, "B: NO", &n[1], &b_mint, NO, 150_000_000, None);
    let p_no = bet_with_prediction(g, &mut env, "B: the last NO bet", &n[2], &b_mint, NO, 100_000_000);
    record_market(g, &env, &b_mint, "B: open, both sides");
    record_position(g, &env, &b_mint, &n[2].pubkey(), "B bettor 3: NO only");
    warp_by(&mut env, 600);
    let held = tokens_of(&env, &creator.pubkey(), &b_mint);
    observed_sell(g, &mut env, "B: the creator sells a third", &creator, &b_mint, held / 3, DEFAULT_SLIPPAGE_BPS, false, true);

    // B was created before OLD_LIMIT_BEFORE: it keeps the old 24-hour limit.
    let limit_b = outcome_seconds(t_b);
    assert_eq!(limit_b, OLD_OUTCOME_SECONDS, "B is an old token");
    warp_to(&mut env, t_b + BETTING_SECONDS);
    probe_settle(g, &mut env, "B: betting over, two-sided, 24 hours not over", &crank, &b_mint, Err(gm_err::TOO_EARLY));
    warp_to(&mut env, t_b + limit_b + SETTLE_GRACE_SECONDS - 1);
    probe_settle(g, &mut env, "B: 24 hours plus 59 seconds", &crank, &b_mint, Err(gm_err::TOO_EARLY));
    warp_by(&mut env, 1);
    probe_settle(g, &mut env, "B: 24 hours plus 60 seconds", &crank, &b_mint, Ok(STATE_NO_WON));
    record_market(g, &env, &b_mint, "B: settled, NO won");
    record_curve(g, &env, &b_mint, "B: never sold out, after the 24 hours");
    record_claim(g, &mut env, "B: bettor 1, YES lost", &n[0], &b_mint);
    record_claim(g, &mut env, "B: bettor 2, NO won", &n[1], &b_mint);
    let paid = record_claim(g, &mut env, "B: bettor 3, NO won", &n[2], &b_mint);
    check_prediction(g, p_no, paid);
    record_market(g, &env, &b_mint, "B: settled, NO won, every position claimed");

    // ---- F: past half, sold out, then a hold: observe has nothing to mark, YES stands ----
    let mint_f = fixed_keypair("no: mint F");
    let f_mint = mint_f.pubkey();
    launch(g, &mut env, &creator, &mint_f, "Golden Foxtrot", "GFOX", "https://example.invalid/foxtrot.json");
    warp_by(&mut env, 60);
    probe_bet(g, &mut env, "F: YES", &n[0], &f_mint, YES, 100_000_000, None);
    probe_bet(g, &mut env, "F: NO", &n[1], &f_mint, NO, 100_000_000, None);
    let whale = fixed_keypair("no: whale");
    fund(&mut env, &whale, 200 * SOL);
    warp_by(&mut env, 60);
    buy_until_below(&mut env, &whale, &f_mint, MIN_TOKENS_LEFT);
    probe_observe(g, &mut env, "F: curve under half", &crank, &f_mint, None);
    observed_buy_rest(g, &mut env, "F: the last purchase", &whale, &f_mint, false);
    hold_by_admin(&mut env);
    probe_bet(g, &mut env, "F: sold out, then a hold", &n[2], &f_mint, YES, MIN_BET, Some(gm_err::BETTING_CLOSED_SOLD_OUT));
    probe_observe(g, &mut env, "F: sold out, then a hold: no halt mark", &crank, &f_mint, Some(gm_err::NOTHING_TO_MARK));
    probe_settle(g, &mut env, "F: sold out in time, a hold since: YES", &crank, &f_mint, Ok(STATE_YES_WON));
    record_claim(g, &mut env, "F: bettor 1, YES won", &n[0], &f_mint);
    record_claim(g, &mut env, "F: bettor 2, NO lost", &n[1], &f_mint);

    let mut wallets: Vec<Address> = n.iter().map(|k| k.pubkey()).collect();
    wallets.push(creator.pubkey());
    g.mints.push(("B".into(), b_mint, wallets.clone()));
    wallets.push(whale.pubkey());
    g.mints.push(("F".into(), f_mint, wallets));
}

/// Tokens D, D2, E: a pause, the hour before it ends, after it ended, holds by the admin
/// and the guardian, a release; cancelled, launchpad halted.
fn scenario_halt(g: &mut Golden) {
    let mut env = golden_env(g, "halt", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    let creator = fixed_keypair("halt: creator");
    fund(&mut env, &creator, 10 * SOL);
    let h: Vec<Keypair> = (1..=4).map(|k| fixed_keypair(&format!("halt: bettor {k}"))).collect();
    for k in &h {
        fund(&mut env, k, 2 * SOL);
    }
    let crank = fixed_keypair("halt: crank");
    fund(&mut env, &crank, SOL);

    let mint_d = fixed_keypair("halt: mint D");
    let mint_d2 = fixed_keypair("halt: mint D2");
    let d = mint_d.pubkey();
    let d2 = mint_d2.pubkey();
    let t_d = launch(g, &mut env, &creator, &mint_d, "Golden Delta", "GDELTA", "https://example.invalid/delta.json");
    launch(g, &mut env, &creator, &mint_d2, "Golden Delta Two", "GDELTA2", "https://example.invalid/delta2.json");
    warp_by(&mut env, 120);
    probe_bet(g, &mut env, "D: YES", &h[0], &d, YES, 100_000_000, None);
    probe_bet(g, &mut env, "D: NO", &h[1], &d, NO, 100_000_000, None);
    probe_bet(g, &mut env, "D2: YES", &h[0], &d2, YES, 50_000_000, None);
    probe_bet(g, &mut env, "D2: NO", &h[1], &d2, NO, 50_000_000, None);

    // ---- a pause ----
    warp_by(&mut env, 3_600);
    pause(&mut env);
    record_config(g, &env, "paused");
    probe_bet(g, &mut env, "D: during a pause", &h[2], &d, YES, MIN_BET, Some(gm_err::BETTING_CLOSED_HALTED));
    probe_observe(g, &mut env, "D: during a pause", &crank, &d, None);
    record_market(g, &env, &d, "D: open, halt_seen set");
    let resume_at = schedule_unpause(&mut env);
    record_config(g, &env, "unpause scheduled: trading resumes in an hour");
    probe_bet(g, &mut env, "D2: in the hour before the unpause takes effect", &h[2], &d2, YES, MIN_BET, Some(gm_err::BETTING_CLOSED_HALTED));
    warp_to(&mut env, resume_at);
    record_config(g, &env, "after the pause ended");
    probe_bet(g, &mut env, "D2: after a pause has ended, no mark", &h[2], &d2, YES, MIN_BET, Some(gm_err::BETTING_CLOSED_HALTED));
    probe_bet(g, &mut env, "D: after a pause has ended, halt_seen set", &h[2], &d, NO, MIN_BET, Some(gm_err::BETTING_CLOSED_HALTED));

    // ---- a token created after the pause; holds ----
    warp_by(&mut env, 60);
    let mint_e = fixed_keypair("halt: mint E");
    let e = mint_e.pubkey();
    let t_e = launch(g, &mut env, &creator, &mint_e, "Golden Echo", "GECHO", "https://example.invalid/echo.json");
    warp_by(&mut env, 60);
    probe_bet(g, &mut env, "E: created after the pause ended", &h[0], &e, YES, 50_000_000, None);
    hold_by_admin(&mut env);
    record_config(g, &env, "graduation hold by the admin");
    probe_bet(g, &mut env, "E: during a hold", &h[1], &e, NO, 50_000_000, Some(gm_err::BETTING_CLOSED_HALTED));
    release_hold(&mut env);
    record_config(g, &env, "hold released by the admin");
    probe_bet(g, &mut env, "E: after a hold was released, nobody observed", &h[1], &e, NO, 50_000_000, None);
    warp_by(&mut env, 60);
    hold_by_guardian(&mut env);
    record_config(g, &env, "graduation hold by the guardian");
    probe_observe(g, &mut env, "E: during a hold by the guardian", &crank, &e, None);
    record_market(g, &env, &e, "E: open, halt_seen set");
    release_hold(&mut env);
    probe_bet(g, &mut env, "E: hold released after an observe", &h[2], &e, YES, MIN_BET, Some(gm_err::BETTING_CLOSED_HALTED));
    probe_observe(g, &mut env, "E: halt already marked", &crank, &e, Some(gm_err::NOTHING_TO_MARK));

    // ---- the results ----
    // D, D2 and E were created before OLD_LIMIT_BEFORE: they keep the old 24-hour limit.
    assert_eq!(outcome_seconds(t_d), OLD_OUTCOME_SECONDS, "D is an old token");
    assert_eq!(outcome_seconds(t_e), OLD_OUTCOME_SECONDS, "E is an old token");
    warp_to(&mut env, t_d + outcome_seconds(t_d) + SETTLE_GRACE_SECONDS);
    probe_settle(g, &mut env, "D: halt_seen, never sold out, 24 hours over", &crank, &d, Ok(STATE_CANCELLED_HALTED));
    probe_settle(g, &mut env, "D2: no mark, but the settings show the pause", &crank, &d2, Ok(STATE_CANCELLED_HALTED));
    record_market(g, &env, &d, "D: cancelled, launchpad halted");
    record_market(g, &env, &d2, "D2: cancelled, launchpad halted, no mark");
    probe_settle(g, &mut env, "E: two-sided, 24 hours not over", &crank, &e, Err(gm_err::TOO_EARLY));
    warp_to(&mut env, t_e + outcome_seconds(t_e) + SETTLE_GRACE_SECONDS);
    probe_settle(g, &mut env, "E: halt_seen, 24 hours over", &crank, &e, Ok(STATE_CANCELLED_HALTED));
    record_claim(g, &mut env, "D: bettor 1, stake back", &h[0], &d);
    record_claim(g, &mut env, "D: bettor 2, stake back", &h[1], &d);
    record_claim(g, &mut env, "D2: bettor 1, stake back", &h[0], &d2);
    record_claim(g, &mut env, "E: bettor 1, stake back", &h[0], &e);
    record_claim(g, &mut env, "E: bettor 2, stake back", &h[1], &e);
    record_market(g, &env, &e, "E: cancelled, launchpad halted, every position claimed");

    let wallets: Vec<Address> = h.iter().map(|k| k.pubkey()).collect();
    g.mints.push(("D".into(), d, wallets.clone()));
    g.mints.push(("D2".into(), d2, wallets.clone()));
    g.mints.push(("E".into(), e, wallets));
}

/// Purchases and sales at fees of 0, 0.01, 0.5, 1, 1.37 and 2 percent, along the whole
/// curve; the last purchase and "buy what is left"; a whole curve in one purchase; a far
/// too large budget.
fn scenario_quotes(g: &mut Golden) {
    let mut env = golden_env(g, "quotes", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    let creator = fixed_keypair("quotes: creator");
    fund(&mut env, &creator, 50 * SOL);
    let buys: [u64; 13] = [0, 1, 2, 99, 100, 101, 10_000, 1_000_000, 123_456_789, SOL, 2_500_000_000, 7_777_777_777, 15 * SOL];
    for fee_bps in [0u16, 1, 50, 100, 137, 200] {
        set_launchpad_fee(&mut env, fee_bps);
        let mint = fixed_keypair(&format!("quotes: mint at fee {fee_bps}"));
        let m = mint.pubkey();
        launch(g, &mut env, &creator, &mint, &format!("Golden Quote {fee_bps}"), "GQUOTE", "");
        let buyer = fixed_keypair(&format!("quotes: buyer at fee {fee_bps}"));
        fund(&mut env, &buyer, 300 * SOL);
        for (n, sol_in) in buys.iter().enumerate() {
            let probe = n % 4 == 1;
            observed_buy(g, &mut env, &format!("fee {fee_bps}: purchase {n}"), &buyer, &m, *sol_in, (n as u64 * 37) % 300, probe, n == 7);
        }
        let held = tokens_of(&env, &buyer.pubkey(), &m);
        for (n, tokens) in [0, 1, 1_000_000, 12_345_678_901, held / 3].into_iter().enumerate() {
            observed_sell(g, &mut env, &format!("fee {fee_bps}: sale {n}"), &buyer, &m, tokens, DEFAULT_SLIPPAGE_BPS, n == 3, n == 4);
        }
        observed_buy(g, &mut env, &format!("fee {fee_bps}: purchase of 20 SOL"), &buyer, &m, 20 * SOL, DEFAULT_SLIPPAGE_BPS, false, false);
        let held = tokens_of(&env, &buyer.pubkey(), &m);
        observed_sell(g, &mut env, &format!("fee {fee_bps}: sale of half"), &buyer, &m, held / 2, 1_000, false, false);
        observed_buy(g, &mut env, &format!("fee {fee_bps}: purchase of 10 SOL"), &buyer, &m, 10 * SOL, 0, true, false);
        // One lamport short of what the rest costs.
        let r = dumfun::curve_state(&env.svm, &m).reserves();
        let (cost, fee) = rest_cost(r, fee_bps);
        observed_buy(g, &mut env, &format!("fee {fee_bps}: the cost of the rest minus one lamport"), &buyer, &m, cost + fee - 1, DEFAULT_SLIPPAGE_BPS, false, false);
        observed_buy_rest(g, &mut env, &format!("fee {fee_bps}: buy what is left"), &buyer, &m, false);
        observed_buy(g, &mut env, &format!("fee {fee_bps}: a purchase after the sell-out"), &buyer, &m, SOL, DEFAULT_SLIPPAGE_BPS, false, false);
        g.mints.push((format!("quote fee {fee_bps}"), m, vec![buyer.pubkey()]));

        // "Buy what is left" from the middle of a curve.
        let mint2 = fixed_keypair(&format!("quotes: second mint at fee {fee_bps}"));
        let m2 = mint2.pubkey();
        launch(g, &mut env, &creator, &mint2, &format!("Golden Rest {fee_bps}"), "GREST", "");
        observed_buy(g, &mut env, &format!("fee {fee_bps}: 12.5 SOL into a new curve"), &buyer, &m2, 12_500_000_000, DEFAULT_SLIPPAGE_BPS, false, false);
        observed_buy_rest(g, &mut env, &format!("fee {fee_bps}: buy what is left from the middle"), &buyer, &m2, fee_bps == 137);
        g.mints.push((format!("quote rest fee {fee_bps}"), m2, vec![buyer.pubkey()]));
    }

    // A whole curve in one purchase, and a budget far above it (the buyer pays the price
    // of the rest only).
    set_launchpad_fee(&mut env, SETUP_FEE_BPS);
    let whale = fixed_keypair("quotes: whale");
    fund(&mut env, &whale, 1_200 * SOL);
    let mint = fixed_keypair("quotes: mint, whole curve at once");
    launch(g, &mut env, &creator, &mint, "Golden Whole", "GWHOLE", "");
    observed_buy_rest(g, &mut env, "the whole curve in one purchase", &whale, &mint.pubkey(), true);
    record_curve(g, &env, &mint.pubkey(), "sold out in one purchase");
    let mint2 = fixed_keypair("quotes: mint, far too large budget");
    launch(g, &mut env, &creator, &mint2, "Golden Budget", "GBUDGET", "");
    observed_buy(g, &mut env, "a budget of 1000 SOL on a new curve", &whale, &mint2.pubkey(), 1_000 * SOL, DEFAULT_SLIPPAGE_BPS, false, false);
    set_launchpad_fee(&mut env, 200);
    let mint3 = fixed_keypair("quotes: mint, whole curve at 2%");
    launch(g, &mut env, &creator, &mint3, "Golden Whole Two", "GWHOLE2", "");
    observed_buy_rest(g, &mut env, "the whole curve in one purchase at 2%", &whale, &mint3.pubkey(), false);
    g.mints.push(("whole curve".into(), mint.pubkey(), vec![whale.pubkey()]));
    g.mints.push(("large budget".into(), mint2.pubkey(), vec![whale.pubkey()]));
}

/// A second `initialize`: 2% and the largest migration fee, no hand-over and no guardian.
fn scenario_initialize(g: &mut Golden) {
    let env = golden_env(g, "init-max", dumfun::MAX_FEE_BPS, dumfun::MAX_MIGRATION_FEE, false);
    record_config(g, &env, "fresh: 2% fee, 1 SOL migration fee, no hand-over, no guardian");
}

// ---------------------------------------------------------------------------------------
// Raydium: real sales into a real pool after a real `migrate` (raydium.json)
// ---------------------------------------------------------------------------------------

/// The first mint from fixed seeds whose bytes sort before (or after) wSOL's. Raydium orders
/// a pool's two mints by their bytes, so the token is token_0 in one pool and token_1 in the
/// other; the client must find the right vault and the right booked fees in both.
fn mint_sorting(tag: &str, before_wsol: bool) -> Keypair {
    (0u32..10_000)
        .map(|n| fixed_keypair(&format!("{tag}: mint {n}")))
        .find(|k| (k.pubkey().as_ref() < WSOL_MINT.as_ref()) == before_wsol)
        .expect("a mint on each side of wSOL within 10,000 seeds")
}

/// An account as the client reads it: address, owner, lamports and raw bytes.
fn account_json(env: &Env, address: &Address) -> Value {
    let acc = raw_account(env, address);
    json!({ "address": a(address), "owner": a(&acc.owner), "lamports": u(acc.lamports), "data": hex(&acc.data) })
}

/// The `migrate` the scripts send (400,000 compute units, tier 0, no fallback), measured.
fn measured_migrate(g: &mut Golden, env: &mut Env, label: &str, payer: &Keypair, mint: &Address) {
    let accounts = dumfun::MigrateAccounts::standard(&payer.pubkey(), mint, &raydium::AMM_CONFIG_0);
    let ixs = [ix_compute_unit_limit(400_000), dumfun::ix_migrate(&accounts)];
    let tx = send(env, &ixs, payer, &[]).unwrap_or_else(|e| panic!("migrate ({label}) was refused:\n{e:?}"));
    assert!(dumfun::curve_state(&env.svm, mint).migrated, "migrated");
    g.migrations.push(json!({
        "label": label,
        "computeUnitLimit": 400_000,
        "computeUnits": tx.compute_units,
        "transactionBytes": tx_size(&ixs, &payer.pubkey()),
    }));
}

/// The seller sells every token it holds into the token's Raydium pool, exactly as the
/// launchpad's kit builds that sale (`gm::ixs_pool_sell`: the seller's wSOL account created
/// if missing, Raydium `swap_base_input` from the seller's token account into it, the wSOL
/// account closed), with the limit `min_out(quote, 1%)`. Recorded only after the sandbox
/// accepted it: the pool's, the fee tier's, the vaults' and the seller's token account's
/// bytes before the sale, the quote (Raydium's formula in the kit), the instructions, and the
/// SOL the seller really received. One lamport above the quote is refused first (6005).
fn observed_pool_sale(g: &mut Golden, env: &mut Env, label: &str, seller: &Keypair, mint: &Address) {
    let me = seller.pubkey();
    let keys = dumfun::pool_keys(mint, &raydium::AMM_CONFIG_0);
    let pool = raydium::pool_state(&env.svm, &keys.pool_state);
    assert!(!pool.enable_creator_fee, "the pool of a migrated curve charges no creator fee");
    let tokens_in = tokens_of(env, &me, mint);
    assert!(tokens_in > 0, "the seller holds tokens");
    let booked_fees_before = (
        pool.protocol_fees_token_0 + pool.fund_fees_token_0 + pool.creator_fees_token_0,
        pool.protocol_fees_token_1 + pool.fund_fees_token_1 + pool.creator_fees_token_1,
    );
    let before = json!({
        "pool": account_json(env, &keys.pool_state),
        "ammConfig": account_json(env, &pool.amm_config),
        "tokenVault": account_json(env, &keys.vault_of(mint)),
        "wsolVault": account_json(env, &keys.vault_of(&WSOL_MINT)),
        "walletTokens": account_json(env, &ata(&me, mint)),
    });
    assert!(env.svm.get_account(&ata(&me, &WSOL_MINT)).is_none(), "the seller has no wSOL account yet");
    let at = now(env);
    let quote = pool_quote_sell(env, mint, tokens_in);
    assert!(quote.amount_out > 0);
    let refused = send(env, &ixs_pool_sell(&me, mint, tokens_in, quote.amount_out + 1), seller, &[]);
    fails_with(refused, raydium::error::EXCEEDED_SLIPPAGE);

    let limit = min_out(quote.amount_out, DEFAULT_SLIPPAGE_BPS);
    let ixs = ixs_pool_sell(&me, mint, tokens_in, limit);
    let lamports_before = balance(env, &me);
    let tx = send(env, &ixs, seller, &[]).unwrap_or_else(|e| panic!("pool sale ({label}) was refused:\n{e:?}"));
    let received = balance(env, &me) + tx.fee - lamports_before;
    assert_eq!(received, quote.amount_out, "the seller received exactly the kit's quote ({label})");
    assert_eq!(tokens_of(env, &me, mint), 0, "every token sold");
    assert!(env.svm.get_account(&ata(&me, &WSOL_MINT)).is_none(), "the wSOL account is closed again");
    g.pool_sales.push(json!({
        "label": label,
        "now": i(at),
        "seller": a(&me),
        "mint": a(mint),
        "tokenIsToken0": keys.token_0_mint == *mint,
        "bookedFeesBefore": [u(booked_fees_before.0), u(booked_fees_before.1)],
        "slippageBps": DEFAULT_SLIPPAGE_BPS,
        "before": before,
        "tokensIn": u(tokens_in),
        "quotedLamports": u(quote.amount_out),
        "tradeFee": u(quote.trade_fee),
        "minimumAmountOut": u(limit),
        "refusedMinimumAmountOut": u(quote.amount_out + 1),
        "instructions": ixs.iter().map(ix_json).collect::<Vec<_>>(),
        "receivedLamports": u(received),
        "networkFee": u(tx.fee),
        "computeUnits": tx.compute_units,
        "transactionBytes": tx_size(&ixs, &me),
    }));
}

/// Two tokens, one sorting before wSOL and one after: launched, a purchase on the curve,
/// the rest bought, migrated by the scripts' `migrate`, then two sales into each pool (the
/// second one priced after the first booked Raydium's protocol and fund fees).
fn scenario_raydium(g: &mut Golden) {
    // The launches and purchases here are not instruction vectors: they go to a scratch record.
    let mut scratch = Golden::default();
    let mut env = golden_env(&mut scratch, "raydium", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    let creator = fixed_keypair("raydium: creator");
    let early = fixed_keypair("raydium: early buyer");
    let whale = fixed_keypair("raydium: whale");
    let crank = fixed_keypair("raydium: crank");
    for (who, lamports) in [(&creator, 10 * SOL), (&early, 50 * SOL), (&whale, 400 * SOL), (&crank, SOL)] {
        fund(&mut env, who, lamports);
    }
    for (n, before_wsol) in [(0, true), (1, false)] {
        let side = if before_wsol { "token before wSOL" } else { "token after wSOL" };
        let mint = mint_sorting(&format!("raydium {n}"), before_wsol);
        let m = mint.pubkey();
        launch(&mut scratch, &mut env, &creator, &mint, &format!("Golden Pool {n}"), "GPOOL", "");
        warp_by(&mut env, 60);
        observed_buy(&mut scratch, &mut env, "early purchase", &early, &m, 3 * SOL, DEFAULT_SLIPPAGE_BPS, false, false);
        warp_by(&mut env, 60);
        observed_buy_rest(&mut scratch, &mut env, "the rest", &whale, &m, false);
        warp_by(&mut env, 5);
        measured_migrate(g, &mut env, &format!("migrate, {side}"), &crank, &m);
        // Raydium opens the pool one second after it was created.
        warp_by(&mut env, 60);
        observed_pool_sale(g, &mut env, &format!("{side}: the buyer of the rest sells everything"), &whale, &m);
        warp_by(&mut env, 1);
        observed_pool_sale(g, &mut env, &format!("{side}: the early buyer sells everything, after fees were booked"), &early, &m);
    }
}

// ---------------------------------------------------------------------------------------
// The scripts' transactions, measured (shapes.json)
// ---------------------------------------------------------------------------------------

/// What the scripts ask for (client/lib/demo-plan.ts), set from the measurements below: the
/// largest measured use times 1.5, rounded up to the next 50,000 (1 December 2026: launch at
/// most 170,642 units -> 300,000; buy-out at most 63,941 -> 100,000). Each is also sent once
/// here. client/test/shapes.test.ts checks the rule against the recorded measurements.
const SCRIPTS_LAUNCH_LIMIT: u32 = 300_000;
const SCRIPTS_BUY_OUT_LIMIT: u32 = 100_000;
/// The longest demo token name ("Demo 999999") and the longest link the launchpad takes.
const DEMO_NAME_LONGEST: &str = "Demo 999999";
const LAUNCH_SAMPLES: usize = 16;
const BUY_OUT_SAMPLES: usize = 12;

/// The longest link the launchpad takes (its constants.rs, MAX_URI_LEN).
const MAX_URI_BYTES: usize = 200;

fn long_uri() -> String {
    let head = "https://example.invalid/";
    format!("{head}{}", "x".repeat(MAX_URI_BYTES - head.len()))
}

/// One "create_token + 0.05 SOL on YES + 0.05 SOL on NO" from the demo wallet, the shape
/// demo-launcher.ts sends; returns the transaction.
#[allow(clippy::too_many_arguments)]
fn measured_launch(g: &mut Golden, env: &mut Env, label: &str, demo: &Keypair, mint: &Keypair, name: &str, uri: &str, limit: u32) -> TxOk {
    let me = demo.pubkey();
    let m = mint.pubkey();
    let accounts = dumfun::CreateTokenAccounts::standard(&me, &m);
    let ixs = vec![
        ix_compute_unit_limit(limit),
        dumfun::ix_create_token(&accounts, name, "DEMO", uri),
        ix_bet(&me, &m, YES, 50_000_000),
        ix_bet(&me, &m, NO, 50_000_000),
    ];
    let before = balance(env, &me);
    let tx = send(env, &ixs, demo, &[mint]).unwrap_or_else(|e| panic!("launch ({label}) was refused:\n{e:?}"));
    let mk = market(env, &m);
    assert_eq!((mk.yes_pool, mk.no_pool), (50_000_000, 50_000_000), "both bets placed");
    g.launches.push(json!({
        "label": label,
        "wallet": a(&me),
        "mint": a(&m),
        "name": name,
        "symbol": "DEMO",
        "uri": uri,
        "computeUnitLimit": limit,
        "computeUnits": tx.compute_units,
        "transactionBytes": tx_size(&ixs, &me),
        "signatures": 2,
        "networkFee": u(tx.fee),
        "lamportsSpent": u(before - balance(env, &me)),
        "instructions": ixs.iter().map(ix_json).collect::<Vec<_>>(),
    }));
    tx
}

/// One "buy what is left + settle" from the demo wallet, the shape of a buy-out
/// (demo-launcher.ts --buy-out, the scripted run's step 6): records the accounts it was
/// planned from, the instructions, the compute units and the size.
fn measured_buy_out(g: &mut Golden, env: &mut Env, label: &str, demo: &Keypair, mint: &Address, holders: &[Address], limit: u32) {
    let me = demo.pubkey();
    let state = snapshot(env, mint, None);
    let positions: Vec<Value> = holders.iter().map(|h| json!({ "address": a(&position_of(mint, h)), "data": gm_data(env, &position_of(mint, h)) })).collect();
    let reserves = dumfun::curve_state(&env.svm, mint).reserves();
    let fee_bps = dumfun::config(&env.svm).fee_bps;
    let (cost, fee) = rest_cost(reserves, fee_bps);
    let budget = cost + fee + BUY_REST_MARGIN;
    let token_account_existed = env.svm.get_account(&ata(&me, mint)).is_some();
    let mut ixs = vec![ix_compute_unit_limit(limit)];
    ixs.extend(ixs_buy(&me, mint, budget, reserves.real_token));
    ixs.push(ix_settle(mint));
    let tx = send(env, &ixs, demo, &[]).unwrap_or_else(|e| panic!("buy-out ({label}) was refused:\n{e:?}"));
    assert!(dumfun::curve_state(&env.svm, mint).complete, "sold out");
    assert_eq!(market(env, mint).state, STATE_YES_WON, "settled YES in the same transaction");
    g.buy_outs.push(json!({
        "label": label,
        "wallet": a(&me),
        "mint": a(mint),
        "state": state,
        "positions": positions,
        "tokenAccountExisted": token_account_existed,
        "budget": u(budget),
        "tokensOut": u(reserves.real_token),
        "computeUnitLimit": limit,
        "computeUnits": tx.compute_units,
        "transactionBytes": tx_size(&ixs, &me),
        "networkFee": u(tx.fee),
        "instructions": ixs.iter().map(ix_json).collect::<Vec<_>>(),
    }));
}

fn scenario_shapes(g: &mut Golden) {
    let mut scratch = Golden::default();
    let mut env = golden_env(&mut scratch, "shapes", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    g.rent_sysvar = Value::String(hex(&raw_account(&env, &RENT_SYSVAR_ID).data));
    let demo = fixed_keypair("shapes: demo wallet");
    let yes = fixed_keypair("shapes: bettor YES");
    let no = fixed_keypair("shapes: bettor NO");
    let buyer = fixed_keypair("shapes: buyer");
    for (who, lamports) in [(&demo, 1_500 * SOL), (&yes, 10 * SOL), (&no, 10 * SOL), (&buyer, 1_500 * SOL)] {
        fund(&mut env, who, lamports);
    }

    // 1. create_token + two bets, with the 400,000 units the scripts asked for until now.
    let uri = long_uri();
    for k in 0..LAUNCH_SAMPLES {
        let mint = fixed_keypair(&format!("shapes: launch mint {k}"));
        let link = if k % 2 == 0 { uri.as_str() } else { "" };
        let label = format!("launch {k}: name of {} bytes, link of {} bytes", DEMO_NAME_LONGEST.len(), link.len());
        measured_launch(g, &mut env, &label, &demo, &mint, DEMO_NAME_LONGEST, link, 400_000);
        if k == 0 {
            // What the launch created, and what each account holds (the cost model's input).
            let m = mint.pubkey();
            let me = demo.pubkey();
            let created = [
                ("mint", m),
                ("bondingCurve", curve_address(&m)),
                ("curveVault", dumfun::curve_vault_pda(&m)),
                ("tokenVault", dumfun::token_vault(&m)),
                ("metadata", metaplex::metadata_pda(&m)),
                ("market", market_address(&m)),
                ("position", position_of(&m, &me)),
            ];
            g.launch_accounts = json!(created
                .iter()
                .map(|(what, address)| {
                    let acc = raw_account(&env, address);
                    json!({ "what": what, "address": a(address), "owner": a(&acc.owner), "bytes": acc.data.len(), "lamports": u(acc.lamports) })
                })
                .collect::<Vec<_>>());
        }
        warp_by(&mut env, 7);
    }
    let mint = fixed_keypair("shapes: launch mint, the scripts' limit");
    measured_launch(g, &mut env, "launch with the scripts' limit", &demo, &mint, DEMO_NAME_LONGEST, &uri, SCRIPTS_LAUNCH_LIMIT);

    // 2. buy what is left + settle, from several states of the curve.
    for k in 0..=BUY_OUT_SAMPLES {
        let scripts_limit = k == BUY_OUT_SAMPLES;
        let mint = fixed_keypair(&format!("shapes: buy-out mint {k}"));
        let m = mint.pubkey();
        launch(&mut scratch, &mut env, &demo, &mint, &format!("Demo {}", 999_900 + k), "DEMO", "");
        warp_by(&mut env, 30);
        bet_ok(&mut env, &yes, &m, YES, 100_000_000);
        bet_ok(&mut env, &no, &m, NO, 100_000_000);
        let state = match k % 4 {
            0 => "a new curve: the whole curve in one purchase",
            1 => {
                buy_sol(&mut env, &buyer, &m, 5 * SOL);
                "after a purchase of 5 SOL by another wallet"
            }
            2 => {
                buy_until_below(&mut env, &buyer, &m, MIN_TOKENS_LEFT);
                observe(&mut env, &buyer, &m).expect("observe at half");
                "past half and observed"
            }
            _ => {
                buy_sol(&mut env, &demo, &m, SOL);
                "after the demo wallet's own purchase: its token account exists"
            }
        };
        warp_by(&mut env, 60);
        let (label, limit) = if scripts_limit {
            (format!("buy-out {k}: {state}, with the scripts' limit"), SCRIPTS_BUY_OUT_LIMIT)
        } else {
            (format!("buy-out {k}: {state}"), 400_000)
        };
        measured_buy_out(g, &mut env, &label, &demo, &m, &[yes.pubkey(), no.pubkey()], limit);
        warp_by(&mut env, 7);
    }
}

// ---------------------------------------------------------------------------------------
// The limit's change from 24 hours to 7 days (market_rules.json, at the end)
// ---------------------------------------------------------------------------------------

/// Tokens G, H, J around `OLD_LIMIT_BEFORE`, the moment the limit changed from 24 hours to
/// 7 days. A token keeps the limit it was launched with.
/// - G, created one second before the change: 24-hour limit; too early at 24 hours plus 59
///   seconds, NO at 24 hours plus 60 seconds.
/// - H, created at the change exactly: 7-day limit; too early at 24 hours plus 60 seconds
///   and at 7 days plus 59 seconds, NO at 7 days plus 60 seconds.
/// - J, created at the change: sold out 2 days after it was created, so YES under its
///   7-day limit (the same sell-out on a 24-hour token would have been too late).
fn scenario_limit_change(g: &mut Golden) {
    let mut env = golden_env(g, "limit change", SETUP_FEE_BPS, SETUP_MIGRATION_FEE, true);
    assert!(now(&env) < OLD_LIMIT_BEFORE - 1, "the kit's clock starts before the change");
    warp_to(&mut env, OLD_LIMIT_BEFORE - 1);
    let creator = fixed_keypair("limit change: creator");
    fund(&mut env, &creator, 10 * SOL);
    let k: Vec<Keypair> = (1..=2).map(|n| fixed_keypair(&format!("limit change: bettor {n}"))).collect();
    for w in &k {
        fund(&mut env, w, 2 * SOL);
    }
    let crank = fixed_keypair("limit change: crank");
    fund(&mut env, &crank, SOL);
    let whale = fixed_keypair("limit change: whale");
    fund(&mut env, &whale, 200 * SOL);

    let mint_g = fixed_keypair("limit change: mint G");
    let mint_h = fixed_keypair("limit change: mint H");
    let mint_j = fixed_keypair("limit change: mint J");
    let (g_mint, h_mint, j_mint) = (mint_g.pubkey(), mint_h.pubkey(), mint_j.pubkey());
    let t_g = launch(g, &mut env, &creator, &mint_g, "Golden Golf", "GGOLF", "");
    warp_by(&mut env, 1);
    let t_h = launch(g, &mut env, &creator, &mint_h, "Golden Hotel", "GHOTEL", "");
    let t_j = launch(g, &mut env, &creator, &mint_j, "Golden Juliett", "GJULIETT", "");
    assert_eq!((t_g, t_h, t_j), (OLD_LIMIT_BEFORE - 1, OLD_LIMIT_BEFORE, OLD_LIMIT_BEFORE));
    assert_eq!(outcome_seconds(t_g), OLD_OUTCOME_SECONDS, "G keeps the old limit");
    assert_eq!(outcome_seconds(t_h), OUTCOME_SECONDS, "H has the new limit");
    assert_eq!(outcome_seconds(t_j), OUTCOME_SECONDS, "J has the new limit");

    warp_by(&mut env, 60);
    probe_bet(g, &mut env, "G, created one second before the change: YES", &k[0], &g_mint, YES, 100_000_000, None);
    probe_bet(g, &mut env, "G, created one second before the change: NO", &k[1], &g_mint, NO, 100_000_000, None);
    probe_bet(g, &mut env, "H, created at the change: YES", &k[0], &h_mint, YES, 100_000_000, None);
    probe_bet(g, &mut env, "H, created at the change: NO", &k[1], &h_mint, NO, 100_000_000, None);
    probe_bet(g, &mut env, "J, created at the change: YES", &k[0], &j_mint, YES, 100_000_000, None);
    probe_bet(g, &mut env, "J, created at the change: NO", &k[1], &j_mint, NO, 100_000_000, None);
    record_market(g, &env, &g_mint, "G: open, both sides, created one second before the change");
    record_market(g, &env, &h_mint, "H: open, both sides, created at the change");

    // ---- G: the old 24-hour limit ----
    warp_to(&mut env, t_g + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    probe_settle(g, &mut env, "G, created one second before the change: 24 hours plus 59 seconds", &crank, &g_mint, Err(gm_err::TOO_EARLY));
    warp_by(&mut env, 1);
    probe_settle(g, &mut env, "G, created one second before the change: 24 hours plus 60 seconds", &crank, &g_mint, Ok(STATE_NO_WON));
    record_market(g, &env, &g_mint, "G: settled, NO won after its 24 hours");

    // ---- H at 24 hours plus 60 seconds: the new limit is not over ----
    warp_to(&mut env, t_h + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    probe_settle(g, &mut env, "H, created at the change: 24 hours plus 60 seconds", &crank, &h_mint, Err(gm_err::TOO_EARLY));

    // ---- J: sold out 2 days after it was created, inside its 7 days ----
    warp_to(&mut env, t_j + 2 * 86_400);
    observed_buy_rest(g, &mut env, "J: buying what is left, 2 days after creation", &whale, &j_mint, false);
    record_curve(g, &env, &j_mint, "J: sold out 2 days after creation");
    probe_settle(g, &mut env, "J, created at the change: sold out after 2 days, within its 7 days", &crank, &j_mint, Ok(STATE_YES_WON));
    record_market(g, &env, &j_mint, "J: settled, YES won, sold out after 2 days");

    // ---- H: the new 7-day limit ----
    warp_to(&mut env, t_h + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    probe_settle(g, &mut env, "H, created at the change: 7 days plus 59 seconds", &crank, &h_mint, Err(gm_err::TOO_EARLY));
    warp_by(&mut env, 1);
    probe_settle(g, &mut env, "H, created at the change: 7 days plus 60 seconds", &crank, &h_mint, Ok(STATE_NO_WON));
    record_market(g, &env, &h_mint, "H: settled, NO won after its 7 days");
    record_curve(g, &env, &h_mint, "H: never sold out, after its 7 days");

    record_claim(g, &mut env, "G: bettor 1, YES lost", &k[0], &g_mint);
    record_claim(g, &mut env, "G: bettor 2, NO won", &k[1], &g_mint);
    record_claim(g, &mut env, "H: bettor 1, YES lost", &k[0], &h_mint);
    record_claim(g, &mut env, "H: bettor 2, NO won", &k[1], &h_mint);
    record_claim(g, &mut env, "J: bettor 1, YES won", &k[0], &j_mint);
    record_claim(g, &mut env, "J: bettor 2, NO lost", &k[1], &j_mint);

    let wallets: Vec<Address> = k.iter().map(|w| w.pubkey()).collect();
    g.later_mints.push(("G".into(), g_mint, wallets.clone()));
    g.later_mints.push(("H".into(), h_mint, wallets.clone()));
    let mut wallets_j = wallets;
    wallets_j.push(whale.pubkey());
    g.later_mints.push(("J".into(), j_mint, wallets_j));
}

// ---------------------------------------------------------------------------------------
// The files
// ---------------------------------------------------------------------------------------

fn constants_json() -> Value {
    let gm_ix = |name: &str| hex(&anchor_ix_discriminator(name));
    json!({
        "graduationMarkets": {
            "programId": a(&gm_program_id()),
            "launchpadId": a(&LAUNCHPAD_ID),
            "launchpadConfig": a(&LAUNCHPAD_CONFIG),
            "outcomeSeconds": i(OUTCOME_SECONDS),
            "oldOutcomeSeconds": i(OLD_OUTCOME_SECONDS),
            "oldLimitBefore": i(OLD_LIMIT_BEFORE),
            "bettingSeconds": i(BETTING_SECONDS),
            "settleGraceSeconds": i(SETTLE_GRACE_SECONDS),
            "minTokensLeft": u(MIN_TOKENS_LEFT),
            "sideCap": u(SIDE_CAP),
            "walletSideCap": u(WALLET_SIDE_CAP),
            "minBet": u(MIN_BET),
            "marketReserve": u(MARKET_RESERVE),
            "marketSize": MARKET_SIZE,
            "positionSize": POSITION_SIZE,
            "marketDiscriminator": hex(&anchor_account_discriminator("Market")),
            "positionDiscriminator": hex(&anchor_account_discriminator("Position")),
            "instructionDiscriminators": {
                "bet": gm_ix("bet"),
                "observe": gm_ix("observe"),
                "settle": gm_ix("settle"),
                "claim": gm_ix("claim"),
            },
            "sideYes": YES,
            "sideNo": NO,
            "states": {
                "open": STATE_OPEN,
                "yesWon": STATE_YES_WON,
                "noWon": STATE_NO_WON,
                "cancelledOneSided": STATE_CANCELLED_ONE_SIDED,
                "cancelledHalted": STATE_CANCELLED_HALTED,
            },
        },
        "launchpad": {
            "programId": a(&dumfun::PROGRAM_ID),
            "tokenDecimals": curve::TOKEN_DECIMALS,
            "totalSupply": u(curve::TOTAL_SUPPLY),
            "curveSupply": u(curve::CURVE_SUPPLY),
            "poolSupply": u(curve::POOL_SUPPLY),
            "virtualSolOffset": u(curve::VIRTUAL_SOL_OFFSET),
            "virtualTokenOffset": u(curve::VIRTUAL_TOKEN_OFFSET),
            "bpsDenominator": u(curve::BPS_DENOMINATOR),
            "maxFeeBps": curve::MAX_FEE_BPS,
            "fullCurveCost": u(dumfun::FULL_CURVE_COST),
            "bondingCurveSize": dumfun::BONDING_CURVE_LEN,
            "configSize": dumfun::CONFIG_LEN,
            "bondingCurveDiscriminator": hex(&anchor_account_discriminator("BondingCurve")),
            "configDiscriminator": hex(&anchor_account_discriminator("Config")),
            "instructionDiscriminators": {
                "initialize": gm_ix("initialize"),
                "create_token": gm_ix("create_token"),
                "buy": gm_ix("buy"),
                "sell": gm_ix("sell"),
                "migrate": gm_ix("migrate"),
            },
            "maxPauseSeconds": i(dumfun::MAX_PAUSE_SECONDS),
            "unpauseDelaySeconds": i(dumfun::UNPAUSE_DELAY_SECONDS),
            "reopenDelaySeconds": i(dumfun::REOPEN_DELAY_SECONDS),
            "graduationHoldSeconds": i(dumfun::GRADUATION_HOLD_SECONDS),
            "maxMigrationFee": u(dumfun::MAX_MIGRATION_FEE),
        },
        "raydium": {
            "programId": a(&RAYDIUM_CPMM_PROGRAM_ID),
            "ammConfig0": a(&raydium::AMM_CONFIG_0),
            "createPoolFeeReceiver": a(&raydium::CREATE_POOL_FEE_RECEIVER),
        },
        "clientRules": {
            "buyRestMarginLamports": u(BUY_REST_MARGIN),
            "defaultSlippageBps": DEFAULT_SLIPPAGE_BPS,
            "maxSlippageBps": MAX_SLIPPAGE_BPS,
            "minComputeUnitLimit": MIN_COMPUTE_UNIT_LIMIT,
            "maxComputeUnitLimit": MAX_COMPUTE_UNIT_LIMIT,
            "defaultMaxPriorityFeeLamports": u(DEFAULT_MAX_PRIORITY_FEE_LAMPORTS),
        },
    })
}

fn addresses_json(g: &Golden) -> Value {
    let pda_json = |seeds: &[&[u8]], program: &Address| {
        let (address, bump) = pda(seeds, program);
        json!({ "address": a(&address), "bump": bump })
    };
    let mut mints: Vec<(String, Address, Vec<Address>)> = g.mints.clone();
    // Mints nobody launched: addresses follow from the mint alone.
    for n in 1..=4 {
        let k = fixed_keypair(&format!("addresses: unlaunched mint {n}"));
        let wallet = fixed_keypair(&format!("addresses: wallet {n}")).pubkey();
        mints.push((format!("unlaunched {n}"), k.pubkey(), vec![wallet]));
    }
    mints.extend(g.later_mints.iter().cloned());
    let per_mint: Vec<Value> = mints
        .iter()
        .map(|(label, mint, wallets)| {
            let market = market_address(mint);
            let keys = dumfun::pool_keys(mint, &raydium::AMM_CONFIG_0);
            let curve_vault = dumfun::curve_vault_pda(mint);
            json!({
                "label": label,
                "mint": a(mint),
                "bondingCurve": pda_json(&[CURVE_SEED, mint.as_ref()], &LAUNCHPAD_ID),
                "curveVault": a(&curve_vault),
                "tokenVault": a(&dumfun::token_vault(mint)),
                "poolState": a(&dumfun::pool_state_pda(mint)),
                "vaultWsol": a(&dumfun::vault_wsol_pda(mint)),
                "metadata": a(&metaplex::metadata_pda(mint)),
                "market": pda_json(&[MARKET_SEED, mint.as_ref()], &gm_program_id()),
                "raydium": {
                    "lpMint": a(&keys.lp_mint),
                    "poolTokenVault": a(&keys.vault_of(mint)),
                    "poolWsolVault": a(&keys.vault_of(&WSOL_MINT)),
                    "observation": a(&keys.observation),
                    "vaultLp": a(&ata(&curve_vault, &keys.lp_mint)),
                },
                "wallets": wallets.iter().map(|w| json!({
                    "wallet": a(w),
                    "position": pda_json(&[POSITION_SEED, market.as_ref(), w.as_ref()], &gm_program_id()),
                    "tokenAccount": a(&ata(w, mint)),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "cluster": "default",
        "programs": {
            "graduationMarkets": a(&gm_program_id()),
            "launchpad": a(&LAUNCHPAD_ID),
            "raydiumCpmm": a(&RAYDIUM_CPMM_PROGRAM_ID),
            "metaplex": a(&METADATA_PROGRAM_ID),
            "token": a(&TOKEN_PROGRAM_ID),
            "associatedToken": a(&ASSOCIATED_TOKEN_PROGRAM_ID),
            "system": a(&SYSTEM_PROGRAM_ID),
            "computeBudget": a(&COMPUTE_BUDGET_PROGRAM_ID),
            "rentSysvar": a(&RENT_SYSVAR_ID),
            "bpfLoaderUpgradeable": a(&BPF_LOADER_UPGRADEABLE_ID),
            "wsolMint": a(&WSOL_MINT),
        },
        "launchpad": {
            "config": pda_json(&[dumfun::CONFIG_SEED], &LAUNCHPAD_ID),
            "feeVault": a(&dumfun::fee_vault_pda()),
            "eventAuthority": a(&dumfun::event_authority_pda()),
            "programData": a(&program_data_address(&LAUNCHPAD_ID)),
        },
        "raydium": {
            "authority": a(&raydium::authority()),
            "ammConfig0": a(&raydium::amm_config_address(0)),
            "ammConfig8": a(&raydium::amm_config_address(8)),
        },
        "mints": per_mint,
    })
}

/// The slippage rule of DESIGN.md 4.1, restated (not observed): `minOut` for slippages up to
/// 10%, and a refusal (`minOut` null) above that.
fn slippage_table() -> Vec<Value> {
    let amounts = [0u64, 1, 99, 100, 101, 9_999, 10_000, 123_456_789, 396_550_000_000_000, u64::MAX];
    let bps = [0u64, 1, 50, 99, 100, 250, 999, 1_000, 1_001, 9_999, 10_000];
    let mut out = Vec::new();
    for amount in amounts {
        for s in bps {
            let limit = if s <= MAX_SLIPPAGE_BPS { u(min_out(amount, s)) } else { Value::Null };
            out.push(json!({ "amount": u(amount), "slippageBps": s, "minOut": limit }));
        }
    }
    out
}

/// A golden file: what it holds, which of its values the sandbox observed, and which are
/// specified rules that this file only restates (they prove that the Rust and the
/// TypeScript agree, not that the rule is right).
fn file(about: &str, observed: &str, specified: &str, body: Value) -> Value {
    json!({
        "about": about,
        "observed": observed,
        "specified": specified,
        "writtenBy": "tests-svm/tests/golden.rs (cargo test --test golden); do not edit by hand",
        "body": body,
    })
}

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../client/golden")
}

/// Compares `value` with the stored file `name`: writes it when missing (or when
/// GOLDEN_REFRESH=1), else returns an error naming the first line that differs.
fn check_or_write(name: &str, value: &Value) -> Result<&'static str, String> {
    let text = serde_json::to_string_pretty(value).expect("json") + "\n";
    let dir = golden_dir();
    let path = dir.join(name);
    let refresh = std::env::var("GOLDEN_REFRESH").map(|v| v == "1").unwrap_or(false);
    let write = |what: &'static str| -> Result<&'static str, String> {
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        std::fs::write(&path, &text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(what)
    };
    match std::fs::read_to_string(&path) {
        Ok(_) if refresh => write("refreshed (GOLDEN_REFRESH=1)"),
        Ok(stored) => {
            let stored = stored.replace("\r\n", "\n");
            if stored == text {
                return Ok("unchanged");
            }
            let line = stored
                .lines()
                .zip(text.lines())
                .position(|(x, y)| x != y)
                .unwrap_or_else(|| stored.lines().count().min(text.lines().count()));
            Err(format!(
                "{name} differs from what this run produces, first at line {}:\n  stored: {}\n  now:    {}",
                line + 1,
                stored.lines().nth(line).unwrap_or("<end of file>"),
                text.lines().nth(line).unwrap_or("<end of file>")
            ))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => write("written (was missing)"),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

#[test]
fn golden_vectors() {
    let mut g = Golden::default();
    scenario_yes(&mut g);
    scenario_no(&mut g);
    scenario_halt(&mut g);
    scenario_quotes(&mut g);
    scenario_initialize(&mut g);
    scenario_raydium(&mut g);
    scenario_shapes(&mut g);
    scenario_limit_change(&mut g);

    let files = [
        (
            "constants.json",
            file(
                "constants, discriminators and program ids of both programs (default build)",
                "the program ids are the ones the sandbox loaded and ran; every discriminator is one that an accepted \
                 transaction or a decoded account of this run used",
                "the numbers under graduationMarkets and launchpad are restated from the programs' constants (the gm \
                 test module and the launchpad's kit), not read out of the binaries (outcomeSeconds is the limit of a \
                 token created at or after oldLimitBefore, oldOutcomeSeconds the limit of one created before it); clientRules are the client's own \
                 rules (DESIGN.md 4.1), restated from gradmarket.ts",
                constants_json(),
            ),
        ),
        (
            "addresses.json",
            file(
                "every derived account of both programs for fixed mints and wallets",
                "for the launched mints these are the accounts the accepted transactions of this run used",
                "every address is derived with the kits' own functions; the rows 'unlaunched 1' to 'unlaunched 4', and \
                 wallets' accounts that no transaction touched, are derivation only",
                addresses_json(&g),
            ),
        ),
        (
            "instructions.json",
            file(
                "instructions as the kits build them, each recorded after the sandbox accepted it",
                "every row: built by the launchpad's kit or by the gm test module and recorded only after the sandbox \
                 accepted the transaction that carried it (the default build's ids only; the devnet builders are the same \
                 code with other ids, checked in client/test against the known devnet addresses)",
                "nothing besides 'inputs', which are what the builder was given",
                json!(g.instructions),
            ),
        ),
        (
            "accounts.json",
            file(
                "raw accounts from the sandbox with their decoded values",
                "address, owner, lamports, data and 'decoded' of every row: read from the sandbox",
                "'derived': a curve's exitLoss (the formula of DESIGN.md 2.10; its 'back' never comes from a real pool \
                 sale), a market's yesShareBps, and the config's tradingPaused and graduationsOnHold (the kit's reading of \
                 the settings)",
                json!(g.accounts),
            ),
        ),
        (
            "quotes.json",
            file(
                "purchases and sales the launchpad really made, slippage limits and budgets",
                "buys and sells: 'result' is what the launchpad really did with those reserves (tokens, SOL, fee, \
                 reserves after) or the refusal it really gave, and refusedMinTokensOut / refusedMinSolOut (one unit \
                 above the quote) were really refused; buyRest: the launchpad really sold exactly the rest for 'total' \
                 when sent 'budget'",
                "minTokensOut and minSolOut (the slippage rule of DESIGN.md 4.1), exitLossBefore (DESIGN.md 2.10) and \
                 the whole 'slippage' table, its refusals above 1,000 basis points included: restated from gradmarket.ts; \
                 the sandbox never judged how minOut rounds",
                json!({ "buys": g.buys, "sells": g.sells, "buyRest": g.buy_rest, "slippage": slippage_table() }),
            ),
        ),
        (
            "market_rules.json",
            file(
                "what this program did with bet, observe and settle for given accounts; claims; predicted payouts",
                "every 'result' of bet, observe and settle for the accounts in 'state', every claim's 'paid', and each \
                 prediction's 'observedClaim'",
                "roomLeft (the caps of DESIGN.md 2.6, computed from the accounts) and each prediction's payoutIfWins (the \
                 payout table, computed before the bet and then checked against the observed claim)",
                json!({
                    "betChecks": g.bet_checks,
                    "observeChecks": g.observe_checks,
                    "settleChecks": g.settle_checks,
                    "claims": g.claims,
                    "predictions": g.predictions,
                }),
            ),
        ),
        (
            "raydium.json",
            file(
                "sales of tokens into a real Raydium CPMM pool after a real migrate, built as the launchpad's kit builds \
                 them (client/lib/raydium.ts must reproduce them)",
                "the accounts before each sale, the instructions the sandbox accepted, receivedLamports (the SOL the \
                 seller really received), refusedMinimumAmountOut (one lamport above the quote, really refused with \
                 Raydium's 6005), compute units and sizes",
                "quotedLamports and tradeFee are Raydium's formula as the launchpad's kit restates it (checked here to \
                 equal receivedLamports); minimumAmountOut is the 1% slippage rule",
                json!({ "sales": g.pool_sales }),
            ),
        ),
        (
            "shapes.json",
            file(
                "the scripts' multi-instruction transactions, run in the sandbox: create_token + 0.05 SOL on each side, \
                 buy what is left + settle, migrate",
                "computeUnits, transactionBytes, networkFee, lamportsSpent, the instructions accepted, the accounts each \
                 buy-out was planned from, and what the first launch created (launchAccounts) at the sandbox's rent \
                 (rentSysvar)",
                "computeUnitLimit is what was asked for; scriptsLimits are the limits client/lib/demo-plan.ts uses, \
                 chosen from these measurements with a margin and sent once each here",
                json!({
                    "rentSysvar": g.rent_sysvar,
                    "launchAccounts": g.launch_accounts,
                    "scriptsLimits": { "launch": SCRIPTS_LAUNCH_LIMIT, "buyOut": SCRIPTS_BUY_OUT_LIMIT, "migrate": 400_000 },
                    "launches": g.launches,
                    "buyOuts": g.buy_outs,
                    "migrations": g.migrations,
                }),
            ),
        ),
    ];

    let most = |rows: &[Value]| rows.iter().map(|r| r["computeUnits"].as_u64().unwrap()).max().unwrap_or(0);
    let biggest = |rows: &[Value]| rows.iter().map(|r| r["transactionBytes"].as_u64().unwrap()).max().unwrap_or(0);
    println!(
        "golden: {} instruction vectors, {} accounts, {} buys, {} sells, {} buy-the-rest, {} bet / {} observe / {} settle checks, {} claims, {} predictions, {} pool sales",
        g.instructions.len(),
        g.accounts.len(),
        g.buys.len(),
        g.sells.len(),
        g.buy_rest.len(),
        g.bet_checks.len(),
        g.observe_checks.len(),
        g.settle_checks.len(),
        g.claims.len(),
        g.predictions.len(),
        g.pool_sales.len()
    );
    println!(
        "golden: shapes: launch (create_token + two bets) at most {} compute units, {} bytes ({} samples); buy-out (buy what is left + settle) at most {} compute units, {} bytes ({} samples); migrate at most {} compute units; pool sale at most {} compute units, {} bytes",
        most(&g.launches),
        biggest(&g.launches),
        g.launches.len(),
        most(&g.buy_outs),
        biggest(&g.buy_outs),
        g.buy_outs.len(),
        most(&g.migrations),
        most(&g.pool_sales),
        biggest(&g.pool_sales)
    );
    for row in g.launches.iter().chain(&g.buy_outs).chain(&g.migrations).chain(&g.pool_sales) {
        println!("  {}: {} compute units, {} bytes", row["label"].as_str().unwrap(), row["computeUnits"], row["transactionBytes"]);
    }
    for row in &g.pool_sales {
        println!("  {}: quoted {} lamports, received {}", row["label"].as_str().unwrap(), row["quotedLamports"].as_str().unwrap(), row["receivedLamports"].as_str().unwrap());
    }
    let mut problems = Vec::new();
    for (name, value) in &files {
        match check_or_write(name, value) {
            Ok(status) => println!("golden: {name}: {status}"),
            Err(e) => problems.push(e),
        }
    }
    assert!(
        problems.is_empty(),
        "stored golden vectors differ (refresh on purpose with GOLDEN_REFRESH=1):\n{}",
        problems.join("\n")
    );
}
