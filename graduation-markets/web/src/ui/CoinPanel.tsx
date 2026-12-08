// One coin: its market on the left and ONE box on the right for everything a visitor can do
// with it: bet, buy on the curve, sell on the curve. On a phone the box sits right under the
// question and the two sides, and the rest of the market follows it. The same trio is
// "today's coin" and a coin's own page.

import { useId, useRef, useState } from 'react';
import * as gm from '../../../client/gradmarket.ts';
import type { WalletFunds } from '../chain/loader.ts';
import { buildBetAction, buildBuyAction, buildSellAction } from '../logic/actions.ts';
import { QUICK_BETS, QUICK_BUYS, QUICK_SELLS } from '../logic/config.ts';
import { sol, tokens } from '../logic/format.ts';
import { buildPanel, costFacts, lockLine, payoutTimes, quoteBetText, sideName } from '../logic/panel.ts';
import type { BetQuote, PanelInput, PanelModel, SideModel } from '../logic/panel.ts';
import { quoteBuyText, quoteSellText, sellShareText, tradeState } from '../logic/trade.ts';
import type { QuoteFact, TradeState, TradeWallet } from '../logic/trade.ts';
import { coinTitle } from '../logic/snapshot.ts';
import type { Coin, Snapshot } from '../logic/snapshot.ts';
import { CoinMark } from './CoinMark.tsx';
import { store } from './hooks.ts';
import { MarketMore, MarketTop } from './MarketPanel.tsx';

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

/** What the box on the right does now. */
type Mode = 'bet' | 'buy' | 'sell';

/** The stake the ticket starts with: the smaller quick bet. */
const FIRST_BET = QUICK_BETS[0] ?? 50_000_000n;

export function CoinPanel(props: Props) {
  const { coin, snapshot, now, wallet, funds, busy } = props;
  const myFunds = funds !== null && funds.address === wallet ? funds : null;
  const balance = myFunds === null ? null : myFunds.balance;

  const input: PanelInput = {
    coin,
    config: snapshot.config,
    now,
    rent: snapshot.rent,
    wallet: wallet === null ? null : { address: wallet, balance },
  };
  const panel = buildPanel(input);
  const open = panel.phase === 'open';
  const trade = tradeState(coin, snapshot.config, now);

  // What the box is for: at first the first thing this coin allows (a bet while betting is
  // open, else the curve), then what the visitor picks.
  const [wanted, setWanted] = useState<Mode | null>(() => (open ? 'bet' : trade.canBuy ? 'buy' : trade.canSell ? 'sell' : null));
  // The side the visitor pressed; null until then. Only a pressed side is marked on the market.
  const [chosen, setChosen] = useState<gm.Side | null>(null);
  const [betText, setBetText] = useState(sol(FIRST_BET));
  const [buyText, setBuyText] = useState(sol(QUICK_BUYS[0] ?? 100_000_000n));
  const [sellText, setSellText] = useState('');
  const box = useRef<HTMLElement | null>(null);

  const can: Record<Mode, boolean> = { bet: open, buy: trade.canBuy, sell: trade.canSell };
  // A box that is on "Bet" stays on it when betting closes, and says so: it never turns into
  // the buy form under a visitor's hand. Buying falls back to selling, as the curve does.
  const mode: Mode | null = wanted === 'bet' ? 'bet' : wanted !== null && can[wanted] ? wanted : can.buy ? 'buy' : can.sell ? 'sell' : can.bet ? 'bet' : null;

  // Until the visitor presses a side the ticket is on Believers, or on Doubters while only Believers is full.
  const side: gm.Side = chosen ?? (panel.yes.full && !panel.no.full ? gm.SIDE_NO : gm.SIDE_YES);
  const quote = open ? quoteBetText(input, side, betText) : null;
  // Both sides say what a bet of the ticket's stake would be paid. A stake the rules refuse
  // (or an empty box) is not counted: then it is the first quick bet.
  const stake = quote !== null && quote.amount !== null && quote.returns !== null && quote.amount > 0n ? quote.amount : FIRST_BET;
  const yesTimes = open ? payoutTimes(coin.market, gm.SIDE_YES, stake) : null;
  const noTimes = open ? payoutTimes(coin.market, gm.SIDE_NO, stake) : null;

  const pick = (s: gm.Side): void => {
    setChosen(s);
    setWanted('bet');
    // On a phone the box is under the two sides: bring it into view.
    box.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  };

  return (
    <div className="coin-layout">
      <MarketTop
        coin={coin}
        panel={panel}
        heading={props.heading}
        busy={busy}
        picked={mode === 'bet' ? chosen : null}
        yesTimes={yesTimes}
        noTimes={noTimes}
        timesFor={sol(stake)}
        onPick={pick}
      />

      <section className="card trade box" ref={box} aria-label="Bet on this coin, or buy and sell it">
        {mode === null ? (
          <>
            <div className="trade-head">
              <h3>Trade the coin</h3>
            </div>
            <p className="status">{trade.note}</p>
          </>
        ) : (
          <>
            <div className="tabs tabs-3" role="group" aria-label="Bet, buy or sell">
              <button type="button" aria-pressed={mode === 'bet'} className={mode === 'bet' ? 'tab tab-on' : 'tab'} onClick={() => setWanted('bet')} disabled={!can.bet && mode !== 'bet'}>
                Bet
              </button>
              <button type="button" aria-pressed={mode === 'buy'} className={mode === 'buy' ? 'tab tab-buy tab-on' : 'tab tab-buy'} onClick={() => setWanted('buy')} disabled={!can.buy}>
                Buy coin
              </button>
              <button type="button" aria-pressed={mode === 'sell'} className={mode === 'sell' ? 'tab tab-sell tab-on' : 'tab tab-sell'} onClick={() => setWanted('sell')} disabled={!can.sell}>
                Sell coin
              </button>
            </div>
            {mode === 'bet' && quote !== null && (
              <BetTicket
                coin={coin}
                panel={panel}
                quote={quote}
                amountText={betText}
                yesTimes={yesTimes}
                noTimes={noTimes}
                wallet={wallet}
                balance={balance}
                busy={busy}
                onSide={setChosen}
                onAmount={setBetText}
                onNeedWallet={props.onNeedWallet}
              />
            )}
            {mode === 'bet' && quote === null && (
              <p className="status">
                <strong>{panel.statusLine}</strong>
                {panel.closedReason !== null && <span> {panel.closedReason}</span>}
              </p>
            )}
            {mode !== 'bet' && (
              <TradeForm
                {...props}
                funds={myFunds}
                side={mode}
                state={trade}
                buyText={buyText}
                sellText={sellText}
                onBuyText={setBuyText}
                onSellText={setSellText}
              />
            )}
          </>
        )}
      </section>

      <MarketMore coin={coin} snapshot={snapshot} now={now} panel={panel} wallet={wallet} balance={balance} busy={busy} onNeedWallet={props.onNeedWallet} />
    </div>
  );
}

/** A typed number longer than this is shown in a smaller size, so that it still fits the box. */
const LONG_NUMBER = 11;

const BUY_NOTE = 'Buying moves the curve towards selling out. This is separate from betting.';
const SELL_NOTE = 'Selling moves the curve away from selling out. This is separate from betting.';

/** The small print under the box: one exact amount per row. */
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
  /** "SOL", "$DUM", or "tokens" for a coin without a symbol. */
  readonly text: string;
  /** The coin whose mark is drawn; null for SOL, which has its own mark. */
  readonly coin: Coin | null;
}

const SOL_UNIT: UnitOf = { text: 'SOL', coin: null };

function unitOfCoin(coin: Coin): UnitOf {
  const symbol = coin.symbol !== null && coin.symbol !== '' ? coin.symbol : null;
  return { text: symbol !== null ? `$${symbol}` : 'tokens', coin };
}

/**
 * The unit as a pill, the way a swap box shows a token: a round mark, then the symbol.
 * `silent` keeps it from being read aloud where the unit is spoken elsewhere.
 */
function Unit({ unit, silent = false }: { readonly unit: UnitOf; readonly silent?: boolean }) {
  // Two marks can be on the page at once: each gets its own gradient id.
  const gradient = `sol-${useId().replace(/[^A-Za-z0-9_-]/g, '')}`;
  return (
    <span className="unit" title={unit.text} aria-hidden={silent ? true : undefined}>
      {unit.coin === null ? (
        <svg className="unit-mark" viewBox="0 0 24 24" aria-hidden="true">
          <defs>
            <linearGradient id={gradient} x1="5" y1="18" x2="19" y2="6" gradientUnits="userSpaceOnUse">
              <stop offset="0" stopColor="#9945ff" />
              <stop offset="1" stopColor="#14f195" />
            </linearGradient>
          </defs>
          <circle cx="12" cy="12" r="12" fill="#111" />
          <path fill={`url(#${gradient})`} d="M8.3 6.6h10.2l-2.3 2.5H6zM6 10.75h10.2l2.3 2.5H8.3zM8.3 14.9h10.2l-2.3 2.5H6z" />
        </svg>
      ) : (
        <CoinMark coin={unit.coin} size={24} className="unit-mark" />
      )}
      <span className="unit-text">{unit.text}</span>
    </span>
  );
}

/**
 * The lower half of the box: what the trade or the bet gives. Its words and its unit share one
 * row, and the number has the row under it to itself: it is the largest thing in the box. Read
 * aloud, the unit still follows the number ("You get about 3,529,253 $DUM").
 */
function Gets({ label = 'You get about', about, unit, beside = false }: { readonly label?: string; readonly about: string | null; readonly unit: UnitOf; readonly beside?: boolean }) {
  return (
    <div className={about === null ? 'swap swap-out is-empty' : 'swap swap-out'}>
      <div className="swap-top">
        <span className="swap-label">{label}</span>
        {!beside && <Unit unit={unit} silent />}
      </div>
      <div className="swap-value">
        <b>
          {about ?? '0'}
          <span className="sr-only"> {unit.text}</span>
        </b>
        {/* a label as long as the bet's leaves no room for the unit: then it stands beside the number */}
        {beside && <Unit unit={unit} silent />}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------------------
// Bet
// ---------------------------------------------------------------------------------------

interface TicketProps {
  readonly coin: Coin;
  readonly panel: PanelModel;
  /** The quote for the side and the amount in the box. */
  readonly quote: BetQuote;
  readonly amountText: string;
  readonly yesTimes: string | null;
  readonly noTimes: string | null;
  readonly wallet: string | null;
  readonly balance: bigint | null;
  readonly busy: boolean;
  readonly onSide: (side: gm.Side) => void;
  readonly onAmount: (text: string) => void;
  readonly onNeedWallet: () => void;
}

/**
 * The bet, the way an order ticket reads: the side, the stake, what it returns as the largest
 * number, the costs as small print, and one button that asks the wallet to sign.
 */
function BetTicket(props: TicketProps) {
  const { coin, panel, quote, amountText, wallet, busy } = props;
  const side = quote.side;
  const yes = side === gm.SIDE_YES;
  const name = sideName(side);
  // A problem is said only when something is typed: an empty box is not a mistake.
  const problem = amountText !== '' ? quote.problem : null;
  // With nobody on the other side the stake would only come back: the sentence says so.
  const onlyBack = quote.returns !== null && quote.amount !== null && quote.returns <= quote.amount;
  const lock = lockLine(panel.resultIn);

  const sign = (): void => {
    if (wallet === null) return props.onNeedWallet();
    if (quote.amount === null || !quote.allowed) return;
    const amount = quote.amount;
    // A bet that went through empties the box, as a sale does: the next bet is typed anew.
    void store
      .run(`Bet ${sol(amount)} SOL on ${name}`, (recent) => buildBetAction({ wallet, mint: coin.mint, side, amount }, recent))
      .then((signature) => {
        if (signature !== null) props.onAmount('');
      });
  };

  return (
    <div className={`trade-form bet-form ${yes ? 'bet-yes' : 'bet-no'}`}>
      <div className="pick" role="group" aria-label="Pick a side">
        <PickButton side={panel.yes} on={yes} times={props.yesTimes} busy={busy} onPick={() => props.onSide(gm.SIDE_YES)} />
        <PickButton side={panel.no} on={!yes} times={props.noTimes} busy={busy} onPick={() => props.onSide(gm.SIDE_NO)} />
      </div>
      <div className="swap-pair">
        <div className="swap swap-in">
          <div className="swap-top">
            <label htmlFor={`bet-${coin.mint}`}>You bet</label>
            {props.balance !== null && <span className="swap-have">You have {sol(props.balance)} SOL</span>}
          </div>
          <div className="swap-field">
            <input
              id={`bet-${coin.mint}`}
              className={amountText.length > LONG_NUMBER ? 'long' : undefined}
              inputMode="decimal"
              autoComplete="off"
              value={amountText}
              onChange={(e) => props.onAmount(e.target.value.trim())}
              placeholder={sol(FIRST_BET)}
              aria-invalid={problem !== null}
              aria-describedby={problem !== null ? `bet-problem-${coin.mint}` : undefined}
            />
            <Unit unit={SOL_UNIT} />
          </div>
          <div className="quicks">
            {QUICK_BETS.map((amount) => {
              const text = sol(amount);
              return (
                <button key={text} type="button" aria-pressed={amountText === text} className={amountText === text ? 'quick quick-on' : 'quick'} onClick={() => props.onAmount(text)}>
                  {text} SOL
                </button>
              );
            })}
          </div>
        </div>
        <Gets label={`If ${name} win, you get about`} about={quote.returns !== null ? sol(quote.returns, 4) : null} unit={SOL_UNIT} beside />
      </div>
      {onlyBack && quote.line !== null && <p className="note">{quote.line}</p>}
      {/* One line says what leaves the wallet; the fee and the deposits open under it. A cost
          that does not come back (the market's account, on a coin's first bet) is shown open. */}
      {quote.costs !== null && (
        <details className="fees" open={quote.costs.marketCost > 0n ? true : undefined}>
          <summary>
            <span>Leaves your wallet now</span>
            <b>{sol(quote.costs.total)} SOL</b>
          </summary>
          <Facts rows={costFacts(quote.costs)} />
        </details>
      )}
      {problem !== null && (
        <p className="problem" id={`bet-problem-${coin.mint}`}>
          {problem}
        </p>
      )}
      {/* The button that signs carries the colour of the side it bets on. */}
      <button type="button" className={`btn ${wallet === null ? 'btn-primary' : yes ? 'btn-yes' : 'btn-no'} btn-block btn-trade`} disabled={busy || (wallet !== null && !quote.allowed)} onClick={sign}>
        {wallet === null ? 'Connect wallet to bet' : quote.amount !== null ? `Bet ${sol(quote.amount)} SOL on ${name}` : `Bet on ${name}`}
      </button>
      <p className="note">
        {lock !== null && `${lock} `}
        If your side loses, the stake is gone. The payout moves until betting closes.
      </p>
    </div>
  );
}

/** One half of the ticket's switch: the side, and what a bet on it would be paid. */
function PickButton({ side, on, times, busy, onPick }: { readonly side: SideModel; readonly on: boolean; readonly times: string | null; readonly busy: boolean; readonly onPick: () => void }) {
  const classes = ['pick-btn', side.side === gm.SIDE_YES ? 'pick-yes' : 'pick-no'];
  if (on) classes.push('pick-on');
  return (
    <button type="button" className={classes.join(' ')} aria-pressed={on} disabled={busy || side.full} onClick={onPick}>
      <span>{side.name}</span>
      <b>{side.full ? 'full' : (times ?? '')}</b>
    </button>
  );
}

// ---------------------------------------------------------------------------------------
// Buy and sell on the curve
// ---------------------------------------------------------------------------------------

interface TradeProps extends Props {
  readonly side: 'buy' | 'sell';
  readonly state: TradeState;
  readonly buyText: string;
  readonly sellText: string;
  readonly onBuyText: (text: string) => void;
  readonly onSellText: (text: string) => void;
}

function TradeForm(props: TradeProps) {
  const { coin, snapshot, now, wallet, funds, busy, side, state, buyText, sellText } = props;
  // What the wallet holds is known once it was read together with this coin.
  const known = wallet !== null && funds !== null && funds.mint === coin.mint;
  const tradeWallet: TradeWallet | null = known ? { address: wallet, balance: funds.balance, tokenBalance: funds.tokenBalance } : null;
  const held = known ? (funds.tokenBalance ?? 0n) : null;
  const balance = known ? funds.balance : null;
  const coinUnit = unitOfCoin(coin);

  const buy = quoteBuyText(coin, snapshot.config, now, snapshot.rent, tradeWallet, buyText);
  const sell = quoteSellText(coin, snapshot.config, now, tradeWallet, sellText);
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
        if (signature !== null) props.onSellText('');
      });
  };

  return (
    <>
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
                  onChange={(e) => props.onBuyText(e.target.value.trim())}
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
                    <button key={text} type="button" aria-pressed={buyText === text} className={buyText === text ? 'quick quick-on' : 'quick'} onClick={() => props.onBuyText(text)}>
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
                  onChange={(e) => props.onSellText(e.target.value.trim())}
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
                      <button key={percent} type="button" aria-pressed={sellText === text} className={sellText === text ? 'quick quick-on' : 'quick'} onClick={() => props.onSellText(text)}>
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
    </>
  );
}
