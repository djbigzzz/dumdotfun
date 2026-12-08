// The wallets the page talks to: Phantom, Solflare and Backpack through the objects they
// put into the page, and a test wallet that exists on localhost only. The page asks a
// wallet to SIGN, never to send: it sends the signed transaction to devnet itself.

import { Keypair } from '@solana/web3.js';
import type { Transaction } from '@solana/web3.js';
import { burnerNameFrom, isAddress } from '../logic/links.ts';

export type WalletId = 'phantom' | 'solflare' | 'backpack' | 'burner';

export interface WalletChoice {
  readonly id: WalletId;
  readonly label: string;
}

export interface ConnectedWallet {
  readonly id: WalletId;
  readonly label: string;
  readonly address: string;
  signTransaction(transaction: Transaction): Promise<Transaction>;
  disconnect(): Promise<void>;
  /** Calls back when the wallet switches account or disconnects by itself. */
  onChange(listener: (address: string | null) => void): void;
}

/** What Phantom, Solflare and Backpack have in common. */
interface Injected {
  publicKey?: { toBase58?: () => string; toString(): string } | null;
  connect(options?: { onlyIfTrusted?: boolean }): Promise<unknown>;
  disconnect(): Promise<void>;
  signTransaction?(transaction: Transaction): Promise<Transaction>;
  on?(event: string, listener: (value: unknown) => void): void;
}

interface WalletWindow {
  phantom?: { solana?: Injected & { isPhantom?: boolean } };
  solflare?: Injected & { isSolflare?: boolean };
  backpack?: (Injected & { isBackpack?: boolean }) & { solana?: Injected };
}

function injected(id: WalletId): Injected | null {
  const w = window as unknown as WalletWindow;
  if (id === 'phantom') return w.phantom?.solana?.isPhantom === true ? w.phantom.solana : null;
  if (id === 'solflare') return w.solflare !== undefined && typeof w.solflare.connect === 'function' ? w.solflare : null;
  if (id === 'backpack') {
    const b = w.backpack;
    if (b === undefined) return null;
    if (typeof b.signTransaction === 'function') return b;
    if (b.solana !== undefined && typeof b.solana.signTransaction === 'function') return b.solana;
    return null;
  }
  return null;
}

const LABELS: Readonly<Record<WalletId, string>> = { phantom: 'Phantom', solflare: 'Solflare', backpack: 'Backpack', burner: 'Test wallet' };

/** The wallets found in this browser, the local test wallet first when it is allowed. */
export function availableWallets(): WalletChoice[] {
  const out: WalletChoice[] = [];
  const name = burnerName();
  if (name !== null) out.push({ id: 'burner', label: `Test wallet "${name}" (this computer only)` });
  for (const id of ['phantom', 'solflare', 'backpack'] as const) {
    if (injected(id) !== null) out.push({ id, label: LABELS[id] });
  }
  return out;
}

function keyText(key: Injected['publicKey']): string | null {
  if (key === null || key === undefined) return null;
  const text = typeof key.toBase58 === 'function' ? key.toBase58() : key.toString();
  return isAddress(text) ? text : null;
}

function addressOf(provider: Injected): string {
  const text = keyText(provider.publicKey);
  if (text === null) throw new Error('The wallet did not give an address.');
  return text;
}

/**
 * Connects a wallet. `silent` asks only wallets that already trust this page (no window
 * opens) and is used once when the page loads.
 */
export async function connectWallet(id: WalletId, silent = false): Promise<ConnectedWallet> {
  if (id === 'burner') return connectBurner();
  const provider = injected(id);
  if (provider === null) throw new Error(`${LABELS[id]} was not found in this browser.`);
  await provider.connect(silent ? { onlyIfTrusted: true } : undefined);
  const address = addressOf(provider);
  return {
    id,
    label: LABELS[id],
    address,
    async signTransaction(transaction) {
      if (typeof provider.signTransaction !== 'function') throw new Error('This wallet cannot sign a transaction for the page to send.');
      // The account may have been switched inside the wallet since the page connected.
      if (addressOf(provider) !== address) throw new Error('The wallet switched to another account. Connect again.');
      return provider.signTransaction(transaction);
    },
    async disconnect() {
      try {
        await provider.disconnect();
      } catch {
        // The page forgets the wallet either way.
      }
    },
    onChange(listener) {
      if (typeof provider.on !== 'function') return;
      provider.on('disconnect', () => listener(null));
      provider.on('accountChanged', (value) => listener(keyText(value as Injected['publicKey'])));
    },
  };
}

// ---------------------------------------------------------------------------------------
// The test wallet: localhost only
// ---------------------------------------------------------------------------------------

/**
 * The test wallet's name, or null. Decided by the page's own host name, which a page
 * cannot fake: on any host but localhost and 127.0.0.1 this is null whatever the address
 * says, and every function below refuses.
 */
function burnerName(): string | null {
  return burnerNameFrom(window.location.hostname, window.location.search);
}

function connectBurner(): ConnectedWallet {
  const name = burnerName();
  if (name === null) throw new Error('The test wallet exists on localhost only.');
  const storageKey = `gm-test-wallet-${name}`;
  let keypair: Keypair;
  const stored = window.localStorage.getItem(storageKey);
  if (stored !== null) {
    keypair = Keypair.fromSecretKey(Uint8Array.from(JSON.parse(stored) as number[]));
  } else {
    keypair = Keypair.generate();
    window.localStorage.setItem(storageKey, JSON.stringify(Array.from(keypair.secretKey)));
  }
  return {
    id: 'burner',
    label: `Test wallet "${name}"`,
    address: keypair.publicKey.toBase58(),
    async signTransaction(transaction) {
      if (burnerName() !== name) throw new Error('The test wallet exists on localhost only.');
      transaction.partialSign(keypair);
      return transaction;
    },
    async disconnect() {},
    onChange() {},
  };
}

/** True when the local test wallet is allowed here (localhost with ?burner=<name>). */
export function burnerAllowed(): boolean {
  return burnerName() !== null;
}
