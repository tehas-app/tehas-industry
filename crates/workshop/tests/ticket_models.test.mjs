// The ticket page's model, checked in Node with no document. Run by
// tests/it/islands.rs, or with:
// node --test crates/workshop/tests/ticket_models.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { isOrigin, refusal, size, takeFiles, took, when } from "../assets/industry-ticket.model.js";

// A press's data reads in the wire module (industry-ticket.wire.js), the
// page's one client. That module loads the kit's press and the frame's
// session store, whose vendored solid asks for a document as its module
// loads, so the test answers those two calls with empty objects before
// taking the module in. pressBody itself is pure: the document never
// reaches it.
globalThis.document ??= { createTreeWalker: () => ({}), createElement: () => ({}) };
const { pressBody } = await import("../assets/industry-ticket.wire.js");

test("a size reads in plain units", () => {
  assert.equal(size(5), "5 B");
  assert.equal(size(1025), "2 KB");
  assert.equal(size(3 * 1024 * 1024 + 1), "3.0 MB");
});

test("a length of time reads in words", () => {
  assert.equal(took(30), "under a minute");
  assert.equal(took(18 * 60), "18 min");
  assert.equal(took(2 * 3600 + 26 * 60), "2 h 26 min");
  assert.equal(took(3 * 86400 + 4 * 3600), "3 d 4 h");
  assert.equal(took(-5), "under a minute");
});

test("a moment names its day only before today", () => {
  const at = Date.parse("2026-11-19T12:00:00") / 1000;
  assert.ok(!/Nov/.test(when(at, at * 1000 + 60000)));
  assert.ok(/Nov/.test(when(at, at * 1000 + 3 * 86400000)));
  assert.equal(when("soon", 0), "");
});

test("files are taken as the server will take them", () => {
  const rules = { accept: [".md", ".png"], max: 10, count: 2, total: 15 };
  const f = (name, size) => ({ name, size });
  const one = takeFiles([], [f("a.md", 5), f("b.exe", 1), f("c.png", 11)], rules);
  assert.deepEqual(one.taken.map((x) => x.name), ["a.md"]);
  assert.equal(one.said, "b.exe: this kind of file is not taken. c.png: a file is at most 10 B.");
  const two = takeFiles(one.taken, [f("d.MD", 9), f("e.md", 1)], rules);
  assert.deepEqual(two.taken.map((x) => x.name), ["a.md", "d.MD"]);
  assert.equal(two.said, "At most 2 files on one message.");
  assert.equal(takeFiles([f("a.md", 10)], [f("b.md", 6)], rules).said, "The files of one message are at most 15 B.");
  assert.equal(takeFiles([], [f("a.md", 1)], rules).said, "");
});

test("only a plain origin frames the page", () => {
  assert.ok(isOrigin("https://wizard.example.org"));
  assert.ok(isOrigin("http://127.0.0.1:8080"));
  // A string is a plain origin only when the browser keeps it as it is:
  // a default port, a shorthand host and an empty port all read as
  // something else. And only http and https frame: a scheme the page
  // never runs under is refused whatever the parser makes of its origin.
  for (const no of ["", "https://a.example.org/x", "https://u@a.example.org", "javascript:x", "https://a b", "http://a.example.org:80", "https://a.example.org:443", "http://0", "http://a.example.org:", "ws://a.test", "wss://a.test", "ftp://a.test"]) {
    assert.ok(!isOrigin(no), no);
  }
});

test("a press's data reads as its body, and one that does not is refused", () => {
  assert.deepEqual(pressBody('{"kind":"plan"}'), { body: { kind: "plan" } });
  assert.deepEqual(pressBody("null"), { body: null });
  assert.equal(pressBody("plan"), null);
  assert.equal(pressBody(""), null);
  assert.equal(pressBody('{"kind":}'), null);
});

test("a refused stream is said in the server's words, its problem's title, else by its status", () => {
  assert.equal(refusal(401, { title: "Sign in with GitHub first." }), "Sign in with GitHub first.");
  assert.equal(refusal(404, { title: "No ticket #9 here.", status: 404 }), "No ticket #9 here.");
  assert.equal(refusal(502, { title: "" }), "");
  assert.equal(refusal(502, "Bad gateway"), "The server answered 502.");
  assert.equal(refusal(400, { title: 7 }), "The server answered 400.");
  // The old member alone is not read (#2093).
  assert.equal(refusal(409, { error: "Gone." }), "The server answered 409.");
  assert.equal(refusal(503, null), "The server answered 503.");
  assert.equal(refusal(503, ""), "The server answered 503.");
  assert.equal(refusal(500), "The server answered 500.");
});
