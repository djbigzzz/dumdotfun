// The transactions the page asks a wallet to sign, the sentences for refusals, and links.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Keypair, PublicKey, SystemProgram, Transaction } from '@solana/web3.js';
import * as gm from '../../client/gradmarket.ts';
import { buildBetAction, buildBuyAction, buildClaimAction, buildLaunchAction, buildSellAction, buildUpdateAction, checkBet } from '../src/logic/actions.ts';
import type { BetParams, Blockhash } from '../src/logic/actions.ts';
import { CLUSTER, DEFAULT_RPC_URL } from '../src/logic/config.ts';
import { explainCustomError, explainThrown, explainTransactionError } from '../src/logic/errors.ts';
import { burnerNameFrom, coinHash, coinUrl, customRpcHost, explorerAddressUrl, explorerTxUrl, isAddress, parseRoute, phantomBrowseUrl, rpcUrlFrom, tweetUrl } from '../src/logic/links.ts';

const WALLET = '2i2ddwzic2UjPud7EdWcSZWZbpqeAq22BTMxgxAtM4LF';
const MINT = 'C3LQLX918oRUnKrXopqug3mRoxwaaSw4mqJc9ZELvu79';
const RECENT: Blockhash = { blockhash: 'EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG', lastValidBlockHeight: 123_456 };
const GM_PROGRAM = '7zgeYxuMog3dNLRbExymoLusNSc5wpdrwf7fVtww35GJ';
const LAUNCHPAD = '4d5nHz9mVRRrsE2ACX7BHQsEViJ2DFEciPQUEc54bfYG';

function ixJson(ix: { programId: PublicKey; keys: { pubkey: PublicKey; isSigner: boolean; isWritable: boolean }[]; data: Uint8Array }): unknown {
  return {
    programId: ix.programId.toBase58(),
    keys: ix.keys.map((k) => ({ pubkey: k.pubkey.toBase58(), isSigner: k.isSigner, isWritable: k.isWritable })),
    data: Array.from(ix.data),
  };
}

test('the page is built for devnet: the two program ids', () => {
  assert.equal(CLUSTER, 'devnet');
  assert.equal(gm.graduationMarketsProgramId(CLUSTER).toBase58(), GM_PROGRAM);
  assert.equal(gm.launchpadProgramId(CLUSTER).toBase58(), LAUNCHPAD);
});

test('a bet transaction holds exactly one bet and passes the check; anything else fails it', () => {
  const params: BetParams = { wallet: WALLET, mint: MINT, side: gm.SIDE_YES, amount: 50_000_000n };
  const action = buildBetAction(params, RECENT);
  assert.deepEqual(action.programs, [GM_PROGRAM]);
  assert.equal(action.what, 'bet 0.05 SOL');
  const tx = action.transaction;
  assert.equal(tx.feePayer?.toBase58(), WALLET);
  assert.equal(tx.recentBlockhash, RECENT.blockhash);
  assert.equal(tx.lastValidBlockHeight, RECENT.lastValidBlockHeight);
  assert.equal(tx.instructions.length, 1);
  assert.deepEqual(ixJson(tx.instructions[0]!), ixJson(gm.buildBetInstruction({ cluster: 'devnet', bettor: WALLET, mint: MINT, side: 1, amount: 50_000_000n })));
  assert.deepEqual(checkBet(tx, params, RECENT.blockhash), { ok: true });

  // The same transaction is not the bet of another amount, side, coin, wallet or blockhash.
  assert.equal(checkBet(tx, { ...params, amount: 50_000_001n }, RECENT.blockhash).ok, false);
  assert.equal(checkBet(tx, { ...params, side: gm.SIDE_NO }, RECENT.blockhash).ok, false);
  assert.equal(checkBet(tx, { ...params, mint: gm.WELL_KNOWN.wsolMint }, RECENT.blockhash).ok, false);
  assert.equal(checkBet(tx, { ...params, wallet: MINT }, RECENT.blockhash).ok, false);
  assert.equal(checkBet(tx, params, '11111111111111111111111111111111').ok, false);

  // A bet with one more instruction (a transfer to somebody) is refused.
  const padded = new Transaction();
  padded.feePayer = new PublicKey(WALLET);
  padded.recentBlockhash = RECENT.blockhash;
  padded.add(tx.instructions[0]!);
  padded.add(SystemProgram.transfer({ fromPubkey: new PublicKey(WALLET), toPubkey: new PublicKey(MINT), lamports: 1 }));
  assert.equal(checkBet(padded, params, RECENT.blockhash).ok, false);

  // Amounts the program always refuses are never built.
  assert.throws(() => buildBetAction({ ...params, amount: 9_999_999n }, RECENT));
  assert.throws(() => buildBetAction({ ...params, amount: 250_000_001n }, RECENT));
  assert.throws(() => buildBetAction({ ...params, side: 3 as gm.Side }, RECENT));
});

test('update, claim, buy, sell and launch use exactly gradmarket\'s instructions, with the wallet as fee payer', () => {
  const settle = buildUpdateAction(WALLET, MINT, 'settle', RECENT);
  assert.deepEqual(settle.transaction.instructions.map(ixJson), [ixJson(gm.buildSettleInstruction({ cluster: 'devnet', mint: MINT }))]);
  assert.deepEqual(settle.programs, [GM_PROGRAM]);
  const observe = buildUpdateAction(WALLET, MINT, 'observe', RECENT);
  assert.deepEqual(observe.transaction.instructions.map(ixJson), [ixJson(gm.buildObserveInstruction({ cluster: 'devnet', mint: MINT }))]);

  const claim = buildClaimAction(WALLET, MINT, RECENT);
  assert.deepEqual(claim.transaction.instructions.map(ixJson), [ixJson(gm.buildClaimInstruction({ cluster: 'devnet', mint: MINT, owner: WALLET }))]);

  const buy = buildBuyAction(WALLET, MINT, 100_000_000n, 3_000_000_000n, RECENT);
  assert.deepEqual(buy.transaction.instructions.map(ixJson), gm.buildBuyInstructions({ cluster: 'devnet', buyer: WALLET, mint: MINT, solIn: 100_000_000n, minTokensOut: 3_000_000_000n }).map(ixJson));
  assert.deepEqual(buy.programs, [gm.WELL_KNOWN.associatedTokenProgram, LAUNCHPAD]);
  assert.throws(() => buildBuyAction(WALLET, MINT, 100_000_000n, 0n, RECENT), /real slippage limit/);

  const sell = buildSellAction(WALLET, MINT, 5_000_000n, 1_000n, RECENT);
  assert.deepEqual(sell.transaction.instructions.map(ixJson), [ixJson(gm.buildSellInstruction({ cluster: 'devnet', seller: WALLET, mint: MINT, tokensIn: 5_000_000n, minSolOut: 1_000n }))]);
  assert.throws(() => buildSellAction(WALLET, MINT, 5_000_000n, 0n, RECENT), /real slippage limit/);

  const mint = Keypair.generate();
  const launch = buildLaunchAction(WALLET, mint.publicKey.toBase58(), 'My coin', 'MINE', '', RECENT);
  assert.deepEqual(launch.programs, [gm.WELL_KNOWN.computeBudgetProgram, LAUNCHPAD]);
  assert.deepEqual(ixJson(launch.transaction.instructions[1]!), ixJson(gm.buildCreateTokenInstruction({ cluster: 'devnet', creator: WALLET, mint: mint.publicKey.toBase58(), name: 'My coin', symbol: 'MINE', uri: '' })));
  // The launch needs two signatures: the wallet (fee payer) and the new mint.
  const message = launch.transaction.compileMessage();
  assert.equal(message.header.numRequiredSignatures, 2);
  assert.equal(message.accountKeys[0]?.toBase58(), WALLET);
  for (const action of [settle, observe, claim, buy, sell, launch]) {
    assert.equal(action.transaction.feePayer?.toBase58(), WALLET);
    assert.equal(action.transaction.recentBlockhash, RECENT.blockhash);
  }
  // One signature for everything else.
  for (const action of [settle, observe, claim, buy, sell]) assert.equal(action.transaction.compileMessage().header.numRequiredSignatures, 1);
});

test('every refusal is a sentence', () => {
  assert.equal(explainCustomError(GM_PROGRAM, 6009), 'This side would go above 1 SOL; bet less.');
  assert.equal(explainCustomError(GM_PROGRAM, 6005), 'Betting closed 6 hours after launch.');
  assert.equal(explainCustomError(GM_PROGRAM, 6013), 'There is nothing new to record for this market.');
  assert.equal(explainCustomError(GM_PROGRAM, 3012), 'There is no such market or position.');
  assert.match(explainCustomError(GM_PROGRAM, 1), /does not have enough SOL/);
  assert.match(explainCustomError(GM_PROGRAM, 9999), /error 9999/);
  assert.match(explainCustomError(LAUNCHPAD, 6012), /price moved more than your limit/);
  assert.equal(explainCustomError(LAUNCHPAD, 6013), 'The curve is sold out.');
  assert.match(explainCustomError(LAUNCHPAD, 6028), /Graduations are on hold/);
  assert.match(explainCustomError(gm.WELL_KNOWN.systemProgram, 1), /does not have enough SOL/);
  // Every code of the program's own table has a sentence.
  for (const code of Object.keys(gm.GRADUATION_MARKETS_ERRORS)) {
    const text = explainCustomError(GM_PROGRAM, Number(code));
    assert.ok(/^[A-Z].*[.!?]$/.test(text), code);
  }

  const buyPrograms = [gm.WELL_KNOWN.associatedTokenProgram, LAUNCHPAD];
  assert.match(explainTransactionError({ InstructionError: [1, { Custom: 6012 }] }, buyPrograms), /price moved/);
  assert.equal(explainTransactionError({ InstructionError: [0, { Custom: 6006 }] }, [GM_PROGRAM]), 'More than half of the curve has been sold: betting is closed.');
  assert.match(explainTransactionError({ InsufficientFundsForRent: { account_index: 0 } }, [GM_PROGRAM]), /crumbs of SOL/);
  assert.match(explainTransactionError('BlockhashNotFound', []), /expired/);
  assert.match(explainTransactionError({ InstructionError: [0, 'ComputationalBudgetExceeded'] }, [LAUNCHPAD]), /computing budget/);
  assert.match(explainTransactionError(42, []), /refused the transaction/);

  const simulation = 'Simulation failed. \nMessage: Transaction simulation failed: Error processing Instruction 0: custom program error: 0x1779. ';
  assert.equal(explainThrown(new Error(simulation), [GM_PROGRAM]), 'This side would go above 1 SOL; bet less.');
  assert.equal(explainThrown({ code: 4001, message: 'User rejected the request.' }, []), 'You cancelled in the wallet. Nothing was sent.');
  assert.equal(explainThrown(new Error('User rejected the request.'), []), 'You cancelled in the wallet. Nothing was sent.');
  assert.match(explainThrown(new Error('429 Too Many Requests'), []), /network is busy/);
  assert.match(explainThrown(new TypeError('Failed to fetch'), []), /network is busy/);
  assert.match(explainThrown(new Error('Attempt to debit an account but found no record of a prior credit.'), []), /no devnet SOL yet/);
  assert.match(explainThrown(new Error('something odd'), []), /^That did not work: Something odd\./);
  assert.match(explainThrown(undefined, []), /cannot say why/);
  assert.match(explainThrown({ message: 'x', logs: ['Program log: y', 'Transfer: insufficient lamports 1, need 2'] }, []), /does not have enough SOL/);
});

test('routes live after the #, so the folder needs no server rules', () => {
  assert.deepEqual(parseRoute(''), { page: 'home' });
  assert.deepEqual(parseRoute('#/'), { page: 'home' });
  assert.deepEqual(parseRoute(`#/coin/${MINT}`), { page: 'coin', mint: MINT });
  assert.deepEqual(parseRoute(`#/coin/${MINT}/`), { page: 'coin', mint: MINT });
  // A coin link without a valid address is said to be broken, not replaced by another coin.
  assert.deepEqual(parseRoute('#/coin/not-an-address'), { page: 'bad-link' });
  assert.deepEqual(parseRoute(`#/coin/${MINT}x`), { page: 'bad-link' });
  assert.deepEqual(parseRoute('#/coin/<script>'), { page: 'bad-link' });
  assert.deepEqual(parseRoute('#/coin/'), { page: 'bad-link' });
  assert.deepEqual(parseRoute('#/something'), { page: 'home' });
  assert.equal(customRpcHost('https://api.devnet.solana.com'), null);
  assert.equal(customRpcHost('https://api.devnet.solana.com/'), null);
  assert.equal(customRpcHost('https://my-rpc.example/abc'), 'my-rpc.example');
  assert.equal(coinHash(MINT), `#/coin/${MINT}`);
  assert.equal(isAddress(MINT), true);
  assert.equal(isAddress('0OIl'), false);
  assert.equal(coinUrl('https://dum.fun', '/graduate/', MINT), `https://dum.fun/graduate/#/coin/${MINT}`);
});

test('links: X, Phantom, the explorer on devnet', () => {
  const page = `https://dum.fun/graduate/#/coin/${MINT}`;
  const tweet = new URL(tweetUrl('Will it graduate? Believers vs Doubters', page));
  assert.equal(tweet.origin + tweet.pathname, 'https://twitter.com/intent/tweet');
  assert.equal(tweet.searchParams.get('text'), 'Will it graduate? Believers vs Doubters');
  assert.equal(tweet.searchParams.get('url'), page);
  assert.equal(
    phantomBrowseUrl('https://dum.fun/graduate/', 'https://dum.fun'),
    'https://phantom.app/ul/browse/https%3A%2F%2Fdum.fun%2Fgraduate%2F?ref=https%3A%2F%2Fdum.fun',
  );
  assert.equal(explorerTxUrl('abc'), 'https://explorer.solana.com/tx/abc?cluster=devnet');
  assert.equal(explorerAddressUrl(MINT), `https://explorer.solana.com/address/${MINT}?cluster=devnet`);
});

test('the RPC can be replaced with ?rpc=, by an https address only', () => {
  assert.equal(rpcUrlFrom(''), DEFAULT_RPC_URL);
  assert.equal(rpcUrlFrom('?rpc='), DEFAULT_RPC_URL);
  assert.equal(rpcUrlFrom('?rpc=https%3A%2F%2Frpc.example.invalid%2Fabc'), 'https://rpc.example.invalid/abc');
  assert.equal(rpcUrlFrom('?rpc=http://rpc.example.invalid'), DEFAULT_RPC_URL);
  assert.equal(rpcUrlFrom('?rpc=http://127.0.0.1:8899'), 'http://127.0.0.1:8899/');
  assert.equal(rpcUrlFrom('?rpc=javascript:alert(1)'), DEFAULT_RPC_URL);
  assert.equal(rpcUrlFrom('?rpc=nonsense'), DEFAULT_RPC_URL);
});

test('the test wallet exists on localhost and 127.0.0.1 only, and only with ?burner=<name>', () => {
  assert.equal(burnerNameFrom('localhost', '?burner=alice'), 'alice');
  assert.equal(burnerNameFrom('127.0.0.1', '?burner=bob-2'), 'bob-2');
  assert.equal(burnerNameFrom('localhost', ''), null);
  assert.equal(burnerNameFrom('localhost', '?burner='), null);
  assert.equal(burnerNameFrom('localhost', '?burner=Has Space'), null);
  assert.equal(burnerNameFrom('localhost', `?burner=${'a'.repeat(25)}`), null);
  for (const host of ['dum.fun', 'www.dum.fun', 'localhost.evil.example', 'evil.localhost', '127.0.0.1.evil.example', '0.0.0.0', '[::1]', '192.168.1.5', '']) {
    assert.equal(burnerNameFrom(host, '?burner=alice'), null, host);
  }
});
