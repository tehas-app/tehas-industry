// The ticket wizard's model: what each view of the dock holds, as plain
// blocks the render module draws, the sign-in's challenge, and how a read,
// a stream's frame and the file button are judged. Pure: no DOM and no
// library.

import { Kit } from "../../../crates/workshop/assets/kit.js";

export const GENERIC = "Something went wrong. Your draft is kept.";
// The line the workshop puts first in every body it files.
export const SHAPED = "Shaped with the ticket wizard.";
export const CANNOT_FILE = "You can't open issues on this project, so a ticket can't be filed from here.";
export const NOT_THIS = "No, something new";
export const NO_REFRESH = "This draft changed, and it could not be read again. It cannot be filed until it is. Close it and carry on with it again.";
export const UNREACHABLE = "The wizard cannot be reached just now. Your draft is kept.";
export const GONE = "This draft is no longer here. It was thrown away, or it went after 30 days untouched.";
// The two tables the draft's kind is read out of. They hold no members of
// their own: a kind spelled like something every object carries,
// __proto__ among them, then reads as nothing and the words fall back,
// instead of handing the page the prototype object as its text.
const KIND_WORDS = Object.assign(Object.create(null), { feature: "Something new or better", bug: "Something is broken" });
const FIRST_QUESTION = Object.assign(Object.create(null), { feature: "What would you like it to do?", bug: "What went wrong?" });
export const PLACEHOLDER = {
  start: "Type a message…",
  talk: "Or type anything, like \"actually it's a bug\"…",
  review: "Tell me what to change…",
};
const ASK_KIND = "Is this something new or better, or is something broken?";

/**
 * A block of the dock's log. `act` names what a button does and `arg` is
 * what it is given; the render module wires the names (its `acts` map).
 * @typedef {"signIn" | "start" | "openDraft" | "discard" | "askDiscardAll"
 *   | "kindChoice" | "say" | "review" | "openList" | "retype" | "change"
 *   | "closeModal" | "discardAll" | "throwAway" | "keep"} PressAct
 * @typedef {{ label: string, cls?: string | null, act: PressAct,
 *   arg?: string | number | { step: number, text: string } }} Press
 * @typedef {{ t: "bot" | "thinking" | "me" | "note" | "sub" | "cardline", text: string }
 *   | { t: "mine", text: string, act: string, arg: any }
 *   | { t: "draft", id: number, title: string, meta: string, soon: string }
 *   | { t: "row", presses: Press[], spread?: boolean, link?: { href: string, text: string } }
 *   | { t: "chips", presses: Press[], issue?: { href: string, text: string } }
 *   | { t: "ticket", title: string, kind: string, shaped: string, plugins: string, body: string }} Block
 */

/** @param {number} n */
export function drafts(n) {
  return n === 1 ? "draft" : "drafts";
}

// Fail closed: without a landing origin there is nowhere to sign in, and
// without the workshop's chat site there is no ticket page to show.
// A page runs under no scheme but http and https, so a URL of another
// scheme is refused even when the parser gives it an origin, as ftp
// does. A string is a plain origin only when it is what the browser
// itself makes of it: the URL's origin, byte for byte. A default port, a
// shorthand host like 0, an empty port or a userinfo is not one, and
// neither is anything the URL parser refuses.
/** @param {string} s */
export function isOrigin(s) {
  try {
    const u = new URL(s);
    return (u.protocol === "http:" || u.protocol === "https:") && u.origin === s;
  } catch (_) {
    return false;
  }
}

// The address of open issue `n`, or null when it is no issue number or the
// page has nowhere safe to open one.
/** @param {unknown} n @param {string} link */
export function issueHref(n, link) {
  if (!Number.isInteger(n) || /** @type {number} */ (n) < 1) return null;
  if (!/^https?:\/\/[^\/?#@\s]+\/[^?#@\s]*\{n\}$/.test(link)) return null;
  return link.replace("{n}", String(n));
}

/** The sign-in view: a way to sign in, or why there is none. @returns {Block[]} */
export function signinBlocks(landing, text) {
  if (!isOrigin(landing)) return [{ t: "bot", text: "Signing in is not set up for this wizard, so it cannot open." }];
  return [
    { t: "bot", text: text || "Sign in with GitHub to start a ticket." },
    { t: "row", presses: [{ label: "Sign in", cls: "p", act: "signIn" }] },
  ];
}

/**
 * The start: someone who cannot open issues is told so first, then the
 * drafts, or feature or bug. `now` is in Unix seconds.
 * @returns {Block[]}
 */
export function startBlocks(me, pending, now) {
  const out = [];
  const n = me.drafts.length;
  const notice = me.notice || (me.can_file ? "" : CANNOT_FILE);
  if (notice) out.push({ t: "bot", text: notice });
  if (n > 0) {
    const hi = `Hi ${me.login}. You have ${n} ${drafts(n)} here.`;
    out.push({ t: "bot", text: me.can_file ? hi + " Carry on with one, or start a new ticket." : hi });
    out.push({ t: "sub", text: "Your drafts" });
    for (const d of me.drafts) out.push(draftBlock(d, now));
    /** @type {Press[]} */
    const presses = [{ label: "Discard all", cls: "d", act: "askDiscardAll" }];
    if (me.can_file) presses.push({ label: "Start a new ticket", cls: "p", act: "kindChoice" });
    out.push({ t: "row", presses, spread: true });
  } else if (me.can_file) {
    out.push(...kindBlocks(true, me.login, pending));
  }
  // As before the kit: with no drafts, what waits shows under the
  // question and again here.
  if (pending) out.push({ t: "me", text: pending });
  return out;
}

/** @returns {Block} */
function draftBlock(d, now) {
  let soon = "";
  if (d.expiry && d.expiry.state === "soon") {
    const left = d.expiry.days_left;
    soon = `Untouched drafts go after 30 days. This one goes in ${left} ${left === 1 ? "day" : "days"}.`;
  }
  return { t: "draft", id: d.id, title: d.title || "(not named yet)", meta: `${d.kind} · ${Kit.ago(d.touched, now)}`, soon };
}

// Feature or bug, asked as the first question, greeting the person when
// it is the first thing said.
/** @returns {Block[]} */
export function kindBlocks(greet, login, pending) {
  const out = [
    { t: "bot", text: greet ? `Hi ${login}. ${ASK_KIND}` : ASK_KIND },
    {
      t: "chips",
      presses: [
        { label: "Something new or better", act: "start", arg: "feature" },
        { label: "Something is broken", act: "start", arg: "bug" },
      ],
    },
  ];
  if (pending) out.push({ t: "me", text: pending });
  return /** @type {Block[]} */ (out);
}

/**
 * An open question: its title, its words, its answers and a line under
 * them.
 * @typedef {{ title: string, text: string, presses: Press[], foot?: string }} Ask
 */

/** Whether to discard all `n` drafts. The count goes with the press. @returns {Ask} */
export function discardAllAsk(n) {
  return {
    title: `Discard all ${n} ${drafts(n)}?`,
    text: "They were never filed, so nothing changes on GitHub. This can't be undone.",
    presses: [
      { label: "Keep them", act: "closeModal" },
      { label: `Discard all ${n}`, cls: "d", act: "discardAll", arg: n },
    ],
  };
}

/** Close, with no ticket open. @type {Ask} */
export const NO_TICKET = {
  title: "No ticket is open",
  text: "Nothing has been filed. Nothing goes to GitHub.",
  presses: [{ label: "Stay", cls: "p", act: "closeModal" }],
  foot: "The dock's own close hides the wizard.",
};

/** Close, with draft `id` open: throw it away, keep it, or stay. @returns {Ask} */
export function leaveAsk(id) {
  return {
    title: "Leave this ticket?",
    text: "Nothing has been filed. Nothing goes to GitHub.",
    presses: [
      { label: "Throw it away", cls: "d", act: "throwAway", arg: id },
      { label: "Keep it for later", act: "keep", arg: id },
      { label: "Stay", cls: "p", act: "closeModal" },
    ],
    foot: "Kept drafts show under \"Your drafts\" next time you open New ticket.",
  };
}

/** The lines that stand, in their order. */
export function standing(lines) {
  return lines.filter((l) => !l.superseded).sort((a, b) => a.seq - b.seq);
}

/** `lines` with `line` in its place by its number. */
export function upsert(lines, line) {
  const out = lines.filter((l) => l.seq !== line.seq);
  out.push(line);
  return out.sort((a, b) => a.seq - b.seq);
}

// What the wizard found, as chips, and always a way to say it is something
// else. An open issue the wizard found comes first, as a link.
function choiceBlock(choices, issue, link) {
  const list = Array.isArray(choices) ? choices : [];
  /** @type {Press[]} */
  const presses = list.filter((c) => typeof c === "string" && c).map((c) => ({ label: c, act: "say", arg: c }));
  if (!list.some((c) => typeof c === "string" && c.toLowerCase() === NOT_THIS.toLowerCase())) {
    presses.push({ label: NOT_THIS, act: "say", arg: NOT_THIS });
  }
  const href = issueHref(issue, link);
  /** @type {Block} */
  const block = { t: "chips", presses };
  if (href) block.issue = { href, text: `Go to issue #${issue} instead` };
  return block;
}

function offers(l, link) {
  return (Array.isArray(l.choices) && l.choices.length > 0) || issueHref(l.issue, link) !== null;
}

/**
 * The talk of the open draft: the kind as the first answer, then each line
 * that stands. The chips the wizard offered show under its latest answer
 * only. A card walked back takes the ticket text with it.
 * @returns {Block[]}
 */
export function talkBlocks(draft, lines, waiting, link) {
  const other = draft.kind === "bug" ? "Actually it's something new or better" : "Actually it's a bug";
  /** @type {Block[]} */
  const out = [
    { t: "mine", text: KIND_WORDS[draft.kind] || draft.kind, act: "retype", arg: other },
    { t: "bot", text: FIRST_QUESTION[draft.kind] || FIRST_QUESTION.feature },
  ];
  const live = standing(lines);
  const cards = live.filter((l) => l.who === "card");
  const lastCard = cards[cards.length - 1];
  const talk = live.filter((l) => l.who !== "card");
  const latest = talk[talk.length - 1];
  for (const l of live) {
    if (l.who === "person") out.push({ t: "mine", text: l.text, act: "change", arg: { step: l.step, text: l.text } });
    else if (l.who === "wizard") out.push({ t: "bot", text: l.text });
    else if (l.who === "note") out.push({ t: "note", text: l.text });
    else if (l.who === "card" && l === lastCard && draft.title) out.push({ t: "cardline", text: l.text });
    // A line of a kind this page does not know is shown by its text, its
    // other fields (a later plugin's `blocks`) unread.
    else if (l.who !== "card" && typeof l.text === "string" && l.text) out.push({ t: "note", text: l.text });
    if (l === latest && l.who === "wizard" && !waiting && offers(l, link)) out.push(choiceBlock(l.choices, l.issue, link));
  }
  if (waiting) out.push({ t: "thinking", text: "Thinking…" });
  else if (draft.title) out.push({ t: "chips", presses: [{ label: "Review ticket", act: "review" }] });
  return out;
}

/**
 * The line that names the plugins whose skills shaped the ticket, or "".
 * @param {string[] | undefined} labels
 */
export function shapedWith(labels) {
  return labels && labels.length ? `Shaped with ${labels.join(", ")}` : "";
}

/**
 * The review: exactly what would be filed, and what was said since the
 * review opened, the answer to a change.
 * @returns {Block[]}
 */
export function reviewBlocks(draft, lines, from, audience, waiting) {
  const lead = ["This is exactly what would be filed.", audience || "", "Change anything by telling me."];
  const kind = draft.kind === "bug" ? "Bug" : "Feature";
  /** @type {Block[]} */
  const out = [
    { t: "bot", text: lead.filter(Boolean).join(" ") },
    { t: "ticket", title: draft.title || "(not named yet)", kind: draft.part ? `${kind} · ${draft.part}` : kind, shaped: SHAPED, plugins: shapedWith(draft.shaped_with), body: draft.body || "" },
  ];
  const since = standing(lines).filter((l) => l.seq > from && (l.who === "wizard" || l.who === "note"));
  const answer = since[since.length - 1];
  if (answer) out.push({ t: answer.who === "note" ? "note" : "bot", text: answer.text });
  if (waiting) out.push({ t: "thinking", text: "Changing the ticket…" });
  return out;
}

// Filed, with no ticket page to frame: where the ticket is.
/** @returns {Block[]} */
export function filedBlocks(f) {
  /** @type {Block} */
  const row = { t: "row", presses: [{ label: "Start a new ticket", cls: "p", act: "openList" }] };
  if (f.url && /^https:\/\//.test(f.url)) row.link = { href: f.url, text: `Open #${f.number} on GitHub` };
  return [{ t: "bot", text: `Filed as #${f.number}. Nothing is being worked on yet.` }, row];
}

// What each view puts in the dock's head.
/** @returns {{ title: string, pill: string }} */
export function headOf(view, filed) {
  if (view === "talk") return { title: "New ticket", pill: "Draft saved" };
  if (view === "review") return { title: "New ticket", pill: "Not filed yet" };
  if (view === "filed") return { title: (filed && filed.title) || "New ticket", pill: "" };
  return { title: "New ticket", pill: "" };
}

/** Whether the file button may be pressed: the one test for it. */
export function canFile(s, filing) {
  return s.view === "review" && !!s.draft && !!s.draft.title && !s.waiting && !filing && !s.behind;
}

/**
 * A draft as a read gave it: the lines by number, the last one, and whether
 * the wizard is answering the person's last line. Another draft's stream
 * position means nothing for this one.
 */
export function loaded(prev, last, body) {
  const draft = body.draft;
  const lines = [...(body.lines || [])].sort((a, b) => a.seq - b.seq);
  const top = lines.reduce((m, l) => Math.max(m, l.seq), 0);
  const from = !prev || prev.id !== draft.id ? 0 : last;
  const talk = standing(lines).filter((l) => l.who !== "card");
  const lastLine = talk[talk.length - 1];
  const filed = draft.filed_number ? { number: draft.filed_number, url: draft.filed_url, title: draft.title, fresh: false } : null;
  return { draft, lines, last: Math.max(from, top), waiting: !!body.busy && !!lastLine && lastLine.who === "person", filed };
}

/**
 * What one frame of a draft's stream means: the draft is gone, the session
 * ended, a failure to say, a line, or a new version. Anything else is
 * nothing.
 * @returns {{ is: "gone" } | { is: "signout", text: string } | { is: "error", text: string }
 *   | { is: "line", line: any } | { is: "version", version: number } | null}
 */
export function frameOf(f) {
  if (!f || typeof f !== "object") return null;
  if (f.gone) return { is: "gone" };
  if (typeof f.error === "string") return f.sign_in ? { is: "signout", text: f.error } : { is: "error", text: f.error };
  if (typeof f.seq === "number") return { is: "line", line: f };
  if (typeof f.version === "number") return { is: "version", version: f.version };
  return null;
}

/** The service's own words for a refusal, its title (#2093), else the generic ones. */
export function errorOf(body) {
  return body && typeof body.title === "string" && body.title ? body.title : GENERIC;
}

// ---- signing in ----

/** @param {Uint8Array} bytes */
export function b64url(bytes) {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

// SHA-256, because crypto.subtle is missing on a page served over plain
// HTTP, and the challenge must be made before the pop-up opens.
const K = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

/** @param {Uint8Array} data */
export function sha256(data) {
  const len = data.length;
  const blocks = Math.ceil((len + 9) / 64);
  const m = new Uint8Array(blocks * 64);
  m.set(data);
  m[len] = 0x80;
  const bits = len * 8;
  const dv = new DataView(m.buffer);
  dv.setUint32(m.length - 8, Math.floor(bits / 0x100000000));
  dv.setUint32(m.length - 4, bits >>> 0);
  const h = new Uint32Array([
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
  ]);
  const w = new Uint32Array(64);
  const rot = (x, n) => (x >>> n) | (x << (32 - n));
  for (let i = 0; i < blocks; i++) {
    for (let t = 0; t < 16; t++) w[t] = dv.getUint32(i * 64 + t * 4);
    for (let t = 16; t < 64; t++) {
      const s0 = rot(w[t - 15], 7) ^ rot(w[t - 15], 18) ^ (w[t - 15] >>> 3);
      const s1 = rot(w[t - 2], 17) ^ rot(w[t - 2], 19) ^ (w[t - 2] >>> 10);
      w[t] = (w[t - 16] + s0 + w[t - 7] + s1) >>> 0;
    }
    let [a, b, c, d, e, f, g, k] = h;
    for (let t = 0; t < 64; t++) {
      const t1 = (k + (rot(e, 6) ^ rot(e, 11) ^ rot(e, 25)) + ((e & f) ^ (~e & g)) + K[t] + w[t]) >>> 0;
      const t2 = ((rot(a, 2) ^ rot(a, 13) ^ rot(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0;
      k = g;
      g = f;
      f = e;
      e = (d + t1) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (t1 + t2) >>> 0;
    }
    h[0] += a; h[1] += b; h[2] += c; h[3] += d;
    h[4] += e; h[5] += f; h[6] += g; h[7] += k;
  }
  const out = new Uint8Array(32);
  const ov = new DataView(out.buffer);
  for (let i = 0; i < 8; i++) ov.setUint32(i * 4, h[i]);
  return out;
}

/** The S256 challenge of `verifier`. @param {string} verifier */
export function challengeOf(verifier) {
  return b64url(sha256(new TextEncoder().encode(verifier)));
}

/** Where the sign-in pop-up opens. */
export function signinUrl(landing, origin, challenge) {
  return landing + "/auth/frame?origin=" + encodeURIComponent(origin) + "&challenge=" + challenge;
}

/** The address of ticket `n`'s page in the frame form: never the session. */
export function ticketUrl(tickets, factory, n) {
  return tickets + "/" + encodeURIComponent(factory) + "/ticket/" + n + "?frame=1";
}
