// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right. Everything shown comes from the
// server's JSON for this ticket, over one event stream; a press is sent and
// then drawn from the server's answer, never from a guess. The server checks
// every press again, so a greyed button is a courtesy, not the rule.
//
// Text from GitHub or a person is set with textContent only, so a title or a
// comment that holds markup is shown as that text.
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

  // `text` with each #N a link to that ticket's page of this factory.
  function linked(text, factory) {
    const out = [];
    let last = 0;
    for (const m of String(text).matchAll(ISSUE)) {
      out.push(document.createTextNode(text.slice(last, m.index)));
      out.push(el("a", { href: "/" + encodeURIComponent(factory) + "/ticket/" + m[1], text: m[0] }));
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

  function start(deps) {
    const root = deps.root;
    const factory = root.dataset.factory;
    const issue = root.dataset.issue;
    const base = "/api/" + encodeURIComponent(factory) + "/ticket/" + encodeURIComponent(issue);
    const state = { view: null, show: "chat", holding: false, said: "", draft: "" };

    async function call(path, body) {
      const r = await deps.fetch(base + path, {
        method: body === undefined ? "GET" : "POST",
        headers: body === undefined ? {} : { "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
      let v = null;
      try {
        v = await r.json();
      } catch (_) {
        v = null;
      }
      if (!r.ok) throw new Error((v && v.error) || "The server answered " + r.status + ".");
      return v;
    }

    function take(v) {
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
        state.said = e.message;
        draw();
      }
    }

    async function say(text) {
      try {
        state.draft = "";
        take(await call("/say", { text }));
      } catch (e) {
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
      return el("div", { class: "tk-head" }, h1, el("span", { class: "tk-state", "data-tone": v.state.tone, text: v.state.says }));
    }

    function banners(v) {
      const out = [];
      if (v.lock) out.push(el("div", { class: "tk-banner lock", role: "status" }, el("b", { text: "Being worked on. " }), v.lock + " You can still talk here."));
      if (v.waits) out.push(el("div", { class: "tk-banner waits", role: "status" }, el("b", { text: "Waits. " }), linked(v.waits.text + " The logbook stays open.", factory)));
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
      return el("div", { class: "tk-msg me" }, el("div", { class: "tk-who", text: row.who }), el("p", {}, linked(row.text, factory)), meta);
    }

    // The assistant's answer, and each press it proposed as a button. The
    // button sends the same press a quick action would, and the server
    // checks it the same way.
    function reply(row) {
      return el("div", { class: "tk-msg them" }, el("div", { class: "tk-who", text: "Assistant" }), el("p", {}, linked(row.text, factory)), el("div", { class: "tk-meta" }, el("span", { text: when(row.at) })));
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

    function thread(v) {
      const box = el("div", { class: "tk-thread", "aria-live": "polite" });
      if (!v.chat.length && !v.question) {
        const ask = v.assistant && v.assistant.on ? " Ask the assistant anything about it." : "";
        box.append(el("p", { class: "tk-empty", text: "Only you see this chat." + ask + " Write a note, then press \"Add to logbook\" on it to post it to #" + v.issue + " as you." }));
      }
      for (const row of v.chat) {
        if (row.kind === "line") {
          box.append(el("div", { class: "tk-ev" }, linked(row.text, factory), row.logged ? " · in the logbook" : "", " · " + when(row.at)));
        } else if (row.kind === "assistant") {
          box.append(reply(row));
        } else if (row.kind === "propose") {
          box.append(proposed(row));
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

    function compose(v) {
      const box = el("div", { class: "tk-compose" });
      if (v.actions.length) {
        const quick = el("div", { class: "tk-quick", role: "toolbar", "aria-label": "Actions on #" + v.issue });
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
                    draw();
                  } else press({ kind: a.kind });
                },
              },
            }),
          );
        }
        box.append(quick);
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
      const text = el("textarea", { rows: 1, placeholder: "Message about #" + v.issue, "aria-label": "Message about #" + v.issue });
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
        list.append(el("li", {}, el("div", { class: "tk-line1" }, who, at), e.text ? el("p", {}, linked(e.text, factory)) : ""));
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
      if (focused === "TEXTAREA") root.querySelector(".tk-row textarea").focus();
      if (state.holding) root.querySelector(".tk-reason input").focus();
    }

    function fail(message) {
      root.replaceChildren(el("p", { class: "tk-error", role: "alert", text: message }));
    }

    call("")
      .then(take)
      .catch((e) => fail(e.message));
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

  return { start };
})();

if (typeof document !== "undefined") {
  const root = document.getElementById("ticket");
  if (root && root.dataset.factory) {
    Ticket.start({ root, fetch: window.fetch.bind(window), EventSource: window.EventSource });
  }
}
