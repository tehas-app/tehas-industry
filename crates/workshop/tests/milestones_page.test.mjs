// The milestones page script, checked in Node against a stand-in document
// and server, as kit_page.js checks the kit. The one question it holds: a
// failed answer always says why the page is empty, in the answer's own
// words. Run by tests/it/islands.rs, or with:
// node --test crates/workshop/tests/milestones_page.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

// A stand-in element: text, class, kids, and the few queries the page makes.
function node() {
  const n = {
    className: "",
    textContent: "",
    hidden: true, // the note starts hidden, as it does in milestones.html
    attrs: {},
    kids: [],
    toggled: [],
    heard: {},
    get children() {
      return this.kids;
    },
    setAttribute(k, v) {
      this.attrs[k] = v;
    },
    addEventListener(name, heard) {
      this.heard[name] = heard;
    },
    append(...k) {
      this.kids.push(...k);
    },
    replaceChildren(...k) {
      this.kids = [...k];
    },
    querySelector() {
      return node();
    },
  };
  n.classList = {
    toggle(name, on) {
      n.toggled.push(name + "=" + on);
    },
  };
  return n;
}

let cases = 0;

// Load the page fresh (its script runs on load), answer its one read with
// `answer`, and give back the note the page says its reasons in. `more` holds
// elements a case wants to read, by the query the page finds each with, and
// `pads` the bodies of the sections it wants, by their ids.
async function opened(answer, more = {}, pads = {}) {
  cases += 1;
  const note = node();
  const main = node();
  main.dataset = { factory: "acme-web", tickets: "", frame: "" };
  const parts = { "main.milestones": main, "#ms-target": node(), ...more };
  globalThis.document = {
    body: { dataset: { adapter: "Forge" } },
    querySelector: (sel) => parts[sel] ?? node(),
    getElementById: (id) => {
      const pad = pads[id];
      if (!pad) return id === "ms-note" ? note : node();
      return { querySelector: (sel) => (sel === ".pad" ? pad : node()) };
    },
    createElement: () => node(),
    createTextNode: (text) => ({ text }),
  };
  globalThis.fetch = async () => ({ json: async () => answer });
  globalThis.setInterval = () => 0;
  await import(new URL("../assets/milestones.js?case=" + cases, import.meta.url).href);
  // The load is async and unawaited by the script; let it settle.
  await new Promise((r) => setTimeout(r, 0));
  return note;
}

test("a refusal is said by its title (#2839)", async () => {
  const note = await opened({
    type: "urn:tehas:industry:sign-in",
    title: "sign in first",
    status: 401,
  });
  assert.equal(note.hidden, false, "the page says nothing");
  assert.equal(note.textContent, "sign in first");
  assert.deepEqual(note.toggled, ["bad=true"]);
});

test("a refusal with no title is said by its status", async () => {
  const note = await opened({ type: "urn:tehas:industry:not-found", status: 404 });
  assert.equal(note.textContent, "The server answered 404.");
});

test("the older error field is still said", async () => {
  const note = await opened({ error: "GitHub has not been read yet" });
  assert.equal(note.hidden, false, "the page says nothing");
  assert.equal(note.textContent, "GitHub has not been read yet");
});

// A good view with nothing in it, and the fields of `more` in place.
function view(more = {}) {
  return {
    repo: "acme/tehas",
    target: null,
    pending: null,
    latest: "2.1.0",
    hand: false,
    own_releases: false,
    buttons: {},
    patch_holds: [],
    current: null,
    next: null,
    later: [],
    backlog: null,
    epics: [],
    ...more,
  };
}

// Every element under `n`, in the order drawn.
function under(n) {
  return (n.kids || []).flatMap((k) => [k, ...under(k)]);
}

test("a good view still draws, and the note stays hidden", async () => {
  const note = await opened({ view: view() });
  assert.equal(note.hidden, true, "a good view said something");
});

test("milestones kept by hand are said to be on the adapter, by its label", async () => {
  const pad = node();
  await opened({ view: view({ hand: true }) }, { "#ms-later .pad": pad });
  const said = under(pad).map((n) => n.textContent);
  assert.ok(said.includes("A person keeps these milestones by hand, on Forge."), said.join("|"));
});

test("a drop asks first, and says where the milestone is closed by the label", async () => {
  const pad = node();
  const asked = [];
  globalThis.confirm = (text) => {
    asked.push(text);
    return false;
  };
  const empty = { number: 4, title: "2.3", open_issues: 0, closed_issues: 0, epics: [] };
  await opened({ view: view({ later: [empty] }) }, { "#ms-later .pad": pad });
  const drop = under(pad).find((n) => n.textContent === "Drop it");
  assert.ok(drop, "no button to drop an empty milestone");
  drop.heard.click();
  assert.deepEqual(asked, ["Drop 2.3? It is closed on Forge."]);
});

test("a release press names the version its button shows", async () => {
  const pads = { "ms-current": node(), "ms-next": node() };
  const slot = { title: "2.1", open_issues: 0, closed_issues: 1, epics: [] };
  await opened({
    view: view({
      buttons: { patch: "2.1.1", minor: "2.2.0" },
      current: { ...slot, number: 1 },
      next: { ...slot, number: 2, title: "2.2" },
    }),
  }, {}, pads);
  globalThis.document.querySelectorAll = () => [];
  globalThis.confirm = () => true;
  const sent = [];
  globalThis.fetch = async (_, ask) => {
    if (ask) sent.push(JSON.parse(ask.body));
    return { ok: true, json: async () => ({ said: "done", error: "stop" }) };
  };
  for (const pad of Object.values(pads)) {
    const btn = under(pad).find((n) => (n.textContent || "").startsWith("Release"));
    assert.ok(btn, "no button to release");
    btn.removeAttribute = () => {};
    btn.heard.click();
  }
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(sent, [
    { action: "patch", version: "2.1.1" },
    { action: "release", version: "2.2.0" },
  ]);
});
