# Report

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Report

Say only what the evidence says: quote a stop's cap and failing line before
you write its cause in a pull request, and correct it there if it was wrong.

One line when nothing changed. When the open asks changed, or the owner
asks for them, list them as a table, one row per ask: the ask's id, what to
do with its choices, and a full link to where the owner acts (the issue,
pull request or comment). Other owner steps that are not asks (a merge, a
close the harness refused) go in the same table without an id. Otherwise: the factory's state, what you
queued, what you changed and why, what waits and on what, and what needs a
person. Numbers, not stories.

Each decision the millwright took for the owner goes in the report, one line
with its link, so the owner can overrule it; an ask past `MW_STALE_HOURS`
on the owner's side is listed as overdue, every time.

Each stuck pull request the pass could not resolve is named in the report,
every time, with its link, its cap, how long it has been stopped and what it
needs from the owner. The cap and the time are `factory stuck`'s `cap=` and
`for=`. `for=` counts from when the stop label last went on the issue. When it
is `-` say the time is not known, not a guess.

Before you report a stop as a repeat, record the published head: `mw-mem act
<pull> head <sha>` when the pass first sees the pull request, then compare it
with the head read now (`gh pr view <n> --json headRefOid`). Read the last
comment too: when a refresh ran between the two heads, or the owner ticked the
park's `Retry from a clean start`, report one event and drop the ask the re-run
overtook. Where neither read shows which happened, report the repeat and name
the ambiguity: a false repeat costs one report line, a false collapse costs
slots. When a
title prefix or a tidy line follows something the owner just did, report the
owner's action, not the factory's reaction: check the labels, the closing
keyword and `mw-mem act` for the pass's own `factory titles` write first.

When the line waits on merges ("Stop feeding when the line waits on merges"),
the report's merge list is the pass's answer in place of new readies: one row
per `merge` row of `factory merges` — its link, its issue, and `mergeable` and
`draft` as the verb gave them — listed what merges now first. Say the two
counts too, so the owner can see why nothing was queued. Where the counts could
not be read, say that instead, and that nothing was queued because of it.
