//! rv_launchpad: independent review of graduation_markets through one lens, "the truth
//! about the launchpad". Every belief the program holds about the launchpad's two accounts
//! is checked here against the launchpad itself (real transactions on the real, hash-checked
//! launchpad binary), and the halt rule of DESIGN 2.5 and the settlement table of 2.6 / 2.9
//! are attacked with sequences of launchpad actions and clock times.
//!
//! Test names:
//! - `rv_finding_*`: a proof of concept. It PASSES WHILE THE PROBLEM EXISTS: it asserts the
//!   bad behaviour, and a comment says what the right behaviour would be.
//! - `rv_sound_*`: an attack or a belief that held. It passes when the program is right.
//! - `rv_info_*`: an observation, asserted as it is.
//!
//! After the review (1 December 2026): none of the findings is a defect of the program.
//! DESIGN.md now states each of them (2.5, 2.9, 2.10, 2.11 and section 6); where the
//! second check (rv_verify_launchpad.rs) narrowed a finding, the comment says so. The
//! `rv_finding_*` tests pin limits the document states.
//!
//! Direct writes of account bytes: none. Every state is reached by real launchpad and
//! graduation_markets transactions; the clock is moved with the helper module's warps. One
//! simulated condition, said where it is used: "Raydium cannot be used" is modelled by
//! nobody sending `migrate` (in the sandbox it would work).

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;

/// One million tokens in base units (6 decimals).
const MILLION_TOKENS: u64 = 1_000_000_000_000;

/// The devnet build's constants as DESIGN 2.3 / 2.14 and state.rs write them.
const DEVNET_LAUNCHPAD_ID: Address =
    Address::from_str_const("4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG");
const DEVNET_LAUNCHPAD_CONFIG: Address =
    Address::from_str_const("FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr");
const DEVNET_PROGRAM_ID: Address =
    Address::from_str_const("7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ");

// ---------------------------------------------------------------------------------------
// Helpers of this file
// ---------------------------------------------------------------------------------------

/// Smallest `sol_in` budget for which the launchpad's own quote sells the curve out, at
/// the given fee.
fn smallest_completing_budget(r: dumfun::curve::Reserves, fee_bps: u16) -> u64 {
    let completes = |b: u64| matches!(dumfun::curve::quote_buy(r, b, fee_bps), Ok(q) if q.completes);
    let (mut lo, mut hi) = (0u64, 1_000 * SOL);
    assert!(completes(hi));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if completes(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// "Buy what is left" as DESIGN 4.1 tells the page to build it, at the fee in force now:
/// budget = the quoted cost plus 0.01 SOL; `min_tokens_out` = the quote minus 1% (the
/// default slippage).
fn buy_what_is_left_params(env: &Env, mint: &Address) -> (u64, u64) {
    let r = dumfun::curve_state(&env.svm, mint).reserves();
    let fee = dumfun::config(&env.svm).fee_bps;
    let budget = smallest_completing_budget(r, fee) + 10_000_000;
    let left = r.real_token;
    (budget, left - left / 100)
}

/// Raw data of an account (empty when it does not exist).
fn data_of(env: &Env, address: &Address) -> Vec<u8> {
    env.svm.get_account(address).map(|a| a.data).unwrap_or_default()
}

/// `settle` that must succeed with `state`.
fn settle_to(env: &mut Env, payer: &Keypair, mint: &Address, state: u8) {
    settle(env, payer, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_eq!(market(env, mint).state, state, "settled state");
}

/// The guardian keeps a hold that ends at `end` in force past `until`: a minute before each
/// three-day hold lapses it signs a new one. Returns the end of the last hold. One hold
/// lasts three days and a token's limit is 7 days, so a hold that must stand at a new
/// token's deadline has to be renewed.
fn keep_hold_up_past(env: &mut Env, mut end: i64, until: i64) -> i64 {
    while end <= until {
        warp_to(env, end - 60);
        end = hold_by_guardian(env);
        assert_eq!(end, now(env) + dumfun::GRADUATION_HOLD_SECONDS);
    }
    end
}

/// A token with a two-sided market: `yes` 0.25 SOL on YES and `no` 0.25 SOL on NO, both
/// placed in the launch's second.
struct TwoSided {
    mint: Address,
    created_at: i64,
    yes: Keypair,
    no: Keypair,
    crank: Keypair,
}

fn launch_two_sided(env: &mut Env) -> TwoSided {
    let creator = wallet(env, 10 * SOL);
    let launch = create_token(env, &creator, None);
    let yes = wallet(env, SOL);
    let no = wallet(env, SOL);
    bet_ok(env, &yes, &launch.mint, YES, 250_000_000);
    bet_ok(env, &no, &launch.mint, NO, 250_000_000);
    let crank = wallet(env, SOL);
    TwoSided { mint: launch.mint, created_at: launch.created_at, yes, no, crank }
}

// ---------------------------------------------------------------------------------------
// The constants: which launchpad the two builds read
// ---------------------------------------------------------------------------------------

/// DESIGN 2.3: the devnet build's LAUNCHPAD_CONFIG must be the "config" PDA of the devnet
/// launchpad (smoke checks this only for the default build). And the devnet binary in
/// target/deploy-devnet pins the devnet addresses and none of the default ones.
#[test]
fn rv_sound_devnet_config_is_the_config_pda_of_the_devnet_launchpad() {
    assert_eq!(pda(&[b"config"], &LAUNCHPAD_ID).0, LAUNCHPAD_CONFIG, "default build");
    assert_eq!(pda(&[b"config"], &DEVNET_LAUNCHPAD_ID).0, DEVNET_LAUNCHPAD_CONFIG, "devnet build");

    // The source pins the same strings (state.rs, lib.rs).
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../programs/graduation_markets/src");
    let state = std::fs::read_to_string(src.join("state.rs")).unwrap();
    let lib = std::fs::read_to_string(src.join("lib.rs")).unwrap();
    for s in [DEVNET_LAUNCHPAD_ID, DEVNET_LAUNCHPAD_CONFIG, LAUNCHPAD_ID, LAUNCHPAD_CONFIG] {
        assert!(state.contains(&s.to_string()), "state.rs pins {s}");
    }
    assert!(lib.contains(&DEVNET_PROGRAM_ID.to_string()), "lib.rs pins the devnet program id");

    // The devnet binary. gm::devnet_program_elf stops the test, with the command that builds
    // the file, when it is missing or older than the program's source or the default build
    // (a devnet binary that was not rebuilt after the last change is not the tested code).
    let bytes = devnet_program_elf();
    let has = |a: &Address| bytes.windows(32).any(|w| w == a.as_ref());
    assert!(has(&DEVNET_LAUNCHPAD_ID) && has(&DEVNET_LAUNCHPAD_CONFIG) && has(&DEVNET_PROGRAM_ID));
    assert!(!has(&LAUNCHPAD_ID) && !has(&LAUNCHPAD_CONFIG) && !has(&gm_program_id()));
    println!("devnet build: {} bytes, SHA-256 {}", bytes.len(), sha256_hex(&bytes));
}

// ---------------------------------------------------------------------------------------
// The fields: created_at, completed_at, real_token_reserves in every state, and every
// admin instruction leaves the curve alone
// ---------------------------------------------------------------------------------------

/// Two tokens walked through every state a curve has. Token A: buys, sales back, sell-out,
/// seven days, re-opened by a sale, sold out again. Token B: sell-out, `migrate`. In
/// between, every admin instruction of the launchpad (fee, migration fee, guardian, hold,
/// release, pause, unpause) and the permissionless `collect_fees`. Checked after each step:
/// `created_at` never changes; `completed_at` is 0 until the first sell-out, then that
/// second and never anything else; `real_token_reserves` is the curve's unsold tokens
/// (793.1M new, 0 sold out and migrated, back above 0 when re-opened); and no admin
/// instruction changes a single byte of a curve.
#[test]
fn rv_sound_created_at_completed_at_and_real_token_reserves_through_every_state() {
    let mut env = setup();
    let a = launch_two_sided(&mut env);
    let b = launch_two_sided(&mut env);
    let c = a.created_at;
    assert_eq!(b.created_at, c);
    for m in [&a.mint, &b.mint] {
        let f = curve_fields(&env, m);
        assert_eq!((f.created_at, f.completed_at, f.real_token_reserves), (c, 0, dumfun::CURVE_SUPPLY));
    }

    // Every admin instruction, one by one: no curve byte moves.
    let curve_a = curve_address(&a.mint);
    let curve_b = curve_address(&b.mint);
    let check_untouched = |env: &Env, what: &str, da: &[u8], db: &[u8]| {
        assert_eq!(data_of(env, &curve_a), da, "{what} changed curve A");
        assert_eq!(data_of(env, &curve_b), db, "{what} changed curve B");
    };
    warp_to(&mut env, c + 60);
    let (da, db) = (data_of(&env, &curve_a), data_of(&env, &curve_b));
    set_launchpad_fee(&mut env, 0);
    check_untouched(&env, "set_fee_bps(0)", &da, &db);
    set_launchpad_fee(&mut env, 100);
    set_launchpad_migration_fee(&mut env, 0);
    set_launchpad_migration_fee(&mut env, SETUP_MIGRATION_FEE);
    check_untouched(&env, "set_migration_fee", &da, &db);
    let other_guardian = Keypair::new();
    send_tx(&mut env.svm, &[dumfun::ix_set_guardian(&env.admin.pubkey(), &other_guardian.pubkey())], &env.admin, &[])
        .unwrap();
    send_tx(&mut env.svm, &[dumfun::ix_set_guardian(&env.admin.pubkey(), &env.guardian.pubkey())], &env.admin, &[])
        .unwrap();
    check_untouched(&env, "set_guardian", &da, &db);
    hold_by_guardian(&mut env);
    hold_by_admin(&mut env);
    release_hold(&mut env);
    check_untouched(&env, "hold / release", &da, &db);
    pause(&mut env);
    check_untouched(&env, "set_paused(true)", &da, &db);
    unpause_and_wait(&mut env);
    check_untouched(&env, "set_paused(false) and the hour after", &da, &db);

    // Buys and sales back: only real_token_reserves (and the SOL side) move.
    let trader = wallet(&mut env, 50 * SOL);
    let bought = buy_sol(&mut env, &trader, &a.mint, 20 * SOL);
    let f = curve_fields(&env, &a.mint);
    assert_eq!((f.created_at, f.completed_at), (c, 0));
    assert_eq!(f.real_token_reserves, dumfun::CURVE_SUPPLY - bought.quote.tokens_out);
    sell_tokens(&mut env, &trader, &a.mint, bought.quote.tokens_out / 2);
    let f2 = curve_fields(&env, &a.mint);
    assert_eq!((f2.created_at, f2.completed_at), (c, 0));
    assert_eq!(f2.real_token_reserves, f.real_token_reserves + bought.quote.tokens_out / 2);

    // Both curves sell out (in time for YES).
    warp_to(&mut env, c + 3 * 3_600);
    let whale = wallet(&mut env, 400 * SOL);
    sell_out(&mut env, &whale, &a.mint);
    let t_a = now(&env);
    warp_by(&mut env, 5);
    sell_out(&mut env, &whale, &b.mint);
    let t_b = now(&env);
    assert_eq!(curve_fields(&env, &a.mint).completed_at, t_a);
    assert_eq!(curve_fields(&env, &b.mint).completed_at, t_b);
    assert_eq!(curve_fields(&env, &a.mint).real_token_reserves, 0);

    // collect_fees (anyone) does not touch a curve.
    let (da, db) = (data_of(&env, &curve_a), data_of(&env, &curve_b));
    send_tx(&mut env.svm, &[dumfun::ix_collect_fees(&env.fee_recipient.pubkey())], &whale, &[]).unwrap();
    check_untouched(&env, "collect_fees", &da, &db);

    // B: migrate. real_token_reserves stays 0, completed_at and created_at stay.
    warp_by(&mut env, 5);
    migrate_to_raydium(&mut env, &whale, &b.mint);
    let fb = curve_fields(&env, &b.mint);
    assert_eq!((fb.created_at, fb.completed_at, fb.real_token_reserves), (c, t_b, 0));
    assert!(dumfun::curve_state(&env.svm, &b.mint).migrated);
    // The program reads the migrated curve as below half and never as halted.
    observe(&mut env, &b.crank, &b.mint).unwrap();
    assert_eq!((market(&env, &b.mint).half_sold_seen, market(&env, &b.mint).halt_seen), (1, 0));

    // A: seven days after the first sell-out a sale re-opens it; then it sells out again.
    warp_to(&mut env, t_a + dumfun::REOPEN_DELAY_SECONDS);
    let held = tokens_of(&env, &whale.pubkey(), &a.mint);
    sell_tokens(&mut env, &whale, &a.mint, held / 2);
    let fa = curve_fields(&env, &a.mint);
    assert!(!dumfun::curve_state(&env.svm, &a.mint).complete, "re-opened");
    assert_eq!((fa.created_at, fa.completed_at, fa.real_token_reserves), (c, t_a, held / 2));
    warp_by(&mut env, 60);
    sell_out(&mut env, &whale, &a.mint);
    let fa = curve_fields(&env, &a.mint);
    assert_eq!((fa.created_at, fa.completed_at, fa.real_token_reserves), (c, t_a, 0), "the first sell-out stays");

    // Both markets: YES, from the first sell-out.
    settle_to(&mut env, &a.crank, &a.mint, STATE_YES_WON);
    settle_to(&mut env, &b.crank, &b.mint, STATE_YES_WON);
}

// ---------------------------------------------------------------------------------------
// The halt rule of DESIGN 2.5 to the second, and orderings inside one second
// ---------------------------------------------------------------------------------------

/// Orderings inside one second and the edges of the halt rule:
/// (a) a pause, then a launch in the same second: the launchpad refuses the launch, so
///     `paused_at >= created_at` cannot miss a pause that began in a token's own second;
/// (b) a hold, then a launch in the same second: the token is halted (no bet);
/// (c) a hold lapses at L: a token launched at L is not halted (bets taken); the guardian
///     raises a new hold in that same second, after the launch: the token is halted from
///     then on and `observe` records it;
/// (d) the hour before an unpause takes effect: no launch at resume_at - 1; a launch at
///     resume_at is not halted;
/// (e) an unpause called off: `paused_at` stays, the older token stays halted, and no token
///     can be born until the pause lapses; one born at the lapse is not halted although the
///     flag is still set.
#[test]
fn rv_sound_halt_rule_edges_and_orderings_inside_one_second() {
    // (a)
    let mut env = setup();
    pause(&mut env);
    let creator = wallet(&mut env, 10 * SOL);
    let mint_kp = Keypair::new();
    let ixs = ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None);
    fails_with(send(&mut env, &ixs, &creator, &[&mint_kp]), dumfun::err::PAUSED);

    // (b)
    let mut env = setup();
    hold_by_guardian(&mut env);
    let creator = wallet(&mut env, 10 * SOL);
    let t = create_token(&mut env, &creator, None);
    let bettor = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &bettor, &t.mint, YES, MIN_BET), gm_err::BETTING_CLOSED_HALTED);

    // (c)
    let mut env = setup();
    let l = hold_by_guardian(&mut env);
    warp_to(&mut env, l);
    let m = launch_two_sided(&mut env);
    assert_eq!(m.created_at, l);
    assert!(!config_fields(&env).shows_halt(m.created_at));
    let renewed = hold_by_guardian(&mut env);
    assert_eq!((now(&env), renewed), (l, l + dumfun::GRADUATION_HOLD_SECONDS));
    observe(&mut env, &m.crank, &m.mint).unwrap();
    assert_eq!(market(&env, &m.mint).halt_seen, 1);
    let late = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &late, &m.mint, NO, MIN_BET), gm_err::BETTING_CLOSED_HALTED);

    // (d)
    let mut env = setup();
    pause(&mut env);
    warp_by(&mut env, 600);
    let resume_at = schedule_unpause(&mut env);
    warp_to(&mut env, resume_at - 1);
    let creator = wallet(&mut env, 10 * SOL);
    let mint_kp = Keypair::new();
    let ixs = ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None);
    fails_with(send(&mut env, &ixs, &creator, &[&mint_kp]), dumfun::err::PAUSED);
    warp_to(&mut env, resume_at);
    let m = launch_two_sided(&mut env);
    assert!(!config_fields(&env).shows_halt(m.created_at));

    // (e)
    let mut env = setup();
    let older = launch_two_sided(&mut env);
    warp_by(&mut env, 600);
    pause(&mut env);
    let paused_at = now(&env);
    warp_by(&mut env, 60);
    let resume_at = schedule_unpause(&mut env);
    warp_by(&mut env, 1_800);
    // set_paused(true) before the unpause took effect: the unpause is called off.
    send_tx(&mut env.svm, &[dumfun::ix_set_paused(&env.admin.pubkey(), true)], &env.admin, &[]).unwrap();
    let cfg = dumfun::config(&env.svm);
    assert!(cfg.paused && cfg.paused_at == paused_at && cfg.resume_at == 0);
    warp_to(&mut env, resume_at);
    let creator = wallet(&mut env, 10 * SOL);
    let mint_kp = Keypair::new();
    let ixs = ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None);
    fails_with(send(&mut env, &ixs, &creator, &[&mint_kp]), dumfun::err::PAUSED);
    observe(&mut env, &older.crank, &older.mint).unwrap();
    assert_eq!(market(&env, &older.mint).halt_seen, 1);
    warp_to(&mut env, paused_at + dumfun::MAX_PAUSE_SECONDS);
    let born_at_lapse = launch_two_sided(&mut env);
    assert!(dumfun::config(&env.svm).paused, "the flag is still set");
    assert!(!config_fields(&env).shows_halt(born_at_lapse.created_at));
}

// ---------------------------------------------------------------------------------------
// The launchpad paused for its full length; the launchpad never initialised
// ---------------------------------------------------------------------------------------

/// A pause that is never lifted and runs its full 30 days. Open markets: a two-sided one
/// is cancelled for the halt at its deadline + 60 while the pause is still in force (no
/// launchpad instruction is needed to settle or claim), a one-sided one at 6 hours. At the
/// lapse trading resumes by itself; a token born then is not halted and takes bets; the
/// admin cannot pause again for a day (the launchpad's rule), and a pause after that
/// halts the new token too.
#[test]
fn rv_sound_launchpad_paused_for_its_full_length() {
    let mut env = setup();
    let two = launch_two_sided(&mut env);
    let creator = wallet(&mut env, 10 * SOL);
    let one = create_token(&mut env, &creator, None);
    let lonely = wallet(&mut env, SOL);
    bet_ok(&mut env, &lonely, &one.mint, YES, 100_000_000);

    warp_to(&mut env, two.created_at + 3_600);
    pause(&mut env);
    let paused_at = now(&env);

    warp_to(&mut env, one.created_at + BETTING_SECONDS);
    settle_to(&mut env, &two.crank, &one.mint, STATE_CANCELLED_ONE_SIDED);
    claim_ok(&mut env, &lonely, &one.mint);

    warp_to(&mut env, two.created_at + OUTCOME_SECONDS + SETTLE_GRACE_SECONDS);
    assert!(dumfun::config(&env.svm).is_paused(now(&env)), "still paused");
    settle_to(&mut env, &two.crank, &two.mint, STATE_CANCELLED_HALTED);
    let (y, _) = claim_ok(&mut env, &two.yes, &two.mint);
    let (n, _) = claim_ok(&mut env, &two.no, &two.mint);
    assert_eq!((y, n), (250_000_000, 250_000_000));

    let lapse = paused_at + dumfun::MAX_PAUSE_SECONDS;
    warp_to(&mut env, lapse);
    assert!(!dumfun::config(&env.svm).is_paused(lapse));
    let after = launch_two_sided(&mut env);
    assert!(!config_fields(&env).shows_halt(after.created_at));
    warp_by(&mut env, 1);
    fails_with(
        send_tx(&mut env.svm, &[dumfun::ix_set_paused(&env.admin.pubkey(), true)], &env.admin, &[]),
        dumfun::err::PAUSE_TOO_SOON,
    );
    warp_to(&mut env, lapse + dumfun::MAX_REQUIRED_OPEN_SECONDS);
    pause(&mut env);
    observe(&mut env, &after.crank, &after.mint).unwrap();
    assert_eq!(market(&env, &after.mint).halt_seen, 1);
}

/// The launchpad deployed but never initialised: `create_token` fails (no `Config`), so no
/// genuine curve and no market can exist; `bet` refuses with InvalidCurve before it
/// looks at the (missing) config, and `observe` / `settle` find no market (3012). After a
/// late `initialize` everything works.
///
/// The sandbox is built by hand (no `setup()`); its clock is moved to SETUP_TIME at once so
/// that the token of the late launch is a new one (7-day limit), like the rest of the suite.
#[test]
fn rv_sound_launchpad_never_initialised() {
    let mut svm = new_svm();
    warp_to_timestamp(&mut svm, SETUP_TIME);
    let admin = funded_keypair(&mut svm, 100 * SOL);
    load_program_with_upgrade_authority(&mut svm, &LAUNCHPAD_ID, launchpad_elf(), Some(&admin.pubkey())).unwrap();
    svm.add_program(gm_program_id(), program_elf()).unwrap();
    let mut env = Env {
        svm,
        admin,
        guardian: Keypair::new(),
        fee_recipient: Keypair::new(),
        program_id: gm_program_id(),
    };
    assert!(env.svm.get_account(&LAUNCHPAD_CONFIG).map_or(true, |a| a.data.is_empty()));

    let creator = wallet(&mut env, 10 * SOL);
    let mint_kp = Keypair::new();
    let ixs = ixs_create_token(&creator.pubkey(), &mint_kp.pubkey(), None);
    let e = send(&mut env, &ixs, &creator, &[&mint_kp]).expect_err("no token without a Config");
    println!("create_token without Config: {:?}", e.error);
    assert!(env.svm.get_account(&curve_address(&mint_kp.pubkey())).is_none());

    let bettor = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &bettor, &mint_kp.pubkey(), YES, MIN_BET), gm_err::INVALID_CURVE);
    fails_with(observe(&mut env, &bettor, &mint_kp.pubkey()), gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
    fails_with(settle(&mut env, &bettor, &mint_kp.pubkey()), gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED);
    assert!(try_market(&env, &mint_kp.pubkey()).is_none());

    // A late initialize: a launch and a bet work as usual.
    let init = dumfun::ix_initialize(
        &dumfun::InitializeAccounts::standard(&env.admin.pubkey(), &raydium::AMM_CONFIG_0),
        SETUP_FEE_BPS,
        SETUP_MIGRATION_FEE,
    );
    send_tx(&mut env.svm, &[init], &env.admin, &[]).unwrap();
    let m = launch_two_sided(&mut env);
    assert_eq!(market(&env, &m.mint).yes_pool, 250_000_000);
    assert_eq!(outcome_seconds(m.created_at), OUTCOME_SECONDS, "a new token");
}

// ---------------------------------------------------------------------------------------
// Findings
// ---------------------------------------------------------------------------------------

/// A token whose curve has 100 million tokens left at hour 7, with a two-sided market
/// (0.25 SOL each side), `half_sold_seen` recorded, and a buyer who will try to buy what
/// is left.
struct FeeRace {
    env: Env,
    m: TwoSided,
    buyer: Keypair,
}

fn fee_race() -> FeeRace {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 7 * 3_600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &whale, &m.mint, 100 * MILLION_TOKENS).expect("a purchase leaves 100M tokens");
    observe(&mut env, &m.crank, &m.mint).unwrap();
    assert_eq!(market(&env, &m.mint).half_sold_seen, 1);
    let buyer = wallet(&mut env, 100 * SOL);
    FeeRace { env, m, buyer }
}

/// FINDING (DESIGN 2.11, "the one way left to make NO win"): the launchpad's ADMIN can make
/// the purchase that would sell a curve out fail, with no hold and no pause, by raising the
/// launchpad fee in front of it (1% -> 2%) and putting it back afterwards. The program
/// never reads `fee_bps`, so it sees nothing: the settings show no halt, `observe` has
/// nothing to record, and a retry that lands after the deadline makes the market NO.
///
/// The buyer's purchase is built exactly as DESIGN 4.1 says the page builds "buy what is
/// left": budget = quoted cost + 0.01 SOL, `min_tokens_out` = quote minus 1%. The extra 1%
/// fee on about 30 SOL is about 0.3 SOL, thirty times the 0.01 SOL margin.
///
/// First the counterfactual (same state, no admin transaction): the same purchase in the
/// last second sells the curve out and the market is YES. Then the attack: NO.
///
/// NARROWED by the second check: against the page's purchase (1% slippage) the lever wins
/// one attempt only, and a NO holder's small sale in front of the purchase does the same
/// with no key at all (the deadline race of section 6).
///
/// RIGHT BEHAVIOUR: DESIGN 2.11 and section 6 list this lever since the review (admin alone;
/// costs nothing; invisible to `observe`, so the crank's 5-second watch does not help), and
/// the page, the crank's "buy and settle" and the demo launcher should budget a completing
/// purchase for the launchpad's highest fee (MAX_FEE_BPS, 2%): the launchpad charges a
/// completing purchase only its exact cost and the fee at the rate in force, so the larger
/// budget costs the buyer nothing, and a fee raise can no longer make it fall short.
#[test]
fn rv_finding_admin_fee_raise_in_front_of_the_completing_purchase_makes_no_without_a_trace() {
    // Counterfactual: no admin transaction. YES.
    let mut base = fee_race();
    let d = base.m.created_at + OUTCOME_SECONDS;
    warp_to(&mut base.env, d - 1);
    let (budget, min_out) = buy_what_is_left_params(&base.env, &base.m.mint);
    send(&mut base.env, &ixs_buy(&base.buyer.pubkey(), &base.m.mint, budget, min_out), &base.buyer, &[])
        .expect("the purchase sells the curve out");
    assert_eq!(curve_fields(&base.env, &base.m.mint).completed_at, d - 1);
    settle_to(&mut base.env, &base.m.crank, &base.m.mint, STATE_YES_WON);

    // The attack.
    let mut s = fee_race();
    assert_eq!(s.m.created_at, base.m.created_at, "both sandboxes run the same clock");
    warp_to(&mut s.env, d - 1);
    let (budget2, min_out2) = buy_what_is_left_params(&s.env, &s.m.mint);
    assert_eq!((budget2, min_out2), (budget, min_out), "the buyer sends the very same purchase");
    let r = dumfun::curve_state(&s.env.svm, &s.m.mint).reserves();
    let at_2pct = dumfun::curve::quote_buy(r, budget, 200).unwrap();
    assert!(!at_2pct.completes, "at 2% the same budget does not reach the last token");
    println!(
        "budget {} lamports; fee 1% -> 2% costs {} lamports more than the budget's net allows",
        budget,
        smallest_completing_budget(r, 200) - budget
    );

    set_launchpad_fee(&mut s.env, 200); // the admin's transaction lands first
    let res = send(&mut s.env, &ixs_buy(&s.buyer.pubkey(), &s.m.mint, budget, min_out), &s.buyer, &[]);
    set_launchpad_fee(&mut s.env, 100); // and the fee is put back at once
    let cf = curve_fields(&s.env, &s.m.mint);
    assert_eq!(cf.completed_at, 0, "the curve did not sell out");
    match res {
        Ok(_) => {
            println!("the purchase went through short: {} base units left", cf.real_token_reserves);
            assert_eq!(cf.real_token_reserves, at_2pct.reserves_after.real_token);
            assert!(cf.real_token_reserves > 0);
        }
        Err(e) => assert_eq!(e.custom_code(), Some(dumfun::err::SLIPPAGE_EXCEEDED), "{e:?}"),
    }

    // The program sees nothing at all.
    assert_eq!(dumfun::config(&s.env.svm).fee_bps, 100);
    assert!(!config_fields(&s.env).shows_halt(s.m.created_at));
    gm_fails_with(observe(&mut s.env, &s.m.crank, &s.m.mint), gm_err::NOTHING_TO_MARK);

    // The buyer's retry lands one second later, in the deadline's own second: too late.
    warp_to(&mut s.env, d);
    sell_out(&mut s.env, &s.buyer, &s.m.mint);
    assert_eq!(curve_fields(&s.env, &s.m.mint).completed_at, d);
    warp_to(&mut s.env, d + SETTLE_GRACE_SECONDS);
    settle_to(&mut s.env, &s.m.crank, &s.m.mint, STATE_NO_WON);
    let (no_paid, _) = claim_ok(&mut s.env, &s.m.no, &s.m.mint);
    let (yes_paid, _) = claim_ok(&mut s.env, &s.m.yes, &s.m.mint);
    assert_eq!((no_paid, yes_paid), (500_000_000, 0));
}

/// FINDING (DESIGN 2.5, last paragraph, which said "A hold lasts up to three days" at the
/// review and is corrected since): one call of
/// `hold_graduations` lasts three days, but the GUARDIAN ALONE may call it again at any
/// time, as often as it likes (launchpad admin.rs, V4_CHANGES G1: "three days per
/// signature"). So "a token launched while a hold is running never gets a market" is not
/// bounded by three days: here a token launched an hour after the first hold's three days
/// are over still never gets a market, and nothing but the guardian's signature is needed
/// (the admin signs nothing after setup).
///
/// RIGHT BEHAVIOUR: the document says since the review that the guardian alone can renew
/// the hold as often as it likes, three days per signature, until the admin removes the
/// guardian or releases the hold (the second check showed the admin can always end it),
/// and that while it lasts no token gets a market or a bet and every open market that
/// would end NO is cancelled.
#[test]
fn rv_finding_guardian_alone_keeps_new_launches_without_a_market_beyond_three_days() {
    let mut env = setup();
    let first_end = hold_by_guardian(&mut env);
    warp_to(&mut env, first_end - 60);
    let second_end = hold_by_guardian(&mut env);
    assert_eq!(second_end, first_end - 60 + dumfun::GRADUATION_HOLD_SECONDS);

    // One hour after the first hold's three days are over.
    warp_to(&mut env, first_end + 3_600);
    let creator = wallet(&mut env, 10 * SOL);
    let late = create_token(&mut env, &creator, None);
    let bettor = wallet(&mut env, SOL);
    gm_fails_with(bet(&mut env, &bettor, &late.mint, YES, MIN_BET), gm_err::BETTING_CLOSED_HALTED);
    warp_to(&mut env, late.created_at + BETTING_SECONDS - 1);
    assert!(now(&env) < second_end, "the renewed hold covers the whole betting window");
    gm_fails_with(bet(&mut env, &bettor, &late.mint, NO, MIN_BET), gm_err::BETTING_CLOSED_HALTED);
    warp_to(&mut env, late.created_at + BETTING_SECONDS);
    gm_fails_with(bet(&mut env, &bettor, &late.mint, NO, MIN_BET), gm_err::BETTING_CLOSED_TIME);
    assert!(try_market(&env, &late.mint).is_none(), "the token never got a market");

    // And again three days later, still the guardian alone.
    warp_to(&mut env, second_end - 60);
    let third_end = hold_by_guardian(&mut env);
    warp_to(&mut env, second_end + 3_600);
    let later = create_token(&mut env, &creator, None);
    gm_fails_with(bet(&mut env, &bettor, &later.mint, YES, MIN_BET), gm_err::BETTING_CLOSED_HALTED);
    assert!(third_end > later.created_at + BETTING_SECONDS);
    assert_eq!(dumfun::config(&env.svm).guardian, env.guardian.pubkey());
}

/// FINDING (DESIGN 2.10, "Limits of this protection", second item: "On mainnet the
/// launchpad's watcher raises a hold when Raydium breaks, and a hold cancels the markets
/// (2.9)" - the sentence at the review, reworded since): a hold cancels only markets that
/// would end NO. It never cancels a YES, and it
/// does not stop a sale back to a re-opened curve. If the forcing purchase lands before the
/// watcher's hold (the watcher runs every few minutes), the forced YES stands and the
/// forcer exits through the curve seven days later for the launchpad fee twice.
///
/// "Raydium cannot be used" is simulated: nobody sends `migrate` (in the sandbox it would
/// work). Everything else is real.
///
/// RIGHT BEHAVIOUR: the sentence should say that a hold blocks the forcing purchase only if
/// it is raised before it, and cancels only markets that would end NO; a YES forced before
/// the hold stands.
#[test]
fn rv_finding_a_hold_after_a_forced_sell_out_cancels_nothing() {
    let mut env = setup();
    let creator = wallet(&mut env, 10 * SOL);
    let launch = create_token(&mut env, &creator, None);
    let c = launch.created_at;
    let forcer = wallet(&mut env, 200 * SOL);
    let no = wallet(&mut env, SOL);
    bet_ok(&mut env, &forcer, &launch.mint, YES, 250_000_000);
    bet_ok(&mut env, &no, &launch.mint, NO, 250_000_000);

    // Others buy the curve to half.
    warp_to(&mut env, c + 600);
    let crowd = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &crowd, &launch.mint, MIN_TOKENS_LEFT).expect("to half");

    // Raydium breaks; before the watcher reacts, the YES holder buys the rest.
    warp_to(&mut env, c + 3_600);
    let forced = sell_out(&mut env, &forcer, &launch.mint);
    let completed_at = curve_fields(&env, &launch.mint).completed_at;
    warp_by(&mut env, 120);
    hold_by_guardian(&mut env); // the watcher's hold, two minutes later
    assert!(config_fields(&env).shows_halt(c));
    settle_to(&mut env, &no, &launch.mint, STATE_YES_WON); // settled by the loser himself
    let (won, _) = claim_ok(&mut env, &forcer, &launch.mint);
    assert_eq!(won, 500_000_000);

    // Seven days after the sell-out, during a renewed hold, the forcer sells everything back.
    warp_to(&mut env, completed_at + dumfun::REOPEN_DELAY_SECONDS);
    hold_by_guardian(&mut env);
    let tokens = tokens_of(&env, &forcer.pubkey(), &launch.mint);
    assert_eq!(tokens, forced.quote.tokens_out);
    let sold = sell_tokens(&mut env, &forcer, &launch.mint, tokens);
    let paid = forced.quote.sol_to_curve + forced.quote.fee;
    let trade_loss = paid - sold.quote.sol_to_seller;
    println!(
        "forcer paid {paid} lamports for the last {tokens} base units, got {} back from the curve: \
         trade loss {trade_loss} lamports; market win {} lamports",
        sold.quote.sol_to_seller,
        won - 250_000_000
    );
    // DESIGN 2.10 prices this at about 1.36 SOL from the half-way point at a 1% fee.
    assert!(trade_loss > 1_300_000_000 && trade_loss < 1_400_000_000);
}

/// FINDING (DESIGN 2.11 second note and section 6 row "Dum.fun's own keys", which said at
/// the review: "a hold raised and released within seconds at a deadline, seen by nobody,
/// can make a NO"; both are corrected since): the gap is not limited to a hold of seconds.
/// A hold of any length that is still up at the token's deadline leaves no trace once the
/// admin has released it, if nobody sent `observe` while it was up and nobody sent `settle`
/// between the deadline + 60 seconds and the release. (The second check,
/// rv_verify_launchpad.rs, narrowed the first wording "at any time in the token's life": a
/// hold released before the deadline leaves YES possible, and one `observe` or one `settle`
/// while the hold is up cancels the market.) Here a routine sequence with no bad intent:
/// the guardian's hold at hour
/// 2 (the watcher saw a Raydium change), buyers fill the curve behind the hold to its last
/// base unit by hour 5 (INTEGRATION.md tells apps to cap purchases just below what is left
/// during a hold), a buyer's completing purchase is refused (GraduationOnHold), the guardian
/// renews the hold before each three-day lapse while the new Raydium version is tested, the
/// completing purchase is still refused in the last second before the deadline, the admin
/// releases the hold an hour after the deadline (the new Raydium version tested fine), and
/// the last base unit is bought then. Nobody sent `observe` during the hold, from hour 2 to
/// an hour after the deadline (the crank, one PC on devnet, was off; no bettor pressed
/// "Update market"). Result: NO, although only the hold kept the curve from selling out
/// from hour 5 on.
///
/// Since the limit became 7 days, one hold (three days) no longer covers a token's window:
/// a single hold raised at hour 2 lapses at hour 74, the curve can then be sold out before
/// the deadline, and the market is YES (rv_verify_launchpad.rs shows it). The NO of this
/// finding needs a hold that is kept up, by renewals, until the deadline.
///
/// RIGHT BEHAVIOUR (DESIGN 2.9: "a NO only counts if no halt was seen"): cancelled, state 4.
/// The program cannot see a released hold, so at least the documents should state the gap
/// as it is: any hold released before anybody observed it, with the crank (or a bettor)
/// as the only protection; a crank outage during a hold that is later released turns such
/// markets into NO.
#[test]
fn rv_finding_a_long_hold_released_before_anybody_observed_makes_a_no_that_only_the_hold_caused() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    let d = m.created_at + OUTCOME_SECONDS;

    warp_to(&mut env, m.created_at + 2 * 3_600);
    let first_end = hold_by_guardian(&mut env);
    assert!(first_end < d, "one three-day hold lapses long before the deadline");

    // Buyers fill the curve behind the hold, to its last base unit.
    warp_to(&mut env, m.created_at + 5 * 3_600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &whale, &m.mint, 1).expect("a purchase leaves the last base units");
    let left = curve_fields(&env, &m.mint).real_token_reserves;
    println!("left on the curve at hour 5: {left} base units");
    assert!(left > 0 && left < MILLION_TOKENS / 1_000);
    let buyer = wallet(&mut env, 10 * SOL);
    let r = dumfun::curve_state(&env.svm, &m.mint).reserves();
    let budget = smallest_completing_budget(r, 100);
    fails_with(
        send(&mut env, &ixs_buy(&buyer.pubkey(), &m.mint, budget, left), &buyer, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );

    // The guardian renews the hold before each lapse, until past the release; in the last
    // second before the deadline the completing purchase is still refused.
    let last_end = keep_hold_up_past(&mut env, first_end, d + 3_600);
    warp_to(&mut env, d - 1);
    assert!(last_end > d + 3_600);
    fails_with(
        send(&mut env, &ixs_buy(&buyer.pubkey(), &m.mint, budget, left), &buyer, &[]),
        dumfun::err::GRADUATION_ON_HOLD,
    );
    assert_eq!(curve_fields(&env, &m.mint).real_token_reserves, left, "nothing bought since hour 5");

    // An hour after the deadline the admin releases the hold; the last units are bought.
    warp_to(&mut env, d + 3_600);
    assert!(dumfun::config(&env.svm).graduation_hold_until > now(&env), "the hold is still in force");
    release_hold(&mut env);
    assert!(!config_fields(&env).shows_halt(m.created_at));
    sell_out(&mut env, &buyer, &m.mint);
    assert_eq!(curve_fields(&env, &m.mint).completed_at, d + 3_600);
    assert_eq!(market(&env, &m.mint).halt_seen, 0, "nobody observed");
    settle_to(&mut env, &m.crank, &m.mint, STATE_NO_WON);
    let (no_paid, _) = claim_ok(&mut env, &m.no, &m.mint);
    assert_eq!(no_paid, 500_000_000);
}

/// INFO (DESIGN 2.9, the 60-second margin): a cluster outage across a deadline acts like a
/// halt that nobody can show: no purchase can land, the clock jumps, and the first `settle`
/// after the restart records NO. The program cannot tell an outage from a dead curve.
/// (At the review the 60 seconds were argued against "a small correction of the cluster
/// clock"; that sentence of 2.9 is reworded since, and section 6 has a row for the outage.)
#[test]
fn rv_info_clock_jump_across_the_deadline_records_no() {
    let mut env = setup();
    let m = launch_two_sided(&mut env);
    warp_to(&mut env, m.created_at + 7 * 3_600);
    let whale = wallet(&mut env, 100 * SOL);
    buy_until_left(&mut env, &whale, &m.mint, 20 * MILLION_TOKENS).expect("20M left");
    let d = m.created_at + OUTCOME_SECONDS;
    warp_to(&mut env, d - 30);
    // A buyer is ready; the cluster stops for an hour; the clock jumps.
    warp_to(&mut env, d + 3_600);
    sell_out(&mut env, &whale, &m.mint);
    assert_eq!(curve_fields(&env, &m.mint).completed_at, d + 3_600);
    settle_to(&mut env, &m.crank, &m.mint, STATE_NO_WON);
}
