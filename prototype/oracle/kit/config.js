// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The product's settings, oracle.config.js, read and checked before anything
// runs, and the check of the kit's own files against their hashes. A missing
// or malformed key stops the run with a message that names it; nothing falls
// back to a guess. This module imports only Node's own, so it can refuse a
// changed kit file before any other kit file is loaded.

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** A setting that is missing or malformed. */
export class ConfigError extends Error {}

const KIT = path.dirname(fileURLToPath(import.meta.url));

/** The hash list a repository vendors beside its kit (`prototype/oracle/kit.sha256`), if it is there. */
function vendoredList() {
  const f = path.join(KIT, "..", "kit.sha256");
  return fs.existsSync(f) ? f : undefined;
}

/**
 * The kit files that differ from the hash list `list` (sha256sum format,
 * `<sha256>  kit/<file>`, paths relative to the kit's parent), and those
 * the list leaves out. `list` is ORACLE_KIT_HASHES, else the repository's
 * vendored `kit.sha256` beside the kit; empty when there is neither.
 * @param {string | undefined} list
 * @returns {string[]}
 */
export function checkKit(list = process.env.ORACLE_KIT_HASHES || vendoredList()) {
  if (!list) return [];
  let text;
  try { text = fs.readFileSync(list, "utf8"); } catch (e) { return ["cannot read the hash list " + list + ": " + e.message]; }
  const bad = [];
  const listed = new Set();
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    const m = /^([0-9a-f]{64}) {2}kit\/([^/\s]+)$/.exec(line);
    if (!m) { bad.push("malformed line in " + list + ": " + line); continue; }
    listed.add(m[2]);
    const file = path.join(KIT, m[2]);
    if (!fs.existsSync(file)) { bad.push("kit/" + m[2] + " is listed but missing"); continue; }
    const sum = crypto.createHash("sha256").update(fs.readFileSync(file)).digest("hex");
    if (sum !== m[1]) bad.push("kit/" + m[2] + " differs from its hash in " + list);
  }
  for (const f of fs.readdirSync(KIT)) if (!listed.has(f)) bad.push("kit/" + f + " is not in " + list);
  return bad;
}

/**
 * The settings file: `--config <file>` when given, else oracle.config.js in
 * the current folder, else prototype/oracle/oracle.config.js under it.
 * @param {string | undefined} given
 */
function findConfig(given) {
  if (given) return path.resolve(given);
  for (const f of ["oracle.config.js", path.join("prototype", "oracle", "oracle.config.js")]) {
    if (fs.existsSync(f)) return path.resolve(f);
  }
  throw new ConfigError("no oracle.config.js here or in prototype/oracle/; name one with --config");
}

const TOP = ["prototype", "prototypeBase", "scenarios", "busy", "standIns", "methods", "sample", "built", "browser"];
const BUILT = ["base", "fixture", "page", "reset", "live"];
const FIXTURE = ["command", "args", "ready", "env"];
const PAGE = ["module", "export", "start"];
const RESET = ["path", "body"];
const BROWSER = ["routes", "shown", "checks"];

/**
 * Reads and checks the settings. `needs` names the sections the run uses:
 * "built" for the built target, "browser" for the browser run.
 * Paths in the file are relative to the file's folder; the result has them
 * absolute.
 * @param {string | undefined} given @param {{ built?: boolean, browser?: boolean }} [needs]
 * @returns {Promise<import("./types.js").Config>}
 */
export async function loadConfig(given, needs = {}) {
  const file = findConfig(given);
  if (!fs.existsSync(file)) throw new ConfigError(file + ": not found");
  const dir = path.dirname(file);
  const bad = (what) => new ConfigError(file + ": " + what);
  /** @type {any} */
  let raw;
  try { raw = (await import(pathToFileURL(file).href)).default; } catch (e) { throw bad("would not load: " + e.message); }
  const obj = (v, at) => { if (!v || typeof v !== "object" || Array.isArray(v)) throw bad(at + " must be an object"); return v; };
  const only = (v, keys, at) => { for (const k of Object.keys(v)) if (!keys.includes(k)) throw bad("unknown key " + at + k); };
  const str = (v, at) => { if (typeof v !== "string" || !v) throw bad(at + " must be a string that is not empty"); return v; };
  const need = (v, at) => { if (v === undefined) throw bad(at + " is missing"); return v; };
  const fn = (v, at) => { if (v !== undefined && typeof v !== "function") throw bad(at + " must be a function"); return v; };
  const file_ = (v, at) => { const f = path.resolve(dir, str(v, at)); if (!fs.existsSync(f)) throw bad(at + " names " + f + ", which is missing"); return f; };

  obj(raw, "the default export");
  only(raw, TOP, "");
  const prototypeBase = raw.prototypeBase === undefined ? "http://localhost/" : str(raw.prototypeBase, "prototypeBase");
  try { new URL(prototypeBase); } catch (_) { throw bad("prototypeBase must be an absolute URL"); }
  if (raw.busy !== undefined) str(raw.busy, "busy");
  /** @type {import("./types.js").Config} */
  const config = {
    file,
    dir,
    prototype: file_(raw.prototype, "prototype"),
    prototypeBase,
    scenarios: file_(raw.scenarios, "scenarios"),
    busy: raw.busy || "",
    standIns: fn(raw.standIns, "standIns") || (() => {}),
    // How the prototype's address names a sample world; a product with none
    // leaves it out, and a scenario that asks for one then fails.
    sample: fn(raw.sample, "sample"),
    methods: fn(raw.methods, "methods") || (() => ({})),
    built: null,
    browser: null,
  };

  if (needs.built || needs.browser) {
    const b = obj(raw.built, "built");
    only(b, BUILT, "built.");
    const base = str(b.base, "built.base");
    if (!base.startsWith("/") || base.endsWith("/")) throw bad("built.base must start with / and not end with one, as /app");
    const fx = obj(b.fixture, "built.fixture");
    only(fx, FIXTURE, "built.fixture.");
    if (!Array.isArray(fx.args) || fx.args.some((a) => typeof a !== "string")) throw bad("built.fixture.args must be a list of strings");
    if (!(fx.ready instanceof RegExp)) throw bad("built.fixture.ready must be a RegExp");
    // The first group is the address the fixture serves at.
    if (new RegExp(fx.ready.source + "|").exec("").length < 2) throw bad("built.fixture.ready must have a group for the address");
    if (fx.env !== undefined) {
      obj(fx.env, "built.fixture.env");
      for (const [k, v] of Object.entries(fx.env)) if (typeof v !== "string") throw bad("built.fixture.env." + k + " must be a string");
    }
    const pg = obj(b.page, "built.page");
    only(pg, PAGE, "built.page.");
    let reset = null;
    if (b.reset !== undefined) {
      obj(b.reset, "built.reset");
      only(b.reset, RESET, "built.reset.");
      reset = { path: str(b.reset.path, "built.reset.path"), body: fn(b.reset.body, "built.reset.body") || (() => undefined) };
    }
    config.built = {
      base,
      fixture: { command: str(fx.command, "built.fixture.command"), args: fx.args, ready: fx.ready, env: fx.env || {} },
      page: { module: file_(pg.module, "built.page.module"), export: str(pg.export, "built.page.export"), start: fn(pg.start, "built.page.start") || ((P, o) => P.start(o)) },
      reset,
      // Which requests are a live stream that stays open, so the waits do
      // not count them as calls still out. Each product names its own.
      live: need(fn(b.live, "built.live"), "built.live"),
    };
  }

  if (needs.browser) {
    const br = obj(raw.browser, "browser");
    only(br, BROWSER, "browser.");
    if (!Array.isArray(br.routes) || !br.routes.length
      || br.routes.some((r) => !Array.isArray(r) || r.length !== 2 || typeof r[0] !== "string" || typeof r[1] !== "string" || !r[1].startsWith("/"))) {
      throw bad("browser.routes must be a list of [name, route] pairs, each route starting with /");
    }
    if (typeof br.shown !== "function") throw bad("browser.shown must be a function");
    config.browser = { routes: br.routes, shown: br.shown, checks: fn(br.checks, "browser.checks") || (async () => {}) };
  }
  return config;
}

/**
 * The `--config <file>` of `args`, and the rest.
 * @param {string[]} args
 */
export function splitArgs(args) {
  const rest = [];
  let config;
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--config") {
      config = args[++i];
      if (!config) throw new ConfigError("--config needs a file");
    }
    else if (args[i].startsWith("--config=")) config = args[i].slice("--config=".length);
    else rest.push(args[i]);
  }
  return { config, rest };
}

/**
 * Reads a product constant from a file by a pattern, and stops when it is
 * not there, so a check never runs on a guess.
 * @param {string} file @param {RegExp} re @param {string} what
 * @returns {string}
 */
export function readOrFail(file, re, what) {
  const m = re.exec(fs.readFileSync(file, "utf8"));
  if (!m) throw new ConfigError(file + ": cannot find " + what);
  return m[1] ?? m[0];
}
