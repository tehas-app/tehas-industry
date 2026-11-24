# Handover: industry to coding standard v2, for v2.0.0

Date: 2026-11-21. Status: forked at 033fd78a (v1.0.0 and this plan), in
step I0. Start a session on this work here. It ships in a trio with
tehas-obeya 1.0.0 and tehas 2.0.0 ("Released as a trio").

The owner's direction (2026-11-21): every codebase of the tehas system
moves to **coding standard v2**, the architecture method. tehas-obeya goes
first, for its v1.0.0. Industry follows: once v1.0.0 has landed, the
codebase is refactored to coding standard v2, and the result is
**v2.0.0**.

- **v1** is whatever the code is now. There was no formal definition.
- **v2** is the architecture method: the rules R1 to R10 below, enforced
  by the architecture test and reviewed against
  `docs/architecture-review.md`. Its definition is in tehas-docs,
  `wiki/decisions/architecture-method.md`. This file carries what the
  work here needs.

The aim is a more resilient architecture, **not a new code style**. The
style in `AGENTS.md` stays as it is. Resilient means:
- a supplier changes, one module changes;
- a supplier fails (an outage, a rate limit, an odd answer), and industry
  carries on and reports it once;
- a crash loses nothing;
- a contract changes without a flag day.

Keep it light: no rules on function length or naming, and no rewrite.

## Before the fork

1. **Wait for v1.0.0.** It is in the works (`docs/plans/2026-11-19-v1.0.0.md`).
   The tag is the owner's. This plan stays out of main until then: it is
   pull request #1535, which waits for the tag so that it does not land
   during the v1.0.0 freeze (the owner, 2026-11-21).
2. **Land this plan.** Once the tag `v1.0.0` exists, bring #1535 up to
   date with main, let the gate pass, and merge it. That merge is the
   only commit between v1.0.0 and the fork.
3. **The gate on the branch.** `verify.yml` runs on every pull request,
   whatever its base, so pull requests into the branch pass the gate in
   CI. The architecture test runs as its own job,
   `.github/workflows/architecture.yml` (#1544, at the owner's request):
   on pull requests into the branch it runs the script's tests and the
   script with `--force --base`. Only the owner changes the gate (AGENTS.md,
   "The gate").

## How the work runs

1. **Fork.** Create `refactor/coding-standard-v2` from main at the merge
   of #1535, which is v1.0.0 and this file, and push it. Write the fork commit in the log at the end of
   this file.
2. **Work in pull requests into the branch.** Each step below is one or
   more pull requests whose base is `refactor/coding-standard-v2`, each
   small, behaviour-keeping and through the gate on its own. Merge them
   into the branch as they pass, by squash: the repository allows squash
   merges only. A move pull request keeps its edits to the moved files
   small, so git's rename detection follows the move inside the squashed
   commit and a 1.0.x patch port can follow the rename (decided
   2026-11-22, after a merge commit was refused).
3. **New work stays off industry meanwhile** (the owner, 2026-11-21: a
   branch with a freeze). From the tag v1.0.0 until the branch merges,
   nothing new starts on main. 1.0.x patch releases continue from main
   for fixes that must land: critical, high and medium bugs, security.
4. **Port what lands on main.** When a fix lands on main, merge
   `origin/main` into the branch in a pull request of its own, "Port
   main @ <sha>", as soon as it lands. Never rebase or force-push the
   branch: others' pull requests are based on it. Write each port in the
   log.
5. **Finish.**
   1. The last pull request into the branch writes `v2` in
      `.tehas/coding-standard` (see "Done").
   2. Once the trio is ready (see "Released as a trio"), one pull
      request from `refactor/coding-standard-v2` into `main`. The
      repository allows squash merges only, so main is fast-forwarded to
      the branch's tip, which has main merged in by the last "Port main",
      with a plain push (no force), and the pull request shows as merged.
      Every step's commit stays in main's history.
   3. The version becomes 2.0.0 in `crates/industry/Cargo.toml` and
      `Cargo.lock`, in a bump pull request (AGENTS.md, "Releasing
      industry").
   4. The tag waits for the owner's word, with the trio's.

**No tags from the branch** (the owner, 2026-11-22). Nothing is tagged
from `refactor/coding-standard-v2`, release candidates included. The work
goes on in the branch, and the owner says when anything is tagged. This
replaces the release candidates allowed on 2026-11-21. Main's 1.0.x patch
releases go on as before.

The architecture test reaches industry in step I0. While the branch is
open, `.tehas/coding-standard` says `v1`, so the test is skipped. Run it
on every pull request into the branch:

```
python3 -I scripts/architecture.py --force --base origin/refactor/coding-standard-v2
```

The pull request that lowers a count lowers its `max`. A `max` is never
raised without a new `why`.

## What must keep passing

Every pull request: `scripts/verify.sh`, the whole gate, as AGENTS.md
says. During a change, `cargo xtask quick`. The vendored tehas files stay
as `cargo xtask tehas pull` wrote them. The surface test
(`crates/xtask/tests/it/surface.rs`) holds `api/surface-1.0.txt` until
step I9. A public name may go before I9 when the owner's 2.0 decision
removes the thing it names and the contract's "Changed in 2.0" lists it
with its readers; the file is then written again and the name added to
`retired.names` (#1550, #1577). **The tests decide what the behaviour is**: a step that changes
what a test asserts, other than moving a test to a port's fake, is wrong.

Hard rules that bind every step (AGENTS.md):
- a factory is reached only through the factory API;
- fail closed;
- never stop a running cycle;
- the priority decision is a pure function;
- no secrets;
- nothing merges into main on its own.

**What may change in v2.0.0.** A major version may change the contract
(`docs/contract.md`): the owner allowed APIs to change in v2.0.0
(2026-11-19). This work changes it only where the refactoring needs to,
and each change is:

- named in the pull request and listed in the contract's "Changed in
  2.0" section (step I9);
- added beside the old term first and removed only in I9 (expand, then
  contract);
- agreed with its readers. Obeya calls the `/obeya/*` routes, tehas-e2e
  builds `factory-api` at a tag (AGENTS.md, "End-to-end tests"), the
  factories' dashboards read the host bridge, and the skills in this
  repository call the commands.

A change to the factory API, which is tehas's, is proposed in tehas, as
hard rule 1 says.

**Out of this work:** every adapter but GitHub's (the owner, 2026-11-22).
The ports are built general enough for a second supplier and no further
(R2): the ticket port for GitHub and Jira, the blueprint and code host
ports for GitHub and GitLab. GitHub is the only adapter. See "Released as
a trio".

## Released as a trio

The owner decided on 2026-11-21 that the three releases completing coding
standard v2 are tagged together: tehas-obeya 1.0.0, tehas-industry 2.0.0
and tehas 2.0.0 (tehas-docs, `wiki/decisions/architecture-method.md`,
§10.1). For industry that changes this plan in six ways.

1. **2.0.0 carries everything.** Coding standard v2, the GitHub adapter
   on the split ports (tehas-docs, `wiki/decisions/adapters.md`), the
   event system (tehas-docs, `wiki/interactions/plugins.md`, "Events in
   2.0.0") and the rename of tehas to tehas-factory. See "The adapters",
   I11 and "The rename" below.
2. **The branch stays unmerged until the trio is tagged.** Main stays the
   stable line and ships 1.0.x patches; each is ported into the branch.
   Nothing is tagged from the branch, release candidates included, until
   the owner says (2026-11-22, replacing the release candidates allowed on
   2026-11-21). The merge into main, the bump and the tag wait for the
   trio, and the tag for the owner's word.
3. **One set of ports, from tehas.** The owner decided on 2026-11-21:
   one shared set of ports, defined in tehas at T4 with the adapter API,
   and adopted here at I4 (tehas-docs §10.1). Since 2026-11-22 they are
   three: tickets, blueprints and the code host (see "The adapters"). I4
   waits for T4. What industry needs of the ports is written in
   `docs/specs/2026-11-21-ports-needs.md`, which tehas reads before it
   drafts.
4. **The gate of the trio.** Every rule at conformant, graded by a fresh
   reviewer and confirmed by a person, with no departure or raised floor
   written to make a date. The contracts between the three are final:
   industry's `/obeya/*` routes, the host bridge and the gateway's wire as
   Obeya reads them; the factory API as `factory-api` reads it; the ports.
   tehas-e2e passes the three tagged versions together.
5. **Coordination.** A session in tehas-docs oversees the three. Each
   point above where industry meets another repository is settled with
   it before it merges. work-a7 is the trio's program manager (the owner,
   2026-11-22), and the leads are tehas-9d (tehas), tehas-industry-ea
   (industry) and tehas-obeya-44 (Obeya). No tag is made without
   work-a7's go.
6. **tehas 2.0's files before its tag.** Since nothing is tagged from
   tehas's `refactor/coding-standard-v2` before the trio, industry tracks
   tehas 2.0's `api/` files (`tehas answer`, the shared ports, the event
   schemas) with `cargo xtask tehas pull --commit <sha>`: one commit on
   that branch, by its full sha, unsigned, with a MANIFEST naming the
   branch, the commit and `unsigned`, as tehas-obeya does for its kit
   (tehas-obeya#64). The vendored job (`cargo xtask tehas check --base
   "$BASE_REF"`) takes that form only on a pull request into this branch,
   where it runs `check --branch --again`. On a pull request into main or
   a push to main it refuses it, so the job is red there while the folder
   is a commit pin, and the trio is not merged into main while it is red:
   the folder is pulled from tehas's signed v2.0.0 first. Pull again
   whenever industry needs a newer tehas commit.

### The adapters

v2.0.0 abstracts GitHub so one codebase reaches it and its peers through
adapters, with code and tickets possibly in different tools. For industry:

- **Three ports** (the owner, 2026-11-22). The I4 ports are that
  abstraction, and tehas's are three:
  - **tickets**, the work level: epics, stories, approval, priority,
    release targets;
  - **blueprints**, the issues: technical design, the plan, technical
    discussion;
  - **the code host**: changes, checks, merges, tags, releases.

  Tickets and blueprints are close but kept apart in the API, since many
  organisations keep tickets in Jira and build in GitHub. The split is
  drawn at tehas T4, so 2.x does not break it.
- **The setups.** A code host is always there (GitHub, GitLab or
  Bitbucket). Tickets come from that code host or from Jira. Never Jira
  alone. Blueprints are always the code host's issues.
- **Only the GitHub adapter is built** (the owner, 2026-11-22). It answers
  all three ports: tickets from issues, labels and milestones, blueprints
  from the same issues, and the code host. No other adapter is in 2.0.0.
- **The contract names the act, not the label.** Approve, block, plan,
  refine are ticket terms; labels are the GitHub adapter's answer, a
  transition would be Jira's.
- **Identity per adapter per industry.** The authorisation rule (the
  account behind a change, checked against an allowed list, with the
  history of changes) is a question every ticket adapter answers.
- **The adapter API is defined in tehas.** Industry either vendors it, as
  it vendors tehas's files with `cargo xtask tehas pull`, or keeps ports
  of its own in the same terms (point 3 above).
- **Settings at two levels.** The industry's choice of adapter is set in
  settings (I5), with a factory's own adapters in its settings winning.
- What industry needs of the three ports, and which operations are
  ticket level and which blueprint level, is in
  `docs/specs/2026-11-21-ports-needs.md`.

### The rename

tehas becomes tehas-factory in v2.0.0, and `tehas-app/tehas` is later
reused for a get-started repository, which ends GitHub's redirect. Every
reference in industry moves before that. A step, I10, after I9:

- Grep the whole tree for `tehas-app/tehas` (not a list): the constants
  in `crates/industry/src/host/front.rs` and `crates/xtask/src/lib.rs`
  and the settings' `RELEASE_REPO_DEFAULT`, the docs and skills, and the
  tests. Industry's own `api/*.schema.json` ids name tehas-industry and
  stay. I9's "What tehas 2.0 removes" has the full list.
- The settings default is a contract change (I9 lists it): the I12
  config rewrite turns a host's explicit `tehas-app/tehas` into
  `tehas-app/tehas-factory` and reports it.
- tehas-industry-infra-example follows the 2.0 schema and adapters in one
  pull request of its own.

Done when: nothing outside `retired.names`, the vendored files and the
docs' history names `tehas-app/tehas` as the factory's repository.

### Additions to the steps

- **I0.** Copy `scripts/architecture.py` and its test from tehas-obeya's
  `refactor/coding-standard-v2` at the commit that fixes the ratchet (a
  narrowed check under the same id, a `max` above 0 without a `why`), not
  from main; name that commit. `docs/architecture-rubric.md` is a verbatim
  copy of the method's §3 rule texts and both §9.2 tables, naming the
  tehas-docs commit. CI as Obeya does it (tehas-obeya PR #45): pull
  requests into the branch run the test with `--force --base`, main is
  unchanged. That is a gate change, the owner's.
- **I6.** "No caller builds `tehas` arguments" adds the `Factory` handle
  and moves every caller onto it or onto factory-api's builders (expand).
  It removes nothing: `factory_api::LimitSet::args`, which tehas-e2e's
  `tests/allowance.rs` uses with `Api`, `LimitShow` and `LimitState`,
  stays until I9.
- **I6, second part.** gate-client does not fold into factory-api: it
  asks industry's gate, not a factory, half of what it reads is industry's
  own, and it runs on tokio, which factory-api does not depend on (R1,
  R8). Its reads are typed instead: the factory's are named in gate-client
  with factory-api's types, and industry's own (status, usage, the gate's
  history) read an `Answer` into the caller's type. `Answer` still holds a
  `Value` inside until I8 types those three. The owner decided on
  2026-11-22 that gate-client stays separate and typed, as done here: I7
  does not fold it into factory-api. engineer's factory traits stay: they read MCP, not
  the command line, and are already in engineer's terms; their adapter
  moves with the typed MCP reads into the `mcp` crate at I8. Both reasons
  are in `docs/architecture.md`, under Ports.
- **I9, the builders.** The old argument builders of factory-api
  (`LimitSet::args` and the rest) go once nothing uses them, and their
  tehas-e2e pull request goes with that removal (the owner, 2026-11-21).
- **I9.** The readers of a changed term are Obeya, tehas-e2e,
  tehas-yokoten (the archive wire), tehas-om (the gateway route and its
  keys), the dashboards and the skills. Any change to `/obeya/*`, the host
  bridge or the gateway's wire has an Obeya issue before it merges.
- **I9, e2e for Obeya's seam.** tehas-e2e drives Obeya 1.0 against
  industry 2.0 for the trio's gate: the `/obeya/*` routes, the host
  bridge, the gateway. Industry writes what e2e lacks today: a way to
  build or fetch industry and run it in a throwaway home. The scenarios
  come from the Obeya session.
- **I9, the Protolab.** tehas 2.0 removes the Protolab (tehas step T14,
  tehas#2826, the owner's decision of 2026-11-22), and industry goes
  first (#1577). What goes: factory-api's `Status::prototypes` and
  `Prototype` (`issue`, `built_at`), queue's `tehas:prototype` label
  (held apart in `label::DROPPED_UPSTREAM` until tehas's T14 is vendored),
  and the Protolab's page on the ticket page. The ticket page's first
  stage stays and is renamed Idea (the owner, 2026-11-22): key `idea`,
  mark `now` until the ticket is in line, with the box on it, `done`
  after, closed ones included; the `skip` mark goes, and tehas adds no
  `tehas:idea` label. `label::DROPPED_UPSTREAM` loses `tehas:prototype`
  when tehas drops it; T14 (tehas#2877, vendored at 6625b5f2) kept it in
  `labels.tsv`, so it stayed held apart. Done: tehas#2899 dropped the label
  and the prototype kind (vendored at 40ee4124), so the hold had nothing
  left to hold and went with its test, and `tehas:prototype` and
  `DROPPED_UPSTREAM` are in `retired.names`. Its readers: the workshop's ticket page,
  and Obeya, whose progress lines carry the renamed stage
  (tehas-obeya#80). `factory create` starts the edge router where
  `tehas-preview.timer` is enabled, no longer asking for
  `tehas-protolab.timer`. tehas-e2e uses none of it. The Protolab is
  parked, not abandoned: `docs/specs/parked-protolab.md` records what
  industry had and how to bring it back.

## The rules (coding standard v2)

| Rule | Must hold |
| --- | --- |
| R1 One owner per piece of knowledge | A supplier's paths, fields, documents; a file's layout; a set of state words: each written in one module |
| R2 Ports in our terms | Outside systems behind traits named for what industry needs, not `call(method, path, Value)`; the adapter alone knows the supplier; general enough for two suppliers, no further |
| R3 Pure core | Decisions are pure functions; effects at the edge, journalled where a crash would lose work |
| R4 Typed seams | No `serde_json::Value` across a seam; parse at the edge, every read field required, refuse what does not parse |
| R5 Deep modules (should) | Small public surface against what a module hides; group by knowledge, not by kind of code; no pass-throughs, no god crates |
| R6 Failures in the adapter | Time limits, retries, the points budget and edge cases inside the adapter; a few named outcomes out of it |
| R7 Tests at the interface | Tests drive the ports' fakes, never GitHub's paths; adapters have contract tests on recorded samples |
| R8 Inward dependencies | The core uses nothing of the shell or the adapters; the crate graph holds it |
| R9 Expand, then contract | A new form beside the old, callers moved, the old removed in v2.0.0 |
| R10 Small steps | Behaviour kept; each step its own pull request |

## Where industry starts

The review behind this plan was made at 44735424 and re-measured at
1c56d28b (v1.0.0-beta.6) with the architecture test's draft checks. The
counts are from grep and approximate. Re-measure at the fork.

**Already as v2 asks:**
- decision, queue, control, ticket-text, gateway, model-client and
  concierge are deep;
- labels have one owner, `queue::ticket::label`, tested against the
  vendored `labels.tsv`;
- factory-api owns the factory API's shapes for every consumer;
- the surface list already holds the contract the way R9 needs.

**Where it departs:**

- **github-client is a transport, not a GitHub module.** Its `call` takes
  a method, a path and a JSON body and re-exports hyper's types. The
  callers write the requests: about 90 REST paths and about 90 GraphQL
  lines outside it, 51 of the paths in workshop and 27 in millwright.
- **Every consumer writes its own GitHub port:** about 11 narrow traits
  (millwright 5, workshop 3, engineer 3, e.g. `engineer::finder::Github`,
  `workshop::ticket_chat::Issues`), two `Gh` implementations (blocking and
  async), and `struct Pull` defined 5 times. Some ports return `Value` "in
  the shape of `github::ISSUE_QUERY`".
- **No one owns the GitHub budget.** github-client caches, but what to read
  is chosen in each crate. Workshop's issue query is 64% of an
  installation's points (`docs/plans/2026-11-19-github-reads-v1.1.0.md`).
- **settings is shallow and its writer lives elsewhere.** About 230 public
  items in one lib.rs, and `industry/src/edit.rs` writes the same TOML
  files itself.
- **A factory is reached three ways:** industry's `Backend`, gate-client,
  and engineer's own traits.
- **Two god crates.** workshop (about 36k lines) and industry (about 29k)
  have tests that reach into 42 and 39 of their modules: their interface
  is their internals.
- **Untyped data everywhere:** about 540 function signatures carry
  `Value`.
- **Label words outside their owner:** 17 places.
- **One effect in a pure crate:** rubrics reads its files itself
  (`crates/rubrics/src/lib.rs:321`).

**Draft checks and their counts at 1c56d28b:**

| Check | Rule | Count | Aim |
| --- | --- | --- | --- |
| `github-paths` (REST paths, `/graphql`, the API host outside github-client and github-app) | R1 | 90 | 0 |
| `github-graphql` (GraphQL documents outside them) | R1 | about 91 | 0 |
| `label-words` (`"tehas:..."` outside `queue/src/ticket.rs`) | R1 | 17 | 0 |
| `pull-structs` (`struct Pull`) | R1 | 5 | 1 |
| `untyped-signatures` (`Value` in a signature) | R4 | 544 | 0, or a floor written in `docs/architecture.md` |
| `untyped-fields` (`Value` in a public field) | R4 | 20 | 0, or a floor written |
| `core-effects` (decision, queue, control, ticket-text, rubrics) | R3 | 2 | 0 |

A floor above 0 is allowed only where `Value` is the honest type, and is
written down with its reason. Examples: the adapter's own parsing, a
stored JSON column inside its store, a pass-through of a document
industry does not read. The GraphQL pattern is a first draft; tighten it
in I0 before it counts.

## The steps

In this order, except that I4 waits for tehas's T4 (point 3 of
"Released as a trio"). Meanwhile the steps that do not need the ports go
first, in parallel where they do not touch the same files: I2, I3, I5,
I6, the parts of I1 and I8 that do not touch GitHub, and the part of I11
that needs no port. I12 runs beside them in its annex's order, from its
first pull request (the upgrade rewrite and the config check); its last
ones wait for the trio's signed pull and I9's contract step. I3 to I8 may
overlap where a type and its port go together. Each "Done when" is
checked before the next step leans on it.

### I0. The test, the rules, the map

- Copy `scripts/architecture.py` and its test from tehas-obeya main as
  they are, and name the commit they came from in the pull request. The
  script is the same file in every repository.
- `architecture.toml` with the checks above, tightened, at the fork's
  counts.
- `.tehas/coding-standard` with `v1`.
- `docs/architecture-review.md`, copied from tehas-obeya.
- An architecture section in AGENTS.md: the rules in short, the test, the
  review questions.
- The test as a job of the gate. That is a gate change, so ask the owner
  first.
- A **Knowledge map** in a new `docs/architecture.md`: each piece of
  knowledge, its owner, where else it is known with counts; each port,
  its adapters, its fake; the crate graph.
- A **Contract** section there: what v1.0.0 froze, and which of it this
  work expects to change.
- `docs/architecture-rubric.md` (the grading below) and a **Grades** table
  with the baseline grade as its first row.

Done when: the test holds at the fork's counts, the map lists every
outside system and every port, and the baseline is graded.

### I1. Fakes and tests at the ports

A fake of each port (tickets, blueprints, the code host), written
against the ports of I4 and used by the tests in place of recorded
GitHub calls. Done with I4, in the
same pull requests: a port and its fake change together. Before a crate's
GitHub calls move, its tests move to the fake. The adapter's own tests
keep GitHub's shapes, as contract tests on recorded samples.

Done when: no test outside github-client names a GitHub path or document.

### I2. One vocabulary for ticket states

`queue::ticket` already owns the labels. Every other crate says
`State::Ready`, not `"tehas:ready"`.

Done when: `label-words` is 0.

### I3. The pure crates stay pure

rubrics takes its files from its caller. Check the others the same way.

Done when: `core-effects` is 0.

### I4. Adopt tehas's ports, with the GitHub adapter

Three ports, as tehas draws them at T4 (the owner, 2026-11-22):

- **A ticket port**, the work level: epics and their parts, stories,
  states, approval, priority, release targets (milestones today),
  blockers, the account behind a change and its history.
- **A blueprint port**, the issues: technical design, the plan,
  technical discussion; an issue's body, its comments and their editors.
- **A code host port:** changes (pull requests), branches, checks,
  merges, tags, releases, tokens.

Only the GitHub adapter is built, and it answers all three: a GitHub issue
is a ticket and its blueprint at once. The ticket and blueprint ports stay
separate traits all the same, so a Jira adapter for tickets can come later
without changing them. Allowed setups: a code host always, tickets from it
or from Jira, never Jira alone.

The three replace github-client's raw calls, github-app's and the consumers'
11 traits, and the 5 `Pull` types become one. The GitHub adapter owns
every path, document and field, the paging, the retries, the time limits
and the **points budget** (R6). An outage or a rate limit is handled
there, and reported once.

The ports are tehas's (T4), one set for both, with the adapter API.
Industry writes what it needs of them first
(`docs/specs/2026-11-21-ports-needs.md`), and tehas's session reads that
before it drafts. How industry takes the ports in (vendored like tehas's
other files with `cargo xtask tehas pull`, or another way) is settled
with that session and written in a spec under `docs/specs/`. Industry's
GitHub adapter answers them. Move one consumer crate at a time: engineer,
millwright, workshop, industry.

Done when: `github-paths` and `github-graphql` are 0, `pull-structs` is 1,
a fake code host that times out or rate-limits leaves the queue and
the workshop running, with one report, and a test runs the queue with
tickets from one fake and blueprints and changes from another.

Written departure (the lead's ruling on slice 21, #1714): the concierge and
the wizard keep github-client's `anonymous::Anonymous` until 2.1. GitHub's
GraphQL has no anonymous reader, so the adapter's `work_item` and `search`
cannot answer a stranger, and the concierge's gate reserve must stay on
one transport with the same numbers (six a factory and four). Slice 23
keeps anonymous.rs and its public items; docs/architecture.md's R2
departures list them.

### I5. settings owns its files

The settings crate writes what it reads: `industry/src/edit.rs` moves
into it. Its few views per consumer, in place of 230 public items, move
to I7, the carve.
It is where the industry's choice of adapter will be set later.

Done when: no crate but settings opens `industry.toml` or `factory.toml`.

### I6. One factory client

gate-client folds into factory-api as one `Factory` handle over
`Backend`. engineer's own factory traits go. No caller builds `tehas`
arguments. The second part decided otherwise for gate-client and
engineer's traits: see "I6, second part" under the additions to the steps.

Done when: a factory is reached one way, and the check that holds it is
in `architecture.toml`.

Where it stands after the second part: industry and fleet reach a
factory's command line one way, the `Factory` handle over `Backend`
(fleet through its own `Ssh` backend), and `factory-one-way` (0) holds
it. It does not hold for millwright, which still reaches a factory over
ssh with shell lines (`tehas_on_host`), the arguments from factory-api's
builders; that is beside `Backend` until millwright has a backend of its
own, and the check does not see it. The MCP reads and the gate are other
seams (see the I6 note above).

### I7. Carve the god crates by knowledge

- workshop into GitHub sync (which goes to the ports), web, sessions and
  auth.
- industry into the loop, provisioning and the host.
- Fold the shallow crates: control, github-app, web-kit. gate-client
  stays a crate of its own, separate and typed, and is not folded into
  factory-api (the owner, 2026-11-22; see "I6, second part").
- settings into a few views per consumer, in place of 230 public items
  in one lib.rs (from I5).

Each piece gets a small public surface, and its tests move to it.

Done when: no crate's tests reach into more than a few of its modules,
and the crate graph holds R8.

#### The owner's choices (2026-11-22)

The session drafted three carves ("fewest moves", "knowledge first",
"ports first"), had two judges rank them, and put a decision brief to the
owner. The owner chose:

- **The carve:** "ports first", as the brief wrote it, with the grafts
  from the other two. It is the table below.
- **D1, gate-client:** it stays its own crate, typed, as #1553 left it.
  The brief proposed folding it into factory-api as a `Gate` backend; the
  owner did not take that. So the brief's step 3 is dropped, with the
  typed gate words in `wire::gate` that came with it, and factory-api
  gains no item in I7.
- **D2, web-kit:** split by knowledge into `net`, `site` and
  `settings::secrets`. web-kit goes.
- **D3, `limit_known`:** it stays in industry-loop (it is in
  control/src/lib.rs today, so the rename of step 11 takes it there), and
  provision depends on industry-loop for it. It does not become a
  factory-api item.
- **D4, "a few modules":** at most 5 of a crate's modules named by its
  tests. The check `tests-reach` measures it (see "Checks" below).
- **D5, names:** `net`, `site`, `workshop-sessions`, `workshop-auth`,
  `workshop-sync`, `provision`, `service-containers`, `industry-loop`
  (`loop` is a keyword), `industry-host`.
- **D6, the fallback:** if the 210 s gate budget breaks, merge pairs:
  workshop-sessions with workshop-auth, provision with
  service-containers.

#### The target crates

| Crate | Takes | Public surface | Depends on |
| --- | --- | --- | --- |
| net (new) | web-kit `connect.rs`, `settings/src/safe_hosts.rs`, `now()` (until R3 injects clocks) | `https`, `https_only`, `https_tuned`, `Https`, `Resolver`, `safe_hosts::*`, `now`; about 12 items | none |
| site (new) | The rest of web-kit (reply, gzip, modules, theme) and workshop `markdown.rs`. `kit.js` stays in `crates/workshop/assets` | The answer helpers, `gzip`, `modules::plain`, `theme::*`, `markdown::render`; about 30 items | none |
| files (new, I4 slice 3D) | settings' `lock.rs` and `atomic.rs` (`lock_as`, `Held`, `Locked`, `write_atomic`) and github-client's ledger's copied lock and staged write | `lock_as`, `Held`, `Locked`, `Lock` (mode, refuse links, wait to a bound), `write_atomic`, `write_atomic_counted`, `TRIES`; 7 items. settings re-exports its four at the root | none |
| settings | web-kit's secret readers (`secret`, `group_secret`, `group_mode_ok`, `hex`, `same`, `random`, `random_id`) as `settings::secrets`, and one view per consumer (the I5 hand-off). `is_login` goes to `queue::login`, where the login rule is (and `host/github_setup.rs`'s private copy goes); `is_tag` and `is_repo` go to queue too (step 4) | `load`, `check`, `edit`, `secrets`, one `view::<consumer>` each. The file structs and `*_key_env` stay in lib.rs, where the generator reads them. Under 60 items at the root, from 230 | net, decision, queue |
| github-client | github-app as `app` (one KEY const, one mint parse) | Today's `Client` plus `app::{App, Scope, ...}`. It becomes the ports' GitHub adapter at I4 | net |
| gate-client (kept) | Nothing: as #1553 left it, the gate's reads typed (D1) | As today | factory-api |
| factory-api (kept) | Nothing (D1) | As today; no item added | none |
| workshop-sessions (new) | session, rpc, pacer, shift, ask, scrub, scratch, shell, leftovers, feed, relay, `line` (Line, Kind), and `Sink`/`Input` from `web.rs`. It does not own `store.rs`: a `Keep` trait holds the ten store calls it makes (nine when written; `set_answer` was missed) | `Session`, `Spec`, `Keep`, `Passed`, `Waits`, `Line`, `Kind`, `PASS_PROMPT`; about 25 items | site, net, settings, queue, wire, factory-api |
| workshop-auth (new) | `auth.rs`, `presence.rs`. The GitHub exchange sits behind `SignIn { authorize_url, exchange }`. `Auth::gh()` (17 callers) goes | `Auth`, `Person`, `Seat`, `Served`, `WizardAccess`, `ObeyaAccess`, `Cookies`; about 20 items, from 86 | site, settings |
| workshop-sync (new) | github.rs and fields.rs (both whole until I4), milestones, ticket_chat, tickets, progress, flow, `obeya.rs` (with `obeya/says.rs`), assistant, news, watch, `store.rs` (typed blobs; implements `Keep`), the read halves of achievements, activity and liveness. New: `board.rs` (App's kept state and channels, the one place for I11's dispatcher) and `ports.rs` (Forge, Issues, Orders, Floor, Reads, the `SignIn` impl: the one place I4 swaps) | `Board`, `spawn`, `ports::*`, `Releases`, `release_tracker`. Wide until I4, written as an R5 departure | workshop-sessions, workshop-auth, github-client, gate-client, factory-api, mcp, model-client, queue, wire, settings, net |
| workshop (kept, binary and web) | Stays at `crates/workshop`: main, web.rs and web/*, wizard_api, pages, assets, fragment, the panels, attach, terminal, console, report. So ROUTES, WEB, FRAGMENT, `xtask web` and the import maps do not move | `industry-workshop`, plus `App` and `serve` for its own tests | workshop-sync, workshop-sessions, workshop-auth, site, net and the rest |
| provision (new) | create (with Runner and System), adopt, lifecycle, hold, journal, archive, analytics, history, disk, `backend.rs` (Incus), `github.rs` (whole until I4), and `provision::layout` (host layout, units, answers, release REPO and files, fleet's `layout.rs` and `releases.rs` copies) | `Runner`, `Step`, `Machine`, `create`, `adopt`, `lifecycle::*`, `Incus`, `disk::*`, `archive`, `layout::*`; about 60 items, from 88 in create.rs alone | factory-api, settings, wire, queue, github-client, net, industry-loop (D3 only) |
| fleet (kept) | Nothing new. It drops its copies (`layout.rs`, `releases.rs`) for `provision::layout` and the release names there, and its dev-dependency on industry, in step 12 | As today, less the copies | factory-api, github-client, queue, settings, net, provision |
| service-containers (new) | The workshop, wizard, obeya and concierge containers, toolchain, `host/names.rs`, their units. `workshop-skills` stays where it is, included by relative path | `*::create`, `names::apply`, `Toolchain`; about 15 items | provision, settings, github-client, patrol, site |
| industry-loop (crates/control renamed) | control (as pure `control/` modules), tick, status, alerts, liveness, line, reviews, usage, usage_db, refused, lock/load/save. `status::view` takes the installed skill repos as an argument. `Reader::from_secrets` moves to main.rs | `run`, `status::{Snapshot, View}`, `usage::Totals`, `lock`, `control::*` for tests; about 20 items | decision, factory-api, queue, wire, settings, gateway, github-client (reviews, until I4), net |
| industry-host (new) | `host/*` except `cli.rs` and `release.rs`'s `version`; `ops.rs` | `init`, `check`, `upgrade`, `secrets`, `github::setup`, `creds::layer`, `Op`; each returns `Result<_, Stop>` | provision, service-containers, fleet, github-client, settings, net, millwright (`creds::deploy_reader`, until I4) |
| industry (kept, binary) | main.rs, `host/cli.rs` (USAGE, parse), `release::version()` (stays: `env!("CARGO_PKG_VERSION")`), om, the millwright glue, the gate dispatch. ExitCode is built only here | The `industry` binary | all of the above |

Also: `industry/src/mcp.rs` is dead code and is deleted.
`industry/src/remanufacture.rs` folds into the remanufacture crate. fleet
takes `provision::layout` and the release names from provision and drops
its copies and its dev-dependency on industry, so fleet depends on
provision; provision names no fleet, since industry-host depends on both.

`is_repo` and `is_tag` go to queue, not wire: every caller of the two
already depends on queue (concierge and mcp do not depend on wire), and
`queue::milestone::Tag` already parses and orders tags (`tag-order`).
`is_tag` goes beside `Tag` in `queue::milestone`, and `is_repo` beside
the login rule in `queue::login`, which then holds the shapes of GitHub's
account and repository names until I4 gives them to the adapter. The
other crates (decision, ticket-text, rubrics, queue, wire, model-client,
mcp, gateway, millwright, engineer, wizard, concierge, patrol,
remanufacture, testing, xtask) keep their place; `docs/architecture.md`, "Crate graph",
draws today's graph and the target.

#### The order of pull requests

Each move is a pure `git mv` commit, with the edits in a separate commit,
for review. The pull request merges by squash (the repository allows no
other), so the edits to moved files stay small: git's rename detection then
follows the move, and 1.0.x patch ports follow the renames (see "How the
work runs"). Each pull request shows `cargo xtask surface
check` clean and every `architecture.toml` "Now" count it does not mean to
move unchanged, before and after.

**Tests before moves (R7).** Each crate's pull request, or a prep pull
request before it, first adds or moves the tests that drive the target
public surface and the new traits' fakes (`Keep`, `SignIn`, `Runner`),
green in the old crate. The `git mv` follows, and the tests move with it
unchanged.

**Patterns move with names.** Each step that creates or renames a crate
adds its name to the patterns of `core-inward`, `adapters-inward` and
`shared-inward` where that kind of crate is forbidden: a shared crate (net,
site) to `core-inward`; a shell crate (the workshop's three, provision,
service-containers, industry-loop, industry-host) to all three. A new
adapter or shared crate goes into the files of `adapters-inward` or
`shared-inward`. A path or name in another check's pattern moves too:
step 3 changes `web_kit::now` to `net::now` in `core-effects`.

1. **Docs and checks** (this section, the target graph, and the checks
   below at today's counts).
2. Fold github-app into `github_client::app`. Drop `GITHUB_APP` from the
   generator. Add `github_app` to retired.names.
3. `net`. Add `crates/net/Cargo.toml` to `shared-inward`'s files and
   `net` to `core-inward`'s pattern. `core-effects` reads `net::now` in
   place of `web_kit::now`.
4. `settings::secrets`. (web-kit's settings edge went at step 3, not
   here: the connector was its only reader, so `shared-inward` fell 1 to
   0 with net.) `is_login` moves to `queue::login` (github_setup.rs's private
   copy goes, and millwright's `pulls::is_login` asks queue), `is_tag` to
   `queue::milestone` and `is_repo` to `queue::login`; their callers move
   with them.
5. `site`. Delete web-kit. Add `web_kit` to retired.names,
   `crates/site/Cargo.toml` to `shared-inward`'s files in place of
   web-kit's, and `site` to `core-inward`'s pattern. AGENTS.md's two
   web-kit references (`web_kit::gzip` and `web_kit::modules`) change to
   site's paths in the same pull request.
6. Workshop prep inside the crate, so no crate yet: the store keeps typed
   blobs; add the `Keep` trait and `board.rs`; split the read and HTML
   halves of the panels; move `mask_secrets` into scrub.
7. workshop-sessions. Measure the time budget here and write it in the
   pull request. The secret token shapes get one owner here: scrub's
   `SHAPES`, millwright's `audit_agent::TOKEN_PREFIXES` and
   `file_issue::TOKEN_RE` disagree, and the shapes go to
   `settings::secrets`, which workshop-sessions and millwright both depend
   on (docs/architecture.md, R1).
   Done as a move: the twelve modules and `Sink` went, and no moved source
   changed. `line::shown`, the page's JSON of a line and the one reader of
   site's Markdown, stayed in the workshop as `web::shown`, so the crate
   depends on net, queue and settings only. Since #1568 the session's
   tests (session.rs, session_bounds.rs, waits.rs) run in
   workshop-sessions on `Kept`, the in-memory `Keep`, with `testing` its
   only dev-dependency, and one rule check runs on `Kept` and on the store.
   Only the tests that need the workshop stay there: waits_store.rs (the
   store's round trip), shell_command.rs (the built program), ask_tool.rs
   (millwright) and ask_readers.rs (the page's reader). The token shapes did not move:
   one table for the three changes what millwright's two refuse, a change
   of behaviour, so it is a pull request of its own. The modules moved
   still public (12), so the crate's surface is about 150 items, not the
   table's 25, until its tests are written against its root.
8. workshop-auth, with `SignIn`.
   Done as a move with a prep commit first: auth.rs and presence.rs went
   whole, and their tests with them. `SignIn { authorize_url, exchange }`
   is workshop-auth's, and the workshop's `GitHubSignIn` (github.rs)
   implements it with GitHub's authorize URL and the forge's settings (where
   people sign in, the App's client id and secret), so workshop-auth's
   `Sites`, the `Oauth` before, keeps only the landing site's origin; `Auth::gh` went, and the App holds the
   client a signed-in person's calls go through beside the sign-in
   (`web::SignedIn`). `ObeyaAccess` stayed in the workshop, as
   `workshop::obeya::ObeyaAccess`: its `not_on` is `obeya::says::NOT_ON`,
   which `obeya-sentences` keeps in one module, and Served is
   workshop-auth's trait, so only Obeya's module can implement it there.
   It goes to workshop-sync with obeya.rs at step 9. The crate depends on
   settings alone (the table's site is read nowhere in auth.rs). Its
   surface is still wide (auth.rs's 77 public lines), until step 17.
9. workshop-sync, with `ports.rs`. The OBEYA and OBEYA_SAYS paths move.
   board.rs moves only once its edges into the workshop are settled: it
   names `web::Sink`, which goes to workshop-sessions with step 7, and
   `pages::Known` and `usage::{Book, Usage}`, which the workshop keeps;
   those move next to `Board`, or into a module bound for workshop-sync,
   here, before the move.
   With OBEYA_SAYS move: `obeya-sentences`' allowed path, its what and its
   why; contract.md's `obeya-sentence` row and the path under its "Obeya's
   answers" sentences heading; and the contract.md release-tracker row.
   Done as a move with a prep commit first. The prep, in the workshop:
   board.rs keeps `Known` (from pages.rs) and the usage answer (`Usage`,
   `Book`, `SLOTS`, from usage.rs; the days it counts back as
   `USAGE_DAYS`), and is public; the new ports.rs holds the stand-in
   traits (`Forge`, `Issues`, `Orders`, `Floor` with `Answering`, `Reads`)
   and `GitHubSignIn`, moved from their modules unchanged; and watch.rs
   reaches the App through `watch::Hub` in place of `web::App`. After
   review the Hub is 8 calls, those that need the App (the store's notes
   and order, the alerts, the usage colours, the milestones' setups), and
   `board()`: the 20 calls on the kept state alone, and the achievements
   reads, are `Board`'s, and `synced`, `note` and `append` are Board's
   with the store passed in, so the App and the test fake share them. The
   gate's live line is read into a `LiveLine` in the pass
   (`board::read_live`), so no raw line crosses the seam, and
   `AnswerFault` is `ports::AnswerFault`, beside `Floor`. Then github, fields,
   milestones, ticket_chat, tickets, progress, flow, obeya (with
   obeya/says.rs and `ObeyaAccess`), assistant (with assistant.md), news,
   watch, store, achievements (with achievements_kept.rs), activity,
   liveness, board and ports went whole, still public, with their tests
   (achievements, achievements_kept, fields, github, milestones, news,
   obeya, progress, store, tickets, waits_store) and the five fixtures
   they read; the workshop's `pass_on` reads ticket-pages.json from
   workshop-sync. The passes' tests (watch.rs) moved too, on `Hubbed`,
   an in-memory `Hub` with a real board and store in workshop-sync's
   tests/it/support.rs; the three that read the App's token panel, and
   `pass_on` for the ticket pages' tests, stay in the workshop's watch.rs.
   The tests that build the App for its routes stay in the workshop
   (web.rs, ticket_page.rs, obeya_routes.rs, obeya_api.rs and the rest),
   and so do the panels' tests, which draw. The workshop drops
   gate-client, and rusqlite and serde become its dev-dependencies.
   `Hub`'s 8 calls are a departure until I11, and the crate is wide until I4
   (docs/architecture.md, R5).
10. Industry prep inside the crate: pass the version in (`create.rs:2498`,
    `obeya.rs:319`), with a test that an install writes 1.0.0, not 0.1.0;
    move `status::view`'s skill repos and `from_secrets` as in the table;
    delete mcp.rs and move remanufacture.rs; build the layout module.
11. Rename crates/control to industry-loop. The core globs point at
    `industry-loop/src/control/**`. `core-inward` goes from 1 to 0, and
    the pull request says this is a move. `industry-loop` takes control's
    place in the patterns of `adapters-inward` and `shared-inward`. A new
    R8 check at max 0, `loop-control-inward`, reads the source of
    `industry-loop/src/control/**`: no use of settings, gateway,
    github_client, gate_client, mcp, model_client, wire, net, site or
    web_kit, and no path to a sibling module of the crate (`crate::` or
    `super::` to anything outside `control`). With the core checks, it
    holds the module as pure as the crate was: a crate's Cargo.toml no
    longer guards it.
12. provision. The ANALYTICS path and the contract.md "sends" row move
    with it. fleet moves onto `provision::layout` and its release names,
    drops `layout.rs`, `releases.rs` and its dev-dependency on industry.
    Done as a move: the eleven modules and the layout went whole, with
    their tests. Three things they reached in industry went first, so
    provision names no loop module: the file lock (`lock_as`, `Held`,
    `Locked`) to settings beside `write_atomic`, since the loop, om, the
    millwright, the remanufacture send, the archive and the history take
    one (and industry-loop, which takes the loop's lock at step 14, cannot
    depend on provision); the alerts' `stamp` to `wire::stamp`, which the
    disk guard and the status view write too; and the liveness probe's impl
    on `Incus`, now industry's, on `Incus::exec_in`. fleet's releases.rs
    keeps its check of a release on GitHub, less the copied names; the
    fleet's directory and plan file join `provision::layout`. The tests that
    run the built program stay in industry (adopt_command.rs,
    disk_command.rs, journal_command.rs, lifecycle_command.rs,
    supported.rs, bootstrap_download.rs), and the fake GitHub of industry's
    tests/it/common went to `testing::fake_github_app`, so both crates' tests
    share it. Each container's steps still come from `provision::create`
    (`Step::new`, `unless_cmd`, `input`, `boot_step`, public now), so
    service-containers depends on provision as the table says.
13. service-containers. The WORKSHOP_RS path moves with it. Since step
    10 each container's units (`workshop_units`, `concierge_units`,
    `wizard_units`, `obeya_units`, with their tables) sit in its own module,
    not in `layout::units`, so they move with the containers.
    `workshop::repo_skill_names` reads the host's skills record
    (`host::skill_repos::installed`) itself; before the cut, it takes the
    installed repositories from its caller, as `status::view` does since
    step 10. Step 10 left it: the container reads the skills directory
    for its files and hashes in three places, so the change is wider than
    one argument.
    Done as a move with a prep commit first. The prep, in industry:
    `workshop::create` takes `Skills { dir, installed }`, the skills
    directory and the repositories main.rs reads from the host's record
    (`host::skill_repos::installed`), and `repo_skill_names` takes the
    repositories; the three places that read the skills directory (the
    check of each SKILL.md, the steps that push the skills, the digest)
    read the names once, from `WorkshopMachine::repo_skills`, so the crate
    reads no host record of its own. They still read the directory's files
    and push the record file into the container, as before: those are the
    container's contents, not a host record it interprets. Obeya's
    container asked `host::release` for `is_key` and `verify_obeya`; the
    check of a release file's signature went to `provision::layout::release`,
    beside the release names, as `verify_industry`, `verify_obeya` and
    `is_key` over one private `verify_signed`, with their tests
    (provision's tests/it/release.rs) and fixtures. host::release keeps
    industry's key and `verify`, which asks `verify_industry` with it;
    `verify_with` folded into that (retired.names). provision gains
    minisign-verify and industry drops it. Obeya's tests
    pass a version that is no crate's (9.8.7), and the two workshop tests
    that run the built program stayed in industry as workshop_command.rs.
    Then workshop, wizard, obeya, concierge, toolchain and host/names.rs (as
    `names`) went whole, with each container's units, still public, with
    their tests (names.rs from host_names.rs). The tests keep a copy of
    provision's fake host (tests/it/common, about 80 lines), the third with
    industry's: `Runner` is provision's trait, which testing cannot name,
    and testing's `one_of_each` refuses a test that includes another
    crate's test file by `#[path]`. It is one to fold at step 17, with
    provision's and industry's, once a shared home for a `Runner` fake
    exists. Obeya's tests read provision's signature fixtures. The crate
    depends on factory-api (the concierge reads each factory's MCP keys),
    github-client, net (`now`, for the workshop's App token, until R3
    injects clocks), patrol, provision, queue (`login::is_repo`, the
    concierge's label) and settings; not site, which nothing moved reads.
    industry drops patrol and its dev-dependencies on the wizard and the
    concierge. The modules moved still public, so the crate's surface is
    about 130 items, not the table's 15, until its tests are written
    against its root. Step 14 inherits two edges: industry's liveness.rs
    and line.rs read `service_containers::workshop::{CONTAINER, STATE}`,
    and the table gives industry-loop no edge to service-containers, so
    those two names move down (to provision's layout, or passed in) before
    the loop modules go.
14. industry-loop takes the loop modules.
    Done as a move with a prep commit first. The prep, in industry, so the
    loop's modules name no provision and no service-containers (provision
    names industry-loop for D3, so cargo refuses the other edge): they reach
    a factory through factory-api's `factory::{Backend, Factory, Output}`,
    which provision's backend only re-exported; `tick` takes the disk guard's
    hold from its caller in `tick::StateDir { path, disk }`, which main.rs
    reads with `provision::disk::hold_beside` (tick.rs's private `disk_hold`
    before); `REFRESH_TIMEOUT` went from provision's backend to
    `factory_api::factory`, beside `Backend::refresh`, whose bound it is
    (a factory-api public item, at the review of #1590: wire holds JSON
    only. D1's "factory-api gains no item" was about the gate's fold; this
    is a constant of the backend's that existed already), which the backend
    and the loop's `REFRESH_WITHIN` both read, and `frozen_line` became `wire::disk::Frozen::line`. The two
    names step 13 left, `service_containers::workshop::{CONTAINER, STATE}`,
    are passed in, not moved down: the liveness `Probe` says where the
    workshop keeps its state (`Probe::state`), and its Incus impl is
    industry's `WorkshopProbe`, beside main.rs, so the loop names neither
    and no layout crate gains the workshop's paths (provision, the plan's
    first idea, is the crate the loop cannot name). Tests: the Incus
    command lines went to provision's tests/it/backend.rs, the reading of
    the finding beside the loop's state to provision's disk.rs, and the
    loop's disk tests give the turn a hold; the tests that run the built
    program stay in industry (status.rs, refused_command.rs,
    status_view_command.rs), with workshop_probe.rs for `WorkshopProbe`.
    Then tick, status, alerts, liveness, line, reviews, usage, usage_db and
    refused went whole, still public, with their tests (refresh.rs as
    tick_refresh.rs, beside control's refresh.rs), and lib.rs's loop lock
    and files (`lock`, `load`, `save`, `save_status`, `save_liveness`,
    `load_status`, `LOCK`, `SAVED`) went to industry-loop's lib.rs. The
    crate depends on chrono, decision, factory-api, futures-util, gateway,
    github-client (the reviews read, until I4), queue, rusqlite, serde,
    serde_json, settings, tokio and wire; not net, which nothing moved
    reads. industry drops decision and wire, and gateway and rusqlite
    become its dev-dependencies. The plan names no edge rule for
    industry-loop, so the new check `industry-loop-inward` (0) is the shell
    crate's: no industry-host, service-containers or industry. The modules
    moved still public, so the crate's surface is about 200 items (160 outside control), not the
    table's 20, until its tests are written against its root.
15. industry-host. The CREDS path and the contract.md "file" row move
    with it. `host/upgrade.rs` still reads `release::version()` (the
    current version it compares a release with): pass it in first, as
    step 10 did for create and Obeya, or industry-host would compare
    with 0.1.0.
    Done as a move with a prep commit first. The prep, in industry, so the
    host's modules need nothing of the binary: `upgrade::run` takes this
    program's version as `current`, which `host::cli` gives it from
    `industry::version()`; `version()` and `tag()` went from host::release
    to industry's lib.rs (not a `release` module of their own, which would
    add a `pub mod` to `tests-reach`); and the `elevate` lines, which the
    upgrade uses for the workshop's container, went from host/cli.rs to
    creds.rs, beside the layers they load. The upgrade's tests tell it
    1.2.3, no crate's version, and one holds it to the version given; the
    tests of what stays (`is_root`, `factory_ops`, the version and tag,
    `secrets_dir`) stay in industry as host_cli.rs, version.rs and
    secrets_dir.rs. Then bootstrap, check, creds, front, github_setup,
    init, machine, preflight, prompt, release, settings_phase, skill_repos,
    upgrade and ops.rs went whole, still public, with their tests, the
    host tests' common module and the fixtures. The modules ask each other
    through `super::`, which at a crate's root is the crate, so the moved
    sources change only in their include paths; `release-programs` stays
    in crates/industry/src, read by relative path, since the packer reads
    it too. industry keeps `host/cli.rs` (HOST_CLI stays put), asking
    `industry_host::<module>`. The crate depends on base64, github-client,
    millwright (`creds::deploy_reader`, until I4), net, provision, queue, rpassword,
    serde_json, service-containers, settings, sha2, site and toml; not
    fleet, which nothing moved reads; queue and site for the tag order, the
    login rule and the GitHub setup page's escape. Two checks come with it:
    `industry-host-inward` (0: no industry, industry-loop or feature crate
    beside it) and `industry-host-millwright` (1, the reason above). The
    modules moved still public (14), so the crate's surface is wider than
    the table's seven names until its tests are written against its root.
16. Settings views, one pull request per consumer, once that consumer's
    crate exists.
    The first pull request gave the engineer and industry-fleet theirs,
    as the two that took the most root items for the least churn: each
    loads `Settings`, reads one section whole and a few other fields, and
    takes the rest from the root's shared helpers.
    `settings::view::engineer::Engineer` holds `[engineer]`, the gateway's
    URL, the app (`app_id`, as `app_id_in` finds it) and each factory it
    scores (name, directory, repository, domain, login);
    `settings::view::fleet::Fleet` holds `[fleet]`'s industries, each
    factory's planned tag and the backend's user. Each is built with
    `of(&Settings)`, which says why there is nothing to read
    (`NO_ENGINEER`, `NO_FLEET`). `[fleet]` has no other reader. `[engineer]`
    has one more: mcp asks only whether it is there, for `failing-scores`,
    so that question has one owner, `Settings::engineer_on`, which the
    feature list asks too and which stays when the fields close; mcp says
    `NO_ENGINEER` when it is off. The loaded sections moved into the views'
    modules (`view::engineer::{Section, Limits}`, `view::fleet::Industry`),
    and `ENGINEER` became private. `Settings` still names those types in
    public fields: five tests build a `Settings` by hand (gateway
    config.rs, industry-loop loop.rs, provision disk.rs, lifecycle.rs and
    create.rs), so the fields close once those load fixture trees, in the
    step's last pull request. The settings tests of `[engineer]` and
    `[fleet]` read the views. `settings-root-items` holds lib.rs's public
    items, 215 to 212 (220 before #1605), and `settings-items` the whole
    crate's, 270 to 280: the views add 13 and lib.rs nets 3 fewer, so the
    crate grows while the root shrinks, until the fields close and the
    items no other crate names go private. `tests-reach` 273 to 276 for
    the three view modules.

    The map, at the first pull request. Names: the root items each
    consumer names in its src (`settings::X` paths and `use settings::...`).
    Alone: those no other crate names, which its view can take. Fields:
    the `Settings` fields its src reads, found by the receiver's name
    (`s.`, `settings.`, `cfg.` and the like), so approximate: each view's
    pull request checks its own. From now on the map counts both. 59 root
    items are named by no other crate (some are reached through a field or
    a method): `App`, `Front`, `Models` and the like, the `*_DEFAULT` and
    `*_MAX` consts, the loader's checks (`secrets_in_env`,
    `credentials_in_models`, `is_package`, `is_user`, ...),
    `rewrite_industry` and `rewrite_instance_env`. The ones that are
    consts and functions can go private without a view, which is the
    biggest single step toward the aim. Named by five or more: `load` 12,
    `secrets` 11, `Settings` 9, `write_atomic` 9, `is_name` 8,
    `gateway_key_env` 8, `Tickets`, `MILLWRIGHT`, `Backend` 6, and
    `mcp_key_env`, `envfile`, `env_value`, `dashboard_origin`, `Workshop`,
    `Source`, `GITHUB_APP_KEY`, `GATEWAY_KEY_MIN`, `Factory`, `CHAT_NAME` 5:
    they stay at the root or find a shared home.

    | Consumer | Names | Named by it alone | Fields |
    | --- | --- | --- | --- |
    | engineer (done) | 8 | `ENGINEER_GATEWAY_KEY` (a secret's name, stays) | `notes`; the rest through its view |
    | fleet (done) | 6 | none | none; all through its view |
    | provision | 40 | `CYCLE_TOKEN`, `Disk`, `DiskLine`, `Instance`, `MCP_SETTINGS`, `MODELS`, `RoleModels`, `Size`, `WAREHOUSE_ARCHIVE_KEY`, `Warehouse`, `instance_files`, `is_industry_env`, `model_key_env`, `with_lines` | `archive`, `backend`, `concierge`, `disk`, `factories`, `gateway`, `refused`, `sizes`, `warehouse`, `workshop` |
    | industry-host (done) | 47 | `DEPLOY_TOKEN`, `GATEWAY_KEY_PREFIX`, `RELEASE_REPO_DEFAULT`, `Rewrite`, `SkillRepo`, `is_commit`, `is_skill_name`, `rewrite`, `skill_repos_text`, `unused_secrets` | `backend`, `concierge`, `developers`, `factories`, `gateway`, `github`, `millwright`, `sizes`, `skills`, `wizard`, `workshop`; `obeya_on()` in place of `obeya` |
    | service-containers (Obeya and names done) | 36 (39 on the third pull request's base, `view` among them since #1607) | `GATEWAY_NAME`, `WIZARD_NAME`, `WORKSHOP_CONTAINER`, `workshop_files`, which stay at the root (9 before the view: these and `OBEYA_NAME`, `Obeya`, `ObeyaRelease`, and `ObeyaLimits` and `ObeyaMemory`, which only its tests named) | `backend`, `concierge`, `developers`, `factories`, `gateway`, `github`, `sizes`, `wizard`, `workshop`; `[obeya]` through its view, and `obeya_on()` for the workshop container's secrets |
    | workshop (done) | 33 | `NO_GITHUB`, `app_id_in`, `command_timeout`, `endpoints` | `archive`, `factories`, `gateway`, `notes`, `patrol` (its targets), `pools`, `sizes`, `wizard`, `workshop`; `[obeya]` through its view since the third pull request (its URL and the factories it is on for, which main.rs read from the `obeya` field and rebuilt with `obeya(factory)` before), and `bridge::obeya_door`, which asks `obeya_on()` |
    | workshop-sessions (done) | 12 | `COMMAND_TIMEOUT_DEFAULT`, `COMMAND_TIMEOUT_MIN`, `COMMAND_TIMEOUT_MAX`, `command_timeout_value` | none (holds no `Settings`) |
    | mcp (done) | 2 | none (`is_name`, `load`, since #1605) | `factories`, `millwright`; `engineer_on()` in place of `engineer` |
    | concierge (done) | 12 | `is_header_name`, `is_label` | none (reads its own config.json) |
    | xtask (done) | 4 | `Change`, `is_instance` | `factories` |
    | wizard (done) | 12 | `WizardLimits` | none (reads its own config.json) |
    | workshop-auth (done) | 5 | `host_origin` | none |
    | millwright (done) | 5 | `is_repo_path` | none |
    | patrol (done) | 5 | `Patrol` (the workshop reads `[patrol] targets` too) | `factories`, `notes`, `patrol` |
    | workshop-sync | 7 | none | none (holds no `Settings`) |
    | industry-loop | 11 | none | `disk`, `factories`, `gateway`, `pools`, `refused`, `workshop` |
    | gateway | 11 | none | `concierge`, `developers`, `factories`, `gateway`, `millwright`, `models`, `pools`, `workshop` |
    | industry | 24 | none | `archive`, `backend`, `developers`, `factories`, `gateway`, `millwright`, `notes`, `refused`, `sizes`, `skills`, `workshop` |
    | remanufacture | 4 | none | `factories` |

    The pull request's body has each consumer's full list.

    The second pull request made the items no other crate names private,
    with no view: counted on the base by path, import and method call in
    every other crate's src and tests and in xtask's surface generator,
    and checked by the compiler. 45 root items and 8 in the modules went
    `pub(crate)` or private: the loader's checks (`secrets_in_env`,
    `concurrency_in_env`, `credentials_in_models`, `is_user`,
    `is_platform`, ...), the `*_DEFAULT` and `*_MAX` bounds, the
    models.json helpers, the text edits (`edit_factory`, `edit_pool`), the
    rewrite of each file (`rewrite_industry`, `rewrite_instance_env`),
    `envfile::line`; `atomic` became a private module, and
    `settings::WORKSHOP` and `WORKSHOP_SECRET_PREFIX`, which nothing used,
    went. The tests that pinned them moved to unit tests beside them
    (src/tests.rs for lib.rs's, and edit.rs and rewrite.rs) or reach them
    through the public function that uses them (envfile's through `parse`
    and `problems`, `is_unused_secret` through `unused_secrets`).
    Public with no other crate naming them: what the surface generator
    reads (the file lists, `ROLES`, `DEFAULT_ROLE`, `alert_span`, the
    secret-name prefixes the `*_key_env` fill in), types a public field or
    signature names (`App`, `Sender`, `Models`, `Problems`, `Front`,
    `Exposed`, `view::engineer::Section`), `deploy_gate`, `release_parse`
    and `front`, which only settings' own tests call, and the targets of
    doc links (`retag`, `envfile::SPECIAL`, `NO_FLEET`, the
    `PASS_MAX_AGE_*` bounds, `RoleModels::env`). `settings-root-items` 212
    to 165, `settings-items` 280 to 225, `tests-reach` 276 to 275.

    The third pull request gave `[obeya]` its view,
    `settings::view::obeya::Obeya`, built with `of(&Settings)`, which is
    none without `[obeya]`: create then turns a container that is there
    off, so no `[obeya]` is a state, not a refusal as `NO_ENGINEER` is.
    It holds `[obeya]` whole (`Section`, written into Obeya's
    `config.json` as it is), the factories Obeya is on for, the workshop's
    URL and port, the gateway's URL, the backend's image, the bridge
    (`bridge()`, as `bridge::bridge` finds it) and the app
    (`app_id(secrets)`, as `app_id` finds it). The workshop and the
    gateway stay optional in it, though load refuses `[obeya]` without
    them, so the refusals of settings made by hand stay where they were.
    It is `view::obeya`, not `view::service_containers`: that crate runs
    four containers, and the concierge's, the wizard's and the workshop's
    sections are read by the concierge, wizard and workshop crates too, so
    a view of the whole crate would hold sections other consumers own.
    `[obeya]` has two consumers, both through the view: Obeya's
    container in service-containers, and the workshop, which builds its
    `ObeyaAccess` from the section's URL and the factories Obeya is on
    for. So the view is named for the section, not a crate. The section's
    types moved into the view (`Section`, `Limits`, `Memory`, `Release`)
    and `OBEYA_NAME` became `view::obeya::NAME`; xtask's surface
    generator reads `[obeya] memory`'s values from the view's file.
    service-containers' obeya.rs and names.rs read only the view (`create`
    keeps `&Settings` for Caddy's names, which every container writes,
    and `obeya::on` went for the view's `factories`), and so does the
    workshop's main.rs. `[obeya]` has two more readers, which ask only
    whether it is there: industry-host (the
    generated `INDUSTRY_OBEYA_KEY`) and service-containers' workshop
    container (its secrets); `bridge::obeya_door`, which the workshop
    asks, is a third. That question has one owner, `Settings::obeya_on`,
    which the feature list asks too. The wizard, workshop and gateway
    container names do not fit Obeya's view: the wizard's and the
    workshop's sections have readers in their own crates, and those names
    go with Caddy's names (`names::Sites::of`, which reads five sections),
    the next view of service-containers. `settings-root-items` 166 to
    162, `settings-items` 234 to 242, `tests-reach` 276 to 277.

    Left in step 16: what is left of provision, and the step's last pull
    request, when the fields close. That last pull request also gives
    `[patrol] targets` one owner, as `engineer_on` is for `[engineer]`.
    Two readings differ now: patrol's scan takes `targets::patrolled`,
    which leaves out a factory's product without `[patrol] product =
    true`, while the workshop clones `targets` whole for
    `watch::keep_patrol_token`, whose token reads every target of the
    home owner, such a product among them. The same pull request moves
    the two reads of `[patrol] toolchain` in patrol's main.rs behind that owner
    too. The consumers with no root item of their own (workshop-sync,
    industry-loop, gateway, industry, remanufacture) need no pull request
    of their own.
17. Close: `tests-reach` at 5 or under in every crate, the edge checks at
    0 or at written departures, the crate graph redrawn, and the result
    graded under R5 and R8.

Steps 6 to 9 should land before I4 reaches the workshop. Plan that with
the I4 session.

**The edge rules of the new crates** are added in the pull request that
creates each crate, not here: a check whose files match nothing yet
counts 0 and holds, which hides a hole. Each is an R8 check over the new
crate's `Cargo.toml` lines, in the form of `core-inward`:

- step 7 and 8: workshop-sessions and workshop-auth name no
  workshop-sync, workshop or github-client (max 0);
- step 12: provision names no industry-host, service-containers or
  fleet (max 0). It names industry-loop once, for `limit_known` (D3); its own check
  holds that at 1 with the reason, since the brief's rule "provision
  names no loop" and D3 cannot both be 0;
- step 13: service-containers names no industry-host or industry-loop
  (max 0);
- step 15: industry-host names millwright once, in `creds::deploy_reader`, until
  I4 (max 1, with that reason).

Each new adapter or shared crate goes into the files of `adapters-inward`
or `shared-inward` in the same pull request (see "Patterns move with
names").

#### Checks

Added in step 1, at the counts of 9e84884c, each with a why and its aim
in `architecture.toml`:

| Check | Rule | Now | Aim | What it counts |
| --- | --- | --- | --- | --- |
| `tests-reach` | R5 | 259 | 5 or under in each crate | `pub mod` lines in any file of each crate's src, factory-api and wire aside |
| `tests-reach-crates` (a report) | R5 | 220 | as above | the root ones, in lib.rs, per crate |
| `tests-reach-nested` (a report) | R5 | 39 | as above | the nested ones, per file |
| `adapters-inward` | R8 | 2 | 0 | an adapter's `Cargo.toml` naming settings or a shell crate: gateway and mcp name settings |
| `shared-inward` | R8 | 1 | 0 | a shared crate's or settings' `Cargo.toml` naming settings, an adapter or a shell crate: web-kit names settings |
| `exit-outside-industry` | R9 | 0 | 0 | `ExitCode` in library code outside crates/industry |

`tests-reach` counts the modules a crate exposes, not the modules its
tests name, because the architecture test counts lines that match and
cannot count distinct names. A `pub mod` line is one module, once. An
integration test can name a module only if it is public: declared with
`pub mod`, at the root or nested, or re-exported with `pub use`, which the
check does not count. A `pub mod` inside a private module counts though
no test reaches it, so the check over-counts rather than under. Per crate,
root and nested: workshop 46, industry 50, millwright 34, fleet 17, queue
16, and the why lists the rest. The count is close to the reach: today the
tests name every root module but a few (workshop 45 of 45, industry 30 of
32, millwright 17 of 21). A sum cannot say "5 in each crate", so the two
reports list each crate's root and the nested files, and the ratchet makes
every change of the sum a reviewed one. Counting `use
<crate>::<module>` lines in the tests was the other way; it counts lines,
so a crate would move when a test file adds an import, not when a module
opens or closes.

#### What waits for I4

- github.rs (2,783 lines) and fields.rs split into the GitHub adapter.
  Until then they move whole.
- milestones' `Forge`, ticket_chat's `Issues` and assistant's `Reads`
  become port calls. Their stand-ins sit in `workshop_sync::ports`.
- The 14 `Gh::as_person` calls become port calls with a Person actor.
  This is when the workshop's use of workshop-sync's `Gh` goes.
- `SignIn` gives way to the ports' identity.
- The 401 read from error text becomes a named failure.
- `pull-structs` falls from 8 to 1, and control's mergeable words leave
  `core-supplier-words`.
- reviews.rs, om's tracker, provision's github.rs, github_setup,
  skill_repos and create's release download move onto the ports.
- The industry-host -> millwright edge (`creds::deploy_reader`) goes with the
  adapter. Gone already: I12 deleted `creds::deploy_reader` with epic
  #415's deploy code (#1668).
- Board's channels become I11's dispatcher. Their typed events need the
  ports' types.

#### Contract effects, and how each is kept

| Effect | How it is kept |
| --- | --- |
| `api/surface-1.0.txt` | No line changes, with no exception: D1 adds no factory-api item. Every pull request runs `cargo xtask surface check` with no diff. tehas-e2e, which pins `factory-api` by tag, needs no change |
| Generator paths | Five consts move, each in its own pull request: ANALYTICS, WORKSHOP_RS, CREDS, OBEYA and OBEYA_SAYS. GITHUB_APP is deleted. These stay put: MAIN, HOST_CLI, ROUTES, WEB, FRAGMENT, settings SOURCE and `secrets()` |
| Exit statuses | ExitCode stays in crates/industry, so the generator's exits walk stays true. `exit-outside-industry` fails if a library crate names ExitCode |
| Release version | `version()` stays in the 1.0.0 crate and is passed into provision and the services. A test checks the installed version |
| Binaries, release, deploy | `industry` and `industry-workshop` keep their packages. release.yml's `-p` list, release-programs, workshop-skills, pack-release.sh, deploy/install and the units do not change. The version bump stays in crates/industry/Cargo.toml |
| Assets | `kit.js` and `industry-ask.render.js` stay in crates/workshop/assets. The concierge's and wizard's import maps and the tsc check do not change |
| docs/contract.md | Path text only, in the pull request that moves each path: "sends", "file", the release-tracker row, and with OBEYA_SAYS (step 9) the `obeya-sentence` row and the path under the "Obeya's answers" sentences heading |
| `architecture.toml` patterns | Names and paths in patterns move with the crates (see "Patterns move with names"): each new or renamed crate goes into `core-inward`, `adapters-inward` and `shared-inward` where forbidden; step 3 makes `core-effects` read `net::now`; step 9 moves `obeya-sentences`' allowed path, what and why with OBEYA_SAYS |
| AGENTS.md | Step 5 changes its two web-kit references (`web_kit::gzip`, `web_kit::modules`) to site's paths |
| architecture.toml | Globs move with their files, and the counts are shown before and after |
| Workspace and retired.names | Members change (testing's workspace_members test holds this). retired.names gains `github_app` and `web_kit`; `gate_client` stays a name in use. For control, only its Cargo path line, since `control::` lives on as a module name |

#### Risks, and the fallback

| Risk | Answer |
| --- | --- |
| The gate is at 202 of 210 s, and eight new crates add test binaries and link time | Measure from step 3. If it goes over, merge the pairs of D6 (workshop-sessions with workshop-auth, provision with service-containers) and say so in the pull request |
| A stale glob drops a check's count to 0 while it still "holds" | Compare every "Now" count before and after each move. New crates' edge checks come with the crate, not before it |
| The workshop and workshop-sync stay wide until I4 | Written as an R5 departure. "Done when" is met for tests first, then for public items after I4 |
| `core-inward` reaches 0 by moving control, not by typing the break away | The core globs on `industry-loop/src/control/**` keep its effects and words checked, and `loop-control-inward` (step 11, max 0) keeps it from using an adapter, settings, wire, the helpers or its sibling modules. Its factory-api use stays, written in the R8 departures |
| Edges kept until I4: industry-host -> millwright, workshop's use of workshop-sync's `Gh` | The crate's own edge check holds the first at 1 with its reason; the second is a use, not a Cargo edge, and is written in the R5 departure until I4 |
| `tests-reach` counts what a crate exposes, so a crate could meet it with few modules and a wide root of re-exports | The `public-items` report shows a wide root; review reads both |
| Renames make 1.0.x patch ports harder | Small edits to moved files, so rename detection follows a squashed move; one crate per pull request; pending patches ported first |
| A move breaks behaviour that only a test of the old layout saw | Tests before moves: the tests of the target surface and fakes are green in the old crate before the `git mv` |
| Conflicts with I4, I8 and the settings views | One view per pull request. Workshop steps land before I4's workshop step |
| Tests that run the built binaries cannot move | Each splits into a library test in the new crate and a command test left in the binary crate |

### I8. Typed seams

`Value` leaves the seams as the ports, settings and the factory client
are typed (I4 to I6). What is left is moved or written down as a floor.

- The factory's MCP reads are typed in the `mcp` crate, beside
  `mcp::Client`, for its five callers at once (workshop, mcp, concierge,
  engineer, millwright): named reads in place of `call(tool, Value)`, with
  `factory_api::mcp` still owning the answers' shapes. engineer's adapters
  (`Mcp` and `Reads` in engineer/src/main.rs) move onto them,
  `CycleApi::session` returns a type, and `mcp-tool-names` falls to the
  `mcp` crate alone (from I6, second part).
  *First part done (#1599, 2026-11-22):* mcp/src/reads.rs adds the named
  reads beside `Client` (`status`, `sessions`, `session_lines`, `session`,
  `log`, `events`, `decisions`, with `SessionsAsk`), each tool's name
  written once in `FactoryTool`, and an answer that does not read is
  `McpError::Unreadable`. factory-api gains `StatusAnswer` (one
  `factory_status` read, each reader as strict as it needs), the typed
  `factory_session` (`SessionAnswer`, `SessionDetail` and its steps, roles
  and logs), `LogChunk`, and `Session`'s failure fields. mcp's own verbs,
  engineer (`Mcp`, `Reads`, `CycleApi::session -> SessionDetail`, record.rs
  and `findings::Stopped` typed) and concierge (its gate's tools are
  `FactoryTool::DASHBOARD`) moved. Left for the second part: the workshop's
  `console::Consoles`, workshop-sync's github.rs, watch.rs, assistant.rs and
  flow.rs's notes, the workshop's debug output, and millwright, which asks
  through `industry-mcp call factory_decisions` and `factory_park` and needs
  verbs of industry-mcp for them. The server's 2 go with the server. The
  free `factory_api::mcp::status_repo` and `overview`, which `StatusAnswer`
  covers, go at the contract step (I9); until the free readers fold in,
  `StatusAnswer` still wraps the untyped answer, as gate-client's `Answer`
  does.
  *Second part done (#1602, 2026-11-22):* the workshop's `console::Consoles`
  gives factory-api's `Sessions`, `SessionLines`, `SessionDetail`,
  `LogChunk` and `StatusAnswer` over the named reads; the debug output and
  workshop-sync's flow, sync (github.rs), watch and assistant read them too,
  a flow line's and a failed read's tool named by `FactoryTool::name`.
  industry-mcp gains `decisions [<n>]` and `park-evidence <n>`
  (`Client::decisions_text`, `park_text`, `FactoryTool::Park`), which
  millwright asks in place of `call factory_decisions` and `call
  factory_park`. `StatusAnswer` no longer wraps the answer: each typed view
  is read once, when the answer is, and only what a reader passes on is
  kept as given (the overview's keys, an issue's lines, the answer whole).
  No caller outside factory-api uses the free readers now; they stay public
  until I9. `mcp-tool-names` is 2, the server's.
- gate-client's `Answer` stops holding a `Value`: industry's own gate
  reads (status, usage, the gate's history) are named and typed like the
  factory's (from I6, second part).
  *Done (#1602, 2026-11-22):* `industry_status` and `industry_usage` give
  wire's types, `factory_history` a `GateHistory` of factory-api's
  `Cycle`s, its check of the gate's API version moved from the workshop.
  `Answer`, now the checked JSON text, and `ask`, `ask_ok` are private.
  The workshop's passes call these reads directly and keep the history by
  `Lines::of`.

Done when: `untyped-signatures` and `untyped-fields` are 0 or at written
floors.

### I9. The contract for 2.0

- `api/surface-2.0.txt` from `cargo xtask surface`. The old terms that
  went are in `retired.names`.
- `docs/contract.md` for 2.x, with a section "Changed in 2.0" listing
  every change and its readers. Among them: `factory_api::LOWEST` rises to
  tehas v2.0.0 at the trio's signed pull. Industry 2.0 manages tehas 2.0
  factories only, with no mixed versions (the owner, 2026-11-22); adopters
  upgrade industry, Obeya and the factories together, as the trio.
- A tehas-e2e pull request where factory-api changed, and an Obeya
  issue where its routes did.
- **The tick boxes go** (tehas#2782, open; tehas step T12). tehas 2.0
  retires the tick box as a way to answer the factory: no comment holds a
  box, nothing reads a tick, and an answer comes in words, by approving
  again, or through a new factory API verb that says who answered and
  when. The verb is confirmed:

  ```
  tehas answer <issue> <choice> [--text FILE] --by <login> --json
  ```

  The choices of a stop are `retry`, `retry-text` and `park`; of a
  planning question `option:<k>`, `update`, `end`, or `--text` for an
  answer in words. tehas trusts `--by` as it trusts the host's caller,
  exits 78 for a login that may not authorise work, and records the
  answer in the history with the how word `answer`.

  What changes in industry:
  - a factory-api call for the verb (an added item, which the pull
    request names for tehas-e2e);
  - the tick route, moved onto that call. It is `route POST
    /obeya/f/<factory>/ticket/<n>/act` in `api/surface-1.0.txt`, with its
    `answer` action, and the workshop's own press on the ticket page,
    `POST /api/<factory>/ticket/<n>/act` (and `POST
    /api/ticket/<n>/act` on a factory's host site), which has no surface
    line. Both reach `ticket_chat::answer_tick`, which ticks the box for
    the person with `queue::question::tick`;
  - millwright's ticks of a release tracker
    (`millwright::release::tick_body`);
  - Obeya's answer presses, which go through that route. What Obeya reads
    in its answers is public from 2.0.0 (decided in #1552;
    `docs/contract.md`, "Obeya's answers");
  - the act and answer samples (`act.json`, `act.answer.json`,
    `act.reply.json` and their refusals) that pin those answers.

  Readers: tehas-obeya (its presses, the samples it pins, and its
  helper's `system-ticket.md`, told "an answer ticks one"), tehas-e2e
  (the new factory-api call), and the docs and skills that tell a person
  to tick. Order, from tehas#2782: tehas's verb first, then industry moves
  to it, then tehas removes the boxes. An Obeya issue is opened before
  anything here merges, for the press as it will be sent: `{issue,
  choice, text?, by}`. 2.0.0 may drop the old press if Obeya 1.0 moves to
  the new one in the trio; until then industry answers both.

  Agreed in tehas-obeya#61: industry's expand step, then Obeya's pull
  request, then industry's contract step, and 2.0.0 drops the old answer
  press. The reply press, `{kind: "reply", text}`, stays as it is.

  - **Expand step: done** (#1562, first part). tehas vendored at
    eb3f9f58 (d1953bb1 has the verb, tehas#2808 its `--text -`), with
    `host/docs/api.md` now vendored too. factory-api: `Factory::answer`
    with a checked `AnswerAsk` (the choice as `Choice`; words as
    `Choice::Text`, sent as `--text -` on standard input, the one command
    with an input, `Backend::run_input`; at most `TEXT_MAX`, 1 MiB, held to
    api.md by a test); the printed answer read crate-private per
    `api/answer.schema.json` and checked against the ask in
    `AnswerAsk::outcome`, and the exits as `AnswerOutcome` (`Recorded {
    replaced }`, `NotAllowed`, `NothingWaits`, `BadArgument`,
    `StoreFailed`; any other exit is an error). Only the checked outcome
    crosses the gate. The gate's `factory answer <p> <n> <choice> --by <login>`
    settles the outcome and prints it; gate-client's `factory_answer`
    reads it, and a gate that does not answer in time is `AnswerFault::Unknown`
    (it may be recorded; the ticket shows it on its next look); the
    workshop's `watch::Floor::answer` sends it, and a repeat of the answer
    that waits is refused as every press's. The new press
    is taken on the Obeya act route and on the ticket page's act route,
    beside the old one, with five samples (`act.answer.recorded.json`,
    `act.answer.words.json`, `act.answer.not-allowed.json`,
    `act.answer.nothing-waits.json`, `act.answer.not-yours.json`). An
    answer in words goes through the gate's `factory answer <p> <n> --text
    - --by <login>`, the words on the gate's standard input and then on
    tehas's, never in an argument or the log. The ticket page's script
    still sends the old press: its choices are box labels, not choice
    words. `millwright::release::tick_body` stays: it ticks the parts of
    a release tracker of industry's own, not a factory's question.
  - **Only by the verb: done** (#1562, after the expand step; the owner,
    2026-11-22: industry 2.0 manages tehas 2.0 factories only, no mixed
    versions). tehas vendored at 783f84f0 (tehas#2813, T12.1c: `tehas api
    --json` lists `answer` last). factory-api's `ANSWER` is an `OPTIONAL`
    word, and a test holds every `NEEDED` and `OPTIONAL` word to the
    vendored `api/features.txt`. The sync reads `answer` with the start
    order in one read (`watch::Ordering::features`) and tells the App
    (`App::answer_read`). One pure decision, `ticket_chat::answer_route`,
    takes both shapes on both act routes (`App::answer_routed`): the new
    press goes to `tehas answer`; a factory without `answer` is refused
    with 409 (`NO_VERB`, said by the feature, not a version), the old press
    with 409 (`OLD_PRESS`), and a press before the features are read with
    503. No answer press ticks a box. The ticket view runs the same
    decision: the answer buttons and proposed answers, which send a box's
    label, come greyed out with the refusal in `question.why`, until
    `tehas question` (tehas T12.1d) lets the next pull request move them
    onto the new press. `act.answer.json` is now the old press's 409.
  - **`question.answers` and `stop.answers`: done** (#1562, after tehas
    T12.1d, tehas#2830 at 08c6f5ff). factory-api's `Factory::question`
    runs `tehas question <n> --json` and reads it into `QuestionOutcome`
    (`Waits { question }`, exit 3 `NothingWaits`, anything else an
    error), feature word `question` in `OPTIONAL`. The gate's `factory
    question <p> <n>` and gate-client's `factory_question` carry it, and
    `Floor::question` reads it for the ticket view while a question or a
    stop shows. The view gives `question.answers` and `stop.answers`,
    `[{label, choice}]`, from it alone; `question.choices` went (Obeya
    reads only `answers`). A factory answers only with both `answer` and
    `question`.
  - **Contract step: done** (#1562, the same pull request). The old answer
    press is no press (400), and `queue::question`, `Tick`, `Step::tick`,
    `Issues::tick`, `Gh::save_tick`, `ticket_chat::answer_tick`,
    `plan_question`, `choices`, `AnswerPress`, `OLD_PRESS` and
    `act.answer.json` went; the distinctive removed names are in
    `retired.names`. The workshop's buttons,
    the terminal and the assistant's proposals send the new press with
    the words of `answers`. "Changed in 2.0" lists the old press and the
    box labels, with Obeya as reader (tehas-obeya#61, #81). `Pending.choice`
    holds choice words only. The pull request waits for Obeya's ack of the
    sample changes.

#### What tehas 2.0 removes

tehas 2.0 drops some features, moves some to plugins in 2.1 and renames
its repository. This lists each one that touches industry, what industry
reads of it, and what industry does. "Public" means the name is in
`api/surface-1.0.txt` or `docs/contract.md`. Every public name that goes
is listed in the contract's "Changed in 2.0", with its readers, in the
pull request that removes it. Paths are as at b82e214a.

The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and
`LimitState` from `factory-api`. No item below changes those, so no row
needs a pull request there on industry's account.

Settled on 2026-11-22 (work-a7, tehas-9d, tehas T16), and written into
the tables below:

- Every millwright start goes through `tehas start`. A millwright in chat
  starts work only by `tehas start` from industry, acting for the
  signed-in person. tehas T9's contract names `tehas start` as that one
  entry.
- The bridge dock stays in tehas core at `host/fun/dock.js` (tehas T16),
  and `open: dock` and `open: page` keep their meaning. Industry's bridge
  items do not change.
- The 17 shared rules of `business.css` move to `host/fun/pages.css` in
  tehas core (owner tehas). `business.css` and the Business page leave
  core for a 2.1 plugin. Industry keeps no copy of its own.
- The gateway route `/<pool>/v1/cluster` is retired in 2.0, since Energy
  leaves tehas core.
- An explicit `[backend] release_repo = "tehas-app/tehas"` is rewritten
  to `tehas-app/tehas-factory` by the I12 config rewrite (`industry
  upgrade` and `cargo xtask config-check`), which reports it. It is not
  refused.
- The answer path is done (#1580): industry answers only through `tehas
  answer` and reads `tehas question`. tehas#2843 (T12.2, T12.3) makes
  factories write no boxes and read no ticks. What is left is on I12's
  list.

##### Dropped

| Feature | Industry's reads | Public? | Readers | Industry's plan |
|---|---|---|---|---|
| All hands (`tehas:all-hands`, `status.allHands`, feature word `all-hands`) | `factory_api::Status::all_hands`; the decision's pool rule (`decision::Report::all_hands`, `Why::AllHands`); the loop's limit reason "industry: another project is all-hands" (`industry-loop`, control/mod.rs); `wire::status` and the status row's `all_hands`; `queue::ticket::label::ALL_HANDS`; `api/status.schema.json` and its samples; the MCP schedule schema and sample | Yes (`Status::all_hands`, the `all_hands` field of `industry status --json`) | The priority decision and the loop; `industry status --json`; factory dashboards (the limit reason); the MCP schedule | **Done (#1584 in industry; tehas#2881, vendored at bf6a70d3, this PR)**: the pull dropped the label from `labels.tsv`, `allHands` from the status schema, sample and `host/docs/api.md`, and the feature word `all-hands`. Industry then dropped the label from `label::DROPPED_UPSTREAM`, `allHands` from factory-api's fixtures, `all-hands` from the features of `crates/factory-api/tests/fixtures/api.json`, and the tests `the_all_hands_field_of_tehas_1_is_ignored` and industry-loop's `a_fresh_status_without_all_hands_is_up`; `tehas:all-hands` and `allHands` went to `retired.names`. tehas does not delete the label from repositories. Industry goes first, before tehas's All hands step. The field is an `Option` with a serde default, so a tehas without it still parses. One pull request drops the pool rule, the field, the why value, the label from `label::ALL` (into `label::DROPPED_UPSTREAM` until the pull) and the docs, runs `cargo xtask surface`, adds the names to `retired.names` and lists them in "Changed in 2.0". Priority and the person's hold stay. Ask tehas to name industry's decision as a reader in T9. |
| Outsource (`TEHAS_OUTSOURCE*`, `tehas outsource`, `flags.outsource`) | None in code. The contract's building list names the contractors view (#1387). `crates/factory-api/src/tests/factory_api.rs` (`the_vendored_lab_status_reads`) reads `vendor/tehas/api/status.lab.json` | No | None. #1387 was building, not built | **Done (tehas#2886, vendored at 2c892c20, this PR)**: the pull dropped the ten `TEHAS_OUTSOURCE*` settings, `tehas outsource`, `flags.outsource`, `status.contractors` and `api/status.outsourced.json`. The lab sample stayed (it now names `plugins`), so its test stands unchanged. The contract drops the #1387 line and gains "Outsource leaves tehas core"; closing #1387 as not planned (the owner, 2026-11-22, tehas#2838) is the owner's. The config rewrite drops the ten settings from a factory's `instance.env` (fixture `instance-env-outsource`). No `retired.names` entry. |
| Model proxy (`TEHAS_OUTSOURCE_PROXY_*`) | None. Vendored settings only | No | None | **Done (tehas#2886, vendored at 2c892c20, this PR)**, with Outsource. Add nothing about "proxy" to `retired.names`: the word is live in industry's gateway and concierge. |
| Contractor (`TEHAS_OUTSOURCE_CONTRACTORS`, `status.contractors`) | None. `Status` has no such field | No | None | **Done (tehas#2886, vendored at 2c892c20, this PR)**, with Outsource. |
| Millwright's grant (`tehas:ready` by the millwright, `TEHAS_MILLWRIGHT_*`, `millwright-grant`, `api.millwright`) | `StartBy::Label` and its path in millwright's `run.rs`, `facts.rs` and `comment::render`; `max_starts` from `TEHAS_MILLWRIGHT_MAX_RETRIES` (settings); `TEHAS_MILLWRIGHT_APP`, written by provision (`settings::view::push`'s `MILLWRIGHT_APP`, `create::MILLWRIGHT_APP` before #1607), which stays; the feed (`TEHAS_MILLWRIGHT_FEED`, `MW_FEED`, `queue::line::Feed`); `MW_GRANT=millwright` in chat sessions (industry's workshop.rs); the millwright skills (`references/grant.md` and others); the deploy README | Yes (`marker-action change`, `tehas:millwright-escalated`, `HOST_START`) | Batch and chat millwright; the millwright skills; `industry status --line`; factory create and upgrade; the queue and the workshop (blocked markers) | Every start goes through `tehas start`. Before tehas's grant step: fold `HOST_START` into `NEEDED` and delete `StartBy::Label`. Every tehas industry manages has `host-start` (since v0.30.2), so this can land now. Done in #1585: `StartBy` went whole, the start names the approving person (`Facts::approved_by`), `Action::Change` and millwright's `gives_files` went (the owner's decision in review; marker action `change` off the surface, an old `action=change` still read as a start), the script's question is known by `<!-- tehas:millwright asked=<key> -->`, and `max_starts` stays for the grant pull request, since the host start counts against it too. **Done (tehas#2894, vendored at 40ee4124, this PR)**: `max_starts` became millwright's constant `facts::MAX_STARTS` (2); the feed (`TEHAS_MILLWRIGHT_FEED` read by the workshop, `MW_FEED`, `queue::line::Feed` and the line record's `feed`, `workshop_sessions::feed`) and `MW_GRANT` went; the skills lost grant mode (`references/grant.md`) for one rule, "Who starts work", and the adapter's "Who starts a cycle"; the deploy README lost the feed; the config rewrite drops `TEHAS_MILLWRIGHT_FEED`, `_MAX_FEEDS` and `_MAX_RETRIES`, which tehas put on `IGNORED`; the feature word `millwright-grant` left factory-api's fixtures; the names, `action=change` with them, are in `retired.names`. `TEHAS_MILLWRIGHT_APP` stays: tehas 2.0 keeps the millwright identity (its operating guide, "The millwright": `TEHAS_MILLWRIGHT_APP` makes a second app the millwright), so provision keeps writing it and the rewrite leaves it. |
| Spec marks (`Spec:` line, `TEHAS_SPEC_PIPE`, `flags.spec-pipe`) | None. Vendored files only | No | None | Leaves with the pull. No test edits, no `retired.names` entry. |

##### To a plugin in 2.1

| Feature | Industry's reads | Public? | Readers | Industry's plan |
|---|---|---|---|---|
| Panels (`tehas panel`, `live/panels.json`, `panels`, `host/fun/panels.js`) | `concierge create` prints a `tehas panel set` line (`concierge::panel_lines`); `[concierge] label` and `CONCIERGE_LABEL_MAX` (settings). The bridge dock moves to `host/fun/dock.js` and stays in core | Yes (the contract's row for `/f/<project>`, `[concierge] label`) | Concierge visitors; operators (deploy README) | **Done (#1635)**: `panel_lines` and the printed `tehas panel set` line go; the workshop's bridge answer names a `concierge` item, labelled with `[concierge] label`, in each served factory's menu, opening in the dock (`CONCIERGE_ITEM`, `ConciergeItem`). `[concierge] label` stays with its meaning (work-a7's call, on industry's recommendation), so no rewrite. The surface gains `bridge-menu-item concierge`. |
| Business page (`/business`, `business.css`) | `site::theme` takes 17 shared rules from vendored `business.css` (`BUSINESS`, `BUSINESS_NAME`); xtask `RELEASE_FILES` and `web.rs`; the workshop's `BUSINESS_CSS` and its pages; the chat test page | No | Workshop pages; `cargo xtask web` | The 17 rules move to `host/fun/pages.css` in tehas core. At the pull that brings T16, rename the constants, link the pages to `pages.css`, update `RELEASE_FILES` and run `cargo xtask web`. No fallback copy. Ask whether `TEHAS_SITE_CONSOLE` goes too; industry does not read it. |
| Energy use (`tehas-energy.service`, `TEHAS_ENERGY*`) | The gateway route `/<pool>/v1/cluster`; provision's `adopt::STOPPED` and create's start list name `tehas-energy.service` | Yes (the gateway route) | tehas's energy view through the gateway; adopt and create; operators | **Done (tehas#2864, vendored at 107e6007, this PR)**: the route is retired (the gateway forwards and records `/v1/cluster` as any other request, and its 405 went with it), the surface written again, the names in `retired.names` and the contract's "Changed in 2.0" ("The cluster route is gone"). Provision no longer stops or starts `tehas-energy.service`; tests and deploy README follow. The config rewrite drops `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and `TEHAS_ENERGY_SOURCE_URL` from a factory's `instance.env` (none is set in the current settings). Industry read nothing of the energy section of the analytics report, `factory_stats` or `top.json`, so the analytics copy and the concierge's `factory_stats` stay. It comes back in 2.1 only if the plugin needs it. |
| Host panel (`tehas-top.service`, `TEHAS_TOP`; `tehas top` stays) | Create's start list names `tehas-top.service` | No | Create after adopt; operators | **Done (tehas#2898, vendored at 6b5b81a8, this PR)**: the pull dropped `TEHAS_TOP` from the settings rules and tehas's surface and the `top.json` row from `host/docs/api.md`. Create no longer starts `tehas-top.service` (adopt's `STOPPED` never named it); its test and adopt's unit-list test follow, and so does the deploy README. The config rewrite drops `TEHAS_TOP` from a factory's `instance.env` (fixture `instance-env-top`), and `docs/upgrade-2.0.md` lists it. `tehas update` removes the unit on the factory's side. `tehas-top.service` is in `retired.names`. Industry read nothing of `top.json`. |
| Review loop (`TEHAS_REVIEW*`, `flags.review`) | None in code. One spec table row | No | None | **Done (tehas#2857, vendored at 219cb823, #1601)**: the pull dropped the two settings and `flags.review`, the spec row says the loop left core, and the config rewrite drops `TEHAS_REVIEW` and `TEHAS_REVIEW_REPO` from a factory's `instance.env`. |
| Product wiki (`TEHAS_WIKI`, `tehas wiki`, `flags.wiki`) | None. Vendored files only | No | None | **Done (tehas#2862, vendored at 12a04bed, this PR)**: the pull dropped the setting, the two commands, the feature flag and `wiki.json`, and industry needed no change. Other "wiki" hits in industry mean tehas-docs or the millwright archive. |
| A cycle's describe, text files, zips, comments (`TEHAS_WORK_DESCRIBE`, `_FILES`, `_ZIPS`, `_COMMENTS`; images stay) | `facts::Factory::gives_files` reads `TEHAS_WORK_FILES` (settings); the millwright's `change` action rests on it | No | The millwright and its tehas adapter; operators | **Done (tehas#2875, vendored at 219cb823, #1601)**: `gives_files` went from millwright with `Action::Change` (#1585), and the settings field `Decides::gives_files`, read from `TEHAS_WORK_IMAGES` and `TEHAS_WORK_FILES` and unread since, went here with its tests (`retired.names`). The config rewrite drops the four settings from a factory's `instance.env`. Images stay: `TEHAS_WORK_IMAGES` is not touched. The adapter README and the deploy README follow. Provision never pushed any of the four. |

The I12 config rewrite drops any removed `TEHAS_*` setting from the
`instance.env` files industry pushes. None is set in the current
settings.

##### Renamed

tehas's T10 renames the repository `tehas-app/tehas` to
`tehas-app/tehas-factory`. The product and the `tehas` command keep their
names. The constants change in one I10 pull request, after T10 and the
owner's GitHub rename.

| Feature | Industry's reads | Public? | Readers | Industry's plan |
|---|---|---|---|---|
| `[backend] release_repo` default | `settings::RELEASE_REPO_DEFAULT`; the GitHub App check; provision's release download | Yes (the setting; its default changes) | Hosts' `industry.toml`, most of which ride the default | I10. The new default is `tehas-app/tehas-factory`. The I12 config rewrite turns an explicit `tehas-app/tehas` into `tehas-app/tehas-factory` and reports it. Listed in "Changed in 2.0". |
| xtask `REPO` (vendor pulls, the front pin) | `crates/xtask/src/lib.rs:45` and its URLs | No | Developers and agents | I10, the same pull request. The next commit pull checks that the name resolves. |
| The host front's `REPO` | `crates/industry/src/host/front.rs:18` | No | Every host at init and upgrade | I10, the same pull request. One shared constant instead of three copies. |
| The `tehas` command, homes, units, adapter id, `Api::tehas` | provision, front, the millwright adapter, `factory-api` | Yes | The end-to-end tests, millwright, hosts, Obeya | No change. Check T9's contract again before I10 merges. |
| Release asset names and signature comments | provision, xtask, front, the front pin | No | The end-to-end tests, hosts | No change: tehas names them with a fixed prefix. Check after the first signed tehas-factory release. |
| `vendor/tehas`, `cargo xtask tehas`, vendored schema ids | xtask `VENDOR`, `FRONT_PIN`, and some 410 references | No | The gate; AGENTS.md | Keep the names. A fresh commit pull rewrites the ids inside. No hand edit. |
| Industry's own schema ids | `api/*.schema.json` name tehas-industry | Yes | Obeya, MCP clients | No change. |
| Docs, skills, comments naming `tehas-app/tehas` | The skills' adapter, `retired.names` comments, `tehas#N` links | No | The millwright skill; agents | I10, the same pull request. Live links become `tehas-app/tehas-factory#N`. Docs history and test data stay. AGENTS.md names no repository by its full name; any change to its wording is the owner's. |
| A guard against the old name | None yet | No | The gate | I10: a test module in `crates/xtask/tests/it/` refuses `tehas-app/tehas` not followed by `-` or a letter. |
| Hosts' settings (the settings checkout) | `MW_COMPONENTS`, `MW_REPO`, the patrol target, `TEHAS_REPO` | Yes | Millwright, patrol, the factory that builds tehas | One pull request to the settings after the GitHub rename. Rolling it out is the owner's. |
| The copies in the end-to-end tests and in Obeya | None in industry | No | The end-to-end tests, Obeya | Each repository moves its own constant. Industry only flags them. |

##### Order

Each industry step follows its tehas step. Each one runs `cargo xtask
tehas pull --commit <sha>` at that tehas commit, so the vendored files and
the tests move together. Never hand-edit `vendor/tehas`.

1. **Now, before any tehas step.** All hands goes from industry (done,
   #1584). The
   millwright moves every start to `tehas start` (`HOST_START` into
   `NEEDED`, `StartBy::Label` out; done in #1585). The contract drops #1387. One question
   goes to the tehas repository: does the millwright identity survive
   (answered: it does; tehas#2894 keeps `TEHAS_MILLWRIGHT_APP`).
2. **After each T16 drop.** Pull at that commit. All hands: drop the
   label from `DROPPED_UPSTREAM`, `allHands` from the factory-api
   fixtures, the feature word `all-hands` from the `features` of
   `crates/factory-api/tests/fixtures/api.json`, and the test that a
   status carrying the field still parses
   (`the_all_hands_field_of_tehas_1_is_ignored`) (done: tehas#2881,
   vendored at bf6a70d3).
   Outsource, proxy and contractor: one pull, and the lab-sample test
   (done: tehas#2886, vendored at 2c892c20; the lab sample stayed, so its
   test did not change).
   Grant: the rest of the millwright plan and the factory-api fixtures
   (done: tehas#2894, vendored at 40ee4124). `tehas:prototype`: the label
   leaves `DROPPED_UPSTREAM`, and the hold with it (done: tehas#2899,
   vendored at 40ee4124).
   Spec marks: the pull alone.
   The pull at 8f5678e5 (2026-11-22) still carried All hands,
   `tehas:prototype`, Outsource, the grant and Spec marks, so no part of
   this step was done yet. The pull at 2c892c20 (2026-11-23) did
   Outsource, proxy and contractor, and the pull at bf6a70d3
   (2026-11-23) did All hands, and the pull at 40ee4124 (2026-11-23) did
   the grant and `tehas:prototype`; Spec marks are still to come.
3. **After each T16 move to a plugin.** Pull at that commit, then I12:
   the concierge's `tehas panel set` line and `[concierge] label`, the
   stylesheet rename to `pages.css`, the energy and top units, the gateway
   route, `gives_files`, the spec rows, and the config rewrite. The
   energy unit, the gateway route and the energy settings' rewrite are
   done (tehas#2864, vendored at 107e6007). `gives_files`, the review
   spec row and the rewrite of the attachment and review settings are
   done (tehas#2875 and tehas#2857, vendored at 219cb823). The rewrite
   of the Protolab's four settings is done (tehas#2877, vendored at
   6625b5f2), and so is the rewrite of the grant's three settings
   (tehas#2894, vendored at 40ee4124). The top unit and the rewrite of
   `TEHAS_TOP` are done (tehas#2898, vendored at 6b5b81a8).
4. **After T10 and the owner's GitHub rename.** Pull at T10's commit,
   then I10 in one pull request: the repository constants, the
   release_repo default and its rewrite, live links, the guard test, and
   the plan and architecture text. Then the pull request to the settings.
5. **At the trio.** The pull moves to the signed tehas v2.0.0 tag. Adopt
   it only once the end-to-end tests are green with it. Every removed
   public name is in `retired.names` and in the contract's "Changed in
   2.0".

Done when: the surface test holds the 2.0 list, and each reader of a
changed term has its change open or merged.

### I11. Events

The owner wants an event system like Symfony's EventDispatcher, shipped in
2.0.0 with the GitHub adapter (2026-11-22; tehas-docs,
`wiki/interactions/plugins.md`, "Events in 2.0.0").

- **In Rust, in process.** A small typed dispatcher: named events,
  listeners called in order, an event a listener can stop. Its design is
  shared with tehas's. Whether industry takes tehas's dispatcher or copies
  its design is settled with tehas's session, as for the ports. The pure
  crates return what happened; the shell raises the event, so R3 holds.
- **Names in the ports' words,** never GitHub's: `ticket.acted` with an
  act, `change.merged`, `change.offered` (tehas's events spec, Decided 11,
  replaced the first draft's `ticket.approved` and `cycle.after-work`). One
  listener then works on any supplier.
- **In the pages,** the kit's front-end rule: events reach a page as
  `CustomEvent`s on an `EventTarget`, named `tehas:<event>`, and server
  events come over SSE. A component's own events (`industry-chat-bar:open`
  in `chat.js`) stay as they are.
- **Plugin events are specified, not delivered.** Plugins stay off in
  2.0.0. How an event reaches a plugin (as JSON with a schema in `api/`;
  notify after the fact, or a gate that may stop the step, with a
  timeout), and that each event is a grant a person reviews and that is
  checked again whenever a plugin is installed, enabled or its pin moves,
  is written in a spec under `docs/specs/` and in the 2.0 contract.

Order: the dispatcher and the events that need no port (`cycle.*`, from
the factory API) can start before I4, once the design is settled with
tehas's session. The events named for the ports' acts (`ticket.*`,
`change.*`) follow I4, since their names and payloads are the ports'
types.

Done when: the dispatcher has its own tests (listeners in order, a stopped
event reaches no later listener); every event industry raises is a type,
named in the ports' words, with no GitHub word in a name, and a check in
`architecture.toml` holds that; the pages take server events over SSE as
`tehas:<event>`; and the plugin delivery and its grants are written in a
spec and listed in the 2.0 contract.

**Where it stands (2026-11-23).** Settled with tehas's session: industry
copies tehas's events spec (tehas `docs/specs/2026-11-22-events.md`,
0a44d46f) and does not depend on its crate. Industry's own spec is
`docs/specs/2026-11-23-industry-events.md`.

- First pull request: the dispatcher, the names, the payloads and the
  envelope in `wire::events` (shared: industry-loop raises, the industry
  binary wires, the workshop's stream will listen), the witness in
  `wire::events::witness`, and `tick::raise_events`, which the loop calls
  after each turn's refresh asks are sent. factory-api reads history
  typed (`Factory::history_read`), and names the known limit states once
  (`KnownLimitState`) and a cursor's place (`cursor_seq`). Raised today: `cycle.started`, `cycle.parked`,
  `cycle.ended` and `factory.limit-changed`. The log listens, at the top
  priority; nothing else yet. New check `event-names` (0); `core-effects`
  reads the events module.
- Waits for tehas's T11 build, vendored: the cycle id on `running` and
  history (until then a cycle is keyed `<issue>@<started>`), `store` in
  `tehas api`, the trim by `seq`, `running[].how` and `by`, `end`,
  `change`, `signalled` and `recorded` on a work line, the limit's `set`
  (until then the change is keyed on when industry saw it), and `tehas
  question --json --after` with the store's number, `askedAt`,
  `answeredAt` and `withdrawnAt` (until then no `question.asked`).
  `change.offered` waits with them.
- Second pull request: the `/obeya` stream carries the envelope of each
  event industry raises about its factory (tehas-obeya#102, for Obeya's
  O8): `id: <source> <name> <key>`, `event: <name>`, the envelope as
  `data`, `source` set, no replay. The loop's status listener
  (`industry_loop::status::Recent`) keeps the newest 64 envelopes in the
  snapshot; `industry status --json` carries them as `events`; the
  workshop's status read, every 30 seconds already, relays the ones it has
  not seen (`View::news`, `Change::Event`). One owner, the loop, and no new
  seam. Sample `events.envelopes.sse`, held to tehas's spec's shape until
  its `api/event-page.schema.json` is vendored.
- Next: `ticket.*` and `change.*` on the stream after I4, with an Obeya
  issue first; each T11 field as it is vendored.
- The plugin delivery (2026-11-24): specified, not delivered, in
  `docs/specs/2026-11-24-plugin-delivery.md` and listed in the contract's
  "What is building" with no surface or schema promise, since the owner
  has promised no plugin surface yet. The check `event-names` holds every
  name of tehas's `api/events.txt`, the four raised today among them, and
  wire's tests hold the pattern to that list.

### I12. Clean house

The owner's rule (2026-11-22, through work-a7, the trio's program
manager): industry 2.0 keeps no backwards compatibility.

- No compat adapters, aliases, deprecated flags or toggles that keep the
  old behaviour of a previous API.
- No support for tehas before 2.0. The ports adopted at I4 are not
  affected.
- The experiments of 0.37 to 1.x that never became core go.
- Migrations cover only 1.0.x to 2.0.
- An existing configuration either loads as it is, or `industry upgrade`
  rewrites it to the 2.0 form and says what changed. A 1.0.x
  configuration never fails to load, and 2.0 then reads only the new
  form.

`industry om intake` and `[om] outbox` stay untouched: tehas-om is
outside the trio. Ask work-a7 before changing them.

**The config check.** `cargo xtask config-check --settings <path>`,
agreed with tehas's session, proves the last point on real
configurations. It copies each instance's `industry.toml`,
`factory.toml`, fleet files and unit layouts, runs `industry upgrade`'s
config rewrite on the copy, and loads the result with the 2.0 loader. It
prints `pass <instance>`, `fail <instance>: <reason>` and `changed
<instance>: <what>` lines, with a `pass <instance>/<factory>` line for
each factory loaded before its instance's `pass`, exits 1 on any failure and 78 when
`--settings` is missing or names nothing, and never skips. With `--render
<out>` it also writes each loaded factory's pushed form into
`<out>/<factory>/`, its `instance.env` from `settings::view::push::instance_env`,
the one function `factory create` and `factory upgrade` push from, so
tehas's own config check can run on it. The final
review runs it against the private settings checkout. The gate tests the
same rewrite on committed, cleaned fixtures, with no host or client
names.

The inventory, what is kept and why, the six items waiting on work-a7's
answer, and the order of pull requests are in the annex,
`docs/plans/2026-11-22-clean-house.md`. Its first pull request is the
rewrite and the config check, which every later removal of a key 1.0
accepts builds on. The last ones wait for the trio's signed pull and for
I9's contract step.

Pull request 1 is done. `settings::rewrite` takes out only keys no
release reads for what it does: `[disk] pause_*` and `[workshop]
host_label` set to `-host`, which 1.0 loads only to say they are unused,
and `GH_CYCLE_TOKEN`, which `factory create` already keeps from every
factory. A key that is still read (`[workshop] retract_links`, done in
#1622, `[concierge.limits] filed_per_day`) gets its rewrite in the pull request
that removes it. `[[app]]` (#1668), `terminal_chat` (#1671) and
`INDUSTRY_GITHUB_APP_ID` (#1675) each got their rewrite in the pull request
that removed them.

`industry upgrade` works the rewrite out first and writes nothing until
every gate that refuses has passed (not newer, the oldest release, the
download and its signature, and the new release's `settings check` on the
rewritten copy). Decided (2026-11-22): 2.0's `industry settings check`
runs the rewrite on a copy before it loads. A 1.0.x release upgrading to
2.0 asks that check, so the jump passes on a host that still holds the
old keys, with no 1.x patch release.

The deploy order: run `cargo xtask config-check` on the settings
repository, merge the changes it names there, then upgrade. The upgrade
then finds nothing to rewrite. A rewrite on the host changes the
checkout, and `industry-pull` (`git pull --ff-only`) cannot move a
checkout with a changed file, even when the commit it pulls holds the
same change.

Done when: every item of the inventory is removed, or recorded in the
annex as kept with its reason; `cargo xtask config-check` passes on the
settings checkout; and the final review's grep for leftovers finds none.

## Grading

Each rule gets one band. The grade is the ten bands, never a sum.

| Band | Score | Means |
| --- | --- | --- |
| `absent` | 0 | The code breaks the rule widely, and nothing measures it |
| `partial` | 0.25 | Holds in some modules only, or its breaks are not all listed |
| `mostly` | 0.75 | Holds in most modules, and every break is listed, each counted in the test or written in `docs/architecture.md`; widespread breaks are `partial` even when listed |
| `met` | 1 | Holds, or holds to a written floor, and CI checks it where it can |

Pass lines:
- **adopting:** every rule `partial` or better, the test in CI and the
  map written;
- **conformant:** R1 to R4 and R6 to R10 `met`, and R5 `mostly` or
  better.

The baseline is the session's reading at 1c56d28b, not yet graded by a
fresh reviewer:

| Rule | Band | Why |
| --- | --- | --- |
| R1 | partial | labels and factory-api have one owner; GitHub is known in five crates |
| R2 | partial | `Backend` and the gateway are ports; GitHub is a transport |
| R3 | mostly | the pure crates are pure but for rubrics; nothing checks it |
| R4 | partial | factory-api and wire are typed; `Value` is everywhere else |
| R5 | partial | two god crates; settings shallow |
| R6 | partial | github-client caches; no budget owner, failures reach callers |
| R7 | partial | many tests pin GitHub's shapes |
| R8 | partial | crates exist, but the god crates hold everything |
| R9 | mostly | the surface list holds 1.x; no 2.0 list yet |
| R10 | not graded | |

Grade at the end of I0, at the end of I4, and before the final pull
request.
- The grader sees only the code at that commit and the rubric, not this
  plan or the session that wrote the code.
- Each band names its evidence: a count, a file and line, a test.
- A person confirms the grade.

## Done

All of these, in the last pull request into the branch:

- every count in `architecture.toml` at 0 or at a floor written in
  `docs/architecture.md`;
- a fresh grade at **conformant**, confirmed by the owner;
- `.tehas/coding-standard` says `v2`, and the architecture test passes
  without `--force`, against the base;
- `scripts/verify.sh` passes, and the surface test holds the 2.0 list;
- I11's "Done when" holds: the events dispatched, the plugin delivery
  specified;
- I12's "Done when" holds: the inventory removed or kept with its
  reason, and `cargo xtask config-check` passing on the settings
  checkout.

Then, once tehas 2.0.0 and tehas-obeya 1.0.0 are ready with it:
1. the pull request into main: main fast-forwarded to the branch's tip;
2. the bump to 2.0.0;
3. the tag, when the owner says, with the trio's. Nothing is tagged
   before.

## Open, for the owner

- Each contract change I9 lists, before it is made.

## Log

Append a line per event: the fork, each step's pull requests, each port
of main, each grade. A row may name its branch in place of its pull
request's number, so it needs no second push once the number is known.

| Date | What | Commit or PR |
| --- | --- | --- |
| 2026-11-21 | Plan written; the owner chose a branch with a freeze; the plan waits for v1.0.0 | #1535 |
| 2026-11-21 | v1.0.0 tagged on 47bd7d6a; #1535 brought up to date and merged | 033fd78a |
| 2026-11-21 | Forked `refactor/coding-standard-v2` | 033fd78a |
| 2026-11-21 | Plan: the trio, the adapters, the rename (I10), additions to I0, I6, I9 | #1541 |
| 2026-11-21 | I0: architecture test copied from tehas-obeya 03b2e87 (#46); `architecture.toml` with 41 checks and one report at the fork's counts; the map, contract and rubric (tehas-docs ee303f1) in `docs/architecture.md` | #1543 |
| 2026-11-21 | I0 merged; grade below adopting (no CI job then; #1544 added it) | #1543 |
| 2026-11-21 | The owner: one shared set of ports from tehas T4; I4 adopts them and waits; the needs written | #1546 |
| 2026-11-21 | I3: rubrics takes its files from its caller (`RubricSet::from_files`, `load_dir` gone); the login rule moves into queue::login and its callers ask it there, so queue drops settings; `core-effects` 2 to 0, `core-inward` 2 to 1 | #1545 |
| 2026-11-21 | I2: label words in text and prompts filled from `queue::ticket::label` by `queue::fill!` (`label-words` 19 to 0, `label-words-prompts` 11 to 0); the labels industry writes are consts of `queue::ticket::industry` (`industry-labels` 7 to 0); `markers` stays 7 | #1547 |
| 2026-11-21 | I5: `industry/src/edit.rs` moves into `settings::edit`, with fleet's retag (`Retag`), the workshop's files (`settings::workshop_files`), `factory_file` and `instance_files`; new check `settings-files` 12 to 0; the per-consumer views of settings move to I7, the carve | #1549 |
| 2026-11-22 | The owner's decisions: no tags from the branch, release candidates included, until the owner says; three ports (tickets, blueprints, the code host), only the GitHub adapter built; the event system as I11; the bands read as extent and listing, the rubric's §9.2 from tehas-docs 7a281f3, I0 regraded below adopting; the ports' needs split into ticket and blueprint level | #1551 |
| 2026-11-21 | I6, first part: `factory_api::factory` holds `Backend`, `Output` and a `Factory` handle with named methods; industry and fleet callers moved; `tehas-argv` 21 to 0; new check `factory-one-way` 20 to 0; `tehas-argv` widened to shell lines (millwright's, adopt's pack, the update), at 1: millwright's `history --issue`, a departure until I9; `tehas-install-layout` 40 to 33; a contract test holds each built command to `commands.txt`. Left: gate-client, engineer's factory traits, fleet over Backend, the install layout | #1550 |
| 2026-11-22 | The I0 review's checks: the fakes count, `github-calls` sees `ask` and `list`, `chat-wire` widened, new `github-statuses`, four R7 test checks, two page checks, locks at 0, Floors; Obeya's answers pinned by tests and public (`docs/contract.md`, the owner's call), the four sentences in `workshop::obeya::says`, new Obeya and gateway samples | #1552 |
| 2026-11-22 | I6, second part: fleet's report reaches a factory through `Backend` (its `Ssh` backend, the same words); the cleaner's command and a host step's `tehas` line written once in backend.rs; gate-client's factory reads named and typed, industry's own through an `Answer` (a `Value` inside until I8), and the gate history read into `GateAnswer`; gate-client and engineer's factory traits stay, the reasons in architecture.md, the MCP reads added to I8; `tehas-install-layout` widened to `{}/tehas/` paths, 35 at the base to 32, `tehasbot-commands` 4 to 3, `untyped-signatures` 544 to 540; no factory-api item added or changed. "Done when" holds for industry and fleet, not for millwright's ssh lines | #1553 |
| 2026-11-22 | The owner chose I7's carve ("ports first"; D1 gate-client stays its own crate, so the brief's fold is dropped; D2 web-kit into net, site and `settings::secrets`; D3 to D6 as the brief). I7, first part: the carve, the order of pull requests, what waits for I4, the contract effects and the risks written in I7; tehas#2782 added to I9; the target crate graph in R8's layers in docs/architecture.md; new checks `tests-reach` 259 (every `pub mod` under src, with the reports `tests-reach-crates` 220 and `tests-reach-nested` 39), `adapters-inward` 2, `shared-inward` 1, `exit-outside-industry` 0. After review: fleet onto `provision::layout`, patterns move with names, `loop-control-inward` at the rename, tests before moves, move pull requests merged with a merge commit, `is_login`, `is_repo` and `is_tag` to queue, tehas#2782's confirmed verb `tehas answer` in I9. No code changed | #1554 |
| 2026-11-22 | I7, first carve: github-app folds into `github_client::app` (a pure `git mv`, then the edits); its callers ask `github_client::app`, the wizard's unused dependency goes, `token_answer`, which had no caller, goes, so `installation_token` is the one mint parse; `installation_path` checks owner/name through `split_repo`, one rule, the generator's `GITHUB_APP` path goes; `github_app` in retired.names; `api/surface-1.0.txt` unchanged; every check's count unchanged but `tests-reach`, 259 to 260 (github-app had no module, and github-client gains `pub mod app`); `adapters-inward` and `shared-inward` drop github-app at 2 and 1 | #1556 |
| 2026-11-22 | I7 step 3, `net`: web-kit's connector (`https`, `https_only`, `https_tuned`, `Https`, `Resolver`, `Addrs`, `Tuning`), settings' `safe_hosts` with `is_server_url`, and `now` moved into the new crate `net` (a pure `git mv` commit, then the edits); every caller asks net, with no re-export left in web-kit or settings. web-kit's settings edge went with the connector, so `shared-inward` 1 to 0 here, not at step 4; `tests-reach` 260 to 259; `local_suffix` takes the landing site's name from its caller, so net holds no copy of it; `core-effects` reads `net::now` (0), `core-inward` names net (1); every other count unchanged. Surface unchanged | #1557 |
| 2026-11-22 | I7 step 4, `settings::secrets`: web-kit's secret readers (`secret`, `group_secret`, `group_mode_ok`) and util.rs (`hex`, `same`, `random`, `random_id`) moved into settings (util.rs a pure `git mv` to `settings/src/secrets.rs`, the readers in its private `file` module); every caller asks `settings::secrets`, with no re-export left in web-kit. `is_login` and `is_repo` moved to `queue::login`, `is_tag` beside `Tag` in `queue::milestone`, their tests with them; github_setup.rs's private `is_login` went, and with it its leave for `--`: queue's stricter check now reaches the four sites it held, the converted App's slug (`convert`, github_setup.rs:314), `is_org` (679) and the two owner checks of a new app, industry's (849) and a factory's (979), each pinned by a test at github_setup's interface; kept, because GitHub refuses such logins and settings already refused such a slug at load. millwright's `pulls::is_login` asks queue. wizard gains queue; engineer, fleet, millwright and patrol drop web-kit. `tag-order` 11 to 10 (settings' `is_tag` now in the allowed file); `tests-reach` 259 (web-kit `util` out, settings `secrets` in); every other count unchanged. Surface unchanged | #1559 |
| 2026-11-22 | I7, step 6, first part (workshop prep): the store keeps typed records, a wizard draft's row as `store::Filed` and a change as `store::ChangeRow`, in the same JSON text as before (tests read rows as the old code wrote them), and a row of neither shape reads as a lost press, as before; no stored JSON of a shape industry does not read is left in store.rs, so no floor; `mask_secrets` and its rules move from console.rs into `scrub`, its tests with it, scrub the workshop's one owner of them (millwright knows token shapes twice more, and the three disagree: docs/architecture.md, R1, with step 7 as their home); `untyped-signatures` 566 to 562; `api/surface-1.0.txt` unchanged | #1558 |
| 2026-11-22 | I7, step 6, second part (workshop prep): `session::Keep`, the ten store calls the sessions make (open and close a shift, a skill read, the merge guard's holds and their count, append, recent, an answer, the waits and their write), which `Store` implements in place of its inherent methods; `Session::start` takes an `Arc<dyn Keep>`, and a test runs a session on an in-memory `Keep`; `board.rs` (private) holds the App's kept state and channels as one `Board` (tabs and their syncs, the changes, lines and live channels, status, known, usage, activity, achievements, the floor reads), App 29 fields to 20; no route's answer changed; every check's count unchanged; public items 4554 to 4545 (store's ten calls are trait methods, `Keep` added); `api/surface-1.0.txt` unchanged | #1560 |
| 2026-11-22 | I7, step 6, third part (workshop prep): the panels' read and HTML halves split, so the reads can move to workshop-sync at step 9 and the drawing stays in the workshop: `achievements_panel` (a private `#[path]` module of achievements until now, which re-exported it) is a module of its own that reads achievements, and `Factory::history_lines` and `closed_issues` go to the read half, `Mark::class` becomes the panel's `mark_class`; `activity_panel` takes `section`, `line` and `LINE` from activity, which keeps the read of millwright's memory; `liveness_panel` takes `panel` from liveness, which keeps what to note and its mark; the tests move onto the new paths with the same inputs; `tests-reach` 259 to 262 (why written: 3 more, net, until workshop-sync's surface is narrowed at I4's workshop step, when the reads go behind `Board` and the ports; step 9 moves them still public); `api/surface-1.0.txt` unchanged | #1561 |
| 2026-11-22 | `cargo xtask tehas pull --commit <sha>`: tehas's files from one commit on tehas's `refactor/coding-standard-v2`, unsigned, the branch checked by git (`merge-base --is-ancestor` on a treeless fetch); a MANIFEST of `branch`, `commit` and `unsigned`, as tehas-obeya#64; a plain `check` refuses it, `check --branch [--again]` takes it, and the vendored job's `check --base` (`check_mode`) asks it only on a pull request into this branch. A typed `Commit` and `Pin` (the kit's commit inside `Pin::Tag`); `vendor/tehas/PIN`, the one line industry includes, held to the MANIFEST (the only change to vendor/tehas, still v1.2.0); `github-web-urls` 23 to 21 (one `repo_url`); AGENTS.md names both forms | #1563 |
| 2026-11-22 | I7 step 5, `site`: what was left of web-kit (the reply helpers, `Html` and `escape`, `segments`, `bearer`, `gzip`, `modules`, `theme`) and the workshop's `markdown.rs` moved into the new crate `site` (a pure `git mv` commit of crates/web-kit to crates/site and of markdown.rs and its tests, then the edits); every caller asks `site::...`, and each askama.toml names `site::Html`; web-kit is deleted, and `web_kit`, `crates/web-kit`, `web-kit = ` and `workshop::markdown` are in retired.names. The workshop keeps the two markdown tests that read its own lines and scripts, in `tests/it/markdown_shown.rs`, with the same inputs. `shared-inward` lists `crates/site/Cargo.toml` in place of web-kit's (0), `core-inward` names site in place of web-kit (1); AGENTS.md says `site::gzip` and `site::modules`. Every check's count unchanged: `tests-reach` 262 (workshop 48 to 47 at the root, site 4, web-kit's 3 gone). chat.css's comment names `site::theme::SHARED` and swap.js's names `site::markdown`, so their hashed names in the workshop's assets.rs change (`CHAT_CSS`, `SWAP_JS`); no other generated line changes, and the import maps are the same. `api/surface-1.0.txt` unchanged | #1564 |
| 2026-11-22 | I7 step 10, first part (industry prep): industry's version is passed in, from main.rs's `release::version()` (the binary's, 1.0.0), to `create::create`, `install`, `upgrade_tokens`, `lifecycle::Upgrade` (`industry_version`) and `obeya::create` and `config_json`, so provision and the services read no `CARGO_PKG_VERSION` of their own; an install, an upgrade's pushed tokens and Obeya's config are tested with 9.8.7, no crate's version, so a read of a crate's own fails, and a test holds main.rs to passing `release::version()`. `status::view` takes the installed skills repositories, which main.rs reads; `Reader::from_secrets` moved to main.rs as `reviews_reader` (in retired.names). Step 15 notes `host/upgrade.rs`'s own read of the version, step 13 `workshop::repo_skill_names`' read of the skills record. Every check's count unchanged; public items 4561 to 4560; `api/surface-1.0.txt` unchanged | #1565 |
| 2026-11-22 | I7 step 10, second part (industry prep; a pure `git mv` commit, then the edits): `industry/src/mcp.rs`, which only a test called, deleted, and `tests/it/mcp_records.rs` writes its two readers of industry's parts, with the same inputs and assertions, so the MCP samples stay real answers; `industry/src/remanufacture.rs` folded into remanufacture as `remanufacture::factory` (remanufacture gains settings and queue; the lock is industry's, passed in from main.rs, and a test holds that a lock not taken is refused in its own words, with nothing written; `record_sent` takes its factory, module and backlog as an `Order`). The layout module `industry::layout`, which provision takes whole: host's `layout.rs` (as `layout/mod.rs`), `answers` and the system units, and `layout::release` (industry's and Obeya's release names, cut from `host::release`, which keeps the signatures and `version`). The services' addresses stay `settings::bridge`'s (the workshop reads them); settings_phase's re-export of them went. The containers' units (`workshop_units`, `concierge_units`, `wizard_units`, `obeya_units`) moved beside their containers, so the layout names no container. fleet's copies stay for step 12. retired.names: `industry::mcp`, `industry::remanufacture`, `host::layout`, `host::answers`, `host::units`, the eight `host::release::` names that moved, and settings_phase's bridge re-exports. `untyped-signatures` 562 to 560, `tests-reach` 262 (industry 32 to 31 at the root, host 18 to 15, layout 3, remanufacture 2 to 3), every other count unchanged; public items 4560 (after #1565) to 4558; `api/surface-1.0.txt` unchanged | #1567 |
| 2026-11-22 | I7 step 11, `industry-loop` (a pure `git mv` commit, then the edits): crates/control became the package industry-loop, with control's lib.rs as `src/control/mod.rs` and refresh.rs beside it, so `control::` lives on as the module `industry_loop::control`; its lib.rs holds `pub mod control` only, and `limit_known` (D3) is there with the rest. industry and the moved tests ask `industry_loop::control::...`, with no assertion changed. The core globs of `core-effects` (0), `core-untyped` (8) and `core-supplier-words` (23) point at `industry-loop/src/control/**`, each count the same. `core-inward` 1 to 0, and that is a move, not a fix: the factory-api edge is now a shell crate's, and the module's use of tehas's types is written as an R8 departure in docs/architecture.md. `industry-loop` takes control's place in the patterns of `adapters-inward` (2) and `shared-inward` (0), and joins `core-inward`'s. New check `loop-control-inward` (R8, 0) reads the module's source: no settings, gateway, github_client, gate_client, mcp, model_client, wire, net, site or web_kit, written relative, absolute or as `extern crate`, and no `crate::` or `super::` path out of control; its companion `loop-control-packages` (0) refuses a `package = ` rename of those crates in industry-loop's Cargo.toml. `pull-structs` 8, control's `Pull` now in industry-loop/src/control/refresh.rs. `tests-reach` 262 to 263 (control's `pub mod refresh` now nested under `pub mod control`). retired.names: `crates/control` and `control = { path`, the Cargo path forms, not the module's name. Public items 4558 to 4559 (`pub mod control`); `api/surface-1.0.txt` unchanged | #1569 |
| 2026-11-22 | I7 step 7, `workshop-sessions`: session (with `system.md`), rpc, pacer, shift, ask, scrub, scratch, shell, leftovers, feed, relay and line moved whole into the new crate (a pure `git mv` commit, then the edits; no moved source changed), with `Sink` from web.rs into session.rs and `record::day` into `session::day` (the session its one caller); relay reads its key with `settings::secrets::secret`. `line::shown` stayed in the workshop as `web::shown`, so the crate depends on net, queue and settings only. Tests split first in the workshop, with the same inputs: session_alone.rs (the in-memory `Keep`, pi's environment, the resume lines), shell_command.rs (runs `industry-workshop -c`, stays) and ask_tool.rs (runs millwright, stays); 214 integration tests and 4 unit tests move, 1,446 in all before and after. New check `workshop-sessions-inward` at 0; `beat-type` and `pi-wire` follow session.rs and rpc.rs; `workshop-sessions` in the patterns of `core-inward`, `adapters-inward` and `shared-inward`; every count unchanged, `tests-reach` 262 (workshop 47 to 35 at the root, workshop-sessions 12). The token shapes wait for a pull request of their own. The gate on this host (128 cores, warm): 156 s, 162 s under `taskset -c 0-15`; the base 155 and 154 | #1566 |
| 2026-11-22 | I7 step 7, the session's tests: `Kept`, the in-memory `Keep`, keeps what each call received as the store does (lines numbered across factories, each shift's skills, repositories and end, skill reads, guard holds, the first answer, the waits) and moves to workshop-sessions' tests/it/support.rs with the tests' shared helpers (the factory, the fake pi, the session's directory, `long_shift`, `line`); `unique_mark` goes to `testing`. session.rs (81 tests) and session_bounds.rs (4) move to workshop-sessions and run on `Kept` with the same inputs and expectations; the two that read the shifts' rows with SQL read `Kept::shift_rows`. waits.rs's six store-free tests move; its store round trip stays as the workshop's waits_store.rs, and both read the report from one fixture, waits-report.md. workshop-sessions 218 to 309 tests, the workshop 1,228 to 1,137; the R7 departure for the session's tests on the store goes. One check of the store's rules (line numbers across factories, `recent` as the last N oldest first, the first answer stands, waits per factory), `testing::keeps_as_the_store_does`, runs on `Kept` and on the workshop's `Store`, each answering its small `Keeper` trait, so the fake cannot drift and no dependency edge is added. Every check's count unchanged, `tests-reach` 262 | #1568 |
| 2026-11-22 | #1562, expand step (tehas-obeya#61): tehas vendored at eb3f9f58 (`tehas answer`, and its `--text -` from tehas#2808), with `host/docs/api.md` vendored too; factory-api `Factory::answer` with `AnswerAsk`, `Choice` and `AnswerOutcome`, the printed answer crate-private, `TEXT_MAX` (24 public names added, none removed), and `Backend::run_input`, the one command with standard input; `factory-api-types` widened to `AnswerAsk` and `AnswerOutcome`, at 0; the gate's `factory answer`, gate-client's `factory_answer`, `watch::Floor::answer`; the new press `{issue, choice, text?, by}` on the Obeya and ticket page act routes beside the old tick, with five `act.answer.*` samples; an answer in words on standard input through the gate; `millwright::release::tick_body` stays (a release tracker of industry's own); two tests adjusted for the branch's versions.env and commit naming; every check's count unchanged | #1570 |
| 2026-11-22 | I7 step 8, `workshop-auth` (a prep commit, a pure `git mv` commit, then the edits): auth.rs and presence.rs moved whole into the new crate, with their tests. `SignIn { authorize_url(site, state), exchange(code) }` is workshop-auth's seam, which the workshop's `GitHubSignIn` implements in github.rs, holding the forge's settings (web, client id and secret, taken out of `Oauth`, now `Sites` with the origin alone) and GitHub's authorize URL; `Auth::new` takes `Sites` and a `SignIn`, and `Auth::gh` went: the App keeps the GitHub client a signed-in person's calls go through beside the sign-in (`web::SignedIn`), and `sign_in_with` takes both. `ObeyaAccess` stayed in the workshop as `workshop::obeya::ObeyaAccess`, beside `NOT_ON`. The auth tests run on a SignIn fake (`Forge`) with the same inputs, and three new ones drive `finish` through it; the authorize URL test moved to the workshop's github.rs tests and Obeya's access tests to its obeya.rs tests. New check `workshop-auth-inward` at 0; `workshop-auth` in the patterns of `core-inward`, `adapters-inward` and `shared-inward`; `tests-reach` 263 to 262 (workshop 35 to 33 at the root, workshop-auth 1); `github-rest-paths` 109, auth.rs's one now github.rs's; every other count unchanged; public items 4563 before and after; `api/surface-1.0.txt` unchanged. retired.names: `workshop::auth`, `workshop::presence`, `Auth::gh`, `auth::authorize_url`, `auth::ObeyaAccess`, `workshop_auth::ObeyaAccess`, `workshop_auth::authorize_url`, `Oauth` | #1571 |
| 2026-11-22 | I7 step 12, `provision` (a tests-first commit, a pure `git mv` commit, then the edits): create (with Runner and System), adopt, lifecycle, hold, journal, archive, analytics, history, disk, backend.rs, github.rs and the layout module moved whole into the new crate, with their tests; industry asks `provision::<module>`, with no re-export left. The file lock went to settings (`settings::lock_as`, `Held`, `Locked`), `alerts::stamp` to `wire::stamp`, and the liveness probe's impl on `Incus` to industry's liveness.rs (on `Incus::exec_in`, which builds `exec <container> --` in the adapter, so no incus argv leaves backend.rs), so provision names no loop module; `Step::new`, `unless_cmd`, `input` and `boot_step` are public. The tests that run the built program stay in industry (adopt_command, disk_command, journal_command, lifecycle_command, supported, bootstrap_download), and industry's common fake GitHub went to `testing::fake_github_app`. fleet asks `provision::layout` (the fleet's directory and plan file joined it) and its release names, drops layout.rs, releases.rs' copies and its dev-dependency on industry. The ANALYTICS path and contract.md's sends row moved. New checks `provision-inward` 0 and `provision-loop` 1 (D3); provision in the patterns of `core-inward`, `adapters-inward` and `shared-inward`; `repo-names` 7 to 6, `tests-github-paths` 192 to 186, `github-rest-paths` 109 to 112, `fake-github-shapes` 25 to 31 (rescoped to the moved fake), `untyped-fakes` 108 to 111; `tests-reach` 262. Public items 4588 to 4595; `api/surface-1.0.txt` unchanged. The gate on this host (128 cores, warm): 198 s, 176 s under `taskset -c 0-15` | #1572 |
| 2026-11-22 | #1562, only by the verb (the owner: industry 2.0 manages tehas 2.0 factories only): tehas vendored at 783f84f0 (tehas#2813, `answer` in `tehas api --json`); factory-api `ANSWER` in `OPTIONAL`, a test holding `NEEDED` and `OPTIONAL` to the vendored `features.txt`; the sync reads `answer` with the start order (`watch::Ordering::features`); one decision, `ticket_chat::answer_route`: the new press to `tehas answer`, a factory without `answer` 409 (said by the feature), the old press 409, before the read 503, never a tick; the ticket view and proposals greyed by the same decision; `Ordering::start_order` went, its test on `features()`; `act.answer.json` re-recorded as the 409; `question.answers` left open, since no factory read gives tehas's question record; I9 says `LOWEST` rises to v2.0.0 at the trio | #1576 |
| 2026-11-22 | I9, the Protolab (tehas T14, tehas#2826; tehas-obeya#80): factory-api's `Status::prototypes` and `Prototype` go (4 lines of `api/surface-1.0.txt`, listed in the contract's "Changed in 2.0"); `label::PROTOTYPE` goes and `label::DROPPED_UPSTREAM` holds `tehas:prototype` apart for the labels test until tehas's T14 is vendored; the ticket page's first stage is renamed Idea (key `idea`, `now` with the box on it until in line, `done` after), and `progress::Lab`, `lab_url`, `Mark::Skip` and `Part::Ago` go, with the renderer's part kind `ago` (a stage fact's `ago` stays); the Obeya samples with a progress line re-recorded, `act.json` at Idea with `detail.at` 0 and the rest with every `at` unchanged; the Protolab parked in `docs/specs/parked-protolab.md`; `factory create` asks only `tehas-preview.timer` before it starts the edge router; the contract's rules let a public name go before I9 when the owner's 2.0 decision removes its thing (#1550, #1577); every check's count unchanged | #1577 |
| 2026-11-22 | I7 step 9, `workshop-sync` (a prep commit, a pure `git mv` commit, then the edits): github, fields, milestones, ticket_chat, tickets, progress, flow, obeya with obeya/says.rs and `ObeyaAccess`, assistant, news, watch, store, the read halves achievements, activity and liveness, board and the new ports moved whole into the new crate, with their tests and fixtures; every caller asks `workshop_sync::<module>`, with no re-export left. First, in the workshop: `Known`, `Usage`, `Book` and `SLOTS` moved beside `Board`, the stand-in traits and `GitHubSignIn` into `ports`, the one place I4 swaps, and the passes reach the App through `watch::Hub`, so workshop-sync names no workshop; after review the Hub holds the 8 calls that need the App and `board()`, the 20 calls on the kept state alone are `Board`'s, the live line is read into a `LiveLine` in the pass, `AnswerFault` is `ports::AnswerFault` (in retired.names as `watch::AnswerFault`), and the passes' tests run in workshop-sync on `Hubbed`, an in-memory `Hub`. The OBEYA and OBEYA_SAYS paths moved, with `obeya-sentences`' allowed path, what and why, and contract.md's `obeya-sentence` and release-tracker rows and the path under its sentences heading. New check `workshop-sync-inward` at 0; workshop-sync in the patterns of `core-inward`, `adapters-inward` and `shared-inward`, and in `pi-wire`'s files; `foreign-sql` and `github-statuses` read the moved files. `tests-reach` 262 to 264 (board and ports public; workshop 33 to 18 at the root, workshop-sync 17), `untyped-fields` 53 to 54 (board's `Synced::open`, now `pub`); every other count unchanged. Tests 1,106 before and after (workshop 670, workshop-sync 436). Public items 4605 to 4628; `api/surface-1.0.txt` unchanged | #1578 |
| 2026-11-22 | I12, clean house: the owner's rule (no backwards compatibility, through work-a7), `cargo xtask config-check`, the annex `docs/plans/2026-11-22-clean-house.md` with the inventory, what is kept, six items waiting on work-a7 and the order of pull requests; work-a7 named the trio's program manager, with the leads | #1579 |
| 2026-11-22 | #1562, `tehas question` and the contract step: tehas vendored at 08c6f5ff (tehas#2830); factory-api `QUESTION` and `Factory::question` with `QuestionOutcome`, `Question`, `Offered`, `QuestionKind` public; the gate's `factory question`, gate-client's `factory_question`, `Floor::question`; the view's `question.answers` and `stop.answers` in place of `question.choices`; the buttons, the terminal and proposals on the new press; the old press, the tick path and `act.answer.json` gone, the distinctive removed names in `retired.names`; `ticket.stopped.json` recorded; I12 items 16 and 18 done | #1562 |
| 2026-11-22 | I12, pull request 1 (the annex's order): the 1.0.x-to-2.0 config rewrite in settings (`rewrite.rs`: `rewrite_industry` pure on industry.toml's text for `[disk] pause_*` and `[workshop] host_label` set to `-host`; `rewrite` reads a tree and fails closed; `Rewrite::write` writes atomically and names what it wrote when it stops; `rewritten_copy`, `is_instance`; `unused_secrets` names `GH_CYCLE_TOKEN` with its reason; `factory_dirs`, the one reading of `factories/` that `load_each` and the rewrite share). `industry upgrade` works it out first and applies it after every refusing gate, the new release judging the rewritten copy; `industry settings check` judges the rewritten copy too (decided), so 1.0.x's jump to 2.0 passes; `cargo xtask config-check --settings <path>` (`changed`, `pass`, `fail`; exit 1 on a failure, 78 without a directory). `retract_links` and `filed_per_day` are still read, so their rewrites go with their removals (annex 13 and 15). `api/surface-1.0.txt` unchanged | #1581 |
| 2026-11-22 | I9, what tehas 2.0 removes: the Dropped, To a plugin and Renamed tables and their order, with the decisions of 2026-11-22 (every millwright start through `tehas start`; the bridge dock stays in core; the shared rules move to `pages.css`; `/<pool>/v1/cluster` retired; an explicit old `release_repo` rewritten, not refused); the box parser and the old `held.clear` text on I12's list; three rows in the contract's "Changed in 2.0" | #1582 |
| 2026-11-22 | I9, every millwright start through `tehas start` (the grant row's first part): factory-api `HOST_START` moved from `OPTIONAL` into `NEEDED` (`vendor/tehas/api/features.txt` lists `host-start`), so a factory without it is not managed; millwright's `StartBy` and `Factory::start_by`, the label arm of `run::run`, `comment::render_by` and the `change` offered under a label went; `Facts::approved_by` names the allowed person whose approval a start carries out, the comment names them, and a decision whose approver changed while the model read is left; industry's `millwright::start_by` became `can_start`, which refuses an api without every `NEEDED` word. `max_starts` and `TEHAS_MILLWRIGHT_MAX_RETRIES` stay for the grant pull request. In review, the owner's decision: `Action::Change` and its check rules, `Decision::change`, `Facts::last_change`, `comment::change_of`, the model's `change` field and prompt text, and millwright's `Factory::gives_files` went (settings' `gives_files` left for I12); an older `action=change` marker still reads as a start; the script's no-park question is known by a new marker line `<!-- tehas:millwright asked=no-park -->`, with the old refine words kept for comments from before until 2.0, so its options and the refine question name `tehas start`, not `tehas:ready` or the grant; `run::NoHostStart` moved into the tests. retired.names: `StartBy`, `start_by`, `render_by`, `ask_start_by`, `Action::Change`, `change_of`, `last_change`, `CHANGE_HEAD` (`action=change` waits for the skills text). `api/surface-1.0.txt`: `marker-action change` out, `marker <!-- tehas:millwright asked=<key> -->` in | #1585 |
| 2026-11-22 | I9, All hands (Order, step 1): the decision's pool rule goes (`Report::all_hands`, `Why::AllHands`; `plan` is off only under the disk guard; the waiting limit and the passed-over mark no longer stand aside), with its tests, and the plan test holds that every factory but a disk-held one plans; the loop's reason "industry: another project is all-hands" and `industry status`'s "another factory is all-hands" go; `observe` no longer counts a fresh status without `allHands` as down; factory-api's `Status::all_hands` goes (1 line of `api/surface-1.0.txt`), and a status carrying the field still parses, since `Status` ignores unknown fields; the status row's `all_hands` goes from `wire::status`, `api/status.schema.json`, its samples and the MCP `industry_schedule` schema and sample; `label::ALL_HANDS` goes and `label::DROPPED_UPSTREAM` holds `tehas:all-hands` apart for the labels test until the pull; the contract's "Changed in 2.0" lists it; every check's count unchanged | #1584 |
| 2026-11-22 | I7 step 13, `service-containers` (a prep commit, a pure `git mv` commit, then the edits): workshop, wizard, obeya, concierge, toolchain and host/names.rs (as `names`) moved whole into the new crate, with each container's units and their tests; industry asks `service_containers::<module>`, with no re-export. `workshop::create` takes `Skills { dir, installed }`, main.rs reading the host's skills record, so the crate reads none of its own; the signature check went from host::release to `provision::layout::release` as `verify_industry`, `verify_obeya` and `is_key`, with its tests and fixtures, and `verify_with` folded into `host::release::verify`. `workshop-skills` stays in crates/industry/src, read by relative path; the generator's WORKSHOP_RS path moved. The crate depends on factory-api, github-client, net, patrol, provision, queue and settings (no site). New check `service-containers-inward` at 0; the crate joins `core-inward`, `adapters-inward` and `shared-inward`'s patterns; `github-statuses` follows concierge.rs and `industry-labels` reads the crate. Every count unchanged; public items 4643 to 4644 (`Skills`, and `verify_industry` for `verify_with`); `api/surface-1.0.txt` unchanged; nine names in retired.names | #1583 |
| 2026-11-22 | I12, pull request 7 (the annex's order): `TEHAS_TICKET_CONCURRENCY` goes, provision's `RENAMED_MAX_CYCLES` and its arm in create's push check, and its arm in `settings::concurrency_in_env`; the `TEHAS_MAX_CYCLES` checks stay, and the tests that named the old name name `TEHAS_MAX_CYCLES`, an exported line among them; no rewrite, since 1.0 refuses the name in a factory's `instance.env` at load (`concurrency_in_env`, v1.0.0's settings lib.rs:3621) and industry.toml has no such key; both names in retired.names | #1587 |
| 2026-11-22 | `cargo xtask config-check` shows its coverage (asked for by work-a7): an instance that loads prints `pass <instance>/<factory>` for each factory `settings::load` loaded, in name order, before its `pass <instance>` line; a failure keeps its one `fail <instance>: <reason>` line; the annex's "The config check" and I12's paragraph say so; a test holds two factories of one instance to their order | #1588 |
| 2026-11-22 | I12, pull request 2 (the annex's order): the test-only helpers go, `store::set_releases`, `wizard::tools::READING`, `patrol::SYNC_AFTER`, `settings::is_client_id`, `Kept::age_of`, `achievements::CARDS_DAYS`, `usage_db::Store::issue_days`, engineer's `Store::copy_to` and `service_containers::names::caddyfile`, with millwright's `MW_MEM_SCRIPT` lever in tests/it/mem.rs; the names tests call `caddyfile_of`, the usage_db tests read the issue rows through `stored`, the older-of-two read rule is tested at the panel (`read_at`); no behaviour change; the distinctive names in retired.names; every checked count unchanged, public items 4643 to 4634 | #1586 |
| 2026-11-22 | I9, tehas vendored at 8f5678e5, the tip of tehas's v2 branch (from 08c6f5ff; 22 commits, tehas#2829 to tehas#2858). What the pull changed: `host/versions.env` follows pi-rukas's 0.15 line (`PI_RUKAS_FOLLOW=release:0.15`, tehas#2834 and tehas#2844), and the descriptions of `api/disk.schema.json` and `api/disk-cycles.schema.json` name `console/tests/disk.rs` for the shell test (tehas T15); no field, sample, feature word or label changed. The workshop tests' pi-rukas tags gain a 0.15 release (v0.15.50) so the vendored line resolves, line 0.14 is held to its own newest tag, and a branch pull is held to follow a minor line that the tags answer. Nothing was dropped yet (All hands, `tehas:prototype`, Outsource, the grant and Spec marks are all still there), so Order step 2 waits. No public item changed; `api/surface-1.0.txt` unchanged | #1589 |
| 2026-11-22 | I12, pull request 3 (the annex's order): `Factory::state_check` goes, a public factory-api method that only tests read, with factory-api's `STATE_CHECK` and `state_check_args`, and provision's `adopt::store_schema`, `adopt::read_store_schema` and `adopt::schema_of`, whose only reader outside tests was `store_schema`; adopt still checks the store through `store check` on both sides; docs/contract.md's "Changed in 2.0" gains "The state check is gone"; the end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they need no change; `api/surface-1.0.txt` loses `factory::Factory::state_check` (1339 names to 1338); the distinctive names in retired.names; every checked count unchanged, public items 4633 to 4631 | #1591 |
| 2026-11-22 | I7 step 14, `industry-loop` takes the loop (a prep commit, a pure `git mv` commit, then the edits): tick, status, alerts, liveness, line, reviews, usage, usage_db and refused moved whole into industry-loop with their tests, and industry's lib.rs lock and files with them; industry asks `industry_loop::<item>`, with no re-export. The loop names no provision or service-containers: factory-api's `factory::Backend`, the disk hold passed in as `tick::StateDir` (`provision::disk::hold_beside`), `factory_api::factory::REFRESH_TIMEOUT`, `wire::disk::Frozen::line`, and the workshop's container and state through the liveness `Probe` (`Probe::state`, industry's `WorkshopProbe`). New check `industry-loop-inward` at 0; `industry-labels` reads the crate. Every count unchanged; public items 4631 to 4634 on the merged base (0e1b8b3a); `api/surface-1.0.txt` gains `factory-api const factory::REFRESH_TIMEOUT` (1338 to 1339 names); nineteen names in retired.names | #1590 |
| 2026-11-22 | I12, pull request 4 (the annex's order): the foreman-era and chat-era refusals go: the `industry foreman` and `industry chat` stubs (now usage, exit 64), the `[foreman]` and `[chat]` table checks in industry.toml and factory.toml (both structs deny unknown fields, so either table now fails as unknown), `foreman_secret`, `chat_era_secret`, `CHAT_ERA_UPGRADE`, the two prefixes and their use in `other_key_of`, settings_phase's `chat_era_secrets` and the workshop's chat-era filter, `OLD_CONTAINERS`, and `WORKSHOP_CONTAINERS` for `WORKSHOP_CONTAINER`, the one name; `container_here` becomes `has_container`, asking only for `workshop`, and the upgrade's and create's guards on old containers go; service-containers' `workshop::CONTAINER` is `settings::WORKSHOP_CONTAINER`; deploy/README.md's "From foreman to the workshop" and "From the chat to foreman" go, and the contract's Settings rule names no foreman name; 1.0 refuses both tables at load (settings lib.rs:3852 and 4782 at v1.0.0), so they need no rewrite; a 1.0.x host may still hold an `INDUSTRY_FOREMAN_*` or `INDUSTRY_CHAT_*` secret, which `[mcp] key_env` could name once `other_key_of` drops the prefixes, so `settings::unused_secrets` adds them and `industry upgrade` unsets them from every layer after the gates, as it does `GH_CYCLE_TOKEN`; `api/surface-1.0.txt` unchanged; the distinctive names and refusal sentences in retired.names; `exit-literals` 87 to 85 and `tests-incus-argv` 326 to 321 (docs/architecture.md too), the others unchanged; public items 4634 to 4629 | #1592 |
| 2026-11-22 | I9, tehas vendored at 12a04bed, the tip of tehas's v2 branch (from 8f5678e5; 5 commits, tehas#2859, tehas#2860, tehas#2862, tehas#2861, tehas#2843). What the pull changed: the product wiki leaves core (tehas#2862), so `TEHAS_WIKI` goes from `api/settings-rules.json`, `wiki` and `wiki build` from `api/commands.txt`, `flags.wiki` from `api/api.schema.json` and the three api samples, and the `wiki.json` row from `host/docs/api.md`'s live files; answers in words and no tick changes anything (tehas#2843, T12.2 and T12.3): `api/state-check.sample.json` has store schema 26, `held.clear` in `api/status.busy.json` and `api/status.outsourced.json` reads "edit the body, or reply to the park comment with the word of one of its retries", and `host/docs/api.md` says a retry by reply is recorded with the how `reply` (`retry-tick` kept for history from before 2.0); the description of `api/host-bridge.schema.json` names `console/tests/host_bridge.rs` for the shell test (tehas#2859), with no field changed, so the workshop's bridge items stay as they are. Industry read none of it: no test quotes the schema version or the `held.clear` text, factory-api's `How` is the `tehas answer` record's (`answer`, unchanged) and engineer prints a run's how as it comes, so no code, test or fixture changed, and the I9 Product wiki row is done. Left: industry's box parser (workshop-sync flow.rs) for clean-house step 21, and the millwright adapter's "tick `Retry from a clean start`" text. No public item changed; `api/surface-1.0.txt` unchanged; no name for `retired.names`, since industry never had one | #1593 |
| 2026-11-22 | I12, clean-house step 21: industry's box parser goes, now that tehas#2843 (vendored at 12a04bed, #1593) writes no boxes and reads no ticks: workshop-sync's `flow::checkbox`, `flow::has_boxes`, `flow::ticked` and `flow::edit_events`, with `Gh::comment_edits`, its `COMMENT_EDITS_QUERY` and the fake forge's `comment_edits`, since the debug output's `edit` events listed only edits of comments with boxes (`edits` leaves its `unread` too); the ticket view's logbook marks as `question` the one comment `tehas question` names by its id (`with_question`), not every comment with a box, and the view is the kind's one owner (the entry route and the assistant's `read_ticket` and `read_entry` never give it); the Obeya rig's waiting comment carries the id tehas's sample names, so the three samples show it, and a test holds each to one `question` entry; docs/contract.md's "Changed in 2.0" gains "The box parser is gone" (`debug.json`, recorded only, and the three samples with a waiting question changed); the tick wording goes from the workshop's comments, docs/architecture.md's checkbox row and the millwright adapter and references, which now say a reply naming the choice's word (its number for a planning question) or `tehas answer`, and quote the vendored `held.clear` text; `millwright::release`'s own `checkbox` stays; `api/surface-1.0.txt` unchanged; the distinctive names in retired.names; public items 4629 to 4626 | #1596 |
| 2026-11-22 | I7 step 15, `industry-host` takes the host's modules (a prep commit, a pure `git mv` commit, then the edits): host/'s bootstrap, check, creds, front, github_setup, init, machine, preflight, prompt, release, settings_phase, skill_repos and upgrade, and ops.rs, moved whole with their tests and fixtures; industry keeps `host::cli` and asks `industry_host::<module>`, with no re-export. The prep passes the version in (`upgrade::run`'s `current`, from `industry::version()`, where `version()` and `tag()` now live) and moves the `elevate` lines from cli.rs to creds.rs. New checks `industry-host-inward` (0) and `industry-host-millwright` (1, `creds::deploy_reader` until I4); industry-host joins the patterns of `core-inward`, `adapters-inward`, `shared-inward` and `industry-loop-inward`. Every check's count unchanged; public items 4629 before and after; `api/surface-1.0.txt` unchanged (1339 names; xtask's CREDS path moved); the moved module paths in retired.names, with `release::version` and `release::tag`, so a crate's own version (0.1.0) cannot come back unseen | #1595 |
| 2026-11-22 | I9, tehas vendored at 107e6007, the tip of tehas's v2 branch (from 12a04bed; 2 commits, tehas#2863, tehas#2864). What the pull changed: energy use leaves core (tehas#2864), so `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and `TEHAS_ENERGY_SOURCE_URL` go from `api/settings-rules.json` and tehas's `api/surface-1.0.txt`, the `energy.json` row and `console/src/energy.rs` go from `host/docs/api.md`'s live files, and `host/fun/business.css` loses the live power strip and the meter; tehas#2863 changed no vendored file. The analytics report, `live/analytics.json`, `factory_stats` and `live/top.json` stay in tehas, without their energy part. Industry: the gateway route `ANY /<pool>/v1/cluster` and its `gateway-status 405` are retired (contract "The cluster route is gone"), `adopt::STOPPED` and create's start list no longer name `tehas-energy.service`, and the config rewrite drops the three energy settings from each factory's `instance.env` (`settings::rewrite_instance_env`, with fixtures). The I9 Energy use row is done. Public items: surface 1339 to 1337 names (`gateway-route ANY /<pool>/v1/cluster`, `gateway-status 405` gone); no `factory-api` item changed. `retired.names`: `/v1/cluster`, `cluster is read-only`, `tehas-energy.service`; public items 4626 to 4627 (`settings::rewrite_instance_env`) | #1597 |
| 2026-11-22 | I8, first part: the factory's MCP reads are named and typed in the mcp crate (mcp/src/reads.rs, beside `Client`): `status`, `sessions`, `session_lines`, `session`, `log`, `events`, `decisions`, with `SessionsAsk` and `FactoryTool` (each tool's name once, and `DASHBOARD`); `McpError::Unreadable` for an answer that does not read. factory-api keeps the shapes: `StatusAnswer`, `SessionAnswer`, `SessionDetail` with `SessionStep`, `SessionRole`, `SessionLog`, `LogChunk`, and `Session`'s `failure_kind`, `failure_cause`, `park_reason` and `outcome()`, all added, nothing of factory-api removed (`api/surface-1.0.txt` 1337 to 1383 names on the merged base; tehas-e2e uses none of them); the free `mcp::status_repo` and `mcp::overview`, which `StatusAnswer` covers, go at the contract step, and until the free readers fold in `StatusAnswer` still wraps the untyped answer, an object since `Client::status` refuses anything else, as gate-client's `Answer` does. Callers moved: industry-mcp's verbs (`verbs::status_lines` takes `StatusLines`), engineer (`Mcp` and `Reads` over the named reads, `CycleApi::session` returns `SessionDetail`, record.rs and `findings::Stopped` read typed sessions) and concierge (the gate's `ALLOWED` is `FactoryTool::DASHBOARD`, its status reads are `StatusAnswer::repo` and `overview`); their tests script the fake by `FactoryTool`, engineer's program test counts the calls of each tool, and the names and arguments are pinned only in mcp's tests/it/reads.rs. concierge's `gate::ALLOWED` and engineer's `record::has_log` went, both in retired.names. `mcp-tool-names` 38 to 21, with mcp/src/reads.rs its one allowed file (factory-api, allowed before, writes no tool name); `untyped-signatures` 558 to 545; `untyped-fields` 53 to 52; `chat-wire` 53 to 52 (engineer's run role); the others unchanged; public items 4627 to 4645 on the merged base (18fbe619). Left for the second part: workshop, workshop-sync, millwright | #1599 |
| 2026-11-22 | I9, tehas vendored at 219cb823, the tip of tehas's v2 branch (from 107e6007; 9 commits, tehas#2865, tehas#2866, tehas#2870, tehas#2857, tehas#2869, tehas#2868, tehas#2867, tehas#2874, tehas#2875). What the pull changed: a cycle's describe, text files, zips and comment links leave core (tehas#2875), so `TEHAS_WORK_DESCRIBE`, `TEHAS_WORK_FILES`, `TEHAS_WORK_ZIPS` and `TEHAS_WORK_COMMENTS` go from `api/settings-rules.json` and tehas's `api/surface-1.0.txt`; the review loop leaves core (tehas#2857), so `TEHAS_REVIEW` and `TEHAS_REVIEW_REPO` go from both and `flags.review` from `api/api.schema.json`, the three api samples and `host/docs/api.md`; analytics schema 5 drops `samples.watts` (tehas#2869: `api/analytics-copy.*.json` say schema 5); store schema 27 with `retry-tick` now `reply` (tehas#2867: `api/state-check.sample.json`, and `host/docs/api.md`'s `runs.how`); the disk samples name `/nonexistent/docker` for the docker root (tehas#2874). tehas#2865, tehas#2866, tehas#2868 and tehas#2870 changed no vendored file. Industry read none of the schema numbers, `flags.review`, `samples.watts` or the docker root, so no test or fixture changed for the pull. Industry: settings' `Decides::gives_files` goes with its tests (no reader since #1585), and the config rewrite drops the four attachment settings and the two review settings from each factory's `instance.env` (`settings::rewrite_instance_env`, fixture `instance-env-work-files`); `TEHAS_WORK_IMAGES` stays. The contract gains "Text files, zips, comment links and the review loop leave tehas core"; the deploy README, the tehas adapter README and the industry spec's review row follow. The I9 rows for a cycle's attachments and the review loop are done. Public items: `api/surface-1.0.txt` unchanged, since `Decides::gives_files` was not on it; no `factory-api` item changed; public items unchanged by this change (4645 on the base after #1599). `retired.names`: `gives_files` | #1601 |
| 2026-11-22 | I12, pull request 5 (the annex's order): the per-role app refusals go: `RETIRED_SECRETS` and `retired_secret`, `retired_setting` and the `[workshop]` and `[concierge]` `app_id`, `installation` and `login`, `[millwright] login` and `[front] client_id` fields (each now an unknown field, still 78; 1.0's load refused every one, so no rewrite), `MILLWRIGHT_TOKEN` (the `GH_TOKEN` refusal stays), `OBSOLETE_INSTANCE` with its load check and `with_app_id`'s filter term (1.0's load refused the three in every instance.env), and the `TEHAS_FIXER_*` refusal; nine NOT_PUBLIC entries go; a 1.0.x host may still hold one of the six per-role secrets or `INDUSTRY_MILLWRIGHT_TOKEN` (1.0 refused them at upgrade only in the shared layer, and `industry secrets set` took one), so `settings::unused_secrets` lists all seven and `industry upgrade` unsets them from every layer, and `settings::is_unused_secret` keeps `[mcp] key_env` (through `other_key_of`) and a pool's `token_env` from naming any name the upgrade unsets (78), so no live key is lost; docs/contract.md's Settings rule says what 2.0 does, and "Changed in 2.0" gains "The per-role apps' refusals are gone"; 1.0 refused `TEHAS_FIXER_*` only in a factory millwright decides for, so the rewrite of a factory's instance.env (`settings::rewrite_instance_env`, #1597) drops such a line too, with a cleaned fixture; deploy/README.md's "Names that are no longer used" keeps `GH_TOKEN`, the two warnings, `TEHAS_CYCLE_LOGIN` and the millwright layers; `api/surface-1.0.txt` unchanged; the code names and the two refusal sentences in retired.names, not the secret names, which the unset and the wizard's scrub still name; every checked count unchanged; public items 4645 to 4644 on the merged base (5c691481) | #1598 |
| 2026-11-22 | I8, second part: the workshop's `console::Consoles` and debug output, and workshop-sync's github.rs, watch.rs, assistant.rs and flow.rs, ask mcp's named reads in factory-api's types (`Sessions`, `SessionLines`, `SessionDetail`, `LogChunk`, `StatusAnswer`); industry-mcp's `decisions` and `park-evidence` verbs (`Client::decisions_text`, `park_text`, `FactoryTool::Park`), which millwright asks in place of `call`; `StatusAnswer` reads each typed view once and keeps as given only what a reader passes on, adding `time` and `issue_lines`, with `Session::logs` (factory-api, additions only; tehas-e2e uses none of them); gate-client names industry's own reads (`industry_status`, `industry_usage`, `factory_history` into `GateHistory`) and its `Answer`, `ask` and `ask_ok` are private, the workshop's `GateAnswer`, `GATE_HISTORY_API` and `achievements::gate_history` gone into it; workshop-sync's pass-throughs `status_once`, `usage_once` and `history_once` and its second line reader `Lines::read` went, the passes calling gate-client and `Lines::of` (retired.names, #1602); millwright passes its `decisions` argument on, industry-mcp owning the limit. Callers' tests script the fake by `FactoryTool`. `mcp-tool-names` 21 to 2 (the server's); `untyped-signatures` 545 to 528; `untyped-fields` 52 to 51; `untyped-defaults` 138 to 136; the others unchanged; public items 4645 to 4643; `api/surface-1.0.txt` 1383 to 1386 names. I8 is not done: `untyped-signatures` and `untyped-fields` are not at 0 or written floors | #1602 |
| 2026-11-22 | I12, pull request 6 (the annex's order): the upgrade floor: `industry upgrade`'s `OLDEST` is v1.0.0 (was v0.37.0), so a host neither moves to nor rolls back to a release before 1.0.0; `OLD_WORKSHOP_COPY` and "industry-chat" leave `not_a_hosts`, since no release from 1.0.0 carries either (v1.0.0's pack-release_test.sh checks it), with the pack-release comment and test lines and the millwright skill's `industry-foreman` test (now "queue without industry-workshop exits 78"); docs/upgrade-2.0.md replaces docs/upgrade-1.0.md, the operator's guide from 1.0.x with the deploy order (config-check, merge in the settings repository, then upgrade) and every name the rewrite removes; deploy/README.md's "Moving an existing industry", the v0.19.2 rule, the old container name and the 30-second status note go, and "Upgrading industry" says an upgrade starts from 1.0.x; the README points at upgrade-2.0, and the guide says that rewrite.rs owns the list and config-check shows each change on the operator's own tree; `TEHAS_WIKI` joins `PLUGIN_SETTINGS` (the product wiki left core at #1593, and tehas 2.0 ignores the line), with its fixture line; docs/contract.md's state row says 1.0.x, and "Changed in 2.0" gains "The upgrade floor is 1.0.x"; `api/surface-1.0.txt` unchanged; `OLD_WORKSHOP_COPY` and `industry-foreman` in retired.names; every checked count unchanged; public items 4644 before and after on the merged base (fbbf13e4) | #1600 |
| 2026-11-22 | I9, tehas vendored at 6625b5f2, the tip of tehas's v2 branch (from 219cb823; 9 commits, tehas#2873, tehas#2879, tehas#2883, tehas#2884, tehas#2877, tehas#2882, tehas#2878, tehas#2876 and a port of main). What the pull changed, all from T14 (tehas#2877, the Protolab parked): `TEHAS_PROTOLAB_URL`, `TEHAS_PROTOLAB_ZIP_URL`, `TEHAS_PROTOLAB_ZIP_HOSTS` and `TEHAS_PROTOTYPE_FILE` go from `api/settings-rules.json` (`TEHAS_PROTOLAB_URL` and `status.prototypes` from tehas's `api/surface-1.0.txt` too); `flags.protolab-zip-url` and `flags.prototype-file` from `api/api.schema.json`, the three api samples and `host/docs/api.md`; `prototype` and `prototype file` from `api/commands.txt`; `prototypes` from `api/status.schema.json`, `api/status.busy.json` and `host/docs/api.md`, with the `protolab.json` live file and the export's Protolab pages; `host/fun/business.css` renames `.s-proto` to `.s-idea` and `theme-beesknees26.css` drops `--prototype-ground`. `host/labels.tsv` keeps `tehas:prototype`, so `label::DROPPED_UPSTREAM` still holds it and no name goes to `retired.names`. The events spec (tehas#2878) and the other commits changed no vendored file. Industry read none of it (the Protolab left in #1577; the two tests with `prototypes` use it as a sample extra key), so no test or fixture changed for the pull. Industry: the config rewrite drops the Protolab's four settings, on tehas 2.0's `IGNORED`, from each factory's `instance.env` (`settings::rewrite_instance_env`, fixture `instance-env-protolab`), after `TEHAS_WIKI` (#1600); `docs/upgrade-2.0.md` lists them; the contract's "The Protolab is gone" says so, and it, the I9 Protolab note, `DROPPED_UPSTREAM`'s comment and `retired.names`' comment say T14 kept the label. Public items: `api/surface-1.0.txt` unchanged by this change; no `factory-api` item changed; public items unchanged by this change (4642 on the base after #1602) | this |
| 2026-11-23 | I12, the annex's waiting item 3, decided: the owner dropped industry's own MCP server, keeping the industry-mcp command, `mcp::Client` with its named reads (#1599, #1602) and `mcp::records`. `mcp::server` goes with its tests (server.rs, output.rs, settings_mcp.rs, industry's mcp_records.rs) and `api/mcp/`, and so does what only it used: `[mcp]` (`McpOptions`, `McpFile`, `Settings::mcp` and the `mcp` feature word, so `api/status.schema.json`'s description drops it), `mcp_caller_key_env`, `other_key_of` with its tests (caller_key.rs; its `is_unused_secret` cases move to rewrite.rs, and `is_unused_secret` stays for a pool's `token_env`), `is_mcp_key_env`, `MCP_KEY_MIN`, `industry_loop::status::schedule` with `Schedule` and `SchedulePool`, and mcp's `sha2` and `site` dependencies; three NOT_PUBLIC entries go. 1.0 accepted `[mcp]`, so `rewrite_industry` drops the table and says so, naming a `key_env` other than the caller key for the operator to unset, with two cleaned fixtures; an operator set `INDUSTRY_GATEWAY_KEY_MCP_CALLER` by hand, so `unused_secrets` unsets it from every layer, and a factory named `mcp-caller`, whose gateway key it would be, is refused (`reserved_factory_name` asks `is_unused_secret`). The gateway and the concierge held no caller-key handling of their own. docs/contract.md's "Changed in 2.0" gains "Industry's own MCP server is gone"; docs/mcp.md now describes the client; upgrade-2.0, architecture.md, the install and messages specs and the README follow. `api/surface-1.0.txt` unchanged (1386 names: the server's names were building); no factory-api item changes, so the end-to-end tests are not affected; the code names in retired.names, not `[mcp]` or the secret's name, which the rewrite and the unset still name. `mcp-tool-names` 2 to 0; `untyped-signatures` 528 to 513; `untyped-defaults` 136 to 134; `tests-reach` 263 to 262; the others unchanged; public items 4642 to 4606 on the merged base (cae9da00) | #1605 |
| 2026-11-23 | I11, first pull request: industry's events dispatcher in `wire::events` (`Name`, `Event`, `Payload`, `Envelope`, `Builder` with `on` and `on_any`, `Dispatcher`, `Heard`, `Fault`, `Raised`), copied from tehas's events spec (0a44d46f, tehas#2878), and the events raised from the loop's polls: `cycle.started`, `cycle.parked`, `cycle.ended` and `factory.limit-changed` (`wire::events::witness`, `tick::raise_events`, called after the refresh asks are sent); the log listener in `run_loop`. factory-api adds `Cycle::cursor`, `failure_cause`, `repeat` and `how` with `How` (1.x's words read as 2.0's), `KnownLimitState` (the known states once, asked by `control::limit_known` and the witness), `cursor_seq`, and the typed `Factory::history_read` with `factory::HistoryFailure`. Public items 4,606 to 4,682 (base after #1605); `api/surface-1.0.txt` 1,386 to 1,412 names. Every check holds: `event-names` new at 0; `core-effects` reads the events module (0); `tests-reach` 262 to 273, counting wire now that it has integration tests; `factory-api-types` names `KnownLimitState` (0). Spec `docs/specs/2026-11-23-industry-events.md`, with what waits for tehas's T11 build | #1604 |
| 2026-11-23 | `cargo xtask config-check --render <out>` (asked for by the trio's program manager for the final end-to-end config check): for each instance that loads, each factory's pushed form goes into `<out>/<factory>/`, so tehas's own config check can run on each; a `rendered <instance>/<factory>: <path>` line names each. One owner, in settings' view of the pushed form, `settings::view::push` (step 16's pattern, so settings' root gains nothing): `instance_env` with `Pushed` (the `[models]` lines, then the acting app, the millwright's app when the factory has an app of its own, the size's `MAX_CYCLES` last) replaces provision's `with_app_id` and `instance_env`; `files` replaces provision's `instance_files`, `regular_in` and `INSTANCE_NAMES` (the push's last gate asks `settings::instance_files`); `models` replaces create's `models_for` and `gateway_models` (now private), with `relay_models` public for the workshop's relay; `acting_app_id` is `FactoryApp::of`'s choice of ID and the render's, which passes no secrets. Create, upgrade (`upgrade_files`) and the render call them; xtask still depends on settings alone. The upgrade's push now puts the `[models]` block before the app lines, as create's did; no variable changed. The pure-text tests moved to settings' tests; provision's tests that drive create and upgrade assert the whole pushed `instance.env`, the upgrade's with `[models]`. The render reads no secret: a stand-in login for industry's app, and a refusal of a pushed copy `settings::secrets_in_env` flags. Each instance is written through a staging directory in `<out>` and moved into place once all its factories are written. xtask's surface is `config_check(settings, scratch, render)` and `Checked`, whose `refused` the command exits 78 for (a `--render` inside the checkout, or not empty; a `--render` with no value is 78 too). The annex's "The config check", docs/upgrade-2.0.md and docs/architecture.md say so. Every checked count unchanged; public items +2 across the workspace (settings +8, all in view/push.rs: `pub mod push`, `Pushed`, `instance_env`, `files`, `acting_app_id`, `models`, `relay_models` and `MAX_CYCLES` from provision; provision 329 to 323); settings' root items unchanged at 212; `settings-items` 280 to 288, its why says each; `api/surface-1.0.txt` unchanged; `with_app_id`, `models_for` and the five old `create::` paths in retired.names | #1607 |
| 2026-11-23 | I7 step 16, first pull request: settings views for the engineer and industry-fleet (`settings::view::engineer::Engineer`, `settings::view::fleet::Fleet`, each built with `of(&Settings)`); the `[engineer]` and `[fleet]` types moved into the views' modules and `ENGINEER` became private. Settings' root public items (lib.rs, as `public-items` counts them) 215 to 212 (220 before #1605, merged in), held by the new `settings-root-items` (212); the whole crate's 270 to 280, held by the new `settings-items` (280); `Settings::engineer_on` is the one answer to whether industry runs the engineer, which mcp and the feature list ask, and `view::engineer::NO_ENGINEER` the one message; `tests-reach` 273 to 276 for the three view modules. The consumer map is in step 16 | #1606 |
| 2026-11-23 | I9, tehas vendored at 2c892c20, the tip of tehas's v2 branch (from 6625b5f2; 8 commits, tehas#2889, tehas#2891, tehas#2885, tehas#2890, tehas#2893, tehas#2896, tehas#2895, tehas#2886). tehas#2899 (the prototype label and kind) is not in it, so `tehas:prototype` stays in `label::DROPPED_UPSTREAM`. What the pull changed: from tehas#2886 (outsource, the model proxy and the contractor leave core), the ten `TEHAS_OUTSOURCE*` settings go from `api/settings-rules.json`; `flags.outsource` from `api/api.schema.json`, the three api samples and `host/docs/api.md`; the six `outsource` lines from `api/commands.txt`; `contractors` from `api/status.schema.json` and `host/docs/api.md`, and `api/status.outsourced.json` is deleted; `api/status.lab.json` names `plugins` where it named `outsource`; the analytics copy samples go to schema 6 (no `runs.contractor_id`); `api/state-check.sample.json` goes to step 29 and drops the five outsource tables (step 28, the millwright's old name, from tehas#2889, which also edits one `host/docs/api.md` line). T9 (tehas#2895) says `2.x` for `1.x` in the headers of `api/api.schema.json`, `api/commands.txt` and `api/features.txt`. The other commits (tests, docs, tooling; tehas#2896 says `TEHAS_CODE_HOST` and `TEHAS_TICKETS` come in 2.0, which industry pushes neither of) changed no vendored file. Industry read none of it: no test or fixture read `status.outsourced.json`, `contractors` or the outsource commands, the lab sample stayed so `the_vendored_lab_status_reads` stands, the factory MCP's `factory_contractors` had no caller, and the analytics copy and the archive's "analytics off" handling pin no schema. Industry: the config rewrite drops the ten settings, on tehas 2.0's `IGNORED`, from each factory's `instance.env` (`settings::rewrite_instance_env`, fixture `instance-env-outsource`); `docs/upgrade-2.0.md` lists them; the contract drops the contractors view (#1387) from "What is building" and gains "Outsource leaves tehas core". Public items: `api/surface-1.0.txt` unchanged; no `factory-api` item changed, so the end-to-end tests are not affected; public items 4692 before and after on the merged base (d61a2226) | this |
| 2026-11-23 | I11, second pull request: the `/obeya` stream carries the envelopes industry raises (tehas-obeya#102, Obeya's O8), step 1: `cycle.started`, `cycle.parked`, `cycle.ended`, `factory.limit-changed` (`question.asked` once raised). Each as `id: <source> <name> <key>`, `event: <name>`, the envelope as `data`, `source` the factory, only on that factory's stream, no replay. The loop's status listener `industry_loop::status::Recent` (right after the log) keeps the newest `wire::status::EVENTS_KEPT` (64) in the snapshot; `industry status --json` gains `events` (`api/status.schema.json`, `$defs/event`, both samples); the workshop's `set_status` relays what the last read did not hold (`View::news`, by `Envelope::id`) as `board::Change::Event`, and `obeya_events` writes it. Sample `events.envelopes.sse`; a test holds each envelope to tehas's spec's shape (2c892c20) with the T11 gaps listed, to switch to tehas's `api/event-page.schema.json` once vendored. Public items 4,692 to 4,700 (base after #1606); `api/surface-1.0.txt` unchanged (1,412 names). `untyped-signatures` 513 to 512 (the SSE framing takes no `Value`); every other check's count unchanged; `event-names` holds at 0. Decided in tehas-obeya#102: tehas's page schema stays strict, with no compatibility for the older key; Obeya raises only envelopes that validate against it, and until the pull request that brings T11's fields (the cycle id, `how` and `by`, `end`, the limit's `set`) none of industry's do. Review: `events` reads one envelope at a time (one that does not read, or an unknown event, is dropped, never the view, and never written), the SSE framing is web.rs's `event()` alone, a test holds the schema's event names to `Name::ALL`, and `EVENTS_KEPT` and `Recent::LISTENER` leave industry-loop's surface. Merged the base after #1606. Contract: "Industry raises events from its polls" and "Obeya's answers"; spec: "The `/obeya` stream"; docs/architecture.md, wire's line and "Made public in this work" | #1608 |
| 2026-11-23 | I9, tehas vendored at bf6a70d3, the tip of tehas's v2 branch (from 2c892c20; 2 commits, tehas#2897 and tehas#2881). tehas#2899 (the prototype label and kind) is not in it, so `tehas:prototype` stays in `label::DROPPED_UPSTREAM`. What the pull changed: from tehas#2881 (All hands dropped), `tehas:all-hands` goes from `host/labels.tsv`; `allHands` from `api/status.schema.json`, `api/status.busy.json` and `host/docs/api.md`; the feature word `all-hands` from `api/features.txt`, the three api samples and `host/docs/api.md`; tehas's `api/surface-1.0.txt` drops `label tehas:all-hands` and `field status.allHands`. tehas#2897 adds `api/settings-1.4.0.txt`, every setting name v1.4.0 accepted, which tehas's load test holds against today's table and `IGNORED`; no setting newly joins `IGNORED`, so the config rewrite does not change. Industry, the All hands part of Order step 2: `tehas:all-hands` leaves `label::DROPPED_UPSTREAM` (now `[&str; 1]`); `allHands` leaves factory-api's `status.json` and `api-md-status.json`, and `all-hands` the features of its `api.json`; the tests `the_all_hands_field_of_tehas_1_is_ignored` and industry-loop's `a_fresh_status_without_all_hands_is_up` go (`unknown_fields_are_ignored` still holds that a 1.x status with the field parses); `tehas:all-hands` and `allHands` join `retired.names`; the contract's "All hands is gone" says tehas followed. Public items: `api/surface-1.0.txt` unchanged; no `factory-api` item changed, so the end-to-end tests are not affected; public items 4692 before and after on the base (95052f49) | this |
| 2026-11-23 | I7 step 16, second pull request: settings' items no other crate names (src or tests, by path, import or method call, and xtask's surface generator) made `pub(crate)` or private, 45 at the root (`atomic` among them) and 8 in the modules; `settings::WORKSHOP` and `WORKSHOP_SECRET_PREFIX`, unused, gone (retired.names). The tests that pinned them moved to unit tests beside them or test through the public function. Public items: lib.rs 212 to 165 (`settings-root-items`), the crate 280 to 225 (`settings-items`); `tests-reach` 276 to 275. No change to behaviour, files or the surface | #1611 |
| 2026-11-23 | I7 step 16, third pull request: `[obeya]` gets its settings view, for its two consumers, Obeya's container and the workshop (main.rs's `ObeyaAccess`), `settings::view::obeya::Obeya` (`of(&Settings)`, none without `[obeya]`): `[obeya]` whole, the factories it is on for, the workshop's URL and port, the gateway's URL, the image, `bridge()` and `app_id(secrets)`. `Obeya`, `ObeyaLimits`, `ObeyaMemory` and `ObeyaRelease` moved into it as `Section`, `Limits`, `Memory` and `Release`, and `OBEYA_NAME` as `NAME`; service-containers' obeya.rs and names.rs and the workshop's main.rs read only the view (`obeya::on` went). `Settings::obeya_on` is the one answer to whether industry runs Obeya, which industry-host, the workshop container's secrets, `bridge::obeya_door` and the feature list ask. The wizard, workshop and gateway names wait for service-containers' names view. Public items: lib.rs 166 to 162 (`settings-root-items`), the crate 234 to 242 (`settings-items`: the view adds 12, lib.rs nets 4 fewer); `tests-reach` 276 to 277 for `view::obeya`. No change to behaviour, files or the surface; `settings::Obeya`, `ObeyaLimits`, `ObeyaMemory`, `ObeyaRelease`, `OBEYA_NAME` and `obeya::on(` in retired.names | #1620 |
| 2026-11-23 | I7 step 16, fourth pull request: provision's views of the sections it reads whole. `[disk]` is `settings::view::disk` (`Section`, `Line`, from `Disk` and `DiskLine`), read by provision's disk guard; `[archive]` and `[warehouse]` are `settings::view::archive` (`Section`, `Warehouse` and `WAREHOUSE_ARCHIVE_KEY`), read by provision's archive and analytics jobs and industry's archive command. The surface generator reads the warehouse's secret name from the archive view. Public items: lib.rs 161 to 156 (`settings-root-items`), the crate 241 to 243 (`settings-items`: the two modules); `tests-reach` 276 to 278. No change to behaviour, files or the surface; the five old root paths in retired.names. Provision's instance items (`Instance`, `Size`, `RoleModels`, `MODELS`, `MCP_SETTINGS`, `CYCLE_TOKEN`, `model_key_env`, `is_industry_env`, `with_lines`, `instance_files`) go to `view::push` next | #1640 |
| 2026-11-23 | I4, first pull request: tehas vendored at 1a97b7c8a (T11.6, with T11.1, T11.3, T11.5, T11.7, #2892, #2904, #2924), the commit tehas named for the pin, and tehas-ports with it as a path crate (workspace dependency, out of the members; `docs/specs/2026-11-23-taking-tehas-ports.md`). Readers on tehas 2.0's fields: a question's `askedAt`, its store `id` and the `comment` that asked it, which the logbook marks; history's `cycle`, `end`, `change`, `recorded`, `signalled` and `by`, and status's `cycle`, `how` and `by` on a running cycle, which fill the cycle events so a start keys on its cycle id from status and history alike. wire's `CycleId`, `End`, `Stop` and `How` are tehas-ports' own; factory-api keeps its own reader of `how`, which the witness maps (`how_of`), so `retry-tick` (rewritten to `reply` by tehas's store step 27) is gone with 1.x's `label` and `fixer`. wire's payload structs, its `Key` and its dispatcher give way to `tehas_ports::events` in I4's events pull request, the next, with the envelopes checked against tehas's event schemas; the witness and the raise points stay industry's. How's 1.x aliases went; `business.css` is `pages.css` (`PAGES_CSS`, `site::theme::pages`); `TEHAS_SPEC_PIPE` joins the settings `industry upgrade` drops. factory-api gains 9 public fields and `Question::comment` (additive); no Obeya sample changed. The consumer moves onto the ports (engineer, millwright, the workshop, industry) and the envelopes checked against tehas's event schemas come next | #1643 |
| 2026-11-23 | I4, events pull request: tehas vendored at 2a942d131 (past T11.8: #2937's raisers, #2939's grant `hook:after:change.offered`, which the plugins spec now names). `wire::events` re-exports `tehas_ports::events`: names, payloads, keys, the envelope and `rfc3339` have one owner, and wire's `payloads.rs` and its own `rfc3339` went. wire keeps the witness, the raise points and a small dispatcher that raises an envelope with its `source`, with `line` and `id`; it goes when tehas-ports' `Dispatcher::raise_envelope` lands (asked of tehas). A cycle is keyed on its cycle id alone: a line or running cycle with no id, `how` or end word raises nothing (tehas 2.0 prints them all). wire's tests hold what industry raises from the history sample to tehas's `event-*.schema.json` (required fields, closed objects) and read tehas's own samples back unchanged. The status view's sample carries 2.0-shaped envelopes, and its schema names all nine event names. `tests-reach` 278 to 277. From its per-rule review, taken here: the contract names the key change and the new fields (tehas-obeya#135 copies the sample); `event-names` allows nothing in wire; the log line says what a line lacks; witness tests for no `how`, no or an unknown end word, and a parked line whose end is no stop. Listed, each with the pull request that takes it: (S1) wire's own Builder and Dispatcher, counted by `wire-dispatcher` at 2 with their drift from the ports' noted, go with tehas#2945's `raise_envelope`; (S2) factory-api's own `How` and limit states, mapped by hand in the witness (`how_of`, `limit_state`), so a start word tehas adds reads as `unknown` until factory-api reads tehas-ports' words, at I4's factory-api step; (S3) the schema checks in wire's and the workshop's tests are structural (required fields, closed `data` objects), not a full validation of types, patterns, `oneOf` or the envelope against `event-page.schema.json`; a validator as a dev-dependency comes with the S1 pull request | #1646 |
| 2026-11-23 | I4, raise_envelope pull request: tehas vendored at 6483baf8a (tehas#2945). industry raises through tehas-ports' `Dispatcher::raise_envelope`, which carries the envelope's `source` to every listener and refuses an unknown event; wire's own Builder and Dispatcher went (`wire-dispatcher` 2 to 0), and wire keeps `line` (tehas's spec's log line: `event ` and the envelope as compact JSON), `id` and `envelope`. The ports' rules hold: `LOG` is the log's priority, `Builder::log` takes a listener id, and industry's guard against a raise inside a raise went with its dispatcher. The review's S1 of #1646 is closed | #1648 |
| 2026-11-23 | I7 step 17, first pull request: `tests-reach` 277 to 265, its fork value, so its temporary rise clears (docs/architecture.md, "Temporary rises"). The 12 public modules that no integration test and no other crate names went crate-private: millwright's ten `mem` submodules (`pub(crate)`, called by its sweep and its own modules; the binary reaches `mem::Settings` and `mem::run` alone), model-client's `prompt` and xtask's `surface::settings`. No public name the surface lists changed. The rest of step 17 (D4's 5 per crate) goes with I4's crate moves, where each crate's surface is rebuilt on the ports | #1652 |
| 2026-11-23 | I7 step 17, fleet: its tests reach 5 public modules, D4's aim (16 before). `approval`, `github`, `report`, `rollout` and `unlock` stay public; the other 11 are private modules, no file moved and no item renamed, named through the one that owns their knowledge: `plan`, `keys`, `ticket` and `hex` through `approval`, `lock`, `unit` and `control` through `rollout`, `releases`, `push` and `pull_request` through `github`, and `run`'s `Runner`, `Output` and `System` at the root. `control` is closest to `unlock`, but both have a `status`, and a rename is not this step's. Five items nothing outside named are the crate's own now (`unhex`, `FORMAT`, `host_command`, `commit_message`, `PROGRAM`). `tests-reach` 277 to 266. |
| 2026-11-23 | I12, the annex's item 13: `[concierge.limits] filed_per_day` and the concierge's filing remnants go. The concierge files no issues (the wizard took filing over), so 1.0 read the key only to refuse a 0. Gone: the setting (`Limits` and its file struct, the zero checks in settings and the concierge's config), `limits::may_file` and `ADDRESS_FILED`, `Count`'s `address_filed` and `factory_filed`, the store's `add_draft`, `draft`, `mark_filed` and `note_filed`, `Conversation::filed`, `draft::head` and `draft::filed_body`, and `Live::recheck` with its `closed` notice and the keeper's `closed_outside_a_round` arm. The store keeps its columns, and a 1.0.x draft line still shows as a card, until the draft-card pull request (annex 14); its tests write such a row as 1.0 did. 1.0 accepted the key, so `rewrite_industry` drops it and says so, with two cleaned fixtures (a table and an inline one) and a test that the tree fails 2.0's load before the rewrite and loads after it. docs/contract.md's "Changed in 2.0" gains "The concierge's filing limit is gone"; upgrade-2.0 lists the key. `api/surface-1.0.txt` 1,412 to 1,411 names. Public items 4,656 to 4,648 (base 47546bb8): the concierge's pub fns and consts that went; `recheck` and `closed_outside_a_round` are `pub async fn`, which the count does not match. No check fell, so architecture.toml is unchanged: `settings-root-items` and `settings-items` count items, and only a field and a private struct's field went from settings | #1619 |
| 2026-11-23 | I12, the annex's item 15: `[workshop] retract_links` goes, and the workshop always retracts a "blocked by" link its app wrote that no blocked marker names any more. What is retracted is the same: only the App's own links, none of an issue whose markers do not all read. Gone: `Settings::retract_links`, `Factory::retract_links` and its file field, `queue::fields::Options::retract` (`retract` takes no options), `workshop_sync::fields::Rules` (`plan` and `keep` take the App's login), the watch's and the workshop's `retract_links`, and the deploy README's way to hold it off. 1.0 read the key, so the upgrade's rewrite now reads each factory's factory.toml (`rewrite_factory`, as #1581 first drafted it): a bool goes and is said, and a `false` names the factory, whose behaviour changes; a value that is not a bool is left for the loader. Fixtures `factory-retract-links-{true,false,inline,other}` and `factory-as-is`, and a tree test that the key fails 2.0's load and loads once rewritten. docs/contract.md's "Changed in 2.0" gains "The retraction of \"blocked by\" links cannot be held off" and its "Blocked by links" loses the key; upgrade-2.0 lists it. `api/surface-1.0.txt` 1,412 to 1,411 names. Public items 4,656 to 4,654 (base 47546bb8, merged in; `fields::Rules` went in review): `settings-root-items` 162 to 161 and `settings-items` 242 to 241, each with its why | #1622 |
| 2026-11-23 | I9, tehas vendored at 40ee4124, the tip of tehas's v2 branch (from bf6a70d3; 6 commits, tehas#2901, tehas#2899, tehas#2906, tehas#2905, tehas#2894 and tehas#2907). What the pull changed: from tehas#2894 (the grant dropped), `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and `TEHAS_MILLWRIGHT_MAX_RETRIES` go from `api/settings-rules.json` and tehas's `api/surface-1.0.txt`; the feature word `millwright-grant` from `api/features.txt`, the three api samples and `host/docs/api.md`, and its old name `fixer-grant` from `api/renames-1.0.tsv`; `host/docs/api.md` no longer names the grant in the finish ask's rules, `demand.waiting` or the `millwright` hold reason. From tehas#2899, `tehas:prototype` goes from `host/labels.tsv` and tehas's surface, and the `TEHAS_ISSUE_TYPES` reason names only `improvement`. tehas#2907 gives each row of `host/labels.tsv` a fourth column, its port word (`Act::Approve`, `State::Running` and so on), data for I4; the labels test reads only the first column, so nothing reads it yet. The other commits changed no vendored file. Industry: the feed went (`workshop_sessions::feed`, `MW_FEED` in the chat's pi environment and its pass prompt, `queue::line::Feed`, the line record's `feed` in `api/status.schema.json` and both samples, the `Feed` row of `industry status --line` and the landing page, `feed on/off` in the line summary; `Spec::instance_env` and `Reach::instance_env`, which only the feed read); `MW_GRANT` went from `industry workshop create`, the pi environment and the skill's `mw-env.sh`; `mw-mem`'s lesson settings keep `MW_REACH`, and a lesson under a setting that is gone is stale as `now gone`; `max_starts` became millwright's `facts::MAX_STARTS` (2), with settings' `Decides::max_starts` and its test gone; the config rewrite drops the three grant settings (fixture `instance-env-grant`; `instance-env-fixer` keeps `TEHAS_MILLWRIGHT_MAX_PLAN_ANSWERS` in their place), and `docs/upgrade-2.0.md` lists them; `TEHAS_MILLWRIGHT_APP` stays (the grant row corrected); the skills lost grant mode (`references/grant.md` deleted; `feed.md` gains "Who starts work", the factory-neutral rule only, and the tehas specifics live once, in the adapter's README "Who starts a cycle"; and the grant, the feed and the label start went from SKILL.md, causes, writing-issues, approvals, holds, learning, setup, unstick, epics, stuck-factory, tools, `scripts/queue`, millwright-shape and millwright-brainstorm); the deploy README lost the feed and `MW_GRANT`; `millwright-grant` and `fixer-grant` left factory-api's fixtures; `label::DROPPED_UPSTREAM` and `a_label_dropped_upstream_is_still_in_the_vendored_list` went. `retired.names` (cited #1627): `MW_FEED`, `MW_GRANT`, `line::Feed`, `mw_feed`, `workshop_sessions::feed`, `feed::pass_prompt`, `max_starts`, `millwright-grant`, `fixer-grant`, `action=change`, `references/grant.md`, `Grant mode`, `tehas:prototype`, `DROPPED_UPSTREAM`. docs/architecture.md drops the feed from workshop-sessions (4,671 to 4,555 lines) and its effects example. The contract's "Changed in 2.0" gains "The millwright's grant is gone". architecture.toml: `tests-reach` one fewer (`pub mod feed` went): 276 to 275 on 06030a67, and 277 to 276 after merging #1620. Public items: `api/surface-1.0.txt` unchanged; no `factory-api` item changed, so the end-to-end tests are not affected; public items 4648 before, 4640 after (base 06030a67), and 4646 before, 4638 after on the merged base (5bb7f711, after #1620, #1619 and #1622) | this |
| 2026-11-23 | I12, the annex's item 10: factory-api's aliases for tehas before 1.0 go. `History` and `HistoryLines` read the list only as `runs` (`rename`, no alias for `cycles`), `Disk` reads its time only as `time` (no `generatedAt`), and `hoist_progress` takes the step fields only from `progress`: the same fields at the top are dropped, and `progress` gives only its own fields (`RUNNING_PROGRESS`, `CYCLE_PROGRESS`), so a top-level field such as `cap` stays as it is. tehas 1.0 already printed all three forms, and the vendored samples (status.busy.json, history.sample.json, export.sample.json, the disk samples) use only them, so no read of tehas 1.0 or 2.0 can fail on it. The Rust names (`History::cycles`, `HistoryLines::cycles`, `Running`'s step fields) stay, so `api/surface-1.0.txt` is unchanged (1,410 names) and docs/contract.md gains nothing; the end-to-end tests read no history and are not affected. Tests and fixtures that gave tehas's answers in the pre-1.0 shapes give them as tehas does; `the_step_comes_only_from_progress` holds the hoist. No name is distinctive enough for retired.names (`runs`, `generatedAt` and the step fields are still read elsewhere). No check fell, so architecture.toml is unchanged. Public items 4,638 before and after (base ae5bea1b) | #1630 |
| 2026-11-23 | I12, the annex's item 9: the disk guard's thaw goes. The guard stopped freezing in #828 and has thawed on a one-minute timer since, so no 1.0.x finding lists a frozen cycle. Gone: provision's `disk::thaw`, `thaw_call`, `ended`, `freeze_line`, `Hand`, `Freezing` and the finding's `frozen` and `freezes`; the `Earlier` variants of `disk::Via` and `disk::Act` (1.0.x writes neither, so `via` is now required, as 1.0.x always wrote it); wire's `disk::Frozen` with `Hold::frozen` and `Hold::freezes`; `industry status`'s frozen lines and the workshop's Frozen banner and panel lines; factory-api's `FREEZE`, `Freeze` and `thaw_args`, and `OPTIONAL` is 11 words. `industry status --json` drops `disk.frozen` and `disk.freezes` and prints `"api": 2` (decided: empty arrays kept for old readers are a compatibility lever, and version 1 promised only additions; the view's readers, the workshop, workshop-sync, gate-client and the millwright, are in the same release). A 1.0.x disk.json still reads, which a test holds. docs/contract.md's "Changed in 2.0" gains "The disk guard's thaw is gone". The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, none of which reaches the removed items, so they are not affected. `api/surface-1.0.txt` 1,410 to 1,403 names. The distinctive names in retired.names. No check fell, so architecture.toml is unchanged. Public items 4,638 to 4,627 (base ae5bea1b) | #1629 |
| 2026-11-23 | I9: factory-api's plugin-skills wrappers (`PluginSkills`, `Skill`, `ChatHost`, `plugin_skills_args`, `Factory::plugin_skills`) go into `NOT_PUBLIC` as building, matching tehas, which keeps `tehas plugin skills --json` outside its 2.0 frozen surface and reshapes it in 2.1 (work-ab's plugin-headroom audit, work-a7's call); `api/surface-1.0.txt` loses 23 lines (1410 to 1387); contract: "What is building" and "Plugin skills are building"; no code changes | #1631 |
| 2026-11-23 | I9, tehas vendored at 6b5b81a8, the tip of tehas's v2 branch (from 40ee4124; 7 commits, tehas#2902, tehas#2903, tehas#2909, tehas#2888, tehas#2910, tehas#2898 and tehas#2912). What the pull changed: the host panel leaves core (tehas#2898), so `TEHAS_TOP` goes from `api/settings-rules.json` and tehas's `api/surface-1.0.txt`, and the `top.json` row goes from `host/docs/api.md`'s live files. The other six commits changed no vendored file: the tehas-ports crate (tehas#2902, tehas#2909, tehas#2910) is not vendored yet (I4 extends the pull), and tehas#2903 (T11.4) moves four ends inside tehas's analytics but keeps the end words, `pr` among them; `pr` to `offered` is still to come in tehas's store and analytics steps, so industry's readers of `pr` stay and wire's `End::Offered` (the 2.0 word) is unchanged. No T11 field arrived. Industry: create no longer starts `tehas-top.service`, the config rewrite drops `TEHAS_TOP` (fixture `instance-env-top`), and the tests, deploy README and `docs/upgrade-2.0.md` follow; the I9 Host panel row is done. Public items: `api/surface-1.0.txt` unchanged; no `factory-api` item changed, so the end-to-end tests are not affected; public items 4638 before and after (base ae5bea1b). `retired.names`: `tehas-top.service` | this |
| 2026-11-23 | I9: the skills routes `GET /wizard/skills` and `GET /obeya/f/<factory>/skills` stay public (work-a7's call: Obeya 1.0 reads them), under a 2.x rule written in the contract: answers only gain optional fields, names and meanings never change, readers ignore unknown fields. factory-api's `PluginSkills` and `Skill` keep a field tehas adds (`#[serde(flatten)] more`) and pass it on as printed; a test holds it | #1634 |
| 2026-11-23 | I9, Panels (tehas#2900): `industry concierge create` prints no `tehas panel set` line (`concierge::panel_lines` goes); the workshop's bridge answer names a `concierge` menu item, labelled with `[concierge] label`, for each factory the concierge serves, and the dashboard opens it in its dock; `[concierge] label` keeps its meaning (work-a7's call), so no config rewrite; surface gains `bridge-menu-item concierge`; contract "The concierge is in the bridge's menu, not a panel", docs/upgrade-2.0.md says the line is gone | #1635 |
| 2026-11-23 | I12, the annex's item 14: the concierge's draft cards go, with the press to a filing route that was never built. A 1.0.x store may hold draft lines in visitors' chats, and work-8d decided that the step loses none of their text. The store had no version, so `Store::open` keeps one in SQLite's `user_version`, as usage.db does: 0 is a file 1.0.x wrote or a new one, 1 is 2.0's, and any other is refused by name: the version is read through a read-only connection before the file's mode is set, so the refused file and its log keep their bytes (SQLite may leave its `-shm` index beside them). A 0 is moved once, in one immediate transaction that reads the version again inside it, so of two processes that open the file (the server and `stats`) the second finds 1 and does nothing: the tables are made if they are not there, and each line of kind `draft` becomes a `concierge` line whose text is "I drafted this issue:", the draft's title and body, and "It was filed as <url>" when it was filed, with its number and time as they were. So the page shows it as the concierge's bubble and a later turn reads it as the concierge's own words. Gone: `Kind::Draft`, `store::Draft`, `Line::draft` and the join on `drafts`, `draft.rs` (`link`, `LINK_BYTES`), the card's fields in the lines' answer, the page's `draftCard`, `cardOf`, `copyText`, `filedNumber`, `fileDraft`, the clipboard and selection the card alone used, six style rules, and the `ticket-text` dev-dependency. Kept, unused: the `drafts` table, `lines.draft` and the `filed` columns, and `days.drafts` and `days.filed`, which `stats` still reports as kept history; nothing but `industry concierge status` reads that output, and it prints it as it is. Not public: the surface lists only the page and `/health` of the concierge. Tests write a store with 1.0's own tables and rows (tests/it/old_draft.rs): drafts filed and not, among other lines; no draft; a draft line whose row is gone; the move made once; a new file; versions 2, 7 and -1 refused with the file's bytes and mode unchanged, and a version held in the log alone refused with the file and the log unchanged; four openers at once. docs/upgrade-2.0.md says what happens to old cards, and that 1.0.x still opens the store. Public items 4,583 to 4,579 (base e305947b, merged in). `github-web-urls` 21 to 20 (`draft.rs`) and `tests-reach` 246 to 245 (`concierge::draft`, after #1650's 246), each with its why | #1656 |
| 2026-11-23 | A gateway test that failed under load (#1657): `proxy::a_server_that_will_not_connect_is_passed_over_within_the_connect_bound` allowed 250 ms past `CONNECT` on the wall clock, and a machine with more work than cores wakes the test later than that (16 of 200 runs failed under 256 busy loops; none of 400 after). It now holds what load cannot change: the second server answers, once, which a connect not given up cannot end in (the head bound answers 502 and asks no next server), and the wait is never under `CONNECT`. The wall clock stays as a wide check, `LATE` (10 s), kept under the head bound. No production code, no bound and no count changed | #1659 |
| 2026-11-23 | I7 step 16, fifth pull request: provision's instance items go to the pushed form's view, `settings::view::push`: `with_lines` and `model_key_env`; `is_industry_env` goes to `settings::secrets`, which owns the rules of industry's secrets. Their readers outside settings are provision's create and upgrade push; config-check's render reaches `with_lines` and `model_key_env` only through the view's own functions. The target row keeps the `*_key_env` in lib.rs for the generator; `model_key_env` is the exception, since it names tehas's variable, not an industry secret, and no generator reads it. Six stay at the root, each read for another reason: `instance_files` is the layout beside `FACTORY_FILES`, and settings' edit copies a factory's files by it; `CYCLE_TOKEN` is a retired secret the loader warns about and the 2.0 upgrade unsets; `MCP_SETTINGS` is what industry sets in a factory's tehas env, and the loader refuses it in a factory's `instance.env`; `Size` is the type of `Settings::sizes` and of the `[size]` table the surface generator walks in lib.rs, and industry, industry-host, the concierge's container and the workshop read it for a machine's size and lanes; `MODELS` names a file of the settings directory, which the surface generator lists beside `FACTORY_FILES` and the loader reads for every model check; `Instance` is what `instance_in_env` returns, which the workshop reads for a factory's control issue. RoleModels stays too: it is the type of the loaded `models` fields of the industry and each factory, which the loader builds and merges, so a view of it would make the loader depend on a consumer's view. All three moved items stay public: provision names each. Public items: lib.rs 156 to 153 (`settings-root-items`), the crate unchanged at 250 (`settings-items`); `tests-reach` unchanged. No change to behaviour, files or the surface; the three old root paths in retired.names | #1661 |
| 2026-11-23 | I12, the annex's item 11: refresh runs `<home>/tehas/bin/tehas refresh --pr N --json`, the 2.0 command, in place of `tehasbot refresh --pr N`, its 1.x alias; `tehasbot clean` stays. `refresh_pr_args` keeps its name and builds the arguments after `tehas`, with `--json` last (the order `tehas api`'s commands.txt check accepts). `RefreshAsk::from_exit` takes the standard output as well: the exit status decides, the object (crate-private `Refresh`, read against the vendored `refresh.asked`, `refresh.declined` and `refresh.failed` samples) gives a decline's reason, and an object that contradicts the exit is `Broken`; with no object the reason comes from standard error as before; either way it is one line of at most 200 characters (`DECLINE_MAX`, as provision cuts standard error). tehas 1.0's surface lists `refresh --json`, so a 1.0.x factory answers it too. No public name changes; the end-to-end tests use neither item. docs/contract.md, "The refresh ask is `tehas refresh --pr N --json`", records the two changed items. `tehasbot-commands` 3 to 2. The loop's log lines, the docs and the adapter README say `tehas refresh` | #1662 |
| 2026-11-23 | I7 step 16, sixth pull request: service-containers' names get their view, `settings::view::names`. It is named for the crate's `names` module, whose sites it holds, as `view::obeya` is named for its section. The sites Caddy serves besides the factories' wildcards moved there whole from service-containers' names.rs: `Sites` with `of(&Settings, bridge)`, `WorkshopNames`, `ConciergeNames`, `WizardNames` and `ObeyaNames`, built from `[workshop]`, `[concierge]`, `[wizard]`, `[obeya]` (through its view), `[gateway]` and the developers. The parts' constructors and `gateway_site` are private: callers build the sites with `Sites::of` alone, and the tests that called `ConciergeNames::new` and `ObeyaNames::new` go through it. service-containers' `caddyfile_of` and `apply` take the view's `Sites`; the workshop container and industry-host's init build it with `Sites::of`. Four names the map gave service-containers alone stay at the root. `GATEWAY_NAME` and `WIZARD_NAME` (`reserved_factory_name`; `GATEWAY_NAME` also in the refusal of a developer that takes industry's names, and in `endpoints`) and `WORKSHOP_CONTAINER` (the name load refuses for a factory beside `[workshop]`): the loader reads each for its own checks and never imports from a view. `workshop_files`: it restates the layout beside `FACTORY_FILES` and `REQUIRED`, as `instance_files` does (#1661), and a view of Caddy's sites is no home for a factory's files. `[workshop]`, `[concierge]` and `[wizard]` keep their root types: the workshop, concierge, wizard, industry-host and gateway crates read them too. Public items: lib.rs 153 to 152 (`settings-root-items`: `pub mod release_parse`); the crate 250 to 253 (`settings-items`: the view adds 7, service-containers loses 10, and settings' test-only `release_parse` goes, 4 fewer, so the crate stays under its fork value 255 with no temporary rise); `tests-reach` holds at 238 (`view::names` in, `release_parse` out). No change to behaviour, files or the surface; the old paths in retired.names | #1663 |
| 2026-11-23 | I7 step 16, seventh pull request: industry-host is done with no view. None of the ten root items the map gave industry-host alone is free to move. `skill_repos_text` stays: it is half of the installed skills' record (`REPOS`), and the other half, `SKILL_REPOS_FILE`, `InstalledSkillRepo` and the reader `installed_skill_repos`, is read by industry-host, service-containers and workshop-sessions. Moving the writer alone into a view would give the record's line layout two owners, and a view is built from a loaded `Settings`, which the record is not. If the record leaves lib.rs, its whole format moves together into one module that is not a view (such as `settings::skills_record`), which the loader may import from for `is_skill_name`'s `SKILL_REPOS_FILE` check; that is its own pull request. The other nine stay, each read for another reason. `DEPLOY_TOKEN` is a secret's name and `GATEWAY_KEY_PREFIX` the prefix `gateway_key_env` fills: the surface generator reads both in lib.rs (industry-host's creds.rs names `settings::DEPLOY_TOKEN`, which the generator does not follow). `RELEASE_REPO_DEFAULT` is the loader's default release repository, and `is_commit` the loader's check of a `[[skills]]` ref; `is_commit` and `is_skill_name` are also what `installed_skill_repos` checks each line with. `SkillRepo` is the type of the loaded `skills` field. `Rewrite`, `rewrite` and `unused_secrets` are the upgrade's rewrite: `rewritten_copy`, which xtask's config check, industry and provision call, runs `rewrite`, and the loader asks the rule of unused secrets through `is_unused_secret`, so none can move into a view the loader would import. Industry-host's fields are sections other crates read too, and `obeya_on()` stays its one question of `[obeya]`. No change to code, counts, behaviour, files or the surface | #1664 |
| 2026-11-23 | I7 step 16, eighth pull request: the workshop's view, `settings::view::workshop`. It holds what the workshop alone reads of the settings: the endpoint list its landing page shows, `Endpoint` and `endpoints(&Settings)`, moved whole from lib.rs and built from `[workshop] url`, `[gateway]` (its servers and catalog) and the developers. workshop's main.rs builds the list with it, its pages draw it, and workshop-sync's `Board` keeps it for the pages, the same reading; the settings tests of the list read the view. The view reaches `dashboard_origin`, `GATEWAY_NAME` and `Models` at the root, which other crates and the loader read. Three names the map gave the workshop alone stay at the root. `app_id_in` and its message `NO_GITHUB`: they are how every command finds the app's ID, one piece with `app_id` and the private `app_id_of` and `app_id_with`, which the engineer's view and the pushed form's view (`acting_app_id`, which names `NO_GITHUB`) reach; moving `app_id_in` alone would split that knowledge, and lib.rs's `app_id` would import its message from a view. `command_timeout`: the loader runs it on each factory's `millwright.env`, and the loader never imports from a view; it stays beside `command_timeout_value` and the bounds workshop-sessions reads. The workshop's fields are sections other crates read too (`[workshop]`, `[wizard]`, `[gateway]`, the pools, the sizes, `[patrol]`, `[archive]`, the notes and the factories), `[obeya]` is through its view and `obeya_on()` stays `bridge::obeya_door`'s question. Public items: lib.rs 152 to 150 (`settings-root-items`); the crate 253 to 254 (`settings-items`: the view adds 3, the module among them, and lib.rs loses 2; nothing else the workshop alone names was free to offset the module, and the crate stays under its fork value 255); `tests-reach` 238 to 239 for `view::workshop`. No change to behaviour, files or the surface; `settings::Endpoint` and `settings::endpoints` in retired.names | #1665 |
| 2026-11-23 | I7 step 16, ninth pull request: the small consumers are done with no view. workshop-sessions, mcp, concierge, xtask, wizard, workshop-auth, millwright and patrol each name one to four root items no other crate names, mapped again on this base by path and import in every crate's src and tests and in xtask's surface generator, and none is free to move. Five of the eight hold no `Settings`, and mcp, which loads one, names no root item of its own (`is_name` and `load`, which many crates name, and `engineer_on()`), so what they name is rules, constants and loaded types, not a part of a loaded `Settings` a view could hold. workshop-sessions: `COMMAND_TIMEOUT_DEFAULT`, `COMMAND_TIMEOUT_MIN`, `COMMAND_TIMEOUT_MAX` and `command_timeout_value` are the bounds and the check of `MW_COMMAND_TIMEOUT` that the loader's `command_timeout` runs on each factory's `millwright.env` (#1665 kept it at the root); the shell reads the same rule from its environment. concierge: `is_header_name` and `is_label` are the loader's checks of `[concierge] address_header` and `label`, which the concierge runs again on its own config.json. xtask: `Change` is the type `rewritten_copy` returns to xtask's config check, industry and provision, and `is_instance` states the settings layout's marker file, `industry.toml`, which the loader reads by the same name (settings owns the layout, though nothing in settings' own code calls it); both live in the private `rewrite` module, whose root re-export is their one path, and xtask's other alone names are its own (`ARCHIVE_VIEW`, `OBEYA_VIEW`) or read by the loader (`secrets_in_env`, which stays beside the shell scan it shares with `concurrency_in_env`). wizard: `WizardLimits` is the type of the loaded `[wizard] limits` field, which the loader builds and service-containers writes into the wizard's config.json. workshop-auth: `host_origin` is where a factory's host site is, one piece with `dashboard_origin`, `HOST_LABEL` and the loader's host site checks (`host_sites_apart`), and workshop-auth holds the URL alone. millwright: `is_repo_path` is the loader's check of `[[skills]] path` and of a release's files, which millwright's `file_at` asks of a path too. patrol: `Patrol` is the type of the loaded `[patrol]` field, which the loader builds and settings' tests build by hand. `[patrol]` has three readings now. patrol's targets.rs reads its targets for the scan, and `patrolled` leaves out a factory's product without `[patrol] product = true`. patrol's main.rs reads `toolchain` twice, for the fetch and for the scan's options. The workshop clones `targets` whole for the patrol token, which `watch::patrol_scope` mints over every target of the home owner, such a product among them, so its rule differs from the scan's. A view of `[patrol]` would add a module, a type and `of` while `Settings::patrol` and the root `Patrol` stay public, so it would hide nothing, and the crate is at 254 of its fork value 255. The one owner of the targets, which closes that gap, and the toolchain reads behind it come with the step's last pull request, when the fields close; step 16's text says so. No change to code, counts, behaviour, files or the surface | #1666 |
| 2026-11-23 | The patrol targets' owner, found by #1666's review: `[patrol] targets` had two readings. patrol's scan left out a factory's product until its `[patrol] product = true`, while the workshop cloned every listed target for `keep_patrol_token`, so the patrol's read token reached unapproved products. `Settings::patrolled` is now the one answer (none without `[patrol]`; a product is left out until it allows it; in `[patrol] targets`' order), as `engineer_on` and `obeya_on` are for theirs. patrol's `targets::patrolled` and `check` ask it, and the workshop's token takes it, so the token is narrower: behaviour changes only for a product not yet approved. patrol's two `toolchain` reads stay for step 16's last pull request. `settings-root-items` 150 to 151 and `settings-items` 254 to 255, at its fork value, each with its why | #1667 |
| 2026-11-23 | I12, the annex's open question 2: epic #415's deploy code goes, by the owner's decision of 2026-11-22 ("Industry 2.0 drops: GitHub first-run legacy paths, epic #415 deploy code, industry-mcp, workshop terminal chat; keeps fleet."; industry-mcp was later narrowed to the MCP server alone, see the annex's open question 3). Gone: `[[app]]` with `schema_floor` (`settings::App`, `Settings::apps`, `AppFile`, the loader's `apps`), `INDUSTRY_DEPLOY_TOKEN` (`settings::DEPLOY_TOKEN`), `settings::deploy_gate` with tests/it/release_gate.rs, industry-host's `creds::DEPLOY_TOKEN`, `deploy_token` and `deploy_reader` with their tests, and millwright's Gh `own_token`, `tags` and `file_at` with tests/it/deploy_reader.rs, since nothing else read them (`Token::Given` keeps its readers; the workshop's tag list is workshop-sync's `Forge::tags`). The config rule holds: 1.0 loaded any `[[app]]`, a malformed one with a note, so `rewrite_industry` drops every one, and an empty `app = []`, and names each app, and a 2.0 load refuses `app` as an unknown key. 1.0 kept the deploy token in the app's own layer, which is no factory's, so while industry.toml still holds `[[app]]`, `Rewrite::app_layers` lists the apps' names and `industry upgrade` reads those layers, and millwright's and the concierge's, beside the shared one and each factory's; `unused_secrets` unsets the token from each, said by name and by layer. docs/upgrade-2.0.md merges `[[app]]` away before the upgrade, so each app's change line also names the command that unsets the token from its layer by hand. Tests: three cleaned fixtures (an `[[app]]` with a nameless one and one whose name is no project name, an inline `app` array, an empty `app = []`), a layer fixture, a 1.0.x tree with apps and one with `app = []`, each refused by 2.0 until rewritten, and a host upgrade that drops the app and removes the token from five layers. industry-host no longer depends on millwright. Counts: github-rest-paths 109, tests-github-paths 183, settings-root-items 149, settings-items 248, untyped-signatures 511, tests-reach 237, industry-host-millwright 0. The surface does not change: both names were building, outside it; xtask's two `NOT_PUBLIC` entries go. The contract's "Changed in 2.0" has the entry. The real settings checked by the lead hold no `[[app]]`, `schema_floor` or `INDUSTRY_DEPLOY_TOKEN`. No `factory-api` item changes, so the end-to-end tests are not affected | #1668 |
| 2026-11-23 | I7 step 16, last pull request: the fields close. `Settings::engineer`, `fleet` and `obeya` are `pub(crate)`, so the views are the only way in: industry-fleet reads `[fleet]` through `view::fleet`, the engineer and Obeya's two consumers through theirs, and any other reader asks `engineer_on()` or `obeya_on()`. `view::engineer::Section` went `pub(crate)` with its field, since only the loader and `Engineer::of` name it; `view::obeya::Section` and `view::fleet::Industry` stay public, named by the views' own public fields (Obeya's config.json, fleet's report). The five tests that built a `Settings` by hand (gateway config.rs, industry-loop loop.rs, provision disk.rs, lifecycle.rs and create.rs) load the example tree, which has no `[engineer]`, `[fleet]` or `[obeya]`, and set every public field by hand as before, so their inputs and assertions are the same; each asserts the tree still has none of the three, so a change to example/ fails there; a tree written to give each literal's values could not, since the literals hold what load never gives, such as relative factory directories. Settings' own tests ask `obeya_on()`, and the two that set `obeya` to none load the tree before `obeya_repo` adds Obeya (`workshop_repo`: no `[obeya]`, no `[workshop] obeya`, which the loader refuses without `[obeya]`); the door test also checks its message. Fields other crates still read directly stay public. `disk`: provision's disk guard reads its pool and lines, and `view::disk` holds only the section's types. `archive` and `warehouse`: provision's archive job, industry's archive command and status, and the workshop's page (`archive`) read them, and `view::archive` holds only the types; a view with `of` for either would be a new abstraction. `patrol`: patrol's targets.rs reads it for `NO_PATROL` and for whether a target is listed at all, a reading other than `patrolled`, and `Patrol` is the type of the loaded field. The rest are sections with no view, read by several crates. patrol's two reads of `[patrol] toolchain`, for the crate fetch and for the scan's options, ask `patrol::toolchain` in patrol's targets.rs, beside `patrolled`: one crate reads the key, so it is no root item. Nothing is left of provision: its alone items went to `view::disk`, `view::archive` (#1640), `view::push` and `settings::secrets` (#1661), and the seven that stay are read for other reasons (#1661). `settings-root-items` holds at 148; `settings-items` 250 to 249 (`view::engineer::Section`); `tests-reach` unchanged. No change to behaviour, files or the surface; no name is deleted, so nothing goes into retired.names | #1669 |
| 2026-11-23 | I12, the annex's open question 4: the workshop's terminal chat goes, by the owner's decision of 2026-11-22 ("Industry 2.0 drops: GitHub first-run legacy paths, epic #415 deploy code, industry-mcp, workshop terminal chat; keeps fleet."). Gone: `[workshop] terminal_chat` (`Workshop::terminal_chat`), a factory site's `/host/cli/sign-in`, `/host/cli/sign-in/<id>` and `/host/cli/ticket/<n>` (with its `say` and `choose`), the host site's `/cli/approve` page, the bridge answer's `chat` field and `bridge_answer`'s `terminal` argument, the workshop's `terminal` module with the stray old-press emitter `terminal::pick` (the annex's compat-lever row), its `TERMINAL_*` constants and routes, and workshop-auth's terminal sessions (`TerminalPoll`, `terminal_code`, `with_terminals`, `terminal_start`, `terminal_approve`, `terminal_poll`, `terminal_person`). Each removed route now answers 404, and a test says so. The vendored tehas 2.0 surface has no `tehas chat` client: `api/commands.txt` names no `chat` command (only `plugin skills --chat`, the chat host of plugin skills), and the host-bridge schema has no `chat` field. 1.0 read `[workshop] terminal_chat` in industry.toml only (1.0's factory.toml took no such key), so `rewrite_industry` drops a bool there, naming each factory of `[workshop]` when it was `true`, and leaves any other value for the loader, as 1.0 refused it; a 2.0 load refuses the key as unknown. Tests: three cleaned fixtures (a table with `true` and two factories, an inline table with `false`, a string left as it is) and a 1.0.x-shaped workshop tree with `terminal_chat = true`, refused by 2.0 until rewritten. The deploy README's section goes, and the spec is marked withdrawn. Counts: chat-wire 51, untyped-signatures 504, untyped-defaults 123, tests-chat-wire 56, tests-reach 237. The surface does not change: the setting, the routes and the field were building, outside it; xtask's two `NOT_PUBLIC` entries go and the code names and routes are in retired.names, the key staying off since the rewrite names it. The contract's "Changed in 2.0" has the entry. No `factory-api` item changes, and the end-to-end tests call none of the removed routes, so they are not affected. The annex's open questions are answered: 1 decided (its removal is a pull request of its own), 4 done here, 5 put to the owner, 6 kept | #1671 |
| 2026-11-23 | I4, the vendor at P1: tehas vendored at c7d77d66a (tehas#2999, from 6483baf8a; 41 commits). The ports crate takes the freeze rule: every answer struct is `#[non_exhaustive]` (built with `X::new(..)` or `X::default()` and field sets, matched with `..`), `Cite` is non-exhaustive with `Marker` and `Mark`, `Attachment` gains `link` and `name: Option<String>`, the `*Delta` reads page on with `next` and `more`, `Standing` gains `Triage` and `Maintain`, and `Site::mark_name` is new. Industry uses only the events and five ids of the crate today, none of which changed, so no industry code moved. The api's `answer.how` may be `plugin`, reserved for 2.1, with `vendor/tehas/api/answer.plugin.json` its shape and three `answer.plugin` fields in tehas's surface; factory-api already reads an unknown `how` as no person's answer, and its plugin tests now read that sample. The other vendored changes are words in `host/docs/api.md` and three schema descriptions: state-copy and state-load name their test's new path, and plugin-manifest names `answer:<kind>` as reserved for plugins v2 and `merge` as not in this release. Industry grants neither, so no code is affected. The rest is the ports' tests and samples. No factory-api public item and no count changed. The earlier landings' items for the pull were done by the first I4 pull requests; the checks of a refused start's progress line and of a lost run's finding, factory-api reading tehas-ports' words (S2), a full schema validation of the envelopes (S3) and tehas's gate types wait for I4's moves, with the consumer moves onto the ports | #1672 |
| 2026-11-24 | I4's bridge, decided before any adapter code (the lead's decision, with work-8d as chief in the owner's absence): tehas-ports' traits are synchronous (no `async fn` at P1, c7d77d66a) and industry is async on tokio, so the two meet in one place. github-client grows in place into industry's GitHub adapter, a private module tree `ports::{site, bridge, outcome, pools, ledger, notices, tokens, keyring, words, replay, identity, code_host, tickets, blueprints, board}`. A consumer calls the ports only through one helper, `ports::blocking(site, caller, |h| ..)`, which runs the closure in `spawn_blocking` with a handle made for that pass. The adapter drives hyper through the runtime `Handle` it captured when the `Site` was built, so no second runtime starts. The pass deadline goes to the handle, so a handle past it answers `Unavailable{Timeout, sent: No}` with no request. A handle serves one task or request and is never shared (Send, not Sync); the `Site` is shared in an `Arc`. A debug assertion fails when a handle is called on a runtime thread, and a current-thread runtime test runs two tasks at once with no nested-runtime panic. Every pull request of I4 follows P1's freeze rule: answer types built with `X::new` or `X::default()` and field sets, never a struct literal, `..` in patterns, and a fail-closed catch-all arm on every may-grow enum and on `Cite`. The consumer order stays engineer, millwright, workshop, industry, in three lanes (/mnt/bulk/work/wt/ind-v2-logs/i4-plan-2026-11-24.md, the lead's working plan): A the adapter's core, code host and writes, then P2 and P3; B the Ledger and Notices, the ticket reads and Board, then industry-loop and millwright; C the words table and the queue core on Mark and Marker, then engineer and the workshop. The cut line is industry-host, provision, service-containers and fleet: on Dec 3 if a lane has room, else before I9 on the morning of Dec 4. It is never a departure (work-8d as chief): if it cannot land by then, industry's READY moves to Dec 5 end of day, with I9 the same day | #1673 |
| 2026-11-24 | I4 slice 1 (a work-8d builder, finished by the lead): host/markers.tsv joins xtask's RELEASE_FILES and is vendored at c7d77d66a; github-client's private `ports::words` reads labels.tsv's port-word column and markers.tsv (`mark_name`, `mark_of`, `cite_mark`, `MarkerRow`, `marker_rows`), through Mark's and MarkerKind's Deserialize, with no literal and no field parser. `labels-tsv` names words.rs as an owner; queue/src/ticket.rs leaves the list at slice 6 (target Nov 25). pi-rukas:handoff stays industry's own parse, moving into the adapter with millwright at slice 14. Laws every_mark_names_a_word and a_cited_mark_reads_back_as_its_name; no count moved | #1674 |
| 2026-11-23 | I12, the annex's open question 1 and item 12: the GitHub first-run legacy paths go, by the owner's decision of 2026-11-22 ("Industry 2.0 drops: GitHub first-run legacy paths, epic #415 deploy code, industry-mcp, workshop terminal chat; keeps fleet."). The app's ID is `[github] app_id` alone: `settings::app_id(s)` is the one reader (the engineer's and Obeya's views and `view::push::acting_app_id` ask it), and `GITHUB_APP_ID`, `app_id_in`, the private `app_id_of` and `app_id_with`, the workshop's `config::app_id`, the upgrade's `old_app_id` and `workshop create`'s copy of the secret into the workshop's secrets go; `obsolete` keeps only `GH_CYCLE_TOKEN`. `industry github setup` stores the key and the sign-in's client ID and secret, never the ID, and prints the `[github] app_id` lines; `industry init` waits for that merge (`waiting for [github] app_id in industry.toml`), and a second setup run before it stops with `waiting_for_app_id` instead of checking, never making a second app. 1.0 (v1.0.0's settings `app_id` and `app_id_in`) acted as `[github] app_id` whenever it was set, else as the secret: the shared layer's for the upgrade, the loop, om and github setup, a part's own layer over it for `factory create`, millwright, the concierge and the workshop. `Rewrite::move_app_id` keeps that choice: with `[github]` set, industry.toml stays and a layer whose secret held another value, or no app ID, says so as it is unset; without it, the shared value moves into `[github] app_id`, refused (nothing changed) when it is no app ID, found only in a part's layer, or different in a part's layer. `unused_secrets` then unsets the secret from every layer, each named. Since a 1.0.x program runs the jump to 2.0 with no rewrite, 2.0's settings check refuses settings without `[github]` whose shared layer holds the secret, naming the change to merge first. Tests: seven cleaned 1.0.x fixtures (only the secret, only the setting, both equal, both different, and the three refusals), the upgrade on a host for each of the four and a factory layer that differs, the copy the check judges, and the first run's wizard and init. Counts: `settings-root-items` 148 to 146 (`GITHUB_APP_ID`, `app_id_in`), `tests-github-paths` 183 to 182 (the rerun test mints no token), `settings-items` 249, under its fork value 255 (2 out, `Rewrite::move_app_id` and `Rewrite::copy_to` in). The surface does not change: the secret was a `NOT_PUBLIC` entry, which goes; the code names are in retired.names and the secret's name stays off, since the rewrite names it. The contract's "Changed in 2.0" has "The app's ID is `[github] app_id` alone", and docs/upgrade-2.0.md and the deploy README's first run say what an operator sees. No `factory-api` item changes, so the end-to-end tests are not affected | #1675 |
| 2026-11-23 | The cause of three github-client tests that failed under load (load average about 160), where #1676 only made their windows longer. The fake GitHub's `write_delay_ms` goes for a `Gate` the test shuts and opens (`fake_github::Gate`: `holding()` returns once a write is held, `open()` lets it through), so the cache test reads while the write is held, then opens the gate and awaits the writer. The client's rate limit holds are read against a clock, `Client::with_clock` (net::now by default, the same seam as the wizard's `App::with_clock`), so the two limit tests stand the clock still while they check the hold, then move it to a second before the reset (still held) and to the reset (asked again): no wall-clock race and no sleep. Mutations caught: no generation move after the write's answer, a hold that ends a second early or late, no hold at all, holds read against the wall clock. Each module passed 20 runs in a row at a load average of 138 to 165, in 5.3 s (cache) and 3.6 s (limit) for the 20 with cargo's start. No `factory-api` item changes, so the end-to-end tests are not affected | #1678 |
| 2026-11-24 | I4, the vendor at P2: tehas vendored at 5368f0a8c (tehas#3021, from c7d77d66a). Only `console/ports/` changed: its sources, fakes, laws, tests and one recorded sample. P2 adds `Filter.carrying_any`, `ChangeFilter.carrying`, `Tickets::several_with_closers` and `Tickets::marks`, the opaque `MarkId` with `TicketEvent.mark_id`, `TicketDigest.parent`, `ChangeDigest`'s `base_commit`, `updated` and `says_closes`, `Kind::named`, `Overall::of`, and `Site::until` with `Setup::until`. Industry's only `Site` is the test wrapper in github-client's `ports::words`, which now holds an `Arc<dyn Site>` and answers `until` with the wrapped site's view, still naming marks as the adapter does. No other industry code moved, and no api sample, schema or host file changed. The earlier landings' items for the pull were done by #1643, #1646 and #1672; the api's `store`, a refused start's progress line, a lost run's finding, full schema validation of the envelopes and tehas's gate types wait for I4's moves. No factory-api public item and no count changed | #1679 |
| 2026-11-24 | I4 slice 3 (a work-8d builder, landed by the lead): github-client's private `ports::{ledger, notices, health}`. A file Ledger, flock on a lock file that is never renamed, re-read under the lock on every write, atomic replace; LedgerDown reads as failing. The design, as ruled: (A) a call is not held while the ledger is down, and the Watch remembers the `Spent{until}` it saw itself, per holder and pool, read only then, as 1.0's per-process holds did; (B) an unknown field, enum value or version reads as down and the file is left alone, and the ledger's VERSION changes only with a release whose upgrade restarts every program; (C) one ledger per trust domain: the host's programs share one under industry's state folder, the workshop's container and the concierge's container each keep their own, at 0600 in 0700 with no group and no cross-container mount, so a public-facing concierge can never mark GitHub down or spent for the host or the workshop; FileLedger takes its folder from its caller, and a symlink in its path reads as down; (D) the lock and staged write are a copy until the follow-up after slice 2 moves `lock_as`, `Held`, `Locked` and `write_atomic` to a crate both settings and github-client use. Notices print one fixed line per notice per program, every won swap's notice among them. Laws: ports' `laws::ledger` on the file ledger, with a real second process; `laws::health`. Nothing calls it yet; no count moved | #1677 |
| 2026-11-24 | The rises of `settings-items` since the fork, named (work-8d's sweep): 253 to 254 at #1665 (the workshop's view, `settings::view::workshop`, the owner of the endpoint list), 254 to 255 at #1667 (`Settings::patrolled`, the one answer the patrol's scan and the workshop's token share), and 249 to 250 at #1675 (`Rewrite::move_app_id`, `Rewrite::copy_to` and `Rewrite::unmoved_app_id`). All three are permanent. The first two are owners the standard asks for. The third is the upgrade's move of the app's ID from 1.0.x, a kept settings migration step, as the stores' migration steps are (#1658): 2.x upgrades from 1.0.x, so it stays for every 2.x release. The three methods do different things (move into a text, write a moved copy for the check, say whether the check must refuse), so folding them into two would join two jobs to save a count. The max stays under the fork value of 255, and its why says so | #1680 |
| 2026-11-24 | I4 slice 3D, one owner for the file lock and the atomic write (R1), the proposal approved by the industry lead: the new shared crate `files` (tier 2, std alone, testing as a dev-dependency) takes settings' `lock.rs` and `atomic.rs` by a pure `git mv`, with their unit test, and settings re-exports `lock_as`, `Held`, `Locked` and `write_atomic` at its root, so no caller changes. github-client's `ports::ledger`, which may not name settings (`adapters-inward`), drops its copied `Held`, flock loop and staged write for `files::Lock` (0600, a link or folder at the lock path refused, a held lock waited for up to its bound, then LedgerDown) and `files::write_atomic_counted` (0600, its own count of staged names); its tests are unchanged. Every difference between the two copies is a named option of `files::Lock` or an argument of the write, and `Lock::new()` is what `lock_as` did, so neither caller's behaviour changes. Checks: `settings-items` 250 to 246 (the four definitions left settings; its two `pub use` lines stay, so `settings-root-items` is the same); files joins `shared-inward`'s files and the patterns of `core-inward`, `loop-control-inward` and `loop-control-packages`, each 0 before and after. Not yet workspace-wide: fleet's rollout lock (crates/fleet/src/lock.rs) is the same flock on an open file, refused rather than queued, with a record of who holds it; slice 22 (fleet) folds its flock onto `files`' Lock and keeps the record on top. Findings for a separate change: settings' lock file is made 0666 less the umask, so a local user who can traverse the state folder could flock it and block the loop (the production host's state folder is 0750 and owned by industry, so not reachable there); `.mode(0o600)` and O_NOFOLLOW on the ledger's open go in a follow-up | #1682 |
| 2026-11-24 | I4's slice 2, the adapter foundation, in github-client alone: a private tree `ports::{site, bridge, wire, outcome, pools, tokens, keyring, identity, replay, callers}`. `GitHub` is the `Site` of one project, built from `Options` (set by name), wired by `setup` as `Setup::One` or by `split` as the code host of a split setup; its meter gives `MeterRow`s by caller, port and pool, `mark_name` answers from slice 1's words, and `callers` names the consumers' callers. The bridge is #1673's: `ports::blocking(site, caller, \|h\| ..)` runs the pass in `spawn_blocking` with a `Pass` that makes its handles, each request is driven by `Handle::block_on` on the runtime handle captured when the site was built, a handle past the pass's deadline answers `Unavailable{Timeout, sent: No}` with no request, handles are `Send` and not `Sync`, the site is shared in an `Arc`, and a debug assertion fails when a handle is called on a runtime thread outside a pass. GitHub's answers map to `Outcome` in one table: 401 `SignedOut`, 403 `Forbidden`, 404 and 410 `NotFound`, 409 `Conflict(Changed)`, 422 `Refused(Invalid)` or `Refused(Exists)`, 400 `Refused(Invalid)`, 5xx `Unavailable{Server, sent: Maybe}`, a rate limit `Spent{pool, until}`, a refused connection or a name with no address `Unavailable{Unreachable, sent: No}`, and any other status `Unread(Malformed)`; a GraphQL error's type is read from the body, never guessed. Pools are set explicitly: REST core `Calls`, GraphQL `Priced`, search `Search`, the secondary limit `Writes`; a REST write draws on `[Calls, Writes]`, a mutation on `[Priced, Writes]`, a mint on `Calls` under `Holder::Ours(app id)`; only the exact installation look-ups are the App's, so a file named `installation` is a write. A mint waits for another's no longer than its pass has left. A spent pool is held per holder with no request until its reset, a 429 that names no reset for 60 s, as `Client` holds today, until slice 3's Ledger. A request that may have gone out (a lost connection, a late or broken answer) is metered too. A request that cannot be built here is no outage and goes unmetered: a credential no header can hold (a token with a trailing newline) is `SignedOut`, any other `Refused(Invalid)`. `Tokens` is a `TokenStore` in memory over what `Client`'s token and installation maps keep (the installation is a project's `Kept::Grant`); a keyless site mints nothing, and a mint GitHub refuses with 422 ("not installed on all repositories") is `Forbidden` with nothing kept. `Keyring` holds workshop sessions' user tokens by session key with their login, given tokens with their scope, and deploy credentials; a given token past its time is `SignedOut` with no request, and `signed_out` reaches the caller's hook once per key, again once the key is signed in again (the keyring alone keeps that guard), where the workshop ends that login's sessions (github-client may not depend on workshop-auth). The identity handle answers `token`, `token_over`, `me` and `sign_in_link`, folds an account's two spellings (`name[bot]`, `name`) once, and fails closed with `Refused(Unsupported)` on the reads later slices bring; the other ports' handles check the actor, then answer `Refused(Unsupported)`. The replay recorder keeps each request and answer with no `Authorization`, only headers that hold no credential, and every token, token-shaped word and credential-named JSON or query value as `<scrubbed>` (rule 5); the player answers in order with nothing sent, a request it does not hold next is `Unread(Inconsistent)`, and `Push` and `Leave` hooks keep their place. No recorded GitHub answer is committed: no law of this slice reads a project, so the first slice that does records one live read-only answer per question. On P2 (the vendor at 5368f0a8c, #1679, merged in): `Site::until` makes a view of the site sharing its meter, holds, store and keyring, whose handles stop at the earlier of the pass's length and `until`, a view of a view keeping the earlier deadline; `ports::blocking` over a view takes its deadline too, and `Setup::until` reaches GitHub through it in one and split setups. Past the deadline every call of a handle answers `Unavailable{Timeout, sent: No}` with no request, a kept or given token and a read not answered yet included. The deadline answers before a held pool does, and the time left to `until` is read below the second and held to the pass length, so a handle never runs past `until` and a far `until` cannot overflow. `several` and `marks` are the tickets handle's, which stays `Refused(Unsupported)` after the actor's check until slice 5. Slice 3's `laws::health::past_the_deadline_raises_no_unavailable` is wired against the view; it asks a ticket, so until slice 5 it stops at the tickets handle before any request, and the test pins that stop, for slice 5 to turn into a pass; its claims are held over the identity handle meanwhile. P1's freeze rule holds: answers built with `X::new` and field sets, `..` in patterns, a fail-closed arm on `Scope` and `PortName`. Tests: `laws::identity::{a_token_covers_its_set_alone, a_given_token_is_never_minted, a_keyless_site_never_mints}` over the shared fake GitHub, each inside a pass; the outcome table, the faults and the pools; two passes at once on a current-thread runtime, four on a runtime of threads with one mint, a pass past its deadline with no request, a refused connection and an unknown host, and the debug assertion; a recording with no credential that plays back with nothing sent, and a request past a hook not reached; the keyring, the store and the holds. They are modules of `src/ports/tests/`, not of `tests/it`, since the tree is private, as slice 1's words test is. Every existing github-client test is kept (ETag, 304, holds). `Http::exchange` keeps its behaviour on a new crate-private `exchange_within`, which tells a request that never went out from one that may have. Counts: `tests-github-paths` 182 to 185, for good: `src/ports/tests/`, which the allowed glob `crates/github-client/tests/**` does not cover (whether it should is the owner's, as a change to the gate), names GitHub's paths once, in `REPO_PATH`, the fixture project's REST root its paths are built on, in its call of `app::access_tokens_path`, and in one pin of `pools::GRAPHQL` to `"/graphql"`, so the pools table checks GraphQL's path against GitHub's and not against the classifier's own constant. The floor of the count is 3 once the consumers' tests drive the fakes, and slice 23's removal of the old github-client tests, inside the glob, moves nothing; the test key is read by `CARGO_MANIFEST_DIR`, so no hand-copied fixture is counted. github-client's public surface does not change, and no `factory-api` item changes, so the end-to-end tests are not affected | #1683 |
| 2026-11-24 | I4 slice 6, the queue core on tehas-ports' Mark and Marker (lane C). queue depends on tehas-ports for its types alone, never on github-client (core-inward holds at 0). Moved to Mark: `label::FLOWS`, `label::CYCLE`, `label::starts`, `label::phase`, `phase_of`, `read`, `FACTORY_LABELS` (now `FACTORY_MARKS`) and `source_of`, which take `Act`, `State` and a plugin phase as `Mark::Project`; `industry::held` reads `State::Proposal` and `industry::mark(CROSS_PROJECT)`, a `Mark::Project` like each of industry's own labels (`industry::mark`). `label::ALL` goes: the ports' factory marks are the list, and github-client's tests hold each label const to the words table's label for its mark. The label consts and `NAMED` stay as words: `queue::fill!` builds a text when it is compiled, which no table lookup can, and the writers not yet on the ports send a label by name. queue/src/ticket.rs names labels.tsv no more, so labels-tsv's allowed list loses it and its why says the move is done. The writers that file with industry's labels (millwright's file_issue.rs, om.rs) take `Mark::Project` with `ensure_mark` at slices 12 and 21. `HOLD_MARKER` becomes `Marker::Project { name: industry:hold, fields by, waited_on }` (`hold_marker`, `hold`, `is_hold`, `hold_live` over `Said`); a `Step` carries its markers, written in by the adapter. blocked.rs's `marker`, `last_marker`, `named` and `held_by` take `Marker::Blocked`, `Unreadable` or `Bare` (`Reads::Any` reads `Bare.read`), and the native links read stays, typed (`Linked`, `Link`); its answer is `Says`. The label-pin rule of P2 has no place in queue, which compares marks, never a label's id: slice 9 applies it where Board reads a label event with its `mark_id` (epic events, the hold's ready time, `source_of`). P1's freeze rule holds: no struct literal of a ports struct, `..` in each Marker pattern, and every match on Mark or Marker ends in a fail-closed arm. Legacy reads, so a running install changes nothing: github-client's `pub mod legacy` reads 1.0's text by 1.0's rules, labels as marks through the words table, the blocked marker and a first-line project marker in a comment, and writes a project marker as 1.0 wrote a hold, so a 1.0.x hold comment, label and marker read as before and a new hold is the same text. It goes when its callers read through the ports (millwright 14 and 16, workshop 18 and 20b, concierge 21; slice 23 at the latest), and the adapter's own reader keeps 1.0's hold form for one release after, to 2.1. The compat shim against the no-shim rule (risk 15): workshop-sync's private `typed` module, the one place its serde_json reads become marks, notes, markers and links, deleted at slice 18 on this lane; millwright's chain does the same in factory/read.rs until slice 16. Two behaviour changes, both in words or fail closed: a hold comment whose marker line does not read says "its marker line does not read" in place of naming the line, and still holds; a bare blocked marker with another marker straight after it and no space reads as unreadable for the fields pass, which then retracts no link. Counts: core-untyped 8 to 0; github-state-words 71 to 61 (queue 9 to 0, workshop-sync fields.rs 1 to 0); core-supplier-words 23 to 2 (queue 21 to 0); untyped-defaults 123 to 122; tests-reach 237 to 238 for `legacy`, ending with it. Tests: queue's blocked, ticket and labels tests on typed marks and markers; github-client's legacy tests; workshop-sync's legacy hold test. The ports' laws `markers::{a_quoted_marker_is_no_marker, another_items_marker_does_not_read, an_unreadable_marker_is_kept}` run against an adapter's reader, which this slice has not: an unreadable marker is kept and holds in queue's tests; a quoted marker still reads as 1.0 read it, and a Blocked marker names no other item, so the first two apply at slice 18. Retired: `label::ALL`, `FACTORY_LABELS`, `HOLD_MARKER`, `hold_comment`, `is_hold_comment`, `blocked::Marker`. api/surface-1.0.txt is unchanged: the markers' public text is the same. factory-api and the tehas arguments are unchanged, so the end-to-end tests are not affected | #1685 |
| 2026-11-24 | I4's vendor of tehas at P3, the last ports batch before the freeze: `cargo xtask tehas pull --commit de8108d38302c7b6753b53907e7ee4a871fc66a2` (tehas #3048), from P2's 5368f0a8c. The vendor changes `console/ports/` (`src/`, `tests/`, and five recorded GitHub samples under `samples/github/`), `host/markers.tsv` (a Declined row), `host/versions.env` and `host/docs/api.md` (tehas's release repository is now named tehas-factory), and the `$id` of every `api/*.schema.json` (the same rename; no schema's content changes). What it forces, in github-client's private ports tree alone: `Identity::sign_in_link` answers `Got<WebLink>`, and a site with no OAuth client now answers `Refused(Unsupported)`, as the port's contract and its fake do, where it gave GitHub's sign-in page, which could finish no sign-in; nothing calls it yet, and a test in the ports tree's `laws_identity` holds its three answers (no client, a client, a link too long). The test wrappers forward the new methods: `Named` the defaulted `Site::marker_text`, `Cited` `Cites::link` and `Blueprints::attachments_in`, and slice 3's `Gated` `Cites::link`, `Tickets::recent`, `recently_closed` and `count`. The words table reads the Declined row through `MarkerKind`'s Deserialize with no change, and its tests hold it as they hold every row. The other new required methods (`CodeHost::recent_releases`, `recent_tags`, the tickets handle's three) belong to handles the adapter does not implement yet. Left for the I4 moves, since no build or test needs them now: `factory_api::Cycle`'s `recorded`, `signalled`, `cycle`, `end` and `change`, and the witness filling them; the api's `store`; testing industry's envelopes against `api/event.schema.json` and the gate types; the industry-side constants that still name tehas-app/tehas; and the legacy module, which is scaffolding: the 1.0.x reading moves into the adapter's private reader (`ports::words` and the marker reader behind Board and Tickets), legacy.rs's 1.0.x sample tests move with it, and slice 23 deletes only the public module. There is no legacy module on this base yet, so slice 6 writes this into its own log row and tests-reach's why when the module comes. No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1686 |
| 2026-11-24 | I4's slice 5, the adapter's Tickets and Blueprints reads, on P3, in github-client alone: private `ports::{tickets, blueprints, issue_reads, marker_text}`. `Items`, the handle of both ports on GitHub, holds slice 2's `Handle`, so every read keeps the pass's deadline, the holds and the meter; each read is one GraphQL question (`Priced`), more only to page past a hundred. A ticket and its history come from one event mapping, the history read whole and cut to its window after, by kind; parts and blockers are whole at every depth, `Unread(Cut)` past one page. Marks name each label's GraphQL node id (P2's pin rule: no id from a name). Comments are paged and held to the issue's count, read again after more than one page, and an inconsistent read is retried once inside the deadline. `editor: None` means unedited; an edit whose editor GitHub does not give fails the read. A revision is the sum of the title and the text as GitHub holds them. Markers are read out of a text through `Marker`'s Deserialize from slice 1's rows: another item's stay in the text, an unreadable one is kept, a cited, quoted or code one is text, and P3's `Declined` reads typed. No account is answered as the factory's own. P3: `recent`, `count` (Unsupported for a filter GitHub cannot count), `attachments_in`, `Cites::link`, the target digest's open and due, `Closer::ChangeElsewhere`, the author's relation. Not yet answered (Unsupported): `note_edits`, `closed_since`, `recently_closed`, `search`, `filed_by`, `find_marked`, `kinds`, `changed`, `delta`, `comments_by_id`, `body_edits`, `comment_edits`, `fetch`. Not wired into `Site::tickets` and `Site::blueprints` yet: the lead's PR does that, with `Site::marker_text`, and turns health's deadline law Ok. After its first read: the reader's fences and code spans read as tehas's (#3035), and, as the tehas lead ruled, a quote's lazy continuation line and an indented code block are text, a code span across lines a documented departure; batch errors map to their keys; mentions page on; attachments read the marker-free text and a name is one path segment; every argument is a variable and an alias an index; a list or a snapshot that moved between pages is read again once; a deleted editor is `ghost`, kind Unknown; an unknown close reason fails closed; `marks` is bounded on the marks, to ten pages of labels. A duplicate close reads NotPlanned in 2.0, as tehas does; GitHub's canonical issue into `Duplicate(TicketKey)` is a 2.1 item. The request path, the account and `Cites` are slice 4's (`send_as_actor`, `judged`, `account_of`, `impl Cites for Handle`). Follow-ups: slice 5b, industry's own 1.0 project markers behind the reader; `recently_closed` on slice 4's merged changes. `retired.names`: `comment_edits` retired in 1.0's shapes alone, as the lead ruled. No count moved; the public surface and every `factory-api` item are unchanged | #1689 |
| 2026-11-24 | I4 slice 7, the engineer onto the ports (reads), lane C. The engineer reaches GitHub only through `github_client::ports::blocking(site, ENGINEER, \|h\| ..)` and tehas-ports' `CodeHost` and `Tickets`, as `Actor::Ours(Scope::Agent)`, over an `Arc<dyn Site>` its caller gives: no raw GitHub call, no serde_json `Value`, no status or header in the engineer. github-client's `ports` module is public for that, and names only `blocking` (over any `Site`, by `spawn_blocking` with the pass marked, as #1673's bridge runs a pass of GitHub), the `Handles` a pass makes (`code_host`, `tickets`), the `ENGINEER` caller and `Interim`. Reads: `merged_since` is `changes(ChangeFilter{states: Merged, merged_since}, MERGED_MAX)`, MERGED_MAX 1000 (ten pages of a hundred; a factory merges far fewer between passes), and a cut list moves the cursor to now with nothing recorded, since no part of a cut list is read and asking again would be cut on every pass. Scoring is `change(no, CHANGE_MAX)`, CHANGE_MAX 300 (three pages, past the 60 files and 20 review notes the record lists, so a factory's pull request is read whole on every pass); on `Unread(Cut)` the same pass reads its digest with its body (`changes(numbers [no], bodies)`) and the record holds the title, the body and the file count, with a `pr.cut` part that says the rest was not read. The backlog count is `list(Filter{open, carrying [Mark::State(Proposal)]}, OPEN_MAX)`, and a full backlog past it is `Unread(Cut)`, held as ten was. decide.rs's Pull and record.rs's Pr go: `decide::keep`, `merged_at` and `cursor_after` read ChangeDigest, `record::Cycle` holds a Change and `cut`, review notes come from `Change.reviews`, and the store keeps its own `Merged` rows. A site that is spent or times out stops that factory's scoring reads for the pass, said once, and `engineer::Said` gathers each handle's `take_reports`, each port and outcome once with its calls, which the program says once at a pass's end. P3's shapes hold: ChangeFilter, Filter, ReviewNote, Size and the rest built from new or default with fields set (an `expect` of clippy's field_reassign_with_default with that reason), `..` in each ChangeState pattern, a fail-closed arm on PortName. Production until slices 4 and 5: the adapter's GitHub site answers the code host and tickets `Refused(Unsupported)`, so main gives each factory's project and backlog a `github_client::ports::Interim` from one place (`site` in main.rs, marked INTERIM), the engineer's old REST reads behind the same ports (`merged_pulls`, the pull request with its files and review comments, and the open issues with tehas:improvement's label, pull requests left out), each answer read into typed structs; any other call is `Refused(Unsupported)`, a failure says GitHub's text on one stderr line and answers `Unavailable{Server, sent: Maybe}`, and an account is never Ours. The wiring pull request gives main the adapter's site there and deletes `Interim`; nothing else in the engineer changes. Filing (search, file, note) waits for slice 12 and stays on the millwright's route. Behaviour changes, each forced by the ports and in contract.md's "The engineer reads GitHub through tehas's ports": past 1000 merged, or until the wiring past 20 pages of closed pull requests (`Client::merged_pulls` answers `None` there and the interim says `Unread(Cut)`), the cursor moves to now where the read failed every pass; past 300 files or review comments the digest is scored where the first 100 of each were read; a spent or slow code host waits the factory's other cycles with one line; a failed read says `the code host: <outcome>`, GitHub's text on its own line; the backlog is listed to 10 by mark, not searched, `holds more than 10` past it, and counted before the filing token is minted; a merged change with no author is read and is not the factory's where its account is known; a merged pull request missing head or base shas, its times or its merge commit is left out by the interim. Tests on tehas's fake World and Faulty (tests/it/sites.rs): merged changes found and kept by branch and account, an open one not asked, more than the bound moving the cursor, a Spent each one report (finder), a Spent and a Timeout each one report (scoring with three queued cycles and one request, the backlog count), a pull request past the bound scored on its digest, a full and a cut backlog; the interim's typed reads in github-client, and its cut past the client's pages against the fake GitHub; the binary's test against the shared fake GitHub through the interim. Counts: github-rest-paths 109 to 106, github-calls 62 to 61, github-calls-split 30 to 28 (engineer/src/main.rs, all for good: the interim's paths are inside github-client's glob); pull-structs 8 to 6; tests-github-paths 185 to 184 (engineer/tests/it/program.rs 1 to 0); untyped-signatures 504 to 502 and untyped-defaults 122 to 117; tests-reach 238 to 239 for `pub mod ports`, for good, back to 238 at slice 23 with `legacy`. Retired: `decide::Pull`, `Pull::from_rest`, `record::Pr`, `Pr::from_rest`, `PrFile`, `record::Comment`, `finder::Github`, `PullApi`. api/surface-1.0.txt is unchanged. No `factory-api` item changes, so the end-to-end tests are not affected | #1690 |
| 2026-11-24 | I4 slice 4, the adapter's Identity and CodeHost reads, in github-client's private `ports::{identity, code_host}` alone, on P3. Each read goes out as the handle's actor through one helper (`identity::ask`): the factory's kept, minted or given token on the holder `Ours(owner:<owner>)`, a person's session on its holder, nothing for `Anonymous`; a deploy credential reads git alone, so every API read is `Refused(Unsupported)` for it; a 401 tells the keyring once for a person or a given token and drops the factory's kept token. Identity: `standing` by one rule of who may act, GitHub's `role_name` first and the legacy `permission` only when it is missing or null, a role and a word that disagree read as the lower (never above `role_name`; `write` allows Maintain, `read` Triage), a custom or empty role (or a base role in another case) never above `Read`; an organisation and an App's account stand `None`; a permission read that finds nothing is `NotFound` (or `Unread(Inconsistent)` after a rename), never `None`; `account`, `account_by_login` (an App by either spelling, an organisation `NotFound`), `is_organisation`, `assignable` (GitHub's assignees check, held to one login; a 404 is no only on a project this handle can see, else `NotFound`); the two spellings of an App's login fold once, in `identity::login`, and every account these reads give is made by `account_of`, as `Person`, `Bot` or `Unknown`; slice 2's `me` still answers the handle's own account as `Ours`, and the rule by account id and Bot type comes with the lead's wiring. CodeHost: `facts` (the configured name where GitHub's differs in case alone; a renamed project's 301 read once more by the `/repositories/<id>` it names on the same API root, nothing else followed), `branch` (GraphQL, `None` for no branch), `file` (contents, then the blob by the contents' sha past a megabyte; `TooLarge` past the limit), `changes` (GraphQL pages oldest first, or with a time newest updated first, stopping at the time; every mark carried held here, a mark no label can be `Refused(Invalid)` before any request; pages that move `Unread(Inconsistent)`; past the bound or ten pages `Unread(Cut)`; merge state by one function, a conflict first; `author_relation` from `authorAssociation`), `checks` (the check runs, `filter=latest`, the newest of each App and name, and the commit's combined status, each context's newest state as a check of its name; nothing folded across Apps or kinds; `Overall::of` over all; neutral passes; 422 `NotFound`), `recent_tags` and `recent_releases`, and `Cites::{cite, link}`. `change`, a filter of bodies, and every other read answer `Refused(Unsupported)` before any request: a body is read without our markers, whose reader is slice 5's; `signed_in` waits for 20a. The site's route to the code host handle is not made here: the lead wires it after slices 4 and 5. Laws over hand-made replays: `code_host::{checks_hold_the_newest_run_of_each_name, carrying_takes_changes_with_every_mark}` (the first passes for one App's re-runs; two Apps' runs of one name break it as vendored at P3, pinned until tehas's ports change to "the newest of each App and name" is vendored), `lists::past_the_bound_is_unread`, `identity::{an_accounts_spellings_fold_to_one_login, a_failure_is_never_standing_none, standings_are_ranked}`. No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1687 |
| 2026-11-24 | I4's wiring, the lead's slice, in github-client's private ports tree alone, on P3. Routes: `GitHub::code_host_until`, in `identity_until`'s shape, and `Site::code_host` and the bridge's `Pass::code_host` go through it, so slice 4's handle is reached from the site and from a pass under the site's call's or the pass's deadline (a test of both routes past the deadline sends nothing; before it both read). The code host's writes and the board still answer `Refused(Unsupported)` after the actor's check. Tickets and blueprints are not routed here: slice 5 adds `tickets_until` and `blueprints_until` beside `code_host_until` and routes the site and the pass through them, a note in `site.rs` and `bridge.rs` says where; health's deadline law keeps its pinned Broken, since it asks a ticket. Slice 2's tests that held the code host `Unsupported` (`github_alone_serves_both_realms`, the split setup, the bridge's fail-closed pass) now hold it reached. The Ours rule (tehas #3028, ruled by the trio's PM with tehas's lead): `identity::account_of` alone decides, and every path that builds an account goes through it with the site's bot id: REST's account by id and by login and a person's `me` (REST `type` and `id`), the changes' author, editor and merger (GraphQL `__typename` and `databaseId`, never the node id). An account is `Ours` only when GitHub types it `Bot` and its id is the user id of the App's bot account, `<slug>[bot]`, not the App's id; the login decides nothing, and with no id known, or 0, nothing is `Ours`. The site knows the id when the program gives it (`Options::bot`) or once the factory's `me` has read it: `me` takes the App's login, reads `/users/<slug>[bot]` as the handle's actor, holds GitHub's answer to the login asked (another is `Unread(Inconsistent)`), and answers by `account_of`; it was `Ours` by login alone before. The kept login (`Kept::Me`) is only a cache, since nothing tells the store of a rename and an old name can pass to another App: with no id known, a keyed site reads its login fresh from `/app`, and only a fresh login teaches the id (a given id is never replaced). A kept login that GitHub answers 404, with another login, or as a bot of another id is read fresh from `/app` once and the read asked again, so a renamed App heals. A bot of another id than the site knows, after that, is `Unread(Inconsistent)`, so a wrong id given shows at the first `me`. A consumer that needs `Ours` before any `me` gives the id in its settings. Tests (`ports::tests::ours`, every case on every path): an Organization, a Mannequin, a User, an enterprise account and an untyped account holding the slug in both spellings; a Bot with the slug and another id or none; a renamed App's bot with the right id is `Ours`; no id known and an id of 0 make nothing `Ours`; `me` with another id than the given one (`Unread(Inconsistent)`, on a keyless site and on a keyed one after a fresh login), a `me` answer that is not a Bot (it teaches no id), `me` teaching the id to later reads from a fresh login while a stale kept one is never asked, a stale kept login now another App's bot (no id learned), and a renamed App's stale login (404, or another App's bot) read fresh and healed. P3's `Site::marker_text`: `words::marker_text` writes a marker by its row of `host/markers.tsv` (an optional field left out with its space, a block as open line, text and close line), `""` for a marker that is not writable or a project's own; GitHub's `Site` answers it, and `Named` already forwards it; the expected texts are a sample, `tests/samples/markers_written.json`, one case per row. Live read-only recordings (slice 2's promise): one live answer per question, recorded anonymously with no token against tehas's public repository by the ignored test `record_live_read_only_answers` (run by hand), scrubbed, committed under `src/ports/tests/samples/recorded/` and played back through `Site::code_host` and `Site::identity`: `facts` (one REST read, 7.7 KB), `file` (`api/limit.empty.json` at one commit, 2.2 KB), `checks` (one named check run, `check_name=gate`, and the commit's combined status, 10.3 KB), `user_person` (octocat, 2.4 KB) and `user_bot` (github-actions[bot], 2.5 KB, `Ours` only on a site given its id). The project is named once, in the facts recording's fixture. GitHub's GraphQL answers no anonymous question, so `changes` (a small `merged_since` window), `branch` (main) and `recent_tags` are not recorded, and neither is `permission`, which needs a token: all four wait for an operator-run recording with the factory's credential. The recorder now keeps `Location`, which slice 4's renamed-project read follows, with its query and any user cut and the rest scrubbed as a body is, since a redirect to a download can carry a signed one. The recordings' guard test also holds every `/repos/<owner>/<name>` and `full_name` to the one public project and refuses a `private: true` answer. The shared fake is unchanged: slice 2's tests of two passes and of a recording on it no longer ask the factory's `me`, whose bot account the fake does not hold, and `ours.rs` plays it back instead. Slice 4's row above now names #1687. P1's freeze rule holds (`X::new` and field sets, `..` in patterns, a fail-closed arm on every may-grow enum). No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1692 |
| 2026-11-24 | I4 slice 5b, part A: industry's own 1.0 markers read by the adapter's reader of markers (`ports::marker_text`) as the ports' `Marker::Project`, their names owned by the queue beside `queue::ticket::HOLD` (new: `ASKED` = `industry:asked`, `OM` = `industry:om`, `OM_FINGERPRINT` = `fingerprint`; github-client now names queue as a dependency, not only for its tests). The 1.0 text each reads from is as 1.0 wrote it: the hold `industry:hold` (`by`, `waited_on`; CRLF too) by 1.0's first-line rule, now `marker_text::project_line`, which `legacy::read` calls in place of its own copy; om's `tehas-om fingerprint=<16 hex>` as `industry:om`, its key `fingerprint=<hex>`; the millwright's word with `asked=<key>` alone as `industry:asked`, its key `asked=<key>` and a `MarkerKey`, else the millwright's row reads it, unreadable. legacy's public functions keep their signatures and answers; its 1.0-sample tests pass unchanged, and the same samples are reader tests. As the lead ruled, two 1.0 readings stay as 1.0 read them, unchanged from 1.0 and no widening: a quoted hold is `Unreadable{Project(industry:hold)}` and counts as held by the comment's author until the ready label, a nuisance an operator clears with it; a hold on a later line is unreadable. With no marker row to take the comment's form from, `project_line` answers held and unreadable: it fails closed. ports/words.rs holds tehas's words alone. The blueprint's `relation` is code_host's (`code_host::changes` made `pub(crate)`); `issue_reads::body` beside slice 4's `graphql_body` waits for slice 23 (identity's `ask` module is private). Part B, the reader's sync with tehas's #3077, follows in its own small PR. No count moved | #1691 |
| 2026-11-24 | I4: tehas vendored at df2e51929 (tehas #3075) on its refactor/coding-standard-v2, from P3 (de8108d38), by `cargo xtask tehas pull --commit` alone. It changes tehas-ports' code host in `vendor/tehas/console/ports/` (code_host.rs, laws.rs, tests/laws.rs, and the fake's code_host.rs, state.rs and world.rs) and the manifest and pin. `CodeHost::checks` now holds check runs and status contexts: each context's newest state as a run named by its context (success `Done(Passed)`, failure and error `Done(Failed)`, pending `Running`), the newest run of each App and name, never collapsed across Apps, and `Overall::of` over all. The law `checks_hold_the_newest_run_of_each_name` is renamed `checks_hold_the_newest_run_of_each_app_and_name` and no longer asks one entry per name; `two_apps_runs_of_one_name_are_both_held` and `a_failed_status_beside_a_passing_run_fails` are new; the fake World gains `check_by(app, ..)`, `status(..)` and `checks_collapsing_apps()`. Industry adapts in github-client's private `ports::code_host::checks` and its tests alone. Slice 4's pin `two_apps_runs_of_one_name_break_the_law_as_vendored_at_p3` is gone: the three laws now pass against the adapter over hand-made replays. A pending status maps to `Running`, not `Queued`, as the ports fold it, with its test. A new test pins that a status word outside success, failure, error and pending, read `Done(Unknown)`, never makes `Overall::of` a pass: beside a passing run, alone, or beside a passing status, the checks are `Unknown`. No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1693 |
| 2026-11-24 | I4's wiring, part 2, the lead's slice, in github-client's private ports tree, on P3. Routes: `GitHub::tickets_until` and `GitHub::blueprints_until`, in `code_host_until`'s shape, each giving slice 5's `Items` over a handle bound to the deadline; `Site::tickets` and `Site::blueprints` and the bridge's `Pass::tickets` and `Pass::blueprints` go through them, so slice 5's reads are reached from the site and from a pass under the site's call's or the pass's deadline. A test asks a ticket and a blueprint by both routes past the deadline: each answers `Unavailable{Timeout, sent: No}` and nothing is sent or metered. Slice 2's tests that held tickets and blueprints `Unsupported` (`github_alone_serves_both_realms`, the split setup, the bridge's fail-closed pass) now hold them reached; the writes and the board still answer `Refused(Unsupported)` after the actor's check, and the code host of a split still serves no tickets. Health's law: `laws::health::past_the_deadline_raises_no_unavailable` holds now (`Ok(())`, was pinned `Broken` at the refused tickets handle): the fake GitHub answers its ticket from `pages[0]`, slice 5's issue sample, so the handle made before the view reads it and the view's call times out with nothing sent. Only the law's deadline claims bind: `GitHub` is not wired to a `health::Watch` yet, so the site never writes the law's ledger or tells its sink, and the claims of no outage raised and the host healthy pass whatever the site does; they bind once `Watch` is wired into `GitHub` with that ledger and sink, as the test's doc says. The standing fix (tehas-45's final rule, both repositories): in `identity::accounts::standing_of` a custom or empty role beside `maintain` or `triage` is `Unread(Malformed)`, since only `admin`, `write`, `read` and `none` are legacy words; nothing else in it changes. The test `the_final_standing_rule_holds_every_row` holds every row: each base role with no word is the role, with each of the four the lower of the role and the word's cap, with `maintain`, `triage` or any other word `Malformed`; a custom and an empty role with `admin`, `write` or `read` are `Read`, with `none` `None`, with no word or any other word `Malformed`. Not done here, and why: the engineer's main keeps `Interim`. Slice 4 left the code host's `change` and a filter of bodies `Refused(Unsupported)` until slice 5's marker reader, and they are the scoring's two reads (`scoring::change`), so the adapter's site in main would refuse every queued cycle's scoring; and the binary's tests (engineer/tests/it/program.rs) script REST pull requests on the shared fake GitHub, which the adapter's GraphQL reads do not ask. The swap waits for a pull request that adds `change` and bodies to the adapter's code host (one GraphQL question: the digest, files, reviews and comments, the body read through slice 5's reader) and moves the binary's tests onto it; that pull request deletes `Interim`, its tests and `Client::merged_pulls`, which only it calls, and is expected to move untyped-signatures 502 to 501 (not measured). The comments in `ports/mod.rs`, `bridge.rs` and the engineer's `site` say so. P1's freeze rule, the Ours rule and fail-closed hold. No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1694 |
| 2026-11-24 | I4 slice 9, the board and the queue-read cache (lane B), in github-client's private ports tree alone, on P3. `ports::board`: `Work`, the `Board` handle on slice 5's `Items` over slice 2's handle for `PortName::Board`. `open_work`, `closed_work` and `target_work` read their list in pages (50 open, 25 closed, 40 pages at most, workshop-sync's), each node with its digest, what stands beside it, its comments as the blueprint's and the history the ask takes, through slices 4 and 5's mappings; a second alias of the same list names each node's number, so a node GitHub answers null or with an error under it fails that item alone with that error's outcome; a list that moves is read again once, then `Unread(Inconsistent)`. History per kind (P3's `history_by_kind`): one timeline connection a kind in the same question, COMPUTED by GitHub's points rule on the questions sent, not measured: one window 402 requests, 4 points a page of 50; marks and unmarks apart 452, 5; every kind apart 902, 9; the count in `keys` adds 50; the nested fallback 1452, 15; reading each kind as its own question would cost a question per kind and item; `QUEUE_HISTORY` (marks and unmarks, the last 100 each) is the lead's confirmed queue ask; the live measurement with `Site::meter` is an operator-run item before a consumer uses this. No `targets` join: P3's milestone digest carries open and due, so plan risk 3 is closed. The changes that close an item: the open pull requests read apart (slice 4's `changes`) and joined by what each closes, nothing read when no open issue is closed; past what that read gives, the list again with each issue's closing pull requests nested (workshop-sync's fallback); other states and `work_item` nested. `open_changes`: slice 4's filter, files by REST with their ETag, what each closes by one question of several (`query_each`), siblings; an ask of activity is `Refused(Unsupported)`. `ports::board_cache`: workshop-sync's kept, served, generation, `EPICS_REUSE` (180 s) and the digest-vouched fields (`Vouch`, `still`), keyed by repository, reader and ask, at most 16 answers and 600 s, 256 tags and 3600 s, on a clock the tests set; a kept answer only as `Served::Kept`; a 304 with nothing kept is `Unread(Inconsistent)`. Ages on a monotonic clock; an answer with an item failing by anything but what it is is never kept; GitHub, budget, deadline or credential failures on any page fail the read; closers of another repository left out; a person keyed with the keyring's login, a given token never kept; files keyed by the change's head. `BoardCache::wrote` has no caller yet: slice 8's writes call it before a consumer takes kept answers. Visibility words only in tickets.rs, blueprints.rs, issue_reads.rs and code_host/changes.rs. Laws run: `board::one_item_fails_alone`, `board::a_window_per_kind_cuts_no_other`. No count moved | #1695 |
| 2026-11-24 | I4 slice 8, the adapter's TicketWrites and BlueprintWrites (the smaller cut the brief allows), in github-client's private ports tree alone, on P3: `ports::{ticket_writes, blueprint_writes, marker_write}`, all `pub(crate)`, no production caller. Built: `apply` (note, unmarks, marks, close, in tehas-ports' order, `Applied<StepPart>` naming how far it got), `note`, `mark`, `unmark`, `close` (1.0's duplicate-to-not-planned fallback on GitHub's 422, workshop-sync's `close_issue`), `reopen`, `ensure_mark`, and BlueprintWrites' `comment` and `close`. Each reads the issue first (GraphQL; a failure of that read is `Sent::No`), then sends one REST write, its body JSON, once; a time limit or 5xx after it went out stays `sent: Maybe` for the caller, and an unreadable 2xx is `Unread`. A mark already on or off is done with nothing sent. Who writes: `Full`, `Agent`, a person, a given token by its scope; `Cycle`/`CycleMerge` a note or comment with text alone, as tehas-ports' fake; anything else `Forbidden` before any request. `marker_write`: one `render` for every marker (tehas's kinds by the table, industry's hold, om and asked in their 1.0 text forms), placed where 1.0/1.x put each, byte-tested against 1.0's writers; a caller's text, a block's note or a project field holding a marker of ours in any form (quote, code span, fenced and indented code, block words, bare words, any case) is `Refused(Invalid)`; every write reads its body back through `marker_text` and refuses unless it gets the same text and markers. `marker_text` and `tickets` gained visibility words only. Not built, `Refused(Unsupported)` after the actor's check: `prepare` (slice 1's words give no label colour or text), `file`, `edit`, `set_kind`, `set_priority`, `wait_on`, `stop_waiting`, `assign`, `add_part`, `remove_part`, `new_target`, `edit_target`, `set_target`, and BlueprintWrites' `open`, `edit`, `edit_comment`. Laws run: `writes::a_write_is_idempotent_by_its_inputs` (EnsureMark), `tickets::removing_an_absent_mark_is_done`, `scopes::a_cycle_marks_and_closes_no_ticket`. After the first read: a label DELETE's 404 is done only on `Label does not exist`; every actor's 2xx is held to what was asked (`Forbidden` for a write GitHub accepted and did not apply); a cycle's unbuilt write with markers is `Forbidden`; a close or a reopen reads the state alone; request bodies are typed structs. Every write calls slice 9's `BoardCache::wrote(project)` in `Items::send_write`, before the request (after the read before it and every refusal, before the send step's deadline and hold checks) and again after the answer on every outcome, the close's fallback PATCH and the comment POST included, as `Client` does; `Items` holds the cache as an option the lead's write routes will set; four tests. Proposed: a slice 8b before slice 18 (words.rs reads labels.tsv's colour and description, then `prepare`, the fields writes, targets, `edit`, `edit_comment`). No count moved; the public surface and every `factory-api` item are unchanged | #1696 |
| 2026-11-24 | I4 slice 4b, the lead's: the adapter's code host reads a change whole and a filter of bodies, the engineer reads through the adapter's own site, and `Interim` goes. `CodeHost::change` (github-client's private `ports::code_host::change`) is one GraphQL question when each list fits a page: `repository { databaseId pullRequest(number: $number) { <the digest's fields> body files(first: $first) reviews(first: $first) { .. comments(first: $first) } comments(first: $first) } }`, `$first` the bound up to a hundred, so a small bound costs a small answer. Every list's count comes with it: past the bound on the files, the reviews, the conversation comments or the reviews' notes on files together is `Unread(Cut)` on the first answer, with nothing more asked, never a short list. A list past its first page and within the bound reads on, a hundred a question (a review's notes by the review's node id), each page naming the pull request's number and update time: a time, a count or a cursor that moved, or an item read twice (by its `databaseId`), is `Unread(Inconsistent)`. A number GitHub holds no pull request of is GitHub's `NOT_FOUND`, read from the answer's error type, so `NotFound`. Reviews: every review, in GitHub's order, `APPROVED`, `CHANGES_REQUESTED` and `COMMENTED` as they say, `DISMISSED`, `PENDING` and any other word `Verdict::Unknown`, never an approval; the latest per reviewer is the consumer's to take (P3's docs); a review's notes are its own text, when it has one, as a note on the whole change, then its notes on files; its time is `submittedAt`, else `createdAt`. The body, each comment and each note are read by slice 5's marker reader (`marker_text::read`, no blueprint: a pull request is no blueprint, so a marker naming an issue counts on the pull request that holds it); `Change.body` and the digest's body are the marker-free text, a comment keeps its markers typed, and its editor and edit time follow slice 5's rule (`blueprints::edited`, now `pub(crate)`: a deleted editor is `ghost`). Every account goes through `account_of` with the site's bot id (the Ours rule). A filter of bodies adds `body` to the list question; each digest gets the marker-free body and `says_closes`, read from it by GitHub's closing words (close, closes, closed, fix, fixes, fixed, resolve, resolves, resolved, a colon or not, then `#n`, `owner/name#n` or the issue's link; this project in any case is `Ref::Here`), a word in code not told apart, a documented departure. A filter of numbers now asks for those pull requests alone, a hundred aliases (`k<i>: pullRequest(number: $n<i>)`) a question, rather than reading every pull request to find them, so the engineer's fallback for a pull request past the bound (`changes(numbers [no], bodies)`) costs one question on a project of any size; a number GitHub names in a `NOT_FOUND` of its alias narrows, any other error fails the read, and a null no error names is `Malformed`. Every argument is a variable (typed `Serialize` structs, no `Value`). Laws over hand-made replays: `lists::past_the_bound_is_unread` on a change's files, `code_host::updated_is_at_or_after_every_time` (bodies) and `code_host::a_change_gives_its_base_and_what_its_text_closes`; tests of each list's cut, pages and moves, a review's notes by its node, `NotFound`, an anonymous handle (`Refused(Unsupported)`, nothing sent, for `change` and for a filter of numbers too: `Handle::graphql_allowed`, which `graphql_read` and the numbers' question both ask first), the Ours rule with and without the bot id, the verdicts, the numbers' question and the closing words. Slice 4's tests that held `change` and bodies `Unsupported` now hold them read, and `change` joins the deadline test. The engineer: `site` in main.rs builds `github_client::ports::app_site` (new, public: slice 2's `Options` with the App's id and key as the engineer reads them, the API root a test stands in with, tokens in memory, a keyring no person signs in to), one site per factory project and per backlog. The settings hold no id of the App's bot account, and the engineer decides nothing by `Ours` (a cycle's change is kept by its branch and its author's login, `decide::keep`), so `bot` is None and nothing asks `me`. The binary's tests (engineer/tests/it/program.rs) script the code host's GraphQL answers on the shared fake (`Script::pull_requests`, the list question's nodes, and `Script::pull_request`, the change's), which the fake tells apart by the variables each question sends, not its text; the REST pull request's files and review comments (`pull_files`, `review_comments`) go from the fake, and `pull` stays for the workshop's tests. Every assertion of what the engineer decides and records holds (merged 2, found 1, queued 1, scored 1, the record's body and log in the model's question, six gateway calls, the agent-scoped mint); "it only read GitHub" now counts the fake's GraphQL requests beside its mints (`Fake::questions`, new) and holds that none is a mutation. Deleted: `ports::Interim` (interim.rs, its tests in tests/it/interim.rs, its `pub use`), `Client::merged_pulls` and `MERGED_PAGES_MAX`, which only it called (client.rs's agent-scope test mints with `act_token` now). Behaviour, beyond slice 7's rows in contract.md, each written there: the review notes (a review's own text is a note, notes in the order of the reviews, logins folded); the bound of 300 holds the reviews, the conversation comments and the notes on files too; each project's site mints its own agent token over that project alone, and the reads spend GraphQL's budget; the interim's own cut past 20 pages of closed pull requests and its line of GitHub's text are gone. And a merged pull request GitHub answers without a field the digest needs (its merge commit or its merge time among them, both nullable in GitHub's schema) fails the factory's merged read as `Unread(Malformed)` on every pass, and the cursor holds, where 1.0 left it out; the row is in contract.md, and engineer/tests/it/program.rs pins it (`a_merged_pull_without_a_merge_commit_holds_the_cursor`). Failing closed is kept: the port's merged state holds its commit, and a list that leaves out what it cannot read is no whole list. Counts: untyped-signatures 502 to 500 (`Client::merged_pulls` and interim.rs's test helper), untyped-fakes 110 to 109 (fake_github.rs), each with its why; untyped-fields stays 51 (two fields went, two came); tests-reach stays (ports is permanent). Retired: `Interim`, `merged_pulls`, `MERGED_PAGES_MAX`. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1697 |
| 2026-11-24 | I4's routes, the lead's slice, in github-client's private ports tree alone, on P3. The cache: one `Arc<BoardCache>` per site, `Shared::board_cache`, made with the `Site` on the site's monotonic clock (`Steady`) and shared by its views and handles; a second site keeps its own. Routes, in `tickets_until`'s shape: `GitHub::board_until` (over `work_until`, which gives slice 9's `Work` with `Work::new(items, shared.board_cache)`), `GitHub::ticket_writes_until` and `GitHub::blueprint_writes_until` (slice 8's `Items` with `with_cache(shared.board_cache)`), each bound to the deadline of the site's call or of the pass; `Site::board`, `Site::ticket_writes`, `Site::blueprint_writes` and the bridge's `Pass::board`, `Pass::ticket_writes` and `Pass::blueprint_writes` go through them. So every write the site makes calls `wrote(project)` before and after its send in production (`Items::send_write`), and no answer the site kept is served after the site's own write; `BoardCache::wrote`'s and `open_work_kept`'s "nothing calls this yet" warnings go. The code host's writes, and the writes slice 8 did not build, still answer `Refused(Unsupported)` after the actor's check; the board still needs both realms, so the code host of a split serves none, and writes no ticket. Tests: `until::the_board_and_the_writes_are_reached_from_the_site_and_a_pass_under_their_deadline` (a board read, a mark and a blueprint comment past the deadline by both routes: `Unavailable{Timeout, sent: No}`, nothing sent or metered); `writes_cache::a_write_through_the_site_unserves_what_its_board_kept` (`open_work_kept` kept through the site, a mark through the same site, the next kept read is a new request); `writes_cache::a_write_through_another_site_does_not_share_the_cache`. Slice 2's tests that held these `Unsupported` now hold them reached (`github_alone_serves_both_realms`, the split setup, the bridge's fail-closed pass), with an anonymous write `Forbidden` and the code host's writes still `Unsupported`; no other test changed. P1's freeze rule, the Ours rule and fail-closed hold. No count moved; github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1699 |
| 2026-11-24 | I4, vendor tehas at 62ce2d2b (tehas#3092 on tehas's refactor/coding-standard-v2, Decided 117), with `cargo xtask tehas pull --commit` alone: `ChangeState::Merged`'s `commit` is `Option<CommitId>`, and the pull brings tehas#3088 too, whose event payloads and `QuestionChoice` are `non_exhaustive` with a `new` each. github-client's code host reads a merged pull request whose `mergeCommit` is null as `Merged { commit: None }`; a missing field, a malformed oid or a null `mergedAt` still does not read (`Malformed`), pinned in `code_host_reads.rs`. wire builds `CycleStarted`, `CycleParked` and `CycleEnded` by their `new` and sets the rest by name; its tests, industry-loop's and workshop's do the same. The engineer never reads the merge commit (it decides by branch and author), so slice 4b's held cursor goes: such a pull request is read as merged with no commit, its cycle is found and scored, and the cursor moves on. 1.0 never read the merge commit either, so that is no change from 1.0, and the contract row now covers only a merged pull request without a merge time. `program.rs`'s pinned test is `a_merged_pull_without_a_merge_commit_is_read_and_the_cursor_moves`. Every architecture count holds. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1700 |
| 2026-11-24 | I4, vendor tehas at 196e14d2 (tehas#3095 on tehas's refactor/coding-standard-v2, Decided 118, a clarification with no new method or field), with `cargo xtask tehas pull --commit` alone: only the docs of `TicketWrites::file` and `new_target` in `console/ports/src/tickets.rs` change, with the manifest and the pin. Decided 118 says a ticket or target that was made is `Ok` with its new key, whatever marks the site dropped; the marks of `NewTicket` are asked, not promised; a handle may count the dropped marks in its reports, which no caller reads for them. Slice 8b's adapter already holds that: `file_ticket` (edit_writes.rs) answers `Ok` once GitHub answers a number and the issue's link is this project's, and `target_made` (link_writes.rs) once GitHub answers a number; both and tell what the answer does not show as asked as one report (`Forbidden`), never as the answer; a `Forbidden` before any request is a cycle's scope, for a ticket not made. Its tests (`a_filing_github_keeps_without_its_labels_answers_its_key_and_one_report`, `new_target_made_stands_whatever_else_github_answers`) pin it, and no caller of `file` or `new_target` reads the reports. So no code changed. Every architecture count holds. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1701 |
| 2026-11-24 | I4 slice 10, the adapter's `CodeHostWrites` (lane A, the lead's), in github-client's private ports tree alone, on P3. `ports::code_host_writes` builds every write of the port on slice 4's handle, so its reads stand beside them. `propose` (`code_host_writes::propose`) reads first in one GraphQL question (the branch's head commit, the base commit and its tree, the pull requests from the branch with their commits, base, title and body). What the read alone decides is decided there with nothing sent: an open pull request that cannot be the proposal's, and a branch `takeover` does not let move when no pull request could be the proposal's. Otherwise it makes the tree from the base's tree and the files (`POST git/trees`; a file that is not UTF-8 goes first as a blob), each file's bytes held to its sum with sha2 before any request (`Refused(Invalid)` otherwise). The same inputs are the same commit and the same change: one parent, the base; that tree; the message and one line end, compared once the spaces, tabs and line ends at the end are taken off, as GitHub gives a message back without its last line end; a pull request into the change's base, of its title and of the body `propose` writes. An open pull request that is that is the answer with only the tree sent, so a proposal pressed twice answers the open pull request, never a second; an open one of anything else is `Refused(Exists)`; a merged one that is that is the answer; a branch at that commit whose pull request was closed unmerged moves to a fresh commit and a new pull request opens, with `takeover` not asked; any other branch moves only as `takeover` says, read from GitHub's compare: `Never` refuses, `OwnWithoutChange` needs every commit past the base by this handle's account (the factory's by the Ours rule, a person's by their login), `SameShape` needs exactly one commit past the base's history, of one parent, its message equal once the spaces, tabs and line ends at the end of each are taken off. Commit, then branch (made, or moved with force), then pull request; the answer is `Applied<ProposalPart>` naming how far it got. `merge(no, head, how)` reads the pull request first (state, head, author, draft, the repository's default way): a head moved since is `Conflict(HeadMoved)` with nothing sent, and GitHub's 409 is the same; a change not open, a draft, and GitHub's 405 are `Refused(NotMergeable)`; merged at that head already is done. `MergeHow::Site` is GitHub's `viewerDefaultMergeMethod`; a word GitHub may add is `Unread(Malformed)` and an unknown `MergeHow` `Refused(Invalid)`, both with nothing sent. A merge-granted cycle merges only a change whose author is the factory's account by the Ours rule. `tag` reads the tag first (an annotated one peeled): the same commit is done, another is `Conflict(Elsewhere)`. A tag or a status at a commit GitHub does not hold is `NotFound`, from GitHub's 422, as the fake answers it. `close_change`, `mark_change` and `unmark_change` read first and are done with nothing sent when already so; `edit_change` keeps the closing lines and the markers not named, and sends nothing when nothing changes; `open_change` writes `closes` as GitHub's closing lines apart from the text; `comment_change`, `set_status` (its line cut to GitHub's 140 characters), `new_release` (the tag must be there; the same tag twice is the same release; the notes go as written, since no reader takes markers from them), `upload` (to GitHub's upload host, built from the API root, raw bytes held to their sum; the wire sends a whole URL only under the root's upload host, any other `Fault::Unbuilt` with nothing sent, so the credential goes to the site's own hosts alone; the same name and length is done, another length `Refused(Exists)`) and `publish_release` (published already is done). Every request goes out through one helper, `Handle::send_ask`, which calls the site's `BoardCache::wrote(project)` before and after it through `board_cache::around`, the helper slice 8's `Items::send_write` now uses too. A write that may have landed is settled by a read (a close, a mark, an edit, a merge, a tag, a branch, a pull request opened, a release and its file) and never sent again; a comment and a status stay `Unavailable { sent: Maybe }`. Bodies go as typed JSON in the request's body, never on a command line; GraphQL arguments go as variables. Who may write is tehas-ports' fake's rule, before any request. Reads the writes stand on: `compare`, `resolve_tag` and `release` (drafts too, from the list); `remote(Push)` is `Forbidden` for an agent, a reader, a files token and an anonymous actor, the remote itself still `Refused(Unsupported)`. Routes: `GitHub::code_host_writes_until`, under the deadline, sets the site's cache on the handle; `Site::code_host_writes` and `Pass::code_host_writes` go through it in place of their `Refused(Unsupported)`, and both `not_yet`s went with nothing left calling them. Behaviour change: `Takeover::SameShape` moves a one-commit branch whoever wrote it, another account's or a person's too, once no open pull request uses it. That is wider than millwright's release.rs today, which moves no branch. The workshop's bump (workshop-sync's `is_bump`) already moves such a branch; SameShape differs from it only in taking off spaces, tabs and line ends alone at the end of the messages, not all white space. Slice 19 moves the workshop onto it with an idempotent propose, and contract.md changes there. Tests: `laws_host_writes` runs `laws::code_host::{takeover_by_shape (11 cases and the proposal's own left commit, each branch by the leave hook), merge_at_a_moved_head_is_a_conflict (push hook), merge_at_the_proposed_head (push hook), a_closed_proposal_opens_anew, the_sites_way_merges_and_an_unknown_one_is_refused}` and `laws::scopes::{an_agent_makes_no_file_write_and_no_push, an_agent_merges_tags_and_releases_nothing, a_cycle_merges_tags_and_releases_nothing (cycle and session), a_cycle_marks_closes_and_uploads_nothing (cycle, merge-granted cycle, session), a_cycle_with_the_merge_grant_merges_its_own_change}` over hand-made replays, and a spoofed bot of the App's login and another id that the merge grant does not cover (`a_cycle_marks_and_closes_no_ticket` ran since slice 8); `host_writes` pins each write's exact requests: propose pressed twice answers the open pull request, an open pull request of another commit is refused, one the read rules out (another message, another base) and a branch `Never` taken over are refused with nothing sent, a message GitHub gives back without its line end is still the proposal's own (open, merged, a branch with no pull request), a pull request that may have opened is settled by a read, a branch made since the read, the refusals before any request, who may write, 409 and 405, the site's way, a merge settled by a read, the tag cases, a tag and a status at a commit GitHub lacks, a change opened, marked, unmarked and closed once, commented on and edited, a status, a release made, uploaded and published once and its refusals, notes that quote a marker sent as written, a whole URL off the upload host not sent, and the deadline; `a_code_host_write_through_the_site_unserves_what_its_board_kept` and its refused twin hold the cache calls. Slice 2's tests that held the code host's writes `Unsupported` now hold them reached, an anonymous one `Forbidden`; `every_read_not_built_yet_is_unsupported_with_no_request` drops `compare`, `resolve_tag` and `release`. github-client takes sha2 (workspace). P1's freeze rule, the Ours rule and fail-closed on may-grow enums hold. No count moved: every path and question is inside github-client's allowed glob, and the tests build their paths on `REPO_PATH` and the code's own builders. github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1703 |
| 2026-11-24 | I4 slice 12, the millwright's `file-issue` and the engineer's cycle findings on the ports (lane C), on P3. github-client: `Tickets::search` is built (`ports::search`): one GraphQL question a page, `search(type: ISSUE)` with the query `repo:<owner>/<name> is:issue`, `in:title` for `Within::Titles` or `in:title,body` for `Everything`, `is:open` or `is:closed` for `open`, then the caller's words with every quote dropped, a word GitHub could read as a qualifier, an exclusion, an operator or a group (`:`, `(`, `)`, `\`, a leading `-`, `+`, `@`, `#`, `<`, `>`, `AND`, `OR`, `NOT` in any case) quoted; no word left is `Refused(Invalid)` with nothing sent. Every hit is held to the words again, ASCII case folded, in its title (Titles) or its title and body (Everything), as the ports' laws read a hit, and read by slice 5's digest mapping; a hit of another project or one hit twice is `Unread(Inconsistent)`, read again once; a pull request is no hit. The first page asks for `first` and one more, later pages a hundred, until one more than `first` is kept or GitHub's hits end, so `more` is exact; past 5 pages `more` says there may be more. It spends GraphQL's points (`Asked::Query`). `Actor::Operator`: a site built by the new public `ports::operator_site(agent, repo, token, api)` holds the operator's credential as their `gh` gives it and resolves the actor to `Cred::Operator`, whose writes and reads go out with it on the holder `Person(operator)`, never minted; its standing on GitHub decides its writes, as a person's; its board answers are never kept; `me` stays `Refused(Unsupported)`; any other site refuses the actor as before. `Handles::ticket_writes` is public, and so is the caller `FILE_ISSUE` (`millwright.file-issue`). millwright: `file_issue::Tracker` and its `Gh` impl go; `file_issue::{search, file, comment}` and `run` (async) work over a `Places` (a site per repository, an actor, a caller, where reports go): `search` is `search(words, Everything, None, 10)` in the backlog and each component's repository; `file` checks the component, severity, title and token, then `search(title, Titles, open, 20)` and an exact title stops it (exit 3), then `ensure_mark(MarkSpec{component:<name>, colour 1d76db})`, then `file(NewTicket)` with the labels as marks (tehas's improvement label as `Mark::State(Proposal)`, industry's own as project marks), asked, not read back; a filing answered `Unavailable{sent: Maybe}` or `Unread` is settled by `recent(open, 20)` for its title, never filed again; `comment` is `note`, and a lost answer is not posted again; `visibility` is `CodeHost::facts`, private only when it says not public, any failure public with a notice. `MW_COMPONENTS` narrows to names whose `component:<name>` is a `MarkName`; the rest are `Settings::left_out`, said by the binary and by `industry-engineer check`. The binary runs the verb on a current-thread runtime with `Actor::Operator` sites, the token asked of `gh` once, when a verb first reaches GitHub. engineer: `findings::Tracks` and the backlog's minted `Gh` go; `findings::pass` files through `file_issue::{search, file, comment}` over the backlog's site and a site per component repository (`Target::components`, made in main by `app_site`), as `ACTOR` under `ENGINEER`, the reports in `Said`; the temporary body file goes. Behaviour changes, each in contract.md's "file-issue and the cycle findings file through tehas's ports": a hit holds the words in title and text, comments not searched; `file-issue search` prints `open`/`closed`; a lost filing is settled by a read; the component's label is read before it is made or recoloured; a name too long is left out and said; a text holding a marker of ours is refused by the adapter's writer; failures are our words; each component is searched on its own agent token over that repository alone. Tests: millwright tests/it/file_issue.rs on World (hits in the backlog and a component, a failing component's repository, dedupe by exact open title, filing with every label and the body, security and a cycle finding, the colour put back before each filing, a label that cannot be made, a failed search, a lost filing found or not and never sent again, a refused filing, a comment and its lost answer, visibility private, public and unreadable, a component with no repository asks nothing, a name too long left out), the binary and script for what stops before GitHub and for a logged-out `gh` and a failing GitHub; engineer tests/it/findings.rs on World (filed with industry's marks, commented, tracked in a component, a failed search said once, a lost filing never filed again); github-client ports::tests::search (the query, titles held, pages until one more, past the pages, another project or a repeat, a pull request, no word, failures, the laws `search::{first_n_by_relevance, titles_only_matches_titles, words_never_widen}` over hand-made replays, and the operator's credential on a write with nothing minted). Counts: github-rest-paths 106 to 101 (millwright/src/github.rs 22 to 17), tests-github-paths 184 to 169 (millwright/tests/it/file_issue.rs 10 to 0, millwright/tests/it/github.rs 21 to 16), untyped-signatures 500 to 499, all for good. Retired: `file_issue::Tracker`, `file_issue::is_private`, `Tracks`. The review's fix pass: a component's repository the App cannot reach (no site, `NotFound` or `Forbidden`) keeps its own token and is never silent: `industry-engineer check` reads each one once (`Tickets::recent`, one issue) and names those it cannot read, and a pass that meets one holds its proposals, as the rulings below settle (`file_issue::search_in` and `Unsearched` give the engineer the outcome); `settle` takes an issue as the filing only when its title is the title by `ports::same_title`, it was made at or after the attempt began (`Places::now`, the pass's time in the engineer) and its author is ours, the account `Identity::me` answers (`Handles::identity`, new), which the operator never is, and a pass lost around the filing (`Unavailable{Timeout, sent: Maybe}` of `ports::blocking`) is settled too; a title or text that holds one of our markers is refused before any request by `ports::holds_marker` (new, over `marker_write::foreign_text`), exit 65 (`file_issue::MARKER`); the usage's visibility line is 1.x's again; `board_cache::who`'s operator arm says why it stays. The lead's rulings on #1704: the per-repository token stays and the narrower reach is written in contract.md as a departure from 1.x; and stricter, a component's repository the App cannot reach in a pass holds every proposal of that pass (none filed or commented on, each said `not searched: <title>: held`, one named notice as the pass's `held`, the cursor kept so the cycles are read again, and the notice says the pass will be asked again: the model is asked again each held pass, within the day's limit; keeping held findings to skip the model is a 2.1 item), where the fix pass held only that component's proposals (`Done::notices` went; test `a_component_the_app_cannot_reach_holds_every_proposal_of_the_pass`). Decided with them: no clock skew in `settle`, the operator's login not read, the operator refused on the code host's writes until slice 22b adds its arm, and the findings counted under `ENGINEER`. After slice 10's code host writes merged in, `Cred::Operator` is refused where they match the credential whole, the stricter reading while no operator's tool uses the code host: a push (`remote`) and every code host write are `Forbidden` before any request, and no commit is told as the operator's (`by_me`). Tests: millwright `a_filing_whose_answer_was_lost_is_found_never_sent_again` (the App's found; made before the attempt, by a person, or by the operator not), `a_pass_lost_around_the_filing_is_settled_by_a_read`, `a_body_or_title_with_a_marker_is_refused_before_any_request`, `a_left_out_component_s_repository_is_not_searched`; engineer `a_component_the_app_cannot_reach_holds_every_proposal_of_the_pass`, `check_says_a_component_the_app_is_not_installed_on`; github-client `the_operators_reads_carry_the_operators_credential_and_spend_their_budget`. Behaviour rows added in contract.md: a component's repository the App is not installed on (1.x's backlog token could search a public one), and a left-out component's repository not searched. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1704 |
| 2026-11-24 | I4 reader sync, before slice 17: github-client's marker reader (`ports::marker_text`) takes tehas's reader rule of da5c55804 (tehas#3077) byte for byte, from `lines` to `within`: a marker reads only where comrak, as GitHub, keeps it as an HTML block or inline HTML; a marker in a code block or span, a quote and its lazy continuation, an indented block (also under a table whose head is a paragraph's last line), after an escaped opener, or in a link's destination, title or definition is text; containers are capped at `MAX_NESTING` 100, past which the rest of the line is dead; the reader stays linear (64 KiB bodies and nested lines timed). Industry's own markers (the hold's first-line rule, om's fingerprint, the millwright's own question) keep their 1.0 forms and read on the same dead set. The oracle: comrak `=0.28.0`, default features off, a dev-dependency of github-client alone, in `ports/tests/markers_oracle.rs`, over tehas's recorded corpus `samples/markers-oracle.tsv` copied byte for byte (12 776 bodies, 12 779 markers; tehas's record mode is the one writer), tehas's three safe departures, and tehas's random bodies (8 seeds of 2 500); no marker is read where comrak says code, a quote or words, and every hidden one is read but the three safe departures; om's and the millwright's markers read exactly where the finish marker reads. The writer: `marker_write::edit`, tehas's in-place edit, changes a body over the reader's spans, so a text holding a marker that does not read is edited in place with every such marker byte for byte where it stands (it was `Refused(Unsupported)`); the ports' law `markers::an_unreadable_marker_is_kept` now runs (`laws_writes.rs`). Restraints: `write` and `edit` read the whole composed body back and refuse it unless every marker written reads, held over tehas's `OPEN_ENDINGS` for every restraint (tehas's eight and industry's hold, clearing and own question), each body posted also held to comrak as hidden HTML. tehas#3101's `live_text` union does not apply: industry has no `live_text`. Behaviour change, in both directions, against the adapter's reader at tehas 87ad93355's rule, each way where comrak agrees. Now text, where it read before: a marker in a code span across line ends, between two backtick runs of one length, after an escaped opener, in a link's destination, title or definition, in an indented line under a table whose head ended a paragraph, in an indented line after an empty list item that a blank line closed, or past the nesting cap. Now read, where it was text before: a marker after a quote line that a lone CR ends, a fence inside an HTML block (raw HTML there, not code), and lines that the HTML-block and partly used tab rules now place as CommonMark does. The caller that reads through this reader on this tip is the engineer, through the CodeHost port: `code_host/change.rs` (a review's body and its notes on files, and each comment's markers and text) and `code_host/changes.rs` (a change's body without markers, the text `says_closes` reads). There a marker now dead stays in the text and is no marker, and a marker now live is taken out of it. `legacy` keeps 1.0's reading. The hold's first-line rule (`project_line`, read by `legacy` too) skips a leading byte order mark, so a hold behind one holds where 1.0 read none. The in-place edit refuses (`Unsupported`) a text to replace whose bytes overlap a wrapper of this item, closed or not (one with no close runs to its line's end), read, unknown or unreadable (`marker_text::placed`); a bare marker's words and another item's wrapper are text, and a cut over them is allowed: tehas's Decided 116, tehas#3114, one rule in both repositories. api/surface-1.0.txt, factory-api and the tehas arguments are unchanged, so the end-to-end tests are not affected | #1705 |
| 2026-11-24 | I4 slice 22a, the code host's release reads, in github-client's private ports tree alone, so slice 22b can move industry-host, provision, service-containers and fleet onto them. Each replaces its `Refused(Unsupported)`. `tags(bound)` is `recent_tags`' GraphQL question (`code_host::whole`), cut by the total its first page says: past the bound `Unread(Cut)` with nothing more read, at it whole, with `at` and `annotated` as `recent_tags` gives them; GraphQL answers no anonymous question, so an anonymous handle reads REST's list of tags, pages of a hundred one past the bound, each tag's commit peeled, with no time and not annotated, since that list says neither. `releases(bound)` is `recent_releases`' REST pages one past the bound, drafts among them, `Unread(Cut)` past it. `latest_release()` is one REST read; GitHub's 404 there reads the project once more: readable is `None`, not seen is `NotFound`; an answer that is a draft or a prerelease is `Unread(Inconsistent)`. `download(tag, file, limit, into)` finds the release of the tag as `release` does, a draft too, and the file by name in it (none of either is `NotFound`); a file GitHub says is past `limit` is `Unread(TooLarge)` with no download; then the file's REST read as bytes, and its redirect. `archive(at, limit, into)` is the tarball's REST read at the commit and its redirect; a commit the project lacks is `NotFound`. Both read the body whole into memory before writing any of it, so the limit is also what a download costs there and a caller picks it with that in mind: past `limit` the wire stops reading (`Fault::TooLarge`, `Unread(TooLarge)`) and nothing is written; the buffer is sized once from the answer's length, never past the limit; the limit is the file's, a 2xx body, while a redirect's or a refusal's body is held to the API's own bound, so a 404 past a small limit is still `NotFound`; a file of another size than GitHub said is `Unread(Malformed)`; a writer that will not take the bytes is `Unread(Malformed)`. The redirect rule of 1.x's download.rs is ported into the wire (`wire::hop`, `REDIRECTS_MAX` 5): the credential goes only to the origin the download started at, the API's, port included; a hop to another host goes with none, is not counted against GitHub's budget, and its answer is read in its own terms (401 and 403 `Forbidden`, never `SignedOut`, so no token of ours is dropped; 429 and 5xx `Unavailable`); `https` is never led to `http`, nor to another scheme or a `//` address; past five hops `Unread(Malformed)`. `whole_url` now builds a whole URL on the API's own origin, and `Live::send` sends a whole URL elsewhere only with no credential. A download waits up to the pass's deadline, at most 15 minutes, not 20 s. A recording keeps whether a credential went with each request (`bearer`, never the credential; a step that does not say matches either) and a hop to storage with its signed query cut. A body it cannot give back as heard, one that is not UTF-8 or a download's that scrubbing would change, is kept as `Fault::Unrecorded`, so playing it is `Unread(Inconsistent)`, never other bytes. 1.x's releases.rs, repo.rs and download.rs are untouched: slice 22b moves their callers, slice 23 deletes them. Tests over hand-made replays pin each request and whether a credential went (`release_reads`): same origin keeps the token (a path and a whole URL), another host drops it, storage back to the API takes it again, https to http and the rest refused, five hops answer and six stop, the limit before and during a download, a size that differs, the 404 cases, the latest release's two 404s, both lists' paging, every failure of each read, and a recording of a hop; `download_limit` serves on a local listener and pins the live read's stop at the limit (an unfinished body past it is `TooLarge`, one of exactly the limit is read, a 404 past a small limit is read as a 404), a played 404 past a small limit is `NotFound`, the bytes a recording keeps of a download, and tags cut on their first page. Laws wired (`laws_releases`): `anonymous::reads_public_releases_and_writes_nothing`, `code_host::a_release_gives_its_notes`, `code_host::recent_tags_and_releases_are_newest_first`, and `lists::past_the_bound_is_unread` on releases and on tags, both GraphQL and anonymous REST; `last_n_is_never_cut` and `more_is_exact` read a `Window`, which no release read takes. `every_read_not_built_yet_is_unsupported_with_no_request` drops the five; the deadline test takes them. P1's freeze rule and the Ours rule hold. No count moved: every path is inside github-client's allowed glob, and the tests build their paths on `REPO_PATH` and the code's own builders. github-client's public surface and every `factory-api` item are unchanged, so the end-to-end tests are not affected | #1707 |
| 2026-11-24 | I10, the rename of tehas's repository to `tehas-app/tehas-factory` (the owner's GitHub rename; the product and the `tehas` command keep their names). `settings::RELEASE_REPO_DEFAULT` is the new name, and the host's front (`industry-host/src/front.rs`) and xtask's pulls and front pin read it in place of copies of their own: both crates already depend on settings, so no new edge, and `front::REPO` and `xtask::REPO` go (in `retired.names`). The owner's call replaces the planned I12 rewrite: an explicit `release_repo = "tehas-app/tehas"`, in any case, is refused with 78 by `settings check` and every reader of the settings, the line naming the new name. The old name is a private constant of settings, the one place that writes it; tests make it from the new name without its suffix, so settings' public items do not rise. Tests: settings' `factories_come_from_signed_releases_unless_a_checkout_is_named` (the new default, the new name written out, the old one refused in two cases) and industry's `supported::settings_check_refuses_tehas_s_old_repository_name` (78 and the line, the new name 0). Every config, test and fixture naming the old repository moves (example/industry.toml, the GitHub setup, provision's create and lifecycle, millwright's hold, industry's lifecycle command, xtask's vendored), and github-client's recorded samples were recorded again, read-only and anonymously, with the existing recorder at the new name (the repository's id, commit, file and check run are the same). Live links in skills/ and the `retired.names` comment move; the dated docs stay. A guard, xtask `tests/it/renamed.rs`, refuses the old name not followed by `-` or a letter anywhere in the tree but vendor/, AGENTS.md, the dated docs, a line that names the new name beside it, and the refusal's constant. contract.md's "Changed in 2.0" has the section, the "Decided" row goes, and upgrade-2.0.md says the exception to "a 1.0.x configuration never fails to load". Counts: `repo-names` 6 to 5, for good (the two copies went, the refused old name is one more in settings), its max lowered. The review's fix pass: every other setting that names the old name, in any case (a factory's `TEHAS_REPO`, a `[backend] platform` that clones it, `[concierge.factory.*] repo`, `[patrol] targets`, `[[skills]] repo`), loads with a note naming the new one, not a refusal, so the exception to "never fails to load" stays the owner's one line (settings' `other_settings_that_name_tehas_s_old_repository_load_with_a_note`); upgrade-2.0.md and the contract list them; the guard matches in any case. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1711 |
| 2026-11-24 | I4 slice 14, millwright 1: the batch run, its markers and its index's deltas on tehas's ports (lane B). One site per verb: the batch run reads and writes each factory as `Actor::Ours(Scope::Agent)` (`millwright::BATCH`) on the adapter's `app_site` of its repository, which mints an agent token over that repository alone (industry's `act_as` reads the App's login only, no mint); `held` (and `reserved` and the sweep through it) reads as `Actor::Operator` on slice 12's `operator_site`, the token `gh auth token` gives through `Gh::operator`, on `MW_GITHUB_API`'s root in tests; each verb gathers its handles' `take_reports` once (`millwright::Said`) and says each port and outcome once. `Gh::issue` became `Board::work_item(Depth::All, history Whole(ALL_MAX))` and `facts.rs` and `hold.rs` take `WorkItem`; `can_write` became `account_by_login` plus `standing >= Write`; parked became `Tickets::list(open, carrying NeedsPerson, 1000)`; the writes are `note` (markers beside the text), `mark` and `unmark`; the escalation's mark goes on by `mark` alone, no label set up per escalation (the industry lead's ruling on #1708: one broken label never blocks an escalation or a question; GitHub makes a missing label with no colour). `Identity::me` runs first in each factory's run so the App's bot id is known and millwright's comments read as `Ours` (Bot type and numeric id); a factory's own App's bot account is read by login once a run (`account_by_login`) and its parks told by that id; the index keeps each comment's author kind and id and the bot id the run read (`bot-id`), and the mcp verbs take millwright's by kind and the factory's own App by Bot kind and that id, never login (the lead's ruling). New public items `legacy::markers` and `ports::resume_cursor` each say slice 23 makes them private or removes them, and the lead's slice 23 row lists them. Markers: `Marker::Park`, `Marker::Millwright` and `Marker::Project{industry:asked}` through the adapter's reader and writer, in 1.0's forms, so 1.0's park, decision and asked comments read the same (the one-release legacy readers are slice 5b's asked form and 1.0's question words, unchanged); the readers in mcp (`marker_action`, records' marker stripping; KINDS now the index's column words) and workshop-sync's Obeya (`legacy::markers`, new, the adapter's reader for a caller of raw text until slices 17 and 18) moved; the surface generator reads the millwright's marker forms from the vendored table. Deltas: the adapter's `Tickets::delta`, `Blueprints::delta` and `CodeHost::delta` (`ports::deltas`, issues by GraphQL `filterBy.since`, comments by REST `issues/comments?since` told apart by their address, pull requests by slice 4's paged changes), cursors `v1 <delta> i=<secs>:<ids> c=<secs>:<ids> p=<page>` (a mark with no ids reads that second again; `p` is the page of GitHub's pull request list the change delta resumes at, read oldest updated first, so no total check and no 10,000 cap); the comments are read by time, the other kind's and a foreign address's passed over with the mark moved past them (said once), so a busy list never stalls, and a page that gives nothing says no more, as tehas's law holds; N8 is in the vendored tip, so `ChangeDelta.comments` carries the pull requests' comments now. The index is schema 2 (comments keyed by the site's opaque id in their project, text without markers, park sig and decision from the markers); a schema 1 index is brought over in place (comment ids as text, each stored text read again through the adapter's reader for its park sig and decision, authors of kind `legacy`, told by login for one release, and the deltas' cursors from 1.x's times through `ports::resume_cursor`), 500 changes a delta a pass, and the mcp verbs say when a factory's index is still reading its history; going back to 1.x is deleting the index. Tests: run, facts, hold and marker tests on tehas's World and Faulty (a Spent standing and a Spent delta each said once, standing at Triage and Maintain, delta paging across passes, the factory's own App, changed meanwhile), the rules on `WorkItem` built through the adapter's reader of 1.0 text, the deltas over replays with tehas's tickets, blueprints and changes delta laws, a hundred and one pages of issue comments under the change delta, a comment edited mid-read, the change delta resuming at its page, a schema 1 index brought over, the factory's bot by id, and a label that cannot be prepared not blocking an escalation. Behaviour changes are in contract.md's new section. Counts: github-rest-paths 101 to 94, github-graphql 27 to 25, github-state-words 59 to 58, github-error-text 6 to 4, tests-github-paths 167 to 162, markers 7 to 3, untyped-signatures 489 to 487, untyped-defaults 108 to 106, tests-graphql-text 20 to 17; github-calls unchanged (the issue read was a method call the check does not match). Retired names added; api/surface-1.0.txt unchanged; no `factory-api` item changes, so the end-to-end tests are not affected | #1708 |
| 2026-11-24 | I4 slice 21 (lane B): industry om on the ports, `Tickets::find_marked` in the adapter, and pi-rukas's handoff read by the adapter; on P3. github-client: `find_marked` is built (`tickets::find_marked_of`), where it answered `Refused(Unsupported)`: the issues carrying the mark, open, closed or both as asked, listed whole by `list_of` (to `ALL_MAX`), then each read whole as its blueprint (`Depth::All`, its body and every comment), kept when a marker of the kind and key stands in either; any read that fails is the answer, never a shorter list. `OM` (`industry.om`) is public, and so is `ports::handoff` (`handoff`, `Handoff`, `names_handoff`): pi-rukas's handoff marker is no port marker, so its reading is industry's own, in the adapter (the lead's ruling). industry: `om::Github` goes; `om::OnPorts` is the tracker, one pass a write as the App's agent (`Actor::Ours(Scope::Agent)`) over the adapter's site of the factory's repository, built in main.rs on the host programs' `Program` (the loop's ledger root). `find` is `find_marked(Mark::Project om, Marker::Project industry:om, fingerprint=<fp>, None)` and, when it finds none, `search(<fp>, Everything, None, 10)` kept to hits carrying `om` (the lead's ruling: a raw-text search beside `find_marked`), the lowest number taken; `open` is `ensure_mark` for each label (name alone) then `file(NewTicket)` with the labels as marks and om's marker beside the text; `raise` is `ensure_mark`, `note` with the marker, then `mark`. `om::marker` gives the `Marker::Project`, which the adapter writes as 1.0 did, so a 1.0 issue is found by it (slice 5b's legacy reading); `text` no longer appends the marker and refuses a text that still holds one (`ports::holds_marker`). millwright: `pulls::cap_of` and `factory::read::park_comment` read the handoff through the adapter. Behaviour changes in contract.md's "om's field reports file through tehas's ports" (om is building, deployed nowhere). Tests: industry tests/it/om.rs on World (filed with labels made and the marker beside the text, an old fingerprint found and not filed again, closed included, the fingerprint's text found when the marker does not read, a quote elsewhere is not the filing, a failed find or search files nothing, a lost filing found on the next pass and never filed twice, an elevation's note, marker and label, the fence kept and the draft's marker escaped, a text that still holds a marker refused); github-client ports::tests::find_marked (a marker in the text or a comment finds its issue, a quoted one and another fingerprint do not; a failed read of one issue is the answer) and `handoff`'s own. Counts, after slice 14 (#1708) merged in: github-rest-paths 94 to 91 and github-calls-split 28 to 24 (industry/src/om.rs to 0), markers 3 to 2 (millwright/src/pulls.rs), om.rs out of markers' `allowed`, all for good. Retired: `om::Github`. The first read's fix pass: `find_marked` keeps a marker only in a body or comment the App's bot wrote (`AccountKind::Ours`, by type and numeric id), unedited or last edited by the bot or by an account of Triage standing or higher (`Identity::standing`, the lead's ruling; an editor GitHub names no permission of is not; om's own looks keep the same rule); it reads at most `FIND_MARKED_MAX` (200) issues, past which it is `Unread(Cut)`, and an issue past `ALL_MAX` comments is vouched for by a body of ours alone, else `Unread(Cut)`. om reads `Identity::me` first, so the bot is known; on a cut it reads the newest updated om issues made since the write began (`Tickets::recent`, 100, less an hour for the clocks) for the marker in a body of ours, and `Unread(Cut)` again when every one of them moved since; the raw-text search keeps a hit only when it carries `om`, is the bot's own text, and holds `tehas-om fingerprint=<fp>` as visible text; an elevation puts its label on before its note; a refused draft is recorded and said once. `Handles::blueprints` is public. Adapter tests over 1.0's literal body (`samples/om-1.0-body.md`): authorship (a stranger's comment or body, another bot, no bot known, edits by a triager and a maintainer kept, by a reader and a stranger who kept the marker not), pages and the closed filter, the bound, the comments' bound. The lead's ruling (b), written as a departure in the I4 step and in docs/architecture.md's R2: the concierge and the wizard keep `anonymous::Anonymous` until 2.1, since GitHub's GraphQL has no anonymous reader and the gate reserve must stay on one transport with the same numbers; slice 23 keeps anonymous.rs and its public items. The millwright glue (`act_as` to `me`, a site per App) follows #1708, which has merged, as the next change. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | #1714 |
| 2026-11-24 | I4 slice 15, millwright 2: the release tracker and an ask's subjects on tehas's ports (lane A). github-client: `Handles::blueprints` and `blueprint_writes` (the release tracker's), the callers `MILLWRIGHT` and `MILLWRIGHT_RELEASE` public; `CodeHost::latest_release` is built (`recent::latest_release_of`): the list of releases a page of a hundred at a time, newest made first, until the first published one that is no draft and no prerelease, as GitHub's own latest is, with no read of GitHub's `latest`, whose 404 cannot tell no release from no project; a release that is no draft and gives no time of publication is `Unread(Malformed)`; past `RELEASE_PAGES_MAX` pages `Unread(Cut)`. millwright: `release::Tracker` is a struct over the repository's site (`release/tracker.rs`), its site and runtime made when a verb first reaches GitHub, so a usage error still reads nothing; each read or write is one pass of `ports::blocking` as `Actor::Operator` under `MILLWRIGHT_RELEASE`: `text` is `Blueprints::blueprint`, `edit` is `BlueprintWrites::edit(title, body, MarkerEdit::default(), since)`, `Conflict(Changed)` read as `Edited::Changed`; `parts` is `what_are`, then `several` for the issues, `changes(numbers, All)` for the pull requests, `changes(Open, closing)` for the open pull requests that close an open issue (the lowest number is its closer) and `parts` for each issue's sub-issues, so a part's state reads from `Part` and marks (running, needs a person, block, approve), never GitHub's words; `latest_release`, `published` (`release` of a tag, a draft refused), `merged_since` (`changes(Merged, merged_since, Bound 200)`, `Unread(Cut)` past it), `last_tag` (`recent_tags(1)`), `resolve` (`resolve_tag`), `release_of` and `made` (the tag's time from `recent_tags(100)`). The verbs plan each edit from one read and write it held to that read's revision (`rewrite`): a lost race is read again, planned again and tried once more, a second refused, exit 1, nothing written or logged; `shipped` ticks, moves and renames in one edit. `tag` reads the tag first and its release second, so a release published between them is published; its age is read only without a published release. `show` says more than 200 merged since in place of the list, never a list cut short. `mem::subject`: `Subject` is typed (`Is`, `At`, marks with their names as the site spells them) and `SiteSubjects` reads `what_are`, `several` and `changes` in one pass as the operator under `MILLWRIGHT`, each number with its own answer; `mem::run` takes the writer its warnings go to. `TrackerGh`, the tracker's queries and `impl Subjects for Gh` go. Behaviour changes, each in contract.md's "The release tracker and an ask's subjects go through tehas's ports": the conditional edit with one retry, `shipped` in one edit, `Unread(Cut)` past 200 merged where 1.x cut silently, the latest release past the newest twenty, a tag's age from the code host's date (the tagger's date of an annotated tag is no longer read), the missing tag's words, a part's closer and sub-issues, an ask's words (`closed`, `merged`, the mark's name) and the time compare. Tests: millwright tests/it/release.rs on World (show, ready, since, the latest past a draft and a prerelease, no release, every part state, take, drop, tick, a major, a minor's epic, shipped in one edit, a race retried once, a race lost twice, more than 200 merged, failures write nothing, every tag state, a release published between the two reads, a tag not there, the newest tag) and the script for what stops before GitHub; tests/it/mem.rs runs the `ask` verbs in process on a World per read, and `the_subjects_keep_each_numbers_own_answer` (a partial answer: `several` failing leaves the pull request read, `changes` failing the issue); industry.rs writes its ask row directly; github-client `the_latest_release_is_the_newest_made_that_is_published_and_no_prerelease`, `a_latest_release_past_the_pages_is_cut` and every failure of `latest_release`. Counts: github-rest-paths 101 to 97, github-graphql 27 to 22, github-calls 59 to 58, github-state-words 59 to 31, tests-github-paths 167 to 159, untyped-signatures 489 to 478, untyped-defaults 108 to 103, tests-graphql-text 20 to 17, all for good. Retired: `TrackerGh`, `impl Subjects for Gh`, `subjects_query`, `SUBJECTS_PER_QUERY`, `subjects_of`, `subject_of`, `PART_QUERY`, `newest_tag_query`, `tag_query`, `TAG_TARGET`, `SEARCH_QUERY`. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected The review's fix pass (the lead's first read of #1713): the adapter's `recent_tags` reads an annotated tag's tagger date from the tag object as its `at` (tehas Decided 128: `Tag.at` is when the tag was made), never a commit's date, and a lightweight tag's `at` is None, which the tracker reads `not-read`, never stuck; past 200 merged, `show` says `untracked not-read: more than 200 merged since <tag> (<n> in all)` (a second read up to 1000 counts them; more than that read takes has its own line) and keeps the parts' verdict and its exit, and a list that moved while read is read once more; `--since` starts at the tag's release or, with none published, when the tag was made; `take` checks the tracker's kind on the read its edit is held to; an edit whose answer was lost says it may have been written, and the run again finds it done and logs it (`take` already a part, `drop` already moved out); the subjects read plain `several`; contract.md says the edit narrows the overwrite and does not close it (GitHub has no If-Match). Tests: `a_tags_time_is_its_taggers_never_its_commits`, `merged_pull_requests_that_moved_while_read_are_read_once_more`, `an_edit_that_may_have_landed_is_said_and_found_done_on_the_next_run`, the lost-twice race tries exactly two writes The lead's rulings on the fix pass: `recent_tags` reads every tag (`tags_of`, paged, `Unread(Cut)` past `ALL_MAX`) and answers the newest made first by `at`, the lightweight tags last in GitHub's order, since GitHub pages tags by their commits' dates (tehas-84: the law is strictly newest by `at`); `CodeHost::tags` and `releases` are built on the same whole reads; a named tag is read by `resolve_tag` and `release`, and dated from the whole list whatever its age. Tests: `the_newest_tags_are_the_newest_made_with_more_exact`, `tags_past_all_max_are_cut_after_one_question`, `the_newest_first_law_holds_with_a_tag_made_lately_on_an_old_commit` (tehas's `recent_tags_and_releases_are_newest_first` over a replay), millwright `a_named_tag_older_than_a_hundred_newer_ones_is_read` Merged on slice 14 (#1708) and slice 22a (#1707): 22a's `tags`, `releases` and `latest_release` (GitHub's own latest marker) stand in place of this slice's, and `recent_tags` reads 22a's whole list and sorts it by `at`; the counts at the merge are github-rest-paths 94 to 90, github-graphql 25 to 20, github-state-words 58 to 30, tests-github-paths 162 to 154, untyped-signatures 487 to 476, untyped-defaults 106 to 101, tests-graphql-text 17 to 14 | #1713 |
| 2026-11-24 | I9 (part), the 2.x contract's opening, in `docs/contract.md` alone: the title and the 1.x wording move to 2.x (the intro, the rules, the "What is public" header, `tehas industry`, the tehas releases industry manages with `LOWEST` at v1.0.0 until the trio's signed pull, a later major in "Milestones"); the opening rules for 2.x as tehas's `host/docs/contract.md` states its own (what 2.x keeps, what it may add, no levers for 1.x, readers ignore what they do not know), plugins not promised yet (the owner's word; the skills routes and a ticket's `phase` stay under their own rules), and U6: the events industry raises from its polls for tehas 2.1 (`phase.*`, `question.answered`, `plugin.verdict`) reach Obeya only with industry 2.1. "Changed in 2.0" unchanged. `api/surface-2.0.txt`, the surface test and AGENTS.md wait for I9 proper. The lead's rulings: `industry <words>` promised only as the surface list has it; `GET /obeya/f/<factory>/skills` stays public (Obeya reads it), `GET /wizard/skills` is building (only industry's wizard reads it) | #1719 |
| 2026-11-24 | I11, the plugin delivery, specified and not delivered: `docs/specs/2026-11-24-plugin-delivery.md`, after tehas's events spec (Gates, Schemas, Plugins), tehas's contract (Events, the rules for 2.x, `plugins`), ports Decided 123 and plugin spec v2's draft with the plugins lead's five decisions. How an event reaches a plugin: the factory delivers its own events to its own plugins; industry delivers none and its own events reach none; tehas's envelope as JSON, held to tehas's `api/event*.schema.json`; a notify run after the fact (60 to 600 s, the lower of tehas's spec and v2's run cap), or a gate (30 to 300 s, `hold` or `pass` required, no answer never `allow`, an unknown answer word holds). Each event a `hook:` grant a person reviews, checked again on every install, enable and pin move; industry writes grants only as the settings repository says. Contract: "What is building", specified, not delivered, with no command, setting, field, schema or grant word promised. The event-names check confirmed: the four events raised today (`cycle.started`, `cycle.parked`, `cycle.ended`, `factory.limit-changed`) and the five not yet are all in its pattern; new wire test `the_event_names_check_holds_every_name_tehas_lists` holds the pattern to `vendor/tehas/api/events.txt` and `Name::ALL` (wire gains `regex` and `toml` as dev-dependencies). `ticket.*` and `change.*` on the stream wait for slices 17 to 19 | #1720 |
| 2026-11-24 | I4 slice 17, the workshop's ticket page, its press and SignedOut (lane C). The ticket page, Obeya's ticket answer and the assistant read one ticket through tehas's ports: `Board::work_item` as `Actor::Ours(Scope::Read)`, its newest 100 notes, its approvals and closes in a window of 100 each (`history_by_kind`), the five changes that close it in any state; `Issues::issue` and `Reads::ticket` give way to it, and `IssuesKept` holds the `WorkItem`. Each read and press is one pass of `ports::blocking` under the caller `workshop.page`, so `read_behind`'s task makes its own handle. `close_on` asks `Tickets::what_is` whether a duplicate's number is a ticket. `write_press` is `TicketWrites::apply(Step)` as `Actor::Person(person_key(login))`, the hold's and the step's markers in `Step.markers`, `Posted.link` logged for the logbook. A press GitHub took part of (its note posted, or `Unavailable` once the note may have been sent) is kept in the store's new `cut_presses` table with its undone parts and the note's id when known; the same person's next press of the same action, within 30 minutes, reads the ticket afresh and, the note found (by id, or by the person's comment since the press with the same text and markers, 120 s of clock skew allowed), applies only the undone marks and close, bypassing the rule and state, else posts the press again whole: never a second note. A ticket the page's ask cannot read whole is read again with less: more than five open closing changes (`Unread(Cut)`) with none (`changes_unread` in the view), a note too large (`Unread(TooLarge)`) with notes cut; the page and presses stand. The first view is a kept page read at most four `issue_fresh` periods old. github-client: `person_site` and `People` (one keyring a program, the person's token held per press, a refused token kept refused), `Handles::board`, `WORKSHOP_PAGE` public, and a person's or given token GitHub refuses on any port (a 401, or a token no header can carry) is dropped in `Handle::exchange` and the identity reads, that very token alone, never one a sign-in held since, so the next handle answers `SignedOut` with no request. A person's Reply is a note, never an answer (the lead's ruling): it never reaches `tehas answer`, whatever the question's kind, and #1709's guard stays on answer presses. `person_site` takes the `Program` (shared tokens and ledger) at slice 18.  The press's 401 text match and the wizard and Obeya replies' 401 status checks become `Outcome::SignedOut` and `wizard_api::Reply::signed_out`. The page's Value readers read `WorkItem` (ticket_chat, assistant, `walk_back`, Obeya's `item_*` readers of typed millwright markers); the sync keeps its Value readers until slice 18. `progress::Pr` becomes `progress::Change` (the board's `ChangeDigest`, or the history's number and link). `Issues`, `ISSUE_QUERY`, `Gh::issue`, `Gh::write_step` and their 4 fakes go (all but `Gh::issue`, which the millwright's client still names, in retired.names); `Reads` stays for the factory's status and tokens, which have no port. Behaviour changes are in contract.md. The 401 text match for the milestone writes (`obeya::sign_in_refused`) stays with Forge until slice 19, so `github-error-text` does not move. Counts, on the tip with slices 14, 15 and 21: github-rest-paths 87 to 82, github-graphql 20 to 19, github-calls 58 to 54, github-calls-split 24 to 22, github-state-words 30 to 24, tests-github-paths 154 to 153, pull-structs 5 to 4, untyped-signatures 476 to 456, untyped-fields 51 to 50, untyped-defaults 101 to 90, github-statuses 43 to 31. Tests: the page, press and Obeya routes on tehas's fake World behind a counting site; new: a hold and a close cut after the note then finished (one note), a note that may have posted settled by a read, too many open pull requests and a note too large read with less, a reply to a question of an unknown kind is one note and no answer, SignedOut ends the sessions once, a refused token held again sends nothing and a new one sends, only the refused token is dropped, every press label is a mark, NotFound is no ticket. No `factory-api` item changes | this pull request |
| 2026-11-24 | #1628, the concierge serve tests under host load. They waited on what the service says on stderr in place of asking until a fixed time ran out: the gate's first round (`<factory> gate open`) before the first message or read, and the turn's end (`<factory> replied`) before the read of the reply and the stop, so the log is whole when it is checked. The reply was read with the 5 s bound of one request while the turn could still be running, and the server was stopped before the turn had logged. `/health` is asked once after the listening line. The answers test names an unreachable GitHub, so the gate asks no real one. A wait first checks the lines already read and not yet taken by another wait, so a line that came while the start waited for the listening line is not lost. No timeout was raised. | this PR |
| 2026-11-24 | #1486: industry-loop's refresh asks no refresh for a pull request whose issue has closed, as the millwright's conflict takeover does since #1482 (`closed=yes`, no takeover): its work landed or is not wanted, so a refresh is wasted. `control::refresh::Closing` carries `open`, read from the blueprint `reviews::open_of` already has (`Blueprint::open`), so no read is added; `askable` refuses a closed issue. Tests: refresh's `a_pull_request_whose_issue_is_closed_is_not_asked_for` and reviews' `a_closed_issue_is_read_as_closed_and_its_pull_request_not_asked` (on World, a closed ticket read as closed and not asked for, the same pull request with it open asked). Counts unchanged. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | this PR |
| 2026-11-24 | I4, tehas vendored at 422328ba6 (unsigned, on tehas's refactor/coding-standard-v2), after 196e14d2: ports Decided 116, 119, 120, 122 to 129. Built: `TicketWrites::prepare_one` on GitHub (`prepare_label`): one of tehas's labels read by one question, then made, or its colour and text put back as `labels.tsv` gives them, with nothing sent when it is as the table says; its failure is its own and stops no other mark; a project's own mark, or one no label is, is `Refused(Invalid)` with no request. Tests over replays (a missing label made, a wrong colour put back, a right one sends nothing, a failure refuses only that mark, a server error sent once) and tehas's law `marks::prepare_one_makes_the_mark_held`. The millwright's escalation still marks alone; it moves to `prepare_one` in a follow-up after #1718. Decided 119: the adapter answers `body_edits` and `comment_edits` `Unsupported`, so the provided plurals stand; the test `Cited` in `words.rs` forwards them; law `blueprints::several_edits_are_each_ones` runs. Decided 123: wire's events tests build `Envelope` by `new` and set fields by name, and read `Name::ALL` as a slice. Decided 116: the in-place edit (#1705) already refuses a text cut over this item's wrappers and allows one over a bare marker's words or another item's wrapper; tehas shipped no ports law for it, only its adapter's tests; their bodies now run against industry's `marker_write` too, with the same answers, so nothing differs. Decided 124 to 126: `CodeHost::activity` and `ChangeAsk.activity` answer `Unsupported`, so no activity law applies; siblings come from this project's open changes, each read whole or the read fails. Decided 128: `recent_tags` reads the tagger's date (#1713); the anonymous REST list of tags still gives no time, a named limit. Decided 129: law `code_host::two_suites_runs_of_one_name_are_both_held` over a replay of one App's two suites, `#[ignore]` until #1718 keys checks on the suite. Decided 120 and 122: `kinds` and `Board::as_blockers` answer `Unsupported`. No `factory-api` item changes | #1731 |
| 2026-11-24 | #1729: the audit agent's sandbox test held only with `TMPDIR` outside `/var/lib`, `/home`, `/mnt` and `/root`. The test's clone and home lie in its temporary folder, and bwrap makes the folders above a path it binds, so with `TMPDIR` under one of the four that folder showed the path's first step. The agent now lists each of the four on its own, and the test expects each to be missing or, when the test's folder lies under it, to show that path's next step and nothing else. Test only; `bwrap_args` unchanged | this pull request |
| 2026-11-24 | #1488, the timing tests left after #1636, #1659 and #1727 (the millwright, workshop, workshop-sync and github-client tests are other lanes'): four wizard tests acted after a fixed sleep and assumed the other task had got that far. The checkout's `reads_wait_for_a_refresh_to_end` and `a_try_read_during_a_refresh_is_busy_and_does_not_wait` slept 300 ms against a fake git that slept 1 s; their git now says it started and holds the tree until the test lets it go, the read is polled once while the refresh holds the tree, and the try reads see `Busy` with no clock. The web's `a_press_whose_page_goes_away_still_files_and_frees_the_draft` and `a_draft_being_filed_is_not_discarded` slept 150 ms against a workshop that filed after 500 ms; the workshop now says a filing arrived and answers when the test lets it go. No bound raised. Surveyed and left: wall-clock upper bounds in mcp, net, ticket-text and wizard's memory test (wide margins, each the bound under test), and workshop-sessions' sleeps before a check that nothing more happened (load makes them pass, not fail) | #1732 |
| 2026-11-24 | I4 slice 21 (lane B): industry om on the ports, `Tickets::find_marked` in the adapter, and pi-rukas's handoff read by the adapter; on P3. github-client: `find_marked` is built (`tickets::find_marked_of`), where it answered `Refused(Unsupported)`: the issues carrying the mark, open, closed or both as asked, listed whole by `list_of` (to `ALL_MAX`), then each read whole as its blueprint (`Depth::All`, its body and every comment), kept when a marker of the kind and key stands in either; any read that fails is the answer, never a shorter list. `OM` (`industry.om`) is public, and so is `ports::handoff` (`handoff`, `Handoff`, `names_handoff`): pi-rukas's handoff marker is no port marker, so its reading is industry's own, in the adapter (the lead's ruling). industry: `om::Github` goes; `om::OnPorts` is the tracker, one pass a write as the App's agent (`Actor::Ours(Scope::Agent)`) over the adapter's site of the factory's repository, built in main.rs on the host programs' `Program` (the loop's ledger root). `find` is `find_marked(Mark::Project om, Marker::Project industry:om, fingerprint=<fp>, None)` and, when it finds none, `search(<fp>, Everything, None, 10)` kept to hits carrying `om` (the lead's ruling: a raw-text search beside `find_marked`), the lowest number taken; `open` is `ensure_mark` for each label (name alone) then `file(NewTicket)` with the labels as marks and om's marker beside the text; `raise` is `ensure_mark`, `note` with the marker, then `mark`. `om::marker` gives the `Marker::Project`, which the adapter writes as 1.0 did, so a 1.0 issue is found by it (slice 5b's legacy reading); `text` no longer appends the marker and refuses a text that still holds one (`ports::holds_marker`). millwright: `pulls::cap_of` and `factory::read::park_comment` read the handoff through the adapter. Behaviour changes in contract.md's "om's field reports file through tehas's ports" (om is building, deployed nowhere). Tests: industry tests/it/om.rs on World (filed with labels made and the marker beside the text, an old fingerprint found and not filed again, closed included, the fingerprint's text found when the marker does not read, a quote elsewhere is not the filing, a failed find or search files nothing, a lost filing found on the next pass and never filed twice, an elevation's note, marker and label, the fence kept and the draft's marker escaped, a text that still holds a marker refused); github-client ports::tests::find_marked (a marker in the text or a comment finds its issue, a quoted one and another fingerprint do not; a failed read of one issue is the answer) and `handoff`'s own. Counts, after slice 14 (#1708) merged in: github-rest-paths 94 to 91 and github-calls-split 28 to 24 (industry/src/om.rs to 0), markers 3 to 2 (millwright/src/pulls.rs), om.rs out of markers' `allowed`, all for good. Retired: `om::Github`. The first read's fix pass: `find_marked` keeps a marker only in a body or comment the App's bot wrote (`AccountKind::Ours`, by type and numeric id), unedited or last edited by the bot or by an account of Triage standing or higher (`Identity::standing`, the lead's ruling; an editor GitHub names no permission of is not; om's own looks keep the same rule); it reads at most `FIND_MARKED_MAX` (200) issues, past which it is `Unread(Cut)`, and an issue past `ALL_MAX` comments is vouched for by a body of ours alone, else `Unread(Cut)`. om reads `Identity::me` first, so the bot is known; on a cut it reads the newest updated om issues made since the write began (`Tickets::recent`, 100, less an hour for the clocks) for the marker in a body of ours, and `Unread(Cut)` again when every one of them moved since; the raw-text search keeps a hit only when it carries `om`, is the bot's own text, and holds `tehas-om fingerprint=<fp>` as visible text; an elevation puts its label on before its note; a refused draft is recorded and said once. `Handles::blueprints` is public. Adapter tests over 1.0's literal body (`samples/om-1.0-body.md`): authorship (a stranger's comment or body, another bot, no bot known, edits by a triager and a maintainer kept, by a reader and a stranger who kept the marker not), pages and the closed filter, the bound, the comments' bound. The lead's ruling (b), written as a departure in the I4 step and in docs/architecture.md's R2: the concierge and the wizard keep `anonymous::Anonymous` until 2.1, since GitHub's GraphQL has no anonymous reader and the gate reserve must stay on one transport with the same numbers; slice 23 keeps anonymous.rs and its public items. The millwright glue (`act_as` to `me`, a site per App) follows #1708, which has merged, as the next change. api/surface-1.0.txt is unchanged, and no `factory-api` item changes, so the end-to-end tests are not affected | this PR |
| 2026-11-24 | I4 slice 16, millwright 3: stale, approvals, pulls, overlap, checks and the factory's sweep on tehas's ports (lane B), every one as `Actor::Operator`. github-client: `ports::GhLogin` (the `gh auth token` ask slice 12 left in millwright's `Gh`, bounded and killed past 30 s, once a value, building `operator_site` on an `https://` or local root, `api_root`); `CodeHost::activity` (one GraphQL question of a pull request's newest events, `Window::Last` up to 100, the ports' kinds plus a draft turned ready, an assignment and a cross reference as `Unknown` with who and when; a wider window `Refused(Unsupported)` with no request) and `open_changes`' activity through it; the operator may `edit_change`, `mark_change` and `unmark_change` (`titles`), nothing else on the code host; `Handles::code_host_writes`. queue: `pull::{STATE_MARKS, mark_of, wanted_of}`, the pull state rule on marks, held to the label rule by a test over every set. millwright: `site::Operator` (one operator site per repository for a verb's life, file-issue's places too), `factory_account` (MW_FACTORY_LOGIN read once a verb by `account_by_login`, a `[bot]` login a Bot with an id, else a Person) and `same_account` (id and kind, never login); `pulls::{factorys, keep, stuck, checks_of}` on `open_changes(closing)`, `work_item` of a stuck one's issue and `CodeHost::checks` (runs and statuses; Fail or Cancelled failing, an unknown conclusion unreadable); `stale::read` on `open_work(carrying any of NeedsPerson and Question, last 50 notes and events, open changes)` and `open_changes(author, closing, siblings, activity Last(50))`, the ignored logins as accounts; `approvals::read` on `Blueprints::several` and `Tickets::several`; `overlap::line` on `blueprint`, `open_work` and `open_changes(files 3000)`, one past the files bound failing the read; the factory's `stops`, `queued`, `park` and `chain` (factory/board.rs) on `open_work`, `Tickets::list`, `work_item`, `what_are`, `several`, `changes` and another repository's own operator site, read.rs's readers typed and its Value shim (slice 6's, for the chain) gone. Behaviour changes are in contract.md's new section (lists whole to a bound or failing where 1.x cut silently, touches and the factory's pull requests by account, an unknown check end unreadable, failure words ours). Merged on slices 15 (#1713) and 17 (#1715) and the vendor at 422328ba6 (#1731): millwright's `Gh` and src/github.rs go, so millwright writes no GitHub path, document, call or state word, and its tests no GitHub path; tehas's law `two_suites_runs_of_one_name_are_both_held` runs. Tests on World and Faulty: stale, approvals, overlap, stuck, titles and the sweep, park-evidence and chain; the binary verbs fail closed with nothing listening; the adapter's activity over replays (every failure, each kind, a window refused, open_changes per change) and GhLogin against a `gh` of the test's own. Counts, on the merged base: github-rest-paths 82 to 73, github-graphql 19 to 11, github-calls 54 to 49, github-state-words 24 to 15, gh-token 3 to 2, tests-github-paths 153 to 128, pull-structs 4 to 2, untyped-signatures 456 to 410, untyped-defaults 90 to 80, tests-graphql-text 14 to 11, tests-reach 239 to 238. Retired names added; api/surface-1.0.txt unchanged; no `factory-api` item or tehas argument changes, so the end-to-end tests are not affected. Fix pass (the lead's first read): every bot is resolved by its full `<slug>[bot]` login and compared by id, never folded to the slug first (millwright's `factory_account` and `--ignore`, and slice 14's run.rs for a factory with an App of its own), an organisation of the App's slug never answering; `--ignore` says a login with no account; stuck and titles ask the factory's pull requests by author; the checks read every run (`filter=all`, the live recording of checks taken again) and keep the newest of each App, check suite and name, the ports' law (Decided 129); the operator's `edit_change` takes a title alone; `api_root` reads the host from the authority, a user part refused; a pull request gone before its activity is read is left out | #1718 |
| 2026-11-24 | #1462, part 1: the two credential writers keep a `.previous` copy. `creds::write` keeps the previous layer at `<layer>.previous` before it encrypts, as `set` and `unset` do (`replace`), so the GitHub App setup (`github_setup::write_layer`) and `industry init` (the settings phase) get it; they pass their `say` to it, so where the copy is and how to read it and put it back reach their output; its encryption is the private `encrypt`. It probes the layer again; a probe that could not run, or a copy that fails, stops the write, and an encrypt that fails after the copy names it. Tests: host_creds `a_direct_write_keeps_the_previous_layer_first` (with its messages), `a_direct_write_of_a_new_layer_keeps_nothing`, `a_direct_write_stops_when_the_copy_or_the_probe_fails`, `a_direct_write_that_fails_after_the_copy_names_it`; host_settings `the_secrets_init_writes_keep_the_previous_layer_first`. Part 2 (the probes in create.rs and settings_phase.rs) stays open on the issue. No count moves | #1728 |
| 2026-11-24 | I4 slice 20a (lane A), the workshop's sign-in and tokens on tehas's identity port, on P3, by the lead's rulings (one sign-in site per web origin that starts a sign-in, all on the workshop's one `Program`; workshop-auth stays pure; the patrol's public targets read anonymously). github-client: `Identity::sign_in_link` builds GitHub's authorize link from a site's `SignInClient` (web root, client id and secret, callback) and `signed_in` is built: the code traded at the web root (the secret in the body alone, the code, the secret and the token scrubbed from a recording) and the account read with the token; `Program::person_site`; `WORKSHOP_SIGN_IN` and the new `WORKSHOP_TOKENS` public; `Client::narrowed_token` goes. workshop-auth: `SignIn` and `Exchange` go; `Auth::start` takes the caller's link, `Auth::finish` hands back the checked code. workshop: `/auth/signin` and `/auth/callback` go through the sign-in sites in `ports::blocking`, the person's token held in `People` under their key; main.rs builds the `Program`, the sign-in sites, the ticket pages' sites on it, and reads the App's login with `Identity::me`; the wizard's read token is `token(Scope::Read)` on the factory's site. workshop-sync: `GitHubSignIn`, `Gh::login`, `read_token`, `user_token`, `user_login` and `wizard_permissions` go; pi's token is `token_over(Scope::Agent)`, the settings pull's `token(Scope::Files)`, the patrol's `token_over(Scope::Files)` over its targets in the grant (`patrol_grant`), a target outside it read as `Actor::Anonymous` (`CodeHost::facts`): public, cloned with no token; private, `Forbidden`, said once with the remedy. contract.md's "Changed in 2.0" has the entry; retired.names takes the removed names; `github-rest-paths` 73 to 71 and `github-calls` 49 to 48 (merged on slice 16's), `github-statuses` 31 to 29, `fake-github-shapes` 30 to 31 (the fake answers the App's bot account that `Identity::me` reads, written down to go at slice 23); no surface or factory-api change | v2/i4-slice-20a |
