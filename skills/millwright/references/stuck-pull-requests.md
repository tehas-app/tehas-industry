# Stuck pull requests

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Stuck pull requests

A cycle that stopped with its pull request open is not in the sweep's
`stopped`: its issue counts as in review. It looks like a draft whose cycle
still runs, so the pass lists these itself. Merging stays the owner's, whatever
is left to do.

1. Read each row's state, whether it is a draft and whether it conflicts, in
   one call per pull request: the adapter names the read and its fields
   (tehas, `parks.md`: `gh pr view <n> --json state,isDraft,mergeable,…`).
   What its verbs already print (`draft=`, `conflict=`, `mergeable=`) needs no
   second read.
   Read the state first: one GitHub says finished takes the row off the board,
   and a `mergeable` it has not computed on a finished pull request means
   nothing. A state that was not read is not a state: say so in the report and
   leave the row on the board, and read no `mergeable` for it. A `left` line
   from `factory stuck` is such a row: its state stays
   unknown, so it is never taken off the board.
   `factory titles`. It brings the titles to the rule in the adapter's README.
   This is the only way the millwright changes a title. A `failed` line goes
   in the report and holds nothing up. Exit 3: the factory's `tehas api` was
   not read, so nothing was written; say so in the report.
2. `factory stuck`. For each `stuck` line, most recent first:
   - If `reserved is <issue>` exits 0 or 2, leave it and name it in the
     report. On 2 the hold was not read: it waits for a pass where it reads.
   - Find its cap in the adapter's `parks.md` ("Stuck pull requests") and do
     what that says is the millwright's, within what "Feed the line" says of
     drafts. Where `parks.md` has a row for it, that row comes first; with no
     cap (`cap=-`) or a cause none of it covers, use `millwright-diagnose`.
   - A draft with no cap whose cycle has ended (tehas: status `running` or
     `handoff`, `needs-human-attention` on the pull request) is a stalled draft, not a stopped run: do
     what the adapter's row for it says, never a retry while it is open, and
     name it once in the report with its link and what it needs.
   - What only the owner can do stays stuck and goes in the report. Record the
     question with `mw-mem ask add <issue> ... --pr <n>` the first time, so
     the deck drops it once the pull request merges. On a later pass, re-read
     the pull request before the ask is named again, as "Unstick a stopped
     run" step 4 says: a moved source gets a corrected ask, not a repeat.
     Record the case as in "Unstick a stopped run".

A `left` line names a pull request whose state was not read: its title stays
as it is. Say so in the report if it stays that way.
