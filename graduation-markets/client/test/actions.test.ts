// The one path every script sends through (lib/actions.ts), against a fake connection in
// memory (no network): a dry run touches nothing; with --send the genesis hash is asked
// again before every transaction and anything but devnet is refused before sending; and
// migrate is sent a second time with the fallback tier after a 6030.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey, Transaction } from '@solana/web3.js';
import type { Connection } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { migrateWithFallback, printOrSend } from '../lib/actions.ts';
import { DEVNET_GENESIS_HASH, TransactionFailed } from '../lib/runtime.ts';
import type { RunMode } from '../lib/runtime.ts';
import { fromHex } from './helpers.ts';
import { editConfig, snap, vectorByLabel } from './script-helpers.ts';

/** Resolves only if `promise` rejects (with an error matching `expected`, when given). */
async function rejects(promise: Promise<unknown>, expected?: RegExp | typeof TransactionFailed): Promise<void> {
  try {
    await promise;
  } catch (e) {
    if (expected instanceof RegExp) assert.match(e instanceof Error ? e.message : String(e), expected);
    else if (expected !== undefined) assert.ok(e instanceof expected);
    return;
  }
  assert.fail('expected a refusal');
}

const MAINNET_GENESIS = '5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d';

interface Fake {
  readonly connection: Connection;
  readonly sent: Transaction[];
  genesis: string;
  failNext: unknown[];
}

function fakeConnection(): Fake {
  const fake: Fake = { connection: null as unknown as Connection, sent: [], genesis: DEVNET_GENESIS_HASH, failNext: [] };
  const conn = {
    getGenesisHash: async () => fake.genesis,
    getLatestBlockhash: async () => ({ blockhash: Keypair.generate().publicKey.toBase58(), lastValidBlockHeight: 100 }),
    sendRawTransaction: async (raw: Uint8Array) => {
      fake.sent.push(Transaction.from(raw));
      const f = fake.failNext.shift();
      if (f !== undefined) throw f;
      return `sig${fake.sent.length}`;
    },
    confirmTransaction: async () => ({ context: { slot: 1 }, value: { err: null } }),
  };
  (fake as { connection: Connection }).connection = conn as unknown as Connection;
  return fake;
}

const sending: RunMode = { send: true, cluster: 'devnet', rpcUrl: 'https://devnet.invalid', snapshotPath: null };
const dry: RunMode = { ...sending, send: false };

test('a dry run prints and touches nothing; --send asks for the genesis hash before every transaction', async () => {
  const f = fakeConnection();
  const me = Keypair.generate();
  const ixs = [gm.buildSettleInstruction({ cluster: 'devnet', mint: Keypair.generate().publicKey })];
  assert.equal(await printOrSend({ mode: dry, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH }, 'settle', me.publicKey, me, ixs), null);
  assert.equal(f.sent.length, 0);

  assert.equal(await printOrSend({ mode: sending, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH }, 'settle', me.publicKey, me, ixs), 'sig1');
  assert.equal(f.sent.length, 1);
  assert.ok(f.sent[0]?.feePayer?.equals(me.publicKey));
  assert.equal(f.sent[0]?.verifySignatures(), true);

  // The RPC now answers for mainnet: refused before anything is sent.
  f.genesis = MAINNET_GENESIS;
  await rejects(printOrSend({ mode: sending, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH }, 'settle', me.publicKey, me, ixs), /REFUSED/);
  assert.equal(f.sent.length, 1);
  // A start-up check that was not devnet, or none: refused.
  f.genesis = DEVNET_GENESIS_HASH;
  await rejects(printOrSend({ mode: sending, connection: f.connection, genesisHash: MAINNET_GENESIS }, 'settle', me.publicKey, me, ixs));
  await rejects(printOrSend({ mode: sending, connection: f.connection, genesisHash: null }, 'settle', me.publicKey, me, ixs));
  // A keypair that is not the fee payer, or none.
  await rejects(printOrSend({ mode: sending, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH }, 'settle', Keypair.generate().publicKey, me, ixs));
  await rejects(printOrSend({ mode: sending, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH }, 'settle', me.publicKey, null, ixs));
  assert.equal(f.sent.length, 1);
});

test('migrate: after 6030 from the launchpad, once more with exactly Config.fallback_amm_config; other errors are not retried', async () => {
  const configSnap = snap(gm.launchpadConfigAddress('devnet'), gm.launchpadProgramId('devnet'), fromHex(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data));
  const tier8 = gm.raydiumAmmConfigAddress('devnet', 8);
  const config = gm.decodeLaunchpadConfig(editConfig(configSnap, { fallbackAmmConfig: tier8 }).data);
  const me = Keypair.generate();
  const mint = Keypair.generate().publicKey;
  const launchpad = gm.launchpadProgramId('devnet').toBase58();
  const preflight6030 = Object.assign(new Error('Transaction simulation failed: Error processing Instruction 1: custom program error: 0x178e'), {
    transactionError: { message: 'x', logs: [`Program ${launchpad} failed: custom program error: 0x178e`] },
  });
  const s = (f: Fake) => ({ mode: sending, connection: f.connection, genesisHash: DEVNET_GENESIS_HASH });

  const f = fakeConnection();
  f.failNext = [preflight6030];
  assert.equal(await migrateWithFallback(s(f), me.publicKey, me, mint, config), 'sig2');
  assert.equal(f.sent.length, 2);
  const slot = (t: Transaction | undefined): PublicKey | undefined => t?.instructions[1]?.keys[23]?.pubkey;
  assert.ok(slot(f.sent[0])?.equals(gm.launchpadProgramId('devnet')));
  assert.ok(slot(f.sent[1])?.equals(tier8));
  assert.ok(f.sent[1]?.instructions[1]?.keys[10]?.pubkey.equals(config.raydiumAmmConfig));
  assert.equal(new Uint8Array(f.sent[1]?.instructions[0]?.data ?? []).join(), '2,128,26,6,0');

  // Another error: thrown, no second attempt.
  const g = fakeConnection();
  g.failNext = [new Error('Transaction simulation failed: Error processing Instruction 1: custom program error: 0x1777')];
  await rejects(migrateWithFallback(s(g), me.publicKey, me, mint, config), TransactionFailed);
  assert.equal(g.sent.length, 1);
  // 6030 but no fallback stored: thrown, no second attempt.
  const h = fakeConnection();
  h.failNext = [preflight6030];
  await rejects(migrateWithFallback(s(h), me.publicKey, me, mint, gm.decodeLaunchpadConfig(configSnap.data)), TransactionFailed);
  assert.equal(h.sent.length, 1);
});
