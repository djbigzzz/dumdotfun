// Build, sign, send, confirm - with a wallet and an RPC made up for the test, so nothing
// touches a network. What is checked: the order of the steps, that the bytes handed to the
// RPC are exactly the checked bet with a valid signature, that a launch carries both
// signatures, and that every failure ends as a sentence.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey, Transaction } from '@solana/web3.js';
import type { Connection } from '@solana/web3.js';
import * as gm from '../../client/gradmarket.ts';
import { NotDevnetError, Rpc } from '../src/chain/rpc.ts';
import { ActionFailure, SENT_NOT_SEEN, base58, signSendConfirm } from '../src/chain/send.ts';
import type { Step } from '../src/chain/send.ts';
import type { ConnectedWallet } from '../src/chain/wallets.ts';
import { buildBetAction, buildLaunchAction, checkBet } from '../src/logic/actions.ts';
import { DEVNET_GENESIS_HASH } from '../src/logic/config.ts';

const MINT = 'C3LQLX918oRUnKrXopqug3mRoxwaaSw4mqJc9ZELvu79';
const BLOCKHASH = 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG';

interface Fake {
  readonly rpc: Rpc;
  readonly sent: Uint8Array[];
  signRequests: number;
}

/** An RPC that answers from memory. `status` is what getSignatureStatuses reports. */
function fakeRpc(options: { status?: unknown; devnet?: boolean; height?: number }): Fake {
  const sent: Uint8Array[] = [];
  const connection = {
    getLatestBlockhash: async () => ({ blockhash: BLOCKHASH, lastValidBlockHeight: 100 }),
    sendRawTransaction: async (raw: Uint8Array) => {
      sent.push(new Uint8Array(raw));
      return `signature-${sent.length}`;
    },
    getSignatureStatuses: async () => ({ value: [options.status === undefined ? { err: null, confirmationStatus: 'confirmed' } : options.status] }),
    getBlockHeight: async () => options.height ?? 50,
  };
  const rpc = {
    url: 'memory',
    connection,
    read: async <T>(fn: (c: Connection) => Promise<T>): Promise<T> => fn(connection as unknown as Connection),
    ensureDevnet: async (): Promise<void> => {
      if (options.devnet === false) throw new NotDevnetError();
    },
  };
  return { rpc: rpc as unknown as Rpc, sent, signRequests: 0 };
}

function walletOf(keypair: Keypair, fake: Fake, refuse = false): ConnectedWallet {
  return {
    id: 'burner',
    label: 'test',
    address: keypair.publicKey.toBase58(),
    async signTransaction(transaction) {
      fake.signRequests += 1;
      if (refuse) throw Object.assign(new Error('User rejected the request.'), { code: 4001 });
      transaction.partialSign(keypair);
      return transaction;
    },
    async disconnect() {},
    onChange() {},
  };
}

test('a bet: the steps in order, and the bytes sent are the checked bet with the wallet\'s signature', async () => {
  const fake = fakeRpc({});
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_NO as gm.Side, amount: 250_000_000n };
  const steps: Step[] = [];
  const signature = await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], (step) => steps.push(step));
  assert.equal(signature, 'signature-1');
  assert.deepEqual(steps, ['preparing', 'signing', 'sending', 'confirming']);
  assert.equal(fake.signRequests, 1);
  assert.equal(fake.sent.length, 1);
  const raw = fake.sent[0]!;
  assert.deepEqual(checkBet(raw, params, BLOCKHASH), { ok: true });
  const sent = Transaction.from(raw);
  assert.equal(sent.verifySignatures(), true);
  assert.equal(sent.signatures.length, 1);
  assert.equal(sent.feePayer?.toBase58(), params.wallet);
});

test('a launch is signed by the wallet first and then by the new coin\'s own key', async () => {
  const fake = fakeRpc({});
  const creator = Keypair.generate();
  const mint = Keypair.generate();
  const signature = await signSendConfirm(
    fake.rpc,
    walletOf(creator, fake),
    (recent) => buildLaunchAction(creator.publicKey.toBase58(), mint.publicKey.toBase58(), 'My coin', 'MINE', '', recent),
    [mint],
    () => {},
  );
  assert.equal(signature, 'signature-1');
  const sent = Transaction.from(fake.sent[0]!);
  assert.equal(sent.signatures.length, 2);
  assert.equal(sent.verifySignatures(), true);
  assert.deepEqual(sent.signatures.map((s) => s.publicKey.toBase58()).sort(), [creator.publicKey.toBase58(), mint.publicKey.toBase58()].sort());
});

test('a refusal by the program comes back as its sentence, with the signature', async () => {
  const fake = fakeRpc({ status: { err: { InstructionError: [0, { Custom: 6009 }] }, confirmationStatus: 'confirmed' } });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.equal(failure.sentence, 'This side would go above 1 SOL; bet less.');
  assert.equal(failure.signature, 'signature-1');
});

test('cancelling in the wallet sends nothing', async () => {
  const fake = fakeRpc({});
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake, true), (recent) => buildBetAction(params, recent), [], () => {});
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.equal(failure.sentence, 'You cancelled in the wallet. Nothing was sent.');
  assert.equal(failure.signature, null);
  assert.equal(fake.sent.length, 0);
});

test('an RPC that is not devnet: the wallet is never asked and nothing is sent', async () => {
  const fake = fakeRpc({ devnet: false });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.match(failure.sentence, /not Solana devnet/);
  assert.equal(fake.signRequests, 0);
  assert.equal(fake.sent.length, 0);
});

test('a bet the builder refuses is never shown to the wallet', async () => {
  const fake = fakeRpc({});
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 1n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.match(failure.sentence, /smallest bet is 0\.01 SOL/);
  assert.equal(fake.signRequests, 0);
  assert.equal(fake.sent.length, 0);
});

/** An RPC whose answers are scripted call by call, to play a busy or broken network. */
function scriptedRpc(script: { send: (attempt: number, raw: Uint8Array) => string; status: (call: number) => unknown }): Fake & { sendCalls: number } {
  const sent: Uint8Array[] = [];
  let sendCalls = 0;
  let statusCalls = 0;
  const connection = {
    getLatestBlockhash: async () => ({ blockhash: BLOCKHASH, lastValidBlockHeight: 100 }),
    sendRawTransaction: async (raw: Uint8Array) => {
      sendCalls += 1;
      sent.push(new Uint8Array(raw));
      return script.send(sendCalls, raw);
    },
    getSignatureStatuses: async () => {
      statusCalls += 1;
      return { value: [script.status(statusCalls)] };
    },
    getBlockHeight: async () => 50,
  };
  const rpc = {
    url: 'memory',
    connection,
    read: async <T>(fn: (c: Connection) => Promise<T>): Promise<T> => fn(connection as unknown as Connection),
    ensureDevnet: async (): Promise<void> => {},
  };
  const fake = { rpc: rpc as unknown as Rpc, sent, signRequests: 0 };
  return Object.defineProperty(fake, 'sendCalls', { get: () => sendCalls }) as Fake & { sendCalls: number };
}

const CONFIRMED = { err: null, confirmationStatus: 'confirmed' };

test('a busy network while waiting for the confirmation is waited out: a bet that landed is reported done, never "try again"', async () => {
  // The 429s of 7 December: the bet landed, but the page said "the network is busy, try again".
  const fake = scriptedRpc({
    send: () => 'signature-1',
    status: (call) => {
      if (call <= 2) throw new Error('429 Too Many Requests: {"jsonrpc":"2.0","error":{"code":429}}');
      return CONFIRMED;
    },
  });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  const signature = await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  assert.equal(signature, 'signature-1');
  assert.equal(fake.sendCalls, 1);
});

test('a connection that breaks while sending: the page looks the transaction up by its own id instead of guessing', async () => {
  const fake = scriptedRpc({
    send: () => {
      throw new TypeError('fetch failed');
    },
    status: () => CONFIRMED,
  });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_NO as gm.Side, amount: 50_000_000n };
  const signature = await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  // The same signed bytes were offered 4 times; a transaction lands at most once.
  assert.equal(fake.sendCalls, 4);
  assert.ok(fake.sent.every((raw) => raw.length === fake.sent[0]!.length && raw.every((b, i) => b === fake.sent[0]![i])));
  // The id is the first signature of what was sent, in base58.
  const first = Transaction.from(fake.sent[0]!).signature;
  assert.ok(first !== null);
  assert.equal(signature, base58(first));
});

test('an RPC that turns every send away (429): nothing reached the network, so the page says so and sends nothing more', async () => {
  const fake = scriptedRpc({
    send: () => {
      throw new Error('429 Too Many Requests: rate limited');
    },
    status: () => CONFIRMED,
  });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], () => {});
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.equal(failure.signature, null);
  assert.equal(failure.sentence, 'The network is busy. Wait a few seconds and try again.');
  assert.equal(fake.sendCalls, 4);
});

test('anything that goes wrong after the transaction was sent is never "nothing was sent"', async () => {
  const fake = scriptedRpc({ send: () => 'signature-9', status: () => CONFIRMED });
  const keypair = Keypair.generate();
  const params = { wallet: keypair.publicKey.toBase58(), mint: MINT, side: gm.SIDE_YES as gm.Side, amount: 50_000_000n };
  let failure: unknown = null;
  try {
    await signSendConfirm(fake.rpc, walletOf(keypair, fake), (recent) => buildBetAction(params, recent), [], (step) => {
      if (step === 'confirming') throw new Error('something unexpected');
    });
  } catch (e) {
    failure = e;
  }
  assert.ok(failure instanceof ActionFailure);
  assert.equal(failure.signature, 'signature-9');
  assert.equal(failure.sentence, SENT_NOT_SEEN);
  assert.doesNotMatch(failure.sentence, /Nothing was sent/);
});

test('base58 of bytes, as Solana writes addresses and signatures', () => {
  for (let i = 0; i < 20; i++) {
    const key = Keypair.generate().publicKey;
    assert.equal(base58(key.toBytes()), key.toBase58());
  }
  assert.equal(base58(new Uint8Array(32)), '11111111111111111111111111111111');
  const leading = new Uint8Array(32);
  leading[31] = 1;
  assert.equal(base58(leading), new PublicKey(leading).toBase58());
});

test('the real Rpc class: only devnet\'s genesis hash passes, and a failed read is tried again', async () => {
  const good = new Rpc('http://127.0.0.1:9');
  (good.connection as unknown as { getGenesisHash: () => Promise<string> }).getGenesisHash = async () => DEVNET_GENESIS_HASH;
  await good.ensureDevnet();

  const other = new Rpc('http://127.0.0.1:9');
  (other.connection as unknown as { getGenesisHash: () => Promise<string> }).getGenesisHash = async () => '5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d';
  let refused: unknown = null;
  try {
    await other.ensureDevnet();
  } catch (e) {
    refused = e;
  }
  assert.ok(refused instanceof NotDevnetError);

  const flaky = new Rpc('http://127.0.0.1:9');
  const states: string[] = [];
  flaky.onState((s) => states.push(s));
  let calls = 0;
  const value = await flaky.read(async () => {
    calls += 1;
    if (calls === 1) throw new Error('429 Too Many Requests');
    return 7;
  });
  assert.equal(value, 7);
  assert.equal(calls, 2);
  assert.deepEqual(states, ['busy', 'ok']);
});
