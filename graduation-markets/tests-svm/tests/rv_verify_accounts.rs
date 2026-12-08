//! rv_verify_accounts: second, independent check of the "accounts" review (A-1 .. A-4),
//! and a differential run of the devnet binary against the default binary.
//!
//! The A-tests change the numbers and the order of the reviewer's proofs to see whether
//! each claim survives. The differential tests run the devnet binary
//! (`../target/deploy-devnet/graduation_markets.so`, the file that would go to devnet, at
//! its own id 7zge...35GJ) and the tested default binary (at GUXZ...H2ao) side by side on
//! the same random sequences of real launchpad actions, bets, observes, settles and
//! claims, and require identical results: the same error or the same events, the same
//! account bytes (except each build's own addresses and bumps) and the same lamports.
//! Half of the differential runs start some hours before the change of the limit (8
//! December 2026 17:00 UTC: 24 hours for a token created before, 7 days after), so that
//! both builds meet tokens of both kinds.
//!
//! PLANTED (said again at each use): the devnet launchpad (4d5n...bfYG) is not in the
//! sandbox. Before every instruction of the devnet build, byte copies of the genuine curve
//! (with the bump byte of the devnet curve address) and of the genuine Config are written
//! at the devnet launchpad's addresses, owned by 4d5n...bfYG, where nothing genuine lives
//! in the sandbox. So both builds read the same launchpad state.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use solana_account::Account;
use solana_instruction_error::InstructionError;
use solana_transaction_error::TransactionError;
use std::collections::BTreeMap;

const DEV_PROGRAM_ID: Address = Address::from_str_const("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");
const DEV_LAUNCHPAD_ID: Address = Address::from_str_const("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");
const DEV_LAUNCHPAD_CONFIG: Address = Address::from_str_const("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

type Snapshot = Vec<(Address, Option<(u64, Address, Vec<u8>)>)>;

fn snapshot(env: &Env, addresses: &[Address]) -> Snapshot {
    addresses
        .iter()
        .map(|a| {
            let s = env
                .svm
                .get_account(a)
                .filter(|x| x.lamports > 0 || !x.data.is_empty())
                .map(|x| (x.lamports, x.owner, x.data));
            (*a, s)
        })
        .collect()
}

/// Sends, asserts the transaction failed, nothing in `watch` changed and the payer lost
/// only the network fee.
fn refused(env: &mut Env, ixs: &[Instruction], payer: &Keypair, signers: &[&Keypair], watch: &[Address]) -> TxErr {
    let before = snapshot(env, watch);
    let payer_before = balance(env, &payer.pubkey());
    let e = match send(env, ixs, payer, signers) {
        Ok(ok) => panic!("expected a refusal, but it succeeded:\n{ok:?}"),
        Err(e) => e,
    };
    assert_eq!(snapshot(env, watch), before, "a refused transaction changes nothing");
    assert_eq!(balance(env, &payer.pubkey()), payer_before - e.fee, "the payer lost only the network fee");
    e
}

fn refused_with(env: &mut Env, ixs: &[Instruction], payer: &Keypair, signers: &[&Keypair], watch: &[Address], code: u32) -> TxErr {
    let e = refused(env, ixs, payer, signers, watch);
    assert_eq!(e.custom_code(), Some(code), "expected {code}, got {:?}\n{e:?}", e.error);
    assert_eq!(failing_program(&e), Some(gm_program_id()), "{e:?}");
    e
}

/// The account Anchor names in its error log ("AnchorError caused by account: X."), if any.
fn anchor_account_named(e: &TxErr) -> Option<String> {
    e.logs.iter().find_map(|l| {
        let rest = l.split_once("caused by account: ")?.1;
        Some(rest.split('.').next()?.to_string())
    })
}

fn set_rent(env: &mut Env, lamports_per_byte: u64) {
    set_rent_lamports_per_byte(&mut env.svm, lamports_per_byte);
}

fn watch_of(mint: &Address, bettor: &Address) -> Vec<Address> {
    vec![market_address(mint), position_of(mint, bettor), curve_address(mint), LAUNCHPAD_CONFIG]
}

// ---------------------------------------------------------------------------------------
// A-1: the error of a bet on a settled market after a rise of the rent price
// ---------------------------------------------------------------------------------------

/// A-1 checked with other numbers and another order of steps.
///
/// - Before the winner has claimed, a settled market still holds its stakes: at 7,500
///   lamports per byte a stranger's bet gets MarketNotOpen (6004); the loser, whose
///   position was made at 5,080, gets 2005 on `position` (the documented top-up case of
///   DESIGN 2.4, which also comes before MarketNotOpen).
/// - After the winner's claim the market holds exactly MARKET_RESERVE: at 6,960 the bet
///   still gets 6004; at 6,961 it gets Anchor's 2005, named on the account `market`, for
///   the stranger (no position) and for the loser (existing position) alike.
/// - SOL that a client sends to the stranger's position address in answer to that 2005 does
///   not help and can never be spent again (no position of a settled market is created;
///   claim gets 3007).
/// - A top-up of the market: a partial one (1,000 lamports) is accepted by this sandbox's
///   runtime and the bet still gets 2005; the rest of the missing 129,600 makes it 6004.
/// - The same 2005 on a one-sided cancelled market whose only bettor has claimed.
/// - An OPEN market is not affected until the rent of 112 bytes exceeds MARKET_RESERVE
///   plus its stakes: with one 0.01 SOL bet that is above 48,626 per byte (seven times the
///   highest price so far). At 48,626 a new bettor is taken; at 48,627 he gets 2005 on
///   `market`.
/// - The loser's claim still pays 0 plus his rent.
#[test]
fn rv_verify_a1_settled_market_bet_error_after_rent_rise() {
    let mut env = setup();
    let base = rent_lamports_per_byte(&env.svm);
    println!("sandbox rent price: {base} lamports per byte");

    // Market 1: two-sided, sold out, YES. Market 2: one-sided, cancelled. Both created at
    // the sandbox's rent price.
    let (m1, _) = launch(&mut env);
    let (m2, created2) = launch(&mut env);
    let a = wallet(&mut env, 2 * SOL);
    let b = wallet(&mut env, 2 * SOL);
    let c = wallet(&mut env, 2 * SOL);
    let d = wallet(&mut env, 2 * SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &a, &m1, YES, SOL / 10);
    bet_ok(&mut env, &b, &m1, NO, SOL / 10);
    bet_ok(&mut env, &c, &m2, YES, SOL / 20);
    let whale = wallet(&mut env, 100 * SOL);
    warp_by(&mut env, 60);
    sell_out(&mut env, &whale, &m1);
    settle(&mut env, &whale, &m1).expect("settle m1");
    assert_eq!(market(&env, &m1).state, STATE_YES_WON);
    let stranger = wallet(&mut env, SOL);

    // Before the winner claims: the stranger gets 6004 even at 7,500. The loser's existing
    // position (rent of 5,080) is checked by Anchor before the handler: 2005 on `position`,
    // the documented top-up case of DESIGN 2.4, not 6004 either.
    set_rent(&mut env, 7_500);
    let e = refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::MARKET_NOT_OPEN);
    println!("7,500, winner not yet claimed, stranger: {:?}", e.error);
    let e = refused_with(&mut env, &[ix_bet(&b.pubkey(), &m1, NO, MIN_BET)], &b, &[], &watch_of(&m1, &b.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert_eq!(anchor_account_named(&e).as_deref(), Some("position"), "{e:?}");
    println!("7,500, winner not yet claimed, loser with a position: 2005 on position");

    set_rent(&mut env, base);
    claim_ok(&mut env, &a, &m1);
    assert_eq!(balance(&env, &market_address(&m1)), MARKET_RESERVE);

    // 6,960: exactly rent-exempt, 6004.
    set_rent(&mut env, 6_960);
    assert_eq!(rent_for(&env, MARKET_SIZE), MARKET_RESERVE);
    refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::MARKET_NOT_OPEN);

    // 6,961: 2005 on `market`, for the stranger and for the loser.
    set_rent(&mut env, 6_961);
    let e = refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert_eq!(anchor_account_named(&e).as_deref(), Some("market"), "{e:?}");
    let e = refused_with(&mut env, &[ix_bet(&b.pubkey(), &m1, NO, MIN_BET)], &b, &[], &watch_of(&m1, &b.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert_eq!(anchor_account_named(&e).as_deref(), Some("market"), "{e:?}");
    println!("6,961, after the winner's claim: 2005 on account market (stranger and loser)");

    // Top-up at 7,500: partial refused by the runtime, whole taken, then 6004.
    set_rent(&mut env, 7_500);
    let missing = rent_for(&env, MARKET_SIZE) - MARKET_RESERVE;
    assert_eq!(missing, 129_600);
    let gifter = wallet(&mut env, SOL);
    // A client that reads 2005 as "top up your position" (at the review DESIGN 2.12 named
    // 2005 only for a position; it now tells the client to read the market's state first)
    // and sends SOL to the stranger's position address: the bet is still refused,
    // and that SOL sits at an address no transaction can ever spend from (a position of a
    // settled market is never created; only this program could sign for the address).
    let pos = position_of(&m1, &stranger.pubkey());
    send(&mut env, &[ix_transfer_sol(&stranger.pubkey(), &pos, 2_000_000)], &stranger, &[]).expect("SOL to the position address");
    refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);

    // A partial top-up (1,000 lamports) is taken by this sandbox's runtime; the market is
    // still below the minimum, so the bet still gets 2005. The rest makes it 6004 again.
    let partial = send(&mut env, &[ix_transfer_sol(&gifter.pubkey(), &market_address(&m1), 1_000)], &gifter, &[]);
    println!("partial top-up of a market below the minimum: {:?}", partial.as_ref().map(|_| ()).map_err(|e| &e.error));
    let sent = if partial.is_ok() { 1_000 } else { 0 };
    if sent > 0 {
        refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    }
    send(&mut env, &[ix_transfer_sol(&gifter.pubkey(), &market_address(&m1), missing - sent)], &gifter, &[]).expect("the rest of the top-up");
    refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m1, NO, MIN_BET)], &stranger, &[], &watch_of(&m1, &stranger.pubkey()), gm_err::MARKET_NOT_OPEN);
    // The stranger's 0.002 SOL: still at the position address, owned by the System program,
    // no data; the only instruction that could take it (bet) is refused on a settled market,
    // and claim needs a Position there (3007).
    let left = env.svm.get_account(&pos).expect("the SOL is there");
    assert_eq!((left.owner, left.data.len(), left.lamports), (SYSTEM_PROGRAM_ID, 0, 2_000_000));
    let e = send(&mut env, &[ix_claim(&m1, &stranger.pubkey())], &stranger, &[]).expect_err("claim of a position that never existed");
    assert_eq!(e.custom_code(), Some(gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM));
    println!("SOL sent to a never-created position of a settled market stays there for good: {} lamports", left.lamports);

    // One-sided cancelled market, its only bettor has claimed (at the sandbox's price).
    set_rent(&mut env, base);
    warp_to(&mut env, created2 + BETTING_SECONDS);
    settle(&mut env, &whale, &m2).expect("settle m2");
    assert_eq!(market(&env, &m2).state, STATE_CANCELLED_ONE_SIDED);
    claim_ok(&mut env, &c, &m2);
    set_rent(&mut env, 7_500);
    let e = refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &m2, YES, MIN_BET)], &stranger, &[], &watch_of(&m2, &stranger.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert_eq!(anchor_account_named(&e).as_deref(), Some("market"));

    // An open market with one 0.01 SOL bet, made at the sandbox's price.
    set_rent(&mut env, base);
    let (m4, _) = launch(&mut env);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &d, &m4, YES, MIN_BET);
    assert_eq!(balance(&env, &market_address(&m4)), MARKET_RESERVE + MIN_BET);
    let newcomer = wallet(&mut env, SOL);
    set_rent(&mut env, 48_627);
    let e = refused_with(&mut env, &[ix_bet(&newcomer.pubkey(), &m4, NO, MIN_BET)], &newcomer, &[], &watch_of(&m4, &newcomer.pubkey()), gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT);
    assert_eq!(anchor_account_named(&e).as_deref(), Some("market"));
    set_rent(&mut env, 48_626);
    bet_ok(&mut env, &newcomer, &m4, NO, MIN_BET);
    println!("open market with one 0.01 SOL bet: refused at 48,627 per byte, taken at 48,626");

    // The loser of m1 still claims 0 plus his rent.
    set_rent(&mut env, base);
    assert_eq!(claim_ok(&mut env, &b, &m1).0, 0);
}

// ---------------------------------------------------------------------------------------
// A-3: trailing instruction bytes
// ---------------------------------------------------------------------------------------

/// A-3 checked the other way round: trailing bytes never rescue a refused bet and never
/// change one. A bet whose own side is 0 followed by a valid side and amount gets
/// InvalidSide; a bet of MIN_BET - 1 followed by a large amount gets BetTooSmall; a bet
/// with one extra byte adds exactly its own amount.
#[test]
fn rv_verify_a3_trailing_bytes_cannot_rescue_or_change_a_bet() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let c = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let watch = watch_of(&mint, &c.pubkey());

    let mut ix = ix_bet(&c.pubkey(), &mint, 0, SOL / 10);
    ix.data.push(YES);
    ix.data.extend_from_slice(&(SOL / 10).to_le_bytes());
    refused_with(&mut env, &[ix], &c, &[], &watch, gm_err::INVALID_SIDE);

    let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET - 1);
    ix.data.extend_from_slice(&(SOL / 10).to_le_bytes());
    refused_with(&mut env, &[ix], &c, &[], &watch, gm_err::BET_TOO_SMALL);

    let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
    ix.data.push(0xFF);
    send(&mut env, &[ix], &c, &[]).expect("one trailing byte");
    assert_eq!(market(&env, &mint).yes_pool, MIN_BET);
}

// ---------------------------------------------------------------------------------------
// A-4: read-only accounts that bet must create
// ---------------------------------------------------------------------------------------

/// A-4 extended to the case the reviewer did not run: the market exists, the position is
/// new. A read-only bettor or a read-only position fails inside Anchor's creation of the
/// position with PrivilegeEscalation; a read-only market still gets 2000 (the market's
/// checks run before the position is created). The bettor is not the fee payer (a
/// sponsor pays), which is the only way a bettor can be read-only.
#[test]
fn rv_verify_a4_read_only_accounts_when_only_the_position_is_new() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let a = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &a, &mint, YES, MIN_BET);
    let c = wallet(&mut env, SOL);
    let sponsor = wallet(&mut env, SOL);
    let mut watch = watch_of(&mint, &c.pubkey());
    watch.push(c.pubkey());

    for (slot, what) in [(0usize, "bettor"), (5, "position")] {
        let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
        ix.accounts[slot].is_writable = false;
        let e = refused(&mut env, &[ix], &sponsor, &[&c], &watch);
        let (_, err) = e.instruction_error().expect("an instruction error");
        assert_eq!(*err, InstructionError::PrivilegeEscalation, "read-only {what}: {e:?}");
        println!("existing market, new position, read-only {what}: {:?}", e.error);
    }
    let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
    ix.accounts[4].is_writable = false;
    refused_with(&mut env, &[ix], &sponsor, &[&c], &watch, gm_err::ANCHOR_CONSTRAINT_MUT);

    bet_ok(&mut env, &c, &mint, YES, MIN_BET);
}

// ---------------------------------------------------------------------------------------
// A-2: the devnet binary, run side by side with the default binary
// ---------------------------------------------------------------------------------------

/// The devnet build (gm::devnet_program_elf): stops with the build command when the file
/// is missing or was not rebuilt after the last change.
fn devnet_elf() -> Vec<u8> {
    devnet_program_elf()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Build {
    Default,
    Devnet,
}

const BUILDS: [Build; 2] = [Build::Default, Build::Devnet];

impl Build {
    fn program(self) -> Address {
        match self {
            Build::Default => gm_program_id(),
            Build::Devnet => DEV_PROGRAM_ID,
        }
    }
    fn launchpad(self) -> Address {
        match self {
            Build::Default => LAUNCHPAD_ID,
            Build::Devnet => DEV_LAUNCHPAD_ID,
        }
    }
    fn config(self) -> Address {
        match self {
            Build::Default => LAUNCHPAD_CONFIG,
            Build::Devnet => DEV_LAUNCHPAD_CONFIG,
        }
    }
    fn market_pda(self, mint: &Address) -> (Address, u8) {
        pda(&[MARKET_SEED, mint.as_ref()], &self.program())
    }
    fn market(self, mint: &Address) -> Address {
        self.market_pda(mint).0
    }
    fn position_pda(self, mint: &Address, bettor: &Address) -> (Address, u8) {
        pda(&[POSITION_SEED, self.market(mint).as_ref(), bettor.as_ref()], &self.program())
    }
    fn position(self, mint: &Address, bettor: &Address) -> Address {
        self.position_pda(mint, bettor).0
    }
    fn curve(self, mint: &Address) -> Address {
        pda(&[CURVE_SEED, mint.as_ref()], &self.launchpad()).0
    }
    fn ix_bet(self, bettor: &Address, mint: &Address, side: u8, amount: u64) -> Instruction {
        let acc = BetAccounts {
            bettor: *bettor,
            mint: *mint,
            bonding_curve: self.curve(mint),
            launchpad_config: self.config(),
            market: self.market(mint),
            position: self.position(mint, bettor),
            system_program: SYSTEM_PROGRAM_ID,
        };
        let mut ix = ix_bet_with(&acc, side, amount);
        ix.program_id = self.program();
        ix
    }
    fn market_accounts(self, mint: &Address) -> MarketAccounts {
        MarketAccounts { market: self.market(mint), bonding_curve: self.curve(mint), launchpad_config: self.config() }
    }
    fn ix_observe(self, mint: &Address) -> Instruction {
        let mut ix = ix_observe_with(&self.market_accounts(mint));
        ix.program_id = self.program();
        ix
    }
    fn ix_settle(self, mint: &Address) -> Instruction {
        let mut ix = ix_settle_with(&self.market_accounts(mint));
        ix.program_id = self.program();
        ix
    }
    fn ix_claim(self, mint: &Address, owner: &Address) -> Instruction {
        let acc = ClaimAccounts { market: self.market(mint), position: self.position(mint, owner), owner: *owner, owner_signs: true };
        let mut ix = ix_claim_with(&acc);
        ix.program_id = self.program();
        ix
    }
}

/// PLANTED stand-ins of the devnet launchpad (see the file header): the genuine curve of
/// `mint` with the devnet curve bump at offset 146, and the genuine Config, both owned by
/// 4d5n...bfYG at the devnet launchpad's addresses.
fn mirror(env: &mut Env, mint: &Address) {
    let (dev_curve, dev_bump) = pda(&[CURVE_SEED, mint.as_ref()], &DEV_LAUNCHPAD_ID);
    let genuine = env.svm.get_account(&curve_address(mint)).expect("the genuine curve");
    assert_eq!(genuine.owner, LAUNCHPAD_ID);
    let mut data = genuine.data.clone();
    data[146] = dev_bump;
    let stand_in = Account { lamports: genuine.lamports, data, owner: DEV_LAUNCHPAD_ID, executable: false, rent_epoch: u64::MAX };
    env.svm.set_account(dev_curve, stand_in).unwrap();
    let cfg = env.svm.get_account(&LAUNCHPAD_CONFIG).expect("the genuine Config");
    let stand_in = Account { lamports: cfg.lamports, data: cfg.data.clone(), owner: DEV_LAUNCHPAD_ID, executable: false, rent_epoch: u64::MAX };
    env.svm.set_account(DEV_LAUNCHPAD_CONFIG, stand_in).unwrap();
}

#[derive(Clone, Copy)]
enum Kind {
    Market,
    Position(Address),
}

/// (lamports, owner as "this build" or an address, data with this build's own address and
/// bump blanked) of a market or position address of build `b`.
fn normalized(env: &Env, b: Build, mint: &Address, kind: Kind) -> Option<(u64, String, Vec<u8>)> {
    let address = match kind {
        Kind::Market => b.market(mint),
        Kind::Position(bettor) => b.position(mint, &bettor),
    };
    let acc = env.svm.get_account(&address)?;
    if acc.lamports == 0 && acc.data.is_empty() {
        return None;
    }
    let mut data = acc.data.clone();
    let owner = if acc.owner == b.program() {
        match kind {
            Kind::Market => {
                assert_eq!(data.len(), MARKET_SIZE);
                assert_eq!(data[81], b.market_pda(mint).1, "{b:?}: stored market bump");
                data[81] = 0;
            }
            Kind::Position(bettor) => {
                assert_eq!(data.len(), POSITION_SIZE);
                assert_eq!(&data[8..40], b.market(mint).as_ref(), "{b:?}: position.market");
                data[8..40].fill(0);
                assert_eq!(data[88], b.position_pda(mint, &bettor).1, "{b:?}: stored position bump");
                data[88] = 0;
            }
        }
        "this build".to_string()
    } else {
        acc.owner.to_string()
    };
    Some((acc.lamports, owner, data))
}

fn compare_accounts(env: &Env, mint: &Address, bettors: &[Address], label: &str) {
    assert_eq!(
        normalized(env, Build::Default, mint, Kind::Market),
        normalized(env, Build::Devnet, mint, Kind::Market),
        "{label}: the two builds' markets differ"
    );
    for bettor in bettors {
        assert_eq!(
            normalized(env, Build::Default, mint, Kind::Position(*bettor)),
            normalized(env, Build::Devnet, mint, Kind::Position(*bettor)),
            "{label}: the two builds' positions of {bettor} differ"
        );
    }
}

#[derive(Default)]
struct Stats {
    outcomes: BTreeMap<String, usize>,
    max_cu_difference: i64,
    max_cu: u64,
    max_cu_label: String,
}

impl Stats {
    fn count(&mut self, key: String) {
        *self.outcomes.entry(key).or_default() += 1;
    }
}

/// A transaction error as text, with an `account_index` replaced by what that account is for
/// build `b` (the market, a bettor's position, or the address): the two builds' addresses
/// differ, so the same account can sit at another index of their transactions.
fn error_text(e: &TxErr, b: Build, ix: &Instruction, payer: &Address, mint: &Address, bettors: &[Address]) -> String {
    match &e.error {
        TransactionError::InsufficientFundsForRent { account_index } => {
            let address = tx_account_keys(std::slice::from_ref(ix), payer)[*account_index as usize];
            let what = if address == b.market(mint) {
                "the market".to_string()
            } else if let Some(x) = bettors.iter().find(|x| b.position(mint, x) == address) {
                format!("the position of {x}")
            } else {
                address.to_string()
            };
            format!("InsufficientFundsForRent {{ account: {what} }}")
        }
        other => format!("{other:?}"),
    }
}

/// Runs the instruction `make(build)` for both builds, the default first, each in its own
/// transaction paid by `payer`, and requires the same outcome: both refused with the same
/// transaction error, or both accepted with the same events (market address substituted);
/// the payer paid the same; afterwards the market and every position of `mint` are equal.
fn twin(env: &mut Env, label: &str, mint: &Address, payer: &Keypair, bettors: &[Address], make: &dyn Fn(Build) -> Instruction, stats: &mut Stats) -> Result<(), String> {
    mirror(env, mint);
    let mut outs = Vec::new();
    for b in BUILDS {
        let before = balance(env, &payer.pubkey());
        let r = send(env, &[make(b)], payer, &[]);
        let paid = before as i128 - balance(env, &payer.pubkey()) as i128;
        outs.push((r, paid));
    }
    let (rd, pd) = &outs[0];
    let (rv, pv) = &outs[1];
    assert_eq!(pd, pv, "{label}: the payer paid {pd} with the default build and {pv} with the devnet build\n{rd:?}\n{rv:?}");
    let result = match (rd, rv) {
        (Ok(a), Ok(b)) => {
            let ea = dumfun::log_events(a);
            let mut eb = dumfun::log_events(b);
            for ev in eb.iter_mut() {
                assert_eq!(&ev[8..40], Build::Devnet.market(mint).as_ref(), "{label}: devnet event names its market");
                ev[8..40].copy_from_slice(Build::Default.market(mint).as_ref());
            }
            assert_eq!(ea, eb, "{label}: events differ");
            let d = a.compute_units as i64 - b.compute_units as i64;
            if d.abs() > stats.max_cu_difference.abs() {
                stats.max_cu_difference = d;
            }
            // The only expected difference: each build searches the bumps of its own market
            // and position addresses (1,500 units per try) in `bet`. Elsewhere none.
            let expected = if label.ends_with("bet") {
                let p = payer.pubkey();
                let dm = Build::Devnet.market_pda(mint).1 as i64 - Build::Default.market_pda(mint).1 as i64;
                let dp = Build::Devnet.position_pda(mint, &p).1 as i64 - Build::Default.position_pda(mint, &p).1 as i64;
                1_500 * (dm + dp)
            } else {
                0
            };
            if d != expected {
                stats.count(format!("{label} compute-unit difference NOT explained by the bump searches: {d} vs {expected}"));
            }
            if a.compute_units.max(b.compute_units) > stats.max_cu {
                stats.max_cu = a.compute_units.max(b.compute_units);
                stats.max_cu_label = format!("{label}: default {} devnet {}", a.compute_units, b.compute_units);
            }
            stats.count(format!("{label} ok"));
            Ok(())
        }
        (Err(a), Err(b)) => {
            let p = payer.pubkey();
            assert_eq!(
                error_text(a, Build::Default, &make(Build::Default), &p, mint, bettors),
                error_text(b, Build::Devnet, &make(Build::Devnet), &p, mint, bettors),
                "{label}: refused differently\n{a:?}\n{b:?}"
            );
            stats.count(format!("{label} refused {:?}", a.error));
            Err(format!("{:?}", a.error))
        }
        _ => panic!("{label}: one build accepted and the other refused\ndefault: {rd:?}\ndevnet: {rv:?}"),
    };
    compare_accounts(env, mint, bettors, label);
    result
}

/// Deterministic generator (splitmix64).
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
    fn index(&mut self, len: usize) -> usize {
        self.below(len as u64) as usize
    }
}

/// A launch that may fail (e.g. while the launchpad is paused): Some((mint, created_at)).
fn try_launch(env: &mut Env, creator: &Keypair, first_buy: Option<u64>) -> Option<(Address, i64)> {
    let mint_keypair = Keypair::new();
    let mint = mint_keypair.pubkey();
    let ixs = ixs_create_token(&creator.pubkey(), &mint, first_buy);
    send(env, &ixs, creator, &[&mint_keypair]).ok()?;
    Some((mint, curve_fields(env, &mint).created_at))
}

/// Which limit a token has, as a label: created before `OLD_LIMIT_BEFORE` it keeps 24 hours.
fn limit_label(created_at: i64) -> &'static str {
    if created_at < OLD_LIMIT_BEFORE {
        "24 hours"
    } else {
        "7 days"
    }
}

/// Both builds on one two-sided token (bettor 0 YES, bettor 1 NO), settled on the edges of
/// its own limit: for a new token first 24 hours and 60 seconds after creation (too early:
/// the old limit does not apply); then its deadline + 59 (too early) and + 60 (NO).
fn edge_script(env: &mut Env, (mint, created_at): (Address, i64), bettors: &[Keypair], crank: &Keypair, stats: &mut Stats) {
    let keys: Vec<Address> = bettors.iter().map(|k| k.pubkey()).collect();
    for (who, side) in [(0usize, YES), (1, NO)] {
        let bettor = keys[who];
        twin(env, "edge bet", &mint, &bettors[who], &keys, &|b| b.ix_bet(&bettor, &mint, side, 50_000_000), stats).expect("the script's bet");
    }
    let too_early = format!("{:?}", InstructionError::Custom(gm_err::TOO_EARLY));
    let deadline = created_at + outcome_seconds(created_at);
    let mut tries = vec![deadline + SETTLE_GRACE_SECONDS - 1];
    if created_at >= OLD_LIMIT_BEFORE {
        tries.insert(0, created_at + OLD_OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    }
    for at in tries {
        warp_to(env, at);
        let e = twin(env, "edge settle", &mint, crank, &keys, &|b| b.ix_settle(&mint), stats).expect_err("too early");
        assert!(e.contains(&too_early), "settle at {at} (created {created_at}): {e}");
    }
    warp_to(env, deadline + SETTLE_GRACE_SECONDS);
    twin(env, "edge settle", &mint, crank, &keys, &|b| b.ix_settle(&mint), stats).expect("NO at the deadline + 60");
    let m = read_market_at(env, &Build::Default.market(&mint)).unwrap();
    assert_eq!((m.state, m.settled_at), (STATE_NO_WON, deadline + SETTLE_GRACE_SECONDS));
}

/// `before_change`: the clock starts 26 to 36 hours before the change; else where `setup()`
/// starts it. Each run opens with `edge_script` on one token of its kind (in the first case
/// an old one, which ends 2 to 12 hours before the change; in the second a new one), before
/// the random part can pause the launchpad (a pause marks every older token as halted for
/// good). In the first case the random part's first tokens are old ones, later ones new;
/// in the second every token is new.
fn run_differential(seed: u64, steps: usize, before_change: bool) -> Stats {
    let mut env = if before_change { setup_before_change() } else { setup() };
    for a in [DEV_LAUNCHPAD_CONFIG, DEV_PROGRAM_ID] {
        assert!(env.svm.get_account(&a).map_or(true, |x| x.lamports == 0), "nothing genuine lives at {a}");
    }
    env.svm.add_program(DEV_PROGRAM_ID, &devnet_elf()).expect("the devnet binary at the devnet id");
    let base_rent = rent_lamports_per_byte(&env.svm);
    let mut rng = Rng(seed);
    if before_change {
        let start = OLD_LIMIT_BEFORE - OLD_OUTCOME_SECONDS - (2 * 3_600 + rng.below(10 * 3_600)) as i64;
        warp_to(&mut env, start);
    }
    let creator = wallet(&mut env, 200 * SOL);
    let bettors: Vec<Keypair> = (0..6).map(|_| wallet(&mut env, 30 * SOL)).collect();
    let keys: Vec<Address> = bettors.iter().map(|k| k.pubkey()).collect();
    let traders: Vec<Keypair> = (0..2).map(|_| wallet(&mut env, 2_000 * SOL)).collect();
    let crank = wallet(&mut env, 20 * SOL);
    let gifter = wallet(&mut env, 100 * SOL);
    let mut stats = Stats::default();
    let scripted = try_launch(&mut env, &creator, None).expect("the script's launch");
    stats.count(format!("token with the {} limit", limit_label(scripted.1)));
    edge_script(&mut env, scripted, &bettors, &crank, &mut stats);
    if before_change {
        assert!(now(&env) < OLD_LIMIT_BEFORE, "the random part starts before the change");
    }
    let mut mints: Vec<(Address, i64)> = vec![scripted, try_launch(&mut env, &creator, None).expect("first launch")];
    stats.count(format!("token with the {} limit", limit_label(mints[1].1)));
    let mut paused = false;
    let mut held = false;

    let amounts = [
        MIN_BET - 1, MIN_BET, MIN_BET, 20_000_000, 30_000_000, 50_000_000, 50_000_000, 70_000_000, 100_000_000,
        120_000_000, 150_000_000, 240_000_000, 250_000_000, 260_000_000, u64::MAX,
    ];
    let sides = [YES, NO, YES, NO, YES, NO, YES, NO, YES, NO, YES, NO, YES, NO, 0, 3];
    for step in 0..steps {
        let r = rng.below(100);
        if r < 6 && mints.len() < 8 {
            let first_buy = if rng.below(2) == 0 { None } else { Some((1 + rng.below(20)) * SOL) };
            if let Some(m) = try_launch(&mut env, &creator, first_buy) {
                mints.push(m);
                stats.count("launch".into());
                stats.count(format!("token with the {} limit", limit_label(m.1)));
            }
            continue;
        }
        // Mostly one of the two newest tokens, whose markets are still open.
        let pick = if rng.below(10) < 7 { mints.len() - 1 - rng.index(mints.len().min(2)) } else { rng.index(mints.len()) };
        let (mint, _) = mints[pick];
        match r {
            4..=43 => {
                let who = rng.index(bettors.len());
                let side = sides[rng.index(sides.len())];
                let amount = amounts[rng.index(amounts.len())];
                let bettor = keys[who];
                let _ = twin(&mut env, "bet", &mint, &bettors[who], &keys, &|b| b.ix_bet(&bettor, &mint, side, amount), &mut stats);
            }
            44..=51 => {
                let _ = twin(&mut env, "observe", &mint, &crank, &keys, &|b| b.ix_observe(&mint), &mut stats);
            }
            52..=59 => {
                let _ = twin(&mut env, "settle", &mint, &crank, &keys, &|b| b.ix_settle(&mint), &mut stats);
            }
            60..=69 => {
                let who = rng.index(bettors.len());
                let owner = keys[who];
                let _ = twin(&mut env, "claim", &mint, &bettors[who], &keys, &|b| b.ix_claim(&mint, &owner), &mut stats);
            }
            70..=79 => {
                let t = &traders[rng.index(traders.len())];
                let budget = 100_000_000 + rng.below(6 * SOL);
                let ok = send(&mut env, &ixs_buy(&t.pubkey(), &mint, budget, 0), t, &[]).is_ok();
                stats.count(format!("launchpad buy ok={ok}"));
            }
            80..=84 => {
                let t = &traders[rng.index(traders.len())];
                let held_tokens = tokens_of(&env, &t.pubkey(), &mint);
                if held_tokens > 1 {
                    let tokens = held_tokens / (1 + rng.below(4));
                    let ok = send(&mut env, &[ix_sell_tokens(&t.pubkey(), &mint, tokens, 0)], t, &[]).is_ok();
                    stats.count(format!("launchpad sell ok={ok}"));
                }
            }
            85..=92 => {
                let k = rng.below(10);
                if k == 9 {
                    // Onto the edge of a token's own deadline + 60 (one second before or the
                    // second itself), if it is still ahead.
                    let (_, created_at) = mints[rng.index(mints.len())];
                    let edge = created_at + outcome_seconds(created_at) + SETTLE_GRACE_SECONDS - rng.below(2) as i64;
                    if edge > now(&env) {
                        warp_to(&mut env, edge);
                    }
                } else {
                    let s = if k < 7 { 10 + rng.below(900) } else { 900 + rng.below(10_800) };
                    warp_by(&mut env, s);
                }
            }
            93 => {
                let ix = dumfun::ix_set_paused(&env.admin.pubkey(), !paused);
                if send_tx(&mut env.svm, &[ix], &env.admin, &[]).is_ok() {
                    paused = !paused;
                    stats.count(format!("launchpad paused={paused}"));
                }
            }
            94 => {
                let ix = if held {
                    dumfun::ix_release_graduations(&env.admin.pubkey())
                } else {
                    dumfun::ix_hold_graduations(&env.admin.pubkey())
                };
                if send_tx(&mut env.svm, &[ix], &env.admin, &[]).is_ok() {
                    held = !held;
                    stats.count(format!("launchpad hold={held}"));
                }
            }
            95 => {
                let prices = [base_rent, 6_960, 7_500, 2_575];
                let p = prices[rng.index(prices.len())];
                set_rent(&mut env, p);
                stats.count(format!("rent {p}"));
            }
            96 => {
                let t = &traders[rng.index(traders.len())];
                let ok = send(&mut env, &ixs_buy(&t.pubkey(), &mint, 300 * SOL, 0), t, &[]).is_ok();
                stats.count(format!("launchpad sell-out attempt ok={ok}"));
            }
            _ => {
                let gifts = [129_600u64, 1_000_000, 5_000_000];
                let g = gifts[rng.index(gifts.len())];
                let to_position = rng.below(2) == 0;
                let bettor = keys[rng.index(keys.len())];
                let mut results = Vec::new();
                for b in BUILDS {
                    let to = if to_position { b.position(&mint, &bettor) } else { b.market(&mint) };
                    let r = send(&mut env, &[ix_transfer_sol(&gifter.pubkey(), &to, g)], &gifter, &[]);
                    results.push(r.map(|_| ()).map_err(|e| format!("{:?}", e.error)));
                }
                assert_eq!(results[0], results[1], "seed {seed} step {step}: a gift of {g} behaved differently");
                stats.count(format!("gift to_position={to_position} ok={}", results[0].is_ok()));
                compare_accounts(&env, &mint, &keys, "gift");
            }
        }
    }

    // The end: rent back to the sandbox's price, the launchpad running, the clock past every
    // market's own deadline and 60 seconds; settle every market and claim every position, in
    // both builds.
    set_rent(&mut env, base_rent);
    if held {
        send_tx(&mut env.svm, &[dumfun::ix_release_graduations(&env.admin.pubkey())], &env.admin, &[]).expect("release");
    }
    let last_deadline = mints.iter().map(|m| m.1 + outcome_seconds(m.1)).max().unwrap();
    let end = (last_deadline + SETTLE_GRACE_SECONDS + 1).max(now(&env));
    warp_to(&mut env, end);
    for (mint, created_at) in mints.clone() {
        let _ = twin(&mut env, "final settle", &mint, &crank, &keys, &|b| b.ix_settle(&mint), &mut stats);
        if let Some(m) = read_market_at(&env, &Build::Default.market(&mint)) {
            stats.count(format!("final market state {}", m.state));
            stats.count(format!("final market of a token with the {} limit", limit_label(created_at)));
            stats.count(format!("final market state {} of a token with the {} limit", m.state, limit_label(created_at)));
        }
        for (i, owner) in keys.clone().into_iter().enumerate() {
            if balance(&env, &Build::Default.position(&mint, &owner)) > 0 || balance(&env, &Build::Devnet.position(&mint, &owner)) > 0 {
                let _ = twin(&mut env, "final claim", &mint, &bettors[i], &keys, &|b| b.ix_claim(&mint, &owner), &mut stats);
            }
        }
        compare_accounts(&env, &mint, &keys, "the end");
        for owner in &keys {
            for b in BUILDS {
                let left = env.svm.get_account(&b.position(&mint, owner)).filter(|a| a.owner == b.program());
                assert!(left.is_none(), "seed {seed}: a position of {b:?} is still open at the end");
            }
        }
    }
    stats
}

fn report(seed: u64, stats: &Stats) {
    println!(
        "seed {seed}: largest compute-unit difference (default - devnet) {}, most compute units {} ({})",
        stats.max_cu_difference, stats.max_cu, stats.max_cu_label
    );
    for (k, v) in &stats.outcomes {
        println!("seed {seed}: {v:4} x {k}");
    }
}

/// Runs `seeds` (even seeds start before the change of the limit, odd ones after it),
/// prints each seed's outcomes and the totals, and requires that the totals reached every
/// result and every refusal that matters, on tokens of both limits.
fn run_seeds(seeds: std::ops::RangeInclusive<u64>, steps: usize) {
    let mut total = Stats::default();
    for seed in seeds {
        let s = run_differential(0x5EED_0000 + seed, steps, seed % 2 == 0);
        report(seed, &s);
        for (k, v) in s.outcomes {
            *total.outcomes.entry(k).or_default() += v;
        }
        if s.max_cu_difference.abs() > total.max_cu_difference.abs() {
            total.max_cu_difference = s.max_cu_difference;
        }
        if s.max_cu > total.max_cu {
            total.max_cu = s.max_cu;
            total.max_cu_label = format!("seed {seed}, {}", s.max_cu_label);
        }
    }
    report(0, &total);
    let unexplained: Vec<&String> = total.outcomes.keys().filter(|k| k.contains("NOT explained")).collect();
    assert!(unexplained.is_empty(), "compute units differ beyond the bump searches: {unexplained:?}");
    let has = |key: &str| total.outcomes.get(key).copied().unwrap_or(0);
    let starts = |prefix: &str| -> usize { total.outcomes.iter().filter(|(k, _)| k.starts_with(prefix)).map(|(_, v)| *v).sum() };
    assert!(has("bet ok") >= 50 && has("observe ok") >= 3 && has("settle ok") + has("final settle ok") >= 10, "too little accepted");
    assert!(starts("claim ok") + starts("final claim ok") >= 30, "too few claims");
    for state in 1..=4 {
        assert!(has(&format!("final market state {state}")) >= 1, "no market ended in state {state}");
    }
    for code in [2005u32, 6000, 6001, 6004, 6005, 6006, 6007, 6008, 6009, 6010] {
        assert!(has(&format!("bet refused InstructionError(0, Custom({code}))")) >= 1, "no bet was refused with {code}");
    }
    for code in [6011u32, 6004] {
        assert!(has(&format!("settle refused InstructionError(0, Custom({code}))")) >= 1, "no settle was refused with {code}");
    }
    assert!(has("observe refused InstructionError(0, Custom(6013))") >= 1);
    assert!(has("claim refused InstructionError(0, Custom(6012))") >= 1);
    for limit in ["24 hours", "7 days"] {
        assert!(has(&format!("token with the {limit} limit")) >= 2, "too few tokens with the {limit} limit");
        assert!(has(&format!("final market of a token with the {limit} limit")) >= 2, "too few markets of tokens with the {limit} limit");
        assert!(has(&format!("final market state 2 of a token with the {limit} limit")) >= 1, "no NO on a token with the {limit} limit");
    }
}

/// Sound (A-2 strengthened): the devnet binary behaves exactly like the tested default
/// binary over random sequences of real launchpad trades, pauses, holds, rent changes,
/// gifts, clock moves, bets (valid and invalid), observes, settles and claims: same errors,
/// same events, same account bytes and lamports, same payments. Twelve seeds of 500 steps,
/// half of them starting before the change of the limit.
#[test]
fn rv_verify_devnet_binary_matches_default_binary() {
    run_seeds(1..=12, 500);
}
