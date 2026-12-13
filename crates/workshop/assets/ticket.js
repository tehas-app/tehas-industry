// The ticket page: one person's chat about one ticket on the left, the
// ticket's logbook on GitHub on the right, its head and its progress line
// above. The server renders every part of it (src/ticket_parts.rs) and the
// page's skeleton (ticket.html), and the page's behaviour is drawn in Solid
// (industry-ticket.render.js) on what the server rendered.
//
// The page follows the ticket with the kit's stream, read over `fetch`.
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
