// Property tests for the conversation's model (R13): the link target, the
// waits a report says, who is at the controls, and the stamps. Run by
// crates/workshop/tests/it/islands.rs with the other model tests, or:
//   node --test crates/workshop/tests/chat_talk_props.test.mjs
// A stamp reads the clock through the page's own day and the machine's
// locale. This file fixes the day to UTC so the checks do not depend on
// where they run; the properties hold whatever the time zone.
process.env.TZ = "UTC";
import { test } from "node:test";
import assert from "node:assert/strict";

import { hashOf, isReader, parseWaits, stampText, target, thinkingAfter, waitsOf } from "../assets/industry-chat-talk.model.js";
import fc, { check } from "./fast_check.mjs";

// A name a factory could carry. A lone surrogate has no percent-encoded
// form at all (encodeURIComponent refuses one), so it is no name and the
// round trip speaks of everything else.
const encodable = (name) => {
  try {
    encodeURIComponent(name);
    return true;
  } catch (_) {
    return false;
  }
};
// Code points at large, lone surrogates among them: fromCodePoint forms a
// string for every code point from 0x20 to 0x10ffff, halves included, so
// a draw can hold a lone surrogate. Nothing is refused here; the round
// trip below is stated of the encodable names and skips the rest.
const anyUnicode = fc
  .array(fc.integer({ min: 0x20, max: 0x10ffff }), { maxLength: 20 })
  .map((cps) => String.fromCodePoint(...cps));
const NAMES = fc.oneof(
  fc.string(),
  anyUnicode,
  fc.constantFrom("", "#", "#x", "a/3", "a/007", "0/0", "%", "%2F", "a%2Fb", "x/y/z/12", " "),
);
const SEQS = fc.integer({ min: 0, max: 999999999999999 });

// Text with no markup a reader could mistake for the page, drawn from an
// alphabet the page's own rule accepts: no angle bracket, quote, grave or
// backslash.
const PLAIN_CHARS = [..."abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,?!:;()[]{}-_/"].filter((c) => !/[<>"'`\\]/.test(c));
const PLAIN = fc.constantFrom(...PLAIN_CHARS);
// A string of exactly n alphabet characters that a row keeps whole. The
// only blank the alphabet holds is the plain space, so the trim takes
// spaces off the ends and the padding below holds the drawn length back;
// neither end is a space, so the row's own trim is a no-op on the string.
// No "choices:" (the marker inside a question would split the row) and no
// "What waits:" (the heading inside a row would cut it).
const plainOfLength = (n) =>
  fc
    .array(PLAIN, { minLength: n, maxLength: n, size: "max" })
    .map((cs) => {
      const s = cs.join("").trim();
      return s + "_".repeat(n - s.length);
    })
    .filter((s) => !s.includes("choices:") && !s.includes("What waits:"));
// A question that reads. Its length is drawn from 1 to the 160 a button
// holds, and a share of the runs draws exactly 160, so the accepted side
// of the bound is seen at every length, the bound itself among them.
const plainText = fc
  .oneof(
    { weight: 1, arbitrary: fc.constant(160) },
    { weight: 9, arbitrary: fc.integer({ min: 1, max: 159 }) },
  )
  .chain(plainOfLength);
const plainOption = fc
  .array(PLAIN, { minLength: 1, maxLength: 30 })
  .map((cs) => cs.join("").trim())
  .filter((s) => s.length > 0 && !s.includes(" | ") && !s.includes("choices:") && !s.includes("What waits:"));
const NAME_CHARS = fc.constantFrom(..."abcdefghijklmnopqrstuvwxyz0123456789_-.A".split(""));
const nameWord = fc
  .array(NAME_CHARS, { minLength: 1, maxLength: 8 })
  .map((cs) => cs.join(""));

test("a hash target round trips the factory's name and line number", () => {
  check(
    fc.property(NAMES, SEQS, (name, seq) => {
      if (!encodable(name)) return;
      assert.deepEqual(target(hashOf(name, seq)), { name, seq }, JSON.stringify(name) + " / " + seq);
    }),
    1000,
  );
});

// A row the skill would write, built from parts, to be read back.
const formRow = (issue, owner, repo, question, options) =>
  "- #" + issue + " https://github.com/" + owner + "/" + repo + "/issues/" + issue + " " + question + " choices:" + (options.length ? " " + options.join(" | ") : "");

const rowParts = fc
  .tuple(fc.integer({ min: 1, max: 99999 }), nameWord, nameWord, plainText, fc.array(plainOption, { maxLength: 4 }))
  .map(([issue, owner, repo, question, options]) => ({ issue, owner, repo, question, options }));

test("parseWaits reads back a row it was given, and only what reads", () => {
  check(
    fc.property(rowParts, ({ issue, owner, repo, question, options }) => {
      const got = parseWaits(formRow(issue, owner, repo, question, options));
      assert.ok(got, "a row the skill teaches reads");
      assert.deepEqual(got, { issue, question, options, link: owner + "/" + repo + "/issues/" + issue });
      assert.ok(got.link.endsWith("/" + issue), "the page ends in the issue");
      assert.ok(got.options.length <= 4, "a button answers at most four options");
    }),
    1000,
  );
  // Anything else is no row, and a row that reads always says something
  // that waits: an issue from 1 on, a page that ends in it, at most four
  // options, a question with no markup and at most 160 characters. Whole
  // rows are most of the draw, and drawn with up to six options, so the
  // checks of what reads run on most cases and the four option cap is a
  // claim about the model, not the generator's shape. A stated share of
  // the cases must reach parsing, or the checks above never ran.
  const wideRowParts = fc
    .tuple(fc.integer({ min: 1, max: 99999 }), nameWord, nameWord, plainText, fc.array(plainOption, { maxLength: 6 }))
    .map(([issue, owner, repo, question, options]) => formRow(issue, owner, repo, question, options));
  const anyLine = fc.oneof(
    { weight: 6, arbitrary: wideRowParts },
    { weight: 1, arbitrary: fc.string() },
    { weight: 1, arbitrary: fc.string().map((s) => (s[0] === "-" || s[0] === "*" ? s : "- " + s)) },
    { weight: 1, arbitrary: wideRowParts.map((s) => s.slice(0, 40)) },
  );
  let cases = 0;
  let parsedCases = 0;
  check(
    fc.property(anyLine, (line) => {
      cases++;
      const got = parseWaits(line);
      if (got === null) return;
      parsedCases++;
      assert.ok(Number.isInteger(got.issue) && got.issue >= 1, "a row names an issue");
      assert.ok(got.link.endsWith("/" + got.issue), "the page ends in the issue");
      assert.ok(got.options.length <= 4, "a button answers at most four options");
      assert.ok(got.question.length > 0 && got.question.length <= 160, "the question reads off a button");
      assert.ok(!/[<>"'`\\]/.test(got.question), "no markup a reader could mistake for the page");
    }),
    1000,
  );
  assert.ok(parsedCases * 2 >= cases, "most cases reach parsing: " + parsedCases + " of " + cases + " read as rows");
});

test("what only looks like a row is refused, by issue, page, options, markup and length", () => {
  const twoOptions = fc.array(plainOption, { maxLength: 2 });
  // An issue 0 is not an issue, whatever else the row looks the part of.
  const noIssue = fc
    .tuple(fc.integer({ min: -9, max: 0 }), nameWord, nameWord, plainText, twoOptions)
    .map(([issue, owner, repo, question, options]) => formRow(issue, owner, repo, question, options));
  // The page must end in the issue the row names: one that names another
  // is not that issue's page.
  const wrongPage = fc
    .tuple(fc.integer({ min: 1, max: 99999 }), nameWord, nameWord, plainText)
    .map(([issue, owner, repo, question]) => "- #" + issue + " https://github.com/" + owner + "/" + repo + "/issues/" + (issue + 1) + " " + question + " choices: Yes");
  // Every character the page might mistake for markup, each twice so a
  // single kept escape does not hide the refusal.
  const markup = fc
    .tuple(fc.integer({ min: 1, max: 999 }), nameWord, nameWord, fc.constantFrom("<", ">", "\"", "'", "`", "\\"))
    .map(([issue, owner, repo, mark]) => "- #" + issue + " https://github.com/" + owner + "/" + repo + "/issues/" + issue + " Which " + mark + " path " + mark + " choices: Yes");
  // A question past the 160 characters a button holds is no row: these
  // are drawn from exactly 161 to 230 characters, and a share of the runs
  // draws exactly 161, so the bound itself, and a raised one, is seen.
  const longQuestion = fc
    .oneof(
      { weight: 1, arbitrary: fc.constant(161) },
      { weight: 9, arbitrary: fc.integer({ min: 162, max: 230 }) },
    )
    .chain(plainOfLength);
  const tooLong = fc
    .tuple(fc.integer({ min: 1, max: 99999 }), nameWord, nameWord, longQuestion)
    .map(([issue, owner, repo, question]) => formRow(issue, owner, repo, question, []));
  check(
    fc.property(fc.oneof(noIssue, wrongPage, markup, tooLong), (line) => {
      assert.equal(parseWaits(line), null, "what only looks like a row is refused: " + JSON.stringify(line.slice(0, 60)));
    }),
    1000,
  );
});

test("the 160 character bound is seen from both sides", () => {
  // The examples the draws only aim at: a question of exactly the 160 a
  // button holds reads, its 161st character makes it no row. A lowered
  // bound loses the first, a raised one the second.
  const fits = "x".repeat(160);
  const row = parseWaits(formRow(12, "a", "b", fits, ["Yes", "No"]));
  assert.ok(row, "a question of exactly 160 characters reads");
  assert.equal(row.question, fits, "the button holds all 160 characters");
  const past = "x".repeat(161);
  assert.equal(parseWaits(formRow(12, "a", "b", past, [])), null, "a question of 161 characters is no row");
});

test("the waits of a report are at most 50 rows, each issue once", () => {
  const anyLine = fc.oneof(
    fc.string(),
    rowParts.map(({ issue, owner, repo, question, options }) => formRow(issue, owner, repo, question, options)),
    rowParts.map(({ issue, owner, repo, question }) => "What waits: " + formRow(issue, owner, repo, question, [])),
  );
  check(
    fc.property(fc.array(anyLine, { maxLength: 80 }), (lines) => {
      const rows = waitsOf(lines.join("\n"));
      assert.ok(rows.length <= 50, "a page never grows the panel for ever");
      const issues = rows.map((r) => r.issue);
      assert.equal(new Set(issues).size, issues.length, "a wait named twice is one wait");
      for (const r of rows) assert.ok(r.issue >= 1, "each row names an issue");
    }),
    500,
  );
  // Past the cap at all times: every drawn row reads and every issue is
  // distinct, so exactly 50 are kept. A cap of 49 or 51, or none at all,
  // fails here.
  const manyRows = fc
    .integer({ min: 51, max: 70 })
    .chain((n) =>
      fc
        .uniqueArray(fc.tuple(fc.integer({ min: 1, max: 999999 }), nameWord, nameWord, plainText, fc.array(plainOption, { maxLength: 2 })), {
          minLength: n,
          maxLength: n,
          selector: (p) => p[0],
        })
        .map((ps) => ps.map(([issue, owner, repo, question, options]) => formRow(issue, owner, repo, question, options)).join("\n")),
    );
  check(
    fc.property(manyRows, (report) => {
      const rows = waitsOf(report);
      assert.equal(rows.length, 50, "a report with more waits than the cap keeps exactly the cap");
    }),
    500,
  );
});

test("a reader is set who is not you", () => {
  const holder = fc.oneof(fc.string(), fc.constant(null), fc.constant(undefined));
  check(
    fc.property(holder, fc.string(), (holderIn, you) => {
      const set = holderIn !== null && holderIn !== undefined;
      assert.equal(isReader({ holder: holderIn, you }), set && holderIn !== you);
    }),
    500,
  );
});

test("thinking starts with your message and ends with an answer or a refusal", () => {
  // The finite set, in full: every kind the stream carries, the notes a
  // refusal is written as, and what the thinking did before.
  const cases = [
    { kind: "admin", text: undefined, want: () => true },
    { kind: "millwright", text: undefined, want: () => false },
    { kind: "question", text: undefined, want: () => false },
    { kind: "working", text: undefined, want: () => false },
    { kind: "note", text: "Millwright could not take the last message.", want: () => false },
    { kind: "note", text: "Millwright stopped.", want: () => false },
    { kind: "note", text: "Millwright stopped unexpectedly and was restarted.", want: (was) => was },
    { kind: "note", text: "  Millwright could not answer.", want: (was) => was },
    { kind: "note", text: "", want: (was) => was },
    { kind: "factory", text: undefined, want: (was) => was },
    { kind: "folded", text: undefined, want: (was) => was },
    { kind: "sender", text: undefined, want: (was) => was },
    { kind: "unheard-of", text: undefined, want: (was) => was },
  ];
  for (const c of cases) {
    const line = c.text === undefined ? { kind: c.kind } : { kind: c.kind, text: c.text };
    for (const was of [true, false]) {
      assert.equal(thinkingAfter(line, was), c.want(was), c.kind + " " + JSON.stringify(c.text) + " after was=" + was);
    }
  }
});

test("the stamp is a time for today and a day and a time before it", () => {
  const DAY = 86400;
  check(
    fc.property(fc.integer({ min: 946684800, max: 4102444800 }), (at) => {
      // The same UTC day: a time of day, no day named.
      const today = stampText(at, at * 1000);
      assert.match(today, /[0-9]{1,2}:[0-9]{2}/, "today says the time");
      assert.ok(!today.includes(","), "today names no day");
      // Two days on: the day is named with the time.
      const before = stampText(at, (at + 2 * DAY) * 1000);
      assert.match(before, /[0-9]{1,2}:[0-9]{2}/, "the other day says the time too");
      assert.ok(before.includes(","), "the other day names the day");
    }),
    500,
  );
  for (const bad of [NaN, "soon", {}, Infinity]) {
    assert.equal(stampText(bad, Date.parse("2026-11-19T12:00:00Z")), "", String(bad));
  }
});
