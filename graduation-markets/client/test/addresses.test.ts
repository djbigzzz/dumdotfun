// Addresses and ids without the sandbox: both LAUNCHPAD_CONFIG addresses derived again from
// "config" (DESIGN.md 3.3), the known devnet answers of the launchpad's dry run, and the
// rule that the module is one self-contained file.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { Keypair, PublicKey } from '@solana/web3.js';
import { Buffer } from 'buffer';
import * as gm from '../gradmarket.ts';
import { hex } from './helpers.ts';

const k = (key: PublicKey): string => key.toBase58();

test('both LAUNCHPAD_CONFIG addresses are the address derived from "config"', () => {
  for (const cluster of ['default', 'devnet'] as const) {
    const launchpad = new PublicKey(gm.CLUSTER_ADDRESSES[cluster].launchpad);
    const [derived] = PublicKey.findProgramAddressSync([Buffer.from('config')], launchpad);
    assert.equal(gm.CLUSTER_ADDRESSES[cluster].launchpadConfig, derived.toBase58(), cluster);
    assert.equal(k(gm.launchpadConfigAddress(cluster)), derived.toBase58(), cluster);
  }
  assert.equal(gm.CLUSTER_ADDRESSES.default.launchpadConfig, '2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U');
  assert.equal(gm.CLUSTER_ADDRESSES.devnet.launchpadConfig, 'FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr');
});

test('program ids of DESIGN.md 2.3 and 2.14', () => {
  assert.equal(k(gm.graduationMarketsProgramId('default')), 'GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao');
  assert.equal(k(gm.graduationMarketsProgramId('devnet')), '7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ');
  assert.equal(k(gm.launchpadProgramId('default')), '9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49');
  assert.equal(k(gm.launchpadProgramId('devnet')), '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG');
});

test("the devnet answers of the launchpad's dry run", () => {
  const d = 'devnet';
  assert.equal(k(gm.launchpadConfigAddress(d)), 'FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr');
  assert.equal(k(gm.launchpadFeeVaultAddress(d)), '3eA5qZaf4nCi8qJDaS8x2nc5oxF8SGCydSN96wykYjYn');
  assert.equal(k(gm.launchpadEventAuthorityAddress(d)), 'VBi6Fat9wFs79fvKWQ4XUQfE2DvHPc96sBkgrcGKK3b');
  assert.equal(k(gm.launchpadProgramDataAddress(d)), 'B93JCQ3yUjaf9sLJqEs918Zj5TEtzzsRCMWxFLEm2F2L');
  assert.equal(k(gm.raydiumProgramId(d)), 'DRaycpLY18LhpbydsBWbVJtxpNv9oXPgjRSfpF2bWpYb');
  assert.equal(k(gm.raydiumAmmConfigAddress(d, 0)), '5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy');
  assert.equal(gm.CLUSTER_ADDRESSES.devnet.raydiumAmmConfig0, '5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy');
  assert.equal(k(gm.raydiumAmmConfigAddress(d, 8)), '7K5fZrc5LPZjDSvQZ1LmWJJoas86PX55YWBDuFqsP4qN');
  assert.equal(gm.CLUSTER_ADDRESSES.devnet.raydiumCreatePoolFee, '3oE58BKVt8KuYkGxx8zBojugnymWmBiyafWgMrnb6eYy');

  // initialize with a 1% fee and a 0.25 SOL migration fee, on devnet tier 0.
  const authority = fixedAddress(11);
  const init = gm.buildInitializeInstruction({ cluster: d, authority, ammConfig: gm.CLUSTER_ADDRESSES.devnet.raydiumAmmConfig0, feeBps: 100, migrationFee: 250_000_000n });
  assert.equal(hex(init.data), 'afaf6d1f0d989bed' + '6400' + '80b2e60e00000000');
  assert.equal(k(init.programId), '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG');
  assert.deepEqual(
    init.keys.map((m) => [m.pubkey.toBase58(), m.isSigner, m.isWritable]),
    [
      [authority.toBase58(), true, true],
      ['FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr', false, true],
      ['3eA5qZaf4nCi8qJDaS8x2nc5oxF8SGCydSN96wykYjYn', false, true],
      ['5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy', false, false],
      ['4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG', false, false],
      ['B93JCQ3yUjaf9sLJqEs918Zj5TEtzzsRCMWxFLEm2F2L', false, false],
      ['11111111111111111111111111111111', false, false],
      ['VBi6Fat9wFs79fvKWQ4XUQfE2DvHPc96sBkgrcGKK3b', false, false],
      ['4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG', false, false],
    ],
  );
});

test("devnet's migrate names devnet's Raydium, not mainnet's", () => {
  const mint = fixedAddress(12);
  const payer = fixedAddress(13);
  for (const cluster of ['default', 'devnet'] as const) {
    const ids = gm.CLUSTER_ADDRESSES[cluster];
    const ix = gm.buildMigrateInstruction({ cluster, payer, mint, ammConfig: ids.raydiumAmmConfig0 });
    const keys = ix.keys.map((m) => m.pubkey.toBase58());
    assert.equal(keys.length, 26);
    assert.equal(keys[9], ids.raydiumCpmm);
    assert.equal(keys[10], ids.raydiumAmmConfig0);
    assert.equal(keys[11], k(gm.raydiumAuthorityAddress(cluster)));
    assert.equal(keys[17], ids.raydiumCreatePoolFee);
    assert.equal(keys[23], ids.launchpad, 'no fallback: the program id in the slot');
    const other = cluster === 'default' ? gm.CLUSTER_ADDRESSES.devnet : gm.CLUSTER_ADDRESSES.default;
    for (const id of [other.raydiumCpmm, other.raydiumAmmConfig0, other.raydiumCreatePoolFee, other.launchpad]) {
      assert.ok(!keys.includes(id), `${cluster} migrate must not name ${id}`);
    }
    const fallback = fixedAddress(14);
    const withFallback = gm.buildMigrateInstruction({ cluster, payer, mint, ammConfig: ids.raydiumAmmConfig0, alternativeAmmConfig: fallback });
    assert.equal(withFallback.keys[23]?.pubkey.toBase58(), fallback.toBase58());
  }
  // The same mint has different addresses in the two clusters.
  assert.notEqual(k(gm.marketAddress('default', mint)), k(gm.marketAddress('devnet', mint)));
  assert.notEqual(k(gm.bondingCurveAddress('default', mint)), k(gm.bondingCurveAddress('devnet', mint)));
  assert.equal(k(gm.metadataAddress(mint)), k(gm.metadataAddress(mint.toBase58())));
});

test('addresses: unknown clusters and malformed addresses are refused', () => {
  const mint = fixedAddress(15);
  assert.throws(() => gm.marketAddress('mainnet' as unknown as gm.Cluster, mint), RangeError);
  assert.throws(() => gm.marketAddress('default', 'not-base58!'), RangeError);
  assert.throws(() => gm.marketAddress('default', ''), RangeError);
  assert.throws(() => gm.marketAddress('default', ` ${mint.toBase58()}`), RangeError);
  // Base58 text that decodes to fewer than 32 bytes is not a canonical address.
  assert.throws(() => gm.marketAddress('default', 'abc'), RangeError);
  assert.throws(() => gm.raydiumAmmConfigAddress('devnet', 65_536), RangeError);
  assert.throws(() => gm.raydiumAmmConfigAddress('devnet', -1), RangeError);
});

test('gradmarket.ts is one self-contained file of erasable TypeScript', () => {
  const source = readFileSync(new URL('../gradmarket.ts', import.meta.url), 'utf8');
  const imports = [...source.matchAll(/^\s*import\s[^;]*?from\s+'([^']+)'/gm)].map((m) => m[1]);
  assert.ok(imports.length >= 2);
  for (const from of imports) assert.ok(from === '@solana/web3.js' || from === 'buffer', `imports ${from}`);
  assert.ok(!/^\s*(export\s+)?(const\s+)?enum\s/m.test(source), 'no enum');
  assert.ok(!/^\s*(export\s+)?(declare\s+)?(namespace|module)\s+\w/m.test(source), 'no namespace');
  assert.ok(!/constructor\s*\([^)]*\b(public|private|protected|readonly)\s/.test(source), 'no parameter properties');
  assert.ok(!/require\(/.test(source), 'no require');
  // No floating point on amounts: the module never multiplies by 1e9 or parses with Number().
  assert.ok(!/1e9|Number\(text|parseFloat/.test(source), 'no floating-point amounts');
});

/** A fixed address for tests: the public key of a throwaway keypair from 32 equal bytes. */
function fixedAddress(n: number): PublicKey {
  return Keypair.fromSeed(new Uint8Array(32).fill(n)).publicKey;
}
