# Will it graduate? - on-chain markets that settle themselves (Dum.fun, Solana devnet)

Entry for the Solana hackathon "Perps and Prediction Markets", December 2026.

## In three sentences

Every coin launched on the new Dum.fun launchpad contract gets a yes/no market from its
first second:
will its curve sell out within 7 days of launch (24 hours for coins launched before
8 December 2026, 17:00 UTC)? People bet SOL on **Believers** (yes)
or **Doubters** (no) in a shared pool, and the winners split the losers' pool by stake,
with no fee. Nobody reports the result: a small new program reads the launchpad's own
on-chain record of the coin in the same transaction that settles the market, so there is
no oracle and no keeper key, and the program has no admin instruction. (On devnet the
wallet that deployed both programs can still upgrade them, so it could take the stakes or
decide a result; on 8 December it used that power to change the time limit: limit 1 below.)

**Changed on 8 December 2026.** Until then every coin had 24 hours. The owner found that
too short and changed the limit to 7 days by upgrading the devnet program. So that no
running bet changes its terms, a coin keeps the limit it was launched with: coins created
before 8 December 2026, 17:00:00 UTC keep 24 hours, later coins have 7 days. The price: a
NO bettor on a new coin waits up to 7 days and 60 seconds, and stakes stay locked that
long.

## Try it in two minutes (devnet)

Page: **https://djbigzzz.github.io/dumdotfun/** - on Solana **devnet**, with free test SOL.

1. Open the page in a browser with Phantom, Solflare or Backpack. On a phone, press
   "Connect wallet" on the page, then "Open in Phantom".
2. Switch the wallet to devnet. In Phantom: Settings, Developer Settings, turn on Testnet
   Mode and choose Solana Devnet. In Solflare or Backpack: choose Devnet in the wallet's
   network settings.
3. Get free devnet SOL at https://faucet.solana.com. 0.5 SOL is plenty.
4. The coin at the top of the page is the newest demo coin that is open for betting. Its
   card shows how much of its curve is sold and how the stakes are split. In the box
   beside it (under it on a phone) pick **Believers** or **Doubters**; a bet of 0.05 SOL
   is filled in. Read what the bet would return and what leaves your wallet, and press the
   bet button to sign. The pools change within seconds.
5. Also there: the list of every launch, a form to launch your own coin (about 0.015 SOL),
   tabs in the same box to buy and sell the coin, an **Update market** button that anyone
   may press to record a result, and **Claim** on settled markets you bet on.

Nothing on the page costs real money. The program is new and has had no outside audit.

## What was built during the hackathon (1 to 8 December 2026)

Only this folder is the entry. All of it was built from 1 December on:

| Part | Where | What it is |
|---|---|---|
| The program `graduation_markets` | `programs/graduation_markets/src` | Four instructions: `bet`, `observe`, `settle`, `claim`. Plain SOL, no token program, no admin instruction, no fee, no setting. |
| Its tests | `tests-math/`, `tests-svm/` | 14 tests of the payout arithmetic and 345 sandbox tests that run the real launchpad, real Raydium and real Metaplex. |
| The TypeScript client | `client/gradmarket.ts` | One file that builds and reads everything for both programs: addresses, account readers, curve and payout arithmetic, every instruction, a checker for bet transactions. 121 tests. |
| The scripts | `client/crank.ts`, `client/demo-launcher.ts`, `client/run-helpers.sh`, `client/devnet/` | The crank (sends the public `observe`, `settle` and the launchpad's `migrate` when due), the demo launcher (a new demo coin every 4 hours), a small runner that keeps those two going through judging, and scripts to upload, check, bet, trade and claim on devnet. The crank, the launcher and the devnet scripts default to a dry run and refuse any cluster but devnet. |
| The page | `web/` | A static page (React) that reads devnet straight from the browser and builds every transaction with `client/gradmarket.ts`. The wallet only signs. 65 tests. |
| Devnet deployment | 7 December 2026 | Both programs uploaded in Solana's new program format (SBPF v3), the launchpad set up, a full scripted run (below). |
| Devnet upgrade | 8 December 2026 | The markets program replaced at 13:44 UTC by the hackathon wallet, which holds its upgrade authority, to change the time limit: 7 days for coins created from 8 December 17:00 UTC, 24 hours for older coins. A rule change, not a bug fix. The launchpad program was not touched. Transaction `4PnUrdcHgg3dYU5Btun1119FWcqxyjCfx6sCVJfCQaBbzoCamQ7yXaz5pDDcCLvoBCyQGzoeTz2pjTukm29wvKRa`. |

What existed before and is **not** part of the entry:
- The Dum.fun launchpad program (bonding curve, then a Raydium pool), finished on
  24 November 2026. Only its devnet copy is new. It went through several internal review
  rounds by AI agents and has had no outside audit; where comments and scripts in this
  folder call that build "audited", they mean those rounds.
- The Dum.fun website. Its older markets are kept in a database and paid by a server key.
  They are a different thing and are not part of this entry. The site's own Launch page
  uses the previous launchpad program; coins launched there have no market here.

## How it differs from PumpMarket

PumpMarket, by its own press release of 26 February 2026, runs pooled SOL bets on whether
a pump.fun token graduates within one hour, on mainnet. Press coverage of its launch
describes an automated keeper that resolves the markets from on-chain data. We have not
looked inside how it resolves markets or holds money.

Here:
- **The result is read, not reported.** `settle` takes three accounts: the market, the
  coin's curve account and the launchpad's settings account. The program checks that the
  last two really belong to the launchpad, reads the time the curve sold out, and writes
  the result. No keeper, no data provider, no reporter, no key that decides.
- **Anyone can settle.** `settle` needs no special signer. Our crank script just presses
  the same public button early; the page has it too ("Update market"). If our PC is off,
  any bettor can do it.
- **Built into the launchpad.** Every coin has a market at an address that follows from
  the coin's address. Nobody lists anything.
- **Capped below the cost of cheating.** Each side holds at most 1 SOL, and betting closes
  once half the curve has been sold. For a buyer who does not hold the coin already,
  buying the rest of the curve to force a YES and selling straight back loses at least
  11.5 SOL (even with every fee at zero), to win at most 1 SOL (or 2 SOL for someone who
  holds the whole YES side).
- **7 days, not one hour.** On a small launchpad a curve seldom sells out within an hour.
  We started with 24 hours; that proved too short as well, so on 8 December the owner
  changed it to 7 days (coins created before the change keep 24 hours). The price: a NO
  bettor waits a week for the result.

## Addresses on devnet

| What | Address |
|---|---|
| graduation_markets program | `7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ` |
| Launchpad program (Dum.fun) | `4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG` |
| Demo wallet (launches the demo coins) | `Hu2Yckbp52wUgcXFiJPEgAXErUUFKemCPCrZG6wQuiU1` |
| Crank wallet | `46zb47rKeV1gT9SQLZbAWeqBSgShmQtei5JU3Wuhz7kX` |

Open any of them at `https://explorer.solana.com/address/<address>?cluster=devnet`.

The demo markets, as they stood on 7 December 2026 at about 15:30 UTC:

| Coin | Mint | Market | State then |
|---|---|---|---|
| Demo 1 | `4Htp95hnSYYVmceTdK8jUW7RyBeRHitXUxNJYT5m356s` | `C5oHdvQk7v7vAbzVsfaXHCyryYCfEQ9ZB6rnBdZLdsgu` | **Believers won.** Pools 0.35 vs 0.35 SOL. Curve sold out, coin moved to a real devnet Raydium pool. |
| Demo 2 | `2wv5sWM2bHQTZfsbjdEdDHNjhzppTj4wb4dKbAs79HAo` | `6uceqY4znQGAqWYf9JZ3dhaSBGSVwn7PHBnPXtU19rWB` | Bets on one side only (0.05 SOL on Believers). Unless a Doubter arrives, it is refunded from 7 December 19:49 UTC. |
| Demo 3 | `K1re8s7LZRv4AhTDagpb2xeyo161eaT4q5NSRvUCHY6` | `4ReM8paNeETgNUebaDY2FUTKBYX3KjwuWimXCLXuGK4j` | Betting closed for good: the curve was bought past half, the crank recorded it, then everything was sold back. Doubters win from about 8 December 13:50 UTC unless it sells out first. |
| Demo 4 | `FuVnsCLjjzpWG7Zs5uipMFLegWRkzvrsS1B5cAosFKhT` | `4cLbYapyiFWLsLso5sUKNZVdCsAsmtmY3PDjiak7sWiD` | Open until 7 December 19:52 UTC. Pools 0.11 vs 0.10 SOL, all from team wallets. Result by 8 December 13:53 UTC. |

Since then: nobody bet against Demo 2, so when its betting closed on 7 December at 19:49
UTC the crank settled it as a refund within half a minute, by itself (transaction below).
Demo 3 and Demo 4 were launched before the change and kept their 24 hours. Neither sold
out, so the Doubters won. The crank recorded both results by itself on 8 December at
13:50 and 13:53 UTC, minutes after the upgrade and through the upgraded program
(transactions below).

The list on the page also shows two coins launched by the page's own test from a team
wallet: "Page test 🚀 long name 🌕 ok" (a market with 0.05 vs 0.06 SOL) and "Browser test
coin" (no bets). They are labelled "demo" like the others.

While the demo launcher runs, a new "Demo N" coin with 0.05 SOL on each side appears every
4 hours until 16 December, so there is always a market open for betting. One demo coin has
a name and a picture of its own, Dogewithhat ($HAT), launched by hand with the same script
on 8 December to show how a coin with a logo looks on the page and in a wallet. It is a
devnet test coin like the others and is labelled "demo".

Results come more slowly since the change. Demo 5 to Demo 8 were launched before it and
reach their 24 hours between 8 December about 18:07 UTC and 9 December about 13:48 UTC.
From Demo 9 on (launched at 17:04 UTC on 8 December) the demo coins have 7 days, so
their NO can be recorded at the earliest 7 days and 60 seconds after launch: from the
evening of 15 December (UTC), the last day of judging. Until then, results come only from
those older 24-hour coins, from any coin that sells out, and from markets with bets on one
side only (refunded when betting closes). About 6 new markets a day now
wait a week for their result instead of a day. On 16 December 00:00 UTC the demo launcher
on our PC stops, so no new demo coins appear, and from then on the crank is not started
again if it stops. The markets launched until then reach their deadline by about 23
December. Whether our crank is still up or not, anyone can record a result with "Update
market".

Transactions worth a look (open at
`https://explorer.solana.com/tx/<signature>?cluster=devnet`):
- The purchase that sold Demo 1 out, with `settle` in the same transaction (instruction #4
  has three accounts and no signer of its own):
  `4xJ7EnVkaFM5nxXnk45BFStSZaSm95h72zTKXwHYR6pKhpdLu9ZXXFR1n4JMVmuwDfBnfvdUHYXMb6qQnK4wXAkJ`
- A winner's claim of 0.5 SOL on Demo 1:
  `HBWvyMajxuUpAcgEWHs3tALP2t8xUSeL516r8y6twYpovnwmNHdRp5wuqefiiugq5BtyUGmw32URqPLqGPahubs`
- The crank recording "half sold" on Demo 3:
  `5VTnzruP7TYSkgTVTn9EPiymQjFXGzn5RnFXd46z8YYD5J282jQbGj1DTTdj2ndHLS2g2mE5hzxqVTmBKJZ4YdHH`
- The crank settling Demo 2 by itself, a refund because one side had no bets (the
  instruction has three accounts and no signer of its own; the crank's wallet only pays
  the network fee):
  `xuUQdosJqD9rAd4GhXvyYiabpTgCHWpdvtE3GjQtXVb1SeMDU4R9jwyiiZt1CWHDQweqUMw8TqXS7n3ik7i7huT`
- The upgrade of 8 December: the hackathon wallet replaces the markets program.
  `4PnUrdcHgg3dYU5Btun1119FWcqxyjCfx6sCVJfCQaBbzoCamQ7yXaz5pDDcCLvoBCyQGzoeTz2pjTukm29wvKRa`
- The crank recording NO for Demo 3 and for Demo 4, each a few seconds after its 24 hours
  and 60 seconds were over, minutes after the upgrade:
  `4v7VLdwtgjhDhHZJnbKXYkvMfRQxWPsPriEzvvojdTqqgtA6Hjs68h9TQxeSrz9JSryDNfy2nYiYPnQKwabeVTAh`
  `URQmm2aRWURggT6SVSTJu7BXi3EkJw61fPZJhuYvcvzDL9QEdLRpMdNAa9rtNCVbgStsyLusjFiYaBLREscEZyR`

## The rules

| Rule | Value |
|---|---|
| Question | Does the coin's curve sell out (all 793.1 million curve tokens bought, about 85 SOL) before its time limit runs out? |
| Time limit | 7 days after launch for coins created at or after 8 December 2026, 17:00:00 UTC (unix time 1,796,749,200); 24 hours for coins created before that moment. It depends only on the coin's creation time, which the launchpad never changes. |
| Sides | Believers say YES, Doubters say NO. SOL only. |
| Smallest bet | 0.01 SOL |
| Betting is open | for 6 hours after launch, and only while the curve has never sold out, at least half of it is unsold, and the launchpad was not paused or on hold (a hold released early counts only if it was recorded first). Once anyone has recorded "more than half sold" (`observe`), betting stays closed for good, even if holders sell back later (Demo 3). |
| Caps | 1 SOL per side per market; 0.25 SOL per wallet per side |
| YES wins | the launchpad's record shows a sell-out before the time limit ran out. Can be recorded at once. |
| NO wins | no sell-out in time. Can be recorded from 60 seconds after the time limit: 7 days and 60 seconds after launch (24 hours and 60 seconds for coins created before the change). |
| Payout | stake back plus a share of the losing pool by stake. Example: YES 0.6, NO 0.4, YES wins: 0.15 on YES gets 0.25 back. |
| Fee | none |
| Everybody refunded | if one side has no bets at all when betting closes, or if the launchpad was paused or on hold and the market would end NO (a hold released early counts only if it was recorded first) |
| Who records the result | anyone (`settle`) |
| Who gets paid | each bettor presses Claim once for their own bet |
| Admin | none: no admin account, no setting, no pause, no special signer. (On devnet the wallet that deployed both programs can still upgrade them, so it could take every stake or decide any result, and on 8 December it used that power to change the time limit: limit 1 below.) |

The rules are fixed in the program's binary; no instruction changes any of them. The time
limit was changed once, on 8 December 2026, by replacing the program, and coins created
before the change kept their limit.

## How it was tested and reviewed

- **Program, 1 December 2026:** all 343 tests passed: 14 native tests of the payout
  arithmetic and 329 sandbox tests in 28 files. The sandbox runs the real launchpad binary (its
  hash is checked), real Raydium, Metaplex and SPL Token. Each refusal test names its
  error code; most also check that nothing changed. One file plays the "buy the curve out
  to force YES" attack with a real Raydium pool and checks the attacker loses.
- **Review by AI agents, 1 December 2026:** the reviewers were AI agents, not people and
  not an outside firm. Five of them attacked the program and the design (money, accounts,
  the launchpad, economics, specification against tests), a sixth the TypeScript client.
  A second agent then tried to refute each finding. About thirty findings, all low or
  informational. No defect was found in the program, and the review changed no market
  rule (the time limit was changed later, on 8 December, by the owner). 86 of the 329
  sandbox tests of 1 December were written by these reviewers. This is not an audit.
- **New program format, 7 December 2026:** devnet stopped taking the older format, so the
  same source (at that time unchanged since 1 December) was built again as SBPF v3. The new default
  build ran through the same suite: 338 passed, 5 failed. All 5 failures are checks that
  compare it with the older-format builds or with figures recorded from them (file size,
  a count inside the binary, compute units); no test of a market rule failed. The devnet
  file that is deployed was not run in the sandbox; it was run on devnet (next point).
- **On devnet, 7 December 2026:** a scripted run went through on the first try: launch a
  coin, purchases, four bettors on both sides, `observe` at half sold, a buy-out with
  `settle` in the same transaction (YES won), the move into the real devnet Raydium pool,
  claims, a sale into the pool. A check confirmed the deployed bytes equal the checked
  files. Measured on devnet: a bet 16,560 to 30,125 compute units (the first bet on a
  coin creates its market and costs the most), `observe` 4,411, a claim 4,979.
- **Time limit changed, 8 December 2026:** the source was changed so that `settle` uses
  7 days for coins created from 8 December 17:00:00 UTC and 24 hours for older coins.
  Nothing else in the program changed. The sandbox suite was changed and extended for the
  new rule: ordinary tests now create their coins after the change, so they run the
  7-day rule. Two test files are new. `tests-svm/tests/limit_change.rs` tests both kinds
  of coin and the exact moment of the change, and compares the build from before the
  change with the new one for coins created before it. `tests-svm/tests/hold_lapse.rs`
  tests a graduation hold that runs out by itself before the deadline, which the 7-day
  limit makes an ordinary case (one hold lasts 3 days). Re-run after the change: all 359
  tests passed, 14 native tests of the payout arithmetic and 345 sandbox tests in 30
  files. The new default build is 209,688 bytes, SHA-256
  `a6a4020c884b3f45981eca2442d707ce348fb738663ebfb9e17040531a4d93fa`. The suite on the
  SBPF v3 default build of the new source: 354 passed, 5 failed. As on 7 December, all 5
  failures are checks that compare it with the older-format builds or with figures
  recorded from them (file size, a count inside the binary, compute units); no test of a
  market rule failed. The upgrade deployed the SBPF v3 devnet file (181,400 bytes,
  SHA-256 `4ab43adaa3d5e6475e24034243b943219c4f174b529f776bcc0d00a9cf7d07fd`); that file
  was not run in the sandbox.
- **Checks around the upgrade, 8 December 2026:** before it, four AI agents read the
  change (the program, the client, the page, the order of the steps) and found no defect
  in the program; their findings were about the page's wording, the order of the steps
  and one gap in the tests (closed by `hold_lapse.rs`). Eleven deliberately wrong versions of the change were built (7 days for every
  coin, the moment of the change one second off, the clock used in place of the creation
  time, and so on): the tests caught every one, each with at least four failing tests.
  This is not an audit. The upgrade went out at 13:44 UTC; a check then confirmed that
  the bytes on devnet equal the file. The first transactions through the upgraded
  program: the demo launcher launched Demo 8 with a bet on each side (13:47 UTC), and the
  crank recorded NO for Demo 3 and Demo 4 once their 24 hours and 60 seconds were over
  (13:50 and 13:53 UTC). So coins from before the change did keep their limit.
- **Client and page:** `client/` 121 tests and `web/` 65 tests pass
  (re-run on 8 December, after the change). The page's tests check its numbers against what the sandbox really paid.
  On 7 December the page's own code also sent real devnet transactions: a launch, a
  purchase, a sale, bets on both sides and a winner's claim. A test wallet signed them in
  place of Phantom. Each one moved exactly the SOL the page had shown, to the last
  lamport.

Not yet tested: a bet signed in a real Phantom, Solflare or Backpack (a stand-in test
wallet signed instead); "Update market" and a refund claim from the page; the crank's
`migrate` on devnet and its `settle` of a YES result (the same code ran inside the
scripted run; by itself the crank has settled a refund, Demo 2 on 7 December, and two NO
results, Demo 3 and Demo 4 on 8 December); the crank running for days on the public
devnet RPC. The 7-day limit has not been seen at work on devnet: coins with it can be
created from 8 December 17:00 UTC, and such a market can end NO at the earliest on
15 December 2026 at 17:01 UTC.

## Running the checks yourself

The client and the page need only Node.js 22.18 or newer (they run TypeScript files as they
are; we used 24.12).

Run each line in bash from this folder (`graduation-markets/`), in this order: the page's
tests load the client's module and need the client's packages.

```
(cd client && npm ci --ignore-scripts && npm test)   # 121 tests; in a fresh copy 3 skip: two need built program files, one needs output of the Rust test rv_client
(cd web && npm ci --ignore-scripts && npm test)      # 65 tests
(cd web && npm run build)                            # writes web/dist, the built page
```

The arithmetic tests of the program need only Rust:

```
cargo +stable test --manifest-path tests-math/Cargo.toml    # 14 tests
```

**The 345 sandbox tests cannot be run from this folder alone.** They compile the Dum.fun
launchpad's own test kit by path and load the launchpad's program file, Raydium, Metaplex
and SPL Token from a folder next to this one (`../bonding-curve-mainnet`). That folder is
the launchpad's code base, which existed before the hackathon and is not published here.
With it in place: build the program (`anchor build --no-idl`), then run
`./run_all_tests.sh <log folder>`. Other program files can be named with the environment
variables `GM_LAUNCHPAD_SO`, `GM_PROGRAM_SO` and `GM_DEVNET_PROGRAM_SO`. The tests in
`limit_change` that compare the new build with the build from before the change need that
older file, which is not published (`GM_OLD_PROGRAM_SO` names it). Without it they print a
note and compare nothing.

## Honest limits

1. **New and unaudited.** On devnet, the wallet that deployed the program can still replace
   it, and so could take every stake or decide any result. The same wallet can replace the
   launchpad (limit 4). On 8 December 2026 this power was used for the first time: the
   wallet replaced the markets program to change the time limit from 24 hours to 7 days
   for new coins. That was a rule change, not a bug fix.
   Before mainnet: an outside audit, then that power removed or given to a multisig.
2. **A big buyer can force YES.** Anyone can buy the rest of a curve. The caps make that a
   bad deal while betting is open (for a buyer who holds none of the coin and sells
   straight back, a loss of 11.5 SOL or more to win 1 to 2 SOL), but they do not stop
   someone who wants the coin anyway.
   And once a curve is about 89% sold, buying the rest and selling straight back can lose
   less than the 2 SOL a market can hold, so near the very end somebody who holds most of
   the YES side can gain by pushing it over the line. On devnet SOL is free, so the caps
   protect nothing there.
3. **The refund of a one-sided market is not a protection.** One bet of 0.01 SOL on the
   empty side, even in the last second, turns a lone 1 SOL stake into a real bet at up to
   100 to 1 against it. The page says so while one side of a market is still empty.
4. **Dum.fun's own launchpad keys matter.** They can pause the launchpad or hold
   graduations, which cancels a market that would end NO; a key holder who bet could
   avoid a loss that way. A hold released early counts only if somebody recorded it on
   the market first. If nobody did, a market whose curve misses the deadline ends NO,
   even if only the hold kept it from selling out in time (the crank records holds
   while it runs). One graduation hold lasts 3 days, so with the 7-day limit a single
   hold no longer covers a coin's whole window. A pause, a recorded hold, or a hold that
   ran out by itself without being released turns a would-be NO into a refund, so
   refunds are now more likely.
   Whoever can replace the launchpad program decides every result. On
   devnet the team's wallets hold those keys and bet on the demo coins; the page says so.
5. **Small, thin markets.** One person with several wallets can fill a side or set the odds
   the page shows, and late bettors know more than early ones. 1 SOL per side keeps the
   damage small and also keeps the markets small.

The full list, with numbers, is section 6 of [DESIGN.md](DESIGN.md). Also for the demo:
the crank and the demo launcher run on one PC, and the page reads the public devnet RPC,
which may show "Network busy" when many people visit at once.

## Where it goes next

One coin at a time, made into a game:
- **Coin of the Week:** players vote in one big memecoin that people already trade.
- **Every hour: UP or DUM.** Where will it be in one hour?
- **Once a day: a duel** against a challenger coin.
- **Free points first.** Real SOL only after a lawyer has looked at it and an outside audit
  is done.

This is designed, not built. The page says so in a few lines.

## Where to read more

- [DESIGN.md](DESIGN.md): the full specification. Section 2 is the program, section 6 the
  risks. It was written before the devnet run and the page, so a few lines in it are
  older than this README: the scripts have now run on devnet, and the page is a plain
  static page with no server routes. Where the two differ, this README says what exists.
- [client/README.md](client/README.md): the client, the scripts and the devnet deployment.
- [web/README.md](web/README.md): how the page is built and where its files go.
- On this branch this folder sits next to the Dum.fun site's own code. `npm run build` in
  `web/` writes three files (`index.html` and two files in `assets`, whose names change
  whenever the code changes). A copy of them is in `client/public/graduate/`, the folder
  the site serves at `/graduate/` whenever the site itself is published. The same three
  files are on the branch `gh-pages`, which GitHub serves at the address under "Try it in
  two minutes". Use that address: it does not depend on the site.
