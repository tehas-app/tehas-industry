// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// Waiting for what a check needs, rather than for a fixed time. The pages
// answer on their own clock: the prototype may stand in for a slow answer,
// the built pages' fixture answers after its own delays, and a slow machine
// stretches both. A fixed wait either races them or makes every run slow,
// so the oracle polls for the state it is about to read or press.

/** How long a state may take to show before the check reads it as it is. */
export const DEADLINE = 20000;
const EVERY = 20;
/** How long the page must have heard nothing new before a press. */
export const QUIET = 200;

/**
 * Calls `cond` until it gives something truthy, and resolves with that.
 * At the deadline it resolves with what `cond` gives then, so the check that
 * reads it fails as it would have, with nothing thrown. A `cond` that throws
 * counts as not yet.
 * @template T
 * @param {() => T} cond
 * @param {number} [ms]
 * @returns {Promise<T>}
 */
export async function until(cond, ms = DEADLINE) {
  const end = Date.now() + ms;
  for (;;) {
    let v;
    try { v = cond(); } catch (_) { v = undefined; }
    if (v || Date.now() >= end) return /** @type {T} */ (v);
    await new Promise((r) => setTimeout(r, EVERY));
  }
}

/**
 * As `until`, for a `cond` that answers in a promise: a call to a server or
 * to a browser. A `cond` that rejects counts as not yet.
 * @template T
 * @param {() => Promise<T>} cond
 * @param {number} [ms]
 * @returns {Promise<T>}
 */
export async function untilAsync(cond, ms = DEADLINE) {
  const end = Date.now() + ms;
  for (;;) {
    let v;
    try { v = await cond(); } catch (_) { v = undefined; }
    if (v || Date.now() >= end) return /** @type {T} */ (v);
    await new Promise((r) => setTimeout(r, EVERY));
  }
}

/**
 * The waits a page `p` gets from a driver, built on its `d`, `all` and
 * `byText`, and on `heard`, when the page last heard from its server (now,
 * while a call is out). The prototype has no server and no `heard`, so it
 * is always quiet. `busy` is the product's selector for "still loading",
 * beside `body[aria-busy="true"]`.
 * @param {any} p @param {string} [busy]
 */
export function waits(p, busy = "") {
  /** Once the page has no call out and has heard nothing new for a moment. */
  const quiet = () => until(() => Date.now() - (p.heard ?? 0) >= QUIET);
  const enabled = (sel, text) => p.all(sel).find((e) => e.textContent.includes(text) && !e.disabled);
  const loading = 'body[aria-busy="true"]' + (busy ? ", " + busy : "");
  return {
    until,
    quiet,
    /**
     * Presses the first enabled element matching `sel` whose text includes
     * `text`, once there is one and the page is quiet, and resolves with it.
     * A press acts on the page as it stands, so it waits until the page has
     * heard what the server said last.
     */
    async press(sel, text = "") {
      await until(() => enabled(sel, text));
      await quiet();
      const b = await until(() => enabled(sel, text));
      if (!b) throw new Error("nothing to press at " + sel + (text ? " with " + JSON.stringify(text) : ""));
      b.click();
      return b;
    },
    /** The first element matching `sel` whose text includes `text`, once there is one. */
    find: (sel, text = "") => until(() => p.byText(sel, text)),
    /** The first element matching `sel`, once there is one. */
    one: (sel) => until(() => p.d.querySelector(sel)),
    /** Once nothing on the page is drawn as loading. */
    drawn: () => until(() => !p.d.querySelector(loading)),
  };
}

/**
 * Types `text` into the field at `sel` of page `p`, as a person would: the
 * value, the caret at its end, then an input event.
 * @param {any} p @param {string} sel @param {string} text
 */
export function typeInto(p, sel, text) {
  const b = p.d.querySelector(sel);
  if (!b) throw new Error("nothing to type into at " + sel);
  b.value = text;
  if (typeof b.setSelectionRange === "function") b.setSelectionRange(text.length, text.length);
  b.dispatchEvent(new p.w.Event("input"));
}
