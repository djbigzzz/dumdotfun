// The demo launcher's decisions (DESIGN.md 4.5), as pure functions: whether a demo token
// is due, its launch transaction (create_token and 0.05 SOL on each side, in one
// transaction), which of its own positions to claim, and the optional buy-out.

import type { PublicKey, TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { launchRent, marketCreationCost, networkFees, positionRent, walletMinimum } from './costs.ts';
import type { RentPrice } from './costs.ts';
import { hexToBytes } from './runtime.ts';
import type { AccountFilter, AccountSnapshot } from './runtime.ts';

/** A demo token every 4 hours. */
export const DEMO_EVERY_SECONDS = 14_400n;
/** 0.05 SOL on YES and 0.05 SOL on NO for every demo token. */
export const DEMO_BET = 50_000_000n;
export const DEMO_SYMBOL = 'DEMO';
/** DESIGN.md 4.5: from Sunday 6 December to Tuesday 15 December (UTC). */
export const DEMO_DEFAULT_FROM = '2026-12-06T00:00:00Z';
export const DEMO_DEFAULT_UNTIL = '2026-12-16T00:00:00Z';
/**
 * Compute units the scripts ask for, set from the sandbox's measurements (golden/shapes.json,
 * written by tests-svm/tests/golden.rs): the largest use measured, times 1.5, rounded up to
 * the next 50,000. The launch (create_token with its Metaplex call, then 0.05 SOL on YES and
 * on NO) used at most 170,642 units in 16 samples, so 300,000; the buy-out (buy what is left,
 * then settle) at most 63,941 units in 12 samples, so 100,000. The use varies from mint to
 * mint (finding the accounts' addresses takes more tries for some mints). Each limit was also
 * sent once in the sandbox and accepted; test/shapes.test.ts checks the rule.
 */
export const LAUNCH_COMPUTE_UNITS = 300_000;
export const BUY_OUT_COMPUTE_UNITS = 100_000;
/** No settle next to a buy-out this close to a deadline: the clock at landing could pick another line of the table. */
export const SETTLE_MARGIN_SECONDS = 120n;

/** Seconds since 1970 from strict ISO text such as 2026-12-06T00:00:00Z. */
export function parseIsoSeconds(text: string): bigint {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(text)) throw new RangeError(`"${text}" is not a time like 2026-12-06T00:00:00Z`);
  const ms = Date.parse(text);
  if (!Number.isFinite(ms)) throw new RangeError(`"${text}" is not a valid time`);
  return BigInt(ms / 1000);
}

/** "Demo 7": labelled as a demo token, with a running number. */
export function demoName(n: number): string {
  if (!Number.isInteger(n) || n < 1 || n > 999_999) throw new RangeError('demo number out of range');
  return `Demo ${n}`;
}

export interface OwnPosition {
  readonly address: PublicKey;
  readonly position: gm.Position;
  /** The decoded market at `position.market`, or null if it could not be read. */
  readonly market: gm.Market | null;
}

export interface DemoState {
  readonly cluster: gm.Cluster;
  /** Cluster clock. */
  readonly now: bigint;
  readonly config: gm.LaunchpadConfig;
  readonly wallet: PublicKey;
  /** The launchpad's curves this wallet created (its demo tokens). */
  readonly ownCurves: readonly gm.BondingCurve[];
  readonly positions: readonly OwnPosition[];
}

export interface DemoOptions {
  readonly from: bigint;
  readonly until: bigint;
  /** Launch one now, whatever the window and the 4 hours say (for the tokens of Friday 4 December). */
  readonly launchNow: boolean;
  readonly uri: string;
  /** Seconds between scheduled launches (default DEMO_EVERY_SECONDS). */
  readonly every?: bigint | undefined;
  /** The number of this wallet's first demo token (default 1), so a second demo wallet can go on counting. */
  readonly numberFrom?: number | undefined;
}

export type DemoLaunch =
  | { readonly due: true; readonly number: number; readonly name: string; readonly symbol: string; readonly uri: string }
  | { readonly due: false; readonly reason: string };

export interface DemoClaim {
  readonly mint: PublicKey;
  readonly market: PublicKey;
  readonly state: gm.MarketState;
  readonly amount: bigint;
}

export interface DemoPlan {
  readonly claims: readonly DemoClaim[];
  readonly launch: DemoLaunch;
  readonly notes: readonly string[];
}

export function planDemoRun(state: DemoState, options: DemoOptions): DemoPlan {
  const { cluster, now, config, wallet } = state;
  const notes: string[] = [];

  // Claims: every position of this wallet whose market has left the open state.
  const claims: DemoClaim[] = [];
  for (const p of state.positions) {
    if (!p.position.owner.equals(wallet)) {
      notes.push(`position ${p.address.toBase58()}: not this wallet's, skipped`);
      continue;
    }
    if (!p.address.equals(gm.positionAddress(cluster, p.position.market, wallet))) {
      notes.push(`position ${p.address.toBase58()}: not at its derived address, skipped`);
      continue;
    }
    const m = p.market;
    if (m === null || !gm.marketAddress(cluster, m.mint).equals(p.position.market)) {
      notes.push(`position ${p.address.toBase58()}: its market could not be read, skipped`);
      continue;
    }
    if (m.state === gm.STATE_OPEN) continue;
    claims.push({ mint: m.mint, market: p.position.market, state: m.state, amount: gm.claimAmountOf(m, p.position) });
  }

  // Launch.
  let launch: DemoLaunch;
  const own = state.ownCurves.filter((c) => c.creator.equals(wallet));
  const last = own.reduce<bigint | null>((acc, c) => (acc === null || c.createdAt > acc ? c.createdAt : acc), null);
  const every = options.every ?? DEMO_EVERY_SECONDS;
  const number = own.length + (options.numberFrom ?? 1);
  if (gm.isLaunchpadPaused(config, now)) {
    launch = { due: false, reason: 'the launchpad is paused: create_token would be refused' };
  } else if (gm.showsHalt(config, now)) {
    launch = { due: false, reason: 'a graduation hold is running: a token created now could never take a bet' };
  } else if (options.launchNow) {
    launch = { due: true, number, name: demoName(number), symbol: DEMO_SYMBOL, uri: options.uri };
  } else if (now < options.from) {
    launch = { due: false, reason: `the demo window opens at ${options.from}` };
  } else if (now >= options.until) {
    launch = { due: false, reason: `the demo window closed at ${options.until}` };
  } else if (last !== null && now - last < every) {
    launch = { due: false, reason: `the last demo token is from ${last}; the next is due at ${last + every}` };
  } else {
    launch = { due: true, number, name: demoName(number), symbol: DEMO_SYMBOL, uri: options.uri };
  }
  return { claims, launch, notes };
}

/**
 * One transaction: create the demo token, then bet 0.05 SOL on YES and 0.05 SOL on NO from
 * the same wallet. All or nothing: no demo token is left without its two bets.
 * Signers: the wallet and the fresh mint keypair.
 */
export function launchInstructions(cluster: gm.Cluster, wallet: PublicKey, mint: PublicKey, name: string, symbol: string, uri: string): TransactionInstruction[] {
  return [
    gm.buildSetComputeUnitLimitInstruction(LAUNCH_COMPUTE_UNITS),
    gm.buildCreateTokenInstruction({ cluster, creator: wallet, mint, name, symbol, uri }),
    gm.buildBetInstruction({ cluster, bettor: wallet, mint, side: gm.SIDE_YES, amount: DEMO_BET }),
    gm.buildBetInstruction({ cluster, bettor: wallet, mint, side: gm.SIDE_NO, amount: DEMO_BET }),
  ];
}

/**
 * What the demo wallet needs for one launch at this rent: the accounts create_token makes,
 * the market and the wallet's position, the two bets, the network fee (the wallet and the
 * new mint sign), and a wallet's minimum left over.
 */
export function launchNeeds(rent: RentPrice): bigint {
  return launchRent(rent) + marketCreationCost(rent) + positionRent(rent) + 2n * DEMO_BET + networkFees(2) + walletMinimum(rent);
}

export function claimInstructions(cluster: gm.Cluster, wallet: PublicKey, claim: DemoClaim): TransactionInstruction[] {
  return [gm.buildClaimInstruction({ cluster, mint: claim.mint, owner: wallet })];
}

/** A position of the market, as read from the chain (getProgramAccounts) just before a buy-out. */
export interface MarketPosition {
  readonly address: PublicKey;
  readonly position: gm.Position;
}

/**
 * Null when nobody but `allowedOwners` has a stake in the market, else the reason. A buy-out
 * decides the market (the curve sells out, so YES), so the team's script buys out a token only
 * when it would decide nobody else's bet. Checked two ways, both from the chain: every
 * position of the market must belong to an allowed wallet (and sit at its derived address),
 * and the positions read must add up to the market's pools exactly, so that a position the
 * read missed, or one already closed, cannot hide a stranger's stake.
 */
export function strangerStake(cluster: gm.Cluster, mint: PublicKey, market: gm.Market | null, positions: readonly MarketPosition[], allowedOwners: readonly PublicKey[]): string | null {
  const marketAddress = gm.marketAddress(cluster, mint);
  if (market === null) {
    return positions.length === 0 ? null : 'positions exist for a market that could not be read';
  }
  if (!market.mint.equals(mint)) return 'the market is not this token\'s';
  let yes = 0n;
  let no = 0n;
  for (const p of positions) {
    const owner = p.position.owner;
    if (!p.position.market.equals(marketAddress) || !p.address.equals(gm.positionAddress(cluster, marketAddress, owner))) {
      return `account ${p.address.toBase58()} is not a position of this market at its own address`;
    }
    if (!allowedOwners.some((w) => w.equals(owner))) {
      return `wallet ${owner.toBase58()} holds a position in this market (YES ${gm.formatSol(p.position.yesAmount)} SOL, NO ${gm.formatSol(p.position.noAmount)} SOL): a buy-out by the team would decide another wallet's bet`;
    }
    yes += p.position.yesAmount;
    no += p.position.noAmount;
  }
  if (yes !== market.yesPool || no !== market.noPool) {
    return `the positions read hold YES ${gm.formatSol(yes)} / NO ${gm.formatSol(no)} SOL but the market holds YES ${gm.formatSol(market.yesPool)} / NO ${gm.formatSol(market.noPool)} SOL: another wallet's stake cannot be ruled out`;
  }
  return null;
}

export interface BuyOutInput {
  readonly cluster: gm.Cluster;
  readonly now: bigint;
  readonly config: gm.LaunchpadConfig;
  readonly wallet: PublicKey;
  readonly curve: gm.BondingCurve;
  readonly market: gm.Market | null;
  /** Every position of the token's market, read from the chain immediately before. */
  readonly marketPositions: readonly MarketPosition[];
  /**
   * The wallets that may hold a stake in the market: the demo wallet alone; in the scripted
   * run, its runner and its own bettor wallets.
   */
  readonly allowedOwners: readonly PublicKey[];
  /** The most the buy-out may spend, fee included (the budget sent as sol_in is checked against it). */
  readonly maxCost: bigint;
}

export type BuyOutPlan =
  | {
      readonly ok: true;
      readonly quote: gm.BuyRestQuote;
      /** The state `settle` will record in the same transaction, or null when settle is left to the crank. */
      readonly settleState: gm.MarketState | null;
      readonly instructions: TransactionInstruction[];
    }
  | { readonly ok: false; readonly reason: string };

/**
 * Buy out one of the wallet's own demo tokens: buy every token left with the launchpad's
 * "buy what is left" budget (quoted cost plus 0.01 SOL) and an exact token limit, and put
 * `settle` behind it in the same transaction when the market is open and settle is sure to
 * succeed then. Refused: another creator's token, a market in which a wallet other than
 * `allowedOwners` has a stake (economics finding E-4: the team's script must not decide
 * anybody else's bet), a sold-out curve, a pause or a graduation hold (the purchase would
 * fail), or a budget above `maxCost`.
 */
export function planBuyOut(input: BuyOutInput): BuyOutPlan {
  const { cluster, now, config, wallet, curve, market } = input;
  const no = (reason: string): BuyOutPlan => ({ ok: false, reason });
  if (!curve.creator.equals(wallet)) return no('only the demo wallet\'s own tokens are bought out');
  const stranger = strangerStake(cluster, curve.mint, market, input.marketPositions, input.allowedOwners);
  if (stranger !== null) return no(stranger);
  if (curve.complete || curve.realTokenReserves === 0n) return no('the curve is already sold out');
  if (gm.isLaunchpadPaused(config, now)) return no('the launchpad is paused');
  if (gm.graduationsOnHold(config, now)) return no('graduations are on hold: the last purchase would be refused (6028)');
  let quote: gm.BuyRestQuote;
  try {
    quote = gm.quoteBuyRest(gm.reservesOf(curve), config.feeBps);
  } catch (e) {
    return no(e instanceof Error ? e.message : String(e));
  }
  if (quote.budget > input.maxCost) {
    return no(`the buy-out needs a budget of ${gm.formatSol(quote.budget)} SOL, more than the ${gm.formatSol(input.maxCost)} SOL allowed`);
  }
  const instructions = [
    gm.buildSetComputeUnitLimitInstruction(BUY_OUT_COMPUTE_UNITS),
    ...gm.buildBuyInstructions({ cluster, buyer: wallet, mint: curve.mint, solIn: quote.budget, minTokensOut: quote.tokensOut }),
  ];
  let settleState: gm.MarketState | null = null;
  const t = gm.marketTimes(curve.createdAt);
  const nearDeadline = now >= t.deadline - SETTLE_MARGIN_SECONDS && now < t.settleNoFrom + SETTLE_MARGIN_SECONDS;
  if (market !== null && market.state === gm.STATE_OPEN && market.mint.equals(curve.mint) && !nearDeadline) {
    const after: gm.BondingCurve = { ...curve, realTokenReserves: 0n, complete: true, completedAt: now };
    const outcome = gm.settleOutcome({ market, curve: after, config, now });
    if (outcome.accepted) {
      settleState = outcome.state;
      instructions.push(gm.buildSettleInstruction({ cluster, mint: curve.mint }));
    }
  }
  return { ok: true, quote, settleState, instructions };
}

/** getProgramAccounts filters: the launchpad's curves created by `wallet` (creator at offset 40). */
export function ownCurveFilters(wallet: PublicKey): AccountFilter[] {
  return [
    { dataSize: gm.BONDING_CURVE_SIZE },
    { memcmp: { offset: 0, bytes: hexToBytes(gm.ACCOUNT_DISCRIMINATORS.bondingCurve) } },
    { memcmp: { offset: gm.BONDING_CURVE_OFFSETS.creator, bytes: wallet.toBytes() } },
  ];
}

/** getProgramAccounts filters: every position of one market (market at offset 8). */
export function marketPositionFilters(market: PublicKey): AccountFilter[] {
  return [
    { dataSize: gm.POSITION_SIZE },
    { memcmp: { offset: 0, bytes: hexToBytes(gm.ACCOUNT_DISCRIMINATORS.position) } },
    { memcmp: { offset: gm.POSITION_OFFSETS.market, bytes: market.toBytes() } },
  ];
}

/** The positions of `market` among accounts read with marketPositionFilters: owned by this program, decodable. */
export function marketPositions(cluster: gm.Cluster, market: PublicKey, accounts: readonly AccountSnapshot[]): MarketPosition[] {
  const out: MarketPosition[] = [];
  for (const a of accounts) {
    if (!a.owner.equals(gm.graduationMarketsProgramId(cluster))) continue;
    let position: gm.Position;
    try {
      position = gm.decodePosition(a.data);
    } catch {
      continue;
    }
    if (position.market.equals(market)) out.push({ address: a.address, position });
  }
  return out;
}

/** getProgramAccounts filters: this program's positions owned by `wallet` (owner at offset 40). */
export function ownPositionFilters(wallet: PublicKey): AccountFilter[] {
  return [
    { dataSize: gm.POSITION_SIZE },
    { memcmp: { offset: 0, bytes: hexToBytes(gm.ACCOUNT_DISCRIMINATORS.position) } },
    { memcmp: { offset: gm.POSITION_OFFSETS.owner, bytes: wallet.toBytes() } },
  ];
}

/** The wallet's curves as read: owned by the launchpad, at their derived address, created by the wallet. */
export function ownCurves(cluster: gm.Cluster, wallet: PublicKey, accounts: readonly AccountSnapshot[]): gm.BondingCurve[] {
  const out: gm.BondingCurve[] = [];
  for (const a of accounts) {
    if (!a.owner.equals(gm.launchpadProgramId(cluster))) continue;
    try {
      const c = gm.decodeBondingCurve(a.data);
      if (c.creator.equals(wallet) && a.address.equals(gm.bondingCurveAddress(cluster, c.mint))) out.push(c);
    } catch {
      // not a curve
    }
  }
  return out;
}
