//! claim (DESIGN.md 3.2): YES won, NO won, both kinds of cancelled: every bettor receives
//! the amount of 2.6 to the lamport; a loser receives 0 and the position's rent; a
//! position with both sides. Refusals: before settlement; a stranger sends `claim` for an
//! owner who did not sign; an `owner` that is not the position's owner; a position of
//! another market; a second claim.
//!
//! Every balance is checked to the lamport: the amount, the position's rent coming back,
//! the network fee, and the market keeping its reserve (plus the rounding dust).

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

const BETTOR_START: u64 = SOL;
const RICH_START: u64 = 100 * SOL;

// The standard market of this file. Bettors A, B, C, D, E (indexes 0..4):
//   A YES 0.25; B YES 0.10 and NO 0.05; C YES 0.07; D NO 0.20; E NO 0.13.
//   YES pool 0.42 SOL, NO pool 0.38 SOL, 0.8 SOL staked.
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
const E: usize = 4;
const YES_POOL: u64 = 420_000_000;
const NO_POOL: u64 = 380_000_000;

// The amounts of DESIGN 2.6, computed by hand:
// YES won: A 250,000,000 + floor(250,000,000 x 380 / 420) = 250,000,000 + 226,190,476
//          B 100,000,000 + floor(100,000,000 x 380 / 420) = 100,000,000 +  90,476,190
//          C  70,000,000 + floor( 70,000,000 x 380 / 420) =  70,000,000 +  63,333,333
//          (B's 0.05 on NO is lost; D and E get 0). Sum 799,999,999: 1 lamport of dust.
const PAID_IF_YES: [u64; 5] = [476_190_476, 190_476_190, 133_333_333, 0, 0];
// NO won:  D 200,000,000 + floor(200,000,000 x 420 / 380) = 200,000,000 + 221,052,631
//          E 130,000,000 + floor(130,000,000 x 420 / 380) = 130,000,000 + 143,684,210
//          B  50,000,000 + floor( 50,000,000 x 420 / 380) =  50,000,000 +  55,263,157
//          (B's 0.10 on YES is lost; A and C get 0). Sum 799,999,998: 2 lamports of dust.
const PAID_IF_NO: [u64; 5] = [0, 105_263_157, 0, 421_052_631, 273_684_210];
// Cancelled (3 or 4): every stake back.
const PAID_IF_CANCELLED: [u64; 5] = [250_000_000, 150_000_000, 70_000_000, 200_000_000, 130_000_000];

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// A bettor and everything needed to check his balance to the lamport at the end.
struct Bettor {
    kp: Keypair,
    start: u64,
    yes: u64,
    no: u64,
    /// Network fees paid by this wallet.
    fees: u64,
    /// What this wallet paid to create the market (only the first bettor; never returned).
    market_cost: u64,
}

impl Bettor {
    fn key(&self) -> Address {
        self.kp.pubkey()
    }
}

struct Scene {
    env: Env,
    creator: Keypair,
    mint: Address,
    t0: i64,
    crank: Keypair,
    bettors: Vec<Bettor>,
}

impl Scene {
    fn deadline(&self) -> i64 {
        self.t0 + OUTCOME_SECONDS
    }
    fn key(&self, who: usize) -> Address {
        self.bettors[who].key()
    }
}

/// A fresh token (no first purchase), a crank wallet and `n` bettors holding
/// `BETTOR_START` each; no bets yet.
fn launch(n: usize) -> Scene {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let crank = wallet(&mut env, SOL);
    let bettors = (0..n)
        .map(|_| Bettor {
            kp: wallet(&mut env, BETTOR_START),
            start: BETTOR_START,
            yes: 0,
            no: 0,
            fees: 0,
            market_cost: 0,
        })
        .collect();
    let launched = create_token(&mut env, &creator, None);
    Scene { env, creator, mint: launched.mint, t0: launched.created_at, crank, bettors }
}

/// A bet that must succeed (`bet_ok` checks every lamport and field it moves); records the
/// stake, the network fee and, for the first bet, the market's creation cost.
fn place(s: &mut Scene, who: usize, side: u8, amount: u64) {
    let cost = if try_market(&s.env, &s.mint).is_none() { market_creation_cost(&s.env) } else { 0 };
    let tx = bet_ok(&mut s.env, &s.bettors[who].kp, &s.mint, side, amount);
    let b = &mut s.bettors[who];
    b.fees += tx.fee;
    b.market_cost += cost;
    if side == YES {
        b.yes += amount;
    } else {
        b.no += amount;
    }
}

/// The standard market of this file (see the constants at the top), bets one minute after
/// the launch.
fn standard_market() -> Scene {
    let mut s = launch(5);
    warp_to(&mut s.env, s.t0 + 60);
    place(&mut s, A, YES, 250_000_000);
    place(&mut s, B, YES, 100_000_000);
    place(&mut s, B, NO, 50_000_000);
    place(&mut s, C, YES, 70_000_000);
    place(&mut s, D, NO, 200_000_000);
    place(&mut s, E, NO, 130_000_000);
    let m = market(&s.env, &s.mint);
    assert_eq!((m.yes_pool, m.no_pool), (YES_POOL, NO_POOL));
    assert_eq!(
        balance(&s.env, &market_address(&s.mint)),
        market_creation_cost(&s.env) + YES_POOL + NO_POOL
    );
    s
}

/// `settle` that must succeed with `expected` state; checks that it wrote only `state` and
/// `settled_at` and moved no SOL.
fn settle_to(s: &mut Scene, expected: u8) {
    let before = market(&s.env, &s.mint);
    let lamports = balance(&s.env, &market_address(&s.mint));
    settle(&mut s.env, &s.crank, &s.mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_eq!(
        market(&s.env, &s.mint),
        MarketAccount { state: expected, settled_at: now(&s.env), ..before }
    );
    assert_eq!(balance(&s.env, &market_address(&s.mint)), lamports);
}

/// YES won: a whale sells the curve out one hour after the launch; settled at once.
fn yes_won(s: &mut Scene) {
    let whale = wallet(&mut s.env, RICH_START);
    warp_to(&mut s.env, s.t0 + 3_600);
    sell_out(&mut s.env, &whale, &s.mint);
    settle_to(s, STATE_YES_WON);
}

/// NO won: nothing happens; settled 60 seconds after the 7 days.
fn no_won(s: &mut Scene) {
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(s, STATE_NO_WON);
}

/// Cancelled, launchpad halted: a pause at hour 1 that is still in force at the deadline.
fn cancelled_halted(s: &mut Scene) {
    warp_to(&mut s.env, s.t0 + 3_600);
    pause(&mut s.env);
    let d = s.deadline();
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(s, STATE_CANCELLED_HALTED);
}

/// Bettor `who` claims and receives exactly `expected` plus his position's rent, less the
/// network fee, checked by hand here and again by `claim_ok`.
fn claim_expecting(s: &mut Scene, who: usize, expected: u64) {
    let me = s.key(who);
    let m = market(&s.env, &s.mint);
    let p = position(&s.env, &s.mint, &me);
    assert_eq!(
        payout_by_table(m.state, p.yes_amount, p.no_amount, m.yes_pool, m.no_pool),
        expected,
        "the hand-computed amount of bettor {who} equals the table of DESIGN 2.6"
    );
    let rent = balance(&s.env, &position_of(&s.mint, &me));
    assert_eq!(rent, position_rent(&s.env), "the position holds exactly its rent");
    let held = balance(&s.env, &me);
    let market_held = balance(&s.env, &market_address(&s.mint));
    let (paid, tx) = claim_ok(&mut s.env, &s.bettors[who].kp, &s.mint);
    s.bettors[who].fees += tx.fee;
    assert_eq!(paid, expected, "bettor {who}");
    assert_eq!(balance(&s.env, &me), held + expected + rent - tx.fee, "bettor {who}: amount + rent - fee");
    assert_eq!(balance(&s.env, &market_address(&s.mint)), market_held - expected);
    assert_eq!(market(&s.env, &s.mint).paid_out, m.paid_out + expected);
}

/// Every bettor claims, in `order`; then: `paid_out` is the sum of the amounts and never
/// above the pools; the market holds its creation cost (its reserve) plus the dust; no
/// position is left; every bettor ends with start - stakes - network fees - market cost
/// (first bettor) + amount, to the lamport.
fn everybody_claims(s: &mut Scene, expected: &[u64; 5], order: [usize; 5]) {
    for who in order {
        warp_by(&mut s.env, 7);
        claim_expecting(s, who, expected[who]);
    }
    let m = market(&s.env, &s.mint);
    let total: u64 = expected.iter().sum();
    let staked = m.yes_pool + m.no_pool;
    assert_eq!(m.paid_out, total);
    assert!(m.paid_out <= staked);
    let market_cost: u64 = s.bettors.iter().map(|b| b.market_cost).sum();
    assert_eq!(market_cost, market_creation_cost(&s.env));
    assert_eq!(
        balance(&s.env, &market_address(&s.mint)),
        market_cost + (staked - total),
        "the market keeps its reserve plus the dust"
    );
    assert!(balance(&s.env, &market_address(&s.mint)) >= MARKET_RESERVE);
    for (i, b) in s.bettors.iter().enumerate() {
        assert!(try_position(&s.env, &s.mint, &b.key()).is_none(), "position {i} is closed");
        assert_eq!(balance(&s.env, &position_of(&s.mint, &b.key())), 0);
        assert_eq!(
            balance(&s.env, &b.key()),
            b.start - b.yes - b.no - b.fees - b.market_cost + expected[i],
            "bettor {i} at the end"
        );
    }
}

/// Lamports and data of each address (None when the account does not exist).
fn snapshot(env: &Env, addresses: &[Address]) -> Vec<Option<(u64, Address, Vec<u8>)>> {
    addresses
        .iter()
        .map(|a| env.svm.get_account(a).map(|acc| (acc.lamports, acc.owner, acc.data)))
        .collect()
}

/// After a refused transaction: every account in `addresses` is as before, except that
/// `payer` lost exactly the network fee.
fn assert_unchanged(env: &Env, addresses: &[Address], before: &[Option<(u64, Address, Vec<u8>)>], payer: &Address, fee: u64) {
    let after = snapshot(env, addresses);
    for (i, addr) in addresses.iter().enumerate() {
        let mut expected = before[i].clone();
        if addr == payer {
            if let Some((lamports, _, _)) = expected.as_mut() {
                *lamports -= fee;
            }
        }
        assert_eq!(after[i], expected, "account {addr} changed although the claim was refused");
    }
}

/// The accounts a claim could touch in a scene: the market, every bettor and every
/// bettor's position.
fn watched(s: &Scene, extra: &[Address]) -> Vec<Address> {
    let mut v = vec![market_address(&s.mint)];
    for b in &s.bettors {
        v.push(b.key());
        v.push(position_of(&s.mint, &b.key()));
    }
    v.extend_from_slice(extra);
    v
}

// ---------------------------------------------------------------------------------------
// Every outcome: each bettor receives the amount of 2.6 to the lamport
// ---------------------------------------------------------------------------------------

#[test]
fn yes_won_every_bettor_receives_the_table_amount_to_the_lamport() {
    let mut s = standard_market();
    yes_won(&mut s);
    // Losers first, then winners, so the order cannot matter.
    everybody_claims(&mut s, &PAID_IF_YES, [D, A, E, B, C]);
    let m = market(&s.env, &s.mint);
    assert_eq!(m.yes_pool + m.no_pool - m.paid_out, 1, "one lamport of dust");
}

#[test]
fn no_won_every_bettor_receives_the_table_amount_to_the_lamport() {
    let mut s = standard_market();
    no_won(&mut s);
    everybody_claims(&mut s, &PAID_IF_NO, [E, A, B, C, D]);
    let m = market(&s.env, &s.mint);
    assert_eq!(m.yes_pool + m.no_pool - m.paid_out, 2, "two lamports of dust");
}

#[test]
fn cancelled_launchpad_halted_every_stake_returns_to_the_lamport() {
    let mut s = standard_market();
    cancelled_halted(&mut s);
    everybody_claims(&mut s, &PAID_IF_CANCELLED, [C, E, A, D, B]);
    let m = market(&s.env, &s.mint);
    assert_eq!(m.paid_out, YES_POOL + NO_POOL, "no dust in a cancelled market");
}

#[test]
fn cancelled_one_sided_every_stake_returns_to_the_lamport() {
    // Five bettors, all on YES: 0.25, 0.10 (in two bets of 0.05), 0.07, 0.20, 0.13; 0.75 SOL.
    let mut s = launch(5);
    warp_to(&mut s.env, s.t0 + 60);
    place(&mut s, A, YES, 250_000_000);
    place(&mut s, B, YES, 50_000_000);
    place(&mut s, B, YES, 50_000_000);
    place(&mut s, C, YES, 70_000_000);
    place(&mut s, D, YES, 200_000_000);
    place(&mut s, E, YES, 130_000_000);
    assert_eq!((market(&s.env, &s.mint).yes_pool, market(&s.env, &s.mint).no_pool), (750_000_000, 0));
    warp_to(&mut s.env, s.t0 + BETTING_SECONDS);
    settle_to(&mut s, STATE_CANCELLED_ONE_SIDED);
    everybody_claims(&mut s, &[250_000_000, 100_000_000, 70_000_000, 200_000_000, 130_000_000], [B, D, A, E, C]);
    assert_eq!(balance(&s.env, &market_address(&s.mint)), market_creation_cost(&s.env));
}

/// A loser's claim pays 0: his balance grows by exactly the position's rent less the
/// network fee, the market loses nothing and `paid_out` does not change.
#[test]
fn loser_receives_zero_and_the_positions_rent() {
    let mut s = standard_market();
    yes_won(&mut s);
    let d = s.key(D);
    let rent = balance(&s.env, &position_of(&s.mint, &d));
    assert_eq!(rent, position_rent(&s.env));
    let held = balance(&s.env, &d);
    let market_held = balance(&s.env, &market_address(&s.mint));
    let m = market(&s.env, &s.mint);
    let tx = claim(&mut s.env, &s.bettors[D].kp, &s.mint).expect("a loser may claim");
    assert_eq!(balance(&s.env, &d), held + rent - tx.fee);
    assert_eq!(balance(&s.env, &market_address(&s.mint)), market_held);
    assert_eq!(market(&s.env, &s.mint), m, "paid_out grows by 0");
    assert!(try_position(&s.env, &s.mint, &d).is_none());
    assert_eq!(balance(&s.env, &position_of(&s.mint, &d)), 0);
    // D's whole story: he lost exactly his stake and network fees.
    s.bettors[D].fees += tx.fee;
    let b = &s.bettors[D];
    assert_eq!(balance(&s.env, &d), b.start - 200_000_000 - b.fees);
}

/// B holds 0.10 on YES and 0.05 on NO. YES won: he is paid his YES side only,
/// 100,000,000 + floor(100,000,000 x 380,000,000 / 420,000,000) = 190,476,190, plus the rent.
#[test]
fn position_with_both_sides_yes_won_is_paid_its_yes_side() {
    let mut s = standard_market();
    yes_won(&mut s);
    let p = position(&s.env, &s.mint, &s.key(B));
    assert_eq!((p.yes_amount, p.no_amount), (100_000_000, 50_000_000));
    claim_expecting(&mut s, B, 190_476_190);
    let b = &s.bettors[B];
    assert_eq!(balance(&s.env, &b.key()), b.start - 150_000_000 - b.fees + 190_476_190);
}

/// The same position when NO won: 50,000,000 + floor(50,000,000 x 420,000,000 /
/// 380,000,000) = 105,263,157, plus the rent.
#[test]
fn position_with_both_sides_no_won_is_paid_its_no_side() {
    let mut s = standard_market();
    no_won(&mut s);
    claim_expecting(&mut s, B, 105_263_157);
    let b = &s.bettors[B];
    assert_eq!(balance(&s.env, &b.key()), b.start - 150_000_000 - b.fees + 105_263_157);
}

// ---------------------------------------------------------------------------------------
// Refusals
// ---------------------------------------------------------------------------------------

#[test]
fn refused_before_settlement_with_not_settled() {
    let mut s = standard_market();
    warp_to(&mut s.env, s.t0 + 600);
    let addrs = watched(&s, &[]);
    let before = snapshot(&s.env, &addrs);
    let e = gm_fails_with(claim(&mut s.env, &s.bettors[A].kp, &s.mint), gm_err::NOT_SETTLED);
    assert_unchanged(&s.env, &addrs, &before, &s.key(A), e.fee);
    assert_eq!(market(&s.env, &s.mint).state, STATE_OPEN);
}

#[test]
fn refused_stranger_sends_claim_for_owner_who_did_not_sign() {
    let mut s = standard_market();
    yes_won(&mut s);
    let stranger = wallet(&mut s.env, SOL);
    let addrs = watched(&s, &[stranger.pubkey()]);
    let before = snapshot(&s.env, &addrs);
    let mut accounts = ClaimAccounts::standard(&s.mint, &s.key(A));
    accounts.owner_signs = false;
    let ix = ix_claim_with(&accounts);
    let e = gm_fails_with(send(&mut s.env, &[ix], &stranger, &[]), gm_err::ANCHOR_ACCOUNT_NOT_SIGNER);
    assert_unchanged(&s.env, &addrs, &before, &stranger.pubkey(), e.fee);
    // The position is still there for its owner.
    claim_expecting(&mut s, A, PAID_IF_YES[A]);
}

#[test]
fn refused_owner_that_is_not_the_positions_owner() {
    let mut s = standard_market();
    yes_won(&mut s);
    // D (a loser with a position of his own) signs as `owner` next to A's position.
    let addrs = watched(&s, &[]);
    let before = snapshot(&s.env, &addrs);
    let accounts = ClaimAccounts {
        market: market_address(&s.mint),
        position: position_of(&s.mint, &s.key(A)),
        owner: s.key(D),
        owner_signs: true,
    };
    let e = gm_fails_with(
        send(&mut s.env, &[ix_claim_with(&accounts)], &s.bettors[D].kp, &[]),
        gm_err::ANCHOR_CONSTRAINT_SEEDS,
    );
    assert_unchanged(&s.env, &addrs, &before, &s.key(D), e.fee);
    s.bettors[D].fees += e.fee;
    // Both positions still work for their owners.
    claim_expecting(&mut s, A, PAID_IF_YES[A]);
    claim_expecting(&mut s, D, 0);
}

#[test]
fn refused_position_of_another_market() {
    let mut s = standard_market();
    // A second token, launched now; A bets 0.1 YES on it, alone: it is cancelled (one
    // side) at 6 hours. The first market is won by YES.
    let launched = create_token(&mut s.env, &s.creator, None);
    let mint2 = launched.mint;
    warp_by(&mut s.env, 30);
    bet_ok(&mut s.env, &s.bettors[A].kp, &mint2, YES, 100_000_000);
    yes_won(&mut s);
    warp_to(&mut s.env, launched.created_at + BETTING_SECONDS);
    settle(&mut s.env, &s.crank, &mint2).expect("settle of the second market");
    assert_eq!(market(&s.env, &mint2).state, STATE_CANCELLED_ONE_SIDED);

    let a = s.key(A);
    let addrs = watched(&s, &[market_address(&mint2), position_of(&mint2, &a)]);
    let before = snapshot(&s.env, &addrs);
    // The first market with A's position of the second market ...
    let wrong1 = ClaimAccounts {
        market: market_address(&s.mint),
        position: position_of(&mint2, &a),
        owner: a,
        owner_signs: true,
    };
    let e1 = gm_fails_with(
        send(&mut s.env, &[ix_claim_with(&wrong1)], &s.bettors[A].kp, &[]),
        gm_err::ANCHOR_CONSTRAINT_SEEDS,
    );
    // ... and the second market with A's position of the first.
    let wrong2 = ClaimAccounts {
        market: market_address(&mint2),
        position: position_of(&s.mint, &a),
        owner: a,
        owner_signs: true,
    };
    let e2 = gm_fails_with(
        send(&mut s.env, &[ix_claim_with(&wrong2)], &s.bettors[A].kp, &[]),
        gm_err::ANCHOR_CONSTRAINT_SEEDS,
    );
    assert_unchanged(&s.env, &addrs, &before, &a, e1.fee + e2.fee);

    // Each position is paid by its own market, to the lamport.
    claim_expecting(&mut s, A, PAID_IF_YES[A]);
    let held = balance(&s.env, &a);
    let rent = balance(&s.env, &position_of(&mint2, &a));
    let m2_held = balance(&s.env, &market_address(&mint2));
    let (paid, tx) = claim_ok(&mut s.env, &s.bettors[A].kp, &mint2);
    assert_eq!(paid, 100_000_000);
    assert_eq!(balance(&s.env, &a), held + 100_000_000 + rent - tx.fee);
    assert_eq!(balance(&s.env, &market_address(&mint2)), m2_held - 100_000_000);
    assert_eq!(balance(&s.env, &market_address(&mint2)), market_creation_cost(&s.env));
}

#[test]
fn refused_second_claim() {
    let mut s = standard_market();
    yes_won(&mut s);
    claim_expecting(&mut s, A, PAID_IF_YES[A]);
    warp_by(&mut s.env, 10);
    let addrs = watched(&s, &[]);
    let before = snapshot(&s.env, &addrs);
    let e = gm_fails_with(
        claim(&mut s.env, &s.bettors[A].kp, &s.mint),
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    );
    assert_unchanged(&s.env, &addrs, &before, &s.key(A), e.fee);
    assert_eq!(market(&s.env, &s.mint).paid_out, PAID_IF_YES[A], "nothing was paid twice");
}

// ---------------------------------------------------------------------------------------
// Extra cases
// ---------------------------------------------------------------------------------------

/// The curve has sold out (YES is certain) but nobody has sent `settle`: claim is still
/// refused with `NotSettled`.
#[test]
fn extra_refused_after_sell_out_before_settle() {
    let mut s = standard_market();
    let whale = wallet(&mut s.env, RICH_START);
    warp_to(&mut s.env, s.t0 + 3_600);
    sell_out(&mut s.env, &whale, &s.mint);
    let addrs = watched(&s, &[]);
    let before = snapshot(&s.env, &addrs);
    let e = gm_fails_with(claim(&mut s.env, &s.bettors[A].kp, &s.mint), gm_err::NOT_SETTLED);
    assert_unchanged(&s.env, &addrs, &before, &s.key(A), e.fee);
}

/// A wallet that never bet in this market has no position: Anchor's 3012.
#[test]
fn extra_refused_wallet_without_position() {
    let mut s = standard_market();
    yes_won(&mut s);
    let stranger = wallet(&mut s.env, SOL);
    let addrs = watched(&s, &[stranger.pubkey()]);
    let before = snapshot(&s.env, &addrs);
    let e = gm_fails_with(
        claim(&mut s.env, &stranger, &s.mint),
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    );
    assert_unchanged(&s.env, &addrs, &before, &stranger.pubkey(), e.fee);
}

/// The table of 2.6 marks market, position and owner writable. Each passed read-only is
/// refused (Anchor's ConstraintMut, 2000). The owner signs but a stranger pays, because a
/// fee payer is always writable.
#[test]
fn extra_refused_when_an_account_is_not_writable() {
    let mut s = standard_market();
    yes_won(&mut s);
    let payer = wallet(&mut s.env, SOL);
    let addrs = watched(&s, &[payer.pubkey()]);
    let before = snapshot(&s.env, &addrs);
    let mut fees = 0;
    for index in 0..3 {
        let mut ix = ix_claim(&s.mint, &s.key(A));
        ix.accounts[index].is_writable = false;
        let e = gm_fails_with(
            send(&mut s.env, &[ix], &payer, &[&s.bettors[A].kp]),
            gm_err::ANCHOR_CONSTRAINT_MUT,
        );
        fees += e.fee;
    }
    assert_unchanged(&s.env, &addrs, &before, &payer.pubkey(), fees);
    // With every flag right, the same owner signing while a stranger pays is accepted:
    // the owner gets amount + rent and pays no fee.
    let a = s.key(A);
    let held = balance(&s.env, &a);
    let rent = balance(&s.env, &position_of(&s.mint, &a));
    send(&mut s.env, &[ix_claim(&s.mint, &a)], &payer, &[&s.bettors[A].kp]).expect("claim");
    assert_eq!(balance(&s.env, &a), held + PAID_IF_YES[A] + rent);
}

/// `claim` reads nothing of the launchpad: thirty days after a YES and with the launchpad
/// paused, every owner is still paid exactly.
#[test]
fn extra_claims_work_with_launchpad_paused_thirty_days_later() {
    let mut s = standard_market();
    yes_won(&mut s);
    warp_by(&mut s.env, 60);
    pause(&mut s.env);
    warp_by(&mut s.env, 30 * 86_400 - 120);
    assert!(dumfun::config(&s.env.svm).paused);
    everybody_claims(&mut s, &PAID_IF_YES, [A, B, C, D, E]);
}

/// After a claim, somebody sends SOL to the closed position's address. A second claim is
/// still refused and pays nothing; Anchor reports 3007 (AccountOwnedByWrongProgram) here
/// instead of 3012, because the address now holds a System account with lamports.
#[test]
fn extra_second_claim_refused_after_sol_sent_to_closed_position() {
    let mut s = standard_market();
    yes_won(&mut s);
    claim_expecting(&mut s, A, PAID_IF_YES[A]);
    let a = s.key(A);
    let gift = wallet(&mut s.env, SOL);
    send(&mut s.env, &[ix_transfer_sol(&gift.pubkey(), &position_of(&s.mint, &a), 10_000_000)], &gift, &[])
        .expect("transfer to the closed position's address");
    let addrs = watched(&s, &[]);
    let before = snapshot(&s.env, &addrs);
    let e = gm_fails_with(
        claim(&mut s.env, &s.bettors[A].kp, &s.mint),
        gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM,
    );
    assert_unchanged(&s.env, &addrs, &before, &a, e.fee);
    assert_eq!(market(&s.env, &s.mint).paid_out, PAID_IF_YES[A]);
}

// ---------------------------------------------------------------------------------------
// Extra: several claims in one transaction
// ---------------------------------------------------------------------------------------

/// Extra: two claims of the SAME position in one transaction: `[claim A, claim A]`, and
/// `[claim A, claim D, claim A]` with another owner's claim in between. The second claim
/// of A finds the position closed (Anchor's 3012), so the whole transaction is refused
/// and nothing is paid: not twice, and not once either. Afterwards the ordinary claims
/// pay each bettor exactly once, and every wallet ends where the table says.
#[test]
fn extra_two_claims_of_one_position_in_one_transaction_are_refused_and_nothing_is_paid_twice() {
    let mut s = standard_market();
    yes_won(&mut s);
    let (a, d) = (s.key(A), s.key(D));
    let addrs = watched(&s, &[]);

    let before = snapshot(&s.env, &addrs);
    let twice = [ix_claim(&s.mint, &a), ix_claim(&s.mint, &a)];
    let e = gm_fails_with(
        send(&mut s.env, &twice, &s.bettors[A].kp, &[]),
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    );
    assert_unchanged(&s.env, &addrs, &before, &a, e.fee);
    s.bettors[A].fees += e.fee;

    warp_by(&mut s.env, 5);
    let before = snapshot(&s.env, &addrs);
    let sandwich = [ix_claim(&s.mint, &a), ix_claim(&s.mint, &d), ix_claim(&s.mint, &a)];
    let e = gm_fails_with(
        send(&mut s.env, &sandwich, &s.bettors[A].kp, &[&s.bettors[D].kp]),
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    );
    assert_unchanged(&s.env, &addrs, &before, &a, e.fee);
    s.bettors[A].fees += e.fee;

    assert_eq!(market(&s.env, &s.mint).paid_out, 0, "nothing was paid");
    everybody_claims(&mut s, &PAID_IF_YES, [A, B, C, D, E]);
}

/// The `Claimed` event of DESIGN 2.12 as raw bytes.
fn claimed_event(market: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    let mut event = Vec::with_capacity(80);
    event.extend_from_slice(&anchor_event_discriminator("Claimed"));
    event.extend_from_slice(market.as_ref());
    event.extend_from_slice(owner.as_ref());
    event.extend_from_slice(&amount.to_le_bytes());
    event
}

/// One transaction with one `claim` per bettor of `who`, in that order; the first pays
/// the network fee and the others sign as well. Checks: each owner receives exactly his
/// amount of DESIGN 2.6 plus every lamport of his position; the market loses exactly the
/// sum; `paid_out` grows by it and nothing else in the market changes; every position is
/// closed; one `Claimed` event per claim, in order.
fn claim_together(s: &mut Scene, who: &[usize], expected: &[u64; 5]) {
    let market_addr = market_address(&s.mint);
    let m = market(&s.env, &s.mint);
    let market_held = balance(&s.env, &market_addr);
    let keys: Vec<Address> = who.iter().map(|w| s.key(*w)).collect();
    let held: Vec<u64> = keys.iter().map(|k| balance(&s.env, k)).collect();
    let rents: Vec<u64> = keys.iter().map(|k| balance(&s.env, &position_of(&s.mint, k))).collect();
    let ixs: Vec<Instruction> = keys.iter().map(|k| ix_claim(&s.mint, k)).collect();
    let tx = {
        let payer = &s.bettors[who[0]].kp;
        let others: Vec<&Keypair> = who[1..].iter().map(|w| &s.bettors[*w].kp).collect();
        send(&mut s.env, &ixs, payer, &others).unwrap_or_else(|e| panic!("claims in one transaction failed:\n{e:?}"))
    };
    s.bettors[who[0]].fees += tx.fee;

    let mut total = 0;
    let mut events = Vec::new();
    for (i, w) in who.iter().enumerate() {
        let fee = if i == 0 { tx.fee } else { 0 };
        assert_eq!(rents[i], position_rent(&s.env), "bettor {w}: the position held exactly its rent");
        assert_eq!(
            balance(&s.env, &keys[i]),
            held[i] + expected[*w] + rents[i] - fee,
            "bettor {w}: amount + rent (- the network fee for the payer)"
        );
        assert!(try_position(&s.env, &s.mint, &keys[i]).is_none(), "bettor {w}: the position is closed");
        assert_eq!(balance(&s.env, &position_of(&s.mint, &keys[i])), 0);
        total += expected[*w];
        events.push(claimed_event(&market_addr, &keys[i], expected[*w]));
    }
    assert_eq!(balance(&s.env, &market_addr), market_held - total, "the market lost exactly the sum");
    assert_eq!(market(&s.env, &s.mint), MarketAccount { paid_out: m.paid_out + total, ..m });
    assert_eq!(dumfun::log_events(&tx), events, "one Claimed event per claim, in order");
}

/// Extra: claims of DIFFERENT owners in one transaction are all paid. NO won. First
/// `[claim D, claim A]`: a winner, who pays the network fee, and a loser. Then
/// `[claim E, claim B, claim C]`: a winner, a bettor on both sides, a loser. Every owner
/// receives his amount of DESIGN 2.6 and his position's rent, to the lamport; the market
/// ends with its reserve and two lamports of dust; a later claim of any of them is refused.
#[test]
fn extra_claims_of_different_owners_in_one_transaction_are_all_paid() {
    let mut s = standard_market();
    no_won(&mut s);
    claim_together(&mut s, &[D, A], &PAID_IF_NO);
    warp_by(&mut s.env, 5);
    claim_together(&mut s, &[E, B, C], &PAID_IF_NO);

    let m = market(&s.env, &s.mint);
    let total: u64 = PAID_IF_NO.iter().sum();
    assert_eq!(m.paid_out, total);
    assert_eq!(m.yes_pool + m.no_pool - m.paid_out, 2, "two lamports of dust");
    assert_eq!(
        balance(&s.env, &market_address(&s.mint)),
        market_creation_cost(&s.env) + 2,
        "the market keeps its reserve plus the dust"
    );
    for (i, b) in s.bettors.iter().enumerate() {
        assert_eq!(
            balance(&s.env, &b.key()),
            b.start - b.yes - b.no - b.fees - b.market_cost + PAID_IF_NO[i],
            "bettor {i} at the end"
        );
    }
    warp_by(&mut s.env, 5);
    for who in [A, D] {
        let addrs = watched(&s, &[]);
        let before = snapshot(&s.env, &addrs);
        let e = gm_fails_with(
            claim(&mut s.env, &s.bettors[who].kp, &s.mint),
            gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
        );
        assert_unchanged(&s.env, &addrs, &before, &s.key(who), e.fee);
    }
    assert_eq!(market(&s.env, &s.mint).paid_out, total, "nothing was paid twice");
}
