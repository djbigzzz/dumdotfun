// What a transaction of the page costs besides the amounts traded and staked: the deposits
// ("rent") of the accounts it creates, and the network fee. The rent price is read from the
// chain's Rent sysvar, never hard-coded. test/rent.test.ts requires these functions to give
// the same numbers as the scripts' ../client/lib/costs.ts.

import { BONDING_CURVE_SIZE, MARKET_RESERVE, MARKET_SIZE, POSITION_SIZE } from '../../../client/gradmarket.ts';

/** Every account pays rent for 128 bytes more than its data. */
const ACCOUNT_STORAGE_OVERHEAD = 128n;
/** The network's fee for each signature of a transaction. */
export const NETWORK_FEE_PER_SIGNATURE = 5_000n;
/** The launchpad's smallest reserve of a curve's SOL vault (its constants.rs). */
const MIN_VAULT_RESERVE = 890_880n;
/** What Metaplex keeps in a new metadata account on top of its rent. */
const METAPLEX_CREATE_FEE = 10_000_000n;

const MINT_BYTES = 82;
const TOKEN_ACCOUNT_BYTES = 165;
const METADATA_BYTES = 607;

export interface RentPrice {
  /** The sysvar's lamports per byte. */
  readonly lamportsPerByte: bigint;
  /** The sysvar's exemption threshold: 1 since SIMD-0194, 2 before. */
  readonly threshold: number;
}

/** The Rent sysvar's 17 bytes: lamports per byte (u64), exemption threshold (f64), burn percent (u8). */
export function decodeRentSysvar(data: Uint8Array): RentPrice {
  if (!(data instanceof Uint8Array) || data.length !== 17) throw new RangeError('the Rent sysvar is 17 bytes');
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const lamportsPerByte = view.getBigUint64(0, true);
  const threshold = view.getFloat64(8, true);
  if (lamportsPerByte === 0n || !Number.isFinite(threshold) || threshold <= 0 || threshold > 100) {
    throw new RangeError('the Rent sysvar holds an implausible price');
  }
  return { lamportsPerByte, threshold };
}

/** Lamports an account of `bytes` data bytes must hold. */
export function rentExemptMinimum(rent: RentPrice, bytes: number): bigint {
  if (!Number.isInteger(bytes) || bytes < 0 || bytes > 10 * 1024 * 1024) throw new RangeError('bytes out of range');
  const base = (ACCOUNT_STORAGE_OVERHEAD + BigInt(bytes)) * rent.lamportsPerByte;
  if (rent.threshold === 1) return base;
  if (rent.threshold === 2) return 2n * base;
  if (base > BigInt(Number.MAX_SAFE_INTEGER)) throw new RangeError('rent too large to compute exactly');
  return BigInt(Math.floor(Number(base) * rent.threshold));
}

/** What a wallet must keep at least, unless it is emptied to exactly 0. */
export function walletMinimum(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, 0);
}

/** What the first bet on a token pays for the market account. It does not come back. */
export function marketCreationCost(rent: RentPrice): bigint {
  const r = rentExemptMinimum(rent, MARKET_SIZE);
  return r > MARKET_RESERVE ? r : MARKET_RESERVE;
}

/** What a wallet's first bet on a market pays for its position. It comes back at the claim. */
export function positionDeposit(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, POSITION_SIZE);
}

/** The deposit of a token account (a first purchase of a token creates one). */
export function tokenAccountDeposit(rent: RentPrice): bigint {
  return rentExemptMinimum(rent, TOKEN_ACCOUNT_BYTES);
}

/** What the creator pays for a launch, network fee aside. */
export function launchDeposits(rent: RentPrice): bigint {
  const vault = rentExemptMinimum(rent, 0);
  return (
    rentExemptMinimum(rent, MINT_BYTES) +
    rentExemptMinimum(rent, BONDING_CURVE_SIZE) +
    (vault > MIN_VAULT_RESERVE ? vault : MIN_VAULT_RESERVE) +
    rentExemptMinimum(rent, TOKEN_ACCOUNT_BYTES) +
    rentExemptMinimum(rent, METADATA_BYTES) +
    METAPLEX_CREATE_FEE
  );
}

/** Network fee of a transaction with `signatures` signatures and no priority fee. */
export function networkFee(signatures: number): bigint {
  if (!Number.isInteger(signatures) || signatures < 1 || signatures > 12) throw new RangeError('signatures out of range');
  return BigInt(signatures) * NETWORK_FEE_PER_SIGNATURE;
}

/**
 * Whether a wallet with `balance` lamports can pay `spend` lamports. The network refuses a
 * transaction that leaves a wallet with dust: more than 0 and less than its minimum.
 */
export type Affordability =
  | { readonly ok: true }
  | { readonly ok: false; readonly reason: 'not_enough' | 'dust'; readonly missing: bigint };

export function canAfford(rent: RentPrice, balance: bigint, spend: bigint): Affordability {
  if (balance < spend) return { ok: false, reason: 'not_enough', missing: spend - balance };
  const left = balance - spend;
  const minimum = walletMinimum(rent);
  if (left !== 0n && left < minimum) return { ok: false, reason: 'dust', missing: minimum - left };
  return { ok: true };
}
