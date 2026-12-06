// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The oracle: runs the product's scenarios through a driver.
//
//   --prototype  (the default) the prototype in jsdom (driver-prototype.js)
//   --built      the built pages: the product's fixture is started on a free
//                port (serve.js) and driver-built.js runs the same scenarios
//                against it. With ORACLE_BASE_URL set, against a fixture
//                already serving there; with ORACLE_BASE_URL and no mode,
//                --built is meant.
//   --both       each scenario on the prototype, then on the built pages,
//                each on a fresh page. A scenario that fails on either, or
//                whose outcome differs between them, fails the run, unless
//                it is designed in the prototype only, with its reason.
//   --config <file>  the settings; else oracle.config.js here, else
//                prototype/oracle/oracle.config.js under here.
//
// Each scenario gets a fresh page; a throw, a page error or a step it did not
// wait for that fails later fails it, by name. A designed scenario with no
// reason fails. Any other argument runs only the scenarios whose name holds
// it. With ORACLE_KIT_HASHES naming a hash list, a kit file that differs
// from it stops the run before any other kit file loads. Exits 1 on any
// failure, 0 otherwise.

import { AsyncLocalStorage } from "node:async_hooks";
import { pathToFileURL } from "node:url";
import { ConfigError, checkKit, loadConfig, splitArgs } from "./config.js";

const refused = checkKit();
if (refused.length) {
  for (const r of refused) console.log("REFUSED " + r);
  console.log("\nthe kit differs from its hash list; take it again, byte for byte");
  process.exit(1);
}

const MODES = ["--prototype", "--built", "--both"];
let config, mode, only;
try {
  const { config: given, rest } = splitArgs(process.argv.slice(2));
  const modes = rest.filter((a) => MODES.includes(a));
  if (modes.length > 1) throw new ConfigError("one of " + MODES.join(", ") + ", not " + modes.join(" and "));
  mode = modes[0] || (process.env.ORACLE_BASE_URL ? "--built" : "--prototype");
  const names = rest.filter((a) => !MODES.includes(a));
  if (names.some((a) => a.startsWith("--"))) throw new ConfigError("unknown option " + names.find((a) => a.startsWith("--")));
  only = names[0] || "";
  config = await loadConfig(given, { built: mode !== "--prototype" });
} catch (e) {
  if (!(e instanceof ConfigError)) throw e;
  console.log("oracle: " + e.message);
  process.exit(1);
}

const { scenarios } = await import("./scenario.js");
await import(pathToFileURL(config.scenarios).href);

/** @type {{ name: string, load: (route?: string) => Promise<any> }[]} */
const targets = [];
let server = "";
if (mode !== "--built") targets.push((await import("./driver-prototype.js")).driver(config));
if (mode !== "--prototype") {
  server = process.env.ORACLE_BASE_URL || await (await import("./serve.js")).startFixture(config);
  targets.push((await import("./driver-built.js")).driver(config, server));
}
console.log("The oracle on the " + targets.map((t) => t.name).join(" and the ") + (server ? ", served at " + server : "") + "\n");

const chosen = scenarios.filter((s) => s.name.includes(only));
let failed = 0, notBuilt = 0;
/** @typedef {{ failed: boolean, counted: boolean }} Scene */
/** @typedef {{ name: string, target: string, fails: string[], scene: Scene }} Run */
/** The run each step belongs to, carried by the async context it was started in. @type {AsyncLocalStorage<Run>} */
const running = new AsyncLocalStorage();
/** @param {unknown} e */
const said = (e) => e instanceof Error ? e.name + ": " + e.message : String(e);
const indent = "\n       ";
// A step a scenario did not wait for that fails later is that scenario's
// failure on that target, by its name, never one that ends the run. The
// context names the run that started the step, whichever is running when it
// fails; a scenario already reported ok is then counted as failed.
process.on("unhandledRejection", (e) => {
  const r = running.getStore();
  const why = "threw, unawaited: " + said(e);
  if (r && !r.scene.counted) { r.fails.push(why); return; }
  if (!r || !r.scene.failed) failed++;
  if (r) { r.fails.push(why); r.scene.failed = true; }
  console.log("FAIL " + (r ? r.name + " on the " + r.target + ", after it was counted" : "outside any scenario") + indent + why);
});

/**
 * One scenario on one target, on a fresh page.
 * @param {{ name: string, load: (route?: string) => Promise<any> }} t
 * @param {import("./types.js").Scenario} s @param {Scene} scene
 */
async function runOn(t, s, scene) {
  /** @type {Run} */
  const mine = { name: s.name, target: t.name, fails: [], scene };
  const check = (what, ok) => { if (!ok) mine.fails.push(what); };
  await running.run(mine, async () => {
    let p = null;
    try {
      p = await t.load("/");
      await s.run(p, check);
    } catch (e) { mine.fails.push("threw: " + said(e)); }
    finally {
      if (p) {
        for (const e of p.errors) mine.fails.push("page error: " + e);
        try { p.close(); } catch (e) { mine.fails.push("would not close: " + said(e)); }
      }
    }
  });
  // A rejection already settled is reported before the scenario is counted.
  await new Promise((r) => setImmediate(r));
  return mine;
}

for (const s of chosen) {
  /** @type {Scene} */
  const scene = { failed: false, counted: false };
  if (s.designed && !s.reason) {
    scene.counted = scene.failed = true;
    failed++;
    console.log("FAIL " + s.name + indent + "designed with no reason: say why the built pages differ");
    continue;
  }
  const on = s.designed ? targets.filter((t) => t.name === "prototype") : targets;
  if (s.designed && on.length < targets.length) notBuilt++;
  const runs = [];
  for (const t of on) runs.push(await runOn(t, s, scene));
  scene.counted = true;
  const bad = runs.filter((r) => r.fails.length);
  const lines = [];
  for (const r of bad) for (const f of r.fails) lines.push((targets.length > 1 ? "on the " + r.target + ": " : "") + f);
  if (runs.length > 1 && bad.length && bad.length < runs.length) {
    lines.push("differs: ok on the " + runs.filter((r) => !r.fails.length).map((r) => r.target).join(", ")
      + ", fails on the " + bad.map((r) => r.target).join(", "));
  }
  if (!runs.length) {
    console.log("designed " + s.name + indent + "not run on the built pages: " + s.reason);
    continue;
  }
  if (bad.length) {
    scene.failed = true;
    failed++;
    console.log("FAIL " + s.name + indent + lines.join(indent));
  } else if (s.designed && on.length < targets.length) {
    console.log("designed " + s.name + " (ok on the prototype)" + indent + "not run on the built pages: " + s.reason);
  } else {
    console.log("ok   " + s.name);
  }
}
const rest = notBuilt ? "; " + notBuilt + " designed in the prototype only, not run on the built pages" : "";
console.log((failed ? "\n" + failed + " of " + chosen.length + " scenarios failed" : "\nall " + chosen.length + " scenarios pass") + rest);
process.exit(failed ? 1 : 0);
