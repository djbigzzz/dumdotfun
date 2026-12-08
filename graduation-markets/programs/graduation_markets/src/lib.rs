//! Will it graduate? - yes/no markets in SOL on Dum.fun launches.
//!
//! See `DESIGN.md` at the workspace root, section 2, for the full specification. In one
//! paragraph: every token of the Dum.fun launchpad can have one market on the question
//! "does its bonding curve sell out less than 7 days after the token was created?" (24
//! hours for a token created before 8 December 2026, 17:00 UTC: it keeps the limit it was
//! launched with).
//! Anyone bets SOL on YES or NO while betting is open, anyone records what the launchpad
//! shows (`observe`) and the result (`settle`), and each bettor claims his own position.
//! The result is read from the launchpad's own accounts. There is no admin, no fee and no
//! setting, and the program calls nothing but the System program.

use anchor_lang::prelude::*;
use anchor_lang::system_program;

pub mod errors;
pub mod launchpad;
pub mod payout;
pub mod state;

use errors::*;
use payout::PayoutError;
use state::*;

// The devnet build has its own program id (and reads the devnet launchpad). A build made
// for one cluster therefore cannot run at the other's address: every instruction would
// fail with `DeclaredProgramIdMismatch`.
#[cfg(not(feature = "devnet"))]
declare_id!("GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao");
#[cfg(feature = "devnet")]
declare_id!("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");

#[program]
pub mod graduation_markets {
    use super::*;

    /// Stake `amount` lamports on `side` (1 = YES, 2 = NO) of the market of `mint`. The
    /// first bet on a token creates its market; a bettor's first bet creates his position.
    pub fn bet(ctx: Context<Bet>, side: u8, amount: u64) -> Result<()> {
        // The checks run in the order of the table in DESIGN.md 2.6. (Anchor has already
        // checked the two addresses and created missing accounts; a refused bet reverts
        // that with everything else.)
        require!(
            side == SIDE_YES || side == SIDE_NO,
            MarketError::InvalidSide
        );
        require!(amount >= MIN_BET, MarketError::BetTooSmall);

        let mint = ctx.accounts.mint.key();
        let curve = launchpad::read_curve(&ctx.accounts.bonding_curve, &mint)?;
        let settings = launchpad::read_config(&ctx.accounts.launchpad_config)?;
        let now = Clock::get()?.unix_timestamp;

        let market_key = ctx.accounts.market.key();
        let bettor_key = ctx.accounts.bettor.key();

        // A market account is fresh if its `mint` is all zero: Anchor has just allocated
        // it (zero-filled) and nothing has been written yet. It cannot be filled in twice:
        // an account that exists was filled in by the bet that created it, with a mint
        // that is not all zero (the all-zero address is the System program, which has no
        // curve), and a market is never closed.
        let market = &mut ctx.accounts.market;
        let market_is_new = market.mint == Pubkey::default();
        if market_is_new {
            market.mint = mint;
            market.created_at = curve.created_at;
            market.yes_pool = 0;
            market.no_pool = 0;
            market.paid_out = 0;
            market.settled_at = 0;
            market.state = STATE_OPEN;
            market.bump = ctx.bumps.market;
            market.half_sold_seen = 0;
            market.halt_seen = 0;
            market.reserved = [0u8; 28];
        } else {
            require!(market.state == STATE_OPEN, MarketError::MarketNotOpen);
            // The launchpad never changes a curve's `created_at`.
            require!(
                market.created_at == curve.created_at,
                MarketError::InvariantViolated
            );
        }

        require!(curve.completed_at == 0, MarketError::BettingClosedSoldOut);
        let betting_ends = curve
            .created_at
            .checked_add(BETTING_SECONDS)
            .ok_or(MarketError::Overflow)?;
        require!(now < betting_ends, MarketError::BettingClosedTime);
        require!(
            curve.real_token_reserves >= MIN_TOKENS_LEFT && market.half_sold_seen == 0,
            MarketError::BettingClosedProgress
        );
        require!(
            !settings.show_halt(curve.created_at) && market.halt_seen == 0,
            MarketError::BettingClosedHalted
        );

        // A bet is never partly filled. A sum that does not even fit in 64 bits is above
        // the cap like any other.
        let pool = if side == SIDE_YES {
            market.yes_pool
        } else {
            market.no_pool
        };
        let new_pool = pool
            .checked_add(amount)
            .filter(|sum| *sum <= SIDE_CAP)
            .ok_or(MarketError::PoolFull)?;

        // A position account is fresh if its `owner` is all zero (no signer has that
        // address). A position is closed only by `claim`, which needs a settled market,
        // and this point is reached only for an open one; a market never re-opens. So a
        // closed position cannot be created again.
        let position = &mut ctx.accounts.position;
        if position.owner == Pubkey::default() {
            position.market = market_key;
            position.owner = bettor_key;
            position.yes_amount = 0;
            position.no_amount = 0;
            position.bump = ctx.bumps.position;
        }
        let stake = if side == SIDE_YES {
            position.yes_amount
        } else {
            position.no_amount
        };
        let new_stake = stake
            .checked_add(amount)
            .filter(|sum| *sum <= WALLET_SIDE_CAP)
            .ok_or(MarketError::WalletCapReached)?;

        // A new market keeps at least MARKET_RESERVE for itself. Anchor funded it to
        // today's rent-exempt minimum; the bettor adds the difference when that is lower.
        let market_info = ctx.accounts.market.to_account_info();
        if market_is_new {
            let held = market_info.lamports();
            if held < MARKET_RESERVE {
                let missing = MARKET_RESERVE
                    .checked_sub(held)
                    .ok_or(MarketError::Overflow)?;
                transfer_from_bettor(&ctx, missing)?;
            }
        }

        // The stake moves from the bettor to the market account.
        transfer_from_bettor(&ctx, amount)?;

        let market = &mut ctx.accounts.market;
        let position = &mut ctx.accounts.position;
        if side == SIDE_YES {
            market.yes_pool = new_pool;
            position.yes_amount = new_stake;
        } else {
            market.no_pool = new_pool;
            position.no_amount = new_stake;
        }

        // Check afterwards: the market account holds its reserve and every stake.
        let owed = MARKET_RESERVE
            .checked_add(market.yes_pool)
            .and_then(|v| v.checked_add(market.no_pool))
            .ok_or(MarketError::Overflow)?;
        require!(
            market_info.lamports() >= owed,
            MarketError::InvariantViolated
        );

        emit!(BetPlaced {
            market: market_key,
            mint,
            bettor: bettor_key,
            side,
            amount,
            yes_pool: market.yes_pool,
            no_pool: market.no_pool,
            timestamp: now,
        });
        Ok(())
    }

    /// Record what the launchpad shows right now and must not be forgotten: the curve
    /// with less than half unsold, or a halt of the launchpad. Both marks are one-way and
    /// each closes betting on this market for good.
    pub fn observe(ctx: Context<Observe>) -> Result<()> {
        let market_key = ctx.accounts.market.key();
        let market = &mut ctx.accounts.market;
        require!(market.state == STATE_OPEN, MarketError::MarketNotOpen);
        let curve = read_curve_of_market(&ctx.accounts.bonding_curve, market)?;
        let settings = launchpad::read_config(&ctx.accounts.launchpad_config)?;

        let mut changed = false;
        if market.half_sold_seen == 0 && curve.real_token_reserves < MIN_TOKENS_LEFT {
            market.half_sold_seen = 1;
            changed = true;
        }
        if market.halt_seen == 0 && curve.completed_at == 0 && settings.show_halt(market.created_at)
        {
            market.halt_seen = 1;
            changed = true;
        }
        require!(changed, MarketError::NothingToMark);

        emit!(MarketMarked {
            market: market_key,
            mint: market.mint,
            half_sold_seen: market.half_sold_seen,
            halt_seen: market.halt_seen,
            timestamp: Clock::get()?.unix_timestamp,
        });
        Ok(())
    }

    /// Record the result. It does not matter who sends this: once the facts are in, every
    /// caller gets the same result. No SOL moves.
    pub fn settle(ctx: Context<Settle>) -> Result<()> {
        let market_key = ctx.accounts.market.key();
        let market = &mut ctx.accounts.market;
        require!(market.state == STATE_OPEN, MarketError::MarketNotOpen);
        let curve = read_curve_of_market(&ctx.accounts.bonding_curve, market)?;
        let settings = launchpad::read_config(&ctx.accounts.launchpad_config)?;
        let now = Clock::get()?.unix_timestamp;

        let betting_ends = market
            .created_at
            .checked_add(BETTING_SECONDS)
            .ok_or(MarketError::Overflow)?;
        // The end of the token's limit (7 days; 24 hours for a token created before the
        // change of 8 December 2026): a sell-out counts for YES only before this moment.
        let deadline = market
            .created_at
            .checked_add(outcome_seconds(market.created_at))
            .ok_or(MarketError::Overflow)?;
        // From here on a market without a sell-out in time can be closed.
        let grace_over = now
            >= deadline
                .checked_add(SETTLE_GRACE_SECONDS)
                .ok_or(MarketError::Overflow)?;

        let betting_over = now >= betting_ends
            || curve.completed_at != 0
            || market.half_sold_seen != 0
            || market.halt_seen != 0;
        let one_sided = market.yes_pool == 0 || market.no_pool == 0;
        let halted = market.halt_seen != 0 || settings.show_halt(market.created_at);

        // The first line that applies decides (DESIGN.md 2.6). A halt never cancels a
        // YES: the YES line comes before the halt line.
        let state = if one_sided && betting_over {
            STATE_CANCELLED_ONE_SIDED
        } else if curve.completed_at != 0 && curve.completed_at < deadline {
            STATE_YES_WON
        } else if grace_over && halted {
            STATE_CANCELLED_HALTED
        } else if grace_over {
            STATE_NO_WON
        } else {
            return err!(MarketError::TooEarly);
        };

        market.state = state;
        market.settled_at = now;

        emit!(MarketSettled {
            market: market_key,
            mint: market.mint,
            state,
            yes_pool: market.yes_pool,
            no_pool: market.no_pool,
            completed_at: curve.completed_at,
            timestamp: now,
        });
        Ok(())
    }

    /// Pay a position of a settled market to its owner and close it. Only the owner can
    /// send this. A losing position is paid 0 and still gets its rent back.
    pub fn claim(ctx: Context<Claim>) -> Result<()> {
        let market_key = ctx.accounts.market.key();
        let owner_key = ctx.accounts.owner.key();
        let market = &mut ctx.accounts.market;
        let position = &ctx.accounts.position;
        require!(market.state != STATE_OPEN, MarketError::NotSettled);

        let amount = payout::claim_amount(
            market.state,
            position.yes_amount,
            position.no_amount,
            market.yes_pool,
            market.no_pool,
        )
        .map_err(payout_error)?;

        // 1. A market never pays out more than was staked in it.
        let staked = market
            .yes_pool
            .checked_add(market.no_pool)
            .ok_or(MarketError::Overflow)?;
        let paid_out = market
            .paid_out
            .checked_add(amount)
            .ok_or(MarketError::Overflow)?;
        require!(paid_out <= staked, MarketError::InvariantViolated);
        market.paid_out = paid_out;

        // 2. The amount moves from the market account, which this program owns, to the
        //    owner.
        let market_info = market.to_account_info();
        let owner_info = ctx.accounts.owner.to_account_info();
        let market_after = market_info
            .lamports()
            .checked_sub(amount)
            .ok_or(MarketError::InvariantViolated)?;
        let owner_after = owner_info
            .lamports()
            .checked_add(amount)
            .ok_or(MarketError::Overflow)?;
        **market_info.try_borrow_mut_lamports()? = market_after;
        **owner_info.try_borrow_mut_lamports()? = owner_after;

        // 3. Check afterwards: the market still holds its reserve and all that is unpaid.
        let still_owed = staked
            .checked_sub(paid_out)
            .and_then(|unpaid| unpaid.checked_add(MARKET_RESERVE))
            .ok_or(MarketError::Overflow)?;
        require!(
            market_info.lamports() >= still_owed,
            MarketError::InvariantViolated
        );

        // 4. Anchor closes the position when this handler returns (`close = owner`): its
        //    rent goes to the owner.
        emit!(Claimed {
            market: market_key,
            owner: owner_key,
            amount,
        });
        Ok(())
    }
}

/// System transfer from the bettor, who signed the transaction, to the market account.
fn transfer_from_bettor(ctx: &Context<Bet>, lamports: u64) -> Result<()> {
    system_program::transfer(
        CpiContext::new(
            ctx.accounts.system_program.to_account_info(),
            system_program::Transfer {
                from: ctx.accounts.bettor.to_account_info(),
                to: ctx.accounts.market.to_account_info(),
            },
        ),
        lamports,
    )
}

/// The launchpad's curve of an existing market: genuine for the market's mint (else
/// `InvalidCurve`) and with the creation time the market copied (else
/// `InvariantViolated`).
fn read_curve_of_market(bonding_curve: &AccountInfo, market: &Market) -> Result<launchpad::Curve> {
    let curve = launchpad::read_curve(bonding_curve, &market.mint)?;
    require!(
        curve.created_at == market.created_at,
        MarketError::InvariantViolated
    );
    Ok(curve)
}

fn payout_error(e: PayoutError) -> Error {
    match e {
        PayoutError::Overflow => error!(MarketError::Overflow),
        PayoutError::NotSettled => error!(MarketError::NotSettled),
        PayoutError::Inconsistent => error!(MarketError::InvariantViolated),
    }
}

// ---------------------------------------------------------------------------------------
// Accounts, in the order of the table in DESIGN.md 2.6.
// ---------------------------------------------------------------------------------------

#[derive(Accounts)]
pub struct Bet<'info> {
    /// The only signer. Pays the stake, the rent of the accounts created here and the
    /// market's reserve.
    #[account(mut)]
    pub bettor: Signer<'info>,

    /// CHECK: not read; only its address is used. `launchpad::read_curve` proves that the
    /// launchpad created a token with this mint.
    pub mint: UncheckedAccount<'info>,

    /// CHECK: the launchpad's BondingCurve of `mint`; every check is in
    /// `launchpad::read_curve`. Read only.
    pub bonding_curve: UncheckedAccount<'info>,

    /// CHECK: the launchpad's Config; every check is in `launchpad::read_config`. Read
    /// only.
    pub launchpad_config: UncheckedAccount<'info>,

    /// Created by the first bet on this token. Anchor checks the address (error 2006) and,
    /// for an existing account, owner, size and discriminator. Lamports that somebody
    /// sent to the address before the account existed are no obstacle.
    #[account(
        init_if_needed,
        payer = bettor,
        space = Market::SIZE,
        seeds = [MARKET_SEED, mint.key().as_ref()],
        bump,
    )]
    pub market: Account<'info, Market>,

    /// Created by this bettor's first bet on this market.
    #[account(
        init_if_needed,
        payer = bettor,
        space = Position::SIZE,
        seeds = [POSITION_SEED, market.key().as_ref(), bettor.key().as_ref()],
        bump,
    )]
    pub position: Account<'info, Position>,

    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Observe<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,

    /// CHECK: the launchpad's BondingCurve of the market's mint; every check is in
    /// `launchpad::read_curve`. Read only.
    pub bonding_curve: UncheckedAccount<'info>,

    /// CHECK: the launchpad's Config; every check is in `launchpad::read_config`. Read
    /// only.
    pub launchpad_config: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Settle<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,

    /// CHECK: the launchpad's BondingCurve of the market's mint; every check is in
    /// `launchpad::read_curve`. Read only.
    pub bonding_curve: UncheckedAccount<'info>,

    /// CHECK: the launchpad's Config; every check is in `launchpad::read_config`. Read
    /// only.
    pub launchpad_config: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct Claim<'info> {
    #[account(mut)]
    pub market: Account<'info, Market>,

    /// The owner's position in `market`: at the address of DESIGN.md 2.4 (else error
    /// 2006) and storing this market and this owner (else error 2001). Closed to the
    /// owner when the instruction ends.
    #[account(
        mut,
        seeds = [POSITION_SEED, market.key().as_ref(), owner.key().as_ref()],
        bump = position.bump,
        has_one = market,
        has_one = owner,
        close = owner,
    )]
    pub position: Account<'info, Position>,

    /// The bettor: the only address that is paid, and the only one that can claim.
    #[account(mut)]
    pub owner: Signer<'info>,
}
