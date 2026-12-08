//! Errors and events (DESIGN.md 2.12).

use anchor_lang::prelude::*;

/// Custom errors 6000 to 6015. The order is part of the interface: do not reorder.
#[error_code]
pub enum MarketError {
    #[msg("Side must be 1 (YES) or 2 (NO)")]
    InvalidSide,
    #[msg("The smallest bet is 0.01 SOL")]
    BetTooSmall,
    #[msg("This is not the launchpad's bonding curve account for this token")]
    InvalidCurve,
    #[msg("This is not the launchpad's settings account")]
    InvalidConfig,
    #[msg("The market is already settled")]
    MarketNotOpen,
    #[msg("Betting closed 6 hours after launch")]
    BettingClosedTime,
    #[msg("More than half of the curve has been sold: betting is closed")]
    BettingClosedProgress,
    #[msg("The curve has sold out: betting is closed")]
    BettingClosedSoldOut,
    #[msg("The launchpad was paused or on hold: betting is closed")]
    BettingClosedHalted,
    #[msg("This side would go above 1 SOL")]
    PoolFull,
    #[msg("One wallet can stake at most 0.25 SOL per side")]
    WalletCapReached,
    #[msg("The result is not known yet")]
    TooEarly,
    #[msg("The market is not settled yet")]
    NotSettled,
    #[msg("There is nothing new to record for this market")]
    NothingToMark,
    #[msg("Arithmetic overflow")]
    Overflow,
    #[msg("An internal safety check failed; nothing was changed")]
    InvariantViolated,
}

// Plain Anchor log events. The accounts are the truth; nothing depends on the events.

#[event]
pub struct BetPlaced {
    pub market: Pubkey,
    pub mint: Pubkey,
    pub bettor: Pubkey,
    /// 1 = YES, 2 = NO.
    pub side: u8,
    pub amount: u64,
    /// The pools after this bet.
    pub yes_pool: u64,
    pub no_pool: u64,
    pub timestamp: i64,
}

#[event]
pub struct MarketMarked {
    pub market: Pubkey,
    pub mint: Pubkey,
    /// The marks as they are now stored.
    pub half_sold_seen: u8,
    pub halt_seen: u8,
    pub timestamp: i64,
}

#[event]
pub struct MarketSettled {
    pub market: Pubkey,
    pub mint: Pubkey,
    /// 1 YES won, 2 NO won, 3 cancelled (one side empty), 4 cancelled (launchpad halted).
    pub state: u8,
    pub yes_pool: u64,
    pub no_pool: u64,
    /// The launchpad's `completed_at` as read by this `settle` (0 if never sold out).
    pub completed_at: i64,
    pub timestamp: i64,
}

#[event]
pub struct Claimed {
    pub market: Pubkey,
    pub owner: Pubkey,
    pub amount: u64,
}
