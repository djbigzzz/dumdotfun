// The market and curve arithmetic against the numbers DESIGN.md writes down, and the
// refusals of inputs that are not amounts. The sandbox-backed proof is golden.test.ts.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PublicKey } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';

const SOL = 1_000_000_000n;
const mint = new PublicKey('6rYUbLf7XdhJtFZbqiFM6p5rTPGvetjHDnLdx48snqTT');

function market(over: Partial<gm.Market> = {}): gm.Market {
  return {
    mint, createdAt: 1_000_000n, yesPool: 0n, noPool: 0n, paidOut: 0n, settledAt: 0n, state: 0, bump: 255,
    halfSoldSeen: false, haltSeen: false, ...over,
  };
}

function position(yesAmount: bigint, noAmount: bigint): gm.Position {
  return { market: mint, owner: mint, yesAmount, noAmount, bump: 255 };
}

test('DESIGN.md 2.7: 0.15 SOL on YES, pools 0.6 / 0.4, YES wins: 0.25 SOL', () => {
  assert.equal(gm.claimAmount(gm.STATE_YES_WON, 150_000_000n, 0n, 600_000_000n, 400_000_000n), 250_000_000n);
  assert.equal(gm.claimAmount(gm.STATE_NO_WON, 150_000_000n, 0n, 600_000_000n, 400_000_000n), 0n);
  assert.equal(gm.claimAmount(gm.STATE_CANCELLED_ONE_SIDED, 150_000_000n, 20_000_000n, 600_000_000n, 400_000_000n), 170_000_000n);
  assert.equal(gm.claimAmount(gm.STATE_CANCELLED_HALTED, 150_000_000n, 20_000_000n, 600_000_000n, 400_000_000n), 170_000_000n);
});

test('the lifecycle numbers: pools 0.37 / 0.41, YES won', () => {
  const m = market({ state: 1, yesPool: 370_000_000n, noPool: 410_000_000n });
  assert.equal(gm.claimAmountOf(m, position(250_000_000n, 0n)), 527_027_027n);
  assert.equal(gm.claimAmountOf(m, position(90_000_000n, 0n)), 189_729_729n);
  assert.equal(gm.claimAmountOf(m, position(30_000_000n, 70_000_000n)), 63_243_243n);
  assert.equal(gm.claimAmountOf(m, position(0n, 200_000_000n)), 0n);
});

test('the payout shown before a bet, and what the money says', () => {
  // "0.1 SOL on YES pays about 0.16 SOL if YES wins" with YES 0.5 and NO 0.3 before.
  const m = market({ yesPool: 500_000_000n, noPool: 300_000_000n });
  assert.equal(gm.payoutIfWins(m, null, gm.SIDE_YES, 100_000_000n), 150_000_000n);
  assert.equal(gm.payoutIfWins(m, null, gm.SIDE_NO, 100_000_000n), 225_000_000n);
  // An existing position counts, and its other side is lost.
  assert.equal(gm.payoutIfWins(m, position(50_000_000n, 20_000_000n), gm.SIDE_YES, 0n), 80_000_000n);
  // A first bet on an empty market pays back the stake only (no other side yet).
  assert.equal(gm.payoutIfWins(null, null, gm.SIDE_YES, 100_000_000n), 100_000_000n);
  assert.equal(gm.yesShareBps(m), 6_250n);
  assert.equal(gm.yesShareBps(market({ yesPool: 380_000_000n, noPool: 620_000_000n })), 3_800n);
  assert.equal(gm.yesShareBps(market({ yesPool: 1n })), null);
  assert.equal(gm.yesShareBps(null), null);
});

test('room left for a wallet', () => {
  assert.deepEqual(gm.roomLeft(null, null, gm.SIDE_YES), { room: 250_000_000n, sideRoom: SOL, walletRoom: 250_000_000n, sideFull: false, canBet: true });
  const m = market({ yesPool: 995_000_000n, noPool: 100_000_000n });
  assert.deepEqual(gm.roomLeft(m, null, gm.SIDE_YES), { room: 5_000_000n, sideRoom: 5_000_000n, walletRoom: 250_000_000n, sideFull: true, canBet: false });
  assert.deepEqual(gm.roomLeft(m, position(0n, 245_000_000n), gm.SIDE_NO), { room: 5_000_000n, sideRoom: 900_000_000n, walletRoom: 5_000_000n, sideFull: false, canBet: false });
  assert.equal(gm.roomLeft(market({ yesPool: SOL }), null, gm.SIDE_YES).room, 0n);
  assert.throws(() => gm.roomLeft(m, null, 0), RangeError);
  // Both caps broken at once: the side cap is checked first, as in the program.
  const full = market({ createdAt: 1_000_000n, yesPool: SOL, noPool: SOL });
  const curve = { mint, createdAt: 1_000_000n, completedAt: 0n, realTokenReserves: gm.CURVE_SUPPLY } as gm.BondingCurve;
  const config = { pausedAt: 0n, graduationHoldUntil: 0n } as gm.LaunchpadConfig;
  const input = { market: full, position: position(gm.WALLET_SIDE_CAP, 0n), curve, config, now: 1_000_000n, side: gm.SIDE_YES, amount: gm.MIN_BET };
  assert.equal(gm.checkBetRules(input)?.code, 6009);
  assert.equal(gm.checkBetRules({ ...input, market: market({ createdAt: 1_000_000n }) })?.code, 6010);
  assert.equal(gm.checkBetRules({ ...input, side: 0 })?.code, 6000);
  assert.equal(gm.checkBetRules({ ...input, amount: gm.MIN_BET - 1n })?.code, 6001);
  assert.equal(gm.checkBetRules({ ...input, market: null, position: null }), null);
});

test('exit_loss: the "every fee zero" column of DESIGN.md 2.10', () => {
  // A curve that reached each point by purchases only: (S + 30 SOL) x (R + 279.9M) = k.
  const k = gm.VIRTUAL_SOL_OFFSET * (gm.CURVE_SUPPLY + gm.VIRTUAL_TOKEN_OFFSET);
  const rows: [bigint, bigint][] = [
    [793_100_000n, 17_588n],
    [396_550_000n, 11_558n],
    [200_000_000n, 6_147n],
    [100_000_000n, 2_574n],
    [84_000_000n, 2_001n],
    [20_000_000n, 177n],
  ];
  for (const [millionths, milliSol] of rows) {
    const realToken = millionths * 1_000_000n;
    const realSol = k / (realToken + gm.VIRTUAL_TOKEN_OFFSET) - gm.VIRTUAL_SOL_OFFSET;
    const { cost, back, loss } = gm.exitLoss({ realSol, realToken });
    assert.equal(loss, cost - back);
    assert.equal((loss + 500_000n) / 1_000_000n, milliSol, `${millionths} tokens left`);
  }
  // A new curve: the buyer pays exactly the kit's FULL_CURVE_COST.
  assert.deepEqual(gm.exitLoss(gm.initialReserves()), { cost: 85_005_359_057n, back: 67_417_750_268n, loss: 17_587_608_789n });
  assert.deepEqual(gm.exitLoss({ realSol: 85_005_359_057n, realToken: 0n }), { cost: 0n, back: 0n, loss: 0n });
});

test('the curve refuses what the launchpad refuses, and inputs that are not amounts', () => {
  const r = gm.initialReserves();
  const kind = (fn: () => unknown, expected: gm.CurveErrorKind, code: number): void => {
    assert.throws(fn, (e: unknown) => e instanceof gm.CurveError && e.kind === expected && e.code === code, expected);
  };
  kind(() => gm.quoteBuy(r, SOL, 201), 'FeeTooHigh', 6004);
  kind(() => gm.quoteBuy(r, 0n, 100), 'ZeroAmount', 6010);
  kind(() => gm.quoteBuy(r, 1n, 100), 'AmountTooSmall', 6011);
  kind(() => gm.quoteBuy({ realSol: 0n, realToken: 0n }, SOL, 100), 'CurveComplete', 6013);
  kind(() => gm.quoteBuy({ realSol: 0n, realToken: gm.CURVE_SUPPLY + 1n }, SOL, 100), 'InvalidState', 6018);
  kind(() => gm.quoteBuy({ realSol: gm.U64_MAX, realToken: 1n }, SOL, 100), 'Overflow', 6017);
  kind(() => gm.quoteSell(r, 1_000_000n, 100), 'InsufficientReserves', 6016);
  kind(() => gm.quoteSell({ realSol: SOL, realToken: 0n }, gm.CURVE_SUPPLY + 1n, 0), 'InsufficientReserves', 6016);
  kind(() => gm.quoteSell({ realSol: SOL, realToken: 1n }, gm.U64_MAX, 0), 'Overflow', 6017);
  kind(() => gm.quoteBuyRest({ realSol: 0n, realToken: 0n }, 100), 'CurveComplete', 6013);
  for (const bad of [-1n, gm.U64_MAX + 1n, 1 as unknown as bigint]) {
    assert.throws(() => gm.quoteBuy(r, bad, 100), RangeError);
    assert.throws(() => gm.quoteSell(r, bad, 100), RangeError);
    assert.throws(() => gm.quoteBuy({ realSol: bad, realToken: 1n }, SOL, 100), RangeError);
    assert.throws(() => gm.minOut(bad, 100), RangeError);
  }
  for (const bps of [-1, 1.5, 10_001, Number.NaN]) assert.throws(() => gm.minOut(SOL, bps), RangeError);
  assert.throws(() => gm.quoteBuy(r, SOL, 1.5), RangeError);
  assert.equal(gm.minOut(SOL), 990_000_000n);
  // 1% of 199 is 1.99: the slippage amount is rounded down to 1, so the limit is 198.
  assert.equal(gm.minOut(199n, 100), 198n, 'the slippage amount is rounded down');
});

test('the payout arithmetic refuses numbers the program never stores', () => {
  const err = (fn: () => unknown, kind: gm.PayoutErrorKind): void => {
    assert.throws(fn, (e: unknown) => e instanceof gm.PayoutError && e.kind === kind, kind);
  };
  err(() => gm.claimAmount(gm.STATE_OPEN, 1n, 0n, 1n, 1n), 'NotSettled');
  err(() => gm.claimAmount(5, 1n, 0n, 1n, 1n), 'NotSettled');
  err(() => gm.claimAmount(gm.STATE_YES_WON, 2n, 0n, 1n, 1n), 'Inconsistent');
  err(() => gm.claimAmount(gm.STATE_NO_WON, 0n, 2n, 1n, 1n), 'Inconsistent');
  err(() => gm.claimAmount(gm.STATE_CANCELLED_ONE_SIDED, gm.U64_MAX, gm.U64_MAX, gm.U64_MAX, gm.U64_MAX), 'Overflow');
  err(() => gm.winnerPayout(gm.U64_MAX, gm.U64_MAX, gm.U64_MAX), 'Overflow');
  assert.equal(gm.winnerPayout(0n, 0n, SOL), 0n);
  assert.throws(() => gm.claimAmount(gm.STATE_YES_WON, -1n, 0n, 1n, 1n), RangeError);
});

test('settle at the edges of DESIGN.md 2.9', () => {
  // Created long before OLD_LIMIT_BEFORE: an old token, so its limit is 24 hours.
  const created = 1_000_000n;
  assert.equal(gm.outcomeSeconds(created), gm.OLD_OUTCOME_SECONDS);
  const deadline = created + gm.outcomeSeconds(created);
  const config = { pausedAt: 0n, graduationHoldUntil: 0n } as gm.LaunchpadConfig;
  const curve = (completedAt: bigint, realTokenReserves = 0n) =>
    ({ mint, createdAt: created, completedAt, realTokenReserves }) as gm.BondingCurve;
  const twoSided = market({ createdAt: created, yesPool: SOL, noPool: SOL });
  const settle = (c: gm.BondingCurve, now: bigint, m: gm.Market = twoSided, cfg: gm.LaunchpadConfig = config) =>
    gm.settleOutcome({ market: m, curve: c, config: cfg, now });
  // A sell-out one second before the deadline is YES, at the deadline it is NO.
  assert.deepEqual(settle(curve(deadline - 1n), deadline), { accepted: true, state: gm.STATE_YES_WON });
  assert.deepEqual(settle(curve(deadline), deadline + 59n).accepted, false);
  assert.deepEqual(settle(curve(deadline), deadline + 60n), { accepted: true, state: gm.STATE_NO_WON });
  // No sell-out: TooEarly until the deadline plus 60 seconds, then NO.
  const open = curve(0n, gm.MIN_TOKENS_LEFT);
  const tooEarly = settle(open, deadline + 59n);
  assert.ok(!tooEarly.accepted && tooEarly.refusal.code === 6011);
  assert.deepEqual(settle(open, deadline + 60n), { accepted: true, state: gm.STATE_NO_WON });
  // A halt cancels a NO but never a YES.
  const held = { ...config, graduationHoldUntil: created + 1n };
  assert.deepEqual(settle(open, deadline + 60n, twoSided, held), { accepted: true, state: gm.STATE_CANCELLED_HALTED });
  assert.deepEqual(settle(curve(created + 10n), created + 20n, twoSided, held), { accepted: true, state: gm.STATE_YES_WON });
  // One side only: cancelled once betting is over, also before any result.
  const oneSided = market({ createdAt: created, yesPool: SOL });
  assert.equal(settle(open, created + gm.BETTING_SECONDS - 1n, oneSided).accepted, false);
  assert.deepEqual(settle(open, created + gm.BETTING_SECONDS, oneSided), { accepted: true, state: gm.STATE_CANCELLED_ONE_SIDED });
  assert.deepEqual(settle(curve(created + 10n), created + 20n, oneSided), { accepted: true, state: gm.STATE_CANCELLED_ONE_SIDED });
  // A curve of another mint, or with another creation time, is refused as the program does.
  const stranger = { ...curve(0n, gm.MIN_TOKENS_LEFT), mint: new PublicKey('AeeEyAgNAjs69JiGdnrwq4QCmQKsoiBTbfh96Nd7MccT') };
  const wrongMint = settle(stranger, deadline + 60n);
  assert.ok(!wrongMint.accepted && wrongMint.refusal.code === 6002);
  const wrongTime = settle({ ...open, createdAt: created + 1n }, deadline + 60n);
  assert.ok(!wrongTime.accepted && wrongTime.refusal.code === 6015);
  // Betting: exactly half left is open, one base unit fewer is closed.
  const view = (left: bigint) => ({ market: twoSided, curve: curve(0n, left), config, now: created });
  assert.deepEqual(gm.bettingStatus(view(gm.MIN_TOKENS_LEFT)), { open: true });
  assert.equal(gm.bettingStatus(view(gm.MIN_TOKENS_LEFT - 1n)).open, false);
  const otherMint = gm.bettingStatus({ ...view(gm.MIN_TOKENS_LEFT), curve: stranger });
  assert.ok(!otherMint.open && otherMint.refusal.code === 6002);
});

test('times and halts', () => {
  // Created at 1,000 seconds, long before OLD_LIMIT_BEFORE: an old token, its limit is still 24 hours.
  assert.deepEqual(gm.marketTimes(1_000n), { bettingClosesAt: 22_600n, deadline: 87_400n, settleNoFrom: 87_460n });
  const config = { pausedAt: 0n, graduationHoldUntil: 0n, paused: false, resumeAt: 0n } as gm.LaunchpadConfig;
  assert.equal(gm.showsHalt(config, 100n), false);
  assert.equal(gm.showsHalt({ ...config, pausedAt: 100n }, 100n), true);
  assert.equal(gm.showsHalt({ ...config, pausedAt: 99n }, 100n), false);
  assert.equal(gm.showsHalt({ ...config, graduationHoldUntil: 100n }, 100n), false);
  assert.equal(gm.showsHalt({ ...config, graduationHoldUntil: 101n }, 100n), true);
  assert.equal(gm.isLaunchpadPaused({ ...config, paused: true, pausedAt: 100n }, 100n + gm.MAX_PAUSE_SECONDS - 1n), true);
  assert.equal(gm.isLaunchpadPaused({ ...config, paused: true, pausedAt: 100n }, 100n + gm.MAX_PAUSE_SECONDS), false);
  assert.equal(gm.isLaunchpadPaused({ ...config, resumeAt: 200n }, 199n), true);
  assert.equal(gm.isLaunchpadPaused({ ...config, resumeAt: 200n }, 200n), false);
  assert.equal(gm.graduationsOnHold({ ...config, graduationHoldUntil: 200n }, 199n), true);
  assert.equal(gm.graduationsOnHold({ ...config, graduationHoldUntil: 200n }, 200n), false);
});

test('the launchpad builders refuse what the launchpad would refuse, and trades without a limit', () => {
  const user = new PublicKey('AeeEyAgNAjs69JiGdnrwq4QCmQKsoiBTbfh96Nd7MccT');
  const base = { cluster: 'devnet' as const, creator: user, mint, name: 'Name', symbol: 'SYM', uri: '' };
  assert.doesNotThrow(() => gm.buildCreateTokenInstruction(base));
  assert.doesNotThrow(() => gm.buildCreateTokenInstruction({ ...base, name: 'x'.repeat(32), symbol: 'y'.repeat(10), uri: 'z'.repeat(200) }));
  for (const over of [{ name: '' }, { name: 'x'.repeat(33) }, { name: '\u{1F680}'.repeat(9) }, { symbol: '' }, { symbol: 'y'.repeat(11) }, { uri: 'z'.repeat(201) }]) {
    assert.throws(() => gm.buildCreateTokenInstruction({ ...base, ...over }), RangeError, JSON.stringify(over));
  }
  const trade = { cluster: 'devnet' as const, mint };
  assert.throws(() => gm.buildBuyInstructions({ ...trade, buyer: user, solIn: SOL, minTokensOut: 0n }), RangeError);
  assert.equal(gm.buildBuyInstructions({ ...trade, buyer: user, solIn: SOL, minTokensOut: 0n, allowNoLimit: true }).length, 2);
  assert.throws(() => gm.buildBuyInstructions({ ...trade, buyer: user, solIn: 0n, minTokensOut: 1n }), RangeError);
  assert.throws(() => gm.buildSellInstruction({ ...trade, seller: user, tokensIn: 1n, minSolOut: 0n }), RangeError);
  assert.throws(() => gm.buildSellInstruction({ ...trade, seller: user, tokensIn: 0n, minSolOut: 1n }), RangeError);
  assert.throws(() => gm.buildInitializeInstruction({ cluster: 'devnet', authority: user, ammConfig: user, feeBps: 65_536, migrationFee: 0n }), RangeError);
  assert.throws(() => gm.buildInitializeInstruction({ cluster: 'devnet', authority: user, ammConfig: user, feeBps: 100, migrationFee: -1n }), RangeError);
});

test('the limit: 24 hours for a token created before OLD_LIMIT_BEFORE, 7 days from then on', () => {
  assert.equal(gm.OUTCOME_SECONDS, 604_800n);
  assert.equal(gm.OLD_OUTCOME_SECONDS, 86_400n);
  assert.equal(gm.OLD_LIMIT_BEFORE, 1_796_749_200n);
  const oldToken = gm.OLD_LIMIT_BEFORE - 1n; // created one second before the change
  const newToken = gm.OLD_LIMIT_BEFORE; // created at the change
  assert.equal(gm.outcomeSeconds(oldToken), 86_400n);
  assert.equal(gm.outcomeSeconds(newToken), 604_800n);
  assert.equal(gm.outcomeSeconds(newToken + 1n), 604_800n);
  assert.deepEqual(gm.marketTimes(oldToken), {
    bettingClosesAt: oldToken + 21_600n, deadline: oldToken + 86_400n, settleNoFrom: oldToken + 86_460n,
  });
  assert.deepEqual(gm.marketTimes(newToken), {
    bettingClosesAt: newToken + 21_600n, deadline: newToken + 604_800n, settleNoFrom: newToken + 604_860n,
  });

  // The same two-sided market and the same sell-out, 2 days after creation: NO for an old
  // token (its 24 hours were over), YES for a new one (inside its 7 days).
  const config = { pausedAt: 0n, graduationHoldUntil: 0n } as gm.LaunchpadConfig;
  const at = (created: bigint, completedAt: bigint, now: bigint, realTokenReserves = 0n) => gm.settleOutcome({
    market: market({ createdAt: created, yesPool: SOL, noPool: SOL }),
    curve: { mint, createdAt: created, completedAt, realTokenReserves } as gm.BondingCurve,
    config,
    now,
  });
  const twoDays = 2n * 86_400n;
  assert.deepEqual(at(oldToken, oldToken + twoDays, oldToken + twoDays), { accepted: true, state: gm.STATE_NO_WON });
  assert.deepEqual(at(newToken, newToken + twoDays, newToken + twoDays), { accepted: true, state: gm.STATE_YES_WON });
  // Around each deadline: a sell-out one second before it is YES, at it NO.
  for (const created of [oldToken, newToken]) {
    const { deadline } = gm.marketTimes(created);
    assert.deepEqual(at(created, deadline - 1n, deadline), { accepted: true, state: gm.STATE_YES_WON });
    assert.equal(at(created, deadline, deadline + 59n).accepted, false);
    assert.deepEqual(at(created, deadline, deadline + 60n), { accepted: true, state: gm.STATE_NO_WON });
  }
  // No sell-out: the old token is NO at 24 hours plus 60 seconds; the new one is still too
  // early then, and until 7 days plus 59 seconds.
  const left = gm.MIN_TOKENS_LEFT;
  assert.equal(at(oldToken, 0n, oldToken + 86_459n, left).accepted, false);
  assert.deepEqual(at(oldToken, 0n, oldToken + 86_460n, left), { accepted: true, state: gm.STATE_NO_WON });
  const early = at(newToken, 0n, newToken + 86_460n, left);
  assert.ok(!early.accepted && early.refusal.code === 6011);
  const late = at(newToken, 0n, newToken + 604_859n, left);
  assert.ok(!late.accepted && late.refusal.code === 6011);
  assert.deepEqual(at(newToken, 0n, newToken + 604_860n, left), { accepted: true, state: gm.STATE_NO_WON });
});
