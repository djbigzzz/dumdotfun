// The panel's numbers and words for an open, a one-sided, a marked and each settled market,
// from the account bytes the sandbox recorded (../client/golden).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as gm from '../../client/gradmarket.ts';
import { buildPanel, costFacts, costLines, feeProblem, limitWords, lockLine, marketLabel, oldLimitNote, payoutTimes, quoteBet, quoteBetText, ruleText, WALLET_NOT_READ } from '../src/logic/panel.ts';
import { utcMoment } from '../src/logic/format.ts';
import type { PanelInput, PanelWallet } from '../src/logic/panel.ts';
import type { Coin, PositionRow } from '../src/logic/snapshot.ts';
import {
  DEVNET_RENT,
  FRESH_CONFIG,
  account,
  allAccounts,
  coin,
  configOf,
  curveOf,
  fromHex,
  golden,
  marketOf,
  patchCurve,
  positionRowOf,
} from './helpers.ts';

// The golden coins were launched on 22 November 2026, before the change of 8 December 2026:
// they keep the 24-hour limit. `launchedAt` makes the same coin with a later launch.
const CREATED = 1_795_388_600n;
/** One hour after the change: a coin launched now has 7 days. */
const CREATED_LATER = gm.OLD_LIMIT_BEFORE + 3_600n;
const config = configOf(FRESH_CONFIG);
const RICH = 100_000_000_000n;

/** The same coin, launched at `createdAt` (a sell-out, if there was one, 5,000 seconds later). */
function launchedAt(c: Coin, createdAt: bigint): Coin {
  const curve = { ...c.curve, createdAt, completedAt: c.curve.completedAt === 0n ? 0n : createdAt + 5_000n };
  return { ...c, curve, market: c.market === null ? null : { ...c.market, createdAt } };
}

function input(c: Coin, now: bigint, wallet: PanelWallet | null = null, cfg: gm.LaunchpadConfig = config): PanelInput {
  return { coin: c, config: cfg, now, rent: DEVNET_RENT, wallet };
}

/** A curve of `market`'s mint, made from golden curve bytes. */
function curveFor(market: gm.Market, label = 'A: new, nothing bought'): gm.BondingCurve {
  return gm.decodeBondingCurve(patchCurve(fromHex(account(label).data), { mint: market.mint.toBytes(), createdAt: market.createdAt }));
}

test("the rule is the exact sentence of the design, with the coin's own limit", () => {
  assert.equal(gm.OLD_LIMIT_BEFORE, 1_796_749_200n); // 8 December 2026, 17:00:00 UTC
  assert.equal(new Date(Number(gm.OLD_LIMIT_BEFORE) * 1000).toISOString(), '2026-12-08T17:00:00.000Z');
  assert.equal(utcMoment(gm.OLD_LIMIT_BEFORE), '8 December 2026, 17:00 UTC'); // as the small print says it
  // A coin launched at or after the change has 7 days.
  assert.equal(limitWords(gm.OLD_LIMIT_BEFORE), '7 days');
  assert.equal(ruleText(gm.OLD_LIMIT_BEFORE), 'Believers win if the curve sells out within 7 days of launch.');
  assert.equal(ruleText(CREATED_LATER), 'Believers win if the curve sells out within 7 days of launch.');
  // A coin launched before it keeps the 24 hours it was launched with.
  assert.equal(limitWords(gm.OLD_LIMIT_BEFORE - 1n), '24 hours');
  assert.equal(ruleText(gm.OLD_LIMIT_BEFORE - 1n), 'Believers win if the curve sells out within 24 hours of launch.');
  assert.equal(ruleText(CREATED), 'Believers win if the curve sells out within 24 hours of launch.');
  // The card shows the rule of its own coin.
  const old = coin(curveOf('A: new, nothing bought'), null);
  assert.equal(buildPanel(input(old, CREATED + 60n)).rule, ruleText(CREATED));
  assert.equal(buildPanel(input(launchedAt(old, CREATED_LATER), CREATED_LATER + 60n)).rule, ruleText(CREATED_LATER));
});

test('a coin launched after the change: 7 days on the clock, and every sentence says 7 days', () => {
  // Open: betting still closes after 6 hours, the result is 7 days away.
  const fresh = launchedAt(coin(curveOf('A: new, nothing bought'), null), CREATED_LATER);
  const open = buildPanel(input(fresh, CREATED_LATER + 60n));
  assert.equal(open.phase, 'open');
  assert.equal(open.betsCloseIn, 21_540n);
  assert.equal(open.resultIn, 604_740n);

  // Never sold out: nothing can be recorded after 24 hours, only after 7 days and 60 seconds.
  const c = launchedAt(coin(curveOf('B: never sold out, after the 24 hours'), marketOf('B: open, both sides')), CREATED_LATER);
  const afterADay = buildPanel(input(c, CREATED_LATER + 86_400n + 60n));
  assert.equal(afterADay.phase, 'waiting');
  assert.equal(afterADay.statusLine, 'Waiting for the result.');
  assert.equal(afterADay.update, null);
  assert.equal(afterADay.resultIn, 518_340n);
  const early = buildPanel(input(c, CREATED_LATER + 604_800n + 59n));
  assert.equal(early.update, null);
  assert.equal(early.resultIn, 0n);
  const due = buildPanel(input(c, CREATED_LATER + 604_800n + 60n));
  assert.equal(due.statusLine, 'The 7 days are over. The result can be recorded now.');
  assert.deepEqual(due.update, { kind: 'settle', line: 'It will record that the 7 days passed without a sell-out: Doubters win.' });

  // A sell-out on day 6 still counts: Believers win. (For a coin with the old limit it would be too late.)
  const sellOut = CREATED_LATER + 6n * 86_400n;
  const lateButInTime = { ...c, curve: { ...c.curve, complete: true, completedAt: sellOut } };
  assert.deepEqual(buildPanel(input(lateButInTime, sellOut + 10n)).update, { kind: 'settle', line: 'It will record that the curve sold out in time: Believers win.' });
  const oldCoin = coin(curveOf('B: never sold out, after the 24 hours'), marketOf('B: open, both sides'));
  const tooLate = { ...oldCoin, curve: { ...oldCoin.curve, complete: true, completedAt: CREATED + 6n * 86_400n } };
  assert.deepEqual(buildPanel(input(tooLate, CREATED + 6n * 86_400n + 10n)).update, { kind: 'settle', line: 'It will record that the 24 hours passed without a sell-out: Doubters win.' });

  // Settled: the result sentences name the coin's own limit.
  const yesWon = launchedAt(coin(curveOf('A: migrated to Raydium'), marketOf('A: settled, YES won')), CREATED_LATER);
  assert.equal(buildPanel(input(yesWon, CREATED_LATER + 6_000n)).statusLine, 'Believers won: the curve sold out within 7 days of launch.');
  const noWon = launchedAt(coin(curveOf('B: never sold out, after the 24 hours'), marketOf('B: settled, NO won')), CREATED_LATER);
  assert.equal(buildPanel(input(noWon, CREATED_LATER + 604_900n)).statusLine, 'Doubters won: the curve did not sell out within 7 days of launch.');
});

test('open, nobody has bet: countdowns, room, the empty-market line, the costs of a first bet', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const p = buildPanel(input(c, CREATED + 60n));
  assert.equal(p.phase, 'open');
  assert.deepEqual(p.label, { kind: 'open', text: 'Open, no bets yet' });
  assert.equal(p.statusLine, 'Bets are open.');
  assert.equal(p.betsCloseIn, 21_540n);
  assert.equal(p.resultIn, 86_340n);
  assert.equal(p.progressBps, 0);
  assert.equal(p.yes.pool, 0n);
  assert.equal(p.no.pool, 0n);
  assert.equal(p.yes.room, 250_000_000n);
  assert.equal(p.yes.roomText, 'Believers: room for 0.25 SOL');
  assert.match(p.oneSidedLine ?? '', /^No bets yet\. A bet is refunded unless somebody takes the other side/);
  assert.match(p.oneSidedLine ?? '', /even with 0\.01 SOL/);
  assert.equal(p.moneyLine, null);
  assert.equal(p.forceLine, 'Buying the whole curve just to win this bet would lose about 17.5 SOL. This market can hold 2 SOL at most.');
  assert.equal(p.update, null);
  assert.equal(p.claim, null);
  assert.equal(p.position, null);

  const q = quoteBet(input(c, CREATED + 60n), gm.SIDE_YES, 50_000_000n);
  assert.equal(q.allowed, true);
  assert.equal(q.returns, 50_000_000n);
  assert.equal(q.line, 'If betting closed now, 0.05 SOL on Believers would be returned: nobody is on the other side yet.');
  // Devnet rent 2,575 per byte: a position of 89 bytes holds (128 + 89) x 2,575; the market
  // account costs the larger of its rent and the program's reserve of 1,670,400 lamports.
  assert.deepEqual(q.costs, { networkFee: 5_000n, positionDeposit: 558_775n, marketCost: 1_670_400n, total: 52_234_175n });
  assert.deepEqual(costLines(q.costs!), [
    'Network fee: 0.000005 SOL.',
    'Deposit for your position: 0.000558775 SOL. It comes back when you claim.',
    "First bet on this coin: 0.0016704 SOL for the market's account. It does not come back.",
  ]);
});

test('betting closes by the clock 6 hours after launch', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const last = buildPanel(input(c, CREATED + 21_599n));
  assert.equal(last.phase, 'open');
  assert.equal(last.betsCloseIn, 1n);
  const closed = buildPanel(input(c, CREATED + 21_600n));
  assert.equal(closed.phase, 'waiting');
  assert.deepEqual(closed.label, { kind: 'none', text: 'Closed, nobody bet' });
  assert.equal(closed.closedReason, 'Betting closed 6 hours after launch.');
  assert.equal(closed.betsCloseIn, null);
  assert.equal(closed.oneSidedLine, null);
  assert.equal(closed.forceLine, null);
  assert.equal(quoteBet(input(c, CREATED + 21_600n), gm.SIDE_YES, 50_000_000n).problem, 'Betting closed 6 hours after launch.');
});

test('open with bets on one side only: the line says what an empty side means', () => {
  const bettor = positionRowOf('A bettor 1: first bet, YES only');
  const c = coin(curveOf('A: new, nothing bought'), marketOf('A: open, one bet'), [bettor]);
  const p = buildPanel(input(c, CREATED + 120n));
  assert.equal(p.phase, 'open');
  assert.deepEqual(p.label, { kind: 'open', text: 'Open' });
  assert.equal(p.yes.pool, 250_000_000n);
  assert.equal(p.yes.wallets, 1);
  assert.equal(p.no.wallets, 0);
  assert.equal(
    p.oneSidedLine,
    'No Doubters yet. A bet on Believers is refunded unless a Doubter arrives before betting closes. If one does, even with 0.01 SOL, you lose your whole stake if the coin does not graduate.',
  );
  assert.equal(p.moneyLine, null);
  assert.equal(p.yesShareBps, null);

  // A new wallet takes the empty side with 0.05 SOL: it would win the whole 0.25 SOL.
  const q = quoteBet(input(c, CREATED + 120n), gm.SIDE_NO, 50_000_000n);
  assert.equal(q.allowed, true);
  assert.equal(q.returns, 300_000_000n);
  assert.equal(q.line, 'If betting closed now, 0.05 SOL on Doubters returns 0.3 SOL if Doubters win: your stake plus 0.25 SOL.');
  assert.equal(q.costs?.marketCost, 0n);
  assert.equal(q.costs?.positionDeposit, 558_775n);

  // The wallet that already staked 0.25 SOL on Believers.
  const owner = bettor.position.owner.toBase58();
  const mine = buildPanel(input(c, CREATED + 120n, { address: owner, balance: RICH }));
  assert.equal(mine.yes.room, 0n);
  assert.equal(mine.yes.roomText, 'Believers: your wallet has reached its 0.25 SOL');
  assert.equal(mine.no.room, 250_000_000n);
  assert.deepEqual(mine.position?.lines, [
    'You have 0.25 SOL on Believers.',
    'If betting closed now, your 0.25 SOL would be returned: one side has no bets.',
    'Your deposit of 0.00110236 SOL comes back when you claim.',
  ]);
  const again = quoteBet(input(c, CREATED + 120n, { address: owner, balance: RICH }), gm.SIDE_YES, 10_000_000n);
  assert.equal(again.allowed, false);
  assert.equal(again.problem, 'One wallet can stake 0.25 SOL per side. You have reached that on Believers.');
  const other = quoteBet(input(c, CREATED + 120n, { address: owner, balance: RICH }), gm.SIDE_NO, 10_000_000n);
  assert.equal(other.allowed, true);
  assert.equal(other.costs?.positionDeposit, 0n);
});

test('open with bets on both sides: what the money says, with the wallets, and what a bet returns', () => {
  const doubter = positionRowOf('B bettor 3: NO only');
  const c = coin(curveOf('B: after one purchase'), marketOf('B: open, both sides'), [doubter]);
  const p = buildPanel(input(c, CREATED + 300n));
  assert.equal(p.phase, 'open');
  assert.equal(p.yes.pool, 200_000_000n);
  assert.equal(p.no.pool, 250_000_000n);
  assert.equal(p.yesShareBps, 4444);
  assert.equal(p.moneyLine, '44.4% of the money is on Believers (0 wallets on Believers, 1 wallet on Doubters).');
  assert.equal(p.oneSidedLine, null);
  assert.equal(p.progressText, '4.3% of the curve is sold. 0.99 SOL is in the curve.');

  // 0.05 on Believers: 0.05 + 0.05 x 0.25 / (0.2 + 0.05) = 0.1 SOL.
  const yes = quoteBet(input(c, CREATED + 300n), gm.SIDE_YES, 50_000_000n);
  assert.equal(yes.returns, 100_000_000n);
  assert.equal(yes.line, 'If betting closed now, 0.05 SOL on Believers returns 0.1 SOL if Believers win: your stake plus 0.05 SOL.');
  // 0.05 on Doubters: 0.05 + floor(0.05 x 0.2 / 0.3) = 0.083333333 SOL, shown exactly.
  const no = quoteBet(input(c, CREATED + 300n), gm.SIDE_NO, 50_000_000n);
  assert.equal(no.returns, 83_333_333n);
  assert.equal(no.line, 'If betting closed now, 0.05 SOL on Doubters returns 0.083333333 SOL if Doubters win: your stake plus 0.033333333 SOL.');

  const mine = buildPanel(input(c, CREATED + 300n, { address: doubter.position.owner.toBase58(), balance: RICH }));
  assert.deepEqual(mine.position?.lines.slice(0, 2), [
    'You have 0.1 SOL on Doubters.',
    'If betting closed now: Believers win, you get 0 SOL. Doubters win, you get 0.18 SOL.',
  ]);
  assert.equal(mine.no.room, 150_000_000n);
});

test('"if betting closed now" equals what the sandbox really paid (golden predictions)', () => {
  interface Prediction {
    readonly amount: string;
    readonly label: string;
    readonly marketBefore: string;
    readonly observedClaim: string;
    readonly positionBefore: string | null;
    readonly side: number;
  }
  const predictions = golden<{ predictions: Prediction[] }>('market_rules.json').predictions;
  assert.ok(predictions.length >= 2);
  for (const row of predictions) {
    assert.equal(row.positionBefore, null, row.label);
    const market = gm.decodeMarket(fromHex(row.marketBefore));
    const c = coin(curveFor(market), market);
    const q = quoteBet(input(c, market.createdAt + 60n), row.side as gm.Side, BigInt(row.amount));
    assert.equal(q.allowed, true, row.label);
    assert.equal(q.returns, BigInt(row.observedClaim), row.label);
  }
});

test('a full side reads "Believers side full" and takes no bet', () => {
  const c = coin(curveOf('A: new, nothing bought'), marketOf('A: open, YES side exactly 1 SOL'));
  const p = buildPanel(input(c, CREATED + 600n));
  assert.equal(p.yes.full, true);
  assert.equal(p.yes.roomText, 'Believers side full');
  assert.equal(p.yes.room, 0n);
  assert.equal(p.no.full, false);
  assert.equal(p.moneyLine, '86.9% of the money is on Believers (0 wallets on Believers, 0 wallets on Doubters).');
  assert.equal(quoteBet(input(c, CREATED + 600n), gm.SIDE_YES, 10_000_000n).problem, 'Believers side full.');
  assert.equal(quoteBet(input(c, CREATED + 600n), gm.SIDE_NO, 10_000_000n).allowed, true);
});

test('a bet above the room left is refused with the room that is left', () => {
  const market = gm.decodeMarket(fromHex(golden<{ predictions: { marketBefore: string }[] }>('market_rules.json').predictions[0]!.marketBefore));
  const c = coin(curveFor(market), market);
  const q = quoteBet(input(c, CREATED + 60n), gm.SIDE_YES, 126_543_212n);
  assert.equal(q.allowed, false);
  assert.equal(q.problem, 'Each side is capped at 1 SOL. Believers can still take 0.126543211 SOL.');
});

test('curve under half, not yet recorded: betting is closed and "Update market" records it', () => {
  const c = coin(curveOf('A: half sold, just under half unsold'), marketOf('A: open, YES side exactly 1 SOL'));
  const p = buildPanel(input(c, CREATED + 900n));
  assert.equal(p.phase, 'waiting');
  assert.deepEqual(p.label, { kind: 'closed', text: 'Betting closed' });
  assert.equal(p.closedReason, 'More than half of the curve has been sold, so betting is closed.');
  assert.deepEqual(p.update, {
    kind: 'observe',
    line: 'It will record that more than half of the curve was sold. Betting on this coin then stays closed for good.',
  });
  assert.equal(p.betsCloseIn, null);
});

test('a marked market stays closed after the curve is back above half, and hides what the money says', () => {
  const c = coin(curveOf('A: back above half after a sale'), marketOf('A: open, half_sold_seen set'));
  const p = buildPanel(input(c, CREATED + 1_000n));
  assert.equal(p.phase, 'waiting');
  assert.equal(p.closedReason, 'More than half of the curve was sold at one point. That closed betting for good, even though holders have sold back since.');
  assert.equal(p.statusLine, 'Waiting for the result.');
  assert.equal(p.claimsLine, null);
  assert.equal(p.moneyLine, null);
  assert.equal(p.yesShareBps, null);
  assert.equal(p.update, null);
  assert.equal(p.resultIn, 85_400n);
  assert.equal(quoteBet(input(c, CREATED + 1_000n), gm.SIDE_NO, 10_000_000n).problem, 'More than half of the curve has been sold: betting is closed.');
});

test('sold out in time, not yet recorded: "Update market" will record that Believers win', () => {
  const curve = curveOf('A: sold out');
  const c = coin(curve, marketOf('A: open, half_sold_seen set'));
  const p = buildPanel(input(c, curve.completedAt + 1n));
  assert.equal(p.phase, 'waiting');
  assert.equal(p.statusLine, 'The curve sold out in time. The result can be recorded now.');
  assert.deepEqual(p.update, { kind: 'settle', line: 'It will record that the curve sold out in time: Believers win.' });
  assert.equal(p.resultIn, null);
  assert.equal(p.progressBps, 10_000);
  assert.equal(p.progressText, 'The curve is sold out.');
});

test('24 hours over without a sell-out: "Update market" will record that Doubters win', () => {
  const c = coin(curveOf('B: never sold out, after the 24 hours'), marketOf('B: open, both sides'));
  const early = buildPanel(input(c, CREATED + 86_400n + 59n));
  assert.equal(early.update, null);
  assert.equal(early.resultIn, 0n);
  const p = buildPanel(input(c, CREATED + 86_400n + 60n));
  assert.equal(p.statusLine, 'The 24 hours are over. The result can be recorded now.');
  assert.deepEqual(p.update, { kind: 'settle', line: 'It will record that the 24 hours passed without a sell-out: Doubters win.' });
});

test('settled, Believers won: the claim of a winner', () => {
  const row = positionRowOf('A bettor 1: both sides, YES won, before the claim');
  const c = coin(curveOf('A: migrated to Raydium'), marketOf('A: settled, YES won'), [row]);
  const now = CREATED + 5_000n;
  assert.deepEqual(marketLabel(c, config, now), { kind: 'believers', text: 'Believers won' });
  const p = buildPanel(input(c, now, { address: row.position.owner.toBase58(), balance: 0n }));
  assert.equal(p.phase, 'settled');
  assert.equal(p.statusLine, 'Believers won: the curve sold out within 24 hours of launch.');
  assert.equal(p.closedReason, null);
  assert.equal(p.update, null);
  assert.equal(p.moneyLine, null);
  assert.equal(p.claimsLine, '1 wallet still to claim.');
  assert.equal(buildPanel(input(coin(curveOf('A: migrated to Raydium'), marketOf('A: settled, YES won, every position claimed')), now)).claimsLine, 'Every bet on this market has been claimed.');
  // 0.25 on Believers of 1 SOL, Doubters' pool 0.15 SOL: 0.25 + 0.25 x 0.15 / 1 = 0.2875 SOL.
  assert.deepEqual(p.claim, {
    kind: 'won',
    payout: 287_500_000n,
    deposit: 1_102_360n,
    total: 288_602_360n,
    button: 'Claim 0.28860236 SOL',
    line: 'You won. The claim pays 0.2875 SOL, plus your deposit of 0.00110236 SOL.',
  });
  // Another wallet sees no claim.
  assert.equal(buildPanel(input(c, now, { address: gm.WELL_KNOWN.wsolMint, balance: 0n })).claim, null);
  assert.equal(buildPanel(input(c, now)).claim, null);
  assert.equal(quoteBet(input(c, now), gm.SIDE_YES, 10_000_000n).problem, 'The market is already settled.');
});

test('settled, Doubters won: a winner and a loser', () => {
  const winner = positionRowOf('B bettor 3: NO only');
  const market = marketOf('B: settled, NO won');
  const curve = curveOf('B: never sold out, after the 24 hours');
  const now = CREATED + 90_000n;
  const c = coin(curve, market, [winner]);
  assert.deepEqual(marketLabel(c, config, now), { kind: 'doubters', text: 'Doubters won' });
  const p = buildPanel(input(c, now, { address: winner.position.owner.toBase58(), balance: 0n }));
  assert.equal(p.statusLine, 'Doubters won: the curve did not sell out within 24 hours of launch.');
  assert.equal(p.claim?.kind, 'won');
  assert.equal(p.claim?.payout, 180_000_000n);

  interface ClaimRow { readonly label: string; readonly position: string; readonly owner: string; readonly paid: string }
  const loserRow = golden<{ claims: ClaimRow[] }>('market_rules.json').claims.find((r) => r.label === 'B: bettor 1, YES lost');
  assert.ok(loserRow);
  const loser: PositionRow = { address: 'p', lamports: 558_775n, position: gm.decodePosition(fromHex(loserRow.position)) };
  const lost = buildPanel(input(coin(curve, market, [loser]), now, { address: loserRow.owner, balance: 0n })).claim;
  assert.deepEqual(lost, {
    kind: 'lost',
    payout: 0n,
    deposit: 558_775n,
    total: 558_775n,
    button: 'Claim 0.000558775 SOL',
    line: 'Your side lost. The claim returns your deposit of 0.000558775 SOL.',
  });
});

test('a halt that is over still keeps betting closed, and the page says so', () => {
  // Market D carries the halt mark; the settings no longer show a halt for a coin created now.
  const market = marketOf('D: open, halt_seen set');
  const c = coin(curveFor(market), market);
  const p = buildPanel(input(c, CREATED + 600n));
  assert.equal(p.phase, 'waiting');
  assert.equal(p.closedReason, 'The launchpad was paused, or graduations were on hold, while this coin was live. That closed betting for good.');
  const during = buildPanel(input(c, 1_795_392_320n, null, configOf('paused')));
  assert.equal(during.closedReason, 'The launchpad was paused, or graduations were on hold, while this coin was live, so betting is closed.');
});

test('a single lamport left in a curve is shown exactly, as the chain holds it', () => {
  const base = fromHex(account('A: new, nothing bought').data);
  const data = base.slice();
  new DataView(data.buffer).setBigUint64(gm.BONDING_CURVE_OFFSETS.realSolReserves, 1n, true);
  const p = buildPanel(input(coin(gm.decodeBondingCurve(data), null), CREATED + 60n));
  assert.equal(p.progressText, '0% of the curve is sold. 0.000000001 SOL is in the curve.');
});

test('refunded markets: one side empty, and a halted launchpad', () => {
  const oneSided = marketOf('C: cancelled, one side had no bets');
  const c = coin(curveFor(oneSided), oneSided);
  const now = CREATED + 30_000n;
  assert.deepEqual(marketLabel(c, config, now), { kind: 'refunded', text: 'Refunded' });
  assert.equal(buildPanel(input(c, now)).statusLine, 'Refunded: only one side had bets, so every stake goes back.');

  const halted = marketOf('D: cancelled, launchpad halted');
  const d = coin(curveFor(halted), halted);
  assert.deepEqual(marketLabel(d, config, now), { kind: 'refunded', text: 'Refunded' });
  assert.equal(
    buildPanel(input(d, CREATED + 90_000n)).statusLine,
    'Refunded: the launchpad was paused or on hold during this market, so every stake goes back.',
  );
});

test('every claim the sandbox paid: the panel shows the same amount', () => {
  interface ClaimRow { readonly label: string; readonly market: string; readonly position: string; readonly owner: string; readonly paid: string }
  const claims = golden<{ claims: ClaimRow[] }>('market_rules.json').claims;
  assert.equal(claims.length, 24);
  for (const row of claims) {
    const market = gm.decodeMarket(fromHex(row.market));
    const position: PositionRow = { address: 'p', lamports: 558_775n, position: gm.decodePosition(fromHex(row.position)) };
    const p = buildPanel(input(coin(curveFor(market), market, [position]), market.settledAt + 10n, { address: row.owner, balance: 0n }));
    assert.ok(p.claim !== null, row.label);
    assert.equal(p.claim.payout, BigInt(row.paid), row.label);
    assert.equal(p.claim.total, BigInt(row.paid) + 558_775n, row.label);
    const cancelled = market.state === gm.STATE_CANCELLED_ONE_SIDED || market.state === gm.STATE_CANCELLED_HALTED;
    assert.equal(p.claim.kind, cancelled ? 'refund' : BigInt(row.paid) > 0n ? 'won' : 'lost', row.label);
  }
});

interface RuleState {
  readonly config: string;
  readonly curve: string;
  readonly market: string | null;
  readonly now: string;
  readonly position: string | null;
}

function coinOfState(state: RuleState, bettor: string | null): { coin: Coin; config: gm.LaunchpadConfig; now: bigint } {
  const market = state.market === null ? null : gm.decodeMarket(fromHex(state.market));
  const rows: PositionRow[] = state.position === null ? [] : [{ address: 'p', lamports: 558_775n, position: gm.decodePosition(fromHex(state.position)) }];
  if (bettor !== null && rows[0] !== undefined) assert.equal(rows[0].position.owner.toBase58(), bettor);
  return { coin: coin(gm.decodeBondingCurve(fromHex(state.curve)), market, rows), config: gm.decodeLaunchpadConfig(fromHex(state.config)), now: BigInt(state.now) };
}

test('every bet the sandbox tried: the page allows exactly the ones the program accepted', () => {
  interface BetCheck {
    readonly label: string;
    readonly amount: string;
    readonly bettor: string;
    readonly side: number;
    readonly result: { readonly accepted: boolean; readonly code?: number };
    readonly state: RuleState;
  }
  const checks = golden<{ betChecks: BetCheck[] }>('market_rules.json').betChecks;
  assert.equal(checks.length, 46);
  let compared = 0;
  for (const row of checks) {
    if (row.side !== gm.SIDE_YES && row.side !== gm.SIDE_NO) continue; // the page has no such button
    const s = coinOfState(row.state, row.bettor);
    const q = quoteBet({ coin: s.coin, config: s.config, now: s.now, rent: DEVNET_RENT, wallet: { address: row.bettor, balance: RICH } }, row.side, BigInt(row.amount));
    assert.equal(q.allowed, row.result.accepted, row.label);
    if (!row.result.accepted) assert.ok(q.problem !== null && q.problem.length > 10, row.label);
    else assert.ok(q.costs !== null && q.line !== null, row.label);
    compared += 1;
  }
  assert.equal(compared, 44);
});

test('"Update market" is offered exactly when the sandbox accepted settle or observe', () => {
  interface Check { readonly label: string; readonly result: { readonly accepted: boolean; readonly state?: number; readonly halfSoldSeen?: boolean }; readonly state: RuleState }
  const rules = golden<{ settleChecks: Check[]; observeChecks: Check[] }>('market_rules.json');
  for (const row of rules.settleChecks) {
    const s = coinOfState(row.state, null);
    const update = buildPanel({ coin: s.coin, config: s.config, now: s.now, rent: DEVNET_RENT, wallet: null }).update;
    if (row.result.accepted) {
      assert.equal(update?.kind, 'settle', row.label);
      const word = row.result.state === 1 ? /Believers win/ : row.result.state === 2 ? /Doubters win/ : /every stake goes back/;
      assert.match(update?.line ?? '', word, row.label);
    } else {
      assert.notEqual(update?.kind, 'settle', row.label);
    }
  }
  for (const row of rules.observeChecks) {
    const s = coinOfState(row.state, null);
    const update = buildPanel({ coin: s.coin, config: s.config, now: s.now, rent: DEVNET_RENT, wallet: null }).update;
    if (row.result.accepted) {
      assert.ok(update !== null, row.label);
      if (update.kind === 'observe') assert.match(update.line, row.result.halfSoldSeen === true ? /half of the curve/ : /paused or on hold/, row.label);
    } else {
      assert.notEqual(update?.kind, 'observe', row.label);
    }
  }
});

test('the wallet must be able to pay the stake and its costs, without leaving dust', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const total = 52_234_175n;
  const at = (balance: bigint) => quoteBet(input(c, CREATED + 60n, { address: gm.WELL_KNOWN.wsolMint, balance }), gm.SIDE_YES, 50_000_000n);
  assert.equal(at(total).allowed, true); // leaves exactly 0
  assert.equal(at(total + 329_600n).allowed, true); // leaves exactly a wallet's minimum
  const dust = at(total + 329_599n);
  assert.equal(dust.allowed, false);
  assert.match(dust.problem ?? '', /crumbs of SOL/);
  const poor = at(total - 1n);
  assert.equal(poor.allowed, false);
  assert.equal(poor.problem, 'This wallet has 0.052234174 SOL. This bet needs 0.052234175 SOL with its costs. Get free devnet SOL from the faucet.');
  assert.ok(poor.costs !== null);
});

test('the typed amount: spaces, a leading dot and a decimal comma are tidied, parseSolAmount reads it, anything else is refused, not guessed', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const ok = quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0.05');
  assert.equal(ok.amount, 50_000_000n);
  assert.equal(ok.allowed, true);
  for (const text of [' 0.05', '0,05', '.05', ',05']) assert.equal(quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, text).amount, 50_000_000n, text);
  for (const text of ['', '1.', '1e-2', '-1', '-0,05', '0,05,0', '0.0000000001', '0,0000000001', 'abc']) {
    const q = quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, text);
    assert.equal(q.amount, null, text);
    assert.equal(q.allowed, false, text);
    assert.match(q.problem ?? '', /^Enter an amount of SOL like 0\.25/, text);
  }
  assert.equal(quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0.009').problem, 'The smallest bet is 0.01 SOL.');
  assert.equal(
    quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0.3').problem,
    'One wallet can stake 0.25 SOL per side. You can still bet 0.25 SOL on Believers.',
  );
  // A decimal comma from a phone keyboard is the same bet as the dot.
  assert.equal(quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0,05').amount, 50_000_000n);
  assert.equal(quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0,05').line, quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0.05').line);
  assert.equal(quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '1,250').allowed, false);
  // An amount with more decimals than four is stated as typed, not shortened.
  assert.equal(
    quoteBetText(input(c, CREATED + 60n), gm.SIDE_YES, '0.123456789').line,
    'If betting closed now, 0.123456789 SOL on Believers would be returned: nobody is on the other side yet.',
  );
});

test('a connected wallet whose SOL is not read yet is never asked to sign; a claim or an update needs the network fee', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const q = quoteBet(input(c, CREATED + 60n, { address: gm.WELL_KNOWN.wsolMint, balance: null }), gm.SIDE_YES, 50_000_000n);
  assert.equal(q.allowed, false);
  assert.equal(q.problem, WALLET_NOT_READ);
  assert.equal(feeProblem(DEVNET_RENT, null), WALLET_NOT_READ);
  assert.equal(feeProblem(DEVNET_RENT, 0n), 'This wallet has 0 SOL and the network fee is 0.000005 SOL. Get free devnet SOL from the faucet.');
  assert.equal(feeProblem(DEVNET_RENT, 5_000n), null); // the fee empties it to exactly 0
  assert.match(feeProblem(DEVNET_RENT, 5_001n) ?? '', /crumbs of SOL/);
  assert.equal(feeProblem(DEVNET_RENT, 5_000n + 329_600n), null); // leaves exactly a wallet's minimum
});

test('the line about the old limit is shown until the last 24-hour coin can have its result', () => {
  const line = 'Coins launched before 8 December 2026, 17:00 UTC have 24 hours.';
  // The last coin with the old limit is created one second before the change; its NO can be recorded 24 hours and 60 seconds later.
  const lastOldResult = gm.OLD_LIMIT_BEFORE - 1n + 86_400n + 60n;
  assert.equal(new Date(Number(lastOldResult) * 1000).toISOString(), '2026-12-09T17:00:59.000Z');
  assert.equal(oldLimitNote(0n), line);
  assert.equal(oldLimitNote(gm.OLD_LIMIT_BEFORE - 10_000n), line);
  assert.equal(oldLimitNote(gm.OLD_LIMIT_BEFORE), line);
  assert.equal(oldLimitNote(lastOldResult), line);
  assert.equal(oldLimitNote(lastOldResult + 1n), null);
  assert.equal(oldLimitNote(gm.OLD_LIMIT_BEFORE + 604_800n), null);
});

test('the bet ticket says how long the stake can stay in the market', () => {
  assert.equal(lockLine(null), null);
  assert.equal(lockLine(0n), null);
  assert.equal(lockLine(604_740n), 'Your stake stays in the market until the result: the curve has 6d 23h left to sell out.');
  assert.equal(lockLine(72_780n), 'Your stake stays in the market until the result: the curve has 20h 13m left to sell out.');
  // The panel's own number is what the ticket uses: a 7-day coin one minute after launch.
  const c = launchedAt(coin(curveOf('A: new, nothing bought'), null), CREATED_LATER);
  const p = buildPanel(input(c, CREATED_LATER + 60n));
  assert.equal(lockLine(p.resultIn), 'Your stake stays in the market until the result: the curve has 6d 23h left to sell out.');
});

// ---------------------------------------------------------------------------------------
// The ticket in the box beside the market: "1.5x" on each side, and the costs as rows
// ---------------------------------------------------------------------------------------

/** A market of the given pools (in lamports), made from a golden market. */
function poolsOf(yesPool: bigint, noPool: bigint): gm.Market {
  const row = allAccounts().find((a) => a.kind === 'market');
  if (row === undefined) throw new Error('no golden market');
  return { ...gm.decodeMarket(fromHex(row.data)), yesPool, noPool };
}

test('"1.5x": what a bet would be paid, as a multiple of its stake, never rounded up', () => {
  const even = poolsOf(50_000_000n, 50_000_000n);
  // 0.05 SOL joins 0.05 SOL: half of the winners' side, so half of the losers' 0.05 SOL on top of the stake.
  assert.equal(gm.payoutIfWins(even, null, gm.SIDE_YES, 50_000_000n), 75_000_000n);
  assert.equal(payoutTimes(even, gm.SIDE_YES, 50_000_000n), '1.5x');
  assert.equal(payoutTimes(even, gm.SIDE_NO, 50_000_000n), '1.5x');
  // A smaller stake takes a smaller share of its own side, so it is paid more times over.
  assert.equal(gm.payoutIfWins(even, null, gm.SIDE_YES, 10_000_000n), 18_333_333n);
  assert.equal(payoutTimes(even, gm.SIDE_YES, 10_000_000n), '1.83x');
  assert.equal(payoutTimes(even, gm.SIDE_YES, 250_000_000n), '1.16x'); // 1.1666..., cut, not rounded up
  // Whole multiples and tenths carry no padding zeros.
  assert.equal(payoutTimes(poolsOf(10_000_000n, 20_000_000n), gm.SIDE_YES, 10_000_000n), '2x');
  assert.equal(payoutTimes(poolsOf(0n, 30_000_000n), gm.SIDE_YES, 10_000_000n), '4x');
  assert.equal(payoutTimes(poolsOf(90_000_000n, 10_000_000n), gm.SIDE_YES, 10_000_000n), '1.1x');
  assert.equal(payoutTimes(poolsOf(90_000_000n, 5_000_000n), gm.SIDE_YES, 10_000_000n), '1.05x');
  // Nobody on the other side, or no market account yet: the stake would only come back.
  assert.equal(payoutTimes(poolsOf(50_000_000n, 0n), gm.SIDE_YES, 50_000_000n), '1x');
  assert.equal(payoutTimes(null, gm.SIDE_NO, 50_000_000n), '1x');
  // It is the quote's own number: returns divided by the stake, cut to hundredths.
  for (const [yes, no, side, stake] of [
    [70_000_000n, 30_000_000n, gm.SIDE_NO, 20_000_000n],
    [123_456_789n, 987_654_321n, gm.SIDE_YES, 33_333_333n],
    [999_000_000n, 1_000_000n, gm.SIDE_NO, 250_000_000n],
  ] as const) {
    const returns = gm.payoutIfWins(poolsOf(yes, no), null, side, stake);
    const hundredths = (returns * 100n) / stake;
    const text = payoutTimes(poolsOf(yes, no), side, stake)!;
    assert.match(text, /^\d+(\.\d{1,2})?x$/);
    assert.equal(Math.round(Number.parseFloat(text) * 100), Number(hundredths), text);
  }
  // No amount, no number.
  assert.equal(payoutTimes(even, gm.SIDE_YES, 0n), null);
  assert.equal(payoutTimes(even, gm.SIDE_YES, -1n), null);
  assert.equal(payoutTimes(even, gm.SIDE_YES, gm.U64_MAX + 1n), null);
  assert.equal(payoutTimes(even, gm.SIDE_YES, gm.U64_MAX), null); // the pools would not fit: no number rather than a wrong one
});

test("the ticket's cost rows hold the same amounts as the cost lines", () => {
  const first = { networkFee: 5_000n, positionDeposit: 558_775n, marketCost: 1_234_560n, total: 51_798_335n };
  assert.deepEqual(costFacts(first), [
    { label: 'Network fee', value: '0.000005 SOL' },
    { label: 'Deposit, back when you claim', value: '0.000558775 SOL' },
    { label: "Market's account (first bet on this coin), not returned", value: '0.00123456 SOL' },
  ]);
  // A wallet that already has a position on a market that exists pays the network fee only.
  assert.deepEqual(costFacts({ networkFee: 5_000n, positionDeposit: 0n, marketCost: 0n, total: 50_005_000n }), [{ label: 'Network fee', value: '0.000005 SOL' }]);
  // Every amount of the sentences is in the rows, and nothing else.
  const amounts = (texts: readonly string[]) => texts.flatMap((t) => t.match(/\d+\.\d+ SOL/g) ?? []);
  assert.deepEqual(amounts(costFacts(first).map((r) => r.value)), amounts(costLines(first)));
});
