//! rv_spec_model (independent review, lens "specification and tests").
//!
//! The existing suite is made of examples, each built by hand around one rule. This file
//! drives the real launchpad and this program with long random sequences of real
//! transactions (bets with valid and invalid arguments, `observe`, `settle`, `claim`,
//! purchases and sales on the curve, sell-outs, pauses, unpauses, holds, releases, new
//! launches, and jumps of the clock onto the boundaries of 2.8 and 2.9), and checks EVERY
//! outcome against a model of the program written here from DESIGN.md 2.4 to 2.6 alone:
//!
//! - every instruction succeeds exactly when the model says so, and a refusal carries the
//!   error of the FIRST failing row of the tables of 2.6 (and comes from this program);
//! - after every transaction, every `Market` and `Position` account is byte for byte what
//!   the model says (every field), every market holds exactly the lamports the model says,
//!   and every bettor's wallet holds exactly what the model says (stakes, creation costs,
//!   payouts, rents and network fees);
//! - every successful instruction emits exactly the one event of 2.12 with the model's
//!   fields.
//!
//! The model reads the launchpad's `BondingCurve` and `Config` as they are (the launchpad
//! is not under test) and nothing of this program except what it sent itself. Its halt
//! test and its settle table are written from 2.5 and 2.6, not copied from the program.
//! Nothing is written into any account by hand: every state is reached by real
//! transactions. The rent price is not changed (other files cover that).
//!
//! The limit of a token (the time its curve has to sell out for YES) depends on when the
//! token was created: 24 hours before 8 December 2026 17:00:00 UTC, 7 days from then on.
//! The model writes that rule down itself (`spec_limit`). Half of the runs start before
//! the change: they launch tokens with the 24-hour limit (the last one in the last second
//! before the change), a new token in its first second, and run on with the old tokens'
//! markets still open after the change. The other half start after it (new tokens only). Each run opens with a short fixed script,
//! checked against the model like every other step, that settles tokens of its kind on
//! the edges of their own limit, before the random part can pause the launchpad (a pause
//! marks every older token as halted for good).

#[path = "../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs"]
mod common;
#[path = "../../../bonding-curve-mainnet/tests-svm/tests/dumfun/mod.rs"]
mod dumfun;
mod gm;

use common::*;
use gm::*;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------
// A deterministic generator
// ---------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }
    fn pct(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

// ---------------------------------------------------------------------------------------
// The model: DESIGN 2.4 to 2.6, written here
// ---------------------------------------------------------------------------------------

/// A market as DESIGN 2.4 describes it, plus the lamports 2.4 says it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
struct M {
    yes: u64,
    no: u64,
    paid: u64,
    settled_at: i64,
    state: u8,
    half: u8,
    halt: u8,
    lamports: u64,
}

struct Tok {
    mint: Address,
    created_at: i64,
    market: Option<M>,
}

/// The rule of 8 December 2026: a token created before 1_796_749_200 (8 December 2026,
/// 17:00:00 UTC) has 24 hours to sell out, a later one 7 days. Written here from the rule,
/// not taken from the harness.
const SPEC_CHANGE_AT: i64 = 1_796_749_200;
fn spec_limit(created_at: i64) -> i64 {
    if created_at < SPEC_CHANGE_AT {
        86_400
    } else {
        604_800
    }
}

/// The deadline of a token created at `created_at`.
fn spec_deadline(created_at: i64) -> i64 {
    created_at + spec_limit(created_at)
}

/// Which limit a token has: 0 the old one (24 hours), 1 the new one (7 days).
fn kind(created_at: i64) -> usize {
    (created_at >= SPEC_CHANGE_AT) as usize
}
const KIND_NAME: [&str; 2] = ["old (24 hours)", "new (7 days)"];

/// DESIGN 2.5: the settings show a halt for a token created at `created_at`.
fn spec_halt(cfg: &ConfigFields, created_at: i64) -> bool {
    cfg.paused_at >= created_at || cfg.graduation_hold_until > created_at
}

/// DESIGN 2.6 `claim`, in 128 bits.
fn spec_amount(state: u8, y: u64, n: u64, yp: u64, np: u64) -> u64 {
    let win = |s: u64, own: u64, other: u64| -> u64 {
        if s == 0 {
            0
        } else {
            (s as u128 + s as u128 * other as u128 / own as u128) as u64
        }
    };
    match state {
        1 => win(y, yp, np),
        2 => win(n, np, yp),
        3 | 4 => y + n,
        _ => unreachable!(),
    }
}

#[derive(Default)]
struct Stats {
    ok: BTreeMap<&'static str, u32>,
    refused: BTreeMap<u32, u32>,
    settled: BTreeMap<u8, u32>,
    /// Settled states per kind of token (`kind`).
    settled_by_kind: [BTreeMap<u8, u32>; 2],
    /// Tokens launched per kind.
    launched: [u32; 2],
    /// NO recorded at the very first second it is allowed (deadline + 60), per kind.
    no_at_first_second: [u32; 2],
    /// `TooEarly` one second before that (deadline + 59), per kind.
    too_early_at_last_second: [u32; 2],
    /// YES by a sell-out more than 24 hours after creation (only a new token can win so).
    yes_after_24_hours: u32,
    /// NO although the curve sold out, because it sold out at or after the deadline, per kind.
    no_after_late_sell_out: [u32; 2],
    /// Tokens created in the last second before the change, and in its first second.
    launched_at_change: [u32; 2],
    launchpad_ok: u32,
    launchpad_refused: u32,
}

struct World {
    env: Env,
    rng: Rng,
    toks: Vec<Tok>,
    bettors: Vec<Keypair>,
    /// The lamports each bettor's wallet must hold.
    expect: Vec<u64>,
    /// Open positions: (token, bettor) -> (yes_amount, no_amount).
    pos: BTreeMap<(usize, usize), (u64, u64)>,
    trader: Keypair,
    creator: Keypair,
    market_cost: u64,
    position_rent: u64,
    stats: Stats,
    log: Vec<String>,
    /// Tokens launched by the opening script.
    opening: usize,
}

const BETTORS: usize = 7;
const BETTOR_START: u64 = 50 * SOL;

/// `before_change`: start at the kit's clock (22 November 2026) and move it to 30 to 36
/// hours before the change; else start where `setup()` starts (after the change). Then the
/// opening script (`opening_old` or `opening_new`), then the first launches of the random
/// part: in the first case an old token 6 to 12 hours before the change, an old one in
/// its last second and a new one in its first second; in the second two new tokens.
fn new_world(seed: u64, before_change: bool) -> World {
    let mut env = if before_change { setup_before_change() } else { setup() };
    let trader = wallet(&mut env, 10_000 * SOL);
    let creator = wallet(&mut env, 1_000 * SOL);
    let bettors: Vec<Keypair> = (0..BETTORS).map(|_| wallet(&mut env, BETTOR_START)).collect();
    let market_cost = market_creation_cost(&env);
    let position_rent = position_rent(&env);
    let mut w = World {
        env,
        rng: Rng(seed),
        toks: Vec::new(),
        bettors,
        expect: vec![BETTOR_START; BETTORS],
        pos: BTreeMap::new(),
        trader,
        creator,
        market_cost,
        position_rent,
        stats: Stats::default(),
        log: Vec::new(),
        opening: 0,
    };
    if before_change {
        assert!(now(&w.env) < SPEC_CHANGE_AT);
        let start = SPEC_CHANGE_AT - w.rng.range(30 * 3_600, 36 * 3_600) as i64;
        warp_to(&mut w.env, start);
        opening_old(&mut w);
        assert!(now(&w.env) < SPEC_CHANGE_AT - 5 * 3_600, "the opening ends hours before the change");
    } else {
        opening_new(&mut w);
    }
    w.opening = w.toks.len();
    if before_change {
        // An old token some hours before the change, one in its last second (old) and one
        // in its first second (new); the random part starts at the change, with both old
        // tokens still open and their deadlines after it.
        launch(&mut w);
        warp_to(&mut w.env, SPEC_CHANGE_AT - 1);
        launch(&mut w);
        warp_to(&mut w.env, SPEC_CHANGE_AT);
        launch(&mut w);
        assert_eq!(w.toks.len(), w.opening + 3, "the launches around the change must succeed");
        warp_by(&mut w.env, 7);
    } else {
        for _ in 0..2 {
            launch(&mut w);
            warp_by(&mut w.env, 7);
        }
    }
    w
}

fn note(w: &mut World, s: String) {
    w.log.push(s);
    if w.log.len() > 40 {
        w.log.remove(0);
    }
}

/// A new token by a real `create_token` (refused while the launchpad is paused).
fn launch(w: &mut World) {
    let mint_kp = Keypair::new();
    let mint = mint_kp.pubkey();
    let ixs = ixs_create_token(&w.creator.pubkey(), &mint, None);
    match send(&mut w.env, &ixs, &w.creator, &[&mint_kp]) {
        Ok(_) => {
            let created_at = curve_fields(&w.env, &mint).created_at;
            w.toks.push(Tok { mint, created_at, market: None });
            w.stats.launched[kind(created_at)] += 1;
            if created_at == SPEC_CHANGE_AT - 1 {
                w.stats.launched_at_change[0] += 1;
            } else if created_at == SPEC_CHANGE_AT {
                w.stats.launched_at_change[1] += 1;
            }
            let line = format!("launch token {} at {created_at}, {}", w.toks.len() - 1, KIND_NAME[kind(created_at)]);
            note(w, line);
        }
        Err(_) => note(w, "launch refused by the launchpad".into()),
    }
}

/// The payload (after the discriminator) of the one event of a transaction.
fn one_event(tx: &TxOk, name: &str) -> Vec<u8> {
    let events = dumfun::log_events(tx);
    assert_eq!(events.len(), 1, "exactly one event expected ({name}):\n{:#?}", tx.logs);
    assert_eq!(events[0][..8], anchor_event_discriminator(name), "the event is {name}");
    events[0][8..].to_vec()
}

/// A refusal must carry `code` and come from this program's instruction.
fn assert_refusal(w: &World, what: &str, e: &TxErr, code: u32) {
    assert_eq!(
        e.custom_code(),
        Some(code),
        "{what}: the model expects error {code} ({}), the program said {:?}\nlast steps:\n{}\nlogs:\n{:#?}",
        error_name(code),
        e.error,
        w.log.join("\n"),
        e.logs
    );
    assert_eq!(failing_program(e), Some(gm_program_id()), "{what}: the refusal must come from this program");
}

fn mismatch(w: &World, what: &str, expected: String, got: String) -> ! {
    panic!(
        "{what}: the model of DESIGN 2.6 expects {expected}, the program did {got}\nlast steps:\n{}",
        w.log.join("\n")
    )
}

// ---------------------------------------------------------------------------------------
// This program's instructions against the model
// ---------------------------------------------------------------------------------------

fn do_bet(w: &mut World, t: usize, b: usize, side: u8, amount: u64) {
    let mint = w.toks[t].mint;
    let now = now(&w.env);
    let c = curve_fields(&w.env, &mint);
    let cfg = config_fields(&w.env);
    let held = w.pos.get(&(t, b)).copied();
    let m = w.toks[t].market.clone();
    // The table of DESIGN 2.6 `bet`, top to bottom; the first failing row decides.
    let expected: Result<(), u32> = (|| {
        if side != YES && side != NO {
            return Err(gm_err::INVALID_SIDE);
        }
        if amount < MIN_BET {
            return Err(gm_err::BET_TOO_SMALL);
        }
        if let Some(m) = &m {
            if m.state != STATE_OPEN {
                return Err(gm_err::MARKET_NOT_OPEN);
            }
        }
        if c.completed_at != 0 {
            return Err(gm_err::BETTING_CLOSED_SOLD_OUT);
        }
        if now >= c.created_at + BETTING_SECONDS {
            return Err(gm_err::BETTING_CLOSED_TIME);
        }
        if c.real_token_reserves < MIN_TOKENS_LEFT || m.as_ref().map_or(0, |m| m.half) != 0 {
            return Err(gm_err::BETTING_CLOSED_PROGRESS);
        }
        if spec_halt(&cfg, c.created_at) || m.as_ref().map_or(0, |m| m.halt) != 0 {
            return Err(gm_err::BETTING_CLOSED_HALTED);
        }
        let pool = m.as_ref().map_or(0, |m| if side == YES { m.yes } else { m.no });
        if pool.checked_add(amount).map_or(true, |s| s > SIDE_CAP) {
            return Err(gm_err::POOL_FULL);
        }
        let stake = held.map_or(0, |(y, n)| if side == YES { y } else { n });
        if stake.checked_add(amount).map_or(true, |s| s > WALLET_SIDE_CAP) {
            return Err(gm_err::WALLET_CAP_REACHED);
        }
        Ok(())
    })();
    let what = format!("bet token {t} bettor {b} side {side} amount {amount} at {now}");
    note(w, what.clone());
    let r = bet(&mut w.env, &w.bettors[b], &mint, side, amount);
    match (expected, r) {
        (Ok(()), Ok(tx)) => {
            let creates_market = m.is_none();
            let cost = if creates_market { w.market_cost } else { 0 };
            let rent = if held.is_none() { w.position_rent } else { 0 };
            let mut mm = m.unwrap_or(M { yes: 0, no: 0, paid: 0, settled_at: 0, state: 0, half: 0, halt: 0, lamports: cost });
            let (mut y, mut n) = held.unwrap_or((0, 0));
            if side == YES {
                mm.yes += amount;
                y += amount;
            } else {
                mm.no += amount;
                n += amount;
            }
            mm.lamports += amount;
            w.expect[b] -= amount + cost + rent + tx.fee;
            let ev = one_event(&tx, "BetPlaced");
            let mut want = Vec::new();
            want.extend_from_slice(market_address(&mint).as_ref());
            want.extend_from_slice(mint.as_ref());
            want.extend_from_slice(w.bettors[b].pubkey().as_ref());
            want.push(side);
            want.extend_from_slice(&amount.to_le_bytes());
            want.extend_from_slice(&mm.yes.to_le_bytes());
            want.extend_from_slice(&mm.no.to_le_bytes());
            want.extend_from_slice(&now.to_le_bytes());
            assert_eq!(ev, want, "{what}: BetPlaced");
            w.toks[t].market = Some(mm);
            w.pos.insert((t, b), (y, n));
            *w.stats.ok.entry("bet").or_default() += 1;
        }
        (Err(code), Err(e)) => {
            assert_refusal(w, &what, &e, code);
            w.expect[b] -= e.fee;
            *w.stats.refused.entry(code).or_default() += 1;
        }
        (exp, got) => mismatch(w, &what, format!("{exp:?}"), format!("{:?}", got.map(|_| ()).map_err(|e| e.error))),
    }
}

fn do_observe(w: &mut World, t: usize, payer: usize) {
    let mint = w.toks[t].mint;
    let now = now(&w.env);
    let c = curve_fields(&w.env, &mint);
    let cfg = config_fields(&w.env);
    let created_at = w.toks[t].created_at;
    let expected: Result<(u8, u8), u32> = match &w.toks[t].market {
        None => Err(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        Some(m) if m.state != STATE_OPEN => Err(gm_err::MARKET_NOT_OPEN),
        Some(m) => {
            let half = m.half == 0 && c.real_token_reserves < MIN_TOKENS_LEFT;
            let halt = m.halt == 0 && c.completed_at == 0 && spec_halt(&cfg, created_at);
            if half || halt {
                Ok((m.half | half as u8, m.halt | halt as u8))
            } else {
                Err(gm_err::NOTHING_TO_MARK)
            }
        }
    };
    let what = format!("observe token {t} by bettor {payer} at {now}");
    note(w, what.clone());
    let r = observe(&mut w.env, &w.bettors[payer], &mint);
    match (expected, r) {
        (Ok((half, halt)), Ok(tx)) => {
            let m = w.toks[t].market.as_mut().unwrap();
            m.half = half;
            m.halt = halt;
            w.expect[payer] -= tx.fee;
            let ev = one_event(&tx, "MarketMarked");
            let mut want = Vec::new();
            want.extend_from_slice(market_address(&mint).as_ref());
            want.extend_from_slice(mint.as_ref());
            want.push(half);
            want.push(halt);
            want.extend_from_slice(&now.to_le_bytes());
            assert_eq!(ev, want, "{what}: MarketMarked");
            *w.stats.ok.entry("observe").or_default() += 1;
        }
        (Err(code), Err(e)) => {
            assert_refusal(w, &what, &e, code);
            w.expect[payer] -= e.fee;
            *w.stats.refused.entry(code).or_default() += 1;
        }
        (exp, got) => mismatch(w, &what, format!("{exp:?}"), format!("{:?}", got.map(|_| ()).map_err(|e| e.error))),
    }
}

fn do_settle(w: &mut World, t: usize, payer: usize) {
    let mint = w.toks[t].mint;
    let now = now(&w.env);
    let c = curve_fields(&w.env, &mint);
    let cfg = config_fields(&w.env);
    let created_at = w.toks[t].created_at;
    // The settle table of DESIGN 2.6, first line that applies.
    let expected: Result<u8, u32> = match &w.toks[t].market {
        None => Err(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        Some(m) if m.state != STATE_OPEN => Err(gm_err::MARKET_NOT_OPEN),
        Some(m) => {
            let deadline = spec_deadline(created_at);
            let betting_over = now >= created_at + BETTING_SECONDS || c.completed_at != 0 || m.half == 1 || m.halt == 1;
            let one_sided = m.yes == 0 || m.no == 0;
            if one_sided && betting_over {
                Ok(STATE_CANCELLED_ONE_SIDED)
            } else if c.completed_at != 0 && c.completed_at < deadline {
                Ok(STATE_YES_WON)
            } else if now >= deadline + SETTLE_GRACE_SECONDS && (m.halt == 1 || spec_halt(&cfg, created_at)) {
                Ok(STATE_CANCELLED_HALTED)
            } else if now >= deadline + SETTLE_GRACE_SECONDS {
                Ok(STATE_NO_WON)
            } else {
                Err(gm_err::TOO_EARLY)
            }
        }
    };
    let what = format!("settle token {t} by bettor {payer} at {now} (created {created_at}, completed_at {})", c.completed_at);
    note(w, what.clone());
    let r = settle(&mut w.env, &w.bettors[payer], &mint);
    match (expected, r) {
        (Ok(state), Ok(tx)) => {
            let m = w.toks[t].market.as_mut().unwrap();
            m.state = state;
            m.settled_at = now;
            let (yes, no) = (m.yes, m.no);
            w.expect[payer] -= tx.fee;
            let k = kind(created_at);
            let deadline = spec_deadline(created_at);
            if state == STATE_NO_WON && now == deadline + SETTLE_GRACE_SECONDS {
                w.stats.no_at_first_second[k] += 1;
            }
            if state == STATE_NO_WON && c.completed_at != 0 {
                w.stats.no_after_late_sell_out[k] += 1;
            }
            if state == STATE_YES_WON && c.completed_at >= created_at + 86_400 {
                w.stats.yes_after_24_hours += 1;
            }
            *w.stats.settled_by_kind[k].entry(state).or_default() += 1;
            let ev = one_event(&tx, "MarketSettled");
            let mut want = Vec::new();
            want.extend_from_slice(market_address(&mint).as_ref());
            want.extend_from_slice(mint.as_ref());
            want.push(state);
            want.extend_from_slice(&yes.to_le_bytes());
            want.extend_from_slice(&no.to_le_bytes());
            want.extend_from_slice(&c.completed_at.to_le_bytes());
            want.extend_from_slice(&now.to_le_bytes());
            assert_eq!(ev, want, "{what}: MarketSettled");
            *w.stats.ok.entry("settle").or_default() += 1;
            *w.stats.settled.entry(state).or_default() += 1;
        }
        (Err(code), Err(e)) => {
            assert_refusal(w, &what, &e, code);
            w.expect[payer] -= e.fee;
            if code == gm_err::TOO_EARLY && now == spec_deadline(created_at) + SETTLE_GRACE_SECONDS - 1 {
                w.stats.too_early_at_last_second[kind(created_at)] += 1;
            }
            *w.stats.refused.entry(code).or_default() += 1;
        }
        (exp, got) => mismatch(w, &what, format!("{exp:?}"), format!("{:?}", got.map(|_| ()).map_err(|e| e.error))),
    }
}

fn do_claim(w: &mut World, t: usize, b: usize) {
    let mint = w.toks[t].mint;
    let held = w.pos.get(&(t, b)).copied();
    let expected: Result<u64, u32> = match (&w.toks[t].market, held) {
        (None, _) => Err(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        (Some(_), None) => Err(gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED),
        (Some(m), Some(_)) if m.state == STATE_OPEN => Err(gm_err::NOT_SETTLED),
        (Some(m), Some((y, n))) => Ok(spec_amount(m.state, y, n, m.yes, m.no)),
    };
    let what = format!("claim token {t} bettor {b} at {}", now(&w.env));
    note(w, what.clone());
    let r = claim(&mut w.env, &w.bettors[b], &mint);
    match (expected, r) {
        (Ok(amount), Ok(tx)) => {
            let m = w.toks[t].market.as_mut().unwrap();
            m.paid += amount;
            m.lamports -= amount;
            w.expect[b] = w.expect[b] + amount + w.position_rent - tx.fee;
            w.pos.remove(&(t, b));
            let ev = one_event(&tx, "Claimed");
            let mut want = Vec::new();
            want.extend_from_slice(market_address(&mint).as_ref());
            want.extend_from_slice(w.bettors[b].pubkey().as_ref());
            want.extend_from_slice(&amount.to_le_bytes());
            assert_eq!(ev, want, "{what}: Claimed");
            *w.stats.ok.entry("claim").or_default() += 1;
        }
        (Err(code), Err(e)) => {
            assert_refusal(w, &what, &e, code);
            w.expect[b] -= e.fee;
            *w.stats.refused.entry(code).or_default() += 1;
        }
        (exp, got) => mismatch(w, &what, format!("{exp:?}"), format!("{:?}", got.map(|_| ()).map_err(|e| e.error))),
    }
}

// ---------------------------------------------------------------------------------------
// The launchpad and the clock (not under test: refusals are fine)
// ---------------------------------------------------------------------------------------

fn launchpad(w: &mut World, ixs: Vec<Instruction>, what: String) {
    let admin_signs = ixs.iter().any(|ix| ix.accounts.iter().any(|a| a.is_signer && a.pubkey == w.env.admin.pubkey()));
    let r = if admin_signs {
        send_tx(&mut w.env.svm, &ixs, &w.env.admin, &[])
    } else {
        send_tx(&mut w.env.svm, &ixs, &w.trader, &[])
    };
    match r {
        Ok(_) => {
            w.stats.launchpad_ok += 1;
            note(w, format!("{what}: done"));
        }
        Err(_) => {
            w.stats.launchpad_refused += 1;
            note(w, format!("{what}: refused by the launchpad"));
        }
    }
}

fn do_launchpad(w: &mut World, t: usize) {
    let mint = w.toks[t].mint;
    let trader = w.trader.pubkey();
    let admin = w.env.admin.pubkey();
    match w.rng.below(100) {
        0..=44 => {
            let budget = match w.rng.below(10) {
                0 => w.rng.range(1_000_000, 50_000_000),
                1 => 300 * SOL, // sells the curve out if nothing stops it
                _ => w.rng.range(SOL / 20, 14 * SOL),
            };
            launchpad(w, ixs_buy(&trader, &mint, budget, 0), format!("trader buys token {t} for {budget}"));
        }
        45..=69 => {
            let held = tokens_of(&w.env, &trader, &mint);
            if held > 0 {
                let tokens = (held / w.rng.range(1, 6)).max(1);
                launchpad(w, vec![ix_sell_tokens(&trader, &mint, tokens, 0)], format!("trader sells {tokens} of token {t}"));
            }
        }
        70..=76 => launchpad(w, vec![dumfun::ix_set_paused(&admin, true)], "admin pauses".into()),
        77..=86 => launchpad(w, vec![dumfun::ix_set_paused(&admin, false)], "admin unpauses".into()),
        87..=91 => launchpad(w, vec![dumfun::ix_hold_graduations(&admin)], "admin holds graduations".into()),
        _ => launchpad(w, vec![dumfun::ix_release_graduations(&admin)], "admin releases the hold".into()),
    }
}

fn do_warp(w: &mut World) {
    let now = now(&w.env);
    let target = if w.rng.pct(85) {
        now + w.rng.range(1, 900) as i64
    } else {
        // A boundary of 2.8 or 2.9 for one of the tokens, at its own deadline; or the
        // moment where the other limit would have ended (24 hours for a new token, 7 days
        // for an old one), which must change nothing.
        let t = w.rng.below(w.toks.len() as u64) as usize;
        let c = w.toks[t].created_at;
        let d = spec_deadline(c);
        let other = c + if kind(c) == 0 { 604_800 } else { 86_400 };
        let marks = [
            c + BETTING_SECONDS - 1,
            c + BETTING_SECONDS,
            d - 1,
            d,
            d + SETTLE_GRACE_SECONDS - 1,
            d + SETTLE_GRACE_SECONDS,
            d + SETTLE_GRACE_SECONDS + 1,
            other - 1,
            other,
            other + SETTLE_GRACE_SECONDS,
        ];
        marks[w.rng.below(marks.len() as u64) as usize]
    };
    let target = target.max(now + 1);
    warp_to(&mut w.env, target);
    note(w, format!("clock to {target}"));
}

// ---------------------------------------------------------------------------------------
// The check after every step
// ---------------------------------------------------------------------------------------

fn verify(w: &World) {
    for (t, tok) in w.toks.iter().enumerate() {
        let addr = market_address(&tok.mint);
        match &tok.market {
            None => {
                assert!(try_market(&w.env, &tok.mint).is_none(), "token {t}: no market may exist yet");
                assert_eq!(balance(&w.env, &addr), 0);
            }
            Some(m) => {
                let on = market(&w.env, &tok.mint);
                let want = MarketAccount {
                    discriminator: MARKET_DISCRIMINATOR,
                    mint: tok.mint,
                    created_at: tok.created_at,
                    yes_pool: m.yes,
                    no_pool: m.no,
                    paid_out: m.paid,
                    settled_at: m.settled_at,
                    state: m.state,
                    bump: market_bump(&tok.mint),
                    half_sold_seen: m.half,
                    halt_seen: m.halt,
                    reserved: [0; 28],
                };
                assert_eq!(on, want, "token {t}: the market account\nlast steps:\n{}", w.log.join("\n"));
                assert_eq!(balance(&w.env, &addr), m.lamports, "token {t}: market lamports\n{}", w.log.join("\n"));
                // M1, M4, M5 of DESIGN 2.13.
                assert!(m.yes <= SIDE_CAP && m.no <= SIDE_CAP);
                assert!(m.paid <= m.yes + m.no);
                assert!(m.lamports >= MARKET_RESERVE + m.yes + m.no - m.paid);
            }
        }
        for (b, kp) in w.bettors.iter().enumerate() {
            let paddr = position_of(&tok.mint, &kp.pubkey());
            match w.pos.get(&(t, b)) {
                None => {
                    assert!(try_position(&w.env, &tok.mint, &kp.pubkey()).is_none(), "token {t} bettor {b}: no position");
                    assert_eq!(balance(&w.env, &paddr), 0);
                }
                Some((y, n)) => {
                    let p = position(&w.env, &tok.mint, &kp.pubkey());
                    let market_addr = market_address(&tok.mint);
                    assert_eq!(
                        p,
                        PositionAccount {
                            discriminator: POSITION_DISCRIMINATOR,
                            market: market_addr,
                            owner: kp.pubkey(),
                            yes_amount: *y,
                            no_amount: *n,
                            bump: position_bump(&market_addr, &kp.pubkey()),
                        },
                        "token {t} bettor {b}: the position"
                    );
                    assert!(*y <= WALLET_SIDE_CAP && *n <= WALLET_SIDE_CAP, "M1");
                    assert_eq!(balance(&w.env, &paddr), w.position_rent);
                }
            }
        }
        // M2: while open, each pool is the sum of the open positions' amounts.
        if let Some(m) = &tok.market {
            if m.state == STATE_OPEN {
                let (sy, sn) = w
                    .pos
                    .iter()
                    .filter(|((tt, _), _)| *tt == t)
                    .fold((0, 0), |(a, b), (_, (y, n))| (a + y, b + n));
                assert_eq!((sy, sn), (m.yes, m.no), "M2 for token {t}");
            }
        }
    }
    for (b, kp) in w.bettors.iter().enumerate() {
        assert_eq!(
            balance(&w.env, &kp.pubkey()),
            w.expect[b],
            "bettor {b}: wallet lamports\nlast steps:\n{}",
            w.log.join("\n")
        );
    }
}

// ---------------------------------------------------------------------------------------
// The opening script (every step checked against the model)
// ---------------------------------------------------------------------------------------

/// Launch a token and bet on both sides of it (bettor 0 YES, bettor 1 NO).
fn open_two_sided(w: &mut World) -> usize {
    let before = w.toks.len();
    launch(w);
    assert_eq!(w.toks.len(), before + 1, "the opening's launch must succeed");
    let t = before;
    let (a, b) = (w.rng.range(MIN_BET, 120_000_000), w.rng.range(MIN_BET, 120_000_000));
    do_bet(w, t, 0, YES, a);
    do_bet(w, t, 1, NO, b);
    let m = w.toks[t].market.as_ref().expect("the opening's bets must create the market");
    assert!(m.yes > 0 && m.no > 0, "the opening's market must have both sides");
    t
}

/// The trader buys the whole curve of token `t` now; it must sell out at this second.
fn sell_out_now(w: &mut World, t: usize) {
    let mint = w.toks[t].mint;
    let trader = w.trader.pubkey();
    launchpad(w, ixs_buy(&trader, &mint, 300 * SOL, 0), format!("trader buys token {t} out"));
    assert_eq!(curve_fields(&w.env, &mint).completed_at, now(&w.env), "the opening's sell-out of token {t}");
}

/// Settle token `t` one second before its deadline + 60 and then at deadline + 60.
fn settle_at_the_edge(w: &mut World, t: usize) {
    let end = spec_deadline(w.toks[t].created_at) + SETTLE_GRACE_SECONDS;
    warp_to(&mut w.env, end - 1);
    do_settle(w, t, 2);
    verify(w);
    warp_to(&mut w.env, end);
    do_settle(w, t, 2);
    verify(w);
}

/// Two old tokens (24 hours): A is never sold out and is settled at its deadline + 59
/// (too early) and + 60 (NO); B sells out at the second of its deadline, which is too
/// late for YES, and is settled the same way (NO).
fn opening_old(w: &mut World) {
    let a = open_two_sided(w);
    warp_by(&mut w.env, 7);
    let b = open_two_sided(w);
    assert_eq!(kind(w.toks[a].created_at), 0);
    assert_eq!(kind(w.toks[b].created_at), 0);
    verify(w);
    warp_to(&mut w.env, spec_deadline(w.toks[b].created_at));
    sell_out_now(w, b);
    verify(w);
    settle_at_the_edge(w, a);
    settle_at_the_edge(w, b);
}

/// Three new tokens (7 days): B is tried 24 hours and 60 seconds after creation (too
/// early: the old limit no longer applies); A sells out up to an hour after that, more
/// than 24 hours after its creation (YES at once); B is later settled at its deadline + 59
/// (too early) and + 60 (NO); C sells out at the second of its deadline and is settled the
/// same way (NO).
fn opening_new(w: &mut World) {
    let a = open_two_sided(w);
    warp_by(&mut w.env, 7);
    let b = open_two_sided(w);
    warp_by(&mut w.env, 7);
    let c = open_two_sided(w);
    for t in [a, b, c] {
        assert_eq!(kind(w.toks[t].created_at), 1);
    }
    verify(w);
    warp_to(&mut w.env, w.toks[b].created_at + 86_400 + SETTLE_GRACE_SECONDS);
    do_settle(w, b, 2);
    verify(w);
    let at = now(&w.env) + w.rng.range(1, 3_600) as i64;
    assert!(at > w.toks[a].created_at + 86_400);
    warp_to(&mut w.env, at);
    sell_out_now(w, a);
    do_settle(w, a, 2);
    verify(w);
    warp_to(&mut w.env, spec_deadline(w.toks[c].created_at));
    sell_out_now(w, c);
    verify(w);
    settle_at_the_edge(w, b);
    settle_at_the_edge(w, c);
}

// ---------------------------------------------------------------------------------------
// The run
// ---------------------------------------------------------------------------------------

fn random_amount(rng: &mut Rng) -> u64 {
    match rng.below(20) {
        0 => 0,
        1 => MIN_BET - 1,
        2 | 3 => MIN_BET,
        4 => WALLET_SIDE_CAP,
        5 => WALLET_SIDE_CAP + 1,
        6 => u64::MAX,
        7 => rng.range(WALLET_SIDE_CAP / 2, WALLET_SIDE_CAP),
        _ => rng.range(MIN_BET, 120_000_000),
    }
}

fn run(seed: u64, before_change: bool, steps: usize, total: &mut Stats) {
    let mut w = new_world(seed, before_change);
    for _ in 0..steps {
        // New tokens keep coming while the clock runs, so that open markets exist all along.
        let newest = w.toks.last().map_or(0, |t| t.created_at);
        if w.toks.len() < w.opening + 9 && now(&w.env) >= newest + BETTING_SECONDS / 2 && w.rng.pct(25) {
            launch(&mut w);
            verify(&w);
            continue;
        }
        // Young tokens are picked more often.
        let t = if w.rng.pct(55) { w.toks.len() - 1 } else { w.rng.below(w.toks.len() as u64) as usize };
        let b = w.rng.below(BETTORS as u64) as usize;
        match w.rng.below(100) {
            0..=33 => {
                let side = match w.rng.below(12) {
                    0 => 0,
                    1 => 3,
                    2..=6 => YES,
                    _ => NO,
                };
                let amount = random_amount(&mut w.rng);
                do_bet(&mut w, t, b, side, amount);
            }
            34..=41 => do_observe(&mut w, t, b),
            42..=51 => do_settle(&mut w, t, b),
            52..=61 => do_claim(&mut w, t, b),
            62..=81 => do_launchpad(&mut w, t),
            82..=97 => do_warp(&mut w),
            _ => {
                if w.toks.len() < w.opening + 9 {
                    launch(&mut w);
                }
            }
        }
        verify(&w);
    }
    // Wind down: everything settles and every position is claimed; the market keeps its
    // reserve plus the dust (2.7), nothing more and nothing less. The tokens are taken in
    // the order of their deadlines; for each one still open whose deadline + 60 is ahead, a
    // settle is tried one second before (the model decides whether that is `TooEarly`) and
    // then at deadline + 60, the first second a NO may be recorded.
    let mut order: Vec<usize> = (0..w.toks.len()).collect();
    order.sort_by_key(|&t| spec_deadline(w.toks[t].created_at));
    for t in order {
        let open = w.toks[t].market.as_ref().map_or(false, |m| m.state == STATE_OPEN);
        let end = spec_deadline(w.toks[t].created_at) + SETTLE_GRACE_SECONDS;
        if open && now(&w.env) < end - 1 {
            warp_to(&mut w.env, end - 1);
            do_settle(&mut w, t, 0);
        }
        if now(&w.env) < end {
            warp_to(&mut w.env, end);
        }
        if w.toks[t].market.as_ref().map_or(false, |m| m.state == STATE_OPEN) {
            do_settle(&mut w, t, 0);
        }
        for b in 0..BETTORS {
            if w.pos.contains_key(&(t, b)) {
                do_claim(&mut w, t, b);
            }
        }
        verify(&w);
        if let Some(m) = &w.toks[t].market {
            assert_ne!(m.state, STATE_OPEN, "M7: every market can be settled 60 seconds after its deadline");
            let winners_dust = m.yes + m.no - m.paid;
            assert_eq!(m.lamports, w.market_cost + winners_dust, "the market keeps its reserve and the dust");
        }
    }
    println!(
        "seed {seed:#x} (start {}): {} steps, launched old/new {:?}, ok {:?}, refused {:?}, settled states old {:?} new {:?}, launchpad ok/refused {}/{}",
        if before_change { "before the change" } else { "after the change" },
        steps,
        w.stats.launched,
        w.stats.ok,
        w.stats.refused,
        w.stats.settled_by_kind[0],
        w.stats.settled_by_kind[1],
        w.stats.launchpad_ok,
        w.stats.launchpad_refused
    );
    for k in 0..2 {
        total.launched[k] += w.stats.launched[k];
        total.no_at_first_second[k] += w.stats.no_at_first_second[k];
        total.too_early_at_last_second[k] += w.stats.too_early_at_last_second[k];
        total.no_after_late_sell_out[k] += w.stats.no_after_late_sell_out[k];
        total.launched_at_change[k] += w.stats.launched_at_change[k];
        for (s, v) in &w.stats.settled_by_kind[k] {
            *total.settled_by_kind[k].entry(*s).or_default() += v;
        }
    }
    total.yes_after_24_hours += w.stats.yes_after_24_hours;
    for (k, v) in w.stats.ok {
        *total.ok.entry(k).or_default() += v;
    }
    for (k, v) in w.stats.refused {
        *total.refused.entry(k).or_default() += v;
    }
    for (k, v) in w.stats.settled {
        *total.settled.entry(k).or_default() += v;
    }
}

/// Random sequences of real transactions, every outcome checked against the model of
/// DESIGN 2.4 to 2.6. Passes when the program does what the document says.
#[test]
fn rv_random_sequences_match_the_model_of_design_2_6() {
    let mut total = Stats::default();
    // Odd seeds start before the change (old tokens first, then the clock crosses it), even
    // seeds after it (new tokens only).
    for seed in [0x5EED_0001u64, 0x5EED_0002, 0x5EED_0003, 0x5EED_0004, 0x5EED_0005, 0x5EED_0006, 0x5EED_0007, 0x5EED_0008] {
        run(seed, seed % 2 == 1, 1_200, &mut total);
    }
    println!("all seeds: ok {:?}\nrefused {:?}\nsettled {:?}", total.ok, total.refused, total.settled);
    println!(
        "launched old/new {:?}, at the change (last second before / first second) {:?}, settled old {:?}, new {:?}\nNO at deadline + 60 {:?}, TooEarly at deadline + 59 {:?}, NO after a late sell-out {:?}, YES by a sell-out after 24 hours {}",
        total.launched,
        total.launched_at_change,
        total.settled_by_kind[0],
        total.settled_by_kind[1],
        total.no_at_first_second,
        total.too_early_at_last_second,
        total.no_after_late_sell_out,
        total.yes_after_24_hours
    );
    // The run must have reached every result of the settle table and the refusals that the
    // standard accounts can produce, or it proves less than it claims.
    for state in [STATE_YES_WON, STATE_NO_WON, STATE_CANCELLED_ONE_SIDED, STATE_CANCELLED_HALTED] {
        assert!(total.settled.get(&state).copied().unwrap_or(0) > 0, "state {state} was never reached");
    }
    for code in [
        gm_err::INVALID_SIDE,
        gm_err::BET_TOO_SMALL,
        gm_err::MARKET_NOT_OPEN,
        gm_err::BETTING_CLOSED_TIME,
        gm_err::BETTING_CLOSED_PROGRESS,
        gm_err::BETTING_CLOSED_SOLD_OUT,
        gm_err::BETTING_CLOSED_HALTED,
        gm_err::POOL_FULL,
        gm_err::WALLET_CAP_REACHED,
        gm_err::TOO_EARLY,
        gm_err::NOT_SETTLED,
        gm_err::NOTHING_TO_MARK,
        gm_err::ANCHOR_ACCOUNT_NOT_INITIALIZED,
    ] {
        assert!(total.refused.get(&code).copied().unwrap_or(0) > 0, "error {code} ({}) was never produced", error_name(code));
    }
    // Both limits were exercised: each kind of token was launched, refused one second
    // before its own deadline + 60, settled as NO at that second, and settled as NO after
    // a sell-out that came too late; a new token won YES by a sell-out later than 24 hours.
    for k in 0..2 {
        let name = KIND_NAME[k];
        assert!(total.launched[k] > 0, "no {name} token was launched");
        assert!(total.too_early_at_last_second[k] > 0, "no {name} token was refused at its deadline + 59");
        assert!(total.no_at_first_second[k] > 0, "no {name} token was settled as NO at its deadline + 60");
        assert!(total.no_after_late_sell_out[k] > 0, "no {name} token was settled as NO after a late sell-out");
        assert!(total.settled_by_kind[k].values().sum::<u32>() > 0, "no {name} token was settled");
    }
    assert!(total.yes_after_24_hours > 0, "no new token won YES by a sell-out later than 24 hours after creation");
    assert!(
        total.launched_at_change[0] > 0 && total.launched_at_change[1] > 0,
        "tokens must be launched in the last second before the change and in its first second"
    );
}
