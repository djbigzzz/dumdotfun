// "Believers vs Doubters": the market of one coin. Everything it shows and allows is
// decided in ../logic/panel.ts; this file draws it.
//
// The order on the card: the question, then the two sides with one button each. Pressing a
// side opens the bet ticket under it: the amount, what the bet returns, every cost, and one
// button that asks the wallet to sign. The clocks and the curve follow, then the visitor's
// own bet, "Update market" and the claim, and at the foot the coin's addresses and the
// share buttons.

import { useEffect, useRef, useState } from 'react';
import * as gm from '../../../client/gradmarket.ts';
import { buildBetAction, buildClaimAction, buildUpdateAction } from '../logic/actions.ts';
import { QUICK_BETS, isTeamWallet } from '../logic/config.ts';
import { openCoins } from '../logic/featured.ts';
import { ago, duration, shortAddress, sol, wallets as walletsText } from '../logic/format.ts';
import { coinHash, coinUrl, explorerAddressUrl, tweetUrl } from '../logic/links.ts';
import { buildPanel, costLines, feeProblem, limitWords, lockLine, quoteBetText, sideName } from '../logic/panel.ts';
import { networkFee } from '../logic/rent.ts';
import type { BetQuote, PanelInput, PanelModel, SideModel } from '../logic/panel.ts';
import { coinTitle } from '../logic/snapshot.ts';
import type { Coin, Snapshot } from '../logic/snapshot.ts';
import { store } from './hooks.ts';

interface Props {
  readonly coin: Coin;
  readonly snapshot: Snapshot;
  readonly now: bigint;
  /** The connected wallet's address, or null. */
  readonly wallet: string | null;
  /** The wallet's SOL when it has been read. */
  readonly balance: bigint | null;
  /** True while a transaction is in progress. */
  readonly busy: boolean;
  /** "Today's coin", "Newest coin" or "Coin". */
  readonly heading: string;
  readonly onNeedWallet: () => void;
}

/** The amount the ticket starts with: the smaller quick bet. */
const FIRST_AMOUNT = sol(QUICK_BETS[0] ?? 50_000_000n);

export function MarketPanel(props: Props) {
  const { coin, snapshot, now, wallet, busy } = props;
  const [picked, setPicked] = useState<gm.Side | null>(null);
  const [amountText, setAmountText] = useState(FIRST_AMOUNT);
  const ticketBox = useRef<HTMLDivElement | null>(null);
  // The ticket opens below the two sides: bring it into view on a small screen.
  useEffect(() => {
    if (picked !== null) ticketBox.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [picked]);

  const input: PanelInput = {
    coin,
    config: snapshot.config,
    now,
    rent: snapshot.rent,
    wallet: wallet === null ? null : { address: wallet, balance: props.balance },
  };
  const panel = buildPanel(input);
  const title = coinTitle(coin);
  const open = panel.phase === 'open';
  const settled = panel.phase === 'settled';
  const quote = open && picked !== null ? quoteBetText(input, picked, amountText) : null;

  const sign = async (q: BetQuote): Promise<void> => {
    if (wallet === null) {
      props.onNeedWallet();
      return;
    }
    if (q.amount === null || !q.allowed) return;
    const amount = q.amount;
    const signature = await store.run(`Bet ${sol(amount)} SOL on ${sideName(q.side)}`, (recent) =>
      buildBetAction({ wallet, mint: coin.mint, side: q.side, amount }, recent),
    );
    if (signature !== null) setPicked(null);
  };

  const update = panel.update;
  const claim = panel.claim;
  // Claim and "Update market" cost the network fee only: a wallet that cannot pay it is not asked to sign.
  const payFee = wallet === null ? null : feeProblem(snapshot.rent, props.balance);
  const others = open ? [] : openCoins(snapshot.coins, snapshot.config, now, coin.mint).slice(0, 3);
  const age = now - coin.curve.createdAt;
  const winner = panel.label.kind === 'believers' ? gm.SIDE_YES : panel.label.kind === 'doubters' ? gm.SIDE_NO : null;

  return (
    <article className="card market" aria-label="Believers versus Doubters">
      <header className="market-head">
        <div className="market-kicker">
          <span className="eyebrow">{props.heading}</span>
          {coin.symbol !== null && coin.symbol !== '' && <span className="symbol">${coin.symbol}</span>}
          {isTeamWallet(coin.creator) && <span className="tag tag-demo">demo</span>}
          <span className={`chip chip-${panel.label.kind}`}>{panel.label.text}</span>
        </div>
        <h2 className="question">
          Will <span className="coin-name">{title}</span> graduate?
        </h2>
        <p className="rule">{panel.rule}</p>
        {coin.name === null && <p className="note">This coin's name could not be read, so it is shown by its address.</p>}
      </header>

      {!open && (
        <div className={`status status-${panel.phase} label-${panel.label.kind}`}>
          <strong>{panel.statusLine}</strong>
          {panel.closedReason !== null && <span> {panel.closedReason}</span>}
        </div>
      )}

      <div className="sides" role="group" aria-label={open ? 'Pick a side' : 'The two sides'}>
        <SideBlock side={panel.yes} open={open} settled={settled} busy={busy} picked={picked === gm.SIDE_YES} winner={winner} onPick={() => setPicked(gm.SIDE_YES)} />
        <SideBlock side={panel.no} open={open} settled={settled} busy={busy} picked={picked === gm.SIDE_NO} winner={winner} onPick={() => setPicked(gm.SIDE_NO)} />
      </div>
      {panel.yesShareBps !== null && (
        <div className="share-bar" role="img" aria-label={panel.moneyLine ?? ''}>
          <div className="share-yes" style={{ width: `${panel.yesShareBps / 100}%` }} />
        </div>
      )}
      {panel.claimsLine !== null && <p className="note">{panel.claimsLine}</p>}
      {panel.oneSidedLine !== null && <p className="warn">{panel.oneSidedLine}</p>}

      {open && picked === null && <p className="pick-hint">Pick a side to see what a bet returns and what it costs. Smallest bet: 0.01 SOL.</p>}

      {open && picked !== null && quote !== null && (
        <div className={`ticket ${picked === gm.SIDE_YES ? 'ticket-yes' : 'ticket-no'}`} ref={ticketBox}>
          <div className="ticket-head">
            <h3>Bet on {sideName(picked)}</h3>
            <button type="button" className="link" onClick={() => setPicked(null)}>
              Cancel
            </button>
          </div>
          <label htmlFor={`amount-${coin.mint}`}>Amount, in SOL</label>
          <div className="amount-row">
            <input
              id={`amount-${coin.mint}`}
              inputMode="decimal"
              autoComplete="off"
              value={amountText}
              onChange={(e) => setAmountText(e.target.value.trim())}
              placeholder={FIRST_AMOUNT}
            />
            {QUICK_BETS.map((amount) => (
              <button key={amount.toString()} type="button" className={quote.amount === amount ? 'quick quick-on' : 'quick'} onClick={() => setAmountText(sol(amount))}>
                {sol(amount)}
              </button>
            ))}
          </div>
          {/* What the bet can bring, as one large number; the sentence under it says how it is counted. */}
          {quote.returns !== null && quote.amount !== null && quote.returns > quote.amount && (
            <p className="win">
              <span>If {sideName(picked)} win, you get about</span>
              <b>{sol(quote.returns, 4)} SOL</b>
            </p>
          )}
          {quote.line !== null && <p className="estimate">{quote.line}</p>}
          {quote.costs !== null && (
            <>
              <ul className="costs">
                {costLines(quote.costs).map((line) => (
                  <li key={line}>{line}</li>
                ))}
              </ul>
              <p className="total">
                Leaves your wallet now: <b>{sol(quote.costs.total)} SOL</b>
              </p>
            </>
          )}
          {quote.problem !== null && <p className="problem">{quote.problem}</p>}
          {/* The button that signs carries the colour of the side it bets on. */}
          <button
            type="button"
            className={`btn ${wallet === null ? 'btn-primary' : picked === gm.SIDE_YES ? 'btn-yes' : 'btn-no'} btn-block`}
            disabled={busy || (wallet !== null && !quote.allowed)}
            onClick={() => void sign(quote)}
          >
            {wallet === null ? 'Connect wallet to bet' : quote.amount !== null ? `Bet ${sol(quote.amount)} SOL on ${sideName(picked)}` : `Bet on ${sideName(picked)}`}
          </button>
          <p className="note">
            {lockLine(panel.resultIn) !== null && `${lockLine(panel.resultIn)} `}
            If your side loses, the stake is gone. Later bets change these numbers: the pools are final only when betting closes. Devnet: this is test SOL.
          </p>
        </div>
      )}

      <div className="clocks">
        <div className="clock">
          <span className="clock-label">{panel.betsCloseIn !== null ? 'Bets close in' : 'Bets'}</span>
          <b className="clock-value">{panel.betsCloseIn !== null ? duration(panel.betsCloseIn) : 'closed'}</b>
          {panel.betsCloseIn !== null && <small>or earlier, once half of the curve is sold</small>}
        </div>
        <div className="clock">
          <span className="clock-label">{settled || panel.resultIn === null || panel.resultIn === 0n ? 'Result' : 'Result by'}</span>
          <b className="clock-value">{settled ? 'recorded' : panel.resultIn === null ? 'known' : panel.resultIn === 0n ? 'due now' : duration(panel.resultIn)}</b>
          {!settled && panel.resultIn !== null && panel.resultIn > 0n && <small>sooner if the curve sells out</small>}
        </div>
      </div>

      <div className="curve">
        <span className="curve-label">Curve</span>
        <div className="progress" role="img" aria-label={panel.progressText}>
          <div className="progress-fill" style={{ width: `${Math.min(100, panel.progressBps / 100)}%` }} />
          <div className="progress-half" title="Betting closes once half of the curve is sold" />
        </div>
        <p className="note">
          {panel.progressText}
          {open && ' Betting closes at 50%.'}
        </p>
      </div>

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
    </article>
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
  readonly onPick: () => void;
}

function SideBlock({ side, open, settled, busy, picked, winner, onPick }: SideBlockProps) {
  const yes = side.side === gm.SIDE_YES;
  const won = winner !== null && winner === side.side;
  const lost = winner !== null && winner !== side.side;
  const classes = ['side', yes ? 'side-yes' : 'side-no'];
  if (picked && open) classes.push('is-picked');
  if (won) classes.push('is-winner');
  if (lost) classes.push('is-loser');
  return (
    <div className={classes.join(' ')}>
      {won && <div className="side-flag">Won</div>}
      <div className="side-name">{side.name}</div>
      <div className="side-says">{yes ? 'Yes, it sells out' : 'No, it does not'}</div>
      <div className="side-pool">
        {sol(side.pool)} <small>SOL</small>
      </div>
      {!settled && <div className="side-wallets">{walletsText(side.wallets)}</div>}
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
