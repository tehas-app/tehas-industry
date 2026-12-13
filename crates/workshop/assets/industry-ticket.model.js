// The ticket page's model: how its times and file sizes read, and which
// chosen files a message may carry. Pure: no DOM and no library.

// The parts the server renders, each sent as an event of its name.
export const PARTS = ["head", "progress", "chat", "logbook"];

export const SEND = "Send";
export const WITHDRAW = "Withdraw";

// What the page says when the workshop refuses its stream: the server's
// own words, the title of the answer's problem (#2093; the kit's
// StreamError carries it as `data`), else its status.
/** @param {number} status @param {unknown} [data] */
export function refusal(status, data) {
  const said = data && typeof data === "object" ? /** @type {{ title?: unknown }} */ (data).title : undefined;
  if (typeof said === "string") return said;
  return "The server answered " + status + ".";
}

// A file's size in plain units, as the server writes it on a chip.
/** @param {number} bytes */
export function size(bytes) {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 * 1024) return Math.ceil(bytes / 1024) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
}

// A moment: the time today, the day too before today, against `nowMs`.
export function when(at, nowMs) {
  if (typeof at !== "number") return "";
  const d = new Date(at * 1000);
  const time = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  if (d.toDateString() === new Date(nowMs).toDateString()) return time;
  return d.toLocaleDateString([], { day: "numeric", month: "short" }) + " " + time;
}

// A length of time, in words: 18 min, 2 h 26 min, 3 d 4 h.
export function took(seconds) {
  const m = Math.floor(Math.max(0, seconds) / 60);
  if (m < 1) return "under a minute";
  if (m < 60) return m + " min";
  const h = Math.floor(m / 60);
  if (h < 24) return h + " h" + (m % 60 ? " " + (m % 60) + " min" : "");
  const d = Math.floor(h / 24);
  return d + " d" + (h % 24 ? " " + (h % 24) + " h" : "");
}

/**
 * Files chosen, dropped or pasted, each checked as the server will check
 * it, so a refusal comes before the upload. `held` are the files already
 * chosen; `rules` is what the file input says it takes.
 * @template {{ name: string, size: number }} F
 * @param {F[]} held
 * @param {F[]} chosen
 * @param {{ accept: string[], max: number, count: number, total: number }} rules
 * @returns {{ taken: F[], said: string }}
 */
export function takeFiles(held, chosen, rules) {
  const taken = [...held];
  const refused = [];
  for (const f of chosen) {
    const dot = f.name.lastIndexOf(".");
    const ext = dot >= 0 ? f.name.slice(dot).toLowerCase() : "";
    const sum = taken.reduce((n, g) => n + g.size, 0) + f.size;
    if (!rules.accept.includes(ext)) refused.push(f.name + ": this kind of file is not taken.");
    else if (f.size > rules.max) refused.push(f.name + ": a file is at most " + size(rules.max) + ".");
    else if (taken.length >= rules.count) refused.push("At most " + rules.count + " files on one message.");
    else if (sum > rules.total) refused.push("The files of one message are at most " + size(rules.total) + ".");
    else taken.push(f);
  }
  return { taken, said: refused.join(" ") };
}

// Whether the box under the status is hidden, kept in the browser across
// tickets and reloads. It starts hidden: only a person who showed it sees
// it, and storage that cannot be read hides it.
export const HIDE_KEY = "tehas.ticket.status-hidden";

// The wizard's origin a framed page takes its session from: a plain
// http or https origin, nothing more. Fail closed: a page runs under no
// scheme but http and https, so a URL of another scheme is refused even
// when the parser gives it an origin, as ftp does. A string is a plain
// origin only when it is what the browser itself makes of it: the URL's
// origin, byte for byte. A default port, a shorthand host like 0, an
// empty port or a userinfo is not one, and neither is anything the URL
// parser refuses.
export function isOrigin(parent) {
  try {
    const u = new URL(parent);
    return (u.protocol === "http:" || u.protocol === "https:") && u.origin === parent;
  } catch (_) {
    return false;
  }
}
