//! Constants (DESIGN.md 2.3) and the two account layouts (DESIGN.md 2.4).

use anchor_lang::prelude::*;

pub use crate::payout::{
    STATE_CANCELLED_HALTED, STATE_CANCELLED_ONE_SIDED, STATE_NO_WON, STATE_OPEN, STATE_YES_WON,
};

// ---------------------------------------------------------------------------------------
// Constants. All are fixed in the binary; no instruction changes any of them.
// ---------------------------------------------------------------------------------------

/// The launchpad program: the only program whose accounts are read.
#[cfg(not(feature = "devnet"))]
pub const LAUNCHPAD_ID: Pubkey = pubkey!("9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49");
#[cfg(feature = "devnet")]
pub const LAUNCHPAD_ID: Pubkey = pubkey!("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");

/// The launchpad's settings account: the address derived under `LAUNCHPAD_ID` from the
/// seed `"config"`.
#[cfg(not(feature = "devnet"))]
pub const LAUNCHPAD_CONFIG: Pubkey = pubkey!("2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U");
#[cfg(feature = "devnet")]
pub const LAUNCHPAD_CONFIG: Pubkey = pubkey!("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");

/// YES needs a sell-out less than this many seconds after the token's creation: 7 days.
/// A token created before `OLD_LIMIT_BEFORE` keeps `OLD_OUTCOME_SECONDS` instead; the
/// limit of one token is `outcome_seconds(created_at)`.
pub const OUTCOME_SECONDS: i64 = 604_800;
/// The limit before the change of 8 December 2026: 24 hours.
pub const OLD_OUTCOME_SECONDS: i64 = 86_400;
/// 8 December 2026, 17:00:00 UTC. A token created before this moment keeps the 24 hours
/// it was launched with; a token created at or after it has 7 days.
pub const OLD_LIMIT_BEFORE: i64 = 1_796_749_200;
/// Bets are taken for this many seconds after the token's creation.
pub const BETTING_SECONDS: i64 = 21_600;
/// Seconds to wait after the token's limit before a NO can be recorded.
pub const SETTLE_GRACE_SECONDS: i64 = 60;
/// Half of the curve, in token base units. Bets are taken only while at least this much
/// of the curve is unsold.
pub const MIN_TOKENS_LEFT: u64 = 396_550_000_000_000;
/// The most all bets on one side of one market add up to: 1 SOL.
pub const SIDE_CAP: u64 = 1_000_000_000;
/// The most one wallet stakes on one side of one market: 0.25 SOL.
pub const WALLET_SIDE_CAP: u64 = 250_000_000;
/// Smallest bet: 0.01 SOL.
pub const MIN_BET: u64 = 10_000_000;
/// Lamports a market account keeps for itself: the rent of 112 bytes at the highest rent
/// price (6,960 lamports per byte, charged on 112 + 128 bytes).
pub const MARKET_RESERVE: u64 = 1_670_400;

/// Values of the `side` argument of `bet`.
pub const SIDE_YES: u8 = 1;
pub const SIDE_NO: u8 = 2;

/// The limit of a token created at `created_at`: a sell-out counts for YES only less than
/// this many seconds after the token's creation. It depends on nothing but the creation
/// time, which the launchpad never changes, so a token's limit is the same for its whole
/// life.
pub const fn outcome_seconds(created_at: i64) -> i64 {
    if created_at < OLD_LIMIT_BEFORE {
        OLD_OUTCOME_SECONDS
    } else {
        OUTCOME_SECONDS
    }
}

/// Seed prefix of a market's address: `["market", mint]`.
pub const MARKET_SEED: &[u8] = b"market";
/// Seed prefix of a position's address: `["position", market, bettor]`.
pub const POSITION_SEED: &[u8] = b"position";

// ---------------------------------------------------------------------------------------
// Accounts. Borsh, little-endian, no padding; the field order below is the byte layout.
// ---------------------------------------------------------------------------------------

/// One per token, at `["market", mint]`. Holds the state of the market and all SOL staked
/// in it. Never closed.
#[account]
#[derive(InitSpace)]
pub struct Market {
    /// The token. All zero only in an account that `bet` has not filled in yet.
    pub mint: Pubkey,
    /// The token's creation time, copied from the launchpad when the market is created.
    pub created_at: i64,
    /// Lamports staked on YES.
    pub yes_pool: u64,
    /// Lamports staked on NO.
    pub no_pool: u64,
    /// Lamports paid out by `claim` so far.
    pub paid_out: u64,
    /// When the market left the open state; 0 before.
    pub settled_at: i64,
    /// 0 open; 1 YES won; 2 NO won; 3 cancelled, one side had no bets; 4 cancelled,
    /// launchpad halted.
    pub state: u8,
    /// The canonical bump of this account's address.
    pub bump: u8,
    /// 0, or 1 once the curve has been seen with less than half unsold. One-way.
    pub half_sold_seen: u8,
    /// 0, or 1 once a halt of the launchpad has been seen. One-way.
    pub halt_seen: u8,
    /// Zero.
    pub reserved: [u8; 28],
}

impl Market {
    pub const SIZE: usize = 8 + Market::INIT_SPACE;
}

/// One per bettor per market, at `["position", market, bettor]`. Exists from the bettor's
/// first bet until the bettor's `claim` closes it.
#[account]
#[derive(InitSpace)]
pub struct Position {
    /// The market.
    pub market: Pubkey,
    /// The bettor: the only address `claim` pays, and the only one that can send it. All
    /// zero only in an account that `bet` has not filled in yet.
    pub owner: Pubkey,
    /// Lamports this bettor staked on YES.
    pub yes_amount: u64,
    /// Lamports this bettor staked on NO.
    pub no_amount: u64,
    /// The canonical bump of this account's address.
    pub bump: u8,
}

impl Position {
    pub const SIZE: usize = 8 + Position::INIT_SPACE;
}

// The sizes are part of the interface (DESIGN.md 2.4): the build fails if a field changes
// them.
const _: () = assert!(Market::SIZE == 112);
const _: () = assert!(Position::SIZE == 89);
