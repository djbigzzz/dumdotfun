// initialize-launchpad.ts: the launchpad's `initialize` on devnet, with a 1% fee, a 0.25
// SOL migration fee and Raydium's devnet fee tier 0, signed by the launchpad's upgrade
// authority (keypair given by path). Before sending it checks that the program deployed at
// 4d5n...bfYG is byte for byte the checked local devnet build, that the keypair is its
// upgrade authority, that tier 0 exists, and that Config does not exist yet.
//
// Dry run (the default): prints the instruction and the checks, sends nothing.
//   node --env-file-if-exists=.env devnet/initialize-launchpad.ts
// Sending (devnet only): add --send. Keypair: --keypair PATH or GM_UPGRADE_AUTHORITY_KEYPAIR.

import { PublicKey } from '@solana/web3.js';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as gm from '../gradmarket.ts';
import { initializeInstructions, initializePreflight, DEVNET_INITIALIZE } from '../lib/launchpad-init.ts';
import { printOrSend } from '../lib/actions.ts';
import { COMMON_FLAGS, COMMON_VALUES, loadKeypair, openChain, parseArgs, placeholderAddress, runMode, setting } from '../lib/runtime.ts';

const HELP = `initialize-launchpad.ts: the launchpad's initialize on devnet (1% fee, 0.25 SOL migration fee, fee tier 0).
  --send              really send (devnet only). Without it: a dry run that only prints.
  --rpc URL           devnet RPC (or GM_RPC_URL); without it the dry run prints the instruction only
  --keypair PATH      the launchpad's upgrade authority (or GM_UPGRADE_AUTHORITY_KEYPAIR); needed with --send
  --authority ADDRESS the upgrade authority's address, for a dry run without the keypair
  --launchpad-so PATH the checked devnet build (default: launchpad-devnet-build/target/deploy/dumfun.so)`;

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), { flags: [...COMMON_FLAGS], values: [...COMMON_VALUES, 'keypair', 'authority', 'launchpad-so'] });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const mode = runMode(args, process.env, false);
  if (mode.cluster !== 'devnet' || mode.snapshotPath !== null) throw new Error('initialize-launchpad works on the devnet ids only');
  const keypairPath = setting(args, 'keypair', process.env, 'GM_UPGRADE_AUTHORITY_KEYPAIR');
  if (mode.send && keypairPath === undefined) throw new Error('--send needs the upgrade authority: --keypair PATH or GM_UPGRADE_AUTHORITY_KEYPAIR');
  const signer = keypairPath === undefined ? null : loadKeypair(keypairPath, 'upgrade authority keypair');
  const authorityText = args.values.get('authority');
  const authority = signer?.publicKey ?? (authorityText === undefined ? placeholderAddress(3) : new PublicKey(authorityText));
  const soPath = args.values.get('launchpad-so') ?? fileURLToPath(new URL('../../../launchpad-devnet-build/target/deploy/dumfun.so', import.meta.url));

  console.log(`initialize-launchpad: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; upgrade authority ${authority.toBase58()}${signer === null && authorityText === undefined ? ' (placeholder)' : ''}`);
  console.log(`fee ${DEVNET_INITIALIZE.feeBps} bps, migration fee ${gm.formatSol(DEVNET_INITIALIZE.migrationFee)} SOL, fee tier 0 ${DEVNET_INITIALIZE.ammConfig}`);
  const ixs = initializeInstructions(authority);
  const labels = new Map([
    [authority.toBase58(), 'upgrade authority'],
    [gm.launchpadConfigAddress('devnet').toBase58(), 'launchpad Config'],
    [gm.launchpadFeeVaultAddress('devnet').toBase58(), 'fee vault'],
    [gm.launchpadProgramDataAddress('devnet').toBase58(), 'launchpad ProgramData'],
    [gm.launchpadEventAuthorityAddress('devnet').toBase58(), 'event authority'],
  ]);

  if (mode.rpcUrl === null) {
    console.log('no RPC given: the checks against devnet are skipped in this dry run.');
    await printOrSend({ mode, connection: null, genesisHash: null }, 'launchpad initialize', authority, signer, ixs, [], labels);
    return;
  }
  const opened = await openChain(mode);
  const launchpad = gm.launchpadProgramId('devnet');
  const [program, programData, config, ammConfig] = await opened.chain.accounts([
    launchpad, gm.launchpadProgramDataAddress('devnet'), gm.launchpadConfigAddress('devnet'), new PublicKey(DEVNET_INITIALIZE.ammConfig),
  ]);
  let localSo: Uint8Array | null = null;
  try {
    localSo = readFileSync(soPath);
  } catch {
    localSo = null;
  }
  const pre = initializePreflight({
    authority, program: program ?? null, programData: programData ?? null, config: config ?? null, ammConfig: ammConfig ?? null, localSo,
  });
  for (const l of pre.lines) console.log(`  ${l}`);
  if (pre.alreadyInitialized) {
    if (config !== null && config !== undefined) {
      const c = gm.decodeLaunchpadConfig(config.data);
      console.log(`  Config: admin ${c.admin.toBase58()}, fee ${c.feeBps} bps, migration fee ${gm.formatSol(c.migrationFee)} SOL, tier ${c.raydiumAmmConfig.toBase58()}`);
    }
    return;
  }
  if (pre.problems.length > 0) {
    console.log('REFUSED:');
    for (const p of pre.problems) console.log(`  - ${p}`);
    process.exitCode = 1;
    return;
  }
  await printOrSend({ mode, connection: opened.connection, genesisHash: opened.genesisHash }, 'launchpad initialize', authority, signer, ixs, [], labels);
  if (mode.send) {
    const [after] = await opened.chain.accounts([gm.launchpadConfigAddress('devnet')]);
    if (after === null || after === undefined) throw new Error('Config is still missing after initialize');
    const c = gm.decodeLaunchpadConfig(after.data);
    console.log(`Config now: admin ${c.admin.toBase58()}, fee recipient ${c.feeRecipient.toBase58()}, fee ${c.feeBps} bps, migration fee ${gm.formatSol(c.migrationFee)} SOL, tier ${c.raydiumAmmConfig.toBase58()}`);
  }
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
