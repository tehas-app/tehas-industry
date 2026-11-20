// The ticket page's session in the wizard's frame, in a page store, and the
// one function that reads it for each request (industry-ticket.wire.js). The
// page as people open it holds no session: it signs in by its cookie.
import { pageStore } from "../../../vendor/tehas/host/fun/kit/state.js";

export const useSession = pageStore("ticket-session", {
  state: () => ({ id: "" }),
  actions: (set) => ({
    set(id) {
      set((d) => {
        d.id = id;
      });
    },
    end() {
      set((d) => {
        d.id = "";
      });
    },
  }),
});

/** The frame's session as the header the workshop reads. */
export const sessionHeaders = () => ({ "X-Industry-Session": useSession().state.id });
