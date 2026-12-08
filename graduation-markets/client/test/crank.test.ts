// The crank's decisions (lib/crank-plan.ts) against the golden account bytes: every
// settle and observe check the sandbox recorded, every row of the settle table of
// DESIGN.md 2.6 (golden states moved by byte edits), the marks, the 5-second window,
// migrate and its second attempt after 6030. The crank never claims.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import {
  FAST_LOOKAHEAD_SECONDS, FAST_WATCH_SLACK_SECONDS, MIGRATE_COMPUTE_UNITS, actionKey, backoffAfterFailure, crankInstructions,
  fastWindow, isBackedOff, migrateRetry, needsFastWatch, openMarketFilters, planCrankPass, soldOutCurveFilters, tickKind,
} from '../lib/crank-plan.ts';
import type { CrankAction, CrankPassInput } from '../lib/crank-plan.ts';
import { matchesFilters, programFailure } from '../lib/runtime.ts';
import type { AccountSnapshot } from '../lib/runtime.ts';
import { fromHex, golden, hex, ixToJson } from './helpers.ts';
import type { IxJson } from './helpers.ts';
import {
  CLUSTER, LAUNCHPAD_ID, GM_ID, configSnap, curveMap, curveSnap, editConfig, editCurve, editMarket, marketSnap, rules,
  vectorByLabel,
} from './script-helpers.ts';
import type { RuleRow } from './script-helpers.ts';

const payer = new PublicKey('82ZPCEdmA4xPxcVkKBZMkrtkffzkmrGFcJcJzTWnuL76');

function inputFor(row: RuleRow): CrankPassInput {
  const curve = curveSnap(row.state.curve);
  return {
    cluster: CLUSTER,
    now: BigInt(row.state.now),
    config: configSnap(row.state.config),
    markets: row.state.market === null ? [] : [marketSnap(row.state.market)],
    curves: curveMap(curve),
    soldOutCurves: [],
  };
}

function one(input: CrankPassInput): CrankAction | null {
  const plan = planCrankPass(input);
  assert.equal(plan.configError, null);
  assert.ok(plan.actions.length <= 1, 'one market gives at most one action');
  return plan.actions[0] ?? null;
}

test('every golden settle check: the crank settles exactly when the program accepted settle, with its state', () => {
  const rows = rules().settleChecks;
  assert.equal(rows.length, 21);
  for (const row of rows) {
    const action = one(inputFor(row));
    if (row.result.accepted) {
      assert.equal(action?.kind, 'settle', row.label);
      assert.equal(action?.kind === 'settle' ? action.state : -1, row.result.state, row.label);
      assert.ok(action !== null && action.mint.equals(new PublicKey(row.mint)), row.label);
    } else {
      assert.notEqual(action?.kind, 'settle', row.label);
    }
  }
});

test('every golden observe check: observe exactly when the program set a mark and settle would not succeed', () => {
  const rows = rules().observeChecks;
  assert.equal(rows.length, 10);
  for (const row of rows) {
    const input = inputFor(row);
    const action = one(input);
    const market = row.state.market === null ? null : gm.decodeMarket(fromHex(row.state.market));
    const settle = market === null ? null : gm.settleOutcome({
      market, curve: gm.decodeBondingCurve(fromHex(row.state.curve)), config: gm.decodeLaunchpadConfig(fromHex(row.state.config)), now: BigInt(row.state.now),
    });
    if (settle !== null && settle.accepted) {
      assert.equal(action?.kind, 'settle', row.label);
    } else if (row.result.accepted) {
      assert.equal(action?.kind, 'observe', row.label);
      if (action?.kind === 'observe') {
        assert.equal(action.halfSoldSeen, row.result.halfSoldSeen, row.label);
        assert.equal(action.haltSeen, row.result.haltSeen, row.label);
      }
    } else {
      assert.equal(action, null, row.label);
    }
  }
});

// A two-sided open market of the golden "B" sandbox, moved along the settle table. B was
// created before OLD_LIMIT_BEFORE, so its limit is 24 hours (the table names below say so).
function tableBase() {
  const row = rules().settleChecks.find((r) => r.label === 'B: betting over, two-sided, 24 hours not over');
  assert.ok(row !== undefined && row.state.market !== null);
  const market = marketSnap(row.state.market);
  const m = gm.decodeMarket(market.data);
  assert.ok(m.yesPool > 0n && m.noPool > 0n && m.state === 0 && !m.halfSoldSeen && !m.haltSeen);
  assert.equal(gm.outcomeSeconds(m.createdAt), gm.OLD_OUTCOME_SECONDS, 'B is an old token');
  const curve = curveSnap(row.state.curve);
  const c = gm.decodeBondingCurve(curve.data);
  assert.equal(c.completedAt, 0n);
  assert.ok(c.realTokenReserves >= gm.MIN_TOKENS_LEFT);
  const config = configSnap(row.state.config);
  assert.equal(gm.showsHalt(gm.decodeLaunchpadConfig(config.data), m.createdAt), false);
  const t = gm.marketTimes(m.createdAt);
  return { market, curve, config, createdAt: m.createdAt, t };
}

function decide(market: AccountSnapshot, curve: AccountSnapshot, config: AccountSnapshot, now: bigint): CrankAction | null {
  return one({ cluster: CLUSTER, now, config, markets: [market], curves: curveMap(curve), soldOutCurves: [] });
}

function settledAs(action: CrankAction | null): number | null {
  return action?.kind === 'settle' ? action.state : null;
}

test('settle table line 1: one side only and betting over -> cancelled (3), for each way betting ends', () => {
  const b = tableBase();
  const oneSided = editMarket(b.market, { noPool: 0n });
  const early = b.createdAt + 600n;
  // Betting still open: TooEarly, nothing to mark either.
  assert.equal(decide(oneSided, b.curve, b.config, early), null);
  // 6 hours over.
  assert.equal(settledAs(decide(oneSided, b.curve, b.config, b.t.bettingClosesAt)), 3);
  assert.equal(decide(oneSided, b.curve, b.config, b.t.bettingClosesAt - 1n), null);
  // Sold out (even after the deadline: line 1 comes first).
  assert.equal(settledAs(decide(oneSided, editCurve(b.curve, { completedAt: early, realTokenReserves: 0n, complete: true }), b.config, early)), 3);
  // half_sold_seen, halt_seen.
  assert.equal(settledAs(decide(editMarket(oneSided, { halfSoldSeen: true }), b.curve, b.config, early)), 3);
  assert.equal(settledAs(decide(editMarket(oneSided, { haltSeen: true }), b.curve, b.config, early)), 3);
  // The other side empty instead.
  assert.equal(settledAs(decide(editMarket(b.market, { yesPool: 0n }), b.curve, b.config, b.t.bettingClosesAt)), 3);
  // A curve under half with no mark yet: settle reads the marks as stored, so it observes first.
  const underHalf = editCurve(b.curve, { realTokenReserves: gm.MIN_TOKENS_LEFT - 1n });
  const first = decide(oneSided, underHalf, b.config, early);
  assert.equal(first?.kind, 'observe');
  // A halt shown by the settings, no mark yet: observe, then line 1.
  const held = editConfig(b.config, { graduationHoldUntil: early + 3600n });
  assert.equal(decide(oneSided, b.curve, held, early)?.kind, 'observe');
});

test('settle table line 2: a sell-out before the deadline -> YES (1), whatever halts were seen', () => {
  const b = tableBase();
  for (const completedAt of [b.createdAt + 1n, b.t.deadline - 1n]) {
    const soldOut = editCurve(b.curve, { completedAt, realTokenReserves: 0n, complete: true });
    assert.equal(settledAs(decide(b.market, soldOut, b.config, completedAt)), 1);
    assert.equal(settledAs(decide(editMarket(b.market, { haltSeen: true }), soldOut, b.config, completedAt + 10n)), 1);
    const paused = editConfig(b.config, { pausedAt: completedAt, paused: true });
    assert.equal(settledAs(decide(b.market, soldOut, paused, b.t.settleNoFrom + 100n)), 1);
  }
});

test('settle table line 3: 24 hours and 60 seconds over and a halt -> cancelled (4), by mark or by the settings', () => {
  const b = tableBase();
  assert.equal(settledAs(decide(editMarket(b.market, { haltSeen: true }), b.curve, b.config, b.t.settleNoFrom)), 4);
  const paused = editConfig(b.config, { pausedAt: b.createdAt + 100n, paused: true });
  assert.equal(settledAs(decide(b.market, b.curve, paused, b.t.settleNoFrom)), 4);
  const held = editConfig(b.config, { graduationHoldUntil: b.createdAt + 1n });
  assert.equal(settledAs(decide(b.market, b.curve, held, b.t.settleNoFrom)), 4);
  // A sell-out exactly at the deadline is no YES, so the halt cancels.
  const late = editCurve(b.curve, { completedAt: b.t.deadline, realTokenReserves: 0n, complete: true });
  assert.equal(settledAs(decide(b.market, late, paused, b.t.settleNoFrom)), 4);
});

test('settle table line 4: 24 hours and 60 seconds over, no halt -> NO (2); a sell-out at the deadline or later is NO', () => {
  const b = tableBase();
  assert.equal(settledAs(decide(b.market, b.curve, b.config, b.t.settleNoFrom)), 2);
  assert.equal(settledAs(decide(b.market, b.curve, b.config, b.t.settleNoFrom + 86_400n * 30n)), 2);
  for (const completedAt of [b.t.deadline, b.t.deadline + 3_600n]) {
    const soldLate = editCurve(b.curve, { completedAt, realTokenReserves: 0n, complete: true });
    assert.equal(settledAs(decide(b.market, soldLate, b.config, b.t.settleNoFrom)), 2);
  }
  // A curve 99.9% sold when the 24 hours end.
  const almost = editCurve(b.curve, { realTokenReserves: gm.CURVE_SUPPLY / 1000n });
  assert.equal(settledAs(decide(editMarket(b.market, { halfSoldSeen: true }), almost, b.config, b.t.settleNoFrom)), 2);
});

test('settle table line 5: otherwise TooEarly -> nothing sent (and no mark to set)', () => {
  const b = tableBase();
  for (const now of [b.createdAt + 1n, b.t.bettingClosesAt, b.t.deadline, b.t.settleNoFrom - 1n]) {
    assert.equal(decide(b.market, b.curve, b.config, now), null, `at ${now}`);
  }
});

test('marks: observe sets half_sold_seen under half and halt_seen during a halt, once', () => {
  const b = tableBase();
  const now = b.createdAt + 600n;
  const underHalf = editCurve(b.curve, { realTokenReserves: gm.MIN_TOKENS_LEFT - 1n });
  assert.deepEqual(pick(decide(b.market, underHalf, b.config, now)), { kind: 'observe', half: true, halt: false });
  // Exactly half unsold: nothing to mark.
  assert.equal(decide(b.market, editCurve(b.curve, { realTokenReserves: gm.MIN_TOKENS_LEFT }), b.config, now), null);
  // Mark already set: nothing.
  assert.equal(decide(editMarket(b.market, { halfSoldSeen: true }), underHalf, b.config, now), null);
  const paused = editConfig(b.config, { pausedAt: now, paused: true });
  assert.deepEqual(pick(decide(b.market, b.curve, paused, now)), { kind: 'observe', half: false, halt: true });
  assert.deepEqual(pick(decide(b.market, underHalf, paused, now)), { kind: 'observe', half: true, halt: true });
  // A pause that began before the token was created shows no halt.
  assert.equal(decide(b.market, b.curve, editConfig(b.config, { pausedAt: b.createdAt - 1n }), now), null);
  // After a sell-out, a halt is no longer marked.
  const soldOut = editCurve(b.curve, { completedAt: now, realTokenReserves: 0n, complete: true });
  assert.equal(settledAs(decide(b.market, soldOut, paused, now)), 1);
});

function pick(action: CrankAction | null) {
  return action?.kind === 'observe' ? { kind: action.kind, half: action.halfSoldSeen, halt: action.haltSeen } : action;
}

test('the 5-second window: two-sided open markets from two minutes before the deadline until settle can record NO', () => {
  const b = tableBase();
  const m = gm.decodeMarket(b.market.data);
  const w = fastWindow(m.createdAt);
  assert.equal(w.from, b.t.deadline - 120n);
  assert.equal(w.until, b.t.deadline + 60n);
  assert.equal(needsFastWatch(m, w.from - FAST_LOOKAHEAD_SECONDS - 1n), false);
  assert.equal(needsFastWatch(m, w.from - FAST_LOOKAHEAD_SECONDS), true);
  assert.equal(needsFastWatch(m, w.from), true);
  assert.equal(needsFastWatch(m, b.t.deadline), true);
  assert.equal(needsFastWatch(m, w.until), true);
  assert.equal(needsFastWatch(m, w.until + FAST_WATCH_SLACK_SECONDS), true);
  assert.equal(needsFastWatch(m, w.until + FAST_WATCH_SLACK_SECONDS + 1n), false);
  // One side empty, or settled: never.
  assert.equal(needsFastWatch(gm.decodeMarket(editMarket(b.market, { noPool: 0n }).data), b.t.deadline), false);
  assert.equal(needsFastWatch(gm.decodeMarket(editMarket(b.market, { state: 2 }).data), b.t.deadline), false);
  // The plan lists it, and the loop ticks every 5 seconds while the list is not empty.
  const plan = planCrankPass({ cluster: CLUSTER, now: b.t.deadline - 100n, config: b.config, markets: [b.market], curves: curveMap(b.curve), soldOutCurves: [] });
  assert.deepEqual(plan.watch.map((a) => a.toBase58()), [b.market.address.toBase58()]);
  assert.equal(planCrankPass({ cluster: CLUSTER, now: b.createdAt + 600n, config: b.config, markets: [b.market], curves: curveMap(b.curve), soldOutCurves: [] }).watch.length, 0);
  assert.equal(tickKind(0, null, 0), 'full');
  assert.equal(tickKind(29_999, 0, 0), 'idle');
  assert.equal(tickKind(5_000, 0, 1), 'fast');
  assert.equal(tickKind(30_000, 0, 1), 'full');
});

test('in the window: a hold raised in the last seconds is marked at once, so a release cannot turn it into NO', () => {
  const b = tableBase();
  const now = b.t.deadline - 10n;
  const held = editConfig(b.config, { graduationHoldUntil: now + 3_600n });
  assert.deepEqual(pick(decide(b.market, b.curve, held, now)), { kind: 'observe', half: false, halt: true });
  // With the mark stored, a released hold still cancels at deadline + 60.
  const marked = editMarket(b.market, { haltSeen: true });
  const released = editConfig(b.config, { graduationHoldUntil: 0n });
  assert.equal(settledAs(decide(marked, b.curve, released, b.t.settleNoFrom)), 4);
});

test('migrate: sold out and not migrated -> migrate with 400,000 compute units, byte for byte the golden vector', () => {
  const config = configSnap(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data);
  const soldOut = curveSnap(vectorByLabel('A: sold out').data);
  const migrated = curveSnap(vectorByLabel('A: migrated to Raydium').data);
  const inOne = curveSnap(vectorByLabel('sold out in one purchase').data);
  const now = 1_795_400_000n;
  const plan = planCrankPass({ cluster: CLUSTER, now, config, markets: [], curves: new Map(), soldOutCurves: [soldOut, migrated, inOne] });
  assert.deepEqual(plan.actions.map((a) => a.kind), ['migrate', 'migrate']);
  const golden_ = golden<{ kind: string; inputs: { mint: string; payer: string }; instructions: IxJson[]; sentWith: IxJson[] }[]>('instructions.json');
  const vector = golden_.find((v) => v.kind === 'migrate');
  assert.ok(vector !== undefined);
  const action = plan.actions.find((a) => a.mint.toBase58() === vector.inputs.mint);
  assert.ok(action !== undefined);
  const ixs = crankInstructions(CLUSTER, new PublicKey(vector.inputs.payer), action);
  assert.deepEqual(ixs.map(ixToJson), [...vector.sentWith, ...vector.instructions].map(normal));
  assert.equal(MIGRATE_COMPUTE_UNITS, 400_000);
  // While the launchpad is paused, migrate waits (the launchpad would refuse it).
  const paused = editConfig(config, { paused: true, pausedAt: now - 10n });
  const p2 = planCrankPass({ cluster: CLUSTER, now, config: paused, markets: [], curves: new Map(), soldOutCurves: [soldOut] });
  assert.equal(p2.actions.length, 0);
  assert.match(p2.notes.join('\n'), /paused/);
  // A graduation hold does not stop migrate.
  const held = editConfig(config, { graduationHoldUntil: now + 100n });
  assert.equal(planCrankPass({ cluster: CLUSTER, now, config: held, markets: [], curves: new Map(), soldOutCurves: [soldOut] }).actions.length, 1);
  // A re-opened old curve (complete false again) or one with tokens left is not migrated.
  const reopened = editCurve(soldOut, { complete: false, realTokenReserves: 1n });
  assert.equal(planCrankPass({ cluster: CLUSTER, now, config, markets: [], curves: new Map(), soldOutCurves: [reopened] }).actions.length, 0);
});

function normal(ix: IxJson): IxJson {
  return { programId: ix.programId, data: ix.data, keys: ix.keys.map((k) => ({ pubkey: k.pubkey, isSigner: k.isSigner, isWritable: k.isWritable })) };
}

test('migrate again with the fallback tier only after 6030 from the launchpad, and only with Config.fallback_amm_config', () => {
  const configBytes = configSnap(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data);
  const noFallback = gm.decodeLaunchpadConfig(configBytes.data);
  const tier8 = gm.raydiumAmmConfigAddress(CLUSTER, 8);
  const withFallback = gm.decodeLaunchpadConfig(editConfig(configBytes, { fallbackAmmConfig: tier8 }).data);
  const launchpad = LAUNCHPAD_ID.toBase58();
  const f6030 = { instruction: 1, code: 6030, program: launchpad };

  const r = migrateRetry(f6030, withFallback, CLUSTER);
  assert.ok(r.retry && r.alternative.equals(tier8));
  assert.equal(migrateRetry(f6030, noFallback, CLUSTER).retry, false);
  // A fallback equal to the first tier counts as none.
  const same = gm.decodeLaunchpadConfig(editConfig(configBytes, { fallbackAmmConfig: noFallback.raydiumAmmConfig }).data);
  assert.equal(migrateRetry(f6030, same, CLUSTER).retry, false);
  // Other codes, another instruction, another program: no second attempt.
  for (const f of [{ ...f6030, code: 6007 }, { ...f6030, code: 6024 }, { ...f6030, code: 6029 }, { ...f6030, instruction: 0 }, { ...f6030, program: gm.raydiumProgramId(CLUSTER).toBase58() }, null]) {
    assert.equal(migrateRetry(f, withFallback, CLUSTER).retry, false, JSON.stringify(f));
  }
  // Unknown instruction or program (the confirmation does not say) still retries on 6030.
  assert.equal(migrateRetry({ instruction: null, code: 6030, program: null }, withFallback, CLUSTER).retry, true);

  // The error is read from each form web3.js gives it.
  assert.deepEqual(programFailure({ InstructionError: [1, { Custom: 6030 }] }), { instruction: 1, code: 6030, program: null });
  assert.deepEqual(
    programFailure(new Error('Transaction simulation failed: Error processing Instruction 1: custom program error: 0x178e'), [
      `Program ${launchpad} invoke [1]`,
      'Program log: AnchorError occurred. Error Code: FallbackRequired. Error Number: 6030.',
      `Program ${launchpad} failed: custom program error: 0x178e`,
    ]),
    { instruction: 1, code: 6030, program: launchpad },
  );
  // With a CPI the first "failed" line is the innermost program.
  const raydium = gm.raydiumProgramId(CLUSTER).toBase58();
  const cpi = programFailure(new Error('Error processing Instruction 1: custom program error: 0x178e'), [
    `Program ${raydium} failed: custom program error: 0x178e`, `Program ${launchpad} failed: custom program error: 0x178e`,
  ]);
  assert.equal(cpi?.program, raydium);
  assert.equal(migrateRetry(cpi, withFallback, CLUSTER).retry, false);
  assert.equal(programFailure({ InstructionError: [1, 'InvalidAccountData'] }), null);
  assert.equal(programFailure('blockhash not found'), null);

  // The second attempt puts exactly the fallback in the alternative slot; nothing else changes.
  const mint = gm.decodeBondingCurve(fromHex(vectorByLabel('A: sold out').data)).mint;
  const action: CrankAction = { kind: 'migrate', mint, curve: gm.bondingCurveAddress(CLUSTER, mint), ammConfig: noFallback.raydiumAmmConfig };
  const first = crankInstructions(CLUSTER, payer, action);
  const second = crankInstructions(CLUSTER, payer, action, tier8);
  const a = first[1]?.keys ?? [];
  const b2 = second[1]?.keys ?? [];
  assert.equal(a.length, 26);
  for (let i = 0; i < 26; i++) {
    if (i === 23) {
      assert.ok(a[i]?.pubkey.equals(LAUNCHPAD_ID), 'no fallback: the program id in the slot');
      assert.ok(b2[i]?.pubkey.equals(tier8), 'retry: the fallback in the slot');
    } else {
      assert.ok(a[i]?.pubkey.equals(b2[i]?.pubkey ?? PublicKey.default), `account ${i} unchanged`);
    }
  }
  assert.ok(b2[10]?.pubkey.equals(noFallback.raydiumAmmConfig), 'amm_config stays Config.raydium_amm_config');
});

test('accounts that fail the programs\' checks are never acted on', () => {
  const b = tableBase();
  const now = b.t.settleNoFrom;
  // The Config at another address, or owned by another program: nothing at all is sent.
  const wrongOwner = { ...b.config, owner: GM_ID };
  assert.match(planCrankPass({ cluster: CLUSTER, now, config: wrongOwner, markets: [b.market], curves: curveMap(b.curve), soldOutCurves: [] }).configError ?? '', /not owned/);
  const wrongAddress = { ...b.config, address: Keypair.generate().publicKey };
  assert.notEqual(planCrankPass({ cluster: CLUSTER, now, config: wrongAddress, markets: [b.market], curves: curveMap(b.curve), soldOutCurves: [] }).configError, null);
  assert.notEqual(planCrankPass({ cluster: CLUSTER, now, config: null, markets: [b.market], curves: curveMap(b.curve), soldOutCurves: [] }).configError, null);
  // A market owned by another program, or not at its mint's address.
  for (const m of [{ ...b.market, owner: LAUNCHPAD_ID }, { ...b.market, address: Keypair.generate().publicKey }]) {
    const plan = planCrankPass({ cluster: CLUSTER, now, config: b.config, markets: [m], curves: curveMap(b.curve), soldOutCurves: [] });
    assert.equal(plan.actions.length, 0);
    assert.equal(plan.notes.length, 1);
  }
  // A curve that is missing, not the launchpad's, or of another mint.
  const other = curveSnap(vectorByLabel('A: new, nothing bought').data);
  for (const c of [null, { ...b.curve, owner: GM_ID }]) {
    const curves = new Map([[b.curve.address.toBase58(), c]]);
    assert.equal(planCrankPass({ cluster: CLUSTER, now, config: b.config, markets: [b.market], curves, soldOutCurves: [] }).actions.length, 0);
  }
  const swapped = new Map([[b.curve.address.toBase58(), { ...other, address: b.curve.address }]]);
  assert.equal(planCrankPass({ cluster: CLUSTER, now, config: b.config, markets: [b.market], curves: swapped, soldOutCurves: [] }).actions.length, 0);
  // A sold-out "curve" that is not the launchpad's.
  const fake = { ...curveSnap(vectorByLabel('A: sold out').data), owner: GM_ID };
  assert.equal(planCrankPass({ cluster: CLUSTER, now, config: b.config, markets: [], curves: new Map(), soldOutCurves: [fake] }).actions.length, 0);
  // The same market twice is planned once.
  assert.equal(planCrankPass({ cluster: CLUSTER, now, config: b.config, markets: [b.market, b.market], curves: curveMap(b.curve), soldOutCurves: [] }).actions.length, 1);
});

test('the crank never claims, and only its own wallet signs', () => {
  const b = tableBase();
  const m = gm.decodeMarket(b.market.data);
  const actions: CrankAction[] = [
    { kind: 'settle', mint: m.mint, market: b.market.address, state: 2 },
    { kind: 'observe', mint: m.mint, market: b.market.address, halfSoldSeen: true, haltSeen: false },
    { kind: 'migrate', mint: m.mint, curve: b.curve.address, ammConfig: gm.raydiumAmmConfigAddress(CLUSTER, 0) },
  ];
  for (const action of actions) {
    for (const ix of crankInstructions(CLUSTER, payer, action)) {
      assert.notEqual(hex(new Uint8Array(ix.data).subarray(0, 8)), gm.INSTRUCTION_DISCRIMINATORS.claim);
      for (const k of ix.keys) if (k.isSigner) assert.ok(k.pubkey.equals(payer));
    }
  }
  // settle and observe carry exactly the golden account lists.
  const vectors = golden<{ kind: string; inputs: { mint: string }; instructions: IxJson[] }[]>('instructions.json');
  for (const kind of ['settle', 'observe'] as const) {
    for (const v of vectors.filter((x) => x.kind === kind)) {
      const mint = new PublicKey(v.inputs.mint);
      const action: CrankAction = kind === 'settle'
        ? { kind, mint, market: gm.marketAddress(CLUSTER, mint), state: 1 }
        : { kind, mint, market: gm.marketAddress(CLUSTER, mint), halfSoldSeen: true, haltSeen: false };
      assert.deepEqual(crankInstructions(CLUSTER, payer, action).map(ixToJson), v.instructions.map(normal));
    }
  }
});

test('the RPC filters select open markets and unmigrated sold-out curves (and the plan checks again)', () => {
  const open = fromHex(vectorByLabel('A: open, one bet').data);
  const settled = fromHex(vectorByLabel('A: settled, YES won').data);
  assert.equal(matchesFilters(open, openMarketFilters()), true);
  assert.equal(matchesFilters(settled, openMarketFilters()), false);
  assert.equal(matchesFilters(fromHex(vectorByLabel('A: sold out').data), soldOutCurveFilters()), true);
  assert.equal(matchesFilters(fromHex(vectorByLabel('A: migrated to Raydium').data), soldOutCurveFilters()), false);
  assert.equal(matchesFilters(fromHex(vectorByLabel('A: new, nothing bought').data), soldOutCurveFilters()), false);
  assert.equal(matchesFilters(open.slice(0, 111), openMarketFilters()), false);
});

test('back-off after a failed send: 1, 5, then 30 minutes', () => {
  const b1 = backoffAfterFailure(undefined, 0);
  assert.deepEqual(b1, { failures: 1, until: 60_000 });
  const b2 = backoffAfterFailure(b1, 100_000);
  assert.equal(b2.until, 400_000);
  const b3 = backoffAfterFailure(b2, 0);
  assert.equal(b3.until, 1_800_000);
  assert.equal(backoffAfterFailure(b3, 0).until, 1_800_000);
  assert.equal(isBackedOff(b1, 59_999), true);
  assert.equal(isBackedOff(b1, 60_000), false);
  assert.equal(isBackedOff(undefined, 0), false);
  const mint = PublicKey.default;
  assert.notEqual(
    actionKey({ kind: 'settle', mint, market: GM_ID, state: 1 }),
    actionKey({ kind: 'observe', mint, market: GM_ID, halfSoldSeen: true, haltSeen: false }),
  );
});

