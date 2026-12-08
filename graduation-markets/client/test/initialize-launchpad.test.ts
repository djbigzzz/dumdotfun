// devnet/initialize-launchpad.ts (lib/launchpad-init.ts): the instruction against the known
// devnet answers, and the checks before it is sent.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { BPF_LOADER_UPGRADEABLE, PROGRAM_DATA_HEADER } from '../lib/build-check.ts';
import { DEVNET_INITIALIZE, initializeInstructions, initializePreflight } from '../lib/launchpad-init.ts';
import type { InitializePreflightInput } from '../lib/launchpad-init.ts';
import { AMM_CONFIG_DISCRIMINATOR, AMM_CONFIG_SIZE } from '../lib/raydium.ts';
import { hex } from './helpers.ts';

test('initialize for devnet: 1% fee, 0.25 SOL migration fee, fee tier 0, the known devnet accounts', () => {
  const authority = Keypair.generate().publicKey;
  const [ix, ...rest] = initializeInstructions(authority);
  assert.equal(rest.length, 0);
  assert.ok(ix !== undefined);
  assert.equal(hex(new Uint8Array(ix.data)), 'afaf6d1f0d989bed' + '6400' + '80b2e60e00000000');
  assert.equal(ix.programId.toBase58(), '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG');
  assert.deepEqual(ix.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]), [
    [authority.toBase58(), true, true],
    ['FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr', false, true],
    ['3eA5qZaf4nCi8qJDaS8x2nc5oxF8SGCydSN96wykYjYn', false, true],
    ['5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy', false, false],
    ['4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG', false, false],
    ['B93JCQ3yUjaf9sLJqEs918Zj5TEtzzsRCMWxFLEm2F2L', false, false],
    ['11111111111111111111111111111111', false, false],
    ['VBi6Fat9wFs79fvKWQ4XUQfE2DvHPc96sBkgrcGKK3b', false, false],
    ['4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG', false, false],
  ]);
  assert.equal(DEVNET_INITIALIZE.feeBps, 100);
  assert.equal(DEVNET_INITIALIZE.migrationFee, 250_000_000n);
});

function accounts(authority: PublicKey, local: Uint8Array): InitializePreflightInput {
  const launchpad = gm.launchpadProgramId('devnet');
  const program = new Uint8Array(36);
  program[0] = 2;
  program.set(gm.launchpadProgramDataAddress('devnet').toBytes(), 4);
  const pd = new Uint8Array(PROGRAM_DATA_HEADER + local.length + 64);
  pd[0] = 3;
  pd[12] = 1;
  pd.set(authority.toBytes(), 13);
  pd.set(local, PROGRAM_DATA_HEADER);
  const tier = new Uint8Array(AMM_CONFIG_SIZE);
  tier.set(AMM_CONFIG_DISCRIMINATOR, 0);
  tier[12] = 0xc4;
  tier[13] = 0x09; // 2,500 per million
  const acc = (address: PublicKey, owner: PublicKey, data: Uint8Array, executable = false) => ({ address, owner, lamports: 1n, executable, data });
  return {
    authority,
    program: acc(launchpad, BPF_LOADER_UPGRADEABLE, program, true),
    programData: acc(gm.launchpadProgramDataAddress('devnet'), BPF_LOADER_UPGRADEABLE, pd),
    config: null,
    ammConfig: acc(new PublicKey(DEVNET_INITIALIZE.ammConfig), gm.raydiumProgramId('devnet'), tier),
    localSo: local,
  };
}

test('before sending: the deployed program is the checked build, the keypair is its upgrade authority, tier 0 exists, Config does not', () => {
  const authority = Keypair.generate().publicKey;
  const local = new Uint8Array(500).fill(3);
  const ok = accounts(authority, local);
  const pre = initializePreflight(ok);
  assert.deepEqual(pre.problems, []);
  assert.equal(pre.alreadyInitialized, false);
  assert.match(pre.lines.join('\n'), /2500 per million/);

  const problems = (input: InitializePreflightInput): number => initializePreflight(input).problems.length;
  assert.equal(problems({ ...ok, authority: Keypair.generate().publicKey }), 1);
  assert.equal(problems({ ...ok, localSo: new Uint8Array(500).fill(4) }), 1);
  assert.equal(problems({ ...ok, localSo: null }), 1);
  assert.equal(problems({ ...ok, program: null }), 1);
  assert.equal(problems({ ...ok, programData: null }), 1);
  assert.equal(problems({ ...ok, ammConfig: null }), 1);
  if (ok.ammConfig !== null) assert.equal(problems({ ...ok, ammConfig: { ...ok.ammConfig, owner: gm.raydiumProgramId('default') } }), 1);
  if (ok.program !== null) assert.equal(problems({ ...ok, program: { ...ok.program, executable: false } }), 1);
  // Already initialized: nothing to send.
  const config = { address: gm.launchpadConfigAddress('devnet'), owner: gm.launchpadProgramId('devnet'), lamports: 1n, executable: false, data: new Uint8Array(277) };
  const again = initializePreflight({ ...ok, config });
  assert.equal(again.alreadyInitialized, true);
  assert.deepEqual(again.problems, []);
  assert.equal(problems({ ...ok, config: { ...config, owner: gm.graduationMarketsProgramId('devnet') } }), 1);
});
