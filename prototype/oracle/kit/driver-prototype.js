// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// The prototype driver: the product's prototype HTML in jsdom, its script run
// as a browser would. Each page starts at a route, which goes after "#",
// since the prototype is one static file served without a build.

import fs from "node:fs";
import { JSDOM } from "jsdom";
import { typeInto, waits } from "./poll.js";
import { reporter, standIns } from "./harness.js";

/** @param {import("./types.js").Config} config */
export function driver(config) {
  const PAGE = fs.readFileSync(config.prototype, "utf8");
  const BASE = config.prototypeBase;

  /**
   * One page, at a route ("/", "/notes"). A reload or a new route makes a
   * fresh document; `p.d` and `p.w` always name the one in view.
   */
  async function load(route = "/") {
    const { errors, vc } = reporter();
    let dom = null;
    const boot = (url) => {
      if (dom) dom.window.close();
      dom = new JSDOM(PAGE, {
        runScripts: "dangerously",
        pretendToBeVisual: true,
        url,
        virtualConsole: vc,
        beforeParse(w) { standIns(w, config.standIns); },
      });
    };
    boot(BASE + "#" + route);

    /** @type {any} */
    const p = {
      get w() { return dom.window; },
      get d() { return dom.window.document; },
      errors,
      wait: (ms) => new Promise((r) => setTimeout(r, ms)),
      all: (sel) => [...p.d.querySelectorAll(sel)],
      byText: (sel, text) => p.all(sel).find((e) => e.textContent.includes(text)),
      type: (sel, text) => typeInto(p, sel, text),
      // The route the address names now, in the built page's form.
      route() { const h = p.w.location.hash; return h.startsWith("#/") ? h.slice(1) : "/"; },
      goto(r, sample) {
        if (sample && !config.sample) throw new Error("goto with a sample needs `sample` in oracle.config.js");
        boot(BASE + (sample ? config.sample(sample) : "") + "#" + r);
        return p.drawn();
      },
      reload() { boot(p.w.location.href); return p.drawn(); },
      back() { p.w.history.back(); },
      forward() { p.w.history.forward(); },
      close() { dom.window.close(); },
    };
    Object.assign(p, waits(p, config.busy));
    Object.assign(p, config.methods(p, "prototype"));
    return p;
  }

  return { name: "prototype", load };
}
