// Selling a token into its Raydium CPMM pool after `migrate` (for the demo launcher's and
// the scripted run's buy-outs, DESIGN.md 4.5 and 4.6). Ported from the launchpad's test kit
// (tests-svm/tests/common/raydium.rs: PoolState and AmmConfig offsets, swap_base_input and
// its quote). The quote gives a real slippage limit: the sale is refused on-chain rather
// than filled at a worse price.
//
// Checked against real Raydium: tests-svm/tests/golden.rs sells into two real pools after a
// real `migrate` (the token sorting before wSOL in one, after it in the other; a second sale
// after the first booked Raydium's fees) and records the bytes before each sale, the
// instructions and the SOL received (golden/raydium.json). test/raydium.test.ts requires
// planPoolSale to build the same instructions byte for byte and to quote the SOL received
// to the lamport. Only the default cluster's ids are covered that way; on devnet the same
// code uses Raydium's devnet program id.

import { PublicKey, TransactionInstruction } from '@solana/web3.js';
import type { AccountMeta } from '@solana/web3.js';
import { Buffer } from 'buffer';
import { createHash } from 'node:crypto';
import * as gm from '../gradmarket.ts';
import type { AccountSnapshot } from './runtime.ts';
import { decodeTokenAccount, hexToBytes } from './runtime.ts';

export const POOL_STATE_SIZE = 637;
export const AMM_CONFIG_SIZE = 236;
export const FEE_RATE_DENOMINATOR = 1_000_000n;
/** PoolState.status bit 2: swaps disabled. */
export const STATUS_SWAP_DISABLED = 4;

function sha8(text: string): Uint8Array {
  return hexToBytes(createHash('sha256').update(text).digest('hex').slice(0, 16));
}

export const POOL_STATE_DISCRIMINATOR = sha8('account:PoolState');
export const AMM_CONFIG_DISCRIMINATOR = sha8('account:AmmConfig');
export const SWAP_BASE_INPUT_DISCRIMINATOR = sha8('global:swap_base_input');

function u64(data: Uint8Array, offset: number): bigint {
  let v = 0n;
  for (let i = 7; i >= 0; i--) v = (v << 8n) | BigInt(data[offset + i] ?? 0);
  return v;
}

function key(data: Uint8Array, offset: number): PublicKey {
  return new PublicKey(data.slice(offset, offset + 32));
}

function sameHead(data: Uint8Array, disc: Uint8Array): boolean {
  for (let i = 0; i < 8; i++) if (data[i] !== disc[i]) return false;
  return true;
}

export interface RaydiumPool {
  readonly ammConfig: PublicKey;
  readonly token0Vault: PublicKey;
  readonly token1Vault: PublicKey;
  readonly token0Mint: PublicKey;
  readonly token1Mint: PublicKey;
  readonly token0Program: PublicKey;
  readonly token1Program: PublicKey;
  readonly observation: PublicKey;
  readonly status: number;
  /** Protocol + fund + creator fees booked on each side; they sit in the vault but are not reserves. */
  readonly bookedFees0: bigint;
  readonly bookedFees1: bigint;
  readonly openTime: bigint;
  readonly enableCreatorFee: boolean;
}

/** PoolState (zero-copy, packed), offsets as in the kit's parse_pool_state. */
export function decodeRaydiumPool(data: Uint8Array): RaydiumPool {
  if (data.length !== POOL_STATE_SIZE) throw new RangeError(`pool state is ${data.length} bytes, expected ${POOL_STATE_SIZE}`);
  if (!sameHead(data, POOL_STATE_DISCRIMINATOR)) throw new RangeError('not a Raydium PoolState');
  return {
    ammConfig: key(data, 8),
    token0Vault: key(data, 72),
    token1Vault: key(data, 104),
    token0Mint: key(data, 168),
    token1Mint: key(data, 200),
    token0Program: key(data, 232),
    token1Program: key(data, 264),
    observation: key(data, 296),
    status: data[329] ?? 0,
    bookedFees0: u64(data, 341) + u64(data, 357) + u64(data, 397),
    bookedFees1: u64(data, 349) + u64(data, 365) + u64(data, 405),
    openTime: u64(data, 373),
    enableCreatorFee: (data[390] ?? 0) !== 0,
  };
}

/** AmmConfig: the trade fee rate (parts per million) at offset 12. */
export function decodeAmmConfigTradeFeeRate(data: Uint8Array): bigint {
  if (data.length !== AMM_CONFIG_SIZE) throw new RangeError(`amm config is ${data.length} bytes, expected ${AMM_CONFIG_SIZE}`);
  if (!sameHead(data, AMM_CONFIG_DISCRIMINATOR)) throw new RangeError('not a Raydium AmmConfig');
  const rate = u64(data, 12);
  if (rate >= FEE_RATE_DENOMINATOR) throw new RangeError('trade fee rate of 100% or more');
  return rate;
}

/** Raydium's CurveCalculator::swap_base_input for a pool without creator fee: the amount out. */
export function quoteSwapBaseInput(amountIn: bigint, inputReserve: bigint, outputReserve: bigint, tradeFeeRate: bigint): bigint {
  const tradeFee = (amountIn * tradeFeeRate + FEE_RATE_DENOMINATOR - 1n) / FEE_RATE_DENOMINATOR;
  const less = amountIn - tradeFee;
  if (less <= 0n) return 0n;
  return (less * outputReserve) / (inputReserve + less);
}

function meta(pubkey: PublicKey, isSigner: boolean, isWritable: boolean): AccountMeta {
  return { pubkey, isSigner, isWritable };
}

function u64le(value: bigint): Uint8Array {
  const out = new Uint8Array(8);
  let v = value;
  for (let i = 0; i < 8; i++) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

/** Raydium `swap_base_input(amount_in, minimum_amount_out)`; accounts in the kit's order. */
export function buildSwapBaseInputInstruction(p: {
  readonly cluster: gm.Cluster;
  readonly payer: PublicKey;
  readonly poolAddress: PublicKey;
  readonly pool: RaydiumPool;
  readonly inputAccount: PublicKey;
  readonly outputAccount: PublicKey;
  readonly inputMint: PublicKey;
  readonly outputMint: PublicKey;
  readonly amountIn: bigint;
  readonly minimumAmountOut: bigint;
}): TransactionInstruction {
  const { pool } = p;
  const side = (mint: PublicKey) => {
    if (mint.equals(pool.token0Mint)) return { vault: pool.token0Vault, program: pool.token0Program };
    if (mint.equals(pool.token1Mint)) return { vault: pool.token1Vault, program: pool.token1Program };
    throw new RangeError(`mint ${mint.toBase58()} is not in this pool`);
  };
  const input = side(p.inputMint);
  const output = side(p.outputMint);
  const data = new Uint8Array(24);
  data.set(SWAP_BASE_INPUT_DISCRIMINATOR, 0);
  data.set(u64le(p.amountIn), 8);
  data.set(u64le(p.minimumAmountOut), 16);
  return new TransactionInstruction({
    programId: gm.raydiumProgramId(p.cluster),
    keys: [
      meta(p.payer, true, false),
      meta(gm.raydiumAuthorityAddress(p.cluster), false, false),
      meta(pool.ammConfig, false, false),
      meta(p.poolAddress, false, true),
      meta(p.inputAccount, false, true),
      meta(p.outputAccount, false, true),
      meta(input.vault, false, true),
      meta(output.vault, false, true),
      meta(input.program, false, false),
      meta(output.program, false, false),
      meta(p.inputMint, false, false),
      meta(p.outputMint, false, false),
      meta(pool.observation, false, true),
    ],
    data: Buffer.from(data),
  });
}

/** SPL Token CloseAccount (tag 9): the account's lamports, wrapped SOL included, go to `destination`. */
export function buildCloseTokenAccountInstruction(account: PublicKey, destination: PublicKey, owner: PublicKey): TransactionInstruction {
  return new TransactionInstruction({
    programId: new PublicKey(gm.WELL_KNOWN.tokenProgram),
    keys: [meta(account, false, true), meta(destination, false, true), meta(owner, true, false)],
    data: Buffer.from([9]),
  });
}

export interface PoolSaleInput {
  readonly cluster: gm.Cluster;
  /** Cluster clock. */
  readonly now: bigint;
  readonly wallet: PublicKey;
  readonly mint: PublicKey;
  readonly pool: AccountSnapshot | null;
  readonly ammConfig: AccountSnapshot | null;
  readonly tokenVault: AccountSnapshot | null;
  readonly wsolVault: AccountSnapshot | null;
  /** The wallet's token account for `mint`. */
  readonly walletTokens: AccountSnapshot | null;
  readonly slippageBps: number;
}

export type PoolSalePlan =
  | {
      readonly ok: true;
      readonly tokensIn: bigint;
      readonly quotedLamports: bigint;
      readonly minLamports: bigint;
      readonly instructions: TransactionInstruction[];
    }
  | { readonly ok: false; readonly reason: string };

/**
 * Sell every token the wallet holds of `mint` into the token's pool (the launchpad's
 * pool_state address), with a slippage limit from Raydium's own formula, unwrapping the
 * proceeds: create the wallet's wSOL account if missing, swap, close the wSOL account.
 */
export function planPoolSale(input: PoolSaleInput): PoolSalePlan {
  const no = (reason: string): PoolSalePlan => ({ ok: false, reason });
  const { cluster, wallet, mint } = input;
  const raydium = gm.raydiumProgramId(cluster);
  const tokenProgram = new PublicKey(gm.WELL_KNOWN.tokenProgram);
  const wsol = new PublicKey(gm.WELL_KNOWN.wsolMint);
  const poolAddress = gm.poolStateAddress(cluster, mint);
  if (input.pool === null) return no('the pool does not exist (not migrated yet?)');
  if (!input.pool.address.equals(poolAddress) || !input.pool.owner.equals(raydium)) return no("not the token's Raydium pool");
  let pool: RaydiumPool;
  let feeRate: bigint;
  try {
    pool = decodeRaydiumPool(input.pool.data);
    if (input.ammConfig === null || !input.ammConfig.address.equals(pool.ammConfig) || !input.ammConfig.owner.equals(raydium)) {
      return no("the pool's fee tier account is missing or not Raydium's");
    }
    feeRate = decodeAmmConfigTradeFeeRate(input.ammConfig.data);
  } catch (e) {
    return no(e instanceof Error ? e.message : String(e));
  }
  const mints = [pool.token0Mint.toBase58(), pool.token1Mint.toBase58()].sort();
  if (mints.join() !== [mint.toBase58(), wsol.toBase58()].sort().join()) return no('the pool is not this token against wSOL');
  if (pool.enableCreatorFee) return no('the pool charges a creator fee, which this quote does not model');
  if ((pool.status & STATUS_SWAP_DISABLED) !== 0) return no('swaps are disabled in this pool');
  if (input.now < pool.openTime) return no(`the pool opens for swaps at ${pool.openTime}`);
  const tokenIs0 = pool.token0Mint.equals(mint);
  const tokenVaultAddress = tokenIs0 ? pool.token0Vault : pool.token1Vault;
  const wsolVaultAddress = tokenIs0 ? pool.token1Vault : pool.token0Vault;
  const vault = (s: AccountSnapshot | null, address: PublicKey, what: string): bigint | string => {
    if (s === null || !s.address.equals(address) || !s.owner.equals(tokenProgram)) return `the pool's ${what} vault is missing`;
    return decodeTokenAccount(s.data).amount;
  };
  const tokenVault = vault(input.tokenVault, tokenVaultAddress, 'token');
  const wsolVault = vault(input.wsolVault, wsolVaultAddress, 'wSOL');
  if (typeof tokenVault === 'string') return no(tokenVault);
  if (typeof wsolVault === 'string') return no(wsolVault);
  const tokenReserve = tokenVault - (tokenIs0 ? pool.bookedFees0 : pool.bookedFees1);
  const wsolReserve = wsolVault - (tokenIs0 ? pool.bookedFees1 : pool.bookedFees0);
  if (tokenReserve <= 0n || wsolReserve <= 0n) return no('the pool has no reserves');

  const walletTokenAddress = gm.associatedTokenAddress(wallet, mint);
  if (input.walletTokens === null || !input.walletTokens.address.equals(walletTokenAddress)) return no('the wallet holds no tokens of this mint');
  const held = decodeTokenAccount(input.walletTokens.data);
  if (!held.mint.equals(mint) || !held.owner.equals(wallet)) return no("the wallet's token account is not for this mint and wallet");
  const tokensIn = held.amount;
  if (tokensIn === 0n) return no('the wallet holds no tokens of this mint');

  const quotedLamports = quoteSwapBaseInput(tokensIn, tokenReserve, wsolReserve, feeRate);
  const minLamports = gm.minOut(quotedLamports, input.slippageBps);
  if (minLamports === 0n) return no('the sale would fetch nothing');
  const wsolAccount = gm.associatedTokenAddress(wallet, wsol);
  return {
    ok: true,
    tokensIn,
    quotedLamports,
    minLamports,
    instructions: [
      gm.buildCreateTokenAccountIdempotentInstruction({ payer: wallet, owner: wallet, mint: wsol }),
      buildSwapBaseInputInstruction({
        cluster, payer: wallet, poolAddress, pool, inputAccount: walletTokenAddress, outputAccount: wsolAccount,
        inputMint: mint, outputMint: wsol, amountIn: tokensIn, minimumAmountOut: minLamports,
      }),
      buildCloseTokenAccountInstruction(wsolAccount, wallet, wallet),
    ],
  };
}

/** The accounts planPoolSale needs, for one read. */
export function poolSaleAddresses(cluster: gm.Cluster, wallet: PublicKey, mint: PublicKey): { pool: PublicKey; walletTokens: PublicKey } {
  return { pool: gm.poolStateAddress(cluster, mint), walletTokens: gm.associatedTokenAddress(wallet, mint) };
}
