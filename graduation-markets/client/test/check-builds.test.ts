// devnet/check-builds.ts's proofs (lib/build-check.ts): an address found in a row or as
// four lddw immediates, the refusals, a build older than its source, two source trees
// compared, and a deployed program compared with the local file. On this PC the real
// devnet builds are checked too (skipped where the files are not present).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey } from '@solana/web3.js';
import { existsSync, readFileSync } from 'node:fs';
import { CLUSTER_ADDRESSES } from '../gradmarket.ts';
import {
  GRADUATION_MARKETS_DEVNET, LAUNCHPAD_DEVNET, PROGRAM_DATA_HEADER, checkBinary, compareTrees, decodeProgramData, deployedMatches,
  presence, programDataAddressOf, stalenessProblem,
} from '../lib/build-check.ts';

const D = CLUSTER_ADDRESSES.devnet;
const M = CLUSTER_ADDRESSES.default;

function elf(size = 4096): Uint8Array {
  const b = new Uint8Array(size);
  b.set([0x7f, 0x45, 0x4c, 0x46], 0);
  return b;
}

function put(b: Uint8Array, offset: number, address: string): void {
  b.set(new PublicKey(address).toBytes(), offset);
}

/** Writes `address` as four lddw instructions (16 bytes each) from `offset` (8-aligned). */
function putLddw(b: Uint8Array, offset: number, address: string): void {
  const k = new PublicKey(address).toBytes();
  for (let q = 0; q < 4; q++) {
    const at = offset + 16 * q;
    b[at] = 0x18;
    b[at + 1] = 0x01;
    b.set(k.subarray(8 * q, 8 * q + 4), at + 4);
    b[at + 8] = 0;
    b.set(k.subarray(8 * q + 4, 8 * q + 8), at + 12);
  }
}

test('an address counts as present in a row or as four lddw immediates, and only then', () => {
  const b = elf();
  put(b, 1000, D.launchpad);
  putLddw(b, 2048, D.raydiumCpmm);
  assert.equal(presence(b, D.launchpad).present, true);
  assert.equal(presence(b, D.launchpad).contiguous, 1);
  const r = presence(b, D.raydiumCpmm);
  assert.equal(r.present, true);
  assert.equal(r.contiguous, 0);
  assert.deepEqual(r.immediateQuarters, [1, 1, 1, 1]);
  // Three quarters only: not present. Unaligned lddw: not counted.
  const c = elf();
  putLddw(c, 2048, D.raydiumCpmm);
  c[2048 + 48] = 0;
  assert.equal(presence(c, D.raydiumCpmm).present, false);
  const u = elf();
  putLddw(u, 2052, D.raydiumCpmm);
  assert.deepEqual(presence(u, D.raydiumCpmm).immediateQuarters, [0, 0, 0, 0]);
});

test('the launchpad devnet build: devnet ids in, mainnet ids out, else REFUSED', () => {
  const good = elf();
  put(good, 512, D.launchpad);
  putLddw(good, 1024, D.raydiumCpmm);
  assert.deepEqual(checkBinary(good, LAUNCHPAD_DEVNET).problems, []);
  // Missing the devnet Raydium.
  const noRaydium = elf();
  put(noRaydium, 512, D.launchpad);
  assert.equal(checkBinary(noRaydium, LAUNCHPAD_DEVNET).problems.length, 1);
  // Also holding the mainnet program id (even one lddw quarter of it).
  const mixed = good.slice();
  const k = new PublicKey(M.launchpad).toBytes();
  mixed[3000] = 0x18;
  mixed.set(k.subarray(0, 4), 3004);
  mixed.set(k.subarray(4, 8), 3012);
  assert.match(checkBinary(mixed, LAUNCHPAD_DEVNET).problems.join('\n'), /contains \(part of\) the launchpad mainnet/);
  // Mainnet Raydium in a row.
  const withMainnetRaydium = good.slice();
  put(withMainnetRaydium, 3500, M.raydiumCpmm);
  assert.equal(checkBinary(withMainnetRaydium, LAUNCHPAD_DEVNET).problems.length, 1);
  // Not an ELF.
  const notElf = good.slice();
  notElf[0] = 0;
  assert.equal(checkBinary(notElf, LAUNCHPAD_DEVNET).problems.length, 1);
  const report = checkBinary(good, LAUNCHPAD_DEVNET);
  assert.equal(report.size, 4096);
  assert.match(report.sha256, /^[0-9a-f]{64}$/);
});

test('graduation_markets devnet build: 7zge, 4d5n and FhpZ in, every default id out', () => {
  const good = elf();
  put(good, 256, D.graduationMarkets);
  put(good, 512, D.launchpad);
  put(good, 768, D.launchpadConfig);
  assert.deepEqual(checkBinary(good, GRADUATION_MARKETS_DEVNET).problems, []);
  for (const [drop, at] of [[D.graduationMarkets, 256], [D.launchpad, 512], [D.launchpadConfig, 768]] as const) {
    const b = good.slice();
    b.fill(0, at, at + 32);
    assert.equal(checkBinary(b, GRADUATION_MARKETS_DEVNET).problems.length, 1, drop);
  }
  for (const extra of [M.graduationMarkets, M.launchpad, M.launchpadConfig]) {
    const b = good.slice();
    put(b, 2000, extra);
    assert.equal(checkBinary(b, GRADUATION_MARKETS_DEVNET).problems.length, 1, extra);
  }
  // A default build is refused as a devnet build on every count.
  const defaultBuild = elf();
  put(defaultBuild, 256, M.graduationMarkets);
  put(defaultBuild, 512, M.launchpad);
  put(defaultBuild, 768, M.launchpadConfig);
  assert.equal(checkBinary(defaultBuild, GRADUATION_MARKETS_DEVNET).problems.length, 6);
});

test('a build older than its newest source file is refused', () => {
  const src = [{ path: 'src/lib.rs', mtimeMs: 2_000 }, { path: 'Cargo.toml', mtimeMs: 1_000 }];
  assert.equal(stalenessProblem('x', 2_000, src), null);
  assert.equal(stalenessProblem('x', 3_000, src), null);
  assert.match(stalenessProblem('x', 1_999, src) ?? '', /older than its source \(src\/lib\.rs/);
  assert.notEqual(stalenessProblem('x', 1, []), null);
});

test('two source trees compared file by file', () => {
  const a = new Map([['lib.rs', 'aa'], ['curve.rs', 'bb']]);
  assert.deepEqual(compareTrees(a, new Map(a)), []);
  assert.deepEqual(compareTrees(a, new Map([['lib.rs', 'aa'], ['curve.rs', 'cc']])), ['curve.rs: differs']);
  assert.deepEqual(compareTrees(a, new Map([['lib.rs', 'aa']])), ['curve.rs: only in the first']);
  assert.deepEqual(compareTrees(new Map([['lib.rs', 'aa']]), a), ['curve.rs: only in the second']);
});

test('a deployed program is the local file only if every byte matches and the rest is zero', () => {
  const local = elf(1000);
  local[500] = 7;
  const authority = Keypair.generate().publicKey;
  const pd = new Uint8Array(PROGRAM_DATA_HEADER + 1200);
  pd[0] = 3;
  pd[12] = 1;
  pd.set(authority.toBytes(), 13);
  pd.set(local, PROGRAM_DATA_HEADER);
  assert.equal(deployedMatches(pd, local), true);
  assert.ok(decodeProgramData(pd).upgradeAuthority?.equals(authority));
  const changed = pd.slice();
  changed[PROGRAM_DATA_HEADER + 500] = 8;
  assert.equal(deployedMatches(changed, local), false);
  const tail = pd.slice();
  tail[PROGRAM_DATA_HEADER + 1100] = 1;
  assert.equal(deployedMatches(tail, local), false);
  assert.equal(deployedMatches(pd.slice(0, PROGRAM_DATA_HEADER + 999), local), false);
  const immutable = pd.slice();
  immutable[12] = 0;
  assert.equal(decodeProgramData(immutable).upgradeAuthority, null);
  const program = new Uint8Array(36);
  program[0] = 2;
  const where = Keypair.generate().publicKey;
  program.set(where.toBytes(), 4);
  assert.ok(programDataAddressOf(program).equals(where));
  assert.throws(() => programDataAddressOf(pd.slice(0, 36)), RangeError);
});

const lpSo = new URL('../../../launchpad-devnet-build/target/deploy/dumfun.so', import.meta.url);
const gmSo = new URL('../../target/deploy-devnet/graduation_markets.so', import.meta.url);

test('this PC: the launchpad devnet build holds exactly the devnet addresses', { skip: !existsSync(lpSo) && 'the launchpad devnet build is not on this machine' }, () => {
  assert.deepEqual(checkBinary(readFileSync(lpSo), LAUNCHPAD_DEVNET).problems, []);
});

test('this PC: graduation_markets\' devnet build holds exactly the devnet addresses', { skip: !existsSync(gmSo) && 'the devnet build is not on this machine' }, () => {
  assert.deepEqual(checkBinary(readFileSync(gmSo), GRADUATION_MARKETS_DEVNET).problems, []);
  // The default build is refused as a devnet build.
  const defaultSo = new URL('../../target/deploy/graduation_markets.so', import.meta.url);
  if (existsSync(defaultSo)) assert.equal(checkBinary(readFileSync(defaultSo), GRADUATION_MARKETS_DEVNET).problems.length, 6);
});
