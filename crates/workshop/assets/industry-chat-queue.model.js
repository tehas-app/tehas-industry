// The queue's model: the rows of each list, their pills and links, what
// runs now, what goes next, and the one move a drop makes. Pure: no DOM and
// no library, so Node checks it as it is.

// Why tehas holds an issue on no blocker it names, as the queue says it
// (queue::held_back): by `Unnamed` reason, and for the Unreadable state.
// A Rust test holds the two to the same words.
const HELD = {
  NoMarker: "tehas holds it, and no comment names its blockers; the dispatcher counts a `<!-- tehas:blocked by=N -->` marker from an allowed account only",
  Edited: "its blocker marker was edited by another account, so the dispatcher does not count it",
  Unreadable: "its blocker marker does not read; check the numbers after `tehas:blocked by=` and the ` -->` that closes it",
  InBody: "tehas holds it, but its blocker marker is in the body; tehas reads markers in comments only",
  Linked: "tehas holds it on a blocked-by link the queue cannot name: one to an issue in another repository, or one it could not read",
};

// Where an issue's state is shown: the words and the pill's colour.
export function stateOf(state) {
  if (state === "Running") return { text: "running", kind: "run" };
  if (state === "Planning") return { text: "blueprint", kind: "run" };
  if (state === "CanStart") return { text: "can start", kind: "go" };
  if (state === "NeedsApproval") return { text: "needs approval", kind: "ask" };
  if (state === "Held") return { text: "held", kind: "quiet" };
  if (state === "InReview") return { text: "in review", kind: "quiet" };
  if (state === "Unreadable") return { text: "waits, marker does not read", kind: "wait", hint: HELD.Unreadable };
  if (state && state.Stuck) return stuckPill(state.Stuck);
  // A plugin's phase of the ticket flow, shown by its label's name. An
  // empty name says nothing, so it is one of the states this page does
  // not know rather than a pill with no word on it.
  if (state && typeof state.Phase === "string" && state.Phase) return { text: state.Phase, kind: "run" };
  if (state && state.Unnamed) {
    // A reason the table does not name gets no hint, and a name every
    // plain object answers to gets none either: the hint is words from
    // the table or nothing.
    const why = Object.hasOwn(HELD, state.Unnamed) ? HELD[state.Unnamed] : undefined;
    return { text: "held, no blocker named", kind: "wait", hint: why };
  }
  if (state && Array.isArray(state.Waits)) {
    const on = state.Waits.map((n) => "#" + n).join(", ");
    return { text: on ? "waits on " + on : "waits", kind: "wait" };
  }
  // A state this page does not know is shown by its name, never hidden.
  if (typeof state === "string" && state) return { text: state, kind: "quiet" };
  if (state && typeof state === "object") {
    // Shown by the first key that says something; a state whose only
    // name is the empty string is one this page does not know.
    const name = Object.keys(state).find((k) => k.length > 0);
    if (name) return { text: name, kind: "quiet" };
  }
  return { text: "unknown", kind: "quiet" };
}

// A pull request whose cycle stopped. The pill links to it, not its issue.
function stuckPill(pull) {
  return { text: "stuck, PR #" + pull, kind: "ask", link: pull, hint: "The cycle stopped and this pull request needs someone" };
}

// Work going on now: a cycle, or a planning turn.
export function working(state) {
  return state === "Running" || state === "Planning";
}

// An epic's state, from its parts.
export function epicState(epic) {
  const parts = epic.parts || [];
  const running = parts.find((p) => p.state === "Running");
  if (running) return { text: "running #" + running.issue, kind: "run" };
  const planning = parts.find((p) => p.state === "Planning");
  if (planning) return { text: "blueprint #" + planning.issue, kind: "run" };
  const stuck = parts.find((p) => p.state && p.state.Stuck);
  if (stuck) return stuckPill(stuck.state.Stuck);
  const phase = parts.find((p) => p.state && typeof p.state.Phase === "string" && p.state.Phase);
  if (phase) return { text: phase.state.Phase + " #" + phase.issue, kind: "run" };
  // A part whose Phase is the empty string is a state this page does not
  // know, as stateOf says: it reads by its key name, never as a run pill
  // with no word on it.
  const nameless = parts.find((p) => p.state && p.state.Phase === "");
  if (nameless) return { text: "Phase #" + nameless.issue, kind: "quiet" };
  if (parts.some((p) => p.state === "CanStart")) return { text: "can start", kind: "go" };
  if (parts.some((p) => p.state === "NeedsApproval")) return { text: "needs approval", kind: "ask" };
  if (parts.some((p) => p.state === "Unreadable" || (p.state && (p.state.Waits || p.state.Unnamed)))) {
    return { text: "waits", kind: "wait" };
  }
  if (parts.length === 0) return { text: "no open parts", kind: "quiet" };
  if (parts.some((p) => p.state === "InReview")) return { text: "in review", kind: "quiet" };
  return { text: "held", kind: "quiet" };
}

// --- links --------------------------------------------------------------

// An issue links to its ticket page in the shell, `tickets` and the
// number (#2098: `/f/<factory>/t/<n>` on the landing site), which links on
// to GitHub. Without it, as when no sign-in is set up or the factory has
// no ticket pages, the issue on GitHub. Only a factory with a repository
// has either. `f` is the open factory as /api/factories names it.
export function issueUrl(f, n) {
  if (!f || !f.repo) return null;
  return f.tickets ? f.tickets + n : "https://github.com/" + f.repo + "/issues/" + n;
}

// A pull request has no ticket page: it links to GitHub.
export function pullUrl(f, n) {
  return f && f.repo ? "https://github.com/" + f.repo + "/pull/" + n : null;
}

// Where a wait's row links: `link` is `owner/name/issues/N` or
// `owner/name/pull/N`. An issue of this factory's repository goes to its
// ticket page, anything else to GitHub.
export function waitUrl(f, link) {
  const m = /^(.+)\/issues\/([0-9]+)$/.exec(link);
  return f && m && m[1] === f.repo ? issueUrl(f, m[2]) : "https://github.com/" + link;
}

function pill(f, s, n) {
  const href = s.kind !== "ask" ? null : s.link ? pullUrl(f, s.link) : issueUrl(f, n);
  return { text: href ? s.text + " ↗" : s.text, kind: s.kind, hint: s.hint || null, href };
}

// --- the lists ----------------------------------------------------------

// An item to drag: an epic or an issue, in a list (`from`). A `fixed` item,
// a running or planning issue, stays where it is in the queue: it goes on
// wherever it sits.
function item(f, kind, n, title, s, meta, from, parts) {
  return {
    key: kind + ":" + n + ":" + from,
    kind,
    n,
    from,
    fixed: kind === "issue" && s.kind === "run",
    title: String(title ?? ""),
    meta,
    href: issueUrl(f, n),
    pill: pill(f, s, n),
    parts,
  };
}

// The lists read the view by keys the orders hand over, so a key that
// names a member every plain object carries, __proto__ among them, is
// read only when the view holds it as its own: nothing a plain object
// answers to on its own ever becomes a row.
function own(map, key) {
  if (!map || typeof map !== "object") return null;
  const v = Object.hasOwn(map, key) ? map[key] : null;
  return v || null;
}

function findIssue(q, n) {
  const loose = own(q.view.loose, n);
  if (loose) return { item: loose, epic: null };
  for (const e of Object.values(q.view.epics)) {
    const part = (e.parts || []).find((p) => p.issue === n);
    if (part) return { item: part, epic: e.epic };
  }
  return null;
}

function isPinned(q, kind, n) {
  return q.order.priority.some((p) => (kind === "epic" ? p.epic === n : p.issue === n));
}

function pinItem(f, q, pin) {
  if (pin.epic !== undefined) {
    const e = own(q.view.epics, pin.epic);
    if (!e) return null;
    return item(f, "epic", e.epic, e.title, epicState(e), "epic", "prio", null);
  }
  const found = findIssue(q, pin.issue);
  if (!found) return null;
  const meta = found.epic ? "part of epic #" + found.epic : null;
  return item(f, "issue", pin.issue, found.item.title, stateOf(found.item.state), meta, "prio", null);
}

function epicItem(f, e) {
  const parts = e.parts || [];
  const head = parts.find((p) => p.state === "CanStart");
  const meta = (parts.length === 1 ? "1 open part" : parts.length + " open parts") + (head ? " · next #" + head.issue : "");
  const rows = parts.map((p) => item(f, "issue", p.issue, p.title, stateOf(p.state), null, "part", null));
  return item(f, "epic", e.epic, e.title, epicState(e), meta, "epics", rows.length ? rows : null);
}

// The tokens an issue at work has used, as the gateway's records count
// them. Not known yet is said in words: a 0 would make a run that never
// reported look like one that stalled.
export function tokens(t) {
  if (!t || typeof t.input !== "number" || typeof t.output !== "number") {
    return { known: false, text: "Tokens: not counted yet", title: null };
  }
  const fmt = (x) => x.toLocaleString("en-US");
  return {
    known: true,
    text: fmt(t.input + t.output) + " tokens · " + fmt(t.input) + " in, " + fmt(t.output) + " out",
    title: "From the gateway's records of the last 8 days. They count an answer when it ends.",
  };
}

// What runs now: no grip, no drop, no buttons, so nothing on the page
// stops work part way and wastes it. It can only go to the chat.
function workItem(f, activity, n, title, state, epic) {
  return {
    key: "now:" + n,
    kind: "issue",
    n,
    from: "now",
    fixed: true,
    title: String(title ?? ""),
    meta: epic ? "part of epic #" + epic.epic + " " + epic.title : null,
    href: issueUrl(f, n),
    pill: pill(f, stateOf(state), n),
    tokens: tokens(activity[n]),
  };
}

// Issues running or being planned, epic parts first in the epics'
// order, then bugs and chores in theirs.
function running(f, q, activity) {
  const out = [];
  const epicIds = q.order.epics.filter((n) => own(q.view.epics, n));
  for (const n of Object.keys(q.view.epics).map(Number)) if (!epicIds.includes(n)) epicIds.push(n);
  for (const n of epicIds) {
    const e = own(q.view.epics, n);
    if (!e) continue;
    for (const p of e.parts || []) if (working(p.state)) out.push(workItem(f, activity, p.issue, p.title, p.state, e));
  }
  const looseIds = q.order.loose.filter((n) => own(q.view.loose, n));
  for (const n of Object.keys(q.view.loose).map(Number)) if (!looseIds.includes(n)) looseIds.push(n);
  for (const n of looseIds) {
    const i = own(q.view.loose, n);
    if (i && working(i.state)) out.push(workItem(f, activity, n, i.title, i.state, null));
  }
  return out;
}

// What goes next, as runs of text: `b` is bold, `warn` the paused warning.
function nextText(q) {
  /** @type {{ text: string, b?: boolean, warn?: boolean }[]} */
  const out = [];
  if (q.paused) {
    out.push({ text: "The queue is paused: ", b: true, warn: true }, { text: q.paused + " No label changes until it can be read." });
    return out;
  }
  if (!q.next || q.next.length === 0) {
    out.push({ text: "Nothing is marked to go next: every lane is busy, or nothing can start." });
  } else {
    out.push({ text: "Next up when a slot frees: " });
    q.next.forEach((n, i) => {
      if (i) out.push({ text: ", " });
      out.push({ text: "#" + n, b: true });
      const found = findIssue(q, n);
      const pinned = isPinned(q, "issue", n) || (found && found.epic && isPinned(q, "epic", found.epic));
      if (pinned) out.push({ text: " (from Priority)" });
      else if (found && found.epic) out.push({ text: " (part of epic #" + found.epic + ")" });
    });
  }
  // What the overlap hold kept out of the start order, and why (#824).
  const held = Object.entries(q.held || {});
  if (held.length) {
    out.push({ text: " Held out of the start order: " });
    held.forEach(([n, why], i) => {
      if (i) out.push({ text: "; " });
      out.push({ text: "#" + n, b: true }, { text: ", as " + why });
    });
    out.push({ text: "." });
  }
  return out;
}

/**
 * The queue panel's model, from the server's queue `q`, the tokens of the
 * work at hand and the open factory `f`. `adapter` is the name the page
 * says the queue is read from.
 */
export function queueView(q, activity, f, adapter) {
  if (!q || !q.view) {
    return {
      ready: false,
      paused: Boolean(q && q.paused),
      now: [],
      prio: [],
      epics: [],
      loose: [],
      next: [{ text: q && q.paused ? "The queue is paused: " + q.paused : "Reading the queue from " + adapter + "…" }],
    };
  }
  return {
    ready: true,
    paused: Boolean(q.paused),
    now: running(f, q, activity || {}),
    prio: q.order.priority.map((p) => pinItem(f, q, p)).filter(Boolean),
    epics: q.order.epics.filter((n) => own(q.view.epics, n) && !isPinned(q, "epic", n)).map((n) => epicItem(f, own(q.view.epics, n))),
    loose: q.order.loose
      .filter((n) => own(q.view.loose, n) && !working(own(q.view.loose, n).state) && !isPinned(q, "issue", n))
      .map((n) => {
        const i = own(q.view.loose, n);
        return item(f, "issue", n, i.title, stateOf(i.state), null, "loose", null);
      }),
    next: nextText(q),
  };
}

// --- a drop ---------------------------------------------------------------

/**
 * Whether the list `name` takes what is dragged, `d`, while `blocked` (a
 * reader, or a move on its way) says no to every drop.
 */
export function takes(name, d, q, blocked) {
  if (!d || d.fixed || blocked) return false;
  if (name === "prio") return true;
  if (name === "epics") return d.kind === "epic" && (d.from === "epics" || d.from === "prio");
  if (name === "loose") {
    // The same own key reader the lists use: what the object carries on
    // its own, __proto__ among them, is not an issue the view holds.
    return d.kind === "issue" && (d.from === "loose" || d.from === "prio") && Boolean(q && q.view && own(q.view.loose, d.n));
  }
  return false;
}

/**
 * The one Move a drop makes, as `queue::Move` takes it in JSON: `d` dropped
 * on list `name` before the item `before` names ({ n, kind }), or at the end.
 */
export function moveFor(name, d, before, q) {
  const at = (ids, same) => {
    const rest = ids.filter((x) => !same(x));
    if (!before) return rest.length;
    const t = before.n;
    const i = rest.findIndex((x) => (typeof x === "number" ? x === t : before.kind === "epic" ? x.epic === t : x.issue === t));
    return i < 0 ? rest.length : i;
  };
  if (name === "prio") {
    const pin = d.kind === "epic" ? { epic: d.n } : { issue: d.n };
    const same = (p) => (d.kind === "epic" ? p.epic === d.n : p.issue === d.n);
    return { kind: "pin", pin, at: at(q.order.priority, same) };
  }
  if (d.from === "prio") return { kind: "unpin", pin: d.kind === "epic" ? { epic: d.n } : { issue: d.n } };
  if (name === "epics") return { kind: "epic", epic: d.n, at: at(q.order.epics, (x) => x === d.n) };
  return { kind: "loose", issue: d.n, at: at(q.order.loose, (x) => x === d.n) };
}
