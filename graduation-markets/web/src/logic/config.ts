// Fixed facts of the page. No secrets: only public addresses.

import type { Cluster } from '../../../client/gradmarket.ts';

/** The page works on Solana devnet only. */
export const CLUSTER: Cluster = 'devnet';

/** The genesis hash of Solana devnet. The page refuses an RPC of any other cluster. */
export const DEVNET_GENESIS_HASH = 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG';

/** The public devnet RPC. Replaceable with ?rpc=<url> in the page's address. */
export const DEFAULT_RPC_URL = 'https://api.devnet.solana.com';

/** The demo launcher: the creator of the featured demo coins. */
export const DEMO_WALLET = 'Hu2Yckbp52wUgcXFiJPEgAXErUUFKemCPCrZG6wQuiU1';

/**
 * The team's devnet wallets. A coin created by one of them is labelled "demo"; the small
 * print says that they bet on demo coins.
 */
export const TEAM_WALLETS: readonly string[] = Object.freeze([
  DEMO_WALLET,
  'AhV7AcZkfhnjktfjwZJRtf65rkzejU9P97i5eiXtUPu1',
  '46zb47rKeV1gT9SQLZbAWeqBSgShmQtei5JU3Wuhz7kX',
  'EQX5DrCgbeQYPyCwRpteKBPRirGau4U71vfFVHNcgEZz',
  '2i2ddwzic2UjPud7EdWcSZWZbpqeAq22BTMxgxAtM4LF',
  'A9Xe4ommpk8vemJbxTKz4yqJ74UXQabmeRZxc7uLfp7w',
  '3tKyQnG95gHLc1SAWvGRbaaBcQJtE1tCaFuxMuaoVzmN',
  '2yuCdKfLyKsWb7RdYLExG571EE5BeBppYqx1uhBZ5oUj',
]);

/** The chain is read again at most this often. */
export const REFRESH_MS = 15_000;

/** The quick bet buttons, in lamports: 0.05 and 0.25 SOL. */
export const QUICK_BETS: readonly bigint[] = Object.freeze([50_000_000n, 250_000_000n]);

/** The quick amounts of the buy box, in lamports: 0.1, 0.5 and 1 SOL. */
export const QUICK_BUYS: readonly bigint[] = Object.freeze([100_000_000n, 500_000_000n, 1_000_000_000n]);

/** The quick amounts of the sell box: a share of what the wallet holds, in percent. */
export const QUICK_SELLS: readonly number[] = Object.freeze([25, 50, 100]);

/** Compute units asked for a launch (create_token), as the scripts ask for it. */
export const LAUNCH_COMPUTE_UNITS = 300_000;

/**
 * Where the page's own coin pictures are published. A coin whose metadata link is
 * <this><name>.json is drawn with the picture coins/<name>.png that the page itself carries.
 */
export const COIN_ART_BASE = 'https://djbigzzz.github.io/dumdotfun/coins/';

export const FAUCET_URL = 'https://faucet.solana.com';
export const EXPLORER_URL = 'https://explorer.solana.com';

/** True when `address` is one of the team's wallets. */
export function isTeamWallet(address: string): boolean {
  return TEAM_WALLETS.includes(address);
}
