// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right, its head and its progress line
// above. The server renders every part of it (src/ticket_parts.rs) and the
// page's skeleton (ticket.html); its one event stream sends each part as
// HTML in an event named after it, only when it changed, and the page puts
// it in place with `Swap.part`. A press is sent and then drawn from the
// parts the server answers with, never from a guess. The server checks
// every press again, so a greyed button is a courtesy, not the rule.
//
// What the page adds to the server's parts is behaviour: times said
// against its own clock and time zone, hiding the status box, the switch
// between chat and logbook on a phone, and in the chat which form is open,
// what the person is typing, the press on its way and the "Add to logbook"
// dialog. The chat holds every form it may show, hidden, and the page shows
// the one the person opened. Its buttons say what they do in data
// attributes (see src/ticket_parts.rs). The page renders no Markdown and
// builds no markup from data: text it sets itself is set as text.
//
// In the ticket wizard's frame (`data-frame="1"`) the page holds no cookie
// sign-in. The wizard's page that frames it posts it the frame's session,
// from the one origin `data-parent` names; the page keeps it in memory,
// sends it as a header. Both forms follow the ticket with a `fetch` stream
// (stream.js), since EventSource sends no header.
//
// The page names its API (`data-api`), so one script serves the chat site
// and the factory's host site.

import { Kit } from "./kit.js";
import { Stream } from "./stream.js";
import { Swap } from "./swap.js";

export const Ticket = (() => {
  // Elements and time-ago come from kit.js, loaded first.
  const { el, ago } = Kit;

  // A file's size in plain units, as the server writes it on a chip.
  /** @param {number} bytes */
  function size(bytes) {
    if (bytes < 1024) return bytes + " B";
    if (bytes < 1024 * 1024) return Math.ceil(bytes / 1024) + " KB";
    return (bytes / (1024 * 1024)).toFixed(1) + " MB";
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

  // Whether the box is hidden, kept in their browser across tickets and
  // reloads. It starts hidden: only a person who showed it sees it, and
  // storage that cannot be read hides it.
  const HIDE_KEY = "tehas.ticket.status-hidden";
  function readHidden(local) {
    try {
      return !local || local.getItem(HIDE_KEY) !== "0";
    } catch (_) {
      return true;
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
  const PARTS = ["head", "progress", "chat", "logbook"];

  const SEND = "Send";
  const WITHDRAW = "Withdraw";
  // What a refused call throws once the frame's session ended: the page
  // says so already, and nothing draws over it.
  const SIGNED_OUT = new Error("Signed out. Sign in again in the wizard.");

  function start(deps) {
    const root = deps.root;
    const factory = root.dataset.factory;
    const issue = root.dataset.issue;
    const base = root.dataset.api || "/api/" + encodeURIComponent(factory) + "/ticket/" + encodeURIComponent(issue);
    const frame = root.dataset.frame === "1";
    const parent = root.dataset.parent || "";
    const q = frame ? "?frame=1" : "";
    // `chat` is the chat part as the server last rendered it, drawn again
    // with the page's state on it; `open` the form the person opened:
    // "hold", "withdraw" or "change".
    const state = { shown: false, chat: null, show: "chat", open: null, said: "", draft: "", session: null, filed: false, stream: null, statusHidden: readHidden(deps.local), pending: null, files: /** @type {File[]} */ ([]) };
    // The page's clock, in seconds; a test may stand in for it.
    const clock = deps.now || (() => Math.floor(Date.now() / 1000));
    const narrow = () => typeof window !== "undefined" && window.matchMedia && window.matchMedia("(max-width: 700px)").matches;
    if (typeof window !== "undefined") {
      window.addEventListener("resize", () => placeBox(root, narrow()));
      setInterval(() => retime(root, clock()), 30000);
    }

    // A press, posted; the answer is the page's view, with its parts.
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

    // The parts a press answered with, put in place.
    function take(v) {
      const parts = v && typeof v.parts === "object" ? v.parts : null;
      if (!parts) return;
      state.said = "";
      for (const name of PARTS) if (typeof parts[name] === "string") swap(name, parts[name]);
    }

    // One press at a time. While it is on its way the chat's buttons grey
    // out and the one pressed, named by its label, turns. It lives in the
    // state, so a fresh chat from the stream is drawn the same way.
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
          const v = await call("/act", body);
          if (state.open === "hold") state.open = null;
          take(v);
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.said = e.message;
        }
      });
    }

    // Withdraw, or saving a change the assistant proposed: the server
    // checks again, writes with the person's own token, and answers with the
    // page as it is now.
    function walk(path, body, label) {
      return pending(label, async () => {
        try {
          const v = await call(path, body);
          state.open = null;
          take(v);
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.said = e.message;
        }
      });
    }

    // A file's bytes as base64, by the browser's own reader.
    function base64(file) {
      return new Promise((resolve, reject) => {
        const r = new FileReader();
        r.onload = () => {
          const url = String(r.result || "");
          resolve(url.slice(url.indexOf(",") + 1));
        };
        r.onerror = () => reject(new Error(file.name + " could not be read."));
        r.readAsDataURL(file);
      });
    }

    function say(text) {
      return pending(SEND, async () => {
        // The text and the files stay in the box, locked, until the server
        // has them: on a failure they are still there to send again.
        try {
          const files = [];
          for (const f of state.files) files.push({ name: f.name, data: await base64(f) });
          const v = await call("/say", files.length ? { text, files } : { text });
          state.draft = "";
          state.files = [];
          take(v);
        } catch (e) {
          if (e === SIGNED_OUT) return;
          state.said = e.message;
        }
      });
    }

    // Opens a form of the chat, or closes it with null. "Change it" asks in
    // the chat: the person says what to change, and the assistant shows the
    // whole new title and text to save.
    function open(which) {
      state.open = which;
      draw();
      const at = which === "change" ? root.querySelector(".tk-row textarea") : root.querySelector('.tk-chat [data-form="' + which + '"] input');
      if (at) at.focus();
    }

    // "Add to logbook": the message in a dialog to read and edit before it
    // posts, so the person can say why above an answer of the assistant. The
    // dialog lives outside the page's parts: a fresh chat from the stream
    // redraws the chat, not what the person is writing.
    function openLog(row, original, mine) {
      const text = el("textarea", { class: "tk-dlg-text", rows: 12, "aria-label": "The comment to post" });
      text.value = original;
      const said = el("p", { class: "tk-said", role: "alert" });
      const post = el("button", { type: "submit", text: "Post to #" + issue });
      const cancel = el("button", { type: "button", class: "quiet", text: "Cancel" });
      const note = mine
        ? "It posts to #" + issue + " on GitHub as you."
        : "These are the assistant's words. Add yours above them or change them: it posts to #" + issue + " on GitHub as you.";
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
          take(await call("/act", { kind: "log", row, text: text.value }));
          close();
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

    // The chat, put in place again from what the server last rendered, with
    // the page's state on it; where the person was in it and what they were
    // typing stay.
    function draw() {
      if (state.chat === null) return;
      const old = root.querySelector(".tk-thread");
      const atEnd = !old || old.scrollTop + old.clientHeight >= old.scrollHeight - 8;
      const focused = document.activeElement && root.contains(document.activeElement) ? document.activeElement.tagName : null;
      const pane = Swap.part(root, "chat", state.chat);
      if (!pane) return;
      retime(pane, clock());
      framed(pane);
      // A form the workshop does not offer now is not there to open.
      if (state.open && !pane.querySelector('[data-form="' + state.open + '"]')) state.open = null;
      const forms = /** @type {NodeListOf<HTMLElement>} */ (pane.querySelectorAll("[data-form]"));
      for (const f of forms) f.hidden = f.dataset.form !== state.open;
      const opening = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-opening"));
      if (opening) opening.hidden = !state.filed;
      const empty = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-empty"));
      if (empty) empty.hidden = state.filed;
      const box = /** @type {HTMLTextAreaElement | null} */ (pane.querySelector(".tk-row textarea"));
      if (box) {
        const asks = state.open === "change" && box.dataset.change ? box.dataset.change : box.dataset.ask;
        box.placeholder = asks;
        box.setAttribute("aria-label", asks);
        box.value = state.draft;
      }
      drawFiles(pane);
      const said = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-said"));
      if (said) {
        said.textContent = state.said;
        said.hidden = !state.said;
      }
      if (state.pending) {
        for (const b of pane.querySelectorAll("button")) {
          b.disabled = true;
          if (b.textContent === state.pending) b.setAttribute("aria-busy", "true");
        }
        const input = /** @type {HTMLInputElement | null} */ (pane.querySelector(".tk-file-input"));
        if (input) input.disabled = true;
        // Read only, not disabled: the box keeps its focus and its text.
        if (box) {
          box.readOnly = true;
          if (state.pending === SEND) box.setAttribute("aria-busy", "true");
        }
      }
      const thread = pane.querySelector(".tk-thread");
      if (thread && atEnd) thread.scrollTop = thread.scrollHeight;
      if (focused === "TEXTAREA" && box) box.focus();
      const input = state.open && state.open !== "change" ? pane.querySelector('[data-form="' + state.open + '"] input') : null;
      if (input) /** @type {HTMLInputElement} */ (input).focus();
    }

    // The files chosen for the next message, each with its size and a
    // button that takes it off.
    function drawFiles(pane) {
      const list = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-files"));
      if (!list) return;
      list.replaceChildren(
        ...state.files.map((f, i) =>
          el("li", {}, el("span", { class: "tk-chip-name", text: f.name }), el("span", { class: "tk-chip-size", text: size(f.size) }), el("button", { type: "button", "data-unattach": String(i), "aria-label": "Take off " + f.name, text: "×" })),
        ),
      );
      list.hidden = state.files.length === 0;
    }

    // Files chosen, dropped or pasted: each checked as the server will
    // check it, so a refusal comes before the upload.
    function attach(list) {
      const input = /** @type {HTMLInputElement | null} */ (root.querySelector(".tk-file-input"));
      if (!input || state.pending) return;
      const accept = input.accept.split(",");
      const max = Number(input.dataset.max);
      const count = Number(input.dataset.count);
      const total = Number(input.dataset.total);
      const refused = [];
      for (const f of Array.from(list)) {
        const dot = f.name.lastIndexOf(".");
        const ext = dot >= 0 ? f.name.slice(dot).toLowerCase() : "";
        const sum = state.files.reduce((n, g) => n + g.size, 0) + f.size;
        if (!accept.includes(ext)) refused.push(f.name + ": this kind of file is not taken.");
        else if (f.size > max) refused.push(f.name + ": a file is at most " + size(max) + ".");
        else if (state.files.length >= count) refused.push("At most " + count + " files on one message.");
        else if (sum > total) refused.push("The files of one message are at most " + size(total) + ".");
        else state.files.push(f);
      }
      state.said = refused.join(" ");
      draw();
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

    // Whether the page still waits for a part of a full view.
    function busy() {
      if (root.querySelector("[data-part][data-partial]")) root.setAttribute("aria-busy", "true");
      else root.removeAttribute("aria-busy");
    }

    // A part the server rendered, put in place, with the page's behaviour
    // on it. A part from a first view never replaces one a full view drew
    // (`Swap.part` keeps it).
    function swap(name, html) {
      // Once signed out in the frame, nothing more is drawn over that.
      if (frame && !state.session) return;
      restore();
      if (name === "chat") {
        const fresh = Swap.nodes(html).firstElementChild;
        const old = root.querySelector('[data-part="chat"]');
        if (fresh && fresh.hasAttribute("data-partial") && old && !old.hasAttribute("data-partial")) return;
        state.chat = html;
        state.shown = true;
        draw();
        busy();
        return;
      }
      const fresh = Swap.part(root, name, html);
      if (!fresh) return;
      state.shown = true;
      busy();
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
    // next part puts them back.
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
    // server sends each part as HTML in an event of its name, the first
    // view at once, and `failed` when it could not build the first. A
    // refusal (sign in, no such ticket) is shown and ends the following; a
    // server or network failure is tried again, slower each time.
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
          if (r && !r.ok && !state.shown) fail(await why(r));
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
        if (typeof v === "string") swap(name, v);
      } else if (name === "failed" && !state.shown) fail((v && v.error) || "The ticket could not be read.");
      return null;
    }

    function send() {
      const box = root.querySelector(".tk-row textarea");
      const t = box ? box.value.trim() : "";
      if ((t || state.files.length) && !state.pending) say(t);
    }

    // What a button of the chat does, from its data attributes.
    function clicked(b) {
      const d = b.dataset;
      if (d.press !== undefined) {
        let body = null;
        try {
          body = JSON.parse(d.press);
        } catch (_) {
          return;
        }
        press(body, b.textContent);
      } else if (d.open !== undefined) open(d.open);
      else if (d.close !== undefined) open(null);
      else if (d.send !== undefined) send();
      else if (d.attach !== undefined) {
        const input = /** @type {HTMLInputElement | null} */ (root.querySelector(".tk-file-input"));
        if (input) input.click();
      } else if (d.unattach !== undefined) {
        state.files.splice(Number(d.unattach), 1);
        draw();
      }
      else if (d.save !== undefined) walk("/change", { row: Number(d.save) }, b.textContent);
      else if (d.log !== undefined) openLog(Number(d.log), d.text || "", d.mine !== undefined);
    }

    function submitted(form) {
      const input = form.querySelector("input");
      const reason = input ? input.value : "";
      if (form.dataset.form === "hold") press({ kind: "hold", reason }, "Hold");
      else if (form.dataset.form === "withdraw") {
        if (!reason.trim()) {
          state.said = "Say why you withdraw it.";
          draw();
          return;
        }
        walk("/withdraw", { reason: reason.trim() }, WITHDRAW);
      }
    }

    // The skeleton is the server's (ticket.html); its switch, the status
    // box's button and the chat's buttons and forms are the page's
    // behaviour, on whichever part is in place now.
    for (const b of root.querySelectorAll(".tk-switch [data-show]")) b.addEventListener("click", () => show(b.dataset.show));
    const inChat = (e, sel) => {
      const t = e.target instanceof Element ? e.target.closest(sel) : null;
      return t && root.contains(t) && t.closest(".tk-chat") ? t : null;
    };
    root.addEventListener("click", (e) => {
      const hide = e.target instanceof Element ? e.target.closest(".tk-hide") : null;
      if (hide && root.contains(hide)) return toggleStatus();
      const b = inChat(e, "button");
      if (b && !b.disabled && b.type !== "submit") clicked(b);
    });
    root.addEventListener("submit", (e) => {
      const form = inChat(e, "form[data-form]");
      if (!form) return;
      e.preventDefault();
      if (!state.pending) submitted(form);
    });
    root.addEventListener("input", (e) => {
      if (inChat(e, ".tk-row textarea")) state.draft = e.target.value;
    });
    root.addEventListener("change", (e) => {
      const input = /** @type {HTMLInputElement | null} */ (inChat(e, ".tk-file-input"));
      if (!input || !input.files) return;
      attach(input.files);
      input.value = "";
    });
    // Files dropped on the chat, or pasted into its box, as if chosen.
    root.addEventListener("dragover", (e) => {
      if (inChat(e, ".tk-chat") && root.querySelector(".tk-file-input")) e.preventDefault();
    });
    root.addEventListener("drop", (e) => {
      if (!inChat(e, ".tk-chat") || !e.dataTransfer || !e.dataTransfer.files.length) return;
      e.preventDefault();
      attach(e.dataTransfer.files);
    });
    root.addEventListener("paste", (e) => {
      if (inChat(e, ".tk-row textarea") && e.clipboardData && e.clipboardData.files.length && root.querySelector(".tk-file-input")) {
        e.preventDefault();
        attach(e.clipboardData.files);
      }
    });
    root.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && inChat(e, ".tk-row textarea")) {
        e.preventDefault();
        send();
      }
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
      if (data.filed === true) {
        state.filed = true;
        draw();
      }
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
