// The chat page's state, one page store the islands share: the factories
// and the open tab, the conversation, the queue, who is at the controls,
// what waits and what is being dragged. The open tab's event stream
// (kit/stream.js, followed from here for the page controller, chat.js)
// lands in it through the `event` action, and the controller writes what
// it reads; the islands read it and write only through the actions.
//
// The log is kept in pages of PAGE lines, so a line costs the same however
// many came before it: a new line touches the last page, and the bound
// takes lines from the first.

import { pageStore, release, shared } from "../../../vendor/tehas/host/fun/kit/state.js";
import { stream } from "../../../vendor/tehas/host/fun/kit/stream.js";
import { SHOWN_MAX, lineView, lineWaits, localNote, thinkingAfter } from "./industry-chat-talk.model.js";

const PAGE = 100;

/**
 * What the chat page gives its islands to work with: the page's
 * environment, the one the controller builds from the browser (chat.js),
 * and the viewer id as the header the workshop reads. `root` is the
 * element the page is laid out in; `session` and `local` are storages that
 * keep nothing when blocked (chat.js, `chatStorage`); `every`, `later` and
 * `frame` are the browser's timers; `fetch` is its fetch, so a read sends
 * the cookie as the browser sends it.
 * @typedef {{
 *   root: HTMLElement,
 *   fetch: typeof fetch,
 *   session: { getItem(k: string): string | null, setItem(k: string, v: string): void },
 *   local: { getItem(k: string): string | null, setItem(k: string, v: string): void },
 *   location: Location,
 *   confirm: (message: string) => boolean,
 *   every: (fn: () => void, ms: number) => number,
 *   later: (fn: () => void, ms: number) => number,
 *   clipboard: { writeText(text: string): Promise<void> },
 *   onHash: (fn: () => void) => void,
 *   frame: (fn: () => void) => number,
 * }} Env
 * @typedef {{ env: Env, me: string }} Provided
 */

/**
 * What the islands talk to the server with: the page's environment (its
 * fetch for reads, storage, location, confirm, timers and clipboard) and
 * the viewer id. The controller provides it once per page.
 * @param {Provided} value
 */
export function provide(value) {
  release("chat:env");
  shared("chat:env", () => value);
}

/** @returns {Provided} */
export function useEnv() {
  return shared("chat:env", () => {
    throw new Error("the chat's environment is not provided");
  });
}

/** The viewer id as the header the workshop reads (industry-chat.wire.js). */
export const viewerHeaders = () => ({ "X-Viewer": useEnv().me });

const empty = () => ({
  log: { pages: [], next: 0, count: 0 },
  lastSeq: 0,
  wanted: null,
  marked: { seq: null, n: 0 },
  thinking: false,
  q: null,
  activity: {},
  presence: { here: 0, holder: null, you: null },
  waits: [],
  notes: 0,
  off: null,
});

function append(d, row) {
  const log = d.log;
  let last = log.pages[log.pages.length - 1];
  if (!last || last.rows.length >= PAGE) {
    log.pages.push({ key: log.next, rows: [] });
    log.next += 1;
    last = log.pages[log.pages.length - 1];
  }
  last.rows.push(row);
  log.count += 1;
  while (log.count > SHOWN_MAX && log.pages.length) {
    const first = log.pages[0];
    first.rows.splice(0, 1);
    log.count -= 1;
    if (!first.rows.length) log.pages.splice(0, 1);
  }
}

export const useChat = pageStore("chat", {
  state: () => ({
    factories: [],
    current: null,
    dragged: null,
    // How many streams the page has followed.
    follows: 0,
    ...empty(),
  }),
  actions: (set) => {
    const actions = {
      factories(list) {
        set((d) => {
          d.factories = list;
        });
      },
      // Tab `name` opens, at line `seq` when one is given: nothing of the
      // tab before it stays.
      opened(name, seq) {
        set((d) => {
          Object.assign(d, empty());
          d.current = name;
          d.wanted = seq || null;
        });
      },
      line(seq, line, html, nowMs) {
        set((d) => {
          if (seq <= d.lastSeq) return;
          d.lastSeq = seq;
          if (line.kind === "question" || line.kind === "admin") {
            const f = d.factories.find((x) => x.name === d.current);
            if (f) f.waiting = line.kind === "question";
          }
          d.thinking = thinkingAfter(line, d.thinking);
          const row = lineView(seq, line, html, d.current, nowMs, document.body.dataset.adapter);
          if (!row) return;
          append(d, row);
          // A report is where what waits is said, so the deck shows at once
          // from the reply that says it. The server holds the same rows and
          // sends them to every window, so this is a repaint, not a second
          // source of truth.
          const rows = lineWaits(line);
          if (rows.length) d.waits = rows;
          if (seq === d.wanted) {
            d.wanted = null;
            d.marked = { seq, n: d.marked.n + 1 };
          }
        });
      },
      // Brings line `seq` into view and marks it.
      mark(seq) {
        set((d) => {
          d.marked = { seq, n: d.marked.n + 1 };
        });
      },
      note(text) {
        set((d) => {
          d.notes += 1;
          append(d, localNote(d.notes, text));
        });
      },
      // Takes the notes that say `text` away: what they said is over.
      unnote(text) {
        set((d) => {
          for (const page of d.log.pages) {
            const left = page.rows.filter((row) => row.cls !== "note local" || row.text !== text);
            if (left.length === page.rows.length) continue;
            d.log.count -= page.rows.length - left.length;
            page.rows = left;
          }
        });
      },
      queue(q) {
        set((d) => {
          d.q = q;
        });
      },
      activity(issues) {
        set((d) => {
          d.activity = issues && typeof issues === "object" ? issues : {};
        });
      },
      presence(p) {
        set((d) => {
          d.presence = { here: p.here, holder: p.holder, you: p.you };
        });
      },
      // A 423: someone else has the controls.
      locked(holder) {
        set((d) => {
          d.presence.holder = holder || d.presence.holder || "someone else";
        });
      },
      took() {
        set((d) => {
          d.presence.holder = d.presence.you;
        });
      },
      thinking(on) {
        set((d) => {
          d.thinking = on;
        });
      },
      followed() {
        set((d) => {
          d.follows += 1;
        });
      },
      // Why the tab's stream is off, or null once it is open.
      /** @param {{ status: number, title: string } | null} off */
      off(off) {
        set((d) => {
          d.off = off;
        });
      },
      waits(rows) {
        set((d) => {
          d.waits = Array.isArray(rows) ? rows : [];
        });
      },
      drag(item) {
        set((d) => {
          d.dragged = item;
        });
      },
      // One event of the open tab's stream, by its name, its data read as
      // JSON by the kit.
      /** @param {import("../../../vendor/tehas/host/fun/kit/stream.js").StreamEvent} e */
      event(e) {
        const d = e.data;
        if (e.type === "line") actions.line(Number(d.seq), d.line || {}, d.html, Date.now());
        else if (e.type === "queue") actions.queue(d);
        else if (e.type === "activity") actions.activity(d && d.issues);
        else if (e.type === "presence") actions.presence(d);
        else if (e.type === "waits") actions.waits(d);
      },
    };
    return actions;
  },
});

/**
 * Follows the event stream at `src` with `options` (industry-chat.wire.js),
 * its events into the store, and stops following the one before: the
 * events of a tab left behind are dropped. The kit connects again when it
 * ends or breaks, as an EventSource would (the options), and gives up when
 * the workshop refuses it: then the talk island says so and asks again.
 * @param {string} src
 * @param {Omit<import("../../../vendor/tehas/host/fun/kit/stream.js").StreamOptions, "on">} options
 */
export function follow(src, options) {
  release("chat:live");
  const { actions } = useChat();
  shared("chat:live", () => stream(src, { ...options, on: actions.event }));
  actions.followed();
}

/** The stream that the page follows, once `follows` is not 0. */
export const followed = () => shared("chat:live", () => null);

/** Whether line `seq` is on the page now. */
export function shows(state, seq) {
  return state.log.pages.some((p) => p.rows.some((r) => r.seq === seq));
}
