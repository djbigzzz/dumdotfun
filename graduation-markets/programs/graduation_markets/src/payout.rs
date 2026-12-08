//! Payout arithmetic (DESIGN.md 2.6 `claim`, 2.7).
//!
//! Plain integer code: no Solana type, no Anchor type, nothing from the rest of the crate.
//! `tests-math` compiles this very file by path, so the tested code and the on-chain code
//! cannot drift apart.

/// Values of `Market.state` (DESIGN.md 2.4).
pub const STATE_OPEN: u8 = 0;
pub const STATE_YES_WON: u8 = 1;
pub const STATE_NO_WON: u8 = 2;
/// Cancelled: one side had no bets.
pub const STATE_CANCELLED_ONE_SIDED: u8 = 3;
/// Cancelled: a halt of the launchpad was seen and the market would have ended NO.
pub const STATE_CANCELLED_HALTED: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayoutError {
    /// The result does not fit in 64 bits.
    Overflow,
    /// The market is still open (or its state is not one of the five known values).
    NotSettled,
    /// A stake larger than its pool, or a winning stake against an empty winning pool.
    /// The program never stores such numbers; they are refused instead of being paid.
    Inconsistent,
}

/// What a stake on the winning side is paid: the stake itself plus its share of the
/// losing pool, `floor(stake * losing_pool / winning_pool)`.
///
/// The product is taken in 128 bits, so it cannot overflow for any 64-bit inputs. With
/// `stake <= winning_pool` the share is at most `losing_pool`, so the shares of all
/// winners together never exceed the losing pool.
pub fn winner_payout(stake: u64, winning_pool: u64, losing_pool: u64) -> Result<u64, PayoutError> {
    if stake > winning_pool {
        return Err(PayoutError::Inconsistent);
    }
    if stake == 0 {
        return Ok(0);
    }
    // Here winning_pool >= stake > 0, so the division is defined.
    let product = (stake as u128)
        .checked_mul(losing_pool as u128)
        .ok_or(PayoutError::Overflow)?;
    let share = product
        .checked_div(winning_pool as u128)
        .ok_or(PayoutError::Inconsistent)?;
    let share = u64::try_from(share).map_err(|_| PayoutError::Overflow)?;
    stake.checked_add(share).ok_or(PayoutError::Overflow)
}

/// Lamports `claim` pays to a position with `yes_amount` and `no_amount` staked, in a
/// market that ended in `state` with the pools `yes_pool` and `no_pool`:
///
/// * YES won: the YES stake plus its share of the NO pool; the NO stake is lost.
/// * NO won: the NO stake plus its share of the YES pool; the YES stake is lost.
/// * cancelled (either kind): both stakes, in full.
pub fn claim_amount(
    state: u8,
    yes_amount: u64,
    no_amount: u64,
    yes_pool: u64,
    no_pool: u64,
) -> Result<u64, PayoutError> {
    if yes_amount > yes_pool || no_amount > no_pool {
        return Err(PayoutError::Inconsistent);
    }
    match state {
        STATE_YES_WON => winner_payout(yes_amount, yes_pool, no_pool),
        STATE_NO_WON => winner_payout(no_amount, no_pool, yes_pool),
        STATE_CANCELLED_ONE_SIDED | STATE_CANCELLED_HALTED => yes_amount
            .checked_add(no_amount)
            .ok_or(PayoutError::Overflow),
        _ => Err(PayoutError::NotSettled),
    }
}
