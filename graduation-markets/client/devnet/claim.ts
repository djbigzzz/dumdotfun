// claim.ts: claims every settled position of one wallet (a bettor of the scripted run, or
// any wallet whose keypair file you hold). Only a position's owner can claim, so this is the
// tool for finishing a run that stopped before its claims, or for collecting a refund.
//
// Dry run (the default): prints the claims it would send.
//   node --env-file-if-exists=.env devnet/claim.ts --keypair PATH
// Sending (devnet only): add --send.

import { PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { printOrSend } from '../lib/actions.ts';
import { readMarketAccount } from '../lib/crank-plan.ts';
import { claimInstructions, ownPositionFilters } from '../lib/demo-plan.ts';
import { COMMON_FLAGS, COMMON_VALUES, loadKeypair, openChain, parseArgs, runMode } from '../lib/runtime.ts';

const HELP = `claim.ts: claims every settled position of one wallet.
  --send            really send (devnet only). Without it: a dry run that only prints.
  --rpc URL         devnet RPC (or GM_RPC_URL)
  --keypair PATH    the wallet's keypair file (needed with --send)
  --wallet ADDRESS  the wallet's address, for a dry run without its keypair
  --mint MINT       only the position in this token's market`;

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), { flags: [...COMMON_FLAGS], values: [...COMMON_VALUES, 'keypair', 'wallet', 'mint'] });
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
  const onlyMint = args.values.get('mint');
  const opened = await openChain(mode);
  const s = { mode, connection: opened.connection, genesisHash: opened.genesisHash };
  const cluster = mode.cluster;
  console.log(`claim: ${mode.send ? 'SENDING to devnet' : 'DRY RUN (nothing is sent)'}; wallet ${wallet.toBase58()}`);

  const accounts = await opened.chain.programAccounts(gm.graduationMarketsProgramId(cluster), ownPositionFilters(wallet));
  const positions: { address: PublicKey; position: gm.Position }[] = [];
  for (const a of accounts) {
    try {
      const position = gm.decodePosition(a.data);
      if (position.owner.equals(wallet) && a.address.equals(gm.positionAddress(cluster, position.market, wallet))) positions.push({ address: a.address, position });
    } catch {
      console.log(`  note: account ${a.address.toBase58()} is not a position, skipped`);
    }
  }
  const markets = await opened.chain.accounts(positions.map((p) => p.position.market));
  let sent = 0;
  for (const [i, p] of positions.entries()) {
    const account = markets[i];
    const read = account === null || account === undefined ? null : readMarketAccount(cluster, account);
    if (read === null || !read.ok) {
      console.log(`  position ${p.address.toBase58()}: its market could not be read, skipped`);
      continue;
    }
    const m = read.value;
    if (onlyMint !== undefined && !m.mint.equals(new PublicKey(onlyMint))) continue;
    if (m.state === gm.STATE_OPEN) {
      console.log(`  market ${p.position.market.toBase58()} (mint ${m.mint.toBase58()}): still open, nothing to claim yet`);
      continue;
    }
    const amount = gm.claimAmountOf(m, p.position);
    const claim = { mint: m.mint, market: p.position.market, state: m.state, amount };
    await printOrSend(s, `claim ${gm.formatSol(amount)} SOL from market ${p.position.market.toBase58()} (mint ${m.mint.toBase58()}, state ${m.state})`, wallet, signer, claimInstructions(cluster, wallet, claim));
    sent += 1;
  }
  console.log(`${positions.length} position(s) found, ${sent} claim(s) ${mode.send ? 'sent' : 'would be sent'}`);
}

main().catch((e: unknown) => {
  console.error(e instanceof Error ? e.message : String(e));
  process.exitCode = 1;
});
