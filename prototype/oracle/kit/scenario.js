// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// How a product's scenarios.js declares its scenarios. Each scenario acts as
// a person would and checks what the page shows, only through `p`, the page
// a driver gives (types.js, Page). It waits for the state it is about to
// press or read, never for a fixed time.
//
//   scenario(name, fn)          runs on the prototype and on the built pages
//   designed(name, reason, fn)  a design shown in the prototype only: it runs
//                               there, and the built run lists it with its
//                               reason, never silently. A reason is required.
//
// Where the two targets disagree, the prototype is the reference unless the
// product's decision records change it first.

/** @type {import("./types.js").Scenario[]} */
export const scenarios = [];

/** @param {string} name @param {import("./types.js").Scenario["run"]} run */
export const scenario = (name, run) => { scenarios.push({ name, run, designed: false, reason: "" }); };

/** @param {string} name @param {string} reason @param {import("./types.js").Scenario["run"]} run */
export const designed = (name, reason, run) => {
  scenarios.push({ name, run, designed: true, reason: typeof reason === "string" ? reason.trim() : "" });
};

/**
 * Goes back or forward with `go` and resolves once the page has had the
 * history's word of it, and is quiet: for a check of what that step did not
 * do, which has no state of its own to wait for.
 * @param {any} p @param {() => void} go
 */
export async function traverse(p, go) {
  const w = p.w;
  let heard = false;
  w.addEventListener("popstate", () => { heard = true; }, { once: true });
  go();
  await p.until(() => heard);
  await new Promise((r) => setTimeout(r, 0));
  await p.quiet();
}
