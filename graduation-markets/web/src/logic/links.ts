// Addresses of pages and links: the page's own routes (in the part after #, so the folder
// needs no server rules), the explorer, X, Phantom, the RPC choice and the test wallet's
// gate. Pure: the browser's location is passed in.

import { PublicKey } from '@solana/web3.js';
import { DEFAULT_RPC_URL, EXPLORER_URL } from './config.ts';

export type Route = { readonly page: 'home' } | { readonly page: 'coin'; readonly mint: string } | { readonly page: 'bad-link' };

/** True for the canonical base58 text of a 32-byte address. */
export function isAddress(text: string): boolean {
  if (!/^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(text)) return false;
  try {
    return new PublicKey(text).toBase58() === text;
  } catch {
    return false;
  }
}

/**
 * "#/coin/<mint>" is a coin's page; a "#/coin/..." link without a valid address is a broken
 * link (said so, instead of silently showing another coin); everything else is the home page.
 */
export function parseRoute(hash: string): Route {
  if (!hash.startsWith('#/coin/')) return { page: 'home' };
  const match = /^#\/coin\/([^/?#]+)\/?$/.exec(hash);
  if (match !== null && match[1] !== undefined && isAddress(match[1])) return { page: 'coin', mint: match[1] };
  return { page: 'bad-link' };
}

export function coinHash(mint: string): string {
  return `#/coin/${mint}`;
}

/** The page's address without query and hash: where the built folder is served. */
export function pageBase(origin: string, pathname: string): string {
  return `${origin}${pathname}`;
}

/** The address of a coin's page, for sharing. */
export function coinUrl(origin: string, pathname: string, mint: string): string {
  return `${pageBase(origin, pathname)}${coinHash(mint)}`;
}

/** X's post window with a text and a link. Nothing is posted until the visitor posts it. */
export function tweetUrl(text: string, url: string): string {
  return `https://twitter.com/intent/tweet?text=${encodeURIComponent(text)}&url=${encodeURIComponent(url)}`;
}

/** Opens `pageUrl` inside Phantom's own browser on a phone. */
export function phantomBrowseUrl(pageUrl: string, origin: string): string {
  return `https://phantom.app/ul/browse/${encodeURIComponent(pageUrl)}?ref=${encodeURIComponent(origin)}`;
}

export function explorerTxUrl(signature: string): string {
  return `${EXPLORER_URL}/tx/${signature}?cluster=devnet`;
}

export function explorerAddressUrl(address: string): string {
  return `${EXPLORER_URL}/address/${address}?cluster=devnet`;
}

/**
 * The RPC to read and send with: ?rpc=<url> when it is an https address (or http on this
 * computer), else the public devnet RPC. Whatever it is, the page checks its genesis hash
 * and works only with devnet.
 */
export function rpcUrlFrom(search: string): string {
  const value = new URLSearchParams(search).get('rpc');
  if (value === null || value === '') return DEFAULT_RPC_URL;
  try {
    const url = new URL(value);
    const local = url.hostname === 'localhost' || url.hostname === '127.0.0.1';
    if (url.protocol === 'https:' || (url.protocol === 'http:' && local)) return url.toString();
  } catch {
    // Not an address: the default is used.
  }
  return DEFAULT_RPC_URL;
}

/** The host of an RPC other than the public devnet RPC, or null when it is the public one. */
export function customRpcHost(url: string): string | null {
  try {
    const host = new URL(url).host;
    return host === new URL(DEFAULT_RPC_URL).host ? null : host;
  } catch {
    return url;
  }
}

/**
 * The name of the local test wallet, or null. It exists only when the page itself runs on
 * localhost or 127.0.0.1 AND the address has ?burner=<name>. On any other host this
 * returns null whatever the address says.
 */
export function burnerNameFrom(hostname: string, search: string): string | null {
  if (hostname !== 'localhost' && hostname !== '127.0.0.1') return null;
  const name = new URLSearchParams(search).get('burner');
  if (name === null || !/^[a-z0-9-]{1,24}$/.test(name)) return null;
  return name;
}
