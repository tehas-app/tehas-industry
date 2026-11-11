// The small helpers every page script uses, defined once. The workshop's
// pages, the ticket wizard and the concierge each serve this file and load
// it before their own script.
"use strict";

const Kit = (() => {
  // An element built with text only: what GitHub, a model or a person wrote
  // is never read as markup. `props` sets the class, the text, listeners
  // (`on: { click: fn }`) and attributes; a null, undefined or false prop or
  // kid is left out, and arrays of kids are flattened.
  /**
   * @template {keyof HTMLElementTagNameMap} K
   * @param {K} tag
   * @param {Record<string, any> | null} [props]
   * @param {...(Node | string | null | undefined | false | (Node | string | null | undefined | false)[])} kids
   * @returns {HTMLElementTagNameMap[K]}
   */
  function el(tag, props, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === null || v === undefined || v === false) continue;
      if (k === "class") e.className = v;
      else if (k === "text") e.textContent = v;
      else if (k === "on") for (const [ev, fn] of Object.entries(v)) e.addEventListener(ev, fn);
      else e.setAttribute(k, v === true ? "" : String(v));
    }
    for (const kid of kids.flat()) if (kid !== null && kid !== undefined && kid !== false) e.append(kid);
    return e;
  }

  // What may stand next to a #N. Anything else makes it part of something
  // bigger: a URL's fragment, another repository's issue, an entity.
  const BEFORE = /[\s(\[{"',;:]/u;
  const AFTER = /[\p{L}\p{N}_/#-]/u;

  // `text` as text nodes, with each #N of it the node `link(n, "#N")` makes.
  /**
   * @param {unknown} value
   * @param {(n: string, label: string) => Node} link
   * @returns {Node[]}
   */
  function linked(value, link) {
    const text = String(value);
    const out = [];
    let from = 0;
    for (const m of text.matchAll(/#([1-9]\d{0,8})/g)) {
      const end = m.index + m[0].length;
      const before = text[m.index - 1];
      if (before !== undefined && !BEFORE.test(before)) continue;
      if (AFTER.test([...text.slice(end, end + 2)][0] || "")) continue;
      out.push(document.createTextNode(text.slice(from, m.index)));
      out.push(link(m[1], m[0]));
      from = end;
    }
    out.push(document.createTextNode(text.slice(from)));
    return out;
  }

  // How long ago `at` was, at `now`, both in Unix seconds, as people say it:
  // just now, 5 min ago, 2 h ago, 3 d ago, 3 weeks ago, 4 months ago.
  /**
   * @param {number} at
   * @param {number} now
   * @returns {string}
   */
  function ago(at, now) {
    const m = Math.floor(Math.max(0, now - at) / 60);
    if (m < 1) return "just now";
    if (m < 60) return m + " min ago";
    if (m < 60 * 24) return Math.floor(m / 60) + " h ago";
    const days = Math.floor(m / 60 / 24);
    if (days < 14) return days + " d ago";
    if (days < 60) return Math.floor(days / 7) + " weeks ago";
    return Math.floor(days / 30) + " months ago";
  }

  return { el, linked, ago };
})();

if (typeof module !== "undefined" && module.exports) module.exports = { Kit };
