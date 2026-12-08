// devnet/scripted-run.ts (lib/scripted-run-plan.ts): the run of DESIGN.md 4.6 played on the
// module's arithmetic: the order of the steps, betting open for every bet, half reached
// and observed, the buy-out with settle, YES and its payouts, what each wallet needs, and
// every step refusing what the program would refuse.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import {
  EARLY_BUYS, PAST_HALF_MARGIN, RUN_NAME, RUN_SYMBOL, betStep, bettorNeeds, buyStep, claimStep, defaultBets, fundingShortfalls,
  launchStep, modelScriptedRun, observeStep, runnerNeeds, settleStep, solToPassHalf,
} from '../lib/scripted-run-plan.ts';
import type { RunParams } from '../lib/scripted-run-plan.ts';
import {
  FEE_MARGIN, decodeRentSysvar, defaultRent, launchRent, marketCreationCost, networkFees, positionRent, tokenAccountRent, walletMinimum,
} from '../lib/costs.ts';
import type { RentPrice } from '../lib/costs.ts';
import { MAX_TRANSACTION_BYTES, transactionSize } from '../lib/runtime.ts';
import { fromHex, golden, hex } from './helpers.ts';
import { vectorByLabel } from './script-helpers.ts';

const SOL = 1_000_000_000n;
const config = gm.decodeLaunchpadConfig(fromHex(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data));
/** The sandbox's rent price (its Rent sysvar, as golden.rs recorded it): 5,080 lamports per byte. */
const sandboxRent = decodeRentSysvar(fromHex(golden<{ rentSysvar: string }>('shapes.json').rentSysvar));

function params(bettors: number, rent: RentPrice = sandboxRent): RunParams {
  return {
    cluster: 'devnet', config, runner: Keypair.generate().publicKey, bettors: Array.from({ length: bettors }, () => Keypair.generate().publicKey),
    mint: Keypair.generate().publicKey, uri: '', start: 1_796_000_000n, slippageBps: 100, maxCost: 100n * SOL, rent,
  };
}

test('the run, step by step: launch, purchases, bets, past half, observe, buy-out and settle, migrate, claims', () => {
  const p = params(4);
  const run = modelScriptedRun(p);
  assert.deepEqual(run.steps.map((s) => s.title.split(' ')[0]), ['1.', '2.1', '2.2', '2.3', '3.1', '3.2', '3.3', '3.4', '4.', '5.', '6.', '7.', '9.1', '9.2', '9.3', '9.4']);
  assert.equal(run.finalState, gm.STATE_YES_WON);
  // YES 0.25 + 0.1 against NO 0.25 + 0.1: the YES bettors share the NO pool; the NO bettors get 0.
  assert.deepEqual(run.payouts, [500_000_000n, 0n, 200_000_000n, 0n]);
  assert.equal(run.payouts.reduce((a, b) => a + b, 0n), 700_000_000n);
  for (const s of run.steps) {
    const signers = new Set(s.instructions.flatMap((ix) => ix.keys.filter((k) => k.isSigner).map((k) => k.pubkey.toBase58())));
    const allowed = new Set([s.payer.toBase58(), ...s.extraSigners.map((k) => k.toBase58())]);
    for (const k of signers) assert.ok(allowed.has(k), `${s.title}: unexpected signer`);
    assert.ok(transactionSize(s.payer, s.instructions) <= MAX_TRANSACTION_BYTES, s.title);
  }
  // The launch is signed by the runner and the new mint.
  assert.deepEqual(run.steps[0]?.extraSigners.map((k) => k.toBase58()), [p.mint.toBase58()]);
  // What each wallet needs: the runner's purchases and buy-out, each bettor's stakes, plus
  // rents and fees at the run's rent price.
  const early = EARLY_BUYS.reduce((a, b) => a + b, 0n);
  assert.ok((run.needs[0] ?? 0n) > early + 60n * SOL && (run.needs[0] ?? 0n) < early + 90n * SOL);
  const r = sandboxRent;
  const bettor = (stake: bigint, first: boolean): bigint => stake + positionRent(r) + (first ? marketCreationCost(r) : 0n) + networkFees(2) + walletMinimum(r) + FEE_MARGIN;
  assert.deepEqual(run.needs.slice(1), [bettor(250_000_000n, true), bettor(250_000_000n, false), bettor(100_000_000n, false), bettor(100_000_000n, false)]);
  // At 5,080 lamports per byte: position 1,102,360, market 1,670,400, fees 10,000, wallet minimum 650,240, margin 1,000,000.
  assert.equal(run.needs[2], 250_000_000n + 1_102_360n + 10_000n + 650_240n + 1_000_000n);
  // The runner: every budget it sends (the sol_in of each purchase), the launch's accounts,
  // three token accounts (its own, the one migrate fronts, the pool sale's wSOL), the fees
  // of 11 signatures (8 steps, the launch signed by the new mint too, a migrate retry and
  // the pool sale), a wallet's minimum and the margin.
  const runnerSteps = run.steps.filter((s) => s.payer.equals(p.runner));
  assert.equal(runnerSteps.length, 8);
  let budgets = 0n;
  for (const s of runnerSteps) {
    for (const ix of s.instructions) {
      const data = new Uint8Array(ix.data);
      if (hex(data.subarray(0, 8)) !== gm.INSTRUCTION_DISCRIMINATORS.buy) continue;
      let solIn = 0n;
      for (let i = 15; i >= 8; i--) solIn = (solIn << 8n) | BigInt(data[i] ?? 0);
      budgets += solIn;
    }
  }
  assert.ok(budgets > early + 60n * SOL);
  assert.equal(run.needs[0], runnerNeeds(r, budgets, 11));
  assert.equal(run.needs[0], budgets + launchRent(r) + 3n * tokenAccountRent(r) + networkFees(11) + walletMinimum(r) + FEE_MARGIN);
  assert.deepEqual(fundingShortfalls([run.needs[0] ?? 0n, 0n, ...run.needs.slice(2)], run.needs), [[1, 0n, run.needs[1] ?? 0n]]);
  assert.deepEqual(fundingShortfalls(run.needs, run.needs), []);
  // Two bettors are enough; one is not.
  assert.equal(modelScriptedRun(params(2)).payouts.length, 2);
  assert.throws(() => defaultBets(1), RangeError);
  // A buy-out dearer than allowed stops the run before anything is built for it.
  assert.throws(() => modelScriptedRun({ ...p, maxCost: 10n * SOL }), /buy-out/);
});

test('funding follows the rent price: the cluster\'s when one is read, the stated default otherwise', () => {
  const at = (lamportsPerByte: bigint): RentPrice => ({ lamportsPerByte, threshold: 1, source: 'cluster' });
  const devnet = modelScriptedRun(params(2, at(2_575n)));
  const mainnet = modelScriptedRun(params(2, at(5_080n)));
  const assumed = modelScriptedRun(params(2, defaultRent()));
  assert.equal(defaultRent().lamportsPerByte, 6_960n);
  for (const i of [0, 1, 2]) {
    assert.ok((devnet.needs[i] ?? 0n) < (mainnet.needs[i] ?? 0n), `wallet ${i}: devnet's lower rent, a smaller need`);
    assert.ok((mainnet.needs[i] ?? 0n) < (assumed.needs[i] ?? 0n), `wallet ${i}: the default is above both clusters' prices`);
  }
  // A second bettor's need is its stake plus rent-priced items: half the rent, half of those items.
  const rentPart = (need: bigint | undefined): bigint => (need ?? 0n) - 250_000_000n - networkFees(2) - FEE_MARGIN;
  assert.equal(rentPart(mainnet.needs[2]), (89n + 128n + 128n) * 5_080n);
  assert.equal(rentPart(devnet.needs[2]), (89n + 128n + 128n) * 2_575n);
  assert.equal(bettorNeeds(at(5_080n), 0n, false), (89n + 128n + 128n) * 5_080n + networkFees(2) + FEE_MARGIN);
});

test('the purchase past half: the smallest budget that leaves half minus 10 million tokens', () => {
  let r = gm.initialReserves();
  for (const sol of EARLY_BUYS) r = gm.quoteBuy(r, sol, config.feeBps).reservesAfter;
  assert.ok(r.realToken > gm.MIN_TOKENS_LEFT);
  const sol = solToPassHalf(r, config.feeBps);
  const target = gm.MIN_TOKENS_LEFT - PAST_HALF_MARGIN;
  assert.ok(gm.quoteBuy(r, sol, config.feeBps).reservesAfter.realToken <= target);
  assert.ok(gm.quoteBuy(r, sol - 1n, config.feeBps).reservesAfter.realToken > target);
  assert.equal(gm.quoteBuy(r, sol, config.feeBps).completes, false);
  // Already past: nothing to buy.
  assert.equal(solToPassHalf({ realSol: 50n * SOL, realToken: target }, config.feeBps), 0n);
});

test('each step refuses what the program would refuse', () => {
  const curveA = gm.decodeBondingCurve(fromHex(vectorByLabel('A: new, nothing bought').data));
  const halfCurve = gm.decodeBondingCurve(fromHex(vectorByLabel('A: half sold, just under half unsold').data));
  const me = Keypair.generate().publicKey;
  // Purchases before the bets must keep betting open, and never sell out.
  assert.equal(buyStep('devnet', me, curveA.mint, gm.reservesOf(curveA), 100, 30n * SOL, 100, true).ok, false);
  assert.equal(buyStep('devnet', me, curveA.mint, gm.reservesOf(curveA), 100, 200n * SOL, 100, false).ok, false);
  const ok = buyStep('devnet', me, curveA.mint, gm.reservesOf(curveA), 100, 2n * SOL, 100, true);
  assert.ok(ok.ok);
  const q = gm.quoteBuy(gm.reservesOf(curveA), 2n * SOL, 100);
  assert.deepEqual(ok.instructions, gm.buildBuyInstructions({ cluster: 'devnet', buyer: me, mint: curveA.mint, solIn: 2n * SOL, minTokensOut: gm.minOut(q.tokensOut, 100) }));
  // A bet past half is refused with the program's code.
  const late = betStep('devnet', me, { market: null, curve: halfCurve, config, now: halfCurve.createdAt + 60n, position: null, side: 1, amount: 50_000_000n }, halfCurve.mint);
  assert.ok(!late.ok && /6006/.test(late.reason));
  // observe only when it sets half_sold_seen; settle only when it succeeds; claim only after settlement.
  const market = gm.decodeMarket(fromHex(vectorByLabel('A: open, YES side exactly 1 SOL').data));
  assert.equal(observeStep('devnet', { market, curve: curveA, config, now: curveA.createdAt + 60n }).ok, false);
  assert.equal(observeStep('devnet', { market, curve: halfCurve, config, now: curveA.createdAt + 60n }).ok, true);
  assert.equal(settleStep('devnet', { market, curve: curveA, config, now: curveA.createdAt + 60n }).ok, false);
  const position = gm.decodePosition(fromHex(vectorByLabel('A bettor 1: both sides').data));
  assert.equal(claimStep('devnet', position.owner, market, position).ok, false);
  const settled = gm.decodeMarket(fromHex(vectorByLabel('A: settled, YES won').data));
  const c = claimStep('devnet', position.owner, settled, position);
  assert.ok(c.ok && c.amount === gm.claimAmountOf(settled, position));
  assert.equal(claimStep('devnet', me, settled, position).ok, false);
});

test('the run can name its token (the devnet demo of 7 December 2026 was "Demo 1", DEMO); the default stays "Demo run"', () => {
  const p = params(4);
  const named = modelScriptedRun({ ...p, name: 'Demo 1', symbol: 'DEMO' });
  const plain = modelScriptedRun(p);
  const launchIx = (run: typeof plain) => run.steps[0]?.instructions[1];
  assert.deepEqual(launchIx(named), gm.buildCreateTokenInstruction({ cluster: 'devnet', creator: p.runner, mint: p.mint, name: 'Demo 1', symbol: 'DEMO', uri: '' }));
  assert.deepEqual(launchIx(plain), gm.buildCreateTokenInstruction({ cluster: 'devnet', creator: p.runner, mint: p.mint, name: RUN_NAME, symbol: RUN_SYMBOL, uri: '' }));
  assert.deepEqual(launchStep('devnet', p.runner, p.mint, '', 'Demo 1', 'DEMO'), named.steps[0]?.instructions);
  // Everything but the launch is the same run.
  assert.deepEqual(named.steps.slice(1).map((s) => s.instructions), plain.steps.slice(1).map((s) => s.instructions));
  assert.deepEqual(named.needs, plain.needs);
});

test('devnet, 7 December 2026: at 2,575 lamports per byte the costs the run paid are the model to the lamport', () => {
  const devnet: RentPrice = { lamportsPerByte: 2_575n, threshold: 1, source: 'cluster' };
  // The launch: the runner went from 90 SOL to 89.98501517 SOL (two signatures, 10,000 lamports).
  assert.equal(launchRent(devnet) + networkFees(2), 90n * SOL - 89_985_015_170n);
  // The first bet of 0.25 SOL: the bettor went from 0.5 SOL to 0.247765825 SOL.
  assert.equal(250_000_000n + marketCreationCost(devnet) + positionRent(devnet) + networkFees(1), 500_000_000n - 247_765_825n);
});
