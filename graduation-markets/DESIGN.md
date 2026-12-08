# Will it graduate? - design of the Dum.fun hackathon entry

Status: version 3 of 1 December 2026, deployed on Solana devnet on 7 December 2026 in
Solana's new program format (SBPF v3): `graduation_markets` at
`7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ`, reading the launchpad at
`4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG`. Upgraded on devnet on 8 December 2026 at
13:44 UTC for one rule change: the time limit (below). Nothing is on mainnet.

**Changed on 8 December 2026.** The time limit for a sell-out was 24 hours from the
token's creation. The owner found that too short and changed it to 7 days. A token keeps
the limit it was launched with: a token created before 8 December 2026, 17:00:00 UTC keeps
24 hours; a token created at or after that moment has 7 days. Nothing else changed. The
change reached devnet by an upgrade of the deployed markets program, sent by the
hackathon wallet that holds the upgrade authority; the launchpad was not touched. That
is the same power that could take stakes or decide results (2.11). The rule
is specified in 2.1, 2.3, 2.6 and 2.9, and explained in 2.15; the tests are in 3.2; the
demo in 4.5 and 4.6; the timeline and the build in section 5.

**Note added on 7 December 2026.** This document was written on 1 December, before
anything was deployed. Sections 2 (the program), 3 (the tests) and 6 (the risks) describe
what was built. The web part was built more simply than section 4 planned: the page is one
static page (`web/`) that reads devnet from the browser. There are no server routes, no
Solana Action, no per-coin preview card and no RPC route of the site. The scripts have run
on devnet, and the two helpers run from `client/run-helpers.sh` on one PC, with no backup
timer. Wherever this document speaks of those planned parts, [README.md](README.md) says
what exists. The launchpad's own folder (`bonding-curve-mainnet`) is not in the public
repository.

Hackathon: Solana "Perps and Prediction Markets". Submissions close Tuesday 8 December
2026, 4:00pm ET (21:00 UTC). Judging runs through 15 December. Judges ask one question:
could this be a real product that people will actually use.

Folder: `graduation-markets`, at the root of the repository. On the PC it was built on,
the launchpad's folder sits next to it as `bonding-curve-mainnet`; that folder is not
published. Every path in this document is relative to the repository root. For the
program (section 2) this file is the specification: anything the program does that is
not written there is a bug, and anything written there that the program does not do is a
bug.

The launchpad in `bonding-curve-mainnet` (program `dumfun`, version 0.4.3) is final.
Nothing in that folder is changed: not its source, not its Cargo workspace, not its
lockfile, not its built binary. The new program only reads the launchpad's accounts.

## 0. Read this first

### 0.1 Three things the research changed

1. Buttons inside the X feed are gone in practice. They were always drawn by a wallet's
   browser extension, and only for links listed in Dialect's registry. Phantom's
   documentation says it has discontinued Blinks. Dialect's registry, its test site
   (dial.to) and its documentation were offline on 1 December 2026. We did not check
   Backpack or Solflare, and we did not look at dial.to again after that. So the entry is:
   share a link on X (the page has a title and a description for link previews; the
   per-coin card was not built), a tap opens the bet page in the wallet, the wallet
   signs. (A standard Solana Action for other clients was planned and not built.) We say
   "share on X, bet from the link in a few taps". We never say "bet inside the X feed".
2. The market engine is our own small pool, not PREDICT's pm-AMM. Reasons in 2.2. The
   entry competes in the main track, not for the pm-AMM bounty.
3. When this was written the new launchpad was not on devnet yet, and the demo needs it
   there. Both it and this program were deployed on devnet on 7 December (section 5).

### 0.2 What the reviews changed

The two reviews of the design. A halt of the launchpad can no longer turn a market into a
NO: `settle` reads the launchpad's settings itself, and `report_halt` is gone (2.5, 2.9).
"Half sold" closes betting, and for good once that has been recorded on-chain (`observe`;
the crank sends it within 30 seconds) (2.8). One wallet stakes at most 0.25 SOL per side,
and only the owner claims a position, so a bet never vanishes from the page (2.6). The
page builds every transaction in the browser (4.2). A script keeps demo markets open
through judging (4.5). The devnet request was split in two: the launchpad first, then this
program. The pm-AMM appendix is deleted.

The review of the finished program (3.4). It found no defect in the program and changed
no rule. (The owner changed one rule later, on 8 December: the time limit, 2.15.) It changed this text, the tests and four limits in the client module:
- A market with bets on one side only is refunded only if nobody at all bets on the other
  side. That is not a protection, and the text no longer presents it as one (1.1, 1.2,
  2.7, 2.8, section 6).
- Every refusal a user can meet is named with its real code (2.4, 2.6, 2.12).
- What Dum.fun's launchpad keys and the team's demo script can do is described as it is
  (2.5, 2.10, 2.11).
- The check of a bet transaction caps the network fee, and the builders refuse loose
  limits (4.1). The panel says what is risked (4.2).
- The tests cover the order of refusals, a falling rent price, several claims in one
  transaction and the devnet build (section 3).

### 0.3 Words

- Curve: the bonding curve the launchpad gives every token. It sells 793.1 million tokens.
- Sell out: all 793.1 million curve tokens are bought (about 85 SOL). The launchpad
  writes the time of the first sell-out into the token's account and never changes it.
- Graduate: in this market, "graduates" means "the curve sells out". The move to a
  Raydium pool comes right after. Anyone can trigger it. It is not part of the bet.
- Halt: the launchpad is paused (no trading at all) or has graduations on hold (no curve
  can sell out). Only Dum.fun's launchpad keys can do either.
- Lamport: the smallest unit of SOL. 1 SOL = 1,000,000,000 lamports.

## 1. The product

### 1.1 In five sentences

1. Every token launched on Dum.fun's new launchpad contract has a yes/no market from its
   first second: will its curve sell out within 7 days of launch? (24 hours for a token
   created before 8 December 2026, 17:00 UTC: 2.15.)
2. Anyone can bet SOL on YES or NO during the token's first six hours, on the token's
   page or from a link shared on X.
3. Nobody reports the result: a small program reads the launchpad's own on-chain record
   of the token and pays the winners, with no oracle and no admin instruction in the
   program, and the site's server never builds, signs or holds anything for a bet placed
   on the page.
4. Winners get their stake back plus the losers' pool, shared by stake, with no fee. If
   nobody at all has bet on the other side when betting closes, or the launchpad was
   halted (a pause, or a graduation hold on record) and the curve did not sell out in time,
   everybody gets their stake back.
5. Each side of a market holds at most 1 SOL, and betting closes once half the curve is
   sold (for good once that has been recorded on-chain, which the crank does within 30
   seconds), so somebody who bets YES, buys the token out and sells it again at once
   loses more than ten times what the bet can win.

Three limits belong next to these sentences. On devnet the wallet that deployed both
programs can still replace them, so it could take every stake or decide any result; on
8 December it used that power to change the time limit (2.15). That key is removed or
moved to a multisig before mainnet (2.11). Sentence 5 is about a buyer who does not hold the token already; for large
holders, and for buyers who keep the tokens, see 2.10. And the refund of sentence 4 does
not protect somebody who bets alone on one side: one bet of 0.01 SOL on the empty side,
which can come in the last second before betting closes, turns his stake into a full bet
at up to 100 to 1 against him (2.8, section 6).

### 1.2 Who it is for

- Traders on launch day. On Dum.fun today, outside the site's older database markets
  (1.6), a trader who thinks "this one will not make it" can only stay out. Here they can
  bet NO. And a YES bet is a way to back a launch
  without holding the coin through its swings. It is a real bet: the whole stake is at
  risk as soon as anybody at all has bet NO, even 0.01 SOL in the last second (2.8).
- Buyers. The market on the token page is a public, money-backed opinion on the launch,
  which one well-funded person can set while few others bet (section 6).
- The launchpad. Each launch gets a second reason to be watched and shared.

### 1.3 What is new against PumpMarket

PumpMarket is the same kind of market, and it is live. By its own press release
(26 February 2026) it runs pooled SOL bets on whether a pump.fun token graduates within
one hour, on mainnet. One press report says its results come from data feeds of Bitquery,
Helius and Birdeye; we found no first-hand source for that. That is all we know. We have
not examined how it holds money, limits markets or handles refunds.

What differs here:

- The result is read by the program itself from the launchpad's own account, in the
  transaction that settles the market. No data provider, no reporter, no keeper key.
  Anyone can trigger the settlement. Once recorded, a result can be changed only by
  replacing this program. Before that, Dum.fun's launchpad keys can turn a NO into a
  refund with a pause or a hold. They can also help a curve miss its deadline: with a hold
  released before anybody records it, or with a fee raised in front of the purchase that
  would sell it out. Whoever can replace the launchpad decides every result (2.11).
- The size of a market is capped below the cost of forcing its result, and the
  arithmetic is public (2.10).
- It is built into the launchpad. Every launch has a market at an address that follows
  from the token's address, on the token's own page. Nobody lists anything.
- Stakes go back by rule, on-chain, when one side is empty or the launchpad was halted.
- 7 days, not one hour. On a small launchpad a curve needs about 85 SOL of buying, which
  seldom comes within an hour, so a one-hour market would be NO almost every time. Until
  8 December the limit was 24 hours. The owner found that too short, so it is now 7 days
  for tokens created from 8 December 2026, 17:00 UTC (2.15). The price: a NO bettor waits up to 7 days and 60
  seconds for the result, and every stake stays locked that long. And a pause, or a
  graduation hold that was recorded or never released, turns a would-be NO into a refund
  (2.15), so refunds become more likely. The number is the owner's call.

### 1.4 What is new against generic prediction-market front ends

About 30 public repositories from this hackathon build on PREDICT's pm-AMM. In the ones
we read, a keeper wallet holds the key that declares the result. We did not read all of
them.

Ours is a new on-chain program with one job. The result comes from another program's
state, read in the same transaction that settles the market.

### 1.5 Why Solana

- The launches are on Solana, and so is the launchpad. The market sits where its users
  and its facts already are.
- A market per launch must be cheap. Here it costs the first bettor about 0.0017 SOL.
- Bets, results and payouts land in seconds, which fits tokens that live for hours. The
  purchase that sells a curve out and the settlement can even share one transaction.
- The hackathon's own list names this: "resolution and oracles" under prediction
  markets, and "markets inside the apps people already use" under consumer.

### 1.6 What existed before the hackathon

- The launchpad program (finished 24 November 2026). It is the base, not part of the entry.
- The Dum.fun site, which already has prediction markets of an older kind: pooled in a
  database, paid out by a server key, including server-settled graduation markets. They
  stay as they are and are not part of the entry.

The entry is everything in this folder, including the page in `web/` (the server routes
planned in section 4 were not built). All of it is built between 1 and 8 December. The submission text says so.

### 1.7 Do perps on predictions exist, and why this is not one

Yes, in small forms. Not, as far as we could find on 1 December 2026, as a perp on an
outcome's odds at a large venue.

- Small ones: dYdX ran a leveraged perp on the 2024 US election (TRUMPWIN-USD, up to 20x
  at launch, later about 1.7x). D8X offered leveraged Polymarket markets. Drift's BET
  (2024) is a prediction market inside a Solana perps exchange.
- The big names' perps are on prices, not on outcomes: Polymarket Perps (September 2026)
  and Kalshi's perps (2026) cover crypto, stocks, indices and commodities. Hyperliquid's
  HIP-4 (May 2026) added outcome contracts, which have an end date and settle to 0 or 1.
- Research: two 2026 papers study the "event-linked perpetual". One stress-tests it and
  reports mostly negative lessons: leverage carried into a result that jumps to 0 or 1
  leaves a hole that funding payments cannot fill.

Why this entry is not a perp: a yes/no question that ends within 7 days has nothing
perpetual about it, its price jumps instead of drifting, and a perp engine (margin,
funding, liquidations, keepers) is not a one-week job.

Sources (public reports, read as summaries on 1 December 2026):
dydx.foundation/blog/a-primer-on-trumpwin-on-dydx,
blockworks.co/news/d8x-debuts-leveraged-polymarket-markets, decrypt.co/377483,
coinmarketcap.com/academy/article/kalshi-and-polymarket-race-to-launch-crypto-perps,
messari.io/report/hip-4-outcomes, arxiv.org/abs/2605.10400,
huggingface.co/papers/2605.10428.

## 2. The on-chain program: `graduation_markets`

Anchor 0.30.1 crates, built with Anchor CLI 0.30.0, like the launchpad. It uses no token
program: all money is plain SOL.

### 2.1 The rules on one page

| Rule | Value |
|---|---|
| Question | does the token's curve sell out before its deadline? |
| Limit and deadline | the limit is 7 days (604,800 seconds) for a token created at or after 8 December 2026, 17:00:00 UTC, and 24 hours (86,400 seconds) for a token created before that moment (2.3, 2.15). `deadline` = `created_at` + the limit |
| Bets | SOL, on YES or NO, 0.01 SOL or more per bet |
| Betting is open | for 6 hours after creation, while the curve has never sold out, until half of the curve's tokens have been seen sold, and while no halt of the launchpad has been seen |
| Caps | all YES bets of a market together at most 1 SOL, all NO bets together at most 1 SOL; one wallet at most 0.25 SOL per side |
| YES | the launchpad's `completed_at` is set and is less than `deadline`. Can be settled the moment it is true |
| NO | no such sell-out, the clock is at least 60 seconds past `deadline`, and no halt of the launchpad has been seen since the token was created |
| Payout | winners: stake plus a share of the losing pool in proportion to stake, rounded down |
| Fee | none |
| Stakes returned | if one side has no bets; or if the market would end NO and a halt of the launchpad has been seen |
| Who settles and pays | anyone can send `settle`; each bettor claims his own position |
| Admin | none |

### 2.2 pm-AMM or our own pool: our own pool

We build a simple pooled market (parimutuel) in SOL. We do not use PREDICT's pm-AMM as the
engine. Reasons:

1. The result here is a jump, and the chain shows it at once. A pm-AMM market keeps
   trading until its end time and cannot be stopped early. After a sell-out anyone could
   buy YES below its value until the end, and whoever supplied the liquidity would pay.
   The pm-AMM is made for results that move slowly, such as a price above a level.
2. A plain pm-AMM market is resolved by a key, the key of whoever created it. Its "Bet
   Vault" form accepts any address as resolver, so a program could be the resolver, but
   only after the end time. A YES that is certain after ten minutes would wait until the deadline.
3. The pm-AMM program can be replaced by a single key and has no outside audit (its own
   documents say so). "No admin" would then rest on that key.
4. In practice its money is USDC: documents, tools and faucet assume it. Our users hold SOL.
5. Each pm-AMM market costs about 0.05 SOL of rent that never comes back, plus liquidity
   that somebody must put at risk. We want a market on every launch, and most launches die.
6. It is built with Anchor 1.0 and we use 0.30.1. Every call would have to be encoded by
   hand and tested against a copy of their program. That is not the shortest path in
   seven days.

What we give up, said openly:
- The pm-AMM bounty. It is a 1,000 USD investment, judged mostly on traction: users,
  volume and fees on the pm-AMM itself. A devnet add-on built in a day could not show
  that, so we do not try. Possible later: a pm-AMM Bet Vault whose resolver is an address
  of our program, resolved from the same launchpad fields.
- Pricing over time. In a pool, a late bettor knows more than an early one and gets the
  same share per SOL. An AMM prices each trade at its moment. We answer this with an early
  close of betting (2.8). That limits the problem. It does not remove it.
- A built-in other side. An AMM's liquidity provider always takes the other side of a
  bet. A pool has nobody: if only fans bet YES, there is no market (section 6).

### 2.3 Constants

All are fixed in the binary. There is no instruction that changes any of them. The limit
was changed once, on 8 December 2026, by replacing the program; tokens created before the
change kept their limit (2.15).

| Name | Value | Meaning |
|---|---|---|
| `LAUNCHPAD_ID` | `9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49` (default build), `4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG` (devnet build) | the only program whose accounts are read |
| `LAUNCHPAD_CONFIG` | `2abTYDBvj8ZULr6FebKnTJxTqjYSdGp7TUry2gtVez2U` (default build), `FhpZ9MAe49xe2y3Y4KAaAqrBqo9DmAULtrUnritPuZkr` (devnet build) | the launchpad's settings account: the address derived under `LAUNCHPAD_ID` from the seed `"config"` |
| `OUTCOME_SECONDS` | 604,800 (7 days) | the limit of a token created at or after `OLD_LIMIT_BEFORE`: YES needs a sell-out less than this long after creation |
| `OLD_OUTCOME_SECONDS` | 86,400 (24 hours) | the limit of a token created before `OLD_LIMIT_BEFORE` |
| `OLD_LIMIT_BEFORE` | 1,796,749,200 (8 December 2026, 17:00:00 UTC) | the moment of the change: it compares with the token's `created_at` |
| `BETTING_SECONDS` | 21,600 | bets are taken for this long after creation |
| `SETTLE_GRACE_SECONDS` | 60 | wait after the deadline before a NO can be recorded |
| `MIN_TOKENS_LEFT` | 396,550,000,000,000 base units (396.55 million tokens, half of the curve) | bets are taken only while at least this much of the curve is unsold |
| `SIDE_CAP` | 1,000,000,000 lamports (1 SOL) | the most all bets on one side of one market add up to |
| `WALLET_SIDE_CAP` | 250,000,000 lamports (0.25 SOL) | the most one wallet stakes on one side of one market |
| `MIN_BET` | 10,000,000 lamports (0.01 SOL) | smallest bet |
| `MARKET_RESERVE` | 1,670,400 lamports | what a market account keeps for itself: the rent of 112 bytes at the highest rent price (6,960 lamports per byte) |

The limit and the deadline, used everywhere below (in the program: `outcome_seconds` in
`state.rs`, and `settle` in `lib.rs`):

```
limit(created_at) = 86,400    if created_at < 1,796,749,200
                    604,800   otherwise
deadline          = created_at + limit(created_at)
```

`created_at` is the token's creation time as the launchpad wrote it. The launchpad never
changes it, so a token's limit is the same for its whole life.

### 2.4 Accounts

There are two kinds of account and nothing else: no settings account, no fee account, no
separate vault. Encoding is Anchor's: borsh, little-endian, no padding. Offsets count from
the start of the account.

`Market`: one per token. Address: derived under this program from the seeds `"market"`,
mint. Owner: this program. 112 bytes. It holds the state of the market and all SOL staked
in it.

| Offset | Field | Type | Meaning |
|---|---|---|---|
| 0 | discriminator | 8 bytes | `sha256("account:Market")[..8]` = `db be d5 37 00 e3 c6 9a` |
| 8 | `mint` | pubkey | the token |
| 40 | `created_at` | i64 | the token's creation time, copied from the launchpad when the market is created |
| 48 | `yes_pool` | u64 | lamports staked on YES |
| 56 | `no_pool` | u64 | lamports staked on NO |
| 64 | `paid_out` | u64 | lamports paid out by `claim` so far |
| 72 | `settled_at` | i64 | when the market left the open state; 0 before |
| 80 | `state` | u8 | 0 open; 1 YES won; 2 NO won; 3 cancelled, one side had no bets; 4 cancelled, launchpad halted |
| 81 | `bump` | u8 | the canonical bump |
| 82 | `half_sold_seen` | u8 | 0, or 1 once the curve has been seen with less than half unsold. Never goes back to 0 |
| 83 | `halt_seen` | u8 | 0, or 1 once a halt of the launchpad has been seen. Never goes back to 0 |
| 84 | `reserved` | 28 bytes | zero |

`Position`: one per bettor per market. Address: derived under this program from the seeds
`"position"`, market address, bettor. Owner: this program. 89 bytes. It exists from the
bettor's first bet until the bettor's `claim` closes it.

| Offset | Field | Type | Meaning |
|---|---|---|---|
| 0 | discriminator | 8 bytes | `sha256("account:Position")[..8]` = `aa bc 8f e4 7a 40 f7 d0` |
| 8 | `market` | pubkey | the market |
| 40 | `owner` | pubkey | the bettor; the only address `claim` pays, and the only one that can send it |
| 72 | `yes_amount` | u64 | lamports this bettor staked on YES |
| 80 | `no_amount` | u64 | lamports this bettor staked on NO |
| 88 | `bump` | u8 | the canonical bump |

A bettor may hold both sides. A market account is never closed: it stays as the public
record of the result. No listing step exists: a market's address follows from the mint,
and the account appears with the first bet.

Lamports. A market account is created with the larger of today's rent-exempt minimum for
112 bytes and `MARKET_RESERVE`. The first bettor pays this (about 0.0017 SOL) and it is
never returned. Stakes are added on top. All accounting uses the stored numbers
(`yes_pool`, `no_pool`, `paid_out`), never the lamport balance. A position costs its
bettor the rent of 89 bytes at the price of that day, which is 217 x the price per byte:
about 0.0011 SOL at 5,080 lamports per byte (mainnet on 1 December 2026), about 0.00056
SOL at 2,575 (devnet on that day). It comes back when the position is closed.

SOL that strangers send, exactly:
- To a market's address before the market exists: it lowers what the creation costs the
  first bettor, to nothing if it reaches the amount above. It stays in the market account
  for ever.
- To a market account that exists: it changes no payout and stays there for ever.
- To a position's address before the position exists, while a bet can still create it:
  it lowers what the position's creation costs its bettor, and goes to him with the rent
  when the position is closed.
- To a position that exists: it goes to the position's owner with the rent when the
  position is closed.
- To an address that can no longer become an account: it is locked for good. These are
  the market address of a token that got no bet in its 6 hours, a position address of a
  market that is no longer open for a wallet that has no position there, and a position's
  address after `claim` has closed it. Only this program could sign for such an address,
  and it never will, because every bet there is refused. Only the sender loses. A client
  must send SOL to a position's address only when the position exists.

If the network's rent price changes while a market lives. The following comes from how
Solana and Anchor treat accounts. None of it puts a stake at risk:
- `MARKET_RESERVE` covers a rent price up to 6,960 lamports per byte. If the price rises
  above that after a market was created, the network itself refuses the `claim` that
  would leave the market account below the new minimum (transaction error
  `InsufficientFundsForRent`, naming the market; earlier claims and claims of 0 still
  work). Anybody can send the missing lamports to the market's address, and then that
  claim pays in full. The missing amount is at most 240 x (new price - 6,960) lamports,
  less the dust and the gifts the market already holds: 129,600 lamports (0.00013 SOL) at
  7,500 lamports per byte, 729,600 (0.00073 SOL) at 10,000. Whoever builds the top-up
  computes it as the rent of 112 bytes at today's price minus what the market would hold
  after the claim. A market created at the higher price holds the higher minimum from
  the start.
- Above 6,960 lamports per byte, a `bet` on a settled market whose winners have claimed
  is refused with Anchor's error 2005 on the account `market`, not with `MarketNotOpen`,
  also for a wallet that never bet there. The bet would be refused in any case.
- A position holds the rent of the day it was created. If the price rises afterwards, a
  further `bet` from that wallet on that market is refused (Anchor's error 2005 on the
  account `position`, also when the market is already settled) until somebody has sent
  the missing lamports (217 x the rise of the price) to the position's address; they
  return to the owner with the rest when the position is closed. A client reads the
  market's state before it acts on 2005, and never tops up a position of a market that
  is not open.
- A losing position is paid only its own rent. If the owner's wallet holds 0 lamports
  and the price has risen to more than about 1.7 times the price of the day of the bet
  (from 8,613 lamports per byte for a position made at 5,080), the network refuses that
  `claim`, because it would leave the wallet below a wallet's own minimum (128 x today's
  price): `InsufficientFundsForRent`, naming the owner, not the market. Anybody can send
  the owner's wallet that minimum, and then the claim pays in full. The error's
  `account_index` says which account needs the lamports.
- New bettors on an open market, `observe`, `settle`, winners' claims and returned stakes
  are not affected, apart from the first point.
- If the price falls, nothing needs doing. Bets and claims work as before; a position
  keeps the lamports of the day it was created and returns all of them when it is
  closed; nothing is stranded.
- A top-up is sent whole, in one transfer. Whether the network accepts a transfer that
  leaves an account still below its minimum depends on a network rule (SIMD-0392). It
  is active in the sandbox and, by the sandbox's own list, on mainnet. Devnet was not
  checked: on 1 December nothing had been sent to any cluster, and the run of 7 December
  had no top-up in it.

### 2.5 Reading the launchpad

One module (`launchpad.rs`) contains everything in this section. No other code in the
program touches a launchpad account. The program never writes to the launchpad and never
calls it.

The token's `BondingCurve` account is accepted as genuine for a mint only if all hold:

1. its owner is `LAUNCHPAD_ID`;
2. its data is exactly 220 bytes long;
3. its first 8 bytes are `17 b7 f8 37 60 d8 ac 60` (`sha256("account:BondingCurve")[..8]`);
4. bytes 8..40 are the mint;
5. its address is the one derived under `LAUNCHPAD_ID` from the seeds `"bonding_curve"`,
   mint, and the bump stored in the account at offset 146 (one `create_program_address`
   call; the launchpad stores the canonical bump).

Any failure gives `InvalidCurve`. Why this is enough: only the launchpad can write to an
account it owns. It creates a `BondingCurve` only in `create_token`, at exactly that
address, for a mint that did not exist before. It has no instruction that closes, moves or
resets one.

Fields read from it, and nothing else:

| Offset | Field | Type | Used for |
|---|---|---|---|
| 80 | `real_token_reserves` | u64 | curve tokens still unsold: the "half sold" rule |
| 122 | `created_at` | i64 | start of the limit and of the 6 hours; it also chooses the limit (2.3) |
| 130 | `completed_at` | i64 | time of the first sell-out; 0 until then; written once and never reset |

Not read on purpose: `complete` (offset 88) goes back to false if a curve re-opens seven
days after it sold out (the launchpad's own re-open rule, not the market's limit).
`migrated` and `migrated_at` depend on Raydium and on somebody
sending `migrate`; "moved to Raydium before the deadline" would be a different question, and
one that outsiders could delay.

The launchpad's `Config` account is accepted only if its address is `LAUNCHPAD_CONFIG`,
its owner is `LAUNCHPAD_ID`, its data is exactly 277 bytes long and its first 8 bytes are
`9b 0c aa e0 1e fa cc 82` (`sha256("account:Config")[..8]`). Any failure gives
`InvalidConfig`. Fields read, and nothing else: `paused_at` (i64, offset 149) and
`graduation_hold_until` (i64, offset 229).

Halt evidence. For a token created at `created_at`, the settings show a halt if

```
   paused_at >= created_at               the latest pause began after the token was created
or graduation_hold_until > created_at    a graduation hold ends after the token was created
```

Why two comparisons are enough. The launchpad creates no token while it is paused, so
every pause that touches a token's life begins at or after its creation, and `paused_at`
only ever moves forward. A hold stops the one purchase that sells a curve out, and
`graduation_hold_until` is its end. We do not work out when a halt began or ended:
`Config` keeps only the latest pause and the latest hold, and one more signature would
move those times. The test misses a hold that the admin released (the field is then 0)
before anybody showed it to this program (2.11). It counts too much a halt that begins
after a token's deadline and before its market is settled (2.9).

One more consequence of the second comparison. A token created while a graduation hold
is running (even in its last second) shows a halt for its whole life, also after the hold
has run out by itself, unless the admin releases the hold: no bet is ever taken on it and
it never gets a market. One signature holds for three days; the guardian can renew it as
often as it likes. A release by the admin ends one hold, and the guardian can raise the
next one at once; only removing the guardian ends its holds for good. A token created in
the very second the hold ends, or later, is not affected.

### 2.6 Instructions

There are four. None needs a special signer. Instruction data is the 8-byte Anchor
discriminator (`sha256("global:<name>")[..8]`) followed by the arguments in borsh. `w` =
writable, `s` = signer. The program is built without Anchor's IDL instructions, so these
four are the only ones that exist. Bytes after the arguments are accepted and ignored by
the program: they cannot change the side, the amount or an account. `checkBetTransaction`
(4.1) refuses them. Time is the cluster clock (`Clock.unix_timestamp`). All arithmetic
is checked. Below, `deadline` = `created_at` + limit(`created_at`): 604,800 seconds, or
86,400 for a token created before `OLD_LIMIT_BEFORE` (2.3).

| Instruction | Discriminator | Arguments | Accounts, in order |
|---|---|---|---|
| `bet` | `5e cb a6 7e 14 f3 a9 52` | `side: u8`, `amount: u64` | bettor (w,s), mint, bonding_curve, launchpad config, market (w), position (w), System program |
| `observe` | `cc 4e b2 73 c2 93 41 4a` | - | market (w), bonding_curve, launchpad config |
| `settle` | `af 2a b9 57 90 83 66 d4` | - | market (w), bonding_curve, launchpad config |
| `claim` | `3e c6 d6 c1 d5 9f 6c d2` | - | market (w), position (w), owner (w,s) |

In `observe` and `settle` the curve must be genuine for the market's `mint` (else
`InvalidCurve`), its `created_at` must equal the market's (else `InvariantViolated`), and
the config must be genuine (else `InvalidConfig`). They are checked in this order, after
the check that the market is open. The launchpad never changes a curve's `created_at`, so
the second check cannot fail with a genuine curve.

Order of checks. Anchor's own account checks come first in every instruction: addresses
(2006), ownership and kind of the market and position accounts (3007, 3002, 3012),
signatures (3010), writability (2000), and in `bet` the creation of missing accounts and
the rent check of existing ones (2005, see 2.4). Then the program's checks run in the
order in which this section lists them, and the first one that fails gives the error. A
transaction that is refused changes nothing, whichever check refused it.

Because `bet` creates missing accounts inside Anchor's checks, two refusals of `bet` come
before every row of its table and do not carry the code one might expect:
- a bettor who cannot pay for a market or a position that must be created gets the
  System program's custom error 1 from that creation, even with `side` 0;
- when `bet` must create the market or the position, a bettor passed read-only, or an
  account that is being created passed read-only, is refused by the runtime with
  `PrivilegeEscalation`, which has no custom code, instead of Anchor's 2000. (An account
  that already exists and is passed read-only gets 2000.) Only a hand-built transaction
  can do this.

#### `bet(side, amount)` - anyone

`side` is 1 for YES, 2 for NO. `amount` is in lamports. The bettor is the only signer and
pays for everything. The `mint` account is not read; only its address is used.

Refused unless all of these hold:

| Check | Error |
|---|---|
| `side` is 1 or 2 | `InvalidSide` |
| `amount` >= `MIN_BET` | `BetTooSmall` |
| `bonding_curve` is genuine for `mint` (2.5) | `InvalidCurve` |
| the config account is genuine (2.5) | `InvalidConfig` |
| `market` and `position` are the addresses of 2.4 for this mint and this bettor | Anchor's seed error (2006) |
| the market, if it already exists, is open (`state` = 0) | `MarketNotOpen` |
| the market, if it already exists, has the curve's `created_at` (cannot fail with a genuine curve) | `InvariantViolated` |
| the curve has never sold out: `completed_at` = 0 | `BettingClosedSoldOut` |
| `now` < `created_at` + `BETTING_SECONDS` | `BettingClosedTime` |
| `real_token_reserves` >= `MIN_TOKENS_LEFT`, and `half_sold_seen` is 0 | `BettingClosedProgress` |
| the settings show no halt (2.5), and `halt_seen` is 0 | `BettingClosedHalted` |
| the pool of that side plus `amount` <= `SIDE_CAP` | `PoolFull` |
| this bettor's stake on that side plus `amount` <= `WALLET_SIDE_CAP` | `WalletCapReached` |

Notes on the table. The address row is checked by Anchor before all the others (see
"Order of checks" above). Some states break more than one row at once, and then the
earlier row gives the error: a bet on a settled market gets `MarketNotOpen` whatever else
has closed its betting (one exception, after a rise of the rent price, is in the list
below), and a bet on a sold-out curve gets `BettingClosedSoldOut`
although its curve also has less than half unsold. A sum that does not fit in 64 bits is
above the cap like any other (`PoolFull`, or `WalletCapReached`), not an `Overflow`.

Refusals of a `bet` that do not come from this table:
- A bettor who cannot pay the stake and the costs of 2.4: the System program's custom
  error 1 ("insufficient lamports"). It comes from the creation of the market or the
  position when one must be created (before every row of the table), and otherwise from
  the transfers after the table: the top-up of a new market to `MARKET_RESERVE`, then
  the stake.
- A bettor who can pay, but whose wallet would be left with dust: more than 0 and less
  than a wallet's rent-exempt minimum, which is 128 x the rent price (650,240 lamports at
  5,080 per byte, 329,600 at 2,575, 890,880 at 6,960). The network refuses the whole
  transaction with the transaction error `InsufficientFundsForRent` (account index 0, the
  bettor). It has no custom code. Nothing changes and the network fee is lost. A bet
  that leaves exactly 0, or at least the minimum, is accepted.
- After a rise of the rent price, Anchor's error 2005 (2.4): on `position`, from a wallet
  whose position is no longer rent-exempt, until it is topped up; and above 6,960
  lamports per byte on `market`, for any bet on a settled market whose winners have
  claimed. Both come before every row of the table, so such a bet on a settled market
  gets 2005 and not `MarketNotOpen`.
- A market or position that must be created and is passed read-only: the runtime's
  `PrivilegeEscalation` (see "Order of checks").

Effects:
1. If the market account does not exist, it is created (112 bytes, paid by the bettor) and
   filled in: `mint`, `created_at` from the curve, pools 0, `state` 0, marks 0, `bump`.
   Its lamports are topped up to `MARKET_RESERVE` if they are below it.
2. If the position account does not exist, it is created (89 bytes, paid by the bettor)
   with `market`, `owner` = bettor, `bump`.
3. A System transfer moves `amount` from the bettor to the market account.
4. The pool of that side and the position's amount of that side grow by `amount`.
5. Check afterwards: market lamports >= `MARKET_RESERVE` + `yes_pool` + `no_pool`. Else
   `InvariantViolated`.
6. Emits `BetPlaced`.

A refused bet changes nothing and creates nothing. A bet is never partly filled: if it
does not fit under a cap it is refused, and the page offers the room that is left.

For the programmers: "create if missing" is Anchor's `init_if_needed`. An account is
fresh if its `mint` (market) or its `owner` (position) is all zero. A market is never
closed, so it cannot be created twice. A position is closed only by `claim`, which needs a
settled market, and `bet` needs an open one, so a closed position cannot be created again.

#### `observe()` - anyone

It shows the program the launchpad as it is right now, and the program writes down what
must not be forgotten. Both marks are one-way.

Checks: the market is open (else `MarketNotOpen`), plus the account checks above.

Effects:
- `half_sold_seen` becomes 1 if `real_token_reserves` < `MIN_TOKENS_LEFT`.
- `halt_seen` becomes 1 if `completed_at` = 0 and the settings show a halt (2.5).
- If neither mark changes, the instruction is refused with `NothingToMark`. Otherwise it
  emits `MarketMarked`.

Each mark closes betting on that market for good. Why they exist: the facts they record
can disappear again. Holders can sell back until more than half of the curve is unsold,
and the launchpad's admin can release a hold. A refused bet cannot write anything down,
so a separate instruction does.

#### `settle()` - anyone

Checks: the market is open (else `MarketNotOpen`), plus the account checks above.

With `betting_over` = (`now` >= `created_at` + 21,600, or `completed_at` is not 0, or
`half_sold_seen` = 1, or `halt_seen` = 1) and `one_sided` = (`yes_pool` = 0 or
`no_pool` = 0), the first line that applies decides:

| # | Condition | Result |
|---|---|---|
| 1 | `one_sided` and `betting_over` | `state` = 3, cancelled: one side had no bets |
| 2 | `completed_at` is not 0 and `completed_at` < `deadline` | `state` = 1, YES won |
| 3 | `now` >= `deadline` + 60, and `halt_seen` = 1 or the settings show a halt (2.5) | `state` = 4, cancelled: launchpad halted |
| 4 | `now` >= `deadline` + 60 | `state` = 2, NO won |
| 5 | otherwise | refused with `TooEarly` |

Effects: `state` as above, `settled_at` = `now`. Emits `MarketSettled`. No SOL moves.

Line 1 returns the stakes of a market with bets on one side only as soon as no more bets
can come. They do not wait for the deadline. It applies only while one pool is exactly 0: a
single bet of 0.01 SOL on the other side takes the market out of line 1 for good (2.8).
A halt never cancels a YES: line 2 comes first.

`betting_over` reads the two marks as they are stored, not the curve's unsold tokens and
not the settings: a one-sided market whose curve has passed half, or whose launchpad is
halted, is still `TooEarly` until somebody has sent `observe` (or the curve has sold out,
or the 6 hours are over). Line 3 is different: it reads the settings directly as well.

#### `claim()` - the position's owner

Checks: `owner` signed (else Anchor's 3010). `position` is the address of 2.4 for this
market and this `owner` (else Anchor's 2006), and its stored `market` and `owner` match.
That second check (Anchor's 2001) is a second lock: the address already fixes both, so a
wrong owner or a position of another market is always refused with 2006 and 2001 is never
seen. The market is not open (else `NotSettled`).

Amount, in lamports:

| Market state | Amount |
|---|---|
| 1, YES won | `yes_amount` + floor(`yes_amount` x `no_pool` / `yes_pool`) |
| 2, NO won | `no_amount` + floor(`no_amount` x `yes_pool` / `no_pool`) |
| 3 or 4, cancelled | `yes_amount` + `no_amount` |

Effects:
1. `paid_out` grows by the amount and must not exceed `yes_pool` + `no_pool` (else
   `InvariantViolated`).
2. The amount moves from the market account to `owner`.
3. Check afterwards: market lamports >= `MARKET_RESERVE` + `yes_pool` + `no_pool` -
   `paid_out` (else `InvariantViolated`).
4. The position account is closed. Its rent goes to `owner`.
5. Emits `Claimed`.

A losing position is paid 0 and still gets its rent back. A second claim fails because the
position no longer exists (Anchor's error 3012; 3007 if somebody has sent SOL to the
closed position's address in the meantime, which then is a plain System account, and
that SOL is lost to its sender: 2.4). Two claims of the same position in one transaction
fail as a whole and pay nothing; claims of different owners in one transaction are all
paid. Money that nobody claims waits in the market account for ever. No instruction can
send it anywhere else. After a rise of the rent price two claims can wait for a top-up
that anybody can send: the last paying claim of a market, and a losing claim into an
empty wallet (2.4).

The arithmetic (`payout.rs`) refuses numbers this program never stores instead of paying
on them: a stake larger than its pool gives `InvariantViolated`, a result that does not
fit in 64 bits gives `Overflow`.

Why only the owner can claim. A position is the bettor's receipt on the page: stake,
side, result. If anybody could claim for anybody, a stranger's transaction would make the
bet vanish from the page the moment the market settles, with the money already paid. The
price of this choice: nobody is paid automatically. Each bettor presses "Claim" once.

### 2.7 The money

- Bets are in SOL. Stakes sit in the market account, which only this program can debit.
- Winners get their stake back, plus the losing pool shared in proportion to their
  stakes. Example: YES pool 0.6 SOL, NO pool 0.4 SOL, YES wins. A bettor with 0.15 SOL on
  YES gets 0.15 + 0.15 x 0.4 / 0.6 = 0.25 SOL. NO bettors get nothing.
- Shares are rounded down to whole lamports. The remainder is less than one lamport per
  winner. It stays in the market account for ever.
- The final shares are fixed only when betting closes. A bet placed early is paid from
  the pools as they stand at the end, not as they stood when it was placed. The page
  shows the current numbers and says that they can change.
- One side empty: nobody could win anything, so the market is cancelled and every stake
  is returned in full. This is bookkeeping, not a protection. It happens only if NOBODY
  has bet on the other side when betting closes. One bet of 0.01 SOL on the empty side
  makes the market a full bet, and that bet can come in the last second (2.8).
- Fees: none. Nobody earns from a market except its winners. Dum.fun earns what it earned
  before: the launchpad's own trading fee. A market fee would need a new program version,
  because there is no setting to change.
- Extra cost for a bettor: the network fee; the rent of the position, returned at claim
  (about 0.0011 SOL at mainnet's rent price of 1 December 2026, about 0.00056 SOL at
  devnet's, which is about half); and for the first bettor of a market about 0.0017 SOL
  for the market account, not returned. The page reads the rent price from the chain
  and shows these costs before the wallet signs.
- The wallet cap of 0.25 SOL per side means a side needs at least four wallets to fill,
  so one click cannot take a whole side. It is a courtesy limit, not protection: one
  person can use several wallets. Everything in 2.10 assumes exactly that.

### 2.8 When betting closes

A bet is taken only if all four hold at the moment it lands:

1. Less than 6 hours have passed since the token was created.
2. The curve has never sold out.
3. At least half of the curve's tokens (396.55 million) are unsold now, and the market
   has never been marked `half_sold_seen`.
4. The launchpad's settings show no halt for this token, and the market has never been
   marked `halt_seen`.

Why so early. In a pool everybody on a side gets the same share per SOL, whenever they
bet. Somebody who bets late knows more: a dead chart after 20 hours, or a curve that is
90% sold. Late bets would take money from early ones at almost no risk, and then nobody
would bet early. So the book closes while the result is still open.

One case escapes this. A single purchase that starts while at least half of the curve is
unsold and buys all of it (about 68 SOL or more) closes betting and decides the result
in one transaction. Whoever sees that transaction before it lands, or orders the block
it lands in, can place YES bets in front of it that cannot lose. The NO side loses what
it would have lost anyway. The earlier YES bettors must share the NO pool with the
newcomers: in the test a 0.25 SOL YES stake against a full NO side is paid 0.5 SOL
instead of 1.25 SOL when three more bets of 0.25 SOL get in front.

What this means for a market with bets on one side only. Its stakes are returned only if
NOBODY bets on the other side before betting closes. That is no protection:
- The 6-hour close is known to the second. A bet of 0.01 SOL on the empty side can land
  in the last second, `created_at` + 21,599. From the next second every bet is refused,
  also the answer of the side that was alone.
- The book can also be closed on purpose at any moment. In one transaction a bettor bets
  0.01 SOL on the empty side, buys just past half, sends `observe` and sells everything
  back. Measured from a fresh curve, the purchase and the sale cost him 0.354 SOL at a
  launchpad fee of 1%, 0.711 SOL at 2% and one lamport at 0%.
- Either way a YES side of 1 SOL that stood alone is now a bet at 100 to 1 against it. If
  the curve does not sell out, the 0.01 SOL takes the whole 1 SOL: measured, the late
  bettor ends 0.99999 SOL richer, or 0.646 SOL (fee 1%) and 0.289 SOL (fee 2%) richer
  after closing the book on purpose. If the curve does sell out, he loses his 0.01 SOL.
- An honest bet of 0.01 SOL on the empty side placed early costs the alone side exactly
  the same. What the timing takes away is the chance to react, for example with a bet
  on the other side of one's own.
Expect bots to do this to most one-sided markets: it pays whenever fewer than about 99
launches in 100 sell out.

Why rule 4. Once a halt has been seen, a market can only end YES or cancelled (2.9). A
YES bet placed after that could win and could not lose.

Rules 1 and 2 are final once they close. Rules 3 and 4 are final once the mark is set.
Before the mark, rule 3 reads the curve at the moment of the bet, and a large holder can
arrange that moment: sell down to half, bet, buy back. That costs him the launchpad's fee
twice on everything he moves (2.10). The crank sends `observe` within 30 seconds of a
curve passing half, and anybody else can send it too. From then on no sale re-opens the
book. Until then a sale that brings the curve back above half re-opens it. A bet that
creates a market by such a detour gains nothing: nobody can bet against it, and a market
with no bet at all on the other side is cancelled.

Why not forbid other instructions next to a `bet`. It would not close the gap: on mainnet
the same steps fit in a bundle of separate transactions. And wallets add instructions of
their own to what they sign, so such a rule could break honest bets.

### 2.9 The settlement rule

- YES: `completed_at` is not 0 and `completed_at` < `deadline` (2.3). The launchpad
  writes `completed_at` in the purchase that first sells the curve out, and only if it is
  still 0. Nothing ever resets it. So YES can be settled in the same transaction as that
  purchase, a week later, or after the token has moved to Raydium, with the same result.
- NO: the YES test fails, the clock is at least 60 seconds past the deadline, and no halt
  has been seen. If the curve sells out later, `completed_at` will be a time after the
  deadline, so a NO can never turn out wrong afterwards. A sell-out exactly at
  the deadline is NO.
- The 60 seconds are a margin and nothing more: a NO is recorded only when the clock is
  clearly past the deadline. As far as we know the cluster clock never runs backwards,
  so a later sell-out could not be stamped before the deadline even without them. They
  cost users one minute.
- A cluster outage is not a halt in this sense. If the cluster stands still across a
  token's deadline, no purchase can land in that time, the clock jumps forward, and the
  market ends NO like any market without a sell-out. The program cannot tell an outage
  from a curve nobody bought (section 6).
- Cancelled, launchpad halted: the market would end NO, and either its `halt_seen` mark
  is set or the settings show a halt at the moment of `settle`. A pause stops every
  purchase and a hold stops the one purchase that sells a curve out. Both make YES
  impossible while the limit keeps running, and both are in the hands of Dum.fun's own
  keys. So a NO only counts if no halt was seen. A YES counts whatever happened. With a
  7-day limit there is more time for such a halt, so refunds are more likely than they
  were with 24 hours (2.15).
- One consequence, accepted: a halt that begins after a token's deadline but before
  somebody has sent `settle` also cancels that market, although the NO was fairly won.
  The crank settles 60 seconds after the deadline, and any NO bettor can do the same.
- Before a sell-out, and until 60 seconds after the deadline, `settle` is refused
  (`TooEarly`), except for a one-sided market after betting has closed.
- It does not matter who settles. Once the facts are in, every caller gets the same result.

### 2.10 The cap, and what it costs to force a YES

The weak point of every "will it graduate" market: a bettor with enough SOL can make the
answer YES by buying the rest of the curve. This cannot be forbidden. It can be made a
bad deal.

The plain way to force a YES and get out at once: buy every token left on the curve and
send `migrate` (anyone can) in one transaction, then sell the tokens just bought into the
new Raydium pool. The sale cannot be in the same transaction, or in the same second:
`migrate` opens the pool for swaps one second later, for everybody. The buyer pays the
curve's price on the way up and gets the pool's price on the way down, which is lower.

With R = tokens left on the curve and S = SOL already in the curve (`real_sol_reserves`):

```
cost      = ceil( R x (S + 30 SOL) / 279.9M tokens )        the launchpad's formula for the last purchase
back      = floor( (S + cost) x R / (206.9M tokens + R) )   R tokens sold into a pool of (S + cost) SOL and 206.9M tokens
exit_loss = cost - back                                     the buyer's loss if he sells everything at once
```

`exit_loss` assumes that every fee is zero and that nobody else buys in the pool. Real
fees add to it: today the launchpad takes 1% of the purchase, 0.25 SOL of the raise does
not reach the pool, and Raydium takes 0.25% of the sale. It is the loss on an immediate
exit, not a lower bound on anything: a buyer who keeps the tokens, or who meets real
buyers in the pool, loses less or even gains.

| Tokens left on the curve | Curve sold | Buyer pays today | Gets back from the pool | Loss today | Loss if every fee were zero |
|---|---|---|---|---|---|
| 793.1M (new token) | 0% | 85.864 SOL | 67.185 SOL | 18.679 SOL | 17.588 SOL |
| 396.55M (half) | 50% | 68.100 | 55.648 | 12.452 | 11.558 |
| 200M | 74.8% | 48.413 | 41.606 | 6.807 | 6.147 |
| 100M | 87.4% | 30.578 | 27.570 | 3.008 | 2.574 |
| 84M | 89.4% | 26.815 | 24.430 | 2.385 | 2.001 |
| 20M | 97.5% | 7.747 | 7.454 | 0.293 | 0.177 |

(Computed with the launchpad's integer formulas for a curve that reached each point by
purchases only. "Today" = 1% launchpad fee, 0.25 SOL migration fee, Raydium fee tier 0.)

What a forced YES is worth. A new YES bet can win at most the NO pool: 1 SOL. Somebody
who already holds the whole YES side (four wallets) turns a loss of 1 SOL into a win of
1 SOL: 2 SOL.

The numbers chosen, and what they give:

1. Betting is open only while at least half of the curve is unsold. There, a buyer who
   does not hold the token already loses at least 11.558 SOL on forcing a YES and getting
   out (12.452 SOL with today's fees), to win at most 1 SOL.
2. After betting has closed, forcing stays dearer than the 2 SOL it can be worth until
   fewer than 84 million tokens are left, that is until the curve is 89% sold. In that
   last stretch it can pay for somebody who holds most of the YES side to push the curve
   over the line. By then the curve already holds 58 of its 85 SOL.
3. The most a single market can hold, and so the most a bug in this new program can put
   at risk per market, is 2 SOL.

Large holders, for example a creator who bought 380 million tokens in the launch
transaction (about 16.5 SOL). Before `half_sold_seen` is set they can step around rule 3
of 2.8. What that costs them, recomputed with the launchpad's formulas:

| Tokens left on the curve | Late bet alone, launchpad fee 1% / 0% | Late bet, then forcing the rest: today / every fee zero |
|---|---|---|
| 300M (62% sold) | 0.16 / 0 SOL | 10.15 / 9.19 SOL |
| 200M (75% sold) | 0.39 / 0 | 7.20 / 6.15 |
| 100M (87% sold) | 0.75 / 0 | 3.76 / 2.57 |
| 50M (94% sold) | 1.00 / 0 | 2.15 / 0.89 |
| 20M (97.5% sold) | 1.20 / 0 | 1.49 / 0.18 |
| almost none | 1.35 / 0 | - |

A late bet alone is not a sure win. It is a bet placed with knowledge the earlier bettors
did not have, which is what rule 3 is there to stop, and at a 1% fee it costs 0.16 to
1.35 SOL for a chance at up to 1 SOL. Making the win sure (last column) costs more than
that 1 SOL at today's fees, and less near the end of the curve if fees were zero. The fee
is the launchpad admin's setting (0 to 2%), so we do not lean on it. The answer is the
mark: once `half_sold_seen` is set, the detour is closed whatever the fee. What remains
is the time between a curve passing half and the next `observe`: 30 seconds while the
crank runs, longer if it is down and no bettor sends it.

Why one fixed cap and not one that follows the table: anyone can check one number and one
threshold in a minute. A cap that shrinks as the curve fills, and so allows bigger
markets on young tokens, is a possible later version.

Limits of this protection, said openly:
- It removes the free win. It does not stop a buyer who wants the tokens anyway. A NO bet
  is always also a bet that no such buyer turns up.
- The first table assumes the token moves to Raydium after selling out. If nobody sends
  `migrate` within seven days of the sell-out (Raydium unusable, or no crank migrating
  and no holder sending it), a buyer can sell back to the re-opened curve and loses only
  the launchpad's fee twice: about 1.36 SOL from the half-way point at 1%, nothing at a
  fee of zero. That is less than the 2 SOL a forced YES can be worth to whoever holds
  the YES side. He must lock about 68 SOL for a week and be the first holder to sell
  when the curve re-opens. `migrate` is open to anybody, costs its sender only the
  network fee, and the forcer cannot block it (only a pause of the launchpad stops it).
  The crank sends it for every sold-out curve that has not moved yet (4.5).
- A graduation hold helps against forcing only if it comes first. A hold raised before a
  forcing purchase stops that purchase, and the market is then cancelled if it would end
  NO (2.9). A hold raised after a sell-out does not undo the YES, and a hold never stops
  sales: a forcer who was faster than the hold keeps his YES and can still sell back to
  the re-opened curve seven days later. On mainnet the launchpad's watcher is to raise a
  hold when Raydium breaks (the launchpad is not on mainnet yet). No watcher runs on
  devnet.
- On devnet SOL is free, so none of the costs in this section protects anything there.

### 2.11 Who can do what

| Actor | Can do | Cannot do |
|---|---|---|
| Anyone | bet while betting is open; send `observe` and `settle` when their conditions hold; claim his own position | anything else |
| Admin of this program | there is none: no admin account, no setting, no fee, no pause, no instruction that needs a special signer | - |
| The crank (a script, 4.5) | send `observe`, `settle` and the launchpad's `migrate`, like anyone; its wallet holds a little SOL for network fees | decide a result, move a stake, claim for anybody |
| The demo launcher (a script of the team, 4.5; devnet only) | launch demo tokens, bet 0.05 SOL on each side of their markets and claim its own positions, like anyone. It can make a demo market end YES by buying the curve out. It buys out only tokens it launched itself and in whose market no other wallet has a position; it reads the market's positions from the chain just before the purchase and refuses otherwise. The page labels demo tokens | move a stake; claim for anybody; by its own rule, decide a market in which somebody else has bet. That rule is the script's, not the program's: the program lets anybody with about 86 SOL buy a curve out. A bet that lands in the seconds between the script's reading and its purchase is not seen by it |
| Dum.fun's launchpad admin and guardian (mainnet: a multisig and a watcher's key; devnet: one key on the team's PC) | pause the launchpad or hold graduations, as the launchpad's design allows. While the settings show it, no bet is taken, and a market that would end NO is cancelled. The guardian alone can renew a hold again and again, three days per signature, until the admin removes the guardian (a release ends one hold, and the guardian can raise the next); while it lasts no new token gets a market. The admin also sets the launchpad's trading fee (0 to 2%), with effect at once | take a stake; make YES win, other than by buying a curve out like anybody; decide a NO by a signature alone: it also takes that nobody has shown the halt to this program. What they can do towards a NO is in the notes below |
| Whoever can replace the launchpad program (its upgrade authority) | in the end, decide every market, because the launchpad's accounts are the source of the result | - (this trust remains; on mainnet that authority is to be a multisig) |
| Whoever can replace this program (its upgrade authority) | replace it, and so take every stake in every market or decide any result. On devnet this is the hackathon wallet that deployed it, which can upgrade both programs. It kept that power so that bugs could be fixed during the hackathon. On 8 December 2026 it used exactly that power, for a rule change and not a bug fix: it replaced this program to change the time limit (2.15) | - (before mainnet: an outside review, then this authority is removed or moved to a multisig) |

Three honest notes on the launchpad's keys:
- Cancelling. A key holder who has bet can cancel a market he is about to lose, by
  raising a hold. That wins no money, it only avoids a loss, and every pause and every
  hold is a public event on-chain. On mainnet Dum.fun's key holders do not bet on these
  markets. On devnet the team's wallets bet in the demo and hold the devnet keys, and the
  demo says so.
- The race at the deadline. Like any token holder, a key holder can take part in the
  race of section 6: a sale in front of the purchase that would sell the curve out makes
  that purchase fall short. The admin has one more tool for the same thing. He can raise
  the launchpad's fee in front of that purchase and set it back in his next transaction:
  from 1% to 2%, a purchase of about 30 SOL built for 1% falls short by about 0.3 SOL.
  `observe` sees neither a sale nor a fee change, because the settings show no halt. If
  the curve then sells out after the deadline, the market is NO. Measured against the
  page's purchase (4.1): the fee change wins one attempt only, because that purchase goes
  through short and the retry for the small rest cannot be stopped that way. A holder's
  small sale in front works on every attempt and needs no key.
- A hold that nobody observed. A hold that is still up at a token's deadline, and that
  the admin releases before anybody has sent `observe` while it was up or `settle` after
  the deadline plus 60 seconds, makes a NO, although only the hold kept the curve from
  selling out. It does not matter when the hold was raised or how long it lasted, and no
  bad intent is needed: a release writes 0 and leaves no trace. One `observe` while the
  hold is up, or one `settle` between the deadline plus 60 seconds and the release,
  cancels the market instead. The crank sends both while it runs (4.5), and any bettor
  can send either. So the real exposure is a crank that is down during a hold that spans
  a deadline, followed by Dum.fun's own release. A hold released before the deadline
  leaves YES possible.

### 2.12 Errors and events

Errors of the program (Anchor custom errors):

| Code | Name | Meaning for a user |
|---|---|---|
| 6000 | `InvalidSide` | choose YES or NO |
| 6001 | `BetTooSmall` | the smallest bet is 0.01 SOL |
| 6002 | `InvalidCurve` | this is not the launchpad's account for this token |
| 6003 | `InvalidConfig` | this is not the launchpad's settings account |
| 6004 | `MarketNotOpen` | the market is already settled |
| 6005 | `BettingClosedTime` | betting closed 6 hours after launch |
| 6006 | `BettingClosedProgress` | more than half of the curve has been sold: betting is closed |
| 6007 | `BettingClosedSoldOut` | the curve has sold out: betting is closed |
| 6008 | `BettingClosedHalted` | the launchpad was paused or on hold: betting is closed |
| 6009 | `PoolFull` | this side would go above 1 SOL; bet less |
| 6010 | `WalletCapReached` | one wallet can stake 0.25 SOL per side; bet less |
| 6011 | `TooEarly` | the result is not known yet |
| 6012 | `NotSettled` | the market is not settled yet |
| 6013 | `NothingToMark` | there is nothing new to record for this market |
| 6014 | `Overflow` | a number too large to compute with |
| 6015 | `InvariantViolated` | an internal safety check failed; nothing was changed |

Anchor's own errors (2xxx, 3xxx) mean that a wrong account was passed or a signature is
missing. The ones a user can meet:
- 2006: a market or position address that does not belong to this token and wallet.
- 3010: `claim` not signed by the position's owner.
- 3012: there is no such market or position (nobody has bet yet, or the position was
  already claimed). 3007 instead if somebody has sent SOL to that empty address.
- 2005, only after a rise of the rent price (2.4). On the account `position`: this
  wallet's position needs a top-up before it can bet again. On the account `market`
  (above 6,960 lamports per byte): the market is settled, and the bet would be refused
  in any case. The log names the account. A client reads the market's state before it
  acts on 2005. It never sends SOL to a position's address unless the position exists
  and its market is open.
- 2000: an account that exists was passed read-only where it must be writable.

Three refusals come from outside the program and carry none of these codes:
- Custom error 1 from the System program inside `bet`: the bettor does not have enough
  SOL (2.6). The module's rule check cannot predict it, because it does not know the
  wallet's balance; the page checks the balance itself.
- The transaction error `InsufficientFundsForRent`. Its account index says which account
  would be left below its minimum. On a `bet`, the bettor: the bet would leave dust in
  the wallet (2.6). On a `claim`, the market: it needs a top-up after a rise of the rent
  price above 6,960 lamports per byte. On a `claim`, the owner: a losing claim into an
  empty wallet after a large rise of the rent price; the wallet needs a wallet's minimum
  first (2.4). A client should read the index before it suggests anything. The page does
  not yet: it shows every such refusal as the wallet-dust message of a `bet`.
- The instruction error `PrivilegeEscalation` from the runtime: a market or position
  that `bet` must create was passed read-only (2.6).

Events are plain Anchor log events. The accounts are the truth. No part of the product
depends on the events.

| Event | Fields |
|---|---|
| `BetPlaced` | market, mint, bettor (pubkeys), side: u8, amount: u64, yes_pool: u64, no_pool: u64, timestamp: i64 |
| `MarketMarked` | market, mint (pubkeys), half_sold_seen: u8, halt_seen: u8, timestamp: i64 |
| `MarketSettled` | market, mint (pubkeys), state: u8, yes_pool: u64, no_pool: u64, completed_at: i64, timestamp: i64 |
| `Claimed` | market, owner (pubkeys), amount: u64 |

### 2.13 Invariants

- M1. `yes_pool` <= 1 SOL and `no_pool` <= 1 SOL, and no position holds more than 0.25
  SOL on a side, always.
- M2. While a market is open, `yes_pool` is the sum of `yes_amount` over its positions,
  and the same for NO. After it is settled the pools never change.
- M3. `state` changes once, from 0 to 1, 2, 3 or 4, and never again. Each mark changes
  once, from 0 to 1, and only while the market is open.
- M4. `paid_out` <= `yes_pool` + `no_pool`: a market never pays out more than was staked.
- M5. Market lamports >= `MARKET_RESERVE` + `yes_pool` + `no_pool` - `paid_out`.
- M6. Lamports leave a market account only in `claim`, only to the position's owner, only
  in the amount of the table in 2.6.
- M7. Every market ends without anybody's permission: at the latest 60 seconds after its
  deadline (2.3: 7 days after the token's creation, or 24 hours for a token created
  before `OLD_LIMIT_BEFORE`) `settle` succeeds for any caller, and from then on
  every position can be claimed by its owner. (This rests on the launchpad's
  `BondingCurve` and `Config` accounts staying as described in 2.5; see section 6. And on
  the rent price staying at or below 6,960 lamports per byte: above it, the last paying
  claim of a market created earlier waits for a top-up that anybody can send, and after
  a large rise a losing claim into an empty wallet waits for that wallet to be funded,
  2.4.)
- M8. The only signatures the program asks for are the bettor's in `bet` and the owner's
  in `claim`.
- M9. The program writes to no account of the launchpad and calls no program except the
  System program.

### 2.14 Folder, build and program ids

```
graduation-markets/
  DESIGN.md                 this file
  README.md                 for the judges: what exists, and how it was tested
  Anchor.toml, Cargo.toml   an Anchor workspace of its own; excludes tests-svm and tests-math
  programs/graduation_markets/src/
      lib.rs                the four instructions
      state.rs              Market, Position, constants
      launchpad.rs          everything of 2.5; the only code that touches launchpad accounts
      payout.rs             the payout arithmetic and the five state codes; plain integer code with no Solana types
      errors.rs             the errors and the events of 2.12
  tests-math/               native tests of payout.rs
  tests-svm/                sandbox tests (section 3); a Cargo project of its own
  client/                   the TypeScript module, its tests, the crank, the demo launcher, the devnet scripts (section 4)
  web/                      the page: static, React, built with Vite (the plan of 1 December was copies of files of the site's app)
  keys/                     program-id keypairs and devnet wallets; never under version control
```

- Build: `anchor build --no-idl`, run from this folder, with the launchpad's tools (Anchor
  CLI 0.30.0, Solana CLI 3.1.5, platform-tools v1.52). On the PC this was built on, the
  `anchor` on the PATH is a version shim that does not work, so the Anchor CLI 0.30.0
  binary in the user's `.avm/bin` folder is called directly. The crate's default
  features include `no-idl`, as in the launchpad. After every build, search the output
  for "Stack offset": there must be none.
- Dependencies: `anchor-lang` exactly 0.30.1 with the feature `init-if-needed`. No
  `anchor-spl`. Seed this workspace's `Cargo.lock` with a copy of the launchpad's, so the
  same crate versions are used that are known to build here. Copying a file out of
  `bonding-curve-mainnet` is allowed. Writing into it is not.
- The workspace's release profile is the launchpad's: overflow checks on, fat LTO, one
  codegen unit.
- Two builds, like the launchpad. The default build has `LAUNCHPAD_ID` = `9VGp...PE49` and
  runs in the sandbox against the launchpad's tested binary. `--features devnet` gives the
  devnet build with `LAUNCHPAD_ID` = `4d5n...bfYG`. Each build has its own program id, its
  own `LAUNCHPAD_CONFIG`, and refuses to run at the other's address. A devnet build must
  never go to mainnet: there, the address `4d5n...bfYG` could be claimed by whoever holds
  its keypair.
- The devnet build is made with `cargo build-sbf --features devnet` in a cargo target
  folder of its own (the exact command is a comment at the `devnet` feature in the
  program's `Cargo.toml`), never in the shared `target` folder: there both builds write
  the same file names, and the next default build would copy the devnet binary into
  `target/deploy` without compiling anything. Its output goes to `target/deploy-devnet`.
- The devnet build is rebuilt whenever the default build is. The tests read both
  binaries for the addresses they contain and run the devnet binary next to the default
  one (3.2). They stop, with the build command in the message, when the devnet binary is
  missing or older than the program's source or than the default build. The hashes of 1
  December below are those of the 1 December builds; the file deployed on 7 December was
  an SBPF v3 rebuild of that source with another hash, and the file deployed by the
  upgrade of 8 December is an SBPF v3 build of the changed source (section 5).
- `Anchor.toml` names `localnet` as its provider, so that no Anchor command run from this
  folder reaches a public cluster by accident. It has no mainnet entry yet.
- Program ids: two new keypairs are generated when the workspace is created,
  `keys/graduation_markets-keypair.json` and `keys/graduation_markets-devnet-keypair.json`.
  The two addresses are written into `lib.rs`, `Anchor.toml`, `gradmarket.ts` and this
  section on that day. Until the program is deployed, whoever has such a file can deploy
  something else at that address: keep them out of the repository.

| | Default build | Devnet build |
|---|---|---|
| Program id | `GUXZRUSoXZegsBm67doqLki8ASVZT9rRmhyYRke1H2ao` | `7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ` |
| Launchpad it reads | `9VGpDVs3XLcqLFGyiztLCzVAccMJxs1pnb7woHsNPE49` | `4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG` |
| Built on 1 December 2026: size | 209,608 bytes | 209,608 bytes |
| Built on 1 December 2026: SHA-256 | `4d63b7491b5b31ddc18f45255051a0cf206093349c3b0e0d7d42c563af91aaf2` | `14069c68b99c8aae58c75d263ddcbd467e10186537a962e4ac782d223a22e84a` |
| Built on 8 December 2026 (source with the new limit): size | 209,688 bytes (older format) | 181,400 bytes (SBPF v3, the file deployed by the upgrade) |
| Built on 8 December 2026 (source with the new limit): SHA-256 | `a6a4020c884b3f45981eca2442d707ce348fb738663ebfb9e17040531a4d93fa` | `4ab43adaa3d5e6475e24034243b943219c4f174b529f776bcc0d00a9cf7d07fd` |

The other two builds of 8 December, from the same source: the devnet build in the older
format, 209,688 bytes, SHA-256
`6926a9e20c5447bf23959f6eaa43e39863f30229955b7ac634d96c78e5af82ff` (the tests that read
the devnet binary use it), and the default build as SBPF v3, 181,400 bytes, SHA-256
`24230ed0cb9f33064f782a4e1275945ee66b47d6a3cc4e64d9df1827cb1e6d76` (the build the suite ran
on as a stand-in for the deployed file, section 3).

The devnet build was made a second time on 1 December, after the review, from the
unchanged source: it came out byte for byte the same. The two binaries differ in 605
bytes: the three addresses, whole and inside instructions, and what follows from them,
namely the same constants in another order in the read-only data, the instruction
fields that point at them, and some stack offsets. The review showed that these change
nothing: with its three addresses written over by the default ones, the devnet binary
passed all 221 tests the suite had then.

### 2.15 The change of 8 December 2026

The rule. Until 8 December the limit was 24 hours for every token. The owner found that
too short and changed it to 7 days. A token created before 8 December 2026, 17:00:00 UTC
(unix time 1,796,749,200, `OLD_LIMIT_BEFORE`) keeps 24 hours; a token created at or after
that moment has 7 days (2.3). Nothing else changed: betting still closes 6 hours after
creation (or earlier, 2.8), a NO can still be recorded 60 seconds after the deadline, a
sell-out counts for YES only if it happened before the deadline, and the accounts, the
caps, the payouts and the four instructions are the same.

Why older tokens keep their limit. Their bets were placed under a 24-hour rule. So that
no running bet changes its terms, the limit depends on nothing but the token's creation
time, which the launchpad writes once and never changes. A market's terms are therefore
the same from its first bet to its claim.

How it was done. There is no instruction that changes a rule (2.3). The change reached
devnet by an upgrade of the deployed program at
`7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ`, sent by the hackathon wallet, which holds
the upgrade authority (2.11). This was the first use of that power, and it was used for a
rule change, not for a bug fix. The same power could take every stake or decide any
result. The launchpad program was not touched.

What follows from 7 days:
- A NO bettor on a new token waits up to 7 days and 60 seconds for the result, and every
  stake of the market stays locked that long.
- One graduation hold of the launchpad lasts 3 days (2.5), so a single hold no longer
  covers a token's whole limit. A pause or a recorded graduation hold anywhere in the 7
  days turns a would-be NO into a refund (2.9). So refunds become more likely. A
  sell-out before the deadline is still always YES.
- A hold can now begin and run out inside a token's life. Under the 24-hour limit a hold
  raised after a token's creation always outlasted its deadline, unless the admin
  released it. What `settle` does in each case follows from 2.5 and is unchanged. A hold
  that ran out by itself and was not released stays on the launchpad's record, so a
  market that would end NO is refunded, even if nobody ever recorded the hold on the
  market. A hold that the admin
  released is wiped from that record: it counts only if somebody recorded it on the
  market first, and otherwise the market ends NO. And if the curve sells out before the
  deadline, after the hold or at any other time, the market ends YES. The file
  `hold_lapse` tests the three cases (3.2).

## 3. Tests

Three layers, and a review. This section describes the tests as they exist on 1 December
2026, with the changes of 8 December (below); the counts of the full run of that day are in 3.5. On 7 December the same source,
built again as SBPF v3, ran the same suite in the default build: 338 passed, 5 failed.
Each failure compares it with the older-format builds or with figures recorded from them
(file size, a count inside the binary, compute units); no test of a market rule failed
(README.md, "How it was tested and reviewed"). The file deployed on devnet that day, the
SBPF v3 devnet build, was not run in the sandbox (3.2, section 5).

On 8 December the source changed for the new limit (2.15), and the suite was changed and
extended for it. Tests that are not about the limit now create their tokens after the
change, so they run the 7-day rule. A new file, `limit_change`, tests both kinds of token
and the exact moment of the change. A second new file, `hold_lapse`, tests a graduation
hold that runs out by itself before the 7-day deadline (2.15). The rows of 3.2 below describe the suite after that
change; 3.5 stays the run of 1 December. The suite now has 359 tests of the
program: 14 native and 345 sandbox tests in 30 files, and all of them passed on the
default build. The same suite on the SBPF v3 default build of the new source: 354 passed,
5 failed. As on 7 December, all 5 failures are checks that compare it with the
older-format builds or with figures recorded from them (file size, a count inside the
binary, compute units); no test of a market rule failed. The file deployed by the
upgrade, the SBPF v3 devnet build, was not run in the sandbox.

How the change was checked besides the suite. Before the upgrade, four AI agents read the
change (the program, the client, the page, the order of the steps) and found no defect in
the program; their findings were about the page's wording, the order of the steps and
one gap in the tests (closed by `hold_lapse`). Eleven deliberately wrong versions of the
change were built: `<=` in place of `<`, the two limits swapped, 7 days for every token,
24 hours for every token, the moment of the change one second early, the same one hour
late, each of the two limits one second shorter and one second longer, and the clock
used in place of the creation time. Six test files (69 tests) ran against each: the
unchanged source passed all of them, and every wrong version failed at least four. This is not an audit. After the upgrade (13:44 UTC),
`client/devnet/check-builds.ts --deployed` confirmed that the bytes on devnet equal the
file. The first transactions through the upgraded program: the demo launcher launched
Demo 8 with a bet on each side (13:47 UTC), and the crank recorded NO for Demo 3 and
Demo 4 once their 24 hours and 60 seconds were over (13:50 and 13:53 UTC), so tokens
from before the change did keep their limit. The
TypeScript tests now number 121 in `client/` and 65 in `web/` (three were added with the
page's bet box and its coin pictures later on 8 December).

### 3.1 Payout arithmetic, native (`tests-math/`)

A plain Rust test crate that compiles `payout.rs` by path, as the launchpad's `tests-math`
does with `curve.rs`. Run with `cargo +stable test`. 14 tests, tens of thousands of
generated cases:

- the payouts of any set of winners add up to at most `yes_pool` + `no_pool`;
- they fall short of it by less than one lamport per winner;
- a winner never gets less than the stake; a loser gets 0;
- a larger stake never gets less than a smaller one;
- a cancelled market returns exactly `yes_amount` + `no_amount`;
- no input within the caps overflows, and inputs far outside them give an error, not a
  wrong number.

### 3.2 Sandbox tests (`tests-svm/`)

A litesvm crate of its own: its own `Cargo.toml` with an empty `[workspace]` table, its own
`rust-toolchain.toml` (channel 1.97.1), its own `target` folder. It is modelled on
`bonding-curve-mainnet/tests-svm`: the same dev-dependencies and pins (litesvm =0.18.2 and
the solana-* crates listed there), and a copy of that crate's `Cargo.lock` as the starting
lockfile. The first build takes about five minutes.

It runs the real launchpad, not a stand-in:

- It loads `bonding-curve-mainnet/target/deploy/dumfun.so` as it is, at `9VGp...PE49`.
  The setup first checks that the file's SHA-256 is
  `68cfaea5940f1b00261c67fab79606156c340ac79d1506a126e60ea52dc5e4e9` (the frozen 0.4.3
  build) and stops if it is not.
- It reuses the launchpad's test kit without copying or changing it. Each test file
  declares the modules `common` and `dumfun` with `#[path]` attributes that point at
  `../../../bonding-curve-mainnet/tests-svm/tests/common/mod.rs` and
  `.../tests/dumfun/mod.rs` (paths relative to this crate's `tests` folder).
- The kit finds Raydium, Metaplex and SPL Token through the environment variable
  `DUMFUN_FIXTURES_DIR`. This crate sets it in `tests-svm/.cargo/config.toml` (`[env]`,
  `relative = true`) to `../../bonding-curve-mainnet/tests-svm/fixtures`.
- The kit's own `dumfun::setup()` must not be used here: it looks for `dumfun.so`
  relative to the crate that compiles it and would look in this folder. This crate has
  its own small helper module that does the same steps (new sandbox, funded authority,
  load the launchpad from the path above with that authority as upgrade authority,
  `initialize` with a 1% fee, a 0.25 SOL migration fee and Raydium tier 0, hand over the
  fee recipient) and then loads `graduation_markets.so`. The same module holds this
  program's address helpers, instruction builders and account readers.
- This program is loaded from `graduation-markets/target/deploy/graduation_markets.so`
  (the default build), so the program is built before the tests run.
- Time is moved with the kit's clock helpers. Pauses, holds, releases and fee changes are
  real launchpad instructions signed by the sandbox's admin and guardian.
- States are reached by real transactions. One exception: trades cannot hit an exact
  number of unsold tokens, so the tests on the exact "half" limit (two in `bet`, one in
  `observe`) write `real_token_reserves` into the sandbox's copy of the genuine curve
  account.
- The fake accounts of the file `accounts` are put into the sandbox by hand, at addresses
  where nothing genuine lives. Four of its tests go one step further, to reach checks
  that no real account can fail: three keep a hand-made, launchpad-owned curve at the
  curve address of a mint the launchpad never launched and change its numbers, and one
  replaces the sandbox's copy of the launchpad's `Config` for a moment and puts it back.
- The devnet build cannot run against the frozen launchpad binary, which lives at the
  default address. The tests that run it (below) therefore copy the genuine curve and
  the genuine `Config`, as the real launchpad wrote them, to the devnet launchpad's
  addresses by hand, and say so at each use.
- The tests are run from inside `tests-svm` (cargo and rustup look for
  `.cargo/config.toml` and `rust-toolchain.toml` from the current folder, not from the
  manifest): one file with `cargo test --test <file>`, everything with
  `run_all_tests.sh <log folder>` from the folder above, which also runs `tests-math`,
  runs every file in `tests-svm/tests` (the review's files included), writes one log per
  file and exits with 0 only if every file compiled and passed.
- The helpers `bet_ok` and `claim_ok`, which nearly every test uses, check after every
  successful bet and claim each lamport that moved, each field that changed and the one
  event that was emitted.

Nothing under `bonding-curve-mainnet` is written by these tests. Never point a `target`
folder or `CARGO_TARGET_DIR` into it.

The cases, by file. A refusal test has exactly one thing wrong and names the expected
error code. Where a state cannot be reached with only one thing wrong (a settled market,
a sold-out curve), the test expects the error of the earliest row of the table in 2.6.
The file `order` does the opposite on purpose: it breaks two or more rows at once, to
show which check comes first. Nearly every refusal test also checks that nothing changed
and that the sender lost only the network fee. Each file may hold more cases than its
row lists; their names start with `extra_`, or with `known_` for a limit this document
states.

| File | Cases |
|---|---|
| `smoke` | the launchpad's hash check; both programs load; the tested binary contains the bytes of `9VGp...PE49`; `LAUNCHPAD_CONFIG` equals the address derived from `"config"`; after one bet every field of `Market` and `Position` sits at its offset of 2.4, sizes are 112 and 89, discriminators match |
| `bet` | first bet creates market and position and moves exactly the stake, the rents and the reserve; a second bet adds; bets on both sides from one wallet; a bet in the same transaction as `create_token`. Refusals: side 0 and 3; 0.01 SOL minus one lamport; 6 hours to the second (one second before: accepted); one base unit fewer than half of the curve left (exactly half left: accepted); curve sold out; a bet that would bring a side to 1 SOL plus one lamport, for YES and for NO (exactly 1 SOL from four wallets: accepted); a wallet at 0.25 SOL plus one lamport on a side (exactly 0.25: accepted); settled market; bettor without enough SOL (the System program's error 1); during a pause; during the hour before an unpause takes effect; after a pause has ended; during a hold; after `halt_seen`; after `half_sold_seen` although holders have sold back above half |
| `observe` | sets `half_sold_seen` below half, and it stays set when the curve is back above half; sets `halt_seen` during a pause, after a pause has ended, during a hold by the admin and by the guardian; a mark set during a hold stays after the admin has released the hold. Refusals (`NothingToMark`): above half with no halt; both marks already set; a hold released before anybody observed; a hold that ended before the token was created; a pause from before the token was created that lapsed with its flag still set. Refused on a settled market |
| `settle_yes` | every path to YES: sell-out in the first minute, settled in the same transaction as the completing purchase; sell-out one second before the deadline; settled only after 30 days; settled after `migrate`; the curve re-opened by a sale seven days after its sell-out (the launchpad's own re-open rule) and settled then (`completed_at` unchanged); a halt mark followed by a sell-out in time: YES stands; a one-hour pause at hour 1 and a sell-out at hour 5: YES; a second `settle` refused |
| `settle_no` | every path to NO: never sold out; sold out exactly at the deadline; sold out after the deadline and settled later; curve at 99.9% at the deadline. Boundaries: `settle` at the deadline plus 59 seconds refused (`TooEarly`), at plus 60 accepted; `settle` at any time before, with both sides present and no sell-out, refused |
| `void` | one side only (YES, then NO): `settle` refused before 6 hours, cancels after; cancels at once when sold out within the first hour, when `half_sold_seen` is set, when `halt_seen` is set. Launchpad halted, two-sided, no sell-out, state 4 and never 2: a pause still in force; a pause that ended before the deadline; a hold raised 10 seconds before the deadline that nobody observed; the same hold raised again after the deadline, and a hold first raised after the deadline; a hold released by the admin after one `observe`; a halt that begins after the deadline and before `settle`. The stated gap: a hold raised and released before anybody observed gives state 2. A one-sided market plus a halt: state 3; a one-sided market with a halt nobody observed waits for the 6 hours, whether the halt is still there or was released. In states 3 and 4 all stakes return in full |
| `claim` | YES won, NO won, both kinds of cancelled: every bettor receives the amount of 2.6 to the lamport; a loser receives 0 and the position's rent; a position with both sides. Refusals: before settlement; a stranger sends `claim` for an owner who did not sign; an `owner` that is not the position's owner (2006); a position of another market (2006); a second claim (3012). Several claims in one transaction: the same position twice (alone, and with another owner's claim in between) is refused as a whole and nothing is paid; the positions of two and of three different owners are all paid, each to the lamport |
| `rounding` | pools and stakes that do not divide (for example three YES stakes of 0.01, 0.233333333 and 0.123456789 SOL against a NO pool of 0.987654321 SOL); 100 smallest bets against four bets of 0.25 SOL; after all claims: the sum paid plus the dust left equals the sum staked, the dust is less than one lamport per winner, the market account holds its reserve plus the dust, no position is left, `paid_out` <= pools |
| `forcing` | The attack of 2.10 with real Raydium. A buyer without tokens: the curve as close to half sold as real purchases get, the NO pool at 1 SOL, the attacker fills the YES side from four wallets, buys the rest, sends `migrate`, sells every token just bought in the pool, settles and claims. His SOL before and after must show a loss of more than 9 SOL, and the same with the launchpad's fee and migration fee set to 0. The bet and the completing purchase in one transaction: accepted, and equally a loss. The completing purchase first and the bet second: refused. A large holder: a creator who took about 380 million tokens in the launch transaction, the curve then bought to 95% by others. With `half_sold_seen` set, "sell down to half, bet, buy back" in one transaction is refused. With the mark not set it is accepted, and the test records what the late bet and the forcing cost at a launchpad fee of 1% and of 0% and compares them with the second table of 2.10 |
| `never_trades` | a token nobody ever buys: bets on both sides, the deadline passes, NO wins and is paid; bets on one side only: stakes return; no bet at all: there is no market account, and `settle` and `observe` fail with Anchor's 3012 (3007 if somebody has sent SOL to the market's address, tested in `accounts`) |
| `accounts` | a fake curve in every form: an account of another program with the right bytes; the genuine curve of another mint; the launchpad's `Config` passed as a curve; a market of another mint passed to `settle` and to `observe`; a fake config, and a genuine curve passed as config, to `bet`, `observe` and `settle`. SOL sent to a market address and to a position address before they exist and after: creation works, payouts are unchanged. The rent price raised from 5,080 to 6,960 lamports per byte after the bets: every claim still works; a further bet from an existing position is refused (2005) until the position is topped up. Extra: a curve whose `created_at` differs from the market's (`InvariantViolated`) in `bet`, `observe` and `settle`, and the place of that check between the checks around it; a `Config` at the genuine address that fails one of the other checks of 2.5; the stated limit: with the rent price above 6,960 the last claim waits for a top-up of the market; and the rent price falling after the accounts exist (5,080 to 2,575, then to 1,000): a further bet from an older position is accepted and pays no rent again, a new position costs the lower rent, every claim pays to the lamport, every closed position returns every lamport it held, and nothing is left behind |
| `order` | The order of the refusals of 2.6, with real states only. `bet`: all 55 pairs of the 11 rows of its table that real states can break (every row but the `created_at` one and Anchor's address row, which is tested on its own): a state that breaks both rows of the pair and nothing earlier, and the earlier row's code; every row broken at once, then the rows taken away one by one from the front; Anchor's address check (2006) in front of every row. `settle`: all 16 combinations of its four conditions (one side empty, sold out in time, a halt, past the deadline): the first line that applies decides. `observe` and `settle`: market open, then curve, then config, shown in a state in which the instruction would otherwise succeed. Before each bet the test works out from the chain which rows it breaks, and stops if the state is not the one it meant to build |
| `limits` | compute units of each instruction, recorded; each fits the default budget; the size of a transaction with one `bet` |
| `lifecycle` | the demo as a test: create a token, purchases by several wallets, bets by five wallets on both sides, `observe` at half, sell-out, `migrate`, `settle`, every owner claims; every balance checked |
| `golden` | writes the vectors for the TypeScript module and the scripts (3.3) and fails if a stored vector changes. It builds its own sandboxes with keys from fixed seeds, by the same steps as the helper module, so that every run writes the same bytes |
| `limit_change` | the change of 8 December (2.15): tokens created before the change keep 24 hours and tokens created after it have 7 days, each settled by its own limit; a token created one second before the change keeps 24 hours, and one created at the exact moment of the change has 7 days; and, for tokens created before the change, the build made before the change and the new build give the same results |
| `hold_lapse` | a graduation hold that runs out by itself before the 7-day deadline (2.15): a hold recorded while betting was open, which then runs out, and a sell-out after it is YES; a hold that ran out, was never released and never recorded still turns a would-be NO into a refund; a hold that the admin released before anybody recorded it leaves a NO |

The review's files. The reviewers and the agents who re-checked them (3.4) left their
tests in the suite, as files whose names start with `rv_`. They follow the rules above;
where one writes account bytes by hand, it says so at its top and at each use. Most of
them are attacks that failed. The tests with `finding` in their name pin a behaviour the
review examined and this document now states as a limit: they pass while the program
behaves as described here.

| File | What it pins |
|---|---|
| `rv_money` | every lamport of each instruction; the refusals of 2.6 that come from outside the program (wallet dust, the top-up of a market after a rent rise as a formula); SOL already at a market's address; random books of bets followed to the last lamport in every final state; a bet transaction with an unbounded compute-unit price costing 1 SOL in network fee, which is why 4.1 caps it |
| `rv_verify_money` | the same findings with other numbers: the dust refusal on a first bet and at another rent price; the top-up to the lamport; SOL locked at addresses that can no longer become accounts; the losing claim into an empty wallet after a large rent rise |
| `rv_accounts` | every account of every instruction passed wrong (flags, missing, extra, the same twice, the wrong kind); short and trailing instruction data; a closed position that cannot be created again; 2005 instead of `MarketNotOpen` on a settled market after a rent rise |
| `rv_accounts_build` | what the two binaries contain: each holds its own three addresses, whole and inside its instructions, and nothing of the other build's; each build refuses to run at the other's address; the devnet build reads only the devnet launchpad |
| `rv_verify_accounts` | the settled-market error after a rent rise, to the lamport per byte; trailing bytes cannot change or rescue a bet; read-only accounts when only the position is new; and the comparison of the two builds: the devnet binary and the default binary run side by side through 12 random histories of 500 steps (real launchpad trades, pauses, holds, rent prices, gifts, clock moves, valid and invalid bets, observes, settles, claims) and must give the same errors, events, account bytes and lamports |
| `rv_launchpad` | what the program believes about the launchpad's two accounts, checked against the real launchpad through every state; the halt rule at its edges; and the limits of 2.9 to 2.11: a fee change in front of the completing purchase, a guardian renewing a hold, a hold after a forced sell-out, a hold released before anybody observed, a clock jump across a deadline |
| `rv_verify_launchpad` | the same limits narrowed: a holder's small sale does what the fee change does; one `observe` or one `settle` while a hold is up cancels; a hold released before the deadline leaves YES possible; the admin can end a guardian's hold; a hold before a forcing purchase stops it; the two builds run one script with the same results and compute units |
| `rv_economics` | the measured costs of 2.8 and section 6: the last-second bet on an empty side, the deliberate close of the book at fees of 1%, 2% and 0%, one person setting the pools, bets in front of a completing purchase, a buy-out by a wallet that holds a position |
| `rv_verify_economics` | an early honest bet on the empty side costs the same as a late one; an answer in the same second is still taken; the late bettor loses his stake when the curve sells out; the smallest purchase that can be front-run is the one from half |
| `rv_spec` | the order of refusals for neighbouring rows; the devnet constants; the devnet binary run through whole markets; every cross-program call of each instruction; purchase, `settle` and `claim` in one transaction; read-only accounts |
| `rv_spec_model` | random sequences of every instruction against a model of 2.4 to 2.6 written from this document alone |
| `rv_verify_spec` | read-only new accounts in three more shapes; a sale back above half re-opens betting until `observe`; which refusal a bettor who cannot pay gets; a gift above the reserve makes the market free for its first bettor |
| `rv_client` | the TypeScript module against the Rust: corner cases computed with the launchpad's own `curve.rs` and this program's own `payout.rs`; bet transactions that `checkBetTransaction` accepted are signed and sent in the sandbox and must each move exactly one bet and cost no more network fee than the ceiling of 4.1 |

The devnet build. Five of these files read `target/deploy-devnet/graduation_markets.so`:
four run it (`rv_accounts_build`, `rv_verify_accounts`, `rv_spec`, `rv_verify_launchpad`),
and `rv_launchpad` checks the addresses it contains. These files ran against the devnet
build of 1 December and, on 8 December, against the older-format devnet build of the
changed source (2.14). The file deployed on 7 December was an SBPF v3 rebuild of the same
source and was not run in the sandbox (README.md, "How it was tested and reviewed"). The
file deployed by the upgrade of 8 December is an SBPF v3 build of the changed source,
and it was not run in the sandbox either (section 5).

### 3.3 The TypeScript module against the sandbox

The site builds its instructions by hand, because neither program has an IDL. To prove the
hand-built bytes are right without a local validator, the sandbox test `golden` writes
files into `client/golden/`, and TypeScript tests in `client/test/` require the module
(and the scripts' own code) to reproduce every value in them. The files hold, for fixed
inputs: the constants and program ids; the addresses of every derived account; the exact
data and account list of each instruction (this program's four, and the launchpad's
`create_token`, `buy`, `sell`, `migrate` as the kit builds them, the `buy` with its
create-if-missing instruction in front); raw bytes of `Market`, `Position`,
`BondingCurve`, `Config` and metadata accounts with their decoded values; curve quotes,
slippage limits and "buy what is left" budgets; what this program did with a `bet`, an
`observe` or a `settle` for given accounts, and every claim it paid; sales into a real
Raydium pool after a real `migrate`; and the scripts' multi-instruction transactions
with the compute units they used.

The vectors are of two kinds, and each file says which of its values are which:
- Observations: what the sandbox did with the real programs. An instruction is recorded
  only after the sandbox accepted the transaction that carried it; account bytes are
  what the programs wrote; a quote is a trade the launchpad really made; a market rule
  is what this program really answered.
- Specified rules: values that only restate a formula of this document or of the
  launchpad's `INTEGRATION.md` in Rust: the table of slippage limits, the token limit of
  "buy what is left", the room left for a wallet, the "back" part of `exit_loss`. That
  the TypeScript reproduces them shows that both sides compute the same rule. It does
  not show that the rule is right; the sandbox judges only what it ran.
The instruction vectors are for the default build, the one the sandbox runs. The devnet
builders are the same code with other ids, and are checked against the known devnet
addresses.

TypeScript tests without the sandbox (`client/test/`, run with `npm test`):
- `checkBetTransaction` (4.1) accepts what the module's own builder makes, signed or
  unsigned, and refuses each tampered copy: an added System transfer, the other side,
  another amount, another fee payer or a second signer, a second `bet`, the accounts in
  another order, another market or position, a wrong signer or writable flag, an extra
  or a missing account, extra or missing data bytes, an instruction of any other
  program, a versioned transaction with or without an address lookup table, a priority
  fee above the ceiling, a compute-unit limit below the floor of 100,000 or above
  1,400,000, a second limit or a second price, any other Compute Budget instruction, and
  raw bytes that are cut short or have something appended.
- The builders refuse what can only fail or lose money: a bet with a side other than 1
  or 2 or an amount outside 0.01 to 0.25 SOL, a bet transaction whose priority fee would
  exceed the ceiling, a slippage setting above 1,000 basis points, a limit of zero
  without the explicit flag, a name or symbol with a broken character.
- `parseSolAmount` (4.1): "0.3" is 300,000,000 lamports exactly; "0.1234567891", "1e-2",
  "-1", " 1", ".5", "1.", "01" and "" are refused.
- Both `LAUNCHPAD_CONFIG` addresses in the module are derived again from `"config"`, and
  every devnet address is derived again from its seeds.
- The market arithmetic for display (betting open or closed and why, payouts, room left,
  the outcome `settle` and `observe` would have) against the tables of 2.6.
- The crank, the demo launcher, the build check and the devnet scripts: what each would
  send for given accounts, tested with account bytes from the golden files and a
  connection held in memory. On 1 December none of them had been run against a cluster.
  On 7 December the build check and the devnet scripts were run for the devnet
  deployment, and the crank and the launcher have run on devnet since (README.md, which
  also lists what is not yet tested).

### 3.4 Review

Before the request to deploy this program: one review by reviewers who did not write it,
with this document as the specification. The reviewers were AI agents: no person and no
outside firm has audited this code. Every finding is fixed or written into section 6.

It was done on 1 December 2026. Five reviewer agents attacked the program and this
design, each through one lens: the money, the accounts, the truth about the launchpad,
the economics, and the specification against the tests. Each finding was then re-checked
by a second agent that tried to refute it, with tests of its own. A sixth reviewer agent
attacked `client/gradmarket.ts`. The result:

- No defect in the program. The review changed neither its source nor its builds of
  1 December (the hashes are in 2.14). No rule of the market was changed. (The owner
  changed one rule later, on 8 December: the time limit, 2.15.)
- About thirty findings, each rated low or informational after the second check (two had
  first been rated medium by their reviewer: the fee a bet transaction can carry, and
  the 0.01 SOL bet on an empty side). Most were sentences of this
  document that were imprecise or too optimistic. They are corrected in this version:
  the refund of a one-sided market (1.1, 1.2, 2.7, 2.8), the refusals a user can meet
  (2.4, 2.6, 2.12), the launchpad's keys and the demo launcher (2.5, 2.9, 2.10, 2.11),
  and the limits that remain (section 6).
- Missing tests, now written: the order of refusals for every pair of rows, the rent
  price falling, several claims in one transaction, and the devnet build read and run
  next to the default build (3.2).
- Four missing limits in `gradmarket.ts`, now in the module with a test each: a floor
  for the compute-unit limit of a bet transaction, the fee ceiling in the builder as in
  the check, a top for the slippage setting, and no silent repair of a broken character
  in a token's name (4.1).
- Two changes the review proposed are changes of a market rule and were not made: a cap
  on what a small winning stake can take from the losing pool, and paying a YES stake
  placed just before a sell-out only its refund. Both are the owner's to decide for a
  later version. What stands in their place is said in 2.8 and section 6.

This review is not an outside audit. That is still to come before mainnet (2.11).

### 3.5 The complete run of 1 December

Run on the evening of 1 December 2026 on this PC with `run_all_tests.sh`, against the
default build of 2.14 and the devnet build made again that day. Everything passed:

| File | Passed | Failed |
|---|---|---|
| `tests-math` | 14 | 0 |
| `accounts` | 34 | 0 |
| `bet` | 57 | 0 |
| `claim` | 19 | 0 |
| `forcing` | 17 | 0 |
| `golden` | 1 | 0 |
| `lifecycle` | 1 | 0 |
| `limits` | 5 | 0 |
| `never_trades` | 8 | 0 |
| `observe` | 23 | 0 |
| `order` | 16 | 0 |
| `rounding` | 7 | 0 |
| `rv_accounts` | 13 | 0 |
| `rv_accounts_build` | 4 | 0 |
| `rv_client` | 4 | 0 |
| `rv_economics` | 7 | 0 |
| `rv_launchpad` | 10 | 0 |
| `rv_money` | 13 | 0 |
| `rv_spec` | 8 | 0 |
| `rv_spec_model` | 1 | 0 |
| `rv_verify_accounts` | 4 | 0 |
| `rv_verify_economics` | 4 | 0 |
| `rv_verify_launchpad` | 8 | 0 |
| `rv_verify_money` | 5 | 0 |
| `rv_verify_spec` | 5 | 0 |
| `settle_no` | 10 | 0 |
| `settle_yes` | 14 | 0 |
| `smoke` | 6 | 0 |
| `void` | 25 | 0 |

That is 14 native tests and 329 sandbox tests in 28 files: 243 in the 15 files of the
suite itself and 86 in the 13 files of the review. The TypeScript tests in `client/`
(`npm test`) stood at 118 passed and 0 failed that evening, and the type check
(`npx tsc --noEmit`) was clean. Before the review the suite had 14 native and 221
sandbox tests in 13 files.

## 4. The web part

*Note of 7 December 2026.* 4.2 to 4.4 are the plan of 1 December for building the page
inside the site's own app. What was built is simpler: one static page in `web/` (see
`web/README.md`), which the site serves at `/graduate/`; its own routes live after the
`#`. It has the market panel, buying and selling on the curve, "How it works" with the
help for a first visit, the list of launches, the launch form, "Share on X" and "Open
in Phantom". (Its look was rebuilt on 7 and 8 December: fewer words; the card shows the question, the curve, then the two sides.) It
has no server
routes, no Solana Action (4.3), no RPC route of the site (it reads the public devnet
endpoint, or another one named with `?rpc=`) and no per-coin preview card (4.4). 4.1
describes the module, which is `client/gradmarket.ts` and is imported by the page, not
copied. 4.5 is corrected below. 4.6 was the plan for the demo; the run that took place
on 7 December is in README.md.

Rules of that plan: real chain data or a clear error, never mock data. No new npm
package. No database table, no change to `shared/schema.ts`, no `db:push`. The setting
`BONDING_CURVE_PROGRAM_ID` stays on the old program: the old site keeps working as it is.
The old database-backed markets are not touched, and the new panel is labelled "on-chain"
so nobody confuses the two. Nothing is published without the owner's OK.

### 4.1 One shared module: `gradmarket.ts`

Written and tested in `graduation-markets/client/` first, then pasted unchanged into the
Replit app as `shared/gradmarket.ts`, where the browser and the server both use it. It
depends on `@solana/web3.js` only, which the app already has; its one other import,
`buffer`, is Node's own module, and in the browser the `buffer` package that web3.js
itself depends on. It is plain TypeScript
without enums and without imports of other local files, so Node 24 on this PC (which runs
TypeScript files directly and has its own test runner) and the app's build run the same
file. After the Replit agent has pasted it, the file is read back and its SHA-256 is
compared with the local one. It contains:

- the program ids and `LAUNCHPAD_CONFIG` per cluster, the seeds, the offsets and the
  constants of 2.3. No new setting is added to the app;
- address helpers for every derived account of both programs;
- decoders for `BondingCurve` (220 bytes), the launchpad's `Config` (277 bytes), `Market`,
  `Position`, and a token's name and symbol from its Metaplex metadata account. The first
  four check the exact size and the discriminator, the metadata decoder Metaplex's key
  byte and the length of each text; all refuse values the programs never write. They do
  not check who owns the account: the caller must;
- the curve arithmetic for quotes, ported line by line from the launchpad's `curve.rs`;
- market arithmetic for display: whether betting is open and why not (the rules of 2.8),
  the payout if a side wins, what the money says (YES pool divided by both pools), the
  room left for this wallet, and the `exit_loss` of 2.10 for the current curve;
- the program's rules as plain functions, for clear messages and for the scripts: the
  checks of `bet` in the order of 2.6, what `settle` and `observe` would do right now,
  and the error table of 2.12. They cannot know a wallet's SOL balance, so they do not
  predict the System program's error 1 or the dust refusal of 2.6: the page checks the
  balance itself;
- `parseSolAmount`: text to a whole number of lamports by exact decimal parsing. Never
  `Number(text) * 1e9`. The exact grammar: digits without a leading zero (or a single
  "0"), then optionally a dot and one to nine digits; ASCII digits only; at most 32
  characters; at most 2^64 - 1 lamports. So "0.3", "1" and "0.000000001" are read, and
  everything else is refused, not guessed: "", " 1", "-1", "+1", "1e-2", ".5", "1.",
  "01", "1,5", ten decimals. `formatSol` is its exact inverse for display;
- instruction builders: the launchpad's `create_token`, `buy`, `sell` and `migrate`; this
  program's `bet`, `observe`, `settle` and `claim`. They refuse what could only fail or
  lose money: a bet with a side other than 1 or 2, or an amount below 0.01 SOL or above
  0.25 SOL; a purchase or sale of 0; a `min_tokens_out` or `min_sol_out` of zero, unless
  the caller passes the explicit flag `allowNoLimit` (the launchpad's recipe for old
  curves needs it); a token name, symbol or link outside the launchpad's byte limits, or
  with a broken character (half of an emoji, as a cut-off input box can leave it), which
  is refused and never silently replaced. The `migrate` builder has no built-in Raydium
  fee tier: the caller passes the one stored in the launchpad's `Config`;
- `buildBetTransaction`: the complete bet transaction for a wallet address. A legacy
  transaction (never a versioned one) with one `bet`, and in front of it, only if the
  caller asks, one compute-unit limit and one compute-unit price;
- `checkBetTransaction`: given a transaction from anywhere, it passes only if all of
  this holds:
  - it is a legacy transaction; every versioned transaction is refused, with or without
    an address lookup table;
  - the fee payer and only signer is the given wallet;
  - it holds exactly one `bet` of this program, for the given wallet, side and amount:
    the seven accounts of 2.6 in order, each with exactly the expected signer and
    writable flags, and exactly the expected 17 data bytes;
  - besides that `bet` it holds nothing but, at most, one compute-unit limit, between
    100,000 and 1,400,000 units, and one compute-unit price. No other instruction, no
    other Compute Budget instruction, no other account;
  - the fee these two can add is capped. The priority fee they allow (price x units,
    counting 1,400,000 units when no limit is set) must not exceed a ceiling, by default
    100,000 lamports (0.0001 SOL). With the 5,000 lamports for the one signature, a
    checked bet costs at most 105,000 lamports of network fee;
  - the bytes are exactly one serialized transaction: nothing cut off, nothing appended.
  The check looks only at what is to be signed, not at signatures: signed and unsigned
  copies both pass. `buildBetTransaction` obeys the same ceiling and runs the check on
  its own result before it returns it, so the browser cannot build a bet that the check
  would refuse. A caller can raise the ceiling on purpose for both; a check with the
  default ceiling still refuses any bet of that builder whose priority fee is above it.

Why these limits. Without a fee ceiling, a transaction of the right shape could carry a
compute-unit price that turns the network fee into the wallet's whole balance: in the
sandbox a 0.01 SOL bet was made to cost 1.000005 SOL in fee, and the program saw nothing
unusual. No program can prevent that; the check can. The floor is there because a limit
below what a bet uses makes the bet fail after its fee is paid. The heaviest bet measured
in the sandbox, a first bet whose market and position addresses already hold SOL, used at
most 39,051 units over 48 tokens; the floor of 100,000 is about 2.6 times that, and the
test `rv_client` requires at least twice.

Trading on the launchpad follows its `INTEGRATION.md`, section 3: a create-if-missing
instruction for the buyer's token account in front of every buy; real limits on every
trade (`min_tokens_out`, `min_sol_out`: the quote minus the slippage the user chose, 1%
by default, with the slippage rounded down so that the limit is never looser than
chosen); for "buy what is left" a budget of the quoted cost plus 0.01 SOL, never a
large round number. A slippage setting above 1,000 basis points (10%) is refused: a
looser limit is not a slippage choice, and a caller who has a reason for one passes the
number itself.

### 4.2 Pages added to the site

(This section is the plan from before the page was built. The built page differs in
details and in wording; `README.md` and the page itself are the current description.)

The existing token page cannot show tokens of the new launchpad: its server route knows
only the old program. So the panel lives on a new page. When the site moves to the new
launchpad on mainnet, the same panel is mounted on the normal token page.

| Route | What it shows |
|---|---|
| `/graduate` | a "Try it in 2 minutes" box, a form to launch a token on the new launchpad, and the latest launches read from the chain, each with its curve progress and the state of its market |
| `/graduate/:mint` | the token on the new launchpad: name, symbol, the short addresses of the mint and of the creator, curve progress, buy and sell on the curve, and the "Will it graduate?" panel |

"Try it in 2 minutes" says: open the page in Phantom (on a phone, tap "Open in Phantom");
switch Phantom to testnet mode, Solana devnet; get free devnet SOL (a link to
faucet.solana.com); bet on an open market, or launch a token of your own. It also says
that demo tokens are launched by the team's script, which bets on both sides of each and
sometimes buys one out, but only while no other wallet has bet on it (4.5). Demo tokens
are labelled as such wherever they are shown.

The panel shows, all read from the chain:
- the question, and under it the exact rule: "YES if the curve sells out within 7 days
  of launch. The move to Raydium is not part of the bet." (For a token created before 8
  December 2026, 17:00 UTC: 24 hours. The built page states each coin's own limit, in
  its own words: "Believers win if the curve sells out within 7 days of launch."; that
  the move to Raydium is not part of the bet stands under "Risks and limits".);
- two countdowns: "bets close in" and "result by" (on the built page: "limit ends in");
- the YES pool and the NO pool in SOL, and the room left for this wallet. A side with no
  room reads "YES side full";
- what the money says, once both sides have bets, always with the number of wallets on
  each side: "38% YES (3 wallets on YES, 5 on NO)". One person with several wallets can
  set this number (section 6), so it is never shown alone. Once betting was closed by a
  mark (`half_sold_seen` or `halt_seen`) it is hidden: nobody can bet against it any
  more;
- while the other side of the market is empty, one plain line: "No NO bets yet: if one
  arrives before betting closes, you lose your whole stake if the token does not
  graduate." (For a market with NO bets only: "No YES bets yet: if one arrives before
  betting closes, you lose your whole stake if the token graduates.");
- next to every bet, what is risked and what can be won at the current pools: "0.1 SOL
  on YES: you risk 0.1 SOL to win about 0.06 SOL", with the note that the final amount
  depends on the pools when betting closes. A bet that can win little says so in the
  same words: "you risk 0.25 SOL to win about 0.0025 SOL";
- the costs of the bet, before the wallet signs: the network fee, the rent of the
  position (returned at claim) and, for the first bet on a token, the market account
  (not returned). They are computed from the chain's rent price at that moment, never
  quoted as fixed numbers: rent on devnet is about half of mainnet's (2.7);
- the visitor's own position, for as long as it is not claimed;
- while betting is open, one line: "A buyer who forced YES now and sold straight into
  the pool would lose about 15.2 SOL. This market can hold 2 SOL." The first number is
  the `exit_loss` of 2.10. The line is not shown after betting has closed;
- bet buttons (YES 0.05, YES 0.25, NO 0.05, NO 0.25, and a custom amount). The page never
  builds a bet that would leave dust in the wallet (2.6): a "max" amount leaves at least
  a wallet's minimum, 128 x the rent price read from the chain, and a custom amount that
  would leave less is refused with a plain message before the wallet opens;
- after betting has closed: the reason, and links to the markets that are open now, so
  a shared link is never a dead end; then the result; then "Claim" for the visitor's
  own position (a winner's payout, a returned stake, or a loser's position rent, read
  from the chain: about 0.00056 SOL on devnet);
- when the network or the program refuses something, the message of 2.12 for that
  refusal. On `InsufficientFundsForRent` the page reads which account is named before
  it says anything, and on 2005 it reads the market's state first. It never sends SOL
  to a market or position address on its own;
- "Update market" when `settle` or `observe` would succeed. Anyone may press it;
- an extra, first on the cut list: when the visitor's purchase would sell the curve out
  and the market is open, "Buy and settle" puts `settle` behind the purchase in the same
  transaction. It is never offered without a market account: the purchase would fail;
- "Share on X": opens X's post window with the link to this page;
- in small print: "Devnet. New, unaudited program. Each side capped at 1 SOL. Token names
  are not unique: check the address. The creator may be betting too."

Every transaction on these pages (launch, buy, sell, bet, update, claim) is built in the
browser with the shared module and signed with the site's existing wallet connection,
which sends it to devnet itself. The server builds nothing that a visitor signs.

Reading the chain. The public devnet endpoint limits requests and would stall under
judges' traffic. So the page reads through one new server route, `POST
/api/graduate/rpc`: a pass-through to the site's own RPC (its Helius account, falling
back to the public endpoint) that accepts only read methods (`getAccountInfo`,
`getMultipleAccounts`, `getProgramAccounts` for the two programs, `getLatestBlockhash`,
`getBalance`, `getTokenAccountBalance`, `getSignatureStatuses`) and answers repeated
questions from a five-second cache. An RPC provider can show wrong numbers. It cannot
change what the wallet signs.

Changes to existing files: two route lines in `client/src/App.tsx`; one line in
`server/routes.ts` that registers the new routes; in `server/meta-inject.ts` one branch
for `/graduate/:mint` and one entry for `/graduate` (4.4). New files: the page, the
panel, `shared/gradmarket.ts`, `server/gradmarket-routes.ts`, one picture.

Launching from the page needs a link to the token's picture and description. If the
site's existing upload works without the old program, the form uses it. If not, the
token is created with an empty link, which the launchpad allows: it then has a name and a
symbol and no picture.

### 4.3 The Solana Action

A standard Action, served from `server/gradmarket-routes.ts`, for clients other than our
page. The server holds no key and signs nothing. A client that uses it trusts the server
to build the right transaction, as with every Action; our own page does not use it, and
the submission says both. A small script, `client/action-check.ts`, is to show how a
careful client works: it calls the live routes, runs `checkBetTransaction` on the answer,
and only then simulates it on devnet. It is written together with the Action routes and
does not exist yet. What the check gives such a client (4.1): the answer is a legacy
transaction with exactly one bet of this program for its wallet, its side and its
amount, nothing else that could move money, and a network fee of at most 105,000
lamports. What it cannot give: that the market is in the state the server described.
The program enforces its rules in any case.

| Route | Answer |
|---|---|
| `GET /actions.json` | the rules `/graduate/*` -> `/api/actions/graduate/*` and `/api/actions/graduate/**` -> itself |
| `GET /api/actions/graduate/:mint` | the Action's description (below) |
| `POST /api/actions/graduate/:mint/bet?side=<yes or no>&amount=<SOL>` | body `{ "account": "<wallet address>" }`; answers `{ "type": "transaction", "transaction": "<base64>", "message": "Bet 0.05 SOL on YES" }` |
| `OPTIONS` on all three | 200 with the headers below |

The `GET` answer: `type` "action"; `icon`: the absolute address of a fixed Dum.fun
picture; `title`: "Will $SYMBOL graduate?"; `description`: the exact rule ("YES if its
Dum.fun curve sells out within 7 days of launch", or 24 hours for a token created before
8 December 2026, 17:00 UTC), the short addresses of the mint and
of the creator, both pools, the time left to bet, "Result read on-chain from the
launchpad. Solana devnet."; `label`: "Bet"; and under `links.actions` four fixed buttons
(YES 0.05, YES 0.25, NO 0.05, NO 0.25 SOL), each of `type` "transaction" with its `href`
pointing at the `POST` route, plus one form with a choice of side and an amount. Buttons
that no longer fit under a cap are left out. When betting is closed the answer has
`disabled: true`, no buttons, a label that says why ("Betting closed", "Sold out - YES
won", "Not sold out - NO won", "Cancelled - stakes returned"), and a description that
points to `/graduate` for the open markets. An address with no `BondingCurve` gets a 404
with a message.

The `POST` handler checks the address and the side, reads the amount with
`parseSolAmount`, checks the rules of 2.6 so that it can give a clear message (the
program enforces them in any case), and answers with `buildBetTransaction`: one legacy
transaction with one instruction, `bet`, and no Compute Budget instruction, with the
user as fee payer and only signer and a fresh devnet blockhash. It is not signed by the
server. Errors are HTTP 4xx with
`{ "message": ... }`.

Headers on every answer of these routes, and on no other route of the site:
`Access-Control-Allow-Origin: *`; `Access-Control-Allow-Methods: GET,POST,PUT,OPTIONS`;
`Access-Control-Allow-Headers: Content-Type, Authorization, Content-Encoding,
Accept-Encoding, X-Accept-Action-Version, X-Accept-Blockchain-Ids`;
`Access-Control-Expose-Headers: X-Action-Version, X-Blockchain-Ids`;
`X-Action-Version: 2.4`; `X-Blockchain-Ids: solana:EtWTRABZaYq6iMfeYKouRu166VU2xqa1`
(devnet); `Content-Type: application/json`. They are set by hand. The package
`@solana/actions` is not added.

### 4.4 The link on X

- The site already writes a title, a description and a picture into every page it
  serves (`server/meta-inject.ts`). One more branch does it for `/graduate/:mint`: the
  title "Will $SYMBOL graduate? | Dum.fun", the exact rule as the description, and one
  fixed picture of 1200 x 630 with the question written on it. The symbol is read from
  the chain and kept for a minute.
- The picture is fixed because X keeps a card for days, so live odds in a picture would
  be stale. On Sunday's test post we look at how X draws the card. If it shows little but
  the picture, a picture with the token's symbol on it is made (it is on the cut list).
- In the X app a link opens in X's own browser, which has no wallet. The page then shows
  "Open in Phantom": a link of Phantom's own form,
  `https://phantom.app/ul/browse/<this page>?ref=<the site>`, that opens the same page in
  the wallet's browser.
- What we say: "share on X, bet from the link in a few taps" (connect, approve). Posting
  from Dum.fun's account is done by the owner.

### 4.5 The crank and the demo launcher

Two small scripts in `client/`, run with Node. Each has a devnet wallet with no rights
anywhere: the crank's holds a little SOL for network fees, the demo launcher's what its
launches and bets need, and about 86 SOL more while it buys a token out (4.6). Both only
print what they would send, unless they are started
with `--send`. Since 7 December 2026 both run on devnet that way, started by
`client/run-helpers.sh`.

`crank.ts`. A convenience: everything it sends is open to anyone, and the page has a
button for it. Every 30 seconds it:

1. reads the launchpad's `Config`;
2. lists the open markets (accounts of this program, 112 bytes, `state` 0) and reads
   their curves;
3. for each market sends `settle` if it would succeed, otherwise `observe` if it would
   set a mark. A market with bets on both sides is looked at every 5 seconds from 120
   seconds before its deadline until `settle` can record its result, which is 60 seconds
   after the deadline. (The script puts a market on this list 30 seconds early, so that
   a full pass cannot be late, and keeps one that is still open for 10 more minutes.)
   The window runs past the deadline because a hold released after the deadline, but
   before `settle`, would turn a cancelled market into a NO (2.11);
4. sends the launchpad's `migrate` for curves that are sold out and not yet migrated,
   with 400,000 compute units, and again with the fallback tier when the launchpad
   answers 6030, as the launchpad's `INTEGRATION.md` says.

It does not claim: only a position's owner can.

`demo-launcher.ts`. So that judges always find an open market. From Monday 7 December
until it stops by itself on 16 December 00:00 UTC, every 4 hours, it launches a token
named "Demo" with a running number and bets 0.05 SOL on YES and 0.05 SOL on NO. It claims
its own positions when their markets are settled. It launches nothing while the
launchpad is paused or on hold: a token created during a hold could never take a bet. Its
timer also launches nothing while a file named `demo-hold` exists in the `target` folder
next to its logs. That is a brake by hand, added on 8 December so that the first 7-day
demo token could be kept back until the page that explains the new limit was published.

What the change of 8 December (2.15) means for the demo. Betting still closes after 6
hours and a new demo token comes every 4 hours, so there is always a market open for
betting. But demo tokens launched from 8 December 17:00 UTC on (Demo 9 onwards, the first
due shortly before 18:00 UTC) have 7 days: their NO can be recorded at the earliest 7 days and
60 seconds after launch, that is from the evening of 15 December (UTC), the last day of
judging. Until then, results come only from the 24-hour tokens launched before the change,
from any token that sells out, and from markets with bets on one side only (refunded when
betting closes). Of those, Demo 3 and Demo 4 ended with the Doubters
winning: the crank recorded both on 8 December, at 13:50 and 13:53 UTC, minutes after
the upgrade. Demo 5 to Demo 8 reach their 24 hours between 8 December at about 18:07 UTC
and 9 December at about 13:48 UTC. About 6 new markets a day now wait a week for their
result instead of a day.

On some days one demo token is also bought out and its tokens sold into the pool, so the
list shows a fresh YES next to the NOs. A buy-out is a separate command with a spending
limit, never part of the timer. It decides a market: the curve sells out, so the market
ends YES. So the script's rule is: it buys out only a token it launched itself, and only
when no other wallet has a position in that token's market. It reads every position of
the market from the chain just before the purchase, checks that they add up to the
market's pools, and refuses if any belongs to another wallet. A bet that lands in the
seconds between that reading and the purchase is not seen. The rule is the script's:
the program lets anybody with about 86 SOL buy any curve out (2.10, 2.11). Demo tokens
are labelled as such on the page.

Where they run: on one PC, started by `client/run-helpers.sh`, since 7 December. On
16 December 00:00 UTC, after judging ends on 15 December, the demo launcher stops by
itself: no new demo tokens, and it no longer claims its positions. The crank is started
again whenever it stops before that moment; after it, the crank runs on only until it
stops or the PC goes off. The PC must stay on and awake. The site cannot
run them: its server sleeps when nobody visits. If the PC is off, markets are still
settled by whoever opens their page and presses "Update market", but no new demo tokens
appear. Markets launched until 16 December reach their deadline by about 23 December.
Whether the crank is still up then or not, anyone can record a result with "Update
market". The backup planned on 1 December (the same two scripts on a timer on GitHub) was
not set up.

### 4.6 What the demo shows, end to end, on devnet

1. One sentence on the problem: only one or two launches in a hundred graduate (the
   figure PumpMarket quotes for pump.fun), and on Dum.fun nobody can bet against the rest.
2. A token is launched on the new launchpad from `/graduate`.
3. Its page shows the curve and the market. Wallet B bets 0.25 SOL on YES. The pools and
   "what the money says" move.
4. The link is shared on X. The post shows the card. On a phone, wallet C taps it, opens
   the page in Phantom and bets 0.25 SOL on NO.
5. Buyers fill the curve. At half the page stops taking bets; within 30 seconds the crank
   records that on-chain, and from then on it is for good. The last purchase sells the
   curve out.
6. Within seconds the market reads "YES won". In the explorer the `settle` instruction
   shows three accounts: the market, the launchpad's curve account, the launchpad's
   settings. No oracle, and no signer other than whoever paid the network fee. B presses
   "Claim" and receives 0.5 SOL. The token moves to Raydium.
7. A second token, launched before the change of 8 December with the 24-hour limit and
   more than 24 hours earlier, never sold out: NO won, and its NO bettor claims. (A token
   with the 7-day limit cannot show a NO until 7 days and 60 seconds after its launch.)
   A third had bets on one side only: the stakes went back.
8. A caption: the forcing test's attacker ends more than 9 SOL poorer. The commands are
   in the README, not in the video.

Devnet SOL this needs: about 3 SOL to deploy the launchpad (twice that while the
deployment runs), about 1.5 SOL for this program, and for every buy-out 86 SOL at once,
of which about 67 come back when the tokens are sold in the pool. Three buy-outs are
planned (Friday's scripted run, Sunday's rehearsal, Monday's recording). Demo tokens cost
a few hundredths of a SOL each. In all about 170 devnet SOL, or 250 with buy-outs during
judging. If Raydium's devnet pool creation fails, steps 2 to 5 and the result in step 6
still work: the market needs the sell-out, not the move. A buy-out then ties up its whole
86 SOL for a week (until the launchpad re-opens the curve, seven days after the sell-out),
so only the one for the recording is done.

## 5. How the build went

Until 7 December this section held the owner's to-do list, the questions put to the owner, a
day-by-day schedule and a list of what to cut if time ran out. That was a plan, not a
description, and it is left out of the published copy.

What happened instead of that schedule:

- 1 December: this design, the program, all its tests, the review by AI agents (3.4) and
  the client code.
- 7 December: both programs deployed on devnet in Solana's new program format (SBPF v3),
  the launchpad set up there, one full scripted run (launch, bets, `observe`, a buy-out
  with `settle` in the same transaction, the move to Raydium, claims), the page in
  `web/`, and the crank and the demo launcher started with `client/run-helpers.sh`.
- 8 December: the owner changed the time limit from 24 hours to 7 days for tokens created
  from 17:00 UTC that day; older tokens keep 24 hours (2.15). The program, its tests, the
  client and the page were changed for it, and the devnet program was upgraded at
  13:44 UTC (transaction `4PnUrdcHgg3dYU5Btun1119FWcqxyjCfx6sCVJfCQaBbzoCamQ7yXaz5pDDcCLvoBCyQGzoeTz2pjTukm29wvKRa`) by the hackathon wallet, which holds
  the upgrade authority. The launchpad was not touched.
- Cut from the plan of section 4: the page inside the site's own app with server routes,
  the Solana Action, the per-coin preview card, the site's own RPC route and the backup
  timer on GitHub. Built instead: one static page that reads devnet from the browser.

The devnet builds. The launchpad's tested binary is the mainnet build, and a devnet build
made inside `bonding-curve-mainnet` would overwrite it. So the launchpad's source and its
devnet program-id keypair are copied to a folder outside it (`launchpad-devnet-build`,
next to the other two folders; neither launchpad folder is published), built there with `--features devnet`, and checked: the
result contains the bytes of `4d5n...bfYG` and of Raydium's devnet program and not those
of the mainnet ones. Before and after, the SHA-256 of
`bonding-curve-mainnet/target/deploy/dumfun.so` must be `68cfaea5...e4e9`. The same byte
check was done on this program's devnet build. Devnet no longer takes the older program
format, so on 7 December both programs were built again from unchanged source as SBPF v3
(this program: `target/deploy-v3-devnet/graduation_markets.so`, 181,296 bytes). Its hash
is not one of those in 2.14, and that file was not run in the sandbox; it was checked with
`client/devnet/check-builds.ts` and run on devnet (README.md, "How it was tested and
reviewed"). On 8 December the changed source was built again as SBPF v3 for devnet, and
that file is the one deployed by the upgrade and on devnet since: 181,400
bytes, SHA-256 `4ab43adaa3d5e6475e24034243b943219c4f174b529f776bcc0d00a9cf7d07fd` (2.14). It was not run in the sandbox either; how
the change was checked is in section 3. Since the upgrade the program's data account on devnet is 181,445 bytes
long: the file and a 45-byte header, with no spare room. A larger build would need that
account made longer first. The launchpad is initialized on devnet with a 1% fee, a 0.25 SOL migration
fee and Raydium's devnet tier `5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy`. No keypair
is ever printed or committed.

## 6. Risks, said openly

| Risk | What we do about it | What remains |
|---|---|---|
| Forcing a YES by buying the token out | 1 SOL per side; no bets once half the curve has been seen sold; the arithmetic of 2.10; tests that play the attack; the crank sends `migrate` for every sold-out curve | a buyer who wants the tokens anyway; in the last tenth of the curve a big YES bettor may push it over the line; if nobody sends `migrate` for seven days after a sell-out, the forcer gets out for the launchpad's fee twice (2.10); a hold stops forcing only if it comes before the purchase |
| A large holder bets late by selling down to half and buying back | the one-way `half_sold_seen` mark, set by the crank within 30 seconds; a test at fees of 1% and 0% | until the mark is set it costs him only the launchpad's fee twice: nothing if that fee is ever set to zero |
| Insiders: a creator knows the plan for the coin, can hold a large bag, can talk it up, bet NO and walk away. A look-alike token can borrow a famous symbol | caps limit what a market can lose to an insider to 1 SOL; positions are public; the page shows the mint's and the creator's address, and says that the team's wallets bet on demo coins; it does not warn that any creator may be betting too | YES bettors must treat a creator's promises as worth nothing |
| Late bettors know more than early ones (the weakness of every pool) | betting closes after 6 hours and at half sold | a bet in hour five is safer than one in minute five. One purchase of about 68 SOL or more that starts while at least half of the curve is unsold closes betting and decides YES in the same transaction: whoever sees it first, or orders the block, can bet YES in front of it at no risk and take part of what the earlier YES bettors would have won (2.8) |
| Nobody knows the final odds when betting: later bets change every share | the page shows the current pools, says they can change, and shows next to every bet what is risked and what can be won at the current pools (4.2) | a YES bet can end up having risked much to win little, if few people bet NO: up to 100 to 1 against it when a single bet of 0.01 SOL stands on the other side |
| Thin markets: on pump.fun only one or two launches in a hundred graduate, so NO is usually right. Fans bet YES, few bother to bet NO, and a pool has no built-in other side | a market costs nothing until somebody bets; a market with no bet at all on one side returns the stakes when betting closes; while a side is empty the panel says in one line what a bet on it would mean (4.2); the demo launcher bets 0.05 SOL on each side of every coin it launches on its 4-hour schedule, but it can also launch a coin without bets (of the demo coins, Demo 2 has bets on one side only and one of the page's two test coins has none: README.md) | the return of stakes is no protection: a market is refunded only if NOBODY bets on the other side. One bet of 0.01 SOL on the empty side makes a YES-only stake a full bet at up to 100 to 1 against it. That bet can come in the last second before the 6-hour close, when nobody can answer, or at any moment together with a deliberate close of the book, which costs its sender about 0.35 SOL at a launchpad fee of 1% from a fresh curve, 0.71 SOL at 2% and nothing at 0% (2.8). Expect bots to do this to most one-sided markets, so few will be refunded; small pools; odds that mean little when few people bet |
| A market can be filled by one person: 1 SOL on each side from eight wallets comes back in full whatever happens, and locks everybody else out. A buy and a sale around half can also close betting early, for the launchpad's fee twice. The same way one person sets "what the money says" and freezes it: 1 SOL on YES from four wallets and 0.01 SOL on NO from a fifth fills the bar 99% with YES, comes back in full whatever the result, and cost 0.355 SOL in the test at a fee of 1% | 0.25 SOL per wallet and side is a speed bump; the page shows "side full" and the open markets; the share of the money on each side is shown as a bar, with the number of wallets under each pool, and the bar is hidden once a mark has closed betting (4.2) | no cheap cure while the cap is per market; on devnet, where SOL is free, it costs a griefer nothing; the bar on the page is not many people's opinion when one well-funded person set it, and a token buyer who reads it that way is misled |
| A race at the deadline: when a curve is almost sold out as its deadline comes, a holder who bet NO can sell to keep it open, anybody who bet YES can buy to close it, and either can bid up network fees: every trade on the launchpad locks the same fee account. The launchpad's admin can do what the seller does with a fee change in front of the purchase (2.11) | each side can lose at most 1 SOL; these are ordinary trades at the curve's price | the last minute can be decided by who trades last; `observe` sees none of it, so no mark and no cancellation follows |
| Dum.fun's own keys can pause the launchpad or hold graduations, and the admin sets the launchpad's fee | a halt cancels a market that would end NO and closes its betting; a YES always counts; on mainnet key holders do not bet; pauses and holds are public; the crank sends `observe` within 30 seconds of a halt and `settle` 60 seconds after each deadline | a key holder who bets can cancel a market he is about to lose; a hold that is still up at a deadline and is released before anybody sent `observe` while it was up, or `settle` after the deadline, makes a NO, so a crank that is down during such a hold is enough (2.11); the guardian alone can renew a hold again and again, and while it lasts no new token gets a market (2.5); the admin can change the fee in front of a completing purchase (2.11); a halt just after the deadline cancels a NO that was fairly won (2.9); with the 7-day limit one hold of 3 days no longer covers a token's whole limit, and a pause or a recorded graduation hold anywhere in the 7 days turns a would-be NO into a refund, so refunds are more likely (2.15) |
| The cluster stands still across a token's deadline | nothing can be done in the program: it reads only the launchpad's record of when the curve sold out | an outage acts as a halt nobody can show. No purchase can land, the clock jumps forward, and the market ends NO. YES bettors of such a market lose a chance the rules promised them (2.9) |
| The team's demo launcher bets on demo markets and can buy a demo token out, which decides its market | it buys out only its own tokens in whose market no other wallet has a position, read from the chain just before the purchase; demo tokens are labelled; the page's "Risks and limits" says what the script does (4.5) | the rule is the script's, not the program's; a bet that lands in the seconds between the script's reading and its purchase is decided by the buy-out |
| Whoever can replace the launchpad program decides every result | on mainnet that authority is to be a multisig | this trust cannot be removed while the launchpad can be upgraded |
| New, unaudited program holding SOL | 2 SOL per market at most; small code (four instructions, no token program); sandbox tests against the real launchpad and real Raydium; one review by AI agents, each finding checked a second time, which found no defect in the program (3.4) | no outside audit; on devnet the hackathon wallet can replace both programs and so take every stake or decide any result. On 8 December it used exactly that power to change the time limit (2.15) |
| Devnet only | said on the page, in the video and in the submission | devnet SOL is worth nothing, so nobody has yet risked money on these rules. Before mainnet: an outside review, the launchpad live on mainnet, a way to return stakes if a market can never be settled, and legal advice, because betting for money is regulated in many countries |
| If the launchpad were ever replaced by a version with another account layout, open markets could not be settled | the launchpad is final; on devnet this program can still be replaced (it was, on 8 December, for a rule change: 2.15) | a time-out that returns stakes is needed before mainnet |
| The network's rent price changes while a market lives | a market keeps the rent of its account at 6,960 lamports per byte, the highest price so far; stakes and payouts never depend on the lamport balance; tests at 1,000, 2,575, 5,080, 6,960, 7,500 and 10,000, rising and falling | a fall needs nothing. Above 6,960 the last paying claim of an older market waits until somebody sends the market the missing lamports: at most 240 x (new price - 6,960), which is 129,600 lamports (0.00013 SOL) at 7,500 per byte. After any rise a wallet that already has a position cannot add to it until the position gets its missing rent. After a rise of about 70% or more, a losing claim into an empty wallet waits until that wallet holds a wallet's minimum (2.4). The page does none of these top-ups and does not name the account that needs one: it shows every `InsufficientFundsForRent` as the wallet-dust message of a bet |
| SOL sent to the wrong address | the page never sends SOL to a market or position address on its own; 2.4 says exactly where a stranger's SOL ends up | SOL sent to an address that can no longer become a market or a position is locked for good. Only its sender loses |
| A bet that leaves dust in the wallet is refused by the network, and the fee is lost | the page never builds such a bet: it refuses one that would leave less than a wallet's minimum, with a plain message, before the wallet is asked to sign | a bet built by hand or by another client can still meet it (2.6) |
| Buttons inside the X feed no longer exist | "Share on X" and "Open in Phantom" on the page | a few taps more than the first idea; the preview card and the Action for other clients were planned and not built |
| Judges arrive days after the deadline | the demo launcher runs until it stops by itself on 16 December 00:00 UTC, after judging ends on 15 December, and until then the crank is started again whenever it stops; there is always a demo market open for betting; the launch form lets a judge start his own market | it depends on one PC staying on (the planned backup timer on GitHub was not set up); a judge needs a devnet wallet and devnet SOL, and the faucet has limits; demo markets launched from 8 December 17:00 UTC have 7 days, so none of them can end NO before the evening of 15 December (UTC), the last day of judging: until then results come only from the 24-hour demo tokens launched before the change, from tokens that sell out and from markets with bets on one side only, which are refunded when betting closes (4.5); markets launched until 16 December reach their deadline by about 23 December, and once the crank is down their results are recorded only if somebody presses "Update market" |
| The public devnet RPC limits requests | the page asks three things every 15 seconds and keeps what it read last when the endpoint refuses; another devnet RPC can be named with `?rpc=` | a visitor may see "Network busy" for a while; an RPC provider can show wrong numbers, though it cannot change what a wallet signs |
| Old code in the same site: the old database-backed markets sit next to the new ones, and other unfinished features are switched off | the new page is separate, at `/graduate/`, and says that it runs on the new launchpad contract | publishing the site also publishes switched-off code; visitors may still mix the two kinds of market up |
| Only work done during the hackathon is scored | the submission lists exactly what is new (1.6); the web code is in the repository | the launchpad itself earns no points |
| Seven days, one builder | the program, its tests, the review and the client code were finished on 1 December; the devnet deployment and the page followed on 7 December; the time limit was changed on 8 December by an upgrade (2.15) | the page was finished one day before the deadline: when this was written, no bet had been signed in a real wallet app, only by test keys (README.md, "Not yet tested") |
