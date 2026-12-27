// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The boot glue for the built pages, for kit/driver-built.js. The workshop's
// own HTML arrives in jsdom with its scripts not run; this module runs the
// scripts that the page's own tags name, as a browser would. They are the ones
// it serves, each asked for at the address the page or another script
// gives (served-modules.js), never the files they were made from.
//
// The pages have no client-side router: a link is a link. So this glue
// gives the window what a browser gives it: a click on an anchor fetches
// that address and replaces the document, the way a page load would, and
// runs the scripts of it; the back and forward buttons draw the address in
// the history again when it is another document's, and leave an address the
// page itself wrote (the chat's tabs) to the page. What the scripts fetch goes
// through the driver's fetch, so the waits count the calls; a link to another
// site is taken by its path, which is where the fixture serves it.

import { AsyncLocalStorage } from "node:async_hooks";
import { register } from "node:module";

// This module is itself loaded afresh for every page (kit/page.js), so what
// lasts for the whole run is kept once, on the process's global object: the
// count of the page loads, the document that a piece of code belongs to, and
// Node's own clocks.
//
// A script is imported with the kit's page mark (kit/fresh.js), with the
// count as its value: the mark passes on to every module the script imports, so
// its elements, its stores and the islands it defines are made again on the
// window that is there, as a page load makes them.
const RUN = Symbol.for("tehas-industry.oracle.run");
if (!globalThis[RUN]) {
  register("./served-modules.js", import.meta.url);
  const { setInterval, setTimeout } = globalThis;
  globalThis[RUN] = { loads: 0, whose: new AsyncLocalStorage(), setInterval, setTimeout };
}
const run = globalThis[RUN];

// One document, from its load to when it is left. A browser ends all of its
// calls, its streams among them, and its clocks with it.
const load = () => ({ no: ++run.loads, left: new AbortController(), clocks: new Set() });
/** A promise of what a document that is left never hears. */
const never = () => new Promise(() => {});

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
  let page = load();

  // The fetch the islands use: the driver's, which resolves paths against
  // the fixture and counts the calls, ended when the document is left. A
  // link out to a factory's own site is fetched by its path: the fixture
  // serves the whole world on one address and names the site itself.
  const fetchPage = (url, init = {}) => {
    const mine = run.whose.getStore() || page;
    const left = mine.left.signal;
    if (left.aborted) return never();
    let at;
    try {
      at = new URL(url, w.location.href);
    } catch (_) {
      at = new URL(url, w.location.origin);
    }
    if (at.origin !== w.location.origin) at = new URL(at.pathname + (at.search || ""), w.location.origin);
    const i = { ...(init || {}) };
    i.signal = i.signal ? AbortSignal.any([i.signal, left]) : left;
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
      if (left.aborted) return never();
      throw e;
    });
  };

  w.fetch = fetchPage;
  globalThis.fetch = fetchPage;
  globalThis.location = w.location;
  globalThis.confirm = () => true;
  globalThis.alert = () => {};
  // The pages poll on their own clocks, which are the document's: they stop
  // when it is left, and none is set after. The oracle paces its own waits with
  // setTimeout on this same global, and to stop one of those would end the wait
  // in flight. So a clock is a document's by the async context it is set in:
  // its scripts run in its context, and so does what they go on to start (later
  // clocks, the answers of calls), while the oracle's waits run in the
  // scenario's. A handler that a script registered runs in the context of
  // whoever dispatches its event: a scenario's press or the driver's popstate. A
  // clock set there is no document's and is not stopped; it can only run late
  // against an old document, and never cuts a wait short.
  const clock = (set) => (f, ms, ...a) => {
    const mine = run.whose.getStore();
    if (mine?.left.signal.aborted) return undefined;
    const t = set(f, ms, ...a);
    mine?.clocks.add(t);
    return t;
  };
  globalThis.setInterval = clock(run.setInterval);
  globalThis.setTimeout = clock(run.setTimeout);
  // The same clocks on the window's side.
  w.setInterval = clock(w.setInterval.bind(w));
  w.setTimeout = clock(w.setTimeout.bind(w));

  const leave = () => {
    for (const t of page.clocks) {
      try {
        clearInterval(t);
        clearTimeout(t);
      } catch (_) {
        /* a clock of the other kind */
      }
    }
    page.clocks.clear();
    page.left.abort();
  };

  /** Runs the scripts of the document, one after another, as its tags name them,
   * for as long as it is there. */
  async function boot() {
    const { no, left } = page;
    if (!w.sessionStorage) w.sessionStorage = memoryStore();
    for (const tag of doc.querySelectorAll('script[type="module"][src]')) {
      if (left.signal.aborted) return;
      await import(new URL(tag.getAttribute("src"), w.location.origin).href + "?oracle-page=boot-" + no);
    }
  }

  // A boot that fails is a defect with a name, never a silence. The reason
  // stays on the window under __bootErrors for the oracle to read, and the
  // rejection still goes on, unawaited, to the kit, which fails the
  // scenario that started it (kit/run.js, its unhandledRejection).
  const booted = () =>
    run.whose.run(page, boot).catch((e) => {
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
      leave();
      page = load();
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
      leave();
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
