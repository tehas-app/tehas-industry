// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// Starts the product's fixture for the built target: the configured command,
// run from the config's folder, which listens on a free port and says so on
// stderr in a line the `ready` pattern matches. An argument "{scratch}" is
// a folder of the fixture's own, which goes when this process ends.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

/** A folder that goes when this process ends. @param {string} what */
export function scratch(what) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "oracle-" + what + "-"));
  process.on("exit", () => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

/**
 * Runs `bin` with `args` and resolves once its stderr has a line matching
 * `ready`, with that match. The program ends when this process does.
 * @param {string} bin @param {string[]} args @param {RegExp} ready @param {NodeJS.ProcessEnv} [env] @param {string} [cwd]
 * @returns {Promise<RegExpMatchArray>}
 */
export function run(bin, args, ready, env = process.env, cwd = process.cwd()) {
  const child = spawn(bin, args, { env, cwd, stdio: ["ignore", "inherit", "pipe"] });
  process.on("exit", () => child.kill());
  return new Promise((done, fail) => {
    let said = "";
    child.stderr.setEncoding("utf8");
    child.stderr.on("data", (s) => {
      said += s;
      const m = said.match(ready);
      if (m) { done(m); child.stderr.removeAllListeners("data"); child.stderr.resume(); }
    });
    child.on("error", (e) => fail(new Error("the fixture " + bin + " would not start: " + e.message)));
    child.on("exit", (code) => fail(new Error("the fixture ended (" + code + "): " + said.trim())));
  });
}

/**
 * Starts the fixture and resolves with its base address.
 * @param {import("./types.js").Config} config
 */
export async function startFixture(config) {
  const fx = /** @type {NonNullable<import("./types.js").Config["built"]>} */ (config.built).fixture;
  let dir = "";
  const args = fx.args.map((a) => a === "{scratch}" ? (dir ||= scratch("fixture")) : a);
  const m = await run(fx.command, args, fx.ready, { ...process.env, ...fx.env }, config.dir);
  return m[1];
}
