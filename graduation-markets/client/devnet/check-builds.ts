// check-builds.ts: run before any devnet deployment. For the exact two .so files that
// would be deployed it prints size and SHA-256 and proves from their bytes which program
// ids and launchpad addresses they hold:
// - the launchpad's devnet build must contain 4d5n...bfYG and Raydium's devnet program and
//   neither the mainnet launchpad id nor mainnet Raydium;
// - graduation_markets' devnet build must contain 7zge...35GJ, 4d5n...bfYG and
//   FhpZ...uZkr and none of the default ones.
// It also refuses a build older than its source, and a launchpad devnet source that is not
// file for file the audited source. Any mismatch: REFUSED and exit code 1.
//
// With --deployed (and an RPC, devnet only) it instead compares the programs deployed at
// the two devnet ids with the same two files, byte for byte. It reads; it never sends.
//
//   node devnet/check-builds.ts
//   node --env-file-if-exists=.env devnet/check-builds.ts --deployed

import { PublicKey } from '@solana/web3.js';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { CLUSTER_ADDRESSES } from '../gradmarket.ts';
import {
  BPF_LOADER_UPGRADEABLE, GRADUATION_MARKETS_DEVNET, LAUNCHPAD_DEVNET, checkBinary, compareTrees, decodeProgramData,
  deployedMatches, programDataAddressOf, sha256Hex, stalenessProblem,
} from '../lib/build-check.ts';
import type { BuildExpectation } from '../lib/build-check.ts';
import { openChain, parseArgs, runMode } from '../lib/runtime.ts';

// Defaults: the files on this PC, relative to this script (client/devnet/).
const here = (relative: string): string => fileURLToPath(new URL(relative, import.meta.url));
const DEFAULTS = {
  launchpadSo: here('../../../launchpad-devnet-build/target/deploy/dumfun.so'),
  launchpadSrc: here('../../../launchpad-devnet-build/programs/dumfun'),
  auditedSrc: here('../../../bonding-curve-mainnet/programs/dumfun'),
  programSo: here('../../target/deploy-devnet/graduation_markets.so'),
  programSrc: here('../../programs/graduation_markets'),
  workspace: here('../..'),
};

const HELP = `check-builds.ts: proves which addresses the two devnet .so files hold; refuses on any mismatch.
  --launchpad-so PATH   default: launchpad-devnet-build/target/deploy/dumfun.so
  --program-so PATH     default: graduation-markets/target/deploy-devnet/graduation_markets.so
  --launchpad-src DIR   the launchpad devnet build's crate (default: launchpad-devnet-build/programs/dumfun)
  --audited-src DIR     the audited launchpad crate (default: bonding-curve-mainnet/programs/dumfun)
  --program-src DIR     graduation_markets' crate (default: graduation-markets/programs/graduation_markets)
  --only NAME           launchpad or program: check one file only (the two are deployed on different days)
  --deployed            compare the programs deployed on devnet with these files (needs --rpc or GM_RPC_URL)`;

interface FileInfo {
  readonly path: string;
  readonly mtimeMs: number;
}

/** Every file under `dir` that goes into a build: .rs sources and Cargo.toml. */
function sourceFiles(dir: string): FileInfo[] {
  const out: FileInfo[] = [];
  const walk = (d: string): void => {
    for (const name of readdirSync(d)) {
      if (name === 'target' || name.startsWith('.')) continue;
      const p = `${d}/${name}`;
      const st = statSync(p);
      if (st.isDirectory()) walk(p);
      else if (name.endsWith('.rs') || name === 'Cargo.toml') out.push({ path: p, mtimeMs: st.mtimeMs });
    }
  };
  walk(dir);
  return out;
}

function tree(dir: string): Map<string, string> {
  const map = new Map<string, string>();
  for (const f of sourceFiles(dir)) map.set(f.path.slice(dir.length + 1), sha256Hex(readFileSync(f.path)));
  return map;
}

function checkFile(path: string, expectation: BuildExpectation, problems: string[]): Uint8Array | null {
  let bytes: Uint8Array;
  try {
    bytes = readFileSync(path);
  } catch {
    problems.push(`${expectation.what}: cannot read ${path}`);
    return null;
  }
  const report = checkBinary(bytes, expectation);
  console.log(`${expectation.what}\n  file    ${path}\n  size    ${report.size} bytes\n  sha256  ${report.sha256}`);
  for (const l of report.lines) console.log(l);
  problems.push(...report.problems);
  return bytes;
}

async function checkDeployed(args: ReturnType<typeof parseArgs>, files: readonly { label: string; programId: string; bytes: Uint8Array | null }[], problems: string[]): Promise<void> {
  const mode = runMode(args, process.env, true);
  if (mode.snapshotPath !== null) throw new Error('--deployed reads devnet itself, not a snapshot');
  const { chain } = await openChain(mode);
  for (const f of files) {
    const programId = new PublicKey(f.programId);
    const [program] = await chain.accounts([programId]);
    if (program === null || program === undefined) {
      problems.push(`${f.label}: nothing is deployed at ${f.programId}`);
      continue;
    }
    if (!program.owner.equals(BPF_LOADER_UPGRADEABLE) || !program.executable) {
      problems.push(`${f.label}: ${f.programId} is not an upgradeable program`);
      continue;
    }
    const programData = programDataAddressOf(program.data);
    const [pd] = await chain.accounts([programData]);
    if (pd === null || pd === undefined || !pd.owner.equals(BPF_LOADER_UPGRADEABLE)) {
      problems.push(`${f.label}: its ProgramData ${programData.toBase58()} is missing`);
      continue;
    }
    const decoded = decodeProgramData(pd.data);
    const same = f.bytes !== null && deployedMatches(pd.data, f.bytes);
    console.log(`${f.label} at ${f.programId}\n  ProgramData ${programData.toBase58()}\n  upgrade authority ${decoded.upgradeAuthority?.toBase58() ?? 'none'}\n  deployed bytes are the local file: ${same ? 'YES' : 'NO'}`);
    if (!same) problems.push(`${f.label}: the deployed program is not the local file`);
  }
}

async function main(): Promise<void> {
  const args = parseArgs(process.argv.slice(2), {
    flags: ['help', 'deployed'],
    values: ['only', 'launchpad-so', 'program-so', 'launchpad-src', 'audited-src', 'program-src', 'rpc'],
  });
  if (args.flags.has('help')) {
    console.log(HELP);
    return;
  }
  const only = args.values.get('only');
  if (only !== undefined && only !== 'launchpad' && only !== 'program') throw new Error('--only must be launchpad or program');
  const doLaunchpad = only !== 'program';
  const doProgram = only !== 'launchpad';
  const launchpadSo = args.values.get('launchpad-so') ?? DEFAULTS.launchpadSo;
  const programSo = args.values.get('program-so') ?? DEFAULTS.programSo;
  const problems: string[] = [];
  const optional = <T>(fn: () => T, fallback: T): T => {
    try {
      return fn();
    } catch {
      return fallback;
    }
  };

  const launchpadBytes = doLaunchpad ? checkFile(launchpadSo, LAUNCHPAD_DEVNET, problems) : null;
  const programBytes = doProgram ? checkFile(programSo, GRADUATION_MARKETS_DEVNET, problems) : null;
  console.log('');

  if (args.flags.has('deployed')) {
    const targets = [];
    if (doLaunchpad) targets.push({ label: 'launchpad (devnet)', programId: CLUSTER_ADDRESSES.devnet.launchpad, bytes: launchpadBytes });
    if (doProgram) targets.push({ label: 'graduation_markets (devnet)', programId: CLUSTER_ADDRESSES.devnet.graduationMarkets, bytes: programBytes });
    await checkDeployed(args, targets, problems);
  } else {
    const builds: [string, string, FileInfo[]][] = [];
    if (doLaunchpad) {
      // The launchpad's devnet source must be the audited source, file for file.
      const launchpadSrc = args.values.get('launchpad-src') ?? DEFAULTS.launchpadSrc;
      const auditedSrc = args.values.get('audited-src') ?? DEFAULTS.auditedSrc;
      try {
        const diff = compareTrees(tree(launchpadSrc), tree(auditedSrc));
        console.log(`launchpad devnet source vs the audited source: ${diff.length === 0 ? 'identical' : `${diff.length} difference(s)`}`);
        for (const d of diff) problems.push(`launchpad devnet source: ${d}`);
      } catch {
        problems.push('cannot read the launchpad sources to compare them');
      }
      builds.push([LAUNCHPAD_DEVNET.what, launchpadSo, optional(() => sourceFiles(launchpadSrc), [])]);
    }
    if (doProgram) {
      const programSrc = args.values.get('program-src');
      const sources = optional(() => sourceFiles(programSrc ?? DEFAULTS.programSrc), []);
      if (programSrc === undefined) {
        // The workspace's Cargo.toml and Cargo.lock go into the build too.
        for (const name of ['Cargo.toml', 'Cargo.lock']) {
          const path = `${DEFAULTS.workspace}/${name}`;
          const info = optional(() => ({ path, mtimeMs: statSync(path).mtimeMs }), null);
          if (info !== null) sources.push(info);
        }
      }
      builds.push([GRADUATION_MARKETS_DEVNET.what, programSo, sources]);
    }
    // No build may be older than its source.
    for (const [what, so, sources] of builds) {
      try {
        const problem = stalenessProblem(what, statSync(so).mtimeMs, sources);
        console.log(problem === null ? `${what}: newer than every source file` : problem);
        if (problem !== null) problems.push(problem);
      } catch {
        problems.push(`${what}: cannot read the build's time`);
      }
    }
  }

  console.log('');
  if (problems.length > 0) {
    console.log('REFUSED. Do not deploy:');
    for (const p of problems) console.log(`  - ${p}`);
    process.exitCode = 1;
  } else {
    console.log(args.flags.has('deployed') ? 'OK: what is deployed is exactly the checked file(s).' : 'OK: the file(s) hold exactly the devnet addresses.');
  }
}

main().catch((e: unknown) => {
  console.error(`REFUSED: ${e instanceof Error ? e.message : String(e)}`);
  process.exitCode = 1;
});
