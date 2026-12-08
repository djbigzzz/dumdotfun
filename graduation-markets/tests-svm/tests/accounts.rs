//! accounts (DESIGN.md 3.2): a fake curve in every form: an account of another program with
//! the right bytes; the genuine curve of another mint; the launchpad's `Config` passed as a
//! curve; a market of another mint passed to `settle` and to `observe`; a fake config, and a
//! genuine curve passed as config, to `bet`, `observe` and `settle`. SOL sent to a market
//! address and to a position address before they exist and after: creation works, payouts
//! are unchanged. The rent price raised from 5,080 to 6,960 lamports per byte after the
//! bets: every claim still works. The rent price falling after the accounts exist: bets,
//! claims and the close of positions work to the lamport and nothing is stranded.
//!
//! Every fake is built here by hand with `set_account` at an address where nothing genuine
//! lives: an account owned by another program, a copy of a genuine account somewhere else,
//! or a genuine account of the wrong kind or of another mint. Each refusal has exactly one
//! wrong account: the same transaction with the genuine account would succeed, and most
//! tests send it afterwards to show that.
//!
//! No genuine launchpad account is changed, with one exception that says so where it
//! happens: `extra_config_at_the_genuine_address_that_differs_in_one_check_is_refused`
//! replaces the sandbox's copy of the launchpad's `Config` for a moment and puts it back.
//! Three tests keep a hand-made, launchpad-owned curve at the curve address of a mint the
//! launchpad never launched (`extra_bet_refuses_a_curve_that_differs_from_a_genuine_one_in_one_check`,
//! `extra_curve_whose_created_at_differs_from_the_markets_is_refused` and
//! `extra_created_at_check_sits_between_the_checks_around_it`), to reach checks that no
//! genuine account can fail.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use solana_account::Account;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

// Byte offsets inside the launchpad's accounts (DESIGN 2.5; the rest from the kit's
// decoders in dumfun/mod.rs).
const CURVE_MINT_AT: usize = 8;
const CURVE_RESERVES_AT: usize = 80;
const CURVE_COMPLETED_AT_AT: usize = 130;
const CURVE_BUMP_AT: usize = 146;
const CONFIG_PAUSED_FLAG_AT: usize = 146;
const CONFIG_PAUSED_AT_AT: usize = 149;
const CONFIG_RESUME_AT_AT: usize = 157;

/// The owner of the fakes "of another program": a program id nobody controls here.
fn another_program() -> Address {
    Keypair::new().pubkey()
}

/// A fresh address where nothing lives.
fn nowhere() -> Address {
    Keypair::new().pubkey()
}

/// A fresh token, created by a throwaway wallet; returns (mint, created_at).
fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// Two wallets bet 0.1 SOL on YES and 0.1 SOL on NO (both checked by `bet_ok`).
fn two_sided(env: &mut Env, mint: &Address) -> (Keypair, Keypair) {
    let y = wallet(env, SOL);
    let n = wallet(env, SOL);
    warp_by(env, 30);
    bet_ok(env, &y, mint, YES, SOL / 10);
    bet_ok(env, &n, mint, NO, SOL / 10);
    (y, n)
}

/// The raw bytes of an account that exists.
fn data_of(env: &Env, address: &Address) -> Vec<u8> {
    account_data(&env.svm, address).unwrap_or_else(|| panic!("{address} does not exist"))
}

/// Puts an account built by hand at `address` (rent-exempt at today's price). Only ever
/// used at an address where no genuine account lives.
fn plant(env: &mut Env, address: Address, owner: Address, data: Vec<u8>) {
    // Guard: never the launchpad's Config, and never a genuine curve (a launchpad account at
    // the curve address of the mint it names, where that mint really exists).
    assert_ne!(address, LAUNCHPAD_CONFIG, "never overwrite the launchpad's Config");
    if let Some(existing) = env.svm.get_account(&address) {
        let genuine_curve = existing.owner == LAUNCHPAD_ID
            && existing.data.len() >= 40
            && curve_address(&read_address(&existing.data, 8)) == address
            && account_exists(&env.svm, &read_address(&existing.data, 8));
        assert!(!genuine_curve, "never overwrite a genuine curve ({address})");
    }
    let lamports = rent_for(env, data.len());
    env.svm
        .set_account(address, Account { lamports, data, owner, executable: false, rent_epoch: u64::MAX })
        .unwrap_or_else(|e| panic!("cannot plant a fake at {address}: {e}"));
}

/// (lamports, owner, data) of each address; `None` for nothing there.
type Snapshot = Vec<(Address, Option<(u64, Address, Vec<u8>)>)>;

fn snapshot(env: &Env, addresses: &[Address]) -> Snapshot {
    addresses
        .iter()
        .map(|a| {
            let state = env
                .svm
                .get_account(a)
                .filter(|x| x.lamports > 0 || !x.data.is_empty())
                .map(|x| (x.lamports, x.owner, x.data));
            (*a, state)
        })
        .collect()
}

/// Sends `ixs` from `payer`, asserts the refusal with `code` by a graduation_markets
/// instruction, that none of the `watch` accounts changed, and that the payer lost only
/// the network fee.
fn refused_and_unchanged(env: &mut Env, ixs: &[Instruction], payer: &Keypair, code: u32, watch: &[Address]) -> TxErr {
    assert!(!watch.contains(&payer.pubkey()), "the payer is checked separately");
    let before = snapshot(env, watch);
    let payer_before = balance(env, &payer.pubkey());
    let e = gm_fails_with(send(env, ixs, payer, &[]), code);
    assert_eq!(snapshot(env, watch), before, "a refused transaction changes nothing");
    assert_eq!(balance(env, &payer.pubkey()), payer_before - e.fee, "the sender lost only the network fee");
    e
}

/// The accounts a bet touches, to check that a refused bet changed nothing.
fn bet_watch(a: &BetAccounts) -> Vec<Address> {
    vec![a.mint, a.bonding_curve, a.launchpad_config, a.market, a.position, curve_address(&a.mint), LAUNCHPAD_CONFIG]
}

fn market_watch(a: &MarketAccounts) -> Vec<Address> {
    vec![a.market, a.bonding_curve, a.launchpad_config, LAUNCHPAD_CONFIG]
}

/// The bet that the refusal tests spoil one account of: 0.1 SOL on YES.
const STAKE: u64 = SOL / 10;

/// Sells the curve out (one purchase); `completed_at` becomes now.
fn sell_the_curve_out(env: &mut Env, mint: &Address) {
    let whale = wallet(env, 100 * SOL);
    warp_by(env, 60);
    sell_out(env, &whale, mint);
}

/// Moves the curve to fewer than half of its tokens unsold (real purchases).
fn buy_past_half(env: &mut Env, mint: &Address) {
    let buyer = wallet(env, 50 * SOL);
    warp_by(env, 60);
    buy_until_below(env, &buyer, mint, MIN_TOKENS_LEFT);
    assert!(curve_fields(env, mint).real_token_reserves < MIN_TOKENS_LEFT);
}

/// A copy of the genuine curve of `mint`, rewritten for the never-launched mint `fake_mint`
/// (mint at 8 and the canonical bump of its curve address at 146), so that only what a
/// test changes afterwards differs from a genuine curve of `fake_mint`.
fn curve_bytes_for(env: &Env, mint: &Address, fake_mint: &Address) -> Vec<u8> {
    let mut d = data_of(env, &curve_address(mint));
    d[CURVE_MINT_AT..CURVE_MINT_AT + 32].copy_from_slice(fake_mint.as_ref());
    d[CURVE_BUMP_AT] = pda(&[CURVE_SEED, fake_mint.as_ref()], &LAUNCHPAD_ID).1;
    d
}

/// Settles `mint` with the standard accounts and returns the new state.
fn settle_now(env: &mut Env, mint: &Address) -> u8 {
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    let m = market(env, mint);
    assert_eq!(m.settled_at, now(env));
    m.state
}

// ---------------------------------------------------------------------------------------
// Fake curves passed to bet
// ---------------------------------------------------------------------------------------

/// An account of another program with the right bytes. First at the very address of the
/// curve of a mint the launchpad never launched, so that the owner is the only thing that
/// differs from a genuine curve; then, as an attacker can actually make it, a copy of a
/// real token's curve held by his own program at an address of his choosing.
#[test]
fn bet_refuses_a_curve_owned_by_another_program_with_the_right_bytes() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);

    // At the curve address of a never-launched mint, owned by another program.
    let fake_mint = nowhere();
    let bytes = curve_bytes_for(&env, &mint, &fake_mint);
    plant(&mut env, curve_address(&fake_mint), another_program(), bytes);
    let a = BetAccounts::standard(&bettor.pubkey(), &fake_mint);
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CURVE, &bet_watch(&a));
    assert!(try_market(&env, &fake_mint).is_none(), "no market was created");

    // A copy of the real token's curve, held by another program somewhere else.
    let fake = nowhere();
    let bytes = data_of(&env, &curve_address(&mint));
    plant(&mut env, fake, another_program(), bytes);
    let a = BetAccounts { bonding_curve: fake, ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CURVE, &bet_watch(&a));
    assert!(try_market(&env, &mint).is_none(), "no market was created");

    // The same bet with the genuine curve is accepted.
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

/// The genuine curve of another mint.
#[test]
fn bet_refuses_the_genuine_curve_of_another_mint() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (other, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let a = BetAccounts { bonding_curve: curve_address(&other), ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CURVE, &bet_watch(&a));
    assert!(try_market(&env, &mint).is_none() && try_market(&env, &other).is_none());
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

/// The launchpad's `Config` passed as the curve.
#[test]
fn bet_refuses_the_launchpad_config_as_curve() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let a = BetAccounts { bonding_curve: LAUNCHPAD_CONFIG, ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CURVE, &bet_watch(&a));
    assert!(try_market(&env, &mint).is_none());
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

// ---------------------------------------------------------------------------------------
// Fake curves passed to observe. The market's curve is past half, so the genuine observe
// would set half_sold_seen.
// ---------------------------------------------------------------------------------------

/// A token with a two-sided market whose curve is past half (nothing observed yet).
fn market_past_half(env: &mut Env) -> Address {
    let (mint, _) = launch(env);
    two_sided(env, &mint);
    buy_past_half(env, &mint);
    assert_eq!(market(env, &mint).half_sold_seen, 0);
    mint
}

fn observe_with(env: &mut Env, a: &MarketAccounts, code: u32) {
    let crank = wallet(env, SOL);
    refused_and_unchanged(env, &[ix_observe_with(a)], &crank, code, &market_watch(a));
}

fn observe_genuine_marks_half(env: &mut Env, mint: &Address) {
    let crank = wallet(env, SOL);
    observe(env, &crank, mint).unwrap_or_else(|e| panic!("observe failed:\n{e:?}"));
    assert_eq!(market(env, mint).half_sold_seen, 1);
}

/// A copy of the market's curve with the right bytes, held by another program.
#[test]
fn observe_refuses_a_curve_owned_by_another_program_with_the_right_bytes() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    let fake = nowhere();
    let bytes = data_of(&env, &curve_address(&mint));
    plant(&mut env, fake, another_program(), bytes);
    observe_with(&mut env, &MarketAccounts { bonding_curve: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CURVE);
    observe_genuine_marks_half(&mut env, &mint);
}

/// The genuine curve of another mint.
#[test]
fn observe_refuses_the_genuine_curve_of_another_mint() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    let (other, _) = launch(&mut env);
    observe_with(
        &mut env,
        &MarketAccounts { bonding_curve: curve_address(&other), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    observe_genuine_marks_half(&mut env, &mint);
}

/// The launchpad's `Config` passed as the curve.
#[test]
fn observe_refuses_the_launchpad_config_as_curve() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    observe_with(
        &mut env,
        &MarketAccounts { bonding_curve: LAUNCHPAD_CONFIG, ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    observe_genuine_marks_half(&mut env, &mint);
}

/// The market of another mint with this curve: the other market's curve is above half, so
/// accepting this curve would wrongly mark it.
#[test]
fn observe_refuses_a_market_of_another_mint() {
    let mut env = setup();
    let (other, _) = launch(&mut env);
    two_sided(&mut env, &other);
    let mint = market_past_half(&mut env);
    assert!(curve_fields(&env, &other).real_token_reserves >= MIN_TOKENS_LEFT);
    observe_with(
        &mut env,
        &MarketAccounts { market: market_address(&other), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    assert_eq!(market(&env, &other).half_sold_seen, 0);
    observe_genuine_marks_half(&mut env, &mint);
    let crank = wallet(&mut env, SOL);
    gm_fails_with(observe(&mut env, &crank, &other), gm_err::NOTHING_TO_MARK);
}

// ---------------------------------------------------------------------------------------
// Fake curves passed to settle. The market's curve has sold out, so the genuine settle
// gives YES.
// ---------------------------------------------------------------------------------------

/// A token with a two-sided market whose curve has sold out (not settled yet).
fn market_sold_out(env: &mut Env) -> Address {
    let (mint, _) = launch(env);
    two_sided(env, &mint);
    sell_the_curve_out(env, &mint);
    mint
}

fn settle_with(env: &mut Env, a: &MarketAccounts, code: u32) {
    let crank = wallet(env, SOL);
    refused_and_unchanged(env, &[ix_settle_with(a)], &crank, code, &market_watch(a));
}

/// A copy of the market's curve with the right bytes, held by another program.
#[test]
fn settle_refuses_a_curve_owned_by_another_program_with_the_right_bytes() {
    let mut env = setup();
    let mint = market_sold_out(&mut env);
    let fake = nowhere();
    let bytes = data_of(&env, &curve_address(&mint));
    plant(&mut env, fake, another_program(), bytes);
    settle_with(&mut env, &MarketAccounts { bonding_curve: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CURVE);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

/// The genuine curve of another mint.
#[test]
fn settle_refuses_the_genuine_curve_of_another_mint() {
    let mut env = setup();
    let mint = market_sold_out(&mut env);
    let (other, _) = launch(&mut env);
    settle_with(
        &mut env,
        &MarketAccounts { bonding_curve: curve_address(&other), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

/// The launchpad's `Config` passed as the curve.
#[test]
fn settle_refuses_the_launchpad_config_as_curve() {
    let mut env = setup();
    let mint = market_sold_out(&mut env);
    settle_with(
        &mut env,
        &MarketAccounts { bonding_curve: LAUNCHPAD_CONFIG, ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

/// The market of another mint with this sold-out curve: accepting it would settle the
/// other market YES although its own curve never sold out.
#[test]
fn settle_refuses_a_market_of_another_mint() {
    let mut env = setup();
    let (other, _) = launch(&mut env);
    two_sided(&mut env, &other);
    let mint = market_sold_out(&mut env);
    settle_with(
        &mut env,
        &MarketAccounts { market: market_address(&other), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CURVE,
    );
    assert_eq!(market(&env, &other).state, STATE_OPEN);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
    let crank = wallet(&mut env, SOL);
    gm_fails_with(settle(&mut env, &crank, &other), gm_err::TOO_EARLY);
}

// ---------------------------------------------------------------------------------------
// Fake configs, and a genuine curve passed as config, to bet, observe and settle
// ---------------------------------------------------------------------------------------

/// A copy of the launchpad's `Config` with the right bytes, held by another program.
fn fake_config(env: &mut Env) -> Address {
    let fake = nowhere();
    let bytes = data_of(env, &LAUNCHPAD_CONFIG);
    plant(env, fake, another_program(), bytes);
    fake
}

#[test]
fn bet_refuses_a_fake_config() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let fake = fake_config(&mut env);
    let a = BetAccounts { launchpad_config: fake, ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CONFIG, &bet_watch(&a));
    assert!(try_market(&env, &mint).is_none());
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

#[test]
fn bet_refuses_a_genuine_curve_as_config() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let a = BetAccounts { launchpad_config: curve_address(&mint), ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CONFIG, &bet_watch(&a));
    assert!(try_market(&env, &mint).is_none());
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

#[test]
fn observe_refuses_a_fake_config() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    let fake = fake_config(&mut env);
    observe_with(&mut env, &MarketAccounts { launchpad_config: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CONFIG);
    observe_genuine_marks_half(&mut env, &mint);
}

#[test]
fn observe_refuses_a_genuine_curve_as_config() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    observe_with(
        &mut env,
        &MarketAccounts { launchpad_config: curve_address(&mint), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CONFIG,
    );
    observe_genuine_marks_half(&mut env, &mint);
}

#[test]
fn settle_refuses_a_fake_config() {
    let mut env = setup();
    let mint = market_sold_out(&mut env);
    let fake = fake_config(&mut env);
    settle_with(&mut env, &MarketAccounts { launchpad_config: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CONFIG);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

#[test]
fn settle_refuses_a_genuine_curve_as_config() {
    let mut env = setup();
    let mint = market_sold_out(&mut env);
    settle_with(
        &mut env,
        &MarketAccounts { launchpad_config: curve_address(&mint), ..MarketAccounts::standard(&mint) },
        gm_err::INVALID_CONFIG,
    );
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

// ---------------------------------------------------------------------------------------
// SOL sent to a market address and to a position address
// ---------------------------------------------------------------------------------------

/// A stranger sends `lamports` to `to` with a System transfer.
fn gift(env: &mut Env, to: &Address, lamports: u64) {
    let stranger = wallet(env, lamports + SOL);
    send(env, &[ix_transfer_sol(&stranger.pubkey(), to, lamports)], &stranger, &[])
        .unwrap_or_else(|e| panic!("transfer to {to} failed:\n{e:?}"));
}

/// The bets of the SOL tests: X 0.15 YES (creates the market), Y 0.25 YES, Z 0.11 NO.
/// YES wins: X gets 150,000,000 + floor(150,000,000 x 110,000,000 / 400,000,000) =
/// 191,250,000; Y gets 250,000,000 + 68,750,000 = 318,750,000; Z gets 0. No dust.
const X_STAKE: u64 = 150_000_000;
const Y_STAKE: u64 = 250_000_000;
const Z_STAKE: u64 = 110_000_000;
const X_PAID: u64 = 191_250_000;
const Y_PAID: u64 = 318_750_000;

struct Xyz {
    x: Keypair,
    y: Keypair,
    z: Keypair,
}

fn xyz(env: &mut Env) -> Xyz {
    Xyz { x: wallet(env, SOL), y: wallet(env, SOL), z: wallet(env, SOL) }
}

/// The three bets (each checked by `bet_ok`: the bettor pays exactly the stake, the
/// network fee, and for a new account its cost less what is already at its address).
fn bet_xyz(env: &mut Env, mint: &Address, w: &Xyz) {
    bet_ok(env, &w.x, mint, YES, X_STAKE);
    bet_ok(env, &w.y, mint, YES, Y_STAKE);
    bet_ok(env, &w.z, mint, NO, Z_STAKE);
    let m = market(env, mint);
    assert_eq!((m.yes_pool, m.no_pool, m.state), (X_STAKE + Y_STAKE, Z_STAKE, STATE_OPEN));
}

/// Claims of X, Y, Z (each checked by `claim_ok`); returns the three amounts.
fn claim_xyz(env: &mut Env, mint: &Address, w: &Xyz) -> [u64; 3] {
    let x = claim_ok(env, &w.x, mint).0;
    let y = claim_ok(env, &w.y, mint).0;
    let z = claim_ok(env, &w.z, mint).0;
    [x, y, z]
}

/// Before the accounts exist. Token A: 700,000 lamports at the market address (less than
/// MARKET_RESERVE) and 2 SOL at X's position address. Token B: 2 SOL at the market address
/// and 700,000 lamports at X's position address (less than a position's rent). Token R: the
/// same bets with nothing sent. Creation works and costs X only what is missing; every
/// payout equals R's and the table's; the SOL sent stays in the market, or goes to X with
/// his position's lamports when he closes it.
#[test]
fn sol_sent_to_market_and_position_addresses_before_they_exist_changes_nothing() {
    let mut env = setup();
    let (a, _) = launch(&mut env);
    let (b, _) = launch(&mut env);
    let (r, _) = launch(&mut env);
    let (wa, wb, wr) = (xyz(&mut env), xyz(&mut env), xyz(&mut env));
    warp_by(&mut env, 30);

    let small = 700_000;
    assert!(small < MARKET_RESERVE && small < position_rent(&env));
    gift(&mut env, &market_address(&a), small);
    gift(&mut env, &position_of(&a, &wa.x.pubkey()), 2 * SOL);
    gift(&mut env, &market_address(&b), 2 * SOL);
    gift(&mut env, &position_of(&b, &wb.x.pubkey()), small);
    assert!(try_market(&env, &a).is_none() && try_market(&env, &b).is_none());

    // X's first bet creates the market and his position on top of the SOL already there.
    let market_cost = market_creation_cost(&env);
    let pos_rent = position_rent(&env);
    let xa = balance(&env, &wa.x.pubkey());
    let tx = bet_ok(&mut env, &wa.x, &a, YES, X_STAKE);
    assert_eq!(xa - balance(&env, &wa.x.pubkey()), X_STAKE + (market_cost - small) + tx.fee, "A: X pays only what is missing");
    assert_eq!(balance(&env, &market_address(&a)), market_cost + X_STAKE);
    assert_eq!(balance(&env, &position_of(&a, &wa.x.pubkey())), 2 * SOL);
    let xb = balance(&env, &wb.x.pubkey());
    let tx = bet_ok(&mut env, &wb.x, &b, YES, X_STAKE);
    assert_eq!(xb - balance(&env, &wb.x.pubkey()), X_STAKE + (pos_rent - small) + tx.fee, "B: X pays only what is missing");
    assert_eq!(balance(&env, &market_address(&b)), 2 * SOL + X_STAKE);
    assert_eq!(balance(&env, &position_of(&b, &wb.x.pubkey())), pos_rent);
    bet_ok(&mut env, &wr.x, &r, YES, X_STAKE);

    for (mint, w) in [(a, &wa), (b, &wb), (r, &wr)] {
        bet_ok(&mut env, &w.y, &mint, YES, Y_STAKE);
        bet_ok(&mut env, &w.z, &mint, NO, Z_STAKE);
    }
    // The three markets hold the same record.
    let ma = market(&env, &a);
    let mb = market(&env, &b);
    let mr = market(&env, &r);
    for m in [&ma, &mb] {
        assert_eq!(
            (m.created_at, m.yes_pool, m.no_pool, m.paid_out, m.settled_at, m.state, m.half_sold_seen, m.halt_seen, m.reserved),
            (mr.created_at, mr.yes_pool, mr.no_pool, mr.paid_out, mr.settled_at, mr.state, mr.half_sold_seen, mr.halt_seen, mr.reserved)
        );
    }

    for mint in [a, b, r] {
        sell_the_curve_out(&mut env, &mint);
        assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
    }
    let x_before = balance(&env, &wa.x.pubkey());
    let paid_a = claim_xyz(&mut env, &a, &wa);
    let paid_b = claim_xyz(&mut env, &b, &wb);
    let paid_r = claim_xyz(&mut env, &r, &wr);
    assert_eq!(paid_r, [X_PAID, Y_PAID, 0], "the hand-computed payouts");
    assert_eq!(paid_a, paid_r, "A pays what R pays");
    assert_eq!(paid_b, paid_r, "B pays what R pays");
    // X in A received his payout and the 2 SOL held by his position (claim_ok checked the
    // lamports exactly; this repeats it in plain numbers, network fee aside).
    assert!(balance(&env, &wa.x.pubkey()) > x_before + X_PAID + 2 * SOL - SOL / 100);

    // The markets keep their reserve; B also keeps the 2 SOL a stranger sent.
    assert_eq!(balance(&env, &market_address(&a)), market_cost);
    assert_eq!(balance(&env, &market_address(&b)), 2 * SOL);
    assert_eq!(balance(&env, &market_address(&r)), market_cost);
    for mint in [a, b, r] {
        let m = market(&env, &mint);
        assert_eq!(m.paid_out, X_PAID + Y_PAID);
        assert_eq!(m.paid_out, m.yes_pool + m.no_pool, "no dust in this example");
    }
}

/// After the accounts exist. While the market is open a stranger sends 1 SOL to market A
/// and 0.5 SOL to X's position; X then bets again; after settlement another 0.3 SOL goes to
/// the market. Every payout equals the reference market R's and the table's; the market
/// keeps everything a stranger sent; X gets his position's extra 0.5 SOL when he closes it.
#[test]
fn sol_sent_to_market_and_position_after_they_exist_changes_nothing() {
    let mut env = setup();
    let (a, _) = launch(&mut env);
    let (r, _) = launch(&mut env);
    let (wa, wr) = (xyz(&mut env), xyz(&mut env));
    warp_by(&mut env, 30);
    let market_cost = market_creation_cost(&env);
    let pos_rent = position_rent(&env);

    // X's first bet is 0.1 SOL; the stranger's SOL arrives; X adds 0.05 SOL (0.15 in all).
    for (mint, w) in [(a, &wa), (r, &wr)] {
        bet_ok(&mut env, &w.x, &mint, YES, X_STAKE - 50_000_000);
    }
    gift(&mut env, &market_address(&a), SOL);
    gift(&mut env, &position_of(&a, &wa.x.pubkey()), SOL / 2);
    let before = market(&env, &a);
    assert_eq!(balance(&env, &market_address(&a)), market_cost + 100_000_000 + SOL);
    assert_eq!(balance(&env, &position_of(&a, &wa.x.pubkey())), pos_rent + SOL / 2);
    assert_eq!(before.yes_pool, 100_000_000, "the stranger's SOL is not a stake");
    for (mint, w) in [(a, &wa), (r, &wr)] {
        bet_ok(&mut env, &w.x, &mint, YES, 50_000_000);
        bet_ok(&mut env, &w.y, &mint, YES, Y_STAKE);
        bet_ok(&mut env, &w.z, &mint, NO, Z_STAKE);
    }
    let ma = market(&env, &a);
    let mr = market(&env, &r);
    assert_eq!((ma.yes_pool, ma.no_pool), (mr.yes_pool, mr.no_pool));
    assert_eq!((ma.yes_pool, ma.no_pool), (X_STAKE + Y_STAKE, Z_STAKE));

    for mint in [a, r] {
        sell_the_curve_out(&mut env, &mint);
        assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
    }
    gift(&mut env, &market_address(&a), 300_000_000);
    assert_eq!(market(&env, &a).paid_out, 0);

    let x_before = balance(&env, &wa.x.pubkey());
    let paid_a = claim_xyz(&mut env, &a, &wa);
    let paid_r = claim_xyz(&mut env, &r, &wr);
    assert_eq!(paid_r, [X_PAID, Y_PAID, 0], "the hand-computed payouts");
    assert_eq!(paid_a, paid_r, "A pays what R pays");
    assert!(balance(&env, &wa.x.pubkey()) > x_before + X_PAID + pos_rent + SOL / 2 - SOL / 100);
    assert_eq!(balance(&env, &market_address(&a)), market_cost + SOL + 300_000_000, "the market keeps the strangers' SOL");
    assert_eq!(balance(&env, &market_address(&r)), market_cost);
    assert_eq!(market(&env, &a).paid_out, X_PAID + Y_PAID);
}

// ---------------------------------------------------------------------------------------
// The rent price raised after the bets
// ---------------------------------------------------------------------------------------

/// Bets at 5,080 lamports per byte; then the price rises to 6,960 (the highest DESIGN
/// counts with). Three markets: A ends YES (sell-out), B ends NO (its 7 days pass), C is
/// cancelled (YES bets only). Every claim, winner and loser, still works and pays to the
/// lamport; every market ends with exactly its reserve plus its dust, which is still the
/// rent-exempt minimum of 112 bytes at the new price.
#[test]
fn rent_raised_from_5080_to_6960_after_the_bets_every_claim_still_works() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let (a, t0) = launch(&mut env);
    let (b, _) = launch(&mut env);
    let (c, _) = launch(&mut env);
    let (wa, wb, wc) = (xyz(&mut env), xyz(&mut env), xyz(&mut env));
    warp_by(&mut env, 30);
    let market_cost = market_creation_cost(&env);
    assert_eq!(market_cost, MARKET_RESERVE, "at 5,080 per byte the reserve is the larger");
    bet_xyz(&mut env, &a, &wa);
    bet_xyz(&mut env, &b, &wb);
    bet_ok(&mut env, &wc.x, &c, YES, X_STAKE);
    bet_ok(&mut env, &wc.y, &c, YES, Y_STAKE);
    let old_position_rent = position_rent(&env);

    set_rent_lamports_per_byte(&mut env.svm, 6_960);
    assert!(position_rent(&env) > old_position_rent, "positions are now below the rent-exempt minimum");
    assert_eq!(rent_for(&env, MARKET_SIZE), MARKET_RESERVE, "MARKET_RESERVE is the rent of 112 bytes at 6,960");

    sell_the_curve_out(&mut env, &a);
    assert_eq!(settle_now(&mut env, &a), STATE_YES_WON);
    warp_to(&mut env, t0 + BETTING_SECONDS);
    assert_eq!(settle_now(&mut env, &c), STATE_CANCELLED_ONE_SIDED);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &b), STATE_NO_WON);

    assert_eq!(claim_xyz(&mut env, &a, &wa), [X_PAID, Y_PAID, 0]);
    // NO won in B: Z gets 110,000,000 + 400,000,000.
    assert_eq!(claim_xyz(&mut env, &b, &wb), [0, 0, Z_STAKE + X_STAKE + Y_STAKE]);
    assert_eq!(claim_ok(&mut env, &wc.x, &c).0, X_STAKE);
    assert_eq!(claim_ok(&mut env, &wc.y, &c).0, Y_STAKE);

    for (mint, owners) in [(a, &wa), (b, &wb), (c, &wc)] {
        let m = market(&env, &mint);
        let dust = m.yes_pool + m.no_pool - m.paid_out;
        assert_eq!(dust, 0);
        assert_eq!(balance(&env, &market_address(&mint)), market_cost + dust);
        assert!(balance(&env, &market_address(&mint)) >= rent_for(&env, MARKET_SIZE), "still rent-exempt");
        for owner in [&owners.x, &owners.y, &owners.z] {
            assert!(try_position(&env, &mint, &owner.pubkey()).is_none());
        }
    }
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// Extra: hand-made curves at the curve address of a mint the launchpad never launched,
/// each differing from a genuine curve in exactly one of the five checks of DESIGN 2.5
/// (owner, size 221 and 219, discriminator, mint at 8, bump at 146). Each is refused with
/// InvalidCurve. The same bytes with nothing changed are accepted: so each refusal comes
/// from its one difference.
#[test]
fn extra_bet_refuses_a_curve_that_differs_from_a_genuine_one_in_one_check() {
    let mut env = setup();
    let (mint, created_at) = launch(&mut env);
    let (other, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let fake_mint = nowhere();
    let address = curve_address(&fake_mint);
    let right = curve_bytes_for(&env, &mint, &fake_mint);
    let canonical = right[CURVE_BUMP_AT];

    let mut longer = right.clone();
    longer.push(0);
    let shorter = right[..CURVE_SIZE - 1].to_vec();
    let mut wrong_disc = right.clone();
    wrong_disc[..8].copy_from_slice(&CONFIG_DISCRIMINATOR);
    let mut wrong_mint = right.clone();
    wrong_mint[CURVE_MINT_AT..CURVE_MINT_AT + 32].copy_from_slice(other.as_ref());
    let mut wrong_bump = right.clone();
    wrong_bump[CURVE_BUMP_AT] = canonical.wrapping_sub(1);

    let cases: Vec<(&str, Address, Vec<u8>)> = vec![
        ("owned by another program", another_program(), right.clone()),
        ("221 bytes", LAUNCHPAD_ID, longer),
        ("219 bytes", LAUNCHPAD_ID, shorter),
        ("another discriminator", LAUNCHPAD_ID, wrong_disc),
        ("another mint at 8", LAUNCHPAD_ID, wrong_mint),
        ("another bump at 146", LAUNCHPAD_ID, wrong_bump),
    ];
    let a = BetAccounts::standard(&bettor.pubkey(), &fake_mint);
    for (what, owner, bytes) in cases {
        plant(&mut env, address, owner, bytes);
        println!("hand-made curve, {what}: refused");
        refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CURVE, &bet_watch(&a));
    }

    // Nothing wrong: the program cannot tell it from a genuine curve, and takes the bet.
    plant(&mut env, address, LAUNCHPAD_ID, right);
    bet_ok(&mut env, &bettor, &fake_mint, YES, STAKE);
    assert_eq!(market(&env, &fake_mint).created_at, created_at);
}

/// Extra: a copy of the market's curve owned by the launchpad but at another address
/// (only the address check differs) is refused by observe and by settle; so is a copy of
/// the launchpad's `Config` owned by the launchpad at another address, by bet, observe and
/// settle.
#[test]
fn extra_launchpad_owned_copies_at_another_address_are_refused() {
    let mut env = setup();
    let mint = market_past_half(&mut env);
    let curve_copy = nowhere();
    let bytes = data_of(&env, &curve_address(&mint));
    plant(&mut env, curve_copy, LAUNCHPAD_ID, bytes);
    let config_copy = nowhere();
    let bytes = data_of(&env, &LAUNCHPAD_CONFIG);
    plant(&mut env, config_copy, LAUNCHPAD_ID, bytes);

    observe_with(&mut env, &MarketAccounts { bonding_curve: curve_copy, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CURVE);
    observe_with(&mut env, &MarketAccounts { launchpad_config: config_copy, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CONFIG);
    observe_genuine_marks_half(&mut env, &mint);

    let (fresh, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    let a = BetAccounts { launchpad_config: config_copy, ..BetAccounts::standard(&bettor.pubkey(), &fresh) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CONFIG, &bet_watch(&a));
    bet_ok(&mut env, &bettor, &fresh, YES, STAKE);

    sell_the_curve_out(&mut env, &mint);
    let bytes = data_of(&env, &curve_address(&mint));
    plant(&mut env, curve_copy, LAUNCHPAD_ID, bytes);
    settle_with(&mut env, &MarketAccounts { bonding_curve: curve_copy, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CURVE);
    settle_with(&mut env, &MarketAccounts { launchpad_config: config_copy, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CONFIG);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
}

/// Extra: fakes with better numbers than the genuine accounts, as an attacker would make
/// them. A curve copy that shows a sell-out cannot settle a market YES; a curve copy that
/// shows a fresh curve cannot take a bet after the real curve sold out; a config copy that
/// hides a pause can neither take a bet during the pause nor settle a halted market NO.
#[test]
fn extra_fakes_with_better_numbers_are_refused() {
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    two_sided(&mut env, &mint);

    // A sell-out that never happened.
    let mut d = data_of(&env, &curve_address(&mint));
    d[CURVE_RESERVES_AT..CURVE_RESERVES_AT + 8].copy_from_slice(&0u64.to_le_bytes());
    d[88] = 1; // complete
    d[CURVE_COMPLETED_AT_AT..CURVE_COMPLETED_AT_AT + 8].copy_from_slice(&(t0 + 60).to_le_bytes());
    let fake = nowhere();
    plant(&mut env, fake, another_program(), d);
    settle_with(&mut env, &MarketAccounts { bonding_curve: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CURVE);
    let crank = wallet(&mut env, SOL);
    gm_fails_with(settle(&mut env, &crank, &mint), gm_err::TOO_EARLY);

    // A fresh curve after the real one sold out.
    let fresh_copy = data_of(&env, &curve_address(&mint));
    sell_the_curve_out(&mut env, &mint);
    let late = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &late, &mint, NO, STAKE), gm_err::BETTING_CLOSED_SOLD_OUT);
    let fake = nowhere();
    plant(&mut env, fake, another_program(), fresh_copy);
    let a = BetAccounts { bonding_curve: fake, ..BetAccounts::standard(&late.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, NO, STAKE)], &late, gm_err::INVALID_CURVE, &bet_watch(&a));

    // A config that hides a pause.
    let mut env = setup();
    let (mint, t0) = launch(&mut env);
    two_sided(&mut env, &mint);
    let (other, _) = launch(&mut env);
    warp_by(&mut env, 60);
    pause(&mut env);
    let mut d = data_of(&env, &LAUNCHPAD_CONFIG);
    d[CONFIG_PAUSED_FLAG_AT] = 0;
    d[CONFIG_PAUSED_AT_AT..CONFIG_PAUSED_AT_AT + 8].copy_from_slice(&0i64.to_le_bytes());
    d[CONFIG_RESUME_AT_AT..CONFIG_RESUME_AT_AT + 8].copy_from_slice(&0i64.to_le_bytes());
    let fake = nowhere();
    plant(&mut env, fake, another_program(), d);
    let bettor = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &bettor, &other, YES, STAKE), gm_err::BETTING_CLOSED_HALTED);
    let a = BetAccounts { launchpad_config: fake, ..BetAccounts::standard(&bettor.pubkey(), &other) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CONFIG, &bet_watch(&a));
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    settle_with(&mut env, &MarketAccounts { launchpad_config: fake, ..MarketAccounts::standard(&mint) }, gm_err::INVALID_CONFIG);
    assert_eq!(settle_now(&mut env, &mint), STATE_CANCELLED_HALTED, "the genuine config shows the pause");
}

/// Extra: fake and wrong-kind accounts in this program's own places. A market-shaped
/// account of another program, and a position passed as the market, to observe and settle;
/// a position-shaped account of another program, and the market passed as the position,
/// to claim. Anchor refuses them (3007 wrong owner, 3002 wrong discriminator).
#[test]
fn extra_fake_markets_and_positions_are_refused() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (x, _z) = two_sided(&mut env, &mint);
    buy_past_half(&mut env, &mint);
    let fake_market = nowhere();
    let bytes = data_of(&env, &market_address(&mint));
    plant(&mut env, fake_market, another_program(), bytes);
    let x_position = position_of(&mint, &x.pubkey());
    let std = MarketAccounts::standard(&mint);

    observe_with(&mut env, &MarketAccounts { market: fake_market, ..std }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
    observe_with(&mut env, &MarketAccounts { market: x_position, ..std }, gm_err::ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH);
    observe_genuine_marks_half(&mut env, &mint);

    sell_the_curve_out(&mut env, &mint);
    let bytes = data_of(&env, &market_address(&mint));
    plant(&mut env, fake_market, another_program(), bytes);
    settle_with(&mut env, &MarketAccounts { market: fake_market, ..std }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
    settle_with(&mut env, &MarketAccounts { market: x_position, ..std }, gm_err::ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);

    let fake_position = nowhere();
    let bytes = data_of(&env, &x_position);
    plant(&mut env, fake_position, another_program(), bytes);
    let watch = vec![market_address(&mint), x_position, fake_position];
    let c = ClaimAccounts { position: fake_position, ..ClaimAccounts::standard(&mint, &x.pubkey()) };
    refused_and_unchanged(&mut env, &[ix_claim_with(&c)], &x, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM, &watch);
    let c = ClaimAccounts { position: market_address(&mint), ..ClaimAccounts::standard(&mint, &x.pubkey()) };
    refused_and_unchanged(&mut env, &[ix_claim_with(&c)], &x, gm_err::ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH, &watch);
    assert_eq!(claim_ok(&mut env, &x, &mint).0, 2 * STAKE, "YES won: 0.1 + 0.1");
}

/// Extra: `bet` with the market of another mint, or with another bettor's position, is
/// refused by Anchor's seed check (2006) and creates nothing.
#[test]
fn extra_bet_refuses_a_market_of_another_mint_or_a_position_of_another_bettor() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (other, _) = launch(&mut env);
    let (someone, _) = two_sided(&mut env, &other);
    bet_ok(&mut env, &someone, &mint, YES, STAKE);
    let bettor = wallet(&mut env, SOL);

    let a = BetAccounts { market: market_address(&other), ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::ANCHOR_CONSTRAINT_SEEDS, &bet_watch(&a));
    let a = BetAccounts { position: position_of(&mint, &someone.pubkey()), ..BetAccounts::standard(&bettor.pubkey(), &mint) };
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::ANCHOR_CONSTRAINT_SEEDS, &bet_watch(&a));
    assert!(try_position(&env, &mint, &bettor.pubkey()).is_none());
    bet_ok(&mut env, &bettor, &mint, YES, STAKE);
}

/// Extra: SOL sent to a position's address after `claim` closed it. A second claim is
/// still refused and pays nothing; the SOL stays at the address. DESIGN 2.6 names 3012 for
/// a second claim; with lamports at the closed address Anchor reports 3007 (the address is
/// now a System account), as the program writer noted.
#[test]
fn extra_sol_sent_to_a_closed_position_does_not_reopen_it() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let (x, _z) = two_sided(&mut env, &mint);
    sell_the_curve_out(&mut env, &mint);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);
    assert_eq!(claim_ok(&mut env, &x, &mint).0, 2 * STAKE);
    let x_position = position_of(&mint, &x.pubkey());
    gift(&mut env, &x_position, SOL);
    let watch = vec![market_address(&mint), x_position];
    refused_and_unchanged(&mut env, &[ix_claim(&mint, &x.pubkey())], &x, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM, &watch);
    assert_eq!(market(&env, &mint).paid_out, 2 * STAKE);
    assert_eq!(balance(&env, &x_position), SOL);
}

/// Extra: SOL sent to the market address of a token nobody has bet on. `observe` and
/// `settle` are refused (3007: a System account, not a market; with nothing at the address
/// it would be 3012), and the first bet still creates the market, the bettor paying nothing
/// for it because the address already holds more than the reserve.
#[test]
fn extra_sol_at_a_market_address_without_a_market() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    warp_by(&mut env, 30);
    gift(&mut env, &market_address(&mint), SOL);
    observe_with(&mut env, &MarketAccounts::standard(&mint), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
    settle_with(&mut env, &MarketAccounts::standard(&mint), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
    let bettor = wallet(&mut env, SOL);
    let held = balance(&env, &bettor.pubkey());
    let tx = bet_ok(&mut env, &bettor, &mint, NO, STAKE);
    assert_eq!(held - balance(&env, &bettor.pubkey()), STAKE + position_rent(&env) + tx.fee);
    assert_eq!(balance(&env, &market_address(&mint)), SOL + STAKE);
}

/// Extra: the rent price at the first bet decides what creation costs: at 2,575 and 6,960
/// per byte the market costs MARKET_RESERVE (at 6,960 that is exactly the rent of 112
/// bytes); at 10,000 per byte, above the price DESIGN counts with, it costs the rent of 112
/// bytes. A position always costs its rent. Bets, settle (NO) and claims work at each
/// price, and the market ends with exactly what its creation cost.
#[test]
fn extra_creation_cost_follows_the_rent_price_at_the_first_bet() {
    for price in [2_575u64, 6_960, 10_000] {
        let mut env = setup();
        let (mint, t0) = launch(&mut env);
        set_rent_lamports_per_byte(&mut env.svm, price);
        let x = wallet(&mut env, SOL);
        let z = wallet(&mut env, SOL);
        warp_by(&mut env, 30);
        let expected_cost = rent_for(&env, MARKET_SIZE).max(MARKET_RESERVE);
        if price <= 6_960 {
            assert_eq!(expected_cost, MARKET_RESERVE);
        } else {
            assert!(expected_cost > MARKET_RESERVE);
        }
        let held = balance(&env, &x.pubkey());
        let tx = bet_ok(&mut env, &x, &mint, YES, STAKE);
        assert_eq!(held - balance(&env, &x.pubkey()), STAKE + expected_cost + position_rent(&env) + tx.fee);
        bet_ok(&mut env, &z, &mint, NO, 2 * STAKE);
        warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
        assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
        assert_eq!(claim_ok(&mut env, &x, &mint).0, 0);
        assert_eq!(claim_ok(&mut env, &z, &mint).0, 3 * STAKE);
        assert_eq!(balance(&env, &market_address(&mint)), expected_cost);
        println!("rent {price} per byte: market cost {expected_cost}, position rent {}", position_rent(&env));
    }
}

/// Extra: the rent price rises after a bettor's first bet. DESIGN 2.6 creates accounts with
/// Anchor's `init_if_needed`, which also checks that an account that already exists is
/// rent-exempt at today's price. A position created at 5,080 lamports per byte is not, at
/// 6,960: a further bet from that wallet on that market is refused with Anchor's 2005 and
/// changes nothing. No money is at risk: a new bettor still bets, anybody can send the
/// missing lamports to the position's address (one lamport less is not enough), after
/// which the wallet bets again, and the lamports come back to the owner when his claim
/// closes the position.
#[test]
fn extra_after_a_rent_rise_a_further_bet_from_an_existing_position_needs_a_top_up() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let (mint, t0) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &x, &mint, YES, STAKE);
    let old_rent = position_rent(&env);
    set_rent_lamports_per_byte(&mut env.svm, 6_960);
    let missing = position_rent(&env) - old_rent;
    assert!(missing > 1);

    // A new bettor on the same market is not affected: the market holds its reserve and
    // the stakes, and his position is created at today's price.
    let y = wallet(&mut env, SOL);
    bet_ok(&mut env, &y, &mint, NO, STAKE);

    // X's further bet is refused, and nothing changes.
    let a = BetAccounts::standard(&x.pubkey(), &mint);
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &x, gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT, &bet_watch(&a));
    assert_eq!(position(&env, &mint, &x.pubkey()).yes_amount, STAKE);

    // One lamport short of the new minimum: still refused. With the last lamport: accepted.
    gift(&mut env, &a.position, missing - 1);
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &x, gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT, &bet_watch(&a));
    gift(&mut env, &a.position, 1);
    bet_ok(&mut env, &x, &mint, YES, STAKE);
    assert_eq!(position(&env, &mint, &x.pubkey()).yes_amount, 2 * STAKE);
    assert_eq!(balance(&env, &a.position), position_rent(&env));

    // NO wins. X is paid 0 and gets every lamport of his position back, the top-up
    // included (`claim_ok` checks it); Y gets both pools.
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
    assert_eq!(claim_ok(&mut env, &x, &mint).0, 0);
    assert_eq!(claim_ok(&mut env, &y, &mint).0, 3 * STAKE);
    assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE);
}

/// Known limit (DESIGN 2.3 and 2.4): MARKET_RESERVE is the rent of 112 bytes at 6,960
/// lamports per byte. If the rent price rises ABOVE that after a market was created, the
/// claim that would leave the market account with less than the new rent-exempt minimum
/// is refused by the network (InsufficientFundsForRent), not by the program. Losers'
/// claims (0 lamports) and earlier claims still work. No money is lost: anybody can send
/// the missing lamports to the market's address (one lamport less is not enough), and
/// then the claim pays in full.
#[test]
fn known_limit_rent_above_6960_after_the_bets_the_last_claim_needs_a_top_up_of_the_market() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let (mint, t0) = launch(&mut env);
    let w = xyz(&mut env);
    warp_by(&mut env, 30);
    bet_xyz(&mut env, &mint, &w);

    set_rent_lamports_per_byte(&mut env.svm, 7_500);
    let missing = rent_for(&env, MARKET_SIZE) - MARKET_RESERVE;
    assert!(missing > 1, "at 7,500 per byte the reserve is below the rent of 112 bytes");

    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
    // The losers' claims move nothing out of the market: they work.
    assert_eq!(claim_xyz_losers(&mut env, &mint, &w), [0, 0]);

    // Z, the only winner, would take everything staked and leave the bare reserve.
    let market_addr = market_address(&mint);
    let watch = [market_addr, position_of(&mint, &w.z.pubkey())];
    for top_up in [0, missing - 1] {
        if top_up > 0 {
            gift(&mut env, &market_addr, top_up);
        }
        let before = snapshot(&env, &watch);
        let z_before = balance(&env, &w.z.pubkey());
        let e = match claim(&mut env, &w.z, &mint) {
            Ok(ok) => panic!("the claim must be refused by the rent rule, but it succeeded:\n{ok:?}"),
            Err(e) => e,
        };
        assert!(
            format!("{:?}", e.error).contains("InsufficientFundsForRent"),
            "expected InsufficientFundsForRent, got {:?}\n{e:?}",
            e.error
        );
        assert_eq!(snapshot(&env, &watch), before, "the refused claim changes nothing");
        let lost = z_before - balance(&env, &w.z.pubkey());
        assert!(lost <= e.fee, "the refused claim costs at most the network fee (lost {lost})");
        println!("claim refused with {} lamports sent to the market first: {:?}", top_up, e.error);
    }
    gift(&mut env, &market_addr, 1);
    assert_eq!(claim_ok(&mut env, &w.z, &mint).0, X_STAKE + Y_STAKE + Z_STAKE);
    assert_eq!(balance(&env, &market_addr), rent_for(&env, MARKET_SIZE), "the market keeps the new rent-exempt minimum");
    assert_eq!(market(&env, &mint).paid_out, X_STAKE + Y_STAKE + Z_STAKE);
}

/// Claims of X and Y (each checked by `claim_ok`); returns the two amounts.
fn claim_xyz_losers(env: &mut Env, mint: &Address, w: &Xyz) -> [u64; 2] {
    let x = claim_ok(env, &w.x, mint).0;
    let y = claim_ok(env, &w.y, mint).0;
    [x, y]
}

const CURVE_COMPLETE_FLAG_AT: usize = 88;
const CURVE_CREATED_AT_AT: usize = 122;

/// A copy of hand-made curve bytes with `created_at`, `real_token_reserves` and
/// `completed_at` (and the `complete` flag to match) set as given.
fn curve_showing(base: &[u8], created_at: i64, reserves: u64, completed_at: i64) -> Vec<u8> {
    let mut d = base.to_vec();
    d[CURVE_CREATED_AT_AT..CURVE_CREATED_AT_AT + 8].copy_from_slice(&created_at.to_le_bytes());
    d[CURVE_RESERVES_AT..CURVE_RESERVES_AT + 8].copy_from_slice(&reserves.to_le_bytes());
    d[CURVE_COMPLETED_AT_AT..CURVE_COMPLETED_AT_AT + 8].copy_from_slice(&completed_at.to_le_bytes());
    d[CURVE_COMPLETE_FLAG_AT] = (completed_at != 0) as u8;
    d
}

/// Extra: DESIGN 2.6 - for a market that exists, the curve's `created_at` must equal the
/// one the market copied, else InvariantViolated (6015), in `bet`, `observe` and `settle`.
/// The launchpad never changes a curve's `created_at`, so no genuine curve can show this.
/// The curve here is hand-made, owned by the launchpad, at the curve address of a mint the
/// launchpad never launched: the program cannot tell it from a genuine one. Each refused
/// call has only the creation time wrong (one second earlier or later): the same curve
/// with the right time is accepted right after, by bet, observe (marks half) and settle
/// (YES).
#[test]
fn extra_curve_whose_created_at_differs_from_the_markets_is_refused() {
    let mut env = setup();
    let (mint, created_at) = launch(&mut env);
    warp_by(&mut env, 30);
    let fake_mint = nowhere();
    let address = curve_address(&fake_mint);
    let right = curve_bytes_for(&env, &mint, &fake_mint);
    let unsold = read_u64(&right, CURVE_RESERVES_AT);
    plant(&mut env, address, LAUNCHPAD_ID, right.clone());

    let x = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    let late = wallet(&mut env, SOL);
    bet_ok(&mut env, &x, &fake_mint, YES, STAKE);
    bet_ok(&mut env, &z, &fake_mint, NO, STAKE);
    assert_eq!(market(&env, &fake_mint).created_at, created_at);
    let std = MarketAccounts::standard(&fake_mint);
    assert_eq!(std.bonding_curve, address);

    for wrong in [created_at - 1, created_at + 1] {
        // bet: by a wallet without a position, and by one that has one.
        plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, unsold, 0));
        for bettor in [&late, &x] {
            let a = BetAccounts::standard(&bettor.pubkey(), &fake_mint);
            refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], bettor, gm_err::INVARIANT_VIOLATED, &bet_watch(&a));
        }
        // observe: the curve shows less than half unsold.
        plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, MIN_TOKENS_LEFT - 1, 0));
        observe_with(&mut env, &std, gm_err::INVARIANT_VIOLATED);
        // settle: the curve shows a sell-out in time.
        plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, 0, created_at + 10));
        settle_with(&mut env, &std, gm_err::INVARIANT_VIOLATED);
    }

    // The same three curves with the right creation time.
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, unsold, 0));
    bet_ok(&mut env, &late, &fake_mint, YES, STAKE);
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, MIN_TOKENS_LEFT - 1, 0));
    observe_genuine_marks_half(&mut env, &fake_mint);
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, 0, created_at + 10));
    assert_eq!(settle_now(&mut env, &fake_mint), STATE_YES_WON);
}

/// Extra: the launchpad's `Config` is accepted only with all four properties of DESIGN
/// 2.5. The address is covered by the fake-config tests above. Here the account AT the
/// genuine address is replaced - in the sandbox only; on a chain nobody but the launchpad
/// can put anything there - by one that differs from the genuine one in exactly one of
/// the other three: the owner, the size (276 and 278 bytes), the discriminator. `bet`,
/// `observe` and `settle` refuse each with InvalidConfig and change nothing. With the
/// genuine account put back, each of the three succeeds.
#[test]
fn extra_config_at_the_genuine_address_that_differs_in_one_check_is_refused() {
    let mut env = setup();
    let half = market_past_half(&mut env);
    let sold = market_sold_out(&mut env);
    let (fresh, _) = launch(&mut env);
    let bettor = wallet(&mut env, SOL);
    warp_by(&mut env, 30);

    let genuine = env.svm.get_account(&LAUNCHPAD_CONFIG).expect("the launchpad's Config exists");
    assert_eq!((genuine.owner, genuine.data.len()), (LAUNCHPAD_ID, CONFIG_SIZE));
    let mut longer = genuine.data.clone();
    longer.push(0);
    let shorter = genuine.data[..CONFIG_SIZE - 1].to_vec();
    let mut wrong_disc = genuine.data.clone();
    wrong_disc[..8].copy_from_slice(&CURVE_DISCRIMINATOR);
    let cases: Vec<(&str, Address, Vec<u8>)> = vec![
        ("owned by another program", another_program(), genuine.data.clone()),
        ("278 bytes", LAUNCHPAD_ID, longer),
        ("276 bytes", LAUNCHPAD_ID, shorter),
        ("another discriminator", LAUNCHPAD_ID, wrong_disc),
    ];
    for (what, owner, data) in cases {
        let lamports = genuine.lamports.max(rent_for(&env, data.len()));
        env.svm
            .set_account(LAUNCHPAD_CONFIG, Account { lamports, data, owner, executable: false, rent_epoch: genuine.rent_epoch })
            .unwrap_or_else(|e| panic!("cannot replace the sandbox's Config: {e}"));
        println!("config at the genuine address, {what}: refused");
        let a = BetAccounts::standard(&bettor.pubkey(), &fresh);
        refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &bettor, gm_err::INVALID_CONFIG, &bet_watch(&a));
        observe_with(&mut env, &MarketAccounts::standard(&half), gm_err::INVALID_CONFIG);
        settle_with(&mut env, &MarketAccounts::standard(&sold), gm_err::INVALID_CONFIG);
    }

    // The genuine account back in its place: everything works.
    env.svm
        .set_account(LAUNCHPAD_CONFIG, genuine)
        .unwrap_or_else(|e| panic!("cannot put the sandbox's Config back: {e}"));
    bet_ok(&mut env, &bettor, &fresh, YES, STAKE);
    observe_genuine_marks_half(&mut env, &half);
    assert_eq!(settle_now(&mut env, &sold), STATE_YES_WON);
}

// ---------------------------------------------------------------------------------------
// Extra: the rent price FALLING after the accounts exist
// ---------------------------------------------------------------------------------------

/// A wallet whose balance is followed to the lamport through its bets and claims.
struct Followed {
    kp: Keypair,
    start: u64,
    staked: u64,
    fees: u64,
    market_costs: u64,
    paid: u64,
}

fn followed(env: &mut Env) -> Followed {
    let kp = wallet(env, 2 * SOL);
    let start = balance(env, &kp.pubkey());
    Followed { kp, start, staked: 0, fees: 0, market_costs: 0, paid: 0 }
}

/// A bet that must succeed (`bet_ok` checks every lamport it moves), written into the
/// wallet's ledger. Returns the lamports the wallet's position holds afterwards.
fn follow_bet(env: &mut Env, w: &mut Followed, mint: &Address, side: u8, amount: u64) -> u64 {
    let market_cost = if try_market(env, mint).is_none() { market_creation_cost(env) } else { 0 };
    let tx = bet_ok(env, &w.kp, mint, side, amount);
    w.staked += amount;
    w.fees += tx.fee;
    w.market_costs += market_cost;
    balance(env, &position_of(mint, &w.kp.pubkey()))
}

/// A claim that must succeed and pay exactly `expected` (`claim_ok` also checks that the
/// owner receives every lamport his position held), written into the wallet's ledger.
fn follow_claim(env: &mut Env, w: &mut Followed, mint: &Address, expected: u64) {
    let (amount, tx) = claim_ok(env, &w.kp, mint);
    assert_eq!(amount, expected);
    w.paid += amount;
    w.fees += tx.fee;
}

/// Extra: the rent price FALLS after the accounts exist. Every other rent test raises it.
/// Bets at 5,080 lamports per byte; the price falls to 2,575 (what devnet charged on
/// 1 December 2026) and later to 1,000. Four markets: N ends NO, Y ends YES, C is
/// cancelled (bets on one side only), L is created after the fall.
/// - A further bet from a position made at the old price is accepted (no 2005) and pays
///   no rent again; the position keeps the lamports of the day it was made.
/// - A position made after the fall costs the lower rent; a market made after the fall
///   still costs MARKET_RESERVE.
/// - Every claim pays the amount of DESIGN 2.6 to the lamport, and every closed position
///   returns every lamport it held, whichever price it was made at.
/// - Nothing is stranded: at the end no position account is left, no lamport sits at a
///   position's address, each market holds exactly MARKET_RESERVE (there is no rounding
///   dust in these numbers), and each wallet holds its start minus stakes, network fees
///   and market costs, plus its payouts. All payouts together equal all stakes.
#[test]
fn extra_rent_price_falls_after_the_accounts_exist_and_nothing_is_stranded() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let (n, tn) = launch(&mut env);
    let (y, ty) = launch(&mut env);
    let (c, tc) = launch(&mut env);
    let (l, tl) = launch(&mut env);
    let t_last = tn.max(ty).max(tc).max(tl);
    let mut p = followed(&mut env);
    let mut q = followed(&mut env);
    let mut r = followed(&mut env);
    warp_by(&mut env, 30);

    // At 5,080 lamports per byte: a position (89 bytes) costs 217 x 5,080.
    let old_rent = position_rent(&env);
    assert_eq!(old_rent, 217 * 5_080);
    assert_eq!(follow_bet(&mut env, &mut p, &n, YES, 200_000_000), old_rent);
    assert_eq!(follow_bet(&mut env, &mut q, &n, NO, 100_000_000), old_rent);
    assert_eq!(follow_bet(&mut env, &mut p, &y, YES, 100_000_000), old_rent);
    assert_eq!(follow_bet(&mut env, &mut q, &y, NO, 200_000_000), old_rent);
    assert_eq!(follow_bet(&mut env, &mut p, &c, YES, 70_000_000), old_rent);

    // The price falls to 2,575.
    set_rent_lamports_per_byte(&mut env.svm, 2_575);
    let new_rent = position_rent(&env);
    assert_eq!(new_rent, 217 * 2_575);
    assert_eq!(rent_for(&env, MARKET_SIZE), 240 * 2_575);
    assert_eq!(market_creation_cost(&env), MARKET_RESERVE, "a market still costs its reserve");
    // A further bet from a position of the old price: accepted, and no rent is paid again.
    assert_eq!(follow_bet(&mut env, &mut p, &n, YES, 50_000_000), old_rent);
    // New positions cost the lower rent.
    assert_eq!(follow_bet(&mut env, &mut r, &n, NO, 150_000_000), new_rent);
    assert_eq!(follow_bet(&mut env, &mut r, &y, YES, 100_000_000), new_rent);
    assert_eq!(follow_bet(&mut env, &mut r, &c, YES, 30_000_000), new_rent);
    // A market created after the fall.
    assert_eq!(follow_bet(&mut env, &mut r, &l, YES, MIN_BET), new_rent);
    assert_eq!(follow_bet(&mut env, &mut q, &l, NO, MIN_BET), new_rent);
    for mint in [n, y, c, l] {
        let m = market(&env, &mint);
        assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE + m.yes_pool + m.no_pool);
    }

    // Y sells out and is settled YES. YES pool 0.2 (P 0.1, R 0.1), NO pool 0.2 (Q):
    // P and R get 0.1 + 0.1 x 0.2 / 0.2 = 0.2 each, Q gets 0.
    sell_the_curve_out(&mut env, &y);
    assert_eq!(settle_now(&mut env, &y), STATE_YES_WON);
    follow_claim(&mut env, &mut p, &y, 200_000_000);
    // The price falls again, to 1,000, before the other claims.
    set_rent_lamports_per_byte(&mut env.svm, 1_000);
    follow_claim(&mut env, &mut r, &y, 200_000_000);
    follow_claim(&mut env, &mut q, &y, 0);

    // C has bets on YES only: cancelled at 6 hours, both stakes return.
    warp_to(&mut env, t_last + BETTING_SECONDS);
    assert_eq!(settle_now(&mut env, &c), STATE_CANCELLED_ONE_SIDED);
    follow_claim(&mut env, &mut p, &c, 70_000_000);
    follow_claim(&mut env, &mut r, &c, 30_000_000);

    // N and L end NO. N: YES pool 0.25 (P), NO pool 0.25 (Q 0.1, R 0.15): Q gets
    // 0.1 + 0.1 x 0.25 / 0.25 = 0.2, R gets 0.15 + 0.15 = 0.3, P gets 0. L: Q gets 0.02.
    warp_to(&mut env, t_last + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &n), STATE_NO_WON);
    assert_eq!(settle_now(&mut env, &l), STATE_NO_WON);
    follow_claim(&mut env, &mut q, &n, 200_000_000);
    follow_claim(&mut env, &mut p, &n, 0);
    follow_claim(&mut env, &mut r, &n, 300_000_000);
    follow_claim(&mut env, &mut r, &l, 0);
    follow_claim(&mut env, &mut q, &l, 2 * MIN_BET);

    // Nothing is stranded.
    for mint in [n, y, c, l] {
        let m = market(&env, &mint);
        assert_eq!(m.paid_out, m.yes_pool + m.no_pool, "every staked lamport was paid out");
        assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE, "the market keeps its reserve and nothing else");
        assert!(MARKET_RESERVE >= rent_for(&env, MARKET_SIZE), "and stays rent-exempt");
        for w in [&p, &q, &r] {
            assert!(try_position(&env, &mint, &w.kp.pubkey()).is_none(), "no position is left");
            assert_eq!(balance(&env, &position_of(&mint, &w.kp.pubkey())), 0, "no lamport is left at a position's address");
        }
    }
    let mut staked = 0;
    let mut paid = 0;
    let mut market_costs = 0;
    for (name, w) in [("P", &p), ("Q", &q), ("R", &r)] {
        assert_eq!(
            balance(&env, &w.kp.pubkey()),
            w.start - w.staked - w.fees - w.market_costs + w.paid,
            "{name}: start - stakes - network fees - market costs + payouts"
        );
        staked += w.staked;
        paid += w.paid;
        market_costs += w.market_costs;
    }
    assert_eq!(paid, staked, "all payouts together equal all stakes");
    assert_eq!(market_costs, 4 * MARKET_RESERVE, "the four markets cost their first bettors the reserve each");
    println!(
        "position rent: {old_rent} at 5,080 per byte, {new_rent} at 2,575; {staked} lamports staked and paid back; \
         4 markets keep {MARKET_RESERVE} each"
    );
}

// ---------------------------------------------------------------------------------------
// Extra: where the `created_at` check sits in the order of checks
// ---------------------------------------------------------------------------------------

/// Extra: the place of the `created_at` check (`InvariantViolated`, 6015) in the order of
/// DESIGN 2.6. In `observe` and `settle`: market open, curve genuine, `created_at` equal,
/// config genuine. In `bet`: after the config and "the market is open", before "the curve
/// has never sold out". No genuine curve can fail this check, so, as in
/// `extra_curve_whose_created_at_differs_from_the_markets_is_refused`, the curve is
/// hand-made, owned by the launchpad, at the curve address of a mint the launchpad never
/// launched. (The pairs of rows that real states can break are in the file `order`.)
#[test]
fn extra_created_at_check_sits_between_the_checks_around_it() {
    let mut env = setup();
    let (mint, created_at) = launch(&mut env);
    warp_by(&mut env, 30);
    let fake_mint = nowhere();
    let address = curve_address(&fake_mint);
    let right = curve_bytes_for(&env, &mint, &fake_mint);
    plant(&mut env, address, LAUNCHPAD_ID, right.clone());
    let x = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    let late = wallet(&mut env, SOL);
    bet_ok(&mut env, &x, &fake_mint, YES, STAKE);
    bet_ok(&mut env, &z, &fake_mint, NO, STAKE);
    let wrong = created_at + 1;
    let std = MarketAccounts::standard(&fake_mint);
    // A genuine launchpad account of the wrong kind as config: the curve of a real token.
    let wrong_config = MarketAccounts { launchpad_config: curve_address(&mint), ..std };
    let a = BetAccounts::standard(&late.pubkey(), &fake_mint);
    let a_wrong_config = BetAccounts { launchpad_config: curve_address(&mint), ..a };

    // observe: the creation time wrong AND the config wrong: 6015, the earlier check. With
    // the creation time right, the same wrong config is what is refused (6003).
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, MIN_TOKENS_LEFT - 1, 0));
    observe_with(&mut env, &wrong_config, gm_err::INVARIANT_VIOLATED);
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, MIN_TOKENS_LEFT - 1, 0));
    observe_with(&mut env, &wrong_config, gm_err::INVALID_CONFIG);

    // settle: the same, on a curve that shows a sell-out in time.
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, 0, created_at + 10));
    settle_with(&mut env, &wrong_config, gm_err::INVARIANT_VIOLATED);

    // bet, on that same curve (creation time wrong, sold out, nothing unsold): the rows
    // before the `created_at` row win over it, and it wins over the sold-out row.
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, 0, STAKE)], &late, gm_err::INVALID_SIDE, &bet_watch(&a));
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, MIN_BET - 1)], &late, gm_err::BET_TOO_SMALL, &bet_watch(&a));
    refused_and_unchanged(
        &mut env,
        &[ix_bet_with(&a_wrong_config, YES, STAKE)],
        &late,
        gm_err::INVALID_CONFIG,
        &bet_watch(&a_wrong_config),
    );
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &late, gm_err::INVARIANT_VIOLATED, &bet_watch(&a));
    // With the creation time right, the same curve is refused as sold out.
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, 0, created_at + 10));
    settle_with(&mut env, &wrong_config, gm_err::INVALID_CONFIG);
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &late, gm_err::BETTING_CLOSED_SOLD_OUT, &bet_watch(&a));
    // And a curve with the creation time wrong and fewer than half unsold: 6015, not 6006.
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, MIN_TOKENS_LEFT - 1, 0));
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &late, gm_err::INVARIANT_VIOLATED, &bet_watch(&a));
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, MIN_TOKENS_LEFT - 1, 0));
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &late, gm_err::BETTING_CLOSED_PROGRESS, &bet_watch(&a));

    // The market is settled (YES, on the curve with the right creation time). Now "the
    // market is open" comes first in all three instructions, also with the time wrong.
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, created_at, 0, created_at + 10));
    assert_eq!(settle_now(&mut env, &fake_mint), STATE_YES_WON);
    plant(&mut env, address, LAUNCHPAD_ID, curve_showing(&right, wrong, 0, created_at + 10));
    observe_with(&mut env, &std, gm_err::MARKET_NOT_OPEN);
    settle_with(&mut env, &std, gm_err::MARKET_NOT_OPEN);
    refused_and_unchanged(&mut env, &[ix_bet_with(&a, YES, STAKE)], &late, gm_err::MARKET_NOT_OPEN, &bet_watch(&a));
}
