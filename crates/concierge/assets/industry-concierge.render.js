// The concierge's page in Solid. The server writes the page (concierge.html):
// its bar, the notice, an empty log, the thinking line and the box. The page
// draws the chat's lines into the log, each text bound as text and the one
// link it makes built here, and keeps the bar's "New chat", the thinking
// line, the send button and the box as the page store says. A chat is read
// through the kit's feed and its messages and filings are presses; between
// turns no connection is held, so a page left open costs the service
// nothing.
import {
  For,
  action,
  createEffect,
  createOptimistic,
  createRoot,
  createSignal,
  flush,
  getOwner,
  html,
  onCleanup,
  render,
} from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { resetPage } from "../../../vendor/tehas/host/fun/kit/state.js";
import { Kit } from "../../../crates/workshop/assets/kit.js";
import { asks } from "../../../crates/workshop/assets/industry-ask.render.js";
import { useConcierge } from "./industry-concierge.state.js";
import { LINES, LOOK, fileDraft, send } from "./industry-concierge.wire.js";
import {
  BACK,
  ENDED,
  LOOKS,
  LOOK_MS,
  NOT_FILED,
  NOT_KEPT,
  NOT_SENT,
  PASTE,
  PAUSE_MS,
  WARNING,
  WIZARD_TITLE,
  afterRead,
  cardOf,
  copyText,
  filedNumber,
  isRepo,
  issueUrl,
  shapeOf,
  shownText,
  stillClosed,
  wizardLink,
} from "./industry-concierge.model.js";

// `text` as text, with each #N of it a link to this project's issue.
function linked(text, repo) {
  if (!isRepo(repo)) return String(text);
  return Kit.linked(text, (n, label) => html`<a href=${issueUrl(repo, n)} target="_blank" rel="noopener noreferrer">${label}</a>`);
}

// A draft's card. Filing it, and copying it, are the card's own: `on`
// presses and says what came of it; with none, the card only shows.
function draftCard(line, repo, on) {
  const c = cardOf(line, repo);
  const [busy, setBusy] = createOptimistic(false);
  const [filed, setFiled] = createSignal(/** @type {string | null} */ (null));
  const [copied, setCopied] = createSignal("Copy");
  /** @type {HTMLElement} */
  let text;
  const filing = action(function* () {
    setBusy(true);
    return yield on.press(c.id);
  });
  const file = async () => {
    if (!on) return;
    setFiled(on.filed(await filing()));
  };
  const copy = async () => {
    if (on) setCopied(await on.copy(c, text));
  };
  return html`<article class="card" data-id=${c.id}><p class="warning">${WARNING}</p><div class="card-text" ref=${(e) => (text = e)}><p class="title">${c.title}</p><pre class="body">${c.body}</pre></div>${c.paste
      ? html`<p class="paste">${PASTE}</p>`
      : null}<div class="actions">${c.file
      ? () =>
          filed()
            ? html`<p class="filed">${linked("Filed as #" + filed() + ".", repo)}</p>`
            : html`<button class="act main" type="button" data-do="file" disabled=${busy} aria-busy=${() => (busy() ? "true" : undefined)} onClick=${file}>File it</button>`
      : null}${c.form
      ? html`<a class="act" href=${c.form} target="_blank" rel="noopener noreferrer">Open on GitHub to file it yourself</a>`
      : null}<button class="act" type="button" data-do="copy" onClick=${copy}>${copied}</button></div></article>`;
}

// The card that opens the ticket wizard. Its link is the service's, from
// the config, and a link of any other shape is not made.
function wizardCard(line) {
  const link = wizardLink(line);
  return html`<article class="card"><p class="title">${WIZARD_TITLE}</p>${link
      ? html`<div class="actions"><a class="act main" href=${link} target="_blank" rel="noopener noreferrer">${String(line.text)}</a></div>`
      : null}</article>`;
}

function draw(line, repo, on) {
  switch (shapeOf(line)) {
    case "me":
      return html`<div class="msg me">${linked(line.text, repo)}</div>`;
    case "bot":
      return html`<div class="msg bot">${linked(line.text, repo)}</div>`;
    case "draft":
      return draftCard(line, repo, on);
    case "wizard":
      return wizardCard(line);
    default:
      return html`<p class="note">${String(line.text)}</p>`;
  }
}

/** One line as DOM nodes. It reads nothing but its arguments. */
export function view(line, repo) {
  return createRoot(() => draw(line, repo, null));
}

/**
 * The page on `env.root`, in a Solid root of its own for the page's life.
 * `env` gives the project, its repository, whether the service is open,
 * the storage that keeps the secret, the clipboard, `later` for the page's
 * waits, and how a card's text is selected and copied when the clipboard
 * refuses.
 */
export function start(env) {
  // The page's state starts anew with each start.
  resetPage();
  return createRoot((stop) => ({ ...page(env), stop }));
}

function page(env) {
  const part = (id) => env.root.querySelector("#" + id);
  const log = part("log");
  const scroller = part("scroller");
  const thinkingLine = part("thinking");
  const form = part("box");
  /** @type {HTMLTextAreaElement} */
  const box = part("text");
  const sendButton = part("send");
  const fresh = part("new");
  const base = "/f/" + env.project;
  const key = "concierge:" + env.project;
  const { state: S, actions: A } = useConcierge();
  const ask = asks(getOwner());
  const [sending, setSending] = createOptimistic(false);

  // Not drawn: where the chat was read to, a send on its way, whether a
  // read runs, whether the page said it keeps nothing, the failed reads
  // and the looks in a row, and the chat, which changes with each one so
  // an answer to an old one is dropped.
  let after = 0;
  let sendingNow = false;
  let following = false;
  let warned = false;
  let tries = 0;
  let looks = 0;
  let epoch = 0;

  const stored = (act) => {
    try {
      return { value: act(env.storage()), ok: true };
    } catch {
      return { value: null, ok: false };
    }
  };

  const say = (text) => {
    const last = S.log[S.log.length - 1];
    if (last && shownText(last) === text) return;
    A.note(text);
    flush();
    scroller.scrollTop = scroller.scrollHeight;
  };

  const notKept = () => {
    if (warned) return;
    warned = true;
    say(NOT_KEPT);
  };

  const read = (src, options) => ask(src, options).then((a) => (a.ok ? { status: a.status, v: a.data } : null));

  const watch = () => {
    if (looks >= LOOKS) return;
    looks += 1;
    env.later(look, LOOK_MS);
  };

  const close = () => {
    A.form(true);
    A.thinking(false);
    if (!S.closed) {
      A.closed(true);
      looks = 0;
      watch();
    }
    flush();
  };

  // Whether a closed page can open. A read tells with or without a secret:
  // only a closed gate answers 403 to both.
  async function look() {
    const r = await read(base + "/lines?after=" + after, LOOK);
    if (stillClosed(r)) {
      watch();
      return;
    }
    A.closed(false);
    A.form(false);
    flush();
    say(BACK);
    follow();
  }

  const drop = () => {
    epoch += 1;
    A.secret(null);
    after = 0;
    A.thinking(false);
    following = false;
    tries = 0;
    flush();
    if (!stored((s) => s.removeItem(key)).ok) notKept();
  };

  const refused = (v) => {
    if (v.refused === "closed") close();
    if (v.refused === "read-only") A.form(true);
    flush();
    say(v.text);
  };

  const show = (lines) => {
    if (!lines.length) return;
    A.lines(lines);
    after = lines[lines.length - 1].seq;
    flush();
    scroller.scrollTop = scroller.scrollHeight;
  };

  // Reads until the turn is over and nothing is left.
  async function readOn(chat) {
    for (;;) {
      const r = await read(base + "/lines?after=" + after, LINES);
      if (chat !== epoch) return;
      const next = afterRead(r, tries);
      if (next.is === "lines") {
        tries = 0;
        show(next.lines);
        A.thinking(next.thinking);
        flush();
        if (next.readOnly) {
          A.form(true);
          flush();
          say(ENDED);
        }
        if (!next.more) return;
        if (next.pause) {
          await new Promise((done) => env.later(done, PAUSE_MS));
          if (chat !== epoch) return;
        }
        continue;
      }
      if (next.is === "refused") {
        refused(next.v);
        return;
      }
      if (next.is === "ended") {
        drop();
        say(ENDED);
        return;
      }
      tries = next.tries;
      if (next.free) {
        A.thinking(false);
        flush();
      }
      if (next.say) say(next.say);
      if (next.again !== null) {
        env.later(() => {
          if (chat === epoch) follow();
        }, next.again);
      }
      return;
    }
  }

  async function follow() {
    if (following || S.secret === null) return;
    following = true;
    const chat = epoch;
    await readOn(chat);
    if (chat === epoch) following = false;
  }

  const sendingText = action(function* (text) {
    setSending(true);
    return yield send(base, text);
  });

  async function sendText() {
    const text = box.value;
    if (!text.trim() || S.thinking || sendingNow) return;
    sendingNow = true;
    const chat = epoch;
    const r = await sendingText(text);
    sendingNow = false;
    if (chat !== epoch) return;
    if (!r) {
      say(NOT_SENT);
    } else if (r.status === 202) {
      box.value = "";
      if (r.v.secret) {
        A.secret(r.v.secret);
        flush();
        if (!stored((s) => s.setItem(key, r.v.secret)).ok) notKept();
      }
      // The service answered, so an outage before this one no longer
      // counts. Thinking is only ever set with the tries back at zero, so
      // the next outage reaches the point that clears it.
      A.thinking(true);
      tries = 0;
      flush();
      follow();
    } else if (r.status === 409) {
      // The text stays in the box until this turn is over.
      follow();
    } else if (r.status === 401 || r.status === 404) {
      drop();
      say(ENDED);
    } else {
      refused(r.v.text ? r.v : { text: r.v.error || NOT_SENT });
    }
  }

  // What a card's presses do. A frame gets no clipboard, as the panel
  // grants no permissions, so a selection is the path most visitors in the
  // panel take.
  const on = {
    press: (id) => fileDraft(base, id),
    // The number a filing made, or null: then the card keeps its button.
    // A press is told closed on a doubt too, with the chat still open. Only
    // a read says which it is, and a real close then closes the page.
    filed(r) {
      const n = filedNumber(r);
      if (n) return n;
      if (r && r.v.refused === "closed") {
        say(NOT_FILED);
        follow();
        return null;
      }
      refused(r && r.v.text ? r.v : { text: NOT_FILED });
      return null;
    },
    async copy(card, text) {
      try {
        await env.clipboard.writeText(copyText(card));
        return "Copied";
      } catch {
        env.select(text);
        return env.copySelected() ? "Copied" : "Selected";
      }
    },
  };

  const unrender = render(
    () =>
      html`<${For} each=${() => S.log}>${(e) => ("note" in e ? html`<p class="note">${e.note}</p>` : draw(e.line, env.repo, on))}<//>`,
    log,
  );
  onCleanup(unrender);

  // The parts the server wrote, as the store says.
  createEffect(
    () => S.thinking,
    (on) => {
      thinkingLine.hidden = !on;
    },
  );
  createEffect(
    () => [sending(), S.thinking],
    ([busy, thinking]) => {
      // A press on its way: the button greys out and turns
      // (theme-industry.css), and a second press does nothing until the
      // answer is back.
      if (busy) sendButton.setAttribute("aria-busy", "true");
      else sendButton.removeAttribute("aria-busy");
      sendButton.disabled = thinking || busy;
    },
  );
  createEffect(
    () => S.secret === null || S.closed,
    (hidden) => {
      fresh.hidden = hidden;
    },
  );
  createEffect(
    () => S.formHidden,
    (hidden) => {
      form.hidden = hidden;
    },
  );

  const onSubmit = (e) => {
    e.preventDefault();
    sendText();
  };
  const onKey = (e) => {
    if (e.key !== "Enter" || e.shiftKey || e.ctrlKey || e.isComposing) return;
    e.preventDefault();
    sendText();
  };
  const onFresh = () => {
    drop();
    A.clear();
    A.form(false);
    flush();
    box.focus();
  };
  form.addEventListener("submit", onSubmit);
  box.addEventListener("keydown", onKey);
  fresh.addEventListener("click", onFresh);
  onCleanup(() => {
    form.removeEventListener("submit", onSubmit);
    box.removeEventListener("keydown", onKey);
    fresh.removeEventListener("click", onFresh);
  });

  const kept = stored((s) => s.getItem(key));
  A.secret(kept.value);
  A.form(form.hidden);
  flush();
  if (!env.open) {
    close();
    return {};
  }
  if (!kept.ok) notKept();
  follow();
  return {};
}
