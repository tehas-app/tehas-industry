// The ticket wizard's page: a chat with buttons in a frame on one factory's
// dashboard. It holds the frame's session in memory only and sends it as a
// header. Nothing here writes to GitHub: the one call that files is made by
// the page's file button, in its own bar, and the service and the workshop do the rest.
//
// After filing, the page holds the ticket's page on the workshop's chat site
// in a frame of its own, and posts it the session when that frame asks, to its
// exact origin. The session is never in an address, so the person does not
// sign in twice and nothing outside the two pages sees it.
"use strict";

(function () {
  const root = document.getElementById("wizard");
  const factory = root.dataset.factory || "";
  const landing = root.dataset.landing || "";
  // the workshop's chat site, whose ticket pages this page frames after filing.
  const tickets = root.dataset.tickets || "";
  // Where an existing issue opens, with {n} for its number: the factory's
  // ticket page, or the issue on GitHub.
  const issueLink = root.dataset.issue || "";
  const api = "/api/" + encodeURIComponent(factory) + "/";

  const log = document.getElementById("log");
  const modal = document.getElementById("modal");
  const said = document.getElementById("said");
  const titleEl = document.getElementById("title");
  const pill = document.getElementById("pill");
  const closeButton = document.getElementById("close");
  const filebar = document.getElementById("filebar");
  const backButton = document.getElementById("back");
  const fileButton = document.getElementById("file");
  const form = document.getElementById("box");
  const box = document.getElementById("text");
  const sendButton = document.getElementById("send");

  const GENERIC = "Something went wrong. Your draft is kept.";
  // The line the workshop puts first in every body it files.
  const SHAPED = "Shaped with the ticket wizard.";
  const CANNOT_FILE = "You can't open issues on this project, so a ticket can't be filed from here.";
  const NOT_THIS = "No, something new";
  const NO_REFRESH = "This draft changed, and it could not be read again. It cannot be filed until it is. Close it and carry on with it again.";
  const UNREACHABLE = "The wizard cannot be reached just now. Your draft is kept.";
  const KIND_WORDS = { feature: "Something new or better", bug: "Something is broken" };
  const FIRST_QUESTION = { feature: "What would you like it to do?", bug: "What went wrong?" };
  const PLACEHOLDER = {
    start: "Type a message…",
    talk: "Or type anything, like \"actually it's a bug\"…",
    review: "Tell me what to change…",
  };

  // Everything the page knows. Nothing of it outlives the page.
  const S = {
    session: null,
    me: null,
    draft: null,
    lines: new Map(),
    last: 0,
    // The version of the draft as it was last drawn: the only one sent, so
    // a press is for the ticket the person saw.
    shown: 0,
    // A newer version is known and not drawn yet. Nothing is filed then.
    behind: false,
    reviewFrom: 0,
    waiting: false,
    view: "signin",
    pending: null,
    stream: null,
    sending: false,
    filing: false,
    filed: null,
    // The ticket's page in its frame, once filed: the frame, and whether it
    // was filed just now, so its chat opens with what was filed.
    ticket: null,
    loads: 0,
  };
  const signin = { verifier: null, popup: null };
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

  // Elements, built with text only: what the model or a person wrote is
  // never read as markup.
  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }

  function button(label, cls, onClick) {
    const b = el("button", "btn" + (cls ? " " + cls : ""), label);
    b.type = "button";
    b.addEventListener("click", onClick);
    return b;
  }

  function row(...items) {
    const r = el("div", "row");
    r.append(...items);
    return r;
  }

  function bot(text) {
    return el("div", "b bot", text);
  }

  // The wizard has the message and has not answered yet: moving dots, so
  // the wait reads as work.
  function thinking(text) {
    const b = el("div", "b bot thinking");
    const dots = el("span", "dots");
    dots.setAttribute("aria-hidden", "true");
    dots.append(el("i"), el("i"), el("i"));
    b.append(dots, el("span", "", text));
    return b;
  }

  // A press on its way: the button greys out and turns (wizard.css), and
  // a second press does nothing until the answer is back. Off, the caller
  // says whether the button may be pressed again.
  function busy(button, on) {
    if (on) {
      button.disabled = true;
      button.setAttribute("aria-busy", "true");
    } else {
      button.removeAttribute("aria-busy");
    }
  }

  function drafts(n) {
    return n === 1 ? "draft" : "drafts";
  }

  // When a draft was last touched, as people say it.
  function ago(touched, now) {
    const days = Math.floor((now - touched) / 86400);
    if (days < 1) return "today";
    if (days === 1) return "yesterday";
    if (days < 14) return days + " days ago";
    if (days < 60) return Math.floor(days / 7) + " weeks ago";
    return Math.floor(days / 30) + " months ago";
  }

  function tell(text) {
    said.textContent = text;
    said.hidden = !text;
  }

  // Every view draws its header first: the chat's box comes back, and a
  // ticket's frame from before goes.
  function header(title, pillText) {
    titleEl.textContent = title;
    pill.textContent = pillText || "";
    pill.hidden = !pillText;
    form.hidden = false;
    log.classList.remove("framed");
    S.ticket = null;
  }

  // The chat's shortcut buttons. Pressing one is the same as typing it.
  function chips(items) {
    const c = el("div", "chips");
    for (const [label, onClick, cls] of items) {
      const b = el("button", "chip" + (cls ? " " + cls : ""), label);
      b.type = "button";
      b.addEventListener("click", onClick);
      c.append(b);
    }
    return c;
  }

  // ---- the API ----

  async function call(method, path, body) {
    const headers = {};
    if (S.session) headers["X-Industry-Session"] = S.session;
    const init = { method, headers, credentials: "omit", cache: "no-store" };
    if (body !== undefined) {
      headers["Content-Type"] = "application/json";
      init.body = JSON.stringify(body);
    }
    let res;
    try {
      res = await fetch(api + path, init);
    } catch (_) {
      return { status: 0, body: { error: UNREACHABLE } };
    }
    let data = {};
    try {
      data = await res.json();
    } catch (_) {
      data = {};
    }
    if (!data || typeof data !== "object") data = {};
    if (res.status === 401) signedOut(data.error);
    return { status: res.status, body: data };
  }

  // A refusal is shown in the service's own words. A stale draft is read
  // again, so the page shows the card as it is now. Nothing is sent again.
  function failed(r) {
    if (r.status === 401) return;
    tell(typeof r.body.error === "string" && r.body.error ? r.body.error : GENERIC);
    if (r.status === 409 && r.body.stale) {
      S.behind = true;
      updateFile();
      reload();
    } else if (typeof r.body.version === "number") newer(r.body.version);
  }

  // A version past the one drawn only reads the draft again. It is never
  // sent before the person has seen what it holds.
  function newer(version) {
    if (!S.draft || version <= S.shown) return;
    S.behind = true;
    updateFile();
    reload();
  }

  // Whether the file button may be pressed: the one test for it.
  function canFile() {
    return (
      S.view === "review" && !!S.draft && !!S.draft.title && !S.waiting && !S.filing && !S.behind
    );
  }

  function updateFile() {
    fileButton.disabled = !canFile();
    if (S.filing) busy(fileButton, true);
    else busy(fileButton, false);
  }

  // ---- signing in ----

  function b64url(bytes) {
    let s = "";
    for (const b of bytes) s += String.fromCharCode(b);
    return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  // SHA-256, because crypto.subtle is missing on a page served over plain
  // HTTP, and the challenge must be made before the pop-up opens.
  const K = new Uint32Array([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
  ]);

  function sha256(data) {
    const len = data.length;
    const blocks = Math.ceil((len + 9) / 64);
    const m = new Uint8Array(blocks * 64);
    m.set(data);
    m[len] = 0x80;
    const bits = len * 8;
    const dv = new DataView(m.buffer);
    dv.setUint32(m.length - 8, Math.floor(bits / 0x100000000));
    dv.setUint32(m.length - 4, bits >>> 0);
    const h = new Uint32Array([
      0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ]);
    const w = new Uint32Array(64);
    const rot = (x, n) => (x >>> n) | (x << (32 - n));
    for (let i = 0; i < blocks; i++) {
      for (let t = 0; t < 16; t++) w[t] = dv.getUint32(i * 64 + t * 4);
      for (let t = 16; t < 64; t++) {
        const s0 = rot(w[t - 15], 7) ^ rot(w[t - 15], 18) ^ (w[t - 15] >>> 3);
        const s1 = rot(w[t - 2], 17) ^ rot(w[t - 2], 19) ^ (w[t - 2] >>> 10);
        w[t] = (w[t - 16] + s0 + w[t - 7] + s1) >>> 0;
      }
      let [a, b, c, d, e, f, g, k] = h;
      for (let t = 0; t < 64; t++) {
        const t1 = (k + (rot(e, 6) ^ rot(e, 11) ^ rot(e, 25)) + ((e & f) ^ (~e & g)) + K[t] + w[t]) >>> 0;
        const t2 = ((rot(a, 2) ^ rot(a, 13) ^ rot(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0;
        k = g;
        g = f;
        f = e;
        e = (d + t1) >>> 0;
        d = c;
        c = b;
        b = a;
        a = (t1 + t2) >>> 0;
      }
      h[0] += a; h[1] += b; h[2] += c; h[3] += d;
      h[4] += e; h[5] += f; h[6] += g; h[7] += k;
    }
    const out = new Uint8Array(32);
    const ov = new DataView(out.buffer);
    for (let i = 0; i < 8; i++) ov.setUint32(i * 4, h[i]);
    return out;
  }

  // Fail closed: without a landing origin there is nowhere to sign in.
  function landingOk() {
    return /^https?:\/\/[^\/?#@\s]+$/.test(landing);
  }

  // Fail closed: without the workshop's chat site there is no ticket page to show.
  function ticketsOk() {
    return /^https?:\/\/[^\/?#@\s]+$/.test(tickets);
  }

  function showSignIn(text) {
    S.view = "signin";
    stopStream();
    header("New ticket", null);
    filebar.hidden = true;
    closeModal();
    log.replaceChildren();
    if (!landingOk()) {
      log.append(bot("Signing in is not set up for this wizard, so it cannot open."));
      return;
    }
    log.append(bot(text || "Sign in with GitHub to start a ticket."));
    log.append(row(button("Sign in", "p", signIn)));
  }

  function signedOut(text) {
    S.session = null;
    showSignIn(text);
  }

  // Opens the landing site's sign-in in a pop-up, with the challenge of a
  // verifier only this page holds. It runs in the press itself, so the
  // pop-up is not blocked.
  function signIn() {
    if (!landingOk()) return;
    const bytes = new Uint8Array(32);
    crypto.getRandomValues(bytes);
    const verifier = b64url(bytes);
    const challenge = b64url(sha256(new TextEncoder().encode(verifier)));
    const url =
      landing + "/auth/frame?origin=" + encodeURIComponent(location.origin) + "&challenge=" + challenge;
    const popup = window.open(url, "industry-sign-in", "popup,width=520,height=680");
    if (!popup) {
      tell("The sign-in window was blocked. Allow pop-ups for this page, then press Sign in again.");
      return;
    }
    signin.verifier = verifier;
    signin.popup = popup;
    tell("");
    watchPopup(popup);
  }

  // A sign-in that went by way of GitHub can lose its way back to this
  // page. When the window closes without a code, say what to do.
  async function watchPopup(popup) {
    while (signin.popup === popup) {
      await sleep(500);
      if (signin.popup === popup && popup.closed) {
        signin.popup = null;
        signin.verifier = null;
        tell("The sign-in window closed. If you signed in there, press Sign in again to carry on here.");
      }
    }
  }

  // The code is taken only from the landing site, and only from the pop-up
  // this page opened. It is traded with this page's own verifier, once.
  async function onMessage(event) {
    if (onTicket(event)) return;
    if (event.origin !== landing) return;
    if (!signin.popup || event.source !== signin.popup) return;
    const data = event.data;
    const code = data && typeof data === "object" ? data.code : null;
    if (typeof code !== "string" || !code) return;
    const verifier = signin.verifier;
    signin.verifier = null;
    signin.popup = null;
    if (!verifier) return;
    const r = await call("POST", "session", { code, verifier });
    if (r.status === 200 && typeof r.body.session === "string" && r.body.session) {
      S.session = r.body.session;
      await openList();
      return;
    }
    failed(r);
  }

  // The ticket's page asks for the session when it is ready, and says when
  // it ended. Only that frame is answered, on its exact origin. Gives
  // whether the message was the frame's.
  function onTicket(event) {
    if (!S.ticket || !ticketsOk()) return false;
    if (event.origin !== tickets || event.source !== S.ticket.frame.contentWindow) return false;
    const data = event.data;
    if (!data || typeof data !== "object") return true;
    if (data.signed_out === true) {
      signedOut();
    } else if (data.ready === true && S.session) {
      S.ticket.frame.contentWindow.postMessage({ session: S.session, filed: S.ticket.fresh }, tickets);
    }
    return true;
  }

  // ---- the start: drafts, or feature or bug ----

  async function openList() {
    stopStream();
    S.draft = null;
    S.lines = new Map();
    S.filed = null;
    S.waiting = false;
    const r = await call("GET", "drafts");
    if (r.status !== 200) {
      failed(r);
      return;
    }
    S.me = r.body;
    if (!Array.isArray(S.me.drafts)) S.me.drafts = [];
    showStart();
  }

  function showStart() {
    S.view = "start";
    header("New ticket", null);
    filebar.hidden = true;
    closeModal();
    box.placeholder = PLACEHOLDER.start;
    log.replaceChildren();
    const me = S.me;
    const n = me.drafts.length;
    // Someone who cannot open issues is told so before anything else.
    const notice = me.notice || (me.can_file ? "" : CANNOT_FILE);
    if (notice) log.append(bot(notice));
    if (n > 0) {
      const hi = `Hi ${me.login}. You have ${n} ${drafts(n)} here.`;
      log.append(bot(me.can_file ? hi + " Carry on with one, or start a new ticket." : hi));
      log.append(el("h2", "sub", "Your drafts"));
      const now = Date.now() / 1000;
      for (const d of me.drafts) log.append(draftCard(d, now));
      const end = row(button("Discard all", "d", askDiscardAll));
      end.classList.add("spread");
      if (me.can_file) end.append(button("Start a new ticket", "p", () => kindChoice(false)));
      log.append(end);
    } else if (me.can_file) {
      kindChoice(true);
    }
    if (S.pending) log.append(el("div", "b me", S.pending));
  }

  function draftCard(d, now) {
    const c = el("div", "card");
    const head = el("p", "card-head");
    head.append(el("b", null, d.title || "(not named yet)"), " ");
    head.append(el("span", "muted", `${d.kind} · ${ago(d.touched, now)}`));
    c.append(head);
    if (d.expiry && d.expiry.state === "soon") {
      const left = d.expiry.days_left;
      c.append(el("p", "muted", `Untouched drafts go after 30 days. This one goes in ${left} ${left === 1 ? "day" : "days"}.`));
    }
    c.append(row(button("Carry on", "p", () => openDraft(d.id)), button("Discard", "d", () => discard(d.id))));
    return c;
  }

  // Feature or bug, asked as the first question. With drafts listed, it
  // comes after "Start a new ticket".
  function kindChoice(greet) {
    S.view = "start";
    if (!greet) {
      log.replaceChildren();
      tell("");
    }
    const ask = "Is this something new or better, or is something broken?";
    log.append(bot(greet ? `Hi ${S.me.login}. ${ask}` : ask));
    log.append(
      chips([
        ["Something new or better", () => start("feature")],
        ["Something is broken", () => start("bug")],
      ]),
    );
    if (S.pending) log.append(el("div", "b me", S.pending));
  }

  async function start(kind) {
    const r = await call("POST", "drafts", { kind });
    if (r.status !== 201) {
      failed(r);
      return;
    }
    await openDraft(r.body.id);
    if (S.pending && S.draft) {
      box.value = S.pending;
      S.pending = null;
      await send();
    }
  }

  async function discard(id) {
    const r = await call("DELETE", "drafts/" + id);
    if (r.status !== 200) {
      failed(r);
      return;
    }
    tell("");
    await openList();
  }

  function askDiscardAll() {
    const n = S.me.drafts.length;
    openModal(
      `Discard all ${n} ${drafts(n)}?`,
      "They were never filed, so nothing changes on GitHub. This can't be undone.",
      [
        button("Keep them", null, closeModal),
        button(`Discard all ${n}`, "d", async () => {
          const r = await call("POST", "drafts/discard-all", { count: n });
          closeModal();
          if (r.status !== 200) failed(r);
          else tell("");
          await openList();
        }),
      ],
    );
  }

  // ---- one draft ----

  async function openDraft(id) {
    const got = await load(id);
    if (got !== "ok") return;
    S.view = "talk";
    tell("");
    render();
    follow(id);
  }

  // Reads the draft as it is now. An answer older than one asked for since
  // is dropped.
  // Gives "ok" (drawn next), "dropped" or "failed".
  async function load(id) {
    const n = ++S.loads;
    const r = await call("GET", "drafts/" + id);
    if (n !== S.loads) return "dropped";
    if (r.status !== 200 || !r.body.draft) {
      if (r.status === 404) {
        tell(r.body.error || GENERIC);
        await openList();
      } else if (r.status !== 401) tell(r.body.error || GENERIC);
      return "failed";
    }
    // Another draft's stream position means nothing for this one.
    if (!S.draft || S.draft.id !== r.body.draft.id) S.last = 0;
    S.draft = r.body.draft;
    // Every caller draws it at once, so this is the version shown.
    S.shown = S.draft.version;
    S.behind = false;
    S.lines = new Map();
    let top = 0;
    for (const l of r.body.lines || []) {
      S.lines.set(l.seq, l);
      top = Math.max(top, l.seq);
    }
    S.last = Math.max(S.last, top);
    const talk = [...S.lines.values()].filter((l) => !l.superseded && l.who !== "card");
    const lastLine = talk[talk.length - 1];
    S.waiting = !!r.body.busy && !!lastLine && lastLine.who === "person";
    if (S.draft.filed_number) {
      S.filed = { number: S.draft.filed_number, url: S.draft.filed_url, title: S.draft.title, fresh: false };
      S.view = "filed";
    }
    return "ok";
  }

  async function reload() {
    if (!S.draft) return;
    const view = S.view;
    const got = await load(S.draft.id);
    if (got === "ok") {
      if (S.view !== "filed") S.view = view === "review" && S.draft.title ? "review" : view;
      render();
    } else if (got === "failed" && S.draft) {
      // Still behind: the file button stays off, and the page says why.
      tell(NO_REFRESH);
      updateFile();
    }
  }

  // Draws the open draft. An open question (Close, Discard all) stays open.
  function render() {
    if (S.view === "review") return renderReview();
    if (S.view === "filed") return renderFiled();
    renderTalk();
  }

  function renderTalk() {
    const d = S.draft;
    header("New ticket", "Draft saved");
    filebar.hidden = true;
    box.placeholder = PLACEHOLDER.talk;
    log.replaceChildren();
    // The kind was the first answer, made by a button.
    const other = d.kind === "bug" ? "Actually it's something new or better" : "Actually it's a bug";
    log.append(mine(KIND_WORDS[d.kind] || d.kind, () => retype(other)));
    log.append(bot(FIRST_QUESTION[d.kind] || FIRST_QUESTION.feature));
    const live = [...S.lines.values()].filter((l) => !l.superseded).sort((a, b) => a.seq - b.seq);
    const cards = live.filter((l) => l.who === "card");
    const lastCard = cards[cards.length - 1];
    const talk = live.filter((l) => l.who !== "card");
    const latest = talk[talk.length - 1];
    for (const l of live) {
      if (l.who === "person") log.append(mine(l.text, () => change(l)));
      else if (l.who === "wizard") log.append(bot(l.text));
      else if (l.who === "note") log.append(el("p", "note", l.text));
      // A card walked back takes the ticket text with it: an older card
      // that still stands is not the ticket.
      else if (l.who === "card" && l === lastCard && d.title) log.append(cardLine(l));
      // The buttons the wizard offered, under its latest answer only.
      if (l === latest && l.who === "wizard" && !S.waiting && offers(l)) {
        log.append(choiceChips(l.choices, l.issue));
      }
    }
    if (S.waiting) log.append(thinking("Thinking…"));
    else if (d.title) log.append(chips([["Review ticket", review]]));
    log.scrollTop = log.scrollHeight;
  }

  function offers(l) {
    return (Array.isArray(l.choices) && l.choices.length > 0) || issueHref(l.issue) !== null;
  }

  // The address of open issue `n`, or null when it is no issue number or
  // the page has nowhere safe to open one.
  function issueHref(n) {
    if (!Number.isInteger(n) || n < 1) return null;
    if (!/^https?:\/\/[^\/?#@\s]+\/[^?#@\s]*\{n\}$/.test(issueLink)) return null;
    return issueLink.replace("{n}", String(n));
  }

  // What the wizard found, as buttons, and always a way to say it is
  // something else. A press says the words, as typing them would. An open
  // issue the wizard found comes first, as a link that opens it in its own
  // tab: the draft stays here to come back to.
  function choiceChips(choices, issue) {
    const list = Array.isArray(choices) ? choices : [];
    const items = list.filter((c) => typeof c === "string" && c).map((c) => [c, () => say(c, false)]);
    if (!list.some((c) => typeof c === "string" && c.toLowerCase() === NOT_THIS.toLowerCase())) {
      items.push([NOT_THIS, () => say(NOT_THIS, false)]);
    }
    const c = chips(items);
    const href = issueHref(issue);
    if (href) {
      const a = el("a", "chip go", `Go to issue #${issue} instead`);
      a.href = href;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      c.prepend(a);
    }
    return c;
  }

  function mine(text, onChange) {
    const b = el("div", "b me");
    b.append(el("span", null, text));
    const c = el("button", "chg", "change");
    c.type = "button";
    c.addEventListener("click", onChange);
    b.append(c);
    return b;
  }

  function cardLine(l) {
    const c = el("div", "card small");
    c.append(el("span", "muted", "The ticket so far"), el("b", "card-title", l.text));
    return c;
  }

  function retype(text) {
    box.value = text;
    box.focus();
  }

  // Walks back to one of the person's answers: what came after it is set
  // aside, and the answer is put back in the box to say again.
  async function change(line) {
    const r = await call("POST", "drafts/" + S.draft.id + "/change", { step: line.step, version: S.shown });
    if (r.status !== 200) {
      failed(r);
      return;
    }
    // Its own step from the version shown: the card is the same.
    S.shown = r.body.version;
    tell("");
    retype(line.text);
    await reload();
  }

  function review() {
    S.view = "review";
    S.reviewFrom = S.last;
    tell("");
    render();
  }

  function renderReview() {
    const d = S.draft;
    header("New ticket", "Not filed yet");
    box.placeholder = PLACEHOLDER.review;
    log.replaceChildren();
    const audience = (S.me && S.me.audience) || "";
    const lead = ["This is exactly what would be filed.", audience, "Change anything by telling me."];
    log.append(bot(lead.filter(Boolean).join(" ")));
    const c = el("div", "card");
    c.append(el("b", "card-title", d.title || "(not named yet)"));
    const kind = d.kind === "bug" ? "Bug" : "Feature";
    c.append(el("p", "muted", d.part ? `${kind} · ${d.part}` : kind));
    c.append(el("p", "muted", SHAPED));
    c.append(el("p", "card-body", d.body || ""));
    log.append(c);
    // What was said since the review opened: the answer to a change.
    const since = [...S.lines.values()]
      .filter((l) => !l.superseded && l.seq > S.reviewFrom && (l.who === "wizard" || l.who === "note"))
      .sort((a, b) => a.seq - b.seq);
    const answer = since[since.length - 1];
    if (answer) log.append(answer.who === "note" ? el("p", "note", answer.text) : bot(answer.text));
    if (S.waiting) log.append(thinking("Changing the ticket…"));
    filebar.hidden = false;
    updateFile();
  }

  // The dock moves to the new ticket's page, whose chat carries on from
  // here. Without the workshop's chat site to frame, it says where the ticket is.
  function renderFiled() {
    const f = S.filed;
    header(f.title || "New ticket", null);
    filebar.hidden = true;
    box.placeholder = PLACEHOLDER.start;
    log.replaceChildren();
    if (showTicket(f)) return;
    log.append(bot(`Filed as #${f.number}. Nothing is being worked on yet.`));
    const end = row();
    if (f.url && /^https:\/\//.test(f.url)) {
      const a = el("a", "btn", `Open #${f.number} on GitHub`);
      a.href = f.url;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      end.append(a);
    }
    end.append(button("Start a new ticket", "p", openList));
    log.append(end);
  }

  // Holds ticket `f`'s page in the frame form. Its address names the
  // factory and the number, never the session: that goes by message once
  // the page asks (`onTicket`). Gives whether it is shown.
  function showTicket(f) {
    if (!ticketsOk()) return false;
    const frame = el("iframe", "ticket-frame");
    frame.title = `#${f.number}`;
    frame.referrerPolicy = "no-referrer";
    frame.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox");
    frame.src = tickets + "/" + encodeURIComponent(factory) + "/ticket/" + f.number + "?frame=1";
    S.ticket = { frame, fresh: !!f.fresh };
    form.hidden = true;
    log.classList.add("framed");
    log.append(frame);
    return true;
  }

  // Sends what was typed. It only ever says it: no answer typed here files
  // a ticket, whatever its words.
  async function send() {
    const text = box.value.trim();
    if (!text || S.sending) return;
    if (!S.session) {
      tell("Sign in to carry on. What you typed stays in the box.");
      return;
    }
    if (S.view === "filed") {
      tell("This ticket was filed. It carries on on its page.");
      return;
    }
    if (S.view === "start" || !S.draft) {
      if (!S.me || !S.me.can_file) {
        tell((S.me && S.me.notice) || CANNOT_FILE);
        return;
      }
      // Feature or bug comes first. What was typed waits for the answer.
      S.pending = text;
      box.value = "";
      kindChoice(S.me.drafts.length === 0);
      return;
    }
    await say(text, true);
  }

  // Says `text` in the open draft, typed or pressed, with the version the
  // person saw. Telling a change from the review stays in the review.
  async function say(text, typed) {
    if (S.sending || !S.draft || S.view === "filed") return;
    S.sending = true;
    busy(sendButton, true);
    const r = await call("POST", "drafts/" + S.draft.id + "/say", { text, version: S.shown });
    S.sending = false;
    busy(sendButton, false);
    sendButton.disabled = false;
    if (r.status === 202) {
      if (typed) box.value = "";
      // Its own step from the version shown: the card is the same.
      S.shown = r.body.version;
      S.waiting = true;
      if (S.view !== "review") S.view = "talk";
      tell("");
      render();
      return;
    }
    failed(r);
  }

  // The one call that files, run by the file button alone.
  async function fileIt() {
    if (!canFile()) return;
    S.filing = true;
    updateFile();
    tell("");
    const r = await call("POST", "drafts/" + S.draft.id + "/file", { version: S.shown });
    S.filing = false;
    updateFile();
    if (r.status === 200 && r.body.number) {
      S.filed = { number: r.body.number, url: r.body.url, title: S.draft.title, fresh: true };
      stopStream();
      S.view = "filed";
      render();
      return;
    }
    failed(r);
  }

  // ---- Close ----

  function askLeave() {
    if (S.view === "filed") {
      openList();
      return;
    }
    if (!S.draft) {
      if (S.view === "start" && S.me && S.me.drafts.length > 0 && !log.querySelector(".card")) {
        showStart();
        return;
      }
      openModal(
        "No ticket is open",
        "Nothing has been filed. Nothing goes to GitHub.",
        [button("Stay", "p", closeModal)],
        "The dock's own close hides the wizard.",
      );
      return;
    }
    const id = S.draft.id;
    openModal(
      "Leave this ticket?",
      "Nothing has been filed. Nothing goes to GitHub.",
      [
        button("Throw it away", "d", async () => {
          stopStream();
          closeModal();
          await discard(id);
        }),
        button("Keep it for later", null, async () => {
          const r = await call("POST", "drafts/" + id + "/keep");
          closeModal();
          if (r.status !== 200) {
            failed(r);
            return;
          }
          await openList();
        }),
        button("Stay", "p", closeModal),
      ],
      "Kept drafts show under \"Your drafts\" next time you open New ticket.",
    );
  }

  function openModal(title, text, buttons, foot) {
    modal.replaceChildren();
    const h = el("h2", "modal-title", title);
    h.id = "modal-title";
    modal.append(h, el("p", "muted", text), row(...buttons));
    if (foot) modal.append(el("p", "muted", foot));
    modal.hidden = false;
    log.hidden = true;
    const last = buttons[buttons.length - 1];
    if (last) last.focus();
  }

  function closeModal() {
    modal.hidden = true;
    modal.replaceChildren();
    log.hidden = false;
  }

  // ---- following a draft as it changes ----

  function stopStream() {
    if (S.stream) S.stream.abort();
    S.stream = null;
  }

  // Reads the draft's stream, and opens it again when it ends, from the
  // last line seen.
  async function follow(id) {
    stopStream();
    const ctl = new AbortController();
    S.stream = ctl;
    let pause = 1000;
    while (S.stream === ctl && S.session) {
      let res;
      try {
        res = await fetch(api + "drafts/" + id + "?after=" + S.last, {
          headers: { "X-Industry-Session": S.session },
          credentials: "omit",
          cache: "no-store",
          signal: ctl.signal,
        });
      } catch (_) {
        if (ctl.signal.aborted) return;
        await sleep(pause);
        pause = Math.min(pause * 2, 30000);
        continue;
      }
      if (S.stream !== ctl) return;
      if (res.status === 401) {
        let why;
        try {
          why = (await res.json()).error;
        } catch (_) {
          why = undefined;
        }
        signedOut(why);
        return;
      }
      if (res.status === 404) {
        gone();
        return;
      }
      if (!res.ok || !res.body) {
        await sleep(pause);
        pause = Math.min(pause * 2, 30000);
        continue;
      }
      const end = await readStream(res.body, ctl);
      if (end === "stop" || ctl.signal.aborted) return;
      if (end === "error") pause = 30000;
      else pause = 1000;
      await sleep(pause);
    }
  }

  async function readStream(body, ctl) {
    const reader = body.getReader();
    const dec = new TextDecoder();
    let buf = "";
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return "ended";
        buf += dec.decode(value, { stream: true });
        let nl;
        while ((nl = buf.indexOf("\n")) >= 0) {
          const text = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!text) continue;
          let frame;
          try {
            frame = JSON.parse(text);
          } catch (_) {
            continue;
          }
          if (S.stream !== ctl) return "stop";
          const end = onFrame(frame);
          if (end) {
            reader.cancel().catch(() => {});
            return end;
          }
        }
      }
    } catch (_) {
      return ctl.signal.aborted ? "stop" : "ended";
    }
  }

  function onFrame(f) {
    if (!f || typeof f !== "object") return null;
    if (f.gone) {
      gone();
      return "stop";
    }
    if (typeof f.error === "string") {
      if (f.sign_in) {
        signedOut(f.error);
        return "stop";
      }
      tell(f.error);
      return "error";
    }
    if (typeof f.seq === "number") {
      S.lines.set(f.seq, f);
      S.last = Math.max(S.last, f.seq);
      if (f.who === "wizard" || f.who === "note") S.waiting = false;
      if (S.view === "talk" || S.view === "review") render();
      return null;
    }
    // A new version: a new card, or a change from another tab. The page
    // reads it before anything more is sent with it.
    if (typeof f.version === "number") newer(f.version);
    return null;
  }

  function gone() {
    stopStream();
    tell("This draft is no longer here. It was thrown away, or it went after 30 days untouched.");
    openList();
  }

  // ---- wiring ----

  form.addEventListener("submit", (e) => {
    e.preventDefault();
    send();
  });
  box.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  });
  closeButton.addEventListener("click", askLeave);
  backButton.addEventListener("click", () => {
    S.view = "talk";
    render();
  });
  fileButton.addEventListener("click", fileIt);
  window.addEventListener("message", onMessage);
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !modal.hidden) closeModal();
  });

  showSignIn();
})();
