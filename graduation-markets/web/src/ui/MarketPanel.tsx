// "Believers vs Doubters": the market of one coin, drawn as two cards. Everything they show
// and allow is decided in ../logic/panel.ts; this file draws it.
//
// MarketTop: the coin's mark and the question, the curve the bet is about, the two sides with
// what a bet on each would pay and how the stakes are split, and the clocks. Pressing a side
// picks it in the bet ticket, which lives in the box beside the market (CoinPanel.tsx).
// MarketMore: the visitor's own bet, "Update market" and the claim, the limits, and at the
// foot the coin's addresses and the share buttons.

import { useState } from 'react';
import * as gm from '../../../client/gradmarket.ts';
import { buildClaimAction, buildUpdateAction } from '../logic/actions.ts';
import { isTeamWallet } from '../logic/config.ts';
import { openCoins } from '../logic/featured.ts';
import { ago, duration, percent, shortAddress, sol, wallets as walletsText } from '../logic/format.ts';
import { coinHash, coinUrl, explorerAddressUrl, tweetUrl } from '../logic/links.ts';
import { feeProblem, limitWords } from '../logic/panel.ts';
import { networkFee } from '../logic/rent.ts';
import type { PanelModel, SideModel } from '../logic/panel.ts';
import { coinTitle } from '../logic/snapshot.ts';
import type { Coin, Snapshot } from '../logic/snapshot.ts';
import { CoinMark } from './CoinMark.tsx';
import { store } from './hooks.ts';

interface TopProps {
  readonly coin: Coin;
  readonly panel: PanelModel;
  /** "Today's coin", "Newest coin" or "Coin". */
  readonly heading: string;
  /** True while a transaction is in progress. */
  readonly busy: boolean;
  /** The side the visitor picked for the ticket; null before any pick. */
  readonly picked: gm.Side | null;
  /** What a bet on each side would be paid, as "1.5x"; null when it cannot be said. */
  readonly yesTimes: string | null;
  readonly noTimes: string | null;
  /** The stake those two numbers are counted for, as text ("0.05"). */
  readonly timesFor: string;
  readonly onPick: (side: gm.Side) => void;
}

export function MarketTop(props: TopProps) {
  const { coin, panel, busy, picked } = props;
  const title = coinTitle(coin);
  const open = panel.phase === 'open';
  const settled = panel.phase === 'settled';
  const winner: gm.Side | null = panel.label.kind === 'believers' ? gm.SIDE_YES : panel.label.kind === 'doubters' ? gm.SIDE_NO : null;
  const shared = { open, settled, busy, winner, timesFor: props.timesFor };
  // The split of the stakes in tenths of a percent: the Believers' share rounded down, the
  // Doubters' share is the rest, so the two always add up to 100%.
  const yesTenths = panel.yesShareBps === null ? null : Math.floor(panel.yesShareBps / 10);
  const soldOut = coin.curve.complete;
  // "100%: graduates" is said only while selling out still wins the bet, or once it has.
  const endMark = settled ? winner === gm.SIDE_YES : panel.resultIn === null || panel.resultIn > 0n;

  return (
    <article className="card market market-top" aria-label="Believers versus Doubters">
      <header className="market-head">
        <div className="market-id">
          <CoinMark coin={coin} size={56} className="market-logo" />
          <div className="market-title">
            <div className="market-kicker">
              <span className="sr-only">{props.heading}</span>
              {coin.symbol !== null && coin.symbol !== '' && <span className="symbol">${coin.symbol}</span>}
              {isTeamWallet(coin.creator) && <span className="tag tag-demo">demo</span>}
              <span className={`chip chip-${panel.label.kind}`}>{panel.label.text}</span>
            </div>
            <h2 className="question">
              Will <span className="coin-name">{title}</span> graduate?
            </h2>
          </div>
        </div>
        <p className="rule">{panel.rule}</p>
        {coin.name === null && <p className="note">This coin's name could not be read, so it is shown by its address.</p>}
      </header>

      {/* the curve the bet is about: how much of it is sold, where betting closes, where the coin graduates */}
      <div className="curve" title={panel.progressText}>
        <div className="curve-row">
          <span className="curve-label">Curve</span>
          <b className="curve-sold">{soldOut ? 'Sold out' : `${percent(panel.progressBps)} sold`}</b>
        </div>
        <div className="progress" role="img" aria-label={`${panel.progressText}${open ? ' Betting closes at 50%.' : ''}`}>
          <div className="progress-fill" style={{ width: `${soldOut ? 100 : Math.min(100, panel.progressBps / 100)}%` }} />
          {open && <div className="progress-half" />}
        </div>
        {(open || endMark) && (
          <div className="curve-marks" aria-hidden="true">
            {open && (
              <span className="curve-mark-half">
                <i>50% · </i>bets close
              </span>
            )}
            {endMark && (
              <span className="curve-mark-end">
                <i>100% · </i>graduates
              </span>
            )}
          </div>
        )}
      </div>

      {!open && (
        <div className={`status status-${panel.phase} label-${panel.label.kind}`}>
          <strong>{panel.statusLine}</strong>
          {panel.closedReason !== null && <span> {panel.closedReason}</span>}
        </div>
      )}

      <div className="sides" role="group" aria-label="The two sides">
        <SideBlock side={panel.yes} times={props.yesTimes} picked={picked === gm.SIDE_YES} onPick={() => props.onPick(gm.SIDE_YES)} {...shared} />
        <SideBlock side={panel.no} times={props.noTimes} picked={picked === gm.SIDE_NO} onPick={() => props.onPick(gm.SIDE_NO)} {...shared} />
      </div>
      {panel.yesShareBps !== null && yesTenths !== null && (
        <div className="split">
          <div className="split-row" aria-hidden="true">
            <b className="yes">{percent(yesTenths * 10)} Believers</b>
            <span>of the SOL staked</span>
            <b className="no">{percent(10_000 - yesTenths * 10)} Doubters</b>
          </div>
          <div className="share-bar" role="img" aria-label={panel.moneyLine ?? ''}>
            <div className="share-yes" style={{ width: `${panel.yesShareBps / 100}%` }} />
          </div>
        </div>
      )}
      {panel.claimsLine !== null && <p className="note">{panel.claimsLine}</p>}
      {panel.oneSidedLine !== null && <p className="warn">{panel.oneSidedLine}</p>}

      <div className="clocks">
        <div className="clock">
          <span className="clock-label">{panel.betsCloseIn !== null ? 'Bets close in' : 'Bets'}</span>
          <b className="clock-value">{panel.betsCloseIn !== null ? duration(panel.betsCloseIn) : 'closed'}</b>
          {panel.betsCloseIn !== null && <small>or earlier, once half of the curve is sold</small>}
        </div>
        <div className="clock">
          <span className="clock-label">{settled || panel.resultIn === null || panel.resultIn === 0n ? 'Result' : 'Limit ends in'}</span>
          <b className="clock-value">{settled ? 'recorded' : panel.resultIn === null ? 'known' : panel.resultIn === 0n ? 'due now' : duration(panel.resultIn)}</b>
          {!settled && panel.resultIn !== null && panel.resultIn > 0n && <small>the result comes then, or sooner if the curve sells out</small>}
        </div>
      </div>
    </article>
  );
}

interface MoreProps {
  readonly coin: Coin;
  readonly snapshot: Snapshot;
  readonly now: bigint;
  readonly panel: PanelModel;
  /** The connected wallet's address, or null. */
  readonly wallet: string | null;
  /** The wallet's SOL when it has been read. */
  readonly balance: bigint | null;
  readonly busy: boolean;
  readonly onNeedWallet: () => void;
}

export function MarketMore(props: MoreProps) {
  const { coin, snapshot, now, panel, wallet, busy } = props;
  const open = panel.phase === 'open';
  const settled = panel.phase === 'settled';
  const update = panel.update;
  const claim = panel.claim;
  // Claim and "Update market" cost the network fee only: a wallet that cannot pay it is not asked to sign.
  const payFee = wallet === null ? null : feeProblem(snapshot.rent, props.balance);
  const others = open ? [] : openCoins(snapshot.coins, snapshot.config, now, coin.mint).slice(0, 3);
  const age = now - coin.curve.createdAt;

  return (
    <section className="card market market-more" aria-label="Your bet, the limits and the coin's addresses">
      {panel.position !== null && (
        <div className="position">
          <h4>Your bet</h4>
          {panel.position.lines.map((line) => (
            <p key={line}>{line}</p>
          ))}
        </div>
      )}
      {panel.position === null && wallet === null && coin.market !== null && !open && <p className="note">Connect your wallet to see your own bets here.</p>}
      {panel.position === null && wallet !== null && settled && <p className="note">This wallet has nothing to claim on this market.</p>}

      {update !== null && (
        <div className="action-box">
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || (wallet !== null && payFee !== null)}
            onClick={() => {
              if (wallet === null) props.onNeedWallet();
              else if (payFee === null) void store.run('Update market', (recent) => buildUpdateAction(wallet, coin.mint, update.kind, recent));
            }}
          >
            Update market
          </button>
          <p className="note">
            Anyone may press this. {update.line} It costs only the network fee of {sol(networkFee(1))} SOL.
          </p>
          {wallet !== null && payFee !== null && <p className="problem">{payFee}</p>}
        </div>
      )}

      {claim !== null && wallet !== null && (
        <div className={`action-box claim claim-${claim.kind}`}>
          <p>
            <strong>{claim.line}</strong>
          </p>
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || payFee !== null}
            onClick={() => {
              if (payFee === null) void store.run(claim.button, (recent) => buildClaimAction(wallet, coin.mint, recent));
            }}
          >
            {claim.button}
          </button>
          {payFee !== null && <p className="problem">{payFee}</p>}
        </div>
      )}

      {open && <Limits panel={panel} connected={wallet !== null} />}

      {others.length > 0 && (
        <div className="elsewhere">
          <p>Markets that are open now:</p>
          <ul>
            {others.map((c) => (
              <li key={c.mint}>
                <a href={coinHash(c.mint)}>{coinTitle(c)}</a>
              </li>
            ))}
          </ul>
        </div>
      )}

      <ShareRow coin={coin} age={age > 0n ? age : 0n} />
    </section>
  );
}

function roomWords(side: SideModel): string {
  if (side.full) return `${side.name} side full`;
  if (side.room === 0n) return `${side.name} 0 SOL`;
  return `${side.name} ${sol(side.room)} SOL`;
}

/** The caps and what forcing the result would cost: there for whoever wants it, closed by default. */
function Limits({ panel, connected }: { readonly panel: PanelModel; readonly connected: boolean }) {
  return (
    <details className="more">
      <summary>Limits of this market</summary>
      <p>
        Caps: 1 SOL on each side, 0.25 SOL per wallet on each side. Smallest bet: 0.01 SOL.
        {connected ? ' Room left for you: ' : ' Room left: '}
        {roomWords(panel.yes)}, {roomWords(panel.no)}.
      </p>
      {panel.forceLine !== null && <p>{panel.forceLine}</p>}
    </details>
  );
}

interface SideBlockProps {
  readonly side: SideModel;
  readonly open: boolean;
  /** After the result the pools are final and the wallets are no longer counted. */
  readonly settled: boolean;
  readonly busy: boolean;
  readonly picked: boolean;
  /** The side that won, once a result with a winner is recorded. */
  readonly winner: gm.Side | null;
  /** What a bet on this side would be paid, as "1.5x" (shown while betting is open). */
  readonly times: string | null;
  /** The stake that number is counted for, as text. */
  readonly timesFor: string;
  readonly onPick: () => void;
}

function SideBlock({ side, open, settled, busy, picked, winner, times, timesFor, onPick }: SideBlockProps) {
  const yes = side.side === gm.SIDE_YES;
  const won = winner !== null && winner === side.side;
  const lost = winner !== null && winner !== side.side;
  const classes = ['side', yes ? 'side-yes' : 'side-no'];
  if (picked && open) classes.push('is-picked');
  if (won) classes.push('is-winner');
  if (lost) classes.push('is-loser');
  // While bets are taken, the large number is what a bet would pay; the pool follows as small print.
  const showTimes = open && !side.full && times !== null;
  return (
    <div className={classes.join(' ')}>
      {won && <div className="side-flag">Won</div>}
      <div className="side-name">{side.name}</div>
      <div className="side-says">{yes ? 'Yes, it sells out' : 'No, it does not'}</div>
      {showTimes ? (
        <>
          <div className="side-pool" title={`What a bet of ${timesFor} SOL on ${side.name} would be paid if ${side.name} won and betting closed now: its stake times this number.`}>
            {times} <small>payout now</small>
          </div>
          <div className="side-wallets">
            {sol(side.pool)} SOL staked<span className="side-count"> · {walletsText(side.wallets)}</span>
          </div>
        </>
      ) : (
        <>
          <div className="side-pool">
            {sol(side.pool)} <small>SOL</small>
          </div>
          {!settled && <div className="side-wallets">{walletsText(side.wallets)}</div>}
        </>
      )}
      {open &&
        (side.full ? (
          <div className="side-full">{side.name} side full</div>
        ) : (
          <button type="button" className={`btn ${yes ? 'btn-yes' : 'btn-no'}`} aria-pressed={picked} disabled={busy} onClick={onPick}>
            Bet on {side.name}
          </button>
        ))}
    </div>
  );
}

/** The foot of the card: where the coin is on the explorer, and the two ways to share its page. */
function ShareRow({ coin, age }: { readonly coin: Coin; readonly age: bigint }) {
  const url = coinUrl(window.location.origin, window.location.pathname, coin.mint);
  const text = `Will "${coinTitle(coin)}" graduate within ${limitWords(coin.curve.createdAt)} of launch? Believers vs Doubters, settled on-chain. Devnet demo on Dum.fun:`;
  const [copy, setCopy] = useState<'idle' | 'copied' | 'failed'>('idle');
  const copyLink = (): void => {
    // Some wallet browsers have no clipboard: then the link is shown to copy by hand.
    const clipboard = typeof navigator === 'undefined' ? undefined : navigator.clipboard;
    if (clipboard === undefined) {
      setCopy('failed');
      return;
    }
    clipboard.writeText(url).then(
      () => {
        setCopy('copied');
        window.setTimeout(() => setCopy('idle'), 2_000);
      },
      () => setCopy('failed'),
    );
  };
  return (
    <footer className="market-foot">
      <p className="addresses">
        Coin{' '}
        <a href={explorerAddressUrl(coin.mint)} target="_blank" rel="noreferrer noopener" title={coin.mint}>
          {shortAddress(coin.mint)}
        </a>
        {' · '}launched by{' '}
        <a href={explorerAddressUrl(coin.creator)} target="_blank" rel="noreferrer noopener" title={coin.creator}>
          {shortAddress(coin.creator)}
        </a>
        {' · '}
        {ago(age)}
      </p>
      <a className="btn btn-quiet" href={tweetUrl(text, url)} target="_blank" rel="noreferrer noopener" title="Opens X with a draft. Nothing is posted until you post it.">
        Share on X
      </a>
      <button type="button" className="btn btn-quiet" onClick={copyLink}>
        {copy === 'copied' ? 'Link copied' : 'Copy link'}
      </button>
      {copy === 'failed' && <p className="note mono break">This browser did not let the page copy. The link: {url}</p>}
    </footer>
  );
}
