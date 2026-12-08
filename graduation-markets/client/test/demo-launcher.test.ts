// The demo launcher's decisions (lib/demo-plan.ts, lib/raydium.ts) against golden account
// bytes: when a demo token is due, its one launch transaction, the claims of its own
// settled positions (every golden claim, to the lamport), and the explicit buy-out with
// its pool sale.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey } from '@solana/web3.js';
import { Buffer } from 'buffer';
import * as gm from '../gradmarket.ts';
import {
  BUY_OUT_COMPUTE_UNITS, DEMO_BET, DEMO_EVERY_SECONDS, claimInstructions, demoName, launchInstructions, marketPositionFilters, marketPositions,
  ownCurveFilters, ownCurves, ownPositionFilters, parseIsoSeconds, planBuyOut, planDemoRun, strangerStake,
} from '../lib/demo-plan.ts';
import type { BuyOutInput, DemoOptions, DemoState, MarketPosition } from '../lib/demo-plan.ts';
import {
  AMM_CONFIG_DISCRIMINATOR, AMM_CONFIG_SIZE, POOL_STATE_DISCRIMINATOR, POOL_STATE_SIZE, SWAP_BASE_INPUT_DISCRIMINATOR,
  planPoolSale, quoteSwapBaseInput,
} from '../lib/raydium.ts';
import type { PoolSaleInput } from '../lib/raydium.ts';
import { MAX_TRANSACTION_BYTES, matchesFilters, transactionSize } from '../lib/runtime.ts';
import { fromHex, hex } from './helpers.ts';
import { CLUSTER, LAUNCHPAD_ID, curveSnap, editConfig, editCurve, rules, snap, vectorByLabel, withBytes, withInt } from './script-helpers.ts';

const fresh = gm.decodeLaunchpadConfig(fromHex(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data));
const freshSnap = (): ReturnType<typeof curveSnap> => snap(gm.launchpadConfigAddress(CLUSTER), LAUNCHPAD_ID, fromHex(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data));
const curveA = gm.decodeBondingCurve(fromHex(vectorByLabel('A: new, nothing bought').data));
const wallet = curveA.creator;
const window_: DemoOptions = { from: curveA.createdAt - 86_400n, until: curveA.createdAt + 10n * 86_400n, launchNow: false, uri: '' };

function state(now: bigint, over: Partial<DemoState> = {}): DemoState {
  return { cluster: CLUSTER, now, config: fresh, wallet, ownCurves: [curveA], positions: [], ...over };
}

test('a demo token every 4 hours inside the window, numbered, and never while the launchpad is halted', () => {
  const t0 = curveA.createdAt;
  assert.equal(DEMO_EVERY_SECONDS, 14_400n);
  assert.equal(planDemoRun(state(t0 + DEMO_EVERY_SECONDS - 1n), window_).launch.due, false);
  const due = planDemoRun(state(t0 + DEMO_EVERY_SECONDS), window_).launch;
  assert.deepEqual(due, { due: true, number: 2, name: 'Demo 2', symbol: 'DEMO', uri: '' });
  // No demo token yet: due at once inside the window.
  assert.equal(planDemoRun(state(t0, { ownCurves: [] }), window_).launch.due, true);
  // Outside the window: not due; --launch-now overrides the window and the 4 hours.
  assert.equal(planDemoRun(state(window_.from - 1n, { ownCurves: [] }), window_).launch.due, false);
  assert.equal(planDemoRun(state(window_.until, { ownCurves: [] }), window_).launch.due, false);
  assert.equal(planDemoRun(state(t0 + 1n), { ...window_, launchNow: true }).launch.due, true);
  // Another spacing and another first number (a second demo wallet that goes on counting).
  assert.equal(planDemoRun(state(t0 + 21_599n), { ...window_, every: 21_600n }).launch.due, false);
  assert.deepEqual(planDemoRun(state(t0 + 21_600n), { ...window_, every: 21_600n, numberFrom: 12 }).launch, { due: true, number: 13, name: 'Demo 13', symbol: 'DEMO', uri: '' });
  assert.deepEqual(planDemoRun(state(t0, { ownCurves: [] }), { ...window_, numberFrom: 12 }).launch, { due: true, number: 12, name: 'Demo 12', symbol: 'DEMO', uri: '' });
  // Paused, or a graduation hold running: never, not even with --launch-now.
  const paused = gm.decodeLaunchpadConfig(editConfig(freshSnap(), { paused: true, pausedAt: t0 + 100n }).data);
  const held = gm.decodeLaunchpadConfig(editConfig(freshSnap(), { graduationHoldUntil: t0 + 99_999n }).data);
  for (const config of [paused, held]) {
    assert.equal(planDemoRun(state(t0 + 200n, { config }), { ...window_, launchNow: true }).launch.due, false);
  }
  // Curves of other creators do not count.
  const other = { ...curveA, creator: Keypair.generate().publicKey };
  assert.deepEqual(planDemoRun(state(t0 + 1n, { ownCurves: [other] }), window_).launch, { due: true, number: 1, name: 'Demo 1', symbol: 'DEMO', uri: '' });
  // The DESIGN window, and strict time text.
  assert.equal(parseIsoSeconds('2026-12-06T00:00:00Z'), 1_796_515_200n);
  for (const bad of ['2026-12-06', '2026-12-06T00:00:00', '2026-12-06T00:00:00+01:00', ' 2026-12-06T00:00:00Z']) {
    assert.throws(() => parseIsoSeconds(bad), RangeError);
  }
  assert.equal(demoName(999_999), 'Demo 999999');
  assert.throws(() => demoName(0), RangeError);
});

test('the launch is one transaction: create_token, then 0.05 SOL on YES and on NO; only the wallet and the new mint sign', () => {
  const mint = Keypair.generate().publicKey;
  const uri = 'https://example.invalid/'.padEnd(gm.MAX_URI_BYTES, 'x');
  const ixs = launchInstructions(CLUSTER, wallet, mint, demoName(999_999), 'DEMO', uri);
  assert.deepEqual(ixs.map((ix) => ix.programId.toBase58()), [
    gm.WELL_KNOWN.computeBudgetProgram, LAUNCHPAD_ID.toBase58(), gm.graduationMarketsProgramId(CLUSTER).toBase58(), gm.graduationMarketsProgramId(CLUSTER).toBase58(),
  ]);
  assert.equal(hex(new Uint8Array(ixs[1]?.data ?? [])).slice(0, 16), gm.INSTRUCTION_DISCRIMINATORS.createToken);
  assert.equal(hex(new Uint8Array(ixs[2]?.data ?? [])), `${gm.INSTRUCTION_DISCRIMINATORS.bet}0180f0fa0200000000`);
  assert.equal(hex(new Uint8Array(ixs[3]?.data ?? [])), `${gm.INSTRUCTION_DISCRIMINATORS.bet}0280f0fa0200000000`);
  assert.equal(DEMO_BET, 50_000_000n);
  const signers = new Set(ixs.flatMap((ix) => ix.keys.filter((k) => k.isSigner).map((k) => k.pubkey.toBase58())));
  assert.deepEqual([...signers].sort(), [wallet.toBase58(), mint.toBase58()].sort());
  // Fits in one transaction even with the longest name and link.
  const size = transactionSize(wallet, ixs);
  assert.ok(size <= MAX_TRANSACTION_BYTES, `size ${size}`);
  // The program would take both bets on the brand-new curve.
  const newCurve: gm.BondingCurve = { ...curveA, mint, creator: wallet };
  const view = { market: null, curve: newCurve, config: fresh, now: curveA.createdAt };
  assert.equal(gm.checkBetRules({ ...view, position: null, side: gm.SIDE_YES, amount: DEMO_BET }), null);
  const pos: gm.Position = { market: gm.marketAddress(CLUSTER, mint), owner: wallet, yesAmount: DEMO_BET, noAmount: 0n, bump: 255 };
  const market: gm.Market = { mint, createdAt: curveA.createdAt, yesPool: DEMO_BET, noPool: 0n, paidOut: 0n, settledAt: 0n, state: 0, bump: 255, halfSoldSeen: false, haltSeen: false };
  assert.equal(gm.checkBetRules({ ...view, market, position: pos, side: gm.SIDE_NO, amount: DEMO_BET }), null);
});

test('claims: every golden claim is planned for its owner with exactly the amount the program paid', () => {
  const claims = rules().claims;
  assert.equal(claims.length, 24);
  for (const c of claims) {
    const owner = new PublicKey(c.owner);
    const market = gm.decodeMarket(fromHex(c.market));
    const position = gm.decodePosition(fromHex(c.position));
    const address = gm.positionAddress(CLUSTER, position.market, owner);
    const plan = planDemoRun(state(market.settledAt + 1n, { wallet: owner, ownCurves: [], positions: [{ address, position, market }] }), window_);
    assert.equal(plan.claims.length, 1, c.label);
    assert.equal(plan.claims[0]?.amount, BigInt(c.paid), c.label);
    const ix = claimInstructions(CLUSTER, owner, plan.claims[0] ?? (() => { throw new Error('no claim'); })());
    assert.equal(hex(new Uint8Array(ix[0]?.data ?? [])), gm.INSTRUCTION_DISCRIMINATORS.claim);
    assert.ok(ix[0]?.keys[1]?.pubkey.equals(address));
  }
  // An open market is not claimed; positions of other wallets or at other addresses are skipped.
  const c0 = claims[0];
  assert.ok(c0 !== undefined);
  const owner = new PublicKey(c0.owner);
  const position = gm.decodePosition(fromHex(c0.position));
  const open = { ...gm.decodeMarket(fromHex(c0.market)), state: 0 as const };
  const address = gm.positionAddress(CLUSTER, position.market, owner);
  assert.equal(planDemoRun(state(0n, { wallet: owner, positions: [{ address, position, market: open }] }), window_).claims.length, 0);
  const stranger = planDemoRun(state(0n, { wallet: Keypair.generate().publicKey, positions: [{ address, position, market: open }] }), window_);
  assert.equal(stranger.claims.length, 0);
  assert.equal(stranger.notes.length, 1);
  const elsewhere = planDemoRun(state(0n, { wallet: owner, positions: [{ address: Keypair.generate().publicKey, position, market: open }] }), window_);
  assert.equal(elsewhere.notes.length, 1);
});

test('only the wallet\'s own curves and positions are read', () => {
  const curveBytes = fromHex(vectorByLabel('A: new, nothing bought').data);
  assert.equal(matchesFilters(curveBytes, ownCurveFilters(wallet)), true);
  assert.equal(matchesFilters(curveBytes, ownCurveFilters(Keypair.generate().publicKey)), false);
  const posBytes = fromHex(vectorByLabel('A bettor 1: first bet, YES only').data);
  const owner = gm.decodePosition(posBytes).owner;
  assert.equal(matchesFilters(posBytes, ownPositionFilters(owner)), true);
  assert.equal(matchesFilters(posBytes, ownPositionFilters(wallet)), false);
  const s = curveSnap(vectorByLabel('A: new, nothing bought').data);
  assert.equal(ownCurves(CLUSTER, wallet, [s]).length, 1);
  assert.equal(ownCurves(CLUSTER, wallet, [{ ...s, owner: gm.graduationMarketsProgramId(CLUSTER) }]).length, 0);
  assert.equal(ownCurves(CLUSTER, wallet, [{ ...s, address: Keypair.generate().publicKey }]).length, 0);
});

// Market B (golden) as if only the demo wallet had bet on it: 0.05 SOL on each side.
const curveB = gm.decodeBondingCurve(fromHex(vectorByLabel('B: after one purchase').data));
const marketB = gm.decodeMarket(fromHex(vectorByLabel('B: open, both sides').data));
const marketBAddress = gm.marketAddress(CLUSTER, curveB.mint);
const ownPosition: MarketPosition = {
  address: gm.positionAddress(CLUSTER, marketBAddress, curveB.creator),
  position: { market: marketBAddress, owner: curveB.creator, yesAmount: DEMO_BET, noAmount: DEMO_BET, bump: 255 },
};
const ownMarket: gm.Market = { ...marketB, yesPool: DEMO_BET, noPool: DEMO_BET };

function buyOutInput(over: Partial<BuyOutInput> = {}): BuyOutInput {
  return {
    cluster: CLUSTER, now: curveB.createdAt + 600n, config: fresh, wallet: curveB.creator, curve: curveB, market: ownMarket,
    marketPositions: [ownPosition], allowedOwners: [curveB.creator], maxCost: 90n * 1_000_000_000n, ...over,
  };
}

test('buy-out: only an own demo curve, the launchpad\'s "buy what is left" budget, an exact token limit, settle behind it', () => {
  const now = curveB.createdAt + 600n;
  const input = buyOutInput();
  const plan = planBuyOut(input);
  assert.ok(plan.ok, plan.ok ? '' : plan.reason);
  const quote = gm.quoteBuyRest(gm.reservesOf(curveB), fresh.feeBps);
  assert.deepEqual(plan.quote, quote);
  assert.equal(plan.settleState, gm.STATE_YES_WON);
  const ixs = plan.instructions;
  assert.equal(ixs.length, 4);
  assert.equal(BUY_OUT_COMPUTE_UNITS, 100_000);
  assert.equal(hex(new Uint8Array(ixs[0]?.data ?? [])), '02a0860100');
  assert.deepEqual(ixs.slice(1, 3), gm.buildBuyInstructions({ cluster: CLUSTER, buyer: curveB.creator, mint: curveB.mint, solIn: quote.budget, minTokensOut: quote.tokensOut }));
  assert.deepEqual(ixs[3], gm.buildSettleInstruction({ cluster: CLUSTER, mint: curveB.mint }));
  // The launchpad would sell exactly the rest at exactly that price with that budget.
  const q = gm.quoteBuy(gm.reservesOf(curveB), quote.budget, fresh.feeBps);
  assert.ok(q.completes && q.tokensOut === quote.tokensOut && q.solToCurve + q.fee === quote.total);
  assert.ok(transactionSize(curveB.creator, ixs) <= MAX_TRANSACTION_BYTES);

  // Refusals.
  assert.equal(planBuyOut({ ...input, wallet: Keypair.generate().publicKey }).ok, false);
  assert.equal(planBuyOut({ ...input, maxCost: quote.budget - 1n }).ok, false);
  assert.equal(planBuyOut({ ...input, maxCost: quote.budget }).ok, true);
  const s = snap(gm.launchpadConfigAddress(CLUSTER), LAUNCHPAD_ID, fromHex(vectorByLabel('fresh: 1% fee, 0.25 SOL migration fee, tier 0, fee recipient handed over, guardian set').data));
  assert.equal(planBuyOut({ ...input, config: gm.decodeLaunchpadConfig(editConfig(s, { paused: true, pausedAt: now - 1n }).data) }).ok, false);
  assert.equal(planBuyOut({ ...input, config: gm.decodeLaunchpadConfig(editConfig(s, { graduationHoldUntil: now + 1n }).data) }).ok, false);
  const soldOut = gm.decodeBondingCurve(editCurve(curveSnap(vectorByLabel('B: after one purchase').data), { realTokenReserves: 0n, complete: true, completedAt: now }).data);
  assert.equal(planBuyOut({ ...input, curve: soldOut }).ok, false);
  // Without a market, or close to the deadline: no settle in the transaction (the crank settles).
  const noMarket = planBuyOut({ ...input, market: null, marketPositions: [] });
  assert.ok(noMarket.ok && noMarket.settleState === null && noMarket.instructions.length === 3);
  const t = gm.marketTimes(curveB.createdAt);
  const nearDeadline = planBuyOut({ ...input, now: t.deadline - 60n });
  assert.ok(nearDeadline.ok && nearDeadline.settleState === null);
  // B is an old token (created before OLD_LIMIT_BEFORE): after its 24 hours a buy-out ends
  // the market as NO (the sell-out is too late): settle records 2.
  assert.equal(gm.outcomeSeconds(curveB.createdAt), gm.OLD_OUTCOME_SECONDS);
  const late = planBuyOut({ ...input, now: t.settleNoFrom + 3_600n });
  assert.ok(late.ok && late.settleState === gm.STATE_NO_WON);
});

test('buy-out rule (E-4): refused, saying which wallet, when any other wallet has a position in the market', () => {
  // A real position from the sandbox: bettor 3 of market B, NO only.
  const strangerBytes = fromHex(vectorByLabel('B bettor 3: NO only').data);
  const stranger = gm.decodePosition(strangerBytes);
  assert.ok(stranger.market.equals(marketBAddress) && !stranger.owner.equals(curveB.creator));
  const strangerRead: MarketPosition = { address: gm.positionAddress(CLUSTER, marketBAddress, stranger.owner), position: stranger };
  const both: gm.Market = { ...ownMarket, yesPool: DEMO_BET + stranger.yesAmount, noPool: DEMO_BET + stranger.noAmount };
  const refused = planBuyOut(buyOutInput({ market: both, marketPositions: [ownPosition, strangerRead] }));
  assert.ok(!refused.ok);
  assert.match(refused.reason, new RegExp(`wallet ${stranger.owner.toBase58()} holds a position in this market`));
  // Even when the stranger is the only bettor.
  const theirsOnly = planBuyOut(buyOutInput({ market: { ...ownMarket, yesPool: stranger.yesAmount, noPool: stranger.noAmount }, marketPositions: [strangerRead] }));
  assert.ok(!theirsOnly.ok && /holds a position/.test(theirsOnly.reason));
  // A read that missed a position (the market's pools hold more than the positions read) is refused too.
  const missed = planBuyOut(buyOutInput({ market: both, marketPositions: [ownPosition] }));
  assert.ok(!missed.ok && /cannot be ruled out/.test(missed.reason), missed.ok ? '' : missed.reason);
  const golden = planBuyOut(buyOutInput({ market: marketB, marketPositions: [] }));
  assert.ok(!golden.ok && /cannot be ruled out/.test(golden.reason));
  // A position account that is not at its derived address, or of another market, is not trusted.
  const moved = planBuyOut(buyOutInput({ marketPositions: [{ ...ownPosition, address: Keypair.generate().publicKey }] }));
  assert.ok(!moved.ok && /not a position of this market/.test(moved.reason));
  // The same market is accepted when the wallets that hold the positions are allowed
  // (the scripted run's own bettors).
  assert.equal(planBuyOut(buyOutInput({ market: both, marketPositions: [ownPosition, strangerRead], allowedOwners: [curveB.creator, stranger.owner] })).ok, true);
  assert.equal(strangerStake(CLUSTER, curveB.mint, ownMarket, [ownPosition], [curveB.creator]), null);
});

test('buy-out rule (E-4): the positions are read from the chain with a filter on the market, then checked again', () => {
  const strangerBytes = fromHex(vectorByLabel('B bettor 3: NO only').data);
  const stranger = gm.decodePosition(strangerBytes);
  const filters = marketPositionFilters(marketBAddress);
  assert.equal(matchesFilters(strangerBytes, filters), true);
  assert.equal(matchesFilters(strangerBytes, marketPositionFilters(gm.marketAddress(CLUSTER, curveA.mint))), false);
  assert.equal(matchesFilters(fromHex(vectorByLabel('B: open, both sides').data), filters), false, 'a market is not a position');
  const address = gm.positionAddress(CLUSTER, marketBAddress, stranger.owner);
  const read = marketPositions(CLUSTER, marketBAddress, [
    snap(address, gm.graduationMarketsProgramId(CLUSTER), strangerBytes),
    snap(Keypair.generate().publicKey, LAUNCHPAD_ID, strangerBytes), // not this program's account
    snap(Keypair.generate().publicKey, gm.graduationMarketsProgramId(CLUSTER), new Uint8Array(gm.POSITION_SIZE)), // not a position
  ]);
  assert.equal(read.length, 1);
  assert.ok(read[0]?.address.equals(address));
});

// A Raydium pool as migrate leaves it, written byte by byte (offsets of the kit's raydium.rs).
function pool(mint: PublicKey, over: { status?: number; openTime?: bigint; creatorFee?: boolean } = {}) {
  const wsol = new PublicKey(gm.WELL_KNOWN.wsolMint);
  const [m0, m1] = Buffer.compare(Buffer.from(mint.toBytes()), Buffer.from(wsol.toBytes())) < 0 ? [mint, wsol] : [wsol, mint];
  const ammConfig = gm.raydiumAmmConfigAddress(CLUSTER, 0);
  const pools = gm.raydiumPoolAddresses(CLUSTER, mint);
  const tokenProgram = new PublicKey(gm.WELL_KNOWN.tokenProgram);
  let d: Uint8Array = new Uint8Array(POOL_STATE_SIZE);
  d = withBytes(d, 0, POOL_STATE_DISCRIMINATOR);
  d = withBytes(d, 8, ammConfig.toBytes());
  const v0 = m0.equals(mint) ? pools.poolTokenVault : pools.poolWsolVault;
  const v1 = m0.equals(mint) ? pools.poolWsolVault : pools.poolTokenVault;
  d = withBytes(d, 72, v0.toBytes());
  d = withBytes(d, 104, v1.toBytes());
  d = withBytes(d, 136, pools.lpMint.toBytes());
  d = withBytes(d, 168, m0.toBytes());
  d = withBytes(d, 200, m1.toBytes());
  d = withBytes(d, 232, tokenProgram.toBytes());
  d = withBytes(d, 264, tokenProgram.toBytes());
  d = withBytes(d, 296, pools.observation.toBytes());
  d = withInt(d, 329, 1, BigInt(over.status ?? 0));
  d = withInt(d, 373, 8, over.openTime ?? 1_000n);
  d = withInt(d, 390, 1, over.creatorFee === true ? 1n : 0n);
  let c: Uint8Array = new Uint8Array(AMM_CONFIG_SIZE);
  c = withBytes(c, 0, AMM_CONFIG_DISCRIMINATOR);
  c = withInt(c, 12, 8, 2_500n);
  const raydium = gm.raydiumProgramId(CLUSTER);
  return {
    pools, ammConfig,
    pool: snap(pools.poolState, raydium, d),
    config: snap(ammConfig, raydium, c),
  };
}

function tokenAccount(address: PublicKey, mint: PublicKey, owner: PublicKey, amount: bigint) {
  let d: Uint8Array = new Uint8Array(165);
  d = withBytes(d, 0, mint.toBytes());
  d = withBytes(d, 32, owner.toBytes());
  d = withInt(d, 64, 8, amount);
  return snap(address, new PublicKey(gm.WELL_KNOWN.tokenProgram), d);
}

test('pool sale: Raydium\'s swap formula, a 1% limit, wSOL created, swapped into and closed', () => {
  // Known Anchor discriminators of Raydium CPMM.
  assert.equal(hex(SWAP_BASE_INPUT_DISCRIMINATOR), '8fbe5adac41e33de');
  assert.equal(hex(POOL_STATE_DISCRIMINATOR), 'f7ede3f5d7c3de46');
  assert.equal(hex(AMM_CONFIG_DISCRIMINATOR), 'daf42168cbcb2b6f');
  const me = Keypair.generate().publicKey;
  const mint = Keypair.generate().publicKey;
  const p = pool(mint);
  const tokens = 380_000_000_000_000n;
  const poolTokens = 206_900_000_000_000n;
  const poolSol = 84_000_000_000n;
  const input: PoolSaleInput = {
    cluster: CLUSTER, now: 1_001n, wallet: me, mint, pool: p.pool, ammConfig: p.config,
    tokenVault: tokenAccount(p.pools.poolTokenVault, mint, gm.raydiumAuthorityAddress(CLUSTER), poolTokens),
    wsolVault: tokenAccount(p.pools.poolWsolVault, new PublicKey(gm.WELL_KNOWN.wsolMint), gm.raydiumAuthorityAddress(CLUSTER), poolSol),
    walletTokens: tokenAccount(gm.associatedTokenAddress(me, mint), mint, me, tokens),
    slippageBps: 100,
  };
  const plan = planPoolSale(input);
  assert.ok(plan.ok, plan.ok ? '' : plan.reason);
  const fee = (tokens * 2_500n + 999_999n) / 1_000_000n;
  const expected = ((tokens - fee) * poolSol) / (poolTokens + tokens - fee);
  assert.equal(plan.quotedLamports, expected);
  assert.equal(quoteSwapBaseInput(tokens, poolTokens, poolSol, 2_500n), expected);
  assert.equal(plan.minLamports, expected - (expected * 100n) / 10_000n);
  assert.equal(plan.tokensIn, tokens);
  const [create, swap, close] = plan.instructions;
  assert.ok(create !== undefined && swap !== undefined && close !== undefined);
  const wsolAccount = gm.associatedTokenAddress(me, new PublicKey(gm.WELL_KNOWN.wsolMint));
  assert.ok(create.keys[1]?.pubkey.equals(wsolAccount));
  assert.ok(swap.programId.equals(gm.raydiumProgramId(CLUSTER)));
  assert.equal(hex(new Uint8Array(swap.data)), `8fbe5adac41e33de${hex(u64(tokens))}${hex(u64(plan.minLamports))}`);
  const want = [
    [me, true, false], [gm.raydiumAuthorityAddress(CLUSTER), false, false], [p.ammConfig, false, false], [p.pools.poolState, false, true],
    [gm.associatedTokenAddress(me, mint), false, true], [wsolAccount, false, true], [p.pools.poolTokenVault, false, true], [p.pools.poolWsolVault, false, true],
    [new PublicKey(gm.WELL_KNOWN.tokenProgram), false, false], [new PublicKey(gm.WELL_KNOWN.tokenProgram), false, false], [mint, false, false],
    [new PublicKey(gm.WELL_KNOWN.wsolMint), false, false], [p.pools.observation, false, true],
  ] as const;
  assert.equal(swap.keys.length, want.length);
  want.forEach(([k, s, w], i) => {
    assert.ok(swap.keys[i]?.pubkey.equals(k), `swap account ${i}`);
    assert.equal(swap.keys[i]?.isSigner, s);
    assert.equal(swap.keys[i]?.isWritable, w);
  });
  assert.deepEqual(close.keys.map((k) => k.pubkey.toBase58()), [wsolAccount.toBase58(), me.toBase58(), me.toBase58()]);
  assert.equal(hex(new Uint8Array(close.data)), '09');

  // Refusals.
  assert.equal(planPoolSale({ ...input, now: 999n }).ok, false);
  assert.equal(planPoolSale({ ...input, pool: pool(mint, { status: 4 }).pool }).ok, false);
  assert.equal(planPoolSale({ ...input, pool: pool(mint, { creatorFee: true }).pool }).ok, false);
  assert.equal(planPoolSale({ ...input, pool: { ...p.pool, address: Keypair.generate().publicKey } }).ok, false);
  assert.equal(planPoolSale({ ...input, pool: null }).ok, false);
  assert.equal(planPoolSale({ ...input, walletTokens: null }).ok, false);
  assert.equal(planPoolSale({ ...input, walletTokens: tokenAccount(gm.associatedTokenAddress(me, mint), mint, me, 0n) }).ok, false);
  assert.equal(planPoolSale({ ...input, ammConfig: { ...p.config, owner: LAUNCHPAD_ID } }).ok, false);
  assert.equal(planPoolSale({ ...input, mint: Keypair.generate().publicKey }).ok, false);
});

function u64(v: bigint): Uint8Array {
  return withInt(new Uint8Array(8), 0, 8, v);
}
