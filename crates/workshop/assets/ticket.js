// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right. Everything shown comes from the
// server's JSON for this ticket, over one event stream; a press is sent and
// then drawn from the server's answer, never from a guess. The server checks
// every press again, so a greyed button is a courtesy, not the rule.
//
// Text from GitHub or a person is set with textContent only, so a title or a
// comment that holds markup is shown as that text.
//
// In the ticket wizard's frame (`data-frame="1"`) the page holds no cookie
// sign-in. The wizard's page that frames it posts it the frame's session,
// from the one origin `data-parent` names; the page keeps it in memory,
// sends it as a header, and follows the ticket with a `fetch` stream, since
// EventSource sends no header.
//
// The page names its API (`data-api`) and where a ticket of the same factory
// is (`data-tickets`, a number follows), so one script serves the chat site
// and the factory's own site, where both live under `/host/`.
"use strict";

const Ticket = (() => {
  // An issue named in text, made a link to its own ticket page.
  const ISSUE = /#([1-9][0-9]{0,8})\b/g;
  const GITHUB = /^https:\/\/github\.com\/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+\/(issues|pull)\/[0-9]+(#[A-Za-z0-9_-]+)?$/;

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

  // `text` with each #N a link to that ticket's page of this factory, at
  // `tickets` followed by the number.
  function linked(text, tickets) {
    const out = [];
    let last = 0;
    for (const m of String(text).matchAll(ISSUE)) {
      out.push(document.createTextNode(text.slice(last, m.index)));
      out.push(el("a", { href: tickets + m[1], text: m[0] }));
      last = m.index + m[0].length;
    }
    out.push(document.createTextNode(String(text).slice(last)));
    return out;
  }

  function when(at) {
    if (typeof at !== "number") return "";
    const d = new Date(at * 1000);
    const today = new Date();
    const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    if (d.toDateString() === today.toDateString()) return time;
    return d.toLocaleDateString([], { day: "numeric", month: "short" }) + " " + time;
  }

  // ---- the progress line ----
  //
  // The stages and the box come whole from the server (spec
  // 2026-11-05-ticket-state.md, "The progress line"); the page only draws
  // them, and says each time against its own clock, so "this step 18 min"
  // keeps counting between answers.
  const STAGE_KEYS = ["proto", "line", "plan", "prod", "review", "ship"];
  const MARKS = ["todo", "done", "now", "stop", "wait", "skip", "end"];
  const TONES = STAGE_KEYS.concat(["stop", "idle"]);
  const LINK = /^https?:\/\/[^\s"'<>]+$/;

  // A length of time, in words: 18 min, 2 h 26 min, 3 d 4 h.
  function took(seconds) {
    const m = Math.floor(Math.max(0, seconds) / 60);
    if (m < 1) return "under a minute";
    if (m < 60) return m + " min";
    const h = Math.floor(m / 60);
    if (h < 24) return h + " h" + (m % 60 ? " " + (m % 60) + " min" : "");
    const d = Math.floor(h / 24);
    return d + " d" + (h % 24 ? " " + (h % 24) + " h" : "");
  }

  // How long ago, roughly: 5 min ago, 2 h ago, 3 d ago.
  function ago(at, now) {
    const m = Math.floor(Math.max(0, now - at) / 60);
    if (m < 1) return "just now";
    if (m < 60) return m + " min ago";
    if (m < 60 * 24) return Math.floor(m / 60) + " h ago";
    return Math.floor(m / 60 / 24) + " d ago";
  }

  // A number of tokens: 950, 12.4 k, 1.8 M.
  function tokens(n) {
    if (n >= 1e6) return (n / 1e6).toFixed(1).replace(/\.0$/, "") + " M";
    if (n >= 1e3) return (n / 1e3).toFixed(1).replace(/\.0$/, "") + " k";
    return String(n);
  }

  // A time that keeps counting: its text is set now and again on each tick.
  function live(kind, at, now, tag) {
    const b = el(tag || "b", { class: "tk-live", "data-kind": kind, "data-at": at });
    b.textContent = kind === "ago" ? ago(at, now) : took(now - at);
    return b;
  }

  function fact(f, now) {
    const out = [];
    if (!f) return out;
    if (f.text) out.push(f.text);
    if (typeof f.ago === "number") {
      if (f.text) out.push(", ");
      out.push(live("ago", f.ago, now, "span"));
    }
    if (typeof f.at === "number") out.push(when(f.at));
    return out;
  }

  // One part of a row of the box. Text is set as text, and a link goes out
  // only to an address of the web.
  function part(p, ask, tickets, now) {
    const pre = (x) => (x ? document.createTextNode(x) : null);
    switch (p.kind) {
      case "what":
        return ask ? el("b", { text: p.text }) : el("span", { class: "tk-what", text: p.text });
      case "text":
        return el("span", { class: "tk-q", text: p.text });
      case "value":
        return el("span", { class: "tk-q" }, pre(p.pre), el("b", { text: p.value }), pre(p.post));
      case "link": {
        const a = LINK.test(p.href || "") ? el("a", { href: p.href, rel: "noreferrer", text: p.text }) : el("span", { text: p.text });
        return el("span", { class: "tk-q" }, pre(p.pre), a, pre(p.post));
      }
      case "issues": {
        const out = el("span", { class: "tk-q" }, pre(p.pre));
        (p.issues || []).forEach((n, i) => {
          if (i) out.append(", ");
          out.append(el("a", { href: tickets + n, text: "#" + n }));
        });
        if (p.more > 0) out.append(" and " + p.more + " more");
        return out;
      }
      case "since":
        return el("span", { class: "tk-q" }, pre(p.pre), live("since", p.at, now));
      case "ago":
        return el("span", { class: "tk-q" }, pre(p.pre), live("ago", p.at, now));
      case "took":
        return el("span", { class: "tk-q" }, pre(p.pre), el("b", { text: took(p.seconds) }));
      case "tokens":
        return el("span", { class: "tk-q" }, "tokens ", el("b", { text: tokens(p.count) }));
      case "round": {
        const known = typeof p.limit === "number";
        const out = el("span", { class: "tk-q" }, "round ", el("b", { text: p.at + (known ? " of " + p.limit : "") }));
        // One segment per round, only when the limit is known.
        if (known) {
          const segs = el("span", { class: "tk-rounds", "aria-hidden": "true" });
          for (let i = 1; i <= p.limit; i++) segs.append(el("i", { class: i < p.at ? "d" : i === p.at ? (p.stopped ? "x" : "n") : null }));
          out.append(segs);
        }
        return out;
      }
      default:
        return null;
    }
  }

  function box(d, tickets, now) {
    const tone = TONES.includes(d.tone) ? d.tone : "idle";
    const out = el("div", { class: "tk-detail tk-c-" + tone + (typeof d.at === "number" ? "" : " tk-free") });
    for (const row of d.rows || []) {
      out.append(el("div", { class: d.ask ? "tk-ask" : "tk-dl" }, row.map((p) => part(p, d.ask, tickets, now))));
    }
    const t = d.ticks;
    if (t && t.total > 0 && t.at >= 1 && t.at <= t.total) {
      const ticks = el("div", { class: "tk-ticks", "aria-hidden": "true" });
      for (let i = 1; i <= t.total; i++) ticks.append(el("i", { class: i < t.at ? "d" : i === t.at ? "n" : null }));
      out.append(ticks, el("div", { class: "tk-usl", text: "step " + t.at + " of " + t.total }));
    }
    return out;
  }

  // The line at the top of the page: each stage a dot with its name and one
  // fact, and the box under the current stage, pointing at its dot. The
  // person may hide the box; the line and its marks stay, so a stop still
  // shows on its dot.
  function progressLine(p, tickets, now, hidden, toggle) {
    if (!p || !Array.isArray(p.stages) || p.stages.length !== STAGE_KEYS.length || !p.detail) return null;
    const at = p.detail.at;
    const stages = el("ol", { class: "tk-st" });
    p.stages.forEach((s, i) => {
      const mark = MARKS.includes(s.mark) ? s.mark : "todo";
      const glyph = mark === "done" ? "✓" : mark === "stop" ? "!" : "";
      stages.append(
        el(
          "li",
          { class: "tk-sn tk-m-" + mark + " tk-c-" + STAGE_KEYS[i], "aria-current": i === at ? "step" : null },
          el("span", { class: "tk-dot", "aria-hidden": "true", text: glyph }),
          el("b", { text: s.name }),
          el("small", {}, fact(s.fact, now).length ? fact(s.fact, now) : "\u00a0"),
        ),
      );
    });
    const detail = box(p.detail, tickets, now);
    detail.id = STATUS_ID;
    const button = el("button", { type: "button", class: "tk-hide", "aria-controls": STATUS_ID, on: { click: toggle } });
    showStatus(detail, button, !hidden);
    return el("section", { class: "tk-progress", "aria-label": "Where the ticket is in the factory" }, el("div", { class: "tk-top" }, stages, button), detail);
  }

  const STATUS_ID = "tk-status";
  function showStatus(detail, button, shown) {
    detail.hidden = !shown;
    button.setAttribute("aria-expanded", String(shown));
    button.textContent = shown ? "Hide status" : "Show status";
  }

  // Whether the person hid the box, kept in their browser across tickets
  // and reloads. Storage that cannot be read shows the box.
  const HIDE_KEY = "tehas.ticket.status-hidden";
  function readHidden(local) {
    try {
      return Boolean(local) && local.getItem(HIDE_KEY) === "1";
    } catch (_) {
      return false;
    }
  }
  function writeHidden(local, hidden) {
    try {
      if (local) local.setItem(HIDE_KEY, hidden ? "1" : "0");
    } catch (_) {
      // Not kept: the choice holds on this page only.
    }
  }

  // Puts the box under its stage's dot, inside the card, its pointer on the
  // dot. On a phone it is the card's width.
  function placeBox(root, narrow) {
    const card = root.querySelector(".tk-progress");
    if (!card) return;
    const d = card.querySelector(".tk-detail");
    const cur = card.querySelector('.tk-sn[aria-current="step"] .tk-dot');
    if (!d || !cur || d.hidden) return;
    const cr = card.querySelector(".tk-st").getBoundingClientRect();
    const dr = cur.getBoundingClientRect();
    const cx = dr.left + dr.width / 2 - cr.left;
    const w = d.offsetWidth;
    const x = narrow ? 0 : Math.max(0, Math.min(cx - w / 2, cr.width - w));
    d.style.setProperty("--x", x + "px");
    d.style.setProperty("--px", cx - x + "px");
  }

  // Each counting time again, against the clock now.
  function retime(root, now) {
    for (const b of root.querySelectorAll(".tk-live")) {
      const at = Number(b.dataset.at);
      b.textContent = b.dataset.kind === "ago" ? ago(at, now) : took(now - at);
    }
  }

  // The words the dock's chat opens with after filing, and its buttons.
  const FILED = (n) => "Filed as #" + n + ". Nothing is being worked on yet.";
  const ASK_PLAN = "Ask for a plan";
  const SEND = "Send";
  const CHANGE = "Change it";
  const WITHDRAW = "Withdraw";
  // What a refused call throws once the frame's session ended: the page
  // says so already, and nothing draws over it.
  const SIGNED_OUT = new Error("Signed out. Sign in again in the wizard.");

  function start(deps) {
    const root = deps.root;
    const factory = root.dataset.factory;
    const issue = root.dataset.issue;
    const base = root.dataset.api || "/api/" + encodeURIComponent(factory) + "/ticket/" + encodeURIComponent(issue);
    const tickets = root.dataset.tickets || "/" + encodeURIComponent(factory) + "/ticket/";
    const frame = root.dataset.frame === "1";
    const parent = root.dataset.parent || "";
    const q = frame ? "?frame=1" : "";
    const state = { view: null, show: "chat", holding: false, walking: null, changing: false, said: "", draft: "", session: null, filed: false, stream: null, statusHidden: readHidden(deps.local), pending: null };
    // The page's clock, in seconds; a test may stand in for it.
    const clock = deps.now || (() => Math.floor(Date.now() / 1000));
    const narrow = () => typeof window !== "undefined" && window.matchMedia && window.matchMedia("(max-width: 700px)").matches;
    if (typeof window !== "undefined") {
      window.addEventListener("resize", () => placeBox(root, narrow()));
      setInterval(() => retime(root, clock()), 30000);
    }

    async function call(path, body) {
      const headers = body === undefined ? {} : { "content-type": "application/json" };
      const init = { method: body === undefined ? "GET" : "POST", headers, body: body === undefined ? undefined : JSON.stringify(body) };
      if (frame) {
        if (!state.session) throw SIGNED_OUT;
        headers["X-Industry-Session"] = state.session;
        init.credentials = "omit";
        init.cache = "no-store";
      }
      const r = await deps.fetch(base + path + q, init);
      let v = null;
      try {
        v = await r.json();
      } catch (_) {
        v = null;
      }
      if (frame && r.status === 401) {
        signedOut();
        throw SIGNED_OUT;
      }
      if (!r.ok) throw new Error((v && v.error) || "The server answered " + r.status + ".");
      return v;
    }

    function take(v) {
      // Once signed out in the frame, nothing more is drawn over that.
      if (frame && !state.session) return;
      // A first view, from what the workshop held, never replaces a full one.
      if (v && v.partial === true && state.view && state.view.partial !== true) return;
      if (v && typeof v === "object" && v.issue !== undefined) {
        state.view = v;
        state.said = "";
        draw();
      }
    }

    // One press at a time. While it is on its way the chat's buttons grey
    // out and the one pressed, named by its label, turns. It lives in the
    // state, so a fresh view from the stream draws it the same way.
    async function pending(label, fn) {
      if (state.pending) return;
      state.pending = label;
      draw();
      try {
        await fn();
      } finally {
        state.pending = null;
        draw();
      }
    }

    function press(body, label) {
      return pending(label, async () => {
        try {
          take(await call("/act", body));
          state.holding = false;
          draw();
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.said = e.message;
          draw();
        }
      });
    }

    // Withdraw, or saving a change the assistant proposed: the server
    // checks again, writes with the person's own token, and answers with the
    // page as it is now.
    function walk(path, body, label) {
      return pending(label, async () => {
        try {
          take(await call(path, body));
          state.walking = null;
          state.changing = false;
          draw();
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.said = e.message;
          draw();
        }
      });
    }

    function offered(v, what) {
      return Boolean(v.walk && v.walk[what] === true);
    }

    // "Change it" asks in the chat: the person says what to change, and the
    // assistant shows the whole new title and text to save.
    function startChange() {
      state.changing = true;
      state.walking = null;
      state.holding = false;
      draw();
      const box = root.querySelector(".tk-row textarea");
      if (box) box.focus();
    }

    function say(text) {
      return pending(SEND, async () => {
        try {
          state.draft = "";
          take(await call("/say", { text }));
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.draft = text;
          state.said = e.message;
          draw();
        }
      });
    }

    function head(v) {
      const h1 = el(
        "h1",
        {},
        v.url && GITHUB.test(v.url) ? el("a", { href: v.url, rel: "noreferrer", text: "#" + v.issue }) : "#" + v.issue,
        " ",
        v.title,
      );
      const state = el("span", { class: "tk-state", "data-tone": v.state.tone, text: v.state.says });
      // The way out to the record itself. A new tab, since the page may be in
      // the wizard's frame and GitHub refuses to be framed.
      const out = v.url && GITHUB.test(v.url)
        ? el("a", { class: "tk-github", href: v.url, target: "_blank", rel: "noopener noreferrer", text: "Open on GitHub ↗" })
        : null;
      return el("div", { class: "tk-head" }, h1, state, out);
    }

    function banners(v) {
      const out = [];
      if (v.lock) out.push(el("div", { class: "tk-banner lock", role: "status" }, el("b", { text: "Being worked on. " }), v.lock + " You can still talk here."));
      if (v.waits) out.push(el("div", { class: "tk-banner waits", role: "status" }, el("b", { text: "Waits. " }), linked(v.waits.text + " The logbook stays open.", tickets)));
      return out;
    }

    function bubble(row, v) {
      const meta = el("div", { class: "tk-meta" }, el("span", { text: when(row.at) }));
      if (row.logged) {
        const filed = el("span", { class: "tk-filed" });
        if (GITHUB.test(row.logged)) filed.append(el("a", { href: row.logged, rel: "noreferrer", text: "In the logbook as " + row.who }));
        else filed.textContent = "In the logbook as " + row.who;
        meta.append(filed);
      } else if (row.kind === "say") {
        meta.append(logButton(row, v));
      }
      return el("div", { class: "tk-msg me" }, el("div", { class: "tk-who", text: row.who }), el("p", {}, linked(row.text, tickets)), meta);
    }

    function logButton(row, v) {
      return el("button", {
        class: "tk-log",
        type: "button",
        disabled: Boolean(v.lock),
        title: v.lock || "Read and edit it, then post it to the ticket on GitHub as you",
        text: "Add to logbook",
        on: { click: () => openLog(row, v) },
      });
    }

    // "Add to logbook": the message in a dialog to read and edit before it
    // posts, so the person can say why above an answer of the assistant. The
    // dialog lives outside the page's drawing: a fresh view from the stream
    // redraws the page, not what the person is writing.
    function openLog(row, v) {
      const mine = row.kind === "say";
      const text = el("textarea", { class: "tk-dlg-text", rows: 12, "aria-label": "The comment to post" });
      text.value = row.text;
      const said = el("p", { class: "tk-said", role: "alert" });
      const post = el("button", { type: "submit", text: "Post to #" + v.issue });
      const cancel = el("button", { type: "button", class: "quiet", text: "Cancel" });
      const note = mine
        ? "It posts to #" + v.issue + " on GitHub as you."
        : "These are the assistant's words. Add yours above them or change them: it posts to #" + v.issue + " on GitHub as you.";
      const form = el(
        "form",
        { class: "tk-dlg-form" },
        el("h2", { text: "Add to logbook" }),
        el("p", { class: "tk-hint", text: note }),
        text,
        said,
        el("div", { class: "tk-dlg-row" }, cancel, post),
      );
      const dlg = el("dialog", { class: "tk-dlg", "aria-label": "Add to logbook" }, form);
      const close = () => {
        if (dlg.open) dlg.close();
        dlg.remove();
      };
      cancel.addEventListener("click", close);
      dlg.addEventListener("close", () => dlg.remove());
      form.addEventListener("submit", async (ev) => {
        ev.preventDefault();
        if (!text.value.trim()) {
          said.textContent = "There is nothing to add to the logbook.";
          return;
        }
        post.disabled = true;
        post.setAttribute("aria-busy", "true");
        said.textContent = "";
        try {
          take(await call("/act", { kind: "log", row: row.id, text: text.value }));
          close();
          draw();
        } catch (e) {
          if (e === SIGNED_OUT) return close();
          said.textContent = e.message;
          post.disabled = false;
          post.removeAttribute("aria-busy");
        }
      });
      (root.ownerDocument || document).body.append(dlg);
      if (typeof dlg.showModal === "function") dlg.showModal();
      else dlg.setAttribute("open", "");
      text.focus();
      text.setSelectionRange(0, 0);
      text.scrollTop = 0;
    }

    // The assistant's answer, and each press it proposed as a button. The
    // button sends the same press a quick action would, and the server
    // checks it the same way.
    function reply(row, v) {
      const meta = el("div", { class: "tk-meta" }, el("span", { text: when(row.at) }));
      if (row.logged) {
        const filed = el("span", { class: "tk-filed" });
        if (GITHUB.test(row.logged)) filed.append(el("a", { href: row.logged, rel: "noreferrer", text: "In the logbook as " + v.you }));
        else filed.textContent = "In the logbook as " + v.you;
        meta.append(filed);
      } else if (row.may_log) {
        meta.append(logButton(row, v));
      }
      return el("div", { class: "tk-msg them" }, el("div", { class: "tk-who", text: "Assistant" }), el("div", { class: "md tk-md" }, Markdown.render(row.text, { plain: (t) => linked(t, tickets) })), meta);
    }

    function proposed(row) {
      return el(
        "div",
        { class: "tk-propose" },
        el("button", {
          type: "button",
          class: "tk-choice",
          disabled: !row.enabled,
          title: row.why || null,
          text: row.text,
          on: { click: () => press(row.press, row.text) },
        }),
        el("div", { class: "tk-note", text: row.why || "Proposed by the assistant. Pressing writes it in the logbook as you." }),
      );
    }

    // What the dock says first after the wizard filed the ticket: what it
    // is now, and the next steps it offers.
    function opening(v) {
      const buttons = el("div", { class: "tk-choices" });
      const plan = v.actions.find((a) => a.kind === "plan");
      if (plan) {
        buttons.append(el("button", { class: "tk-choice", type: "button", disabled: !plan.enabled, title: plan.why || null, text: ASK_PLAN, on: { click: () => press({ kind: "plan" }, ASK_PLAN) } }));
      }
      if (offered(v, "may_change")) buttons.append(el("button", { class: "tk-choice", type: "button", text: CHANGE, on: { click: startChange } }));
      if (offered(v, "may_withdraw")) buttons.append(el("button", { class: "tk-choice", type: "button", text: WITHDRAW, on: { click: () => { state.walking = "withdraw"; draw(); } } }));
      return el("div", { class: "tk-msg them tk-opening" }, el("p", { text: FILED(v.issue) }), buttons.childElementCount ? buttons : null);
    }

    // A new title and text the assistant proposed, shown whole. Only the
    // press on "Save to GitHub" saves it, and the server saves this row's
    // text, never text the page sends.
    function edited(row, v) {
      const may = offered(v, "may_change");
      const card = el(
        "div",
        { class: "tk-msg them tk-edit" },
        el("div", { class: "tk-who", text: "Proposed change" }),
        el("p", { class: "tk-edit-title" }, el("b", { text: row.title })),
        el("p", { class: "tk-edit-body", text: row.body || "(no text)" }),
      );
      if (row.saved) {
        card.append(el("div", { class: "tk-note", text: "Saved to GitHub." }));
        return card;
      }
      card.append(
        el("button", {
          type: "button",
          class: "tk-choice",
          disabled: !may,
          title: may ? null : "It cannot be changed now.",
          text: "Save to GitHub",
          on: { click: () => walk("/change", { row: row.id }, "Save to GitHub") },
        }),
        el("div", { class: "tk-note", text: may ? "Pressing saves this title and text to #" + v.issue + " as you." : "It cannot be changed now." }),
      );
      return card;
    }

    function thread(v) {
      const box = el("div", { class: "tk-thread", "aria-live": "polite" });
      if (state.filed) box.append(opening(v));
      if (!v.chat.length && !v.question && !state.filed) {
        const ask = v.assistant && v.assistant.on ? " Ask the assistant anything about it." : "";
        box.append(el("p", { class: "tk-empty", text: "Only you see this chat." + ask + " Write a note, then press \"Add to logbook\" on it to post it to #" + v.issue + " as you." }));
      }
      for (const row of v.chat) {
        if (row.kind === "line") {
          box.append(el("div", { class: "tk-ev" }, linked(row.text, tickets), row.logged ? " · in the logbook" : "", " · " + when(row.at)));
        } else if (row.kind === "assistant") {
          box.append(reply(row, v));
        } else if (row.kind === "propose") {
          box.append(proposed(row));
        } else if (row.kind === "edit") {
          box.append(edited(row, v));
        } else {
          box.append(bubble(row, v));
        }
      }
      if (v.assistant && v.assistant.thinking) {
        box.append(
          el(
            "div",
            { class: "tk-thinking", role: "status" },
            el("span", { class: "dots", "aria-hidden": "true" }, el("i"), el("i"), el("i")),
            el("span", { text: "The assistant is reading the ticket\u2026" }),
          ),
        );
      }
      if (v.question) {
        const q = el("div", { class: "tk-question" }, el("p", { text: "A question waits for an answer." }));
        const choices = el("div", { class: "tk-choices" });
        for (const c of v.question.choices) {
          choices.append(el("button", { class: "tk-choice", type: "button", disabled: Boolean(v.question.why), text: c, on: { click: () => press({ kind: "answer", choice: c }, c) } }));
        }
        q.append(choices, el("div", { class: "tk-note", text: v.question.why || "Pressing writes the answer in the logbook as you." }));
        box.append(q);
      }
      return box;
    }

    // Withdraw asks why first, and is shown only while the workshop offers it.
    function walking(v) {
      if (state.walking !== "withdraw" || !offered(v, "may_withdraw")) return null;
      const reason = el("input", { type: "text", maxlength: 300, required: true, placeholder: "Why withdraw it?", "aria-label": "Why withdraw it?" });
      return el(
        "form",
        {
          class: "tk-reason tk-walk",
          on: {
            submit: (e) => {
              e.preventDefault();
              const why = reason.value.trim();
              if (!why) {
                state.said = "Say why you withdraw it.";
                draw();
                return;
              }
              walk("/withdraw", { reason: why }, WITHDRAW);
            },
          },
        },
        el("p", { class: "tk-note", text: "This closes #" + v.issue + " as not planned, with your reason as a comment from you." }),
        reason,
        el("button", { type: "submit", text: WITHDRAW }),
        el("button", { type: "button", class: "quiet", text: "Not now", on: { click: () => { state.walking = null; draw(); } } }),
      );
    }

    function compose(v) {
      const box = el("div", { class: "tk-compose" });
      const walks = [];
      if (offered(v, "may_change")) walks.push(["change", CHANGE]);
      if (offered(v, "may_withdraw")) walks.push(["withdraw", WITHDRAW]);
      if (v.actions.length || walks.length) {
        const quick = el("div", { class: "tk-quick", role: "toolbar", "aria-label": "Actions on #" + v.issue });
        for (const [kind, text] of walks) {
          const click = kind === "change" ? startChange : () => { state.walking = kind; state.holding = false; state.changing = false; draw(); };
          quick.append(el("button", { type: "button", "data-kind": kind, text, on: { click } }));
        }
        for (const a of v.actions) {
          quick.append(
            el("button", {
              type: "button",
              "data-kind": a.kind,
              disabled: !a.enabled,
              title: a.why || null,
              text: a.text,
              on: {
                click: () => {
                  if (a.kind === "hold") {
                    state.holding = true;
                    state.walking = null;
                    draw();
                  } else press({ kind: a.kind }, a.text);
                },
              },
            }),
          );
        }
        box.append(quick);
      }
      const w = walking(v);
      if (w) box.append(w);
      if (state.changing && offered(v, "may_change")) {
        box.append(
          el(
            "div",
            { class: "tk-changing", role: "status" },
            el("span", { text: "Say what to change. The assistant shows you the new title and text, and nothing is saved until you press \"Save to GitHub\"." }),
            el("button", { type: "button", class: "quiet", text: "Not now", on: { click: () => { state.changing = false; draw(); } } }),
          ),
        );
      }
      if (state.holding) {
        const reason = el("input", { type: "text", maxlength: 300, placeholder: "Why is it held?", "aria-label": "Why is it held?" });
        const form = el(
          "form",
          {
            class: "tk-reason",
            on: {
              submit: (e) => {
                e.preventDefault();
                press({ kind: "hold", reason: reason.value }, "Hold");
              },
            },
          },
          reason,
          el("button", { type: "submit", text: "Hold" }),
          el("button", { type: "button", class: "quiet", text: "Not now", on: { click: () => { state.holding = false; draw(); } } }),
        );
        box.append(form);
      }
      const asks = state.changing && offered(v, "may_change") ? "What should change in #" + v.issue + "?" : "Message about #" + v.issue;
      const text = el("textarea", { rows: 1, placeholder: asks, "aria-label": asks });
      text.value = state.draft;
      text.addEventListener("input", () => {
        state.draft = text.value;
      });
      const send = () => {
        const t = text.value.trim();
        if (t && !state.pending) say(t);
      };
      text.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          send();
        }
      });
      box.append(el("div", { class: "tk-row" }, text, el("button", { type: "button", text: SEND, on: { click: send } })));
      if (state.said) box.append(el("div", { class: "tk-said", role: "alert", text: state.said }));
      const hint = v.lock
        ? "Locked while the work runs: logging opens again when it stops."
        : "Messages stay in the chat. Press \"Add to logbook\" on one to post it to #" + v.issue + " as you.";
      box.append(el("div", { class: "tk-hint", text: hint }));
      return box;
    }

    function chat(v) {
      return el(
        "section",
        { class: "tk-pane tk-chat", "aria-label": "Your chat" },
        el("div", { class: "tk-ph" }, el("h2", { text: "Your chat about #" + v.issue }), el("span", { text: "only you see this" })),
        banners(v),
        thread(v),
        compose(v),
      );
    }

    function logbook(v) {
      const list = el("ul", { class: "tk-book" });
      for (const e of v.logbook) {
        const who = el("span", {}, el("b", { text: e.who }), e.kind === "opened" ? " opened the issue" : "", e.kind && e.kind !== "opened" ? " " : "", e.kind && e.kind !== "opened" ? el("span", { class: "tk-kind", text: e.kind }) : "");
        const at = e.url && GITHUB.test(e.url) ? el("a", { href: e.url, rel: "noreferrer", text: when(e.at) }) : el("span", { text: when(e.at) });
        list.append(el("li", {}, el("div", { class: "tk-line1" }, who, at), e.text ? el("div", { class: "md tk-md" }, Markdown.render(e.text, { plain: (t) => linked(t, tickets) })) : ""));
      }
      return el(
        "section",
        { class: "tk-pane tk-logbook", "aria-label": "Logbook" },
        el("div", { class: "tk-ph" }, el("h2", { text: "Logbook" }), el("span", { text: "the record on GitHub · read only" })),
        list,
        el("div", { class: "tk-ro", text: "A reference: every entry is a comment on GitHub. Entries come from the chat, one press each." }),
      );
    }

    // Where the progress line will be, while it is not known: the first
    // view and the page before any view hold its place, so nothing moves
    // when it comes.
    function pendingLine() {
      return el("section", { class: "tk-progress tk-pending", "aria-label": "Where the ticket is in the factory", "aria-busy": "true" });
    }

    // The page before its first view: the same layout, empty, and busy. A
    // closed ticket, which the workshop does not hold, shows this until
    // GitHub has been read.
    function skeleton() {
      root.setAttribute("aria-busy", "true");
      root.replaceChildren(
        el("div", { class: "tk-head" }, el("h1", { text: "#" + issue })),
        pendingLine(),
        el(
          "div",
          { class: "tk-grid" },
          el("section", { class: "tk-pane tk-chat tk-pending", "aria-label": "Your chat" }, el("div", { class: "tk-ph" }, el("h2", { text: "Your chat about #" + issue }))),
          el("section", { class: "tk-pane tk-logbook tk-pending", "aria-label": "Logbook" }, el("div", { class: "tk-ph" }, el("h2", { text: "Logbook" }))),
        ),
      );
    }

    function draw() {
      const v = state.view;
      if (!v) return;
      if (v.partial === true) root.setAttribute("aria-busy", "true");
      else root.removeAttribute("aria-busy");
      // Keep where the person was in the chat and what they were typing.
      const old = root.querySelector(".tk-thread");
      const atEnd = !old || old.scrollTop + old.clientHeight >= old.scrollHeight - 8;
      const focused = document.activeElement && root.contains(document.activeElement) ? document.activeElement.tagName : null;
      const switcher = el(
        "div",
        { class: "tk-switch", role: "tablist" },
        ["chat", "logbook"].map((which) =>
          el("button", {
            type: "button",
            role: "tab",
            "aria-selected": String(state.show === which),
            text: which === "chat" ? "Chat" : "Logbook (" + v.logbook.length + ")",
            on: { click: () => { state.show = which; draw(); } },
          }),
        ),
      );
      const line = v.partial === true ? pendingLine() : progressLine(v.progress, tickets, clock(), state.statusHidden, toggleStatus);
      root.replaceChildren(head(v), line || "", switcher, el("div", { class: "tk-grid", "data-show": state.show }, chat(v), logbook(v)));
      placeBox(root, narrow());
      if (state.pending) {
        for (const b of root.querySelectorAll(".tk-chat button")) {
          b.disabled = true;
          if (b.textContent === state.pending) b.setAttribute("aria-busy", "true");
        }
      }
      const now = root.querySelector(".tk-thread");
      if (now && atEnd) now.scrollTop = now.scrollHeight;
      // A link followed inside the frame would leave its session behind, and
      // no other page lets itself be framed: each opens in a tab of its own.
      if (frame) {
        for (const a of root.querySelectorAll("a")) {
          a.target = "_blank";
          a.rel = "noopener noreferrer";
        }
      }
      if (focused === "TEXTAREA") root.querySelector(".tk-row textarea").focus();
      if (state.holding) root.querySelector(".tk-reason input").focus();
      else if (state.walking && root.querySelector(".tk-walk input")) root.querySelector(".tk-walk input").focus();
    }

    // Shows or hides the box in place, so the button keeps its focus.
    function toggleStatus() {
      state.statusHidden = !state.statusHidden;
      writeHidden(deps.local, state.statusHidden);
      const detail = root.querySelector(".tk-detail");
      const button = root.querySelector(".tk-hide");
      if (detail && button) showStatus(detail, button, !state.statusHidden);
      placeBox(root, narrow());
    }

    function fail(message) {
      root.removeAttribute("aria-busy");
      root.replaceChildren(el("p", { class: "tk-error", role: "alert", text: message }));
    }

    function begin() {
      call("")
        .then(take)
        .catch((e) => {
          if (e !== SIGNED_OUT) fail(e.message);
        });
    }

    skeleton();
    if (!frame) {
      begin();
      const stream = new deps.EventSource(base + "/events");
      stream.addEventListener("ticket", (e) => {
        try {
          take(JSON.parse(e.data));
        } catch (_) {
          // A line that does not read changes nothing.
        }
      });
      return { state, stream, press, say };
    }

    // ---- in the wizard's frame ----

    // The session ended: the wizard's page shows its sign-in, and this page
    // keeps nothing of it.
    function signedOut() {
      state.session = null;
      if (state.stream) state.stream.abort();
      state.stream = null;
      deps.parent.postMessage({ signed_out: true }, parent);
      fail(SIGNED_OUT.message);
    }

    // Reads the ticket's stream with the header, and opens it again when it
    // ends. The server sends the page's JSON as `ticket` events.
    async function follow() {
      const ctl = new AbortController();
      state.stream = ctl;
      let pause = 1000;
      while (state.stream === ctl && state.session) {
        let r = null;
        try {
          r = await deps.fetch(base + "/events" + q, { headers: { "X-Industry-Session": state.session }, credentials: "omit", cache: "no-store", signal: ctl.signal });
        } catch (_) {
          r = null;
        }
        if (state.stream !== ctl) return;
        if (r && r.status === 401) return signedOut();
        if (r && r.ok && r.body) {
          if ((await events(r.body, ctl)) === "stop") return;
          pause = 1000;
        } else pause = Math.min(pause * 2, 30000);
        await new Promise((done) => setTimeout(done, pause));
      }
    }

    async function events(body, ctl) {
      const reader = body.getReader();
      const dec = new TextDecoder();
      let buf = "";
      try {
        for (;;) {
          const { value, done } = await reader.read();
          if (done || state.stream !== ctl) return state.stream === ctl ? "ended" : "stop";
          buf += dec.decode(value, { stream: true });
          let end;
          while ((end = buf.indexOf("\n\n")) >= 0) {
            const lines = buf.slice(0, end).split("\n");
            buf = buf.slice(end + 2);
            const name = (lines.find((l) => l.startsWith("event: ")) || "").slice(7);
            const data = lines.filter((l) => l.startsWith("data: ")).map((l) => l.slice(6)).join("");
            if (name === "signed_out") {
              reader.cancel().catch(() => {});
              signedOut();
              return "stop";
            }
            if (name !== "ticket") continue;
            try {
              take(JSON.parse(data));
            } catch (_) {
              // A line that does not read changes nothing.
            }
          }
        }
      } catch (_) {
        return ctl.signal.aborted ? "stop" : "ended";
      }
    }

    // Fail closed: without the wizard's origin there is no one to take a
    // session from.
    if (!/^https?:\/\/[^\/?#@\s]+$/.test(parent) || !deps.parent) {
      fail("This page opens only in the ticket wizard.");
      return { state, press, say };
    }
    // The session is taken from the wizard's page that framed this one,
    // and only from it.
    deps.listen((event) => {
      if (event.origin !== parent || event.source !== deps.parent) return;
      const data = event.data;
      if (!data || typeof data !== "object" || typeof data.session !== "string" || !data.session) return;
      const first = !state.session;
      state.session = data.session;
      if (data.filed === true) state.filed = true;
      if (first) {
        begin();
        follow();
      }
    });
    deps.parent.postMessage({ ready: true }, parent);
    return { state, press, say, walk };
  }

  return { start };
})();

if (typeof document !== "undefined") {
  const root = document.getElementById("ticket");
  if (root && root.dataset.factory) {
    Ticket.start({
      root,
      fetch: window.fetch.bind(window),
      EventSource: window.EventSource,
      parent: window.parent !== window ? window.parent : null,
      listen: (fn) => window.addEventListener("message", fn),
      local: (() => {
        try {
          return window.localStorage;
        } catch (_) {
          return null;
        }
      })(),
    });
  }
}
