# The plugin page: industry's list, the per-factory page, and the grants record

Status: specified, not delivered, 2026-12-07. Part 5 of plugin spec 1.10,
rewritten for plugin spec v2. Part of #2256, the industry's half of the
plugin platform, and the first of its plugin-page track: #1758 (the
list), #1759 (the page) and #1760 (the record and the push) build from
this page.

Changed on 2026-12-23 (#3232): the settings hold a person's yes, in place
of the record store. A `[[plugin]]` entry gains `version`, `grants` and
`factories`, and the push reads what is on, and with which grants, from
the entry. "The record" below, and what the other parts say of it, is set
aside and not built. Handing a code approval to a factory goes with it.

The sources:

- plugin spec v2, `docs/specs/2026-11-25-plugins-2.0.0-operator.md` in
  tehas-factory (revision 13) with its floating and history files: one
  operator per factory, no plugin image and no base image.
- plugin spec 1.10, `docs/specs/2026-11-23-plugins-management.md` in
  tehas. Its parts 1 and 4 stand (the cap, what industry reads); its
  part 2, the off list, is not used, as a factory's settings name its own
  plugins (#3224); its part 3, the shared base image, is replaced by
  plugin spec v2; its part 5 is this page, moved here as that part said
  it would when industry wrote it.
- the owner's decisions in 1.10 (2026-11-23) and the plugins lead's
  five decisions of 2026-11-24 with their "Later answers", the ones
  this page cites by number.
- the 2.1 readiness plan, "Plugin management".

Nothing here is built, and nothing here is a promise. Plugins stay off
in 2.0 and the owner has promised no plugin surface; what the contract
holds while that is true is in `docs/specs/2026-11-24-plugin-delivery.md`
and `docs/contract.md`, "What is building". The event and phase words
follow the factory's: #1755 rides the messaging base (#2177) and the
factory's outbox event shape (tehas-factory#3167). This page names no
event and no phase word. #1761 is the cluster's one public code API
change and nothing here runs ahead of it.

## What changes with spec v2

- **One operator per factory, no images.** A plugin is JS and wasm
  files that the factory's operator runs. There is no plugin image, no
  shared base image and no build by the factory: the plugin's builder
  commits `dist/` at the pin and the factory deploys `dist/` and
  nothing else (plugin spec v2, part 2 of the floating file). Part 5's
  base-image lines, and every review line about base images, are gone.
- **Nothing runs until `dist/` is vetted.** A new or moved pin is
  fetched, checked and held as pending. It runs, serves and offers
  nothing until approved: automatically for our own plugins through the
  signed list (part 4), by a person for everyone else (part 3). An
  approved third-party commit runs only the bytes whose hash was
  approved.
- **Turning a plugin on is one click** and, for one of our vetted
  plugins, gives it the grants of its vetted entry (decision 28),
  except the grants on a person's path (see "Approvals").
- **A plugin carries its own version line and its needs** (revision
  13, 2.2): `version`, and `requires` naming the parts it needs at
  their `<major>.<minor>`. The check fails closed: the factory checks
  its own part, industry checks its own and each annex's. An unmet need
  leaves the plugin off with the reason said.
- **Where part 5 kept a factory's on words in its `factory.toml`,**
  the page and its record keep them now ("What each factory runs").
  One owner for each piece of state.

## The words

| Word | Meaning |
| --- | --- |
| the available list | the plugins industry offers, in `industry.toml` |
| the signed list | the vetted list of tehas-plugins, signed by its pipeline (plugin spec v2, part 4) |
| a vetted entry | a commit of one of our plugins that the signed list vouches for |
| a pin | the full commit of a plugin's repository that the list names |
| the ceiling | the most a plugin may be granted, in the review's grant words, with a maximum where a word takes a number |
| the record | the only-added history of each person's yes, and of the carries that move it, kept per factory |
| an approval | a person's yes bound to one commit and, for third-party code, to its `dist/` hash |
| a carry | a record that moves granted words or origins to a moved pin's new commit, never more than were given |
| off | listed and vetted, yet nothing of it runs |

State and run words are the factory's: the page shows what the
factory's command reports, and industry adds no state word of its own
(the rule the events page keeps for event names).

## The available list (#1758)

The plugins industry offers are in `industry.toml`:

```toml
[[plugin]]
name = "review"
repo = "https://github.com/tehas-app/tehas-plugin-review"
commit = "<the full 40-hex commit>"
ceiling = "view menu history record keep model:2000000"
```

| Key | Rule |
| --- | --- |
| `name` | the manifest's rule: a letter, then up to 11 letters or digits; unique in the list |
| `repo` | `https://`, no user, password, query or fragment, and no empty, `.` or `..` part; one slash at the end may stay |
| `commit` | a full 40-hex commit. v2 pins full commits always; a moved tag is refused where a tag and a pin are compared |
| `ceiling` | grant words of the manifest at `commit`, each word as `tehas plugin review` prints it for that commit, and a number at most where a word takes one. It never asks a word the manifest does not, and never more than the vetted entry of that commit names. Empty for a plugin that asks for nothing |

- The list's pull request is the person's review of what is offered
  and of its ceiling. The page's record is the person's yes for what
  runs where ("The record").
- Adding a plugin to the list turns it on nowhere: it reaches no
  factory until it is on for one (#3224).
- Moving a pin is a pull request of its own, as any settings change.
  What it does on each factory follows from the record and the
  factory's own growth rule ("Growth waits for the admin" below).
- The settings load reads only the file. It fetches nothing. A
  malformed entry stops every command before it touches a machine, a
  cluster or GitHub (rule 2), naming the entry and the key, never a
  value.
- Ours or third-party. A plugin whose `repo` is in the accepted signed
  list is one of ours: its pins move with vetted entries and its
  grants come with the click. Every other is third-party: it never has
  list trust, and adding one is the admin's act and the admin's risk
  (decision 21).

## What each factory runs (#1759, #1760)

The state of one factory's plugins is the page's, and lives in
industry's store as records: which plugins are on, which grants were
given, which `dist/` was approved, which origin was named. No plugin
word goes into a `factory.toml`: the record is the one owner, and the
pushed lines are generated from list and record. A hand-written
`TEHAS_PLUGINS` line in a factory's `instance.env` is refused by the
settings check: the 1.x record (`docs/specs/2026-11-21-tehas-plugins-v1.md`)
let a person write the lines; the page takes that over, and its record
is the review.

Industry writes, as it writes every setting, through `factory create`
and `factory upgrade`:

- `TEHAS_PLUGINS`: the plugins that are on for that factory (#3224). A
  factory's settings name its own plugins. With none on, no plugin line is
  written. One that is turned off is out of the line at the next push, and
  the factory's next `tehas update` removes its files, its view and its
  menu entry.
- `TEHAS_PLUGIN_GRANTS_<NAME>`, for each plugin whose grants are on
  the record: the commit, then the words of the grant record in force
  at that commit ("In force" under "The record" below).
- `TEHAS_PLUGIN_ORIGINS_<NAME>`, for each plugin with an origin on the
  record: the origins of the origin record in force at the commit the
  grants line names, space separated (plugin spec v2, 5.1). With no
  origin record the line is not written, and the factory's own rule
  holds: one of our plugins has its vetted origins and a third-party
  plugin has none. For an adapter the factory takes only a subset of
  its vetted origins, so the page offers only those.

A code approval is not a line: the factory keeps it in its own store
(plugin spec v2, part 3). Industry hands each one over with the gate's
`factory plugin-approve` word, which runs the factory's approval
command with the commit, the `dist/` hash and the account id of the
code record. The factory checks the hash itself against the bytes it
fetched and keeps the commit pending if they differ. A third-party
commit stays pending on a factory until that word has run for it
there, so the approval goes over before the lines that turn the plugin
on.

`industry settings check` refuses, before anything is pushed:

- more plugins on than the factory's `TEHAS_PLUGINS_MAX` (a positive whole
  number of at most 9 digits, 42 when unset, refused for the factory's
  own reasons); the page warns before it pushes too, so the cap comes as
  no surprise;
- a word over the ceiling, or a number over it;
- a pin the accepted signed list marks refused or revoked;
- a third-party plugin on with no code approval for that exact commit
  and `dist/` hash;
- a grant word the manifest at the pin does not ask.

The factory checks every grant itself at load and again on every
install, enable and pin move; industry's check sits on top and never
replaces it.

### When a pin moves

**Growth waits for the admin** (plugin spec v2, part 4). A moved pin
compares the complete effective privileges, never the manifest text,
and what is added or widened waits for the admin: the factory keeps
running its last fitting commit, the page shows the review's `changes`
and asks each factory again. A narrower commit runs at once, and the
factory keeps the grants it gave. On a managed factory the record
carries them, by one rule:

- **No growth: a carry.** For each factory, industry adds at the new
  commit one carry of the grant record in force at the old one and one
  of the origin record in force there ("In force" below), and nothing
  else. A carry's words are the words of the record it copies that the
  new commit still asks, never one more, and its `from` names that
  record. The grants and origins lines then name the new commit and
  trace to the carry records, so the plugin runs at once with what the
  person gave, narrowed to what is asked.
- **Growth: no carry yet.** The lines keep naming the old commit, so the
  factory keeps running it. The admin's yes to what was added or
  widened is a new grant or origin record at the new commit, and like
  every such record it holds the whole set: the words of the record in
  force at the old commit that the new commit still asks, with what the
  admin gave. For the set the admin's yes does not touch, industry adds
  the carry, and the lines move to the new commit. The admin declining
  adds nothing, and the old commit keeps running.
- **Third-party: the code first.** For a third-party plugin a carry is
  written only after the person's code approval at the new commit,
  because nothing of that commit runs before it.

A carry is not a grant: it gives nothing the record did not hold and
narrows what it moves, so industry still never grants on its own. Its
`who` is industry's, never a person's, and the page shows it as carried
from the record it names.

## Approvals, a person's act

- **Ours.** Turning a vetted plugin on is one click that gives the
  vetted entry's grants (decision 28), except the grants that hold or
  act on a person's path: `hook:before:<event>=<policy>` (the policy is
  the admin's word, and a gate grant with no policy is refused),
  `phase:<id>`, `answer:<kind>`, `issue:advisory` (waiting for the
  owner's OK, decided in guard's pull request), and `device:<feature>`
  (reserved). The click never gives one of these. The page lists them
  apart as "needs your grant" and each needs the person's own grant
  there.
- **Origins.** A manifest's origins are a request. Each one is granted
  only by the person's approval by name at turn-on (plugin spec v2,
  5.1).
- **Third-party.** A person approves the code before any of it runs.
  `tehas plugin review` shows the grants, all of `dist/` or the diff
  since the last approved commit, each verified library with its
  upstream, each module's facts marked as compiled code nobody reads,
  and a link to `src/` (plugin spec v2, part 3). The approval binds the
  commit and the `dist/` hash; bytes that do not hash to what was
  approved are refused, so what was vetted is what runs. Then each
  grant is its own person's yes.
- **Who may act** is 2.0's one rule (the `role_name` first, and a
  custom role is never write). The shell's sign-in carries it (epic
  #2107).
- Industry never grants on its own and never widens a grant when it
  moves a pin. A grant written for another commit grants nothing, as
  the factory's own rule says, so a pin move carries what was given by
  a carry record ("When a pin moves"), never by an unrecorded line. A
  vetted auto-approval is recorded by the list, with its serial and
  signature, and is not a person's act.

## The record (#1760)

One store, in industry's own state, only added to. Each record:

| Field | What it holds |
| --- | --- |
| id | the record's own number, never reused |
| factory, plugin | the pair the yes covers |
| kind | code, grant, origin, carry, on, or off |
| commit | the commit the yes is for |
| `dist/` hash | a code approval only, and then required |
| words | the grant words or the origins the yes covers; for a carry, the words it carries |
| from | a carry only, and then required: the id of the grant, origin or carry record it carries |
| who | the person's account id, never the login; or the list, with its serial and signature, for a vetted auto-approval; or industry, for a carry |
| when | the time |

**In force.** For each factory, plugin and commit the record keeps two
sets: the grant words and the origins. A grant record holds the whole
grant set for its commit and an origin record the whole origin set; a
carry holds the whole set of one kind, found by following its `from`
back, through any carries it names, to the first grant or origin
record. Of the records that hold one set at one commit, the newest,
the one with the highest id, is in force, and its words are that set;
older records at that commit count for nothing, and records never add
up. This is the only meaning of "in force" in this spec. Taking a
grant word or an origin back is a newer record of the same kind at
that commit with fewer words, and a carry copies only the record in
force, narrowed, so a word the admin took back never moves to a new
commit. While a move waits (the admin's yes record sits at the new
commit and the lines still name the old one, "When a pin moves"),
taking a word back is written as a newer record at both commits, the
set in force at each less that word, so the newest record at a commit
stays the one rule and the yes never brings the word back when the
lines move; a set with no record at the new commit yet gets none
there, and its carry later copies the old commit's newer record.

Records are only added: a withdrawal is a newer record, as "In force"
says, and a person's approval is never removed (1.10). Every line
industry pushes, and every approval it hands over, traces to a record,
and a line with no record is never written. The store is internal.

## The signed list: industry fetches and pushes

- Industry fetches the list and its signature at its start and every
  15 minutes, and keeps its accepted copy: the list's digest, its
  `serial` and `expires`, and every revocation it has ever accepted.
  The rules are the factory's (plugin spec v2, 4.1); industry holds a
  copy for its factories and the page, not a second rule.
- A candidate is accepted only when it parses, its signature and
  certificate match the identity the factory's release names in
  `api/plugins-signers`, and its serial is not lower than the accepted
  one. A candidate that fails changes nothing, is never forwarded to a
  factory, and `industry status` warns with the failed check named.
- An expired list holds for what is already approved, turns off the
  auto-approval of new commits, and warns. A list not refreshed for 4
  hours is stale: warn with its age, keep running the accepted state.
  A stale or expired list never holds a running plugin by its age
  alone.
- Revocations merge into the accepted set and are never dropped, even
  when a later list forgets a row. A revoked commit is remembered, and
  a managing system's push of a revoked list goes out at once.
- **The push.** The accepted list and its signature ride to each
  managed factory before its plugin lines. A new serial or a new
  revocation pushes at once: the gate's `factory plugin-list` word
  hands the candidate file to the factory's own accept path, which
  checks the signature again itself (4.1: a list a managing system
  pushes is checked and accepted at once). Industry is a carrier, never
  a trust anchor. Only a factory whose words list `plugin-list` has
  that accept path; the word is not needed, so a managed factory may
  lack it, and such a factory is handed no list ("What industry reads
  from a factory").
- So a revoked commit stops getting new runs on a managed factory
  within 15 minutes of industry's fetch, with no update, the same bound
  the factory's own fetch carries (plugin spec v2, 4.1).
- The factory owns its accepted state; `tehas plugin --json` shows each
  active commit, the accepted serial and any hold reason, and the page
  reads those back instead of keeping its own.
- A standalone factory fetches its own list, as plugin spec v2 says.
  Nothing here takes that away: work without an industry and factories
  industry does not manage keep working through 2.x (the owner's Q5
  line).

## What industry reads from a factory

The gate's words are industry's own, internal, and each runs one
factory command as the factory's user; industry never reads a
factory's files.

| Word | Runs | Gives |
| --- | --- | --- |
| `factory plugin` | `tehas plugin --json` | each plugin: its pin, the grants at the pin, its state, `off`, `runs` (the five newest rows: kind, trigger, start, end, end status), the fetch word, the active commit, the accepted serial and the reason of any hold |
| `factory plugin-review <name> [<commit>]` | `tehas plugin review <name> [<commit>] --json` | what the commit asks in plain words, what changed since the pin, and the grants line to write |
| `factory plugin-review <url>@<commit>` | the same command with a url and a commit | the same object, `pin` null, for a plugin not listed yet: the page's look before the list grows |

The gate also has one write word, `factory plugin-approve <name>
<commit>`, which runs the factory's approval command with the `dist/`
hash and the account id of the code record ("What each factory runs").

Never a log. The reads are held to the v2 schemas only:
`vendor/tehas/api/plugin.schema.json` and `plugin-review.schema.json`
with their samples, as the factory's release of plugin spec v2 ships
them, taken with `cargo xtask tehas pull`. They replace the 1.x schemas
whole: the image, `bases`, `manifest_sha256`, the build states and the
cap of four items are gone, and the build reads nothing of the 1.x
shape. The 1.x copy vendored today is no shape to build against; #1758
to #1760 read only once the vendored kit carries the v2 schemas (item 6
of "What industry needs from the factory").

Version gaps are settled by feature words. The two plugin words are in
neither `factory_api::NEEDED` nor `OPTIONAL` but in a list of their own,
`factory_api::PLUGIN_WORDS`, as no released factory sends them yet:
`plugin-fleet`, the release that reads `TEHAS_PLUGINS_MAX`,
`TEHAS_PLUGINS_OFF` and `TEHAS_PLUGIN_ORIGINS_<NAME>`, reports `off` and
`runs`, and takes approvals; and `plugin-list`, its accept path for a
pushed list. A factory that lacks them is managed as any other: the
push writes it no plugin line, the gate hands it no plugin approval,
and it is handed no list. The push (install, upgrade and the config
check) is held to the vendored kit's `api/features.txt`
(`factory_api::kit_words`), not to the live factory's `tehas api`, so
no factory gets a plugin line until industry vendors a kit whose
words list `plugin-fleet`; the approval word reads the live factory's
`tehas api`. There is no other path for an older factory:
no line held back for it, and no list left to its own update. Findings and data stay on the
factory: the page shows what a plugin did, never what it found.

## The page (#1759)

A Plugins tab on each factory's page in the shell, beside its other
tabs; the route and every read behind it are internal, as the
workshop's words are. The page reads through the words above and the
record, and every control is a person's act, one record, and a push.

For each plugin it shows: the label and the plugin's own version; its
needs and whether they are met; the pin; on or off; the state as the
factory reports it, with any hold reason and the fetch word; its
grants in the review's words, the "needs your grant" ones listed
apart; its last five runs; its vetted entry, with state, serial and
blessed mark; and the record of approvals, with the account id and the
time. Against all of it stands the list's ceiling, so what is given can
be read beside what may be given.

The controls:

- turn a plugin on or off (the click gives ours their vetted grants,
  never the person's-path ones);
- approve a third-party commit's `dist/` at its hash, give each grant
  word, and name each origin;
- move a pin only to what the list names. A pin move is first the
  list's pull request, and the page then asks each factory again,
  because a widening waits for the admin.

A plugin's own views are not run here: the shell frames them (#2100,
#2227). The page only names the views the manifest declares.

## The shapes it must admit

The owner's Q1 and Q2 lines (2026-12-07) shape everything on this
page:

- **Shapes now, features later.** The read shapes admit the factory's
  later minors. A run row may later carry the factory's work order id
  (tehas-factory#4289, #4290); the status reads may carry the harness
  (tehas-factory#4241) and the runner's commands (tehas-factory#4210);
  the outbox event shape (tehas-factory#3167) is #1755's to follow on
  the messaging base. The v2 schemas admit them by their shape: each
  read row and each top object is open, so a field a later minor adds
  is valid against the vendored schema of the release before it. The
  fields known now come into the v2 schema now, as optional fields: the
  run row's work order id first. Industry reads the fields the vendored
  schema names, never renames a word, and passes over a field it does
  not know without refusing the read; its tests read the vendored
  samples whole and one sample with a field added. Nothing that is now
  required may come from a later minor: work without a work order, and
  a factory with no industry, keep working (Q5).
- **Add-only after the final.** The plugin surface, the pushed lines
  with their rules, the record's fields and the read shapes are
  add-only through 2.x after the 2.1.0 final (Q2). They must be right
  at the rc. That is why the record keeps the whole granted words and
  never a shorthand, why a grants line names its commit, why a carry
  names the record it carries, and why a new
  field must come to the vendored schema first and be read before
  industry relies on it. In the alphas the shapes still move: the
  owner's decision of 2026-12-07 replaces add-only against 2.0.x with
  a working upgrade path to the rc set.

## Fail closed

| What | When | What happens |
| --- | --- | --- |
| A malformed `[[plugin]]` entry | settings load | every command stops, naming the entry and the key, never a value (rule 2) |
| More plugins on than the factory's `TEHAS_PLUGINS_MAX`; a word or number over the ceiling; a refused or revoked pin; a third-party plugin on with no approval at the exact bytes | `industry settings check`, before the push | the push stops, naming the factory and the reason; the page shows the same reason |
| A candidate list that fails its checks | fetch | the accepted state is unchanged, nothing is forwarded, and `industry status` warns naming the check |
| A revoked pin | the check, and the factory's own rule | the push refuses; the page says revoked with the list's reason |
| The vendored kit's words, or a factory's `tehas api`, lack `plugin-fleet` or `plugin-list` | the push (held to the kit's `api/features.txt`) and the gate (reading the live `tehas api`) | managed: without `plugin-fleet` in the kit's words the push writes no plugin line, and without it in the factory's `tehas api` the gate refuses the approval naming the word; without `plugin-list` no list is handed over |
| A third-party commit the factory has not taken an approval for | `factory plugin-approve`, and the factory's own rule | the commit stays pending there and the page says so; the lines that turn it on wait |
| An unmet `requires` of industry or an annex | the check | the plugin stays off with the reason, shown on the page |

Nothing is given a wider set of plugins, pins or grants than the list
and the record name.

## Privacy

- The record holds the account id, never the login. The page and
  `industry status` show names a person approved: plugins, pins, grant
  words. No one's sign-in details are kept beside them.
- No secret is on the page, in the record, in a pushed line, a command
  line or a log. A private plugin repository fetches with the lent read
  token of the factory host, `TEHAS_PLUGIN_FETCH_TOKEN_FILE`, outside
  the instance directory and read only at fetch time (decision 29);
  industry may provision it when it provisions the host and never reads
  it back. Until that is settled, the list names public repositories
  (open point 1).
- A run is a row of kind, trigger, times and result: never a log line,
  never a plugin's finding.

## What industry needs from the factory

These are the factory's to build (plugin spec v2 and its issues);
industry adapts at its port and the shapes come in with `cargo xtask
tehas pull`:

1. An accept path for a pushed candidate list, with its yes-or-no
   answer, and the feature word `plugin-list` in `tehas api --json` in
   the release that has it. Plugin spec v2, 4.1, says a list a managing
   system pushes is checked and accepted at once; naming the command is
   the factory's. This is the cross-repo piece of the plugin track and
   it travels with the platform work (tehas-factory#2633).
2. The feature word `plugin-fleet` in `tehas api --json`, in the
   release that reads `TEHAS_PLUGINS_MAX`, `TEHAS_PLUGINS_OFF` and
   `TEHAS_PLUGIN_ORIGINS_<NAME>` and has items 3 and 5
   (tehas-factory#3313 carries the first two settings).
3. The `off` boolean and the `runs` rows on `tehas plugin --json`, and
   the review of a `url@<commit>` not listed yet (1.10 part 4, carried
   into spec v2).
4. `api/plugins-signers` and the signed list's schema in the release's
   files, so the vendored copy that industry verifies against comes
   from a signed release.
5. An approval command that records a code approval handed over by a
   managing system: the plugin, the commit, the `dist/` hash and the
   approver's account id, with its yes-or-no answer (plugin spec v2,
   part 3: "Through industry it's given on the plugin page"). Naming
   the command is the factory's.
6. The v2 schemas of `tehas plugin --json` and
   `tehas plugin review --json`, replacing the 1.x ones whole, with
   each read row and each top object open, and the fields known now
   for later minors (the run row's work order id) named as optional.

This spec waits on none of them: they gate the build, not the page.
The factory's operator work (tehas-factory#2633) and tehas#2760 gate
later items of the cluster, not this one.

## Tests

At the interfaces, on the ports' fakes; each a module of its crate's
`tests/it/`, or a unit test beside the code.

| What | Where |
| --- | --- |
| The list's rules; a malformed entry stops every command | `crates/settings`, unit tests |
| The check: the cap, the ceiling, a revoked pin, a missing approval, a hand-written line refused | `crates/settings`, the check's tests |
| The push: lines made from list and record, only of the plugins that are on for the factory, an origins line only from origin records, nothing else changed | `crates/settings`, beside `view/push.rs` |
| A pin move: no growth writes a grant carry and an origin carry, each narrowed to what is asked, and moves the lines; growth keeps the old commit until the admin's yes; a word taken back while a move waits is written at both commits and never comes back; a third-party carry waits for the code approval | the store's module and the push's tests |
| The approval word hands over the code record and a third-party plugin is not turned on before it | `crates/gate-client` and the factory seam |
| A factory listing exactly the vendored kit's words is managed and gets no plugin line and no approval; every word of `NEEDED` is in the vendored `api/features.txt` | `crates/factory-api`, the loop, the push and the gate |
| The list: a bad signature changes nothing, a lower serial is discarded, an expired list warns, revocations merge and stay | the list's owner module, on a fetched-list fake |
| The record: only added, the newest record of a set at a commit in force and older ones counting for nothing, a withdrawal a newer record with fewer words, a carry copying only the record in force and tracing through a carry of a carry to the first grant or origin record, an account id and never a login | the store's module |
| The gate words read the vendored v2 samples whole, and one sample with a field added | `crates/gate-client` and the factory seam |
| The page: the apart list, a control writes its record and pushes, bytes that miss the approved hash stay pending | `crates/workshop` |

## What industry promises

Nothing yet, as the delivery page says: while the feature builds, no
command, flag, setting, route, field, label or schema of industry names
a plugin's setting, command, grant or word. When #1758 to #1760 start,
`docs/contract.md` lists the build under "What is building", and their
pull requests run `cargo xtask surface` for the names they add.

## Work

Each issue is its own pull request, in this order. Where a row says a
security change, it is one.

1. **#1758, the list**: the `[[plugin]]` entries, their checks, and the
   surface names they add.
2. **#1760, the record and the push**: the store with its carry
   records, the generated lines, the cap warning, the gate words that
   write them and hand approvals over, the two plugin words in a list
   of their own (not `NEEDED`), and the signed list's fetch, checks,
   accepted state and push. A security change: the signature rules and
   the revocation path.
3. **#1759, the page**: the tab, the reads, the controls and the
   grants listed apart. A security change: a person's yes on the page
   becomes a grant's origin.

## Open points

1. **Private plugin repositories.** The lent read token is the factory
   host's own (plugin spec v2's floating part 4); how industry lays it
   down when it provisions a host follows that part and needs a word
   with the host track. Until then the list names public repositories.
2. **The gate words' names.** `factory plugin`, `factory
   plugin-review`, `factory plugin-list` and `factory plugin-approve`
   are proposed here; the words are internal and naming them is the
   implementation's. The feature words `plugin-fleet` and `plugin-list`
   are proposed to the factory, whose words they are; the signed
   v2.1.0-beta.3 kit names neither, so a factory of it is managed with
   no plugin line and no approval.
3. **The adapter row.** The page reads a plugin whose kind is
   `adapter` and never turns or moves it: its selector stays internal
   to the factory (plugin spec v2, 10.1) and the adapter track
   (#2024, #1773) owns its industry surface.
4. **The `requires` read-back.** The check of the parts an entry needs
   reads the factory's report once the release that ships `requires`
   (revision 13) is the vendored one; until then the page shows the
   needs it read from the review and says nothing about the rest.
