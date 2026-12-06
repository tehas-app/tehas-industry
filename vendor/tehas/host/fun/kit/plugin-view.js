// <tehas-plugin-view name src>: a plugin's view in a page (host/docs/frontend.md,
// "Plugin views"). It holds no library. It frames `src`, an address on another
// origin, in a sandbox that allows scripts and nothing else, so the view has
// an opaque origin: no cookie, no storage, no popup, no navigation of this
// page. Each load of the frame gets a MessageChannel port of its own in a
// `{type: "port", v: 1}` message, and a new load closes the old port. The view
// answers `{type: "ready", v: 1}` on its port; until then it is loading, and
// with no answer in READY_MS it has failed and its frame goes. `off` takes the
// frame away. The state is in `data-tehas-state` and the event
// `tehas-plugin-view:state`; the note says it as text. Other messages are
// dropped.

export const SANDBOX = "allow-scripts";
export const READY_MS = 10000;
// A plugin's name, as the dock reads it.
const NAME = /^[a-z][a-z0-9]{0,11}$/;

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
 * @param {unknown} data
 * @returns {boolean}
 */
export function isReady(data) {
  if (data === null || typeof data !== "object") return false;
  const m = /** @type {Record<string, unknown>} */ (data);
  return Object.keys(m).length === 2 && m.type === "ready" && m.v === 1;
}

class PluginView extends HTMLElement {
  static observedAttributes = ["name", "src", "off"];
  /** @type {HTMLIFrameElement | null} */
  #frame = null;
  /** @type {MessagePort | null} */
  #port = null;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  #timer = undefined;
  /** @type {HTMLParagraphElement | null} */
  #note = null;
  // An upgrade tells the attributes before the connect; only the connect loads.
  #connected = false;

  connectedCallback() {
    this.#connected = true;
    this.#show();
  }

  disconnectedCallback() {
    this.#connected = false;
    this.#close();
  }

  /**
   * @param {string} _attr
   * @param {string | null} before
   * @param {string | null} after
   */
  attributeChangedCallback(_attr, before, after) {
    if (before !== after && this.#connected) this.#show();
  }

  #show() {
    this.#close();
    const name = this.getAttribute("name") ?? "";
    const src = address(this.getAttribute("src"), location.origin);
    if (!NAME.test(name) || !src) return this.#state("failed", "This view has no address it may load.");
    if (this.hasAttribute("off")) return this.#state("off", `${name} is off.`);
    const frame = document.createElement("iframe");
    frame.setAttribute("sandbox", SANDBOX);
    frame.setAttribute("referrerpolicy", "no-referrer");
    frame.setAttribute("title", name);
    Object.assign(frame.style, { border: "0", width: "100%", height: "100%" });
    frame.addEventListener("load", () => this.#load(frame, name));
    frame.src = src;
    this.#frame = frame;
    this.append(frame);
    this.#wait(name);
  }

  // A load of the frame, the first or one the view made: a new port, and
  // the old one closed with whatever was issued on it.
  /**
   * @param {HTMLIFrameElement} frame
   * @param {string} name
   */
  #load(frame, name) {
    if (frame !== this.#frame) return;
    this.#port?.close();
    const { port1, port2 } = new MessageChannel();
    this.#port = port1;
    // A closed port hears nothing more; the check also drops a message a
    // browser queued before the close.
    port1.onmessage = (e) => {
      if (this.#port === port1 && isReady(e.data)) {
        clearTimeout(this.#timer);
        this.#state("ready", "");
      }
    };
    frame.contentWindow?.postMessage({ type: "port", v: 1 }, "*", [port2]);
    this.#wait(name);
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

  #close() {
    clearTimeout(this.#timer);
    this.#port?.close();
    this.#port = null;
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
