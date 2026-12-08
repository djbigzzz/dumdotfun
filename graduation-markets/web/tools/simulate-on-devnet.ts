// A check that SENDS NOTHING: it reads devnet with the page's own loader, builds the
// transactions the page would build (bet, buy, sell, launch, update market, claim) with the
// page's own code, and asks the RPC to SIMULATE each one with signature checks off. Devnet
// runs the real programs on the real accounts and reports whether the transaction would be
// accepted; nothing is signed, nothing is submitted, no key file is read.
//
//   node tools/simulate-on-devnet.ts
//
// The fee payers are public addresses of the team's devnet wallets (and, for a claim, the
// owner of an unclaimed position), used only as names in the simulation.

import { Keypair } from '@solana/web3.js';
import type { Transaction } from '@solana/web3.js';
import * as gm from '../../client/gradmarket.ts';
import { load } from '../src/chain/loader.ts';
import { Rpc } from '../src/chain/rpc.ts';
import { buildBetAction, buildBuyAction, buildClaimAction, buildLaunchAction, buildSellAction, buildUpdateAction } from '../src/logic/actions.ts';
import type { Blockhash, BuiltAction } from '../src/logic/actions.ts';
import { DEFAULT_RPC_URL, DEMO_WALLET, DEVNET_GENESIS_HASH, TEAM_WALLETS } from '../src/logic/config.ts';
import { explainTransactionError } from '../src/logic/errors.ts';
import { chooseFeatured } from '../src/logic/featured.ts';
import { sol, tokens } from '../src/logic/format.ts';
import { buildPanel, quoteBet } from '../src/logic/panel.ts';
import { coinTitle } from '../src/logic/snapshot.ts';
import { checkLaunch, quoteBuyText, quoteSellText } from '../src/logic/trade.ts';

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

interface SimulationResult {
  readonly err: unknown;
  readonly unitsConsumed?: number;
  readonly logs?: string[] | null;
}

async function rpcCall<T>(method: string, params: unknown[]): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    const response = await fetch(DEFAULT_RPC_URL, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    if (response.status === 429 && attempt < 5) {
      await pause(1_500 * (attempt + 1));
      continue;
    }
    const body = (await response.json()) as { result?: T; error?: { message: string } };
    if (body.result === undefined) throw new Error(`${method}: ${body.error?.message ?? `HTTP ${response.status}`}`);
    return body.result;
  }
}

let failures = 0;

async function simulate(label: string, action: BuiltAction, expectError: boolean): Promise<void> {
  await pause(700);
  const transaction: Transaction = action.transaction;
  const wire = transaction.serialize({ requireAllSignatures: false, verifySignatures: false }).toString('base64');
  const result = await rpcCall<{ value: SimulationResult }>('simulateTransaction', [
    wire,
    { encoding: 'base64', sigVerify: false, replaceRecentBlockhash: true, commitment: 'confirmed' },
  ]);
  const { err, unitsConsumed } = result.value;
  const accepted = err === null;
  const asExpected = accepted !== expectError;
  if (!asExpected) failures += 1;
  const verdict = accepted ? 'would be ACCEPTED' : `would be REFUSED: "${explainTransactionError(err, action.programs)}" (${JSON.stringify(err)})`;
  console.log(`${asExpected ? 'ok  ' : 'FAIL'} ${label}: ${verdict}; ${unitsConsumed ?? '?'} compute units`);
  if (!asExpected && result.value.logs) console.log(result.value.logs.map((l) => `       ${l}`).join('\n'));
}

async function main(): Promise<void> {
  const genesis = await rpcCall<string>('getGenesisHash', []);
  if (genesis !== DEVNET_GENESIS_HASH) throw new Error('not devnet');
  const rpc = new Rpc(DEFAULT_RPC_URL);
  const recent: Blockhash = await rpc.read((c) => c.getLatestBlockhash('confirmed'));

  // The state as the page reads it, without a wallet.
  const first = await load(rpc, null, null);
  const snapshot = first.snapshot;
  const now = snapshot.clusterNow;
  console.log(`devnet: ${snapshot.coins.length} coins, rent ${snapshot.rent.lamportsPerByte} lamports per byte, launchpad fee ${snapshot.config.feeBps / 100}%`);
  const featured = chooseFeatured(snapshot.coins, snapshot.config, now, DEMO_WALLET);
  if (featured === null) {
    console.log('no coin on devnet yet: only a launch can be simulated');
  } else {
    console.log(`today's coin: ${coinTitle(featured)} (${featured.mint}), ${buildPanel({ coin: featured, config: snapshot.config, now, rent: snapshot.rent, wallet: null }).statusLine}`);
  }

  // A team wallet with SOL, read together with today's coin exactly as the page reads a connected wallet.
  let payer: string | null = null;
  let funded = first;
  for (const address of TEAM_WALLETS.slice(4)) {
    await pause(700);
    const loaded = await load(rpc, address, featured === null ? null : featured.mint);
    if (loaded.funds !== null && loaded.funds.balance >= 600_000_000n) {
      payer = address;
      funded = loaded;
      break;
    }
  }
  if (payer === null || funded.funds === null) {
    console.log('no team bettor wallet holds 0.6 devnet SOL: bet, buy and launch cannot be simulated');
  } else {
    const funds = funded.funds;
    console.log(`fee payer for the simulations: ${payer} with ${sol(funds.balance)} SOL`);
    const snap = funded.snapshot;
    const coin = featured === null ? null : (snap.coins.find((c) => c.mint === featured.mint) ?? null);

    if (coin !== null) {
      const input = { coin, config: snap.config, now: snap.clusterNow, rent: snap.rent, wallet: { address: payer, balance: funds.balance } };
      for (const side of [gm.SIDE_YES, gm.SIDE_NO] as const) {
        const quote = quoteBet(input, side, 50_000_000n);
        if (quote.allowed) {
          await simulate(`bet 0.05 SOL on ${side === gm.SIDE_YES ? 'Believers' : 'Doubters'} of ${coinTitle(coin)}`, buildBetAction({ wallet: payer, mint: coin.mint, side, amount: 50_000_000n }, recent), false);
        } else {
          console.log(`skip bet on side ${side}: the page would not offer it (${quote.problem})`);
        }
      }
      const tradeWallet = { address: payer, balance: funds.balance, tokenBalance: funds.tokenBalance };
      const buy = quoteBuyText(coin, snap.config, snap.clusterNow, snap.rent, tradeWallet, '0.1');
      if (buy.ok && buy.solIn !== null && buy.minTokensOut !== null) {
        await simulate(`buy ${coinTitle(coin)} for 0.1 SOL (at least ${tokens(buy.minTokensOut)} tokens)`, buildBuyAction(payer, coin.mint, buy.solIn, buy.minTokensOut, recent), false);
      } else {
        console.log(`skip buy: ${buy.problem}`);
      }
      if (funds.tokenBalance !== null && funds.tokenBalance > 0n) {
        const sell = quoteSellText(coin, snap.config, snap.clusterNow, tradeWallet, '1');
        if (sell.ok && sell.tokensIn !== null && sell.minSolOut !== null) {
          await simulate(`sell 1 token of ${coinTitle(coin)}`, buildSellAction(payer, coin.mint, sell.tokensIn, sell.minSolOut, recent), false);
        } else {
          console.log(`skip sell: ${sell.problem}`);
        }
      } else {
        console.log('skip sell: the fee payer holds none of this coin');
      }
    }

    const form = checkLaunch({ name: 'Simulated coin', symbol: 'SIM', link: '' }, snap.rent, funds.balance);
    if (form.ok) {
      const mint = Keypair.generate().publicKey.toBase58();
      await simulate(`launch "${form.name}" (the page says: ${form.costLine})`, buildLaunchAction(payer, mint, form.name, form.symbol, form.uri, recent), false);
    } else {
      console.log(`skip launch: ${form.problem}`);
    }
  }

  // "Update market" wherever the page would offer it; a claim for one unclaimed position of a settled market.
  let updates = 0;
  let claims = 0;
  let closedBet = false;
  const anyPayer = payer ?? TEAM_WALLETS[1] ?? DEMO_WALLET;
  for (const coin of snapshot.coins) {
    const panel = buildPanel({ coin, config: snapshot.config, now, rent: snapshot.rent, wallet: null });
    if (panel.update !== null && updates < 3) {
      updates += 1;
      await simulate(`update market of ${coinTitle(coin)} (${panel.update.kind}: ${panel.update.line})`, buildUpdateAction(anyPayer, coin.mint, panel.update.kind, recent), false);
    }
    if (panel.phase === 'settled' && coin.positions[0] !== undefined && claims < 2) {
      claims += 1;
      const owner = coin.positions[0].position.owner.toBase58();
      const mine = buildPanel({ coin, config: snapshot.config, now, rent: snapshot.rent, wallet: { address: owner, balance: null } });
      await simulate(`claim on ${coinTitle(coin)} by ${owner} (the page says: ${mine.claim?.line})`, buildClaimAction(owner, coin.mint, recent), false);
    }
    if (panel.phase !== 'open' && coin.market !== null && !closedBet && payer !== null) {
      closedBet = true;
      await simulate(`a bet on ${coinTitle(coin)}, whose betting is closed (the page offers no such button)`, buildBetAction({ wallet: payer, mint: coin.mint, side: gm.SIDE_YES, amount: 10_000_000n }, recent), true);
    }
  }
  if (updates === 0) console.log('no market has anything to update right now');
  if (claims === 0) console.log('no settled market has an unclaimed position right now');
  console.log(failures === 0 ? 'RESULT: every simulation ended as the page expects. Nothing was sent.' : `RESULT: ${failures} simulation(s) did NOT end as the page expects. Nothing was sent.`);
}

main().catch((e: unknown) => {
  console.log(`STOPPED: ${e instanceof Error ? e.message : String(e)}`);
});
