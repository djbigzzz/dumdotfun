// parseSolAmount (DESIGN.md 3.3, 4.1): exact decimal text to lamports; everything else is
// refused. And formatSol, its inverse for display.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as gm from '../gradmarket.ts';

const MAX_TEXT = '18446744073.709551615';

test('the cases of DESIGN.md 3.3', () => {
  assert.equal(gm.parseSolAmount('0.3'), 300_000_000n);
  for (const text of ['0.1234567891', '1e-2', '-1', ' 1', '']) {
    assert.throws(() => gm.parseSolAmount(text), RangeError, JSON.stringify(text));
  }
});

test('accepted forms, exactly', () => {
  const cases: [string, bigint][] = [
    ['0', 0n],
    ['0.0', 0n],
    ['1', 1_000_000_000n],
    ['0.01', 10_000_000n],
    ['0.05', 50_000_000n],
    ['0.25', 250_000_000n],
    ['0.1', 100_000_000n],
    ['0.2', 200_000_000n],
    ['0.000000001', 1n],
    ['0.999999999', 999_999_999n],
    ['1.5', 1_500_000_000n],
    ['10', 10_000_000_000n],
    ['85.005359057', 85_005_359_057n],
    ['123456789.123456789', 123_456_789_123_456_789n],
    [MAX_TEXT, gm.U64_MAX],
  ];
  for (const [text, lamports] of cases) assert.equal(gm.parseSolAmount(text), lamports, text);
  // The sums that floating point gets wrong are exact here.
  assert.equal(gm.parseSolAmount('0.1') + gm.parseSolAmount('0.2'), gm.parseSolAmount('0.3'));
  assert.equal(gm.parseSolAmount('1.005'), 1_005_000_000n);
  assert.equal(gm.parseSolAmount('0.57'), 570_000_000n);
});

test('refused forms', () => {
  const refused = [
    // leading zeros, leading and trailing dots
    '00', '01', '007', '00.5', '.5', '1.', '0.', '.', '..5', '1..5', '1.2.3',
    // exponents, signs, hex, words
    '1e9', '1E9', '1e+2', '1.0e1', '+1', '-0', '-0.1', '0x10', '0b1', 'Infinity', 'NaN', 'one',
    // spaces and other separators
    '1 ', ' 1', '\t1', '1\n', '\n1', '1 000', '1,5', '1_000', "1'000", '0 .5', '0. 5',
    // more than nine decimals, also when the extra ones are zeros
    '0.0000000001', '1.0000000000', '0.1234567890',
    // digits that are not ASCII: Arabic-Indic, fullwidth
    '١', '１', '0.５',
    // above 2^64 - 1 lamports
    '18446744073.709551616', '18446744074', '99999999999', '100000000000000000000', '18446744073709551615',
    // very long input
    '1'.repeat(33), '0.' + '0'.repeat(1000) + '1', '9'.repeat(10_000),
  ];
  for (const text of refused) assert.throws(() => gm.parseSolAmount(text), RangeError, JSON.stringify(text.slice(0, 40)));
  for (const value of [0.3, 1, null, undefined, 300_000_000n, {}, ['1']]) {
    assert.throws(() => gm.parseSolAmount(value as unknown as string), RangeError, String(value));
  }
});

test('formatSol is exact and parseSolAmount reads it back', () => {
  const cases: [bigint, string][] = [
    [0n, '0'],
    [1n, '0.000000001'],
    [10_000_000n, '0.01'],
    [250_000_000n, '0.25'],
    [1_000_000_000n, '1'],
    [1_500_000_000n, '1.5'],
    [85_864_000_001n, '85.864000001'],
    [gm.U64_MAX, MAX_TEXT],
  ];
  for (const [lamports, text] of cases) {
    assert.equal(gm.formatSol(lamports), text);
    assert.equal(gm.parseSolAmount(text), lamports);
  }
  for (let n = 0n; n < 2_000n; n += 7n) {
    const lamports = n * 123_456_789n + n;
    assert.equal(gm.parseSolAmount(gm.formatSol(lamports)), lamports);
  }
  assert.throws(() => gm.formatSol(-1n), RangeError);
  assert.throws(() => gm.formatSol(gm.U64_MAX + 1n), RangeError);
});
