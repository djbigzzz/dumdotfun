// Shared by the tests: the golden vectors of ../client/golden (account bytes recorded in the
// sandbox with the real programs) and small builders of coins from them.

import { readFileSync } from 'node:fs';
import * as gm from '../../client/gradmarket.ts';
import { decodeRentSysvar } from '../src/logic/rent.ts';
import type { RentPrice } from '../src/logic/rent.ts';
import type { Coin, PositionRow } from '../src/logic/snapshot.ts';

/** The `body` of a file in ../client/golden. */
export function golden<T>(name: string): T {
  const text = readFileSync(new URL(`../../client/golden/${name}`, import.meta.url), 'utf8');
  return (JSON.parse(text) as { body: T }).body;
}

export function fromHex(text: string): Uint8Array {
  if (text.length % 2 !== 0 || !/^[0-9a-f]*$/.test(text)) throw new Error('not hex');
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

export interface GoldenAccount {
  readonly address: string;
  readonly data: string;
  readonly kind: 'launchpadConfig' | 'bondingCurve' | 'metadata' | 'market' | 'position';
  readonly label: string;
  readonly lamports: string;
  readonly owner: string;
}

const accounts = golden<GoldenAccount[]>('accounts.json');

/** The golden account with exactly this label. */
export function account(label: string): GoldenAccount {
  const found = accounts.filter((a) => a.label === label);
  if (found.length !== 1 || found[0] === undefined) throw new Error(`golden account "${label}": ${found.length} rows`);
  return found[0];
}

export function allAccounts(): readonly GoldenAccount[] {
  return accounts;
}

export function curveOf(label: string): gm.BondingCurve {
  return gm.decodeBondingCurve(fromHex(account(label).data));
}

export function marketOf(label: string): gm.Market {
  return gm.decodeMarket(fromHex(account(label).data));
}

export function configOf(label: string): gm.LaunchpadConfig {
  return gm.decodeLaunchpadConfig(fromHex(account(label).data));
}

export function positionRowOf(label: string): PositionRow {
  const a = account(label);
  return { address: a.address, lamports: BigInt(a.lamports), position: gm.decodePosition(fromHex(a.data)) };
}

export const FRESH_CONFIG = 'fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set';

/** Devnet's rent price on 7 December 2026: 2,575 lamports per byte, threshold 1. */
export const DEVNET_RENT: RentPrice = { lamportsPerByte: 2_575n, threshold: 1 };

/** The sandbox's Rent sysvar (golden/shapes.json). */
export function sandboxRent(): RentPrice {
  return decodeRentSysvar(fromHex(golden<{ rentSysvar: string }>('shapes.json').rentSysvar));
}

/** A coin from decoded accounts. */
export function coin(curve: gm.BondingCurve, market: gm.Market | null, positions: readonly PositionRow[] = [], name: string | null = 'Test coin'): Coin {
  return {
    mint: curve.mint.toBase58(),
    curve,
    creator: curve.creator.toBase58(),
    market,
    marketAddress: market === null ? null : 'market-address',
    positions,
    yesWallets: positions.filter((p) => p.position.yesAmount > 0n).length,
    noWallets: positions.filter((p) => p.position.noAmount > 0n).length,
    name,
    symbol: name === null ? null : 'TEST',
    uri: name === null ? null : '',
  };
}

/** The bytes of a curve with some fields replaced (to make curves of other mints, creators and times). */
export function patchCurve(
  data: Uint8Array,
  patch: { mint?: Uint8Array; creator?: Uint8Array; createdAt?: bigint; realToken?: bigint },
): Uint8Array {
  const out = data.slice();
  const view = new DataView(out.buffer);
  const o = gm.BONDING_CURVE_OFFSETS;
  if (patch.mint !== undefined) out.set(patch.mint, o.mint);
  if (patch.creator !== undefined) out.set(patch.creator, o.creator);
  if (patch.createdAt !== undefined) view.setBigInt64(o.createdAt, patch.createdAt, true);
  if (patch.realToken !== undefined) view.setBigUint64(o.realTokenReserves, patch.realToken, true);
  return out;
}

/** A Clock sysvar's 40 bytes with this unix timestamp. */
export function clockBytes(unixTimestamp: bigint): Uint8Array {
  const out = new Uint8Array(40);
  new DataView(out.buffer).setBigInt64(32, unixTimestamp, true);
  return out;
}

/** 32 bytes that are `seed` repeated: a made-up address for tests. */
export function fakeKey(seed: number): Uint8Array {
  return new Uint8Array(32).fill(seed);
}
