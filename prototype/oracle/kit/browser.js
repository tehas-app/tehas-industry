// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The built pages in a real browser: the fixture opened at each configured
// route at a phone's 390 px and at 1280 px, in headless Chromium through
// playwright-core. The scenarios run in jsdom; this catches what jsdom does
// not draw: console and page errors, failed requests and HTTP 400 or above,
// policy violations, a sideways page scroll, a reload that loses the view,
// and back and forward over the routes. A product adds its own checks in
// its config (`browser.checks`).
//
// Every step waits for the state it is about to read, never for a fixed
// time, as the scenarios do (poll.js). Each part runs on its own: one that
// throws, a Playwright timeout among them, fails by its name and the run
// goes on.
//
// The browser is ORACLE_BROWSER (a path) when it is set, else playwright's
// own Chromium if it is installed (npx playwright@1.49.1 install chromium).
// With ORACLE_BROWSER unset and no playwright-core, no Chromium, or one
// that will not start, the run says SKIPPED and exits 0. With
// ORACLE_BROWSER set, each of those fails. ORACLE_SHOTS names a folder for a screenshot of each view.
// ORACLE_BASE_URL names a fixture already serving; else the configured one
// is started. --config <file> as for run.js. Exits 1 on any failure.

import fs from "node:fs";
import path from "node:path";
import { ConfigError, checkKit, loadConfig, splitArgs } from "./config.js";

const refused = checkKit();
if (refused.length) {
  for (const r of refused) console.log("REFUSED " + r);
  process.exit(1);
}
let config;
try { config = await loadConfig(splitArgs(process.argv.slice(2)).config, { built: true, browser: true }); } catch (e) {
  if (!(e instanceof ConfigError)) throw e;
  console.log("oracle: " + e.message);
  process.exit(1);
}
const { DEADLINE, QUIET, untilAsync } = await import("./poll.js");
const { startFixture } = await import("./serve.js");
const built = config.built, conf = config.browser;

const skip = (why) => { console.log("SKIPPED the browser check: " + why); process.exit(0); };

/** @type {any} */
let chromium;
try { ({ chromium } = await import("playwright-core")); } catch (_) {
  if (process.env.ORACLE_BROWSER) { console.log("FAIL ORACLE_BROWSER is set, but the package playwright-core is not installed"); process.exit(1); }
  skip("playwright-core is not installed");
}
const exe = process.env.ORACLE_BROWSER || chromium.executablePath();
if (!exe || !fs.existsSync(exe)) {
  // A browser named on purpose must run; one merely looked for may be missing.
  if (process.env.ORACLE_BROWSER) { console.log("FAIL no browser at ORACLE_BROWSER " + exe); process.exit(1); }
  skip("no Chromium at " + (exe || "playwright's path") + "; set ORACLE_BROWSER or install one");
}
let browser;
try { browser = await chromium.launch({ executablePath: exe }); } catch (e) {
  const why = "the browser would not start: " + String(e.message).split("\n")[0];
  if (process.env.ORACLE_BROWSER) { console.log("FAIL " + why); process.exit(1); }
  skip(why);
}

const shots = process.env.ORACLE_SHOTS || "";
if (shots) fs.mkdirSync(shots, { recursive: true });
const server = (process.env.ORACLE_BASE_URL || await startFixture(config)).replace(/\/$/, "");
const base = server + built.base;
const fails = [];
const check = (what, ok) => { console.log((ok ? "ok   " : "FAIL ") + what); if (!ok) fails.push(what); };
/** What an error says, on one line. @param {any} e */
const said = (e) => (e && e.name ? e.name + ": " : "") + String(e && e.message || e).split("\n")[0];
// A step no one waited for that fails later fails the run by that, never
// ends it unseen.
process.on("unhandledRejection", (e) => check("a step not waited for threw (" + said(e) + ")", false));

/** Lets a Playwright wait that ran out of time pass, so the check after it fails as it would; anything else is thrown on. @param {any} e */
const timedOut = (e) => { if (!e || e.name !== "TimeoutError") throw e; };

/**
 * Calls `get` until `ok` says yes of what it gave, and resolves with that,
 * or with what it gave last at the deadline, so the check that reads it
 * fails as it would have. A `get` that throws, as an evaluate on a page
 * between two documents does, counts as not yet.
 * @template T
 * @param {() => Promise<T>} get @param {(v: T) => boolean} [ok] @param {number} [ms]
 * @returns {Promise<T>}
 */
async function till(get, ok = (v) => !!v, ms = DEADLINE) {
  /** @type {any} */
  let v;
  await untilAsync(async () => ok(v = await get()), ms);
  return v;
}

/** Once the browser has drawn two frames: what was just asked is on the screen. @param {any} p */
const frame = (p) => p.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))));

/**
 * Once no animation that ends is still running (a fold, a fade, a
 * transition), then two frames. Spinners run for ever and are not waited
 * for.
 * @param {any} p
 */
const still = (p) => p.evaluate(async () => {
  for (let i = 0; i < 20; i++) {
    const going = document.getAnimations().filter((a) => a.playState === "running" && Number.isFinite(Number(a.effect?.getComputedTiming().endTime)));
    if (!going.length) break;
    await Promise.all(going.map((a) => a.finished.catch(() => {})));
  }
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
});

/** The browser contexts the running part opened, closed when it ends. @type {any[]} */
const contexts = [];

/**
 * Runs one part of the check. One that throws, a Playwright timeout among
 * them, fails by its name, and the next part runs.
 * @param {string} name @param {() => Promise<void>} run
 */
async function part(name, run) {
  try { await run(); } catch (e) { check(`${name}: did not finish (${said(e)})`, false); }
  finally { for (const c of contexts.splice(0)) await c.close().catch(() => {}); }
}

/**
 * A fresh fixture world and a page that records what goes wrong, with
 * `settle`, which resolves once the page is drawn and has nothing out.
 * @param {{ width: number, height: number }} vp @param {{ touch?: boolean }} [o] touch: a phone's touch screen
 */
async function open(vp, o = {}) {
  if (built.reset) {
    const reset = await fetch(server + built.reset.path, { method: "POST", headers: { origin: server }, body: built.reset.body() });
    if (!reset.ok) throw new Error("the fixture would not reset: " + reset.status);
  }
  const ctx = await browser.newContext(o.touch ? { viewport: vp, hasTouch: true, isMobile: true, deviceScaleFactor: 2 } : { viewport: vp });
  contexts.push(ctx);
  const p = await ctx.newPage();
  /** @type {string[]} */
  const wrong = [];
  await p.addInitScript(() => {
    /** @type {any} */ (window).__csp = [];
    document.addEventListener("securitypolicyviolation", (e) => /** @type {any} */ (window).__csp.push(e.violatedDirective + " " + e.blockedURI));
  });
  p.on("console", (m) => { if (m.type() === "error") wrong.push("console: " + m.text()); });
  p.on("pageerror", (e) => wrong.push("error: " + e.message));
  p.on("requestfailed", (r) => { if (!/ERR_ABORTED/.test(r.failure()?.errorText || "")) wrong.push("failed: " + r.url()); });
  p.on("response", (r) => { if (r.status() >= 400) wrong.push("http " + r.status() + " " + r.url()); });
  // The calls still out, and when the last one ended. A live stream stays
  // open for good, so it is not one.
  const out = new Set();
  let ended = Date.now();
  const live = (/** @type {any} */ r) => built.live(r.url(), r.headers().accept || "");
  p.on("request", (r) => { if (!live(r)) out.add(r); });
  const done = (/** @type {any} */ r) => { if (out.delete(r)) ended = Date.now(); };
  p.on("requestfinished", done);
  p.on("requestfailed", done);
  /** Once the page has had no call out for a moment. */
  const quiet = () => untilAsync(async () => out.size === 0 && Date.now() - ended >= QUIET);
  /** Once the page is loaded and drawn: nothing shows as loading, its calls are answered and its animations have ended. */
  const settle = async () => {
    await p.waitForLoadState("load", { timeout: DEADLINE }).catch(timedOut);
    await till(() => p.evaluate((busy) => document.body.getAttribute("aria-busy") !== "true"
      && !document.querySelector('dialog[open][aria-busy="true"]' + (busy ? ", " + busy : "")), config.busy));
    await quiet();
    await still(p);
  };
  return { ctx, p, wrong, settle, quiet };
}

/** What the screen shows, to compare across a reload, by the product's own test. @param {any} p */
const shown = async (p) => JSON.stringify(await conf.shown(p));

/** Elements past the right edge that nothing clips. @param {any} p @param {number} w */
const past = (p, w) => p.evaluate((w) => {
  const out = [];
  if (document.documentElement.scrollWidth > w) out.push("the page is " + document.documentElement.scrollWidth + " px wide");
  for (const e of document.querySelectorAll("body *")) {
    const b = e.getBoundingClientRect();
    if (!b.width || !b.height || b.right <= w + 1) continue;
    let clipped = false;
    for (let a = e.parentElement; a && a !== document.body; a = a.parentElement) {
      if (getComputedStyle(a).overflowX !== "visible" && a.getBoundingClientRect().right <= w + 1) { clipped = true; break; }
    }
    if (!clipped) out.push(e.tagName.toLowerCase() + (e.id ? "#" + e.id : "") + " ends at " + Math.round(b.right));
  }
  return out.slice(0, 4);
}, w);

/** How many elements match `sel` now. @param {any} p @param {string} sel */
const count = (p, sel) => p.locator(sel).count();

const VIEWPORTS = [{ name: "phone", width: 390, height: 844 }, { name: "wide", width: 1280, height: 800 }];

for (const vp of VIEWPORTS) {
  for (const [name, route] of conf.routes) await part(`${vp.name}, ${name}`, async () => {
    const { p, wrong, settle } = await open(vp);
    await p.goto(base + route); await settle();
    if (shots) await p.screenshot({ path: path.join(shots, vp.name + "-" + name.replace(/\W+/g, "-") + ".png") });
    const csp = await p.evaluate(() => /** @type {any} */ (window).__csp);
    check(`${vp.name}, ${name}: no CSP violation ${csp.join("; ")}`, !csp.length);
    check(`${vp.name}, ${name}: no error or failed request ${wrong.join("; ")}`, !wrong.length);
    const over = await past(p, vp.width);
    check(`${vp.name}, ${name}: nothing past the right edge ${over.join("; ")}`, !over.length);
    const before = await shown(p), at = p.url();
    await p.reload(); await settle();
    check(`${vp.name}, ${name}: a reload keeps the view`, p.url() === at && (await shown(p)) === before);
  });

  // Back and forward over the routes, in the order the config lists them.
  if (conf.routes.length > 1) await part(`${vp.name}: back and forward`, async () => {
    const { p, settle } = await open(vp);
    const urls = [];
    const views = [];
    for (const [, route] of conf.routes) {
      await p.goto(base + route); await settle();
      urls.push(p.url()); views.push(await shown(p));
    }
    for (let i = urls.length - 2; i >= 0; i--) {
      await p.goBack();
      const there = async () => p.url() === urls[i] && (await shown(p)) === views[i];
      check(`${vp.name}: back returns to ${conf.routes[i][0]}`, await till(there));
    }
    for (let i = 1; i < urls.length; i++) {
      await p.goForward();
      const there = async () => p.url() === urls[i] && (await shown(p)) === views[i];
      check(`${vp.name}: forward returns to ${conf.routes[i][0]}`, await till(there));
    }
  });

  await part(`${vp.name}: the product's checks`, () => conf.checks({ vp, base, server, open, part, check, till, count, frame, still, shown, timedOut }));
}

await browser.close();
console.log(fails.length ? fails.length + " failed" : "all passed");
process.exit(fails.length ? 1 : 0);
