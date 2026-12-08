// Numbers and addresses as text. Amounts stay bigints; nothing here uses floating point for
// an amount.

import { CURVE_SUPPLY, TOKEN_DECIMALS, formatSol, parseSolAmount } from '../../../client/gradmarket.ts';
import type { BondingCurve } from '../../../client/gradmarket.ts';

/**
 * Lamports as SOL. By default EXACTLY, to the lamport, without trailing zeros ("0.000558775",
 * "0.05"): every amount the page states equals what the chain holds or moves. With fewer
 * `decimals` it is rounded DOWN, which is used only where the text says "about".
 */
export function sol(lamports: bigint, decimals = 9): string {
  if (lamports < 0n) return `-${sol(-lamports, decimals)}`;
  if (!Number.isInteger(decimals) || decimals < 0 || decimals > 9) throw new RangeError('decimals out of range');
  const unit = 10n ** BigInt(9 - decimals);
  const cut = (lamports / unit) * unit;
  if (cut === 0n && lamports !== 0n) return formatSol(lamports);
  return formatSol(cut);
}

/** "about 17.6": one decimal, for large amounts said roughly. Rounded down. */
export function solRough(lamports: bigint): string {
  return sol(lamports, lamports >= 1_000_000_000n ? 1 : 3);
}

const TOKEN_UNIT = 10n ** BigInt(TOKEN_DECIMALS);

/** Token base units as whole-and-fraction text with thousands separators, exact by default: "1,234,567.891011". */
export function tokens(baseUnits: bigint, decimals = TOKEN_DECIMALS): string {
  if (baseUnits < 0n) throw new RangeError('negative token amount');
  const whole = baseUnits / TOKEN_UNIT;
  const fraction = (baseUnits % TOKEN_UNIT).toString().padStart(TOKEN_DECIMALS, '0').slice(0, decimals).replace(/0+$/, '');
  const grouped = whole.toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  return fraction === '' ? grouped : `${grouped}.${fraction}`;
}

/**
 * Tokens for a line that says "about" or "at least": whole tokens from 1,000 up, two decimals below that.
 * Rounded down, and never "0" for an amount above zero (that one is shown exactly).
 */
export function tokensAbout(baseUnits: bigint): string {
  const short = tokens(baseUnits, baseUnits >= 1_000n * TOKEN_UNIT ? 0 : 2);
  return short === '0' && baseUnits > 0n ? tokens(baseUnits) : short;
}

/** Token base units as exact plain text for an input box: "1234567.89". */
export function tokensExact(baseUnits: bigint): string {
  const whole = baseUnits / TOKEN_UNIT;
  const fraction = (baseUnits % TOKEN_UNIT).toString().padStart(TOKEN_DECIMALS, '0').replace(/0+$/, '');
  return fraction === '' ? whole.toString() : `${whole}.${fraction}`;
}

/**
 * An amount as the visitor typed it, made ready for gradmarket's parser. Spaces around it go,
 * ".5" becomes "0.5", and a comma is read as the decimal mark, because a phone keyboard in many
 * countries has a comma and no dot: "0,05" is 0.05. A comma that could also be a thousands
 * separator ("1,500": 1.5 or 1500?) is not guessed: `unclear` says what to type instead.
 * Anything else stays as typed, and the parser refuses what it does not accept.
 */
export function readTypedAmount(typed: string): { readonly text: string; readonly unclear: string | null } {
  let text = typed.trim();
  const comma = /^(\d*),(\d{1,9})$/.exec(text);
  if (comma !== null) {
    const whole = comma[1] ?? '';
    const decimals = comma[2] ?? '';
    if (decimals.length === 3 && whole !== '' && whole !== '0') {
      const short = decimals.replace(/0+$/, '');
      const asDecimal = short === '' ? whole : `${whole}.${short}`;
      const typeIt = short === '' ? whole : short.length === 3 ? `${whole},${short}0` : `${whole},${short}`;
      return { text, unclear: `"${text}" can mean ${asDecimal} or ${whole}${decimals}. Type ${typeIt} for ${asDecimal}, or ${whole}${decimals} without the comma.` };
    }
    text = `${whole}.${decimals}`;
  }
  if (text.startsWith('.')) text = `0${text}`;
  return { text, unclear: null };
}

/**
 * Text to token base units (6 decimals), with the exact grammar of gradmarket's
 * parseSolAmount: digits, optionally a dot and decimals. More than 6 decimals is refused.
 */
export function parseTokenAmount(text: string): bigint {
  let nano: bigint;
  try {
    nano = parseSolAmount(text);
  } catch {
    throw new RangeError('enter a number of tokens like 1000 or 2500.5');
  }
  if (nano % 1000n !== 0n) throw new RangeError('a token has 6 decimals at most');
  return nano / 1000n;
}

/** Seconds as "1d 2h", "3h 12m", "12m 05s" or "45s". Zero or less is "0s". */
export function duration(seconds: bigint): string {
  if (seconds <= 0n) return '0s';
  const s = Number(seconds > 10_000_000n ? 10_000_000n : seconds);
  const days = Math.floor(s / 86_400);
  const hours = Math.floor((s % 86_400) / 3_600);
  const minutes = Math.floor((s % 3_600) / 60);
  const secs = s % 60;
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${String(minutes).padStart(2, '0')}m`;
  if (minutes > 0) return `${minutes}m ${String(secs).padStart(2, '0')}s`;
  return `${secs}s`;
}

/** "3 hours ago", "12 minutes ago", "just now". */
export function ago(seconds: bigint): string {
  if (seconds < 60n) return 'just now';
  const s = Number(seconds > 1_000_000_000n ? 1_000_000_000n : seconds);
  const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'} ago`;
  if (s < 3_600) return plural(Math.floor(s / 60), 'minute');
  if (s < 86_400) return plural(Math.floor(s / 3_600), 'hour');
  return plural(Math.floor(s / 86_400), 'day');
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** A cluster time in seconds as "8 December 2026, 17:00 UTC". */
export function utcMoment(seconds: bigint): string {
  const d = new Date(Number(seconds) * 1000);
  const two = (n: number): string => String(n).padStart(2, '0');
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}, ${two(d.getUTCHours())}:${two(d.getUTCMinutes())} UTC`;
}

/** "Hu2Y...iU1": the first and last four characters of an address. */
export function shortAddress(address: string): string {
  return address.length <= 11 ? address : `${address.slice(0, 4)}...${address.slice(-4)}`;
}

/** Basis points as a percentage with one decimal, rounded down: 1234 -> "12.3%". */
export function percent(bps: number | bigint): string {
  const tenths = Math.floor(Number(bps) / 10);
  return tenths % 10 === 0 ? `${tenths / 10}%` : `${(tenths / 10).toFixed(1)}%`;
}

/** How much of the curve is sold, in basis points (rounded down). 10,000 = sold out. */
export function curveProgressBps(curve: BondingCurve): number {
  if (curve.realTokenReserves >= CURVE_SUPPLY) return 0;
  const sold = CURVE_SUPPLY - curve.realTokenReserves;
  return Number((sold * 10_000n) / CURVE_SUPPLY);
}

/** "1 wallet", "3 wallets". */
export function wallets(count: number): string {
  return `${count} wallet${count === 1 ? '' : 's'}`;
}
