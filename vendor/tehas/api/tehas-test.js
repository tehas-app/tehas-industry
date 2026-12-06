// The prelude of tehas plugin tests: test() registers a case, assert checks
// it, and `tests` is the export of the plugin-test world (api/wit/test.wit)
// that `tehas plugin test` calls. A builder bundles this file into each
// dist/test/*.js; its types are the module 'tehas-test' of
// api/tehas-test.d.ts. CC0, as everything under api/ (api/LICENSE).
//
// A test file imports from it, and exports `tests` and the driver:
//
//   import { test, assert, fake } from "tehas-test";
//   export { tests } from "tehas-test";
//   export { driver } from "../driver/main.js";
import * as fake from "tehas:plugin/fake@2.0.0";

export { fake };

const cases = [];

export function test(name, body) {
  if (typeof name !== "string" || name === "") {
    throw new TypeError("test: a case needs a name");
  }
  if (typeof body !== "function") {
    throw new TypeError(`test ${name}: the body is not a function`);
  }
  if (cases.some((c) => c.name === name)) {
    throw new TypeError(`test ${name}: a case of that name twice`);
  }
  cases.push({ name, body });
}

class AssertionError extends Error {}

function show(v) {
  if (Object.is(v, -0)) return "-0";
  if (v instanceof Uint8Array) return `Uint8Array[${v.join(",")}]`;
  if (typeof v === "string") return JSON.stringify(v);
  if (typeof v !== "object" || v === null) return String(v);
  try {
    return JSON.stringify(v, (_, x) => (x instanceof Uint8Array ? show(x) : x));
  } catch {
    return Object.prototype.toString.call(v);
  }
}

function same(a, b) {
  if (Object.is(a, b)) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) return false;
  const ka = Object.keys(a);
  const kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => Object.hasOwn(b, k) && same(a[k], b[k]));
}

function fail(message, detail) {
  throw new AssertionError(message ? `${message}: ${detail}` : detail);
}

export const assert = {
  ok(value, message) {
    if (!value) fail(message, `${show(value)} is not truthy`);
  },
  equal(actual, expected, message) {
    if (!Object.is(actual, expected)) fail(message, `${show(actual)} is not ${show(expected)}`);
  },
  deepEqual(actual, expected, message) {
    if (!same(actual, expected)) fail(message, `${show(actual)} is not ${show(expected)}`);
  },
  // Answers what body threw. With a tag, it must be a host function's
  // error of that case: an Error whose payload is { tag, val }.
  throws(body, tag, message) {
    try {
      body();
    } catch (e) {
      const got = e?.payload?.tag;
      if (tag !== undefined && got !== tag) fail(message, `threw ${got ?? show(e)}, not ${tag}`);
      return e;
    }
    return fail(message, "did not throw");
  },
  fail(message) {
    fail("", message ?? "failed");
  },
};

// Why a case failed: a host error's case and text, or what was thrown.
function why(e) {
  const p = e?.payload;
  if (p && typeof p.tag === "string") return `${p.tag}: ${p.val}`;
  if (e instanceof Error) return e.message;
  return String(e);
}

export const tests = {
  run(filter) {
    const out = [];
    for (const { name, body } of cases) {
      if (filter !== undefined && !name.includes(filter)) continue;
      fake.reset();
      let failure;
      try {
        if (typeof body()?.then === "function") failure = "the body answered a promise: cases are synchronous";
      } catch (e) {
        failure = why(e);
      }
      out.push({ name, failure });
    }
    return out;
  },
};
