// Buying and selling on the launchpad's curve, and launching a coin: what is allowed, the
// quote, the limits and the costs. Pure. The arithmetic is gradmarket's port of the
// launchpad's curve.

import * as gm from '../../../client/gradmarket.ts';
import { parseTokenAmount, readTypedAmount, shortAddress, sol, tokens, tokensAbout, tokensExact } from './format.ts';
import { canAfford, launchDeposits, networkFee, tokenAccountDeposit } from './rent.ts';
import type { RentPrice } from './rent.ts';
import type { Coin } from './snapshot.ts';

export interface TradeWallet {
  readonly address: string;
  /** The wallet's SOL, in lamports; null while it has not been read yet. */
  readonly balance: bigint | null;
  /** The wallet's tokens of this coin in base units; null when it has no token account yet. */
  readonly tokenBalance: bigint | null;
}

export interface TradeState {
  readonly canBuy: boolean;
  readonly canSell: boolean;
  /** Why trading on the curve is closed, or where the coin trades now. */
  readonly note: string | null;
}

/** Whether the curve takes purchases and sales now (the launchpad's INTEGRATION.md 3). */
export function tradeState(coin: Coin, config: gm.LaunchpadConfig, now: bigint): TradeState {
  const curve = coin.curve;
  if (curve.migrated) {
    return { canBuy: false, canSell: false, note: `This coin has graduated. It now trades on Raydium (pool ${shortAddress(curve.pool.toBase58())}), not on this page.` };
  }
  if (gm.isLaunchpadPaused(config, now)) {
    return { canBuy: false, canSell: false, note: 'Trading on the launchpad is paused right now.' };
  }
  if (curve.complete) {
    const reopened = now >= curve.completedAt + gm.REOPEN_DELAY_SECONDS;
    return {
      canBuy: false,
      canSell: reopened,
      note: reopened
        ? 'The curve sold out more than 7 days ago and has not moved to Raydium, so it takes sales again.'
        : 'The curve is sold out. Its SOL and tokens move to Raydium next; then the coin trades there.',
    };
  }
  return { canBuy: true, canSell: true, note: null };
}

function curveProblem(e: unknown): string {
  if (e instanceof gm.CurveError) {
    switch (e.kind) {
      case 'ZeroAmount':
        return 'Enter an amount above zero.';
      case 'AmountTooSmall':
        return 'That amount is too small to trade.';
      case 'CurveComplete':
        return 'The curve is sold out.';
      case 'InsufficientReserves':
        return 'The curve cannot pay for a sale that large.';
      case 'Overflow':
        return 'That number is too large.';
      default:
        return 'The curve is in a state this page does not understand. Nothing was built.';
    }
  }
  return e instanceof Error ? e.message : 'That amount cannot be read.';
}

/** One row of a quote in the trade box: what it is, and the exact amount with its unit. */
export interface QuoteFact {
  readonly label: string;
  readonly value: string;
}

export interface BuyQuoteModel {
  readonly ok: boolean;
  readonly problem: string | null;
  /**
   * The budget sent to the launchpad, fee included: the typed amount. When the purchase buys
   * the rest of the curve it is at most the price of the rest plus 0.01 SOL, whatever was typed.
   */
  readonly solIn: bigint | null;
  readonly tokensOut: bigint | null;
  /** The slippage limit sent with the purchase. */
  readonly minTokensOut: bigint | null;
  /** True when this purchase buys everything that is left. */
  readonly completes: boolean;
  /** The quote as sentences. */
  readonly lines: readonly string[];
  /** What the purchase itself takes, fee included: the typed amount, or less when it buys the rest. */
  readonly pays: bigint | null;
  /**
   * The most that the purchase can take beyond `pays` if the curve moves before it lands:
   * `solIn - pays`. Zero for a purchase that does not buy the rest.
   */
  readonly margin: bigint | null;
  /** The tokens for the large "You get about" line, rounded down. */
  readonly about: string | null;
  /** The quote as rows: the same amounts as `lines`. */
  readonly facts: readonly QuoteFact[];
  /** Everything that leaves the wallet: purchase, deposit, network fee. Null while no wallet is known. */
  readonly total: bigint | null;
  /** Said when this purchase buys everything that is left. */
  readonly notice: string | null;
}

const BUYS_THE_REST = 'This purchase buys everything that is left: the curve sells out and the coin graduates.';

export function quoteBuyText(
  coin: Coin,
  config: gm.LaunchpadConfig,
  now: bigint,
  rent: RentPrice,
  wallet: TradeWallet | null,
  text: string,
  slippageBps: number = gm.DEFAULT_SLIPPAGE_BPS,
): BuyQuoteModel {
  const fail = (problem: string): BuyQuoteModel => ({
    ok: false, problem, solIn: null, tokensOut: null, minTokensOut: null, completes: false, lines: [],
    pays: null, margin: null, about: null, facts: [], total: null, notice: null,
  });
  const state = tradeState(coin, config, now);
  if (!state.canBuy) return fail(state.note ?? 'The curve takes no purchases now.');
  const typed = readTypedAmount(text);
  if (typed.unclear !== null) return fail(typed.unclear);
  let typedSol: bigint;
  let solIn: bigint;
  let quote: gm.BuyQuote;
  try {
    typedSol = gm.parseSolAmount(typed.text);
    solIn = typedSol;
    const reserves = gm.reservesOf(coin.curve);
    quote = gm.quoteBuy(reserves, solIn, config.feeBps);
    if (quote.completes) {
      // The launchpad may take the whole budget if somebody sells into the curve first. So
      // the budget that is sent is never more than the price of the rest plus 0.01 SOL, and
      // every number below is the quote of exactly that budget.
      const rest = gm.quoteBuyRest(reserves, config.feeBps);
      if (rest.budget < solIn) {
        solIn = rest.budget;
        quote = gm.quoteBuy(reserves, solIn, config.feeBps);
      }
    }
  } catch (e) {
    return fail(e instanceof gm.CurveError ? curveProblem(e) : 'Enter an amount of SOL like 0.1.');
  }
  if (quote.completes && gm.graduationsOnHold(config, now)) {
    return fail('Graduations are on hold for the moment, so nobody can buy the last tokens. Buy a little less.');
  }
  const pays = gm.totalCost(quote);
  const margin = solIn - pays;
  const minTokensOut = gm.minOut(quote.tokensOut, slippageBps);
  if (minTokensOut === 0n) return fail('That amount is too small to trade.');
  const deposit = wallet !== null && wallet.tokenBalance === null ? tokenAccountDeposit(rent) : 0n;
  // A sale that lands first makes the rest larger: the budget then buys more tokens than
  // shown, but no longer all of them, and the whole budget is spent.
  const notice = !quote.completes
    ? null
    : margin > 0n
      ? `${BUYS_THE_REST} If someone sells first, it can cost up to ${sol(margin)} SOL more and may not buy the last tokens.`
      : `${BUYS_THE_REST} If someone sells first, it may not buy the last tokens.`;
  const lines = [
    `You pay ${sol(pays)} SOL. That includes the launchpad's fee of ${sol(quote.fee)} SOL.`,
    `You get about ${tokens(quote.tokensOut)} tokens, and never fewer than ${tokens(minTokensOut)} (${slippageBps / 100}% limit).`,
  ];
  if (notice !== null) lines.push(notice);
  if (deposit > 0n) lines.push(`First purchase of this coin: ${sol(deposit)} SOL deposit for your token account.`);
  lines.push(`Network fee: ${sol(networkFee(1))} SOL.`);

  // The same amounts as rows. "You pay" is a row of its own only when it differs from the typed amount.
  const facts: QuoteFact[] = [];
  if (pays !== typedSol) facts.push({ label: 'You pay, fee included', value: `${sol(pays)} SOL` });
  // Rounded down to whole tokens from 1,000 up: "at least" stays true, and the row stays short.
  facts.push({ label: `At least (${slippageBps / 100}% limit)`, value: `${tokensAbout(minTokensOut)} tokens` });
  facts.push({ label: 'Launchpad fee, included', value: `${sol(quote.fee)} SOL` });
  if (deposit > 0n) facts.push({ label: 'Token account deposit', value: `${sol(deposit)} SOL` });
  facts.push({ label: 'Network fee', value: `${sol(networkFee(1))} SOL` });
  const leaves = pays + deposit + networkFee(1);
  const shown = {
    solIn, tokensOut: quote.tokensOut, minTokensOut, completes: quote.completes, lines,
    pays, margin, about: tokensAbout(quote.tokensOut), facts, total: wallet === null ? null : leaves,
    notice,
  };

  if (wallet !== null && wallet.balance !== null) {
    const afford = canAfford(rent, wallet.balance, leaves);
    if (!afford.ok) {
      const problem = afford.reason === 'not_enough'
        ? `This wallet has ${sol(wallet.balance)} SOL. That is not enough for this purchase. Get free devnet SOL from the faucet.`
        : 'This purchase would leave a few crumbs of SOL in the wallet, and the network refuses that. Buy a little less.';
      return { ok: false, problem, ...shown };
    }
  }
  return { ok: true, problem: null, ...shown };
}

export interface SellQuoteModel {
  readonly ok: boolean;
  readonly problem: string | null;
  readonly tokensIn: bigint | null;
  readonly solToSeller: bigint | null;
  /** The slippage limit sent with the sale. */
  readonly minSolOut: bigint | null;
  /** The quote as sentences. */
  readonly lines: readonly string[];
  /** The SOL for the large "You get about" line, rounded down to 6 decimals. */
  readonly about: string | null;
  /** The quote as rows: the same amounts as `lines`. */
  readonly facts: readonly QuoteFact[];
}

export function quoteSellText(
  coin: Coin,
  config: gm.LaunchpadConfig,
  now: bigint,
  wallet: TradeWallet | null,
  text: string,
  slippageBps: number = gm.DEFAULT_SLIPPAGE_BPS,
): SellQuoteModel {
  const fail = (problem: string): SellQuoteModel => ({ ok: false, problem, tokensIn: null, solToSeller: null, minSolOut: null, lines: [], about: null, facts: [] });
  const state = tradeState(coin, config, now);
  if (!state.canSell) return fail(state.note ?? 'The curve takes no sales now.');
  const typed = readTypedAmount(text);
  if (typed.unclear !== null) return fail(typed.unclear);
  let tokensIn: bigint;
  try {
    tokensIn = parseTokenAmount(typed.text);
  } catch (e) {
    return fail(e instanceof Error ? `${e.message.charAt(0).toUpperCase()}${e.message.slice(1)}.` : 'Enter a number of tokens.');
  }
  let quote: gm.SellQuote;
  try {
    quote = gm.quoteSell(gm.reservesOf(coin.curve), tokensIn, config.feeBps);
  } catch (e) {
    return fail(curveProblem(e));
  }
  const minSolOut = gm.minOut(quote.solToSeller, slippageBps);
  if (minSolOut === 0n) return fail('That amount is too small to trade.');
  const lines = [
    `You get about ${sol(quote.solToSeller)} SOL, and never less than ${sol(minSolOut)} (${slippageBps / 100}% limit).`,
    `The launchpad's fee of ${sol(quote.fee)} SOL is already taken off. Network fee: ${sol(networkFee(1))} SOL.`,
  ];
  const facts: QuoteFact[] = [
    { label: `At least (${slippageBps / 100}% limit)`, value: `${sol(minSolOut)} SOL` },
    { label: 'Launchpad fee, taken off', value: `${sol(quote.fee)} SOL` },
    { label: 'Network fee', value: `${sol(networkFee(1))} SOL` },
  ];
  const shown = { tokensIn, solToSeller: quote.solToSeller, minSolOut, lines, about: sol(quote.solToSeller, 6), facts };
  if (wallet !== null) {
    const held = wallet.tokenBalance ?? 0n;
    if (tokensIn > held) return { ok: false, problem: `This wallet holds ${tokens(held)} tokens of this coin.`, ...shown };
    if (wallet.balance !== null && wallet.balance < networkFee(1)) {
      return { ok: false, problem: 'This wallet has no SOL for the network fee. Get free devnet SOL from the faucet.', ...shown };
    }
  }
  return { ok: true, problem: null, ...shown };
}

/**
 * The text a quick "25%", "50%" or "All" button puts into the sell box. "All" is the exact
 * holding. A share of 1,000 tokens or more is rounded down to whole tokens, so that the box
 * shows a short number; a smaller share stays exact. A share of nothing (a holding of a few
 * millionths of a token) gives '': there is no such button.
 */
export function sellShareText(held: bigint, percent: number): string {
  if (held <= 0n || !Number.isInteger(percent) || percent <= 0) return '';
  if (percent >= 100) return tokensExact(held);
  const share = (held * BigInt(percent)) / 100n;
  if (share === 0n) return '';
  const oneToken = 10n ** BigInt(gm.TOKEN_DECIMALS);
  return tokensExact(share >= 1_000n * oneToken ? (share / oneToken) * oneToken : share);
}

// ---------------------------------------------------------------------------------------
// Launching a coin
// ---------------------------------------------------------------------------------------

export interface LaunchForm {
  readonly name: string;
  readonly symbol: string;
  readonly link: string;
}

export interface LaunchCheck {
  readonly ok: boolean;
  /** The first thing to fix, as a sentence; null when the form is fine. */
  readonly problem: string | null;
  /** The texts as they will be written to the chain. */
  readonly name: string;
  readonly symbol: string;
  readonly uri: string;
  /** Deposits of the new accounts and Metaplex's fixed amount. */
  readonly deposits: bigint;
  readonly networkFee: bigint;
  readonly total: bigint;
  readonly costLine: string;
}

const encoder = new TextEncoder();

function wellFormed(text: string): boolean {
  try {
    encodeURIComponent(text);
    return true;
  } catch {
    return false;
  }
}

export function checkLaunch(form: LaunchForm, rent: RentPrice, balance: bigint | null): LaunchCheck {
  const name = form.name.trim();
  const symbol = form.symbol.trim();
  const uri = form.link.trim();
  const deposits = launchDeposits(rent);
  const fee = networkFee(2);
  const total = deposits + fee;
  const costLine = `Launching costs ${sol(total)} SOL: deposits for the coin's accounts and the network fee. None of it buys tokens.`;
  const result = (problem: string | null): LaunchCheck => ({ ok: problem === null, problem, name, symbol, uri, deposits, networkFee: fee, total, costLine });
  if (!wellFormed(name) || !wellFormed(symbol) || !wellFormed(uri)) return result('The text has a broken character (half of an emoji). Type it again.');
  if (name === '') return result('Give the coin a name.');
  if (encoder.encode(name).length > gm.MAX_NAME_BYTES) return result('The name is too long: 32 bytes at most (an emoji counts as 4).');
  if (symbol === '') return result('Give the coin a symbol, like DUM.');
  if (encoder.encode(symbol).length > gm.MAX_SYMBOL_BYTES) return result('The symbol is too long: 10 bytes at most.');
  if (uri !== '') {
    if (!/^https:\/\/\S+$/.test(uri)) return result('The link must start with https:// and have no spaces. You can leave it empty.');
    if (encoder.encode(uri).length > gm.MAX_URI_BYTES) return result('The link is too long: 200 bytes at most.');
  }
  if (balance !== null) {
    const afford = canAfford(rent, balance, total);
    if (!afford.ok) {
      return result(afford.reason === 'not_enough'
        ? `This wallet has ${sol(balance)} SOL. A launch needs ${sol(total)} SOL. Get free devnet SOL from the faucet.`
        : 'A launch would leave a few crumbs of SOL in the wallet, and the network refuses that. Add a little devnet SOL.');
    }
  }
  return result(null);
}
