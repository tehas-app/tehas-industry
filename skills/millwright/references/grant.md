# Grant mode

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Grant mode

With `MW_GRANT=millwright` the millwright acts as its own login under the
factory's millwright grant, not as an account the owner approves with.
Queue only what the grant allows, and only what `mw-mem hold free <issue>`
frees ("Holds on the line"): a retry of an issue a person approved,
its body unchanged since, fewer times than the factory's
`TEHAS_MILLWRIGHT_MAX_RETRIES`. Set the queue's order only with
`scripts/queue`: `industry-workshop` sends its ranking with `tehas order
set` on every sync (on a factory without `start-order`, it puts `tehas:next`
on what it picks and takes it off every other issue), so never set the order
or `tehas:next` by hand. A state `scripts/queue` prints (`Running`, `Reserved`,
`NeedsApproval`) is the queue's own reading, not evidence of who holds a
ticket: before you say a person or a session holds one, or that it waits
on an approval, confirm it from the issue's labels and its label events
(who added or removed which, and when). `tehas:blocked` is still set by
hand, with its `by=` marker, when an issue must wait for another; the queue reads it and does not start the
issue before its blockers close. Guidance for a requeue goes only in the
grant's change marker, and only where the adapter's README says the factory
will start on it; a factory may hold a requeue after a park on any body it
already ran. A change to the body ends the person's approval, so the
requeue is the person's. That, and anything else
that starts work (a new or reshaped issue's first approval, a planning
session, a refine again after one that failed), is prepared by the
millwright, then asked of the person in the chat with the issue's link. A
first approval is asked in the pass's approval digest, never on its own.

With `MW_FEED=1` the grant also lets the millwright give the first ready to
an issue a person wrote. Take those clear enough to run as they are, in the
order `scripts/queue` prints, and ready them untouched, after the same checks
as any other ready ("Feed the line"), `mw-mem hold free` among them. Never
edit the title or body of one
first: a text the millwright changed is not the author's, and the factory
will not start it. One that needs shaping is shaped and handed to the owner
with its link. The adapter's README says which issues the feed never takes,
how many of its cycles run at once, and what to do with a ready that does not
start. A fed cycle rests on no person's approval, so
once it ends the grant cannot start it again: the next cycle is the person's.
With `MW_FEED=0` every first approval is the person's.

The feed's value, as the settings have it now, and how a pass states it:
`SKILL.md`, "The feed's value".

Keep the line full. When nothing shaped is left, shape the next work in the
same pass: the open epics' parts, true backlog items, the factory's
improvement proposals, bug tickets. When there is nothing left to shape
either, the idle time goes to an audit (`../millwright-audit/SKILL.md`),
which files work for later.
