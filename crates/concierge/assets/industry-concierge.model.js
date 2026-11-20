// The concierge page's model: the words it says, which links it may make,
// what a card offers, and what each answer of the service means for the
// page. Pure: no DOM and no library. What it shows comes from a model, an
// issue or a stranger, so every text is drawn as text, and the one link it
// makes it builds itself.

export const WARNING = "Filing this makes it public on GitHub, under the concierge's name. Anyone can read it.";
export const PASTE = "This text is too long for the link. Copy it, then paste it on GitHub.";
export const ENDED = "This chat has ended. Start a new one to continue.";
export const NOT_KEPT = "This browser will not keep this chat. It lasts until you close this page.";
export const LOST = "The connection was lost. Trying again.";
export const LOST_LONG = "The connection is still lost. This page keeps trying, and you can send again when it is back.";
export const BACK = "The concierge is available again.";
export const NOT_SENT = "The connection was lost. Your message was not sent.";
export const NOT_FILED = "This could not be filed. You can still open it on GitHub.";
export const WIZARD_TITLE = "Shape your request in the ticket wizard. It asks you to sign in with GitHub.";

export const LINES_MAX = 100;
export const RETRIES = 12;
export const RETRY_MS = 5000;
// After those, an hour of slower tries. A restart that takes a while must not
// need a reload, and a page left open must stop some day.
export const SLOW_RETRIES = 120;
export const SLOW_MS = 30000;
// A closed page looks again for an hour. A restart closes every factory for
// its first round, and a read tells at once.
export const LOOKS = 240;
export const LOOK_MS = 15000;
export const PAUSE_MS = 2000;

const REPO = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
// The wizard's own pages for one factory, as concierge create writes them.
const WIZARD = /^https?:\/\/[a-z0-9.-]+(:\d{1,5})?\/f\/[a-z0-9-]+$/;

/** Whether `repo` is one a link to an issue may name. @param {string} repo */
export const isRepo = (repo) => REPO.test(repo);

/** Where issue `n` of `repo` is. */
export const issueUrl = (repo, n) => "https://github.com/" + repo + "/issues/" + n;

/**
 * What a line is drawn as: the visitor's bubble, the concierge's, a draft's
 * card, the card that opens the ticket wizard, or a note for any other kind.
 * @returns {"me" | "bot" | "draft" | "wizard" | "note"}
 */
export function shapeOf(line) {
  switch (line.kind) {
    case "visitor":
      return "me";
    case "concierge":
      return "bot";
    case "draft":
      return "draft";
    case "wizard":
      return "wizard";
    default:
      return "note";
  }
}

/**
 * A draft's card: its text, the GitHub form when it is this project's, a
 * word to paste when the body did not fit in the link, and whether the
 * concierge may file it itself.
 */
export function cardOf(line, repo) {
  const link = String(line.link);
  const ours = isRepo(repo) && link.startsWith("https://github.com/" + repo + "/issues/new?");
  return {
    id: String(line.id),
    title: String(line.title),
    body: String(line.body),
    form: ours ? link : null,
    paste: ours && !link.includes("&body="),
    file: line.file === true,
  };
}

/** The wizard card's link: the service's, from the config, and no other shape. */
export function wizardLink(line) {
  const link = String(line.link || "");
  return WIZARD.test(link) ? link : null;
}

/** What a copy of a card gives: its title, a blank line and its body. */
export const copyText = (card) => card.title + "\n\n" + card.body;

/**
 * What a read of the lines means. `r` is the answer, `{ status, v }`, or
 * null when none came; `tries` the failed reads in a row before it.
 * @returns {{ is: "lines", lines: any[], thinking: boolean, readOnly: boolean, more: boolean, pause: boolean }
 *   | { is: "refused", v: any } | { is: "ended" }
 *   | { is: "lost", tries: number, say: string | null, free: boolean, again: number | null }}
 */
export function afterRead(r, tries) {
  if (r && r.status === 200) {
    const lines = r.v.lines || [];
    const thinking = r.v.thinking === true;
    // Another tab may hold this chat's one wait, or the bounds on waits may
    // be met. The server then answers at once, so reading straight away
    // would spin.
    return {
      is: "lines",
      lines,
      thinking,
      readOnly: r.v.state === "read-only",
      more: thinking || lines.length >= LINES_MAX,
      pause: lines.length === 0,
    };
  }
  if (r && r.status === 403 && r.v.refused) return { is: "refused", v: r.v };
  if (r && (r.status === 401 || r.status === 404)) return { is: "ended" };
  const n = tries + 1;
  return {
    is: "lost",
    tries: n,
    say: n <= RETRIES ? LOST : n === RETRIES + 1 ? LOST_LONG : null,
    // Whether a turn runs cannot be known from here, and the box must not
    // stay shut on a guess.
    free: n === RETRIES + 1,
    again: n <= RETRIES ? RETRY_MS : n <= RETRIES + SLOW_RETRIES ? SLOW_MS : null,
  };
}

/** Whether a closed page stays closed: a read tells with or without a secret. */
export function stillClosed(r) {
  return !r || r.status >= 500 || (r.status === 403 && r.v.refused === "closed");
}

/** The number of the issue a filing made, or null. */
export function filedNumber(r) {
  const made = r && r.status === 201 && /\/issues\/([1-9]\d*)$/.exec(String(r.v.url));
  return made ? made[1] : null;
}

/** An answer's body as JSON, an empty object when it is not one. */
export function bodyOf(text) {
  try {
    const v = JSON.parse(text);
    return v && typeof v === "object" ? v : {};
  } catch {
    return {};
  }
}

/**
 * The text an entry of the log shows, for a note that would say it again:
 * a note's, or a line drawn as a bubble or a note. A card is never one.
 */
export function shownText(entry) {
  if ("note" in entry) return entry.note;
  return ["me", "bot", "note"].includes(shapeOf(entry.line)) ? String(entry.line.text) : null;
}
