// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The boot glue for the built pages, for kit/driver-built.js. The server's
// own HTML arrives in jsdom with its scripts not run; this module boots
// the workshop's served scripts against it, as the page's own script tags
// would in a browser: the chat's islands on #app[data-start], the ticket
// on #ticket[data-factory], the milestones' loader on main.milestones, the
// landing's panels on #usage. The scripts are the very files the build
// serves, never copies: they are the Interface's (tehas-app/tehas-interface),
// and the fixture says where the crate it was built with keeps them on disk.
//
// The pages have no client-side router: a link is a link. So this glue
// gives the window what a browser gives it: a click on an anchor fetches
// that address and replaces the document, the way a page load would, and
// re-boots the islands on it; the back and forward buttons re-render the
// address in the history when it is another document's, and leave an
// address the page itself wrote (the chat's tabs) to the page. What the islands fetch goes through the
// driver's fetch, so the waits count the calls; a cross-site link
// (a factory's own origin in a queue row) is taken by its path, which is
// where the fixture serves it.

import { AsyncLocalStorage } from "node:async_hooks";
import { realpathSync } from "node:fs";
import { register } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";

// Where the pages' scripts are, as a file URL that ends in "/": asked of the
// fixture once in a run, and kept on the process's global object for the
// reason the boot count below is. The Interface's repository lies outside
// this one, so the kit's hook (kit/fresh.js) does not mark what its modules
// import; fresh-pages.js does, for that repository's root. Node names a
// module by its real path, so the root is the real one too.
const SCRIPTS = Symbol.for("tehas-industry.oracle.scripts");
const scripts = (ask, origin) => (globalThis[SCRIPTS] ||= (async () => {
  const r = await ask(origin + "/__oracle/scripts");
  if (!r.ok) throw new Error("the fixture does not say where the pages' scripts are: " + r.status);
  const { dir } = await r.json();
  const href = pathToFileURL(realpathSync(dir) + path.sep).href;
  register("./fresh-pages.js", import.meta.url, { data: { root: new URL("../../../", href).href } });
  return href;
})());

// The boot epochs count across the whole run, never per page. The module
// registry lives as long as the run, while this module is itself loaded
// afresh for every page (kit/page.js), so a counter kept here would restart
// with each page and hand a later page the first page's already-run island,
// which draws nothing a second time. The count is kept on the process's
// global object instead, and every page and every re-render takes its own.
//
// An island is imported under the kit's page mark (kit/fresh.js), with the
// boot's number as its value: the mark passes on to every module of the
// repository the island imports, so its elements, its stores and the
// islands it defines are made again on the window that is there, as a page
// load makes them.
const EPOCH = Symbol.for("tehas-industry.oracle.boot-epoch");
const nextBoot = () => (globalThis[EPOCH] = (globalThis[EPOCH] || 0) + 1);
const freshly = (dir, name, bootNo) => dir + name + "?oracle-page=boot-" + bootNo;

/**
 * Start the islands of the served document, and keep the page moving:
 * clicks on links load their address, back and forward redraw the one in
 * the history. Returns a member the driver calls when it closes the page.
 * @param {{ window: any, document: any, fetch: typeof fetch }} o
 */
export function start(o) {
  const w = o.window;
  const doc = o.document;
  const baseFetch = o.fetch;
  const ctrl = new AbortController();
  const timers = new Set();

  // The fetch the islands use: the driver's, which resolves paths against
  // the fixture and counts the calls, plus this page's abort on close. A
  // link out to a factory's own site is fetched by its path: the fixture
  // serves the whole world on one address and names the site itself.
  const fetchPage = (url, init = {}) => {
    let at;
    try {
      at = new URL(url, w.location.href);
    } catch (_) {
      at = new URL(url, w.location.origin);
    }
    if (at.origin !== w.location.origin) at = new URL(at.pathname + (at.search || ""), w.location.origin);
    const i = { ...(init || {}) };
    if (!i.signal) i.signal = ctrl.signal;
    // Sign-in is a chain of redirects whose last hops carry the session:
    // the walk goes hop by hop, each one through the fixture, which keeps
    // the cookies it sees as the world's jar (the fixture's book). Each
    // ask is made with `redirect: "manual"`, so the hop comes back here and
    // a Location on another site is taken by its path, as above; fetch's
    // own follow would ask that site itself.
    const walk = async (href, opts) => {
      let r = await baseFetch(href, { ...opts, redirect: "manual" });
      for (let hop = 0; hop < 8; hop++) {
        if (r.status < 300 || r.status >= 400) break;
        const loc = r.headers.get("location");
        if (!loc) break;
        let next;
        try {
          next = new URL(loc, href);
        } catch (_) {
          break;
        }
        if (next.origin !== w.location.origin) {
          next = new URL(next.pathname + (next.search || ""), w.location.origin);
        }
        r = await baseFetch(next.href, { method: "GET", signal: opts.signal, redirect: "manual" });
      }
      return r;
    };
    return walk(at.href, i).catch((e) => {
      // The page ended: the calls still out simply never come back. The
      // islands then draw nothing further, and nothing throws behind us.
      if (ctrl.signal.aborted) return new Promise(() => {});
      throw e;
    });
  };

  w.fetch = fetchPage;
  globalThis.fetch = fetchPage;
  globalThis.location = w.location;
  globalThis.confirm = () => true;
  globalThis.alert = () => {};
  // The landing and the milestones poll on their own clocks; the page
  // keeps the handles its islands create, so it can stop them when the
  // driver closes it or a render loads another page. Only those: the
  // oracle paces its own waits with setTimeout on this same global, and a
  // stopPage that cleared one of those timers would end the wait that was
  // in flight. So a clock is the page's by the async context it is set in:
  // an island's boot runs in this page's context, and so does what its
  // boot's own async chain goes on to start (its later clocks, its
  // fetches' answers), while the oracle's waits run in the scenario's,
  // even during a boot. A handler an island registered runs in the
  // context of whoever dispatches its event: a scenario's press or the
  // driver's popstate. A clock set there, or in what that handler awaits,
  // is not tracked and is not stopped with the page; it can only run late
  // against an old window, and never cuts a wait short.
  const real = { setInterval: globalThis.setInterval, setTimeout: globalThis.setTimeout };
  const island = new AsyncLocalStorage();
  const track = (set) => (f, ms, ...a) => {
    const t = set(f, ms, ...a);
    if (island.getStore() === island) timers.add(t);
    return t;
  };
  globalThis.setInterval = track(real.setInterval);
  globalThis.setTimeout = track(real.setTimeout);
  // The same clocks on the window's side: an island reading them off the
  // window gets the handles tracked too.
  w.setInterval = track(w.setInterval.bind(w));
  w.setTimeout = track(w.setTimeout.bind(w));

  const has = (sel) => !!doc.querySelector(sel);
  let loaded = new Set();
  let bootNo = nextBoot();
  // A render is a page load: the old page's clocks stop, its loaded marks
  // clear, and the scripts run again on the new document, past a name the
  // import cache has never seen.
  const stopPage = () => {
    for (const t of timers) {
      try {
        clearInterval(t);
        clearTimeout(t);
      } catch (_) {
        /* a clock of the other kind */
      }
    }
    timers.clear();
    loaded = new Set();
    bootNo = nextBoot();
  };
  const once = async (name) => {
    if (loaded.has(name)) return;
    loaded.add(name);
    const no = bootNo;
    const dir = await scripts(baseFetch, w.location.origin);
    await import(freshly(dir, name, no));
  };

  /** Boot the islands the served document asks for, as its script tags would. */
  async function boot() {
    const app = doc.querySelector("#app");
    if (app && app.hasAttribute("data-start") && !loaded.has("chat.js")) {
      // chat.js boots itself on this mark, reading `fetch`, storage, the
      // location and the clocks from the window: hand it those first.
      w.sessionStorage || (w.sessionStorage = memoryStore());
      await once("chat.js");
    }
    if (has("#ticket[data-factory]")) await once("ticket.js");
    if (has("main.milestones")) await once("milestones.js");
    else if (has("#usage")) await once("landing.js");
  }

  // A boot that fails is a defect with a name, never a silence. The reason
  // stays on the window under __bootErrors for the oracle to read, and the
  // rejection still goes on, unawaited, to the kit, which fails the
  // scenario that started it (kit/run.js, its unhandledRejection).
  const booted = () =>
    island.run(island, boot).catch((e) => {
      const why = String((e && (e.stack || e.message)) || e);
      (w.__bootErrors = w.__bootErrors || []).push(why);
      throw e;
    });

  // The history as a browser keeps it: every entry belongs to the document
  // that made it. Going back or forward between entries of one document
  // loads nothing (the page's own popstate handler redraws, as the chat's
  // tabs do); only an entry of another document is a page load. So each
  // entry is marked with its document's number, kept beside the page's own
  // state and taken off again before the page reads it.
  const MARK = "__oracleDocument";
  let documentNo = 0;
  let documents = 0;
  const realPush = w.history.pushState.bind(w.history);
  const realReplace = w.history.replaceState.bind(w.history);
  const marked = (state, no) => ({ [MARK]: no, state: state === undefined ? null : state });
  const unmarked = (s) => (s && typeof s === "object" && MARK in s ? s.state : s);
  const documentOf = (s) => (s && typeof s === "object" && MARK in s ? s[MARK] : 0);
  w.history.pushState = (state, title, url) => realPush(marked(state, documentNo), title, url);
  w.history.replaceState = (state, title, url) => realReplace(marked(state, documentNo), title, url);
  const stateGetter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(w.history), "state");
  if (stateGetter && stateGetter.get) {
    Object.defineProperty(w.history, "state", { configurable: true, get: () => unmarked(stateGetter.get.call(w.history)) });
  }
  // The entry the first document was loaded on is that document's own.
  realReplace(marked(unmarked(w.history.state), documentNo), "");

  /** A document, whole, from the server's answer for `url`, as document `no`. */
  async function render(url, push, no) {
    try {
      const r = await fetchPage(url.href);
      const html = await r.text();
      const fresh = new w.DOMParser().parseFromString(html, "text/html");
      const old = doc.documentElement;
      stopPage();
      doc.replaceChild(fresh.documentElement, old);
      documentNo = no;
      // The address that goes into the history is the fixture's own:
      // a link's site names its factory, and one origin here stands
      // for every site the fixture serves.
      if (push) {
        const at = url.pathname + (url.search || "");
        try {
          realPush(marked(null, no), "", at);
        } catch (_) {
          // A history the page cannot write changes nothing else.
        }
      }
    } catch (e) {
      w.__renderErrors = (w.__renderErrors || []).concat([String(e && e.stack || e)]);
      return;
    }
    // Past the page's load: an island that fails to boot here fails the
    // scenario as the first boot's does, not into the render's own record.
    await booted();
  }

  doc.addEventListener("click", (e) => {
    const a = e.target && e.target.closest ? e.target.closest("a[href]") : null;
    if (!a) return;
    const href = a.getAttribute("href");
    if (!href || href.startsWith("#") || href.startsWith("javascript:")) return;
    let at;
    try {
      at = new URL(href, w.location.href);
    } catch (_) {
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    void render(at, true, ++documents);
  });
  // Registered before any island boots, so it runs first: the page's own
  // handlers read the state the page wrote, and only a step onto another
  // document's entry loads that document again. The event still reaches
  // every listener, as a browser's does.
  w.addEventListener("popstate", (e) => {
    const target = documentOf(e.state);
    try {
      Object.defineProperty(e, "state", { configurable: true, value: unmarked(e.state) });
    } catch (_) {
      // An event whose state cannot be shadowed still loads the right page.
    }
    if (target === documentNo) return;
    void render(new URL(w.location.href), false, target);
  });

  const started = booted();
  return {
    ready: started,
    stop() {
      stopPage();
      ctrl.abort();
    },
  };
}

/** A stand-in for storage jsdom's window lacks: nothing here needs more. */
function memoryStore() {
  const m = new Map();
  return {
    getItem: (k) => (m.has(k) ? m.get(k) : null),
    setItem: (k, v) => m.set(k, String(v)),
    removeItem: (k) => m.delete(k),
  };
}
