// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right, its head and its progress line
// above. The server renders the head, the progress line and the logbook
// (src/ticket_parts.rs) and the page's skeleton (ticket.html); its one
// event stream sends each of them as HTML in an event named after it,
// only when it changed, and the page puts it in place with `Swap.part`.
// The chat is still drawn here, from the JSON the stream sends as
// `ticket`; a press is sent and then drawn from the server's answer,
// never from a guess. The server checks every press again, so a greyed
// button is a courtesy, not the rule.
//
// What the page adds to the server's parts is behaviour: times said
// against its own clock and time zone, hiding the status box, and the
// switch between chat and logbook on a phone.
//
// Text from GitHub or a person is set with textContent only, so a title or a
// comment that holds markup is shown as that text. The assistant's answers
// are Markdown, which the server renders: they come as `html`, put in place
// as they are, and the page renders no Markdown itself.
//
// In the ticket wizard's frame (`data-frame="1"`) the page holds no cookie
// sign-in. The wizard's page that frames it posts it the frame's session,
// from the one origin `data-parent` names; the page keeps it in memory,
// sends it as a header. Both forms follow the ticket with a `fetch` stream
// (stream.js), since EventSource sends no header.
//
// The page names its API (`data-api`) and where a ticket of the same factory
// is (`data-tickets`, a number follows), so one script serves the chat site
// and the factory's own site, where both live under `/host/`.
"use strict";

const Ticket = (() => {
  const GITHUB = /^https:\/\/github\.com\/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+\/(issues|pull)\/[0-9]+(#[A-Za-z0-9_-]+)?$/;

  // Elements, the #N linker and time-ago come from kit.js, loaded first.
  const { el, ago } = Kit;

  // `text` with each #N a link to that ticket's page of this factory, at
  // `tickets` followed by the number.
  function linked(text, tickets) {
    return Kit.linked(text, (n, label) => el("a", { href: tickets + n, text: label }));
  }

  function when(at) {
    if (typeof at !== "number") return "";
    const d = new Date(at * 1000);
    const today = new Date();
    const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
    if (d.toDateString() === today.toDateString()) return time;
    return d.toLocaleDateString([], { day: "numeric", month: "short" }) + " " + time;
  }

  // ---- times and the status box ----
  //
  // The server leaves times for the page to say against its own clock:
  // `data-when` a moment, `data-took` a length, `.tk-live` a time that keeps
  // counting, so "this step 18 min" moves between answers.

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

  // Each time in `within` said against the clock now.
  function retime(within, now) {
    for (const b of within.querySelectorAll(".tk-live")) {
      const at = Number(b.dataset.at);
      b.textContent = b.dataset.kind === "ago" ? ago(at, now) : took(now - at);
    }
    for (const t of within.querySelectorAll("[data-took]")) t.textContent = took(Number(t.dataset.took));
    for (const t of within.querySelectorAll("[data-when]")) t.textContent = when(Number(t.dataset.when));
  }

  // The parts the server renders, each sent as an event of its name.
  const PARTS = ["head", "progress", "logbook"];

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

    // A press, posted; the answer is the page's view.
    async function call(path, body) {
      const headers = { "content-type": "application/json" };
      const init = { method: "POST", headers, body: JSON.stringify(body) };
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
        restore();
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
      return el("div", { class: "tk-msg them" }, el("div", { class: "tk-who", text: "Assistant" }), el("div", { class: "md tk-md" }, Swap.nodes(row.html)), meta);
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
        { class: "tk-pane tk-chat", "data-chat": "", "aria-label": "Your chat" },
        el("div", { class: "tk-ph" }, el("h2", { text: "Your chat about #" + v.issue }), el("span", { text: "only you see this" })),
        banners(v),
        thread(v),
        compose(v),
      );
    }

    // The chat, drawn again from the view; where the person was in it and
    // what they were typing stay.
    function draw() {
      const v = state.view;
      if (!v) return;
      if (v.partial === true) root.setAttribute("aria-busy", "true");
      else root.removeAttribute("aria-busy");
      const old = root.querySelector(".tk-thread");
      const atEnd = !old || old.scrollTop + old.clientHeight >= old.scrollHeight - 8;
      const focused = document.activeElement && root.contains(document.activeElement) ? document.activeElement.tagName : null;
      const pane = root.querySelector("[data-chat]");
      if (!pane) return;
      pane.replaceWith(chat(v));
      if (state.pending) {
        for (const b of root.querySelectorAll(".tk-chat button")) {
          b.disabled = true;
          if (b.textContent === state.pending) b.setAttribute("aria-busy", "true");
        }
      }
      const now = root.querySelector(".tk-thread");
      if (now && atEnd) now.scrollTop = now.scrollHeight;
      framed(root.querySelector("[data-chat]"));
      if (focused === "TEXTAREA") root.querySelector(".tk-row textarea").focus();
      if (state.holding) root.querySelector(".tk-reason input").focus();
      else if (state.walking && root.querySelector(".tk-walk input")) root.querySelector(".tk-walk input").focus();
    }

    // A link followed inside the frame would leave its session behind, and
    // no other page lets itself be framed: each opens in a tab of its own.
    function framed(within) {
      if (!frame || !within) return;
      for (const a of within.querySelectorAll("a")) {
        a.target = "_blank";
        a.rel = "noopener noreferrer";
      }
    }

    // A part the server rendered, put in place, with the page's behaviour
    // on it. A part from a first view never replaces one a full view drew
    // (`Swap.part` keeps it).
    function swap(name, html) {
      restore();
      const fresh = Swap.part(root, name, html);
      if (!fresh) return;
      retime(fresh, clock());
      framed(fresh);
      if (name === "progress") {
        const detail = fresh.querySelector(".tk-detail");
        const button = fresh.querySelector(".tk-hide");
        if (detail && button) showStatus(detail, button, !state.statusHidden);
        placeBox(root, narrow());
      }
      if (name === "logbook") {
        const tab = root.querySelector('.tk-switch [data-show="logbook"]');
        if (tab) tab.textContent = "Logbook (" + (Number(fresh.dataset.count) || 0) + ")";
      }
    }

    // The switch between chat and logbook, which shows on a phone. It is
    // the server's skeleton, never drawn again.
    function show(which) {
      state.show = which;
      const grid = root.querySelector(".tk-grid");
      if (grid) grid.dataset.show = which;
      for (const b of root.querySelectorAll(".tk-switch [data-show]")) b.setAttribute("aria-selected", String(b.dataset.show === which));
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

    // A failure takes the page's place; the page's nodes are kept, and the
    // next view or part puts them back.
    let kept = null;
    function fail(message) {
      root.removeAttribute("aria-busy");
      if (!kept) kept = [...root.childNodes];
      root.replaceChildren(el("p", { class: "tk-error", role: "alert", text: message }));
    }
    function restore() {
      if (!kept || (frame && !state.session)) return;
      root.replaceChildren(...kept);
      kept = null;
    }

    // The session ended: in the frame the wizard's page shows its sign-in,
    // and this page keeps nothing of it.
    function signedOut() {
      state.session = null;
      if (state.stream) state.stream.abort();
      state.stream = null;
      if (frame) deps.parent.postMessage({ signed_out: true }, parent);
      fail(SIGNED_OUT.message);
    }

    // What a refused answer says, from its JSON or its status.
    async function why(r) {
      try {
        const v = await r.json();
        if (v && typeof v.error === "string") return v.error;
      } catch (_) {
        // Not JSON: the status says it.
      }
      return "The server answered " + r.status + ".";
    }

    // Reads the ticket's stream, and opens it again when it ends. The
    // server sends each part as HTML in an event of its name and the chat's
    // JSON as `ticket`, the first view at once, and `failed` when it could
    // not build the first. A refusal (sign in,
    // no such ticket) is shown and ends the following; a server or network
    // failure is tried again, slower each time.
    async function follow() {
      const ctl = new AbortController();
      state.stream = ctl;
      const live = () => state.stream === ctl;
      let pause = 1000;
      while (live() && (!frame || state.session)) {
        const init = { cache: "no-store", signal: ctl.signal };
        if (frame) {
          init.headers = { "X-Industry-Session": state.session };
          init.credentials = "omit";
        }
        let r = null;
        try {
          r = await deps.fetch(base + "/events" + q, init);
        } catch (_) {
          r = null;
        }
        if (!live()) return;
        if (frame && r && r.status === 401) return signedOut();
        if (r && r.ok && r.body) {
          if ((await Stream.read(r.body, "\n\n", live, onEvent)) === "stop") return;
          pause = 1000;
        } else {
          if (r && !r.ok && r.status < 500) {
            state.stream = null;
            return fail(await why(r));
          }
          if (r && !r.ok && !state.view) fail(await why(r));
          pause = Math.min(pause * 2, 30000);
        }
        await new Promise((done) => setTimeout(done, pause));
      }
    }

    function onEvent(record) {
      const { name, data } = Stream.event(record);
      if (name === "signed_out") {
        signedOut();
        return "stop";
      }
      let v = null;
      try {
        v = JSON.parse(data);
      } catch (_) {
        // A line that does not read changes nothing.
        return null;
      }
      if (PARTS.includes(name)) {
        if (typeof v === "string" && !(frame && !state.session)) swap(name, v);
      } else if (name === "ticket") take(v);
      else if (name === "failed" && !state.view) fail((v && v.error) || "The ticket could not be read.");
      return null;
    }

    // The skeleton is the server's (ticket.html); its switch and the status
    // box's button are the page's behaviour.
    for (const b of root.querySelectorAll(".tk-switch [data-show]")) b.addEventListener("click", () => show(b.dataset.show));
    root.addEventListener("click", (e) => {
      const hide = e.target instanceof Element ? e.target.closest(".tk-hide") : null;
      if (hide && root.contains(hide)) toggleStatus();
    });
    if (!frame) {
      follow();
      return { state, press, say };
    }

    // ---- in the wizard's frame ----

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
      if (first) follow();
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
