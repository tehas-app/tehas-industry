// The ticket wizard's page store: everything the dock knows, which nothing
// outlives, and the one function that reads the frame's session for each
// request (industry-wizard.wire.js). The session is held in memory only and
// sent as a header, never in an address.
import { pageStore } from "../../../vendor/tehas/host/fun/kit/state.js";
import { PLACEHOLDER, upsert } from "./industry-wizard.model.js";

const fresh = () => ({
  session: "",
  me: /** @type {any} */ (null),
  draft: /** @type {any} */ (null),
  lines: /** @type {any[]} */ ([]),
  last: 0,
  // The version of the draft as it was last drawn: the only one sent, so a
  // press is for the ticket the person saw.
  shown: 0,
  // A newer version is known and not drawn yet. Nothing is filed then.
  behind: false,
  reviewFrom: 0,
  waiting: false,
  // "signin", "start", "talk", "review" or "filed".
  view: "signin",
  // What the person typed before choosing feature or bug.
  pending: /** @type {string | null} */ (null),
  // The ticket once filed, and whether it was filed just now, so its
  // page's chat opens with what was filed.
  filed: /** @type {{ number: number, url?: string, title?: string, fresh: boolean } | null} */ (null),
  said: "",
  placeholder: PLACEHOLDER.start,
  // The log of the views the page builds as it goes: the sign-in, the
  // start and a ticket filed with no page to frame.
  blocks: /** @type {any[]} */ ([]),
  // An open question: { title, text, presses, foot }.
  modal: /** @type {any} */ (null),
});

export const useWizard = pageStore("wizard", {
  state: fresh,
  actions: (set) => ({
    signedIn(id) {
      set((d) => {
        d.session = id;
      });
    },
    signedOut() {
      set((d) => {
        d.session = "";
      });
    },
    show(view, placeholder) {
      set((d) => {
        d.view = view;
        if (placeholder) d.placeholder = placeholder;
      });
    },
    say(text) {
      set((d) => {
        d.said = text;
      });
    },
    blocks(list, more) {
      set((d) => {
        d.blocks = more ? [...d.blocks, ...list] : list;
      });
    },
    ask(modal) {
      set((d) => {
        d.modal = modal;
      });
    },
    listed(me) {
      set((d) => {
        d.me = { ...me, drafts: Array.isArray(me.drafts) ? me.drafts : [] };
      });
    },
    hold(text) {
      set((d) => {
        d.pending = text;
      });
    },
    closed() {
      set((d) => {
        d.draft = null;
        d.lines = [];
        d.filed = null;
        d.waiting = false;
      });
    },
    // A read of the draft, drawn at once, so its version is the one shown.
    loaded(got) {
      set((d) => {
        d.draft = got.draft;
        d.lines = got.lines;
        d.last = got.last;
        d.shown = got.draft.version;
        d.behind = false;
        d.waiting = got.waiting;
        if (got.filed) {
          d.filed = got.filed;
          d.view = "filed";
        }
      });
    },
    shown(version) {
      set((d) => {
        d.shown = version;
      });
    },
    behind() {
      set((d) => {
        d.behind = true;
      });
    },
    waiting(on) {
      set((d) => {
        d.waiting = on;
      });
    },
    review(from) {
      set((d) => {
        d.view = "review";
        d.reviewFrom = from;
      });
    },
    line(l) {
      set((d) => {
        d.lines = upsert(d.lines, l);
        d.last = Math.max(d.last, l.seq);
        if (l.who === "wizard" || l.who === "note") d.waiting = false;
      });
    },
    filed(f) {
      set((d) => {
        d.filed = f;
        d.view = "filed";
      });
    },
  }),
});

/** The frame's session as the header the wizard reads, none before it has one. */
export const sessionHeaders = () => {
  const id = useWizard().state.session;
  return id ? { "X-Industry-Session": id } : {};
};
