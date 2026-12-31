# Releases as the factory's target

Status: accepted by the owner on 2026-11-12. It builds on "Milestones" in
`2026-11-05-ticket-state.md` and changes three things there: the queue
works toward the releases in order, the Milestones view opens from the
factory's dashboard, and a release is a target people plan with.

Amended on 2026-11-19 for industry 1.0 (`docs/plans/2026-11-19-v1.0.0.md`,
"One milestone model"): one model of three milestones, current, next and
the backlog, for every factory whose milestones industry keeps, Obeya on
or off; no majors; and releases are optional, kept by industry, kept by
hand, or none. "Later milestones" and the four milestones Obeya planned
with are gone.

## Why

A managed factory has named releases (milestones, "0.9 Ripeä Ilves") and a
view where a person pulls epics into the current or the next one. The queue
does not read them: an epic in the next release waits behind any epic the
administrator happened to put first, and nothing marks work that is wanted
soon but not in the next release. The owner wants a release to be the
target the factory works toward, and wants anyone to be able to say what is
coming after it.

## Decisions

- **Preferred, not strict.** Release work goes first, and other work fills
  any lane it leaves free. A lane never sits idle while work can start
  (owner: "never waste resources if there is work to be done").
- **Three releases** (owner, 2026-11-19). Current, the latest release's
  minor, takes the patches. Next is the minor worked toward, and holds at
  most ten open tickets. The backlog is the last open milestone and holds
  the rest. What matters after next is said by the order within the
  backlog.

## Who keeps the milestones

A factory's `factory.toml` says it in one key (owner, 2026-11-19: releases
are optional):

```toml
[workshop]
milestones = "industry"   # or "hand" or "none"
```

- **`"industry"`:** industry keeps the three milestones below. It needs
  `tickets = "managed"`, as the milestones pass runs only where industry
  keeps the tickets; with tickets by labels the key is refused.
- **`"hand"`:** a person makes, titles and closes the milestones on GitHub.
  An open milestone counts when its title starts with a version: `1.2`,
  `v1.2.0`, `1.2.3`, a prerelease such as `1.3.0-rc.1`, or `1.2 Ripeä
  Ilves`. They rank by that version. One with no version in its title
  ranks after them, by its due date (none last), then by its number
  (`queue::milestone::hand_rank`). Industry never creates, retitles or
  closes a milestone in this mode, and puts no issue in one: no strays, no
  refill, no closed bug joins one. The Milestones and Releases views show
  them, current being the one of the latest release's minor when it is
  open, and offer no press. Obeya's release routes answer that the
  factory plans no releases.
- **`"none"`:** no releases. The queue reads no milestone, and the factory
  is a queue: the administrator's order alone.
- **Left out,** it is `"industry"` when the factory's tickets are managed
  and `"none"` when they are kept by labels: what each factory did before
  the key. No live setting changes.
- Any other value is refused with 78 and a message that names the three,
  as every malformed setting is (AGENTS.md rule 2).

## Three milestones

This is the mode kept by industry, the same for every factory in it, with
Obeya on or off (one code path, `queue::milestone::to_make` and
`queue::release`).

- **Current, next and the backlog.** The milestones pass keeps exactly
  three open industry milestones (`queue::milestone::to_make`,
  `queue::release::slots`): current, the latest release's minor; next, the
  first open one after it; and the backlog, the last open one. Each one
  missing after the last open one is made as its next minor. Before any
  release tag there is no current one, next is 0.1 and the backlog 0.2.
- **The roll.** After next is released as a minor, the old next is current
  and the old current closes. The backlog is retitled one minor up under
  its own name, then a fresh next is made at the backlog's old version,
  with a name that is not the backlog's (`queue::release::roll`). A patch
  rolls nothing. The first pass takes the latest release as handled.
- **No majors.** Industry never makes, proposes or renames to a major. A
  milestone whose title `parse_title` reads as a major past the latest
  release is a person's (`queue::milestone::owned`): it is no slot, it
  takes no pull, and nothing is made beside it or for it. Once that major
  is released by a person, its milestone is the current one.
- **Milestones industry does not own are left alone.** A project's own
  milestones, a person's major, and an extra open industry milestone
  between next and the backlog, such as a later release planned before
  1.0 or Obeya's next of before, are no slot (`queue::release::extra`).
  Nothing is closed, retitled or emptied for them. An extra one becomes
  next in turn, when the one before it is released, and no roll is needed
  then. The Milestones view shows each one after next, and a person may
  drop one that holds no issues; `industry doctor` names each, from the
  list the pass keeps in the workshop's state
  (`milestones/<factory>.extra`).
- **Epics can be pulled into any open milestone of industry's,** current,
  next, an extra one or the backlog, and moved from one to another the
  same way.
- **Strays.** Every open ticket in no industry milestone goes to the
  backlog, and an epic's parts to the epic's release
  (`queue::release::strays_except`). Left alone: the factory's control
  issue, when its `instance.env` still names one: the number
  (`TEHAS_CONTROL_ISSUE`) is read when present and never required, and a
  factory without the line places every stray. Also left alone: a
  release's tracking issue, an issue in an open milestone of the
  project's own, and an issue in a milestone that is no slot. The tracking issue carries no label or marker, so it is known by a
  title naming `vX.Y.Z` and a `## Parts` section, as the
  `millwright-release` skill writes it. An epic's part that a person took
  out of a release and that stands in the backlog stays there: the person's
  move wins over the epic's release (tehas-app/tehas-industry#3387).
- **The refill.** Once per completed release (`Releases.refilled`), when
  the next release holds no ticket, the tracker counts none open in it and
  no person chose a ticket for it (`Releases.chosen`), up to as many
  tickets as the release shipped, within 1 to 10, move from the backlog,
  urgent ones first and epics whole (`queue::release::refill`). The
  choice is made once and kept (`Releases.filling`) before the first
  ticket moves, so a pass that is cut off leaves a filling that the next
  one ends. When it has ended, the millwright's chat gets one note, with
  the tickets placed and each one left out with the reason, and each Obeya
  stream of the factory a `refill` event with the release's title and the
  tickets placed. The answer of the Milestones view has those left out for
  people who are signed in, until the next filling; no page shows them yet.
  When another release becomes the
  next one first, the rest of the filling is dropped, and the note says so.
- **What a person took back stays.** A ticket of the backlog that a person
  took out of a milestone is placed in no release by a pass, at this
  release or a later one. A person can place it at any time. Who took it
  out is read from the ticket's history on GitHub, and the last such move
  decides: one by a program does not hold the ticket, one by an account
  that GitHub no longer names does. A ticket that was only filed in the
  backlog is free. What an applied plan of Auto release moved to the
  backlog is held out of the release that was planned, and is free for a
  later one (`Releases.planned`). An epic that is taken out of the release
  before all its parts are in keeps them: none is moved after it, and those
  that are in go back to it as strays do.
- **A ticket that cannot be placed holds up no other.** After three passes
  that failed on it, it is left out and named in the note. A stray that
  GitHub refused goes behind the others in the next pass
  (`Releases.refused_strays`). An outage of
  GitHub ends the pass and counts against no ticket. When industry is not
  allowed to move any ticket at all, that is said once, and each pass tries
  again.
- **Known limits of the refill.** GitHub has no write that depends on the
  milestone a ticket is in, so a person's move between the last read and
  the write is written over. GitHub does not say which milestone a ticket
  was taken out of, so one that a person moved from a milestone of the
  project's own to the backlog counts as taken back. A version before 2.5
  drops the record of a filling: after a way back to one, the rest of that
  filling is not placed, and nothing says so.
- **What it reads.** Right before each move out of the backlog, by the
  refill or to an epic's release, the ticket's milestone and its history
  are read from GitHub, and a ticket that is not in the backlog any more
  stays where it is. Beside that, strays and the refill's choice use the
  queue's last sync, and wait for one that began after the pass last made or
  retitled a milestone (`Releases.slots_at`), so a sync that read the old
  milestones never places anything. Every write is the App's. The work order
  is not rewritten: the queue already takes work in release order.

## The queue works toward the releases

- **The rule:** after the Priority pins, the queue rule takes epics and
  loose issues in release order: those in the earliest open milestone first,
  then the next milestone's, then any other open one's in order, the
  backlog's last, then the work in no milestone. The
  current milestone counts as the earliest, so patch work a person pulled
  into it goes first.
- **What others wait on comes with them:** an issue goes where the first of
  those that wait on it stands, whatever its own milestone, after the
  Priority pins and the lane kept for a loose issue.
- **Within one milestone the administrator's order holds,** as it does today
  for all the work. The release order only moves whole groups.
- **An epic's milestone is its own,** which a pull sets on it and its parts
  alike. An epic in no milestone takes the earliest milestone of its parts.
- **Only the milestones that count count.** Kept by industry: an open one
  whose title `parse_title` reads. Kept by hand: an open one, ranked as
  "Who keeps the milestones" says. With no releases: none. Any other
  milestone, and a closed one, is read as no milestone, so a project that
  keeps milestones of its own beside industry's sees no change.
- **The lane kept for a loose issue** (a bug) is kept as before; it goes to
  the earliest loose issue in release order.
- **Preferred:** the rule goes down the whole list until the lanes are full,
  as it does now. Work that waits, is blocked or overlaps is passed over,
  and the next work takes the lane, whatever its milestone.
- The rule is `queue::rank`, a pure function (AGENTS.md rule 4). The
  view it reads carries each open issue's milestone version, or its rank
  when the milestones are kept by hand, from the read the sync already
  makes (`milestone { number title state dueOn }`). The ticket page's place
  in line uses the same rule, so it says the same order.
- The Milestones view says what the factory works toward: the earliest open
  milestone with open issues, and that other work only fills free lanes.

## With Obeya on

A factory with Obeya on (`[workshop] obeya`) keeps the same three
milestones as any other ("Three milestones"). Obeya plans with them in the
same words. Until industry 1.0, Obeya planned with four, live, current,
next and the backlog, as tehas-obeya's A8 mapped them; the owner's option A
(2026-11-19) replaces A8: Obeya's live is current, its current is next,
and its next merges into the backlog. A9 (the backlog keeps its name and
moves one minor up, and a fresh next is made at its old version) and A10
(the refill takes as many tickets as the release shipped, 1 to 10, and the
chats hear of it) are confirmed as they stand, for every factory.

## On the factory's dashboard

- The host bridge's answer for a managed factory with milestones gets a menu
  item "Releases", beside "New ticket". The dashboard opens it in its dock,
  as it opens any bridge menu item (tehas `host/docs/api.md`, "The host
  bridge").
- The item opens a read-only Releases view, `/factory/<name>/releases` on
  the landing site. It allows exactly the factory's dashboard as its frame
  ancestor, and nothing else. The Milestones view keeps
  `frame-ancestors 'none'`.
- **Read-only, without a sign-in** (owner's call, 2026-11-12). The landing
  site's session cookie is not sent in a frame on another site, so presses
  cannot work in the dock. The Releases view shows the target, and each
  open milestone's progress and epics. It holds no press, no pending
  release and no login. It and its
  `releases.json` stand outside the sign-in gate, so anyone who can see the
  dashboard sees release names and issue titles. A link opens the full
  Milestones view in a new tab, where a person signs in and presses.
- No sign-in set up: no menu item and no Releases view, as nothing names
  the dashboard's site to allow as the frame ancestor.
- No change to tehas: the bridge's `menu` field is enough.

## With Obeya on: planning the releases

This applies to a factory with Obeya on (`[workshop] obeya`) whose
milestones industry keeps, as tehas-obeya's spec
`docs/specs/2026-11-18-obeya.md` and its decisions A9 to A14 describe it.
It adds to "Three milestones", which says how the milestones pass keeps
them, the roll, the strays and the refill.

- **The backlog is fixed.** It is always the last open milestone and keeps
  its name when a release completes, retitled one minor up (A9).
- **Every open ticket is in a release.** One in no industry milestone goes
  to the backlog, at the end of its line. A ticket filed in Obeya into no
  epic goes there too (`2026-11-06-ticket-wizard.md`, "With Obeya on").
- **An epic ships as one.** All of an epic's parts take the epic's
  release. Moving any of them, on Obeya's board or from a chat, moves the
  whole epic, and a ticket filed into an epic joins the epic's release.
- **The cap of ten.** Next takes at most ten open tickets
  (`queue::release::CAP`); current and the backlog take any number. A unit
  pinned to the front of the order weighs nothing under the cap (A14).
- **Auto release proposes, a person applies.** `POST /obeya/f/<f>/releases/plan`
  returns a plan from `queue::release::auto` and changes nothing.
  `POST .../releases/apply` writes it as the person who pressed, and only
  when the board is still the one the plan was made from. Auto release
  deals into next only, with no waves between two minors. What is in
  current stays there: a person pulls a patch into current, and Auto
  release never fills it. In next and the backlog, a unit (a ticket, or an
  epic) with any ticket under way, in review or finished stays where it
  is, whole. Urgent units go first, to next when it has room
  (`queue::release::urgent`, A11). The rest keep their order. An epic
  bigger than the room goes only to an empty next. What does not fit goes
  to the backlog.
- **The work order follows.** Applying a plan rewrites the work order in
  the releases' order (`queue::release::order_after`): the Priority pins
  first, then the epics and loose tickets release by release. After Auto
  release (`queue::release::order_after_auto`), an epic with a part being
  planned or built keeps its place in the order, as Auto release leaves it
  where it is (A13). After a person's move, it goes where the person put
  it.
- **A move on the board** (`POST .../releases/move`) moves one unit to a
  release and a place in it, as the person (`queue::release::place`).
  Obeya's moves name the board they were made on, and such a move is
  refused when the board has changed since (tehas-obeya B9); a move with no
  place goes to the end of the release. A unit with a ticket being planned
  or built moves too: a freeze does not affect prioritization
  (2026-11-21). An epic never moves into current: current takes patches,
  bugs and chores, and an epic is new work for a release to come
  (2026-11-21); one already there may still move within it or out.
  Before the first release there is no current milestone, and a move to
  it is refused.
- **The record of tickets a person chose.** A ticket a person put in a
  release, by a move or an applied plan, is recorded in `Releases.chosen`
  with that release. The refill reads it, so a release a person filled is
  never refilled. A ticket that landed in a release by the default rule is
  not chosen. A ticket that an applied plan of Auto release moved to the
  backlog is recorded in `Releases.planned`, with the release it was planned
  out of and the event of that move as GitHub gave it back. When that event
  cannot be read, or another one stands behind it, the move counts as the
  person's own.
- **The board's answer.** `GET .../releases` gives `slots`, current, next
  and the backlog in that order, each with its milestone (`number`,
  `title`, `version`; null for current before the first release), `open`,
  `cap` (10 for next, null for the others) and its units. It has no
  `live`.
- **The release presses** (owner, 2026-11-21). Obeya always shows a
  minor and a patch press, each disabled unless it can be made now, with a
  plain sentence saying why not. A release takes two presses, both the
  person's. Neither step merges on its own, and the merge is a person's
  press, so a person still merges every release (AGENTS.md rule 7).
  - **Prepare** (`POST .../releases/prepare {"kind": "minor" | "patch",
    "version"?}`, `version` the offer's own, such as `"2.3.0"`: another
    than the next one prepares nothing)
    is the Milestones page's own press: it opens the version bump pull
    request as the person, and records it as pending. It can be made
    exactly when the page shows an enabled button for it: release settings
    present, no bump pending, the project not making its own releases, the
    milestones not kept by hand, and for a minor, no open issue in next. A
    patch with nothing closed since the last release can still be
    prepared, as the page allows.
  - **Release** (`POST .../releases/release {"kind", "version"?}`, `version`
    as in Prepare: another than the prepared one merges nothing) merges the
    prepared bump as the person, through the same client, with the head commit it
    was prepared with (GitHub's merge `sha`), and never with an
    administrator's bypass. Before it merges it reads the pull request
    again: it must be open, at that head, without conflicts, and `clean`
    in GitHub's `mergeable_state`, so its checks have passed where GitHub
    reports them. It must also be the bump that industry opened: from the
    branch `release-vX.Y.Z` of the repository itself, not of a fork, into
    the default branch. The pass then tags the merge commit as for a merge
    made on GitHub, records who pressed and who merged, and after a minor
    closes current and rolls. Before it tags, the pass asks too whether the
    pull request is that bump. Any other is neither merged nor tagged: the
    pending release is dropped, and the chat says why and what to do next.
  - Each refusal is 409 with `{"error": <the sentence>}`. A person who may
    not read the repository gets 403, as on every route; one GitHub does
    not let merge gets 409, "Your account cannot merge in this
    repository." Prepare answers `{"ok", "said", "version", "pull":
    {"number", "url"}}`, and release the same once merged.
  - `GET .../releases` carries `release`, `{"minor", "patch"}`, each
    `{"version", "state", "prepare", "release", "pull", "changes",
    "notes", "uat"}`. `version` is what the press makes, or null when
    there is none to make. `state` is `none` or `prepared` (its bump is
    open, the pending one). `prepare` and `release` are `{"can", "why"}`,
    `why` null when `can` is true. `pull` is `{"number", "url"}` while
    prepared, else null. `changes` lists what a prepared release holds,
    `{"issue", "title", "kind"}` with kind `bug`, `chore`, `feature` or
    `other`, from the issue type or else the title's prefix: for a patch
    the closed issues of current no release took, for a minor the closed
    issues of next. `notes` is null: the bump writes no changelog. `uat`
    is the bump's preview as the factory reports it, `{"url", "state"}`
    with `url` null unless it serves, read as a ticket row reads its own,
    and null when there is none. The preview does not gate the release.
  - The offers are `milestones::offers`, a pure function over the page's
    own view and buttons and the release pending in the store, and the
    gate is `milestones::merge_gate`, each with its own tests.
- **Pure.** Each rule is a pure function in `queue::release`, with its own
  tests (AGENTS.md rule 4): `auto`, `place`, `order_after`,
  `order_after_auto`, `urgent`, `board`, `basis`, `strays`, `writes`,
  `slots`, `extra`, `roll`, `refill`, and for the roll forward
  `minor_done`, `patch_done`, `minor_may_be_done`, `patch_may_be_done`,
  `ready` and `declined`. The workshop reads the tracker and the store and
  writes what they return.

## The release rolls on its own

Settled on 2026-11-21 (#1502). A finished release may roll forward without
a person pressing Prepare. A person still merges every bump (AGENTS.md
rule 6).

- **The setting.** `[release] roll` in `factory.toml`: `"off"`, the
  default, leaves both presses to a person; `"prepare"` lets industry open
  the version bump on its own. Any other value stops the command with 78
  and names the fix. There is no merge mode. A factory with no
  `[release]`, milestones kept by hand, or a project that makes its own
  releases rolls nothing and says why.
- **When a release is done.** A minor, next, is done when none of its
  issues is open, epics included; at least one is closed as completed, so
  an empty release or one of "not planned" closes only never rolls; none
  is held, by industry's label or a person's hold; and no open pull request
  names one, so a ticket closed by hand while its pull request is open is
  not done (`queue::release::minor_done`). A patch, current, is done when
  none of its issues is open and it holds an issue closed as completed
  that no release took yet, none of those held or named by an open pull
  request (`patch_done`). When both are done the patch goes first, and one
  bump waits at a time (`ready`).
- **No timer, no waiting.** A pass weighs a release only when the
  milestone's own counts say it may be done (`minor_may_be_done`,
  `patch_may_be_done`). Then it takes the press lock a person's Prepare
  and Release take, so one of them decides at a time, and reads the tags,
  the milestones and every issue of the release from GitHub again, not
  from the sync. A close the sync has not seen is seen there. A pass that
  finds the lock taken leaves the decision to the next one.
- **The bump holds a fixed set.** The release picked is prepared through
  the code a person's Prepare runs, as the App, with `pressed_by`
  `"industry"` and `auto` in the store, and holds exactly the issues
  closed as completed in that read. Anything that closes later goes into
  the next release.
- **Release checks again.** A Release press of a bump industry prepared
  reads the release's issues again before it merges. If one is open, it
  came in after the bump was prepared: the press is refused with 409,
  "0.11 gained a ticket since the bump was prepared. The bump is closed.",
  the bump is closed as the App, and the next pass decides again. An
  automatic minor merged on GitHub anyway is tagged as before, and its
  open issues move on to the new next release once the pass after the roll
  has refilled it. A bump a person prepared is released as before, with
  no recheck and no move, so a factory with roll off does not change.
- **Declined.** A person who closes an automatic bump without merging it
  declines it: industry keeps its version and what it held
  (`Releases.declined`), and does not prepare that release again until
  what it holds changes (`queue::release::declined`), as when another
  ticket closes into it. A person's own Prepare always works. A bump the
  Release press closed is not a decline.
- **In Obeya.** Each offer in `GET .../releases` carries `roll`, `{"mode",
  "state", "at", "why", "auto"}`. `auto` is true while the open bump was
  prepared by the roll, and false when a person pressed Prepare or no bump
  is open. `mode` is the setting, `"off"` or `"prepare"`
  (`"off"` without `[release]`). `state` is one of:
  - `off`: it does not roll on its own; `why` says it is off, or why this
    factory rolls nothing;
  - `waiting`: something keeps it back, which `why` says, such as "2
    tickets in 1.4 are still open.", "#51 is closed, but pull request #77
    for it is still open.", "The patch release goes first." or that a
    person closed its bump;
  - `due`: it is done, so the next pass prepares it; `why` is null;
  - `prepared`: its bump is open and waits on its checks or a person's
    Release press; `why` is null.

  `at` is an RFC 3339 time or null: when the bump was prepared, for
  `prepared`, and when a pass last read the release again, for a `waiting`
  that comes from that read (`Releases.checked`). The roll is part of
  `milestones::offers`, with its own tests.

## Before the first release, and during prereleases

Settled on 2026-11-19, as "Prereleases and a project with no release yet"
in `2026-11-05-ticket-state.md` describes. A project with no release tag
gets its milestones from 0.1, with no current release, so its target is
0.1. A project whose highest tag is a prerelease, such as `v1.0.0-beta.9`,
plans from that minor: 1.0 is current and takes the fixes, and planning
starts at 1.1. Such a project makes its own releases: the view shows the
prerelease as the latest tag, says so, and offers no release press.

## Not in this

- No estimate of when a milestone is done.
- No due dates on milestones industry keeps. A due date only orders the
  milestones a person keeps by hand that have no version.
- No majors from industry, and no press to make one. Majors may come in a
  later 1.x as an addition.
- The administrator's order inside a milestone stays where it is edited
  today, in the queue page and the chat.
