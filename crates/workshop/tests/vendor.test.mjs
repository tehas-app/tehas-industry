// Tests that the libraries under this folder's vendor directory are the
// ones its VERSIONS file names, file by file: each file's sha256, and no
// file beside the pinned ones. fast-check must also say it is the version
// VERSIONS names. Run by crates/workshop/tests/it/islands.rs, or with:
//   node --test crates/workshop/tests/vendor.test.mjs
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import fc from "./fast_check.mjs";

const VENDOR = new URL("./vendor/", import.meta.url);

// The pins are the sha256 of these very files, which are copies taken
// byte equal from tehas-app/tehas-factory, where the same libraries sit
// under its test/vendor (tehas-app/tehas-factory#4390).
const PINS = {
  "VERSIONS": "734de21d876e08dfc64f7a21b7435f1abe06445019c0bae430314c9c14185f74",
  "fast-check/LICENSE": "b2bd24f5c975f659433271170b17e0a769b12ef8065bbca6dcd5511d57e94ce0",
  "fast-check/lib/fast-check.js": "daf16727417a6794d69e3b68d70c84adfefb3c722458817baa3481e18289cbd8",
  "fast-check/lib/rolldown-runtime-D7D4PA-g.js": "16a983b80655888fa521be8504570aef2fc3713d1a723ff439beddac3a2428c3",
  "pure-rand/LICENSE": "e9d6a94ab01c6c9ab68c099d3ba8dd9f8aca60f2e2250c2302275405fca9e806",
  "pure-rand/lib/esm/distribution/uniformBigInt.js": "a04008014caa5458b0978514e9dd2d571c1e13401c0ad2d3095635bc49e1e073",
  "pure-rand/lib/esm/distribution/uniformInt.js": "a58a6dca60ae1e91d5b769d71faecd6369fe90efd3fc89ca04f730516a7cafea",
  "pure-rand/lib/esm/generator/congruential32.js": "c9b8d1b495321b5907f8b9691d6a57d15c71b5e4e97be827b5aab8804f96cb7e",
  "pure-rand/lib/esm/generator/mersenne.js": "9a1a57a8868ed9925d068dbb17e65f33e72eeefa0b188a7b5b4939845fed8ee2",
  "pure-rand/lib/esm/generator/xoroshiro128plus.js": "953f1a2e8c0af054300979118e7eefd193114f59733414d11dd0c88b3e2d7b4b",
  "pure-rand/lib/esm/generator/xorshift128plus.js": "61dabd46663eccd14c8d2a76acefcb7689f0db9a52a3d23c60899038252a2d70",
  "pure-rand/lib/esm/utils/skipN.js": "733f50dc3ace19d93efe2907720845bcaa60f3e485752f5620c9ca26e19c0151",
};

const VERSIONS = [
  "fast-check 4.11.0 sha512-V4Uc238rhQOdQlc+Gz7JG6SGBtrWnWL8d/6RyiBeCMcNKMhF6DZ0KkAVHJSyNV5r4lA0PmIpZ6iRpTVoz4qjoA==",
  "pure-rand 8.4.2 sha512-vvuOGgcuPJAirlHvuQw1TrOiw7ptaIXXmIbNuiNOY6lNGJJH49PQ1Kj4nd783nPdQhQdicgOjVI2yI/9BD6/Ng==",
];

test("each vendored file has the bytes it was pinned with", () => {
  for (const [path, sum] of Object.entries(PINS)) {
    assert.equal(createHash("sha256").update(readFileSync(new URL(path, VENDOR))).digest("hex"), sum, path);
  }
});

test("the vendor folder holds the pinned files and VERSIONS, nothing else", () => {
  const found = readdirSync(VENDOR, { recursive: true, withFileTypes: true })
    .filter((e) => !e.isDirectory())
    .map((e) => relative(fileURLToPath(VENDOR), join(e.parentPath, e.name)))
    .sort();
  assert.deepEqual(found, Object.keys(PINS).sort());
});

test("VERSIONS names the pinned versions, and fast-check says it is the one named", () => {
  const lines = readFileSync(new URL("VERSIONS", VENDOR), "utf8").split("\n").filter((l) => l && !l.startsWith("#"));
  assert.deepEqual(lines, VERSIONS);
  assert.equal(fc.__version, "4.11.0");
});
