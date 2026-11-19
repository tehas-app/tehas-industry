// The ticket page's requests, each sent as the page has always sent it. In
// the ticket wizard's frame the page holds no cookie sign-in: it sends the
// frame's session as a header and no credentials. Every way the page names
// who it is lives here, in these few functions, and nowhere else.

// What a refused call throws once the frame's session ended: the page
// says so already, and nothing draws over it.
export const SIGNED_OUT = new Error("Signed out. Sign in again in the wizard.");

// A press, posted to `url`; the answer is the page's view, with its parts.
// `ended` is called when the frame's session is refused.
export async function call(deps, url, frame, session, body, ended) {
  const headers = { "content-type": "application/json" };
  const init = { method: "POST", headers, body: JSON.stringify(body) };
  if (frame) {
    if (!session) throw SIGNED_OUT;
    headers["X-Industry-Session"] = session;
    init.credentials = "omit";
    init.cache = "no-store";
  }
  const r = await deps.fetch(url, init);
  let v = null;
  try {
    v = await r.json();
  } catch (_) {
    v = null;
  }
  if (frame && r.status === 401) {
    ended();
    throw SIGNED_OUT;
  }
  if (!r.ok) throw new Error((v && v.error) || "The server answered " + r.status + ".");
  return v;
}

// The ticket's stream at `url`, read with `fetch`, since EventSource sends
// no header.
export function events(deps, url, frame, session, signal) {
  const init = { cache: "no-store", signal };
  if (frame) {
    init.headers = { "X-Industry-Session": session };
    init.credentials = "omit";
  }
  return deps.fetch(url, init);
}

// What a refused answer says, from its JSON or its status.
export async function why(r) {
  try {
    const v = await r.json();
    if (v && typeof v.error === "string") return v.error;
  } catch (_) {
    // Not JSON: the status says it.
  }
  return "The server answered " + r.status + ".";
}
