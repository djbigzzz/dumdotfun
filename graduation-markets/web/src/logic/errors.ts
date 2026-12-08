// Every refusal as a sentence. The program's own errors come from gradmarket's table
// (DESIGN.md 2.12); the launchpad's from its errors.rs. Pure.

import * as gm from '../../../client/gradmarket.ts';
import { CLUSTER } from './config.ts';

/** The launchpad's error codes a visitor can meet (its errors.rs, in order from 6000). */
export const LAUNCHPAD_ERRORS: Readonly<Record<number, string>> = Object.freeze({
  6000: 'Trading on the launchpad is paused right now.',
  6008: 'The name, symbol or link is empty or too long.',
  6009: 'This is not the right coin for that curve.',
  6010: 'Enter an amount above zero.',
  6011: 'That amount is too small to trade.',
  6012: 'The price moved more than your limit while you were signing. Nothing was traded. Try again.',
  6013: 'The curve is sold out.',
  6014: 'The curve is not sold out yet.',
  6015: 'This coin has already moved to Raydium.',
  6016: 'The curve cannot pay for a sale that large.',
  6017: 'A number became too large to compute with. Nothing changed.',
  6018: 'The curve is in a state the launchpad refuses. Nothing changed.',
  6019: 'A safety check of the launchpad failed. Nothing changed.',
  6028: 'Graduations are on hold for the moment, so nobody can buy the last tokens. Buy a little less.',
});

const NOT_ENOUGH_SOL = 'This wallet does not have enough SOL for that. Get free devnet SOL from the faucet and try again.';
const DUST = 'That would leave a few crumbs of SOL in the wallet, and the network refuses that. Use a slightly smaller amount, or add devnet SOL.';
const EXPIRED = 'That took too long and the transaction expired before it was sent. Nothing changed. Try again.';
const BUSY = 'The network is busy. Wait a few seconds and try again.';
const CANCELLED = 'You cancelled in the wallet. Nothing was sent.';

function capital(text: string): string {
  const t = text.trim();
  const s = t.charAt(0).toUpperCase() + t.slice(1);
  return /[.!?]$/.test(s) ? s : `${s}.`;
}

/** The sentence for a custom error `code` of the program at `programId`. */
export function explainCustomError(programId: string | null, code: number): string {
  const addresses = gm.CLUSTER_ADDRESSES[CLUSTER];
  if (programId === addresses.graduationMarkets) {
    if (code === 1) return NOT_ENOUGH_SOL;
    const entry = gm.GRADUATION_MARKETS_ERRORS[code];
    if (entry !== undefined) return capital(entry.message);
    return `The market program refused this (error ${code}). Nothing changed.`;
  }
  if (programId === addresses.launchpad) {
    if (code === 1) return NOT_ENOUGH_SOL;
    const message = LAUNCHPAD_ERRORS[code];
    if (message !== undefined) return message;
    return `The launchpad refused this (error ${code}). Nothing changed.`;
  }
  if (programId === gm.WELL_KNOWN.systemProgram) {
    if (code === 1) return NOT_ENOUGH_SOL;
    if (code === 0) return 'One of the accounts this needs already exists. Nothing changed. Refresh the page and try again.';
  }
  if (programId === gm.WELL_KNOWN.tokenProgram && code === 1) return 'This wallet does not hold that many tokens.';
  return `The network refused the transaction (error ${code}). Nothing changed.`;
}

/**
 * The sentence for a transaction error as the RPC reports it in a transaction's status
 * (`{ InstructionError: [index, { Custom: code }] }`, `"BlockhashNotFound"`, ...).
 * `programs` are the programs of the transaction's instructions, in order.
 */
export function explainTransactionError(err: unknown, programs: readonly string[]): string {
  const generic = 'The network refused the transaction. Nothing changed.';
  if (typeof err === 'string') return explainText(err, programs) || generic;
  if (err !== null && typeof err === 'object') {
    const record = err as Record<string, unknown>;
    if ('InsufficientFundsForRent' in record) return DUST;
    const ie = record['InstructionError'];
    if (Array.isArray(ie) && ie.length === 2) {
      const index = typeof ie[0] === 'number' ? ie[0] : -1;
      const program = programs[index] ?? null;
      const detail: unknown = ie[1];
      if (detail !== null && typeof detail === 'object' && typeof (detail as Record<string, unknown>)['Custom'] === 'number') {
        return explainCustomError(program, (detail as Record<string, number>)['Custom'] as number);
      }
      if (typeof detail === 'string') {
        if (detail === 'InsufficientFunds') return NOT_ENOUGH_SOL;
        if (detail === 'ComputationalBudgetExceeded') return 'The transaction ran out of computing budget. Nothing changed. Try again.';
        return `The network refused the transaction (${detail}). Nothing changed.`;
      }
    }
    try {
      return explainText(JSON.stringify(err), programs) || generic;
    } catch {
      return generic;
    }
  }
  return generic;
}

/** The sentence for an error message as text (a failed simulation, a wallet's refusal). */
export function explainText(text: string, programs: readonly string[]): string {
  const custom = /Instruction (\d+): custom program error: 0x([0-9a-fA-F]+)/.exec(text);
  if (custom !== null) {
    const index = Number(custom[1]);
    return explainCustomError(programs[index] ?? null, parseInt(custom[2] ?? '0', 16));
  }
  const customJson = /"InstructionError":\[(\d+),\{"Custom":(\d+)\}\]/.exec(text);
  if (customJson !== null) return explainCustomError(programs[Number(customJson[1])] ?? null, Number(customJson[2]));
  if (/insufficient funds for rent|InsufficientFundsForRent/i.test(text)) return DUST;
  if (/no record of a prior credit|AccountNotFound/i.test(text)) return 'This wallet has no devnet SOL yet. Get free devnet SOL from the faucet, then try again.';
  if (/insufficient lamports|insufficient funds/i.test(text)) return NOT_ENOUGH_SOL;
  if (/blockhash not found|BlockhashNotFound|block height exceeded|expired/i.test(text)) return EXPIRED;
  if (/\b429\b|too many requests|rate limit/i.test(text)) return BUSY;
  if (/failed to fetch|networkerror|network request failed|load failed|fetch failed|timed? ?out/i.test(text)) return BUSY;
  if (/user rejected|rejected the request|user denied|cancell?ed|declined/i.test(text)) return CANCELLED;
  return '';
}

/** The sentence for anything thrown while building, signing or sending. Never empty. */
export function explainThrown(e: unknown, programs: readonly string[]): string {
  if (e !== null && typeof e === 'object') {
    const record = e as Record<string, unknown>;
    if (record['code'] === 4001) return CANCELLED;
    const logs = record['logs'];
    const message = typeof record['message'] === 'string' ? record['message'] : '';
    const all = Array.isArray(logs) ? `${message}\n${logs.join('\n')}` : message;
    const known = explainText(all, programs);
    if (known !== '') return known;
    if (message !== '') {
      const short = message.length > 160 ? `${message.slice(0, 160)}...` : message;
      return `That did not work: ${capital(short)} Nothing was sent.`;
    }
  }
  if (typeof e === 'string') {
    const known = explainText(e, programs);
    if (known !== '') return known;
  }
  return 'That did not work, and the page cannot say why. Nothing was sent. Try again.';
}
