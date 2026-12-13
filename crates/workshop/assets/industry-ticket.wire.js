// The ticket page's requests, each sent as the page has always sent it, on
// the kit's stream and press. The page signs in by its cookie alone. Every
// way the page names who it is lives here, in these few functions, and
// nowhere else.
import { PressError, press } from "../../../vendor/tehas/host/fun/kit/press.js";

/**
 * A press's body: the JSON the server wrote into a button's `data-press`,
 * sent to the workshop as that button asked. Which fields it holds depends
 * on the button, so the server checks each one again.
 * @typedef {{ [field: string]: unknown }} PressBody
 */

// A button's `data-press` as a press: its body, or null when the text is
// not JSON. A press that does not read is not sent, as the page left it.
/** @param {string} text @returns {{ body: PressBody } | null} */
export function pressBody(text) {
  try {
    return { body: JSON.parse(text) };
  } catch (_) {
    return null;
  }
}

// The content type as the page always named it, in lower case: the kit's
// press would name it `Content-Type`.
const JSON_TYPE = { "content-type": "application/json" };

// A press, posted to `url` as JSON; the answer is the page's view, with its
// parts, or null when it is not JSON.
/** @param {string} url @param {PressBody} body */
export async function call(url, body) {
  let r;
  try {
    r = await press(url, { body, headers: JSON_TYPE, parse: "text" });
  } catch (e) {
    if (!(e instanceof PressError)) throw e;
    const v = e.data;
    throw new Error((v && v.title) || "The server answered " + e.status + ".");
  }
  try {
    return JSON.parse(r.data);
  } catch (_) {
    return null;
  }
}

// A refusal ends the stream for good: an answer under 500 that is not 2xx.
/** @param {number} status */
const refused = (status) => status < 500 && (status < 200 || status > 299);

// The waits the page had before the kit: a request that failed asked
// again after 2 s, then 4 s and so on, a stream that ended or broke after
// 1 s, and the next failure after 2 s again, also while the page is hidden.
// The longest wait is 30 s. The kit differs on a 204 and a few rarer cases
// (docs/plans/2026-11-19-solid-ui.md).
const WAITS = { end: refused, retry: 2000, max: 30000, ended: 1000, broken: /** @type {const} */ ("end"), hidden: /** @type {const} */ ("live") };

// How the page follows the ticket's stream (kit/stream.js): with the
// cookie alone.
/** @returns {{ end: (status: number) => boolean, retry: number, max: number, ended: number, broken: "end", hidden: "live" }} */
export function events() {
  return { ...WAITS };
}
