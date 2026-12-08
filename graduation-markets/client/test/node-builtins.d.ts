// The few Node built-ins the tests use, declared by hand so that `tsc --noEmit` can check
// the tests without @types/node (this folder installs only @solana/web3.js and typescript).

declare module 'node:test' {
  interface TestContext {
    skip(message?: string): void;
  }
  type TestFn = (t: TestContext) => void | Promise<void>;
  export function test(name: string, fn: TestFn): Promise<void>;
  export function describe(name: string, fn: () => void): void;
}

declare module 'node:assert/strict' {
  interface Assert {
    (value: unknown, message?: string): asserts value;
    ok(value: unknown, message?: string): asserts value;
    equal<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    notEqual(actual: unknown, expected: unknown, message?: string): void;
    deepEqual<T>(actual: unknown, expected: T, message?: string): asserts actual is T;
    throws(fn: () => unknown, expected?: RegExp | ((error: unknown) => boolean) | object, message?: string): void;
    doesNotThrow(fn: () => unknown, message?: string): void;
    match(value: string, pattern: RegExp, message?: string): void;
    fail(message?: string): never;
  }
  const assert: Assert;
  export default assert;
}

declare module 'node:fs' {
  export function readFileSync(path: URL, encoding: 'utf8'): string;
  export function mkdirSync(path: URL, options: { readonly recursive: true }): void;
  export function writeFileSync(path: URL, data: string): void;
}

declare module 'node:crypto' {
  interface Hash {
    update(data: string | Uint8Array): Hash;
    digest(encoding: 'hex'): string;
    digest(): Uint8Array;
  }
  export function createHash(algorithm: 'sha256'): Hash;
}

declare module 'node:module' {
  interface ResolveContext {
    readonly parentURL?: string | undefined;
    readonly conditions?: readonly string[] | undefined;
  }
  interface ResolveResult {
    readonly url: string;
    readonly shortCircuit?: boolean;
  }
  type NextResolve = (specifier: string, context?: ResolveContext) => ResolveResult;
  export function registerHooks(hooks: {
    resolve?: (specifier: string, context: ResolveContext, nextResolve: NextResolve) => ResolveResult;
  }): { deregister(): void };
}
