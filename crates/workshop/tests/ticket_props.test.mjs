// Property tests for the ticket page's model (R13): what a message may
// carry, how times and sizes read, and which parent may frame the page.
// Run by crates/workshop/tests/it/islands.rs with the other model tests, or:
//   node --test crates/workshop/tests/ticket_props.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { isOrigin, size, takeFiles, took } from "../assets/industry-ticket.model.js";
import fc, { check } from "./fast_check.mjs";

// Files as the input hands them: a name and a size in bytes.
const file = fc.record({ name: fc.string(), size: fc.nat({ max: 4 * 1024 * 1024 }) });
const files = fc.array(file, { maxLength: 6 });
const rules = fc.record({
  accept: fc.array(fc.constantFrom(".md", ".png", ".txt", ".bin"), { maxLength: 4 }),
  max: fc.integer({ min: -8, max: 4 * 1024 * 1024 }),
  count: fc.integer({ min: -2, max: 8 }),
  total: fc.integer({ min: -8, max: 8 * 1024 * 1024 }),
});

// The extension the model reads: the last dot on, lowered.
const ext = (name) => {
  const dot = name.lastIndexOf(".");
  return dot >= 0 ? name.slice(dot).toLowerCase() : "";
};
const sum = (list) => list.reduce((n, f) => n + f.size, 0);

test("takeFiles keeps held first and adds only chosen files that meet the rules", () => {
  check(
    fc.property(files, files, rules, (held, chosen, r) => {
      const { taken, said } = takeFiles(held, chosen, r);
      assert.deepEqual(taken.slice(0, held.length), held, "held files are kept first, as they came");
      const added = taken.slice(held.length);
      // Every added file comes from the chosen ones, in their order.
      assert.deepEqual(added, chosen.filter((f) => added.includes(f)), "only chosen files are added, in their order");
      for (const f of added) {
        assert.ok(r.accept.includes(ext(f.name)), f.name + ": an added file meets accept");
        assert.ok(f.size <= r.max, f.name + ": an added file meets max");
      }
      // Count and total hold from the first refusal on, so the lists stay
      // within what the bigger of held and the rules allows.
      assert.ok(taken.length <= Math.max(held.length, r.count), "an added file meets count");
      assert.ok(sum(taken) <= Math.max(sum(held), r.total), "an added file meets total");
      // Held plus chosen equals taken plus refusals: what did not make it
      // out is exactly what was said against.
      assert.equal(taken.length === held.length + chosen.length, said === "", "a refusal is said, and only a refusal");
    }),
    1000,
  );
});

test("took never says 0 min, and a negative time is under a minute", () => {
  check(
    fc.property(fc.integer({ min: -1_000_000_000, max: 1_000_000_000 }), (seconds) => {
      const words = took(seconds);
      assert.notEqual(words, "0 min");
      if (seconds < 60) assert.equal(words, "under a minute", "a negative gives the under a minute words");
      assert.match(
        words,
        /^(under a minute|[0-9]+ min|[0-9]+ h(?: [0-9]+ min)?|[0-9]+ d(?: [0-9]+ h)?)$/,
        "a length of time reads in words",
      );
    }),
    500,
  );
});

test("size units follow the 1024 and 1048576 bounds", () => {
  check(
    fc.property(fc.nat({ max: 64 * 1024 * 1024 }), (bytes) => {
      const text = size(bytes);
      if (bytes < 1024) {
        assert.ok(text.endsWith(" B"), bytes + " B");
        assert.equal(Number(text.slice(0, -2)), bytes);
      } else if (bytes < 1024 * 1024) {
        assert.ok(text.endsWith(" KB"), bytes + " KB");
        assert.equal(Number(text.slice(0, -3)), Math.ceil(bytes / 1024));
      } else {
        assert.ok(text.endsWith(" MB"), bytes + " MB");
        assert.equal(text, (bytes / (1024 * 1024)).toFixed(1) + " MB");
      }
    }),
    1000,
  );
});

test("isOrigin takes only the plain origins of http and https", () => {
  // An oracle said apart from the model, not a restatement of it: the
  // parts are drawn, and whether the page may accept the built string is
  // read off the parts. A browser holds an origin only for http and
  // https, written as the scheme, the host and a port that is not the
  // scheme's default, with no path, query, fragment or trailing slash.
  // A default port goes away with its colon, so the string the person
  // wrote is no longer what the browser keeps. The browser writes a host
  // in lower case, so capitals in one make the written string something
  // else than the kept origin too.
  const DEFAULT_PORT = { http: "80", https: "443", ws: "80", wss: "443", ftp: "21" };
  const parts = fc.record({
    scheme: fc.constantFrom("http", "https", "ws", "wss", "ftp", "file"),
    host: fc.constantFrom("a.test", "A.test", "example.org", "EXAMPLE.ORG", "127.0.0.1", "[::1]"),
    port: fc.oneof(fc.constant(null), fc.constantFrom("80", "443", "8080", "")),
    tail: fc.constantFrom("", "", "/", "/x", "/x/", "?x", "#y", "/x?y#z"),
  });
  check(
    fc.property(parts, ({ scheme, host, port, tail }) => {
      const s = scheme + "://" + host + (port === null ? "" : ":" + port) + tail;
      const accepted =
        (scheme === "http" || scheme === "https") &&
        host === host.toLowerCase() &&
        tail === "" &&
        port !== "" &&
        port !== DEFAULT_PORT[scheme];
      assert.equal(isOrigin(s), accepted, s);
    }),
    1000,
  );
  // The plain shapes with a capital host, as examples the draws only aim
  // at on a pull request's hundred cases: the browser lowercases a host,
  // so the written string is never the kept origin.
  for (const s of ["http://A.test", "https://EXAMPLE.ORG", "http://A.test:8080"]) {
    assert.equal(isOrigin(s), false, s);
  }
});
