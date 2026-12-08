// What the scripts' transactions cost besides the amounts they trade and stake: rent of the
// accounts they create, the launchpad's and Metaplex's fixed amounts, network fees.
//
// Rent is not a fixed number: the price per byte is whatever the cluster's Rent sysvar says
// (devnet about 2,575 lamports per byte, mainnet about 5,080 on 1 December 2026; it can
// change). A script that reads a cluster takes the price from the cluster's Rent sysvar.
// Without a cluster (a dry run with no RPC, or an offline snapshot that has no Rent sysvar)
// it assumes DEFAULT_RENT_LAMPORTS_PER_BYTE and says so. The default is the network
// software's own default price, higher than both clusters' today, so an estimate made with
// it is too high rather than too low.
//
// test/costs.test.ts checks this model against the sandbox: at the sandbox's rent (its Rent
// sysvar, golden/shapes.json) a demo launch costs exactly what the sandbox charged.

import { SYSVAR_RENT_PUBKEY } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import type { Chain } from './runtime.ts';

/** The price per byte assumed when no cluster was read (solana-rent 4.4's DEFAULT_LAMPORTS_PER_BYTE). */
export const DEFAULT_RENT_LAMPORTS_PER_BYTE = 6_960n;
/** Every account pays rent for 128 bytes more than its data (solana-rent's ACCOUNT_STORAGE_OVERHEAD). */
export const ACCOUNT_STORAGE_OVERHEAD = 128n;
/** The network's base fee for each signature of a transaction. */
export const NETWORK_FEE_PER_SIGNATURE = 5_000n;
/** The launchpad's smallest reserve of a curve's SOL vault (its constants.rs, MIN_VAULT_RESERVE). */
export const MIN_VAULT_RESERVE = 890_880n;
/**
 * What Metaplex keeps in a new metadata account on top of its rent: measured in the sandbox
 * with the mainnet Metaplex program (golden/shapes.json, launchAccounts).
 */
export const METAPLEX_CREATE_FEE = 10_000_000n;
/** Kept in every wallet's estimate for a retried transaction or two (200 network fees). */
export const FEE_MARGIN = 1_000_000n;

/** Account sizes in bytes (the metadata size as the sandbox's Metaplex created it). */
export const ACCOUNT_BYTES = Object.freeze({
  wallet: 0,
  curveVault: 0,
  mint: 82,
  tokenAccount: 165,
  bondingCurve: gm.BONDING_CURVE_SIZE,
  metadata: 607,
  market: gm.MARKET_SIZE,
  position: gm.POSITION_SIZE,
});

export interface RentPrice {
  /** The sysvar's lamports per byte. */
  readonly lamportsPerByte: bigint;
  /** The sysvar's exemption threshold: 1 since SIMD-0194, 2 before. */
  readonly threshold: number;
  /** Where the price came from. */
  readonly source: 'cluster' | 'default';
}

/** The price assumed when no cluster was read. */
export function defaultRent(): RentPrice {
  return { lamportsPerByte: DEFAULT_RENT_LAMPORTS_PER_BYTE, threshold: 1, source: 'default' };
}

/** The Rent sysvar's 17 bytes: lamports per byte (u64), exemption threshold (f64), burn percent (u8). */
export function decodeRentSysvar(data: Uint8Array): RentPrice {
  if (!(data instanceof Uint8Array) || data.length !== 17) throw new RangeError(`the Rent sysvar is 17 bytes, not ${data.length}`);
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const lamportsPerByte = view.getBigUint64(0, true);
  const threshold = view.getFloat64(8, true);
  if (lamportsPerByte === 0n || !Number.isFinite(threshold) || threshold <= 0 || threshold > 100) {
    throw new RangeError('the Rent sysvar holds an implausible price');
  }
  return { lamportsPerByte, threshold, source: 'cluster' };
}

/** Lamports an account of `bytes` data bytes must hold, exactly as solana-rent 4.4 computes it. */
export function rentExemptMinimum(rent: RentPrice, bytes: number): bigint {
  if (!Number.isInteger(bytes) || bytes < 0 || bytes > 10 * 1024 * 1024) throw new RangeError('bytes out of range');
  const base = (ACCOUNT_STORAGE_OVERHEAD + BigInt(bytes)) * rent.lamportsPerByte;
  if (rent.threshold === 1) return base;
  if (rent.threshold === 2) return 2n * base;
  if (base > BigInt(Number.MAX_SAFE_INTEGER)) throw new RangeError('rent too large to compute exactly');
  return BigInt(Math.floor(Number(base) * rent.threshold));
}

/** The price as text, saying where it came from. */
export function describeRent(rent: RentPrice): string {
  const perByte = rent.threshold === 1 ? rent.lamportsPerByte : rentExemptMinimum(rent, 1) - rentExemptMinimum(rent, 0);
  return rent.source === 'cluster'
    ? `rent ${perByte} lamports per byte, as the cluster's Rent sysvar says`
    : `rent ${perByte} lamports per byte: an assumed default, because no cluster was read (devnet charges about 2,575 and mainnet about 5,080; the default is set high so the estimate is not too low)`;
}

/** The cluster's rent price from its Rent sysvar; the stated default when the chain has none (an offline snapshot). */
export async function readRent(chain: Chain): Promise<RentPrice> {
  const [sysvar] = await chain.accounts([SYSVAR_RENT_PUBKEY]);
  if (sysvar === null || sysvar === undefined) return defaultRent();
  return decodeRentSysvar(sysvar.data);
}

/** What a wallet must keep at least, unless it is emptied to exactly 0 (DESIGN.md 2.6: dust is refused). */
export function walletMinimum(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, ACCOUNT_BYTES.wallet);
}

/**
 * What the creator pays for `create_token`, network fee aside: the mint, the curve, the
 * curve vault's reserve, the curve's token vault and the metadata account (with Metaplex's
 * fixed amount).
 */
export function launchRent(rent: RentPrice): bigint {
  const vault = rentExemptMinimum(rent, ACCOUNT_BYTES.curveVault);
  return (
    rentExemptMinimum(rent, ACCOUNT_BYTES.mint) +
    rentExemptMinimum(rent, ACCOUNT_BYTES.bondingCurve) +
    (vault > MIN_VAULT_RESERVE ? vault : MIN_VAULT_RESERVE) +
    rentExemptMinimum(rent, ACCOUNT_BYTES.tokenAccount) +
    rentExemptMinimum(rent, ACCOUNT_BYTES.metadata) +
    METAPLEX_CREATE_FEE
  );
}

/** What the first bet pays for the market account (DESIGN.md 2.4): the larger of its rent and MARKET_RESERVE. */
export function marketCreationCost(rent: RentPrice): bigint {
  const r = rentExemptMinimum(rent, ACCOUNT_BYTES.market);
  return r > gm.MARKET_RESERVE ? r : gm.MARKET_RESERVE;
}

/** What a wallet's first bet on a market pays for its position (returned by its claim). */
export function positionRent(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, ACCOUNT_BYTES.position);
}

/** A token account's rent (a purchase's associated token account, the wSOL account of a pool sale). */
export function tokenAccountRent(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, ACCOUNT_BYTES.tokenAccount);
}

/** Network fees for `signatures` signatures in all (each transaction pays per signature). */
export function networkFees(signatures: number): bigint {
  if (!Number.isInteger(signatures) || signatures < 0) throw new RangeError('signatures out of range');
  return BigInt(signatures) * NETWORK_FEE_PER_SIGNATURE;
}
