// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right, its head and its progress line
// above. The server renders every part of it (src/ticket_parts.rs) and the
// page's skeleton (ticket.html), and the page's behaviour is drawn in Solid
// (industry-ticket.render.js) on what the server rendered.
//
// In the ticket wizard's frame (`data-frame="1"`) the page holds no cookie
// sign-in. The wizard's page that frames it posts it the frame's session,
// from the one origin `data-parent` names; the page keeps it in memory and
// sends it as a header (industry-ticket.wire.js). Both forms follow the
// ticket with a `fetch` stream (stream.js), since EventSource sends no
// header.
//
// The page names its API (`data-api`), so one script serves the chat site
// and the factory's host site.

import { start } from "./industry-ticket.render.js";

export const Ticket = { start };

if (typeof document !== "undefined") {
  const root = document.getElementById("ticket");
  if (root && root.dataset.factory) {
    Ticket.start({
      root,
      fetch: window.fetch.bind(window),
      parent: window.parent !== window ? window.parent : null,
      listen: (fn) => window.addEventListener("message", fn),
      local: (() => {
        try {
          return window.localStorage;
        } catch (_) {
          return null;
        }
      })(),
    });
  }
}
