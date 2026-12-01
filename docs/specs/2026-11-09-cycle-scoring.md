# Cycle scoring: scores for merged cycles

Withdrawn by the owner's decision of 2026-11-25, which dropped the
industrial engineer, cycle scoring and rubrics from 2.0, removed in #1775
and #1778. Nothing below is built any more; it stays as the record.

Date: 2026-11-09. Issue #720. Status: accepted. Build issue 2 is built
(`crates/engineer`), build issue 4 (`industry engineer scores` and the
counts in `industry status`), build issue 5 (`industry-mcp failing-scores`
and the triage and improve skills' text), and build issue 3: the answers,
their parsing, the tally, the gateway client, the cycle's record read
through the factory API and GitHub, and the scoring pass in
`industry-engineer once` and `run`. Not yet built of build issue 3: the
context at the time the cycle ran. Each score keeps the tehas tag from the
session, but the industry release and `MW_TRAITS` as read at scoring
(`scored_by_release`, `traits_at_scoring`), and no skills or settings
commits. Build issue 6 is built on industry's side: the record reads the
cycle's tool calls and failed tool calls from the session when tehas serves
them there (`toolCalls` and `toolErrors` on the run and its roles), and each
score keeps `tool_counts`, `recorded` or `missing`. tehas records them in
analytics (schema 4) but does not yet serve them in `factory_session`, so
every score says `missing` until it does. Nothing has scored yet: the scoring model is offline, and until it
is back each pass leaves the cycles queued.
The owner adopted cycle scoring on 2026-11-08; this spec says how industry
does its part. The owner accepted the four proposals under "The owner's
answers" on 2026-11-09.

## Why

Everything industry looks at today is a run that stopped: parks, failures,
the backlog's findings. A cycle whose pull request merges is not looked at
again. A merged cycle can still have lost time working around a stale
instruction, written more tests than the project asks for, or padded its
pull request. Those faults merge, and nothing counts them.

Cycle scoring reads every merged cycle against written rubrics and keeps
the scores, so a change to a skill, a trait file or a factory's settings
can be shown to have moved them.

## Goals

- Score every merged cycle of every factory, once, soon after it merges.
- One score per cycle and rubric: a label, its score, a short reason.
- A second model checks the evidence behind each score.
- Keep the scores, with what was in place when the cycle ran, so they can
  be charted per factory over time.
- Hand failing scores to the people and the millwright who decide what to
  fix, beside the stopped runs, ranked by cost.

## Non-goals

- Scoring runs that stopped. The millwright, `millwright-diagnose` and the
  backlog already read those.
- The tool-call counts. They are tehas's to record (tehas#1793, after the
  agent harness reports them); this spec reads them once they are there.
- The chart. Kaizen draws it; this spec keeps the data it needs.
- The one-shot report card on an existing agent history. That is the lab's,
  apart from the Skill Doctor question below.
- The rest of the industrial engineer: folding runs into notes, the
  ranked programmes, novelty checks, issue drafts.

## Anti-goals

- Filing, merging or labelling anything on a score alone. A person, or the
  millwright's own passes on their own evidence, decide.
- Judging one cycle by one score. Single readings flipped in the
  industrial engineer's replay; a score counts as evidence about many
  cycles.
- A model that adds up. The model picks a label in a short structured
  answer; code keeps every tally.
- Cycle records in a public place. Reasons quote cycle records.

## Where it runs

**In the industrial engineer, as its first job.** Industry gets a new
program, `industry-engineer`, run as its own service on the industry's
host, beside the workshop. Cycle scoring is the only thing it does at
first. The other parts of the industrial engineer, if the owner takes them
up, join it later.

Why not a millwright pass:

- The millwright is one model session per factory, inside a shift with a
  context limit (`shift_context_tokens`, 56,000 by default). A cycle's
  session and log run far past that. Scoring inside the session would
  crowd out the work it is there for, or end shifts early.
- Two models score a cycle, one checking the other. A millwright session
  has one model. Asking it to check its own scores is the lenient check the
  replay found: 90% of its own evidence rated supported, against 48 to 61%
  by a second model.
- The model labels and code counts. That is a program that calls a model,
  as the concierge and the ticket wizard are, not an agent with a shell.
- The industrial engineer is one service per industry with its own model
  slot and queue, and reads every factory. Scoring has the same shape. A
  millwright pass sees one factory.

Why not wait for the whole industrial engineer: scoring needs none of its
other parts, and its design is open. Starting the program with one job
gives the rest a place to land without deciding them now.

`industry-engineer` is Rust, in a crate of its own (`crates/engineer`). The
decision of what to score and how to tally it is pure, with its own tests,
like the priority decision (AGENTS.md rule 4): the network, the clock and
the files stay outside it.

## Settings

An optional `[engineer]` section in `industry.toml`. Without it nothing is
scored and `industry status` says so.

```toml
[engineer]
score_model = "arex-2"            # a model of industry's models.json
check_model = "qwen3.8-flash-next" # another model of it, not score_model
pool = "main"                     # the gateway pool of its model calls
factories = ["acme-web"]          # optional: every factory when unset

[engineer.limits]                 # optional; these are the defaults
tokens_per_day = 2000000          # what scoring may spend in a UTC day
```

It fails closed (AGENTS.md rule 2):

- A model missing from `models.json`, the same model twice, an unknown
  pool or factory, or a malformed limit refuses the whole section, and the
  service does not start.
- A rubric file that does not parse stops the service at start, naming
  the file. No cycle is scored against a part of the rubrics.
- At the day's token limit it stops scoring until the next UTC day and
  leaves the cycles queued. It never skips them for good.

Its model calls go through industry's gateway under its own key,
`INDUSTRY_ENGINEER_GATEWAY_KEY` in industry's secrets, so they are counted
with the rest of the model traffic and show in the token panel as their
own caller.

## The trigger

A factory's pull request merged. Every merged cycle is scored, with no
sampling: the replay measured about 9 s of model time per run, so one slot
covers far more cycles than an industry makes.

- Every few minutes, per factory, it asks GitHub for the pull requests
  merged into the factory's repository since its cursor, with the
  workshop's App, read only. It keeps those opened by the factory's own
  account for an issue (the cycle's branch names the issue).
- For each, it finds the cycle that opened the pull request among the
  factory's sessions for that issue. Earlier stopped attempts on the same
  issue are already input as stopped runs and are not scored again.
- A pull request with no cycle it can find (merged by hand, sessions
  already gone) is recorded as `unscored` with the reason, never guessed.
- The cursor and the queue live in its store, so a restart scores what
  merged while it was down.

Sessions are kept 30 days, so a cycle is scored when it merges. One that
waits more than 25 days (at the token limit, or the service down) is
recorded as `unscored: too old`, and `industry status` says how many.

## What it reads

Only through the factory API (AGENTS.md rule 1), with the industry's key
per factory, as the millwright's `industry-mcp` does:

- `factory_sessions`, then `factory_session` for the cycle's steps and
  roles.
- `factory_log` for the cycle's log, cut to the parts each rubric names.
- The cycle's pull request on GitHub: its title, its body, its diff stat,
  the files under test it changed, and its review comments.
- From the factory's analytics, once tehas records them (tehas#1793): the
  cycle's tool calls and failed tool calls, its turns and usage per role.
  They are read from `factory_session`, as `toolCalls` and `toolErrors` on
  the run and on each role, where tehas serves its analytics' runs, not
  from a copy of the whole database. Until a factory serves them the
  efficiency rubric scores from the session alone, and the score records
  that the counts were missing (`tool_counts` in its context).
- The factory's `MW_TRAITS`, to pick the rubrics for its kind of project.

Input to the model is kept small: per cycle the issue, the outcome, the
steps and their evidence, a line each where a line will do, then the
parts of the log and the pull request the rubric asks for. Anything
industry needs from a factory that the API does not serve is proposed in
the tehas repository.

## Rubrics

A rubric is a markdown file with one criterion. Its header holds the
criterion's name, a one-line description, the labels each with a score
from 0 to 1, and the pass line. Its body says what to assess and what the
reason must name. The same form as Warp's skill-doctor scorers, with the
pass line added:

```markdown
---
name: Redundant tests
description: "Whether the cycle wrote the tests the project asks for, and no more."
traits: ["lang=rust"]          # optional: only factories with every word
pass: 0.8                      # a score at or above it passes
labels:
  - value: "as_asked"
    description: "..."
    score: 1
  - value: "some_redundant"
    description: "..."
    score: 0.8
  - value: "mostly_redundant"
    description: "..."
    score: 0.4
  - value: "dominated"
    description: "..."
    score: 0.2
---
**Rubric**

What to assess, as a short list.

**Reason**

One to three sentences: the dominant fault with a rough count, and the
cause a person could fix (a skill, an instruction, a setting).
```

Rules the code holds:

- Every score is in 0 to 1, labels are unique, and `pass` is one of the
  label scores.
- `traits` uses the millwright's vocabulary (`skills/millwright/traits/`),
  checked against the same list the scripts use. A rubric without
  `traits` applies to every factory. A rubric with them applies where the
  factory's `MW_TRAITS` holds every word. Where two rubrics of the same
  name apply, the one with more matching words is used, and a tie refuses
  the set at start.
- The rubric's commit is recorded with every score, so a changed rubric
  starts a new series instead of bending the old one.

The first three:

| Rubric | Starts from | Assesses |
| --- | --- | --- |
| Efficiency | skill-doctor `efficiency.md` | rework, re-reads, flailing, roundabout routine steps, late checks; with tool-call counts once tehas records them |
| Redundant tests | written here; skill-doctor has none | tests beyond what the project's own guidance (its `AGENTS.md` and the like) asks for: the same case twice, a test of the language or a library, a test of a constant. One version per `lang` trait where the standard differs |
| Verbosity | skill-doctor `verbosity.md` | the pull request's title and body against its diff, code comments, messages on the issue |

Efficiency and verbosity start from Warp's skill-doctor scorers
(warpdotdev/common-skills, `.agents/skills/skill-doctor/scorers/` at
8792394), MIT. A rubric adapted from one keeps Warp's copyright and
licence notice in its file, and the rubrics' directory holds the licence
text. The wording is changed where it speaks of a local conversation with
a user: a factory cycle has no user in the loop, so "cost to the human"
becomes review rounds and comments a person had to write.

## Two models

One model scores; a second checks the score's evidence.

1. **Score.** The scoring model reads the cycle and one rubric, and
   answers in a short structured form: the label, and up to three pieces
   of evidence, each a pointer into what it read (a step, a log line, a
   file of the pull request) with a sentence. Code maps the label to its
   score. An answer that does not parse is asked for once more; a second
   failure records the cycle and rubric as `unscored: no label`.
2. **Check.** The checking model gets the rubric, the label and each piece
   of evidence with the part of the record it points at, and answers per
   piece: `supported` or `not supported`. It does not see the scoring
   model's reasoning.
3. **Keep.** Code writes the score as `checked` when at least half the
   evidence is supported, and as `disputed` when not. A disputed score is
   kept and shown, and left out of the pass rate and the programme input
   until a person or a later rubric version settles it.
4. **Reason.** The reason is assembled by code from the label and the
   supported evidence, one to three sentences. Long free text from the
   model is not asked for: the serving stack lost the start of long
   answers in the replay.

The two models are settings and must differ. Which models is a question
for the owner, below.

## Output

Per cycle and rubric, one record:

| Field | Holds |
| --- | --- |
| factory, issue, pull request, merged at | which cycle |
| session | the factory's session id |
| rubric, rubric commit | what it was scored against |
| label, score, passed | the result; `passed` from the rubric's pass line |
| state | `checked`, `disputed` or `unscored` with its reason |
| reason | one to three sentences |
| evidence | the pointers and what the check said of each |
| score model, check model | the models, as the gateway named them |
| context | the tehas tag of the factory, the industry release, the skills commits, the settings commit and the factory's `MW_TRAITS` at the time the cycle ran |
| cost | the cycle's run time and tokens, from the session and the analytics |

Failing scores reach the millwright's triage and improve passes as
programme input beside the stopped runs, through a new `industry-mcp`
verb that reads the engineer's store, in the same way
`millwright-decisions` reads industry's own memory. They are grouped by
rubric and by the cause the reason names, and ranked by the run time and
tokens the failing cycles cost, not by how many there are. A group is
input only once it holds failing, checked scores from at least three
cycles. Nothing is filed or merged on a score alone: a finding still goes
through the passes and the backlog as findings do today, and a person
decides.

## Where scores are kept

**In the engineer's own SQLite store on the industry's host, until the
warehouse holds more than analytics copies.** The store sits in the
engineer's state directory, is kept across upgrades like the workshop's
store, and is in what `industry` archives.

- The context of each score (the commits and settings in force) is what
  lets kaizen put a merged change to a skill, a trait file or a setting
  next to a rise or a fall. The store records it at the time of the cycle
  rather than working it out later, because the factory's sessions are
  gone after 30 days.
- `industry engineer scores [--factory <name>] [--rubric <name>]` prints
  per factory and rubric the pass rate and mean score per week, with the
  changes in context marked where they changed. That is enough to read
  the trend before kaizen charts it.
- When the warehouse takes more than analytics copies, the archive job
  posts the scores beside each factory's analytics copy. The shape of
  that post is proposed to the warehouse then; the store stays the
  source until the warehouse has every score.

The traces are kept 30 days; the scores and their reasons are kept as long
as the store is.

## Cycle records stay internal

Reasons and evidence quote cycle records. They stay in the engineer's
store, the millwright's passes and the private backlog. They never go to a
public repository, a public issue, the public dashboard or a commit. The
landing page may show pass rates per factory to the administrator behind
the sign-in, never reasons. An issue a person files from a finding is
written clean, as today.

## Failure, and what it does

- A factory that does not answer: its cycles wait in the queue and
  `industry status` says since when. Other factories go on.
- The gateway or a model down: the same, per cycle. A score is never
  written with one model.
- A rubric set that does not load: the service does not start and says
  which file and why.
- A cycle it cannot score: recorded as `unscored` with the reason, and
  counted in `industry status`. It never reports a cycle as passing when
  it could not read it.

## Build issues

1. Rubric files: the format, the parser and its checks, the first three
   rubrics, the licence notice, tests that load every rubric in the gate.
2. `crates/engineer`: settings, the merged-cycle finder and its cursor, the
   queue, the store and its schema.
3. The scoring and the check through the gateway, with the structured
   answers and the pure tally. Its pure tally and its tests can land at
   any time; running it against the scoring model waits until that model
   is online again.
4. `industry engineer scores` and the counts in `industry status`.
5. The `industry-mcp` verb that hands failing groups to the millwright's
   triage and improve passes, and the skills' text that reads it.
6. The tool-call counts in the efficiency rubric, after tehas#1793.

## The owner's answers

The owner accepted each proposal below on 2026-11-09, with one condition:
the scoring model, AREX-2, is not online now, so scoring waits until it
is. Nothing scores with another model in the meantime; a change of model
comes back to the owner as item 2 says.

1. **Where the rubric files live: the patents repository, or this
   repository's `skills/`.**
   *Accepted: this repository, in `skills/industrial-engineer/rubrics/`.*
   The scorer and its rubrics are released and tested together: the gate
   loads every rubric, so a malformed one never reaches a host, and the
   rubric's commit is the release's. Rubrics are per trait, not per
   project, and the patents repository is laid out per project. A team
   that wants rubrics of its own can add them later through a skills
   repository (`2026-11-05-skills-repos.md`), as with skills.
2. **The scoring model and the checking model.**
   *Accepted: AREX-2 scores, qwen3.8-flash-next checks, once AREX-2 is
   online again.* In the model
   comparison of 2026-11-08, AREX-2 read causes right as the observer at
   about 9 s per run and has the context for a whole cycle;
   qwen3.8-flash-next was the only strict evidence checker. AREX-2
   returned parseable labels for only 43% of backlog items, so its answer
   is constrained to a schema and retried once. If it fails to label more
   than 10% of cycles in the first week, the choice comes back to the
   owner: qwen3.8-flash-next could score, but then needs a strict checker
   other than itself, and the comparison found no second one. Both models
   are settings, so a change of either touches no code.
3. **The pass line of each of the first three rubrics.**
   *Accepted:* efficiency 0.8 (`mostly_efficient` passes); redundant tests
   0.8 (`some_redundant` passes: one extra case is not worth a finding);
   verbosity 1 (`proportionate` only, since Warp's rubric has no band
   between it and `verbose` at 0.2). The lines are reviewed after the
   first 50 scored cycles per factory, and a changed line is a new rubric
   commit.
4. **Whether Skill Doctor is also run once, as it is, on the owner's own
   sessions.**
   *Accepted: yes, once, on the owner's workstation, by the owner.* It is
   local, uploads nothing and samples 12 sessions, so it is a cheap first
   report card and a check on the rubrics before the scorer is built. Its
   report stays out of every repository; its notes on Warp's own product
   are ignored. It is not built on: its single judge, its sample and its
   curved overall grade fit a one-off look, not a measure kaizen keeps.
