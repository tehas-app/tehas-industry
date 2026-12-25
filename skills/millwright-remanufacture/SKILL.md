---
name: millwright-remanufacture
description: Use when a millwright pass finds nothing to queue and nothing to shape, beside or after an audit, or when the owner asks, to take the oldest module of a factory's product, read it against how the product is built today, and file one remanufacture work order in the private backlog. Idle work only, like millwright-audit. Needs the millwright skill's settings and scripts, and the industry command with the settings directory, the millwright's state directory and a full clone of the product.
---

# Millwright: remanufacture work orders

Code is inventory. Every module a factory ships has to be read by later
cycles and kept current as the product's way of building moves on. A
remanufacture takes an old module back and brings it to how the product is
built today, with **what it does unchanged**. It is not a rewrite and not a
feature.

The factory does the remanufacture as an ordinary cycle: an issue in, a pull
request out. This skill writes the work order: it counts the product's
modules, reads the top one against the product's current way, and files one
finding in the private backlog. Triage and the owner decide what reaches the
product's tracker.

Run every script from `../millwright/scripts/` with `MW_FACTORY=<factory>`,
and keep the pass's hard rules.

## Idle work only

This is the same kind of work as `../millwright-audit/SKILL.md`: what an
idle millwright does when the line is full, nothing is left to shape and no
stop needs a pass. It takes no share of the factory's capacity of its own:
the issue it files waits for triage like any other finding.

- It never takes the line from queued work and never stops a cycle. When a
  pass has a stop to unstick or work to queue, that comes first: drop the
  work order unfiled and do the pass.
- It never pushes, never opens a pull request, never queues, and never adds
  or removes a label. It writes to the backlog through `file-issue` and to
  its own record through `industry remanufacture sent`, and notes in
  `mw-mem` a finding it handed to the person, nothing else.

## What it needs

- The `industry` command, with `--repo` the industry's settings directory
  (the clone `MW_SETTINGS_DIR` sits in) and `--state` the millwright's own
  state directory, the one `industry millwright --state` names. Where
  either is missing, say so in the report and stop: never guess a path.
- A full clone of the factory's product (`TEHAS_REPO` in its
  `instance.env`), the millwright's own, never the factory's. Bring it up
  to date with `git fetch --tags origin` before counting; the commands
  themselves never fetch or write to it. There is no internet in the
  workshop's chat to clone or fetch it with, so a session there says "Not in
  the workshop's chat: its sessions have no internet. Run it on a machine of
  yours." and stops.

## One work order

1. **Count.** `industry remanufacture count <factory> --repo <settings>
   --clone <clone> --state <state> --json`. It reads the newest release tag
   (the default branch without one), ranks the modules old and large first,
   and marks with `sent` each module already sent and unchanged since. An
   exit of 78 names a setting, a clone or a record that is wrong: fix that,
   do not work around it, and never delete the record to start again.
2. **Pick.** The first module whose `verdict` is `remanufacture` and that
   has no `sent`, and that `mw-mem observed remanufacture:<module>` does not
   show as handed over. None left: report "nothing to remanufacture" and stop.
   A module ranked `remove` is not remanufactured. Nothing reads it and
   nothing has touched it in a long time: report it for removal in the same
   way (step 5), as a removal finding, never as a work order to bring it up
   to date.
3. **Search first.** `file-issue search <words>` on its own, with the
   module's path and a few words for what it does, and read the result. A
   module already filed, open or closed, by any lens or session, is not
   filed again: record it as sent under that issue (step 6) and pick the
   next.
4. **Read it against today's way.** Read the product's AGENTS.md (or its
   equivalent), then its newest code in modules the count shows were
   touched recently, and a pattern or patent the product names when one
   applies. Then read the module at the commit the count read. Note what is
   old in it: a way of doing something the product no longer uses, what
   the current way is, and the files. Check each point against the code at
   that commit. A point that cannot be shown is dropped, not filed as a
   maybe. A module with nothing old in it still gets one `low` finding
   that says so, for triage to close, and is recorded under it (step 6):
   otherwise it stays on top and every idle pass reads it again.
5. **File one finding.** `file-issue search <words>` again for the title,
   then `file-issue new <component> <severity> <title> <body-file>`, one
   issue for the module. The title starts with `Remanufacture <module>:`
   (or `Remove <module>:` for a removal). The body says:
   - the factory, the module, and the tag or branch and commit read;
   - **behaviour must not change**: the work is done when the module is
     built the current way and does exactly what it did;
   - **tests that pin the current behaviour come first**, in their own
     commit or pull request, then the change, with the product's gate green
     at each step;
   - what is old, what the current way is, each with its files and lines;
   - what is out of scope: new features, fixes of behaviour (filed apart if
     found), other modules.
   Exit 76 means that the person files it: give them the printed text as
   `../millwright/references/tools.md` says, and count the module as handed
   over: `mw-mem observe remanufacture:<module> "handed over at <commit>"`.
   Record it (step 6) once the person gives the issue's number.
   A removal finding instead says why nothing reads the module, when it was
   last touched, and what checks would show it is safe to remove.
6. **Record it.** `industry remanufacture sent <factory> <module>
   <backlog#> --repo <settings> --clone <clone> --state <state>`, with the
   number `file-issue new` printed. It records the module's git tree at the
   commit read, so the next count marks it until a release changes it. Exit
   3 means it was sent before and is unchanged: the search in step 3 missed
   that issue, so say so in the report. Exit 78 means nothing was written:
   fix what it names and record it again.

One work order a pass. The next idle pass counts again and takes the next
module.

## Report

One line per work order: the factory, the module, the tag and commit read,
and the backlog item filed, or "nothing to remanufacture". Findings are
triaged with the rest of the backlog (`../millwright-triage/SKILL.md`).
