// <tehas-plugin-view name src>: a plugin's view in a page (host/docs/frontend.md,
// "Plugin views"). It holds no library. It frames `src`, an address on another
// origin, in a sandbox that allows scripts and nothing else, so the view has
// an opaque origin: no cookie, no storage, no popup, no navigation of this
// page. Each load of the frame gets a MessageChannel port of its own in a
// `{type: "port", v: 1}` message, and a new load closes the old port with
// every nonce issued on it. The element listens on that port alone, never on
// the window's messages. The view answers `{type: "ready", v: 1}` on its
// port; until then it is loading, and with no answer in READY_MS it has
// failed and its frame goes. `off` takes the frame away. The state is in
// `data-tehas-state` and the event `tehas-plugin-view:state`; the note says
// it as text.
//
// The channel (api/plugin-view-*.schema.json): the view sends `ready`,
// `press`, `request` and `subscribe`; the element sends `context`, `output`,
// `answer`, `response`, `event`, `end` and `error`. A message of the view
// that fits none of its four, is over a limit or comes on a revoked port is
// dropped, and the element tells the view why with `error`. Each ready is
// answered with the host's context and the output. A `request` or a
// `subscribe` goes to the page's `relay`, never to the network: the element
// makes no call of its own, and the page's relay answers with the part's
// API. A relayed `reload` draws the element's own note, outside the frame,
// whose press builds the frame again. A press
// names an action of the page's `driver`, uses the single use nonce the
// element issued last on that load, and its answer goes to that load alone.
// A confirm is the element's own, drawn in this page outside the frame: one
// before an action that acts as the person, and one after a press whose run
// left a draft, showing its exact title and body. No message of a view can
// confirm. Text of the view never enters this page.

export const SANDBOX = "allow-scripts";
export const READY_MS = 10000;
// The channel's version, `v` of every message.
export const VERSION = 1;
// The most bytes of a view's message, as JSON text; a relayed call, a
// `request` or a `subscribe`, may be up to RELAY_MAX, the relay contract's cap.
export const MESSAGE_MAX = 65536;
export const RELAY_MAX = 16777216;
// The most messages of a view in any second, and in one load. A relayed call
// counts toward RATE but not LOAD_MAX, so a room open all day is not cut off;
// the element's own messages, a stream's events among them, count toward
// neither.
export const RATE = 20;
export const LOAD_MAX = 2000;
// The most relayed calls in flight on a load, and open streams.
export const RELAY_CALLS = 8;
export const RELAY_STREAMS = 4;
// The most bytes of an output or an answer, as JSON text.
export const HOST_MAX = 1048576;
// The deepest a view's message nests arrays and objects.
export const DEPTH_MAX = 32;
// A confirm takes a click only after half a second in which the page heard
// no pointerdown, pointerup, click, blur, focus or scroll, and its box did not
// move. Every other view's frame is hidden while it shows. A cancel or a
// discard holds off the next confirm, of either kind, as long. So a click
// meant for a view cannot land on it.
export const CONFIRM_MS = 500;
// The codes of `error`, and of an answer's error. Later releases may add
// codes; a view reads one it does not know as a refusal.
export const CODES = Object.freeze({
  malformed: "The message is not one a view may send.",
  unknown: "A view does not send a message of this type.",
  "too-large": "The message is over 65536 bytes, or a call over 16777216.",
  "too-many": "Too many messages: at most 20 a second and 2000 a load.",
  busy: "A press is in flight, or 8 calls or 4 streams are open.",
  nonce: "The nonce is not the one this load was given last.",
  action: "The plugin has no such action.",
  refused: "The press was not confirmed.",
  failed: "The run failed.",
});
// A plugin's name, as the dock reads it.
const NAME = /^[a-z][a-z0-9]{0,11}$/;
const ACTION = /^[a-z-]{1,16}$/;
const NONCE = /^[0-9a-f]{32}$/;
const RUN = /^[A-Za-z0-9._-]{1,64}$/;
const AT = /^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$/;
// The relay's words, by api/plugin-view-request.schema.json and its siblings.
const ID = /^[A-Za-z0-9_-]{1,32}$/;
const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const PATH = /^[A-Za-z0-9][^\u0000-\u001F\u007F-\u009F\s:*\\#]*$/;
// A dot or dot dot segment, with a `;` parameter too. The schemas' `not`
// holds the same two patterns.
const DOTS = /(^|[/?])\.\.?([/?;]|$)/;
// What a reader of the path, before its query, could take for another path
// once it decodes it, each listed: `//`; `%2E`, `%2F`, `%5C` and `%25`; an
// encoded `;` or `?` (`%3B`, `%3F`) right after a dot or dot dot segment;
// `%C0` and `%C1`; and, raw or percent-encoded as UTF-8, U+FF0E, U+FF0F,
// U+FF3C, U+2215, U+2024, U+2025, U+FE52, U+FE68 and U+FEFF. Hex in any case.
// The page's relay checks the decoded path too.
const BENT = /^[^?]*(\/\/|%2[eEfF]|%5[cC]|%25|(^|\/)\.\.?%3[bBfF]|%[cC][01]|%[eE][fF]%[bB][cC]%(8[eEfF]|[bB][cC])|%[eE]2%80%[aA][45]|%[eE]2%88%95|%[eE][fF]%[bB]9%(92|[aA]8)|%[eE][fF]%[bB][bB]%[bB][fF]|\uFF0E|\uFF0F|\uFF3C|\u2215|\u2024|\u2025|\uFE52|\uFE68|\uFEFF)/;
const EVENT = /^[A-Za-z0-9._-]{1,64}$/;
const WHY = /^[a-z][a-z-]{0,31}$/;
// The context's words, by api/plugin-view-context.schema.json. A view, theme
// or locale the page gave outside its grammar is sent as null; a part outside
// its grammar loads no view, since null would say industry shows it.
const PART = /^[a-z0-9][a-z0-9-]{0,62}$/;
const VIEW = /^[a-z-]{1,16}$/;
const THEME = /^[a-z][a-z0-9-]{0,31}$/;
const LOCALE = /^[A-Za-z]{2,8}(-[A-Za-z0-9]{1,8}){0,8}$/;
// The version in a frame's /_v/<version>/ path.
const FRAMED = /^\/_v\/([0-9A-Za-z][0-9A-Za-z.+-]{0,63})\//;
// What a confirm hears in the window while it shows: a press of a pointer, and
// focus moving or the page scrolling, which a press inside a frame can cause.
const HEARD = ["pointerdown", "pointerup", "click", "blur", "focus", "scroll"];

/**
 * An action of the plugin: its id, the manifest's label a confirm names, and
 * whether it acts as the person, with the person's credential.
 * @typedef {{ id: string, label: string, person?: boolean }} Action
 */
/**
 * A draft a pressed run left, filed under the person's name only after the
 * element's confirm.
 * @typedef {{ title: string, body: string }} Draft
 */
/**
 * What a run of a press returned: a result, or the code of a refusal, and a
 * draft when the run left one.
 * @typedef {{ result?: unknown, error?: string, draft?: Draft }} Outcome
 */
/**
 * What the page gives the element to run presses with: the actions, a press,
 * which runs the action once for the signed-in person, and the filing of a
 * confirmed draft.
 * @typedef {{
 *   actions: Action[],
 *   press: (p: { action: string, args: Record<string, unknown>, nonce: string }) => Promise<Outcome>,
 *   file: (d: Draft) => Promise<unknown>,
 * }} Driver
 */
/**
 * A relayed call as the element hands it to the page's relay, with the
 * framed version, the `/_v/<version>/` the frame was loaded from, or null.
 * @typedef {{ method: string, path: string, body?: unknown, framed: string | null }} Call
 */
/**
 * A relayed stream's opening, as the element hands it to the page's relay.
 * @typedef {{ path: string, framed: string | null }} Watch
 */
/**
 * What the page's relay answers a call with: the part's status and body, or
 * a word why there is none (`reload` for a framed version the part does not
 * serve).
 * @typedef {{ status: number, body: unknown } | { why: string }} Reply
 */
/**
 * Where the page's relay sends a stream: each event, and one end with why.
 * @typedef {{ event: (name: string, data: string) => void, end: (why: string) => void }} Sink
 */
/**
 * What the page gives the element to relay a view's calls with. The page
 * calls the part's API with its own credentials; the view holds none.
 * `subscribe` answers a stop, which the element calls when the load goes.
 * @typedef {{
 *   request: (call: Call) => Promise<Reply>,
 *   subscribe: (watch: Watch, sink: Sink) => (() => void),
 * }} Relay
 */
/**
 * The output the page gives the element: the last run, or null, and its files.
 * @typedef {{ run: { id: string, at: string } | null, files: Record<string, string> }} Output
 */
/**
 * A view's message the element takes, or why it refused one.
 * @typedef {{ type: "ready" }
 *   | { type: "press", action: string, nonce: string, args: Record<string, unknown> }
 *   | { type: "request", id: string, method: string, path: string, body?: unknown }
 *   | { type: "subscribe", id: string, path: string }
 *   | { type: "refused", code: string }} Heard
 */

// An http: or https: address with no credentials on another origin, or null.
/**
 * @param {unknown} raw
 * @param {string} origin
 * @returns {string | null}
 */
export function address(raw, origin) {
  if (typeof raw !== "string" || raw.length > 512) return null;
  let url;
  try {
    url = new URL(raw);
  } catch {
    return null;
  }
  if ((url.protocol !== "http:" && url.protocol !== "https:") || url.username || url.password) return null;
  return url.origin === origin ? null : url.href;
}

/**
 * The bytes of `data` as JSON text, or -1 when it is not plain JSON data
 * (null, a boolean, a finite number, a string, or arrays and plain objects of
 * them nested at most DEPTH_MAX deep, no key `__proto__`). Past `max` it stops counting and
 * answers `max + 1`.
 * @param {unknown} data
 * @param {number} max
 * @returns {number}
 */
export function measure(data, max) {
  /** @type {[unknown, number][]} */
  const todo = [[data, 0]];
  // Every value and every key is at least a byte of the text.
  let least = 0;
  while (todo.length) {
    const [value, depth] = /** @type {[unknown, number]} */ (todo.pop());
    least += 1;
    if (least > max) return max + 1;
    if (value === null || typeof value === "boolean") continue;
    if (typeof value === "string") {
      least += value.length;
      continue;
    }
    if (typeof value === "number") {
      if (!Number.isFinite(value)) return -1;
      continue;
    }
    if (typeof value !== "object" || depth >= DEPTH_MAX) return -1;
    if (Array.isArray(value)) {
      if (Object.getPrototypeOf(value) !== Array.prototype) return -1;
      for (let i = 0; i < value.length; i++) {
        // A hole is no JSON value.
        if (!(i in value)) return -1;
        todo.push([value[i], depth + 1]);
      }
      continue;
    }
    const proto = Object.getPrototypeOf(value);
    if (proto !== Object.prototype && proto !== null) return -1;
    for (const [k, v] of Object.entries(value)) {
      // A reader that copies it would set a prototype.
      if (k === "__proto__") return -1;
      least += k.length;
      todo.push([v, depth + 1]);
    }
  }
  if (least > max) return max + 1;
  const bytes = new TextEncoder().encode(JSON.stringify(data)).length;
  return bytes > max ? max + 1 : bytes;
}

/**
 * @param {unknown} value
 * @returns {value is Record<string, unknown>}
 */
function plain(value) {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

/**
 * @param {Record<string, unknown>} m
 * @param {string[]} keys
 * @returns {boolean}
 */
function exactly(m, keys) {
  const have = Object.keys(m);
  return have.length === keys.length && keys.every((k) => Object.hasOwn(m, k));
}

/**
 * Whether `data` says it is a relayed call, a `request` or a `subscribe`.
 * @param {unknown} data
 * @returns {boolean}
 */
function relayed(data) {
  return plain(data) && (data.type === "request" || data.type === "subscribe");
}

/**
 * @param {unknown} path
 * @returns {path is string}
 */
function relative(path) {
  return typeof path === "string" && path.length <= 2048 && PATH.test(path) && !DOTS.test(path) && !BENT.test(path);
}

/**
 * A message of a view, read by api/plugin-view-ready.schema.json,
 * api/plugin-view-press.schema.json, api/plugin-view-request.schema.json and
 * api/plugin-view-subscribe.schema.json, or the code it is refused with.
 * `ports` are those it transferred: a view transfers none.
 * @param {unknown} data
 * @param {readonly unknown[]} [ports]
 * @returns {Heard}
 */
export function decode(data, ports = []) {
  if (ports.length) return { type: "refused", code: "malformed" };
  // Only a well formed call may be up to RELAY_MAX; anything else, a
  // malformed call among them, is held to MESSAGE_MAX.
  const bytes = measure(data, relayed(data) ? RELAY_MAX : MESSAGE_MAX);
  if (bytes < 0) return { type: "refused", code: "malformed" };
  if (bytes > RELAY_MAX || (bytes > MESSAGE_MAX && !relayed(data))) return { type: "refused", code: "too-large" };
  const m = read(data);
  if (bytes > MESSAGE_MAX && m.type !== "request" && m.type !== "subscribe") return { type: "refused", code: "too-large" };
  return m;
}

/**
 * A message of plain JSON data within RELAY_MAX, read by its schema.
 * @param {unknown} data
 * @returns {Heard}
 */
function read(data) {
  if (!plain(data) || typeof data.type !== "string" || data.v !== VERSION) {
    return { type: "refused", code: "malformed" };
  }
  if (data.type === "ready") {
    return exactly(data, ["type", "v"]) ? { type: "ready" } : { type: "refused", code: "malformed" };
  }
  if (data.type === "press") {
    const { action, nonce, args } = data;
    if (
      !exactly(data, ["type", "v", "action", "nonce", "args"]) ||
      typeof action !== "string" ||
      !ACTION.test(action) ||
      typeof nonce !== "string" ||
      !NONCE.test(nonce) ||
      !plain(args)
    ) {
      return { type: "refused", code: "malformed" };
    }
    return { type: "press", action, nonce, args };
  }
  if (data.type === "request") {
    const { id, method, path } = data;
    const keys = ["type", "v", "id", "method", "path"];
    if (Object.hasOwn(data, "body")) keys.push("body");
    if (
      !exactly(data, keys) ||
      typeof id !== "string" ||
      !ID.test(id) ||
      typeof method !== "string" ||
      !METHODS.includes(method) ||
      !relative(path)
    ) {
      return { type: "refused", code: "malformed" };
    }
    return Object.hasOwn(data, "body") ? { type: "request", id, method, path, body: data.body } : { type: "request", id, method, path };
  }
  if (data.type === "subscribe") {
    const { id, path } = data;
    if (!exactly(data, ["type", "v", "id", "path"]) || typeof id !== "string" || !ID.test(id) || !relative(path)) {
      return { type: "refused", code: "malformed" };
    }
    return { type: "subscribe", id, path };
  }
  return { type: "refused", code: "unknown" };
}

/**
 * @param {unknown} data
 * @returns {boolean}
 */
export function isReady(data) {
  return decode(data).type === "ready";
}

/**
 * The page's output as the element sends it, or null when it is not one.
 * @param {unknown} out
 * @returns {Output | null}
 */
function readOutput(out) {
  if (!plain(out) || !exactly(out, ["run", "files"])) return null;
  const { run, files } = out;
  if (run !== null) {
    if (!plain(run) || !exactly(run, ["id", "at"])) return null;
    if (typeof run.id !== "string" || !RUN.test(run.id) || typeof run.at !== "string" || !AT.test(run.at)) return null;
  }
  if (!plain(files) || !Object.values(files).every((t) => typeof t === "string")) return null;
  const read = /** @type {Output} */ ({ run, files });
  return measure({ type: "output", v: VERSION, ...read, next: "0".repeat(32) }, HOST_MAX) >>> 0 > HOST_MAX ? null : read;
}

/**
 * @param {unknown} draft
 * @returns {Draft | null}
 */
function readDraft(draft) {
  if (!plain(draft) || !exactly(draft, ["title", "body"])) return null;
  const { title, body } = draft;
  if (typeof title !== "string" || !title || typeof body !== "string") return null;
  return measure(draft, HOST_MAX) > HOST_MAX ? null : { title, body };
}

/** @returns {string} */
function nonce() {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * The page's answer to a relayed call as the message to the view, or the
 * end of the call when it is no answer or past HOST_MAX.
 * @param {string} id
 * @param {unknown} reply
 * @returns {Record<string, unknown>}
 */
function readReply(id, reply) {
  const failed = { type: "end", v: VERSION, id, why: "failed" };
  if (!plain(reply)) return failed;
  if (exactly(reply, ["why"])) {
    return typeof reply.why === "string" && WHY.test(reply.why) ? { type: "end", v: VERSION, id, why: reply.why } : failed;
  }
  const { status } = reply;
  if (!exactly(reply, ["status", "body"]) || !Number.isInteger(status) || Number(status) < 100 || Number(status) > 599) return failed;
  const response = { type: "response", v: VERSION, id, status, body: reply.body };
  const bytes = measure(response, HOST_MAX);
  return bytes < 0 || bytes > HOST_MAX ? failed : response;
}

/**
 * The page's stop of a stream, called once; a stop that throws ends nothing
 * more, and never throws back into the relay or the element.
 * @param {() => void} stop
 */
function halt(stop) {
  try {
    stop();
  } catch {
    // The page's stop failed; the stream is gone from the view all the same.
  }
}

/**
 * A value of the page's attribute when it is a word of its grammar, or null.
 * @param {string | null} value
 * @param {RegExp} grammar
 * @returns {string | null}
 */
function word(value, grammar) {
  return value !== null && grammar.test(value) ? value : null;
}

/**
 * Whether two addresses are on one origin; an address that is none is on no
 * origin.
 * @param {string} a
 * @param {string | null} b
 * @returns {boolean}
 */
function sameOrigin(a, b) {
  try {
    return b !== null && new URL(a).origin === new URL(b).origin;
  } catch {
    return false;
  }
}

/**
 * The version of a frame's `/_v/<version>/` address, or null.
 * @param {string} src
 * @returns {string | null}
 */
function framedOf(src) {
  return FRAMED.exec(new URL(src).pathname)?.[1] ?? null;
}

// One load of the frame: its port, the one nonce it may press with, its
// messages so far and their times, and its relayed calls and streams open.
class Load {
  /** @param {MessagePort} port */
  constructor(port) {
    this.port = port;
    /** @type {string | null} */
    this.nonce = null;
    this.count = 0;
    /** @type {number[]} */
    this.times = [];
    this.ready = false;
    /** @type {Set<string>} */
    this.calls = new Set();
    /**
     * Each open stream's stop.
     * @type {Map<string, () => void>}
     */
    this.streams = new Map();
  }
}

class PluginView extends HTMLElement {
  static observedAttributes = ["name", "src", "off", "part"];
  // The elements connected now, and those with a confirm showing.
  /** @type {Set<PluginView>} */
  static #views = new Set();
  /** @type {Set<PluginView>} */
  static #confirming = new Set();
  /** @type {HTMLIFrameElement | null} */
  #frame = null;
  /** @type {Load | null} */
  #load = null;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #timer = undefined;
  /** @type {HTMLParagraphElement | null} */
  #note = null;
  /** @type {HTMLDivElement | null} */
  #reload = null;
  // The version of the frame's /_v/<version>/ address, or null.
  /** @type {string | null} */
  #framed = null;
  /** @type {Output} */
  #output = { run: null, files: {} };
  /** @type {((yes: boolean) => void) | null} */
  #settle = null;
  // A press in flight, on any load: a view that loads its frame again
  // cannot press until the run ends.
  #flight = false;
  // The time of the last cancel or discard: a confirm takes a click only
  // CONFIRM_MS after it.
  #cancelled = -Infinity;
  // Each relay's calls in flight on any load, counted until it settles them:
  // a view that loads its frame again cannot pile up more. Another plugin's
  // relay has a count of its own.
  /** @type {WeakMap<Relay, number>} */
  #inflight = new WeakMap();
  // The `src` the reload press was made at, until the page sets the next
  // `src`, which is the same plugin's when it is on the same origin. Another
  // name or part, or leaving the page, ends it.
  /** @type {string | null} */
  #reloading = null;
  // The reload note's guard of the window, while the note shows.
  /** @type {(() => void) | null} */
  #unguard = null;
  // Whether the element was ever on a page: after that, any change of part
  // is another factory.
  #ever = false;
  // An upgrade tells the attributes before the connect; only the connect loads.
  #connected = false;
  /**
   * What runs this view's presses; with none, every press is refused.
   * @type {Driver | null}
   */
  driver = null;
  /**
   * What relays this view's requests and streams to its part; with none,
   * each ends `no-relay`.
   * @type {Relay | null}
   */
  relay = null;

  connectedCallback() {
    this.#connected = true;
    this.#ever = true;
    PluginView.#views.add(this);
    this.#show();
  }

  disconnectedCallback() {
    this.#connected = false;
    this.#reloading = null;
    this.#close();
    PluginView.#views.delete(this);
  }

  // While any confirm shows, every other view's frame is hidden and takes no
  // pointer, so a frame cannot move or hide to bring a confirm under a click.
  static #cover() {
    for (const view of PluginView.#views) {
      const frame = view.#frame;
      if (!frame) continue;
      const covered = [...PluginView.#confirming].some((c) => c !== view);
      frame.style.visibility = covered ? "hidden" : "";
      frame.style.pointerEvents = covered ? "none" : "";
    }
  }

  /**
   * @param {string} attr
   * @param {string | null} before
   * @param {string | null} after
   */
  attributeChangedCallback(attr, before, after) {
    // The page that took a reload over and sets the same `src` asks for the
    // frame again at it; that ends the hand-over.
    if (before === after) {
      if (attr === "src" && this.#reloading !== null) {
        this.#reloading = null;
        if (this.#connected) this.#show();
      }
      return;
    }
    // Another plugin, or another factory, in this element gets nothing of the
    // one before it. The first `src` the page sets after a reload press, on
    // the same origin, is the same plugin at its current version. For `part`
    // a null before is a scope too, industry's.
    let same = attr === "off";
    if (attr === "src" && this.#reloading !== null) {
      same = sameOrigin(this.#reloading, after);
      this.#reloading = null;
    }
    if (attr === "name" || attr === "part") this.#reloading = null;
    // A part changed while the element is away is another factory when it
    // comes back.
    const scoped = before !== null || (attr === "part" && this.#ever);
    if (!same && scoped) {
      this.#output = { run: null, files: {} };
      this.driver = null;
      this.relay = null;
    }
    if (this.#connected) this.#show();
  }

  /**
   * The plugin's last output, sent to the view now when it is ready and on
   * each ready after. False, and nothing sent, when it is not an output
   * (a draft never comes this way) or is over HOST_MAX.
   * @param {unknown} out
   * @returns {boolean}
   */
  output(out) {
    const read = readOutput(out);
    if (!read) return false;
    this.#output = read;
    const load = this.#load;
    if (load?.ready) this.#push(load);
    return true;
  }

  #show() {
    this.#close();
    const name = this.getAttribute("name") ?? "";
    const src = address(this.getAttribute("src"), location.origin);
    if (!NAME.test(name) || !src) return this.#state("failed", "This view has no address it may load.");
    // A part the page gave outside its grammar is a page's mistake; sending
    // null would say industry shows the view, so nothing loads.
    const part = this.getAttribute("part");
    if (part !== null && !PART.test(part)) return this.#state("failed", "This view has no factory it may show.");
    if (this.hasAttribute("off")) return this.#state("off", `${name} is off.`);
    const frame = document.createElement("iframe");
    frame.setAttribute("sandbox", SANDBOX);
    frame.setAttribute("referrerpolicy", "no-referrer");
    frame.setAttribute("title", name);
    Object.assign(frame.style, { border: "0", width: "100%", height: "100%" });
    frame.addEventListener("load", () => this.#begin(frame, name));
    frame.src = src;
    this.#framed = framedOf(src);
    this.#frame = frame;
    this.append(frame);
    PluginView.#cover();
    this.#wait(name);
  }

  // A load of the frame, the first or one the view made: a new port, and
  // the old one closed with whatever was issued on it.
  /**
   * @param {HTMLIFrameElement} frame
   * @param {string} name
   */
  #begin(frame, name) {
    if (frame !== this.#frame) return;
    this.#revoke();
    const { port1, port2 } = new MessageChannel();
    const load = new Load(port1);
    this.#load = load;
    // A closed port hears nothing more; the check also drops a message a
    // browser queued before the close.
    port1.onmessage = (e) => this.#hear(load, e.data, e.ports, name);
    port1.onmessageerror = () => this.#hear(load, undefined, [], name);
    frame.contentWindow?.postMessage({ type: "port", v: VERSION }, "*", [port2]);
    this.#wait(name);
  }

  /**
   * @param {Load} load
   * @param {unknown} data
   * @param {readonly unknown[]} ports
   * @param {string} name
   */
  #hear(load, data, ports, name) {
    if (this.#load !== load) return;
    const now = Date.now();
    load.times.push(now);
    while (load.times.length && load.times[0] <= now - 1000) load.times.shift();
    if (load.times.length > RATE) return this.#refuse(load, "too-many");
    const m = decode(data, ports);
    // A well formed call is past LOAD_MAX; every other message counts.
    if (m.type !== "request" && m.type !== "subscribe") {
      load.count += 1;
      if (load.count > LOAD_MAX) return this.#refuse(load, "too-many");
    }
    if (m.type === "refused") return this.#refuse(load, m.code);
    if (m.type === "ready") {
      if (!load.ready) {
        load.ready = true;
        clearTimeout(this.#timer);
        this.#state("ready", "");
      }
      this.#context(load);
      return this.#push(load);
    }
    if (m.type === "request" || m.type === "subscribe") {
      if (load.calls.has(m.id) || load.streams.has(m.id)) return this.#refuse(load, "malformed");
      const relay = this.relay;
      if (!relay) return this.#send(load, { type: "end", v: VERSION, id: m.id, why: "no-relay" });
      if (m.type === "request") {
        if ((this.#inflight.get(relay) ?? 0) >= RELAY_CALLS) return this.#refuse(load, "busy");
        return this.#request(load, m, relay);
      }
      if (load.streams.size >= RELAY_STREAMS) return this.#refuse(load, "busy");
      return this.#subscribe(load, m, relay);
    }
    if (this.#flight) return this.#refuse(load, "busy");
    if (load.nonce === null || m.nonce !== load.nonce) return this.#refuse(load, "nonce");
    load.nonce = null;
    this.#flight = true;
    this.#press(load, m, name).finally(() => {
      this.#flight = false;
    });
  }

  /**
   * @param {Load} load
   * @param {{ action: string, nonce: string, args: Record<string, unknown> }} m
   * @param {string} name
   */
  async #press(load, m, name) {
    const outcome = await this.#run(load, m, name);
    if (this.#load !== load) return;
    const next = nonce();
    load.nonce = next;
    /** @type {Record<string, unknown>} */
    const answer = { type: "answer", v: VERSION, nonce: m.nonce, next };
    if (outcome.error !== undefined) answer.error = { code: outcome.error, text: CODES[outcome.error] };
    else answer.result = outcome.result;
    if (measure(answer, HOST_MAX) >>> 0 > HOST_MAX) {
      delete answer.result;
      answer.error = { code: "failed", text: CODES.failed };
    }
    load.port.postMessage(answer);
    const draft = outcome.error === undefined ? outcome.draft : null;
    const driver = this.driver;
    if (!draft || !driver) return;
    // A draft right after a cancel or a discard draws no new confirm and is dropped.
    if (Date.now() - this.#cancelled < CONFIRM_MS) return;
    const yes = await this.#confirm(
      load,
      `${name} would file this issue under your name.`,
      draft,
      ["File", "Discard"],
    );
    if (yes && this.#load === load) {
      try {
        await driver.file(draft);
      } catch {
        // The filing failed; nothing was filed, and the view is not told.
      }
    }
  }

  // The press's run, after the element's confirm when the action acts as the
  // person: a result, or a refusal by code, with the draft it left.
  /**
   * @param {Load} load
   * @param {{ action: string, nonce: string, args: Record<string, unknown> }} m
   * @param {string} name
   * @returns {Promise<{ error: keyof typeof CODES } | { error?: undefined, result: unknown, draft: Draft | null }>}
   */
  async #run(load, m, name) {
    const driver = this.driver;
    const action = driver?.actions.find((a) => a.id === m.action);
    if (!driver || !action) return { error: "action" };
    if (action.person) {
      // A press right after a cancel draws no new confirm.
      if (Date.now() - this.#cancelled < CONFIRM_MS) return { error: "refused" };
      const yes = await this.#confirm(load, `${name} asks to act as you: ${action.label}.`, null, ["Run", "Cancel"]);
      if (!yes) return { error: "refused" };
    }
    if (this.#load !== load) return { error: "refused" };
    /** @type {unknown} */
    let out;
    try {
      out = await driver.press({ action: m.action, args: m.args, nonce: m.nonce });
    } catch {
      return { error: "failed" };
    }
    if (!plain(out)) return { error: "failed" };
    if (Object.hasOwn(out, "error")) {
      const code = out.error;
      return { error: typeof code === "string" && Object.hasOwn(CODES, code) ? /** @type {keyof typeof CODES} */ (code) : "failed" };
    }
    if (!Object.hasOwn(out, "result") || measure(out.result, HOST_MAX) < 0) return { error: "failed" };
    return { result: out.result, draft: Object.hasOwn(out, "draft") ? readDraft(out.draft) : null };
  }

  // A confirm drawn by the element in this page, outside the frame, which is
  // hidden while it shows, as is every other view's frame. While it shows it
  // hears HEARD in the window and checks its box's place at each draw and
  // each press. It takes a person's click only when the CONFIRM_MS before its
  // gesture held none of those events, no move of the box, no cancel and no
  // drawing of the confirm. Only its first button says yes; a new load or
  // leaving the page says no.
  /**
   * @param {Load} load
   * @param {string} text
   * @param {Draft | null} draft
   * @param {[string, string]} words
   * @returns {Promise<boolean>}
   */
  #confirm(load, text, draft, words) {
    if (this.#load !== load || this.#settle) return Promise.resolve(false);
    const box = document.createElement("div");
    box.className = "tehas-plugin-view-confirm";
    box.setAttribute("role", "alertdialog");
    const say = document.createElement("p");
    say.textContent = text;
    box.append(say);
    if (draft) {
      const title = document.createElement("p");
      title.className = "tehas-plugin-view-draft-title";
      title.textContent = draft.title;
      const body = document.createElement("pre");
      body.className = "tehas-plugin-view-draft-body";
      body.textContent = draft.body;
      box.append(title, body);
    }
    const shown = Date.now();
    const frame = this.#frame;
    if (frame) frame.hidden = true;
    /** @type {{ takes: (e: Event) => boolean, stop: () => void } | null} */
    let guard = null;
    return new Promise((resolve) => {
      /** @param {boolean} yes */
      const settle = (yes) => {
        if (this.#settle !== settle) return;
        this.#settle = null;
        guard?.stop();
        box.remove();
        if (frame) frame.hidden = false;
        PluginView.#confirming.delete(this);
        PluginView.#cover();
        resolve(yes);
      };
      this.#settle = settle;
      words.forEach((word, i) => {
        const button = document.createElement("button");
        button.setAttribute("type", "button");
        button.textContent = word;
        button.addEventListener("click", (e) => {
          if (!guard?.takes(e)) return;
          if (i !== 0) this.#cancelled = Date.now();
          settle(i === 0 && this.#load === load);
        });
        box.append(button);
      });
      this.append(box);
      PluginView.#confirming.add(this);
      PluginView.#cover();
      guard = this.#guard(box, shown);
    });
  }

  // What keeps a click meant for something else off a box the element drew
  // in this page, a confirm or the reload note: while the box shows it hears
  // HEARD in the window and checks the box's place at each draw and each
  // press. `takes` is true only for a person's click whose gesture began
  // CONFIRM_MS after the box was drawn and after every one of those events,
  // move of the box and cancel. `stop` ends the listening.
  /**
   * @param {HTMLElement} box
   * @param {number} shown
   * @returns {{ takes: (e: Event) => boolean, stop: () => void }}
   */
  #guard(box, shown) {
    // Whether the gesture under way began after a quiet CONFIRM_MS: set by its
    // pointerdown, or by its click when no pointerdown came (a key). The time
    // of the last event this guard heard or move of its box is its own, so a
    // confirm and the reload note can show together.
    let quiet = false;
    let down = false;
    let pointer = -Infinity;
    /** @type {DOMRect | null} */
    let place = null;
    // Whether the box moved since its place was last read.
    const moved = () => {
      const was = place;
      place = box.getBoundingClientRect();
      return was !== null && (place.x !== was.x || place.y !== was.y || place.width !== was.width || place.height !== was.height);
    };
    /** @param {Event} e */
    const hear = (e) => {
      if (!e.isTrusted) return;
      const now = Date.now();
      if (moved()) pointer = now;
      if (e.type === "pointerdown" || (e.type === "click" && !down)) {
        quiet = now - Math.max(shown, pointer, this.#cancelled) >= CONFIRM_MS;
      }
      if (e.type === "pointerdown") down = true;
      if (e.type === "click") down = false;
      pointer = now;
    };
    let drawing = 0;
    const draw = () => {
      if (moved()) pointer = Date.now();
      drawing = requestAnimationFrame(draw);
    };
    for (const type of HEARD) globalThis.addEventListener(type, hear, true);
    moved();
    drawing = requestAnimationFrame(draw);
    return {
      takes: (e) => e.isTrusted && quiet,
      stop: () => {
        for (const type of HEARD) globalThis.removeEventListener(type, hear, true);
        cancelAnimationFrame(drawing);
      },
    };
  }

  // The host's context to a ready load: what the page gave in its
  // attributes, the channel's version and the framed version. Nothing of the
  // person: no name, no session, no token.
  /** @param {Load} load */
  #context(load) {
    load.port.postMessage({
      type: "context",
      v: VERSION,
      part: word(this.getAttribute("part"), PART),
      view: word(this.getAttribute("view"), VIEW),
      theme: word(this.getAttribute("theme"), THEME),
      locale: word(this.getAttribute("locale"), LOCALE),
      protocol: VERSION,
      framed: this.#framed,
    });
  }

  // A relayed call, handed to the page's relay; its answer goes to this load
  // alone, while it is the load.
  /**
   * @param {Load} load
   * @param {{ id: string, method: string, path: string, body?: unknown }} m
   * @param {Relay} relay
   */
  async #request(load, m, relay) {
    load.calls.add(m.id);
    this.#inflight.set(relay, (this.#inflight.get(relay) ?? 0) + 1);
    /** @type {Call} */
    const call = { method: m.method, path: m.path, framed: this.#framed };
    if (Object.hasOwn(m, "body")) call.body = m.body;
    /** @type {unknown} */
    let reply;
    try {
      reply = await relay.request(call);
    } catch {
      reply = null;
    } finally {
      this.#inflight.set(relay, (this.#inflight.get(relay) ?? 1) - 1);
    }
    if (this.#load !== load) return;
    load.calls.delete(m.id);
    this.#send(load, readReply(m.id, reply));
  }

  // A relayed stream: each event the page's relay sends while it is open,
  // then one end. A new load or leaving the page stops it.
  /**
   * @param {Load} load
   * @param {{ id: string, path: string }} m
   * @param {Relay} relay
   */
  #subscribe(load, m, relay) {
    let open = true;
    /** @type {() => void} */
    let stop = () => {};
    /** @param {string} why */
    const end = (why) => {
      if (!open) return;
      open = false;
      load.streams.delete(m.id);
      if (this.#load === load) this.#send(load, { type: "end", v: VERSION, id: m.id, why: WHY.test(why) ? why : "failed" });
    };
    load.streams.set(m.id, () => {
      open = false;
      halt(stop);
    });
    /** @type {Sink} */
    const sink = {
      event: (name, data) => {
        if (!open || this.#load !== load) return;
        const event = { type: "event", v: VERSION, id: m.id, name, data };
        if (typeof name !== "string" || !EVENT.test(name) || typeof data !== "string" || measure(event, HOST_MAX) > HOST_MAX) {
          end("failed");
          return halt(stop);
        }
        load.port.postMessage(event);
      },
      end: (why) => end(typeof why === "string" ? why : "failed"),
    };
    /** @type {unknown} */
    let got;
    try {
      got = relay.subscribe({ path: m.path, framed: this.#framed }, sink);
    } catch {
      return end("failed");
    }
    // A stream with no stop cannot be closed, so it ends now.
    if (typeof got !== "function") return end("failed");
    stop = /** @type {() => void} */ (got);
    // Ended before the relay gave its stop: stop it now, or nothing will.
    if (!open) halt(stop);
  }

  // A relay message to the view; a `reload` end also draws the element's
  // note, outside the frame.
  /**
   * @param {Load} load
   * @param {Record<string, unknown>} message
   */
  #send(load, message) {
    load.port.postMessage(message);
    if (message.type === "end" && message.why === "reload") this.#offerReload();
  }

  // "A newer version is ready", drawn by the element in this page. Its press
  // tells the page, which sets the `src` of the current version, in the event
  // or later after calling preventDefault; with no preventDefault the element
  // builds the frame again at the `src` it then has.
  #offerReload() {
    if (this.#reload) return;
    const box = document.createElement("div");
    box.className = "tehas-plugin-view-reload";
    box.setAttribute("role", "status");
    const say = document.createElement("p");
    say.textContent = "A newer version is ready.";
    const press = document.createElement("button");
    press.setAttribute("type", "button");
    press.textContent = "Reload";
    box.append(say, press);
    this.#reload = box;
    this.append(box);
    const guard = this.#guard(box, Date.now());
    this.#unguard = guard.stop;
    press.addEventListener("click", (e) => {
      if (!guard.takes(e)) return;
      const src = this.getAttribute("src");
      this.#dropReload();
      this.#reloading = src;
      const event = new CustomEvent("tehas-plugin-view:reload", { bubbles: true, cancelable: true, detail: { framed: this.#framed } });
      // A page that called preventDefault sets the new `src` itself, later.
      if (!this.dispatchEvent(event)) return;
      this.#reloading = null;
      if (this.#connected && this.getAttribute("src") === src) this.#show();
    });
  }

  #dropReload() {
    this.#unguard?.();
    this.#unguard = null;
    this.#reload?.remove();
    this.#reload = null;
  }

  // The output to a ready load, with a fresh nonce that revokes the last.
  /** @param {Load} load */
  #push(load) {
    const next = nonce();
    load.nonce = next;
    load.port.postMessage({ type: "output", v: VERSION, run: this.#output.run, files: this.#output.files, next });
  }

  /**
   * @param {Load} load
   * @param {string} code
   */
  #refuse(load, code) {
    const known = /** @type {keyof typeof CODES} */ (Object.hasOwn(CODES, code) ? code : "malformed");
    load.port.postMessage({ type: "error", v: VERSION, code: known, text: CODES[known] });
  }

  /** @param {string} name */
  #wait(name) {
    clearTimeout(this.#timer);
    this.#state("loading", `Loading the view of ${name}.`);
    this.#timer = setTimeout(() => {
      this.#close();
      this.#state("failed", `The view of ${name} did not load.`);
    }, READY_MS);
  }

  // The load's port closed, its nonce gone with it, its streams stopped, and
  // its confirm said no.
  #revoke() {
    const load = this.#load;
    if (load) {
      for (const stop of load.streams.values()) halt(stop);
      load.streams.clear();
    }
    this.#load?.port.close();
    this.#load = null;
    this.#settle?.(false);
  }

  #close() {
    clearTimeout(this.#timer);
    this.#revoke();
    this.#dropReload();
    this.#frame?.remove();
    this.#frame = null;
  }

  /**
   * @param {"loading" | "ready" | "failed" | "off"} state
   * @param {string} text
   */
  #state(state, text) {
    if (!this.#note) {
      this.#note = document.createElement("p");
      this.#note.className = "tehas-plugin-view-note";
      this.#note.setAttribute("role", "status");
      this.append(this.#note);
    }
    this.#note.textContent = text;
    this.#note.hidden = state === "ready";
    if (this.getAttribute("data-tehas-state") === state) return;
    this.setAttribute("data-tehas-state", state);
    this.dispatchEvent(new CustomEvent("tehas-plugin-view:state", { bubbles: true, detail: { state } }));
  }
}

if (typeof customElements !== "undefined" && !customElements.get("tehas-plugin-view")) {
  customElements.define("tehas-plugin-view", PluginView);
}
