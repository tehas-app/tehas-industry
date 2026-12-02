// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The built page's modules in Node, for driver-built.js. A page's modules
// often work on the globals a browser has (document, window, HTMLElement,
// customElements, fetch) and keep state per page in their modules. So each
// page sets the globals to its own jsdom window and imports the page's
// modules afresh (fresh.js), as a browser loads them once per page.

import { register } from "node:module";
import { pathToFileURL } from "node:url";

register("./fresh.js", import.meta.url);

const NAMES = ["window", "document", "HTMLElement", "Element", "Node", "customElements", "CustomEvent", "Event", "getComputedStyle",
  "MutationObserver", "ResizeObserver", "requestAnimationFrame", "cancelAnimationFrame"];
let pages = 0;

/** Node's own fetch, for the harness's calls. */
export const fetchHere = globalThis.fetch;

/**
 * The export `name` of a fresh copy of the page module at `file`, on window
 * `w`'s globals, with `fetch` as the page's.
 * @param {any} w @param {typeof fetch} fetch @param {string} file @param {string} name
 */
export async function pageFor(w, fetch, file, name) {
  for (const n of NAMES) Object.defineProperty(globalThis, n, { value: n === "window" ? w : w[n], configurable: true, writable: true });
  Object.defineProperty(globalThis, "fetch", { value: fetch, configurable: true, writable: true });
  const mod = await import(pathToFileURL(file).href + "?oracle-page=" + ++pages);
  if (!(name in mod)) throw new Error(file + " has no export " + name);
  return mod[name];
}

/** Closes a page's window; a part it was still loading defines nothing once it lands. @param {any} w */
export function shut(w) {
  w.customElements.define = () => {};
  w.close();
}

/** Stops the last page and shuts its window, before each boot.
 * @param {{ stop?(): void } | null} page @param {{ window: any } | null} dom */
export function tearDown(page, dom) {
  if (page && typeof page.stop === "function") page.stop();
  if (dom) shut(dom.window);
}
