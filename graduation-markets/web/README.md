# web/ - the page of "Will it graduate?"

One page that a visitor opens in a wallet's browser. It reads Solana **devnet** directly,
shows today's coin with its "Believers vs Doubters" market, lists every launch, and lets a
visitor launch a coin, buy, sell, bet, update a market and claim. Every transaction is
built with `../client/gradmarket.ts` (imported, not copied), signed by the visitor's wallet
and sent to devnet by the page itself.

The build output is a plain folder of static files with relative paths. It works from any
address, for example `djbigzzz.github.io/dumdotfun/` or `dum.fun/graduate/`, and needs no
server rules: the page's own routes live after the `#` (`#/` and `#/coin/<mint>`).

## Build and look at it

```
npm install --ignore-scripts
npm run build        # writes dist/
npm run serve        # serves dist at http://127.0.0.1:4173/graduate/
```

`npm run preview` does the same with Vite's own preview server at
`http://localhost:4173/graduate/`. `npm run dev` is the development server.

## Put it on the site

Copy everything inside `dist/` (`index.html` and the `assets` folder) into the site's
`client/public/graduate/` folder and publish the site. The page is then at `/graduate/`.
After every new build, replace the old files: the file names in `assets` change.

The same three files (`index.html` and the two files in `assets`) are also at the top of
the branch `gh-pages` of this repository, which GitHub serves at
https://djbigzzz.github.io/dumdotfun/. After a new build, replace them there as well.

## Checks

```
npm test                          # the page's decisions against ../client/golden
npx tsc --noEmit                  # type check
node tools/simulate-on-devnet.ts  # sends nothing: asks devnet whether the page's transactions would be accepted
node tools/devnet-e2e.ts --step read --mint <coin>   # the panel's numbers next to the chain's, to the lamport
```

`npm test` loads `../client/gradmarket.ts`, which needs the client's packages: run
`npm ci --ignore-scripts` in `../client` first.

`tools/devnet-e2e.ts` runs launch, buy, sell, bet, claim and update through the page's own
code with a test key file from `../keys` (`--wallet bettor-1` .. `bettor-4`). It signs only
with the team's four devnet test wallets, whose key files are not published, so outside the
team only `--step read` can be run. Without `--send` it only simulates. With `--send` it
sends on devnet and then compares what the page said with what the transaction did. It
never prints a key.

## How it is put together

| Folder | What is in it |
|---|---|
| `src/logic/` | Everything that decides or computes, as plain TypeScript without React: what the panel shows, which button is allowed, what a bet returns and costs, which transaction to build, every error as a sentence. Tested in `test/`. |
| `src/chain/` | Reading devnet (three requests every 15 seconds, with retries), the wallets (Phantom, Solflare, Backpack), signing and sending. |
| `src/ui/` | The React components. They draw what `src/logic/` decided. |
| `test/` | Tests with Node's own test runner, against the account bytes in `../client/golden`. |
| `tools/` | `simulate-on-devnet.ts` and `devnet-e2e.ts`, see above. |

## Two things in the page's address

- `?rpc=<https address>` reads and sends through another RPC. The page checks that it is
  Solana devnet and refuses any other cluster, and it shows a notice naming that RPC
  for as long as it is used. Links the page copies or shares never carry `rpc=`.
- `?burner=<name>` gives a test wallet for local testing. It exists only when the page
  itself runs on `localhost` or `127.0.0.1`: its key is made in the browser and kept in
  that browser's storage. On any other host the page ignores `burner`.

## What it never does

It never sends anything to a cluster other than devnet. It never asks a wallet to send:
the wallet only signs. It never shows made-up numbers: when devnet cannot be read it says
"network busy, retrying" and keeps what it read last. Amounts of SOL and tokens are shown
exactly, to the last decimal, except on lines that say "about" or "at least": those may
be rounded down. It never asks a wallet to sign before it has read that wallet's balance. Once a transaction has left the page, it
never says "try again": it keeps looking for it, and if the network stays too busy it says
"sent" with a link to check.
