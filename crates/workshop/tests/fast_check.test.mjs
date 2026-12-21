// The property runner's two settings (fast_check.mjs), checked in a child
// process because the runner reads them as it loads and refuses what it
// does not name. Run by crates/workshop/tests/it/islands.rs, or with:
//   node --test crates/workshop/tests/fast_check.test.mjs
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";

const RUNNER = new URL("./fast_check.mjs", import.meta.url).href;

// Takes the runner in with the named settings, null meaning unset, so a
// value the surrounding run carries cannot stand in for one asked here.
function under(settings) {
  const env = { ...process.env };
  for (const [name, value] of Object.entries(settings)) {
    if (value === null) delete env[name];
    else env[name] = value;
  }
  const code = `await import(${JSON.stringify(RUNNER)});`;
  return spawnSync(process.execPath, ["--input-type=module", "-e", code], { env, encoding: "utf8" });
}

test("the run setting is unset or exactly release, and nothing else", () => {
  assert.equal(under({ INDUSTRY_PROPERTY_RUNS: null, INDUSTRY_PROPERTY_SEED: null }).status, 0, "unset runs the pull request's number");
  assert.equal(under({ INDUSTRY_PROPERTY_RUNS: "release", INDUSTRY_PROPERTY_SEED: null }).status, 0, "release runs the larger numbers");
  for (const no of ["", "Release", "RELEASE", "release ", "releas", "1000", "large"]) {
    const got = under({ INDUSTRY_PROPERTY_RUNS: no, INDUSTRY_PROPERTY_SEED: null });
    assert.notEqual(got.status, 0, "refuses " + JSON.stringify(no));
    assert.match(got.stderr, /INDUSTRY_PROPERTY_RUNS/, "the message names the setting for " + JSON.stringify(no));
  }
});

test("the seed is a whole number or unset, and nothing else", () => {
  assert.equal(under({ INDUSTRY_PROPERTY_RUNS: null, INDUSTRY_PROPERTY_SEED: null }).status, 0, "unset keeps the fixed seed");
  assert.equal(under({ INDUSTRY_PROPERTY_RUNS: null, INDUSTRY_PROPERTY_SEED: "7" }).status, 0, "a whole number replays");
  for (const no of ["", " ", "x", "5.5", "NaN", "Infinity", "1e999"]) {
    const got = under({ INDUSTRY_PROPERTY_RUNS: null, INDUSTRY_PROPERTY_SEED: no });
    assert.notEqual(got.status, 0, "refuses " + JSON.stringify(no));
    assert.match(got.stderr, /INDUSTRY_PROPERTY_SEED/, "the message names the setting for " + JSON.stringify(no));
  }
});
