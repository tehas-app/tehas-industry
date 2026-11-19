// The chat's requests to the workshop, each sent as the chat page has always
// sent it: the viewer id in X-Viewer, a move or a message as JSON. Every way
// the page names who it is lives here, in these few functions, and nowhere
// else. No library: the islands call these from their actions, and the page
// controller opens the stream.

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

// A request that never reached the server answers status 0, so every
// caller gets its button back and says why.
/** @returns {Promise<{ status: number, answer: any }>} */
export async function post(env, me, current, path, body) {
  let r;
  try {
    r = await env.fetch(api(current, path), {
      method: "POST",
      headers: { "Content-Type": "application/json", "X-Viewer": me },
      body: body === undefined ? "" : JSON.stringify(body),
    });
  } catch (_) {
    return { status: 0, answer: { error: "The workshop could not be reached." } };
  }
  let answer = null;
  try {
    answer = await r.json();
  } catch (_) {
    answer = null;
  }
  return { status: r.status, answer: answer || {} };
}

/** The factories that have a chat. Throws when they cannot be read. */
export async function readFactories(env, me) {
  const r = await env.fetch("/api/factories", { headers: { "X-Viewer": me } });
  if (r.status !== 200) throw new Error("the factories could not be read");
  const list = await r.json();
  return Array.isArray(list) ? list : [];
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

/** The event stream of `current`, from `from` (`&tail=…` or `&after=…`). */
export function openEvents(env, me, current, from) {
  return new env.EventSource(api(current, "events") + "?viewer=" + encodeURIComponent(me) + from);
}
