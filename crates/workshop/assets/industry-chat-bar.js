// The chat's bar: a tab per factory, and the links beside them. An island
// on the kit; it draws in industry-chat-bar.render.js. A tab pressed sends
// `industry-chat-bar:open` with the factory's name, which the page's
// controller (chat.js) opens.
import { island } from "../../../vendor/tehas/host/fun/kit/island.js";

island("industry-chat-bar", {
  props: { domain: String, login: String },
  load: () => import("./industry-chat-bar.render.js"),
});
