// Reads everything the page shows in three requests: the launchpad's curves, every account
// of graduation_markets, and one batch with the launchpad's settings, the clock, the rent
// price, the connected wallet and the token names not read before. Reads only.

import { PublicKey, SYSVAR_CLOCK_PUBKEY, SYSVAR_RENT_PUBKEY } from '@solana/web3.js';
import * as gm from '../../../client/gradmarket.ts';
import { CLUSTER } from '../logic/config.ts';
import { buildSnapshot, decodeTokenBalance } from '../logic/snapshot.ts';
import type { RawAccount, Snapshot } from '../logic/snapshot.ts';
import type { Rpc } from './rpc.ts';

/** getMultipleAccounts takes at most 100 addresses. */
const BATCH = 100;

export interface WalletFunds {
  readonly address: string;
  /** The wallet's SOL in lamports. */
  readonly balance: bigint;
  /** The coin whose token balance was read with it, or null. */
  readonly mint: string | null;
  /** The wallet's tokens of `mint`; null when it has no token account for it. */
  readonly tokenBalance: bigint | null;
}

export interface Loaded {
  readonly snapshot: Snapshot;
  readonly funds: WalletFunds | null;
  /** The browser's clock (ms) when the cluster's clock was read. */
  readonly loadedAtMs: number;
}

/** Token names never change after a launch: read once, kept for the session. */
const metadataCache = new Map<string, Uint8Array>();
const metadataAddressCache = new Map<string, PublicKey>();

function metadataAddressOf(mint: string): PublicKey {
  let address = metadataAddressCache.get(mint);
  if (address === undefined) {
    address = gm.metadataAddress(mint);
    metadataAddressCache.set(mint, address);
  }
  return address;
}

function mintOfCurve(data: Uint8Array): string | null {
  if (data.length !== gm.BONDING_CURVE_SIZE) return null;
  const o = gm.BONDING_CURVE_OFFSETS.mint;
  return new PublicKey(data.slice(o, o + 32)).toBase58();
}

function createdAtOfCurve(data: Uint8Array): bigint {
  return new DataView(data.buffer, data.byteOffset, data.byteLength).getBigInt64(gm.BONDING_CURVE_OFFSETS.createdAt, true);
}

export async function load(rpc: Rpc, wallet: string | null, focusMint: string | null): Promise<Loaded> {
  await rpc.ensureDevnet();
  const launchpad = gm.launchpadProgramId(CLUSTER);
  const markets = gm.graduationMarketsProgramId(CLUSTER);

  const [curveRows, marketRows] = await Promise.all([
    rpc.read((c) => c.getProgramAccounts(launchpad, { commitment: 'confirmed', filters: [{ dataSize: gm.BONDING_CURVE_SIZE }] })),
    rpc.read((c) => c.getProgramAccounts(markets, { commitment: 'confirmed' })),
  ]);
  const toRaw = (row: { pubkey: PublicKey; account: { lamports: number; data: Uint8Array } }): RawAccount => ({
    address: row.pubkey.toBase58(),
    lamports: BigInt(row.account.lamports),
    data: new Uint8Array(row.account.data),
  });
  const curves = curveRows.map(toRaw);
  const marketAccounts = marketRows.map(toRaw);

  // Names still to read: the coin in front first, then the newest.
  const wanted: string[] = [];
  const byAge = curves
    .map((row) => ({ mint: mintOfCurve(row.data), createdAt: row.data.length === gm.BONDING_CURVE_SIZE ? createdAtOfCurve(row.data) : 0n }))
    .sort((a, b) => (a.createdAt === b.createdAt ? 0 : a.createdAt > b.createdAt ? -1 : 1));
  if (focusMint !== null && !metadataCache.has(focusMint)) wanted.push(focusMint);
  for (const row of byAge) {
    if (row.mint !== null && !metadataCache.has(row.mint) && !wanted.includes(row.mint)) wanted.push(row.mint);
  }

  const fixed: PublicKey[] = [gm.launchpadConfigAddress(CLUSTER), SYSVAR_CLOCK_PUBKEY, SYSVAR_RENT_PUBKEY];
  const walletKeys: PublicKey[] = [];
  if (wallet !== null) {
    walletKeys.push(new PublicKey(wallet));
    if (focusMint !== null) walletKeys.push(gm.associatedTokenAddress(wallet, focusMint));
  }
  const metadataMints = wanted.slice(0, BATCH - fixed.length - walletKeys.length);
  const keys = [...fixed, ...walletKeys, ...metadataMints.map(metadataAddressOf)];
  const infos = await rpc.read((c) => c.getMultipleAccountsInfo(keys, 'confirmed'));
  const loadedAtMs = Date.now();

  const dataAt = (index: number): Uint8Array | null => {
    const info = infos[index];
    return info === null || info === undefined ? null : new Uint8Array(info.data);
  };
  const config = dataAt(0);
  const clock = dataAt(1);
  const rent = dataAt(2);
  if (infos[0]?.owner.toBase58() !== launchpad.toBase58() || config === null) {
    throw new Error("The launchpad's settings account was not found on this cluster.");
  }
  if (clock === null || rent === null) throw new Error('The cluster did not return its clock and rent price.');

  let funds: WalletFunds | null = null;
  if (wallet !== null) {
    const info = infos[fixed.length];
    const balance = info === null || info === undefined ? 0n : BigInt(info.lamports);
    let tokenBalance: bigint | null = null;
    if (focusMint !== null) {
      const tokenInfo = infos[fixed.length + 1];
      const ownedByToken = tokenInfo !== null && tokenInfo !== undefined && tokenInfo.owner.toBase58() === gm.WELL_KNOWN.tokenProgram;
      tokenBalance = ownedByToken ? decodeTokenBalance(dataAt(fixed.length + 1), focusMint, wallet) : null;
    }
    funds = { address: wallet, balance, mint: focusMint, tokenBalance };
  }

  const metadataStart = fixed.length + walletKeys.length;
  metadataMints.forEach((mint, i) => {
    const info = infos[metadataStart + i];
    if (info !== null && info !== undefined && info.owner.toBase58() === gm.WELL_KNOWN.metaplexProgram) {
      metadataCache.set(mint, new Uint8Array(info.data));
    }
  });

  const snapshot = buildSnapshot({ curves, marketAccounts, config, clock, rent, metadata: metadataCache });
  return { snapshot, funds, loadedAtMs };
}
