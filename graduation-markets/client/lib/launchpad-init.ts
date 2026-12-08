// The launchpad's devnet `initialize` (DESIGN.md 5.3): a 1% fee, a 0.25 SOL migration fee
// and Raydium's devnet fee tier 0, signed by the program's upgrade authority. The checks
// before it is sent are pure: given these accounts, would the launchpad take it?

import type { PublicKey, TransactionInstruction } from '@solana/web3.js';
import * as gm from '../gradmarket.ts';
import { BPF_LOADER_UPGRADEABLE, decodeProgramData, deployedMatches, programDataAddressOf } from './build-check.ts';
import { decodeAmmConfigTradeFeeRate } from './raydium.ts';
import type { AccountSnapshot } from './runtime.ts';

export const DEVNET_INITIALIZE = Object.freeze({
  feeBps: 100,
  migrationFee: 250_000_000n,
  ammConfig: gm.CLUSTER_ADDRESSES.devnet.raydiumAmmConfig0,
});

/** The one instruction, for the devnet ids. */
export function initializeInstructions(authority: PublicKey): TransactionInstruction[] {
  return [gm.buildInitializeInstruction({ cluster: 'devnet', authority, ammConfig: DEVNET_INITIALIZE.ammConfig, feeBps: DEVNET_INITIALIZE.feeBps, migrationFee: DEVNET_INITIALIZE.migrationFee })];
}

export interface InitializePreflightInput {
  readonly authority: PublicKey;
  /** The accounts at the devnet launchpad id, its ProgramData, its Config, and tier 0. */
  readonly program: AccountSnapshot | null;
  readonly programData: AccountSnapshot | null;
  readonly config: AccountSnapshot | null;
  readonly ammConfig: AccountSnapshot | null;
  /** The checked local devnet build; the deployed program must be exactly this file. */
  readonly localSo: Uint8Array | null;
}

export interface InitializePreflight {
  /** Config exists already: nothing to do. */
  readonly alreadyInitialized: boolean;
  readonly problems: readonly string[];
  readonly lines: readonly string[];
}

export function initializePreflight(input: InitializePreflightInput): InitializePreflight {
  const problems: string[] = [];
  const lines: string[] = [];
  const launchpad = gm.launchpadProgramId('devnet');
  const p = input.program;
  if (p === null) {
    problems.push(`nothing is deployed at the launchpad's devnet id ${launchpad.toBase58()}`);
  } else if (!p.owner.equals(BPF_LOADER_UPGRADEABLE) || !p.executable) {
    problems.push(`${launchpad.toBase58()} is not an upgradeable program`);
  } else {
    try {
      const pd = programDataAddressOf(p.data);
      if (!pd.equals(gm.launchpadProgramDataAddress('devnet'))) problems.push('the program points at another ProgramData account');
    } catch (e) {
      problems.push(e instanceof Error ? e.message : String(e));
    }
  }
  const pdAccount = input.programData;
  if (pdAccount === null || !pdAccount.owner.equals(BPF_LOADER_UPGRADEABLE)) {
    problems.push('the launchpad\'s ProgramData account is missing');
  } else {
    try {
      const decoded = decodeProgramData(pdAccount.data);
      lines.push(`upgrade authority on chain: ${decoded.upgradeAuthority?.toBase58() ?? 'none'}`);
      if (decoded.upgradeAuthority === null || !decoded.upgradeAuthority.equals(input.authority)) {
        problems.push('the keypair given is not the launchpad\'s upgrade authority: initialize would be refused (NotUpgradeAuthority)');
      }
      if (input.localSo === null) {
        problems.push('no local build to compare the deployed program with');
      } else if (!deployedMatches(pdAccount.data, input.localSo)) {
        problems.push('the deployed launchpad is not the checked local devnet build');
      } else {
        lines.push('deployed launchpad = the checked local devnet build: YES');
      }
    } catch (e) {
      problems.push(e instanceof Error ? e.message : String(e));
    }
  }
  const tier = input.ammConfig;
  if (tier === null || !tier.owner.equals(gm.raydiumProgramId('devnet'))) {
    problems.push(`Raydium's devnet fee tier 0 ${DEVNET_INITIALIZE.ammConfig} is missing or not Raydium's`);
  } else {
    try {
      lines.push(`fee tier 0 trade fee: ${decodeAmmConfigTradeFeeRate(tier.data)} per million`);
    } catch (e) {
      problems.push(`fee tier 0: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  let alreadyInitialized = false;
  const c = input.config;
  if (c !== null) {
    if (c.owner.equals(launchpad)) {
      alreadyInitialized = true;
      lines.push('Config exists already: the launchpad is initialized; nothing to send');
    } else {
      problems.push('an account that is not the launchpad\'s sits at the Config address');
    }
  }
  return { alreadyInitialized, problems, lines };
}
