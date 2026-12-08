// Rent and costs, trading quotes, the launch form, and amounts as text.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as gm from '../../client/gradmarket.ts';
import * as scripts from '../../client/lib/costs.ts';
import { ago, curveProgressBps, duration, parseTokenAmount, percent, readTypedAmount, shortAddress, sol, solRough, tokens, tokensAbout, tokensExact, wallets } from '../src/logic/format.ts';
import * as rent from '../src/logic/rent.ts';
import { checkLaunch, quoteBuyText, quoteSellText, sellShareText, tradeState } from '../src/logic/trade.ts';
import type { TradeWallet } from '../src/logic/trade.ts';
import { DEVNET_RENT, FRESH_CONFIG, account, coin, configOf, curveOf, fromHex, golden, sandboxRent } from './helpers.ts';

const CREATED = 1_795_388_600n;
const config = configOf(FRESH_CONFIG);

test('rent: the same numbers as the scripts, at devnet, mainnet, the old default and the sandbox price', () => {
  const prices: rent.RentPrice[] = [
    DEVNET_RENT,
    { lamportsPerByte: 5_080n, threshold: 1 },
    { lamportsPerByte: 3_480n, threshold: 2 },
    sandboxRent(),
  ];
  for (const price of prices) {
    const theirs: scripts.RentPrice = { ...price, source: 'cluster' };
    assert.equal(rent.walletMinimum(price), scripts.walletMinimum(theirs));
    assert.equal(rent.marketCreationCost(price), scripts.marketCreationCost(theirs));
    assert.equal(rent.positionDeposit(price), scripts.positionRent(theirs));
    assert.equal(rent.tokenAccountDeposit(price), scripts.tokenAccountRent(theirs));
    assert.equal(rent.launchDeposits(price), scripts.launchRent(theirs));
    assert.equal(rent.rentExemptMinimum(price, 607), scripts.rentExemptMinimum(theirs, 607));
  }
  assert.equal(rent.networkFee(1), scripts.networkFees(1));
  assert.equal(rent.networkFee(2), scripts.networkFees(2));
  const sysvar = fromHex(golden<{ rentSysvar: string }>('shapes.json').rentSysvar);
  assert.deepEqual(rent.decodeRentSysvar(sysvar), { lamportsPerByte: 5_080n, threshold: 1 });
  assert.throws(() => rent.decodeRentSysvar(new Uint8Array(16)));
  assert.throws(() => rent.decodeRentSysvar(new Uint8Array(17)));
});

test('rent on devnet today: the numbers the page will show', () => {
  assert.equal(rent.walletMinimum(DEVNET_RENT), 329_600n);
  assert.equal(rent.positionDeposit(DEVNET_RENT), 558_775n);
  assert.equal(rent.marketCreationCost(DEVNET_RENT), 1_670_400n); // the "0.0017 SOL" of the first bet
  assert.equal(sol(rent.marketCreationCost(DEVNET_RENT), 4), '0.0016');
  assert.equal(rent.launchDeposits(DEVNET_RENT), 14_974_830n);
});

test('a wallet may be emptied to exactly 0 or keep its minimum, nothing in between', () => {
  assert.deepEqual(rent.canAfford(DEVNET_RENT, 1_000_000n, 1_000_000n), { ok: true });
  assert.deepEqual(rent.canAfford(DEVNET_RENT, 1_000_000n, 670_400n), { ok: true });
  assert.deepEqual(rent.canAfford(DEVNET_RENT, 1_000_000n, 670_401n), { ok: false, reason: 'dust', missing: 1n });
  assert.deepEqual(rent.canAfford(DEVNET_RENT, 1_000_000n, 1_000_001n), { ok: false, reason: 'not_enough', missing: 1n });
});

test('amounts as text: SOL exact to the lamport (rounded down only when asked), tokens, durations, addresses, percentages', () => {
  // Every amount the page states is exact: what the chain holds or moves, to the lamport.
  assert.equal(sol(83_333_333n), '0.083333333');
  assert.equal(sol(558_775n), '0.000558775');
  assert.equal(sol(250_000_000n), '0.25');
  assert.equal(sol(0n), '0');
  assert.equal(sol(1n), '0.000000001');
  assert.equal(sol(-50_000n), '-0.00005');
  // Rounded down only where the text says "about".
  assert.equal(sol(83_333_333n, 4), '0.0833');
  assert.equal(sol(5_000n, 4), '0.000005'); // too small for 4 decimals: shown exactly
  assert.equal(sol(1_670_400n, 6), '0.00167');
  assert.equal(sol(1_999_999_999n, 2), '1.99');
  assert.equal(solRough(17_587_608_789n), '17.5');
  assert.equal(solRough(250_000_000n), '0.25');
  assert.equal(tokens(66_433_395_872_420n), '66,433,395.87242');
  assert.equal(tokens(66_433_395_872_420n, 2), '66,433,395.87');
  assert.equal(tokens(1_000_000n), '1');
  // "About": whole tokens from 1,000 up, two decimals below, rounded down, never "0" for something.
  assert.equal(tokensAbout(66_433_395_872_420n), '66,433,395');
  assert.equal(tokensAbout(1_000_000_000n), '1,000');
  assert.equal(tokensAbout(999_999_999n), '999.99');
  assert.equal(tokensAbout(1_500_000n), '1.5');
  assert.equal(tokensAbout(5_000n), '0.005');
  assert.equal(tokensAbout(0n), '0');
  assert.equal(tokensExact(1_500_000n), '1.5');
  assert.equal(parseTokenAmount('1.5'), 1_500_000n);
  assert.equal(parseTokenAmount('1000'), 1_000_000_000n);
  assert.equal(parseTokenAmount(tokensExact(66_433_395_872_420n)), 66_433_395_872_420n);
  assert.throws(() => parseTokenAmount('1.0000001'), /6 decimals/);
  assert.throws(() => parseTokenAmount('1,5'));
  assert.throws(() => parseTokenAmount(''));
  assert.equal(duration(86_340n), '23h 59m');
  assert.equal(duration(21_540n), '5h 59m');
  assert.equal(duration(725n), '12m 05s');
  assert.equal(duration(45n), '45s');
  assert.equal(duration(0n), '0s');
  assert.equal(duration(-5n), '0s');
  assert.equal(duration(90_000n), '1d 1h');
  assert.equal(ago(30n), 'just now');
  assert.equal(ago(60n), '1 minute ago');
  assert.equal(ago(7_200n), '2 hours ago');
  assert.equal(ago(200_000n), '2 days ago');
  assert.equal(shortAddress('Hu2Yckbp52wUgcXFiJPEgAXErUUFKemCPCrZG6wQuiU1'), 'Hu2Y...uiU1');
  assert.equal(percent(4444), '44.4%');
  assert.equal(percent(5000n), '50%');
  assert.equal(percent(9), '0%');
  assert.equal(wallets(1), '1 wallet');
  assert.equal(wallets(0), '0 wallets');
  assert.equal(curveProgressBps(curveOf('A: new, nothing bought')), 0);
  assert.equal(curveProgressBps(curveOf('A: sold out')), 10_000);
  assert.equal(curveProgressBps(curveOf('A: half sold, just under half unsold')), 5_000);
});

interface BuyRow {
  readonly label: string;
  readonly feeBps: number;
  readonly solIn: string;
  readonly minTokensOut: string;
  readonly slippageBps: number;
  readonly reservesBefore: { readonly realSol: string; readonly realToken: string };
  readonly result: { readonly completes: boolean; readonly fee: string; readonly solToCurve: string; readonly tokensOut: string };
}

test('a purchase the launchpad really made: the page quotes the same tokens and sends the same limit', () => {
  const row = golden<{ buys: BuyRow[] }>('quotes.json').buys.find((b) => b.label === 'A: a purchase of 2 SOL');
  assert.ok(row);
  const c = coin(curveOf('A: new, nothing bought'), null);
  assert.equal(row.reservesBefore.realSol, c.curve.realSolReserves.toString());
  assert.equal(row.reservesBefore.realToken, c.curve.realTokenReserves.toString());
  const wallet: TradeWallet = { address: gm.WELL_KNOWN.wsolMint, balance: 10_000_000_000n, tokenBalance: null };
  const q = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, wallet, '2');
  assert.equal(q.ok, true);
  assert.equal(q.solIn, 2_000_000_000n);
  assert.equal(q.tokensOut, BigInt(row.result.tokensOut));
  assert.equal(q.minTokensOut, BigInt(row.minTokensOut));
  assert.equal(q.completes, false);
  assert.deepEqual(q.lines, [
    "You pay 2 SOL. That includes the launchpad's fee of 0.02 SOL.",
    'You get about 66,433,395.87242 tokens, and never fewer than 65,769,061.913696 (1% limit).',
    'First purchase of this coin: 0.000754475 SOL deposit for your token account.',
    'Network fee: 0.000005 SOL.',
  ]);
  // The same quote as the trade box shows it: a large rounded-down number, then one exact amount per row.
  assert.equal(q.about, '66,433,395');
  assert.equal(q.pays, 2_000_000_000n);
  assert.deepEqual(q.facts, [
    { label: 'At least (1% limit)', value: '65,769,061 tokens' }, // whole tokens, rounded down
    { label: 'Launchpad fee, included', value: '0.02 SOL' },
    { label: 'Token account deposit', value: '0.000754475 SOL' },
    { label: 'Network fee', value: '0.000005 SOL' },
  ]);
  assert.equal(q.total, 2_000_000_000n + 754_475n + 5_000n); // "Leaves your wallet now"
  assert.equal(q.notice, null);
  assert.equal(q.margin, 0n); // the launchpad takes exactly the budget: nothing more can leave
  // A wallet that already holds the coin pays no deposit; with no wallet, the deposit and the total are not known.
  const again = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, { ...wallet, tokenBalance: 5n }, '2');
  assert.deepEqual(again.facts.map((f) => f.label), ['At least (1% limit)', 'Launchpad fee, included', 'Network fee']);
  assert.equal(again.total, 2_000_005_000n);
  const nobody = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, '2');
  assert.equal(nobody.ok, true);
  assert.deepEqual(nobody.facts, again.facts);
  assert.equal(nobody.total, null);
  // The same purchase from a wallet that cannot pay it: the quote stays on the screen with the reason.
  const poor = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, { ...wallet, balance: 1_000_000_000n }, '2');
  assert.equal(poor.ok, false);
  assert.match(poor.problem ?? '', /not enough for this purchase/);
  assert.equal(poor.about, q.about);
  assert.deepEqual(poor.facts, q.facts);
  assert.equal(poor.total, q.total);
  // No quote: nothing to show.
  const none = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, wallet, '');
  assert.deepEqual([none.about, none.pays, none.margin, none.total, none.notice, none.facts], [null, null, null, null, null, []]);
  for (const text of ['', '0', 'abc', '1,500', '1,5,0', '1.5,0', '-1', '1e9', '0.000000001']) {
    assert.equal(quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, wallet, text).ok, false, text);
  }
});

test('a phone keyboard with a decimal comma: "0,05" is 0.05; "1,500" is not guessed', () => {
  assert.deepEqual(readTypedAmount(' 0,05 '), { text: '0.05', unclear: null });
  assert.deepEqual(readTypedAmount('1,5'), { text: '1.5', unclear: null });
  assert.deepEqual(readTypedAmount('0,125'), { text: '0.125', unclear: null });
  assert.deepEqual(readTypedAmount(',5'), { text: '0.5', unclear: null });
  assert.deepEqual(readTypedAmount('.25'), { text: '0.25', unclear: null });
  assert.deepEqual(readTypedAmount('0.1'), { text: '0.1', unclear: null });
  assert.deepEqual(readTypedAmount('1,2345'), { text: '1.2345', unclear: null });
  for (const odd of ['1,5,0', '1.5,0', '1,', '-0,5', '1,0000000001', 'abc']) assert.deepEqual(readTypedAmount(odd), { text: odd, unclear: null }, odd);
  assert.equal(readTypedAmount('1,500').unclear, '"1,500" can mean 1.5 or 1500. Type 1,5 for 1.5, or 1500 without the comma.');
  assert.equal(readTypedAmount('2,125').unclear, '"2,125" can mean 2.125 or 2125. Type 2,1250 for 2.125, or 2125 without the comma.');
  assert.equal(readTypedAmount('1,000').unclear, '"1,000" can mean 1 or 1000. Type 1 for 1, or 1000 without the comma.');
  // The same amounts through the quotes: the comma reaches the chain as the decimal it means.
  const c = coin(curveOf('A: new, nothing bought'), null);
  assert.equal(quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, '0,1').solIn, 100_000_000n);
  assert.equal(quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, '1,500').problem, '"1,500" can mean 1.5 or 1500. Type 1,5 for 1.5, or 1500 without the comma.');
  const held: TradeWallet = { address: gm.WELL_KNOWN.wsolMint, balance: 1_000_000n, tokenBalance: 5_000_000_000_000n };
  const sellAt = coin(curveOf('B: after one purchase'), null);
  assert.equal(quoteSellText(sellAt, config, CREATED + 60n, held, '1000,5').tokensIn, 1_000_500_000n);
  assert.equal(quoteSellText(sellAt, config, CREATED + 60n, held, '707,712').ok, false);
  assert.match(quoteSellText(sellAt, config, CREATED + 60n, held, '707,712').problem ?? '', /can mean 707.712 or 707712/);
});

test('a budget above the price of the rest buys the rest, and the page says that the coin graduates', () => {
  const c = coin(curveOf('A: new, nothing bought'), null);
  const q = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, '90');
  assert.equal(q.ok, true);
  assert.equal(q.completes, true);
  assert.equal(q.tokensOut, gm.CURVE_SUPPLY);
  const says = 'This purchase buys everything that is left: the curve sells out and the coin graduates. If someone sells first, it can cost up to 0.01 SOL more and may not buy the last tokens.';
  assert.ok(q.lines.some((l) => l === says));
  // The box says it too, and shows what is really paid: less than the 90 SOL typed.
  assert.equal(q.notice, says);
  assert.equal(q.about, '793,100,000');
  const rest = gm.quoteBuy(gm.reservesOf(c.curve), 90_000_000_000n, 100);
  assert.equal(q.pays, rest.solToCurve + rest.fee);
  assert.ok(q.pays !== null && q.pays < 90_000_000_000n);
  assert.deepEqual(q.facts[0], { label: 'You pay, fee included', value: `${sol(rest.solToCurve + rest.fee)} SOL` });
  assert.deepEqual(q.facts.map((f) => f.label), ['You pay, fee included', 'At least (1% limit)', 'Launchpad fee, included', 'Network fee']);
  // What is SENT is not the 90 SOL typed. The launchpad may take the whole budget if somebody
  // sells into the curve first, so the budget is the price of the rest plus 0.01 SOL and no more.
  const whole = gm.quoteBuyRest(gm.reservesOf(c.curve), 100);
  assert.equal(q.pays, whole.total);
  assert.equal(q.solIn, whole.budget);
  assert.equal(q.solIn, whole.total + gm.BUY_REST_MARGIN);
  assert.equal(q.margin, gm.BUY_REST_MARGIN);
  assert.equal(q.minTokensOut, gm.minOut(gm.CURVE_SUPPLY, 100));
  // The launchpad, given exactly that budget, sells the rest at the price the box shows.
  const sent = gm.quoteBuy(gm.reservesOf(c.curve), whole.budget, 100);
  assert.deepEqual([sent.completes, sent.tokensOut, sent.solToCurve + sent.fee], [true, gm.CURVE_SUPPLY, q.pays]);
  // However much is typed, the same budget is sent and the same numbers are shown.
  for (const text of ['200', '85.873999049', '18446744073.709551615']) {
    const more = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, text);
    assert.deepEqual([more.ok, more.solIn, more.pays, more.margin, more.notice], [true, whole.budget, whole.total, gm.BUY_REST_MARGIN, says], text);
    assert.deepEqual(more.facts, q.facts, text);
  }
  // A budget between the price and that ceiling is sent as typed; the box names the difference.
  const between = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, sol(whole.total + 4_000_000n));
  assert.deepEqual([between.ok, between.completes, between.solIn, between.pays, between.margin], [true, true, whole.total + 4_000_000n, whole.total, 4_000_000n]);
  assert.equal(between.notice, 'This purchase buys everything that is left: the curve sells out and the coin graduates. If someone sells first, it can cost up to 0.004 SOL more and may not buy the last tokens.');
  // Exactly the price of the rest: nothing more can leave, and "You pay" needs no row. A sale that lands first still leaves tokens unsold.
  const exact = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, sol(whole.total));
  assert.deepEqual([exact.ok, exact.completes, exact.solIn, exact.pays, exact.margin], [true, true, whole.total, whole.total, 0n]);
  assert.equal(exact.notice, 'This purchase buys everything that is left: the curve sells out and the coin graduates. If someone sells first, it may not buy the last tokens.');
  assert.deepEqual(exact.facts.map((f) => f.label), ['At least (1% limit)', 'Launchpad fee, included', 'Network fee']);
  // One lamport less does not buy the rest: an ordinary purchase.
  const less = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, null, sol(whole.total - 1n));
  assert.deepEqual([less.ok, less.completes, less.solIn, less.pays, less.margin, less.notice], [true, false, whole.total - 1n, whole.total - 1n, 0n, null]);
  // "Leaves your wallet now" is the price of the rest with the deposit and the network fee, and a
  // wallet that holds exactly that (and nothing typed-but-unspent) is not refused.
  const buyer: TradeWallet = { address: gm.WELL_KNOWN.wsolMint, balance: whole.total + 754_475n + 5_000n, tokenBalance: null };
  const all = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, buyer, '200');
  assert.deepEqual([all.ok, all.total, all.solIn], [true, whole.total + 754_475n + 5_000n, whole.budget]);
  const short = quoteBuyText(c, config, CREATED + 60n, DEVNET_RENT, { ...buyer, balance: whole.total }, '200');
  assert.equal(short.ok, false);
  assert.match(short.problem ?? '', /not enough for this purchase/);
  // During a graduation hold that purchase would fail: the page refuses it first.
  const hold = configOf('graduation hold by the admin');
  const held = quoteBuyText(c, hold, 1_795_396_040n, DEVNET_RENT, null, '90');
  assert.equal(held.ok, false);
  assert.match(held.problem ?? '', /Graduations are on hold/);
  assert.equal(quoteBuyText(c, hold, 1_795_396_040n, DEVNET_RENT, null, '1').ok, true);
});

interface SellRow {
  readonly label: string;
  readonly feeBps: number;
  readonly tokensIn: string;
  readonly minSolOut: string;
  readonly reservesBefore: { readonly realSol: string; readonly realToken: string };
  readonly result: { readonly fee: string; readonly solFromCurve: string; readonly solToSeller: string };
}

test('a sale: quote, limit, and the wallet must hold the tokens', () => {
  const c = coin(curveOf('B: after one purchase'), null);
  const reserves = gm.reservesOf(c.curve);
  const tokensIn = 1_000_000_000_000n; // one million tokens
  const expected = gm.quoteSell(reserves, tokensIn, 100);
  const wallet: TradeWallet = { address: gm.WELL_KNOWN.wsolMint, balance: 1_000_000n, tokenBalance: 5_000_000_000_000n };
  const q = quoteSellText(c, config, CREATED + 60n, wallet, '1000000');
  assert.equal(q.ok, true);
  assert.equal(q.tokensIn, tokensIn);
  assert.equal(q.solToSeller, expected.solToSeller);
  assert.equal(q.minSolOut, gm.minOut(expected.solToSeller, 100));
  // The trade box: a large rounded-down number, then one exact amount per row.
  assert.equal(q.about, sol(expected.solToSeller, 6));
  assert.deepEqual(q.facts, [
    { label: 'At least (1% limit)', value: `${sol(gm.minOut(expected.solToSeller, 100))} SOL` },
    { label: 'Launchpad fee, taken off', value: `${sol(expected.fee)} SOL` },
    { label: 'Network fee', value: '0.000005 SOL' },
  ]);
  // The quick buttons: "All" is the exact holding; a share is whole tokens from 1,000 tokens on and exact below.
  assert.equal(sellShareText(5_000_000_000_000n, 100), '5000000');
  assert.equal(sellShareText(3_412_554_120_442n, 100), '3412554.120442');
  assert.equal(sellShareText(3_412_554_120_442n, 50), '1706277');
  assert.equal(sellShareText(3_412_554_120_442n, 25), '853138');
  assert.equal(sellShareText(1_500_000n, 50), '0.75');
  assert.equal(sellShareText(0n, 50), '');
  assert.equal(sellShareText(4_000_000_000n, 25), '1000');
  assert.equal(sellShareText(4_000_001_000n, 25), '1000');
  assert.equal(sellShareText(3_999_999_999n, 25), '999.999999');
  // A small holding: a quarter and a half stay a quarter and a half.
  assert.deepEqual([sellShareText(5_000_000n, 25), sellShareText(5_000_000n, 50)], ['1.25', '2.5']);
  assert.deepEqual([sellShareText(3_999_999n, 25), sellShareText(3_999_999n, 50)], ['0.999999', '1.999999']);
  // A few millionths of a token: a share of nothing is no button at all, never "0".
  assert.deepEqual([sellShareText(1n, 25), sellShareText(1n, 50), sellShareText(1n, 100)], ['', '', '0.000001']);
  assert.deepEqual([sellShareText(3n, 25), sellShareText(3n, 50), sellShareText(4n, 25)], ['', '0.000001', '0.000001']);
  for (const odd of [0, -25, 12.5, Number.NaN]) assert.equal(sellShareText(5_000_000n, odd), '', String(odd));
  // No share is ever more than the holding, and "All" is the holding itself.
  for (const held of [1n, 3n, 999n, 1_000_000n, 3_999_999n, 999_999_999_999n, 1_000_000_000_000n, 3_412_554_120_442n]) {
    for (const percent of [25, 50, 100, 150]) {
      const text = sellShareText(held, percent);
      if (text === '') continue;
      const share = parseTokenAmount(text);
      assert.ok(share > 0n && share <= held, `${held} ${percent}`);
      if (percent >= 100) assert.equal(share, held);
    }
  }
  assert.equal(quoteSellText(c, config, CREATED + 60n, wallet, sellShareText(5_000_000_000_000n, 100)).ok, true);
  assert.equal(quoteSellText(c, config, CREATED + 60n, wallet, sellShareText(5_000_000_000_000n, 25)).tokensIn, 1_250_000_000_000n);
  const tooMany = quoteSellText(c, config, CREATED + 60n, wallet, '6000000');
  assert.equal(tooMany.ok, false);
  assert.equal(tooMany.problem, 'This wallet holds 5,000,000 tokens of this coin.');
  assert.equal(quoteSellText(c, config, CREATED + 60n, { ...wallet, tokenBalance: null }, '1').problem, 'This wallet holds 0 tokens of this coin.');
  assert.equal(quoteSellText(c, config, CREATED + 60n, wallet, '0.0000001').ok, false);
  assert.equal(quoteSellText(c, config, CREATED + 60n, null, '900000000').problem, 'The curve cannot pay for a sale that large.');
  // A real sale of the sandbox, straight through gradmarket: the numbers the page would show.
  const row = golden<{ sells: SellRow[] }>('quotes.json').sells[0];
  assert.ok(row);
  const real = gm.quoteSell({ realSol: BigInt(row.reservesBefore.realSol), realToken: BigInt(row.reservesBefore.realToken) }, BigInt(row.tokensIn), row.feeBps);
  assert.equal(real.solToSeller, BigInt(row.result.solToSeller));
});

test('where a coin trades: the curve, nowhere while it moves, Raydium after graduation, nowhere during a pause', () => {
  const now = CREATED + 60n;
  assert.deepEqual(tradeState(coin(curveOf('A: new, nothing bought'), null), config, now), { canBuy: true, canSell: true, note: null });
  const soldOut = tradeState(coin(curveOf('A: sold out'), null), config, CREATED + 2_000n);
  assert.equal(soldOut.canBuy, false);
  assert.equal(soldOut.canSell, false);
  assert.match(soldOut.note ?? '', /move to Raydium next/);
  const old = tradeState(coin(curveOf('A: sold out'), null), config, CREATED + 1_260n + 604_800n);
  assert.equal(old.canSell, true);
  const migrated = tradeState(coin(curveOf('A: migrated to Raydium'), null), config, CREATED + 2_000n);
  assert.equal(migrated.canBuy, false);
  assert.match(migrated.note ?? '', /^This coin has graduated\. It now trades on Raydium \(pool [1-9A-HJ-NP-Za-km-z]{4}\.\.\.[1-9A-HJ-NP-Za-km-z]{4}\)/);
  const paused = tradeState(coin(curveOf('A: new, nothing bought'), null), configOf('paused'), 1_795_392_320n);
  assert.deepEqual(paused, { canBuy: false, canSell: false, note: 'Trading on the launchpad is paused right now.' });
  assert.equal(quoteBuyText(coin(curveOf('A: sold out'), null), config, CREATED + 2_000n, DEVNET_RENT, null, '1').ok, false);
});

test('the launch form: limits in bytes, an optional https link, and the cost from the rent price', () => {
  const ok = checkLaunch({ name: ' My coin ', symbol: 'MINE', link: '' }, DEVNET_RENT, 1_000_000_000n);
  assert.equal(ok.ok, true);
  assert.equal(ok.name, 'My coin');
  assert.equal(ok.uri, '');
  assert.equal(ok.deposits, 14_974_830n);
  assert.equal(ok.networkFee, 10_000n);
  assert.equal(ok.total, 14_984_830n);
  // 14,984,830 lamports: what the launch of "Page test" really took from its creator on devnet on 7 December.
  assert.equal(ok.costLine, "Launching costs 0.01498483 SOL: deposits for the coin's accounts and the network fee. None of it buys tokens.");
  // The builder accepts exactly what the form accepts.
  assert.doesNotThrow(() => gm.buildCreateTokenInstruction({ cluster: 'devnet', creator: gm.WELL_KNOWN.wsolMint, mint: gm.WELL_KNOWN.rentSysvar, name: ok.name, symbol: ok.symbol, uri: ok.uri }));
  const bad = (form: { name: string; symbol: string; link: string }): string => checkLaunch(form, DEVNET_RENT, null).problem ?? '';
  assert.match(bad({ name: '', symbol: 'A', link: '' }), /name/);
  assert.match(bad({ name: 'x'.repeat(33), symbol: 'A', link: '' }), /32 bytes/);
  assert.match(bad({ name: '🚀'.repeat(9), symbol: 'A', link: '' }), /32 bytes/);
  assert.equal(checkLaunch({ name: '🚀'.repeat(8), symbol: 'A', link: '' }, DEVNET_RENT, null).ok, true);
  assert.match(bad({ name: 'A', symbol: '', link: '' }), /symbol/);
  assert.match(bad({ name: 'A', symbol: 'ABCDEFGHIJK', link: '' }), /10 bytes/);
  assert.match(bad({ name: 'A', symbol: 'A', link: 'http://example.invalid' }), /https/);
  assert.match(bad({ name: 'A', symbol: 'A', link: 'javascript:alert(1)' }), /https/);
  assert.match(bad({ name: 'A', symbol: 'A', link: `https://example.invalid/${'x'.repeat(200)}` }), /200 bytes/);
  assert.match(bad({ name: 'A\ud83d', symbol: 'A', link: '' }), /broken character/);
  assert.match(checkLaunch({ name: 'A', symbol: 'A', link: '' }, DEVNET_RENT, 1_000n).problem ?? '', /faucet/);
  assert.equal(checkLaunch({ name: 'A', symbol: 'A', link: 'https://example.invalid/a.json' }, DEVNET_RENT, null).ok, true);
  // The sandbox charged a launch exactly these deposits at its own rent price.
  assert.equal(rent.launchDeposits(sandboxRent()), scripts.launchRent({ ...sandboxRent(), source: 'cluster' }));
  assert.ok(account('A: new, nothing bought').lamports === rent.rentExemptMinimum(sandboxRent(), 220).toString());
});
