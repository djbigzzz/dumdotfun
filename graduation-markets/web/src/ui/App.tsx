// The page, top to bottom: the bar with the wallet, one line on what this is, today's coin
// (or the coin of the address) with its market and the box to bet and trade in, how it works,
// every launch, the launch form, what comes next and the small print.

import { useEffect, useState } from 'react';
import { DEMO_WALLET } from '../logic/config.ts';
import { chooseFeatured } from '../logic/featured.ts';
import { shortAddress } from '../logic/format.ts';
import { customRpcHost } from '../logic/links.ts';
import { CoinPanel } from './CoinPanel.tsx';
import { store, useAppState, useClusterNow, useRoute } from './hooks.ts';
import { ActivityBar, Hero, HowItWorks, LaunchForm, LaunchList, SmallPrint, TopNav, WalletButton, WalletMenu, WhatsNext } from './Sections.tsx';

export function App() {
  const state = useAppState();
  const route = useRoute();
  const now = useClusterNow(state.loaded);
  const [walletMenu, setWalletMenu] = useState(false);

  useEffect(() => {
    store.start();
  }, []);

  const snapshot = state.loaded === null ? null : state.loaded.snapshot;
  const wallet = state.wallet === null ? null : state.wallet.address;
  const funds = state.loaded === null ? null : state.loaded.funds;
  const balance = funds !== null && funds.address === wallet ? funds.balance : null;
  const activity = state.activity;
  const busy = activity !== null && activity.step !== 'done' && activity.step !== 'failed';

  const featured = snapshot !== null && now !== null ? chooseFeatured(snapshot.coins, snapshot.config, now, DEMO_WALLET) : null;
  const routeCoin = route.page === 'coin' && snapshot !== null ? (snapshot.coins.find((c) => c.mint === route.mint) ?? null) : null;
  const shown = route.page === 'home' ? featured : routeCoin;
  const focusMint = route.page === 'coin' ? route.mint : route.page === 'home' && featured !== null ? featured.mint : null;

  useEffect(() => {
    store.setFocus(focusMint);
  }, [focusMint]);

  const choices = walletMenu ? store.walletChoices() : [];
  const customRpc = customRpcHost(store.rpcUrl);
  const openWalletMenu = (): void => {
    setWalletMenu(true);
    window.scrollTo({ top: 0, behavior: 'smooth' });
  };

  return (
    <div className="page">
      <div className="top-wrap">
        <header className="top">
          <a className="brand" href="#/">
            <span className="brand-name">DUM.FUN</span>
            <span className="brand-net">devnet</span>
          </a>
          <TopNav />
          <WalletButton state={state} menuOpen={walletMenu} onToggle={() => setWalletMenu(!walletMenu)} />
        </header>
        {walletMenu && <WalletMenu state={state} choices={choices} onClose={() => setWalletMenu(false)} />}
      </div>

      {customRpc !== null && state.net !== 'not-devnet' && (
        <p className="banner">
          This page reads and sends through {customRpc}, because the address you opened says so ("rpc="). Use it only if you chose it yourself: it could show wrong numbers. Remove
          "rpc=" from the address to use Solana's public devnet.
        </p>
      )}
      {state.net === 'not-devnet' && (
        <p className="banner banner-bad">This RPC is not Solana devnet. The page works on devnet only, so it reads and sends nothing. Remove "rpc=" from the address.</p>
      )}
      {state.net === 'busy' && (
        <p className="banner">
          Network busy, retrying. {snapshot === null ? 'The page reads Solana devnet directly; this can take a few seconds.' : 'What you see may be a few seconds old.'}
        </p>
      )}

      <main>
        {route.page === 'home' && <Hero />}
        {route.page !== 'home' && (
          <p className="back">
            <a href="#/">&larr; Today's coin and all launches</a>
          </p>
        )}
        {route.page === 'bad-link' && (
          <section className="card">
            <h2>Coin not found</h2>
            <p className="plain">This link does not hold a coin's address. It may have been cut short when it was copied. Pick a coin from the list below.</p>
          </section>
        )}

        {snapshot === null && state.net !== 'not-devnet' && (
          <section className="card loading" aria-busy="true">
            <p className="plain">Reading Solana devnet...</p>
          </section>
        )}

        {snapshot !== null && now !== null && shown !== null && (
          <CoinPanel
            key={shown.mint}
            coin={shown}
            snapshot={snapshot}
            now={now}
            wallet={wallet}
            funds={funds}
            busy={busy}
            heading={route.page === 'coin' ? 'Coin' : shown.creator === DEMO_WALLET ? "Today's coin" : 'Newest coin'}
            onNeedWallet={openWalletMenu}
          />
        )}
        {snapshot !== null && shown === null && route.page === 'coin' && (
          <section className="card">
            <h2>Coin not found</h2>
            <p className="plain">
              No coin with the address {shortAddress(route.mint)} is on this launchpad on devnet. If you launched it a moment ago, it appears here within a few seconds. Otherwise check the
              address, or pick a coin from the list below.
            </p>
          </section>
        )}
        {snapshot !== null && shown === null && route.page === 'home' && (
          <section className="card">
            <div className="eyebrow">Today's coin</div>
            <p className="plain">No coin has been launched yet. Be the first: use "Launch a coin" below.</p>
          </section>
        )}

        <HowItWorks walletFound={wallet !== null || store.walletChoices().length > 0} />

        {snapshot !== null && now !== null && (
          <>
            <LaunchList snapshot={snapshot} now={now} current={shown === null ? null : shown.mint} />
            <LaunchForm snapshot={snapshot} wallet={wallet} balance={balance} busy={busy} onNeedWallet={openWalletMenu} />
          </>
        )}

        {route.page === 'home' && <WhatsNext />}
      </main>

      <SmallPrint rpcUrl={store.rpcUrl} />
      <ActivityBar activity={activity} />
    </div>
  );
}
