// The parts of the page around the coin: the top, the wallet button and its menu, how it
// works, the list of launches, the launch form, what comes next, the small print and the
// message that follows a transaction.

import { useState } from 'react';
import { Keypair } from '@solana/web3.js';
import type { Activity, AppState } from '../chain/store.ts';
import type { WalletChoice } from '../chain/wallets.ts';
import * as gm from '../../../client/gradmarket.ts';
import { buildLaunchAction } from '../logic/actions.ts';
import { CLUSTER, FAUCET_URL, isTeamWallet } from '../logic/config.ts';
import { ago, curveProgressBps, percent, shortAddress, sol, utcMoment } from '../logic/format.ts';
import { coinHash, explorerAddressUrl, explorerTxUrl, phantomBrowseUrl } from '../logic/links.ts';
import { marketLabel, oldLimitNote } from '../logic/panel.ts';
import { coinTitle } from '../logic/snapshot.ts';
import type { Snapshot } from '../logic/snapshot.ts';
import { checkLaunch } from '../logic/trade.ts';
import { CoinMark } from './CoinMark.tsx';
import { store } from './hooks.ts';

/** Scrolls to a part of this page. (The part of the address after # is the route, so links cannot do it.) */
export function goTo(id: string): void {
  const target = document.getElementById(id);
  if (target === null) return;
  if (target instanceof HTMLDetailsElement) target.open = true;
  target.scrollIntoView({ behavior: 'smooth', block: 'start' });
}

// ---------------------------------------------------------------------------------------
// Top
// ---------------------------------------------------------------------------------------

/** One line on what this is. The page's name is read aloud, not shown: the coin's question is the headline. */
export function Hero() {
  return (
    <section className="hero">
      <h1 className="sr-only">Will it graduate?</h1>
      <p className="lead">Every coin launched here gets its own prediction market: will its curve sell out within 7 days?</p>
    </section>
  );
}

export function TopNav() {
  return (
    <nav className="top-nav" aria-label="On this page">
      <button type="button" className="nav-link" onClick={() => goTo('how')}>
        How it works
      </button>
      <button type="button" className="nav-link" onClick={() => goTo('launches')}>
        All launches
      </button>
      <button type="button" className="nav-link" onClick={() => goTo('launch')}>
        Launch a coin
      </button>
    </nav>
  );
}

// ---------------------------------------------------------------------------------------
// How it works, and the help for a first visit
// ---------------------------------------------------------------------------------------

export function HowItWorks({ walletFound }: { readonly walletFound: boolean }) {
  const here = window.location.href;
  return (
    <section className="how" id="how">
      <h2>How it works</h2>
      <ol className="steps">
        <li>
          <h3>A coin launches</h3>
          <p>Every coin starts on a curve. If the curve sells out within 7 days of launch, the coin graduates.</p>
        </li>
        <li>
          <h3>You pick a side</h3>
          <p>Believers bet that it sells out. Doubters bet that it does not. Betting is open for up to 6 hours; it closes earlier once half of the curve is sold.</p>
        </li>
        <li>
          <h3>The chain decides</h3>
          <p>Nobody reports the result: the market program reads the launchpad's own account of the coin. Winners get their stake back and split the losers' stakes.</p>
        </li>
      </ol>
      <details className="setup" id="setup">
        <summary>First time? Set up a devnet wallet in 2 minutes</summary>
        <ol>
          <li>
            <strong>Open this page in a wallet.</strong> On a computer: Phantom, Solflare or Backpack in your browser. On a phone:{' '}
            <a href={phantomBrowseUrl(here, window.location.origin)}>Open in Phantom</a>.{!walletFound && <span className="hint"> No wallet was found in this browser yet.</span>}
          </li>
          <li>
            <strong>Switch the wallet to Solana devnet.</strong> In Phantom: Settings, Developer Settings, turn on Testnet Mode and choose Solana Devnet. In Solflare or Backpack: choose Devnet in the
            wallet's network settings. If the wallet warns that the transaction may fail, it is probably still on mainnet.
          </li>
          <li>
            <strong>Get free devnet SOL</strong> at{' '}
            <a href={FAUCET_URL} target="_blank" rel="noreferrer noopener">
              faucet.solana.com
            </a>
            . Paste your wallet's address there. 0.5 SOL is plenty.
          </li>
        </ol>
      </details>
    </section>
  );
}

// ---------------------------------------------------------------------------------------
// Wallet
// ---------------------------------------------------------------------------------------

interface WalletButtonProps {
  readonly state: AppState;
  readonly menuOpen: boolean;
  readonly onToggle: () => void;
}

export function WalletButton({ state, menuOpen, onToggle }: WalletButtonProps) {
  const wallet = state.wallet;
  const funds = state.loaded?.funds ?? null;
  const balance = wallet !== null && funds !== null && funds.address === wallet.address ? funds.balance : null;
  return (
    <button type="button" className={`btn wallet-btn ${wallet === null ? 'btn-primary' : 'wallet-on'}`} aria-expanded={menuOpen} onClick={onToggle}>
      {wallet === null ? (
        state.walletBusy ? 'Connecting...' : 'Connect wallet'
      ) : (
        <>
          <span className="wallet-addr">{shortAddress(wallet.address)}</span>
          <span className="wallet-sol">{balance === null ? 'reading...' : `${sol(balance)} SOL`}</span>
        </>
      )}
    </button>
  );
}

export function WalletMenu({ state, choices, onClose }: { readonly state: AppState; readonly choices: readonly WalletChoice[]; readonly onClose: () => void }) {
  const wallet = state.wallet;
  const [copied, setCopied] = useState(false);
  const showSetup = (): void => {
    onClose();
    goTo('setup');
  };
  if (wallet !== null) {
    return (
      <div className="wallet-menu">
        <p>
          Connected with {wallet.label}: <span className="mono break">{wallet.address}</span>
        </p>
        <div className="menu-row">
          <button
            type="button"
            className="btn"
            onClick={() => {
              void navigator.clipboard?.writeText(wallet.address).then(() => setCopied(true));
            }}
          >
            {copied ? 'Address copied' : 'Copy address'}
          </button>
          <a className="btn" href={FAUCET_URL} target="_blank" rel="noreferrer noopener">
            Get devnet SOL
          </a>
          <button
            type="button"
            className="btn"
            onClick={() => {
              void store.disconnect();
              onClose();
            }}
          >
            Disconnect
          </button>
        </div>
        {wallet.id === 'burner' && <p className="note">This is a test wallet kept in this browser on this computer. Send it devnet SOL to use it.</p>}
        <button type="button" className="link" onClick={onClose}>
          Close
        </button>
      </div>
    );
  }
  return (
    <div className="wallet-menu">
      {choices.length === 0 ? (
        <>
          <p>No wallet was found in this browser.</p>
          <p>
            On a phone, open this page inside Phantom: <a href={phantomBrowseUrl(window.location.href, window.location.origin)}>Open in Phantom</a>. On a computer, add Phantom, Solflare or
            Backpack to your browser and load this page again.
          </p>
        </>
      ) : (
        <>
          <p>Choose a wallet. The page only asks it to sign; it sends to devnet itself.</p>
          <div className="menu-row">
            {choices.map((choice) => (
              <button
                key={choice.id}
                type="button"
                className="btn btn-primary"
                disabled={state.walletBusy}
                onClick={() => {
                  void store.connect(choice.id).then(() => {
                    if (store.getState().wallet !== null) onClose();
                  });
                }}
              >
                {choice.label}
              </button>
            ))}
          </div>
        </>
      )}
      <p className="note">
        Switch the wallet to Solana devnet first.{' '}
        <button type="button" className="link" onClick={showSetup}>
          How to set it up
        </button>
      </p>
      {state.walletError !== null && <p className="problem">{state.walletError}</p>}
      <button type="button" className="link" onClick={onClose}>
        Close
      </button>
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// All launches
// ---------------------------------------------------------------------------------------

const PAGE = 30;

export function LaunchList({ snapshot, now, current }: { readonly snapshot: Snapshot; readonly now: bigint; readonly current: string | null }) {
  const [shown, setShown] = useState(PAGE);
  const coins = snapshot.coins;
  // For as long as a coin with the old limit can still wait for its result, the list says so.
  const oldLimit = oldLimitNote(now);
  return (
    <section className="launches" id="launches">
      <div className="section-head">
        <h2>All launches</h2>
        {coins.length > 0 && (
          <p className="note">
            {coins.length} coin{coins.length === 1 ? '' : 's'}, newest first. Every one has its own Believers vs Doubters market.
            {oldLimit !== null && ` ${oldLimit}`}
          </p>
        )}
      </div>
      {coins.length === 0 ? (
        <p className="plain">No coin has been launched on this launchpad yet. Launch the first one below.</p>
      ) : (
        <>
          <ul className="launch-list">
            {coins.slice(0, shown).map((coin) => {
              const label = marketLabel(coin, snapshot.config, now);
              const bps = curveProgressBps(coin.curve);
              const age = now - coin.curve.createdAt;
              const market = coin.market;
              return (
                <li key={coin.mint} className={coin.mint === current ? 'launch-row launch-current' : 'launch-row'}>
                  <a href={coinHash(coin.mint)}>
                    <span className="launch-name">
                      <span className="launch-coin">
                        <CoinMark coin={coin} size={24} />
                        {coinTitle(coin)}
                      </span>
                      {coin.symbol !== null && coin.symbol !== '' && <span className="symbol"> ${coin.symbol}</span>}
                      {isTeamWallet(coin.creator) && <span className="tag tag-demo">demo</span>}
                    </span>
                    <span className="launch-curve">
                      <span className="mini-progress" aria-hidden="true">
                        <span style={{ width: `${Math.min(100, bps / 100)}%` }} />
                      </span>
                      <span className="launch-sold">{coin.curve.migrated ? 'On Raydium' : coin.curve.complete ? 'Sold out' : `${percent(bps)} sold`}</span>
                    </span>
                    <span className="launch-pools">
                      {market === null ? (
                        'no bets'
                      ) : (
                        <>
                          <span className="yes">{sol(market.yesPool)}</span> vs <span className="no">{sol(market.noPool)}</span> SOL
                        </>
                      )}
                    </span>
                    <span className={`chip chip-${label.kind}`}>{label.text}</span>
                    <span className="launch-age">{ago(age > 0n ? age : 0n)}</span>
                  </a>
                </li>
              );
            })}
          </ul>
          {coins.length > shown && (
            <button type="button" className="btn" onClick={() => setShown(shown + PAGE)}>
              Show more
            </button>
          )}
        </>
      )}
    </section>
  );
}

// ---------------------------------------------------------------------------------------
// Launch a coin
// ---------------------------------------------------------------------------------------

interface LaunchFormProps {
  readonly snapshot: Snapshot;
  readonly wallet: string | null;
  readonly balance: bigint | null;
  readonly busy: boolean;
  readonly onNeedWallet: () => void;
}

export function LaunchForm({ snapshot, wallet, balance, busy, onNeedWallet }: LaunchFormProps) {
  const [name, setName] = useState('');
  const [symbol, setSymbol] = useState('');
  const [link, setLink] = useState('');
  const check = checkLaunch({ name, symbol, link }, snapshot.rent, wallet === null ? null : balance);
  const touched = name !== '' || symbol !== '' || link !== '';
  const paused = gm.isLaunchpadPaused(snapshot.config, snapshot.clusterNow);
  // A connected wallet whose SOL is not read yet is not asked to sign: the launch could fail.
  const unread = wallet !== null && balance === null;

  const launch = async (): Promise<void> => {
    if (wallet === null) return onNeedWallet();
    if (!check.ok || unread || paused) return;
    // The new coin's own key: made here for this one launch, used to sign it, then dropped.
    const mint = Keypair.generate();
    const address = mint.publicKey.toBase58();
    const signature = await store.run(`Launch ${check.name}`, (recent) => buildLaunchAction(wallet, address, check.name, check.symbol, check.uri, recent), [mint]);
    if (signature !== null) {
      setName('');
      setSymbol('');
      setLink('');
      window.location.hash = coinHash(address);
    }
  };

  return (
    <section className="card launch" id="launch">
      <h2>Launch a coin</h2>
      <p className="plain">Your coin gets a curve and its own Believers vs Doubters market the moment it exists. Betting on it is open for up to 6 hours; it closes earlier once half of the curve is sold.</p>
      <div className="form">
        <div className="field">
          <label htmlFor="launch-name">Name</label>
          <input id="launch-name" value={name} maxLength={32} autoComplete="off" onChange={(e) => setName(e.target.value)} placeholder="My test coin" />
        </div>
        <div className="field">
          <label htmlFor="launch-symbol">Symbol</label>
          <input id="launch-symbol" value={symbol} maxLength={10} autoComplete="off" onChange={(e) => setSymbol(e.target.value)} placeholder="TEST" />
        </div>
        <div className="field field-wide">
          <label htmlFor="launch-link">Link to a picture or description (optional)</label>
          <input id="launch-link" value={link} maxLength={200} autoComplete="off" inputMode="url" onChange={(e) => setLink(e.target.value)} placeholder="https://" />
        </div>
      </div>
      <p className="quote-line">{check.costLine}</p>
      {paused && <p className="problem">The launchpad is paused right now, so a launch would be refused.</p>}
      {touched && check.problem !== null && <p className="problem">{check.problem}</p>}
      {unread && <p className="note">Reading your wallet's balance. One moment.</p>}
      <button type="button" className="btn btn-primary" disabled={busy || paused || unread || (wallet !== null && !check.ok)} onClick={() => void launch()}>
        Launch on devnet
      </button>
      <p className="note">Names are not unique: anybody can launch another coin with the same name. A coin is told apart by its address.</p>
    </section>
  );
}

// ---------------------------------------------------------------------------------------
// What's next: words only. Nothing in it is live and nothing in it can be pressed.
// ---------------------------------------------------------------------------------------

export function WhatsNext() {
  return (
    <section className="next" id="next">
      <div className="next-head">
        <h2>What's next</h2>
        <span className="tag tag-mock">designed, not built</span>
      </div>
      <p className="plain">
        After the hackathon the idea grows into a game about one coin at a time. Every week players vote in a <strong>Coin of the Week</strong>: a big memecoin people already trade. Every
        hour you call it <strong>UP</strong> or <strong>DUM</strong>. Once a day it fights a challenger coin. <strong>Free points first.</strong> Real SOL only after a lawyer has looked at
        it and an outside audit is done.
      </p>
    </section>
  );
}

// ---------------------------------------------------------------------------------------
// Risks and limits (the small print)
// ---------------------------------------------------------------------------------------

export function SmallPrint({ rpcUrl }: { readonly rpcUrl: string }) {
  const addresses = gm.CLUSTER_ADDRESSES[CLUSTER];
  let rpcHost = rpcUrl;
  try {
    rpcHost = new URL(rpcUrl).host;
  } catch {
    // Shown as it is.
  }
  return (
    <footer className="small-print">
      <h2>Risks and limits</h2>
      <ul>
        <li>This is Solana devnet. The SOL is test SOL and has no value.</li>
        <li>The program is new and unaudited.</li>
        <li>
          On devnet the team's wallet can still upgrade the market program and the launchpad, so it could take the stakes or change any result. Before mainnet that power is removed or
          moved to a multisig.
        </li>
        <li>
          The team used that power on 8 December 2026: an upgrade gave coins 7 days to sell out instead of 24 hours. Coins launched before {utcMoment(gm.OLD_LIMIT_BEFORE)} keep their 24
          hours, so no bet that was already running changed.
        </li>
        <li>
          Dum.fun's launchpad keys can pause the launchpad or put graduations on hold. Either closes betting, and a market whose coin then does not sell out in time is refunded instead of
          going to the Doubters. (A hold that is lifted early counts, for betting and for the result, only if somebody recorded it on the market first.) A sell-out in time still pays the Believers.
        </li>
        <li>
          This page runs on the new version of the Dum.fun launchpad contract. Coins launched on the main site's Launch page still use the previous version and have no market here yet.
        </li>
        <li>Each side of a market is capped at 1 SOL, and one wallet at 0.25 SOL per side.</li>
        <li>Token names are not unique: check the address.</li>
        <li>Demo coins are launched, and one of them bought out, by the team's script.</li>
        <li>The team's wallets bet on demo coins.</li>
        <li>The move to Raydium is not part of the bet: only the sell-out of the curve counts.</li>
      </ul>
      <p className="programs">
        Market program:{' '}
        <a href={explorerAddressUrl(addresses.graduationMarkets)} target="_blank" rel="noreferrer noopener">
          {shortAddress(addresses.graduationMarkets)}
        </a>
        {' · '}Launchpad:{' '}
        <a href={explorerAddressUrl(addresses.launchpad)} target="_blank" rel="noreferrer noopener">
          {shortAddress(addresses.launchpad)}
        </a>
        {' · '}read through {rpcHost}
      </p>
      <p className="credit">Dum.fun - Will it graduate? Built for the Solana hackathon "Perps and Prediction Markets", December 2026.</p>
      <p className="back-main">
        <a href="/">&larr; Back to the main Dum.fun site</a>
      </p>
    </footer>
  );
}

// ---------------------------------------------------------------------------------------
// The message that follows a transaction
// ---------------------------------------------------------------------------------------

function stepWords(activity: Activity): string {
  switch (activity.step) {
    case 'preparing':
      return 'Getting ready...';
    case 'signing':
      return 'Check your wallet and approve. If nothing shows up there, reload this page and try again.';
    case 'sending':
      return 'Sending to Solana devnet...';
    case 'confirming':
      return 'Sent. Waiting for the network to confirm...';
    case 'done':
      return 'Done. Confirmed on devnet.';
    case 'failed':
      return activity.message ?? 'That did not work.';
  }
}

export function ActivityBar({ activity }: { readonly activity: Activity | null }) {
  if (activity === null) return null;
  const finished = activity.step === 'done' || activity.step === 'failed';
  return (
    <div className={`activity activity-${activity.step}`} role="status" aria-live="polite">
      <div className="activity-text">
        <strong>{activity.title}</strong>
        <span>{stepWords(activity)}</span>
        {activity.signature !== null && (
          <a href={explorerTxUrl(activity.signature)} target="_blank" rel="noreferrer noopener">
            See it on the explorer
          </a>
        )}
      </div>
      {finished && (
        <button type="button" className="btn" onClick={() => store.dismissActivity()}>
          Close
        </button>
      )}
    </div>
  );
}
