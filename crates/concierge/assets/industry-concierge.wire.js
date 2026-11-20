// The concierge page's requests, each sent as the page has always sent it:
// the chat's secret in Authorization (industry-concierge.state.js), a
// message as JSON, nothing else. Every way the page names whose chat it is
// lives here. Presses go through the kit's press, and the reads of the
// lines through its feed, with the options below.
import { PressError, press } from "../../../vendor/tehas/host/fun/kit/press.js";
import { bearer, bearerIfAny } from "./industry-concierge.state.js";
import { bodyOf } from "./industry-concierge.model.js";

// Every status a read can answer is data: the page reads the service's
// own words in a refusal, and goes by the status.
const EVERY_STATUS = Object.fromEntries(Array.from({ length: 400 }, (_, i) => [200 + i, bodyOf]));

/** How a chat's lines are read (kit/feed.js): with its secret. */
export const LINES = { headers: bearer, accept: EVERY_STATUS };

/** How a closed page looks whether it can open: with the secret when there is one. */
export const LOOK = { headers: bearerIfAny, accept: EVERY_STATUS };

// The content type first, then the secret when there is one.
const message = () => ({ "Content-Type": "application/json", ...bearerIfAny() });

/**
 * A press: the answer's status and its body as JSON, or null when no
 * answer came.
 * @returns {Promise<{ status: number, v: any } | null>}
 */
async function post(url, options) {
  try {
    const r = await press(url, { ...options, parse: "text" });
    return { status: r.status, v: bodyOf(r.data ?? "") };
  } catch (e) {
    if (e instanceof PressError) return { status: e.status, v: e.data && typeof e.data === "object" ? e.data : {} };
    return null;
  }
}

/** Sends `text` to project `base`'s chat. */
export const send = (base, text) => post(base + "/messages", { headers: message, body: JSON.stringify({ text }) });

/** Files draft `id` of project `base`'s chat. */
export const fileDraft = (base, id) => post(base + "/drafts/" + id + "/file", { headers: bearer });
