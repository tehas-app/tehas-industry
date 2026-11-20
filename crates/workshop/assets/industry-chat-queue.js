// The chat's queue: what runs, Priority, the epics and the bugs and chores,
// reordered by a drag. An island on the kit; it draws in
// industry-chat-queue.render.js from the page store.
import { island } from "../../../vendor/tehas/host/fun/kit/island.js";

island("industry-chat-queue", {
  props: {},
  load: () => import("./industry-chat-queue.render.js"),
});
