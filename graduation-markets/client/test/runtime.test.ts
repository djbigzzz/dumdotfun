// What every script shares (lib/runtime.ts): strict arguments, dry run unless --send,
// devnet's genesis hash before anything is sent, keypairs never echoed, the offline
// snapshot, and the sizes and errors of transactions.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import {
  DEVNET_GENESIS_HASH, assertMaySend, base58, clockData, decodeClockUnixTimestamp, describeTransaction, matchesFilters, parseArgs,
  parseKeypairJson, programFailure, requireDevnetGenesis, runMode, snapshotChain, splitPathList, transactionSize,
} from '../lib/runtime.ts';
import { openMarketFilters } from '../lib/crank-plan.ts';
import { buildOfflineSnapshot } from './script-helpers.ts';

const spec = { flags: ['send', 'once'], values: ['rpc', 'cluster', 'snapshot', 'keypair'] };
const MAINNET_GENESIS = '5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d';
const TESTNET_GENESIS = '4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY';

test('arguments are strict: unknown options, missing values and repeats are refused', () => {
  const a = parseArgs(['--send', '--rpc', 'https://x.invalid', '--keypair=k.json'], spec);
  assert.ok(a.flags.has('send'));
  assert.equal(a.values.get('rpc'), 'https://x.invalid');
  assert.equal(a.values.get('keypair'), 'k.json');
  for (const bad of [['--sned'], ['--rpc'], ['--rpc', '--send'], ['--send', '--send'], ['--send=yes'], ['send'], ['--rpc='], ['--rpc', 'a', '--rpc', 'b']]) {
    assert.throws(() => parseArgs(bad, spec), Error, bad.join(' '));
  }
  assert.deepEqual(splitPathList(' a.json, b.json;c.json ,'), ['a.json', 'b.json', 'c.json']);
});

test('a dry run unless --send; sending needs an RPC and the devnet ids; snapshots and the sandbox ids never send', () => {
  const env = { GM_RPC_URL: 'https://devnet.invalid' };
  const dry = runMode(parseArgs([], spec), env, true);
  assert.deepEqual(dry, { send: false, cluster: 'devnet', rpcUrl: 'https://devnet.invalid', snapshotPath: null });
  assert.equal(runMode(parseArgs(['--send'], spec), env, true).send, true);
  assert.throws(() => runMode(parseArgs(['--send'], spec), {}, true), /RPC/);
  assert.throws(() => runMode(parseArgs(['--send'], spec), { GM_RPC_URL: '   ' }, true), /RPC/);
  assert.throws(() => runMode(parseArgs(['--send', '--snapshot', 'f.json'], spec), env, true), /snapshot/);
  assert.throws(() => runMode(parseArgs(['--cluster', 'default'], spec), env, true), /snapshot/);
  assert.throws(() => runMode(parseArgs(['--send', '--cluster', 'default', '--snapshot', 'f'], spec), env, true));
  assert.throws(() => runMode(parseArgs(['--cluster', 'mainnet'], spec), env, true));
  assert.throws(() => runMode(parseArgs([], spec), {}, true), /reads the chain/);
  assert.equal(runMode(parseArgs([], spec), {}, false).rpcUrl, null);
  // A snapshot in the dry run takes the place of the RPC from the environment.
  assert.equal(runMode(parseArgs(['--snapshot', 'f.json', '--cluster', 'default'], spec), env, true).rpcUrl, null);
});

test('nothing is sent to a cluster whose genesis hash is not devnet\'s', () => {
  assert.equal(DEVNET_GENESIS_HASH, 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG');
  assert.doesNotThrow(() => requireDevnetGenesis(DEVNET_GENESIS_HASH));
  for (const g of [MAINNET_GENESIS, TESTNET_GENESIS, '', 'offline-snapshot', DEVNET_GENESIS_HASH.toLowerCase()]) {
    assert.throws(() => requireDevnetGenesis(g), /REFUSED/);
  }
  const sending = { send: true, cluster: 'devnet' as const, rpcUrl: 'https://devnet.invalid', snapshotPath: null };
  assert.doesNotThrow(() => assertMaySend(sending, DEVNET_GENESIS_HASH));
  assert.throws(() => assertMaySend(sending, MAINNET_GENESIS));
  assert.throws(() => assertMaySend(sending, null));
  assert.throws(() => assertMaySend({ ...sending, send: false }, DEVNET_GENESIS_HASH), /dry run/);
  assert.throws(() => assertMaySend({ ...sending, cluster: 'default' }, DEVNET_GENESIS_HASH));
  assert.throws(() => assertMaySend({ ...sending, rpcUrl: null }, DEVNET_GENESIS_HASH));
  assert.throws(() => assertMaySend({ ...sending, snapshotPath: 'f' }, DEVNET_GENESIS_HASH));
});

test('keypairs: read from the CLI format; no error message ever contains any of the file\'s text', () => {
  const kp = Keypair.generate(); // a throwaway key, in memory only
  const text = JSON.stringify(Array.from(kp.secretKey));
  assert.ok(parseKeypairJson(text, 'test key').publicKey.equals(kp.publicKey));
  const secretPiece = Array.from(kp.secretKey.slice(0, 6)).join(',');
  const bad = [
    text.slice(0, -1), // broken JSON (JSON.parse would quote it)
    `${text.slice(0, -1)},7]`, // 65 numbers
    JSON.stringify([...Array.from(kp.secretKey.slice(0, 32)), ...Array.from(Keypair.generate().publicKey.toBytes())]), // halves that do not match
    JSON.stringify(Array.from(kp.secretKey).map((v, i) => (i === 5 ? 256 : v))),
    JSON.stringify({ secretKey: Array.from(kp.secretKey) }),
    '',
  ];
  for (const t of bad) {
    try {
      parseKeypairJson(t, 'test key');
      assert.fail('accepted a bad keypair file');
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      assert.match(message, /^test key: /);
      assert.equal(message.includes(secretPiece), false);
      assert.equal(/\d{2,}/.test(message.replace('64', '').replace('255', '')), false, message);
    }
  }
});

test('base58 for memcmp filters, the Clock sysvar, filters', () => {
  assert.equal(base58(Uint8Array.of(0)), '1');
  assert.equal(base58(Uint8Array.of(1)), '2');
  assert.equal(base58(Uint8Array.of(0, 0, 1)), '112');
  for (let i = 0; i < 20; i++) {
    const k = Keypair.generate().publicKey;
    assert.equal(base58(k.toBytes()), k.toBase58());
  }
  assert.equal(base58(new Uint8Array(32)), PublicKey.default.toBase58());
  for (const t of [0n, 1_795_475_060n, -5n, (1n << 62n)]) assert.equal(decodeClockUnixTimestamp(clockData(t)), t);
  assert.throws(() => decodeClockUnixTimestamp(new Uint8Array(39)), RangeError);
  assert.equal(matchesFilters(new Uint8Array(3), [{ memcmp: { offset: 2, bytes: Uint8Array.of(0, 0) } }]), false);
});

test('the offline snapshot reads like a chain, and its genesis is never devnet\'s', async () => {
  const chain = snapshotChain(buildOfflineSnapshot());
  assert.notEqual(await chain.genesisHash(), DEVNET_GENESIS_HASH);
  const markets = await chain.programAccounts(gm.graduationMarketsProgramId('default'), openMarketFilters());
  assert.equal(markets.length, 2);
  const [missing] = await chain.accounts([Keypair.generate().publicKey]);
  assert.equal(missing, null);
  assert.equal((await chain.programAccounts(gm.graduationMarketsProgramId('devnet'), [])).length, 0);
});

test('transaction sizes: one bet with a unit limit and price is 437 bytes, as the sandbox measured', () => {
  const wallet = Keypair.generate().publicKey;
  const mint = Keypair.generate().publicKey;
  const ixs = gm.buildBetTransaction({
    cluster: 'default', wallet, mint, side: 1, amount: 50_000_000n, recentBlockhash: PublicKey.default.toBase58(),
    computeUnitLimit: 100_000, computeUnitPriceMicroLamports: 1n,
  }).instructions;
  assert.equal(transactionSize(wallet, ixs), 437);
  const text = describeTransaction('t', wallet, ixs, new Map([[wallet.toBase58(), 'me']]));
  assert.match(text, /set compute unit limit 100000/);
  assert.match(text, /graduation_markets \(default build\): bet/);
  assert.match(text, /\(me\)/);
});

test('program errors: custom codes only', () => {
  assert.deepEqual(programFailure({ InstructionError: [0, { Custom: 6009 }] }), { instruction: 0, code: 6009, program: null });
  assert.equal(programFailure({ InstructionError: [0, { Custom: 'x' }] }), null);
  assert.equal(programFailure(null), null);
  assert.equal(programFailure(new Error('insufficient funds for rent')), null);
  assert.deepEqual(programFailure(new Error('x'), ['Program 11111111111111111111111111111111 failed: custom program error: 0x1']), { instruction: null, code: 1, program: '11111111111111111111111111111111' });
});
