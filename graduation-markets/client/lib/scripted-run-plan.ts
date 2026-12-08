// The scripted run of DESIGN.md 4.6 (and 5.3, Friday): launch, purchases, bets from
// several wallets, observe at half, the buy-out (with settle behind it), migrate, settle if
// still open, claims, and the sale of the bought tokens into the pool. Each step is built
// by a pure function from the state read just before it. modelScriptedRun plays the whole
// run on the module's own arithmetic, for the dry run and for the tests.

import { PublicKey } from '@solana/web3.js';
import type { TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import {
  FEE_MARGIN, launchRent, marketCreationCost, networkFees, positionRent, tokenAccountRent, walletMinimum,
} from './costs.ts';
import type { RentPrice } from './costs.ts';
import { MIGRATE_COMPUTE_UNITS } from './crank-plan.ts';
import { LAUNCH_COMPUTE_UNITS, planBuyOut } from './demo-plan.ts';
import type { MarketPosition } from './demo-plan.ts';

export const SOL = 1_000_000_000n;
export const RUN_NAME = 'Demo run';
export const RUN_SYMBOL = 'DRUN';
/** Purchases in the first minutes, as in the sandbox test `lifecycle`: 2, 3 and 1.5 SOL. */
export const EARLY_BUYS: readonly bigint[] = [2n * SOL, 3n * SOL, (3n * SOL) / 2n];
/** The purchase past half aims this far below half (10 million tokens), so a small sale in front cannot leave it above. */
export const PAST_HALF_MARGIN = 10_000_000_000_000n;

/**
 * What a bettor needs at the start, at this rent price: the stakes, the position's rent
 * (returned by the claim), the market's creation if this bettor's bet comes first, the
 * network fees of the bet and the claim, a wallet's minimum left over (a bet that would leave
 * less is refused, DESIGN.md 2.6), and FEE_MARGIN.
 */
export function bettorNeeds(rent: RentPrice, stakes: bigint, createsMarket: boolean): bigint {
  return stakes + positionRent(rent) + (createsMarket ? marketCreationCost(rent) : 0n) + networkFees(2) + walletMinimum(rent) + FEE_MARGIN;
}

/**
 * What the runner needs at the start, at this rent price: every budget it sends, the launch's
 * accounts, its own token account, the rent `migrate` fronts for its temporary wSOL account
 * and the wSOL account of the pool sale (both come back within their transaction), the
 * network fees of `signatures` signatures, a wallet's minimum, and FEE_MARGIN.
 */
export function runnerNeeds(rent: RentPrice, budgets: bigint, signatures: number): bigint {
  return budgets + launchRent(rent) + 3n * tokenAccountRent(rent) + networkFees(signatures) + walletMinimum(rent) + FEE_MARGIN;
}

export interface PlannedBet {
  readonly bettor: number;
  readonly side: gm.Side;
  readonly amount: bigint;
}

/** Bettor 1 YES 0.25, bettor 2 NO 0.25, then 0.1 SOL alternating YES and NO. */
export function defaultBets(bettorCount: number): PlannedBet[] {
  if (!Number.isInteger(bettorCount) || bettorCount < 2) throw new RangeError('the run needs at least two bettor wallets');
  const out: PlannedBet[] = [];
  for (let i = 0; i < bettorCount; i++) {
    out.push({ bettor: i, side: i % 2 === 0 ? gm.SIDE_YES : gm.SIDE_NO, amount: i < 2 ? gm.WALLET_SIDE_CAP : 100_000_000n });
  }
  return out;
}

export function launchStep(
  cluster: gm.Cluster, runner: PublicKey, mint: PublicKey, uri: string, name: string = RUN_NAME, symbol: string = RUN_SYMBOL,
): TransactionInstruction[] {
  return [
    gm.buildSetComputeUnitLimitInstruction(LAUNCH_COMPUTE_UNITS),
    gm.buildCreateTokenInstruction({ cluster, creator: runner, mint, name, symbol, uri }),
  ];
}

export type Built<T = object> = ({ readonly ok: true; readonly instructions: TransactionInstruction[] } & T) | { readonly ok: false; readonly reason: string };

/** A purchase of `solIn` with a real slippage limit; refused if it would sell the curve out, or (with `stayOpen`) end betting. */
export function buyStep(
  cluster: gm.Cluster, buyer: PublicKey, mint: PublicKey, reserves: gm.Reserves, feeBps: number, solIn: bigint, slippageBps: number, stayOpen: boolean,
): Built<{ readonly quote: gm.BuyQuote }> {
  let quote: gm.BuyQuote;
  try {
    quote = gm.quoteBuy(reserves, solIn, feeBps);
  } catch (e) {
    return { ok: false, reason: e instanceof Error ? e.message : String(e) };
  }
  if (quote.completes) return { ok: false, reason: 'this purchase would sell the curve out' };
  if (stayOpen && quote.reservesAfter.realToken < gm.MIN_TOKENS_LEFT) return { ok: false, reason: 'this purchase would take the curve past half before the bets' };
  return { ok: true, quote, instructions: gm.buildBuyInstructions({ cluster, buyer, mint, solIn, minTokensOut: gm.minOut(quote.tokensOut, slippageBps) }) };
}

/** The smallest budget that leaves at most half minus the margin unsold without selling out (0 if already there). */
export function solToPassHalf(reserves: gm.Reserves, feeBps: number): bigint {
  const target = gm.MIN_TOKENS_LEFT - PAST_HALF_MARGIN;
  if (reserves.realToken <= target) return 0n;
  // Tokens left after a purchase fall as the budget grows: search the smallest budget that
  // reaches the target, below the budget that would buy the rest.
  const reaches = (sol: bigint): boolean => {
    try {
      return gm.quoteBuy(reserves, sol, feeBps).reservesAfter.realToken <= target;
    } catch {
      return false;
    }
  };
  let lo = 1n;
  let hi = gm.quoteBuyRest(reserves, feeBps).total - 1n;
  if (!reaches(hi)) throw new RangeError('no purchase reaches half without selling out');
  while (lo < hi) {
    const mid = (lo + hi) / 2n;
    if (reaches(mid)) hi = mid;
    else lo = mid + 1n;
  }
  if (gm.quoteBuy(reserves, lo, feeBps).completes) throw new RangeError('no purchase reaches half without selling out');
  return lo;
}

/** A bet, only if the program's rules (in its order) would take it now. */
export function betStep(cluster: gm.Cluster, bettor: PublicKey, input: gm.BetInput, mint: PublicKey): Built {
  const refusal = gm.checkBetRules(input);
  if (refusal !== null) return { ok: false, reason: `${refusal.name} (${refusal.code}): ${refusal.message}` };
  return { ok: true, instructions: [gm.buildBetInstruction({ cluster, bettor, mint, side: input.side, amount: input.amount })] };
}

/** `observe`, only if it would set half_sold_seen now. */
export function observeStep(cluster: gm.Cluster, view: gm.MarketView): Built {
  const o = gm.observeOutcome(view);
  if (!o.accepted) return { ok: false, reason: `${o.refusal.name} (${o.refusal.code})` };
  if (!o.halfSoldSeen) return { ok: false, reason: 'observe would not set half_sold_seen' };
  return { ok: true, instructions: [gm.buildObserveInstruction({ cluster, mint: view.curve.mint })] };
}

/** `settle`, only if it would succeed now. */
export function settleStep(cluster: gm.Cluster, view: gm.MarketView): Built<{ readonly state: gm.MarketState }> {
  const s = gm.settleOutcome(view);
  if (!s.accepted) return { ok: false, reason: `${s.refusal.name} (${s.refusal.code})` };
  return { ok: true, state: s.state, instructions: [gm.buildSettleInstruction({ cluster, mint: view.curve.mint })] };
}

/** `claim` for a position of a settled market, with the amount it pays. */
export function claimStep(cluster: gm.Cluster, owner: PublicKey, market: gm.Market, position: gm.Position): Built<{ readonly amount: bigint }> {
  if (market.state === gm.STATE_OPEN) return { ok: false, reason: 'the market is not settled' };
  if (!position.owner.equals(owner)) return { ok: false, reason: 'not this wallet\'s position' };
  return { ok: true, amount: gm.claimAmountOf(market, position), instructions: [gm.buildClaimInstruction({ cluster, mint: market.mint, owner })] };
}

// =======================================================================================
// The whole run on the module's arithmetic (dry run, tests)
// =======================================================================================

export interface RunParams {
  readonly cluster: gm.Cluster;
  readonly config: gm.LaunchpadConfig;
  readonly runner: PublicKey;
  readonly bettors: readonly PublicKey[];
  readonly mint: PublicKey;
  readonly uri: string;
  /** The token's name and symbol (default RUN_NAME and RUN_SYMBOL). */
  readonly name?: string;
  readonly symbol?: string;
  readonly start: bigint;
  readonly slippageBps: number;
  readonly maxCost: bigint;
  /** The rent price the funding estimate uses: the cluster's, or the stated default in a dry run without one. */
  readonly rent: RentPrice;
}

export interface ModelStep {
  readonly title: string;
  readonly payer: PublicKey;
  /** Signers besides the payer (the new mint for the launch). */
  readonly extraSigners: readonly PublicKey[];
  readonly instructions: readonly TransactionInstruction[];
  readonly lines: readonly string[];
}

export interface ModelRun {
  readonly steps: readonly ModelStep[];
  /** Lamports each wallet needs at the start: runner first, then the bettors. */
  readonly needs: readonly bigint[];
  /** The predicted payout of each bettor's claim. */
  readonly payouts: readonly bigint[];
  readonly finalState: gm.MarketState;
}

function must<T extends object>(b: Built<T>, what: string): { readonly ok: true; readonly instructions: TransactionInstruction[] } & T {
  if (!b.ok) throw new Error(`${what}: ${b.reason}`);
  return b;
}

export function modelScriptedRun(p: RunParams): ModelRun {
  const { cluster, config, runner, mint } = p;
  const steps: ModelStep[] = [];
  const add = (title: string, payer: PublicKey, instructions: TransactionInstruction[], lines: string[] = [], extraSigners: PublicKey[] = []): void => {
    steps.push({ title, payer, extraSigners, instructions, lines });
  };
  let now = p.start;
  let curve: gm.BondingCurve = {
    mint, creator: runner, realSolReserves: 0n, realTokenReserves: gm.CURVE_SUPPLY, complete: false, migrated: false,
    pool: PublicKey.default, createdAt: now, completedAt: 0n, migratedAt: 0n, bump: 255, vaultBump: 255, vaultReserve: 0n,
  };
  let runnerSpends = 0n;
  const name = p.name ?? RUN_NAME;
  const symbol = p.symbol ?? RUN_SYMBOL;
  add('1. launch the token', runner, launchStep(cluster, runner, mint, p.uri, name, symbol), [`"${name}" (${symbol}), mint ${mint.toBase58()}`], [mint]);

  // 2. Purchases in the first minutes; betting stays open.
  EARLY_BUYS.forEach((sol, i) => {
    now += 20n;
    const b = must(buyStep(cluster, runner, mint, gm.reservesOf(curve), config.feeBps, sol, p.slippageBps, true), `purchase ${i + 1}`);
    curve = { ...curve, realSolReserves: b.quote.reservesAfter.realSol, realTokenReserves: b.quote.reservesAfter.realToken };
    runnerSpends += sol;
    add(`2.${i + 1} purchase of ${gm.formatSol(sol)} SOL`, runner, b.instructions, [`about ${b.quote.tokensOut} token units; ${curve.realTokenReserves} left on the curve`]);
  });

  // 3. Bets from every bettor wallet.
  now = curve.createdAt + 600n;
  let market: gm.Market | null = null;
  const positions: (gm.Position | null)[] = p.bettors.map(() => null);
  const bets = defaultBets(p.bettors.length);
  for (const bet of bets) {
    const bettor = p.bettors[bet.bettor];
    if (bettor === undefined) throw new Error('bettor missing');
    const input: gm.BetInput = { market, curve, config, now, position: positions[bet.bettor] ?? null, side: bet.side, amount: bet.amount };
    const b = must(betStep(cluster, bettor, input, mint), `bet of bettor ${bet.bettor + 1}`);
    const yes = bet.side === gm.SIDE_YES ? bet.amount : 0n;
    const no = bet.side === gm.SIDE_NO ? bet.amount : 0n;
    const before: gm.Market = market ?? {
      mint, createdAt: curve.createdAt, yesPool: 0n, noPool: 0n, paidOut: 0n, settledAt: 0n, state: 0, bump: 255, halfSoldSeen: false, haltSeen: false,
    };
    market = { ...before, yesPool: before.yesPool + yes, noPool: before.noPool + no };
    const prev = positions[bet.bettor] ?? null;
    positions[bet.bettor] = {
      market: gm.marketAddress(cluster, mint), owner: bettor, bump: 255,
      yesAmount: (prev?.yesAmount ?? 0n) + yes, noAmount: (prev?.noAmount ?? 0n) + no,
    };
    add(`3.${bet.bettor + 1} bettor ${bet.bettor + 1} bets ${gm.formatSol(bet.amount)} SOL on ${bet.side === gm.SIDE_YES ? 'YES' : 'NO'}`, bettor, b.instructions,
      [`pools now YES ${gm.formatSol(market.yesPool)} / NO ${gm.formatSol(market.noPool)} SOL`]);
  }
  if (market === null) throw new Error('no bets');
  let m: gm.Market = market;

  // 4. A purchase past half, then observe.
  now += 60n;
  const pastHalf = solToPassHalf(gm.reservesOf(curve), config.feeBps);
  const ph = must(buyStep(cluster, runner, mint, gm.reservesOf(curve), config.feeBps, pastHalf, p.slippageBps, false), 'purchase past half');
  curve = { ...curve, realSolReserves: ph.quote.reservesAfter.realSol, realTokenReserves: ph.quote.reservesAfter.realToken };
  runnerSpends += pastHalf;
  add(`4. purchase of ${gm.formatSol(pastHalf)} SOL past half`, runner, ph.instructions, [`${curve.realTokenReserves} left (half is ${gm.MIN_TOKENS_LEFT})`]);
  now += 10n;
  const ob = must(observeStep(cluster, { market: m, curve, config, now }), 'observe');
  m = { ...m, halfSoldSeen: true };
  add('5. observe: half_sold_seen is set, betting is closed for good', runner, ob.instructions);

  // 6. The buy-out, with settle in the same transaction. Only the run's own wallets hold
  //    positions in this market (in the real run this is read from the chain just before).
  now += 60n;
  const held: MarketPosition[] = [];
  p.bettors.forEach((bettor, i) => {
    const position = positions[i];
    if (position !== null && position !== undefined) held.push({ address: gm.positionAddress(cluster, position.market, bettor), position });
  });
  const bo = planBuyOut({
    cluster, now, config, wallet: runner, curve, market: m, marketPositions: held, allowedOwners: [runner, ...p.bettors], maxCost: p.maxCost,
  });
  if (!bo.ok) throw new Error(`buy-out: ${bo.reason}`);
  runnerSpends += bo.quote.budget;
  curve = { ...curve, realSolReserves: curve.realSolReserves + bo.quote.cost, realTokenReserves: 0n, complete: true, completedAt: now };
  let finalState: gm.MarketState = gm.STATE_OPEN;
  if (bo.settleState !== null) {
    finalState = bo.settleState;
    m = { ...m, state: bo.settleState, settledAt: now };
  }
  add(`6. buy-out: every token left for ${gm.formatSol(bo.quote.total)} SOL (budget ${gm.formatSol(bo.quote.budget)})${bo.settleState === null ? '' : ', then settle'}`, runner, bo.instructions,
    [bo.settleState === null ? 'settle is left to step 8' : `settle records state ${bo.settleState}`]);

  // 7. migrate, 8. settle if still open.
  add(`7. migrate to Raydium (${MIGRATE_COMPUTE_UNITS} compute units)`, runner, [
    gm.buildSetComputeUnitLimitInstruction(MIGRATE_COMPUTE_UNITS),
    gm.buildMigrateInstruction({ cluster, payer: runner, mint, ammConfig: config.raydiumAmmConfig }),
  ]);
  if (m.state === gm.STATE_OPEN) {
    const st = must(settleStep(cluster, { market: m, curve, config, now }), 'settle');
    finalState = st.state;
    m = { ...m, state: st.state, settledAt: now };
    add('8. settle', runner, st.instructions);
  }

  // 9. Claims.
  const payouts: bigint[] = [];
  p.bettors.forEach((bettor, i) => {
    const pos = positions[i];
    if (pos === null || pos === undefined) return;
    const c = must(claimStep(cluster, bettor, m, pos), `claim of bettor ${i + 1}`);
    payouts.push(c.amount);
    add(`9.${i + 1} bettor ${i + 1} claims ${gm.formatSol(c.amount)} SOL`, bettor, c.instructions);
  });

  // Funding, at the run's rent price. The runner signs its steps (the launch also with the
  // new mint), possibly a second migrate with the fallback tier, and the pool sale (step 10).
  const runnerSignatures = steps.filter((s) => s.payer.equals(runner)).reduce((n, s) => n + 1 + s.extraSigners.length, 0) + 2;
  const marketCreator = bets[0]?.bettor;
  const needs = [
    runnerNeeds(p.rent, runnerSpends, runnerSignatures),
    ...p.bettors.map((_, i) => bettorNeeds(p.rent, bets.filter((b) => b.bettor === i).reduce((s, b) => s + b.amount, 0n), i === marketCreator)),
  ];
  return { steps, needs, payouts, finalState };
}

/** Wallets short of what they need: [index, has, needs]; index 0 is the runner. */
export function fundingShortfalls(balances: readonly bigint[], needs: readonly bigint[]): [number, bigint, bigint][] {
  const out: [number, bigint, bigint][] = [];
  needs.forEach((need, i) => {
    const has = balances[i] ?? 0n;
    if (has < need) out.push([i, has, need]);
  });
  return out;
}
