# One approval digest a pass

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## One approval digest a pass

What waits for a person's `tehas:ready` is asked once a pass for each
factory, in one message, not one ask an issue: a stream of single asks with
no order is what left 184 issues waiting on 2026-11-04 (#405, #407).

1. Run `scripts/approvals` once, after the pass has fed and shaped what it
   can. It lists at most 5 issues in the order the queue would start them,
   so the owner's first approval is the one that starts first.
2. Send its rows as one block under `What waits:`, one row an issue in the
   report's row shape, with its link and one line of why it waits (a first
   start under `MW_FEED=0`, a requeue after a body change, a refine again),
   and `choices:` with nothing after it: the owner approves on GitHub, so
   there is nothing to press. Then one line: `<waiting> wait for approval,
   <shown> shown, in queue order`.
3. An `approve` row is asked for approval. A `changed` row is not: its body
   changed since a digest listed it, so the approval it would give covers a
   text nobody has read. Read it again this pass, say in its row what
   changed, and shape it if it needs it; the next digest asks for it.
4. Record no `mw-mem ask` for these rows. The digest is asked again each
   pass from the queue as it is, so an issue the owner approved leaves it on
   its own, and an open ask would only say the same thing twice.

The millwright never applies `tehas:ready` for the owner because of a
digest: an approval is still a person's label. Where `scripts/approvals`
exits non-zero, send no digest that pass and say in the report what was
not read.
