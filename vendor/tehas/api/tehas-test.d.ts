// The types of tehas plugin tests, written by `cargo xtask plugin-types --root .`
// from api/wit. Do not edit: change the WIT and run it again. Read it
// with tehas.d.ts, whose modules it does not repeat.

declare module 'tehas-test' {
  export * as fake from 'tehas:plugin/fake@2.0.0';
  /** Registers a case. Its body runs when the tests run; a throw fails it. */
  export function test(name: string, body: () => void): void;
  export const assert: Assert;
  /** The export of the plugin-test world: a test file re-exports it. */
  export const tests: { run(filter: string | undefined): Case[] };
  export type Case = import('tehas:plugin/tests@2.0.0').Case;
  export interface Assert {
    ok(value: unknown, message?: string): asserts value;
    /** Object.is. */
    equal<T>(actual: T, expected: T, message?: string): void;
    /** Records, arrays and bytes, compared by value. */
    deepEqual<T>(actual: T, expected: T, message?: string): void;
    /**
     * Answers what body threw. With a tag, it must be a host function's
     * error of that case.
     */
    throws(body: () => unknown, tag?: import('tehas:plugin/types@2.0.0').Error['tag'], message?: string): unknown;
    fail(message?: string): never;
  }
}

declare module 'tehas:plugin/plugin-test@2.0.0' {
  export type * as TehasPluginFake200 from 'tehas:plugin/fake@2.0.0'; // import tehas:plugin/fake@2.0.0
  export type * as TehasPluginFs200 from 'tehas:plugin/fs@2.0.0'; // import tehas:plugin/fs@2.0.0
  export type * as TehasPluginGit200 from 'tehas:plugin/git@2.0.0'; // import tehas:plugin/git@2.0.0
  export type * as TehasPluginLog200 from 'tehas:plugin/log@2.0.0'; // import tehas:plugin/log@2.0.0
  export type * as TehasPluginModel200 from 'tehas:plugin/model@2.0.0'; // import tehas:plugin/model@2.0.0
  export type * as TehasPluginRun200 from 'tehas:plugin/run@2.0.0'; // import tehas:plugin/run@2.0.0
  export type * as TehasPluginTypes200 from 'tehas:plugin/types@2.0.0'; // import tehas:plugin/types@2.0.0
  export type * as TehasPluginWasm200 from 'tehas:plugin/wasm@2.0.0'; // import tehas:plugin/wasm@2.0.0
  export * as tests from 'tehas:plugin/tests@2.0.0'; // export tehas:plugin/tests@2.0.0
  export * as driver from 'tehas:plugin/driver@2.0.0'; // export tehas:plugin/driver@2.0.0
}

declare module 'tehas:plugin/fake@2.0.0' {
  /**
   * The run's grants, as the manifest's asks words (product, history,
   * model:<tokens>, keep, ...), in place of the manifest's own. A word that
   * is no ask is refused.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function grants(asks: Array<string>): void;
  /**
   * Puts a file at a run path under any root, read-only ones included
   * (/product, /feed/<name>.json, ...). A path outside the roots, a link or
   * ".." is refused.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function file(path: string, data: Uint8Array): void;
  /**
   * Adds a commit on top of the history and makes it the head. Answers its
   * sha. The product's files follow the head.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function commit(spec: CommitSpec): string;
  /**
   * Leaves a path out of the narrow view at every commit, as a secret file
   * is left out.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function leaveOut(path: string): void;
  /**
   * Queues the next answer of model.chat. With none queued, model.chat
   * fails with unavailable.
   */
  export function answer(next: ChatAnswer): void;
  /**
   * Makes the next call of a function fail with err. name is as in
   * api/wit/functions.txt; another name is refused.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function fail(name: string, err: Error): void;
  /**
   * The bytes the run wrote at a path. Missing when it wrote none there.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function written(path: string): Uint8Array;
  /**
   * The paths the run wrote or removed, in order.
   */
  export function writes(): Array<string>;
  /**
   * The requests model.chat was given, in order.
   */
  export function asked(): Array<ChatRequest>;
  /**
   * The run's log lines, in order.
   */
  export function logged(): Array<string>;
  /**
   * Back to the start: the manifest's grants, and no files, history,
   * answers, failures, writes or log lines.
   */
  export function reset(): void;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  export type ChatRequest = import('tehas:plugin/model@2.0.0').ChatRequest;
  export type ChatAnswer = import('tehas:plugin/model@2.0.0').ChatAnswer;
  /**
   * A change to one file in a commit.
   */
  export interface FileChange {
    path: string,
    /**
     * The file's new bytes; none removes it.
     */
    data?: Uint8Array,
  }
  export interface CommitSpec {
    subject: string,
    author: string,
    /**
     * Seconds since the Unix epoch.
     */
    time: number,
    changes: Array<FileChange>,
  }
}

declare module 'tehas:plugin/tests@2.0.0' {
  /**
   * Runs the cases whose names contain filter, or all of them, in the
   * order they were registered.
   */
  export function run(filter: string | undefined): Array<Case>;
  export interface Case {
    name: string,
    /**
     * Why the case failed; none when it passed.
     */
    failure?: string,
  }
}
