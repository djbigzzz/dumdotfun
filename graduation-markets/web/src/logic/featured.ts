// Which coin is "today's coin", and which markets are open. Pure.

import * as gm from '../../../client/gradmarket.ts';
import { viewOf } from './panel.ts';
import { newestFirst } from './snapshot.ts';
import type { Coin } from './snapshot.ts';

export function bettingOpen(coin: Coin, config: gm.LaunchpadConfig, now: bigint): boolean {
  return gm.bettingStatus(viewOf(coin, config, now)).open;
}

/**
 * Today's coin: the newest token created by the demo wallet whose market is still open for
 * betting; if none is open, the newest of its tokens. When the demo wallet has launched
 * nothing, the same rule over every token, so the page is never empty while a token exists.
 */
export function chooseFeatured(coins: readonly Coin[], config: gm.LaunchpadConfig, now: bigint, demoWallet: string): Coin | null {
  const sorted = [...coins].sort(newestFirst);
  const demo = sorted.filter((c) => c.creator === demoWallet);
  const pool = demo.length > 0 ? demo : sorted;
  return pool.find((c) => bettingOpen(c, config, now)) ?? pool[0] ?? null;
}

/** The coins whose betting is open now, newest first, without `except`. */
export function openCoins(coins: readonly Coin[], config: gm.LaunchpadConfig, now: bigint, except: string | null): Coin[] {
  return [...coins].sort(newestFirst).filter((c) => c.mint !== except && bettingOpen(c, config, now));
}
