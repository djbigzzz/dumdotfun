// From raw account bytes to coins, and the choice of today's coin.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { PublicKey } from '@solana/web3.js';
import * as gm from '../../client/gradmarket.ts';
import { chooseFeatured, openCoins } from '../src/logic/featured.ts';
import { buildSnapshot, coinLetter, coinLogo, coinTitle, decodeClock, decodeTokenBalance, positionOf } from '../src/logic/snapshot.ts';
import type { RawAccount, RawSnapshot } from '../src/logic/snapshot.ts';
import { COIN_ART_BASE, DEMO_WALLET, isTeamWallet } from '../src/logic/config.ts';
import { FRESH_CONFIG, account, allAccounts, clockBytes, configOf, fakeKey, fromHex, golden, patchCurve } from './helpers.ts';

const CREATED = 1_795_388_600n;
const rentSysvar = fromHex(golden<{ rentSysvar: string }>('shapes.json').rentSysvar);

function raw(label: string): RawAccount {
  const a = account(label);
  return { address: a.address, lamports: BigInt(a.lamports), data: fromHex(a.data) };
}

function snapshotOf(curves: RawAccount[], marketAccounts: RawAccount[], metadata: Map<string, Uint8Array | null>, now = CREATED + 60n): ReturnType<typeof buildSnapshot> {
  const input: RawSnapshot = {
    curves,
    marketAccounts,
    config: fromHex(account(FRESH_CONFIG).data),
    clock: clockBytes(now),
    rent: rentSysvar,
    metadata,
  };
  return buildSnapshot(input);
}

test('a snapshot joins curve, market, positions and name by mint', () => {
  const mintA = '6rYUbLf7XdhJtFZbqiFM6p5rTPGvetjHDnLdx48snqTT';
  const mintB = 'C3LQLX918oRUnKrXopqug3mRoxwaaSw4mqJc9ZELvu79';
  const snap = snapshotOf(
    [raw('A: new, nothing bought'), raw('B: after one purchase')],
    [raw('A: open, one bet'), raw('A bettor 1: first bet, YES only'), raw('B: open, both sides'), raw('B bettor 3: NO only')],
    new Map([
      [mintA, fromHex(account('A: a name with a 4-byte character').data)],
      [mintB, null],
    ]),
  );
  assert.equal(snap.clusterNow, CREATED + 60n);
  assert.equal(snap.config.feeBps, 100);
  assert.equal(snap.rent.lamportsPerByte, 5_080n);
  assert.equal(snap.coins.length, 2);
  const a = snap.coins.find((c) => c.mint === mintA);
  const b = snap.coins.find((c) => c.mint === mintB);
  assert.ok(a && b);
  assert.equal(a.name, 'Golden Alpha 🚀');
  assert.equal(a.symbol, 'GALPHA');
  assert.equal(coinTitle(a), 'Golden Alpha 🚀');
  assert.equal(a.market?.yesPool, 250_000_000n);
  assert.equal(a.marketAddress, account('A: open, one bet').address);
  assert.equal(a.yesWallets, 1);
  assert.equal(a.noWallets, 0);
  assert.equal(b.name, null);
  assert.equal(coinTitle(b), 'C3LQ...vu79');
  assert.equal(b.yesWallets, 0);
  assert.equal(b.noWallets, 1);
  const owner = '8CPEyeMPB4p8dHxEYSFosCGiWcRSon5kXjcXPZDNuDKN';
  assert.equal(positionOf(a, owner)?.position.yesAmount, 250_000_000n);
  assert.equal(positionOf(a, owner)?.lamports, 1_102_360n);
  assert.equal(positionOf(b, owner), null);
  assert.equal(positionOf(a, null), null);
});

test('accounts that do not decode are left out, and a market of another creation time is not used', () => {
  const curve = raw('A: new, nothing bought');
  const broken: RawAccount = { address: 'x', lamports: 1n, data: curve.data.slice(0, 219) };
  const garbage: RawAccount = { address: 'y', lamports: 1n, data: new Uint8Array(112) };
  const later: RawAccount = { ...curve, data: patchCurve(curve.data, { createdAt: CREATED + 5n }) };
  const snap = snapshotOf([broken, later], [garbage, raw('A: open, one bet')], new Map());
  assert.equal(snap.coins.length, 1);
  assert.equal(snap.coins[0]?.market, null);
  assert.equal(snap.coins[0]?.marketAddress, null);
  assert.equal(snap.coins[0]?.positions.length, 0);
});

test('every golden account of the two programs goes through the snapshot without an error', () => {
  const curves = allAccounts().filter((a) => a.kind === 'bondingCurve').map((a) => raw(a.label));
  const markets = allAccounts().filter((a) => a.kind === 'market' || a.kind === 'position').map((a) => raw(a.label));
  const snap = snapshotOf(curves, markets, new Map());
  assert.equal(snap.coins.length, curves.length);
});

test('the clock and a token balance are read from their bytes', () => {
  assert.equal(decodeClock(clockBytes(1_800_000_000n)), 1_800_000_000n);
  assert.throws(() => decodeClock(new Uint8Array(39)));
  const mint = gm.WELL_KNOWN.wsolMint;
  const owner = DEMO_WALLET;
  const data = new Uint8Array(165);
  // mint and owner as the token program stores them, then the amount
  const key = (text: string): Uint8Array => new PublicKey(text).toBytes();
  data.set(key(mint), 0);
  data.set(key(owner), 32);
  new DataView(data.buffer).setBigUint64(64, 123_456_789n, true);
  assert.equal(decodeTokenBalance(data, mint, owner), 123_456_789n);
  assert.equal(decodeTokenBalance(data, owner, mint), null);
  assert.equal(decodeTokenBalance(null, mint, owner), null);
  assert.equal(decodeTokenBalance(data.slice(0, 164), mint, owner), null);
});

function curveRow(seed: number, creator: Uint8Array, createdAt: bigint, realToken?: bigint): RawAccount {
  const base = raw('A: new, nothing bought');
  const patch = realToken === undefined ? { mint: fakeKey(seed), creator, createdAt } : { mint: fakeKey(seed), creator, createdAt, realToken };
  return { address: `curve-${seed}`, lamports: 1n, data: patchCurve(base.data, patch) };
}

test("today's coin: the newest demo coin whose betting is open, else the newest demo coin", () => {
  const demo = new PublicKey(DEMO_WALLET).toBytes();
  const stranger = fakeKey(200);
  const now = CREATED + 100_000n;
  const config = configOf(FRESH_CONFIG);
  const mintOf = (seed: number): string => gm.decodeBondingCurve(curveRow(seed, stranger, 0n).data).mint.toBase58();

  // Demo coins: 1 is old (betting closed by time), 2 is open, 3 is newest but more than half sold.
  const rows = [
    curveRow(1, demo, now - 30_000n),
    curveRow(2, demo, now - 3_000n),
    curveRow(3, demo, now - 1_000n, gm.MIN_TOKENS_LEFT - 1n),
    curveRow(4, stranger, now - 10n),
  ];
  const snap = snapshotOf(rows, [], new Map(), now);
  assert.deepEqual(snap.coins.map((c) => c.mint), [mintOf(4), mintOf(3), mintOf(2), mintOf(1)]);
  assert.equal(chooseFeatured(snap.coins, config, now, DEMO_WALLET)?.mint, mintOf(2));
  assert.deepEqual(openCoins(snap.coins, config, now, null).map((c) => c.mint), [mintOf(4), mintOf(2)]);
  assert.deepEqual(openCoins(snap.coins, config, now, mintOf(4)).map((c) => c.mint), [mintOf(2)]);

  // No demo coin is open: the newest demo coin.
  const closed = snapshotOf([rows[0]!, rows[2]!, rows[3]!], [], new Map(), now);
  assert.equal(chooseFeatured(closed.coins, config, now, DEMO_WALLET)?.mint, mintOf(3));

  // The demo wallet has launched nothing: the same rule over every coin; nothing at all: null.
  const others = snapshotOf([curveRow(5, stranger, now - 40_000n), rows[3]!], [], new Map(), now);
  assert.equal(chooseFeatured(others.coins, config, now, DEMO_WALLET)?.mint, mintOf(4));
  assert.equal(chooseFeatured([], config, now, DEMO_WALLET), null);
});

test('the team wallets are the eight devnet wallets, the demo wallet among them', () => {
  assert.equal(isTeamWallet(DEMO_WALLET), true);
  assert.equal(isTeamWallet('AhV7AcZkfhnjktfjwZJRtf65rkzejU9P97i5eiXtUPu1'), true);
  assert.equal(isTeamWallet(gm.WELL_KNOWN.wsolMint), false);
});

test("a coin's picture: only a team coin whose link points into the page's own coins folder has one", () => {
  const snap = snapshotOf([raw('A: new, nothing bought')], [], new Map());
  const base = snap.coins[0]!;
  // a coin of the demo wallet, as the demo launcher makes them
  const withLink = (uri: string | null) => ({ ...base, creator: DEMO_WALLET, uri });
  assert.equal(COIN_ART_BASE, 'https://djbigzzz.github.io/dumdotfun/coins/');
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}dogewithhat.json`)), './coins/dogewithhat.png');
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}coin-2.json`)), './coins/coin-2.png');
  // the same link on a coin that somebody else launched: no picture
  assert.equal(isTeamWallet(gm.WELL_KNOWN.wsolMint), false);
  assert.equal(coinLogo({ ...withLink(`${COIN_ART_BASE}dogewithhat.json`), creator: gm.WELL_KNOWN.wsolMint }), null);
  // no link, a link that was not read, and every link to somewhere else: no picture
  assert.equal(coinLogo(withLink('')), null);
  assert.equal(coinLogo(withLink(null)), null);
  assert.equal(coinLogo(withLink('https://example.com/coins/dogewithhat.json')), null);
  assert.equal(coinLogo(withLink('https://djbigzzz.github.io/dumdotfun/coins.evil.example/dogewithhat.json')), null);
  // nothing but a plain file name directly in that folder
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}dogewithhat.png`)), null);
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}../dogewithhat.json`)), null);
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}a/b.json`)), null);
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}Dogewithhat.json`)), null);
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}dogewithhat.json?x=1`)), null);
  assert.equal(coinLogo(withLink(`${COIN_ART_BASE}.json`)), null);
  // the letter of a coin without a picture: from its symbol, else from its name, else "?"
  assert.equal(coinLetter({ ...base, name: 'Dogewithhat', symbol: 'HAT' }), 'H');
  assert.equal(coinLetter({ ...base, name: 'zebra', symbol: '' }), 'Z');
  assert.equal(coinLetter({ ...base, name: 'Frog', symbol: '🐸' }), 'F');
  assert.equal(coinLetter({ ...base, name: '!!!', symbol: '$$' }), '?');
});
