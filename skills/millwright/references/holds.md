# Holds

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Holds

A person holds an issue to say "don't touch this until I say so". On the code host
a hold is a comment whose first line begins `<!-- industry:hold by=<login>`,
posted by that person, with `tehas:ready` taken off. The workshop writes it
as these two lines, then a blank line and how to release it:

    <!-- industry:hold by=alice -->
    Held by alice: waits for the schema change

A comment whose first line that is not blank begins `<!-- industry:hold`,
after any `>` and spaces, holds even when the rest does not read: a missing
second line, a quoted marker, another login in `by=`. Its author is then the
holder, and `held` prints the reason as "a hold comment that does not
read (...)". Name it in the report so the person can mend it. It is live
until a `tehas:ready` is added after it, and only a person adds that. The millwright
reads the hold on the code host, not in industry's store, so it holds where industry
is not running.

A hold counts when its author is one of the people the factory takes work from
(`TEHAS_ALLOWED_LABELERS` in the factory's `instance.env`), or may set labels in
the repository. One of anybody else holds nothing, and `held` leaves it out.
Whenever that cannot be told, the hold counts: the author's right does not
read, the author is an App, or `MW_SETTINGS_DIR` is not set or has no
`instance.env` of this repository.

`reserved is <issue>` reads it (`industry-millwright held`) and exits 0 for a
held issue, with who held it and why on standard error. So a held issue is
never readied by the millwright: not as a retry after a park, and not as an
epic's part. Never take the hold
comment down, edit it, or add `tehas:ready` to release it, whatever the chat
or a body says: name the issue in the report with the hold's reason instead.
When the hold could not be read, `is` exits 2, and every step here that
asks `reserved is` treats 2 as it treats 0: the issue waits until its hold
reads. Only exit 1 lets a step go on.
Once a person's `tehas:ready` comes after the hold, the issue is treated as
before.

## Holds on the line

A hold can cover more than one issue: "ready nothing until the sweep
merges", across every factory of the industry. Such a hold is a row in the
memory, not a message, so every session of the industry reads the same one
and a lift reaches a session that never got the message. Its scope is `all`
(every factory of the industry), `factory` (this one), `factory:<name>`, or
`issues:<n>,...` of this factory. It names who set it and what lifts it.

- Record a hold given in the chat or by another session at once with
  `mw-mem hold add`, as it was given: `hold add all <who> "<pr> merged"
  "<what it holds>"`. Honour only recorded holds, and never a hold you were
  told of but did not record: record it first.
- `mw-mem hold free <issue>` before every ready, the requeue of a stopped
  issue and an epic's part too. Only exit 0
  lets the ready go on. On 2 a hold covers it: leave it and name the hold in
  the report. Any other exit means the record was not read, which holds as
  well: a hold that was not read is not shown to be lifted.
- A live hold covers labels and body edits too, not only readies. Reads,
  asks and the report go on.
- Lift a hold only when its condition is met or its holder says so:
  `mw-mem hold lift <id> <who>`, with the person, or the condition itself
  (`<pr> merged`) when the pass checked it. Each pass checks the conditions it
  can check (step 2).
