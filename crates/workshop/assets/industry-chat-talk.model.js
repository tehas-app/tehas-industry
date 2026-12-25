// The conversation's model: what a line of the stream draws as, what a
// report says waits, who is at the controls, and the links to a line. Pure:
// no DOM and no library, so Node checks it as it is.

export const WARNING =
  "Someone else is using this chat. If you take control, you'll both be acting on the same factory, which can be confusing.";
export const GITHUB = /^https:\/\/github\.com\/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+\/(issues|pull)\/[0-9]+$/;
// Lines kept on screen: a long-running chat must not grow the page for ever.
// The server sends a new page no more than this (TAIL_MAX in web.rs).
export const SHOWN_MAX = 10000;
// Lines shown before a linked line, so it is read in its place.
export const CONTEXT = 20;
// A note that says millwright will not answer what it was given
// (session.rs). A restart is not one: the message goes to the next pi.
const NO_ANSWER = /^Millwright (could not|stopped(?! unexpectedly and was restarted))/;
// What a report says waits, and the marker between a row's question and its
// choices. The skill's report rule (system.md) teaches this shape, and the
// chat reads it back out of the lines it already holds: WAITS_HEAD and
// CHOICES in the Rust ask.rs, which is the same reading, not a second one.
export const WAITS_HEAD = "What waits:";
export const CHOICES = "choices:";
// A question or a choice the page will draw, which is what reads() says in
// ask.rs: no markup a reader could mistake for the page, and short enough
// to read off a button.
const MARKUP = /[<>"'`\\]/;
const TEXT_MAX = 160;

// The tab and the line a link names: `#<factory>` or `#<factory>/<seq>`.
export function target(hash) {
  let text = String(hash || "").replace(/^#/, "");
  try {
    text = decodeURIComponent(text);
  } catch (_) {
    return { name: "", seq: null };
  }
  const m = /^(.*?)(?:\/([0-9]{1,15}))?$/.exec(text);
  return { name: m[1], seq: m[2] ? Number(m[2]) : null };
}

export function hashOf(name, seq) {
  return "#" + encodeURIComponent(name) + "/" + seq;
}

// When a line was said: the time today, the day too before today.
export function stampText(at, nowMs) {
  const d = new Date(at * 1000);
  if (isNaN(d.getTime())) return "";
  const today = d.toDateString() === new Date(nowMs).toDateString();
  return today
    ? d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })
    : d.toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

// --- what a report says waits -------------------------------------------
//
// The millwright records what waits in its own memory, and its report says
// the same thing in the lines the chat already holds. The page reads those
// lines and draws a row per wait with a button per choice, so answering is
// a press and not a message typed out. This reads strictly, as ask.rs does:
// a row is a claim that something waits, so text that only looks the part
// is no row, and what is left is drawn as text and never as markup.

// What reads, which is what ask.rs says reads: not empty once trimmed, no
// longer than a button holds, and no markup a reader could mistake for the
// page. The same rule for a question and for a choice, so a row is a row on
// both sides and not one here and another there.
function readsText(text) {
  const t = String(text || "").trim();
  return t.length > 0 && t.length <= TEXT_MAX && !MARKUP.test(t);
}

// The choices of an ask, separated by " | ", as ask.rs's options() reads
// them. A spaced pipe is the separator, so "a | b" splits and `a|b` is one
// character of a choice. A list past what a button answers, a part that
// reads as nothing or one carrying markup is the ask recorded wrongly, so
// it gets no choices at all rather than a list with a hole in it.
function choiceList(text) {
  const raw = String(text || "");
  if (!raw.trim()) return [];
  const parts = raw.split(" | ").map((s) => s.trim());
  return parts.length <= 4 && parts.every(readsText) ? parts : [];
}

// One waits-line: "- #1260 <url> <question> choices: <choices>". The issue
// and its page come first, so a row always names what it waits on. `null`
// when the line is not one the skill teaches.
export function parseWaits(line) {
  const trimmed = String(line || "").trim();
  if (trimmed[0] !== "-" && trimmed[0] !== "*") return null;
  const body = trimmed.slice(1).trimStart();
  const sp = body.indexOf(" ");
  if (sp < 0) return null;
  const number = body.slice(0, sp);
  if (!/^#[0-9]+$/.test(number) || Number(number.slice(1)) < 1) return null;
  const issue = Number(number.slice(1));
  const rest = body.slice(sp + 1).trim();
  const space = rest.indexOf(" ");
  const url = space < 0 ? rest : rest.slice(0, space);
  const tail = space < 0 ? "" : rest.slice(space + 1).trim();
  // The row's own page, checked before it is kept: GITHUB is the plain
  // page of an issue or a pull request and nothing else.
  if (!GITHUB.test(url)) return null;
  if (!url.endsWith("/" + issue)) return null;
  const marker = tail.indexOf(CHOICES);
  if (marker < 0) return null;
  const question = tail.slice(0, marker).trim();
  const options = choiceList(tail.slice(marker + CHOICES.length));
  // The question must read; the choices may not, which costs the buttons
  // and not the row. That something waits is what must never be hidden.
  if (!readsText(question)) return null;
  const href = url.match(/^https:\/\/github\.com\/(.*)$/)[1];
  return { issue, question, options, link: href };
}

// The waits of a report, in the order they are written. A wait named twice
// is one wait, so the first line of an issue is the one kept.
export function waitsOf(text) {
  const seen = new Set();
  const rows = [];
  for (const line of String(text || "").split("\n")) {
    const at = line.indexOf(WAITS_HEAD);
    if (at >= 0) {
      const row = parseWaits(line.slice(at + WAITS_HEAD.length));
      if (row && !seen.has(row.issue) && rows.length < 50) {
        seen.add(row.issue);
        rows.push(row);
      }
      continue;
    }
    const row = parseWaits(line);
    if (row && !seen.has(row.issue) && rows.length < 50) {
      seen.add(row.issue);
      rows.push(row);
    }
  }
  return rows;
}

// What a button sends: the question it settles and the choice, as one
// message from the administrator. The millwright answers its own ask when
// it reads this back, which is what keeps a row honest: a wait that comes
// back every hour was never settled.
export function answerText(issue, choice) {
  return "For #" + issue + ": " + choice.trim();
}

// --- lines ----------------------------------------------------------------

// A working line is stored when the turn ends, so it says what was
// done, not what is being done.
export function workedText(text) {
  const m = /^Reading (#[0-9]+)$/.exec(text);
  return m ? "Millwright read " + m[1] : "Millwright worked";
}

/**
 * What line `seq` of the stream draws as, or null for a kind the page does
 * not show. What millwright, the administrator or a sender wrote is
 * Markdown, and the server sends it rendered as `html` (line.rs); the page
 * puts that in place and never renders the text itself. `adapter` is the
 * name a link to a ticket's own page says.
 * @returns {null | { key: string, seq: number, id: string, cls: string, who: string | null, html: string | null, text: string | null, links: { href: string, text: string }[], stamp: { href: string, text: string } | null }}
 */
export function lineView(seq, line, html, current, nowMs, adapter) {
  const text = String(line.text || "");
  const row = (cls, who, md) => ({
    key: "l" + seq,
    seq,
    id: "l" + seq,
    cls,
    who,
    html: md ? (typeof html === "string" ? html : "") : null,
    text: md ? null : text,
    links: [],
    stamp: md ? { href: hashOf(current, seq), text: stampText(Number(line.at), nowMs) || "link" } : null,
  });
  switch (line.kind) {
    case "millwright":
      return row("msg mw", "Millwright", true);
    case "question": {
      const r = row("msg mw ask", "Millwright · needs you", true);
      r.links = (line.links || [])
        .filter((u) => typeof u === "string" && GITHUB.test(u))
        .map((u) => ({ href: u, text: "Open #" + u.split("/").pop() + " on " + adapter + " ↗" }));
      return r;
    }
    case "admin":
      return row("msg me", null, true);
    // A program with a key: on the other side from the administrator, and
    // named, so it is never read as theirs.
    case "sender":
      return row("msg sender", String(line.from || "A sender") + " · a program, not the administrator", true);
    case "factory":
    case "folded":
    case "note":
      return row("note " + line.kind, null, false);
    case "working": {
      const r = row("note worked", null, false);
      r.text = workedText(text);
      return r;
    }
    default:
      return null;
  }
}

/** A note the page says itself, the `n`th: not a line of the stream. */
export function localNote(n, text) {
  return { key: "n" + n, seq: 0, id: null, cls: "note local", who: null, html: null, text, links: [], stamp: null };
}

/** Whether millwright is thinking after a line of `kind`, from `was`. */
export function thinkingAfter(line, was) {
  if (line.kind === "admin") return true;
  if (["millwright", "question", "working"].includes(line.kind)) return false;
  if (line.kind === "note" && NO_ANSWER.test(String(line.text || ""))) return false;
  return was;
}

/** The waits a line says, when it is a report. */
export function lineWaits(line) {
  return line.kind === "millwright" || line.kind === "question" ? waitsOf(String(line.text || "")) : [];
}

// --- who is at the controls ---------------------------------------------

export function isReader(presence) {
  return presence.holder !== null && presence.holder !== undefined && presence.holder !== presence.you;
}

/** What the conversation's head and box say about who is at the controls. */
export function presenceView(presence, current) {
  const reader = isReader(presence);
  const n = presence.here || 0;
  const here = n === 1 ? "1 person here" : n + " people here";
  let who;
  if (!presence.holder) who = "no one has control";
  else if (presence.holder === presence.you) who = "you have control";
  else who = presence.holder + " has control";
  const placeholder = reader
    ? "Reading only: " + presence.holder + " has control"
    : current
      ? "Message millwright about " + current
      : "";
  return { reader, text: here + " · " + who, placeholder };
}

/** What the page says while the tab's stream is off. */
export function offText(off) {
  if (!off) return "";
  if (off.status === 401) return "Sign in again to go on.";
  if (off.status === 403 && off.title) return off.title;
  return "The chat is not live now. This page tries again by itself.";
}

// A refusal's sentence, its problem's title (#2093), else `fallback`.
export function reasonOf(answer, fallback) {
  return typeof answer.title === "string" && answer.title ? answer.title : fallback;
}
