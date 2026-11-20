// The concierge page's model, checked in Node with no document: which links
// it makes, what a card offers, and what each answer of the service means.
// Run by crates/workshop/tests/it/islands.rs, or with:
// node --test crates/concierge/tests/concierge_models.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import {
  LOST,
  LOST_LONG,
  RETRIES,
  RETRY_MS,
  SLOW_MS,
  SLOW_RETRIES,
  afterRead,
  bodyOf,
  cardOf,
  copyText,
  filedNumber,
  isRepo,
  shapeOf,
  shownText,
  stillClosed,
  wizardLink,
} from "../assets/industry-concierge.model.js";

const REPO = "acme/web";
const FORM = "https://github.com/acme/web/issues/new?title=A%20title&body=A%20body.";

test("each kind of line has its shape, and any other is a note", () => {
  assert.equal(shapeOf({ kind: "visitor" }), "me");
  assert.equal(shapeOf({ kind: "concierge" }), "bot");
  assert.equal(shapeOf({ kind: "draft" }), "draft");
  assert.equal(shapeOf({ kind: "wizard" }), "wizard");
  for (const kind of ["note", "script", undefined]) assert.equal(shapeOf({ kind }), "note");
  assert.ok(isRepo(REPO));
  for (const bad of ["", "acme", "evil.example.org/../x", "a/b/c"]) assert.ok(!isRepo(bad), bad);
});

test("a card links this project's form alone, and says to paste a body too long", () => {
  const card = { id: 3, title: "A title", body: "A body.", link: FORM, file: true };
  assert.deepEqual(cardOf(card, REPO), { id: "3", title: "A title", body: "A body.", form: FORM, paste: false, file: true });
  const short = cardOf({ ...card, link: "https://github.com/acme/web/issues/new?title=A" }, REPO);
  assert.equal(short.paste, true);
  for (const link of ["https://evil.example.org/", "javascript:alert(1)", "https://github.com/other/repo/issues/new?title=x", ""]) {
    const c = cardOf({ ...card, link }, REPO);
    assert.equal(c.form, null, link);
    assert.equal(c.paste, false, link);
  }
  assert.equal(cardOf(card, "").form, null);
  assert.equal(cardOf({ ...card, file: "true" }, REPO).file, false);
  assert.equal(copyText(cardOf(card, REPO)), "A title\n\nA body.");
});

test("the wizard's card links the wizard's pages and nothing else", () => {
  assert.equal(wizardLink({ link: "http://wizard.tehas/f/acme-web" }), "http://wizard.tehas/f/acme-web");
  assert.equal(wizardLink({ link: "https://wizard.example.org:8492/f/acme-web" }), "https://wizard.example.org:8492/f/acme-web");
  for (const link of [undefined, "javascript:alert(1)", "http://wizard.tehas/f/acme-web?x=1", "http://Wizard.tehas/f/acme-web", "http://user@wizard.tehas/f/acme-web"]) {
    assert.equal(wizardLink({ link }), null, String(link));
  }
});

test("a read of lines says whether to read on, and when to pause first", () => {
  const read = (v) => afterRead({ status: 200, v }, 3);
  assert.deepEqual(read({ lines: [{ seq: 1 }], thinking: false, state: "open" }), {
    is: "lines",
    lines: [{ seq: 1 }],
    thinking: false,
    readOnly: false,
    more: false,
    pause: false,
  });
  const hundred = Array.from({ length: 100 }, (_, i) => ({ seq: i + 1 }));
  assert.equal(read({ lines: hundred, thinking: false }).more, true, "a full page reads on");
  const empty = read({ lines: [], thinking: true });
  assert.ok(empty.more && empty.pause, "an empty answer while thinking pauses");
  assert.equal(read({ lines: [], thinking: false, state: "read-only" }).readOnly, true);
  assert.deepEqual(read({}), { is: "lines", lines: [], thinking: false, readOnly: false, more: false, pause: true });
});

test("a refusal, an ended chat and a lost connection each have their answer", () => {
  assert.deepEqual(afterRead({ status: 403, v: { refused: "closed", text: "x" } }, 0), { is: "refused", v: { refused: "closed", text: "x" } });
  for (const status of [401, 404]) assert.deepEqual(afterRead({ status, v: {} }, 0), { is: "ended" });
  assert.deepEqual(afterRead(null, 0), { is: "lost", tries: 1, say: LOST, free: false, again: RETRY_MS });
  assert.deepEqual(afterRead({ status: 500, v: {} }, RETRIES - 1), { is: "lost", tries: RETRIES, say: LOST, free: false, again: RETRY_MS });
  assert.deepEqual(afterRead({ status: 403, v: {} }, RETRIES), { is: "lost", tries: RETRIES + 1, say: LOST_LONG, free: true, again: SLOW_MS });
  assert.deepEqual(afterRead(null, RETRIES + 1), { is: "lost", tries: RETRIES + 2, say: null, free: false, again: SLOW_MS });
  assert.equal(afterRead(null, RETRIES + SLOW_RETRIES).again, null, "an hour of tries ends");
});

test("a closed page stays closed while a read says so or none comes", () => {
  assert.ok(stillClosed(null));
  assert.ok(stillClosed({ status: 502, v: {} }));
  assert.ok(stillClosed({ status: 403, v: { refused: "closed" } }));
  assert.ok(!stillClosed({ status: 403, v: { refused: "read-only" } }));
  assert.ok(!stillClosed({ status: 401, v: {} }));
  assert.ok(!stillClosed({ status: 200, v: {} }));
});

test("a filing names the issue it made, or nothing", () => {
  assert.equal(filedNumber({ status: 201, v: { url: "https://github.com/acme/web/issues/44" } }), "44");
  assert.equal(filedNumber({ status: 200, v: { url: "https://github.com/acme/web/issues/44" } }), null);
  assert.equal(filedNumber({ status: 201, v: { url: "https://github.com/acme/web/issues/044" } }), null);
  assert.equal(filedNumber(null), null);
  assert.deepEqual(bodyOf('{"a":1}'), { a: 1 });
  for (const t of ["", "x", "null", "7"]) assert.deepEqual(bodyOf(t), {});
});

test("a note is not said twice in a row, and a card is never the same note", () => {
  assert.equal(shownText({ note: "Trying again." }), "Trying again.");
  assert.equal(shownText({ line: { kind: "concierge", text: "hi" } }), "hi");
  assert.equal(shownText({ line: { kind: "note", text: 3 } }), "3");
  assert.equal(shownText({ line: { kind: "draft", text: "t" } }), null);
  assert.equal(shownText({ line: { kind: "wizard", text: "t" } }), null);
});
