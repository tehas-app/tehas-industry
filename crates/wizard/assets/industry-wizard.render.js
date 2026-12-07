// Draws the ticket wizard's dock from the page store: its head, the log of
// the open view, an open question, what the page says, the box and the
// file bar. The sign-in, the reads, the presses and the draft's stream run
// here and write the store; the model (industry-wizard.model.js) says what
// each view holds. Nothing here writes to GitHub: the one press that files
// is the file button's, in its own bar.
//
// After filing, the dock holds the ticket's page on the workshop's chat
// site in a frame of its own, and posts it the session when that frame
// asks, to its exact origin. The session is never in an address.
import {
  For,
  Show,
  action,
  createEffect,
  createMemo,
  createOptimistic,
  createRoot,
  flush,
  getOwner,
  html,
  onCleanup,
  runWithOwner,
} from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { view } from "../../../vendor/tehas/host/fun/kit/parts.js";
import { stream } from "../../../vendor/tehas/host/fun/kit/stream.js";
import { asks } from "../../../crates/workshop/assets/industry-ask.render.js";
import { useWizard } from "./industry-wizard.state.js";
import { DRAFT, GET, call } from "./industry-wizard.wire.js";
import {
  CANNOT_FILE,
  GENERIC,
  GONE,
  NO_REFRESH,
  PLACEHOLDER,
  UNREACHABLE,
  NO_TICKET,
  canFile,
  challengeOf,
  discardAllAsk,
  b64url,
  errorOf,
  filedBlocks,
  frameOf,
  headOf,
  isOrigin,
  kindBlocks,
  leaveAsk,
  loaded,
  reviewBlocks,
  signinBlocks,
  signinUrl,
  startBlocks,
  talkBlocks,
  ticketUrl,
} from "./industry-wizard.model.js";

// The shape a call to the wizard's API answers with, as the service builds
// it (crates/wizard/src/web.rs: list, draft_json and show, and the
// refusals). A reply carries some of these fields: a refusal is the one
// error shape (#2093), its sentence the `title`, and may add `version`,
// `stale` or `busy`. The draft
// and its lines are the store's shapes (industry-wizard.state.js).
/**
 * @typedef {{ title?: string, sign_in?: boolean, stale?: boolean, busy?: boolean,
 *   version?: number, step?: number, superseded?: number, card_cleared?: boolean,
 *   session?: string, id?: number, number?: number, url?: string,
 *   count?: number, discarded?: boolean | number, filing?: number, kept?: boolean,
 *   draft?: import("./industry-wizard.state.js").Draft,
 *   lines?: import("./industry-wizard.state.js").Line[],
 *   login?: string, can_file?: boolean, audience?: string, notice?: string,
 *   drafts?: import("./industry-wizard.state.js").Draft[] }} Reply
 */

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const mount = view((props) => {
  const { state: S, actions: A } = useWizard();
  const owner = getOwner();
  // The island reads each as a String (industry-wizard.js), or leaves it out.
  const text = (/** @type {unknown} */ v) => (typeof v === "string" ? v : "");
  const factory = text(props.factory);
  const landing = text(props.landing);
  // The workshop's chat site, whose ticket pages the dock frames after filing.
  const tickets = text(props.tickets);
  // Where an existing issue opens, with {n} for its number.
  const issueLink = text(props.issue);
  const api = "/api/" + encodeURIComponent(factory) + "/";

  // A press on its way: its button greys out and turns (theme-industry.css).
  const [sending, setSending] = createOptimistic(false);
  const [filing, setFiling] = createOptimistic(false);
  // Not drawn: a second press of the same kind does nothing until the
  // answer is back, an answer older than one asked since is dropped, the
  // sign-in's verifier and window, the draft's stream, and the parts the
  // page moves itself.
  let saying = false;
  let filingNow = false;
  let loads = 0;
  const signin = { verifier: /** @type {string | null} */ (null), popup: /** @type {Window | null} */ (null) };
  /** @type {{ id: number, stop: (() => void) | null, timer: ReturnType<typeof setTimeout>, rest: number } | null} */
  let following = null;
  /** @type {HTMLTextAreaElement} */
  let box;
  /** @type {HTMLElement} */
  let logEl;
  /** @type {HTMLElement} */
  let modalEl;
  /** @type {HTMLIFrameElement | null} */
  let frameEl = null;

  const tell = (text) => A.say(text);

  // ---- the API ----

  const pressing = action(function* (method, path, body, sign) {
    if (sign === "send") setSending(true);
    if (sign === "file") setFiling(true);
    return yield call(method, api + path, body);
  });

  /** @returns {Promise<{ status: number, body: Reply }>} */
  async function post(method, path, body, sign) {
    const r = await pressing(method, path, body, sign);
    if (r.status === 401) signedOut(r.body.title);
    return r;
  }

  // A read, through the kit's feed of its address (industry-ask.render.js).
  const ask = asks(owner);
  /** @returns {Promise<{ status: number, body: Reply }>} */
  async function get(path) {
    const a = await ask(api + path, GET);
    const r = a.ok ? { status: a.status, body: a.data } : { status: 0, body: { title: UNREACHABLE } };
    if (r.status === 401) signedOut(r.body.title);
    return r;
  }

  // A refusal is shown in the service's own words. A stale draft is read
  // again, so the page shows the card as it is now. Nothing is sent again.
  function failed(r) {
    if (r.status === 401) return;
    tell(errorOf(r.body));
    if (r.status === 409 && r.body.stale) {
      A.behind();
      flush();
      reload();
    } else if (typeof r.body.version === "number") newer(r.body.version);
  }

  // A version past the one drawn only reads the draft again. It is never
  // sent before the person has seen what it holds.
  function newer(version) {
    if (!S.draft || version <= S.shown) return;
    A.behind();
    flush();
    reload();
  }

  // ---- signing in ----

  function showSignIn(text) {
    A.show("signin");
    stopStream();
    A.ask(null);
    A.blocks(signinBlocks(landing, text));
    flush();
  }

  function signedOut(text) {
    A.signedOut();
    showSignIn(text);
  }

  // Opens the landing site's sign-in in a pop-up, with the challenge of a
  // verifier only this page holds. It runs in the press itself, so the
  // pop-up is not blocked.
  function signIn() {
    if (!isOrigin(landing)) return;
    const bytes = new Uint8Array(32);
    crypto.getRandomValues(bytes);
    const verifier = b64url(bytes);
    const popup = window.open(signinUrl(landing, location.origin, challengeOf(verifier)), "industry-sign-in", "popup,width=520,height=680");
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
    const r = await post("POST", "session", { code, verifier });
    if (r.status === 200 && typeof r.body.session === "string" && r.body.session) {
      A.signedIn(r.body.session);
      flush();
      await openList();
      return;
    }
    failed(r);
  }

  // Whether the dock holds the ticket's page in its frame.
  const framing = () => S.view === "filed" && !!S.filed && isOrigin(tickets);

  // The ticket's page asks for the session when it is ready, and says when
  // it ended. Only that frame is answered, on its exact origin. Gives
  // whether the message was the frame's.
  function onTicket(event) {
    if (!framing() || !frameEl) return false;
    if (event.origin !== tickets || event.source !== frameEl.contentWindow) return false;
    const data = event.data;
    if (!data || typeof data !== "object") return true;
    if (data.signed_out === true) {
      signedOut();
    } else if (data.ready === true && S.session) {
      frameEl.contentWindow.postMessage({ session: S.session, filed: !!S.filed.fresh }, tickets);
    }
    return true;
  }

  // ---- the start: drafts, or feature or bug ----

  async function openList() {
    stopStream();
    A.closed();
    flush();
    const r = await get("drafts");
    if (r.status !== 200) {
      failed(r);
      return;
    }
    A.listed(r.body);
    flush();
    showStart();
  }

  function showStart() {
    A.show("start");
    A.ask(null);
    A.blocks(startBlocks(S.me, S.pending, Date.now() / 1000));
    flush();
  }

  // Feature or bug, asked as the first question. With drafts listed, it
  // comes after "Start a new ticket" in place of them.
  function kindChoice(greet) {
    A.show("start");
    if (!greet) tell("");
    A.blocks(kindBlocks(greet, S.me.login, S.pending), greet);
    flush();
  }

  async function start(kind) {
    const r = await post("POST", "drafts", { kind });
    if (r.status !== 201) {
      failed(r);
      return;
    }
    await openDraft(r.body.id);
    if (S.pending && S.draft) {
      box.value = S.pending;
      A.hold(null);
      flush();
      await send();
    }
  }

  async function discard(id) {
    const r = await post("DELETE", "drafts/" + id);
    if (r.status !== 200) {
      failed(r);
      return;
    }
    tell("");
    await openList();
  }

  function askDiscardAll() {
    A.ask(discardAllAsk(S.me.drafts.length));
  }

  async function discardAll(n) {
    const r = await post("POST", "drafts/discard-all", { count: n });
    closeModal();
    if (r.status !== 200) failed(r);
    else tell("");
    await openList();
  }

  // ---- one draft ----

  async function openDraft(id) {
    const got = await load(id);
    if (got !== "ok") return;
    A.show("talk");
    tell("");
    flush();
    follow(id);
  }

  // Reads the draft as it is now. An answer older than one asked for since
  // is dropped. Gives "ok" (drawn next), "dropped" or "failed".
  async function load(id) {
    const n = ++loads;
    const r = await get("drafts/" + id);
    if (n !== loads) return "dropped";
    if (r.status !== 200 || !r.body.draft) {
      if (r.status === 404) {
        tell(errorOf(r.body));
        await openList();
      } else if (r.status !== 401) tell(errorOf(r.body));
      return "failed";
    }
    A.loaded(loaded(S.draft, S.last, r.body));
    flush();
    return "ok";
  }

  async function reload() {
    if (!S.draft) return;
    const was = S.view;
    const got = await load(S.draft.id);
    if (got === "ok") {
      if (S.view !== "filed") A.show(was === "review" && S.draft.title ? "review" : was);
      flush();
    } else if (got === "failed" && S.draft) {
      // Still behind: the file button stays off, and the page says why.
      tell(NO_REFRESH);
    }
  }

  function retype(text) {
    box.value = text;
    box.focus();
  }

  // Walks back to one of the person's answers: what came after it is set
  // aside, and the answer is put back in the box to say again.
  async function change(line) {
    const r = await post("POST", "drafts/" + S.draft.id + "/change", { step: line.step, version: S.shown });
    if (r.status !== 200) {
      failed(r);
      return;
    }
    // Its own step from the version shown: the card is the same.
    A.shown(r.body.version);
    tell("");
    flush();
    retype(line.text);
    await reload();
  }

  function review() {
    A.review(S.last);
    tell("");
    flush();
  }

  // Sends what was typed. It only ever says it: no answer typed here files
  // a ticket, whatever its words.
  async function send() {
    const text = box.value.trim();
    if (!text || saying) return;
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
      A.hold(text);
      box.value = "";
      flush();
      kindChoice(S.me.drafts.length === 0);
      return;
    }
    await say(text, true);
  }

  // Says `text` in the open draft, typed or pressed, with the version the
  // person saw. Telling a change from the review stays in the review.
  async function say(text, typed) {
    if (saying || !S.draft || S.view === "filed") return;
    saying = true;
    const r = await post("POST", "drafts/" + S.draft.id + "/say", { text, version: S.shown }, "send");
    saying = false;
    if (r.status === 202) {
      if (typed) box.value = "";
      // Its own step from the version shown: the card is the same.
      A.shown(r.body.version);
      A.waiting(true);
      if (S.view !== "review") A.show("talk");
      tell("");
      flush();
      return;
    }
    failed(r);
  }

  // The one call that files, run by the file button alone.
  async function fileIt() {
    if (filingNow || !canFile(S, false)) return;
    filingNow = true;
    tell("");
    flush();
    const r = await post("POST", "drafts/" + S.draft.id + "/file", { version: S.shown }, "file");
    filingNow = false;
    if (r.status === 200 && r.body.number) {
      A.filed({ number: r.body.number, url: r.body.url, title: S.draft.title, fresh: true });
      stopStream();
      flush();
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
      if (S.view === "start" && S.me && S.me.drafts.length > 0 && !S.blocks.some((b) => b.t === "draft")) {
        showStart();
        return;
      }
      A.ask(NO_TICKET);
      return;
    }
    A.ask(leaveAsk(S.draft.id));
  }

  async function throwAway(id) {
    stopStream();
    closeModal();
    await discard(id);
  }

  async function keep(id) {
    const r = await post("POST", "drafts/" + id + "/keep");
    closeModal();
    if (r.status !== 200) {
      failed(r);
      return;
    }
    await openList();
  }

  function closeModal() {
    A.ask(null);
    flush();
  }

  // ---- following a draft as it changes ----

  function stopStream() {
    if (following) {
      clearTimeout(following.timer);
      following.stop?.();
    }
    following = null;
  }

  // Follows the draft's stream (kit/stream.js), and opens it again when it
  // ends, from the last line seen: the address names that line, so each
  // connection is a stream of its own, asked a second after the last one
  // ended or broke, or 30 s after one that said a failure. The kit waits
  // between connects that fail.
  function follow(id) {
    stopStream();
    const f = { id, stop: null, timer: 0, rest: 1000 };
    following = f;
    connect(f);
  }

  function connect(f) {
    if (following !== f || !S.session) return;
    f.rest = 1000;
    runWithOwner(owner, () =>
      createRoot((dispose) => {
        f.stop = dispose;
        const live = stream(api + "drafts/" + f.id + "?after=" + S.last, { ...DRAFT, on: onFrame });
        // A stream that answered 2xx and is connecting again or failed has
        // ended or broken: the kit would ask the same address again.
        createEffect(
          () => /** @type {const} */ ([live.state(), live.status()]),
          ([state, status]) => {
            if ((state === "connecting" || state === "error") && status >= 200 && status < 300) {
              dispose();
              f.stop = null;
              if (following === f) f.timer = setTimeout(() => connect(f), f.rest);
            }
          },
        );
        createEffect(
          () => live.error(),
          (e) => {
            const status = e && /** @type {{ status?: number }} */ (e).status;
            if (status === 401) signedOut(/** @type {{ data?: { title?: string } }} */ (e).data?.title);
            else if (status === 404) gone();
          },
        );
      }),
    );
  }

  function onFrame(event) {
    const f = frameOf(event.data);
    if (!f) return;
    if (f.is === "gone") gone();
    else if (f.is === "signout") signedOut(f.text);
    else if (f.is === "error") {
      tell(f.text);
      if (following) following.rest = 30000;
    } else if (f.is === "line") A.line(f.line);
    // A new version: a new card, or a change from another tab. The page
    // reads it before anything more is sent with it.
    else newer(f.version);
  }

  function gone() {
    stopStream();
    tell(GONE);
    openList();
  }

  // ---- drawing ----

  const acts = {
    signIn,
    start,
    openDraft,
    discard,
    askDiscardAll,
    kindChoice: () => kindChoice(false),
    say: (text) => say(text, false),
    review,
    openList,
    retype,
    change,
    closeModal,
    discardAll,
    throwAway,
    keep,
  };
  const run = (p) => () => acts[p.act](p.arg);
  const btn = (cls) => "btn" + (cls ? " " + cls : "");
  const chip = (cls) => "chip" + (cls ? " " + cls : "");

  const blocks = createMemo(() => {
    if (S.view === "talk" && S.draft) return talkBlocks(S.draft, S.lines, S.waiting, issueLink);
    if (S.view === "review" && S.draft) return reviewBlocks(S.draft, S.lines, S.reviewFrom, (S.me && S.me.audience) || "", S.waiting);
    if (S.view === "filed" && S.filed) return framing() ? [] : filedBlocks(S.filed);
    if (S.view === "talk" || S.view === "review") return [];
    return S.blocks;
  });
  const head = createMemo(() => headOf(S.view, S.filed));
  // The sign-in keeps the box's hint as it was.
  const placeholder = createMemo((was = PLACEHOLDER.start) => (S.view === "signin" ? was : PLACEHOLDER[S.view === "filed" ? "start" : S.view]));
  const fileable = () => canFile(S, filing());

  const presses = (list) => list.map((p) => html`<button class=${btn(p.cls)} type="button" onClick=${run(p)}>${p.label}</button>`);

  function draw(b) {
    switch (b.t) {
      // Bound as text, never Markdown: a reply has no live link, so one a
      // plugin skill shaped needs no other rule.
      case "bot":
        return html`<div class="b bot">${b.text}</div>`;
      case "thinking":
        return html`<div class="b bot thinking"><span class="dots" aria-hidden="true"><i></i><i></i><i></i></span><span>${b.text}</span></div>`;
      case "me":
        return html`<div class="b me">${b.text}</div>`;
      case "mine":
        return html`<div class="b me"><span>${b.text}</span><button class="chg" type="button" onClick=${run(b)}>change</button></div>`;
      case "note":
        return html`<p class="note">${b.text}</p>`;
      case "sub":
        return html`<h2 class="sub">${b.text}</h2>`;
      case "cardline":
        return html`<div class="card small"><span class="muted">The ticket so far</span><b class="card-title">${b.text}</b></div>`;
      case "ticket":
        return html`<div class="card"><b class="card-title">${b.title}</b><p class="muted">${b.kind}</p><p class="muted">${b.shaped}</p>${b.plugins ? html`<p class="muted">${b.plugins}</p>` : null}<p class="card-body">${b.body}</p></div>`;
      case "draft":
        return html`<div class="card"><p class="card-head"><b>${b.title}</b> <span class="muted">${b.meta}</span></p>${b.soon
            ? html`<p class="muted">${b.soon}</p>`
            : null}<div class="row">${presses([
            { label: "Carry on", cls: "p", act: "openDraft", arg: b.id },
            { label: "Discard", cls: "d", act: "discard", arg: b.id },
          ])}</div></div>`;
      case "row":
        return html`<div class=${b.spread ? "row spread" : "row"}>${b.link
            ? html`<a class="btn" href=${b.link.href} target="_blank" rel="noopener noreferrer">${b.link.text}</a>`
            : null}${presses(b.presses)}</div>`;
      case "chips":
        return html`<div class="chips">${b.issue
            ? html`<a class="chip go" href=${b.issue.href} target="_blank" rel="noopener noreferrer">${b.issue.text}</a>`
            : null}${b.presses.map((p) => html`<button class=${chip(p.cls)} type="button" onClick=${run(p)}>${p.label}</button>`)}</div>`;
    }
    return null;
  }

  // The talk follows its end, as each answer comes.
  createEffect(
    () => S.view === "talk" && blocks(),
    (talk) => {
      if (talk && logEl) logEl.scrollTop = logEl.scrollHeight;
    },
  );
  // An open question takes the focus to its last answer.
  createEffect(
    () => S.modal,
    (m) => {
      const last = m && modalEl ? modalEl.querySelector(".row button:last-child") : null;
      if (last) /** @type {HTMLElement} */ (last).focus();
    },
  );

  const onKey = (e) => {
    if (e.key === "Escape" && S.modal) closeModal();
  };
  window.addEventListener("message", onMessage);
  document.addEventListener("keydown", onKey);
  onCleanup(() => {
    window.removeEventListener("message", onMessage);
    document.removeEventListener("keydown", onKey);
    stopStream();
  });
  A.show("signin");
  A.blocks(signinBlocks(landing));

  const onSubmit = (e) => {
    e.preventDefault();
    send();
  };
  const onBoxKey = (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  };
  const back = () => {
    A.show("talk");
    flush();
  };

  return html`<main id="wizard" class="dock">
  <header class="top">
    <h1 id="title">${() => head().title}</h1>
    <span id="pill" class="pill" hidden=${() => !head().pill}>${() => head().pill}</span>
    <button id="close" class="x" type="button" onClick=${askLeave}>Close</button>
  </header>
  <section id="log" class=${() => (framing() ? "log framed" : "log")} aria-live="polite" hidden=${() => !!S.modal} ref=${(el) => (logEl = el)}><${For} each=${blocks}>${(b) => draw(b)}<//><${Show} when=${framing}><iframe
      class="ticket-frame"
      title=${() => "#" + S.filed.number}
      referrerpolicy="no-referrer"
      sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox"
      src=${() => ticketUrl(tickets, factory, S.filed.number)}
      ref=${(el) => (frameEl = el)}
    ></iframe><//></section>
  <section id="modal" class="modal" role="dialog" aria-modal="true" aria-labelledby="modal-title" hidden=${() => !S.modal} ref=${(el) => (modalEl = el)}><${For} each=${() => (S.modal ? [S.modal] : [])}>${(m) =>
    html`<h2 class="modal-title" id="modal-title">${m.title}</h2><p class="muted">${m.text}</p><div class="row">${presses(m.presses)}</div>${m.foot
      ? html`<p class="muted">${m.foot}</p>`
      : null}`}<//></section>
  <footer class="foot">
    <p id="said" class="said" role="status" hidden=${() => !S.said}>${() => S.said}</p>
    <form id="box" class="box" hidden=${framing} onSubmit=${onSubmit}>
      <label for="text" class="sr">Your message</label>
      <textarea id="text" rows="2" placeholder=${placeholder} onKeyDown=${onBoxKey} ref=${(el) => (box = el)}></textarea>
      <button id="send" class="btn send" type="submit" disabled=${sending} aria-busy=${() => (sending() ? "true" : undefined)}>Send</button>
    </form>
    <div id="filebar" class="file" hidden=${() => S.view !== "review"}>
      <button id="back" class="btn" type="button" onClick=${back}>Back to the talk</button>
      <button id="file" class="btn file-it" type="button" disabled=${() => !fileable()} aria-busy=${() => (filing() ? "true" : undefined)} onClick=${fileIt}>File it on GitHub</button>
    </div>
  </footer>
</main>`;
});
