// The wizard's requests to its API, each sent as the page has always sent
// it: the frame's session in X-Industry-Session (industry-wizard.state.js),
// no cookie, nothing cached, a body as JSON. Every way the page names who
// it is lives here. Presses go through the kit's press, reads through its
// feeds and the draft's stream through its stream, with the options below.
import { PressError, press } from "../../../vendor/tehas/host/fun/kit/press.js";
import { sessionHeaders } from "./industry-wizard.state.js";
import { UNREACHABLE } from "./industry-wizard.model.js";

/**
 * An answer from the wizard's API: the status code and the body as a JSON
 * object. Which fields the body holds depends on the call and the answer,
 * so each reader checks the field it wants before using it.
 * @typedef {{ [field: string]: unknown }} JsonBody
 * @typedef {{ status: number, body: JsonBody }} Answer
 */

/** An answer's body as JSON, an empty object when it is not one. @param {string} text @returns {JsonBody} */
export function bodyOf(text) {
  try {
    const v = JSON.parse(text);
    return v && typeof v === "object" ? v : {};
  } catch (_) {
    return {};
  }
}

/**
 * A press: `method` to `url`, with `body` as JSON when there is one. Every
 * status is an answer, its body as JSON or `{}`; a request that never
 * reached the wizard answers status 0 and says so.
 * @returns {Promise<Answer>}
 */
export async function call(method, url, body) {
  try {
    const r = await press(url, { method, headers: sessionHeaders, credentials: "omit", body, parse: "text" });
    return { status: r.status, body: bodyOf(r.data ?? "") };
  } catch (e) {
    if (e instanceof PressError) return { status: e.status, body: e.data && typeof e.data === "object" ? e.data : {} };
    return { status: 0, body: { error: UNREACHABLE } };
  }
}

// Every status a read can answer is data, so a refusal keeps the
// service's own words.
const EVERY_STATUS = Object.fromEntries(Array.from({ length: 400 }, (_, i) => [200 + i, bodyOf]));

/** How the page reads the drafts and a draft (kit/feed.js). */
export const GET = { headers: sessionHeaders, credentials: /** @type {RequestCredentials} */ ("omit"), accept: EVERY_STATUS };

/**
 * How the page follows a draft (kit/stream.js): lines of JSON, ended for
 * good when the session or the draft is gone, and the waits the page had
 * before the kit: 1 s after a request that failed, doubling up to 30 s,
 * 1 s after a stream that ended or broke, and the next failure 1 s again,
 * also while the page is hidden.
 */
export const DRAFT = {
  format: /** @type {const} */ ("ndjson"),
  headers: sessionHeaders,
  credentials: /** @type {RequestCredentials} */ ("omit"),
  end: [401, 404],
  retry: 1000,
  max: 30000,
  ended: 1000,
  broken: /** @type {const} */ ("end"),
  hidden: /** @type {const} */ ("live"),
};
