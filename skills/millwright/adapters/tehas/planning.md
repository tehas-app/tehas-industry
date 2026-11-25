# tehas: the planner and cycle findings

How to plan a split or a new issue with `tehas:plan`, and what industry's cycle findings file. Read by `millwright-shape`.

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
a comment that numbers its choices: answer by a reply with the number of one,
or in your own words. The draft ends in **File this plan**; reply with its
number when the draft is what was asked, or reply with what to change. Then
reply with the number of **End this planning session**, change the original
issue into the second half with a `tehas:blocked by=<filed>` marker, and
apply `tehas:ready` to the filed issue: the planner never queues it. A turn
that ends with runner exit 40 (`gate-unavailable`) is the planner's failure:
reply to run it again. A `draft-invalid` (no testable acceptance criteria) is
the body's: the planner reads Deliverables and Acceptance criteria sections,
not a "Done when" list. A session keeps the body it started with, so neither
a reply nor a body edit reaches its next draft: rewrite the body, have the
session ended, and apply `tehas:plan` again for a fresh one. A person who
answers for you replies the same way, or answers through `tehas answer <issue>
option:<k>|update|end --by <login>` (`update` and `end` are **Update this
issue** and **End this planning session**): give them the issue's link and
the choice.

### Before `tehas:plan`: overlap

Run `factory overlap <issue>` before applying `tehas:plan`. Exit 3 means the
body names no path, and the planner has nothing to ground it on: hand the
ticket to the owner to shape instead of spending a planning turn. Proof-run
tickets, whose subject is a run or a record the operator keeps, are the usual
case. Exit 1 is read as the README says (`factory overlap` reads every
backticked path); exit 2 is a failed read, so run it again before planning.

### A turn that exited 2

A plan turn that ends with exit status 2, and neither `gate-unavailable` nor
`draft-invalid`, drafted nothing. Before replying to run it again, check that
the body can be grounded: it names the files it changes, and its subject is
readable in this repository. A body that names no path fails the same way
every turn, so a rerun spends a turn for nothing; hand it to the owner to
shape, as for exit 3 above. #397's planning turn exited 2 twice on
2026-11-04, and the second turn changed nothing, because its body had no
paths to ground.

### Reading a drafted plan

A turn that ends 0 with a draft is not yet buildable. Before advising **File
this plan**, read the draft's residual gap-gate findings and open points, and
check each acceptance criterion against the default branch. Then report
which of them are operator decisions; do not make them. A draft whose open
point is a design choice goes to the owner, who answers by a reply that names
the choice, in words, or through `tehas answer`.

The one exception is a gap whose answer is a fact in this repository that
the planner failed to look up, such as a path that moved or a test that does
not assert what the criterion claims. That is a correction, not a decision:
make it, and say in the pass which corrections you made. The cases of
2026-11-05 are the model: #456's two criteria that together mandated a
`curl` call its own ban list forbade, and #455's criterion citing a test
that asserts no exit code, were both look-ups. Which transport a new tool
should use, and where a key should live, are not: those stay the owner's.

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

## Telling the two parked cases apart

An issue can sit under `tehas:question` with no draft in two different ways, and
they take opposite fixes. Read the session's comments before touching the body.

A turn that **exited 2** drafted nothing: the body gave the planner nothing to
ground. The usual cause is the section rule above, and the usual fix is to rename
the heading, not to rewrite the prose. Then end the session and apply
`tehas:plan` again. Twenty of these were open in tehas-industry at once on
2026-11-05; three (#353, #308, #283) were only ever a heading rename from
planning at all, and had sat that way since they were filed.

A turn that **drafted and parked** (`Drafted plan: ... It has N open points`)
already made the plan, and it is in that comment. Read it, write the answers to
its open points into the body, and apply `tehas:plan` again. Rewriting the body
from scratch here throws away the draft the turn produced, and the next turn
rediscovers what you already knew.

The planner never makes the drafted plan the issue's text, so the body stays the
brief and holds the `Descriptor:` and the Prior context inventory. That message
is not a failure, and editing the body does not become the plan: reply with the
number of **File this plan** on the draft, or reply with what to change.

## Cycle findings

`tehas:improvement` issues in the backlog, filed by industry's engineer
(`industry-engineer`, cycle findings) from the cycles that parked or failed:
it reads each through the factory API (the session list, the session and its
masked console), never the factory's files, and files at most three a pass.
The body ends "Filed by the cycle findings of <factory>". It runs only while
the factory's own improvement loop is held (a limit with plan off), so the
two never file side by side. `industry status` shows each factory's last
pass, and why it held.

`cross-project` on one means its text names another repository of the stack.
Industry's queue holds an issue that carries both labels, and the millwright
starts nothing on it: move it to the repository it is about, or take one label
off, before it can start. The factory's older loop named test files that do
not exist (`test/docs_test.sh`); a docs-only change needs no test.
