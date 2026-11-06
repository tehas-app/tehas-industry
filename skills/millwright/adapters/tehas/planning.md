# tehas: the planner and the improvement loop

How to plan a split or a new issue with `tehas:plan`, and what the improvement loop files. Read by `millwright-shape`.

## Planning a split or a new issue

The planner takes the issue body's Deliverables as the spec, wherever they
sit: a request appended after them, put above them, or sent as a reply does
not narrow it (#508 and #725 drafted the whole issue five times). So make the
body the issue to file and nothing else: for a split, the first half only,
with the full earlier text left to the edit history. Name what the planner
cannot find in this repository (a pi-rukas document's fields, a store
verb's answer shape). Validated: #725's body, rewritten to the Rust half
only with a one-line note that the rest is in the edit history, drew the
first draft that matched (2026-10-26). Do this from the start of every split;
do not try a request section or a reply first. Take off `needs-human-attention`,
`tehas:question` and `tehas:ready`, and apply `tehas:plan`. One planning turn
runs at a time; a turn can take up to `TEHAS_PLAN_TIMEOUT`. Each turn ends in
a comment with boxes: answer by ticking one or by a reply. The draft ends in
**File this plan**; tick it when the draft is what was asked, or reply with
what to change. Then tick **End this planning session**, change the original
issue into the second half with a `tehas:blocked by=<filed>` marker, and
apply `tehas:ready` to the filed issue: the planner never queues it. A turn
that ends with runner exit 40 (`gate-unavailable`) is the planner's failure:
reply to run it again. A `draft-invalid` (no testable acceptance criteria) is
the body's: the planner reads Deliverables and Acceptance criteria sections,
not a "Done when" list. A session keeps the body it started with, so neither
a reply nor a body edit reaches its next draft: rewrite the body, have the
session ended, and apply `tehas:plan` again for a fresh one. Ticking a box edits the bot's
comment, which auto mode has refused: if it does, give the owner the issue's
link and which box to tick.

### A refine turn that failed

A person's `tehas:refine` runs the same planning session with the refine
brief (README, "A person's refine"). A turn of it that fails is read as a
`tehas:plan` turn above: exit 40 (`gate-unavailable`) is the planner's,
`draft-invalid` is the body's, and an exit 2 with neither is read from
the bot's last comments (tehas#1318 diagnoses those). The millwright does not apply `tehas:refine`
again itself: outside an epic made ready its label starts nothing. Write
what failed and the one step that moves it, then ask the owner in the chat
with the issue's link: reply to rerun the turn, apply `tehas:refine` again
as it is, or rewrite the body and apply it again. A refine that filed is
over: read the filed issue and apply `tehas:ready` to it; the original
waits with `tehas:refined` for its next part, or closes as `tehas:replaced`.

Plan only what needs a split or a design. A body that already has
Deliverables with paths and Acceptance criteria is a cycle's issue as it is:
the planner calls it a duplicate of itself. Label it `tehas:ready` instead.

## The improvement loop's proposals

`tehas:improvement` issues, filed by the bot from its reading of cycle logs.
`cross-project` on one means the fix has a pi-rukas half: that goes to the
owner, and the pi-rukas half to the backlog. Their checks have named
`test/docs_test.sh`, which does not exist; a docs-only change needs no test.
