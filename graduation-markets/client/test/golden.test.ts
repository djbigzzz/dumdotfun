// The module against the sandbox (DESIGN.md 3.3): gradmarket.ts must reproduce every vector
// that tests-svm/tests/golden.rs wrote into golden/ from real transactions, byte for byte.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import type { PublicKey, TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { fromHex, golden, hex, ixToJson, reserves } from './helpers.ts';
import type { IxJson, ReservesJson } from './helpers.ts';

const C: gm.Cluster = 'default';
const b = (text: string): bigint => BigInt(text);
const k = (key: PublicKey): string => key.toBase58();

// ---------------------------------------------------------------------------------------
// constants.json
// ---------------------------------------------------------------------------------------

interface ConstantsJson {
  graduationMarkets: {
    programId: string; launchpadId: string; launchpadConfig: string; outcomeSeconds: string;
    oldOutcomeSeconds: string; oldLimitBefore: string;
    bettingSeconds: string; settleGraceSeconds: string; minTokensLeft: string; sideCap: string;
    walletSideCap: string; minBet: string; marketReserve: string; marketSize: number;
    positionSize: number; marketDiscriminator: string; positionDiscriminator: string;
    instructionDiscriminators: { bet: string; observe: string; settle: string; claim: string };
    sideYes: number; sideNo: number;
    states: { open: number; yesWon: number; noWon: number; cancelledOneSided: number; cancelledHalted: number };
  };
  launchpad: {
    programId: string; tokenDecimals: number; totalSupply: string; curveSupply: string; poolSupply: string;
    virtualSolOffset: string; virtualTokenOffset: string; bpsDenominator: string; maxFeeBps: number;
    fullCurveCost: string; bondingCurveSize: number; configSize: number; bondingCurveDiscriminator: string;
    configDiscriminator: string;
    instructionDiscriminators: { initialize: string; create_token: string; buy: string; sell: string; migrate: string };
    maxPauseSeconds: string; unpauseDelaySeconds: string; reopenDelaySeconds: string;
    graduationHoldSeconds: string; maxMigrationFee: string;
  };
  raydium: { programId: string; ammConfig0: string; createPoolFeeReceiver: string };
  clientRules: {
    buyRestMarginLamports: string; defaultSlippageBps: number; maxSlippageBps: number; minComputeUnitLimit: number;
    maxComputeUnitLimit: number; defaultMaxPriorityFeeLamports: string;
  };
}

test('constants, discriminators and program ids equal what the sandbox uses', () => {
  const c = golden<ConstantsJson>('constants.json');
  const g = c.graduationMarkets;
  const ids = gm.CLUSTER_ADDRESSES.default;
  assert.equal(ids.graduationMarkets, g.programId);
  assert.equal(ids.launchpad, g.launchpadId);
  assert.equal(ids.launchpadConfig, g.launchpadConfig);
  assert.equal(gm.OUTCOME_SECONDS, b(g.outcomeSeconds));
  assert.equal(gm.OLD_OUTCOME_SECONDS, b(g.oldOutcomeSeconds));
  assert.equal(gm.OLD_LIMIT_BEFORE, b(g.oldLimitBefore));
  // The rule itself: the limit of a token created one second before oldLimitBefore, and at it.
  assert.equal(gm.outcomeSeconds(b(g.oldLimitBefore) - 1n), b(g.oldOutcomeSeconds));
  assert.equal(gm.outcomeSeconds(b(g.oldLimitBefore)), b(g.outcomeSeconds));
  assert.equal(gm.BETTING_SECONDS, b(g.bettingSeconds));
  assert.equal(gm.SETTLE_GRACE_SECONDS, b(g.settleGraceSeconds));
  assert.equal(gm.MIN_TOKENS_LEFT, b(g.minTokensLeft));
  assert.equal(gm.SIDE_CAP, b(g.sideCap));
  assert.equal(gm.WALLET_SIDE_CAP, b(g.walletSideCap));
  assert.equal(gm.MIN_BET, b(g.minBet));
  assert.equal(gm.MARKET_RESERVE, b(g.marketReserve));
  assert.equal(gm.MARKET_SIZE, g.marketSize);
  assert.equal(gm.POSITION_SIZE, g.positionSize);
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.market, g.marketDiscriminator);
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.position, g.positionDiscriminator);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.bet, g.instructionDiscriminators.bet);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.observe, g.instructionDiscriminators.observe);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.settle, g.instructionDiscriminators.settle);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.claim, g.instructionDiscriminators.claim);
  assert.equal(gm.SIDE_YES, g.sideYes);
  assert.equal(gm.SIDE_NO, g.sideNo);
  assert.deepEqual(
    [gm.STATE_OPEN, gm.STATE_YES_WON, gm.STATE_NO_WON, gm.STATE_CANCELLED_ONE_SIDED, gm.STATE_CANCELLED_HALTED],
    [g.states.open, g.states.yesWon, g.states.noWon, g.states.cancelledOneSided, g.states.cancelledHalted],
  );

  const l = c.launchpad;
  assert.equal(gm.TOKEN_DECIMALS, l.tokenDecimals);
  assert.equal(gm.TOTAL_SUPPLY, b(l.totalSupply));
  assert.equal(gm.CURVE_SUPPLY, b(l.curveSupply));
  assert.equal(gm.POOL_SUPPLY, b(l.poolSupply));
  assert.equal(gm.VIRTUAL_SOL_OFFSET, b(l.virtualSolOffset));
  assert.equal(gm.VIRTUAL_TOKEN_OFFSET, b(l.virtualTokenOffset));
  assert.equal(gm.BPS_DENOMINATOR, b(l.bpsDenominator));
  assert.equal(gm.MAX_FEE_BPS, l.maxFeeBps);
  assert.equal(gm.BONDING_CURVE_SIZE, l.bondingCurveSize);
  assert.equal(gm.LAUNCHPAD_CONFIG_SIZE, l.configSize);
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.bondingCurve, l.bondingCurveDiscriminator);
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.launchpadConfig, l.configDiscriminator);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.initialize, l.instructionDiscriminators.initialize);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.createToken, l.instructionDiscriminators.create_token);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.buy, l.instructionDiscriminators.buy);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.sell, l.instructionDiscriminators.sell);
  assert.equal(gm.INSTRUCTION_DISCRIMINATORS.migrate, l.instructionDiscriminators.migrate);
  assert.equal(gm.MAX_PAUSE_SECONDS, b(l.maxPauseSeconds));
  assert.equal(gm.UNPAUSE_DELAY_SECONDS, b(l.unpauseDelaySeconds));
  assert.equal(gm.REOPEN_DELAY_SECONDS, b(l.reopenDelaySeconds));
  assert.equal(gm.GRADUATION_HOLD_SECONDS, b(l.graduationHoldSeconds));
  assert.equal(gm.MAX_MIGRATION_FEE, b(l.maxMigrationFee));
  // The whole curve from a fresh token costs what the kit says.
  assert.equal(gm.quoteBuyRest(gm.initialReserves(), 0).cost, b(l.fullCurveCost));

  assert.equal(ids.raydiumCpmm, c.raydium.programId);
  assert.equal(ids.raydiumAmmConfig0, c.raydium.ammConfig0);
  assert.equal(ids.raydiumCreatePoolFee, c.raydium.createPoolFeeReceiver);
  assert.equal(gm.BUY_REST_MARGIN, b(c.clientRules.buyRestMarginLamports));
  assert.equal(gm.DEFAULT_SLIPPAGE_BPS, c.clientRules.defaultSlippageBps);
  assert.equal(gm.MAX_SLIPPAGE_BPS, c.clientRules.maxSlippageBps);
  assert.equal(gm.MIN_COMPUTE_UNIT_LIMIT, c.clientRules.minComputeUnitLimit);
  assert.equal(gm.MAX_COMPUTE_UNIT_LIMIT, c.clientRules.maxComputeUnitLimit);
  assert.equal(gm.DEFAULT_MAX_PRIORITY_FEE_LAMPORTS, b(c.clientRules.defaultMaxPriorityFeeLamports));
});

test('every discriminator is sha256 of its Anchor name', () => {
  const sha8 = (text: string): string => createHash('sha256').update(text).digest('hex').slice(0, 16);
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.market, sha8('account:Market'));
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.position, sha8('account:Position'));
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.bondingCurve, sha8('account:BondingCurve'));
  assert.equal(gm.ACCOUNT_DISCRIMINATORS.launchpadConfig, sha8('account:Config'));
  for (const [field, name] of [
    ['bet', 'bet'], ['observe', 'observe'], ['settle', 'settle'], ['claim', 'claim'],
    ['initialize', 'initialize'], ['createToken', 'create_token'], ['buy', 'buy'], ['sell', 'sell'], ['migrate', 'migrate'],
  ] as const) {
    assert.equal(gm.INSTRUCTION_DISCRIMINATORS[field], sha8(`global:${name}`), name);
  }
});

// ---------------------------------------------------------------------------------------
// addresses.json
// ---------------------------------------------------------------------------------------

interface PdaJson { address: string; bump: number }
interface AddressesJson {
  programs: Record<string, string>;
  launchpad: { config: PdaJson; feeVault: string; eventAuthority: string; programData: string };
  raydium: { authority: string; ammConfig0: string; ammConfig8: string };
  mints: {
    label: string; mint: string; bondingCurve: PdaJson; curveVault: string; tokenVault: string; poolState: string;
    vaultWsol: string; metadata: string; market: PdaJson;
    raydium: { lpMint: string; poolTokenVault: string; poolWsolVault: string; observation: string; vaultLp: string };
    wallets: { wallet: string; position: PdaJson; tokenAccount: string }[];
  }[];
}

test('every derived account of both programs', () => {
  const a = golden<AddressesJson>('addresses.json');
  const p = a.programs;
  assert.equal(k(gm.graduationMarketsProgramId(C)), p['graduationMarkets']);
  assert.equal(k(gm.launchpadProgramId(C)), p['launchpad']);
  assert.equal(k(gm.raydiumProgramId(C)), p['raydiumCpmm']);
  assert.equal(gm.WELL_KNOWN.metaplexProgram, p['metaplex']);
  assert.equal(gm.WELL_KNOWN.tokenProgram, p['token']);
  assert.equal(gm.WELL_KNOWN.associatedTokenProgram, p['associatedToken']);
  assert.equal(gm.WELL_KNOWN.systemProgram, p['system']);
  assert.equal(gm.WELL_KNOWN.computeBudgetProgram, p['computeBudget']);
  assert.equal(gm.WELL_KNOWN.rentSysvar, p['rentSysvar']);
  assert.equal(gm.WELL_KNOWN.bpfLoaderUpgradeable, p['bpfLoaderUpgradeable']);
  assert.equal(gm.WELL_KNOWN.wsolMint, p['wsolMint']);

  assert.equal(k(gm.launchpadConfigAddress(C)), a.launchpad.config.address);
  assert.equal(k(gm.launchpadFeeVaultAddress(C)), a.launchpad.feeVault);
  assert.equal(k(gm.launchpadEventAuthorityAddress(C)), a.launchpad.eventAuthority);
  assert.equal(k(gm.launchpadProgramDataAddress(C)), a.launchpad.programData);
  assert.equal(k(gm.raydiumAuthorityAddress(C)), a.raydium.authority);
  assert.equal(k(gm.raydiumAmmConfigAddress(C, 0)), a.raydium.ammConfig0);
  assert.equal(k(gm.raydiumAmmConfigAddress(C, 8)), a.raydium.ammConfig8);

  assert.ok(a.mints.length >= 15, 'mints in the vectors');
  let wallets = 0;
  for (const m of a.mints) {
    const curve = gm.findBondingCurveAddress(C, m.mint);
    assert.deepEqual({ address: k(curve.address), bump: curve.bump }, m.bondingCurve, m.label);
    assert.equal(k(gm.curveVaultAddress(C, m.mint)), m.curveVault, m.label);
    assert.equal(k(gm.tokenVaultAddress(C, m.mint)), m.tokenVault, m.label);
    assert.equal(k(gm.poolStateAddress(C, m.mint)), m.poolState, m.label);
    assert.equal(k(gm.vaultWsolAddress(C, m.mint)), m.vaultWsol, m.label);
    assert.equal(k(gm.metadataAddress(m.mint)), m.metadata, m.label);
    const market = gm.findMarketAddress(C, m.mint);
    assert.deepEqual({ address: k(market.address), bump: market.bump }, m.market, m.label);
    const pool = gm.raydiumPoolAddresses(C, m.mint);
    assert.equal(k(pool.poolState), m.poolState);
    assert.equal(k(pool.authority), a.raydium.authority);
    assert.deepEqual(
      { lpMint: k(pool.lpMint), poolTokenVault: k(pool.poolTokenVault), poolWsolVault: k(pool.poolWsolVault), observation: k(pool.observation), vaultLp: k(pool.vaultLp) },
      m.raydium,
      m.label,
    );
    for (const w of m.wallets) {
      const position = gm.findPositionAddress(C, market.address, w.wallet);
      assert.deepEqual({ address: k(position.address), bump: position.bump }, w.position, `${m.label} ${w.wallet}`);
      assert.equal(k(gm.positionAddressForMint(C, m.mint, w.wallet)), w.position.address);
      assert.equal(k(gm.associatedTokenAddress(w.wallet, m.mint)), w.tokenAccount);
      wallets += 1;
    }
  }
  assert.ok(wallets >= 40, 'wallets in the vectors');
  // Bumps other than 255 occur, so the search for the canonical bump is exercised.
  assert.ok(a.mints.some((m) => m.market.bump !== 255 || m.bondingCurve.bump !== 255));
});

// ---------------------------------------------------------------------------------------
// instructions.json
// ---------------------------------------------------------------------------------------

interface IxVector {
  kind: string;
  cluster: string;
  inputs: Record<string, string | number | null>;
  instructions: IxJson[];
  sentWith: IxJson[];
  feePayer: string;
}

function str(inputs: Record<string, string | number | null>, name: string): string {
  const v = inputs[name];
  if (typeof v !== 'string') throw new Error(`input ${name} is not text`);
  return v;
}

function num(inputs: Record<string, string | number | null>, name: string): number {
  const v = inputs[name];
  if (typeof v !== 'number') throw new Error(`input ${name} is not a number`);
  return v;
}

function build(v: IxVector): TransactionInstruction[] {
  const i = v.inputs;
  switch (v.kind) {
    case 'initialize':
      return [gm.buildInitializeInstruction({ cluster: C, authority: str(i, 'authority'), ammConfig: str(i, 'ammConfig'), feeBps: num(i, 'feeBps'), migrationFee: b(str(i, 'migrationFee')) })];
    case 'create_token':
      return [gm.buildCreateTokenInstruction({ cluster: C, creator: str(i, 'creator'), mint: str(i, 'mint'), name: str(i, 'name'), symbol: str(i, 'symbol'), uri: str(i, 'uri') })];
    case 'buy':
      return gm.buildBuyInstructions({ cluster: C, buyer: str(i, 'buyer'), mint: str(i, 'mint'), solIn: b(str(i, 'solIn')), minTokensOut: b(str(i, 'minTokensOut')) });
    case 'sell':
      return [gm.buildSellInstruction({ cluster: C, seller: str(i, 'seller'), mint: str(i, 'mint'), tokensIn: b(str(i, 'tokensIn')), minSolOut: b(str(i, 'minSolOut')) })];
    case 'migrate':
      assert.equal(i['alternativeAmmConfig'], null);
      return [gm.buildMigrateInstruction({ cluster: C, payer: str(i, 'payer'), mint: str(i, 'mint'), ammConfig: str(i, 'ammConfig') })];
    case 'bet':
      return [gm.buildBetInstruction({ cluster: C, bettor: str(i, 'bettor'), mint: str(i, 'mint'), side: num(i, 'side'), amount: b(str(i, 'amount')) })];
    case 'observe':
      return [gm.buildObserveInstruction({ cluster: C, mint: str(i, 'mint') })];
    case 'settle':
      return [gm.buildSettleInstruction({ cluster: C, mint: str(i, 'mint') })];
    case 'claim':
      return [gm.buildClaimInstruction({ cluster: C, mint: str(i, 'mint'), owner: str(i, 'owner') })];
    default:
      throw new Error(`unknown kind ${v.kind}`);
  }
}

test('every instruction, byte for byte, as the sandbox accepted it', () => {
  const vectors = golden<IxVector[]>('instructions.json');
  const kinds = new Map<string, number>();
  for (const v of vectors) {
    assert.equal(v.cluster, 'default');
    const built = build(v).map(ixToJson);
    assert.deepEqual(built, v.instructions, `${v.kind} ${JSON.stringify(v.inputs)}`);
    kinds.set(v.kind, (kinds.get(v.kind) ?? 0) + 1);
    // What went in front in the same transaction: Compute Budget unit limits.
    for (const extra of v.sentWith) {
      const data = fromHex(extra.data);
      assert.equal(data[0], 2);
      const units = (data[1] ?? 0) | ((data[2] ?? 0) << 8) | ((data[3] ?? 0) << 16) | ((data[4] ?? 0) << 24);
      assert.deepEqual(ixToJson(gm.buildSetComputeUnitLimitInstruction(units)), extra);
    }
  }
  for (const kind of ['initialize', 'create_token', 'buy', 'sell', 'migrate', 'bet', 'observe', 'settle', 'claim']) {
    assert.ok((kinds.get(kind) ?? 0) >= 1, `vectors of ${kind}`);
  }
  assert.ok(vectors.length >= 60, `${vectors.length} instruction vectors`);
});

// ---------------------------------------------------------------------------------------
// accounts.json
// ---------------------------------------------------------------------------------------

interface AccountVector {
  kind: 'bondingCurve' | 'launchpadConfig' | 'market' | 'position' | 'metadata';
  label: string;
  address: string;
  owner: string;
  data: string;
  decoded: Record<string, string | number | boolean>;
  derived: Record<string, unknown> | null;
}

/** A decoded object in the JSON form of golden.rs: keys as text, bigints as decimal text. */
function asJson(value: object): Record<string, string | number | boolean> {
  const out: Record<string, string | number | boolean> = {};
  for (const [key, v] of Object.entries(value)) {
    if (typeof v === 'bigint') out[key] = v.toString();
    else if (typeof v === 'number' || typeof v === 'boolean' || typeof v === 'string') out[key] = v;
    else if (v !== null && typeof v === 'object' && typeof (v as PublicKey).toBase58 === 'function') out[key] = (v as PublicKey).toBase58();
    else throw new Error(`cannot compare field ${key}`);
  }
  return out;
}

test('every account decodes to the values the sandbox decoded', () => {
  const vectors = golden<AccountVector[]>('accounts.json');
  const seen = new Set<string>();
  for (const v of vectors) {
    const data = fromHex(v.data);
    seen.add(v.kind);
    switch (v.kind) {
      case 'bondingCurve': {
        const curve = gm.decodeBondingCurve(data);
        assert.deepEqual(asJson(curve), v.decoded, v.label);
        assert.equal(v.owner, k(gm.launchpadProgramId(C)));
        const pda = gm.findBondingCurveAddress(C, curve.mint);
        assert.equal(k(pda.address), v.address);
        assert.equal(pda.bump, curve.bump);
        assert.deepEqual(asJson(gm.exitLoss(gm.reservesOf(curve))), (v.derived as { exitLoss: object }).exitLoss, v.label);
        break;
      }
      case 'launchpadConfig': {
        const config = gm.decodeLaunchpadConfig(data);
        assert.deepEqual(asJson(config), v.decoded, v.label);
        assert.equal(v.owner, k(gm.launchpadProgramId(C)));
        assert.equal(v.address, k(gm.launchpadConfigAddress(C)));
        const d = v.derived as { now: string; tradingPaused: boolean; graduationsOnHold: boolean };
        assert.equal(gm.isLaunchpadPaused(config, b(d.now)), d.tradingPaused, v.label);
        assert.equal(gm.graduationsOnHold(config, b(d.now)), d.graduationsOnHold, v.label);
        break;
      }
      case 'market': {
        const market = gm.decodeMarket(data);
        assert.deepEqual(asJson(market), v.decoded, v.label);
        assert.equal(v.owner, k(gm.graduationMarketsProgramId(C)));
        const pda = gm.findMarketAddress(C, market.mint);
        assert.equal(k(pda.address), v.address);
        assert.equal(pda.bump, market.bump);
        const share = gm.yesShareBps(market);
        assert.equal(share === null ? null : share.toString(), (v.derived as { yesShareBps: string | null }).yesShareBps);
        break;
      }
      case 'position': {
        const position = gm.decodePosition(data);
        assert.deepEqual(asJson(position), v.decoded, v.label);
        assert.equal(v.owner, k(gm.graduationMarketsProgramId(C)));
        const pda = gm.findPositionAddress(C, position.market, position.owner);
        assert.equal(k(pda.address), v.address);
        assert.equal(pda.bump, position.bump);
        break;
      }
      case 'metadata': {
        const meta = gm.decodeTokenMetadata(data);
        assert.deepEqual(asJson(meta), v.decoded, v.label);
        assert.equal(v.owner, gm.WELL_KNOWN.metaplexProgram);
        assert.equal(k(gm.metadataAddress(meta.mint)), v.address);
        break;
      }
      default:
        throw new Error(`unknown kind ${String(v.kind)}`);
    }
  }
  assert.deepEqual([...seen].sort(), ['bondingCurve', 'launchpadConfig', 'market', 'metadata', 'position']);
  // The states DESIGN.md 3.3 asks for are among them.
  const markets = vectors.filter((v) => v.kind === 'market').map((v) => gm.decodeMarket(fromHex(v.data)));
  for (const state of [0, 1, 2, 3, 4]) assert.ok(markets.some((m) => m.state === state), `a market in state ${state}`);
  assert.ok(markets.some((m) => m.state === 0 && m.halfSoldSeen), 'a market marked half sold');
  assert.ok(markets.some((m) => m.state === 0 && m.haltSeen), 'a market marked halted');
  const curves = vectors.filter((v) => v.kind === 'bondingCurve').map((v) => gm.decodeBondingCurve(fromHex(v.data)));
  assert.ok(curves.some((c) => c.realTokenReserves === gm.CURVE_SUPPLY), 'a new curve');
  assert.ok(curves.some((c) => c.realTokenReserves < gm.MIN_TOKENS_LEFT && c.realTokenReserves > 0n), 'a curve past half');
  assert.ok(curves.some((c) => c.complete && !c.migrated), 'a sold-out curve');
  assert.ok(curves.some((c) => c.migrated), 'a migrated curve');
  const configs = vectors.filter((v) => v.kind === 'launchpadConfig').map((v) => gm.decodeLaunchpadConfig(fromHex(v.data)));
  assert.ok(configs.some((c) => c.paused), 'a paused Config');
  assert.ok(configs.some((c) => c.graduationHoldUntil > 0n), 'a held Config');
  const names = vectors.filter((v) => v.kind === 'metadata').map((v) => gm.decodeTokenMetadata(fromHex(v.data)).name);
  assert.ok(names.includes('Golden Alpha \u{1F680}'), 'a name with a 4-byte character');
});

test('decoders refuse data that is not such an account', () => {
  const vectors = golden<AccountVector[]>('accounts.json');
  const one = (kind: AccountVector['kind']): Uint8Array => {
    const v = vectors.find((x) => x.kind === kind);
    if (v === undefined) throw new Error(kind);
    return fromHex(v.data);
  };
  const decoders: [AccountVector['kind'], (d: Uint8Array) => unknown][] = [
    ['bondingCurve', gm.decodeBondingCurve],
    ['launchpadConfig', gm.decodeLaunchpadConfig],
    ['market', gm.decodeMarket],
    ['position', gm.decodePosition],
  ];
  for (const [kind, decode] of decoders) {
    const data = one(kind);
    assert.doesNotThrow(() => decode(data));
    assert.throws(() => decode(data.slice(0, data.length - 1)), RangeError, `${kind}: one byte short`);
    assert.throws(() => decode(new Uint8Array([...data, 0])), RangeError, `${kind}: one byte long`);
    const wrong = data.slice();
    wrong[0] = (wrong[0] ?? 0) ^ 1;
    assert.throws(() => decode(wrong), RangeError, `${kind}: wrong discriminator`);
  }
  // Each kind refuses another kind's bytes.
  assert.throws(() => gm.decodeMarket(one('position')), RangeError);
  assert.throws(() => gm.decodePosition(one('market')), RangeError);
  // Values the program never writes.
  const market = one('market');
  for (const [offset, value] of [[80, 5], [82, 2], [83, 2], [84, 1], [111, 1]] as const) {
    const bad = market.slice();
    bad[offset] = value;
    assert.throws(() => gm.decodeMarket(bad), RangeError, `market byte ${offset} = ${value}`);
  }
  const curve = one('bondingCurve');
  const badCurve = curve.slice();
  badCurve[88] = 2;
  assert.throws(() => gm.decodeBondingCurve(badCurve), RangeError, 'complete = 2');
  const config = one('launchpadConfig');
  const badConfig = config.slice();
  badConfig[146] = 7;
  assert.throws(() => gm.decodeLaunchpadConfig(badConfig), RangeError, 'paused = 7');
  // Metadata: not MetadataV1, a name longer than 32 bytes, invalid UTF-8, truncated.
  const meta = one('metadata');
  const notV1 = meta.slice();
  notV1[0] = 5;
  assert.throws(() => gm.decodeTokenMetadata(notV1), RangeError);
  const longName = meta.slice();
  longName[65] = 33;
  assert.throws(() => gm.decodeTokenMetadata(longName), RangeError);
  const badUtf8 = meta.slice();
  badUtf8[69] = 0xff;
  assert.throws(() => gm.decodeTokenMetadata(badUtf8), RangeError);
  assert.throws(() => gm.decodeTokenMetadata(meta.slice(0, 80)), RangeError);
});

// ---------------------------------------------------------------------------------------
// quotes.json
// ---------------------------------------------------------------------------------------

interface BuyResultJson { tokensOut: string; solToCurve: string; fee: string; completes: boolean; reservesAfter: ReservesJson }
interface SellResultJson { solFromCurve: string; fee: string; solToSeller: string; reservesAfter: ReservesJson }
interface ErrorJson { error: string; code: number }
interface QuotesJson {
  buys: {
    label: string; feeBps: number; reservesBefore: ReservesJson; solIn: string; slippageBps: number;
    exitLossBefore: { cost: string; back: string; loss: string };
    minTokensOut?: string; refusedMinTokensOut?: string; result: BuyResultJson | ErrorJson;
  }[];
  sells: {
    label: string; feeBps: number; reservesBefore: ReservesJson; tokensIn: string; slippageBps: number;
    minSolOut?: string; refusedMinSolOut?: string; result: SellResultJson | ErrorJson;
  }[];
  buyRest: {
    label: string; feeBps: number; reservesBefore: ReservesJson; tokensOut: string; cost: string; fee: string;
    total: string; margin: string; budget: string; slippageBps: number; minTokensOut: string;
  }[];
  slippage: { amount: string; slippageBps: number; minOut: string | null }[];
}

function isError(result: object): result is ErrorJson {
  return 'error' in result;
}

function refusedWith(fn: () => unknown, expected: ErrorJson, label: string): void {
  assert.throws(
    fn,
    (e: unknown) => e instanceof gm.CurveError && e.kind === expected.error && e.code === expected.code,
    `${label}: expected the launchpad's ${expected.error} (${expected.code})`,
  );
}

test('every purchase quote equals what the launchpad did', () => {
  const q = golden<QuotesJson>('quotes.json');
  const fees = new Set<number>();
  let completing = 0;
  let refused = 0;
  for (const v of q.buys) {
    fees.add(v.feeBps);
    const r = reserves(v.reservesBefore);
    assert.deepEqual(asJson(gm.exitLoss(r)), v.exitLossBefore, v.label);
    if (isError(v.result)) {
      refusedWith(() => gm.quoteBuy(r, b(v.solIn), v.feeBps), v.result, v.label);
      refused += 1;
      continue;
    }
    const quote = gm.quoteBuy(r, b(v.solIn), v.feeBps);
    const want = v.result;
    assert.deepEqual(
      { tokensOut: quote.tokensOut.toString(), solToCurve: quote.solToCurve.toString(), fee: quote.fee.toString(), completes: quote.completes, reservesAfter: asJson(quote.reservesAfter) },
      { ...want, reservesAfter: want.reservesAfter },
      v.label,
    );
    assert.equal(gm.minOut(quote.tokensOut, v.slippageBps).toString(), v.minTokensOut, `${v.label}: slippage limit`);
    if (v.refusedMinTokensOut !== undefined) assert.equal(b(v.refusedMinTokensOut), quote.tokensOut + 1n);
    if (quote.completes) completing += 1;
  }
  assert.deepEqual([...fees].sort((x, y) => x - y), [0, 1, 50, 100, 137, 200]);
  assert.ok(q.buys.length >= 100, `${q.buys.length} purchases`);
  assert.ok(completing >= 8, `${completing} last purchases`);
  assert.ok(refused >= 10, `${refused} refused purchases`);
});

test('every sale quote equals what the launchpad did', () => {
  const q = golden<QuotesJson>('quotes.json');
  let refused = 0;
  for (const v of q.sells) {
    const r = reserves(v.reservesBefore);
    if (isError(v.result)) {
      refusedWith(() => gm.quoteSell(r, b(v.tokensIn), v.feeBps), v.result, v.label);
      refused += 1;
      continue;
    }
    const quote = gm.quoteSell(r, b(v.tokensIn), v.feeBps);
    const want = v.result;
    assert.deepEqual(
      { solFromCurve: quote.solFromCurve.toString(), fee: quote.fee.toString(), solToSeller: quote.solToSeller.toString(), reservesAfter: asJson(quote.reservesAfter) },
      { ...want, reservesAfter: want.reservesAfter },
      v.label,
    );
    assert.equal(gm.minOut(quote.solToSeller, v.slippageBps).toString(), v.minSolOut, `${v.label}: slippage limit`);
    if (v.refusedMinSolOut !== undefined) assert.equal(b(v.refusedMinSolOut), quote.solToSeller + 1n);
  }
  assert.ok(q.sells.length >= 30, `${q.sells.length} sales`);
  assert.ok(refused >= 12, `${refused} refused sales`);
});

test('"buy what is left": price, budget and limit', () => {
  const q = golden<QuotesJson>('quotes.json');
  for (const v of q.buyRest) {
    const r = reserves(v.reservesBefore);
    const rest = gm.quoteBuyRest(r, v.feeBps);
    assert.deepEqual(asJson(rest), { tokensOut: v.tokensOut, cost: v.cost, fee: v.fee, total: v.total, budget: v.budget }, v.label);
    assert.equal(rest.budget, rest.total + b(v.margin));
    assert.equal(gm.minOut(rest.tokensOut, v.slippageBps).toString(), v.minTokensOut);
    // With that budget the launchpad sells exactly the rest and charges only the total.
    const quote = gm.quoteBuy(r, rest.budget, v.feeBps);
    assert.ok(quote.completes && quote.tokensOut === rest.tokensOut && gm.totalCost(quote) === rest.total);
  }
  assert.ok(q.buyRest.length >= 9);
});

test('slippage limits as INTEGRATION.md section 3 defines them, and no slippage above 10%', () => {
  const q = golden<QuotesJson>('quotes.json');
  let refused = 0;
  for (const v of q.slippage) {
    if (v.minOut === null) {
      assert.ok(v.slippageBps > gm.MAX_SLIPPAGE_BPS);
      assert.throws(() => gm.minOut(b(v.amount), v.slippageBps), RangeError, JSON.stringify(v));
      refused += 1;
      continue;
    }
    assert.equal(gm.minOut(b(v.amount), v.slippageBps).toString(), v.minOut, JSON.stringify(v));
  }
  assert.ok(q.slippage.length >= 100);
  assert.equal(refused, 30, '1,001, 9,999 and 10,000 basis points, for each amount');
});

test('every golden file says which of its values the sandbox observed and which rules it only restates', () => {
  for (const name of ['constants.json', 'addresses.json', 'instructions.json', 'accounts.json', 'quotes.json', 'market_rules.json', 'raydium.json', 'shapes.json']) {
    const text = readFileSync(new URL(`../golden/${name}`, import.meta.url), 'utf8');
    const file = JSON.parse(text) as { about?: unknown; observed?: unknown; specified?: unknown };
    for (const field of ['about', 'observed', 'specified'] as const) {
      const value = file[field];
      assert.ok(typeof value === 'string' && value.length > 10, `${name}: ${field}`);
    }
  }
});

// ---------------------------------------------------------------------------------------
// market_rules.json
// ---------------------------------------------------------------------------------------

interface StateJson { now: string; curve: string; config: string; market: string | null; position: string | null }
interface ResultJson { accepted: boolean; code?: number; name?: string; state?: number; halfSoldSeen?: boolean; haltSeen?: boolean }
interface RulesJson {
  betChecks: { label: string; side: number; amount: string; roomLeft: string | null; state: StateJson; result: ResultJson }[];
  observeChecks: { label: string; state: StateJson; result: ResultJson }[];
  settleChecks: { label: string; state: StateJson; result: ResultJson }[];
  claims: { label: string; market: string; position: string; paid: string }[];
  predictions: { label: string; side: number; amount: string; marketBefore: string | null; positionBefore: string | null; payoutIfWins: string; observedClaim: string }[];
}

function view(s: StateJson): gm.MarketView {
  return {
    market: s.market === null ? null : gm.decodeMarket(fromHex(s.market)),
    curve: gm.decodeBondingCurve(fromHex(s.curve)),
    config: gm.decodeLaunchpadConfig(fromHex(s.config)),
    now: b(s.now),
  };
}

test('bets: the module refuses exactly what the program refused, with the same error', () => {
  const rules = golden<RulesJson>('market_rules.json');
  const codes = new Set<number>();
  let accepted = 0;
  for (const v of rules.betChecks) {
    const base = view(v.state);
    const position = v.state.position === null ? null : gm.decodePosition(fromHex(v.state.position));
    const got = gm.checkBetRules({ ...base, position, side: v.side, amount: b(v.amount) });
    if (v.result.accepted) {
      assert.equal(got, null, `${v.label}: the program accepted it`);
      assert.deepEqual(gm.bettingStatus(base), { open: true }, v.label);
      accepted += 1;
    } else {
      assert.ok(got !== null, `${v.label}: the program refused it`);
      assert.equal(got.code, v.result.code, v.label);
      assert.equal(got.name, v.result.name, v.label);
      codes.add(got.code);
      const status = gm.bettingStatus(base);
      if (got.code >= 6004 && got.code <= 6008) {
        assert.ok(!status.open && status.refusal.code === got.code, `${v.label}: betting status`);
      }
    }
    if (v.roomLeft !== null) assert.equal(gm.roomLeft(base.market, position, v.side).room.toString(), v.roomLeft, `${v.label}: room left`);
  }
  assert.deepEqual([...codes].sort(), [6000, 6001, 6004, 6005, 6006, 6007, 6008, 6009, 6010]);
  assert.ok(accepted >= 15);
});

test('observe: the module predicts what the program did', () => {
  const rules = golden<RulesJson>('market_rules.json');
  const codes = new Set<number>();
  for (const v of rules.observeChecks) {
    const got = gm.observeOutcome(view(v.state));
    if (v.result.accepted) {
      assert.deepEqual(got, { accepted: true, halfSoldSeen: v.result.halfSoldSeen, haltSeen: v.result.haltSeen }, v.label);
    } else {
      assert.ok(!got.accepted, v.label);
      assert.equal(got.refusal.code, v.result.code, v.label);
      codes.add(got.refusal.code);
    }
  }
  assert.deepEqual([...codes].sort(), [3012, 6004, 6013]);
});

test('settle: the module predicts what the program did', () => {
  const rules = golden<RulesJson>('market_rules.json');
  const codes = new Set<number>();
  const states = new Set<number>();
  for (const v of rules.settleChecks) {
    const got = gm.settleOutcome(view(v.state));
    if (v.result.accepted) {
      assert.deepEqual(got, { accepted: true, state: v.result.state }, v.label);
      states.add(v.result.state ?? -1);
    } else {
      assert.ok(!got.accepted, v.label);
      assert.equal(got.refusal.code, v.result.code, v.label);
      codes.add(got.refusal.code);
    }
  }
  assert.deepEqual([...codes].sort(), [3012, 6004, 6011]);
  assert.deepEqual([...states].sort(), [1, 2, 3, 4]);
  // The rows of the limit's change were replayed too: tokens on both sides of
  // OLD_LIMIT_BEFORE, a new token still too early after 24 hours and 60 seconds, and a new
  // token sold out more than 24 hours after creation that won YES.
  const decoded = rules.settleChecks.flatMap((v) => (v.state.market === null ? [] : [{ v, m: gm.decodeMarket(fromHex(v.state.market)), c: gm.decodeBondingCurve(fromHex(v.state.curve)) }]));
  const fresh = decoded.filter(({ m }) => m.createdAt >= gm.OLD_LIMIT_BEFORE);
  assert.ok(decoded.some(({ m }) => m.createdAt === gm.OLD_LIMIT_BEFORE - 1n), 'a token created one second before the change');
  assert.equal(fresh.length, 4, 'settle checks of tokens created at or after the change');
  assert.ok(fresh.some(({ v, m }) => !v.result.accepted && v.result.code === 6011 && b(v.state.now) - m.createdAt >= gm.OLD_OUTCOME_SECONDS + gm.SETTLE_GRACE_SECONDS));
  assert.ok(fresh.some(({ v, m, c }) => v.result.state === gm.STATE_YES_WON && c.completedAt - m.createdAt > gm.OLD_OUTCOME_SECONDS));
});

test('claims: the module computes what every claim paid', () => {
  const rules = golden<RulesJson>('market_rules.json');
  for (const v of rules.claims) {
    const paid = gm.claimAmountOf(gm.decodeMarket(fromHex(v.market)), gm.decodePosition(fromHex(v.position)));
    assert.equal(paid.toString(), v.paid, v.label);
  }
  assert.ok(rules.claims.length >= 15);
  assert.ok(rules.claims.some((v) => v.paid === '0'), 'a loser is paid 0');
});

test('a payout shown before a bet is what the claim paid', () => {
  const rules = golden<RulesJson>('market_rules.json');
  for (const v of rules.predictions) {
    const market = v.marketBefore === null ? null : gm.decodeMarket(fromHex(v.marketBefore));
    const position = v.positionBefore === null ? null : gm.decodePosition(fromHex(v.positionBefore));
    const shown = gm.payoutIfWins(market, position, v.side, b(v.amount));
    assert.equal(shown.toString(), v.payoutIfWins, v.label);
    assert.equal(shown.toString(), v.observedClaim, v.label);
  }
  assert.ok(rules.predictions.length >= 2);
});

test('the raw account data in the vectors is what the decoders read', () => {
  // A round trip of the hex helper over every account, so a comparison above cannot pass
  // on data the helper changed.
  for (const v of golden<AccountVector[]>('accounts.json')) assert.equal(hex(fromHex(v.data)), v.data);
});
