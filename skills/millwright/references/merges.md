# Stop feeding when the line waits on merges

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Stop feeding when the line waits on merges

A ready label costs nothing to a line that cannot finish what it is given, and
each one becomes another pull request nobody merges. Before labelling anything
in a pass, read the line's merge state once:

1. `factory merges`. It prints three counts and the owner's list:
   - `waiting <n>`: the factory's open pull requests a person has to act on,
     counted by the labels and never by the title. A `HALT: ` title follows the
     labels only as often as `factory titles` runs, so titles would count a
     stale word; a pull request the factory proved fine to merge carries
     `tehas:awaiting-merge` alone, and it waits on the owner too.
   - `merged <n>`: the factory's own pull requests GitHub says it merged in the
     last `MW_MERGE_HOURS` (48 unset). It is GitHub's `mergedAt`, not a cycle's
     own word for how it ended: no outcome string of this system says "merged",
     so the fact is taken from where it is kept. A pull request GitHub lists
     among the merged counts only on that time, and never as a row of the
     owner's list: a merged one keeps its waiting label and gets no refresh to
     clear it.
   - `left <n>`: pull requests whose state was not read. They count nowhere.
2. When `queued` from the sweep is at least 1, `waiting` is at least that many,
   and `merged` is 0, the bottleneck is people's merges, not ready issues: the
   queue cannot clear it, and labelling only parks another pull request. So:
   **label nothing more in that pass.** Report the merge list to the owner
   instead, one row per pull request with its link, `mergeable=yes` first, then
   the states GitHub has not computed and the drafts, then what waits on a
   rebase, so the list is what to merge now. An ask for the merges is not
   needed: the rows are the report's, as a stuck pull request's are.
   `queued 0` is no queue to block: nothing waits behind anything, so the wait
   on merges is not a reason to hold, and labelling is what gives the factory
   work to start.
3. `merges` failed, the merge guard held it or a read of a pull request's
   merge state, or the sweep printed no merge lines at all: the counts are
   not known, so do not label either. A held command answered nothing, so
   its empty output is not "no conflicts" and not "clean". A pass that cannot
   tell a blocked line from a free one is the pass that filled three factories with parked pull
   requests on 2026-11-02. Read `factory merges` again, and if it still fails,
   say in the report what was not read and why, and name the queue as unverified
   rather than feeding it.

The rule holds in both grant modes and both reaches: it only reads GitHub, so
the chat answers it where a factory file read would exit 69. `waiting` is the
factory's own pull requests only, once each: a person's and a takeover branch
are not the line's work. A pass that has already labelled before reading still
reports the list; it just stops there.
