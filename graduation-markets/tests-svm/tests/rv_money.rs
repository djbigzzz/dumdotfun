//! rv_money: the independent review, lens MONEY. Every lamport of `bet`, `claim`,
//! `observe` and `settle`, followed with real transactions against the real launchpad.
//!
//! Tests named `rv_money_finding_*` PASS WHEN THE PROBLEM EXISTS: they assert the
//! behaviour the review reports, and a comment says what the right behaviour would be.
//! Tests named `rv_money_sound_*` are attacks that failed; they pass when the program
//! holds.
//!
//! After the review (1 December 2026): none of the findings is a defect of the program.
//! DESIGN.md now states each of them (2.4, 2.6, 2.12, 4.1, section 6), and the client
//! module caps the network fee of a bet transaction. So the `rv_money_finding_*` tests
//! now pin documented behaviour; their comments say what the document said at the review.
//!
//! Nothing here writes account bytes directly. The rent price is moved with the kit's
//! `set_rent_lamports_per_byte` (a sysvar change, as a cluster's rent change would be);
//! every lamport that moves is moved by a real transaction.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// A fresh token, created by a throwaway wallet; returns (mint, created_at).
fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// A System transfer from `from` to `to`; returns the network fee `from` paid.
fn gift(env: &mut Env, from: &Keypair, to: &Address, lamports: u64) -> u64 {
    send(env, &[ix_transfer_sol(&from.pubkey(), to, lamports)], from, &[])
        .unwrap_or_else(|e| panic!("transfer of {lamports} to {to} failed:\n{e:?}"))
        .fee
}

/// `settle` sent by a fresh crank (not part of any book); returns the new state.
fn settle_now(env: &mut Env, mint: &Address) -> u8 {
    let crank = wallet(env, SOL);
    settle(env, &crank, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    market(env, mint).state
}

/// YES by a real sell-out (a whale outside every book buys the rest of the curve).
fn sell_the_curve_out(env: &mut Env, mint: &Address) {
    let whale = wallet(env, 100 * SOL);
    warp_by(env, 60);
    sell_out(env, &whale, mint);
}

/// The network fee of a transaction with one signature (measured, not assumed).
fn one_signature_fee(env: &mut Env) -> u64 {
    let a = wallet(env, SOL);
    let b = wallet(env, SOL);
    send(env, &[ix_transfer_sol(&a.pubkey(), &b.pubkey(), 1)], &a, &[])
        .expect("a plain transfer")
        .fee
}

/// Leaves exactly `target` lamports in `who`'s wallet (tops it up first if needed).
fn set_balance_exactly(env: &mut Env, who: &Keypair, target: u64) {
    let fee = one_signature_fee(env);
    if balance(env, &who.pubkey()) < target + fee + 1 {
        airdrop(&mut env.svm, &who.pubkey(), target + SOL).expect("top-up");
    }
    let sink = wallet(env, SOL);
    let excess = balance(env, &who.pubkey()) - fee - target;
    let tx = send(env, &[ix_transfer_sol(&who.pubkey(), &sink.pubkey(), excess)], who, &[])
        .expect("moving the excess away");
    assert_eq!(tx.fee, fee);
    assert_eq!(balance(env, &who.pubkey()), target);
}

/// `ComputeBudget::SetComputeUnitPrice` (micro-lamports per compute unit).
fn ix_compute_unit_price(micro_lamports: u64) -> Instruction {
    let mut data = vec![3u8];
    data.extend_from_slice(&micro_lamports.to_le_bytes());
    Instruction { program_id: COMPUTE_BUDGET_PROGRAM_ID, accounts: vec![], data }
}

/// Raw state of some accounts, to show that a refused transaction changed nothing.
fn raw(env: &Env, addresses: &[Address]) -> Vec<Option<(u64, Address, Vec<u8>)>> {
    addresses
        .iter()
        .map(|a| {
            env.svm
                .get_account(a)
                .filter(|x| x.lamports > 0 || !x.data.is_empty())
                .map(|x| (x.lamports, x.owner, x.data))
        })
        .collect()
}

fn is_insufficient_funds_for_rent(e: &TxErr) -> bool {
    format!("{:?}", e.error).contains("InsufficientFundsForRent")
}

// ---------------------------------------------------------------------------------------
// FINDING (low, document error): a bet that leaves the bettor's wallet with 1 lamport to
// just under a wallet's rent-exempt minimum is refused by the network with
// `InsufficientFundsForRent`, a transaction error that DESIGN 2.6 and 2.12 did not name at
// the review and name now. DESIGN named only the System program's error 1 for "cannot
// pay". A page that offers
// "bet everything" (balance - costs - fee) or a "max" button that leaves dust hits this.
// Right behaviour: nothing in the program can change this (it is the runtime's rent rule);
// DESIGN 2.6/2.12 name it, and the page's "max" keeps rent_for(0 bytes) in the wallet
// (650,240 lamports at 5,080 per byte, read from the chain). Leaving exactly 0 works too,
// but the page does not do that: see the losing claim into an empty wallet in
// rv_verify_money.rs.
// ---------------------------------------------------------------------------------------

#[test]
fn rv_money_finding_bet_leaving_wallet_dust_fails_with_insufficient_funds_for_rent_not_error_1() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let first = wallet(&mut env, SOL);
    bet_ok(&mut env, &first, &mint, NO, MIN_BET);
    let x = wallet(&mut env, SOL);
    bet_ok(&mut env, &x, &mint, YES, MIN_BET); // x's position exists: a further bet costs stake + fee only
    let fee = one_signature_fee(&mut env);
    let wallet_min = rent_for(&env, 0);
    let stake = 100_000_000;
    let watch = [market_address(&mint), position_of(&mint, &x.pubkey())];

    for leftover in [1, 5_000, wallet_min - 1] {
        set_balance_exactly(&mut env, &x, stake + fee + leftover);
        let before = raw(&env, &watch);
        let e = match bet(&mut env, &x, &mint, YES, stake) {
            Ok(ok) => panic!("expected a refusal, got {ok:?}"),
            Err(e) => e,
        };
        assert!(is_insufficient_funds_for_rent(&e), "leftover {leftover}: got {:?}", e.error);
        assert_eq!(e.custom_code(), None, "it is not the System program's error 1 that DESIGN 2.6 names");
        assert_eq!(raw(&env, &watch), before, "nothing changed");
        assert_eq!(balance(&env, &x.pubkey()), stake + leftover, "only the fee was charged");
        println!("bet leaving {leftover} lamports in the wallet: {:?}", e.error);
    }
    // Leaving exactly a wallet's minimum works (and so does leaving 0: bet.rs covers it).
    set_balance_exactly(&mut env, &x, stake + fee + wallet_min);
    bet_ok(&mut env, &x, &mint, YES, stake);
    assert_eq!(balance(&env, &x.pubkey()), wallet_min);
}

// ---------------------------------------------------------------------------------------
// FINDING of the review (design flaw in DESIGN 4.1 / 3.3; rated low by the second check),
// fixed since in the document and in the client module. At the review,
// `checkBetTransaction` was specified to accept "Compute Budget instructions plus exactly
// one bet" and its tamper tests (3.3) had no priority fee. A transaction of that shape
// can carry a compute unit price that turns the network fee into any amount the bettor's
// wallet holds. Here: a 0.01 SOL bet that costs the bettor 1.000005 SOL in network fee;
// the program, the market and the position see nothing unusual. No program can prevent
// this: the network fee is charged before any program runs.
// What DESIGN 4.1 says now: checkBetTransaction allows at most one compute-unit limit
// (100,000 to 1,400,000 units) and at most one compute-unit price, and refuses a
// transaction whose network fee could exceed a ceiling (100,000 lamports by default); the
// builder obeys the same ceiling, and 3.3 lists "a fee above the ceiling" among the
// tampered copies. This test stays as the proof of why that ceiling exists.
// ---------------------------------------------------------------------------------------

#[test]
fn rv_money_finding_a_bet_transaction_with_an_unchecked_compute_unit_price_costs_one_sol_in_network_fee() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let first = wallet(&mut env, SOL);
    bet_ok(&mut env, &first, &mint, NO, MIN_BET);

    // A plain bet (the reference) and the same bet behind two Compute Budget instructions.
    let plain = wallet(&mut env, 2 * SOL);
    let plain_tx = bet_ok(&mut env, &plain, &mint, YES, MIN_BET);
    let victim = wallet(&mut env, 2 * SOL);
    let ixs = vec![
        ix_compute_unit_limit(200_000),
        ix_compute_unit_price(5_000_000_000), // 5,000 lamports per compute unit
        ix_bet(&victim.pubkey(), &mint, YES, MIN_BET),
    ];
    let held = balance(&env, &victim.pubkey());
    let market_held = balance(&env, &market_address(&mint));
    let tx = send(&mut env, &ixs, &victim, &[]).expect("the bet goes through");
    let pos_rent = position_rent(&env);

    assert_eq!(tx.fee, plain_tx.fee + SOL, "the network fee is the plain fee plus 1 SOL of priority fee");
    assert_eq!(held - balance(&env, &victim.pubkey()), MIN_BET + pos_rent + plain_tx.fee + SOL);
    assert_eq!(balance(&env, &market_address(&mint)) - market_held, MIN_BET, "the market received only the stake");
    assert_eq!(position(&env, &mint, &victim.pubkey()).yes_amount, MIN_BET);
    println!(
        "a 0.01 SOL bet of the checked shape cost the bettor {} in network fee (plain bet: {})",
        sol(tx.fee),
        sol(plain_tx.fee)
    );
}

// ---------------------------------------------------------------------------------------
// FINDING of the review (low, document error), corrected in DESIGN since. At the review
// 2.4 ("Anybody can send the few thousand missing lamports to the market's address") and
// section 6 ("waits until somebody sends the market a few thousand lamports") understated
// the top-up; both now give the formula. It is 240 lamports for every lamport
// per byte above 6,960: 129,600 at 7,500, 249,600 at 8,000, 729,600 at 10,000. "A few
// thousand" is true only up to about 6,980 per byte. Here, at 7,500: 5,000 lamports and
// then 100,000 lamports sent to the market are not enough; the last claim needs 129,600.
// Right text: "the missing lamports: 240 x (new price - 6,960), for example 0.00013 SOL
// at 7,500 lamports per byte".
// ---------------------------------------------------------------------------------------

#[test]
fn rv_money_finding_market_top_up_after_a_rent_rise_is_not_a_few_thousand_lamports() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let (mint, t0) = launch(&mut env);
    let x = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    let stranger = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &x, &mint, YES, 100_000_000);
    bet_ok(&mut env, &z, &mint, NO, 100_000_000);

    for (price, expected_missing) in [(7_500u64, 129_600u64), (8_000, 249_600), (10_000, 729_600)] {
        set_rent_lamports_per_byte(&mut env.svm, price);
        assert_eq!(rent_for(&env, MARKET_SIZE) - MARKET_RESERVE, expected_missing, "at {price} per byte");
    }
    set_rent_lamports_per_byte(&mut env.svm, 7_500);
    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &mint), STATE_NO_WON);
    assert_eq!(claim_ok(&mut env, &x, &mint).0, 0);

    let market_addr = market_address(&mint);
    let mut sent = 0;
    for top_up in [5_000u64, 95_000] {
        gift(&mut env, &stranger, &market_addr, top_up);
        sent += top_up;
        let e = claim(&mut env, &z, &mint).expect_err("still refused");
        assert!(is_insufficient_funds_for_rent(&e), "got {:?}", e.error);
        println!("{sent} lamports sent to the market: the last claim is still refused");
    }
    gift(&mut env, &stranger, &market_addr, 129_600 - sent);
    assert_eq!(claim_ok(&mut env, &z, &mint).0, 200_000_000);
    assert_eq!(balance(&env, &market_addr), rent_for(&env, MARKET_SIZE));
}

// ---------------------------------------------------------------------------------------
// SOUND: paying a position twice, or reviving it, inside one transaction
// ---------------------------------------------------------------------------------------

/// [claim, claim], [claim, SOL to the closed position, claim] and [claim, bet] in one
/// transaction are refused as a whole and pay nothing; the normal claim then pays once.
/// A winner whose wallet no longer exists claims with somebody else paying the fee and
/// receives payout and rent.
#[test]
fn rv_money_sound_no_double_claim_or_revival_inside_one_transaction() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let x = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    bet_ok(&mut env, &z, &mint, NO, 100_000_000);
    // y bets with exactly what the bet costs: its wallet ends at 0 and disappears.
    let y = wallet(&mut env, SOL);
    let fee = one_signature_fee(&mut env);
    let y_needs = 50_000_000 + position_rent(&env) + fee;
    set_balance_exactly(&mut env, &y, y_needs);
    bet_ok(&mut env, &y, &mint, YES, 50_000_000);
    assert_eq!(balance(&env, &y.pubkey()), 0);
    bet_ok(&mut env, &x, &mint, YES, 100_000_000);
    sell_the_curve_out(&mut env, &mint);
    assert_eq!(settle_now(&mut env, &mint), STATE_YES_WON);

    let me = x.pubkey();
    let pos = position_of(&mint, &me);
    let watch = [market_address(&mint), pos];
    let attempts: Vec<(&str, Vec<Instruction>, u32)> = vec![
        ("claim, claim", vec![ix_claim(&mint, &me), ix_claim(&mint, &me)], gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        (
            "claim, SOL to the closed position, claim",
            vec![ix_claim(&mint, &me), ix_transfer_sol(&me, &pos, SOL / 10), ix_claim(&mint, &me)],
            gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM,
        ),
        ("claim, bet", vec![ix_claim(&mint, &me), ix_bet(&me, &mint, YES, MIN_BET)], gm_err::MARKET_NOT_OPEN),
    ];
    for (what, ixs, code) in attempts {
        let before = raw(&env, &watch);
        let held = balance(&env, &me);
        let e = gm_fails_with(send(&mut env, &ixs, &x, &[]), code);
        assert_eq!(raw(&env, &watch), before, "{what}: nothing changed");
        assert_eq!(balance(&env, &me), held - e.fee, "{what}: only the fee was charged");
        println!("{what}: refused with {code} ({})", error_name(code));
    }
    // YES pool 0.15, NO pool 0.1: x gets 0.1 + floor(0.1 x 0.1 / 0.15).
    assert_eq!(claim_ok(&mut env, &x, &mint).0, 100_000_000 + 66_666_666);
    fails_with(claim(&mut env, &x, &mint), gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);

    // y's wallet does not exist; a relayer pays the fee, y only signs.
    let relayer = wallet(&mut env, SOL);
    let y_pos = position_of(&mint, &y.pubkey());
    let y_rent = balance(&env, &y_pos);
    let tx = send(&mut env, &[ix_claim(&mint, &y.pubkey())], &relayer, &[&y]).expect("relayed claim");
    assert!(tx.fee > 0);
    assert_eq!(balance(&env, &y.pubkey()), 50_000_000 + 33_333_333 + y_rent);
    assert_eq!(claim_ok(&mut env, &z, &mint).0, 0);
    let m = market(&env, &mint);
    assert_eq!(m.yes_pool + m.no_pool - m.paid_out, 1, "one lamport of dust (2 winners)");
    assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE + 1);
}

// ---------------------------------------------------------------------------------------
// SOUND: the rent price moving down and up again after the accounts exist
// ---------------------------------------------------------------------------------------

/// Accounts created at 6,960 per byte. The price falls to 2,575: a further bet from an
/// existing position is accepted (no 2005), a new position costs the lower rent, nobody
/// pays anything twice. The price rises back to 6,960 before the claims: the position
/// created at 2,575 cannot take a further bet (known, 2005) but every claim pays to the
/// lamport, and each owner gets every lamport his position held. A second market created
/// at 10,000 per byte holds that higher rent; after the price falls and all claims, it
/// keeps it (the excess over MARKET_RESERVE was paid by its first bettor and is never
/// returned, as DESIGN 2.4 says).
#[test]
fn rv_money_sound_rent_falls_and_rises_after_the_accounts_exist() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 6_960);
    let (a, ta) = launch(&mut env);
    let (b, tb) = launch(&mut env);
    let t0 = ta.max(tb);
    let x = wallet(&mut env, SOL);
    let y = wallet(&mut env, SOL);
    let z = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &x, &a, YES, 100_000_000);
    bet_ok(&mut env, &y, &a, NO, 100_000_000);
    let high_rent = position_rent(&env);
    assert_eq!(balance(&env, &market_address(&a)), MARKET_RESERVE + 200_000_000);

    set_rent_lamports_per_byte(&mut env.svm, 10_000);
    let b_cost = market_creation_cost(&env);
    assert_eq!(b_cost, rent_for(&env, MARKET_SIZE));
    assert!(b_cost > MARKET_RESERVE);
    bet_ok(&mut env, &x, &b, YES, 100_000_000);
    bet_ok(&mut env, &z, &b, NO, 50_000_000);
    assert_eq!(balance(&env, &market_address(&b)), b_cost + 150_000_000);

    set_rent_lamports_per_byte(&mut env.svm, 2_575);
    let low_rent = position_rent(&env);
    assert!(low_rent < high_rent);
    bet_ok(&mut env, &x, &a, YES, 50_000_000); // no 2005 after a fall
    bet_ok(&mut env, &z, &a, NO, 50_000_000);
    assert_eq!(balance(&env, &position_of(&a, &z.pubkey())), low_rent);
    assert_eq!(balance(&env, &position_of(&a, &x.pubkey())), high_rent, "nothing was charged again");

    set_rent_lamports_per_byte(&mut env.svm, 6_960);
    let late = wallet(&mut env, SOL);
    let e = gm_fails_with(bet(&mut env, &z, &a, NO, MIN_BET), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert!(e.fee > 0);
    bet_ok(&mut env, &late, &a, NO, MIN_BET);

    warp_to(&mut env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert_eq!(settle_now(&mut env, &a), STATE_NO_WON);
    assert_eq!(settle_now(&mut env, &b), STATE_NO_WON);
    // Market a: YES 0.15 (x), NO 0.1 (y) + 0.05 (z) + 0.01 (late) = 0.16.
    assert_eq!(claim_ok(&mut env, &x, &a).0, 0);
    assert_eq!(claim_ok(&mut env, &y, &a).0, 100_000_000 + 93_750_000);
    assert_eq!(claim_ok(&mut env, &z, &a).0, 50_000_000 + 46_875_000);
    assert_eq!(claim_ok(&mut env, &late, &a).0, 10_000_000 + 9_375_000);
    let m = market(&env, &a);
    assert_eq!(m.paid_out, m.yes_pool + m.no_pool, "no dust here");
    assert_eq!(balance(&env, &market_address(&a)), MARKET_RESERVE);

    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    assert_eq!(claim_ok(&mut env, &x, &b).0, 0);
    assert_eq!(claim_ok(&mut env, &z, &b).0, 150_000_000);
    assert_eq!(balance(&env, &market_address(&b)), b_cost, "market b keeps the rent of 10,000 per byte");
    println!(
        "market created at 10,000 per byte keeps {} lamports, {} above MARKET_RESERVE, for ever",
        b_cost,
        b_cost - MARKET_RESERVE
    );
}

// ---------------------------------------------------------------------------------------
// SOUND: SOL already at the market's address between the rent and MARKET_RESERVE
// ---------------------------------------------------------------------------------------

/// At 5,080 per byte the rent of 112 bytes (1,219,200) is below MARKET_RESERVE
/// (1,670,400). With between the two already at the address, Anchor's creation adds
/// nothing and the program's own top-up adds exactly the rest; with MARKET_RESERVE - 1 the
/// first bettor pays 1 lamport for the market; with a position's rent minus one lamport at
/// the position's address, 1 lamport for the position. `bet_ok` checks every lamport.
#[test]
fn rv_money_sound_sol_between_rent_and_reserve_at_the_market_address() {
    let mut env = setup();
    set_rent_lamports_per_byte(&mut env.svm, 5_080);
    let stranger = wallet(&mut env, 10 * SOL);
    let rent112 = rent_for(&env, MARKET_SIZE);
    assert!(rent112 < MARKET_RESERVE);
    for prefund in [rent112, rent112 + 1_000, MARKET_RESERVE - 1, MARKET_RESERVE] {
        let (mint, _) = launch(&mut env);
        warp_by(&mut env, 30);
        let x = wallet(&mut env, SOL);
        gift(&mut env, &stranger, &market_address(&mint), prefund);
        let almost = position_rent(&env) - 1;
        gift(&mut env, &stranger, &position_of(&mint, &x.pubkey()), almost);
        let held = balance(&env, &x.pubkey());
        let tx = bet_ok(&mut env, &x, &mint, YES, MIN_BET);
        assert_eq!(held - balance(&env, &x.pubkey()), MIN_BET + (MARKET_RESERVE - prefund) + 1 + tx.fee);
        assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE + MIN_BET);
        println!("{prefund} lamports at the market's address: the first bettor paid {} for it", MARKET_RESERVE - prefund);
    }
}

// ---------------------------------------------------------------------------------------
// SOUND: random books, every lamport followed
// ---------------------------------------------------------------------------------------

/// splitmix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Yes,
    No,
    OneSided,
    Halted,
}

/// One market and the accounts the model follows. S = the wallets, the stranger, the
/// market's address and every wallet's position address. Lamports enter or leave S only
/// as network fees paid by members of S.
struct Book {
    mint: Address,
    created_at: i64,
    wallets: Vec<Keypair>,
    stranger: Keypair,
    yes: Vec<u64>,
    no: Vec<u64>,
    /// The model's lamports of the market account and of each position address.
    market_model: u64,
    position_model: Vec<u64>,
    market_exists: bool,
    position_exists: Vec<bool>,
    fees_by_s: u64,
    s_at_start: u64,
    paid: u64,
}

impl Book {
    fn s_addresses(&self) -> Vec<Address> {
        let mut v: Vec<Address> = self.wallets.iter().map(|w| w.pubkey()).collect();
        v.push(self.stranger.pubkey());
        v.push(market_address(&self.mint));
        for w in &self.wallets {
            v.push(position_of(&self.mint, &w.pubkey()));
        }
        v
    }

    fn s_total(&self, env: &Env) -> u64 {
        self.s_addresses().iter().map(|a| balance(env, a)).sum()
    }

    /// The model against the chain, and M1, M2 (while open), M4, M5.
    fn check(&self, env: &Env, step: &str) {
        let market_addr = market_address(&self.mint);
        assert_eq!(balance(env, &market_addr), self.market_model, "{step}: market lamports");
        for (i, w) in self.wallets.iter().enumerate() {
            assert_eq!(balance(env, &position_of(&self.mint, &w.pubkey())), self.position_model[i], "{step}: position {i} lamports");
        }
        assert_eq!(self.s_total(env) + self.fees_by_s, self.s_at_start, "{step}: lamports of S + fees paid by S are conserved");
        if let Some(m) = try_market(env, &self.mint) {
            assert!(m.yes_pool <= SIDE_CAP && m.no_pool <= SIDE_CAP, "{step}: M1 pools");
            assert!(m.paid_out <= m.yes_pool + m.no_pool, "{step}: M4");
            assert_eq!(m.paid_out, self.paid, "{step}: paid_out");
            assert!(balance(env, &market_addr) >= MARKET_RESERVE + m.yes_pool + m.no_pool - m.paid_out, "{step}: M5");
            if m.state == STATE_OPEN {
                let mut sy = 0;
                let mut sn = 0;
                for w in &self.wallets {
                    if let Some(p) = try_position(env, &self.mint, &w.pubkey()) {
                        assert!(p.yes_amount <= WALLET_SIDE_CAP && p.no_amount <= WALLET_SIDE_CAP, "{step}: M1 position");
                        sy += p.yes_amount;
                        sn += p.no_amount;
                    }
                }
                assert_eq!((sy, sn), (m.yes_pool, m.no_pool), "{step}: M2");
                assert_eq!((sy, sn), (self.yes.iter().sum::<u64>(), self.no.iter().sum::<u64>()), "{step}: model stakes");
            }
        } else {
            assert!(!self.market_exists, "{step}: market vanished");
        }
    }

    fn gift_market(&mut self, env: &mut Env, rng: &mut Rng) {
        // A gift to an address that holds nothing must itself be rent-exempt as a wallet.
        let floor = if self.market_model == 0 { rent_for(env, 0) } else { 1 };
        let g = floor + rng.below(3_000_000);
        let to = market_address(&self.mint);
        self.fees_by_s += gift(env, &self.stranger, &to, g);
        self.market_model += g;
    }

    fn gift_position(&mut self, env: &mut Env, rng: &mut Rng, i: usize) {
        // A gift to an address that holds nothing must itself be rent-exempt as a wallet.
        let floor = if self.position_model[i] == 0 { rent_for(env, 0) } else { 1 };
        let g = floor + rng.below(2_000_000);
        let to = position_of(&self.mint, &self.wallets[i].pubkey());
        self.fees_by_s += gift(env, &self.stranger, &to, g);
        self.position_model[i] += g;
    }
}

fn new_book(env: &mut Env, n_wallets: usize) -> Book {
    let (mint, created_at) = launch(env);
    let wallets: Vec<Keypair> = (0..n_wallets).map(|_| wallet(env, SOL)).collect();
    let stranger = wallet(env, 20 * SOL);
    let mut book = Book {
        mint,
        created_at,
        wallets,
        stranger,
        yes: vec![0; n_wallets],
        no: vec![0; n_wallets],
        market_model: 0,
        position_model: vec![0; n_wallets],
        market_exists: false,
        position_exists: vec![false; n_wallets],
        fees_by_s: 0,
        s_at_start: 0,
        paid: 0,
    };
    book.s_at_start = book.s_total(env);
    book
}

/// One bet by wallet `i` that must succeed (bet_ok checks the transaction), booked in the
/// model.
fn book_bet(env: &mut Env, book: &mut Book, i: usize, side: u8, amount: u64) {
    if !book.market_exists {
        book.market_model = book.market_model.max(rent_for(env, MARKET_SIZE)).max(MARKET_RESERVE);
        book.market_exists = true;
    }
    if !book.position_exists[i] {
        book.position_model[i] = book.position_model[i].max(rent_for(env, POSITION_SIZE));
        book.position_exists[i] = true;
    }
    let tx = bet_ok(env, &book.wallets[i], &book.mint, side, amount);
    book.fees_by_s += tx.fee;
    book.market_model += amount;
    if side == YES {
        book.yes[i] += amount;
    } else {
        book.no[i] += amount;
    }
}

/// A random book. `sides`: which sides may be bet on. Ends with at least one bet on each
/// allowed side. Some bets fill a cap exactly; some go one lamport over and must be
/// refused with nothing changed; strangers send SOL to the market and to positions (also
/// before they exist).
fn bet_randomly(env: &mut Env, book: &mut Book, rng: &mut Rng, sides: &[u8], steps: usize) {
    let n = book.wallets.len();
    // Before anything exists.
    if rng.below(2) == 0 {
        book.gift_market(env, rng);
    }
    for i in 0..n {
        if rng.below(4) == 0 {
            book.gift_position(env, rng, i);
        }
    }
    book.check(env, "before the first bet");
    warp_by(env, 30);
    for s in 0..steps {
        let step = format!("step {s}");
        match rng.below(10) {
            0 => book.gift_market(env, rng),
            1 => {
                let i = rng.below(n as u64) as usize;
                book.gift_position(env, rng, i);
            }
            _ => {
                let i = rng.below(n as u64) as usize;
                let side = sides[rng.below(sides.len() as u64) as usize];
                let pool: u64 = if side == YES { book.yes.iter().sum() } else { book.no.iter().sum() };
                let mine = if side == YES { book.yes[i] } else { book.no[i] };
                let room = (SIDE_CAP - pool).min(WALLET_SIDE_CAP - mine);
                if room < MIN_BET {
                    // One lamport over the tighter cap: refused, nothing changes.
                    let over = room + 1;
                    // The program checks the side cap first.
                    let code = if SIDE_CAP - pool < over { gm_err::POOL_FULL } else { gm_err::WALLET_CAP_REACHED };
                    if over >= MIN_BET {
                        let e = gm_fails_with(bet(env, &book.wallets[i], &book.mint, side, over), code);
                        book.fees_by_s += e.fee;
                    }
                } else {
                    let amount = match rng.below(4) {
                        0 => room,     // exactly to the cap
                        1 => MIN_BET,  // the smallest
                        _ => MIN_BET + rng.below(room - MIN_BET + 1),
                    };
                    book_bet(env, book, i, side, amount);
                    if rng.below(5) == 0 {
                        // One lamport more than the room now left (or the cap): refused.
                        let pool: u64 = if side == YES { book.yes.iter().sum() } else { book.no.iter().sum() };
                        let mine = if side == YES { book.yes[i] } else { book.no[i] };
                        let left = (SIDE_CAP - pool).min(WALLET_SIDE_CAP - mine);
                        let over = (left + 1).max(MIN_BET);
                        if over > left {
                            let code = if SIDE_CAP - pool < over { gm_err::POOL_FULL } else { gm_err::WALLET_CAP_REACHED };
                            let e = gm_fails_with(bet(env, &book.wallets[i], &book.mint, side, over), code);
                            book.fees_by_s += e.fee;
                        }
                    }
                }
            }
        }
        warp_by(env, 1 + rng.below(30));
        book.check(env, &step);
    }
    // At least one bet on each allowed side.
    for &side in sides {
        let pool: u64 = if side == YES { book.yes.iter().sum() } else { book.no.iter().sum() };
        if pool == 0 {
            book_bet(env, book, 0, side, MIN_BET);
            book.check(env, "forced bet");
        }
    }
}

/// Settles to `outcome`, then every wallet with a position claims in random order, with
/// strangers' SOL arriving between claims; then the end checks.
fn settle_and_claim_all(env: &mut Env, book: &mut Book, rng: &mut Rng, outcome: Outcome) {
    let t0 = book.created_at;
    let expected_state = match outcome {
        Outcome::Yes => {
            sell_the_curve_out(env, &book.mint);
            STATE_YES_WON
        }
        Outcome::No => {
            warp_to(env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
            STATE_NO_WON
        }
        Outcome::OneSided => {
            warp_to(env, t0 + BETTING_SECONDS);
            STATE_CANCELLED_ONE_SIDED
        }
        Outcome::Halted => {
            warp_by(env, 60);
            pause(env);
            warp_to(env, t0 + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
            STATE_CANCELLED_HALTED
        }
    };
    assert_eq!(settle_now(env, &book.mint), expected_state);
    book.check(env, "settled");
    let settled = market(env, &book.mint);
    if rng.below(2) == 0 {
        book.gift_market(env, rng);
        book.check(env, "gift after settle");
    }

    let n = book.wallets.len();
    let mut order: Vec<usize> = (0..n).filter(|&i| book.position_exists[i]).collect();
    for k in (1..order.len()).rev() {
        let j = rng.below(k as u64 + 1) as usize;
        order.swap(k, j);
    }
    let winners = order
        .iter()
        .filter(|&&i| match expected_state {
            STATE_YES_WON => book.yes[i] > 0,
            STATE_NO_WON => book.no[i] > 0,
            _ => true,
        })
        .count() as u64;
    for &i in &order {
        match rng.below(4) {
            0 => book.gift_market(env, rng),
            1 => book.gift_position(env, rng, i),
            _ => {}
        }
        let expected = payout_by_table(expected_state, book.yes[i], book.no[i], settled.yes_pool, settled.no_pool);
        let held = book.position_model[i];
        let (amount, tx) = claim_ok(env, &book.wallets[i], &book.mint);
        assert_eq!(amount, expected);
        book.fees_by_s += tx.fee;
        book.paid += amount;
        book.market_model -= amount;
        book.position_model[i] = 0;
        assert!(held > 0);
        // A second claim, with or without SOL at the closed address: refused.
        if rng.below(2) == 0 {
            book.gift_position(env, rng, i);
            let e = fails_with(claim(env, &book.wallets[i], &book.mint), gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM);
            book.fees_by_s += e.fee;
        } else {
            let e = fails_with(claim(env, &book.wallets[i], &book.mint), gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
            book.fees_by_s += e.fee;
        }
        book.check(env, &format!("claim of wallet {i}"));
    }

    let m = market(env, &book.mint);
    let staked = m.yes_pool + m.no_pool;
    let dust = staked - m.paid_out;
    assert!(dust < winners.max(1), "dust {dust} with {winners} winners");
    if matches!(expected_state, STATE_CANCELLED_ONE_SIDED | STATE_CANCELLED_HALTED) {
        assert_eq!(dust, 0, "a cancelled market returns every lamport");
    }
    assert_eq!(MarketAccount { paid_out: settled.paid_out, ..m.clone() }, settled, "after settle only paid_out changes");
    println!(
        "{outcome:?}: {} positions, YES {} NO {}, paid {}, dust {}, market holds {} (reserve + gifts + dust)",
        order.len(),
        m.yes_pool,
        m.no_pool,
        m.paid_out,
        dust,
        balance(env, &market_address(&book.mint))
    );
}

fn random_book(seed: u64, outcome: Outcome) {
    let mut env = setup();
    let mut rng = Rng(seed);
    let mut book = new_book(&mut env, 9);
    let sides: &[u8] = if outcome == Outcome::OneSided {
        if seed % 2 == 0 { &[YES] } else { &[NO] }
    } else {
        &[YES, NO]
    };
    bet_randomly(&mut env, &mut book, &mut rng, sides, 40);
    settle_and_claim_all(&mut env, &mut book, &mut rng, outcome);
}

#[test]
fn rv_money_sound_random_book_yes() {
    random_book(0x5EED_0001, Outcome::Yes);
}

#[test]
fn rv_money_sound_random_book_no() {
    random_book(0x5EED_0002, Outcome::No);
}

#[test]
fn rv_money_sound_random_book_one_sided() {
    random_book(0x5EED_0004, Outcome::OneSided);
}

#[test]
fn rv_money_sound_random_book_halted() {
    random_book(0x5EED_0003, Outcome::Halted);
}

#[test]
fn rv_money_sound_random_book_yes_second_seed() {
    random_book(0x5EED_0011, Outcome::Yes);
}

#[test]
fn rv_money_sound_random_book_no_second_seed() {
    random_book(0x5EED_0012, Outcome::No);
}

/// Both pools exactly at their caps, every position on both sides: four wallets at
/// 0.25 / 0.25, then one more lamport on either side is refused. YES, NO and halted: each
/// wallet gets exactly 0.5 SOL, nothing is left over.
#[test]
fn rv_money_sound_both_pools_at_their_caps_from_hedged_positions() {
    for outcome in [Outcome::Yes, Outcome::No, Outcome::Halted] {
        let mut env = setup();
        let mut rng = Rng(7);
        let mut book = new_book(&mut env, 5);
        warp_by(&mut env, 30);
        for i in 0..4 {
            book_bet(&mut env, &mut book, i, YES, WALLET_SIDE_CAP);
            book_bet(&mut env, &mut book, i, NO, WALLET_SIDE_CAP);
            book.check(&env, "hedge");
        }
        let m = market(&env, &book.mint);
        assert_eq!((m.yes_pool, m.no_pool), (SIDE_CAP, SIDE_CAP));
        for side in [YES, NO] {
            let e = gm_fails_with(bet(&mut env, &book.wallets[4], &book.mint, side, MIN_BET), gm_err::POOL_FULL);
            book.fees_by_s += e.fee;
        }
        book.check(&env, "full");
        settle_and_claim_all(&mut env, &mut book, &mut rng, outcome);
        let m = market(&env, &book.mint);
        assert_eq!(m.paid_out, 2 * SIDE_CAP);
    }
}
