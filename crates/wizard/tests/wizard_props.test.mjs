// Property tests for the wizard's model (R13): the challenge's two
// primitives, the lines that stand, the reviews and the file button, over
// inputs fast-check draws. The heads and the stream frames are finite,
// so they are enumerated in full. Run by crates/workshop/tests/it/islands.rs
// with the other model tests, or with:
//   node --test crates/wizard/tests/wizard_props.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";

import {
  b64url,
  canFile,
  frameOf,
  headOf,
  issueHref,
  loaded,
  sha256,
  standing,
  talkBlocks,
  upsert,
} from "../assets/industry-wizard.model.js";
import fc, { check } from "../../workshop/tests/fast_check.mjs";

const LINK = "http://acme.test/host/ticket/{n}";
const KEYS = fc.constantFrom("__proto__", "toString", "constructor", "valueOf");
const BYTES = fc.integer({ min: 0, max: 300 }).chain((n) => fc.uint8Array({ minLength: n, maxLength: n }));

const line = fc.record({
  seq: fc.integer({ min: 0, max: 60 }),
  who: fc.oneof(fc.constantFrom("person", "wizard", "note", "card"), fc.string()),
  text: fc.string(),
  step: fc.nat({ max: 20 }),
  superseded: fc.boolean(),
});
// The server numbers a draft's lines one by one, so a read hands the model
// each number once. That is the seam these tests stand on.
const lines = fc.uniqueArray(line, { maxLength: 8, selector: (l) => l.seq });
const kinds = fc.oneof(fc.constantFrom("feature", "bug"), KEYS, fc.string());
const draftIn = fc.record({
  id: fc.integer({ min: 1, max: 99 }),
  kind: kinds,
  title: fc.oneof(fc.constant(null), fc.string(), fc.constant("Named")),
  part: fc.constant(null),
  body: fc.oneof(fc.constant(null), fc.string()),
  version: fc.nat({ max: 9 }),
});

test("sha256 says what node:crypto says, for bytes of every length", () => {
  check(
    fc.property(BYTES, (bytes) => {
      const got = Buffer.from(sha256(bytes)).toString("hex");
      const want = createHash("sha256").update(bytes).digest("hex");
      assert.equal(got, want, bytes.length + " bytes");
    }),
    1000,
  );
});

test("b64url carries no plus, slash or equals, and decodes back", () => {
  check(
    fc.property(BYTES, (bytes) => {
      const text = b64url(bytes);
      assert.ok(!/[+/=]/.test(text), "url safe: " + text);
      assert.deepEqual([...Buffer.from(text, "base64url")], [...bytes], "it decodes back");
    }),
    1000,
  );
});

test("standing keeps the order, drops what is superseded, and shows what stands", () => {
  check(
    fc.property(lines, (ls) => {
      const st = standing(ls);
      for (let i = 1; i < st.length; i++) assert.ok(st[i].seq >= st[i - 1].seq, "in seq order");
      assert.ok(!st.some((l) => l.superseded), "what is superseded does not stand");
      const want = ls.filter((l) => !l.superseded);
      assert.equal(st.length, want.length, "what stands is shown");
    }),
    1000,
  );
});

test("upsert holds the line, keeps seq unique, and asked twice is asked once", () => {
  check(
    fc.property(lines, line, (ls, one) => {
      const once = upsert(ls, one);
      assert.ok(once.includes(one), "the line is held");
      for (let i = 1; i < once.length; i++) {
        assert.ok(once[i].seq > once[i - 1].seq, "in seq order, the number once");
      }
      for (const l of ls) {
        if (l.seq !== one.seq) assert.ok(once.includes(l), "the other lines are kept");
      }
      assert.deepEqual(upsert(once, one), once, "upsert asked twice is upsert asked once");
    }),
    1000,
  );
});

test("issueHref gives nothing, or the address that ends in the number", () => {
  const link = fc.oneof(
    fc.tuple(fc.string({ maxLength: 30 }), fc.string({ maxLength: 10 })).map(([a, b]) => a + "{n}" + b),
    fc.constant(LINK),
    fc.string({ maxLength: 40 }),
  );
  const n = fc.oneof(
    fc.integer({ min: 1, max: 99999 }),
    fc.integer({ min: -99, max: 0 }),
    fc.constant(1.5),
    fc.constant("12"),
    fc.constant(null),
    fc.constant(undefined),
    fc.constant(true),
  );
  check(
    fc.property(n, link, (num, text) => {
      const got = issueHref(num, text);
      assert.ok(got === null || (typeof got === "string" && got.endsWith(String(num))), "the address ends in the number: " + String(got));
    }),
    1000,
  );
});

test("only the review of a titled, seen and settled draft may file", () => {
  const state = fc.record({
    view: fc.oneof(fc.constantFrom("review", "talk", "filed", "signin"), fc.string()),
    draft: fc.oneof(fc.constant(null), draftIn),
    waiting: fc.boolean(),
    behind: fc.boolean(),
  });
  check(
    fc.property(state, fc.boolean(), (s, filing) => {
      if (!canFile(s, filing)) return;
      // What filing implies, each of it.
      assert.equal(s.view, "review");
      assert.ok(s.draft, "a draft");
      assert.ok(s.draft.title, "a titled draft");
      assert.equal(s.waiting, false, "settled");
      assert.equal(s.behind, false, "seen");
      assert.equal(filing, false, "not filing already");
    }),
    1000,
  );
});

test("a read gives sorted lines and a last that has seen the highest number", () => {
  const body = fc.record({
    draft: draftIn,
    lines,
    busy: fc.boolean(),
  });
  check(
    fc.property(fc.oneof(fc.constant(null), draftIn), fc.nat({ max: 99 }), body, (prev, last, b) => {
      const got = loaded(prev, last, b);
      for (let i = 1; i < got.lines.length; i++) assert.ok(got.lines[i].seq >= got.lines[i - 1].seq, "sorted");
      const top = (b.lines || []).reduce((m, l) => Math.max(m, l.seq), 0);
      assert.ok(got.last >= top, "the last has seen the highest number");
      assert.equal(typeof got.waiting, "boolean");
      if (got.filed !== null) assert.ok(Number.isInteger(got.filed.number) && got.filed.number >= 1);
      if (prev === null) assert.equal(got.last, Math.max(0, top), "a new draft starts again from the read");
    }),
    1000,
  );
});

test("the talk never hands the page what an object carries on its own", () => {
  check(
    fc.property(draftIn, lines, fc.boolean(), (d, ls, waiting) => {
      const blocks = talkBlocks(d, standing(ls), waiting, LINK);
      for (const b of blocks) {
        if (!("text" in b)) continue;
        assert.ok(typeof b.text === "string", "every block of text reads as words: " + String(b.text));
      }
      // The kind is the first answer, whatever it is spelled like.
      assert.equal(blocks[0].t, "mine");
      assert.equal(blocks[1].t, "bot");
      assert.ok(blocks[1].text.length > 0, "the first question is always said");
    }),
    1000,
  );
});

test("the head of each view, and each frame of a stream", () => {
  // The finite sets, in full.
  for (const filed of [null, { title: "T" }, {}]) {
    for (const view of ["talk", "review", "filed", "signin", "elsewhere", ""]) {
      const h = headOf(view, filed);
      assert.equal(typeof h.title, "string");
      assert.equal(typeof h.pill, "string");
      if (view === "talk") assert.deepEqual(h, { title: "New ticket", pill: "Draft saved" });
      else if (view === "review") assert.deepEqual(h, { title: "New ticket", pill: "Not filed yet" });
      else if (view === "filed") assert.deepEqual(h, { title: (filed && filed.title) || "New ticket", pill: "" });
      else assert.deepEqual(h, { title: "New ticket", pill: "" });
    }
  }
  const frames = [
    [null, null],
    [3, null],
    ["x", null],
    [{}, null],
    [{ gone: true }, { is: "gone" }],
    [{ gone: true, error: "e" }, { is: "gone" }],
    [{ error: "Sign in.", sign_in: true }, { is: "signout", text: "Sign in." }],
    [{ error: "Down." }, { is: "error", text: "Down." }],
    [{ error: "Down.", seq: 3 }, { is: "error", text: "Down." }],
    [{ seq: 3, who: "wizard" }, { is: "line", line: { seq: 3, who: "wizard" } }],
    [{ seq: 3, version: 4 }, { is: "line", line: { seq: 3, version: 4 } }],
    [{ version: 4 }, { is: "version", version: 4 }],
    [{ version: "4" }, null],
    [{ seq: "3" }, null],
  ];
  for (const [f, want] of frames) assert.deepEqual(frameOf(f), want, JSON.stringify(f));
});
