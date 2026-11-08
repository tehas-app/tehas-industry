// The chat page: a tab per factory, its conversation on the left and its
// queue on the right. Everything shown comes from the server: the lines and
// the queue over one event stream per open tab, and a drag or a message is
// sent and then drawn from the server's answer, never from a guess.
//
// Text from GitHub or pi is set with textContent only, so a title or a reply
// that holds markup is shown as that text.
"use strict";

const Chat = (() => {
  const WARNING =
    "Someone else is using this chat. If you take control, you'll both be acting on the same factory, which can be confusing.";
  const VIEWER = /^[A-Za-z0-9_-]{1,64}$/;
  const GITHUB = /^https:\/\/github\.com\/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+\/(issues|pull)\/[0-9]+$/;
  // Lines kept on screen: a long-running chat must not grow the page for ever.
  // The server sends a new page no more than this (TAIL_MAX in web.rs).
  const SHOWN_MAX = 10000;
  // Lines shown before a linked line, so it is read in its place.
  const CONTEXT = 20;
  // A note that says millwright will not answer what it was given
  // (session.rs). A restart is not one: the message goes to the next pi.
  const NO_ANSWER = /^Millwright (could not|stopped(?! unexpectedly and was restarted))/;
  // What a report says waits, and the marker between a row's question and its
  // choices. The skill's report rule (system.md) teaches this shape, and the
  // chat reads it back out of the lines it already holds: WAITS_HEAD and
  // CHOICES in the Rust ask.rs, which is the same reading, not a second one.
  const WAITS_HEAD = "What waits:";
  const CHOICES = "choices:";
  // A question or a choice the page will draw, which is what reads() says in
  // ask.rs: no markup a reader could mistake for the page, and short enough
  // to read off a button.
  const MARKUP = /[<>"'`\\]/;
  const TEXT_MAX = 160;

  function el(tag, props, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === null || v === undefined || v === false) continue;
      if (k === "class") e.className = v;
      else if (k === "text") e.textContent = v;
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v === true ? "" : String(v));
    }
    for (const kid of kids) if (kid !== null && kid !== undefined) e.append(kid);
    return e;
  }

  // Markdown in a reply, built as elements and text nodes, never as HTML, so
  // markup in a reply is shown as text. Links go to http and https only.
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
      if (m.index > at) out.push(text.slice(at, m.index));
      at = m.index + m[0].length;
      if (m[1] !== undefined) out.push(el("code", { text: m[1] }));
      else if (m[2] !== undefined || m[3] !== undefined) out.push(el("strong", {}, ...inline(m[2] ?? m[3])));
      else if (m[4] !== undefined) out.push(el("del", {}, ...inline(m[4])));
      else if (m[5] !== undefined) out.push(link(m[6], inline(m[5])));
      else if (m[7] !== undefined) out.push(link(m[7], [m[7]]));
      else out.push(el("em", {}, ...inline(m[8] ?? m[9])));
    }
    if (at < text.length) out.push(text.slice(at));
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

  function viewerId(session) {
    try {
      const v = session.getItem("viewer");
      if (v && VIEWER.test(v)) return v;
    } catch (_) {
      // No storage: this window gets an id that lasts while it is open.
    }
    const bytes = new Uint8Array(12);
    crypto.getRandomValues(bytes);
    const v = "w" + [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
    try {
      session.setItem("viewer", v);
    } catch (_) {
      // As above.
    }
    return v;
  }

  // Why tehas holds an issue on no blocker it names, as the queue says it
  // (queue::held_back): by `Unnamed` reason, and for the Unreadable state.
  // A Rust test holds the two to the same words.
  const HELD = {
    NoMarker: "tehas holds it, and no comment names its blockers; the dispatcher counts a `<!-- tehas:blocked by=N -->` marker from an allowed account only",
    Edited: "its blocker marker was edited by another account, so the dispatcher does not count it",
    Unreadable: "its blocker marker does not read; check the numbers after `tehas:blocked by=` and the ` -->` that closes it",
    InBody: "tehas holds it, but its blocker marker is in the body; tehas reads markers in comments only",
  };

  // Where an issue's state is shown: the words and the pill's colour.
  function stateOf(state) {
    if (state === "Running") return { text: "running", kind: "run" };
    if (state === "Planning") return { text: "planning", kind: "run" };
    if (state === "CanStart") return { text: "can start", kind: "go" };
    if (state === "NeedsApproval") return { text: "needs approval", kind: "ask" };
    if (state === "Reserved") return { text: "reserved", kind: "quiet" };
    if (state === "Unreadable") return { text: "waits, marker does not read", kind: "wait", hint: HELD.Unreadable };
    if (state && state.Stuck) return stuckPill(state.Stuck);
    if (state && state.Unnamed && HELD[state.Unnamed]) {
      return { text: "held, no blocker named", kind: "wait", hint: HELD[state.Unnamed] };
    }
    if (state && Array.isArray(state.Waits)) {
      const on = state.Waits.map((n) => "#" + n).join(", ");
      return { text: on ? "waits on " + on : "waits", kind: "wait" };
    }
    return { text: "unknown", kind: "quiet" };
  }

  // A pull request whose cycle stopped. The pill links to it, not its issue.
  function stuckPill(pull) {
    return { text: "stuck, PR #" + pull, kind: "ask", link: pull, hint: "The cycle stopped and this pull request needs someone" };
  }

  // Work going on now: a cycle, or a planning turn.
  function working(state) {
    return state === "Running" || state === "Planning";
  }

  // An epic's state, from its parts.
  function epicState(epic) {
    const parts = epic.parts || [];
    const running = parts.find((p) => p.state === "Running");
    if (running) return { text: "running #" + running.issue, kind: "run" };
    const planning = parts.find((p) => p.state === "Planning");
    if (planning) return { text: "planning #" + planning.issue, kind: "run" };
    const stuck = parts.find((p) => p.state && p.state.Stuck);
    if (stuck) return stuckPill(stuck.state.Stuck);
    if (parts.some((p) => p.state === "CanStart")) return { text: "can start", kind: "go" };
    if (parts.some((p) => p.state === "NeedsApproval")) return { text: "needs approval", kind: "ask" };
    if (parts.some((p) => p.state === "Unreadable" || (p.state && (p.state.Waits || p.state.Unnamed)))) {
      return { text: "waits", kind: "wait" };
    }
    if (parts.length === 0) return { text: "no open parts", kind: "quiet" };
    return { text: "reserved", kind: "quiet" };
  }

  // The tab and the line a link names: `#<factory>` or `#<factory>/<seq>`.
  function target(hash) {
    let text = String(hash || "").replace(/^#/, "");
    try {
      text = decodeURIComponent(text);
    } catch (_) {
      return { name: "", seq: null };
    }
    const m = /^(.*?)(?:\/([0-9]{1,15}))?$/.exec(text);
    return { name: m[1], seq: m[2] ? Number(m[2]) : null };
  }

  function hashOf(name, seq) {
    return "#" + encodeURIComponent(name) + "/" + seq;
  }

  // When a line was said: the time today, the day too before today.
  function stampText(at, now) {
    const d = new Date(at * 1000);
    if (isNaN(d.getTime())) return "";
    const today = d.toDateString() === now.toDateString();
    return today
      ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
      : d.toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
  }

  // --- what a report says waits -------------------------------------------
  //
  // The millwright records what waits in its own memory, and its report says
  // the same thing in the lines the chat already holds. The page reads those
  // lines and draws a row per wait with a button per choice, so answering is
  // a press and not a message typed out. This reads strictly, as ask.rs does:
  // a row is a claim that something waits, so text that only looks the part
  // is no row, and what is left is drawn as text and never as markup.

  // What reads, which is what ask.rs says reads: not empty once trimmed, no
  // longer than a button holds, and no markup a reader could mistake for the
  // page. The same rule for a question and for a choice, so a row is a row on
  // both sides and not one here and another there.
  function readsText(text) {
    const t = String(text || "").trim();
    return t.length > 0 && t.length <= TEXT_MAX && !MARKUP.test(t);
  }

  // The choices of an ask, separated by " | ", as ask.rs's options() reads
  // them. A spaced pipe is the separator, so "a | b" splits and `a|b` is one
  // character of a choice. A list past what a button answers, a part that
  // reads as nothing or one carrying markup is the ask recorded wrongly, so
  // it gets no choices at all rather than a list with a hole in it.
  function choiceList(text) {
    const raw = String(text || "");
    if (!raw.trim()) return [];
    const parts = raw.split(" | ").map((s) => s.trim());
    return parts.length <= 4 && parts.every(readsText) ? parts : [];
  }

  // One waits-line: "- #1260 <url> <question> choices: <choices>". The issue
  // and its page come first, so a row always names what it waits on. `null`
  // when the line is not one the skill teaches.
  function parseWaits(line) {
    const trimmed = String(line || "").trim();
    if (trimmed[0] !== "-" && trimmed[0] !== "*") return null;
    const body = trimmed.slice(1).trimStart();
    const sp = body.indexOf(" ");
    if (sp < 0) return null;
    const number = body.slice(0, sp);
    if (!/^#[0-9]+$/.test(number) || Number(number.slice(1)) < 1) return null;
    const issue = Number(number.slice(1));
    const rest = body.slice(sp + 1).trim();
    const space = rest.indexOf(" ");
    const url = space < 0 ? rest : rest.slice(0, space);
    const tail = space < 0 ? "" : rest.slice(space + 1).trim();
    // The row's own page, checked before it is kept: GITHUB is the plain
    // page of an issue or a pull request and nothing else.
    if (!GITHUB.test(url)) return null;
    if (!url.endsWith("/" + issue)) return null;
    const marker = tail.indexOf(CHOICES);
    if (marker < 0) return null;
    const question = tail.slice(0, marker).trim();
    const options = choiceList(tail.slice(marker + CHOICES.length));
    // The question must read; the choices may not, which costs the buttons
    // and not the row. That something waits is what must never be hidden.
    if (!readsText(question)) return null;
    const href = url.match(/^https:\/\/github\.com\/(.*)$/)[1];
    return { issue, question, options, link: href };
  }

  // The waits of a report, in the order they are written. A wait named twice
  // is one wait, so the first line of an issue is the one kept.
  function waitsOf(text) {
    const seen = new Set();
    const rows = [];
    for (const line of String(text || "").split("\n")) {
      const at = line.indexOf(WAITS_HEAD);
      if (at >= 0) {
        const row = parseWaits(line.slice(at + WAITS_HEAD.length));
        if (row && !seen.has(row.issue) && rows.length < 50) {
          seen.add(row.issue);
          rows.push(row);
        }
        continue;
      }
      const row = parseWaits(line);
      if (row && !seen.has(row.issue) && rows.length < 50) {
        seen.add(row.issue);
        rows.push(row);
      }
    }
    return rows;
  }

  // What a button sends: the question it settles and the choice, as one
  // message from the administrator. The millwright answers its own ask when
  // it reads this back, which is what keeps a row honest: a wait that comes
  // back every hour was never settled.
  function answerText(issue, choice) {
    return "For #" + issue + ": " + choice.trim();
  }

  function start(env) {
    const root = env.root;
    const host = env.location.host;
    // chat.<domain>: the other names are under the same domain.
    const domain = host.split(".").slice(1).join(".");
    const me = viewerId(env.session);
    // Who is signed in, as the server wrote it into the page.
    const login = (root.getAttribute && root.getAttribute("data-login")) || "";

    let factories = [];
    let current = null;
    let stream = null;
    let lastSeq = 0;
    let shown = 0;
    // Whether the log follows new lines: true until the reader scrolls up.
    let following = true;
    let scrolling = false;
    let lastTop = 0;
    let q = null;
    // The tokens of the work going on, by issue, as the server's `activity`
    // event sends them: null is not known, never a 0.
    let activity = {};
    let presence = { here: 0, holder: null, you: null };
    let dragged = null;
    // The line a link asked for, until it is shown.
    let wanted = null;

    // --- the skeleton -------------------------------------------------------

    const tabs = el("nav", { class: "tabs", role: "tablist", "aria-label": "Factories" });
    const dashboard = el("a", { class: "out", target: "_blank", rel: "noopener" });
    const top = el(
      "header",
      { class: "topbar" },
      el("div", { class: "mark" }, el("img", { src: "/favicon.svg", alt: "", width: 26, height: 26 }), el("span", { text: (domain || host).replace(/:[0-9]+$/, "") }), el("small", { text: "industry" })),
      tabs,
      el(
        "div",
        { class: "links" },
        domain ? el("a", { href: "//industry." + domain + "/", text: "Landing page" }) : null,
        dashboard,
        login ? el("span", { class: "who", text: login }) : null,
        el("form", { class: "signout", method: "post", action: "/auth/signout" }, el("button", { type: "submit", text: "Sign out" })),
      ),
    );

    const presenceText = el("span", { class: "presence" });
    const take = el("button", { class: "take", type: "button", hidden: true, text: "Take control" });
    const lines = el("div", { class: "stream", role: "log", "aria-live": "polite" });
    // Millwright has a person's message and has not answered it yet.
    const thinking = el(
      "div",
      { class: "thinking", role: "status", hidden: true },
      el("span", { class: "dots", "aria-hidden": "true" }, el("i"), el("i"), el("i")),
      el("span", { text: "Millwright is thinking" }),
    );
    const box = el("textarea", { rows: "1", "aria-label": "Message", autocomplete: "off", maxlength: "4000" });
    const send = el("button", { type: "submit", text: "Send" });
    const compose = el("form", { class: "compose" }, box, send);
    // What waits on the administrator, read from the reports in this chat and
    // drawn with a button per choice. It sits with the conversation because
    // it is the conversation's own outstanding question, and it is the part
    // of a report a person can act on without typing anything.
    const waitsBody = el("div", { class: "waits", "aria-live": "polite" });
    const waitsPanel = el(
      "section",
      { class: "waits-panel", "aria-label": "What waits on you" },
      el("p", {
        class: "label",
        text: "What waits on you: press a choice, and millwright acts on the next pass",
      }),
      waitsBody,
    );
    waitsPanel.hidden = true;
    const chatPanel = el(
      "section",
      { class: "panel chat", "aria-label": "Conversation" },
      el("div", { class: "panel-head" }, el("h2", { text: "Millwright" }), el("div", { class: "who-here" }, presenceText, take)),
      lines,
      thinking,
      waitsPanel,
      compose,
    );

    const now = el("div", { class: "now" });
    const prio = el("div", { class: "prio list", "data-list": "prio" });
    const nextUp = el("div", { class: "next" });
    const epics = el("div", { class: "list", "data-list": "epics" });
    const loose = el("div", { class: "list", "data-list": "loose" });
    const queueBody = el(
      "div",
      { class: "queue" },
      el("div", {}, el("p", { class: "label", text: "Working on now: runs to its end, nothing here stops it" }), now),
      el("div", {}, el("p", { class: "label", text: "Priority: goes next, ahead of everything" }), prio),
      nextUp,
      el(
        "div",
        { class: "cols" },
        el("div", {}, el("p", { class: "label", text: "Epics" }), epics),
        el("div", {}, el("p", { class: "label", text: "Bugs and chores (in no epic)" }), loose),
      ),
    );
    const queuePanel = el(
      "section",
      { class: "panel queue-panel", "aria-label": "Queue" },
      el(
        "div",
        { class: "panel-head" },
        el("h2", { text: "Queue" }),
        el("span", { text: "drag to reorder · nothing is created or closed here" }),
      ),
      queueBody,
    );
    root.replaceChildren(top, el("main", { class: "layout" }, chatPanel, queuePanel));

    // --- talking to the server ----------------------------------------------

    function api(path) {
      return "/api/" + encodeURIComponent(current) + "/" + path;
    }

    async function post(path, body) {
      const r = await env.fetch(api(path), {
        method: "POST",
        headers: { "Content-Type": "application/json", "X-Viewer": me },
        body: body === undefined ? "" : JSON.stringify(body),
      });
      let answer = null;
      try {
        answer = await r.json();
      } catch (_) {
        answer = null;
      }
      return { status: r.status, answer: answer || {} };
    }

    function reasonOf(answer, fallback) {
      return typeof answer.error === "string" && answer.error ? answer.error : fallback;
    }

    // --- who is at the controls ---------------------------------------------

    function isReader() {
      return presence.holder !== null && presence.holder !== undefined && presence.holder !== presence.you;
    }

    function drawPresence() {
      const reader = isReader();
      const n = presence.here || 0;
      const here = n === 1 ? "1 person here" : n + " people here";
      let who;
      if (!presence.holder) who = "no one has control";
      else if (presence.holder === presence.you) who = "you have control";
      else who = presence.holder + " has control";
      presenceText.textContent = here + " · " + who;
      take.hidden = !reader;
      box.disabled = reader;
      send.disabled = reader;
      box.placeholder = reader
        ? "Reading only: " + presence.holder + " has control"
        : current
          ? "Message millwright about " + current
          : "";
      chatPanel.classList.toggle("is-reader", reader);
      queuePanel.classList.toggle("is-reader", reader);
      for (const item of root.querySelectorAll(".item, .work")) item.setAttribute("draggable", reader ? "false" : "true");
    }

    function locked(answer) {
      presence = Object.assign({}, presence, { holder: answer.holder || presence.holder || "someone else" });
      drawPresence();
    }

    take.addEventListener("click", async () => {
      if (!env.confirm(WARNING)) return;
      const { status, answer } = await post("control");
      if (status === 200) {
        presence = Object.assign({}, presence, { holder: presence.you });
        drawPresence();
      } else {
        note(reasonOf(answer, "Control could not be taken."));
      }
    });

    // --- the conversation ---------------------------------------------------

    function note(text) {
      add(el("div", { class: "note local", text }));
    }

    // Where the log is read only when the reader scrolls, and it is moved
    // to its end once a frame: reading it after every append would lay the
    // page out once per line, and a replay of many lines would freeze it.
    //
    // Only the reader scrolling up stops the follow. A scroll event comes a
    // frame after the move that caused it, and by then more lines may have
    // come, or old ones been cut from the top: neither is the reader.
    lines.addEventListener("scroll", () => {
      const top = lines.scrollTop;
      if (lines.scrollHeight - top - lines.clientHeight < 40) following = true;
      else if (top < lastTop && !scrolling) following = false;
      lastTop = top;
    });

    function toEnd() {
      scrolling = false;
      if (following) lines.scrollTop = lines.scrollHeight;
      lastTop = lines.scrollTop;
    }

    // A narrower window, the phone's keyboard or a font that loads late
    // moves the end without a line coming: keep the end in view.
    if (typeof ResizeObserver === "function") new ResizeObserver(() => following && toEnd()).observe(lines);
    const fonts = root.ownerDocument && root.ownerDocument.fonts;
    if (fonts && fonts.ready) fonts.ready.then(() => following && toEnd());

    function add(node) {
      lines.append(node);
      shown += 1;
      while (shown > SHOWN_MAX && lines.firstChild) {
        lines.firstChild.remove();
        shown -= 1;
      }
      if (following && !scrolling) {
        scrolling = true;
        env.frame(toEnd);
      }
    }

    // A working line is stored when the turn ends, so it says what was
    // done, not what is being done.
    function workedText(text) {
      const m = /^Reading (#[0-9]+)$/.exec(text);
      return m ? "Millwright read " + m[1] : "Millwright worked";
    }

    // --- links to a line -----------------------------------------------------

    function pageUrl() {
      return String(env.location.href || "").split("#")[0];
    }

    async function copyLink(button, url) {
      try {
        await env.clipboard.writeText(url);
      } catch (_) {
        note("The link could not be copied: " + url);
        return;
      }
      button.textContent = "Copied";
      button.classList.add("done");
      env.later(() => {
        button.textContent = "Copy link";
        button.classList.remove("done");
      }, 1500);
    }

    // When a message was said, as a link to it, and a button that copies
    // the link to share it.
    function stampNode(seq, at) {
      const href = hashOf(current, seq);
      const copy = el("button", { class: "copy", type: "button", text: "Copy link", "aria-label": "Copy a link to this message" });
      copy.addEventListener("click", () => copyLink(copy, pageUrl() + href));
      return el("div", { class: "stamp" }, el("a", { class: "at", href, text: stampText(at, new Date()) || "link" }), copy);
    }

    // Brings line `seq` into view and marks it, when it is shown.
    function reveal(seq) {
      const node = lines.querySelector("#l" + seq);
      if (!node) return false;
      for (const old of lines.querySelectorAll(".is-target")) old.classList.remove("is-target");
      node.classList.add("is-target");
      following = false;
      env.frame(() => {
        node.scrollIntoView({ block: "center" });
        lastTop = lines.scrollTop;
      });
      return true;
    }

    function lineNode(seq, line) {
      const text = String(line.text || "");
      const stamp = () => stampNode(seq, Number(line.at));
      switch (line.kind) {
        case "millwright":
          return el(
            "div",
            { class: "msg mw" },
            el("div", { class: "who", text: "Millwright" }),
            el("div", { class: "body md" }, markdown(text)),
            stamp(),
          );
        case "question": {
          const buttons = (line.links || [])
            .filter((u) => typeof u === "string" && GITHUB.test(u))
            .map((u) => {
              const n = u.split("/").pop();
              return el("a", { class: "btn", href: u, target: "_blank", rel: "noopener", text: "Open #" + n + " on GitHub ↗" });
            });
          return el(
            "div",
            { class: "msg mw ask" },
            el("div", { class: "who", text: "Millwright · needs you" }),
            el("div", { class: "body md" }, markdown(text)),
            buttons.length ? el("div", { class: "btns" }, ...buttons) : null,
            stamp(),
          );
        }
        case "admin":
          return el("div", { class: "msg me" }, el("div", { class: "body md" }, markdown(text)), stamp());
        // A program with a key: on the other side from the administrator, and
        // named, so it is never read as theirs.
        case "sender":
          return el(
            "div",
            { class: "msg sender" },
            el("div", { class: "who", text: String(line.from || "A sender") + " · a program, not the administrator" }),
            el("div", { class: "body md" }, markdown(text)),
            stamp(),
          );
        case "factory":
        case "folded":
        case "note":
          return el("div", { class: "note " + line.kind, text });
        case "working":
          return el("div", { class: "note worked", text: workedText(text) });
        default:
          return null;
      }
    }

    function showLine(seq, line) {
      if (seq <= lastSeq) return;
      lastSeq = seq;
      if (line.kind === "question" || line.kind === "admin") {
        const f = factories.find((x) => x.name === current);
        if (f) {
          f.waiting = line.kind === "question";
          drawTabs();
        }
      }
      if (line.kind === "admin") thinking.hidden = false;
      else if (["millwright", "question", "working"].includes(line.kind)) thinking.hidden = true;
      else if (line.kind === "note" && NO_ANSWER.test(String(line.text || ""))) thinking.hidden = true;
      const node = lineNode(seq, line);
      if (!node) return;
      node.id = "l" + seq;
      add(node);
      // A report is where what waits is said, so the deck shows at once from
      // the reply that says it. The server holds the same rows and sends them
      // to every window, so this is a repaint, not a second source of truth.
      if (line.kind === "millwright" || line.kind === "question") {
        const rows = waitsOf(String(line.text || ""));
        if (rows.length) drawWaits(rows);
      }
      if (seq === wanted) {
        wanted = null;
        reveal(seq);
      }
    }

    // --- what waits on you --------------------------------------------------
    //
    // The rows of the latest report that says what waits, each with a button
    // per choice. The server holds them and the stream sends them, so every
    // open window sees the same deck and a row a person pressed is gone for
    // all of them, not only the one that pressed it. The page reads a reply
    // too, so the rows show at once rather than on the next tick.
    function drawWaits(rows) {
      if (!rows.length) {
        waitsPanel.hidden = true;
        waitsBody.replaceChildren();
        return;
      }
      waitsBody.replaceChildren(
        ...rows.map((r) =>
          el(
            "div",
            { class: "wait" },
            el(
              "div",
              { class: "wait-q" },
              el("a", {
                class: "wait-n",
                href: waitUrl(r.link),
                target: "_blank",
                rel: "noopener",
                text: "#" + r.issue,
              }),
              el("span", { text: r.question }),
            ),
            r.options.length
              ? el(
                  "div",
                  { class: "btns" },
                  ...r.options.map((o) =>
                    el("button", {
                      class: "btn",
                      type: "button",
                      text: o,
                      onclick: () => press(r, o),
                    }),
                  ),
                )
              : el("p", { class: "wait-typed", text: "Answer it in the box below." }),
          ),
        ),
      );
      waitsPanel.hidden = false;
    }

    async function press(row, choice) {
      if (isReader()) return;
      // Pressing a row is an act on the factory, so it follows the presence
      // rule: refused while someone else has control, and the row stays.
      const { status, answer } = await post("waits", { issue: row.issue });
      if (status === 423) {
        locked(answer);
        return;
      }
      if (status !== 200) {
        note(reasonOf(answer, "The choice was not sent."));
        return;
      }
      // The server stopped holding the row and its stream takes it from every
      // window, this one included; nothing is removed here. Then the choice
      // goes as the person's message, which is what settles the ask. A send
      // that fails asks the server what it holds again, so the row a press
      // took comes back rather than vanishing on a message that was never sent.
      if (!(await say(answerText(row.issue, choice)))) refreshWaits();
    }

    async function refreshWaits() {
      try {
        const r = await env.fetch(api("waits"), { headers: { "X-Viewer": me } });
        if (!r.ok) return;
        drawWaits(await r.json());
      } catch (_) {
        // The stream sends the deck again; a failed read costs a repaint.
      }
    }

    // The box grows with its text, up to the height the stylesheet allows.
    function fitBox() {
      box.style.height = "auto";
      box.style.height = box.scrollHeight + box.offsetHeight - box.clientHeight + "px";
    }

    box.addEventListener("input", fitBox);

    // Enter sends. Shift+Enter makes a line on its own, Ctrl+Enter does not.
    box.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
      e.preventDefault();
      if (e.ctrlKey) {
        box.setRangeText("\n", box.selectionStart, box.selectionEnd, "end");
        fitBox();
      } else if (!send.disabled) {
        compose.requestSubmit();
      }
    });

    // Sends `text` as the person's message. True when it went.
    async function say(text) {
      send.disabled = true;
      const { status, answer } = await post("say", { text });
      send.disabled = isReader();
      if (status === 423) locked(answer);
      else if (status !== 200) note(reasonOf(answer, "The message was not sent."));
      return status === 200;
    }

    compose.addEventListener("submit", async (e) => {
      e.preventDefault();
      const text = box.value.trim();
      if (!text || isReader()) return;
      if (await say(text)) {
        box.value = "";
        fitBox();
      }
    });

    // An epic or issue dropped on the chat asks millwright what it is about.
    chatPanel.addEventListener("dragover", (e) => {
      if (!dragged || isReader()) return;
      e.preventDefault();
      chatPanel.classList.add("over");
    });
    chatPanel.addEventListener("dragleave", (e) => {
      if (!chatPanel.contains(e.relatedTarget)) chatPanel.classList.remove("over");
    });
    chatPanel.addEventListener("drop", async (e) => {
      chatPanel.classList.remove("over");
      const d = dragged;
      if (!d || isReader()) return;
      e.preventDefault();
      await say("Summarize #" + d.n + " in at most 3 short paragraphs");
    });

    // --- the queue ----------------------------------------------------------

    // An issue links to its ticket page on the factory's own site, which
    // links on to GitHub. Without that site, as when no sign-in is set up,
    // the issue on GitHub. Only a factory with a repository has either.
    function issueUrl(n) {
      const f = factories.find((x) => x.name === current);
      if (!f || !f.repo) return null;
      return f.origin ? f.origin + "/host/ticket/" + n : "https://github.com/" + f.repo + "/issues/" + n;
    }

    // A pull request has no ticket page: it links to GitHub.
    function pullUrl(n) {
      const f = factories.find((x) => x.name === current);
      return f && f.repo ? "https://github.com/" + f.repo + "/pull/" + n : null;
    }

    // Where a wait's row links: `link` is `owner/name/issues/N` or
    // `owner/name/pull/N`. An issue of this factory's repository goes to its
    // ticket page, anything else to GitHub.
    function waitUrl(link) {
      const f = factories.find((x) => x.name === current);
      const m = /^(.+)\/issues\/([0-9]+)$/.exec(link);
      return f && m && m[1] === f.repo ? issueUrl(m[2]) : "https://github.com/" + link;
    }

    function numberNode(n) {
      const url = issueUrl(n);
      return url
        ? el("a", { class: "num", href: url, target: "_blank", rel: "noopener", text: "#" + n })
        : el("span", { class: "num", text: "#" + n });
    }

    function pillNode(s, n) {
      const url = s.kind !== "ask" ? null : s.link ? pullUrl(s.link) : issueUrl(n);
      return url
        ? el("a", { class: "pill", "data-state": s.kind, title: s.hint, href: url, target: "_blank", rel: "noopener", text: s.text + " ↗" })
        : el("span", { class: "pill", "data-state": s.kind, title: s.hint, text: s.text });
    }

    // Makes `node` draggable as `d`. Anything can be dropped on the chat. A
    // `fixed` item, a running or planning issue, stays where it is in the
    // queue: it goes on wherever it sits.
    function grabbable(node, d) {
      node.addEventListener("dragstart", (e) => {
        e.stopPropagation();
        if (isReader()) {
          e.preventDefault();
          return;
        }
        dragged = d;
        node.classList.add("dragging");
        try {
          e.dataTransfer.setData("text/plain", "#" + d.n);
          e.dataTransfer.effectAllowed = "move";
        } catch (_) {
          // Some browsers start a drag only with data set; the drag works without.
        }
      });
      node.addEventListener("dragend", () => {
        node.classList.remove("dragging");
        dragged = null;
        for (const over of root.querySelectorAll(".over")) over.classList.remove("over");
      });
    }

    // An item to drag: an epic or an issue, in a list (`from`).
    function itemNode(kind, n, title, s, meta, from, extra) {
      const fixed = kind === "issue" && s.kind === "run";
      const node = el(
        "div",
        {
          class: fixed ? "item fixed" : "item",
          "data-kind": kind,
          "data-n": n,
          "data-from": from,
          draggable: isReader() ? "false" : "true",
        },
        el("span", { class: "grip", "aria-hidden": "true", text: "⋮⋮" }),
        numberNode(n),
        el("span", { class: "title" }, el("span", { class: "title-text", text: title }), meta ? el("span", { class: "meta", text: meta }) : null),
        pillNode(s, n),
        extra,
      );
      grabbable(node, { kind, n, from, fixed });
      return node;
    }

    function findIssue(n) {
      if (!q || !q.view) return null;
      if (q.view.loose[n]) return { item: q.view.loose[n], epic: null };
      for (const e of Object.values(q.view.epics)) {
        const part = (e.parts || []).find((p) => p.issue === n);
        if (part) return { item: part, epic: e.epic };
      }
      return null;
    }

    function pinNode(pin) {
      if (pin.epic !== undefined) {
        const e = q.view.epics[pin.epic];
        if (!e) return null;
        return itemNode("epic", e.epic, e.title, epicState(e), "epic", "prio", null);
      }
      const found = findIssue(pin.issue);
      if (!found) return null;
      const meta = found.epic ? "part of epic #" + found.epic : null;
      return itemNode("issue", pin.issue, found.item.title, stateOf(found.item.state), meta, "prio", null);
    }

    function isPinned(kind, n) {
      return q.order.priority.some((p) => (kind === "epic" ? p.epic === n : p.issue === n));
    }

    function epicNode(e) {
      const parts = e.parts || [];
      const head = parts.find((p) => p.state === "CanStart");
      const meta = (parts.length === 1 ? "1 open part" : parts.length + " open parts") + (head ? " · next #" + head.issue : "");
      const list = parts.length
        ? el(
            "div",
            { class: "parts" },
            ...parts.map((p) => {
              const part = itemNode("issue", p.issue, p.title, stateOf(p.state), null, "part", null);
              part.classList.add("part");
              return part;
            }),
          )
        : null;
      return itemNode("epic", e.epic, e.title, epicState(e), meta, "epics", list);
    }

    // The tokens an issue at work has used, as the gateway's records count
    // them. Not known yet is said in words: a 0 would make a run that never
    // reported look like one that stalled.
    function tokensNode(n) {
      const t = activity[n];
      if (!t || typeof t.input !== "number" || typeof t.output !== "number") {
        return el("span", { class: "meta tokens", "data-known": "false", text: "Tokens: not counted yet" });
      }
      const fmt = (x) => x.toLocaleString("en-US");
      return el("span", {
        class: "meta tokens",
        "data-known": "true",
        title: "From the gateway's records of the last 8 days. They count an answer when it ends.",
        text: fmt(t.input + t.output) + " tokens · " + fmt(t.input) + " in, " + fmt(t.output) + " out",
      });
    }

    // What runs now: no grip, no drop, no buttons, so nothing on the page
    // stops work part way and wastes it. It can only go to the chat.
    function workNode(n, title, state, epic) {
      const meta = epic ? "part of epic #" + epic.epic + " " + epic.title : null;
      const node = el(
        "div",
        { class: "work", "data-n": n, draggable: isReader() ? "false" : "true" },
        numberNode(n),
        el(
          "span",
          { class: "title" },
          el("span", { class: "title-text", text: title }),
          meta ? el("span", { class: "meta", text: meta }) : null,
          tokensNode(n),
        ),
        pillNode(stateOf(state), n),
      );
      grabbable(node, { kind: "issue", n, from: "now", fixed: true });
      return node;
    }

    // Issues running or being planned, epic parts first in the epics'
    // order, then bugs and chores in theirs.
    function running() {
      const out = [];
      const epicIds = q.order.epics.filter((n) => q.view.epics[n]);
      for (const n of Object.keys(q.view.epics).map(Number)) if (!epicIds.includes(n)) epicIds.push(n);
      for (const n of epicIds) {
        const e = q.view.epics[n];
        for (const p of e.parts || []) if (working(p.state)) out.push(workNode(p.issue, p.title, p.state, e));
      }
      const looseIds = q.order.loose.filter((n) => q.view.loose[n]);
      for (const n of Object.keys(q.view.loose).map(Number)) if (!looseIds.includes(n)) looseIds.push(n);
      for (const n of looseIds) {
        const i = q.view.loose[n];
        if (working(i.state)) out.push(workNode(n, i.title, i.state, null));
      }
      return out;
    }

    function nextText() {
      if (q.paused) return [el("b", { class: "warn", text: "The queue is paused: " }), q.paused + " No label changes until it can be read."];
      if (!q.next || q.next.length === 0) return ["Nothing is marked to go next: every lane is busy, or nothing can start."];
      const out = ["Next up when a slot frees: "];
      q.next.forEach((n, i) => {
        if (i) out.push(", ");
        out.push(el("b", { text: "#" + n }));
        const found = findIssue(n);
        const pinned = isPinned("issue", n) || (found && found.epic && isPinned("epic", found.epic));
        if (pinned) out.push(" (from Priority)");
        else if (found && found.epic) out.push(" (part of epic #" + found.epic + ")");
      });
      return out;
    }

    function drawQueue() {
      if (!q || !q.view) {
        now.replaceChildren();
        prio.replaceChildren();
        epics.replaceChildren();
        loose.replaceChildren();
        nextUp.replaceChildren(q && q.paused ? "The queue is paused: " + q.paused : "Reading the queue from GitHub…");
        return;
      }
      now.replaceChildren(...running());
      if (!now.children.length) now.append(el("p", { class: "empty", text: "Nothing is running." }));
      prio.replaceChildren(...q.order.priority.map(pinNode).filter(Boolean));
      epics.replaceChildren(
        ...q.order.epics
          .filter((n) => q.view.epics[n] && !isPinned("epic", n))
          .map((n) => epicNode(q.view.epics[n])),
      );
      loose.replaceChildren(
        ...q.order.loose
          .filter((n) => q.view.loose[n] && !working(q.view.loose[n].state) && !isPinned("issue", n))
          .map((n) => {
            const i = q.view.loose[n];
            return itemNode("issue", n, i.title, stateOf(i.state), null, "loose", null);
          }),
      );
      if (!epics.children.length) epics.append(el("p", { class: "empty", text: "No open epics." }));
      if (!loose.children.length) loose.append(el("p", { class: "empty", text: "No open bugs or chores." }));
      nextUp.replaceChildren(...nextText());
      nextUp.classList.toggle("is-paused", Boolean(q.paused));
    }

    // Whether `list` takes what is dragged.
    function takes(list, d) {
      if (!d || d.fixed || isReader()) return false;
      const name = list.dataset.list;
      if (name === "prio") return true;
      if (name === "epics") return d.kind === "epic" && (d.from === "epics" || d.from === "prio");
      if (name === "loose") {
        return d.kind === "issue" && (d.from === "loose" || d.from === "prio") && Boolean(q.view.loose[d.n]);
      }
      return false;
    }

    // The item the drop lands before, or null for the end. Priority wraps
    // in rows, the columns are one item wide.
    function before(list, x, y) {
      const rows = list.dataset.list === "prio";
      for (const item of list.querySelectorAll(":scope > .item:not(.dragging)")) {
        const r = item.getBoundingClientRect();
        if (rows) {
          if (y < r.top || (y <= r.bottom && x < r.left + r.width / 2)) return item;
        } else if (y < r.top + r.height / 2) {
          return item;
        }
      }
      return null;
    }

    // The one Move a drop makes, as `queue::Move` takes it in JSON.
    function moveFor(list, d, target) {
      const name = list.dataset.list;
      const at = (ids, same) => {
        const rest = ids.filter((x) => !same(x));
        if (!target) return rest.length;
        const t = Number(target.dataset.n);
        const tk = target.dataset.kind;
        const i = rest.findIndex((x) => (typeof x === "number" ? x === t : tk === "epic" ? x.epic === t : x.issue === t));
        return i < 0 ? rest.length : i;
      };
      if (name === "prio") {
        const pin = d.kind === "epic" ? { epic: d.n } : { issue: d.n };
        const same = (p) => (d.kind === "epic" ? p.epic === d.n : p.issue === d.n);
        return { kind: "pin", pin, at: at(q.order.priority, same) };
      }
      if (d.from === "prio") return { kind: "unpin", pin: d.kind === "epic" ? { epic: d.n } : { issue: d.n } };
      if (name === "epics") return { kind: "epic", epic: d.n, at: at(q.order.epics, (x) => x === d.n) };
      return { kind: "loose", issue: d.n, at: at(q.order.loose, (x) => x === d.n) };
    }

    for (const list of [prio, epics, loose]) {
      list.addEventListener("dragover", (e) => {
        if (!takes(list, dragged)) return;
        e.preventDefault();
        list.classList.add("over");
      });
      list.addEventListener("dragleave", (e) => {
        if (!list.contains(e.relatedTarget)) list.classList.remove("over");
      });
      list.addEventListener("drop", async (e) => {
        list.classList.remove("over");
        const d = dragged;
        if (!takes(list, d)) return;
        e.preventDefault();
        const m = moveFor(list, d, before(list, e.clientX, e.clientY));
        const { status, answer } = await post("queue", m);
        if (status === 200 && answer.order) {
          q = answer;
          drawQueue();
        } else if (status === 423) {
          locked(answer);
        } else {
          note(reasonOf(answer, "The queue did not change."));
        }
      });
    }

    // --- tabs ---------------------------------------------------------------

    function drawTabs() {
      tabs.replaceChildren(
        ...factories.map((f) => {
          const on = f.name === current;
          const tab = el(
            "button",
            { class: "tab", type: "button", role: "tab", "data-factory": f.name, "aria-selected": on ? "true" : "false" },
            f.name,
            f.waiting ? el("span", { class: "dot", title: "millwright is waiting for you" }) : null,
          );
          tab.addEventListener("click", () => open(f.name));
          return tab;
        }),
      );
    }

    // Opens tab `name`, at line `seq` when one is given.
    function open(name, seq) {
      if (stream) stream.close();
      stream = null;
      current = name;
      try {
        env.local.setItem("tab", name);
      } catch (_) {
        // The last tab is a convenience; without storage the first one opens.
      }
      lastSeq = 0;
      shown = 0;
      following = true;
      lastTop = 0;
      wanted = seq || null;
      thinking.hidden = true;
      q = null;
      activity = {};
      presence = { here: 0, holder: null, you: null };
      lines.replaceChildren();
      // Another factory's waits are not this one's, and a row from the tab
      // just left would be answered against the wrong millwright.
      waitsBody.replaceChildren();
      waitsPanel.hidden = true;
      drawTabs();
      drawQueue();
      drawPresence();
      if (domain) {
        dashboard.href = "//" + name + "." + domain + "/";
        dashboard.textContent = name + " dashboard ↗";
      }
      // A linked line is read from a little before it, however old it is.
      const from = wanted ? "&after=" + Math.max(0, wanted - CONTEXT - 1) : "&tail=" + SHOWN_MAX;
      const s = new env.EventSource(api("events") + "?viewer=" + encodeURIComponent(me) + from);
      stream = s;
      // Events of a stream closed by a tab switch are dropped.
      const mine = (fn) => (e) => {
        if (stream !== s) return;
        let data;
        try {
          data = JSON.parse(e.data);
        } catch (_) {
          return;
        }
        fn(data);
      };
      s.addEventListener(
        "line",
        mine((d) => showLine(Number(d.seq), d.line || {})),
      );
      s.addEventListener(
        "queue",
        mine((d) => {
          q = d;
          drawQueue();
        }),
      );
      s.addEventListener(
        "activity",
        mine((d) => {
          activity = d && d.issues && typeof d.issues === "object" ? d.issues : {};
          drawQueue();
        }),
      );
      s.addEventListener(
        "presence",
        mine((d) => {
          presence = { here: d.here, holder: d.holder, you: d.you };
          drawPresence();
        }),
      );
      s.addEventListener(
        "waits",
        mine((d) => drawWaits(Array.isArray(d) ? d : [])),
      );
    }

    async function loadFactories() {
      const r = await env.fetch("/api/factories", { headers: { "X-Viewer": me } });
      if (r.status !== 200) throw new Error("the factories could not be read");
      const list = await r.json();
      factories = Array.isArray(list) ? list : [];
    }

    async function refreshDots() {
      try {
        const keep = current;
        await loadFactories();
        if (keep === current) drawTabs();
      } catch (_) {
        // The dots wait for the next read.
      }
    }

    const ready = (async () => {
      try {
        await loadFactories();
      } catch (e) {
        note("The factories could not be read. Reload the page to try again.");
        return;
      }
      if (factories.length === 0) {
        note("No factory has a chat.");
        return;
      }
      const names = factories.map((f) => f.name);
      const linked = target(env.location.hash);
      let kept = null;
      try {
        kept = env.local.getItem("tab");
      } catch (_) {
        kept = null;
      }
      if (names.includes(linked.name)) open(linked.name, linked.seq);
      else open(names.includes(kept) ? kept : names[0]);
      env.every(refreshDots, 30000);
      // A link to a line of this page, followed or pasted in the address bar.
      env.onHash(() => {
        const t = target(env.location.hash);
        if (!names.includes(t.name)) return;
        if (t.name === current && t.seq !== null && reveal(t.seq)) return;
        if (t.name !== current || t.seq !== null) open(t.name, t.seq);
      });
    })();

    return { ready };
  }

  return { start, WARNING, SHOWN_MAX, WAITS_HEAD, CHOICES, parseWaits, waitsOf, answerText };
})();

// Storage can be blocked, and then even reading the property throws.
function chatStorage(get) {
  try {
    const s = get();
    if (s) return s;
  } catch (_) {
    // Blocked: a stand-in that keeps nothing, so the page still works.
  }
  return { getItem: () => null, setItem: () => {} };
}

// The clipboard API is there only on https; elsewhere a selected field is
// copied the old way.
function chatClipboard() {
  if (navigator.clipboard) return navigator.clipboard;
  return {
    writeText: async (text) => {
      const field = document.createElement("textarea");
      field.value = text;
      field.setAttribute("readonly", "");
      field.style.position = "fixed";
      field.style.opacity = "0";
      document.body.append(field);
      field.select();
      const done = document.execCommand("copy");
      field.remove();
      if (!done) throw new Error("not copied");
    },
  };
}

if (typeof document !== "undefined") {
  const app = document.getElementById("app");
  if (app && app.hasAttribute("data-start")) {
    Chat.start({
      root: app,
      fetch: window.fetch.bind(window),
      EventSource: window.EventSource,
      session: chatStorage(() => window.sessionStorage),
      local: chatStorage(() => window.localStorage),
      location: window.location,
      confirm: window.confirm.bind(window),
      every: window.setInterval.bind(window),
      later: window.setTimeout.bind(window),
      clipboard: chatClipboard(),
      onHash: (fn) => window.addEventListener("hashchange", fn),
      frame: window.requestAnimationFrame.bind(window),
    });
  }
}

// The reading of a report's waits is checked against the Rust that reads the
// same shape (tests/ask_report.rs), which needs it outside a browser.
if (typeof module !== "undefined" && module.exports) module.exports = { Chat };
