// The ticket page in Solid. The server renders every part of the page
// (src/ticket_parts.rs) and its skeleton (ticket.html); its one event
// stream, followed with the kit's stream, sends each part as HTML in an
// event named after it, only when it changed, and the page puts it in place
// with `Swap.part`. What the page
// adds is its own state, in one store: which form of the chat is open, what
// the person is typing and the files they chose, the press on its way, what
// a refusal said, the status box and the switch between chat and logbook. A
// press is an action that shows its busy sign at once and draws only the
// parts the server answers with, never a guess. The server checks every
// press again, so a greyed button is a courtesy, not the rule.
//
// The parts the page makes itself (the chosen files, the "Add to logbook"
// dialog, a failure's line) are drawn here in Solid, their text bound as
// text. The page renders no Markdown itself.
import {
  For,
  action,
  createEffect,
  createOptimistic,
  createRoot,
  createSignal,
  createStore,
  flush,
  html,
  onCleanup,
  render,
} from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { resetPage } from "../../../vendor/tehas/host/fun/kit/state.js";
import { stream } from "../../../vendor/tehas/host/fun/kit/stream.js";
import { Kit } from "./kit.js";
import { Swap } from "./swap.js";
import { HIDE_KEY, PARTS, SEND, WITHDRAW, isOrigin, refusal, size, takeFiles, took, when } from "./industry-ticket.model.js";
import { useSession } from "./industry-ticket.state.js";
import { SIGNED_OUT, call, events, pressBody } from "./industry-ticket.wire.js";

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

// The server leaves times for the page to say against its own clock:
// `data-when` a moment, `data-took` a length, `.tk-live` a time that keeps
// counting, so "this step 18 min" moves between answers.
function retime(within, now) {
  for (const b of within.querySelectorAll(".tk-live")) {
    const at = Number(b.dataset.at);
    b.textContent = b.dataset.kind === "ago" ? Kit.ago(at, now) : took(now - at);
  }
  for (const t of within.querySelectorAll("[data-took]")) t.textContent = took(Number(t.dataset.took));
  for (const t of within.querySelectorAll("[data-when]")) t.textContent = when(Number(t.dataset.when), Date.now());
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

/**
 * The page on `deps.root`, in a Solid root of its own for the page's life.
 * `stop` disposes it, its stream with it.
 */
export function start(deps) {
  // The page's state starts anew with each start.
  resetPage();
  return createRoot((stop) => ({ ...page(deps), stop }));
}

function page(deps) {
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
  const [s, set] = createStore({
    shown: false,
    chat: /** @type {string | null} */ (null),
    show: "chat",
    open: /** @type {string | null} */ (null),
    said: "",
    draft: "",
    filed: false,
    statusHidden: readHidden(deps.local),
    files: /** @type {File[]} */ ([]),
  });
  // One press at a time. While it is on its way the chat's buttons grey
  // out and the one pressed, named by its label, turns.
  const [pending, setPending] = createOptimistic(/** @type {string | null} */ (null));
  // The frame's session, which every request reads (industry-ticket.wire.js).
  const session = useSession();
  const signedIn = () => session.state.id !== "";
  // Not drawn: the disposer of the stream's root while the page follows
  // it, and the page's nodes while a failure stands in their place.
  let following = null;
  let kept = null;
  // The page's clock, in seconds; a test may stand in for it.
  const clock = deps.now || (() => Math.floor(Date.now() / 1000));
  const narrow = () => typeof window !== "undefined" && window.matchMedia && window.matchMedia("(max-width: 700px)").matches;
  if (typeof window !== "undefined") {
    const onResize = () => placeBox(root, narrow());
    window.addEventListener("resize", onResize);
    const ticking = setInterval(() => retime(root, clock()), 30000);
    onCleanup(() => {
      window.removeEventListener("resize", onResize);
      clearInterval(ticking);
    });
  }
  onCleanup(() => unfollow());

  const post = (path, body) => call(base + path + q, frame, session.state.id, body, signedOut);

  // The parts a press answered with, put in place.
  function take(v) {
    const parts = v && typeof v.parts === "object" ? v.parts : null;
    if (!parts) return;
    set((d) => {
      d.said = "";
    });
    for (const name of PARTS) if (typeof parts[name] === "string") part(name, parts[name]);
  }

  // A press of the chat: `after` closes the open form when the server took
  // it ("hold" closes only the hold form).
  const pressing = action(async function* (/** @type {string} */ label, /** @type {string} */ path, /** @type {import("./industry-ticket.wire.js").PressBody} */ body, /** @type {true | "hold"} */ after) {
    setPending(label);
    try {
      const v = yield post(path, body);
      if (after === true || (after === "hold" && s.open === "hold")) {
        set((d) => {
          d.open = null;
        });
      }
      take(v);
    } catch (e) {
      if (e === SIGNED_OUT) return;
      set((d) => {
        d.said = e.message;
      });
    }
  });
  const press = (body, label) => go(() => pressing(label, "/act", body, "hold"));
  // Withdraw, or saving a change the assistant proposed: the server checks
  // again, writes with the person's own token, and answers with the page
  // as it is now.
  const walk = (path, body, label) => go(() => pressing(label, path, body, true));

  // The text and the files stay in the box, locked, until the server has
  // them: on a failure they are still there to send again.
  const saying = action(async function* (text) {
    setPending(SEND);
    try {
      const files = [];
      for (const f of s.files) files.push({ name: f.name, data: yield base64(f) });
      const v = yield post("/say", files.length ? { text, files } : { text });
      set((d) => {
        d.draft = "";
        d.files = [];
      });
      take(v);
    } catch (e) {
      if (e === SIGNED_OUT) return;
      set((d) => {
        d.said = e.message;
      });
    }
  });
  const say = (text) => go(() => saying(text));

  // One press at a time, and its busy sign shows before the next event is
  // handled.
  function go(start) {
    if (pending()) return;
    // What the person typed lands first, so the press does not hold it.
    flush();
    const p = start();
    flush();
    return p;
  }

  // Opens a form of the chat, or closes it with null. "Change it" asks in
  // the chat: the person says what to change, and the assistant shows the
  // whole new title and text to save.
  function open(which) {
    set((d) => {
      d.open = which;
    });
    flush();
    const at = which === "change" ? root.querySelector(".tk-row textarea") : root.querySelector('.tk-chat [data-form="' + which + '"] input');
    if (at) at.focus();
  }

  // The files chosen for the next message, each with its size and a button
  // that takes it off. Drawn once; each chat drawn again takes this list in
  // place of the server's empty one.
  const shelf = document.createElement("div");
  render(
    () => html`<ul class="tk-files" aria-label="Files to send" hidden=${() => s.files.length === 0}><${For} each=${() => s.files}>${(f, i) =>
      html`<li><span class="tk-chip-name">${f.name}</span><span class="tk-chip-size">${size(f.size)}</span><button
          type="button"
          data-unattach=${() => String(i())}
          aria-label=${"Take off " + f.name}
          disabled=${() => Boolean(pending())}
        >×</button></li>`}<//></ul>`,
    shelf,
  );
  const files = shelf.firstElementChild;

  // "Add to logbook": the message in a dialog to read and edit before it
  // posts, so the person can say why above an answer of the assistant. The
  // dialog lives outside the page's parts: a fresh chat from the stream
  // redraws the chat, not what the person is writing.
  function openLog(row, original, mine) {
    const host = document.createElement("div");
    (root.ownerDocument || document).body.append(host);
    let dispose = () => {};
    let closed = false;
    const close = () => {
      if (closed) return;
      closed = true;
      const dlg = host.querySelector("dialog");
      if (dlg && dlg.open) dlg.close();
      dispose();
      host.remove();
    };
    dispose = render(() => LogDialog({ row, original, mine, close }), host);
    const dlg = /** @type {HTMLDialogElement} */ (host.querySelector("dialog"));
    if (typeof dlg.showModal === "function") dlg.showModal();
    else dlg.setAttribute("open", "");
    const text = /** @type {HTMLTextAreaElement} */ (dlg.querySelector("textarea"));
    text.focus();
    text.setSelectionRange(0, 0);
    text.scrollTop = 0;
  }

  function LogDialog(props) {
    const [said, setSaid] = createSignal("");
    const [posting, setPosting] = createOptimistic(false);
    /** @type {HTMLTextAreaElement} */
    let text;
    const note = props.mine
      ? "It posts to #" + issue + " on GitHub as you."
      : "These are the assistant's words. Add yours above them or change them: it posts to #" + issue + " on GitHub as you.";
    // True when the comment is posted, or the session ended: the dialog
    // closes then.
    const posted = action(async function* () {
      setPosting(true);
      try {
        take(yield post("/act", { kind: "log", row: props.row, text: text.value }));
        return true;
      } catch (e) {
        if (e === SIGNED_OUT) return true;
        setSaid(e.message);
        return false;
      }
    });
    const onSubmit = async (ev) => {
      ev.preventDefault();
      if (!text.value.trim()) {
        setSaid("There is nothing to add to the logbook.");
        return;
      }
      setSaid("");
      const p = posted();
      flush();
      if (await p) props.close();
    };
    return html`<dialog class="tk-dlg" aria-label="Add to logbook" onClose=${(e) => props.close(e)}><form
        class="tk-dlg-form"
        onSubmit=${onSubmit}
      ><h2>Add to logbook</h2><p class="tk-hint">${note}</p><textarea
          class="tk-dlg-text"
          rows="12"
          aria-label="The comment to post"
          ref=${(e) => {
            text = e;
            e.value = props.original;
          }}
        ></textarea><p class="tk-said" role="alert">${said}</p><div class="tk-dlg-row"><button
            type="button"
            class="quiet"
            onClick=${(e) => props.close(e)}
          >Cancel</button><button
            type="submit"
            disabled=${posting}
            aria-busy=${() => (posting() ? "true" : undefined)}
          >Post to #${issue}</button></div></form></dialog>`;
  }

  // The chat, put in place again from what the server last rendered, with
  // the page's state on it; where the person was in it and what they were
  // typing stay.
  function draw() {
    if (s.chat === null) return;
    const old = root.querySelector(".tk-thread");
    const atEnd = !old || old.scrollTop + old.clientHeight >= old.scrollHeight - 8;
    const focused = document.activeElement && root.contains(document.activeElement) ? document.activeElement.tagName : null;
    const pane = Swap.part(root, "chat", s.chat);
    if (!pane) return;
    retime(pane, clock());
    framed(pane);
    // A form the workshop does not offer now is not there to open.
    const open = s.open && pane.querySelector('[data-form="' + s.open + '"]') ? s.open : null;
    if (open !== s.open) {
      set((d) => {
        d.open = null;
      });
    }
    const forms = /** @type {NodeListOf<HTMLElement>} */ (pane.querySelectorAll("[data-form]"));
    for (const f of forms) f.hidden = f.dataset.form !== open;
    const opening = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-opening"));
    if (opening) opening.hidden = !s.filed;
    const empty = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-empty"));
    if (empty) empty.hidden = s.filed;
    const box = /** @type {HTMLTextAreaElement | null} */ (pane.querySelector(".tk-row textarea"));
    if (box) {
      const asks = open === "change" && box.dataset.change ? box.dataset.change : box.dataset.ask;
      box.placeholder = asks;
      box.setAttribute("aria-label", asks);
      box.value = s.draft;
    }
    const list = pane.querySelector(".tk-files");
    if (list) list.replaceWith(files);
    const said = /** @type {HTMLElement | null} */ (pane.querySelector(".tk-said"));
    if (said) {
      said.textContent = s.said;
      said.hidden = !s.said;
    }
    const busyWith = pending();
    if (busyWith) {
      for (const b of pane.querySelectorAll("button")) {
        b.disabled = true;
        if (b.textContent === busyWith) b.setAttribute("aria-busy", "true");
      }
      const input = /** @type {HTMLInputElement | null} */ (pane.querySelector(".tk-file-input"));
      if (input) input.disabled = true;
      // Read only, not disabled: the box keeps its focus and its text.
      if (box) {
        box.readOnly = true;
        if (busyWith === SEND) box.setAttribute("aria-busy", "true");
      }
    }
    const thread = pane.querySelector(".tk-thread");
    if (thread && atEnd) thread.scrollTop = thread.scrollHeight;
    if (focused === "TEXTAREA" && box) box.focus();
    const input = open && open !== "change" ? pane.querySelector('[data-form="' + open + '"] input') : null;
    if (input) /** @type {HTMLInputElement} */ (input).focus();
    busy();
  }
  createEffect(
    () => [s.chat, s.open, s.filed, s.said, pending(), s.files.length],
    () => draw(),
  );

  // Files chosen, dropped or pasted, as the server will check them.
  function attach(list) {
    const input = /** @type {HTMLInputElement | null} */ (root.querySelector(".tk-file-input"));
    if (!input || pending()) return;
    const rules = {
      accept: input.accept.split(","),
      max: Number(input.dataset.max),
      count: Number(input.dataset.count),
      total: Number(input.dataset.total),
    };
    const { taken, said } = takeFiles([...s.files], Array.from(list), rules);
    set((d) => {
      d.files = taken;
      d.said = said;
    });
    flush();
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

  // Shows the status box, or hides it, on the progress part in place.
  function showStatus() {
    const detail = /** @type {HTMLElement | null} */ (root.querySelector(".tk-detail"));
    const button = root.querySelector(".tk-hide");
    if (!detail || !button) return;
    detail.hidden = s.statusHidden;
    button.setAttribute("aria-expanded", String(!s.statusHidden));
    button.textContent = s.statusHidden ? "Show status" : "Hide status";
    placeBox(root, narrow());
  }

  // A part the server rendered, put in place, with the page's behaviour
  // on it. A part from a first view never replaces one a full view drew
  // (`Swap.part` keeps it).
  function part(name, markup) {
    // Once signed out in the frame, nothing more is drawn over that.
    if (frame && !signedIn()) return;
    restore();
    if (name === "chat") {
      const fresh = Swap.nodes(markup).firstElementChild;
      const old = root.querySelector('[data-part="chat"]');
      if (fresh && fresh.hasAttribute("data-partial") && old && !old.hasAttribute("data-partial")) return;
      set((d) => {
        d.chat = markup;
        d.shown = true;
      });
      return;
    }
    const fresh = Swap.part(root, name, markup);
    if (!fresh) return;
    set((d) => {
      d.shown = true;
    });
    busy();
    retime(fresh, clock());
    framed(fresh);
    if (name === "progress") showStatus();
    if (name === "logbook") {
      const tab = root.querySelector('.tk-switch [data-show="logbook"]');
      if (tab) tab.textContent = "Logbook (" + (Number(fresh.dataset.count) || 0) + ")";
    }
  }

  // The switch between chat and logbook, which shows on a phone. It is the
  // server's skeleton, never drawn again.
  createEffect(
    () => s.show,
    (which) => {
      const grid = /** @type {HTMLElement | null} */ (root.querySelector(".tk-grid"));
      if (grid) grid.dataset.show = which;
      for (const b of root.querySelectorAll(".tk-switch [data-show]")) {
        b.setAttribute("aria-selected", String(/** @type {HTMLElement} */ (b).dataset.show === which));
      }
    },
  );

  // A failure takes the page's place; the page's nodes are kept, and the
  // next part puts them back.
  function fail(message) {
    root.removeAttribute("aria-busy");
    if (!kept) kept = [...root.childNodes];
    root.replaceChildren(/** @type {Node} */ (html`<p class="tk-error" role="alert">${message}</p>`));
  }
  function restore() {
    if (!kept || (frame && !signedIn())) return;
    root.replaceChildren(...kept);
    kept = null;
  }

  // The session ended: in the frame the wizard's page shows its sign-in,
  // and this page keeps nothing of it.
  function signedOut() {
    session.actions.end();
    unfollow();
    if (frame) deps.parent.postMessage({ signed_out: true }, parent);
    fail(SIGNED_OUT.message);
  }

  // Follows the ticket's stream (kit/stream.js), in a root of its own so a
  // sign-out ends it. The server sends each part as HTML in an event of its
  // name, the first view at once, and `failed` when it could not build the
  // first. The kit connects again when the stream ends or breaks, slower
  // each time, and ends it on a refusal (industry-ticket.wire.js). A
  // refusal (sign in, no such ticket) is shown in the server's words; a
  // server failure before any view is shown and tried again.
  function follow() {
    unfollow();
    createRoot((dispose) => {
      following = dispose;
      const live = stream(base + "/events" + q, { ...events(frame), on: onEvent });
      createEffect(
        () => live.error(),
        (e) => {
          const { status, data } = /** @type {{ status?: number, data?: unknown }} */ (e || {});
          if (!status) return;
          if (frame && status === 401) signedOut();
          else if (status < 500) {
            unfollow();
            fail(refusal(status, data));
          } else if (!s.shown) fail(refusal(status, data));
        },
      );
    });
  }
  function unfollow() {
    const dispose = following;
    following = null;
    if (dispose) dispose();
  }

  // One event of the stream, its data read as JSON by the kit: one that does
  // not read never comes here.
  function onEvent(e) {
    if (e.type === "signed_out") signedOut();
    else if (PARTS.includes(e.type)) {
      if (typeof e.data === "string") part(e.type, e.data);
    } else if (e.type === "failed" && !s.shown) fail((e.data && e.data.error) || "The ticket could not be read.");
  }

  function send() {
    const box = /** @type {HTMLTextAreaElement | null} */ (root.querySelector(".tk-row textarea"));
    const t = box ? box.value.trim() : "";
    if ((t || s.files.length) && !pending()) say(t);
  }

  // What a button of the chat does, from its data attributes.
  function clicked(b) {
    const d = b.dataset;
    if (d.press !== undefined) {
      const parsed = pressBody(d.press);
      if (!parsed) return;
      press(parsed.body, b.textContent);
    } else if (d.open !== undefined) open(d.open);
    else if (d.close !== undefined) open(null);
    else if (d.send !== undefined) send();
    else if (d.attach !== undefined) {
      const input = /** @type {HTMLInputElement | null} */ (root.querySelector(".tk-file-input"));
      if (input) input.click();
    } else if (d.unattach !== undefined) {
      set((st) => {
        st.files.splice(Number(d.unattach), 1);
      });
      flush();
    } else if (d.save !== undefined) walk("/change", { row: Number(d.save) }, b.textContent);
    else if (d.log !== undefined) openLog(Number(d.log), d.text || "", d.mine !== undefined);
  }

  function submitted(form) {
    const input = form.querySelector("input");
    const reason = input ? input.value : "";
    if (form.dataset.form === "hold") press({ kind: "hold", reason }, "Hold");
    else if (form.dataset.form === "withdraw") {
      if (!reason.trim()) {
        set((d) => {
          d.said = "Say why you withdraw it.";
        });
        flush();
        return;
      }
      walk("/withdraw", { reason: reason.trim() }, WITHDRAW);
    }
  }

  // The skeleton is the server's (ticket.html); its switch, the status
  // box's button and the chat's buttons and forms are the page's
  // behaviour, on whichever part is in place now.
  for (const b of root.querySelectorAll(".tk-switch [data-show]")) {
    b.addEventListener("click", () => {
      set((d) => {
        d.show = /** @type {HTMLElement} */ (b).dataset.show;
      });
      flush();
    });
  }
  const inChat = (e, sel) => {
    const t = e.target instanceof Element ? e.target.closest(sel) : null;
    return t && root.contains(t) && t.closest(".tk-chat") ? t : null;
  };
  root.addEventListener("click", (e) => {
    const hide = e.target instanceof Element ? e.target.closest(".tk-hide") : null;
    if (hide && root.contains(hide)) {
      // Shown or hidden in place, so the button keeps its focus.
      set((d) => {
        d.statusHidden = !d.statusHidden;
      });
      flush();
      writeHidden(deps.local, s.statusHidden);
      showStatus();
      return;
    }
    const b = inChat(e, "button");
    if (b && !b.disabled && b.type !== "submit") clicked(b);
  });
  root.addEventListener("submit", (e) => {
    const form = inChat(e, "form[data-form]");
    if (!form) return;
    e.preventDefault();
    if (!pending()) submitted(form);
  });
  root.addEventListener("input", (e) => {
    if (inChat(e, ".tk-row textarea")) {
      const value = /** @type {HTMLTextAreaElement} */ (e.target).value;
      set((d) => {
        d.draft = value;
      });
    }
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
    return { state: s, press, say };
  }

  // ---- in the wizard's frame ----

  // Fail closed: without the wizard's origin there is no one to take a
  // session from.
  if (!isOrigin(parent) || !deps.parent) {
    fail("This page opens only in the ticket wizard.");
    return { state: s, press, say };
  }
  // The session is taken from the wizard's page that framed this one, and
  // only from it.
  deps.listen((event) => {
    if (event.origin !== parent || event.source !== deps.parent) return;
    const data = event.data;
    if (!data || typeof data !== "object" || typeof data.session !== "string" || !data.session) return;
    const first = !signedIn();
    session.actions.set(data.session);
    if (data.filed === true) {
      set((d) => {
        d.filed = true;
      });
    }
    // The session lands before the stream reads it.
    flush();
    if (first) follow();
  });
  deps.parent.postMessage({ ready: true }, parent);
  return { state: s, press, say, walk };
}
