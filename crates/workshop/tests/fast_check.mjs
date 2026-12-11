// The property tests' runner: fast-check from the copy under this folder's
// vendor directory (its VERSIONS file names the npm packages, and the pin
// test of that folder holds every byte), and check(), which runs a property
// the way a pull request does.
//
// The vendored fast-check imports pure-rand by bare name, as
// "pure-rand/generator/mersenne" and the like. node --test takes no import
// map, so a resolve hook gives each such name the vendored file that
// pure-rand's own exports name for an import, its lib/esm/<name>.js. The
// vendored files keep the bytes npm published.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

const VENDOR = new URL("./vendor/", import.meta.url);

registerHooks({
  resolve(specifier, context, next) {
    const m = /^pure-rand\/([a-z]+\/[A-Za-z0-9]+)$/.exec(specifier);
    if (m) return { url: new URL(`pure-rand/lib/esm/${m[1]}.js`, VENDOR).href, format: "module", shortCircuit: true };
    const r = next(specifier, context);
    // No package.json says what the vendored files are: they are modules.
    return r.url.startsWith(VENDOR.href) ? { ...r, format: "module" } : r;
  },
});

const { default: fc } = await import(new URL("fast-check/lib/fast-check.js", VENDOR).href);
export default fc;

// A pull request runs this many cases of each property, from this seed, so
// a run is the same on every machine. The seed is printed at the start of
// every run; INDUSTRY_PROPERTY_SEED replays one: give it the number the
// printed line or a failure names.
export const PULL_REQUEST_RUNS = 100;
const FIXED_SEED = 1207;
const wanted = process.env.INDUSTRY_PROPERTY_SEED;
export const SEED = wanted !== undefined && Number.isSafeInteger(Number(wanted)) ? Number(wanted) : FIXED_SEED;
const RELEASE = process.env.INDUSTRY_PROPERTY_RUNS === "release";
console.log(
  `property tests: seed ${SEED}, ` +
    (RELEASE ? "release gate: each property runs its larger number" : `${PULL_REQUEST_RUNS} cases per property`),
);

// Checks a property. A pull request runs PULL_REQUEST_RUNS cases. The
// release gate of a release candidate or a final (std4 section 7) sets
// INDUSTRY_PROPERTY_RUNS=release, and each property names its larger number
// beside the call, which is what runs then. A failure prints the seed and
// the shrunk input, as fast-check does by default.
export function check(property, larger) {
  assert.ok(Number.isSafeInteger(larger) && larger > PULL_REQUEST_RUNS, "the larger number of cases");
  const runs = process.env.INDUSTRY_PROPERTY_RUNS === "release" ? larger : PULL_REQUEST_RUNS;
  fc.assert(property, { seed: SEED, numRuns: runs });
}
