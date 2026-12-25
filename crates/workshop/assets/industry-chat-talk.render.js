// Draws the conversation from the page store: who is at the controls, the
// log, what waits on the administrator with a button per choice, and the
// box. A message, a choice and taking control go to the server as actions,
// and the page draws what the server answers.
import {
  For,
  Show,
  action,
  createEffect,
  createMemo,
  createOptimistic,
  createSignal,
  flush,
  html,
  onCleanup,
} from "../../../vendor/tehas/host/fun/kit/vendor/solid.js";
import { view } from "../../../vendor/tehas/host/fun/kit/parts.js";
import { Swap } from "./swap.js";
import { followed, useChat, useEnv } from "./industry-chat.state.js";
import { WARNING, answerText, offText, presenceView, reasonOf } from "./industry-chat-talk.model.js";
import { waitUrl } from "./industry-chat-queue.model.js";
import { post } from "./industry-chat.wire.js";

// The longest message the box takes, and keeps.
const TEXT_MAX = 4000;
// How long a refused stream waits before it is asked for again.
const AGAIN_MS = 30000;

export const mount = view((_props, ctx) => {
  const { state, actions } = useChat();
  const { env } = useEnv();
  const who = createMemo(() => presenceView(state.presence, state.current));
  const reader = () => who().reader;
  // The box takes no words while no tab is open: they would be for no factory.
  const shut = () => reader() || state.current === null;
  const factory = () => state.factories.find((f) => f.name === state.current);
  // A press on its way: its button greys out and turns (theme-industry.css),
  // and a second press does nothing until the answer is back.
  const [sending, setSending] = createOptimistic(false);
  const [taking, setTaking] = createOptimistic(false);
  const [pressing, setPressing] = createOptimistic(/** @type {{ issue: number, choice: string } | null} */ (null));
  const [over, setOver] = createSignal(false);
  /** @type {HTMLElement} */
  let log;
  /** @type {HTMLTextAreaElement} */
  let box;
  /** @type {HTMLFormElement} */
  let compose;

  // --- the log follows its end ------------------------------------------
  //
  // Where the log is read only when the reader scrolls, and it is moved to
  // its end once a frame: reading it after every line would lay the page out
  // once per line, and a replay of many lines would freeze it. Only the
  // reader scrolling up stops the follow. A scroll event comes a frame after
  // the move that caused it, and by then more lines may have come, or old
  // ones been cut from the top: neither is the reader. These three are the
  // scroll's own bookkeeping, read and written in the frame that scrolls, so
  // they are plain values here and not drawn.
  let following = true;
  let scrolling = false;
  let lastTop = 0;
  const onScroll = () => {
    const top = log.scrollTop;
    if (log.scrollHeight - top - log.clientHeight < 40) following = true;
    else if (top < lastTop && !scrolling) following = false;
    lastTop = top;
  };
  const toEnd = () => {
    scrolling = false;
    if (following) log.scrollTop = log.scrollHeight;
    lastTop = log.scrollTop;
  };
  createEffect(
    () => state.current,
    () => {
      following = true;
      lastTop = 0;
    },
  );
  createEffect(
    () => [state.lastSeq, state.notes],
    () => {
      if (following && !scrolling) {
        scrolling = true;
        env.frame(toEnd);
      }
    },
  );
  // A link to a line: bring it into view.
  createEffect(
    () => state.marked.n,
    () => {
      const node = state.marked.seq === null ? null : log.querySelector("#l" + state.marked.seq);
      if (!node) return;
      following = false;
      env.frame(() => {
        node.scrollIntoView({ block: "center" });
        lastTop = log.scrollTop;
      });
    },
  );
  const watchLog = (el) => {
    log = el;
    // A narrower window, the phone's keyboard or a font that loads late
    // moves the end without a line coming: keep the end in view.
    if (typeof ResizeObserver === "function") {
      const sized = new ResizeObserver(() => following && toEnd());
      sized.observe(el);
      onCleanup(() => sized.disconnect());
    }
    const fonts = el.ownerDocument && el.ownerDocument.fonts;
    if (fonts && fonts.ready) fonts.ready.then(() => following && toEnd());
  };

  // --- the stream, when it is off (the kit asks again unless refused) ------

  let again = 0;
  onCleanup(() => clearTimeout(again));
  createEffect(
    () => {
      const live = state.follows ? followed() : null;
      return live && { live, now: live.state(), error: live.error() };
    },
    (s) => {
      clearTimeout(again);
      if (s?.now === "open") actions.off(null);
      if (s?.now === "error") actions.off({ status: 0, title: "" });
      if (s?.now !== "closed") return;
      const { status = 0, data } = /** @type {{ status?: number, data?: unknown }} */ (s.error || {});
      const { title } = /** @type {{ title?: unknown }} */ (data && typeof data === "object" ? data : {});
      actions.off({ status, title: typeof title === "string" ? title : "" });
      again = window.setTimeout(s.live.reconnect, AGAIN_MS);
    },
  );

  // --- talking to the server ----------------------------------------------

  const send = (path, body) => post(state.current, path, body);

  // Sends `text` as the person's message; true when it went. The dots show
  // as soon as the message is taken, not only when the stream sends it
  // back, so the wait between reads as work.
  async function* saying(text) {
    setSending(true);
    const { status, answer } = yield send("say", { text });
    if (status === 200) actions.thinking(true);
    else if (status === 423) actions.locked(answer.holder);
    else actions.note(reasonOf(answer, "The message was not sent."));
    return status === 200;
  }
  const say = action(saying);

  const take = action(async function* () {
    setTaking(true);
    const { status, answer } = yield send("control");
    if (status === 200) actions.took();
    else actions.note(reasonOf(answer, "Control could not be taken."));
  });

  // Pressing a row is an act on the factory, so it follows the presence
  // rule: refused while someone else has control, and the row stays. The
  // server stops holding the row and its stream takes it from every window,
  // this one included; nothing is removed here. Then the choice goes as the
  // person's message, which is what settles the ask. A send that fails has
  // the page ask the server what it holds again (chat.js reads it), so the
  // row a press took comes back rather than vanishing on a message that was
  // never sent.
  const choose = action(async function* (/** @type {{ issue: number }} */ row, /** @type {string} */ choice) {
    setPressing({ issue: row.issue, choice });
    const { status, answer } = yield send("waits", { issue: row.issue });
    if (status === 423) {
      actions.locked(answer.holder);
      return;
    }
    if (status !== 200) {
      actions.note(reasonOf(answer, "The choice was not sent."));
      return;
    }
    if (!(yield* saying(answerText(row.issue, choice)))) ctx.emit("stale");
  });

  // An action's busy sign shows before the next event is handled, so a
  // second press in the same moment sees it.
  const now = (p) => {
    flush();
    return p;
  };

  // --- the box --------------------------------------------------------------

  // The box grows with its text, up to the height the stylesheet allows.
  const fitBox = () => {
    box.style.setProperty("--industry-box-height", "auto");
    box.style.setProperty("--industry-box-height", box.scrollHeight + box.offsetHeight - box.clientHeight + "px");
  };
  // What is typed and not sent is kept in this browser tab alone, with its
  // chat and who typed it. It is there again after a sign-in for the same
  // person on the same chat, and another person's sign-in drops it.
  const login = env.root.getAttribute("data-login") || "";
  // Who, the chat and the text, each on a line of its own; the text may have
  // more.
  const draft = () => {
    let kept = "";
    try {
      kept = env.session.getItem("draft") || "";
    } catch (_) {
      // No storage, no draft.
    }
    const [who, chat, ...lines] = kept.split("\n");
    return { who, chat, text: lines.join("\n") };
  };
  const keep = (d) => {
    try {
      env.session.setItem("draft", d);
    } catch (_) {
      // Without storage the text lasts while the page is open.
    }
  };
  const typed = () => {
    fitBox();
    if (login) keep(box.value ? [login, state.current, box.value.slice(0, TEXT_MAX)].join("\n") : "");
  };
  createEffect(
    () => state.current,
    (now) => {
      const { who, chat, text } = draft();
      if (login && text && who !== login) keep("");
      else if (now && text && who === login && chat === now && !box.value) {
        box.value = text;
        env.frame(fitBox);
      }
    },
  );
  // Enter sends. Shift+Enter makes a line on its own, Ctrl+Enter does not.
  const onKey = (e) => {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
    e.preventDefault();
    if (e.ctrlKey) {
      box.setRangeText("\n", box.selectionStart, box.selectionEnd, "end");
      typed();
    } else if (!reader() && !sending()) {
      compose.requestSubmit();
    }
  };
  const onSubmit = async (e) => {
    e.preventDefault();
    const text = box.value.trim();
    if (!text || reader() || sending()) return;
    if (await now(say(text))) {
      box.value = "";
      typed();
    }
  };

  // An epic or issue dropped on the chat asks millwright what it is about.
  const onDragOver = (e) => {
    if (!state.dragged || reader()) return;
    e.preventDefault();
    setOver(true);
  };
  const onDragLeave = (e) => {
    if (!e.currentTarget.contains(e.relatedTarget)) setOver(false);
  };
  const onDrop = (e) => {
    setOver(false);
    const d = state.dragged;
    if (!d || reader() || sending()) return;
    e.preventDefault();
    now(say("Summarize #" + d.n + " in at most 3 short paragraphs"));
  };

  const onTake = () => {
    if (!env.confirm(WARNING)) return;
    now(take());
  };

  const press = (row, choice) => {
    if (reader() || pressing()) return;
    now(choose(row, choice));
  };

  // --- drawing --------------------------------------------------------------

  const pageUrl = () => String(env.location.href || "").split("#")[0];

  // When a message was said, as a link to it, and a button that copies the
  // link to share it.
  const Stamp = (props) => {
    const [copied, setCopied] = createSignal(false);
    const copy = async () => {
      const url = pageUrl() + props.href;
      try {
        await env.clipboard.writeText(url);
      } catch (_) {
        actions.note("The link could not be copied: " + url);
        return;
      }
      setCopied(true);
      env.later(() => setCopied(false), 1500);
    };
    return html`<div class="stamp"><a class="at" href=${props.href}>${props.text}</a><button
        class=${() => (copied() ? "copy done" : "copy")}
        type="button"
        aria-label="Copy a link to this message"
        onClick=${copy}
      >${() => (copied() ? "Copied" : "Copy link")}</button></div>`;
  };

  // A line never changes once it is drawn, so it is read once. Only the mark
  // of a linked line moves.
  const Line = (row) => {
    const r = row();
    const cls = () => (state.marked.seq !== null && state.marked.seq === r.seq ? r.cls + " is-target" : r.cls);
    if (r.html === null) return html`<div class=${cls} id=${r.id ?? undefined}>${r.text}</div>`;
    return html`<div class=${cls} id=${r.id}>${r.who === null ? null : html`<div class="who">${r.who}</div>`}<div class="body md">${[
        ...Swap.nodes(r.html).childNodes,
      ]}</div>${r.links.length
        ? html`<div class="btns">${r.links.map(
            (l) => html`<a class="btn" href=${l.href} target="_blank" rel="noopener">${l.text}</a>`,
          )}</div>`
        : null}<${Stamp} href=${r.stamp.href} text=${r.stamp.text} /></div>`;
  };

  // What waits on the administrator, read from the reports in this chat and
  // drawn with a button per choice. It sits with the conversation because it
  // is the conversation's own outstanding question, and it is the part of a
  // report a person can act on without typing anything.
  const Wait = (row) => html`<div class="wait">
    <div class="wait-q"><a class="wait-n" href=${() => waitUrl(factory(), row().link)} target="_blank" rel="noopener"
        >#${() => row().issue}</a
      ><span>${() => row().question}</span></div>
    <${Show}
      when=${() => row().options.length}
      fallback=${html`<p class="wait-typed">Answer it in the box below.</p>`}
    ><div class="btns"><${For} each=${() => row().options}>${(o) =>
          html`<button
            class="btn"
            type="button"
            disabled=${() => Boolean(pressing())}
            aria-busy=${() => {
              const p = pressing();
              return p && p.issue === row().issue && p.choice === o ? "true" : undefined;
            }}
            onClick=${() => press(row(), o)}
          >${o}</button>`}<//></div><//>
  </div>`;

  const panelClass = () => "panel chat" + (reader() ? " is-reader" : "") + (over() && state.dragged ? " over" : "");
  return html`<section
    class=${panelClass}
    aria-label="Conversation"
    onDragOver=${onDragOver}
    onDragLeave=${onDragLeave}
    onDrop=${onDrop}
  >
    <div class="panel-head">
      <h2>Millwright</h2>
      <div class="who-here">
        <span class="presence">${() => who().text}</span>
        <button class="take" type="button" hidden=${() => !reader()} disabled=${() => taking()}
          aria-busy=${() => (taking() ? "true" : undefined)} onClick=${onTake}>Take control</button>
      </div>
    </div>
    <div class="stream" role="log" aria-live="polite" ref=${watchLog} onScroll=${onScroll}><${For}
        each=${() => state.log.pages}
        keyed=${(p) => p.key}
      >${(page) => html`<${For} each=${() => page().rows} keyed=${(r) => r.key}>${Line}<//>`}<//></div>
    <div class="thinking" role="status" hidden=${() => !state.thinking}>
      <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
      <span>Millwright is thinking</span>
    </div>
    <section class="waits-panel" aria-label="What waits on you" hidden=${() => state.waits.length === 0}>
      <p class="label">What waits on you: press a choice, and millwright acts on the next pass</p>
      <div class="waits" aria-live="polite"><${For} each=${() => state.waits} keyed=${(r) => r.issue}>${Wait}<//></div>
    </section>
    <p class="usage-note off" role="status" hidden=${() => !state.off}><${Show}
        when=${() => state.off?.status === 401}
        fallback=${() => offText(state.off)}
      ><a href=${() => "/chat/" + encodeURIComponent(state.current)}>${() => offText(state.off)}</a><//></p>
    <form class="compose" ref=${(el) => (compose = el)} onSubmit=${onSubmit}>
      <textarea
        rows="1"
        aria-label="Message"
        autocomplete="off"
        maxlength=${TEXT_MAX}
        ref=${(el) => (box = el)}
        disabled=${shut}
        placeholder=${() => who().placeholder}
        onInput=${typed}
        onKeyDown=${onKey}
      ></textarea>
      <button type="submit" disabled=${() => shut() || sending()} aria-busy=${() => (sending() ? "true" : undefined)}>Send</button>
    </form>
  </section>`;
});
