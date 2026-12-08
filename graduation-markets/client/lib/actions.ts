// Sending steps that more than one script uses. Every function here sends, so each one
// starts with assertMaySend: --send given, devnet ids, the RPC's genesis hash is devnet's.

import { SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import type { Connection, Keypair, PublicKey, TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { crankInstructions, migrateRetry } from './crank-plan.ts';
import type { CrankAction } from './crank-plan.ts';
import {
  TransactionFailed, assertMaySend, decodeClockUnixTimestamp, describeTransaction, sendInstructions, sleep,
} from './runtime.ts';
import type { Chain, RunMode } from './runtime.ts';
import { decodeRaydiumPool, planPoolSale } from './raydium.ts';
import type { PoolSalePlan } from './raydium.ts';

export interface Sending {
  readonly mode: RunMode;
  readonly connection: Connection | null;
  readonly genesisHash: string | null;
}

/** Prints the transaction; with --send, checks the cluster and sends it. Returns the signature, or null in a dry run. */
export async function printOrSend(
  s: Sending,
  title: string,
  payer: PublicKey,
  signer: Keypair | null,
  instructions: readonly TransactionInstruction[],
  extraSigners: readonly Keypair[] = [],
  labels: ReadonlyMap<string, string> = new Map(),
): Promise<string | null> {
  console.log(describeTransaction(`${s.mode.send ? 'SEND' : 'WOULD SEND'}: ${title}`, payer, instructions, labels));
  if (!s.mode.send) return null;
  assertMaySend(s.mode, s.genesisHash);
  if (s.connection === null || signer === null || !signer.publicKey.equals(payer)) throw new Error('no connection, or the keypair is not the fee payer');
  // Asked again before every transaction: a long-running script never sends to another cluster.
  assertMaySend(s.mode, await s.connection.getGenesisHash());
  let signature: string;
  try {
    signature = await sendInstructions(s.connection, instructions, signer, extraSigners);
  } catch (e) {
    if (e instanceof TransactionFailed) {
      // The program's own log lines say why; print them before the error travels up.
      console.log(`  FAILED${e.signature === null ? '' : ` (${e.signature})`}: ${e.failure === null ? 'not a program error' : `error ${e.failure.code} from ${e.failure.program ?? 'an unknown program'}`}`);
      for (const line of e.logs.slice(-40)) console.log(`    log: ${line}`);
    }
    throw e;
  }
  console.log(`  sent: ${signature}`);
  return signature;
}

/**
 * The launchpad's `migrate` with 400,000 compute units; if the launchpad answers 6030
 * (FallbackRequired), once more with exactly Config.fallback_amm_config in the slot.
 */
export async function migrateWithFallback(
  s: Sending,
  payer: PublicKey,
  signer: Keypair | null,
  mint: PublicKey,
  config: gm.LaunchpadConfig,
): Promise<string | null> {
  const cluster = s.mode.cluster;
  const action: CrankAction = { kind: 'migrate', mint, curve: gm.bondingCurveAddress(cluster, mint), ammConfig: config.raydiumAmmConfig };
  try {
    return await printOrSend(s, `migrate ${mint.toBase58()} to Raydium`, payer, signer, crankInstructions(cluster, payer, action));
  } catch (e) {
    if (!(e instanceof TransactionFailed)) throw e;
    const retry = migrateRetry(e.failure, config, cluster);
    if (!retry.retry) throw e;
    console.log(`  NOTE for the launchpad admin: the first fee tier cannot be used; migrating through the fallback tier ${retry.alternative.toBase58()}. Choose the tiers anew.`);
    return printOrSend(s, `migrate ${mint.toBase58()} again with the fallback tier`, payer, signer, crankInstructions(cluster, payer, action, retry.alternative));
  }
}

/** Reads everything planPoolSale needs at one moment. */
export async function readPoolSale(chain: Chain, cluster: gm.Cluster, wallet: PublicKey, mint: PublicKey, slippageBps: number): Promise<PoolSalePlan> {
  const poolAddress = gm.poolStateAddress(cluster, mint);
  const walletTokens = gm.associatedTokenAddress(wallet, mint);
  const [pool, clock, tokens] = await chain.accounts([poolAddress, SYSVAR_CLOCK_PUBKEY, walletTokens]);
  if (pool === null || pool === undefined) return { ok: false, reason: 'the pool does not exist (not migrated yet?)' };
  if (clock === null || clock === undefined) return { ok: false, reason: 'the clock could not be read' };
  let ammConfigAddress: PublicKey;
  let vaults: PublicKey[];
  try {
    const p = decodeRaydiumPool(pool.data);
    ammConfigAddress = p.ammConfig;
    vaults = p.token0Mint.equals(mint) ? [p.token0Vault, p.token1Vault] : [p.token1Vault, p.token0Vault];
  } catch (e) {
    return { ok: false, reason: e instanceof Error ? e.message : String(e) };
  }
  const [ammConfig, tokenVault, wsolVault] = await chain.accounts([ammConfigAddress, vaults[0] ?? poolAddress, vaults[1] ?? poolAddress]);
  return planPoolSale({
    cluster, now: decodeClockUnixTimestamp(clock.data), wallet, mint, pool, ammConfig: ammConfig ?? null,
    tokenVault: tokenVault ?? null, wsolVault: wsolVault ?? null, walletTokens: tokens ?? null, slippageBps,
  });
}

/** Waits (up to `seconds`) until the pool takes swaps: `migrate` opens it one second later. */
export async function waitForPool(chain: Chain, cluster: gm.Cluster, wallet: PublicKey, mint: PublicKey, slippageBps: number, seconds: number): Promise<PoolSalePlan> {
  let plan = await readPoolSale(chain, cluster, wallet, mint, slippageBps);
  for (let i = 0; i < seconds && !plan.ok && /opens for swaps/.test(plan.reason); i++) {
    await sleep(1000);
    plan = await readPoolSale(chain, cluster, wallet, mint, slippageBps);
  }
  return plan;
}
