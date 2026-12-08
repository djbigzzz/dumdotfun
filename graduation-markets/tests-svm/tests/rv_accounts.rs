//! rv_accounts: independent review, lens "accounts and Anchor".
//!
//! Every account of every instruction is passed wrong in every way that seemed promising:
//! wrong flags (writable, signer), missing and extra accounts, short and long instruction
//! data, the same account in two places, the mint as anything, accounts of the wrong kind,
//! `init_if_needed` twice in one transaction, a closed position re-used in the same and in
//! a later transaction, and (planted, see each test) account states that no real
//! transaction can produce. Tests whose name starts with `rv_finding_` PASS WHEN THE
//! PROBLEM EXISTS and say what the right behaviour would be; every other test passes when
//! the attack fails.
//!
//! After the review (1 December 2026): neither finding is a defect of the program, and
//! DESIGN.md now states both (trailing bytes in 2.6; 2005 from a settled market in 2.4,
//! 2.6 and 2.12; a read-only account that `bet` must create in 2.6 and 2.12). The
//! `rv_finding_` tests pin that documented behaviour.
//!
//! Real states are reached with real launchpad transactions. Where bytes are written
//! directly (`plant`), the test says so: only at addresses where nothing genuine lives,
//! for conditions that real transactions cannot reach.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use solana_account::Account;
use solana_instruction_error::InstructionError;

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// A fresh token, created by a throwaway wallet; returns (mint, created_at).
fn launch(env: &mut Env) -> (Address, i64) {
    let creator = wallet(env, 10 * SOL);
    let t = create_token(env, &creator, None);
    (t.mint, t.created_at)
}

/// A stranger sends `lamports` to `to` with a System transfer.
fn gift(env: &mut Env, to: &Address, lamports: u64) {
    let stranger = wallet(env, lamports + SOL);
    send(env, &[ix_transfer_sol(&stranger.pubkey(), to, lamports)], &stranger, &[])
        .unwrap_or_else(|e| panic!("gift failed:\n{e:?}"));
}

type Snapshot = Vec<(Address, Option<(u64, Address, Vec<u8>)>)>;

/// (lamports, owner, data) of each address; `None` for nothing there.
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

/// Sends `ixs` (fee paid by `payer`, extra `signers`), asserts that the transaction failed,
/// that none of the `watch` accounts changed and that the payer lost only the network fee.
fn refused(env: &mut Env, ixs: &[Instruction], payer: &Keypair, signers: &[&Keypair], watch: &[Address]) -> TxErr {
    assert!(!watch.contains(&payer.pubkey()), "the payer is checked separately");
    let before = snapshot(env, watch);
    let payer_before = balance(env, &payer.pubkey());
    let e = match send(env, ixs, payer, signers) {
        Ok(ok) => panic!("expected a refusal, but the transaction succeeded:\n{ok:?}"),
        Err(e) => e,
    };
    assert_eq!(snapshot(env, watch), before, "a refused transaction changes nothing");
    assert_eq!(balance(env, &payer.pubkey()), payer_before - e.fee, "the payer lost only the network fee");
    e
}

/// [`refused`], with custom error `code` raised by a graduation_markets instruction.
fn refused_with(env: &mut Env, ixs: &[Instruction], payer: &Keypair, signers: &[&Keypair], watch: &[Address], code: u32) -> TxErr {
    let e = refused(env, ixs, payer, signers, watch);
    assert_eq!(e.custom_code(), Some(code), "expected {code} ({}), got {:?}\n{e:?}", error_name(code), e.error);
    assert_eq!(failing_program(&e), Some(gm_program_id()), "the error must come from graduation_markets\n{e:?}");
    e
}

/// Puts an account built by hand at `address`. Only ever used at an address where no
/// genuine account lives (checked), for states that real transactions cannot reach.
fn plant(env: &mut Env, address: Address, owner: Address, data: Vec<u8>, lamports: u64) {
    assert_ne!(address, LAUNCHPAD_CONFIG, "never overwrite the launchpad's Config");
    if let Some(existing) = env.svm.get_account(&address) {
        assert!(
            existing.lamports == 0 && existing.data.is_empty(),
            "plant only where nothing lives ({address})"
        );
    }
    env.svm
        .set_account(address, Account { lamports, data, owner, executable: false, rent_epoch: u64::MAX })
        .unwrap_or_else(|e| panic!("cannot plant at {address}: {e}"));
}

/// The accounts a bet on `mint` by `bettor` touches.
fn bet_watch(mint: &Address, bettor: &Address) -> Vec<Address> {
    vec![market_address(mint), position_of(mint, bettor), curve_address(mint), LAUNCHPAD_CONFIG, *bettor]
}

/// A token with a two-sided market: A 0.1 SOL YES, B 0.1 SOL NO (both checked by bet_ok).
fn two_sided(env: &mut Env) -> (Address, Keypair, Keypair) {
    let (mint, _) = launch(env);
    let a = wallet(env, 2 * SOL);
    let b = wallet(env, 2 * SOL);
    warp_by(env, 30);
    bet_ok(env, &a, &mint, YES, SOL / 10);
    bet_ok(env, &b, &mint, NO, SOL / 10);
    (mint, a, b)
}

/// Sells the curve of `mint` out with one real purchase.
fn sell_the_curve_out(env: &mut Env, mint: &Address) {
    let whale = wallet(env, 100 * SOL);
    warp_by(env, 60);
    sell_out(env, &whale, mint);
}

fn instruction_error_of(e: &TxErr) -> InstructionError {
    e.instruction_error().map(|(_, err)| err.clone()).unwrap_or_else(|| panic!("not an instruction error: {e:?}"))
}

// ---------------------------------------------------------------------------------------
// Instruction data
// ---------------------------------------------------------------------------------------

/// FINDING (info): instruction data longer than discriminator + arguments is accepted
/// (DESIGN 2.6 says so since the review). Anchor 0.30.1
/// reads the arguments with `deserialize(&mut &data[..])`, which ignores trailing bytes. A
/// `bet` whose 17 bytes are followed by a second side, `u64::MAX` and 38 more bytes is
/// placed with the first side and amount; `observe`, `settle` and `claim` with bytes after
/// their discriminator work as without them.
///
/// Right behaviour: either refuse data that is not exactly discriminator + arguments
/// (e.g. check `ix_data.len()` in each handler), or write in DESIGN 2.6 that trailing bytes
/// are ignored. Nothing is lost on-chain; it only matters to anyone who relies on "a bet
/// is exactly 17 bytes" (the client's `checkBetTransaction` refuses such a transaction,
/// the program does not).
#[test]
fn rv_finding_trailing_instruction_data_is_accepted() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let a = wallet(&mut env, 2 * SOL);
    let b = wallet(&mut env, 2 * SOL);
    warp_by(&mut env, 30);

    let mut ix = ix_bet(&a.pubkey(), &mint, YES, 100_000_000);
    ix.data.push(NO);
    ix.data.extend_from_slice(&u64::MAX.to_le_bytes());
    ix.data.extend_from_slice(&[0xAB; 38]);
    assert_eq!(ix.data.len(), 64);
    send(&mut env, &[ix], &a, &[]).unwrap_or_else(|e| panic!("bet with trailing bytes:\n{e:?}"));
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool), (100_000_000, 0), "the first side and amount count, the rest is ignored");
    let p = position(&env, &mint, &a.pubkey());
    assert_eq!((p.yes_amount, p.no_amount), (100_000_000, 0));

    let mut ix = ix_bet(&b.pubkey(), &mint, NO, 50_000_000);
    ix.data.extend_from_slice(&[0xFF; 100]);
    send(&mut env, &[ix], &b, &[]).unwrap_or_else(|e| panic!("bet with 100 trailing bytes:\n{e:?}"));
    assert_eq!(market(&env, &mint).no_pool, 50_000_000);

    // observe with trailing bytes marks half.
    let buyer = wallet(&mut env, 60 * SOL);
    warp_by(&mut env, 60);
    buy_until_below(&mut env, &buyer, &mint, MIN_TOKENS_LEFT);
    let mut ix = ix_observe(&mint);
    ix.data.extend_from_slice(&[1, 2, 3]);
    send(&mut env, &[ix], &buyer, &[]).unwrap_or_else(|e| panic!("observe with trailing bytes:\n{e:?}"));
    assert_eq!(market(&env, &mint).half_sold_seen, 1);

    // settle with trailing bytes settles YES after a sell-out.
    sell_the_curve_out(&mut env, &mint);
    let mut ix = ix_settle(&mint);
    ix.data.extend_from_slice(&[9; 8]);
    send(&mut env, &[ix], &buyer, &[]).unwrap_or_else(|e| panic!("settle with trailing bytes:\n{e:?}"));
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);

    // claim with trailing bytes pays as the table says.
    let held = balance(&env, &a.pubkey());
    let rent = balance(&env, &position_of(&mint, &a.pubkey()));
    let mut ix = ix_claim(&mint, &a.pubkey());
    ix.data.extend_from_slice(&[7; 16]);
    let tx = send(&mut env, &[ix], &a, &[]).unwrap_or_else(|e| panic!("claim with trailing bytes:\n{e:?}"));
    assert_eq!(balance(&env, &a.pubkey()), held + 150_000_000 + rent - tx.fee, "0.1 + 0.05");
}

/// Sound: `bet` with its arguments cut short is refused with Anchor's 102 and changes
/// nothing (9 bytes: side only; 16 bytes: side and 7 bytes of the amount).
#[test]
fn rv_short_bet_arguments_are_refused() {
    let mut env = setup();
    let (mint, _) = launch(&mut env);
    let c = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let watch = bet_watch(&mint, &c.pubkey());
    let watch = &watch[..watch.len() - 1];
    for keep in [9usize, 16] {
        let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
        ix.data.truncate(keep);
        refused_with(&mut env, &[ix], &c, &[], watch, gm_err::ANCHOR_INSTRUCTION_DID_NOT_DESERIALIZE);
    }
    bet_ok(&mut env, &c, &mint, YES, MIN_BET);
}

// ---------------------------------------------------------------------------------------
// Missing and extra accounts
// ---------------------------------------------------------------------------------------

/// Sound: each instruction with its account list cut short is refused with Anchor's 3005
/// (AccountNotEnoughKeys) and changes nothing.
#[test]
fn rv_missing_accounts_are_refused() {
    let mut env = setup();
    let (mint, a, _b) = two_sided(&mut env);
    let c = wallet(&mut env, SOL);
    let mut watch = bet_watch(&mint, &c.pubkey());
    watch.pop();
    watch.push(position_of(&mint, &a.pubkey()));
    for keep in [6usize, 5, 4, 1] {
        let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
        ix.accounts.truncate(keep);
        refused_with(&mut env, &[ix], &c, &[], &watch, gm_err::ANCHOR_ACCOUNT_NOT_ENOUGH_KEYS);
    }
    for keep in [2usize, 1, 0] {
        let mut ix = ix_observe(&mint);
        ix.accounts.truncate(keep);
        refused_with(&mut env, &[ix], &c, &[], &watch, gm_err::ANCHOR_ACCOUNT_NOT_ENOUGH_KEYS);
        let mut ix = ix_settle(&mint);
        ix.accounts.truncate(keep);
        refused_with(&mut env, &[ix], &c, &[], &watch, gm_err::ANCHOR_ACCOUNT_NOT_ENOUGH_KEYS);
    }
    sell_the_curve_out(&mut env, &mint);
    settle(&mut env, &c, &mint).expect("settle");
    let mut w2 = watch.clone();
    w2.retain(|x| *x != a.pubkey());
    for keep in [2usize, 1] {
        let mut ix = ix_claim(&mint, &a.pubkey());
        ix.accounts.truncate(keep);
        // With two accounts the owner is missing; the transaction is still signed by a.
        let e = refused(&mut env, &[ix], &a, &[], &w2);
        assert_eq!(e.custom_code(), Some(gm_err::ANCHOR_ACCOUNT_NOT_ENOUGH_KEYS), "{e:?}");
    }
    assert_eq!(claim_ok(&mut env, &a, &mint).0, SOL / 5);
}

/// Sound: extra accounts after the declared ones are ignored. A bet followed by another
/// market, another bettor's position, another curve, the Config again and the bettor again;
/// observe/settle/claim followed by other markets and positions. Each succeeds and none of
/// the extra accounts changes.
#[test]
fn rv_extra_accounts_are_ignored() {
    let mut env = setup();
    let (mint, a, b) = two_sided(&mut env);
    let (other, x, _y) = two_sided(&mut env);
    let c = wallet(&mut env, SOL);
    let extras = vec![
        market_address(&other),
        position_of(&other, &x.pubkey()),
        position_of(&mint, &a.pubkey()),
        curve_address(&other),
        LAUNCHPAD_CONFIG,
    ];
    let before = snapshot(&env, &extras);

    let mut ix = ix_bet(&c.pubkey(), &mint, YES, MIN_BET);
    for e in &extras {
        ix.accounts.push(AccountMeta::new(*e, false));
    }
    ix.accounts.push(AccountMeta::new(c.pubkey(), true));
    send(&mut env, &[ix], &c, &[]).unwrap_or_else(|e| panic!("bet with extra accounts:\n{e:?}"));
    assert_eq!(position(&env, &mint, &c.pubkey()).yes_amount, MIN_BET);
    assert_eq!(market(&env, &mint).yes_pool, SOL / 10 + MIN_BET);

    let buyer = wallet(&mut env, 60 * SOL);
    warp_by(&mut env, 60);
    buy_until_below(&mut env, &buyer, &mint, MIN_TOKENS_LEFT);
    let mut ix = ix_observe(&mint);
    for e in &extras {
        ix.accounts.push(AccountMeta::new(*e, false));
    }
    send(&mut env, &[ix], &buyer, &[]).unwrap_or_else(|e| panic!("observe with extras:\n{e:?}"));
    sell_the_curve_out(&mut env, &mint);
    let mut ix = ix_settle(&mint);
    for e in &extras {
        ix.accounts.push(AccountMeta::new(*e, false));
    }
    send(&mut env, &[ix], &buyer, &[]).unwrap_or_else(|e| panic!("settle with extras:\n{e:?}"));
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    // Snapshot of the extras, except A's position of `mint`, which A is about to claim.
    let extras2: Vec<Address> = extras.iter().copied().filter(|e| *e != position_of(&mint, &a.pubkey())).collect();
    let before2 = snapshot(&env, &extras2);
    let mut ix = ix_claim(&mint, &b.pubkey());
    for e in &extras {
        ix.accounts.push(AccountMeta::new(*e, false));
    }
    send(&mut env, &[ix], &b, &[]).unwrap_or_else(|e| panic!("claim with extras:\n{e:?}"));
    assert!(try_position(&env, &mint, &b.pubkey()).is_none(), "B's own position is closed");
    assert!(try_position(&env, &mint, &a.pubkey()).is_some(), "A's position, passed as an extra, is untouched");
    assert_eq!(snapshot(&env, &extras2), before2, "no extra account changed");
    let _ = before;
}

// ---------------------------------------------------------------------------------------
// Writable and signer flags
// ---------------------------------------------------------------------------------------

/// Sound, with one error-code note. Each writable account passed read-only is refused:
/// existing market, position or bettor in `bet`, the market in `observe` and `settle`, the
/// market, position or owner in `claim`: Anchor's 2000. On a NEW market, a read-only
/// market or bettor fails earlier, inside Anchor's account creation, with the runtime's
/// PrivilegeEscalation (not 2000): DESIGN 2.6 lists writability (2000) among Anchor's
/// checks, which is true only when nothing has to be created. A bettor or owner that is not
/// the fee payer is needed for those cases (the fee payer is always writable).
/// The read-only accounts (curve, Config) passed WRITABLE are accepted and never written.
#[test]
fn rv_writable_flags_are_enforced() {
    let mut env = setup();
    let (mint, a, b) = two_sided(&mut env);
    let sponsor = wallet(&mut env, 10 * SOL);
    let watch = vec![market_address(&mint), position_of(&mint, &a.pubkey()), curve_address(&mint), LAUNCHPAD_CONFIG];

    // bet into an existing market and position
    for (slot, what) in [(4usize, "market"), (5, "position")] {
        let mut ix = ix_bet(&a.pubkey(), &mint, YES, MIN_BET);
        ix.accounts[slot].is_writable = false;
        let e = refused_with(&mut env, &[ix], &a, &[], &watch, gm_err::ANCHOR_CONSTRAINT_MUT);
        println!("bet, existing {what} read-only: {:?}", e.error);
    }
    let mut ix = ix_bet(&a.pubkey(), &mint, YES, MIN_BET);
    ix.accounts[0].is_writable = false;
    let mut w = watch.clone();
    w.push(a.pubkey());
    refused_with(&mut env, &[ix], &sponsor, &[&a], &w, gm_err::ANCHOR_CONSTRAINT_MUT);

    // bet that has to create the market: read-only market, then read-only bettor
    let (fresh, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let c = wallet(&mut env, SOL);
    let wf = bet_watch(&fresh, &c.pubkey());
    let mut ix = ix_bet(&c.pubkey(), &fresh, YES, MIN_BET);
    ix.accounts[4].is_writable = false;
    let e = refused(&mut env, &[ix], &sponsor, &[&c], &wf);
    assert_eq!(instruction_error_of(&e), InstructionError::PrivilegeEscalation, "{e:?}");
    let mut ix = ix_bet(&c.pubkey(), &fresh, YES, MIN_BET);
    ix.accounts[0].is_writable = false;
    let e = refused(&mut env, &[ix], &sponsor, &[&c], &wf);
    assert_eq!(instruction_error_of(&e), InstructionError::PrivilegeEscalation, "{e:?}");
    let mut ix = ix_bet(&c.pubkey(), &fresh, YES, MIN_BET);
    ix.accounts[5].is_writable = false;
    let e = refused(&mut env, &[ix], &sponsor, &[&c], &wf);
    assert_eq!(instruction_error_of(&e), InstructionError::PrivilegeEscalation, "{e:?}");

    // curve and Config passed writable: accepted, not written
    let mut ix = ix_bet(&a.pubkey(), &mint, YES, MIN_BET);
    ix.accounts[2].is_writable = true;
    ix.accounts[3].is_writable = true;
    let launchpad_before = snapshot(&env, &[curve_address(&mint), LAUNCHPAD_CONFIG]);
    send(&mut env, &[ix], &a, &[]).unwrap_or_else(|e| panic!("bet with writable curve/config:\n{e:?}"));
    assert_eq!(snapshot(&env, &[curve_address(&mint), LAUNCHPAD_CONFIG]), launchpad_before);

    // observe and settle with a read-only market: 2000 before any other check
    let mut ix = ix_observe(&mint);
    ix.accounts[0].is_writable = false;
    refused_with(&mut env, &[ix], &sponsor, &[], &watch, gm_err::ANCHOR_CONSTRAINT_MUT);
    let mut ix = ix_settle(&mint);
    ix.accounts[0].is_writable = false;
    refused_with(&mut env, &[ix], &sponsor, &[], &watch, gm_err::ANCHOR_CONSTRAINT_MUT);

    // claim with each of its three accounts read-only
    sell_the_curve_out(&mut env, &mint);
    let mut ix = ix_settle(&mint);
    ix.accounts[1].is_writable = true;
    ix.accounts[2].is_writable = true;
    send(&mut env, &[ix], &sponsor, &[]).expect("settle with writable curve and config");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    for slot in [0usize, 1, 2] {
        let mut ix = ix_claim(&mint, &a.pubkey());
        ix.accounts[slot].is_writable = false;
        refused_with(&mut env, &[ix], &sponsor, &[&a], &w, gm_err::ANCHOR_CONSTRAINT_MUT);
    }
    claim_ok(&mut env, &a, &mint);
    claim_ok(&mut env, &b, &mint);
}

// ---------------------------------------------------------------------------------------
// The same account in two places, and the mint as anything
// ---------------------------------------------------------------------------------------

/// Sound: the mint as anything. A bet whose `mint` is the bettor himself, an existing
/// market, a genuine curve, the launchpad's Config, the all-zero address (the System
/// program, which is also the "fresh" sentinel of Market.mint), this program, the
/// launchpad program or another bettor's position; with the market and position derived
/// for that "mint" (so the address checks pass) and as curve either the genuine curve of
/// a real token or the curve address of the fake mint. Every one is refused with
/// InvalidCurve (6002) and creates nothing.
#[test]
fn rv_mint_as_anything_is_refused() {
    let mut env = setup();
    let (real, a, _b) = two_sided(&mut env);
    let c = wallet(&mut env, 2 * SOL);
    let fakes = [
        ("the bettor himself", c.pubkey()),
        ("an existing market", market_address(&real)),
        ("a genuine curve", curve_address(&real)),
        ("the launchpad's Config", LAUNCHPAD_CONFIG),
        ("the all-zero address (System program)", SYSTEM_PROGRAM_ID),
        ("this program", gm_program_id()),
        ("the launchpad program", LAUNCHPAD_ID),
        ("another bettor's position", position_of(&real, &a.pubkey())),
    ];
    for (what, fake) in fakes {
        for curve in [curve_address(&real), curve_address(&fake)] {
            let accounts = BetAccounts { bonding_curve: curve, ..BetAccounts::standard(&c.pubkey(), &fake) };
            let watch = vec![
                accounts.market,
                accounts.position,
                market_address(&real),
                curve_address(&real),
                LAUNCHPAD_CONFIG,
                position_of(&real, &a.pubkey()),
            ];
            let e = refused_with(&mut env, &[ix_bet_with(&accounts, YES, MIN_BET)], &c, &[], &watch, gm_err::INVALID_CURVE);
            println!("mint = {what}, curve {curve}: refused with {:?}", e.custom_code());
            assert_eq!(balance(&env, &accounts.market), 0, "{what}: no market was created");
        }
    }
    bet_ok(&mut env, &c, &real, YES, MIN_BET);
}

/// Sound: wrong accounts in the other places of `bet`. As the curve: the market, a
/// position, the mint, the bettor, the launchpad program (6002). As the Config: the market,
/// a position, the mint, the bettor, the launchpad program, the curve (6003). As the
/// market: a position, the curve, the Config, the bettor (2006). As the position: the
/// market, the bettor, the curve (2006). Nothing changes.
#[test]
fn rv_bet_with_wrong_accounts_in_each_place_is_refused() {
    let mut env = setup();
    let (mint, a, _b) = two_sided(&mut env);
    let c = wallet(&mut env, 2 * SOL);
    let me = c.pubkey();
    let std = BetAccounts::standard(&me, &mint);
    let pos_a = position_of(&mint, &a.pubkey());
    let watch = vec![std.market, std.position, pos_a, std.bonding_curve, LAUNCHPAD_CONFIG, mint];

    for wrong in [std.market, pos_a, mint, me, LAUNCHPAD_ID] {
        let acc = BetAccounts { bonding_curve: wrong, ..std };
        refused_with(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[], &watch, gm_err::INVALID_CURVE);
    }
    for wrong in [std.market, pos_a, mint, me, LAUNCHPAD_ID, std.bonding_curve] {
        let acc = BetAccounts { launchpad_config: wrong, ..std };
        refused_with(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[], &watch, gm_err::INVALID_CONFIG);
    }
    for wrong in [pos_a, std.bonding_curve, LAUNCHPAD_CONFIG, me] {
        let acc = BetAccounts { market: wrong, ..std };
        refused_with(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[], &watch, gm_err::ANCHOR_CONSTRAINT_SEEDS);
    }
    for wrong in [std.market, me, std.bonding_curve] {
        let acc = BetAccounts { position: wrong, ..std };
        refused_with(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[], &watch, gm_err::ANCHOR_CONSTRAINT_SEEDS);
    }
    bet_ok(&mut env, &c, &mint, YES, MIN_BET);
}

/// Sound: wrong accounts in `observe` and `settle` (market open, curve past half, so a
/// genuine observe would mark): as the market the curve, the Config, the mint (3007), a
/// market address with nothing there (3012); as the curve the market, the Config, with the
/// Config also in its own place (same account twice) (6002); as the Config the market, and
/// the genuine curve with the curve also in its own place (6003). And in `claim`, after
/// settlement: a position as the market (3002), the owner's wallet or the curve as the
/// position (3007), the curve as the market (3007).
#[test]
fn rv_observe_settle_claim_with_wrong_accounts_are_refused() {
    let mut env = setup();
    let (mint, a, b) = two_sided(&mut env);
    let (nobody, _) = launch(&mut env);
    let crank = wallet(&mut env, 60 * SOL);
    warp_by(&mut env, 60);
    buy_until_below(&mut env, &crank, &mint, MIN_TOKENS_LEFT);
    let std = MarketAccounts::standard(&mint);
    let watch = vec![std.market, std.bonding_curve, LAUNCHPAD_CONFIG, position_of(&mint, &a.pubkey())];

    let cases: Vec<(MarketAccounts, u32)> = vec![
        (MarketAccounts { market: std.bonding_curve, ..std }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
        (MarketAccounts { market: LAUNCHPAD_CONFIG, ..std }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
        (MarketAccounts { market: mint, ..std }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
        (MarketAccounts { market: market_address(&nobody), ..std }, gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        (MarketAccounts { bonding_curve: std.market, ..std }, gm_err::INVALID_CURVE),
        (MarketAccounts { bonding_curve: LAUNCHPAD_CONFIG, ..std }, gm_err::INVALID_CURVE),
        (MarketAccounts { launchpad_config: std.market, ..std }, gm_err::INVALID_CONFIG),
        (MarketAccounts { launchpad_config: std.bonding_curve, ..std }, gm_err::INVALID_CONFIG),
    ];
    for (acc, code) in &cases {
        refused_with(&mut env, &[ix_observe_with(acc)], &crank, &[], &watch, *code);
    }
    observe(&mut env, &crank, &mint).expect("the genuine observe marks half");
    sell_the_curve_out(&mut env, &mint);
    for (acc, code) in &cases {
        refused_with(&mut env, &[ix_settle_with(acc)], &crank, &[], &watch, *code);
    }
    settle(&mut env, &crank, &mint).expect("the genuine settle");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);

    let mut w = watch.clone();
    w.push(position_of(&mint, &b.pubkey()));
    let std_c = ClaimAccounts::standard(&mint, &a.pubkey());
    let claim_cases: Vec<(ClaimAccounts, u32)> = vec![
        (ClaimAccounts { market: position_of(&mint, &b.pubkey()), ..std_c }, gm_err::ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH),
        (ClaimAccounts { market: curve_address(&mint), ..std_c }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
        (ClaimAccounts { position: curve_address(&mint), ..std_c }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
        (ClaimAccounts { position: b.pubkey(), ..std_c }, gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM),
    ];
    for (acc, code) in claim_cases {
        refused_with(&mut env, &[ix_claim_with(&acc)], &a, &[], &w, code);
    }
    assert_eq!(claim_ok(&mut env, &a, &mint).0, SOL / 5);
}

// ---------------------------------------------------------------------------------------
// init_if_needed: twice in one transaction, and after a close
// ---------------------------------------------------------------------------------------

/// Sound: `init_if_needed` twice in one transaction. On a new market, one transaction with
/// C's YES bet (creates market and position), C's NO bet (finds both) and D's YES bet
/// (finds the market, creates D's position): the market is created once, C pays its cost
/// once, every pool and amount is right. A second transaction whose second bet breaks the
/// wallet cap is refused as a whole: the market the first bet created is gone again.
#[test]
fn rv_init_if_needed_twice_in_one_transaction() {
    let mut env = setup();
    let (mint, created_at) = launch(&mut env);
    let c = wallet(&mut env, 2 * SOL);
    let d = wallet(&mut env, 2 * SOL);
    warp_by(&mut env, 30);
    let market_cost = market_creation_cost(&env);
    let rent = position_rent(&env);
    let (c0, d0) = (balance(&env, &c.pubkey()), balance(&env, &d.pubkey()));
    let ixs = [
        ix_bet(&c.pubkey(), &mint, YES, 100_000_000),
        ix_bet(&c.pubkey(), &mint, NO, 50_000_000),
        ix_bet(&d.pubkey(), &mint, YES, 100_000_000),
    ];
    let tx = send(&mut env, &ixs, &c, &[&d]).unwrap_or_else(|e| panic!("three bets in one tx:\n{e:?}"));
    let m = market(&env, &mint);
    assert_eq!((m.yes_pool, m.no_pool, m.created_at, m.state), (200_000_000, 50_000_000, created_at, STATE_OPEN));
    assert_eq!(m.mint, mint);
    assert_eq!(m.bump, market_bump(&mint));
    let pc = position(&env, &mint, &c.pubkey());
    assert_eq!((pc.yes_amount, pc.no_amount), (100_000_000, 50_000_000));
    let pd = position(&env, &mint, &d.pubkey());
    assert_eq!((pd.yes_amount, pd.no_amount), (100_000_000, 0));
    assert_eq!(balance(&env, &market_address(&mint)), market_cost + 250_000_000);
    assert_eq!(c0 - balance(&env, &c.pubkey()), 150_000_000 + market_cost + rent + tx.fee);
    assert_eq!(d0 - balance(&env, &d.pubkey()), 100_000_000 + rent);

    let (mint2, _) = launch(&mut env);
    warp_by(&mut env, 30);
    let watch = vec![market_address(&mint2), position_of(&mint2, &c.pubkey())];
    let ixs = [ix_bet(&c.pubkey(), &mint2, YES, 200_000_000), ix_bet(&c.pubkey(), &mint2, YES, 100_000_000)];
    let e = refused_with(&mut env, &ixs, &c, &[], &watch, gm_err::WALLET_CAP_REACHED);
    assert_eq!(e.instruction_error().map(|x| x.0), Some(1), "the second bet failed");
    assert!(try_market(&env, &mint2).is_none(), "the market created by the first bet was rolled back");
}

/// Sound: a closed position cannot be created again, nor claimed twice, in the same or a
/// later transaction. A one-sided market, cancelled. In ONE transaction: claim then a new
/// bet (the bet's init_if_needed re-creates the position, then MarketNotOpen undoes
/// everything, the claim included); claim twice (3012); claim, SOL sent to the closed
/// address, claim (3007). Then the claim alone pays once; a later bet is refused with
/// MarketNotOpen and leaves the address empty; SOL sent there does not change that.
#[test]
fn rv_closed_position_cannot_be_recreated_or_claimed_twice() {
    let mut env = setup();
    let (mint, created_at) = launch(&mut env);
    let a = wallet(&mut env, 2 * SOL);
    warp_by(&mut env, 30);
    bet_ok(&mut env, &a, &mint, YES, SOL / 10);
    warp_to(&mut env, created_at + BETTING_SECONDS);
    let crank = wallet(&mut env, SOL);
    settle(&mut env, &crank, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_CANCELLED_ONE_SIDED);
    let pos = position_of(&mint, &a.pubkey());
    let watch = vec![market_address(&mint), pos];

    let e = refused_with(
        &mut env,
        &[ix_claim(&mint, &a.pubkey()), ix_bet(&a.pubkey(), &mint, YES, MIN_BET)],
        &a,
        &[],
        &watch,
        gm_err::MARKET_NOT_OPEN,
    );
    assert_eq!(e.instruction_error().map(|x| x.0), Some(1));
    let e = refused_with(
        &mut env,
        &[ix_claim(&mint, &a.pubkey()), ix_claim(&mint, &a.pubkey())],
        &a,
        &[],
        &watch,
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    );
    assert_eq!(e.instruction_error().map(|x| x.0), Some(1));
    let e = refused_with(
        &mut env,
        &[ix_claim(&mint, &a.pubkey()), ix_transfer_sol(&a.pubkey(), &pos, SOL / 2), ix_claim(&mint, &a.pubkey())],
        &a,
        &[],
        &watch,
        gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM,
    );
    assert_eq!(e.instruction_error().map(|x| x.0), Some(2));

    assert_eq!(claim_ok(&mut env, &a, &mint).0, SOL / 10);
    let watch_after = vec![market_address(&mint), pos];
    refused_with(&mut env, &[ix_bet(&a.pubkey(), &mint, YES, MIN_BET)], &a, &[], &watch_after, gm_err::MARKET_NOT_OPEN);
    assert_eq!(balance(&env, &pos), 0);
    gift(&mut env, &pos, SOL);
    refused_with(&mut env, &[ix_bet(&a.pubkey(), &mint, YES, MIN_BET)], &a, &[], &watch_after, gm_err::MARKET_NOT_OPEN);
    let acc = env.svm.get_account(&pos).expect("the gift is there");
    assert_eq!((acc.owner, acc.data.len(), acc.lamports), (SYSTEM_PROGRAM_ID, 0, SOL));
    assert_eq!(market(&env, &mint).paid_out, SOL / 10, "paid once");
}

// ---------------------------------------------------------------------------------------
// The curve check's bump byte, and account states no real transaction can produce
// ---------------------------------------------------------------------------------------

/// Sound, and shows exactly what is checked (DESIGN 2.5, point 5): the curve check derives
/// the address with the bump byte stored at offset 146 and does not require it to be the
/// canonical bump. PLANTED (unreachable with the real launchpad, which creates every
/// BondingCurve with Anchor's `init` at the canonical bump): a launchpad-owned copy of a
/// genuine curve, rewritten for a mint that was never launched and put at a NON-canonical
/// address of that mint, with that bump stored, is accepted by `bet`; the same bytes with
/// the canonical bump stored, at the non-canonical address, are refused (6002).
#[test]
fn rv_curve_check_trusts_the_stored_bump_not_the_canonical_one() {
    let mut env = setup();
    let (real, _) = launch(&mut env);
    let c = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    // A never-launched mint whose curve seeds have a valid non-canonical bump.
    let (fake_mint, canonical, other_bump, other_address) = loop {
        let m = Keypair::new().pubkey();
        let (_, canon) = pda(&[CURVE_SEED, m.as_ref()], &LAUNCHPAD_ID);
        let found = (0..canon).rev().find_map(|b| {
            Address::create_program_address(&[CURVE_SEED, m.as_ref(), &[b]], &LAUNCHPAD_ID).ok().map(|a| (b, a))
        });
        if let Some((b, a)) = found {
            break (m, canon, b, a);
        }
    };
    assert_ne!(other_bump, canonical);
    let mut bytes = account_data(&env.svm, &curve_address(&real)).unwrap();
    bytes[8..40].copy_from_slice(fake_mint.as_ref());

    bytes[146] = canonical;
    let lamports = rent_for(&env, bytes.len());
    plant(&mut env, other_address, LAUNCHPAD_ID, bytes.clone(), lamports);
    let acc = BetAccounts { bonding_curve: other_address, ..BetAccounts::standard(&c.pubkey(), &fake_mint) };
    let watch = vec![acc.market, acc.position, other_address];
    refused_with(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[], &watch, gm_err::INVALID_CURVE);

    bytes[146] = other_bump;
    let mut a = env.svm.get_account(&other_address).unwrap();
    a.data = bytes;
    env.svm.set_account(other_address, a).unwrap();
    send(&mut env, &[ix_bet_with(&acc, YES, MIN_BET)], &c, &[])
        .unwrap_or_else(|e| panic!("a curve at a non-canonical address with its bump stored:\n{e:?}"));
    assert_eq!(market(&env, &fake_mint).yes_pool, MIN_BET);
    println!("non-canonical bump {other_bump} (canonical {canonical}) accepted, as DESIGN 2.5 point 5 says");
}

/// Sound, fail-closed: PLANTED states that no real transaction can produce at a market
/// address (only this program can sign for it): a System account WITH data, an account of
/// another program, a program-owned account with a wrong discriminator, with too few bytes
/// and with too many bytes. A bet is refused in each case and nothing changes. (System's
/// "account already in use" is custom error 0; Anchor's 3007, 3002, 3003, 2019.)
#[test]
fn rv_unreachable_states_at_a_market_address_fail_closed() {
    let mut env = setup();
    let c = wallet(&mut env, 2 * SOL);
    // The bytes of a genuine market, made by a real bet.
    let good = {
        let (m, _) = launch(&mut env);
        warp_by(&mut env, 30);
        bet_ok(&mut env, &c, &m, YES, MIN_BET);
        account_data(&env.svm, &market_address(&m)).unwrap()
    };
    let mut wrong_disc = good.clone();
    wrong_disc[0] ^= 1;
    let mut longer = good.clone();
    longer.extend_from_slice(&[0u8; 8]);
    let cases: Vec<(&str, Address, Vec<u8>, Option<u32>)> = vec![
        ("System account with data", SYSTEM_PROGRAM_ID, vec![1u8; 10], Some(0)),
        ("account of another program", Keypair::new().pubkey(), good.clone(), Some(gm_err::ANCHOR_ACCOUNT_OWNED_BY_WRONG_PROGRAM)),
        ("wrong discriminator", gm_program_id(), wrong_disc, Some(gm_err::ANCHOR_ACCOUNT_DISCRIMINATOR_MISMATCH)),
        ("100 bytes", gm_program_id(), good[..100].to_vec(), Some(gm_err::ANCHOR_ACCOUNT_DID_NOT_DESERIALIZE)),
        ("120 bytes", gm_program_id(), longer, Some(2019)),
    ];
    for (what, owner, data, code) in cases {
        let (mint, _) = launch(&mut env);
        warp_by(&mut env, 30);
        let lamports = rent_for(&env, data.len()).max(MARKET_RESERVE);
        plant(&mut env, market_address(&mint), owner, data, lamports);
        let watch = vec![market_address(&mint), position_of(&mint, &c.pubkey())];
        let e = refused(&mut env, &[ix_bet(&c.pubkey(), &mint, YES, MIN_BET)], &c, &[], &watch);
        println!("{what}: {:?}", e.error);
        assert_eq!(e.custom_code(), code, "{what}: {e:?}");
    }
}

// ---------------------------------------------------------------------------------------
// Wrong error code on a settled market after a rent rise
// ---------------------------------------------------------------------------------------

/// FINDING (low, wrong error code / misleading document; DESIGN 2.4, 2.6 and 2.12 are
/// corrected since). At the review DESIGN 2.6 said that "a bet on a settled market gets
/// MarketNotOpen whatever else has closed its betting", and 2.4 that
/// after a rise of the rent price "new bettors ... are not affected". But `bet` declares
/// the market `init_if_needed`, and Anchor checks an EXISTING account for rent exemption
/// before the handler runs. A settled market whose winners have claimed holds only
/// MARKET_RESERVE plus dust; above 6,960 lamports per byte that is below the rent-exempt
/// minimum of 112 bytes, so every bet on it, also from a wallet that never bet there, is
/// refused with Anchor's 2005 (ConstraintRentExempt) instead of 6004 (MarketNotOpen).
/// Nothing is lost (the bet would be refused anyway); a page or crank that maps 6004 to
/// "market settled" shows "rent" instead.
///
/// Right behaviour: MarketNotOpen, or DESIGN saying that 2005 can also come from the
/// market account above 6,960 lamports per byte.
#[test]
fn rv_finding_bet_on_a_settled_market_after_rent_rise_gives_2005_not_market_not_open() {
    let mut env = setup();
    let (mint, a, b) = two_sided(&mut env);
    sell_the_curve_out(&mut env, &mint);
    let crank = wallet(&mut env, SOL);
    settle(&mut env, &crank, &mint).expect("settle");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);
    claim_ok(&mut env, &a, &mint);
    assert_eq!(balance(&env, &market_address(&mint)), MARKET_RESERVE, "only the reserve is left");

    // At 5,080 lamports per byte a stranger's bet gets the documented MarketNotOpen.
    let stranger = wallet(&mut env, SOL);
    let watch = bet_watch(&mint, &stranger.pubkey());
    let watch = &watch[..watch.len() - 1];
    refused_with(&mut env, &[ix_bet(&stranger.pubkey(), &mint, NO, MIN_BET)], &stranger, &[], watch, gm_err::MARKET_NOT_OPEN);

    // Above 6,960 lamports per byte the same bet gets Anchor's 2005.
    set_rent_lamports_per_byte(&mut env.svm, 7_500);
    assert!(rent_for(&env, MARKET_SIZE) > MARKET_RESERVE);
    refused_with(
        &mut env,
        &[ix_bet(&stranger.pubkey(), &mint, NO, MIN_BET)],
        &stranger,
        &[],
        watch,
        gm_err::ANCHOR_CONSTRAINT_RENT_EXEMPT,
    );
    // B (a loser who has not claimed) is not affected: his claim still works.
    assert_eq!(claim_ok(&mut env, &b, &mint).0, 0);
}
