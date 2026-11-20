// The ticket wizard's dock: a chat with buttons in a frame on one factory's
// dashboard. An island on the kit; it draws in industry-wizard.render.js.
// `factory` names the factory, `landing` the landing site's origin, the one
// a sign-in code may come from, `tickets` the workshop's chat site, whose
// ticket pages the dock frames after filing, and `issue` where an existing
// issue opens, with {n} for its number.
import { island } from "../../../vendor/tehas/host/fun/kit/island.js";

island("industry-wizard", {
  props: { factory: String, landing: String, tickets: String, issue: String },
  load: () => import("./industry-wizard.render.js"),
});
