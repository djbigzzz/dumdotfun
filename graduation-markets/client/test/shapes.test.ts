// The scripts' multi-instruction transactions against the sandbox (golden/shapes.json,
// written by tests-svm/tests/golden.rs): "create_token + 0.05 SOL on YES and on NO" (the
// demo launch), "buy what is left + settle" (the buy-out) and `migrate`, each run there many
// times on different mints. The scripts must build exactly the transactions the sandbox ran,
// of the same size, and ask for compute units by a stated rule: the largest use measured,
// times 1.5, rounded up to the next 50,000.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PublicKey } from '@solana/web3.js';
import type { TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { MIGRATE_COMPUTE_UNITS } from '../lib/crank-plan.ts';
import { BUY_OUT_COMPUTE_UNITS, LAUNCH_COMPUTE_UNITS, launchInstructions, planBuyOut } from '../lib/demo-plan.ts';
import type { MarketPosition } from '../lib/demo-plan.ts';
import { launchStep } from '../lib/scripted-run-plan.ts';
import { MAX_TRANSACTION_BYTES, transactionSize } from '../lib/runtime.ts';
import { fromHex, golden, ixToJson } from './helpers.ts';
import type { IxJson } from './helpers.ts';

interface Measured { readonly label: string; readonly computeUnitLimit: number; readonly computeUnits: number; readonly transactionBytes: number }
interface LaunchJson extends Measured {
  readonly wallet: string; readonly mint: string; readonly name: string; readonly symbol: string; readonly uri: string;
  readonly instructions: readonly IxJson[];
}
interface BuyOutJson extends Measured {
  readonly wallet: string; readonly mint: string; readonly budget: string; readonly tokensOut: string; readonly tokenAccountExisted: boolean;
  readonly state: { readonly now: string; readonly curve: string; readonly config: string; readonly market: string | null };
  readonly positions: readonly { readonly address: string; readonly data: string | null }[];
  readonly instructions: readonly IxJson[];
}
interface ShapesJson {
  readonly scriptsLimits: { readonly launch: number; readonly buyOut: number; readonly migrate: number };
  readonly launches: readonly LaunchJson[];
  readonly buyOuts: readonly BuyOutJson[];
  readonly migrations: readonly Measured[];
}

const shapes = (): ShapesJson => golden<ShapesJson>('shapes.json');
const SOL = 1_000_000_000n;

/** The stated rule: the largest measured use times 1.5, rounded up to the next 50,000. */
function limitFor(rows: readonly Measured[]): number {
  const most = Math.max(...rows.map((r) => r.computeUnits));
  return Math.ceil((most * 1.5) / 50_000) * 50_000;
}

function first(ixs: readonly TransactionInstruction[]): TransactionInstruction {
  const ix = ixs[0];
  if (ix === undefined) throw new Error('no instruction');
  return ix;
}

test('create_token + two bets: the demo launch the sandbox ran, byte for byte, and its limit from the measurements', () => {
  const s = shapes();
  assert.ok(s.launches.length >= 16);
  for (const l of s.launches) {
    const wallet = new PublicKey(l.wallet);
    const ixs = launchInstructions('default', wallet, new PublicKey(l.mint), l.name, l.symbol, l.uri);
    assert.deepEqual(ixs.slice(1).map(ixToJson), l.instructions.slice(1), `${l.label}: create_token and the two bets`);
    assert.deepEqual(ixToJson(first(ixs)), ixToJson(gm.buildSetComputeUnitLimitInstruction(LAUNCH_COMPUTE_UNITS)));
    if (l.computeUnitLimit === LAUNCH_COMPUTE_UNITS) assert.deepEqual(ixs.map(ixToJson), l.instructions, `${l.label}: the whole transaction`);
    assert.equal(transactionSize(wallet, ixs), l.transactionBytes, `${l.label}: size`);
    assert.ok(l.transactionBytes <= MAX_TRANSACTION_BYTES);
    assert.ok(l.computeUnits <= LAUNCH_COMPUTE_UNITS / 1.5, `${l.label}: ${l.computeUnits} units`);
  }
  assert.equal(LAUNCH_COMPUTE_UNITS, limitFor(s.launches));
  assert.equal(s.scriptsLimits.launch, LAUNCH_COMPUTE_UNITS, 'the limit golden.rs sent is the scripts\' limit');
  assert.ok(s.launches.some((l) => l.computeUnitLimit === LAUNCH_COMPUTE_UNITS), 'sent once with the scripts\' limit, and accepted');
  // The longest link the launchpad takes (200 bytes) still fits in one transaction.
  assert.ok(s.launches.some((l) => new TextEncoder().encode(l.uri).length === gm.MAX_URI_BYTES));
  // The scripted run's launch is create_token alone under the same limit.
  const run = launchStep('default', new PublicKey(s.launches[0]?.wallet ?? ''), new PublicKey(s.launches[0]?.mint ?? ''), '');
  assert.deepEqual(ixToJson(first(run)), ixToJson(gm.buildSetComputeUnitLimitInstruction(LAUNCH_COMPUTE_UNITS)));
});

test('buy what is left + settle: the buy-out the sandbox ran, byte for byte, and its limit from the measurements', () => {
  const s = shapes();
  assert.ok(s.buyOuts.length >= 12);
  assert.ok(s.buyOuts.some((b) => b.tokenAccountExisted) && s.buyOuts.some((b) => !b.tokenAccountExisted), 'with and without the buyer\'s token account');
  for (const b of s.buyOuts) {
    const wallet = new PublicKey(b.wallet);
    const config = gm.decodeLaunchpadConfig(fromHex(b.state.config));
    const curve = gm.decodeBondingCurve(fromHex(b.state.curve));
    const market = b.state.market === null ? null : gm.decodeMarket(fromHex(b.state.market));
    const positions: MarketPosition[] = [];
    for (const p of b.positions) if (p.data !== null) positions.push({ address: new PublicKey(p.address), position: gm.decodePosition(fromHex(p.data)) });
    assert.equal(positions.length, 2, 'two other wallets bet on each of these markets');
    const base = { cluster: 'default' as const, now: BigInt(b.state.now), config, wallet, curve, market, marketPositions: positions, maxCost: 100n * SOL };
    // The demo launcher's rule refuses these: other wallets hold positions (E-4).
    const demo = planBuyOut({ ...base, allowedOwners: [wallet] });
    assert.ok(!demo.ok && /holds a position in this market/.test(demo.reason), b.label);
    // As the scripted run plans it, with its bettors allowed: the transaction the sandbox ran.
    const plan = planBuyOut({ ...base, allowedOwners: [wallet, ...positions.map((p) => p.position.owner)] });
    assert.ok(plan.ok, plan.ok ? '' : `${b.label}: ${plan.reason}`);
    assert.equal(plan.quote.budget.toString(), b.budget, `${b.label}: budget`);
    assert.equal(plan.quote.tokensOut.toString(), b.tokensOut, `${b.label}: every token left`);
    assert.equal(plan.settleState, gm.STATE_YES_WON, `${b.label}: settle in the same transaction`);
    assert.deepEqual(plan.instructions.slice(1).map(ixToJson), b.instructions.slice(1), `${b.label}: purchase and settle`);
    if (b.computeUnitLimit === BUY_OUT_COMPUTE_UNITS) assert.deepEqual(plan.instructions.map(ixToJson), b.instructions, `${b.label}: the whole transaction`);
    assert.equal(transactionSize(wallet, plan.instructions), b.transactionBytes, `${b.label}: size`);
    assert.ok(b.computeUnits <= BUY_OUT_COMPUTE_UNITS / 1.5, `${b.label}: ${b.computeUnits} units`);
  }
  assert.equal(BUY_OUT_COMPUTE_UNITS, limitFor(s.buyOuts));
  assert.equal(s.scriptsLimits.buyOut, BUY_OUT_COMPUTE_UNITS);
  assert.ok(s.buyOuts.some((b) => b.computeUnitLimit === BUY_OUT_COMPUTE_UNITS), 'sent once with the scripts\' limit, and accepted');
});

test('migrate: INTEGRATION.md\'s 400,000 units are more than the 1.5 times margin over what the sandbox measured', () => {
  const s = shapes();
  assert.equal(s.migrations.length, 2);
  assert.equal(MIGRATE_COMPUTE_UNITS, s.scriptsLimits.migrate);
  for (const m of s.migrations) {
    assert.equal(m.computeUnitLimit, MIGRATE_COMPUTE_UNITS);
    assert.ok(m.computeUnits * 1.5 <= MIGRATE_COMPUTE_UNITS, `${m.label}: ${m.computeUnits} units`);
    assert.ok(m.transactionBytes <= MAX_TRANSACTION_BYTES);
  }
});
