// The shared page helpers (assets/kit.js), checked outside a browser with a
// stand-in document that is just enough for them. Run by tests/it/kit.rs, or
// with: node crates/workshop/tests/kit_page.js
"use strict";

const path = require("path");

// A stand-in element: its tag, class, text, attributes, listeners and kids.
global.document = {
  createElement: (tag) => ({
    tag,
    className: "",
    textContent: "",
    attrs: {},
    on: {},
    kids: [],
    setAttribute(k, v) {
      this.attrs[k] = v;
    },
    addEventListener(ev, fn) {
      this.on[ev] = fn;
    },
    append(...k) {
      this.kids.push(...k);
    },
  }),
  createTextNode: (text) => ({ text }),
};

const { Kit } = require(path.join(__dirname, "..", "assets", "kit.js"));

let failed = 0;
function eq(what, got, want) {
  const a = JSON.stringify(got);
  const b = JSON.stringify(want);
  if (a !== b) {
    failed += 1;
    console.log(`FAIL ${what}\n  got  ${a}\n  want ${b}`);
  }
}

// el: class, text, attributes and listeners; empty props and kids left out.
const press = () => {};
const b = Kit.el("button", { class: "btn", text: "Go", type: "button", hidden: true, title: null, on: { click: press } });
eq("el class", b.className, "btn");
eq("el text", b.textContent, "Go");
eq("el attributes", b.attrs, { type: "button", hidden: "" });
eq("el listener", b.on.click === press, true);
const list = Kit.el("ul", null, [Kit.el("li"), null], false, undefined, "x");
eq("el kids", list.kids.map((k) => k.tag || k), ["li", "x"]);
eq("el markup is text", Kit.el("p", { text: "<b>hi</b>" }).textContent, "<b>hi</b>");

// linked: a #N alone is a link; part of something bigger it is not.
const link = (n, label) => ({ n, label });
eq("linked", Kit.linked("see #12, and (#3).", link), [
  { text: "see " },
  { n: "12", label: "#12" },
  { text: ", and (" },
  { n: "3", label: "#3" },
  { text: ")." },
]);
for (const text of ["a/b#12", "x#12", "#12a", "#12/3", "#0", "&#12;", "page#12-x"]) {
  eq("not linked " + text, Kit.linked(text, link), [{ text }]);
}
eq("linked at the start", Kit.linked("#7", link), [{ text: "" }, { n: "7", label: "#7" }, { text: "" }]);

// ago: as people say it, never in the future.
const now = 1_000_000_000;
const MIN = 60;
const DAY = 86400;
for (const [at, want] of [
  [now + 30, "just now"],
  [now - 59, "just now"],
  [now - 5 * MIN, "5 min ago"],
  [now - 2 * 60 * MIN, "2 h ago"],
  [now - 3 * DAY, "3 d ago"],
  [now - 15 * DAY, "2 weeks ago"],
  [now - 90 * DAY, "3 months ago"],
]) {
  eq("ago " + (now - at), Kit.ago(at, now), want);
}

if (failed) {
  console.log(`${failed} failed`);
  process.exit(1);
}
console.log("ok  the shared page helpers");
