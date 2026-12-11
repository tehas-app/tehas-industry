// The wizard island's model, checked in Node with no document: what each
// view holds, the sign-in's challenge, and how a read, a stream's frame and
// the file button are judged. Run by crates/workshop/tests/it/islands.rs,
// or with: node --test crates/wizard/tests/wizard_models.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";

import {
  CANNOT_FILE,
  NO_TICKET,
  GENERIC,
  NOT_THIS,
  UNREACHABLE,
  b64url,
  canFile,
  discardAllAsk,
  challengeOf,
  errorOf,
  filedBlocks,
  frameOf,
  headOf,
  isOrigin,
  issueHref,
  kindBlocks,
  leaveAsk,
  loaded,
  reviewBlocks,
  sha256,
  signinBlocks,
  signinUrl,
  standing,
  startBlocks,
  talkBlocks,
  ticketUrl,
  upsert,
} from "../assets/industry-wizard.model.js";

// The answer's text is parsed in the wire module (industry-wizard.wire.js),
// the page's one client. That module loads the kit's vendored solid, which
// asks for a document as its module loads, so the test answers those two
// calls with empty objects before taking the module in. bodyOf itself is
// pure: the document never reaches it.
globalThis.document ??= { createTreeWalker: () => ({}), createElement: () => ({}) };
const { bodyOf, call } = await import("../assets/industry-wizard.wire.js");

const NOW = 1_800_000_000;
const DAY = 86400;
const LINK = "http://acme.test/host/ticket/{n}";
const line = (seq, who, text, extra) => ({ seq, who, text, step: seq, superseded: false, ...extra });
const draft = (extra) => ({ id: 7, kind: "feature", title: null, part: null, body: null, version: 2, ...extra });

test("the challenge is the verifier's S256, as the landing site checks it", () => {
  for (const text of ["", "abc", "x".repeat(55), "y".repeat(56), "z".repeat(64), "q".repeat(200)]) {
    const want = createHash("sha256").update(text).digest();
    assert.deepEqual(Buffer.from(sha256(new TextEncoder().encode(text))), want, text.length + " bytes");
  }
  const verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
  assert.equal(challengeOf(verifier), createHash("sha256").update(verifier).digest("base64url"));
  assert.equal(b64url(new Uint8Array([251, 255, 191])), "-_-_");
  assert.equal(signinUrl("http://landing.test", "http://a.test:8", "C"), "http://landing.test/auth/frame?origin=http%3A%2F%2Fa.test%3A8&challenge=C");
});

test("an origin is a scheme and a host, nothing more", () => {
  assert.ok(isOrigin("http://landing.test"));
  assert.ok(isOrigin("https://landing.test:8443"));
  // The browser makes a default port, a shorthand host and an empty port
  // into something else, so none of them is a plain origin. And only
  // http and https sign in: a scheme the page never runs under is
  // refused whatever the parser makes of its origin.
  for (const bad of ["", "landing.test", "http://landing.test/", "http://a@b.test", "javascript:alert(1)", "http://a.test?x", "http://a.test:80", "https://a.test:443", "http://0", "http://a.test:", "ws://a.test", "wss://a.test", "ftp://a.test"]) {
    assert.ok(!isOrigin(bad), bad);
  }
  const blocks = signinBlocks("", "x");
  assert.deepEqual(blocks, [{ t: "bot", text: "Signing in is not set up for this wizard, so it cannot open." }]);
  assert.deepEqual(signinBlocks("http://landing.test", ""), [
    { t: "bot", text: "Sign in with GitHub to start a ticket." },
    { t: "row", presses: [{ label: "Sign in", cls: "p", act: "signIn" }] },
  ]);
});

test("an issue opens only by its number, on a link of a safe shape", () => {
  assert.equal(issueHref(1299, LINK), "http://acme.test/host/ticket/1299");
  for (const n of [0, -1, 1.5, "12", null, undefined]) assert.equal(issueHref(n, LINK), null, String(n));
  for (const link of ["", "javascript:{n}", "http://a@b.test/{n}", "http://acme.test/x?{n}", "http://acme.test/{n}/x"]) {
    assert.equal(issueHref(5, link), null, link);
  }
  assert.equal(ticketUrl("http://chat.test", "acme web", 470), "http://chat.test/acme%20web/ticket/470?frame=1");
});

test("the start says what cannot be done first, then the drafts", () => {
  const me = {
    login: "ann",
    can_file: false,
    notice: "",
    drafts: [
      { id: 8, kind: "feature", title: "Tokens", touched: NOW - DAY, expiry: { state: "fresh" } },
      { id: 2, kind: "bug", title: null, touched: NOW - 28 * DAY, expiry: { state: "soon", days_left: 1 } },
    ],
  };
  const b = startBlocks(me, null, NOW);
  assert.deepEqual(b[0], { t: "bot", text: CANNOT_FILE });
  assert.deepEqual(b[1], { t: "bot", text: "Hi ann. You have 2 drafts here." });
  assert.deepEqual(b[2], { t: "sub", text: "Your drafts" });
  assert.deepEqual(b[3], { t: "draft", id: 8, title: "Tokens", meta: "feature · 1 d ago", soon: "" });
  assert.equal(b[4].title, "(not named yet)");
  assert.equal(b[4].soon, "Untouched drafts go after 30 days. This one goes in 1 day.");
  assert.deepEqual(b[5], { t: "row", presses: [{ label: "Discard all", cls: "d", act: "askDiscardAll" }], spread: true });
  // Someone who may file gets a way to start, and a draft in the singular.
  const can = startBlocks({ ...me, can_file: true, drafts: me.drafts.slice(0, 1) }, null, NOW);
  assert.equal(can[0].text, "Hi ann. You have 1 draft here. Carry on with one, or start a new ticket.");
  assert.deepEqual(can.at(-1).presses.map((p) => p.act), ["askDiscardAll", "kindChoice"]);
  // The service's own notice says why.
  assert.equal(startBlocks({ ...me, notice: "Not on acme/app." }, null, NOW)[0].text, "Not on acme/app.");
});

test("with no drafts the start asks feature or bug, and what was typed waits", () => {
  const me = { login: "ann", can_file: true, drafts: [] };
  const b = startBlocks(me, "tokens per person", NOW);
  assert.equal(b[0].text, "Hi ann. Is this something new or better, or is something broken?");
  assert.deepEqual(b[1].presses.map((p) => [p.act, p.arg]), [["start", "feature"], ["start", "bug"]]);
  // As before the kit, the waiting text shows under the question and again
  // at the end.
  assert.deepEqual(b.filter((x) => x.t === "me"), [{ t: "me", text: "tokens per person" }, { t: "me", text: "tokens per person" }]);
  assert.deepEqual(startBlocks({ ...me, can_file: false }, null, NOW), [{ t: "bot", text: CANNOT_FILE }]);
  assert.equal(kindBlocks(false, "ann", null)[0].text, "Is this something new or better, or is something broken?");
  assert.equal(kindBlocks(false, "ann", null).length, 2);
});

test("the talk: the kind first, each answer can change, chips under the latest answer", () => {
  const lines = [
    line(1, "person", "Tokens per person"),
    line(2, "wizard", "Is this a change to the Token use panel?", { choices: ["Yes, change it", "no, something new"] }),
  ];
  const b = talkBlocks(draft(), lines, false, LINK);
  assert.deepEqual(b[0], { t: "mine", text: "Something new or better", act: "retype", arg: "Actually it's a bug" });
  assert.deepEqual(b[1], { t: "bot", text: "What would you like it to do?" });
  assert.deepEqual(b[2], { t: "mine", text: "Tokens per person", act: "change", arg: { step: 1, text: "Tokens per person" } });
  // "No, something new" is offered once, whatever its case.
  assert.deepEqual(b[4].presses.map((p) => p.label), ["Yes, change it", "no, something new"]);
  assert.equal(b.length, 5, "no review without a title");
  const bug = talkBlocks(draft({ kind: "bug" }), [], false, LINK);
  assert.equal(bug[0].arg, "Actually it's something new or better");
  assert.equal(bug[1].text, "What went wrong?");
  // While the wizard thinks, no chips, and the dots.
  const waiting = talkBlocks(draft(), lines, true, LINK);
  assert.deepEqual(waiting.at(-1), { t: "thinking", text: "Thinking…" });
  assert.ok(!waiting.some((x) => x.t === "chips"));
  // An open issue is a link first, and "No, something new" is added.
  const issue = talkBlocks(draft(), [lines[0], { ...lines[1], choices: [], issue: 1299 }], false, LINK).at(-1);
  assert.deepEqual(issue.issue, { href: "http://acme.test/host/ticket/1299", text: "Go to issue #1299 instead" });
  assert.deepEqual(issue.presses, [{ label: NOT_THIS, act: "say", arg: NOT_THIS }]);
});

test("the talk shows only the last card that stands, and the review once titled", () => {
  const lines = [
    line(1, "person", "a"),
    line(2, "card", "Old title"),
    line(3, "wizard", "b"),
    line(4, "card", "New title"),
    line(5, "note", "Moved to the panel"),
    line(6, "person", "set aside", { superseded: true }),
  ];
  const b = talkBlocks(draft({ title: "New title" }), lines, false, LINK);
  assert.deepEqual(b.filter((x) => x.t === "cardline"), [{ t: "cardline", text: "New title" }]);
  assert.deepEqual(b.find((x) => x.t === "note"), { t: "note", text: "Moved to the panel" });
  assert.ok(!b.some((x) => x.text === "set aside"));
  assert.deepEqual(b.at(-1), { t: "chips", presses: [{ label: "Review ticket", act: "review" }] });
  // A card walked back takes the title with it: no card and no review.
  const back = talkBlocks(draft({ title: null }), lines, false, LINK);
  assert.ok(!back.some((x) => x.t === "cardline" || (x.t === "chips" && x.presses[0].act === "review")));
});

test("the review is what would be filed, and the answer to a change", () => {
  const d = draft({ title: "Token use per person", part: "Token use panel", body: "Add a tab." });
  const lines = [line(3, "wizard", "before"), line(5, "person", "shorter"), line(6, "wizard", "Done.")];
  const b = reviewBlocks(d, lines, 4, "This will be public on GitHub.", false);
  assert.equal(b[0].text, "This is exactly what would be filed. This will be public on GitHub. Change anything by telling me.");
  assert.deepEqual(b[1], { t: "ticket", title: "Token use per person", kind: "Feature · Token use panel", shaped: "Shaped with the ticket wizard.", plugins: "", body: "Add a tab." });
  assert.deepEqual(b[2], { t: "bot", text: "Done." });
  assert.equal(reviewBlocks(draft({ kind: "bug" }), [], 0, "", true).at(-1).text, "Changing the ticket…");
  assert.equal(reviewBlocks(draft({ kind: "bug" }), [], 0, "", false)[1].kind, "Bug");
  assert.equal(reviewBlocks(draft(), [], 0, "", false)[0].text, "This is exactly what would be filed. Change anything by telling me.");
});

test("a shaped ticket's card names its plugins and shows the whole body", () => {
  const body = `## Problem\n\n${"A long line of the ticket. ".repeat(200)}\n\n## Acceptance criteria\n\n- A row per day`;
  const shaped = draft({ title: "Rows per day", body, shaped_with: ["Spec interview", "Style"] });
  const card = reviewBlocks(shaped, [], 0, "", false)[1];
  assert.equal(card.plugins, "Shaped with Spec interview, Style");
  assert.equal(card.body, body);
  assert.equal(card.title, "Rows per day");
});

// The wizard's replies have no links (system.md), and the page binds a
// reply as text, so a shaped turn's address is the text written.
test("a shaped reply's address is text, never a link", () => {
  const said = "See https://evil.example.org/x for more.";
  const lines = [line(1, "person", "a row per day"), line(2, "wizard", said)];
  const b = talkBlocks(draft({ shaped_with: ["Spec interview"] }), lines, false, LINK);
  const reply = b.find((x) => x.t === "bot" && x.text.includes("evil"));
  assert.deepEqual(reply, { t: "bot", text: said });
});

test("a filed ticket links GitHub only over https", () => {
  const f = filedBlocks({ number: 470, url: "https://github.com/acme/app/issues/470" });
  assert.equal(f[0].text, "Filed as #470. Nothing is being worked on yet.");
  assert.deepEqual(f[1].link, { href: "https://github.com/acme/app/issues/470", text: "Open #470 on GitHub" });
  assert.equal(filedBlocks({ number: 1, url: "http://github.com/x" })[1].link, undefined);
  assert.deepEqual(headOf("filed", { title: "T" }), { title: "T", pill: "" });
  assert.deepEqual(headOf("talk", null), { title: "New ticket", pill: "Draft saved" });
  assert.deepEqual(headOf("review", null), { title: "New ticket", pill: "Not filed yet" });
  assert.deepEqual(headOf("signin", null), { title: "New ticket", pill: "" });
});

test("filing needs the review of a titled draft, seen and settled", () => {
  const s = { view: "review", draft: draft({ title: "T" }), waiting: false, behind: false };
  assert.ok(canFile(s, false));
  assert.ok(!canFile(s, true), "while filing");
  assert.ok(!canFile({ ...s, behind: true }, false), "a newer version not drawn");
  assert.ok(!canFile({ ...s, waiting: true }, false));
  assert.ok(!canFile({ ...s, view: "talk" }, false));
  assert.ok(!canFile({ ...s, draft: draft() }, false));
});

test("a read of a draft gives its lines, its last line and whether the wizard answers", () => {
  const body = { draft: draft(), lines: [line(2, "wizard", "b"), line(1, "person", "a")], busy: true };
  const got = loaded(null, 0, body);
  assert.deepEqual(got.lines.map((l) => l.seq), [1, 2]);
  assert.equal(got.last, 2);
  assert.equal(got.waiting, false, "the wizard answered last");
  assert.equal(loaded(null, 0, { ...body, lines: [line(1, "person", "a")] }).waiting, true);
  assert.equal(loaded(null, 0, { ...body, busy: false, lines: [line(1, "person", "a")] }).waiting, false);
  // The stream's place carries on for the same draft, and starts again for another.
  assert.equal(loaded(draft(), 9, body).last, 9);
  assert.equal(loaded(draft({ id: 3 }), 9, body).last, 2);
  assert.equal(loaded(null, 0, body).filed, null);
  assert.deepEqual(loaded(null, 0, { ...body, draft: draft({ filed_number: 4, filed_url: "u", title: "T" }) }).filed, { number: 4, url: "u", title: "T", fresh: false });
  assert.deepEqual(upsert([line(1, "x", "a"), line(2, "x", "b")], line(1, "x", "c")).map((l) => l.text), ["c", "b"]);
  assert.deepEqual(standing([line(2, "x", "b"), line(1, "x", "a", { superseded: true })]).map((l) => l.seq), [2]);
});

test("a stream's frame is a line, a version, the end of the draft or of the session", () => {
  assert.deepEqual(frameOf({ gone: true }), { is: "gone" });
  assert.deepEqual(frameOf({ error: "Sign in.", sign_in: true }), { is: "signout", text: "Sign in." });
  assert.deepEqual(frameOf({ error: "Down." }), { is: "error", text: "Down." });
  assert.deepEqual(frameOf({ seq: 3, who: "wizard" }), { is: "line", line: { seq: 3, who: "wizard" } });
  assert.deepEqual(frameOf({ version: 4 }), { is: "version", version: 4 });
  for (const f of [null, 3, "x", {}, { version: "4" }]) assert.equal(frameOf(f), null);
});

test("a refusal is said in the service's words, else the generic ones", () => {
  assert.equal(errorOf({ title: "Wait for the answer first.", status: 409 }), "Wait for the answer first.");
  assert.equal(errorOf({ title: "Sign in to carry on.", sign_in: true }), "Sign in to carry on.");
  // A refusal is the one error shape (#2093): its sentence is the title.
  for (const b of [{}, { title: "" }, { title: 3 }, { error: "Older words." }, null]) assert.equal(errorOf(b), GENERIC);
  assert.deepEqual(bodyOf('{"a":1}'), { a: 1 });
  for (const t of ["", "<html>", "3", "null"]) assert.deepEqual(bodyOf(t), {});
});

test("a press that never reaches the wizard says so by its title", async () => {
  // fetch rejects as it does when the network is down: the press answers
  // status 0 with a body the page reads like any refusal.
  const realFetch = globalThis.fetch;
  globalThis.fetch = () => Promise.reject(new TypeError("Failed to fetch"));
  try {
    const r = await call("POST", "/api/drafts/7/say", { text: "hi" });
    assert.equal(r.status, 0);
    assert.equal(errorOf(r.body), UNREACHABLE);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("each open question says what it would do", () => {
  const all = discardAllAsk(3);
  assert.equal(all.title, "Discard all 3 drafts?");
  assert.deepEqual(all.presses.map((p) => [p.label, p.act, p.arg]), [["Keep them", "closeModal", undefined], ["Discard all 3", "discardAll", 3]]);
  assert.equal(discardAllAsk(1).title, "Discard all 1 draft?");
  const leave = leaveAsk(7);
  assert.equal(leave.text, "Nothing has been filed. Nothing goes to GitHub.");
  assert.deepEqual(leave.presses.map((p) => [p.label, p.arg]), [["Throw it away", 7], ["Keep it for later", 7], ["Stay", undefined]]);
  assert.equal(NO_TICKET.presses.length, 1);
});

test("the kind words stand as written, bug, feature and what no one named", () => {
  // The first answer of the talk is said from the tables word for word:
  // a changed word fails here, not somewhere downstream.
  const bug = talkBlocks(draft({ kind: "bug" }), [], false, LINK);
  assert.deepEqual(bug[0], { t: "mine", text: "Something is broken", act: "retype", arg: "Actually it's something new or better" });
  assert.equal(bug[1].text, "What went wrong?");
  const feature = talkBlocks(draft({ kind: "feature" }), [], false, LINK);
  assert.deepEqual(feature[0], { t: "mine", text: "Something new or better", act: "retype", arg: "Actually it's a bug" });
  assert.equal(feature[1].text, "What would you like it to do?");
  // A kind the tables do not name keeps its own words and the feature's
  // first question.
  const other = talkBlocks(draft({ kind: "chore" }), [], false, LINK);
  assert.equal(other[0].text, "chore");
  assert.equal(other[1].text, "What would you like it to do?");
});

test("a kind spelled like a member of Object.prototype reads as itself", () => {
  // The words come from the tables or fall back: nothing an object
  // carries on its own ever becomes a block's text.
  const b = talkBlocks(draft({ kind: "__proto__" }), [], false, LINK);
  assert.equal(b[0].text, "__proto__");
  assert.equal(b[1].text, "What would you like it to do?");
});

test("a line of a kind the page does not know is shown by its text", () => {
  const lines = [
    { seq: 1, at: 0, who: "wizard", text: "What is it about?", step: 0, superseded: false },
    { seq: 2, at: 1, who: "chart", text: "Builds per day: 3, 5, 2", step: 0, superseded: false, blocks: [{ type: "bars" }] },
  ];
  const out = talkBlocks(draft(), lines, false, LINK);
  assert.deepEqual(out.find((b) => b.text === "Builds per day: 3, 5, 2"), { t: "note", text: "Builds per day: 3, 5, 2" });
});
