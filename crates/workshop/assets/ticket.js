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

  // The words the dock's chat opens with after filing, and its buttons.
  const FILED = (n) => "Filed as #" + n + ". Nothing is being worked on yet.";
  const ASK_PLAN = "Ask for a plan";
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
    const state = { view: null, show: "chat", holding: false, walking: null, changing: false, said: "", draft: "", session: null, filed: false, stream: null };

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
      if (v && typeof v === "object" && v.issue !== undefined) {
        state.view = v;
        state.said = "";
        draw();
      }
    }

    async function press(body) {
      try {
        take(await call("/act", body));
        state.holding = false;
        draw();
      } catch (e) {
        if (e === SIGNED_OUT) return;
        state.said = e.message;
        draw();
      }
    }

    // Withdraw, or saving a change the assistant proposed: the server
    // checks again, writes with the person's own token, and answers with the
    // page as it is now.
    async function walk(path, body) {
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

    async function say(text) {
      try {
        state.draft = "";
        take(await call("/say", { text }));
      } catch (e) {
        if (e === SIGNED_OUT) return;
        state.draft = text;
        state.said = e.message;
        draw();
      }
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
        meta.append(
          el("button", {
            class: "tk-log",
            type: "button",
            disabled: Boolean(v.lock),
            title: v.lock || "Post this to the ticket on GitHub as you",
            text: "Add to logbook",
            on: { click: () => press({ kind: "log", row: row.id }) },
          }),
        );
      }
      return el("div", { class: "tk-msg me" }, el("div", { class: "tk-who", text: row.who }), el("p", {}, linked(row.text, tickets)), meta);
    }

    // The assistant's answer, and each press it proposed as a button. The
    // button sends the same press a quick action would, and the server
    // checks it the same way.
    function reply(row) {
      return el("div", { class: "tk-msg them" }, el("div", { class: "tk-who", text: "Assistant" }), el("div", { class: "md tk-md" }, Markdown.render(row.text, { plain: (t) => linked(t, tickets) })), el("div", { class: "tk-meta" }, el("span", { text: when(row.at) })));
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
          on: { click: () => press(row.press) },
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
        buttons.append(el("button", { class: "tk-choice", type: "button", disabled: !plan.enabled, title: plan.why || null, text: ASK_PLAN, on: { click: () => press({ kind: "plan" }) } }));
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
          on: { click: () => walk("/change", { row: row.id }) },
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
          box.append(reply(row));
        } else if (row.kind === "propose") {
          box.append(proposed(row));
        } else if (row.kind === "edit") {
          box.append(edited(row, v));
        } else {
          box.append(bubble(row, v));
        }
      }
      if (v.assistant && v.assistant.thinking) {
        box.append(el("div", { class: "tk-thinking", role: "status", text: "The assistant is reading the ticket\u2026" }));
      }
      if (v.question) {
        const q = el("div", { class: "tk-question" }, el("p", { text: "A question waits for an answer." }));
        const choices = el("div", { class: "tk-choices" });
        for (const c of v.question.choices) {
          choices.append(el("button", { class: "tk-choice", type: "button", disabled: Boolean(v.question.why), text: c, on: { click: () => press({ kind: "answer", choice: c }) } }));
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
              walk("/withdraw", { reason: why });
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
                  } else press({ kind: a.kind });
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
                press({ kind: "hold", reason: reason.value });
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
        if (t) say(t);
      };
      text.addEventListener("keydown", (e) => {
        if (e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          send();
        }
      });
      box.append(el("div", { class: "tk-row" }, text, el("button", { type: "button", text: "Send", on: { click: send } })));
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

    function draw() {
      const v = state.view;
      if (!v) return;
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
      root.replaceChildren(head(v), switcher, el("div", { class: "tk-grid", "data-show": state.show }, chat(v), logbook(v)));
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

    function fail(message) {
      root.replaceChildren(el("p", { class: "tk-error", role: "alert", text: message }));
    }

    function begin() {
      call("")
        .then(take)
        .catch((e) => {
          if (e !== SIGNED_OUT) fail(e.message);
        });
    }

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
    });
  }
}
