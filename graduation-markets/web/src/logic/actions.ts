// The transactions a visitor signs. Every instruction comes from gradmarket.ts; this file
// only puts them into a legacy transaction with the wallet as fee payer. Pure: the recent
// blockhash is passed in.

import { PublicKey, Transaction } from '@solana/web3.js';
import type { TransactionInstruction } from '@solana/web3.js';
import * as gm from '../../../client/gradmarket.ts';
import { CLUSTER, LAUNCH_COMPUTE_UNITS } from './config.ts';

export interface Blockhash {
  readonly blockhash: string;
  readonly lastValidBlockHeight: number;
}

/** A transaction ready for the wallet, with what it is for. */
export interface BuiltAction {
  readonly transaction: Transaction;
  /** What the wallet is asked to sign, in a few words, for the progress line. */
  readonly what: string;
  /** The program of each instruction, in order: used to explain a refusal. */
  readonly programs: readonly string[];
}

function assemble(payer: string, recent: Blockhash, instructions: readonly TransactionInstruction[], what: string): BuiltAction {
  const transaction = new Transaction();
  transaction.feePayer = new PublicKey(payer);
  transaction.recentBlockhash = recent.blockhash;
  transaction.lastValidBlockHeight = recent.lastValidBlockHeight;
  for (const ix of instructions) transaction.add(ix);
  return { transaction, what, programs: instructions.map((ix) => ix.programId.toBase58()) };
}

export interface BetParams {
  readonly wallet: string;
  readonly mint: string;
  readonly side: gm.Side;
  readonly amount: bigint;
}

/**
 * The bet transaction, built by gradmarket's buildBetTransaction (one `bet`, nothing else,
 * no priority fee) and then checked once more with checkBetTransaction against exactly
 * what the visitor chose and the blockhash it was built with. A transaction that fails the
 * check is never handed to a wallet.
 */
export function buildBetAction(params: BetParams, recent: Blockhash): BuiltAction {
  const transaction = gm.buildBetTransaction({
    cluster: CLUSTER,
    wallet: params.wallet,
    mint: params.mint,
    side: params.side,
    amount: params.amount,
    recentBlockhash: recent.blockhash,
    lastValidBlockHeight: recent.lastValidBlockHeight,
  });
  const verdict = checkBet(transaction, params, recent.blockhash);
  if (!verdict.ok) throw new Error(`The bet transaction failed its check (${verdict.reason}). Nothing was signed.`);
  return {
    transaction,
    what: `bet ${gm.formatSol(params.amount)} SOL`,
    programs: transaction.instructions.map((ix) => ix.programId.toBase58()),
  };
}

/** gradmarket's check of a bet transaction against what the visitor chose. */
export function checkBet(transaction: gm.TransactionLike, params: BetParams, blockhash: string): gm.BetTransactionCheck {
  return gm.checkBetTransaction(transaction, {
    cluster: CLUSTER,
    wallet: params.wallet,
    mint: params.mint,
    side: params.side,
    amount: params.amount,
    recentBlockhash: blockhash,
  });
}

/** "Update market": `settle` when it would succeed, else `observe`. Anyone may send it. */
export function buildUpdateAction(payer: string, mint: string, kind: 'settle' | 'observe', recent: Blockhash): BuiltAction {
  const ix = kind === 'settle'
    ? gm.buildSettleInstruction({ cluster: CLUSTER, mint })
    : gm.buildObserveInstruction({ cluster: CLUSTER, mint });
  return assemble(payer, recent, [ix], 'update the market');
}

export function buildClaimAction(owner: string, mint: string, recent: Blockhash): BuiltAction {
  return assemble(owner, recent, [gm.buildClaimInstruction({ cluster: CLUSTER, mint, owner })], 'claim');
}

/** A purchase: the buyer's token account created if missing, then `buy` with a real limit. */
export function buildBuyAction(buyer: string, mint: string, solIn: bigint, minTokensOut: bigint, recent: Blockhash): BuiltAction {
  const instructions = gm.buildBuyInstructions({ cluster: CLUSTER, buyer, mint, solIn, minTokensOut });
  return assemble(buyer, recent, instructions, `buy for ${gm.formatSol(solIn)} SOL`);
}

export function buildSellAction(seller: string, mint: string, tokensIn: bigint, minSolOut: bigint, recent: Blockhash): BuiltAction {
  const ix = gm.buildSellInstruction({ cluster: CLUSTER, seller, mint, tokensIn, minSolOut });
  return assemble(seller, recent, [ix], 'sell');
}

/**
 * A launch: `create_token`, signed by the creator and by the new mint's own key (made in
 * the browser for this one launch).
 */
export function buildLaunchAction(creator: string, mint: string, name: string, symbol: string, uri: string, recent: Blockhash): BuiltAction {
  const instructions = [
    gm.buildSetComputeUnitLimitInstruction(LAUNCH_COMPUTE_UNITS),
    gm.buildCreateTokenInstruction({ cluster: CLUSTER, creator, mint, name, symbol, uri }),
  ];
  return assemble(creator, recent, instructions, `launch ${name}`);
}
