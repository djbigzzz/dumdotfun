// lib/costs.ts: the scripts' cost estimates against the sandbox. golden.rs recorded the
// sandbox's Rent sysvar and, for a demo launch, every account it created with its bytes and
// lamports, and what the launch cost the wallet (golden/shapes.json). At that rent price the
// model must give exactly those amounts. The price itself comes from the cluster when a
// script reads one, and from a stated default otherwise.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { SYSVAR_RENT_PUBKEY } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import {
  ACCOUNT_BYTES, DEFAULT_RENT_LAMPORTS_PER_BYTE, METAPLEX_CREATE_FEE, MIN_VAULT_RESERVE, decodeRentSysvar, defaultRent, describeRent,
  launchRent, marketCreationCost, networkFees, positionRent, readRent, rentExemptMinimum, walletMinimum,
} from '../lib/costs.ts';
import { DEMO_BET, launchNeeds } from '../lib/demo-plan.ts';
import { bytesToHex, snapshotChain } from '../lib/runtime.ts';
import { fromHex, golden } from './helpers.ts';

interface ShapesJson {
  readonly rentSysvar: string;
  readonly launchAccounts: readonly { readonly what: string; readonly bytes: number; readonly lamports: string }[];
  readonly launches: readonly { readonly label: string; readonly lamportsSpent: string; readonly networkFee: string }[];
}

const shapes = (): ShapesJson => golden<ShapesJson>('shapes.json');

function sysvar(lamportsPerByte: bigint, threshold: number): Uint8Array {
  const out = new Uint8Array(17);
  const view = new DataView(out.buffer);
  view.setBigUint64(0, lamportsPerByte, true);
  view.setFloat64(8, threshold, true);
  out[16] = 50;
  return out;
}

test('the sandbox\'s Rent sysvar: 5,080 lamports per byte (mainnet, 1 December 2026), the SIMD-0194 form', () => {
  const rent = decodeRentSysvar(fromHex(shapes().rentSysvar));
  assert.equal(rent.lamportsPerByte, 5_080n);
  assert.equal(rent.threshold, 1);
  assert.equal(rent.source, 'cluster');
  assert.equal(walletMinimum(rent), 650_240n, 'the wallet minimum of DESIGN.md (money:L-1)');
  for (const bad of [new Uint8Array(16), new Uint8Array(17), sysvar(1n, Number.NaN)]) assert.throws(() => decodeRentSysvar(bad), RangeError);
});

test('every account a demo launch creates holds exactly what the model says, at the sandbox\'s rent', () => {
  const s = shapes();
  const rent = decodeRentSysvar(fromHex(s.rentSysvar));
  const held = new Map(s.launchAccounts.map((a) => [a.what, a]));
  const want: [string, number, bigint][] = [
    ['mint', ACCOUNT_BYTES.mint, rentExemptMinimum(rent, ACCOUNT_BYTES.mint)],
    ['bondingCurve', ACCOUNT_BYTES.bondingCurve, rentExemptMinimum(rent, ACCOUNT_BYTES.bondingCurve)],
    // The launchpad keeps at least MIN_VAULT_RESERVE in the curve's SOL vault.
    ['curveVault', ACCOUNT_BYTES.curveVault, MIN_VAULT_RESERVE],
    ['tokenVault', ACCOUNT_BYTES.tokenAccount, rentExemptMinimum(rent, ACCOUNT_BYTES.tokenAccount)],
    // Metaplex keeps a fixed amount on top of the metadata's rent.
    ['metadata', ACCOUNT_BYTES.metadata, rentExemptMinimum(rent, ACCOUNT_BYTES.metadata) + METAPLEX_CREATE_FEE],
    // The market holds its creation cost and the two stakes.
    ['market', ACCOUNT_BYTES.market, marketCreationCost(rent) + 2n * DEMO_BET],
    ['position', ACCOUNT_BYTES.position, positionRent(rent)],
  ];
  assert.equal(held.size, want.length);
  for (const [what, bytes, lamports] of want) {
    const a = held.get(what);
    assert.ok(a !== undefined, what);
    assert.equal(a.bytes, bytes, `${what}: size`);
    assert.equal(BigInt(a.lamports), lamports, `${what}: lamports`);
  }
  // The whole launch, every sample: the accounts, the stakes and two signatures' fees.
  for (const l of s.launches) {
    assert.equal(BigInt(l.networkFee), networkFees(2), l.label);
    assert.equal(BigInt(l.lamportsSpent), launchRent(rent) + marketCreationCost(rent) + positionRent(rent) + 2n * DEMO_BET + networkFees(2), l.label);
  }
  // What the demo launcher asks the wallet to hold: that, and a wallet's minimum left over.
  assert.equal(launchNeeds(rent), BigInt(s.launches[0]?.lamportsSpent ?? '0') + walletMinimum(rent));
});

test('the rent formula of solana-rent: threshold 1 (now) and 2 (before SIMD-0194) give the same prices', () => {
  const now = decodeRentSysvar(sysvar(6_960n, 1));
  const before = decodeRentSysvar(sysvar(3_480n, 2));
  for (const bytes of [0, 82, 89, 112, 165, 220, 607]) assert.equal(rentExemptMinimum(now, bytes), rentExemptMinimum(before, bytes));
  // At 6,960 lamports per byte a market's rent is exactly MARKET_RESERVE and an empty account's is MIN_VAULT_RESERVE.
  assert.equal(rentExemptMinimum(now, gm.MARKET_SIZE), gm.MARKET_RESERVE);
  assert.equal(rentExemptMinimum(now, 0), MIN_VAULT_RESERVE);
  // An unusual threshold is computed as solana-rent does: floor(bytes x price x threshold).
  assert.equal(rentExemptMinimum(decodeRentSysvar(sysvar(1_000n, 1.5)), 0), 192_000n);
});

test('the price comes from the cluster\'s Rent sysvar; without one, the stated default, and the text says which', async () => {
  const devnet = snapshotChain({
    clockUnixTimestamp: '1796000000',
    accounts: [{ address: SYSVAR_RENT_PUBKEY.toBase58(), owner: 'Sysvar1111111111111111111111111111111111111', lamports: '1', data: bytesToHex(sysvar(2_575n, 1)) }],
  });
  const read = await readRent(devnet);
  assert.equal(read.lamportsPerByte, 2_575n);
  assert.equal(read.source, 'cluster');
  assert.match(describeRent(read), /2575 lamports per byte, as the cluster's Rent sysvar says/);
  const none = await readRent(snapshotChain({ clockUnixTimestamp: '1796000000', accounts: [] }));
  assert.deepEqual(none, defaultRent());
  assert.equal(none.lamportsPerByte, DEFAULT_RENT_LAMPORTS_PER_BYTE);
  assert.match(describeRent(none), /an assumed default, because no cluster was read/);
  // Devnet's price makes a launch cheaper than mainnet's, and the default dearer than both.
  const mainnet = decodeRentSysvar(sysvar(5_080n, 1));
  assert.ok(launchNeeds(read) < launchNeeds(mainnet) && launchNeeds(mainnet) < launchNeeds(none));
});
