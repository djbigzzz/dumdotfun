// One coin: its market on the left (or on top, on a phone) and buying and selling on the
// curve beside it. The same pair is "today's coin" and a coin's own page.

import { useState } from 'react';
import type { WalletFunds } from '../chain/loader.ts';
import { buildBuyAction, buildSellAction } from '../logic/actions.ts';
import { QUICK_BUYS, QUICK_SELLS } from '../logic/config.ts';
import { sol, tokens } from '../logic/format.ts';
import { quoteBuyText, quoteSellText, sellShareText, tradeState } from '../logic/trade.ts';
import type { QuoteFact, TradeWallet } from '../logic/trade.ts';
import { coinTitle } from '../logic/snapshot.ts';
import type { Coin, Snapshot } from '../logic/snapshot.ts';
import { store } from './hooks.ts';
import { MarketPanel } from './MarketPanel.tsx';

interface Props {
  readonly coin: Coin;
  readonly snapshot: Snapshot;
  readonly now: bigint;
  readonly wallet: string | null;
  /** What was read for the connected wallet (null until it has been read). */
  readonly funds: WalletFunds | null;
  readonly busy: boolean;
  readonly heading: string;
  readonly onNeedWallet: () => void;
}

export function CoinPanel(props: Props) {
  const { coin, snapshot, now, wallet, funds, busy } = props;
  const myFunds = funds !== null && funds.address === wallet ? funds : null;
  const balance = myFunds === null ? null : myFunds.balance;

  return (
    <div className="coin-layout">
      <MarketPanel coin={coin} snapshot={snapshot} now={now} wallet={wallet} balance={balance} busy={busy} heading={props.heading} onNeedWallet={props.onNeedWallet} />
      <TradeBox {...props} funds={myFunds} />
    </div>
  );
}

/** A typed number longer than this is shown in a smaller size, so that it still fits the box. */
const LONG_NUMBER = 11;

const BUY_NOTE = 'Buying moves the curve towards selling out. This is separate from betting.';
const SELL_NOTE = 'Selling moves the curve away from selling out. This is separate from betting.';

/** The quote under the box: one exact amount per row. */
function Facts({ rows }: { readonly rows: readonly QuoteFact[] }) {
  if (rows.length === 0) return null;
  return (
    <dl className="trade-facts">
      {rows.map((row) => (
        <div key={row.label}>
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** What the number beside it counts: SOL, or this coin. */
interface UnitOf {
  /** "SOL", "$DEMO", or "tokens" for a coin without a symbol. */
  readonly text: string;
  /** The letter on the coin's round mark; null for SOL, which has its own mark. */
  readonly letter: string | null;
}

const SOL_UNIT: UnitOf = { text: 'SOL', letter: null };

function unitOfCoin(coin: Coin): UnitOf {
  const symbol = coin.symbol !== null && coin.symbol !== '' ? coin.symbol : null;
  const letter = (symbol ?? coinTitle(coin)).replace(/[^A-Za-z0-9]/g, '').charAt(0).toUpperCase();
  return { text: symbol !== null ? `$${symbol}` : 'tokens', letter: letter === '' ? '?' : letter };
}

/**
 * The unit as a pill, the way a swap box shows a token: a round mark, then the symbol.
 * `silent` keeps it from being read aloud where the unit is spoken elsewhere.
 */
function Unit({ unit, silent = false }: { readonly unit: UnitOf; readonly silent?: boolean }) {
  return (
    <span className="unit" title={unit.text} aria-hidden={silent ? true : undefined}>
      {unit.letter === null ? (
        <svg className="unit-mark" viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id="sol-mark" x1="5" y1="18" x2="19" y2="6" gradientUnits="userSpaceOnUse">
              <stop offset="0" stopColor="#9945ff" />
              <stop offset="1" stopColor="#14f195" />
            </linearGradient>
          </defs>
          <circle cx="12" cy="12" r="12" fill="#111" />
          <path fill="url(#sol-mark)" d="M8.3 6.6h10.2l-2.3 2.5H6zM6 10.75h10.2l2.3 2.5H8.3zM8.3 14.9h10.2l-2.3 2.5H6z" />
        </svg>
      ) : (
        <span className="unit-mark coin-mark" aria-hidden="true">
          {unit.letter}
        </span>
      )}
      <span className="unit-text">{unit.text}</span>
    </span>
  );
}

/**
 * The lower half of the box: what the trade gives. Its words and its unit share one row, and
 * the number has the row under it to itself: it is the largest thing in the box. Read aloud,
 * the unit still follows the number ("You get about 3,529,253 $DEMO").
 */
function Gets({ about, unit }: { readonly about: string | null; readonly unit: UnitOf }) {
  return (
    <div className={about === null ? 'swap swap-out is-empty' : 'swap swap-out'}>
      <div className="swap-top">
        <span className="swap-label">You get about</span>
        <Unit unit={unit} silent />
      </div>
      <div className="swap-value">
        <b>
          {about ?? '0'}
          <span className="sr-only"> {unit.text}</span>
        </b>
      </div>
    </div>
  );
}

function TradeBox(props: Props) {
  const { coin, snapshot, now, wallet, funds, busy } = props;
  const [tab, setTab] = useState<'buy' | 'sell'>('buy');
  const [buyText, setBuyText] = useState(sol(QUICK_BUYS[0] ?? 100_000_000n));
  const [sellText, setSellText] = useState('');
  const state = tradeState(coin, snapshot.config, now);
  // What the wallet holds is known once it was read together with this coin.
  const known = wallet !== null && funds !== null && funds.mint === coin.mint;
  const tradeWallet: TradeWallet | null = known ? { address: wallet, balance: funds.balance, tokenBalance: funds.tokenBalance } : null;
  const held = known ? (funds.tokenBalance ?? 0n) : null;
  const balance = known ? funds.balance : null;
  const coinUnit = unitOfCoin(coin);

  if (!state.canBuy && !state.canSell) {
    return (
      <section className="card trade">
        <div className="trade-head">
          <h3>Trade the coin</h3>
        </div>
        <p className="status">{state.note}</p>
      </section>
    );
  }

  const buy = quoteBuyText(coin, snapshot.config, now, snapshot.rent, tradeWallet, buyText);
  const sell = quoteSellText(coin, snapshot.config, now, tradeWallet, sellText);
  // A curve that takes only sales shows the sell side, whatever was picked.
  const side = state.canBuy ? tab : 'sell';
  const reading = wallet !== null && !known;
  // A problem is said only when something is typed: an empty box is not a mistake.
  const buyProblem = buyText !== '' ? buy.problem : null;
  const sellProblem = sellText !== '' ? sell.problem : null;

  const doBuy = (): void => {
    if (wallet === null) return props.onNeedWallet();
    if (!known || !buy.ok || buy.solIn === null || buy.minTokensOut === null || buy.pays === null) return;
    const { solIn, minTokensOut, pays } = buy;
    void store.run(`Buy ${coinTitle(coin)} for ${sol(pays)} SOL`, (recent) => buildBuyAction(wallet, coin.mint, solIn, minTokensOut, recent));
  };
  const doSell = (): void => {
    if (wallet === null) return props.onNeedWallet();
    if (!known || !sell.ok || sell.tokensIn === null || sell.minSolOut === null) return;
    const { tokensIn, minSolOut } = sell;
    // A sale that went through empties the box: the amount is no longer held.
    void store
      .run(`Sell ${tokens(tokensIn)} ${coinTitle(coin)} tokens`, (recent) => buildSellAction(wallet, coin.mint, tokensIn, minSolOut, recent))
      .then((signature) => {
        if (signature !== null) setSellText('');
      });
  };

  return (
    <section className="card trade">
      <div className="trade-head">
        <h3>Trade the coin</h3>
        <div className="tabs" role="group" aria-label="Buy or sell">
          <button type="button" aria-pressed={side === 'buy'} className={side === 'buy' ? 'tab tab-buy tab-on' : 'tab tab-buy'} onClick={() => setTab('buy')} disabled={!state.canBuy}>
            Buy
          </button>
          <button type="button" aria-pressed={side === 'sell'} className={side === 'sell' ? 'tab tab-sell tab-on' : 'tab tab-sell'} onClick={() => setTab('sell')}>
            Sell
          </button>
        </div>
      </div>
      {state.note !== null && <p className="status">{state.note}</p>}

      {side === 'buy' && (
        <div className="trade-form">
          <div className="swap-pair">
            <div className="swap swap-in">
              <div className="swap-top">
                <label htmlFor={`buy-${coin.mint}`}>You spend</label>
                {balance !== null && <span className="swap-have">You have {sol(balance)} SOL</span>}
              </div>
              <div className="swap-field">
                <input
                  id={`buy-${coin.mint}`}
                  className={buyText.length > LONG_NUMBER ? 'long' : undefined}
                  inputMode="decimal"
                  autoComplete="off"
                  value={buyText}
                  onChange={(e) => setBuyText(e.target.value.trim())}
                  placeholder="0.1"
                  aria-invalid={buyProblem !== null}
                  aria-describedby={buyProblem !== null ? `buy-problem-${coin.mint}` : undefined}
                />
                <Unit unit={SOL_UNIT} />
              </div>
              <div className="quicks">
                {QUICK_BUYS.map((amount) => {
                  const text = sol(amount);
                  return (
                    <button key={text} type="button" aria-pressed={buyText === text} className={buyText === text ? 'quick quick-on' : 'quick'} onClick={() => setBuyText(text)}>
                      {text} SOL
                    </button>
                  );
                })}
              </div>
            </div>
            <Gets about={buy.about} unit={coinUnit} />
          </div>
          <Facts rows={buy.facts} />
          {buy.total !== null && (
            <p className="total">
              Leaves your wallet now: <b>{sol(buy.total)} SOL</b>
            </p>
          )}
          {buy.notice !== null && <p className="warn">{buy.notice}</p>}
          {buyProblem !== null && (
            <p className="problem" id={`buy-problem-${coin.mint}`}>
              {buyProblem}
            </p>
          )}
          {reading && <p className="note">Reading your wallet. One moment.</p>}
          <button type="button" className={`btn ${wallet === null ? 'btn-primary' : 'btn-yes'} btn-block btn-trade`} disabled={busy || (wallet !== null && (!known || !buy.ok))} onClick={doBuy}>
            {wallet === null ? 'Connect wallet to buy' : 'Buy'}
          </button>
          <p className="note">{BUY_NOTE}</p>
        </div>
      )}

      {side === 'sell' && (
        <div className="trade-form">
          <div className="swap-pair">
            <div className="swap swap-in">
              <div className="swap-top">
                <label htmlFor={`sell-${coin.mint}`}>You sell</label>
                {wallet !== null && <span className="swap-have">{held === null ? 'Reading what you hold...' : `You hold ${tokens(held)} tokens`}</span>}
              </div>
              <div className="swap-field">
                <input
                  id={`sell-${coin.mint}`}
                  className={sellText.length > LONG_NUMBER ? 'long' : undefined}
                  inputMode="decimal"
                  autoComplete="off"
                  value={sellText}
                  onChange={(e) => setSellText(e.target.value.trim())}
                  placeholder="1000"
                  aria-invalid={sellProblem !== null}
                  aria-describedby={sellProblem !== null ? `sell-problem-${coin.mint}` : undefined}
                />
                <Unit unit={coinUnit} />
              </div>
              {held !== null && held > 0n && (
                <div className="quicks">
                  {QUICK_SELLS.map((percent) => {
                    const text = sellShareText(held, percent);
                    // A holding of a few millionths of a token has no quarter or half to sell.
                    if (text === '') return null;
                    return (
                      <button key={percent} type="button" aria-pressed={sellText === text} className={sellText === text ? 'quick quick-on' : 'quick'} onClick={() => setSellText(text)}>
                        {percent >= 100 ? 'All' : `${percent}%`}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
            <Gets about={sell.about} unit={SOL_UNIT} />
          </div>
          <Facts rows={sell.facts} />
          {sellProblem !== null && (
            <p className="problem" id={`sell-problem-${coin.mint}`}>
              {sellProblem}
            </p>
          )}
          <button type="button" className={`btn ${wallet === null ? 'btn-primary' : 'btn-no'} btn-block btn-trade`} disabled={busy || (wallet !== null && (!known || !sell.ok))} onClick={doSell}>
            {wallet === null ? 'Connect wallet to sell' : 'Sell'}
          </button>
          <p className="note">{SELL_NOTE}</p>
        </div>
      )}
    </section>
  );
}
