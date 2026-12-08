// fixtures/crank-offline-snapshot.json is exactly golden bytes (rebuilt here and compared),
// and the crank's plan over it is what the sandbox did with the same accounts.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import { readFileSync } from 'node:fs';
import * as gm from '../gradmarket.ts';
import { openMarketFilters, planCrankPass, soldOutCurveFilters } from '../lib/crank-plan.ts';
import { decodeClockUnixTimestamp, snapshotChain } from '../lib/runtime.ts';
import type { AccountSnapshot, SnapshotFile } from '../lib/runtime.ts';
import { buildOfflineSnapshot } from './script-helpers.ts';

test('the offline snapshot is the golden accounts, unchanged', () => {
  const stored = JSON.parse(readFileSync(new URL('../fixtures/crank-offline-snapshot.json', import.meta.url), 'utf8')) as SnapshotFile;
  assert.deepEqual(stored, buildOfflineSnapshot());
});

test('the crank over the snapshot: settle B as NO, settle C as cancelled, migrate A', async () => {
  const chain = snapshotChain(buildOfflineSnapshot());
  const cluster: gm.Cluster = 'default';
  const [config, clock] = await chain.accounts([gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY]);
  const markets = await chain.programAccounts(gm.graduationMarketsProgramId(cluster), openMarketFilters());
  const curveAddresses = markets.map((m) => gm.bondingCurveAddress(cluster, gm.decodeMarket(m.data).mint));
  const curves = new Map<string, AccountSnapshot | null>();
  (await chain.accounts(curveAddresses)).forEach((c, i) => curves.set(curveAddresses[i]?.toBase58() ?? '', c));
  const plan = planCrankPass({
    cluster, now: decodeClockUnixTimestamp(clock?.data ?? new Uint8Array()), config: config ?? null, markets, curves,
    soldOutCurves: await chain.programAccounts(gm.launchpadProgramId(cluster), soldOutCurveFilters()),
  });
  assert.equal(plan.configError, null);
  assert.deepEqual(plan.actions.map((a) => [a.kind, a.mint.toBase58(), a.kind === 'settle' ? a.state : null]), [
    ['settle', '6oSAY1JyrSZYvqNNBz7WVUDmbzuaGtbnsC81DETyNWgf', 3],
    ['settle', 'C3LQLX918oRUnKrXopqug3mRoxwaaSw4mqJc9ZELvu79', 2],
    ['migrate', '6rYUbLf7XdhJtFZbqiFM6p5rTPGvetjHDnLdx48snqTT', null],
  ]);
});
