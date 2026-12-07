# The pool's ceiling: the cases left open after #2169

**Goal:** what a pool really takes stays under its ceiling in the four
cases #2213 names, with tests that show each one first. The fix for #2169
(#2201) holds the ceiling when nothing is slow, the clock is steady, the
ceiling stays and no factory starts a cycle inside the loop's turn. This
plan covers the rest.

**Status:** ruled by the program manager (tehas-pm7) on 2026-12-02, for
2.0.1 (#2213), from main at 8933ae8b. See "Rulings": case 4 and case 1 are
built as planned, case 2 only its step 1, and case 3 is documented, with no
step guard (that is #2225, for 2.1).

**Where:** `crates/industry-loop/src/tick.rs` (the turn, the fit), its tests
in `crates/industry-loop/tests/it/loop.rs`, the spec's "The loop" and the
manual's entry on a slot given back. No other crate, no tehas change, no change to
`factory-api` (AGENTS.md rule 1, and the end-to-end repository is not touched).

## What was measured

All at 8933ae8b, in a worktree of its own, with probe tests appended to
`loop.rs` and then removed (nothing of them is committed).

- The loop's tests as they are:
  `cargo test --locked -p industry-loop --test it -- loop::` gives
  `test result: ok. 116 passed; 0 failed`.
- Public items: `python3 -I scripts/architecture.py --force` says
  `public-items ... 4443 in all`, exit 0.
- A fuzz like `the_pool_never_takes_more_than_its_ceiling`, 399 seeds, 30
  turns each, checking what the pool takes at each turn and 10, 20 and 29 s
  after it:
  - as the test is today (all Normal, no start inside the turn): 0 of 399
    over; with mixed priorities: 0 of 399.
  - a factory starts on the limit it held between its read and the new
    limit's arrival, half the time: 13 of 399 over with all Normal, 15 of
    399 with mixed priorities. Case 4 is not about priority alone: a tie
    hands a slot over the same way.
  - the same with case 4's fix below tried in place: 0 of 399 in both, and
    the 116 loop tests still pass.
- Seeded traces, each over the ceiling today:
  - case 1, ceiling 1: a's limit leaves at T and lands at T + 70 (a 70 s
    turn); a is not read after. At T + 130 b is given 1 while a's limit
    lasts until T + 160: the pool takes 2.
  - case 2, ceiling 4 lowered to 2, a High and b Normal, b's sends fail: at
    T + 30 and T + 60 the pool takes 4. At T + 60 a is sent its 2 again.
  - case 3, ceiling 1: a 200 s forward step inside the turn, so a's limit
    lands at T + 205 by the clock; next turn at T + 230. b is given 1 at
    T + 230 and the pool takes 2 until T + 295.

## Case 1: a limit stamped at the turn's start

**Cause.** `record_limits` stamps every limit with the turn's `now`
(`tick.rs:858-862` for `may_last`, `:868-874` for `sent`), called at
`:771` and `:818`. The limit is set later in the turn: after the api ask,
the status read and the limit read (each up to 20 s, `RUN_TIMEOUT`), and
for `rest` after the reductions too. `main.rs:2492` takes `t` even before
the reviews read (up to 10 s, `reviews::WITHIN`). The factory's limit lasts
its `--for` from when it lands, but `lasting` (`tick.rs:1022-1024`) counts
it only `LIMIT_FOR + PERIOD` from the stamp. A turn longer than 30 s frees
the slot of a factory not read too early.

**Fix.** Stamp each entry of `may_last` with the time its send returned:
`now` plus the whole seconds, rounded up, since the turn began, from
`tokio::time::Instant`. `set_limits` (`:827`) returns that with each result.
A send lands before it returns, so the entry lasts at least as long as the
limit. `sent` keeps the turn's `now`: it says when the limit is due again
(`limit_to_send`, every 60 s), and the earlier stamp sends it sooner, which
is the safe side. Keep the one-period margin in `lasting`: it covers the
reviews read before the turn and a clock a little off.

Not chosen: widening the margin to the longest turn. A turn has no single
bound (five phases of 20 s, the ledger, the reviews), and a wider margin
holds every slot of a factory not read for longer.

**Red test.** `a_limit_counts_from_when_its_send_returned`, a
`#[tokio::test(start_paused = true)]` trace in the `Pool` harness: a
backend wrapper sleeps 70 s in `limit set`, so tokio's clock moves and the
limit lands at T + 70. Ceiling 1, a given 1 at T, then not read; turns at
T + 70, T + 100, T + 130. Today b is given 1 at T + 130. After the fix b is
held at 0 with `a's status not read` until T + 160 is past.

## Case 2: a ceiling lowered while a cut to another factory fails

**Cause.** The fit takes the excess only from limits being sent, and never
below what each holds: the floor is `holds.max(running).min(wanted)`
(`tick.rs:1050`), and a factory sent nothing is skipped (`:1047`). When the
ceiling falls and one factory's reduction fails (`Role::Unconfirmed`,
`:789-790`), what it keeps stays in `over`, and nothing else can absorb it:
a read factory with a fresh limit is `Role::Kept` (`:793-794`), and one
being refreshed keeps its floor at its hold. In the trace, a is not cut at
T + 30 and is sent its 2 again at T + 60.

**Fix.** A second pass in `fit` when `over` is still above 0 after the
first:

1. Each factory in `rest`, the last in the order first, is cut below its
   hold, down to what it runs.
2. Then each read factory sent nothing whose limit is industry's (not held
   until cleared, not drained) and above what it runs is given a cut limit
   too: it joins `rest` with `reason` `the pool is full`. Ruled out: not
   built. What it would close stays a known issue on #2213.

A cut in the second pass frees nothing for anyone in the same turn: the
first pass has already cut every increase to its floor. The log line is the
one there is: `<name>: limit held at N: <other>'s reduction not confirmed`.
Step 1 adds no factory to `rest`.

**Red tests.** `a_lowered_ceiling_cuts_the_others_while_a_reduction_fails`:
the trace above, which asserts the pool takes at most 2 at T + 30 and
T + 60 (it takes 4 today). With step 1 only, T + 30 stays at 4 and T + 60
falls to 2.

The property test gets a ceiling that changes. Right after a lowering the
pool can be over by what the loop cannot reach, so the assertion there is:
what the pool takes is at most the ceiling, or what the factories not read
or whose send failed keep plus what the others run, whichever is more.

## Case 3: a wall-clock step past two minutes

**Cause.** The start hold (`tick.rs:807`) and `lasting` (`:1022`) count
from wall-clock stamps, and `holds` (`:1013`) compares the factory's
`until` with the loop's `now`. The factories are Incus system containers on
the loop's own host, so they share its clock. A step between two turns
moves both sides: the factories' limits and those of a loop before a
restart expire for real, as the loop counts them. The count breaks when the
step falls inside a turn, after the stamp and before the limit lands (the
trace), and would break for a factory on another clock.

**Ruled: documented only.** The spec and the manual say that the loop and
its factories share one clock, and what a step inside a turn does. The
guard below is not built; it is #2225, for 2.1. What follows is kept as the
design for that issue.

**Fix, for 2.1.** A step guard. The caller gives each turn a reading of a clock that
never steps: `Memory` gains `steady: Option<Seconds>`, set beside `cpus`
(`main.rs:2502`) from a `std::time::Instant` taken when the loop starts.
The turn keeps the last pair of readings. When the wall clock moved more
than the steady one by over `PERIOD`, the turn:

- says it once: `the clock stepped forward N s; limits sent before it count for two more minutes`;
- stamps every entry of `may_last` that was still counted on the steady
  clock with `now`;
- starts the start hold again (`started = now`).

A backward step needs nothing: limits count longer on both sides. With
`steady` None, as in the tests that do not set it, the guard is off, so no
existing test changes. Over-counting after a step is the price: for two
minutes a slot held by a factory not read waits.

**Red tests.** `a_step_inside_the_turn_keeps_the_limit_counted`: the trace
above with `steady` 0, 30, 60, 90; b stays at 0 until a's limit is past.
`a_step_between_turns_starts_the_hold_again`: a forward step of 300 s with
a factory not read; no increase goes in that pool for two minutes and the
log says the step once. `a_step_back_changes_nothing`: the same limits are
sent as without it.

## Case 4: a busy factory's slot given at once

**Cause.** A factory whose reduction is confirmed counts at once at the new
limit: `(Role::Kept, Some(cycles))` (`tick.rs:791-792`). Its `running` is
from the read at the turn's start (`:801`). A factory that held more and
had issues in line can start a cycle between that read and the reduction's
arrival, while the slot it gave up goes to another factory in the same
turn. The decision gives the slot away for priority or to a tie
(`decision::decide`), so this is on main too.

**Fix.** A reduction confirmed this turn from a factory whose read showed
issues in line (`demand.waiting > 0`) counts this turn at the limit it held
before, not the new one. It gets its own private role, `Role::Lowered`, and
`held_by` says `<name>'s reduction not yet shown`. From the next turn its
status shows the new limit and what it runs, and the rules are as now. A
factory with nothing in line frees its slot at once, as today, so
`a_reduction_taken_frees_its_slot_at_once` (`loop.rs:2654`) stays as it is.

**Priority is not starved.** The factory given the slot waits one turn
(30 s) when the other factory did not start. When it did, it waits until
that factory's running count falls, which is the ceiling working. A
factory is lowered once: the next turns it holds the new limit, so the
wait does not repeat. The decision's state records the slot as given, as
for every cut today, so no held clock runs for it. Tried in place, this
takes the fuzz with starts inside the turn from 13 and 15 seeds of 399 to
0, and keeps every loop test green.

**Left open.** A factory with nothing in line at its read whose first issue
arrives during the turn can still start in the slot it gave up. The spec
already accepts one such start ("A new demand can wait up to one loop",
line 308).

**Red tests.** `a_slot_a_busy_factory_gives_up_waits_for_its_read`, a
seeded trace: ceiling 2, a Normal holds 2, runs 1, has 2 in line; b High
has 1. a is lowered to 1 and starts its second cycle before the limit
lands. Today b is given 1 and the pool takes 3. After the fix b is held at 0
that turn, and given its slot once a's running count falls.
`the_pool_never_takes_more_than_its_ceiling_when_cycles_start_in_the_turn`,
the property test with mixed priorities and starts inside the turn (in the
probe, seeds 13 and 20 were the first over).

## The harness

`Real` and `Pool` (`loop.rs:2796-2897`) change, with no change to what the
existing tests assert:

- `Real::limit` and `Real::machine` count only limits that have landed by
  `t`, so a limit that lands late is not read early.
- `Pool::turn` takes how late each limit lands and which factories start a
  cycle on their old limit inside the turn.
- The new property tests draw priorities, starts inside the turn, late
  sends and ceiling changes from `Dice`. The existing
  `the_pool_never_takes_more_than_its_ceiling` keeps its 60 seeds and its
  sequence. The new ones run 120 seeds each, to keep the test under a few
  seconds (399 seeds took about 12 s a configuration in a debug build).

## Order of commits

One pull request, `fix/2213-pool-ceiling`, from main. Each commit writes
its test first, runs it red on the commit before and quotes the failing
line in the pull request, then the fix. Each commit changes the spec lines
and the manual entry its behaviour touches.

1. The harness: late landings and starts inside the turn, no behaviour
   change. All loop tests green.
2. Case 4: `Role::Lowered`, its trace and property test.
3. Case 1: the stamp when the send returns, its paused-clock trace.
4. Case 3: the spec and the manual say the clock is shared. No code.
5. Case 2, step 1: the second pass over `rest`, its trace, and the
   property test with a changing ceiling.

Each behaviour commit is two: the red test first, then the fix.

Case 4 goes first: it is the most common in the fuzz, and the smallest
change.

## Out of scope

- The decision (`crates/decision`): it stays pure and unchanged. Every fix
  is in the turn's fit and stamps.
- Revoking a limit: rule 2 lets a limit that cannot be set expire.
- A send that timed out but lands later than its return: the client is
  killed (`kill_on_drop`), the command in the machine may still run. The
  one-period margin covers 30 s of it.
- A factory whose first issue arrives during the turn (case 4, left open).
- Factories on another host's clock: no backend has them yet.
- Case 2 step 2 and the case 3 step guard (#2225), as ruled.
- tehas, `factory-api` and the end-to-end repository.

## Count impact

Public items: 0 (4443 before and after). `Role::Lowered`, the second pass
and `set_limits`' return are private. With no step guard, `Memory` gains
no field the caller sets. `tick`'s signature does not change, so the tests that call
it do not change either. No other count moves: no new
crate, dependency, path or command.

## Docs that change

- `docs/specs/2026-10-17-industry.md`, "The loop" step 3 (lines 213-242):
  a limit counts from when its send returned; a reduction from a factory
  with issues in line frees its slot the next turn; a cut may go below a
  factory's hold when a reduction fails; the shared clock. Lines 308-317:
  the wait a lowered factory's slot takes, the shared clock, and the case
  of a lowered ceiling that stays a known issue.
- `deploy/README.md`, "A factory gave back a slot" (line 955): the new
  reason `<other>'s reduction not yet shown`, the shared clock, and the
  narrowed known issue.
- The release notes of 2.0.1 narrow the known issue of rc.3 (#2213) to
  what stays open.

## Risks

- A one-turn wait for a slot a busy factory gives up. The owner sees it as
  `limit held at 0: <name>'s reduction not yet shown`.
- The second pass of case 2 cuts a factory below its limit while another's
  reduction fails, for up to two minutes. The ceiling comes first, as the
  spec says.
- With no step guard, a forward step inside a turn can still free a slot
  early. It needs a step of more than a period inside one turn.
- The new property tests are slower; seed counts are kept low, and each
  case also has a seeded trace.

## Rulings

tehas-pm7, 2026-12-02, on the four questions this plan asked:

1. Case 4: yes, only for a factory with issues waiting, once per
   reduction, for one turn. The docs say exactly that.
2. Case 2: step 1 only. Step 2 is not built, and the narrowed case stays a
   known issue on #2213: a read factory with a fresh limit, sent nothing,
   is not cut while another's reduction fails, so the pool can stay over
   until its next refresh.
3. Case 3: document the shared clock only. No step guard and no `steady`
   field; the guard is #2225, for 2.1.
4. One pull request, one commit per case, each red first.
