---
name: millwright-release
description: Use when the owner names a patch or minor release of a factory's product, or asks to round one up - to define what is in it, keep every part and every merged change tracked in one issue, move the target when parts are taken in or dropped, drive the parts through the factory, then tag, deploy and check the release. A major release is the owner's to define. Needs the millwright skill's settings and scripts.
---

# Millwright: a release

A release is one tracking issue in the product's repository. It names what
ships, and the millwright keeps it true until the release is deployed and
checked. Run every script from `../millwright/scripts/` with
`MW_FACTORY=<factory>`. The adapter's `releases.md` says how this factory tags and
deploys.

## What goes in

The tracker's title names the version, and the version names the kind:

- **Patch** (`v1.2.3`, a patch number above 0): single tickets, mostly bugs and
  chores, and urgent fixes. No epic, no new feature, and nothing that moves
  what an adopter must do (in tehas: no store schema change; the adapter says
  what that is for a factory). A part that turns out to need one moves to the
  next minor.
- **Minor** (`v1.3.0`): one or two epics, more only when the owner says so,
  plus single tickets. The owner picks the epics.
- **Major** (`v2.0.0`): the owner's. It may change what the ecosystem around
  the product relies on. The millwright does not define one, take parts into
  it or drop them; `release take` and `drop` refuse it.

## The tracker

One issue, never labelled for the factory. Its body has, in this order:

- `## Parts`: a checklist, one part a line, the part's number first on the
  line (`1. [ ] #795 tehas drain ...`). Later numbers on a line are context.
  A part is an issue, an epic (minor only) or a pull request.
- `## Moved out`: `- #N: reason (date)`, one line for each part taken out.
- `## Done when`: what the deploy must show, checked on the host.

The owner writes the first draft, or the millwright drafts it and the owner
agrees. After that the target moves only through `release take` and
`release drop`, so each change has a reason in the tracker and an action in
the memory.

## Each pass, while a release is open

`release show <tracker>` prints each part's state, the parts moved out, the
pull requests merged since the last release that no part covers, and whether
the release can be tagged. Then:

1. **Parts the factory can take**: shape and label them as the millwright
   pass does (paths that exist, one choice made where the issue offers two,
   the product's gates named). Label them in the tracker's order, the first
   ones with the priority label. Two parts that change the same file run one
   after the other: block the second on the first.
2. **Stopped parts**: unstick them as the pass does. A part stopped twice on
   the same cause is shaped again or split. A part that cannot fit the kind
   (an epic in a patch, a schema change) is dropped with that reason, not
   forced.
3. **Untracked merges**: everything merged ships. A merged change no part
   covers is either taken in (`release take <tracker> <pr> "merged, ships"`)
   or, if it does not fit the kind, reported to the owner at once: the
   release cannot ship without it unless it is reverted.
4. **Keep the line**: release parts first. Other startable work only when it
   fits the kind, so no new features during a patch.
5. **Tick**: `release tick <tracker>` checks the boxes of the parts that are
   done.

Taking in a single bug or chore ticket that is urgent is the millwright's
call; say so in the report. Taking in an epic, dropping a part the owner put
in, or changing the kind is the owner's: ask with `mw-mem ask add`.

## Round up

When `release show` says ready (it exits 0):

1. Read the tracker's Done when, the changelog and the untracked list once
   more. Nothing untracked is left, and the changelog names every merged
   change with its adopter action. Check that the host's settings are not
   behind what the release needs (the adapter says how).
2. Tag and deploy as the adapter's README says, only when the owner has
   allowed it for this release. Otherwise ask, with the tag it would make.
3. Check each Done-when line on the host and write the result in the tracker.
4. Watch the first polls and runs on the new version with `factory follow`.
   A regression is the first part of the next patch's tracker.
5. When the owner ships what is on the default branch before every part is
   done, `release shipped <tracker> <tag> <next-version>` moves the done
   parts under "Shipped in <tag>" and renames the tracker for the rest.
6. Close the tracker and record it: `mw-mem observe release "<version>: parts
   N, moved out M, tagged <time>, deployed <time>, checks <ok|failed: ...>"`.

After the release, the passes keep the line full as before.
