# How the millwright learns

Two stores, two speeds.

| Store | What | Who writes | When |
| --- | --- | --- | --- |
| `memory.db` (local SQLite) | Cases, outcomes, actions, lessons, observations, scoped to industry, factory and trait | The millwright, every pass | As it happens |
| This skill (committed) | Lessons that held, in prose | A person reviews a pull request | When a lesson has proved itself |

Each case and action carries the skills commit it was made on, from
`MW_SKILLS_COMMIT` in the chat or the checkout's commit by hand. `mw-mem stats
--by-skills` lists outcomes per commit. Commits see different issues, so a
difference is a question to look into, not a verdict.

The database is the field record. The skill is the curated knowledge. Keep
them apart: the database holds install-specific facts and is never committed.

## What makes the data good

- **Outcomes, not opinions.** A case without an outcome teaches nothing.
  Close the loop each pass: `mw-mem case open`, then `case outcome`. Note the
  pull request number when it shipped.
- **The real cause, not the cap.** Record what the evidence showed ("host
  settings leak into setup_test.sh"), not the factory's label for it
  ("baseline red"). The cap goes in `signal`.
- **One case per stop.** An issue that stops three times has three cases.
  `mw-mem stats` then shows how many tries an issue took. `case open` lists
  only the cases still waiting for an outcome, the newest 20 unless told
  `--all`, so it does not show whether
  this stop is already recorded: run `mw-mem recall <issue>` before `case
  add`, and add a row only for a stop no row has.
- **Evidence a stranger can check.** A file and line, a test name, a commit,
  a pull request. Not "it looked flaky".
- **Actions as data.** `mw-mem act` for every label, body edit, block and
  comment. It is the audit trail when something goes wrong, and the owner
  reads it on the landing page. So log changes only, one per change, with a
  verb that names it (`label`, `body`, `file`, `block`, `comment`,
  `decide`, ...) and one short line of what and why, under 160 characters:
  `file 449 "second env-file parser in millwright.rs; twin of envfile.rs"`.
  A check that found nothing to do is not an action: log nothing. Working
  notes, rejected candidates and evidence go in the case, an `observe` or
  the report. The page leaves out `note`, `check`, `ok` and the like.
- **Decisions as data.** Each choice the millwright took for the owner
  (`millwright-brainstorm`) is `mw-mem act <issue> decide "<the decision>"`,
  and the case's outcome says whether it held. A decision the owner
  overruled is a lesson about where the line sits. A conflict takeover is a
  case with the signal `takeover-conflict`; an abandoned ticket picked up
  from `factory stale` carries `stale` in the case's evidence.

## Scope

Pick the narrowest scope that is true.

- `factory`: true of this factory's product or host only ("this product's
  tests read the host's TEHAS_* settings").
- `industry`: true of every factory this industry runs, because they share a
  platform version, a model pool or an owner's rules ("the owner merges;
  never merge").
- `trait:<key>=<value>`: true of every project with that trait, in any
  industry ("trait:lang=rust: name the crate's test target in the
  deliverable"). The words are in `traits/README.md`. Use it when the
  lesson follows from the kind of project, not from this product.
- `global`: true of any factory anywhere ("a run sees only the issue body").

`recall` shows the lessons in scope in that order: this factory's, then
those of a trait in this factory's `MW_TRAITS`, then the industry's, then
the global ones. A factory without the trait never sees a trait lesson.

Widen a lesson when it holds in a second factory: add it again at the wider
scope and retire the narrow one. `mw-mem widen` lists the candidates, with
the traits the two factories share: a shared trait suggests the trait
scope, none suggests the industry or global scope.

## Lessons

- `lesson add <scope> <topic> <rule> <why> [case]`: a candidate. The rule is
  an instruction ("Name the doc page in the deliverable's paths"), the why is
  the evidence in one line.
- A lesson that holds only under one value of a setting says so with
  `--under MW_REACH`: it records the value now,
  and recall leaves the lesson out once the factory's value differs. A
  lesson written under a setting the scripts no longer read holds no more:
  `lesson stale` lists it as `now gone`, to retire.
- A lesson that names a setting (`MW_*`, `TEHAS_*`), or is `--under` one,
  needs `--source <file>:<KEY>`, the settings file and key you read, such as
  `instance.env:TEHAS_MILLWRIGHT_EPICS`. Never infer a setting from behaviour,
  such as who wrote a label or what a bot did: `lesson add` refuses
  `--source observed` for such a lesson. Any other lesson may say
  `--source observed`.
- `lesson seen <id> [case]` each time it held. Link the case.
- `lesson set <id> retired <who> <evidence>` when it failed or the cause is
  gone (a fix merged, a version moved on). It keeps who and when on the
  lesson and logs a `lesson-retired` act on issue 0. Do not delete: a retired
  lesson explains old cases.
- `lesson set <id> adopted` once it is folded into the skill.
- `lesson stale <days>`: this factory's own lessons neither seen nor kept in
  that many days, and those written under a setting that has changed since;
  and any lesson in scope that names a setting with no source. Oldest first,
  at most 20. A row listed for its setting or its source ends with why.
- `lesson keep <id>` when a stale lesson stays: it leaves that list until it
  ages again. Works only on this factory's lessons.

## Folding into the skill

When `mw-mem export` lists lessons seen twice or more:

1. Put each in the right file: a factory kind's behaviour in
   `adapters/<name>/`, a trait lesson in `traits/<key>-<value>.md`
   (`traits/README.md`), anything true of every factory in `SKILL.md` or
   `references/`. A lesson whose topic starts `cruft-` goes in
   `../millwright-disk/cruft/` instead, as `cruft/README.md` says. A lesson true of one factory only goes in that factory's
   `millwright.md` in the industry's settings repository, not here.
2. Write it as a rule with its why and one or two evidence numbers.
3. Open a pull request in tehas-industry. A person merges it.
4. Mark the lessons `adopted`.

Fold at least weekly, or when a session hands over.

## Handing over

A new session or harness needs only this skill, the settings (the local file
and the clone of the industry's settings repository) and the memory file.
Before handing over: close every case you can, add lessons for what you
learned, and fold what is ripe. The reserved issues are `MW_RESERVED` in the
settings: change them there, in a reviewed commit, not in the prompt you
hand over.

## Before a session ends

Lessons in the database reach no other session and no other machine. Before a long-running session closes, fold what held into the skill, what is true of one factory into its `millwright.md`, and mark those lessons adopted.
