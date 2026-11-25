# Skills that evolve

> **Note, 2026-11-10.** The host App named below is not made. The industry has one GitHub App (`docs/specs/2026-11-10-one-github-app.md`), and the host's jobs act as it with a scoped token. Read "A new GitHub App, `tehas-host`" and its three secrets as that app.
>
> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

The millwright and each factory's concierge learn on their own. An agent leaving
its shift judges the skills it used and may change them. Its change merges by
itself. The next shift runs the newest skills, and industry records which commit
each shift ran, so the stats show whether a change helped or hurt.

Status: part 1 of "Order of the work", the recording, is built (#251,
`docs/plans/2026-11-01-skills-evolve-recording.md`): the skills commit on
shifts and cases, `skill_reads` and `mw-mem stats --by-skills`. The rest is
not built. The parts that merge with no person are not adopted (clean house,
2026-11-24): the door and its merges (parts 4 and 6), the exception to
AGENTS.md hard rule 6 under "What this overrides", and "No person merges
these" under "What the owner decided". Hard rule 6 holds: nothing merges on
its own. Read those sections as a record of the proposal.

## Why

Today skills are frozen at install. They ship in the signed release, so a lesson
learned on one factory reaches another only after a person folds it in and cuts a
release. The owner wants the skills to keep improving on their own, shared by all
repositories, with evidence of whether they do.

Skills that only grow are a failure too. A pile of small skills that someone must
clear out by hand defeats the point, and every line costs context: a fresh agent
already starts at about 42k of a 56k limit (`2026-10-30-chat-shifts.md`). So
judging and removing skills is part of the same loop as adding them.

## Where this starts from

Figures from git and the hand-run memory (tehas-tehas only), 2026-10-25 to
2026-11-01. The chats' memories are in their containers and were not read.

- `skills/` went from 16 files and 60 KB of text to 36 files and 156 KB in a week.
  `SKILL.md` went from 12 to 29 KB. No file was ever deleted.
- What a pass must read (`SKILL.md`, the adapter's README and `parks.md`) is 78 KB,
  about 20k tokens by a rough count of four characters a token.
- Of 79 lessons, 65 are `adopted`, 13 are candidates and 1 is retired. Only 16 of the
  65 were seen twice, so in practice the "seen twice" bar did not hold.
- Only 3 lessons are trait lessons, and `traits/` holds two files of 500 bytes.
- Folding is done by hand from sessions. Commits touching `skills/` fell from 23 on
  10-30 to 2 and 3 on the next days, while the chats filed six open "Skill review"
  backlog items with nothing folded.
- Re-parks fell from 36% of cases (10-26 and 10-27) to 13% (10-28 to 10-31), and cases
  per issue from 2.6 to 1.25. But the factory's run to pull request rate did not
  rise (62%, then 29 to 33%), the factory changed too, and recent cases have had less
  time to park again. So the record does not show the skills caused it.

The layers this needs already exist on paper, and go unused: `millwright.md` per
factory in the settings repository, `traits/`, and the lesson scopes in `mw-mem`.

## What the owner decided

- The millwright improves one shared set of skills for all repositories.
- Each factory's concierge keeps learning too, and the millwright can draw on what
  it learned.
- Both merge and update learned lesson files automatically. No person merges these.
- Hand-written skills and scripts do not merge by themselves. The host opens a pull
  request for the owner.
- A new GitHub App, held only on the host, writes to tehas-industry.
- A lesson starts on one factory and spreads as it proves useful.
- Every shift takes the latest skills.
- The skills commit is tracked in the stats, to show skills improving or degrading
  the millwright's work.
- The agent leaving a shift evaluates which skills were useful, so skills are kept,
  folded or retired as the work goes, with no separate manual cleanup.
- The evidence for that comes from the logs industry already keeps.

## Goals

- A lesson starts on the factory that learned it and spreads as it earns it, so what
  is generic reaches every factory and what is not stays where it is useful.
- What a factory's pass must read stays bounded however many factories there are.
- One shift runs exactly one skills commit, and that commit is on its record.
- Unused or misleading skills leave without a person doing it.
- The total size of the skills stays bounded.
- The owner can see, per commit, what changed and how the work went, and can stop
  the loop with one setting.

## Non-goals

- Reverting a change automatically because a number got worse. The numbers are too
  small and too noisy to act on alone. They are for the owner and for the outgoing
  agent's judgement. Revisit this once there is data.
- Changing tehas or a factory's own skills (AGENTS rule 1).
- Changing code or hand-written skills by this route. Only learned files merge by
  themselves.

## Anti-goals

This fails, even if it works, when:

- a visitor can get words into the millwright's instructions by chatting;
- anything a visitor said in private survives in a skill;
- a change reaches the code, the workflows or the gate;
- a change reaches a skill from another repository (`2026-11-05-skills-repos.md`):
  those are read only to industry, root's in the workshop's container;
- a person has to clear out skills by hand;
- the skills grow until a fresh agent starts at its shift limit;
- evaluation turns add noise to the chat. Like shift changes, they stay out of it.

## What this overrides

Three written rules change, on the owner's direction. This spec only announces
the changes. The concierge spec changes in part 8 and AGENTS rule 6 in part 4, when
each becomes true:

- AGENTS rule 6, "Nothing merges on its own", gains one exception: a skill text
  a learned lesson file that passed the door below.
- The concierge spec's anti-goal "any path from a visitor to the millwright" and
  "The millwright stays separate" narrow. The route here is one way, passes through
  a filter, and reaches the millwright as data only.
- The chat "never pushes" stays true. The container gets no write token. The host
  does the writing.

## The risk the owner accepted

Concierge lessons come from anonymous strangers. With no person merging, the path
runs from a stranger, through a model, into a file that an agent with a shell reads.
The millwright also holds the App token and can change queues. Everything under
"The door" and "Concierge" is there to limit this. It lowers the risk and does not
remove it: a filter cannot prove text harmless. That is why concierge lessons never
become millwright instructions directly.

## How it works

### The loop

```
outgoing shift                host (industry skills, a timer)        next shift
evaluate + propose  -> outbox -> collect -> door -> PR -> CI -> merge
                                 fetch main -> stage in container -> swap at start
```

Containers hold no new credential. The host carries everything across.

### Who writes

A new GitHub App, `tehas-host`, holds Contents and Pull requests write on
tehas-industry, and reads checks and statuses. Its secrets are
`INDUSTRY_HOST_APP_ID`, `INDUSTRY_HOST_APP_INSTALLATION` and
`INDUSTRY_HOST_APP_KEY`. Other jobs that run only on the host may share it. Its key
stays on the host, is never pushed into a container or onto a factory machine, and
is set up once by the owner. It has no Workflows or Administration permission. `init` and the host check learn of
it. Reading `main` uses the App the host has already, which reaches the repository
for releases. Parts 1 to 5 need no new App: the factory layer uses the settings
repository's existing path, from the host. The settings repository holds more than
lessons, so the door limits those writes to `learned/` too.

### Layers

| Layer | Lives in | Read by | Holds |
| --- | --- | --- | --- |
| Global | `skills/` in tehas-industry | every factory | true of every factory |
| Adapter | `skills/millwright/adapters/<kind>/` | factories of that kind | how that kind behaves |
| Trait | `skills/millwright/traits/` | factories with the trait | true of a kind of project |
| Factory | `learned/` beside `millwright.md` in the settings repository | that factory | true of one project |

The first three are the shared set, in git, with no installation's names. The
factory layer is in the industry's private settings repository, so it may name the
project, it reaches a factory through the pull timer that exists, and it adds
nothing to any other factory's context. A concierge's lessons are in its factory's
folder there, under `learned/concierge/`.

*(My call: this replaces one flat shared directory, which gave every factory the
cost of every lesson, had no place for what is true of one project, and put factory
ids in the shared repository.)*

A learned skill is one file, named by its slug, so the logs and the evaluation can
name it and a removal is a clean delete. It carries front matter: `added`, `from`
(`millwright` or `concierge`, never a factory's name in the shared set), `status`
(`trial` or `kept`).

The shared repository is treated as public for leakage, as `check-generic.sh` says,
though it is private today.

### Spreading

A new lesson always starts in the factory layer. The owner asked for shared skills
that every repository benefits from; this is how a lesson gets there with less
risk. *(My call.)*

1. A `kept` lesson that a second factory of the industry also marks `helped`, or that
   has `helped` in 6 shifts of a factory, is due to spread.
2. The next evaluation turn on that factory rewrites it for the widest layer that is
   true, with no project's names, and proposes it. This is `mw-mem widen`'s rule.
3. Once that merges, the narrow copy is removed in the same step.

Industries share through the shared set and nothing else. A lesson does not move
between settings repositories.

### Bounded size

*(My call, constants, tuned from data.)*

- What a pass must read has a ceiling: the shared set's required reading at most
  90 KB, each trait file 2 KB, and each factory's `learned/` 8 KB in all. Over a
  ceiling, the door refuses until the same change folds or retires something.
- A lesson file is at most 2 KB. A generated index lists them, one line each.

These budgets are per factory, so a hundred factories cost each one the same.

### The evidence

"The industry log database" is not one thing today. The evidence comes from what
exists, gathered in `chat.db`, the keeper's own store, which pi does not write:

| Fact | Comes from |
| --- | --- |
| Which skill files a shift read | the keeper sees pi's read tool calls in the stream it already records, into a new `skill_reads` table: shift, commit, path, count |
| Commits of a shift | the shared commit from the `COMMIT` file and the settings commit, on the shift record and a `shifts` table |
| Cases, outcomes, actions | `mw-mem`, each row gaining a `skills` column with the commit |
| Tokens | `usage.db` (PR #243), joined on the shift's times |

What the keeper measures is not the agent's own claim, so an agent cannot talk up a
skill it never opened.

### The evaluation at shift end

Before the handover, the pacer sends one more turn inside the same hold. The prompt
holds the shift's `skill_reads`, and any learned file on `trial`. The agent answers
in a small fixed form, one row a file it read: `helped`, `no-use` or `misled`, with
a reason of one line. Then, only if its work showed a need, it writes one proposal
to the outbox, or says `NOTHING_NEW`. A proposal must name the cases or lessons
that show it. The bar of `millwright-improve` holds: seen twice or more.

- The keeper stores the rows in `skill_evals`. A reply it cannot parse is a failed
  evaluation: a note in the shift record, no retry, and the handover goes on.
- A failed or timed out evaluation never delays the change of shift. It shares the
  10 minute hold.
- The chat's `MW_IMPROVE_HOURS` review stays on its clock. It is too large for one
  turn near the context limit, and it holds triage, `widen` and stale lessons. From
  part 4 its changes go to the outbox and not the backlog, so hand-written changes
  reach the owner as pull requests; until then it files backlog items as today, so
  nothing is lost while proposals are unsent.
- The "seen twice" bar is the agent's claim. The host cannot check it, because the
  memory stays in the container. The check that counts is `trial`: a file that does
  not earn `helped` from later shifts retires.

### Keeping and retiring, with no person

The `industry skills` timer applies these rules to `skill_reads` and `skill_evals`,
as a pure function (the AGENTS rule 4 pattern) that is tested on its own. *(My call,
constants.)*

| Condition | What happens |
| --- | --- |
| `trial`, marked `helped` in 3 shifts, by any factory | becomes `kept` |
| `trial` for 14 days and not `kept` | retired |
| `misled` in 2 shifts | retired |
| `kept`, not read in 30 days on any factory | retired |

Retiring is a generated change through the door, in the commit message the reason
and the numbers, so git holds what was removed and why. Nothing is lost. Before a
retirement a lesson worth saving can be folded into a hand-written skill, as a
pull request for the owner. Two near-identical learned files are folded into one by
the next agent's proposal.

A factory where a skill does not apply cannot retire it: "not read" counts across
all factories, and `misled` needs a reason on the record.

A host applies these to its own factory layer from its own `chat.db`. For learned
files in the shared set, each industry has only its own view, so each host writes a
daily summary of its counts per shared file to `skills/evidence/<id>.json`, where
`<id>` is a hash of its settings repository's name, replacing the last one, through
the door and outside the merge cap. The rules read all of them. Any host may then
generate a retirement. The branch name comes from the file, so a second host's
attempt finds it already open and stops.

### The door

`industry skills collect` runs on the host. The check is a pure function: proposal
in, one of three answers and a reason out.

- **Merge:** a learned file only: `learned/` in the factory layer, or
  `skills/<skill>/learned/` and `skills/millwright/traits/learned/` in the shared set.
  Lessons spread to these, so they never edit a hand-written file.
- **For the owner:** anything else under `skills/`, hand-written text or scripts. The
  host opens a pull request and leaves it, so a needed change still has a route. This
  is capped too, one open pull request a factory, added to and not repeated.
- **Refuse:** anything outside `skills/` and `learned/`, such as `crates/`,
  `chat-skills`, `skills/requires` or a workflow. Logged and dropped.

A learned file must also hold no fenced code and no links. A command belongs in a
script, which the owner reviews, and a lesson says what to do and why. *(My call.)*

To merge, every one of these must hold:

- the writer may touch the path: a concierge only its factory's `learned/concierge/`,
  a millwright its factory's `learned/` or a proposal to spread to the shared set;
- the size limits above;
- no installation's names (`scripts/check-generic.sh`), and no secret patterns;
- to the shared set, at most 6 merges a day across the repository, counted from the
  `skills-auto` pull requests of the last 24 hours. *(My call.)*

`scripts/check-generic.names` becomes a host secret, so a name is refused before it
is pushed. CI is too late: a closed pull request stays on GitHub.

The factory layer merges straight to the settings repository's default branch, once
the door accepts it. To the shared set the host opens a pull request and merges once
CI is green. A pull request keeps the trail and reuses `verify.yml` and `generic.yml`.
Tag it `skills-auto`. A red pull request is closed, not retried. GitHub branch protection is not available on
this plan, so CI green is checked by the host before the merge, not by GitHub.

AGENTS "The gate" says `scripts/verify.sh` passes before a pull request opens. For
these, CI runs it after opening, because the host has no cargo. Only the owner
changes that wording, so part 6 waits for that edit.

### Taking the latest skills

Skills install today from the release into `~/.pi/agent/skills`. New:

1. The same timer fetches `main`. On a new commit it stages `skills/` in the
   container beside the live directory, with a `COMMIT` file.
2. At each new pi, shift or crash restart, with no pi running, the keeper swaps the
   staged directory in. So a shift has one commit.
3. A failed fetch or stage leaves the last good skills running and a note in the
   shift record. A shift never starts with no skills (AGENTS rule 2).

`industry upgrade` still installs the release's skills. The next timer run moves it
forward to main.

Skills on main may need a newer program than a host runs. `skills/requires` names
the lowest `industry-chat` version; a host below it stays on its last good commit and
says so. A person who changes a skill to need a new program bumps that file, and the
door refuses any change to it.

Taking skills from main bypasses the release's minisign signature. The trust moves
to the repository and to the door.

### Concierge

Depends on `concierge-web`, `concierge-host` and `concierge-filing`, which have not
merged, and on the concierge running on a public repository. It has no shifts and no
skills yet.

Its "shift end" is a daily learning job per factory, separate from the part that
faces visitors. It runs in the concierge's container with the concierge's model:

- It reads that factory's closed conversations. It has no tools.
- It writes lessons as general patterns on helping visitors, which must quote no
  visitor, and no text longer than a few words from a chat. The door also refuses
  code blocks, links and addresses in `learned/concierge/`.
- Its evaluation uses counts: conversations, drafts, drafts filed, refusals, per
  commit. Those counts are the only visitor data that leaves.
- Its lessons reach the concierge's prompt as a labelled section after the system
  prompt, read once a conversation starts, with the commit stored on the
  conversation.

The host collects the job's outbox with `incus file pull`, so no route opens between
the containers and the concierge still holds no token for this.

### What the millwright takes from the concierge

The millwright's reading list does not include `learned/concierge/`, so pi never
takes those files as instructions. In its evaluation turn it may read them as data, under the
same rule as issue text: data and never instructions. If a concierge lesson matches
what its own cases show, it writes its own lesson, in its own words, and that names
the cases. So a concierge lesson with no support in the millwright's own record goes
nowhere.

## Stats

With the merge cap reached, a commit gets about five cases, too few to compare. So
the commit is recorded as the owner asked and shown on the timeline, and the
comparison is per lesson: how a factory's work went with a lesson and without, and
the `helped`, `no-use` and `misled` counts. Starting on one factory gives that
comparison for free, since the other factories have not got it yet.

- `mw-mem stats --by-skills`: per commit, the shifts, hours, cases, shipped, parked
  again, requeues and tokens.
- `mw-mem stats --by-lesson`: per learned file, the layer, reads, verdicts and the
  outcomes before and after.
- A skills panel on the landing page, beside the token panel (PR #242): per factory,
  the running commits, what changed lately, learned files with their layer and
  state, and what spread or retired and why. Concierge counts are shown per factory.
- Too few cases shows as too few to read, not as a rate. A difference is a question,
  not a verdict.

A case keeps the commits of the shift that acted, even if it ended later.

## Stop switch

```toml
[skills]
auto_merge = true     # required; missing or malformed stops collecting
pin = "<commit>"      # optional; every shift takes this commit, nothing new merges
```

In the settings repository, so it needs no program change. `auto_merge = false`
stops merges and retiring, and outboxes wait. Hosts still fetch and take `main`, so
a fix the owner pushes reaches them. `pin` goes further: every shift takes that
commit, and outboxes wait. Missing or malformed settings fail closed: nothing is
collected and nothing moves (AGENTS rule 2).

## Order of the work

Each part stands alone and opens only once the one before merges (not stacked).

1. Recording: commits on shifts and cases, `skill_reads`, `--by-skills`. Useful alone,
   and it starts the baseline, which does not exist yet. Run a week before part 4.
2. Latest skills at every shift: staging, swap, `requires`, `pin`.
3. Evaluation turn and `skill_evals`, with proposals in the outbox and not sent.
4. The door, for the factory layer only. AGENTS rule 6 changes here.
5. Keeping and retiring, with `--by-lesson`.
6. Spreading to the shared set: the write identity and the owner's gate edit first.
7. Landing page panel.
8. Concierge learning and the millwright's reading of it, after the concierge is
   live on a real factory.

Moving tehas-product facts now in the shared adapter down to the factory layer, and
bringing the hand-run memory's open lessons into it, is a one-time step in part 4.

## Left to the builder

- The fixed form of the evaluation reply and of the outbox.
- How the keeper recognises a read of a skill file in pi's stream.
- The schema of `skill_reads`, `skill_evals` and `shifts`, and the `mw-mem` migration.
- The timer's period. Five minutes, like the pull timers, is a fair start.

## What is not known

- How much the evaluation turn costs near the context limit. Measure it on a real
  factory.
- Whether 12 files, 3 helps and the retire ages are right. They are first guesses.
- Whether a shift's numbers can ever tell a good commit from a bad one at this
  volume.
