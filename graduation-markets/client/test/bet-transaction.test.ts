// buildBetTransaction and checkBetTransaction (DESIGN.md 3.3, 4.1): the check accepts what
// the builder makes and refuses every tampered copy. Throwaway keys from fixed seeds, in
// memory only; nothing is sent anywhere.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  AddressLookupTableAccount,
  Keypair,
  PublicKey,
  SystemProgram,
  Transaction,
  TransactionInstruction,
  TransactionMessage,
  VersionedTransaction,
} from '@solana/web3.js';
import { Buffer } from 'buffer';
import * as gm from '../gradmarket.ts';

const seeded = (n: number): Keypair => Keypair.fromSeed(new Uint8Array(32).fill(n));
const wallet = seeded(1);
const attacker = seeded(2);
const mint = seeded(3).publicKey;
const otherMint = seeded(4).publicKey;
const blockhash = seeded(5).publicKey.toBase58();
const CLUSTER: gm.Cluster = 'devnet';
const AMOUNT = 50_000_000n;

const expectation: gm.BetExpectation = { cluster: CLUSTER, wallet: wallet.publicKey, mint, side: gm.SIDE_YES, amount: AMOUNT };

function betIx(over: { side?: number; amount?: bigint; bettor?: PublicKey; cluster?: gm.Cluster } = {}): TransactionInstruction {
  return gm.buildBetInstruction({
    cluster: over.cluster ?? CLUSTER,
    bettor: over.bettor ?? wallet.publicKey,
    mint,
    side: over.side ?? gm.SIDE_YES,
    amount: over.amount ?? AMOUNT,
  });
}

function legacy(instructions: TransactionInstruction[], feePayer: PublicKey = wallet.publicKey): Transaction {
  const tx = new Transaction();
  tx.feePayer = feePayer;
  tx.recentBlockhash = blockhash;
  tx.add(...instructions);
  return tx;
}

function bytesOf(tx: Transaction): Uint8Array {
  return new Uint8Array(tx.serialize({ requireAllSignatures: false, verifySignatures: false }));
}

function accepted(tx: gm.TransactionLike, exp: gm.BetExpectation = expectation): void {
  const verdict = gm.checkBetTransaction(tx, exp);
  assert.deepEqual(verdict, { ok: true });
}

function refused(tx: gm.TransactionLike, why: RegExp, exp: gm.BetExpectation = expectation): void {
  const verdict = gm.checkBetTransaction(tx, exp);
  assert.equal(verdict.ok, false, `expected a refusal matching ${why}`);
  if (!verdict.ok) assert.match(verdict.reason, why);
}

/** The bet instruction with its account list changed. */
function withKeys(change: (keys: TransactionInstruction['keys']) => TransactionInstruction['keys'], base = betIx()): TransactionInstruction {
  return new TransactionInstruction({ programId: base.programId, keys: change(base.keys.map((key) => ({ ...key }))), data: base.data });
}

function built(over: Partial<gm.BetTransactionParams> = {}): Transaction {
  return gm.buildBetTransaction({
    cluster: CLUSTER,
    wallet: wallet.publicKey,
    mint,
    side: gm.SIDE_YES,
    amount: AMOUNT,
    recentBlockhash: blockhash,
    ...over,
  });
}

test('the check accepts what the builder makes, in every form', () => {
  const tx = built();
  assert.equal(tx.instructions.length, 1);
  accepted(tx);
  const bytes = bytesOf(tx);
  accepted(bytes);
  accepted(Buffer.from(bytes));
  accepted(gm.encodeTransactionBase64(tx));
  accepted(Transaction.from(bytes));
  // Both sides, both clusters, the smallest and the largest bet a wallet can make.
  for (const cluster of ['default', 'devnet'] as const) {
    for (const side of [gm.SIDE_YES, gm.SIDE_NO]) {
      for (const amount of [gm.MIN_BET, gm.WALLET_SIDE_CAP]) {
        accepted(built({ cluster, side, amount }), { cluster, wallet: wallet.publicKey, mint, side, amount });
      }
    }
  }
  // Addresses given as text work the same.
  accepted(built({ wallet: wallet.publicKey.toBase58(), mint: mint.toBase58() }), { ...expectation, wallet: wallet.publicKey.toBase58(), mint: mint.toBase58() });
});

test('the transaction is the bet of DESIGN.md 2.6 and nothing else', () => {
  const tx = built();
  const message = tx.compileMessage();
  assert.equal(message.header.numRequiredSignatures, 1);
  assert.ok(message.accountKeys[0]?.equals(wallet.publicKey));
  const ix = tx.instructions[0];
  assert.ok(ix !== undefined);
  assert.ok(ix.programId.equals(gm.graduationMarketsProgramId(CLUSTER)));
  assert.equal(ix.data.length, 17);
  const market = gm.marketAddress(CLUSTER, mint);
  assert.deepEqual(
    ix.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]),
    [
      [wallet.publicKey.toBase58(), true, true],
      [mint.toBase58(), false, false],
      [gm.bondingCurveAddress(CLUSTER, mint).toBase58(), false, false],
      [gm.launchpadConfigAddress(CLUSTER).toBase58(), false, false],
      [market.toBase58(), false, true],
      [gm.positionAddress(CLUSTER, market, wallet.publicKey).toBase58(), false, true],
      [gm.WELL_KNOWN.systemProgram, false, false],
    ],
  );
});

test('a signed copy and Compute Budget instructions within the limits pass', () => {
  const signed = built();
  signed.sign(wallet);
  accepted(signed);
  accepted(new Uint8Array(signed.serialize()));
  accepted(built({ computeUnitLimit: 100_000, computeUnitPriceMicroLamports: 50_000n }));
  accepted(built({ computeUnitPriceMicroLamports: 50n }));
  accepted(built({ computeUnitLimit: 200_000 }));
  // 200,000 units at 1,000,000 micro-lamports = 200,000 lamports: above the default ceiling,
  // so the builder refuses it as the check does (review finding client:R2) ...
  assert.throws(() => built({ computeUnitLimit: 200_000, computeUnitPriceMicroLamports: 1_000_000n }), /priority fee of up to 200000 lamports/);
  // ... unless the caller raises the ceiling on purpose, for the builder and the check alike.
  const dear = built({ computeUnitLimit: 200_000, computeUnitPriceMicroLamports: 1_000_000n, maxPriorityFeeLamports: 200_000n });
  refused(dear, /priority fee/);
  accepted(dear, { ...expectation, maxPriorityFeeLamports: 200_000n });
  // A price without a limit counts the most units a transaction can use.
  assert.throws(() => built({ computeUnitPriceMicroLamports: 100_000n }), /priority fee/);
  refused(legacy([gm.buildSetComputeUnitPriceInstruction(100_000n), betIx()]), /priority fee/);
  // The floor (client:R1): a limit of 100,000 units passes; 99,999 or 1 is refused, because
  // no bet runs in it and the bettor would pay the fee for nothing.
  const cb = new PublicKey(gm.WELL_KNOWN.computeBudgetProgram);
  accepted(legacy([gm.buildSetComputeUnitLimitInstruction(gm.MIN_COMPUTE_UNIT_LIMIT), betIx()]));
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([2, 0x9f, 0x86, 0x01, 0]) }), betIx()]), /below 100,000/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([2, 1, 0, 0, 0]) }), gm.buildSetComputeUnitPriceInstruction(1n), betIx()]), /below 100,000/);
});

test('tampered copies of DESIGN.md 3.3 are refused', () => {
  // An added System transfer.
  refused(legacy([betIx(), SystemProgram.transfer({ fromPubkey: wallet.publicKey, toPubkey: attacker.publicKey, lamports: 1_000_000_000n })]), /another program/);
  refused(legacy([SystemProgram.transfer({ fromPubkey: wallet.publicKey, toPubkey: attacker.publicKey, lamports: 1n }), betIx()]), /another program/);
  // The other side.
  refused(legacy([betIx({ side: gm.SIDE_NO })]), /side and amount/);
  refused(built(), /side and amount/, { ...expectation, side: gm.SIDE_NO });
  // Another amount.
  refused(legacy([betIx({ amount: AMOUNT + 1n })]), /side and amount/);
  refused(legacy([betIx({ amount: gm.WALLET_SIDE_CAP })]), /side and amount/);
  // Another fee payer.
  refused(legacy([betIx()], attacker.publicKey), /only signer|fee payer/);
  // A second bet.
  refused(legacy([betIx(), betIx()]), /more than one bet/);
  refused(legacy([betIx(), betIx({ side: gm.SIDE_NO, amount: gm.MIN_BET })]), /more than one bet|side and amount/);
  // The accounts in another order.
  const swap = (i: number, j: number) => (keys: TransactionInstruction['keys']) => {
    const a = keys[i];
    const b = keys[j];
    if (a === undefined || b === undefined) throw new Error('index');
    keys[i] = b;
    keys[j] = a;
    return keys;
  };
  refused(legacy([withKeys(swap(4, 5))]), /bet account 4/);
  refused(legacy([withKeys(swap(1, 2))]), /bet account 1/);
  refused(legacy([withKeys(swap(2, 3))]), /bet account 2/);
  refused(legacy([withKeys((keys) => keys.reverse())]), /bet account|fee payer|only signer/);
});

test('other tampering is refused too', () => {
  const base = betIx();
  // Another program id: the other cluster's build, or any program.
  refused(legacy([new TransactionInstruction({ programId: gm.graduationMarketsProgramId('default'), keys: base.keys, data: base.data })]), /another program/);
  refused(legacy([new TransactionInstruction({ programId: seeded(6).publicKey, keys: base.keys, data: base.data })]), /another program/);
  // The transaction is right but for another cluster than expected.
  refused(built({ cluster: 'default' }), /another program/);
  // An extra signer: in the bet, or in an extra instruction.
  refused(legacy([withKeys((keys) => keys.map((key, i) => (i === 1 ? { ...key, isSigner: true } : key)))]), /only signer/);
  const memo = new PublicKey('MemoSq4gqABAXKb96qnH8TysNRwQ6SpjC3qvLWDxu8r');
  refused(legacy([betIx(), new TransactionInstruction({ programId: memo, keys: [{ pubkey: attacker.publicKey, isSigner: true, isWritable: false }], data: Buffer.from('x') })]), /only signer/);
  refused(legacy([betIx(), new TransactionInstruction({ programId: memo, keys: [], data: Buffer.from('hello') })]), /another program/);
  // A different market or position address.
  const otherMarket = gm.marketAddress(CLUSTER, otherMint);
  refused(legacy([withKeys((keys) => keys.map((key, i) => (i === 4 ? { ...key, pubkey: otherMarket } : key)))]), /bet account 4/);
  const attackerPosition = gm.positionAddress(CLUSTER, gm.marketAddress(CLUSTER, mint), attacker.publicKey);
  refused(legacy([withKeys((keys) => keys.map((key, i) => (i === 5 ? { ...key, pubkey: attackerPosition } : key)))]), /bet account 5/);
  // The bet of another mint, or of another bettor.
  refused(legacy([gm.buildBetInstruction({ cluster: CLUSTER, bettor: wallet.publicKey, mint: otherMint, side: 1, amount: AMOUNT })]), /bet account/);
  refused(built(), /fee payer/, { ...expectation, wallet: attacker.publicKey });
  // Flags: a read-only account made writable, a writable one made read-only.
  refused(legacy([withKeys((keys) => keys.map((key, i) => (i === 1 ? { ...key, isWritable: true } : key)))]), /flag/);
  refused(legacy([withKeys((keys) => keys.map((key, i) => (i === 4 ? { ...key, isWritable: false } : key)))]), /flag/);
  // An eighth account, or one fewer.
  refused(legacy([withKeys((keys) => [...keys, { pubkey: attacker.publicKey, isSigner: false, isWritable: true }])]), /seven accounts/);
  refused(legacy([withKeys((keys) => keys.slice(0, 6))]), /seven accounts/);
  // Extra or missing instruction data.
  refused(legacy([new TransactionInstruction({ programId: base.programId, keys: base.keys, data: Buffer.concat([base.data, Buffer.from([0])]) })]), /side and amount/);
  refused(legacy([new TransactionInstruction({ programId: base.programId, keys: base.keys, data: Buffer.from(base.data.subarray(0, 16)) })]), /side and amount/);
  // No bet at all.
  refused(legacy([gm.buildSetComputeUnitLimitInstruction(100_000)]), /no bet/);
  // A durable-nonce advance in front.
  const nonce = seeded(7).publicKey;
  refused(legacy([SystemProgram.nonceAdvance({ noncePubkey: nonce, authorizedPubkey: wallet.publicKey }), betIx()]), /another program/);
  // Compute Budget instructions other than one unit limit and one unit price.
  const cb = new PublicKey(gm.WELL_KNOWN.computeBudgetProgram);
  refused(legacy([gm.buildSetComputeUnitLimitInstruction(100_000), gm.buildSetComputeUnitLimitInstruction(200_000), betIx()]), /two compute unit limits/);
  refused(legacy([gm.buildSetComputeUnitPriceInstruction(1n), gm.buildSetComputeUnitPriceInstruction(2n), betIx()]), /two compute unit prices/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([1, 0, 0, 4, 0]) }), betIx()]), /other than/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([4, 0, 0, 1, 0]) }), betIx()]), /other than/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([2, 0, 0, 1, 0, 0]) }), betIx()]), /other than/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [{ pubkey: attacker.publicKey, isSigner: false, isWritable: true }], data: Buffer.from([2, 160, 134, 1, 0]) }), betIx()]), /with accounts/);
  refused(legacy([new TransactionInstruction({ programId: cb, keys: [], data: Buffer.from([2, 0x80, 0x5d, 0x16, 0]) }), betIx()]), /above 1,400,000/);
  // A blockhash other than the one the caller fetched.
  refused(built(), /blockhash/, { ...expectation, recentBlockhash: seeded(8).publicKey.toBase58() });
  accepted(built(), { ...expectation, recentBlockhash: blockhash });
});

test('versioned transactions are refused, with or without an address lookup table', () => {
  const market = gm.marketAddress(CLUSTER, mint);
  const position = gm.positionAddress(CLUSTER, market, wallet.publicKey);
  const table = new AddressLookupTableAccount({
    key: seeded(9).publicKey,
    state: { deactivationSlot: 18446744073709551615n, lastExtendedSlot: 0, lastExtendedSlotStartIndex: 0, addresses: [market, position] },
  });
  const withTable = new TransactionMessage({ payerKey: wallet.publicKey, recentBlockhash: blockhash, instructions: [betIx()] }).compileToV0Message([table]);
  assert.equal(withTable.addressTableLookups.length, 1);
  const v0 = new VersionedTransaction(withTable);
  refused(v0, /versioned/);
  refused(v0.serialize(), /versioned/);
  refused(Buffer.from(v0.serialize()).toString('base64'), /versioned/);
  const plain = new VersionedTransaction(new TransactionMessage({ payerKey: wallet.publicKey, recentBlockhash: blockhash, instructions: [betIx()] }).compileToV0Message());
  refused(plain, /versioned/);
});

test('raw bytes: anything but the exact serialized transaction is refused', () => {
  const bytes = bytesOf(built());
  accepted(bytes);
  // Layout: 1 byte signature count, 64 bytes signature, then the message (header first).
  refused(new Uint8Array([...bytes, 0]), /trailing bytes/);
  refused(bytes.slice(0, bytes.length - 1), /truncated/);
  refused(bytes.slice(0, 40), /truncated/);
  refused(new Uint8Array(0), /cannot read/);
  // Two signature slots for a message that wants one.
  refused(new Uint8Array([2, ...bytes.slice(1, 65), ...new Uint8Array(64), ...bytes.slice(65)]), /only signer/);
  // One more account made writable through the header.
  const header = 65;
  const moreWritable = bytes.slice();
  moreWritable[header + 2] = (moreWritable[header + 2] ?? 0) - 1;
  refused(moreWritable, /flag|program account/);
  // The fee payer read-only, or a second required signature.
  const readonlyPayer = bytes.slice();
  readonlyPayer[header + 1] = 1;
  refused(readonlyPayer, /writable/);
  const twoSigners = bytes.slice();
  twoSigners[header] = 2;
  refused(twoSigners, /only signer/);
  // An account listed twice: the second key replaced by the wallet.
  const keyStart = header + 3 + 1;
  const twice = bytes.slice();
  twice.set(bytes.slice(keyStart, keyStart + 32), keyStart + 32);
  refused(twice, /twice/);
  // A non-canonical length prefix.
  refused(new Uint8Array([0x81, 0x00, ...bytes.slice(1)]), /cannot read/);
  // One more account in the message that no instruction uses (appended as read-only).
  const keyCount = bytes[header + 3] ?? 0;
  const keysEnd = keyStart + 32 * keyCount;
  const extra = new Uint8Array([
    ...bytes.slice(0, header + 2),
    (bytes[header + 2] ?? 0) + 1,
    keyCount + 1,
    ...bytes.slice(keyStart, keysEnd),
    ...attacker.publicKey.toBytes(),
    ...bytes.slice(keysEnd),
  ]);
  refused(extra, /other accounts/);
  // The same surgery with the wallet's own key appended is a duplicate.
  const again = extra.slice();
  again.set(wallet.publicKey.toBytes(), keysEnd);
  refused(again, /twice/);
});

test('text and other inputs are refused without throwing', () => {
  const text = gm.encodeTransactionBase64(built());
  accepted(text);
  refused(`${text}\n`, /base64/);
  refused(` ${text}`, /base64/);
  refused(`${text}====`, /base64/);
  refused(text.slice(0, text.length - 4), /cannot read|base64/);
  refused('not a transaction', /base64/);
  refused('', /base64/);
  for (const junk of [42, null, undefined, {}, [], true, { serialize: () => 'x' }, { serialize: () => { throw new Error('boom'); } }]) {
    refused(junk as unknown as gm.TransactionLike, /cannot read|not a transaction|boom/);
  }
  // A Transaction without a fee payer cannot be serialized: refused, not thrown.
  const noPayer = new Transaction();
  noPayer.recentBlockhash = blockhash;
  noPayer.add(betIx());
  refused(noPayer, /cannot read/);
  // A bad expectation is a refusal too.
  refused(built(), /side/, { ...expectation, side: 3 });
  refused(built(), /amount/, { ...expectation, amount: -1n });
  refused(built(), /cluster/, { ...expectation, cluster: 'mainnet' as unknown as gm.Cluster });
});

test('the builder refuses a bet that can only fail', () => {
  const bad: Partial<gm.BetTransactionParams>[] = [
    { side: 0 },
    { side: 3 },
    { amount: gm.MIN_BET - 1n },
    { amount: gm.WALLET_SIDE_CAP + 1n },
    { amount: -1n },
    { amount: 1n << 64n },
    { recentBlockhash: 'abc' },
    { recentBlockhash: ` ${blockhash}` },
    { cluster: 'mainnet' as unknown as gm.Cluster },
    { wallet: 'not an address' },
    { computeUnitLimit: 0 },
    { computeUnitLimit: 99_999 },
    { computeUnitLimit: 1_400_001 },
    { computeUnitPriceMicroLamports: -1n },
    { computeUnitPriceMicroLamports: 71_429n },
    { computeUnitLimit: 100_000, computeUnitPriceMicroLamports: 1_000_001n },
    { maxPriorityFeeLamports: -1n },
  ];
  for (const over of bad) assert.throws(() => built(over), RangeError, JSON.stringify(over, (_k, v: unknown) => (typeof v === 'bigint' ? v.toString() : v)));
  assert.throws(() => built({ amount: 5 as unknown as bigint }), RangeError, 'a number amount');
});
