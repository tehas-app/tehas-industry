// The chat's conversation: who is here, the log, what waits on the
// administrator and the box. An island on the kit; it draws in
// industry-chat-talk.render.js from the page store.
import { island } from "../../../vendor/tehas/host/fun/kit/island.js";

island("industry-chat-talk", {
  props: {},
  load: () => import("./industry-chat-talk.render.js"),
});
