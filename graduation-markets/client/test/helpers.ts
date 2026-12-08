// Shared by the tests: reading the golden vectors and comparing instructions.

import { readFileSync } from 'node:fs';
import type { TransactionInstruction } from '@solana/web3.js';

/** The `body` of a file in golden/ (written by tests-svm/tests/golden.rs). */
export function golden<T>(name: string): T {
  const text = readFileSync(new URL(`../golden/${name}`, import.meta.url), 'utf8');
  return (JSON.parse(text) as { body: T }).body;
}

export function hex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

export function fromHex(text: string): Uint8Array {
  if (text.length % 2 !== 0 || !/^[0-9a-f]*$/.test(text)) throw new Error(`not hex: ${text.slice(0, 20)}`);
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

export interface KeyJson {
  readonly pubkey: string;
  readonly isSigner: boolean;
  readonly isWritable: boolean;
}

export interface IxJson {
  readonly programId: string;
  readonly keys: readonly KeyJson[];
  readonly data: string;
}

/** An instruction in the form golden.rs writes it. */
export function ixToJson(ix: TransactionInstruction): IxJson {
  return {
    programId: ix.programId.toBase58(),
    keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), isSigner: k.isSigner, isWritable: k.isWritable })),
    data: hex(ix.data),
  };
}

export interface ReservesJson {
  readonly realSol: string;
  readonly realToken: string;
}

export function reserves(r: ReservesJson): { realSol: bigint; realToken: bigint } {
  return { realSol: BigInt(r.realSol), realToken: BigInt(r.realToken) };
}
