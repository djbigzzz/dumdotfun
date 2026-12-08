// The crank's decisions (DESIGN.md 4.5), as pure functions: given these account bytes and
// this cluster clock, what would be sent. crank.ts only reads the chain, calls these and
// sends what they return. The crank never claims: only a position's owner can.

import { PublicKey } from '@solana/web3.js';
import type { TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import type { AccountFilter, AccountSnapshot, ProgramFailure } from './runtime.ts';
import { hexToBytes } from './runtime.ts';

/** A full pass (Config, every open market, every sold-out curve) every 30 seconds. */
export const FULL_PASS_MS = 30_000;
/** Markets in their last two minutes are looked at every 5 seconds. */
export const FAST_TICK_MS = 5_000;
/** The fast window starts this long before a market's deadline (DESIGN.md 2.11, 4.5). */
export const FAST_WINDOW_BEFORE_DEADLINE = 120n;
/** A market is put on the fast list this many seconds before its window opens, so that the next full pass cannot be late. */
export const FAST_LOOKAHEAD_SECONDS = 30n;
/** A two-sided market that is still open this long after it could first be settled leaves the fast list (it is then a fault to look at, not a race). */
export const FAST_WATCH_SLACK_SECONDS = 600n;
/**
 * INTEGRATION.md 3: request 400,000 compute units for `migrate`. The sandbox measured at most
 * 155,481 units for this transaction (golden/shapes.json), so 400,000 leaves more than the
 * 1.5 times margin of the scripts' other limits; it stays at the launchpad's own number.
 */
export const MIGRATE_COMPUTE_UNITS = 400_000;
/** The launchpad's FallbackRequired. */
export const FALLBACK_REQUIRED = 6030;
/** In a migrate transaction the compute unit limit is instruction 0 and `migrate` is instruction 1. */
export const MIGRATE_INSTRUCTION_INDEX = 1;

// =======================================================================================
// What to ask the RPC for. The answers are checked again below: a filter only saves
// bandwidth, it is never trusted.
// =======================================================================================

/** This program's markets with `state` 0: 112 bytes, the Market discriminator, byte 80 = 0. */
export function openMarketFilters(): AccountFilter[] {
  return [
    { dataSize: gm.MARKET_SIZE },
    { memcmp: { offset: 0, bytes: hexToBytes(gm.ACCOUNT_DISCRIMINATORS.market) } },
    { memcmp: { offset: gm.MARKET_OFFSETS.state, bytes: Uint8Array.of(gm.STATE_OPEN) } },
  ];
}

/** The launchpad's curves with `complete` = true and `migrated` = false. */
export function soldOutCurveFilters(): AccountFilter[] {
  return [
    { dataSize: gm.BONDING_CURVE_SIZE },
    { memcmp: { offset: 0, bytes: hexToBytes(gm.ACCOUNT_DISCRIMINATORS.bondingCurve) } },
    { memcmp: { offset: gm.BONDING_CURVE_OFFSETS.complete, bytes: Uint8Array.of(1) } },
    { memcmp: { offset: gm.BONDING_CURVE_OFFSETS.migrated, bytes: Uint8Array.of(0) } },
  ];
}

// =======================================================================================
// Accounts accepted only after the checks the programs make
// =======================================================================================

export type Checked<T> = { readonly ok: true; readonly value: T } | { readonly ok: false; readonly reason: string };

function fail<T>(reason: string): Checked<T> {
  return { ok: false, reason };
}

function decodeWith<T>(decode: (d: Uint8Array) => T, data: Uint8Array): Checked<T> {
  try {
    return { ok: true, value: decode(data) };
  } catch (e) {
    return fail(e instanceof Error ? e.message : String(e));
  }
}

/** The launchpad's Config: at the pinned address, owned by the launchpad, 277 bytes, its discriminator. */
export function readLaunchpadConfig(cluster: gm.Cluster, account: AccountSnapshot | null): Checked<gm.LaunchpadConfig> {
  if (account === null) return fail('the launchpad Config does not exist');
  if (!account.address.equals(gm.launchpadConfigAddress(cluster))) return fail('not the launchpad Config address');
  if (!account.owner.equals(gm.launchpadProgramId(cluster))) return fail('the launchpad Config is not owned by the launchpad');
  return decodeWith(gm.decodeLaunchpadConfig, account.data);
}

/** A Market: owned by this program, decodable, and at the address derived from its own mint. */
export function readMarketAccount(cluster: gm.Cluster, account: AccountSnapshot): Checked<gm.Market> {
  if (!account.owner.equals(gm.graduationMarketsProgramId(cluster))) return fail('not owned by graduation_markets');
  const decoded = decodeWith(gm.decodeMarket, account.data);
  if (!decoded.ok) return decoded;
  if (!account.address.equals(gm.marketAddress(cluster, decoded.value.mint))) return fail('not at the market address of its mint');
  return decoded;
}

/** A BondingCurve for `mint`: owned by the launchpad, decodable, for that mint, at its derived address. */
export function readCurveAccount(cluster: gm.Cluster, mint: PublicKey, account: AccountSnapshot | null): Checked<gm.BondingCurve> {
  if (account === null) return fail('the curve does not exist');
  if (!account.owner.equals(gm.launchpadProgramId(cluster))) return fail('the curve is not owned by the launchpad');
  const decoded = decodeWith(gm.decodeBondingCurve, account.data);
  if (!decoded.ok) return decoded;
  if (!decoded.value.mint.equals(mint)) return fail('the curve is for another mint');
  if (!account.address.equals(gm.bondingCurveAddress(cluster, mint))) return fail('not at the curve address of its mint');
  return decoded;
}

// =======================================================================================
// The 5-second window
// =======================================================================================

export interface FastWindow {
  /** deadline - 120 s. */
  readonly from: bigint;
  /** The moment `settle` can record NO (deadline + 60 s): the race is over then. */
  readonly until: bigint;
}

export function fastWindow(createdAt: bigint): FastWindow {
  const t = gm.marketTimes(createdAt);
  return { from: t.deadline - FAST_WINDOW_BEFORE_DEADLINE, until: t.settleNoFrom };
}

/**
 * Whether a market is looked at every 5 seconds: it is open, has bets on both sides, and
 * the clock is in (or within the look-ahead of) its window from two minutes before the
 * deadline until it can be settled. DESIGN.md names only the two minutes before the
 * deadline; the window runs on to the moment `settle` succeeds, because a hold released
 * after the deadline but before `settle` would still turn a cancelled market into a NO.
 */
export function needsFastWatch(market: gm.Market, now: bigint): boolean {
  if (market.state !== gm.STATE_OPEN || market.yesPool === 0n || market.noPool === 0n) return false;
  const w = fastWindow(market.createdAt);
  return now + FAST_LOOKAHEAD_SECONDS >= w.from && now <= w.until + FAST_WATCH_SLACK_SECONDS;
}

export type TickKind = 'full' | 'fast' | 'idle';

/** The loop ticks every 5 seconds: a full pass every 30 seconds, else the fast list if it is not empty. */
export function tickKind(nowMs: number, lastFullPassMs: number | null, watched: number): TickKind {
  if (lastFullPassMs === null || nowMs - lastFullPassMs >= FULL_PASS_MS) return 'full';
  return watched > 0 ? 'fast' : 'idle';
}

// =======================================================================================
// One pass
// =======================================================================================

export type CrankAction =
  | { readonly kind: 'settle'; readonly mint: PublicKey; readonly market: PublicKey; readonly state: gm.MarketState }
  | { readonly kind: 'observe'; readonly mint: PublicKey; readonly market: PublicKey; readonly halfSoldSeen: boolean; readonly haltSeen: boolean }
  | { readonly kind: 'migrate'; readonly mint: PublicKey; readonly curve: PublicKey; readonly ammConfig: PublicKey };

export interface CrankPassInput {
  readonly cluster: gm.Cluster;
  /** The cluster clock (the Clock sysvar), not the PC's. */
  readonly now: bigint;
  readonly config: AccountSnapshot | null;
  /** Candidate markets (from getProgramAccounts or a re-read of the fast list). */
  readonly markets: readonly AccountSnapshot[];
  /** The curves of those markets, by curve address. */
  readonly curves: ReadonlyMap<string, AccountSnapshot | null>;
  /** Candidate sold-out curves (empty on a fast tick). */
  readonly soldOutCurves: readonly AccountSnapshot[];
}

export interface CrankPlan {
  /** Set when the Config failed its checks: then nothing at all is sent. */
  readonly configError: string | null;
  readonly actions: readonly CrankAction[];
  /** Why a candidate was left alone (only for things worth a look). */
  readonly notes: readonly string[];
  /** Markets to look at every 5 seconds, by market address. */
  readonly watch: readonly PublicKey[];
}

/**
 * For each open market: `settle` if it would succeed now, else `observe` if it would set a
 * mark, else nothing. For each curve that is sold out, not migrated and has nothing left:
 * `migrate`, unless the launchpad is paused (migrate is refused then; a graduation hold
 * does not stop it). Everything is decided with the program's own rules from the module.
 */
export function planCrankPass(input: CrankPassInput): CrankPlan {
  const { cluster, now } = input;
  const config = readLaunchpadConfig(cluster, input.config);
  if (!config.ok) return { configError: config.reason, actions: [], notes: [], watch: [] };
  const settles: CrankAction[] = [];
  const observes: CrankAction[] = [];
  const migrates: CrankAction[] = [];
  const notes: string[] = [];
  const watch: PublicKey[] = [];

  const seen = new Set<string>();
  const markets = [...input.markets].sort((a, b) => a.address.toBase58().localeCompare(b.address.toBase58()));
  for (const account of markets) {
    const key = account.address.toBase58();
    if (seen.has(key)) continue;
    seen.add(key);
    const market = readMarketAccount(cluster, account);
    if (!market.ok) {
      notes.push(`market ${key}: skipped, ${market.reason}`);
      continue;
    }
    const m = market.value;
    if (m.state !== gm.STATE_OPEN) continue;
    const curveAddress = gm.bondingCurveAddress(cluster, m.mint);
    const curve = readCurveAccount(cluster, m.mint, input.curves.get(curveAddress.toBase58()) ?? null);
    if (!curve.ok) {
      notes.push(`market ${key}: skipped, ${curve.reason}`);
      continue;
    }
    const view: gm.MarketView = { market: m, curve: curve.value, config: config.value, now };
    if (needsFastWatch(m, now)) watch.push(account.address);
    const settle = gm.settleOutcome(view);
    if (settle.accepted) {
      settles.push({ kind: 'settle', mint: m.mint, market: account.address, state: settle.state });
      continue;
    }
    const observe = gm.observeOutcome(view);
    if (observe.accepted) {
      observes.push({ kind: 'observe', mint: m.mint, market: account.address, halfSoldSeen: observe.halfSoldSeen, haltSeen: observe.haltSeen });
    }
  }

  const paused = gm.isLaunchpadPaused(config.value, now);
  const seenCurves = new Set<string>();
  for (const account of input.soldOutCurves) {
    const key = account.address.toBase58();
    if (seenCurves.has(key)) continue;
    seenCurves.add(key);
    if (!account.owner.equals(gm.launchpadProgramId(cluster))) {
      notes.push(`curve ${key}: skipped, not owned by the launchpad`);
      continue;
    }
    let decoded: gm.BondingCurve;
    try {
      decoded = gm.decodeBondingCurve(account.data);
    } catch (e) {
      notes.push(`curve ${key}: skipped, ${e instanceof Error ? e.message : String(e)}`);
      continue;
    }
    if (!account.address.equals(gm.bondingCurveAddress(cluster, decoded.mint))) {
      notes.push(`curve ${key}: skipped, not at the curve address of its mint`);
      continue;
    }
    if (!decoded.complete || decoded.migrated || decoded.realTokenReserves !== 0n) continue;
    if (paused) {
      notes.push(`curve ${key}: sold out, migrate waits: the launchpad is paused`);
      continue;
    }
    migrates.push({ kind: 'migrate', mint: decoded.mint, curve: account.address, ammConfig: config.value.raydiumAmmConfig });
  }
  migrates.sort((a, b) => a.mint.toBase58().localeCompare(b.mint.toBase58()));
  return { configError: null, actions: [...settles, ...observes, ...migrates], notes, watch };
}

/** The instructions of one action, sent by `payer` (who only pays the network fee). */
export function crankInstructions(
  cluster: gm.Cluster,
  payer: PublicKey,
  action: CrankAction,
  alternativeAmmConfig: PublicKey | null = null,
): TransactionInstruction[] {
  switch (action.kind) {
    case 'settle':
      return [gm.buildSettleInstruction({ cluster, mint: action.mint })];
    case 'observe':
      return [gm.buildObserveInstruction({ cluster, mint: action.mint })];
    case 'migrate':
      return [
        gm.buildSetComputeUnitLimitInstruction(MIGRATE_COMPUTE_UNITS),
        gm.buildMigrateInstruction({ cluster, payer, mint: action.mint, ammConfig: action.ammConfig, alternativeAmmConfig }),
      ];
  }
}

export function describeAction(action: CrankAction): string {
  switch (action.kind) {
    case 'settle': {
      const names = ['open', 'YES won', 'NO won', 'cancelled: one side had no bets', 'cancelled: launchpad halted'];
      return `settle market ${action.market.toBase58()} (mint ${action.mint.toBase58()}): ${names[action.state] ?? action.state}`;
    }
    case 'observe':
      return `observe market ${action.market.toBase58()} (mint ${action.mint.toBase58()}): half_sold_seen ${action.halfSoldSeen ? 1 : 0}, halt_seen ${action.haltSeen ? 1 : 0}`;
    case 'migrate':
      return `migrate curve ${action.curve.toBase58()} (mint ${action.mint.toBase58()}) on fee tier ${action.ammConfig.toBase58()}`;
  }
}

// =======================================================================================
// migrate: the second attempt with the fallback tier (INTEGRATION.md 3, "Graduation")
// =======================================================================================

export type MigrateRetry = { readonly retry: true; readonly alternative: PublicKey } | { readonly retry: false; readonly reason: string };

const ZERO_KEY = new PublicKey(new Uint8Array(32));

/**
 * After a failed `migrate` (sent without anything in the slot): send it again with exactly
 * `Config.fallback_amm_config` in the slot only if the launchpad answered 6030
 * (FallbackRequired) for the migrate instruction, and a fallback is stored (not all zero
 * and not the first tier itself, which the launchpad counts as none). Never anything else.
 */
export function migrateRetry(failure: ProgramFailure | null, config: gm.LaunchpadConfig, cluster: gm.Cluster): MigrateRetry {
  if (failure === null) return { retry: false, reason: 'not a program error' };
  if (failure.code !== FALLBACK_REQUIRED) return { retry: false, reason: `error ${failure.code}, not FallbackRequired (6030)` };
  if (failure.instruction !== null && failure.instruction !== MIGRATE_INSTRUCTION_INDEX) {
    return { retry: false, reason: `6030 came from instruction ${failure.instruction}, not from migrate` };
  }
  if (failure.program !== null && failure.program !== gm.launchpadProgramId(cluster).toBase58()) {
    return { retry: false, reason: `6030 came from ${failure.program}, not from the launchpad` };
  }
  const fallback = config.fallbackAmmConfig;
  if (fallback.equals(ZERO_KEY) || fallback.equals(config.raydiumAmmConfig)) {
    return { retry: false, reason: 'the launchpad asked for the fallback tier but Config stores none' };
  }
  return { retry: true, alternative: fallback };
}

// =======================================================================================
// Back-off after a failed send, so that a market that keeps failing costs few fees
// =======================================================================================

export interface Backoff {
  readonly failures: number;
  /** PC time in ms until which the key is left alone. */
  readonly until: number;
}

const BACKOFF_STEPS_MS = [60_000, 300_000, 1_800_000];

export function backoffAfterFailure(previous: Backoff | undefined, nowMs: number): Backoff {
  const failures = (previous?.failures ?? 0) + 1;
  const wait = BACKOFF_STEPS_MS[Math.min(failures, BACKOFF_STEPS_MS.length) - 1] ?? 1_800_000;
  return { failures, until: nowMs + wait };
}

export function isBackedOff(backoff: Backoff | undefined, nowMs: number): boolean {
  return backoff !== undefined && nowMs < backoff.until;
}

/** The key an action is backed off under: one per market or curve and kind. */
export function actionKey(action: CrankAction): string {
  return `${action.kind}:${action.kind === 'migrate' ? action.curve.toBase58() : action.market.toBase58()}`;
}
