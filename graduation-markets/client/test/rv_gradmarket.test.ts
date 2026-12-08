// rv_gradmarket.test.ts: the independent review of gradmarket.ts (1 December 2026), kept as
// tests. Its four findings (client:R1 to R4) are fixed; their tests below now require the
// refusal ("REGRESSION ...").
//
// It reads target/scratch/rv_client/rust_vectors.json (written by
// tests-svm/tests/rv_client.rs; the curve test skips, saying so, until it exists) and writes
// target/scratch/rv_client/accepted_bets.json, which rv_client.rs then sends in the
// sandbox. Order: `cargo test --test rv_client` in tests-svm, `npm test` here, then
// `cargo test --test rv_client` again. Throwaway keys from fixed seeds, in memory only;
// nothing is sent to any cluster.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import {
  ComputeBudgetInstruction,
  Keypair,
  PublicKey,
  SystemProgram,
  Transaction,
  TransactionInstruction,
  VersionedTransaction,
} from '@solana/web3.js';
import type { Message } from '@solana/web3.js';
import { Buffer } from 'buffer';
import * as gm from '../gradmarket.ts';

const SCRATCH = new URL('../../target/scratch/rv_client/', import.meta.url);
const GOLDEN = new URL('../golden/', import.meta.url);

// ---------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------

function sha256(text: string): Uint8Array {
  return new Uint8Array(createHash('sha256').update(text).digest());
}

function hex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

function fromHex(text: string): Uint8Array {
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}

/** JSON with object keys sorted, so two objects compare whatever their key order. */
function canon(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canon).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${canon(v)}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

/** xorshift64*: fixed seed, the same cases every run. */
class Rng {
  private state: bigint;
  constructor(seed: bigint) {
    this.state = seed;
  }
  next(): bigint {
    const mask = (1n << 64n) - 1n;
    let x = this.state;
    x ^= x >> 12n;
    x ^= (x << 25n) & mask;
    x ^= x >> 27n;
    this.state = x;
    return (x * 0x2545f4914f6cdd1dn) & mask;
  }
  int(n: number): number {
    return Number(this.next() % BigInt(n));
  }
}

const seedOf = (label: string): Uint8Array => sha256(`rv_client: ${label}`);
const C: gm.Cluster = 'default';
const GM_ID = gm.graduationMarketsProgramId(C);
const CB_ID = new PublicKey(gm.WELL_KNOWN.computeBudgetProgram);
const MINT_SEED = seedOf('mint');
const MINT = Keypair.fromSeed(MINT_SEED).publicKey;
const BLOCKHASH = Keypair.fromSeed(seedOf('blockhash')).publicKey;

function walletFor(i: number): { seed: Uint8Array; key: PublicKey } {
  const seed = seedOf(`wallet ${i}`);
  return { seed, key: Keypair.fromSeed(seed).publicKey };
}

// ---------------------------------------------------------------------------------------
// 1. The curve and payout corners that the Rust itself computed
// ---------------------------------------------------------------------------------------

interface ReservesJson { realSol: string; realToken: string }
interface CurveVector { fn: 'buy' | 'sell'; reserves: ReservesJson; amount: string; feeBps: number; out: Record<string, unknown> }
interface PayoutVector {
  fn: 'winner' | 'claim';
  stake?: string; winningPool?: string; losingPool?: string;
  state?: number; yesAmount?: string; noAmount?: string; yesPool?: string; noPool?: string;
  out: { value?: string; error?: string };
}

function reservesOut(r: gm.Reserves): ReservesJson {
  return { realSol: r.realSol.toString(), realToken: r.realToken.toString() };
}

test('curve.rs and payout.rs corners: gradmarket.ts gives the Rust result or the Rust error, every time', (t) => {
  const file = new URL('rust_vectors.json', SCRATCH);
  if (!existsSync(file)) {
    t.skip('run (cd tests-svm && cargo test --test rv_client) first');
    return;
  }
  const body = JSON.parse(readFileSync(file, 'utf8')) as { curve: CurveVector[]; payouts: PayoutVector[] };
  const mismatches: string[] = [];
  for (const v of body.curve) {
    const r = { realSol: BigInt(v.reserves.realSol), realToken: BigInt(v.reserves.realToken) };
    let got: unknown;
    try {
      if (v.fn === 'buy') {
        const q = gm.quoteBuy(r, BigInt(v.amount), v.feeBps);
        got = { tokensOut: q.tokensOut.toString(), solToCurve: q.solToCurve.toString(), fee: q.fee.toString(), completes: q.completes, after: reservesOut(q.reservesAfter) };
      } else {
        const q = gm.quoteSell(r, BigInt(v.amount), v.feeBps);
        got = { solFromCurve: q.solFromCurve.toString(), fee: q.fee.toString(), solToSeller: q.solToSeller.toString(), after: reservesOut(q.reservesAfter) };
      }
    } catch (e) {
      got = e instanceof gm.CurveError ? { error: e.kind } : { thrown: String(e) };
    }
    if (canon(got) !== canon(v.out)) mismatches.push(`${canon(v)} -> ${canon(got)}`);
  }
  for (const v of body.payouts) {
    let got: unknown;
    try {
      const value = v.fn === 'winner'
        ? gm.winnerPayout(BigInt(v.stake ?? ''), BigInt(v.winningPool ?? ''), BigInt(v.losingPool ?? ''))
        : gm.claimAmount(v.state ?? -1, BigInt(v.yesAmount ?? ''), BigInt(v.noAmount ?? ''), BigInt(v.yesPool ?? ''), BigInt(v.noPool ?? ''));
      got = { value: value.toString() };
    } catch (e) {
      got = e instanceof gm.PayoutError ? { error: e.kind } : { thrown: String(e) };
    }
    if (canon(got) !== canon(v.out)) mismatches.push(`${canon(v)} -> ${canon(got)}`);
  }
  assert.deepEqual(mismatches.slice(0, 10), [], `${mismatches.length} of ${body.curve.length + body.payouts.length} vectors differ from the Rust`);
  assert.ok(body.curve.length > 20_000 && body.payouts.length > 5_000);
});

// ---------------------------------------------------------------------------------------
// 2. checkBetTransaction: an independent decoder, many shapes, and byte-level fuzzing
// ---------------------------------------------------------------------------------------

interface Expect { wallet: PublicKey; mint: PublicKey; side: number; amount: bigint }

function expectation(e: Expect): gm.BetExpectation {
  return { cluster: C, wallet: e.wallet, mint: e.mint, side: e.side, amount: e.amount };
}

/**
 * What the transaction really does, read with web3.js's own decoder instead of the
 * module's parser: null when it is one legacy transaction whose only signer and fee payer
 * is the wallet, whose only instructions are one bet with exactly the expected data and
 * accounts and Compute Budget unit limit or price, whose unit limit (if any) is enough for
 * a bet (at least 100,000 units), whose only writable accounts are the wallet, the market
 * and the position, and whose priority fee is within the ceiling.
 */
function oracle(bytes: Uint8Array, e: Expect, maxPriorityFee = gm.DEFAULT_MAX_PRIORITY_FEE_LAMPORTS): string | null {
  let vt: VersionedTransaction;
  try {
    vt = VersionedTransaction.deserialize(bytes);
  } catch (err) {
    return `web3.js cannot read it: ${String(err)}`;
  }
  if (vt.version !== 'legacy') return 'not a legacy transaction';
  if (!sameBytes(vt.serialize(), bytes)) return 'web3.js encodes what it read to other bytes';
  const m = vt.message as Message;
  if (vt.signatures.length !== 1 || m.header.numRequiredSignatures !== 1) return 'not exactly one signer';
  const keys = m.staticAccountKeys;
  const first = keys[0];
  if (first === undefined || !first.equals(e.wallet) || !m.isAccountWritable(0)) return 'the fee payer is not the wallet';
  const bet = gm.buildBetInstruction({ cluster: C, bettor: e.wallet, mint: e.mint, side: e.side, amount: e.amount });
  const allowedWritable = [bet.keys[0], bet.keys[4], bet.keys[5]].map((k) => k?.pubkey.toBase58());
  for (let i = 0; i < keys.length; i++) {
    if (m.isAccountWritable(i) && !allowedWritable.includes(keys[i]?.toBase58())) return `writable ${keys[i]?.toBase58()}`;
    if (i > 0 && m.isAccountSigner(i)) return `a second signer ${keys[i]?.toBase58()}`;
  }
  let bets = 0;
  let limit: number | null = null;
  let price: bigint | null = null;
  for (const ci of m.compiledInstructions) {
    const program = keys[ci.programIdIndex];
    if (program === undefined) return 'program index out of range';
    if (program.equals(GM_ID)) {
      bets += 1;
      if (!sameBytes(ci.data, bet.data)) return 'bet data';
      if (ci.accountKeyIndexes.length !== bet.keys.length) return 'bet account count';
      for (let n = 0; n < bet.keys.length; n++) {
        const idx = ci.accountKeyIndexes[n] ?? -1;
        const want = bet.keys[n];
        if (want === undefined || !keys[idx]?.equals(want.pubkey)) return `bet account ${n}`;
        if (m.isAccountSigner(idx) !== want.isSigner || m.isAccountWritable(idx) !== want.isWritable) return `bet account ${n} flags`;
      }
    } else if (program.equals(CB_ID)) {
      if (ci.accountKeyIndexes.length !== 0) return 'compute budget with accounts';
      const ix = new TransactionInstruction({ programId: CB_ID, keys: [], data: Buffer.from(ci.data) });
      let type: string;
      try {
        type = ComputeBudgetInstruction.decodeInstructionType(ix);
      } catch {
        return 'unknown compute budget instruction';
      }
      if (type === 'SetComputeUnitLimit') {
        if (limit !== null) return 'two limits';
        limit = ComputeBudgetInstruction.decodeSetComputeUnitLimit(ix).units;
      } else if (type === 'SetComputeUnitPrice') {
        if (price !== null) return 'two prices';
        price = BigInt(ComputeBudgetInstruction.decodeSetComputeUnitPrice(ix).microLamports);
      } else {
        return `compute budget ${type}`;
      }
    } else {
      return `a call of ${program.toBase58()}`;
    }
  }
  if (bets !== 1) return `${bets} bets`;
  if (limit !== null && limit < 100_000) return `a unit limit of ${limit}, too small for a bet`;
  const units = BigInt(Math.min(limit ?? 1_400_000, 1_400_000));
  const fee = price === null ? 0n : (price * units + 999_999n) / 1_000_000n;
  if (fee > maxPriorityFee) return `priority fee ${fee}`;
  return null;
}

function shortVec(n: number): number[] {
  const out: number[] = [];
  let v = n;
  for (;;) {
    const b = v & 0x7f;
    v >>= 7;
    if (v === 0) {
      out.push(b);
      return out;
    }
    out.push(b | 0x80);
  }
}

interface RawIx { readonly program: number; readonly accounts: readonly number[]; readonly data: Uint8Array }
interface RawTx {
  readonly signatures: number;
  readonly header: readonly [number, number, number];
  readonly keys: readonly PublicKey[];
  readonly blockhash: PublicKey;
  readonly ixs: readonly RawIx[];
}

/** A legacy transaction written byte by byte (unsigned: zero signatures). */
function encode(t: RawTx): Uint8Array {
  const out: number[] = [...shortVec(t.signatures)];
  for (let i = 0; i < 64 * t.signatures; i++) out.push(0);
  out.push(...t.header, ...shortVec(t.keys.length));
  for (const k of t.keys) out.push(...k.toBytes());
  out.push(...t.blockhash.toBytes(), ...shortVec(t.ixs.length));
  for (const ix of t.ixs) out.push(ix.program, ...shortVec(ix.accounts.length), ...ix.accounts, ...shortVec(ix.data.length), ...ix.data);
  return Uint8Array.from(out);
}

function u32le(v: number): number[] {
  return [v & 0xff, (v >>> 8) & 0xff, (v >>> 16) & 0xff, v >>> 24];
}

function u64le(v: bigint): number[] {
  const out: number[] = [];
  let x = v;
  for (let i = 0; i < 8; i++) {
    out.push(Number(x & 0xffn));
    x >>= 8n;
  }
  return out;
}

interface Shape {
  readonly side: number;
  readonly amount: bigint;
  readonly swapWritable: boolean;
  readonly readonlyOrder: readonly number[];
  readonly limit: number | null;
  readonly price: bigint | null;
  readonly place: 'before' | 'after' | 'split';
}

/** One bet in the given shape: key order, Compute Budget instructions and their place. */
function shapeTx(wallet: PublicKey, s: Shape): RawTx {
  const bet = gm.buildBetInstruction({ cluster: C, bettor: wallet, mint: MINT, side: s.side, amount: s.amount });
  const k = bet.keys.map((m) => m.pubkey);
  const [w, mint, curve, config, market, position, system] = k as [PublicKey, PublicKey, PublicKey, PublicKey, PublicKey, PublicKey, PublicKey];
  const writable = s.swapWritable ? [position, market] : [market, position];
  const usesCb = s.limit !== null || s.price !== null;
  const readonlyBase = [mint, curve, config, system, GM_ID, ...(usesCb ? [CB_ID] : [])];
  const readonly = s.readonlyOrder.filter((i) => i < readonlyBase.length).map((i) => readonlyBase[i] as PublicKey);
  const keys = [w, ...writable, ...readonly];
  const at = (key: PublicKey): number => keys.findIndex((x) => x.equals(key));
  const betIx: RawIx = { program: at(GM_ID), accounts: [w, mint, curve, config, market, position, system].map(at), data: bet.data };
  const limitIx: RawIx[] = s.limit === null ? [] : [{ program: at(CB_ID), accounts: [], data: Uint8Array.from([2, ...u32le(s.limit)]) }];
  const priceIx: RawIx[] = s.price === null ? [] : [{ program: at(CB_ID), accounts: [], data: Uint8Array.from([3, ...u64le(s.price)]) }];
  const ixs = s.place === 'before' ? [...limitIx, ...priceIx, betIx] : s.place === 'after' ? [betIx, ...priceIx, ...limitIx] : [...limitIx, betIx, ...priceIx];
  return { signatures: 1, header: [1, 0, readonly.length], keys, blockhash: BLOCKHASH, ixs };
}

function permutation(rng: Rng, n: number): number[] {
  const out = Array.from({ length: n }, (_, i) => i);
  for (let i = n - 1; i > 0; i--) {
    const j = rng.int(i + 1);
    const a = out[i] as number;
    out[i] = out[j] as number;
    out[j] = a;
  }
  return out;
}

interface SandboxCase {
  label: string; walletSeed: string; wallet: string; mintSeed: string; mint: string; side: number; amount: string; base64: string;
}

test('every transaction checkBetTransaction accepts is exactly one bet that can run: many shapes, read with an independent decoder; written out for the sandbox', () => {
  const rng = new Rng(0x1234_5678_9abc_def1n);
  const cases: SandboxCase[] = [];
  const refusedShapes: string[] = [];
  const amounts = [gm.MIN_BET, 12_345_678n, 10_000_001n];
  const cbChoices: [number | null, bigint | null][] = [
    [null, null], [200_000, null], [null, 71_428n], [200_000, 500_000n], [1_400_000, 71_428n], [100_000, 1_000_000n], [300_000, 0n],
  ];
  let n = 0;
  for (const [limit, price] of cbChoices) {
    for (const place of ['before', 'after', 'split'] as const) {
      if ((limit === null || price === null) && place === 'split') continue;
      for (let rep = 0; rep < 3; rep++) {
        const i = n++;
        const wallet = walletFor(i);
        const shape: Shape = {
          side: i % 2 === 0 ? gm.SIDE_YES : gm.SIDE_NO,
          amount: amounts[i % amounts.length] as bigint,
          swapWritable: rng.int(2) === 1,
          readonlyOrder: permutation(rng, 6),
          limit,
          price,
          place,
        };
        const bytes = encode(shapeTx(wallet.key, shape));
        const e: Expect = { wallet: wallet.key, mint: MINT, side: shape.side, amount: shape.amount };
        const verdict = gm.checkBetTransaction(bytes, expectation(e));
        const truth = oracle(bytes, e);
        assert.equal(truth, null, `shape ${i}: the independent decoder finds ${truth}`);
        if (!verdict.ok) {
          refusedShapes.push(`${i}: ${verdict.reason}`);
          continue;
        }
        // The same verdict for every input form.
        assert.deepEqual(gm.checkBetTransaction(Buffer.from(bytes).toString('base64'), expectation(e)), { ok: true });
        assert.deepEqual(gm.checkBetTransaction(Transaction.from(Buffer.from(bytes)), expectation(e)), { ok: true });
        cases.push({
          label: `shape ${i}: limit ${limit}, price ${price}, ${place}, ${shape.swapWritable ? 'position first' : 'market first'}`,
          walletSeed: hex(wallet.seed), wallet: wallet.key.toBase58(), mintSeed: hex(MINT_SEED), mint: MINT.toBase58(),
          side: shape.side, amount: shape.amount.toString(), base64: Buffer.from(bytes).toString('base64'),
        });
      }
    }
  }
  // What the module's own builder makes.
  for (const [limit, price] of [[undefined, undefined], [200_000, 500_000n], [undefined, 1n], [100_000, 1_000_000n]] as const) {
    const i = n++;
    const wallet = walletFor(i);
    const side = i % 2 === 0 ? gm.SIDE_YES : gm.SIDE_NO;
    const tx = gm.buildBetTransaction({
      cluster: C, wallet: wallet.key, mint: MINT, side, amount: gm.MIN_BET, recentBlockhash: BLOCKHASH.toBase58(),
      ...(limit === undefined ? {} : { computeUnitLimit: limit }),
      ...(price === undefined ? {} : { computeUnitPriceMicroLamports: price }),
    });
    const base64 = gm.encodeTransactionBase64(tx);
    const e: Expect = { wallet: wallet.key, mint: MINT, side, amount: gm.MIN_BET };
    assert.equal(oracle(Buffer.from(base64, 'base64'), e), null);
    assert.deepEqual(gm.checkBetTransaction(base64, expectation(e)), { ok: true });
    cases.push({
      label: `buildBetTransaction ${i}: limit ${limit}, price ${price}`,
      walletSeed: hex(wallet.seed), wallet: wallet.key.toBase58(), mintSeed: hex(MINT_SEED), mint: MINT.toBase58(),
      side, amount: gm.MIN_BET.toString(), base64,
    });
  }
  assert.deepEqual(refusedShapes, [], 'honest shapes the checker refuses (stricter than needed, not a loss)');
  mkdirSync(SCRATCH, { recursive: true });
  // `checkerFloor` tells rv_client.rs that every case was accepted by a checker with the
  // 100,000-unit floor, so each must run as a bet (a file from before the fix has none).
  writeFileSync(new URL('accepted_bets.json', SCRATCH), JSON.stringify({ cluster: C, checkerFloor: gm.MIN_COMPUTE_UNIT_LIMIT, cases }, null, 1));
  assert.ok(cases.length >= 40, `${cases.length} cases`);
});

test('REGRESSION client:R1: a unit limit below 100,000 is refused in every place, and the builder cannot make one', () => {
  let i = 7_100;
  for (const limit of [0, 1, 999, 24_353, 99_999]) {
    for (const price of [null, 1n, 100_000_000_000n]) {
      for (const place of ['before', 'after', 'split'] as const) {
        if (price === null && place === 'split') continue;
        const wallet = walletFor(i++).key;
        const e: Expect = { wallet, mint: MINT, side: gm.SIDE_YES, amount: gm.MIN_BET };
        const bytes = encode(shapeTx(wallet, { side: e.side, amount: e.amount, swapWritable: false, readonlyOrder: [0, 1, 2, 3, 4, 5], limit, price, place }));
        assert.match(oracle(bytes, e) ?? '', /too small|priority fee/, `limit ${limit}: the independent decoder agrees it cannot be a bet that runs`);
        const verdict = gm.checkBetTransaction(bytes, expectation(e));
        assert.equal(verdict.ok, false, `limit ${limit}, price ${price}, ${place} was accepted`);
      }
    }
    assert.throws(() => gm.buildSetComputeUnitLimitInstruction(limit), RangeError);
    assert.throws(() => gm.buildBetTransaction({ cluster: C, wallet: walletFor(1).key, mint: MINT, side: 1, amount: gm.MIN_BET, recentBlockhash: BLOCKHASH.toBase58(), computeUnitLimit: limit }), RangeError);
  }
  // The floor itself is accepted, by the builder and by the checker.
  const w = walletFor(7_000).key;
  const tx = gm.buildBetTransaction({ cluster: C, wallet: w, mint: MINT, side: 1, amount: gm.MIN_BET, recentBlockhash: BLOCKHASH.toBase58(), computeUnitLimit: gm.MIN_COMPUTE_UNIT_LIMIT });
  assert.deepEqual(gm.checkBetTransaction(tx, expectation({ wallet: w, mint: MINT, side: 1, amount: gm.MIN_BET })), { ok: true });
});

test('byte-level fuzzing: nothing the checker accepts does more than the one expected bet', () => {
  const rng = new Rng(0xfeed_beef_0bad_cafen);
  const wallet = walletFor(9_999).key;
  const e: Expect = { wallet, mint: MINT, side: gm.SIDE_NO, amount: 77_777_777n };
  const bases = [
    encode(shapeTx(wallet, { side: e.side, amount: e.amount, swapWritable: false, readonlyOrder: [0, 1, 2, 3, 4, 5], limit: 200_000, price: 400_000n, place: 'split' })),
    encode(shapeTx(wallet, { side: e.side, amount: e.amount, swapWritable: true, readonlyOrder: [5, 4, 3, 2, 1, 0], limit: null, price: null, place: 'before' })),
    Buffer.from(gm.encodeTransactionBase64(gm.buildBetTransaction({ cluster: C, wallet, mint: MINT, side: e.side, amount: e.amount, recentBlockhash: BLOCKHASH.toBase58(), computeUnitLimit: 100_000 })), 'base64'),
  ].map((b) => new Uint8Array(b));
  for (const b of bases) assert.equal(oracle(b, e), null);

  const interesting = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0x7f, 0x80, 0x81, 0xfe, 0xff];
  let accepted = 0;
  let tried = 0;
  const wrongly: string[] = [];
  const changedMessages = new Set<string>();
  const judge = (bytes: Uint8Array, how: string, base: Uint8Array): void => {
    tried += 1;
    const verdict = gm.checkBetTransaction(bytes, expectation(e));
    if (!verdict.ok) return;
    accepted += 1;
    const truth = oracle(bytes, e);
    if (truth !== null) wrongly.push(`${how}: ${truth}`);
    // Accepted changes may touch only signature bytes, the blockhash, or Compute Budget
    // values within the bounds. Record any other change of the message.
    if (bytes.length === base.length) {
      const sigEnd = 65;
      const differs: number[] = [];
      for (let i = sigEnd; i < bytes.length; i++) if (bytes[i] !== base[i]) differs.push(i);
      if (differs.length > 0) changedMessages.add(hex(bytes.subarray(sigEnd)));
    } else {
      changedMessages.add(hex(bytes.subarray(65)));
    }
  };
  for (const base of bases) {
    // Every byte set to every interesting value, and to its neighbours.
    for (let p = 0; p < base.length; p++) {
      const orig = base[p] as number;
      for (const v of [...interesting, (orig + 1) & 0xff, (orig + 255) & 0xff]) {
        if (v === orig) continue;
        const m = base.slice();
        m[p] = v;
        judge(m, `byte ${p} = ${v}`, base);
      }
    }
    // Random edits: flips, inserts, deletes, copied ranges.
    for (let k = 0; k < 4_000; k++) {
      let m = base.slice();
      const edits = 1 + rng.int(3);
      for (let x = 0; x < edits; x++) {
        const kind = rng.int(5);
        const p = rng.int(m.length);
        if (kind === 0) m[p] = (m[p] as number) ^ (1 << rng.int(8));
        else if (kind === 1) m[p] = rng.int(256);
        else if (kind === 2) m = Uint8Array.from([...m.subarray(0, p), rng.int(256), ...m.subarray(p)]);
        else if (kind === 3) m = Uint8Array.from([...m.subarray(0, p), ...m.subarray(p + 1)]);
        else {
          const len = 1 + rng.int(40);
          const from = rng.int(m.length);
          m = Uint8Array.from([...m.subarray(0, p), ...m.subarray(from, from + len), ...m.subarray(p)]);
        }
      }
      judge(m, `random edit ${k}`, base);
    }
  }
  assert.deepEqual(wrongly.slice(0, 5), [], `${wrongly.length} accepted transactions do something else`);
  // The accepted changes of the message: only Compute Budget values and the blockhash.
  for (const msgHex of changedMessages) {
    const full = fromHex('01' + '00'.repeat(64) + msgHex);
    assert.equal(oracle(full, e), null);
  }
  assert.ok(tried > 10_000 && accepted > 0, `fuzz: ${tried} transactions tried, ${accepted} accepted`);
});

test('crafted attacks are refused', () => {
  const w = walletFor(5_000).key;
  const attacker = Keypair.fromSeed(seedOf('attacker')).publicKey;
  const e: Expect = { wallet: w, mint: MINT, side: gm.SIDE_YES, amount: gm.MIN_BET };
  const base = shapeTx(w, { side: e.side, amount: e.amount, swapWritable: false, readonlyOrder: [0, 1, 2, 3, 4, 5], limit: 200_000, price: 1n, place: 'before' });
  const betIx = base.ixs[2] as RawIx;
  const attacks: [string, RawTx][] = [];
  // A second, read-only signer that is not the wallet.
  attacks.push(['an extra read-only signer', { ...base, signatures: 2, header: [2, 1, base.header[2]], keys: [w, attacker, ...base.keys.slice(1)], ixs: base.ixs.map((ix) => ({ ...ix, program: ix.program + 1, accounts: ix.accounts.map((a) => (a === 0 ? 0 : a + 1)) })) }]);
  // The same bet twice.
  attacks.push(['the bet twice', { ...base, ixs: [...base.ixs, betIx] }]);
  // A bet with the program writable (header that leaves the last read-only key writable).
  attacks.push(['one read-only key fewer', { ...base, header: [1, 0, base.header[2] - 1] }]);
  // The bet sent to the Compute Budget program instead (data starting 0x5e).
  attacks.push(['bet data to Compute Budget', { ...base, ixs: [{ program: base.keys.findIndex((k) => k.equals(CB_ID)), accounts: [], data: betIx.data }, betIx] }]);
  // RequestHeapFrame and SetLoadedAccountsDataSizeLimit.
  for (const tag of [0, 1, 4, 5]) {
    attacks.push([`Compute Budget tag ${tag}`, { ...base, ixs: [{ program: base.keys.findIndex((k) => k.equals(CB_ID)), accounts: [], data: Uint8Array.from([tag, 0, 0, 1, 0]) }, betIx] }]);
  }
  // A unit price whose fee is one lamport over the ceiling (200,000 units).
  attacks.push(['priority fee one lamport over', encodeRawWithPrice(base, 500_000n + 5n)]);
  // Price with no limit: the checker counts 1,400,000 units.
  attacks.push(['price without a limit, over the ceiling at 1.4M units', { ...base, ixs: base.ixs.filter((ix) => ix.data[0] !== 2).map((ix) => (ix.data[0] === 3 ? { ...ix, data: Uint8Array.from([3, ...u64le(71_429n)]) } : ix)) }]);
  // A unit limit of 1 with a price the ceiling allows: the bet cannot run, the fee is paid.
  attacks.push(['a unit limit of 1', { ...base, ixs: base.ixs.map((ix) => (ix.data[0] === 2 ? { ...ix, data: Uint8Array.from([2, ...u32le(1)]) } : ix)) }]);
  // A System transfer to the attacker in front.
  const sys = base.keys.findIndex((k) => k.equals(SystemProgram.programId));
  attacks.push(['a System transfer', { ...base, ixs: [{ program: sys, accounts: [0, 1], data: Uint8Array.from([2, 0, 0, 0, ...u64le(1n)]) }, betIx] }]);
  // Added in the final check of 1 December: a unit limit whose data carries one byte more;
  // a `settle` of the same market (no account that the bet does not already name), behind
  // and in front of the bet; and the bet sent to the wallet's index as its program.
  attacks.push(['a unit limit with a trailing data byte', { ...base, ixs: base.ixs.map((ix) => (ix.data[0] === 2 && ix.data.length === 5 ? { ...ix, data: Uint8Array.from([...ix.data, 0]) } : ix)) }]);
  const [, , curveAt, configAt, marketAt] = betIx.accounts as [number, number, number, number, number];
  const settleIx: RawIx = { program: betIx.program, accounts: [marketAt, curveAt, configAt], data: fromHex(gm.INSTRUCTION_DISCRIMINATORS.settle) };
  attacks.push(['a settle of the same market behind the bet', { ...base, ixs: [...base.ixs, settleIx] }]);
  attacks.push(['a settle of the same market in front of the bet', { ...base, ixs: [settleIx, ...base.ixs] }]);
  attacks.push(['the bet sent to the wallet as its program', { ...base, ixs: base.ixs.map((ix) => (ix === betIx ? { ...ix, program: 0 } : ix)) }]);
  for (const [what, raw] of attacks) {
    const verdict = gm.checkBetTransaction(encode(raw), expectation(e));
    assert.equal(verdict.ok, false, `${what} was accepted`);
  }
});

function encodeRawWithPrice(base: RawTx, price: bigint): RawTx {
  return { ...base, ixs: base.ixs.map((ix) => (ix.data[0] === 3 && ix.data.length === 9 ? { ...ix, data: Uint8Array.from([3, ...u64le(price)]) } : ix)) };
}

// ---------------------------------------------------------------------------------------
// 3. The review's findings, now refused
// ---------------------------------------------------------------------------------------

test('REGRESSION client:R2: buildBetTransaction refuses any priority fee its own check would refuse', () => {
  const w = walletFor(6_000).key;
  const params = { cluster: C, wallet: w, mint: MINT, side: gm.SIDE_YES, amount: gm.MIN_BET, recentBlockhash: BLOCKHASH.toBase58() };
  const e = expectation({ wallet: w, mint: MINT, side: gm.SIDE_YES, amount: gm.MIN_BET });
  // 10^12 micro-lamports per unit: a caller that confuses lamports and micro-lamports, or
  // takes the price from an RPC answer. Up to 1.4 million SOL of fee: refused.
  assert.throws(() => gm.buildBetTransaction({ ...params, computeUnitPriceMicroLamports: 1_000_000_000_000n }), RangeError);
  // One micro-lamport per unit above the ceiling, with and without a limit.
  assert.throws(() => gm.buildBetTransaction({ ...params, computeUnitLimit: 200_000, computeUnitPriceMicroLamports: 500_001n }), /priority fee of up to 100001 lamports/);
  assert.doesNotThrow(() => gm.buildBetTransaction({ ...params, computeUnitLimit: 200_000, computeUnitPriceMicroLamports: 500_000n }));
  assert.throws(() => gm.buildBetTransaction({ ...params, computeUnitPriceMicroLamports: 71_429n }), RangeError);
  assert.doesNotThrow(() => gm.buildBetTransaction({ ...params, computeUnitPriceMicroLamports: 71_428n }));
  // A caller that raises the ceiling on purpose gets exactly what a checker with the same
  // ceiling accepts, and the default checker still refuses it.
  const dear = gm.buildBetTransaction({ ...params, computeUnitLimit: 200_000, computeUnitPriceMicroLamports: 1_000_000n, maxPriorityFeeLamports: 200_000n });
  assert.deepEqual(gm.checkBetTransaction(dear, { ...e, maxPriorityFeeLamports: 200_000n }), { ok: true });
  assert.equal(gm.checkBetTransaction(dear, e).ok, false);
  // A ceiling that is not a u64 is refused, not ignored.
  assert.throws(() => gm.buildBetTransaction({ ...params, maxPriorityFeeLamports: -1n }), RangeError);
});

test('REGRESSION client:R3: minOut takes at most 10% slippage; a limit of 0 still needs allowNoLimit; a looser limit is an explicit number', () => {
  const quoted = 34_000_000_000_000n; // 34 million tokens
  for (const bps of [1_001, 5_000, 9_999, 10_000, -1, 1.5]) assert.throws(() => gm.minOut(quoted, bps), RangeError, String(bps));
  assert.equal(gm.minOut(quoted, gm.MAX_SLIPPAGE_BPS), 30_600_000_000_000n, '10% below the quote');
  assert.equal(gm.minOut(quoted), 33_660_000_000_000n, 'the default 1%');
  const buyer = walletFor(7_000).key;
  // 0 is "no limit": only with the explicit flag (the crank's old-curve recipe).
  assert.throws(() => gm.buildBuyInstructions({ cluster: C, buyer, mint: MINT, solIn: 1_000_000_000n, minTokensOut: 0n }), RangeError);
  assert.throws(() => gm.buildSellInstruction({ cluster: C, seller: buyer, mint: MINT, tokensIn: quoted, minSolOut: 0n }), RangeError);
  assert.doesNotThrow(() => gm.buildBuyInstructions({ cluster: C, buyer, mint: MINT, solIn: 1_000_000_000n, minTokensOut: 0n, allowNoLimit: true }));
  // Any other number is the caller's explicit choice (README: only for a caller who knows why).
  assert.doesNotThrow(() => gm.buildBuyInstructions({ cluster: C, buyer, mint: MINT, solIn: 1_000_000_000n, minTokensOut: 1n }));
  assert.doesNotThrow(() => gm.buildSellInstruction({ cluster: C, seller: buyer, mint: MINT, tokensIn: quoted, minSolOut: 1n }));
});

test('REGRESSION client:R4: text with a broken character is refused in every string that goes on chain', () => {
  const creator = walletFor(8_000).key;
  const ok = { cluster: C, creator, mint: MINT, name: 'Rocket \u{1F680}', symbol: 'RKT', uri: 'https://example.invalid/\u{1F680}.json' };
  // Whole characters are fine, emoji included.
  assert.doesNotThrow(() => gm.buildCreateTokenInstruction(ok));
  // A name cut in the middle of an emoji, as a UTF-16 length limit in an input box can do.
  const cut = 'Rocket \u{1F680}'.slice(0, 8);
  assert.equal(cut.length, 8);
  const lowHalf = 'Rocket \u{1F680}'.slice(8);
  for (const broken of [cut, `${lowHalf}x`, `x${cut}y`, '\uDC00\uD800']) {
    assert.throws(() => gm.buildCreateTokenInstruction({ ...ok, name: broken }), /name contains a broken character/, JSON.stringify(broken));
    assert.throws(() => gm.buildCreateTokenInstruction({ ...ok, symbol: broken.slice(0, 9) || broken }), /symbol contains a broken character|symbol must be/);
    assert.throws(() => gm.buildCreateTokenInstruction({ ...ok, uri: `https://example.invalid/${broken}` }), /uri contains a broken character/);
  }
  // The byte-length limits are judged on the real text: 32 bytes of 4-byte characters.
  assert.doesNotThrow(() => gm.buildCreateTokenInstruction({ ...ok, name: '\u{1F680}'.repeat(8) }));
  assert.throws(() => gm.buildCreateTokenInstruction({ ...ok, name: '\u{1F680}'.repeat(9) }), /name must be 1 to 32 bytes/);
});

test('error 2005 is not read as "top up the position": on a settled market it comes from the market, and SOL sent there is lost (accounts:A-1)', () => {
  const entry = gm.GRADUATION_MARKETS_ERRORS[2005];
  assert.ok(entry !== undefined && entry.name === 'ConstraintRentExempt');
  assert.ok(!/needs a top-up/.test(entry.message), entry.message);
  assert.match(entry.message, /market or position/);
  assert.match(entry.message, /only while its market is open/);
});

// ---------------------------------------------------------------------------------------
// 4. Constants and addresses, derived again here
// ---------------------------------------------------------------------------------------

test('devnet and default constants equal the dry run and the program, derived independently', () => {
  const pda = (seeds: Uint8Array[], program: string): string => PublicKey.findProgramAddressSync(seeds, new PublicKey(program))[0].toBase58();
  const enc = (t: string): Uint8Array => new TextEncoder().encode(t);
  const dev = gm.CLUSTER_ADDRESSES.devnet;
  assert.equal(dev.graduationMarkets, '7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ');
  assert.equal(dev.launchpad, '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG');
  assert.equal(pda([enc('config')], dev.launchpad), 'FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr');
  assert.equal(dev.launchpadConfig, 'FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr');
  assert.equal(gm.launchpadFeeVaultAddress('devnet').toBase58(), '3eA5qZaf4nCi8qJDaS8x2nc5oxF8SGCydSN96wykYjYn');
  assert.equal(gm.launchpadEventAuthorityAddress('devnet').toBase58(), 'VBi6Fat9wFs79fvKWQ4XUQfE2DvHPc96sBkgrcGKK3b');
  assert.equal(gm.launchpadProgramDataAddress('devnet').toBase58(), 'B93JCQ3yUjaf9sLJqEs918Zj5TEtzzsRCMWxFLEm2F2L');
  assert.equal(dev.raydiumCpmm, 'DRaycpLY18LhpbydsBWbVJtxpNv9oXPgjRSfpF2bWpYb');
  assert.equal(dev.raydiumAmmConfig0, '5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy');
  assert.equal(pda([enc('amm_config'), Uint8Array.of(0, 0)], dev.raydiumCpmm), '5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy');
  assert.equal(gm.raydiumAmmConfigAddress('devnet', 8).toBase58(), '7K5fZrc5LPZjDSvQZ1LmWJJoas86PX55YWBDuFqsP4qN');
  assert.equal(dev.raydiumCreatePoolFee, '3oE58BKVt8KuYkGxx8zBojugnymWmBiyafWgMrnb6eYy');
  const def = gm.CLUSTER_ADDRESSES.default;
  assert.equal(pda([enc('config')], def.launchpad), def.launchpadConfig);
  assert.equal(pda([enc('amm_config'), Uint8Array.of(0, 0)], def.raydiumCpmm), def.raydiumAmmConfig0);
  // The devnet initialize of the dry run, byte for byte.
  const admin = walletFor(1).key;
  const init = gm.buildInitializeInstruction({ cluster: 'devnet', authority: admin, ammConfig: dev.raydiumAmmConfig0, feeBps: 100, migrationFee: 250_000_000n });
  assert.equal(hex(init.data), 'afaf6d1f0d989bed640080b2e60e00000000');
  // The devnet migrate names only devnet programs, and the devnet bet only devnet ids.
  const migrate = gm.buildMigrateInstruction({ cluster: 'devnet', payer: admin, mint: MINT, ammConfig: dev.raydiumAmmConfig0 });
  const defaultIds = [def.graduationMarkets, def.launchpad, def.launchpadConfig, def.raydiumCpmm, def.raydiumAmmConfig0, def.raydiumCreatePoolFee];
  for (const k of migrate.keys) assert.ok(!defaultIds.includes(k.pubkey.toBase58()), `devnet migrate names ${k.pubkey.toBase58()}`);
  const bet = gm.buildBetInstruction({ cluster: 'devnet', bettor: admin, mint: MINT, side: 1, amount: gm.MIN_BET });
  assert.equal(bet.programId.toBase58(), dev.graduationMarkets);
  for (const k of bet.keys) assert.ok(!defaultIds.includes(k.pubkey.toBase58()));
  // The program's own constants file says the same ids.
  const state = readFileSync(new URL('../../programs/graduation_markets/src/state.rs', import.meta.url), 'utf8');
  for (const id of [def.launchpad, def.launchpadConfig, dev.launchpad, dev.launchpadConfig]) assert.ok(state.includes(`pubkey!("${id}")`), id);
  const lib = readFileSync(new URL('../../programs/graduation_markets/src/lib.rs', import.meta.url), 'utf8');
  for (const id of [def.graduationMarkets, dev.graduationMarkets]) assert.ok(lib.includes(`declare_id!("${id}")`), id);
});

// ---------------------------------------------------------------------------------------
// 5. parseSolAmount against an independent reading
// ---------------------------------------------------------------------------------------

/** The amounts a person means, read character by character. */
function referenceParse(text: string): bigint | null {
  if (text.length === 0 || text.length > 32) return null;
  const dot = text.indexOf('.');
  const whole = dot < 0 ? text : text.slice(0, dot);
  const frac = dot < 0 ? '' : text.slice(dot + 1);
  const digits = (s: string): boolean => s.length > 0 && [...s].every((c) => c >= '0' && c <= '9');
  if (!digits(whole)) return null;
  if (whole.length > 1 && whole[0] === '0') return null;
  if (dot >= 0 && (!digits(frac) || frac.length > 9)) return null;
  let value = 0n;
  for (const c of whole) value = value * 10n + BigInt(c.charCodeAt(0) - 48);
  value *= 1_000_000_000n;
  let scale = 100_000_000n;
  for (const c of frac) {
    value += BigInt(c.charCodeAt(0) - 48) * scale;
    scale /= 10n;
  }
  return value > gm.U64_MAX ? null : value;
}

test('parseSolAmount accepts exactly what a person means, with the exact value', () => {
  const rng = new Rng(0x0a11_ce55_0000_0007n);
  const alphabet = ['0', '1', '5', '9', '.', '.', ',', ' ', '-', '+', 'e', 'E', '٠', '０', '\n', '_', 'x', ' ', '​'];
  const fixed = ['0', '0.0', '0.3', '1', '1.000000001', '18446744073.709551615', '18446744073.709551616', '0.1234567891', '00', '01', '.5', '5.', '1e-2', '-1', ' 1', '1 ', '', '٣', '１', '0x10', 'Infinity', 'NaN', '1_000', '1,5'];
  const inputs = [...fixed];
  for (let i = 0; i < 30_000; i++) {
    const len = 1 + rng.int(14);
    let s = '';
    for (let j = 0; j < len; j++) s += alphabet[rng.int(alphabet.length)];
    inputs.push(s);
  }
  for (let i = 0; i < 5_000; i++) inputs.push(`${rng.next()}.${rng.next().toString().slice(0, 1 + rng.int(10))}`);
  for (const text of inputs) {
    const want = referenceParse(text);
    let got: bigint | null;
    try {
      got = gm.parseSolAmount(text);
    } catch (e) {
      assert.ok(e instanceof RangeError, `${JSON.stringify(text)}: refused with a RangeError`);
      got = null;
    }
    assert.equal(got, want, JSON.stringify(text));
  }
});

// ---------------------------------------------------------------------------------------
// 6. The same results with the browser build of web3.js and the npm 'buffer' package
// ---------------------------------------------------------------------------------------

test('a browser-like bundle (web3.js browser build, npm buffer) gives the same bytes and verdicts as Node', async () => {
  const polyfill = new URL('../node_modules/buffer/index.js', import.meta.url).href;
  const web3Browser = new URL('../node_modules/@solana/web3.js/lib/index.browser.esm.js', import.meta.url).href;
  const inBrowserGraph = (parent: string | undefined): boolean =>
    parent !== undefined && (parent.includes('browser-bundle') || parent.includes('.browser.'));
  const hooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (inBrowserGraph(context.parentURL)) {
        if (specifier === 'buffer') return { url: polyfill, shortCircuit: true };
        if (specifier === '@solana/web3.js') return { url: web3Browser, shortCircuit: true };
        const browserContext = { ...context, conditions: ['browser', ...(context.conditions ?? [])] };
        try {
          return nextResolve(specifier, browserContext);
        } catch (e) {
          // A bundler resolves a folder to its index.js; Node's ESM loader does not.
          if ((e as { code?: string }).code === 'ERR_UNSUPPORTED_DIR_IMPORT') return nextResolve(`${specifier}/index.js`, browserContext);
          throw e;
        }
      }
      return nextResolve(specifier, context);
    },
  });
  try {
    const bundleUrl = '../gradmarket.ts?browser-bundle';
    const b = (await import(bundleUrl)) as typeof gm;
    const NpmBuffer = ((await import(polyfill)) as { Buffer: typeof Buffer }).Buffer;
    assert.notEqual(NpmBuffer, Buffer, 'the npm buffer package is a different Buffer than Node\'s');
    const w = walletFor(4_242).key;
    const params: gm.BetTransactionParams = { cluster: 'devnet', wallet: w.toBase58(), mint: MINT.toBase58(), side: 2, amount: 123_456_789n, recentBlockhash: BLOCKHASH.toBase58(), computeUnitLimit: 100_000, computeUnitPriceMicroLamports: 7n };
    const nodeB64 = gm.encodeTransactionBase64(gm.buildBetTransaction(params));
    const browserTx = b.buildBetTransaction(params);
    const browserB64 = b.encodeTransactionBase64(browserTx);
    assert.equal(browserB64, nodeB64, 'the same transaction bytes');
    // The bundle really is the other build with the other Buffer.
    const isNodeTransaction: boolean = (browserTx as unknown) instanceof Transaction;
    assert.ok(!isNodeTransaction, 'the browser build of web3.js');
    assert.ok(browserTx.serialize({ requireAllSignatures: false, verifySignatures: false }) instanceof NpmBuffer, 'web3.js uses the npm Buffer');
    assert.ok(b.buildObserveInstruction({ cluster: 'devnet', mint: MINT }).data instanceof NpmBuffer, 'gradmarket.ts uses the npm Buffer');
    const exp: gm.BetExpectation = { cluster: 'devnet', wallet: w, mint: MINT, side: 2, amount: 123_456_789n };
    assert.deepEqual(b.checkBetTransaction(nodeB64, exp), { ok: true });
    assert.deepEqual(b.checkBetTransaction(NpmBuffer.from(nodeB64, 'base64'), exp), { ok: true });
    assert.deepEqual(gm.checkBetTransaction(browserTx, exp), { ok: true }, 'Node module, browser-build Transaction');
    assert.deepEqual(b.checkBetTransaction(gm.buildBetTransaction(params), exp), { ok: true }, 'browser module, Node Transaction');
    // The fixes behave the same in the bundle.
    assert.throws(() => b.minOut(1_000n, 1_001), RangeError);
    assert.throws(() => b.buildBetTransaction({ ...params, computeUnitLimit: 99_999 }), RangeError);
    assert.throws(() => b.buildBetTransaction({ ...params, computeUnitPriceMicroLamports: 1_000_001n }), RangeError);
    // Non-canonical base64 forms are refused in both.
    for (const bad of [nodeB64.replace(/=+$/, ''), ` ${nodeB64}`, nodeB64.replace(/\+/g, '-').replace(/\//g, '_'), `${nodeB64}\n`]) {
      if (bad === nodeB64) continue;
      assert.equal(b.checkBetTransaction(bad, exp).ok, false, JSON.stringify(bad.slice(-4)));
      assert.equal(gm.checkBetTransaction(bad, exp).ok, false);
    }
    // Every builder and decoder gives the same bytes and values.
    const creator = walletFor(4_243).key;
    const same = (x: TransactionInstruction, y: TransactionInstruction): void => {
      assert.equal(x.programId.toBase58(), y.programId.toBase58());
      assert.deepEqual(x.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]), y.keys.map((k) => [k.pubkey.toBase58(), k.isSigner, k.isWritable]));
      assert.equal(hex(x.data), hex(y.data));
    };
    for (const c of ['default', 'devnet'] as const) {
      const ct = { cluster: c, creator, mint: MINT, name: 'Golden \u{1F680} Ω', symbol: 'GLD', uri: 'https://example.invalid/x.json' };
      same(b.buildCreateTokenInstruction(ct), gm.buildCreateTokenInstruction(ct));
      assert.throws(() => b.buildCreateTokenInstruction({ ...ct, name: 'Golden \u{1F680}'.slice(0, 8) }), RangeError);
      const buy = { cluster: c, buyer: creator, mint: MINT, solIn: 123_456_789_012n, minTokensOut: 4_567_890_123_456n };
      b.buildBuyInstructions(buy).forEach((ix, i) => same(ix, gm.buildBuyInstructions(buy)[i] as TransactionInstruction));
      const mig = { cluster: c, payer: creator, mint: MINT, ammConfig: gm.CLUSTER_ADDRESSES[c].raydiumAmmConfig0 };
      same(b.buildMigrateInstruction(mig), gm.buildMigrateInstruction(mig));
      same(b.buildClaimInstruction({ cluster: c, mint: MINT, owner: creator }), gm.buildClaimInstruction({ cluster: c, mint: MINT, owner: creator }));
    }
    const accounts = JSON.parse(readFileSync(new URL('accounts.json', GOLDEN), 'utf8')) as { body: { kind: string; data: string }[] };
    const json = (x: unknown): string => JSON.stringify(x, (_k, v: unknown) => (typeof v === 'bigint' ? `${v}n` : v instanceof PublicKey || (v !== null && typeof v === 'object' && typeof (v as { toBase58?: unknown }).toBase58 === 'function') ? (v as PublicKey).toBase58() : v));
    for (const v of accounts.body) {
      const data = NpmBuffer.from(v.data, 'hex');
      const decode = ({ bondingCurve: 'decodeBondingCurve', launchpadConfig: 'decodeLaunchpadConfig', market: 'decodeMarket', position: 'decodePosition', metadata: 'decodeTokenMetadata' } as Record<string, string>)[v.kind] as 'decodeMarket';
      assert.equal(json(b[decode](data)), json(gm[decode](fromHex(v.data))), v.kind);
    }
    assert.equal(json(b.quoteBuy(b.initialReserves(), 3_000_000_007n, 137)), json(gm.quoteBuy(gm.initialReserves(), 3_000_000_007n, 137)));
  } finally {
    hooks.deregister();
  }
});
