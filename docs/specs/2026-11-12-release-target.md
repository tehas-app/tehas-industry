# Releases as the factory's target

Status: accepted by the owner on 2026-11-12. It builds on "Milestones" in
`2026-11-05-ticket-state.md` and changes three things there: people plan
later releases, the queue works toward the releases in order, and the
Milestones view opens from the factory's dashboard.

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
- **People plan later releases.** Beside the current and the next milestone,
  a person can make later ones for what is wanted soon but is not in the
  next release. That order is how they say what matters after the next one.

## Later milestones

- **"Plan a later release"** in the Milestones view makes the milestone after
  the last open one, as the person who pressed it. Its version is that
  milestone's next minor; its name comes from the lists as any milestone's
  does, so neither word repeats within the last 50. Any signed-in person may
  press it; GitHub decides whether their account may write to the
  repository, as it does for a pull.
- **"Plan a later release" is for factories without Obeya.** With Obeya on,
  people plan with current, next and the backlog (see "With Obeya on:
  planning the releases"). The Milestones view still offers the press
  there today; a milestone made with it sits between next and the backlog,
  which Obeya shows as unreadable.
- **A later milestone becomes the next one in turn.** When the next one is
  released, the first later one is the new next, and industry makes no new
  name. `queue::milestone::to_make` already reads it that way: the next one
  is any open milestone after the current one.
- **Epics can be pulled into any open milestone,** the later ones included,
  and moved from one to another the same way.
- **A major moves the later ones with it.** Making the next milestone the
  major 1.0 renames the later ones 1.1, 1.2 and so on, in their order, and
  keeps their names, so the order the person set holds. The confirmation
  names every version that changes.
- A later milestone with no issues in it can be dropped by a person: it is
  closed on GitHub. One that holds issues cannot be dropped; its epics are
  moved out first.

## The queue works toward the releases

- **The rule:** after the Priority pins, the queue rule takes epics and
  loose issues in release order: those in the earliest open milestone first,
  then the next milestone's, then each later one's, then the work in no
  milestone. The
  current milestone counts as the earliest, so patch work a person pulled
  into it goes first.
- **Within one milestone the administrator's order holds,** as it does today
  for all the work. The release order only moves whole groups.
- **An epic's milestone is its own,** which a pull sets on it and its parts
  alike. An epic in no milestone takes the earliest milestone of its parts.
- **Only industry's milestones count:** a title that `parse_title` reads and
  that is open. Any other milestone, and a closed one, is read as no
  milestone, so a project that keeps milestones of its own sees no change.
- **The lane kept for a loose issue** (a bug) is kept as before; it goes to
  the earliest loose issue in release order.
- **Preferred:** the rule goes down the whole list until the lanes are full,
  as it does now. Work that waits, is blocked or overlaps is passed over,
  and the next work takes the lane, whatever its milestone.
- The rule is `queue::rank`, a pure function (AGENTS.md rule 4). The
  view it reads carries each open issue's milestone version, from the read
  the sync already makes (`milestone { number title state }`). The ticket
  page's place in line uses the same rule, so it says the same order.
- The Milestones view says what the factory works toward: the earliest open
  milestone with open issues, and that other work only fills free lanes.

## With Obeya on

A factory with Obeya on (`[workshop] obeya`, tehas-obeya's decisions A8 to
A10) plans with live, current, next and a backlog, and the milestones pass
keeps them. A factory without Obeya keeps everything above exactly; its
store gains no field.

- **Four milestones.** The pass makes live (the latest release's minor) and
  three after it: Obeya's current, next and the backlog, the last open one
  (`queue::release::to_make`, `slots`). The first pass with Obeya takes the
  latest release as handled.
- **The roll.** After a minor or a major is released, two are open after
  live. The backlog is retitled one minor up under its own name, then a
  fresh next is made at the backlog's old version, with a name that is not
  the backlog's (`queue::release::roll`). A patch rolls nothing.
- **Strays.** Every open ticket in no industry milestone goes to the
  backlog, and an epic's parts to the epic's release
  (`queue::release::strays_except`). Left alone: the control issue
  (`TEHAS_CONTROL_ISSUE`; when it does not read as a number, no stray is
  placed at all), a release's tracking issue, and an issue in an open
  milestone of the project's own. The tracking issue carries no label or
  marker, so it is known by a title naming `vX.Y.Z` and a `## Parts`
  section, as the `millwright-release` skill writes it.
- **The refill.** Once per completed release (`Releases.refilled`), when
  the next release holds no ticket, the tracker counts none open in it and
  no person chose a ticket for it (`Releases.chosen`), up to as many
  tickets as the release shipped, within 1 to 10, move from the backlog,
  urgent ones first and epics whole (`queue::release::refill`). The
  millwright's chat gets a note, and each Obeya stream of the factory a
  `refill` event with the release's title and the tickets.
- **What it reads.** Strays and the refill use the queue's last sync, and
  wait for one that began after the pass last made or retitled a milestone
  (`Releases.slots_at`), so a sync that read the old milestones never
  places anything. Every write is the App's. The work order is not
  rewritten: the queue already takes work in release order.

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

This applies to a factory with Obeya on (`[workshop] obeya`), as
tehas-obeya's spec `docs/specs/2026-11-18-obeya.md` and its decisions A8 to
A14 describe it. It adds to "With Obeya on", which says how the milestones
pass keeps the four milestones, the roll, the strays and the refill. A
factory without Obeya keeps everything else in this spec.

- **The backlog is fixed.** It is always the last open milestone and keeps
  its name when a release completes, retitled one minor up (A9).
- **Every open ticket is in a release.** One in no industry milestone goes
  to the backlog, at the end of its line. A ticket filed in Obeya into no
  epic goes there too (`2026-11-06-ticket-wizard.md`, "With Obeya on").
- **An epic ships as one.** All of an epic's parts take the epic's
  release. Moving any of them, on Obeya's board or from a chat, moves the
  whole epic, and a ticket filed into an epic joins the epic's release.
- **The cap of ten.** Current and next each take at most ten open tickets
  (`queue::release::CAP`); the backlog takes the rest. A unit pinned to the
  front of the order weighs nothing under the cap (A14).
- **Auto release proposes, a person applies.** `POST /obeya/f/<f>/releases/plan`
  returns a plan from `queue::release::auto` and changes nothing.
  `POST .../releases/apply` writes it as the person who pressed, and only
  when the board is still the one the plan was made from. In the plan, a
  unit (a ticket, or an epic) with any ticket under way, in review or
  finished stays where it is, whole. Urgent units go first, each to the
  earliest of current and next with room (`queue::release::urgent`, A11).
  The rest keep their order and are dealt in waves between current and
  next. An epic bigger than the room goes only to a release with nothing
  else in it. What fits nowhere goes to the backlog.
- **The work order follows.** Applying a plan rewrites the work order in
  the releases' order (`queue::release::order_after`): the Priority pins
  first, then the epics and loose tickets release by release. An epic with
  a part being planned or built keeps its place in the order, as
  `queue::apply` already refuses to move it (A13).
- **A move on the board** (`POST .../releases/move`) moves one unit to a
  release and a place in it, as the person (`queue::release::place`).
  Obeya's moves name the board they were made on, and such a move is
  refused when the board has changed since (tehas-obeya B9); a move with no
  place goes to the end of the release. A unit with a
  ticket being planned or built is refused, and stays where it is.
- **The record of tickets a person chose.** A ticket a person put in a
  release, by a move or an applied plan, is recorded in `Releases.chosen`
  with that release. The refill reads it, so a release a person filled is
  never refilled. A ticket that landed in a release by the default rule is
  not chosen.
- **Pure.** Each rule is a pure function in `queue::release`, with its own
  tests (AGENTS.md rule 4): `auto`, `place`, `order_after`, `urgent`,
  `board`, `basis`, `strays`, `writes`, `roll` and `refill`. The workshop
  reads the tracker and the store and writes what they return.

## Before the first release, and during prereleases

Settled on 2026-11-19, as "Prereleases and a project with no release yet"
in `2026-11-05-ticket-state.md` describes. A project with no release tag
gets its milestones from 0.1, with no live release, so its target is 0.1.
A project whose highest tag is a prerelease, such as `v1.0.0-beta.9`, plans
from that minor: 1.0 is live and takes the fixes, and planning starts at
1.1. Such a project makes its own releases: the view shows the
prerelease as the latest tag, says so, and offers no release press.

## Not in this

- No due dates on milestones, and no estimate of when one is done.
- No reordering of later milestones by drag. A person moves epics between
  them instead.
- The administrator's order inside a milestone stays where it is edited
  today, in the queue page and the chat.
