// The chat page's state, one page store the islands share: the factories
// and the open tab, the conversation, the queue, who is at the controls,
// what waits and what is being dragged. The page controller (chat.js)
// writes what the server sends through the actions; the islands read it
// and write only through the actions.
//
// The log is kept in pages of PAGE lines, so a line costs the same however
// many came before it: a new line touches the last page, and the bound
// takes lines from the first.

import { pageStore, release, shared } from "../../../vendor/tehas/host/fun/kit/state.js";
import { SHOWN_MAX, lineView, lineWaits, localNote, thinkingAfter } from "./industry-chat-talk.model.js";

const PAGE = 100;

/**
 * What the islands talk to the server with: the page's environment (its
 * fetch, EventSource, storage, location, confirm, timers and clipboard)
 * and the viewer id. The controller provides it once per page.
 * @param {{ env: any, me: string }} value
 */
export function provide(value) {
  release("chat:env");
  shared("chat:env", () => value);
}

/** @returns {{ env: any, me: string }} */
export function useEnv() {
  return shared("chat:env", () => {
    throw new Error("the chat's environment is not provided");
  });
}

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
    ...empty(),
  }),
  actions: (set) => ({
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
        const row = lineView(seq, line, html, d.current, nowMs);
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
  }),
});

/** Whether line `seq` is on the page now. */
export function shows(state, seq) {
  return state.log.pages.some((p) => p.rows.some((r) => r.seq === seq));
}
