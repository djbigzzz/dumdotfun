// scripted-run.ts: the run of DESIGN.md 4.6 as a script (the Friday run of 5.3). Launch a
// token, purchases, bets from several wallets on both sides, a purchase past half and
// `observe`, the buy-out with `settle` behind it, `migrate`, `settle` if still open, every
// bettor claims, and the bought tokens are sold into the new pool. Every balance is
// printed after every step.
//
// Dry run (the default): plays the whole run on the module's arithmetic and prints every
// transaction it would send, with the SOL each wallet needs. Sends nothing.
//   node --env-file-if-exists=.env devnet/scripted-run.ts
// Sending (devnet only): add --send and --max-cost SOL (the most the buy-out may spend).
// Keypairs: --keypair PATH or GM_RUN_KEYPAIR (runner: launches, buys, pays observe,
// migrate, settle); --bettors PATHS or GM_BETTOR_KEYPAIRS (two or more, comma-separated).

import { Keypair, PublicKey, SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { migrateWithFallback, printOrSend, waitForPool } from '../lib/actions.ts';
import type { Sending } from '../lib/actions.ts';
import { readCurveAccount, readLaunchpadConfig, readMarketAccount } from '../lib/crank-plan.ts';
import { defaultRent, describeRent, readRent } from '../lib/costs.ts';
import { marketPositionFilters, marketPositions, planBuyOut } from '../lib/demo-plan.ts';
import {
  betStep, buyStep, claimStep, defaultBets, EARLY_BUYS, fundingShortfalls, launchStep, modelScriptedRun, observeStep, RUN_NAME, RUN_SYMBOL, settleStep,
  solToPassHalf,
} from '../lib/scripted-run-plan.ts';
import {
  COMMON_FLAGS, COMMON_VALUES, decodeClockUnixTimestamp, decodeTokenAccount, describeTransaction, loadKeypair, openChain, parseArgs,
  placeholderAddress, runMode, setting, splitPathList,
} from '../lib/runtime.ts';
import type { Chain } from '../lib/runtime.ts';

const HELP = `scripted-run.ts: the demo of DESIGN.md 4.6 on devnet, every balance printed.
  --send              really send (devnet only). Without it: a dry run that only prints.
  --rpc URL           devnet RPC (or GM_RPC_URL); optional in a dry run (then 1% fee and tier 0 are assumed)
  --keypair PATH      the runner wallet (or GM_RUN_KEYPAIR)
  --bettors PATHS     two or more bettor keypair files, comma-separated (or GM_BETTOR_KEYPAIRS)
  --max-cost SOL      required with --send: the most the buy-out may spend
  --uri LINK          the token's metadata link (default: none)
  --name TEXT         the token's name (default "${RUN_NAME}")
  --symbol TEXT       the token's symbol (default ${RUN_SYMBOL})
  --leave-unclaimed ADDRESSES  bettor wallets (comma-separated) whose claim is left for later, e.g. to try the page's Claim button
  --slippage-bps N    slippage limit of every purchase and of the pool sale (default 100)
  --keep-tokens       do not sell the bought tokens into the pool at the end`;

/** What the run assumes in a dry run without an RPC: the devnet settings of DESIGN.md 5.3. */
function assumedConfig(): gm.LaunchpadConfig {
  const zero = PublicKey.default;
  return {
    admin: zero, pendingAdmin: zero, feeRecipient: zero, raydiumAmmConfig: new PublicKey(gm.CLUSTER_ADDRESSES.devnet.raydiumAmmConfig0),
    feeBps: 100, migrationFee: 250_000_000n, paused: false, bump: 255, feeVaultBump: 255, pausedAt: 0n, resumeAt: 0n,
    pendingFeeRecipient: zero, guardian: zero, graduationHoldUntil: 0n, fallbackAmmConfig: zero,
  };
}

interface Live {
  readonly config: gm.LaunchpadConfig;
  readonly now: bigint;
  readonly curve: gm.BondingCurve | null;
  readonly market: gm.Market | null;
  readonly marketLamports: bigint;
  readonly positions: (gm.Position | null)[];
  readonly balances: bigint[];
  readonly runnerTokens: bigint;
}

async function readLive(chain: Chain, cluster: gm.Cluster, runner: PublicKey, bettors: readonly PublicKey[], mint: PublicKey | null): Promise<Live> {
  const m = mint ?? PublicKey.default;
  const marketAddress = gm.marketAddress(cluster, m);
  const addresses = [
    gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY, gm.bondingCurveAddress(cluster, m), marketAddress, gm.associatedTokenAddress(runner, m),
    runner, ...bettors, ...bettors.map((b) => gm.positionAddress(cluster, marketAddress, b)),
  ];
  const a = await chain.accounts(addresses);
  const config = readLaunchpadConfig(cluster, a[0] ?? null);
  if (!config.ok) throw new Error(config.reason);
  const clock = a[1];
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  let curve: gm.BondingCurve | null = null;
  let market: gm.Market | null = null;
  if (mint !== null) {
    const c = readCurveAccount(cluster, mint, a[2] ?? null);
    curve = c.ok ? c.value : null;
    const mk = a[3];
    if (mk !== null && mk !== undefined) {
      const r = readMarketAccount(cluster, mk);
      if (!r.ok) throw new Error(r.reason);
      market = r.value;
    }
  }
  const tokens = a[4];
  const n = bettors.length;
  const positions = bettors.map((b, i) => {
    const pa = a[6 + n + i];
    if (pa === null || pa === undefined || !pa.owner.equals(gm.graduationMarketsProgramId(cluster))) return null;
    const pos = gm.decodePosition(pa.data);
    return pos.owner.equals(b) ? pos : null;
  });
  return {
    config: config.value,
    now: decodeClockUnixTimestamp(clock.data),
    curve,
    market,
    marketLamports: a[3]?.lamports ?? 0n,
    positions,
    balances: [runner, ...bettors].map((_, i) => a[5 + i]?.lamports ?? 0n),
    runnerTokens: tokens === null || tokens === undefined ? 0n : decodeTokenAccount(tokens.data).amount,
  };
}

function printBalances(live: Live, step: string): void {
  console.log(`  balances after ${step}:`);
  live.balances.forEach((b, i) => console.log(`    ${i === 0 ? 'runner  ' : `bettor ${i}`} ${gm.formatSol(b)} SOL`));
  console.log(`    runner's tokens ${live.runnerTokens} units`);
  if (live.curve !== null) console.log(`    curve: ${gm.formatSol(live.curve.realSolReserves)} SOL in, ${live.curve.realTokenReserves} units left, completed_at ${live.curve.completedAt}, migrated ${live.curve.migrated}`);
  if (live.market !== null) {
    console.log(`    market: YES ${gm.formatSol(live.market.yesPool)} / NO ${gm.formatSol(live.market.noPool)} SOL, paid out ${gm.formatSol(live.market.paidOut)}, state ${live.market.state}, marks ${Number(live.market.halfSoldSeen)}${Number(live.market.haltSeen)}, account holds ${gm.formatSol(live.marketLamports)} SOL`);
  }
}

interface RunOptions {
  readonly uri: string;
  readonly name: string;
  readonly symbol: string;
  readonly slippageBps: number;
  readonly maxCost: bigint;
  readonly keepTokens: boolean;
  /** Bettor wallets (base58) whose claim is left for later. */
  readonly leaveUnclaimed: ReadonlySet<string>;
}

async function sendRun(s: Sending, chain: Chain, runner: Keypair, bettors: readonly Keypair[], o: RunOptions): Promise<void> {
  const { uri, name, symbol, slippageBps, maxCost, keepTokens } = o;
  const cluster = s.mode.cluster;
  const R = runner.publicKey;
  const B = bettors.map((k) => k.publicKey);
  const mintKey = Keypair.generate(); // the token's mint: made in memory for this run, never saved
  const step = async (title: string, payer: Keypair, ixs: Parameters<typeof printOrSend>[4], extra: Keypair[] = []): Promise<Live> => {
    await printOrSend(s, title, payer.publicKey, payer, ixs, extra);
    const live = await readLive(chain, cluster, R, B, mintKey.publicKey);
    printBalances(live, title);
    return live;
  };
  let live = await readLive(chain, cluster, R, B, null);

  // Funding, from the plan of the whole run at today's settings and the cluster's rent price.
  const rent = await readRent(chain);
  console.log(`  funding estimate: ${describeRent(rent)}`);
  const model = modelScriptedRun({ cluster, config: live.config, runner: R, bettors: B, mint: mintKey.publicKey, uri, name, symbol, start: live.now, slippageBps, maxCost, rent });
  const short = fundingShortfalls(live.balances, model.needs);
  if (short.length > 0) {
    for (const [i, has, need] of short) console.log(`  ${i === 0 ? 'runner' : `bettor ${i}`} has ${gm.formatSol(has)} SOL, needs ${gm.formatSol(need)}`);
    throw new Error('REFUSED: not enough devnet SOL; nothing was sent');
  }
  printBalances(live, 'nothing (start)');

  console.log(`  mint ${mintKey.publicKey.toBase58()} (if the run stops, finish it with crank.ts, demo-launcher.ts --sell-into-pool and devnet/claim.ts)`);
  live = await step(`1. launch the token "${name}" (${symbol})`, runner, launchStep(cluster, R, mintKey.publicKey, uri, name, symbol), [mintKey]);
  for (const [i, sol] of EARLY_BUYS.entries()) {
    if (live.curve === null) throw new Error('the curve is missing');
    const b = buyStep(cluster, R, mintKey.publicKey, gm.reservesOf(live.curve), live.config.feeBps, sol, slippageBps, true);
    if (!b.ok) throw new Error(`purchase ${i + 1}: ${b.reason}`);
    live = await step(`2.${i + 1} purchase of ${gm.formatSol(sol)} SOL`, runner, b.instructions);
  }
  for (const bet of defaultBets(B.length)) {
    const kp = bettors[bet.bettor];
    if (kp === undefined || live.curve === null) throw new Error('bettor or curve missing');
    const b = betStep(cluster, kp.publicKey, {
      market: live.market, curve: live.curve, config: live.config, now: live.now, position: live.positions[bet.bettor] ?? null, side: bet.side, amount: bet.amount,
    }, mintKey.publicKey);
    if (!b.ok) throw new Error(`bet of bettor ${bet.bettor + 1}: ${b.reason}`);
    live = await step(`3.${bet.bettor + 1} bettor ${bet.bettor + 1} bets ${gm.formatSol(bet.amount)} SOL on ${bet.side === gm.SIDE_YES ? 'YES' : 'NO'}`, kp, b.instructions);
  }
  if (live.curve === null) throw new Error('the curve is missing');
  const pastHalf = solToPassHalf(gm.reservesOf(live.curve), live.config.feeBps);
  if (pastHalf > 0n) {
    const b = buyStep(cluster, R, mintKey.publicKey, gm.reservesOf(live.curve), live.config.feeBps, pastHalf, slippageBps, false);
    if (!b.ok) throw new Error(`purchase past half: ${b.reason}`);
    live = await step(`4. purchase of ${gm.formatSol(pastHalf)} SOL past half`, runner, b.instructions);
  }
  if (live.curve === null) throw new Error('the curve is missing');
  const ob = observeStep(cluster, { market: live.market, curve: live.curve, config: live.config, now: live.now });
  if (!ob.ok) throw new Error(`observe: ${ob.reason}`);
  live = await step('5. observe at half', runner, ob.instructions);
  if (live.curve === null) throw new Error('the curve is missing');
  // Every position of the market, read now: the buy-out is refused if any wallet but the
  // run's own (runner and bettors) has a stake in it.
  const marketAddress = gm.marketAddress(cluster, mintKey.publicKey);
  live = await readLive(chain, cluster, R, B, mintKey.publicKey);
  if (live.curve === null) throw new Error('the curve is missing');
  const held = marketPositions(cluster, marketAddress, await chain.programAccounts(gm.graduationMarketsProgramId(cluster), marketPositionFilters(marketAddress)));
  const bo = planBuyOut({
    cluster, now: live.now, config: live.config, wallet: R, curve: live.curve, market: live.market,
    marketPositions: held, allowedOwners: [R, ...B], maxCost,
  });
  if (!bo.ok) throw new Error(`buy-out: ${bo.reason}`);
  live = await step(`6. buy-out for ${gm.formatSol(bo.quote.total)} SOL${bo.settleState === null ? '' : ' and settle'}`, runner, bo.instructions);
  await migrateWithFallback(s, R, runner, mintKey.publicKey, live.config);
  live = await readLive(chain, cluster, R, B, mintKey.publicKey);
  printBalances(live, '7. migrate');
  if (live.market !== null && live.market.state === gm.STATE_OPEN && live.curve !== null) {
    const st = settleStep(cluster, { market: live.market, curve: live.curve, config: live.config, now: live.now });
    if (!st.ok) throw new Error(`settle: ${st.reason}`);
    live = await step('8. settle', runner, st.instructions);
  }
  for (const [i, kp] of bettors.entries()) {
    const pos = live.positions[i] ?? null;
    if (pos === null || live.market === null) continue;
    if (o.leaveUnclaimed.has(kp.publicKey.toBase58())) {
      console.log(`9.${i + 1} bettor ${i + 1} (${kp.publicKey.toBase58()}): claim of ${gm.formatSol(gm.claimAmountOf(live.market, pos))} SOL left for later, as asked`);
      continue;
    }
    const c = claimStep(cluster, kp.publicKey, live.market, pos);
    if (!c.ok) throw new Error(`claim of bettor ${i + 1}: ${c.reason}`);
    live = await step(`9.${i + 1} bettor ${i + 1} claims ${gm.formatSol(c.amount)} SOL`, kp, c.instructions);
  }
  if (!keepTokens) {
    const sale = await waitForPool(chain, cluster, R, mintKey.publicKey, slippageBps, 30);
    if (!sale.ok) throw new Error(`pool sale: ${sale.reason}`);
    live = await step(`10. sell ${sale.tokensIn} token units into the pool (at least ${gm.formatSol(sale.minLamports)} SOL)`, runner, sale.instructions);
  }
  console.log(`done. mint ${mintKey.publicKey.toBase58()}, market ${gm.marketAddress(cluster, mintKey.publicKey).toBase58()}`);
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), {
    flags: [...COMMON_FLAGS, 'keep-tokens'],
    values: [...COMMON_VALUES, 'keypair', 'bettors', 'max-cost', 'uri', 'name', 'symbol', 'leave-unclaimed', 'slippage-bps'],
  });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const mode = runMode(args, process.env, false);
  if (mode.cluster !== 'devnet' || mode.snapshotPath !== null) throw new Error('scripted-run works on the devnet ids only');
  const runnerPath = setting(args, 'keypair', process.env, 'GM_RUN_KEYPAIR');
  const bettorPaths = splitPathList(setting(args, 'bettors', process.env, 'GM_BETTOR_KEYPAIRS') ?? '');
  const maxCostText = args.values.get('max-cost');
  if (mode.send) {
    if (runnerPath === undefined) throw new Error('--send needs the runner wallet: --keypair PATH or GM_RUN_KEYPAIR');
    if (bettorPaths.length < 2) throw new Error('--send needs two or more bettor wallets: --bettors PATHS or GM_BETTOR_KEYPAIRS');
    if (maxCostText === undefined) throw new Error('--send needs --max-cost SOL: the most the buy-out may spend');
  }
  const runner = runnerPath === undefined ? null : loadKeypair(runnerPath, 'runner keypair');
  const bettorKeys = bettorPaths.map((p, i) => loadKeypair(p, `bettor ${i + 1} keypair`));
  const keys = new Set([runner?.publicKey.toBase58(), ...bettorKeys.map((k) => k.publicKey.toBase58())].filter((k) => k !== undefined));
  if (keys.size !== (runner === null ? 0 : 1) + bettorKeys.length) throw new Error('the runner and the bettors must be different wallets');
  const uri = args.values.get('uri') ?? '';
  const name = args.values.get('name') ?? RUN_NAME;
  const symbol = args.values.get('symbol') ?? RUN_SYMBOL;
  const slippageText = args.values.get('slippage-bps') ?? '100';
  if (!/^\d{1,4}$/.test(slippageText) || Number(slippageText) > 1000) throw new Error('--slippage-bps must be 0 to 1000');
  const slippageBps = Number(slippageText);
  const maxCost = maxCostText === undefined ? 100n * 1_000_000_000n : gm.parseSolAmount(maxCostText);
  const leaveUnclaimed = new Set(splitPathList(args.values.get('leave-unclaimed') ?? '').map((a) => new PublicKey(a).toBase58()));
  for (const a of leaveUnclaimed) {
    if (!bettorKeys.some((k) => k.publicKey.toBase58() === a)) throw new Error(`--leave-unclaimed: ${a} is not one of the bettor wallets`);
  }

  console.log(`scripted-run: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}`);
  if (mode.send) {
    const opened = await openChain(mode);
    if (runner === null) throw new Error('no runner keypair');
    await sendRun({ mode, connection: opened.connection, genesisHash: opened.genesisHash }, opened.chain, runner, bettorKeys, {
      uri, name, symbol, slippageBps, maxCost, keepTokens: args.flags.has('keep-tokens'), leaveUnclaimed,
    });
    return;
  }

  // Dry run: the whole run on the module's arithmetic.
  const R = runner?.publicKey ?? placeholderAddress(10);
  const B = bettorKeys.length >= 2 ? bettorKeys.map((k) => k.publicKey) : [11, 12, 13, 14].map((n) => placeholderAddress(n));
  let config = assumedConfig();
  let start = 1_796_000_000n;
  let balances: bigint[] | null = null;
  let rent = defaultRent();
  if (mode.rpcUrl !== null) {
    const opened = await openChain(mode);
    const live = await readLive(opened.chain, 'devnet', R, B, null);
    config = live.config;
    start = live.now;
    balances = live.balances;
    rent = await readRent(opened.chain);
  } else {
    console.log('no RPC given: assuming a 1% fee, a 0.25 SOL migration fee and fee tier 0 (DESIGN.md 5.3)');
  }
  console.log(`funding estimate: ${describeRent(rent)}`);
  // A placeholder mint for the printout (fixed, never a key anybody holds); the real run makes a fresh one.
  const mint = placeholderAddress(20);
  const model = modelScriptedRun({ cluster: 'devnet', config, runner: R, bettors: B, mint, uri, name, symbol, start, slippageBps, maxCost, rent });
  const labels = new Map<string, string>([[R.toBase58(), runner === null ? 'runner (placeholder)' : 'runner'], [mint.toBase58(), 'new mint']]);
  B.forEach((b, i) => labels.set(b.toBase58(), `bettor ${i + 1}${bettorKeys.length >= 2 ? '' : ' (placeholder)'}`));
  for (const st of model.steps) {
    console.log(describeTransaction(`WOULD SEND: ${st.title}`, st.payer, st.instructions, labels));
    for (const l of st.lines) console.log(`  ${l}`);
  }
  for (const a of leaveUnclaimed) console.log(`note: the claim of bettor wallet ${a} would be left for later (--leave-unclaimed)`);
  if (!args.flags.has('keep-tokens')) console.log('WOULD SEND: 10. the sale of the runner\'s tokens into the new pool (built once the pool exists)');
  console.log(`predicted result: state ${model.finalState}; claims ${model.payouts.map((p) => gm.formatSol(p)).join(', ')} SOL`);
  model.needs.forEach((need, i) => {
    const has = balances?.[i];
    console.log(`  ${i === 0 ? 'runner  ' : `bettor ${i}`} needs ${gm.formatSol(need)} SOL${has === undefined ? '' : `, has ${gm.formatSol(has)}`}`);
  });
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
