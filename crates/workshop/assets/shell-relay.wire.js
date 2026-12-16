// The shell's relay for a framed annex view (docs/specs/2026-12-01-ui-layer.md,
// section 7.4). <tehas-plugin-view> makes no network call of its own: it
// hands a view's `request` and `subscribe` to the page's `relay`, and this
// module is that relay. Each call goes to the landing site's own route,
// /relay/<annex>/<path>, as the person: the browser sends the person's
// cookie there, same origin only, and the server forwards the call to the
// annex's own door with the annex key and a session for the person. The
// view, the element and this module hold no credential; the relay object
// is two functions and nothing else.
//
// The relay decodes the path once and refuses a dot or dot dot segment, a
// backslash, a colon before the query or a control character, as the
// element's contract asks of the page (host/docs/frontend.md, "The annex
// relay"); the server checks the same again. The server's own outcomes
// come back in the `x-industry-relay` header as an end's word: `refused`,
// `down`, `reload` (the annex does not serve the framed version) or
// `failed`. Any other answer is the annex's, passed on as its status and
// body. A `reload` draws the element's note; its press loads the page
// again, which frames the version the view site serves now, never the old
// one again.

// The route the landing site relays on, before the annex's name.
const ROUTE = "/relay/";
// The headers of the landing site's relay route, by their owners in
// settings::view::annex and the workshop's web::relay.
export const RELAY_HEADER = "x-industry-relay";
export const METHOD_HEADER = "x-industry-method";
export const FRAMED_HEADER = "x-industry-framed";
// The word the relay says in RELAY_HEADER on every call it sends.
const CALL = "call";
// The methods a view may send, by api/plugin-view-request.schema.json.
const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE"];
// An annex's name, as the registry and the view site take it.
const ANNEX = /^[a-z][a-z0-9-]{0,62}$/;
// A framed version, the element's /_v/<version>/.
const FRAMED = /^[0-9A-Za-z][0-9A-Za-z.+-]{0,63}$/;
// An end's word, by api/plugin-view-end.schema.json.
const WHY = /^[a-z][a-z-]{0,31}$/;
// What the raw path may not hold: whitespace, a control character or a
// fragment.
const RAW = /[\u0000- \u007f-\u009f#]/;
// What the decoded path may not hold before its query.
const DECODED = /[\\:%\u0000-\u001f\u007f-\u009f]/;
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;
// The longest path, as the request schema bounds it.
const PATH_MAX = 2048;
// The relay's own time limit on a call, past the server's, so a call is
// always settled.
export const TIMEOUT_MS = 35000;

/**
 * @typedef {{ method: string, path: string, body?: unknown, framed: string | null }} Call
 * @typedef {{ path: string, framed: string | null }} Watch
 * @typedef {{ status: number, body: unknown } | { why: string }} Reply
 * @typedef {{ event: (name: string, data: string) => void, end: (why: string) => void }} Sink
 * @typedef {{ request: (call: Call) => Promise<Reply>, subscribe: (watch: Watch, sink: Sink) => (() => void) }} Relay
 * @typedef {(url: string, init: RequestInit) => Promise<Response>} Fetch
 */

/**
 * `path` when the relay may send it, else null: relative to the annex's own
 * root, at most PATH_MAX characters, decoded once with no dot or dot dot
 * segment (with a `;` parameter too), no empty segment inside it, no
 * backslash, colon, percent or control character before the query, and no
 * control character in the query.
 * @param {unknown} path
 * @returns {string | null}
 */
export function checkedPath(path) {
  if (typeof path !== "string" || path === "" || path.length > PATH_MAX) return null;
  if (!/^[A-Za-z0-9]/.test(path) || RAW.test(path)) return null;
  const at = path.indexOf("?");
  const head = at < 0 ? path : path.slice(0, at);
  const query = at < 0 ? "" : path.slice(at + 1);
  let decoded;
  let asked;
  try {
    decoded = decodeURIComponent(head);
    asked = decodeURIComponent(query);
  } catch {
    return null;
  }
  if (DECODED.test(decoded) || CONTROL.test(asked)) return null;
  const segments = decoded.split("/");
  for (const [i, seg] of segments.entries()) {
    const name = seg.split(";")[0];
    if (name === "." || name === "..") return null;
    if (seg === "" && i < segments.length - 1) return null;
  }
  return path;
}

/**
 * The end a subscribe gets for an answer of the annex that is not its
 * stream: down for the annex failing, refused for a refusal, and failed
 * for a success or a redirect that is no stream.
 * @param {number} status
 * @returns {string}
 */
export function endOf(status) {
  if (status >= 500) return "down";
  return status >= 400 ? "refused" : "failed";
}

/**
 * The word of the relay's own outcome in `res`, or null when the answer is
 * the annex's.
 * @param {Response} res
 * @returns {string | null}
 */
function outcome(res) {
  const word = res.headers.get(RELAY_HEADER);
  if (word === null) return null;
  return WHY.test(word) ? word : "failed";
}

/**
 * A text/event-stream reader: fed the stream's text in pieces of every size, it
 * calls `emit` with each event's name and data, by the stream's rules
 * (data lines joined by a newline, a blank line ends an event, one with no
 * data is dropped, comments and other fields are skipped).
 * @param {(name: string, data: string) => void} emit
 * @returns {(text: string) => void}
 */
export function sseReader(emit) {
  let buffer = "";
  /** @type {string | null} */
  let data = null;
  let name = "";
  /** @param {string} line */
  const line = (line) => {
    if (line === "") {
      if (data !== null) emit(name || "message", data);
      data = null;
      name = "";
      return;
    }
    if (line.startsWith(":")) return;
    const at = line.indexOf(":");
    const field = at < 0 ? line : line.slice(0, at);
    let value = at < 0 ? "" : line.slice(at + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "data") data = data === null ? value : `${data}\n${value}`;
    else if (field === "event") name = value;
  };
  return (text) => {
    buffer += text;
    for (;;) {
      const at = buffer.search(/\r\n|\r|\n/);
      if (at < 0) return;
      // A lone \r at the end may be the first half of \r\n.
      if (buffer[at] === "\r" && at === buffer.length - 1) return;
      const width = buffer.startsWith("\r\n", at) ? 2 : 1;
      line(buffer.slice(0, at));
      buffer = buffer.slice(at + width);
    }
  };
}

/**
 * The relay of `annex`'s framed views over the landing site's route.
 * @param {string} annex
 * @param {Fetch} fetch
 * @returns {Relay}
 */
export function relayOf(annex, fetch) {
  const base = `${ROUTE}${annex}/`;

  /**
   * The headers of a call, or null when its framed version is not one.
   * @param {string} accept
   * @param {unknown} framed
   * @returns {Record<string, string> | null}
   */
  const headersOf = (accept, framed) => {
    // The relay's own word on every call: a page of another site cannot
    // send it without a preflight, and a plain http browser sends no
    // Sec-Fetch-Site or Origin on a read, so the route knows the page by it.
    /** @type {Record<string, string>} */
    const h = { accept, [RELAY_HEADER]: CALL };
    if (framed === null || framed === undefined) return h;
    if (typeof framed !== "string" || !FRAMED.test(framed)) return null;
    h[FRAMED_HEADER] = framed;
    return h;
  };

  /**
   * @param {Call} call
   * @returns {Promise<Reply>}
   */
  const request = async (call) => {
    const refused = { why: "refused" };
    const path = checkedPath(call?.path);
    const method = call?.method;
    const headers = headersOf("application/json", call?.framed);
    if (path === null || typeof method !== "string" || !METHODS.includes(method) || headers === null) return refused;
    /** @type {string | undefined} */
    let body;
    if (Object.hasOwn(call, "body")) {
      if (method === "GET") return refused;
      try {
        body = JSON.stringify(call.body);
      } catch {
        return refused;
      }
      if (body === undefined) return refused;
      headers["content-type"] = "application/json";
    }
    if (method !== "GET") headers[METHOD_HEADER] = method;
    const ctl = new AbortController();
    const timer = setTimeout(() => ctl.abort(), TIMEOUT_MS);
    try {
      const res = await fetch(base + path, {
        method: method === "GET" ? "GET" : "POST",
        headers,
        body,
        credentials: "same-origin",
        redirect: "error",
        cache: "no-store",
        signal: ctl.signal,
      });
      const word = outcome(res);
      if (word !== null) return { why: word };
      const text = await res.text();
      /** @type {unknown} */
      let read = null;
      if (text !== "") {
        try {
          read = JSON.parse(text);
        } catch {
          read = text;
        }
      }
      return { status: res.status, body: read };
    } catch {
      return { why: "down" };
    } finally {
      clearTimeout(timer);
    }
  };

  /**
   * @param {Watch} watch
   * @param {Sink} sink
   * @returns {() => void}
   */
  const subscribe = (watch, sink) => {
    const ctl = new AbortController();
    let open = true;
    /** @param {string} why */
    const end = (why) => {
      if (!open) return;
      open = false;
      sink.end(why);
    };
    const stop = () => {
      open = false;
      ctl.abort();
    };
    const path = checkedPath(watch?.path);
    const headers = headersOf("text/event-stream", watch?.framed);
    if (path === null || headers === null) {
      Promise.resolve().then(() => end("refused"));
      return stop;
    }
    // Departure from R11 (docs/architecture.md): the stream is read here,
    // not with the kit's stream(), which reconnects and has no single end.
    (async () => {
      let res;
      try {
        res = await fetch(base + path, {
          method: "GET",
          headers,
          credentials: "same-origin",
          redirect: "error",
          cache: "no-store",
          signal: ctl.signal,
        });
      } catch {
        return end("down");
      }
      const word = outcome(res);
      if (word !== null) return end(word);
      if (res.status !== 200) return end(endOf(res.status));
      const kind = res.headers.get("content-type") ?? "";
      const reader = res.body?.getReader();
      if (!kind.startsWith("text/event-stream") || !reader) return end("failed");
      const decoder = new TextDecoder();
      const read = sseReader((name, data) => {
        if (open) sink.event(name, data);
      });
      try {
        for (;;) {
          const next = await reader.read();
          if (!open) return;
          if (next.done) break;
          read(decoder.decode(next.value, { stream: true }));
        }
      } catch {
        // A stream that breaks, or one stopped, ends below.
      }
      end("lost");
    })();
    return stop;
  };

  return Object.freeze({ request, subscribe });
}

// The event the element fires when its reload note is pressed, by the
// element of tehas v2.1.0: a page that cancels it sets the next `src`.
export const RELOAD_EVENT = "tehas-plugin-view:reload";

/**
 * Takes over the reload press of each framed annex view of the page. A view
 * ends `reload` when the view site no longer serves the version it was
 * framed from, after an apply. The element would build the frame again at
 * the same `src`, that old version, and the relay would end the next call
 * `reload` again, for good. The page is drawn with the `src` of the version
 * served now, so the relay cancels the element's own rebuild and loads the
 * page again. A view of no annex is left to the element.
 * @param {{ addEventListener?: (type: string, listener: (e: { target: unknown, preventDefault: () => void }) => void) => void }} doc
 * @param {() => void} reload
 */
export function takeReload(doc, reload) {
  if (typeof doc.addEventListener !== "function") return;
  doc.addEventListener(RELOAD_EVENT, (e) => {
    const el = /** @type {{ getAttribute?: (name: string) => string | null } | null} */ (e.target);
    const annex = typeof el?.getAttribute === "function" ? el.getAttribute("data-annex") : null;
    if (typeof annex !== "string" || !ANNEX.test(annex)) return;
    e.preventDefault();
    reload();
  });
}

/**
 * Gives each `<tehas-plugin-view>` of the page that names its annex in
 * `data-annex` the relay of that annex, once the element is defined, so the
 * element's own field does not take the place of the relay set before, and
 * takes over their reload press ([`takeReload`]).
 * @param {{ querySelectorAll: (selector: string) => Iterable<{ getAttribute: (name: string) => string | null, relay: unknown }>, addEventListener?: (type: string, listener: (e: { target: unknown, preventDefault: () => void }) => void) => void }} doc
 * @param {{ fetch: Fetch, defined?: () => Promise<unknown>, reload?: () => void }} with_
 */
export async function install(doc, with_) {
  takeReload(doc, with_.reload ?? (() => location.reload()));
  const defined = with_.defined ?? (() => customElements.whenDefined("tehas-plugin-view"));
  await defined();
  for (const el of doc.querySelectorAll("tehas-plugin-view")) {
    const annex = el.getAttribute("data-annex");
    if (typeof annex === "string" && ANNEX.test(annex)) el.relay = relayOf(annex, with_.fetch);
  }
}

if (typeof document !== "undefined" && typeof customElements !== "undefined") {
  install(document, { fetch: (url, init) => globalThis.fetch(url, init) });
}
