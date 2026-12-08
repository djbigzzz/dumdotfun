//! Reading the launchpad (DESIGN.md 2.5).
//!
//! This module is the only code in the program that touches a launchpad account. It
//! borrows their data read-only: the program never writes to the launchpad and never
//! calls it.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::program_memory::sol_memcmp;

use crate::errors::MarketError;
use crate::state::{LAUNCHPAD_CONFIG, LAUNCHPAD_ID};

/// Seed prefix of a token's `BondingCurve` account in the launchpad:
/// `["bonding_curve", mint]`.
const BONDING_CURVE_SEED: &[u8] = b"bonding_curve";

/// Exact size of the launchpad's `BondingCurve` account.
const CURVE_LEN: usize = 220;
/// sha256("account:BondingCurve")[..8]
const CURVE_DISCRIMINATOR: [u8; 8] = [0x17, 0xb7, 0xf8, 0x37, 0x60, 0xd8, 0xac, 0x60];
/// `mint: Pubkey`
const CURVE_MINT_OFFSET: usize = 8;
/// `real_token_reserves: u64`: curve tokens still unsold.
const CURVE_REAL_TOKEN_RESERVES_OFFSET: usize = 80;
/// `created_at: i64`
const CURVE_CREATED_AT_OFFSET: usize = 122;
/// `completed_at: i64`: time of the first sell-out; 0 until then; never reset.
const CURVE_COMPLETED_AT_OFFSET: usize = 130;
/// `bump: u8`: the canonical bump of the curve's own address.
const CURVE_BUMP_OFFSET: usize = 146;

/// Exact size of the launchpad's `Config` account.
const CONFIG_LEN: usize = 277;
/// sha256("account:Config")[..8]
const CONFIG_DISCRIMINATOR: [u8; 8] = [0x9b, 0x0c, 0xaa, 0xe0, 0x1e, 0xfa, 0xcc, 0x82];
/// `paused_at: i64`: when the current or most recent pause began; 0 if there never was one.
const CONFIG_PAUSED_AT_OFFSET: usize = 149;
/// `graduation_hold_until: i64`: end of the graduation hold; 0 when there is none.
const CONFIG_GRADUATION_HOLD_UNTIL_OFFSET: usize = 229;

/// The three fields this program reads from a token's `BondingCurve`, and nothing else.
/// `complete`, `migrated` and `migrated_at` are not read on purpose (DESIGN.md 2.5).
pub struct Curve {
    pub real_token_reserves: u64,
    pub created_at: i64,
    pub completed_at: i64,
}

/// The two fields this program reads from the launchpad's `Config`, and nothing else.
pub struct Settings {
    pub paused_at: i64,
    pub graduation_hold_until: i64,
}

impl Settings {
    /// Halt evidence for a token created at `created_at`: the latest pause began at or
    /// after the token's creation, or a graduation hold ends after it.
    pub fn show_halt(&self, created_at: i64) -> bool {
        self.paused_at >= created_at || self.graduation_hold_until > created_at
    }
}

/// Whether two addresses are equal, compared with the memcmp system call. That call takes
/// pointers, so each pinned address stays in the binary as 32 plain bytes and a build can
/// be checked for the addresses it was made with.
fn same_key(a: &Pubkey, b: &Pubkey) -> bool {
    sol_memcmp(a.as_ref(), b.as_ref(), 32) == 0
}

/// Eight bytes at `offset`. Callers have checked the exact length of `data` first.
fn bytes8(data: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&data[offset..offset + 8]);
    out
}

/// Accepts `account` as the launchpad's genuine `BondingCurve` of `mint` and returns the
/// fields read from it. Any failure gives `InvalidCurve`.
///
/// Why these five checks are enough: only the launchpad can write to an account it owns;
/// it creates a `BondingCurve` only in `create_token`, at exactly this address, for a mint
/// that did not exist before; and it has no instruction that closes, moves or resets one.
pub fn read_curve(account: &AccountInfo, mint: &Pubkey) -> Result<Curve> {
    // 1. Owned by the launchpad.
    require!(
        same_key(account.owner, &LAUNCHPAD_ID),
        MarketError::InvalidCurve
    );
    let data = account
        .try_borrow_data()
        .map_err(|_| error!(MarketError::InvalidCurve))?;
    // 2. Exactly 220 bytes.
    require!(data.len() == CURVE_LEN, MarketError::InvalidCurve);
    // 3. The BondingCurve discriminator.
    require!(data[..8] == CURVE_DISCRIMINATOR, MarketError::InvalidCurve);
    // 4. It is the curve of this mint.
    require!(
        data[CURVE_MINT_OFFSET..CURVE_MINT_OFFSET + 32] == mint.as_ref()[..],
        MarketError::InvalidCurve
    );
    // 5. Its address is the launchpad's address for this mint, with the bump it stores.
    let derived = Pubkey::create_program_address(
        &[
            BONDING_CURVE_SEED,
            mint.as_ref(),
            &[data[CURVE_BUMP_OFFSET]],
        ],
        &LAUNCHPAD_ID,
    )
    .map_err(|_| error!(MarketError::InvalidCurve))?;
    require!(same_key(&derived, account.key), MarketError::InvalidCurve);

    Ok(Curve {
        real_token_reserves: u64::from_le_bytes(bytes8(&data, CURVE_REAL_TOKEN_RESERVES_OFFSET)),
        created_at: i64::from_le_bytes(bytes8(&data, CURVE_CREATED_AT_OFFSET)),
        completed_at: i64::from_le_bytes(bytes8(&data, CURVE_COMPLETED_AT_OFFSET)),
    })
}

/// Accepts `account` as the launchpad's `Config` and returns the fields read from it. Any
/// failure gives `InvalidConfig`.
pub fn read_config(account: &AccountInfo) -> Result<Settings> {
    require!(
        same_key(account.key, &LAUNCHPAD_CONFIG),
        MarketError::InvalidConfig
    );
    require!(
        same_key(account.owner, &LAUNCHPAD_ID),
        MarketError::InvalidConfig
    );
    let data = account
        .try_borrow_data()
        .map_err(|_| error!(MarketError::InvalidConfig))?;
    require!(data.len() == CONFIG_LEN, MarketError::InvalidConfig);
    require!(
        data[..8] == CONFIG_DISCRIMINATOR,
        MarketError::InvalidConfig
    );

    Ok(Settings {
        paused_at: i64::from_le_bytes(bytes8(&data, CONFIG_PAUSED_AT_OFFSET)),
        graduation_hold_until: i64::from_le_bytes(bytes8(
            &data,
            CONFIG_GRADUATION_HOLD_UNTIL_OFFSET,
        )),
    })
}
