//! `gm`: the helper module of the graduation_markets sandbox tests (DESIGN.md 3.2).
//!
//! HOW A TEST FILE STARTS - copy these lines exactly:
//!
//! ```ignore
//! #[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
//! mod common;
//! #[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
//! mod dumfun;
//! mod gm;
//!
//! use common::*;
//! use gm::*;
//! ```
//!
//! `common` and `dumfun` are the launchpad's own test kit, compiled by path and never
//! copied or changed. Do not write `use dumfun::*;` (it has its own `setup` and `Env`, which
//! must not be used here); call the launchpad kit as `dumfun::...`, e.g.
//! `dumfun::curve_state(&env.svm, &mint)`, `dumfun::config(&env.svm)`, `dumfun::buy(..)`
//! (returns the result instead of panicking), `dumfun::CURVE_SUPPLY`,
//! `dumfun::UNPAUSE_DELAY_SECONDS`, `dumfun::GRADUATION_HOLD_SECONDS`,
//! `dumfun::REOPEN_DELAY_SECONDS`, `dumfun::curve::quote_buy(..)`.
//!
//! Run one file: `(cd tests-svm && cargo test --test <file> -- --nocapture)`. Run all:
//! `./run_all_tests.sh <log folder>` from the workspace root. Build the program first
//! (`anchor.exe build --no-idl` in the workspace root). Fixtures come from the launchpad's
//! folder through DUMFUN_FIXTURES_DIR, set by tests-svm/.cargo/config.toml.
//!
//! Conventions: every helper takes `&mut Env` (or `&Env` to read). Helpers that send a
//! launchpad action or a `*_ok` call panic with the full logs when the transaction fails;
//! `bet`, `observe`, `settle`, `claim` and `send` return the `TxResult` for you to check.
//! `TxOk` has `.logs`, `.compute_units`, `.fee` (network fee, paid by the fee payer).
//!
//! HELPERS, one line each.
//! Setup and ids
//! - `setup() -> Env`: new sandbox, launchpad (hash-checked) at LAUNCHPAD_ID initialized with a 1% fee, 0.25 SOL migration fee, Raydium tier 0, fee recipient handed over, guardian set; graduation_markets loaded. `Env { svm, admin, guardian, fee_recipient, program_id }`. Its clock starts at `SETUP_TIME` (one day after `OLD_LIMIT_BEFORE`), so a token created in a test has the 7-day limit.
//! - `setup_before_change() -> Env`: the same with the clock left at the kit's start (22 November 2026, before `OLD_LIMIT_BEFORE`): a token created there keeps the old 24-hour limit. `setup_with_program(start, elf) -> Env`: the same with another build of this program loaded (to compare an earlier build with the current one).
//! - `gm_program_id()`: this program's default-build id, read from programs/graduation_markets/src/lib.rs (checked against Anchor.toml).
//! - `launchpad_so_path()` / `program_so_path()`: the two binaries (overrides: env vars GM_LAUNCHPAD_SO, GM_PROGRAM_SO).
//! - `check_launchpad_binary(bytes) -> Result`: the SHA-256 check setup() runs; `sha256_hex(bytes)`.
//! - `devnet_program_so_path()` / `devnet_program_elf()`: the devnet build in target/deploy-devnet (override: GM_DEVNET_PROGRAM_SO); stops with the build command (`DEVNET_BUILD_HELP`) when the file is missing or older than the source or the default build.
//! Constants: DESIGN 2.3 (LAUNCHPAD_ID, LAUNCHPAD_CONFIG, OUTCOME_SECONDS, OLD_OUTCOME_SECONDS, OLD_LIMIT_BEFORE and `outcome_seconds(created_at)`, BETTING_SECONDS, SETTLE_GRACE_SECONDS, MIN_TOKENS_LEFT, SIDE_CAP, WALLET_SIDE_CAP, MIN_BET, MARKET_RESERVE); YES/NO; STATE_*; MARKET_SIZE/POSITION_SIZE; *_DISCRIMINATOR; SOL; SETUP_FEE_BPS, SETUP_MIGRATION_FEE.
//! Errors: `gm_err::*` (6000..6015 of DESIGN 2.12 and Anchor's 1xx/2xxx/3xxx/4xxx); `error_name(code)`.
//! Addresses
//! - `market_address(mint)`, `market_bump(mint)`, `position_address(market, bettor)`, `position_of(mint, bettor)`, `position_bump(market, bettor)`.
//! - `curve_address(mint)`, `launchpad_config_address()` (derived from "config" under LAUNCHPAD_ID).
//! Instructions, built by hand from the table of DESIGN 2.6 (never from the program crate)
//! - `ix_bet(bettor, mint, side, amount)`; `ix_bet_with(&BetAccounts, side, amount)` with every account explicit (`BetAccounts::standard(bettor, mint)`, then change a field).
//! - `ix_observe(mint)`, `ix_settle(mint)`; `ix_observe_with(&MarketAccounts)`, `ix_settle_with(&MarketAccounts)` (`MarketAccounts::standard(mint)`).
//! - `ix_claim(mint, owner)`; `ix_claim_with(&ClaimAccounts)` (`ClaimAccounts::standard(mint, owner)`; field `owner_signs`).
//! - To change a flag, edit the result: `ix.accounts[i].is_signer = false`.
//! Sending this program's instructions
//! - `bet(env, bettor, mint, side, amount) -> TxResult`; `bet_ok(..) -> TxOk` also checks every lamport and record it moves (stake, rents, reserve).
//! - `observe(env, payer, mint)`, `settle(env, payer, mint)`, `claim(env, owner, mint)` -> TxResult.
//! - `claim_ok(env, owner, mint) -> (amount, TxOk)`: claims and checks the owner got the amount of DESIGN 2.6 plus the position's rent.
//! - `bet_ok` and `claim_ok` also check the one event the transaction emits (`BetPlaced`, `Claimed`), byte for byte.
//! - `payout_by_table(state, yes_amount, no_amount, yes_pool, no_pool)`: the table of DESIGN 2.6 (u128, independent of payout.rs).
//! Reading accounts (raw bytes, offsets of DESIGN 2.4 / 2.5)
//! - `market(env, mint)`, `try_market(env, mint)`, `read_market_at(env, address)`, `decode_market(bytes)` -> `MarketAccount`.
//! - `position(env, mint, owner)`, `try_position(env, mint, owner)`, `read_position_at(env, address)`, `decode_position(bytes)` -> `PositionAccount`.
//! - `curve_fields(env, mint) -> CurveFields` (mint, real_token_reserves, created_at, completed_at, bump, owner, size, discriminator).
//! - `config_fields(env) -> ConfigFields` (paused_at, graduation_hold_until, ...; `.shows_halt(created_at)` = the halt test of 2.5).
//! - `write_real_token_reserves(env, mint, value)`: THE ONE SHORTCUT of 3.2, only for the tests on the exact half limit (two in bet, one in observe).
//! Launchpad actions (real launchpad instructions; each panics on failure)
//! - `create_token(env, creator, first_buy: Option<lamports>) -> Launched { mint, created_at, tx, first_buy }`; `ixs_create_token(creator, mint, first_buy)` to add more instructions (e.g. a bet) to the same transaction (sign with the mint keypair too).
//! - `buy_sol(env, buyer, mint, lamports) -> Bought` (checks wallet and tokens against the curve formula); `ixs_buy(buyer, mint, lamports, min_tokens)`; `quote_buy_now(env, mint, lamports)`.
//! - `buy_until_left(env, buyer, mint, target) -> Option<Bought>`: leaves at least `target` tokens on the curve, as close as a real purchase gets.
//! - `buy_until_below(env, buyer, mint, target) -> Bought`: the smallest purchase that leaves fewer than `target` tokens.
//! - `sell_out(env, buyer, mint) -> Bought`: buys everything left with the smallest budget that does it (the sell-out).
//! - `sell_tokens(env, seller, mint, tokens) -> Sold`; `ix_sell_tokens(seller, mint, tokens, min_lamports)`.
//! - `migrate_to_raydium(env, payer, mint) -> TxOk` (real Raydium CPMM, fee tier 0); the pool opens one second later.
//! - `pool_sell(env, trader, mint, tokens) -> PoolSold`; `ixs_pool_sell(trader, mint, tokens, min_lamports)`; `pool_quote_sell(env, mint, tokens)`.
//! - `pause(env)`, `schedule_unpause(env) -> resume_at`, `unpause_and_wait(env)`, `hold_by_admin(env) -> hold_until`, `hold_by_guardian(env) -> hold_until`, `release_hold(env)`.
//! - `set_launchpad_fee(env, bps)`, `set_launchpad_migration_fee(env, lamports)`.
//! Clock, wallets, balances, rent
//! - `now(env)`, `warp_to(env, unix_time)` (never backwards), `warp_by(env, seconds)`.
//! - `wallet(env, lamports) -> Keypair`, `balance(env, address)`, `tokens_of(env, owner, mint)`.
//! - `rent_for(env, bytes)`, `position_rent(env)`, `market_creation_cost(env)` (= max(rent of 112 bytes, MARKET_RESERVE)); the kit's `set_rent_lamports_per_byte(&mut env.svm, ..)`.
//! Sending anything, and checking a failure
//! - `send(env, instructions, payer, other_signers) -> TxResult`: Ok(TxOk { logs, compute_units, fee, .. }) or Err(TxErr { error, logs, .. }).
//! - `fails_with(result, code) -> TxErr`: failed with custom error `code` (also Anchor's 2xxx/3xxx); `gm_fails_with(result, code)`: and the failing instruction is this program's.
//! - `failing_program(&TxErr)`: the top-level program that was running when the transaction failed.
//!
//! Things to know (from the program writer's report): a sandbox clock starts at
//! 2026-11-22 (the kit's `new_svm`), never at 0; `setup()` moves it to `SETUP_TIME` before
//! anything exists. After the rent price is raised, a further
//! bet by a wallet whose position already exists fails with Anchor's 2005 (rent-exempt
//! re-check of `init_if_needed`) until the position is topped up (DESIGN 2.4). Claims are
//! not affected by a rise up to 6,960 lamports per byte; above it the last paying claim of
//! an older market, and after a large rise a losing claim into an empty wallet, wait for a
//! top-up (DESIGN 2.4). A fall of the price affects nothing. A second claim fails with
//! 3012, but with 3007 if somebody has sent SOL to the closed position's address.

#![allow(dead_code)]

use crate::common::*;
use crate::dumfun;
use crate::dumfun::curve;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

// ---------------------------------------------------------------------------------------
// Constants of DESIGN.md 2.3 (default build), and the other fixed numbers of 2.4 to 2.6
// ---------------------------------------------------------------------------------------

/// 1 SOL in lamports.
pub const SOL: u64 = 1_000_000_000;

/// The launchpad program (default build): the only program whose accounts are read.
pub const LAUNCHPAD_ID: Address =
    Address::from_str_const("9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49");
/// The launchpad's settings account (default build), as DESIGN 2.3 writes it down.
pub const LAUNCHPAD_CONFIG: Address =
    Address::from_str_const("2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U");
/// 7 days. A token created before `OLD_LIMIT_BEFORE` keeps `OLD_OUTCOME_SECONDS`; the limit of
/// one token is `outcome_seconds(created_at)`.
pub const OUTCOME_SECONDS: i64 = 604_800;
/// The limit before the change of 8 December 2026: 24 hours.
pub const OLD_OUTCOME_SECONDS: i64 = 86_400;
/// 8 December 2026, 17:00:00 UTC: a token created before this moment keeps the old limit.
pub const OLD_LIMIT_BEFORE: i64 = 1_796_749_200;
pub const BETTING_SECONDS: i64 = 21_600;
pub const SETTLE_GRACE_SECONDS: i64 = 60;
pub const MIN_TOKENS_LEFT: u64 = 396_550_000_000_000;
pub const SIDE_CAP: u64 = 1_000_000_000;
pub const WALLET_SIDE_CAP: u64 = 250_000_000;
pub const MIN_BET: u64 = 10_000_000;
pub const MARKET_RESERVE: u64 = 1_670_400;

/// The `side` argument of `bet`.
pub const YES: u8 = 1;
pub const NO: u8 = 2;

/// `Market.state`.
pub const STATE_OPEN: u8 = 0;
pub const STATE_YES_WON: u8 = 1;
pub const STATE_NO_WON: u8 = 2;
pub const STATE_CANCELLED_ONE_SIDED: u8 = 3;
pub const STATE_CANCELLED_HALTED: u8 = 4;

/// The limit of a token created at `created_at` (the program's `outcome_seconds`).
pub const fn outcome_seconds(created_at: i64) -> i64 {
    if created_at < OLD_LIMIT_BEFORE {
        OLD_OUTCOME_SECONDS
    } else {
        OUTCOME_SECONDS
    }
}

pub const MARKET_SEED: &[u8] = b"market";
pub const POSITION_SEED: &[u8] = b"position";
pub const MARKET_SIZE: usize = 112;
pub const POSITION_SIZE: usize = 89;
/// `sha256("account:Market")[..8]`, as written in DESIGN 2.4.
pub const MARKET_DISCRIMINATOR: [u8; 8] = [0xdb, 0xbe, 0xd5, 0x37, 0x00, 0xe3, 0xc6, 0x9a];
/// `sha256("account:Position")[..8]`, as written in DESIGN 2.4.
pub const POSITION_DISCRIMINATOR: [u8; 8] = [0xaa, 0xbc, 0x8f, 0xe4, 0x7a, 0x40, 0xf7, 0xd0];

/// The launchpad's accounts as DESIGN 2.5 describes them.
pub const CURVE_SEED: &[u8] = b"bonding_curve";
pub const LAUNCHPAD_CONFIG_SEED: &[u8] = b"config";
pub const CURVE_SIZE: usize = 220;
pub const CURVE_DISCRIMINATOR: [u8; 8] = [0x17, 0xb7, 0xf8, 0x37, 0x60, 0xd8, 0xac, 0x60];
pub const CONFIG_SIZE: usize = 277;
pub const CONFIG_DISCRIMINATOR: [u8; 8] = [0x9b, 0x0c, 0xaa, 0xe0, 0x1e, 0xfa, 0xcc, 0x82];

/// Instruction discriminators as written in the table of DESIGN 2.6. The builders compute
/// `sha256("global:<name>")[..8]` and stop if it differs from these.
pub const BET_DISCRIMINATOR: [u8; 8] = [0x5e, 0xcb, 0xa6, 0x7e, 0x14, 0xf3, 0xa9, 0x52];
pub const OBSERVE_DISCRIMINATOR: [u8; 8] = [0xcc, 0x4e, 0xb2, 0x73, 0xc2, 0x93, 0x41, 0x4a];
pub const SETTLE_DISCRIMINATOR: [u8; 8] = [0xaf, 0x2a, 0xb9, 0x57, 0x90, 0x83, 0x66, 0xd4];
pub const CLAIM_DISCRIMINATOR: [u8; 8] = [0x3e, 0xc6, 0xd6, 0xc1, 0xd5, 0x9f, 0x6c, 0xd2];

/// SHA-256 of the audited launchpad build (0.4.3) that the sandbox must run.
pub const LAUNCHPAD_SHA256: &str =
    "68cfaea5940f1b00261c67fab79606156c340ac79d1506a126e60ea52dc5e4e9";

/// How setup() initializes the launchpad (DESIGN 3.2): 1% fee, 0.25 SOL migration fee.
pub const SETUP_FEE_BPS: u16 = 100;
pub const SETUP_MIGRATION_FEE: u64 = 250_000_000;

/// Error codes. This program's own (DESIGN 2.12) and Anchor's that tests expect.
pub mod gm_err {
    pub const INVALID_SIDE: u32 = 6000;
    pub const BET_TOO_SMALL: u32 = 6001;
    pub const INVALID_CURVE: u32 = 6002;
    pub const INVALID_CONFIG: u32 = 6003;
    pub const MARKET_NOT_OPEN: u32 = 6004;
    pub const BETTING_CLOSED_TIME: u32 = 6005;
    pub const BETTING_CLOSED_PROGRESS: u32 = 6006;
    pub const BETTING_CLOSED_SOLD_OUT: u32 = 6007;
    pub const BETTING_CLOSED_HALTED: u32 = 6008;
    pub const POOL_FULL: u32 = 6009;
    pub const WALLET_CAP_REACHED: u32 = 6010;
    pub const TOO_EARLY: u32 = 6011;
    pub const NOT_SETTLED: u32 = 6012;
    pub const NOTHING_TO_MARK: u32 = 6013;
    pub const OVERFLOW: u32 = 6014;
    pub const INVARIANT_VIOLATED: u32 = 6015;

    // Anchor 0.30.1's own errors (anchor-lang src/error.rs).
    pub const ANCHOR_INSTRUCTION_MISSING: u32 = 100;
    pub const ANCHOR_INSTRUCTION_FALLBACK_NOT_FOUND: u32 = 101;
    pub const ANCHOR_INSTRUCTION_DID_NOT_DESERIALIZE: u32 = 102;
    pub const ANCHOR_IDL_INSTRUCTION_STUB: u32 = 1000;
    pub const ANCHOR_EVENT_INSTRUCTION_STUB: u32 = 1500;
    pub const ANCHOR_CONSTRAINT_MUT: u32 = 2000;
    pub const ANCHOR_CONSTRAINT_HAS_ONE: u32 = 2001;
    pub const ANCHOR_CONSTRAINT_SIGNER: u32 = 2002;
    pub const ANCHOR_CONSTRAINT_RENT_EXEMPT: u32 = 2005;
    pub const ANCHOR_CONSTRAINT_SEEDS: u32 = 2006;
    pub const ANCHOR_ACCOUNT_DISCRIMINATOR_NOT_FOUND: u32 = 3001;
    pub const ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH: u32 = 3002;
    pub const ANCHOR_ACCOUNT_DID_NOT_DESERIALIZE: u32 = 3003;
    pub const ANCHOR_ACCOUNT_NOT_ENOUGH_KEYS: u32 = 3005;
    pub const ANCHOR_ACCOUNT_NOT_MUTABLE: u32 = 3006;
    pub const ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM: u32 = 3007;
    pub const ANCHOR_INVALID_PROGRAM_ID: u32 = 3008;
    pub const ANCHOR_ACCOUNT_NOT_SIGNER: u32 = 3010;
    pub const ANCHOR_ACCOUNT_NOT_SYSTEM_OWNED: u32 = 3011;
    pub const ANCHOR_ACCOUNT_NOT_INITIALIZED: u32 = 3012;
    pub const ANCHOR_DECLARED_PROGRAM_ID_MISMATCH: u32 = 4100;
    /// The System program's `ResultWithNegativeLamports`: a transfer or account creation
    /// inside the instruction lacked lamports (e.g. a bettor without enough SOL).
    pub const SYSTEM_INSUFFICIENT_LAMPORTS: u32 = 1;
}

/// The name of an error code, for messages.
pub fn error_name(code: u32) -> &'static str {
    const NAMES: [&str; 16] = [
        "InvalidSide",
        "BetTooSmall",
        "InvalidCurve",
        "InvalidConfig",
        "MarketNotOpen",
        "BettingClosedTime",
        "BettingClosedProgress",
        "BettingClosedSoldOut",
        "BettingClosedHalted",
        "PoolFull",
        "WalletCapReached",
        "TooEarly",
        "NotSettled",
        "NothingToMark",
        "Overflow",
        "InvariantViolated",
    ];
    match code {
        6000..=6015 => NAMES[(code - 6000) as usize],
        100 => "InstructionMissing",
        101 => "InstructionFallbackNotFound",
        102 => "InstructionDidNotDeserialize",
        1000 => "IdlInstructionStub",
        1500 => "EventInstructionStub",
        2000 => "ConstraintMut",
        2001 => "ConstraintHasOne",
        2002 => "ConstraintSigner",
        2005 => "ConstraintRentExempt",
        2006 => "ConstraintSeeds",
        3001 => "AccountDiscriminatorNotFound",
        3002 => "AccountDiscriminatorMismatch",
        3003 => "AccountDidNotDeserialize",
        3005 => "AccountNotEnoughKeys",
        3006 => "AccountNotMutable",
        3007 => "AccountOwnedByWrongProgram",
        3008 => "InvalidProgramId",
        3010 => "AccountNotSigner",
        3011 => "AccountNotSystemOwned",
        3012 => "AccountNotInitialized",
        4100 => "DeclaredProgramIdMismatch",
        1 => "System: insufficient lamports",
        _ => "?",
    }
}

// ---------------------------------------------------------------------------------------
// The two binaries and this program's id
// ---------------------------------------------------------------------------------------

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The launchpad binary: `../../bonding-curve-mainnet/target/deploy/dumfun.so` relative to
/// this crate, or the file named by the environment variable `GM_LAUNCHPAD_SO`.
pub fn launchpad_so_path() -> PathBuf {
    match std::env::var_os("GM_LAUNCHPAD_SO") {
        Some(path) => PathBuf::from(path),
        None => crate_dir().join("../../bonding-curve-mainnet/target/deploy/dumfun.so"),
    }
}

/// This program's binary: `../target/deploy/graduation_markets.so` relative to this crate
/// (the default build), or the file named by the environment variable `GM_PROGRAM_SO`.
pub fn program_so_path() -> PathBuf {
    match std::env::var_os("GM_PROGRAM_SO") {
        Some(path) => PathBuf::from(path),
        None => crate_dir().join("../target/deploy/graduation_markets.so"),
    }
}

/// Lower-case hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The check setup() runs: the launchpad binary must be the audited 0.4.3 build.
pub fn check_launchpad_binary(bytes: &[u8]) -> Result<(), String> {
    let got = sha256_hex(bytes);
    if got == LAUNCHPAD_SHA256 {
        Ok(())
    } else {
        Err(format!(
            "the launchpad binary has SHA-256 {got}, expected {LAUNCHPAD_SHA256} (the audited \
             0.4.3 build). The sandbox runs only that build."
        ))
    }
}

/// The launchpad binary, read once and checked; stops the test with a clear message when
/// the file is missing or is not the audited build.
pub fn launchpad_elf() -> &'static [u8] {
    static ELF: OnceLock<Vec<u8>> = OnceLock::new();
    ELF.get_or_init(|| {
        let path = launchpad_so_path();
        let bytes = std::fs::read(&path).unwrap_or_else(|e| {
            panic!("STOP: cannot read the launchpad binary {}: {e}", path.display())
        });
        if let Err(e) = check_launchpad_binary(&bytes) {
            panic!("STOP: {} - {e}", path.display());
        }
        bytes
    })
}

/// This program's binary, read once.
pub fn program_elf() -> &'static [u8] {
    static ELF: OnceLock<Vec<u8>> = OnceLock::new();
    ELF.get_or_init(|| {
        let path = program_so_path();
        std::fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "STOP: cannot read {}: {e}. Build the program first: anchor.exe build --no-idl \
                 in the workspace root.",
                path.display()
            )
        })
    })
}

/// The devnet build of this program: `../target/deploy-devnet/graduation_markets.so`
/// relative to this crate (DESIGN 2.14), or the file named by the environment variable
/// `GM_DEVNET_PROGRAM_SO`. It is the file that would go to devnet.
pub fn devnet_program_so_path() -> PathBuf {
    match std::env::var_os("GM_DEVNET_PROGRAM_SO") {
        Some(path) => PathBuf::from(path),
        None => crate_dir().join("../target/deploy-devnet/graduation_markets.so"),
    }
}

/// How the devnet build is made (the command written at the `devnet` feature in
/// programs/graduation_markets/Cargo.toml). Printed when the file is missing or stale.
pub const DEVNET_BUILD_HELP: &str = "Build the devnet binary first, from the workspace root \
    (graduation-markets), in a cargo target folder of its own: \
    CARGO_TARGET_DIR=\"$(pwd)/target/devnet\" cargo build-sbf \
    --manifest-path programs/graduation_markets/Cargo.toml --features devnet \
    --sbf-out-dir target/deploy-devnet   (the devnet program-id keypair must already be at \
    target/deploy-devnet/graduation_markets-keypair.json; never build it in the shared \
    target folder - see the comment at the `devnet` feature in the program's Cargo.toml)";

/// The devnet build, read fresh from disk. Stops the test with a message that says how to
/// build the file when it is missing, and when it is older than the program's source or
/// than the default build (a devnet binary that was not rebuilt after the last change is
/// not the tested code).
pub fn devnet_program_elf() -> Vec<u8> {
    let path = devnet_program_so_path();
    let bytes = std::fs::read(&path).unwrap_or_else(|e| {
        panic!("STOP: cannot read the devnet build {}: {e}. {DEVNET_BUILD_HELP}", path.display())
    });
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Some(built) = modified(&path) {
        let src = crate_dir().join("../programs/graduation_markets/src");
        let mut inputs: Vec<PathBuf> = ["lib.rs", "state.rs", "launchpad.rs", "payout.rs", "errors.rs"]
            .iter()
            .map(|f| src.join(f))
            .collect();
        inputs.push(crate_dir().join("../programs/graduation_markets/Cargo.toml"));
        if std::env::var_os("GM_PROGRAM_SO").is_none() {
            inputs.push(program_so_path());
        }
        for input in inputs {
            if let Some(changed) = modified(&input) {
                assert!(
                    built >= changed,
                    "STOP: the devnet build {} is older than {}: it was not rebuilt after the \
                     last change. {DEVNET_BUILD_HELP}",
                    path.display(),
                    input.display()
                );
            }
        }
    }
    bytes
}

/// The program's source and Anchor.toml, compiled in so the id follows them.
const PROGRAM_LIB_RS: &str = include_str!("../../../programs/graduation_markets/src/lib.rs");
const ANCHOR_TOML: &str = include_str!("../../../Anchor.toml");

/// This program's id in the default build: the `declare_id!` under
/// `#[cfg(not(feature = "devnet"))]` in lib.rs, which must equal `[programs.localnet]` in
/// Anchor.toml.
pub fn gm_program_id() -> Address {
    static ID: OnceLock<Address> = OnceLock::new();
    *ID.get_or_init(|| {
        let from_source = default_id_in_lib_rs(PROGRAM_LIB_RS);
        let from_anchor_toml = localnet_id_in_anchor_toml(ANCHOR_TOML);
        assert_eq!(
            from_source, from_anchor_toml,
            "the default program id in lib.rs differs from [programs.localnet] in Anchor.toml"
        );
        from_source
            .parse()
            .unwrap_or_else(|e| panic!("program id {from_source:?} is not an address: {e:?}"))
    })
}

fn default_id_in_lib_rs(source: &str) -> String {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let found: Vec<String> = lines
        .windows(2)
        .filter(|w| w[0] == "#[cfg(not(feature = \"devnet\"))]" && w[1].starts_with("declare_id!(\""))
        .map(|w| w[1]["declare_id!(\"".len()..].split('"').next().unwrap_or("").to_string())
        .collect();
    assert_eq!(found.len(), 1, "expected one default declare_id! in lib.rs, found {found:?}");
    found[0].clone()
}

fn localnet_id_in_anchor_toml(toml: &str) -> String {
    let mut in_section = false;
    for line in toml.lines().map(str::trim) {
        if line.starts_with('[') {
            in_section = line == "[programs.localnet]";
            continue;
        }
        if in_section {
            if let Some(rest) = line.strip_prefix("graduation_markets") {
                let value = rest.trim_start().trim_start_matches('=').trim();
                return value.trim_matches('"').to_string();
            }
        }
    }
    panic!("Anchor.toml has no graduation_markets entry under [programs.localnet]");
}

// ---------------------------------------------------------------------------------------
// Setup
// ---------------------------------------------------------------------------------------

/// A sandbox with the real launchpad and this program.
pub struct Env {
    pub svm: litesvm::LiteSVM,
    /// The launchpad's upgrade authority and admin (100 SOL at the start).
    pub admin: Keypair,
    /// The launchpad's guardian: may only raise a graduation hold.
    pub guardian: Keypair,
    /// The launchpad's fee recipient after the hand-over.
    pub fee_recipient: Keypair,
    /// This program's id (`gm_program_id()`).
    pub program_id: Address,
}

/// New sandbox; the launchpad binary checked (SHA-256) and loaded at `LAUNCHPAD_ID` with a
/// funded authority as upgrade authority; `initialize` with a 1% fee, a 0.25 SOL migration
/// fee and Raydium fee tier 0; the fee recipient handed over; a guardian set; then
/// graduation_markets.so loaded at its default id. (The same steps as the kit's
/// `dumfun::setup()`, which looks for dumfun.so relative to the wrong crate.)
pub fn setup() -> Env {
    setup_at(Some(SETUP_TIME))
}

/// Where the clock stands when `setup()` starts its work: one day after `OLD_LIMIT_BEFORE`,
/// so a token created in a test has the 7-day limit.
pub const SETUP_TIME: i64 = OLD_LIMIT_BEFORE + 86_400;

/// The same sandbox with the clock left where the kit starts it (22 November 2026, before
/// `OLD_LIMIT_BEFORE`): a token created now keeps the old 24-hour limit. Move the clock
/// with `warp_to` to create tokens right before or after the change.
pub fn setup_before_change() -> Env {
    let env = setup_at(None);
    assert!(now(&env) < OLD_LIMIT_BEFORE, "the kit's clock no longer starts before the change");
    env
}

fn setup_at(start: Option<i64>) -> Env {
    setup_with_program(start, program_elf())
}

/// The same sandbox with another build of this program loaded at the default id: for
/// comparing an earlier build with the current one. `start` is where the clock is put
/// before anything exists (`None`: the kit's start, 22 November 2026, before
/// `OLD_LIMIT_BEFORE`; `Some(SETUP_TIME)`: what `setup()` uses).
pub fn setup_with_program(start: Option<i64>, program: &[u8]) -> Env {
    assert_eq!(dumfun::PROGRAM_ID, LAUNCHPAD_ID, "the kit's launchpad id differs from DESIGN 2.3");
    let launchpad = launchpad_elf();
    let program_id = gm_program_id();

    let mut svm = new_svm();
    // Before anything else exists, so that nothing in the sandbox is older than the start.
    if let Some(start) = start {
        warp_to_timestamp(&mut svm, start);
    }
    let admin = funded_keypair(&mut svm, 100 * SOL);
    let fee_recipient = funded_keypair(&mut svm, SOL);
    let guardian = funded_keypair(&mut svm, SOL);

    load_program_with_upgrade_authority(&mut svm, &LAUNCHPAD_ID, launchpad, Some(&admin.pubkey()))
        .unwrap_or_else(|e| panic!("STOP: cannot load the launchpad: {e}"));
    let init = dumfun::ix_initialize(
        &dumfun::InitializeAccounts::standard(&admin.pubkey(), &raydium::AMM_CONFIG_0),
        SETUP_FEE_BPS,
        SETUP_MIGRATION_FEE,
    );
    send_tx(&mut svm, &[init], &admin, &[])
        .unwrap_or_else(|e| panic!("STOP: launchpad initialize failed: {e:?}"));
    dumfun::change_fee_recipient(&mut svm, &admin, &fee_recipient)
        .unwrap_or_else(|e| panic!("STOP: fee recipient hand-over failed: {e:?}"));
    send_tx(
        &mut svm,
        &[dumfun::ix_set_guardian(&admin.pubkey(), &guardian.pubkey())],
        &admin,
        &[],
    )
    .unwrap_or_else(|e| panic!("STOP: set_guardian failed: {e:?}"));

    svm.add_program(program_id, program)
        .unwrap_or_else(|e| panic!("STOP: cannot load graduation_markets at {program_id}: {e}"));

    let cfg = dumfun::config(&svm);
    assert_eq!(cfg.admin, admin.pubkey());
    assert_eq!(cfg.fee_bps, SETUP_FEE_BPS);
    assert_eq!(cfg.migration_fee, SETUP_MIGRATION_FEE);
    assert_eq!(cfg.raydium_amm_config, raydium::AMM_CONFIG_0);
    assert_eq!(cfg.fee_recipient, fee_recipient.pubkey());
    assert_eq!(cfg.guardian, guardian.pubkey());
    assert!(!cfg.paused && cfg.graduation_hold_until == 0);

    Env { svm, admin, guardian, fee_recipient, program_id }
}

// ---------------------------------------------------------------------------------------
// Addresses
// ---------------------------------------------------------------------------------------

/// The market of `mint`: `["market", mint]` under this program.
pub fn market_address(mint: &Address) -> Address {
    pda(&[MARKET_SEED, mint.as_ref()], &gm_program_id()).0
}

pub fn market_bump(mint: &Address) -> u8 {
    pda(&[MARKET_SEED, mint.as_ref()], &gm_program_id()).1
}

/// A bettor's position: `["position", market, bettor]` under this program.
pub fn position_address(market: &Address, bettor: &Address) -> Address {
    pda(&[POSITION_SEED, market.as_ref(), bettor.as_ref()], &gm_program_id()).0
}

pub fn position_bump(market: &Address, bettor: &Address) -> u8 {
    pda(&[POSITION_SEED, market.as_ref(), bettor.as_ref()], &gm_program_id()).1
}

/// The position of `bettor` in the market of `mint`.
pub fn position_of(mint: &Address, bettor: &Address) -> Address {
    position_address(&market_address(mint), bettor)
}

/// The launchpad's `BondingCurve` of `mint`: `["bonding_curve", mint]` under LAUNCHPAD_ID.
pub fn curve_address(mint: &Address) -> Address {
    pda(&[CURVE_SEED, mint.as_ref()], &LAUNCHPAD_ID).0
}

/// The launchpad's `Config`: `["config"]` under LAUNCHPAD_ID (smoke checks that it equals
/// LAUNCHPAD_CONFIG).
pub fn launchpad_config_address() -> Address {
    pda(&[LAUNCHPAD_CONFIG_SEED], &LAUNCHPAD_ID).0
}

// ---------------------------------------------------------------------------------------
// Instructions, by hand from the table of DESIGN 2.6
// ---------------------------------------------------------------------------------------

fn gm_ix(name: &str, design: [u8; 8], args: &[u8], accounts: Vec<AccountMeta>) -> Instruction {
    let discriminator = anchor_ix_discriminator(name);
    assert_eq!(
        discriminator, design,
        "sha256(\"global:{name}\")[..8] differs from the table of DESIGN 2.6"
    );
    let mut data = discriminator.to_vec();
    data.extend_from_slice(args);
    Instruction { program_id: gm_program_id(), accounts, data }
}

/// Every account of `bet`, in the order of DESIGN 2.6.
#[derive(Debug, Clone, Copy)]
pub struct BetAccounts {
    pub bettor: Address,
    pub mint: Address,
    pub bonding_curve: Address,
    pub launchpad_config: Address,
    pub market: Address,
    pub position: Address,
    pub system_program: Address,
}

impl BetAccounts {
    pub fn standard(bettor: &Address, mint: &Address) -> Self {
        let market = market_address(mint);
        Self {
            bettor: *bettor,
            mint: *mint,
            bonding_curve: curve_address(mint),
            launchpad_config: launchpad_config_address(),
            market,
            position: position_address(&market, bettor),
            system_program: SYSTEM_PROGRAM_ID,
        }
    }
}

/// `bet(side: u8, amount: u64)`: bettor (w,s), mint, bonding_curve, launchpad config,
/// market (w), position (w), System program.
pub fn ix_bet_with(a: &BetAccounts, side: u8, amount: u64) -> Instruction {
    let mut args = vec![side];
    args.extend_from_slice(&amount.to_le_bytes());
    gm_ix(
        "bet",
        BET_DISCRIMINATOR,
        &args,
        vec![
            AccountMeta::new(a.bettor, true),
            AccountMeta::new_readonly(a.mint, false),
            AccountMeta::new_readonly(a.bonding_curve, false),
            AccountMeta::new_readonly(a.launchpad_config, false),
            AccountMeta::new(a.market, false),
            AccountMeta::new(a.position, false),
            AccountMeta::new_readonly(a.system_program, false),
        ],
    )
}

pub fn ix_bet(bettor: &Address, mint: &Address, side: u8, amount: u64) -> Instruction {
    ix_bet_with(&BetAccounts::standard(bettor, mint), side, amount)
}

/// The accounts of `observe` and of `settle`, in the order of DESIGN 2.6.
#[derive(Debug, Clone, Copy)]
pub struct MarketAccounts {
    pub market: Address,
    pub bonding_curve: Address,
    pub launchpad_config: Address,
}

impl MarketAccounts {
    pub fn standard(mint: &Address) -> Self {
        Self {
            market: market_address(mint),
            bonding_curve: curve_address(mint),
            launchpad_config: launchpad_config_address(),
        }
    }

    fn metas(&self) -> Vec<AccountMeta> {
        vec![
            AccountMeta::new(self.market, false),
            AccountMeta::new_readonly(self.bonding_curve, false),
            AccountMeta::new_readonly(self.launchpad_config, false),
        ]
    }
}

/// `observe()`: market (w), bonding_curve, launchpad config.
pub fn ix_observe_with(a: &MarketAccounts) -> Instruction {
    gm_ix("observe", OBSERVE_DISCRIMINATOR, &[], a.metas())
}

pub fn ix_observe(mint: &Address) -> Instruction {
    ix_observe_with(&MarketAccounts::standard(mint))
}

/// `settle()`: market (w), bonding_curve, launchpad config.
pub fn ix_settle_with(a: &MarketAccounts) -> Instruction {
    gm_ix("settle", SETTLE_DISCRIMINATOR, &[], a.metas())
}

pub fn ix_settle(mint: &Address) -> Instruction {
    ix_settle_with(&MarketAccounts::standard(mint))
}

/// The accounts of `claim`, in the order of DESIGN 2.6. `owner_signs` is true in the
/// standard form; false builds the "owner did not sign" case.
#[derive(Debug, Clone, Copy)]
pub struct ClaimAccounts {
    pub market: Address,
    pub position: Address,
    pub owner: Address,
    pub owner_signs: bool,
}

impl ClaimAccounts {
    pub fn standard(mint: &Address, owner: &Address) -> Self {
        let market = market_address(mint);
        Self {
            market,
            position: position_address(&market, owner),
            owner: *owner,
            owner_signs: true,
        }
    }
}

/// `claim()`: market (w), position (w), owner (w,s).
pub fn ix_claim_with(a: &ClaimAccounts) -> Instruction {
    gm_ix(
        "claim",
        CLAIM_DISCRIMINATOR,
        &[],
        vec![
            AccountMeta::new(a.market, false),
            AccountMeta::new(a.position, false),
            AccountMeta::new(a.owner, a.owner_signs),
        ],
    )
}

pub fn ix_claim(mint: &Address, owner: &Address) -> Instruction {
    ix_claim_with(&ClaimAccounts::standard(mint, owner))
}

// ---------------------------------------------------------------------------------------
// Sending, and checking failures
// ---------------------------------------------------------------------------------------

/// Signs and sends one transaction (the kit's `send_tx`): `Ok(TxOk)` with logs, compute
/// units and the network fee, or `Err(TxErr)` with the error and the logs.
pub fn send(env: &mut Env, ixs: &[Instruction], payer: &Keypair, signers: &[&Keypair]) -> TxResult {
    send_tx(&mut env.svm, ixs, payer, signers)
}

/// The top-level program that was running when the transaction failed (the last
/// `Program <id> invoke [1]` line of the logs).
pub fn failing_program(err: &TxErr) -> Option<Address> {
    err.logs.iter().rev().find_map(|line| {
        let rest = line.strip_prefix("Program ")?;
        let (id, tail) = rest.split_once(' ')?;
        if tail == "invoke [1]" {
            id.parse().ok()
        } else {
            None
        }
    })
}

/// Asserts the transaction failed with custom error `code` (this program's 6xxx, Anchor's
/// 1xx/2xxx/3xxx/4xxx or any other program's) and returns the failure.
pub fn fails_with(result: TxResult, code: u32) -> TxErr {
    match result {
        Ok(ok) => panic!(
            "expected custom error {code} ({}), but the transaction succeeded:\n{ok:?}",
            error_name(code)
        ),
        Err(e) => {
            assert_eq!(
                e.custom_code(),
                Some(code),
                "expected custom error {code} ({}), got {:?}\n{e:?}",
                error_name(code),
                e.error
            );
            e
        }
    }
}

/// [`fails_with`], and the instruction that failed is one of this program's.
pub fn gm_fails_with(result: TxResult, code: u32) -> TxErr {
    let e = fails_with(result, code);
    assert_eq!(
        failing_program(&e),
        Some(gm_program_id()),
        "error {code} ({}) did not come from a graduation_markets instruction\n{e:?}",
        error_name(code)
    );
    e
}

// ---------------------------------------------------------------------------------------
// This program's instructions, one call each
// ---------------------------------------------------------------------------------------

/// `bet` with the standard accounts; the bettor signs and pays.
pub fn bet(env: &mut Env, bettor: &Keypair, mint: &Address, side: u8, amount: u64) -> TxResult {
    send(env, &[ix_bet(&bettor.pubkey(), mint, side, amount)], bettor, &[])
}

/// `observe` with the standard accounts, sent and paid by `payer`.
pub fn observe(env: &mut Env, payer: &Keypair, mint: &Address) -> TxResult {
    send(env, &[ix_observe(mint)], payer, &[])
}

/// `settle` with the standard accounts, sent and paid by `payer`.
pub fn settle(env: &mut Env, payer: &Keypair, mint: &Address) -> TxResult {
    send(env, &[ix_settle(mint)], payer, &[])
}

/// `claim` of `owner`'s position, sent, signed and paid by `owner`.
pub fn claim(env: &mut Env, owner: &Keypair, mint: &Address) -> TxResult {
    send(env, &[ix_claim(mint, &owner.pubkey())], owner, &[])
}

/// What a bet costs a bettor on top of the stake and the network fee (DESIGN 2.4 and 2.6):
/// for a new market, the larger of the rent of 112 bytes and MARKET_RESERVE, less what
/// strangers already sent to the address; for a new position, its rent less the same.
fn bet_extra_costs(env: &Env, mint: &Address, bettor: &Address) -> (u64, u64) {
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

/// `bet` that must succeed, then checks every lamport and record it moves: the bettor pays
/// exactly stake + network fee + (new market: market cost) + (new position: its rent); the
/// market account gains stake + market cost; the pool of that side and the position's
/// amount of that side grow by the stake and nothing else in them changes.
pub fn bet_ok(env: &mut Env, bettor: &Keypair, mint: &Address, side: u8, amount: u64) -> TxOk {
    let me = bettor.pubkey();
    let market_addr = market_address(mint);
    let position_addr = position_address(&market_addr, &me);
    let (market_cost, position_cost) = bet_extra_costs(env, mint, &me);
    let market_before = try_market(env, mint);
    let position_before = try_position(env, mint, &me);
    let bettor_held = balance(env, &me);
    let market_held = balance(env, &market_addr);
    let position_held = balance(env, &position_addr);

    let tx = bet(env, bettor, mint, side, amount)
        .unwrap_or_else(|e| panic!("bet of {} on side {side} failed:\n{e:?}", sol(amount)));

    assert_eq!(
        bettor_held - balance(env, &me),
        amount + market_cost + position_cost + tx.fee,
        "the bettor must pay exactly stake + market cost + position rent + network fee"
    );
    assert_eq!(balance(env, &market_addr), market_held + market_cost + amount, "market lamports");
    assert_eq!(balance(env, &position_addr), position_held + position_cost, "position lamports");

    let m = market(env, mint);
    let p = position(env, mint, &me);
    let (yes0, no0) = market_before.as_ref().map(|m| (m.yes_pool, m.no_pool)).unwrap_or((0, 0));
    let (py0, pn0) = position_before.as_ref().map(|p| (p.yes_amount, p.no_amount)).unwrap_or((0, 0));
    let (dy, dn) = if side == YES { (amount, 0) } else { (0, amount) };
    assert_eq!((m.yes_pool, m.no_pool), (yes0 + dy, no0 + dn), "pools after the bet");
    assert_eq!((p.yes_amount, p.no_amount), (py0 + dy, pn0 + dn), "position after the bet");
    if let Some(before) = market_before {
        assert_eq!(MarketAccount { yes_pool: m.yes_pool, no_pool: m.no_pool, ..before }, m, "only a pool changed");
    }
    assert_eq!((p.market, p.owner), (market_addr, me));

    // Exactly one BetPlaced event, with the fields of DESIGN 2.12.
    let mut expected = Vec::with_capacity(137);
    expected.extend_from_slice(&anchor_event_discriminator("BetPlaced"));
    expected.extend_from_slice(market_addr.as_ref());
    expected.extend_from_slice(mint.as_ref());
    expected.extend_from_slice(me.as_ref());
    expected.push(side);
    expected.extend_from_slice(&amount.to_le_bytes());
    expected.extend_from_slice(&m.yes_pool.to_le_bytes());
    expected.extend_from_slice(&m.no_pool.to_le_bytes());
    expected.extend_from_slice(&now(env).to_le_bytes());
    assert_eq!(dumfun::log_events(&tx), vec![expected], "the BetPlaced event of DESIGN 2.12, and no other event");
    tx
}

/// The amount `claim` pays, by the table of DESIGN 2.6 (in u128, independent of payout.rs):
/// YES won: yes_amount + floor(yes_amount x no_pool / yes_pool); NO won: the mirror;
/// cancelled (3, 4): yes_amount + no_amount.
pub fn payout_by_table(state: u8, yes_amount: u64, no_amount: u64, yes_pool: u64, no_pool: u64) -> u64 {
    let winner = |stake: u64, own_pool: u64, other_pool: u64| -> u64 {
        if stake == 0 {
            return 0;
        }
        let share = stake as u128 * other_pool as u128 / own_pool as u128;
        u64::try_from(stake as u128 + share).expect("payout fits in u64")
    };
    match state {
        STATE_YES_WON => winner(yes_amount, yes_pool, no_pool),
        STATE_NO_WON => winner(no_amount, no_pool, yes_pool),
        STATE_CANCELLED_ONE_SIDED | STATE_CANCELLED_HALTED => yes_amount + no_amount,
        other => panic!("no payout for market state {other}"),
    }
}

/// `claim` that must succeed, then checks: the owner received the amount of DESIGN 2.6
/// plus every lamport of the position (its rent) minus the network fee; the market lost
/// exactly the amount; `paid_out` grew by it and nothing else in the market changed; the
/// position is gone. Returns the amount and the transaction.
pub fn claim_ok(env: &mut Env, owner: &Keypair, mint: &Address) -> (u64, TxOk) {
    let me = owner.pubkey();
    let market_addr = market_address(mint);
    let position_addr = position_address(&market_addr, &me);
    let m = market(env, mint);
    let p = position(env, mint, &me);
    let amount = payout_by_table(m.state, p.yes_amount, p.no_amount, m.yes_pool, m.no_pool);
    let owner_held = balance(env, &me);
    let market_held = balance(env, &market_addr);
    let position_held = balance(env, &position_addr);

    let tx = claim(env, owner, mint).unwrap_or_else(|e| panic!("claim failed:\n{e:?}"));

    assert_eq!(
        balance(env, &me) + tx.fee,
        owner_held + amount + position_held,
        "the owner must receive the amount of DESIGN 2.6 plus the position's rent"
    );
    assert_eq!(balance(env, &market_addr), market_held - amount, "market lamports after claim");
    assert_eq!(balance(env, &position_addr), 0, "the position must be closed");
    assert!(try_position(env, mint, &me).is_none(), "the position must be closed");
    assert_eq!(market(env, mint), MarketAccount { paid_out: m.paid_out + amount, ..m });

    // Exactly one Claimed event, with the fields of DESIGN 2.12.
    let mut expected = Vec::with_capacity(80);
    expected.extend_from_slice(&anchor_event_discriminator("Claimed"));
    expected.extend_from_slice(market_addr.as_ref());
    expected.extend_from_slice(me.as_ref());
    expected.extend_from_slice(&amount.to_le_bytes());
    assert_eq!(dumfun::log_events(&tx), vec![expected], "the Claimed event of DESIGN 2.12, and no other event");
    (amount, tx)
}

// ---------------------------------------------------------------------------------------
// Reading this program's accounts (offsets of DESIGN 2.4)
// ---------------------------------------------------------------------------------------

/// `Market`, decoded from its raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketAccount {
    pub discriminator: [u8; 8],
    pub mint: Address,
    pub created_at: i64,
    pub yes_pool: u64,
    pub no_pool: u64,
    pub paid_out: u64,
    pub settled_at: i64,
    pub state: u8,
    pub bump: u8,
    pub half_sold_seen: u8,
    pub halt_seen: u8,
    pub reserved: [u8; 28],
}

/// Decodes 112 bytes by the offsets of DESIGN 2.4 (checks only the length).
pub fn decode_market(d: &[u8]) -> Result<MarketAccount, String> {
    if d.len() != MARKET_SIZE {
        return Err(format!("market data is {} bytes, expected {MARKET_SIZE}", d.len()));
    }
    Ok(MarketAccount {
        discriminator: d[0..8].try_into().unwrap(),
        mint: read_address(d, 8),
        created_at: read_u64(d, 40) as i64,
        yes_pool: read_u64(d, 48),
        no_pool: read_u64(d, 56),
        paid_out: read_u64(d, 64),
        settled_at: read_u64(d, 72) as i64,
        state: d[80],
        bump: d[81],
        half_sold_seen: d[82],
        halt_seen: d[83],
        reserved: d[84..112].try_into().unwrap(),
    })
}

/// The market at `address`: `None` when there is no market account there (nothing, or only
/// SOL that somebody sent to the address). Panics when the account is there but is not a
/// genuine market (owner, size, discriminator).
pub fn read_market_at(env: &Env, address: &Address) -> Option<MarketAccount> {
    let account = env.svm.get_account(address)?;
    if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() {
        return None;
    }
    assert_eq!(account.owner, gm_program_id(), "market {address} has the wrong owner");
    let m = decode_market(&account.data).unwrap_or_else(|e| panic!("market {address}: {e}"));
    assert_eq!(m.discriminator, MARKET_DISCRIMINATOR, "market {address}: wrong discriminator");
    Some(m)
}

pub fn try_market(env: &Env, mint: &Address) -> Option<MarketAccount> {
    read_market_at(env, &market_address(mint))
}

/// The market of `mint`; panics when it does not exist.
pub fn market(env: &Env, mint: &Address) -> MarketAccount {
    try_market(env, mint).unwrap_or_else(|| panic!("there is no market account for mint {mint}"))
}

/// `Position`, decoded from its raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionAccount {
    pub discriminator: [u8; 8],
    pub market: Address,
    pub owner: Address,
    pub yes_amount: u64,
    pub no_amount: u64,
    pub bump: u8,
}

/// Decodes 89 bytes by the offsets of DESIGN 2.4 (checks only the length).
pub fn decode_position(d: &[u8]) -> Result<PositionAccount, String> {
    if d.len() != POSITION_SIZE {
        return Err(format!("position data is {} bytes, expected {POSITION_SIZE}", d.len()));
    }
    Ok(PositionAccount {
        discriminator: d[0..8].try_into().unwrap(),
        market: read_address(d, 8),
        owner: read_address(d, 40),
        yes_amount: read_u64(d, 72),
        no_amount: read_u64(d, 80),
        bump: d[88],
    })
}

/// The position at `address`: `None` when there is none (never created, closed by
/// `claim`, or only SOL sent to the address). Panics when the account is there but is not
/// a genuine position.
pub fn read_position_at(env: &Env, address: &Address) -> Option<PositionAccount> {
    let account = env.svm.get_account(address)?;
    if account.owner == SYSTEM_PROGRAM_ID && account.data.is_empty() {
        return None;
    }
    assert_eq!(account.owner, gm_program_id(), "position {address} has the wrong owner");
    let p = decode_position(&account.data).unwrap_or_else(|e| panic!("position {address}: {e}"));
    assert_eq!(p.discriminator, POSITION_DISCRIMINATOR, "position {address}: wrong discriminator");
    Some(p)
}

pub fn try_position(env: &Env, mint: &Address, owner: &Address) -> Option<PositionAccount> {
    read_position_at(env, &position_of(mint, owner))
}

/// `owner`'s position in the market of `mint`; panics when it does not exist.
pub fn position(env: &Env, mint: &Address, owner: &Address) -> PositionAccount {
    try_position(env, mint, owner)
        .unwrap_or_else(|| panic!("{owner} has no position in the market of {mint}"))
}

// ---------------------------------------------------------------------------------------
// Reading the launchpad (offsets of DESIGN 2.5). The kit's `dumfun::curve_state` and
// `dumfun::config` decode every field; these decode only what this program reads.
// ---------------------------------------------------------------------------------------

/// The fields of a `BondingCurve` that DESIGN 2.5 names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurveFields {
    pub owner: Address,
    pub size: usize,
    pub discriminator: [u8; 8],
    pub mint: Address,
    pub real_token_reserves: u64,
    pub created_at: i64,
    pub completed_at: i64,
    pub bump: u8,
}

/// The curve of `mint` at `curve_address(mint)`; panics when it does not exist.
pub fn curve_fields(env: &Env, mint: &Address) -> CurveFields {
    let address = curve_address(mint);
    let account = env
        .svm
        .get_account(&address)
        .unwrap_or_else(|| panic!("bonding curve {address} does not exist"));
    let d = &account.data;
    assert!(d.len() >= 147, "bonding curve {address} is only {} bytes", d.len());
    CurveFields {
        owner: account.owner,
        size: d.len(),
        discriminator: d[0..8].try_into().unwrap(),
        mint: read_address(d, 8),
        real_token_reserves: read_u64(d, 80),
        created_at: read_u64(d, 122) as i64,
        completed_at: read_u64(d, 130) as i64,
        bump: d[146],
    }
}

/// The fields of the launchpad's `Config` that DESIGN 2.5 names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigFields {
    pub owner: Address,
    pub size: usize,
    pub discriminator: [u8; 8],
    pub paused_at: i64,
    pub graduation_hold_until: i64,
}

impl ConfigFields {
    /// Halt evidence of DESIGN 2.5 for a token created at `created_at`.
    pub fn shows_halt(&self, created_at: i64) -> bool {
        self.paused_at >= created_at || self.graduation_hold_until > created_at
    }
}

/// The launchpad's `Config` at `launchpad_config_address()`.
pub fn config_fields(env: &Env) -> ConfigFields {
    let address = launchpad_config_address();
    let account = env
        .svm
        .get_account(&address)
        .unwrap_or_else(|| panic!("launchpad config {address} does not exist"));
    let d = &account.data;
    assert!(d.len() >= 237, "launchpad config {address} is only {} bytes", d.len());
    ConfigFields {
        owner: account.owner,
        size: d.len(),
        discriminator: d[0..8].try_into().unwrap(),
        paused_at: read_u64(d, 149) as i64,
        graduation_hold_until: read_u64(d, 229) as i64,
    }
}

/// THE ONE SHORTCUT DESIGN 3.2 PERMITS: writes `real_token_reserves` (offset 80) into the
/// sandbox's copy of the genuine curve of `mint`, because trades cannot hit an exact number
/// of unsold tokens. Use it only for the tests on the exact "half" limit (two in bet, one in observe). Nothing else
/// in the account changes.
pub fn write_real_token_reserves(env: &mut Env, mint: &Address, value: u64) {
    let address = curve_address(mint);
    let mut account = env
        .svm
        .get_account(&address)
        .unwrap_or_else(|| panic!("bonding curve {address} does not exist"));
    assert_eq!(account.owner, LAUNCHPAD_ID, "only a genuine curve may be written");
    assert_eq!(account.data.len(), CURVE_SIZE, "only a genuine curve may be written");
    assert_eq!(account.data[..8], CURVE_DISCRIMINATOR, "only a genuine curve may be written");
    assert_eq!(read_address(&account.data, 8), *mint, "only a genuine curve may be written");
    account.data[80..88].copy_from_slice(&value.to_le_bytes());
    env.svm
        .set_account(address, account)
        .unwrap_or_else(|e| panic!("cannot write bonding curve {address}: {e}"));
}

// ---------------------------------------------------------------------------------------
// Clock, wallets, balances, rent
// ---------------------------------------------------------------------------------------

/// The cluster clock (`Clock.unix_timestamp`).
pub fn now(env: &Env) -> i64 {
    unix_timestamp(&env.svm)
}

/// Moves the clock to `unix_time` (never backwards); slots follow at 5 per second.
pub fn warp_to(env: &mut Env, unix_time: i64) {
    warp_to_timestamp(&mut env.svm, unix_time)
}

/// Moves the clock forward by `seconds`.
pub fn warp_by(env: &mut Env, seconds: u64) {
    warp_seconds(&mut env.svm, seconds)
}

/// A fresh keypair holding `lamports`.
pub fn wallet(env: &mut Env, lamports: u64) -> Keypair {
    funded_keypair(&mut env.svm, lamports)
}

/// Lamports of an account (0 when it does not exist).
pub fn balance(env: &Env, address: &Address) -> u64 {
    lamports(&env.svm, address)
}

/// Tokens of `mint` in `owner`'s associated token account (0 when it does not exist).
pub fn tokens_of(env: &Env, owner: &Address, mint: &Address) -> u64 {
    token_amount_or_zero(&env.svm, &ata(owner, mint))
}

/// Rent-exempt minimum of `bytes` at the sandbox's current rent price.
pub fn rent_for(env: &Env, bytes: usize) -> u64 {
    rent_exempt_minimum(&env.svm, bytes)
}

/// Rent of a position (89 bytes) at the current price.
pub fn position_rent(env: &Env) -> u64 {
    rent_for(env, POSITION_SIZE)
}

/// What creating a market costs its first bettor when nobody sent SOL to its address:
/// the larger of the rent of 112 bytes and MARKET_RESERVE (DESIGN 2.4).
pub fn market_creation_cost(env: &Env) -> u64 {
    rent_for(env, MARKET_SIZE).max(MARKET_RESERVE)
}

// ---------------------------------------------------------------------------------------
// Launchpad actions: real launchpad instructions, one call each
// ---------------------------------------------------------------------------------------

fn fee_bps_now(env: &Env) -> u16 {
    dumfun::config(&env.svm).fee_bps
}

fn reserves_now(env: &Env, mint: &Address) -> curve::Reserves {
    dumfun::curve_state(&env.svm, mint).reserves()
}

/// The launchpad's own quote for a purchase of `sol_in` lamports right now.
pub fn quote_buy_now(env: &Env, mint: &Address, sol_in: u64) -> Result<curve::BuyQuote, curve::CurveError> {
    curve::quote_buy(reserves_now(env, mint), sol_in, fee_bps_now(env))
}

/// A token just created by [`create_token`].
pub struct Launched {
    pub mint: Address,
    /// The curve's `created_at` (equal to the clock at creation).
    pub created_at: i64,
    pub tx: TxOk,
    /// The quote of the purchase made in the same transaction, if any.
    pub first_buy: Option<curve::BuyQuote>,
}

/// The instructions of a launch: compute limit 1,000,000, `create_token` (standard
/// accounts and metadata), and with `first_buy` the creator's token account and a buy of
/// that many lamports. Signers: the creator and the mint keypair. Push more instructions
/// (e.g. a bet) to put them in the same transaction.
pub fn ixs_create_token(creator: &Address, mint: &Address, first_buy: Option<u64>) -> Vec<Instruction> {
    let mut ixs = vec![
        ix_compute_unit_limit(1_000_000),
        dumfun::ix_create_token(
            &dumfun::CreateTokenAccounts::standard(creator, mint),
            "Test Token",
            "TEST",
            "https://example.invalid/test.json",
        ),
    ];
    if let Some(sol_in) = first_buy {
        ixs.extend(ixs_buy(creator, mint, sol_in, 0));
    }
    ixs
}

/// Creates a token (a fresh mint) at the current time, optionally with a first purchase
/// of `first_buy` lamports by the creator in the same transaction.
pub fn create_token(env: &mut Env, creator: &Keypair, first_buy: Option<u64>) -> Launched {
    let mint_keypair = Keypair::new();
    let mint = mint_keypair.pubkey();
    let fee_bps = fee_bps_now(env);
    let quote = first_buy.map(|sol_in| {
        curve::quote_buy(curve::Reserves::initial(), sol_in, fee_bps)
            .unwrap_or_else(|e| panic!("a first buy of {sol_in} lamports cannot be quoted: {e:?}"))
    });
    let mut ixs = ixs_create_token(&creator.pubkey(), &mint, None);
    if let (Some(sol_in), Some(q)) = (first_buy, quote) {
        ixs.extend(ixs_buy(&creator.pubkey(), &mint, sol_in, q.tokens_out));
    }
    let tx = send(env, &ixs, creator, &[&mint_keypair])
        .unwrap_or_else(|e| panic!("create_token failed:\n{e:?}"));
    let c = curve_fields(env, &mint);
    assert_eq!(c.created_at, now(env), "created_at is the clock at creation");
    if let Some(q) = quote {
        assert_eq!(tokens_of(env, &creator.pubkey(), &mint), q.tokens_out);
        assert_eq!(c.real_token_reserves, q.reserves_after.real_token);
    }
    Launched { mint, created_at: c.created_at, tx, first_buy: quote }
}

/// A purchase made by one of the buy helpers.
pub struct Bought {
    pub tx: TxOk,
    /// The `sol_in` budget sent.
    pub budget: u64,
    /// The launchpad's quote, which the purchase matched exactly.
    pub quote: curve::BuyQuote,
    /// Rent of the buyer's token account, when this purchase created it (else 0).
    pub ata_rent: u64,
}

impl Bought {
    /// Every lamport the buyer's wallet lost: curve price + launchpad fee + token account
    /// rent (if created) + network fee.
    pub fn spent(&self) -> u64 {
        self.quote.sol_to_curve + self.quote.fee + self.ata_rent + self.tx.fee
    }
}

/// The buyer's token account (created if missing) and a launchpad `buy`.
pub fn ixs_buy(buyer: &Address, mint: &Address, sol_in: u64, min_tokens_out: u64) -> Vec<Instruction> {
    vec![
        ix_create_ata_idempotent(buyer, buyer, mint),
        dumfun::ix_buy(&dumfun::TradeAccounts::standard(buyer, mint), sol_in, min_tokens_out),
    ]
}

/// Buys for `sol_in` lamports (budget, fee included) and checks the wallet, the tokens
/// and the curve against the launchpad's formula.
pub fn buy_sol(env: &mut Env, buyer: &Keypair, mint: &Address, sol_in: u64) -> Bought {
    let quote = quote_buy_now(env, mint, sol_in)
        .unwrap_or_else(|e| panic!("a buy of {} cannot be quoted: {e:?}", sol(sol_in)));
    let me = buyer.pubkey();
    let token_account = ata(&me, mint);
    let ata_rent = if balance(env, &token_account) == 0 {
        rent_for(env, TOKEN_ACCOUNT_LEN)
    } else {
        0
    };
    let lamports_before = balance(env, &me);
    let tokens_before = tokens_of(env, &me, mint);
    let tx = send(env, &ixs_buy(&me, mint, sol_in, quote.tokens_out), buyer, &[])
        .unwrap_or_else(|e| panic!("buy of {} failed:\n{e:?}", sol(sol_in)));
    let bought = Bought { tx, budget: sol_in, quote, ata_rent };
    assert_eq!(lamports_before - balance(env, &me), bought.spent(), "buyer's lamports");
    assert_eq!(tokens_of(env, &me, mint) - tokens_before, quote.tokens_out, "buyer's tokens");
    assert_eq!(
        curve_fields(env, mint).real_token_reserves,
        quote.reserves_after.real_token,
        "curve tokens left"
    );
    bought
}

/// A budget no purchase on a fresh curve needs (the whole curve costs about 86 SOL).
const BUDGET_CEILING: u64 = 1_000 * SOL;

/// Smallest budget in 1..=BUDGET_CEILING for which `pred(quote)` holds (pred must be
/// monotone in the budget); `None` when none does.
fn smallest_budget(env: &Env, mint: &Address, pred: impl Fn(&curve::BuyQuote) -> bool) -> Option<u64> {
    let r = reserves_now(env, mint);
    let fee_bps = fee_bps_now(env);
    let holds = |sol_in: u64| match curve::quote_buy(r, sol_in, fee_bps) {
        Ok(q) => pred(&q),
        Err(curve::CurveError::AmountTooSmall) | Err(curve::CurveError::ZeroAmount) => false,
        Err(e) => panic!("quote of {sol_in} lamports failed: {e:?}"),
    };
    if !holds(BUDGET_CEILING) {
        return None;
    }
    let (mut lo, mut hi) = (0u64, BUDGET_CEILING); // holds(lo) is false, holds(hi) is true
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if holds(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// Buys so that at least `target` tokens stay on the curve, as few as a real purchase can
/// leave (the largest budget that still leaves `target`). `None` when no purchase fits
/// (the curve already holds `target` or fewer, or the smallest purchase goes below it).
pub fn buy_until_left(env: &mut Env, buyer: &Keypair, mint: &Address, target: u64) -> Option<Bought> {
    assert!(target > 0, "use sell_out to buy everything");
    if reserves_now(env, mint).real_token <= target {
        return None;
    }
    // The first budget that goes below the target, minus one lamport.
    let below = smallest_budget(env, mint, |q| q.reserves_after.real_token < target)
        .expect("a large enough budget always goes below a positive target");
    let budget = below - 1;
    match quote_buy_now(env, mint, budget) {
        Ok(q) if q.tokens_out > 0 && q.reserves_after.real_token >= target => {
            Some(buy_sol(env, buyer, mint, budget))
        }
        _ => None,
    }
}

/// The smallest purchase that leaves fewer than `target` tokens on the curve, without
/// selling it out. Panics when that is impossible.
pub fn buy_until_below(env: &mut Env, buyer: &Keypair, mint: &Address, target: u64) -> Bought {
    assert!(
        reserves_now(env, mint).real_token >= target,
        "the curve already holds fewer than {target} tokens"
    );
    let budget = smallest_budget(env, mint, |q| q.reserves_after.real_token < target)
        .expect("a large enough budget always goes below the target");
    let q = quote_buy_now(env, mint, budget).unwrap();
    assert!(!q.completes, "only a sell-out leaves fewer than {target} tokens");
    buy_sol(env, buyer, mint, budget)
}

/// The sell-out: buys every token left on the curve with the smallest budget that does it.
/// The buyer needs about `budget` lamports (fee included).
pub fn sell_out(env: &mut Env, buyer: &Keypair, mint: &Address) -> Bought {
    let budget = smallest_budget(env, mint, |q| q.completes).expect("the curve is not sold out yet");
    let bought = buy_sol(env, buyer, mint, budget);
    let c = curve_fields(env, mint);
    assert!(bought.quote.completes && c.real_token_reserves == 0, "the curve is sold out");
    assert!(c.completed_at != 0, "completed_at is set");
    bought
}

/// A sale made by [`sell_tokens`].
pub struct Sold {
    pub tx: TxOk,
    pub quote: curve::SellQuote,
}

/// A launchpad `sell` of `tokens` from the seller's associated token account.
pub fn ix_sell_tokens(seller: &Address, mint: &Address, tokens: u64, min_sol_out: u64) -> Instruction {
    dumfun::ix_sell(&dumfun::TradeAccounts::standard(seller, mint), tokens, min_sol_out)
}

/// Sells `tokens` back to the curve and checks the wallet and tokens against the formula.
pub fn sell_tokens(env: &mut Env, seller: &Keypair, mint: &Address, tokens: u64) -> Sold {
    let quote = curve::quote_sell(reserves_now(env, mint), tokens, fee_bps_now(env))
        .unwrap_or_else(|e| panic!("a sale of {tokens} tokens cannot be quoted: {e:?}"));
    let me = seller.pubkey();
    let lamports_before = balance(env, &me);
    let tokens_before = tokens_of(env, &me, mint);
    let tx = send(env, &[ix_sell_tokens(&me, mint, tokens, quote.sol_to_seller)], seller, &[])
        .unwrap_or_else(|e| panic!("sale of {tokens} tokens failed:\n{e:?}"));
    assert_eq!(balance(env, &me) + tx.fee, lamports_before + quote.sol_to_seller, "seller's lamports");
    assert_eq!(tokens_before - tokens_of(env, &me, mint), tokens, "seller's tokens");
    Sold { tx, quote }
}

/// The launchpad's `migrate` of a sold-out curve into a real Raydium CPMM pool (fee tier
/// 0, 600,000 compute units). The payer pays the network fee; the rent it fronts comes
/// back in the same transaction. Raydium opens the pool one second later.
pub fn migrate_to_raydium(env: &mut Env, payer: &Keypair, mint: &Address) -> TxOk {
    let tx = dumfun::migrate(&mut env.svm, payer, mint)
        .unwrap_or_else(|e| panic!("migrate failed:\n{e:?}"));
    assert!(dumfun::curve_state(&env.svm, mint).migrated, "the curve is migrated");
    tx
}

/// `(wSOL, tokens)` the token's Raydium pool prices with (vault balances minus the fees
/// Raydium has booked for itself).
pub fn pool_reserves(env: &Env, mint: &Address) -> (u64, u64) {
    let keys = dumfun::pool_keys(mint, &raydium::AMM_CONFIG_0);
    (
        raydium::reserve_of(&env.svm, &keys, &WSOL_MINT),
        raydium::reserve_of(&env.svm, &keys, mint),
    )
}

/// Raydium's quote for selling `tokens_in` into the token's pool right now.
pub fn pool_quote_sell(env: &Env, mint: &Address, tokens_in: u64) -> raydium::SwapQuote {
    let (sol_reserve, token_reserve) = pool_reserves(env, mint);
    let cfg = raydium::amm_config(&env.svm, &raydium::AMM_CONFIG_0);
    raydium::quote_swap_base_input(tokens_in, token_reserve, sol_reserve, &cfg)
}

/// Selling `tokens_in` into the pool and unwrapping the proceeds: the trader's wallet
/// ends with `+ amount_out` lamports (less the network fee) and no wSOL account.
pub fn ixs_pool_sell(trader: &Address, mint: &Address, tokens_in: u64, min_lamports_out: u64) -> Vec<Instruction> {
    let keys = dumfun::pool_keys(mint, &raydium::AMM_CONFIG_0);
    let wsol = ata(trader, &WSOL_MINT);
    vec![
        ix_create_ata_idempotent(trader, trader, &WSOL_MINT),
        raydium::ix_swap_base_input(
            trader,
            &keys,
            &ata(trader, mint),
            &wsol,
            mint,
            &WSOL_MINT,
            &TOKEN_PROGRAM_ID,
            &TOKEN_PROGRAM_ID,
            tokens_in,
            min_lamports_out,
        ),
        ix_close_token_account(&wsol, trader, trader),
    ]
}

/// A sale made by [`pool_sell`].
pub struct PoolSold {
    pub tx: TxOk,
    pub quote: raydium::SwapQuote,
}

/// Sells `tokens_in` into the token's Raydium pool and checks the wallet against
/// Raydium's formula. The trader must not hold a wSOL account already.
pub fn pool_sell(env: &mut Env, trader: &Keypair, mint: &Address, tokens_in: u64) -> PoolSold {
    let quote = pool_quote_sell(env, mint, tokens_in);
    let me = trader.pubkey();
    let lamports_before = balance(env, &me);
    let tokens_before = tokens_of(env, &me, mint);
    let tx = send(env, &ixs_pool_sell(&me, mint, tokens_in, quote.amount_out), trader, &[])
        .unwrap_or_else(|e| panic!("pool sale of {tokens_in} tokens failed:\n{e:?}"));
    assert_eq!(balance(env, &me) + tx.fee, lamports_before + quote.amount_out, "trader's lamports");
    assert_eq!(tokens_before - tokens_of(env, &me, mint), tokens_in, "trader's tokens");
    PoolSold { tx, quote }
}

fn admin_send(env: &mut Env, ix: Instruction, what: &str) -> TxOk {
    send_tx(&mut env.svm, &[ix], &env.admin, &[])
        .unwrap_or_else(|e| panic!("launchpad {what} failed:\n{e:?}"))
}

/// The admin pauses the launchpad (in force at once).
pub fn pause(env: &mut Env) -> TxOk {
    let ix = dumfun::ix_set_paused(&env.admin.pubkey(), true);
    admin_send(env, ix, "pause")
}

/// The admin lifts the pause; trading resumes at the returned time (one hour later, or
/// when the pause would have lapsed). The clock does not move.
pub fn schedule_unpause(env: &mut Env) -> i64 {
    let ix = dumfun::ix_set_paused(&env.admin.pubkey(), false);
    admin_send(env, ix, "unpause");
    dumfun::config(&env.svm).resume_at
}

/// The admin lifts the pause and the clock moves to the moment trading resumes.
pub fn unpause_and_wait(env: &mut Env) -> TxOk {
    dumfun::unpause_and_wait(&mut env.svm, &env.admin)
        .unwrap_or_else(|e| panic!("launchpad unpause failed:\n{e:?}"))
}

/// The admin puts graduations on hold; returns `graduation_hold_until`.
pub fn hold_by_admin(env: &mut Env) -> i64 {
    let ix = dumfun::ix_hold_graduations(&env.admin.pubkey());
    admin_send(env, ix, "hold_graduations (admin)");
    dumfun::config(&env.svm).graduation_hold_until
}

/// The guardian puts graduations on hold; returns `graduation_hold_until`.
pub fn hold_by_guardian(env: &mut Env) -> i64 {
    let ix = dumfun::ix_hold_graduations(&env.guardian.pubkey());
    send_tx(&mut env.svm, &[ix], &env.guardian, &[])
        .unwrap_or_else(|e| panic!("launchpad hold_graduations (guardian) failed:\n{e:?}"));
    dumfun::config(&env.svm).graduation_hold_until
}

/// The admin releases a graduation hold (`graduation_hold_until` becomes 0).
pub fn release_hold(env: &mut Env) -> TxOk {
    let ix = dumfun::ix_release_graduations(&env.admin.pubkey());
    admin_send(env, ix, "release_graduations")
}

/// The admin sets the launchpad's trading fee (0 to 200 basis points).
pub fn set_launchpad_fee(env: &mut Env, fee_bps: u16) -> TxOk {
    let ix = dumfun::ix_set_fee_bps(&env.admin.pubkey(), fee_bps);
    admin_send(env, ix, "set_fee_bps")
}

/// The admin sets the launchpad's migration fee in lamports (at most 1 SOL).
pub fn set_launchpad_migration_fee(env: &mut Env, lamports: u64) -> TxOk {
    let ix = dumfun::ix_set_migration_fee(&env.admin.pubkey(), lamports);
    admin_send(env, ix, "set_migration_fee")
}
