// Shared by the script tests: golden account bytes turned into account snapshots, and the
// small byte edits that move a golden state to the next row of a rule table.

import { PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import type { AccountSnapshot, SnapshotFile } from '../lib/runtime.ts';
import { fromHex, golden, hex } from './helpers.ts';

export const CLUSTER: gm.Cluster = 'default';
export const GM_ID = gm.graduationMarketsProgramId(CLUSTER);
export const LAUNCHPAD_ID = gm.launchpadProgramId(CLUSTER);
export const CONFIG_ADDRESS = gm.launchpadConfigAddress(CLUSTER);

export interface StateJson {
  readonly config: string;
  readonly curve: string;
  readonly market: string | null;
  readonly position?: string | null;
  readonly now: string;
}

export interface RuleRow {
  readonly label: string;
  readonly mint: string;
  readonly result: { readonly accepted: boolean; readonly code?: number; readonly name?: string; readonly state?: number; readonly halfSoldSeen?: boolean; readonly haltSeen?: boolean };
  readonly state: StateJson;
}

export interface RulesJson {
  readonly settleChecks: readonly RuleRow[];
  readonly observeChecks: readonly RuleRow[];
  readonly betChecks: readonly (RuleRow & { readonly bettor: string; readonly side: number; readonly amount: string })[];
  readonly claims: readonly {
    readonly label: string;
    readonly mint: string;
    readonly owner: string;
    readonly market: string;
    readonly position: string;
    readonly paid: string;
  }[];
}

export interface AccountVector {
  readonly address: string;
  readonly owner: string;
  readonly lamports: string;
  readonly kind: string;
  readonly label: string;
  readonly data: string;
}

export function rules(): RulesJson {
  return golden<RulesJson>('market_rules.json');
}

export function accountVectors(): AccountVector[] {
  return golden<AccountVector[]>('accounts.json');
}

export function vectorByLabel(label: string): AccountVector {
  const v = accountVectors().find((a) => a.label === label);
  if (v === undefined) throw new Error(`no golden account "${label}"`);
  return v;
}

export function snap(address: PublicKey, owner: PublicKey, data: Uint8Array, lamports = 1_000_000n): AccountSnapshot {
  return { address, owner, lamports, executable: false, data };
}

export function configSnap(hex: string): AccountSnapshot {
  return snap(CONFIG_ADDRESS, LAUNCHPAD_ID, fromHex(hex));
}

export function marketSnap(hex: string): AccountSnapshot {
  const data = fromHex(hex);
  return snap(gm.marketAddress(CLUSTER, gm.decodeMarket(data).mint), GM_ID, data);
}

export function curveSnap(hex: string): AccountSnapshot {
  const data = fromHex(hex);
  return snap(gm.bondingCurveAddress(CLUSTER, gm.decodeBondingCurve(data).mint), LAUNCHPAD_ID, data);
}

export function curveMap(...curves: AccountSnapshot[]): Map<string, AccountSnapshot | null> {
  return new Map(curves.map((c) => [c.address.toBase58(), c]));
}

/** A copy of `data` with a little-endian integer written at `offset`. */
export function withInt(data: Uint8Array, offset: number, size: number, value: bigint): Uint8Array {
  const out = data.slice();
  let v = value < 0n ? value + (1n << BigInt(8 * size)) : value;
  for (let i = 0; i < size; i++) {
    out[offset + i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

export function withBytes(data: Uint8Array, offset: number, bytes: Uint8Array): Uint8Array {
  const out = data.slice();
  out.set(bytes, offset);
  return out;
}

export function withSnapData(s: AccountSnapshot, data: Uint8Array): AccountSnapshot {
  return { ...s, data };
}

/** A market snapshot with fields changed (by byte edits of the golden bytes). */
export function editMarket(
  s: AccountSnapshot,
  e: { createdAt?: bigint; yesPool?: bigint; noPool?: bigint; state?: number; halfSoldSeen?: boolean; haltSeen?: boolean },
): AccountSnapshot {
  const o = gm.MARKET_OFFSETS;
  let d = s.data;
  if (e.createdAt !== undefined) d = withInt(d, o.createdAt, 8, e.createdAt);
  if (e.yesPool !== undefined) d = withInt(d, o.yesPool, 8, e.yesPool);
  if (e.noPool !== undefined) d = withInt(d, o.noPool, 8, e.noPool);
  if (e.state !== undefined) d = withInt(d, o.state, 1, BigInt(e.state));
  if (e.halfSoldSeen !== undefined) d = withInt(d, o.halfSoldSeen, 1, e.halfSoldSeen ? 1n : 0n);
  if (e.haltSeen !== undefined) d = withInt(d, o.haltSeen, 1, e.haltSeen ? 1n : 0n);
  return withSnapData(s, d);
}

export function editCurve(
  s: AccountSnapshot,
  e: { realTokenReserves?: bigint; completedAt?: bigint; complete?: boolean; migrated?: boolean; createdAt?: bigint },
): AccountSnapshot {
  const o = gm.BONDING_CURVE_OFFSETS;
  let d = s.data;
  if (e.realTokenReserves !== undefined) d = withInt(d, o.realTokenReserves, 8, e.realTokenReserves);
  if (e.completedAt !== undefined) d = withInt(d, o.completedAt, 8, e.completedAt);
  if (e.complete !== undefined) d = withInt(d, o.complete, 1, e.complete ? 1n : 0n);
  if (e.migrated !== undefined) d = withInt(d, o.migrated, 1, e.migrated ? 1n : 0n);
  if (e.createdAt !== undefined) d = withInt(d, o.createdAt, 8, e.createdAt);
  return withSnapData(s, d);
}

export function editConfig(
  s: AccountSnapshot,
  e: { pausedAt?: bigint; paused?: boolean; resumeAt?: bigint; graduationHoldUntil?: bigint; fallbackAmmConfig?: PublicKey; feeBps?: number },
): AccountSnapshot {
  const o = gm.LAUNCHPAD_CONFIG_OFFSETS;
  let d = s.data;
  if (e.pausedAt !== undefined) d = withInt(d, o.pausedAt, 8, e.pausedAt);
  if (e.paused !== undefined) d = withInt(d, o.paused, 1, e.paused ? 1n : 0n);
  if (e.resumeAt !== undefined) d = withInt(d, o.resumeAt, 8, e.resumeAt);
  if (e.graduationHoldUntil !== undefined) d = withInt(d, o.graduationHoldUntil, 8, e.graduationHoldUntil);
  if (e.fallbackAmmConfig !== undefined) d = withBytes(d, o.fallbackAmmConfig, e.fallbackAmmConfig.toBytes());
  if (e.feeBps !== undefined) d = withInt(d, o.feeBps, 2, BigInt(e.feeBps));
  return withSnapData(s, d);
}

/**
 * An offline snapshot for a dry run of the crank without any network (fixtures/): golden
 * accounts of the main sandbox at one moment, 24 hours and 60 seconds after market B's
 * token was created. The crank then settles B (NO), settles C (one side only), migrates A.
 */
export function buildOfflineSnapshot(): SnapshotFile {
  const settle = rules().settleChecks;
  const rowB = settle.find((r) => r.label === 'B: 24 hours plus 60 seconds');
  const rowC = settle.find((r) => r.label === 'C: one side only, 6 hours over');
  if (rowB === undefined || rowC === undefined || rowB.state.market === null || rowC.state.market === null) throw new Error('golden rows missing');
  const accounts = [
    configSnap(rowB.state.config),
    marketSnap(rowB.state.market),
    curveSnap(rowB.state.curve),
    marketSnap(rowC.state.market),
    curveSnap(rowC.state.curve),
    curveSnap(vectorByLabel('A: sold out').data),
  ].map((a) => ({ address: a.address.toBase58(), owner: a.owner.toBase58(), lamports: a.lamports.toString(), data: hex(a.data) }));
  return {
    about: 'golden accounts (client/golden, written by tests-svm/tests/golden.rs) for an offline dry run of crank.ts with --cluster default; rebuilt and compared by test/fixtures.test.ts',
    clockUnixTimestamp: rowB.state.now,
    accounts,
  };
}
