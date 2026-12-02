// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The built driver: the product's built pages, served by its fixture at
// `server`. Each page is the server's own shell for the address, in jsdom
// with its scripts not run; the page's module is imported here in Node, as
// it is served, and started against that document with a fetch that
// resolves the page's paths against the server and says where a call comes
// from, as a browser would. Each page gets a fresh copy of the page's
// modules on its own window's globals (page.js).

import { JSDOM } from "jsdom";
import { typeInto, waits } from "./poll.js";
import { fetchHere, pageFor, tearDown } from "./page.js";
import { reporter, standIns } from "./harness.js";

/** @param {import("./types.js").Config} config @param {string} server */
export function driver(config, server) {
  const SERVER = server.replace(/\/$/, "");
  const built = /** @type {NonNullable<import("./types.js").Config["built"]>} */ (config.built);
  const BASE = built.base;

  /** A fresh fixture world, when the product's fixture has a reset. @param {string} [sample] */
  async function fresh(sample) {
    if (!built.reset) return;
    const reset = await fetchHere(SERVER + built.reset.path, { method: "POST", headers: { origin: SERVER }, body: built.reset.body(sample) });
    if (!reset.ok) throw new Error("the fixture would not reset: " + reset.status);
  }

  /** A page at a route ("/", "/notes") of a fresh fixture world. */
  async function load(route = "/") {
    await fresh();
    const { errors, vc, watch } = reporter();
    let dom = null, page = null;
    // What the page has asked and heard, for p.quiet: the calls still out,
    // and when the last call came back or a live stream last said something.
    let out = 0, heard = Date.now();
    const get = async (url, init = {}) => {
      // A live stream stays open for good, so it is never a call still out.
      const at = new URL(url, SERVER);
      const live = built.live(at.href, String((init.headers || {}).accept || ""));
      if (!live) out++;
      try {
        const r = await fetchHere(at, { ...init, headers: { ...(init.headers || {}), origin: SERVER } });
        if (!live || !r.body) {
          await r.clone().arrayBuffer().catch(() => {});
          return r;
        }
        const told = new TransformStream({ transform(chunk, c) { heard = Date.now(); c.enqueue(chunk); } });
        return new Response(r.body.pipeThrough(told), { status: r.status, statusText: r.statusText, headers: r.headers });
      } finally {
        if (!live) { out--; heard = Date.now(); }
      }
    };
    const boot = async (url) => {
      tearDown(page, dom);
      const html = await (await get(url)).text();
      dom = new JSDOM(html, {
        pretendToBeVisual: true,
        url,
        virtualConsole: vc,
        beforeParse(w) { standIns(w, config.standIns); },
      });
      const w = dom.window;
      watch(w);
      const Page = await pageFor(w, get, built.page.module, built.page.export);
      page = built.page.start(Page, { window: w, document: w.document, fetch: get });
    };
    await boot(SERVER + BASE + route);

    /** @type {any} */
    const p = {
      get w() { return dom.window; },
      get d() { return dom.window.document; },
      get heard() { return out ? Date.now() : heard; },
      errors,
      wait: (ms) => new Promise((r) => setTimeout(r, ms)),
      all: (sel) => [...p.d.querySelectorAll(sel)],
      byText: (sel, text) => p.all(sel).find((e) => e.textContent.includes(text)),
      type: (sel, text) => typeInto(p, sel, text),
      route() {
        const l = p.w.location, at = l.pathname.startsWith(BASE) ? l.pathname.slice(BASE.length) : l.pathname;
        return (at || "/") + l.search + l.hash;
      },
      async goto(r, sample) { if (sample) await fresh(sample); await boot(SERVER + BASE + r); await p.drawn(); },
      async reload() { await boot(p.w.location.href); await p.drawn(); },
      back() { p.w.history.back(); },
      forward() { p.w.history.forward(); },
      close() { tearDown(page, dom); },
    };
    Object.assign(p, waits(p, config.busy));
    Object.assign(p, config.methods(p, "built"));
    return p;
  }

  return { name: "built", load };
}
