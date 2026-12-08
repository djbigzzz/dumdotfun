// crank.ts (DESIGN.md 4.5): every 30 seconds it reads the launchpad's Config, lists the
// open markets, and for each sends `settle` if it would succeed, otherwise `observe` if it
// would set a mark. Markets with bets on both sides are looked at every 5 seconds around
// their deadline. It sends the launchpad's `migrate` for curves that are sold out and not
// migrated (400,000 compute units; again with the fallback tier when the launchpad answers
// 6030). Everything it sends is open to anyone. It never claims.
//
// Dry run (the default): reads, prints what it would send, sends nothing.
//   node --env-file-if-exists=.env crank.ts --once
// Sending (devnet only, checked by genesis hash):
//   node --env-file-if-exists=.env crank.ts --send
// Settings: --rpc URL or GM_RPC_URL; --keypair PATH or GM_CRANK_KEYPAIR (needed with
// --send); --payer ADDRESS (dry run without a keypair); --once (one full pass, then exit);
// --snapshot FILE with --cluster default for an offline dry run.

import { PublicKey, SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import type { Keypair } from '@solana/web3.js';
import * as gm from './gradmarket.ts';
import {
  COMMON_FLAGS, COMMON_VALUES, decodeClockUnixTimestamp, loadKeypair, openChain, parseArgs, placeholderAddress, runMode, setting, sleep,
} from './lib/runtime.ts';
import { migrateWithFallback, printOrSend } from './lib/actions.ts';
import type { AccountSnapshot, Chain, OpenedChain, RunMode } from './lib/runtime.ts';
import {
  FAST_TICK_MS, actionKey, backoffAfterFailure, crankInstructions, describeAction, isBackedOff, openMarketFilters, planCrankPass, readLaunchpadConfig, soldOutCurveFilters, tickKind,
} from './lib/crank-plan.ts';
import type { Backoff, CrankPlan } from './lib/crank-plan.ts';

const HELP = `crank.ts: settle, observe and migrate for everyone (DESIGN.md 4.5). It never claims.
  --send            really send (devnet only). Without it: a dry run that only prints.
  --once            one full pass, then exit
  --rpc URL         devnet RPC (or GM_RPC_URL)
  --keypair PATH    the crank wallet's keypair file (or GM_CRANK_KEYPAIR); needed with --send
  --payer ADDRESS   fee payer shown in a dry run without a keypair
  --snapshot FILE   read accounts from an offline snapshot instead of an RPC (dry run only)
  --cluster NAME    devnet (default) or default (the sandbox ids, with --snapshot only)`;

interface Crank {
  readonly mode: RunMode;
  readonly opened: OpenedChain;
  readonly payer: PublicKey;
  readonly signer: Keypair | null;
  readonly backoff: Map<string, Backoff>;
}

async function readPass(chain: Chain, cluster: gm.Cluster, marketAddresses: readonly PublicKey[] | null) {
  // Config and clock in one request, so both are of the same moment.
  const [config, clock] = await chain.accounts([gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY]);
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  const now = decodeClockUnixTimestamp(clock.data);
  let markets: AccountSnapshot[];
  if (marketAddresses === null) {
    markets = await chain.programAccounts(gm.graduationMarketsProgramId(cluster), openMarketFilters());
  } else {
    markets = (await chain.accounts(marketAddresses)).filter((a): a is AccountSnapshot => a !== null);
  }
  const mints: PublicKey[] = [];
  for (const m of markets) {
    try {
      mints.push(gm.decodeMarket(m.data).mint);
    } catch {
      // planCrankPass reports it
    }
  }
  const curveAddresses = mints.map((mint) => gm.bondingCurveAddress(cluster, mint));
  const curveAccounts = await chain.accounts(curveAddresses);
  const curves = new Map<string, AccountSnapshot | null>();
  curveAddresses.forEach((a, i) => curves.set(a.toBase58(), curveAccounts[i] ?? null));
  const soldOutCurves = marketAddresses === null ? await chain.programAccounts(gm.launchpadProgramId(cluster), soldOutCurveFilters()) : [];
  return { config: config ?? null, now, markets, curves, soldOutCurves };
}

async function execute(crank: Crank, plan: CrankPlan, configAccount: AccountSnapshot | null): Promise<void> {
  const { mode, opened } = crank;
  const s = { mode, connection: opened.connection, genesisHash: opened.genesisHash };
  const config = readLaunchpadConfig(mode.cluster, configAccount);
  for (const action of plan.actions) {
    const key = actionKey(action);
    if (isBackedOff(crank.backoff.get(key), Date.now())) {
      console.log(`  waiting (failed before): ${describeAction(action)}`);
      continue;
    }
    try {
      if (action.kind === 'migrate') {
        if (!config.ok) throw new Error(config.reason);
        await migrateWithFallback(s, crank.payer, crank.signer, action.mint, config.value);
      } else {
        await printOrSend(s, describeAction(action), crank.payer, crank.signer, crankInstructions(mode.cluster, crank.payer, action));
      }
      crank.backoff.delete(key);
    } catch (e) {
      console.log(`  FAILED: ${e instanceof Error ? e.message : String(e)}`);
      crank.backoff.set(key, backoffAfterFailure(crank.backoff.get(key), Date.now()));
    }
  }
}

async function pass(crank: Crank, fastList: readonly PublicKey[] | null): Promise<CrankPlan> {
  const cluster = crank.mode.cluster;
  const read = await readPass(crank.opened.chain, cluster, fastList);
  const plan = planCrankPass({ cluster, ...read });
  const label = fastList === null ? 'full pass' : `fast look at ${fastList.length} market(s)`;
  console.log(`[${new Date().toISOString()}] ${label}, cluster clock ${read.now}: ${read.markets.length} open market(s) read, ${plan.actions.length} action(s)`);
  if (plan.configError !== null) {
    console.log(`  NOTHING SENT: ${plan.configError}`);
    return plan;
  }
  for (const n of plan.notes) console.log(`  note: ${n}`);
  await execute(crank, plan, read.config);
  return plan;
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), { flags: [...COMMON_FLAGS, 'once'], values: [...COMMON_VALUES, 'keypair', 'payer'] });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const mode = runMode(args, process.env, true);
  const keypairPath = setting(args, 'keypair', process.env, 'GM_CRANK_KEYPAIR');
  if (mode.send && keypairPath === undefined) throw new Error('--send needs the crank keypair: --keypair PATH or GM_CRANK_KEYPAIR');
  const signer = keypairPath === undefined ? null : loadKeypair(keypairPath, 'crank keypair');
  const payerText = args.values.get('payer');
  const payer = signer?.publicKey ?? (payerText === undefined ? placeholderAddress(1) : new PublicKey(payerText));
  const opened = await openChain(mode);
  console.log(`crank: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; ids: ${mode.cluster}; reading from ${opened.chain.kind}; fee payer ${payer.toBase58()}${signer === null && payerText === undefined ? ' (placeholder)' : ''}`);
  const crank: Crank = { mode, opened, payer, signer, backoff: new Map() };

  if (args.flags.has('once')) {
    await pass(crank, null);
    return;
  }
  let lastFull: number | null = null;
  let watch: PublicKey[] = [];
  for (;;) {
    const kind = tickKind(Date.now(), lastFull, watch.length);
    try {
      if (kind === 'full') {
        lastFull = Date.now();
        watch = [...(await pass(crank, null)).watch];
      } else if (kind === 'fast') {
        watch = [...(await pass(crank, watch)).watch];
      }
    } catch (e) {
      console.log(`  pass failed, trying again later: ${e instanceof Error ? e.message : String(e)}`);
    }
    await sleep(FAST_TICK_MS);
  }
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
