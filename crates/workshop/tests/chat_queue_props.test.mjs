// Property tests for the queue's model (R13): the pills, the lists and
// the one move a drop makes, over inputs fast-check draws. The state
// words and the drop answers are finite, so they are enumerated in full.
// Run by crates/workshop/tests/it/islands.rs with the other model tests, or:
//   node --test crates/workshop/tests/chat_queue_props.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { moveFor, queueView, stateOf, takes } from "../assets/industry-chat-queue.model.js";
import fc, { check } from "./fast_check.mjs";

const KINDS = ["run", "go", "ask", "quiet", "wait"];
const web = { name: "acme-web", repo: "acme/acme-web", tickets: "https://industry.example.org/f/acme-web/t/" };

// Keys that name something on every plain object, never an issue: what
// the server might hand over, and what the lists must not read as one.
const KEYS = fc.constantFrom("__proto__", "toString");
const ISSUES = fc.constantFrom(1, 2, 3, 9, 10, 99);
const IDs = fc.oneof(ISSUES, KEYS);

// States as the server sends them: a word, or one of the shaped ones.
const state = fc.oneof(
  fc.constantFrom("Running", "Planning", "CanStart", "NeedsApproval", "Held", "InReview", "Unreadable", "SomethingNew"),
  fc.record({ Stuck: fc.nat({ max: 999 }) }),
  fc.record({ Unnamed: fc.oneof(fc.constantFrom("NoMarker", "Edited", "Unreadable", "InBody", "Linked"), KEYS, fc.constant("Nonsense"), fc.constant("")) }),
  fc.record({ Waits: fc.array(fc.nat({ max: 99 }), { maxLength: 3 }) }),
  fc.record({ Phase: fc.oneof(fc.constantFrom("tehas:p-audit-review", ""), fc.string()) }),
  fc.jsonValue(),
);
const viewItem = (n) => fc.record({ issue: fc.constant(n), title: fc.oneof(fc.string(), fc.constant(null)), state });

// A queue the way /api/queue answers: orders that may name things the
// view does not hold, and a view that may be keyed by a name every
// object carries, rather than by an issue.
const pin = fc.oneof(fc.record({ issue: IDs }), fc.record({ epic: IDs }));
const queueQ = fc.record({
  order: fc.record({
    priority: fc.array(pin, { maxLength: 4 }),
    epics: fc.array(IDs, { maxLength: 3 }),
    loose: fc.array(IDs, { maxLength: 4 }),
  }),
  view: fc.record({
    epics: fc.array(fc.tuple(IDs, viewItem(0)), { maxLength: 3 }).map((pairs) => {
      const e = {};
      for (const [id, seed] of pairs) {
        const parts = seed.state;
        Object.defineProperty(e, String(id), {
          value: { epic: id, title: "Epic " + id, parts: [{ issue: seed.issue + 100, title: "Part", state: parts }] },
          enumerable: true,
          writable: true,
          configurable: true,
        });
      }
      return e;
    }),
    loose: fc.array(fc.tuple(IDs, viewItem(0)), { maxLength: 4 }).map((pairs) => {
      const l = {};
      for (const [id, item] of pairs) {
        Object.defineProperty(l, String(id), { value: item, enumerable: true, writable: true, configurable: true });
      }
      return l;
    }),
  }),
  next: fc.array(IDs, { maxLength: 3 }),
  paused: fc.constant(null),
  held: fc.constant({}),
});

test("stateOf answers every value with a word and a known kind, and never throws", () => {
  check(
    fc.property(fc.jsonValue(), state, (anything, shaped) => {
      for (const v of [anything, shaped]) {
        const s = stateOf(v);
        assert.equal(typeof s.text, "string");
        assert.ok(s.text.length > 0, "a pill always says something: " + JSON.stringify(v));
        assert.ok(KINDS.includes(s.kind), "a pill has a known kind: " + JSON.stringify(v));
        // A hint, when there is one, is words the page shows, never a
        // stray object the lookup fell through to.
        assert.ok(s.hint === undefined || typeof s.hint === "string", "a hint reads as words: " + JSON.stringify(v));
      }
    }),
    1000,
  );
});

test("the state words, the shaped states and what no one knows read as this table", () => {
  // The finite set, in full: every word, every shaped state, a plugin
  // phase, an unknown word and what is not a state at all.
  const table = [
    ["Running", "running", "run"],
    ["Planning", "blueprint", "run"],
    ["CanStart", "can start", "go"],
    ["NeedsApproval", "needs approval", "ask"],
    ["Held", "held", "quiet"],
    ["InReview", "in review", "quiet"],
    ["Unreadable", "waits, marker does not read", "wait"],
    ["SomethingNew", "SomethingNew", "quiet"],
    [{ Stuck: 73 }, "stuck, PR #73", "ask"],
    [{ Unnamed: "Edited" }, "held, no blocker named", "wait"],
    [{ Unnamed: "Nonsense" }, "held, no blocker named", "wait"],
    [{ Waits: [9, 12] }, "waits on #9, #12", "wait"],
    [{ Waits: [] }, "waits", "wait"],
    [{ Phase: "tehas:p-audit-review" }, "tehas:p-audit-review", "run"],
    [{ Phase: "" }, "Phase", "quiet"],
    [{}, "unknown", "quiet"],
    [null, "unknown", "quiet"],
    ["", "unknown", "quiet"],
  ];
  for (const [stateIn, text, kind] of table) {
    const s = stateOf(stateIn);
    assert.deepEqual([s.text, s.kind], [text, kind], JSON.stringify(stateIn));
  }
});

test("the lists hold only what the view holds, and the pins keep their rows", () => {
  check(
    fc.property(queueQ, fc.oneof(fc.constant(web), fc.constant(null)), (q, f) => {
      const m = queueView(q, {}, f);
      assert.equal(m.ready, true);
      // What runs now is at work and cannot be dragged.
      for (const r of m.now) {
        assert.equal(r.fixed, true);
        assert.equal(r.pill.kind, "run");
      }
      // An issue is in one list only: nothing sits in Priority and Bugs
      // and chores at once.
      const prioIssues = new Set(m.prio.filter((r) => r.kind === "issue").map((r) => r.n));
      for (const r of m.loose) assert.ok(!prioIssues.has(r.n), "#" + r.n + " is not in two lists");
      // A pinned item is not in its own list as well.
      const pinnedIssues = new Set(q.order.priority.filter((p) => p.issue !== undefined).map((p) => p.issue));
      for (const r of m.loose) assert.ok(!pinnedIssues.has(r.n), "#" + r.n + " is pinned, not loose");
      const pinnedEpics = new Set(q.order.priority.filter((p) => p.epic !== undefined).map((p) => p.epic));
      for (const r of m.epics) assert.ok(!pinnedEpics.has(r.n), "epic " + r.n + " is pinned, not in Epics");
      // Every row names something the view really holds, never a name
      // every plain object answers to.
      for (const r of m.loose) assert.ok(Object.hasOwn(q.view.loose, r.n), "the loose row for " + r.n + " comes from the view");
      for (const r of m.epics) assert.ok(Object.hasOwn(q.view.epics, r.n), "the epic row for " + r.n + " comes from the view");
      for (const r of m.prio) {
        if (r.kind === "epic") assert.ok(Object.hasOwn(q.view.epics, r.n), "the pinned epic " + r.n + " comes from the view");
        else {
          const held = Object.hasOwn(q.view.loose, r.n) || Object.values(q.view.epics).some((e) => (e.parts || []).some((p) => p.issue === r.n));
          assert.ok(held, "the pinned issue " + r.n + " comes from the view");
        }
      }
      // A pill always reads, whatever the state was.
      for (const r of [...m.now, ...m.prio, ...m.epics, ...m.loose]) {
        assert.ok(KINDS.includes(r.pill.kind));
        assert.ok(r.pill.text.length > 0);
      }
    }),
    1000,
  );
});

test("a list takes nothing while blocked or of a fixed item, and exactly its table otherwise", () => {
  const q = {
    order: { priority: [{ issue: 10 }], epics: [1], loose: [9, 10] },
    view: { epics: { 1: { epic: 1, title: "E", parts: [] } }, loose: { 9: { issue: 9, title: "L", state: "CanStart" } } },
    next: [],
    paused: null,
  };
  for (const name of ["prio", "epics", "loose", "now", "elsewhere"]) {
    for (const kind of ["issue", "epic"]) {
      for (const from of ["loose", "prio", "epics", "part", "now"]) {
        for (const fixed of [true, false]) {
          for (const blocked of [true, false]) {
            for (const n of [9, 99]) {
              const d = { kind, n, from, fixed };
              const got = takes(name, d, q, blocked);
              assert.equal(typeof got, "boolean");
              if (blocked || fixed) {
                assert.equal(got, false, name + " takes nothing from " + JSON.stringify(d) + " while blocked or fixed");
                continue;
              }
              if (name === "prio") assert.equal(got, true);
              else if (name === "epics") assert.equal(got, kind === "epic" && (from === "epics" || from === "prio"));
              else if (name === "loose") assert.equal(got, kind === "issue" && (from === "loose" || from === "prio") && Object.hasOwn(q.view.loose, n));
              else assert.equal(got, false, "what no list is takes nothing");
            }
          }
        }
      }
    }
  }
});

test("a drop's move places within the list it names, and never throws", () => {
  const q = {
    order: { priority: [{ issue: 10 }, { epic: 1 }], epics: [1, 2], loose: [9, 10] },
    view: { epics: {}, loose: {} },
    next: [],
    paused: null,
  };
  // The finite set, in full: every list name, kind, place it came from,
  // fixed or not, dragged number and place it lands before. The take
  // test above says which of these a list lets go; here every one of
  // them makes its move, and each move places within the list it names.
  for (const name of ["prio", "epics", "loose", "now", "elsewhere"]) {
    for (const kind of ["issue", "epic"]) {
      for (const from of ["loose", "prio", "epics", "part", "now"]) {
        for (const fixed of [true, false]) {
          for (const n of [1, 2, 9, 10, 99]) {
            const d = { kind, n, from, fixed };
            for (const before of [null, { n: 9, kind: "issue" }, { n: 1, kind: "epic" }]) {
              const move = moveFor(name, d, before, q);
              if (name === "prio") {
                assert.equal(move.kind, "pin");
                assert.ok(Number.isInteger(move.at) && move.at >= 0 && move.at <= q.order.priority.length, "at is a place in Priority");
              } else if (d.from === "prio") {
                assert.equal(move.kind, "unpin");
                assert.equal(move.at, undefined);
              } else if (name === "epics") {
                assert.equal(move.kind, "epic");
                assert.ok(Number.isInteger(move.at) && move.at >= 0 && move.at <= q.order.epics.length, "at is a place in Epics");
              } else {
                assert.equal(move.kind, "loose");
                assert.ok(Number.isInteger(move.at) && move.at >= 0 && move.at <= q.order.loose.length, "at is a place in Bugs and chores");
              }
            }
          }
        }
      }
    }
  }
});
