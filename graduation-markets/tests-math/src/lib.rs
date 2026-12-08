//! Native tests for the payout arithmetic. The module under test is the exact file the
//! on-chain program compiles, pulled in by path so the two can never diverge.

#[path = "../../programs/graduation_markets/src/payout.rs"]
pub mod payout;

#[cfg(test)]
mod tests;
