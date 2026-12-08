//! rv_client: an independent review of client/gradmarket.ts against the Rust and the sandbox.
//!
//! - `rv_rust_vectors` computes corner cases with the launchpad's own curve.rs and this
//!   program's own payout.rs (both compiled by path, unchanged) and writes them to
//!   target/scratch/rv_client/rust_vectors.json. client/test/rv_gradmarket.test.ts requires
//!   gradmarket.ts to give the same numbers, or the same error, for every one. The corners
//!   are found by searching the Rust functions themselves: the smallest budget that buys
//!   anything, the smallest budget that buys the rest, the smallest sale that pays a
//!   lamport, and the numbers around each, at fees 0 to 2% and above.
//! - `rv_accepted_bets_run_as_one_bet` reads target/scratch/rv_client/accepted_bets.json,
//!   written by client/test/rv_gradmarket.test.ts: bet transactions in many shapes that
//!   checkBetTransaction accepted. Each is parsed here, re-encoded with the runtime's own
//!   message type (it must give the same bytes), given a fresh blockhash, signed with its
//!   throwaway key and sent. Each must move exactly one bet of the expected side and amount
//!   and cost the bettor no more than the stake, the rents and a network fee within the
//!   checker's ceiling. Since the fix of review finding client:R1 the checker refuses a
//!   compute-unit limit below 100,000, so every accepted transaction must run; a file
//!   written before that fix (it has no `checkerFloor`) is refused as stale.
//! - `rv_priority_fee_model`: the network fee the sandbox charges for a bet with a compute
//!   unit price, with and without a unit limit, is never above what checkBetTransaction
//!   counts for it.
//! - `rv_the_floor_of_100_000_units_fits_the_heaviest_bet`: the heaviest bet (the first bet
//!   on a market address that already holds SOL, so both accounts are created) runs within
//!   a limit of exactly 100,000 units, with room to spare.
//!
//! Order: `cargo test --test rv_client`, then `npm test` in client/ (it runs
//! test/rv_gradmarket.test.ts), then `cargo test --test rv_client` again. The second test
//! skips, saying so, while its input file does not exist yet.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;
#[allow(dead_code)]
#[path = "../../programs/graduation_markets/src/payout.rs"]
mod payout;

use common::*;
use dumfun::curve;
use gm::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;

const FEES: [u16; 11] = [0, 1, 2, 99, 100, 101, 137, 199, 200, 201, 65_535];
const BASE_FEE: u64 = 5_000;
/// checkBetTransaction's default ceiling on the priority fee.
const CHECKER_MAX_PRIORITY_FEE: u64 = 100_000;
/// checkBetTransaction's floor on a bet's compute-unit limit (gradmarket.ts MIN_COMPUTE_UNIT_LIMIT).
const CHECKER_MIN_UNIT_LIMIT: u32 = 100_000;
const COMPUTE_BUDGET: Address = Address::from_str_const("ComputeBudget111111111111111111111111111111");

fn scratch_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/scratch/rv_client");
    std::fs::create_dir_all(&dir).expect("create the scratch folder");
    dir
}

fn s(v: u64) -> Value {
    Value::String(v.to_string())
}

/// xorshift64*: fixed seed, so every run writes the same vectors.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// A number of random bit length: small and large values alike.
    fn wide(&mut self) -> u64 {
        let bits = self.next() % 65;
        match bits {
            0 => 0,
            64 => self.next(),
            b => self.next() & ((1u64 << b) - 1),
        }
    }
    fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}

// ---------------------------------------------------------------------------------------
// Curve and payout corners, computed by the Rust itself
// ---------------------------------------------------------------------------------------

fn reserves_json(r: curve::Reserves) -> Value {
    json!({ "realSol": s(r.real_sol), "realToken": s(r.real_token) })
}

fn buy_vector(r: curve::Reserves, sol_in: u64, fee: u16) -> Value {
    let out = match curve::quote_buy(r, sol_in, fee) {
        Ok(q) => json!({
            "tokensOut": s(q.tokens_out), "solToCurve": s(q.sol_to_curve), "fee": s(q.fee),
            "completes": q.completes, "after": reserves_json(q.reserves_after),
        }),
        Err(e) => json!({ "error": format!("{e:?}") }),
    };
    json!({ "fn": "buy", "reserves": reserves_json(r), "amount": s(sol_in), "feeBps": fee, "out": out })
}

fn sell_vector(r: curve::Reserves, tokens_in: u64, fee: u16) -> Value {
    let out = match curve::quote_sell(r, tokens_in, fee) {
        Ok(q) => json!({
            "solFromCurve": s(q.sol_from_curve), "fee": s(q.fee), "solToSeller": s(q.sol_to_seller),
            "after": reserves_json(q.reserves_after),
        }),
        Err(e) => json!({ "error": format!("{e:?}") }),
    };
    json!({ "fn": "sell", "reserves": reserves_json(r), "amount": s(tokens_in), "feeBps": fee, "out": out })
}

/// The smallest x in [lo, hi] with `p(x)`, for a `p` that is false below some point and
/// true from there on; None if `p(hi)` is false.
fn first_true(lo: u64, hi: u64, p: impl Fn(u64) -> bool) -> Option<u64> {
    if !p(hi) {
        return None;
    }
    let (mut lo, mut hi) = (lo, hi);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if p(mid) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    Some(lo)
}

fn around(x: u64, width: u64) -> Vec<u64> {
    (x.saturating_sub(width)..=x.saturating_add(width)).collect()
}

/// The curve after purchases at a fee of 0 that leave as few tokens as possible, but at
/// least `target`.
fn buy_down_to(r: curve::Reserves, target: u64) -> curve::Reserves {
    let left = |x: u64| curve::quote_buy(r, x, 0).map(|q| q.reserves_after.real_token);
    // The largest budget that still leaves at least `target`: the first that leaves less,
    // minus one.
    let first_below = first_true(1, 200 * SOL, |x| matches!(left(x), Ok(t) if t < target))
        .expect("200 SOL buys the whole curve");
    let x = first_below - 1;
    curve::quote_buy(r, x, 0).map(|q| q.reserves_after).unwrap_or(r)
}

fn curve_states() -> Vec<(String, curve::Reserves)> {
    let init = curve::Reserves::initial();
    let mut out = vec![("new".to_string(), init)];
    let mut r = init;
    for (i, (budget, fee)) in [(1u64, 0u16), (999, 137), (1_000_000_007, 137), (3 * SOL + 1, 200), (7 * SOL + 333, 1)].into_iter().enumerate() {
        r = curve::quote_buy(r, budget, fee).expect("purchase").reserves_after;
        out.push((format!("after purchase {i}"), r));
    }
    // A sale of an odd size from there, so the reserves carry the rounding of a sale.
    r = curve::quote_sell(r, 123_456_789_012, 100).expect("sale").reserves_after;
    out.push(("after a sale".into(), r));
    for target in [MIN_TOKENS_LEFT + 1, MIN_TOKENS_LEFT, MIN_TOKENS_LEFT - 1, 100_000_000_000_000, 1_000_000, 1_000, 2, 1] {
        out.push((format!("bought down to at least {target}"), buy_down_to(init, target)));
    }
    // States no purchase reaches: the decoders accept them, so the arithmetic must not
    // differ on them either.
    let vsol = curve::VIRTUAL_SOL_OFFSET;
    out.push(("sold out".into(), curve::Reserves { real_sol: 85_005_359_057, real_token: 0 }));
    out.push(("zero, zero".into(), curve::Reserves { real_sol: 0, real_token: 0 }));
    out.push(("no SOL, one token".into(), curve::Reserves { real_sol: 0, real_token: 1 }));
    out.push(("one lamport, full curve".into(), curve::Reserves { real_sol: 1, real_token: dumfun::CURVE_SUPPLY }));
    out.push(("SOL just fits".into(), curve::Reserves { real_sol: u64::MAX - vsol, real_token: 5 }));
    out.push(("SOL overflows".into(), curve::Reserves { real_sol: u64::MAX - vsol + 1, real_token: 5 }));
    out.push(("tokens above the supply".into(), curve::Reserves { real_sol: 0, real_token: dumfun::CURVE_SUPPLY + 1 }));
    out.push(("little SOL, half the tokens".into(), curve::Reserves { real_sol: 1_000, real_token: MIN_TOKENS_LEFT }));
    out
}

fn curve_vectors(rng: &mut Rng) -> Vec<Value> {
    let mut out = Vec::new();
    for (_label, r) in curve_states() {
        for fee in FEES {
            // Purchases.
            let mut budgets: Vec<u64> = vec![
                0, 1, 2, 3, 49, 50, 51, 99, 100, 101, 102, 199, 200, 201, 10_000, 1_000_000, SOL,
                30 * SOL, 85 * SOL, 86 * SOL, 1_000 * SOL, u64::MAX - 1, u64::MAX,
            ];
            if fee <= 200 {
                if let Some(b) = first_true(1, u64::MAX, |x| curve::quote_buy(r, x, fee).is_ok()) {
                    budgets.extend(around(b, 3));
                }
                if let Some(b) = first_true(1, u64::MAX, |x| matches!(curve::quote_buy(r, x, fee), Ok(q) if q.completes)) {
                    budgets.extend(around(b, 3));
                }
                if let Ok((vs, vt)) = curve::virtual_reserves(r) {
                    let left = r.real_token as u128;
                    if left > 0 && (vt as u128) > left {
                        let cost = (left * vs as u128).div_ceil(vt as u128 - left);
                        let fee_on = (cost * fee as u128).div_ceil((10_000 - fee as u128).max(1));
                        if let Ok(total) = u64::try_from(cost + fee_on) {
                            budgets.extend(around(total, 2));
                            budgets.extend(around(total.saturating_add(10_000_000), 1));
                        }
                    }
                }
            }
            let random = if fee <= 200 { 25 } else { 3 };
            for _ in 0..random {
                budgets.push(rng.wide());
            }
            budgets.sort_unstable();
            budgets.dedup();
            for b in budgets {
                out.push(buy_vector(r, b, fee));
            }

            // Sales.
            let max_in = dumfun::CURVE_SUPPLY.saturating_sub(r.real_token);
            let mut sales: Vec<u64> = vec![0, 1, 2, 3, 10, 1_000, 1_000_000, 1_000_000_000, 1_000_000_000_000];
            sales.extend(around(max_in, 2));
            sales.push(u64::MAX);
            if fee <= 200 && max_in > 0 {
                if let Some(t) = first_true(1, max_in, |x| {
                    !matches!(curve::quote_sell(r, x, fee), Err(curve::CurveError::AmountTooSmall))
                }) {
                    sales.extend(around(t, 3));
                }
            }
            for _ in 0..random {
                sales.push(rng.below(max_in.saturating_add(3)));
                sales.push(rng.wide());
            }
            sales.sort_unstable();
            sales.dedup();
            for t in sales {
                out.push(sell_vector(r, t, fee));
            }
        }
    }
    out
}

fn payout_vectors(rng: &mut Rng) -> Vec<Value> {
    let vals: [u64; 15] = [
        0, 1, 2, 3, 7, MIN_BET, MIN_BET + 1, WALLET_SIDE_CAP, SIDE_CAP - 1, SIDE_CAP, 1 << 32,
        (1 << 63) - 1, 1 << 63, u64::MAX - 1, u64::MAX,
    ];
    let pick = |rng: &mut Rng| -> u64 {
        if rng.below(2) == 0 {
            vals[rng.below(vals.len() as u64) as usize]
        } else {
            rng.wide()
        }
    };
    let mut out = Vec::new();
    for &stake in &vals {
        for &winning in &vals {
            for &losing in &vals {
                let r = payout::winner_payout(stake, winning, losing);
                out.push(json!({
                    "fn": "winner", "stake": s(stake), "winningPool": s(winning), "losingPool": s(losing),
                    "out": match r { Ok(v) => json!({ "value": s(v) }), Err(e) => json!({ "error": format!("{e:?}") }) },
                }));
            }
        }
    }
    for _ in 0..4_000 {
        let state = rng.below(7) as u8;
        let (ya, na, yp, np) = (pick(rng), pick(rng), pick(rng), pick(rng));
        // Half of them consistent (stakes within their pools).
        let (ya, na) = if rng.below(2) == 0 { (ya % yp.saturating_add(1), na % np.saturating_add(1)) } else { (ya, na) };
        let r = payout::claim_amount(state, ya, na, yp, np);
        out.push(json!({
            "fn": "claim", "state": state, "yesAmount": s(ya), "noAmount": s(na), "yesPool": s(yp), "noPool": s(np),
            "out": match r { Ok(v) => json!({ "value": s(v) }), Err(e) => json!({ "error": format!("{e:?}") }) },
        }));
    }
    out
}

#[test]
fn rv_rust_vectors() {
    let mut rng = Rng(0x5eed_1234_abcd_0001);
    let curve = curve_vectors(&mut rng);
    let payouts = payout_vectors(&mut rng);
    let (buys, sells) = (
        curve.iter().filter(|v| v["fn"] == "buy").count(),
        curve.iter().filter(|v| v["fn"] == "sell").count(),
    );
    let completing = curve.iter().filter(|v| v["out"]["completes"] == true).count();
    let errors = curve.iter().filter(|v| v["out"].get("error").is_some()).count();
    let body = json!({
        "about": "corner cases computed by the launchpad's curve.rs and graduation_markets' payout.rs (tests-svm/tests/rv_client.rs)",
        "curve": curve,
        "payouts": payouts,
    });
    let path = scratch_dir().join("rust_vectors.json");
    std::fs::write(&path, serde_json::to_string(&body).unwrap()).expect("write the vectors");
    println!(
        "rv_rust_vectors: {buys} purchases ({completing} completing), {sells} sales, {errors} refusals, {} payouts -> {}",
        body["payouts"].as_array().unwrap().len(),
        path.display()
    );
    assert!(buys > 5_000 && sells > 5_000 && completing > 500 && errors > 1_000);
}

// ---------------------------------------------------------------------------------------
// The transactions checkBetTransaction accepted, sent for real
// ---------------------------------------------------------------------------------------

fn hex_seed(text: &str) -> [u8; 32] {
    assert_eq!(text.len(), 64, "a seed is 32 bytes of hex");
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

fn base64_decode(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).expect("base64")
}

/// compact-u16 as the runtime reads it (at most 3 bytes).
fn short_vec(bytes: &[u8], at: &mut usize) -> usize {
    let mut value = 0usize;
    for size in 0..3 {
        let b = bytes[*at] as usize;
        *at += 1;
        value |= (b & 0x7f) << (7 * size);
        if b & 0x80 == 0 {
            return value;
        }
    }
    panic!("compact-u16 longer than 3 bytes");
}

/// A legacy transaction's message, parsed field by field into the runtime's own type.
/// Returns the message and the bytes it was read from.
fn parse_legacy(bytes: &[u8]) -> (solana_message::Message, Vec<u8>) {
    use solana_message::compiled_instruction::CompiledInstruction;
    let mut at = 0usize;
    let signatures = short_vec(bytes, &mut at);
    at += 64 * signatures;
    let message_start = at;
    let header = solana_message::MessageHeader {
        num_required_signatures: bytes[at],
        num_readonly_signed_accounts: bytes[at + 1],
        num_readonly_unsigned_accounts: bytes[at + 2],
    };
    at += 3;
    let key_count = short_vec(bytes, &mut at);
    let mut account_keys = Vec::new();
    for _ in 0..key_count {
        let key: [u8; 32] = bytes[at..at + 32].try_into().unwrap();
        account_keys.push(Address::new_from_array(key));
        at += 32;
    }
    let blockhash: [u8; 32] = bytes[at..at + 32].try_into().unwrap();
    at += 32;
    let ix_count = short_vec(bytes, &mut at);
    let mut instructions = Vec::new();
    for _ in 0..ix_count {
        let program_id_index = bytes[at];
        at += 1;
        let n = short_vec(bytes, &mut at);
        let accounts = bytes[at..at + n].to_vec();
        at += n;
        let d = short_vec(bytes, &mut at);
        let data = bytes[at..at + d].to_vec();
        at += d;
        instructions.push(CompiledInstruction { program_id_index, accounts, data });
    }
    assert_eq!(at, bytes.len(), "trailing bytes");
    let message = solana_message::Message {
        header,
        account_keys,
        recent_blockhash: solana_message::Hash::new_from_array(blockhash),
        instructions,
    };
    (message, bytes[message_start..].to_vec())
}

fn market_and_position_costs(env: &Env, mint: &Address, bettor: &Address) -> (u64, u64) {
    let market_addr = market_address(mint);
    let position_addr = position_address(&market_addr, bettor);
    let market_held = balance(env, &market_addr);
    let position_held = balance(env, &position_addr);
    let market_cost = if try_market(env, mint).is_none() {
        market_held.max(rent_for(env, MARKET_SIZE)).max(MARKET_RESERVE) - market_held
    } else {
        0
    };
    let position_cost = if try_position(env, mint, bettor).is_none() {
        position_held.max(rent_for(env, POSITION_SIZE)) - position_held
    } else {
        0
    };
    (market_cost, position_cost)
}

#[test]
fn rv_accepted_bets_run_as_one_bet() {
    let path = scratch_dir().join("accepted_bets.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        println!("SKIPPED rv_accepted_bets_run_as_one_bet: {} does not exist yet; run npm test in client/ first", path.display());
        return;
    };
    let input: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(input["cluster"], "default", "the sandbox runs the default builds");
    assert_eq!(
        input["checkerFloor"].as_u64(),
        Some(CHECKER_MIN_UNIT_LIMIT as u64),
        "{} was written by a checker without the 100,000-unit floor (review finding client:R1): stale; run npm test in client/ again",
        path.display()
    );
    let cases = input["cases"].as_array().expect("cases");
    assert!(!cases.is_empty());

    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let mut mints: HashMap<String, Address> = HashMap::new();
    let gm_id = env.program_id;
    let mut shapes = 0;
    let mut most_units = 0u64;
    for case in cases {
        let label = case["label"].as_str().unwrap();
        let mint_seed = case["mintSeed"].as_str().unwrap().to_string();
        let mint = *mints.entry(mint_seed.clone()).or_insert_with(|| {
            let mint_kp = Keypair::new_from_array(hex_seed(&mint_seed));
            send(&mut env, &ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None), &creator, &[&mint_kp])
                .unwrap_or_else(|e| panic!("create_token with the fixed mint failed:\n{e:?}"));
            mint_kp.pubkey()
        });
        assert_eq!(mint.to_string(), case["mint"].as_str().unwrap(), "{label}: the mint seed gives the mint");
        let bettor = Keypair::new_from_array(hex_seed(case["walletSeed"].as_str().unwrap()));
        assert_eq!(bettor.pubkey().to_string(), case["wallet"].as_str().unwrap(), "{label}: the wallet seed gives the wallet");
        if balance(&env, &bettor.pubkey()) == 0 {
            airdrop(&mut env.svm, &bettor.pubkey(), SOL).expect("fund the bettor");
        }
        let side = case["side"].as_u64().unwrap() as u8;
        let amount: u64 = case["amount"].as_str().unwrap().parse().unwrap();

        let bytes = base64_decode(case["base64"].as_str().unwrap());
        let (mut message, message_bytes) = parse_legacy(&bytes);
        // The runtime's message type writes back exactly the bytes the checker accepted.
        assert_eq!(message.serialize(), message_bytes, "{label}: the runtime encodes the parsed message to the same bytes");
        // Every unit limit the checker accepted is at least the floor.
        for ix in &message.instructions {
            if message.account_keys[ix.program_id_index as usize] == COMPUTE_BUDGET && ix.data.first() == Some(&2) {
                let limit = u32::from_le_bytes(ix.data[1..5].try_into().unwrap());
                assert!(limit >= CHECKER_MIN_UNIT_LIMIT, "{label}: the checker accepted a unit limit of {limit}");
            }
        }

        let (market_cost, position_cost) = market_and_position_costs(&env, &mint, &bettor.pubkey());
        let before = try_market(&env, &mint).map(|m| (m.yes_pool, m.no_pool)).unwrap_or((0, 0));
        let held = balance(&env, &bettor.pubkey());

        let blockhash = env.svm.latest_blockhash();
        message.recent_blockhash = blockhash;
        let mut tx = solana_transaction::Transaction::new_unsigned(message);
        tx.try_sign(&[&bettor], blockhash).unwrap_or_else(|e| panic!("{label}: cannot sign: {e}"));
        let result = env.svm.send_transaction(tx);
        env.svm.expire_blockhash();
        // Before the fix of client:R1 the checker accepted a limit of 1 unit, and such a bet
        // failed on chain after its fee was paid. Now every accepted transaction must run.
        let ok = TxOk::from(result.unwrap_or_else(|e| panic!("{label}: an accepted bet transaction failed:\n{:?}", TxErr::from(e))));

        let top_level_gm = ok.logs.iter().filter(|l| **l == format!("Program {gm_id} invoke [1]")).count();
        assert_eq!(top_level_gm, 1, "{label}: exactly one top-level call of graduation_markets");
        let after = market(&env, &mint);
        let (dy, dn) = if side == YES { (amount, 0) } else { (0, amount) };
        assert_eq!((after.yes_pool, after.no_pool), (before.0 + dy, before.1 + dn), "{label}: one bet of that side and amount");
        let p = position(&env, &mint, &bettor.pubkey());
        assert_eq!((p.yes_amount, p.no_amount), (dy, dn), "{label}: the position holds that one bet");
        assert_eq!(
            held - balance(&env, &bettor.pubkey()),
            amount + market_cost + position_cost + ok.fee,
            "{label}: the bettor paid the stake, the rents and the network fee, nothing else"
        );
        assert!(ok.fee <= BASE_FEE + CHECKER_MAX_PRIORITY_FEE, "{label}: network fee {} above the checker's ceiling", ok.fee);
        let events = dumfun::log_events(&ok);
        assert_eq!(events.len(), 1, "{label}: one event");
        assert_eq!(&events[0][..8], &anchor_event_discriminator("BetPlaced")[..], "{label}: BetPlaced");
        shapes += 1;
        most_units = most_units.max(ok.compute_units);
    }
    println!("rv_accepted_bets_run_as_one_bet: {shapes} accepted transactions, each exactly one bet; the most compute units one used: {most_units}");
}

// ---------------------------------------------------------------------------------------
// The priority fee the runtime charges, against the checker's count
// ---------------------------------------------------------------------------------------

fn ix_unit_price(micro_lamports: u64) -> Instruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction { program_id: COMPUTE_BUDGET, accounts: vec![], data }
}

/// What checkBetTransaction counts: price x (the unit limit, or 1,400,000 without one),
/// rounded up to whole lamports.
fn checker_count(price: u64, limit: Option<u32>) -> u64 {
    let units = limit.unwrap_or(1_400_000) as u128;
    ((price as u128 * units).div_ceil(1_000_000)) as u64
}

#[test]
fn rv_priority_fee_model() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launched = create_token(&mut env, &creator, None);
    let mint = launched.mint;
    let cases: [(u64, Option<u32>); 6] = [
        (0, None),
        (1, None),
        (333_333, None),
        (500_000, None),
        (1_000_000, Some(100_000)),
        (71_428_571, Some(1_400_000)),
    ];
    for (price, limit) in cases {
        let bettor = wallet(&mut env, SOL);
        let mut ixs = Vec::new();
        if let Some(l) = limit {
            ixs.push(ix_compute_unit_limit(l));
        }
        ixs.push(ix_unit_price(price));
        ixs.push(ix_bet(&bettor.pubkey(), &mint, YES, MIN_BET));
        let ok = send(&mut env, &ixs, &bettor, &[]).unwrap_or_else(|e| panic!("bet with price {price}: {e:?}"));
        let priority = ok.fee - BASE_FEE;
        let runtime_units = limit.map(|l| l as u128).unwrap_or(200_000);
        let expected = ((price as u128 * runtime_units).div_ceil(1_000_000)) as u64;
        println!(
            "price {price} micro-lamports/CU, limit {limit:?}: sandbox fee {} (priority {priority}; formula with the runtime's units {expected}; checker counts {})",
            ok.fee,
            checker_count(price, limit)
        );
        assert!(priority <= checker_count(price, limit), "the checker counts at least what the runtime charges");
    }
}

// ---------------------------------------------------------------------------------------
// The checker's floor of 100,000 compute units, against the heaviest bet
// ---------------------------------------------------------------------------------------

/// The heaviest bet there is: the first bet on a market whose address (and whose position
/// address) already holds SOL, so the program creates both accounts by allocate and assign
/// after a top-up. Sent with a limit of exactly 100,000 units on 48 tokens with fixed-seed
/// mints and bettors (the use varies with the bump searches of each address): every one
/// runs, using less than half of the floor (1 December 2026: at most 39,051 units, so the
/// floor is about 2.6 times the heaviest bet measured; an honest bet would need some forty
/// extra bump tries of about 1,500 units each to reach it).
#[test]
fn rv_the_floor_of_100_000_units_fits_the_heaviest_bet() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let mut most = 0u64;
    for n in 0..48u32 {
        let mint_kp = Keypair::new_from_array(sha2_seed(&format!("rv_client floor: mint {n}")));
        send(&mut env, &ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None), &creator, &[&mint_kp])
            .unwrap_or_else(|e| panic!("create_token {n}:\n{e:?}"));
        let mint = mint_kp.pubkey();
        let bettor = Keypair::new_from_array(sha2_seed(&format!("rv_client floor: bettor {n}")));
        airdrop(&mut env.svm, &bettor.pubkey(), SOL).expect("fund the bettor");
        let market_addr = market_address(&mint);
        let position_addr = position_address(&market_addr, &bettor.pubkey());
        // Above an empty account's rent minimum (650,240 at 5,080 per byte), below each
        // account's own rent: the program tops both up, then allocates and assigns them.
        let gifts = [ix_transfer_sol(&creator.pubkey(), &market_addr, 1_000_000), ix_transfer_sol(&creator.pubkey(), &position_addr, 700_000)];
        send(&mut env, &gifts, &creator, &[]).expect("SOL to the market and position addresses");
        let side = if n % 2 == 0 { YES } else { NO };
        let ok = send(&mut env, &[ix_compute_unit_limit(CHECKER_MIN_UNIT_LIMIT), ix_bet(&bettor.pubkey(), &mint, side, MIN_BET)], &bettor, &[])
            .unwrap_or_else(|e| panic!("token {n}: the heaviest bet does not fit in 100,000 units:\n{e:?}"));
        assert!(try_market(&env, &mint).is_some() && try_position(&env, &mint, &bettor.pubkey()).is_some());
        most = most.max(ok.compute_units);
    }
    println!("rv_the_floor_of_100_000_units_fits_the_heaviest_bet: the heaviest bet used at most {most} compute units of the 100,000 floor");
    assert!(most * 2 <= CHECKER_MIN_UNIT_LIMIT as u64, "the floor is less than twice the heaviest bet ({most} units)");
}

/// A 32-byte seed from a label (sha256), for throwaway keys that are the same every run.
fn sha2_seed(label: &str) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(label.as_bytes()).into()
}
