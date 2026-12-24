// The chat's requests to the workshop, each sent as the chat page has always
// sent it: the viewer id in X-Viewer (industry-chat.state.js), a move or a
// message as JSON, the cookie as the browser sends it. Every way the page
// names who it is lives here, in these few functions, and nowhere else. The
// islands press from their actions with the kit's press, and the page
// controller reads and follows the stream with the kit's stream.
import { PressError, press } from "../../../vendor/tehas/host/fun/kit/press.js";
import { viewerHeaders } from "./industry-chat.state.js";

const VIEWER = /^[A-Za-z0-9_-]{1,64}$/;

export function viewerId(session) {
  try {
    const v = session.getItem("viewer");
    if (v && VIEWER.test(v)) return v;
  } catch (_) {
    // No storage: this window gets an id that lasts while it is open.
  }
  const bytes = new Uint8Array(12);
  crypto.getRandomValues(bytes);
  const v = "w" + [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
  try {
    session.setItem("viewer", v);
  } catch (_) {
    // As above.
  }
  return v;
}

/** @param {string} current @param {string} path */
export function api(current, path) {
  return "/api/" + encodeURIComponent(current) + "/" + path;
}

const postHeaders = () => ({ "Content-Type": "application/json", ...viewerHeaders() });

// The answer's text as JSON, or null.
function json(text) {
  try {
    return JSON.parse(text);
  } catch (_) {
    return null;
  }
}

/**
 * A post's answer: the status, and the body as JSON, or `{}` when it does
 * not read. What the chat page reads: `title` says in words why it failed
 * (a refusal's problem, and the unreachable case below), `holder` names
 * who has the controls on a 423 and on a taken control, and `order` says
 * the answer carries the queue itself, as `queue_json` writes it.
 * @typedef {{ status: number, answer: { title?: string, holder?: string, order?: unknown } }} Post
 */

// A press to tab `current`, its body as JSON, an empty one when there is
// none. Every status is an answer the caller says; a request that never
// reached the server answers status 0, so every caller gets its button back
// and says why.
/** @returns {Promise<Post>} */
export async function post(current, path, body) {
  try {
    const r = await press(api(current, path), {
      headers: postHeaders,
      body: body === undefined ? "" : JSON.stringify(body),
      parse: "text",
    });
    return { status: r.status, answer: json(r.data) || {} };
  } catch (e) {
    if (e instanceof PressError) return { status: e.status, answer: (typeof e.data === "string" ? null : e.data) || {} };
    return { status: 0, answer: { title: "The workshop could not be reached." } };
  }
}

/**
 * The factories that have a chat and that the person may read, and whether
 * the workshop is still finding out about some (202). Throws when they
 * cannot be read.
 */
export async function readFactories(env, me) {
  const r = await env.fetch("/api/factories", { headers: { "X-Viewer": me } });
  if (r.status !== 200 && r.status !== 202) throw new Error("the factories could not be read");
  const list = await r.json();
  return { list: Array.isArray(list) ? list : [], asking: r.status === 202 };
}

/** What waits, as the server holds it, or null when it cannot be read. */
export async function readWaits(env, me, current) {
  try {
    const r = await env.fetch(api(current, "waits"), { headers: { "X-Viewer": me } });
    if (!r.ok) return null;
    const rows = await r.json();
    return Array.isArray(rows) ? rows : [];
  } catch (_) {
    // The stream sends the deck again; a failed read costs a repaint.
    return null;
  }
}

// What an EventSource sends, as the chat's stream was read before the kit.
const EVENTS = { Accept: "text/event-stream", "Cache-Control": "no-cache" };

// An EventSource gives up for good on an answer that is not 200 and an
// event stream.
/** @param {number} status @param {string} type */
const eventSource = (status, type) => status !== 200 || type !== "text/event-stream";

// And it asks again after Chromium's 3 s, after a failure and after an end
// alike, while the tab is hidden too, so a hidden tab stays counted as here.
const STREAM = { headers: EVENTS, end: eventSource, retry: 3000, grow: /** @type {const} */ ("fixed"), ended: 3000, hidden: /** @type {const} */ ("live") };

/**
 * The event stream of `current`, from `from` (`&tail=…` or `&after=…`), as
 * the kit's stream follows it: the viewer in the address, the cookie as the
 * browser sends it, and the waits and the ends of an EventSource.
 * @returns {[string, typeof STREAM]}
 */
export function events(me, current, from) {
  return [api(current, "events") + "?viewer=" + encodeURIComponent(me) + from, STREAM];
}
