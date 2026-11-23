// The concierge's page in Solid. The server writes the page (concierge.html):
// its bar, the notice, an empty log, the thinking line and the box. The page
// draws the chat's lines into the log, each text bound as text and the one
// link it makes built here, and keeps the bar's "New chat", the thinking
// line, the send button and the box as the page store says. A chat is read
// through the kit's feed and its messages are presses; between
// turns no connection is held, so a page left open costs the service
// nothing.
import {
  For,
  action,
  createEffect,
  createOptimistic,
  createRoot,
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
import { LINES, LOOK, send } from "./industry-concierge.wire.js";
import {
  BACK,
  ENDED,
  LOOKS,
  LOOK_MS,
  NOT_KEPT,
  NOT_SENT,
  PAUSE_MS,
  WIZARD_TITLE,
  afterRead,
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

// The card that opens the ticket wizard. Its link is the service's, from
// the config, and a link of any other shape is not made.
function wizardCard(line) {
  const link = wizardLink(line);
  return html`<article class="card"><p class="title">${WIZARD_TITLE}</p>${link
      ? html`<div class="actions"><a class="act main" href=${link} target="_blank" rel="noopener noreferrer">${String(line.text)}</a></div>`
      : null}</article>`;
}

function draw(line, repo) {
  switch (shapeOf(line)) {
    case "me":
      return html`<div class="msg me">${linked(line.text, repo)}</div>`;
    case "bot":
      return html`<div class="msg bot">${linked(line.text, repo)}</div>`;
    case "wizard":
      return wizardCard(line);
    default:
      return html`<p class="note">${String(line.text)}</p>`;
  }
}

/** One line as DOM nodes. It reads nothing but its arguments. */
export function view(line, repo) {
  return createRoot(() => draw(line, repo));
}

/**
 * The page on `env.root`, in a Solid root of its own for the page's life.
 * `env` gives the project, its repository, whether the service is open,
 * the storage that keeps the secret, and `later` for the page's waits.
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

  const unrender = render(
    () =>
      html`<${For} each=${() => S.log}>${(e) => ("note" in e ? html`<p class="note">${e.note}</p>` : draw(e.line, env.repo))}<//>`,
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
