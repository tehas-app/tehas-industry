# The contract of industry 2.x

What industry promises the programs and people that use it in 2.x: what is
public, what is internal, and what is building. The plan
`docs/plans/2026-11-19-v1.0.0.md` is where the 1.0 contract was decided, and
`docs/plans/2026-11-21-coding-standard-v2.md` (step I9) is where 2.0 changes
it; their decisions win over this page where they differ, until this page
is changed to match.

Industry's readers are few: its operator, the end-to-end tests of the
tehas system, Obeya, the factories' dashboards and the skills in this
repository. Each of them breaks with no warning when a public name changes,
so the names are written down and a test holds them.

2.0 is a major release. What it changed is listed once, in "Changed in
2.0", each change with its readers. "Contract changes by date" lists
them by the day and the pull request that made each, with the changes to
an answer or refusal that section does not say. The amendment of
2026-12-07, written under "The rules", says what replaces three rules of
this contract for the 2.1 prereleases, and wins over the sections below
for them.

## The rules

- **What 2.x keeps.** Within 2.x a public name is only added, never
  renamed, removed or given a new meaning. A command, flag, exit status,
  setting, value, route, field, label, marker, sentence, event name or
  public item of `factory-api` keeps its name and its meaning. A change to
  either waits for a major version. For the 2.1 prereleases this rule is
  superseded by the amendment of 2026-12-07 below.
- **What 2.x may add.** Within 2.x a command, flag, setting, route, field,
  enum value, exit status, event name or optional field of an event's
  payload may be added. Nothing is added beside an old term to bring back a
  behaviour 2.0 removed: 2.x keeps no alias, renamed command, deprecated
  flag or setting for a form of 1.x.
- **Readers.** A program that reads what industry prints or answers (a
  `--json` view, a route's answer, a sample, an event) ignores a field it
  does not know, and treats an enum value, a state or an event name it does
  not know as unknown, not as an error: it skips an event it does not
  know. A schema or sample in the repository describes the release that
  ships it, and a later 2.x release may add to it. "Rules for readers and
  writers" below has the rest, as tehas's contract has them.
- **Events from industry's polls.** Industry raises a factory's events from
  what it reads of the factory by its polls, so which events a reader sees
  depends on industry's release as well as the factory's. Industry 2.1
  raises from its polls the names industry 2.0 raises, `cycle.started`,
  `cycle.parked`, `cycle.ended` and `factory.limit-changed`, and none of
  the events tehas adds in 2.1 (`phase.*`, `question.answered` and
  `plugin.verdict`): a tehas 2.1 factory's events of those names do not
  arrive, and a reader does not take their absence as a sign that nothing
  happened. A later 2.x release may raise them, as an addition ("What 2.x
  may add").
- **Plugins are not promised yet** (the owner's word). Industry 2.x
  promises nothing of tehas's plugins: no plugin's setting, command, grant,
  label, event, skill or page is on the list, and what industry already
  reads of them is building ("What is building"). A later 2.x release may
  promise them, as an addition. Two names that touch plugins are public,
  because Obeya reads them today, each under its own rule: a ticket's
  `phase` in Obeya's answers ("Obeya's answers"), and the route `GET
  /annex/obeya/f/<factory>/skills` ("What is building").
- A public name is one line of `api/surface-2.4.txt`, the list of the
  release the tree is on; `api/surface-2.3.txt` is 2.3's list and
  `api/surface-2.2.txt` 2.2's, each written by its own line alone, and `api/surface-2.1.txt` is 2.1's list, kept as that
  release has it and never written again. A name that is not there is
  internal or building, and may change in any release.
  `api/surface-2.0.txt` is the list industry 2.0 released, kept as that
  release has it and never written again. `api/surface-1.0.txt`, the 1.x
  list, is in git's history from before I9.
- A building feature's settings, commands, routes and fields are outside the
  contract until the release that ships it. Then its names join the list.
- Until v1.0.0-rc.1, the freeze, a public name may still go or change: the
  1.0 plan's "Before the freeze" (`docs/plans/2026-11-19-v1.0.0.md`) lists
  those that will. From rc.1 on, nothing on
  the list goes in 1.x.
- On `v22_riphub`, the branch industry 2.0 is made on, a public name may
  go until v2.0.0-beta.1, the 2.0 freeze, when the owner's
  2.0 decision removes the thing it names and "Changed in 2.0" below lists
  it with its readers. Such a pull request writes the list again and adds
  the name to `retired.names`, with exceptions by design. These leave the
  list with no `retired.names` line:
  - a setting that 2.0 ignores, which a load notes and goes past, and a
    secret that `industry upgrade` unsets;
  - a name that moved to building or internal and is still in the code,
    since `retired.names` would then match it where it stays.
  "Changed in 2.0" lists them all the same. From beta.1 on, the list is
  only added to in 2.x: a name on it goes only in the next major release,
  or by the owner's decision for one change, named in the departures file
  and the "Changed in" part of the release that removes it, with its
  readers: `api/surface-2.1-departures.txt` and "Changed in 2.1",
  `api/surface-2.3-departures.txt` and "Changed in 2.3". The cases: #1550 (the owner allowed factory-api's new items),
  #1577 (the Protolab), and in 2.1 #2263 (Obeya's 2.0 names, which no
  host but the owner's runs: tehas-obeya is a private repository) and #2745
  (the ticket wizard), and in 2.3 #3127 (remanufacture) and #3129
  (`[workshop] vision_model`, with the chat about a ticket). For
  the 2.1 prereleases this add-only rule is superseded by the amendment
  of 2026-12-07 below.
- **A name without effect.** A public name whose code goes in 2.x stays valid
  until 3.0, unless it is removed by the owner's decision, as above: it is still
  taken and does nothing. `api/frozen-2.x.txt` holds those names, each with what
  it did and since when it does nothing.
- **What 2.2 renames.** The rule above is lifted once, for the names that
  spoke of GitHub and now speak of the adapter. The old names are still read,
  each with a notice. Rename them now: a later release ends them and says so
  one release ahead. They are:
  - the table `[github]` in the settings of industry and of a factory, now `[adapter]`
  - the secrets `INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID` and
    `INDUSTRY_GITHUB_CLIENT_SECRET`, now `INDUSTRY_ADAPTER_` with the same ending

  Old names that are not read:
  - the secrets `INDUSTRY_GITHUB_APP_ID` and `INDUSTRY_GITHUB_APP_INSTALLATION`,
    which the upgrade unsets. An upgrade run by 2.0 or later moves an ID that
    only the secret holds into the settings, as `[adapter] app_id`, and only
    that table, under its new or its old name, is read. The names 2.2 gave for
    the two secrets, `INDUSTRY_ADAPTER_APP_ID` and `INDUSTRY_ADAPTER_APP_INSTALLATION`,
    are read by nothing either
  - the folder `pull-gh` of the settings pull, whose place `pull-adapter` has
    taken. The folder is industry's own: the next `workshop create` takes it away
  - the flags `--github-api` and `--github-web` of the workshop. A start that
    names one with an http or https URL still starts and says that it does
    nothing any more, and it may come out

  For every other public name the rule holds: within 2.x a name is only added.

## Amendment of 2026-12-07: the upgrade path to the rc set (the owner, 2026-12-07)

For 2.1 a working upgrade path to the rc set replaces three rules of this
contract for the 2.1 prereleases, the alphas, the betas and the rcs
before the 2.1.0 final:

- The add-only public surface rule: "What 2.x keeps", and the rule that
  the list of public names is only added to within 2.x. The shapes of a
  prerelease move as the prerelease needs. A prerelease may require its
  peers, the factory and Obeya, at the same level: the trio is supported
  together only, and nobody installs an alpha or a beta on a running
  host.
- The settings-ignored rule: the key an older release accepted and a
  newer one removes is not carried into a prerelease as an ignored line.
  The upgrade to the rc set migrates the settings, data, stores and pins
  it must carry, and after it nothing reads a shape the older release
  wrote.
- The frozen ports: tehas's vendored port shapes and the event envelopes
  of "The stream's events", and industry's own ports, follow the
  prerelease of the peer they talk to. No legacy path: after the upgrade
  nothing serves an old shape, an old API, an old settings reader or the
  built-in GitHub adapter.

The alphas and the betas carry no upgrade path: no migration code, and
no compatibility with 2.0 hosts, with earlier prereleases or with older
peers. Their shapes change freely from one to the next.

What binds in their place is one thing, and it must hold: a host running
the released trio, the factory 2.0.x with industry 2.0.x and Obeya 1.x,
upgrades to the rc set and works afterwards, its settings, data, stores
and pins migrated by the upgrade, except Obeya's settings, which the
operator writes in 2.1's names by the steps of the guide named below.
The proof of that path is the
rehearsal of #2335 on the owner's host: the recorded move from
industry 2.0 and Obeya 1.1 up to the 2.1 rc set, the compatibility item
of the rc gate, tested through deploy/README.md, "Obeya from 2.0".

After the 2.1.0 final the rules above bind again within 2.1.x: a public
name is only added, never renamed, removed or given a new meaning; a
setting a release removes loads ignored with a note; the vendored
shapes follow tehas's releases as they came. The lines this amendment
supersedes say so where they stand, with this date.

## How the list is kept

`api/surface-2.4.txt` holds one name per line, its kind first, sorted. It is
written by `cargo xtask surface` from the code, never by hand
(`crates/xtask/src/surface/`). `cargo xtask surface check` says whether it
is current. `api/surface-2.3.txt` is 2.3's list and `api/surface-2.2.txt`
2.2's, each written by its own line alone. `api/surface-2.1.txt` is 2.1's list, kept as that release has
it and never written again. `api/surface-2.0.txt` is industry 2.0's list as
v2.0.2 released it, and is never written again. `api/surface-2.1-departures.txt`
names, by hand, each 2.0 name that 2.1 removes: the name as the 2.0 list
has it, a tab, and the issue that removes it. `api/surface-2.3-departures.txt`
does the same for each name of 2.2's list that 2.3 removes.
`api/frozen-2.x.txt` holds, by hand, each name that stands without effect until
3.0: the name as the list has it, a tab, and its words. The generator adds
these names to those the code has, so they stay on the list.

`crates/xtask/tests/it/surface.rs`, part of the gate, holds three rules
(#2263) and fails when:

- a line of the 2.0 list is gone from the code and has no line in a
  departures file, or a line of 2.2's list is gone and has none in 2.3's: a
  public name went;
- a line of a departures file is still in the code, or is not a name of
  the list it takes from, 2.0's for 2.1 and 2.2's for 2.3;
- a line of `api/frozen-2.x.txt` is no name of 2.3's list, has no words, or
  names what the code still has;
- the list of the line the tree is on is not what the generator writes: run `cargo xtask surface`
  and commit the result, so a new name shows in the pull request's diff;
- a name on the list is also in `retired.names`;
- an entry of the generator's `NOT_PUBLIC` list matches no name the code
  has, so the list of what is left out cannot keep a name that is gone.

`retired.names` is the other half. It fails when a deleted name comes back.
The two never hold the same name. The freeze is v2.0.0-beta.1: before it,
a pull request that deletes a public name runs `cargo xtask surface`, so
the line goes, and adds the name to `retired.names`. After it a name on
the list cannot go in 2.x, so `retired.names` then takes only internal
names and the names of building features.

### The kinds

| Kind | A line names | Read from |
| --- | --- | --- |
| `command`, `flag` | An `industry` command (every leading part of one too) and a flag it takes | The synopsis of the two usage texts, `USAGE` in `crates/industry/src/main.rs` and `crates/industry/src/host/cli.rs`. The description below a synopsis is not read |
| `exit` | A status `industry` may end with | Each `ExitCode::from` of an integer or an integer const in `crates/industry/src`, and `SUCCESS` and `FAILURE`. See "Exit statuses" |
| `file` | A file the settings directory or the secrets directory may hold | `FACTORY_FILES`, `MILLWRIGHT_FILES` and `MODELS` in the settings crate, and `creds::layer` in `crates/industry-host/src/creds.rs` |
| `section`, `setting` | A table and a key of `industry.toml` or `factory.toml` | The structs the settings crate parses the files into, walked from `IndustryFile` and `FactoryFile`; a map's key is a placeholder |
| `value` | A value a setting takes from a fixed set | The function or enum that parses it: `priority`, `tickets_of`, `milestones_of`, `alert_span`'s `"off"`, `view::Memory` (`[annex.<name>.plant] memory`), `Roll` (`[release] roll`) |
| `secret` | A variable of the secrets | The string consts that name an `INDUSTRY_` variable, each `*_key_env` function of the settings crate, and the parts that call the gateway under a fixed name |
| `route` | A route of the workshop another program calls | The handlers in `ROUTES` in the generator; for the senders' messages, `asked_with_a_key` and `answered` in `crates/workshop/src/web/passed_on.rs`; for what the Interface's program answers itself, its `api/public-names.txt` at the commit `Cargo.lock` pins |
| `gateway-route` | A route of the gateway | Its handlers |
| `header`, `gateway-header` | A request header a route reads | The `x-industry-` literals of the workshop's web code, the header consts of the settings crate's annex module and the relay's `FACTORY_HEADER`, and the Interface's `api/public-names.txt`; the gateway's `*_HEADER` consts and its bearer key |
| `gateway-status` | A status the gateway answers with, 400 and up | Each `StatusCode` of `crates/gateway/src/proxy.rs` |
| `gateway-passthrough` | A model server's answer the gateway sends on as it came; its exceptions are named under "Obeya's answers" | The relayed samples of `crates/gateway/tests/samples/`, whose statuses are a model server's; `samples.rs` fails when the gateway makes one up |
| `field` | A field of the host bridge's answer | `bridge_answer` and Obeya's `fragment::merge_as` |
| `bridge-menu-item` | A menu item the bridge adds to a dashboard | `RELEASES_ITEM` and the fragment's `ITEM` |
| `label`, `marker`, `marker-action` | What industry writes on GitHub | `queue::ticket`, `queue::blocked` and `millwright::marker` |
| `release-tracker` | How a release's tracking issue is known | `workshop_sync::obeya::release_tracker` and the millwright's `PARTS` |
| `milestone-title`, `milestone-adjective`, `milestone-animal` | The milestone title's shape and its two name lists | `queue::milestone`: `title`, `parse_title` and `names/*.txt` |
| `sends` | What industry posted to another service. Without effect from 2.4 | `api/frozen-2.x.txt` |
| `obeya-sentence` | A sentence tehas-obeya matches in a refusal's `"title"` | The string consts of `crates/workshop-sync/src/obeya/says.rs`. See "Obeya's answers" |
| `obeya-read` | A word tehas-obeya reads in an answer under `/annex/obeya/`: the status words of an ordinary answer, the fewer the event stream reads, the type prefix whose presence lets a title be read, and the four sentences it decides by exact text, each at its route | Obeya's industry adapter, `crates/adapters/src/industry/read.rs` of tehas-app/tehas-annex-obeya at its release v2.0.0-beta.1; the sentences from `crates/workshop-sync/src/obeya/says.rs` and, for the keyed comment's 409, the const of the workshop's web module, and the prefix from `site::problem_body`. See "Obeya's answers" |
| `feature-word` | A feature word industry reads in a factory's `tehas api --json` | `NEEDED`, `OPTIONAL` and `PLUGIN_WORDS`, the plugin words' own list, of `factory-api` |
| `factory-api` | A public item of the `factory-api` crate: const, static, fn, type, struct, field, enum, variant, method | The crate's five modules (lib.rs, `disk`, `factory`, `mcp`, `settings_rules`): `pub` items, `pub` fields, variants and the `pub` methods of inherent `impl`s. A `pub mod` in a file the generator does not read, or a `pub use`, stops it |

A placeholder is written `<like-this>`. `ANY` is a route that takes any
method. Which handler or const holds a kind of name is the generator's
choice; the names themselves come from the code, and a source that moves
stops the generator with its path rather than dropping names.

## What is public

| Surface | In 2.x | On the list |
| --- | --- | --- |
| The `industry` commands and their flags | Public. The two usage texts are the list | `command`, `flag` |
| `tehas industry` | Public: `/usr/local/bin/tehas-industry` is a link to `industry` on every host `init` set up, so `tehas industry <words>` is `industry <words>`, by tehas's rule for the commands of other parts. `industry <words>` is as in 2.0, and within 2.x only added to, like every listed name: the words on the list are promised, and words not on it are not. A file of that name that is not a link is left, and `init` says so. `/usr/local/bin/tehas` is the front of the tehas release `vendor/tehas-front.pin` names, put in place by `init` and every upgrade on an x86_64 host, so the host has a `tehas` to type. A `tehas` that is not industry's link is left, and `init` says so | No: industry-host's `machine::PART_PROGRAM` and `front`, and their tests |
| Exit statuses | Public: the meanings below | `exit`, for the whole program |
| `industry status --json` | Public: a view of its own, which the gate's `status --json` prints too, `"api": 2`, with `api/status.schema.json` and the samples `api/status.sample.json` and `api/status.records.json` (`--records`). A reader refuses another version. Each factory's row names its adapter row, read from `tehas plugin --json` (#2506, "What is building": the row's source is building until the tehas release that ships it; the view field is written always). The loop's state file stays internal (Decisions) | No: the schema is the list |
| `industry queue check --json` | Public from industry 2.5 (tehas-app/tehas-industry#1410): why one factory's queue stands still, `"api": 1`, with `api/queue-check.schema.json` and the sample `api/queue-check.sample.json`. The file it is read from, in the workshop's state, is internal | No: the schema is the list |
| A part's view list | Public: the document a part publishes to say which views it offers, `"list": 1`, with `api/view-list.schema.json` and its sample `api/view-list.sample.json`. An annex plant answers it at `GET /view-list` at the root of its API, as `application/json`. A reader refuses another version, naming it before it types the shape; a view of a place kind, a for value or a source kind it does not know is left out and said, and so is a view with a field it needs missing or of another type, never guessed. Plugin builders write against it, so within version 1 a field or a value is only added (`docs/specs/2026-12-01-ui-layer.md`). An annex plant's list holds its surfaces only: the shell reads the views of an annex's embedded plugins from the plugin manifests in the copy industry vouched for, never from the plant's list, and frames each on the annex's view site at `/_v/<version>/plugin/<name>/<entry>`, the view's entry from the vouched manifest (#2582), so for an embedded plugin the shell reads no `path` from the list; a plugin view a plant's list names is left out (#2528) | No: the schema is the list |
| `industry.toml`, `factory.toml` and the files a factory's directory may hold | Public: every key, what a missing one does, and that a malformed one stops the command with 78 | `file`, `section`, `setting`, `value` |
| The secrets' names and the secrets file's grammar | Public. The grammar is the tightened one (#1084, #1106), and `industry settings check --secrets <dir>` lists every line it refuses | `secret`, `file`, `flag` |
| `factory-api` public items | Public under semver from 1.0. The crate carries industry's version, and a test fails when the two differ. Trimmed to what industry's other crates and the end-to-end tests use: an item only the crate itself reads is `pub(crate)`, and its tests live in the crate. The crate holds one internal class too: the argument builders, the shell quoter and the three free mcp readers (`mcp::history_line`, `mcp::session_ended` and `mcp::status_of_health`), which only industry's own crates use, are internal and leave the list in the generator's `NOT_PUBLIC`: they may change or go in any 2.x release. They stay `pub` in the code, and a later 2.x drops them once those host steps move ("Changed in 2.0", "What is internal") | `factory-api` |
| The tehas releases industry manages | Public: tehas 2.x, from `factory_api::LOWEST`. Industry 2.0 manages tehas 2.0 factories, with no mixed versions (the owner, 2026-11-22). `LOWEST` is the signed v2.0.0-rc.1 ("The pause is the host flag alone"): a prerelease orders before its release, and the prereleases order by stage, alpha before beta before rc, then by number, so it takes rc.1, every later rc and every release of 2.x, and refuses the alphas and betas. A factory whose tag is an older release is refused with 78 by `industry settings check`, `factory create` and `factory upgrade`, and the millwright skips it. A tag that is no release, a branch of a checkout, is the owner's to place. No factory is moved to a tehas newer than the one industry carries ("Changed in 2.3"), but to a later patch of its minor that fits ("Changed in 2.4"). Within the range a capability is read from `tehas api --json`, never from the tag | `factory-api` (`LOWEST`) |
| The host bridge's answer (`"bridge": 1`) and the routes under `/host/` | Public. tehas froze `/host/` as the host's namespace (#1400) | `route`, `field`, `bridge-menu-item` |
| The gateway: `/<pool>/v1/<path>`, the key, the issue header, its statuses, and its pass-through of a model server's answer | Public. `<path>` goes on as the caller wrote it when it is a plain path, and is answered 400 otherwise ("Changed in 2.3"). A model server's answer reaches the caller with its status and body as they came, 429, 503 and 504 included. Four things are excepted: a 502 while another server of the pool is left, which moves the call to that server; the usage chunk a stream carries because the gateway itself asked for it, which is read for the record and not sent on; `GET /<pool>/v1/models` of a pool whose servers name their models, which the gateway answers itself with the list merged from the servers that answer; and the hop-by-hop headers, which are not sent on. The gateway's own answers are the `gateway-status` lines; under a pool's `/v1` they keep the shape model clients and SDKs read, and the one answer outside it is the one error shape of #2093, which the `gateway-content-type` lines pin. The records file's lines are internal | `gateway-route`, `gateway-header`, `gateway-status`, `gateway-content-type`, `gateway-passthrough` |
| The routes Obeya calls on the workshop (`/annex/obeya/*`), and `/health` | Public. Pages, their markup, scripts and CSS class names are internal | `route`, `header` |
| The landing site's `GET /auth/frame` | Public from industry 2.0.0. It takes `origin`, the URI-encoded origin of an annex's page, its `[annex.<name>] url` compared whole, and `challenge`, the base64url (no padding) of the SHA-256 over a verifier of 43 to 128 of RFC 7636's unreserved characters. With a landing session it answers with a page that posts a `postMessage` to EXACTLY the named origin, never `*`, with data `{code: <non-empty string>}`. The code is one-use and traded at that annex's own `POST /annex/<name>/take` with the verifier, `/annex/obeya/take` for Obeya. It answers 404 when no annex's door is open, 400 when `origin` is not that of an annex whose door is open, 400 when the challenge is not a challenge, 503 when no code can be made, and 429 or 503 with a `retry-after` when too many pages are asked for. With no landing session it answers with the sign-in page instead, which signs in and comes back here with the same `origin` and `challenge`, so the sign-in round trip works with no session. The answer is HTML, so there is no sample; the workshop's tests pin the posting and the one-use | `route` |
| The relay of an annex's framed views, `GET` and `POST /relay/<annex>/<path>` on the landing site, and its headers `x-industry-relay`, `x-industry-method` and `x-industry-framed` | Public from industry 2.1.1 (#2586, `docs/specs/2026-12-01-ui-layer.md`, section 7.4). The shell's page sends a framed view's `request` and `subscribe` here with the person's session cookie and `x-industry-relay: call`, which a page of another site cannot send without a preflight that industry never grants. The route takes a call only with that header, from a person signed in, for an annex whose door is open and whose view site is served now with its release pinned. An annex whose address industry does not have is relayed no call, and one that passes the checks ends `down`: before #3224 that is each annex beside Obeya. It refuses a call whose `Sec-Fetch-Site`, when there, is not `same-origin`, whose `Origin`, when there, is not the landing site, and one whose `Sec-Fetch-Mode` is `navigate`. A read is a `GET`, a stream a `GET` with `Accept: text/event-stream`, and a write a `POST` naming `POST`, `PUT`, `PATCH` or `DELETE` in `x-industry-method`, with a JSON body of at most 16777216 bytes. The path is relative to the annex's API root, `/api/` on the annex's site, and never reaches another path of it; it is decoded once and refused with a dot or dot dot segment (with a `;` parameter too), an empty segment inside it, a backslash, a colon, a percent or a control character, and a query is refused with a control character. `x-industry-framed`, when the page sends it, is the framed version. The call goes to the annex's own door with the annex key, `x-industry-session`, a frame session of the person at that annex and no other, and `x-industry-framed`, and nothing else of the browser's request: no cookie, no origin, no `x-industry-login`. The framed version is the view site's own `/_v/<version>/`: a call framed from a version the view site no longer serves ends `reload` at the relay, with no call of the annex, and otherwise the annex is told in `x-industry-framed` the tag the settings pin it at, the release the view was framed from. An annex that does not serve that release answers with `x-industry-relay: reload`. The route's own outcomes carry `x-industry-relay`, the word the view's call ends with: `refused` (400, 401, 403, 404, 413, 409 when the press names somebody else than who is signed in, and 429 for a press when too many are under way, of which nothing was done), `reload` (409), `down` (502, 503, 504, and 429 for a read or a stream when too many are under way or open) or `failed` (502: an answer over 1048576 bytes, of a type the relay does not pass on, or a 101, which is no final answer; the answer after any other 1xx counts). Every other answer is the annex's: its status and body, typed `application/json`, `application/problem+json` or `text/plain; charset=utf-8` when the annex's one media type is that, or its event stream, with no other header of the annex's. Every answer carries `X-Content-Type-Options: nosniff` and `Content-Security-Policy: default-src 'none'; sandbox`. An annex call has 30 seconds to answer whole, and a stream 30 seconds to answer its head. A relayed call that names no factory brings a person who is signed in and no right to any factory; the annex asks for itself what that person may read. From 2.3 a call may name one in `x-industry-factory`. The page sends it, it gives no right by itself, and industry checks it before it names the factory to the annex: what an annex hears in it, and from when it counts, is said in "What an annex gets with a framed view's call" | `route`, `header` |
| The page of a view opened as a page, `GET /v/<part>/<view>` on the landing site | Public from industry 2.1.1 (#2587, `docs/specs/2026-12-01-ui-layer.md`, section 5). `<part>` is the annex whose embedded plugin gives the view and `<view>` its id; only a view the vouched manifest opens as a page (`"open": "page"`) has one, and a view id two plugins of the annex give has none. A `factory` query names the factory it is opened for, when the annex is on for it. With no `factory` named it opens for a person who is signed in and to whom the landing page shows a way to the view, the view's frame or a link to its page, and the view is told no factory; anybody else who is signed in gets 404. The page holds one `<tehas-plugin-view>` the size of the page, with the attributes `data-annex`, `view`, `theme`, `locale` and, with a factory, `part`; nothing of the person is on that element, in its attributes or over its port. Signed out it is the sign-in's page; a view, an annex or a factory not served is 404, and so are an annex whose door is shut and a factory whose repository the person signed in cannot read. Where that cannot be found out it is 502. The page's markup is internal | `route` |
| What Obeya reads in the answers of `/annex/obeya/*`: each pinned sample's status and field names, and the four sentences it matches | Public from industry 2.0.0. See "Obeya's answers" | `obeya-sentence`; the samples are the list of the shapes |
| The senders' messages to the chat, `POST /api/<factory>/messages` and its answer | Public, with `[workshop.senders.<name>]` and `INDUSTRY_WORKSHOP_SENDER_<NAME>`. Decided, see "Borderline names". Since 2.3 a message may have a key, so that it can be posted again: see "A sender's message has a key" | `route`, `section`, `secret` |
| Labels and markers industry writes on GitHub | Public: `tehas:millwright-escalated`, the millwright's and the hold's markers, and the `tehas:blocked` marker as tehas defines it | `label`, `marker`, `marker-action` |
| "Blocked by" links the App writes | Public: see "Blocked by links" | No |
| Milestones industry writes | Public: see "Milestones" | `milestone-*`, `release-tracker` |
| The analytics copies in the archive, `analytics/copies/<project>-<time>.db` | Public for the place, the names, when a copy is whole and how long it is kept ("The analytics copies stay in the archive"). The copy's shape is tehas's | No |
| State under `--state`, the workshop's store, the usage database | The update from 1.0.x is public (`docs/upgrade-2.0.md`). The files' shapes are internal | No |

GitHub's things are named as GitHub's: a label, a milestone, a comment, the
App. Industry's own vocabulary is not put on them.

Every part that is built and deployed ships in 1.0 with its surface frozen
(Decisions): the workshop, the wizard (removed in 2.1: see "The ticket
wizard is removed"), Obeya's routes, the gateway and its token budgets,
the night guard (removed in 2.0: see "Changed in 2.0"), remanufacture (removed in 2.3: see "Remanufacture
is removed"), the engineer's scoring and achievements. The
engineer's scoring is removed in 2.0: see "The industrial engineer and cycle
scoring are gone". The concierge shipped in 1.0 too; 2.0 removes it ("Changed
in 2.0", "The concierge is gone").
Achievements are removed in 2.3: see "The achievements panel is removed".

The token budgets ship (Decisions): `[budget]` in `factory.toml`,
`[pool.<name>.budget]`, and `--tokens-per-day`, `--tokens-per-month` and
`--no-budget` on `factory add`, `factory set` and `pool set`. The usage
text's synopsis now names them, and the app flags on `factory add`, as the
parser takes them.

## Obeya's answers

tehas-obeya reads industry's answers through its own client, from copies of
the samples in `crates/workshop/tests/samples/obeya/`. The owner made what
it reads public (2026-11-22), from industry 2.0.0, the release
`v22_riphub` ships as: each public sample's status and its
field names, and the four sentences it matches. The other parts of an
answer, its values and the order of its fields, are not promised.

The samples are the list of the shapes, as `api/status.schema.json` is for
`status --json`: each one is `{"status", "body"}` of one answer, written by
the test that makes the call (the samples' README names each test). A
sample that differs from what its route answers fails its test, and
`samples::ALL` with `the_directory_holds_every_sample_and_no_other` fails
when a file no test writes is left in the directory.

**The rule for a change.** These terms follow this page's rules: within a
major version they are only added to. A change is expand, then contract.
First an issue in tehas-obeya says what will change. Then industry adds the
new field, status or sentence beside the old, writes the samples again, and
Obeya takes the new one. The old term goes only in a major release, as with
every public name. A field is never renamed or retyped in place, and an
answer never takes another status in place.

**A ticket's state** on a row of `tickets` and in `ticket/<n>` is
`kind`, `says` and `tone`, and for a ticket in a plugin's phase of the
ticket flow (a `tehas:p-<plugin>-<phase>` label, tehas 2.1) also `phase`,
the label's name, with `kind` `phase` (from 2.0.0, tehas-obeya#124).
`phase` is left out for every other kind. `says` is for a person and is
not parsed.

**An act's answer.** A 200 from `POST /annex/obeya/f/<f>/ticket/<n>/act` is
the ticket as `ticket/<n>` shows it after the act (with `said` for a
close, a reply and an answer): once the press is written, the workshop
drops its kept read of the ticket and reads it again for the answer, so
`state` is the state the act left. A close answers `done`, and a start on
a ticket that was not ready answers `queued` (`act.close.json`,
`act.json`).

**What an answer left out.** `GET /annex/obeya/f/<f>/tickets` and `GET
/annex/obeya/f/<f>/releases` show the open tickets the last sync read. A ticket
whose read failed in any way is no row of either (one closed by more than
five open pull requests, or one whose answer could not be read, for
example), and from 2.0.0 both answers list it in a top-level `left_out`:
`[{"issue": <n>, "why": "<words>"}]`. The one failed read not listed is
a ticket gone between the list and its read (not found): it is not open.
The key is absent when the sync left nothing out, so an answer that
leaves nothing out is as it was. It is not a row's `unread`, which is
reserved (see "Reserved for a later 2.x release").

On `/releases`, a ticket that does not read also fails the milestones
pass, which reads every open ticket. So `left_out` sits beside the last
milestones view that read, and before any milestones read has worked
`/releases` answers its `error`, `The releases have not been read yet.`,
with no `left_out` (status 200, as `releases.unread.json` records). That
is as before this change. Three things hold:

- `why` is plain words for a person, the sync's own for how the read
  failed in their plain form (`workshop_sync::github::outcome_clause` with
  `Speaker::Plain`, for example `more than the read takes` or `the code
  host's answer could not be read`). It is tracker-agnostic: it says "the
  code host" and never names the code host's product. It carries no
  token, path, link or code, and it is not parsed. `queue_ports.rs`
  (`the_words_of_a_failed_read_carry_no_token_path_or_link`) holds it for
  every way a read can fail.
- Each `issue` is listed once, in ascending order, and never also as a
  row of the same answer: a row of `tickets`, or a ticket or a pin of a
  unit on the board. `obeya_routes.rs`
  (`a_ticket_the_sync_could_not_read_is_listed_as_left_out_on_both_answers`)
  holds it on both routes.
- `GET /annex/obeya/f/<f>/queue` is unchanged, `held[].unread` with it:
  `queue.json` is byte for byte as before.

The samples are `tickets.left-out.json` and `releases.left-out.json`.

**A queue without a next start.** From 2.4 (`obeya` 2.4) the queue has a
top-level `unsure` where `next` is empty because the factory's status is stale:
which slots are free is not known then. It is a sentence for a person and is not
parsed. `GET` and `POST /annex/obeya/f/<f>/queue` and the `queue` event of
`/annex/obeya/f/<f>/events` have it, and the key is absent else, so any other
answer is as it was. An Obeya that asks for `obeya` 2.0 to 2.3 still fits: a
later minor only adds. The sample is `queue.unsure.json`.

**Chat items.** The items of a ticket's `chat` on `/annex/obeya/*` follow
one rule. Since 2.3 they are the presses and the ticket's history alone ("The
chat about a ticket is removed"). A chat item always carries `text`, a
complete plain-text rendering of it. Items may gain fields and kinds
within 2.x; the field name `blocks` is reserved for typed content. A
reader that does not know a kind or a field shows `text`. Industry's own
pages read them so: `workshop_sync`'s `every_chat_item_carries_its_text`
and the ticket page's `a_chat_item_of_an_unknown_kind_is_drawn_by_its_text`
hold it.

**The four sentences**, `workshop_sync::obeya::says`, each listed as
`obeya-sentence` in `api/surface-2.0.txt`, and from 2.1 a fifth, the annex
grant's, listed so in `api/surface-2.1.txt` (#2471). Obeya compares them as they are,
so a change of a character is a change of the contract. From 2.1 each is
the `title` of its refusal, an `application/problem+json` problem (RFC
9457) whose `type` ends, after its last colon, in the kind below and
whose `status` is the answer's; it is said there alone, with no `error`
beside it (#2187). The kinds are in the `obeya` API's record as open
words:

| Sentence | Status | Kind | Where |
| --- | --- | --- | --- |
| `Obeya's key is missing or wrong` | 401 | `key-refused` | every `/annex/obeya/*` route, when Obeya's key is missing or wrong; Obeya then does not sign the person out |
| `Your account cannot read this factory's repository.` | 403 | `not-a-reader` | every route under `/annex/obeya/f/<f>/`, the stream included, when the person's account cannot read the factory's repository |
| `This factory plans no releases.` | 404 | `no-releases` | `GET /annex/obeya/f/<f>/releases`, when industry does not keep the factory's milestones |
| `Obeya is not on for that factory` | 404 | `not-on` | every route under `/annex/obeya/f/<f>/`, and `GET /annex/obeya/who?factory=<f>`, for a factory Obeya is not on for |
| `The annex holds no grant for this route.` | 403 | `grant-refused` | every route under an annex's door, `/annex/<name>/...`, that the grants the admin wrote for that annex do not hold, the same sentence for every annex ("An annex's routes ask its grants") |

`crates/workshop/tests/it/obeya_routes.rs`
(`obeya_s_sentences_are_sent_where_it_matches_them`) holds each: the key
sentence on 27 routes (`take`, `who`, `signout` and the 24 factory routes
in its `FACTORY_ROUTES`: `events`, `tickets`, `queue` GET and POST,
`activity`, `releases`, `releases/plan`, `apply`, `move`, `prepare`,
`release`, `ticket/<n>`, its `session`, `debug`, `entry/<id>`, `act`,
`text`, `change`, `withdraw` and `comment`, `file`, `report` GET and POST,
and `skills`); "not on" and "cannot read" on the 24 factory routes, and
"not on" on `who?factory=`; "plans no releases" on `GET releases` for
milestones `none` and `hand`.

**Every other refusal's words.** Only these five are compared as they
are. Every other refusal, on any `/annex/obeya/*` route and on the
workshop's other call paths, is the same problem: its `title` is a
sentence for a person, not a key, and its text may change in any 2.x
minor release. What a program reads of such
a refusal is its status, and the kind its `type` names, one per status
class: `bad-request` (400, 422 and another 4xx), `sign-in` (401),
`forbidden` (403), `not-found` (404), `conflict` (409), `too-large`
(413), `too-many` (429), `bad-gateway` (502), `unavailable` (503) and
`internal` (500 and another 5xx). For example 401 sign
in, 403 not allowed, 404 not there, 409 not now, 422 the code host would
not, 502 the code host failed, 503 the factory cannot be reached, or there is
no place to read it just now. Within
one kind the refusals are not told apart for programs: a 409 is a running
cycle, a stale plan or a release not prepared, among others. A refusal
may carry members of its own beside these (the millwright's `ask` on a
409 of `comment`), and a later 2.x may add more, which a reader that does
not know them ignores ("Readers", under "The rules"); a reader takes a
kind it does not know as unknown. A path a program calls that names
nothing (under `/api/`, or a `.json` file) answers the problem `There is
nothing here by that name.` with kind `not-found`; a page's 404 and a
host that names no site keep their plain `Not found.`.

**Who may move and release.** Under `/annex/obeya/f/<f>/`, `POST queue`,
`POST releases/move` and `POST releases/apply` are of the people the factory
takes work from, `TEHAS_ALLOWED_LABELERS` in its `instance.env`. Anybody else
who may read the repository gets 403 `forbidden`, `Only the people this
factory takes work from may change the order of its work. Ask someone who may
assign work here.`, before the body is read. `POST releases/prepare` and
`POST releases/release` are of the people who may write to the repository.
Anybody else gets 409 `conflict`, `Your account cannot merge in this
repository.`; a release that is not prepared yet is said first. A move that
changes the release asks for more, see "Who may pull into a release".

**Who may pull into a release.** A pull on the Milestones page (`POST
/factory/<f>/milestones` with `"action": "pull"`) and a move in Obeya that
changes the release of a ticket or an epic (`POST releases/move` and `POST
releases/apply`) are of a person who may write to the repository and whom the
factory takes work from. One who is not on the list gets the 403 above; one
who may not write gets 409 `conflict`, `Your account cannot write to this
repository.`. A list or a right that could not be read is a 502 that says so
for Obeya, for `POST queue` too, which asks the list alone, and a 503 that says
so on the Milestones page. The right is asked once for
all the tickets of a move, before the first is written. Nothing is written in
any of these, and only a refused sign-in of the person's own ends it, with 401
`sign in first`. A new ticket that is filed under an epic still goes into the
epic's release, also when the person who files it is not on that list. A
filing sent again (`POST file`) moves no ticket that is in a release: where
its release or its epic is not what the filing asks for, the answer is 409
`conflict` and says which release it is in; where its release could not be
read, 502, and nothing is put in a release.

**The stream's events.** From 2.0.0 the stream of `/annex/obeya/f/<f>/events`
carries, beside its hints, the envelope of each event industry raises
about `f` (tehas-obeya#102): `id: <source> <name> <key>`, `event:
<name>`, `data: <envelope>`, the names and the envelope being tehas's
events spec's, `source` always `f`. The stream keeps no replay:
`Last-Event-ID` is ignored, and a page that reconnects gets the queue and
then only the events raised after it. The envelopes are tehas's own type
(`tehas_ports::events`, vendored), written in its field order: `api`,
`source`, `event`, `data`, `when`, `key`, `at`. A cycle's events are keyed
by its cycle id, `<blueprint>-<attempt>`, which tehas 2.0 prints in both
`tehas status` and `tehas history` (feature `cycle-ids`); a line or a
running cycle without one raises nothing. `events.envelopes.sse` is the
sample, and `obeya_routes.rs`
(`the_stream_s_envelopes_have_the_shape_of_tehas_s_events_spec`) holds
each envelope's data to the fields and required fields of tehas's vendored
`api/event-*.schema.json`. Obeya copies the sample in its 2.0 shape in
tehas-obeya#135. For the 2.1 prereleases the envelopes follow the vendored
tehas shape of the peer prerelease, as the amendment of 2026-12-07 above
has it: a prerelease reads one shape at a time, never the old and the new
together.

**The samples.** The public set is the one tehas-obeya pins: the 51 files
its `crates/obeya/tests/industry-samples/MANIFEST` lists, copied from
industry at 9e2458b0 (50 `.json` files and `events.sse`), and the six it
asked for, recorded with this rule (`report.can.json`,
`report.can.false.json`, `report.json`, `report.refused.json`,
`releases.unplanned.json`, `skills.missing.json`): 57 in all. Ten more
files in the directory are recorded only, since Obeya does not copy them:
`debug.json`, `act.pending.refused.json`, `act.reply.json` and
`ticket.stopped.json`, two of a ticket in a plugin's phase,
`ticket.phase.json` and `tickets.phase.json`,
`ticket.changes-unread.json`, a ticket whose closing changes did not
read, `queue.unsure.json`, a queue at a stale status, and two of tickets
the sync left out, `tickets.left-out.json` and `releases.left-out.json`. A
recorded-only sample becomes public
by the same rule, once Obeya pins it. `events.envelopes.sse`, the stream with industry's
events, is public from 2.0.0, agreed in tehas-obeya#102. The five samples
of the answer press below
(`act.answer.*.json`) are public from 2.0.0, agreed in
tehas-obeya#61, and Obeya pins them when it moves to the press. The directory's `README.md` is no sample. The table
lists the top-level fields; the nested ones are as the sample holds them.
A refusal's fields from 2.1 are the problem's, `type`, `title` and
`status`, with no `error` ("A refusal says its sentence in its title
alone", under "Changed in 2.1"); `releases.unread.json` is a 200 and
keeps its `error`.

| Sample | Status | Top-level fields of the body | Standing |
| --- | --- | --- | --- |
| `act.answer.not-allowed.json` | 409 | `type`, `title`, `status` | public from 2.0.0 (tehas-obeya#61) |
| `act.answer.not-yours.json` | 403 | `type`, `title`, `status` | public from 2.0.0 (tehas-obeya#61) |
| `act.answer.nothing-waits.json` | 409 | `type`, `title`, `status` | public from 2.0.0 (tehas-obeya#61) |
| `act.answer.recorded.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview`, `said` | public from 2.0.0 (tehas-obeya#61) |
| `act.answer.words.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview`, `said` | public from 2.0.0 (tehas-obeya#61) |
| `act.close.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview`, `said` | public, in the MANIFEST |
| `act.close.refused.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `act.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | public, in the MANIFEST |
| `act.pending.refused.json` | 409 | `type`, `title`, `status` | recorded only: not in Obeya's MANIFEST |
| `act.refused.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `act.reply.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview`, `said` | recorded only: not in Obeya's MANIFEST |
| `activity.json` | 200 | list | public, in the MANIFEST |
| `activity.unread.json` | 503 | `type`, `title`, `status` | public, in the MANIFEST |
| `apply.json` | 200 | `ok`, `said`, `moved` | public, in the MANIFEST |
| `apply.stale.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `change.json` | 200 | `number`, `changed` | public, in the MANIFEST |
| `comment.ask.json` | 409 | `type`, `title`, `status`, `ask` | public, in the MANIFEST |
| `comment.json` | 200 | `url` | public, in the MANIFEST |
| `config.json` | file | `obeya`, `gateway_url`, `workshop`, `industry_version`, `industry_apis`, `factories` | public, in the MANIFEST |
| `debug.json` | 200 | `api`, `issue`, `events`, `capped`, `unread` | recorded only: the debug output, which Obeya shows only with `[obeya] experimental` |
| `error.key.json` | 401 | `type`, `title`, `status` | public, in the MANIFEST |
| `error.not-on.json` | 404 | `type`, `title`, `status` | public, in the MANIFEST |
| `error.reader.json` | 403 | `type`, `title`, `status` | public, in the MANIFEST |
| `error.session.json` | 401 | `type`, `title`, `status` | public, in the MANIFEST |
| `events.envelopes.sse` | stream | event kinds: `queue`, `cycle.started`, `cycle.parked`, `cycle.ended`, `factory.limit-changed`; each envelope's `api`, `source`, `when`, `key`, `at`, `event`, `data` | public from 2.0.0 (tehas-obeya#102) |
| `events.sse` | stream | event kinds: `queue`, `tickets`, `releases`, `ticket`, `refill` | public, in the MANIFEST |
| `file.json` | 200 | `number`, `url`, `subs`, `epic`, `release` | public, in the MANIFEST |
| `file.problem.json` | 200 | `number`, `url`, `subs`, `epic`, `release` | public, in the MANIFEST |
| `fragment.json` | file | `fragment`, `factory`, `time`, `menu`, `ticketNotes` | public, in the MANIFEST |
| `install.json` | file | `exec_start`, `environment_file`, `config`, `secrets`, `key_file`, `key_variable`, `gateway_key_file`, `program`, `release` | public, in the MANIFEST |
| `move.json` | 200 | `ok`, `said` | public, in the MANIFEST |
| `plan.json` | 200 | `plan`, `moved`, `urgent` | public, in the MANIFEST |
| `prepare.json` | 200 | `ok`, `said`, `version`, `pull` | public, in the MANIFEST |
| `prepare.refused.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `queue.json` | 200 | `order`, `view`, `next`, `held`, `paused`, `generatedAt`, `age` | public, in the MANIFEST |
| `queue.unsure.json` | 200 | `order`, `view`, `next`, `held`, `paused`, `generatedAt`, `age`, `unsure` | recorded only: a stale status, so `next` is empty, and `unsure` says why ("A queue without a next start") |
| `release.gained.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `release.json` | 200 | `ok`, `said`, `version`, `pull` | public, in the MANIFEST |
| `release.refused.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `releases.json` | 200 | `slots`, `basis`, `generatedAt`, `release` | public, in the MANIFEST |
| `releases.left-out.json` | 200 | `slots`, `basis`, `left_out`, `generatedAt`, `release` | recorded only: two open tickets the last sync could not read, in `left_out` with why ("What an answer left out") |
| `releases.prepared.json` | 200 | `slots`, `basis`, `generatedAt`, `release` | public, in the MANIFEST |
| `releases.rolling.json` | 200 | `slots`, `basis`, `generatedAt`, `release` | public, in the MANIFEST |
| `releases.unplanned.json` | 404 | `type`, `title`, `status` | public, recorded by this change |
| `releases.unread.json` | 200 | `error` | public, in the MANIFEST |
| `report.can.false.json` | 200 | `can`, `repo`, `private` | public, recorded by this change |
| `report.can.json` | 200 | `can`, `repo`, `private` | public, recorded by this change |
| `report.json` | 200 | `url`, `number`, `repo`, `private` | public, recorded by this change |
| `report.refused.json` | 403 | `type`, `title`, `status` | public, recorded by this change |
| `serves.json` | 200 | `factories` | public, in the MANIFEST |
| `session.json` | 200 | `run`, `live`, `offset`, `next`, `size`, `text` | public, in the MANIFEST |
| `signout.json` | 200 | `signed_out` | public, in the MANIFEST |
| `skills.json` | 200 | `api`, `chat`, `skills` | public, in the MANIFEST |
| `skills.missing.json` | 404 | `type`, `title`, `status` | public, recorded by this change |
| `take.json` | 200 | `session` | public, in the MANIFEST |
| `take.refused.json` | 401 | `type`, `title`, `status` | public, in the MANIFEST |
| `text.frozen.json` | 409 | `type`, `title`, `status` | public, in the MANIFEST |
| `text.json` | 200 | `ok`, `url` | public, in the MANIFEST |
| `ticket.changes-unread.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | recorded only: more open pull requests close the ticket than the view reads, none drawn, `changes_unread` true |
| `ticket.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | public, in the MANIFEST |
| `ticket.missing.json` | 404 | `type`, `title`, `status` | public, in the MANIFEST |
| `ticket.ready.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | public, in the MANIFEST |
| `ticket.running.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | public, in the MANIFEST |
| `ticket.phase.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | recorded only: a ticket in a plugin's phase, kind `phase` and its label's name in `state.phase` (tehas-obeya#124) |
| `ticket.stopped.json` | 200 | `factory`, `issue`, `title`, `url`, `you`, `managed`, `state`, `lock`, `waits`, `question`, `stop`, `actions`, `chat`, `assistant`, `logbook`, `pending`, `progress`, `walk`, `text`, `millwright`, `preview` | recorded only: a stopped ticket and its `stop.answers` (#1562) |
| `tickets.json` | 200 | `factory`, `managed`, `generatedAt`, `age`, `tickets` | public, in the MANIFEST |
| `tickets.left-out.json` | 200 | `factory`, `managed`, `generatedAt`, `age`, `tickets`, `left_out` | recorded only: two open tickets the last sync could not read, in `left_out` with why ("What an answer left out") |
| `tickets.phase.json` | 200 | `factory`, `managed`, `generatedAt`, `age`, `tickets` | recorded only: a row in a plugin's phase, with `state.phase` (tehas-obeya#124) |
| `tickets.unread.json` | 200 | `factory`, `managed`, `generatedAt`, `age`, `tickets` | public, in the MANIFEST |
| `who.factory.json` | 200 | `account`, `code_host`, `login`, `can_read`, `can_file`, `visibility`, `allowed` | public, in the MANIFEST |
| `who.json` | 200 | `account`, `code_host`, `login` | public, in the MANIFEST |
| `who.not-on.json` | 404 | `type`, `title`, `status` | public, in the MANIFEST |
| `withdraw.json` | 200 | `number`, `closed` | public, in the MANIFEST |

**The answer press** (tehas-obeya#61, tehas#2782). tehas 2.0 retires the
tick box as a way to answer the factory, and a question is answered through
its verb `tehas answer`. The answer action of `POST
/annex/obeya/f/<factory>/ticket/<n>/act` takes the press:

```json
{"issue": 434, "choice": "option:2", "by": "jules"}
```

- `issue` is the route's ticket.
- `choice` is `retry`, `retry-text` or `park` for a stopped ticket, and
  `option:<k>` (from 1), `update` or `end` for a planning question: the
  `choice` of one of the ticket's `answers` (below). `text` with `"text":
  "<words>"` is a planning question's answer in words, an answer of its
  own: `text` comes with no other choice. The words are at least one byte
  and at most 1 MiB, as tehas reads them
  (`factory_api::factory::TEXT_MAX`). A reply to the planner stays its own
  press, `{"kind": "reply", "text"}`.
- `by` is the person signed in, since tehas trusts `--by` as the host's
  caller. A `kind` of `answer` may come with the press.
- The workshop runs the factory's `tehas answer <n> <choice> --by <by>
  --json`, or `tehas answer <n> --text - --by <by> --json` with the words on
  standard input (through the gate's, never in an argument), as the
  factory's user, through `factory_api::factory::Factory`.
  Once recorded, the answer waits as `pending` until the factory's next poll
  acts on it, and the same answer sent again meanwhile is refused, as every
  press is.

**The answers a ticket offers** (#1562). The ticket's view gives the
choices of the question it waits on, from the factory's `tehas question
<n> --json` (`factory_api::factory::Factory::question`), never from a
comment's text:

- `question`, while a planning question waits: `{"answers": [{"label",
  "choice"}], "why"}`;
- `stop`, while the ticket is stopped and needs a person: the same, with
  the stop's choices. It is null otherwise, as `question` is.

Each answer is one choice tehas lists, in its order: `label` the words a
person sees, `choice` the word the press sends. A question of the other
kind, or none, offers no answer. `why` is null when the answers may be
pressed, or the sentence that says why not: the factory's features (below),
an account the factory takes no work from, "The question is answered
already." when the factory asks nothing, or "The factory's question could
not be read just now. Look again in a minute." The workshop's own buttons
send the press of an answer's `choice`.

**Only by `tehas answer`.** Industry 2.0 answers a question through the
verbs alone. Whether a factory has them is read from its feature words
`answer` and `question` (`factory_api::ANSWER`, `factory_api::QUESTION`) in
`tehas api --json`, never from its version; the sync reads the features
with the factory's start order, at most every ten minutes. Both are in
`factory_api::NEEDED`, which every tehas from `factory_api::LOWEST`
(v2.0.0-alpha.1) lists, so a factory that lacks one is not synced at all.
Before anything runs, an answer press is refused with 503:

- before the sync has read the features, "The factory's features have not
  been read yet. Try again in a minute.";
- when they were read and lack a word industry needs, "This factory's
  tehas lacks \"<word>\", so industry does not manage it.", naming the
  first it lacks.

No answer press writes on GitHub. The view runs the same decision, and
greys its answers out with the same sentence in `why`.

Every status the press sends, each a problem whose `title` is its
sentence but 200:

| Status | When | Sample |
| --- | --- | --- |
| 200 | Recorded: the ticket, with `said` | `act.answer.recorded.json`, and in words `act.answer.words.json` |
| 400 | A body that is not the press (another field, a field of another type, another `kind`, `text` with another choice, `text` as the choice with no words, or no `by`), a choice tehas does not take, another issue than the route's, or words that are empty or over 1 MiB | |
| 403 | `by` is another account than the one signed in | `act.answer.not-yours.json` |
| 409 | The person's account is not one the factory takes work from (checked here, and tehas's 78) | `act.answer.not-allowed.json` |
| 409 | The factory is kept by labels alone | |
| 409 | The same answer waits already | |
| 409 | No question of that kind waits, or it does not offer that option (tehas's 3) | `act.answer.nothing-waits.json` |
| 502 | The factory did not keep it: its store failed (tehas's 1), it refused an argument (64), or the gate failed | |
| 503 | The workshop has no way to the factory, or has not read its features yet, or read them and found one industry needs missing (each with its own sentence, above), or has no place to ask the factory just now; nothing was sent | |
| 504 | The gate did not answer in time: the answer may be recorded, and the ticket shows it on its next look | |

The press is public from industry 2.0.0. The ticket page's own press,
`POST /api/<factory>/ticket/<n>/act`, takes the same body. The old answer
press, `{"kind": "answer", "choice": "<box>"}`, is gone ("Changed in 2.0").

The gateway's answers to Obeya are recorded in
`crates/gateway/tests/samples/` (`crates/gateway/tests/it/samples.rs`):
stop, tool calls with their arguments as text and as an object, `length`,
no usage, a 429 and a 503 passed on, and the gateway's own 503. They are
recorded only. A model server's answer reaches the caller with its status
and body as they came, 429, 503 and 504 included. Four things are excepted:
a 502 while another server of the pool is left, which moves the call to
that server; the usage chunk a stream carries because the gateway itself
asked for it, which is read for the record and not sent on;
`GET /<pool>/v1/models` of a pool whose servers name their models, which
the gateway answers itself with the list merged from the servers that
answer; and the hop-by-hop headers, which are not sent on. The gateway's
own answers are the `gateway-status` lines. The merged list aside, if no
answer has begun 110 seconds after the gateway has the whole call, however
many model servers were asked, the call ends with a 502 that carries
`x-should-retry: false`; a call that asks for its answer in one piece, a
`POST` of a JSON object without `"stream": true` to `chat/completions`,
`completions`, `responses` or `messages`, has 29 minutes. An answer that has
begun is never ended by this. Each call that ends so counts as 32,768 tokens
against the budgets of its factory and its pool, one with a person's key
against none. So a model server that hangs can use up a budget and so stop
new cycles. The answers under a pool's `/v1` keep the shape
model servers use, as model clients and SDKs read it; the one answer outside
it, the fallback for a path that is no pool's `/v1` path, is the one error shape of #2093, `application/problem+json`
with `type`, `title` and `status`, and no `error` (#2187). The two
shapes are the
`gateway-content-type` lines. The line
`gateway-passthrough model-status` names the pass-through, and the relayed
samples are what pins it: `samples.rs` answers with a fake server's status
and fails when a relayed sample's differs from it, which is the gateway
making one up.

The model listener and the sessions' relay serve within limits, whose numbers
are the constants of `crates/net/src/listen.rs`
and internal: how many connections are open at once, for the model listener
also how many from one address, 30 s for the head of a connection's first
request, and 150 s from the end of an answer to the end of the next request's
head, so a connection kept open with no request is closed after that. An
answer under way has no time limit while its reader takes it; a connection
whose reader takes too little of a waiting answer for minutes is closed. A
caller past a limit reads a `503` as `application/problem+json` with `type`,
`title` and `status` and a `retry-after`, before any route (from the relay as
plain text, as its other refusals), or finds its connection closed with no
answer when many are refused at once. In both cases nothing of its request
was read as a call: it may send the same request again.

## What is internal

Internal names may change in any release. Each ships in the same release as
whatever uses it.

- `industry-millwright`, the `mw-*` scripts and `skills/millwright/scripts/`.
  They are versioned with the skill (Decisions). Their medium bugs are still
  required for 1.0.
- `industry-workshop`. Its `industry` verbs are public.
- `industry-mcp` and its tools. They are internal, not part of the 2.x
  contract, and the millwright's agent is their only caller.
- The gate's own words, what `millwright-gate` runs from
  `SSH_ORIGINAL_COMMAND` (`status --json`, `live --json`, `usage --json`,
  `factory drain|undrain|hold|api|status|disk|clean|history|order|plugin-skills|plugin-approve|answer|question`). The
  workshop calls them, and `industry upgrade` updates both sides together.
  `factory plugin-approve` refuses a factory whose `tehas api` lacks
  `plugin-fleet`, and every other while tehas-app/tehas-factory#3301 builds
  the factory's approval command.
  The command `industry millwright-gate` and its flags are public. Decided,
  see "Borderline names".
- The workshop's sockets and what they answer, each handed over by systemd
  ("The queue command asks on a socket of its own"). These are open to one
  user each: `ui`, for the Interface's program, and a `mill-<id>` for each
  factory, where `industry-workshop queue` asks for that factory's sessions.
  The last is `annex`, port 811
  of the workshop's container, for the annexes and the senders. The routes
  they ask are public, the port is not.
- `industry settings pull` and `industry settings finish-pull`, which only
  `industry-pull.service` runs: the pull, which checks a merged commit
  before it moves the checkout there (#3458), and the end of a `git pull`
  that failed. The release writes that unit too. The pull's file
  `refused.json` in its state folder, and the liveness part `settings
  pull` the loop raises from it, are internal as well.
- `industry workshop lock`, which only `industry upgrade` runs, of the release
  it puts in place: the file its `workshop create` locks. That `create` is told
  to wait for its turn by `INDUSTRY_WORKSHOP_CREATE_WAITS=1`.
- `industry read leave`, which only `industry upgrade` runs, on the way to a
  release before 2.4, and `industry read pass`, which only
  `industry-read-pass.service` runs. The other verbs of `industry read` are for
  people and are being built.
- The workshop's pages, their scripts' routes (`/api/<factory>/ticket/*`,
  `/api/<factory>/lines` and the like), `/factory/<name>/*`, the host site's
  ticket page and its API, `/usage.json` and `/live`.
- The `MW_*` keys of `millwright.env`, versioned with the skill
  ("Borderline names" 6). The file's name is public. `[workshop]
  pass_minutes` is the pass interval of each factory whose
  `millwright.env` sets no `MW_PASS_MINUTES`; a factory that sets it
  runs on its own.
- Environment names that are not secrets: `INDUSTRY_BY`,
  `INDUSTRY_WORKSHOP_PI`, `INDUSTRY_VERSION`.
- tehas's labels industry writes (`tehas:ready`, `tehas:blocked` and the
  others): tehas owns them, in `host/labels.tsv`.
- The markers industry only reads: `<!-- tehas:park ...` and
  `<!-- pi-rukas:handoff ...`. They are tehas's and pi-rukas's.
- State and store shapes, the gateway's records file and its gaps file, the archive's layout
  under `[archive] dir`. The `remanufacture-<project>.json` that 2.2 and
  before wrote stays where it is ("Remanufacture is removed").
- provision's machine port and its Incus adapter: `Machines`,
  `MachineState`, `MachineHost`, `BridgeProbe`, their values and `Fault`,
  `IncusMachines` and its transports, and the fake world behind the
  `fakes` feature. Only industry's own crates call them ("Changed in
  2.0", "Incus goes through the machine port").
- factory-api's argument builders, the shell quoter and the three free mcp
  readers (`mcp::history_line`, `mcp::session_ended` and
  `mcp::status_of_health`). Only industry's own crates read them, and those
  ship in the same release, so they may change or go in any 2.x release.
  The names stay `pub` in the code (see "What is public" and "Changed in
  2.0").

## What is building

A building feature may change or go until the release that ships it. Its
names are not on the list, and those the code already has are in the
generator's `NOT_PUBLIC` as building.

- The Kubernetes backend. It is in the spec and the README only.
- Spend limits beyond the token budgets.
- Messages between factories (#660 to #671).
- The merge queue (`docs/specs/2026-11-05-merge-queue.md`, a draft).
- The change watcher and webhooks (#1402, #1403), with tehas#2436.
- Field reports from tehas-om (`docs/specs/2026-11-21-om-intake.md`):
  `industry om intake`, a factory's `[om]`, the `om` and `om:p1` to `om:p3`
  labels and the `<!-- tehas-om fingerprint=<fingerprint> -->` marker, and
  the `industry-om` units. Deployed nowhere yet.
- Plugin skills: `factory_api::PluginSkills`, `Skill`, `ChatHost`,
  `plugin_skills_args` and `Factory::plugin_skills`, over tehas's
  `tehas plugin skills --json`. tehas 2.0 keeps that command outside its
  frozen surface and 2.1 reshapes it, so these stay building until tehas
  ships plugins. The route Obeya reads them through, `GET
  /annex/obeya/f/<factory>/skills` (tehas-obeya's `crates/obeya/src/industry/http.rs`),
  stays public, under one rule for all of 2.x: its answers only gain
  optional fields (tehas 2.1's tools, `entry`), a name or its meaning never
  changes, and a reader ignores a field it does not know. Industry passes
  on a field tehas adds as tehas printed it.
- The factory's adapter row (#2506): `factory_api::AdapterRow`,
  `AdapterState` and `plugin_args` and `Factory::plugin_read`, over the
  plugin of kind `adapter` in the `plugins` array of tehas's answer to
  `tehas plugin --json` (tehas `api/plugin.schema.json`), and the
  `adapter` field of a factory's row of
  `industry status --json` (`api/status.schema.json` and the samples). The
  read is only ever a read: it asks `tehas plugin --json` alone, pushes no
  plugin line and turns nothing on, and a factory that refuses it keeps
  its answer as `unreadable` with the reason. Building with the plugins,
  until the tehas release that ships the row: the row's shape may still
  move there, and industry's reader of it stays out of the list (the
  generator's `NOT_PUBLIC`). The view field is written always, so the
  status keeps its closed shape; a reader of the view may ignore it while
  the row is building.
- Plugin event delivery: **specified, not delivered**
  (`docs/specs/2026-11-24-plugin-delivery.md`, plan I11). How an event
  reaches a plugin (tehas's envelope as JSON, held to tehas's
  `api/event*.schema.json`; a notify run after the fact, or a gate that may
  hold the step, each with a time limit) and each event as a `hook:` grant
  a person reviews, checked again on every install, enable and pin move.
  Plugins are off in 2.0.0 and the owner has promised no plugin surface
  yet, so industry 2.0 promises none of it: no command, setting, field,
  schema or grant word, and `api/surface-2.0.txt` names none. Industry
  delivers no event to a plugin, and its own events reach none.
- The shaping read, `factory_api::Shaping` and its fields (`section`,
  `skills`, `labels`), what a chat host appends to its system message from
  the plugin skills. `PluginSkills::shaping` builds it, so it is building
  in 2.x with the skills it serves.
- Machine setup: `[backend]` (`image`, `kind`, `platform`, `project`,
  `release_repo`, `user`) in industry.toml and `[machine]` (`packages`,
  `ssh_keys`) in factory.toml. Building in 2.x, so machine setup can move
  to tehas-infra before 3.0 (the owner, 2026-11-25). They work as before; a 2.x release
  may change or move them. `kind` takes `incus` only today: another kind
  is refused, so a new one is an addition. When machine setup moves, its
  names join tehas-infra's contract, not this list.
- The sandbox, a person's own session on a factory's line (epic #1843):
  `[sandbox]` (`idle`) in industry.toml and `[sandbox]` (`enabled`) in
  factory.toml. The settings check reads and checks them, and nothing
  else reads them yet: they stay building until the release that lets a
  person in, and may change until then. The refusal of a factory named
  `sandbox` is not building: it is live now ("Changed in 2.1", "No
  factory may be named `sandbox`"). Its sessions on a factory,
  `tehas session` (tehas-factory #3427 and #3428, building on tehas's side
  too): `factory_api::session` (the word `sessions`, the answers and the
  argument builders), `Status::sessions` and the `Factory::session_*`
  methods, which industry-loop's `place` and `sweep` call (#1848, #1849).
  `factory_api::fake`, the fake factory their tests use, is behind the
  crate's `fake` feature and internal. github-client's way to act as
  the person, `ports::PersonTokens` with `person_tokens`, `DeviceClient`,
  `DeviceCode`, `Polled`, `Fresh`, `TokenFault`, `Kept`, `due` and
  `RENEW_LEFT` (#1846), is building with them: nothing calls it yet, and
  its first caller, the front door, may change it. So is the secret
  `INDUSTRY_SANDBOX_TOKENS_KEY`, the key the people's refresh tokens are
  sealed with, which `industry init` generates once industry.toml has
  `[sandbox]` (the generator's `NOT_PUBLIC`).
- The plugins industry offers, its list (#1758,
  `docs/specs/2026-12-07-plugin-page.md`, "The available list"):
  `[[plugin]]` (`name`, `repo`, `commit`, `ceiling`, and optionally
  `version`, `grants` and `factories`) in industry.toml. The settings hold
  a person's yes (#3232): `grants` is what they agreed to for `commit`,
  within `ceiling`, `version` is what the commit was then, with no `v`, and
  `factories` names where the plugin is on. An entry that names a factory
  without `grants` is refused; `grants = ""` is the yes to a plugin that
  asks for none. Left out, the plugin is on nowhere, so a new factory has
  a plugin off unless an entry names it. The yes is for the entry's
  `commit`: whoever moves the commit gives it again, for the new one.
  `industry plugin list` says what industry.toml lists and where each is on.
  `industry plugin disable` takes factories out of an entry's `factories`,
  in a clone of the settings, and leaves the rest of the entry. The plugin
  is out of the factory's settings with its next push, which writes only
  the plugins that are on for the factory (#3224): a create, with the
  factory drained, or an upgrade to another tag without `--no-drain`. An
  upgrade of a factory that is at its tag pushes nothing, unless one before it
  failed after its drain, or left plugins switched off: then it makes that
  push. While this release gives no factory a plugin, both commands say that it
  gives none.
  `industry plugin enable` turns a plugin on for the factories named, or for
  all there are, and `industry plugin update` moves its version, for the
  factories it is on for. Both ask the plugin's repository for the commit of
  the tag `v<version>` and for `tehas-plugin.json` at that commit, as the
  check asks: https, no account, no redirect. They show the address, the
  commit, each thing the plugin asks for and what that lets it do, and the
  factories; `update` also what changed since the commit the entry has. They
  show the origins that the manifest declares, each address once, and at which
  a credential may go there (#3383), and refuse a manifest with more than 24.
  They grant none of them: which a plugin may reach is the factory's own rule.
  They are what the manifest names as origins, and not all that it may reach.
  What it may send there is not shown. Then
  they put one question, and only `yes`, typed at a terminal after it, is a
  yes to it. They write
  what was shown into the clone's industry.toml, all of it or nothing, and
  nothing when the file changed meanwhile. A new plugin is added by `enable`
  with `--from`, its https address with no capital in the host, and
  `--version`; its `ceiling` is what it asks for. For one that has `grants`,
  `enable` changes `factories` alone.
  Refused, with nothing written: a manifest that is another plugin's, does
  not read or names a version other than the tag's, one of an adapter, which
  comes with a release of tehas or an entry of its own and not by this list, an ask the tehas
  release that industry carries can't grant or that needs a grant of its
  own, and an ask over the entry's `ceiling`, which only a person's edit
  raises. So is a word that the tehas release of a factory is not known to take
  in a grants line, and a factory before v2.1.0-beta.5, which runs no plugins:
  by the `tag` in its `factory.toml`, for each factory that `enable` adds and
  for all the plugin is on for with `update` (#3382). `enable` also refuses
  a tag that was moved and an ask the entry's `grants` lack. A `model:`
  number is written as the lowest of the ask, the entry's and the ceiling's.
  A factory runs plugins only where its own `instance.env` sets
  `TEHAS_PLUGIN=on`. It serves a view or an action only with `TEHAS_DOMAIN`
  and `TEHAS_PLUGIN_ACCESS` there too, and may refuse every command without
  them. These commands never write that file. They name what is missing in it, unless the change is
  refused, from the first release that gives a factory plugins. `enable` refuses to add a factory that has plugins
  switched off; one that is in already is only named.
  `--yes <commit>`, all 40 digits, is a yes without a question. It has to be
  the tag's commit, and covers only what the entry's `grants` have and, for
  `update`, the manifest before asked for too: no new plugin, no entry nobody
  granted, no origin that is new, that a credential may go to only now or of
  which the manifest says another thing at the same address, no
  moved tag, no version older than the entry's, and none where
  the entry has no version. It does cover another factory for what is
  granted. A private repository is not read over the network, and the
  refusal names `--clone DIR`. With that both read a clone a person made with
  their own account, and ask no network (#3255): the commit of the clone's tag,
  which is the clone's own word and said to be, and the manifest by that
  commit's object, never by the files in the folder. Each object that the
  manifest is read by is held to its name, and no program that the clone's
  settings name runs. The address of a new entry is `--from`, or else the clone's `origin` as it stands, which is
  refused where it is no address an entry may have. The question shows an
  `origin` other than the entry's address, but not one that can hold a
  password. The two exit 0 when the change is written or there
  is none to make, 1 when it is refused, and 78 when the settings don't load.
  An entry with a `version` is held to its repository's tag `v<version>`,
  which git is asked for over https with no account. The settings check asks
  for every entry, and `industry factory create` and `upgrade` for those that
  are on for the factory, before they touch anything, an upgrade also when it
  then finds the factory at its tag already. An upgrade that writes a new tag
  reads the settings again, and asks again before its drain when their plugins
  are others by then. `industry upgrade` runs the check. All judge alike: a
  tag at another commit or no such tag refuses the entry. With no answer it
  passes, with a note, when the host's record has this version of this
  repository at this commit; else it is refused, and the refusal names the
  command that confirms it. The repositories are asked at once and get 10
  seconds; one that has not answered by then gave no answer. A redirect is
  not followed and is no answer either: write the repository's own address,
  which on GitLab ends in `.git`. Nor is an empty one: a repository with no
  commit on its default branch and no such tag tells git nothing, so a tag
  deleted there reads as no answer and not as gone. An address with an empty, `.` or `..` part
  is refused by the load; one slash at its end may stay. The check,
  `industry factory create` and `industry factory upgrade` refuse with 78,
  `industry upgrade` with 1. The record is
  `/var/lib/industry-plugins/confirmed.json`: root writes it and anyone reads
  it. `industry settings check` run as root, and so `industry upgrade`, writes
  it when a repository answers: a version at its commit is put in, in place of
  the same version at another commit, and a wrong one taken out. A push runs
  as the `industry` user and changes nothing in it, so a plugin is confirmed
  for later by a check run as root, or by running `industry upgrade` again
  where the program on the host is older than the one that refuses. An upgrade
  that failed after its drain asks again when it is run again: if the
  repository is down by then and no check run as root confirmed the version,
  it is refused and the factory stays drained. The refusal names both ways
  out: the check to run as root once the repository answers, and if the
  factory is right as it is, `industry factory undrain`. That takes the
  upgrade's mark off as well, so a later upgrade to the same tag does not
  finish the one that failed, unless a plugin is switched off. A record that
  does not parse confirms nothing and is left as it is, which is said: move it
  away to start anew. An entry
  without a `version` is held by its `commit` alone, which the check says. A
  repository that wants an account, as a private one does, leaves its entry to
  its `commit` too, on any machine, with a note to look at the name: a code
  host answers the same for a repository that is not there (#3255). The note
  also says at which other commit this host was told the version is. The
  version is held to the tag only when industry fetches the code for a
  factory, from the code host of the adapter's app; on another host nothing
  holds it.
  A create, and an upgrade to another tag without `--no-drain`, of a factory
  from a release put its plugins in last (#3309, #3315). Until then the
  factory has those it runs, as far as `grants` still gives each right they
  have; an upgrade switches them off for its move with `TEHAS_PLUGINS_OFF`,
  which keeps their code. Then industry writes the lines of the settings and
  runs the factory's `tehas update` at the tag it has, which puts plugins in
  and takes off those that are off. A plugin whose code strangers are not
  shown is fetched by industry, when its repository is on the code host of the
  adapter's app: with a token of that app for that one repository, contents
  read, held only while git runs, at the commit of the entry. It goes to
  `tehas plugin take` of the one factory the entry is on for, and needs a
  factory whose `tehas api` lists `plugin-take`. A factory that is busy (75)
  is asked three times, a minute apart.
  Where industry can't get that code or hand it over, the version in force
  stays, if `grants` still gives every right it has; else the plugin goes off,
  and with none in force it is left out. A plugin that the factory itself
  can't fetch, or refuses, such as one that needs a later release, is not in
  force either, and its older version is gone. None of this stops the create
  or the upgrade, which then exits 1 and names each such plugin with the
  reason. An upgrade that fails before its end may leave plugins switched
  off, and says so. A drain, a create and an undrain put them in again. A
  push to a factory that does not answer which plugins it runs stops, as a
  plugin taken for not running could lose its code. So does one to a factory
  whose own settings on its machine do not load, `instance.env` or
  `~/.config/tehas/env`: put that file right there. A factory that has no
  `instance.env` was never set up, and runs none, as does one whose release has
  no `tehas plugin`. A factory with no plugin on for it in the settings is
  stopped by none of the above. A tehas release before v2.1.0-beta.5 runs no
  plugins, and a line for them in `instance.env` can stop every command of it.
  So a create or an upgrade to such a release, and an upgrade from one unless it
  is from a checkout, is refused (78) before its drain where the factory's own
  `instance.env` sets `TEHAS_PLUGIN` to another value than `off` or `0`, or gives
  a value to any other name that starts so, or where a push would write a
  plugin's lines there. Take those lines out, and the plugins off, move the
  factory to 2.1 or later, then put them back. One word in a plugin's grants
  that the factory's release does not take stops every command of it too. So
  the push asks, for the release the factory goes to, and for the one it runs
  unless the factory is from a checkout, whether it takes each word of the
  plugins that are on for it, and is refused (78) before the drain where it does
  not (#3382). So upgrade the factory first, and then give it the new grant: a
  tag changed in the settings is not enough. A factory whose `tehas api` names no
  release is judged by the one it goes to alone. The vendored kit's manifest reader says from which release a word
  is taken. A word it knows no release for is refused at every release, and by
  `enable` and `update`. The push does
  not judge a tag that is no release. A factory
  runs plugins only where its own `instance.env` sets `TEHAS_PLUGIN=on`: with a
  plugin on for it and that line missing, a create or an upgrade is refused
  (78) before its drain. So it is where a plugin has a view or an action and
  the factory lacks `TEHAS_DOMAIN` or `TEHAS_PLUGIN_ACCESS`, without which it
  serves neither and may refuse every command. A factory whose `instance.env`
  sets `TEHAS_PLUGIN_COMPONENT_MAX` to another number than 33554432 is refused
  the same way at tehas v2.3.0-alpha.3 or later, with a plugin on for it or not:
  industry does not hand that number to the plugins' unit on the machine, and
  the factory installs nothing where the two differ. A `--no-drain` upgrade writes no settings and switches
  nothing off, so a plugin the new release refuses ends it with exit 1. A
  factory from a checkout gets the lines alone, and its own `tehas update` does
  the rest.
  Only `enable` and `update` compare `grants` with what the plugin asks for:
  in an entry written by hand, write only what it asks. An empty `ceiling` is
  that of a plugin that asks for nothing, which can be granted nothing. The
  settings check and the push (install, upgrade and the config check) read
  the list, the check naming each entry's place and the key and never a
  value. The push writes plugin lines only when the vendored kit's
  feature words list `plugin-fleet`; the v2.1.0-beta.3 kit's do not, so it
  writes none. A factory's
  `instance.env` may not name `TEHAS_PLUGINS`, `TEHAS_PLUGINS_OFF`,
  `TEHAS_PLUGIN_GRANTS_<NAME>` or `TEHAS_PLUGIN_ORIGINS_<NAME>`,
  but in a comment line: the list says what is on (#1760). The list stays
  building until
  the industry release candidate that ships plugins, and may change until then (the generator's
  `NOT_PUBLIC`).
- The gateway's adapter listener (#1773), the factories' route to their
  suppliers under version 1 of the upstream protocol (tehas-factory's
  operator spec, part 10.4): `[gateway]` `adapter_listen`, `adapter_cert`
  and `adapter_cert_key` in industry.toml and `adapter_spki` and
  `[[adapter_origins]]` in factory.toml, its `/v1/<class>/<host><path>`
  routes and the core-only routes, its headers and statuses, and its
  `adapter.jsonl` records. It looks for a settings pull that ended well at each
  connection and every five seconds, and reads the factories' settings again
  after one, so a changed `adapter_spki` counts with no restart. Settings that
  cannot be read keep the pins that were read last, and are read again every
  ten seconds. While the rows file cannot be read or looked at, its rows stay
  as they were read last, a pin that left the settings goes and a new one
  waits. It takes mutual TLS alone, on a socket of its
  own apart from the pool listener, and gates every request. The `none`
  and `person` classes forward, to the origins of the plugin's entry, each
  request on a row of that entry. A factory whose settings write the interim
  `adapter_origins` list is held to that list alone, and one that writes it
  empty reaches nothing (`person` goes to those whose `credential` is
  true, `none` to those whose `credential` is false; any other host is
  `403`, and so is an `adapter` request to a host without the
  credential, but for the read of a public file in version 2: a `GET`
  with no query and no body on an exact row of the entry for the files
  of an issue, which goes on with no token), after 10.3's address checks and with TLS from the webpki
  roots;
  the supplier's answer comes back with its headers by an allow-list, a
  `3xx` unfollowed, and each failure of the gateway's own is a `502`,
  `503` or `504` with `Tehas-Upstream-Error`. `adapter` and
  `mint/cycle` take an installation token the gateway mints as
  industry's App (`[adapter]` in industry.toml with
  `INDUSTRY_GITHUB_APP_KEY` in industry's secrets), narrowed to the
  factory's one repository and to exactly the permissions
  `Tehas-Permissions` names. Those names are GitHub's repository
  permissions alone; an organisation's or an account's (`members`,
  `organization_administration` and the like), a name the installation
  does not grant, or a level above its own, is `403` with
  `Tehas-Upstream-Error: permissions` before anything is minted. GitHub's
  refusal or failure of a mint, an answer that does not say the token is
  narrowed to the one repository and those permissions, or one in a
  content coding other than identity, is `502` with `mint`, with nothing
  sent upstream and GitHub's request id on the record.
  `adapter` goes to GitHub's API alone, with that token as its
  `Authorization`, and only on a path that is the factory's repository or
  under it, read percent decoded once and compared in any case, or on one
  of two routes off a repository. `POST /graphql`, GitHub's GraphQL
  endpoint, written exactly so with no query string, is forwarded with
  the minted token, narrowed to the one repository and the named
  permissions: GitHub refuses a write outside the one repository or
  beyond the named permissions, and a read of any private repository
  other than the factory's own, while a write inside them goes through.
  A GraphQL document can still read public repositories, public
  organisation, user and account data, and GraphQL's own search across
  them, as industry's App, on its rate limit, which the REST fence
  refuses; nothing parses the document.
  In version 2 the same address takes the stored queries of industry's own
  copy of the adapter's release and no other body: a JSON object of `query`,
  `operationName` and `variables`, each once, whose variables name the
  factory's own project alone. From 2.3 a query of that form whose variables
  name no other project, and whose name is not in the release's list or whose
  text is not the listed one, is `403` with `unknown-query`: the factory's
  adapter is of another release than industry's. Industry is updated first,
  then the factories behind it. A variable `owner`, `org`, `name` or `repo`,
  or a search the gateway can read, that names another project, and another
  form, is `403` with `board`. A body that is too large, not whole or late is
  answered as on every other path. The text of an unknown query is not judged
  for the project it names. Nothing is minted or sent for a query refused with
  either word, and no answer, record or log holds anything of the body
  (tehas-app/tehas-industry#3341).
  From 2.3 a factory's own certificate may ask `person` in version 2 for a dev
  session on a person's own login, with that person's token, on paths of the
  factory's own project alone (tehas-app/tehas-industry#3339): the project's
  facts, a commit's checks, a pull request's reviews, opening an issue,
  commenting on one, putting a label on and taking it off, making a label or
  changing one, opening a pull request, changing its title and text, and
  commenting on it, with the reads these methods make before or after their
  write: of the issue, of the pull request, of the comments of either, and of
  the pull requests of one head. A label whose name has a slash inside can be
  put on and taken off, the slash written `%2F` and the name in the one
  spelling the adapter host writes, and not changed. One whose name has a
  backslash, a `?` or a `#` can be put on and not taken off or changed. What
  is refused here breaks the path rules, and the request is `400` with
  `protocol`. In version 2 an escaped slash is taken in a label's name alone,
  for `adapter` and `person`: in the request that takes the label off an issue
  or a pull request of the factory's own project, in the read of that same
  path, and in the read of the project's label of that name. A name with a `%` or a `;` cannot be taken off or changed either, and
  the request is `403` with `destination`. The person's own account is read as
  before, whatever the method. Each of these methods has its own calls, by
  verb, path and the keys of the query. The body of the change of a pull
  request is one JSON object of `title`, `body` or both, each once and as
  text. Of any other `POST` or `PATCH` the gateway judges that the body has no
  content coding and that its kind, where it names one, is JSON, and not what
  it says. A body that comes with a `GET` or a `DELETE` is not judged and goes
  on. A request that is none of its method's calls is `403` with
  `destination`; a path that breaks the path rules and a body that is too
  large, not whole or late are answered as on every other
  path. Every other method is `503` with `not-served`, those that ask a stored
  query, a search, a merge or a branch among them. Nothing is sent for any of
  these refusals. The text of a `not-served` says why where the method is on
  the adapter's list for a person: of a merge, that a session behind industry
  merges in the browser. The method is the caller's own word, and the gateway
  does not know whose session it is: the factory's host answers for the token.
  The gateway keeps and logs no token and no login. The list may grow in any
  release.
  `GET /v2/app`, which tells a factory what industry's App is and holds on
  its project, names that release from 2.3: `adapter` is an object of
  `release`, its tag, and `operations`, the sha256 of the bytes of the
  release's `dist/operations.json` in 64 lower case hex digits. Where a
  factory's own list has that checksum, the two know the same queries. A reader
  passes over a member it does not know, so a factory of 2.2 reads the
  answer as before.
  `GET` of GitHub's issue search is forwarded only when its query string
  holds no raw `;`, its keys are `q` once and `page`, `per_page`, `sort`
  and `order` alone, each of those four with a value of ASCII letters
  and digits, and its `q`, with `+` as a space and percent decoded once,
  is UTF-8 with no `%` left and is these words, each after one space:
  `repo:<owner>/<repo>` first, `repo:` in lower case and the owner and
  name of the factory's own repository compared in any case; then only
  `is:` or `in:` qualifiers whose values are lower case ASCII letters and
  commas, and words in quotes. A quoted word holds one or more of the
  characters the factory's blueprint search sends inside quotes: visible
  ASCII and non ASCII letters and digits, less a quote, a backslash, a
  colon, `;`, `=` and `&`, so no white space, no control character and no
  non ASCII character but a letter or a digit. Every other path (another
  repository, a repository by its id, an organisation's, a person's,
  GitHub's own, any other method on `/graphql` or the issue search, an
  escaped spelling of either or a word after it, a query string on
  `/graphql`, any other search, a path that still holds an escape once
  decoded) and every other query (a raw `;`, another or a second `repo`,
  `org`, `user` or `owner` qualifier in any case, quoted, negated, in a
  group or after other white space, a boolean word, a second `q` before
  or after the first, a word in quotes outside that class, or one that
  does not read) is `403` with `repository`, with nothing minted or
  forwarded, and a body that says the request is not a path of the
  factory's own repository, a search of it alone or the GraphQL endpoint
  written exactly so. A
  token is kept per
  factory and exact permission set until ten minutes before it expires,
  or until GitHub answers a request that carried it with `401`. At most
  one token a minute is dropped that way for each factory, repository
  and permission set: until the minute is over the newest one stays.
  `mint/cycle` answers `200` with a JSON object of exactly four keys,
  in this order: `token`, the installation token as GitHub gave it (a
  string of visible ASCII, never empty); `expires_at`, its expiry as
  GitHub wrote it (a string, `YYYY-MM-DDTHH:MM:SSZ`, never null);
  `permissions`, the token's permissions exactly as GitHub answered
  them (an object of permission name to level string, no wider than
  asked, with GitHub's `metadata` at `read` beside the cycle's
  permissions, which a check against the bound must accept); and
  `repositories`, an array of exactly one object of exactly three keys,
  `id` (a positive integer, the repository's GitHub id), `name` and
  `full_name` (strings, `full_name` being `<owner>/<name>`, equal to
  the factory's own repository compared in any case), the factory's
  repository as GitHub named it. No key beyond the four is ever sent:
  `repository_selection` and `installation` are not passed on. It
  answers with `Content-Type: application/json`, `Cache-Control:
  no-store` and GitHub's request id of the mint as
  `X-GitHub-Request-Id`, within the cycle's bound (`contents` and
  `pull_requests` write, `issues` read; more is `403` with
  `permissions`), and never keeps the token; its record names the class
  `mint` and GitHub's request id. A GitHub answer that does not give
  the token, its expiry, its permissions and exactly that one
  repository with its `id`, `name` and `full_name` is `502` with `mint`,
  and nothing is answered in its place.
  `signin/exchange` takes `application/json` of exactly `code` and
  `redirect_uri` (an `https` URL, its scheme in lower case, with no
  port or a port from 1 to 65535 and no fragment), and any other body is
  that `400`. A
  body of the form is exchanged with the App's sign-in client
  (`INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` in
  industry's secrets, beside the App's key) at GitHub's web root alone,
  the code and the redirect URI as given, by `Tehas-Deadline`. The one
  redirect URI not sent as given is one on the host and port of
  `[workshop] url`, or on the chat's, where that `url` is `http`: GitHub is
  named the same address on `http`, which is the one registered for the App.
  One on the same host and another port is sent as given. It is
  answered `200` with `{"token": ..., "expires_at": ...}`, the person's
  token and its expiry, `Content-Type: application/json` and
  `Cache-Control: no-store`. A code GitHub refuses, by its word for a
  code wrong, past its time or used, `bad_verification_code`, in an
  answer of success, is `502` with `code`. A deadline that cuts the
  exchange is `504` with `deadline`, or `503` with `deadline` when no
  time is left to make it, and the upstream's own bound `504` with
  `timeout`. Every other failure is `502`
  with `signin`: a status not of success, read before any error word;
  GitHub's refusal of the gateway's own client
  (`incorrect_client_credentials`), of the redirect URI
  (`redirect_uri_mismatch`) or any other error word; an answer that does
  not read; and a token that never expires. The record of each exchange,
  good, refused or failed, names the class `signin` and GitHub's request
  id, of 1 to 128 visible bytes as on the other routes, beside
  `Tehas-Request-Id`; the record of an exchange cut before GitHub
  answered has no request id. The client secret never appears in an
  answer, and neither the secret, the code nor the token in a record.
  The fetch route, `adapter` to any host but GitHub's API (but for the
  read of a public file in version 2, above), `adapter` and
  `mint/cycle` with no App, and `signin/exchange` with no sign-in client
  are answered `503` with `Tehas-Upstream-Error: not-served`. A factory
  with an App of its own (`[adapter]` in its factory.toml) is answered
  `503` with
  `own-app` on `adapter`, `mint/cycle` and `signin/exchange`. That is the
  factory's own certificate: a row of the rows file on the same repository
  is industry's, and its `signin/exchange` is served. The workshop's row of
  the settings repository is served `POST /v2/mint/files` alone, for the
  token its checkout is pulled with: all else it asks is `403` with `scope`,
  as is all that a row of the workshop asks while the settings checkout
  names no repository, or for a repository that is not one of a factory in
  `[workshop] factories`, nor the annex's, nor one that the `millwright.env`
  of such a factory names in `MW_BACKLOG` or `MW_COMPONENTS`. A row of the
  workshop for a repository that only those two settings name is served
  `adapter` in version 2 asking the scope `agent` or `read`, and all else it
  asks is `403` with `scope` (tehas-app/tehas-industry#3131). The scope
  `agent`, on any row of the workshop, reads code and pull requests and
  writes issues, their comments and their labels. The issues' routes take
  a pull request's number too, so on a pull request a token of it can
  comment, label, retitle, change the body, close and reopen. It can not
  open a pull request, change its base, merge, review or approve one, push
  or tag. tehas's `open-change` goes by the pull requests' route alone, so
  it is refused over `agent`, a known issue
  (tehas-app/tehas-factory#5661). `edit-change` and `close-change`, refused
  on that route, are sent once more by the issues' route from the GitHub
  plugin v2.0.1 on. Where the repository of such a row is public and another
  project, backlog or component of the workshop is private, a request of the
  scope `agent` that is no read is answered `403` with `scope` and not sent,
  unless it puts on or takes off labels of tehas's or industry's own and
  does nothing else. `[workshop] public_text = true` lifts it. Whether a
  repository is private is what GitHub's answer to the mint says, or, where
  it does not, a read of the repository with the row's own token. The
  gateway goes by it for 50 minutes, so a repository that changes its
  visibility is held as it was for up to that long. Not said counts as
  public for the row's own repository and as private for the others, and
  settings that do not load count as a private one. The record's line of
  each request of the scope that is no read says in `visibility` where the
  row's own was said, `mint`, `asked` or `unknown`, and of one refused so
  has the `cause` `public-text`.
  From 2.3 a factory's own certificate may ask two words
  more in `adapter` in version 2, beside `full`, `session` and `read`, for
  the calls its supervisor makes for its containers: `cycle-lend`, which
  writes contents and pull requests and reads issues, actions, checks and
  statuses, and `cycle-issues`, which writes issues and reads metadata
  (tehas-app/tehas-industry#3290). By the issues' routes a token of
  `cycle-issues` can comment on a pull request, label, retitle, change the
  body, close and reopen it, as one of `agent` can; it can not push, merge,
  or open or approve a pull request. The two are asked nowhere else: a row of
  the rows file, of the host or of the workshop, is answered `403` with
  `scope`, and so is `POST /v2/mint/<scope>` for either. A word the gateway
  does not know is that `403` too, before anything is minted. Two answers
  come before the word is judged: a factory with an App of its own is
  answered `503` with `own-app`, and the read of a public file (above) goes
  on with no token, unless a row of the workshop that is held to certain
  words asks it by another. In
  version 1 their lists are no bound, and are `403` with `permissions`. An
  installation that does not grant a permission of the word at its level is
  `403` with `permissions`, and no other token is minted in its place. The
  gateway judges each request of a row of the workshop by one reading of the
  settings: a project, a repository those two settings name, or neither,
  which is held as the settings repository's row. The gateway reads that list
  while it runs, again when a settings file changed; while the settings do not load
  or name no factory, no repository is on it, the annex's neither. While git
  writes the checkout the list stays as it was read before. A git lock there,
  `.git/index.lock`, that is more than a minute old counts as settings that do
  not load once a settings file has changed, or where the gateway has not read
  them since its start. A change of the list decides the
  requests that come after it: one already judged runs on to its end, 120 s at
  most, or 600 s for a download. A factory's own certificate does not depend
  on it. The host's row of the settings
  repository, and of a repository whose files the settings have the host read
  (a `[[skills]]` entry, `[backend] release_repo`, an annex's, a `[[plugin]]`
  that is on for a factory), is served
  `POST /v2/mint/files` for that repository; any other row of the host, and
  every factory, is answered `403` with `scope`. The gateway reads those
  repositories from the settings while it runs too, by the same reading and the
  same lock; while the settings do not load, the settings repository is the
  only one. A row of the host whose repository is a plugin's alone is served
  those files and `/v2/app`, and nothing else: `403` with `scope`. One whose
  repository the settings name no more is served `/v2/app` alone, and so is the
  settings repository's own where its checkout does not name it and the settings
  give the host no work there. While the settings do not load, no row of the
  host but the settings repository's is given files, and each is judged by those that loaded
  last, those the gateway started with among them. Each `400`
  the listener answers itself, a request not of the protocol's form,
  carries `Tehas-Upstream-Error: protocol`: a refusal of its gate, a
  request body it does not take (over the cap, an encoding other than
  gzip or identity, gzip that does not inflate, a transfer coding other
  than chunked, a body that did not come whole), a request it cannot
  build again toward the supplier's host, and a request line too long or
  too slow. A `400` the HTTP parser sends by itself for a broken
  head carries no word. A supplier's `400` comes back without the word,
  and a `Tehas-Upstream-Error` a supplier sets never comes back.
  `Tehas-Permissions` is one or more `name:level` pairs by single spaces,
  each name of `a` to `z` and `_` and at most once, each level `read` or
  `write`, at most 16 names; any other value, on any route that carries
  it, is that `400`, before anything is minted or sent upstream. It serves
  one request per connection (keep alive is off) and refuses a request
  line with a raw `#`, or one too long or too slow, with `400`. It stays
  building, and may change, until the release that forwards every class
  (the generator's `NOT_PUBLIC`).
- The upstream a factory is given for the adapter listener (#1773):
  `[gateway]` `adapter_name` in industry.toml, the host name factories
  reach the listener by, and `adapter_cert_next`, the path of the
  certificate the listener moves to at its next rotation, which is read
  at load, as `adapter_cert` is, for its name, its key type and its pin,
  while the listener serves `adapter_cert`. `adapter_cert` and
  `adapter_cert_next` are named by an absolute path, read as it stands
  from the host's filesystem, or by a path inside the settings checkout:
  such a name is read beside the checkout the reader loaded, so every
  reader of the same settings, a workshop's own clone among them, reads
  the same tracked certificate from its own copy, and a name that leaves
  the checkout is refused; `adapter_cert_key` is named by an absolute
  path alone and no load reads a key, so no settings checkout holds a
  private key. The name is checked at load
  to the factory's shape (lower case labels of letters, digits and inner
  hyphens, 1 to 253 bytes, never an IP address in any spelling) and is
  set only with `adapter_listen`, whose port may not be `0`;
  `adapter_cert_next` is set only with the name. `adapter_cert`, and
  `adapter_cert_next` when set, must hold the name as a subject
  alternative name, exactly and with no wildcard over it, and the next
  must be of another key. In each file the sections are found by their
  BEGIN and END lines and only CERTIFICATE sections are decoded: every
  one must read, a section with no END line or begun inside another is
  refused, and a section of any other label, a private key's among them,
  is passed over undecoded, so the load never decodes a key section. The
  first certificate is the one checked and pinned, and its key must be
  one the load takes: RSA of 2048, 3072 or 4096 bits whose public
  exponent is odd and 65537 to 2^33 - 1, ECDSA P-256 or P-384 whose point
  is written uncompressed, or Ed25519. The load checks what the
  certificate shows, the key type, the curve, the RSA modulus size and
  the exponent; it cannot see how an RSA key was made, so a key the
  listener still refuses, such as one of more than two primes, is taken.
  For `adapter_cert` such a key is found when the gateway starts. The
  gateway does not load the key of `adapter_cert_next` until it is moved
  onto it as `adapter_cert`, so for the next certificate such a key is
  found only then, after factories already hold its pin. Make the next
  key the way the current one was made, of two primes if it is RSA,
  since the load cannot check it. Each refusal stops the command with
  `78` at load. From them industry gives a factory two instance.env
  lines, `TEHAS_ADAPTER_UPSTREAM=https://<adapter_name>`, with
  `:<port>` of `adapter_listen` unless it is `443`, and
  `TEHAS_ADAPTER_UPSTREAM_SPKI=<current>` or `<current> <next>`, the
  sha256 of each certificate's subject public key in 64 lower case hex
  digits, in the shapes tehas-app/tehas-factory#4665 takes. `industry
  settings check` says both lines once the name is set. The push
  (`factory create`, `factory upgrade` and the config check's render)
  writes them to a factory only when the vendored kit's feature words
  list `adapter-upstream` and the factory asked for the path: a factory
  takes it only where its own `factory.toml` names its adapter client
  pair, one of `adapter_client_cert` and `adapter_client_key` named
  means it asked. One of the two named means everything else stands as
  it was, refused by name when the other half is missing: never half the
  lines, and never a fall back while the factory asked. A factory that
  names neither is given no upstream whatever the words and the release,
  and takes the App key path as on 2.0: the path is still being built,
  GitHub Plugin cannot yet serve the reads a factory makes to poll,
  and a factory that has to work names neither. The v2.1.0 kit's do
  list the word, so it writes them for a factory that asked: with no
  upstream to give, create and upgrade of it stop with 78 before
  anything is pushed, and nothing falls back to the App key. A factory
  runs behind the gateway on tehas v2.2.0 or later, its pre-releases
  among them: in the machine industry makes, the adapter host of a 2.1
  release, and of v2.3.0-alpha.1 and v2.3.0-alpha.2, is given no client
  certificate. For such a release `factory create`, and `factory upgrade`
  to it, refuse a factory that names one of the two settings or both,
  with `78`, before anything of the machine is touched, and say to take
  them out or to give it another tag; the release a machine runs now is
  not refused, so an upgrade leaves it. `factory upgrade` to a 2.0
  release refuses them the same way, unless the factory runs a 2.0
  release already. The render is not refused
  either: it gives the four lines to a release that takes them,
  v2.1.0-beta.3 or later. All this holds whatever the
  vendored kit's tag: industry reads no factory's own words for this. A
  factory on a 2.0 release, or on a tag that is no release, gets
  neither line and keeps the App key path. The pair comes as a block of
  its own after the plugin block and before `TEHAS_MAX_CYCLES`, each
  value in double quotes, so a current and a next pin set one value when
  tehas sources the file. `factory create` and the render write it for
  the factory's tag. An upgrade writes it in the push after `tehas
  update` for the tag it moves to, and in the push before the update
  only when the release the factory runs then is one that takes it
  too: an older one stops on it. That push gives back the lines the
  factory's `instance.env` holds then, unchanged, as the next entry says. With the word listed, a
  factory that named its client pair, and no upstream to give (no
  `[gateway]`, no `adapter_listen`, or
  `adapter_listen` without `adapter_name`), `factory create` and
  `factory upgrade` stop with `78` and the reason before anything is
  pushed, whatever the tag, and the render fails the instance: neither
  line is written, and nothing falls back to the App key. A factory
  given the four lines is given no App key: `tehas setup` gets no
  `--app-id` and no `--app-key-file`, and no key file is pushed. Every push
  that writes the four lines, the push before `tehas update` included, removes
  the App key from the factory's `~/.config/tehas` under both names tehas
  reads, `github-app.pem` and `adapter-app.pem`, with every copy a setup or a
  push can leave beside them: `<name>.setup`, `<name>.new`, `.<name>.new`,
  `.<name>.setup.new` and `.tehas-key.*`. If `tehas setup` does not take the
  new files, the install puts the key back under each of the two names it had,
  with the factory's other files, and the copies stay removed and are not put
  back; the push before the update keeps nothing aside, as it gives the four
  lines only to a release that takes them. Until setup has taken the new files
  the previous ones, the key among them, stand in
  `~/.config/tehas/industry-kept`; a run that is killed leaves that folder,
  the next create or upgrade that installs stops at it, and only a person
  removes it. When the kit's words also list `adapter-upstream-login`, the
  word of the factory release that loads `TEHAS_BOT_LOGIN` from a pushed file,
  the block opens to a fifth and last line before `TEHAS_MAX_CYCLES`,
  `TEHAS_BOT_LOGIN="<slug>[bot]"`, under a comment that names it: the login
  the gateway's minted tokens act as, `<slug>` the slug of industry's App, the
  value quoted like the four above and holding letters, digits and single
  hyphens, up to 39, then `[bot]`. It is written exactly when the four lines
  are, by `factory create`, `factory upgrade` and the render, and never
  without them; with
  `adapter-upstream` alone the block stays the four lines under their
  own comment, since a release without the newer word refuses a
  settings file that sets it: v2.1.0-beta.3 takes the four and is never
  given the fifth. The render, which asks GitHub nothing,
  writes a stand-in login of the same form. Industry looks the login up
  from GitHub only for a push that will write the line, before anything
  is touched.
  The app ID is still written, as the factory still requires it: as
  `TEHAS_ADAPTER_APP_ID` for a release from v2.2.0-alpha.10, and as
  `TEHAS_GITHUB_APP_ID` before it, which tehas 2.2 and later still read with a
  warning on every call, and a later release ends that and says so one release
  ahead; the copy pushed before `tehas update` takes the
  new name only when the release it runs and the one it moves to both read
  it. A factory's `instance.env` may not hold `TEHAS_ADAPTER_UPSTREAM`,
  the `_SPKI`, `_CERT` and `_CERT_KEY` settings among them, nor
  `TEHAS_BOT_LOGIN`, whose line is industry's to write beside the four:
  the refusal reads the factory's own text alone, so the line industry
  writes itself passes. The check
  guards against a mistake, not against a file crafted to pass it, as
  the factory's own checks of this file do: the file is the operator's
  own code. It reads no shell grammar: once quotes, backslash newlines
  and carriage returns are taken out, text that holds the name is
  refused, an assignment, an `export`, a `declare` or a `readonly`
  naming it, an `eval`, a value, a comment and a here document alike. It
  reads the factory's lines as the push writes them too, each without
  its carriage return and without a line that sets only the app, and
  refuses, by its number, a line whose last backslash the push would
  make go on to another line than in the file. A name the shell builds
  from pieces the text does not hold whole, such as a backslash inside
  it, an ANSI-C string or a variable, is not refused. The settings check
  refuses it with `78`, naming only the name it matched, never its value
  or the text after it, and the push refuses it too. Rotation runs in
  this order: add `adapter_cert_next`; push every factory again, so each
  holds the current and the next pin; move the gateway onto the next
  certificate, which becomes `adapter_cert`; then drop the old one.
  Industry keeps no record of which factories hold the next pin and
  pushes none on its own: a factory is pushed by `industry factory
  create`, or by `industry factory upgrade` when it moves the factory to
  another tag. One already at its tag is pushed only when its last
  install did not end, or when it is drained and no record says that it
  did. `industry factory upgrade --no-drain` pushes nothing
  even when it moves the tag, so it gives no pin. To push such a
  factory, drain it, run `industry factory create`, then undrain it:
  `industry factory drain <project>`, `industry factory create
  <project>`, `industry factory undrain <project>`. Create runs on a
  factory that is already there and at its tag. Where the tag is older than the
  release that a factory with its settings in place runs, create is refused
  with 78 before it touches the machine, and names `industry factory upgrade
  --tag`, which goes back; the older release may still refuse there, where it
  can't read what the newer one stored. Where the factory says that it
  runs another release than the one its machine holds, that upgrade moves it
  from there. Where the factory names no release, the refusal first names the
  way to put the newer one right: a drain if the factory answers, the tag of
  that release, create and undrain. Where the machine is stopped, create
  starts it to ask, and where the tag is older it then stops with 1 and
  nothing installed. Where a raise stopped before it reached the factory,
  which still answers with the older release, create at that release's tag
  goes on. Create always installs the
  release again, its installer from a fresh folder root makes, an
  install the release's own script is built to run over, writes
  `instance.env` with the pins for the factory's tag, and
  removes an App key on the upstream path. It also runs `tehas setup`
  again, which is not proven safe under running cycles (the reason
  `--no-drain` exists), and it does not drain on its own. With the word
  listed, `industry factory upgrade --no-drain` is refused with `64`
  before anything is asked or touched, whatever the tags and whether
  the factory is on the path or not, since it runs `tehas update` alone
  and so no root step (below): upgrade it without `--no-drain`, which
  drains and undrains it on its own. With the word closed `--no-drain`
  is as it was. A factory not
  pushed again after `adapter_cert_next` was added holds the current pin
  alone, and loses the gateway at the move. It stays building, and may
  change, with the listener (the generator's `NOT_PUBLIC`, which holds
  the word too).
- The client certificate and key a factory is given for the adapter
  upstream (#2634), on the path the previous entry names: the vendored
  kit's words list `adapter-upstream`, the factory's release is
  v2.2.0 or later, and the factory asked by naming one of the two
  settings below: the two settings are the ask itself, and a factory
  whose `factory.toml` names neither never takes the path and keeps its
  App key. The operator makes them, and industry makes none
  and holds no CA. `factory.toml` names the two files on industry's host,
  `adapter_client_cert` and `adapter_client_key`, each an absolute path,
  refused at load with `78` when it is not. An upgrade checks them for
  every release the machine may run on, before anything of the machine
  is touched: the tag `factory.toml` names, unless that tag itself refuses
  the pair, the target it is given, the newest release a plain upgrade
  moves to, and the release the machine runs now, each before the bump; every check comes before the drain,
  the archive, the pushes and `tehas update`. On the path, `factory
  create` and `factory upgrade` read and check each file before anything
  is touched, and stop with `78`, naming the setting and the path and never
  a byte of either file, when: a setting is not set; a file is not a
  regular file (a link is not one, and the open refuses one) or does not
  read; the key file gives its group or
  others any permission, to read, write or run it; the certificate does not read as PEM, or the sha256 of
  its first certificate's subject public key is none of the factory's
  `adapter_spki`; or the key file holds no key section labelled with one
  of the three names the adapter host reads, `PRIVATE KEY`, `EC PRIVATE
  KEY` and `RSA PRIVATE KEY` (PKCS#8, SEC1 and PKCS#1): any other label,
  an OpenSSH one, a DSA one and an encrypted one among them, is refused
  as a missing one is, the refusal naming the three, and a key file
  holding a line that opens a section and does not read, its trailer of
  dashes other than exactly five, is refused too, saying that the opening
  line does not read, because the host's own reader stops on such a line
  before the section after it. Only those labels are read, and the key is
  never decoded. Each read stops one byte past the bound the adapter host
  reads that file at, 16384 bytes for the key and 65536 for the
  certificate, the host's `KEY_MAX` and `CERT_MAX`, and a longer file is
  refused naming the setting, the path and the bound; a file of exactly
  the bound is taken. When the command runs as root, each file opens only
  through root's folders, and only under this factory's own folder
  `/etc/industry/upstream/<factory>/`, held to it first by the setting's
  own text, split on `/` and normalised nowhere, and before anything
  opens, with nothing of the filesystem touched before the refusal: the
  value must begin `/`, and after it every part must be UTF-8 text and
  plain (not empty, not `.` nor `..`, holding no slash), the parts must
  begin `etc`, `industry`, `upstream` and the factory's name, followed
  by at least the file's name, compared on those parts and never on a
  string prefix of the setting's value, and the factory name itself is
  checked against the name grammar (not empty, no slash, not `.` nor
  `..`) before it joins the expected folder; a path outside that folder,
  one holding a `.` or a `..` part, one holding a doubled slash and one
  ending in a slash or in `/.` are each refused there naming the
  setting, the value as written and the expected folder, with the same
  words whether that path is missing, a folder or a link. The open then
  walks the path one part at a time from `/`, follows no link, opens
  each folder `O_DIRECTORY | O_NOFOLLOW` and the file `O_NOFOLLOW |
  O_NONBLOCK | O_NOCTTY`, each part relative to the folder already open,
  and requires every folder on the way, `/` included, to be owned by
  root, the file to be owned by root or by the user `industry`, and none
  of them to be group or other writable. The owner and the mode are read
  from the opened file. The uid of `industry` is the one `/etc/passwd` on
  the host gives; where it gives none, or one whose uid or group is 0, or
  does not read, the file must be root's. A file of another user is
  refused naming its owner and the owners that are taken. So one layout,
  files of `industry`'s in folders of root's, serves a command run as
  root with `--repo` and the same command without it, which runs as
  `industry`, and files of root's alone go on serving the
  run as root. A link found on the way
  is refused by the walk, which names the part that is a link, and the
  file's own part is looked at through the folder already held, with no
  link followed, before it opens, so a fifo, a device, a socket or a
  folder put in the file's place is refused as not a regular file
  without being opened, its type read from the opened file as well; and
  every checked part being plain and the walk following no link, the
  walked path equals the checked parts. Each
  refusal names the setting, the path part refused and why, or the path
  and the expected folder, never a byte of the file, and a process whose
  effective uid cannot be read takes this stricter rule too, with root's
  file alone. A process
  that is not root has no owner rule, and none is added: it reads files
  under folders of its own. Its read walks the path the same way, one
  part at a time from `/` with no link followed, opening each folder
  `O_PATH | O_DIRECTORY | O_NOFOLLOW` so a folder the user may pass but
  not list is walked, and refuses a link anywhere on the way by name,
  naming the part that is a link; a path that is not absolute, one
  holding a `.` or a `..` part, one holding a doubled slash and one
  ending in a slash or in `/.` are each refused naming the path as
  written and what is wrong with the part (an empty part, a `.` part,
  a `..` part, a part that is not UTF-8 text). The checks after the
  open stay as they were. The config check's
  render reads and refuses alike. An upgrade reads and checks both files
  again in its install, after `tehas update`, and the bytes the
  machine is given are that read's: a file changed between the reads is
  pushed as it is then, and one that fails a check then stops the upgrade
  with that check's error, the factory left drained. A key file that is
  not UTF-8 text is refused, naming the setting and the path. The bytes
  checked are the bytes the machine is given: the install writes the
  certificate to a new file in its own directory, which only its owner
  reads, and pushes it from there; the key goes from memory through a
  pipe, and no file of the host's temporary folder holds it. Both are
  written as root, uid 0 and gid 0, to
  `/etc/tehas/upstream/<user>/client.pem`, mode `0644`, and
  `/etc/tehas/upstream/<user>/client.key`, mode `0600`, `<user>` the
  backend's user, in that directory of root's alone, mode `0700`, made by
  a root step first. That step makes `/etc/tehas` and
  `/etc/tehas/upstream` root's, mode `0755`, when they are not there, and
  fails when one is there and is not a directory of root's that only root
  can write, changing the owner and mode of nothing industry did not
  make. From a release the files are pushed before the release's
  installer runs, which refuses a credential file that is not there; from
  a checkout, after the instance's files and before `bootstrap.sh root`. Nothing of them goes through the factory's home, and
  the factory's user can read neither. Both paths must pass the factory's
  path rule (`/`, then segments of ASCII letters, digits, `.`, `_` and
  `-`, none empty, and no `..` anywhere in the value): a backend user that
  would make one the rule refuses stops the command with `78` before
  anything is pushed. On the path the push writes four lines in place of
  the pair, in this order, each value double quoted, under one comment:
  `TEHAS_ADAPTER_UPSTREAM`, `TEHAS_ADAPTER_UPSTREAM_SPKI`,
  `TEHAS_ADAPTER_UPSTREAM_CERT` and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`, the
  last two naming the two paths. It writes all four or none: any refusal
  stops the command with `78` before anything is pushed and writes none.
  The same four values go to the factory's units, byte for byte the
  values of the four lines: from a checkout, `bootstrap.sh root <user>`
  is given `--upstream <url> --upstream-spki <pins> --upstream-cert
  <path> --upstream-cert-key <path>` after the user, and from a release,
  the release's installer is given the same four options before the user,
  to pass to its `bootstrap.sh` (tehas-app/tehas-factory#4677, part E).
  Each value is one argument, the two pins too, with no shell between.
  `bootstrap.sh user` and `bootstrap.sh check` get none, nor does adopt,
  and with the word closed every argument list is as it was. Off the
  path a checkout's `bootstrap.sh root` is given `--upstream direct`,
  which part E reads as no upstream on the unit, only when the machine's
  own `./bootstrap.sh`, the file the root step runs, names the upstream
  options in root's usage; the plain `bootstrap.sh root <user>` runs
  otherwise. A root probe asks the tree that question, running its
  script in a subshell so the script's own ends belong to the script
  alone: it reads that file in that tree, refusing a link as its last
  part and reading at most 1 MiB with one byte past it, and the tree
  takes the option when the file holds the root usage line that ends
  with the upstream usage variable and the line that opens the direct
  option's list; a link, a longer file, a missing file and any failed
  read give the plain call. A question that cannot run holds nothing, so
  the direct step is tried first: on a part E tree it renders the unit
  with no upstream and the plain step runs after it and changes nothing;
  on a tree before part E its `bootstrap.sh` exits `64`, the command
  stops there, the kept client files are put back, and the plain step
  does not run. The client files are removed after the root steps, so no
  unit loads one that is gone while it still names it; a root step that
  fails before the removal puts the kept files back. A tree given the
  plain call, and the installer of a release that does not take the
  upstream, are given none of the four: a `bootstrap.sh` that names none
  of them refuses any option of the upstream's with `64`.
  An upgrade pushes the files in the install after `tehas update`, never
  in the push before it. With the word listed, every upgrade from a
  release, to one whose `bootstrap.sh` has the `plugins` part, runs the
  root step below, and only after this run's own
  `tehas update` of the tag exited 0: a resumed upgrade runs that
  update again first, and when it fails again the upgrade stops there,
  drained and named by the update, running no step of the release; an
  install asked to run the step otherwise refuses by
  name. A create always installs the release from a fresh folder root
  makes with `mktemp`, and its installer renders the root's unit itself.
  It then runs the root step too for a factory on the path, and for every
  factory of tehas v2.2.0-alpha.9 or later, which reaches GitHub through
  its adapter host alone. Off the path tehas v2.2.0-alpha.16 is the first
  whose root step also writes the drop ins that lead the factory's units
  to that host. `~/tehas/current` is run, not read: the link lives
  under the factory's own home, which its login user can write; the
  update its tehas runs tells when root runs the root step, and nothing
  a login user can write decides what root runs.
  This holds whether the factory is on the path, moves onto it, changes
  its address, pins or client paths, leaves it, or was never on it. An
  upgrade with `--no-drain` runs no root step, so with the word listed
  it is refused with `64` before anything is asked or touched (above). A
  create always runs the release's installer: on
  the path the installer is given the four options and renders the
  root's unit with them, and off it the installer is given none of the
  four. A release that does not take the upstream is one
  before v2.1.0-beta.3, or one whose tag does not read as a version. Only
  the first of these has a `bootstrap.sh` that can know none of the four;
  the other may know them and still be given none. On the path a create
  puts on the client files, then runs the installer with the four
  options, then writes the new
  four lines. Off the path
  it runs the installer plain, then pushes `instance.env` with none of the
  four lines, then removes the client files if they are there. The root
  step of a create, where it has one, comes after these and before `tehas
  setup`: it looks for the instance, which is not there before the push.
  After it the create restarts the factory user's systemd manager, asked
  for as on an upgrade, below, since the step puts the user in the group
  that may reach the adapter host. An
  upgrade runs in this order: the push
  before `tehas update` carries the four lines the factory's
  `instance.env` holds then, byte for byte, read from the machine as the
  factory's user, and none when it holds none, so the units it runs keep
  agreeing with them; a file that sets some of the four and not the
  others, or one otherwise than the push writes it, stops the upgrade.
  Those lines are read for that push alone: whether root runs the root
  step is never read from that file, which the factory's user can
  write. Then `tehas
  update`; then the client files; then the root step; then, on the
  path and off it from tehas v2.2.0-alpha.9 on, the restart of the
  factory user's systemd manager, asked for
  only when the machine says the manager runs and its groups lack the
  group of the factory's own instance, the one the machine records at
  the factory's instance path. Drain the factory first: the restart ends
  every cycle that runs. The command asks which run, and where one does it
  stops, names the factory and says to drain it; then the new four
  lines, or none when the factory leaves the path; then the install's
  check and restart. `tehas update` runs as the factory's user and never
  renders the unit root owns, and the release's installer is not run on
  an upgrade, so the root step renders it. On the release route
  industry downloads the release of the tag the machine will follow,
  as `factory create` does, and checks on its own side that the
  tarball's sha256 is the one its `.sha256` names and that its
  signature holds against the vendored tehas key, before the bump and
  the drain: a refused release stops the upgrade with the factory
  undrained and `factory.toml` as it was, and the install after
  `tehas update` works from those bytes and downloads no release of
  its own. On that route the upgrade also asks both App logins, the
  factory's own and industry's, once before the bump and carries them
  to both pushes, so the push before `tehas update` and the install
  after it ask GitHub for no login; an upgrade from a checkout asks its
  App logins in its install, as before. Root makes a fresh work directory
  with `mktemp -d /root/tehas-plugins.XXXXXXXXXX`, and the step stops,
  changing nothing, when it is not root's with mode `0700` or when
  `/root` or `/` is not root's or is written by its group or others.
  When `mktemp` answers with anything but a directory of that template,
  the step stops before anything is pushed, and root removes each
  directory of the template's shape the answer names. The tarball is pushed into it as root's, mode `0600`, never read from
  a place the factory's user can write, and root unpacks it there with
  `tar --no-same-owner` once every entry is `tehas-<tag>` or under it
  with no `..`, refusing the archive whole otherwise. Root then runs
  `<work>/tehas-<tag>/bootstrap.sh plugins <user>`, each argument its
  own, with no shell between: on the path it is given `--upstream
  <url> --upstream-spki <pins> --upstream-cert <path>
  --upstream-cert-key <path>`, the values of the four lines, and a
  factory off the path at a release that takes the upstream is given
  `--upstream direct`. Those options are in a plugins slice only
  from the release that carries part E (first the content beta
  v2.1.0-beta.3, and the vendored kit is v2.1.0), and an older
  one refuses them with `64`, so a release before it is never given
  one: a factory off the path at a 2.1 release before it, whether it
  leaves the path or was never on it, gets the plain `bootstrap.sh
  plugins <user>`, which renders no upstream line. A release before
  v2.1.0-alpha.1 has no `plugins` part and ends the call with `64`, so a
  move to 2.0 runs no root step. What the part of a 2.1 release made
  stays on the machine: 2.0 reads none of it, and the next move to 2.1
  takes it up again.
  The work directory is removed whether the step succeeds or
  fails. A failed step, the plugins call among them, puts the previous
  client files back, leaves `instance.env`'s previous four lines, since
  the new ones are pushed only after the step, and stops the command
  with the step's error, never a byte of the key. When the plugins call
  succeeded and only the work directory's removal failed, the error says
  too that the root's unit carries what the plugins slice of the
  factory's tag rendered until the create or upgrade is run again. A
  factory leaving the path has its client files removed only after the
  step succeeds. A step that fails after the root step succeeded and
  before tehas has taken the new files (`tehas setup`, after which the
  kept copies are dropped) puts back the client files and the lines
  as well, but not the unit. A later failure, of the slice check or of
  starting the units and the router, puts nothing back: the new client
  files and lines stay in place beside the unit. Either way the root's
  unit carries what the plugins slice of the factory's tag rendered until
  the create or upgrade is run again, which puts it right, and the error
  says so. With the word closed every step and argument of an
  upgrade is as it was, and there is no root step: a create installs the
  release from its own fresh folder whatever the word. Before the push, root copies the
  directory aside to `/etc/tehas/upstream-kept`, puts it back when the
  installer or the apply fails, the files pushed removed when there were
  none, and removes the copy when it succeeds. With the word listed,
  a create or an upgrade whose release does not take the upstream removes
  both files as root if they are there, kept aside first in the same
  way, for a factory never on the path too: the step before it checks or
  makes `/etc/tehas` and `/etc/tehas/upstream` as above, so one that is
  not root's or is written by its group or others stops the command, and
  makes `/etc/tehas/upstream/<user>` root's with mode `0700`; with the word
  closed nothing under `/etc/tehas` is touched. A client certificate is
  rotated in this order: add the new certificate's pin to `adapter_spki`
  beside the old one (at most two); point `adapter_client_cert` and
  `adapter_client_key` at the new files; push the factory again, with
  `industry factory upgrade` when it moves the factory's tag, or else by
  draining it, running `industry factory create` and undraining it, as
  the previous entry says; then drop the old pin. Industry keeps no record
  of which certificate a factory holds and pushes none on its own when
  the files change. The two settings stay building with the listener (the
  generator's `NOT_PUBLIC`).

- An annex registered by settings (#3223): an `[annex.<name>]` entry with
  `repo` (`owner/repo`) registers an annex industry has no entry of its own
  for. `program` is `<name>`, the default, `tehas-<name>` or `<name>-<word>`,
  never `<name>-view` nor another annex's name or program, and at most 64
  characters. A name starts with a letter, is at most 26 characters and is
  none of industry's own names nor a project's `<project>-host`, and no
  project may be named `<name>` or `<name>-view`. The `url` is on a host of
  its own, a name and no address: not the landing site's, the sign-in's nor
  another annex's. Under the landing site's `<domain>` (it is at
  `industry.<domain>`) or the front's, it is on `<name>.<domain>` alone, as
  every other name there is industry's or a project's. Like Obeya's, it
  leaves its scheme's default port out. One with a release has a `slot`
  (#3224), a number from 1 to 16 that no other annex has. It stands for one
  address on the bridge, which stays the annex's on that host while it has
  the number; the address itself is not promised. A person sets it: without
  one, or with one that is taken, the settings are refused and a free one is
  named, if there is any. An entry without a release takes no `slot`. An
  entry with a release needs `listen` (#3224), the address and port the annex
  listens on in its container; without it the settings are refused. The
  `[annex.<name>.plant]` table of such an annex is its own: industry hands
  it on unread and refuses one over 16 KiB. Obeya's entry stays industry's
  own and takes neither `repo`, `program` nor `slot`. Until industry
  runs such an annex (#3182), `industry settings check` and `industry annex
  apply` refuse it with 78 before anything of the host is touched; with no
  name the apply then refuses the whole run and says which name still works.
  - **A 403 of the proxy's own**, the proxy of the `<suffix>` names on this
    host, has the header `proxy-status` with exactly `industry;
    error=http_request_denied` (RFC 9209), from industry 2.3.0 on, once it has
    written the names. The annex asked a name it is not let in to, or a path
    of the workshop's that is not its own; or it asked its own path while
    industry does not find its container at its address, isolated, pinned and
    filtered there, which the next `industry annex apply` or `init` says if it
    is still so. All that the proxy lets an annex through to is its own site
    and its own paths of the workshop, and the workshop never sends that
    header: a 403 of the workshop's comes without it. It means this in the
    header of a 403 alone, not in a trailer or another answer. The guard on
    Obeya's address has no mark: to Obeya, a 403 without the header says
    nothing about who sent it (#3346).
- An annex's view site (#2528): `<annex>-view.<suffix>`, one exact origin
  per annex with a release pinned, where the workshop answers `GET
  /plugin/<name>/<path>` with the annex's embedded plugin files when the
  annex is also on for at least one factory, read only from the copy
  industry vouched for, a copy that root owns and the workshop's user
  cannot change, each file checked against its plugin's index and the package
  digest in the set industry wrote beside the copy, on every serve, and
  served only while that set names the tag the workshop's settings clone
  pins now, read from the clone's `industry.toml` at serve time (once the
  pin moves the old copy is not served; `annex apply` pulls that clone
  after it swaps the new copy in and then reads the tag the clone pins:
  when it is the run's tag the new copy is served at once with no
  workshop restart, and when it is another the run says "the workshop's
  settings clone pins <x>, not <tag>: its view site serves nothing until
  it pins <tag>" and stops with `1`; a clone whose `industry.toml` cannot
  be read or parsed serves nothing), with
  `default-src 'self'` and the site's own origin by its name, as the
  settings give it, `connect-src 'none'`, `nosniff`,
  `Access-Control-Allow-Origin: *` (the shell frames a view opaque, so its
  module scripts are CORS fetches; never with credentials, and never on a
  refusal) and a `frame-ancestors` of the landing site alone; no
  session is read there and no cookie set, and
  anything else is a `404`. While too many of the site's files are under
  way the answer has `Retry-After`: a `429` where the share of one's own
  address is full, and a `503` where all places are taken. Each file is also served under a version
  (#2582), `GET /_v/<version>/plugin/<name>/<path>`, the factory's
  scheme (tehas-app/tehas-factory#4617): the version is the first 16
  hex digits of the plugin's package digest in that set, so it changes
  whenever a byte of the plugin does. A file that is not a page, under
  the set's version, goes out `Cache-Control: public, max-age=31536000,
  immutable`, with no `Vary`, since no answer depends on a cookie; a
  page (`.html`, `.htm`) and every file served on a plain path go out
  `no-store`, and a refusal keeps `no-cache`; no answer carries an
  `ETag`. A version that is not the set's for that
  plugin, or any version once the set no longer names the pinned tag,
  is the `404` with the one refusal body, never the bytes of the copy
  installed now. A path under a version is as plain as any other: a
  `%`, a `\`, an empty, `.` or `..` part, or a next part that is not
  `plugin` (one starting with `_` among them) is the `404`. A request
  with `Sec-Fetch-Mode: navigate` to `/plugin/<name>/<path>` that the
  site serves is a `303`, `no-store`, to
  `/_v/<version>/plugin/<name>/<path>` with its query kept; the site
  writes no `<base>` into a page, so the view's relative URLs resolve
  under the version. Any other request to a plain path is served as
  before, `no-store`. `.wasm` is served as `application/wasm`, checked
  against the index as every file is, and the policy of a plugin whose
  vouched manifest declares view modules (`view_wasm`, the plugin
  standard's views section) has `'wasm-unsafe-eval'` after these two;
  no other plugin's has it. `annex apply` takes the copy away before the
  settings load, from the workshop's container whether it runs or is
  stopped, and stops with `1` when it cannot, leaving the old copy, which
  is served only while its set names the tag the settings pin; a run
  refused after the clear leaves no copy of a release it did not vouch
  for served. The settings refuse
  a factory of that name now, which is not building ("Changed in 2.1",
  "No factory may be named `<annex>-view`"). The shell's menu frames each
  view of those plugins' manifests from it with tehas's
  `<tehas-plugin-view>` at `/_v/<version>/plugin/<name>/<entry>`, the
  version read from the set at each render (#2582), the view's entry as
  the vouched manifest names it, a plain path under `dist/view/` that the
  site serves and checks as above (an entry that is not one is never
  framed, and the workshop says so), read only (every press is refused), for a person
  signed in, and a page names in its `frame-src` only the path
  `/_v/<version>/plugin/<name>/` on the site of each plugin its menu
  frames, and
  nothing while it frames none. The site and the framing stay building, and
  may change, until the release that presses through them.

## Reserved for a later 2.x release

A reserved name is not sent yet, but its name and meaning are fixed: a
later 2.x release sends it as written here, and a reader accepts it now.

- **`unread` on a ticket row.** Every ticket row of these may carry a
  top-level boolean `unread`, absent when false:
  - `GET /annex/obeya/f/<f>/tickets`: each row;
  - `GET /annex/obeya/f/<f>/queue`: each item of `view.loose[]` and of
    `view.epics[].parts[]` (the route sends the sync's view, not rows of
    its own);
  - `GET /annex/obeya/f/<f>/releases`: each item of `slots[].units[].tickets[]`.

  True means the row's other fields are last known, not current. 2.0
  never sends it. It is planned for 2.2.
- **`changes_unread` on a row of `tickets`.** A row of `GET
  /annex/obeya/f/<f>/tickets` may carry a top-level boolean `changes_unread`
  beside its `pulls`, absent when false. True means the row's closing
  changes did not read whole: `pulls` lists those that were read, possibly
  none, and is not the whole list. Only `tickets` rows carry `pulls`, so the
  rows of `queue` and `releases` carry no such flag. 2.0 sends
  `changes_unread` on the ticket view (`ticket/<n>`), where
  `ticket.changes-unread.json` records it.

  A row of `tickets` with both, in the shape of `tickets.json`:

  ```json
  {
    "issue": 433,
    "title": "Issue 433",
    "url": "https://github.com/acme/acme-web/issues/433",
    "author": "jules",
    "createdAt": 1793781600,
    "state": {"kind": "in_review", "says": "Waiting for a merge", "tone": "wait"},
    "hold": null,
    "waits": [],
    "epic": null,
    "isEpic": false,
    "parts": [],
    "release": null,
    "queue": null,
    "place": null,
    "labels": [],
    "urgent": false,
    "pinned": false,
    "asked": false,
    "pulls": [],
    "preview": null,
    "unread": true,
    "changes_unread": true
  }
  ```

  An implementation note, not contract: the three routes build their rows
  apart today. `tickets` maps `workshop_sync::obeya::ticket_row`, `queue`
  is the workshop's `queue_json` (its rows are the view's items), and
  `releases` is `workshop_sync::obeya::board_json` (the tickets of each
  unit). 2.2 needs the flags in all three, or one row builder first.
- **`key` on a comment.** `POST /annex/obeya/f/<f>/ticket/<n>/comment` may take
  an optional client id, `key`, beside `text`. It is what Obeya presses
  with: trimmed, at most 200 bytes; empty, over that or not a word, the
  answer is 400. A repeat of the same key by the same person (the same
  account, see "Whose a press is") on the same ticket answers with the first
  press's `url` and posts nothing more. So does one that finds the comment on
  the ticket after the first answer was lost. `url` is empty only for a key
  that a version before 2.3.1 kept without an address.
  While a press of the key has no end yet, a repeat posts nothing and
  answers 409, already on its way; past the pending window the claim ages
  out and a press may go again. A comment without a `key` presses every
  time, as before.

## Exit statuses

Every `industry` command ends with one of these, as sysexits has them where
it has a name for the case:

| Status | Means |
| --- | --- |
| 0 | Done |
| 1 | It failed: something could not be read, run or written. `queue check` says by it that the queue has dead ends. Whether a command may simply be run again is its own rule. `factory upgrade` may: a run that fails after its drain leaves the factory drained and marks that drain as the upgrade's. The next run at the same tag runs the install and its checks again, skipping only the move, and clears that drain when it succeeds. Where a tehas newer than industry carries is out, the run needs the `--tag` that its refusal names. A drain a person set before the upgrade stays (#1074) |
| 2 | `queue check` alone: the queue was not read, open issues did not read and no dead end was found, or the report on the queue is not there or too old |
| 64 | The command line is not one the usage text names |
| 75 | Busy: another run holds the lock (`factory archive`; `factory create`, `upgrade`, `drain` and `undrain` of one factory), or the gateway cannot say yet what is to be reconciled (`usage reconcile`). Try again later |
| 77 | Refused: not root where root is needed, or a word the gate does not run |
| 78 | The settings, the secrets or an argument they are read with are missing or malformed, checked before anything is touched |

A command that passes another program's status on (`bootstrap`, the host
forms run through `systemd-run`) has no table of its own: what that program
ends with is what it ends with. A table per command is not written yet; the
usage text names some of them where it describes a command. A factory command
of the host form that was interrupted ends with 1.

## Settings

- A key that is missing takes its default, or, when it has none, stops the
  command with 78 before it touches a machine, a cluster or GitHub
  (AGENTS.md, rule 2).
- A key or value that is malformed stops the command with 78, with a
  message that names the file, the key and what is wrong.
- A key that 1.0.x accepted and 2.0 removes still loads through 2.x. It is
  ignored with a note that names it, on every command that loads the
  settings, `industry settings check` and `cargo xtask config-check`
  included. The loader neither reads nor checks its value, and `industry
  upgrade` leaves it in place (owner, 2026-11-25). For the 2.1 prereleases
  this is superseded by the amendment of 2026-12-07 above: the upgrade to
  the rc set migrates the settings, and no prerelease reads a shape the
  older release wrote. Each one is listed
  under "Changed in 2.0", "Removed settings are ignored". A line of a
  factory's `instance.env` that tehas 2.0 loads with a warning is kept
  too. Any other unknown key is refused with 78, with its line and column
  named, and `industry settings check` lists every problem, not the first
  (owner, 2026-11-19). So is a key 1.0 already refused: the per-role apps'
  `[workshop]` `app_id`, `installation` and `login`, `[millwright] login`
  and `[front] client_id` fail with 78 as unknown keys, with no fix hint,
  since no 1.0.x tree holds one. The concierge's went with `[concierge]`,
  which 2.0 ignores whole. A factory's
  `TEHAS_FIXER_*` is no longer refused by industry: tehas 2.0 refuses it,
  and `industry upgrade` drops it from `instance.env`. The upgrade unsets
  the per-role apps' secrets and `INDUSTRY_MILLWRIGHT_TOKEN`, and no
  setting may name one of them for a live key. `GH_CYCLE_TOKEN`, warned
  of in 1.0, is unset by 2.0's `industry upgrade`, and `factory create`
  never pushes it. 2.0 reads the app's ID from
  `[adapter] app_id` alone, and from 2.0 on `industry upgrade` moves 1.0's
  `INDUSTRY_GITHUB_APP_ID` there (see "Changed in 2.0").
- 2.0's names for Obeya's settings, `[obeya]` (its `.limits` and
  `.release` inside it) and `[workshop] obeya`, are refused with 78 since
  2.1, one sentence each that says what to write, and read by no path,
  not even as a fallback. This is not the removed-setting rule above: an
  ignored `[obeya]` would turn Obeya off without a word. See "Changed in
  2.1".
- One factory's bad files refuse that factory, not the industry: the loop
  and the gate go on for the others, and every other command refuses them
  all (#1308). `industry status` does not exit 0 for a sweep that read
  nothing (#1336).

## Rules for readers and writers

The same rules as tehas's contract:

- A reader ignores a field it does not know.
- A reader treats an enum value it does not know as unknown, not as an
  error. `factory-api` reads a value tehas adds as the enum's `Unknown`
  variant.
- Every JSON object industry prints for a program carries a version key,
  and a schema and a sample live in the repository: the gate's lines
  (`"api":1`), the bridge answer (`"bridge":1`), `industry status --json`
  (`"api":1`, `api/status.*`).
  The workshop's `/annex/obeya/*` JSON answers and the senders'
  answers on `POST /api/<factory>/messages` and
  `GET /api/<factory>/messages/<id>` carry none: their readers
  (tehas-obeya and the senders) read named fields, and the
  Obeya samples and the routes' tests are the list of their shapes. A
  key there is a 2.x addition, taken when those clients learn to check
  one. The gateway's own answers, the merged model list and the error
  body, carry none too: they follow OpenAI's wire, as the pass-through
  of a model server's answer does. Nothing else industry prints for a
  program lacks the key: `industry-mcp` answers in text lines, JSON-RPC
  framing that is the protocol's, and tehas's answers as they came.
- A setting 1.x accepted and 2.x removes loads ignored, with a note,
  through 2.x. For the 2.1 prereleases the amendment of 2026-12-07 above
  supersedes this: the upgrade to the rc set migrates the settings, and
  no prerelease reads a shape the older release wrote. Any other setting that was
  removed or renamed is refused with 78 and a message that names the
  fix. `industry settings check` lists every one.

## Milestones

The workshop writes GitHub milestones through the App. The rules are in
`crates/queue/src/milestone.rs` and `release.rs`; the spec is
`docs/specs/2026-11-12-release-target.md`. What is frozen:

- The title: `<major>.<minor> <Adjective> <Animal>`, as in "0.9 Ripeä
  Ilves". `parse_title` takes any other shape as not industry's, a leading
  "v" included.
- The two name lists, add-only. `parse_title` accepts only words on the
  lists, so a word that goes makes an old milestone unreadable. Both lists
  are on the surface word by word.
- No word repeats within the last 50 names (`WINDOW`).
- Releases are optional for a factory, in one of three modes: none (the
  factory is a queue), kept by industry, or kept by hand. In the last, an
  open milestone counts when its title starts with a version (`1.2`,
  `v1.2.0`, `1.2 Ripeä Ilves`), they rank by that version, and one with no
  version ranks after them, by due date, then by number. Industry never
  creates, retitles or closes a milestone in that mode. A factory chooses
  the mode with `[workshop] milestones` in its `factory.toml`: `"none"`,
  `"industry"` or `"hand"`. Without it a factory whose tickets are managed
  is kept by industry, and one whose tickets are kept by labels has none.
  `"industry"` needs `[workshop] tickets = "managed"`; a value outside the
  three, or `"industry"` with labels, stops the command with 78.
- Kept by industry: three open industry milestones per factory, and no more.
  **current**, the latest release's minor, where patches are released;
  **next**, the next minor; **backlog**, the last open one.
- The roll: after a minor release the old next is current and a new next is
  made. A patch release rolls nothing.
- No majors. Industry never makes, proposes or renames to a major. A person
  decides and designs one. Majors may come in a later 2.x as an addition.
  The workshop's button for a major (`Press::Major`), `milestone::majors`
  and "Plan a later release" went in #1479 and are in `retired.names`.
- The cap of 10 open tickets in next, strays and the refill, as the spec
  has them.
- A release's tracking issue is known by a title naming `vX.Y.Z` and a
  `## Parts` section.
- Industry leaves alone every milestone it does not own, a major or a later
  milestone a factory already has at the upgrade included. `industry doctor`
  names an extra one between next and the backlog.
- A release in Obeya takes two presses of a person's
  (`releases/prepare`, which opens the version bump, and
  `releases/release`, which merges it), as
  `docs/specs/2026-11-12-release-target.md` has them. Industry never merges
  on its own. Either press may carry `version`, the offer's own as its page
  showed it (`"2.3.0"`, three numbers): when another is next, or waits to be
  released, the press writes nothing and is a `409` that names both, and a
  `version` of another form is a `400`. A press refused for another reason
  first (a bump that waits already, open tickets, nothing prepared) keeps
  that reason's sentence, also `409`.
- With `[release] roll = "prepare"` in a factory's `factory.toml`, industry
  opens the version bump of a finished release on its own, as the App, and
  a person still presses Release or merges it on GitHub. `"off"`, the
  default, leaves both presses to a person. Each offer in `GET
  /annex/obeya/f/<factory>/releases` carries `roll`, `{"mode", "state", "at",
  "why", "auto"}`, as the spec has it.

The code follows this model since #1479: `queue::release` keeps the slots
current, next and backlog, with Obeya or without it. The routes Obeya calls
carry the milestones' words: `releases/move` takes `current`, `next` or
`backlog`.

## Blocked by links

The App writes a GitHub "blocked by" link only for a real dependency, one a
`tehas:blocked` marker names (#1407, #1409, landed in #1490). An epic's
order only ranks its parts; it makes no link. What is frozen:

- A link the App writes stands for a dependency a marker names, and the App
  writes no link that would close a cycle.
- The workshop retracts a link the App wrote that no marker names any more.
  It retracts only a link whose newest add was by the App's bot, so a
  person's link stays, and none of an issue's links when its comments
  could not all be read. No setting holds it off (2.0, "Changed in 2.0").
- A link, or the retraction of one, that the code host refuses is said once and
  left alone until one of its two tickets changes, for a day at most, or for an
  hour where the App may not write it.

## Borderline names

The draft left these open. The owner took each recommendation as the
decision on 2026-11-19 ("use your recommendations as decisions"), and the
plan's Decisions say so.

1. **Senders: `[workshop.senders.<name>]` and
   `INDUSTRY_WORKSHOP_SENDER_<NAME>`.** Recommended: public. They are the
   chat's senders (`docs/specs/2026-11-01-chat-messages.md`), built and read
   by the workshop today, not the messages between factories of #660 to
   #671. With them, `POST /api/<factory>/messages` and
   `GET /api/<factory>/messages/<id>`, which a sender calls. Applied: on the
   list.
2. **`/usage.json` and `/live`.** Recommended: internal. The only caller is
   the workshop's own landing page. #1132 changes who may call
   `/usage.json`; that is easier with the route internal. Applied: not on
   the list.
3. **Terminal chat, `/host/cli/*`.** Recommended: building. The code calls
   it experimental and it is off by default. tehas calls the routes, so
   when it ships they are public. Applied: building, with
   `[workshop] terminal_chat` and the bridge answer's `chat`. Removed in
   2.0 (#1671): see "Changed in 2.0".
4. **The gate's own commands.** Recommended: internal. The workshop calls
   them over SSH, and `industry upgrade` runs `workshop create`, so both
   sides ship together. Applied: the words a gate run carries over SSH are
   not on the list: what `SSH_ORIGINAL_COMMAND` may say, `factory answer
   <project> <n> <choice> --by <login>` among them, is not named there.
   Listed is the
   command itself, `command industry millwright-gate`, with its `--repo`
   and `--state` flags. The usage text of `millwright-gate` names every
   word the gate takes.
5. **`industry-patrol`.** Recommended: internal, as the plan's table has it.
   Its units run it, from the same release; no person or other program
   does. The night guard's settings, `[patrol]`, are public. Applied: not on
   the list. Removed in 2.0: see "Changed in 2.0".
6. **`[fleet.<industry>]`, `[patrol]` and the `MW_*` keys.** Recommended:
   `[fleet.<industry>]` and `[patrol]` public, since a person writes them in
   `industry.toml` and a settings change that refuses them breaks a host;
   the `MW_*` keys of `millwright.env` internal, versioned with the skill as
   its scripts are. Applied that way. `[patrol]` removed in 2.0: see
   "Changed in 2.0". `[fleet.<industry>]` is ignored from 2.4: see
   "industry-fleet is removed".
7. **`[[app]]` and `INDUSTRY_DEPLOY_TOKEN`.** Recommended: building. The
   settings say nothing reads them yet. Applied: building. Removed in 2.0
   (#1668): see "Changed in 2.0".
8. **Enum values in settings.** Recommended: they count as names, since a
   value that goes breaks settings that load today. Applied: `value` lines
   for `priority`, `[workshop] tickets`, `[workshop] milestones` (added
   when #1479 merged, by the same rule), `[annex.<name>.plant] memory`
   (`[obeya] memory` in 2.0), `[release] roll`,
   and the `"off"` that `[alerts] pause_after` and `freeze_after` take
   beside a span. A span itself (`2h`) is free text in a grammar, not a
   value from a set, so it has no line. (`[backend] kind` had `value`
   lines too, and is building since IND-B75: see "What is building".)

## A factory without industry

Industry is a soft requirement of tehas 2.0. A factory with an industry is
the standard setup, but a tehas factory runs on its own, and nothing in
industry 2.0 is needed for a factory to work: all practical work stays in
the factory, which makes the product and records its data, while industry
manages the work and reads that data. This is the owner's decision of
2026-11-24. tehas says the same in its own terms: "A factory that runs on
its own has no `checks.manager`, and its status is decided as before"
(`host/docs/tools-health.md` at v2.0.0-beta.1). The rule that follows from
it: each surface here that a factory or a plugin reaches has an answer for
the case with no industry, and none is one a factory needs to run.

## Changed in 2.0

What industry 2.0 changes in this contract, with the readers of each
change (plan `docs/plans/2026-11-21-coding-standard-v2.md`, step I9). The
owner supports only the trio of versions that ship together, so a change
here keeps no old form beside the new one. A removed setting is the one
exception: it is ignored, not refused, through 2.x ("Removed settings are
ignored"). The 2.1 prereleases are not held by this exception: the
amendment of 2026-12-07 above has the upgrade to the rc set migrate the
settings.

The 1.x lines that ran beside industry 1.0, tehas-factory 1.4.x and
tehas-obeya 0.6.x, get security fixes only for 30 days after the finals
of the 2.0 trio. Then their support ends (OD 28).

### The pause is the host flag alone

Industry 2.0 manages tehas from the signed v2.0.0-rc.1 (#2149). The
prereleases below it paused on the `tehas:pause` label of a control
issue and required the `TEHAS_CONTROL_ISSUE` setting; from rc.1 the
label stops nothing and the setting is accepted and ignored, and
industry writes neither. The alert, `Status::is_paused` and the manual
name the host flag alone, and a new factory's `instance.env` no longer
holds the setting. For an existing factory the update's carry reads the
`TEHAS_CONTROL_ISSUE` line once, so rc.1's adopter action stands: before
updating, take `tehas:ready` and `tehas:plan` off the old control issue,
see that no answered retry waits on it and leave it open until the update
has read it, and run `tehas pause` first if it holds `tehas:pause`. Keep
the `TEHAS_CONTROL_ISSUE` line until an update has finished without error
(`state/pause-carried` exists), then take it out and close the issue.
After updating, check `tehas status` for a carried pause and run
`tehas resume` when the host should work; a leftover `tehas:pause` label
does nothing.

### The Protolab is gone

tehas 2.0 removes the Protolab (tehas step T14, tehas#2826, the owner's
decision of 2026-11-22). Industry goes first. Each removed name is in
`retired.names`, as parked: the owner means to bring the Protolab back,
and `docs/specs/parked-protolab.md` records what industry had.

| Removed | Kind | Readers |
| --- | --- | --- |
| `Status::prototypes` | `factory-api` field | The workshop's ticket page (`web.rs`). The end-to-end repository does not use it |
| `Prototype` | `factory-api` struct | The same. The end-to-end repository does not use it |
| `Prototype::issue`, `Prototype::built_at` | `factory-api` field | The same. The end-to-end repository does not use them |

Not on the list, and gone with it:

- `queue::ticket::label::PROTOTYPE`: industry never wrote `tehas:prototype`.
  It no longer requires the label in tehas's `labels.tsv`. tehas's T14
  (tehas#2877) kept it there to apply by hand, so `label::DROPPED_UPSTREAM`
  held it apart for the labels test until tehas#2899 dropped the label and
  the prototype kind (vendored at 40ee4124). With that the hold had nothing
  left to hold and went too. tehas 2.0's `TEHAS_ISSUE_TYPES` maps only
  `improvement`: a `prototype=` pair loads with a warning and is dropped.
  Industry writes no `TEHAS_ISSUE_TYPES`.
- The ticket page's first stage is renamed Idea (the owner, 2026-11-22):
  a ticket can be in development before it is in line, and nothing is
  called Prototype. There are still six stages. Idea's key is `idea`, its
  name "Idea", its mark `now` while the ticket is open and not yet in line
  (the box then sits on Idea, tone `idea`), and `done` once it has gone in
  line, closed ones included. Its fact is empty, since tehas keeps no
  record of who shapes an idea. The mark `skip` goes, and tehas adds no
  `tehas:idea` label. Obeya's answers that carry a progress line
  (`ticket*.json`, `act*.json`) change the first stage's key, name, mark
  and fact; `act.json`, a ticket not yet in line, has Idea `now` and
  `detail.at` 0 (it was null), and the others keep every `at`. The field names stay; the values are not promised (see
  "Obeya's answers"). Obeya's side is tehas-obeya#80.
- `factory create` starts the edge router where `tehas-preview.timer` is
  enabled. `tehas-protolab.timer` is no longer asked about.
- tehas's T14 (tehas#2877) also drops the `protolab-zip-url` and
  `prototype-file` flags of `tehas api`, `tehas prototype file`, the
  `prototypes` of `tehas status --json` and `live/protolab.json`, none of
  which industry reads. tehas 2.0 loads a line setting
  `TEHAS_PROTOLAB_URL`, `TEHAS_PROTOLAB_ZIP_URL`,
  `TEHAS_PROTOLAB_ZIP_HOSTS` or `TEHAS_PROTOTYPE_FILE` with a warning and
  reads nothing of it, so `industry upgrade` keeps such a line ("Removed
  settings are ignored").

### The old answer press and box labels are gone

tehas 2.0 retires the tick box (tehas#2782, tehas step T12): an answer goes
by `tehas answer`, and the choices come from `tehas question` (tehas#2830).
The owner supports only the trio, so industry keeps no old form beside the
new (#1562). Obeya is the reader (tehas-obeya#61, and its pins of the
progress line's samples, tehas-obeya#81); Obeya asked for `answers` and
reads only that.

| Removed | Kind | Readers |
| --- | --- | --- |
| The old answer press, `{"kind": "answer", "choice": "<box>"}`, on `POST /obeya/f/<f>/ticket/<n>/act` and `POST /api/<f>/ticket/<n>/act` | press body | Obeya, which sends the new press (tehas-obeya#61). It is now 400, "the body is not a press" |
| `question.choices`, the box labels of the planning question | field of the ticket's view | Obeya, which reads `question.answers` in its place. Every sample with a waiting question changed (`act.answer.recorded.json`, `act.answer.words.json`, `act.reply.json`) |
| `act.answer.json`, the old press's 409 | sample, recorded only | Obeya did not pin it |
| The sentence "This factory reads no ticked box. Answer with the choice's word, as {issue, choice, by}." | refusal | Obeya did not match it |

Added in its place: `question.answers` and `stop`, with `stop.answers`
(above). `stop` is a new field of every view of a ticket, null unless the
ticket is stopped, so every ticket-shaped sample gains it. The feature
sentence now names both verbs. Industry's tick code goes with them:
`queue::question`, `queue::ticket::Tick` and `Step::tick`, the tracker's
`Issues::tick` and `Gh::save_tick`, and `ticket_chat`'s box reading
(`choices`, `plan_question`, `answer_tick`). The distinctive removed
names are in `retired.names`.

### Every millwright start is `tehas start`

tehas 2.0 drops the millwright's grant (plan I9, "What tehas 2.0
removes"). Industry goes first: every start millwright asks for is the
factory's own `tehas start`, run as its user, on the approval of the
allowed person who applied `tehas:ready`. Authority stays with that
person, and the decision comment names them. The batch millwright applies
no `tehas:ready`, and the chat millwright's goes with the grant (below).
Every tehas industry manages has `host-start` (since v0.30.2), so
nothing that works today stops. A host start carries no comment to the
cycle, so millwright no longer decides `change`.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory_api::NEEDED` holds `HOST_START` (`host-start`), and `OPTIONAL` no longer does. A factory whose `tehas api` lacks it is not managed: the loop says "not managed: the factory lacks \"host-start\"", and the batch millwright skips it | `factory-api` const (its value and array length); `feature-word` | The loop and every caller of `Api::check_manageable`; the batch millwright. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, and drive a tehas release that lists `host-start`, so they are not affected |
| The decision comment for a retry says "Millwright approves it from the host now, with `tehas start`, for `<login>`'s approval". The line "Millwright applies `tehas:ready` now; the dispatcher starts the cycle within the millwright's grant." is gone | comment text, not promised | People reading the issue |
| The marker action `change` is gone: millwright writes only `retry`, `person` and `ask`. A comment written before with `action=change` still reads as a start, so it still counts against the limit | `marker-action` | tehas's dispatcher, which read `change` under the grant and reads none under `tehas start`; the millwright skills (their text changed, and `action=change` joined `retired.names`, when the grant went: "The millwright's grant is gone") |
| A question the script asks itself, not the model, ends with `<!-- tehas:millwright asked=<key> -->` (key `no-park`). Millwright knows it asked by that line, so the question's words may change. A comment from before the line is known by the words it was asked in until 2.0 ships | `marker` (added) | Millwright itself |

Gone with it, all internal: the millwright crate's `StartBy` and
`Factory::start_by`, `comment::render_by` (`comment::render` takes the
approving person), industry's `millwright::start_by` and
`millwright::ask_start_by` (now `can_start` and `ask_can_start`), and the
label arm of the run; `Action::Change` with its check rules, `Decision::change`,
`Facts::last_change`, `comment::change_of` and the model's `change`
field; and the millwright's `Factory::gives_files`. The distinctive names
are in `retired.names`. The settings side of `gives_files`
(`TEHAS_WORK_IMAGES` and `TEHAS_WORK_FILES` read into the millwright
settings) went when tehas 2.0 took text files out of core (below). The
grant's other parts went when tehas dropped it (next section).

### The millwright's grant is gone

tehas 2.0 drops the millwright's grant (tehas#2894, vendored at 40ee4124).
The millwright's `tehas:ready` starts nothing, save on an epic's part under
`TEHAS_MILLWRIGHT_EPICS`; a program starts work for a person only through
`tehas start`. `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and
`TEHAS_MILLWRIGHT_MAX_RETRIES` are on tehas's `IGNORED`, the feature word
`millwright-grant` is gone, and so are the store's `fixer_starts` and
`park_lifted`. `action=retry` and `action=change` comments now do nothing
in tehas. `TEHAS_MILLWRIGHT_APP` stays: it names the millwright's app, and
`factory create` still writes it.

| Removed | Kind | Readers |
| --- | --- | --- |
| `feed` of a line record (`$defs/record` of `api/status.schema.json`, and both samples) | field of `industry status --json` and `--records` | Readers of the records: the workshop's landing page and `industry status --line`, which drew it as the `Feed` row. A record a 1.x workshop wrote with `feed` still reads, and is printed without it |
| The `Feed` row of `industry status --line` and the landing page, and `feed on` or `feed off` in the line summary of `industry status` | text, not promised | Operators |
| `MW_GRANT` and `MW_FEED`, which `industry workshop create` and the chat set for the millwright skill, and which its scripts checked | skill settings, not promised | The millwright skill. A line of either left in a factory's `~/.config/millwright/<factory>.env` does nothing. A lesson written `--under` either holds no more: `mw-mem lesson stale` lists it as `now gone`, to retire |
| The feed line of each chat pass's prompt and of `system.md` | prompt text, not promised | The chat millwright |
| `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and `TEHAS_MILLWRIGHT_MAX_RETRIES` in a factory's `instance.env` | factory settings, kept by `industry upgrade`: tehas 2.0 loads each with a warning, and tehas 1.x still reads them | Operators. tehas 2.0 reads none of them |

Not on the list, and gone with it:

- Millwright's start limit is its own: `millwright::facts::MAX_STARTS`, 2,
  in place of `TEHAS_MILLWRIGHT_MAX_RETRIES` read into the settings'
  `Decides::max_starts` and millwright's `Factory::max_starts`. A host that
  set another value keeps the line, which tehas 2.0 ignores; none did.
- The workshop's `workshop_sessions::feed`, `queue::line::Feed`, the
  sessions' `Spec::instance_env` and `Reach::instance_env`, which only the
  feed read.
- The millwright skill's grant mode (`references/grant.md`) and every
  mention of the grant, the feed and the label start. The core keeps only
  the rule every factory shares (`references/feed.md`, "Who starts work":
  a start rests on a person's approval, the chat prepares the work and asks
  the person, and the queue's order is `scripts/queue`'s). How tehas 2.0
  takes a start and who retries a stopped run are said once, in the tehas
  adapter's README ("Who starts a cycle").
- `millwright-grant` and `fixer-grant` leave factory-api's test fixtures.
  No public `factory-api` item changes, so the end-to-end tests, which use
  only `Api`, `LimitSet`, `LimitShow` and `LimitState`, are not affected.
- `retired.names` gains `MW_FEED`, `MW_GRANT`, `line::Feed`, `mw_feed`,
  `workshop_sessions::feed`, `feed::pass_prompt`, `max_starts`,
  `millwright-grant`, `fixer-grant`, `references/grant.md`, `Grant mode`,
  `tehas:prototype`, `DROPPED_UPSTREAM`, and `action=change`, now that the
  skills no longer name it.

### All hands is gone

tehas 2.0 drops all-hands (`tehas:all-hands`, `status.allHands`, the
feature word `all-hands`). Industry went first (#1584), and tehas
followed in tehas#2881, vendored at bf6a70d3. Priority, the waiting
limit and the person's hold stay. The distinctive removed names, with
`tehas:all-hands` and `allHands`, are in `retired.names`.

| Removed | Kind | Readers |
| --- | --- | --- |
| `Status::all_hands` | `factory-api` field | The loop (`industry-loop`'s `control::observe`), which read it into the decision. The end-to-end tests do not use it |
| `all_hands` of a factory's row | field of `industry status --json` (`api/status.schema.json`) and of the MCP `industry_schedule` answer's `row` | Readers of `industry status --json`; MCP clients of `industry_schedule` |
| "another factory is all-hands" | value of a row's `why` | The same readers, and `industry status` |
| "industry: another project is all-hands" | limit reason | Factory dashboards that show the reason of the limit they hold |

Not on the list, and gone with it:

- The decision's pool rule: a factory that reported all-hands took every
  slot and the others none, the waiting limit stood aside, and the others
  planned nothing. `decision::Report::all_hands` and `Why::AllHands` go.
  `plan` is now off only under the host's disk guard.
- A fresh status that does not say `allHands` was down; it is now up, as
  tehas 2.0 sends none. A stale or missing answer is still down. A tehas
  1.x status that carries `allHands` still parses: `Status` ignores fields
  it does not know (`unknown_fields_are_ignored`).
- `queue::ticket::label::ALL_HANDS`: industry never wrote
  `tehas:all-hands`, and it no longer requires the label in tehas's
  `labels.tsv`. tehas's All hands step dropped it from `labels.tsv`, so
  `label::DROPPED_UPSTREAM` no longer names it. tehas does not delete the
  label from repositories.

### The state check is gone

`Factory::state_check` ran `tehas state check --json` for one reader,
`factory adopt`'s `store_schema` and `read_store_schema`, and nothing but
tests read those. Adopt then checked the store through the store's own
`store check` on both sides, as before. Since the rc.1 batch (#2026) adopt
asks `tehas state check --json` on both sides again, through
`factory_api::store` (`StoreCheck`), so it runs no program of tehas's but
the API, and it refuses a machine whose tehas does not list `state-check`.

| Removed | Kind | Readers |
| --- | --- | --- |
| `Factory::state_check` | `factory-api` method | Tests only. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |

Not on the list, and gone with it, all internal: factory-api's
`STATE_CHECK` and `state_check_args`, and provision's `adopt::store_schema`,
`adopt::read_store_schema` and `adopt::schema_of`. The distinctive names
are in `retired.names`.

### The box parser is gone

tehas 2.0 writes no boxes and reads no ticks (tehas#2843): a person
answers by a reply that names the choice's word, or through `tehas
answer`. Industry read boxes in two places, and both change (I12 step 21).

| Changed | Kind | Readers |
| --- | --- | --- |
| The debug output's `edit` events, each edit of a comment with boxes, and `edits` in its `unread` | field of `debug.json`, recorded only | Obeya, behind `[obeya] experimental`. It shows the events it gets, and gets no `edit` now |
| A logbook entry's kind `question` in the ticket's view: now the one comment `tehas question` names by its id, not every comment with a box. A ticket the view asks no question of marks none. The view is the one owner of the kind, since only it asks the factory | field of the ticket's view | The workshop's ticket page, which draws it as a word. Obeya reads no logbook entry kind (tehas-obeya-44). The samples with a waiting question changed, and in each the waiting comment is now the one `question` entry (`act.answer.recorded.json`, `act.answer.words.json`, `act.reply.json`) |
| `kind` of `GET /obeya/f/<f>/ticket/<n>/entry/<id>`: never `question` now, only `opened`, `hold` or "" | field of an Obeya answer | Obeya, which reads no logbook entry kind (tehas-obeya-44) |
| `kind` of the logbook entries of the assistant's `read_ticket` and of `read_entry`: never `question` now | field of an assistant tool's answer | The ticket assistant's model, which reads the kind as a word |

Not on the list, and gone with it, all internal: workshop-sync's
`flow::checkbox`, `flow::has_boxes`, `flow::ticked`, `flow::edit_events`
and `Gh::comment_edits` with its query, and the fake forge's
`comment_edits`. The distinctive names are in `retired.names`.

### The cluster route is gone

Energy use leaves tehas core in 2.0 (tehas#2864, tehas step T16):
`tehasbot energy`, `tehas-energy.service` and `live/energy.json` go, and
the settings `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and
`TEHAS_ENERGY_SOURCE_URL` are no longer read. Nothing in 2.0 asks the
gateway for the mesh's `/v1/cluster`, so the route that passed it through
goes. It comes back in 2.1 only if the energy plugin needs it.

| Removed | Kind | Readers |
| --- | --- | --- |
| `ANY /<pool>/v1/cluster`, passed through read-only and not counted. A request there is now one like any other: forwarded to the pool's servers and recorded | `gateway-route` | tehas's energy view, which leaves core with it |
| 405, which only a write to the cluster route got | `gateway-status` | The same |

Not on the list, and gone with it: provision no longer stops
`tehas-energy.service` before an adopt nor starts it in `factory create`,
and `industry upgrade` keeps a line setting one of the three energy
settings in each factory's `instance.env`, which tehas 2.0 loads with a
warning.
No `factory-api` item changes. The distinctive names are in `retired.names`.

### Text files, zips, comment links and the review loop leave tehas core

tehas 2.0 gives a cycle images only (tehas#2875): a cycle's describe, text
files, zips and comment links leave core for a 2.1 plugin, and so does the
review loop (tehas#2857). tehas loads a line setting `TEHAS_WORK_DESCRIBE`,
`TEHAS_WORK_FILES`, `TEHAS_WORK_ZIPS`, `TEHAS_WORK_COMMENTS`,
`TEHAS_REVIEW` or `TEHAS_REVIEW_REPO` with a warning and reads nothing of
it. `TEHAS_WORK_IMAGES` stays.

No public name of industry changes, and no `factory-api` item. Gone with
it: `settings::Decides::gives_files`, which read `TEHAS_WORK_IMAGES` and
`TEHAS_WORK_FILES` and had no reader since millwright stopped deciding
`change`. `industry upgrade` keeps a line setting one of the six in each
factory's `instance.env`, which tehas 2.0 loads with a warning.
`gives_files` is in `retired.names`.

### Outsource leaves tehas core

tehas 2.0 drops outsource, its model proxy and its contractors
(tehas#2886, vendored at 2c892c20): `tehas outsource`, `flags.outsource`
of `tehas api`, `contractors` of `tehas status --json` and the factory
MCP's `factory_contractors` go, and no release had outsource on. tehas
loads a line setting one of the ten `TEHAS_OUTSOURCE*` settings with a
warning and reads nothing of it.

No public name of industry changes, and no `factory-api` item: industry
read none of it. The contractors view (#1387), which was building, is not
coming. `industry upgrade` keeps a line setting one of the ten in each
factory's `instance.env`, which tehas 2.0 loads with a warning.

### The per-role apps' refusals are gone

Industry acts as the one app of `[adapter]`. 1.0 refused the settings and
secrets of the per-role apps before it, each with a fix. 2.0 drops the
refusals (#1598).

| Changed | Kind | Readers |
| --- | --- | --- |
| `[workshop]` `app_id`, `installation` and `login`, `[millwright] login`, `[front] client_id`: 78 as unknown keys, with no fix hint (`[concierge]`'s too, until 2.0 ignored that table whole: "The concierge is gone") | `setting` refusals | Settings repository authors and `industry settings check`. 1.0 refused each at load, so no 1.0.x tree holds one |
| `TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_MILLWRIGHT_LOGIN` in a factory's `instance.env`: no longer refused by industry, which writes the app ID itself and no longer filters them from the copy it pushes | `instance.env` refusals | The same. 1.0 refused them at load, so no 1.0.x tree holds one |
| `TEHAS_BOT_LOGIN` in a factory's `instance.env`: refused again from 2.1, by name and with a fix, as the four adapter upstream names are: the line is industry's to write beside the upstream block when the kit opens the login word, never a factory's own; a 2.0 tree that holds a hand written line now fails to load with 78, naming it, until the line is taken out by hand | `instance.env` refusal | The same, the create, the upgrade, `industry settings check` beside the load, and the config check the laws run (`cargo xtask config-check`), which stop before anything is pushed or any machine is touched |
| `TEHAS_FIXER_*` in a factory's `instance.env`: no longer refused; `industry upgrade` drops the line | `instance.env` refusal | The same. 1.0 refused it only for a factory millwright decides for |
| The six per-role apps' secrets and `INDUSTRY_MILLWRIGHT_TOKEN`: no longer refused; `industry upgrade` unsets them from every layer, and a pool's `token_env` naming one is refused with 78 (and `[mcp] key_env`, until the MCP server went) | secret refusals | Operators, and `industry settings check --secrets` |

`GH_TOKEN` is still refused: industry never acts as a user.

### The upgrade floor is 1.0.x

Industry 2.0 upgrades from 1.0.x only, the host and its settings both: the
owner's rule, migrations cover only 1.0.x to 2.0. `industry upgrade` moves
to no release older than v1.0.0, back or forward, so a host cannot roll
back to 0.x. `docs/upgrade-2.0.md` replaces `docs/upgrade-1.0.md` and says
what the upgrade rewrites.

| Changed | Kind | Readers |
| --- | --- | --- |
| The update of the state, the store and the usage database: from 1.0.x, not 0.37.x | the row "State under `--state`" above | Operators, who move a host to the newest 1.0.x first |
| `industry upgrade`'s oldest release: v1.0.0, not v0.37.0 | behaviour of `industry upgrade` | Operators. A forced move to an older release is refused with nothing changed |

Not on the list, and gone with it, all internal: the upgrade's
`OLD_WORKSHOP_COPY` and its skipping of `industry-foreman` and
`industry-chat` in a release, which no release from 1.0.0 carries.

### Industry's own MCP server is gone

The industry MCP server, one read-only endpoint over several factories
behind a caller key of its own, was building: no release program started
it and no Caddy route reached it. The owner decided to drop it, and 2.0
removes it with its settings and caller key. The `industry-mcp` command,
`mcp::Client` with its named reads of a factory's own MCP server, and
`INDUSTRY_MCP_KEY_<PROJECT>` stay. The owner ruled its settings ignored,
not refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| `INDUSTRY_GATEWAY_KEY_MCP_CALLER` | `secret` (building) | Operators who set it by hand. `industry upgrade` unsets it from every layer, and a factory named `mcp-caller`, whose gateway key it would be, is refused |
| `mcp` in `features` | value of `industry status --json` (`api/status.schema.json`) | Readers of `features`. A host listed it only while `[mcp]` was set |
| The tools `factory_status`, `factory_sessions`, `industry_status`, `industry_schedule` and `industry_spend` of industry's endpoint, and their schemas and samples in `api/mcp/` | MCP tools (building) | None: nothing served them. A factory's own MCP tools are tehas's and are not affected |

Not on the list, and gone with it, all internal: the `mcp::server` module
(`Server`, `Config`, `Tool`, `TOOLS`, `Records`, `Reader`, `FactorySecrets`,
`Secret`), `settings::McpOptions`, `Settings::mcp`, `mcp_caller_key_env`,
`other_key_of`, `is_mcp_key_env` and `MCP_KEY_MIN`, and
`industry_loop::status::schedule` with `Schedule` and `SchedulePool`, which
only the server read. No `factory-api` item changes, so the end-to-end tests are not
affected. The distinctive names are in `retired.names`.

### Industry raises events from its polls

Industry 2.0 raises events, in tehas's events spec's words, from what it
reads of each factory (plan I11; `docs/specs/2026-11-23-industry-events.md`).
To read history by write order, factory-api reads more of a history line.
Only added: nothing is renamed or removed.

| Added | Kind | Readers |
| --- | --- | --- |
| `Cycle::cursor`, `Cycle::failure_cause`, `Cycle::repeat`, `Cycle::how`: a history line's cursor, failure cause, repeat count and how it started, which tehas prints already | `factory-api` field | The loop's events. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |
| `How`, with its variants: history's `how`, 1.x's `label` read as `Approved` and `fixer` as `Millwright`, a word industry does not know as `Unknown` | `factory-api` enum | The same |
| `KnownLimitState`, with its four variants and `TryFrom<LimitState>`: the limit states industry knows, named once | `factory-api` enum | The loop (`control::limit_known`) and the events. The end-to-end tests do not use it |
| `cursor_seq`: a history line's place in the order the store wrote it | `factory-api` fn | The events' witness |
| `Factory::history_read` and `factory::HistoryFailure` (`Cursor`, `Failed`, `Unreadable`): `tehas history --json`, after a cursor or whole, read into its type | `factory-api` method and enum | The loop's events. The end-to-end tests do not use them |

The events themselves (`wire::events`, its Rust items) stay internal. What
a reader sees of them is public from 2.0.0 (#1608): the envelopes on the
`/obeya` stream and in `industry status --json`.

| Added | Kind | Readers |
| --- | --- | --- |
| The envelope of each event industry raises about a factory, on that factory's `/obeya/f/<f>/events` stream: `id: <source> <name> <key>`, `event: <name>` and the envelope as `data`, `source` always the factory, no replay. Step 1 carries `cycle.started`, `cycle.parked`, `cycle.ended` and `factory.limit-changed`, and `question.asked` once it is raised; `ticket.*` and `change.*` follow I4. The shape is tehas's events spec's; the sample is `events.envelopes.sse` (see "Obeya's answers") | stream event | Obeya, which raises each as `tehas:<name>` on its pages (tehas-obeya#102) |
| `events` in `industry status --json` (`api/status.schema.json`, `$defs/event`): the newest 64 envelopes the loop raised, oldest first, each with its factory as `source`. The gate's `status --json` carries them to the workshop, whose stream relays the ones it has not seen | field of the status view | The workshop. A reader of the view that does not know the field ignores it, by the view's rules |

With tehas vendored at its 2.0 output (#1646), the envelopes change shape,
as agreed with Obeya in tehas-obeya#102 and copied in tehas-obeya#135:

- A cycle's key changes from `<issue>@<started>` to `<blueprint>-<attempt>`,
  the cycle id.
- `cycle.parked` no longer carries `started`.
- The payloads gain `cycle`, `how` (and `by` when a person started it),
  `end`, `provider` on `cycle.parked`, and on `factory.limit-changed`
  exactly one of `set` (a limit industry set) and `observed` (a change a
  poll saw), which are its key and `at`. `change`, `recorded` and
  `signalled` come when the line has them.
- The envelope's fields are written in tehas's order: `api`, `source`,
  `event`, `data`, `when`, `key`, `at`.

A cycle that runs through the upgrade has its `cycle.started` raised once
more under its new key (docs/upgrade-2.0.md).

### The concierge is gone

The concierge (`industry-concierge`) answered strangers about a factory's
queue. 2.0 removes it with its commands, settings, routes, page, secrets,
menu item and site (owner, 2026-11-25). Before it went, the ticket wizard
had taken over its filing (#1619, #1656), and tehas 2.0's removal of panels
had moved it from a `tehas panel set` line to an item of the bridge's menu
(tehas#2900). This section takes the place of those two. The owner ruled
its settings ignored, not refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| The concierge: the commands `industry concierge`, `industry concierge create` and `industry concierge status`, and `create`'s `--repo` and `--secrets`; its routes `GET /f/<project>` and `GET /health`, and the `concierge-route` kind with them; the `concierge` item of `GET /host/bridge.json`'s menu; the secrets `INDUSTRY_GATEWAY_KEY_CONCIERGE` and `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>`; `concierge` in `industry status --json`'s `features`; the release program `industry-concierge`; the `concierge.<suffix>` site, and every other site's guard against its address; `TEHAS_MCP_DASHBOARD_KEYS` in a factory's env | `command`, `flag`, `concierge-route`, `bridge-menu-item`, `secret`, a `features` value, a release program, behaviour | Operators, settings repository authors, visitors and tehas's dashboard. What to do: put the host on industry v1.0.1 first, since 1.0.0's upgrade fails at the missing `industry-concierge` and rolls back; stop and delete the `concierge` Incus container before `sudo industry upgrade`, which changes nothing and exits 78 while a container of that name is there (and 2.0's settings check, run as root, refuses, so the 1.0.x upgrade stops too); take `[concierge]` out of the settings repository once no host that shares it runs 1.0.x. A 1.0.x `[concierge]` still loads, ignored with the note `[concierge] is ignored, since 2.0 has no concierge`, and nothing in it is checked. `industry upgrade` unsets the two secrets, the next `industry factory upgrade` drops `TEHAS_MCP_DASHBOARD_KEYS`, the next names apply drops the site, and the first `init --units-only` of a release without the program, which every upgrade runs, takes away `/usr/local/bin/industry-concierge` and its `.prev`. 2.0 answers `industry concierge` with its usage and 64. A factory or developer named `concierge` is still refused, and its bridge address stays held. A 1.x status snapshot that lists `concierge` still reads. The `concierge` label on the served repositories stays, for the owner to remove |

Not on the list, and gone with it, all internal: the `concierge` crate,
its page and scripts, `service_containers::concierge`, `settings::Concierge`
and its views, the gateway's concierge caller, `github_client::ports`'s
`concierge.gate` caller, the stranger's gate reserve for many factories and
`anonymous::Seen` with `visibility`, `provision::github::ensure_mark`,
`mcp::FactoryTool::DASHBOARD`, `queue::ticket::industry::CONCIERGE`, and
the units in `deploy/concierge/`. The wizard's reads keep the stranger's
reserve of one factory, unchanged. No `factory-api` item changes, so the
end-to-end tests are not affected. The distinctive names are in
`retired.names`.

### The disk guard's thaw is gone

The disk guard stopped freezing cycles in #828, and since then it only
thawed, with `tehas thaw`, the cycles an earlier guard had frozen. Every
host has run the thawing guard on a one-minute timer since well before
1.0, so no 1.0.x finding still lists such a cycle. 2.0 removes the thaw,
what it read and what it showed (I12, the clean-house annex's item 9).
`tehas freeze` and `tehas thaw` stay tehas's; industry no longer asks for
the feature word `freeze`. The owner ruled its settings ignored, not
refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| `FREEZE` | `factory-api` const, and the `feature-word` `freeze` | The disk guard. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, and none of these reaches it, so they are not affected |
| `Freeze`, with its fields `issue` and `asked` and `Freeze::parse` | `factory-api` struct | The disk guard. Not the end-to-end tests |
| `thaw_args` | `factory-api` fn | The disk guard. Not the end-to-end tests |
| `OPTIONAL` loses `FREEZE`, so its length is 11 | `factory-api` const (its value and array length) | Callers that list the optional words. Not the end-to-end tests |
| `disk.frozen` and `disk.freezes` | fields of `industry status --json` (`api/status.schema.json`) | Readers of `industry status --json`, the gate's `status --json` among them: the workshop's Disk panel and banner, which no longer show a frozen cycle, and `industry status`, which no longer prints one |
| `"api": 1` of `industry status --json` becomes `"api": 2` | the view's version | Every reader of the view. Version 1 promised that a field is only added, and 2.0 drops `disk.frozen`, `disk.freezes` and a factory row's `all_hands`, so the view says it is another version rather than keep the fields as empty arrays (the owner's rule: no compatibility levers). The workshop, workshop-sync, gate-client and the millwright are built with the loop in one release and read version 2; a reader that knows only 1 refuses the view. The events inside it keep their own `"api": 1` |

Not on the list, and gone with it, all internal: provision's `disk::thaw`,
`thaw_call`, `ended`, `freeze_line`, `Hand`, `Freezing` and the finding's
`frozen` and `freezes`; the `Earlier` variants of `disk::Via` and
`disk::Act`, which read back a finding written before #1010 or #828; and
wire's `disk::Frozen` with `Hold::frozen` and `Hold::freezes`. A 1.0.x
`disk.json` still reads: it holds `frozen` and `freezes`, which the 2.0
finding ignores, and an `act` that 2.0 still knows. Its `via` reads too,
but for `feature`: 1.0 wrote it for a factory whose `tehas api` did not
list `cycle-writes`. Every tehas industry manages lists that word, so 2.0
reads such a factory as one it does not manage, under `api`, and the
variant is gone. A finding that holds `feature` does not read. The loop
then holds for that turn, and the guard's next turn says the last finding
did not read, counts its steps as unknown and writes a finding that reads.
The distinctive names are in `retired.names`.

### The retraction of "blocked by" links cannot be held off

1.0 let a factory hold off the retraction of the "blocked by" links the
App wrote that no marker names any more, with `[workshop] retract_links =
false` in its `factory.toml`. That kept the behaviour from before 1.0, a
toggle the owner's rule does not keep. 2.0 always retracts (#1622). What
is retracted does not change: only a link whose newest add was by the
App's bot, never a person's, and none of an issue's links when its
comments could not all be read. The owner ruled its setting ignored, not
refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| The retraction held off on a factory that set the key `false` | behaviour of the workshop's fields pass | The people of that factory's repository: from 2.0 the workshop retracts the App's links its markers no longer name there too. The load reads no value of the key, so its note says this of every factory that holds it; `docs/upgrade-2.0.md` asks the operator to check which held it `false`. A link a person wants kept is added again by the person, and then stands |

Not on the list, and gone with it, all internal: `Settings::retract_links`,
`settings::Factory::retract_links`, `queue::fields::Options::retract` (and
`queue::fields::retract` takes no options), `workshop_sync::fields::Rules`
(`plan` and `keep` take the App's login) and
`workshop_sync::watch::Watched::retract_links`. No `factory-api` item
changes, so the end-to-end tests are not affected. The key stays off
`retired.names`, since the loader names it to ignore it, and none of the
internal names is distinctive enough for it.

### Plugin skills are building

tehas 2.0 keeps `tehas plugin skills --json`
(`api/plugin-skills.schema.json`) outside its frozen surface, as a
building feature, and 2.1 reshapes it. A frozen type over it would force
industry 2.0 onto a 3.0 when tehas ships plugins, so factory-api's
wrappers of it leave the list and stay building, as tehas's do.

| Changed | Kind | Readers |
| --- | --- | --- |
| `PluginSkills` (with `chat`, `skills`, `from_exit`, `none`, `shaping`), `Skill` and its fields, `ChatHost` and its words, `plugin_skills_args`, `Factory::plugin_skills` | `factory-api` items, now building | The gate's `factory plugin-skills` and the wizard and Obeya skill routes, which keep working. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |
| `GET /wizard/skills` | route, now building | Industry's own wizard (`crates/wizard/src/workshop.rs`), which ships with it and keeps working. Obeya reads `GET /obeya/f/<factory>/skills`, which stays public |
| `Shaping` and its fields `section`, `skills`, `labels` | `factory-api` items, now building | The wizard's turns (`crates/wizard/src/turn.rs`, `tools.rs`) and the workshop assistant (`crates/workshop-sync/src/assistant.rs`), which shape a chat host's system message from them. They ship with it, so nothing to do |

### Machine setup is building

Machine setup moves to tehas-infra before 3.0 (the owner, 2026-11-25), so
its names leave the list and are building in 2.x: a 2.x release may change
or move them without breaking this contract. They work as before.

| Changed | Kind | Readers |
| --- | --- | --- |
| `[backend]` and its `image`, `kind`, `platform`, `release_repo` and `user` in industry.toml, `[machine]` and its `packages` and `ssh_keys` in factory.toml, with `value industry.toml [backend] kind incus` beside its setting | `section`, `setting`, `value`, now building | Industry's own provision code, which ships with it and reads them as today; the end-to-end tests' config-render fixture sets `[backend]` `kind` and `user`, and takes this with its next pin. No adopter action: the settings keep working |

### The refresh ask is `tehas refresh --pr N --json`

Industry asked for a pull request's refresh with `tehasbot refresh --pr
N`, the 1.x alias of `tehas refresh`. It now runs `<home>/tehas/bin/tehas
refresh --pr N --json`, as the factory's user, with the same `HOME` and
`PATH`. tehas v1.0.0 and v1.0.1 list `command refresh` and `flag refresh
--json` in their surface, as does every tehas from `factory_api::LOWEST`,
so every managed factory accepts the command. No public name changes. `tehasbot
clean` stays until tehas has a public verb for it.

| Changed | Kind | Readers |
| --- | --- | --- |
| `refresh_pr_args` builds `refresh --pr N --json`, the arguments after `<home>/tehas/bin/tehas`, not after `tehasbot` | `factory-api` fn (its value) | provision's `Incus::refresh_pr_args`, which the loop's refresh asks run. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |
| `RefreshAsk::from_exit(code, stdout, stderr)` takes the standard output too. The exit status decides; the refresh object gives a decline's reason, and one that says the other way from the exit is `Broken`. Without an object the reason is read from standard error. Either way it is one line of at most 200 characters | `factory-api` method (its signature) | industry-loop's `ask_refreshes` (tick.rs). The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |

Not on the list: factory-api's `Refresh`, the object as industry reads it,
which is crate-private.

### Epic #415's deploy settings are gone

Epic #415 planned `industry` commands that deploy an app's release to one
factory's machine and roll it back, gated on the app's store schema. Only
the settings and the pieces under them were built, and no command read
them. The owner decided on 2026-11-22 that industry 2.0 drops the epic's
code, and 2.0 removes the settings with their secret. The owner ruled its
settings ignored, not refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| `INDUSTRY_DEPLOY_TOKEN` | `secret` (building) | Operators who set it by hand, in the app's own layer `<app>.env`. `industry upgrade` unsets it from the shared layer, millwright's and the 1.x concierge's, each factory's and, while `industry.toml` holds `[[app]]`, each app's. Once `[[app]]` is taken out of the settings repository, a token left in an app's layer is unset by hand, with `industry secrets unset INDUSTRY_DEPLOY_TOKEN --factory <app>` |

Not on the list, and gone with it, all internal: `settings::App`,
`Settings::apps`, `settings::DEPLOY_TOKEN`, the `settings::deploy_gate`
module (`decide`, `Gate`, `Reason`), industry-host's `creds::DEPLOY_TOKEN`,
`creds::deploy_token` and `creds::deploy_reader`, and millwright's
`Gh::tags` and `Gh::file_at` with their token check. No `factory-api` item
changes, so the end-to-end tests are not affected. The distinctive names
are in `retired.names`.

### The terminal chat is gone

The terminal chat let a person ssh'd into a factory chat about a ticket
with `tehas chat <n>`, signed in through a code they approved on the
factory's host site. It was experimental and off by default. The owner
decided on 2026-11-22 that industry 2.0 drops it, and 2.0 removes its
setting, its routes and its field of the bridge's answer. The ticket page
keeps each person's chat about a ticket. The owner ruled its setting
ignored, not refused ("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| `POST /host/cli/sign-in`, `GET /host/cli/sign-in/<id>`, and `GET /host/cli/ticket/<n>` with `POST` of its `say` and `choose`, on a factory's site | `route` (building) | A `tehas chat` client. No tehas release has one: tehas 2.0's vendored surface names no `tehas chat` command and no `chat` field of the bridge's answer. Each now answers 404 |
| `GET` and `POST /cli/approve` on a factory's host site | page (building) | A person approving a terminal's code. It now answers 404 |
| `chat` (`signIn`, `ticket`) in `GET /host/bridge.json` | `field` (building) | A `tehas chat` client, as above. The workshop sent it only while `terminal_chat` was on |

Not on the list, and gone with it, all internal: the workshop's
`terminal` module (`view`, `pick`, `Pick`, `VERSION`, `SAVE_EDIT`), its
`TERMINAL_SIGN_IN`, `TERMINAL_TICKET` and `TERMINAL_POLL`, the
`terminal` argument of `bridge_answer`, and workshop-auth's terminal
sessions (`TERMINAL_TTL`, `TERMINAL_ASKS_MAX`, `TerminalPoll`,
`terminal_code`, `Auth::with_terminals`, `terminals`, `terminal_start`,
`terminal_approve`, `terminal_poll` and `terminal_person`). No
`factory-api` item changes, and the end-to-end tests call none of these
routes, so they are not affected. The distinctive names are in
`retired.names`.

### The app's ID is `[adapter] app_id` alone

1.0 read the app's ID from `[github] app_id`, else, while `industry.toml`
had no `[github]`, from the secret `INDUSTRY_GITHUB_APP_ID`: the stand-in
`industry github setup` wrote so a new app worked before its pull request
was merged. The owner decided on 2026-11-22 that industry 2.0 drops the
GitHub first-run legacy paths. 2.0 reads the ID only from `[github]
app_id`, and `industry github setup` no longer writes the secret.

| Removed | Kind | Readers |
| --- | --- | --- |
| `INDUSTRY_GITHUB_APP_ID` | `secret` (outside the surface, as an old name) | Hosts set up with `industry github setup` before `[github]` was merged, and every command and part that acts as the app. `industry upgrade` keeps 1.0's choice: with `[github] app_id` set it stays, and each layer whose secret held another value, or no app ID, says so as the secret is unset. Without `[github]`, the shared layer's value goes into `[github] app_id` in the host's checkout, said as a change for the settings repository. It stops with nothing changed when that value is no app ID, when only a part's own layer holds the secret, or when a part's layer, millwright's, the 1.x concierge's or a factory's, holds another value: 1.0 acted as that part's value there, and 2.0 acts as one app. Then the secret is unset from every layer, each named. The move and the unset run only when 2.0 or later runs `industry upgrade`. The jump from 1.0.x is run by the 1.0.x program, which runs no rewrite, so 2.0's `industry settings check`, run as root on a host, refuses while `industry.env` holds the secret and `industry.toml` has no `[github]`: that upgrade stops with nothing changed until `[github] app_id` is merged. A secret left after the jump is unset at the next upgrade, or by `industry secrets unset INDUSTRY_GITHUB_APP_ID [--factory <name>]` |
| The first run's stand-in | behaviour | Operators. `industry github setup` stores the app's key and the sign-in's client ID and secret, prints the `[adapter] app_id` lines for a pull request, and keeps the ID nowhere else. Nothing acts as the app until that merge reaches the host: `industry init` waits for it (`waiting for [adapter] app_id in industry.toml`), and a second `industry github setup` stops and says the same instead of checking. `industry workshop create` no longer puts the ID in the workshop's secrets, and the workshop reads no such file |

Not on the list, and gone with it, all internal: `settings::GITHUB_APP_ID`,
`settings::app_id_in` and the private `app_id_of` and `app_id_with`, the
`secrets` argument of `settings::app_id`, of
`settings::view::acting_app_id` and of the engineer's and Obeya's
views' `app_id`, the `Settings` argument of `settings::obsolete` (the
function went later, with its warning that `GH_CYCLE_TOKEN` was set), the
workshop's `config::app_id` and the upgrade's `old_app_id`. No
`factory-api` item changes, so the end-to-end tests are not affected. The
distinctive names are in `retired.names`; the secret's name stays off it,
since the rewrite names it.

### The industrial engineer and cycle scoring are gone

The industrial engineer scored merged factory cycles against written
rubrics, and filed cycle findings from the cycles that parked or failed.
The owner decided on 2026-11-25 that industry 2.0 drops it. 1.0's
`industry` binary and settings carried the engineer's command, flag and
settings; the `industry-engineer` program itself was in no release, so no
host runs it. 2.0 removes the frozen 1.0 surface with them, and the
queue's cross-project hold and the `cross-project` label, which only cycle
findings needed. The owner ruled its settings ignored, not refused
("Removed settings are ignored").

| Removed | Kind | Readers |
| --- | --- | --- |
| `industry engineer` and `industry engineer scores`, with its `--engineer`, `--factory` and `--rubric` | `command`, `flag` | Operators. 2.0 answers them with its usage and 64. Nothing scores a cycle, so there is no trend to read |
| `--engineer` of `industry status` | `flag` | Operators. `industry status --engineer DIR` exits 64; drop the flag. The status prints no `scoring:` or `findings:` line, also for a 1.x snapshot whose `features` lists `engineer` |
| `INDUSTRY_ENGINEER_GATEWAY_KEY` | `secret` | Operators. Nothing reads it, and no host read it before: the engineer's program was in no release. A copy left in a layer does nothing |
| `engineer` in `features` | value of `industry status --json` (`api/status.schema.json`) | Readers of `features`. A 2.0 host never lists it; a 1.x snapshot that lists it still reads |
| The reserved factory name `engineer` | behaviour | Operators. It was the engineer's caller name at the gateway. A factory may now be named `engineer` |
| `improvement` and `cross-project` of `file-issue new` | flag of the millwright's script | Millwright agents. Industry files no cycle finding of its own, so `file-issue new` takes `security` alone and answers either word with its usage and 64 |
| `cross-project` | `label` | Operators and the millwright's agent. Industry neither reads nor writes `cross-project`. A label already on a repository is left as it is and means nothing to industry 2.0 |
| The queue's cross-project hold | behaviour | Operators and the millwright's agent. An issue with both `tehas:improvement` and `cross-project` was held, never marked to start, and the millwright skipped it as `held-cross-project`. Nothing files such an issue now: industry files no cycle finding, and tehas removed its improvement loop and asks for the label to come off open issues. So the queue and the millwright treat it as any other issue; take a label off one that should not start |
| `industry-mcp failing-scores`, with `MW_ENGINEER_DB` | verb of the millwright's MCP tools (internal, no surface line) | Millwright agents. industry-mcp failing-scores is gone with the engineer: nothing scores a cycle, so there is nothing failing to list. industry keeps `industry-mcp` and its other verbs |

Not on the list, and gone with it, all internal: the `engineer` and
`rubrics` crates, the `industry-engineer` program, `mcp::scores`,
`settings::view::engineer`, `Settings::engineer_on`,
`settings::ENGINEER_GATEWAY_KEY`, `github_client::ports::ENGINEER` (the
caller `engineer.pass`), `queue::ticket::industry::IMPROVEMENT`,
`testing::read_files` and the rubric files in `skills/industrial-engineer/`.
The trait vocabulary (`trait_ok`, `SHAPES`) moved to `millwright::mem`,
which `mw-mem` reads. The engineer's reads through tehas's ports, 2.0's
earlier change, go with it. No `factory-api` item changes, so the
end-to-end tests are not affected. The distinctive names are in
`retired.names`.

### The loop reads the pull requests awaiting review through tehas's ports

The loop reads each factory's open pull requests, for its `wip` count and
the refreshes industry schedules, through tehas's ports
(`Board::open_changes` with each change's files and the issues it closes,
`Blueprints::several` for the bodies of busy issues, `Identity::me` for
the App's login), as the factory's own account narrowed to reads, one
pass a factory over the adapter's GitHub site of its repository. main.rs
builds those sites on one `github_client::ports::Program`: the host
programs' one ledger in industry's shared state root (the parent of the
loop's `--state`; on a host `/var/lib/industry/state/ledger/`, beside the
loop's and the millwright's parts), one line on stderr per health notice,
and one store of the factory's tokens. What reading through the ports
changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| The words of a failed read | log line, `industry status` | Operators. A factory's reason for no count is in our words, `the code host did not answer within 10s`, `a list, or a part of one change, past its bound: ...`, `the code host's budget is spent until <time>`, never GitHub's text |
| A credential GitHub refuses | behaviour | Operators. As in 1.x, a 401 (`SignedOut`) forgets the factory's kept tokens and facts (`TokenStore::forget`), once a read, and a missing installation is the adapter's to forget. A 403 (`Forbidden`: a missing permission, a SAML or IP block, one repository out of reach) keeps the token, which it says nothing of. Either stops that factory's read: no body is read and no other credential is tried. The plan's row 13 said `Forbidden` forgets too; the lead ruled it does not |
| The turn's time limit | behaviour | Operators. Before, the turn waited at most 10 s on all reads. Now 10 s from the turn's start is every handle's deadline, in whole seconds rounded up and at least one: past it a call answers a timeout with no request. A pass that overruns it by more than the ledger's lock wait (5 s) is read as timed out |
| A spent budget or an outage | behaviour, stderr | Operators. The loop's GitHub sites keep GitHub's health in the host programs' ledger, so a pool one program meets spent holds the loop's calls in it with no request, and a change is said once, on stderr |
| A merge state GitHub has not worked out but calls dirty | behaviour | Operators. Before, only `mergeable: CONFLICTING` asked a refresh. The adapter reads `mergeStateStatus: DIRTY` with `mergeable: UNKNOWN` as a conflict too (the ports' "a conflict wins"), so the loop now asks a refresh for such a pull request |
| The issues a pull request closes | behaviour | Operators. Before, the first five, of any repository, matched by number, so one closing an issue here and another project's issue closed two and was never asked for. Now every one of the factory's repository is read and another project's issue is left out, so such a pull request is asked for on its issue here. One whose marks could not be read keeps the pull request from being asked for, and counts it as awaiting review |
| What a refresh record saw | state file | None. A record keeps each label by its name, as 1.x did, so a record 1.x wrote reads as seen for the same labels and no pull request is asked for again after the upgrade. Only a label whose name no mark can hold (not a mark name: past 50 characters, or another character) is left out of what a read sees; a record holding one is asked for once more |
| The requests a read sends | behaviour | None in the common case. Before, one GraphQL question a page of 25 open pull requests (2 for 30), and one for the busy bodies. Now the Board's list in pages of 25 with each pull request's files and the issues it closes in the page: 2 for 30 open pull requests, each closing an issue (pinned by github-client's `the_loops_open_changes_of_thirty_cost_two_requests`), and one for the bodies. A part a page holds less of is read apart for that pull request alone, and a pull request past the files' bound has the list read again without files and each one's files apart, one after another on the turn's deadline. A factory whose read passes the deadline has no count, and with a `wip` starts nothing until a read answers |

No public name of the surface changes. `refresh::Pull`,
`Mergeable::from_github`, `reviews::query`, `query_after`, `next_page`,
`joined`, `bodies_query`, `bodies`, `pulls`, `refused` and `PAGE_MAX` go;
they are in `retired.names`. No `factory-api` item changes, so the
end-to-end tests are not affected.

### file-issue files through tehas's ports

The millwright's `file-issue` searches, files and comments through tehas's
ports (I4 slice 12): `Tickets::search`, `TicketWrites::ensure_mark`, `file`
and `note`, and `CodeHost::facts` for a component's visibility, one site
per repository. It acts as the operator's own `gh` login
(`Actor::Operator`, on `github_client::ports::operator_site`), as it did.
The operator is never ours: `AccountKind::Ours` is the App's
bot account alone, by its type (`Bot`) and its numeric id, and nothing the
operator's credential makes or reads is. What going through the ports
changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A search's hits | behaviour | The millwright's agent. Before, GitHub's search decided a hit, in titles, texts and comments, and the words were GitHub's query syntax. Now a hit holds every word, ASCII case folded, in its title and text (`search`) or its title (the same-title check before a filing); a comment is not searched, and a word that spells a qualifier (`repo:x`, `-x`, `OR`) is a word, so no words reach past the repository |
| The state word of `file-issue search` | output | The millwright's agent. `open` or `closed`, where it was GitHub's `OPEN` or `CLOSED` |
| A filing whose answer was lost | behaviour | Operators. Before, a time limit or a failure after the issue was sent was an error, and filing again could make a second issue. Now a filing whose answer did not come (`Unavailable` with the request maybe sent, or an answer that did not read), the filing's own or the pass's around it, says at once that it may have been filed and to search the backlog before filing again, exit 1. The operator files, and an operator's issue cannot be told from another person's, so nothing reads the backlog to settle it. It is never sent again. A comment whose answer was lost says it may have been posted, exit 1, and is not posted again |
| The component's label | behaviour | Operators. Before, it was made, and on any failure its colour set. Now it is read first, then made or its colour put back only when it differs; a label already right sends nothing. The other labels are asked for on the filing, as before, and not read back: they are asked, not promised (Decided 118), and a filing GitHub made is the filing whatever labels it dropped |
| A component whose label can be no mark's name | setting | Operators. An `MW_COMPONENTS` name whose `component:<name>` is past 50 characters, or holds a character other than letters, digits, `-`, `_`, `:`, `.`, `/` and space, is left out, said on stderr (`MW_COMPONENTS leaves out <names>: ...`); a finding about it is not a component's. Before, it was taken: GitHub refuses a label past 50 characters, and took the other characters |
| A text holding one of the factory's markers | behaviour | Operators. A finding (its title or its filed text) or a comment whose text holds a marker of tehas or industry is refused before any request: no search, no label, no write. The backlog's site says what a marker is (`Site::holds_marker`, the adapter's own check). `file-issue` exits 65 (`file_issue::MARKER`, the code of a body that holds a token) and says why: the body holds a marker, the site could not be asked about markers, or the body is too long to be asked about (about 1 MiB). The adapter writes markers alone |
| The words of a failure | log line | Operators. GitHub's own text is our words: `<repository>: the search: <outcome>`, `the filing: <outcome>`, `the label <name>: <outcome>`, and the visibility notice names why the facts did not read |
| A component left out of `MW_COMPONENTS` | behaviour | Operators. A component whose name is left out (the row on a label that can be no mark's name) is no component at all: its repository is not searched by `file-issue search`, where 1.x searched it. A finding already filed there is not seen, so a duplicate may be filed in the backlog |

No public name of the surface changes. `file_issue::Tracker` and
`file_issue::is_private` go; they are in `retired.names`. No `factory-api` item changes, so the end-to-end
tests are not affected.

### The batch millwright reads the App's login through tehas's ports

`industry millwright` reads the App's login, the account the factories
without an App of their own post as, through the adapter's
`Identity::me`, as the batch run's agent on the first factory's site (I4
slice 21's millwright glue). Before, it was the App's setup through the
host's runner (`provision::github::login`, `Runner::app_login`, since slice
22c), which reads `GET /app`; #2817 retired both with the other reads of
App facts.

| Changed | Kind | Readers |
| --- | --- | --- |
| The App's login | behaviour | Operators. Read as the App's bot account: `GET /app` with the App's key, then the bot account `<slug>[bot]` by its login, which the adapter checks is a bot of the id it knows, so a later read of the run tells the App's own comments by id. A failure stops the run before any factory, as before, in our words: `the account of the adapter's app: <outcome>` |
| A factory with an App of its own | none | As slice 14 left it: the run acts as industry's App on every factory's site, its agent token minted over that repository alone, and reads the factory's own App's bot account by its login (`Identity::account_by_login`), so its comments are told by id. The factory's own App's key is in its own layer, so the run never acts as that App, and no token over several repositories (`token_over`) is minted |

No public name of the surface changes. `millwright::act_as` takes the
first factory's site in place of a runner and the App; it is not in the
surface. `provision::github::login` stood for provision's own callers
until #2817 cut the reads of App facts; it is in `retired.names`. No `factory-api` item changes, so the end-to-end tests are not
affected.

### om's field reports file through tehas's ports

`industry om intake` reads, files and raises field reports through
tehas's ports (I4 slice 21), as the App's agent (`Actor::Ours(Scope::Agent)`),
one pass a write over the adapter's GitHub site of the factory's
repository, built on the host programs' `github_client::ports::Program`
as the loop's sites are. A write that may have been made is looked for by
`Tickets::find_marked` (the issues carrying `om`, open or closed, whose
text or a comment holds om's marker of that fingerprint) and, when that
finds none, by a search of the fingerprint's text among the issues
carrying `om`. An issue is filed with `TicketWrites::file`, its labels
made first with `ensure_mark`; an elevation is a `note` and a `mark`. The
marker is the adapter's to write, `<!-- tehas-om fingerprint=<fingerprint> -->`
as 1.0 wrote it, so the issues 1.0 filed are found by it and never filed
again. The labels, the marker's text and om's state file are unchanged.
What going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| The look for a pending write | behaviour | Operators. Before, the om issues were listed (open and closed) and one whose body held the marker's text anywhere, by anyone, was the filing. Now the App's bot account is read first (`Identity::me`), and the adapter reads each om issue whole, its text and every comment: a marker it reads there is the filing only in a text or comment written by the App's bot (its type and numeric id), unedited or last edited by the bot or by an account whose standing on the repository is Triage or higher (read through the adapter's identity, by the one rule of who may act). A marker in a quote or code, one a person wrote, or one in a text anyone else last edited, even an edit that kept the marker, is not; nor is one edited by an account GitHub names no permission of. Past 200 issues carrying `om`, or in an issue past 1000 comments whose text holds no marker of ours, that read is cut (`Unread(Cut)`), and om then reads the newest updated om issues made since the write began, less an hour for the clocks, for the marker in their text. When neither finds one, a search for the fingerprint stands beside them: a hit is the filing only when it carries `om`, is the App's bot's own text by the same rule, and holds `tehas-om fingerprint=<fingerprint>` as visible text (the draft's own marker, escaped by the neutral pass, as 1.0's bodies hold it). Of several, the lowest number is the filing. A failure of any read files nothing, and the write stays pending |
| The labels | behaviour | Operators. Before, the labels were asked for on the filing and GitHub made those missing. Now each is made first if it is missing (`ensure_mark`, its name alone, so a colour or text a person gave it is kept), then asked for on the filing or put on after the note. A label that cannot be made fails the write before anything else is sent |
| A draft whose text holds a marker after the neutral pass | behaviour | Operators. A title or text that still holds a marker of tehas or industry (in a fence the pass keeps as written) is skipped and said once (`<file>: skipped: the <title or body> still holds a marker: the adapter writes markers alone`); that version of the file is recorded, so a later pass does not say it again. The repository's site says what a marker is (`Site::holds_marker`), and it is asked before anything is looked for or sent on GitHub. A site that cannot tell files nothing: `<file>: the site could not be asked whether the <title or body> holds a marker; not filed`, said on each pass while it lasts, and the draft is filed once the site answers. Before, it was filed, and the marker in it read as the factory's |
| An elevation's writes | behaviour | Operators. The label is made and put on first, then the note with the marker: a pass that fails after the label tries again with no second note. Before, the comment went first, then the label |
| The words of a failure | log line | Operators. `<factory>: <file>: open the issue: <outcome>`, `raise the issue: <outcome>` or `the search for its marker: <outcome>`, in our words, never GitHub's text |
| GitHub's tokens and budgets | behaviour | Operators. Each factory's site mints its own agent token over its repository alone, kept in memory for the run. The reads spend GitHub's GraphQL budget, and a spent budget or an outage is held in the ledger under the parent of `om intake`'s `--state`, said once on stderr. That is the loop's ledger, shared with it, only when both `--state` folders are parts of the same state root, as the units set them (`/var/lib/industry/state/<part>`) |

The wizard does not move in 2.0: it reads GitHub as a stranger, or with
its given token, as in 1.x, through github-client's `anonymous` reads, with
the stranger's reserve unchanged. Nothing a person or an operator sees
changes there (a written departure until 2.1, in docs/architecture.md).

No public name of the surface changes. `om::Github` goes; it is in
`retired.names`. No `factory-api` item changes, so the end-to-end tests
are not affected.

### A question of a kind industry does not know reads by its text

tehas may add a kind of question in 2.x (a plugin's answers, under an
`answer:<kind>` grant). Industry 2.0 keeps reading the whole question, by
its own reader rule ("Rules for readers and writers"): `factory-api` reads a
kind it does not know as `factory::QuestionKind::Unknown`, from
`tehas question --json` and `tehas answer --json` alike, and a choice word
it does not know in an answer as the crate-private `ChoiceWord::Unknown`.
Both enums are `#[non_exhaustive]`. What that changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory::QuestionKind` gains `Unknown` and is `#[non_exhaustive]`: a kind tehas adds reads as it, and the gate writes it back as `unknown` | public enum (`variant factory::QuestionKind::Unknown`) | Programs built on `factory-api` that match on the kind must have an arm for other kinds. The end-to-end tests use `factory::{AnswerAsk, AnswerOutcome, Choice, Output}`, not `QuestionKind`, and `Choice` does not change |
| A question of a kind industry does not know | behaviour | People on the ticket page and in Obeya. Before, `tehas question` with a kind other than `park` or `plan` did not read, and the page said the question could not be read. Now it reads with no choice: every item it lists, in version 1's shape or any other, is passed over, never pressed (a known kind still refuses an item out of that shape, and `choices` stays a required list). The comment it names is marked as the question in the logbook and drawn by its text, the block the labels show offers no button, and its note, and any proposed answer, says `ticket_chat::UNKNOWN_KIND`, before whether the person may answer. The assistant is told the same reason. The answer press asks `tehas question` again before it sends anything, and refuses with 409 and the same words while a question of an unknown kind waits, however it was pressed: a page drawn earlier, Obeya's words, a direct press or a proposal. A question that does not read then leaves the press to `tehas answer`. Its other fields keep their checks |
| An answer of a kind, or with a choice word, industry does not know | behaviour | None today. `tehas answer --json` with such a kind or word reads, an option number with the word or without, and is never the answer asked for. A word industry does not know is another answer (`tehas answer: it recorded another answer than ...`), as a plugin's answer is. The answer asked, by the person, recorded to a question of a kind industry does not know, is an error of its own: `tehas answer: it recorded #<n> <choice> to a question of a kind industry does not know` |
| The gate's `factory question` for such a question | gate line | The workshop. The gate writes the kind as `unknown`. A workshop and a gate ship together (`industry upgrade` updates both sides), so there is no mix in a supported install; were an older workshop to read it, `unknown` would not read there and it would say `QUESTION_UNREAD`, offering nothing, which is safe |

No name leaves the surface. `variant factory::QuestionKind::Unknown` is
added to it.

### tehas's repository is `tehas-app/tehas-factory`

The owner renamed tehas's repository. It was
`tehas-app/tehas` and is `tehas-app/tehas-factory` now. The product and
the `tehas` command keep their names. github.com redirects the old name only
until it is used again, so industry's own code names the new one
everywhere. A host's settings may still name the old one: the backend's
`release_repo` is refused (the owner's call), and every other setting
that names it loads with a note.

| Changed | Kind | Readers |
| --- | --- | --- |
| `[backend] release_repo` defaults to `tehas-app/tehas-factory`. An explicit `tehas-app/tehas`, in any case, is refused with 78 by `industry settings check` and every command that loads the settings, and the line names the new name: `industry.toml: backend release_repo "tehas-app/tehas" is tehas's old name; it is "tehas-app/tehas-factory" now`. No rewrite turns it into the new name: the host's settings repository changes it in a pull request of its own | `setting` (its default, and a value refused) | Hosts' `industry.toml` |
| A factory's `TEHAS_REPO`, `[backend] platform` (a clone of the old name) and `[[skills]] repo` that name `tehas-app/tehas`, in any case, still load, each with a note every command that loads the settings says: `factories/<name>/instance.env: TEHAS_REPO "tehas-app/tehas" names tehas's old repository; it is "tehas-app/tehas-factory" now, and github.com redirects the old name only until it is used again`. The factory whose own project is tehas is the one most likely to name it | `setting` (a note) | Hosts' settings repositories |

Not on the list, all internal: the host's front and `cargo xtask tehas`
download from the same constant, `settings::RELEASE_REPO_DEFAULT`, in
place of copies of their own (`front::REPO` and `xtask::REPO` go).
Release asset names, install flags, `vendor/tehas`, `cargo xtask tehas`
and industry's own repository and schema ids keep their names. No
`factory-api` item changes, so the end-to-end tests are not affected.

### The millwright's batch run, its index and `held` go through tehas's ports

The batch run (`industry millwright`) reads and writes each factory
through tehas's ports (I4 slice 14), as the App's agent
(`millwright::BATCH`, `Actor::Ours(Scope::Agent)`), on the adapter's site
of that factory's repository: the parked issues are `Tickets::list` of
the open tickets carrying `needs-human-attention`, each one is read whole
(`Board::work_item` with every note and event, `Unread(Cut)` past 1000),
who may answer is `Identity::account_by_login` with a standing of `Write`
or above, and the decision is `TicketWrites::note` with its markers
beside the text, then `mark` or `unmark` of the escalation. The tickets
index is fed by three deltas (`Tickets::delta`, `Blueprints::delta`,
`CodeHost::delta`, with the pull requests' conversation comments), each
from its own stored cursor. `held`, which `reserved` and the sweep ask,
reads `Board::work_item` as the operator's `gh` login (`Actor::Operator`,
on slice 12's `operator_site`). The markers are read and written by the
adapter: the factory's park (`Marker::Park`), millwright's decision
(`Marker::Millwright`) and its question's mark (`Marker::Project` of
`industry:asked`), in the forms 1.0 wrote them, so a comment 1.0 wrote
reads the same. What going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| The tickets index | state file | Operators. Schema 2 keeps a comment by the site's id within its project, its text without our markers, its park sig and decision word from its markers, and its author's kind and id beside the login. An index of schema 1 is brought over in place when the next run opens it: each comment's id as text, its stored text read again through the adapter's reader of markers, its author of kind `legacy` (told by login for one release), and the three deltas started from 1.x's two times, everything of those seconds read again, at most 500 changes a delta a run; the run's index line says `; more next run` until they are through. A 1.x binary does not read schema 2: going back to 1.x is deleting the index, which 1.x then reads again from GitHub |
| An index still reading its history | output | The millwright's agent. While the last sync left more to read (an index brought over, or a busy factory), `millwright-decisions` and `millwright-inbox` say `industry-mcp: <factory>: millwright's tickets index is still reading this factory's history; these records may be partial` on stderr, never a silent partial answer |
| Whose a stored comment is | behaviour | Operators. The index and the mcp verbs take millwright's decisions as the App's account (`ours`) and the factory's parks as the App's, or as the factory's own App's bot account, by its Bot kind and the id millwright's run read for it by login once a run, which the index keeps for its readers (the mcp verbs read no GitHub); with no id known no comment is that bot's; a login decides only for a comment brought over from 1.x |
| A busy list of comments | behaviour | Operators. The two deltas read one list of comments, by time, from where the last read ended. Comments of the other kind, and one whose address names no item of this project (a renamed or moved repository, said once), are passed over and the mark moves past them, so a busy list never stalls a delta; a list cut by the most pages a read takes says `more`, and a read that gave nothing says no more and reads on next time. A comment edited while the list is read is read where it moved to. The pull requests are read oldest updated first from the page the last read got to, so neither a pull request opened meanwhile nor a history of more than 10,000 fails the delta |
| The index's pull requests | behaviour | The model. A pull request is kept with its title, its marks and how it ended, not its text: the code host's delta reads digests. Its conversation comments are kept, as before |
| `millwright-decisions` and `millwright-inbox` | output | The millwright's agent and Obeya's readers of the MCP verbs. A comment's `comment` and `id` are the site's id as a JSON string (`"70"`), where they were a number. A decision's action is the index's `decision` column, the word of millwright's marker; the words a comment shows are its text without markers. An index of schema 1 is refused (`millwright's tickets index of an older schema; its next run reads it again`) until millwright's next run |
| Which comments are millwright's | behaviour | Operators. Its decisions and questions count only from the App's own account (`AccountKind::Ours`: GitHub types it `Bot` and its id is the App's bot account's, which the run reads by `Identity::me` once, on the first factory's site, and names with each call to every factory's site), never by login. A factory whose site does not answer `Identity::me` stops its run after its tickets are read; when the first factory's does not, the whole run stops. A factory with an App of its own has its bot account read by login once a run (`Identity::account_by_login`), and its parks count only from a `Bot` of that id; one that is not a bot account stops the run |
| Where a marker stands | behaviour | Operators. The adapter's reader takes a wrapped marker wherever it stands outside a quote and code: millwright's decision on a later line of its own comment counts, a park written inline counts, a quoted one does not, and a marker of millwright's that does not read still makes the comment millwright's. Before, the decision was the first line alone and a park a line of its own. Obeya reads the same way: an ask on a later line is an ask |
| The escalation's mark | behaviour | Operators. The run sets up `tehas:millwright-escalated` alone first (`TicketWrites::prepare_one`, Decided 127: made, or brought to the colour and text of tehas's labels table), then puts it on by `mark`. A label that cannot be set up never blocks an escalation or a question (the industry lead's ruling on #1708): on any refusal the mark goes on all the same, and stderr says `<repo>#<n>: tehas:millwright-escalated not set up (<outcome>); marked all the same`; only where that setup failed does GitHub make a missing label as the mark goes on, with no colour and no text. Before 2.0 the run made that label with its colour and text first and stopped when it could not |
| A decision's text holding a marker | behaviour | Operators. A text the model wrote that still holds a marker of tehas's or industry's in any form, after its HTML comments are shown, is refused by the adapter before any request (`Refused(Invalid)`), and the run fails there |
| Who may answer | behaviour | Operators. A candidate's standing is `Write`, `Maintain` or `Admin`; `Triage` is not. A custom role GitHub gives no evidence for fails the run, as an unknown permission word did |
| The words of a failure | log line | Operators. `<repo>#<n>: <outcome>` and `the tickets' changes: <outcome>` in our words, never GitHub's text; what each factory's site met is said once at the end of its run, `<factory>: the board: <outcome> (<n> calls)` |
| GitHub's tokens | behaviour | Operators. Each factory's site mints its own agent token over that repository alone, where one token over all the factories' repositories was minted; `act_as` reads the App's login and the id of its bot account, and nothing else |
| `held`'s login | output | `scripts/reserved` and the sweep. `held #<n> by=<login>` names the login folded, lower case, as the ports fold every account |

No public name of the surface changes; the surface generator reads the
millwright's marker forms from tehas's vendored table now. The batch run's
`GitHub` trait over `Gh`, `facts::Issue`, `EventKind`, the issue read's
queries, `make_label`, the marker text readers of the millwright, the mcp
verbs and Obeya go; they are in `retired.names`. No `factory-api` item
changes, so the end-to-end tests are not affected.

### The release tracker and an ask's subjects go through tehas's ports

The millwright's `release` verbs and `mw-mem ask`'s reads of an ask's issue
and pull request go through tehas's ports (I4 slice 15), as the operator's
own `gh` login (`Actor::Operator`, on slice 12's `operator_site`), the site
made when a verb first reaches GitHub. The tracking issue is read by
`Blueprints::blueprint` and written by `BlueprintWrites::edit` held to the
revision it was read at; its parts are what `Tickets::what_are` says each
number is, read by `several`, `parts` and `CodeHost::changes`; the merged
pull requests are `changes` of the merged since a time; the tags and
releases are `latest_release`, `release`, `resolve_tag` and `recent_tags`.
An ask's issues are `what_are`, then `several`, and its pull
requests `changes`, each number with its own answer. What going through the
ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| An edit of the tracker | behaviour | Operators and the millwright's agent. `take`, `drop`, `tick` and `shipped` hold each edit to the text they read: an edit someone made before the adapter's read for the write (`Conflict(Changed)`) is read again, the edit planned again from the new text, and tried once more; a second loss stops the verb, exit 1, `millwright: #<n> changed while it was edited, twice: nothing written; run the verb again`, nothing written and nothing logged. This narrows the overwrite, it does not close it: GitHub takes no condition with the write (no If-Match), so a person's edit in the moment between the adapter's read and its write is still written over. An edit whose answer was lost (sent, no answer that reads) says it may have been written, exit 1, nothing logged; the run again finds it done (`#<n> is already a part`, `#<n> is already moved out of #<t>`), exit 0, and logs it. Before, an edit wrote over whatever the issue held, and a `drop` of a part already moved out was refused |
| `shipped` | behaviour | Operators. The done parts are ticked, moved under `## Shipped in <tag>` and the tracker renamed in one edit, where it was three writes (the ticks, the body, the title), any of which could fail after another had written |
| More than 200 merged pull requests | behaviour | Operators and the millwright's agent. `show` reads the pull requests merged since the last release whole, at most 200. Past it, the line `untracked not-read: more than 200 merged since <tag> (<n> in all)`, or `more pull requests changed since <tag> than one read of the code host takes` when even a count of 1000 does not read, and a list that moved while it was read twice says so; each is said in place of the untracked lines, and the parts' verdict and its exit stand. Before, the list was cut at 200 and the rest not said. `--since <tag>` starts at the tag's release, or, with none published, when the tag itself was made; a lightweight tag with no published release has no time to start from and fails |
| The latest release | behaviour | Operators. The newest release made that is published and no prerelease, read from the list of releases a page of a hundred at a time, as GitHub's own latest; before, from the newest twenty alone, and none past them |
| A tag's age | behaviour | Operators and the millwright's agent. A tag's age is when the tag was made, as tehas's port says (`Tag.at`, Decided 128): the adapter reads an annotated tag's tagger date from the tag object and never a commit's date, so an annotated tag made just now on an old commit is pending, not stuck. A lightweight tag has no time of its own: `not-read <tag>: no time of its own (a lightweight tag), so its age is not known`, exit 2, never stuck; 1.x took its commit's date. The line says `<tag>: <n> min old`. The tag and its release are two reads, the tag first, so a release published between them is read as published; the newest tag is the newest made, of every tag (the adapter reads them all, up to 1000, since GitHub pages them by their commits' dates), and a named tag is read by its name and dated from the same whole list whatever its age; past 1000 tags a tag's age is `not-read`, never stuck |
| A missing tag | output | Operators. `tag       not-read the tag <tag>: no such tag`, or `the newest tag: no such tag`, where it said `<repo> has no tag <tag>` |
| A part's state | behaviour | Operators. An issue's open closing pull request is the open one of the lowest number among those whose closing references name it, where it was the first of three GitHub gave; its sub-issues are its parts in this repository; `blocked` and `queued` are the block and approve marks. A taken number that is neither an issue nor a pull request stops `take`, exit 1 |
| An ask's subject | output | Operators and the workshop's deck. A retired ask's line says `issue #<n> is closed` and `pull request #<n> is merged` (lower case), where it said `CLOSED` and `MERGED`; a waiting issue is named by the mark as the site spells it; a number that is nothing reads `not found, or not visible to this actor`. An issue updated after the answer is compared by time, not by text; an answer's time that does not read is never settled |
| The words of a failure | log line | Operators. `millwright: <what>: <outcome>` in the ports' words, never GitHub's text |

No public name of the surface changes. `TrackerGh`, the tracker's queries,
`impl Subjects for Gh` and the subjects' query and its parse go; they are in
`retired.names`. No `factory-api` item changes, so the end-to-end tests are
not affected.

### The ticket page reads and presses through tehas's ports

The workshop's ticket page, Obeya's ticket answer and the assistant's
ticket reads read one ticket through tehas's ports (I4 slice 17):
`Board::work_item`, as the factory's account narrowed to reads, with the
ticket's newest 100 notes, its approvals and its closes in a window of
100 each, and the five changes that close it in any state. A press, a
close and a logbook entry are written with `TicketWrites::apply` as the
person who pressed (`Actor::Person`), their user token held for them by
the site; whether the number a duplicate names is a ticket is
`Tickets::what_is`. main.rs builds one site a factory
(`github_client::ports::person_site`), and the workshop lends it the
person's token (`web/lender.rs`). What going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| The words of a failed read or press | page, log line | People and operators. A ticket that could not be read, or a press GitHub did not take, says it in our words (`GitHub could not be reached just now`, `GitHub's budget for this is spent until 14:05 UTC`, `GitHub does not allow this here`), never GitHub's text |
| A token GitHub no longer takes, on a press | behaviour | People. As in 1.x, the press answers 401 `sign in first` and the person's sessions end everywhere, save those of a sign-in opened after GitHub was asked; now that is read from the press's `Outcome::SignedOut`, never from GitHub's words. The site drops the token, so a session that still holds it presses nothing more, with no request, until the person signs in again. The wizard's and Obeya's walk routes end the sessions on their reply's sign-out, no longer on its status |
| A press cut part way | behaviour, chat, store | People. Before, a press whose comment was posted and whose labels or close then failed answered 502 and was kept nowhere, and pressing again posted a second comment. Now the press's note stays in the chats, said with `(cut short)` and logged at the note's address, and what is left of the press is kept for the person in the store's new `cut_presses` table (made on first use; nothing else migrates). It answers 502, saying to press again. The same person's next press of the same action, within 30 minutes, reads the ticket afresh and finishes it: its note found (by its id, or, when GitHub did not say whether it was posted, by a comment of theirs since the press with the same text and markers), only the marks and the close left are applied; not found, the press is posted again whole. The rule and the state are not asked again for it, so the half-applied state cannot refuse its end. The note is never posted twice |
| The first view of a ticket | page | People. It is drawn from the ticket as a page last read it, while that read is at most four freshness periods old (`issue_fresh` is 15 s, so a minute by default), else from the board's copy the last sync read (I4 slice 18, #1736), as 1.x drew it from the sync's copy of the issue. A ticket neither has read has no first view, and the page waits for the full one |
| The pull requests a page reads of a ticket | behaviour, page | People. The five newest that close it, open first, in any state, as 1.x read five. With more than five open ones (a fork's pull requests can add them), the ports refuse a short list, so the ticket is read again without them: no pull request is drawn, the view says `changes_unread`, and the state and presses stand, where 1.x took the first five |
| A note too large to read whole | behaviour | People. The ticket is read again with its notes cut to the adapter's bound, as 1.x's logbook showed a long note cut; the page is never blank and its presses stand |
| The logbook's entry ids | page | Obeya and the page's script. An entry's id is its comment's id as the site names it: on GitHub the comment's number, as before. A comment GitHub gave no address for is no longer named by its place |
| The millwright's ask and acts on Obeya's ticket answer | behaviour | Obeya. They are read from the markers the adapter reads out of each comment: the millwright's first marker for the ticket, wherever it stands in the comment, where 1.x took an ask only from a marker on the comment's first line. A millwright's marker that does not read is an act said as a comment, never an ask |

No public name of the surface changes. `ports::Issues`, `ISSUE_QUERY`,
`Gh::issue`, `Gh::write_step` and `progress::Pr` go. All
but `Gh::issue`, a name the millwright's own client still has, are in
`retired.names`. No `factory-api` item changes, so the end-to-end tests
are not affected.

### The queue, the fields and the achievements read through tehas's ports

The workshop's sync reads a factory's open tickets through tehas's ports
(I4 slice 18): `Board::open_work` as the factory's account, each ticket
with its newest 100 notes, its newest 100 marks put on and 100 taken off
(each kind in a window of its own), its newest 20 kind changes and 25
links added, and the five open changes that close it. The fields pass
reads the same answer and writes with `TicketWrites::set_kind`,
`wait_on` and `stop_waiting`; the achievements panel reads
`Board::closed_work`; the `epic` mark is `TicketWrites::mark` after `prepare_one` of that mark alone. One
`Program` a workshop process holds the ledger under `<state>/ledger/`,
the notices and the tokens, and the ticket pages' sites and the sync's are
built on it, so one outage or spent pool holds both and is said once. The
first view of a ticket page comes from the sync's `WorkItem` again when no
page has read the ticket lately (slice 17's interim goes), and Obeya's
rows read it with the readers of the ticket's own answer. What going
through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A ticket that does not read | behaviour, log line | Operators and people. In 1.x any failure failed the whole sync and paused the queue. Now a ticket whose read fails (past a bound, malformed) fails alone: it is in no view and is not started, a marker naming it still holds as on an open ticket, its kept state stands (it is never read as closed), and the log says it once while it stands. The rest of the queue is synced. While one does not read, the start order is never cleared: the ranking goes with `--only` even when it is empty, so the factory starts nothing outside it by its labels; and every ticket whose text names a path is held out of the order (`/queue`'s `held` says `#<n> did not read`), since the read cannot say what the unread one changes or whether a cycle or a refresh runs on it. A ticket that names no path still starts |
| More than five open pull requests close a ticket | behaviour | People. 1.x took the first five; now that ticket does not read (`Unread(Cut)`), as above |
| The label history | behaviour, store | People. 1.x read the last 100 label events of every kind together; now the newest 100 marks put on and 100 taken off, each apart, so a burst of one cuts none of the other. A ticket whose window is full, and whose events since the last sync's are not all in it, keeps its kept state with no history row, said once; it is never closed or failed for it. Its `epic` title is not marked while a window is full |
| The `epic` mark | behaviour | People. Written with `TicketWrites::mark`, that one mark made sure of first with `prepare_one`, never a preparation of the project's whole set on the sync's path; the set is prepared when a factory is made, adopted or checked. A mark that cannot be made sure of is still put on. A mark that cannot be written is said and tried on the next sync |
| A recent read reused | behaviour | People. A sync takes a read of the open tickets made at most 180 s before by a site of the workshop (the milestones' pass's), as the milestones' pass took the sync's in 1.x. A write through any site of the workshop drops it, the milestones' writes among them since I4 slice 19 and the wizard's and Obeya's since slice 20b; a write by anyone else is seen by the next read past it, at most 180 s on. The queue's `generatedAt` and `age` (`/api/<f>/queue`, `/obeya/f/<f>/tickets`, `/obeya/f/<f>/releases`) are those of the read the sync took, a kept read's own time, not the sync's |
| The fields pass | behaviour | People. It reads the sync's answer, no read of its own; the project's types come from `Tickets::kinds`. A link is the App's when the factory's own account added it (`AccountKind::Ours`: GitHub types it a bot and its id is the App's bot's, which the workshop reads with `Identity::me` at its start and gives its sites; the login decides nothing. A read that fails is said once, and with no id known no account is the App's, so no link is retracted (fail closed): the queues' sites ask again at the start of each sync, quietly, until one reads it, and say once that it did; every site of the workshop, the ticket pages' and the milestones' among them, takes the id as soon as a sync reads it, since a program's sites of one App hold it in one cell (I4 slice 19), and no other queue asks again); a type is a person's unless the factory's account or another program set it last. A write GitHub refuses for good is held as before; any other failure stops the pass, as before. The types are the enabled issue types the project offers (`Repository.issueTypes`, the field 1.x read with the App's installation token), read whole (at most 1000) where 1.x read the first 25; a person's project offers GitHub's own (Task, Bug, Feature), as in 1.x; a type turned off, or whose name no kind can be, is left out (#1736) |
| The changed files of a refreshed pull request | behaviour | Operators. Read only for the pull requests a held ticket's refresh is asked for or runs on, each by itself through `CodeHost::changed_files`, one request for each such pull request, its files up to 100. One with more files, or whose files GitHub will not list, do not read or are not found, counts as changing every path, alone, and its hold stands; it never fails the files' read (#1736). A failure of GitHub itself (unreachable, late, spent, signed out, forbidden) does: then each of them counts as changing every path, and the log says so. The board's read by their numbers is asked no more, because the adapter host sends nothing for it (tehas-app/tehas-industry#3113). The loop's read of a factory's open changes asks the board first and reads each change's files by themselves only where that answer is cut; it reads a change whose files' answer cannot be read (malformed, a path twice) as cut too: such a change may change anything, and the factory's count stands; a failure of GitHub itself (unreachable, late, spent, signed out, forbidden) fails that turn's read, as the list's own read does |
| The achievements read | behaviour | People. `Board::closed_work` since the window, with each ticket's two newest merged changes and their sizes, where 1.x took the first two closing pull requests and counted the merged among them. A card is a ticket closed as done (`CloseReason::Done`). A ticket that does not read fails the read, as a page of 1.x's did |
| A milestone and its rank | behaviour | People. A ticket's release is its target's title while the target is open (`TargetName.open`); a target whose openness the read does not say counts as none. A milestone kept by hand ranks by its number as the adapter reads it from the target's id (`ports::milestone_of`); the workshop never parses one |
| The epics the milestones read | behaviour | People. Read through the board, a fresh read for a person's press and a read at most 180 s old for the background pass; a ticket that does not read fails that read, never a short list of epics |
| A label event by another program | store, debug output | People and Obeya. 1.x read GraphQL's bare slug of another App as a person. Now an account the site types a bot that is not the factory's own is another program's: the history row's source is `Source::Bot` with its login (`read_from: "bot"` in the debug output's state events), never a person and never the factory. A mark only the factory writes stays the factory's |
| A ticket's `pulls` and `preview` | Obeya's wire | Obeya. `pulls` on `/obeya/f/<f>/tickets` lists a ticket's open closing pull requests in ascending number order, as the board gives them, where 1.x gave GitHub's order of `closedByPullRequestsReferences`. `preview` takes the first of `pulls` the factory lists a preview for, so with two previews it may name another one than 1.x did |
| A pull request of another repository that closes a ticket | behaviour, Obeya's wire | People and Obeya. The board reads only the factory's own repository's pull requests as a ticket's changes, so one from another repository is left out of `pulls` and does not put the ticket in review: a ticket closed only by another repository's pull request is no longer `in_review` (1.x listed it and read it as in review) |
| A label whose name is no mark | Obeya's wire, page | People and Obeya. A label whose name is outside tehas's `MarkName` rule (ASCII letters, digits, `-`, `_`, `:`, `.`, `/` and space, 1 to 50 characters), such as `won't fix` or one with an emoji, is shown in a ticket's `labels` on `/obeya/f/<f>/tickets` and `/obeya/f/<f>/releases` and on the workshop's own pages, from the site's names (tehas's Decided 130), as 1.x showed every label. It decides nothing: `urgent` and the queue read marks alone |
| The words of a failed read or write | log line, tab | Operators. In our words (`GitHub could not be reached`, the budget's `until`), never GitHub's |

No public name of the surface changes. The queue's and the fields' GraphQL
documents, `Gh::issues`, `open_epics`, `closed_issues`, `add_label`,
`pull_files` and slice 6's `typed` module go; their names are in
`retired.names`. No `factory-api` item changes, so the end-to-end tests
are not affected.

### The milestones and the release go through tehas's ports

The workshop's milestones pass, the Milestones view's presses and Obeya's
release routes read and write GitHub through tehas's ports (I4 slice 19),
under the caller `workshop.milestones`: the milestones are the tickets
port's targets (`Tickets::targets`, each one's number read by the
adapter), the tags `CodeHost::tags`, the tickets closed since the last
pass `Board::closed_work` and a release's tickets `Board::target_work`;
a milestone is made with `TicketWrites::new_target`, renamed, opened and
closed with `edit_target`, and a ticket put in one with `set_target`
(built in the adapter in this slice); the version bump is one
`CodeHostWrites::propose` from the default branch's head (`facts`,
`branch` and `file`), read back with `CodeHost::changes` of its one
number and its `checks`, merged with `merge` as a merge commit, closed with
`close_change`, and its merge commit tagged with `tag`. The pass writes as
the factory's account through the factory's queue site; a person's press
(the Milestones view's, Obeya's Prepare, Release, move, apply and a filed
ticket's release) writes as the person (`Actor::Person`), their user
token lent by the workshop (`web/lender.rs`), through the ticket pages'
site, as the ticket page's press does. The epics are read through the queue's site
as the sync reads them, under `workshop.sync`, so the pass may take the
sync's kept read. The frozen rules of [Milestones](#milestones) do not
change: the titles, the three slots, the roll, the two presses of a
release, and that industry never merges on its own. What going through
the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| Prepare pressed again | behaviour, Obeya's wire | People and Obeya. The bump is idempotent by what it holds: pressed again while its pull request is open (the store having lost the first press, or a press cut short after the branch or the commit), it answers that pull request, never a second one; 1.x asked GitHub for a second pull request and failed with GitHub's refusal. One short of its pull request records no pending release and says how far it got (`its branch and commit were made, its pull request was not`); the next press of the same bump finishes it. A bump closed unmerged opens anew on the same branch, as before |
| A branch of the bump's name already there | behaviour | People. Taken over, as 1.x's `is_bump` took it, when it holds exactly one commit past the default branch's history, of one parent, whose message is the bump's title (`release vX.Y.Z`), and no open pull request uses it, whoever wrote the commit (`Takeover::SameShape`). The messages compare once the spaces, tabs and line ends at the end of each are taken off, nothing else: 1.x took off all white space at the end. Any other branch of that name, and one an open pull request uses, is refused, said in our words (`the branch release-vX.Y.Z is there and is not this version bump, or an open pull request uses it`) |
| The merge's way | behaviour | People. Release merges the bump as a merge commit (`MergeHow::Merge`), named, where 1.x sent no way, which GitHub read as a merge commit: the same, and never the repository's default way, which is not the bump's to choose. Industry tags that merge commit |
| Whether a bump can be merged | behaviour, page | People and Obeya. The gate reads the port's `Mergeable` and the bump's checks (`CodeHost::checks`, every check run and status of its head), one read more while a bump waits than 1.x. The bump's own state is read as its digest alone (`CodeHost::changes` of its one number), never its files, reviews or comments, so a bump with many of them reads as 1.x's `GET /pulls/{n}` did. A digest that does not read whole (past the adapter's 100 labels or 100 closed tickets, which a bump does not have) fails closed with its reason, `pull request #N: more than the read takes`: the pass fails and its last view stands, and Release merges nothing and answers `502` `The tracker did not take the press.`, the reason in the log. It passes only a bump that can merge with its checks passed or none: checks failed, running or ended otherwise refuse with `The checks of the version bump have not passed yet.`, as 1.x refused GitHub's `unstable`; a conflict, a bump behind its base, a draft and a rule or a review it waits on are refused as before; a state or a reason not known, and checks that did not read, refuse with `Whether the version bump can be merged is not known yet.` (fail closed). `release.can` and its reasons on `/obeya/f/<f>/releases` keep their texts |
| `view.bump` on `/factory/<f>/milestones.json` | page | The Milestones view's script. Its keys and values are 1.x's, `mergeable` and `mergeable_state`, our own words now, mapped from the port's `Mergeable` and the checks (`clean`, `unstable`, `dirty`, `behind`, `draft`, `blocked`, `unknown`). No key changes. One value does: GitHub's `has_hooks` is now `clean` (its checks passed or none) or `unstable` (not passed), never `has_hooks`. The port's `Mergeable` folds GitHub's `HAS_HOOKS` into `Yes` with `CLEAN` and `UNSTABLE`, and tehas's ports carry no other word for it, so it cannot come back through them: a written departure from the lead's ruling 5 (coding-standard plan, I4), until tehas's ports carry it. No script of ours reads the value; the gate passed a `has_hooks` bump in 1.x and still does The public Releases view and Obeya do not show it, as before |
| A rename with an open or a close | behaviour | People. Two edits of the milestone, the rename first, where 1.x made one; a failure after the first is said with what was done, and the next pass reads the truth. None of the pass's or the presses' edits today renames and opens or closes at once |
| A sign-in GitHub no longer takes, on a press | behaviour | People. As in 1.x, a press of the Milestones view, Obeya's Prepare, Release, move, apply and a filed ticket's release answers 401 `sign in first` and the person's sessions end everywhere, save those of a sign-in opened after GitHub was asked; now that is read from the press's `Outcome::SignedOut`, never from GitHub's words (`obeya::sign_in_refused` went) |
| A milestone list or a release's tickets that do not read whole | behaviour | People. The milestones, the tags, the closed tickets and a release's tickets are read whole: past the read's bound (1000 tickets, as 1.x's ten pages) or with one ticket that does not read, the read fails and the pass or the press says so, never a short list; a release is never decided on a ticket it could not read. Of the closed tickets alone, more than the bound is no failure: the pass reads those closed since a later time that fit, says in the log from when, and goes on without the older ones, which join no milestone on their own. A ticket of a release with more than five open pull requests closing it does not read, so the release waits, where 1.x took the first five. A target whose id names no milestone number fails the read |
| The closed tickets the pass reads | behaviour | People. The tickets closed since the last pass that settled them all, less the hour's margin, by their close time (`Board::closed_work`), where 1.x read GitHub's issues updated since then: a ticket closed long ago and touched lately is no longer read again. A bug or task closed as completed joins the current milestone when a commit or a merged change of this repository closed it, or when who opened it or who closed it is one of `TEHAS_ALLOWED_LABELERS`, may write to the repository or is an App; a merged change of another project says nothing for it. A ticket whose closer's answer does not read waits and is asked about again by a later pass, while the others go on; one whose own answer is too long to read is asked about once, and then who opened it decides. Closed tickets join a milestone only until it holds 900: the log names the milestone, the rest do not join on their own, and the pass goes on |
| A milestone write and the sync's kept read | behaviour | People. A milestone write of the pass or a press drops what the sync kept of the project, so `tickets` and `releases` on Obeya show it on the next sync, no longer up to 180 s later |
| The words of a failed read or write | log line, page, Obeya's wire | People and operators. In our words (`the milestones' read: GitHub could not be reached`, the budget's `until`), never GitHub's text, on the Milestones view's 502 and in the log. On Obeya, a move that GitHub did not take is `#N could not be moved: <our words>`, a filed ticket not put in its release still `#N was filed, but could not be put in <title>.`, and a release press GitHub failed still `The tracker did not take the press.` |
| A factory with no milestones' sites, on a write | Obeya's wire | Obeya. `POST /obeya/f/<f>/releases/prepare` and `releases/release` answer `503` `This factory plans no releases.` when this factory has no `milestones::Sites`, where 1.x answered it only when the workshop had no GitHub client at all. `POST /obeya/f/<f>/releases/move` and `releases/apply` answer `503` `This factory plans no releases.` when the factory has no `milestones::Sites`, after the sign-in check (a signed-out person still gets `401` `sign in first`); 1.x wrote through the person's own client and had no such refusal. `POST /obeya/f/<f>/file` asks it after the sign-in check and before anything is filed, so with no sites it answers that `503` and files nothing, where 1.x filed the ticket; that `503` comes before the `404` of a factory the sign-in does not know. With sites but no ticket pages' site, a person's write fails as `502` (`The tracker did not take the press.`, `#N could not be moved: no site takes a person's press here`, `#N was filed, but could not be put in <title>.`). None of these is reached in production: each route needs a releases view, which a pass reads, which needs the sites, and every watched factory has a ticket pages' site |
| A pass that fails | page, Obeya's wire | People and Obeya. A spent budget or an outage leaves the last view the pass read standing: the Milestones view, the Releases view and Obeya's `releases` keep it, and the failure is said once in the log, where 1.x put the error in the view's place. With no view read yet, the error is shown, as before |

No public name of the surface changes. `ports::Forge`, `milestones::As`,
`milestones::Pull`, `milestones::PullRef` (now `BumpRef`, its keys on
Obeya's wire the same), `MEMBERS_QUERY`, `obeya::sign_in_refused`,
`Gh::with_queues` and the `Forge` methods of `Gh` go; their names are in
`retired.names`. No `factory-api` item changes. Of the items the end-to-end
tests import, `workshop_sync::github::Gh` loses `with_queues` and its
`Forge` methods; `Gh::new` and `Gh::with_api`, which they call, stay.

### The wizard's and Obeya's writes and the debug report go through tehas's ports

The ticket wizard's routes (`/wizard/who`, `file`, `withdraw`, `change`)
and the Obeya routes that use them (`/obeya/who`, a ticket's `withdraw`,
`change` and `text`, `/obeya/f/<f>/file`), and Obeya's debug output and
its report, read and write GitHub through tehas's ports (I4 slice 20b), as
the person (`Actor::Person`), their user token lent by the workshop
(`web/lender.rs`), through the factory's ticket pages' site, under the caller
`workshop.wizard`: who a person is to a repository is `CodeHost::facts`
and `Identity::me` as them and `Identity::standing` as the App; a ticket
is the board's `work_item` as them, `Tickets::what_is` when it is none; a
filing is `TicketWrites::file`, a lost press is found with
`Tickets::filed_by` (built in the adapter in this slice), a withdrawal is
one `TicketWrites::apply` of its note and its close, and a change or an
added point is `TicketWrites::edit` since the revision read. A filing's
parts are `TicketWrites::add_part` and its problem mark `TicketWrites::mark`
of the project's `bug`, which since 2.2 is not the person's write but the
App's, under `workshop.sync` (tehas-app/tehas-industry#3115). Who may
answer the millwright is read with
`Identity::account_by_login` and `standing`, as the App. The debug output's
history is the board's `work_item` as the person under `workshop.report`,
and its report is filed in `tehas-app/tehas-annex-obeya` through a site of that
repository of its own, as the person, never as the App. workshop-sync's
`Gh` went whole. What going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A change or an added point made while the ticket changed | behaviour, wizard's wire, Obeya's wire | People, the wizard and Obeya. A change (`/wizard/change`, a ticket's `change` on Obeya and the ticket page) and an added point (`/obeya/f/<f>/ticket/<n>/text`) write only if the issue's title and text are still as the press read them (`edit` since that revision). One edited on GitHub between the read and the write is refused with `409` (`the issue changed meanwhile, so it was not asked to change the issue. Look again.`) and nothing is written over it. 1.x wrote with no condition, and lost such an edit. The workshop's own two points pressed at once still wait on each other, as before |
| A filed problem's mark | behaviour | People. A ticket filed on Obeya as a problem carries the project's own `bug` mark (`Mark::Project`), the label 1.x put on; the queue's urgency reads that mark, so it counts as urgent as before. It is never the `Bug` type. A mark already on it is done with nothing sent. Since 2.2 the App puts it on, since the adapter host lets no person set a mark, and only for a person whose standing is triage or above, read and kept as for a withdrawal; 2.1 put it on as the person, and GitHub held them to the same. For anyone else, or where the standing cannot be read, nothing is marked. The standing is kept for five minutes, so a right given or taken counts after that at the latest. The release is set as the person, in 2.2 as before, and GitHub sets it only for triage or above: somebody below triage gets neither the mark nor the release from this press, and it is answered `502` with `#N was filed, but could not be marked as a problem, and could not be put in <title>.` Where the mark alone did not go on, the ticket is put in its release all the same, where 2.1 left it out, and the press is answered `502` with `#N was filed, but could not be marked as a problem.` Whatever of a filing fails once a ticket of it is made, the next sync is woken and shows the ticket (tehas-app/tehas-industry#3115) |
| Who may triage | behaviour | People. Withdraw and "Change it" on a ticket another person filed are the person's when GitHub's standing for them on the repository is triage or above (`Standing::Triage`), read as the App. 1.x read the person's own `permissions` on the repository; the levels are the same, but a custom role is now never above reading, so it no longer triages, and a standing that cannot be read is no triage (fail closed). Filing, withdrawing and changing one's own ticket need no standing, as before |
| A lost press found again | behaviour | People. A filing whose answer was lost is looked for among the issues the person filed since the press less a minute (`Tickets::filed_by`, as many as 100), on its title and the wizard's first line. Since 2.2.1 a ticket recorded for a draft on the factory is left out. Of two others alike, the newest by number is taken, where 1.x took the first of GitHub's newest-first list: two filed in one second share a time, never a number. Since 2.3 a press with no time is looked for among the issues the person filed in the last seven days, and where the person filed more than 100 since, the press is refused with `502` and files nothing: it says to look for the ticket, and to file it from a new draft if it is not there. A filing GitHub may have made (no answer in time, a server's failure after the request went out, or, since 2.2.1, an answer that did not read) stays pending and the next press looks first, as before; one GitHub refused made nothing and is forgotten, so the next press files anew |
| A withdrawal | behaviour | People. Its note and its close are one press, as the ticket page's are; a close that fails after the note was posted is said with the close's words, and the next press finds the note and only closes, as before |
| A ticket the wizard reads | behaviour | People. Read as the board reads a ticket page's, as the person: its newest 100 comments and its newest 100 marks put on, where 1.x read its whole timeline to 1000 events and failed past it. A pull request closing it counts in any state, and more open ones than the read takes count too (they name a pull request); one that names it counts, as before. Its hold is read as the queue reads it, the newest `tehas:ready` by time, so a hold and a `tehas:ready` in one second are ordered by their times alone |
| Who may answer the millwright | behaviour | Obeya. A person may answer when GitHub's standing for them is write or above, as 1.x's collaborator permission said `write` or `admin`, read as the App through the factory's site: three requests where 1.x made one, kept five minutes as before |
| A sign-in GitHub no longer takes | behaviour | People. As in 1.x, the wizard's routes and Obeya's answer `401` and the person's sessions end everywhere, save those of a sign-in opened after GitHub was asked; now that is read from the outcome (`Outcome::SignedOut`), never from GitHub's status |
| The words of a failed call | wizard's wire, Obeya's wire | The wizard and Obeya. A failure GitHub answers with its own server error, an outage or a spent budget is `502` in our words (`GitHub was asked to open the issue: GitHub could not be reached`), where 1.x said GitHub's status (`GitHub answered 503 when asked to ...`). The refusals keep their statuses and texts: `403` `GitHub does not let you ...`, `404` `GitHub cannot find what you asked to ...`, `422` `GitHub would not ...`. A part of a filing or its problem mark GitHub did not take is `502` with the same text as 1.x (`#N was filed, but could not be made a part of #P.`, `#N was filed, but could not be marked as a problem.`); a part already of the same parent is done, one of another parent is refused, never moved |
| A factory with no site for its tickets | wizard's wire | The wizard. Its routes answer `503` `the workshop does not reach GitHub for this factory` for a factory the workshop has no ticket pages' site of; every watched factory has one, so it is not reached in production |
| The debug output's history | Obeya's wire | Obeya. `GET /obeya/f/<f>/ticket/<n>/debug` reads the ticket as the person through the board: the newest 1000 comments and the newest 1000 marks put on and 1000 taken off, where 1.x read GitHub's timeline to 2000 events. Past them the oldest are left out and `capped` is true, where 1.x left out the newest. A `label` event's `label` is the site's name of the mark. A `comment`'s `body` is its text with our markers after it as the site writes them, where 1.x gave the body as GitHub held it; its `id` is GitHub's number, as before. A comment too large to read whole reads every comment cut, with `capped` |
| The debug report | Obeya's wire | Obeya. `GET .../report` asks the repository's facts and `POST .../report` files the issue through a site of `tehas-app/tehas-annex-obeya` as the person, never as the App, as before; a failure is `502` with the texts of 1.x, said in our words in the log. Since 2.2.2 a report the code host may have filed (no answer once the request may have gone out, an answer that did not read, a server's failure (5xx), or a rate limit that names no time) is still `502`, and says `The issue may have been filed, but no clear answer came back. Look for it in tehas-app/tehas-annex-obeya before you file it again.` where it said `The issue could not be filed. Try again in a minute.` The workshop does not look for it: that read is the App's, never a person's, and the App has no part in a report |
| A write through the wizard and the sync's kept read | behaviour | People. A filing, a withdrawal, a change, an added point, a part and a problem mark drop what the sync kept of the project, so `tickets` and `releases` on Obeya show them on the next sync, no longer up to 180 s later |

No public name of the surface changes. workshop-sync's `Gh` (`new`,
`with_api`, `as_agent`, `token_for`, `can_write`, `as_person`) goes; its
names are in `retired.names`. github-client adds the callers
`WORKSHOP_WIZARD` and `WORKSHOP_REPORT` and builds `Tickets::filed_by`. No
`factory-api` item changes. Of the items the end-to-end tests import,
`workshop_sync::github::Gh` goes whole, and `workshop::web::App::sign_in_with`
takes the sign-in alone (`sign_in_with(auth)`), with no `Gh`.

### The millwright's skill verbs go through tehas's ports

`industry-millwright`'s `overlap`, `stuck`, `titles`, `stale` and
`approvals`, and `scripts/factory`'s sweep, `park-evidence` and `chain`,
read and write through tehas's ports (I4 slice 16) as the operator's `gh`
login (`Actor::Operator`, on github-client's `GhLogin`, which asks
`gh auth token` once and builds slice 12's operator site), on
`MW_GITHUB_API`'s root in tests. `overlap` reads the issue's blueprint,
`Board::open_work` of the open issues carrying `tehas:running` or
`tehas:ready` and `Board::open_changes` with each one's files; `stuck`
and `titles` read `Board::open_changes` with the issues each closes,
`stuck` reads a stuck one's issue (`Board::work_item`) and its head's
`CodeHost::checks`, and `titles` writes `mark_change`, `unmark_change`
and `edit_change` of the title alone; `stale` reads `Board::open_work` of
the open issues carrying `needs-human-attention` or `tehas:question`
and `Board::open_changes` of the factory's pull requests with their
newest 50 events (`CodeHost::activity`, built in this slice);
`approvals` reads `Blueprints::several` and `Tickets::several`. What
going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| Whose pull requests are the factory's | behaviour | Operators. `stuck`, `titles` and `stale` read `MW_FACTORY_LOGIN` as an account (`Identity::account_by_login`) once a verb: a `<slug>[bot]` login must name a bot account with an id, any other a person's. The rule for every bot millwright resolves, the batch run's factory with an App of its own too: a bot is asked by its full login with the `[bot]` suffix, never by the bare slug folded from it, since the slug may be an organisation's (`tehas-app` the organisation, `tehas-app[bot]` the App), and is then compared by its numeric id. A pull request is the factory's when its author is that account, by id and kind, never by the login's text; the factory's pull requests are asked by that author, so others' open pull requests never push the read past its bound. A login that names no such account stops the verb with exit 2 (`the factory's login <login>: not found`) |
| The millwright's own touches | behaviour | Operators. `stale --ignore <login>` reads each login as an account once a verb, as given, and passes over the touches of that account, by id and kind; a login GitHub has no account of passes over nothing, so every touch counts, and stderr says so (`--ignore <login>: no account has that login; its touches count`). A pull request closed between the list and its events' read is left out, not the run |
| What touches an issue | behaviour | Operators. An issue's touches are its last 50 comments and its last 50 events, of every kind the ports read (a mark on or off, an assignment, a reopen, a title, a target, a blocker), and the last edit of its text; a cross reference from elsewhere no longer counts on an issue, since the ports have no word for it. The touches are cut when either list held more. A pull request's touches are its newest 50 timeline items of every kind (`CodeHost::activity`, Decided 124 as tehas-84 ruled): a subscription, a review asked for or a base branch changed counts now too, where 1.x read 13 kinds; a pending review and a mark event whose label is gone are left out. An item GitHub gives no time for (a review thread) takes the next item's time, else the previous one's, and a read with no dated item fails |
| Two jobs of one name | behaviour | `stuck`'s readers, and People and Obeya through the version bump's gate (`Whether a bump can be merged`). Every check run is read (`filter=all`) and the newest of each App, workflow, event and name is kept where GitHub's workflow runs place the suite, else of each App, check suite and name, the ports' law (Decided 129 as amended by tehas#3251): a failed `test` of one workflow beside a passing `test` of another is `failing`, whatever GitHub's own latest fold would take, and a newer run of the same workflow and event, a re-run's later attempt among them, supersedes the older. A run waits when its status is not completed or in progress, and a run that waits and names no start is not started. Where any run of one App, workflow, event and name that does not wait names no start, those runs are ordered by id alone, since ids rise with creation, so a newer failure with no start is never read as older. Where one App has two runs of one name, the commit's workflow runs and each earlier attempt of a re-run are read too, at most 20 requests: a refusal of them is `Forbidden`, an answer that cannot place the suites or more than 20 requests `Unread`, and so `checks=unreadable` where v2.0.0-beta.5 answered. The workshop's version bump reads the same fold (workshop-sync's milestones, through `reach.rs`): its Release gate and `release.can` refuse with `Whether the version bump can be merged is not known yet.` there, and a bump whose failed job passed in a newer run of the same workflow and event now passes where nothing else failed. Two limits of the amended law as this adapter reads it, which the port does not name: a check run's writer sets its start, so a run that says it started in the far future stays the newest of its workflow and event wherever every run of it that does not wait names a start; and the key has no branch, so a later pass of the same workflow and event on the same commit, from another branch or pull request, supersedes a failure; on a public repository a fork's pull request of the same commit can do that from outside |
| An unknown end of a check | output | `stuck`'s readers. A check that ended in a word industry does not fold (GitHub's `action_required` or `stale`, and any word GitHub adds) is `checks=unreadable`, where 1.x read it as `failing`; a failed check beside it is still `failing`. A cancelled check is `failing`, as before |
| `titles`' writes | behaviour | Operators. A mark goes on or off and a title is written through the ports as the operator; the adapter takes the operator's writes of a change's title and marks alone (a body or a marker from the operator is `Forbidden` before any request), its standing on GitHub deciding. A failed write's line names the outcome in industry's words (`failed #<pr> <outcome>`), never GitHub's message |
| `approvals`' record | behaviour | Operators. An issue counts as approved by the `tehas:ready` or `tehas:refine` mark (since 2.4 by `tehas:ready` alone: "Refine is removed"), and its edit time is the body's last edit as the ports read it, to the second in UTC, as GitHub wrote it, so a record 1.x wrote reads the same |
| `overlap`'s lists | behaviour | Operators. The running and readied issues are one list of at most 200 (100 each before), and each open pull request's files are read whole up to 3000, GitHub's own most; one past it fails the read (1.x read a hundred pages). An issue of the line that does not read fails the read |
| The sweep's stops | behaviour | `scripts/industry` and the millwright's agent. `status --sweep`'s `stopped` lines are `Board::open_work` of the open issues carrying `needs-human-attention`, read whole up to 200, where 1.x took the first 50 of a search; past 200, or with one stopped issue that does not read, or more than 20 open pull requests closing one, the sweep fails (exit 1, `<factory>: the stops not read: <why>`). An issue is in review only when an open pull request of the same repository closes it. A stop's time is the newest of the 20 newest times the mark went on, else the issue's last update, in UTC to the second |
| The sweep's `queued` | behaviour | `scripts/industry`. The ready issues are read whole up to 1000, where 1.x counted the first 200; past 1000 the sweep fails rather than count short |
| `park-evidence`'s GitHub part | output | The millwright's agent. The label changes and the park comment come from one read of the issue (every comment and every mark event, whole up to 1000). A change counts as a person's when its account is a person's, by kind; the factory's account, bots and deleted accounts are left out, and the login is printed folded. The park comment is its text without tehas's markers. A read that fails says `<factory>: #<n> not read: <why>` once, prints nothing under those two headings, still prints the host's sections, and exits 2, where 1.x printed `none` and exited with the last host command's code |
| `chain`'s reads | behaviour | The millwright's agent. The epic, its parts and their blockers are read through the ports: an epic that is not there says `the adapter was not read (epic): #<n>: <outcome>`; its sub-issues are read whole (1.x took 50); a sub-issue of another repository is named as the site names it, `done` or `elsewhere`, with no title; a part of another repository is read on that repository's own operator site, and one the token cannot see still says `the code host shows no such repository to this token`; up to 20 open closing pull requests a part are read (1.x read 5) and more fails the chain; a part's blocked-by list too long to read whole fails the chain (exit 2), where 1.x printed it as held. Reading part by part costs more requests than 1.x's one question |
| The words of a failure | log line | Operators. `<repo>: <verb>: the adapter was not read: <what>: <outcome>` in industry's words, never GitHub's text; what the verb's handles met is said once at its end, `<repo>: the board: <outcome> (<n> calls)` |
### The host's releases, tags and tarballs are read through tehas's ports

`industry upgrade`, `industry bootstrap`, the front's download, `industry
factory create` and Obeya's create read a release, a tag and a skills
repository's tarball through github-client's code host port (I4 slice
22b), one site per repository (`ports::command_site`), on a runtime of
their own (`ports::on_own_runtime`). Each read is by the reader's rule:
with no credential when a stranger sees the repository (`CodeHost::facts`
as `Actor::Anonymous`), else as the App with a token that reads code over
that one repository alone (`Actor::Ours(Scope::Files)`). A laptop reads
as the operator (`Actor::Operator`, its `gh` sign-in) or as a stranger.
The App's tokens come from the identity port
(`Identity::token`, `token_over`); the runner wrapper that carried them
(`provision::github::mint`) is retired at #2817, in `retired.names`, and the App's setup (the manifest's
code traded for the App, its installations, its login, its installation
on an owner, an owner's kind) is github-client's App setup
(`github_client::app`), not a port. The operator may write a change's
title and marks on the code host (slice 16's), their standing on GitHub
deciding as a person's does; every other code host write stays refused to
them, a new change, a merge, a tag and a release above all (the fleet's
pull request, which 22b opened as the operator, went at slice 23's
preparation). What going through the
ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A skills repository that is public | behaviour | Operators. `industry upgrade` reads a public `[[skills]]` repository with no credential, where it minted the App's read token for every one; a private one is read with the App's token over that one repository. In 2.2 that token comes over the repository's row of the host, and the tag of a public one is asked with `git` and no account |
| A tehas release `industry factory create` downloads | behaviour | Operators. A public release repository is read with no credential, where the token of the operator's `gh` sign-in on the host went with it when there was one. A private one is read with the App's token over that one repository, as before |
| Industry's own release `industry upgrade`, `industry bootstrap` and `deploy/install` download | behaviour | Operators. Read with no credential from object storage, public read and listing off: `<root>/<tag>/<file>`, and `<root>/latest` naming the newest stable tag, the root `provision::layout::release::ROOT` (tehas-industry#1824). Each tarball's signature is checked as before. `industry github check` no longer asks for the App on tehas-industry. `deploy/install` takes no `--app-id`, `--app-key-file` or `--token-file` (64), and refuses a `latest` that names a pre-release. The release workflow never moves `latest` to a tag older than the one it names |
| A token of the App with no scope | behaviour | Operators. `industry github check`'s test token reads code alone, over the one repository it was made for, where it had every permission of the installation over every repository. A token of permissions industry does not mint (other than code read, or an agent's) is refused before any request |
| The words of a failed read or token | log line | Operators. A refused or failed release, tag, tarball or token read says the ports' outcome in our words after what was read (`the release v1.2.0 of tehas-app/tehas-industry: not found, or not visible to this actor`), where it said GitHub's status (`GitHub answered 404 to ...`) |
| A tag of a skills repository | behaviour | Operators. Industry followed an annotated tag itself, three deep. Where the repository is private, the code host's own read follows it to its commit: two annotated tags deep, a deeper chain refused as an answer that does not read, and a tag of anything but a commit still refused. Where the repository is public, `git` follows it, with no account and to any depth, and nothing checks that what it ends at is a commit |
| A release file past 1 GiB, or a pass past fifteen minutes | behaviour | Operators. Unchanged in size. In time, a release's files and the reads before them (whether the repository is public, the token, the release) share one pass of fifteen minutes, where each file had fifteen minutes of its own. A release file is now held in memory whole before it is written, so 1 GiB is also what one may cost there. It is written beside its name with `.part` added and renamed once whole, as before, and a disk that will not take it says the file and the disk's own error |

No public name of the surface changes. `provision::github::release_token`,
`get_as_app`, `post_anonymous`, `repo_get` and the upgrade's `github_token`
go; they are in `retired.names`. No `factory-api` item changes, so the
end-to-end tests are not affected.

### The fleet's GitHub goes through tehas's ports

`industry workshop create` read the App's key with github-client's App
setup and minted the settings clone's token through the identity port, as
22b's `provision::github::mint_read` (I4 slice 22c) did before #2817
retired it. Since #2923 it reads no key for it: the machine's adapter host,
on the row of the settings repository, gives a token that reads the files of
that repository alone. The fleet crate's
library had a release check and a pull request on the ports too, which no
command called; they went before 2.0 (slice 23's preparation), and a
rollout's pull request is a 2.1 feature on the ports.

No public name of the surface changes. `provision::github::app`,
`blocking` and `get_anonymous` and `fleet::github::blocking` go; they are
in `retired.names`. testing's shared fake GitHub of the host's commands
(`fake_github_app`) goes: the tests read from tehas's fake site over a
`World`, and the App's login was then asked through `Runner::app_login`,
a method #2817 retired with the other reads of App facts. No
`factory-api` item changes, so the end-to-end tests are not affected.
### The millwright reaches a factory through factory-api's handle

`scripts/factory`'s tehas adapter runs the factory's own commands (`status`,
`status --json`, `history`, `history <issue>`, `disk`, the sweep's status
and history, `park-evidence`'s runs, `titles`' features and `eras`'
history) through factory-api's `Factory` handle over the millwright's own
ssh `Backend` (I6, the millwright part), as industry does over its own. The
command line on the host is the same: `ssh` to `MW_SSH_USER` at
`MW_SSH_HOST`, `source ~/tehas/env.sh; tehas/bin/tehas <args>`, the same
arguments, each now single-quoted for the far side's shell
(`factory_api::factory::quote`), so a word reaches tehas whole. The GAP reads of the factory's files (`decisions`, `follow`,
the sweep's held issues, `park-evidence`'s failing checks, `eras`'
images) are shell lines over the same login, as before, a written
departure to 2.1 (#2027). `clean` is the factory API's `tehasbot clean`
(see "Adopt and the millwright's clean ask the factory API"). Settings
are read as before, so every adapter file loads unchanged. What a reader
can see:

| Changed | Kind | Readers |
| --- | --- | --- |
| An issue number past `ISSUE_MAX` | behaviour | Operators and the millwright's agent. `history <n>` and `park-evidence <n>` with a number past 999999999 exit 64, `millwright: not an issue number tehas takes: <n>`, and nothing reaches the host; 1.x sent the number on to tehas. `park-evidence` refuses it before its first section |
| `status` and `status --json` | behaviour | Operators and the millwright's agent. The factory's answer is read whole, within the adapter's bound for a read (300 s), and then printed, where 1.x streamed it with no bound. An answer is tehas's exit 0 or 3 (fail or stale): `status --json` prints the object and exits with tehas's code, `status` prints the text and exits 0, or 1 for the 3, as before. A command that gave no answer (tehas failed, ssh did not reach the host, the bound ran out) prints nothing on stdout, says why on stderr and exits 1, where 1.x printed what had come, a cut object among it, and `status --json` exited with ssh's or tehas's code (255 for a host ssh did not reach). The command no longer reads the caller's standard input |
| `eras` with a history that does not read | output | The millwright's agent. One line on stderr, `millwright: eras: <why>`, before exit 1, where 1.x exited 1 with nothing more said |

Three public names are added to `api/surface-2.0.txt`, none changed or
removed: `factory_api::factory::Factory::status_text` and
`Factory::history`, over builders factory-api had already, and
`factory_api::factory::quote`, the one shell quoter, moved from
`provision::create::quote`, which the list did not hold. Millwright's
`tehas_on_host` and `history_issue_line` go, internal. The end-to-end
tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, all
unchanged, so they are not affected.

### The sign-in and the workshop's tokens go through tehas's ports

A person signs in to the workshop through tehas's identity port (I4 slice
20a): `Identity::sign_in_link` makes GitHub's authorize link and
`Identity::signed_in` trades the code for their user token and account,
on a site of the workshop's program for each web origin that starts a
sign-in (the landing site's and the chat's), each with its own callback.
The person's token is held under their key for the ticket pages' presses
from the sign-in on. The tokens the workshop keeps are the port's: pi's
`token_over(Scope::Agent)` over the factories' repositories of the first
one's owner, the settings pull's `token(Scope::Files)` and the ticket
wizard's `token(Scope::Read)`. The App's login is read by
github-client's App setup (`GET /app`), as the host's commands read it.
What going through the ports changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| The ticket wizard's read token | behaviour | The wizard. Its reach widens to pull requests on the same repository (`Scope::Read`: contents, issues, pull requests and metadata, read), where 1.x's left pull requests out: tehas's ports have no narrower scope, and narrowing it is for 2.1. It still covers the factory's one repository and writes nothing |
| A sign-in with no factory of `[workshop]` | behaviour | Operators. The sign-in sites are built on the first watched factory's repository, since the port's site is a project's. A workshop with no factory still serves, and answers a sign-in with 503 (`no one signs in on <origin>`), where 1.x signed people in. The settings refuse an empty `[workshop] factories`, so a workshop that starts has one. The remedy is to add a factory to `[workshop] factories` |
| A sign-in GitHub refuses | log line, page | People. The sign-in's error says `GitHub refused the sign-in`, without GitHub's error code. One GitHub could not finish says why in plain words (`GitHub's sign-in did not finish: GitHub could not be reached; try again in a minute`) |
| The login of a person signed in | behaviour | People and the pages. It is the port's: lower case, as every account is read, for what a page shows and for matching a login a person types. Who is the factory's own account is decided by GitHub's numeric id and type, never by a login. Whom tehas takes work from is matched to `TEHAS_ALLOWED_LABELERS` without case, on the chat and on the ticket pages' presses alike (1.x matched the presses exactly), so a labeller written in GitHub's spelling still presses. A person's ticket chat kept before 2.0 under GitHub's spelling is found by the folded login, shown once, and is still no one else's. A hold a press wrote names the folded login, and is read as its author's whatever GitHub's spelling, with what it waited on |

No public name of the surface changes. `workshop_auth::SignIn` and its
`Exchange`, `GitHubSignIn`, `Gh::login`, `Gh::read_token`,
`Gh::user_token`, `Gh::user_login`, `wizard_permissions`,
`Client::narrowed_token` and the keepers' `pi_scope`, `pull_scope` and
`patrol_scope` go; they are in `retired.names` (`Gh::login`,
`Gh::read_token` and `Exchange` by their words elsewhere excepted).
`Auth::new` takes the sites alone, `Auth::start` the caller's link and
`Auth::finish` hands back the checked code. No `factory-api` item
changes, so the end-to-end tests are not affected.

### github-client's surface is the ports, the App's setup and the stranger's reader

github-client keeps public only what a crate outside it uses (I4 slice
23): tehas's ports (`ports`), the App's key, token words and setup
(`app`), how a spent rate limit is said (`limit`), the stranger's reader
the ticket wizard keeps until 2.1 (`anonymous`),
the API root (`API`), `split_repo` and `agent_scope`, and, for tests, the
fake GitHub behind the `fake` feature. What changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| `github_client::legacy` | Rust API | The crates' code and tests, and the end-to-end tests. It is `github_client::ports::text`, the adapter's reading and writing of its own wire text, whose items 2.1 names through `github_client::ports` with the module private (#1985): `mark_of`, `label_of`, `read`, `blocked` and `write` keep their names and behaviour, `markers` is `markers_of`, and `marks` and `is_open` went (`mark_of` over each label is `marks`). A 1.x hold, label or marker reads as before |
| `testing::fake_github` | Rust API | The crates' tests, and the end-to-end tests. It is `github_client::fake`, the adapter's own, with the same names and behaviour, built for a crate whose dev-dependency on github-client turns on its `fake` feature |
| The App's 1.x client | Rust API | The crates' code. `github_client::Client` went with nothing calling it, and with it the modules `cache`, `download`, `releases` and `repo`, all of `meter` but GitHub's rate limit headers, which are now the crate's own (`meter` is a crate-private module), `usage`, `refusal`, `WriteFailure`, `parse`, `REST_PAGES_MAX`, `app::token_request` and the hyper types the root re-exported. `Http`, `Answer`, `Failure`, `exchange_blocking`, `blocking`, `encoded`, `limit::said`, `limit::Said`, `limit::SPENT`, `ports::operator_site` and `ports::GH_BOUND` are the crate's own |

No public name of the surface changes. The deleted names are in
`retired.names`; the moved ones that keep their names are not. No
`factory-api` item changes. Of the items the end-to-end tests import,
`github_client::legacy::{read, mark_of}` are `github_client::ports::text::{read,
mark_of}`, `github_client::ports::{read, mark_of}` from 2.1, and `testing::fake_github` is `github_client::fake`, which
needs the `fake` feature of their github-client dependency.

### An outage the workshop's loops meet again is said once

The workshop's loops that read GitHub over and over (the queue's sync,
the issue fields, the milestones, the closed issues' read) say an outage
once while it stands (I4 slice 23b), as they said a spent budget: a code
host that times out says `queue paused: the open tickets' read: GitHub
could not be reached` once, not on every sync, and `queue: it works
again` when a sync works. An outage whose words change is said again. A
failure an operator must act on (GitHub no longer takes the adapter's app's token,
does not allow it, has no such project) is said on every pass, as in 1.x.
The closed issues' history read asks the gate, not GitHub, and is logged
on every failed pass as before.

"One report" is one line from each place that sees it: the adapter says
the outage once on its own (github-client/src/ports/notices.rs, `<site>
is out: ...` and `<site> works again`), and each workshop loop says its
line once per factory. What changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A repeated outage of a loop | log line | Operators. 1.x and 2.0's alphas logged an outage or a timeout on every pass; now a loop logs it when it starts, again when its words change, and `<what>: it works again` when a pass works. Every other failure is logged on every pass, as before. The tab's paused line and the board's state are as before |

No public name of the surface changes. github-client's `limit` gains
`WORKS_AGAIN` and `UNREACHABLE`. No `factory-api` item changes, and none
of the items the end-to-end tests import.

### tehas 2.0 is the lowest release industry manages

At the trio's signed pull (tehas v2.0.0-alpha.1, I9 step 5 and I12 item
17), `factory_api::LOWEST` rises to v2.0.0-alpha.1 and the features every
tehas 2.0 lists are needed. A factory that lacks one is not managed: the
loop says "not managed: the factory lacks \"<word>\"", the batch
millwright skips it, and the workshop's sync refuses it whole. `analytics`
alone stays optional: tehas 2.0 takes out its cost and its views
(tehas TF-B50), so industry does not hold a factory to it. The end-to-end
tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState` of
`factory-api`, and call `Api::check_manageable` on a factory made from
the tehas their manifest names, so they need that pin at v2.0.0-alpha.1
or later.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory_api::LOWEST` is v2.0.0-alpha.1, not v1.0.0. v2.0.0 would refuse every v2.0.0 prerelease, since a prerelease orders before its release (`provision::lifecycle`). The prereleases order by stage, alpha before beta before rc, then by number, so v2.0.0-alpha.1 takes every one from alpha.1 on | `factory-api` const (its value) | `industry settings check`, `factory create` and `factory upgrade` (78 below it), the batch millwright (skips), the refusal sentences that name it. The end-to-end tests do not use it |
| `factory_api::NEEDED` holds 16 words: `history`, `mcp-dashboard-keys`, `state-move`, `clean`, `disk`, `cycle-writes`, `settings-rules`, `status-previews`, `answer` and `question` join it, and `OPTIONAL` holds `analytics` alone, so its length is 1 | `factory-api` const (its value and array length); `feature-word` | The loop and every caller of `Api::check_manageable`; the batch millwright; the workshop's sync; the end-to-end tests, which call `check_manageable` (api.rs, allowance.rs, update.rs) and so need their tehas pin at v2.0.0-alpha.1 or later |
| `factory_api::settings_rules::NO_SUCH_VERB` (64) is gone: every tehas from `LOWEST` has the console's settings rules, so a console that answers 64 fails `factory create` and `factory upgrade` as any other failure does, "ask tehas for its settings rules: exit 64" | `factory-api` const | provision's settings check. Not the end-to-end tests |
| The answer press's 409 "The factory's features do not list `answer` and `question`", with its sentence "This factory has no `tehas answer` and `tehas question`; industry 2.0 needs tehas 2.0, whose factories do.", is gone. A factory without them is not synced, so its press is a 503 that names the word it lacks: "This factory's tehas lacks \"<word>\", so industry does not manage it." The ticket's view greys its answers out with the same sentence in `question.why` and `stop.why`, and a proposed answer's `why` | status and refusal of `POST /obeya/f/<f>/ticket/<n>/act` and `POST /api/<f>/ticket/<n>/act`; the view's `why` | Obeya, which showed a 409's sentence to the person and shows its own words for a factory that is down on a 503 (crates/obeya/src/web/chat.rs); it matches no sentence, and shows a view's `why` as given. No factory industry 2.0 manages lacks the words, so the press it sends meets neither |
| The workshop's sync refuses a factory that lacks any word of `NEEDED`, naming the first: "the factory lacks \"<word>\": industry needs tehas <LOWEST> or later". It said so of `start-order` alone | log line and the tab's paused line | Operators |
| `millwright-gate`'s exit 69, for a factory whose features lack `disk` on `factory disk`, is gone: the gate reads the disk only of a factory that lists every word of `NEEDED`, and one that does not fails: the line "tehas api: the factory lacks \"<word>\"" goes to the gate's journal, and the SSH caller sees exit 1 | exit status | The millwright adapter's `disk` verb, which passes the gate's status on. Its own 69, for a verb with no `MW_GATE` or no tool on the server, stays |

Removed names, in `retired.names`: `NO_SUCH_VERB`, `NO_VERB`,
`AnswerRefused::NoVerb` and `DiskUnread`.

### Removed settings are ignored

The owner's rule (2026-11-25): through 2.x, a setting that industry 1.0
accepted and 2.0 removes is ignored, not refused. "Ignored means kept." It
reverses #1723, which refused each such key with 78 once `industry
upgrade`'s rewrite had taken it out. A 1.0.x program's upgrade runs no
rewrite: it runs the new release's `industry settings check`, which judged a
rewritten copy, and then the new release loaded the tree as it was, so a
removed key passed the check and was refused after the swap. Now each loads
as it is, with a note that ends "take it out of the settings repository
once no host that shares it runs industry 1.0.x". The loader reads no value
of an ignored key, so a value 1.0 refused loads too. The keys 1.0 already
refused (the per-role apps' keys, `[chat]` and `[foreman]`), a typo of an
ignored key and an ignored key in a table that never had it are still
refused with 78 as unknown keys. The ignored keys are not on the surface,
as 1.0's ignored keys were not.

Two things follow from how they load. serde's message for an unknown key
lists the keys its table expects, and the ignored keys are among them, so
the message for a typo may name an ignored key. And nothing in an ignored
key is checked, not even its shape: `app = 5` loads with the `[[app]]`
note, as `[[app]]` and `app = []` do.

`industry upgrade` no longer edits `industry.toml` or `factory.toml` for
them. Its one change there is the move of `INDUSTRY_GITHUB_APP_ID` into
`[adapter] app_id`. In a factory's `instance.env` it keeps every line tehas
2.0 loads with a warning (energy use, a cycle's attachments, the review
loop, the wiki, the prototype lab, outsource, the millwright's grant, the
host panel and the spec mark), since tehas 1.x still reads them, and drops
only `TEHAS_FIXER_*`, which tehas 2.0 refuses. A rollback to 1.0.x finds
every key in place.

Two behaviours change where a key held one off, and the load reads no value
to say where: a factory that held `[workshop] retract_links = false` has the
App's unnamed "blocked by" links retracted from 2.0 on, and a
`[workshop] terminal_chat = true` signs no terminal in.

| Changed | Kind | Readers |
| --- | --- | --- |
| `[mcp]` (`listen`, `key_env`, `factories`) in `industry.toml` | `setting` (building) | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[mcp] is ignored, since 2.0 has no MCP server of industry's own`; the note adds that a secret its `key_env` named, other than `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, is unset by hand, with `industry secrets unset <name>` |
| `[[app]]` (`name`, `repo`, `factory`, `schema_floor`) and `app = []` in `industry.toml` | `setting` (building) | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it, a malformed one too; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[[app]] is ignored, since industry deploys no apps`, once however many apps it holds |
| `[engineer]` (`score_model`, `check_model`, `pool`, `factories`) with `[engineer.limits]` (`tokens_per_day`) in `industry.toml` | `section` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[engineer] is ignored, since 2.0 scores no cycles`, once for the table and its limits ("The industrial engineer and cycle scoring are gone") |
| `[disk] pause_above` in `industry.toml` | `setting` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[disk] pause_above is ignored, since 2.0 has no pause step and on a low disk the factory's own cycle stop acts` |
| `[disk] pause_undo` in `industry.toml` | `setting` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: the same, with its name |
| `[disk] pause_free_bytes` in `industry.toml` | `setting` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: the same, with its name |
| `[workshop] host_label` in `industry.toml` | `setting` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[workshop] host_label is ignored, since every factory's host site is <factory>-host.<suffix>`, whatever its value: 1.0 refused any but `"-host"` |
| `[workshop] terminal_chat` in `industry.toml` | `setting` (building) | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 read the key, false by default; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[workshop] terminal_chat is ignored, since 2.0 has no terminal chat; where it was true, no terminal signs in to a factory's site any more` |
| `[concierge]` in `industry.toml`, the whole table with `[concierge.limits]` and `[concierge.factory.<project>]`, and their settings `listen`, `url`, `address_header`, `label`, `model`, `pool`, `tokens_per_day`, `conversations_per_day`, `messages_per_conversation`, `filed_per_day`, `repo`, `dashboard` and `mcp_url` | `section` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it, a malformed one too; `industry upgrade` leaves it. Its note: `[concierge] is ignored, since 2.0 has no concierge`, once for the whole table. It took the place of `filed_per_day`'s own note when the concierge went ("The concierge is gone") |
| `[workshop] retract_links` in a factory's `factory.toml` | `setting` | Settings repository authors, `industry settings check` and `cargo xtask config-check`. 1.0 accepted it; 2.0 loads it with a note and reads nothing of it; `industry upgrade` leaves it. Its note: `[workshop] retract_links is ignored, since the workshop always retracts a "blocked by" link its app wrote that no blocked marker names; where it was false, those links are now retracted`, one for each factory that holds it |

No public name changes, and no `factory-api` item, so the end-to-end tests
are not affected. Gone with it, in `retired.names`: the rewrite's takes of
these keys (`rewrite_industry`, `rewrite_factory` and their lists) and its
drops of the instance.env lines tehas 2.0 tolerates (`ENERGY_SETTINGS`,
`PLUGIN_SETTINGS`).

### The host panel is gone

The host panel leaves tehas core in 2.0 (tehas#2898): `tehas update`
removes the `tehas-top.service` unit, and `tehas top` stays as a command.
`industry upgrade` keeps a `TEHAS_TOP` line in each factory's
`instance.env`, which tehas 2.0 loads with a warning, since tehas 1.x
still reads it. `tehas-top.service` is in `retired.names`, and
`industry factory create` starts no unit for it: a new factory is given
only the `tehas-*.timer` and `tehas-*.path` units. No
`factory-api` item changes, so the end-to-end tests are not affected.

### The night guard's patrol is gone

The night guard's patrol (`industry-patrol`) scanned the locked
dependencies of the repositories in `[patrol] targets` against published
advisories, as the millwright's idle work before an audit. The owner
decided to drop it, and 2.0 removes it. No patrol runs from industry 2.0
until tehas-plugin-guard's dependency advisories in 2.1. The owner ruled
its settings ignored, not refused ("Removed settings are ignored"). A 2.0
release carries no `industry-patrol`, and a 1.0.0 host's `industry
upgrade` installs every program its own release named, so it fails at the
install and rolls back: upgrade the host to industry v1.0.1 first, which
leaves a program the new release lacks as it is.

| Removed | Kind | Readers |
| --- | --- | --- |
| The night guard's patrol: `[patrol]` (`targets`, `toolchain`) in `industry.toml`, `[patrol]` (`product`) in a factory's `factory.toml`, the program `industry-patrol` and the verb `mw-mem audit start <owner/name> patrol` | `section` and `setting` lines; an internal program and verb | Settings repository authors: a 1.0.x `[patrol]` in either file still loads, and every command that loads the settings says it is ignored, with the note `[patrol] is ignored, since 2.0 has no patrol`; take it out once no host that shares the repository runs industry 1.0.x. Operators: no patrol runs until tehas-plugin-guard's dependency advisories in 2.1. Upgrade the host to industry v1.0.1 before 2.0: a 1.0.0 host's upgrade to a release without `industry-patrol` fails at the install and rolls back. `workshop create` no longer pushes `industry-patrol` into the workshop's container or makes its scan user, folder and sudoers rule, and it removes what 1.x left, each part only where it is there: in the container, after the workshop's restart, the binary, its sudoers rule and the one a run left beside it, `/var/lib/industry-patrol`, the patrol's token directory and the `patrol-scan` user with its home and group; on the host `/usr/local/bin/industry-patrol` and its `.prev`. Millwright agents: `mw-mem audit start <owner/name> patrol` and `mw-mem audit list <owner/name>` answer 64; a memory's 1.x patrol rows are kept, the untargeted `mw-mem audit list` leaves them out, and `mw-mem audit end <id> abandoned` clears one 1.x left running |

Not on the list, gone with it, all internal: the `patrol` crate,
`settings::Patrol`, `Settings::patrol`, `Settings::patrolled`,
`Factory::patrol_product`, the workshop's patrol token keeper
(`watch::keep_patrol_token`, `patrol_grant`, `PatrolGrant`, `PatrolSeen`,
`Want::Patrol`, `forbidden_line`, `token_seen` and `watch::Minted`, the
token's wrapper, whose other field was `forbidden`),
`Reach::patrol_gh` and `MW_PATROL_GH`, the workshop's patrol log line for a
target outside the App's grant, and `skills/millwright-audit/patrol.md`
with the millwright-audit skill's patrol step. No `factory-api` item
changes, so the end-to-end tests are not affected. The distinctive names
are in `retired.names`.

### A list in a factory's answer reads whole or not at all

factory-api read a list in a factory's answer item by item and left out
an item that did not read; a value that was not a list read as empty. A
damaged answer passed for a shorter whole one. The rule now is one, and
its exceptions are named below.

The rule: a list that decides something (a history's `runs`, the cycles,
the dispatcher's `decisions`, the sessions) fails the whole answer when
it is not a list (null among them) or when one item that decides does not
read, in the error its reader already has for an unreadable answer. A
deciding item is one a reader rests a decision on, such as a decision's
`issue` and `time` or a session's `id`: when the field is there and does
not read, the answer fails; a field the server gives no value for (a
null) is no value, like `count`'s. Where tehas has always given the list,
leaving it out is damage too, and it fails.

The exceptions, each deliberate:

- A field an older tehas leaves out reads as none, where the reader has
  the word to say so: `Sessions::sessions` left out is none, which the
  readers say, and a health page with no cycles check gives no `cycles`.
  A non-null value that does not read still fails.
- A list shown to a person only is marked not read and the rest of the
  answer reads: the planning turns, and the previews.
- `factory_events`' `events` keeps its old read on purpose, named in its
  row below.

| Changed | Kind | Readers |
| --- | --- | --- |
| `tehas status --json`'s `planning` | behaviour, `factory-api` field type | workshop, workshop-sync. `Status::planning` is `Option<Vec<Planning>>`, as `previews` is: some empty list when left out (a tehas before v0.25.0), the list when it reads whole, none when it is there and does not (not a list, null, or one item that does not read). The status still reads. The ticket page's progress line says "The factory's planning turns could not be read." with "not read" under Blueprint, never that no turn runs |
| `factory_status`'s `planning`, in `StatusLines` | behaviour, `factory-api` field type | mcp. `StatusLines::planning` is `Option<Vec<mcp::Planning>>`, the same rule, and `industry-mcp status` prints `planning not read` for none |
| `tehas history --json`'s `runs` | behaviour | the loop, `eras`, millwright. `History::parse` and `HistoryLines::parse` fail and `Factory::history_read` is `HistoryFailure::Unreadable`: the loop says the history is not read and keeps its cursor, so no line is passed over; `eras` exits 1. A left-out `runs` fails too: tehas gives `runs` even when nothing finished (`vendor/tehas/api/history.empty.json` prints `"runs": []`), so leaving it out is damage, not absence |
| `factory_status`'s `cycles`, in `mcp::Status` and `StatusLines` | behaviour | mcp, millwright. `read` fails with `factory_status: ...`, a cycle whose `issue` or `running` is there and does not read among the failures. A health page with no cycles check gives no `cycles`, which reads as none |
| `factory_decisions`' `decisions` | behaviour | workshop. `Decisions::read` fails with `factory_decisions: ...`, and the workshop's sync says the factory's decisions could not be read: the stall rule decides from the newest decision of each issue, so a decision whose `issue` or `time` is there and does not read fails the list rather than being skipped and letting an older one pass for the newest |
| `factory_sessions`' `sessions` | behaviour | mcp, workshop, millwright. `Sessions::read` fails with `factory_sessions: ...` when the value is not a list (null among them) or a run's deciding field (`id`, `kind`, `issue`, `outcome`, `failed_step`, or an `ended` that is neither empty nor a time) does not read: a run left out of the page would be a run the factory never made, and the workshop's runs page and `industry-mcp refused` answer from these runs. Left out, it reads as none, which the readers say. `industry-mcp refused` answers an issue whose runs were not read with `not read <n>`, never as no refusal, and the millwright sweep marks such a stop `not read` |
| `factory_events`' `events` | unchanged, deliberately | the watch. The list is still read as given: null or not a list reads as empty. The watch moves on by the cursor the server names (`next`), never by the list's own last line, so a damaged list cannot jump it past events |

No public name of `factory-api` changes. The end-to-end tests use none of
these types or readers.

### factory-api's old twins are internal

Each of these free builders and readers of factory-api has a `Factory`
method or a `StatusAnswer` view that does its job, and nothing outside
factory-api reads them: the gate's issue-number check reads
`factory_api::ISSUE_MAX` itself. In 2.0 their `pub` becomes `pub(crate)`:
the code stays where it is, and the `Factory` methods and `StatusAnswer`
views build on it, so no behaviour changes. Each name leaves
`api/surface-2.0.txt` and joins `retired.names` as a fixed string, so a
caller cannot reach for the old name again.

| Change | Kind | Readers |
| --- | --- | --- |
| `factory::status_args`, `factory::status_text_args`, `order_clear`, `order_show`, `host_message_list`, `host_message_clear`, `history_issue` | `factory-api` fn | None outside factory-api: `Factory::status`, `status_text`, `order`, `host_message_list`, `host_message_clear` and `history_issue` build the same arguments, and gate-client's issue check reads `factory_api::ISSUE_MAX`. The end-to-end tests do not use them |
| `mcp::cycle_issues`, `mcp::status_repo`, `mcp::overview` | `factory-api` fn | None: `StatusAnswer::cycle_issues`, `repo` and `overview` give each (plan I8). Not the end-to-end tests |
| `LimitSet::args`, `HostMessageSet::args` | `factory-api` method | industry-loop's tests, which ask `Factory::limit_set` and `Factory::host_message_set` now. The end-to-end tests' allowance test moved to `Factory::limit_set` first (its run 51), so no run breaks |
| KEEP: `refresh_pr_args` stays public and frozen: its words are run outside a `Backend::run` by two readers, and the `Backend::refresh` default hands a number, not a line | `factory-api` fn (its value) | provision's Incus host step, which adds its own environment around it, and the end-to-end tests' refresh seam, which runs industry's own words against a real tehas |

Of the builders, the end-to-end tests use `refresh_pr_args`, and set a
limit through `Factory::limit_set`; the rest are industry's own.

The argument builders that make a tehas command line for a step that runs
beside or before a `Backend`, the shell quoter, and the three free mcp
readers the mcp binary calls are internal too, by a different road: read
only by industry's own crates, which ship together, they leave the frozen
list as internal (the generator's `NOT_PUBLIC`) rather than becoming
`pub(crate)`. Their `pub` stays, so `retired.names` takes no line, and a
later 2.x drops them once their host steps move onto the ports
(IND-G9, tehas-5b's ruling 2026-11-25). `refresh_pr_args` stays public
and frozen, as its row above says.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory::api_args`, `disk::disk_args`, `history_after`, `history_all`, `start_args`, `OrderSet::args`, `factory::update_args`, `factory::state_pack_args`, `factory::state_unpack_args`, `disk_cycles_args`, `settings_rules::rules_args`, `settings_rules::valid_args`, `factory::quote`, `mcp::history_line`, `mcp::session_ended` and `mcp::status_of_health` leave `api/surface-2.0.txt` as internal | `factory-api` fn and method | provision (its host steps, adopt and archive), millwright (its backend) and gate-client (its probe); the mcp binary reads its three readers. All are industry's own crates, shipping together. No action for an adopter: nothing outside industry reads them |

### The tickets and releases answers say what they left out

An open ticket whose read failed was left out of Obeya's tickets and
releases answers with nothing said, so Obeya's board could not tell a
ticket it did not read from one that is not there. From 2.0.0 both
answers list such a ticket in `left_out`, with why (see "What an answer
left out" under "Obeya's answers"). Only added: an answer that leaves
nothing out is as it was.

| Changed | Kind | Readers |
| --- | --- | --- |
| `left_out` on `GET /obeya/f/<f>/tickets` and `GET /obeya/f/<f>/releases`: `[{"issue", "why"}]`, each open ticket the last sync could not read, once, by number, never also a row; absent when there is none. `GET /obeya/f/<f>/queue` and its `held[].unread` are unchanged | field of an Obeya answer | Obeya's board, which today cannot tell a ticket the sync did not read from one that is not there. A reader that does not know the field ignores it. No `factory-api` item changes, so the end-to-end tests are not affected |

### An Obeya pin below v1.0.0-alpha.1 is refused

Obeya's answer press, its routes and its words changed with its 1.0, and
Obeya 0.6.x was never tested against industry 2.0's workshop. The settings
check and `cargo xtask config-check` now refuse an `[obeya.release] tag`
below `v1.0.0-alpha.1` with 78, naming the setting, its value and the floor;
a tag at or above it loads, and one that does not order is refused as not a
release tag. Move `[obeya.release] tag` to a 1.0 Obeya in the same settings
change that takes the host to industry 2.0, and no sooner
(docs/upgrade-2.0.md).

| Changed | Kind | Readers |
| --- | --- | --- |
| `[obeya.release] tag` gains a floor, `v1.0.0-alpha.1`: below it the settings check refuses with 78 | `industry.toml` setting | industry obeya create and the host, which install it; the settings repository, whose check runs must set the pin when they take the host to 2.0. Obeya's lead (tehas-obeya-02) heard before this landed. No adopter runs an Obeya below the floor with industry 2.0 |

### An Obeya release other than the one industry names is refused

The pair is exact. The program names the one tehas-obeya release it runs,
`industry::COMPATIBLE_OBEYA`, beside the version code; the settings pin it.
`industry obeya create`, the command that also brings the container up to
date, refuses a `[obeya.release] tag` other than that release with 78,
naming the tag that is set and the one to set, before any machine and any
download. The pin and the tag move together at each Obeya release: the
const changes with the program, and the settings repository pins the same
tag in the same change (deploy/README.md, "Obeya"). For 2.1 this is
superseded by "Industry names no Obeya release" under "Changed in 2.1":
the program names no Obeya release, and the release's signed declaration
decides (#2105).

| Changed | Kind | Readers |
| --- | --- | --- |
| `[obeya.release] tag` gains an exact pin: a tag other than the release industry names is refused by `industry obeya create` with 78, naming both versions | `industry.toml` setting | industry obeya create and the host, which install Obeya; the settings repository, whose tag must be the one the program names once the host runs this release (docs/upgrade-2.0.md). No `factory-api` item changes, so the end-to-end tests are not affected |

### A refusal's words are for a person

From 2.0.0 the contract says what a program may read of an `/obeya/*`
refusal: its status, and the four sentences listed under "Obeya's
answers". Every other refusal's `error` is for a person and may change
in a 2.x minor release. Nothing in an answer changes.

| Changed | Kind | Readers |
| --- | --- | --- |
| The words of an `/obeya/*` refusal other than the four `obeya-sentence`s are for a person, not a key, and may change in a 2.x minor; the status says the class | contract text | Obeya, which compares only the key, "cannot read" and "plans no releases" sentences and reads a 409 by its status, so nothing it does changes. No `factory-api` item changes, so the end-to-end tests are not affected |

### `[release] roll`'s values are on the surface

The words `[release] roll` takes were parsed by settings' `roll_of` from
its own text, so the surface listed nothing for them and a word could
join or leave with no test. From 2.0.0 settings' `Roll` parses them, and
the surface lists each. Only added: no behaviour changes, the same two
words load as before, and an unknown word gets the same refusal.

| Changed | Kind | Readers |
| --- | --- | --- |
| `value factory.toml [release] roll off` and `value factory.toml [release] roll prepare` join `api/surface-2.0.txt`, listed from settings' `Roll` | `value` | Hosts' `factory.toml`, which holds the setting; the words themselves load and refuse exactly as before, so no reader changes |

### A milestones read that changes the releases says so on the stream

A release move is checked against the basis of the releases the page last
read, and that basis reads the milestones. A milestones read that changed
them sent nothing, so a page kept the old basis until the next sync, and
its next move was refused with 409. From 2.0.0 such a read hints
`releases` on `GET /obeya/f/<f>/events`. The same milestones read again,
and a failed read, send nothing.

| Changed | Kind | Readers |
| --- | --- | --- |
| The `releases` hint on `GET /obeya/f/<f>/events` also comes when a milestones read changes the releases, alone, with no `queue` or `tickets` hint | stream hint | Obeya, which already reads `/releases` again on the `releases` hint, so its next move carries the new basis. No `factory-api` item changes, so the end-to-end tests are not affected |

### factory-api's limit and host message builders are internal

`LimitSet::args` and `HostMessageSet::args` built the arguments after
`tehas` for a limit and a host message. From 2.0.0 they are internal: a
caller asks the factory handle, `factory::Factory::limit_set` and
`factory::Factory::host_message_set`, which build the same arguments and
run them through its `Backend`.

| Removed | Kind | Readers |
| --- | --- | --- |
| `LimitSet::args`, `HostMessageSet::args` | `factory-api` method | industry-loop's tests, which ask the handle now. The end-to-end tests' allowance test moved to `Factory::limit_set` first, so no run breaks |

### Obeya's release is checked against its `.sha256`, and holds its program alone

`industry obeya create` downloaded each Obeya release's `.sha256` and did not
read it, and unpacked the program with `tar`, which takes only the name it
is given. From 2.0.0 the tarball's SHA-256 must be the one its `.sha256`
names, a second check beside the signature, and the tarball must hold
exactly one entry, a regular file at the path `tehas-obeya`, checked in
industry before anything is written (`service_containers::obeya::unpack`).
A release tehas-obeya's `scripts/pack-release.sh` made passes both.

| Changed | Kind | Readers |
| --- | --- | --- |
| New refusals of `industry obeya create`, each `Obeya <tag>: ` and then: `<file>.sha256 is not the line sha256sum writes for <file>: ...`; `<file>: its SHA-256 is not the one <file>.sha256 names`; `<file> holds more than tehas-obeya: "<path>" too`; `<file>: "<path>" is a directory` (or a symbolic link, a hard link, a character device, a block device, a fifo) `, not a regular file`; `<file> holds "<path>": its one file is tehas-obeya, at its top`; `<file> does not read as a tarball: ...`. A release with no `.sha256` on GitHub was refused already, by the download; a kept one whose `.sha256` went is now downloaded again. The line said after the checks is now `<file>: signed with Obeya's key, and the hash its .sha256 names` | refusal, message | Operators who run `industry obeya create`. tehas-obeya's releases pass (one regular file, `sha256sum`'s line). No `factory-api` item changes, so the end-to-end tests are not affected |

### Industry's own release is checked against its `.sha256`

`industry upgrade` and `industry bootstrap` downloaded each release's
`.sha256` and did not read it; only the signature was checked. From 2.0.0
the tarball's SHA-256 must be the one its `.sha256` names, as
`sha256sum` writes it, a second check beside the signature, made right
after the download and before the signature is checked or anything is
unpacked (`industry_host::release::sum_holds`). The signature check is as
it was. `deploy/install` checked the sum already, with `sha256sum -c`.

| Changed | Kind | Readers |
| --- | --- | --- |
| New refusals of `industry upgrade` and `industry bootstrap`, each `download <tag> for <arch>: ` and then: `<file>.sha256 is not the line sha256sum writes for <file>: ...`; `<file>: its SHA-256 is not the one <file>.sha256 names`; or the file's name and why it does not read. A release with no `.sha256` was refused already, by the download | refusal, message | Operators who run `industry upgrade` or `industry bootstrap`. Industry's releases pass: `scripts/pack-release.sh` writes the line with `sha256sum`. No `factory-api` item changes, so the end-to-end tests are not affected |

### An act's answer shows the ticket after the act

The answer to an Obeya act was always read after the press: the workshop
drops its kept read of the ticket and reads it again. But the samples
were recorded against a stand-in GitHub that kept each press without
applying it, so they showed the ticket as it was before. Since the ticket
page went through tehas's ports (I4 slice 17), the stand-in is tehas's
fake World, which applies the press, and the samples show the state the
act left. No field or status changes.

| Changed | Kind | Readers |
| --- | --- | --- |
| `state` in the 200 of `POST /obeya/f/<f>/ticket/<n>/act` is the ticket's state after the act, as the contract now says (see "An act's answer" under "Obeya's answers"). `act.close.json` shows `done` where it showed `in_review`, and `act.json` shows `queued` where it showed `not_ready` | sample of an Obeya answer, contract text | Obeya, which copies `act.json` and `act.close.json` (in its MANIFEST): a copy taken before this change shows the state before the act, so it copies them again and reads an act's `state` as the ticket now. No `factory-api` item changes, so the end-to-end tests are not affected |

### A sync that reads a ticket's acts or logbook changed says so on the stream

The `ticket` hint came only from a person's press, or from a newer read
behind a page. A millwright act or a logbook entry the factory made
reached an open ticket page only when it was loaded again. From 2.0.0 a
sync that reads a ticket's millwright acts or its logbook other than the
last sync read them, by their content, hints `ticket` with `{"issue": n}`
on `GET /obeya/f/<f>/events`: once for the ticket in that sync, even
when both changed. The same content again, a failed sync, and a ticket
the last sync did not read (after a start, a new issue, or one back
from `left_out`) send nothing, so a start does not hint every open
ticket.

| Changed | Kind | Readers |
| --- | --- | --- |
| The `ticket` hint on `GET /obeya/f/<f>/events` also comes when a sync reads that ticket's millwright acts or logbook changed | stream hint | Obeya, which already reads `/obeya/f/<f>/ticket/<n>` again on the `ticket` hint, so an open ticket page shows the new act or entry. No `factory-api` item changes, so the end-to-end tests are not affected |

### A change is refused while the ticket or its epic is built

A13 keeps the text of a ticket, or of an epic's tickets, while one is
planned or built; a title or body change is a text change. `POST
/obeya/f/<f>/ticket/<n>/text` refused an added point while the text was
kept, read from the last sync; `POST /obeya/f/<f>/ticket/<n>/change`
checked only the ticket's own marks, so it changed a ticket whose epic
had another part underway. From 2.0.0 `change` reads the last sync
first, as `text` does: `409` with the same sentence as
`text.frozen.json`, or `409` "The work order has not been read yet."
before the first sync. `change.json`, a ticket in no busy epic, does not
change.

| Changed | Kind | Readers |
| --- | --- | --- |
| A title or body change is refused while the ticket or its epic is planned or built, as adding a point is: `POST /obeya/f/<f>/ticket/<n>/change` answers `409` with `text`'s sentence, and before the first sync `409` "The work order has not been read yet." | behaviour | Obeya, whose fixture mirrors it: it reads a 409 by its status and shows the sentence. No `factory-api` item changes, so the end-to-end tests are not affected |

### Incus goes through the machine port

Industry acts on a factory's machine, the service containers and the
host's Incus through one port (IND-G1): provision's `Machines`, with the
reads alone in `MachineState`, the host's side in `MachineHost` and the
probe on the bridge in `BridgeProbe`. One adapter, provision's
`IncusMachines`, writes Incus's command lines and reads its answers; no
other code spells either. The binaries pass it in, and the tests drive
the port's fake world, or the adapter over recorded samples. What it
changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A run on a machine has a bound | behaviour | Operators. The install's runs, a service container's runs, `useradd` and `daemon-reload`, a start, the disk guard's cycles read and archive's removal of its export each end at a bound, where they had none or the host's alone; the machine ends a run a little before the host does. A launch, a push, a program's install, a resize, a device change and the bridge probe's launch each end at a bound of their own since IND-G1 B1, where they ended at the host's 30 min alone: a launch and a push keep 30 min, and the others end sooner. A copy down keeps the bound it had until IND-B1. The figures are in CHANGELOG.md. A written limit: five of these bounds are not measured on a real host, `RESIZE_BOUND`, `NIC_BOUND` and `PROGRAM_MOVE_BOUND` at 2 min and `PROBE_LAUNCH_BOUND` and `PROGRAM_PUSH_BOUND` at 5 min (provision/src/machines/call_bounds.rs), each sized from what its write does. A write that takes longer than its bound fails closed: the step stops, says the bound it ran past, and counts the write as one that may have happened |
| The words of a failed machine step | log line | Operators. A call with no answer says `<what>: incus: no answer in <bound>`, and a write with a bound of its own adds `, the bound on <the write>`, a run ended in the machine `<what>: ended by its limit: the machine said "<its last line>"`, and a failed start quotes Incus's own words. A limit Incus would not take stops `factory create` |
| What is asked of Incus | behaviour | Operators reading Incus's log. The doctor, init's next lines and the workshop's container check ask an instance's state (`query /1.0/instances/<n>/state`), where they asked `incus info`; the network device step runs a `device set` after an override |
| How long a failure's words are | log line | Operators. A failed machine step says one line: what it was about, then the exit and the first line of Incus's standard error, that text cut at 256 characters. The doctor, init and the upgrade say their machine failures this way since they went through the port |
| What reads as a missing machine | behaviour | Operators. Only Incus's own whole line for an instance that is not there: `Error: Instance not found`, or Incus 7.6's `Error: Failed to fetch instance "<n>" in project "<p>": Instance not found`. That second line on an exec reads as a missing machine, where it read as the guest's exit 1. Any other failure of the read is a fault that names the question and quotes Incus's line: `Error: Project not found`, which a host answers when its client has selected a project that is not there, read every machine as missing, and now the destroy question and the resize check say it. The hold read and the upgrade's removal fault on it too, where they took it for a machine gone |
| A machine read that cannot answer | behaviour, log line | Operators. Whether a machine or container is there is the port's strict read's answer. The doctor fails with `<factory>: <why>`, where a broken read passed the factory as not made yet and skipped its size and slice checks. The upgrade says `cannot tell whether the workshop container is here: <why>; workshop create brings it up`, where it said `no workshop container here`. A state that says a machine is gone while the host's list has it is said, `its state says it is not there and the host's list says it is`, by the doctor, by a factory command's read of its machine and by the resize |
| A root disk usage of -1 | behaviour | Operators reading the disk guard. Incus's -1 reads in the port as not known, never as 0. The disk guard, which reads that figure through the port since #1854, says `how much of the disk the factories hold is unknown: no usage for <factory>` for it, as it did before, so no answer changed |

No public name of the surface changes. provision's own names that went
on the way (the old step forms, the boot poll and the sizes of create,
the hold note's key and the root paths nothing outside provision used)
are in `retired.names`. `provision::backend`, the factory API's `Backend`
over Incus, keeps its path. No `factory-api` item changes, so the
end-to-end tests are not affected.

### provision reads a factory's answer through factory-api's readers

provision's callers decoded the factory's standard output by hand, called
factory-api's parse helpers directly and wrote the `tehas ...` error words
at the call site. IND-G3 slice S1 moves those reads onto factory-api's
typed readers (the `tehas-reads-untyped` count, 93 to 63): lifecycle's
limit, drain, api and status reads and its limit clear, the history gate's
read of the features, the disk guard's cycles, history and api reads, the
create, adopt and archive probes that run the command themselves and hold
only the bytes, and the release's settings rules create reads back. The
outputs are preserved: the same words but for adopt's probe, the same
exit-code meanings (0 ok, 3 not yet), and standard input unchanged
through `Asked`. IND-G3 slices S2 and S3 moved millwright, industry and
industry-loop onto the same readers, and S3 changed three of the loop's
lines. The words that changed are in the table "Changed" below.

| Added | Kind | Readers |
| --- | --- | --- |
| `factory::Factory::limit_read`, `drain_read`, `drain_wait_read`, `api_read`, `status_read` and `limit_clear_ok`, with `factory::ReadFailure` (`Failed`, `Unreadable`, its words naming the command): the limit, drain, api and status answers and the limit clear, read into their types | `factory-api` methods and enum | provision's lifecycle. The end-to-end tests use only `Api`, `LimitSet`, `LimitShow` and `LimitState`, so they are not affected |
| `factory::Factory::api_outcome` and `factory::ApiOutcome` (`Named`, `Silent`, `Broken`): `tehas api --json` for a reader that asks about its features: the object it named, one line of an answer that is no object, or why the command broke | `factory-api` method and enum | provision's history gate. Not the end-to-end tests |
| `Api::read`, `History::read`, `DiskCycles::read` and `settings_rules::Rules::read`, and `factory::shown`: reading the bytes of a factory's answer with the command named in the reason, for a caller that runs the command itself through the machine port | `factory-api` methods and fn | provision's disk guard, adopt, archive and create. Not the end-to-end tests |
| `factory::Factory::status_read_any`, `factory::Asked::run_history` and `factory::Asked::run_history_lines`, with `Status::read`, `HistoryLines::read` and `disk::Disk::read`: the status object read whatever the exit says (tehas prints it on an exit of 1 too), a history ask run and read into its type, and the bytes of a status, history lines or a disk read with the command named in the reason | `factory-api` methods | millwright's sweep, its `factory history` verb, park-evidence and disk. Not the end-to-end tests |
| `factory::api_read_ok`, `factory::Factory::host_message_list_read`, `factory::Asked::run_answer` and `factory::Asked::run_question`, with `StartAsk::recorded`, `PluginSkills::read` and `RefreshAsk::read`: the api answer read and found fit to manage, the host messages read into their type, an answer or question ask run and settled to its outcome, and the plugin skills of a building and the refresh answers read from the bytes they printed | `factory-api` methods and fn | industry's millwright gate and gate verbs, the loop's tick and alerts. Not the end-to-end tests |

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory adopt`'s probe of the machine's `tehas api --json`, on an answer that is not UTF-8, says `tehas api: not UTF-8`, where it read the answer lossily and said why that did not parse | refusal | Operators who run `industry factory adopt` |
| Three of the loop's lines name the command: the tick's notes `no api answer: tehas api: exit 78: ...` and `no limit read: tehas limit: exit 1: ...`, and the alert `host messages unreadable: tehas host-message list: ...`. On an answer that is not text, the tick's api and limit notes say why it does not parse, where they said `not UTF-8` | log line | Operators reading the loop's log and alerts. No `factory-api` item changes its meaning, so the end-to-end tests are not affected |

### industry-host asks for a run on the host as a user through the machine port

init's settings phase made the deploy key, probed the settings repository
and cloned it by spelling the host's run-as-user line at its runner, four
places over. IND-G3 host rows slice S2 moves the four runs onto the
machine port: industry-host asks who and what, and the Incus adapter
writes the line (the `tehas-install-layout` count, 25 to 21). What was
asked does not change: the same commands, the same reachability retry
loop, the same failure words.

| Added | Kind | Readers |
| --- | --- | --- |
| `HostRunner::ask_as` and `provision::host_as_user`: a run of a command on the host as a named user, asked as a question is, its `runuser` line written by the adapter alone | host port method and fn | industry-host's settings phase, for the deploy key, the reachability probe and the settings clone. Internal: neither is on the surface list, and no `factory-api` item changes, so the end-to-end tests are not affected |

### A run on the host has a bound, and the workshop's bring-up is a unit of its own

The host runner waited for ever on a command that gave no bound of its
own, so a wedged command held a create, an init or an archive open and
said nothing. From 2.0.0 such a command ends after 30 min. A step meant
to run longer carries a bound of its own: tehas's installer, `tehas
update`, `bootstrap.sh`, `tehas setup` and the workshop's bring-up at
2 h (the machine steps' figures are under "Incus goes through the machine
port"). With no terminal, as in industry's services, a command ended at
its bound ends its process group with it; on a terminal it ends alone, so
it can still ask there and hear Ctrl-C. What runs outside the group does not end with it: for `incus
exec`, only the client ends.

| Changed | Kind | Readers |
| --- | --- | --- |
| A command the host runner starts with no bound of its own ends after 30 min, `<program>: no answer in 1800s`, where it had no bound | behaviour, log line | Operators. A command with no bound of its own that ran past 30 min and finished now stops there |
| `factory adopt`'s move of the state over ssh ends after 2 h | behaviour | Operators who run `industry factory adopt`. A state that takes longer to move on a slow link is not moved |
| `industry upgrade` brings the workshop's container up to date in a unit of its own, `industry-upgrade-workshop.service`, which systemd ends after 7110 s, and waits for it 2 h, where `systemd-run --wait` had no bound. When the wait runs out, the unit is told to stop and the step says `bring the workshop's container up to date: systemd-run: no answer in 7200s: it may still be running or done; industry-upgrade-workshop.service was told to stop` (or `could not be told to stop`). Any failure of the step then says `upgraded to <tag>, but the workshop's container did not report taking it: <why>` and ``if industry-upgrade-workshop.service is still running, wait for it or `systemctl stop` it first; then sudo industry workshop create brings it up to date again`` | behaviour, log line | Operators who run `industry upgrade`. The step is safe to repeat. A second bring-up refuses to start while the unit still runs. The unit is not on the surface list. No `factory-api` item changes, so the end-to-end tests are not affected |

### Industry's machines can live in an Incus project of their own

A host whose root Incus client had selected another project than
`default` read every machine of industry's as missing. Where that project
is not there, Incus answers `Error: Project not found` and the read now
faults ("What reads as a missing machine", under "Incus goes through the
machine port"). From 2.0.0 the doctor and init also warn of any other
selected project, and
`[backend] project` names the project industry's machines live in. The setting is building, with the rest of
`[backend]` (see "What is building"); the flags are public.

| Changed | Kind | Readers |
| --- | --- | --- |
| `flag industry doctor --project`, `flag industry factory create --project` and `flag industry upgrade --project` join `api/surface-2.0.txt`: `--project <name>` for one run, over `[backend] project`. A value that is not a name (lowercase letters, digits and `-`) stops the command with 64, `--project "<value>" is not a name (lowercase letters, digits and -)`, before it reads the settings or asks the host | `flag` | Operators. A run without the flag is as before |
| `[backend] project` in `industry.toml` names the Incus project of industry's machines. The machine lines of the factory commands, the gate, the disk guard, the loop's holds and the host's doctor and upgrade then carry `--project=<name>`, and the one that asks a machine's state (`incus query`, which refuses the flag) carries `?project=<name>` in its address; unset, the lines are as before and the client's own selection answers. A value that is not a name stops the settings, `industry.toml: backend project "<value>" is not a name (lowercase letters, digits and -)`. The workshop, wizard and Obeya creates and `init` ask no project yet, and the host's own questions (the version, the selected project, the storage, the bridge) never do | `industry.toml` setting (building) | Operators and the settings repository. A settings repository that does not set it loads as before |
| `industry doctor` and `industry init` warn when the host's Incus client has selected another project than the one industry uses: `the incus client's selected project is "<p>", not "default": switch it back with incus project switch default`; with `[backend] project` set, `... not industry's "<name>" ([backend] project): switch to it with incus project switch <name>`, and with `--project`, `(the run's --project)` in its place. A warning only: it stops nothing, and a host that cannot show its selected project is taken to be on no foreign one | log line | Operators. No `factory-api` item changes, so the end-to-end tests are not affected |

### The millwright's helper stops on a setting that is not UTF-8

`industry-millwright factory`, `industry` and `audit-agent` read the
environment with a call that panicked on a variable whose name or value
is not UTF-8, and the panic printed that name or value on standard error,
where a pass's transcript keeps it. From 2.0.0 they read past it.
`industry-millwright` is internal (see "What is internal"); this is here
because an operator sees it.

| Changed | Kind | Readers |
| --- | --- | --- |
| A variable whose name starts with `MW_` and whose name or value is not UTF-8 stops the verb with exit 78 and `industry-millwright: the variable "<name>" is not UTF-8: the millwright's settings must be, so nothing starts until it is set again or unset`, which never prints the value. Read as unset, a key such as `MW_SSH_KEY` would have let ssh run without it. Any other such variable is left out, unsaid, as if unset. `audit-agent` still covers a path such a variable names, UTF-8 or not, and passes only UTF-8 variables to the agent | exit status, log line | Operators and the millwright's agent. A pass with only UTF-8 variables runs as before |

The other verbs (`reserved`, `pseudonym`, `mem`, `file-issue`,
`approvals`, `release`, `stuck`, `stale`, `titles`, `overlap` and `held`
when not run through `factory`, and `audit-agent`'s own reads of its
settings) are stopped by the same scan from 2.1: `dispatch` reads the
whole environment with `process_vars` before a verb runs and keeps its
pairs, so a variable of the millwright's that is not UTF-8 stops every
verb with exit 78, naming it and never printing its value, where it read
as unset and the verb ran; the getters read the scan's pairs, never the
environment again. `file-issue` with such a `MW_AUDIT` stops with 78,
where the audit read as unset and the write was filed; with `MW_AUDIT`
set it refuses the write with 77 as before (G10 A7, #2013).

### What looks like a secret is refused or hidden at the exits

The exits below, which send text to GitHub, to a person or to a pass's
transcript, and the settings load, ask crates/redact, the one owner of
what a secret looks like (IND-G10 N7, slices S2 to S6): GitHub's,
GitLab's, Slack's and AWS's tokens, a model key's `sk-`, a private key
block, a JWT, a `Bearer` or `Authorization` value, a password in an
address and the value of a name that names a secret. Where a person or a
model wrote the text and can take the value out, the exit refuses it,
naming the place and the shape (`HostToken`, `PrivateKey` and so on,
redact's `Shape`), never the value. Where the text is a log or a model's
answer, the exit masks it, each match `[hidden]`. What changes:

| Changed | Kind | Readers |
| --- | --- | --- |
| A value or a key that looks like a secret in `industry.toml`, the top `models.json`, or a factory's `factory.toml`, `instance.env`, `millwright.env`, `models.json` or `settings.json` stops the load with 78, before any check that prints a value: `<file>: <place> holds what looks like a secret (<shape>); secrets go in industry's secrets, never in the repository`. The place is the key, the line for a token in a comment or outside any value, and for a key that looks secret the key it stands in. Before, only a name that looked secret stopped it, so `NOTE=ghp_...` passed. A commented-out `# GH_TOKEN=...` with a value after the `=` counts. In `instance.env` and `millwright.env` a span made of `$NAME` or `${NAME}` and only quotes, spaces and `Bearer`, `Basic` or `token`, as in `Bearer ${NAME}`, is read from elsewhere and passes. A GitHub token's or a model key's prefix inside a word, with 20 or more word characters after it (`NOTE=abc_ghp_...`, `NOTE=x-sk-...`), stops the load in those two files too, as it already did in a TOML or JSON value; an expansion after the prefix still passes (#2014). A URL with a password or a key in its query is refused naming the key, where the message held the URL. A TOML parser's message has what looks secret hidden, and a JSON file that does not parse is refused, industry's own `models.json` among them | `setting` refusals (78) | Operators and settings repository authors, through `industry settings check` and every command that loads the settings. A host whose settings repository holds such a value stops at check until it moves into industry's secrets. CHANGELOG.md has the expansion rules whole |
| `industry-millwright file-issue` refuses through redact's gate, exit 65 as before: `<place>: looks like a token or key (<shape>); not filed` (`posted` for a comment, `searched` for `search`), with `<place>` `the title`, `the body` or `the search words`. `new` now checks its title, where it checked the body alone, and `search` its words before any search, where it sent them to GitHub. Every shape above is refused; a name's value, a `Bearer` word and an `Authorization` value only when they look like a credential (six or more long with a digit, a name in capitals, quoted or a `--` flag, or a scheme first), so prose such as "the primary key: id" is filed. A GitHub token's or a model key's prefix inside a word with 20 or more after it is still refused | exit status, refusal | The millwright's agent and operators. `industry-millwright` is internal (see "What is internal"); this is here because an operator sees it |
| `POST /wizard/file` answers 422 to a draft whose title or body looks like it holds a secret, before it asks GitHub anything: `the <title or body> holds what looks like a secret (<shape>): take it out and file again`. `POST /obeya/f/<factory>/file` gives the same 422, and checks every ticket of a filing before the first is filed, so a secret in a later sub-ticket files none. Obeya's added point, `POST /obeya/f/<factory>/ticket/<n>/text`, answers 422 to a point that holds what looks like a secret, checked as sent and as added on one line: `the point holds what looks like a secret (<shape>): take it out and add it again`. It is checked first, before the ticket's number, its frozen state, the sign-in and the person's right to change it, so such a point gets 422 where it got 400, 404, 409, 401 or 403 (#2015). `/wizard/change` is not checked | status and refusal of `POST /wizard/file`, `POST /obeya/f/<factory>/file` and `POST /obeya/f/<factory>/ticket/<n>/text` | The wizard and Obeya, which show a refusal's sentence to the person as they show the workshop's other refusals. 422 is among a refusal's classes already, and the sentence is for a person, not one of the four `obeya-sentence`s |
| `industry om intake` refuses a draft whose title or body looks like it holds a secret, as written and again after the neutral pass: `<file>: skipped: the <title or body> holds what looks like a secret (<shape>)`, said once. Nothing is filed and the draft stays in the outbox, as for any refused draft. Before, it was filed with the neutral pass alone | behaviour, log line | Operators reading `om intake`'s pass |
| The millwright's decision comment on a factory's issue masks the model's text, the reason, the note, the question and each answer. A question is known as asked before by its masked words, so one that holds a secret still goes to a person when it is asked again. Before, only mentions and HTML comments were broken | issue comment | People reading a factory's issues, which may be public |
| The workshop's chat masks each line it keeps and shows, and the answer a sender takes away over `GET /api/<factory>/messages/<id>`, after it takes out the known secrets as before. The transcript, the shift record and the handover still take out the known secrets only | the chat's lines, the senders' answer | People in the chat and the senders. No field changes |
| Three of the workshop's masks also hide a private key block, from its BEGIN line to its END line or a BEGIN line alone, and a JWT: the report filed from a debug output (its title and body), a factory's console as the ticket page shows it, and every text of the debug output's answer. The console is masked one read at a time, so a block is hidden only in the read that holds its BEGIN line | the report's issue, the ticket page, `debug.json` | People and Obeya, behind `[obeya] experimental` for the debug output |
| `industry-millwright factory` masks what a read's child (ssh to the factory or the gate, `industry-mcp`) says on standard error before it passes it on. Bytes that are not UTF-8 pass on as U+FFFD. Since #2016 it also masks what `status` and `status --json` over ssh, and `status --sweep` and the hold note over MCP, print on standard output. A verb that hands the child the terminal, such as `status` over MCP, is not masked yet, nor what `follow` prints | log line, standard output | Operators reading a pass's transcript |
| The model gateway sends a pool's token to a model server only as a sensitive header. A token that cannot be a header value stops the call with a recorded 502, `the model server's token cannot be sent`, and nothing goes to that server or the next; `GET models` skips that server. The gateway names the server by its URL on standard error, never the token. Before, the call went out with no key (#2016) | status and refusal of the gateway's model calls | The gateway's callers. The settings already refuse such a token when the gateway starts, so only a token they did not check reaches this |

No public name of the surface changes. `workshop_sessions::scrub`,
`mask_secrets`, file-issue's `holds_token` and `TOKEN_PREFIXES` are
internal and in `retired.names`. No `factory-api` item changes, so the
end-to-end tests are not affected. The other exits G10 found, left for
2.1, are in its issues: #2007, #2008, #2009, #2010, #2011 (the wizard's
children), #2012 (the recordings) and #2013 (the millwright's other
verbs).

### Adopt and the millwright's clean ask the factory API

`industry factory adopt` compares the store on the machine with the
source's through `tehas state check --json` on each side, where it ran the
store's own `libexec/store check` in the factory's tree (AGENTS.md hard
rule 1). Every tehas from 1.0 has the command, and it prints the same
object. A machine whose `tehas api` does not list `state-check` is refused
before anything stops. The millwright's `clean` runs the factory API's
`tehasbot clean` with its arguments from factory-api, not a shell pipe.

| Changed | Kind | Readers |
| --- | --- | --- |
| A machine without `state-check` | refusal | Operators. `factory adopt` stops before a unit stops or a byte is copied: `the machine's tehas lacks "state-check"; move the machine to a release industry manages first`. Every tehas industry manages lists it |
| A store that fails its check | output | Operators. tehas prints no object and exits 1, so adopt stops with `the state is on the machine, but tehas state check --json on the machine: exit 1: it said "<tehas's words>"` (or `on the source`), where it read a report out of the store's own answer |
| `clean`'s standard error | output | The millwright's agent. The cleaner's standard error comes on to the millwright's, whole, and the last 60 lines printed are its standard output alone, where 1.x folded both into the 60. The exit is the cleaner's, as before |

These are added to `api/surface-2.0.txt`, none changed or removed: `factory_api::STORE_CHECK`, the module `factory_api::store` with
`StoreCheck` (`schema`, `rows`, `parse`) and `store_check_args`,
`factory_api::factory::clean_args`, and `factory_api::Export` (`next`, `read`). The names #1591 retired stay
retired. Nothing the end-to-end tests use changes, since the change only
adds names, so they are not affected.

### The wizard refuses a use it cannot count, and the relay bounds the gateway's head

The rc.1 batch (#2041) closes the wizard's limits and gives two waits a
bound.

| Changed | Kind | Readers |
| --- | --- | --- |
| A wizard message or filing whose use cannot be counted | refusal | People on the wizard's page. The answer is 503 with `The wizard cannot count this just now, so it did not go through. Try again soon. Your draft is kept.` and the draft's version, and nothing is kept, run or filed, where the request went through uncounted |
| A filing the workshop did not make | behaviour | People on the wizard's page. Its count is given back only on 400, 401, 403, 404 or 422. A timeout, a 5xx, a 409, or a 200 or 201 without a number keeps it counted, since the issue may exist (#2039 keys it to the draft in 2.1) |
| The relay's wait for the gateway | refusal | pi in a workshop session. The relay answers 502, `the gateway did not answer in time`, when the gateway's answer has not started within 120 s. A body that has started is not cut. The relay's own refusals are plain text for pi to show a person, and say so: `text/plain; charset=utf-8` (#2093); the gateway's answer it forwards keeps its own headers as they came |
| `industry remanufacture` and a git that does not answer | exit status | Operators. Each git read that runs past 10 minutes is a failure, exit 1, where a refusal (78) or no end was possible |
| The settings clone's GitHub token | refusal | Operators. The workshop's setup refuses a settings-pull token that is empty or not one word, before the two files of git's credential helper, `user` and `token`, are written (before #2923, gh's `config.yml` and `hosts.yml`) |
| `tehas export`'s answer | refusal | Operators. `industry factory archive` takes it only with `api` 1 and a `next`, as tehas 2.0 prints it. A non-UTF-8 answer reads `tehas export: not UTF-8`, where it read `export the cycles: its answer is not UTF-8` |
| An App's private key that does not read | output | Operators. github-client's errors say `the app's private key`, where they named `INDUSTRY_GITHUB_APP_KEY`; the workshop's own words, which name the setting, are as before |

These add no public name; the batch's additions are listed in "Adopt and the millwright's clean ask the factory API".

### Decided, and not made yet

These are decided for 2.0. The pull request that makes each one removes
the names, writes the surface again, adds the names to `retired.names`
and moves its row into a section of its own above. The plan's I9, "What
tehas 2.0 removes", has the whole list and the order.

None at present.

## Changed in 2.1

What industry 2.1 changes in this contract, with the readers of each
change. A name that leaves the 2.0 list has its line in
`api/surface-2.1-departures.txt` and is listed here.

### Obeya's settings are its annex entry, with no alias period

Obeya is annex `obeya` (#2263, epic #2155 item 10). Its settings move
from 2.0's `[obeya]` into its `[annex.obeya]` entry and that entry's plant
table, and 2.0's names are refused, not kept beside the new ones: the
owner's decision, since Obeya is pre-public and no host but the owner's
can run it (tehas-obeya is a private repository). The settings check
refuses each old name with 78 and the sentence that says what to write,
`industry upgrade` asks that check of the new release and stops with
nothing changed, and nothing rewrites the files. Each sentence names
`deploy/README.md`, "Obeya from 2.0", the path of a host that runs Obeya
on 2.0 (#2335): on 2.0, Obeya turned off and 2.0's names taken out; the
signed upgrade, unchanged; on 2.1, the entry written and Obeya started
again. A `[workshop] obeya = false` in a factory.toml is `annexes = []`
there, as a factory with no list takes industry.toml's.

| 2.0 | 2.1 |
| --- | --- |
| `[obeya] url`, `listen` | `[annex.obeya] url`, `listen` |
| `[obeya] model`, `pool`, `attachments`, `memory` | `[annex.obeya.plant] model`, `pool`, `attachments`, `memory` |
| `[obeya.limits]` | `[annex.obeya.limits]` |
| `[obeya.release]` | `[annex.obeya.release]` |
| `[workshop] obeya = true`, in industry.toml or a factory.toml | `annexes = ["obeya"]` in the same `[workshop]` |
| `[workshop] obeya = false`, in a factory.toml | `annexes = []` in the same `[workshop]` |

The 17 departures: `section industry.toml [obeya]`, `[obeya.limits]` and
`[obeya.release]`; `setting industry.toml [obeya] url`, `listen`,
`model`, `pool`, `attachments` and `memory`; `setting industry.toml
[obeya.limits] messages_per_10_minutes` and `tokens_per_person_per_day`;
`setting industry.toml [obeya.release] tag` and `key`; `setting
industry.toml [workshop] obeya` and `setting factory.toml [workshop]
obeya`; `value industry.toml [obeya] memory local` and `vipune`.

The arrivals: `section industry.toml [annex.<name>.plant]`, `setting
industry.toml [annex.<name>] listen`, `setting industry.toml
[annex.<name>.plant] model`, `pool`, `attachments` and `memory`, and
`value industry.toml [annex.<name>.plant] memory local` and `vipune`.

Readers: the settings repository of each host that runs Obeya, whose
path to 2.1 is `deploy/README.md`, "Obeya from 2.0"; `industry settings check` and
`cargo xtask config-check`, which refuse the old names; and Obeya, which
reads none of these names: the `config.json` industry writes for it is
the same, byte for byte. The workshop's view list asks Obeya at its
entry's url, as every annex. The key, the header and the routes move in
the next section; the verb in the part of #2263 that follows.

### Obeya is served at its annex door with the annex key alone

Obeya's 28 routes are served under `/annex/obeya/` and nowhere else
(#2263, epic #2155 item 10): `GET /annex/obeya/serves`, `POST
/annex/obeya/take` and the rest, each with the method, the body, the
answers and the four sentences it had under `/obeya/`. Asked at a 2.0
path, the workshop serves nothing: a person signed in is answered 404,
and one who is not is sent to sign in, as at any path it does not serve.
Obeya names itself with `x-industry-annex: obeya`, as since #2261, and
carries its key in `x-industry-annex-key`, the header named for no annex;
the key in 2.0's `x-industry-obeya` is the door's one refusal, 401 and
`Obeya's key is missing or wrong`. The workshop's own asks of Obeya (its
bridge part) send the key in the same header.

The key is `INDUSTRY_ANNEX_OBEYA_KEY` alone, both ways: the settings phase
generates it and says `generated INDUSTRY_ANNEX_OBEYA_KEY`, `workshop
create` gives it to the workshop, and `annex apply` writes it into
Obeya's unit's environment under that name (`key_variable` of
`install.json`). Where `/etc/caddy/industry-workshop.word` has no mark
`# Obeya's key: made anew by 2.3.`, `workshop create` makes the key anew and
gives it to both (`deploy/README.md`, "Obeya's key"). 2.0's
`INDUSTRY_OBEYA_KEY` is read nowhere: with it alone
the workshop does not start, exit 78, and the sentence names the new
variable. A host that holds it unsets it by hand (`deploy/README.md`,
"Obeya from 2.0", step 6). `industry annex apply` asks
`/annex/obeya/serves` with Obeya's name and key. `GET
/host/obeya/ticket/<n>`, the page link of Obeya's ticket notes, stays
until #2103.

The 30 departures: `route GET /obeya/serves`, `GET /obeya/who`, `POST
/obeya/take` and `POST /obeya/signout`; the 24 routes under `/obeya/f/<factory>/`
(`GET` activity, events, queue, releases, report, skills, tickets,
`ticket/<n>`, `ticket/<n>/debug`, `ticket/<n>/entry/<id>` and
`ticket/<n>/session`; `POST` file, queue, report, releases/apply,
releases/move, releases/plan, releases/prepare, releases/release, and
`ticket/<n>/act`, `change`, `comment`, `text` and `withdraw`); `header
x-industry-obeya`; `secret INDUSTRY_OBEYA_KEY`.

The arrivals: the same 28 routes under `/annex/obeya/`, and `header
x-industry-annex-key`.

Readers: tehas-obeya, which calls these routes with this header, reads its
key from this variable and checks it on the workshop's asks (tehas-obeya
#473; an Obeya release from before it cannot talk to this industry, and
the pin names the first that can, next section); the host's Caddy, whose
door lets Obeya's address reach `/annex/obeya/` alone; and each host that
runs Obeya, whose path is "Obeya from 2.0".

### `industry annex apply` takes the place of `industry obeya create`

The command that makes Obeya's container, or brings it up to date, is
`industry annex apply [NAME] --repo DIR --secrets DIR` (#2263, epic #2155
item 10): with `obeya`, Obeya's; with no name, every annex industry
knows. It does what `industry obeya create` did,
step for step, with the same flags and exits. A name the registry does
not hold exits 78 with the registry's sentence, `annex <name> is not an
annex industry knows; the registry holds obeya`. In 2.1 and 2.2 that came
before the settings were read; since 2.3 the settings may register an annex
(#3223), so any name but Obeya's is refused after they are read, and settings
that do not load are said instead. 2.0's `industry obeya create` and `industry obeya` are no command:
each exits 64 with the usage and runs nothing. On a host init set up,
`sudo industry annex apply [NAME]` runs it as root with millwright's
layer, as `obeya create` ran. The refusal of a missing
`[annex.obeya.release]` names the new verb: `is needed for annex apply
obeya`.

The pin of the pair moves to the first Obeya release with the annex door:
`industry::COMPATIBLE_OBEYA` is `v1.1.0-beta.1` (tehas-obeya#473; it
moves on to `v1.1.0-beta.2` in "The pin moves to Obeya v1.1.0-beta.2",
and to `v2.0.0-alpha.2` in "A refusal says its sentence in its title
alone", and to `v2.0.0-alpha.3` in "The pin moves to Obeya
v2.0.0-alpha.3"), and
`annex apply` stops any other `[annex.obeya.release] tag` with 78, naming
both versions, as `obeya create` did (#2115). The settings check's floor
is the same release: a tag below `v1.1.0-beta.1` is refused with 78 and
`[annex.obeya.release] tag "<tag>" is below v1.1.0-beta.1, the lowest
release of tehas-obeya industry 2.1 runs; set it to v1.1.0-beta.1 or
later`, which said `v1.0.0-alpha.1` and `industry 2.0` before.

The 4 departures: `command industry obeya`, `command industry obeya
create`, `flag industry obeya create --repo` and `flag industry obeya
create --secrets`. With them the departures file holds all 51 of #2263's
names.

The arrivals: `command industry annex`, `command industry annex apply`,
`flag industry annex apply --repo` and `flag industry annex apply
--secrets`.

Readers: the operators of each host that runs Obeya, who run `sudo
industry annex apply obeya` in step 7 of `deploy/README.md`, "Obeya from
2.0", and pin the release this industry names; the settings repository
of each such host, whose `[annex.obeya.release] tag` the check now holds
to that release; and the end-to-end repository, whose manifest records
the pair.

### An annex's routes ask its grants

Each route under an annex's door, `/annex/<name>/...`, asks a grant the
admin wrote for that annex in `[annex.<name>] grants` (#2271, epic #2155
item 5), once the key is taken and before anything else of the request is
read. A route the grants do not hold is refused with 403 and `The annex
holds no grant for this route.`, the same sentence for every annex. It is
listed as `obeya-sentence` in `api/surface-2.1.txt` and is compared as it
is, as the four sentences above are: it is the fifth row of their table,
kind `grant-refused`. An entry that writes no `grants`
holds none: its key reaches `GET /annex/<name>/serves` alone.

The grants, and the routes of Obeya's door each asks: `person` (`take`,
`who`, `signout`, and under a factory `skills` and `report`; every route
under a factory with a person's session asks it beside its own grant),
`tickets.read` (`tickets`, `activity`, `ticket/<n>`, its `entry/<id>`,
`debug` and `session`), `tickets.write` (a ticket's `act`, `comment`,
`withdraw`, `change` and `text`, and `file`), `queue.read` and
`queue.write` (`GET` and `POST queue`), `releases.read` (`GET releases`),
`releases.write` (`releases/plan`, `prepare`, `move`, `apply` and
`release`), `events` (the stream, per person) and `factory.read`.

`factory.read` is new and read only: with it, `GET` `tickets`,
`activity`, `queue` and `releases` under `f/<factory>/` are answered to
the annex as itself, with no `x-industry-session`, for a factory the annex
is on for, each with its own grant held too. No person's token is used.
A session header sent with them is a person's ask, which asks `person`.
`api/openapi.yaml` declares the annex key alone as a second way in on
those four.

`workshop_sync::obeya::grants` holds the table; `workshop-sync`'s
`every_route_under_the_annex_door_asks_its_grants` pins it whole against
the routes of `api/surface-2.1.txt`, so a route cannot be added under the
door without its grant. Readers: tehas-obeya, whose docs list the six
grants it asks (`person`, `tickets.read`, `tickets.write`,
`releases.read`, `releases.write`, `events`); and each host that runs
Obeya, which writes them in `[annex.obeya]` (`deploy/README.md`,
"Obeya").

### Each registered annex has a door of its own

An annex the settings register beside Obeya is answered under
`/annex/<name>/` (#3225): `POST take`, `GET serves`, `GET who` and `POST
signout`, with the bodies and answers Obeya's four have. It names itself in
`x-industry-annex` and carries its own key, `INDUSTRY_ANNEX_<NAME>_KEY`, in
`x-industry-annex-key`. The name in the path, the name in the header and the
key must be of one annex: every other pair, and a name nothing registers, is
refused with 401 and `The annex's key is missing or wrong.`, so the door does
not say which annexes there are. A path that is not plain (`..`, `%2f`) is
refused with 400 before any door, and that answer has `x-industry-apis` under
`/annex/obeya/` alone, so it does not say so either. Under `/annex/obeya/`
the 401 has Obeya's own sentence, with Obeya on or not. `who?factory=<f>` for
a factory the annex is not on for is 404 and `The annex is not on for that
factory.`
A person's one-use code and session are of the annex they were made for and
nothing at another's, and a sign-out on the landing site ends them all. The
person of a call is the one of its `x-industry-session` alone: an
`x-industry-login` and `x-industry-account` are not looked at under `/annex/<name>/`.

The factory routes, `/annex/<name>/f/<factory>/...`, are Obeya's alone
today: another annex's are 404 once its key, grants and session are taken.

A key that is missing, empty or readable by others shuts that annex's door
and no other, and the workshop starts and says why in its log. `industry
status` says it too, as of the workshop's last start: in `--json` that annex
has `door_fault`, which is left out while its door is open. When the
workshop's file on it can't be read, `door_fault` says that it is not known;
an annex registered since the last start has none yet. When that file can't be
written at a start, the workshop's log says so and `industry status` goes on
showing the reasons of the start before. A key
two annexes hold shuts doors as well: both stay shut, but never Obeya's.
Obeya's own rule stays: without its key the workshop does not start. Its
routes, answers and sentences are as they were.

The workshop reads three things of an annex when it starts and not again:
that it is registered, with its `url`, `grants` and key; which factories it is
on for; and whether its door is open. A change of one of them takes effect
when the workshop starts again, which `industry workshop create` sees to when
the settings the workshop starts with changed. Until then the door, the relay
and the view page go by the old ones. The tag an annex is pinned at is read at
each call, with no restart. For Obeya, the one annex industry runs today,
`industry annex apply` names each factory the running workshop does not serve
it for yet, and says to restart it.

The four routes are an API of their own, `door`, first at 2.0, beside
`obeya`, which keeps every route under `/annex/obeya/`: its record is
`api/versions/door/2.1.txt`, and `x-industry-apis`, `industry status --json`
and Obeya's `industry_apis` name it with the others. An annex names the
`door` version it needs in its release's declaration, and goes by a refusal's
status and the last word of its `type`, such as `key-refused`,
`grant-refused`, `sign-in` or `not-on`: the sentence in `title` is for people
and may change. Obeya's sentences, the grant's among them, stay as they are,
since released Obeyas compare them.

No host has such an annex yet: `industry settings check` refuses one until
industry can run it (#3224). Until then the four routes are in the record
and not in the public list of names or `api/openapi.yaml`.

### The surface has a 2.1 list and a departures file

`cargo xtask surface` writes `api/surface-2.1.txt`. `api/surface-2.0.txt`
is industry 2.0's list as v2.0.2 released it, and the stability test
holds it in three rules ("How the list is kept"). The departures file
lists #2263's names alone: `industry usage reconcile` (#2170), which 2.0.0
released, is on 2.1 as in 2.0. Readers: a pull request that adds or
removes a public name, which now runs the generator onto the 2.1 list.

### An upgrade hands the settings it cannot read to the new release

`industry upgrade` used to stop with nothing changed when the new
release's settings check passed on settings the running release could
not read (#2337). Now the running release hands the rest of the upgrade
to the new release's own program: the one it downloaded, checked against
its `.sha256` and its signature, and ran for the check. That program is
run as `industry upgrade --continue vX.Y.Z`, the version the host ran,
from the upgrade's work folder; it reads the settings itself and does
the rest as the running release would have: the skills repositories, the
rewrite, the swap, the units and the workshop. The new flag
`industry upgrade --continue` is on the 2.1 list, and every later release
keeps it, since the release before hands over with it. It is refused,
with nothing changed, from any program but the one an upgrade unpacked,
and with a version that is not one; it takes `--project` and neither
`--version` nor `--force`. The running release hands over the
`--project` it was given. The work folder is `/var/lib/industry-upgrade/release`,
root's and outside the `industry` user's home, with the settings copy for
the check beside it in `/var/lib/industry-upgrade/settings`; the program
runs from there, for the check and for the hand-over, only once the
program and every folder above it is root's, is not a link and is written
by nobody else. A hand-over ended at its 4 hour bound says the host may be
half swapped and how to finish: `sudo industry upgrade --version vX.Y.Z
--force` again, then `sudo industry doctor`. A new release whose check refuses the
settings, or whose signature does not hold, is not handed anything, as
before. When the handed-over upgrade fails its check, the old programs
go back as in any upgrade; the release put back cannot read the
settings, so its units do not come back, and the error says so and the
two ways out: put the settings back to what that release read and run
`sudo industry init --units-only`, or fix the cause and upgrade again.
Readers: operators, and the next release, whose upgrade from 2.1 needs
no hop for a settings rename.

### Root loads the settings and reads Obeya's release only from copies of its own

Root loads the settings, whose checkout is in the `industry` user's home
where that user can change it, and reads Obeya's release only from
folders of root's alone, but where this says otherwise. The settings: every command that acts on the settings loads
the checkout through one function of the host's layout. Run as root, it copies the checkout into a
folder of its own, `/var/lib/industry-upgrade/settings-read-<process>-<n>`
(the folder root's, mode 700), loads the copy, reads from it what the
command reads of a factory's folder (its `instance.env`, its models, the
files the workshop starts with, Obeya's release key), and takes it away
when the command is done. When a command loads as root, it first clears
the copies left by commands that were killed: only a copy with its own
lock file beside it, a lock no running command holds. The clearing never
takes a copy a running command holds, and leaves the copies an older
release left without a lock file. Run
as another user, it loads the checkout
itself, as before. So `init`, `init --units-only` (after every pull and
at the end of every upgrade), `upgrade`, `settings check`, `doctor`,
`github setup`, `github check`, `developer key`, every `factory` command,
`workshop create`, `annex apply` and every other
command that takes `--repo` load only root's copy when root runs them, but
the commands that edit the settings. Root still reads the checkout itself
where a command edits it, as before: `factory add`, `factory set`,
`pool set`, `plugin enable`, `plugin update` and `plugin disable` write the settings in the checkout they are given and load it
there before and after the edit (commands for a person's own checkout,
not the host's), and `factory upgrade --tag` writes the new tag into the
factory's `factory.toml` there the same way; and `workshop create` asks
git for the checkout's origin and the folder of the settings in it. `industry upgrade` copies the checkout into
`/var/lib/industry-upgrade/settings` and works out the rewrite from that
copy. Every copy follows no symbolic link and goes into no linked folder:
a link anywhere in the tree, the tree itself as a link, or a link in any
folder on the way to it from `/` that another than root can change (the
settings checkout, and the folders `settings_dir` names in it, among
them) is refused with `cannot copy the settings: <path> is a symbolic
link: the settings are copied without following one; put the file or the
folder itself in its place`, and anything that is neither a file nor a
folder with `<path> is neither a file nor a folder`. Each open follows no
link and waits on nothing, so a pipe or a device put in a file's place is
refused at once. A file with a second name is refused with `<path> has
more than one name (a hard link): ...`, and a copied file keeps no write
bit for others. A command run as root that needs the settings exits 78 on
a refused copy before it acts on them, as on any setting it cannot use;
`doctor` names it among its problems, and the upgrade stops with nothing
changed. The rewrite is written back into the checkout through the
folders as they are opened, each seen to be the one the copy read: a
folder or a file put in another's place since the copy stops it with
`<path> changed since it was copied; no file was written` (`a folder
above <path> changed since it was copied; no file was written` for a
folder on the way to the tree), and a link with the link's refusal. A
written-back file keeps the owner and the group of the file it replaces,
and its read and run bits and its owner's write bit, and no longer the
write bit of its group or of others. Run as root, `industry settings
check` makes its copy in `/var/lib/industry-upgrade`, root's, mode 700,
where it used the temporary folder; it exits 78 on a refused copy, and
`cargo xtask config-check` fails the instance. Obeya's release: `industry
annex apply` keeps it in `/var/lib/industry-obeya/<tag>`, root's, mode
700, where it used `/var/lib/industry/obeya/<tag>`, and right before it
installs the program it sees that the program and every folder above it
is root's, is not a link and is written by nobody else, and that its
bytes are the program of the tarball whose sum and signature it just
checked. Otherwise it stops before any container is touched, with
`Obeya <tag>: <path> <why>: root installs no program another user could
change or move` or `Obeya <tag>: <path>: not the program <file> holds, as
it was checked`. Readers: operators of a host whose settings checkout
holds a link, which now stops every command root runs on the settings;
the adopter action is in the CHANGELOG: the file or the folder itself in
place of a link, and what a link outside the repository names copied into
it and committed. And operators of a host that runs Obeya, whose next
`annex apply` downloads the release once more into the new folder; the
old one is no longer read.

### The pin moves to Obeya v1.1.0-beta.2

`industry::COMPATIBLE_OBEYA` is `v1.1.0-beta.2`, where it was
`v1.1.0-beta.1`: the same annex door, and the first Obeya whose
`memory = "vipune"` works. `annex apply` stops any other
`[annex.obeya.release] tag` with 78, naming both versions, as before, so a
host pinned to `v1.1.0-beta.1` sets `v1.1.0-beta.2` in the same change as
the upgrade. The settings check's floor stays `v1.1.0-beta.1`, and its
sentence is unchanged. With `memory = "vipune"`, the model is placed in
the container before Obeya starts (deploy/README.md, "Obeya"); `annex
apply` places it, with vipune, since "Obeya's container gets vipune and
its model" below. Readers: the operators of each host that runs Obeya;
the settings repository of each such host, whose tag moves with the
release; and the end-to-end repository, whose manifest records the pair.
(#2363)

### Obeya's container gets vipune and its model

With `[annex.obeya.plant] memory = "vipune"`, `annex apply obeya` installs
`vipune` 0.20.3 in the container `obeya` as
`/usr/local/bin/vipune`, with `libstdc++6`, the C++ runtime it is linked
with, and places the embedding model Obeya v1.1.0-beta.2 reads,
`BAAI/bge-small-en-v1.5` at the revision tehas-obeya's
`crates/obeya/tests/vipune-samples/MANIFEST` names, read only, under
`/var/lib/tehas-obeya/vipune-models/` as the Hugging Face hub lays it out,
its ref file holding the revision with no newline (#2364). With
`memory = "local"`, the default, it downloads and installs nothing of
vipune, and the apply is as it was. Turning `memory = "vipune"` on changes
Obeya's config, so the next `annex apply` places both. Before, a host that
set `memory = "vipune"` put both there by hand.

The vipune release and the model's revision are pinned in the program
(`service_containers::obeya::VIPUNE_PIN`), with the SHA-256 of vipune's
tarball for each architecture, of the program in it, and of each model
file. vipune's releases carry no signature, so these sums hold them, as
Obeya's key and `.sha256` hold Obeya's release. The files are kept in
root's folder of Obeya's releases, `/var/lib/industry-obeya/vipune-0.20.3/`
and `/var/lib/industry-obeya/vipune-model-<revision>/`, and seen to be
root's alone and to have their sums right before they are installed. The
host's `xz` unpacks the tarball. In the container, the program is checked
in place against its sum, and the model is checked with `sha256sum` in a
folder of root's before it is moved to where Obeya reads it; that folder
is removed at the start of every run. A placed model is kept only when a
`find`, run before any of it is read, sees all of it root's, written by no
group and no other user, and plain files and folders, and its files then
have their pinned sums. `VIPUNE_PIN`'s version, model, revision and model
sums are tested to be the vendored `versions.env`'s. `obeya::Pair`
gains `vipune`, the pin `create` is given; `provision`'s `Runner` gains
`fetch_pinned`, a GET that follows redirects to `https`, only for a file
checked against a pinned sum.

| Changed | Kind | Readers |
| --- | --- | --- |
| With `memory = "vipune"`, `annex apply obeya` downloads vipune's tarball from the release `v0.20.3` of `randomm/vipune` with no credential, and the model's two files from Hugging Face, each once while it is kept with its pinned sum, and installs both in the container. Such a host with no route to GitHub's release downloads or to `huggingface.co` cannot apply Obeya; a host with `memory = "local"` downloads nothing of them | behaviour | Operators of each host that runs Obeya with `memory = "vipune"`: the first `annex apply` after the upgrade downloads about 140 MB and applies again |
| New refusals of `annex apply obeya`, each `vipune 0.20.3: ` and then: `<file>: its SHA-256 is <hex>, not <hex>, the one industry pins: nothing of it is installed` (the tarball, `vipune-<arch>-unknown-linux-gnu/vipune in <tarball>`, or `BAAI/bge-small-en-v1.5 <path>`); `<tarball> holds no vipune-<arch>-unknown-linux-gnu/vipune`; `xz could not unpack <tarball>: ...`; `<url>: missing or refused (404 or 403)`; `<path> <why>: root installs nothing another user could change or move`; `no build is pinned for <arch>`. Each stops the run, with exit 1, before any container is touched; none can come with `memory = "local"` | refusal, message | Operators who run `annex apply obeya` with `memory = "vipune"` |
| The container's package step installs `libstdc++6` beside `ca-certificates`, and says `install the trusted roots and vipune's C++ runtime` | behaviour, message | Operators who read the run's lines |
| A placed model that is root's alone, written by no group and no other user, plain files and folders, and checks with its pinned sums is not placed again; anything else there is replaced. vipune and the model are part of the digest a second run compares, so with `memory = "vipune"` a run after this upgrade applies again once; with `memory = "local"` the digest is as before | behaviour | Operators of each host that runs Obeya |
| A host that put a `vipune` or a model there by hand: `annex apply` replaces the `vipune`, and the model unless it is root's alone and checks out | behaviour | Operators who set `memory = "vipune"` by hand after #2363 |

No `factory-api` item, public name or sample changes, so the end-to-end
tests are not affected.

### No factory may be named `sandbox`

`sandbox.<domain>` is the sandbox's front door (epic #1843), so the
factory name `sandbox` joins industry's own names, as `wizard` and
`obeya` are. The refusal is live in this release, whether or not
industry.toml has `[sandbox]`, though the sandbox's settings are building
("What is building").

| Changed | Kind | Readers |
| --- | --- | --- |
| The factory name `sandbox` | behaviour, now refused | Operators. A settings repository with a factory named `sandbox` is refused with 78 by the settings check and every command that loads the settings: move it to another name before the upgrade. (#1844) |

### A refusal says its sentence in its title alone

From 2.1 a refusal is the one error shape, an `application/problem+json`
problem (RFC 9457) with `type`, `title` and `status` (#2093). The `error`
member that said the sentence again beside the title, which 2.0 wrote and
Obeya's samples hold public from 2.0.0, is gone (#2187): on every
`/annex/obeya/*` route, on the workshop's and the wizard's other call
paths, and on the gateway's answer to a path that is no pool's `/v1`
path. The sentences are byte for byte as before, the four
`obeya-sentence`s among them, and no status changes. What is not a
refusal keeps its `error`: the data of a stream's events (`signed_out`,
and a refused answer's `{status, error}`), the 200 of `GET
/annex/obeya/f/<f>/releases` before any milestones read
(`releases.unread.json`) and of the Milestones view's read before it has
one; and the answers under a pool's `/v1` keep the shape model servers
use. The `obeya` and `gateway` APIs' 2.0 records lose the refusals'
`error` lines and are written again with their lock lines, before the
first release candidate (docs/specs/2026-12-01-ui-layer.md, section 11.2,
P6): the 17 `shape <sample> <status> .error string` lines of `obeya`
and the one `shape 404 application/problem+json .error string` of
`gateway`.

The pin moves with it: `industry::COMPATIBLE_OBEYA` is `v2.0.0-alpha.2`,
where it was `v1.1.0-beta.2`, the first release of tehas-annex-obeya that
reads industry's sentence from the problem's `title` alone
(tehas-annex-obeya#565). `annex apply` stops any other
`[annex.obeya.release] tag` with 78, naming both versions, as before, so
a host sets `v2.0.0-alpha.2` in the same change as the upgrade. The
settings check's floor stays `v1.1.0-beta.1`, and its sentence is
unchanged.

| Changed | Kind | Readers |
| --- | --- | --- |
| A refusal carries no `error`; its sentence is its `title` alone. A departure from "public from 2.0.0" for the `error` of Obeya's refusal samples, made for the exact pin `industry::COMPATIBLE_OBEYA` = `v2.0.0-alpha.2`, the first Obeya release that reads the `title` alone: the pair is exact, so no Obeya that reads `error` runs with this industry | answer shape, departure | Obeya at `v2.0.0-alpha.2`, which reads `title`; the wizard's, chat's, ticket's and Milestones pages, which ship with industry and read `title`; the wizard's workshop client, the mcp chat client, the workshop's queue subcommand, its refusal bridge and its filing compare, which read `title`. A program of its own that read a refusal's `error` reads `title` (#2187) |
| `industry::COMPATIBLE_OBEYA` is `v2.0.0-alpha.2`, where it was `v1.1.0-beta.2` | pin | Operators of each host that runs Obeya, and its settings repository, whose `[annex.obeya.release] tag` moves in the same change as the upgrade; the end-to-end repository, whose manifest records the pair (#2187) |

### `memory = "vipune"` is refused until an Obeya builds it

No Obeya release starts with `memory = "vipune"` yet: its configuration
check says the vipune memory is not built yet. Industry names no Obeya
release; what decides which one runs is the release's signed declaration
("Industry names no Obeya release" below). So `industry settings check`
and `annex apply obeya` refuse `[annex.obeya.plant] memory = "vipune"`
with 78, before anything is placed, with one sentence that names no
release: `industry.toml: [annex.obeya.plant] memory "vipune" is refused:
no Obeya release starts with it yet, and vipune waits on an Obeya that
builds it (tehas-app/tehas-annex-obeya#571); set memory = "local" or leave
it out`.
`memory = "local"`, and no `memory`, are as before; the value `vipune`
stays on the surface, since the settings still read it. With it refused,
what "Obeya's container gets vipune and its model" added goes: `annex
apply obeya` downloads and installs nothing of vipune or its model, the
container's package step installs `ca-certificates` alone and says
`install the trusted roots`, and that section's refusals cannot come.
`service_containers::obeya::VIPUNE_PIN` and its types go, `obeya::Pair`
loses `vipune`, and `provision`'s `Runner` loses `fetch_pinned`. A
container a run placed vipune or its model in keeps them, and nothing runs
them. vipune waits on an Obeya that builds it
(tehas-app/tehas-annex-obeya#571). (#2479)

| Changed | Kind | Readers |
| --- | --- | --- |
| `[annex.obeya.plant] memory = "vipune"` is refused with 78 by `industry settings check` and `annex apply obeya`, before anything is placed, with the sentence above | refusal, message | Operators and settings repository authors who set it: set `memory = "local"` or leave it out. `industry upgrade` asks the new release's check, so it stops on such a tree with nothing changed |
| `annex apply obeya` downloads and installs nothing of vipune or its model; the package step installs `ca-certificates` alone and says `install the trusted roots` | behaviour, message | Operators of each host that runs Obeya. With `memory = "local"` the digest is as before, so no host applies Obeya again for this |

### The pin moves to Obeya v2.0.0-alpha.3

`industry::COMPATIBLE_OBEYA` is `v2.0.0-alpha.3`, where it was
`v2.0.0-alpha.2`: the first release of tehas-annex-obeya that reads the
millwright's ask beside the `title` of a comment's 409. When a comment
meets the millwright's open ask, industry answers 409 with a problem whose
`title` is the sentence and the ask beside it; `v2.0.0-alpha.2` read that
ask only when an `error` came with it, and since "A refusal says its
sentence in its title alone" none does, so a person saw a plain refusal in
place of the millwright's question. `v2.0.0-alpha.3` reads the ask beside
the title, and the question shows again (tehas-annex-obeya#578). The
departure in "A refusal says its sentence in its title alone" holds for
this exact pin: `v2.0.0-alpha.3` reads a refusal's `title` alone, as
`v2.0.0-alpha.2` did, so no Obeya that reads `error` runs with this
industry. `annex apply` stops any other `[annex.obeya.release] tag` with
78, naming both versions, as before, so a host sets `v2.0.0-alpha.3` in
the same change as the upgrade. The settings check's floor stays
`v1.1.0-beta.1`, and its sentence is unchanged.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry::COMPATIBLE_OBEYA` is `v2.0.0-alpha.3`, where it was `v2.0.0-alpha.2` | pin | Operators of each host that runs Obeya, and its settings repository, whose `[annex.obeya.release] tag` moves in the same change as the upgrade; the end-to-end repository, whose manifest records the pair |
| The departure from "public from 2.0.0" for the `error` of Obeya's refusal samples is made for the exact pin `industry::COMPATIBLE_OBEYA` = `v2.0.0-alpha.3`, which reads a refusal's `title` alone and reads the comment's 409 ask beside it; `v2.0.0-alpha.2` did not read that ask without an `error` | answer shape, departure | Obeya at `v2.0.0-alpha.3`, which reads `title` and the ask beside it; the other readers of "A refusal says its sentence in its title alone" are as there |

### Industry names no Obeya release

The pin is retired: `industry::COMPATIBLE_OBEYA` goes, with the 78 on a
`[annex.obeya.release] tag` other than it, and its name joins
`retired.names` (#2105, docs/specs/2026-12-01-ui-layer.md, section 11.4).
Each Obeya release carries a declaration of the industry APIs and versions
it needs, `tehas-obeya-<tag>-requires.json`, signed with Obeya's key beside
its tarball. `annex apply` downloads it with the tarball, checks its
signature with the same key, and refuses with 78, before any machine, a
release whose declaration does not fit the APIs industry serves, naming
the API and both versions. A release that carries no declaration is
refused with 78. The settings check's floor stays `v1.1.0-beta.1`, and its
sentence is unchanged.

The departure from "public from 2.0.0" for the `error` of Obeya's refusal
samples, made for an exact pin, still holds without one: every release
that carries a declaration is `v2.0.0-alpha.4` or later and reads a
refusal's `title` alone.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry::COMPATIBLE_OBEYA` and the 78 on another tag go; `annex apply` reads the release's signed declaration and refuses with 78 a release whose declaration does not fit the APIs industry serves, naming the API and both versions | pin retired, refusal | Operators of each host that runs Obeya, and its settings repository, whose `[annex.obeya.release] tag` names a release whose declaration fits; the end-to-end repository, whose manifest records the sets tested together |
| A release without `tehas-obeya-<tag>-requires.json` is refused with 78 | refusal | Operators and settings repositories that name an Obeya release from before the declaration: every release up to `v2.0.0-alpha.3` carries none |
| `config.json` gains `industry_apis`, the APIs industry serves and their versions, in the served table's order; `industry_version` is still written | key added | Obeya on each host, which finds there the APIs this industry serves |

### No factory may be named `<annex>-view`

`<annex>-view.<suffix>` is each annex's view site, where the workshop
serves the annex's embedded plugin files (#2528), so the factory name
`<annex>-view` of every annex of the registry, `obeya-view` today, joins
industry's own names, as `sandbox` did. The refusal is live in this
release, though the view site stays building ("What is building"), with
the sentence every other own name is refused with:
`obeya-view.<domain> is industry's own name; pick another project name`.
Another name of the same shape, such as `acme-view`, is a factory's to
take.

| Changed | Kind | Readers |
| --- | --- | --- |
| The factory name `<annex>-view` for each annex of the registry (`obeya-view`) | behaviour, now refused | Operators. A settings repository with a factory named `obeya-view` is refused with 78 by the settings check and every command that loads the settings: move it to another name before the upgrade. (#2528) |

### industry status lists each annex's embedded plugins

`industry status` prints, beside each annex's release, the plugins that
release embeds by name (with `--json`, each also with the digest of its
package), in the order of the kept vouched set of the release the
settings pin. The digest is that
set's own, never recomputed, and `delivered` is false for all of them
until a release says what the factories have been given (#2527 A4 will).
An embedded plugin comes with its annex's release and has no setting of
its own: a `[[plugin]]` entry that names one is refused with 78, with
`<name> comes with annex <a>; it has no entry of its own`. `annex apply`
refuses it against the set that run vouches for, before the set is
written and before any machine, so a refused run keeps no set, on a
fresh host, for a new pin and when run again alike; `industry settings
check`, which holds no release package, refuses it against the kept set.
A kept set that is there and does not read is said by name; the status
lists no plugins for that annex and gives the fault beside it,
`plugins_fault` in `--json`. `industry settings check` (and so `industry
upgrade`'s check) and `annex apply` refuse such a set with 78, naming
the annex and the fault, only when the `[[plugin]]` list has an entry,
which a set that does not read cannot rule out; with no entry the check
passes and the fault stays in the status (#2527 A3).

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry status --json` gains `plugins` on each annex: each plugin's `name`, its `digest` as the kept vouched set carries it, and `delivered`, false for all of them today; and `plugins_fault`, why the kept set does not read, null while it reads or there is none; the text status says them after the release | key added | The workshop and the millwright, readers of the view; `testing::check`, which holds the shape against `api/status.schema.json` |
| A `[[plugin]]` entry naming a plugin a registered annex's pinned release embeds is refused with 78 with `<name> comes with annex <a>; it has no entry of its own`: by `annex apply` against the set it vouches for, before that set is written and before any machine, and by `industry settings check` against the kept set; a kept set that does not read is said with its named fault, and refuses with 78 only when the list has an entry it cannot rule out, so a list with no entry passes the check | refusal, message | Operators and settings repository authors who list a plugin: an embedded plugin has no entry of its own |

### Obeya's tarball carries its embedded plugins under `plugin/`

2.0's entry "Obeya's release is checked against its `.sha256`, and holds
its program alone" is history: it required the tarball to hold exactly one
entry, the program. From 2.1 the unpack of `annex apply` takes the program
once, as a regular file at the path `tehas-obeya` of at most 256 MiB, and
besides it only regular files and folders under `plugin/`, within their caps
(at most 1024 entries and 64 MiB of bytes there in all), and nothing else;
each folder directly under `plugin/` is a plugin folder with its manifest
and its index, the index naming every other file of the folder with the
digest of its bytes (#2531).
Obeya ships its room plugin there from its `v2.0.0-rc.3`, and `annex apply`
keeps the vouched set the checked package earns beside the release; the
deploy guide's "Obeya" says the same, and a trimmed copy of the rc.4
tarball, the real `plugin/` with a stub program, is the recorded sample of
the test that reads it (#2584).

| Changed | Kind | Readers |
| --- | --- | --- |
| An Obeya release tarball may carry the annex's embedded plugins under `plugin/`, within the unpack's caps, where 2.0 refused any entry besides the program; anything else outside `plugin/`, and a plugin folder whose manifest or index does not agree, is still refused | behaviour, refusal | Operators of hosts that run Obeya, and tehas-annex-obeya's pack script, the other side of the format (#2531) |

### The ticket wizard is removed

The ticket wizard is an abandoned feature: Obeya is to file tickets with
its own chat once its room has its data (#2586), through the workshop's person acts and not the wizard's routes,
and holds its own per person limits in `[annex.obeya.limits]`. Industry
2.1 removes the wizard and its whole surface (#2745), the one exception
to the add only rule its issue names; the rest of the 2.x surface stays
add only. Each removed name has its line in
`api/surface-2.1-departures.txt`.

The 28 departures: `command industry wizard` and `command industry wizard
create`, with `flag industry wizard create --repo` and `--secrets`;
`bridge-menu-item ticket`, the "New ticket" item of the host bridge's
menu; `header x-industry-wizard`; `route GET /wizard/serves` and `GET
/wizard/who`, and `POST /wizard/change`, `file`, `take`, `token` and
`withdraw`; `secret INDUSTRY_WIZARD_KEY`; `section industry.toml
[wizard]` and `[wizard.limits]`, with `setting industry.toml [wizard]
listen`, `model`, `pool` and `url` and the six of `[wizard.limits]`
(`drafts_per_person`, `filed_per_person_per_day`,
`messages_per_10_minutes`, `messages_per_draft`, `tokens_per_draft`,
`tokens_per_factory_per_day`); and `setting industry.toml [workshop]
wizard` and `setting factory.toml [workshop] wizard`. No limit takes the
place of `[wizard.limits]`. The shell's bar draws no "New ticket" any more, and the ticket page has
no frame form and no Withdraw or "Change it" of its own: all three were
the wizard's. The bar's item keeps its number, 700 `new-ticket`, held and
never drawn, since the `view-list` 2.0 record holds it and a removal
would move that API's major; it is deprecated, for removal with the
record's next major or in v3.0.

Two leftovers stay, each deprecated, for removal in v3.0:

- `industry wizard create`, with any arguments, answers `wizard create:
  the ticket wizard was removed in industry 2.1, and there is nothing to
  create; file tickets as issues of the product repository (deploy/README.md,
  "The ticket wizard from 2.0")` and exits 1. `industry wizard` alone is no command: 64 with the
  usage.
- A 2.0 `[wizard]`, `[wizard.limits]` or `[workshop] wizard` (in
  industry.toml or a factory.toml) loads ignored, nothing in it checked,
  with one note each: `industry.toml: [wizard] is ignored, since 2.1 has
  no ticket wizard; take it out of the settings repository once no host
  that shares it runs industry 2.0.x`. So a host upgraded from 2.0 starts
  with its settings repository as it was.

The factory name `wizard` stays refused, as `concierge` is, while a host
upgraded from 2.0 may still hold the wizard's container; it is deprecated
with the leftovers. The bridge address the wizard had stays held, so
Obeya's does not move. A release of 2.1 still carries an
`industry-wizard`, a stub that says the wizard is gone and exits 1, since
the upgrade of 2.0 installs that name from the release (#2868). No host
keeps it: the `init --units-only` of an upgrade takes
`/usr/local/bin/industry-wizard` away, and its `.prev` goes with the first
`init --units-only` after the upgrade, as a rollback needs it until then.

| Changed | Kind | Readers |
| --- | --- | --- |
| The wizard's command, flags, routes, header, key variable, settings and menu item, removed | `command`, `flag`, `route`, `header`, `secret`, `section`, `setting`, `bridge-menu-item` | Operators of a host that ran the wizard, whose path is `deploy/README.md`, "The ticket wizard from 2.0": take `[wizard]` and `wizard` out of the settings repository, unset `INDUSTRY_WIZARD_KEY` by hand, and stop and delete the `wizard` container. `industry-wizard` of a 2.0 release, the one caller of the routes and the header, which a 2.1 workshop answers as it answers any path it does not serve. tehas's dashboards, which draw the bridge's menu: the "New ticket" item is not offered |
| `industry wizard create` answers that the wizard was removed and exits 1 | behaviour, deprecated | Operators and scripts of a 2.0 host |
| A 2.0 `[wizard]`, `[wizard.limits]` or `[workshop] wizard` loads ignored with a note | behaviour, deprecated | Settings repository authors and `industry settings check` |

### The doctor and the gateway name a secret that is not there

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry doctor` names a secret that is not set, with the command that sets it, and exits 1: the App's key, the sign-in client's ID and secret with `[workshop]`, each model server's `token_env`, `INDUSTRY_WAREHOUSE_ARCHIVE_KEY` with `[warehouse]` (up to 2.3), and `INDUSTRY_FACTORY_APP_KEY` in the layer of a factory with an App of its own. A layer of the secrets that it cannot decrypt, `millwright.env` and each factory's among them, is told as that and exits 1 too. Before, it passed all of this | behaviour, log line | Operators. The check that `industry init` and `industry upgrade` end with says the same lines and does not fail on them. No line holds a value (tehas-app/tehas-industry#3112) |
| A gateway that is given no `industry.env`, or one that lacks a secret it cannot start without, still stops with 78, and now names each secret it wants from a person with the command that sets it. A file that does not read is told as that alone. What it says of a file that is not there or does not read begins with `the gateway's secrets: `, where it began with the path of the settings | log line | Operators reading the gateway's journal. No line holds a value (tehas-app/tehas-industry#3112) |
| A caller of the gateway whose key is missing, empty, holds a space or is shorter than 32 characters no longer stops the gateway with 78: a factory (`INDUSTRY_GATEWAY_KEY_<PROJECT>`), millwright, the workshop and Obeya, which share a key, or a person. The gateway starts, serves the others, answers that caller's model calls with `401`, and its log names the caller and the variable at the start. A key that two callers hold, and a model server's token that is not set, still stop it with 78. `industry doctor` names the factory, or millwright and the workshop, with the variable, the commands that make a new key and those that give it to who uses it (for a factory that runs, with its drain before and its undrain after; for the shared key `workshop create`, and `annex apply obeya` where the settings have Obeya), and exits 1; the check that `industry init` and `industry upgrade` end with says the same lines and does not fail on them. A person's key is said by both and fails neither | behaviour, log line | Operators, and scripts that read the doctor's exit status. No line holds a value (tehas-app/tehas-industry#3318) |
| Callers of the gateway that have one key between them no longer stop it with 78. The gateway starts, refuses each of them with the `401` of an unknown key, the shared key of millwright, the workshop and Obeya among them, serves the others, and its log names each with the others at the start. `industry doctor` names each with the others, the variables and the commands that give each of them a new key, and exits 1 where a factory or the shared key is among them; people alone are said and fail nothing. The check that `industry init` and `industry upgrade` end with says the same lines and does not fail on them. A factory with models of its own is no caller | behaviour, log line | Operators, and scripts that watch for the gateway's 78 or read the doctor's exit status. No line holds a value (tehas-app/tehas-industry#3363) |
| A line of a secrets file that the grammar refuses is told as `line <N>: <why>`, with none of its text: what stands before its `=` may be a part of a value. The line had another form before | log line | Operators, and readers of what `industry settings check`, `industry factory create`, `industry factory upgrade` and the gateway say (tehas-app/tehas-industry#3112) |
| `industry secrets list` names no line that the grammar refuses, nor one that may be a value with no name (on the raw line: a name followed by `==` or `=#`, or by `=` and then nothing but more `=`, blanks or a comment, unless the name is written as programs name their variables; a value in quotes keeps the line listed): it tells the first as `<layer>: line <N>: <why>` and the second as `note: <layer>: line <N>: <why>`, on standard error, and exits 0. Such a line stood on standard output before. A name in upper case with a `_`, one that ends in `_proxy`, and one with an empty value in quotes are listed | behaviour, log line | Operators, and scripts that read the list (tehas-app/tehas-industry#3112) |
| `industry settings check` and `industry doctor` say a line that may be a value with no name (on the raw line: a name followed by `==` or `=#`, or by `=` and then nothing but more `=`, blanks or a comment, unless the name is written as programs name their variables; a value in quotes keeps the line listed) by its layer and number, with `note: ` in front: it may be a value with no name. The note says that the line stays in use, for `industry.env` that it goes on to every factory, and what can be done. The exit status is as it was. Nothing is said of a line that the list names | log line | Operators (tehas-app/tehas-industry#3112) |
| `industry secrets unset --line <N> [--factory <project>]` takes out one line that `industry secrets list` tells by its number, and says the number alone. The number of any other line is refused with 1, and `--line` beside a name, twice, or with no number with 64. The readers restart and the previous layer is kept as for a name | `flag` | Operators. `flag industry secrets unset --line` joins `api/surface-2.2.txt` (tehas-app/tehas-industry#3112) |
| `industry secrets unset <NAME>...` from `industry.env` or `millwright.env` also takes the workshop's copies of each named secret out of its container, for one of the app's secrets under both of its names, and exits 1 with what may still be held when it cannot. For names the layer does not set it takes away the copies an earlier unset left there: 0 when it found one of every name, and 1 with "is not set" as before when there is none, when the workshop's other layer sets the name, or when the name is no secret of the workshop's | behaviour | Operators, and scripts that read the exit status (tehas-app/tehas-industry#3202) |

### A release press names the version its page showed

| Changed | Kind | Readers |
| --- | --- | --- |
| `POST /annex/obeya/f/<f>/releases/prepare` and `releases/release` take a field `version` beside `kind`, the full form of the offer (`2.3.0`). When another version is next, or waits to be released, nothing is written and the answer is `409` with `The page showed 2.3.0, but the next release is 2.4.0. Load the page again.` or `The page showed 2.3.0, but 2.4.0 waits to be released. Load the page again.` A press refused for another reason first (a bump that waits already, open tickets, nothing prepared) keeps that reason's sentence, also `409`. A `version` that is not three numbers, `2.3` or `null` among them, is `400` with `The version has three numbers, as in 2.3.0.` Without the field a press is answered as before | field added, refusal | Obeya, which may send it from 2.2.3 on; an older industry does not look at the field |

### An interrupt ends the work of a factory command, and one create or upgrade runs at a time

| Changed | Kind | Readers |
| --- | --- | --- |
| Ctrl-C, or SIGTERM to the command, ends the work of `sudo industry factory <command>` (all nine: `create`, `adopt`, `upgrade`, `drain`, `undrain`, `start`, `stop`, `destroy`, `archive`), and the command waits for that end, at most 15 minutes. Before, only the command ended and its work ran on. It says `interrupted: its work is asked to end, ...`, then one line on how that came out, and exits 1: `the run was stopped by a signal before its end`, `the run was asked to end but did not end in order`, `its work is still ending in <unit>` (after a second Ctrl-C or SIGTERM, which ends only the wait) or `its work goes on in <unit>` (it could not be asked to end). Work that ends by itself before it can be asked keeps its own status, and the one line is not said. `create` and `upgrade` begin no further step, and put back or finish what must not stay half done; the other seven are cut where they stand, and the line says so, for `drain` and `stop` with the commands that let the factory go on. SIGHUP, a lost terminal, still ends the command alone. With `--repo` there is no unit: `create` and `upgrade` begin no further step at either signal and exit 1, the others end by the signal as before. The unit has a name now, `industry-factory-<command>-<project>-<pid>.service` | behaviour, exit status, log line | Operators, and scripts that send a signal to a factory command or read its status (tehas-app/tehas-industry#3322) |
| A second `factory create` or `factory upgrade` of one factory, while either of them works on it, exits 75 and changes nothing: `<project>: another create or upgrade of it runs in <unit>: this one changed nothing`, or `runs, its unit not known (...)` where the first has not named it. An argument it cannot use, settings that do not load and a factory they do not name are refused before that, with 64 or 78 as ever; what is refused later, as a release industry does not support, gives 75 while the first runs. The lock is `/run/industry-factory/<project>.lock`, free when the first ends in any way; `factory drain` and `factory undrain` take it too ("What 2.3.1 changes"), and so do, for a moment, `secrets renew` and an `init` that makes a factory's MCP key; no other command does. A create or upgrade whose factory comes into the settings only while the command begins may end with 1 and `the settings changed as the command began: run it again`. With `--repo` and a user other than root there is no lock until root has made that file since the last boot. | behaviour, exit status, log line | Operators, and scripts that start creates and upgrades (tehas-app/tehas-industry#3322) |
| `factory create` writes its start and its end to the journal under the tag `industry-factory`, as `drain`, `undrain` and `upgrade` do: `factory create <project>: started`, then `factory create <project>: <its last line>` or `factory create <project>: stopped: <why>` | log line | Operators reading `journalctl -t industry-factory` (tehas-app/tehas-industry#3322) |

### The chat writes no text on a public repository beside a private one

| Changed | Kind | Readers |
| --- | --- | --- |
| Where a public repository and a private one share the workshop, the chat's sessions open, edit, comment on and close nothing on the public one, and the gateway answers such a request with `403` and `scope`. Projects, backlogs and components all count. Obeya's own repository is held as any other where a session writes to it, and does not count as a private one beside the others. Reads go, and so do the labels of tehas's and industry's own. A factory's runs and a signed-in person's presses are not held | refusal | The workshop's chat, and its owner |
| `industry-millwright comment`, `open`, `edit` and `close`, `file-issue new` and `comment`, and `release take`, `drop`, `tick` and `shipped` exit 76 where that refusal is met, and print what the person is to be given: why, where it goes, and the text whole, with a new title where there is one. A finding filed with `security` comes with where to report it, and not as an issue to open. The verbs are told that a write was refused and not why: 76 is given where the repository then says that it is public and not archived, so a refusal of GitHub's own for one write there gives it too. Any other write that is refused exits 1, and its line ends in `; nothing was written`, but for `open`, whose line does not say it. `titles` writes `left` for an old title prefix that a public repository does not let off, and `failed` for any other write that is refused | exit status, output | The millwright's agent |
| The chat's sessions change and delete no comment, and write none on code, on any repository and whatever `public_text` says. Under the scope `agent` the gateway answers every request but `GET` and `HEAD` on `issues/comments/`, `comments/`, `commits/<ref>/comments`, `pulls/comments/`, `pulls/<n>/comments` and `pulls/<n>/reviews`, and on what is below them, with `403` and `scope`. They write new comments on issues and pull requests (`POST issues/<n>/comments`) | refusal | The workshop's chat. No verb of the millwright sends such a request |
| `[workshop] public_text`, `true` or `false`, `false` by default. `true` lets the chat write text on a public repository. A release before 2.2.3 refuses the line: `industry upgrade --version` to one names it and changes nothing | setting | Operators. `setting industry.toml [workshop] public_text` joins `api/surface-2.2.txt` |
| `industry doctor` and `industry workshop create` say when public and private repositories share the workshop, which they are, and what the chat does not do there; that `public_text` is true, while it is; and which repository did not answer, all of them asked within 20 s. The exit status is as it was | log line | Operators |
| A chat's session is shown the settings of the factories that `[workshop] factories` names, and of no other, in `/var/lib/industry-workshop-agent/settings`. One added to the list is shown after the next `industry workshop create` | behaviour | The workshop's chat |

## Changed in 2.3

What industry 2.3 changes in this contract, with the readers of each
change. A name that leaves 2.2's list has its line in
`api/surface-2.3-departures.txt` and is listed here.

### Remanufacture is removed

Remanufacture leaves industry and is to come back as a plugin before 3.0
(tehas-app/tehas-industry#658). Industry 2.3 removes it with its whole
surface (tehas-app/tehas-industry#3127), an exception to the add only rule
by the owner's decision of 2026-12-20, as the ticket wizard was in 2.1; the
rest of the 2.x surface stays add only. The skill
`millwright-remanufacture`, which was never on the list, goes with it:
`industry workshop create`, which an upgrade runs, takes the one an earlier
release put there out of the workshop's container.

The 13 departures: `command industry remanufacture`, `command industry
remanufacture count` and `command industry remanufacture sent`; `flag
industry remanufacture count --clone`, `--json`, `--repo` and `--state`,
and `flag industry remanufacture sent --clone`, `--repo` and `--state`;
`exit industry 3`, which `sent` alone ended with; and `section factory.toml
[remanufacture]` with `setting factory.toml [remanufacture] depth`.

Two leftovers stay, each deprecated, for removal in v3.0:

- `industry remanufacture`, with any words or none, answers
  `remanufacture: removed in industry 2.3, and nothing was read or written;
  it is to come back as a plugin (docs/contract.md, "Remanufacture is
  removed")` and exits 1. It is not in the usage text.
- A `[remanufacture]` in a `factory.toml` loads ignored, nothing in it
  checked, so a `depth` that 2.2 refused is no error any more. Its note:
  `factories/<project>/factory.toml: [remanufacture] is ignored, since 2.3
  has no remanufacture; take it out of the settings repository once no host
  that shares it runs industry 2.2.x`.

The record of what was sent stays on the host. `remanufacture sent` wrote
one file per factory, `remanufacture-<project>.json`, in the directory its
`--state` named. The skill gave it the millwright's state directory, which
is `/var/lib/industry/state/millwright` on a host that `industry init` set
up. No command of 2.3 reads, moves or deletes it, so the plugin can read
what was sent before.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry remanufacture count` and `sent`, their flags, the exit status 3 and `[remanufacture] depth`, removed | `command`, `flag`, `exit`, `section`, `setting` | The `millwright-remanufacture` skill, which ran both commands and goes with them; operators and scripts that ran them; settings repository authors |
| `industry remanufacture`, with any words, answers that it was removed and exits 1 | behaviour, deprecated | Operators and scripts of a host that ran 2.2 or before |
| A `[remanufacture]` in a `factory.toml` loads ignored with a note | behaviour, deprecated | Settings repository authors, `industry settings check` and `cargo xtask config-check` |
| `remanufacture-<project>.json` is left where it is | state | The plugin that takes remanufacture's place, and operators who clean up a host by hand |

### The achievements panel is removed

The owner dropped the achievements panel on 2026-12-20
(tehas-app/tehas-industry#3128). It is not moved to a plugin. No name of
the public surface goes: the pages, `/factory/<name>/*` and the gate's own
words are internal ("What is internal"). Every field of `usage --json`
stays, `by_issue` and `issue` among them: the workshop's queue shows the
tokens of the work that is going on from `by_issue`.

| Changed | Kind | Readers |
| --- | --- | --- |
| The landing page and a factory's page draw no Achievements panel, and the landing page's menu has no item for it | page | People |
| `/factory/<name>/usage.json` answers `panel` alone, without `achievements` | page | The page's own script, which swaps the token panel in with or without the key |
| The workshop reads no closed tickets every 600 s, so the adapter's caller `workshop.achievements` is in no meter row any more | behaviour | Operators who read the meter |
| The gate refuses `factory history <project>` with 77, and its help does not name it. `factory history <project> --issue <n>` stays | behaviour, exit status | The workshop's achievements read was its one caller; industry and the workshop ship together. A workshop of 2.2 that still runs shows one failed read of the achievements per factory, again every ten minutes, until its container is up to date |
| The workshop no longer says at its start that achievements history is off without `[archive]` | log line | Operators |
| `lines.jsonl`, `lines.cursor` and `history.lock` under `<archive>/history/<project>/` are left where they are | state | Operators who clean up a host by hand: `deploy/README.md` says which files are the archive's own |

No `factory-api` item changes, so the end-to-end tests are not affected.

### The chat about a ticket is removed

The chat with the assistant on a ticket's page leaves industry
(tehas-app/tehas-industry#3129), and nothing takes its place on that page: a
person talks about a ticket with Obeya. On a factory Obeya is not on for,
nobody answers questions about a ticket. The box that writes to the logbook
stays on the page, as a comment on GitHub in the person's name, and so do the
presses, the history and the logbook. The chat with a factory's millwright,
beside its queue, is another chat and stays.

One name leaves the public surface: `setting industry.toml [workshop]
vision_model`, the model that read images for the assistant. A file that has
it loads, whatever it holds, with the note `industry.toml: [workshop]
vision_model is ignored, since 2.3 has no chat about a ticket; take it out of
the settings repository once no host that shares it runs industry 2.2.x`.
That note is deprecated, for removal in v3.0.

What people wrote in the chat stays in the workshop's store and is shown to
nobody. No command reads or deletes it.

Obeya's answers keep their shape. In a ticket's view `chat` holds rows of the
kinds `press` and `line` alone, and `assistant` is always
`{"on": false, "thinking": false}`. Three sentences of `progress` change,
since they sent people to the chat:

| Sentence before | Sentence now | Samples |
| --- | --- | --- |
| `The plan has one open question, in the chat below.` | `The plan has one open question. Answer it.` | none |
| `The factory asks a question, in the chat below.` | `The factory asks a question. Answer it.` | `act.answer.recorded.json`, `act.answer.words.json`, `act.reply.json` |
| `Waits on a person:` with ` retry or change it from the chat` | `Waits on a person:` with ` retry or change it` | `ticket.json`, `ticket.stopped.json` |

| Changed | Kind | Readers |
| --- | --- | --- |
| `[workshop] vision_model` loads ignored with a note | `setting`, behaviour | Settings repository authors, `industry settings check` and `cargo xtask config-check` |
| `POST` of a ticket's `say` answers 404, on the landing site, the chat's site and a factory's host site | page | The ticket page's own script |
| A ticket's `chat` holds presses and history alone, and `assistant.on` is always false | field's content | Obeya, and the ticket page |
| The three sentences above, and the refusal of a withdrawal while the ticket is worked on, which ends "Hold it instead." | words | People |
| "Add to logbook" takes the text and a key of the press. The same press sent again posts nothing twice and answers as the first did. When no word came of the first press, as when the workshop stopped in the middle of it or the code host's answer was lost, that holds for 30 minutes from it; after that the same press posts the comment again, also when the first one is on the ticket. The answer is the whole view, and once the comment is posted no answer says that it was not | page | The ticket page's own script |
| A press whose comment got an answer from the code host that does not read: the comment may be there, so the same press sent again within 30 minutes looks for it first and posts it only when it is not. One such press is kept for each person and ticket: another of theirs that is half done takes its place, and the first press then writes its comment a second time. Before, a hold, a close and every other press but a withdrawal wrote its comment again, and a repeat of Obeya's `key` was 409 until its claim aged out | behaviour | People on the ticket page and in Obeya |
| The stream of `/annex/obeya/f/<f>/events` sends no `chat` hint any more. It told a person's page to read their own chat about a ticket again, and nothing can cause it now. The other hints stay | stream hint, removed | Obeya, whose sample `events.sse` never had it |
| A press names its person in the header `x-industry-login`, and any other request of a page, its live stream among them, may name them there, and the number of their account in `x-industry-account`. When that is not who is signed in, whatever the letters' case of the login, the answer is 409 and nothing is done; where the request names no number, or an empty one, the login alone decides, and a number is refused too where the sign-in has none; that answer carries `x-industry-other-person: true`, and no other answer does, not one that an annex gave with that header either; under `/relay/` it carries `x-industry-relay: refused` as well. A press without the header is answered 400 and nothing is done, and so is one with the own login twice; any other request without it is taken as before. A call under `/annex/`, whose person is in the annex's session, is not compared. It is no sign-in, and it goes on to no annex | `header`, added | The Interface's pages |
| A press of a page's route that does not say whose page it is from is refused, since 2.3.0: 400, `This press does not say whose page it is from, so nothing was posted. Load the page again.` Before, it was made as the person signed in. A program that presses with a person's session sends `x-industry-login` with that person's login. The steps of a sign-in and sign out, and a sender's message, which has a key and no person, need no such header | status | Whoever wrote a program that presses with a person's session |
| `industry-workshop serve --relay` is still taken and held to its shape, and nothing reads it | behaviour | `industry workshop create`, whose unit names it no more |
| The workshop's container gets no `tesseract-ocr`. An installed one is left | host | Operators |

No `factory-api` item changes: `ChatHost::Assistant` and `Shaping` stay, and
so does `--chat assistant` of the gate's `plugin-skills`. Three things beside
the chat stay as they were: the annex's `POST /annex/<annex>/f/<f>/file` with
the grant `tickets.write`, a gateway that sends a message with an image on
unchanged, and `image` in the `input` of a model in `models.json`.

### The queue command asks on a socket of its own

The workshop takes a socket from systemd for each factory, by the descriptor
name `mill-<id>`, beside the program's `ui` (tehas-app/tehas-interface#115).
Its unit names the factories in `INDUSTRY_WORKSHOP_MILLS`, and the `<id>` is
that of the factory's user (below). Such a socket answers that user alone, by
the uid the kernel gives, and has one thing: that factory's queue, read or
moved as the millwright by the same functions, with the same refusals and the
same words in the chat as before. Any other factory's is answered 404, as a
name that no factory has.

A third, `annex`, is port 811 of the workshop's container. It answers a caller
from the bridge's address, the one of `[gateway] listen`, and root in the
container, and nobody else, and has the routes of the annexes under `/annex/`
on the landing site and the senders' `/api/<factory>/messages` on the chat's
site, with the same keys and the same answers as before. Every answer to a call
it has read names the versions in `x-industry-apis`. An annex may have 512
connections open there, of which 384 may be event streams, and all the annexes
1024. A sender may have 8 calls open, and all the senders 16: its connection is
closed after each answer. A call over that is answered 503. Where the workshop
may open fewer than 4096 files the annexes' numbers are smaller, and its log
says them. A body of which nothing comes for 30 seconds ends its call.

The workshop starts with all of them, and the Interface's program has the
people's address. In 2.3 a workshop that was handed none, or the queue's alone,
answered people itself. Since 2.4 it does not start (78), and names `sudo
industry workshop create`. It does not start (78) either when it is
handed `ui` or `annex` without all the others, some of the queue's sockets
and not each that is named, or a `ui` or one of the queue's whose user is
not there, is root, or has the uid of the workshop's own user or of the other
socket's.

`industry-workshop queue` asks on the factory's own socket,
`/run/industry/mill-<id>.sock`, and nowhere else. A socket that is there and
refuses, or does not answer, is an error (1). Where no such file is there it
asks nobody and exits 78. In 2.3 it asked at `INDUSTRY_WORKSHOP_LISTEN` then.

No name of the public surface changes, and `scripts/queue` and
`scripts/approvals` are called as before. `industry workshop create` makes
the queue's sockets and both of the others. A session has
no way to the people's address any more. Since 2.4 it is not told that address
either: `INDUSTRY_WORKSHOP_LISTEN` is given to no session and read by nothing. At
people's address nobody moves or reads a queue without a sign-in, and that
holds for a caller in the container too.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry-workshop queue` asks on the socket where it is there | behaviour | The millwright's skill; a person who runs the command by hand on a workshop with the socket is refused unless they are the user of that factory's sessions |
| `industry-interface`, the Interface's program, is in the release and on the host. `industry workshop create` starts it in the workshop's container, where it answers people | host | Operators |
| `[workshop] listen` is answered by the Interface's program where the workshop was handed its sockets, the program's, the queue's and the annexes' port; a workshop that can no longer answer one of them ends (1) | behaviour | Operators. `industry workshop create` hands over all of them; the setting's name and values stay as they are, but for the port below |
| `[workshop] listen` with port 811 is refused (78): the port is kept for the annexes and the senders | setting, a value refused | Operators |
| `industry workshop create`, `industry annex apply`, `industry upgrade` and `industry secrets unset` of a name in `industry.env` or `millwright.env` change the workshop's container one at a time. One that meets another exits 1 before it changes anything: `another run is at work on the workshop's container: industry <command>, process <pid>`. The lock is `/run/industry-workshop.lock`, free when the first ends in any way. The `workshop create` that an upgrade starts waits for its turn, 30 minutes at most, and says for which run; past that the upgrade exits 1 with the command to run. Changes of the secrets' files wait for each other, up to a minute, and past that exit 1 with that file not changed; the setup of an app waits until its turn comes | behaviour, exit status, log line | Operators, and scripts that start any of them |
| `industry init` on a host with names takes `/run/industry-workshop.lock` while it writes Caddy's names. It waits for the run that has it, 30 minutes at most, and says for which one; past that it exits 1, before it starts the units. `init --units-only` takes it, and waits as long, only on a host with names and without `[workshop]`, where it writes the names because the log of industry's Caddyfile lacks a line or there is no record that Caddy started | behaviour, exit status, log line | Operators, and scripts that run `init` |
| One `industry upgrade` runs at a time on a host. A second one exits 1 before it changes anything: `another upgrade is at work on this host: industry upgrade, process <pid>`, or `industry upgrade --continue, process <pid>` where the new release's program finishes the first. The locks are `/run/industry-upgrade.lock` and `/run/industry-upgrade-folder.lock`, free when the first ends in any way; `industry upgrade --continue` takes the second alone | behaviour, exit status, log line | Operators, and scripts that start an upgrade |
| The check of `industry doctor`, `industry init` and `industry upgrade` says when the workshop waits for the annexes and the senders on port 811 of its container and Caddy's names do not send them there, with the command that writes the names | log line | Operators, and monitors that read the check's lines |
| `industry doctor` says when Caddy and the workshop do not go by one word (`x-industry-caller-word`), when Caddy's file does not send it or has a log for all sites that does not leave out the headers of requests and answers and the address behind the host (without a workshop too), when the word is to be made new, and when there is no record that Caddy or the workshop started with the files that stand there, each with the command that puts it right. It never shows the word, and none of these fails the check | log line | Operators, and monitors that read the doctor's lines |
| Where the Interface's program answers people, the check of `industry doctor`, `industry init` and `industry upgrade` says when the bridge is not where the settings want it. `industry doctor` alone gives the program's words of the last day on requests it did not know as the proxy's (`past industry's proxy`), and says when it could not read them | log line | Operators, and monitors that read the check's and the doctor's lines |
| The lines of Caddy's log name a request by its host and its method, without the address behind the host and without a header of the request or the answer, at Caddy's usual level; the reason of a failure quotes a part of an answer that is not HTTP. `/etc/caddy/industry-workshop.word` begins with a line that says that the log leaves the word out. `industry workshop create` makes a new word where that line is not there | log line, file | Whoever reads Caddy's log or that file. An earlier release takes the line away, and the next `workshop create` of this one makes the word new again |
| `industry workshop create` and `industry annex apply` read the secrets of `industry.env` and `millwright.env` once they have the container, and not when they are started | behaviour | Operators |
| `industry upgrade` waits for its bring-up of the workshop's container 2 h 30 min, and systemd ends that unit 90 s before | behaviour, log line | Operators |
| A workshop that was handed the queue's sockets takes no request at its own address for the millwright's: with no `X-Viewer`, `/api/<factory>/queue` asks for a sign-in; where nobody signs in, a move of it answers 400 and a read is answered as before | behaviour | None known: the command was the one caller |
| The socket of the Interface's program answers `GET /v1/f/<factory>/held` with what the factory holds for a person: to a person who may read the factory's repository and is one of its allowed labellers. A row of `held` has `issue`, `why`, `text` and `clear`, and `age` is the seconds since the factory's poll that the list is of. `why`, `text` and `clear` are plain text that may hold other people's words: a page escapes them and makes no link or markup of them; `clear` is what a person does, as a sentence, not for a shell. Each is one line of at most 400 characters, and a longer one is cut and ends in `…`; a text ends before the first character of a terminal, and in `…` too, and it may end earlier where it cannot be told safely. What looks like a secret stands as `[hidden]`, breaks stand as blanks, and characters that are not seen and other control characters are taken out. `cut: true` says that the sentence in `clear` is not whole. At most 200 rows are given, and `more` is the number left out, where there are more. `held: null` with a sentence in `said` means that the list was not read, or that the factory has no chat | call, added | The Interface's program |
| `industry workshop create` makes `INDUSTRY_ANNEX_OBEYA_KEY` anew, once, on a host with `names` and Obeya's container: in `industry.env` and `millwright.env`, each where it was set, for the workshop, and for an Obeya that runs and answers, which is started again. The mark in `/etc/caddy/industry-workshop.word`, its second line `# Obeya's key: made anew by 2.3.`, says that it is done; where that mark is not there the key is made anew. An earlier release takes the mark away, and the next `workshop create` of this one makes the key anew again. A run that cannot give Obeya the key exits 1 and names the command that does | behaviour, exit status, log line, file | Operators, those who set that key by hand or keep a copy of it, and scripts that run `workshop create` |
| `industry doctor` says when Obeya's key is to be made new, and when the workshop or Obeya does not go by the one in industry's secrets, or that it is not known which key Obeya started with, each with the command that puts it right. It shows no key, and none of these fails the check. `/etc/industry/obeya-key` has a digest of the key Obeya last started with, or, until it has started with another, `anew` from when `workshop create` makes that one and `giving` from when `workshop create` or `annex apply obeya` begins to give it. On a host without `names` neither `workshop create` nor doctor looks at the key, but where that file says `anew` | log line, file | Operators, and monitors that read the doctor's lines |

`factory-api` gains `Held`, `Status::held` and `Status::age`; no other item changes.

### A user for each factory's chat session

In the workshop's container each factory of `[workshop] factories` has a user
of its own, `mill-<id>`, whose `<id>` is the first eight digits of the SHA-256
of `mill/<factory>`. A chat's session runs as its factory's user and is shown
that factory's settings alone, in `/var/lib/industry-mills/<id>/settings`. 2.2
showed every session the settings of all of the chat's factories, in
`/var/lib/industry-workshop-agent/settings`. The reader is the session itself,
which is told its folder by `MW_SETTINGS_DIR`; no other program reads it.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry secrets renew <factory>` gives a factory another MCP key and marks its install as begun, so that the next `industry factory upgrade` of that factory gives it the key | command, added | Operators |
| `industry init` marks the install of a factory of the chat as begun too when it makes a new MCP key for one that has a machine, and says which commands give the factory and the chat the key; where it cannot mark it, it says that `industry secrets renew` does | behaviour, message | Operators |
| `industry workshop create --new-gate-key` makes the workshop's key to the host's gate anew and ends the old one. Where it stops before the old key's end it says so, and is run again | flag, added | Operators |
| `industry doctor` fails for a factory whose MCP key is from before its sessions had a user of their own, or whose new key it does not have yet; and says so where the secrets do not read | message, exit status | Operators |
| `industry doctor` fails where nothing listens for a factory's sessions, `the chat of <factory> cannot start`, and where that is not known | message, exit status | Operators |
| A chat's session starts only where the processes of other users are hidden from it. Where they are not, or that cannot be told, the agent ends with 77 before it does anything, the chat and the journal have one line, and `industry doctor` fails with the same words | behaviour, message | Operators: `sudo industry workshop create`, and where that does not help systemd 247 and a kernel 5.8 or later in the workshop's container |
| `industry settings check` as root, and so an upgrade before it changes anything, refuses two factories of the chat with one MCP key or one `<id>` | refusal | Operators: give one of the two another key, or another name |

### What a press answers and names

A press of the ticket page or of the Milestones view that is answered 4xx or
503 with a sentence did nothing. From its first write on, a press that fails,
or whose outcome is not known, is answered 502 or 504, and the sentence says
what is not known and where to look before pressing again
(tehas-app/tehas-interface#115).

| Changed | Kind | Readers |
| --- | --- | --- |
| `POST /api/<factory>/ticket/<n>/act` and `POST /factory/<name>/milestones` answer 502 where something may have been written, whatever stopped the press. A sign-in that ended on the way still ends the person's sessions, and the next call answers 401 | status, words | People, and the pages' own scripts |
| The view of `GET /api/<factory>/ticket/<n>` has `id` in `question` and `stop`: the question's number, or null when none was read. An answer or a reply on `act` may send it back as `question`, a number: when another question waits now, or none, the answer is 409, when that cannot be read 503, and nothing is sent | field, added | The Interface's pages. Obeya's view and presses have neither |
| A press on `/api/<factory>/waits` may name `question`, the row's sentence as shown: a row that asks something else now stays, with 409 | field, added | The Interface's pages |
| A press on `/factory/<name>/milestones` with `action` `patch` or `release` may name `version`, the one the page showed, in full (`0.11.0`): when the release would be of another one, the answer is 409 and nothing is made. A press that names none is made as before; one that the Interface's program brings has to name it. Since 2.4 each has to: "A workshop without its sockets answers nobody" | field, added | The Interface's pages |
| A message on `/api/<factory>/say` may name `key`, a text of at most 200 bytes: the same text under the same key, by the same person, is in the chat once, for 7 days. Another text under that key is another message and is posted; the same key of another person, or in another factory, is another key | field, added | The Interface's pages |

Obeya's routes answer as before, and no `factory-api` item changes.

### Whose a press is

The same person is the same account at the code host, whatever its login is
by then: for the `key` of a comment and of a message on `say`, for a draft
that was filed, and for a press cut part way, which the same press made again
(the same action with the same words) finishes while it can still be finished.
Another account that has the login is another person. What a release before 2.3
kept names the login alone, so it is found by the login: by a press with the
same key or draft, or for a cut press by the same press. Where the sign-in or
the code host gives no number of the account, the login decides.

### What an annex gets with a framed view's call

A view of an annex makes no call itself. Industry makes it, at the annex's own address and under `/api/` alone: no relayed call reaches another path there.

The call has the annex's key in `x-industry-annex-key` and nowhere else, and no `Authorization`. It has `x-industry-session`, a session of the person at this annex. It has `x-industry-framed`, the release the view was framed from, where the view named its version. It has the method, the path, the query and the JSON body as the view wrote them. It has no cookie, no origin and no login.

New in 2.3 is `x-industry-factory`: the factory the view was opened for. There is one relay, and the call reaches it through the Interface's program. The page names the factory in the same header. Industry checks that the annex is on for that factory and that the person may read it, and only then names it to the annex. A call that names one the person may not read is a `404` with `refused`, and the annex hears nothing of it. While nobody can say whether they may, it is a `503` with `down`, and the view may ask again. Anybody can send this header to an annex's own address, so it counts only on a call with the right key.

- **When it is there, it narrows the call** and gives no right. Answer for that factory alone. Refuse a path, a query or a body that is about another one.
- **When it is missing, nothing was checked.** The view was opened for no factory, or this industry does not say. It never means every factory. An annex that asks industry for the person's own standing goes on by that. An annex that knows its caller by a key alone, with no person, refuses whatever is about a factory.
- **When it names a factory that the annex's settings do not hold**, answer as for a factory the call is not about, and give no hint which it is.

Industry does not read what a path, a query or a body is about. For every factory whose data an answer holds or a write changes, ask `GET /annex/<name>/who?factory=<factory>` with the person's session. Only `can_read: true` lets somebody read. No answer, another status or a missing field is a no. The right to read is not the right to write: for a new ticket go by `can_file`. While a stream is open, ask again.

Industry ends an open stream when the person's sign-in ends, whichever way the call came. A stream of a call that comes through the Interface's program also ends when the annex is no longer served, or when the person may no longer read the factory in the header. The right to read may be up to five minutes old. While the code host cannot be asked, an open stream goes on for up to 15 minutes after the last answer that allowed it. A write that has reached the annex is not called back when the person signs out.

| Changed | Kind | Readers |
| --- | --- | --- |
| A relayed call may name the factory its view was opened for, in `x-industry-factory` | `header`, added | Annexes with a framed view |
| The landing page alone may frame the files of an annex's view: their `frame-ancestors` names the landing site, and no factory's site. A dashboard links to the view's own page on the landing site instead, `/v/<part>/<view>`, where the view has one | behaviour | Annexes with a framed view, and whoever built a dashboard that frames one |
| `/v/<part>/<view>` with no `factory` answers 404 to somebody who is signed in and to whom the landing page shows no way to the view | status | People, and operators who gave out such an address |
| Obeya's served API is 2.3, for that header. The door's stays 2.1 | version | Annexes, `industry status --json` |

No `factory-api` item changes.

### Who moves the work, and who releases

The order of a factory's work is changed by the people the factory takes work
from, and a release is pressed by a person who may write to its repository.

| Changed | Kind | Readers |
| --- | --- | --- |
| `POST /annex/obeya/f/<factory>/queue`, `releases/move` and `releases/apply` answer 403 with a sentence to a person the factory takes no work from, before the body is read | status, words | Obeya, which shows the sentence |
| `top` on a ticket's `act` answers 409 to that person, and the ticket's view has the press with `enabled` false and the same sentence in `why`. The order changes once the note on the ticket is written. Where it cannot be kept then, the sentence says that the note is there, that the order is as it was, and that pressing again adds a second note: 409 to Obeya, 502 to the pages | status, words | Obeya, the Interface's pages |
| `releases/prepare`, `releases/release`, and `patch` and `release` on `/factory/<name>/milestones` ask the code host whether the person may write to the repository, before anything is written; a release that is not prepared yet is said first. One who may not gets 409 and "Your account cannot merge in this repository."; without an answer the press fails, and nothing is done. Where the host's word on it does not read, the person's own writes are the host's to judge, and industry writes nothing of its own for the press | status, words | Obeya, the Interface's pages |

### `who` names the person's account

`GET /annex/<name>/who` says whose session it is by the account and its code
host too, for every annex, with `factory` and without
(tehas-app/tehas-interface#115). The two belong together: `account` is an id
at `code_host`.

- `account` is the account's id at the code host, as text. It is to be
  compared as it is and not read as a number.
- `code_host` is the code host by the host of its web pages, `github.com`. It
  is the one the release's adapter names, in lower case and with no port, and
  no setting of a host or a factory changes it.
- Both are in each 200, never empty, and `account` is never `0`. They are the
  same whether the person signed in on the workshop's pages or through the
  Interface's program.
- A person whose account is not known gets no `who`, with `factory` or without:
  the answer is 401 of the kind `sign-in`, the one an annex gets for a session
  that has ended.

| Changed | Kind | Readers |
| --- | --- | --- |
| `GET /annex/<name>/who` has `account` and `code_host`; `obeya` is at 2.2 and `door` at 2.1, in `x-industry-apis` and `industry status --json` | field, added | Every annex. One that does not read them goes on as before; one that needs them declares `obeya` 2.2 or `door` 2.1 |

No `factory-api` item changes.

### The reads of the factories have places

What the workshop asks a factory through the gate has a place until its
program has ended: 16 at once for the people at the pages, 12 for the annexes
and 8 for what the workshop asks by itself. In each of the first two one person
has at most 6, one factory at most 4, and one person at one factory at most 3.
One person is one account at the code host, whatever its login is.
The workshop itself asks one thing of a factory at a time. A call that finds no
place waits 2 seconds at most, and the next place goes to whoever has the
fewest. One person has at most 24 such waits. Those who ask the same at the same
time share one read. A read that found no place is not kept as an answer, so the
next call asks again.

What a call without a place is told depends on which places are taken. Where
the share is full, or the caller's part of it, the call is answered 503 with a
sentence. Where only the factory's part is, a ticket is shown without what the
factory did not say, and the box of its line says that there was no place to
read the factory. Skills, and an answer's press, are 503 there too.

| Changed | Kind | Readers |
| --- | --- | --- |
| `GET /api/<factory>/ticket/<n>`, and a press on it that asks the factory, are answered 503 where there is no place. An open page's stream says it and tries again | status, words | The Interface's pages |
| `ticket/<n>`, `releases`, `skills` and an answer press of Obeya's routes are answered 503 where there is no place, and nothing is sent. At a full factory `releases` leaves out the previews. A press that is done and whose ticket cannot be shown for it is a 502 | status, words | Obeya, which knows both statuses |

No `factory-api` item changes.

### A question about a right has an end

Before industry answers one of Obeya's routes about a factory, or an annex's
`who` with a `factory`, it asks the code host whether the person may read the
factory, or goes by what it said in the last five minutes. The question ends
after thirty seconds at the latest.

| Changed | Kind | Readers |
| --- | --- | --- |
| The routes under `/annex/obeya/f/<factory>/`, and `GET /annex/<name>/who` with a `factory`, answer 504 with a sentence where the code host has not said in that time whether the person may read the factory. It is neither a yes nor a no, and the same call may be made again. Of a press it is asked before anything is written | status, words | Annexes |

### What the milestones say to somebody not signed in

The workshop leaves the names of people, and what only a reader of the factory
is told, out of the milestones it answers without a sign-in.

| Changed | Kind | Readers |
| --- | --- | --- |
| `/factory/<f>/milestones.json` for nobody | page | Whoever reads it of a factory with a public repository without a sign-in, where the workshop has one. In `view.pending`, `pressed_by` is empty where a person pressed it, `auto` and `url` are always there, and `head` and `changes` are left out; in `view.bump`, `head` is left out. Where there is no view, `error` is `There are no milestones to show now. They are read every few minutes.`, whether the milestones have not been read yet or did not read. Who is signed in reads every key, and why there is no view |

### A sender's message has a key

A sender that got no answer can post its message again without having it in the
chat twice (#3354). It gives the message a key of its own choice, and posts to
`POST /api/<factory>/messages`:

```
{"key": "4f1c...", "message": "hold #12 until the release"}
```

- **The key** is 1 to 128 characters: letters A to Z and a to z, digits, and
  `-`, `_`, `.` and `:`. Any other is refused with 400. It belongs to the
  sender, by its name in `[workshop.senders.<name>]`, and to the factory: the
  same key of another sender, or to another factory, is another key.
- **The text** of a message with a key is in `message`, not in `text`. A body
  with a `key` and a `text` is refused with 400.
- **The answer** to a message that is taken is 202 with `{"id": 412,
  "repeated": false}`. When the same text was taken under that key before, it
  is 202 with that first message's `id` and `"repeated": true`. Nothing is
  added to the chat then, and it does not count towards the messages an hour.
- **`repeated` says that the message is in the chat**, not that the session
  acts on it. When the workshop starts again before the message is answered, it
  stays without an answer ("A sender's message that a restart left", below), and
  the same post again does not ask the session anew. A sender bounds how long it
  waits for an answer.
- **Another text** under a key that was used is refused with 409, and is not in
  the chat. The texts are compared byte for byte.
- **A key is kept for 7 days** from the message that was taken, over a restart
  too. After that a message under it is a new one. A message that was refused
  uses no key.
- **An older workshop** reads no keys. One of 2.1 or 2.2 refuses such a message
  with 400 and the title `the message has no text`, and does not take it. From
  2.3 on no message that has both a valid `key` and a text in `message` is
  refused with that title.

A message without a key, `{"text": "..."}`, is taken and answered as before:
posted twice, it is in the chat twice.

`industry-mcp chat-send` gives each message a key of its own. While the chat
cannot be reached or does not say what became of the message, it posts it again
under the same key, the last time at most 120 seconds after the first, or at
most what `--retry <seconds>` says, 0 to 600. A chat that reads no keys gets the
message once, without one. The exit codes stay.

| Changed | Kind | Readers |
| --- | --- | --- |
| A message on `POST /api/<factory>/messages` may be `{"key", "message"}`. Its answer has `repeated` beside `id`, and another text under a used key is 409 | field, status, added | Senders |
| A body with a `key` that is not null and a `text` is refused with 400, where the `key` was passed over | status | Senders. No release named such a member |

### A sender's message that a restart left

When the workshop starts, each sender's message that has no answer gets none any
more, and says so (#3367). `GET /api/<factory>/messages/<id>` then answers 200
with:

```
{"state": "not-answered", "why": "the workshop started again before this message was answered"}
```

- **The message is not handed to the session again** by itself: the turn that had
  it may have done a part of what it asks. Whether to ask again is for the
  sender or a person to decide, after a look in the chat.
- **The states** are `waiting`, `answered` and `not-answered`. Only `waiting` can
  still change. A sender that meets a state it does not know takes it as one with
  no answer, and does not wait on. `why` is a sentence for a person.
- **The same post under the same key** still says `repeated`, with the first
  message's `id`, and this state says the rest.
- **In the chat**, the line of such a message has `"state": "not-answered"`
  beside `seq` and `line`, on `GET /api/<factory>/lines` and in the stream. Other
  lines have no `state`. A note in the chat names the messages of the 7 days
  before the start, the newest five by number and sender. An older one is marked
  without a note.
- **An older workshop** on the same state does not know the mark, and says
  `waiting` of such a message.

`industry-mcp chat-send` ends at once with 4 at a message that gets no answer,
and says that it was delivered, that it was not answered, and to look in the chat
before it is sent again. It ends with 75, as before, when no answer came in the
time given. An older `chat-send` waits its whole time and ends with 75; it does
not send the message again.

| Changed | Kind | Readers |
| --- | --- | --- |
| `GET /api/<factory>/messages/<id>` has the state `not-answered`, with `why`, where it said `waiting` with no end | field, added | Senders. One that knows only `waiting` and `answered` has to take any other state as one with no answer |
| A sender's line in the chat's JSON may have `state` | field, added | The Interface's pages |
| `industry-mcp chat-send` ends with 4 when the message gets no answer | exit code, added | Whoever runs it |

### The gateway takes plain paths and passes on fewer headers

What stands after `/<pool>/v1/` goes on to the model server as the caller
wrote it, and it has to be a plain path. It is judged with its escapes
decoded once, and what that gives has to be UTF-8. The gateway answers 400,
in the shape model clients read, to one that then holds a double slash, an
empty, `.` or `..` part, a backslash, a control character or a percent sign.
A part is read up to a `;`, a `?` or a `#` and without the spaces around it.
An escaped slash goes on inside a name (`models/org%2Fname`). A name that
begins or ends with one, has two together, or holds an escaped percent sign
is refused: `models/%2Fdata%2Fllama`, `models/50%25-pruned`. One plain slash
at the end goes on as before, and so does the query. No route or status
joins or leaves the list.

| Changed | Kind | Readers |
| --- | --- | --- |
| A `TRACE` or a `CONNECT` under a pool's `/v1` is answered 400 by the gateway, and no model server is asked | behaviour | None known |
| These headers of a call under a pool's `/v1` do not reach the model server: `Cookie`, `Forwarded`, `Max-Forwards`, `Path-Info`, `Script-Name`, `Via`, `X-Envoy-Original-*`, `X-Forwarded`, `X-Forwarded-*`, `X-Host`, `X-HTTP-Host-Override`, `X-HTTP-Method`, `X-HTTP-Method-Override`, `X-Method-Override`, `X-Original-*`, `X-Override-URL`, `X-Real-IP` and `X-Rewrite-URL`, spelled with `-` or with `_`, and those the call's `Connection` names | behaviour | People's own tools that send one of them on purpose |
| An `X-Api-Key` or `Api-Key`, spelled with `-` or with `_`, whose value is the gateway key the call came with, bare or after `Bearer `, does not reach the model server. Any other value of these two goes on as it came | behaviour | None known |
| `Accept-Encoding` spelled with `_` does not reach the model server, as with `-` before | behaviour | None known |
| A call under a pool's `/v1` whose path is not plain is answered 400 by the gateway, and no model server is asked | behaviour | People's own tools: one whose base URL ends in a slash may send a double slash, and one may ask for a model whose name begins with a slash or holds a percent sign. Factories, the millwright and the workshop send plain paths |

### The workshop's relay takes paths and calls alone

| Changed | Kind | Readers |
| --- | --- | --- |
| A request to the relay whose target has no path (`*`, a host alone), a `CONNECT` and a `TRACE` | refusal | None known. The relay answers 400 as plain text, `not a path the gateway can take` to the first and `the gateway takes no TRACE and no CONNECT` to the other two, and the gateway is not asked. A target that does not parse, as `v1/models` with no slash before it, is answered 400 with no body. Of a whole URL the relay takes the path and the query alone: the call goes to its own gateway or is refused as above, whatever host the URL names |
| Any other call to the relay that is none of `POST /v1/chat/completions`, `POST /v1/completions` and `GET /v1/models`, with or without a pool's name before it | refusal | A session of a host whose `models.json` gives a model another `api` than `openai-completions`, such as `openai-responses`: set `openai-completions` for it before the upgrade. The relay answers 404 as plain text and the gateway is not asked. The path is compared whole and as it was written, and the query is not looked at. `/v1/responses` is left out because a model server may keep what it is asked there and hand it to whoever asks; the answer says so, and what to set |
| The headers that `Connection` names | behaviour | None known. The relay passes them on neither with a request nor with an answer |

### A factory is moved to no tehas newer than industry's

Industry carries one tehas, the one `vendor/tehas/PIN` names, and its gateway
answers a factory's calls by the lists of that one. So industry comes first,
then its factories. The order is that of the releases: a prerelease comes
before its release, and a later patch is newer.

- **`factory upgrade`** to a newer tag is refused with 78, whether `--tag`,
  `factory.toml` or the newest release that is out names it. Nothing is
  changed: `factory.toml`, the drain and the machine stay as they were. The
  line names the tag, the release industry knows and `sudo industry upgrade`.
  It also names the upgrade that goes on without another industry: with the
  `--tag` of the release industry knows where the factory runs an older one, or
  else with the one the factory runs, which finishes an install that did not
  end. A factory that an upgrade which failed left drained stays drained, and
  the line says so and how the drain is taken back.
- **`factory create`** at a newer tag is refused with 78 as well.
- **A factory that runs the tag already** is not moved, and both commands go on,
  as its repair. Its own answer says so, or else the release in use on its
  machine, or the record of its last install. A stopped machine has the record
  alone and is not started: where that does not name the tag as done, the line
  says to start the factory first.
- **`industry settings check`** names a factory whose tag is newer, and passes.
- Every other command works on such a factory as on any other. A tag up to the
  one industry carries, a tag that is no release, and an industry that carries
  a commit are as before.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory upgrade` and `factory create` to a tehas newer than industry carries, of a factory that does not run it yet, end with 78: `<project>: tehas <tag> is newer than <carried>, the newest release this industry knows; nothing was changed. Industry first, then its factories: run sudo industry upgrade, to a release that knows <tag>, then the same command again`, and after it what goes on without that | refusal, exit status | Operators, and scripts that upgrade a factory without `--tag`: upgrade industry first, or give `--tag <carried>` |
| `industry settings check` has a line on stderr for each factory whose tag is newer than industry carries. Its exit status is as before | log line | Operators |

### What 2.3.1 changes

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory drain` and `factory undrain`, on the host and through the gate, exit 75 and change nothing while a create or an upgrade of the factory runs: `a create or upgrade of it runs in <unit>, and nothing else changes the factory's drain beside it: this one changed nothing. Run it again once that has ended`. They hold the lock of the creates and upgrades until the drain and its note stand or are gone, and not while they wait after that. A create or an upgrade that meets them then exits 75 with `a drain or undrain of it has just begun: this one changed nothing. Run it again`. With `--repo` and a user other than root they take the lock also where that user may read its file and not write it; a create and an upgrade do not | behaviour, exit status, log line | Operators, and scripts that drain a factory (tehas-app/tehas-industry#3294) |
| `factory stop`, and a `factory create` that restarts the manager of the factory's user, wait up to ten minutes for a poll of the drained factory and say once `a poll of the factory runs; waiting for it to end`. Past that they exit 1: `a poll of the factory still runs after 10m: nothing was changed, and the factory stays drained; run the same command again`. A cycle that runs refuses both at once, as before | behaviour, log line | Operators, and scripts with a time limit of their own (tehas-app/tehas-industry#3284) |
| `factory drain` and `factory upgrade` say a limit with an end time that industry did not set before the drain replaces it, that an undrain does not put it back, and the command that sets it again; they say too when the factory cannot read its limit. An upgrade that ends its own drain says once more that the limit is not put back | log line | Operators (tehas-app/tehas-industry#3292) |
| `factory upgrade` asks again, before its drain, whose key the factory holds, the gateway's check, the release and the token of a way back, where one fails for a cause that passes: up to three times in all for one command, after 30, 60 and 90 s, and says each wait. The factory's own `tehas update --check` on a way back and the plugins' tags by git are asked once. A gateway that is busy is said as `the gateway is busy`, by `factory create` too | behaviour, log line | Operators, and scripts with a time limit of their own |
| The limit of 0 that the loop sends while the disk guard holds has one of three reasons: `industry: the host's disk is over its hold line`, `industry: the host's disk guard has not reported for over five minutes, see systemctl status industry-disk.timer` and `industry: how full the host's disk is could not be read`. `industry status` says `held by the disk guard` for all three | words | People who read a factory's limit (tehas-app/tehas-industry#3446) |
| `industry init` keeps `/etc/industry/units-stale` from before it changes a unit until it has restarted the running services, and `industry upgrade` from before it writes the units until it has restarted them. The next `industry init` restarts them where it finds the file. `init --units-only` restarts nothing, has systemd read the units, and leaves a file of another run in place. An older industry does not look at it | file added, behaviour | None known (tehas-app/tehas-industry#3342) |
| A command that changes a layer of the secrets and takes a value out or puts another in its place says on standard error whose earlier value `<layer>.previous` still holds, until when, and the command that takes that copy away. It says names alone, and for a line with no name to show, that there is one. For `secrets unset` this stands in place of the last line, `... the removed names too unless another change came since ...` | log line | Operators (tehas-app/tehas-industry#3440) |
| `industry upgrade` exits 1 before it downloads or changes anything where a timer of its check is enabled and does not run: `enabled and not running: <timers>. The check at the end of an upgrade fails on that. Start it with sudo systemctl start <timers>, then run the upgrade again; nothing was changed` | behaviour, exit status, log line | Operators |
| The check at the end of `industry upgrade` says of the `tehas` command only whether it is industry's, where the release in place is not the checking program's | log line | None known |
| `industry upgrade` from 2.3 to a release below it stops the workshop before the swap and starts it at its end, also after a failed check. Its check says nothing of who answers people meanwhile, and the line that says that the workshop is stopped names what starts it after a cut. `/var/lib/industry-upgrade/cut` then stands until that release's `workshop create` has ended. It ends with 1 and changes nothing on the host where the workshop's container cannot be asked, or where this release cannot read the settings while the container is there, in the run's Incus project or in the one that `[backend] project` names. It ends with 1, with the older release in place, where the container cannot be asked at the end | behaviour, exit status, log line | Operators, and scripts that run `industry upgrade` |
| The check of `industry doctor`, `industry init` and `industry upgrade` says that nobody answers people also where the workshop's container is stopped or not there, with `sudo industry workshop create`, which starts or makes it. Its last line is then `the check passed, but for what it says of the workshop above`, and it fails nothing. An upgrade that stopped the workshop itself does not say it. Where `[backend] project` or `--project` names an Incus project and the container is not in it, `industry doctor` and `industry upgrade` look for it once more in the project that the client has selected, by which `industry workshop create` goes. Where it is there, or that cannot be asked, they say in place of that line `whether the workshop answers people, annexes and senders is not known, and nothing in its container was looked at: `, with the project that was asked and what is known of the client's, and no command | log line | Operators, and monitors that read the check's lines |
| An Incus that ends a command in a machine that is not running or not there with 255, as 7.8 does, is read like one that ends it with 1, where Incus's own whole line is all that was said. A command in the machine that ends with 255 itself is read as its own answer | behaviour | Operators |
| `industry doctor` says where the workshop's container runs with no record of a whole run of `industry workshop create` and no run is at work on it, with `sudo industry workshop create`. Where the settings checkout in the container is at another commit than the host's, it names the settings pull before that command. It says nothing of this where another of its lines names that command, on a host with names it is the line on the word that says it, and it fails nothing | log line | Operators, and monitors that read the doctor's lines |
| `industry doctor` fails for a factory whose new MCP key is installed while its chat in the workshop's container has another or none, with `sudo industry workshop create`; where the container does not tell, it says so and does not fail | message, exit status | Operators |
| `industry workshop create` applies all again, and starts the workshop again, where a copy of a factory's MCP key in the container is gone or is another key, also where it has applied all before: `the chat of <factory> does not have its factory's MCP key: all is applied again` | behaviour, log line | Operators |
| `industry doctor` names each file of the App's key on the running machine of a factory of tehas 2.2 or later behind the gateway, in `~/.config/tehas` and in its `industry-kept`, by its path and never its content, and exits 1; it does so too when it cannot list the folder. Of the copies `.tehas-key.*` in a folder it names three and says how many more there are. The check of `industry init` and `industry upgrade` fails for `github-app.pem` in `~/.config/tehas` alone, where it is a file and no link, and says the others | log line, exit status | Operators, and monitors that read the check's and the doctor's lines |
| The words of a factory, its machine or a container stand in double quotes in a message, named as theirs; a single word, such as a tag, a state or a path, stands as it is. The next step that a message names is industry's own. What a step prints while it runs has a bar, `\|`, before each line. A step that fails in a machine says `<what>: exit <n>: the machine said "<its words>"`, a command of tehas `<command>: exit <n>: it said "<its words>"`, a refused start `tehas start <n>: refused: it said "<its words>"`, and the alert of a factory that gives a text for its hold `Takes no new work: the factory says "<its text>". To end it: `, with industry's command. Where nothing was written, that part is not there. In the quotes a double quote, and a sign that looks like one, is `'`, a backslash is doubled, and a sign that a terminal acts on, or that hides or turns the line, is written as `\u{<its number>}` or as `\n`, `\r` or `\t` | words | Operators, and monitors and scripts that match on such a line |
| Two equal presses of one person at once on `act` or `withdraw` from Obeya: the second is 409, `That press is being finished by another one. Nothing is posted twice.` | status | Obeya (tehas-app/tehas-industry#3298) |
| A comment or a "To the top" no longer ends a press of the same person that is half done: the same press again finishes it, within 30 minutes of the first | behaviour | People on the ticket page and in Obeya (tehas-app/tehas-industry#3298) |
| A close of a ticket is two steps: the comment and the close, and then the labels `tehas:ready`, `tehas:blocked`, `tehas:plan` and `tehas:refine`, each taken off whether it is there or not. When the second step fails, the answer is 502: it says that the ticket is closed and names the labels that may still be on it. The same close pressed again within 30 minutes takes them off, also when the workshop stopped between the two steps, which nothing says then. Where somebody has opened the ticket again by then, that press closes it anew, with a second comment. A ticket opened again with one of these labels on it may be started by the factory | behaviour | People in Obeya |
| In the answer to a press on a ticket, what the adapter does not do is no longer said to be refused by the code host: the answer says that it cannot be done from here and that the code host was not asked | behaviour, log line | People on the ticket page and in Obeya, operators |
| The gateway takes the label off whose name has a slash inside, for `adapter` and `person` in version 2; it answered `400` with `protocol` | behaviour | Factories behind the gateway (tehas-app/tehas-factory#5752) |
| `industry om intake` writes a draft again only once a write whose answer was lost can no longer land: 120 s and then the settle time that the adapter's entry names, 60 s for GitHub's. Until then it says until when it waits and exits 1. It looks for an elevation among the comments of its issue before it writes one again | behaviour, exit status, log line | Operators, and scripts that run `om intake` |
| Millwright goes by a comment of its own account or of the factory's bot only in the words that account wrote. Where another account than its writer may have edited one that says how the issue stopped, or an account that may not start an issue one that may have said that it was started, millwright starts nothing on that issue by itself: a person's `tehas:ready` starts it, and in the first case a person's answer to its question too | behaviour | People on an issue that waits |

No `factory-api` item and no name of the surface changes.

### What 2.3.3 changes

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry-millwright factory park-evidence <issue>` over ssh ends with one section, `== the run's branch and its uncommitted work`, in the place of `== the run's branch against main` and `== uncommitted work in the kept worktree`. It says that they are not read and names the page of the factory's manual on taking work out of a kept workspace. Its exit is that of the failing checks, which was the last section's. Over MCP the verb never gave them | output removed | The millwright's agent. The skill no longer sends it to them |

No `factory-api` item and no name of the surface changes.

## Changed in 2.4

What industry 2.4 changes in this contract, with the readers of each change.
No public name leaves. A name that stands without effect has its line in
`api/frozen-2.x.txt` and is listed here.

### industry-fleet is removed

`industry-fleet`, the program for an operator's laptop, is not in the release
any more, by the owner's decision of 2026-12-26. `industry upgrade` moves a
host and `industry factory upgrade` a factory, as before.

Its seven public names stay valid until 3.0 and do nothing: `command industry
fleet`, `command industry fleet status`, `command industry fleet unlock`,
`flag industry fleet unlock --force`, `section industry.toml
[fleet.<industry>]`, and `setting industry.toml [fleet.<industry>] factories`
and `tag`.

- `industry fleet unlock <industry>`, with `--force` or without, and `industry
  fleet status <industry>` say on standard error `fleet: does nothing since
  industry 2.4; move the host with industry upgrade, and each factory with
  industry factory upgrade`, and end with 0. They read and write nothing. Any
  other form ends with 64, as before. The usage text does not name them. An
  `industry-fleet` that is still on a laptop takes the 0 for its answer and shows
  nothing of that sentence.
- A `[fleet]` in `industry.toml` is ignored whatever it holds, but a value that
  looks like a secret is still refused. `industry settings check` names it once:
  `industry.toml: [fleet] is ignored, since 2.4 has no industry-fleet; take it
  out of the settings repository once no host that shares it runs industry
  2.3.x`.
- An upgrade to 2.4 leaves an `industry-fleet` that a person put on a host, and
  the folder `/var/lib/industry/state/fleet` with all that is in it. A lock
  held there stops nothing. The way back to 2.3 leaves both too, and a
  `[fleet]` that is still in the settings is read again there, by 2.3's rules.

Adopter action: take `industry fleet` out of your scripts, and `[fleet]` out of
`industry.toml` once no host that shares the settings repository runs 2.3.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry fleet unlock [--force]` and `status` do nothing, say so and end with 0 | `command`, `flag`, deprecated | Operators and scripts; an `industry-fleet` of 2.3 or before on a laptop, which asks a host by them |
| `[fleet.<industry>]` with `factories` and `tag` loads ignored with a note | `section`, `setting`, deprecated | Settings repository authors, `industry settings check` and `cargo xtask config-check` |
| A release carries no `industry-fleet`. A way back to a release that carries it does not put it on the host | package | Who took it from a release's package |
| `industry init` makes no `/var/lib/industry/state/fleet`. One that is there is left | state | Operators who clean up a host by hand |

The exit status 75 stays: a pass of the loop, and a second `factory create` or
`factory upgrade`, end with it. No `factory-api` item changes.

### The analytics copies stay in the archive

Up to 2.3 the archive job posted each factory's analytics copy to `[warehouse]
url` and deleted it once it was taken. By the owner's decision of 2026-12-26 it
posts none any more: the copies stay in the archive, and a program that wants
the numbers reads them there. The fetch from the factory, its timer and the
archive of the cycles are as before.

Five public names stay valid until 3.0 and do nothing: `section industry.toml
[warehouse]`, `setting industry.toml [warehouse] url`, `secret
INDUSTRY_WAREHOUSE_ARCHIVE_KEY`, `sends POST [warehouse] url
/v1/analytics/<project>` and `flag industry factory archive --secrets`.

- A `[warehouse]` in `industry.toml` is ignored whatever it holds, with
  `[archive]` or without, but a value that looks like a secret is still refused,
  such as a URL with a password. `industry settings check` names it once:
  `industry.toml: [warehouse] is ignored, since 2.4 posts no analytics copy: the
  copies stay in the archive, in analytics/copies, for the program that reads
  them there; take it out of the settings repository once no host that shares it
  runs industry 2.3.x`.
- `industry doctor` does not ask for the key, and one that is set is no fault.
- `industry factory archive` still takes `--secrets` and reads nothing there. The
  usage text does not name it.
- The way back to 2.3 reads `[warehouse]` and the key again, by 2.3's rules. It
  posts the copies it fetches itself. Those in `analytics/copies/` it neither
  posts nor deletes, and the next run of 2.4 finds them there.

Adopter action: who reads the copies from `[warehouse] url` installs the
reader's own sender on the host first, before the upgrade.

#### The place, the names and how long a copy is kept

A public place, for a program on the host that reads the numbers:
`<[archive] dir>/analytics/copies/<project>-<time>.db`.

- `<project>` is the factory's name in the settings. `<time>` is when the copy
  was fetched, in Unix seconds, always ten digits, so the names of one project
  sort by age. A project's name may itself hold dashes and digits: read the time
  from the end. Where a name is taken, the copy gets the next second that is
  free.
- A file has such a name only once it is whole, and is never changed after. Any
  other name in the folder, one that ends in `.part` among them, is not a copy.
- The file is what `tehas analytics copy` wrote. Its shape and its schema
  number are tehas's.
- The folder and the files are readable by the group of `[archive] dir`.
  A reader needs nothing else of the archive, and writes nothing in it.
- After a good fetch the job deletes each copy that is older than 14 days (14
  times 24 hours) and not the last one of its month, in UTC. So it keeps every
  copy of the last 14 days, the last one of each month, and always the newest of
  each project, whatever its age. A copy whose time is still to come is kept.
  The age is by the host's clock: a run while it is ahead deletes by that time.
  The rule is the same for a project that is no longer in the settings: the run
  of any factory applies it.
- Only a plain file with such a name in this folder is ever deleted. One that
  cannot be deleted is said and does not fail the run.
- A reader takes a copy that is gone as one it cannot have, not as an error.
- The first run of 2.4 for a factory moves its copies that waited for a post in
  `analytics/pending/` here. None is dropped or written over. A run that moved
  copies deletes none; the rule above begins with the factory's next run. The
  copies of a project that is no longer in the settings stay in
  `analytics/pending/`, and each run names that folder with their number.

| Changed | Kind | Readers |
| --- | --- | --- |
| No `POST /v1/analytics/<project>` | `sends`, deprecated | The service that took the copies: its own sender reads the folder instead |
| `[warehouse]` with `url` loads ignored with a note, and `INDUSTRY_WAREHOUSE_ARCHIVE_KEY` is not read | `section`, `setting`, `secret`, deprecated | Operators, settings repository authors |
| `analytics/copies/` in the archive, and how long a copy is kept there | file, added | Programs on the host that read the numbers |
| `industry status` says of the analytics only that the last copy is older than seven days, or that its state cannot be read | log line | Operators |
| `industry-archive@.service` loads no credential | unit | Operators |

### Refine is removed

The factory starts nothing for `tehas:refine` from tehas 2.4 on
(tehas-app/tehas-factory#5992), and industry neither writes the label nor
reads it as an approval (tehas-app/tehas-industry#3472).

| Changed | Kind | Readers |
| --- | --- | --- |
| `{"kind": "refine"}` on `POST /api/<factory>/ticket/<n>/act` and `POST /annex/obeya/f/<f>/ticket/<n>/act` is a 400 with `Refine was removed. Ask for a blueprint instead, or split the ticket if it is too large for one pull request.` Nothing is written to the ticket | refusal | Obeya and the ticket's page |
| A `refine` that waited in the workshop's store, or that the code host took part of, is dropped when the store is opened. The ticket keeps its comment and its label | state file | Operators |
| Only `tehas:ready` approves an issue for the millwright. A `tehas:refine` put on after it ends that approval for the millwright until an allowed account applies `tehas:ready` again. The factory keeps the approval: its cycle starts once `tehas:refine` is off, except where the factory ends an old session of refine, which takes the approval off. `tehas:refine` alone makes no issue busy, and `industry-millwright approvals` lists an issue that has it without `tehas:ready` | behaviour | Operators and the millwright's agent |
| The history of a ticket still says who asked to refine it. Closing a ticket still takes `tehas:refine` off | none | People |

`refine` stays in the `a2ui` 2.0 catalog and in `api/chat-catalog.schema.json`
until 3.0. Nothing offers it, and its press gets the 400 above.

### A workshop without its sockets answers nobody

In 2.3 a workshop that systemd handed no sockets, or the queue's alone, answered
people itself at `[workshop] listen`. Since 2.4 the Interface's program alone
answers there.

- `industry-workshop serve` without its sockets ends with 78 and names `sudo
  industry workshop create`, which hands them over.
- `industry-workshop queue` asks on the factory's own socket alone. Where that is
  not there it asks nobody and ends with 78.
- At the address where people are answered nobody reads or moves a queue without a
  sign-in, and that holds for a caller in the container too.
- A `workshop create` that stops a workshop without its sockets leaves it off, after
  a boot too, until a run has gone through.

Adopter action: for a host with a `[workshop]`, and only where the last `sudo
industry workshop create` did not go through, for one after an upgrade that was
cut off: run `sudo industry workshop create`. `sudo industry upgrade` runs it
itself. It worked when `sudo industry doctor` has no line that says `nobody
answers people` and the workshop's page opens in a browser. A script that asks
for a queue at the address where people are answered needs a sign-in now.

| Changed | Kind | Readers |
| --- | --- | --- |
| `industry-workshop serve` without its sockets ends with 78 | behaviour | The host's owner; systemd, which starts it again every 30 seconds |
| `industry-workshop queue` without the factory's socket ends with 78 | behaviour | The millwright's skill in a chat, which has the socket; a person who runs the command by hand |
| A queue asked for without a sign-in, where people are answered, is refused with 401 | behaviour | Scripts of an adopter that asked there |
| A press on `/factory/<name>/milestones` with `action` `patch` or `release` that names no `version` is refused with 400, and nothing is made. The Interface's pages name it | status | Scripts of an adopter that press there |

Six things have been other ones since 2.3, where the Interface's program answers
people, and this page and `api/openapi.yaml` did not say so. They do now; none of
them changes in 2.4.

| Said now, so since 2.3 | Kind | Readers |
| --- | --- | --- |
| A page's live stream past its share is refused with a `429` where the share is the person's or their address's own, else with a `503`, each with one sentence and with no `retry-after`. It was a `503` with a `retry-after` in both cases. It may be asked for again, as before | refusal | Programs that keep a live stream open |
| `/relay/<annex>/<path>` with too many calls under way or live streams open is a `429`: `down` for a read or a stream, `refused` for a press, of which nothing was done. A stream was a `503` with `down` | refusal | The views that the annexes' plugins bring |
| `GET /v/<part>/<view>` for a factory whose repository the person cannot read is a `404`, as for one that is not there. It was a `403` | refusal | People who open such a link |
| A file of a view's site past the share of one's own address is a `429` with `Retry-After`. It was a `503`, which is the answer still where all places are taken | refusal | The views that the annexes' plugins bring |
| A call to `/relay/<annex>/<path>` may name the factory its view was opened for in `x-industry-factory`, and industry checks it. This page said that no call of that route has it | `header` | Annexes with a framed view |
| A plugin view that a plant's list names and the vouched set lacks is left out, as before, and nothing says so any more. The workshop's log had a line for it | log line | Operators; who builds an annex |

### park-evidence does not read the run's branch

`industry-millwright factory park-evidence <issue>` over ssh ended with two
sections, `== the run's branch against main` and `== uncommitted work in the
kept worktree`. It ends with one now, `== the run's branch and its uncommitted
work`, which says that they are not read and names the page of the factory's
manual on taking work out of a kept workspace. Over MCP the verb never gave
them. Its exit is that of the failing checks, which was the last section's.

| Changed | Kind | Readers |
| --- | --- | --- |
| `park-evidence`'s last two sections | output removed | The millwright's agent. The skill no longer sends it to them |

### A factory of 2.4 works from the spec block of an issue

A factory whose `tehas api --json` lists `lean` starts an issue only where its text has one
`pi-spec v1` block of valid JSON, and refreshes no pull request of an issue without one. Industry
asks each factory for that word and goes by the block, read by the factory's own rule.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory_api::LEAN` (`lean`) is added, and `OPTIONAL` holds it, so its length is 2 | `factory-api` const (its value and array length), added; `feature-word`, added | Callers that list the optional words. The end-to-end tests use neither |
| The files of an issue are read from `scope.paths` of its block too, beside its `[paths: ...]` lists. Where the block names a path, the code spans of the text are not read | behaviour | The start order, the refreshes and `industry-millwright overlap` |
| The hourly millwright leaves an issue without the block to a person where the factory needs one | behaviour | The people of a factory |
| Industry asks for no refresh of a pull request whose issue has no block where the factory needs one. `industry status` shows it as `declined` with the reason, and it holds no other issue | behaviour | The host's owner; readers of the snapshot's `refreshes` |

### A factory is moved to a later patch of the tehas industry carries

An industry that carries a final of tehas, vX.Y.Z, takes a factory to each later
final of X.Y too, so a patch of tehas needs no release of industry beside it.
Before anything is changed it looks at the release's own package, whose
signature it has checked:

- The lists of the plugin in `api/plugins-default` are those that industry
  carries: `operations`, `reach`, `origins`, `token_shapes` and `git_root`. The
  gateway answers each factory by its own.
- `api/requires.json` names no later industry. A package without it, or with one
  that does not read, is refused.

Where one of the two does not hold, the command ends with 78 before any drain and
names what differs, or the industry that is needed. A factory that runs the
release already is not moved, and its repair goes on. An alpha, a beta and a
candidate past the carried release are refused as before, and so is a release of a
later minor. Where industry carries a prerelease, nothing is taken past it.
A release from a checkout, and an upgrade without a drain, have no package to look
at: there a later patch is refused too.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory upgrade` and `factory create` take a factory to a later final of the minor whose final industry carries, where its package fits. Else they end with 78, and the line ends as that of a newer tehas does | behaviour, refusal, exit status | Operators, and scripts that upgrade a factory |
| `factory upgrade` and `factory create` to a release before the carried one end with 78 where its plugin asks the gateway a question that industry does not list. A factory that goes back to such a release is not refused, and the command says so. No final from v2.2.0 to v2.3.2 asks one | refusal, exit status | Operators who take a factory to a patch of an older minor that is newer than industry |
| `factory upgrade` without `--tag`, where the newest release is of a later minor, names `--tag vX.Y.N` for a patch of the carried one | words | Operators |
| `industry settings check` has no line for a factory whose tag is such a patch | log line | Operators |

### The machine is asked too whether a cycle runs

Before a command goes on that ends the cycles of a factory's machine, or may,
industry looks on the machine which `tehas-cycle@` units have a process left: as
root, in the cgroup tree of its systemd, whichever user runs them. A look that
does not find the tree is no answer. A cycle that a person typed in a shell has
no unit, and shows to the factory's own `tehas drain` alone. No exit status is
new. A planning turn is not waited for, as `tehas drain` does not wait for one
either: a stop or an upgrade can end one that is under way, as before. Before,
industry asked the systemd of the factory's user, and that in a few places
alone, and went by the factory's answers elsewhere.

| Changed | Kind | Readers |
| --- | --- | --- |
| `factory drain`, and the drain of `factory upgrade`, go on waiting while the machine shows a cycle, for 30 minutes at most as before. No answer of the machine ends them with 1 and the reason, and the drain stands | behaviour, log line | Operators, and scripts that drain a factory |
| `factory stop`, `factory adopt`, `factory upgrade` after its archive, and a `factory create` that restarts the manager of the factory's user end with 1 where the machine shows a cycle or does not answer. The refusal names the issue, what to do, and `sudo incus stop <project>`, with `--project` where `[backend] project` is set, which ends every cycle all the same | refusal | Operators, and scripts that run these |
| Where a factory answers that it never came up, `factory stop`, `factory drain`, `factory upgrade`, that `factory create` and a `factory destroy` of a machine that runs end with 1 while the machine shows a cycle or does not answer. Else they go on as before | refusal | Operators, and scripts that run these |
| Where the machine has no user of the name in `[backend] user`, `factory stop`, `factory drain` and `factory destroy` refuse with 1 as before, whatever the machine shows, and now name the setting and what to do: put the name right, or, where a create was cut before it made the user and the machine is to go, stop it by hand and then destroy it | log line | Operators |
| Where a factory is not drained and names no cycle, `factory drain`, `factory stop` and that `factory create` say `the factory cannot say yet which cycles run: a poll of it may hold the lock, a cycle may have ended without its record, or the folder of its cycles or its state store cannot be read (tehas drain on the factory names the next step)`, where `stop` and `create` said that a poll of the factory runs. The times they wait are as before | log line | Operators |

### A list of cycles that is not whole

A factory of 2.4 says `runningKnown: false` where it lists some of its running cycles only. A stale
status is no whole list either.

| Changed | Kind | Readers |
| --- | --- | --- |
| `Status::running_known` and `Status::lists_every_cycle` are added | `factory-api` field and method, added | Callers that build a `Status` by hand have the field to name; it is read from JSON as before |
| Until a list is whole again, the count of a factory's running cycles in the snapshot does not go down | behaviour | The people of a pool; readers of the snapshot |
| A factory's health page that names its cycles as not read is a stale status, as `factory_status` says it | behaviour | The people of a factory; readers of the status over MCP |
| The workshop shows no free slot and no next start from a stale status, and holds no issue as refused by it. `busy` of a factory's `slots` in the line's record does not go down until the status is not stale, but over a restart of the workshop | behaviour | The people of a factory; readers of the line's record |
| `busy_unsure` is `true` in a factory's `slots` in the line's record, on `industry status --json` too, where `busy` was counted by a stale status; it is left out else. The text says `(not sure)` behind the number | snapshot field, added; words | Readers of the snapshot and of the line's record |
| `unsure` in the queue's answer (`/api/<factory>/queue`, `industry-workshop queue`, `GET` and `POST /annex/obeya/f/<f>/queue`, and the `queue` event of `/annex/obeya/f/<f>/events`) is the reason why `next` is empty for a stale status; it is left out else. The served API `obeya` is 2.4 with it | field, added | The queue's page; the millwright in a chat; Obeya |
| A factory of 2.4 that leaves `runningKnown` out of a status that is not stale has no whole list | behaviour | The people of a pool; readers of the snapshot |
| A ticket's page says that the factory could not read all of its running cycles, where the ticket's run or update is not among them | behaviour | The people of a factory |
| A pull request from `finish/issue-<n>` counts against the factory's `wip` and gets its state label | behaviour | The host's owner; the people of a factory |

## Contract changes by date

Every pull request since v2.0.0-alpha.1 that changed this contract, the
public surface, or an answer or refusal a reader sees, by the day it
landed (OD 16). A date is that day on `v22_riphub`, in UTC. A pull
request carried by a merge train names the train's commit and
the train. The last column says whether "Changed in 2.0" above says the
change. This list says when; the sections above say what each change
means and who reads it, and win where the two differ.

| Date | PR | Change | In "Changed in 2.0" |
| --- | --- | --- | --- |
| 2026-11-25 | #1772 | Removed 1.0 settings load as ignored (car 0) | yes |
| 2026-11-25 | #1776 | Patrol removed (B62) | yes |
| 2026-11-25 | #1780 | changes_unread sample; row unread reserved for 2.2 (B77) | yes |
| 2026-11-26 | #1781 (57de3bf2) | /tickets, /releases gain `left_out: [{issue, why}]` (B78) | yes |
| 2026-11-26 | #1778 (d309aa46) | Engineer, scoring, rubrics, `cross-project` label removed (B61) | yes |
| 2026-11-26 | #1783 (7e236622) | factory-api old twins pub(crate), surface -10 (G9 A) | yes |
| 2026-11-26 | #1784 (c0bc862c) | Status::planning and StatusLines::planning become Option; whole reads (G11) | yes |
| 2026-11-26 | #1785 (0d786ed9) | [backend]/[machine] and Shaping building, surface -14 (B75, B73) | yes |
| 2026-11-26 | #1786 (df22da61) | /auth/frame and gateway pass-through become contract (B76) | yes |
| 2026-11-26 | #1790 (6b3add81) | 16 factory-api builders Why::Internal, surface -16 (G9 C) | yes |
| 2026-11-26 | #1795 (5183be37) | LimitSet::args, HostMessageSet::args pub(crate), surface -2 (G9 B) | yes |
| 2026-11-26 | #1793 (5f67947e) | [release] roll values on the surface (B26) | yes |
| 2026-11-26 | #1794 (8cab3b4d) | Obeya pin floor v1.0.0-alpha.1, below refused 78 (B71b) | yes |
| 2026-11-26 | #1799 (8525f57b) | An Obeya act answer is the ticket after the act (contract text; the samples already showed it); ask_candidates retired (B70d) | yes |
| 2026-11-26 | #1787 (c3fd3504) | Deletions close at beta.1; add-only through 2.x (B19a) | yes |
| 2026-11-26 | #1788 (29aab7b9) | Refusal sentences: four frozen, others for a person; status gives the class (B79 line) | yes |
| 2026-11-26 | #1789 (2fbf8d0e) | releases hint on a milestones change (B80) | yes |
| 2026-11-26 | #1805 (d1493151) | Concierge removed (B60) | yes |
| 2026-11-26 | #1792 (a9cd555f) | 422 among a refusal's classes | yes |
| 2026-11-26 | #1798 (9eb2952f) | A ticket hint on the stream when its acts or logbook change (B82) | yes |
| 2026-11-26 | #1801 (dafad259) | Obeya's install compares .sha256 and takes the program alone (B81) | yes |
| 2026-11-26 | #1806 (e6c43014) | The version-key rule names the answers that carry none | yes |
| 2026-11-26 | #1811 (e6ccc081) | MW_PASS_MINUTES wins over [workshop] pass_minutes (text) | yes |
| 2026-11-26 | #1816 (ddc984f4) | /change refused (409) while the ticket or its epic is built (B84) | yes |
| 2026-11-26 | #1809 (6228e66a) | om's intake says a failed save of its state on a done draft and stops the pass, as its other saves do, where it dropped the failure and went on | no; a fix, no name changes |
| 2026-11-26 | #1810 (d7f742e8) | `industry-mcp` opens millwright's tickets index read only. A path with no index is refused, naming the path and saying it is unable to open it, and no file is made, where it left an empty database there and refused it as "not millwright's index" | no; a fix, no name changes |
| 2026-11-26 | #1821 (ad8aca21) | Incus 7.6's "Instance not found" line on an exec reads as a missing machine, where it read as the guest's exit 1. A root disk usage of -1 reads in the machine port as not known, never as 0. The disk guard, which read its own state then, already said "how much of the disk the factories hold is unknown: no usage for <factory>" for it, so no answer changed there | yes |
| 2026-11-26 | #1823 (c22f742a) | `factory create`'s machine steps go through the machine port. Its start is a question bounded at 25 s, and a failed start quotes Incus's words. A failed network device write says `give the machine its own network device: ...`. A state that does not read stops the create. A memory limit is said in its largest whole unit (`4GiB`, not `4096MiB`), and one Incus would not take stops the create. `useradd` and `daemon-reload` end after 120 s | yes |
| 2026-11-26 | #1825 (853df10c) | Releases download with no credential; deploy/install loses its token flags | yes |
| 2026-11-26 | #1851 (3ac015c1) | The rules name `retired.names`'s exceptions: a setting 2.0 ignores, a secret the upgrade unsets, and a name that moved to building or internal leave the list with no `retired.names` line. New section "A factory without industry". `retired.names` takes four surface lines that had gone with no line: `command industry engineer`, `label cross-project`, `exit industry 69` and `bridge-menu-item concierge`. The internal builders' table, said twice, is said once | no; the removals themselves are |
| 2026-11-27 | #1850 (f507aba0) | Each run of `factory create`'s install and an upgrade's install on the machine has a bound: 2 h for tehas's installer, `install.sh`, `bootstrap.sh`, `tehas setup` and `tehas update`, 30 min for the rest. A run ended in the machine says `<step>: ended by its limit: <its last line>`, one the host stops waiting for `<step>: incus: no answer in <bound>` | yes |
| 2026-11-27 | #1853 (d97ae049) | The doctor and init's next lines ask `incus query .../state` where they asked `incus info`, and the doctor no longer runs `exec -- true`. A failure's text is cut at 256 characters | yes |
| 2026-11-27 | #1854 (0bd8a774) | The disk guard's cycles read ends in the machine at 75 s and its call at 120 s, where it was 90 s on the host. A command it could not run says `<command>: incus: no answer in <bound>`, where it said `incus: incus: ...`. archive's removal of its export ends after 30 min. A machine state whose disk figure does not read is said, `<factory>: its machine's state: <why>` | yes |
| 2026-11-27 | #1867 (457529ca) | The machine port's contract step: "What is internal" lists provision's machine port, its Incus adapter and its fake, and "Incus goes through the machine port" says the bounds, the failure words and what is asked of Incus. provision's internal names that went are in `retired.names`. No surface line changes | yes |
| 2026-11-27 | #1871 (4047d9e0) | The example login in two of the contract's samples (the answer press's `by`, a ticket's `author`) is a made-up name. No field or meaning changes | no; it changes nothing a reader reads |
| 2026-11-27 | #1836 (be7de581) | A command the host runner starts with no bound of its own ends after 30 min with `<program>: no answer in 1800s`, and `factory adopt`'s move of the state over ssh after 2 h. With no terminal, a command ended at its bound ends its process group with it. `industry upgrade` brings the workshop's container up to date in a unit of its own, `industry-upgrade-workshop.service`, waits for it 2 h, and says `bring the workshop's container up to date: systemd-run: no answer in 7200s: ...` when it runs out | yes |
| 2026-11-27 | #1876 (d2158166) | A machine reads as missing only on Incus's own absence lines. `Error: Project not found` faults the state read, naming the question and quoting Incus's line, where every machine read as missing: the fleet report, the destroy question and the resize check say so. The hold read and the upgrade's removal fault too | yes; the fleet report went with #1932 |
| 2026-11-27 | #1884 (eb163270) | The doctor fails with `<factory>: <why>` where a broken machine read passed the factory as not made yet. The upgrade says `cannot tell whether the workshop container is here: <why>; workshop create brings it up` where it said `no workshop container here` | yes |
| 2026-11-27 | #1879 (7bdfc8e5) | `industry doctor` and `industry init` warn when the host's Incus client has selected another project than the one industry uses. A warning only: it stops nothing | yes |
| 2026-11-27 | #1895 (354addee) | `[backend] project` (building) names the Incus project of industry's machines, and the machine lines carry `--project=<name>`. A name that is not lowercase letters, digits and `-` stops the settings. The surface gains `flag industry doctor --project`, `flag industry factory create --project` and `flag industry upgrade --project` | yes |
| 2026-11-28 | #1910 (e2c18ea5) | provision reads a factory's answer through factory-api's typed readers. The surface gains 19 `factory-api` lines: `Factory::limit_read`, `drain_read`, `drain_wait_read`, `api_read`, `status_read`, `limit_clear_ok`, `api_outcome`, `ReadFailure`, `ApiOutcome`, `Api::read`, `History::read`, `DiskCycles::read`, `Rules::read` and `factory::shown`, with their variants. The adopt probe on standard output that is not UTF-8 says `tehas api: not UTF-8` | yes |
| 2026-11-28 | #1911 (3294872d) | millwright reads through the same readers. The surface gains `Factory::status_read_any`, `Asked::run_history`, `Asked::run_history_lines`, `Status::read`, `HistoryLines::read` and `disk::Disk::read` | yes |
| 2026-11-28 | #1912 (5520bd68) | fleet, industry and industry-loop read through the same readers. The surface gains `factory::api_read_ok`, `Factory::host_message_list_read`, `Asked::run_answer`, `Asked::run_question`, `StartAsk::recorded` and `RefreshAsk::read`. Four failure lines now name the command: fleet's report (`tehas api: ssh: ...`), the loop's tick notes (`no api answer: tehas api: exit 78: ...` and `no limit read: tehas limit: exit 1: ...`) and its alerts (`host messages unreadable: tehas host-message list: ...`). Where a factory's answer is not text, the loop's api and limit notes say why it does not parse, where they said `not UTF-8` | yes; fleet's report went with #1932 |
| 2026-11-28 | #1915 (cce3e280) | init's settings phase asks the machine port for its runs on the host as a user (`HostRunner::ask_as`, `provision::host_as_user`, internal). The same commands and words | yes |
| 2026-11-29 | #1924 (406e557a, in #1941) | `industry`'s help names `answer` and `question` among the forms `millwright-gate` takes, and the words an answer's `<choice>` can be. "Borderline names" says the words a gate run carries over SSH are not on the list, and the command with `--repo` and `--state` is. The gate takes what it did | no; no name or answer changes |
| 2026-11-29 | #1932 (75e2450c, in #1946) | fleet's push and report entry points, which no command called, are gone. "Changed in 2.0" no longer names fleet as a reader of factory-api's builders and readers. 14 internal names join `retired.names`. No surface line changes | yes |
| 2026-11-29 | #1947 (3bd21c4b) | `LOWEST`'s rule says the v2.0.0 prereleases order by stage, alpha before beta before rc, then by number, so v2.0.0-alpha.1 takes every one from alpha.1 on. No code outside the tests changes | yes |
| 2026-11-29 | #1954 (9d92101f, in #1956) | A call to `usage.db` that waits for the lock takes its turn behind a caller that calls again at once, so it no longer fails with "database is locked" after its 15 s there | no; a fix, no words change |
| 2026-11-29 | #1955 (9d92101f, in #1956) | `industry upgrade` and `industry bootstrap` check a downloaded tarball against its `.sha256`, as `sha256sum` writes it, before the signature. New refusals: `<file>.sha256 is not the line sha256sum writes for <file>: ...` and `<file>: its SHA-256 is not the one <file>.sha256 names` | yes |
| 2026-11-29 | #1963 (776fa0c0, in #1967) | Each Incus write has a bound of its own. A launch and a push keep 30 min; a resize and a network device change end at 2 min, a program's push at 5 min and its move into place at 2 min, the bridge probe's launch at 5 min. The line names the write: `incus: no answer in 120s, the bound on a resize`, where it said `incus: no answer in 1800s`. The internal unbounded forms join `retired.names` | yes |
| 2026-11-29 | #1966 (776fa0c0, in #1967) | The checks fold keeps the newest run of each App, workflow, event and name (Decided 129 as amended, tehas#3251), so a newer run of the same workflow and event supersedes a failed older one. `stuck` can say `checks=unreadable` where it answered before, and the version bump's Release gate and `release.can` can refuse with `Whether the version bump can be merged is not known yet.` where they decided | yes |
| 2026-11-30 | #1992 (5aadbe89, in #1993) | `industry-millwright factory`, `industry` and `audit-agent` read the environment past a variable that is not UTF-8, where they panicked and printed it. An `MW_` variable that is not UTF-8 stops the verb with exit 78, naming the variable and never its value; any other is left out as if unset | yes |
| 2026-11-30 | #1999 (99d27850, in #2002) | A filed debug report, a factory's console on the ticket page and the debug output's answer also hide a private key block and a JWT. `workshop_sessions::scrub` and `mask_secrets` (internal) join `retired.names` | yes |
| 2026-11-30 | #2003 (af249b27, in #2005) | `file-issue` refuses through redact's gate, exit 65 as before: `new`'s title and `search`'s words too, and every shape redact knows. `holds_token` and `TOKEN_PREFIXES` (internal) join `retired.names` | yes |
| 2026-11-30 | #2004 (af249b27, in #2005) | New refusals: `/wizard/file` and `/obeya/f/<factory>/file` answer 422 to a draft that looks like it holds a secret, and `om intake` skips one. New masks: the decision comment, the chat's lines and a sender's answer, and `millwright factory`'s captured stderr | yes |
| 2026-11-30 | #2006 (25f5bc49) | A value or key in a committed settings file that looks like a secret stops the load with 78, naming the file, the place and the shape. A URL's password or query key is named by the key, not the URL. A TOML parser's message is masked and a JSON file that does not parse is refused. redact reads `sk-...@openssh.com` as an ssh key type | yes |
| 2026-11-30 | #2014 (44967b8a, in #2018) | A GitHub token's or a model key's prefix inside a word with 20 or more word characters after it stops the load in `instance.env` and `millwright.env`, as it already did in a TOML or JSON value. An expansion after the prefix still passes | yes |
| 2026-11-30 | #2015 (44967b8a, in #2018) | Obeya's added point answers 422 to a point that looks like it holds a secret, checked first, before the ticket, the sign-in and the person's right. The achievements panel's failed reads hide what looks secret on the board and on stderr | yes |
| 2026-11-30 | #2016 (44967b8a, in #2018) | `industry-millwright factory status`, `status --json` and the MCP sweep mask what they print on standard output. The gateway sends a pool's token only as a sensitive header, and a token that cannot be a header value stops the call with a recorded 502 | yes |
| 2026-11-30 | #2020 (f421ec83, in #2022) | The disk guard, the gate's `factory history` and `factory adopt` check a factory with `check_manageable`, as the loop does, and a factory that lacks a needed word is said to be not managed, in the loop's words. A 1.0.x `disk.json` whose `via` is `feature` no longer reads: the loop holds for that turn and the guard's next turn writes one that reads | yes |
| 2026-11-30 | #2021 (f421ec83, in #2022) | The warning that `GH_CYCLE_TOKEN` is set is gone. `industry upgrade` unsets it and `factory create` leaves it out, as before. `settings::obsolete` (internal) joins `retired.names` | yes |
| 2026-11-30 | #2041 (ffea9645) | The rc.1 fix-before-tag batch. adopt checks the stores with `tehas state check --json` and refuses a machine without `state-check`; `factory clean` passes the cleaner's standard error on whole; the wizard refuses a use it cannot count with 503; the relay's 502 after 120 s; remanufacture's git reads bounded; the settings clone refuses a token that is not one word; archive takes an export answer only with `api` 1 and a `next`; the App key's errors say `the app's private key`; factory-api adds `STORE_CHECK`, `store`, `factory::clean_args` and `Export` | yes |
| 2026-12-01 | #2061 (9b7189be) | A tehas that holds no label pause may leave `label` out of the status answer, and an absent field reads as not paused (`Paused`). The pause alert names each switch and its own way out: `paused by the tehas:pause label` and `take tehas:pause off on GitHub`, where they said `paused by tehas:pause on the control issue` and `take tehas:pause off the control issue` | no; an alert's words and an absent field, not named above |
| 2026-12-02 | #2115 | An Obeya release other than the one industry names is refused: `industry obeya create` stops a `[obeya.release] tag` other than `industry::COMPATIBLE_OBEYA` with 78, naming both versions, before any machine and any download | yes; the pin went with #2105 |
| 2026-12-02 | #2202 | `industry usage reconcile --from <time> --tokens <n>` is added to the surface; it exits 64, 75, 78 or 1 as the manual says. `live.json` and the health name the gateway's gaps not yet reconciled (`gaps`, `stopped` for one a stop left open), and the loop holds the month's budgets while one is open or unreconciled, or while `gaps.jsonl` does not read (#2170) | no |
| 2026-12-02 | #2233 | `industry usage reconcile --from <time>` also reconciles a gap the loop holds in its own state that `gaps.jsonl` lacks: it writes that gap, closed and stopped, with its reconcile; with `gaps.jsonl` missing it exits 1, and while `live.json` says the records fail or is stale it exits 75 for the loop's latch. `live.json`'s `records` gains `started` and `unsaved`, and the loop holds the budgets from a failure or a stale `live.json` it saw until `gaps.jsonl` holds a gap for that time, the same gateway has written every gap line, or a person reconciles it. A `gaps.jsonl` missing after a gateway that names its start holds the budgets | no |
| 2026-12-02 | #2161 | The pause is the host flag alone (the re-vendor to the signed v2.0.0-rc.1, #2149): `Status::is_paused` and the pause alert read the host flag alone, the retired control issue and `TEHAS_CONTROL_ISSUE` hold no switch, the managed floor and new factories move to rc.1, and the adopter steps name the carry once | yes |
| 2026-12-24 | #3399 | Obeya's `queue`, `releases/move` and `releases/apply` answer 403 to a person the factory takes no work from; `releases/prepare` and `releases/release` answer 409 to one who may not write to the repository | no |
| 2026-12-24 | #3399 | The model listener, the workshop's web server and the sessions' relay serve within limits: a caller past one reads a 503 with `retry-after`, or finds its connection closed, and a connection that sends no first request within 30 s, or no further one within 150 s of an answer, is closed. A file of an annex's view answers 503 with `Retry-After` while too many are under way. The gateway takes a changed `adapter_spki` after a settings pull that ends well, with no restart | no |
| 2026-12-25 | #3418 | A token the code host no longer takes ends every sign-in of the account, in each browser, except one that was opened after the code host was asked. A press answers 401 `sign in first` as before | yes |
| 2026-12-25 | #3418 | A bug or task closed as completed that is in no milestone joins the current one only when the person who opened it, or the one who closed it, is in `TEHAS_ALLOWED_LABELERS`, may write to the repository or is an App, or when a commit or a merged pull request of the repository closed it. Of more than 1,000 tickets closed since the last pass the oldest are left out, where the pass failed before | yes |
| 2026-12-26 | #3449 | The gateway answers 400 to a call under a pool's `/v1` whose path is not plain. Read with its escapes decoded once, it holds a double slash, an empty, `.` or `..` part, a backslash, a control character, a percent sign or bytes that are not UTF-8. So a model's name with an escaped slash inside goes on, and one that begins or ends with an escaped slash or holds an escaped percent sign does not | no |
| 2026-12-26 | #3449 | The gateway answers 400 to a `TRACE` and a `CONNECT` under a pool's `/v1`, and does not pass on `Cookie`, `Forwarded`, `Max-Forwards`, `Path-Info`, `Script-Name`, `Via`, `X-Envoy-Original-*`, `X-Forwarded`, `X-Forwarded-*`, `X-Host`, `X-HTTP-Host-Override`, `X-HTTP-Method`, `X-HTTP-Method-Override`, `X-Method-Override`, `X-Original-*`, `X-Override-URL`, `X-Real-IP` and `X-Rewrite-URL`, spelled with `-` or with `_`, nor the headers the call's `Connection` names | no |
| 2026-12-26 | #3449 | The gateway does not pass on an `X-Api-Key` or `Api-Key`, spelled with `-` or with `_`, whose value is the gateway key the call came with, bare or after `Bearer `, nor `Accept-Encoding` spelled with `_` | no |
| 2026-12-25 | #3442 | The workshop's relay passes on `POST .../v1/chat/completions`, `POST .../v1/completions` and `GET .../v1/models` alone, and answers 404 to any other call that has a path and is no `CONNECT` or `TRACE`, `/v1/responses` among them. A model that `models.json` gives another `api` must be set to `openai-completions` before the upgrade | no |
| 2026-12-26 | #3449 | The workshop's relay answers 400 to a request whose target has no path (`not a path the gateway can take`), a `CONNECT` and a `TRACE` (`the gateway takes no TRACE and no CONNECT`), and passes on no header that `Connection` names | no |
| 2026-12-27 | #3448 | If no answer to a model call has begun 110 seconds after the gateway has the whole call, however many model servers were asked, the gateway ends the call with a 502 that carries `x-should-retry: false`; a call that asks for its answer in one piece has 29 minutes. An answer that has begun is never ended by this. A call that ends so is recorded with usage `unknown`; it counts as 32,768 tokens against the budgets of its factory and its pool, one with a person's key against none, so a model server that hangs can use up a budget and so stop new cycles | no |
| 2026-12-27 | #3462 | `factory upgrade` and `factory create` to a tehas newer than the one industry carries, of a factory that does not run it yet, end with 78 and change nothing; `industry settings check` names a factory whose tag is newer, and passes | no |
| 2026-12-28 | #3488 | The changes that "What 2.3.1 changes" lists: exits, waits and words of the factory commands, `doctor` and `upgrade`, the words of a factory in quotes, a close in two steps, and the label with a slash at the gateway | no |
| DATE-AT-LANDING | #PR-AT-LANDING | A press of `refine` on a ticket is a 400 that names the blueprint, and writes nothing. For the millwright alone, only `tehas:ready` approves an issue, and a `tehas:refine` put on after it ends that approval (#3472) | no |

The other pull requests that touched the contract, the surface,
`retired.names` or CHANGELOG.md in that time changed none of what a reader
of the contract reads: the version and changelog of each beta (#1855,
#1875, #1896, #1905, #1918, #1968), the changelog's tests note (#1873),
the 1.0 plan's path in the rules (#1797), the changelog's runbook order
(#1791), the vendored LICENSE and NOTICE (#1965), a note in
`retired.names`'s header that the architecture script is not scanned
(#1777), internal names joining `retired.names` (#1868, #1894, and
#2001's `Secret` methods), the "Changed in 2.0" entries for the rows
this list had marked no (#1997), this list's rows through #2006 with the
secrets section (#2017), the rc.1 version and changelog (#2025), and the
rc.1 release text that carries #2041's batch, which has its own row
above (#2044), and the collapse of the duplicate removed-setting rows
(#2079).

## Appendix: notes from the first draft

The first list was read by hand from origin/main at 600049ab on 2026-11-19
(1453 names). The generator replaced it. These of its findings still hold
and are not settled elsewhere on this page:

- **No exit table per command.** The statuses are listed for the whole
  program. A command's own table needs the code to say which command a
  status belongs to, which it does not today.
- **`factory-api` had 446 lines on the list.** The trim left 340: what
  industry's other crates and the end-to-end tests use. The rest
  is `pub(crate)`, and three names nothing used are deleted
  (`retired.names`).
- **Secret names are derived** (`INDUSTRY_GATEWAY_KEY_<NAME>` upper-cases a
  name and maps `-` to `_`), so a factory's name can collide with a fixed
  key. The load refuses a developer whose key would be factory
  `dev-<name>`'s and reserves `concierge`, `chat` and `industry`. The names
  a factory may not take are #1169.
- **`[[pool.<name>.servers]] token_env`** names a secret the operator
  chooses. It must be `INDUSTRY_<NAME>`, a variable in industry's secrets;
  any other name is refused with 78.
- **The host form** (`sudo industry factory ...` without `--repo`,
  `workshop create` and `annex apply`) is a second form of the same
  commands, not listed apart.
