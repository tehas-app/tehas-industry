---
name: millwright-disk
description: Use when a millwright pass or `industry status` shows a factory's disk under its floor, when runs on one host stop on unrelated failures within hours of each other, once a day on each factory, or after an aborted or killed run. Measures where a factory's disk went, runs the factory's own cleaner, finds what the cleaner leaves, and records where each kind of project accumulates cruft. Needs the millwright skill's settings and scripts.
---

# Millwright: keep the disk

A host with no room does not say so. A build runs out of space mid-compile, the
run reports a failing check, and the handoff names a cause inside the work. So
a full disk looks like bad code in several unrelated issues, and each one burns
a slot before anyone looks at the file system.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`, and
keep the pass's hard rules (`../millwright/SKILL.md`).

## The rule

**Clean early and often, but only with the factory's own cleaner.** The cleaner
knows what a person cannot check from outside: which runs have ended, whose
lock is held, what the host can make again. Where the run holds industry's
gate (`MW_GATE`), `factory clean` is always allowed and needs no one's word:
it starts no work and stops none. Anything it leaves is for a person, or for
a finding. Never delete on a host yourself.

**An agent session of the workshop holds no gate.** There `factory disk` and
`factory clean` exit 69 and say so: the cleaner is not yours to run. Read what
the factory itself says (`factory status`), say in the chat what you saw, and
ask the administrator to run the clean on the host. Record and file as below
what you learned; the steps that need the gate are a person's.

## When

| Signal | Do |
| --- | --- |
| `industry status` says `disk`, or a `disk` line is under its floor | The whole of "A pass", now |
| Two or more runs stopped on one host within hours, on unrelated issues | Read `factory disk` before any of their parks |
| A run was aborted, killed, or the host restarted | Read `factory disk`; clean when under twice the floor |
| Free fell by a third or more since the last reading (`mw-mem observed disk 5`) | "A pass": something new is filling it |
| Once a day on each factory, whatever the reading | "A pass" with `--full`, to keep the map true |
| The factory's health line (`factory status`) names a maintenance command, its own cleaner or its backup | `factory clean` whatever the free space, and read its closing lines. The cleaner's last step is the factory's only queue backup, so a factory whose cleaner never runs has none |
| The factory has no `disk-clean` observation yet (`mw-mem observed disk-clean` prints nothing) | `factory clean` there once, and read the backup line it closes with |

The floor is `MW_DISK_FLOOR` in `millwright.env`, a size like `30g` or `800m`,
`30g` when unset. Every `industry status` records each factory's free bytes, so
`mw-mem observed disk 20` is the trend at no cost. A factory run without the
sweep records it by hand: `mw-mem observe disk "<mount>=<free bytes>"`.

## A pass

1. **Read.** `factory disk`, and `mw-mem observed disk 10`. `factory status`
   for what runs now. Note the mount: `/`, `/tmp` and Docker's root are often
   one file system, and then one number is every build's room.
2. **Clean.** `factory clean --dry-run`, then `factory clean`. Exit 3 means
   another run holds the cleaner's lock: it is already cleaning, so read the
   disk again next pass. The dry run names what would go but counts no bytes,
   so judge what was freed from `freed <n> bytes` and a fresh `factory disk`.
   Say in the report which of the two ran. A dry run is never the clean: its
   "would free 0 bytes" leaves out the build cache, image tags and the store's
   upkeep, and it makes no queue backup.
3. **Read why it kept what it kept.** The cleaner names a reason per issue:
   read each line. A held lock is a running cycle and is right. Any other
   reason, repeated, is a finding.
4. **Under the floor still: find it.** `factory disk --full`. `place` lines
   are biggest first, at most twelve: the entries of `~/tehas` and
   `~/.pi/agent`, each `tehas dev` clone's `target`, and the scratch disk's.
   A `cut place` line says a walk ran out of a bound and its figure is short.
   Everything big goes in one of the three rows below.
5. **Match it against the map.** Read `cruft/adapter-<MW_ADAPTER>.md`, the
   `cruft/<key>-<value>.md` files for this factory's `MW_TRAITS`, and
   `cruft.md` in `MW_SETTINGS_DIR` when there is one. `mw-mem recall cruft`
   shows what was learned since.

   | What you found | Do |
   | --- | --- |
   | The cleaner takes it, later | Wait, or say what the factory's own setting would change. Nothing to do |
   | The map says a person's call | Ask once: `mw-mem ask add <issue or 0> "<what, how big, the exact command>"`, with why it is safe |
   | Not on the map | Find out what made it and whether it comes back (below) |

6. **Put the stalled work back.** A stop that came from the disk is outside the
   work. When room is back, give each such issue the one-line note the adapter
   says, naming the disk, and queue it. Compare with `factory park-evidence`,
   which shows the disk now, not at the stop: check the run's log for
   `No space left on device` before you blame it.
7. **Record.** With `MW_FACTORY` set to the factory that was cleaned, not the
   one the session is aimed at: `mw-mem observe disk-clean "<free before> ->
   <free after>, freed <n>, left <what>"`, and `mw-mem act` against each issue
   the disk stalled, so the clean can be compared with what came of those
   issues later. An action on the host and no issue uses issue `0`:
   `mw-mem act 0 clean "<what>"`. Record only a clean that ran, never a dry run.
8. **Report** one line: free before and after, what is left and why.

## Learning where it goes

The map grows from what the hosts show. Each thing found gets the narrowest
true home, and a change to the map changes nothing else in the skill:

| It is true of | It goes in | Who writes it |
| --- | --- | --- |
| This factory | `mw-mem lesson add factory cruft-<place> ...`, then `cruft.md` in the factory's settings folder | The millwright; a reviewed settings commit |
| Every project of a kind | `mw-mem lesson add trait:<key>=<value> cruft-<place> ...`, then `cruft/<key>-<value>.md` here | `millwright-improve` folds it, in a pull request |
| Every factory of this platform | `mw-mem lesson add global cruft-<place> ...`, then `cruft/adapter-<name>.md` here | `millwright-improve` folds it, in a pull request |

The topic starts `cruft-`, so `mw-mem recall cruft` finds them all. Say in the
rule what makes it, how big it gets and who removes it, and in the why the size
you saw. `cruft/README.md` is the form an entry takes. The settings folder is
yours to change without a release, and the skill's files go out with the next
one: a place that matters today goes in `cruft.md` first.

To place something unknown, read the names in the path: which run, which tool.
Read it again a day later: does it grow, and does a new run make another?
`stopped` lines in `factory disk --full` are containers the daemon holds
back, by id, image and command, often what a run left behind, and a run that
was killed leaves things no normal end would. A `cut stopped` line is a tehas
that names them only in its published file: read them on the host.

## What is a person's

These never go through you, whatever the disk says:

- A kept workspace, a parked run's branch or worktree: the factory's finish
  needs them.
  The cleaner takes their build output and keeps the rest; that is the limit.
- A manual session's tree, the state store, logs, Docker volumes, released
  images and anything named in the factory's notes as held.
- The factory's settings, its timers and its cleaner's knobs. Name the change;
  the owner makes it.

Never drain, pause or stop a run to make room. When nothing more can be freed
and the host is under the factory's own hold, say so in the report and ask.

A reach that cannot clean exits 69: say what was not done and why, and ask the
owner to run the command.

## File a finding

Something the cleaner should take and does not, that came back after a person
removed it, is a gap in the factory: file it as `millwright-diagnose` says,
with the path, the size, the cleaner's line about it and how it got there. That
is how a person's call becomes something no one has to think about.
