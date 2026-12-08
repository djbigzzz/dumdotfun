// lib/raydium.ts against real Raydium. tests-svm/tests/golden.rs launched two tokens (one
// that sorts before wSOL, one after), bought each curve out, sent the scripts' `migrate`,
// and sold tokens into each new pool exactly as the launchpad's kit builds that sale. It
// recorded the pool, fee-tier, vault and token-account bytes before each sale, the
// instructions the sandbox accepted and the SOL the seller really received
// (golden/raydium.json). The pool sale planned here from those bytes must be the same
// instructions byte for byte, and its quote must be the SOL received, to the lamport.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { decodeAmmConfigTradeFeeRate, decodeRaydiumPool, planPoolSale, quoteSwapBaseInput } from '../lib/raydium.ts';
import type { PoolSaleInput } from '../lib/raydium.ts';
import { decodeTokenAccount, transactionSize } from '../lib/runtime.ts';
import type { AccountSnapshot } from '../lib/runtime.ts';
import { fromHex, golden, ixToJson } from './helpers.ts';
import type { IxJson } from './helpers.ts';

interface AccountJson { readonly address: string; readonly owner: string; readonly lamports: string; readonly data: string }
interface SaleJson {
  readonly label: string;
  readonly now: string;
  readonly seller: string;
  readonly mint: string;
  readonly tokenIsToken0: boolean;
  readonly bookedFeesBefore: readonly [string, string];
  readonly slippageBps: number;
  readonly before: { readonly pool: AccountJson; readonly ammConfig: AccountJson; readonly tokenVault: AccountJson; readonly wsolVault: AccountJson; readonly walletTokens: AccountJson };
  readonly tokensIn: string;
  readonly quotedLamports: string;
  readonly tradeFee: string;
  readonly minimumAmountOut: string;
  readonly refusedMinimumAmountOut: string;
  readonly instructions: readonly IxJson[];
  readonly receivedLamports: string;
  readonly transactionBytes: number;
}

const sales = (): readonly SaleJson[] => golden<{ sales: SaleJson[] }>('raydium.json').sales;

function snap(a: AccountJson): AccountSnapshot {
  return { address: new PublicKey(a.address), owner: new PublicKey(a.owner), lamports: BigInt(a.lamports), executable: false, data: fromHex(a.data) };
}

function input(s: SaleJson): PoolSaleInput {
  return {
    cluster: 'default',
    now: BigInt(s.now),
    wallet: new PublicKey(s.seller),
    mint: new PublicKey(s.mint),
    pool: snap(s.before.pool),
    ammConfig: snap(s.before.ammConfig),
    tokenVault: snap(s.before.tokenVault),
    wsolVault: snap(s.before.wsolVault),
    walletTokens: snap(s.before.walletTokens),
    slippageBps: s.slippageBps,
  };
}

test('pool sale: the instructions byte for byte and the SOL to the lamport, as real Raydium did it', () => {
  const all = sales();
  assert.equal(all.length, 4);
  assert.deepEqual([...new Set(all.map((s) => s.tokenIsToken0))].sort(), [false, true], 'the token is token_0 in one pool and token_1 in the other');
  for (const s of all) {
    const plan = planPoolSale(input(s));
    assert.ok(plan.ok, `${s.label}: ${plan.ok ? '' : plan.reason}`);
    assert.equal(plan.tokensIn.toString(), s.tokensIn, `${s.label}: every token held`);
    assert.equal(plan.quotedLamports.toString(), s.receivedLamports, `${s.label}: the quote is the SOL the seller really received`);
    assert.equal(plan.quotedLamports.toString(), s.quotedLamports, `${s.label}: the kit's quote`);
    assert.equal(plan.minLamports.toString(), s.minimumAmountOut, `${s.label}: the 1% limit`);
    assert.equal(plan.minLamports, gm.minOut(plan.quotedLamports, 100));
    // One lamport above this quote was refused by Raydium (ExceededSlippage, 6005).
    assert.equal(BigInt(s.refusedMinimumAmountOut), plan.quotedLamports + 1n);
    assert.deepEqual(plan.instructions.map(ixToJson), s.instructions, `${s.label}: the instructions the sandbox accepted`);
    assert.equal(transactionSize(new PublicKey(s.seller), plan.instructions), s.transactionBytes, `${s.label}: size`);
  }
});

test('pool sale: the fees Raydium books stay in the vault but are not reserves; leaving them in would misprice the sale', () => {
  let booked = 0;
  for (const s of sales()) {
    const pool = decodeRaydiumPool(fromHex(s.before.pool.data));
    assert.deepEqual([pool.bookedFees0.toString(), pool.bookedFees1.toString()], [...s.bookedFeesBefore], s.label);
    const tokenSide = s.tokenIsToken0 ? pool.bookedFees0 : pool.bookedFees1;
    const wsolSide = s.tokenIsToken0 ? pool.bookedFees1 : pool.bookedFees0;
    if (tokenSide + wsolSide === 0n) continue;
    booked += 1;
    // The same sale priced on the raw vault balances: not what the seller received.
    const rate = decodeAmmConfigTradeFeeRate(fromHex(s.before.ammConfig.data));
    const tokenVault = decodeTokenAccount(fromHex(s.before.tokenVault.data)).amount;
    const wsolVault = decodeTokenAccount(fromHex(s.before.wsolVault.data)).amount;
    assert.notEqual(quoteSwapBaseInput(BigInt(s.tokensIn), tokenVault, wsolVault, rate).toString(), s.receivedLamports, s.label);
    assert.equal(quoteSwapBaseInput(BigInt(s.tokensIn), tokenVault - tokenSide, wsolVault - wsolSide, rate).toString(), s.receivedLamports, s.label);
  }
  assert.equal(booked, 2, 'the second sale in each pool came after the first had booked fees');
});

test('pool sale: refused one second before the pool opens, and for a seller with nothing to sell', () => {
  for (const s of sales()) {
    const pool = decodeRaydiumPool(fromHex(s.before.pool.data));
    assert.ok(BigInt(s.now) >= pool.openTime, s.label);
    const early = planPoolSale({ ...input(s), now: pool.openTime - 1n });
    assert.ok(!early.ok && /opens for swaps/.test(early.reason), s.label);
    assert.equal(planPoolSale({ ...input(s), now: pool.openTime }).ok, true, `${s.label}: open from open_time on`);
    assert.equal(planPoolSale({ ...input(s), walletTokens: null }).ok, false);
  }
});
