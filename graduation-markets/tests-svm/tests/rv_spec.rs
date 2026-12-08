//! rv_spec (independent review, lens "specification and tests"). Tests the existing
//! suite does not have, each pinned to the sentence of DESIGN.md it checks:
//!
//! 1. the order of the refusals of `bet` (2.6, "Order of checks" and the bet table): for
//!    every pair of neighbouring rows a state that breaks both, and the error of the
//!    earlier row; Anchor's own checks before all of them; the error names of 2.12;
//! 2. the same for `observe`, `settle` and `claim`;
//! 3. the devnet constants of 2.3 (the original files do not read them) and what each
//!    built binary holds, including the three time numbers of the limit (7 days, 24 hours
//!    and the moment of the change), which both builds must share;
//! 4. the devnet binary (the one real users will bet with first) run through a whole
//!    market. It cannot run against the audited launchpad binary, so the launchpad's two
//!    accounts are planted BY HAND at the devnet addresses (copies of genuine accounts made
//!    by real launchpad transactions, re-addressed); the sell-out, the half mark and the
//!    pause are then written into those planted copies. These are fakes and say so. A
//!    second run puts tokens on both sides of the change of the limit (24 hours before 8
//!    December 2026 17:00 UTC, 7 days from then on) and checks each one's deadline;
//! 5. M9 and the lamports of 2.4: every cross-program call of each instruction, decoded;
//! 6. 1.5 / 2.9: the purchase that sells a curve out, `settle` and `claim` in one
//!    transaction;
//! 7. writability (2.6 "Order of checks"): the review found a document error here, which
//!    is corrected: a new market or position passed read-only is refused with the
//!    runtime's PrivilegeEscalation, not with 2000, and DESIGN 2.6 and 2.12 now say so;
//! 8. 2.14: each build refuses to run at the other build's program address.
//!
//! Every test here passes when the program does what DESIGN says (7 since the document was
//! corrected after the review); none of them found a defect in the program. The randomized
//! companion is rv_spec_model.rs. The file `order` extends 1 and 2 from neighbouring rows
//! to every pair of rows.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use solana_account::Account;

const DEVNET_LAUNCHPAD_ID: Address = Address::from_str_const("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");
const DEVNET_LAUNCHPAD_CONFIG: Address = Address::from_str_const("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");
const DEVNET_PROGRAM_ID: Address = Address::from_str_const("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");
const DEFAULT_PROGRAM_ID: Address = Address::from_str_const("GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao");

const STATE_RS: &str = include_str!("../../programs/graduation_markets/src/state.rs");
const LIB_RS: &str = include_str!("../../programs/graduation_markets/src/lib.rs");
const ANCHOR_TOML: &str = include_str!("../../Anchor.toml");

fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// Refused by this program with `code`, and the program's log names it `name` (the names
/// of DESIGN 2.12, or Anchor's own).
fn named(result: TxResult, code: u32, name: &str) -> TxErr {
    let e = gm_fails_with(result, code);
    let log = e.anchor_error().unwrap_or_else(|| panic!("no AnchorError line for {code}:\n{:#?}", e.logs));
    assert_eq!((log.number, log.name.as_str()), (code, name), "error {code} is named as DESIGN 2.12 names it");
    e
}

fn fill_side(env: &mut Env, mint: &Address, side: u8) -> Vec<Keypair> {
    (0..4)
        .map(|_| {
            let w = wallet(env, SOL);
            bet_ok(env, &w, mint, side, WALLET_SIDE_CAP);
            w
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// 1. The order of the refusals of `bet`
// ---------------------------------------------------------------------------------------

/// DESIGN 2.6: "the program's checks run in the order in which this section lists them,
/// and the first one that fails gives the error", after Anchor's own checks (addresses,
/// creation of missing accounts). The suite tests three pairs of rows (settled + sold out,
/// sold out + half, PoolFull + WalletCapReached). Here: every pair of neighbouring rows,
/// Anchor's checks against the first row, and the name of each error in the log.
#[test]
fn rv_bet_refusals_follow_the_order_of_the_table() {
    // Rows 1-4 and Anchor's checks, on a fresh token.
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (other, _) = launch(&mut env);
    let bettor = wallet(&mut env, 10 * SOL);
    let me = bettor.pubkey();
    warp_by(&mut env, 30);
    named(bet(&mut env, &bettor, &mint, 0, 0), 6000, "InvalidSide");
    let wrong_curve = BetAccounts { bonding_curve: curve_address(&other), ..BetAccounts::standard(&me, &mint) };
    named(send(&mut env, &[ix_bet_with(&wrong_curve, YES, 0)], &bettor, &[]), 6001, "BetTooSmall");
    let wrong_both = BetAccounts { launchpad_config: curve_address(&mint), ..wrong_curve };
    named(send(&mut env, &[ix_bet_with(&wrong_both, YES, MIN_BET)], &bettor, &[]), 6002, "InvalidCurve");
    let wrong_config = BetAccounts { launchpad_config: curve_address(&mint), ..BetAccounts::standard(&me, &mint) };
    named(send(&mut env, &[ix_bet_with(&wrong_config, YES, MIN_BET)], &bettor, &[]), 6003, "InvalidConfig");
    // Anchor's address check before row 1.
    let wrong_market = BetAccounts {
        market: market_address(&other),
        position: position_of(&other, &me),
        ..BetAccounts::standard(&me, &mint)
    };
    named(send(&mut env, &[ix_bet_with(&wrong_market, 0, 0)], &bettor, &[]), 2006, "ConstraintSeeds");
    // Anchor creates the missing accounts before row 1: a first bettor who cannot pay for
    // them gets the System program's error 1 even with side 0.
    let poor = wallet(&mut env, 700_000);
    gm_fails_with(bet(&mut env, &poor, &mint, 0, 0), gm_err::SYSTEM_INSUFFICIENT_LAMPORTS);
    assert!(try_market(&env, &mint).is_none());

    // InvalidConfig before MarketNotOpen: a cancelled market (YES only, 6 hours over).
    let (settled, t1) = launch(&mut env);
    bet_ok(&mut env, &bettor, &settled, YES, MIN_BET);
    warp_to(&mut env, t1 + BETTING_SECONDS);
    settle(&mut env, &bettor, &settled).expect("settle");
    assert_eq!(market(&env, &settled).state, STATE_CANCELLED_ONE_SIDED);
    let cfg_wrong = BetAccounts { launchpad_config: curve_address(&settled), ..BetAccounts::standard(&me, &settled) };
    named(send(&mut env, &[ix_bet_with(&cfg_wrong, YES, MIN_BET)], &bettor, &[]), 6003, "InvalidConfig");
    named(bet(&mut env, &bettor, &settled, YES, MIN_BET), 6004, "MarketNotOpen");

    // BettingClosedSoldOut before BettingClosedTime: sold out at hour 1, 6 hours over.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let y = wallet(&mut env, SOL);
    let n = wallet(&mut env, SOL);
    bet_ok(&mut env, &y, &mint, YES, MIN_BET);
    bet_ok(&mut env, &n, &mint, NO, MIN_BET);
    warp_to(&mut env, t0 + 3_600);
    let whale = wallet(&mut env, 200 * SOL);
    sell_out(&mut env, &whale, &mint);
    warp_to(&mut env, t0 + BETTING_SECONDS + 1);
    named(bet(&mut env, &y, &mint, YES, MIN_BET), 6007, "BettingClosedSoldOut");

    // BettingClosedTime before BettingClosedProgress: past half at hour 1, no sell-out, 6
    // hours over; with and without the mark.
    let (mint, t0) = launch(&mut env);
    bet_ok(&mut env, &y, &mint, YES, MIN_BET);
    warp_to(&mut env, t0 + 3_600);
    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    named(bet(&mut env, &n, &mint, NO, MIN_BET), 6005, "BettingClosedTime");
    observe(&mut env, &whale, &mint).expect("observe");
    assert_eq!(market(&env, &mint).half_sold_seen, 1);
    named(bet(&mut env, &n, &mint, NO, MIN_BET), 6005, "BettingClosedTime");

    // BettingClosedProgress before BettingClosedHalted: past half, then a pause.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let y = wallet(&mut env, SOL);
    bet_ok(&mut env, &y, &mint, YES, MIN_BET);
    warp_to(&mut env, t0 + 600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    pause(&mut env);
    assert!(config_fields(&env).shows_halt(t0));
    named(bet(&mut env, &y, &mint, YES, MIN_BET), 6006, "BettingClosedProgress");

    // PoolFull before WalletCapReached, then BettingClosedHalted before PoolFull.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let four = fill_side(&mut env, &mint, YES);
    assert_eq!(market(&env, &mint).yes_pool, SIDE_CAP);
    named(bet(&mut env, &four[0], &mint, YES, MIN_BET), 6009, "PoolFull");
    let fifth = wallet(&mut env, SOL);
    bet_ok(&mut env, &fifth, &mint, NO, WALLET_SIDE_CAP);
    named(bet(&mut env, &fifth, &mint, NO, MIN_BET), 6010, "WalletCapReached");
    warp_to(&mut env, t0 + 600);
    pause(&mut env);
    named(bet(&mut env, &four[0], &mint, YES, MIN_BET), 6008, "BettingClosedHalted");

    // Anchor's rent re-check of an existing position (2005, DESIGN 2.4) comes before row
    // 1: after a rise of the rent price, even side 0 from that wallet gets 2005.
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    bet_ok(&mut env, &x, &mint, YES, MIN_BET);
    set_rent_lamports_per_byte(&mut env.svm, 6_960);
    named(bet(&mut env, &x, &mint, 0, 0), 2005, "ConstraintRentExempt");
}

// ---------------------------------------------------------------------------------------
// 2. The order of the refusals of observe, settle and claim
// ---------------------------------------------------------------------------------------

/// DESIGN 2.6: observe and settle check "the market is open", then the curve, then
/// `created_at`, then the config. claim: Anchor's 3010 and 2006 before `NotSettled`.
#[test]
fn rv_observe_settle_and_claim_refusals_follow_their_order() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let (other, _) = launch(&mut env);
    let y = wallet(&mut env, SOL);
    let n = wallet(&mut env, SOL);
    let crank = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &y, &mint, YES, MIN_BET);
    bet_ok(&mut env, &n, &mint, NO, MIN_BET);

    let both_wrong = MarketAccounts {
        bonding_curve: curve_address(&other),
        launchpad_config: curve_address(&mint),
        ..MarketAccounts::standard(&mint)
    };
    named(send(&mut env, &[ix_observe_with(&both_wrong)], &crank, &[]), 6002, "InvalidCurve");
    named(send(&mut env, &[ix_settle_with(&both_wrong)], &crank, &[]), 6002, "InvalidCurve");
    named(observe(&mut env, &crank, &mint), 6013, "NothingToMark");
    named(settle(&mut env, &crank, &mint), 6011, "TooEarly");

    let mut unsigned = ClaimAccounts::standard(&mint, &y.pubkey());
    unsigned.owner_signs = false;
    named(send(&mut env, &[ix_claim_with(&unsigned)], &crank, &[]), 3010, "AccountNotSigner");
    let swapped = ClaimAccounts { position: position_of(&mint, &y.pubkey()), ..ClaimAccounts::standard(&mint, &n.pubkey()) };
    named(send(&mut env, &[ix_claim_with(&swapped)], &n, &[]), 2006, "ConstraintSeeds");
    named(claim(&mut env, &y, &mint), 6012, "NotSettled");

    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle(&mut env, &crank, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_NO_WON);
    named(send(&mut env, &[ix_observe_with(&both_wrong)], &crank, &[]), 6004, "MarketNotOpen");
    named(send(&mut env, &[ix_settle_with(&both_wrong)], &crank, &[]), 6004, "MarketNotOpen");
}

// ---------------------------------------------------------------------------------------
// 3. The devnet constants of DESIGN 2.3, and the two binaries
// ---------------------------------------------------------------------------------------

/// The devnet build (gm::devnet_program_elf): stops with the build command when the file
/// is missing or was not rebuilt after the last change.
fn devnet_elf() -> Vec<u8> {
    devnet_program_elf()
}

fn count(hay: &[u8], needle: &Address) -> usize {
    hay.windows(32).filter(|w| *w == needle.as_ref()).count()
}

/// The file offsets of the SBF instructions (8 bytes, at 8-byte alignment, not `lddw`)
/// whose 32-bit immediate is `value`; also any `lddw` whose 64-bit immediate is `value`.
fn imm32_offsets(elf: &[u8], value: i64) -> Vec<usize> {
    let imm = (value as i32).to_le_bytes();
    let wide = value.to_le_bytes();
    let mut out = Vec::new();
    let mut off = 0;
    while off + 8 <= elf.len() {
        if elf[off] == 0x18 && off + 16 <= elf.len() && elf[off + 8] == 0 {
            let mut v = [0u8; 8];
            v[..4].copy_from_slice(&elf[off + 4..off + 8]);
            v[4..].copy_from_slice(&elf[off + 12..off + 16]);
            if v == wide {
                out.push(off);
            }
        } else if value == value as i32 as i64 && elf[off + 4..off + 8] == imm {
            out.push(off);
        }
        off += 8;
    }
    out
}

/// DESIGN 2.3 gives the devnet `LAUNCHPAD_ID`, `LAUNCHPAD_CONFIG` and (2.14) program id.
/// The original files do not read them: `smoke` checks only the default build. Here: the
/// devnet `LAUNCHPAD_CONFIG` is the address derived from "config" under the devnet
/// launchpad; the source and Anchor.toml carry the three devnet addresses of 2.3/2.14;
/// the default binary contains its three addresses and none of the devnet ones; the devnet
/// binary in target/deploy-devnet the reverse. The three time numbers of the limit (7 days,
/// 24 hours, the moment of the change) are written once in the source for both builds, and
/// each binary holds each of them once, as the immediate of the same instruction at the
/// same place.
#[test]
fn rv_devnet_constants_and_what_each_binary_contains() {
    assert_eq!(pda(&[b"config"], &DEVNET_LAUNCHPAD_ID).0, DEVNET_LAUNCHPAD_CONFIG);
    assert_eq!(pda(&[b"config"], &LAUNCHPAD_ID).0, LAUNCHPAD_CONFIG);
    let (state_rs, lib_rs, anchor_toml) = (STATE_RS.replace('\r', ""), LIB_RS.replace('\r', ""), ANCHOR_TOML.replace('\r', ""));
    assert!(state_rs.contains("#[cfg(feature = \"devnet\")]\npub const LAUNCHPAD_ID: Pubkey = pubkey!(\"4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG\");"));
    assert!(state_rs.contains("#[cfg(feature = \"devnet\")]\npub const LAUNCHPAD_CONFIG: Pubkey = pubkey!(\"FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr\");"));
    assert!(lib_rs.contains("#[cfg(feature = \"devnet\")]\ndeclare_id!(\"7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ\");"));
    assert!(anchor_toml.contains("[programs.devnet]\ngraduation_markets = \"7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ\""));

    let default = program_elf();
    for (what, id, n) in [
        ("default launchpad", LAUNCHPAD_ID, 1usize),
        ("default config", LAUNCHPAD_CONFIG, 1),
        ("default program id", DEFAULT_PROGRAM_ID, 1),
        ("devnet launchpad", DEVNET_LAUNCHPAD_ID, 0),
        ("devnet config", DEVNET_LAUNCHPAD_CONFIG, 0),
        ("devnet program id", DEVNET_PROGRAM_ID, 0),
    ] {
        assert_eq!(count(default, &id), n, "default binary: {what}");
    }
    let devnet = devnet_elf();
    for (what, id, n) in [
        ("default launchpad", LAUNCHPAD_ID, 0usize),
        ("default config", LAUNCHPAD_CONFIG, 0),
        ("default program id", DEFAULT_PROGRAM_ID, 0),
        ("devnet launchpad", DEVNET_LAUNCHPAD_ID, 1),
        ("devnet config", DEVNET_LAUNCHPAD_CONFIG, 1),
        ("devnet program id", DEVNET_PROGRAM_ID, 1),
    ] {
        assert_eq!(count(&devnet, &id), n, "devnet binary: {what}");
    }
    assert_eq!(devnet.len(), default.len(), "same code, other addresses");

    // The limit: one set of numbers for both builds.
    for line in [
        "\npub const OUTCOME_SECONDS: i64 = 604_800;\n",
        "\npub const OLD_OUTCOME_SECONDS: i64 = 86_400;\n",
        "\npub const OLD_LIMIT_BEFORE: i64 = 1_796_749_200;\n",
    ] {
        assert_eq!(state_rs.matches(line).count(), 1, "state.rs: {}", line.trim());
        let at = state_rs.find(line).unwrap();
        let above = state_rs[..at].lines().last().unwrap_or("");
        assert!(!above.contains("cfg("), "state.rs: {} must hold for both builds", line.trim());
    }
    assert_eq!((OUTCOME_SECONDS, OLD_OUTCOME_SECONDS, OLD_LIMIT_BEFORE), (604_800, 86_400, 1_796_749_200));
    for (what, value) in [("7 days", 604_800i64), ("24 hours", 86_400), ("the change", 1_796_749_200)] {
        let (in_default, in_devnet) = (imm32_offsets(default, value), imm32_offsets(&devnet, value));
        println!("{what} ({value}): default build at {in_default:x?}, devnet build at {in_devnet:x?}");
        assert_eq!(in_default.len(), 1, "default binary: {what} ({value}) as one instruction's immediate");
        assert_eq!(in_devnet, in_default, "devnet binary: {what} ({value}) in the same place as in the default build");
    }
    println!(
        "default {} bytes {}; devnet {} bytes {}",
        default.len(),
        sha256_hex(default),
        devnet.len(),
        sha256_hex(&devnet)
    );
}

// ---------------------------------------------------------------------------------------
// 4. The devnet binary, run (on planted launchpad accounts)
// ---------------------------------------------------------------------------------------

fn dev_curve(mint: &Address) -> (Address, u8) {
    pda(&[b"bonding_curve", mint.as_ref()], &DEVNET_LAUNCHPAD_ID)
}
fn dev_market(mint: &Address) -> Address {
    pda(&[MARKET_SEED, mint.as_ref()], &DEVNET_PROGRAM_ID).0
}
fn dev_position(mint: &Address, owner: &Address) -> Address {
    pda(&[POSITION_SEED, dev_market(mint).as_ref(), owner.as_ref()], &DEVNET_PROGRAM_ID).0
}
fn dev_ix(name: &str, args: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
    let mut data = anchor_ix_discriminator(name).to_vec();
    data.extend_from_slice(args);
    Instruction { program_id: DEVNET_PROGRAM_ID, accounts, data }
}
fn dev_bet(bettor: &Address, mint: &Address, side: u8, amount: u64) -> Instruction {
    let mut args = vec![side];
    args.extend_from_slice(&amount.to_le_bytes());
    dev_ix(
        "bet",
        &args,
        vec![
            AccountMeta::new(*bettor, true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(dev_curve(mint).0, false),
            AccountMeta::new_readonly(DEVNET_LAUNCHPAD_CONFIG, false),
            AccountMeta::new(dev_market(mint), false),
            AccountMeta::new(dev_position(mint, bettor), false),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false),
        ],
    )
}
fn dev_market_ix(name: &str, mint: &Address) -> Instruction {
    dev_ix(
        name,
        &[],
        vec![
            AccountMeta::new(dev_market(mint), false),
            AccountMeta::new_readonly(dev_curve(mint).0, false),
            AccountMeta::new_readonly(DEVNET_LAUNCHPAD_CONFIG, false),
        ],
    )
}
fn dev_claim(mint: &Address, owner: &Address) -> Instruction {
    dev_ix(
        "claim",
        &[],
        vec![
            AccountMeta::new(dev_market(mint), false),
            AccountMeta::new(dev_position(mint, owner), false),
            AccountMeta::new(*owner, true),
        ],
    )
}

/// BY HAND (a fake): an account at `address` owned by `owner`.
fn plant(env: &mut Env, address: Address, owner: Address, data: Vec<u8>) {
    let lamports = rent_for(env, data.len());
    env.svm
        .set_account(address, Account { lamports, data, owner, executable: false, rent_epoch: u64::MAX })
        .unwrap_or_else(|e| panic!("cannot plant {address}: {e}"));
}

/// BY HAND (fakes): the genuine curve of `mint` and the genuine Config, as the real
/// launchpad wrote them, copied to the devnet launchpad's addresses and owner (the curve's
/// bump at 146 set to the canonical bump of its devnet address).
fn plant_devnet_launchpad(env: &mut Env, mint: &Address) {
    let mut d = account_data(&env.svm, &curve_address(mint)).unwrap();
    let (address, bump) = dev_curve(mint);
    d[146] = bump;
    plant(env, address, DEVNET_LAUNCHPAD_ID, d);
    let cfg = account_data(&env.svm, &LAUNCHPAD_CONFIG).unwrap();
    plant(env, DEVNET_LAUNCHPAD_CONFIG, DEVNET_LAUNCHPAD_ID, cfg);
}

fn edit_planted(env: &mut Env, address: &Address, edit: impl FnOnce(&mut Vec<u8>)) {
    let mut a = env.svm.get_account(address).unwrap();
    assert_eq!(a.owner, DEVNET_LAUNCHPAD_ID, "only planted devnet copies are edited");
    edit(&mut a.data);
    env.svm.set_account(*address, a).unwrap();
}

fn dev_send(env: &mut Env, ix: Instruction, payer: &Keypair) -> TxResult {
    send(env, &[ix], payer, &[])
}

fn dev_refused(result: TxResult, code: u32) {
    let e = fails_with(result, code);
    assert_eq!(failing_program(&e), Some(DEVNET_PROGRAM_ID));
}

/// The devnet build is the binary real users bet with first; the original files do not run
/// it. Here it runs
/// a two-sided market to YES and another to "cancelled, launchpad halted" against planted
/// copies of genuine launchpad accounts, with every lamport and field checked; and it
/// refuses the mainnet launchpad's genuine accounts, which the default build accepts.
#[test]
fn rv_devnet_binary_runs_whole_markets_on_planted_launchpad_accounts() {
    let mut env = setup();
    let elf = devnet_elf();
    env.svm.add_program(DEVNET_PROGRAM_ID, &elf).expect("load the devnet build");
    let (mint, t0) = launch(&mut env);
    plant_devnet_launchpad(&mut env, &mint);
    let a = wallet(&mut env, 10 * SOL);
    let b = wallet(&mut env, 10 * SOL);
    let crank = wallet(&mut env, SOL);
    warp_by(&mut env, 30);

    // It reads only the devnet launchpad: the mainnet curve and config are refused.
    let mut ix = dev_bet(&a.pubkey(), &mint, YES, MIN_BET);
    ix.accounts[2].pubkey = curve_address(&mint);
    dev_refused(dev_send(&mut env, ix, &a), 6002);
    let mut ix = dev_bet(&a.pubkey(), &mint, YES, MIN_BET);
    ix.accounts[3].pubkey = LAUNCHPAD_CONFIG;
    dev_refused(dev_send(&mut env, ix, &a), 6003);
    // And the default build refuses the devnet-owned copies.
    let wrong = BetAccounts {
        bonding_curve: dev_curve(&mint).0,
        ..BetAccounts::standard(&a.pubkey(), &mint)
    };
    gm_fails_with(send(&mut env, &[ix_bet_with(&wrong, YES, MIN_BET)], &a, &[]), 6002);

    // A two-sided market on the devnet build.
    let cost = market_creation_cost(&env);
    let rent = position_rent(&env);
    let held = balance(&env, &a.pubkey());
    let tx = dev_send(&mut env, dev_bet(&a.pubkey(), &mint, YES, 200_000_000), &a).expect("A bets");
    assert_eq!(held - balance(&env, &a.pubkey()), 200_000_000 + cost + rent + tx.fee);
    let tx_b = dev_send(&mut env, dev_bet(&b.pubkey(), &mint, NO, 150_000_000), &b).expect("B bets");
    let market_acc = env.svm.get_account(&dev_market(&mint)).unwrap();
    assert_eq!(market_acc.owner, DEVNET_PROGRAM_ID);
    assert_eq!(market_acc.lamports, cost + 350_000_000);
    let m = decode_market(&market_acc.data).unwrap();
    assert_eq!(
        m,
        MarketAccount {
            discriminator: MARKET_DISCRIMINATOR,
            mint,
            created_at: t0,
            yes_pool: 200_000_000,
            no_pool: 150_000_000,
            paid_out: 0,
            settled_at: 0,
            state: STATE_OPEN,
            bump: pda(&[MARKET_SEED, mint.as_ref()], &DEVNET_PROGRAM_ID).1,
            half_sold_seen: 0,
            halt_seen: 0,
            reserved: [0; 28],
        }
    );
    assert_eq!(dumfun::log_events(&tx_b).len(), 1);
    dev_refused(dev_send(&mut env, dev_market_ix("observe", &mint), &crank), 6013);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &mint), &crank), 6011);

    // The planted curve below half: observe marks it, a bet is refused.
    let curve = dev_curve(&mint).0;
    edit_planted(&mut env, &curve, |d| d[80..88].copy_from_slice(&(MIN_TOKENS_LEFT - 1).to_le_bytes()));
    dev_send(&mut env, dev_market_ix("observe", &mint), &crank).expect("observe");
    assert_eq!(decode_market(&account_data(&env.svm, &dev_market(&mint)).unwrap()).unwrap().half_sold_seen, 1);
    dev_refused(dev_send(&mut env, dev_bet(&b.pubkey(), &mint, NO, MIN_BET), &b), 6006);

    // The planted curve sold out at hour 1: YES; both claim.
    edit_planted(&mut env, &curve, |d| {
        d[80..88].copy_from_slice(&0u64.to_le_bytes());
        d[88] = 1;
        d[130..138].copy_from_slice(&(t0 + 3_600).to_le_bytes());
    });
    warp_to(&mut env, t0 + 3_700);
    dev_send(&mut env, dev_market_ix("settle", &mint), &crank).expect("settle YES");
    let m = decode_market(&account_data(&env.svm, &dev_market(&mint)).unwrap()).unwrap();
    assert_eq!((m.state, m.settled_at), (STATE_YES_WON, t0 + 3_700));
    let held = balance(&env, &a.pubkey());
    let tx = dev_send(&mut env, dev_claim(&mint, &a.pubkey()), &a).expect("A claims");
    assert_eq!(balance(&env, &a.pubkey()), held + 350_000_000 + rent - tx.fee);
    let held = balance(&env, &b.pubkey());
    let tx = dev_send(&mut env, dev_claim(&mint, &b.pubkey()), &b).expect("B claims");
    assert_eq!(balance(&env, &b.pubkey()), held + rent - tx.fee);
    assert_eq!(balance(&env, &dev_market(&mint)), cost, "the market keeps its reserve");

    // A second token (created after the change: 7 days): a pause after its creation
    // (written into the planted Config), its deadline and 60 seconds pass: cancelled,
    // launchpad halted; stakes back.
    let (mint2, t2) = launch(&mut env);
    plant_devnet_launchpad(&mut env, &mint2);
    warp_by(&mut env, 30);
    dev_send(&mut env, dev_bet(&a.pubkey(), &mint2, YES, 50_000_000), &a).expect("A bets");
    dev_send(&mut env, dev_bet(&b.pubkey(), &mint2, NO, 70_000_000), &b).expect("B bets");
    edit_planted(&mut env, &DEVNET_LAUNCHPAD_CONFIG, |d| d[149..157].copy_from_slice(&(t2 + 60).to_le_bytes()));
    dev_refused(dev_send(&mut env, dev_bet(&b.pubkey(), &mint2, NO, MIN_BET), &b), 6008);
    assert!(t2 >= OLD_LIMIT_BEFORE, "a new token");
    warp_to(&mut env, t2 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &mint2), &crank), 6011);
    warp_to(&mut env, t2 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    dev_send(&mut env, dev_market_ix("settle", &mint2), &crank).expect("settle");
    let m = decode_market(&account_data(&env.svm, &dev_market(&mint2)).unwrap()).unwrap();
    assert_eq!(m.state, STATE_CANCELLED_HALTED);
    let held = balance(&env, &b.pubkey());
    let tx = dev_send(&mut env, dev_claim(&mint2, &b.pubkey()), &b).expect("B claims");
    assert_eq!(balance(&env, &b.pubkey()), held + 70_000_000 + rent - tx.fee);
    let held = balance(&env, &a.pubkey());
    let tx = dev_send(&mut env, dev_claim(&mint2, &a.pubkey()), &a).expect("A claims");
    assert_eq!(balance(&env, &a.pubkey()), held + 50_000_000 + rent - tx.fee);
}

/// The devnet build keeps each token's own limit, on planted launchpad accounts as above.
/// Four tokens, each with a YES and a NO bet: P at the kit's start (22 November 2026,
/// before the change: 24 hours), Q in the last second before the change (24 hours), R in
/// its first second (7 days), S seven seconds later (7 days).
/// - P: settle refused at its deadline + 59, NO at + 60;
/// - Q: the planted curve sells out at the second of its deadline (too late): refused at
///   + 59, NO at + 60;
/// - S: the planted curve sells out 24 hours and 1 second after its creation: YES;
/// - R: refused 24 hours and 60 seconds after creation (the old limit does not apply), at
///   its deadline + 59, NO at + 60.
/// Every winner is paid both pools, every loser nothing; every market keeps its reserve.
#[test]
fn rv_devnet_binary_keeps_each_token_s_own_limit_across_the_change() {
    let mut env = setup_before_change();
    let elf = devnet_elf();
    env.svm.add_program(DEVNET_PROGRAM_ID, &elf).expect("load the devnet build");
    let a = wallet(&mut env, 10 * SOL);
    let b = wallet(&mut env, 10 * SOL);
    let crank = wallet(&mut env, SOL);
    let cost = market_creation_cost(&env);
    let rent = position_rent(&env);
    let (yes, no) = (50_000_000u64, 70_000_000u64);
    let open = |env: &mut Env, mint: &Address| {
        plant_devnet_launchpad(env, mint);
        dev_send(env, dev_bet(&a.pubkey(), mint, YES, yes), &a).expect("A bets YES");
        dev_send(env, dev_bet(&b.pubkey(), mint, NO, no), &b).expect("B bets NO");
    };
    let sold_out_at = |env: &mut Env, mint: &Address, at: i64| {
        edit_planted(env, &dev_curve(mint).0, |d| {
            d[80..88].copy_from_slice(&0u64.to_le_bytes());
            d[88] = 1;
            d[130..138].copy_from_slice(&at.to_le_bytes());
        });
    };
    let state = |env: &Env, mint: &Address| decode_market(&account_data(&env.svm, &dev_market(mint)).unwrap()).unwrap();
    let pay = |env: &mut Env, mint: &Address, winner: &Keypair, loser: &Keypair| {
        let held = balance(env, &winner.pubkey());
        let tx = dev_send(env, dev_claim(mint, &winner.pubkey()), winner).expect("the winner claims");
        assert_eq!(balance(env, &winner.pubkey()), held + yes + no + rent - tx.fee);
        let held = balance(env, &loser.pubkey());
        let tx = dev_send(env, dev_claim(mint, &loser.pubkey()), loser).expect("the loser claims");
        assert_eq!(balance(env, &loser.pubkey()), held + rent - tx.fee);
        assert_eq!(balance(env, &dev_market(mint)), cost, "the market keeps its reserve");
    };

    // P, at the kit's start.
    let (p, tp) = launch(&mut env);
    assert!(tp < OLD_LIMIT_BEFORE);
    open(&mut env, &p);
    warp_to(&mut env, tp + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &p), &crank), 6011);
    warp_to(&mut env, tp + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    dev_send(&mut env, dev_market_ix("settle", &p), &crank).expect("settle P");
    assert_eq!(state(&env, &p).state, STATE_NO_WON);
    pay(&mut env, &p, &b, &a);

    // Q, R and S around the change.
    warp_to(&mut env, OLD_LIMIT_BEFORE - 1);
    let (q, tq) = launch(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE);
    let (r, tr) = launch(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE + 7);
    let (s, ts) = launch(&mut env);
    assert_eq!((tq, tr, ts), (OLD_LIMIT_BEFORE - 1, OLD_LIMIT_BEFORE, OLD_LIMIT_BEFORE + 7));
    warp_by(&mut env, 30);
    for mint in [&q, &r, &s] {
        open(&mut env, mint);
    }

    // Q sells out at the second of its deadline.
    let q_deadline = tq + OLD_OUTCOME_SECONDS;
    warp_to(&mut env, q_deadline);
    sold_out_at(&mut env, &q, q_deadline);
    // S sells out 24 hours and 1 second after its creation: YES.
    warp_to(&mut env, ts + OLD_OUTCOME_SECONDS + 1);
    sold_out_at(&mut env, &s, ts + OLD_OUTCOME_SECONDS + 1);
    dev_send(&mut env, dev_market_ix("settle", &s), &crank).expect("settle S");
    assert_eq!(state(&env, &s).state, STATE_YES_WON);
    pay(&mut env, &s, &a, &b);
    // Q: NO at its deadline + 60, not before.
    warp_to(&mut env, q_deadline + SETTLE_GRACE_SECONDS - 1);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &q), &crank), 6011);
    warp_to(&mut env, q_deadline + SETTLE_GRACE_SECONDS);
    dev_send(&mut env, dev_market_ix("settle", &q), &crank).expect("settle Q");
    assert_eq!(state(&env, &q).state, STATE_NO_WON);
    pay(&mut env, &q, &b, &a);
    // R: 24 hours and 60 seconds are not enough; its deadline + 60 is.
    warp_to(&mut env, tr + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &r), &crank), 6011);
    warp_to(&mut env, tr + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS - 1);
    dev_refused(dev_send(&mut env, dev_market_ix("settle", &r), &crank), 6011);
    warp_to(&mut env, tr + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    dev_send(&mut env, dev_market_ix("settle", &r), &crank).expect("settle R");
    let m = state(&env, &r);
    assert_eq!((m.state, m.settled_at), (STATE_NO_WON, tr + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS));
    pay(&mut env, &r, &b, &a);
}

// ---------------------------------------------------------------------------------------
// 5. M9 and the lamports of 2.4: every cross-program call, decoded
// ---------------------------------------------------------------------------------------

/// The System program's instructions in a transaction's top-level instruction `top`:
/// (tag, account addresses, data after the tag). Fails on any other program.
fn system_calls(tx: &TxOk, top: usize) -> Vec<(u32, Vec<Address>, Vec<u8>)> {
    tx.inner_instructions
        .get(top)
        .map(|list| {
            list.iter()
                .map(|ix| {
                    let program = tx.account_keys[ix.program_id_index as usize];
                    assert_eq!(program, SYSTEM_PROGRAM_ID, "M9: only the System program is called, not {program}");
                    assert_eq!(ix.stack_height, 2, "one level deep");
                    let tag = u32::from_le_bytes(ix.data[..4].try_into().unwrap());
                    let accounts = ix.accounts.iter().map(|i| tx.account_keys[*i as usize]).collect();
                    (tag, accounts, ix.data[4..].to_vec())
                })
                .collect()
        })
        .unwrap_or_default()
}

const CREATE_ACCOUNT: u32 = 0;
const ASSIGN: u32 = 1;
const TRANSFER: u32 = 2;
const ALLOCATE: u32 = 8;

fn create_account(lamports: u64, space: u64, owner: &Address) -> Vec<u8> {
    let mut d = lamports.to_le_bytes().to_vec();
    d.extend_from_slice(&space.to_le_bytes());
    d.extend_from_slice(owner.as_ref());
    d
}

/// DESIGN 2.13 M9 ("calls no program except the System program") and the lamports of 2.4
/// and 2.6: the first bet creates the market and the position at today's rent and tops the
/// market up to MARKET_RESERVE, then moves the stake, and nothing else; a later bet moves
/// only the stake; observe, settle and claim call nothing. Also the path where somebody
/// sent SOL to the market's address first (between the rent of 112 bytes and
/// MARKET_RESERVE): no creation transfer, allocate and assign, a top-up of exactly the
/// difference.
#[test]
fn rv_every_cross_program_call_is_the_system_program_with_the_lamports_of_2_4() {
    let mut env = setup();
    let program = env.program_id;
    let (mint, t0) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    let me = x.pubkey();
    let market_addr = market_address(&mint);
    let position_addr = position_of(&mint, &me);
    warp_by(&mut env, 30);
    let rent112 = rent_for(&env, MARKET_SIZE);
    let rent89 = rent_for(&env, POSITION_SIZE);
    assert!(rent112 < MARKET_RESERVE, "today's price (5,080 per byte) is below 6,960");

    let tx = bet_ok(&mut env, &x, &mint, YES, 123_456_789);
    assert_eq!(
        system_calls(&tx, 0),
        vec![
            (CREATE_ACCOUNT, vec![me, market_addr], create_account(rent112, 112, &program)),
            (CREATE_ACCOUNT, vec![me, position_addr], create_account(rent89, 89, &program)),
            (TRANSFER, vec![me, market_addr], (MARKET_RESERVE - rent112).to_le_bytes().to_vec()),
            (TRANSFER, vec![me, market_addr], 123_456_789u64.to_le_bytes().to_vec()),
        ]
    );
    let tx = bet_ok(&mut env, &x, &mint, NO, MIN_BET);
    assert_eq!(system_calls(&tx, 0), vec![(TRANSFER, vec![me, market_addr], MIN_BET.to_le_bytes().to_vec())]);

    let crank = wallet(&mut env, SOL);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    let tx = observe(&mut env, &crank, &mint).expect("observe");
    assert!(system_calls(&tx, 0).is_empty(), "observe calls nothing");
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    let tx = settle(&mut env, &crank, &mint).expect("settle");
    assert!(system_calls(&tx, 0).is_empty(), "settle calls nothing");
    let (paid, tx) = claim_ok(&mut env, &x, &mint);
    assert_eq!(paid, MIN_BET + 123_456_789, "NO won alone against the YES pool");
    assert!(system_calls(&tx, 0).is_empty(), "claim calls nothing: it moves lamports itself");

    // SOL at the market's address first: 1,500,000 lamports.
    let (mint, _) = launch(&mut env);
    let market_addr = market_address(&mint);
    let position_addr = position_of(&mint, &me);
    let gift = 1_500_000;
    assert!(gift > rent112 && gift < MARKET_RESERVE);
    send(&mut env, &[ix_transfer_sol(&crank.pubkey(), &market_addr, gift)], &crank, &[]).expect("gift");
    let tx = bet_ok(&mut env, &x, &mint, YES, MIN_BET);
    assert_eq!(
        system_calls(&tx, 0),
        vec![
            (ALLOCATE, vec![market_addr], 112u64.to_le_bytes().to_vec()),
            (ASSIGN, vec![market_addr], program.as_ref().to_vec()),
            (CREATE_ACCOUNT, vec![me, position_addr], create_account(rent89, 89, &program)),
            (TRANSFER, vec![me, market_addr], (MARKET_RESERVE - gift).to_le_bytes().to_vec()),
            (TRANSFER, vec![me, market_addr], MIN_BET.to_le_bytes().to_vec()),
        ]
    );
    assert_eq!(balance(&env, &market_addr), MARKET_RESERVE + MIN_BET);
}

// ---------------------------------------------------------------------------------------
// 6. The completing purchase, settle and claim in one transaction
// ---------------------------------------------------------------------------------------

fn completing_budget(env: &Env, mint: &Address) -> (u64, dumfun::curve::BuyQuote) {
    let completes = |b: u64| matches!(quote_buy_now(env, mint, b), Ok(q) if q.completes);
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if completes(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    (hi, quote_buy_now(env, mint, hi).unwrap())
}

/// DESIGN 1.5 / 2.9: "the purchase that sells a curve out and the settlement can even share
/// one transaction". With the winner's claim in the same transaction too: YES and paid at
/// once. And a one-sided market (the buyer alone on YES): cancelled and his stake back in
/// the same transaction.
#[test]
fn rv_completing_purchase_settle_and_claim_in_one_transaction() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    let whale = wallet(&mut env, 400 * SOL);
    let loser = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &whale, &mint, YES, WALLET_SIDE_CAP);
    bet_ok(&mut env, &loser, &mint, NO, 200_000_000);
    warp_to(&mut env, t0 + 3_600);
    let (budget, q) = completing_budget(&env, &mint);
    let rent = balance(&env, &position_of(&mint, &whale.pubkey()));
    let ata_rent = rent_for(&env, TOKEN_ACCOUNT_LEN);
    let held = balance(&env, &whale.pubkey());
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(ixs_buy(&whale.pubkey(), &mint, budget, q.tokens_out));
    ixs.push(ix_settle(&mint));
    ixs.push(ix_claim(&mint, &whale.pubkey()));
    let tx = send(&mut env, &ixs, &whale, &[]).unwrap_or_else(|e| panic!("buy + settle + claim:\n{e:?}"));
    let m = market(&env, &mint);
    assert_eq!((m.state, m.paid_out, m.settled_at), (STATE_YES_WON, 450_000_000, t0 + 3_600));
    assert_eq!(
        balance(&env, &whale.pubkey()),
        held - q.sol_to_curve - q.fee - ata_rent - tx.fee + 450_000_000 + rent
    );
    assert!(try_position(&env, &mint, &whale.pubkey()).is_none());
    assert_eq!(claim_ok(&mut env, &loser, &mint).0, 0);

    let (mint, t1) = launch(&mut env);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &whale, &mint, YES, 100_000_000);
    warp_to(&mut env, t1 + 600);
    let (budget, q) = completing_budget(&env, &mint);
    let rent = balance(&env, &position_of(&mint, &whale.pubkey()));
    let held = balance(&env, &whale.pubkey());
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(ixs_buy(&whale.pubkey(), &mint, budget, q.tokens_out));
    ixs.push(ix_settle(&mint));
    ixs.push(ix_claim(&mint, &whale.pubkey()));
    let tx = send(&mut env, &ixs, &whale, &[]).unwrap_or_else(|e| panic!("buy + settle + claim:\n{e:?}"));
    let m = market(&env, &mint);
    assert_eq!((m.state, m.paid_out), (STATE_CANCELLED_ONE_SIDED, 100_000_000));
    assert_eq!(
        balance(&env, &whale.pubkey()),
        held - q.sol_to_curve - q.fee - ata_rent - tx.fee + 100_000_000 + rent
    );
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env));
}

// ---------------------------------------------------------------------------------------
// 7. Writability (DESIGN 2.6 "Order of checks": "writability (2000)")
// ---------------------------------------------------------------------------------------

/// FINDING of the review (document, low), corrected in DESIGN since. At the review, 2.6
/// "Order of checks" named only Anchor's writability error (2000) for an account passed
/// without its `w` flag, and 2.12 listed no other. The table of 2.6 marks the market and
/// the position of `bet`, and the market of `observe` and `settle`, writable. Passed
/// read-only, each is refused and nothing changes (no money is involved) - but a market or
/// position that does not exist yet is refused by the runtime with `PrivilegeEscalation`
/// (no custom code at all), because Anchor's account creation calls the System program on
/// it before any constraint runs. DESIGN 2.6 and 2.12 now say exactly that, and this test
/// pins it (`checkBetTransaction` of 4.1 insists on the exact account flags, so only a
/// hand-built transaction can meet it). (claim is covered by claim.rs.)
#[test]
fn rv_accounts_marked_writable_in_2_6_are_refused_read_only() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (fresh, _) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    let crank = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &x, &mint, YES, MIN_BET);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_below(&mut env, &whale, &mint, MIN_TOKENS_LEFT);
    let mut results = Vec::new();
    for (what, target, index) in [
        ("bet, existing market read-only", mint, 4usize),
        ("bet, existing position read-only", mint, 5),
        ("bet, new market read-only", fresh, 4),
        ("bet, new position read-only", fresh, 5),
    ] {
        let mut ix = ix_bet(&x.pubkey(), &target, YES, MIN_BET);
        ix.accounts[index].is_writable = false;
        let market_before = env.svm.get_account(&market_address(&target));
        let e = send(&mut env, &[ix], &x, &[]).expect_err(what);
        assert_eq!(env.svm.get_account(&market_address(&target)), market_before, "{what}: nothing changed");
        results.push((what, e.custom_code(), format!("{:?}", e.error)));
    }
    for (what, ix) in [("observe, market read-only", ix_observe(&mint)), ("settle, market read-only", ix_settle(&mint))] {
        let mut ix = ix;
        ix.accounts[0].is_writable = false;
        let e = send(&mut env, &[ix], &crank, &[]).expect_err(what);
        results.push((what, e.custom_code(), format!("{:?}", e.error)));
    }
    for (what, _, error) in &results {
        println!("{what:<40} {error}");
    }
    // As DESIGN says (2000): an existing market or position, and observe and settle.
    for (what, code, error) in results.iter().filter(|r| !r.0.contains("new ")) {
        assert_eq!(*code, Some(gm_err::ANCHOR_CONSTRAINT_MUT), "{what}: {error}");
    }
    // Also as DESIGN says since the review: a new market or position read-only gets the
    // runtime's PrivilegeEscalation, not 2000.
    for (what, code, error) in results.iter().filter(|r| r.0.contains("new ")) {
        assert_eq!(*code, None, "{what}: {error}");
        assert!(error.contains("PrivilegeEscalation"), "{what}: {error}");
    }
}

// ---------------------------------------------------------------------------------------
// 8. Each build refuses to run at another address (DESIGN 2.14)
// ---------------------------------------------------------------------------------------

/// "Each build has its own program id ... and refuses to run at the other's address": the
/// default build loaded at the devnet program id, and the devnet build loaded at the
/// default program id, refuse every instruction with Anchor's 4100.
#[test]
fn rv_each_build_refuses_to_run_at_the_other_address() {
    let devnet = devnet_elf();
    for (elf, at) in [(program_elf().to_vec(), DEVNET_PROGRAM_ID), (devnet, DEFAULT_PROGRAM_ID)] {
        let mut env = setup();
        env.svm.add_program(at, &elf).expect("load");
        let (mint, _) = launch(&mut env);
        let x = wallet(&mut env, SOL);
        warp_by(&mut env, 30);
        let mut ixs = vec![ix_bet(&x.pubkey(), &mint, YES, MIN_BET), ix_observe(&mint), ix_settle(&mint), ix_claim(&mint, &x.pubkey())];
        for ix in ixs.iter_mut() {
            ix.program_id = at;
            let e = send(&mut env, &[ix.clone()], &x, &[]).expect_err("must be refused");
            assert_eq!(e.custom_code(), Some(gm_err::ANCHOR_DECLARED_PROGRAM_ID_MISMATCH), "{:?}", e.logs);
        }
        assert_eq!(balance(&env, &market_address(&mint)), 0);
    }
}
