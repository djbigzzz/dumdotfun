// From raw account bytes to what the page shows. Pure: no network, no React. Every decoder
// is gradmarket's; an account that does not decode is left out, never guessed.

import { PublicKey } from '@solana/web3.js';
import * as gm from '../../../client/gradmarket.ts';
import { COIN_ART_BASE, isTeamWallet } from './config.ts';
import { decodeRentSysvar } from './rent.ts';
import type { RentPrice } from './rent.ts';

/** An account as the RPC returned it. */
export interface RawAccount {
  readonly address: string;
  readonly lamports: bigint;
  readonly data: Uint8Array;
}

/** A wallet's position in one market, with the deposit its account holds. */
export interface PositionRow {
  readonly address: string;
  readonly lamports: bigint;
  readonly position: gm.Position;
}

/** One token of the launchpad with its market (null while nobody has bet). */
export interface Coin {
  readonly mint: string;
  readonly curve: gm.BondingCurve;
  readonly creator: string;
  readonly market: gm.Market | null;
  /** The market account's address, when the market exists. */
  readonly marketAddress: string | null;
  /** Positions that have not been claimed, on this coin's market. */
  readonly positions: readonly PositionRow[];
  /** Wallets with an unclaimed stake on each side. */
  readonly yesWallets: number;
  readonly noWallets: number;
  /** Name and symbol from the token's metadata account; null when it could not be read. */
  readonly name: string | null;
  readonly symbol: string | null;
  /** The metadata link given at the launch ('' when none was given); null when it could not be read. */
  readonly uri: string | null;
}

export interface Snapshot {
  /** The cluster's clock (seconds) when it was read. */
  readonly clusterNow: bigint;
  readonly config: gm.LaunchpadConfig;
  readonly rent: RentPrice;
  /** Every token of the launchpad, newest first. */
  readonly coins: readonly Coin[];
}

/** The Clock sysvar's unix_timestamp (40 bytes; the timestamp is the last 8). */
export function decodeClock(data: Uint8Array): bigint {
  if (!(data instanceof Uint8Array) || data.length !== 40) throw new RangeError('the Clock sysvar is 40 bytes');
  return new DataView(data.buffer, data.byteOffset, data.byteLength).getBigInt64(32, true);
}

/** The token amount of an SPL token account of `owner` for `mint`; null when it is not one. */
export function decodeTokenBalance(data: Uint8Array | null, mint: string, owner: string): bigint | null {
  if (data === null || data.length !== 165) return null;
  const key = (offset: number): string => new PublicKey(data.slice(offset, offset + 32)).toBase58();
  if (key(0) !== mint || key(32) !== owner) return null;
  return new DataView(data.buffer, data.byteOffset, data.byteLength).getBigUint64(64, true);
}

export interface RawSnapshot {
  /** The launchpad's accounts of 220 bytes (its curves). */
  readonly curves: readonly RawAccount[];
  /** Every account of graduation_markets (markets of 112 bytes, positions of 89). */
  readonly marketAccounts: readonly RawAccount[];
  readonly config: Uint8Array;
  readonly clock: Uint8Array;
  readonly rent: Uint8Array;
  /** Metadata account data by mint, for the mints that were read (null: no such account). */
  readonly metadata: ReadonlyMap<string, Uint8Array | null>;
}

export function buildSnapshot(raw: RawSnapshot): Snapshot {
  const config = gm.decodeLaunchpadConfig(raw.config);
  const clusterNow = decodeClock(raw.clock);
  const rent = decodeRentSysvar(raw.rent);

  const markets = new Map<string, { address: string; market: gm.Market }>();
  const positionsByMarket = new Map<string, PositionRow[]>();
  for (const account of raw.marketAccounts) {
    try {
      if (account.data.length === gm.MARKET_SIZE) {
        const market = gm.decodeMarket(account.data);
        markets.set(market.mint.toBase58(), { address: account.address, market });
      } else if (account.data.length === gm.POSITION_SIZE) {
        const position = gm.decodePosition(account.data);
        const key = position.market.toBase58();
        const rows = positionsByMarket.get(key) ?? [];
        rows.push({ address: account.address, lamports: account.lamports, position });
        positionsByMarket.set(key, rows);
      }
    } catch {
      // Not a market or position this page understands: left out.
    }
  }

  const coins: Coin[] = [];
  for (const account of raw.curves) {
    let curve: gm.BondingCurve;
    try {
      curve = gm.decodeBondingCurve(account.data);
    } catch {
      continue;
    }
    const mint = curve.mint.toBase58();
    const found = markets.get(mint) ?? null;
    // A market counts only if it was made for this curve (same creation time).
    const market = found !== null && found.market.createdAt === curve.createdAt ? found.market : null;
    const marketAddress = market !== null && found !== null ? found.address : null;
    const positions = marketAddress === null ? [] : (positionsByMarket.get(marketAddress) ?? []);
    let name: string | null = null;
    let symbol: string | null = null;
    let uri: string | null = null;
    const metadata = raw.metadata.get(mint);
    if (metadata !== undefined && metadata !== null) {
      try {
        const decoded = gm.decodeTokenMetadata(metadata);
        if (decoded.mint.toBase58() === mint) {
          name = decoded.name;
          symbol = decoded.symbol;
          uri = decoded.uri;
        }
      } catch {
        // Unreadable metadata: the coin is shown by its address.
      }
    }
    coins.push({
      mint,
      curve,
      creator: curve.creator.toBase58(),
      market,
      marketAddress,
      positions,
      yesWallets: positions.filter((p) => p.position.yesAmount > 0n).length,
      noWallets: positions.filter((p) => p.position.noAmount > 0n).length,
      name,
      symbol,
      uri,
    });
  }
  coins.sort(newestFirst);
  return { clusterNow, config, rent, coins };
}

/** Newest first; coins created in the same second in a fixed order (by address). */
export function newestFirst(a: Coin, b: Coin): number {
  if (a.curve.createdAt !== b.curve.createdAt) return a.curve.createdAt > b.curve.createdAt ? -1 : 1;
  return a.mint < b.mint ? -1 : a.mint > b.mint ? 1 : 0;
}

/** The unclaimed position of `wallet` on this coin's market, or null. */
export function positionOf(coin: Coin, wallet: string | null): PositionRow | null {
  if (wallet === null) return null;
  return coin.positions.find((p) => p.position.owner.toBase58() === wallet) ?? null;
}

/**
 * The picture of a coin, when the page carries one: a coin launched by one of the team's
 * wallets whose metadata link points into the page's own "coins" folder
 * (.../coins/dogewithhat.json) is drawn with the picture beside that file
 * (coins/dogewithhat.png, a path relative to the page). Any other coin has no picture here:
 * the page never loads a picture from an address that somebody typed at a launch, and a
 * stranger's coin that names the team's file does not get the team's picture.
 */
export function coinLogo(coin: Coin, base: string = COIN_ART_BASE): string | null {
  if (coin.uri === null || !isTeamWallet(coin.creator) || !coin.uri.startsWith(base)) return null;
  const match = /^([a-z0-9][a-z0-9-]{0,31})\.json$/.exec(coin.uri.slice(base.length));
  return match === null ? null : `./coins/${match[1]}.png`;
}

/** The letter on the round mark of a coin without a picture: the first of its symbol, else of its name. */
export function coinLetter(coin: Coin): string {
  const first = (text: string): string => text.replace(/[^A-Za-z0-9]/g, '').charAt(0).toUpperCase();
  return first(coin.symbol ?? '') || first(coinTitle(coin)) || '?';
}

/** The name to show: the token's name, or its short address when the name is not readable. */
export function coinTitle(coin: Coin): string {
  const name = coin.name === null ? '' : coin.name.trim();
  return name === '' ? `${coin.mint.slice(0, 4)}...${coin.mint.slice(-4)}` : name;
}
