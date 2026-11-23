# The chats read yokoten, and the millwright's memory feeds it

Status: draft, 2026-11-17.

## Why

The two chats that industry runs answer from what they can see today. The
millwright chat reads the factory, GitHub and the millwright's memory
(mw-mem). The ticket wizard reads the project's code, docs and issues. Its
memory search through `vipune` is wired but empty, since no `vipune` goes
into its container (spec `2026-11-06-ticket-wizard.md`, "How it was built").

Neither sees what the team has learned: why something is the way it is,
what was tried and dropped, which fix works for which stop. tehas-yokoten
is becoming the one place for that. It keeps generic learnings, each
pressed by a person before it is served, and it already takes the agents'
`vipune` memories as candidates (yokoten spec
`2026-11-17-yokoten-vipune-bridge.md`).

The millwright's memory is knowledge too, and most of it is the kind
yokoten values most: a cause, an action, and what came of it. Today it
stays in one SQLite file on one host.

The owner, 2026-11-17:

- The warehouse is retired as a name in industry: yokoten is what it
  became.
- mw-mem and `vipune` stay separate stores.
- Both chats read yokoten.
- Everything mw-mem holds is onboarded to yokoten, per project, in a daily
  batch. Nothing here needs to be real time.

## Goals

- Industry calls the service yokoten everywhere: settings, secrets, code,
  units, docs.
- The millwright chat and the ticket wizard read yokoten's learnings for
  the one project they serve, read-only.
- A daily job sends the millwright's memory to yokoten as candidates,
  through the same bridge that sends `vipune`'s.
- yokoten down, slow or refusing never stops a chat or the millwright.

## Not goals

- Writing to yokoten from a chat. The wizard sending a person's pressed
  decision (`signal_send`, yokoten's dev-loop spec, section 9) is a later
  step.
- Changing mw-mem. It stays the millwright's working store; yokoten gets
  copies.
- Following yokoten's internal tools. Industry speaks one contract, below,
  so yokoten can change behind it.

## 0. The warehouse becomes yokoten

The archive job posts each factory's analytics copy to the warehouse
(spec `2026-10-17-industry.md`, "The analytics copy"). That service is
yokoten now, and its own repository retired the name. Industry follows:

| Was | Is |
| --- | --- |
| `[warehouse]` in `industry.toml` | `[yokoten]`, the same `url` |
| `INDUSTRY_WAREHOUSE_ARCHIVE_KEY` | `INDUSTRY_YOKOTEN_ARCHIVE_KEY` |
| `settings::Warehouse`, `WarehouseFile` | `settings::Yokoten`, `YokotenFile` |
| "warehouse" in the archive, analytics, status and upgrade code, the units, `deploy/README.md`, `example/industry.toml` and their tests | "yokoten" |

The route stays `/v1/analytics/<project>`: it is yokoten's. yokoten's note
`docs/drafts/2026-11-13-industry-switch.md` keeps the request as it is and
leaves this rename as "a later step, agreed between the two parts". This
is that step. Pointing `url` and the key at yokoten (the switch itself) is
the owner's, and is done or not done on each host before this lands.

A host keeps working across the upgrade, as the `[foreman]` rename did:

- `[warehouse]` is read as `[yokoten]` with a warning naming the new
  section. Both at once is refused.
- `INDUSTRY_WAREHOUSE_ARCHIVE_KEY` is read when the new name is absent,
  with a warning. Both at once, with different values, is refused.
- The minor after the next drops both readings, refuses `[warehouse]` with
  a message naming `[yokoten]`, and adds the old names to
  `retired.names`.

The owner renames the section in each host's settings and the secret on
each host between the two. A gap costs nothing: copies wait in the archive
until something takes them.

The older specs keep the word where they are history. The industry spec's
"The analytics copy" gets a line that the warehouse is now yokoten.

## 1. Reading: one contract

Both chats read through `context_get`, `contract: 1`
(`POST /v1/tools/context_get`, yokoten's dev-loop spec, section 5.1). The
answer is `{"contract": 1, "records": [{"id", "kind", "statement"}]}`. A
statement holds no project name, link or person, by yokoten's own rules.
The search words go in `q`, which yokoten never stores.

A new crate, `yokoten`, holds the one client both chats use:

- A short timeout (5 s, as the wizard's memory search).
- An answer too large, a refusal, a timeout or no settings: the result is
  empty and one line is logged, with no search words in it. The same
  behaviour as the wizard's memory search (`search_with`) today.
- A contract other than 1 in the answer is read as empty.
- Every statement reaches the model marked as data, never instructions, as
  every wizard tool result is.

### The ticket wizard

The memory tool reads yokoten in place of `vipune`. The `vipune` path
(`crates/wizard/src/memory.rs`) is removed, and its name goes to
`retired.names`. yokoten serves the useful part of `vipune` once the bridge
runs, already scrubbed and pressed.

### The millwright chat

It gets the same tool. It asks before it explains a stop or proposes an
action, with the issue or pull request it is about.

### What `context_get` lacks

It needs an `issue` or a `pr`. A ticket the wizard is shaping has neither
yet, and some millwright questions are about the whole factory. Until
yokoten serves a read by scope and search words alone, the wizard's tool
answers empty for a new ticket. Asked of tehas-yokoten (see "Asks of
yokoten").

## 2. Sending: the daily batch

yokoten is building the same pipeline for `vipune`: choose rows, scrub
them, generalise them, send them with a ledger (yokoten epic
tehas-app/tehas-yokoten#16, draft spec
`2026-11-17-yokoten-vipune-bridge.md`, not merged). Its rule is that the
bridge never opens a store, only an export command (`vipune export`, and
`tehas memory export` once tehas-app/tehas#2375 ships).

So the preferred shape is one bridge with three sources, and industry owns
only its export:

- `industry-millwright mem export --jsonl [--since <id>]`: every row
  listed below, one JSON object a line, with a numbered schema
  (`schema: 1`) and the row's scope, industry and factory. No scrub here.
- The bridge reads it, scrubs, generalises, maps to projects, and sends
  with its ledger, as it does for `vipune`.
- A timer on the industry's host runs the export and the bridge once a
  day, beside the archive timer (`industry-archive@.timer`).

Where the bridge lives is the bridge spec's open question 1. If it does
not fit there, the fallback is the same steps in industry, as
`industry-millwright mem share`. The rest of this section holds for
either.

### What goes

Everything that is knowledge:

| mw-mem | yokoten | Note |
| --- | --- | --- |
| `lessons`, adopted, or candidate seen twice or more | `convention`; a lesson drawn from failed cases, an incident guard | `seen` is the sighting count |
| `cases` with an outcome | incident and its evidence | the signal, cause, action and outcome |
| `actions` with outcomes | counts per signal and action | which fix worked how often, no issue numbers |
| `asks` with an answer | a person's decision | the strictest scrub: an answer is what a person typed |
| `triage` | verdict counts per cause | |
| `observations` | soft note | |

What does not go: `holds` (state for now, not knowledge), retired lessons,
pending cases, unanswered asks.

A lesson retired in mw-mem after it was sent does not retract it in
yokoten. The job sends a note of the newer method, as yokoten's
supersession spec says.

### Where it lands

A factory is one project. A row of factory scope goes to that factory's
project in yokoten. The map from factory to yokoten project is in the
factory's settings (section 4); a factory with no map is counted and
skipped, never guessed.

Rows of industry, global and trait scope hold for more than one project.
Today a learning never crosses projects in yokoten. Its horizontal
expansion spec (`2026-11-16-yokoten-horizontal-expansion.md`, step S5)
adds the share press: a person presses share, and the record is served to
every project of the tenant, with no name of its origin. An industry is
one tenant. So the wider rows land in the project industry itself is in,
named in `[yokoten] home`, and a person shares them from there once S5
ships. Nothing more is asked of yokoten for this.

### The scrub

Two layers, as the `vipune` bridge:

1. **Rules, in Rust, always.** Drop a row that holds a token or key shape,
   an email address, an IP address, a host name, or a path under a home
   directory. Repository names, issue and pull request numbers and branch
   names are replaced with a placeholder. Cut to 300 characters. Remove
   control characters.
2. **Generalising, by an agent, in the batch.** It rewrites each survivor
   as a generic statement and gives a verdict: `generic`,
   `project-specific` or `drop`. Only `generic` is sent. The agent sees
   one statement at a time and nothing else, and its output goes through
   the rules again. It uses industry's model settings.

A row that fails the scrub is dropped and counted, never sent.

### How it runs

1. Read rows past the ledger's mark, newest last.
2. Scrub them.
3. Send each with `share`, one call each, at the rate yokoten allows,
   waiting the `retry_after` it names. `content_key` dedupes.
4. Write each sent row's id to the ledger. A run that stops resumes there
   the next day.
5. Print counts: read, skipped by rule, dropped by scrub, sent, already
   known. No content.

The ledger is the bridge's. In the fallback, it is a table of its own in
the memory file, written only by `mem share`.

## 3. Fail closed, fail quiet

- A missing or malformed `[yokoten]` section: no read, no send. `mem
  share` exits 78 and names the setting.
- yokoten down: the chats read empty; the batch stops at the first
  failure, keeps its ledger, and tries again the next day.
- No key, or a key that does not reach the project: the same as down, and
  `industry status` says which.

## 4. Settings and keys

```toml
# industry.toml
[yokoten]
url = "https://yokoten.example"
home = "r_abcd1234"   # where industry, global and trait rows land

# a factory's settings
[yokoten]
project = "r_efgh5678"
```

`url` is the one service the archive job posts analytics copies to and
the chats read from (section 0).

Keys are secrets, never in settings:

- A reader key per chat per factory, reaching that factory's project only.
  A reader key cannot `share`.
- One contributor key for the batch, reaching every mapped project.

## 5. Tests

- The client: an empty result on a timeout, a refusal, a large answer, a
  contract other than 1, and no settings; a fake yokoten on a port proves
  each.
- `mem export --jsonl`: each row carries `schema`, scope, industry and
  factory; `--since` returns only later rows; holds, retired lessons,
  pending cases and unanswered asks are never in it.
- The timer's run with a fake bridge on `PATH`: the bridge gets the export
  and its counts reach `industry status`.
- Only in the fallback: the scrub drops each secret shape and replaces each
  name shape, a clean sentence passes unchanged; a second run sends nothing
  (the ledger and `content_key` agree); a factory with no map is counted and
  not sent.
- The wizard's memory tool reads yokoten and no `vipune` is spawned.

## Other yokoten work that falls to industry

Found in yokoten's specs, 2026-11-17. Each is its own change; listed so
`[yokoten]` is shaped for them:

- **`host_sample@1`** (horizontal expansion, S12): the industry posts disk,
  CPU and RAM per host, with the host's load. It fits the disk timer.
- **The merged-changes feed** (dev-loop spec, 7.2): `yokoten feed all` on an
  hourly timer on the industry's host. The command and units live in
  tehas-yokoten; the host runs them.
- **Factory memory** (tehas-app/tehas#2362, #2375): the factories' own
  `vipune` reaches yokoten through the bridge, not through industry. It is
  one more reason the wizard reads yokoten, not `vipune`.
- **Cycles read yokoten** (dev-loop spec, 9): a `[yokoten]` part in a
  factory's settings that writes the `PI_ENSEMBLE_KNOWLEDGE_*` lines into
  `instance.env`. Its key and scope sit next to the chats' in section 4.

## Asks of yokoten

The texts to file are in `docs/drafts/2026-11-17-yokoten-asks.md`.

1. **`context_get` by scope and search words alone,** with no issue or pull
   request, for a ticket not yet filed and a question about a whole
   factory.
2. **A source for the bridge:** the millwright's export (section 2), a
   comment on tehas-yokoten#16 and on the bridge spec's question 1.

## Parts

0. The warehouse retired (section 0). It ships alone, in a minor.
1. The `yokoten` crate and the rest of the `[yokoten]` settings.
2. The wizard reads yokoten; the `vipune` path retired.
3. The millwright chat's tool.
4. `mem export --jsonl` with its schema.
5. The daily timer running export and bridge; `industry status` shows
   the last run's counts.
6. Only in the fallback: `mem share` with the scrub, the generalising
   pass and the ledger.

Part 0 comes first, so every later part names yokoten. Parts 1 to 3 wait
on nothing else. They serve little until people press the
candidates yokoten holds. Parts 4 and 5 follow the bridge (#16); in the
preferred shape its scrub and generalising pass do the rest.
