# Unstick a stopped run

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Unstick a stopped run

1. `factory park-evidence <issue>`. Read the disk it shows first, then the
   cap and the failing checks. It does not read the run's branch or its
   uncommitted work: where a step needs them, take the branch out as the
   factory's manual says (Troubleshooting, "Taking work out of a kept workspace"), or leave the case to a person. A cap is the factory's guess; the failing check is the fact. Read every
   failing line yourself: a summary or a narrow grep misses the second one. If
   it says a person took the issue out of the queue since the run ended
   (another session's hand build, a hold), leave it and add it to the
   reserved issues.
2. `mw-mem recall <cap>`. Read the lessons in scope and how each action ended
   for this cap before. A lesson scoped to this factory beats one scoped to
   one of its traits, which beats one scoped to the industry, which beats a
   global one. Recall first prints the settings it read, such as
   `MW_REACH=mcp (the environment)`; when you act on one, state its value and
   that source. A lesson written under another value is left out.
3. Find the real cause. The adapter's `parks.md` lists the causes seen per
   cap, and its `causes.md` says how to tell them apart. Check the claim against the code on the
   default branch; run the code when the claim is about behaviour. When the
   cause is none of the known ones, the park names no failing line, or CI is
   green where the factory says red, use `millwright-diagnose`. Then run
   `millwright-brainstorm`'s Verify on the issue, on this first stop: it
   finds what else in the body will stop the next run, and settles the
   questions it raises on the safe side instead of waiting for the owner.
4. If `reserved is <issue>` exits 0 or 2, stop here: record the case and name
   the issue in the report for a person. On 2 the hold was not read, so the
   issue waits for a pass where it reads. Where `parks.md` section 1 names no
   fix in the body for the cap and none of the branches below covers it, read,
   record and ask. A re-run the park offers is the owner's answer (the adapter
   names it; tehas: a reply to the park comment with the word of one of its
   retries, or `tehas answer`), never a step the pass takes. The stuck-pull-request rows of `parks.md` are not body fixes:
   they are read by "Stuck pull requests", not here. Otherwise decide one of:
   - **The change is done and the failure is outside it: ask the factory
     to finish it.** Outside means one of:
     - the failing files are not in the branch's diffstat, and the same
       tests pass on the default branch;
     - the cap is `review-incomplete`, with lanes timed out or `ENOSPC`;
     - the cap is `child-timeout:develop`, with a commit on the branch;
     - CI is red only on one runner.

     A failing test in the change's own files is not outside: change the
     issue instead. Never push to the run's own branch, and never move the
     work out of the factory's files yourself: the factory opens the pull
     request. This path is for a cycle with no pull request: when the issue
     already has an open one, including the draft `review-incomplete`
     leaves, it does not apply and "Feed the line" decides.

     Ask only on a factory whose API lists the feature for it: the
     adapter's marked comment with the reason, by the rule above for
     outside, then its label (tehas: "Asking the factory to finish"). A
     check you cannot make, such as a local run the chat cannot do, is not
     met: hand the issue to the owner with its link instead. The factory
     answers with a draft or with why it refused; from a draft "Feed the
     line" and "Stuck pull requests" decide, as for any draft.
   - **Change the issue** so the next run does something different, then
     queue it. Where it goes depends on the change:
     - Guidance only, the same work run differently (no tests in explore,
       run only the named tests, commit early), may go in a comment, but
       only where the adapter says a comment reaches the run and the
       factory will start it. Elsewhere it is a resume note in the body.
     - A change of scope, of a fact or of a deliverable goes in the body,
       corrected in place. The planner and the run's intent check read the
       body as the spec and park on a note that contradicts it.
     - After two rounds the body becomes one short spec, and two runs' work
       is split (`millwright-shape` says how to write each).
   - **Wait** for something else to land (a fix to the default branch, a
     blocker): block the issue on it the way the adapter says.
   - **Retry** unchanged only when the cause was outside the work and is gone
     (an outage, a flake whose fix has merged). Say so in one line.
   - **Leave it to a person**: only what `millwright-brainstorm`'s "Settle
     the asks" keeps for the owner (a hard rule, a protected path, a schema
     or public interface, behaviour users rely on, security), or the same
     stop twice after a decision of yours. Record the question with
     `mw-mem ask add <issue> "<question>" "<choice> | <choice>"`, with
     `--pr <n>` when it is about a pull request, so its merge retires it: the
     question one way a person can answer it, and the choices as few as the
     work allows, four at the most, each a thing the pass can then do. The
     chat turns those choices into buttons, so a question and each choice are
     read off a button: a short line, plain words, no `<`, `>`, backtick or
     backslash, and the pass's own pick named in a choice's text when it has
     one ("Pause (my pick) | Keep polling"). A question or a choice may not
     hold a tab, which separates the fields of `ask open`. Report the open
     asks in the shape the page reads (the chat's own rules say it), or the
     wait is seen only as prose nobody presses. When the owner answers,
     `mw-mem ask answer <id> "<answer>"` and act on it. `ask add` refuses an
     ask on a CLOSED issue: the work is done, so there is nothing to ask.
     Before naming an open ask to the owner again, re-read it against the
     page it is about: the issue, the pull request, the park. When its
     source has moved (a new head, a new park, a merged blocker, a changed
     body), restate it with what moved (`ask restate <id> "<question>"
     "<choices>"`), never the same question again. A restatement is not an
     answer: `ask answer` refuses one, since it would take the decision off
     the deck while the owner has decided nothing. When the move ended the
     decision (the issue closed, the pull request merged), answer it with
     that (`ask answer <id> "moot: <what moved>"`).
5. Record it: `mw-mem case add <issue> <cap> "<real cause>" "<action>" "<evidence>"`,
   and `mw-mem act` for each change you made, one short line each (see
   "Actions as data" in `references/learning.md`). A lesson that held again gets
   `mw-mem lesson seen <id|topic> <case>` (check the lesson it prints). A new
   pattern gets `mw-mem lesson add`
   (see `references/learning.md` for scope).

Never queue an issue again after the same stop with nothing new for the run
to read: the same body, and no new guidance where a comment reaches it. Two
identical stops waste two slots.
