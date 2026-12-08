// Proving from a program binary's own bytes which addresses it was built with
// (devnet/check-builds.ts), and comparing a deployed program with the local file.
//
// A program can hold an address in two forms: as 32 bytes in a row (a constant in
// read-only data) or split into four 8-byte immediates of `lddw` instructions (how the
// compiler loads a key it compares against). Both forms are searched; an address counts as
// present if either form is complete.

import { PublicKey } from '@solana/web3.js';
import { createHash } from 'node:crypto';
import { CLUSTER_ADDRESSES, WELL_KNOWN } from '../gradmarket.ts';

export interface NamedAddress {
  readonly name: string;
  readonly address: string;
}

export interface Presence {
  /** Occurrences of the 32 bytes in a row. */
  readonly contiguous: number;
  /** For each 8-byte quarter of the address: how many lddw instructions load it. */
  readonly immediateQuarters: readonly [number, number, number, number];
  readonly present: boolean;
}

function indexOfAll(hay: Uint8Array, needle: Uint8Array): number {
  let count = 0;
  outer: for (let i = 0; i + needle.length <= hay.length; i++) {
    for (let j = 0; j < needle.length; j++) if (hay[i + j] !== needle[j]) continue outer;
    count++;
  }
  return count;
}

/**
 * `lddw dst, imm64` is 16 bytes: opcode 0x18, registers, offset, the low 4 bytes of the
 * immediate, then a second slot (opcode 0) holding the high 4 bytes. Instructions are
 * 8-byte aligned.
 */
function lddwCount(bytes: Uint8Array, quarter: Uint8Array): number {
  let count = 0;
  for (let i = 0; i + 16 <= bytes.length; i += 8) {
    if (bytes[i] !== 0x18 || bytes[i + 8] !== 0) continue;
    let same = true;
    for (let j = 0; j < 4 && same; j++) same = bytes[i + 4 + j] === quarter[j] && bytes[i + 12 + j] === quarter[4 + j];
    if (same) count++;
  }
  return count;
}

export function presence(bytes: Uint8Array, address: string): Presence {
  const key = new PublicKey(address).toBytes();
  const contiguous = indexOfAll(bytes, key);
  const q = [0, 8, 16, 24].map((o) => lddwCount(bytes, key.subarray(o, o + 8))) as [number, number, number, number];
  return { contiguous, immediateQuarters: q, present: contiguous > 0 || q.every((n) => n > 0) };
}

export interface BuildExpectation {
  readonly what: string;
  readonly mustContain: readonly NamedAddress[];
  readonly mustNotContain: readonly NamedAddress[];
}

const D = CLUSTER_ADDRESSES.devnet;
const M = CLUSTER_ADDRESSES.default;

/** The launchpad's devnet build: the devnet program id and Raydium's devnet program, and neither mainnet one. */
export const LAUNCHPAD_DEVNET: BuildExpectation = {
  what: "the launchpad's devnet build (dumfun.so)",
  mustContain: [
    { name: 'launchpad devnet program id', address: D.launchpad },
    { name: 'Raydium CPMM devnet', address: D.raydiumCpmm },
  ],
  mustNotContain: [
    { name: 'launchpad mainnet/default program id', address: M.launchpad },
    { name: 'Raydium CPMM mainnet', address: M.raydiumCpmm },
  ],
};

/** This program's devnet build: its devnet id, the launchpad's devnet id and devnet Config, and none of the default ones. */
export const GRADUATION_MARKETS_DEVNET: BuildExpectation = {
  what: "graduation_markets' devnet build (graduation_markets.so)",
  mustContain: [
    { name: 'graduation_markets devnet program id', address: D.graduationMarkets },
    { name: 'launchpad devnet program id', address: D.launchpad },
    { name: 'launchpad devnet Config', address: D.launchpadConfig },
  ],
  mustNotContain: [
    { name: 'graduation_markets default program id', address: M.graduationMarkets },
    { name: 'launchpad mainnet/default program id', address: M.launchpad },
    { name: 'launchpad default Config', address: M.launchpadConfig },
  ],
};

export function sha256Hex(bytes: Uint8Array): string {
  return createHash('sha256').update(bytes).digest('hex');
}

export interface BinaryReport {
  readonly size: number;
  readonly sha256: string;
  readonly lines: readonly string[];
  readonly problems: readonly string[];
}

function describePresence(p: Presence): string {
  return `${p.contiguous} in a row, lddw quarters ${p.immediateQuarters.join('/')}`;
}

/** Size, SHA-256, and every expected and forbidden address with where it was found. */
export function checkBinary(bytes: Uint8Array, expectation: BuildExpectation): BinaryReport {
  const problems: string[] = [];
  const lines: string[] = [];
  const elf = bytes.length >= 4 && bytes[0] === 0x7f && bytes[1] === 0x45 && bytes[2] === 0x4c && bytes[3] === 0x46;
  if (!elf) problems.push(`${expectation.what}: not an ELF file`);
  for (const k of expectation.mustContain) {
    const p = presence(bytes, k.address);
    lines.push(`  contains ${k.name} ${k.address}: ${p.present ? 'YES' : 'NO'} (${describePresence(p)})`);
    if (!p.present) problems.push(`${expectation.what}: does not contain the ${k.name} ${k.address}`);
  }
  for (const k of expectation.mustNotContain) {
    const p = presence(bytes, k.address);
    const any = p.contiguous > 0 || p.immediateQuarters.some((n) => n > 0);
    lines.push(`  free of ${k.name} ${k.address}: ${any ? 'NO' : 'YES'} (${describePresence(p)})`);
    if (any) problems.push(`${expectation.what}: contains (part of) the ${k.name} ${k.address}`);
  }
  return { size: bytes.length, sha256: sha256Hex(bytes), lines, problems };
}

/** The newest modification time among the files (ms), and which file it is. */
export function newest(files: readonly { readonly path: string; readonly mtimeMs: number }[]): { path: string; mtimeMs: number } | null {
  let best: { path: string; mtimeMs: number } | null = null;
  for (const f of files) if (best === null || f.mtimeMs > best.mtimeMs) best = { path: f.path, mtimeMs: f.mtimeMs };
  return best;
}

/** A build older than its newest source file was made from other source than is there now. */
export function stalenessProblem(what: string, binaryMtimeMs: number, sources: readonly { readonly path: string; readonly mtimeMs: number }[]): string | null {
  const n = newest(sources);
  if (n === null) return `${what}: no source files found to compare with`;
  if (n.mtimeMs > binaryMtimeMs) {
    return `${what}: the build is older than its source (${n.path} changed ${new Date(n.mtimeMs).toISOString()}, the build is from ${new Date(binaryMtimeMs).toISOString()}): build it again`;
  }
  return null;
}

/** Two source trees, file by file (relative path -> SHA-256): the differences. */
export function compareTrees(a: ReadonlyMap<string, string>, b: ReadonlyMap<string, string>): string[] {
  const out: string[] = [];
  for (const [path, hash] of a) {
    const other = b.get(path);
    if (other === undefined) out.push(`${path}: only in the first`);
    else if (other !== hash) out.push(`${path}: differs`);
  }
  for (const path of b.keys()) if (!a.has(path)) out.push(`${path}: only in the second`);
  return out;
}

// =======================================================================================
// Upgradeable programs on chain (BPF Loader Upgradeable)
// =======================================================================================

export const PROGRAM_DATA_HEADER = 45;

/** A Program account (36 bytes: tag 2, then its ProgramData address). */
export function programDataAddressOf(programAccountData: Uint8Array): PublicKey {
  if (programAccountData.length !== 36 || programAccountData[0] !== 2 || programAccountData[1] !== 0 || programAccountData[2] !== 0 || programAccountData[3] !== 0) {
    throw new RangeError('not an upgradeable Program account');
  }
  return new PublicKey(programAccountData.slice(4, 36));
}

/** A ProgramData account: tag 3, slot, Option<upgrade authority>, then the ELF padded with zeros. */
export function decodeProgramData(data: Uint8Array): { upgradeAuthority: PublicKey | null; elf: Uint8Array } {
  if (data.length < PROGRAM_DATA_HEADER || data[0] !== 3 || data[1] !== 0 || data[2] !== 0 || data[3] !== 0) {
    throw new RangeError('not a ProgramData account');
  }
  const tag = data[12];
  if (tag !== 0 && tag !== 1) throw new RangeError('bad upgrade authority option');
  return { upgradeAuthority: tag === 1 ? new PublicKey(data.slice(13, 45)) : null, elf: data.subarray(PROGRAM_DATA_HEADER) };
}

/** Whether the deployed program is exactly the local file (the rest of the account zero). */
export function deployedMatches(programDataData: Uint8Array, local: Uint8Array): boolean {
  const { elf } = decodeProgramData(programDataData);
  if (elf.length < local.length) return false;
  for (let i = 0; i < local.length; i++) if (elf[i] !== local[i]) return false;
  for (let i = local.length; i < elf.length; i++) if (elf[i] !== 0) return false;
  return true;
}

export const BPF_LOADER_UPGRADEABLE = new PublicKey(WELL_KNOWN.bpfLoaderUpgradeable);
