// End-to-end check of the page's actions on Solana DEVNET, through the page's own code: the
// same loader, panel, quotes, builders and sign-send-confirm function that the buttons call.
// Only the wallet is different: a key file of the team's devnet test wallets signs instead of
// Phantom. Every figure the page would show is compared with what the chain says (the
// confirmed transaction's own balance changes and the accounts read back).
//
// It SENDS NOTHING unless --send is given; without it every transaction is simulated.
// It refuses any RPC that is not devnet (the page's own check), and signs only with key
// files whose public address is one of the four bettor wallets below.
//
//   node tools/devnet-e2e.ts --step <name> [--mint <address>] [--name "..."] [--symbol ...] [--send]
//
// Steps: read, launch, buy, sell, bet, claim, update. Key files are read from ../keys
// (relative to this folder; --keys <folder> to change it). A key is never printed.

import { readFileSync } from 'node:fs';
import { Keypair, PublicKey } from '@solana/web3.js';
import type { Connection, VersionedTransactionResponse } from '@solana/web3.js';
import * as gm from '../../client/gradmarket.ts';
import { load } from '../src/chain/loader.ts';
import type { Loaded } from '../src/chain/loader.ts';
import { Rpc } from '../src/chain/rpc.ts';
import { ActionFailure, signSendConfirm } from '../src/chain/send.ts';
import type { ConnectedWallet } from '../src/chain/wallets.ts';
import { buildBetAction, buildBuyAction, buildClaimAction, buildLaunchAction, buildSellAction, buildUpdateAction } from '../src/logic/actions.ts';
import type { Blockhash, BuiltAction } from '../src/logic/actions.ts';
import { DEFAULT_RPC_URL } from '../src/logic/config.ts';
import { tokens, tokensExact } from '../src/logic/format.ts';
import { buildPanel, costLines, marketLabel, quoteBet, quoteBetText } from '../src/logic/panel.ts';
import type { PanelInput } from '../src/logic/panel.ts';
import { networkFee, tokenAccountDeposit } from '../src/logic/rent.ts';
import { coinTitle, positionOf } from '../src/logic/snapshot.ts';
import type { Coin } from '../src/logic/snapshot.ts';
import { checkLaunch, quoteBuyText, quoteSellText } from '../src/logic/trade.ts';

const BETTORS: Readonly<Record<string, string>> = {
  'bettor-1': '2i2ddwzic2UjPud7EdWcSZWZbpqeAq22BTMxgxAtM4LF',
  'bettor-2': 'A9Xe4ommpk8vemJbxTKz4yqJ74UXQabmeRZxc7uLfp7w',
  'bettor-3': '3tKyQnG95gHLc1SAWvGRbaaBcQJtE1tCaFuxMuaoVzmN',
  'bettor-4': '2yuCdKfLyKsWb7RdYLExG571EE5BeBppYqx1uhBZ5oUj',
};

const args = process.argv.slice(2);
function option(name: string): string | null {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && i + 1 < args.length ? (args[i + 1] ?? null) : null;
}
const SEND = args.includes('--send');
const KEYS = option('keys') ?? '../keys';

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));
const exact = (lamports: bigint): string => `${gm.formatSol(lamports < 0n ? -lamports : lamports)}${lamports < 0n ? ' (negative)' : ''} SOL`;

let failures = 0;
function compare(what: string, page: bigint | string | number | boolean | null, chain: bigint | string | number | boolean | null): void {
  const same = page === chain;
  if (!same) failures += 1;
  const show = (v: unknown): string => (typeof v === 'bigint' ? `${v} lamports/units` : JSON.stringify(v));
  console.log(`  ${same ? 'SAME' : 'DIFF'}  ${what}: page ${show(page)} | chain ${show(chain)}`);
}

/** A wallet backed by a key file, exactly like the page's local test wallet. */
function keyWallet(name: string): { wallet: ConnectedWallet; address: string } {
  const expected = BETTORS[name];
  if (expected === undefined) throw new Error(`unknown wallet ${name}`);
  let keypair: Keypair;
  try {
    keypair = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(readFileSync(`${KEYS}/${name}-devnet.json`, 'utf8')) as number[]));
  } catch {
    throw new Error(`the key file of ${name} could not be read (its content is not shown)`);
  }
  const address = keypair.publicKey.toBase58();
  if (address !== expected) throw new Error(`the key file of ${name} is not the expected wallet ${expected}`);
  return {
    address,
    wallet: {
      id: 'burner',
      label: name,
      address,
      async signTransaction(transaction) {
        transaction.partialSign(keypair);
        return transaction;
      },
      async disconnect() {},
      onChange() {},
    },
  };
}

const rpc = new Rpc(option('rpc') ?? DEFAULT_RPC_URL);
const connection: Connection = rpc.connection;

async function loadFor(wallet: string | null, mint: string | null): Promise<Loaded> {
  await pause(600);
  return load(rpc, wallet, mint);
}

function nowOf(loaded: Loaded): bigint {
  return loaded.snapshot.clusterNow + BigInt(Math.max(0, Math.floor((Date.now() - loaded.loadedAtMs) / 1000)));
}

function coinOf(loaded: Loaded, mint: string): Coin {
  const coin = loaded.snapshot.coins.find((c) => c.mint === mint);
  if (coin === undefined) throw new Error(`coin ${mint} not found on devnet`);
  return coin;
}

async function transactionOf(signature: string): Promise<VersionedTransactionResponse> {
  for (let attempt = 0; attempt < 20; attempt++) {
    await pause(1_500);
    try {
      const tx = await connection.getTransaction(signature, { commitment: 'confirmed', maxSupportedTransactionVersion: 0 });
      if (tx !== null) return tx;
    } catch {
      // rate limit: try again
    }
  }
  throw new Error(`transaction ${signature} not readable`);
}

/** The SOL the fee payer gave (positive) or received (negative), from the transaction itself. */
function payerSpent(tx: VersionedTransactionResponse): bigint {
  const meta = tx.meta;
  if (meta === null) throw new Error('no meta');
  return BigInt(meta.preBalances[0] ?? 0) - BigInt(meta.postBalances[0] ?? 0);
}

function tokenChange(tx: VersionedTransactionResponse, owner: string, mint: string): bigint {
  const meta = tx.meta;
  if (meta === null) throw new Error('no meta');
  const find = (list: typeof meta.preTokenBalances): bigint => {
    const row = (list ?? []).find((b) => b.owner === owner && b.mint === mint);
    return row === undefined ? 0n : BigInt(row.uiTokenAmount.amount);
  };
  return find(meta.postTokenBalances) - find(meta.preTokenBalances);
}

/** Runs one action: simulated without --send, signed and sent with it. Returns the signature. */
async function act(label: string, walletName: string, build: (recent: Blockhash) => BuiltAction, extra: readonly Keypair[] = []): Promise<string | null> {
  const { wallet } = keyWallet(walletName);
  if (!SEND) {
    const recent = await rpc.read((c) => c.getLatestBlockhash('confirmed'));
    const action = build(recent);
    const signed = await wallet.signTransaction(action.transaction);
    for (const signer of extra) signed.partialSign(signer);
    const result = await rpc.read((c) => c.simulateTransaction(signed));
    console.log(`DRY RUN ${label}: simulation ${result.value.err === null ? 'ACCEPTED' : `REFUSED ${JSON.stringify(result.value.err)}`} (${result.value.unitsConsumed ?? '?'} CU). Nothing sent.`);
    return null;
  }
  const steps: string[] = [];
  try {
    const signature = await signSendConfirm(rpc, wallet, build, extra, (step) => steps.push(step));
    console.log(`SENT ${label}: ${signature} (steps ${steps.join(' > ')})`);
    return signature;
  } catch (e) {
    failures += 1;
    const f = e instanceof ActionFailure ? e : null;
    console.log(`FAILED ${label}: ${f !== null ? f.sentence : String(e)} (signature ${f?.signature ?? 'none'}; steps ${steps.join(' > ')})`);
    return null;
  }
}

/** Reads the market account and the position accounts straight from the chain, without the page's loader. */
async function chainMarket(mint: string): Promise<{ lamports: bigint; market: gm.Market | null; positions: gm.Position[]; positionLamports: Map<string, bigint> }> {
  const address = gm.marketAddress('devnet', mint);
  const info = await rpc.read((c) => c.getAccountInfo(address, 'confirmed'));
  await pause(500);
  const rows = await rpc.read((c) =>
    c.getProgramAccounts(gm.graduationMarketsProgramId('devnet'), {
      commitment: 'confirmed',
      filters: [{ dataSize: gm.POSITION_SIZE }, { memcmp: { offset: gm.POSITION_OFFSETS.market, bytes: address.toBase58() } }],
    }),
  );
  const positionLamports = new Map<string, bigint>();
  const positions = rows.map((r) => {
    const p = gm.decodePosition(new Uint8Array(r.account.data));
    positionLamports.set(p.owner.toBase58(), BigInt(r.account.lamports));
    return p;
  });
  return { lamports: info === null ? 0n : BigInt(info.lamports), market: info === null ? null : gm.decodeMarket(new Uint8Array(info.data)), positions, positionLamports };
}

/** Waits until the page's loader sees `ready` (the public RPC can lag behind a confirmation). */
async function loadUntil(wallet: string | null, mint: string, ready: (coin: Coin | undefined, loaded: Loaded) => boolean): Promise<Loaded> {
  for (let attempt = 0; attempt < 15; attempt++) {
    const loaded = await loadFor(wallet, mint);
    if (ready(loaded.snapshot.coins.find((c) => c.mint === mint), loaded)) return loaded;
    await pause(2_000);
  }
  throw new Error('the page never saw the new state');
}

function panelInput(loaded: Loaded, coin: Coin, wallet: string | null): PanelInput {
  const funds = loaded.funds;
  return {
    coin,
    config: loaded.snapshot.config,
    now: nowOf(loaded),
    rent: loaded.snapshot.rent,
    wallet: wallet === null ? null : { address: wallet, balance: funds !== null && funds.address === wallet ? funds.balance : null },
  };
}

/** Independent arithmetic of "if betting closed now": stake + floor(stake x other / (own + stake)). */
function independentReturn(market: gm.Market | null, side: gm.Side, amount: bigint): bigint {
  const own = (market === null ? 0n : side === gm.SIDE_YES ? market.yesPool : market.noPool) + amount;
  const other = market === null ? 0n : side === gm.SIDE_YES ? market.noPool : market.yesPool;
  return amount + (amount * other) / own;
}

async function stepRead(mint: string, wallets: readonly string[]): Promise<void> {
  console.log(`\nREAD BACK ${mint}`);
  const chain = await chainMarket(mint);
  for (const name of [null, ...wallets]) {
    const address = name === null ? null : BETTORS[name] ?? null;
    const loaded = await loadFor(address, mint);
    const coin = coinOf(loaded, mint);
    const input = panelInput(loaded, coin, address);
    const panel = buildPanel(input);
    console.log(` as ${name ?? 'a visitor without wallet'}: "${coinTitle(coin)}" ${marketLabel(coin, loaded.snapshot.config, input.now).text}; ${panel.statusLine} ${panel.moneyLine ?? ''}`);
    if (name === null) {
      compare('Believers pool', panel.yes.pool, chain.market?.yesPool ?? 0n);
      compare('Doubters pool', panel.no.pool, chain.market?.noPool ?? 0n);
      const held = chain.market === null ? 0n : chain.market.yesPool + chain.market.noPool - chain.market.paidOut + gm.MARKET_RESERVE;
      compare('market account holds pools - paid out + 0.0016704 SOL reserve', held, chain.lamports);
      compare('wallets on Believers', panel.yes.wallets, chain.positions.filter((p) => p.yesAmount > 0n).length);
      compare('wallets on Doubters', panel.no.wallets, chain.positions.filter((p) => p.noAmount > 0n).length);
      if (chain.market !== null) compare('state', coin.market?.state ?? null, chain.market.state);
    }
    for (const side of [gm.SIDE_YES, gm.SIDE_NO] as const) {
      const sideModel = side === gm.SIDE_YES ? panel.yes : panel.no;
      const stake = address === null ? 0n : (chain.positions.find((p) => p.owner.toBase58() === address)?.[side === gm.SIDE_YES ? 'yesAmount' : 'noAmount'] ?? 0n);
      const pool = chain.market === null ? 0n : side === gm.SIDE_YES ? chain.market.yesPool : chain.market.noPool;
      const sideRoom = gm.SIDE_CAP - pool;
      const walletRoom = gm.WALLET_SIDE_CAP - stake;
      const room = sideRoom < walletRoom ? sideRoom : walletRoom;
      if (panel.phase === 'open') compare(`room left on ${sideModel.name} for this wallet`, sideModel.room, room >= gm.MIN_BET ? room : 0n);
      if (panel.phase === 'open') {
        const q = quoteBet(input, side, 50_000_000n);
        const independent = independentReturn(chain.market, side, 50_000_000n);
        if (q.returns !== null) compare(`"if betting closed now" for 0.05 on ${sideModel.name}`, q.returns, independent);
        console.log(`        line: ${q.line ?? q.problem}`);
        if (q.costs !== null) console.log(`        costs: ${costLines(q.costs).join(' ')} Total ${exact(q.costs.total)}`);
      }
    }
    if (address !== null) {
      const row = positionOf(coin, address);
      const chainPos = chain.positions.find((p) => p.owner.toBase58() === address) ?? null;
      compare('position on Believers', row?.position.yesAmount ?? null, chainPos?.yesAmount ?? null);
      compare('position on Doubters', row?.position.noAmount ?? null, chainPos?.noAmount ?? null);
      compare('position deposit', row?.lamports ?? null, chain.positionLamports.get(address) ?? null);
      if (panel.position !== null) console.log(`        your bet: ${panel.position.lines.join(' ')}`);
      if (panel.claim !== null) console.log(`        claim: ${panel.claim.line} [${panel.claim.button}]`);
      const balance = await rpc.read((c) => c.getBalance(new PublicKey(address), 'confirmed'));
      compare('wallet balance read with the coin', loaded.funds?.balance ?? null, BigInt(balance));
    }
  }
}

async function stepLaunch(name: string, symbol: string): Promise<string | null> {
  const { address } = keyWallet('bettor-1');
  const before = await loadFor(address, null);
  const check = checkLaunch({ name, symbol, link: '' }, before.snapshot.rent, before.funds?.balance ?? null);
  console.log(`\nLAUNCH "${check.name}" ($${check.symbol}) by bettor-1: page says "${check.costLine}" problem: ${check.problem}`);
  if (!check.ok) return null;
  const mint = Keypair.generate();
  const mintAddress = mint.publicKey.toBase58();
  console.log(`  new coin address: ${mintAddress}`);
  const signature = await act(`launch ${check.name}`, 'bettor-1', (recent) => buildLaunchAction(address, mintAddress, check.name, check.symbol, check.uri, recent), [mint]);
  if (signature === null) return SEND ? null : mintAddress;
  const tx = await transactionOf(signature);
  compare('what left the wallet (deposits + 2 signatures)', check.total, payerSpent(tx));
  const after = await loadUntil(null, mintAddress, (c) => c !== undefined && c.name !== null);
  const coin = coinOf(after, mintAddress);
  compare('name read back', coin.name, check.name);
  compare('symbol read back', coin.symbol, check.symbol);
  compare('creator', coin.creator, address);
  compare('label in the list', marketLabel(coin, after.snapshot.config, nowOf(after)).text, 'Open, no bets yet');
  return mintAddress;
}

async function stepBuy(mint: string, text: string): Promise<void> {
  const { address } = keyWallet('bettor-1');
  const loaded = await loadFor(address, mint);
  const coin = coinOf(loaded, mint);
  const funds = loaded.funds;
  if (funds === null) throw new Error('no funds read');
  const quote = quoteBuyText(coin, loaded.snapshot.config, nowOf(loaded), loaded.snapshot.rent, { address, balance: funds.balance, tokenBalance: funds.tokenBalance }, text);
  console.log(`\nBUY ${coinTitle(coin)} for ${text} SOL by bettor-1: ${quote.lines.join(' ')} ${quote.problem ?? ''}`);
  if (!quote.ok || quote.solIn === null || quote.minTokensOut === null || quote.tokensOut === null) return;
  const { solIn, minTokensOut, tokensOut } = quote;
  const q = gm.quoteBuy(gm.reservesOf(coin.curve), solIn, loaded.snapshot.config.feeBps);
  const deposit = funds.tokenBalance === null ? tokenAccountDeposit(loaded.snapshot.rent) : 0n;
  const signature = await act(`buy for ${text} SOL`, 'bettor-1', (recent) => buildBuyAction(address, mint, solIn, minTokensOut, recent));
  if (signature === null) return;
  const tx = await transactionOf(signature);
  compare('SOL that left the wallet (price + fee + token account + network fee)', gm.totalCost(q) + deposit + networkFee(1), payerSpent(tx));
  compare('tokens received', tokensOut, tokenChange(tx, address, mint));
}

async function stepSell(mint: string, fraction: bigint): Promise<void> {
  const { address } = keyWallet('bettor-1');
  const loaded = await loadFor(address, mint);
  const coin = coinOf(loaded, mint);
  const funds = loaded.funds;
  if (funds === null || funds.tokenBalance === null) throw new Error('bettor-1 holds no tokens of this coin');
  const amount = (funds.tokenBalance * fraction) / 100n;
  const text = tokensExact(amount);
  const quote = quoteSellText(coin, loaded.snapshot.config, nowOf(loaded), { address, balance: funds.balance, tokenBalance: funds.tokenBalance }, text);
  console.log(`\nSELL ${text} tokens (${fraction}% of ${tokens(funds.tokenBalance)}) by bettor-1: ${quote.lines.join(' ')} ${quote.problem ?? ''}`);
  if (!quote.ok || quote.tokensIn === null || quote.minSolOut === null || quote.solToSeller === null) return;
  const { tokensIn, minSolOut, solToSeller } = quote;
  const signature = await act(`sell ${text} tokens`, 'bettor-1', (recent) => buildSellAction(address, mint, tokensIn, minSolOut, recent));
  if (signature === null) return;
  const tx = await transactionOf(signature);
  compare('SOL received, network fee taken off', solToSeller - networkFee(1), -payerSpent(tx));
  compare('tokens sold', -tokensIn, tokenChange(tx, address, mint));
}

async function stepBet(mint: string, walletName: string, side: gm.Side, text: string): Promise<void> {
  const { address } = keyWallet(walletName);
  const loaded = await loadFor(address, mint);
  const coin = coinOf(loaded, mint);
  const input = panelInput(loaded, coin, address);
  const quote = quoteBetText(input, side, text);
  console.log(`\nBET ${text} on ${side === gm.SIDE_YES ? 'Believers' : 'Doubters'} of ${coinTitle(coin)} by ${walletName}: ${quote.line ?? ''} ${quote.costs === null ? '' : costLines(quote.costs).join(' ')} ${quote.problem ?? ''}`);
  if (!quote.allowed || quote.amount === null || quote.costs === null) return;
  const amount = quote.amount;
  const signature = await act(`bet ${text}`, walletName, (recent) => buildBetAction({ wallet: address, mint, side, amount }, recent));
  if (signature === null) return;
  const tx = await transactionOf(signature);
  compare(`"Leaves your wallet now" (${exact(quote.costs.total)})`, quote.costs.total, payerSpent(tx));
}

async function stepClaim(mint: string, walletName: string): Promise<void> {
  const { address } = keyWallet(walletName);
  const loaded = await loadFor(address, mint);
  const coin = coinOf(loaded, mint);
  const panel = buildPanel(panelInput(loaded, coin, address));
  console.log(`\nCLAIM on ${coinTitle(coin)} by ${walletName}: ${panel.claim === null ? 'the page offers no claim' : `${panel.claim.line} [${panel.claim.button}]`}`);
  if (panel.claim === null) return;
  const claim = panel.claim;
  const signature = await act(claim.button, walletName, (recent) => buildClaimAction(address, mint, recent));
  if (signature === null) return;
  const tx = await transactionOf(signature);
  compare('SOL received by the wallet (claim total minus the network fee)', claim.total - networkFee(1), -payerSpent(tx));
  const after = await loadUntil(address, mint, (c) => c !== undefined && positionOf(c, address) === null);
  const again = buildPanel(panelInput(after, coinOf(after, mint), address));
  console.log(`  after: claim offered: ${again.claim !== null}; ${again.claimsLine}`);
}

async function stepUpdate(payerName: string): Promise<void> {
  const { address } = keyWallet(payerName);
  const loaded = await loadFor(null, null);
  const now = nowOf(loaded);
  let found = 0;
  for (const coin of loaded.snapshot.coins) {
    const panel = buildPanel({ coin, config: loaded.snapshot.config, now, rent: loaded.snapshot.rent, wallet: null });
    if (panel.update === null) continue;
    found += 1;
    const update = panel.update;
    const expected = update.kind === 'settle' ? gm.settleOutcome({ market: coin.market, curve: coin.curve, config: loaded.snapshot.config, now }) : null;
    console.log(`\nUPDATE MARKET of ${coinTitle(coin)} (${update.kind}): page says "${update.line}"`);
    const signature = await act(`update market of ${coinTitle(coin)}`, payerName, (recent) => buildUpdateAction(address, coin.mint, update.kind, recent));
    if (signature === null) continue;
    const tx = await transactionOf(signature);
    compare('cost: the network fee only', networkFee(1), payerSpent(tx));
    const chain = await chainMarket(coin.mint);
    if (expected !== null && expected.accepted) compare('state recorded', expected.state, chain.market?.state ?? null);
    else console.log(`  marks now: half sold ${chain.market?.halfSoldSeen}, halt ${chain.market?.haltSeen}`);
  }
  if (found === 0) console.log('\nUPDATE MARKET: the page offers it on no market right now.');
}

async function main(): Promise<void> {
  await rpc.ensureDevnet();
  console.log(`devnet confirmed through ${rpc.url}. ${SEND ? 'SENDING.' : 'DRY RUN: nothing is sent.'}`);
  const step = option('step') ?? 'read';
  const mint = option('mint');
  const need = (): string => {
    if (mint === null) throw new Error('--mint <address> is needed for this step');
    return mint;
  };
  switch (step) {
    case 'launch': {
      await stepLaunch(option('name') ?? 'Page test coin', option('symbol') ?? 'TEST');
      break;
    }
    case 'buy':
      await stepBuy(need(), option('amount') ?? '0.1');
      break;
    case 'sell':
      await stepSell(need(), BigInt(option('percent') ?? '50'));
      break;
    case 'bet': {
      const side = option('side') === 'no' ? gm.SIDE_NO : gm.SIDE_YES;
      await stepBet(need(), option('wallet') ?? 'bettor-1', side, option('amount') ?? '0.05');
      break;
    }
    case 'claim':
      await stepClaim(need(), option('wallet') ?? 'bettor-4');
      break;
    case 'update':
      await stepUpdate(option('wallet') ?? 'bettor-3');
      break;
    case 'read':
      await stepRead(need(), (option('wallets') ?? '').split(',').filter((w) => w !== ''));
      break;
    default:
      throw new Error(`unknown step ${step}`);
  }
  console.log(failures === 0 ? '\nRESULT: every comparison was the same.' : `\nRESULT: ${failures} difference(s) or failure(s).`);
}

main().catch((e: unknown) => {
  console.log(`STOPPED: ${e instanceof Error ? e.message : String(e)}`);
  process.exitCode = 1;
});
