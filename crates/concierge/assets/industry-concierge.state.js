// The concierge page's store: the chat's log as the page shows it, whether
// the concierge is answering, whether the service is closed, whether the box
// shows, and the chat's secret, the one key to it. The secret goes in a
// header (industry-concierge.wire.js) and in storage, never in an address.
import { pageStore } from "../../../vendor/tehas/host/fun/kit/state.js";

export const useConcierge = pageStore("concierge", {
  state: () => ({
    secret: /** @type {string | null} */ (null),
    // Each line of the chat as the service sent it, and the page's notes.
    log: /** @type {({ line: any } | { note: string })[]} */ ([]),
    thinking: false,
    closed: false,
    formHidden: false,
  }),
  actions: (set) => ({
    secret(v) {
      set((d) => {
        d.secret = v;
      });
    },
    lines(lines) {
      set((d) => {
        d.log = [...d.log, ...lines.map((line) => ({ line }))];
      });
    },
    note(text) {
      set((d) => {
        d.log = [...d.log, { note: text }];
      });
    },
    clear() {
      set((d) => {
        d.log = [];
      });
    },
    thinking(on) {
      set((d) => {
        d.thinking = on;
      });
    },
    closed(on) {
      set((d) => {
        d.closed = on;
      });
    },
    form(hidden) {
      set((d) => {
        d.formHidden = hidden;
      });
    },
  }),
});

const auth = () => ({ Authorization: "Bearer " + useConcierge().state.secret });

/** The chat's secret as the header the service reads. */
export const bearer = () => auth();

/** The secret's header when the page holds one, else none. */
export const bearerIfAny = () => (useConcierge().state.secret === null ? {} : auth());
