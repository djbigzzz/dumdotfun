# client/ - the TypeScript side of "Will it graduate?"

Everything here runs with Node 22.18 or newer (it runs `.ts` files directly; we used 24.12) and needs only
`@solana/web3.js` (and `typescript` for the type check). The design is in `../DESIGN.md`.

**Safety rule of every script:** without `--send` a script only prints the transactions it
would send. (The one exception is `run-helpers.sh`: it is made to send and passes `--send`
itself; `HELPERS_DRY=1` makes it a dry run.) With `--send` it first asks the RPC for the cluster's genesis hash and refuses
anything that is not Solana devnet (`EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG`). The
RPC address and every keypair path come from arguments or from `.env` (see `.env.example`).
No script prints a wallet's secret key (`devnet/upload-program.ts` prints the seed of its
throwaway upload buffer so that a stopped upload can go on; that seed alone cannot change a
program). Every amount is a whole number of lamports (a `bigint`).

## What each file is

| File | What it is |
|---|---|
| `gradmarket.ts` | The one shared module (DESIGN.md 4.1): addresses, account decoders, curve and payout arithmetic, every instruction of both programs, the bet transaction and its check. The website uses this file unchanged. |
| `crank.ts` | The crank (DESIGN.md 4.5). Every 30 s it reads the launchpad's settings and every open market and sends `settle` when it would succeed, otherwise `observe` when it would record a mark. Markets with bets on both sides are looked at every 5 s from 2 minutes before their deadline until they can be settled. It sends `migrate` for sold-out curves (400,000 compute units; again with the fallback fee tier if the launchpad answers 6030). It never claims. |
| `demo-launcher.ts` | Launches a token "Demo N" every 4 hours (its window: 6 December to 16 December 00:00 UTC) and bets 0.05 SOL on YES and on NO in the same transaction; claims its own settled positions. `--launch-now` launches one at once, and only with it `--name` and `--symbol` give that one token a name and a symbol of its own (the scheduled launches keep "Demo N" and DEMO); `--uri` is the metadata link of the tokens it launches; `--no-bets` launches without the two bets (for a market that only others bet on). `--buy-out MINT --max-cost SOL` buys out one of its own demo tokens, migrates it and sells the tokens into the new pool. **It buys a demo token out only if no wallet but its own has a bet on that token, which it checks on the chain just before; otherwise it refuses and names the other wallet.** (A bet that lands in the few seconds between that check and the purchase cannot be ruled out.) |
| `run-helpers.sh`, `start-helpers.cmd` | Keep the crank and the demo launcher running until the end of judging, restart them if they stop, and write their output to `../target/`. See "Keep it running through judging" below. |
| `devnet/check-builds.ts` | Run before any deployment. Prints size and SHA-256 of the two `.so` files and proves from their bytes that they hold the devnet program ids and addresses and none of the mainnet/default ones. Also refuses a build older than its source, and a launchpad source that is not the frozen 0.4.3 one. It needs the launchpad's folders, which are not published (see "Dry runs"). `--deployed` compares what is on devnet with the files. |
| `devnet/upload-program.ts` | Deploys or upgrades a program file on devnet with `@solana/web3.js` alone. It exists because Solana CLI 3.1.5 cannot read SBPF v3 files, and devnet takes nothing older since early December 2026. |
| `devnet/initialize-launchpad.ts` | The launchpad's `initialize` on devnet: 1% fee, 0.25 SOL migration fee, Raydium devnet fee tier 0, signed by the upgrade authority. It first checks that the deployed program is the checked file. |
| `devnet/scripted-run.ts` | The demo of DESIGN.md 4.6 as a script: launch, purchases, bets from several wallets, observe at half, buy-out with settle, migrate, claims, sale into the pool, every balance printed. Its buy-out follows the same rule as the demo launcher's, with the run's own bettor wallets allowed. `--name` and `--symbol` name the token; `--leave-unclaimed ADDRESS` leaves one bettor's claim for later (to try a Claim button). |
| `devnet/bet.ts` | One bet from one wallet (`--mint`, `--side yes\|no`, `--amount SOL`), sent only if the program's rules would take it now. |
| `devnet/claim.ts` | Claims every settled position of one wallet (`--keypair`; `--wallet ADDRESS` for a dry run). Finishes a run that stopped before its claims. |
| `devnet/trade.ts` | One purchase on a curve (`--buy SOL` or `--buy-past-half`) or the sale of all of a wallet's tokens back into the curve (`--sell-all`), with a slippage limit. |
| `lib/` | The scripts' decisions as pure functions (given these accounts and this clock, what would be sent), plus reading, printing and sending. `lib/raydium.ts` sells into a Raydium pool (checked against real Raydium in the sandbox, see `golden/raydium.json`); `lib/costs.ts` prices rent and fees. |
| `test/` | The tests (`node --test`), including `test/rv_gradmarket.test.ts`, the tests the review (by AI agents) wrote for `gradmarket.ts`. |
| `golden/` | Account bytes, instructions and outcomes recorded in the sandbox with the real programs (`../tests-svm/tests/golden.rs`), among them real sales into Raydium pools (`raydium.json`) and the scripts' transactions with the compute units they used (`shapes.json`). Each file says in its `observed` and `specified` fields which values the sandbox observed and which are rules the Rust only restates. The tests check the module and the scripts against them. |
| `fixtures/crank-offline-snapshot.json` | Golden accounts for a dry run of the crank without any network. |

## Rules the module keeps for whoever calls it

- **Slippage.** `minOut` takes at most 1,000 basis points (10%). A purchase or sale with a
  looser limit has to be given its limit as an explicit number, by a caller who knows why it
  needs one; a limit of 0 (none at all) also needs `allowNoLimit: true`.
- **Bet transactions.** `buildBetTransaction` and `checkBetTransaction` take a compute-unit
  limit only from 100,000 to 1,400,000 (no bet runs below 100,000) and a priority fee only up
  to 100,000 lamports (0.0001 SOL) unless `maxPriorityFeeLamports` raises it on purpose; the
  builder refuses whatever the check would refuse.
- **Text.** A name, symbol or link with a broken character (half of an emoji, as a length
  limit in an input box can leave) is refused, never silently repaired.

## What the scripts assume

- **Compute units**, measured in the sandbox (`golden/shapes.json`) and set to the largest use
  times 1.5, rounded up to the next 50,000: a demo launch (create_token and two bets) 300,000
  (it used at most 170,642), a buy-out (buy what is left and settle) 100,000 (at most 63,941),
  `migrate` 400,000 as the launchpad's own integration notes ask (at most 155,481). On devnet
  (7 December 2026) the same transactions used: create_token alone 103,573, a purchase 44,616,
  a bet 30,125, observe 4,411, the buy-out with settle 45,352, `migrate` with the real devnet
  Raydium 153,895, a claim 4,979, the sale into the pool 36,868. All well inside the limits.
- **Rent.** Funding estimates (what each wallet needs) are computed from the rent price the
  cluster's Rent sysvar reports whenever a script reads a cluster. Devnet charges about 2,575
  lamports per byte, about half of mainnet's 5,080 (1 December 2026). Without a cluster (a dry
  run with no RPC, or an offline snapshot) a script assumes 6,960 lamports per byte and prints
  that it did, so its estimate is too high rather than too low. On devnet the model was exact:
  a launch cost 0.01497483 SOL plus the network fee, a first bet 0.002234175 SOL besides the
  stake and the fee, both to the lamport what `lib/costs.ts` predicts.
- **Failures.** When a transaction fails, the scripts print the program's log lines (for an
  on-chain failure they are read back from the stored transaction) before they stop.

## Tests

```
npm install --ignore-scripts
npm test
npx tsc --noEmit
```

`test/rv_gradmarket.test.ts` also compares the module with corner cases computed by the Rust
(`../tests-svm/tests/rv_client.rs` writes them; until then that one test is skipped) and writes
the bet transactions the check accepted for `rv_client.rs` to send in the sandbox. The full
order: `cargo test --test rv_client` in `../tests-svm`, `npm test` here, `cargo test --test
rv_client` again.

## Dry runs (send nothing)

Without network, from golden accounts (sandbox program ids):

```
node crank.ts --once --snapshot fixtures/crank-offline-snapshot.json --cluster default
node demo-launcher.ts --snapshot fixtures/crank-offline-snapshot.json --cluster default --launch-now
node devnet/scripted-run.ts
node devnet/initialize-launchpad.ts
```

`node devnet/check-builds.ts` sends nothing either, but it needs built program files and the
launchpad's two folders next to this one: `../bonding-curve-mainnet` (its source and tested
build) and `../launchpad-devnet-build` (its devnet build). They belong to the launchpad's code
base, which existed before the hackathon and is not published. Without them it prints REFUSED.

Against devnet (reads only; put the RPC address in `.env` or pass `--rpc URL`):

```
node --env-file-if-exists=.env crank.ts --once
node --env-file-if-exists=.env demo-launcher.ts
node --env-file-if-exists=.env devnet/scripted-run.ts
node --env-file-if-exists=.env devnet/initialize-launchpad.ts
```

Each script has `--help`.

## Devnet: deployed and run (7 December 2026)

Both programs are on devnet: the launchpad at `4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG`
(initialized: 1% fee, 0.25 SOL migration fee, Raydium devnet fee tier
`5MxLgy9oPdTC3YgkiePHqr3EoCRD9uLVYRQS2ANAs7wy`) and graduation_markets at
`7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ`. Both are SBPF v3 builds, because devnet takes
nothing older since early December 2026. The whole scripted run (launch, purchases, four
bettors, observe, buy-out with settle, `migrate` into the real devnet Raydium, claims, sale
into the pool) went through on devnet on the first try.

**Upgraded on 8 December 2026.** The owner changed the time limit from 24 hours to 7 days
for tokens created from 8 December 2026, 17:00:00 UTC; older tokens keep 24 hours
(DESIGN.md 2.15). The markets program on devnet was replaced at 13:44 UTC with the steps
under "Deploying again" (transaction
`4PnUrdcHgg3dYU5Btun1119FWcqxyjCfx6sCVJfCQaBbzoCamQ7yXaz5pDDcCLvoBCyQGzoeTz2pjTukm29wvKRa`),
and `check-builds.ts --deployed` then ended with OK. The launchpad was not touched. Two
things to know before any later upgrade: `check-builds.ts` must be given the file with
`--program-so` (its default is the older-format build, which devnet no longer takes), and
since this upgrade the program's data account is exactly as long as the file, so a larger
file needs that account made longer first (`upload-program.ts` does not do that).

`.env` (see `.env.example`) holds the RPC address and the keypair paths. The scripts that sign
for the demo use the demo wallet as the runner of the scripted run too, so that every demo
token has the same creator and the page can find them all.

### Deploying again (only with the owner's yes)

These steps need the launchpad's unpublished folders named under "Dry runs". They are kept
here as the record of how the deployment was done.

Run from the `graduation-markets` folder unless a step says `client`. `<deployer>` is the path
of the hackathon wallet's keypair file; it is the upgrade authority of both programs.

- The launchpad's program-id keypair is `../bonding-curve-mainnet/target/deploy/dumfun-devnet-keypair.json`.
  The file in `../launchpad-devnet-build/target/deploy/` is a throwaway with another address.
- Program files are uploaded with `client/devnet/upload-program.ts`, **not** with
  `solana program deploy`: Solana CLI 3.1.5 cannot read SBPF v3 files. The CLI still works for
  balances, transfers and reading accounts.
- The v3 files: `../launchpad-devnet-build/target/deploy-v3/dumfun.so` and
  `target/deploy-v3-devnet/graduation_markets.so`.

```
node client/devnet/check-builds.ts --launchpad-so ../launchpad-devnet-build/target/deploy-v3/dumfun.so --program-so target/deploy-v3-devnet/graduation_markets.so
node client/devnet/upload-program.ts --so <file.so> --program-id <address> --payer <deployer> --upgrade            # dry run first
node client/devnet/upload-program.ts --so <file.so> --program-id <address> --payer <deployer> --upgrade --send
cd client
node --env-file-if-exists=.env devnet/check-builds.ts --deployed --launchpad-so ../../launchpad-devnet-build/target/deploy-v3/dumfun.so --program-so ../target/deploy-v3-devnet/graduation_markets.so   # must end with OK
```

A first deployment (a new address) takes `--program-keypair <file>` instead of
`--program-id` and no `--upgrade`.

### The demo, step by step (from the `client` folder)

```
node --env-file-if-exists=.env devnet/scripted-run.ts                                   # dry run: the SOL each wallet needs
node --env-file-if-exists=.env devnet/scripted-run.ts --send --max-cost 90 --name "Demo 1" --symbol DEMO --leave-unclaimed <bettor address>
node --env-file-if-exists=.env crank.ts --once                                          # dry run
node --env-file-if-exists=.env crank.ts --once --send
node --env-file-if-exists=.env demo-launcher.ts --launch-now                            # dry run
node --env-file-if-exists=.env demo-launcher.ts --launch-now --send
node --env-file-if-exists=.env devnet/bet.ts --keypair <bettor file> --mint <mint> --side yes --amount 0.05
node --env-file-if-exists=.env devnet/claim.ts --keypair <bettor file>
```

The scripted run needs about 86 SOL in the runner wallet at once and gives most of it back
when it sells into the pool: on 7 December it cost the runner 18.7 SOL in all (90 in,
71.3 left).

### Keep it running through judging (until 15 December)

`run-helpers.sh` keeps two things going through judging: new demo coins stop on 16 December
00:00 UTC; the crank is started again whenever it stops before that moment, and after it a
crank that is still running runs on until it stops, is stopped with `--stop`, or the PC
goes off. The crank settles, marks
and migrates for everyone, every 30 seconds. The demo launcher looks every 15 minutes whether
a new "Demo N" is due (one every 4 hours, 0.05 SOL on each side) and claims its own settled
bets. Each is started again if it stops before 16 December 00:00 UTC. Demo tokens launched
from 8 December 17:00 UTC have 7 days, so those launched until 16 December reach their
deadline by about 23 December: after 16 December the demo wallet's bets on them are claimed
only by hand (`devnet/claim.ts`), and the crank records their results only while it is
still up. While a file named `demo-hold` exists in `../target/`, the launcher's timer
launches nothing (claims still go out, and `--launch-now` still launches); delete the file
to let it launch again. Their output goes to
`../target/crank.log` and `../target/demo-launcher.log` (git ignores that folder). Only one
copy runs at a time.

```
bash run-helpers.sh            # start (Git Bash, in the client folder); keeps running until stopped
bash run-helpers.sh --status   # is it running?
bash run-helpers.sh --stop     # stop both
HELPERS_DRY=1 bash run-helpers.sh   # try it out: both scripts as dry runs, nothing is sent
```

On Windows, double-clicking `start-helpers.cmd` starts the same thing in the background. While
it runs, the script asks Windows not to fall asleep from idleness (no setting is changed).
That request is no guarantee: on 7 December the PC still went into standby with the screen
off, and the helpers kept working (it was on mains power). A closed lid or a PC on battery
can stop them. After a restart of the PC the helpers are gone and must be started again. They were started this way on 7 December 2026 at 15:48 UTC. The PC went off during the following night, which stopped them at about 23:22 UTC; they were started again on 8 December at 09:41 UTC.

The two loops inside it are simply these, and can also be run by hand, each in its own window:

```
while true; do node --env-file-if-exists=.env crank.ts --send >> ../target/crank.log 2>&1; sleep 30; done
```

```
while true; do node --env-file-if-exists=.env demo-launcher.ts --send >> ../target/demo-launcher.log 2>&1; sleep 900; done
```

Stop hand-started loops with Ctrl+C. The crank wallet pays 0.000005 SOL per transaction; the demo wallet
about 0.12 SOL per launch, of which the 0.1 SOL of bets comes back once the market settles.
