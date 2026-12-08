// trade.ts: one purchase on a token's curve, or the sale of all of a wallet's tokens back
// into the curve, with a real slippage limit. For setting up demo markets: for example a
// purchase past half (so that `observe` closes betting and the crank has a mark to record),
// then the sale back, which returns the SOL less the launchpad's fee both ways.
//
// Dry run (the default): prints what it would send.
//   node --env-file-if-exists=.env devnet/trade.ts --keypair PATH --mint MINT --buy 0.5
//   node --env-file-if-exists=.env devnet/trade.ts --keypair PATH --mint MINT --buy-past-half
//   node --env-file-if-exists=.env devnet/trade.ts --keypair PATH --mint MINT --sell-all
// Sending (devnet only): add --send. A purchase that would sell the curve out is refused.

import { PublicKey, SYSVAR_CLOCK_PUBKEY } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { printOrSend } from '../lib/actions.ts';
import { readCurveAccount, readLaunchpadConfig } from '../lib/crank-plan.ts';
import { buyStep, solToPassHalf } from '../lib/scripted-run-plan.ts';
import { COMMON_FLAGS, COMMON_VALUES, decodeTokenAccount, loadKeypair, openChain, parseArgs, runMode } from '../lib/runtime.ts';

const HELP = `trade.ts: one purchase on a curve, or the sale of all the wallet's tokens back into it.
  --send             really send (devnet only). Without it: a dry run that only prints.
  --rpc URL          devnet RPC (or GM_RPC_URL)
  --keypair PATH     the wallet's keypair file (needed with --send)
  --wallet ADDRESS   the wallet's address, for a dry run without its keypair
  --mint MINT        the token
  --buy SOL          buy for this much SOL (fee included)
  --buy-past-half    buy just enough to leave less than half the curve unsold
  --sell-all         sell every token the wallet holds back into the curve
  --slippage-bps N   slippage limit (default 100)`;

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), {
    flags: [...COMMON_FLAGS, 'buy-past-half', 'sell-all'],
    values: [...COMMON_VALUES, 'keypair', 'wallet', 'mint', 'buy', 'slippage-bps'],
  });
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
  if (mintText === undefined) throw new Error('--mint is needed');
  const mint = new PublicKey(mintText);
  const buyText = args.values.get('buy');
  const kinds = [buyText !== undefined, args.flags.has('buy-past-half'), args.flags.has('sell-all')].filter((x) => x).length;
  if (kinds !== 1) throw new Error('give exactly one of --buy SOL, --buy-past-half, --sell-all');
  const slippageText = args.values.get('slippage-bps') ?? '100';
  if (!/^\d{1,4}$/.test(slippageText) || Number(slippageText) > 1000) throw new Error('--slippage-bps must be 0 to 1000');
  const slippageBps = Number(slippageText);
  const cluster = mode.cluster;

  const opened = await openChain(mode);
  const s = { mode, connection: opened.connection, genesisHash: opened.genesisHash };
  const [configAccount, clock, curveAccount, tokenAccount] = await opened.chain.accounts([
    gm.launchpadConfigAddress(cluster), SYSVAR_CLOCK_PUBKEY, gm.bondingCurveAddress(cluster, mint), gm.associatedTokenAddress(wallet, mint),
  ]);
  if (clock === null || clock === undefined) throw new Error('the Clock sysvar could not be read');
  const config = readLaunchpadConfig(cluster, configAccount ?? null);
  if (!config.ok) throw new Error(config.reason);
  const curve = readCurveAccount(cluster, mint, curveAccount ?? null);
  if (!curve.ok) throw new Error(curve.reason);
  if (curve.value.complete) throw new Error('REFUSED, nothing sent: the curve is sold out');
  const reserves = gm.reservesOf(curve.value);
  console.log(`trade: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; wallet ${wallet.toBase58()}; curve holds ${gm.formatSol(reserves.realSol)} SOL, ${reserves.realToken} token units left (half is ${gm.MIN_TOKENS_LEFT})`);

  if (args.flags.has('sell-all')) {
    const held = tokenAccount === null || tokenAccount === undefined ? 0n : decodeTokenAccount(tokenAccount.data).amount;
    if (held === 0n) throw new Error('REFUSED, nothing sent: the wallet holds no tokens of this mint');
    const q = gm.quoteSell(reserves, held, config.value.feeBps);
    const minSol = gm.minOut(q.solToSeller, slippageBps);
    await printOrSend(s, `sell ${held} token units back into the curve for about ${gm.formatSol(q.solToSeller)} SOL (at least ${gm.formatSol(minSol)})`, wallet, signer, [
      gm.buildSellInstruction({ cluster, seller: wallet, mint, tokensIn: held, minSolOut: minSol }),
    ]);
    return;
  }
  const solIn = buyText !== undefined ? gm.parseSolAmount(buyText) : solToPassHalf(reserves, config.value.feeBps);
  if (solIn === 0n) throw new Error('REFUSED, nothing sent: the curve is already past half');
  const b = buyStep(cluster, wallet, mint, reserves, config.value.feeBps, solIn, slippageBps, false);
  if (!b.ok) throw new Error(`REFUSED, nothing sent: ${b.reason}`);
  await printOrSend(s, `buy for ${gm.formatSol(solIn)} SOL: about ${b.quote.tokensOut} token units, ${b.quote.reservesAfter.realToken} left on the curve`, wallet, signer, b.instructions);
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
