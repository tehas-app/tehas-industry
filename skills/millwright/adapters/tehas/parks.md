# Stops seen on tehas factories

Source: the millwright's field log for the tehas-tehas
factory (repo `tehas-app/tehas-factory`). Issue numbers are evidence from that log.
"(once)" means the log shows that cause one time. Where the log names no cap,
the row says "cap not named".

A cycle sees only the issue title and body. Fixes go in the body. Then remove
and re-add `tehas:ready` so a label event approves the new body.

## 1. Park causes

| cap | real causes seen | how to tell which one | what fixed it in the body, or what to wait for | outcome after requeue |
| --- | --- | --- | --- | --- |
| verify-failed (`:develop`) | (a) A test outside the issue pins a list the change extends: `test/cli_test.sh:241` pins tehasbot's command list (#507) (once). (b) Fence breach: the cycle edited a doc page not in any deliverable's paths, `host/docs/agents.md` (#578) (once). (c) Apostrophe in a comment inside a single-quoted `t_stub` body (#574, #645). (d) The new check refuses an existing fixture: the ELF check refused text-file programs in `install_release_test.sh` (#634) (once). (e) Stale base: a test failed that passes on current main, because the base predated the fixing merges (#595 on `improve_run_test.sh`) (once). (f) Over-built stub tripping shellcheck SC2016 (#681) (once). (g) Known flake: `status_events` analytics case (#681) (once). (h) Host env leak suspected (#681, after the instance.env incident) (once). | `grep FAILED:` in the run log `~/tehas/logs/work-<N>-<stamp>.jsonl*`. Run the failing test on current main. Diff the cycle's branch for files outside paths. | (a) Name the test that pins the list; add it to paths (#507). (b) Add the doc path to the deliverable, in place (#578). (c) Note: no apostrophes in comments inside single-quoted stub bodies. (d) Add a deliverable: give the fixture an ELF header and check with `cmp` (#634). (e) One-line note: base was stale, requeue (#595). (f) File-level disable, simple numbered-answer stub, about 100 lines (#681). (g) Name the fixing PR (#705) and keep the branch (#681). | #507: draft PR #538, merged, then reverted by #557 (main went red). #578: PR #597 merged. #574: parked again (push-refused), then PR #662. #645: parked again twice, landed by the owner as PR #667. #595: closed by PR #619. #634, #681: not recorded. |
| verify-baseline-red:branch | (a) Main really red: 8f02d80 dropped `## Unreleased` (#439, #518); #538 merged with a failing `test/review_test.sh`, base 6a7104c (#170, #542). (b) Host env leaks into tests: `sandbox_build_test.sh` and `setup_test.sh` read the host's exported `TEHAS_*` and `PI_RUKAS_FOLLOW` (#353, #650 on 028079f; #687 on f496261). (c) A single test fails only in the host gate while CI is green on the same base: `test/cycle_record_test.sh` (#439 at 1ee23bd) (once). (d) A load-sensitive test fails inside the full gate and passes alone: `test/cycle_stop_test.sh` hangup case parked #686 #687 #688 on 68f1586, and the park named no line; `test/dispatch_sweep_test.sh` quiet-cycle case parked #650 and #681 in develop (twice). | Check main's CI on the base SHA first. If green, grep `FAILED:` in the run log; "no assertion extracted" means the run log will not say. Run the gate on the base on the host, then again under `env -i` with a scratch HOME. If the second passes, the host env leaks. Other cycles that passed base-health on the same base (#681, #685) point to a host-only, load- or env-dependent failure. | (a) Hold unstarted work until main is green, then requeue with a one-line note. (b) Wait for the fix: #712 (`test/lib.sh` unsets `TEHAS_*`, `PI_RUKAS_*`, `GH_TOKEN` on load). Mark `tehas:blocked by=712` in a comment. (c) Owner chose to land the cycle's commit by hand. | #518: PR #540 merged. #170: PR #569 merged. #542: PR #560 merged. #353: one-line note, then PR #713 merged. #650, #687: waiting on #712. #439: landed by hand as PR #590 (fourth park). |
| fix-pass-park | (a) The fix used a tool the rules forbid (a `fuser`/`lsof` detector; AGENTS.md rule 6 allows only bash, git, jq, shellcheck), and 14 loaded runs never reproduced the flake (#524) (once). (b) The cycle added a new test file outside paths, `test/shim_writes_test.sh` (#650) (once). | Read the park comment and the cycle's diff on the local branch `feature/issue-<N>-...` in `~/tehas/work/tehas-<N>`. | (a) Body replaced with one short spec: find the lock holder with a bash `/proc` scan, close fd 7 for the child in `libexec/update` or `install.sh` (#524). (b) Add the new file to paths (#650). | #524: the cycle's `7>&-` fix landed by hand with a regression test as PR #561. #650: parked again (baseline-red). |
| child-timeout:explore | (a) Explore ran a slow test to reproduce (#647, 40 min) or spawned about 2000 loops (#610, 12055 forks refused). (b) The body carried four rounds of contradictory notes (#413) (once). | Run log: what explore executed and for how long. Count resume-note sections in the body. | (a) Note "do not reproduce; read lines 93-104" (#647), "do not reproduce, sequential test" (#610). (b) Replace the body with one short spec (#413). | #647: PR #661 merged. #413: PR #526 merged. #610: parked again (develop-incomplete-deliverables), closed because the owner fixed it on main. |
| child-timeout:develop | (a) Too wide for the 90-min develop bound: #545 (76M tokens), #483 (schema change risk), #413 (once each). (b) Premise in the body was wrong, so develop chased a non-cause (#500, 114 min) (once). (c) Needed a people-only gate change (`scripts/verify.sh`) (#412, 218 min) (once). | Count deliverables and files. Run the code to check the body's claims. Check whether a deliverable touches a people-only path. | (a) Narrow to one behaviour, split the rest into a chained issue (#545 to `migrate --backup`, rest to #595; #483 to `state/sizes.jsonl`, report to #518). (b) Replace the body with the likely real cause and a lighter test loop (#500). (c) Leave for the owner. | #545: silently skipped (label not re-added), then intent-park, then PR #599 merged. #483: draft PR #522 merged. #500: parked again (dirty root), then PR #527 merged. #412: left for the owner. |
| child-timeout:adversarial | The adversarial gate's reviewer outlived its own per-child bound, `PI_ENSEMBLE_ADVERSARIAL_BOUND_MS` (pi-rukas default 30 min; no factory sets it). It is not the review wall clock: raising `PI_ENSEMBLE_REVIEW_WALL_CLOCK_MS` to 3 h did not change it. Six cycles on 2026-11-02 and 11-03 on two factories: tehas-industry #281 (99 min), #297 (307 min), #303 (110 min, 310M tokens, one adversarial round, ISSUES_FOUND), #304 (87 min); tehas-lab #72 (83 min), #73 (two review rounds). | The park names the cap, cause `self-killed:child-bound`, role `adversarial-loop` and last step `adversarial`. Its `override:` line names the develop, explore and lens bounds; none of them moves this one (`causes.md`, step 8). Then look for a pull request from the cycle's branch (`gh pr list --head <branch> --state all`) and read its review findings. | Not a body fix. A pull request open from the branch: Nothing. The issue is in review; never relabel it (section 6). None: the pass does not retry; the report asks the owner to answer `retry` once (a reply to the park comment, or `tehas answer <issue> retry --by <login>`), and, if it parks on this cap again, names `PI_ENSEMBLE_ADVERSARIAL_BOUND_MS` as the value to raise in the factory's settings, or a split. | As read 2026-11-06. tehas-industry #281 and #297 left draft PRs #340 and #342; the owner merged both 2026-11-03. tehas-lab #73: PR #117 merged. tehas-lab #72: open, no PR from its branch (PR #113 is another issue's). tehas-industry #303: open, no PR, not requeued. tehas-industry #304: open, no PR; requeued, then parked on other caps (`verify-failed:develop`, the sandbox's missing `sqlite3`, then `child-timeout:develop`). |
| plan-spec-mismatch | (a) A path pattern or a wrong test file in "Done when" (#441, #413). (b) A deliverable offered two doc pages with "or"; the spec required both (#635) (once). Upstream: a pi-rukas planner bug (pi-rukas#1681). | Read the deliverables' path lists for patterns, "or" and test files that do not exist. | Name exact files. Fix wrong lines in place, not only in an appended note (#441). Name one file: `tools.md:2883` (#635). | #635: draft PR #653 merged. #441: parked again (intent-park), then draft PR #473 (merge not recorded). #413: see explore row. |
| develop-incomplete-deliverables | (a) A deliverable was already on main (#610) (once). (b) A conditional deliverable ("if X, fix Y instead") that the planner made mandatory (lesson recorded 2026-10-22 beside #524; issue not named). | `git log` main for the deliverable's code before requeueing. Search the body for "if". | Remove done deliverables, or close the issue. Never write a conditional deliverable. | #610: closed. |
| push-refused:commit-pr | A stale remote branch `feature/issue-574-...` (64de81f, pushed by the suspended bot account, no PR) blocked the push (#574) (once). | `git ls-remote` for `feature/issue-<N>-*`; check its author and whether a PR exists. | Wait for the owner to delete the branch (the auto-mode classifier refused it), then requeue with a "rebuild" note. | #574: PR #662 merged. |
| intent-park | (a) A wrong fact in the original body that a later note corrected; the intent check reads the whole body (#441: wrong test file in Done-when). (b) A decision about code that was false: zip budget (#532), "init makes a schema-0 db" (#545, "underspecified"). (c) too-large: depends on files an unlanded issue creates (#414 on #316) (once). (d) too-large: stale part already done, a people-only path (`.pi/smoke-cmd`), and an upstream contract mismatch (#539) (once). | Re-read the whole body against main at file:line. Run the code. Check whether named files exist. | (a) Correct the line in place. (b) Correct the claim; narrow to the part that is true (#532 to the image-kind fix). (c) Hold with `tehas:blocked by=316` in a comment. (d) Replace the body with one spec (#539). | #532: PR #551 merged. #545: PR #599 merged. #441: draft PR #473. #539: shipped (its `FAILED:` marker is in CI by 2026-10-23). #414: held. |
| lens-review-timeout | The six-lens review plus one fix round filled pi-rukas's 90-min review wall clock; PRs stayed drafts (#453 #454 #457 #379 #416 #471). | Draft PR exists; park names the lens cap. | Not a body fix. PR #479 raised `PI_ENSEMBLE_REVIEW_WALL_CLOCK_MS` to 3 h (owner's setting). Size issues to one behaviour change. | Draft PRs: #454 to #477, #507 to #538. #379 requeued once (environment cap), later draft PR #448. |
| lens-fix-* (timeout, abort, reposition) | Fix round timed out or aborted, often with OOM kills (#409 to draft #445; #144 to #580; #613 to #625, 2 OOM kills; #606 #595 #613 on pi-rukas v0.14.8). `lens-fix-reposition` handoff left a ready PR (#249 to #581). | Look for an open PR from the cycle's branch. | Nothing. The issue is in review; never relabel it. | #580, #581 merged. #445 left for the owner. |
| fence (cap not named) | The cycle touched a file outside paths: a shared test helper `test/dispatch_lib.sh` (#541); `libexec/github-token` to work around step ordering (#645, third park). | Diff the cycle's branch against the deliverables' paths. | List the shared helper beside its test file (#541). Consolidate notes: do the work in setup's own shell, write key and `instance.env` before shim steps, no edits to `github-token` or `test/lib.sh` (#645). | #541: PR #552 merged. #645: owner stopped the cycle and landed PR #667. |
| dirty repo root (cap not named) | The agent wrote in the root checkout: edited `tests.rs` there (#500); scratch file `t` containing `gate=180` (#353); scratch files committed (#664). | `git status` in `~/tehas/work/tehas-<N>` and on the branch. | Remove the file, add a note, requeue. | #500: PR #527. #353: parked again (baseline-red), then PR #713. #664: not recorded. |
| update lock flake (cap not named) | `update_test.sh` failed "another update is running": a case left `state/update.lock` held (#500, #413, #439); `install.sh` takes the lock and its children inherit it (#96 at `update_test.sh:814`, on a base with #561). | `grep FAILED:` for `update_test.sh`. | Hold with `tehas:blocked by=524`, then `by=582` (bounded `flock -w`). | #96: closed after #582. #439: landed by hand. |
| empty diff (cap not named) | Developer made no change (#352) (once). | Empty diff on the cycle branch. | One-line note, requeue. | PR #666 merged. |
| protected path (cap not named) | The issue required `.github/` edits, which pi-rukas refuses without `--allow-protected` (#457) (once). | Paths list includes `.github/`, `.pi/`, `CODEOWNERS` or `agents.json`. | Narrow to the script, test and doc; a person writes the workflow. | Draft PR #474. |
| owner-labelled, never shaped (cap not named) | Grew into a new `libexec/memory`, a changed mount in `lib/sandbox.sh` (rule 4) and the Dockerfile; 200M tokens (#504) (once). | Diff scope against AGENTS.md hard rules. | Not requeued. Likely cause commented; decision left to the owner. | Abandoned to the owner. |
| refused start (no cap, no step) | The factory refused the start before any step ran: the approval carried a label it cannot run, `tehas:lean` for the lean driver (tehas-industry #37, 2026-11-01 21:27Z) (once). A setting the factory lacks ends the same way. | The run ends `rc=78 outcome=refused minutes=0 pr=none`, with no step, and the park marker has `step=` and `kind=` empty. The sweep's line is `stopped <n> <time> refused`. The cause is only in the park comment's text, "Tehas started no cycle: ...". `factory stuck` does not list it: there is no pull request. | Not a body fix. The fix is on the issue's labels or the factory's settings, which the park comment names. Name the refused cause to the owner and do not answer a retry while the cause stands: no work started, so both retries rerun the same refusal. | #37: `tehas:lean` was taken off 8 min later and the retry ran on classic at 21:35Z, then parked on plan-spec-mismatch. |

Not seen in the log: `review-incomplete`, `deadline`.

## 2. Diagnosis steps that worked

Try in this order.

1. Check main's CI on the cycle's base SHA. If main is red, the park is true
   and the fix is to hold the line, not edit the body.
2. `ssh ... tehas-tehas 'source ~/tehas/env.sh; ~/tehas/bin/tehas status'`
   and `~/tehas/logs/dispatch.log` (`start #N`, `done #N ... pr=`,
   `wait #N`, `skip #N: ...`). Silent skips show here only. The line
   `skip <n>: the fixer's answer runs no turn: its reply does not start with
   <!-- tehas:millwright issue=<n> action=answer -->`
   starts nothing and harms nothing: do not post a second plain comment,
   and do not treat the line as a failure.
3. `grep FAILED: ~/tehas/logs/work-<N>-<stamp>.jsonl*`. The gate prints
   `FAILED: <file>: <case>` since #539. Trust this over a "baseline red"
   verdict.
4. Run the failing test on current main. A pass means a stale base (#595) or
   a host-only failure.
5. Look in the parked workspace `~/tehas/work/tehas-<N>`: `git status` for
   dirty files, `git diff` of the local branch `feature/issue-<N>-...` for
   files outside the paths, an empty diff, or a committed scratch file.
6. Diff the cycle's changed files against every deliverable's path list.
   Missing doc pages and shared test helpers show up here.
7. Run the code to check each claim in the body before writing a decision
   (#532, #545, #500 each parked on a false claim).
8. `git log` main for each deliverable. A deliverable already on main parks
   develop (#610). Look in `docs/specs/` for a newer spec.
9. For a baseline-red with a green CI: run the gate on that base on the host
   in a scratch directory (`~/tehas/tmp/base-<sha>`, log to a file), then
   again under `env -i` with a scratch HOME. A pass under `env -i` means the
   host's exported settings leak into tests (#712). Never run tests in the
   factory's own environment (see incident 15).
10. Compare with other cycles on the same base: if some passed base-health,
    the failure is load- or env-dependent.
11. `git ls-remote origin 'feature/issue-<N>-*'` for a push-refused park.
12. Planning sessions: `~/tehas/state/plan-<N>.json` and
    `~/tehas/logs/plan-<N>-*.json`.
13. Per-version outcomes every 6 h with the era script
    (`scripts/factory eras`).

## 3. Traps in the issue body

- **Apostrophe in a comment inside a single-quoted `t_stub` body.** It closes
  the quote. #574, #645 (the #626 trap).
- **"or" between paths.** The spec makes both mandatory, the plan parks
  plan-spec-mismatch. #635.
- **Path patterns** (`test/plan_*_test.sh`) and **wrong test files** in Done
  when. No plan can declare them. #441, #413.
- **Wrong fact left in place, corrected only in an appended note.** The intent
  check reads the whole body. #441.
- **Conditional deliverable** ("if X, fix Y instead"). The planner makes it
  mandatory. Lesson recorded 2026-10-22 (#524 context).
- **Unnamed doc page.** A page that documents the changed thing is fenced out
  unless named. #578 (`host/docs/agents.md`).
- **Unnamed shared test helper.** List `test/dispatch_lib.sh`,
  `test/update_lib.sh` beside the test file. #541.
- **New test file not in paths.** #650.
- **False claim about the code** (a "decision" not checked by running it).
  #532 (zip budget), #545 (init schema), #500 (cause of SQLITE_BUSY).
- **Too many rounds of notes.** Four rounds ran explore out of time. Replace
  the body with one short spec after two or three. #413, #539, #352, #353.
- **Too wide for one PR.** Several deliverables across files time out develop
  or the review loop. #545, #483, #413.
- **Inviting reproduction of a race.** Explore runs it. Say "do not
  reproduce" when the cause is known. #610, #647.
- **Deliverable already on main.** #610.
- **Depends on files an unlanded issue creates.** #414 (on #316).
- **Protected or people-only paths** (`.github/`, `.pi/`, `scripts/verify.sh`).
  #457, #539 (`.pi/smoke-cmd`), #412.
- **`tehas:blocked by=` marker in the body.** The dispatcher reads it only
  from a comment by an account in `TEHAS_ALLOWED_LABELERS` or by the
  millwright's app (industry's, `TEHAS_MILLWRIGHT_LOGIN`); a body-only
  marker holds forever, and so does one from any other account.
  #582, #96, #414 needed comment markers. A native "blocked by" link to an
  open issue holds too, and the queue shows it.
- **Re-adding a label the issue already has.** No label event, so the edited
  body is never approved; the issue is skipped silently. #545.
- **A host note edited the approved body.** Refresh dropped it: "its text is
  not the text the labeller approved". #41.

## 4. Factory-level incidents

| incident | detected by | resolved by | rule |
| --- | --- | --- | --- |
| 1. v0.7.26 cap drop (#380) killed every container in the entrypoint's `setpriv` (2026-10-19) | All cycles died at start | Factory paused; PR #421 runs containers with `--user uid:gid`; v0.7.27 deployed; #40 #52 #110 relabelled | A cap change needs one real cycle before release |
| 2. Plan test race broke tag-release twice | Release job failed | PR #423 (#422) | Release gates flake under load too |
| 3. Host reboot (2026-10-20 ~13:15) | Four running cycles gone | Requeued #434 #315 #379 #408 | After an outage, requeue what was running |
| 4. Repo moved tehas-org to tehas-app | Dispatcher failed closed every poll; the issue list read on the old name returned `[]` silently | Owner changed host settings; `tehas labels` recreated missing labels (`tehas:refreshing`) | After a move, use the new name and recreate labels |
| 5. Refresh could never start | Failed marks; the pull request edit needs `read:org`, the token had only `repo`; failed starts counted toward `TEHAS_REFRESH_MAX` (#41, #248) | #471 (REST labels endpoint, failed starts not counted) | A failed start must not burn a retry |
| 6. Deploy stopped running cycles (2026-10-20 ~19:40) | #453 #315 #434 #413 stopped | Requeued | Deploys interrupt cycles |
| 7. Disk full (2026-10-20 ~21:30): build cache 41G, images 77G | Disk alerts | Space freed; later #534 (disk-free hold) and #574 (cleaner) | Hold starts below a free-space floor; `millwright-disk` watches it |
| 8. Review wall clock too short | Most cycles ended lens-review/lens-fix timeouts with drafts | PR #479: 3 h | Size issues to one behaviour change |
| 9. Model main endpoint down (2026-10-20 16:27-19:30) | Cycles on backup endpoint | Came back by itself | Keep a backup endpoint |
| 10. Red main (2026-10-22): 8f02d80 dropped `## Unreleased` (fixed 5d9bc7b); #538 merged with failing `review_test.sh` (reverted by #557); #579 shellcheck (fixed by #587) | Baseline-red parks; main CI | Hold unstarted work by removing `tehas:ready`; requeue parked ones with a one-line note after green | A red main parks every cycle; hold the line |
| 11. `tehas:question` silently blocks refine and plan | Refine never started on #410 #353 #352 | Label removed by hand; #541 | Silent filters exist; read `dispatch.log` |
| 12. Refine flagged each issue as a duplicate of itself (pi-rukas v0.14.3) | Sessions stopped at turn 1 and 2 | #542 | Answering in a comment does not help |
| 13. Main force-pushed (2026-10-22 22:24Z) | `dispatch.log` WARN: host checkout cannot fast-forward | Ready held on #578 #582; owner reset the host checkout; PRs #580-#585 rebased | Check the host checkout follows origin/main |
| 14. Bot account suspended (2026-10-24 06:16Z) | Every poll failed the repository read; 403 "account was suspended" | Owner paused; GitHub App (#639; #640-#644; v0.10.6); hidden PR #624 reopened as #646; stale branch blocked #574 | A machine user is a single point of failure; its PRs, comments and branches vanish but still claim names |
| 15. pi-rukas moved tag v0.14.8 to a commit with no published image | `tehas update` could not find the image | `PI_RUKAS_FOLLOW=commit:3f17806` pin in `instance.env` | Remove the pin when the image exists |
| 16. Host env leaked into tests | Baseline-red on bases green in CI (#353, #650, #687); gate passes under `env -i` | #712 | Tests must unset `TEHAS_*`, `PI_RUKAS_*`, `GH_TOKEN` |
| 17. Live `instance.env` broken by a manager's test run (2026-10-24 22:22Z) | Dispatcher failed closed: "no product checkout at repos/widget" | Owner restored from backup; factory down 22:22Z-07:18Z | Never run tests in a factory host's environment; use `env -i` and a scratch HOME |
| 18. Update lock flake | `update_test.sh` "another update is running" across #500 #413 #439 #96 | #561 (#524), #582 (bounded `flock -w`) | One flaky test parks many unrelated cycles |
| 19. CI runner without cargo | "cargo is not installed" CI failures | Fixed the runner's `.path` | Check runner PATH after changes |
| 20. Limit 0 "draining" before v0.12.0 | `tehas status` | Cleared after release | Requeued work waits, it is not lost |

## 5. Requeue outcomes

- #41: second notes (zcount, raw zip names) → PR #431 merged.
- #408: note to record the image id that ran → shipped.
- #518: one-line note after red-main park → PR #540 merged.
- #170: requeued after red base 6a7104c → PR #569 merged.
- #542: requeued after red base 6a7104c → PR #560 merged.
- #532: narrowed to image-kind fix after intent-park → PR #551 merged.
- #541: added `test/dispatch_lib.sh` to paths → PR #552 merged.
- #578: added `host/docs/agents.md` → PR #597 merged.
- #647: "do not reproduce, read lines 93-104" → PR #661 merged.
- #483: narrowed after develop timeout → draft PR #522 merged.
- #595: stale-base note → closed by PR #619.
- #96: requeued after #582 → closed.
- #413: narrowed (develop timeout), then body replaced (explore timeout) → PR #526 merged.
- #500: body replaced (develop timeout), then notes on dirty root and lock → PR #527 merged.
- #545: narrowed (develop timeout); skipped by label trap; corrected claim (intent-park) → PR #599 merged.
- #574: stub apostrophe note; push-refused; branch deleted, rebuild note → PR #662 merged.
- #352: one spec; empty diff; one-line note → PR #666 merged.
- #353: one spec; scratch file removed; baseline-red note → PR #713 merged.
- #507: notes (git identity, install file list); round 2 (`cli_test.sh:241`) → draft PR #538 merged, then reverted by #557.
- #635: "or" removed, one doc page → draft PR #653 merged.
- #524: body replaced after fix-pass-park → cycle's fix landed by hand (PR #561).
- #439: four parks (shellcheck, red main, lock, host-only test) → landed by hand (PR #590).
- #645: three rounds of notes → owner stopped the cycle, landed PR #667.
- #539: body replaced after intent-park → shipped (PR number after rebase not recorded).
- #441: exact files; intent-park; line fixed in place → draft PR #473 (merge not recorded).
- #457: narrowed off `.github/` → draft PR #474 (merge not recorded).
- #610: "do not reproduce" → develop-incomplete-deliverables; closed (fixed on main by the owner).
- #650: path added after fix-pass-park → baseline-red; waits on #712.
- #681: SC2016 notes → verify-failed on a flake; second note → not recorded.
- #687: baseline-red → waits on #712.
- #634, #664, #315 (four rounds), #379, #454, #453, #434: outcome not recorded.

Counts from the entries above (approximate; requeues counted per park):
shipped after 1 requeue: 13 (#41 #408 #518 #170 #542 #532 #541 #578 #647
#483 #595 #96 #635); shipped after 2 or more: 7 (#413 #500 #545 #574 #352
#353, and #507, which was reverted); landed by hand after cycles: 3 (#524
#439 #645); abandoned or left to the owner: 4 (#610 #504 #412 #409);
pending or not recorded: the rest.

## 6. Stuck pull requests

For `SKILL.md`'s "Stuck pull requests". The issue is in review: never relabel
it, and never queue it. Taking `needs-human-attention` off is the owner's, and
that, or the merge, is what takes `needs-human-attention` off the pull request. Before you decide, read
the pull request's checks, whether it conflicts and whether anyone reviewed it
(`industry-millwright change <n>`). Do not ask that
read for `statusCheckRollup`: on one install it answered 403, and the whole
read failed with it. Take the checks from `factory stuck`'s `checks=`, or from
`industry-millwright change <n>`'s `checks=`. Checks that cannot be read are reported as unreadable,
never as passing. This is the pull-request half of section 2, step 3, which
trusts `grep FAILED:` over a "baseline red" verdict: the fact read beats the
summary, and a read that failed is not a fact.
A change whose `reviews` list is empty carries no lens round and no adversarial
verdict, and is unreviewed whatever its check says: name it to the owner as
unreviewed, never as ready. Where that read failed, say the review was not read
and do not name it either way: an absent field is not an absence of review.
Never answer a retry (`retry` or `retry-text`) while the cycle's draft is open,
and never ask for one: the fresh cycle stops at plan on `existing-pr-detected` and
spends the run (#745, and twice more on 2026-11-03 within 16 minutes). The
draft needs a review, a fix or a merge, or to be closed first.

| cap | what the pass does | what the report asks of the owner |
| --- | --- | --- |
| `review-incomplete`, one lane missing, the run ended, CI green and a clean merge | Mark it ready, where the factory's notes allow it (`SKILL.md`, "Feed the line") | Merge it, or take the label off |
| `review-incomplete`, any other way: two lanes, a security lane, `ENOSPC`, an adversarial review cut short | Nothing | Mark it ready or start the cycle again, and which lanes are missing |
| `lens-review-timeout`, `lens-fix-*`, `step-failed:lens-fix` | Nothing: section 1 has no fix in the body for these. Read the findings the review left, and whether the fix commits reached the branch | Read the review's findings, then mark it ready and merge, or close the draft and then answer `retry` to the park comment |
| any cap, and it conflicts | Nothing: a refresh takes a draft and a handed-off pull request alike, and industry asks for one while it conflicts (README, "Facts that drive everything"). One that still conflicts after `MW_STALE_HOURS` is a takeover | Resolve it, or say so and the millwright merges the default branch on a new branch over SSH (README, "Refusals seen"); the chat never pushes |
| no cap (`cap=-`, and the park comment names none either), the cycle's draft open, status `running` or `handoff`, the pull request's label turned from `tehas:running` to `needs-human-attention` | Nothing to the issue or the park: do not relabel it, do not queue it, and leave the park comment's question to the owner. Read whether the pull request is mergeable and whether its diff carries each of the issue's deliverables | Name the stalled draft once in the report, with its link and what it needs: a conflict resolved, a missing deliverable, a review, or a merge |
| a cap none of the rows above covers and no `reviews` entry on the pull request (`cap=-` alone is not the test: it also means a cap marker that did not parse) | Nothing: do not mark it ready, and this row does not displace the conflict row above. Read the diff's changed files and the one area the change touches; say what you read, and summarise it, never quote a finding or comment verbatim. Anything wider goes to `millwright-diagnose` or the owner | The owner: name it as unreviewed, never as ready, and only on the `reviews` read that shows it; where that read failed, say the review was not read. An ordinary change is a merge to do. Where what it changed bears on a secret, a token, the sandbox or container boundary, the host's settings or the MCP keys, name it as a security review the owner must read before any merge (`SKILL.md`, "Leave it to a person") |
| any other cap, or none, that the row above does not cover | Find the cause as in `SKILL.md`, "Unstick a stopped run", steps 1 to 3, and `millwright-diagnose` | What the cause leaves to them |

## 7. Open questions

- Is verify-baseline-red ever right when main's CI is green? Every such case
  in the log (#353 #650 #687 #439) was host env, load, or a single host-only
  test. A rule "green CI means baseline-red is a factory fault" may hold.
- Do OOM kills cause the lens-fix aborts? #613 (2 kills) and #635 (14 kills,
  rc=30 at commit-pr) suggest it; the log does not prove it.
- Does pi-rukas v0.14.8 abort lens-fix more than earlier versions (#606 #595
  #613)? The era table shows 38% PR rate for v0.14.8 against 69% for v0.14.4,
  but the suspension lost most v0.14.8 runs.
- Does the third round of notes ever help? #645 and #439 still did not ship
  through a cycle after three or more; #413 and #353 shipped only after a
  full rewrite.
- Is load on the host behind the update-lock and `install_fresh_test.sh`
  timing failures? Seen at load about 30; not isolated.
- Does a long body (over ~4000 characters) cause explore timeouts on its own,
  or only when it contradicts itself? #413 had both.
- Do owner-labelled, unshaped issues park more often? #504, #412, #414 all
  parked or were left; the sample is small.
- `tehas:question` on an issue in review dropped its PR's refresh at every
  scan (#685, PR #714). Industry now asks while it conflicts, again every
  10 minutes, and logs the factory's decline with its reason. Whether the
  drop is by design is open.
