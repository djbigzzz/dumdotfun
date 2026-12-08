// gradmarket.ts - the one shared module of "Will it graduate?" (DESIGN.md 4.1).
//
// The site's browser builds every transaction a visitor signs with this file, and its
// server reads the chain with it. The same file runs in the site's bundler and directly in
// Node 24, so it is plain, erasable TypeScript: no enums, no namespaces, no parameter
// properties, and no import of another local file. It imports only from @solana/web3.js
// and, for TransactionInstruction data, from 'buffer'.
//
// Rules this file keeps:
// - Every amount of lamports or token base units is a bigint. A JavaScript number only
//   carries small integers that are not amounts: bumps, basis points, sides, states.
// - Every number is checked before it is encoded; a value that does not fit is refused.
//   So is text with a broken character (a lone UTF-16 surrogate): it is never repaired.
// - What it builds, it would also accept: a bet transaction's compute-unit limit (100,000
//   to 1,400,000) and priority fee (default ceiling 0.0001 SOL) have the same bounds in
//   buildBetTransaction and in checkBetTransaction. Slippage from minOut is at most 10%.
// - The curve arithmetic is a line-by-line port of the launchpad's curve.rs, the payout
//   arithmetic of this program's payout.rs, with every rounding as in the Rust.
// - The golden vectors in golden/ (written by tests-svm/tests/golden.rs from the sandbox)
//   are the proof: test/golden.test.ts requires this file to reproduce every one.

import { PublicKey, Transaction, TransactionInstruction } from '@solana/web3.js';
import type { AccountMeta } from '@solana/web3.js';
import { Buffer } from 'buffer';

// =======================================================================================
// 1. Clusters, program ids, constants (DESIGN.md 2.3, 2.14; launchpad INTEGRATION.md 1)
// =======================================================================================

/** 'default' = the ids the sandbox uses (the default builds); 'devnet' = the devnet builds. */
export type Cluster = 'default' | 'devnet';

/** An address as a PublicKey or as its canonical base58 text. */
export type AddressLike = PublicKey | string;

export interface ClusterAddresses {
  /** This program (graduation_markets). */
  readonly graduationMarkets: string;
  /** The launchpad program (dumfun): the only program whose accounts are read. */
  readonly launchpad: string;
  /** The launchpad's settings account: derived under the launchpad from the seed "config". */
  readonly launchpadConfig: string;
  /** Raydium CPMM, which the launchpad's `migrate` calls. */
  readonly raydiumCpmm: string;
  /** Raydium fee tier 0 (AmmConfig index 0) of that cluster's Raydium. */
  readonly raydiumAmmConfig0: string;
  /** Raydium's account for pool-creation fees on that cluster. */
  readonly raydiumCreatePoolFee: string;
}

export const CLUSTER_ADDRESSES: Readonly<Record<Cluster, ClusterAddresses>> = Object.freeze({
  default: Object.freeze({
    graduationMarkets: 'GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao',
    launchpad: '9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49',
    launchpadConfig: '2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U',
    raydiumCpmm: 'CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C',
    raydiumAmmConfig0: 'D4FPEruKEHrG5TenZ2mpDGEfu1iUvTiqBxvpU8HLBvC2',
    raydiumCreatePoolFee: 'DNXgeM9EiiaAbaWvwjHj9fQQLAX5ZsfHyvmYUNRAdNC8',
  }),
  devnet: Object.freeze({
    graduationMarkets: '7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ',
    launchpad: '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG',
    launchpadConfig: 'FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr',
    raydiumCpmm: 'DRaycpLY18LhpbydsBWbVJtxpNv9oXPgjRSfpF2bWpYb',
    raydiumAmmConfig0: '5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy',
    raydiumCreatePoolFee: '3oE58BKVt8KuYkGxx8zBojugnymWmBiyafWgMrnb6eYy',
  }),
});

/** Programs and accounts that are the same on every cluster. */
export const WELL_KNOWN = Object.freeze({
  systemProgram: '11111111111111111111111111111111',
  tokenProgram: 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA',
  associatedTokenProgram: 'ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL',
  metaplexProgram: 'metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s',
  computeBudgetProgram: 'ComputeBudget111111111111111111111111111111',
  bpfLoaderUpgradeable: 'BPFLoaderUpgradeab1e11111111111111111111111',
  rentSysvar: 'SysvarRent111111111111111111111111111111111',
  wsolMint: 'So11111111111111111111111111111111111111112',
});

/** The largest u64. */
export const U64_MAX: bigint = (1n << 64n) - 1n;

// The constants of DESIGN.md 2.3. They are fixed in the program's binary.
/**
 * YES needs a sell-out less than this many seconds after the token's creation: 7 days. A
 * token created before OLD_LIMIT_BEFORE keeps OLD_OUTCOME_SECONDS instead; the limit of
 * one token is outcomeSeconds(createdAt).
 */
export const OUTCOME_SECONDS = 604_800n;
/** The limit before the change of 8 December 2026: 24 hours. */
export const OLD_OUTCOME_SECONDS = 86_400n;
/** 8 December 2026, 17:00:00 UTC. A token created before this moment keeps the 24 hours it was launched with; a token created at or after it has 7 days. */
export const OLD_LIMIT_BEFORE = 1_796_749_200n;
/** Bets are taken for this many seconds after the token's creation. */
export const BETTING_SECONDS = 21_600n;
/** Seconds after the token's limit before a NO can be recorded. */
export const SETTLE_GRACE_SECONDS = 60n;
/** Half of the curve, in token base units: bets only while at least this much is unsold. */
export const MIN_TOKENS_LEFT = 396_550_000_000_000n;
/** The most all bets on one side of one market add up to: 1 SOL. */
export const SIDE_CAP = 1_000_000_000n;
/** The most one wallet stakes on one side of one market: 0.25 SOL. */
export const WALLET_SIDE_CAP = 250_000_000n;
/** The smallest bet: 0.01 SOL. */
export const MIN_BET = 10_000_000n;
/** Lamports a market account keeps for itself. */
export const MARKET_RESERVE = 1_670_400n;

export type Side = 1 | 2;
export const SIDE_YES = 1;
export const SIDE_NO = 2;

/** `Market.state` (DESIGN.md 2.4). */
export type MarketState = 0 | 1 | 2 | 3 | 4;
export const STATE_OPEN = 0;
export const STATE_YES_WON = 1;
export const STATE_NO_WON = 2;
export const STATE_CANCELLED_ONE_SIDED = 3;
export const STATE_CANCELLED_HALTED = 4;

export const MARKET_SIZE = 112;
export const POSITION_SIZE = 89;
export const BONDING_CURVE_SIZE = 220;
export const LAUNCHPAD_CONFIG_SIZE = 277;

// The launchpad's curve (its curve.rs) and limits (its constants.rs).
export const TOKEN_DECIMALS = 6;
export const TOTAL_SUPPLY = 1_000_000_000_000_000n;
export const CURVE_SUPPLY = 793_100_000_000_000n;
export const POOL_SUPPLY = 206_900_000_000_000n;
export const VIRTUAL_SOL_OFFSET = 30_000_000_000n;
export const VIRTUAL_TOKEN_OFFSET = 279_900_000_000_000n;
export const BPS_DENOMINATOR = 10_000n;
export const MAX_FEE_BPS = 200;
export const MAX_MIGRATION_FEE = 1_000_000_000n;
export const MAX_PAUSE_SECONDS = 2_592_000n;
export const UNPAUSE_DELAY_SECONDS = 3_600n;
export const REOPEN_DELAY_SECONDS = 604_800n;
export const GRADUATION_HOLD_SECONDS = 259_200n;
export const MAX_NAME_BYTES = 32;
export const MAX_SYMBOL_BYTES = 10;
export const MAX_URI_BYTES = 200;

/** "Buy what is left": a budget of the quoted cost plus 0.01 SOL (DESIGN.md 4.1). */
export const BUY_REST_MARGIN = 10_000_000n;
/** The slippage the page uses unless the user chooses another: 1% (DESIGN.md 4.1). */
export const DEFAULT_SLIPPAGE_BPS = 100;
/**
 * The loosest slippage `minOut` takes: 10%. A looser limit is never computed here; a caller
 * who knows why it needs one passes it to a builder as an explicit number.
 */
export const MAX_SLIPPAGE_BPS = 1_000;
/** The most compute units a transaction can ask for. */
export const MAX_COMPUTE_UNIT_LIMIT = 1_400_000;
/**
 * The fewest compute units this module asks for, and the fewest a bet transaction may ask for
 * in `checkBetTransaction`. The heaviest bet (the first one on a market whose address already
 * held SOL) used at most 39,051 units over 48 mints in the sandbox (tests-svm/tests/rv_client.rs),
 * so this is about 2.6 times that. A smaller limit can only make the transaction fail after
 * its fee is paid.
 */
export const MIN_COMPUTE_UNIT_LIMIT = 100_000;
/** The default ceiling on the priority fee of a bet transaction, built or checked: 0.0001 SOL. */
export const DEFAULT_MAX_PRIORITY_FEE_LAMPORTS = 100_000n;

/** Seeds of every derived address of both programs (and of Raydium and Metaplex). */
export const SEEDS = Object.freeze({
  market: 'market',
  position: 'position',
  config: 'config',
  feeVault: 'fee_vault',
  bondingCurve: 'bonding_curve',
  curveVault: 'curve_vault',
  poolState: 'pool_state',
  vaultWsol: 'vault_wsol',
  eventAuthority: '__event_authority',
  metadata: 'metadata',
  raydiumAuthority: 'vault_and_lp_mint_auth_seed',
  raydiumLpMint: 'pool_lp_mint',
  raydiumPoolVault: 'pool_vault',
  raydiumObservation: 'observation',
  raydiumAmmConfig: 'amm_config',
});

/** Byte offsets of `Market` (DESIGN.md 2.4). */
export const MARKET_OFFSETS = Object.freeze({
  mint: 8, createdAt: 40, yesPool: 48, noPool: 56, paidOut: 64, settledAt: 72,
  state: 80, bump: 81, halfSoldSeen: 82, haltSeen: 83, reserved: 84,
});
/** Byte offsets of `Position` (DESIGN.md 2.4). */
export const POSITION_OFFSETS = Object.freeze({
  market: 8, owner: 40, yesAmount: 72, noAmount: 80, bump: 88,
});
/** Byte offsets of the launchpad's `BondingCurve` (INTEGRATION.md 1). */
export const BONDING_CURVE_OFFSETS = Object.freeze({
  mint: 8, creator: 40, realSolReserves: 72, realTokenReserves: 80, complete: 88,
  migrated: 89, pool: 90, createdAt: 122, completedAt: 130, migratedAt: 138, bump: 146,
  vaultBump: 147, vaultReserve: 148, reserved: 156,
});
/** Byte offsets of the launchpad's `Config` (INTEGRATION.md 1). */
export const LAUNCHPAD_CONFIG_OFFSETS = Object.freeze({
  admin: 8, pendingAdmin: 40, feeRecipient: 72, raydiumAmmConfig: 104, feeBps: 136,
  migrationFee: 138, paused: 146, bump: 147, feeVaultBump: 148, pausedAt: 149,
  resumeAt: 157, pendingFeeRecipient: 165, guardian: 197, graduationHoldUntil: 229,
  fallbackAmmConfig: 237, reserved: 269,
});

/** Account discriminators, sha256("account:<Name>")[..8], as hex. */
export const ACCOUNT_DISCRIMINATORS = Object.freeze({
  market: 'dbbed53700e3c69a',
  position: 'aabc8fe47a40f7d0',
  bondingCurve: '17b7f83760d8ac60',
  launchpadConfig: '9b0caae01efacc82',
});
/** Instruction discriminators, sha256("global:<name>")[..8], as hex. */
export const INSTRUCTION_DISCRIMINATORS = Object.freeze({
  bet: '5ecba67e14f3a952',
  observe: 'cc4eb273c293414a',
  settle: 'af2ab957908366d4',
  claim: '3ec6d6c1d59f6cd2',
  initialize: 'afaf6d1f0d989bed',
  createToken: '5434cce4188cea4b',
  buy: '66063d1201daebea',
  sell: '33e685a4017f83ad',
  migrate: '9beae792ec9ea21e',
});

// =======================================================================================
// 2. Small checked helpers
// =======================================================================================

const I64_MIN = -(1n << 63n);
const I64_MAX = (1n << 63n) - 1n;
const utf8Encoder = new TextEncoder();

function clusterTable(cluster: Cluster): ClusterAddresses {
  if (cluster !== 'default' && cluster !== 'devnet') {
    throw new RangeError(`unknown cluster ${String(cluster)}: use 'default' or 'devnet'`);
  }
  return CLUSTER_ADDRESSES[cluster];
}

/** A PublicKey from canonical base58 text or from a PublicKey (also of another copy of web3.js). */
function toKey(value: AddressLike, what: string): PublicKey {
  if (typeof value === 'string') {
    let key: PublicKey;
    try {
      key = new PublicKey(value);
    } catch {
      throw new RangeError(`${what} is not a valid address`);
    }
    if (key.toBase58() !== value) throw new RangeError(`${what} is not a canonical address`);
    return key;
  }
  if (value !== null && typeof value === 'object' && typeof value.toBytes === 'function') {
    const bytes = value.toBytes();
    if (bytes instanceof Uint8Array && bytes.length === 32) return new PublicKey(bytes);
  }
  throw new RangeError(`${what} must be an address`);
}

function knownKey(base58: string): PublicKey {
  return new PublicKey(base58);
}

function checkU64(value: bigint, what: string): bigint {
  if (typeof value !== 'bigint' || value < 0n || value > U64_MAX) {
    throw new RangeError(`${what} must be a bigint from 0 to 2^64 - 1`);
  }
  return value;
}

function checkI64(value: bigint, what: string): bigint {
  if (typeof value !== 'bigint' || value < I64_MIN || value > I64_MAX) {
    throw new RangeError(`${what} must be a bigint that fits in an i64`);
  }
  return value;
}

function checkInt(value: number, min: number, max: number, what: string): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > max) {
    throw new RangeError(`${what} must be a whole number from ${min} to ${max}`);
  }
  return value;
}

function hexToBytes(hex: string): Uint8Array {
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
  return out;
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

function concatBytes(parts: readonly Uint8Array[]): Uint8Array {
  let length = 0;
  for (const p of parts) length += p.length;
  const out = new Uint8Array(length);
  let offset = 0;
  for (const p of parts) {
    out.set(p, offset);
    offset += p.length;
  }
  return out;
}

function u16le(value: number): Uint8Array {
  checkInt(value, 0, 0xffff, 'u16');
  return Uint8Array.of(value & 0xff, value >>> 8);
}

function u32le(value: number): Uint8Array {
  checkInt(value, 0, 0xffff_ffff, 'u32');
  return Uint8Array.of(value & 0xff, (value >>> 8) & 0xff, (value >>> 16) & 0xff, value >>> 24);
}

function u64le(value: bigint): Uint8Array {
  checkU64(value, 'u64');
  const out = new Uint8Array(8);
  let v = value;
  for (let i = 0; i < 8; i++) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

function byteAt(data: Uint8Array, offset: number): number {
  const value = data[offset];
  if (value === undefined) throw new RangeError(`read past the end of the data at byte ${offset}`);
  return value;
}

function readU16(data: Uint8Array, offset: number): number {
  return byteAt(data, offset) | (byteAt(data, offset + 1) << 8);
}

function readU32(data: Uint8Array, offset: number): number {
  return (
    (byteAt(data, offset) |
      (byteAt(data, offset + 1) << 8) |
      (byteAt(data, offset + 2) << 16)) +
    byteAt(data, offset + 3) * 0x100_0000
  );
}

function readU64(data: Uint8Array, offset: number): bigint {
  let value = 0n;
  for (let i = 7; i >= 0; i--) value = (value << 8n) | BigInt(byteAt(data, offset + i));
  return value;
}

function readI64(data: Uint8Array, offset: number): bigint {
  const value = readU64(data, offset);
  return value > I64_MAX ? value - (1n << 64n) : value;
}

function readKey(data: Uint8Array, offset: number): PublicKey {
  if (offset + 32 > data.length) throw new RangeError(`read past the end of the data at byte ${offset}`);
  return new PublicKey(data.slice(offset, offset + 32));
}

/** A borsh bool: 0 or 1; anything else is refused, as Anchor refuses it. */
function readBool(data: Uint8Array, offset: number, what: string): boolean {
  const value = byteAt(data, offset);
  if (value > 1) throw new RangeError(`${what} holds ${value}, not a bool`);
  return value === 1;
}

/** The 0/1 marks of a Market; anything else is refused. */
function readFlag(data: Uint8Array, offset: number, what: string): boolean {
  return readBool(data, offset, what);
}

function checkAccountData(data: Uint8Array, size: number, discriminatorHex: string, what: string): void {
  if (!(data instanceof Uint8Array)) throw new RangeError(`${what}: data must be a Uint8Array`);
  if (data.length !== size) throw new RangeError(`${what}: data is ${data.length} bytes, expected ${size}`);
  if (!sameBytes(data.subarray(0, 8), hexToBytes(discriminatorHex))) {
    throw new RangeError(`${what}: wrong discriminator`);
  }
}

/**
 * True when every UTF-16 surrogate in `text` is half of a pair. A lone half (an emoji cut in
 * two by a length limit, for example) has no UTF-8 form: TextEncoder would silently write
 * U+FFFD in its place, so the chain would hold other text than the one typed.
 */
function isWellFormed(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c >= 0xd800 && c <= 0xdbff) {
      const next = text.charCodeAt(i + 1);
      if (!(next >= 0xdc00 && next <= 0xdfff)) return false;
      i += 1;
    } else if (c >= 0xdc00 && c <= 0xdfff) {
      return false;
    }
  }
  return true;
}

/** UTF-8 bytes of well-formed text; text with a broken character is refused, never repaired. */
function utf8(text: string, what = 'the text'): Uint8Array {
  if (!isWellFormed(text)) throw new RangeError(`${what} contains a broken character (half of an emoji or other symbol)`);
  return utf8Encoder.encode(text);
}

/** A borsh string: u32 length in bytes, then the UTF-8 bytes. */
function borshString(text: string, minBytes: number, maxBytes: number, what: string): Uint8Array {
  if (typeof text !== 'string') throw new RangeError(`${what} must be text`);
  const bytes = utf8(text, what);
  if (bytes.length < minBytes || bytes.length > maxBytes) {
    throw new RangeError(`${what} must be ${minBytes} to ${maxBytes} bytes of UTF-8, not ${bytes.length}`);
  }
  return concatBytes([u32le(bytes.length), bytes]);
}

function findPda(seeds: readonly Uint8Array[], programId: PublicKey): { address: PublicKey; bump: number } {
  const [address, bump] = PublicKey.findProgramAddressSync([...seeds], programId);
  return { address, bump };
}

// =======================================================================================
// 3. Addresses of both programs (DESIGN.md 2.4; launchpad INTEGRATION.md 1)
// =======================================================================================

export function graduationMarketsProgramId(cluster: Cluster): PublicKey {
  return knownKey(clusterTable(cluster).graduationMarkets);
}

export function launchpadProgramId(cluster: Cluster): PublicKey {
  return knownKey(clusterTable(cluster).launchpad);
}

/** The launchpad's `Config`: the address pinned in this program (DESIGN.md 2.3). */
export function launchpadConfigAddress(cluster: Cluster): PublicKey {
  return knownKey(clusterTable(cluster).launchpadConfig);
}

export function launchpadFeeVaultAddress(cluster: Cluster): PublicKey {
  return findPda([utf8(SEEDS.feeVault)], launchpadProgramId(cluster)).address;
}

export function launchpadEventAuthorityAddress(cluster: Cluster): PublicKey {
  return findPda([utf8(SEEDS.eventAuthority)], launchpadProgramId(cluster)).address;
}

/** The launchpad's ProgramData account (its `initialize` takes it). */
export function launchpadProgramDataAddress(cluster: Cluster): PublicKey {
  return findPda([launchpadProgramId(cluster).toBytes()], knownKey(WELL_KNOWN.bpfLoaderUpgradeable)).address;
}

/** The token's `BondingCurve`: ["bonding_curve", mint] under the launchpad. */
export function findBondingCurveAddress(cluster: Cluster, mint: AddressLike): { address: PublicKey; bump: number } {
  return findPda([utf8(SEEDS.bondingCurve), toKey(mint, 'mint').toBytes()], launchpadProgramId(cluster));
}

export function bondingCurveAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return findBondingCurveAddress(cluster, mint).address;
}

/** The token's SOL vault: ["curve_vault", mint] under the launchpad. */
export function curveVaultAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return findPda([utf8(SEEDS.curveVault), toKey(mint, 'mint').toBytes()], launchpadProgramId(cluster)).address;
}

/** The curve's token vault: the associated token account of the curve vault. */
export function tokenVaultAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return associatedTokenAddress(curveVaultAddress(cluster, mint), mint);
}

/** The address of the token's Raydium pool: ["pool_state", mint] under the launchpad. */
export function poolStateAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return findPda([utf8(SEEDS.poolState), toKey(mint, 'mint').toBytes()], launchpadProgramId(cluster)).address;
}

/** The wrapped-SOL account that exists only while `migrate` runs. */
export function vaultWsolAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return findPda([utf8(SEEDS.vaultWsol), toKey(mint, 'mint').toBytes()], launchpadProgramId(cluster)).address;
}

/** The token's Metaplex metadata account (the same on every cluster). */
export function metadataAddress(mint: AddressLike): PublicKey {
  const metaplex = knownKey(WELL_KNOWN.metaplexProgram);
  return findPda([utf8(SEEDS.metadata), metaplex.toBytes(), toKey(mint, 'mint').toBytes()], metaplex).address;
}

/** The associated token account of `owner` for `mint` (SPL Token). */
export function associatedTokenAddress(owner: AddressLike, mint: AddressLike): PublicKey {
  return findPda(
    [toKey(owner, 'owner').toBytes(), knownKey(WELL_KNOWN.tokenProgram).toBytes(), toKey(mint, 'mint').toBytes()],
    knownKey(WELL_KNOWN.associatedTokenProgram),
  ).address;
}

export function raydiumProgramId(cluster: Cluster): PublicKey {
  return knownKey(clusterTable(cluster).raydiumCpmm);
}

/** Raydium's vault and LP-mint authority (the same for every pool of a Raydium program). */
export function raydiumAuthorityAddress(cluster: Cluster): PublicKey {
  return findPda([utf8(SEEDS.raydiumAuthority)], raydiumProgramId(cluster)).address;
}

/** Raydium fee tier `index`: ["amm_config", index as u16 big-endian] under Raydium. */
export function raydiumAmmConfigAddress(cluster: Cluster, index: number): PublicKey {
  checkInt(index, 0, 0xffff, 'fee tier index');
  return findPda([utf8(SEEDS.raydiumAmmConfig), Uint8Array.of(index >>> 8, index & 0xff)], raydiumProgramId(cluster)).address;
}

export interface RaydiumPoolAddresses {
  readonly poolState: PublicKey;
  readonly authority: PublicKey;
  readonly lpMint: PublicKey;
  readonly poolTokenVault: PublicKey;
  readonly poolWsolVault: PublicKey;
  readonly observation: PublicKey;
  /** The curve vault's LP token account, which `migrate` burns and closes. */
  readonly vaultLp: PublicKey;
}

/** Every Raydium address `migrate` uses for this token. */
export function raydiumPoolAddresses(cluster: Cluster, mint: AddressLike): RaydiumPoolAddresses {
  const mintKey = toKey(mint, 'mint');
  const raydium = raydiumProgramId(cluster);
  const poolState = poolStateAddress(cluster, mintKey);
  const lpMint = findPda([utf8(SEEDS.raydiumLpMint), poolState.toBytes()], raydium).address;
  const vault = (m: PublicKey) => findPda([utf8(SEEDS.raydiumPoolVault), poolState.toBytes(), m.toBytes()], raydium).address;
  return {
    poolState,
    authority: raydiumAuthorityAddress(cluster),
    lpMint,
    poolTokenVault: vault(mintKey),
    poolWsolVault: vault(knownKey(WELL_KNOWN.wsolMint)),
    observation: findPda([utf8(SEEDS.raydiumObservation), poolState.toBytes()], raydium).address,
    vaultLp: associatedTokenAddress(curveVaultAddress(cluster, mintKey), lpMint),
  };
}

/** The token's market: ["market", mint] under this program. */
export function findMarketAddress(cluster: Cluster, mint: AddressLike): { address: PublicKey; bump: number } {
  return findPda([utf8(SEEDS.market), toKey(mint, 'mint').toBytes()], graduationMarketsProgramId(cluster));
}

export function marketAddress(cluster: Cluster, mint: AddressLike): PublicKey {
  return findMarketAddress(cluster, mint).address;
}

/** A bettor's position: ["position", market, bettor] under this program. */
export function findPositionAddress(cluster: Cluster, market: AddressLike, bettor: AddressLike): { address: PublicKey; bump: number } {
  return findPda(
    [utf8(SEEDS.position), toKey(market, 'market').toBytes(), toKey(bettor, 'bettor').toBytes()],
    graduationMarketsProgramId(cluster),
  );
}

export function positionAddress(cluster: Cluster, market: AddressLike, bettor: AddressLike): PublicKey {
  return findPositionAddress(cluster, market, bettor).address;
}

/** The position of `bettor` in the market of `mint`. */
export function positionAddressForMint(cluster: Cluster, mint: AddressLike, bettor: AddressLike): PublicKey {
  return positionAddress(cluster, marketAddress(cluster, mint), bettor);
}

// =======================================================================================
// 4. Decoders. Each checks the exact size and the discriminator and refuses any value the
//    program never writes. The caller checks the account's owner (the launchpad for the
//    curve and its Config, this program for a market or a position).
// =======================================================================================

export interface BondingCurve {
  readonly mint: PublicKey;
  readonly creator: PublicKey;
  readonly realSolReserves: bigint;
  readonly realTokenReserves: bigint;
  readonly complete: boolean;
  readonly migrated: boolean;
  readonly pool: PublicKey;
  readonly createdAt: bigint;
  readonly completedAt: bigint;
  readonly migratedAt: bigint;
  readonly bump: number;
  readonly vaultBump: number;
  readonly vaultReserve: bigint;
}

export function decodeBondingCurve(data: Uint8Array): BondingCurve {
  checkAccountData(data, BONDING_CURVE_SIZE, ACCOUNT_DISCRIMINATORS.bondingCurve, 'BondingCurve');
  const o = BONDING_CURVE_OFFSETS;
  return {
    mint: readKey(data, o.mint),
    creator: readKey(data, o.creator),
    realSolReserves: readU64(data, o.realSolReserves),
    realTokenReserves: readU64(data, o.realTokenReserves),
    complete: readBool(data, o.complete, 'BondingCurve.complete'),
    migrated: readBool(data, o.migrated, 'BondingCurve.migrated'),
    pool: readKey(data, o.pool),
    createdAt: readI64(data, o.createdAt),
    completedAt: readI64(data, o.completedAt),
    migratedAt: readI64(data, o.migratedAt),
    bump: byteAt(data, o.bump),
    vaultBump: byteAt(data, o.vaultBump),
    vaultReserve: readU64(data, o.vaultReserve),
  };
}

export interface LaunchpadConfig {
  readonly admin: PublicKey;
  readonly pendingAdmin: PublicKey;
  readonly feeRecipient: PublicKey;
  readonly raydiumAmmConfig: PublicKey;
  readonly feeBps: number;
  readonly migrationFee: bigint;
  readonly paused: boolean;
  readonly bump: number;
  readonly feeVaultBump: number;
  readonly pausedAt: bigint;
  readonly resumeAt: bigint;
  readonly pendingFeeRecipient: PublicKey;
  readonly guardian: PublicKey;
  readonly graduationHoldUntil: bigint;
  readonly fallbackAmmConfig: PublicKey;
}

export function decodeLaunchpadConfig(data: Uint8Array): LaunchpadConfig {
  checkAccountData(data, LAUNCHPAD_CONFIG_SIZE, ACCOUNT_DISCRIMINATORS.launchpadConfig, 'launchpad Config');
  const o = LAUNCHPAD_CONFIG_OFFSETS;
  return {
    admin: readKey(data, o.admin),
    pendingAdmin: readKey(data, o.pendingAdmin),
    feeRecipient: readKey(data, o.feeRecipient),
    raydiumAmmConfig: readKey(data, o.raydiumAmmConfig),
    feeBps: readU16(data, o.feeBps),
    migrationFee: readU64(data, o.migrationFee),
    paused: readBool(data, o.paused, 'Config.paused'),
    bump: byteAt(data, o.bump),
    feeVaultBump: byteAt(data, o.feeVaultBump),
    pausedAt: readI64(data, o.pausedAt),
    resumeAt: readI64(data, o.resumeAt),
    pendingFeeRecipient: readKey(data, o.pendingFeeRecipient),
    guardian: readKey(data, o.guardian),
    graduationHoldUntil: readI64(data, o.graduationHoldUntil),
    fallbackAmmConfig: readKey(data, o.fallbackAmmConfig),
  };
}

export interface Market {
  readonly mint: PublicKey;
  readonly createdAt: bigint;
  readonly yesPool: bigint;
  readonly noPool: bigint;
  readonly paidOut: bigint;
  readonly settledAt: bigint;
  readonly state: MarketState;
  readonly bump: number;
  readonly halfSoldSeen: boolean;
  readonly haltSeen: boolean;
}

export function decodeMarket(data: Uint8Array): Market {
  checkAccountData(data, MARKET_SIZE, ACCOUNT_DISCRIMINATORS.market, 'Market');
  const o = MARKET_OFFSETS;
  const state = byteAt(data, o.state);
  if (state > 4) throw new RangeError(`Market.state holds ${state}`);
  for (let i = o.reserved; i < MARKET_SIZE; i++) {
    if (byteAt(data, i) !== 0) throw new RangeError('Market.reserved is not zero');
  }
  return {
    mint: readKey(data, o.mint),
    createdAt: readI64(data, o.createdAt),
    yesPool: readU64(data, o.yesPool),
    noPool: readU64(data, o.noPool),
    paidOut: readU64(data, o.paidOut),
    settledAt: readI64(data, o.settledAt),
    state: state as MarketState,
    bump: byteAt(data, o.bump),
    halfSoldSeen: readFlag(data, o.halfSoldSeen, 'Market.half_sold_seen'),
    haltSeen: readFlag(data, o.haltSeen, 'Market.halt_seen'),
  };
}

export interface Position {
  readonly market: PublicKey;
  readonly owner: PublicKey;
  readonly yesAmount: bigint;
  readonly noAmount: bigint;
  readonly bump: number;
}

export function decodePosition(data: Uint8Array): Position {
  checkAccountData(data, POSITION_SIZE, ACCOUNT_DISCRIMINATORS.position, 'Position');
  const o = POSITION_OFFSETS;
  return {
    market: readKey(data, o.market),
    owner: readKey(data, o.owner),
    yesAmount: readU64(data, o.yesAmount),
    noAmount: readU64(data, o.noAmount),
    bump: byteAt(data, o.bump),
  };
}

export interface TokenMetadata {
  readonly updateAuthority: PublicKey;
  readonly mint: PublicKey;
  /** Trailing NUL padding removed. Names are not unique: show the mint's address too. */
  readonly name: string;
  readonly symbol: string;
  readonly uri: string;
}

/**
 * The leading part of a Metaplex metadata account: key byte 4 (MetadataV1), update
 * authority, mint, then name, symbol and link as borsh strings, which Metaplex pads with
 * NUL bytes to 32, 10 and 200 bytes. Invalid UTF-8 is refused.
 */
export function decodeTokenMetadata(data: Uint8Array): TokenMetadata {
  if (!(data instanceof Uint8Array)) throw new RangeError('metadata: data must be a Uint8Array');
  if (byteAt(data, 0) !== 4) throw new RangeError('metadata: not a MetadataV1 account');
  const decoder = new TextDecoder('utf-8', { fatal: true });
  let offset = 65;
  const text = (maxBytes: number, what: string): string => {
    const length = readU32(data, offset);
    if (length > maxBytes) throw new RangeError(`metadata: ${what} is ${length} bytes, more than ${maxBytes}`);
    if (offset + 4 + length > data.length) throw new RangeError(`metadata: ${what} runs past the end`);
    const bytes = data.subarray(offset + 4, offset + 4 + length);
    offset += 4 + length;
    let decoded: string;
    try {
      decoded = decoder.decode(bytes);
    } catch {
      throw new RangeError(`metadata: ${what} is not valid UTF-8`);
    }
    return decoded.replace(/\0+$/, '');
  };
  const updateAuthority = readKey(data, 1);
  const mint = readKey(data, 33);
  const name = text(MAX_NAME_BYTES, 'name');
  const symbol = text(MAX_SYMBOL_BYTES, 'symbol');
  const uri = text(MAX_URI_BYTES, 'uri');
  return { updateAuthority, mint, name, symbol, uri };
}

// =======================================================================================
// 5. The curve: a line-by-line port of the launchpad's programs/dumfun/src/curve.rs
// =======================================================================================

export type CurveErrorKind =
  | 'Overflow'
  | 'FeeTooHigh'
  | 'ZeroAmount'
  | 'AmountTooSmall'
  | 'CurveComplete'
  | 'InsufficientReserves'
  | 'InvalidState';

/** The launchpad's error code for each curve error (its errors.rs). */
export const CURVE_ERROR_CODES: Readonly<Record<CurveErrorKind, number>> = Object.freeze({
  Overflow: 6017,
  FeeTooHigh: 6004,
  ZeroAmount: 6010,
  AmountTooSmall: 6011,
  CurveComplete: 6013,
  InsufficientReserves: 6016,
  InvalidState: 6018,
});

/** A refusal of the curve arithmetic: the launchpad refuses the same trade with `code`. */
export class CurveError extends Error {
  readonly kind: CurveErrorKind;
  readonly code: number;
  constructor(kind: CurveErrorKind) {
    super(`curve: ${kind}`);
    this.name = 'CurveError';
    this.kind = kind;
    this.code = CURVE_ERROR_CODES[kind];
  }
}

/** The two stored reserves of a curve. */
export interface Reserves {
  /** Lamports held for the curve (never includes rent or fees). */
  readonly realSol: bigint;
  /** Token base units still for sale on the curve. */
  readonly realToken: bigint;
}

export interface BuyQuote {
  /** Token base units the buyer receives. */
  readonly tokensOut: bigint;
  /** Lamports that go into the curve. */
  readonly solToCurve: bigint;
  /** Lamports of launchpad fee, charged on top of `solToCurve`. */
  readonly fee: bigint;
  /** True when this purchase takes the last curve tokens. */
  readonly completes: boolean;
  readonly reservesAfter: Reserves;
}

export interface SellQuote {
  /** Lamports that leave the curve (seller's payout plus fee). */
  readonly solFromCurve: bigint;
  /** Lamports of launchpad fee, taken out of `solFromCurve`. */
  readonly fee: bigint;
  /** Lamports the seller receives. */
  readonly solToSeller: bigint;
  readonly reservesAfter: Reserves;
}

/** Reserves of a freshly created curve. */
export function initialReserves(): Reserves {
  return { realSol: 0n, realToken: CURVE_SUPPLY };
}

/** The reserves stored in a decoded curve. */
export function reservesOf(curve: BondingCurve): Reserves {
  return { realSol: curve.realSolReserves, realToken: curve.realTokenReserves };
}

/** Everything a buyer pays: `solToCurve + fee`. */
export function totalCost(quote: BuyQuote): bigint {
  return toU64(quote.solToCurve + quote.fee);
}

function checkReserves(reserves: Reserves): Reserves {
  if (reserves === null || typeof reserves !== 'object') throw new RangeError('reserves must be an object');
  return { realSol: checkU64(reserves.realSol, 'realSol'), realToken: checkU64(reserves.realToken, 'realToken') };
}

function checkFeeBpsInput(feeBps: number): bigint {
  return BigInt(checkInt(feeBps, 0, 0xffff, 'feeBps'));
}

// u64 semantics of the Rust: a result above 2^64 - 1, or below 0, is Overflow.
function toU64(value: bigint): bigint {
  if (value < 0n || value > U64_MAX) throw new CurveError('Overflow');
  return value;
}

function checkedAdd(a: bigint, b: bigint): bigint {
  return toU64(a + b);
}

function checkedSub(a: bigint, b: bigint): bigint {
  return toU64(a - b);
}

/** floor(a * b / d). `a * b` cannot overflow a u128. */
function mulDivFloor(a: bigint, b: bigint, d: bigint): bigint {
  if (d === 0n) throw new CurveError('InvalidState');
  return (a * b) / d;
}

/** ceil(a * b / d). */
function mulDivCeil(a: bigint, b: bigint, d: bigint): bigint {
  if (d === 0n) throw new CurveError('InvalidState');
  const n = a * b;
  const q = n / d;
  return n % d === 0n ? q : q + 1n;
}

function checkFee(feeBps: bigint): void {
  if (feeBps > BigInt(MAX_FEE_BPS)) throw new CurveError('FeeTooHigh');
}

/** Virtual reserves `[virtualSol, virtualToken]` for the given real reserves. */
export function virtualReserves(reserves: Reserves): [bigint, bigint] {
  const r = checkReserves(reserves);
  if (r.realToken > CURVE_SUPPLY) throw new CurveError('InvalidState');
  const virtualSol = checkedAdd(r.realSol, VIRTUAL_SOL_OFFSET);
  const virtualToken = checkedAdd(r.realToken, VIRTUAL_TOKEN_OFFSET);
  return [virtualSol, virtualToken];
}

/**
 * Price a purchase. `solIn` is the buyer's whole budget in lamports, fee included. The fee
 * is `feeBps` of what the buyer pays, rounded up; the rest goes into the curve. A budget
 * that would buy more than is left buys exactly what is left, at its exact price (rounded
 * up) plus the fee on that price, and the quote `completes`.
 */
export function quoteBuy(reserves: Reserves, solIn: bigint, feeBps: number): BuyQuote {
  const r = checkReserves(reserves);
  checkU64(solIn, 'solIn');
  const fee_bps = checkFeeBpsInput(feeBps);
  const [virtualSol, virtualToken] = virtualReserves(r);
  checkFee(fee_bps);
  if (r.realToken === 0n) throw new CurveError('CurveComplete');
  if (solIn === 0n) throw new CurveError('ZeroAmount');

  const feeBudget = toU64(mulDivCeil(solIn, fee_bps, BPS_DENOMINATOR));
  const netBudget = checkedSub(solIn, feeBudget);
  if (netBudget === 0n) throw new CurveError('AmountTooSmall');

  const uncapped = mulDivFloor(netBudget, virtualToken, virtualSol + netBudget);

  let tokensOut: bigint;
  let solToCurve: bigint;
  let fee: bigint;
  let completes: boolean;
  if (uncapped >= r.realToken) {
    tokensOut = r.realToken;
    const virtualTokenAfter = checkedSub(virtualToken, tokensOut);
    const cost = toU64(mulDivCeil(tokensOut, virtualSol, virtualTokenAfter));
    if (cost === 0n || cost > netBudget) throw new CurveError('InvalidState');
    const feeOnCost = toU64(mulDivCeil(cost, fee_bps, BPS_DENOMINATOR - fee_bps));
    fee = feeOnCost < feeBudget ? feeOnCost : feeBudget;
    solToCurve = cost;
    completes = true;
  } else {
    tokensOut = toU64(uncapped);
    if (tokensOut === 0n) throw new CurveError('AmountTooSmall');
    solToCurve = netBudget;
    fee = feeBudget;
    completes = false;
  }

  const reservesAfter: Reserves = {
    realSol: checkedAdd(r.realSol, solToCurve),
    realToken: checkedSub(r.realToken, tokensOut),
  };

  const total = checkedAdd(solToCurve, fee);
  if (total > solIn) throw new CurveError('InvalidState');
  const [virtualSolAfter, virtualTokenAfter] = virtualReserves(reservesAfter);
  if (virtualSolAfter * virtualTokenAfter < virtualSol * virtualToken) throw new CurveError('InvalidState');
  if (completes !== (reservesAfter.realToken === 0n)) throw new CurveError('InvalidState');

  return { tokensOut, solToCurve, fee, completes, reservesAfter };
}

/**
 * Price a sale of `tokensIn` token base units. The curve pays out `solFromCurve` (rounded
 * down); the fee is `feeBps` of that, rounded up; the seller receives the rest, which must
 * be at least one lamport. Whether the curve takes sales at all (a sold-out curve before
 * its seven days) is for the caller to check.
 */
export function quoteSell(reserves: Reserves, tokensIn: bigint, feeBps: number): SellQuote {
  const r = checkReserves(reserves);
  checkU64(tokensIn, 'tokensIn');
  const fee_bps = checkFeeBpsInput(feeBps);
  const [virtualSol, virtualToken] = virtualReserves(r);
  checkFee(fee_bps);
  if (tokensIn === 0n) throw new CurveError('ZeroAmount');

  const realTokenAfter = checkedAdd(r.realToken, tokensIn);
  if (realTokenAfter > CURVE_SUPPLY) throw new CurveError('InsufficientReserves');

  const solFromCurve = toU64(mulDivFloor(tokensIn, virtualSol, virtualToken + tokensIn));
  if (solFromCurve === 0n) throw new CurveError('AmountTooSmall');
  if (solFromCurve > r.realSol) throw new CurveError('InsufficientReserves');

  const fee = toU64(mulDivCeil(solFromCurve, fee_bps, BPS_DENOMINATOR));
  const solToSeller = checkedSub(solFromCurve, fee);
  if (solToSeller === 0n) throw new CurveError('AmountTooSmall');

  const reservesAfter: Reserves = {
    realSol: checkedSub(r.realSol, solFromCurve),
    realToken: realTokenAfter,
  };

  const [virtualSolAfter, virtualTokenAfter] = virtualReserves(reservesAfter);
  if (virtualSolAfter * virtualTokenAfter < virtualSol * virtualToken) throw new CurveError('InvalidState');

  return { solFromCurve, fee, solToSeller, reservesAfter };
}

export interface BuyRestQuote {
  /** Every token left on the curve. */
  readonly tokensOut: bigint;
  /** The launchpad's price of the rest: ceil(left x virtual SOL / (virtual tokens - left)). */
  readonly cost: bigint;
  /** The launchpad's fee on that price. */
  readonly fee: bigint;
  /** What the buyer pays: cost + fee. */
  readonly total: bigint;
  /** The `solIn` to send: total + 0.01 SOL (DESIGN.md 4.1). The buyer pays only `total`. */
  readonly budget: bigint;
}

/** "Buy what is left" (INTEGRATION.md 3, DESIGN.md 4.1): the price and the budget to send. */
export function quoteBuyRest(reserves: Reserves, feeBps: number): BuyRestQuote {
  const r = checkReserves(reserves);
  const fee_bps = checkFeeBpsInput(feeBps);
  const [virtualSol, virtualToken] = virtualReserves(r);
  checkFee(fee_bps);
  if (r.realToken === 0n) throw new CurveError('CurveComplete');
  const cost = toU64(mulDivCeil(r.realToken, virtualSol, checkedSub(virtualToken, r.realToken)));
  const fee = toU64(mulDivCeil(cost, fee_bps, BPS_DENOMINATOR - fee_bps));
  const total = checkedAdd(cost, fee);
  const budget = checkedAdd(total, BUY_REST_MARGIN);
  // The launchpad, given that budget, must sell exactly the rest at exactly that price.
  const q = quoteBuy(r, budget, feeBps);
  if (!q.completes || q.tokensOut !== r.realToken || q.solToCurve !== cost || q.fee !== fee) {
    throw new CurveError('InvalidState');
  }
  return { tokensOut: r.realToken, cost, fee, total, budget };
}

/**
 * A slippage limit (`min_tokens_out`, `min_sol_out`): the quoted amount minus the slippage
 * the user chose, in basis points (100 = 1%). The slippage is rounded down, so the limit
 * is never looser than the user asked for. More than 1,000 basis points (10%) is refused: a
 * looser limit is not a slippage choice but a decision, and a caller who has a reason for
 * it computes the number itself and passes it to the builder explicitly.
 */
export function minOut(quoted: bigint, slippageBps: number = DEFAULT_SLIPPAGE_BPS): bigint {
  checkU64(quoted, 'quoted amount');
  if (typeof slippageBps !== 'number' || !Number.isInteger(slippageBps) || slippageBps < 0 || slippageBps > MAX_SLIPPAGE_BPS) {
    throw new RangeError(`slippageBps must be a whole number from 0 to ${MAX_SLIPPAGE_BPS} (10%); pass a looser limit to the builder as an explicit number`);
  }
  const bps = BigInt(slippageBps);
  return quoted - (quoted * bps) / BPS_DENOMINATOR;
}

export interface ExitLoss {
  /** Price of the rest of the curve: the launchpad's formula for the last purchase. */
  readonly cost: bigint;
  /** What those tokens fetch at once in a pool of (S + cost) SOL and 206.9M tokens. */
  readonly back: bigint;
  /** cost - back. */
  readonly loss: bigint;
}

/**
 * DESIGN.md 2.10 for the curve as it is: what a buyer who forced YES now (bought every
 * token left) and sold straight into the new pool would lose, with every fee zero.
 */
export function exitLoss(reserves: Reserves): ExitLoss {
  const r = checkReserves(reserves);
  if (r.realToken > CURVE_SUPPLY) throw new CurveError('InvalidState');
  const left = r.realToken;
  const s = r.realSol;
  const cost = mulDivCeil(left, s + VIRTUAL_SOL_OFFSET, VIRTUAL_TOKEN_OFFSET);
  const back = ((s + cost) * left) / (POOL_SUPPLY + left);
  return { cost: toU64(cost), back: toU64(back), loss: toU64(cost - back) };
}

// =======================================================================================
// 6. The market, for display: the rules of DESIGN.md 2.5 to 2.9, in the program's order
// =======================================================================================

/** A refusal as the program gives it. */
export interface ProgramRefusal {
  readonly code: number;
  readonly name: string;
  /** What it means for a user (DESIGN.md 2.12). */
  readonly message: string;
}

/** This program's errors (DESIGN.md 2.12) and the Anchor errors a user can meet. */
export const GRADUATION_MARKETS_ERRORS: Readonly<Record<number, Readonly<{ name: string; message: string }>>> = Object.freeze({
  6000: { name: 'InvalidSide', message: 'choose YES or NO' },
  6001: { name: 'BetTooSmall', message: 'the smallest bet is 0.01 SOL' },
  6002: { name: 'InvalidCurve', message: "this is not the launchpad's account for this token" },
  6003: { name: 'InvalidConfig', message: "this is not the launchpad's settings account" },
  6004: { name: 'MarketNotOpen', message: 'the market is already settled' },
  6005: { name: 'BettingClosedTime', message: 'betting closed 6 hours after launch' },
  6006: { name: 'BettingClosedProgress', message: 'more than half of the curve has been sold: betting is closed' },
  6007: { name: 'BettingClosedSoldOut', message: 'the curve has sold out: betting is closed' },
  6008: { name: 'BettingClosedHalted', message: 'the launchpad was paused or on hold: betting is closed' },
  6009: { name: 'PoolFull', message: 'this side would go above 1 SOL; bet less' },
  6010: { name: 'WalletCapReached', message: 'one wallet can stake 0.25 SOL per side; bet less' },
  6011: { name: 'TooEarly', message: 'the result is not known yet' },
  6012: { name: 'NotSettled', message: 'the market is not settled yet' },
  6013: { name: 'NothingToMark', message: 'there is nothing new to record for this market' },
  6014: { name: 'Overflow', message: 'a number too large to compute with' },
  6015: { name: 'InvariantViolated', message: 'an internal safety check failed; nothing was changed' },
  // After a rent rise this comes from the position or, on a settled market, from the market
  // itself (review findings accounts:A-1, verifier-M-1). SOL sent to the position of a market
  // that is no longer open can never be recovered, so the message names no top-up.
  2005: { name: 'ConstraintRentExempt', message: 'the rent price has risen and this market or position holds less than its new minimum; nothing changed (send SOL to a position only while its market is open)' },
  2006: { name: 'ConstraintSeeds', message: 'a market or position address that does not belong to this token and wallet' },
  3007: { name: 'AccountOwnedByWrongProgram', message: 'there is no such market or position' },
  3010: { name: 'AccountNotSigner', message: "the claim was not signed by the position's owner" },
  3012: { name: 'AccountNotInitialized', message: 'there is no such market or position' },
});

function refusal(code: number): ProgramRefusal {
  const entry = GRADUATION_MARKETS_ERRORS[code];
  if (entry === undefined) throw new RangeError(`unknown error code ${code}`);
  return { code, name: entry.name, message: entry.message };
}

/** Halt evidence (DESIGN.md 2.5) for a token created at `createdAt`. */
export function showsHalt(config: LaunchpadConfig, createdAt: bigint): boolean {
  checkI64(createdAt, 'createdAt');
  return config.pausedAt >= createdAt || config.graduationHoldUntil > createdAt;
}

/** Whether the launchpad's trading is stopped at `now` (INTEGRATION.md 3). */
export function isLaunchpadPaused(config: LaunchpadConfig, now: bigint): boolean {
  checkI64(now, 'now');
  return config.paused ? now < config.pausedAt + MAX_PAUSE_SECONDS : now < config.resumeAt;
}

/** Whether a purchase that sells a curve out is refused at `now` (INTEGRATION.md 3). */
export function graduationsOnHold(config: LaunchpadConfig, now: bigint): boolean {
  checkI64(now, 'now');
  return now < config.graduationHoldUntil;
}

export interface MarketTimes {
  /** Bets are taken while the clock is before this. */
  readonly bettingClosesAt: bigint;
  /** A sell-out counts for YES only before this. */
  readonly deadline: bigint;
  /** From this moment a market without a sell-out in time can be settled. */
  readonly settleNoFrom: bigint;
}

/**
 * The limit of a token created at `createdAt`: a sell-out counts for YES only less than
 * this many seconds after the token's creation. It depends on nothing but the creation
 * time, which the launchpad never changes.
 */
export function outcomeSeconds(createdAt: bigint): bigint {
  checkI64(createdAt, 'createdAt');
  return createdAt < OLD_LIMIT_BEFORE ? OLD_OUTCOME_SECONDS : OUTCOME_SECONDS;
}

export function marketTimes(createdAt: bigint): MarketTimes {
  checkI64(createdAt, 'createdAt');
  const deadline = createdAt + outcomeSeconds(createdAt);
  return { bettingClosesAt: createdAt + BETTING_SECONDS, deadline, settleNoFrom: deadline + SETTLE_GRACE_SECONDS };
}

/** What the program reads to decide: the clock, the token's curve, the launchpad's settings, the market (null if nobody has bet). */
export interface MarketView {
  readonly market: Market | null;
  readonly curve: BondingCurve;
  readonly config: LaunchpadConfig;
  readonly now: bigint;
}

export type BettingClosedReason = 'settled' | 'inconsistent' | 'sold_out' | 'time' | 'half_sold' | 'halted';

export type BettingStatus =
  | { readonly open: true }
  | { readonly open: false; readonly reason: BettingClosedReason; readonly refusal: ProgramRefusal };

/**
 * Whether betting is open (DESIGN.md 2.8), and if not why, in the order the program checks.
 * A market and a curve of different mints are 'inconsistent' (the program would refuse
 * the curve: InvalidCurve).
 */
export function bettingStatus(view: MarketView): BettingStatus {
  const { market, curve, config, now } = view;
  checkI64(now, 'now');
  const closed = (reason: BettingClosedReason, code: number): BettingStatus => ({ open: false, reason, refusal: refusal(code) });
  if (market !== null && !market.mint.equals(curve.mint)) return closed('inconsistent', 6002);
  if (market !== null && market.state !== STATE_OPEN) return closed('settled', 6004);
  if (market !== null && market.createdAt !== curve.createdAt) return closed('inconsistent', 6015);
  if (curve.completedAt !== 0n) return closed('sold_out', 6007);
  if (now >= curve.createdAt + BETTING_SECONDS) return closed('time', 6005);
  if (curve.realTokenReserves < MIN_TOKENS_LEFT || (market !== null && market.halfSoldSeen)) return closed('half_sold', 6006);
  if (showsHalt(config, curve.createdAt) || (market !== null && market.haltSeen)) return closed('halted', 6008);
  return { open: true };
}

function sideOf(side: number): Side {
  if (side !== SIDE_YES && side !== SIDE_NO) throw new RangeError('side must be 1 (YES) or 2 (NO)');
  return side;
}

function stakeOn(position: Position | null, side: Side): bigint {
  if (position === null) return 0n;
  return side === SIDE_YES ? position.yesAmount : position.noAmount;
}

function poolOf(market: Market | null, side: Side): bigint {
  if (market === null) return 0n;
  return side === SIDE_YES ? market.yesPool : market.noPool;
}

export interface BetInput extends MarketView {
  /** The bettor's position in this market, or null when there is none. */
  readonly position: Position | null;
  readonly side: number;
  readonly amount: bigint;
}

/**
 * The refusal the program would give this bet now (the table of DESIGN.md 2.6, in its
 * order), or null when it would be accepted. It does not know the bettor's SOL balance:
 * a bettor who cannot pay is refused by the System program (custom error 1).
 */
export function checkBetRules(input: BetInput): ProgramRefusal | null {
  checkU64(input.amount, 'amount');
  if (input.side !== SIDE_YES && input.side !== SIDE_NO) return refusal(6000);
  const side: Side = input.side;
  if (input.amount < MIN_BET) return refusal(6001);
  const status = bettingStatus(input);
  if (!status.open) return status.refusal;
  if (poolOf(input.market, side) + input.amount > SIDE_CAP) return refusal(6009);
  if (stakeOn(input.position, side) + input.amount > WALLET_SIDE_CAP) return refusal(6010);
  return null;
}

export interface Room {
  /** The largest bet the caps allow for this wallet on this side now. */
  readonly room: bigint;
  /** What the side can still take: 1 SOL minus its pool. */
  readonly sideRoom: bigint;
  /** What this wallet can still stake on the side: 0.25 SOL minus its stake. */
  readonly walletRoom: bigint;
  /** No bet fits on this side any more ("YES side full"). */
  readonly sideFull: boolean;
  /** A bet of at least 0.01 SOL fits. */
  readonly canBet: boolean;
}

/** The room left for this wallet on `side` (caps of DESIGN.md 2.6). */
export function roomLeft(market: Market | null, position: Position | null, side: number): Room {
  const s = sideOf(side);
  const pool = poolOf(market, s);
  const stake = stakeOn(position, s);
  const sideRoom = pool >= SIDE_CAP ? 0n : SIDE_CAP - pool;
  const walletRoom = stake >= WALLET_SIDE_CAP ? 0n : WALLET_SIDE_CAP - stake;
  const room = sideRoom < walletRoom ? sideRoom : walletRoom;
  return { room, sideRoom, walletRoom, sideFull: sideRoom < MIN_BET, canBet: room >= MIN_BET };
}

/** What the money says: the YES pool's share of both pools, in basis points (rounded down); null until both sides have bets. */
export function yesShareBps(market: Market | null): bigint | null {
  if (market === null || market.yesPool === 0n || market.noPool === 0n) return null;
  return (market.yesPool * BPS_DENOMINATOR) / (market.yesPool + market.noPool);
}

export type PayoutErrorKind = 'Overflow' | 'NotSettled' | 'Inconsistent';

/** A refusal of the payout arithmetic (this program's payout.rs). */
export class PayoutError extends Error {
  readonly kind: PayoutErrorKind;
  constructor(kind: PayoutErrorKind) {
    super(`payout: ${kind}`);
    this.name = 'PayoutError';
    this.kind = kind;
  }
}

function payoutU64(value: bigint): bigint {
  if (value > U64_MAX) throw new PayoutError('Overflow');
  return value;
}

/** A winning stake's payout: the stake plus floor(stake x losing pool / winning pool). */
export function winnerPayout(stake: bigint, winningPool: bigint, losingPool: bigint): bigint {
  checkU64(stake, 'stake');
  checkU64(winningPool, 'winningPool');
  checkU64(losingPool, 'losingPool');
  if (stake > winningPool) throw new PayoutError('Inconsistent');
  if (stake === 0n) return 0n;
  const share = payoutU64((stake * losingPool) / winningPool);
  return payoutU64(stake + share);
}

/** What `claim` pays (DESIGN.md 2.6) to a position in a market that ended in `state`. */
export function claimAmount(state: number, yesAmount: bigint, noAmount: bigint, yesPool: bigint, noPool: bigint): bigint {
  checkU64(yesAmount, 'yesAmount');
  checkU64(noAmount, 'noAmount');
  checkU64(yesPool, 'yesPool');
  checkU64(noPool, 'noPool');
  if (yesAmount > yesPool || noAmount > noPool) throw new PayoutError('Inconsistent');
  switch (state) {
    case STATE_YES_WON:
      return winnerPayout(yesAmount, yesPool, noPool);
    case STATE_NO_WON:
      return winnerPayout(noAmount, noPool, yesPool);
    case STATE_CANCELLED_ONE_SIDED:
    case STATE_CANCELLED_HALTED:
      return payoutU64(yesAmount + noAmount);
    default:
      throw new PayoutError('NotSettled');
  }
}

/** What `claim` pays this position now; the market must be settled. */
export function claimAmountOf(market: Market, position: Position): bigint {
  return claimAmount(market.state, position.yesAmount, position.noAmount, market.yesPool, market.noPool);
}

/**
 * "0.1 SOL on YES pays about 0.16 SOL if YES wins": what the bettor's whole position would
 * be paid if `side` wins, with this bet of `amount` added (0 for the position as it is)
 * and no later bets. The final amount depends on the pools when betting closes.
 */
export function payoutIfWins(market: Market | null, position: Position | null, side: number, amount: bigint): bigint {
  const s = sideOf(side);
  checkU64(amount, 'amount');
  const yesPool = (market === null ? 0n : market.yesPool) + (s === SIDE_YES ? amount : 0n);
  const noPool = (market === null ? 0n : market.noPool) + (s === SIDE_NO ? amount : 0n);
  const yesAmount = stakeOn(position, SIDE_YES) + (s === SIDE_YES ? amount : 0n);
  const noAmount = stakeOn(position, SIDE_NO) + (s === SIDE_NO ? amount : 0n);
  return claimAmount(s === SIDE_YES ? STATE_YES_WON : STATE_NO_WON, payoutU64(yesAmount), payoutU64(noAmount), payoutU64(yesPool), payoutU64(noPool));
}

export type SettleOutcome =
  | { readonly accepted: true; readonly state: MarketState }
  | { readonly accepted: false; readonly refusal: ProgramRefusal };

/** What `settle` would do now (DESIGN.md 2.6, its table): the new state, or the refusal. */
export function settleOutcome(view: MarketView): SettleOutcome {
  const { market, curve, config, now } = view;
  checkI64(now, 'now');
  if (market === null) return { accepted: false, refusal: refusal(3012) };
  if (market.state !== STATE_OPEN) return { accepted: false, refusal: refusal(6004) };
  if (!market.mint.equals(curve.mint)) return { accepted: false, refusal: refusal(6002) };
  if (market.createdAt !== curve.createdAt) return { accepted: false, refusal: refusal(6015) };
  const times = marketTimes(market.createdAt);
  const graceOver = now >= times.settleNoFrom;
  const bettingOver = now >= times.bettingClosesAt || curve.completedAt !== 0n || market.halfSoldSeen || market.haltSeen;
  const oneSided = market.yesPool === 0n || market.noPool === 0n;
  const halted = market.haltSeen || showsHalt(config, market.createdAt);
  if (oneSided && bettingOver) return { accepted: true, state: STATE_CANCELLED_ONE_SIDED };
  if (curve.completedAt !== 0n && curve.completedAt < times.deadline) return { accepted: true, state: STATE_YES_WON };
  if (graceOver && halted) return { accepted: true, state: STATE_CANCELLED_HALTED };
  if (graceOver) return { accepted: true, state: STATE_NO_WON };
  return { accepted: false, refusal: refusal(6011) };
}

export type ObserveOutcome =
  | { readonly accepted: true; readonly halfSoldSeen: boolean; readonly haltSeen: boolean }
  | { readonly accepted: false; readonly refusal: ProgramRefusal };

/** What `observe` would do now (DESIGN.md 2.6): the marks afterwards, or the refusal. */
export function observeOutcome(view: MarketView): ObserveOutcome {
  const { market, curve, config } = view;
  if (market === null) return { accepted: false, refusal: refusal(3012) };
  if (market.state !== STATE_OPEN) return { accepted: false, refusal: refusal(6004) };
  if (!market.mint.equals(curve.mint)) return { accepted: false, refusal: refusal(6002) };
  if (market.createdAt !== curve.createdAt) return { accepted: false, refusal: refusal(6015) };
  const markHalf = !market.halfSoldSeen && curve.realTokenReserves < MIN_TOKENS_LEFT;
  const markHalt = !market.haltSeen && curve.completedAt === 0n && showsHalt(config, market.createdAt);
  if (!markHalf && !markHalt) return { accepted: false, refusal: refusal(6013) };
  return { accepted: true, halfSoldSeen: market.halfSoldSeen || markHalf, haltSeen: market.haltSeen || markHalt };
}

// =======================================================================================
// 7. SOL amounts as text, exactly
// =======================================================================================

const SOL_TEXT = /^(0|[1-9][0-9]*)(?:\.([0-9]{1,9}))?$/;

/**
 * Text to a whole number of lamports by exact decimal parsing: digits, optionally a dot and
 * one to nine decimals ("0.3", "1", "0.000000001"). Everything else is refused with an
 * Error: an empty text, spaces, signs, exponents, a leading or trailing dot, leading
 * zeros, a comma, more than nine decimals, non-ASCII digits, more than 2^64 - 1 lamports.
 * Never floating point.
 */
export function parseSolAmount(text: string): bigint {
  if (typeof text !== 'string') throw new RangeError('the amount must be text');
  if (text.length === 0 || text.length > 32) throw new RangeError('enter an amount of SOL like 0.25');
  const match = SOL_TEXT.exec(text);
  if (match === null) {
    throw new RangeError('enter an amount of SOL like 0.25: digits, at most 9 decimals, no spaces or signs');
  }
  const whole = match[1] ?? '';
  const fraction = (match[2] ?? '').padEnd(9, '0');
  const lamports = BigInt(whole) * 1_000_000_000n + BigInt(fraction);
  if (lamports > U64_MAX) throw new RangeError('the amount is too large');
  return lamports;
}

/** Lamports as exact SOL text, without trailing zeros: 250000000n -> "0.25". */
export function formatSol(lamports: bigint): string {
  checkU64(lamports, 'lamports');
  const whole = lamports / 1_000_000_000n;
  const fraction = (lamports % 1_000_000_000n).toString().padStart(9, '0').replace(/0+$/, '');
  return fraction === '' ? whole.toString() : `${whole}.${fraction}`;
}

// =======================================================================================
// 8. Instruction builders. Account lists exactly as DESIGN.md 2.6 and the launchpad's
//    INTEGRATION.md 2 give them (and as the sandbox kits build them).
// =======================================================================================

function meta(pubkey: PublicKey, isSigner: boolean, isWritable: boolean): AccountMeta {
  return { pubkey, isSigner, isWritable };
}

function instruction(programId: PublicKey, keys: AccountMeta[], data: Uint8Array): TransactionInstruction {
  return new TransactionInstruction({ programId, keys, data: Buffer.from(data) });
}

/** ComputeBudget SetComputeUnitLimit: from 100,000 (MIN_COMPUTE_UNIT_LIMIT) to 1,400,000 units. */
export function buildSetComputeUnitLimitInstruction(units: number): TransactionInstruction {
  checkInt(units, MIN_COMPUTE_UNIT_LIMIT, MAX_COMPUTE_UNIT_LIMIT, 'compute unit limit');
  return instruction(knownKey(WELL_KNOWN.computeBudgetProgram), [], concatBytes([Uint8Array.of(2), u32le(units)]));
}

/** ComputeBudget SetComputeUnitPrice, in micro-lamports per compute unit. */
export function buildSetComputeUnitPriceInstruction(microLamports: bigint): TransactionInstruction {
  return instruction(knownKey(WELL_KNOWN.computeBudgetProgram), [], concatBytes([Uint8Array.of(3), u64le(checkU64(microLamports, 'compute unit price'))]));
}

/** Associated Token CreateIdempotent: the owner's token account, created if missing. */
export function buildCreateTokenAccountIdempotentInstruction(params: {
  readonly payer: AddressLike;
  readonly owner: AddressLike;
  readonly mint: AddressLike;
}): TransactionInstruction {
  const payer = toKey(params.payer, 'payer');
  const owner = toKey(params.owner, 'owner');
  const mint = toKey(params.mint, 'mint');
  return instruction(
    knownKey(WELL_KNOWN.associatedTokenProgram),
    [
      meta(payer, true, true),
      meta(associatedTokenAddress(owner, mint), false, true),
      meta(owner, false, false),
      meta(mint, false, false),
      meta(knownKey(WELL_KNOWN.systemProgram), false, false),
      meta(knownKey(WELL_KNOWN.tokenProgram), false, false),
    ],
    Uint8Array.of(1),
  );
}

function launchpadIx(cluster: Cluster, discriminatorHex: string, args: Uint8Array, keys: AccountMeta[]): TransactionInstruction {
  const program = launchpadProgramId(cluster);
  // Every launchpad instruction ends with its event authority and the program itself.
  keys.push(meta(launchpadEventAuthorityAddress(cluster), false, false), meta(program, false, false));
  return instruction(program, keys, concatBytes([hexToBytes(discriminatorHex), args]));
}

/** The launchpad's `initialize(fee_bps, migration_fee)`, signed by its upgrade authority. */
export function buildInitializeInstruction(params: {
  readonly cluster: Cluster;
  readonly authority: AddressLike;
  readonly ammConfig: AddressLike;
  readonly feeBps: number;
  readonly migrationFee: bigint;
}): TransactionInstruction {
  const c = params.cluster;
  const args = concatBytes([u16le(checkInt(params.feeBps, 0, 0xffff, 'feeBps')), u64le(checkU64(params.migrationFee, 'migrationFee'))]);
  return launchpadIx(c, INSTRUCTION_DISCRIMINATORS.initialize, args, [
    meta(toKey(params.authority, 'authority'), true, true),
    meta(launchpadConfigAddress(c), false, true),
    meta(launchpadFeeVaultAddress(c), false, true),
    meta(toKey(params.ammConfig, 'ammConfig'), false, false),
    meta(launchpadProgramId(c), false, false),
    meta(launchpadProgramDataAddress(c), false, false),
    meta(knownKey(WELL_KNOWN.systemProgram), false, false),
  ]);
}

/**
 * The launchpad's `create_token(name, symbol, uri)`. Signed by the creator and by `mint`,
 * a fresh keypair. Name 1 to 32 bytes, symbol 1 to 10 bytes, link 0 to 200 bytes (UTF-8),
 * as the launchpad requires.
 */
export function buildCreateTokenInstruction(params: {
  readonly cluster: Cluster;
  readonly creator: AddressLike;
  readonly mint: AddressLike;
  readonly name: string;
  readonly symbol: string;
  readonly uri: string;
}): TransactionInstruction {
  const c = params.cluster;
  const mint = toKey(params.mint, 'mint');
  const args = concatBytes([
    borshString(params.name, 1, MAX_NAME_BYTES, 'name'),
    borshString(params.symbol, 1, MAX_SYMBOL_BYTES, 'symbol'),
    borshString(params.uri, 0, MAX_URI_BYTES, 'uri'),
  ]);
  return launchpadIx(c, INSTRUCTION_DISCRIMINATORS.createToken, args, [
    meta(toKey(params.creator, 'creator'), true, true),
    meta(launchpadConfigAddress(c), false, false),
    meta(mint, true, true),
    meta(bondingCurveAddress(c, mint), false, true),
    meta(curveVaultAddress(c, mint), false, true),
    meta(tokenVaultAddress(c, mint), false, true),
    meta(metadataAddress(mint), false, true),
    meta(knownKey(WELL_KNOWN.metaplexProgram), false, false),
    meta(knownKey(WELL_KNOWN.tokenProgram), false, false),
    meta(knownKey(WELL_KNOWN.associatedTokenProgram), false, false),
    meta(knownKey(WELL_KNOWN.systemProgram), false, false),
    meta(knownKey(WELL_KNOWN.rentSysvar), false, false),
  ]);
}

function tradeKeys(c: Cluster, user: PublicKey, mint: PublicKey): AccountMeta[] {
  return [
    meta(user, true, true),
    meta(launchpadConfigAddress(c), false, false),
    meta(mint, false, false),
    meta(bondingCurveAddress(c, mint), false, true),
    meta(curveVaultAddress(c, mint), false, true),
    meta(tokenVaultAddress(c, mint), false, true),
    meta(associatedTokenAddress(user, mint), false, true),
    meta(launchpadFeeVaultAddress(c), false, true),
    meta(knownKey(WELL_KNOWN.tokenProgram), false, false),
    meta(knownKey(WELL_KNOWN.systemProgram), false, false),
  ];
}

/**
 * A purchase: the buyer's token account created if missing, then the launchpad's
 * `buy(sol_in, min_tokens_out)`. `solIn` is the most the buyer can spend, fee included.
 * A limit of 0 is refused unless `allowNoLimit` is set: every purchase from the page sends
 * a real limit (`minOut` of a quote, at most 10% below it). Any other number is taken as
 * the caller's explicit choice; a limit looser than `minOut` gives is only for a caller
 * who knows why it needs one.
 */
export function buildBuyInstructions(params: {
  readonly cluster: Cluster;
  readonly buyer: AddressLike;
  readonly mint: AddressLike;
  readonly solIn: bigint;
  readonly minTokensOut: bigint;
  readonly allowNoLimit?: boolean;
}): TransactionInstruction[] {
  const buyer = toKey(params.buyer, 'buyer');
  const mint = toKey(params.mint, 'mint');
  checkU64(params.solIn, 'solIn');
  checkU64(params.minTokensOut, 'minTokensOut');
  if (params.solIn === 0n) throw new RangeError('solIn must be more than 0');
  if (params.minTokensOut === 0n && params.allowNoLimit !== true) {
    throw new RangeError('minTokensOut is 0: send a real slippage limit');
  }
  const args = concatBytes([u64le(params.solIn), u64le(params.minTokensOut)]);
  return [
    buildCreateTokenAccountIdempotentInstruction({ payer: buyer, owner: buyer, mint }),
    launchpadIx(params.cluster, INSTRUCTION_DISCRIMINATORS.buy, args, tradeKeys(params.cluster, buyer, mint)),
  ];
}

/**
 * A sale from the seller's associated token account: the launchpad's
 * `sell(tokens_in, min_sol_out)`. As for a purchase, a limit of 0 needs `allowNoLimit`, and
 * any other number is the caller's explicit choice (`minOut` gives at most 10% slippage).
 */
export function buildSellInstruction(params: {
  readonly cluster: Cluster;
  readonly seller: AddressLike;
  readonly mint: AddressLike;
  readonly tokensIn: bigint;
  readonly minSolOut: bigint;
  readonly allowNoLimit?: boolean;
}): TransactionInstruction {
  const seller = toKey(params.seller, 'seller');
  const mint = toKey(params.mint, 'mint');
  checkU64(params.tokensIn, 'tokensIn');
  checkU64(params.minSolOut, 'minSolOut');
  if (params.tokensIn === 0n) throw new RangeError('tokensIn must be more than 0');
  if (params.minSolOut === 0n && params.allowNoLimit !== true) {
    throw new RangeError('minSolOut is 0: send a real slippage limit');
  }
  const args = concatBytes([u64le(params.tokensIn), u64le(params.minSolOut)]);
  return launchpadIx(params.cluster, INSTRUCTION_DISCRIMINATORS.sell, args, tradeKeys(params.cluster, seller, mint));
}

/**
 * The launchpad's `migrate` of a sold-out curve into Raydium. `ammConfig` is
 * `Config.raydiumAmmConfig`. Leave `alternativeAmmConfig` out (the program id goes into
 * that slot); only after the launchpad answered 6030 (FallbackRequired) send it again with
 * exactly `Config.fallbackAmmConfig` there. Ask for 400,000 compute units.
 */
export function buildMigrateInstruction(params: {
  readonly cluster: Cluster;
  readonly payer: AddressLike;
  readonly mint: AddressLike;
  readonly ammConfig: AddressLike;
  readonly alternativeAmmConfig?: AddressLike | null;
}): TransactionInstruction {
  const c = params.cluster;
  const mint = toKey(params.mint, 'mint');
  const pool = raydiumPoolAddresses(c, mint);
  const alternative =
    params.alternativeAmmConfig === undefined || params.alternativeAmmConfig === null
      ? launchpadProgramId(c)
      : toKey(params.alternativeAmmConfig, 'alternativeAmmConfig');
  return launchpadIx(c, INSTRUCTION_DISCRIMINATORS.migrate, new Uint8Array(0), [
    meta(toKey(params.payer, 'payer'), true, true),
    meta(launchpadConfigAddress(c), false, false),
    meta(mint, false, false),
    meta(bondingCurveAddress(c, mint), false, true),
    meta(curveVaultAddress(c, mint), false, true),
    meta(tokenVaultAddress(c, mint), false, true),
    meta(knownKey(WELL_KNOWN.wsolMint), false, false),
    meta(vaultWsolAddress(c, mint), false, true),
    meta(launchpadFeeVaultAddress(c), false, true),
    meta(raydiumProgramId(c), false, false),
    meta(toKey(params.ammConfig, 'ammConfig'), false, false),
    meta(pool.authority, false, false),
    meta(pool.poolState, false, true),
    meta(pool.lpMint, false, true),
    meta(pool.vaultLp, false, true),
    meta(pool.poolTokenVault, false, true),
    meta(pool.poolWsolVault, false, true),
    meta(knownKey(clusterTable(c).raydiumCreatePoolFee), false, true),
    meta(pool.observation, false, true),
    meta(knownKey(WELL_KNOWN.tokenProgram), false, false),
    meta(knownKey(WELL_KNOWN.associatedTokenProgram), false, false),
    meta(knownKey(WELL_KNOWN.systemProgram), false, false),
    meta(knownKey(WELL_KNOWN.rentSysvar), false, false),
    meta(alternative, false, false),
  ]);
}

function betKeys(c: Cluster, bettor: PublicKey, mint: PublicKey): AccountMeta[] {
  const market = marketAddress(c, mint);
  return [
    meta(bettor, true, true),
    meta(mint, false, false),
    meta(bondingCurveAddress(c, mint), false, false),
    meta(launchpadConfigAddress(c), false, false),
    meta(market, false, true),
    meta(positionAddress(c, market, bettor), false, true),
    meta(knownKey(WELL_KNOWN.systemProgram), false, false),
  ];
}

function betData(side: Side, amount: bigint): Uint8Array {
  return concatBytes([hexToBytes(INSTRUCTION_DISCRIMINATORS.bet), Uint8Array.of(side), u64le(amount)]);
}

/**
 * This program's `bet(side, amount)`: bettor (w,s), mint, bonding_curve, launchpad config,
 * market (w), position (w), System program. A bet that always fails (side not 1 or 2, less
 * than 0.01 SOL, more than one wallet may stake on a side) is refused here.
 */
export function buildBetInstruction(params: {
  readonly cluster: Cluster;
  readonly bettor: AddressLike;
  readonly mint: AddressLike;
  readonly side: number;
  readonly amount: bigint;
}): TransactionInstruction {
  const c = params.cluster;
  const side = sideOf(params.side);
  checkU64(params.amount, 'amount');
  if (params.amount < MIN_BET) throw new RangeError('the smallest bet is 0.01 SOL');
  if (params.amount > WALLET_SIDE_CAP) throw new RangeError('one wallet can stake at most 0.25 SOL per side');
  const keys = betKeys(c, toKey(params.bettor, 'bettor'), toKey(params.mint, 'mint'));
  return instruction(graduationMarketsProgramId(c), keys, betData(side, params.amount));
}

function marketKeys(c: Cluster, mint: PublicKey): AccountMeta[] {
  return [
    meta(marketAddress(c, mint), false, true),
    meta(bondingCurveAddress(c, mint), false, false),
    meta(launchpadConfigAddress(c), false, false),
  ];
}

/** This program's `observe()`: market (w), bonding_curve, launchpad config. Anyone may send it. */
export function buildObserveInstruction(params: { readonly cluster: Cluster; readonly mint: AddressLike }): TransactionInstruction {
  const c = params.cluster;
  return instruction(graduationMarketsProgramId(c), marketKeys(c, toKey(params.mint, 'mint')), hexToBytes(INSTRUCTION_DISCRIMINATORS.observe));
}

/** This program's `settle()`: market (w), bonding_curve, launchpad config. Anyone may send it. */
export function buildSettleInstruction(params: { readonly cluster: Cluster; readonly mint: AddressLike }): TransactionInstruction {
  const c = params.cluster;
  return instruction(graduationMarketsProgramId(c), marketKeys(c, toKey(params.mint, 'mint')), hexToBytes(INSTRUCTION_DISCRIMINATORS.settle));
}

/** This program's `claim()`: market (w), position (w), owner (w,s). Only the owner can send it. */
export function buildClaimInstruction(params: {
  readonly cluster: Cluster;
  readonly mint: AddressLike;
  readonly owner: AddressLike;
}): TransactionInstruction {
  const c = params.cluster;
  const owner = toKey(params.owner, 'owner');
  const market = marketAddress(c, toKey(params.mint, 'mint'));
  return instruction(
    graduationMarketsProgramId(c),
    [meta(market, false, true), meta(positionAddress(c, market, owner), false, true), meta(owner, true, true)],
    hexToBytes(INSTRUCTION_DISCRIMINATORS.claim),
  );
}

// =======================================================================================
// 9. The bet transaction, and its check (DESIGN.md 4.1, 4.3)
// =======================================================================================

export interface BetTransactionParams {
  readonly cluster: Cluster;
  /** The wallet: fee payer and only signer. */
  readonly wallet: AddressLike;
  readonly mint: AddressLike;
  readonly side: number;
  readonly amount: bigint;
  /** A recent blockhash (base58). */
  readonly recentBlockhash: string;
  readonly lastValidBlockHeight?: number;
  /** Optional Compute Budget instructions in front of the bet: a limit of 100,000 to 1,400,000 units ... */
  readonly computeUnitLimit?: number;
  /** ... and a price in micro-lamports per unit. */
  readonly computeUnitPriceMicroLamports?: bigint;
  /**
   * The most priority fee (lamports) the price may cost, counted as in `checkBetTransaction`
   * (1,400,000 units when no limit is given). Default 100,000 lamports (0.0001 SOL).
   */
  readonly maxPriorityFeeLamports?: bigint;
}

/** The priority fee a price can cost: price x units (1,400,000 without a limit) / 10^6, rounded up. */
function priorityFeeCeiling(unitPrice: bigint, unitLimit: number | null): bigint {
  const units = BigInt(unitLimit ?? MAX_COMPUTE_UNIT_LIMIT);
  return (unitPrice * units + 999_999n) / 1_000_000n;
}

/**
 * The complete bet transaction for a wallet: optional Compute Budget instructions and one
 * `bet`, with the wallet as fee payer and only signer. Unsigned. A priority fee above
 * `maxPriorityFeeLamports` is refused here, exactly as `checkBetTransaction` would refuse it,
 * and the transaction is checked with `checkBetTransaction` (same ceiling) before it is
 * returned.
 */
export function buildBetTransaction(params: BetTransactionParams): Transaction {
  const wallet = toKey(params.wallet, 'wallet');
  const blockhash = params.recentBlockhash;
  if (typeof blockhash !== 'string' || toKey(blockhash, 'recentBlockhash').toBase58() !== blockhash) {
    throw new RangeError('recentBlockhash must be a base58 blockhash');
  }
  const maxPriorityFee = params.maxPriorityFeeLamports === undefined
    ? DEFAULT_MAX_PRIORITY_FEE_LAMPORTS
    : checkU64(params.maxPriorityFeeLamports, 'maxPriorityFeeLamports');
  if (params.computeUnitPriceMicroLamports !== undefined) {
    const price = checkU64(params.computeUnitPriceMicroLamports, 'compute unit price');
    const limit = params.computeUnitLimit === undefined ? null : checkInt(params.computeUnitLimit, MIN_COMPUTE_UNIT_LIMIT, MAX_COMPUTE_UNIT_LIMIT, 'compute unit limit');
    const fee = priorityFeeCeiling(price, limit);
    if (fee > maxPriorityFee) {
      throw new RangeError(`a priority fee of up to ${fee} lamports, above the ceiling of ${maxPriorityFee} lamports`);
    }
  }
  const tx = new Transaction();
  tx.feePayer = wallet;
  tx.recentBlockhash = blockhash;
  if (params.lastValidBlockHeight !== undefined) {
    tx.lastValidBlockHeight = checkInt(params.lastValidBlockHeight, 0, Number.MAX_SAFE_INTEGER, 'lastValidBlockHeight');
  }
  if (params.computeUnitLimit !== undefined) tx.add(buildSetComputeUnitLimitInstruction(params.computeUnitLimit));
  if (params.computeUnitPriceMicroLamports !== undefined) {
    tx.add(buildSetComputeUnitPriceInstruction(params.computeUnitPriceMicroLamports));
  }
  tx.add(buildBetInstruction({ cluster: params.cluster, bettor: wallet, mint: params.mint, side: params.side, amount: params.amount }));
  const verdict = checkBetTransaction(tx, {
    cluster: params.cluster,
    wallet,
    mint: params.mint,
    side: params.side,
    amount: params.amount,
    maxPriorityFeeLamports: maxPriorityFee,
  });
  if (!verdict.ok) throw new Error(`the bet transaction failed its own check: ${verdict.reason}`);
  return tx;
}

/** An unsigned transaction as base64, as a Solana Action answers it. */
export function encodeTransactionBase64(tx: Transaction): string {
  return tx.serialize({ requireAllSignatures: false, verifySignatures: false }).toString('base64');
}

export interface BetExpectation {
  readonly cluster: Cluster;
  readonly wallet: AddressLike;
  readonly mint: AddressLike;
  readonly side: number;
  readonly amount: bigint;
  /** The most priority fee (lamports) the Compute Budget instructions may add. Default 100,000. */
  readonly maxPriorityFeeLamports?: bigint;
  /** When given, the transaction must carry exactly this blockhash. */
  readonly recentBlockhash?: string;
}

export type BetTransactionCheck = { readonly ok: true } | { readonly ok: false; readonly reason: string };

/** What checkBetTransaction accepts: raw bytes, base64 text, or a legacy Transaction. */
export type TransactionLike = Uint8Array | string | Transaction | { serialize(config?: unknown): Uint8Array };

interface ParsedInstruction {
  readonly programIndex: number;
  readonly accountIndexes: number[];
  readonly data: Uint8Array;
}

interface ParsedLegacyTransaction {
  readonly signatureCount: number;
  readonly numRequiredSignatures: number;
  readonly numReadonlySigned: number;
  readonly numReadonlyUnsigned: number;
  readonly keys: PublicKey[];
  readonly blockhash: PublicKey;
  readonly instructions: ParsedInstruction[];
}

/** Strict compact-u16 ("shortvec"): at most 3 bytes, no alias encodings. */
function readShortVec(bytes: Uint8Array, offset: number): [number, number] {
  let value = 0;
  for (let size = 0; size < 3; size++) {
    const b = bytes[offset + size];
    if (b === undefined) throw new RangeError('truncated length');
    if (size === 2 && b > 0x03) throw new RangeError('length too large');
    value |= (b & 0x7f) << (7 * size);
    if ((b & 0x80) === 0) {
      if (size > 0 && b === 0) throw new RangeError('non-canonical length');
      return [value, size + 1];
    }
  }
  throw new RangeError('length too long');
}

/** Parses a serialized legacy transaction byte for byte; anything else throws. */
function parseLegacyTransaction(bytes: Uint8Array): ParsedLegacyTransaction {
  let o = 0;
  const take = (n: number): Uint8Array => {
    if (o + n > bytes.length) throw new RangeError('the transaction is truncated');
    const out = bytes.subarray(o, o + n);
    o += n;
    return out;
  };
  const shortVec = (): number => {
    const [value, size] = readShortVec(bytes, o);
    o += size;
    return value;
  };
  const signatureCount = shortVec();
  take(64 * signatureCount);
  const first = bytes[o];
  if (first === undefined) throw new RangeError('the transaction has no message');
  if ((first & 0x80) !== 0) throw new RangeError('a versioned transaction (only legacy transactions are accepted)');
  const header = take(3);
  const numRequiredSignatures = byteAt(header, 0);
  const numReadonlySigned = byteAt(header, 1);
  const numReadonlyUnsigned = byteAt(header, 2);
  const keyCount = shortVec();
  const keys: PublicKey[] = [];
  for (let i = 0; i < keyCount; i++) keys.push(new PublicKey(take(32).slice()));
  const blockhash = new PublicKey(take(32).slice());
  const instructionCount = shortVec();
  const instructions: ParsedInstruction[] = [];
  for (let i = 0; i < instructionCount; i++) {
    const programIndex = byteAt(take(1), 0);
    const accountCount = shortVec();
    const accountIndexes = Array.from(take(accountCount));
    const dataLength = shortVec();
    const data = take(dataLength).slice();
    instructions.push({ programIndex, accountIndexes, data });
  }
  if (o !== bytes.length) throw new RangeError('trailing bytes after the message');
  return { signatureCount, numRequiredSignatures, numReadonlySigned, numReadonlyUnsigned, keys, blockhash, instructions };
}

function strictBase64(text: string): Uint8Array | null {
  if (text.length === 0 || text.length % 4 !== 0 || !/^[A-Za-z0-9+/]*={0,2}$/.test(text)) return null;
  const bytes = Buffer.from(text, 'base64');
  if (bytes.toString('base64') !== text) return null;
  return new Uint8Array(bytes);
}

function transactionBytes(transaction: TransactionLike): Uint8Array {
  if (typeof transaction === 'string') {
    const bytes = strictBase64(transaction);
    if (bytes === null) throw new RangeError('the text is not canonical base64');
    return bytes;
  }
  if (transaction instanceof Uint8Array) return transaction;
  if (transaction !== null && typeof transaction === 'object' && typeof transaction.serialize === 'function') {
    // A legacy Transaction compiles and serializes the message the wallet would sign. A
    // VersionedTransaction serializes as it is and is refused by its version prefix.
    const out = transaction.serialize({ requireAllSignatures: false, verifySignatures: false });
    if (out instanceof Uint8Array) return out;
  }
  throw new RangeError('not a transaction');
}

/**
 * Checks a bet transaction from anywhere (our own builder, the Action route, a stranger's
 * server) before the wallet signs it. It passes only if:
 * - it is a legacy transaction, parsed byte for byte with nothing left over;
 * - exactly one signature is required, the wallet's, and the wallet is the fee payer;
 * - every instruction is either a Compute Budget SetComputeUnitLimit or
 *   SetComputeUnitPrice (each at most once, no accounts) or the `bet` of this program;
 * - a unit limit, if there is one, is from 100,000 to 1,400,000 units: below that no bet
 *   can run, and the bettor would pay the fee for a transaction that must fail;
 * - there is exactly one `bet`, with the seven accounts of DESIGN.md 2.6 in order, each
 *   with exactly the expected signer and writable flags, and exactly the expected 17 data
 *   bytes (discriminator, side, amount);
 * - the transaction names no other account;
 * - the priority fee it can cost is at most `maxPriorityFeeLamports` (default 100,000
 *   lamports), counting 1,400,000 compute units when no limit is set.
 * It never throws: anything it cannot read is refused with a reason.
 */
export function checkBetTransaction(transaction: TransactionLike, expected: BetExpectation): BetTransactionCheck {
  const refuse = (reason: string): BetTransactionCheck => ({ ok: false, reason });
  try {
    const c = expected.cluster;
    const wallet = toKey(expected.wallet, 'wallet');
    const mint = toKey(expected.mint, 'mint');
    checkU64(expected.amount, 'amount');
    const side = sideOf(expected.side);
    const maxPriorityFee = expected.maxPriorityFeeLamports === undefined
      ? DEFAULT_MAX_PRIORITY_FEE_LAMPORTS
      : checkU64(expected.maxPriorityFeeLamports, 'maxPriorityFeeLamports');

    let tx: ParsedLegacyTransaction;
    try {
      tx = parseLegacyTransaction(transactionBytes(transaction));
    } catch (e) {
      return refuse(`cannot read the transaction: ${e instanceof Error ? e.message : String(e)}`);
    }

    // Signatures: exactly one, the wallet's, which pays the fee.
    if (tx.numRequiredSignatures !== 1 || tx.signatureCount !== 1) return refuse('the wallet must be the only signer');
    if (tx.numReadonlySigned !== 0) return refuse('the fee payer must be writable');
    const keyCount = tx.keys.length;
    if (tx.numReadonlyUnsigned > keyCount - tx.numRequiredSignatures) return refuse('malformed message header');
    const keyText = tx.keys.map((k) => k.toBase58());
    if (new Set(keyText).size !== keyCount) return refuse('an account is listed twice');
    if (keyText[0] !== wallet.toBase58()) return refuse('the fee payer is not the wallet');
    if (expected.recentBlockhash !== undefined && tx.blockhash.toBase58() !== expected.recentBlockhash) {
      return refuse('another blockhash');
    }
    const isSigner = (i: number): boolean => i < tx.numRequiredSignatures;
    const isWritable = (i: number): boolean =>
      i < tx.numRequiredSignatures - tx.numReadonlySigned ||
      (i >= tx.numRequiredSignatures && i < keyCount - tx.numReadonlyUnsigned);

    const gmProgram = graduationMarketsProgramId(c).toBase58();
    const computeBudget = WELL_KNOWN.computeBudgetProgram;
    const expectedBet = betKeys(c, wallet, mint);
    const expectedData = betData(side, expected.amount);

    let bets = 0;
    let unitLimit: number | null = null;
    let unitPrice: bigint | null = null;
    let usesComputeBudget = false;
    for (const ix of tx.instructions) {
      const program = keyText[ix.programIndex];
      if (program === undefined) return refuse('an instruction names a program that is not in the transaction');
      for (const index of ix.accountIndexes) {
        if (index >= keyCount) return refuse('an instruction names an account that is not in the transaction');
      }
      if (isSigner(ix.programIndex) || isWritable(ix.programIndex)) return refuse('a program account is a signer or writable');
      if (program === computeBudget) {
        usesComputeBudget = true;
        if (ix.accountIndexes.length !== 0) return refuse('a Compute Budget instruction with accounts');
        const tag = ix.data[0];
        if (tag === 2 && ix.data.length === 5) {
          if (unitLimit !== null) return refuse('two compute unit limits');
          unitLimit = readU32(ix.data, 1);
          if (unitLimit > MAX_COMPUTE_UNIT_LIMIT) return refuse('a compute unit limit above 1,400,000');
          if (unitLimit < MIN_COMPUTE_UNIT_LIMIT) return refuse('a compute unit limit below 100,000, too small for a bet');
        } else if (tag === 3 && ix.data.length === 9) {
          if (unitPrice !== null) return refuse('two compute unit prices');
          unitPrice = readU64(ix.data, 1);
        } else {
          return refuse('a Compute Budget instruction other than a unit limit or a unit price');
        }
        continue;
      }
      if (program !== gmProgram) return refuse(`an instruction of another program (${program})`);
      bets += 1;
      if (bets > 1) return refuse('more than one bet');
      if (!sameBytes(ix.data, expectedData)) return refuse('the bet data is not the expected side and amount');
      if (ix.accountIndexes.length !== expectedBet.length) return refuse('the bet does not have exactly seven accounts');
      for (let n = 0; n < expectedBet.length; n++) {
        const want = expectedBet[n];
        const index = ix.accountIndexes[n];
        if (want === undefined || index === undefined) return refuse('the bet accounts are incomplete');
        if (keyText[index] !== want.pubkey.toBase58()) return refuse(`bet account ${n} is not the expected address`);
        if (isSigner(index) !== want.isSigner || isWritable(index) !== want.isWritable) {
          return refuse(`bet account ${n} has the wrong signer or writable flag`);
        }
      }
    }
    if (bets !== 1) return refuse('there is no bet');

    // The transaction names exactly the accounts of the bet, the program, and the Compute
    // Budget program if it is used.
    const allowed = new Set(expectedBet.map((m) => m.pubkey.toBase58()));
    allowed.add(gmProgram);
    if (usesComputeBudget) allowed.add(computeBudget);
    if (keyCount !== allowed.size || keyText.some((k) => !allowed.has(k))) return refuse('the transaction names other accounts');

    if (unitPrice !== null && unitPrice > 0n) {
      const priorityFee = priorityFeeCeiling(unitPrice, unitLimit);
      if (priorityFee > maxPriorityFee) return refuse(`a priority fee of up to ${priorityFee} lamports`);
    }
    return { ok: true };
  } catch (e) {
    return refuse(e instanceof Error ? e.message : String(e));
  }
}
