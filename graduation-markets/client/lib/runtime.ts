// What every script in client/ shares: reading its settings, refusing any cluster but
// devnet before it sends, loading a keypair without ever printing it, reading accounts
// (from an RPC or from an offline snapshot), printing a transaction, sending one, and
// reading the program error out of a failure.
//
// The rule every script follows: without --send it only prints what it would send. With
// --send it first checks that the cluster's genesis hash is devnet's and refuses every
// other cluster. Every amount is a bigint.

import { Connection, Keypair, PublicKey, SYSVAR_CLOCK_PUBKEY, Transaction } from '@solana/web3.js';
import type { TransactionInstruction } from '@solana/web3.js';
import { readFileSync } from 'node:fs';
import { CLUSTER_ADDRESSES, INSTRUCTION_DISCRIMINATORS, WELL_KNOWN } from '../gradmarket.ts';
import type { Cluster } from '../gradmarket.ts';

/** The genesis hash of Solana devnet. Nothing is ever sent to a cluster with another one. */
export const DEVNET_GENESIS_HASH = 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG';

/** The largest serialized legacy transaction the network takes. */
export const MAX_TRANSACTION_BYTES = 1232;

// =======================================================================================
// Settings: arguments and environment variables
// =======================================================================================

export interface ArgSpec {
  /** Options without a value, such as "send". */
  readonly flags: readonly string[];
  /** Options with a value, such as "rpc" (given as --rpc URL or --rpc=URL). */
  readonly values: readonly string[];
}

export interface ParsedArgs {
  readonly flags: ReadonlySet<string>;
  readonly values: ReadonlyMap<string, string>;
}

/** Strict: an unknown option, a missing value or an option given twice is refused. */
export function parseArgs(argv: readonly string[], spec: ArgSpec): ParsedArgs {
  const flags = new Set<string>();
  const values = new Map<string, string>();
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i] ?? '';
    if (!arg.startsWith('--')) throw new Error(`unexpected argument "${arg}"`);
    const eq = arg.indexOf('=');
    const name = eq === -1 ? arg.slice(2) : arg.slice(2, eq);
    if (spec.flags.includes(name)) {
      if (eq !== -1) throw new Error(`--${name} takes no value`);
      if (flags.has(name)) throw new Error(`--${name} given twice`);
      flags.add(name);
    } else if (spec.values.includes(name)) {
      let value: string | undefined;
      if (eq !== -1) {
        value = arg.slice(eq + 1);
      } else {
        value = argv[i + 1];
        i += 1;
      }
      if (value === undefined || value === '' || value.startsWith('--')) throw new Error(`--${name} needs a value`);
      if (values.has(name)) throw new Error(`--${name} given twice`);
      values.set(name, value);
    } else {
      throw new Error(`unknown option --${name}`);
    }
  }
  return { flags, values };
}

/** An argument, else a non-empty environment variable, else undefined. */
export function setting(args: ParsedArgs, name: string, env: { readonly [k: string]: string | undefined }, envName: string): string | undefined {
  const fromArg = args.values.get(name);
  if (fromArg !== undefined) return fromArg;
  const fromEnv = env[envName];
  return fromEnv === undefined || fromEnv.trim() === '' ? undefined : fromEnv.trim();
}

export interface RunMode {
  /** True only with an explicit --send. */
  readonly send: boolean;
  readonly cluster: Cluster;
  readonly rpcUrl: string | null;
  /** An offline file of accounts to read instead of an RPC (dry run only). */
  readonly snapshotPath: string | null;
}

/** The options every script shares. */
export const COMMON_FLAGS = ['send', 'help'] as const;
export const COMMON_VALUES = ['rpc', 'cluster', 'snapshot'] as const;

/**
 * Decides how a script runs. Sending needs --send, an RPC and the devnet ids; a snapshot
 * or the sandbox ids ('default', usable only with a snapshot) can never be sent from.
 */
export function runMode(args: ParsedArgs, env: { readonly [k: string]: string | undefined }, needsChain: boolean): RunMode {
  const send = args.flags.has('send');
  const clusterText = args.values.get('cluster') ?? 'devnet';
  if (clusterText !== 'devnet' && clusterText !== 'default') throw new Error('--cluster must be devnet or default');
  const cluster: Cluster = clusterText;
  const rpcUrl = setting(args, 'rpc', env, 'GM_RPC_URL') ?? null;
  const snapshotPath = args.values.get('snapshot') ?? null;
  if (snapshotPath !== null && rpcUrl !== null && args.values.has('rpc')) throw new Error('give either --rpc or --snapshot, not both');
  if (cluster === 'default' && snapshotPath === null) throw new Error("--cluster default (the sandbox ids) works only with --snapshot");
  if (send) {
    if (snapshotPath !== null) throw new Error('--send cannot be used with --snapshot: a snapshot is offline');
    if (cluster !== 'devnet') throw new Error('--send works only with the devnet ids');
    if (rpcUrl === null) throw new Error('--send needs an RPC address: --rpc URL or GM_RPC_URL');
  }
  if (needsChain && rpcUrl === null && snapshotPath === null) {
    throw new Error('this script reads the chain: give --rpc URL (or GM_RPC_URL), or --snapshot FILE for an offline dry run');
  }
  return { send, cluster, rpcUrl: snapshotPath !== null ? null : rpcUrl, snapshotPath };
}

/** Refuses every cluster whose genesis hash is not devnet's. */
export function requireDevnetGenesis(genesisHash: string): void {
  if (genesisHash !== DEVNET_GENESIS_HASH) {
    throw new Error(`REFUSED: the RPC's cluster has genesis hash ${genesisHash}, not devnet's ${DEVNET_GENESIS_HASH}. Nothing was sent.`);
  }
}

/** The last check before anything is sent: --send given, devnet ids, an RPC whose genesis is devnet's. */
export function assertMaySend(mode: RunMode, genesisHash: string | null): void {
  if (!mode.send) throw new Error('dry run: nothing may be sent without --send');
  if (mode.cluster !== 'devnet' || mode.rpcUrl === null || mode.snapshotPath !== null) throw new Error('only devnet, through an RPC, may be sent to');
  if (genesisHash === null) throw new Error("the cluster's genesis hash was not checked");
  requireDevnetGenesis(genesisHash);
}

// =======================================================================================
// Keypairs: read from a path, never printed
// =======================================================================================

/**
 * A keypair from the text of a Solana CLI keypair file (a JSON list of 64 numbers). Every
 * error names only `what`: neither the file's text nor any part of it is ever put into a
 * message (JSON.parse's own messages quote the input, so they are replaced).
 */
export function parseKeypairJson(text: string, what: string): Keypair {
  const bad = (): Error => new Error(`${what}: not a keypair file (expected a JSON list of 64 numbers from 0 to 255)`);
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw bad();
  }
  if (!Array.isArray(parsed) || parsed.length !== 64) throw bad();
  const bytes = new Uint8Array(64);
  for (let i = 0; i < 64; i++) {
    const v: unknown = parsed[i];
    if (typeof v !== 'number' || !Number.isInteger(v) || v < 0 || v > 255) throw bad();
    bytes[i] = v;
  }
  try {
    return Keypair.fromSecretKey(bytes);
  } catch {
    throw new Error(`${what}: the file's public half does not match its secret half`);
  }
}

/** Reads a keypair file. Messages name the file, never its contents. */
export function loadKeypair(path: string, what: string): Keypair {
  let text: string;
  try {
    text = readFileSync(path, 'utf8');
  } catch {
    throw new Error(`${what}: cannot read the keypair file at the path given`);
  }
  return parseKeypairJson(text, what);
}

/** A list of keypair paths: separated by commas or semicolons. */
export function splitPathList(text: string): string[] {
  return text.split(/[;,]/).map((p) => p.trim()).filter((p) => p !== '');
}

// =======================================================================================
// Accounts and the chain
// =======================================================================================

export interface AccountSnapshot {
  readonly address: PublicKey;
  readonly owner: PublicKey;
  readonly lamports: bigint;
  readonly executable: boolean;
  readonly data: Uint8Array;
}

/** A getProgramAccounts filter, with raw bytes for memcmp. */
export type AccountFilter =
  | { readonly dataSize: number }
  | { readonly memcmp: { readonly offset: number; readonly bytes: Uint8Array } };

export function matchesFilters(data: Uint8Array, filters: readonly AccountFilter[]): boolean {
  for (const f of filters) {
    if ('dataSize' in f) {
      if (data.length !== f.dataSize) return false;
    } else {
      const { offset, bytes } = f.memcmp;
      if (offset + bytes.length > data.length) return false;
      for (let i = 0; i < bytes.length; i++) if (data[offset + i] !== bytes[i]) return false;
    }
  }
  return true;
}

const B58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';

/** Base58 of any bytes (for memcmp filters, which the RPC takes in base58). */
export function base58(bytes: Uint8Array): string {
  let n = 0n;
  for (const b of bytes) n = (n << 8n) | BigInt(b);
  let out = '';
  while (n > 0n) {
    out = B58_ALPHABET.charAt(Number(n % 58n)) + out;
    n /= 58n;
  }
  for (const b of bytes) {
    if (b !== 0) break;
    out = '1' + out;
  }
  return out;
}

export function hexToBytes(hex: string): Uint8Array {
  if (hex.length % 2 !== 0 || !/^[0-9a-fA-F]*$/.test(hex)) throw new Error('not hex');
  const out = new Uint8Array(hex.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hex.slice(2 * i, 2 * i + 2), 16);
  return out;
}

export function bytesToHex(bytes: Uint8Array): string {
  let out = '';
  for (const b of bytes) out += b.toString(16).padStart(2, '0');
  return out;
}

function readU64At(data: Uint8Array, offset: number): bigint {
  if (offset + 8 > data.length) throw new RangeError(`read past the end of the data at byte ${offset}`);
  let v = 0n;
  for (let i = 7; i >= 0; i--) v = (v << 8n) | BigInt(data[offset + i] ?? 0);
  return v;
}

/** The cluster clock: `unix_timestamp` (i64 at offset 32) of the Clock sysvar's 40 bytes. */
export function decodeClockUnixTimestamp(data: Uint8Array): bigint {
  if (data.length !== 40) throw new RangeError(`the Clock sysvar is 40 bytes, not ${data.length}`);
  const v = readU64At(data, 32);
  return v >= 1n << 63n ? v - (1n << 64n) : v;
}

/** The token amount of an SPL Token account (165 bytes: mint, owner, amount u64 at 64). */
export function decodeTokenAccount(data: Uint8Array): { mint: PublicKey; owner: PublicKey; amount: bigint } {
  if (data.length !== 165) throw new RangeError(`a token account is 165 bytes, not ${data.length}`);
  return { mint: new PublicKey(data.slice(0, 32)), owner: new PublicKey(data.slice(32, 64)), amount: readU64At(data, 64) };
}

/** Where a script reads accounts from. */
export interface Chain {
  readonly kind: 'rpc' | 'snapshot';
  genesisHash(): Promise<string>;
  /** Accounts at one moment, in the order asked; null where none exists. */
  accounts(addresses: readonly PublicKey[]): Promise<(AccountSnapshot | null)[]>;
  programAccounts(program: PublicKey, filters: readonly AccountFilter[]): Promise<AccountSnapshot[]>;
}

/** The cluster clock as the programs see it. */
export async function readClock(chain: Chain): Promise<bigint> {
  const [clock] = await chain.accounts([SYSVAR_CLOCK_PUBKEY]);
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  return decodeClockUnixTimestamp(clock.data);
}

export function rpcChain(url: string): { chain: Chain; connection: Connection } {
  const connection = new Connection(url, 'confirmed');
  const toSnapshot = (address: PublicKey, info: { lamports: number; owner: PublicKey; executable: boolean; data: Uint8Array }): AccountSnapshot => ({
    address,
    owner: info.owner,
    lamports: BigInt(info.lamports),
    executable: info.executable,
    data: new Uint8Array(info.data),
  });
  const chain: Chain = {
    kind: 'rpc',
    genesisHash: () => connection.getGenesisHash(),
    async accounts(addresses) {
      const out: (AccountSnapshot | null)[] = [];
      for (let i = 0; i < addresses.length; i += 100) {
        const chunk = addresses.slice(i, i + 100);
        const infos = await connection.getMultipleAccountsInfo([...chunk], 'confirmed');
        infos.forEach((info, j) => {
          const address = chunk[j];
          out.push(info === null || address === undefined ? null : toSnapshot(address, info));
        });
      }
      return out;
    },
    async programAccounts(program, filters) {
      const rows = await connection.getProgramAccounts(program, {
        commitment: 'confirmed',
        filters: filters.map((f) => ('dataSize' in f ? { dataSize: f.dataSize } : { memcmp: { offset: f.memcmp.offset, bytes: base58(f.memcmp.bytes) } })),
      });
      return rows.map((r) => toSnapshot(r.pubkey, r.account));
    },
  };
  return { chain, connection };
}

/** The file format of --snapshot: accounts at one moment, for an offline dry run. */
export interface SnapshotFile {
  readonly about?: string;
  readonly clockUnixTimestamp: string;
  readonly accounts: readonly {
    readonly address: string;
    readonly owner: string;
    readonly lamports: string;
    readonly executable?: boolean;
    readonly data: string;
  }[];
}

/** Clock sysvar bytes with only `unix_timestamp` filled in (for snapshots). */
export function clockData(unixTimestamp: bigint): Uint8Array {
  const out = new Uint8Array(40);
  let v = unixTimestamp < 0n ? unixTimestamp + (1n << 64n) : unixTimestamp;
  for (let i = 0; i < 8; i++) {
    out[32 + i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

export function snapshotChain(file: SnapshotFile): Chain {
  const byAddress = new Map<string, AccountSnapshot>();
  for (const a of file.accounts) {
    const address = new PublicKey(a.address);
    byAddress.set(address.toBase58(), {
      address,
      owner: new PublicKey(a.owner),
      lamports: BigInt(a.lamports),
      executable: a.executable === true,
      data: hexToBytes(a.data),
    });
  }
  const clock: AccountSnapshot = {
    address: SYSVAR_CLOCK_PUBKEY,
    owner: new PublicKey('Sysvar1111111111111111111111111111111111111'),
    lamports: 1n,
    executable: false,
    data: clockData(BigInt(file.clockUnixTimestamp)),
  };
  byAddress.set(SYSVAR_CLOCK_PUBKEY.toBase58(), clock);
  return {
    kind: 'snapshot',
    genesisHash: async () => 'offline-snapshot',
    accounts: async (addresses) => addresses.map((a) => byAddress.get(a.toBase58()) ?? null),
    programAccounts: async (program, filters) =>
      [...byAddress.values()].filter((a) => a.owner.equals(program) && matchesFilters(a.data, filters)),
  };
}

export function loadSnapshot(path: string): Chain {
  return snapshotChain(JSON.parse(readFileSync(path, 'utf8')) as SnapshotFile);
}

export interface OpenedChain {
  readonly chain: Chain;
  readonly connection: Connection | null;
  /** The genesis hash read from the RPC (null for a snapshot). */
  readonly genesisHash: string | null;
}

/**
 * Opens the chain of `mode`. An RPC is checked at once: anything but devnet is refused,
 * also in a dry run, so that no script ever reads (or later writes) the wrong cluster.
 */
export async function openChain(mode: RunMode): Promise<OpenedChain> {
  if (mode.snapshotPath !== null) return { chain: loadSnapshot(mode.snapshotPath), connection: null, genesisHash: null };
  if (mode.rpcUrl === null) throw new Error('no RPC address');
  const { chain, connection } = rpcChain(mode.rpcUrl);
  const genesisHash = await chain.genesisHash();
  requireDevnetGenesis(genesisHash);
  return { chain, connection, genesisHash };
}

// =======================================================================================
// Program errors
// =======================================================================================

export interface ProgramFailure {
  /** The index of the failing instruction in its transaction, when known. */
  readonly instruction: number | null;
  /** The custom program error code. */
  readonly code: number;
  /** The innermost program that failed with that code, when the logs show it. */
  readonly program: string | null;
}

/**
 * The custom program error of a failed transaction, from a confirmation's
 * `{ InstructionError: [i, { Custom: n }] }`, from a preflight error's message
 * ("Error processing Instruction 1: custom program error: 0x178e") and from the logs
 * ("Program X failed: custom program error: 0x178e"; the first such line is the innermost
 * program). Null when it is not a custom program error.
 */
export function programFailure(err: unknown, logs: readonly string[] = []): ProgramFailure | null {
  let instruction: number | null = null;
  let code: number | null = null;
  if (err !== null && typeof err === 'object' && 'InstructionError' in err) {
    const ie = (err as { InstructionError: unknown }).InstructionError;
    if (Array.isArray(ie) && typeof ie[0] === 'number') {
      const detail: unknown = ie[1];
      if (detail !== null && typeof detail === 'object' && 'Custom' in detail) {
        const custom = (detail as { Custom: unknown }).Custom;
        if (typeof custom === 'number') {
          instruction = ie[0];
          code = custom;
        }
      }
    }
  }
  const message = typeof err === 'string' ? err : err instanceof Error ? err.message : '';
  const m = /Instruction (\d+): custom program error: 0x([0-9a-fA-F]+)/.exec(message);
  if (m !== null && code === null) {
    instruction = Number(m[1]);
    code = parseInt(m[2] ?? '', 16);
  }
  let program: string | null = null;
  for (const line of logs) {
    const l = /^Program (\S+) failed: custom program error: 0x([0-9a-fA-F]+)/.exec(line);
    if (l !== null) {
      program = l[1] ?? null;
      if (code === null) code = parseInt(l[2] ?? '', 16);
      break;
    }
  }
  if (code === null || !Number.isInteger(code)) return null;
  return { instruction, code, program };
}

/** A transaction the network refused or that failed on-chain. */
export class TransactionFailed extends Error {
  readonly failure: ProgramFailure | null;
  readonly logs: readonly string[];
  readonly signature: string | null;
  constructor(message: string, failure: ProgramFailure | null, logs: readonly string[], signature: string | null) {
    super(message);
    this.name = 'TransactionFailed';
    this.failure = failure;
    this.logs = logs;
    this.signature = signature;
  }
}

/**
 * Builds, signs and sends one legacy transaction, waits for confirmation and returns the
 * signature. A refusal in preflight or on-chain becomes a TransactionFailed with the
 * program error. The caller has already passed assertMaySend.
 */
export async function sendInstructions(
  connection: Connection,
  instructions: readonly TransactionInstruction[],
  payer: Keypair,
  extraSigners: readonly Keypair[] = [],
): Promise<string> {
  const { blockhash, lastValidBlockHeight } = await connection.getLatestBlockhash('confirmed');
  const tx = new Transaction({ feePayer: payer.publicKey, blockhash, lastValidBlockHeight });
  tx.add(...instructions);
  tx.sign(payer, ...extraSigners);
  const raw = tx.serialize();
  let signature: string;
  try {
    signature = await connection.sendRawTransaction(raw, { preflightCommitment: 'confirmed' });
  } catch (e) {
    const te = (e as { transactionError?: { message?: string; logs?: string[] } }).transactionError;
    const logs = te?.logs ?? (e as { logs?: string[] }).logs ?? [];
    const message = e instanceof Error ? e.message : String(e);
    throw new TransactionFailed(`refused before it landed: ${message}`, programFailure(e, logs), logs, null);
  }
  const result = await connection.confirmTransaction({ signature, blockhash, lastValidBlockHeight }, 'confirmed');
  if (result.value.err !== null) {
    // The logs of a transaction that failed on-chain are only in the stored transaction.
    let logs: string[] = [];
    try {
      const stored = await connection.getTransaction(signature, { commitment: 'confirmed', maxSupportedTransactionVersion: 0 });
      logs = stored?.meta?.logMessages ?? [];
    } catch {
      // the logs help to explain a failure; without them the error code still says what failed
    }
    throw new TransactionFailed(`failed on-chain: ${JSON.stringify(result.value.err)}`, programFailure(result.value.err, logs), logs, signature);
  }
  return signature;
}

// =======================================================================================
// Printing
// =======================================================================================

/** Readable names of the programs these scripts call. */
export function programName(program: PublicKey): string {
  const id = program.toBase58();
  for (const [cluster, a] of Object.entries(CLUSTER_ADDRESSES)) {
    if (id === a.graduationMarkets) return `graduation_markets (${cluster} build)`;
    if (id === a.launchpad) return `dumfun launchpad (${cluster} build)`;
    if (id === a.raydiumCpmm) return `Raydium CPMM (${cluster})`;
  }
  for (const [name, address] of Object.entries(WELL_KNOWN)) if (address === id) return name;
  return id;
}

function instructionName(ix: TransactionInstruction): string {
  const data = new Uint8Array(ix.data);
  const id = ix.programId.toBase58();
  if (id === WELL_KNOWN.computeBudgetProgram) {
    if (data[0] === 2 && data.length === 5) {
      return `set compute unit limit ${(data[1] ?? 0) | ((data[2] ?? 0) << 8) | ((data[3] ?? 0) << 16) | ((data[4] ?? 0) * 2 ** 24)}`;
    }
    if (data[0] === 3 && data.length === 9) return `set compute unit price ${readU64At(data, 1)} micro-lamports`;
  }
  if (id === WELL_KNOWN.associatedTokenProgram && data.length === 1 && data[0] === 1) return 'create token account if missing';
  const head = bytesToHex(data.subarray(0, 8));
  for (const [name, disc] of Object.entries(INSTRUCTION_DISCRIMINATORS)) if (disc === head) return name;
  return `data ${bytesToHex(data)}`;
}

/** A transaction as text: each instruction, its data and its accounts with their flags. */
export function describeTransaction(
  title: string,
  feePayer: PublicKey,
  instructions: readonly TransactionInstruction[],
  labels: ReadonlyMap<string, string> = new Map(),
): string {
  const lines = [`${title}`, `  fee payer: ${feePayer.toBase58()}${labels.has(feePayer.toBase58()) ? ` (${labels.get(feePayer.toBase58())})` : ''}`];
  instructions.forEach((ix, n) => {
    lines.push(`  [${n}] ${programName(ix.programId)}: ${instructionName(ix)}`);
    lines.push(`      data ${bytesToHex(new Uint8Array(ix.data))}`);
    for (const k of ix.keys) {
      const flags = `${k.isWritable ? 'w' : '-'}${k.isSigner ? 's' : '-'}`;
      const label = labels.get(k.pubkey.toBase58());
      lines.push(`      ${flags} ${k.pubkey.toBase58()}${label === undefined ? '' : ` (${label})`}`);
    }
  });
  return lines.join('\n');
}

/** The size the transaction will have once signed by `signerCount` keys. */
export function transactionSize(feePayer: PublicKey, instructions: readonly TransactionInstruction[]): number {
  const tx = new Transaction({ feePayer, blockhash: '11111111111111111111111111111111', lastValidBlockHeight: 0 });
  tx.add(...instructions);
  return tx.serialize({ requireAllSignatures: false, verifySignatures: false }).length;
}

export function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** A placeholder address for a dry run without a keypair: fixed, never funded, never signs. */
export function placeholderAddress(n: number): PublicKey {
  const seed = new Uint8Array(32);
  seed[0] = 0x47;
  seed[1] = n & 0xff;
  return Keypair.fromSeed(seed).publicKey;
}
