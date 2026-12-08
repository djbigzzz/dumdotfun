// demo-launcher.ts (DESIGN.md 4.5): so that judges always find an open market. Each run
// claims the demo wallet's settled positions and, when one is due (every 4 hours inside the
// demo window), launches a token named "Demo <n>" and bets 0.05 SOL on YES and 0.05 SOL on
// NO in the same transaction. Meant to be started every 15 minutes by Windows Task
// Scheduler; it keeps no state of its own: the chain is its memory.
//
// The buy-out is separate and explicit: --buy-out MINT --max-cost SOL buys every token left
// on one of the wallet's own demo curves (with settle behind it when that is sure to
// succeed), migrates it, and sells the tokens into the new pool. It buys out only a token
// in whose market no wallet but its own has a position, checked from the chain immediately
// before (DESIGN.md 4.5; review finding E-4); otherwise it refuses and says which wallet.
//
// Dry run (the default): prints what it would send, sends nothing.
//   node --env-file-if-exists=.env demo-launcher.ts
// Sending (devnet only): add --send. Keypair: --keypair PATH or GM_DEMO_KEYPAIR.

import { existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Keypair, PublicKey, SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import * as gm from './gradmarket.ts';
import {
  COMMON_FLAGS, COMMON_VALUES, decodeClockUnixTimestamp, loadKeypair, openChain, parseArgs, placeholderAddress, runMode, setting,
} from './lib/runtime.ts';
import type { AccountSnapshot, Chain } from './lib/runtime.ts';
import { readCurveAccount, readLaunchpadConfig, readMarketAccount } from './lib/crank-plan.ts';
import { describeRent, readRent } from './lib/costs.ts';
import {
  DEMO_BET, DEMO_DEFAULT_FROM, DEMO_DEFAULT_UNTIL, claimInstructions, launchInstructions, launchNeeds, marketPositionFilters,
  marketPositions, ownCurveFilters, ownCurves, ownPositionFilters, parseIsoSeconds, planBuyOut, planDemoRun,
} from './lib/demo-plan.ts';
import type { OwnPosition } from './lib/demo-plan.ts';
import { migrateWithFallback, printOrSend, waitForPool } from './lib/actions.ts';
import type { Sending } from './lib/actions.ts';

const HELP = `demo-launcher.ts: a labelled demo token every 4 hours with 0.05 SOL on each side; claims its own settled positions.
  --send                 really send (devnet only). Without it: a dry run that only prints.
  --rpc URL              devnet RPC (or GM_RPC_URL)
  --keypair PATH         the demo wallet's keypair file (or GM_DEMO_KEYPAIR); needed with --send
  --payer ADDRESS        the demo wallet's address, for a dry run without a keypair
  --uri LINK             the demo tokens' metadata link (or GM_DEMO_URI; default: none)
  --from TIME --until TIME   the demo window, e.g. ${DEMO_DEFAULT_FROM} (defaults: ${DEMO_DEFAULT_FROM} to ${DEMO_DEFAULT_UNTIL})
  --every SECONDS        seconds between scheduled launches (or GM_DEMO_EVERY; default 14400, at least 3600)
  --number-from N        the number of this wallet's first "Demo <n>" (or GM_DEMO_NUMBER_FROM; default 1)
  --launch-now           launch one now, whatever the window and the 4 hours say
  --name NAME            with --launch-now: the token's name instead of "Demo <n>" (1 to 32 bytes)
  --symbol SYMBOL        with --launch-now: the token's symbol instead of DEMO (1 to 10 bytes)
  --no-bets              launch without the wallet's two bets (for a demo market that others bet on, e.g. one side only)
  --buy-out MINT         buy out this demo token (the wallet's own only), migrate it and sell the tokens into the pool
  --max-cost SOL         required with --buy-out: the most the buy-out may spend
  --sell-into-pool MINT  only sell the wallet's tokens of MINT into its Raydium pool
  --slippage-bps N       slippage limit for the pool sale (default ${gm.DEFAULT_SLIPPAGE_BPS})`;

async function readState(chain: Chain, cluster: gm.Cluster, wallet: PublicKey) {
  const [configAccount, clock] = await chain.accounts([gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY]);
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  const config = readLaunchpadConfig(cluster, configAccount ?? null);
  if (!config.ok) throw new Error(`NOTHING SENT: ${config.reason}`);
  const now = decodeClockUnixTimestamp(clock.data);
  const curves = ownCurves(cluster, wallet, await chain.programAccounts(gm.launchpadProgramId(cluster), ownCurveFilters(wallet)));
  const positionAccounts = await chain.programAccounts(gm.graduationMarketsProgramId(cluster), ownPositionFilters(wallet));
  const decoded: { account: AccountSnapshot; position: gm.Position }[] = [];
  for (const account of positionAccounts) {
    try {
      decoded.push({ account, position: gm.decodePosition(account.data) });
    } catch {
      console.log(`  note: account ${account.address.toBase58()} is not a position, skipped`);
    }
  }
  const marketAccounts = await chain.accounts(decoded.map((d) => d.position.market));
  const positions: OwnPosition[] = decoded.map((d, i) => {
    const m = marketAccounts[i];
    const market = m === null || m === undefined ? null : readMarketAccount(cluster, m);
    return { address: d.account.address, position: d.position, market: market !== null && market.ok ? market.value : null };
  });
  return { config: config.value, now, curves, positions };
}

async function buyOut(s: Sending, chain: Chain, wallet: PublicKey, signer: Keypair | null, mint: PublicKey, maxCost: bigint, slippageBps: number): Promise<void> {
  const cluster = s.mode.cluster;
  const [configAccount, clock, curveAccount, marketAccount] = await chain.accounts([
    gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY, gm.bondingCurveAddress(cluster, mint), gm.marketAddress(cluster, mint),
  ]);
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  const config = readLaunchpadConfig(cluster, configAccount ?? null);
  if (!config.ok) throw new Error(config.reason);
  const curve = readCurveAccount(cluster, mint, curveAccount ?? null);
  if (!curve.ok) throw new Error(curve.reason);
  let market: gm.Market | null = null;
  if (marketAccount !== null && marketAccount !== undefined) {
    const m = readMarketAccount(cluster, marketAccount);
    if (!m.ok) throw new Error(m.reason);
    market = m.value;
  }
  // Every position of this market, read now: the buy-out is refused if any wallet but this
  // one has a stake in it.
  const marketAddress = gm.marketAddress(cluster, mint);
  const positions = marketPositions(cluster, marketAddress, await chain.programAccounts(gm.graduationMarketsProgramId(cluster), marketPositionFilters(marketAddress)));
  const plan = planBuyOut({
    cluster, now: decodeClockUnixTimestamp(clock.data), config: config.value, wallet, curve: curve.value, market,
    marketPositions: positions, allowedOwners: [wallet], maxCost,
  });
  if (!plan.ok) throw new Error(`buy-out refused: ${plan.reason}`);
  console.log(`buy-out of ${mint.toBase58()}: ${plan.quote.tokensOut} token units for ${gm.formatSol(plan.quote.total)} SOL (budget sent ${gm.formatSol(plan.quote.budget)} SOL)` +
    (plan.settleState === null ? '; settle left to the crank' : `; settle in the same transaction records state ${plan.settleState}`));
  await printOrSend(s, 'buy every token left', wallet, signer, plan.instructions);
  await migrateWithFallback(s, wallet, signer, mint, config.value);
  if (!s.mode.send) {
    console.log('WOULD THEN SEND: the sale of the bought tokens into the new pool (built once the pool exists, with a slippage limit from its reserves)');
    return;
  }
  await sellIntoPool(s, chain, wallet, signer, mint, slippageBps);
}

async function sellIntoPool(s: Sending, chain: Chain, wallet: PublicKey, signer: Keypair | null, mint: PublicKey, slippageBps: number): Promise<void> {
  const sale = await waitForPool(chain, s.mode.cluster, wallet, mint, slippageBps, 30);
  if (!sale.ok) throw new Error(`pool sale not possible: ${sale.reason}`);
  console.log(`pool sale: ${sale.tokensIn} token units, quoted ${gm.formatSol(sale.quotedLamports)} SOL, at least ${gm.formatSol(sale.minLamports)} SOL`);
  await printOrSend(s, 'sell the tokens into the Raydium pool', wallet, signer, sale.instructions);
}

/** A file that keeps the scheduled launches back for as long as it exists: target/demo-hold, next to the logs. */
const HOLD_FILE = fileURLToPath(new URL('../target/demo-hold', import.meta.url));

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), {
    flags: [...COMMON_FLAGS, 'launch-now', 'no-bets'],
    values: [...COMMON_VALUES, 'keypair', 'payer', 'uri', 'name', 'symbol', 'from', 'until', 'every', 'number-from', 'buy-out', 'max-cost', 'sell-into-pool', 'slippage-bps'],
  });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const mode = runMode(args, process.env, true);
  const keypairPath = setting(args, 'keypair', process.env, 'GM_DEMO_KEYPAIR');
  if (mode.send && keypairPath === undefined) throw new Error('--send needs the demo wallet: --keypair PATH or GM_DEMO_KEYPAIR');
  const signer = keypairPath === undefined ? null : loadKeypair(keypairPath, 'demo keypair');
  const payerText = args.values.get('payer');
  const wallet = signer?.publicKey ?? (payerText === undefined ? placeholderAddress(2) : new PublicKey(payerText));
  const uri = setting(args, 'uri', process.env, 'GM_DEMO_URI') ?? '';
  const from = parseIsoSeconds(args.values.get('from') ?? DEMO_DEFAULT_FROM);
  const until = parseIsoSeconds(args.values.get('until') ?? DEMO_DEFAULT_UNTIL);
  const everyText = setting(args, 'every', process.env, 'GM_DEMO_EVERY');
  if (everyText !== undefined && (!/^\d{4,6}$/.test(everyText) || Number(everyText) < 3600)) throw new Error('--every is in seconds, 3600 to 999999');
  const every = everyText === undefined ? undefined : BigInt(everyText);
  const numberFromText = setting(args, 'number-from', process.env, 'GM_DEMO_NUMBER_FROM');
  if (numberFromText !== undefined && !/^[1-9]\d{0,3}$/.test(numberFromText)) throw new Error('--number-from is a number from 1 to 9999');
  const numberFrom = numberFromText === undefined ? undefined : Number(numberFromText);
  const slippageText = args.values.get('slippage-bps') ?? String(gm.DEFAULT_SLIPPAGE_BPS);
  if (!/^\d{1,4}$/.test(slippageText) || Number(slippageText) > 1000) throw new Error('--slippage-bps must be 0 to 1000');
  const slippageBps = Number(slippageText);
  // A name and a symbol of one's own are for a launch asked for by hand: the scheduled
  // launches keep "Demo <n>" and DEMO.
  const ownName = args.values.get('name');
  const ownSymbol = args.values.get('symbol');
  if ((ownName !== undefined || ownSymbol !== undefined) && !args.flags.has('launch-now')) {
    throw new Error('--name and --symbol go with --launch-now only');
  }

  const opened = await openChain(mode);
  const s: Sending = { mode, connection: opened.connection, genesisHash: opened.genesisHash };
  console.log(`demo-launcher: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; ids: ${mode.cluster}; wallet ${wallet.toBase58()}${signer === null && payerText === undefined ? ' (placeholder)' : ''}`);

  const buyOutMint = args.values.get('buy-out');
  const sellMint = args.values.get('sell-into-pool');
  if (buyOutMint !== undefined) {
    const maxCostText = args.values.get('max-cost');
    if (maxCostText === undefined) throw new Error('--buy-out needs --max-cost SOL: the most it may spend');
    await buyOut(s, opened.chain, wallet, signer, new PublicKey(buyOutMint), gm.parseSolAmount(maxCostText), slippageBps);
    return;
  }
  if (sellMint !== undefined) {
    await sellIntoPool(s, opened.chain, wallet, signer, new PublicKey(sellMint), slippageBps);
    return;
  }

  const state = await readState(opened.chain, mode.cluster, wallet);
  const plan = planDemoRun({ cluster: mode.cluster, wallet, now: state.now, config: state.config, ownCurves: state.curves, positions: state.positions }, { from, until, launchNow: args.flags.has('launch-now'), uri, every, numberFrom });
  console.log(`cluster clock ${state.now}; ${state.curves.length} demo token(s) so far; ${state.positions.length} open position(s) of this wallet`);
  for (const n of plan.notes) console.log(`  note: ${n}`);
  for (const claim of plan.claims) {
    try {
      await printOrSend(s, `claim ${gm.formatSol(claim.amount)} SOL from market ${claim.market.toBase58()} (state ${claim.state})`, wallet, signer, claimInstructions(mode.cluster, wallet, claim));
    } catch (e) {
      console.log(`  claim FAILED: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  if (!plan.launch.due) {
    console.log(`no launch: ${plan.launch.reason}`);
    return;
  }
  // While the hold file exists, a scheduled launch waits (claims above still go out). It is
  // there for the hours in which the web page is being replaced, so that no demo coin shows
  // up before the page that describes its rules. --launch-now does not look at it.
  if (!args.flags.has('launch-now') && existsSync(HOLD_FILE)) {
    console.log(`no launch: on hold, because the file ${HOLD_FILE} exists (delete it to launch again)`);
    return;
  }
  // What the launch costs at the cluster's rent price (or the stated default without one).
  const rent = await readRent(opened.chain);
  const need = launchNeeds(rent);
  const [walletAccount] = await opened.chain.accounts([wallet]);
  const has = walletAccount?.lamports ?? 0n;
  console.log(`the launch needs ${gm.formatSol(need)} SOL in the wallet, which holds ${gm.formatSol(has)} SOL`);
  console.log(`  ${describeRent(rent)}`);
  if (has < need) {
    if (mode.send) throw new Error('REFUSED: the demo wallet holds too little SOL for a launch; nothing was sent');
    console.log('  note: with --send this launch would be refused for lack of SOL');
  }
  // With --send the mint is a fresh key made in memory for this one transaction; it is never
  // saved. A dry run makes no key: it prints the transaction with a fixed placeholder mint.
  const mintKey = mode.send ? Keypair.generate() : null;
  const mint = mintKey?.publicKey ?? placeholderAddress(21);
  const name = ownName ?? plan.launch.name;
  const symbol = ownSymbol ?? plan.launch.symbol;
  // launchInstructions refuses a name or a symbol that the launchpad would refuse (length, broken characters).
  const all = launchInstructions(mode.cluster, wallet, mint, name, symbol, plan.launch.uri);
  // --no-bets: the compute unit limit and create_token only (the first two instructions).
  const noBets = args.flags.has('no-bets');
  const ixs = noBets ? all.slice(0, 2) : all;
  const labels = new Map([[wallet.toBase58(), 'demo wallet'], [mint.toBase58(), mintKey === null ? 'new mint (placeholder)' : 'new mint']]);
  const what = noBets ? 'without bets' : `and bet ${gm.formatSol(DEMO_BET)} SOL on YES and on NO`;
  await printOrSend(s, `launch "${name}" (${symbol}) ${what}`, wallet, signer, ixs, mintKey === null ? [] : [mintKey], labels);
  if (mintKey !== null) {
    const t = gm.marketTimes(state.now);
    console.log(`launched "${name}": mint ${mint.toBase58()}, market ${gm.marketAddress(mode.cluster, mint).toBase58()}; betting closes about ${new Date(Number(t.bettingClosesAt) * 1000).toISOString()}`);
  }
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
