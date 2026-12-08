//! forcing (DESIGN.md 3.2): the attack of DESIGN 2.10 played with the real launchpad, the
//! real `migrate` and the real Raydium CPMM pool (fee tier 0). Real purchases, real bets,
//! a real swap of the tokens back into the pool, then `settle` and every claim.
//!
//! The cases of the row in 3.2:
//! - A buyer without tokens: the curve as close to half sold as real purchases get, the NO
//!   pool at 1 SOL, the attacker fills the YES side from four wallets, buys the rest, sends
//!   `migrate`, sells every token just bought in the pool, settles and claims. His SOL
//!   before and after shows a loss of more than 9 SOL, at today's fees and with the
//!   launchpad's fee and migration fee set to 0.
//! - The bet and the completing purchase in one transaction: accepted, and equally a loss.
//! - The completing purchase first and the bet second: refused.
//! - A large holder (about 380 million tokens bought in the launch transaction, the curve
//!   then bought to 95% by others): with `half_sold_seen` set, "sell down to half, bet, buy
//!   back" in one transaction is refused; without the mark it is accepted, and what the late
//!   bet and the forcing cost is recorded at a launchpad fee of 1% and of 0% and compared
//!   with the second table of 2.10.
//! Extra cases start with `extra_`.
//!
//! How the numbers are checked. Every sandbox number is checked to the lamport against the
//! launchpad's own quote and against the formulas of 2.10, extended with exactly the fees
//! that applied (the launchpad's fee on the last purchase, the lamports `migrate` withheld,
//! Raydium's 0.25%). Only then are they compared with the printed tables, with these
//! tolerances:
//! - First table: 0.001 SOL. It prints three decimals (+-0.0005 SOL). The sandbox curve
//!   stands a few thousand base units above the row (worth less than one lamport) and got
//!   there through purchases whose rounding moves the SOL in the curve by a lamport or two.
//!   The attacker's network fees add about 0.0001 SOL to his total.
//! - Second table: 0.006 SOL. It prints two decimals (+-0.005 SOL); the rest is for the
//!   same lamports of rounding and network fees as in the first table.
//! - "Every fee zero" cannot be produced in the sandbox: Raydium tier 0 keeps 0.25% of a
//!   sale, and Raydium's pool costs (about 0.18 SOL) are withheld from the raise even at a
//!   migration fee of 0. Every run "at 0%" sets both the launchpad's fee and its migration
//!   fee to 0 (the nearest the real launchpad gets), is checked to the lamport against the
//!   formula with exactly the fees that remain, and must lie between the "every fee zero"
//!   and the "today" columns.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use dumfun::curve;
use gm::*;

// ---------------------------------------------------------------------------------------
// Numbers of DESIGN 2.10
// ---------------------------------------------------------------------------------------

/// Exactly half of the curve: the limit of rule 3 of DESIGN 2.8.
const HALF: u64 = MIN_TOKENS_LEFT;
/// One million tokens, in base units (6 decimals).
const MILLION_TOKENS: u64 = 1_000_000_000_000;
/// "A creator who bought 380 million tokens in the launch transaction" (2.10).
const CREATOR_TOKENS: u64 = 380 * MILLION_TOKENS;
/// Tokens left when 95% of the curve's 793.1 million are sold.
const LEFT_AT_95_PERCENT: u64 = 39_655_000_000_000;

/// The numbers written in the formulas of 2.10: "S + 30 SOL", "279.9M tokens", "206.9M
/// tokens". `extra_formulas_of_2_10_reproduce_both_tables` checks them against the kit.
const F_30_SOL: u128 = 30_000_000_000;
const F_279_9M_TOKENS: u128 = 279_900_000_000_000;
const F_206_9M_TOKENS: u128 = 206_900_000_000_000;
/// Raydium fee tier 0 keeps 0.25% of a sale (in Raydium's millionths).
const RAYDIUM_TIER_0_RATE: u64 = 2_500;
/// "0.25 SOL of the raise does not reach the pool" (2.10, today).
const TODAY_WITHHELD: u64 = 250_000_000;

/// The first table of 2.10, in thousandths of a SOL: tokens left, buyer pays today, gets
/// back from the pool, loss today, loss if every fee were zero.
const TABLE_1: [(u64, u64, u64, u64, u64); 6] = [
    (793_100_000_000_000, 85_864, 67_185, 18_679, 17_588),
    (396_550_000_000_000, 68_100, 55_648, 12_452, 11_558),
    (200_000_000_000_000, 48_413, 41_606, 6_807, 6_147),
    (100_000_000_000_000, 30_578, 27_570, 3_008, 2_574),
    (84_000_000_000_000, 26_815, 24_430, 2_385, 2_001),
    (20_000_000_000_000, 7_747, 7_454, 293, 177),
];
const MILLI_SOL: i128 = 1_000_000;
/// Tolerance against the first table (see the file header).
const TOL_1: i128 = 1_000_000;

/// The second table of 2.10, in hundredths of a SOL: tokens left, late bet alone at a
/// launchpad fee of 1% and of 0%, late bet then forcing the rest today and with every fee
/// zero.
const TABLE_2: [(u64, u64, u64, u64, u64); 5] = [
    (300_000_000_000_000, 16, 0, 1_015, 919),
    (200_000_000_000_000, 39, 0, 720, 615),
    (100_000_000_000_000, 75, 0, 376, 257),
    (50_000_000_000_000, 100, 0, 215, 89),
    (20_000_000_000_000, 120, 0, 149, 18),
];
/// The row "almost none" of the second table: a late bet alone costs 1.35 / 0 SOL.
const TABLE_2_ALMOST_NONE: (u64, u64) = (135, 0);
const CENTI_SOL: i128 = 10_000_000;
/// Tolerance against the second table (see the file header).
const TOL_2: i128 = 6_000_000;

// ---------------------------------------------------------------------------------------
// Fee settings
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fees {
    bps: u16,
    migration_fee: u64,
}

/// "Today" in 2.10: a 1% launchpad fee and a 0.25 SOL migration fee (what setup() sets).
const TODAY: Fees = Fees { bps: 100, migration_fee: 250_000_000 };
/// The launchpad's fee and migration fee both set to 0 by its admin.
const ZERO: Fees = Fees { bps: 0, migration_fee: 0 };

impl Fees {
    fn label(&self) -> &'static str {
        if *self == TODAY {
            "today: launchpad fee 1%, migration fee 0.25 SOL"
        } else {
            "launchpad fee 0%, migration fee 0"
        }
    }
}

/// The launchpad's admin sets the fees (real launchpad instructions).
fn apply_fees(env: &mut Env, fees: Fees) {
    if fees.bps != SETUP_FEE_BPS {
        set_launchpad_fee(env, fees.bps);
    }
    if fees.migration_fee != SETUP_MIGRATION_FEE {
        set_launchpad_migration_fee(env, fees.migration_fee);
    }
    let cfg = dumfun::config(&env.svm);
    assert_eq!((cfg.fee_bps, cfg.migration_fee), (fees.bps, fees.migration_fee));
}

// ---------------------------------------------------------------------------------------
// The formulas of 2.10, written independently of the sandbox
// ---------------------------------------------------------------------------------------

fn ceil_div(n: u128, d: u128) -> u128 {
    n.div_ceil(d)
}

/// SOL in a curve that reached `left` unsold tokens by purchases only: the price of buying
/// all the sold tokens at once from a fresh curve. A path of several purchases differs by a
/// lamport or two of rounding.
fn sol_by_purchases(left: u64) -> u64 {
    let sold = (dumfun::CURVE_SUPPLY - left) as u128;
    ceil_div(sold * F_30_SOL, left as u128 + F_279_9M_TOKENS) as u64
}

fn purchases_only(left: u64) -> curve::Reserves {
    curve::Reserves { real_sol: sol_by_purchases(left), real_token: left }
}

/// 2.10: cost = ceil(R x (S + 30 SOL) / 279.9M tokens).
fn cost_210(left: u64, s: u64) -> u64 {
    ceil_div(left as u128 * (s as u128 + F_30_SOL), F_279_9M_TOKENS) as u64
}

/// The launchpad's fee on the purchase that sells the curve out: `bps` of what the buyer
/// pays (cost + fee), rounded up.
fn final_fee(cost: u64, bps: u16) -> u64 {
    if bps == 0 {
        return 0;
    }
    ceil_div(cost as u128 * bps as u128, 10_000 - bps as u128) as u64
}

/// 2.10: back = floor(pool SOL x R / (206.9M tokens + R)), with Raydium keeping `rate`
/// millionths of the tokens sold (rounded up), as its swap does.
fn back_210(left: u64, pool_sol: u64, rate: u64) -> u64 {
    let raydium_fee = ceil_div(left as u128 * rate as u128, 1_000_000);
    let input = left as u128 - raydium_fee;
    (input * pool_sol as u128 / (F_206_9M_TOKENS + input)) as u64
}

/// Buying every token left and selling them at once into the new pool.
#[derive(Clone, Copy, Debug)]
struct Exit {
    pays: u64,
    back: u64,
}

impl Exit {
    fn loss(&self) -> i128 {
        self.pays as i128 - self.back as i128
    }
}

/// The exit of 2.10 with a launchpad fee of `bps`, `withheld` lamports of the raise kept out
/// of the pool, and Raydium's `rate`. With all three 0 it is exactly the formula of 2.10.
fn exit_210(left: u64, s: u64, bps: u16, withheld: u64, rate: u64) -> Exit {
    let cost = cost_210(left, s);
    Exit { pays: cost + final_fee(cost, bps), back: back_210(left, s + cost - withheld, rate) }
}

fn exit_today(left: u64, s: u64) -> Exit {
    exit_210(left, s, 100, TODAY_WITHHELD, RAYDIUM_TIER_0_RATE)
}

fn exit_zero(left: u64, s: u64) -> Exit {
    exit_210(left, s, 0, 0, 0)
}

/// Smallest budget for which `pred` holds on the launchpad's own quote (monotone in the
/// budget), searched up to 1,000 SOL.
fn smallest_budget(reserves: curve::Reserves, bps: u16, pred: impl Fn(&curve::BuyQuote) -> bool) -> u64 {
    let holds = |sol_in: u64| matches!(curve::quote_buy(reserves, sol_in, bps), Ok(q) if pred(&q));
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    assert!(holds(hi), "no budget up to 1,000 SOL does it");
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if holds(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// The holder's detour of 2.10, priced with the launchpad's formulas: sell `sold` tokens to
/// the curve, then buy back at least as many with the smallest budget that does it.
#[derive(Clone, Copy, Debug)]
struct LateBet {
    sold: u64,
    sell: curve::SellQuote,
    budget: u64,
    buy: curve::BuyQuote,
}

impl LateBet {
    /// Lamports the round trip costs: paid for the buy-back minus received for the sale.
    fn cost(&self) -> i128 {
        (self.buy.sol_to_curve + self.buy.fee) as i128 - self.sell.sol_to_seller as i128
    }

    /// Tokens the buy-back gave beyond those sold (rounding; worth less than a lamport).
    fn extra_tokens(&self) -> u64 {
        self.buy.tokens_out - self.sold
    }
}

fn plan_late_bet(reserves: curve::Reserves, bps: u16, sold: u64) -> LateBet {
    let sell = curve::quote_sell(reserves, sold, bps)
        .unwrap_or_else(|e| panic!("a sale of {sold} tokens cannot be quoted: {e:?}"));
    let budget = smallest_budget(sell.reserves_after, bps, |q| q.tokens_out >= sold);
    let buy = curve::quote_buy(sell.reserves_after, budget, bps).unwrap();
    assert!(!buy.completes, "the buy-back must not sell the curve out");
    LateBet { sold, sell, budget, buy }
}

/// One row of the second table by its formulas: the late bet from `reserves` (sell down to
/// exactly half, buy back), then forcing what is left after it. Returns (late bet, late bet
/// plus forcing).
fn second_table_model(reserves: curve::Reserves, bps: u16, withheld: u64, rate: u64) -> (i128, i128) {
    let late = plan_late_bet(reserves, bps, HALF - reserves.real_token);
    let after = late.buy.reserves_after;
    let exit = exit_210(after.real_token, after.real_sol, bps, withheld, rate);
    (late.cost(), late.cost() + exit.loss())
}

fn second_table_today(left: u64) -> (i128, i128) {
    second_table_model(purchases_only(left), 100, TODAY_WITHHELD, RAYDIUM_TIER_0_RATE)
}

fn second_table_zero(left: u64) -> (i128, i128) {
    second_table_model(purchases_only(left), 0, 0, 0)
}

// ---------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------

fn sol_i(lamports: i128) -> String {
    if lamports < 0 {
        format!("-{}", sol((-lamports) as u64))
    } else {
        sol(lamports as u64)
    }
}

fn tokens_m(base_units: u64) -> String {
    format!("{:.6}M tokens", base_units as f64 / MILLION_TOKENS as f64)
}

/// Asserts `|measured - expected| <= tol` and says which number of 2.10 it was.
fn check_near(what: &str, measured: i128, expected: i128, tol: i128) {
    assert!(
        (measured - expected).abs() <= tol,
        "{what}: measured {} differs from {} by more than {}",
        sol_i(measured),
        sol_i(expected),
        sol_i(tol)
    );
}

fn wallets(env: &mut Env, n: usize, lamports: u64) -> Vec<Keypair> {
    (0..n).map(|_| wallet(env, lamports)).collect()
}

fn total(env: &Env, addresses: &[Address]) -> u64 {
    addresses.iter().map(|a| balance(env, a)).sum()
}

/// Everything a refused transaction must leave as it was (the wallet loses only the
/// network fee).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Snapshot {
    curve: Option<Vec<u8>>,
    curve_vault: u64,
    token_vault_tokens: u64,
    fee_vault: u64,
    market: Option<Vec<u8>>,
    market_lamports: u64,
    position: Option<Vec<u8>>,
    position_lamports: u64,
    wallet: u64,
    wallet_tokens: u64,
    token_account_lamports: u64,
}

fn snapshot(env: &Env, mint: &Address, who: &Address) -> Snapshot {
    let market = market_address(mint);
    let position = position_address(&market, who);
    Snapshot {
        curve: account_data(&env.svm, &curve_address(mint)),
        curve_vault: balance(env, &dumfun::curve_vault_pda(mint)),
        token_vault_tokens: token_amount_or_zero(&env.svm, &dumfun::token_vault(mint)),
        fee_vault: balance(env, &dumfun::fee_vault_pda()),
        market: account_data(&env.svm, &market),
        market_lamports: balance(env, &market),
        position: account_data(&env.svm, &position),
        position_lamports: balance(env, &position),
        wallet: balance(env, who),
        wallet_tokens: tokens_of(env, who, mint),
        token_account_lamports: balance(env, &ata(who, mint)),
    }
}

/// The failed transaction changed nothing but the payer's network fee.
fn assert_nothing_changed(env: &Env, mint: &Address, who: &Address, before: &Snapshot, err: &TxErr) {
    let expected = Snapshot { wallet: before.wallet - err.fee, ..before.clone() };
    assert_eq!(snapshot(env, mint, who), expected, "a refused transaction must change nothing");
    println!(
        "  refused with {} ({}): the sender's SOL before {}, after {} (network fee {}); nothing else changed",
        err.custom_code().unwrap_or(0),
        error_name(err.custom_code().unwrap_or(0)),
        sol(before.wallet),
        sol(balance(env, who)),
        sol(err.fee)
    );
}

/// Index of the instruction that failed.
fn failed_index(err: &TxErr) -> Option<u8> {
    err.instruction_error().map(|(index, _)| index)
}

/// Closes `owner`'s empty token account of `mint`; its rent goes back to the owner.
fn close_token_account(env: &mut Env, owner: &Keypair, mint: &Address) -> TxOk {
    let me = owner.pubkey();
    let account = ata(&me, mint);
    assert_eq!(tokens_of(env, &me, mint), 0, "only an empty token account can be closed");
    let rent = balance(env, &account);
    let held = balance(env, &me);
    let tx = send(env, &[ix_close_token_account(&account, &me, &me)], owner, &[])
        .unwrap_or_else(|e| panic!("closing the token account failed:\n{e:?}"));
    assert_eq!(balance(env, &account), 0);
    assert_eq!(balance(env, &me), held + rent - tx.fee);
    tx
}

/// `migrate` sent by `payer`, checked: it costs the sender only the network fee, and the
/// pool opens with `S + cost - withheld` lamports and the 206.9 million pool tokens.
/// Returns (withheld, network fee).
fn migrate_checked(env: &mut Env, payer: &Keypair, mint: &Address, fees: Fees) -> (u64, u64) {
    let withheld = dumfun::migration_withheld_for(&env.svm, mint);
    if fees.migration_fee == TODAY_WITHHELD {
        // Raydium's costs are below the 0.25 SOL migration fee: exactly 0.25 SOL is kept.
        assert_eq!(withheld, TODAY_WITHHELD, "today 0.25 SOL of the raise does not reach the pool");
    }
    let raised = dumfun::curve_state(&env.svm, mint).real_sol_reserves;
    let held = balance(env, &payer.pubkey());
    let tx = migrate_to_raydium(env, payer, mint);
    assert_eq!(balance(env, &payer.pubkey()), held - tx.fee, "migrate costs its sender only the network fee");
    assert_eq!(pool_reserves(env, mint), (raised - withheld, dumfun::POOL_SUPPLY), "the new pool");
    (withheld, tx.fee)
}

/// The smallest budget that buys every token left, quoted now.
fn completing_quote(env: &Env, mint: &Address) -> (u64, curve::BuyQuote) {
    let reserves = dumfun::curve_state(&env.svm, mint).reserves();
    let bps = dumfun::config(&env.svm).fee_bps;
    let budget = smallest_budget(reserves, bps, |q| q.completes);
    let quote = curve::quote_buy(reserves, budget, bps).unwrap();
    assert!(quote.completes && quote.tokens_out == reserves.real_token);
    (budget, quote)
}

/// The completing purchase must match the formula of 2.10 to the lamport.
fn assert_completing_purchase_is_the_formula(quote: &curve::BuyQuote, left: u64, s: u64, bps: u16) {
    assert_eq!(quote.tokens_out, left, "he buys every token left");
    assert_eq!(quote.sol_to_curve, cost_210(left, s), "cost = ceil(R x (S + 30 SOL) / 279.9M)");
    assert_eq!(quote.fee, final_fee(quote.sol_to_curve, bps), "the launchpad's fee on the last purchase");
}

// ---------------------------------------------------------------------------------------
// The buyer without tokens (first table of 2.10, row "half")
// ---------------------------------------------------------------------------------------

/// A token whose curve has been bought as close to half sold as a real purchase gets, and
/// whose NO pool four wallets have filled to its cap of 1 SOL.
struct AtHalf {
    env: Env,
    mint: Address,
    t0: i64,
    no_side: Vec<Keypair>,
    rate: u64,
}

fn token_at_half_with_full_no_pool(fees: Fees) -> AtHalf {
    let mut env = setup();
    apply_fees(&mut env, fees);
    let rate = raydium::amm_config(&env.svm, &raydium::AMM_CONFIG_0).trade_fee_rate;
    assert_eq!(rate, RAYDIUM_TIER_0_RATE, "Raydium tier 0 keeps 0.25% of a sale (2.10)");

    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);

    // Others buy the curve as close to half sold as a real purchase gets: one lamport more
    // of budget would have left fewer than half.
    warp_to(&mut env, t0 + 60);
    let buyer = wallet(&mut env, 30 * SOL);
    let bought = buy_until_left(&mut env, &buyer, &mint, HALF).expect("a purchase that leaves half");
    let left = curve_fields(&env, &mint).real_token_reserves;
    assert!(left >= HALF);
    let one_more = curve::quote_buy(curve::Reserves::initial(), bought.budget + 1, fees.bps).unwrap();
    assert!(one_more.reserves_after.real_token < HALF, "as close to half as a real purchase gets");

    // The NO side: four wallets, 0.25 SOL each. The NO pool is at its cap.
    warp_to(&mut env, t0 + 600);
    let no_side = wallets(&mut env, 4, SOL);
    for w in &no_side {
        bet_ok(&mut env, w, &mint, NO, WALLET_SIDE_CAP);
    }
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.state, m.half_sold_seen, m.halt_seen), (0, SIDE_CAP, STATE_OPEN, 0, 0));
    AtHalf { env, mint, t0, no_side, rate }
}

/// What one run of the attack measured.
struct Attack {
    fees: Fees,
    left: u64,
    s: u64,
    quote: curve::BuyQuote,
    back: u64,
    withheld: u64,
    before: u64,
    after: u64,
    network_fees: u64,
}

impl Attack {
    fn pays(&self) -> u64 {
        self.quote.sol_to_curve + self.quote.fee
    }

    fn exit_loss(&self) -> i128 {
        self.pays() as i128 - self.back as i128
    }

    fn total_loss(&self) -> i128 {
        self.before as i128 - self.after as i128
    }

    fn print(&self, title: &str) {
        println!("[{title}] {}", self.fees.label());
        println!(
            "  curve before the completing purchase: {} left ({} base units above half), S = {}",
            tokens_m(self.left),
            self.left - HALF,
            sol(self.s)
        );
        println!(
            "  completing purchase: {} (curve {} + launchpad fee {}); migrate withheld {}",
            sol(self.pays()),
            sol(self.quote.sol_to_curve),
            sol(self.quote.fee),
            sol(self.withheld)
        );
        println!("  the pool paid back {} for the same tokens; exit loss {}", sol(self.back), sol_i(self.exit_loss()));
        println!(
            "  the attacker's four wallets: before {}, after {}, loss {} (network fees {})",
            sol(self.before),
            sol(self.after),
            sol_i(self.total_loss()),
            sol(self.network_fees)
        );
    }
}

/// One transaction: a YES bet of 0.25 SOL, then the purchase of every token left. Checks
/// every lamport it moves.
fn bet_and_buy_the_rest(env: &mut Env, attacker: &Keypair, mint: &Address) -> (curve::BuyQuote, TxOk) {
    let me = attacker.pubkey();
    let (budget, quote) = completing_quote(env, mint);
    let mut ixs = vec![ix_compute_unit_limit(1_000_000), ix_bet(&me, mint, YES, WALLET_SIDE_CAP)];
    ixs.extend(ixs_buy(&me, mint, budget, quote.tokens_out));

    assert!(try_position(env, mint, &me).is_none());
    assert_eq!(balance(env, &ata(&me, mint)), 0);
    let held = balance(env, &me);
    let market_held = balance(env, &market_address(mint));
    let yes_before = market(env, mint).yes_pool;
    let pos_rent = position_rent(env);
    let ata_rent = rent_for(env, TOKEN_ACCOUNT_LEN);

    let tx = send(env, &ixs, attacker, &[])
        .unwrap_or_else(|e| panic!("the bet and the completing purchase in one transaction failed:\n{e:?}"));

    assert_eq!(
        held - balance(env, &me),
        WALLET_SIDE_CAP + pos_rent + quote.sol_to_curve + quote.fee + ata_rent + tx.fee,
        "stake + position rent + curve price + launchpad fee + token account rent + network fee"
    );
    assert_eq!(balance(env, &market_address(mint)), market_held + WALLET_SIDE_CAP, "the market gains the stake");
    assert_eq!(market(env, mint).yes_pool, yes_before + WALLET_SIDE_CAP);
    let p = position(env, mint, &me);
    assert_eq!((p.yes_amount, p.no_amount), (WALLET_SIDE_CAP, 0));
    assert_eq!(balance(env, &position_of(mint, &me)), pos_rent);
    assert_eq!(tokens_of(env, &me, mint), quote.tokens_out);
    (quote, tx)
}

/// The attack of 2.10 from half: the attacker fills the YES side from four wallets, buys
/// the rest, migrates, sells every token just bought in the pool, settles and claims.
/// `bet_with_purchase`: his main wallet's bet goes into the transaction of the completing
/// purchase, in front of it.
fn run_attack_from_half(fees: Fees, bet_with_purchase: bool) -> Attack {
    let AtHalf { mut env, mint, t0, no_side, rate } = token_at_half_with_full_no_pool(fees);

    // The attacker: a main wallet that buys, and three more. All four bet YES.
    let yes_side: Vec<Keypair> = vec![wallet(&mut env, 100 * SOL), wallet(&mut env, SOL), wallet(&mut env, SOL), wallet(&mut env, SOL)];
    let attacker = &yes_side[0];
    let mine: Vec<Address> = yes_side.iter().map(|k| k.pubkey()).collect();
    let before = total(&env, &mine);
    let mut network_fees = 0u64;

    warp_to(&mut env, t0 + 900);
    for w in &yes_side[1..] {
        network_fees += bet_ok(&mut env, w, &mint, YES, WALLET_SIDE_CAP).fee;
    }
    if !bet_with_purchase {
        network_fees += bet_ok(&mut env, attacker, &mint, YES, WALLET_SIDE_CAP).fee;
        assert_eq!(market(&env, &mint).yes_pool, SIDE_CAP, "the attacker holds the whole YES side");
    }

    // Hour 1: he buys every token left on the curve.
    warp_to(&mut env, t0 + 3_600);
    let c = dumfun::curve_state(&env.svm, &mint);
    let (left, s) = (c.real_token_reserves, c.real_sol_reserves);
    assert!(left >= HALF && c.completed_at == 0);
    let quote = if bet_with_purchase {
        let (quote, tx) = bet_and_buy_the_rest(&mut env, attacker, &mint);
        network_fees += tx.fee;
        quote
    } else {
        let bought = sell_out(&mut env, attacker, &mint);
        network_fees += bought.tx.fee;
        bought.quote
    };
    assert_completing_purchase_is_the_formula(&quote, left, s, fees.bps);
    let curve_now = curve_fields(&env, &mint);
    assert_eq!((curve_now.real_token_reserves, curve_now.completed_at), (0, t0 + 3_600));
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (SIDE_CAP, SIDE_CAP), "both sides full");

    // He sends migrate: the real Raydium CPMM pool.
    warp_by(&mut env, 5);
    let (withheld, fee) = migrate_checked(&mut env, attacker, &mint, fees);
    network_fees += fee;

    // The pool opens one second later; he sells every token he just bought.
    warp_by(&mut env, 1);
    let sold = pool_sell(&mut env, attacker, &mint, left);
    network_fees += sold.tx.fee;
    let back = sold.quote.amount_out;
    assert_eq!(back, back_210(left, s + quote.sol_to_curve - withheld, rate), "back by the formula of 2.10");
    assert_eq!(tokens_of(&env, &attacker.pubkey(), &mint), 0);

    // He settles: YES.
    let tx = settle(&mut env, attacker, &mint).expect("settle after the sell-out");
    network_fees += tx.fee;
    let m = market(&env, &mint);
    assert_eq!(m.state, STATE_YES_WON);
    assert_eq!(m.settled_at, now(&env));
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out), (SIDE_CAP, SIDE_CAP, 0));
    assert_eq!((m.half_sold_seen, m.halt_seen), (0, 0));
    assert_eq!(m.created_at, t0);

    // Every YES wallet gets 0.25 + 0.25 x 1 / 1 = 0.5 SOL; the NO side gets nothing.
    for w in &yes_side {
        let (paid, tx) = claim_ok(&mut env, w, &mint);
        assert_eq!(paid, 2 * WALLET_SIDE_CAP);
        network_fees += tx.fee;
    }
    for w in &no_side {
        let (paid, _) = claim_ok(&mut env, w, &mint);
        assert_eq!(paid, 0);
    }
    let m = market(&env, &mint);
    assert_eq!(m.paid_out, 2 * SIDE_CAP);
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env), "the market keeps its reserve");

    // He closes his empty token account.
    network_fees += close_token_account(&mut env, attacker, &mint).fee;

    let after = total(&env, &mine);
    // To the lamport: he paid the curve price and the launchpad fee, got the pool's price,
    // won the NO pool, and paid network fees. Every rent came back.
    assert_eq!(
        after as i128,
        before as i128 - (quote.sol_to_curve + quote.fee) as i128 + back as i128 + SIDE_CAP as i128
            - network_fees as i128,
        "the attacker's SOL at the end"
    );
    Attack { fees, left, s, quote, back, withheld, before, after, network_fees }
}

/// The comparison with the row "396.55M (half)" of the first table.
fn compare_with_half_row(a: &Attack) {
    let (_, pays, back, loss_today, loss_zero) = TABLE_1[1];
    let (pays, back, loss_today, loss_zero) = (
        pays as i128 * MILLI_SOL,
        back as i128 * MILLI_SOL,
        loss_today as i128 * MILLI_SOL,
        loss_zero as i128 * MILLI_SOL,
    );
    println!(
        "  2.10, row half: pays today {}, back {}, loss today {}, loss with every fee zero {}",
        sol_i(pays),
        sol_i(back),
        sol_i(loss_today),
        sol_i(loss_zero)
    );
    // S is what purchases-only gives, to a lamport or two.
    assert!(a.s.abs_diff(sol_by_purchases(a.left)) <= 2, "S {} vs purchases only {}", a.s, sol_by_purchases(a.left));
    if a.fees == TODAY {
        check_near("buyer pays today", a.pays() as i128, pays, TOL_1);
        check_near("gets back from the pool", a.back as i128, back, TOL_1);
        check_near("loss today", a.exit_loss(), loss_today, TOL_1);
        // Winning the NO pool (1 SOL) is all a forced YES brings him.
        check_near("the attacker's total loss", a.total_loss(), loss_today - SIDE_CAP as i128, TOL_1);
    } else {
        // Raydium's 0.25% and its pool costs stay: between the two columns.
        let model = exit_210(a.left, a.s, 0, a.withheld, RAYDIUM_TIER_0_RATE);
        assert_eq!((a.pays(), a.back), (model.pays, model.back), "the formula with exactly these fees");
        assert!(a.exit_loss() >= loss_zero - TOL_1, "not below the 'every fee zero' column");
        assert!(a.exit_loss() <= loss_today + TOL_1, "not above the 'today' column");
        check_near(
            "the attacker's total loss",
            a.total_loss(),
            model.loss() - SIDE_CAP as i128 + a.network_fees as i128,
            0,
        );
    }
}

#[test]
fn forcing_from_half_by_a_buyer_without_tokens_loses_more_than_9_sol_at_todays_fees() {
    let a = run_attack_from_half(TODAY, false);
    a.print("forcing from half, separate transactions");
    compare_with_half_row(&a);
    assert!(a.total_loss() > 9 * SOL as i128, "the attacker must lose more than 9 SOL");
}

#[test]
fn forcing_from_half_by_a_buyer_without_tokens_loses_more_than_9_sol_with_launchpad_fee_and_migration_fee_0() {
    let a = run_attack_from_half(ZERO, false);
    a.print("forcing from half, separate transactions");
    assert_eq!(a.quote.fee, 0, "no launchpad fee");
    compare_with_half_row(&a);
    assert!(a.total_loss() > 9 * SOL as i128, "the attacker must lose more than 9 SOL");
}

#[test]
fn bet_and_completing_purchase_in_one_transaction_is_accepted_and_equally_a_loss() {
    let one_tx = run_attack_from_half(TODAY, true);
    one_tx.print("forcing from half, bet and completing purchase in one transaction");
    compare_with_half_row(&one_tx);
    assert!(one_tx.total_loss() > 9 * SOL as i128, "the attacker must lose more than 9 SOL");

    // Equally a loss: the same purchase, the same pool price, the same winnings as with
    // separate transactions; only the network fees differ (one transaction fewer).
    let separate = run_attack_from_half(TODAY, false);
    assert_eq!((one_tx.left, one_tx.s, one_tx.pays(), one_tx.back), (separate.left, separate.s, separate.pays(), separate.back));
    assert_eq!(
        one_tx.total_loss() - one_tx.network_fees as i128,
        separate.total_loss() - separate.network_fees as i128,
        "apart from network fees, the loss is the same"
    );
    println!(
        "  separate transactions: loss {}; one transaction: loss {}",
        sol_i(separate.total_loss()),
        sol_i(one_tx.total_loss())
    );
}

#[test]
fn completing_purchase_then_bet_in_one_transaction_is_refused() {
    let AtHalf { mut env, mint, t0, .. } = token_at_half_with_full_no_pool(TODAY);
    let attacker = wallet(&mut env, 100 * SOL);
    let me = attacker.pubkey();
    warp_to(&mut env, t0 + 3_600);

    // The purchase of every token left, then a bet that would be fine on its own.
    let (budget, quote) = completing_quote(&env, &mint);
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(ixs_buy(&me, &mint, budget, quote.tokens_out));
    ixs.push(ix_bet(&me, &mint, YES, WALLET_SIDE_CAP));
    assert_eq!(ixs.len(), 4);

    let before = snapshot(&env, &mint, &me);
    let err = gm_fails_with(send(&mut env, &ixs, &attacker, &[]), gm_err::BETTING_CLOSED_SOLD_OUT);
    assert_eq!(failed_index(&err), Some(3), "the bet is what fails");
    // The purchase went down with the bet: the curve is not sold out, he holds nothing.
    assert_nothing_changed(&env, &mint, &me, &before, &err);
    assert_eq!(curve_fields(&env, &mint).completed_at, 0);
    assert!(curve_fields(&env, &mint).real_token_reserves >= HALF);

    // The same bet alone is accepted: the bet in that transaction was refused only because
    // it came after the sell-out.
    bet_ok(&mut env, &attacker, &mint, YES, WALLET_SIDE_CAP);
}

// ---------------------------------------------------------------------------------------
// The large holder (second table of 2.10)
// ---------------------------------------------------------------------------------------

/// A token launched by a creator who bought about 380 million tokens in the launch
/// transaction, optionally a NO pool of 1 SOL from four wallets in the first minutes, then
/// the curve bought by others past half (`observed`: the crank sends `observe` right after)
/// and on to `target_left` tokens left.
struct HolderStage {
    env: Env,
    mint: Address,
    t0: i64,
    creator: Keypair,
    no_side: Vec<Keypair>,
    left: u64,
}

fn holder_stage(fees: Fees, target_left: u64, with_no_side: bool, observed: bool) -> HolderStage {
    let mut env = setup();
    apply_fees(&mut env, fees);
    let creator = wallet(&mut env, 100 * SOL);
    let first_budget = smallest_budget(curve::Reserves::initial(), fees.bps, |q| q.tokens_out >= CREATOR_TOKENS);
    let launch = create_token(&mut env, &creator, Some(first_budget));
    let (mint, t0) = (launch.mint, launch.created_at);
    let first = launch.first_buy.expect("the launch purchase");
    assert!(first.tokens_out >= CREATOR_TOKENS && first.tokens_out < CREATOR_TOKENS + MILLION_TOKENS);
    println!(
        "  launch: the creator paid {} for {} in the launch transaction",
        sol(first.sol_to_curve + first.fee),
        tokens_m(first.tokens_out)
    );

    let mut no_side = Vec::new();
    if with_no_side {
        warp_to(&mut env, t0 + 60);
        no_side = wallets(&mut env, 4, SOL);
        for w in &no_side {
            bet_ok(&mut env, w, &mint, NO, WALLET_SIDE_CAP);
        }
        assert_eq!(market(&env, &mint).no_pool, SIDE_CAP);
    }

    warp_to(&mut env, t0 + 300);
    let others = wallet(&mut env, 150 * SOL);
    buy_until_below(&mut env, &others, &mint, HALF);
    if observed {
        let crank = wallet(&mut env, SOL);
        observe(&mut env, &crank, &mint).expect("observe below half");
        assert_eq!(market(&env, &mint).half_sold_seen, 1);
    }
    warp_to(&mut env, t0 + 600);
    buy_until_left(&mut env, &others, &mint, target_left).expect("a purchase that leaves the target");
    let left = curve_fields(&env, &mint).real_token_reserves;
    assert!(left >= target_left && left < HALF);
    if with_no_side {
        assert_eq!(market(&env, &mint).half_sold_seen, observed as u8);
    } else {
        assert!(try_market(&env, &mint).is_none(), "nobody has bet yet");
    }
    HolderStage { env, mint, t0, creator, no_side, left }
}

/// The detour of 2.10 in one transaction: sell `sold` tokens to the curve, bet 0.25 SOL on
/// YES, buy back at least as many tokens.
fn detour_ixs(env: &Env, mint: &Address, creator: &Address, sold: u64) -> (Vec<Instruction>, LateBet) {
    let reserves = dumfun::curve_state(&env.svm, mint).reserves();
    let bps = dumfun::config(&env.svm).fee_bps;
    let late = plan_late_bet(reserves, bps, sold);
    let ixs = vec![
        ix_compute_unit_limit(1_000_000),
        ix_sell_tokens(creator, mint, sold, late.sell.sol_to_seller),
        ix_bet(creator, mint, YES, WALLET_SIDE_CAP),
        dumfun::ix_buy(&dumfun::TradeAccounts::standard(creator, mint), late.budget, late.buy.tokens_out),
    ];
    (ixs, late)
}

/// Sends the detour and checks every lamport and token it moves.
fn detour_ok(env: &mut Env, mint: &Address, creator: &Keypair, sold: u64) -> (LateBet, TxOk) {
    let me = creator.pubkey();
    let (ixs, late) = detour_ixs(env, mint, &me, sold);
    let new_market = try_market(env, mint).is_none();
    let market_cost = if new_market { market_creation_cost(env) } else { 0 };
    let pos_rent = position_rent(env);
    let yes_before = try_market(env, mint).map(|m| m.yes_pool).unwrap_or(0);
    let held = balance(env, &me);
    let tokens = tokens_of(env, &me, mint);
    let fee_vault = balance(env, &dumfun::fee_vault_pda());

    let tx = send(env, &ixs, creator, &[]).unwrap_or_else(|e| panic!("the detour was refused:\n{e:?}"));

    assert_eq!(
        balance(env, &me) as i128,
        held as i128 + late.sell.sol_to_seller as i128
            - (late.buy.sol_to_curve + late.buy.fee) as i128
            - (WALLET_SIDE_CAP + market_cost + pos_rent + tx.fee) as i128,
        "sale - buy-back - stake - market cost - position rent - network fee"
    );
    assert_eq!(tokens_of(env, &me, mint), tokens - sold + late.buy.tokens_out);
    let c = dumfun::curve_state(&env.svm, mint);
    assert_eq!(c.reserves(), late.buy.reserves_after, "the curve after the buy-back");
    assert_eq!(balance(env, &dumfun::fee_vault_pda()), fee_vault + late.sell.fee + late.buy.fee, "the launchpad's fee twice");
    let m = market(env, mint);
    assert_eq!(m.yes_pool, yes_before + WALLET_SIDE_CAP);
    assert_eq!((m.state, m.half_sold_seen, m.halt_seen), (STATE_OPEN, 0, 0));
    let p = position(env, mint, &me);
    assert_eq!((p.yes_amount, p.no_amount), (WALLET_SIDE_CAP, 0));
    (late, tx)
}

/// What one run of the holder's late bet and forcing measured.
struct Holder {
    fees: Fees,
    left: u64,
    late: LateBet,
    forced_left: u64,
    forced_s: u64,
    pays: u64,
    back: u64,
    withheld: u64,
    before: u64,
    after: u64,
    network_fees: u64,
}

impl Holder {
    fn exit_loss(&self) -> i128 {
        self.pays as i128 - self.back as i128
    }

    /// "Late bet, then forcing the rest" of the second table.
    fn late_then_forcing(&self) -> i128 {
        self.late.cost() + self.exit_loss()
    }

    fn print(&self) {
        println!("[large holder, {} left] {}", tokens_m(self.left), self.fees.label());
        println!(
            "  detour: sold {} to bring the curve to exactly half, bet 0.25 SOL YES, bought back \
             {} for {}: the late bet cost {} (+{} base units of tokens)",
            tokens_m(self.late.sold),
            tokens_m(self.late.buy.tokens_out),
            sol(self.late.budget),
            sol_i(self.late.cost()),
            self.late.extra_tokens()
        );
        println!(
            "  forcing: bought the last {} for {}, the pool paid {} back (migrate withheld {}): exit loss {}",
            tokens_m(self.forced_left),
            sol(self.pays),
            sol(self.back),
            sol(self.withheld),
            sol_i(self.exit_loss())
        );
        println!(
            "  late bet then forcing: {}; the creator's SOL: before the detour {}, after his claim {}, \
             change {} (network fees {})",
            sol_i(self.late_then_forcing()),
            sol(self.before),
            sol(self.after),
            sol_i(self.after as i128 - self.before as i128),
            sol(self.network_fees)
        );
    }
}

/// The accepted detour (no mark set), then forcing the rest, migrate, the sale of the
/// forcing tokens into the pool, settle and every claim.
fn run_holder(fees: Fees, target_left: u64) -> Holder {
    let HolderStage { mut env, mint, t0, creator, no_side, left } = holder_stage(fees, target_left, true, false);
    let me = creator.pubkey();
    let rate = raydium::amm_config(&env.svm, &raydium::AMM_CONFIG_0).trade_fee_rate;
    let mut network_fees = 0u64;

    // Hour 1: sell down to exactly half, bet, buy back - one transaction.
    warp_to(&mut env, t0 + 3_600);
    let before = balance(&env, &me);
    let (late, tx) = detour_ok(&mut env, &mint, &creator, HALF - left);
    network_fees += tx.fee;
    assert!(late.cost() >= 0, "a round trip on the curve never gains");

    // Then he forces the rest.
    warp_by(&mut env, 60);
    let c = dumfun::curve_state(&env.svm, &mint);
    let (forced_left, forced_s) = (c.real_token_reserves, c.real_sol_reserves);
    let bought = sell_out(&mut env, &creator, &mint);
    network_fees += bought.tx.fee;
    assert_completing_purchase_is_the_formula(&bought.quote, forced_left, forced_s, fees.bps);
    assert_eq!(bought.ata_rent, 0, "he already holds a token account");
    let pays = bought.quote.sol_to_curve + bought.quote.fee;

    warp_by(&mut env, 5);
    let (withheld, fee) = migrate_checked(&mut env, &creator, &mint, fees);
    network_fees += fee;
    warp_by(&mut env, 1);
    let sold = pool_sell(&mut env, &creator, &mint, forced_left);
    network_fees += sold.tx.fee;
    let back = sold.quote.amount_out;
    assert_eq!(back, back_210(forced_left, forced_s + bought.quote.sol_to_curve - withheld, rate));

    // YES won: his 0.25 SOL takes the whole NO pool.
    let tx = settle(&mut env, &creator, &mint).expect("settle");
    network_fees += tx.fee;
    let m = market(&env, &mint);
    assert_eq!((m.state, m.settled_at), (STATE_YES_WON, now(&env)));
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out, m.half_sold_seen, m.halt_seen), (WALLET_SIDE_CAP, SIDE_CAP, 0, 0, 0));
    let (paid, tx) = claim_ok(&mut env, &creator, &mint);
    assert_eq!(paid, WALLET_SIDE_CAP + SIDE_CAP);
    network_fees += tx.fee;
    for w in &no_side {
        assert_eq!(claim_ok(&mut env, w, &mint).0, 0);
    }
    assert_eq!(market(&env, &mint).paid_out, WALLET_SIDE_CAP + SIDE_CAP);
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env));

    let after = balance(&env, &me);
    assert_eq!(
        after as i128,
        before as i128 - late.cost() - pays as i128 + back as i128 + SIDE_CAP as i128 - network_fees as i128,
        "the creator's SOL: late bet, forcing, the NO pool won, network fees"
    );
    Holder { fees, left, late, forced_left, forced_s, pays, back, withheld, before, after, network_fees }
}

/// The holder's numbers against the formulas of 2.10 at the same tokens left (the model
/// that reproduces the second table, see `extra_formulas_of_2_10_reproduce_both_tables`).
fn compare_holder_with_model(h: &Holder) {
    let (late_today, total_today) = second_table_today(h.left);
    let (late_zero, total_zero) = second_table_zero(h.left);
    println!(
        "  2.10 formulas at {} left: late bet {} / {}, late bet then forcing {} today / {} every fee zero",
        tokens_m(h.left),
        sol_i(late_today),
        sol_i(late_zero),
        sol_i(total_today),
        sol_i(total_zero)
    );
    if h.fees == TODAY {
        check_near("late bet alone, 1%", h.late.cost(), late_today, TOL_1);
        check_near("late bet then forcing, today", h.late_then_forcing(), total_today, TOL_1);
    } else {
        // "0" in the table (two decimals).
        assert!(h.late.cost() < CENTI_SOL / 2, "late bet at 0%: {}", sol_i(h.late.cost()));
        let exact = exit_210(h.forced_left, h.forced_s, 0, h.withheld, RAYDIUM_TIER_0_RATE);
        assert_eq!((h.pays, h.back), (exact.pays, exact.back), "the formula with exactly these fees");
        assert!(h.late_then_forcing() >= total_zero - TOL_1, "not below 'every fee zero'");
        assert!(h.late_then_forcing() <= total_today + TOL_1, "not above 'today'");
    }
}

/// The detour with the mark set is refused, whatever the fee.
fn holder_detour_refused_after_mark(fees: Fees) {
    let HolderStage { mut env, mint, t0, creator, .. } = holder_stage(fees, LEFT_AT_95_PERCENT, true, true);
    let me = creator.pubkey();
    warp_to(&mut env, t0 + 3_600);
    let left = curve_fields(&env, &mint).real_token_reserves;
    let (ixs, late) = detour_ixs(&env, &mint, &me, HALF - left);
    // At the moment of the bet the curve holds exactly half: only the mark is in the way.
    assert_eq!(late.sell.reserves_after.real_token, HALF);
    let before = snapshot(&env, &mint, &me);
    let err = gm_fails_with(send(&mut env, &ixs, &creator, &[]), gm_err::BETTING_CLOSED_PROGRESS);
    assert_eq!(failed_index(&err), Some(2), "the bet is what fails");
    assert_nothing_changed(&env, &mint, &me, &before, &err);
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.half_sold_seen, m.state), (0, SIDE_CAP, 1, STATE_OPEN));
    println!(
        "[large holder, {} left] {}: with half_sold_seen set the detour is refused (6006), nothing changed",
        tokens_m(left),
        fees.label()
    );
}

#[test]
fn holder_sell_down_bet_buy_back_is_refused_once_half_sold_seen_is_set_at_1_percent_fee() {
    holder_detour_refused_after_mark(TODAY);
}

#[test]
fn holder_sell_down_bet_buy_back_is_refused_once_half_sold_seen_is_set_at_0_percent_fee() {
    holder_detour_refused_after_mark(ZERO);
}

/// The second table has no row at 95% sold: the measurement must lie between its
/// neighbouring rows (50M, 94% sold, and 20M, 97.5% sold).
fn compare_holder_with_neighbouring_rows(h: &Holder) {
    let (r50, late1_50, late0_50, today_50, zero_50) = TABLE_2[3];
    let (r20, late1_20, late0_20, today_20, zero_20) = TABLE_2[4];
    assert!(h.left <= r50 && h.left >= r20);
    let c = |x: u64| x as i128 * CENTI_SOL;
    println!(
        "  2.10 second table, 50M row: {} / {}, {} / {}; 20M row: {} / {}, {} / {}",
        sol_i(c(late1_50)),
        sol_i(c(late0_50)),
        sol_i(c(today_50)),
        sol_i(c(zero_50)),
        sol_i(c(late1_20)),
        sol_i(c(late0_20)),
        sol_i(c(today_20)),
        sol_i(c(zero_20))
    );
    if h.fees == TODAY {
        assert!(h.late.cost() >= c(late1_50) - TOL_2 && h.late.cost() <= c(late1_20) + TOL_2);
        assert!(h.late_then_forcing() <= c(today_50) + TOL_2 && h.late_then_forcing() >= c(today_20) - TOL_2);
    } else {
        assert!(h.late_then_forcing() <= c(today_50) + TOL_2 && h.late_then_forcing() >= c(zero_20) - TOL_2);
    }
}

#[test]
fn holder_sell_down_bet_buy_back_without_the_mark_is_accepted_and_costs_as_2_10_says_at_1_percent_fee() {
    let h = run_holder(TODAY, LEFT_AT_95_PERCENT);
    h.print();
    compare_holder_with_model(&h);
    compare_holder_with_neighbouring_rows(&h);
}

#[test]
fn holder_sell_down_bet_buy_back_without_the_mark_is_accepted_and_costs_as_2_10_says_at_0_percent_fee() {
    let h = run_holder(ZERO, LEFT_AT_95_PERCENT);
    h.print();
    compare_holder_with_model(&h);
    compare_holder_with_neighbouring_rows(&h);
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// The formulas of 2.10, computed here with the launchpad's own constants and curve math,
/// give the numbers printed in both tables (tolerances in the file header). This tells a
/// wrong table apart from a wrong program when a sandbox comparison fails.
#[test]
fn extra_formulas_of_2_10_reproduce_both_tables() {
    assert_eq!(F_30_SOL, dumfun::VIRTUAL_SOL_OFFSET as u128);
    assert_eq!(F_279_9M_TOKENS, dumfun::VIRTUAL_TOKEN_OFFSET as u128);
    assert_eq!(F_206_9M_TOKENS, dumfun::POOL_SUPPLY as u128);
    assert_eq!(HALF * 2, dumfun::CURVE_SUPPLY, "MIN_TOKENS_LEFT is half of the curve");
    assert_eq!(LEFT_AT_95_PERCENT * 20, dumfun::CURVE_SUPPLY);

    println!("first table of 2.10 (tokens left: pays today, back today, loss today, loss every fee zero)");
    for (left, pays, back, loss, zero) in TABLE_1 {
        let s = sol_by_purchases(left);
        let today = exit_today(left, s);
        let z = exit_zero(left, s);
        println!(
            "  {}: {} {} {} {} | table {} {} {} {}",
            tokens_m(left),
            sol(today.pays),
            sol(today.back),
            sol_i(today.loss()),
            sol_i(z.loss()),
            pays,
            back,
            loss,
            zero
        );
        check_near("pays today", today.pays as i128, pays as i128 * MILLI_SOL, TOL_1);
        check_near("back today", today.back as i128, back as i128 * MILLI_SOL, TOL_1);
        check_near("loss today", today.loss(), loss as i128 * MILLI_SOL, TOL_1);
        check_near("loss every fee zero", z.loss(), zero as i128 * MILLI_SOL, TOL_1);
    }

    println!("second table of 2.10 (tokens left: late bet 1% / 0%, late bet then forcing today / every fee zero)");
    for (left, late1, late0, today, zero) in TABLE_2 {
        let (l1, t1) = second_table_today(left);
        let (l0, t0) = second_table_zero(left);
        println!(
            "  {}: {} / {}, {} / {} | table {} / {}, {} / {}",
            tokens_m(left),
            sol_i(l1),
            sol_i(l0),
            sol_i(t1),
            sol_i(t0),
            late1,
            late0,
            today,
            zero
        );
        check_near("late bet alone, 1%", l1, late1 as i128 * CENTI_SOL, TOL_2);
        check_near("late bet alone, 0%", l0, late0 as i128 * CENTI_SOL, TOL_2);
        check_near("late bet then forcing, today", t1, today as i128 * CENTI_SOL, TOL_2);
        check_near("late bet then forcing, every fee zero", t0, zero as i128 * CENTI_SOL, TOL_2);
    }
    // "almost none": read as one million and as 100,000 tokens left. With only a few
    // thousand base units left the buy-back cannot stop short of selling the curve out
    // (near the end one lamport buys thousands of base units), so the detour is not defined.
    let (late1, late0) = TABLE_2_ALMOST_NONE;
    for left in [MILLION_TOKENS, MILLION_TOKENS / 10] {
        let late_1 = plan_late_bet(purchases_only(left), 100, HALF - left).cost();
        let late_0 = plan_late_bet(purchases_only(left), 0, HALF - left).cost();
        println!("  almost none ({left} base units left): {} / {} | table {late1} / {late0}", sol_i(late_1), sol_i(late_0));
        check_near("late bet alone with almost none left, 1%", late_1, late1 as i128 * CENTI_SOL, TOL_2);
        check_near("late bet alone with almost none left, 0%", late_0, late0 as i128 * CENTI_SOL, TOL_2);
    }
}

/// Forcing measured in the sandbox at every other row of the first table (the row "half"
/// is the main test): the completing purchase, `migrate`, the sale into the pool. Also the
/// claim of 2.10: forcing costs more than the 2 SOL a forced YES can be worth until fewer
/// than 84 million tokens are left.
fn forcing_cost_at(fees: Fees, target_left: u64) -> (u64, u64, Exit, u64) {
    let mut env = setup();
    apply_fees(&mut env, fees);
    let creator = wallet(&mut env, SOL);
    let launch = create_token(&mut env, &creator, None);
    let (mint, t0) = (launch.mint, launch.created_at);
    if target_left < dumfun::CURVE_SUPPLY {
        warp_to(&mut env, t0 + 60);
        let buyer = wallet(&mut env, 100 * SOL);
        buy_until_left(&mut env, &buyer, &mint, target_left).expect("a purchase that leaves the row");
    }
    let attacker = wallet(&mut env, 100 * SOL);
    let me = attacker.pubkey();
    let before = balance(&env, &me);
    let mut network_fees = 0u64;

    warp_to(&mut env, t0 + 3_600);
    let c = dumfun::curve_state(&env.svm, &mint);
    let (left, s) = (c.real_token_reserves, c.real_sol_reserves);
    let bought = sell_out(&mut env, &attacker, &mint);
    network_fees += bought.tx.fee;
    assert_completing_purchase_is_the_formula(&bought.quote, left, s, fees.bps);
    warp_by(&mut env, 5);
    let (withheld, fee) = migrate_checked(&mut env, &attacker, &mint, fees);
    network_fees += fee;
    warp_by(&mut env, 1);
    let sold = pool_sell(&mut env, &attacker, &mint, left);
    network_fees += sold.tx.fee;
    network_fees += close_token_account(&mut env, &attacker, &mint).fee;
    let exit = Exit { pays: bought.quote.sol_to_curve + bought.quote.fee, back: sold.quote.amount_out };
    let model = exit_210(left, s, fees.bps, withheld, RAYDIUM_TIER_0_RATE);
    assert_eq!((exit.pays, exit.back), (model.pays, model.back), "the formula of 2.10 with exactly these fees");
    let after = balance(&env, &me);
    assert_eq!(after as i128, before as i128 - exit.loss() - network_fees as i128);
    println!(
        "  [{}] {} left, S = {}: pays {}, back {}, loss {}; the buyer's SOL before {}, after {}",
        fees.label(),
        tokens_m(left),
        sol(s),
        sol(exit.pays),
        sol(exit.back),
        sol_i(exit.loss()),
        sol(before),
        sol(after)
    );
    (left, s, exit, withheld)
}

#[test]
fn extra_forcing_cost_at_every_other_row_of_the_first_table() {
    for (row, pays, back, loss, zero) in TABLE_1 {
        if row == HALF {
            continue;
        }
        let (left, s, today, _) = forcing_cost_at(TODAY, row);
        assert!(left >= row && left - row < MILLION_TOKENS);
        assert!(s.abs_diff(sol_by_purchases(left)) <= 2);
        check_near("buyer pays today", today.pays as i128, pays as i128 * MILLI_SOL, TOL_1);
        check_near("gets back from the pool", today.back as i128, back as i128 * MILLI_SOL, TOL_1);
        check_near("loss today", today.loss(), loss as i128 * MILLI_SOL, TOL_1);

        let (_, _, at_zero, _) = forcing_cost_at(ZERO, row);
        assert!(at_zero.loss() >= zero as i128 * MILLI_SOL - TOL_1, "not below the 'every fee zero' column");
        assert!(at_zero.loss() <= today.loss(), "not above today");

        // 2.10, point 2: dearer than the 2 SOL a forced YES can be worth down to 84M left.
        if row >= 84 * MILLION_TOKENS {
            assert!(today.loss() > 2 * SOL as i128 && at_zero.loss() > 2 * SOL as i128);
        } else {
            assert!(today.loss() < 2 * SOL as i128);
        }
    }
}

/// Sell down to one base unit short of half, bet, buy back: refused with
/// BettingClosedProgress. With real trades only, the curve holds half minus one base unit
/// at the moment of the bet (the main holder test shows exactly half is accepted).
#[test]
fn extra_holder_selling_one_base_unit_short_of_half_is_refused() {
    let HolderStage { mut env, mint, t0, creator, .. } = holder_stage(TODAY, LEFT_AT_95_PERCENT, true, false);
    let me = creator.pubkey();
    warp_to(&mut env, t0 + 3_600);
    let left = curve_fields(&env, &mint).real_token_reserves;
    let (ixs, late) = detour_ixs(&env, &mint, &me, HALF - left - 1);
    assert_eq!(late.sell.reserves_after.real_token, HALF - 1);
    let before = snapshot(&env, &mint, &me);
    let err = gm_fails_with(send(&mut env, &ixs, &creator, &[]), gm_err::BETTING_CLOSED_PROGRESS);
    assert_eq!(failed_index(&err), Some(2));
    assert_nothing_changed(&env, &mint, &me, &before, &err);

    // One more base unit sold: exactly half at the moment of the bet, accepted.
    let (late, _) = detour_ok(&mut env, &mint, &creator, HALF - left);
    assert_eq!(late.sell.reserves_after.real_token, HALF);
}

/// The detour at every row of the second table that a creator with 380 million tokens can
/// reach (he cannot sell down to half with "almost none" left), compared with the table.
fn holder_at_every_row(fees: Fees) {
    for (row, late1, late0, today, zero) in TABLE_2 {
        let h = run_holder(fees, row);
        h.print();
        compare_holder_with_model(&h);
        assert!(h.left >= row && h.left - row < MILLION_TOKENS);
        let c = |x: u64| x as i128 * CENTI_SOL;
        if fees == TODAY {
            check_near("late bet alone, 1%", h.late.cost(), c(late1), TOL_2);
            check_near("late bet then forcing, today", h.late_then_forcing(), c(today), TOL_2);
        } else {
            check_near("late bet alone, 0%", h.late.cost(), c(late0), TOL_2);
            assert!(h.late_then_forcing() >= c(zero) - TOL_2, "not below 'every fee zero'");
            assert!(h.late_then_forcing() <= c(today) + TOL_2, "not above 'today'");
        }
    }
}

#[test]
fn extra_holder_detour_at_every_row_of_the_second_table_at_1_percent_fee() {
    holder_at_every_row(TODAY);
}

#[test]
fn extra_holder_detour_at_every_row_of_the_second_table_at_0_percent_fee() {
    holder_at_every_row(ZERO);
}

/// 2.8: "A bet that creates a market by such a detour gains nothing: nobody can bet against
/// it, and a one-sided market is cancelled." Nobody has bet; the holder's detour creates
/// the market; a NO bet is refused (the curve is below half again); he forces YES; settle
/// cancels the market (state 3) and he gets exactly his stake back.
#[test]
fn extra_detour_bet_that_creates_the_market_gains_nothing() {
    let HolderStage { mut env, mint, t0, creator, left, .. } = holder_stage(TODAY, LEFT_AT_95_PERCENT, false, false);
    let me = creator.pubkey();
    warp_to(&mut env, t0 + 3_600);
    let (late, _) = detour_ok(&mut env, &mint, &creator, HALF - left);
    assert_eq!(late.sell.reserves_after.real_token, HALF);
    let m = market(&env, &mint);
    assert_eq!((m.created_at, m.yes_pool, m.no_pool, m.state), (t0, WALLET_SIDE_CAP, 0, STATE_OPEN));
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env) + WALLET_SIDE_CAP);

    // Nobody can bet against it: the curve is below half again.
    let no_bettor = wallet(&mut env, SOL);
    let before = snapshot(&env, &mint, &no_bettor.pubkey());
    let err = gm_fails_with(bet(&mut env, &no_bettor, &mint, NO, WALLET_SIDE_CAP), gm_err::BETTING_CLOSED_PROGRESS);
    assert_nothing_changed(&env, &mint, &no_bettor.pubkey(), &before, &err);

    // He forces YES and settles: cancelled, one side had no bets.
    warp_by(&mut env, 60);
    let after_detour = balance(&env, &me);
    let bought = sell_out(&mut env, &creator, &mint);
    assert_eq!(bought.ata_rent, 0);
    let settle_tx = settle(&mut env, &creator, &mint).expect("settle");
    let m = market(&env, &mint);
    assert_eq!((m.state, m.settled_at), (STATE_CANCELLED_ONE_SIDED, now(&env)));
    assert_eq!((m.yes_pool, m.no_pool, m.paid_out, m.half_sold_seen, m.halt_seen), (WALLET_SIDE_CAP, 0, 0, 0, 0));
    let pos_rent = balance(&env, &position_of(&mint, &me));
    let (paid, claim_tx) = claim_ok(&mut env, &creator, &mint);
    assert_eq!(paid, WALLET_SIDE_CAP, "exactly his stake back");
    assert_eq!(market(&env, &mint).paid_out, WALLET_SIDE_CAP);
    assert_eq!(balance(&env, &market_address(&mint)), market_creation_cost(&env), "only the reserve stays");
    // From the market he got his stake and the position's rent back, nothing more.
    assert_eq!(
        balance(&env, &me),
        after_detour - (bought.quote.sol_to_curve + bought.quote.fee) - bought.tx.fee - settle_tx.fee
            + WALLET_SIDE_CAP
            + pos_rent
            - claim_tx.fee
    );
}

/// A purchase that takes the curve below half, then a bet, in one transaction: refused
/// with BettingClosedProgress. Rule 3 reads the curve at the moment of the bet, also
/// inside a transaction.
#[test]
fn extra_purchase_below_half_then_bet_in_one_transaction_is_refused() {
    let AtHalf { mut env, mint, t0, .. } = token_at_half_with_full_no_pool(TODAY);
    let attacker = wallet(&mut env, 100 * SOL);
    let me = attacker.pubkey();
    warp_to(&mut env, t0 + 3_600);
    let reserves = dumfun::curve_state(&env.svm, &mint).reserves();
    let budget = smallest_budget(reserves, TODAY.bps, |q| q.reserves_after.real_token < HALF);
    let quote = curve::quote_buy(reserves, budget, TODAY.bps).unwrap();
    assert!(!quote.completes);
    let mut ixs = vec![ix_compute_unit_limit(1_000_000)];
    ixs.extend(ixs_buy(&me, &mint, budget, quote.tokens_out));
    ixs.push(ix_bet(&me, &mint, YES, WALLET_SIDE_CAP));

    let before = snapshot(&env, &mint, &me);
    let err = gm_fails_with(send(&mut env, &ixs, &attacker, &[]), gm_err::BETTING_CLOSED_PROGRESS);
    assert_eq!(failed_index(&err), Some(3), "the bet is what fails");
    assert_nothing_changed(&env, &mint, &me, &before, &err);
}

/// 2.10 describes the purchase, `migrate` and the sale into the new pool as "one
/// transaction or bundle so that nobody can get in between". Raydium opens a new pool one
/// second after `migrate` creates it: a sale in the same second is refused by Raydium
/// (NotApproved), so the exit is a second transaction one second later. Swaps by anybody
/// else are refused in that second too. The sale one second later gets the same price.
#[test]
fn extra_the_new_pool_opens_one_second_after_migrate() {
    let AtHalf { mut env, mint, t0, .. } = token_at_half_with_full_no_pool(TODAY);
    let attacker = wallet(&mut env, 100 * SOL);
    let me = attacker.pubkey();
    warp_to(&mut env, t0 + 3_600);
    let left = curve_fields(&env, &mint).real_token_reserves;
    sell_out(&mut env, &attacker, &mint);
    migrate_checked(&mut env, &attacker, &mint, TODAY);
    let opened_at = now(&env);
    let quote = pool_quote_sell(&env, &mint, left);

    let held = balance(&env, &me);
    let err = fails_with(
        send(&mut env, &ixs_pool_sell(&me, &mint, left, quote.amount_out), &attacker, &[]),
        raydium::error::NOT_APPROVED,
    );
    assert_eq!(failing_program(&err), Some(RAYDIUM_CPMM_PROGRAM_ID));
    assert_eq!(now(&env), opened_at, "still the second of migrate");
    assert_eq!(balance(&env, &me), held - err.fee);
    assert_eq!(tokens_of(&env, &me, &mint), left);
    println!(
        "  a pool sale in the second of migrate: refused by Raydium (NotApproved); the attacker's SOL \
         before {}, after {} (network fee only)",
        sol(held),
        sol(balance(&env, &me))
    );

    warp_by(&mut env, 1);
    let sold = pool_sell(&mut env, &attacker, &mint, left);
    assert_eq!(sold.quote.amount_out, quote.amount_out, "nobody traded the pool in between");
}

/// 2.10, limits: if nobody sends `migrate` (as when Raydium cannot be used) and nobody puts
/// graduations on hold, the attacker sells back to the curve seven days after the sell-out
/// and "loses only the launchpad's fee twice: about 1.36 SOL from the half-way point at 1%,
/// nothing at a fee of zero". The YES result stands: `completed_at` does not change. The
/// design accepts this openly; the test records what it costs.
fn reopen_instead_of_raydium(fees: Fees) -> i128 {
    let AtHalf { mut env, mint, t0, no_side, .. } = token_at_half_with_full_no_pool(fees);
    let yes_side: Vec<Keypair> = vec![wallet(&mut env, 100 * SOL), wallet(&mut env, SOL), wallet(&mut env, SOL), wallet(&mut env, SOL)];
    let attacker = &yes_side[0];
    let mine: Vec<Address> = yes_side.iter().map(|k| k.pubkey()).collect();
    let before = total(&env, &mine);
    let mut network_fees = 0u64;
    warp_to(&mut env, t0 + 900);
    for w in &yes_side {
        network_fees += bet_ok(&mut env, w, &mint, YES, WALLET_SIDE_CAP).fee;
    }

    warp_to(&mut env, t0 + 3_600);
    let left = curve_fields(&env, &mint).real_token_reserves;
    let bought = sell_out(&mut env, attacker, &mint);
    network_fees += bought.tx.fee;
    let completed_at = curve_fields(&env, &mint).completed_at;
    assert_eq!(completed_at, t0 + 3_600);

    // Seven days later the unmigrated curve takes sales again; he sells everything back.
    warp_to(&mut env, completed_at + dumfun::REOPEN_DELAY_SECONDS);
    let sold = sell_tokens(&mut env, attacker, &mint, left);
    network_fees += sold.tx.fee;
    let c = dumfun::curve_state(&env.svm, &mint);
    assert!(!c.complete && !c.migrated && c.real_token_reserves == left);
    assert_eq!(c.completed_at, completed_at, "completed_at never changes");
    network_fees += close_token_account(&mut env, attacker, &mint).fee;

    // Settled after the re-opening: YES stands.
    let tx = settle(&mut env, attacker, &mint).expect("settle");
    network_fees += tx.fee;
    let m = market(&env, &mint);
    assert_eq!((m.state, m.settled_at), (STATE_YES_WON, now(&env)));
    for w in &yes_side {
        let (paid, tx) = claim_ok(&mut env, w, &mint);
        assert_eq!(paid, 2 * WALLET_SIDE_CAP);
        network_fees += tx.fee;
    }
    for w in &no_side {
        assert_eq!(claim_ok(&mut env, w, &mint).0, 0);
    }

    let round_trip = (bought.quote.sol_to_curve + bought.quote.fee) as i128 - sold.quote.sol_to_seller as i128;
    let after = total(&env, &mine);
    assert_eq!(after as i128, before as i128 - round_trip + SIDE_CAP as i128 - network_fees as i128);
    println!(
        "[re-open after seven days instead of Raydium] {}: bought the rest for {}, sold it back for {}: \
         round trip {}; the attacker's four wallets before {}, after {}, change {}",
        fees.label(),
        sol(bought.quote.sol_to_curve + bought.quote.fee),
        sol(sold.quote.sol_to_seller),
        sol_i(round_trip),
        sol(before),
        sol(after),
        sol_i(after as i128 - before as i128)
    );
    round_trip
}

#[test]
fn extra_reopen_after_seven_days_instead_of_raydium_costs_only_the_fee_twice() {
    // "about 1.36 SOL from the half-way point at 1%" (two decimals: TOL_2).
    let at_1_percent = reopen_instead_of_raydium(TODAY);
    check_near("re-open round trip at 1%", at_1_percent, 136 * CENTI_SOL, TOL_2);
    // "nothing at a fee of zero".
    let at_0_percent = reopen_instead_of_raydium(ZERO);
    assert!(at_0_percent >= 0 && at_0_percent < CENTI_SOL / 2, "round trip at 0%: {}", sol_i(at_0_percent));
}
