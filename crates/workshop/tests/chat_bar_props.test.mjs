// Property tests for the chat bar's model (R13): the tabs, the landing
// link and the dashboard link, over inputs fast-check draws. Run by
// crates/workshop/tests/it/islands.rs with the other model tests, or with:
//   node --test crates/workshop/tests/chat_bar_props.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

import { barView } from "../assets/industry-chat-bar.model.js";
import fc, { check } from "./fast_check.mjs";

// Factories as /api/factories names them: a name and whether one waits.
const factories = fc.array(
  fc.record({ name: fc.string(), waiting: fc.option(fc.boolean(), { nil: undefined }) }),
  { maxLength: 6 },
);
const maybeText = fc.oneof(fc.string(), fc.constant(""), fc.constant(null), fc.constant(undefined));
const uniqueFactories = fc
  .uniqueArray(fc.string(), { maxLength: 6 })
  .map((names) => names.map((name) => ({ name })));

test("the tabs follow the factories, and waiting is always a boolean", () => {
  check(
    fc.property(factories, maybeText, maybeText, maybeText, (list, current, domain, login) => {
      const m = barView(list, current, domain, login);
      assert.equal(m.tabs.length, list.length);
      for (let i = 0; i < list.length; i++) {
        assert.equal(m.tabs[i].name, list[i].name, "tabs keep the factories' order");
        assert.equal(m.tabs[i].on, list[i].name === current);
        assert.equal(typeof m.tabs[i].waiting, "boolean");
        assert.equal(m.tabs[i].waiting, Boolean(list[i].waiting));
      }
      assert.equal(m.login, login || null);
    }),
    500,
  );
});

test("with unique names exactly one tab is on when the open one is among them", () => {
  check(
    fc.property(uniqueFactories, maybeText, (list, current) => {
      const m = barView(list, current, "example.org", "ann");
      const on = m.tabs.filter((t) => t.on);
      const among = list.some((f) => f.name === current);
      assert.equal(on.length, among ? 1 : 0, "one tab is on exactly when the open factory is among them");
      if (among) assert.equal(on[0].name, current);
    }),
    500,
  );
});

test("the landing link is null exactly when there is no domain", () => {
  check(
    fc.property(factories, maybeText, maybeText, (list, current, domain) => {
      const m = barView(list, current, domain, "ann");
      assert.equal(m.landing === null, !domain);
      if (domain) assert.equal(m.landing, "//industry." + domain + "/");
    }),
    500,
  );
});

test("the dashboard link is null exactly when domain or current is missing", () => {
  check(
    fc.property(factories, maybeText, maybeText, (list, current, domain) => {
      const m = barView(list, current, domain, "ann");
      assert.equal(m.dashboard.href === null, !domain || !current);
      if (domain && current) {
        assert.equal(m.dashboard.href, "//" + current + "." + domain + "/");
        assert.equal(m.dashboard.text, current + " dashboard ↗");
      } else {
        assert.deepEqual(m.dashboard, { href: null, text: "" });
      }
    }),
    500,
  );
});
