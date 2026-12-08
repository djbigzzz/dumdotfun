//! limit_change: the change of 8 December 2026 does what was decided and nothing else.
//!
//! The decision: YES now needs a sell-out less than 7 days after the token's creation
//! (it was 24 hours), and a token keeps the limit it was launched with, so no running bet
//! changes its terms. A token created before `OLD_LIMIT_BEFORE` (8 December 2026, 17:00:00
//! UTC) keeps 24 hours; a token created at that second or later has 7 days. The limit of
//! one token is `outcome_seconds(created_at)`.
//!
//! What this file proves, all with real transactions in the sandbox:
//! - a token created one second before the change keeps 24 hours; a token created at the
//!   change has 7 days (the NO boundary: TooEarly at the deadline + 59, NO at + 60);
//! - the YES boundary on both sides of the change (a sell-out one second before the
//!   deadline is YES, at the deadline it is NO);
//! - an old and a new token in one sandbox, two seconds apart, each settle by their own
//!   limit, do not touch each other, and pay what the payout table says;
//! - nothing else moved: betting still closes 6 hours after creation, and a one-sided
//!   market is still cancelled as soon as betting is over;
//! - no running bet changes its terms: the build made before the change and the current
//!   build give the same result at every step for tokens created before the change, and
//!   differ only for tokens created at or after it (needs the earlier build on disk:
//!   target/before-week-rule/graduation_markets-default.so, or GM_OLD_PROGRAM_SO; without
//!   it that test prints a note and passes);
//! - the numbers: OLD_LIMIT_BEFORE is 2026-12-08T17:00:00Z, the two limits are 7 days and
//!   24 hours, and the harness's copies equal the program's source.

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

// ---------------------------------------------------------------------------------------
// The people, the bets, and small helpers
// ---------------------------------------------------------------------------------------

const BETTOR_START: u64 = 2 * SOL;
/// Enough for several sell-outs (the whole curve costs about 86 SOL).
const WHALE_START: u64 = 400 * SOL;
/// The three bets on every market here: A YES 0.2 SOL, B NO 0.15 SOL, C NO 0.05 SOL.
const A_YES: u64 = 200_000_000;
const B_NO: u64 = 150_000_000;
const C_NO: u64 = 50_000_000;
const YES_POOL: u64 = A_YES;
const NO_POOL: u64 = B_NO + C_NO;
/// When YES wins: A gets 0.2 + 0.2 x 0.2 / 0.2 = 0.4 SOL; B and C get 0.
const A_PAYOUT_ON_YES: u64 = 400_000_000;
/// When NO wins: B gets 0.15 + 0.15 x 0.2 / 0.2 = 0.3 SOL, C 0.05 + 0.05 = 0.1 SOL; A 0.
const B_PAYOUT_ON_NO: u64 = 300_000_000;
const C_PAYOUT_ON_NO: u64 = 100_000_000;

/// The SHA-256 of the build made before the change (the 24-hour rule for every token).
const OLD_PROGRAM_SHA256: &str = "4d63b7491b5b31ddc18f45255051a0cf206093349c3b0e0d7d42c563af91aaf2";

/// A keypair from a fixed seed: sha256 of a label. Fixed keys make the accounts of two
/// sandboxes comparable byte for byte. Throwaway keys, in memory only.
fn fixed_keypair(label: &str) -> Keypair {
    let seed: [u8; 32] = Sha256::digest(format!("limit_change: {label}").as_bytes()).into();
    Keypair::new_from_array(seed)
}

fn person(env: &mut Env, label: &str, lamports: u64) -> Keypair {
    let kp = fixed_keypair(label);
    airdrop(&mut env.svm, &kp.pubkey(), lamports).expect("airdrop to a fixed key");
    kp
}

/// Everybody a test needs. Create once per sandbox.
struct People {
    creator: Keypair,
    a: Keypair,
    b: Keypair,
    c: Keypair,
    /// Buys curves out.
    whale: Keypair,
    /// Sends `settle`.
    crank: Keypair,
}

impl People {
    fn new(env: &mut Env) -> Self {
        Self {
            creator: person(env, "creator", 10 * SOL),
            a: person(env, "a", BETTOR_START),
            b: person(env, "b", BETTOR_START),
            c: person(env, "c", BETTOR_START),
            whale: person(env, "whale", WHALE_START),
            crank: person(env, "crank", SOL),
        }
    }

    fn bettors(&self) -> [&Keypair; 3] {
        [&self.a, &self.b, &self.c]
    }
}

/// A token and the curve's `created_at`.
struct Token {
    mint: Address,
    t0: i64,
}

impl Token {
    /// The end of this token's limit: `created_at` + `outcome_seconds(created_at)`.
    fn deadline(&self) -> i64 {
        self.t0 + outcome_seconds(self.t0)
    }
}

/// Creates a token now, with a fixed mint (from `label`), by the launchpad's real
/// `create_token`.
fn launch(env: &mut Env, p: &People, label: &str) -> Token {
    let mint_keypair = fixed_keypair(&format!("mint {label}"));
    let mint = mint_keypair.pubkey();
    let t = now(env);
    send(env, &ixs_create_token(&p.creator.pubkey(), &mint, None), &p.creator, &[&mint_keypair])
        .unwrap_or_else(|e| panic!("create_token of {label} failed:\n{e:?}"));
    let c = curve_fields(env, &mint);
    assert_eq!((c.created_at, c.completed_at), (t, 0), "created_at is the clock at creation");
    Token { mint, t0: t }
}

/// The three bets (A YES, B NO, C NO) now, each checked to the lamport by `bet_ok`.
fn two_sided(env: &mut Env, p: &People, tok: &Token) {
    bet_ok(env, &p.a, &tok.mint, YES, A_YES);
    bet_ok(env, &p.b, &tok.mint, NO, B_NO);
    bet_ok(env, &p.c, &tok.mint, NO, C_NO);
    let m = market(env, &tok.mint);
    assert_eq!((m.created_at, m.yes_pool, m.no_pool, m.state), (tok.t0, YES_POOL, NO_POOL, STATE_OPEN));
}

/// Lamports, owner and data of an account (None when it does not exist).
fn raw(env: &Env, address: &Address) -> Option<(u64, Address, Vec<u8>)> {
    env.svm.get_account(address).map(|a| (a.lamports, a.owner, a.data))
}

/// The market and every position of a token, raw.
fn raw_market_and_positions(env: &Env, p: &People, mint: &Address) -> Vec<Option<(u64, Address, Vec<u8>)>> {
    let mut all = vec![raw(env, &market_address(mint))];
    all.extend(p.bettors().iter().map(|k| raw(env, &position_of(mint, &k.pubkey()))));
    all
}

/// `settle` must fail with `code` from this program and change nothing.
fn settle_refused(env: &mut Env, p: &People, mint: &Address, code: u32) {
    let before = raw_market_and_positions(env, p, mint);
    gm_fails_with(settle(env, &p.crank, mint), code);
    assert_eq!(raw_market_and_positions(env, p, mint), before, "a refused settle changes nothing");
}

/// `settle` must succeed with `state`: only `state` and `settled_at` (the clock) change,
/// no SOL moves, no position changes.
fn settle_ok(env: &mut Env, p: &People, mint: &Address, state: u8) {
    let before = market(env, mint);
    let positions = raw_market_and_positions(env, p, mint)[1..].to_vec();
    let lamports = balance(env, &market_address(mint));
    settle(env, &p.crank, mint).unwrap_or_else(|e| panic!("settle failed:\n{e:?}"));
    assert_eq!(
        market(env, mint),
        MarketAccount { state, settled_at: now(env), ..before },
        "settle writes the state and settled_at and nothing else"
    );
    assert_eq!(balance(env, &market_address(mint)), lamports, "settle moves no SOL");
    assert_eq!(raw_market_and_positions(env, p, mint)[1..].to_vec(), positions, "settle does not touch a position");
}

/// Moves the clock to `t` and sells the curve out there; the launchpad stamps
/// `completed_at` with the clock of that purchase.
fn sell_out_at(env: &mut Env, p: &People, tok: &Token, t: i64) {
    warp_to(env, t);
    sell_out(env, &p.whale, &tok.mint);
    let c = curve_fields(env, &tok.mint);
    assert_eq!((c.real_token_reserves, c.completed_at), (0, t), "completed_at is the clock of the sell-out");
}

/// Every bettor claims; each payout is checked against the table by `claim_ok`. Returns
/// (A, B, C).
fn claim_all(env: &mut Env, p: &People, mint: &Address) -> (u64, u64, u64) {
    let (pa, _) = claim_ok(env, &p.a, mint);
    let (pb, _) = claim_ok(env, &p.b, mint);
    let (pc, _) = claim_ok(env, &p.c, mint);
    (pa, pb, pc)
}

// ---------------------------------------------------------------------------------------
// 1 and 2: the NO boundary on both sides of the change
// ---------------------------------------------------------------------------------------

/// A token created one second before the change keeps 24 hours: settle is refused with
/// TooEarly at created_at + 86,400 + 59 and records NO at + 86,400 + 60.
#[test]
fn token_created_one_second_before_the_change_keeps_24_hours() {
    let mut env = setup_before_change();
    let p = People::new(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE - 1);
    let tok = launch(&mut env, &p, "old");
    assert_eq!(tok.t0, OLD_LIMIT_BEFORE - 1);
    assert_eq!(tok.deadline(), tok.t0 + 86_400, "an old token: 24 hours");
    two_sided(&mut env, &p, &tok);

    warp_to(&mut env, tok.t0 + BETTING_SECONDS);
    settle_refused(&mut env, &p, &tok.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, tok.t0 + 86_400 + 59);
    settle_refused(&mut env, &p, &tok.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, tok.t0 + 86_400 + 60);
    settle_ok(&mut env, &p, &tok.mint, STATE_NO_WON);
    assert_eq!(market(&env, &tok.mint).settled_at, tok.t0 + 86_460);
}

/// A token created exactly at the change has 7 days: settle is refused at created_at +
/// 86,400 + 60 (where an old token would already be NO) and at + 604,800 + 59, and
/// records NO at + 604,800 + 60.
#[test]
fn token_created_at_the_change_has_7_days() {
    let mut env = setup_before_change();
    let p = People::new(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE);
    let tok = launch(&mut env, &p, "new");
    assert_eq!(tok.t0, OLD_LIMIT_BEFORE);
    assert_eq!(tok.deadline(), tok.t0 + 604_800, "a new token: 7 days");
    two_sided(&mut env, &p, &tok);

    warp_to(&mut env, tok.t0 + 86_400 + 60);
    settle_refused(&mut env, &p, &tok.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, tok.t0 + 604_800 + 59);
    settle_refused(&mut env, &p, &tok.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, tok.t0 + 604_800 + 60);
    settle_ok(&mut env, &p, &tok.mint, STATE_NO_WON);
    assert_eq!(market(&env, &tok.mint).settled_at, tok.t0 + 604_860);
}

// ---------------------------------------------------------------------------------------
// 3: the YES boundary on both sides of the change
// ---------------------------------------------------------------------------------------

/// Two tokens created in the same second, one second before the change. The first sells
/// out at created_at + 86,399: YES at once. The second sells out at + 86,400 (the old
/// deadline): settle is refused until + 86,460, and then records NO.
#[test]
fn old_token_sold_out_at_24_hours_minus_one_second_is_yes_and_at_24_hours_is_no() {
    let mut env = setup_before_change();
    let p = People::new(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE - 1);
    let early = launch(&mut env, &p, "old sold out at 86399");
    let late = launch(&mut env, &p, "old sold out at 86400");
    assert_eq!((early.t0, late.t0), (OLD_LIMIT_BEFORE - 1, OLD_LIMIT_BEFORE - 1));
    two_sided(&mut env, &p, &early);
    two_sided(&mut env, &p, &late);

    sell_out_at(&mut env, &p, &early, early.t0 + 86_399);
    settle_ok(&mut env, &p, &early.mint, STATE_YES_WON);

    sell_out_at(&mut env, &p, &late, late.t0 + 86_400);
    settle_refused(&mut env, &p, &late.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, late.t0 + 86_400 + 59);
    settle_refused(&mut env, &p, &late.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, late.t0 + 86_400 + 60);
    settle_ok(&mut env, &p, &late.mint, STATE_NO_WON);
}

/// Three tokens created in the same second, at the change. Sold out at created_at +
/// 86,400 (where an old token's sell-out no longer counts): YES. Sold out at + 604,799:
/// YES. Sold out at + 604,800: refused until + 604,860, then NO.
#[test]
fn new_token_sold_out_at_24_hours_or_7_days_minus_one_second_is_yes_and_at_7_days_is_no() {
    let mut env = setup_before_change();
    let p = People::new(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE);
    let day = launch(&mut env, &p, "new sold out at 86400");
    let week_minus_one = launch(&mut env, &p, "new sold out at 604799");
    let week = launch(&mut env, &p, "new sold out at 604800");
    for tok in [&day, &week_minus_one, &week] {
        assert_eq!(tok.t0, OLD_LIMIT_BEFORE);
        two_sided(&mut env, &p, tok);
    }

    sell_out_at(&mut env, &p, &day, day.t0 + 86_400);
    settle_ok(&mut env, &p, &day.mint, STATE_YES_WON);

    sell_out_at(&mut env, &p, &week_minus_one, week_minus_one.t0 + 604_799);
    settle_ok(&mut env, &p, &week_minus_one.mint, STATE_YES_WON);

    sell_out_at(&mut env, &p, &week, week.t0 + 604_800);
    settle_refused(&mut env, &p, &week.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, week.t0 + 604_800 + 59);
    settle_refused(&mut env, &p, &week.mint, gm_err::TOO_EARLY);
    warp_to(&mut env, week.t0 + 604_800 + 60);
    settle_ok(&mut env, &p, &week.mint, STATE_NO_WON);
}

// ---------------------------------------------------------------------------------------
// 4: an old and a new token in one sandbox
// ---------------------------------------------------------------------------------------

/// An old token (created one second before the change) and a new one (one second after),
/// two seconds apart, with the same three bets each. The old one's NO at its 24 hours +
/// 60 seconds leaves the new market and its positions byte for byte as they were, and the
/// new market is still refused then. The old market pays B 0.3 and C 0.1 SOL. The new
/// token sells out after three days, which still counts for it: YES, A is paid 0.4 SOL.
#[test]
fn old_and_new_token_in_one_sandbox_each_settle_by_their_own_limit() {
    let mut env = setup_before_change();
    let p = People::new(&mut env);
    warp_to(&mut env, OLD_LIMIT_BEFORE - 1);
    let old = launch(&mut env, &p, "old");
    warp_by(&mut env, 2);
    let new = launch(&mut env, &p, "new");
    assert_eq!((old.t0, new.t0), (OLD_LIMIT_BEFORE - 1, OLD_LIMIT_BEFORE + 1));
    assert_eq!((old.deadline(), new.deadline()), (old.t0 + 86_400, new.t0 + 604_800));
    two_sided(&mut env, &p, &old);
    two_sided(&mut env, &p, &new);

    warp_to(&mut env, old.t0 + 86_400 + 59);
    settle_refused(&mut env, &p, &old.mint, gm_err::TOO_EARLY);
    settle_refused(&mut env, &p, &new.mint, gm_err::TOO_EARLY);

    warp_to(&mut env, old.t0 + 86_400 + 60);
    let new_before = raw_market_and_positions(&env, &p, &new.mint);
    settle_ok(&mut env, &p, &old.mint, STATE_NO_WON);
    assert_eq!(
        raw_market_and_positions(&env, &p, &new.mint),
        new_before,
        "the old market's NO does not touch the new market or its positions"
    );
    settle_refused(&mut env, &p, &new.mint, gm_err::TOO_EARLY);

    // The old market pays its winners (NO): stake plus a share of the YES pool.
    assert_eq!(claim_all(&mut env, &p, &old.mint), (0, B_PAYOUT_ON_NO, C_PAYOUT_ON_NO));
    assert_eq!(market(&env, &old.mint).paid_out, YES_POOL + NO_POOL, "these stakes divide exactly");
    assert_eq!(raw_market_and_positions(&env, &p, &new.mint), new_before, "the claims do not touch the new market");

    // The new token sells out three days after its creation: inside its 7 days.
    sell_out_at(&mut env, &p, &new, new.t0 + 3 * 86_400);
    settle_ok(&mut env, &p, &new.mint, STATE_YES_WON);
    assert_eq!(claim_all(&mut env, &p, &new.mint), (A_PAYOUT_ON_YES, 0, 0));
    assert_eq!(market(&env, &new.mint).paid_out, YES_POOL + NO_POOL);
    assert_eq!(market(&env, &old.mint).state, STATE_NO_WON, "the old result stands");
}

// ---------------------------------------------------------------------------------------
// 5: nothing else moved
// ---------------------------------------------------------------------------------------

/// For a new token betting still closes at created_at + 21,600 exactly: a bet at + 21,599
/// is accepted, at + 21,600 refused with BettingClosedTime. The market has only a YES
/// bet, and it is cancelled at + 21,600, as soon as betting is over (not after the 7
/// days); A gets the stake back.
#[test]
fn new_token_betting_still_closes_at_6_hours_and_one_sided_market_is_cancelled_then() {
    let mut env = setup();
    let p = People::new(&mut env);
    let tok = launch(&mut env, &p, "new");
    assert!(tok.t0 >= OLD_LIMIT_BEFORE);
    assert_eq!(tok.deadline(), tok.t0 + OUTCOME_SECONDS, "a new token: 7 days");

    warp_to(&mut env, tok.t0 + BETTING_SECONDS - 1);
    bet_ok(&mut env, &p.a, &tok.mint, YES, A_YES);
    // Betting is not over yet, so the one-sided market is not cancelled yet.
    settle_refused(&mut env, &p, &tok.mint, gm_err::TOO_EARLY);

    warp_to(&mut env, tok.t0 + BETTING_SECONDS);
    let before = raw_market_and_positions(&env, &p, &tok.mint);
    gm_fails_with(bet(&mut env, &p.b, &tok.mint, NO, B_NO), gm_err::BETTING_CLOSED_TIME);
    assert_eq!(raw_market_and_positions(&env, &p, &tok.mint), before, "a refused bet changes nothing");
    assert!(try_position(&env, &tok.mint, &p.b.pubkey()).is_none());

    settle_ok(&mut env, &p, &tok.mint, STATE_CANCELLED_ONE_SIDED);
    let m = market(&env, &tok.mint);
    assert_eq!((m.settled_at, m.yes_pool, m.no_pool), (tok.t0 + 21_600, A_YES, 0));
    assert!(m.settled_at < tok.deadline());
    let (pa, _) = claim_ok(&mut env, &p.a, &tok.mint);
    assert_eq!(pa, A_YES, "a cancelled market gives the stake back");
}

// ---------------------------------------------------------------------------------------
// 6: no running bet changes its terms (the build before the change against the current)
// ---------------------------------------------------------------------------------------

/// The build made before the change: `target/before-week-rule/graduation_markets-default.so`
/// in the workspace root, or the file named by `GM_OLD_PROGRAM_SO`.
fn old_program_so_path() -> PathBuf {
    match std::env::var_os("GM_OLD_PROGRAM_SO") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/before-week-rule/graduation_markets-default.so"),
    }
}

/// The earlier build, checked by SHA-256; `None` (with a note) when the file is not there:
/// it is not part of the public repository.
fn old_program_elf() -> Option<Vec<u8>> {
    let path = old_program_so_path();
    match std::fs::read(&path) {
        Ok(bytes) => {
            assert_eq!(
                sha256_hex(&bytes),
                OLD_PROGRAM_SHA256,
                "{} is not the build made before the change",
                path.display()
            );
            Some(bytes)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!(
                "NOTE: the build made before the change is not at {} (it is not part of the \
                 public repository; GM_OLD_PROGRAM_SO names another path). The comparison of \
                 the two builds was not run.",
                path.display()
            );
            None
        }
        Err(e) => panic!("cannot read {}: {e}", path.display()),
    }
}

/// What one step of a script did.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Accepted,
    /// The custom error code, and whether the failing instruction was this program's.
    Refused { code: Option<u32>, by_this_program: bool },
    /// A claim and the amount it paid.
    Paid(u64),
    /// Lamports of every wallet of the script at the end.
    Balances(Vec<u64>),
}

const TOO_EARLY: Outcome = Outcome::Refused { code: Some(gm_err::TOO_EARLY), by_this_program: true };
const NOT_OPEN: Outcome = Outcome::Refused { code: Some(gm_err::MARKET_NOT_OPEN), by_this_program: true };

fn outcome_of(result: &TxResult) -> Outcome {
    match result {
        Ok(_) => Outcome::Accepted,
        Err(e) => Outcome::Refused {
            code: e.custom_code(),
            by_this_program: failing_program(e) == Some(gm_program_id()),
        },
    }
}

/// One step of a script and everything it left behind on that token.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    what: String,
    at: i64,
    outcome: Outcome,
    /// `state` and `settled_at` of the market (None: no market).
    state: Option<(u8, i64)>,
    /// The market and the three positions, raw (lamports, owner, data).
    accounts: Vec<Option<(u64, Address, Vec<u8>)>>,
}

struct Script<'a> {
    env: &'a mut Env,
    p: &'a People,
    steps: Vec<Step>,
}

impl Script<'_> {
    fn record(&mut self, what: String, mint: &Address, outcome: Outcome) {
        let state = try_market(self.env, mint).map(|m| (m.state, m.settled_at));
        let accounts = raw_market_and_positions(self.env, self.p, mint);
        self.steps.push(Step { what, at: now(self.env), outcome, state, accounts });
    }

    fn launch(&mut self, label: &str) -> Token {
        let tok = launch(self.env, self.p, label);
        self.record(format!("{label}: create"), &tok.mint, Outcome::Accepted);
        tok
    }

    fn bets(&mut self, label: &str, tok: &Token) {
        two_sided(self.env, self.p, tok);
        self.record(format!("{label}: bets"), &tok.mint, Outcome::Accepted);
    }

    /// `settle` at created_at + `offset`; the result is recorded, not judged.
    fn settle_at(&mut self, label: &str, tok: &Token, offset: i64) {
        warp_to(self.env, tok.t0 + offset);
        let result = settle(self.env, &self.p.crank, &tok.mint);
        self.record(format!("{label}: settle at +{offset}"), &tok.mint, outcome_of(&result));
    }

    fn sell_out_at(&mut self, label: &str, tok: &Token, offset: i64) {
        sell_out_at(self.env, self.p, tok, tok.t0 + offset);
        self.record(format!("{label}: sold out at +{offset}"), &tok.mint, Outcome::Accepted);
    }

    fn claims(&mut self, label: &str, tok: &Token) {
        let p = self.p;
        for (name, k) in [("A", &p.a), ("B", &p.b), ("C", &p.c)] {
            let (amount, _) = claim_ok(self.env, k, &tok.mint);
            self.record(format!("{label}: claim of {name}"), &tok.mint, Outcome::Paid(amount));
        }
    }

    fn balances(&mut self, mint: &Address) {
        let p = self.p;
        let all = [&p.creator, &p.a, &p.b, &p.c, &p.whale, &p.crank]
            .iter()
            .map(|k| balance(self.env, &k.pubkey()))
            .collect();
        self.record("wallets at the end".to_string(), mint, Outcome::Balances(all));
    }
}

/// The recorded step called `what`.
fn step<'a>(steps: &'a [Step], what: &str) -> &'a Step {
    steps.iter().find(|s| s.what == what).unwrap_or_else(|| panic!("no step `{what}`"))
}

/// The fixed script for tokens created before the change (at the kit's start, 22 November
/// 2026). Token a: bets, no sell-out. Token b: sold out at + 86,399. Token c: sold out at
/// + 86,400. Settle attempts at + 6 hours, + 86,399, + 86,400, + 86,459, + 86,460; then
/// every claim and every wallet's balance.
fn script_before_change(env: &mut Env) -> Vec<Step> {
    let p = People::new(env);
    let mut s = Script { env, p: &p, steps: Vec::new() };
    let a = s.launch("a");
    let b = s.launch("b");
    let c = s.launch("c");
    assert!(a.t0 < OLD_LIMIT_BEFORE && a.t0 == b.t0 && b.t0 == c.t0);
    for (label, tok) in [("a", &a), ("b", &b), ("c", &c)] {
        s.bets(label, tok);
    }
    for (label, tok) in [("a", &a), ("b", &b), ("c", &c)] {
        s.settle_at(label, tok, BETTING_SECONDS);
    }
    s.settle_at("a", &a, 86_399);
    s.sell_out_at("b", &b, 86_399);
    s.settle_at("b", &b, 86_399);
    s.sell_out_at("c", &c, 86_400);
    s.settle_at("c", &c, 86_400);
    s.settle_at("a", &a, 86_400);
    s.settle_at("a", &a, 86_459);
    s.settle_at("c", &c, 86_459);
    s.settle_at("a", &a, 86_460);
    s.settle_at("c", &c, 86_460);
    s.settle_at("b", &b, 86_460);
    for (label, tok) in [("a", &a), ("b", &b), ("c", &c)] {
        s.claims(label, tok);
    }
    s.balances(&a.mint);
    s.steps
}

/// The fixed script around the change. Token d: created one second before the change.
/// Tokens e and f: created at the change; f sells out at + 86,400. Settle attempts at
/// + 86,400, + 86,460 (one second later for d) and + 604,860; then d's claims.
fn script_around_change(env: &mut Env) -> Vec<Step> {
    let p = People::new(env);
    let mut s = Script { env, p: &p, steps: Vec::new() };
    warp_to(s.env, OLD_LIMIT_BEFORE - 1);
    let d = s.launch("d");
    warp_to(s.env, OLD_LIMIT_BEFORE);
    let e = s.launch("e");
    let f = s.launch("f");
    for (label, tok) in [("d", &d), ("e", &e), ("f", &f)] {
        s.bets(label, tok);
    }
    s.sell_out_at("f", &f, 86_400);
    s.settle_at("f", &f, 86_400);
    s.settle_at("d", &d, 86_460);
    s.settle_at("e", &e, 86_459);
    s.settle_at("e", &e, 86_460);
    s.settle_at("f", &f, 86_460);
    s.settle_at("e", &e, 604_860);
    s.claims("d", &d);
    s.steps
}

fn assert_same_steps(before: &[Step], current: &[Step]) {
    assert_eq!(
        before.iter().map(|s| &s.what).collect::<Vec<_>>(),
        current.iter().map(|s| &s.what).collect::<Vec<_>>(),
        "the two runs took different steps"
    );
    for (old, new) in before.iter().zip(current) {
        assert_eq!(old, new, "step `{}`: the build before the change and the current build differ", new.what);
    }
}

/// For tokens created before the change, the build made before the change and the current
/// build give the same result at every step: accepted or the same error, the same market
/// state and settled_at, the same bytes of the market and of every position, the same
/// payouts and the same wallet balances at the end.
#[test]
fn no_running_bet_changes_its_terms_both_builds_agree_on_tokens_created_before_the_change() {
    let Some(old_elf) = old_program_elf() else { return };
    let mut before_env = setup_with_program(None, &old_elf);
    let mut current_env = setup_before_change();
    assert_eq!(now(&before_env), now(&current_env), "both sandboxes start at the same second");

    let before = script_before_change(&mut before_env);
    let current = script_before_change(&mut current_env);
    assert_same_steps(&before, &current);

    // And what they agree on is the 24-hour rule (both runs are equal, so one is checked).
    let s = |what: &str| step(&current, what);
    let t0 = s("a: create").at;
    for what in ["a: settle at +21600", "b: settle at +21600", "c: settle at +21600"] {
        assert_eq!(s(what).outcome, TOO_EARLY, "{what}");
    }
    for what in ["a: settle at +86399", "c: settle at +86400", "a: settle at +86400", "a: settle at +86459", "c: settle at +86459"] {
        assert_eq!(s(what).outcome, TOO_EARLY, "{what}");
        assert_eq!(s(what).state, Some((STATE_OPEN, 0)), "{what}");
    }
    assert_eq!(s("b: settle at +86399").outcome, Outcome::Accepted);
    assert_eq!(s("b: settle at +86399").state, Some((STATE_YES_WON, t0 + 86_399)));
    assert_eq!(s("b: settle at +86460").outcome, NOT_OPEN);
    for what in ["a: settle at +86460", "c: settle at +86460"] {
        assert_eq!(s(what).outcome, Outcome::Accepted, "{what}");
        assert_eq!(s(what).state, Some((STATE_NO_WON, t0 + 86_460)), "{what}");
    }
    for (label, paid) in [("a", [0, B_PAYOUT_ON_NO, C_PAYOUT_ON_NO]), ("b", [A_PAYOUT_ON_YES, 0, 0]), ("c", [0, B_PAYOUT_ON_NO, C_PAYOUT_ON_NO])] {
        for (name, amount) in ["A", "B", "C"].iter().zip(paid) {
            assert_eq!(s(&format!("{label}: claim of {name}")).outcome, Outcome::Paid(amount));
        }
    }
}

/// Where the two builds differ: only for tokens created at or after the change. Token d,
/// created one second before, gets the same NO from both. Token e, created at the change
/// and never sold out: the earlier build records NO at + 86,460, the current build refuses
/// there (TooEarly) and records NO at + 604,860. Token f, created at the change and sold
/// out at + 86,400: the earlier build refuses then and records NO at + 86,460; the current
/// build records YES at + 86,400.
#[test]
fn the_builds_differ_only_for_tokens_created_at_or_after_the_change() {
    let Some(old_elf) = old_program_elf() else { return };
    let mut before_env = setup_with_program(None, &old_elf);
    let mut current_env = setup_before_change();
    let before = script_around_change(&mut before_env);
    let current = script_around_change(&mut current_env);

    // Token d (created before the change): every step the same.
    let only_d = |steps: &[Step]| steps.iter().filter(|s| s.what.starts_with("d:")).cloned().collect::<Vec<_>>();
    assert_same_steps(&only_d(&before), &only_d(&current));
    let d0 = step(&before, "d: create").at;
    assert_eq!(d0, OLD_LIMIT_BEFORE - 1);
    let d_settle = step(&before, "d: settle at +86460");
    assert_eq!((&d_settle.outcome, d_settle.state), (&Outcome::Accepted, Some((STATE_NO_WON, d0 + 86_460))));

    let t0 = OLD_LIMIT_BEFORE;
    let result = |steps: &[Step], what: &str| {
        let s = step(steps, what);
        (s.outcome.clone(), s.state)
    };
    let open = Some((STATE_OPEN, 0));

    // Before e's and f's sell-out moment, both builds still agree.
    for what in ["e: create", "f: create", "e: bets", "f: bets"] {
        assert_eq!(result(&before, what), result(&current, what), "{what}");
    }
    assert_eq!(result(&before, "e: settle at +86459"), (TOO_EARLY, open));
    assert_eq!(result(&current, "e: settle at +86459"), (TOO_EARLY, open));

    // Token f, sold out at + 86,400.
    assert_eq!(result(&before, "f: settle at +86400"), (TOO_EARLY, open));
    assert_eq!(result(&current, "f: settle at +86400"), (Outcome::Accepted, Some((STATE_YES_WON, t0 + 86_400))));
    assert_eq!(result(&before, "f: settle at +86460"), (Outcome::Accepted, Some((STATE_NO_WON, t0 + 86_460))));
    assert_eq!(result(&current, "f: settle at +86460"), (NOT_OPEN, Some((STATE_YES_WON, t0 + 86_400))));

    // Token e, never sold out.
    assert_eq!(result(&before, "e: settle at +86460"), (Outcome::Accepted, Some((STATE_NO_WON, t0 + 86_460))));
    assert_eq!(result(&current, "e: settle at +86460"), (TOO_EARLY, open));
    assert_eq!(result(&before, "e: settle at +604860"), (NOT_OPEN, Some((STATE_NO_WON, t0 + 86_460))));
    assert_eq!(result(&current, "e: settle at +604860"), (Outcome::Accepted, Some((STATE_NO_WON, t0 + 604_860))));
}

// ---------------------------------------------------------------------------------------
// 7: the numbers
// ---------------------------------------------------------------------------------------

/// Days from 1970-01-01 to a date of the Gregorian calendar (H. Hinnant's
/// `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The program's own source, compiled in.
const STATE_RS: &str = include_str!("../../programs/graduation_markets/src/state.rs");
const LIB_RS: &str = include_str!("../../programs/graduation_markets/src/lib.rs");

/// The value of `pub const <name>: i64 = <value>;` in the source (exactly one such line).
fn i64_const_in_source(source: &str, name: &str) -> i64 {
    let prefix = format!("pub const {name}: i64 = ");
    let found: Vec<i64> = source
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix(prefix.as_str()))
        .map(|rest| {
            let value = rest.trim().trim_end_matches(';').replace('_', "");
            value.parse().unwrap_or_else(|e| panic!("{name} = {value:?}: {e}"))
        })
        .collect();
    assert_eq!(found.len(), 1, "expected one `pub const {name}: i64` in state.rs, found {found:?}");
    found[0]
}

/// OLD_LIMIT_BEFORE is 1,796,749,200 = 2026-12-08T17:00:00Z; the limits are 7 days and 24
/// hours; `outcome_seconds` switches at exactly OLD_LIMIT_BEFORE; and the harness's
/// hand-written copies equal the numbers in programs/graduation_markets/src/state.rs.
#[test]
fn the_numbers_of_the_change() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    assert_eq!(OLD_LIMIT_BEFORE, 1_796_749_200);
    assert_eq!(OLD_LIMIT_BEFORE, days_from_civil(2026, 12, 8) * 86_400 + 17 * 3_600, "2026-12-08T17:00:00Z");

    assert_eq!(OUTCOME_SECONDS, 7 * 24 * 3_600);
    assert_eq!(OLD_OUTCOME_SECONDS, 24 * 3_600);

    assert_eq!(outcome_seconds(OLD_LIMIT_BEFORE - 1), OLD_OUTCOME_SECONDS);
    assert_eq!(outcome_seconds(OLD_LIMIT_BEFORE), OUTCOME_SECONDS);
    assert_eq!(outcome_seconds(OLD_LIMIT_BEFORE + 1), OUTCOME_SECONDS);
    assert_eq!(outcome_seconds(0), OLD_OUTCOME_SECONDS);
    assert_eq!(outcome_seconds(i64::MAX), OUTCOME_SECONDS);

    // The harness's setups sit on the right sides of the change.
    assert!(SETUP_TIME >= OLD_LIMIT_BEFORE, "setup() creates new tokens");
    assert!(GENESIS_UNIX_TIMESTAMP < OLD_LIMIT_BEFORE, "setup_before_change() creates old tokens");

    // The program's source holds the same three numbers and the same switch.
    assert_eq!(i64_const_in_source(STATE_RS, "OUTCOME_SECONDS"), OUTCOME_SECONDS);
    assert_eq!(i64_const_in_source(STATE_RS, "OLD_OUTCOME_SECONDS"), OLD_OUTCOME_SECONDS);
    assert_eq!(i64_const_in_source(STATE_RS, "OLD_LIMIT_BEFORE"), OLD_LIMIT_BEFORE);
    assert!(
        STATE_RS.contains("if created_at < OLD_LIMIT_BEFORE {"),
        "state.rs: outcome_seconds switches on created_at < OLD_LIMIT_BEFORE"
    );
    assert!(
        LIB_RS.contains(".checked_add(outcome_seconds(market.created_at))"),
        "lib.rs: settle's deadline is created_at + outcome_seconds(created_at)"
    );
}
