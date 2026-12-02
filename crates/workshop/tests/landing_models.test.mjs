// The landing page's one reading, checked in Node with no document: the
// wire module holds no fetch, no EventSource, and its parse is pure.
// Run by tests/it/islands.rs, or with:
// node --test crates/workshop/tests/landing_models.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

const { secondData } = await import("../assets/landing.wire.js");

test("a second's data reads as the page's fields, and one that does not is refused", () => {
  assert.deepEqual(secondData('{"flight":"3 in flight","html":"<svg></svg>"}'), {
    data: { flight: "3 in flight", html: "<svg></svg>" },
  });
  // Valid JSON that holds nothing to draw is not a refusal: the page holds
  // it as it holds any data, and its own typeof checks answer for the rest.
  assert.deepEqual(secondData("null"), { data: null });
  assert.deepEqual(secondData('"a line"'), { data: "a line" });
  // Not JSON: null, and the page draws nothing for that second.
  assert.equal(secondData(""), null);
  assert.equal(secondData("<html>"), null);
  assert.equal(secondData('{"flight":}'), null);
});
