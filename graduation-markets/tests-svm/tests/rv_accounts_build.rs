//! rv_accounts_build: independent review, lens "accounts and Anchor", the build itself.
//!
//! Which program id and which launchpad addresses the two binaries really contain, and what
//! happens when a build runs at the other build's address. Reads
//! `../target/deploy/graduation_markets.so` (default build, the one every other test runs)
//! and `../target/deploy-devnet/graduation_markets.so` (the devnet build, the file that
//! would be deployed to devnet). Nothing is built.
//!
//! The devnet launchpad (4d5n...bfYG) is not in the sandbox. Where the devnet build has to
//! read launchpad accounts, copies of the sandbox's genuine curve and Config are PLANTED at
//! the devnet addresses (owned by 4d5n...bfYG, where nothing genuine lives in the sandbox):
//! stand-ins for the devnet launchpad, said so at each use.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use solana_account::Account;

const DEV_PROGRAM_ID: Address = Address::from_str_const("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");
const DEV_LAUNCHPAD_ID: Address = Address::from_str_const("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");
const DEV_LAUNCHPAD_CONFIG: Address = Address::from_str_const("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");
const DEFAULT_PROGRAM_ID: Address = Address::from_str_const("GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao");

/// The devnet build (gm::devnet_program_elf): stops with the build command when the file
/// is missing or was not rebuilt after the last change.
fn devnet_elf() -> Vec<u8> {
    devnet_program_elf()
}

fn windows_equal(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

/// The 64-bit immediates of all SBF `lddw` instructions (opcode 0x18, 16 bytes, the value
/// split into the 4-byte immediates at +4 and +12), at 8-byte alignment.
fn lddw_values(elf: &[u8]) -> Vec<[u8; 8]> {
    let mut out = Vec::new();
    let mut off = 0;
    while off + 16 <= elf.len() {
        if elf[off] == 0x18 && elf[off + 8] == 0 {
            let mut v = [0u8; 8];
            v[..4].copy_from_slice(&elf[off + 4..off + 8]);
            v[4..].copy_from_slice(&elf[off + 12..off + 16]);
            out.push(v);
        }
        off += 8;
    }
    out
}

/// How often the 32 bytes of `key` appear as one piece; how often any of its four 8-byte
/// quarters appears as 8 plain bytes; how often a quarter is loaded by an `lddw`.
fn occurrences(elf: &[u8], key: &Address) -> (usize, usize, usize) {
    let k: &[u8] = key.as_ref();
    let whole = windows_equal(elf, k);
    let quarters = (0..4).map(|i| windows_equal(elf, &k[i * 8..i * 8 + 8])).sum();
    let lddw = lddw_values(elf);
    let loaded = (0..4).map(|i| lddw.iter().filter(|v| v[..] == k[i * 8..i * 8 + 8]).count()).sum();
    (whole, quarters, loaded)
}

fn with_program(mut ix: Instruction, program_id: Address) -> Instruction {
    ix.program_id = program_id;
    ix
}

fn market_under(program_id: &Address, mint: &Address) -> Address {
    pda(&[MARKET_SEED, mint.as_ref()], program_id).0
}

fn position_under(program_id: &Address, market: &Address, bettor: &Address) -> Address {
    pda(&[POSITION_SEED, market.as_ref(), bettor.as_ref()], program_id).0
}

/// A bet sent to `program_id` with the market and position derived under it.
fn ix_bet_under(program_id: Address, bettor: &Address, mint: &Address, curve: Address, config: Address, side: u8, amount: u64) -> Instruction {
    let market = market_under(&program_id, mint);
    let accounts = BetAccounts {
        bettor: *bettor,
        mint: *mint,
        bonding_curve: curve,
        launchpad_config: config,
        market,
        position: position_under(&program_id, &market, bettor),
        system_program: SYSTEM_PROGRAM_ID,
    };
    with_program(ix_bet_with(&accounts, side, amount), program_id)
}

fn fails_4100(result: TxResult, what: &str) -> TxErr {
    match result {
        Ok(ok) => panic!("{what}: expected 4100 (DeclaredProgramIdMismatch), but it succeeded:\n{ok:?}"),
        Err(e) => {
            assert_eq!(e.custom_code(), Some(gm_err::ANCHOR_DECLARED_PROGRAM_ID_MISMATCH), "{what}: {e:?}");
            e
        }
    }
}

fn fails_from(result: TxResult, program_id: Address, code: u32, what: &str) -> TxErr {
    match result {
        Ok(ok) => panic!("{what}: expected {code}, but it succeeded:\n{ok:?}"),
        Err(e) => {
            assert_eq!(e.custom_code(), Some(code), "{what}: {e:?}");
            assert_eq!(failing_program(&e), Some(program_id), "{what}: {e:?}");
            e
        }
    }
}

/// Sound: each binary holds its own three addresses and nothing of the other build's. The
/// default build (the tested one): GUXZ...H2ao, 9VGp...PE49 and 2abT...ez2U each as 32
/// plain bytes, and not one 8-byte quarter of 7zge...35GJ, 4d5n...bfYG or FhpZ...Zkr
/// anywhere in the file. The devnet build: the reverse. Both Config addresses are the
/// "config" PDAs of their launchpads.
#[test]
fn rv_build_each_binary_holds_only_its_own_addresses() {
    let default = program_elf().to_vec();
    let devnet = devnet_elf();
    println!("default build: {} bytes, SHA-256 {}", default.len(), sha256_hex(&default));
    println!("devnet build:  {} bytes, SHA-256 {}", devnet.len(), sha256_hex(&devnet));
    assert_eq!(pda(&[b"config"], &LAUNCHPAD_ID).0, LAUNCHPAD_CONFIG);
    assert_eq!(pda(&[b"config"], &DEV_LAUNCHPAD_ID).0, DEV_LAUNCHPAD_CONFIG);
    assert_eq!(gm_program_id(), DEFAULT_PROGRAM_ID);

    let own_default = [DEFAULT_PROGRAM_ID, LAUNCHPAD_ID, LAUNCHPAD_CONFIG];
    let own_devnet = [DEV_PROGRAM_ID, DEV_LAUNCHPAD_ID, DEV_LAUNCHPAD_CONFIG];
    for (name, elf, own, foreign) in [
        ("default", &default, own_default, own_devnet),
        ("devnet", &devnet, own_devnet, own_default),
    ] {
        for k in own {
            let (whole, quarters, loaded) = occurrences(elf, &k);
            println!("{name} build: {k} whole {whole}, plain quarters {quarters}, lddw quarters {loaded}");
            assert!(whole >= 1, "the {name} build must contain {k}");
        }
        for k in foreign {
            let (whole, quarters, loaded) = occurrences(elf, &k);
            println!("{name} build: foreign {k} whole {whole}, plain quarters {quarters}, lddw quarters {loaded}");
            assert_eq!((whole, quarters, loaded), (0, 0, 0), "the {name} build must not contain any part of {k}");
        }
        // The program id is also compared as four lddw immediates (Anchor's `*program_id != ID`
        // and the owner checks): ten times in each build.
        let (_, _, loaded) = occurrences(elf, &own[0]);
        assert_eq!(loaded, 40, "{name} build: its own program id as lddw immediates");
    }
}

/// Sound, fail-closed (DESIGN 2.14 "refuses to run at the other's address"). A market is
/// made and settled YES with the default build at GUXZ...H2ao; then the DEVNET binary is
/// put at that address, as a wrong upgrade would. Every instruction - bet, observe, settle
/// and the winners' claim - fails with 4100 (DeclaredProgramIdMismatch) and nothing
/// changes. Put back, the default build pays the claim. So a wrong file deployed as an
/// upgrade locks every stake until the right one is deployed again, and takes nothing.
#[test]
fn rv_build_devnet_binary_at_the_default_id_refuses_every_instruction() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let mint = create_token(&mut env, &creator, None).mint;
    let (open_mint, a, b) = {
        let a = wallet(&mut env, 2 * SOL);
        let b = wallet(&mut env, 2 * SOL);
        warp_by(&mut env, 30);
        bet_ok(&mut env, &a, &mint, YES, SOL / 10);
        bet_ok(&mut env, &b, &mint, NO, SOL / 10);
        let open_mint = create_token(&mut env, &creator, None).mint;
        (open_mint, a, b)
    };
    let whale = wallet(&mut env, 100 * SOL);
    warp_by(&mut env, 60);
    sell_out(&mut env, &whale, &mint);
    settle(&mut env, &whale, &mint).expect("settle with the default build");
    assert_eq!(market(&env, &mint).state, STATE_YES_WON);

    env.svm.add_program(gm_program_id(), &devnet_elf()).expect("the devnet binary at the default id");
    let watch = [market_address(&mint), position_of(&mint, &a.pubkey()), market_address(&open_mint)];
    let before: Vec<_> = watch.iter().map(|x| env.svm.get_account(x)).collect();
    let c = wallet(&mut env, SOL);
    warp_by(&mut env, 1);
    fails_4100(bet(&mut env, &c, &open_mint, YES, MIN_BET), "bet");
    fails_4100(observe(&mut env, &c, &mint), "observe");
    fails_4100(settle(&mut env, &c, &mint), "settle");
    fails_4100(claim(&mut env, &a, &mint), "claim");
    let after: Vec<_> = watch.iter().map(|x| env.svm.get_account(x)).collect();
    assert_eq!(before, after, "nothing changed");

    env.svm.add_program(gm_program_id(), program_elf()).expect("the default binary back");
    assert_eq!(claim_ok(&mut env, &a, &mint).0, SOL / 5);
    assert_eq!(claim_ok(&mut env, &b, &mint).0, 0);
}

/// Sound, fail-closed: the DEFAULT binary at the devnet program id (7zge...35GJ) refuses
/// every instruction with 4100.
#[test]
fn rv_build_default_binary_at_the_devnet_id_refuses_every_instruction() {
    let mut env = setup();
    env.svm.add_program(DEV_PROGRAM_ID, program_elf()).expect("the default binary at the devnet id");
    let creator = wallet(&mut env, 10 * SOL);
    let mint = create_token(&mut env, &creator, None).mint;
    let c = wallet(&mut env, SOL);
    warp_by(&mut env, 30);
    let ix = ix_bet_under(DEV_PROGRAM_ID, &c.pubkey(), &mint, curve_address(&mint), LAUNCHPAD_CONFIG, YES, MIN_BET);
    fails_4100(send(&mut env, &[ix], &c, &[]), "bet");
    for ix in [ix_observe(&mint), ix_settle(&mint), ix_claim(&mint, &c.pubkey())] {
        fails_4100(send(&mut env, &[with_program(ix, DEV_PROGRAM_ID)], &c, &[]), "observe/settle/claim");
    }
    assert_eq!(balance(&env, &market_under(&DEV_PROGRAM_ID, &mint)), 0);
}

/// Sound, and the only run of the devnet binary in the suite. The devnet build at its own
/// id reads only the devnet launchpad: with the sandbox's genuine (default-launchpad) curve
/// it refuses with InvalidCurve, with the default Config with InvalidConfig. With PLANTED
/// stand-ins of the devnet launchpad (copies of the genuine curve and Config, owned by
/// 4d5n...bfYG, at the curve PDA of 4d5n and at FhpZ...Zkr) it takes bets on both sides,
/// observe marks half, settle gives YES after the stand-in curve shows a sell-out, and the
/// claims pay to the lamport. The default build refuses the same stand-ins (InvalidCurve).
#[test]
fn rv_build_devnet_binary_at_its_own_id_reads_only_the_devnet_launchpad() {
    let mut env = setup();
    env.svm.add_program(DEV_PROGRAM_ID, &devnet_elf()).expect("the devnet binary at the devnet id");
    let creator = wallet(&mut env, 10 * SOL);
    let mint = create_token(&mut env, &creator, None).mint;
    let a = wallet(&mut env, 2 * SOL);
    let b = wallet(&mut env, 2 * SOL);
    warp_by(&mut env, 30);
    let dev_market = market_under(&DEV_PROGRAM_ID, &mint);
    let (dev_curve, dev_bump) = pda(&[CURVE_SEED, mint.as_ref()], &DEV_LAUNCHPAD_ID);

    // The genuine default-launchpad accounts are not the devnet launchpad's.
    let ix = ix_bet_under(DEV_PROGRAM_ID, &a.pubkey(), &mint, curve_address(&mint), LAUNCHPAD_CONFIG, YES, SOL / 10);
    fails_from(send(&mut env, &[ix], &a, &[]), DEV_PROGRAM_ID, gm_err::INVALID_CURVE, "devnet build, default curve");

    // PLANTED stand-ins of the devnet launchpad's accounts.
    let mut curve_bytes = account_data(&env.svm, &curve_address(&mint)).unwrap();
    curve_bytes[146] = dev_bump;
    let config_bytes = account_data(&env.svm, &LAUNCHPAD_CONFIG).unwrap();
    for (address, data) in [(dev_curve, curve_bytes.clone()), (DEV_LAUNCHPAD_CONFIG, config_bytes)] {
        assert!(env.svm.get_account(&address).map_or(true, |x| x.lamports == 0), "nothing genuine lives at {address}");
        let lamports = rent_for(&env, data.len());
        env.svm
            .set_account(address, Account { lamports, data, owner: DEV_LAUNCHPAD_ID, executable: false, rent_epoch: u64::MAX })
            .unwrap();
    }

    let ix = ix_bet_under(DEV_PROGRAM_ID, &a.pubkey(), &mint, dev_curve, LAUNCHPAD_CONFIG, YES, SOL / 10);
    fails_from(send(&mut env, &[ix], &a, &[]), DEV_PROGRAM_ID, gm_err::INVALID_CONFIG, "devnet build, default config");
    let ix = ix_bet_under(gm_program_id(), &a.pubkey(), &mint, dev_curve, DEV_LAUNCHPAD_CONFIG, YES, SOL / 10);
    fails_from(send(&mut env, &[ix], &a, &[]), gm_program_id(), gm_err::INVALID_CURVE, "default build, devnet stand-ins");

    let a0 = balance(&env, &a.pubkey());
    let tx = send(&mut env, &[ix_bet_under(DEV_PROGRAM_ID, &a.pubkey(), &mint, dev_curve, DEV_LAUNCHPAD_CONFIG, YES, SOL / 10)], &a, &[])
        .unwrap_or_else(|e| panic!("devnet build, devnet stand-ins, bet YES:\n{e:?}"));
    let market_cost = market_creation_cost(&env);
    let rent = position_rent(&env);
    assert_eq!(a0 - balance(&env, &a.pubkey()), SOL / 10 + market_cost + rent + tx.fee);
    send(&mut env, &[ix_bet_under(DEV_PROGRAM_ID, &b.pubkey(), &mint, dev_curve, DEV_LAUNCHPAD_CONFIG, NO, SOL / 20)], &b, &[])
        .unwrap_or_else(|e| panic!("devnet build, bet NO:\n{e:?}"));
    let read = |env: &Env| -> MarketAccount {
        let acc = env.svm.get_account(&dev_market).expect("devnet market");
        assert_eq!(acc.owner, DEV_PROGRAM_ID);
        decode_market(&acc.data).unwrap()
    };
    let m = read(&env);
    assert_eq!((m.mint, m.yes_pool, m.no_pool, m.state), (mint, SOL / 10, SOL / 20, STATE_OPEN));
    assert_eq!(m.discriminator, MARKET_DISCRIMINATOR);
    assert_eq!(m.bump, pda(&[MARKET_SEED, mint.as_ref()], &DEV_PROGRAM_ID).1);

    let dev_accounts = MarketAccounts { market: dev_market, bonding_curve: dev_curve, launchpad_config: DEV_LAUNCHPAD_CONFIG };
    // Stand-in curve below half, then observe.
    let set_curve = |env: &mut Env, reserves: u64, completed_at: i64| {
        let mut acc = env.svm.get_account(&dev_curve).unwrap();
        acc.data[80..88].copy_from_slice(&reserves.to_le_bytes());
        acc.data[88] = (completed_at != 0) as u8;
        acc.data[130..138].copy_from_slice(&completed_at.to_le_bytes());
        env.svm.set_account(dev_curve, acc).unwrap();
    };
    set_curve(&mut env, MIN_TOKENS_LEFT - 1, 0);
    send(&mut env, &[with_program(ix_observe_with(&dev_accounts), DEV_PROGRAM_ID)], &a, &[])
        .unwrap_or_else(|e| panic!("devnet build, observe:\n{e:?}"));
    assert_eq!(read(&env).half_sold_seen, 1);
    warp_by(&mut env, 60);
    let t = now(&env);
    set_curve(&mut env, 0, t);
    send(&mut env, &[with_program(ix_settle_with(&dev_accounts), DEV_PROGRAM_ID)], &a, &[])
        .unwrap_or_else(|e| panic!("devnet build, settle:\n{e:?}"));
    assert_eq!(read(&env).state, STATE_YES_WON);

    for (who, expected) in [(&a, SOL / 10 + SOL / 20), (&b, 0)] {
        let me = who.pubkey();
        let pos = position_under(&DEV_PROGRAM_ID, &dev_market, &me);
        let held = balance(&env, &me);
        let pos_held = balance(&env, &pos);
        let claim_accounts = ClaimAccounts { market: dev_market, position: pos, owner: me, owner_signs: true };
        let tx = send(&mut env, &[with_program(ix_claim_with(&claim_accounts), DEV_PROGRAM_ID)], who, &[])
            .unwrap_or_else(|e| panic!("devnet build, claim:\n{e:?}"));
        assert_eq!(balance(&env, &me), held + expected + pos_held - tx.fee);
        assert_eq!(balance(&env, &pos), 0);
    }
    assert_eq!(balance(&env, &dev_market), market_cost);
    assert_eq!(read(&env).paid_out, SOL / 10 + SOL / 20);
}
