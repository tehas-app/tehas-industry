// The chat islands' models, checked in Node with no document: each is pure,
// (data, props, now) -> model. Run by tests/it/islands.rs, or with:
// node --test crates/workshop/tests/chat_models.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { barView } from "../assets/industry-chat-bar.model.js";
import { epicState, issueUrl, moveFor, pullUrl, queueView, stateOf, takes, tokens, waitUrl } from "../assets/industry-chat-queue.model.js";
import { hashOf, isReader, lineView, presenceView, reasonOf, target, thinkingAfter } from "../assets/industry-chat-talk.model.js";

const item = (issue, title, state) => ({ issue, title, state });
const queue = (order) => ({
  order: order || { priority: [], epics: [1], loose: [9, 10] },
  view: {
    epics: { 1: { epic: 1, title: "Maps", parts: [item(2, "Draw the map", "CanStart"), item(3, "Tiles", "NeedsApproval")] } },
    loose: { 9: item(9, "Fix the header", "CanStart"), 10: item(10, "Bump a client", { Waits: [9] }) },
  },
  next: [2],
  paused: null,
});
const web = { name: "acme-web", repo: "acme/acme-web", origin: "https://acme-web.example.org", tickets: "https://industry.example.org/f/acme-web/t/" };

test("the bar has a tab per factory and the open one's dashboard", () => {
  const m = barView([{ name: "a", waiting: true }, { name: "b" }], "b", "example.org", "jules");
  assert.deepEqual(m.tabs, [
    { name: "a", on: false, waiting: true },
    { name: "b", on: true, waiting: false },
  ]);
  assert.equal(m.landing, "//industry.example.org/");
  assert.deepEqual(m.dashboard, { href: "//b.example.org/", text: "b dashboard ↗" });
  assert.equal(m.login, "jules");
  const bare = barView([], null, "", "");
  assert.equal(bare.landing, null);
  assert.deepEqual(bare.dashboard, { href: null, text: "" });
});

test("a queue sorts its rows into the lists", () => {
  const q = queue({ priority: [{ issue: 10 }], epics: [1], loose: [9, 10, 11] });
  q.view.loose[11] = item(11, "Rotate the keys", "Running");
  const m = queueView(q, { 11: { input: 1200, output: 300 } }, web);
  assert.equal(m.ready, true);
  assert.deepEqual(m.now.map((r) => r.n), [11]);
  assert.equal(m.now[0].tokens.text, "1,500 tokens · 1,200 in, 300 out");
  assert.deepEqual(m.prio.map((r) => [r.kind, r.n, r.from]), [["issue", 10, "prio"]]);
  assert.deepEqual(m.epics.map((r) => r.n), [1]);
  assert.deepEqual(m.epics[0].parts.map((r) => [r.n, r.from]), [[2, "part"], [3, "part"]]);
  assert.equal(m.epics[0].meta, "2 open parts · next #2");
  // Pinned and running issues leave Bugs and chores.
  assert.deepEqual(m.loose.map((r) => r.n), [9]);
  assert.equal(m.loose[0].href, "https://industry.example.org/f/acme-web/t/9");
  // Every row is named by what it is and where it sits, so a new queue
  // keeps the row.
  assert.equal(new Set([...m.prio, ...m.epics, ...m.loose].map((r) => r.key)).size, 3);
  assert.equal(
    m.next.map((r) => r.text).join(""),
    "Next up when a slot frees: #2 (part of epic #1)",
  );
});

test("a list never reads what the view does not hold as its own", () => {
  // An order may name anything, and a view is a plain object: a name
  // every object answers to, an order alone or a key set through the
  // prototype, must not become a row or stop the page.
  const q = queue({ priority: [{ issue: "__proto__" }, { epic: "toString" }], epics: ["__proto__"], loose: ["__proto__", "toString"] });
  const m = queueView(q, {}, web);
  assert.deepEqual(m.now, []);
  assert.deepEqual(m.prio, []);
  assert.deepEqual(m.epics, []);
  assert.deepEqual(m.loose, []);
  // What the view holds as its own reads normally, the key spelled like
  // a member of Object.prototype or not.
  Object.defineProperty(q.view.loose, "__proto__", {
    value: { issue: 12, title: "Kept", state: "CanStart" },
    enumerable: true,
    writable: true,
    configurable: true,
  });
  const withOwn = queueView({ ...q, order: { priority: [], epics: [], loose: ["__proto__"] } }, {}, web);
  assert.deepEqual(withOwn.loose.map((r) => [r.n, r.title]), [["__proto__", "Kept"]]);
});

test("a queue not read yet or paused says so", () => {
  assert.deepEqual(queueView(null, {}, web, "Forge").next, [{ text: "Reading the queue from Forge…" }]);
  const paused = queueView({ paused: "GitHub did not answer." }, {}, web);
  assert.equal(paused.ready, false);
  assert.equal(paused.next[0].text, "The queue is paused: GitHub did not answer.");
  const q = queue();
  q.paused = "The labels do not read.";
  const m = queueView(q, {}, web);
  assert.equal(m.paused, true);
  assert.deepEqual(m.next[0], { text: "The queue is paused: ", b: true, warn: true });
});

test("a held start says why", () => {
  const q = queue();
  q.held = { 10: "it changes src/q.rs too" };
  const said = queueView(q, {}, web).next.map((r) => r.text).join("");
  assert.ok(said.endsWith(" Held out of the start order: #10, as it changes src/q.rs too."), said);
});

test("a pill says the state, and asks link to where someone is needed", () => {
  assert.deepEqual(stateOf("Running"), { text: "running", kind: "run" });
  assert.equal(stateOf({ Waits: [9, 12] }).text, "waits on #9, #12");
  assert.equal(stateOf({ Unnamed: "Edited" }).kind, "wait");
  assert.equal(stateOf({ Unnamed: "Nonsense" }).text, "held, no blocker named");
  // The hint is words from the table or nothing: a reason named after a
  // member every plain object has gets none.
  assert.equal(stateOf({ Unnamed: "__proto__" }).hint, undefined);
  assert.equal(typeof stateOf({ Unnamed: "Unreadable" }).hint, "string");
  assert.equal(epicState({ epic: 1, parts: [item(4, "x", "Planning")] }).text, "blueprint #4");
  assert.equal(epicState({ epic: 1, parts: [] }).text, "no open parts");
  assert.deepEqual(stateOf("Held"), { text: "held", kind: "quiet" });
  assert.deepEqual(stateOf("InReview"), { text: "in review", kind: "quiet" });
  assert.equal(epicState({ epic: 1, parts: [item(4, "x", "Held"), item(5, "y", "InReview")] }).text, "in review");
  assert.equal(epicState({ epic: 1, parts: [item(4, "x", "Held")] }).text, "held");
  const q = queue();
  q.view.loose[9].state = { Stuck: 73 };
  const pill = queueView(q, {}, web).loose.find((r) => r.n === 9).pill;
  assert.deepEqual(pill, {
    text: "stuck, PR #73 ↗",
    kind: "ask",
    hint: "The cycle stopped and this pull request needs someone",
    href: "https://github.com/acme/acme-web/pull/73",
  });
});

test("links go to the ticket page, a pull request and another repository to GitHub", () => {
  assert.equal(issueUrl(web, 9), "https://industry.example.org/f/acme-web/t/9");
  assert.equal(issueUrl({ repo: "acme/acme-web" }, 9), "https://github.com/acme/acme-web/issues/9");
  // A factory with its own site but no ticket page in the shell links to
  // GitHub, never to the factory's old address.
  assert.equal(
    issueUrl({ repo: "acme/acme-web", origin: "https://acme-web.example.org", tickets: null }, 9),
    "https://github.com/acme/acme-web/issues/9",
  );
  assert.equal(issueUrl({ name: "x" }, 9), null);
  assert.equal(pullUrl(web, 4), "https://github.com/acme/acme-web/pull/4");
  assert.equal(waitUrl(web, "acme/acme-web/issues/7"), "https://industry.example.org/f/acme-web/t/7");
  assert.equal(waitUrl(web, "acme/other/issues/7"), "https://github.com/acme/other/issues/7");
  assert.equal(waitUrl(web, "acme/acme-web/pull/7"), "https://github.com/acme/acme-web/pull/7");
});

test("tokens not counted are said in words, never as a zero", () => {
  assert.deepEqual(tokens(null), { known: false, text: "Tokens: not counted yet", title: null });
  assert.equal(tokens({ input: 0, output: 5 }).known, true);
});

test("a list takes what it can hold, and nothing while blocked", () => {
  const q = queue();
  const issue = { kind: "issue", n: 9, from: "loose", fixed: false };
  const epic = { kind: "epic", n: 1, from: "epics", fixed: false };
  assert.equal(takes("prio", issue, q, false), true);
  assert.equal(takes("prio", issue, q, true), false);
  assert.equal(takes("prio", { ...issue, fixed: true }, q, false), false);
  assert.equal(takes("loose", issue, q, false), true);
  assert.equal(takes("loose", { ...issue, n: 2, from: "part" }, q, false), false);
  assert.equal(takes("epics", epic, q, false), true);
  assert.equal(takes("epics", issue, q, false), false);
  assert.equal(takes("prio", null, q, false), false);
  // Bugs and chores read the view by its own keys, as the lists do: a
  // name every plain object answers to on its own never opens a drop,
  // and the list opens for it only when the view holds it as its own.
  assert.equal(takes("loose", { kind: "issue", n: "__proto__", from: "loose", fixed: false }, q, false), false);
  Object.defineProperty(q.view.loose, "__proto__", { value: { issue: 7, title: "P", state: "CanStart" }, enumerable: true, writable: true, configurable: true });
  assert.equal(takes("loose", { kind: "issue", n: "__proto__", from: "loose", fixed: false }, q, false), true);
});

test("a drop makes one move", () => {
  const q = queue({ priority: [{ issue: 10 }], epics: [1], loose: [9, 10] });
  assert.deepEqual(moveFor("prio", { kind: "issue", n: 9, from: "loose" }, null, q), { kind: "pin", pin: { issue: 9 }, at: 1 });
  assert.deepEqual(moveFor("prio", { kind: "epic", n: 1, from: "epics" }, { n: 10, kind: "issue" }, q), {
    kind: "pin",
    pin: { epic: 1 },
    at: 0,
  });
  assert.deepEqual(moveFor("loose", { kind: "issue", n: 10, from: "prio" }, null, q), { kind: "unpin", pin: { issue: 10 } });
  assert.deepEqual(moveFor("loose", { kind: "issue", n: 10, from: "loose" }, { n: 9, kind: "issue" }, q), {
    kind: "loose",
    issue: 10,
    at: 0,
  });
  assert.deepEqual(moveFor("epics", { kind: "epic", n: 1, from: "epics" }, null, q), { kind: "epic", epic: 1, at: 0 });
});

test("each kind of line draws as its own row", () => {
  const at = Date.parse("2026-11-19T12:00:00Z") / 1000;
  const now = at * 1000 + 60000;
  const mw = lineView(4, { kind: "millwright", text: "Hi", at }, "<p>Hi</p>", "acme-web", now);
  assert.equal(mw.cls, "msg mw");
  assert.equal(mw.id, "l4");
  assert.equal(mw.html, "<p>Hi</p>");
  assert.equal(mw.stamp.href, "#acme-web/4");
  assert.ok(mw.stamp.text.length > 0);
  const ask = lineView(5, { kind: "question", text: "?", links: ["javascript:x", "https://github.com/a/b/issues/9"], at }, "", "x", now, "Forge");
  assert.deepEqual(ask.links, [{ href: "https://github.com/a/b/issues/9", text: "Open #9 on Forge ↗" }]);
  assert.equal(lineView(6, { kind: "sender", from: "bot", text: "", at }, "", "x", now).who, "bot · a program, not the administrator");
  const note = lineView(7, { kind: "folded", text: "<b>2 events</b>" }, undefined, "x", now);
  assert.deepEqual([note.cls, note.text, note.html, note.stamp], ["note folded", "<b>2 events</b>", null, null]);
  assert.equal(lineView(8, { kind: "working", text: "Reading #943" }, null, "x", now).text, "Millwright read #943");
  assert.equal(lineView(9, { kind: "unheard-of" }, null, "x", now), null);
});

test("thinking starts with a message and ends with an answer or a refusal", () => {
  assert.equal(thinkingAfter({ kind: "admin" }, false), true);
  assert.equal(thinkingAfter({ kind: "folded" }, true), true);
  assert.equal(thinkingAfter({ kind: "note", text: "Millwright stopped unexpectedly and was restarted." }, true), true);
  assert.equal(thinkingAfter({ kind: "note", text: "Millwright could not take the last message." }, true), false);
  assert.equal(thinkingAfter({ kind: "millwright" }, true), false);
});

test("who has control decides who may act", () => {
  assert.equal(isReader({ holder: null, you: "a" }), false);
  assert.equal(isReader({ holder: "a", you: "a" }), false);
  assert.equal(isReader({ holder: "b", you: "a" }), true);
  assert.deepEqual(presenceView({ here: 1, holder: "b", you: "a" }, "acme-web"), {
    reader: true,
    text: "1 person here · b has control",
    placeholder: "Reading only: b has control",
  });
  assert.equal(presenceView({ here: 2, holder: null, you: "a" }, "acme-web").placeholder, "Message millwright about acme-web");
});

test("a link names a tab and a line", () => {
  assert.deepEqual(target("#acme-web/150"), { name: "acme-web", seq: 150 });
  assert.deepEqual(target("#acme-web"), { name: "acme-web", seq: null });
  assert.deepEqual(target("#%E0%A4%A"), { name: "", seq: null });
  assert.equal(hashOf("a b", 3), "#a%20b/3");
});

test("a plugin's phase and a state the page does not know show by their names", () => {
  assert.deepEqual(stateOf({ Phase: "tehas:p-audit-review" }), { text: "tehas:p-audit-review", kind: "run" });
  assert.equal(epicState({ epic: 1, parts: [item(4, "x", { Phase: "tehas:p-audit-review" })] }).text, "tehas:p-audit-review #4");
  assert.deepEqual(stateOf("SomethingNew"), { text: "SomethingNew", kind: "quiet" });
  assert.equal(stateOf({ AnotherNew: 3 }).text, "AnotherNew");
  // A phase with no name says nothing: it is shown as a state the page
  // does not know, never as a pill with no word on it. An epic part of
  // that state reads the same way, by its key name, and a named phase
  // on another part still wins.
  assert.deepEqual(stateOf({ Phase: "" }), { text: "Phase", kind: "quiet" });
  assert.deepEqual(epicState({ epic: 1, parts: [item(5, "x", { Phase: "" })] }), { text: "Phase #5", kind: "quiet" });
  assert.equal(epicState({ epic: 1, parts: [item(5, "x", { Phase: "" }), item(6, "y", { Phase: "tehas:p-audit-review" })] }).text, "tehas:p-audit-review #6");
  // The name of an unknown state is the first key that says something.
  assert.deepEqual(stateOf({ "": false }), { text: "unknown", kind: "quiet" });
});

test("a refusal is said by its problem's title, else the fallback", () => {
  assert.equal(reasonOf({ title: "Only labellers act here.", status: 403 }, "No."), "Only labellers act here.");
  assert.equal(reasonOf({ title: "" }, "No."), "No.");
  assert.equal(reasonOf({ title: 7 }, "No."), "No.");
  // The old member alone is not read (#2093).
  assert.equal(reasonOf({ error: "Gone." }, "No."), "No.");
  assert.equal(reasonOf({}, "No."), "No.");
});
