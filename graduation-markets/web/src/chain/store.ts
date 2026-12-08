// The page's state outside React: what was read from devnet, the connected wallet, and the
// one transaction in progress. The chain is read again every 15 seconds at most while the
// page is visible, and once right after a transaction of the visitor's own.

import type { Keypair } from '@solana/web3.js';
import type { Blockhash, BuiltAction } from '../logic/actions.ts';
import { REFRESH_MS } from '../logic/config.ts';
import { rpcUrlFrom } from '../logic/links.ts';
import { load } from './loader.ts';
import type { Loaded } from './loader.ts';
import { NotDevnetError, Rpc } from './rpc.ts';
import { ActionFailure, signSendConfirm } from './send.ts';
import type { Step } from './send.ts';
import { availableWallets, burnerAllowed, connectWallet } from './wallets.ts';
import type { ConnectedWallet, WalletChoice, WalletId } from './wallets.ts';

export interface Activity {
  /** "Bet 0.05 SOL on Believers" */
  readonly title: string;
  readonly step: Step | 'done' | 'failed';
  readonly signature: string | null;
  /** The sentence of a failure. */
  readonly message: string | null;
}

export interface WalletInfo {
  readonly id: WalletId;
  readonly label: string;
  readonly address: string;
}

export interface AppState {
  readonly loaded: Loaded | null;
  /** loading: first read. ok. busy: a read failed and is retried. not-devnet: the RPC is another cluster. */
  readonly net: 'loading' | 'ok' | 'busy' | 'not-devnet';
  readonly wallet: WalletInfo | null;
  readonly walletBusy: boolean;
  readonly walletError: string | null;
  readonly activity: Activity | null;
}

export class AppStore {
  private state: AppState = { loaded: null, net: 'loading', wallet: null, walletBusy: false, walletError: null, activity: null };
  private readonly listeners = new Set<() => void>();
  private readonly rpc: Rpc;
  private connected: ConnectedWallet | null = null;
  private focusMint: string | null = null;
  private loading = false;
  private again = false;
  private lastLoadStarted = 0;
  private started = false;

  constructor() {
    this.rpc = new Rpc(rpcUrlFrom(window.location.search));
    this.rpc.onState((net) => {
      if (this.state.net === 'not-devnet') return;
      // "busy" is shown only while there is nothing fresher to show than a failed read.
      if (net === 'busy') this.set({ net: 'busy' });
    });
  }

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly getState = (): AppState => this.state;

  get rpcUrl(): string {
    return this.rpc.url;
  }

  private set(patch: Partial<AppState>): void {
    this.state = { ...this.state, ...patch };
    for (const listener of this.listeners) listener();
  }

  /** Starts reading. Called once. */
  start(): void {
    if (this.started) return;
    this.started = true;
    void this.refresh();
    window.setInterval(() => {
      if (!document.hidden) void this.refresh();
    }, REFRESH_MS);
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden && Date.now() - this.lastLoadStarted >= REFRESH_MS) void this.refresh();
    });
    // A wallet that already trusts the page reconnects without a window. Wallets put
    // themselves into the page a moment after it loads.
    window.setTimeout(() => {
      if (this.connected !== null) return;
      if (burnerAllowed()) void this.connect('burner');
      else if (availableWallets().some((w) => w.id === 'phantom')) void this.connect('phantom', true);
    }, 400);
  }

  /** The coin in front: its token balance is read together with the wallet. */
  setFocus(mint: string | null): void {
    if (mint === this.focusMint) return;
    this.focusMint = mint;
    const funds = this.state.loaded?.funds ?? null;
    if (this.connected !== null && mint !== null && (funds === null || funds.mint !== mint)) void this.refresh();
  }

  async refresh(): Promise<void> {
    if (this.state.net === 'not-devnet') return;
    if (this.loading) {
      this.again = true;
      return;
    }
    this.loading = true;
    this.lastLoadStarted = Date.now();
    try {
      const wallet = this.connected === null ? null : this.connected.address;
      const loaded = await load(this.rpc, wallet, this.focusMint);
      // A read that was started for another wallet is not shown for this one.
      const now = this.connected === null ? null : this.connected.address;
      this.set({ loaded: now === wallet ? loaded : { ...loaded, funds: null }, net: 'ok' });
    } catch (e) {
      this.set({ net: e instanceof NotDevnetError ? 'not-devnet' : 'busy' });
    } finally {
      this.loading = false;
      if (this.again) {
        this.again = false;
        void this.refresh();
      }
    }
  }

  walletChoices(): WalletChoice[] {
    return availableWallets();
  }

  async connect(id: WalletId, silent = false): Promise<void> {
    if (this.state.walletBusy) return;
    this.set({ walletBusy: true, walletError: null });
    try {
      const wallet = await connectWallet(id, silent);
      this.connected = wallet;
      wallet.onChange((address) => {
        if (this.connected !== wallet) return;
        // Another account in the wallet: the page forgets the old one. Connect again to use the new one.
        if (address !== wallet.address) this.forget();
      });
      this.set({ wallet: { id: wallet.id, label: wallet.label, address: wallet.address }, walletBusy: false });
      void this.refresh();
    } catch (e) {
      const message = silent ? null : e instanceof Error && /reject|denied|cancel/i.test(e.message) ? 'You cancelled in the wallet.' : 'The wallet did not connect. Unlock it and try again.';
      this.set({ walletBusy: false, walletError: message });
    }
  }

  private forget(): void {
    this.connected = null;
    const loaded = this.state.loaded;
    this.set({ wallet: null, loaded: loaded === null ? null : { ...loaded, funds: null } });
  }

  async disconnect(): Promise<void> {
    const wallet = this.connected;
    this.forget();
    if (wallet !== null) await wallet.disconnect();
  }

  /**
   * Builds, signs, sends and confirms one transaction, showing each step. One at a time.
   * Returns the signature, or null when it failed (the reason is in `activity`).
   */
  async run(title: string, build: (recent: Blockhash) => BuiltAction, extraSigners: readonly Keypair[] = []): Promise<string | null> {
    const wallet = this.connected;
    const running = this.state.activity;
    if (running !== null && running.step !== 'done' && running.step !== 'failed') return null;
    if (wallet === null) {
      this.set({ activity: { title, step: 'failed', signature: null, message: 'Connect a wallet first.' } });
      return null;
    }
    this.set({ activity: { title, step: 'preparing', signature: null, message: null } });
    try {
      const signature = await signSendConfirm(this.rpc, wallet, build, extraSigners, (step, sig) => {
        this.set({ activity: { title, step, signature: sig, message: null } });
      });
      this.set({ activity: { title, step: 'done', signature, message: null } });
      // Read the result at once, and once more a moment later: the public RPC's answers
      // can lag a second or two behind a confirmation.
      void this.refresh();
      window.setTimeout(() => void this.refresh(), 3_000);
      return signature;
    } catch (e) {
      const failure = e instanceof ActionFailure ? e : new ActionFailure('That did not work. Nothing was sent. Try again.', null);
      this.set({ activity: { title, step: 'failed', signature: failure.signature, message: failure.sentence } });
      if (failure.signature !== null) {
        // It was sent: whatever became of it shows on the page as soon as the network answers.
        void this.refresh();
        window.setTimeout(() => void this.refresh(), 5_000);
        window.setTimeout(() => void this.refresh(), 20_000);
      }
      return null;
    }
  }

  dismissActivity(): void {
    const activity = this.state.activity;
    if (activity !== null && (activity.step === 'done' || activity.step === 'failed')) this.set({ activity: null });
  }
}
