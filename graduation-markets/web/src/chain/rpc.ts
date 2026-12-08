// The page's one connection to Solana devnet. Reads are retried with pauses, because the
// public RPC limits requests; the page shows "network busy" meanwhile instead of breaking.
// Before anything is sent, the RPC's genesis hash must be devnet's.

import { Connection } from '@solana/web3.js';
import { DEVNET_GENESIS_HASH } from '../logic/config.ts';

export type NetState = 'ok' | 'busy';

const RETRY_PAUSES_MS = [700, 1_800, 4_000];

function pause(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Thrown when the RPC is not Solana devnet. Nothing is read or sent through it. */
export class NotDevnetError extends Error {
  constructor() {
    super('This RPC is not Solana devnet. The page works on devnet only, so nothing was read or sent.');
    this.name = 'NotDevnetError';
  }
}

export class Rpc {
  readonly url: string;
  readonly connection: Connection;
  private devnetCheck: Promise<void> | null = null;
  private listener: (state: NetState) => void = () => {};

  constructor(url: string) {
    this.url = url;
    // web3.js would retry a rate-limited request on its own, silently and for long; the
    // page retries itself so that it can say what is happening.
    this.connection = new Connection(url, { commitment: 'confirmed', disableRetryOnRateLimit: true });
  }

  onState(listener: (state: NetState) => void): void {
    this.listener = listener;
  }

  /** Runs a read, again after a pause when it fails (rate limit, network), up to four times. */
  async read<T>(fn: (connection: Connection) => Promise<T>): Promise<T> {
    let lastError: unknown = null;
    for (let attempt = 0; attempt <= RETRY_PAUSES_MS.length; attempt++) {
      try {
        const result = await fn(this.connection);
        this.listener('ok');
        return result;
      } catch (e) {
        lastError = e;
        this.listener('busy');
        const wait = RETRY_PAUSES_MS[attempt];
        if (wait === undefined) break;
        await pause(wait);
      }
    }
    throw lastError;
  }

  /** Resolves only if the RPC's cluster is devnet. Asked once; asked again after a failure. */
  ensureDevnet(): Promise<void> {
    if (this.devnetCheck === null) {
      this.devnetCheck = this.read((c) => c.getGenesisHash()).then((hash) => {
        if (hash !== DEVNET_GENESIS_HASH) throw new NotDevnetError();
      });
      this.devnetCheck.catch((e: unknown) => {
        if (!(e instanceof NotDevnetError)) this.devnetCheck = null;
      });
    }
    return this.devnetCheck;
  }
}
