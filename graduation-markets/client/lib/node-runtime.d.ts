// The few Node built-ins the scripts use, declared by hand: this folder installs only
// @solana/web3.js and typescript, so there is no @types/node. These declarations merge
// with test/node-builtins.d.ts.

declare const process: {
  readonly argv: string[];
  readonly env: { readonly [name: string]: string | undefined };
  exitCode: number | undefined;
  exit(code?: number): never;
};

declare module 'node:fs' {
  interface Stats {
    readonly size: number;
    readonly mtimeMs: number;
    isFile(): boolean;
    isDirectory(): boolean;
  }
  export function readFileSync(path: string | URL): Uint8Array;
  export function readFileSync(path: string | URL, encoding: 'utf8'): string;
  export function statSync(path: string | URL): Stats;
  export function readdirSync(path: string | URL): string[];
  export function existsSync(path: string | URL): boolean;
}

declare module 'node:url' {
  export function fileURLToPath(url: URL | string): string;
  export function pathToFileURL(path: string): URL;
}

declare module 'node:test' {
  export function test(name: string, options: { readonly skip?: boolean | string }, fn: () => void | Promise<void>): Promise<void>;
}
