// Markdown as a GitHub comment writes it, built as elements and text nodes,
// never as HTML, so markup in the text is shown as text. Links go to http and
// https only. The chat page draws replies with it and the ticket page its
// logbook; `plain` lets a page turn plain text into nodes of its own, such as
// a #N linked to that ticket's page.
"use strict";

const Markdown = (() => {
  let plain = (text) => [text];

  function el(tag, props, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === null || v === undefined || v === false) continue;
      if (k === "class") e.className = v;
      else if (k === "text") e.textContent = v;
      else e.setAttribute(k, v === true ? "" : String(v));
    }
    for (const kid of kids) if (kid !== null && kid !== undefined) e.append(kid);
    return e;
  }

  const INLINE = new RegExp(
    [
      "`([^`]+)`",
      "\\*\\*(.+?)\\*\\*",
      "(?<![A-Za-z0-9])__(.+?)__(?![A-Za-z0-9])",
      "~~(.+?)~~",
      "\\[([^\\]]+)\\]\\((https?://[^\\s)]+)\\)",
      "(https?://[^\\s<>]*[^\\s<>.,;:!?)\\]'\"])",
      "\\*([^*\\s](?:[^*]*[^*\\s])?)\\*",
      "(?<![A-Za-z0-9])_([^_\\s](?:[^_]*[^_\\s])?)_(?![A-Za-z0-9])",
    ].join("|"),
    "g",
  );

  function link(href, kids) {
    return el("a", { href, target: "_blank", rel: "noopener noreferrer" }, ...kids);
  }

  function inline(text) {
    const out = [];
    let at = 0;
    for (const m of String(text).matchAll(INLINE)) {
      if (m.index > at) out.push(...plain(text.slice(at, m.index)));
      at = m.index + m[0].length;
      if (m[1] !== undefined) out.push(el("code", { text: m[1] }));
      else if (m[2] !== undefined || m[3] !== undefined) out.push(el("strong", {}, ...inline(m[2] ?? m[3])));
      else if (m[4] !== undefined) out.push(el("del", {}, ...inline(m[4])));
      else if (m[5] !== undefined) out.push(link(m[6], inline(m[5])));
      else if (m[7] !== undefined) out.push(link(m[7], [m[7]]));
      else out.push(el("em", {}, ...inline(m[8] ?? m[9])));
    }
    if (at < text.length) out.push(...plain(text.slice(at)));
    return out;
  }

  // Lines of a paragraph keep their breaks, as a GitHub comment does.
  function withBreaks(lines) {
    const out = [];
    lines.forEach((l, i) => {
      if (i) out.push(el("br"));
      out.push(...inline(l));
    });
    return out;
  }

  const FENCE = /^ {0,3}(```|~~~)/;
  const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
  const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
  const QUOTE = /^ {0,3}> ?/;
  const ITEM = /^(\s*)([-*+]|[0-9]{1,9}[.)])\s+(.*)$/;
  const ROW = /^\s*\|.*\|\s*$/;
  const DIVIDER = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

  function cells(row) {
    return row.trim().replace(/^\|/, "").replace(/\|$/, "").split("|").map((c) => c.trim());
  }

  function startsBlock(line) {
    return FENCE.test(line) || HEADING.test(line) || RULE.test(line) || QUOTE.test(line) || ITEM.test(line);
  }

  // A list from `lines[i]` on, its items nested by indent. Returns the
  // element and the index of the first line after it.
  function list(lines, i) {
    const first = ITEM.exec(lines[i]);
    const indent = first[1].length;
    const ordered = /[0-9]/.test(first[2]);
    const node = el(ordered ? "ol" : "ul", { start: ordered && parseInt(first[2], 10) !== 1 ? parseInt(first[2], 10) : null });
    let item = null;
    let text = [];
    const close = () => {
      if (item && text.length) item.append(...withBreaks(text));
      text = [];
    };
    while (i < lines.length) {
      const line = lines[i];
      if (!line.trim()) {
        const next = lines[i + 1];
        if (next !== undefined && ITEM.test(next) && ITEM.exec(next)[1].length >= indent) {
          i += 1;
          continue;
        }
        break;
      }
      const m = ITEM.exec(line);
      if (m && m[1].length > indent && item) {
        close();
        const [sub, after] = list(lines, i);
        item.append(sub);
        i = after;
        continue;
      }
      if (m && m[1].length === indent && /[0-9]/.test(m[2]) === ordered) {
        close();
        item = el("li");
        node.append(item);
        text = [m[3]];
        i += 1;
        continue;
      }
      // Any other line goes on with the item, as in Markdown.
      if (m || startsBlock(line)) break;
      text.push(line.trim());
      i += 1;
    }
    close();
    return [node, i];
  }

  function markdown(text) {
    const out = document.createDocumentFragment();
    const lines = String(text).replace(/\r\n?/g, "\n").split("\n");
    let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (!line.trim()) {
        i += 1;
        continue;
      }
      const fence = FENCE.exec(line);
      if (fence) {
        const body = [];
        i += 1;
        while (i < lines.length && !lines[i].trim().startsWith(fence[1])) body.push(lines[i++]);
        i += 1;
        out.append(el("pre", {}, el("code", { text: body.join("\n") })));
        continue;
      }
      const h = HEADING.exec(line);
      if (h) {
        out.append(el(h[1].length <= 2 ? "h3" : "h4", {}, ...inline(h[2])));
        i += 1;
        continue;
      }
      if (RULE.test(line)) {
        out.append(el("hr"));
        i += 1;
        continue;
      }
      if (QUOTE.test(line)) {
        const body = [];
        while (i < lines.length && QUOTE.test(lines[i])) body.push(lines[i++].replace(QUOTE, ""));
        out.append(el("blockquote", {}, markdown(body.join("\n"))));
        continue;
      }
      if (ITEM.test(line)) {
        const [node, after] = list(lines, i);
        out.append(node);
        i = after;
        continue;
      }
      if (ROW.test(line) && i + 1 < lines.length && DIVIDER.test(lines[i + 1])) {
        const head = cells(line);
        const rows = [];
        i += 2;
        while (i < lines.length && ROW.test(lines[i])) rows.push(cells(lines[i++]));
        const table = el(
          "table",
          {},
          el("thead", {}, el("tr", {}, ...head.map((c) => el("th", {}, ...inline(c))))),
          el("tbody", {}, ...rows.map((r) => el("tr", {}, ...head.map((_, j) => el("td", {}, ...inline(r[j] || "")))))),
        );
        out.append(el("div", { class: "table" }, table));
        continue;
      }
      const para = [];
      while (i < lines.length && lines[i].trim() && (para.length === 0 || !startsBlock(lines[i]))) para.push(lines[i++]);
      out.append(el("p", {}, ...withBreaks(para)));
    }
    return out;
  }

  // `text` as a fragment of elements. `opts.plain`, when given, makes the
  // nodes of each run of plain text.
  function render(text, opts) {
    const before = plain;
    plain = (opts && opts.plain) || ((t) => [t]);
    try {
      return markdown(text);
    } finally {
      plain = before;
    }
  }

  return { render };
})();

if (typeof module !== "undefined") module.exports = { Markdown };
