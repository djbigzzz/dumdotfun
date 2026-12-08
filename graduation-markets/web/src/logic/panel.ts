// Everything the "Believers vs Doubters" panel shows and allows, decided from the accounts
// and the clock. Pure: no network, no React. Every rule and every amount comes from
// gradmarket.ts; this file only chooses the words.
//
// Believers are the YES side (the curve sells out in time), Doubters the NO side.

import * as gm from '../../../client/gradmarket.ts';
import { curveProgressBps, duration, percent, readTypedAmount, sol, solRough, utcMoment, wallets as walletsText } from './format.ts';
import { canAfford, marketCreationCost, networkFee, positionDeposit } from './rent.ts';
import type { RentPrice } from './rent.ts';
import { positionOf } from './snapshot.ts';
import type { Coin } from './snapshot.ts';

export const BELIEVERS = 'Believers';
export const DOUBTERS = 'Doubters';

/** Said while a connected wallet's SOL has not been read yet: nothing is signed meanwhile. */
export const WALLET_NOT_READ = "Reading your wallet's balance. One moment.";

/**
 * A coin's limit in the page's words: "7 days", or "24 hours" for a coin launched before
 * the change of 8 December 2026 (such a coin keeps the limit it was launched with). The
 * number comes from gradmarket.ts, which mirrors the program.
 */
export function limitWords(createdAt: bigint): string {
  const seconds = gm.outcomeSeconds(createdAt);
  const days = seconds / 86_400n;
  return seconds % 86_400n === 0n && days > 1n ? `${days} days` : `${seconds / 3_600n} hours`;
}

/** The exact rule of the bet on a coin launched at `createdAt` (DESIGN.md 4.2). */
export function ruleText(createdAt: bigint): string {
  return `Believers win if the curve sells out within ${limitWords(createdAt)} of launch.`;
}

/**
 * The line the page adds under its "7 days" for as long as a coin with the old limit can
 * still be waiting for its result: until the 24 hours and the 60 seconds of the last such
 * coin are over (9 December 2026, 17:00:59 UTC). After that there is nothing to add: null.
 */
export function oldLimitNote(now: bigint): string | null {
  const lastOldResult = gm.OLD_LIMIT_BEFORE - 1n + gm.OLD_OUTCOME_SECONDS + gm.SETTLE_GRACE_SECONDS;
  return now > lastOldResult ? null : `Coins launched before ${utcMoment(gm.OLD_LIMIT_BEFORE)} have 24 hours.`;
}

/**
 * Said in the bet ticket: the stake stays in the market until the result, and how long the
 * curve still has. `resultIn` is the time left of the coin's limit (the panel's own number);
 * null or zero means there is nothing to say. No promise of a latest moment: the result is
 * written once somebody sends "Update market", and a stake leaves the market at its claim.
 */
export function lockLine(resultIn: bigint | null): string | null {
  return resultIn === null || resultIn <= 0n ? null : `Your stake stays in the market until the result: the curve has ${duration(resultIn)} left to sell out.`;
}

export function sideName(side: number): string {
  return side === gm.SIDE_YES ? BELIEVERS : DOUBTERS;
}

export interface PanelWallet {
  readonly address: string;
  /** The wallet's SOL, in lamports; null while it has not been read yet. */
  readonly balance: bigint | null;
}

export interface PanelInput {
  readonly coin: Coin;
  readonly config: gm.LaunchpadConfig;
  /** The cluster's clock now, in seconds. */
  readonly now: bigint;
  readonly rent: RentPrice;
  /** The connected wallet, or null. */
  readonly wallet: PanelWallet | null;
}

export function viewOf(coin: Coin, config: gm.LaunchpadConfig, now: bigint): gm.MarketView {
  return { market: coin.market, curve: coin.curve, config, now };
}

// ---------------------------------------------------------------------------------------
// The market's state in one word, for the list of launches
// ---------------------------------------------------------------------------------------

export type MarketLabelKind = 'open' | 'closed' | 'believers' | 'doubters' | 'refunded' | 'none';

export interface MarketLabel {
  readonly kind: MarketLabelKind;
  readonly text: string;
}

export function marketLabel(coin: Coin, config: gm.LaunchpadConfig, now: bigint): MarketLabel {
  const market = coin.market;
  if (market !== null) {
    if (market.state === gm.STATE_YES_WON) return { kind: 'believers', text: 'Believers won' };
    if (market.state === gm.STATE_NO_WON) return { kind: 'doubters', text: 'Doubters won' };
    if (market.state !== gm.STATE_OPEN) return { kind: 'refunded', text: 'Refunded' };
  }
  const status = gm.bettingStatus(viewOf(coin, config, now));
  if (status.open) return { kind: 'open', text: market === null ? 'Open, no bets yet' : 'Open' };
  return market === null ? { kind: 'none', text: 'Closed, nobody bet' } : { kind: 'closed', text: 'Betting closed' };
}

// ---------------------------------------------------------------------------------------
// The panel
// ---------------------------------------------------------------------------------------

export interface SideModel {
  readonly side: gm.Side;
  readonly name: string;
  /** All stakes on this side, in lamports. */
  readonly pool: bigint;
  /** Wallets with a stake on this side. */
  readonly wallets: number;
  /** The largest bet the caps still allow this wallet (a new wallet when none is connected). */
  readonly room: bigint;
  /** No bet of 0.01 SOL fits on this side any more. */
  readonly full: boolean;
  /** "Believers: room for 0.25 SOL" or "Believers side full". */
  readonly roomText: string;
}

export interface PositionModel {
  readonly yes: bigint;
  readonly no: bigint;
  /** The deposit the position holds; it comes back at the claim. */
  readonly deposit: bigint;
  readonly lines: readonly string[];
}

export interface UpdateModel {
  readonly kind: 'settle' | 'observe';
  /** What the transaction will record, in one line. */
  readonly line: string;
}

export interface ClaimModel {
  readonly kind: 'won' | 'refund' | 'lost';
  /** What the program pays out of the market. */
  readonly payout: bigint;
  /** The position's deposit, returned with it. */
  readonly deposit: bigint;
  readonly total: bigint;
  readonly line: string;
  readonly button: string;
}

export interface PanelModel {
  /** open: bets are taken. waiting: betting closed, no result recorded. settled: result recorded. */
  readonly phase: 'open' | 'waiting' | 'settled';
  readonly label: MarketLabel;
  /** The exact rule of this coin's bet, with this coin's limit ("7 days" or "24 hours"). */
  readonly rule: string;
  /** One sentence on where the market stands. */
  readonly statusLine: string;
  /** Why betting is closed (null while it is open or after the result). */
  readonly closedReason: string | null;
  /** Seconds until betting closes by the clock; null when betting is closed. */
  readonly betsCloseIn: bigint | null;
  /** Seconds until the coin's limit is over; null when the result is already decided. */
  readonly resultIn: bigint | null;
  /** How much of the curve is sold, in basis points. */
  readonly progressBps: number;
  readonly progressText: string;
  readonly yes: SideModel;
  readonly no: SideModel;
  /** The Believers' share of all stakes in basis points; null unless it is shown. */
  readonly yesShareBps: number | null;
  /** "38% of the money is on Believers (3 wallets on Believers, 5 wallets on Doubters)". */
  readonly moneyLine: string | null;
  /** Said while one side is empty. */
  readonly oneSidedLine: string | null;
  /** What it would cost to force a YES, said while betting is open. */
  readonly forceLine: string | null;
  readonly position: PositionModel | null;
  readonly update: UpdateModel | null;
  readonly claim: ClaimModel | null;
  /** After the result: how many wallets have not claimed yet. null before the result. */
  readonly claimsLine: string | null;
}

function sideModel(coin: Coin, position: gm.Position | null, side: gm.Side, bettingOpen: boolean): SideModel {
  const market = coin.market;
  const pool = market === null ? 0n : side === gm.SIDE_YES ? market.yesPool : market.noPool;
  const room = gm.roomLeft(market, position, side);
  const name = sideName(side);
  let roomText: string;
  if (!bettingOpen) roomText = '';
  else if (room.sideFull) roomText = `${name} side full`;
  else if (!room.canBet) roomText = `${name}: your wallet has reached its 0.25 SOL`;
  else roomText = `${name}: room for ${sol(room.room)} SOL`;
  return {
    side,
    name,
    pool,
    wallets: side === gm.SIDE_YES ? coin.yesWallets : coin.noWallets,
    room: room.canBet ? room.room : 0n,
    full: room.sideFull,
    roomText,
  };
}

function closedSentence(reason: gm.BettingClosedReason, view: gm.MarketView): string {
  switch (reason) {
    case 'sold_out':
      return 'The curve has sold out, so betting is closed.';
    case 'time':
      return 'Betting closed 6 hours after launch.';
    case 'half_sold':
      // The mark is one-way: holders may have sold back since.
      return view.curve.realTokenReserves < gm.MIN_TOKENS_LEFT
        ? 'More than half of the curve has been sold, so betting is closed.'
        : 'More than half of the curve was sold at one point. That closed betting for good, even though holders have sold back since.';
    case 'halted':
      return gm.showsHalt(view.config, view.curve.createdAt)
        ? 'The launchpad was paused, or graduations were on hold, while this coin was live, so betting is closed.'
        : 'The launchpad was paused, or graduations were on hold, while this coin was live. That closed betting for good.';
    case 'inconsistent':
      return 'This market does not match its coin. Do not use it.';
    case 'settled':
      return 'The market is settled.';
  }
}

function settledSentence(state: number, limit: string): string {
  switch (state) {
    case gm.STATE_YES_WON:
      return `Believers won: the curve sold out within ${limit} of launch.`;
    case gm.STATE_NO_WON:
      return `Doubters won: the curve did not sell out within ${limit} of launch.`;
    case gm.STATE_CANCELLED_ONE_SIDED:
      return 'Refunded: only one side had bets, so every stake goes back.';
    default:
      return 'Refunded: the launchpad was paused or on hold during this market, so every stake goes back.';
  }
}

function updateModel(view: gm.MarketView, limit: string): UpdateModel | null {
  const settle = gm.settleOutcome(view);
  if (settle.accepted) {
    switch (settle.state) {
      case gm.STATE_YES_WON:
        return { kind: 'settle', line: 'It will record that the curve sold out in time: Believers win.' };
      case gm.STATE_NO_WON:
        return { kind: 'settle', line: `It will record that the ${limit} passed without a sell-out: Doubters win.` };
      case gm.STATE_CANCELLED_ONE_SIDED:
        return { kind: 'settle', line: 'It will record that only one side had bets: every stake goes back.' };
      default:
        return { kind: 'settle', line: 'It will record that the launchpad was paused or on hold: every stake goes back.' };
    }
  }
  const observe = gm.observeOutcome(view);
  if (observe.accepted) {
    const market = view.market;
    const newHalf = observe.halfSoldSeen && !(market !== null && market.halfSoldSeen);
    return {
      kind: 'observe',
      line: newHalf
        ? 'It will record that more than half of the curve was sold. Betting on this coin then stays closed for good.'
        : 'It will record that the launchpad was paused or on hold. Betting on this coin then stays closed for good.',
    };
  }
  return null;
}

function positionModel(market: gm.Market, position: gm.Position, deposit: bigint): PositionModel {
  const yes = position.yesAmount;
  const no = position.noAmount;
  const parts: string[] = [];
  if (yes > 0n) parts.push(`${sol(yes)} SOL on ${BELIEVERS}`);
  if (no > 0n) parts.push(`${sol(no)} SOL on ${DOUBTERS}`);
  const lines: string[] = [parts.length === 0 ? 'You have a position with no stake.' : `You have ${parts.join(' and ')}.`];
  if (market.state === gm.STATE_OPEN) {
    if (market.yesPool === 0n || market.noPool === 0n) {
      lines.push(`If betting closed now, your ${sol(yes + no)} SOL would be returned: one side has no bets.`);
    } else {
      const ifYes = gm.winnerPayout(yes, market.yesPool, market.noPool);
      const ifNo = gm.winnerPayout(no, market.noPool, market.yesPool);
      lines.push(`If betting closed now: ${BELIEVERS} win, you get ${sol(ifYes)} SOL. ${DOUBTERS} win, you get ${sol(ifNo)} SOL.`);
    }
    lines.push(`Your deposit of ${sol(deposit)} SOL comes back when you claim.`);
  }
  return { yes, no, deposit, lines };
}

function claimModel(market: gm.Market, position: gm.Position, deposit: bigint): ClaimModel | null {
  if (market.state === gm.STATE_OPEN) return null;
  const payout = gm.claimAmountOf(market, position);
  const total = payout + deposit;
  const button = `Claim ${sol(total)} SOL`;
  const depositText = `your deposit of ${sol(deposit)} SOL`;
  if (market.state === gm.STATE_CANCELLED_ONE_SIDED || market.state === gm.STATE_CANCELLED_HALTED) {
    return { kind: 'refund', payout, deposit, total, button, line: `Your stake comes back: ${sol(payout)} SOL, plus ${depositText}.` };
  }
  if (payout > 0n) {
    return { kind: 'won', payout, deposit, total, button, line: `You won. The claim pays ${sol(payout)} SOL, plus ${depositText}.` };
  }
  return { kind: 'lost', payout, deposit, total, button, line: `Your side lost. The claim returns ${depositText}.` };
}

/** The SOL in a curve, exactly (a curve sold back to the start can hold a single lamport). */
function inCurve(lamports: bigint): string {
  return sol(lamports);
}

export function buildPanel(input: PanelInput): PanelModel {
  const { coin, config, now } = input;
  const market = coin.market;
  const curve = coin.curve;
  const view = viewOf(coin, config, now);
  const status = gm.bettingStatus(view);
  const times = gm.marketTimes(curve.createdAt);
  const limit = limitWords(curve.createdAt);
  const row = positionOf(coin, input.wallet === null ? null : input.wallet.address);
  const position = row === null ? null : row.position;
  const settled = market !== null && market.state !== gm.STATE_OPEN;
  const phase: PanelModel['phase'] = settled ? 'settled' : status.open ? 'open' : 'waiting';

  const yes = sideModel(coin, position, gm.SIDE_YES, status.open);
  const no = sideModel(coin, position, gm.SIDE_NO, status.open);
  const progressBps = curveProgressBps(curve);
  const soldOutInTime = curve.completedAt !== 0n && curve.completedAt < times.deadline;

  let statusLine: string;
  let closedReason: string | null = null;
  if (settled && market !== null) {
    statusLine = settledSentence(market.state, limit);
  } else if (status.open) {
    statusLine = 'Bets are open.';
  } else {
    closedReason = closedSentence(status.reason, view);
    if (market === null) statusLine = 'Nobody bet on this coin, so there is no market to settle.';
    else if (market.yesPool === 0n || market.noPool === 0n) statusLine = 'Only one side had bets: every stake will be returned.';
    else if (soldOutInTime) statusLine = 'The curve sold out in time. The result can be recorded now.';
    else if (now >= times.settleNoFrom) statusLine = `The ${limit} are over. The result can be recorded now.`;
    else statusLine = 'Waiting for the result.';
  }

  const marked = market !== null && (market.halfSoldSeen || market.haltSeen);
  const share = gm.yesShareBps(market);
  const showShare = share !== null && !marked && !settled;
  const moneyLine = showShare && share !== null
    ? `${percent(share)} of the money is on ${BELIEVERS} (${walletsText(yes.wallets)} on ${BELIEVERS}, ${walletsText(no.wallets)} on ${DOUBTERS}).`
    : null;

  let oneSidedLine: string | null = null;
  if (status.open) {
    if (yes.pool === 0n && no.pool === 0n) {
      oneSidedLine = 'No bets yet. A bet is refunded unless somebody takes the other side before betting closes. If somebody does, even with 0.01 SOL, it is a real bet: you lose your whole stake if your side is wrong.';
    } else if (no.pool === 0n) {
      oneSidedLine = `No ${DOUBTERS} yet. A bet on ${BELIEVERS} is refunded unless a Doubter arrives before betting closes. If one does, even with 0.01 SOL, you lose your whole stake if the coin does not graduate.`;
    } else if (yes.pool === 0n) {
      oneSidedLine = `No ${BELIEVERS} yet. A bet on ${DOUBTERS} is refunded unless a Believer arrives before betting closes. If one does, even with 0.01 SOL, you lose your whole stake if the coin graduates.`;
    }
  }

  let forceLine: string | null = null;
  if (status.open) {
    const loss = gm.exitLoss(gm.reservesOf(curve)).loss;
    forceLine = `Buying the whole curve just to win this bet would lose about ${solRough(loss)} SOL. This market can hold 2 SOL at most.`;
  }

  return {
    phase,
    label: marketLabel(coin, config, now),
    rule: ruleText(curve.createdAt),
    statusLine,
    closedReason: settled ? null : closedReason,
    betsCloseIn: status.open ? times.bettingClosesAt - now : null,
    resultIn: settled || soldOutInTime ? null : times.deadline > now ? times.deadline - now : 0n,
    progressBps,
    progressText: curve.complete ? 'The curve is sold out.' : `${percent(progressBps)} of the curve is sold. ${inCurve(curve.realSolReserves)} SOL is in the curve.`,
    yes,
    no,
    yesShareBps: showShare && share !== null ? Number(share) : null,
    moneyLine,
    oneSidedLine,
    forceLine,
    position: market !== null && row !== null ? positionModel(market, row.position, row.lamports) : null,
    update: updateModel(view, limit),
    claim: market !== null && row !== null ? claimModel(market, row.position, row.lamports) : null,
    claimsLine: !settled ? null : coin.positions.length === 0 ? 'Every bet on this market has been claimed.' : `${walletsText(coin.positions.length)} still to claim.`,
  };
}

// ---------------------------------------------------------------------------------------
// One bet: is it allowed, what would it return, what does it cost
// ---------------------------------------------------------------------------------------

export interface BetCosts {
  /** The network's fee for the one signature. */
  readonly networkFee: bigint;
  /** The deposit of a new position (0 when the wallet already has one). It comes back at the claim. */
  readonly positionDeposit: bigint;
  /** The market account, paid by the first bet on a token (0 otherwise). It does not come back. */
  readonly marketCost: bigint;
  /** Everything that leaves the wallet: the stake and the three costs. */
  readonly total: bigint;
}

export interface BetQuote {
  readonly side: gm.Side;
  /** The stake in lamports; null when the text is not an amount. */
  readonly amount: bigint | null;
  /** The program and the wallet's balance would accept this bet now. */
  readonly allowed: boolean;
  /** Why not, as a sentence; null when it is allowed. */
  readonly problem: string | null;
  /** What this bet alone would be paid if its side won and betting closed now. */
  readonly returns: bigint | null;
  /** "If betting closed now, 0.05 SOL on Believers returns 0.0812 SOL ..." */
  readonly line: string | null;
  readonly costs: BetCosts | null;
}

function sentence(text: string): string {
  const t = text.trim();
  if (t === '') return t;
  const first = t.charAt(0).toUpperCase() + t.slice(1);
  return /[.!?]$/.test(first) ? first : `${first}.`;
}

/** The quote for a bet of `amount` lamports on `side`. */
export function quoteBet(input: PanelInput, side: gm.Side, amount: bigint): BetQuote {
  const { coin, config, now, rent } = input;
  const market = coin.market;
  const row = positionOf(coin, input.wallet === null ? null : input.wallet.address);
  const position = row === null ? null : row.position;
  const name = sideName(side);
  const none = (problem: string): BetQuote => ({ side, amount, allowed: false, problem, returns: null, line: null, costs: null });

  if (amount < 0n || amount > gm.U64_MAX) return none('Enter an amount of SOL like 0.25.');
  const refusal = gm.checkBetRules({ market, curve: coin.curve, config, now, position, side, amount });
  if (refusal !== null) {
    const room = gm.roomLeft(market, position, side);
    if (refusal.code === 6009) {
      return none(room.sideFull ? `${name} side full.` : `Each side is capped at 1 SOL. ${name} can still take ${sol(room.sideRoom)} SOL.`);
    }
    if (refusal.code === 6010) {
      return none(room.canBet
        ? `One wallet can stake 0.25 SOL per side. You can still bet ${sol(room.room)} SOL on ${name}.`
        : `One wallet can stake 0.25 SOL per side. You have reached that on ${name}.`);
    }
    return none(sentence(refusal.message));
  }

  const costs: BetCosts = (() => {
    const fee = networkFee(1);
    const deposit = position === null ? positionDeposit(rent) : 0n;
    const marketCost = market === null ? marketCreationCost(rent) : 0n;
    return { networkFee: fee, positionDeposit: deposit, marketCost, total: amount + fee + deposit + marketCost };
  })();

  const returns = gm.payoutIfWins(market, null, side, amount);
  const otherPool = market === null ? 0n : side === gm.SIDE_YES ? market.noPool : market.yesPool;
  const line = otherPool === 0n
    ? `If betting closed now, ${sol(amount)} SOL on ${name} would be returned: nobody is on the other side yet.`
    : `If betting closed now, ${sol(amount)} SOL on ${name} returns ${sol(returns)} SOL if ${name} win: your stake plus ${sol(returns - amount)} SOL.`;

  if (input.wallet !== null) {
    // A connected wallet whose SOL has not been read yet is not asked to sign: the bet could fail.
    if (input.wallet.balance === null) return { side, amount, allowed: false, problem: WALLET_NOT_READ, returns, line, costs };
    const afford = canAfford(rent, input.wallet.balance, costs.total);
    if (!afford.ok) {
      const problem = afford.reason === 'not_enough'
        ? `This wallet has ${sol(input.wallet.balance)} SOL. This bet needs ${sol(costs.total)} SOL with its costs. Get free devnet SOL from the faucet.`
        : 'This bet would leave a few crumbs of SOL in the wallet, and the network refuses that. Bet a little less, or add devnet SOL.';
      return { side, amount, allowed: false, problem, returns, line, costs };
    }
  }
  return { side, amount, allowed: true, problem: null, returns, line, costs };
}

/**
 * The quote for the amount as the visitor typed it. readTypedAmount only tidies the text
 * (spaces, a decimal comma); gradmarket's parseSolAmount reads it.
 */
export function quoteBetText(input: PanelInput, side: gm.Side, text: string): BetQuote {
  const typed = readTypedAmount(text);
  if (typed.unclear !== null) return { side, amount: null, allowed: false, problem: typed.unclear, returns: null, line: null, costs: null };
  let amount: bigint;
  try {
    amount = gm.parseSolAmount(typed.text);
  } catch (e) {
    const message = e instanceof Error ? e.message : 'enter an amount of SOL like 0.25';
    return { side, amount: null, allowed: false, problem: sentence(message), returns: null, line: null, costs: null };
  }
  return quoteBet(input, side, amount);
}

/**
 * Why this wallet cannot send a transaction that costs only the network fee ("Update market",
 * a claim), or null when it can. A wallet not read yet is not asked to sign.
 */
export function feeProblem(rent: RentPrice, balance: bigint | null): string | null {
  if (balance === null) return WALLET_NOT_READ;
  const afford = canAfford(rent, balance, networkFee(1));
  if (afford.ok) return null;
  return afford.reason === 'not_enough'
    ? `This wallet has ${sol(balance)} SOL and the network fee is ${sol(networkFee(1))} SOL. Get free devnet SOL from the faucet.`
    : 'Paying the network fee would leave a few crumbs of SOL in this wallet, and the network refuses that. Add a little devnet SOL.';
}

/**
 * How many times its stake a bet of `amount` lamports on `side` would be paid if that side
 * won and betting closed now, as text: "1.5x". Rounded DOWN to hundredths, so it never
 * promises more than payoutIfWins. "1x" means the stake would come back with less than 1% on
 * top: exactly the stake while nobody is on the other side. Null when there is no amount to
 * count it for.
 */
export function payoutTimes(market: gm.Market | null, side: gm.Side, amount: bigint): string | null {
  if (amount <= 0n || amount > gm.U64_MAX) return null;
  let returns: bigint;
  try {
    returns = gm.payoutIfWins(market, null, side, amount);
  } catch {
    return null;
  }
  const hundredths = (returns * 100n) / amount;
  const whole = hundredths / 100n;
  const rest = hundredths % 100n;
  const fraction = rest === 0n ? '' : rest % 10n === 0n ? `.${rest / 10n}` : `.${rest.toString().padStart(2, '0')}`;
  return `${whole}${fraction}x`;
}

/** One cost of a bet as a row of the ticket's small print. */
export interface CostFact {
  readonly label: string;
  readonly value: string;
}

/** The costs of a bet as rows, one exact amount per row: the same amounts as costLines. */
export function costFacts(costs: BetCosts): CostFact[] {
  const rows: CostFact[] = [{ label: 'Network fee', value: `${sol(costs.networkFee)} SOL` }];
  if (costs.positionDeposit > 0n) rows.push({ label: 'Deposit, back when you claim', value: `${sol(costs.positionDeposit)} SOL` });
  if (costs.marketCost > 0n) rows.push({ label: "Market's account (first bet on this coin), not returned", value: `${sol(costs.marketCost)} SOL` });
  return rows;
}

/** The lines of costs shown before the wallet signs. */
export function costLines(costs: BetCosts): string[] {
  const lines = [`Network fee: ${sol(costs.networkFee)} SOL.`];
  if (costs.positionDeposit > 0n) lines.push(`Deposit for your position: ${sol(costs.positionDeposit)} SOL. It comes back when you claim.`);
  if (costs.marketCost > 0n) lines.push(`First bet on this coin: ${sol(costs.marketCost)} SOL for the market's account. It does not come back.`);
  return lines;
}
