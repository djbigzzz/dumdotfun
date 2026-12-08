// Build, sign, send, confirm. The wallet only signs; the page sends the signed bytes to
// devnet through its own connection, so the wallet's network setting cannot send them
// anywhere else. Confirmation is polled (no websocket), which also works inside wallet
// browsers.
//
// Once the wallet has signed, the transaction's signature is known, and from then on the page
// never says "try again" unless it KNOWS the transaction did not go through (the network
// refused it, or it expired unseen). A busy network while waiting for the confirmation is
// waited out: a visitor told to try again after a bet that did land would bet twice.

import { SendTransactionError } from '@solana/web3.js';
import type { Keypair, SignatureStatus } from '@solana/web3.js';
import type { Blockhash, BuiltAction } from '../logic/actions.ts';
import { explainThrown, explainTransactionError } from '../logic/errors.ts';
import type { Rpc } from './rpc.ts';
import type { ConnectedWallet } from './wallets.ts';

export type Step = 'preparing' | 'signing' | 'sending' | 'confirming';

/** A failure with its sentence for the visitor, and the signature when one was sent. */
export class ActionFailure extends Error {
  readonly sentence: string;
  readonly signature: string | null;
  constructor(sentence: string, signature: string | null) {
    super(sentence);
    this.name = 'ActionFailure';
    this.sentence = sentence;
    this.signature = signature;
  }
}

const POLL_MS = 1_500;
const CONFIRM_TIMEOUT_MS = 90_000;

/** Said when the transaction may have gone through but the page could not see it. */
export const SENT_NOT_SEEN =
  'Sent, but the network is too busy to say yet whether it went through. Open the link to check it, and wait for this page to update before you try again.';
/** Said when the transaction certainly did not go through. */
export const EXPIRED_UNSEEN = 'The network did not take the transaction in time, and it has expired. Nothing changed. Try again.';

function pause(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function messageOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** The RPC turned the request away (HTTP 429): it never reached the network. */
function isRateLimit(e: unknown): boolean {
  return /\b429\b|too many requests/i.test(messageOf(e));
}

/** The request may or may not have arrived (connection lost, timeout). */
function isNetworkError(e: unknown): boolean {
  return /failed to fetch|networkerror|load failed|fetch failed|network request failed|timed? ?out|aborted/i.test(messageOf(e));
}

const BASE58 = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';

/** Bytes as base58 text (a transaction's signature is its id). */
export function base58(bytes: Uint8Array): string {
  let n = 0n;
  for (const b of bytes) n = n * 256n + BigInt(b);
  let out = '';
  while (n > 0n) {
    out = (BASE58[Number(n % 58n)] ?? '') + out;
    n /= 58n;
  }
  for (const b of bytes) {
    if (b !== 0) break;
    out = `1${out}`;
  }
  return out;
}

/** One status read; null when the network is too busy to answer (the caller asks again). */
async function statusOf(rpc: Rpc, signature: string, history: boolean): Promise<SignatureStatus | null | 'busy'> {
  try {
    const statuses = await rpc.read((c) => c.getSignatureStatuses([signature], { searchTransactionHistory: history }));
    return statuses.value[0] ?? null;
  } catch {
    return 'busy';
  }
}

export async function signSendConfirm(
  rpc: Rpc,
  wallet: ConnectedWallet,
  build: (recent: Blockhash) => BuiltAction,
  extraSigners: readonly Keypair[],
  onStep: (step: Step, signature: string | null) => void,
): Promise<string> {
  let programs: readonly string[] = [];
  let signature: string | null = null;
  try {
    onStep('preparing', null);
    await rpc.ensureDevnet();
    const recent = await rpc.read((c) => c.getLatestBlockhash('confirmed'));
    const action = build(recent);
    programs = action.programs;

    onStep('signing', null);
    // The wallet signs first; a second signer (the new mint of a launch) signs after it.
    const signed = await wallet.signTransaction(action.transaction);
    for (const signer of extraSigners) signed.partialSign(signer);
    const raw = signed.serialize();
    // The transaction's id is its first signature: known before it is sent.
    const id = signed.signature === null ? null : base58(signed.signature);

    onStep('sending', null);
    for (let attempt = 0; ; attempt++) {
      try {
        signature = await rpc.connection.sendRawTransaction(raw, { preflightCommitment: 'confirmed', maxRetries: 5 });
        break;
      } catch (e) {
        // The network checked the transaction and refused it: nothing was sent.
        if (e instanceof SendTransactionError) throw e;
        const limited = isRateLimit(e);
        const lost = isNetworkError(e);
        if ((limited || lost) && attempt < 3) {
          // Sending the same signed bytes again is safe: a transaction lands at most once.
          await pause(1_500 * (attempt + 1));
          continue;
        }
        // Turned away every time (429): it never reached the network.
        if (limited || id === null) throw e;
        // The connection broke: it may have arrived. Find out instead of guessing.
        signature = id;
        break;
      }
    }

    onStep('confirming', signature);
    const sent = signature;
    const started = Date.now();
    let polls = 0;
    let seen = false;
    while (Date.now() - started < CONFIRM_TIMEOUT_MS) {
      await pause(POLL_MS);
      polls += 1;
      // Every sixth time the full history is searched, so a status is not missed after a long busy spell.
      const deep = polls % 6 === 0;
      const status = await statusOf(rpc, sent, deep);
      if (status === 'busy') continue;
      seen = true;
      if (status !== null) {
        if (status.err !== null) throw new ActionFailure(explainTransactionError(status.err, programs), sent);
        if (status.confirmationStatus === 'confirmed' || status.confirmationStatus === 'finalized') return sent;
      } else if (deep) {
        let height: number | null = null;
        try {
          height = await rpc.read((c) => c.getBlockHeight('confirmed'));
        } catch {
          height = null;
        }
        // Not found even in the history, and its blockhash is too old to land: it never will.
        if (height !== null && height > recent.lastValidBlockHeight) throw new ActionFailure(EXPIRED_UNSEEN, sent);
      }
    }
    throw new ActionFailure(seen ? 'The transaction was sent but is not confirmed yet. Open the link to see what became of it.' : SENT_NOT_SEEN, sent);
  } catch (e) {
    if (e instanceof ActionFailure) throw e;
    // Anything that goes wrong after the transaction left the page is not "nothing was sent".
    if (signature !== null) throw new ActionFailure(SENT_NOT_SEEN, signature);
    throw new ActionFailure(explainThrown(e, programs), null);
  }
}
