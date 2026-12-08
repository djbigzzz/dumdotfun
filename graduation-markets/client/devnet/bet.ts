// bet.ts: one bet from one wallet on one token's market, after the program's own rules
// (gm.checkBetRules) say it would be taken now. For setting up demo markets (for example a
// market with a bet on one side only) and for trying a market without the page.
//
// Dry run (the default): prints the bet it would send.
//   node --env-file-if-exists=.env devnet/bet.ts --keypair PATH --mint MINT --side yes --amount 0.05
// Sending (devnet only): add --send.

import { PublicKey, SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { printOrSend } from '../lib/actions.ts';
import { readCurveAccount, readLaunchpadConfig, readMarketAccount } from '../lib/crank-plan.ts';
import { betStep } from '../lib/scripted-run-plan.ts';
import { COMMON_FLAGS, COMMON_VALUES, decodeClockUnixTimestamp, loadKeypair, openChain, parseArgs, runMode } from '../lib/runtime.ts';

const HELP = `bet.ts: one bet from one wallet, checked against the program's rules first.
  --send            really send (devnet only). Without it: a dry run that only prints.
  --rpc URL         devnet RPC (or GM_RPC_URL)
  --keypair PATH    the betting wallet's keypair file (needed with --send)
  --wallet ADDRESS  the wallet's address, for a dry run without its keypair
  --mint MINT       the token whose market takes the bet
  --side yes|no     the side
  --amount SOL      the stake, e.g. 0.05`;

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), { flags: [...COMMON_FLAGS], values: [...COMMON_VALUES, 'keypair', 'wallet', 'mint', 'side', 'amount'] });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const mode = runMode(args, process.env, true);
  const keypairPath = args.values.get('keypair');
  if (mode.send && keypairPath === undefined) throw new Error('--send needs the wallet: --keypair PATH');
  const signer = keypairPath === undefined ? null : loadKeypair(keypairPath, 'wallet keypair');
  const walletText = args.values.get('wallet');
  if (signer === null && walletText === undefined) throw new Error('give --keypair PATH or --wallet ADDRESS');
  const wallet = signer?.publicKey ?? new PublicKey(walletText ?? '');
  const mintText = args.values.get('mint');
  const sideText = args.values.get('side');
  const amountText = args.values.get('amount');
  if (mintText === undefined || sideText === undefined || amountText === undefined) throw new Error('--mint, --side and --amount are needed (see --help)');
  if (sideText !== 'yes' && sideText !== 'no') throw new Error('--side is yes or no');
  const side = sideText === 'yes' ? gm.SIDE_YES : gm.SIDE_NO;
  const amount = gm.parseSolAmount(amountText);
  const mint = new PublicKey(mintText);
  const cluster = mode.cluster;

  const opened = await openChain(mode);
  const s = { mode, connection: opened.connection, genesisHash: opened.genesisHash };
  const marketAddress = gm.marketAddress(cluster, mint);
  const [configAccount, clock, curveAccount, marketAccount, positionAccount] = await opened.chain.accounts([
    gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY, gm.bondingCurveAddress(cluster, mint), marketAddress, gm.positionAddress(cluster, marketAddress, wallet),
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
  let position: gm.Position | null = null;
  if (positionAccount !== null && positionAccount !== undefined && positionAccount.owner.equals(gm.graduationMarketsProgramId(cluster))) {
    position = gm.decodePosition(positionAccount.data);
  }
  const now = decodeClockUnixTimestamp(clock.data);
  console.log(`bet: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; wallet ${wallet.toBase58()}; market ${marketAddress.toBase58()}`);
  const b = betStep(cluster, wallet, { market, curve: curve.value, config: config.value, now, position, side, amount }, mint);
  if (!b.ok) throw new Error(`REFUSED, nothing sent: the program would refuse this bet: ${b.reason}`);
  await printOrSend(s, `bet ${gm.formatSol(amount)} SOL on ${sideText.toUpperCase()} for mint ${mint.toBase58()}`, wallet, signer, b.instructions);
  const times = gm.marketTimes(curve.value.createdAt);
  console.log(`betting closes at ${new Date(Number(times.bettingClosesAt) * 1000).toISOString()} at the latest (or when half the curve is sold)`);
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
