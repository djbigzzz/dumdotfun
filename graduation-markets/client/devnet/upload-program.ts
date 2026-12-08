// upload-program.ts: deploys (or upgrades) a program file on devnet through Solana's
// upgradeable loader, with @solana/web3.js only. It exists because Solana CLI 3.1.5 cannot
// read SBPF v3 program files, and since December 2026 devnet accepts nothing older.
//
// What it does: creates a buffer account, writes the file into it in about 1,000-byte
// pieces, reads the buffer back and compares it with the file, and only then asks the
// loader to make it the program. The payer becomes the upgrade authority.
//
// Dry run (the default): prints the plan and the costs, sends nothing.
//   node devnet/upload-program.ts --so FILE --program-keypair FILE --payer FILE
// Sending (devnet only): add --send. An existing program is replaced only with --upgrade.
// If a run stops half-way, run it again with --buffer-seed and the seed it printed: the
// pieces already on chain are kept.

import {
  ComputeBudgetProgram, Connection, Keypair, PublicKey, SystemProgram, Transaction, TransactionInstruction,
  SYSVAR_CLOCK_PUBKEY, SYSVAR_RENT_PUBKEY,
} from '@solana/web3.js';
import { Buffer } from 'buffer';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { loadKeypair, parseArgs, requireDevnetGenesis, sleep } from '../lib/runtime.ts';

const LOADER = new PublicKey('BPFLoaderUpgradeab1e11111111111111111111111');
const BUFFER_HEADER = 37; // UpgradeableLoaderState::Buffer: 4 (tag) + 1 + 32 (authority)
const PROGRAM_ACCOUNT_SIZE = 36; // tag + the ProgramData address
const PROGRAMDATA_HEADER = 45; // tag + slot + 1 + 32 (authority)
const CHUNK = 1000;
const BATCH = 24;

const HELP = `upload-program.ts: deploy or upgrade a program file on devnet (payer = upgrade authority).
  --so FILE               the program file (.so)
  --program-keypair FILE  the program-id keypair (only its signature is used, at the first deployment)
  --program-id ADDRESS    instead of --program-keypair, for --upgrade
  --payer FILE            the wallet that pays and becomes (or is) the upgrade authority
  --rpc URL               default https://api.devnet.solana.com
  --headroom PERCENT      extra room for later, larger versions (default 50)
  --buffer-seed HEX       continue an upload that stopped (the seed a stopped run printed)
  --upgrade               replace the program that is already deployed at that address
  --send                  really send. Without it: a dry run.`;

function u32(n: number): Buffer {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n, 0);
  return b;
}
function u64(n: bigint): Buffer {
  const b = Buffer.alloc(8);
  let v = n;
  for (let i = 0; i < 8; i += 1) {
    b[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return b;
}

function initializeBufferIx(buffer: PublicKey, authority: PublicKey): TransactionInstruction {
  return new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: authority, isSigner: false, isWritable: false },
    ],
    data: u32(0),
  });
}
function writeIx(buffer: PublicKey, authority: PublicKey, offset: number, bytes: Uint8Array): TransactionInstruction {
  return new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: authority, isSigner: true, isWritable: false },
    ],
    data: Buffer.concat([u32(1), u32(offset), u64(BigInt(bytes.length)), Buffer.from(bytes)]),
  });
}
function deployIx(payer: PublicKey, programData: PublicKey, program: PublicKey, buffer: PublicKey, authority: PublicKey, maxDataLen: number): TransactionInstruction {
  return new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: payer, isSigner: true, isWritable: true },
      { pubkey: programData, isSigner: false, isWritable: true },
      { pubkey: program, isSigner: false, isWritable: true },
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: SYSVAR_CLOCK_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: authority, isSigner: true, isWritable: false },
    ],
    data: Buffer.concat([u32(2), u64(BigInt(maxDataLen))]),
  });
}
function upgradeIx(programData: PublicKey, program: PublicKey, buffer: PublicKey, spill: PublicKey, authority: PublicKey): TransactionInstruction {
  return new TransactionInstruction({
    programId: LOADER,
    keys: [
      { pubkey: programData, isSigner: false, isWritable: true },
      { pubkey: program, isSigner: false, isWritable: true },
      { pubkey: buffer, isSigner: false, isWritable: true },
      { pubkey: spill, isSigner: false, isWritable: true },
      { pubkey: SYSVAR_RENT_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: SYSVAR_CLOCK_PUBKEY, isSigner: false, isWritable: false },
      { pubkey: authority, isSigner: true, isWritable: false },
    ],
    data: u32(3),
  });
}

/** Signs, sends and waits for a set of transactions; sends again what did not land. */
async function sendAll(connection: Connection, payer: Keypair, extraSigners: Keypair[], sets: TransactionInstruction[][], label: string): Promise<void> {
  let pending = sets.map((ixs, i) => ({ ixs, i }));
  let round = 0;
  while (pending.length > 0) {
    round += 1;
    if (round > 40) throw new Error(`${label}: ${pending.length} transactions still not confirmed after 40 rounds`);
    const { blockhash, lastValidBlockHeight } = await connection.getLatestBlockhash('confirmed');
    const sent: { sig: string; item: (typeof pending)[number] }[] = [];
    for (const item of pending) {
      const tx = new Transaction({ feePayer: payer.publicKey, blockhash, lastValidBlockHeight });
      for (const ix of item.ixs) tx.add(ix);
      tx.sign(payer, ...extraSigners);
      const raw = tx.serialize();
      for (let attempt = 0; ; attempt += 1) {
        try {
          const sig = await connection.sendRawTransaction(raw, { skipPreflight: true, maxRetries: 3 });
          sent.push({ sig, item });
          break;
        } catch (e) {
          if (attempt >= 6) throw e;
          await sleep(1500 * (attempt + 1));
        }
      }
      await sleep(40);
    }
    // Wait until each one is confirmed or the blockhash has expired.
    let waiting = sent;
    const failed: (typeof pending) = [];
    for (;;) {
      await sleep(2000);
      const next: typeof waiting = [];
      for (let k = 0; k < waiting.length; k += 200) {
        const part = waiting.slice(k, k + 200);
        const statuses = await connection.getSignatureStatuses(part.map((p) => p.sig));
        part.forEach((p, idx) => {
          const st = statuses.value[idx];
          if (st === null || st === undefined) next.push(p);
          else if (st.err !== null) throw new Error(`${label}: transaction ${p.sig} failed: ${JSON.stringify(st.err)}`);
          else if (st.confirmationStatus === 'processed') next.push(p);
        });
      }
      waiting = next;
      if (waiting.length === 0) break;
      const height = await connection.getBlockHeight('confirmed');
      if (height > lastValidBlockHeight) {
        for (const p of waiting) failed.push(p.item);
        break;
      }
    }
    pending = failed;
    if (pending.length > 0) console.log(`  ${label}: ${pending.length} did not land, sending them again`);
  }
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), {
    flags: ['send', 'help', 'upgrade'],
    values: ['so', 'program-keypair', 'program-id', 'payer', 'rpc', 'headroom', 'buffer-seed'],
  });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const soPath = args.values.get('so');
  const payerPath = args.values.get('payer');
  if (soPath === undefined || payerPath === undefined) throw new Error('--so and --payer are needed (see --help)');
  const send = args.flags.has('send');
  const upgrade = args.flags.has('upgrade');
  const so = Buffer.from(readFileSync(soPath));
  const payer = loadKeypair(payerPath, 'payer keypair');
  const programKeypairPath = args.values.get('program-keypair');
  const programKeypair = programKeypairPath === undefined ? null : loadKeypair(programKeypairPath, 'program-id keypair');
  const programIdText = args.values.get('program-id');
  const program = programKeypair?.publicKey ?? (programIdText === undefined ? null : new PublicKey(programIdText));
  if (program === null) throw new Error('give --program-keypair (first deployment) or --program-id (with --upgrade)');
  if (!upgrade && programKeypair === null) throw new Error('a first deployment needs --program-keypair');
  const headroom = Number(args.values.get('headroom') ?? '50');
  if (!Number.isInteger(headroom) || headroom < 0 || headroom > 300) throw new Error('--headroom is a whole number from 0 to 300');
  const maxDataLen = Math.ceil((so.length * (100 + headroom)) / 100);
  const rpc = args.values.get('rpc') ?? 'https://api.devnet.solana.com';
  const connection = new Connection(rpc, 'confirmed');
  requireDevnetGenesis(await connection.getGenesisHash());

  const [programData] = PublicKey.findProgramAddressSync([program.toBuffer()], LOADER);
  const sha = createHash('sha256').update(so).digest('hex');
  const eFlags = so.readUInt32LE(48);
  console.log(`${send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}: ${upgrade ? 'upgrade' : 'first deployment'} of ${program.toBase58()}`);
  console.log(`  file ${so.length} bytes, sha256 ${sha}, SBPF version flag ${eFlags}`);
  console.log(`  payer and upgrade authority ${payer.publicKey.toBase58()}, ProgramData ${programData.toBase58()}`);
  if (eFlags !== 3) throw new Error('this file is not an SBPF v3 program (flag 3); devnet would refuse it at the last step');

  const [programInfo, programDataInfo, balance] = await Promise.all([
    connection.getAccountInfo(program), connection.getAccountInfo(programData), connection.getBalance(payer.publicKey),
  ]);
  if (!upgrade && programInfo !== null) throw new Error('a program already exists at this address; use --upgrade to replace it');
  if (upgrade) {
    if (programInfo === null || programDataInfo === null) throw new Error('--upgrade: no program is deployed at this address');
    const authorityOnChain = programDataInfo.data[12] === 1 ? new PublicKey(programDataInfo.data.subarray(13, 45)) : null;
    if (authorityOnChain === null || !authorityOnChain.equals(payer.publicKey)) throw new Error('--upgrade: the payer is not the upgrade authority of this program');
    if (so.length > programDataInfo.data.length - PROGRAMDATA_HEADER) throw new Error(`--upgrade: the file (${so.length} bytes) is larger than the room the program has (${programDataInfo.data.length - PROGRAMDATA_HEADER})`);
  }
  const bufferRent = await connection.getMinimumBalanceForRentExemption(BUFFER_HEADER + so.length);
  const programRent = await connection.getMinimumBalanceForRentExemption(PROGRAM_ACCOUNT_SIZE);
  const programDataRent = await connection.getMinimumBalanceForRentExemption(PROGRAMDATA_HEADER + maxDataLen);
  const pieces = Math.ceil(so.length / CHUNK);
  const need = bufferRent + (upgrade ? 0 : programRent + programDataRent) + (pieces + 4) * 5000;
  console.log(`  ${pieces} pieces; buffer deposit ${bufferRent / 1e9} SOL (comes back)${upgrade ? '' : `, program deposit ${(programRent + programDataRent) / 1e9} SOL (stays, room for ${maxDataLen} bytes)`}; wallet holds ${balance / 1e9} SOL`);
  if (balance < need) throw new Error(`the wallet needs about ${need / 1e9} SOL for this`);
  if (!send) return;

  const seedHex = args.values.get('buffer-seed');
  const seed = seedHex === undefined ? Keypair.generate().secretKey.subarray(0, 32) : Buffer.from(seedHex, 'hex');
  if (seed.length !== 32) throw new Error('--buffer-seed is 64 hex characters');
  const buffer = Keypair.fromSeed(seed);
  console.log(`  buffer ${buffer.publicKey.toBase58()} (to continue a stopped upload: --buffer-seed ${Buffer.from(seed).toString('hex')})`);

  let onChain = await connection.getAccountInfo(buffer.publicKey);
  if (onChain === null) {
    await sendAll(connection, payer, [buffer], [[
      SystemProgram.createAccount({ fromPubkey: payer.publicKey, newAccountPubkey: buffer.publicKey, lamports: bufferRent, space: BUFFER_HEADER + so.length, programId: LOADER }),
      initializeBufferIx(buffer.publicKey, payer.publicKey),
    ]], 'create buffer');
    onChain = await connection.getAccountInfo(buffer.publicKey);
  }
  if (onChain === null || onChain.data.length !== BUFFER_HEADER + so.length || !onChain.owner.equals(LOADER)) throw new Error('the buffer account is not what was expected');

  // Write only the pieces that are not there yet.
  const missing = (data: Uint8Array): number[] => {
    const out: number[] = [];
    for (let p = 0; p < pieces; p += 1) {
      const from = p * CHUNK;
      const to = Math.min(so.length, from + CHUNK);
      if (Buffer.compare(Buffer.from(data.subarray(BUFFER_HEADER + from, BUFFER_HEADER + to)), so.subarray(from, to)) !== 0) out.push(p);
    }
    return out;
  };
  for (let pass = 1; pass <= 6; pass += 1) {
    const todo = missing(onChain.data);
    if (todo.length === 0) break;
    console.log(`  pass ${pass}: writing ${todo.length} of ${pieces} pieces`);
    for (let k = 0; k < todo.length; k += BATCH) {
      const part = todo.slice(k, k + BATCH);
      await sendAll(connection, payer, [], part.map((p) => [writeIx(buffer.publicKey, payer.publicKey, p * CHUNK, so.subarray(p * CHUNK, Math.min(so.length, (p + 1) * CHUNK)))]), 'write');
      if ((k / BATCH) % 5 === 0) console.log(`    ${Math.min(todo.length, k + BATCH)} / ${todo.length}`);
    }
    const again = await connection.getAccountInfo(buffer.publicKey);
    if (again === null) throw new Error('the buffer account disappeared');
    onChain = again;
  }
  if (missing(onChain.data).length !== 0) throw new Error('the buffer still differs from the file after 6 passes; nothing was deployed');
  console.log('  the buffer on chain equals the file, byte for byte');

  const limit = ComputeBudgetProgram.setComputeUnitLimit({ units: 400_000 });
  if (upgrade) {
    await sendAll(connection, payer, [], [[limit, upgradeIx(programData, program, buffer.publicKey, payer.publicKey, payer.publicKey)]], 'upgrade');
  } else {
    await sendAll(connection, payer, [programKeypair as Keypair], [[
      limit,
      SystemProgram.createAccount({ fromPubkey: payer.publicKey, newAccountPubkey: program, lamports: programRent, space: PROGRAM_ACCOUNT_SIZE, programId: LOADER }),
      deployIx(payer.publicKey, programData, program, buffer.publicKey, payer.publicKey, maxDataLen),
    ]], 'deploy');
  }

  const [p2, d2] = await Promise.all([connection.getAccountInfo(program), connection.getAccountInfo(programData)]);
  if (p2 === null || d2 === null || !p2.executable) throw new Error('after the last step the program is not there or not executable');
  const deployed = Buffer.from(d2.data.subarray(PROGRAMDATA_HEADER, PROGRAMDATA_HEADER + so.length));
  const same = Buffer.compare(deployed, so) === 0;
  const authority = d2.data[12] === 1 ? new PublicKey(d2.data.subarray(13, 45)).toBase58() : 'none';
  console.log(`DONE: ${program.toBase58()} is on devnet, executable; upgrade authority ${authority}; bytes ${same ? 'equal the file' : 'DIFFER from the file'}; room ${d2.data.length - PROGRAMDATA_HEADER} bytes`);
  if (!same) process.exitCode = 1;
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
