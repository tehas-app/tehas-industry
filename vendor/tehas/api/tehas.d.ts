// The types of tehas plugins, written by `cargo xtask plugin-types --root .`
// from api/wit. Do not edit: change the WIT and run it again.

declare module 'tehas' {
  export * as types from 'tehas:plugin/types@2.0.0';
  export * as fs from 'tehas:plugin/fs@2.0.0';
  export * as git from 'tehas:plugin/git@2.0.0';
  export * as model from 'tehas:plugin/model@2.0.0';
  export * as run from 'tehas:plugin/run@2.0.0';
  export * as wasm from 'tehas:plugin/wasm@2.0.0';
  export * as log from 'tehas:plugin/log@2.0.0';
}

declare module 'tehas:plugin/plugin@2.0.0' {
  export type * as TehasPluginFs200 from 'tehas:plugin/fs@2.0.0'; // import tehas:plugin/fs@2.0.0
  export type * as TehasPluginGit200 from 'tehas:plugin/git@2.0.0'; // import tehas:plugin/git@2.0.0
  export type * as TehasPluginLog200 from 'tehas:plugin/log@2.0.0'; // import tehas:plugin/log@2.0.0
  export type * as TehasPluginModel200 from 'tehas:plugin/model@2.0.0'; // import tehas:plugin/model@2.0.0
  export type * as TehasPluginRun200 from 'tehas:plugin/run@2.0.0'; // import tehas:plugin/run@2.0.0
  export type * as TehasPluginTypes200 from 'tehas:plugin/types@2.0.0'; // import tehas:plugin/types@2.0.0
  export type * as TehasPluginWasm200 from 'tehas:plugin/wasm@2.0.0'; // import tehas:plugin/wasm@2.0.0
  export * as driver from 'tehas:plugin/driver@2.0.0'; // export tehas:plugin/driver@2.0.0
}

declare module 'tehas:plugin/driver@2.0.0' {
  /**
   * ctx is the run's context, JSON by api/plugin-ctx.schema.json: its
   * members only ever grow, and a driver ignores a member it does not
   * know. The answer is JSON too: a gate listener's is a gate answer.
   *
   * @throws {Error} To return the error of the result, throw it, or an `Error` that has it as its `payload`.
   */
  export function run(ctx: string): string;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
}

declare module 'tehas:plugin/fs@2.0.0' {
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function read(path: string): Uint8Array;
  /**
   * The entries under a directory; with recursive, all of them.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function list(path: string, recursive: boolean): Array<Entry>;
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function stat(path: string): FileStat;
  /**
   * Writes a whole file: under /out always, under /state with keep.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function write(path: string, data: Uint8Array): void;
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function remove(path: string): void;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  /**
   * # Variants
   * 
   * ## `"file"`
   * 
   * ## `"dir"`
   * 
   * ## `"other"`
   */
  export type Kind = "file" | "dir" | "other";
  export interface Entry {
    path: string,
    kind: Kind,
  }
  export interface FileStat {
    kind: Kind,
    size: number,
    /**
     * Milliseconds since the Unix epoch.
     */
    mtimeMs: number,
  }
}

declare module 'tehas:plugin/git@2.0.0' {
  /**
   * The commit the run reads.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function head(): string;
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function defaultBranch(): string;
  /**
   * The unified diff from base to head, two revisions.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function diff(base: string, head: string): string;
  /**
   * A file's bytes at a revision.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function show(rev: string, path: string): Uint8Array;
  /**
   * The entries of a directory at a revision; "" is the root.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function tree(rev: string, path: string): Array<TreeEntry>;
  /**
   * A blob's bytes by its hash.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function blob(sha: string): Uint8Array;
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function isAncestor(ancestor: string, rev: string): boolean;
  /**
   * The clone's changes against its head.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function status(): Array<Change>;
  /**
   * At most max commits from rev back, those touching path when given.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function log(rev: string, path: string | undefined, max: number): Array<Commit>;
  /**
   * The tracked files at a revision.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function files(rev: string): Array<string>;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  /**
   * # Variants
   * 
   * ## `"blob"`
   * 
   * ## `"tree"`
   * 
   * ## `"commit"`
   */
  export type ObjectKind = "blob" | "tree" | "commit";
  export interface TreeEntry {
    path: string,
    kind: ObjectKind,
    sha: string,
  }
  export interface Commit {
    sha: string,
    subject: string,
    author: string,
    /**
     * Seconds since the Unix epoch.
     */
    time: number,
    /**
     * The paths the commit changed.
     */
    paths: Array<string>,
  }
  /**
   * # Variants
   * 
   * ## `"added"`
   * 
   * ## `"modified"`
   * 
   * ## `"deleted"`
   * 
   * ## `"renamed"`
   * 
   * ## `"other"`
   */
  export type ChangeKind = "added" | "modified" | "deleted" | "renamed" | "other";
  export interface Change {
    path: string,
    kind: ChangeKind,
  }
}

declare module 'tehas:plugin/log@2.0.0' {
  export function log(line: string): void;
}

declare module 'tehas:plugin/model@2.0.0' {
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function chat(req: ChatRequest): ChatAnswer;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  /**
   * # Variants
   * 
   * ## `"system"`
   * 
   * ## `"user"`
   * 
   * ## `"assistant"`
   */
  export type Role = "system" | "user" | "assistant";
  export interface Message {
    role: Role,
    content: string,
  }
  export interface ChatRequest {
    messages: Array<Message>,
    maxTokens: number,
  }
  export interface ChatAnswer {
    text: string,
    /**
     * The tokens the call used.
     */
    tokens: number,
  }
}

declare module 'tehas:plugin/run@2.0.0' {
  /**
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function module(path: string, argv: Array<string>, env: Array<[string, string]>): Exit;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  export interface Exit {
    stdout: string,
    code: number,
  }
}

declare module 'tehas:plugin/types@2.0.0' {
  export type Error = ErrorNotGranted | ErrorRefused | ErrorMissing | ErrorBudget | ErrorTooLarge | ErrorTimeout | ErrorUnavailable;
  /**
   * The run's grants do not cover the call. Nothing was done.
   */
  export interface ErrorNotGranted {
    tag: 'not-granted',
    val: string,
  }
  /**
   * The call is not allowed as asked: a path outside a granted root, a
   * left-out path, a link, "..", or a bad argument.
   */
  export interface ErrorRefused {
    tag: 'refused',
    val: string,
  }
  /**
   * No such file, commit, module or export.
   */
  export interface ErrorMissing {
    tag: 'missing',
    val: string,
  }
  /**
   * The run's read, token, module or host-call budget is spent.
   */
  export interface ErrorBudget {
    tag: 'budget',
    val: string,
  }
  /**
   * An answer or a write over its cap.
   */
  export interface ErrorTooLarge {
    tag: 'too-large',
    val: string,
  }
  /**
   * The call ran past its deadline, or the run had no time left when
   * it started (operator part 1, H2): a call's deadline is its own,
   * cut to what is left of the run. The run's time answers a host
   * call with `timeout`, never `budget`. A call past its deadline is
   * abandoned and a call that never started is not made; the run goes
   * on or ends on its own limits.
   */
  export interface ErrorTimeout {
    tag: 'timeout',
    val: string,
  }
  /**
   * The host could not serve the call for a reason of its own, not the
   * plugin's, such as a model service that is down. The plugin may
   * handle it, for example by going on without that answer.
   */
  export interface ErrorUnavailable {
    tag: 'unavailable',
    val: string,
  }
}

declare module 'tehas:plugin/wasm@2.0.0' {
  /**
   * A new instance of a module the manifest names.
   *
   * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
   */
  export function load(name: string): Module;
  export type Error = import('tehas:plugin/types@2.0.0').Error;
  
  export class Module implements Disposable {
    /**
     * This type does not have a public constructor.
     */
    private constructor();
    /**
    * Calls an export with numbers in and numbers out.
    *
    * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
    */
    call(name: string, args: Float64Array): Float64Array;
    /**
    * Copies bytes into the module's memory at offset.
    *
    * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
    */
    copyIn(offset: number, data: Uint8Array): void;
    /**
    * Copies len bytes out of the module's memory at offset.
    *
    * @throws {globalThis.Error & { payload: Error }} The error of the result, as the `payload` of the thrown error.
    */
    copyOut(offset: number, len: number): Uint8Array;
    [Symbol.dispose](): void;
  }
}
