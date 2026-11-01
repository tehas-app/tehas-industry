"use strict";

// The concierge's page. What it shows comes from a model, an issue or a
// stranger, so all of it is put in text nodes, and the one link it makes it
// builds itself. The secret goes in a header and in storage, never a URL.

const WARNING = "Filing this makes it public on GitHub, under the concierge's name. Anyone can read it.";
const PASTE = "This text is too long for the link. Copy it, then paste it on GitHub.";
const ENDED = "This chat has ended. Start a new one to continue.";
const NOT_KEPT = "This browser will not keep this chat. It lasts until you close this page.";
const LOST = "The connection was lost. Trying again.";
const LOST_LONG = "The connection is still lost. This page keeps trying, and you can send again when it is back.";
const BACK = "The concierge is available again.";
const NOT_SENT = "The connection was lost. Your message was not sent.";
const NOT_FILED = "This could not be filed. You can still open it on GitHub.";
const NO_ANSWER = "The answer was lost, so this page does not know if this was filed. Look on GitHub before you file it yourself.";
const UNSURE = "This may have been filed. Look on GitHub before you file it yourself.";

const LINES_MAX = 100;
const RETRIES = 12;
const RETRY_MS = 5000;
// After those, an hour of slower tries. A restart that takes a while must not
// need a reload, and a page left open must stop some day.
const SLOW_RETRIES = 120;
const SLOW_MS = 30000;
// A closed page looks again for an hour. A restart closes every factory for
// its first round, and a read tells at once.
const LOOKS = 240;
const LOOK_MS = 15000;
const PAUSE_MS = 2000;
// A press asks GitHub three things, with 20 s for each, so a minute of looks
// outlasts one that is still running.
const FILING_LOOKS = 30;

const REPO = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
// What may stand next to a #N. Anything else makes it part of something
// bigger: a URL's fragment, another repository's issue, an entity.
const BEFORE = /[\s(\[{"',;:]/u;
const AFTER = /[\p{L}\p{N}_/#-]/u;

function make(tag, className, text) {
  const n = document.createElement(tag);
  if (className) n.className = className;
  if (text !== undefined) n.textContent = text;
  return n;
}

function outward(a, href) {
  a.href = href;
  a.target = "_blank";
  a.rel = "noopener noreferrer";
  return a;
}

// `text` as text nodes, with each #N of it a link to this project's issue.
function linked(text, repo) {
  const out = [];
  let from = 0;
  if (REPO.test(repo)) {
    for (const m of text.matchAll(/#([1-9]\d{0,8})/g)) {
      const end = m.index + m[0].length;
      const before = text[m.index - 1];
      if (before !== undefined && !BEFORE.test(before)) continue;
      if (AFTER.test([...text.slice(end, end + 2)][0] || "")) continue;
      out.push(document.createTextNode(text.slice(from, m.index)));
      out.push(outward(make("a", "", m[0]), "https://github.com/" + repo + "/issues/" + m[1]));
      from = end;
    }
  }
  out.push(document.createTextNode(text.slice(from)));
  return out;
}

function bubble(className, line, repo) {
  const n = make("div", className);
  n.append(...linked(String(line.text), repo));
  return n;
}

// The link is built here, from the project's own repository, whatever came.
function markFiled(card, url, repo) {
  const parts = card.querySelectorAll(".warning, .paste, .unsure, [data-do=file], a.act");
  for (const part of parts) part.remove();
  const issue = /\/issues\/([1-9]\d*)$/.exec(String(url));
  const filed = make("p", "filed", issue ? undefined : "Filed.");
  if (issue) filed.append(...linked("Filed as #" + issue[1] + ".", repo));
  card.querySelector(".actions").prepend(filed);
}

function markUnsure(card) {
  if (card.querySelector(".unsure")) return;
  card.querySelector(".actions").before(make("p", "unsure", UNSURE));
}

function draftCard(line, repo) {
  const n = make("article", "card");
  n.dataset.id = String(line.id);
  n.dataset.seq = String(line.seq);
  const text = make("div", "card-text");
  text.append(make("p", "title", String(line.title)), make("pre", "body", String(line.body)));
  n.append(make("p", "warning", WARNING), text);
  const link = String(line.link);
  const ours = REPO.test(repo) && link.startsWith("https://github.com/" + repo + "/issues/new?");
  if (ours && !link.includes("&body=")) n.append(make("p", "paste", PASTE));
  const actions = make("div", "actions");
  if (line.file === true) {
    const file = make("button", "act main", "File it");
    file.type = "button";
    file.dataset.do = "file";
    actions.append(file);
  }
  if (ours) actions.append(outward(make("a", "act", "Open on GitHub to file it yourself"), link));
  const copy = make("button", "act", "Copy");
  copy.type = "button";
  copy.dataset.do = "copy";
  actions.append(copy);
  n.append(actions);
  if (line.unsure === true) markUnsure(n);
  if (typeof line.filed === "string") markFiled(n, line.filed, repo);
  return n;
}

// One line as DOM nodes. It reads nothing but its arguments.
function view(line, repo) {
  switch (line.kind) {
    case "visitor":
      return bubble("msg me", line, repo);
    case "concierge":
      return bubble("msg bot", line, repo);
    case "draft":
      return draftCard(line, repo);
    default:
      return make("p", "note", String(line.text));
  }
}

const Concierge = (() => {
  function start(env) {
    const part = (id) => env.root.querySelector("#" + id);
    const log = part("log");
    const scroller = part("scroller");
    const thinkingLine = part("thinking");
    const form = part("box");
    const box = part("text");
    const send = part("send");
    const fresh = part("new");
    const base = "/f/" + env.project;
    const key = "concierge:" + env.project;

    let secret = null;
    let after = 0;
    let thinking = false;
    let sending = false;
    let following = false;
    let warned = false;
    let tries = 0;
    let closed = false;
    let looks = 0;
    // Changes with each chat, so an answer to an old one is dropped.
    let epoch = 0;

    const stored = (act) => {
      try {
        return { value: act(env.storage()), ok: true };
      } catch {
        return { value: null, ok: false };
      }
    };

    const say = (text) => {
      if (log.lastChild && log.lastChild.textContent === text) return;
      log.append(view({ kind: "note", text }, env.repo));
      scroller.scrollTop = scroller.scrollHeight;
    };

    const notKept = () => {
      if (warned) return;
      warned = true;
      say(NOT_KEPT);
    };

    const paint = () => {
      thinkingLine.hidden = !thinking;
      send.disabled = thinking || sending;
      fresh.hidden = secret === null || closed;
    };

    const auth = () => ({ Authorization: "Bearer " + secret });

    const answerOf = async (r) => {
      try {
        return await r.json();
      } catch {
        return {};
      }
    };

    const watch = () => {
      if (looks >= LOOKS) return;
      looks += 1;
      env.later(look, LOOK_MS);
    };

    const close = () => {
      form.hidden = true;
      thinking = false;
      if (!closed) {
        closed = true;
        looks = 0;
        watch();
      }
      paint();
    };

    // Whether a closed page can open. A read tells with or without a secret:
    // only a closed gate answers 403 to both.
    async function look() {
      let r;
      let v;
      try {
        r = await env.fetch(base + "/lines?after=" + after, secret === null ? {} : { headers: auth() });
        v = await answerOf(r);
      } catch {
        r = null;
      }
      if (!r || r.status >= 500 || (r.status === 403 && v.refused === "closed")) {
        watch();
        return;
      }
      closed = false;
      form.hidden = false;
      paint();
      say(BACK);
      follow();
    }

    const drop = () => {
      epoch += 1;
      secret = null;
      after = 0;
      thinking = false;
      following = false;
      tries = 0;
      if (!stored((s) => s.removeItem(key)).ok) notKept();
      paint();
    };

    const refused = (v) => {
      if (v.refused === "closed") close();
      if (v.refused === "read-only") form.hidden = true;
      say(v.text);
    };

    const show = (lines) => {
      for (const line of lines) {
        log.append(view(line, env.repo));
        after = line.seq;
      }
      if (lines.length) scroller.scrollTop = scroller.scrollHeight;
    };

    // Reads until the turn is over and nothing is left. Between turns no
    // connection is held, so a page left open costs the service nothing.
    async function read(chat) {
      for (;;) {
        let r;
        let v;
        try {
          r = await env.fetch(base + "/lines?after=" + after, { headers: auth() });
          v = await answerOf(r);
        } catch {
          r = null;
        }
        if (chat !== epoch) return;
        if (r && r.status === 200) {
          tries = 0;
          const lines = v.lines || [];
          show(lines);
          thinking = v.thinking === true;
          paint();
          if (v.state === "read-only") {
            form.hidden = true;
            say(ENDED);
          }
          if (!thinking && lines.length < LINES_MAX) return;
          // Another tab may hold this chat's one wait, or the bounds on waits
          // may be met. The server then answers at once, so reading straight
          // away would spin.
          if (!lines.length) {
            await new Promise((done) => env.later(done, PAUSE_MS));
            if (chat !== epoch) return;
          }
          continue;
        }
        if (r && r.status === 403 && v.refused) {
          refused(v);
          return;
        }
        if (r && (r.status === 401 || r.status === 404)) {
          drop();
          say(ENDED);
          return;
        }
        tries += 1;
        if (tries <= RETRIES) say(LOST);
        if (tries === RETRIES + 1) {
          // Whether a turn runs cannot be known from here, and the box must
          // not stay shut on a guess.
          thinking = false;
          paint();
          say(LOST_LONG);
        }
        if (tries <= RETRIES + SLOW_RETRIES) {
          env.later(
            () => {
              if (chat === epoch) follow();
            },
            tries <= RETRIES ? RETRY_MS : SLOW_MS,
          );
        }
        return;
      }
    }

    async function follow() {
      if (following || secret === null) return;
      following = true;
      const chat = epoch;
      await read(chat);
      if (chat === epoch) following = false;
    }

    async function sendText() {
      const text = box.value;
      if (!text.trim() || thinking || sending) return;
      sending = true;
      paint();
      const headers = { "Content-Type": "application/json" };
      if (secret !== null) Object.assign(headers, auth());
      const chat = epoch;
      let r = null;
      let v = {};
      try {
        r = await env.fetch(base + "/messages", { method: "POST", headers, body: JSON.stringify({ text }) });
        v = await answerOf(r);
      } catch {
        r = null;
      }
      sending = false;
      paint();
      if (chat !== epoch) return;
      if (!r) {
        say(NOT_SENT);
      } else if (r.status === 202) {
        box.value = "";
        if (v.secret) {
          secret = v.secret;
          if (!stored((s) => s.setItem(key, secret)).ok) notKept();
        }
        thinking = true;
        // The service answered, so an outage before this one no longer counts.
        // Thinking is only ever set with the tries back at zero, so the next
        // outage reaches the point that clears it.
        tries = 0;
        paint();
        follow();
      } else if (r.status === 409) {
        // The text stays in the box until this turn is over.
        follow();
      } else if (r.status === 401 || r.status === 404) {
        drop();
        say(ENDED);
      } else {
        refused(v.text ? v : { text: v.error || NOT_SENT });
      }
    }

    const copyText = (card) => {
      const title = card.querySelector(".title").textContent;
      return title + "\n\n" + card.querySelector(".body").textContent;
    };

    // A frame gets no clipboard, as the panel grants no permissions, so a
    // selection is the path most visitors in the panel take.
    async function copy(card, button) {
      try {
        await env.clipboard.writeText(copyText(card));
        button.textContent = "Copied";
      } catch {
        env.select(card.querySelector(".card-text"));
        button.textContent = env.copySelected() ? "Copied" : "Selected";
      }
    }

    // What became of a press with no clear answer. A press goes on when its
    // visitor is gone, so a press may still be running, and only the card's
    // stored line can say. It tells this page what a reload would.
    async function settle(card, button, doubt) {
      const chat = epoch;
      const before = Math.max(Number(card.dataset.seq) - 1, 0);
      for (let i = 0; i < FILING_LOOKS; i += 1) {
        await new Promise((done) => env.later(done, PAUSE_MS));
        if (chat !== epoch) return;
        let line;
        try {
          const r = await env.fetch(base + "/lines?after=" + before, { headers: auth() });
          const v = await answerOf(r);
          if (r.status === 200) line = (v.lines || []).find((l) => l.id === Number(card.dataset.id));
        } catch {
          line = undefined;
        }
        // A later press may have been answered while this read was out.
        if (chat !== epoch || card.querySelector(".filed")) return;
        if (!line) continue;
        if (typeof line.filed === "string") {
          markFiled(card, line.filed, env.repo);
          return;
        }
        if (line.file === true) card.querySelector(".actions").prepend(button);
        else button.remove();
        if (line.unsure === true) {
          markUnsure(card);
          doubt = true;
          continue;
        }
        card.querySelector(".unsure")?.remove();
        button.disabled = false;
        if (doubt) say(NOT_FILED);
        return;
      }
      // The claim on the server holds a second press.
      button.disabled = false;
      follow();
    }

    async function file(card, button) {
      button.disabled = true;
      let r = null;
      let v = {};
      try {
        r = await env.fetch(base + "/drafts/" + card.dataset.id + "/file", { method: "POST", headers: auth() });
        v = await answerOf(r);
      } catch {
        r = null;
      }
      if (r && r.status === 201) {
        markFiled(card, v.url, env.repo);
        return;
      }
      // Only the service's own 502 says what GitHub did. Anything else from
      // here on may come after the issue was made.
      if (!r || (r.status >= 500 && !(r.status === 502 && v.error))) {
        say(NO_ANSWER);
        settle(card, button, true);
        return;
      }
      button.disabled = false;
      // A press is told closed on a doubt too, with the chat still open. Only
      // a read says which it is, and a real close then closes the page.
      if (v.refused === "closed") {
        say(NOT_FILED);
        follow();
        return;
      }
      // A 404 means no filing here, and its "Not found." would say nothing.
      const said = r.status !== 404 && v.error;
      refused(v.text ? v : { text: said || NOT_FILED });
      // A 502 here said GitHub took nothing, or left it to the look. A 409 said
      // the chat is filing, so a line that says otherwise has to be told.
      if (r.status === 409 || r.status === 502) settle(card, button, r.status === 409);
    }

    log.addEventListener("click", (e) => {
      const button = e.target.closest("button[data-do]");
      if (!button) return;
      const card = button.closest(".card");
      if (button.dataset.do === "copy") copy(card, button);
      if (button.dataset.do === "file") file(card, button);
    });

    form.addEventListener("submit", (e) => {
      e.preventDefault();
      sendText();
    });

    box.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.ctrlKey || e.isComposing) return;
      e.preventDefault();
      sendText();
    });

    fresh.addEventListener("click", () => {
      drop();
      log.textContent = "";
      form.hidden = false;
      box.focus();
    });

    const kept = stored((s) => s.getItem(key));
    secret = kept.value;
    if (!env.open) {
      close();
      return;
    }
    if (!kept.ok) notKept();
    paint();
    follow();
  }

  return { start };
})();

if (typeof document !== "undefined" && document.body.dataset.project) {
  const { project, repo, open } = document.body.dataset;
  Concierge.start({
    root: document.body,
    project,
    repo,
    open: open === "true",
    fetch: window.fetch.bind(window),
    storage: () => window.localStorage,
    clipboard: navigator.clipboard,
    later: (fn, ms) => window.setTimeout(fn, ms),
    select: (node) => window.getSelection().selectAllChildren(node),
    copySelected: () => {
      try {
        return document.execCommand("copy");
      } catch {
        return false;
      }
    },
  });
}
