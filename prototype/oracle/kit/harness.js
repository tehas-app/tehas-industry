// Copyright 2026 Jani Tarvainen
// SPDX-License-Identifier: Apache-2.0

// What both drivers share to stand a page up in jsdom: the browser stand-ins
// jsdom lacks, and the one list that gathers jsdom's and the window's
// errors. A product adds its own stand-ins in its config (`standIns`).

import { VirtualConsole } from "jsdom";

/**
 * The stand-ins for what a browser has and jsdom has not, then the
 * product's own.
 * @param {any} w @param {(w: any) => void} [more]
 */
export const standIns = (w, more = () => {}) => {
  w.HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  w.HTMLDialogElement.prototype.close = function () { this.open = false; this.dispatchEvent(new w.Event("close")); };
  w.matchMedia = () => ({ matches: false, addEventListener() {} });
  w.Element.prototype.scrollIntoView = function () {};
  // No layout here, so nothing to observe.
  w.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
  w.Element.prototype.animate = function () { const a = { onfinish: null, cancel() {} }; setTimeout(() => a.onfinish && a.onfinish(), 10); return a; };
  more(w);
};

/**
 * The error report: `vc` for JSDOM, `watch` for the window's own errors,
 * and the one list both append to.
 * @returns {{ errors: string[], vc: VirtualConsole, watch: (w: any) => void }}
 */
export const reporter = () => {
  const errors = [];
  const vc = new VirtualConsole();
  vc.on("jsdomError", (e) => errors.push(e.message));
  return { errors, vc, watch: (w) => w.addEventListener("error", (e) => errors.push(e.message)) };
};
