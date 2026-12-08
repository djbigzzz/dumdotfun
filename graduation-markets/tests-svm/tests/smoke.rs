//! smoke (DESIGN.md 3.2): the launchpad's hash check; both programs load; the tested
//! binary contains the bytes of 9VGp...PE49; LAUNCHPAD_CONFIG equals the address derived
//! from "config"; after one bet every field of Market and Position sits at its offset of
//! 2.4, sizes are 112 and 89, discriminators match.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// The launchpad binary on disk is the audited 0.4.3 build, and the check that setup()
/// runs refuses any other file.
#[test]
fn launchpad_hash_check() {
    let path = launchpad_so_path();
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(sha256_hex(&bytes), LAUNCHPAD_SHA256);
    assert_eq!(check_launchpad_binary(&bytes), Ok(()));

    // One changed byte, a truncated file and an empty file are all refused.
    let mut changed = bytes.clone();
    let last = changed.len() - 1;
    changed[last] ^= 1;
    assert!(check_launchpad_binary(&changed).is_err());
    assert!(check_launchpad_binary(&bytes[..bytes.len() - 1]).is_err());
    assert!(check_launchpad_binary(&[]).is_err());

    // setup() loads exactly the bytes that passed the check.
    assert_eq!(launchpad_elf(), &bytes[..]);
}

/// Both programs are deployed in the sandbox: the launchpad at 9VGp...PE49 with the
/// sandbox's admin as upgrade authority, initialized as 3.2 says; graduation_markets at
/// the default id of lib.rs and Anchor.toml. Each runs the bytes read from disk.
#[test]
fn both_programs_load() {
    let env = setup();

    let launchpad = env.svm.get_account(&LAUNCHPAD_ID).expect("launchpad program account");
    assert!(launchpad.executable, "the launchpad is executable");
    assert_eq!(
        upgrade_authority(&env.svm, &LAUNCHPAD_ID),
        Ok(Some(env.admin.pubkey())),
        "the sandbox's admin is the launchpad's upgrade authority"
    );
    let data = account_data(&env.svm, &program_data_address(&LAUNCHPAD_ID)).unwrap();
    let elf = launchpad_elf();
    assert_eq!(&data[PROGRAMDATA_METADATA_LEN..PROGRAMDATA_METADATA_LEN + elf.len()], elf);

    // initialize: 1% fee, 0.25 SOL migration fee, Raydium tier 0; fee recipient handed
    // over; a guardian set.
    let cfg = dumfun::config(&env.svm);
    assert_eq!(cfg.admin, env.admin.pubkey());
    assert_eq!(cfg.fee_bps, 100);
    assert_eq!(cfg.migration_fee, 250_000_000);
    assert_eq!(cfg.raydium_amm_config, raydium::AMM_CONFIG_0);
    assert_eq!(cfg.fee_recipient, env.fee_recipient.pubkey());
    assert_ne!(cfg.fee_recipient, env.admin.pubkey());
    assert_eq!(cfg.guardian, env.guardian.pubkey());
    assert!(!cfg.paused);
    assert_eq!((cfg.paused_at, cfg.graduation_hold_until), (0, 0));

    // graduation_markets, at the id written in lib.rs and Anchor.toml.
    assert_eq!(env.program_id, gm_program_id());
    assert_eq!(
        env.program_id.to_string(),
        "GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao",
        "the default program id of DESIGN 2.14"
    );
    let program = env.svm.get_account(&env.program_id).expect("graduation_markets program account");
    assert!(program.executable, "graduation_markets is executable");
    let data = account_data(&env.svm, &program_data_address(&env.program_id)).unwrap();
    let elf = program_elf();
    assert_eq!(&data[PROGRAMDATA_METADATA_LEN..PROGRAMDATA_METADATA_LEN + elf.len()], elf);
}

/// The binary under test is the default build: it contains the 32 bytes of the default
/// launchpad id.
#[test]
fn tested_binary_contains_the_launchpad_id() {
    let path = program_so_path();
    let elf = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(LAUNCHPAD_ID.to_string(), "9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49");
    let launchpad_id = LAUNCHPAD_ID;
    let id: &[u8] = launchpad_id.as_ref();
    let found = elf.windows(32).filter(|w| *w == id).count();
    println!(
        "graduation_markets.so: {} bytes, SHA-256 {}, 9VGp...PE49 found {found} time(s)",
        elf.len(),
        sha256_hex(&elf)
    );
    assert!(found >= 1, "{} does not contain the bytes of {LAUNCHPAD_ID}", path.display());
    // It is the file the sandbox runs.
    assert_eq!(elf, program_elf());
}

/// LAUNCHPAD_CONFIG of DESIGN 2.3 is the address derived under LAUNCHPAD_ID from the seed
/// "config", and the launchpad's Config lives there as 2.5 describes it.
#[test]
fn launchpad_config_is_derived_from_config() {
    let (derived, _bump) = pda(&[b"config"], &LAUNCHPAD_ID);
    assert_eq!(derived, LAUNCHPAD_CONFIG);
    assert_eq!(LAUNCHPAD_CONFIG.to_string(), "2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U");
    assert_eq!(launchpad_config_address(), LAUNCHPAD_CONFIG);
    assert_eq!(dumfun::config_pda(), LAUNCHPAD_CONFIG, "the kit agrees");

    let env = setup();
    let f = config_fields(&env);
    assert_eq!(f.owner, LAUNCHPAD_ID);
    assert_eq!(f.size, 277);
    assert_eq!(f.discriminator, anchor_account_discriminator("Config"));
    assert_eq!(f.discriminator, CONFIG_DISCRIMINATOR);
}

/// After one bet every field of Market and Position sits at its offset of DESIGN 2.4;
/// sizes are 112 and 89; discriminators match. Read from the raw bytes, then compared
/// with the gm readers. A second bet, on the other side, puts different non-zero numbers
/// in both pools and both amounts, so that no offset can pass by being zero.
#[test]
fn after_one_bet_every_field_sits_at_its_offset() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let token = create_token(&mut env, &creator, None);
    let mint = token.mint;
    let bettor = wallet(&mut env, 10 * SOL);
    let me = bettor.pubkey();
    warp_by(&mut env, 30);

    let yes_stake = 123_456_789;
    bet_ok(&mut env, &bettor, &mint, YES, yes_stake);

    // The discriminators of DESIGN 2.4 are sha256("account:<Name>")[..8].
    assert_eq!(anchor_account_discriminator("Market"), [0xdb, 0xbe, 0xd5, 0x37, 0x00, 0xe3, 0xc6, 0x9a]);
    assert_eq!(anchor_account_discriminator("Position"), [0xaa, 0xbc, 0x8f, 0xe4, 0x7a, 0x40, 0xf7, 0xd0]);

    // Market, byte by byte.
    let market_addr = market_address(&mint);
    let account = env.svm.get_account(&market_addr).expect("market account");
    assert_eq!(account.owner, env.program_id);
    let d = account.data.clone();
    assert_eq!(d.len(), 112);
    assert_eq!(d[0..8], anchor_account_discriminator("Market"));
    assert_eq!(read_address(&d, 8), mint, "mint at 8");
    assert_eq!(read_u64(&d, 40) as i64, token.created_at, "created_at at 40");
    assert_eq!(read_u64(&d, 40) as i64, curve_fields(&env, &mint).created_at);
    assert_eq!(read_u64(&d, 48), yes_stake, "yes_pool at 48");
    assert_eq!(read_u64(&d, 56), 0, "no_pool at 56");
    assert_eq!(read_u64(&d, 64), 0, "paid_out at 64");
    assert_eq!(read_u64(&d, 72), 0, "settled_at at 72");
    assert_eq!(d[80], 0, "state at 80: open");
    assert_eq!(d[81], market_bump(&mint), "bump at 81: the canonical bump");
    assert_eq!(d[82], 0, "half_sold_seen at 82");
    assert_eq!(d[83], 0, "halt_seen at 83");
    assert!(d[84..112].iter().all(|b| *b == 0), "reserved 84..112 is zero");

    // Position, byte by byte.
    let position_addr = position_address(&market_addr, &me);
    let account = env.svm.get_account(&position_addr).expect("position account");
    assert_eq!(account.owner, env.program_id);
    let p = account.data.clone();
    assert_eq!(p.len(), 89);
    assert_eq!(p[0..8], anchor_account_discriminator("Position"));
    assert_eq!(read_address(&p, 8), market_addr, "market at 8");
    assert_eq!(read_address(&p, 40), me, "owner at 40");
    assert_eq!(read_u64(&p, 72), yes_stake, "yes_amount at 72");
    assert_eq!(read_u64(&p, 80), 0, "no_amount at 80");
    assert_eq!(p[88], position_bump(&market_addr, &me), "bump at 88: the canonical bump");

    // The readers the other test files use say the same.
    assert_eq!(
        market(&env, &mint),
        MarketAccount {
            discriminator: MARKET_DISCRIMINATOR,
            mint,
            created_at: token.created_at,
            yes_pool: yes_stake,
            no_pool: 0,
            paid_out: 0,
            settled_at: 0,
            state: STATE_OPEN,
            bump: market_bump(&mint),
            half_sold_seen: 0,
            halt_seen: 0,
            reserved: [0; 28],
        }
    );
    assert_eq!(
        position(&env, &mint, &me),
        PositionAccount {
            discriminator: POSITION_DISCRIMINATOR,
            market: market_addr,
            owner: me,
            yes_amount: yes_stake,
            no_amount: 0,
            bump: position_bump(&market_addr, &me),
        }
    );

    // The other side, from the same wallet: both pools and both amounts now differ.
    let no_stake = 98_765_432;
    bet_ok(&mut env, &bettor, &mint, NO, no_stake);
    let d = account_data(&env.svm, &market_addr).unwrap();
    assert_eq!((read_u64(&d, 48), read_u64(&d, 56)), (yes_stake, no_stake), "pools at 48 and 56");
    assert_eq!(d.len(), 112);
    let p = account_data(&env.svm, &position_addr).unwrap();
    assert_eq!((read_u64(&p, 72), read_u64(&p, 80)), (yes_stake, no_stake), "amounts at 72 and 80");
    assert_eq!(p.len(), 89);
}

/// Extra (DESIGN 2.6): bet, observe, settle and claim are the only instructions that
/// exist. Anything else sent to the program is refused and changes nothing: an unknown
/// discriminator (Anchor's 101), each of Anchor's seven IDL instructions, which the build
/// leaves out (1000), Anchor's event self-call, also left out (1500), data too short to hold a
/// discriminator (100), and `bet` without its arguments (102). Every one of them is sent
/// with the accounts of a valid bet and the bettor's signature.
#[test]
fn extra_only_the_four_instructions_exist() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let mint = create_token(&mut env, &creator, None).mint;
    let bettor = wallet(&mut env, 10 * SOL);
    warp_by(&mut env, 30);
    let valid = ix_bet(&bettor.pubkey(), &mint, YES, MIN_BET);
    let market_addr = market_address(&mint);
    let position_addr = position_of(&mint, &bettor.pubkey());

    // sha256("anchor:idl")[..8] and sha256("anchor:event")[..8], as Anchor 0.30.1 uses them.
    let idl_tag = [0x40, 0xf4, 0xbc, 0x78, 0xa7, 0xe9, 0x69, 0x0a];
    let event_tag = [0xe4, 0x45, 0xa5, 0x2e, 0x51, 0xcb, 0x9a, 0x1d];
    let mut cases: Vec<(String, Vec<u8>, u32)> = vec![
        ("an unknown discriminator".into(), vec![1, 2, 3, 4, 5, 6, 7, 8, 1, 0, 0, 0, 0, 0, 0, 0, 0], gm_err::ANCHOR_INSTRUCTION_FALLBACK_NOT_FOUND),
        ("a name that is not an instruction".into(), anchor_discriminator("global", "report_halt").to_vec(), gm_err::ANCHOR_INSTRUCTION_FALLBACK_NOT_FOUND),
        ("Anchor's event self-call".into(), event_tag.to_vec(), gm_err::ANCHOR_EVENT_INSTRUCTION_STUB),
        ("no data".into(), vec![], gm_err::ANCHOR_INSTRUCTION_MISSING),
        ("seven bytes".into(), BET_DISCRIMINATOR[..7].to_vec(), gm_err::ANCHOR_INSTRUCTION_MISSING),
        ("bet without arguments".into(), BET_DISCRIMINATOR.to_vec(), gm_err::ANCHOR_INSTRUCTION_DID_NOT_DESERIALIZE),
    ];
    for variant in 0u8..7 {
        let mut data = idl_tag.to_vec();
        data.push(variant);
        data.extend_from_slice(&[0u8; 16]);
        cases.push((format!("Anchor's IDL instruction {variant}"), data, gm_err::ANCHOR_IDL_INSTRUCTION_STUB));
    }
    for (what, data, code) in cases {
        let held = balance(&env, &bettor.pubkey());
        let ix = Instruction { data, ..valid.clone() };
        let e = gm_fails_with(send(&mut env, &[ix], &bettor, &[]), code);
        assert_eq!(balance(&env, &bettor.pubkey()), held - e.fee, "{what}: only the network fee is lost");
        assert_eq!(balance(&env, &market_addr), 0, "{what}: no market was created");
        assert_eq!(balance(&env, &position_addr), 0, "{what}: no position was created");
        println!("{what}: refused with {code} ({})", error_name(code));
    }

    // The same accounts and signature with the data of a bet: accepted.
    bet_ok(&mut env, &bettor, &mint, YES, MIN_BET);
}
