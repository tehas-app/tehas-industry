# Architecture of tehas-industry

The knowledge map, the contract and the departures from coding standard std4
(v2 when this page was written; std4 since 2.1)
(tehas-docs, `wiki/decisions/architecture-method.md`), with the grades.
Step I0 of `docs/plans/2026-11-21-coding-standard-v2.md` wrote it at the
fork, e0c2fdae on `refactor/coding-standard-v2`, from seventeen readers
(one per crate or module group), a completeness critic, and counts measured
again with the architecture test. Each step that moves knowledge updates
this page in the same pull request.

A count held by a check names the check (`.tehas/architecture.toml`); run them
with `python3 -I scripts/architecture.py --force`. On a pull request into
`v22_riphub`, CI's `architecture` job
(`.github/workflows/architecture.yml`) runs it with `--force --base`, and
its own tests. The questions in
`docs/architecture-review.md` apply to pull requests into that branch at
`v1` too (that file is shared and stays as copied). Other counts are lines
from a grep, so they are close, not exact. Paths are under `crates/`
unless they say otherwise. "Owner" is the module that holds the piece
today; "should" is the owner this work proposes when today's owner is none
or the wrong one.

## Knowledge map

### The code host, github.com

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| REST paths, `/graphql`, the API hosts | the gateway adapter (`github-rest-paths` 4 since the programme manager's grant of 2026-12-19: the two written floors, the root of the fixture entry since tehas-app/tehas-industry#2919, and the person's user path in the minting laws; 2 since the concierge went in 2.0, 3 since I4 slice 23. The adapter's client crate and its fake left the tree with the seventh alpha's trains, and the paths the listener makes of its own sit in their one named place, crates/gateway/src/adapter/app.rs, allowed and counted by `github-rest-paths-place` 6 since the same grant. crates/gateway/src/adapter/paths.rs, the named place of the two forwarded routes since tehas-app/tehas-industry#2618, went with tehas-app/tehas-industry#2819) | workshop/src/main.rs:1398, a test's start naming the gone `--github-api` flag with github.com's default API root (the help text stopped writing the address at v2.2.0-alpha.11); xtask/src/lib.rs:158, the codeload URL the vendoring fetches tehas's tarball from; port-site/src/entry.rs:724, the root of the fixture entry; gateway/src/adapter/tests/mint_laws.rs:2108, the person's user path in the minting laws. At e0c2fdae the callers held 109 (workshop-sync 38, millwright 25, workshop 15 and others); I4 moved each into the adapter. Outside the check's glob: deploy/install:77,81 (the installation and the token mint, a second mint in bash), .github/workflows/release.yml:164,177 and advisories.yml:51 |
| GraphQL documents | github-client (`github-graphql` 0 since I4 slice 19; 30 at the fork) | none outside the adapter; the adapter's fake refuses a document that does not fit the cut of github.com's schema in github-client/src/fake/schema.graphql (#2879) and routes the rest by query text (github-client/src/fake.rs, `fake-github-shapes` 25) |
| github.com's answer shapes (issue node, PR, timeline, repo, release) | github-client, read into tehas-ports' types | none outside the adapter since I4 (the workshop, workshop-sync, millwright, industry and the loop read `WorkItem`, `Change` and the other port types), but the stranger's reads: `anonymous::Anonymous` gives REST's issue and search answers as `Value` to the wizard (wizard/src/issues.rs, tools.rs), the written R2 departure until 2.1 |
| State and mergeable words (OPEN, CLOSED, MERGED, CONFLICTING, MERGEABLE) | the adapter, read into tehas-ports' `State` and `Mergeable` | `github-state-words` 0 since I4 (71 at the fork). Open: the check reads upper-case words in `src`; the wizard's stranger's reads compare REST's lower-case `state` (wizard/src/tools.rs:298), with `Anonymous` until 2.1 |
| The generic call shape `call(method, path, Value)` | none since I4 slice 23: github-client's `Client` went with nothing calling it, and workshop-sync's `Gh::as_person` at slice 20b | `github-calls` 5, the wizard's calls of the workshop's own routes (wizard/src/workshop.rs:135-200), which share the shape and are no call of the adapter, and `github-calls-split` 0 (62 and 30 at e0c2fdae, before I4 moved the callers onto tehas's ports) |
| github.com's HTTP statuses branched on | github-client, as named outcomes (`Outcome`) | `github-statuses` 5 (47 at the fork at fork-era paths): workshop/src/web.rs:1650,3157 and web/obeya.rs:1660,1921,1926 branch on the status of the wizard's own `wizard_api::Reply`, not github.com's; a written departure past 2.0 to 2.1 (D2, #1975): give those replies a named outcome. The check reads a fixed list of files |
| Failures read from error text ("GitHub answered 401", `is_spent`, "(404)") | github-client's message text | `github-error-text` 0 (7 at the fork), for good: the App setup's missing installation is `app::Installation::Missing` |
| The code host's URL forms, remote to owner/name | port-site's `entry` (`item_of_page`, `web_host`), over the ports' reader `item_link`, and `remote_repo` for a remote, and the host of the shipped entry, since tehas-app/tehas-industry#2927. No host is asked, so a page, a session and the loop read an address while the adapter's host is down | `github-remote-parse` 0. service-containers' `settings_repo_name` hands `remote_repo` the host git may reach, the entry's `git_root`. One reader takes the last two parts of a remote on any host, industry-host's `settings_repo`: a refusal there could stop an upgrade whose settings remote names an ssh alias |
| github.com web URLs | none | `github-web-urls` 3 since the alerts' and the sessions' links take the shipped entry's host (tehas-app/tehas-industry#2927): a sample in factory-api's tests, service-containers/src/toolchain.rs and xtask/src/lib.rs; JS again in the Interface's industry-chat-queue.model.js and milestones.js |
| The `gh` CLI's token | nobody: industry runs no `gh` (#2904, #2932) | none, `gh-token` 0 |
| The `user` and `token` files of git's credential helper | port-site `entry::git_files` (entry.rs), which also refuses a token that is not one word; gh's config.yml and hosts.yml were there before, and went with pi's login (#2932) | none: service-containers' settings steps and workshop-sync's `pull_pass` read it |
| The App's JWT, token mint, installation, scopes | github-client `app` (github-app until I7) | github-client (mint, renew); since I7 `installation_token` is the one parse of the mint answer (github-client/src/app.rs:255); `token_answer`, which had no caller, went |
| Secret name INDUSTRY_GITHUB_APP_KEY | settings/src/lib.rs:1217 (`GITHUB_APP_KEY`) | none since the rc.1 batch: github-client's second const went, and its key errors name "the app's private key" |
| INDUSTRY_GITHUB_APP_ID, 1.0's stand-in for `[adapter] app_id` | settings/src/rewrite.rs (`OLD_APP_ID`), which only the upgrade's move and unset, and the settings check's refusal, read | none since #1675: every reader asks `settings::app_id`, which reads `[adapter] app_id` alone (four places before: settings lib.rs's const and literal, github_setup.rs's own const, settings_phase.rs's literal) |
| owner/name validity | queue `split_repo` (lib.rs), which the gateway's `app::split_repo` and workshop-sync ask | queue::login `is_repo` (since I7 step 4; settings `is_repo` before), the shape of industry's own settings; the wizard's `valid_repo` went with it in 2.1 (#2745) |
| Rate-limit signals and waits | github-client: `limit` (a spent budget's words and the loops' `Notice`) and the ports' pools and ledger | meter.rs keeps only github.com's rate limit headers, for the ledger's watch (since I4 slice 23); anonymous.rs reads its own waits, with `Anonymous` until 2.1 |
| Request headers (x-github-api-version, Accept, Bearer) | github-client | the transport (lib.rs's `Http`), the ports' wire and anonymous.rs; none outside the adapter since I4 slice 23 (repo.rs, download.rs and millwright's `Gh` went) |
| The write budget per pass, refusal hold | queue/src/budget.rs, queue/src/fields.rs:183-262 | policy of the adapter held in the core (R6) |
| github.com's time format | github-client `app::epoch_of` | millwright/src/factory/read.rs:51, workshop-sync flow.rs:58,65, milestones.rs:1810, open_work.rs:758, ticket_chat.rs:871,893 (the workshop's before I7 step 9); 9 `parse_from_rfc3339` in workshop and workshop-sync |
| Pull request type | tehas-ports' `Change` and `ChangeItem` | `pull-structs` 0 since I4 slice 19 (8 at the fork) |

### Labels, markers and ticket words

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| tehas's label words | queue/src/ticket.rs (`label`), held to `vendor/tehas/host/labels.tsv` by queue/tests/it/labels.rs | `labels-tsv` 0 (the file read only there), `label-words` 0 and `label-words-prompts` 0 since I2 (19 and 11 at the fork): a usage, a question or a prompt names a label as `{label::NAME}`, and `queue::fill!` fills it from `label` when it is built (a name that is no label stops the build); the pages' `tehas:blocked by=` lines are marker text, under `markers`; skills about 154 mentions |
| Labels industry writes | queue::ticket (industry's labels, its `ALL`, `cross-project` alone, went in 2.0 with the engineer) | `industry-labels` 0 since I2 (7 at the fork): `om` and `om:<priority>` (building), and the backlog's `component:`, `severity:`, `from:millwright`, `untriaged`, `security` are its consts and builders (whether they are public is the owner's); `bug` and `urgent` in queue/src/release.rs:482,484 and workshop-sync/src/milestones.rs:153 |
| HTML comment markers | queue (blocked, ticket), millwright/src/marker.rs, industry/src/om.rs, read and written by github-client's `marker_text` and `marker_write` | `markers` 1: queue/src/order.rs:188, a floor (see Floors); its JS copy is in the Interface since tehas-app/tehas-interface#22 |
| The blocked-marker explanation sentences | queue/src/order.rs:181-232 | the Interface's industry-chat-queue.model.js (held equal by a test of workshop, tests/it/web.rs) |
| Issue type words (Feature, Bug, Task, Epic) | queue/src/fields.rs:152-174 | queue/src/milestone.rs:454, queue/src/release.rs:482, workshop-sync/src/milestones.rs:150 |
| Press kinds, ticket chat row kinds | queue::ticket::Action, workshop store ChatKind | workshop ticket_chat.rs, obeya.rs (2); assistant.rs until 2.3; the Interface's ticket_parts.rs, which draws them |
| Comment id from `#issuecomment-` | none | workshop ticket_chat.rs:413,554 |
| Issue number bound 999_999_999 | factory-api/src/lib.rs:1072 (`ISSUE_MAX`) | `issue-max` 0 since slice C9 (8 at the fork, 6 when the concierge went): the ticket API, the ticket pages and Obeya's notes read `ISSUE_MAX`, and their refusals build the bound's words from it. ticket_chat.rs's `issue_number` still takes at most nine digits, which the bound implies |
| Release tag shape and order | queue::milestone::Tag | `tag-order` 0 since #1982: each caller takes `Tag`'s parse and order, through `release_tag`, `newest_final` and `version_in` beside it |
| Cycle branch `lean/issue-<n>`, before tehas 2.4 `feature/issue-<n>`, and a finish's `finish/issue-<n>` | queue/src/pull.rs | millwright/src/factory/mod.rs (a shell glob of the older name) |
| Milestone titles, the three slots, roll and refill | queue/src/milestone.rs, release.rs | settings/src/lib.rs:2545 checks `{version}` again |

### The factory (tehas)

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| tehas's JSON answers and the api:1 gate | factory-api | factory-read's ticket.rs reads `SessionLines`, the workshop's console.rs and web/obeya.rs `SessionDetail` and `LogChunk`, and workshop-sync's flow.rs `SessionLines` and `StatusAnswer`, since I8's second part (the engineer read `Session` and `SessionDetail` from its first part until 2.0 removed it). flow.rs still passes the factory's own lines on whole, as `Value` |
| The read interface's envelopes, refusal kinds and words, and the record of a factory's road | factory-read | the facts inside stay factory-api's |
| Arguments after `tehas` | factory-api (lib.rs:1-9, factory.rs) | `tehas-argv` 0 since I6's millwright part, in argv and in shell lines; tests outside factory-api pin the command line 32 times since IND-G3 slice S4 met, 61 when IND-G1 slice 5b met IND-B16 (`tests-tehas-argv`, #1552). Callers ask through `factory::Factory`: fleet did too until its report went in #1932, millwright through its own ssh `Backend` (millwright/src/factory/backend.rs) since I6's millwright part, which refuses an issue number past `ISSUE_MAX` as every other caller does. The host steps go through provision/src/incus/factory.rs (backend.rs before IND-G1 slice 12; `backend::tehas_script` for archive.rs and lifecycle.rs's update, `Incus::cleaner` for disk.rs). Those that still take factory-api's builders and add the program's path themselves, which `tehas-install-layout` counts, are adopt.rs (and service-containers' concierge.rs until the concierge went); adopt's `state pack` on the host a factory is adopted from is the one way to a factory left beside `Backend` (`factory-one-way` 1). The builders are split between lib.rs and factory.rs. Industry's own `status --json` (gate.rs:182 parses it as the gate's own verb, workshop-sync watch.rs:846 to the gate with the reads typed through `gate_client`, millwright factory/mod.rs:60, :130, :773 and :1218) is not counted |
| The install layout on the machine (~/tehas/bin, env.sh, libexec, runuser) | should: provision/src/incus/factory.rs (provision/src/backend.rs before IND-G1 slice 12, industry/src/backend.rs before I7 step 12) | `tehas-install-layout` 18 in 5 files since the rc.1 batch (21 since IND-G3 host rows S2, 25 in 7 since IND-G1 slice 8a, 29 in 9 since the concierge went): provision/src/create.rs 9 (with `Machine::platform` and `Machine::current`, counted since the pattern took `{}/tehas/` at I6; its `runuser` line went at IND-G1 slice 5b), provision/src/adopt.rs 4 since the rc.1 batch (7 before, when it read `libexec/store` itself; industry's before I7 step 12), millwright 3 (factory/backend.rs 3, its ssh `Backend`'s login and `run` and `Ssh::tehasbot`, which ran from factory/mod.rs as a GAP before the rc.1 batch), industry-host/src/settings_phase.rs 0 since IND-G3 host rows S2 (4 before; the deploy key, the reachability loop, its failure line and the settings clone ask the machine port (`HostRunner::ask_as`), and the `runuser` line is the adapter's (`incus::argv::host_as_user`)), fleet/src/report.rs 0 since IND-G1 slice 12 (2 before, its `Ssh` Backend), factory-api src/settings_rules.rs 1 and src/tests/settings_rules.rs 1 (a test module), service-containers workshop.rs 0 since IND-G1 slice 8a (its own container's `runuser` went; industry's before I7 step 13; a run as its user is `Who::User`). Since I6's second part, the cleaner's command (`Incus::cleaner`) and a host step's `tehas` shell line (`backend::tehas_script`, for archive.rs and lifecycle.rs) are written in incus/factory.rs (backend.rs before IND-G1 slice 12) |
| tehasbot commands | none (not public in tehas) | `tehasbot-commands` 2: provision/src/incus/factory.rs:148 (backend.rs before IND-G1 slice 12) and millwright/src/factory/backend.rs:64 (`Ssh::tehasbot`; factory/mod.rs:1065 before the rc.1 batch), both with their arguments from factory-api's `factory::clean_args`. The refresh ask runs `tehas refresh` since the annex's item 11 (#1662). disk.rs takes the cleaner's command from incus/factory.rs (backend.rs before IND-G1 slice 12) since I6's second part |
| Feature words (NEEDED, OPTIONAL, PLUGIN_WORDS) | factory-api: `NEEDED`, `OPTIONAL`, the plugin words' own list `PLUGIN_WORDS` (neither needed nor optional, #1760) and each word's const, `ANSWER` and `QUESTION` among them | `feature-words` 0 outside factory-api and the surface walker (#1552); a factory-api test holds every word to `vendor/tehas/api/features.txt` (#1562). The workshop reads `START_ORDER`, `ANSWER` and `QUESTION` in one read, `watch::Ordering::features`, and answers only a factory with both `ANSWER` and `QUESTION`. `HOST_START` is in `NEEDED` (I9): every millwright start is `tehas start`, so a factory without it is not managed |
| Exit codes: 3 means "not yet" | factory-api/src/factory.rs (`Output::not_yet`, since I6) | gate-client/src/lib.rs:77, disk.rs:1025 (3 = cleaner lock); `timeout(1)` codes [124,137] at create.rs:686 and disk.rs:1021 |
| The factory MCP tool names | mcp/src/reads.rs (`FactoryTool`, the named reads beside `mcp::Client`, since I8's first part) | `mcp-tool-names` 0 (38 before I8's first part moved mcp's own verbs, the engineer and the concierge (both gone in 2.0) onto the named reads, 21 before its second part moved the workshop, workshop-sync and millwright, 2 until industry's own MCP server went in I12) |
| tehas's answer types (Versions, LimitShow, LimitState, with the known states `KnownLimitState` since #1604, LimitSet, StartAsk, RefreshAsk, and for `tehas answer` since #1562's expand step `factory::AnswerAsk` and `factory::AnswerOutcome`, with the printed answer crate-private; for `tehas question` since #1562 `factory::Question`, `factory::Offered`, `factory::QuestionKind` and `factory::QuestionOutcome`, a question made only through its one check) | factory-api | `factory-api-types` 0; the known states once, which `control::limit_known` and the events' witness both ask (#1604) |
| MCP answer shapes | factory-api/src/mcp.rs | two Status and two Planning types for one factory over two transports (mcp.rs:21 against lib.rs:210); limit words as a `String` there and an enum here. `StatusAnswer` (since I8's first part) reads each typed view once, when the answer is read (since its second part), and keeps as given only what a reader passes on: the overview's keys, an issue's lines for the debug output, and the answer whole for `industry-mcp status --json`. The free readers `status_repo`, `overview` and `cycle_issues` stay public until I9; no caller outside factory-api uses them. `SessionDetail`, `LogChunk` and the rest are typed |
| The MCP JSON-RPC transport | mcp/src/lib.rs (client) | testing/src/fake_mcp.rs (revision and error codes again). mcp/src/server.rs, the server half, went with industry's own MCP server in I12 |
| tehas's samples | `vendor/tehas/api/*`, written by `cargo xtask tehas pull` (a signed tag; on this branch, until the trio, `pull --commit` of a commit on tehas's `v22_riphub`, which the vendored job (`check --base`) takes only on a pull request into this branch) | 9 hand copies in factory-api/tests/fixtures, read on 24 lines (`hand-copied-tehas-fixtures`); about 60 vendored samples read by no test |
| Release asset names, signing rule, repo | provision/src/layout/release.rs for the names since #2029 (`tehas_tarball`, `tehas_front`, `TEHAS_FRONT`), xtask (pull) | none for the names: create.rs, industry-host/src/front.rs and xtask read them from layout; the trusted-comment rule at create.rs:888 and xtask:227 |
| The gate's request words | `industry::gate::parse` | gate-client (7 typed helpers: the factory's status, plugin skills, api, order set and clear, history of an issue since I6, and `factory_answer` since #1562's expand step), industry's own reads named and typed in gate-client since I8's second part (`industry_status`, `industry_usage`; `factory_history` until 2.3), and its `STATUS` and `LIVE` words, which the workshop's live stream sends, since #2028; millwright/src/factory/mod.rs (5); D2, #2030 |
| Start order reason "industry queue" | gate-client `ORDER_REASON`, since the rc.1 batch | none: industry's gate.rs and workshop-sync's open_work.rs read it |

### Machines and the host

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| Incus command line | provision/src/incus/argv.rs, the machine port's Incus adapter (IND-G1) | `incus-argv` 0 since IND-G1 slice 7 met slices 8 and 9 (172 when the concierge and the patrol went in 2.0): every caller acts through the machine port (`Machines`, `MachineState`, `MachineHost`, `BridgeProbe`), and the adapter, provision/src/incus/**, is the check's `allowed`. Tests pin it 3 times since the IND-G1 follow-up "one presence question" (`tests-incus-argv`, 302 when the concierge went): the adapter's own tests (provision/tests/it/incus/**, its contract samples and parity pins) are allowed; left are industry's binary tests gate.rs, journal_command.rs and lifecycle_command.rs, 1 each, which put a stub `incus` on PATH since a binary cannot be given the fake. The upgrade's check for the 1.x concierge's container asks the port's strict presence read, `MachineState::exists`, and its tests drive the fake. That read is kept apart from `state`, which reads any "not found" text as gone; #1869 gives the two one owner |
| Incus instance state JSON and "not found" text | provision/src/incus/classify.rs (`parse_state`, and the words of a missing machine, a running one, an existing one and cat's missing file) | `incus-stderr-text` 0 since IND-G1 slice 8a. lifecycle.rs, disk.rs and hold.rs read it themselves before IND-G1 slices 3 and 7, fleet/src/report.rs before slice 12; each reads the port's `Presence` and `Fault::NotFound` now |
| The process port (Runner) | provision/src/create.rs (industry's create.rs before I7 step 12) | used by 25 modules; fleet's second Runner and `System` went with it in 2.4. Since IND-G1 slice 13 it gives the machine port with no default (`Runner::machines`, `machine_host`, and industry-host's `HostRunner::host`): `System` passes the Incus adapter over this host in (`IncusMachines` over `Local`), and a test gives the fake world or the adapter over its own runner (`over_runner`) |
| Host layout (/usr/local/bin, /var/lib/industry...) | provision/src/layout/mod.rs (host/layout.rs before I7 step 10, industry/src/layout at step 10; provision took it whole at step 12, with the answers, the units and the release names, and with the fleet's directory and plan file until 2.4, so fleet/src/layout.rs, a declared copy, went) | front.rs:81, names.rs:534,537, settings_phase.rs:65, bootstrap.rs:99 |
| systemd unit names | provision/src/layout/units.rs (host/units.rs before I7 step 10, industry/src/layout/units.rs before step 12) | industry-host/src/check.rs, init.rs:20, creds.rs:244, preflight.rs, machine.rs, liveness.rs:43-44, service-containers workshop.rs (industry's before I7 step 13) |
| Secret layers and LoadCredentialEncrypted lines | industry-host/src/creds.rs (industry's host/creds.rs before I7 step 15, which brought the `elevate` lines, host/cli.rs's 5, beside the layers) | units.rs:88, check.rs:79, gateway/src/config.rs:177, create.rs:2063 |
| Release programs and tarball layout | crates/industry/src/release-programs, scripts/pack-release.sh (the pack of both packages of a release, and the pair check that the two hold the same programs, kinds, modes and bytes) | industry-host/src/upgrade.rs:19 (own list), release.yml (unchecked `-p` list) |
| Industry release asset names and repo | provision/src/layout/release.rs (host/release.rs before I7 step 10, industry/src/layout/release.rs before step 12), which holds the rule of the tag alone: which package a tag names (DS10 3.1), its name, and the trusted comment its shape signs under | scripts/pack-release.sh, deploy/install, which holds the same rule as a pattern list between its two markers and is held to the rule by provision's test `the_installer_holds_the_shape_list_to_the_rule`; fleet/src/releases.rs asked provision from I7 step 12, its copy (lines 18-38, pinned by a test) gone, until the file went at slice 23's preparation |
| Service container recipe (boot, filter, sandbox, digest) | service-containers service.rs since the wizard went in 2.1 (#2745) | annex.rs, the annex recipe (since #2527 A2; obeya.rs before it, industry's before I7 step 13), a thin call over it; wizard.rs was a near copy until it went. Open, for 2.2: #1908 takes the recipe's owner |
| Unit ExecStart flags of every binary | deploy/**/*.service | the binaries' own parsers; no test ties them |
| tehas-app repository names | none | `repo-names` 3 since slice C11: settings view/annex.rs 1 (Obeya's repository, its registry entry, since #2527 A2; provision/src/layout/release.rs before it, host/release.rs before I7 step 10; fleet/src/releases.rs's copy went at step 12, and the release repository's at #1824), settings lib.rs 2 (tehas's repository and its old name, which the settings refuse; industry-host/src/front.rs's and xtask/src/lib.rs's copies went in I10). workshop/src/report.rs's copy went at slice C11: its `REPO` reads `settings::view::annex::OBEYA.repo` |

### Settings and secrets

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| industry.toml and factory.toml layout | settings/src/lib.rs reads them, settings/src/edit.rs writes them (since I5) through settings/src/checkout.rs, which holds each file open the way the copy holds the tree and refuses a link or a file of another hand (#2357), settings/src/rewrite.rs rewrites a 1.0.x tree to the 2.0 form for `industry upgrade`, `industry settings check` and `cargo xtask config-check`, and says what an instance is (`is_instance`) (I12, pull request 1) | `settings-files` 0 (12 before I5: industry/src/edit.rs, workshop.rs, create.rs, lifecycle.rs, fleet/src/push.rs); xtask surface walks the structs |
| Which secrets the workshop's container is given, where each one's files stand, who owns them and which program reads them | service-containers/src/workshop/copies.rs (`Given`), since tehas-app/tehas-industry#3202 | `workshop create` writes a secret only where it says, and `industry secrets unset` (industry-host/src/creds.rs) takes away what it says; the guide's table under "Secrets" in deploy/README.md is written by hand |
| A factory directory's files | settings `FACTORY_FILES`, `instance_files`, `workshop_files` (since I5) | 11 joins of `instance.env` and 3 of `millwright.env` outside settings |
| instance.env keys | none in settings (no constant); settings/src/lib.rs is the check's `allowed` | `instance-env-keys` 23: factory-api/src/tests/settings_rules.rs 16 (tehas's rules sample), workshop/src/config.rs 3, provision/src/create.rs (industry's before I7 step 12), industry-host/src/adapter_app_setup.rs, industry wizard.rs; inside settings 14 literals |
| The secrets file grammar | settings/src/envfile.rs (millwright's own parser went in #2029: it reads the gateway key through `value_of`) | settings `env_value` is the reader of the shell grammar, the files tehas sources as shell, `instance.env` and `millwright.env`, a grammar of its own (arrays, here documents, several assignments on a line), with `env_assignments` beside it for a reader that needs every assignment; no read of `instance.env` goes through envfile since #2029's part D (#2433) |
| models.json shape | settings Models; since #1607 settings also makes the `models.json` pushed to a factory on the gateway (`settings::view::models`, with `relay_models` for the workshop's relay) | provision/src/create.rs `providers` and `endpoint`, which read a provider's names and endpoint for `tehas setup` |
| Login rules ([bot], case) | queue::login `same_login`, `login_fold`, `bot_login` (since I3; settings at the fork) | 20 code lines elsewhere, among them SQL in millwright/src/records/store.rs:32,37,254 (mcp/src/main.rs before #1952) |
| A login's shape | queue::login `is_login` (since I7 step 4; settings `is_login` before, and a private copy in industry host/github_setup.rs that let `--` through) | millwright `pulls::is_login` asks it for a login with the App's `[bot]` cut; mcp main.rs and workshop github.rs ask it; settings checks the App's slug with it |
| A name that can be a DNS label (a factory's among them) | queue::login `is_name` (since the messages between factories; settings `is_name` before, which still gives it out) | settings asks it for each name it reads; messages `FactoryName::new` asks it, since a core crate may not depend on settings |
| A secret's file (mode 600 or stricter with no setuid, setgid or sticky bit, a regular file, never empty), hex, the constant-time compare, random bytes and ids | settings::secrets `secret`, `owner_mode_ok` (the owner-only mode, since #1210), `hex`, `same`, `random`, `random_id` (since I7 step 4; web-kit lib.rs and util.rs before) | asked in 8 files of 5 crates since the concierge, the engineer and the patrol went in 2.0: industry-host/src/settings_phase.rs, millwright pseudonym.rs, wizard config.rs, workshop auth.rs, config.rs and web.rs (terminal.rs too, until the terminal chat went in #1671) |
| What a secret looks like: token and key shapes (the code host's prefixes, `glpat-`, `xoxb-`/`xoxp-`, `sk-`, `AKIA`, `tehasr_` of a factory's read key, private key blocks, JWTs), the value of a name that names a secret, `Bearer`, `Authorization` and a password in an address; masking (`[hidden]`), known secrets taken out (`[secret removed]`), and a value that never prints | redact (since G10 slice S1): `find`, `holds_secret`, `inside_words` (the gate's prefix inside a word, with its span, which settings' value check asks since G10 audit A1), `mask`, `Shape`, `Known` (workshop-sessions' `Scrub`, moved; its callers name it since G10 slice S2), `host_prefixes()`, `Secret`, and the shared corpus of made-up samples (`secret_samples`, `plain_lines`). An App's `ghs_` token is taken in both its forms, the newer with a JWT and its two dots, by a rule of redact's own (the list's word for its rest describes the older form only); the code host's other tokens end at a dot. A token or a JWT right behind a written escape (`\n`, `%3D`, a colour code) starts a word | The code host's prefixes and their least lengths are redact/src/shapes.rs, which `cargo xtask tehas pull` writes from the vetted list in `vendor/tehas/api/plugins-default`, and every check of the vendored folder holds it to that list; redact's test `nothing_2_1_hid_is_shown` is the floor no later list may go under (tehas-app/tehas-industry#2827). `token-shapes` 0, its max 0, since G10 slice S3 took the last two (millwright audit_agent.rs and file_issue.rs): no shape is written outside redact. Since G10 slice S2 the workshop's exits (a filed report, a console, the debug route's answer) mask with `redact::mask`, and workshop-sessions' scrub module is gone. github-client's replay takes `GITHUB_PREFIXES` since G10 slice S4 and keeps its own rule after them, any length and a word that ends at `-`, so a recording scrubs more of a token of the code host than a mask hides. Since G10 A4 (#2012, taken in 2.1) it scrubs every other shape too: after replay's own rules the recording runs `redact::find` over the text and keeps the sentinel where a span stands, so no shape redact knows, `sk-` or `glpat-` or a private key block among them, passes into a committed fixture; the corpus test takes redact's whole corpus through the scrubber. Since G10 slice S3 file-issue refuses through `holds_secret` and the audit reads `host_prefixes()` with its own any-case, any-length match. Since G10 slice S5 the decision comment, om intake, the wizard's and Obeya's filings, the chat and the factory verb's captured stderr ask redact too. By name only, not shape: settings `SECRET_WORDS`, `CREDENTIAL_KEYS`, view/push.rs `REDACTED`; since G10 slice S6 settings' load also asks redact of each value of a committed file (`secret_values`). Settings' `carries_credential` still names `Bearer`, `Basic` and a user in a URL itself. One `Secret` beside redact's, tehas-ports', held at the port (since G10 N8-2/N8-3 gateway config.rs, wizard lib.rs and provision machines/values.rs re-export redact's, and their own types went). github-client's `App::pem` and `Converted`'s `pem` and `client_secret` stay plain `String`s, left out of a hand-written `Debug`. Since G10 N8-4 (#2011, taken in 2.1) the wizard starts each child (git, vipune) from an empty environment and gives it only the names of its written allowlist (wizard lib.rs `CHILD_ENV`, `child_env`, `child_env_by`): a variable outside the list, a secret under a new name among it, reaches no child |
| millwright.env keys (MW_*) | settings (`reserved`) and millwright's `mem` (`stale_hours_ok`, `STALE_HOURS`, the reach words of `LESSON_SETTINGS`) for the words both read, with millwright's mw_env tests running the script's checks over one table against them since #2029; bash alone for the keys only the scripts read; in millwright's Rust the prefix is written once, millwright environment.rs (`OURS`, `is_setting`), since the rc.1 batch | millwright reserved.rs, mem/mod.rs; the default config dir in 5 places |
| What a gateway key is, its least length and its characters | settings `GATEWAY_KEY_MIN` and `gateway_key_fault`, which the gateway, the doctor and `factory create` ask | the rule is written out, with the least length from settings, in workshop-sessions/src/relay.rs `key`, service-containers/src/service.rs (the gateway key and a service's own) and service-containers/src/workshop.rs (the gateway key and Obeya's). The least length alone: service-containers/src/service.rs:26 `service::KEY_MIN` is `settings::GATEWAY_KEY_MIN`, re-exported at obeya.rs:210 and wizard.rs:248 |

### The network and the clock

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| Where a key may travel: https to any host, plain http only to a local address, and a URL that carries no key (`is_server_url`) | net::safe_hosts (since I7 step 3; settings/src/safe_hosts.rs and settings `is_server_url` before) | settings checks each URL of the files by its text (`key_url_problems`); the configs of gateway, mcp (lib.rs, chat.rs), wizard and workshop (config.rs, relay.rs) ask `net::safe_hosts::problem` at load. net takes the landing site's name from its caller (settings passes `INDUSTRY_NAME`) |
| A listener's limits: the connections open at once, those of one address, the time for a first head and between two requests, the pause after a failed accept | net::listen, for the model gateway, the workshop and the sessions' relay | the gateway's adapter listener keeps limits of its own (gateway/src/adapter/mod.rs); what the gateway keeps free beside its model listener is gateway/src/proxy.rs's (`kept`), held to the unit's `LimitNOFILE` by a test, and so is the workshop's in net::listen |
| The address a sign-in counts under: the header the host's proxy names it in, read from the proxy's own address with its word alone, and the share of one address | settings::bridge (`CALLER_HEADER`, `CALLER_WORD`), the Interface's program for whom it believes and the share | service-containers/src/names.rs writes both headers into Caddy's files, keeps the word out of its log and hands the workshop the word; workshop/src/inside/mod.rs gives the program the address and the word in `hello`, and nowhere else (it holds them in web/caller.rs); service-containers/src/workshop/program.rs `PAST_PROXY_SH` knows the program's log lines by their words, which a test holds to the pinned Interface's text |
| The outbound connector, which holds that rule at the address it dials | net `https`, `https_only`, `https_tuned`, `Https`, `Resolver` (since I7 step 3; web-kit/src/connect.rs before) | every outbound client builds on it: github-client, model-client, mcp, gateway, wizard, workshop |
| The wall clock, seconds since the epoch | net `now` (since I7 step 3; web-kit/src/util.rs before), until R3 injects clocks | called in 17 files of 6 crates since the concierge, the engineer and the patrol went in 2.0 (industry 5, workshop 4, wizard 3, github-client 2, millwright 2, mcp 1); `core-effects` holds it out of the core |

### Industry's own services and files

| Piece of knowledge | Owner | Also known in (counts) |
| --- | --- | --- |
| x-industry-* headers | none | `industry-headers` 7 since 2.2's relay came into 2.3 with its script in the Interface; 4 since the wizard went in 2.1 (#2745), 12 before it |
| The `/wizard/*` protocol | none: gone with the wizard in 2.1 (#2745). Obeya's withdraw and change call the workshop's `ticket_acts` with a typed `Walk`, where they named its routes by string | none |
| Host bridge answer and its limits | workshop web.rs:536 and fragment.rs | vendor/tehas/api/host-bridge.schema.json, xtask surface (reads the functions' syntax) |
| Obeya's bridge fragment poll | workshop fragment.rs, web/fragments.rs | tehas-obeya writes it |
| Service config.json (Obeya) | the reader: tehas-obeya | written untyped by service-containers obeya.rs:318 (industry's before I7 step 13); the wizard's went with it in 2.1 (#2745) |
| Event names, the envelope and the dispatcher | tehas_ports::events, re-exported by wire::events (since I4's events pull request; docs/specs/2026-11-23-industry-events.md); wire keeps the witness and a dispatcher that raises with `source` | `event-names` 0: each name is a string in tehas-ports alone |
| Gateway live.json | gateway/src/live.rs | `live-json` 7: industry-loop/src/usage.rs 4 (a private Deserialize copy; the records' health is the gateway's `records::Health` since #2211), usage_db.rs 2, industry/src/main.rs 1 |
| Gateway records file and rotation name | gateway/src/records.rs | industry-loop usage_db.rs:612-633 and usage.rs:86-98 re-derive the name |
| Workshop liveness beat | wire/src/liveness.rs (the check's `allowed` since #1981; workshop-sessions/src/session.rs before it, workshop/src/session.rs before I7 step 7) | `beat-type` 0 since #1981: the session writes and industry-loop/src/liveness.rs reads `wire::Beat` |
| Workshop line record path | workshop/src/record.rs | industry-loop/src/line.rs:15 (the path now takes the state directory from the `Probe`) |
| SQLite stores (tickets index, memory, chat.db) | millwright tickets.rs and mem/db.rs, workshop store.rs | `foreign-sql` 2 (12 before #1952 moved `industry-mcp` and its two millwright verbs' reads of the tickets index into millwright, the index's own crate, as typed reads in millwright/src/records/store.rs; 17 before 2.0 removed mcp/src/scores.rs's 4 with the engineer, and the inbox's unread count with #1813): millwright/src/mem/stats.rs 1, workshop-sync/src/activity.rs 1; skills/millwright/scripts/test.sh 40 sqlite3 calls |
| A work order's id, number, states and references, and the store that keeps them | work-orders (tehas-app/tehas-industry#2398): `id`, `rules` and `remote`. Being built and switched off: no program links it, which xtask/tests/it/work_orders.rs holds. What a ticket does to one is work-orders-sync's | `work-orders-sql` 0: no other crate queries its tables |
| pi's RPC wire | workshop-sessions/src/rpc.rs (workshop/src/rpc.rs before I7 step 7) | `pi-wire` 0 since #1981: session.rs reads pi's answers through rpc.rs's `Response` |
| The chat-completions wire | should: model-client (the client) and the gateway (the relay) | `chat-wire` 14 (40 before the model port took typed messages and tools, 51 until the concierge went, 53 before I8's first part) on role, choices, tool_calls, tool_call_id and type function: wizard tools.rs 6 (the offer tool's own `choices`), factory-api src/tests/question.rs 5 (tehas question's `choices`, quoted from its schema and samples), workshop-sessions rpc.rs 2 (pi's records carry a role), wizard store.rs 1 (a reply's buttons column). What the port left are the fields tehas and the wizard name, not the gateway's wire. Tests outside model-client and the gateway 25 (`tests-chat-wire`, 32 before the model port, 48 until the concierge went in 2.0, 56 until the engineer went): wizard turn.rs 7 and common/mod.rs 1, workshop-sessions rpc.rs 7, factory-api src/tests/question.rs 5, session.rs 2, gate-client gate.rs 1, workshop serve.rs and ticket_page.rs 1 each |
| The sentences Obeya matches in an answer's error | workshop_sync::obeya::says (since #1552; public, docs/contract.md) | `obeya-sentences` 0; held on every route by obeya_routes.rs |
| The turn loop (rounds, cuts, last call) | none | none since the wizard went in 2.1 (#2745); wizard/src/turn.rs before, once since the concierge's went |
| Exit statuses of `industry` | docs/contract.md (meanings); the consts `EX_...` in industry/src/main.rs and host/cli.rs (IND-G5 PR 2, 2026-11-27) | `exit-literals` 0 (78 before: industry/src/main.rs 67, host/cli.rs 11); api/surface-2.0.txt freezes the seven statuses |
| Refresh outcome words | wire::refreshes::AskOutcome on the snapshot (since #2028); the loop's own record keeps industry_loop::control::refresh::Outcome | none as text: industry-loop/src/status.rs maps the record onto `AskOutcome`. ~~Open: `ASKED_HOLDS` (wire/src/refreshes.rs:32) restates 2*RECHECK; D2, #2028~~ `RECHECK` is decision's since #2028: wire's `ASKED_HOLDS` is twice it, and control::refresh re-exports it |
| decision::Why texts | decision::Why (`word` for `industry status` and the log, `reason` for the factory's limit, by which `wrote` tells industry's own limits from a person's), since #2028 | none: two renderings for two readers, each word unchanged, and a test holds every variant to both |
| What the web servers share: the reply helpers, path segments, bearer parsing and the pages' modules, and, passed on from the Interface's `interface_site`, the one HTML escape and the theme | site (since I7 step 5; web-kit before) | asked by workshop, wizard, gateway, and industry-host's adapter_app_setup.rs |
| What a page is and how it is drawn: the page structs and templates, the panels, the ticket page's parts, the scripts and styles and the paths they are served at | the Interface (tehas-app/tehas-interface), `interface_pages` drawn from `interface_model`, pinned by tag in Cargo.toml | workshop/src/ui.rs, the one module that names them, which converts industry's types to the models; the wire's status, usage and live line cross as the JSON industry publishes |
| What the landing page, the chat's list, the bar and the calls of every factory say to whom | workshop/src/web/seen.rs: a `Seen` is the board as one reader may see it, and nothing that is of every factory is drawn from the board itself. Which factories a reader may read is web/readable.rs's, which asks the read gate about each (web/reader.rs) and keeps the words together. A factory without a chat is read by its own list of people (web/labellers.rs) | none: each type of the board is taken apart field by field in seen.rs, so a new field does not compile before it is looked at; workshop/tests/it/inside_seen.rs writes each out whole with the factory's name in every text, and asks every GET of the socket |
| The calls the Interface's program makes on the workshop (`/v1/hello`, `status`, `usage`, `live`, `known`, `activity`, `line`, `factories`, `annexes`, `public/<path>` for the public addresses it passes on, `people` with its `link`, `exchange` and `reads/<factory>`, `people/frame` for the code of an annex's page, `relay/<annex>/<path>` for a call of an annex's framed view, and under `f/<factory>/` `milestones`, `releases`, `held`, `ticket/<n>` and its `events`, `lines`, `events`, `queue`, `waits`, and what a person presses: `POST` on `milestones`, `ticket/<n>/act`, `say`, `waits`, `queue` and `control`), who may make them and who each is for | workshop/src/inside/, on a socket systemd hands over by the name `ui`, for the user `interface` alone; internal, both sides of one release; the answers are `interface_model`'s, filled by ui.rs, or those of web.rs that a page's script reads; beside the gate's own answer `usage` has its last line of seconds and, in `colours`, the colour that the board keeps for each model of the two; who reads a repository is web/reader.rs's to say: a gate asks `App::right_to`, and a call or a page that only wants the word asks `App::reads`; the calls of every factory are inside/board.rs's and answer from web/seen.rs; a press is read in inside/presses.rs and done by the function that web/from_program.rs calls; which public addresses are passed on, and what answers each, is web/passed_on.rs's; a framed view's call is web/relay.rs's | the header `x-industry-read-failed`, spelled in inside/mod.rs and in the Interface's `inside` crate, which the workshop does not ship: a test holds them equal; workshop/tests/it/inside.rs starts the program on it and lists how its landing page differs, inside_reads.rs holds the rest to the recorded answers, inside_presses.rs each press too, inside_relay.rs holds a framed view's call to what its annex hears, and inside_public.rs holds the passed addresses to the public list and to what the program passes on |
| Who is signed in through the Interface's program: the handle of each sign-in, the person and token behind it, the annexes' frames opened with it, when each ends and how many there may be | workshop/src/people.rs and people/frames.rs; inside/people.rs signs in and out, and web/trade.rs trades the code; web/lender.rs lends the token, web/framed.rs gives an annex's page its code | none; `Person` is workshop-auth's |
| The agent's own way to the queue, and who may ask on it | workshop/src/inside/mill.rs, on a socket for each factory that systemd hands over by the name `mill-<id>`, for the user of that factory's sessions alone (`port_site::sites::is_mill_user`); internal. workshop/src/queue_command.rs asks on it and nowhere else | none; workshop/tests/it/mill.rs holds what it reads and who is let in |
| What the annexes and the senders ask of the workshop once the Interface's program has the people's address, who may ask, and how many at once | workshop/src/inside/door.rs, on a port systemd hands over by the name `annex`; the list of its calls is `asked_with_a_key` in web/passed_on.rs, and the port's number and the address it is asked from are settings::bridge's (`ANNEXES_PORT`, `bridge`) | none; workshop/tests/it/inside_public.rs and route_snapshots.rs hold its answers |
| What the workshop's container needs for the Interface's program, which has the people's address: the program's user, its unit, the people's socket and the workshop's own | service-containers/src/workshop/program.rs, with the units in deploy/workshop/; `workshop create` makes them, and the way back to an older release takes them away. A workshop without its sockets ends with 78: workshop/src/inside/handed.rs | the names of the user, the sockets and the paths, which workshop and the Interface's program have too: workshop/tests/it/inside.rs holds them equal |
| How long an open event stream lasts | workshop/src/web/streams.rs: its `Watch` looks before each block whether the call would still answer the same person, for an annex's frame and the streams of a factory that the Interface's program opens on `ui.sock` | none |
| Markdown to HTML on the server, the one renderer | the Interface's `interface_site::markdown`, which `site::markdown` passes on (tehas-app/tehas-interface#22; site's own before) | workshop web.rs and workshop-sync ticket_chat.rs; no page script renders Markdown, which the Interface's tests hold |
| Trait vocabulary | millwright::mem (`trait_ok`, `SHAPES`) | skills/millwright/scripts/mw-env.sh:61-75 (traits in bash) |

### Changing facts and their authorities (std6 R17)

A first draft for coding standard std6 R17 (tehas-standard
`std6/coding.md` §11, `std6/repository.md` §2.1), written at ce24ee6 and
checked row by row against v2.6 (8292dcdba) by reading the code, with no
run. The tables above name who owns a piece of knowledge
written in code; this one names who owns a fact that changes while the
programs run and that crosses a seam. The authority decides each change
to the fact and creates and retires it. Many facts here are a factory's:
industry keeps a view derived from them and decides no change of its
own. A "second decider" is a place found where another module also
decides a change of the same fact, or keeps a flag that says the same
thing and can disagree with it. Paths are under `crates/`; a bare file
name is in the crate its row named last. Each is a finding for review, not yet
a decision; this list fixes none of them. The findings are tracked
in #3672.

| Changing fact | Authority | Read, or kept as a derived view, by | Second decider |
| --- | --- | --- | --- |
| A factory's limit (cycles, plan, until, reason) | the factory, via `tehas limit`, `limit set` and `limit clear` (factory-api/src/factory.rs:195-210). Industry's own limits are decided in one place, the loop: `control::limit_to_send` (industry-loop/src/control/mod.rs:226), sent by `tick` (industry-loop/src/tick.rs:1032-1036); one loop runs, held by `loop.lock` (industry-loop/src/lib.rs:60) | the loop's `Memory` (tick.rs:95-119); whose limit it is, read from its reason (control/mod.rs:165-183, provision/src/lifecycle.rs:567-569); the events' witness (wire/src/events/witness.rs:323) | none found |
| A factory drained, held or under an upgrade | the factory's limit, set by provision's lifecycle (`drain_held`, `drain_then`, `undrain`, `undrain_held`, `undrain_asked`, lifecycle.rs:650, :538, :1013, :687, :716), serialised by `change_lock` and `drain_lock` (lifecycle.rs:3775-3853) | the loop, which sends no limit to a factory whose upgrade mark is on or does not read (tick.rs:366-391); the loop's snapshot reads the hold note (industry/src/main.rs:3224-3234) | **second decider:** the same state is also written as two machine notes, the upgrade mark `user.industry.drain` (provision/src/lifecycle.rs:83-118) and the hold note `user.industry.hold` (provision/src/hold.rs:68-96). A `tehas limit clear` run on the factory itself leaves both notes on, so the loop and the status keep saying held while the factory is not (unverified by a run); #3652 |
| The disk guard's hold (every factory at 0) | provision's disk guard, `disk::hold` (provision/src/disk.rs:1165-1214), kept in `disk.json` | the loop (`hold_beside`, main.rs:3151; tick.rs:358), the decision as `DiskHold` (decision/src/lib.rs:67, :88), the status view (wire/src/status.rs:518-523) | none found |
| A pool's decision state (held for priority, stuck) | `decision::decide` (decision/src/lib.rs:290; its state at :139-160) | the loop keeps it in `Saved.pools` and `Memory` (tick.rs:138-143, :302) | none found |
| Whether industry manages a factory | the factory's `tehas api` answer, under the one rule `Api::check_manageable` (factory-api) | the loop, `Memory.managed` (tick.rs:482-493) | **second decider:** the same answer is read and cached three ways that can disagree for a while: the loop keeps its last answer when a read fails (tick.rs:482-493), the disk guard decides again each turn (provision/src/disk.rs:747), and the workshop's sync caches it for `FEATURES_EVERY` (workshop-sync/src/watch.rs:117-138); #3653 |
| What a factory runs and reports (cycles running, sandboxes, installed tag, refresh hold) | the factory, via `tehas status --json` and `tehas api --json` | the loop's `Saved` (tick.rs:305-333); the workshop's board, `Board.status` from the gate's `industry status` (workshop-sync/src/watch.rs:929-945) and `Synced.running` (workshop-sync/src/board.rs:449) | none found: two derived views, each refreshed from the factory |
| The factory's start order (`tehas order --only`) | the factory. Industry's automatic setter is the workshop's sync, `open_work::send_order` (workshop-sync/src/open_work.rs:1418), through the gate | the factory's dispatcher | **second decider:** the gate's verbs `factory order <p> --issues ... --only` and `factory order <p> clear` (industry/src/gate.rs:229-231) set the same order directly, and the next sync replaces it; #3674 |
| The administrator's queue order (pins, epics, the rest) | the workshop's store, key `order` (workshop-sync/src/store.rs:399, :693-711), changed only through `queue::apply`, `keep`, `settle` and `put_back` (queue/src/order.rs:78, :149, :209, :176) | the pages; written from workshop/src/web.rs and web/obeya.rs and the sync (workshop-sync/src/board.rs:311-314), serialised on `Tab.moves` (board.rs:484), which every writer takes (workshop/src/web.rs:3899, :4768; web/obeya.rs:627, :1218, :1255, :1345) | none found |
| A ticket's state (queued, running, held, waits) | github.com's labels, comments and history, read by one rule, `queue::ticket` (queue/src/ticket.rs:425) | the store's `tickets` and `ticket_history`, written only by `tickets::record` (workshop-sync/src/tickets.rs:240-293) | none found |
| A person's hold on a ticket | github.com's comments, under `queue::ticket::hold_live` | the store: `tickets.state` with `holds` (store.rs:1088-1107) and `read_holds` (written by `keep_hold`, store.rs:1014-1025); millwright reads github.com itself (millwright/src/hold.rs:23) | **second decider (parallel flag):** `read_holds` is written apart from `tickets.state` and `holds` (workshop-sync/src/tickets.rs:264-274), so a read whose history is cut can leave the two saying different things (unverified by a test); #3654 |
| Blocked, and what a ticket waits on | the factory: tehas's dispatcher holds on its marker and links (queue/src/blocked.rs:10-13) | queue/src/blocked.rs, a mirror | **second decider (reading):** millwright's epic chain takes the newest marker by any account, the queue only the accounts tehas counts (queue/src/blocked.rs:6-8); #1191 |
| Refresh asks and their outcomes, the refresh hold | the loop, `control::refresh::decide`, `settle` and `hold` (industry-loop/src/control/refresh.rs:519, :604, :670), kept in `Saved.refreshes` (tick.rs:328). The factory runs the refresh | the workshop's start hold through `View::refreshing` (workshop-sync/src/open_work.rs:794, :1552-1559) | none found |
| A millwright session's beat | workshop-sessions `Keeper::write_beat` (workshop-sessions/src/session.rs:814-833) | the loop, which reads the file over the machine port (industry-loop/src/liveness.rs:428) | none found; the path rule is written twice (session.rs:755-757, liveness.rs:56-58), an R1 finding; #3656 |
| Liveness verdicts and alerts | the loop, `liveness::verdicts` and `step` (industry-loop/src/liveness.rs:132, :244), kept in `liveness.json` | the workshop through status, with its own `liveness-noted` mark (workshop-sync/src/watch.rs:900-917) | none found |
| A millwright session (shift, unsettled messages, waits, merge guard holds counted) | workshop-sessions `Keeper` through the `Keep` port (workshop-sessions/src/session.rs:433-496, :631-723); the merge guard's hold itself is pi-rukas's | the store, which implements `Keep` (workshop-sync/src/store.rs:1744; its tables at :37, :92-104) | none found |
| A person's sign-in on the web (the Interface program's handle, and the token kept under it) | workshop `People`, the one store of sign-ins since 2.4 (workshop/src/people.rs:133). A sign-in ends only in `Held::end` (:116), reached from `end`, `end_refused` and `sweep` (:234, :247, :269); idle expiry is the Interface program's (people.rs:15-16). A refusal by the code host (`refused_by_provider`, workshop/src/web.rs:1731) ends every earlier sign-in of that account | the workshop's gates and the calls on `ui.sock` | none found |
| Token usage totals, a budget spent | the records: the gateway (gateway/src/records.rs, gateway/src/live.rs). The totals store `usage.db`: industry-loop/src/usage_db.rs. A budget spent: the loop (`spent_totals`, `Ledger`, tick.rs:2060-2107) | the workshop's board, usage and live copies (workshop-sync/src/watch.rs:956-1014) | none found |
| A gap in the gateway's records that holds the budgets | the gateway's `gaps.jsonl` (gateway/src/gaps.rs:320, :349) | the loop | **second copy, on purpose:** the loop keeps its own copy in `Saved.gaps` (tick.rs:339-343) so a gap the file lost still holds the budgets, and `gaps::reconcile` writes such a gap back (gaps.rs:337-344; #2211, closed). Two holders of one fact: review whether that is one authority; #3675 |
| Milestone slots and pending releases | workshop-sync's milestones pass (its writes at workshop-sync/src/milestones.rs:960-1109), kept in the store's `Releases` (milestones.rs:282-345; store.rs:854-866) | the board's `view.releases` | **second decider:** workshop/src/web/obeya.rs:1165 also changes the store's `Releases` (`chosen`, `planned`, `stays`) through `update_releases`, and :1158-1164 writes `view.releases` in the board's synced view itself, which otherwise only `board::synced` sets (workshop-sync/src/board.rs:315). Also, millwright's tracking issue (millwright/src/release.rs:1-12) records what is in a release; no code found that ties it to the milestones (unverified whether it is the same fact); #3655 |
| Obeya's annex key, made anew or started with | service-containers/src/annex_key.rs (`make_anew` :87; the record `obeya-key`, :135-163) | `create` and `doctor` | none: `KEY_MARK` in Caddy's word file (service-containers/src/names.rs:488-497) and the `ANEW` record answer two questions, whether the workshop has the new key and whether Obeya still lacks it; `looks` reads both (annex_key.rs:188) |
| What Caddy last started with | service-containers/src/names.rs (`started_with` :1263, written after a restart :1394, removed by `forget_start` :1269) | `mark_the_key` (names.rs:520-523) | none found |
| Who holds a lock | each lock's own module: the loop's `loop.lock` (industry-loop/src/lib.rs:60), a factory's change and drain (provision/src/lifecycle.rs:3775-3853), the archive (provision/src/archive.rs:1105), the gaps file (gateway/src/gaps.rs), all on `files::lock_as` (files/src/lock.rs:49). The cleaner's lock is the factory's; exit 3 says it is held (provision/src/disk.rs:989-1019) | the commands that wait on them | none found |

## Outside systems

| System | Names industry uses for it | Where |
| --- | --- | --- |
| github.com's REST and GraphQL | 2 path lines outside the adapter, all floors, and no document (I4 slice 23; 109 and 30 at e0c2fdae); about 40 REST shapes in the adapter's fake | github-client (the adapter, its fake `github_client::fake` among it); the callers reach it through tehas's ports, and the wizard through `anonymous::Anonymous`; outside the checks, deploy/install (the App token mint in bash) and the release and advisories workflows |
| github.com's web and OAuth | github.com URLs, `/login/oauth/authorize`, `/login/device/code`, `/login/oauth/access_token` (the web flow's code, the device flow's polls and a user token's refresh), `/apps/<slug>/installations/new`, manifest conversion | workshop-sync ports.rs:240-282 (`GitHubSignIn`, since I7 step 9; the workshop's github.rs:1593-1635 from step 8, auth.rs:892-905 before) and workshop-sync open_work.rs:899, industry-host/src/adapter_app_setup.rs; the device flow and the refresh in github-client's ports/identity/device.rs alone (#1846) |
| github.com's Releases | release, asset and download names; release.yml with curl and jq | github-client's ports (`CodeHost`'s release reads and downloads, ports/code_host/download.rs; github-client's own releases.rs and download.rs went at I4 slice 23); xtask; .github/workflows/release.yml |
| gh CLI, gone in 2.2 (#2932) | none is run or installed; the factory's own `tehas/shim` stays first on the `PATH` of `start` and `refresh --pr` while factories of 2.1 are driven | provision incus/factory.rs |
| tehas, the factory (CLI) | `tehas api/status/limit/drain/history/order/start/answer/question/refresh/disk/host-message/plugin skills/export/analytics copy/update/state/setup`, `tehasbot clean`, `libexec/console` | factory-api (owner), industry backend, lifecycle, tick, disk, adopt, archive, create, millwright factory adapter |
| tehas, the factory (MCP server) | `factory_status`, `factory_sessions`, `factory_session`, `factory_log`, `factory_events`, `factory_decisions`, `factory_park`, `factory_issues`, `factory_endings`, `factory_stats`; `/health` | mcp::Client, factory-api::mcp; workshop, millwright |
| tehas releases and the vendored files | `vendor/tehas`, MANIFEST (a signed tag, or on this branch an unsigned commit of tehas's `v22_riphub`), PIN (the one line industry includes), `vendor/tehas-front.pin`, `commands.txt`, `features.txt`, `renames-1.0.tsv`, labels.tsv, the kit | xtask (pull, `pull --commit`), site theme (web-kit's before I7 step 5), workshop assets, factory-api tests, industry create and host/front |
| Incus | `launch`, `exec`, `file push/pull`, `config`, `query /1.0/instances/<n>/state`, `storage get`, `list`, `network`, `profile`, `--version`, user keys `user.industry.drain`, `user.industry.hold`, `user.industry.annex`, `user.industry.install` | the machine port's Incus adapter alone (provision/src/incus/: argv.rs writes the lines, classify.rs reads the answers, transport.rs carries them, factory.rs runs a factory's own commands), since IND-G1 |
| systemd | units, `systemd-run`, `systemd-creds`, `LoadCredentialEncrypted`, `systemctl show` | argv-owners/src/systemd.rs is the argv owner (IND-G5 slice 1; provision/src/systemd.rs until #1978's remainder moved it to the argv-owners crate, which every crate may ask; the `systemctl-argv` check, 0 outside it since #1978: every caller asks it, the loop itself since the move, through its probe before); industry host, liveness, create, adopt; deploy/ |
| The host OS | `ip -j`, `/proc/self/status`, `/proc/<pid>/environ`, apt, useradd, sudoers, ufw, firewalld, iptables, ssh, scp | industry host, workshop leftovers.rs |
| Caddy | the Caddyfile, `caddy.service.d`; what it last started with: `etc/industry/caddy-started`, a digest | service-containers/src/names.rs (industry/src/host/names.rs before I7 step 13) |
| Obeya's key | what Obeya last started with: `etc/industry/obeya-key`, a digest, or `anew` or `giving` while it is to get another | service-containers/src/annex_key.rs |
| The model gateway's upstreams (OpenAI-compatible) | `/<pool>/v1/<path>`, `usage`, `prompt_tokens`, SSE `data:` and `[DONE]`, `stream_options` | gateway (proxy, usage); model-client (client) |
| The chat model, through industry's gateway | chat completions: `role`, `tool_calls`, `tool_call_id`, `type: function`, `response_format` | model-client, one prompt; its chat with tools and images went in 2.3 with the chat about a ticket |
| pi and pi-rukas | `--mode rpc`, the record types, `~/.pi/agent`, `settings.json` `shellPath`, `pi-rukas-jobs`, `<!-- pi-rukas:handoff` | workshop-sessions session.rs, rpc.rs, shell.rs (the workshop's before I7 step 7); millwright pulls.rs, factory/read.rs; industry workshop.rs (install) |
| Node, Bun, npm | `versions.env`, nodejs.org and bun release URLs, `@earendil-works/pi-coding-agent` | service-containers/src/toolchain.rs, workshop.rs (industry's before I7 step 13) |
| git | clone, fetch, ls-tree, cat-file, log, push, `GIT_ASKPASS`; for xtask also `ls-remote`, `archive`, `init --bare`, a treeless `fetch --filter=tree:0` and `merge-base --is-ancestor` | argv-owners/src/git.rs is the argv owner (IND-G5; provision/src/git.rs until #1978's remainder moved it to the argv-owners crate, which every crate may ask; the `git-argv` check, 3 outside it since then, its floors alone, 7 at #1978's first part, 15 before); the calls whose whole command is a git ask it: service-containers workshop.rs 7 (five whole-array builders and two through its own `asked`), industry-host settings_phase.rs 2, provision lifecycle.rs and create.rs 1 each; the callers that stay are named in the check's `why`: the ssh username and the wizard's apt package name, which a ruling judged to be no command words, and the workshop's apt package name, which follows the same reading, ; xtask and the workshop's main.rs ask it since #1978, and since its remainder the three crates that had no path to provision (wizard checkout.rs and remanufacture read.rs, both gone since, and millwright mem) |
| vipune | its CLI, `{results}` JSON and `version --json`, held to the vendored versions.env pin | none in industry since the wizard went in 2.1 (#2745); wizard/src/memory.rs before |
| minisign | trusted comments `tehas <tag> <file>`, `industry <tag> <file>` (the old package and the install), `tehas-industry <tag> <file>` (the new package, whose shape the rule of the tag names) | xtask, provision/src/create.rs (industry's before I7 step 12), provision/src/layout/release.rs (`verify_industry` and `verify_signed`, the check of industry's and an annex's; industry host/release.rs's before I7 step 13; industry-host/src/release.rs since step 15 keeps industry's key and `verify`), release.yml |
| tehas-obeya | `/annex/obeya/*` routes it calls with the annex key in `x-industry-annex-key` (`/obeya/*` and `x-industry-obeya` until 2.1, #2263), its bridge fragment, its config.json and `serve` argv, from the release `industry annex apply` runs | workshop web.rs and web/obeya.rs, fragment.rs, service-containers obeya.rs (industry's before I7 step 13), deploy/obeya |
| tehas-yokoten (the archive's reader, once "warehouse") | none since 2.4: it reads `analytics/copies/` in the archive; up to 2.3 `[warehouse] url`, `POST /v1/analytics/<project>` | provision/src/analytics.rs owns the layout |
| tehas-om | its outbox drafts, the `om` labels and marker, the gateway route and keys | industry/src/om.rs (building), gateway |
| the end-to-end repository | builds factory-api at a release tag | factory-api's public items |
| millwright memory, tickets index (internal stores read across crates) | table names, the memory.db path | mcp, workshop activity.rs, skills scripts |

## Ports

| Port | For what | Adapters | Fake | Our terms or the supplier's |
| --- | --- | --- | --- | --- |
| ~~github-client `Client` (no trait): `call`, `ask`, `list`, `graphql`, `mutation`~~ | gone at I4 slice 23, with nothing calling it: every caller reads and writes through tehas's ports, and the engineer read the App's login through the App's setup (`app::login`) until 2.0 removed it | | | |
| github-client `PersonTokens` (no trait yet, #1846) | a person's user access tokens of the App for their sandboxes: the device flow started and polled, a fresh access token from the refresh token kept sealed per login (`Kept`), and `due`, when a token handed out is renewed | itself, over github-client's site and its identity handle | the adapter's fake, in its own tests; nothing calls it yet, and the front door (#1847), its first caller, adds a trait for its fake when it needs one | ours: tehas-ports' `Token`, `Login` and `Outcome`, and its own `Polled` and `Fresh` |
| github-client `Anonymous` (no trait) | stranger reads, until 2.1 (R2 departures; a written departure for 2.0 by the owner's decision of 2026-11-29 (D2), #1767); its transport `Http` is the crate's own since I4 slice 23, and `Releases` and `Repo` went then | itself | testing::fake_http | the supplier's |
| Obeya's calls as a person (the workshop's `ticket_acts`, `wizard_api` until the wizard went in 2.1, #2745; Obeya's routes and `web/debug_output.rs`, on tehas-ports' `Site`, since I4 slice 20b; workshop-sync's `Gh::as_person` and `can_write` before) | who a person is to a repository (`CodeHost::facts`, `Identity::me`, `standing`), a ticket (`Board::work_item`, `Tickets::what_is`), a filing (`TicketWrites::file`, `Tickets::filed_by`), a withdrawal (`apply`), a change (`edit` since its revision), a filing's parts (`add_part`), the debug output's history and its report; a filing's problem mark (`mark`) goes on as the App under `WORKSHOP_SYNC`, for a person whose `standing` is triage or above (tehas-app/tehas-industry#3115) | github-client's `person_site` of the factory, and one of Obeya's repository for the report, on the workshop's one `Program` | tehas-ports' fake World and Faulty, behind the tests' `PersonSite` | ours: tehas-ports' types |
| ~~millwright `Gh` (github.rs:84)~~ | gone at I4 slice 16: millwright's skill verbs, batch run, tracker and file-issue read and write through tehas's ports, on github-client's sites (`GhLogin` as the operator, `app_site` as the App) | | | |
| ~~industry::github free functions (`get_as_app`, `get_anonymous`, `post_anonymous`, `repo_get`, and 13 more)~~ | gone by I4 slice 22b: the host's commands read releases, tags and tarballs through tehas's ports (`Runner::code_host_site`) and set the App up through github-client's App setup (`app`) | | | |
| industry-loop `reviews::Reader` (on tehas-ports' `Site`, since I4 slice 13) | open PRs for the wip count and refreshes | `Board::open_changes`, `Blueprints::several`, `Identity::me` on github-client's site, built by main.rs on a `Program` (the host programs' ledger, notices and tokens) | tehas-ports' fake World and Faulty | ours: tehas-ports' types |
| the milestones' reads and writes (workshop-sync `milestones::Sites` and its private `reach`, on tehas-ports' `Site`, since I4 slice 19; `ports::Forge` over `Gh` before) | the milestones (`Tickets::targets`, `TicketWrites::{new_target, edit_target, set_target}`), the tags, the closed and a release's tickets (`Board::closed_work`, `target_work`), the bump (`CodeHostWrites::propose`), its state and checks, the merge, the close and the tag | github-client's queue site for the pass and `person_site` for a press, on the workshop's one `Program` | tehas-ports' fake World and Faulty, behind the tests' `Numbered` site | ours: tehas-ports' types |
| the ticket pages' reads and presses (workshop `ticket_port`, on tehas-ports' `Site`, since I4 slice 17; `ports::Issues` before) | one ticket (`Board::work_item`, as the App narrowed to reads), whether a number is a ticket (`Tickets::what_is`), and a press (`TicketWrites::apply`, as the person) | github-client's `person_site`, one a factory, built by main.rs; the person's token is lent to it by workshop/src/web/lender.rs | tehas-ports' fake World and Faulty, behind the tests' `Counted` site | ours: tehas-ports' types |
| `ports::Orders` (workshop-sync; workshop github.rs:2304 before I7 step 9) | the start order through the gate | `GateOrders` (workshop-sync watch.rs:735) | 2 test fakes | ours |
| `ports::Floor` (workshop-sync; workshop `watch::Floor` before I7 step 9) | a factory's status, history, skills through the gate, the question a ticket waits on (`question`, `tehas question` by the gate's `factory question`, since #1562, giving a `QuestionOutcome`; a floor without it says so and no choice is offered), and a person's answer to it (`answer`, `tehas answer` by the gate's `factory answer`, since #1562's expand step, giving an `AnswerOutcome` or gate-client's `AnswerFault`, which ports re-exports beside `Floor` (`watch::AnswerFault` before), `Unknown` when the gate did not answer in time; a floor without it says so) | `GateFloor` | 4 test fakes; two record the answers and questions asked and give tehas's samples | ours |
| `console::Consoles` (workshop) | runs and logs for Obeya's console | `factory_read::Factory`, in the same module, by the road that the factory's record names | tests/it/obeya_routes.rs | ours: factory-read's `TicketRuns`, the one place that says which run of a ticket is the last, whether it is at work and what of it is not known; factory-api's `SessionDetail`, `LogChunk` and `StatusAnswer` |
| `workshop_sessions::session::Keep` (the workshop's `session::Keep` from I7's workshop prep to step 7) | what a session keeps: its lines, the answers to senders, the waits, each pi's shift, its skill reads and the merge guard's holds (ten calls) | workshop-sync's `store::Store` (the workshop's before I7 step 9) | workshop-sessions tests/it/support.rs `Kept`, in memory, which keeps what each call received as the store does; the session's tests run on it | ours |
| `workshop_sync::Hub` (since I7 step 9; named at the root since #1985) | what a pass needs of the App beyond the board: a note in a chat and a sync's order (the store), the status with its alerts' notes, the usage answer with the panel's colours, and the milestones' setups, lineup and refill (8 calls), with `board()` for the 20 calls on the kept state alone, which are `Board`'s | the workshop's `App`, each call its own method | workshop-sync tests/it/support.rs `Hubbed`, a real board and store; the passes' tests run on it, and the three that read the App's token panel stay in the workshop's watch.rs | ours; the 8 go with I11, when the passes' writes are Board's events |
| `workshop_sessions::session::Sink` (`web::Sink` before I7 step 7) | input to a millwright session | `Session` | 11 test fakes | ours |
| pi process (no trait) | one millwright agent per factory | workshop-sessions session.rs `Keeper` | workshop-sessions tests/fixtures/fake-pi | the supplier's |
| workshop-sync `Store` (no trait, SQLite; the workshop's before I7 step 9) | the workshop's durable state, 48 pub fns | rusqlite | a real store in a temp dir | ours |
| `workshop_sessions::relay::Relay` (no trait; the workshop's before I7 step 7) | pi's keyless way to the gateway | hyper | a local server | the supplier's |
| `workshop_auth::Served` (`workshop::auth::Served` before I7 step 8) | whether Obeya is on | `workshop_sync::obeya::ObeyaAccess` (auth's before step 8, the workshop's obeya.rs from step 8 to step 9), beside its `NOT_ON` sentence | none | ours |
| gate-client's named reads (no trait) | industry's services asking industry | gate-client over ssh | /bin/sh scripts | ours: the factory's reads are named and typed (I6), and industry's own too since I8's second part (`industry_status` into wire's `status::View`, `industry_usage` into wire's `usage::Answer`); `ask`, `ask_ok` and `Answer`, the checked JSON text, are private |
| `create::Runner` (provision create.rs:106; industry's before I7 step 12) | every host program; also names github.com's API root | `System` (create.rs:183) | about 20 test fakes matching argv | the supplier's: program and argv |
| `factory_api::factory::Backend`, under the `Factory` handle (factory-api factory.rs; re-exported as provision `backend::Backend`, industry's before I7 step 12) | a factory API command as the factory's user; callers use the handle's named methods (`factory-one-way` 2, adopt's source host and, until the read interface ships, its commands in factory-read) | `Incus` (provision incus/factory.rs, backend.rs before IND-G1 slice 12); millwright `Ssh` (millwright/src/factory/backend.rs), ssh to the factory's user, since I6's millwright part | factory-api tests/factory.rs; 8 industry test fakes dispatching on tehas argv | half: callers say `api()`, `limit_set(&LimitSet)`; the trait is still `run(factory, &[String]) -> Output`, with `run_input` beside it since #1562 for the one command that takes standard input, an answer in words (`Incus` has it; a backend without it says so); `tehas-reads-untyped` 32 since #1932 (57 since G3-S2 and 35 since G3-S3, both 2026-11-28): G3-S0 set 93; S1 took provision's answer reads onto the readers (the handle's `limit_read`, `drain_read`, `drain_wait_read`, `api_read`, `status_read` and `limit_clear_ok`, the gate's `api_outcome`, and the byte readers `Api::read`, `History::read`, `DiskCycles::read` and `Rules::read`, with `shown` naming a command); S2 took millwright's onto the readers (the handle's `status_read_any` and `history_read`, the asks' `run_history` and `run_history_lines`, and `Status::read`, `HistoryLines::read`, `Disk::read` and `Api::read`), and S3 took industry's, the loop's and fleet's onto the readers; the lines left are the callers' own bytes or words, which the check's `why` names |
| provision's machine port (`Machines`, the reads alone in `MachineState`, the host's side in `MachineHost`, the probe on the bridge in `BridgeProbe`; provision/src/machines/, since IND-G1) | a factory's machine and the service containers (the workshop's, Obeya's and one for each annex the settings register): their state, launch, start, stop, delete, size and network device, the hold and drain notes, a run in the machine as root or a user (`Run`, its bound and its limit in the machine), files pushed, put from a body over standard input, read and pulled, a root disk's use; the host's tools, storage pool, bridge and profile; what the bridge reaches; how long a question and each write the adapter carries within a bound of its own may take (`machines/call_bounds.rs`, since IND-G1 B1). Outcomes are `Got`/`Did` with a `Fault` (`NoAnswer` with `sent: Maybe` for a write that timed out, `Unreachable`, `NotFound`, `NotRunning`, `Refused`, `Unread`, and `Lost` for an answer lost on the way back, a write that may have happened) | `IncusMachines` (provision/src/incus/) over a `Transport`: `Local` (this host, what `System` passes in), `OverRunner` (a test's runner that answers command lines), `Replay` (recorded samples) | `FakeMachines` (provision's `fakes` feature), an in-memory world that keeps every call as a typed `Call`; one law suite runs on it and on the adapter over `Replay` (provision/tests/it/machine_laws.rs, tests/it/incus/laws.rs) | ours: no Incus word crosses the port; a guest's command is the owner module's `GuestCommand` |
| `liveness::Probe` (industry) | a command in the workshop container | provision's `Incus`, through `Incus::exec_in(container, args)`, which builds `exec <container> --` itself, so no incus argv leaves incus/factory.rs (backend.rs before IND-G1 slice 12); the impl is industry's liveness.rs since I7 step 12, so provision names no loop module | tests/it/liveness.rs | the supplier's: argv |
| `millwright::HostStart` | approve an issue from the host, for the person whose approval it carries out: every millwright start (`StartBy` went at I9) | industry `ByBackend` | millwright tests/it/run.rs (`NoHostStart`, `Host`) | ours |
| `host::prompt::Prompt` (industry) | asking a person on the terminal | Terminal, Never | common Script | ours |
| `host::github_setup::Clock` (industry) | time and sleep for a poll | RealClock | a test clock | ours |
| `om::Tracker` (industry) | find, open, raise a field report | `OnPorts`, tehas's ports (`Tickets::find_marked`, `search`, `TicketWrites::file`, `note`, `mark`) since I4 slice 21 | a unit-test Record | ours |
| journal (no trait) | host journal lines | Runner("logger") | journal test Runner | the supplier's |
| `tick::Ledger` (industry-loop, since IND-G10 S1) | what the budgets are read from: the gateway's month totals, as one typed answer (`Totals::{Known, Unreadable}`), keeping the loop's own copy of the gaps waiting (`Saved::gaps`, #2211) | `usage_db::UsageDb` (rusqlite, `usage.db` beside the records file, its rotated files and the gateway's `live.json`) | loop tests' `FakeLedger`; the budget tests also drive the real one | ours: `usage::Spending` |
| `usage_db::Store` (industry, no trait) | token totals | rusqlite | real files | ours |
| ~~millwright `GitHub` (github.rs:23)~~ | gone at I4 slice 14: the batch run reads `WorkItem`s and writes through tehas's ports | | | |
| ~~millwright `pulls::Titles`~~ | gone at I4 slice 16: titles and marks are the code host's writes on tehas's ports | | | |
| millwright `release::Tracker` (no trait since I4 slice 15) | a release's tracking issue, its parts, tags and releases | tehas's ports on the repository's site: `blueprint` and `edit` held to a revision, `what_are`, `several`, `changes`, `parts`, `latest_release`, `release`, `resolve_tag`, `recent_tags` | millwright tests/it/release.rs on World | ours |
| millwright `release::Memory` | logging a release change | `MwMem` (spawns mw-mem) | none | ours |
| ~~millwright `file_issue::Tracker`~~ | gone at I4 slice 12: file-issue reaches the adapter through `Tickets::search`, `ensure_mark`, `file`, `note` and `CodeHost::facts` | | | |
| millwright `mem::subject::Subjects` | an ask's issue and PR state | `SiteSubjects`, tehas's ports (`what_are`, `several`, `changes`) since I4 slice 15 | workshop's AllOpen; millwright tests/it/mem.rs on World | ours: `Is`, `At` and marks |
| millwright factory adapter `Tehas` (no trait) | a factory over ssh, industry-mcp and the gate | itself | fake ssh scripts | the supplier's |
| `model_client::Prompt` | one question, maybe with a schema | `Gateway` | 4 fakes | ours, but errors are `String` |
| ~~engineer `finder::FactoryApi`, `scoring::CycleApi`, `findings::FactoryReads`~~ | gone in 2.0 with the engineer: they stayed at I6 (see "Why engineer's factory traits stayed") | | | |
| `mcp::Client` (no trait) | a factory's MCP server | itself | testing::fake_mcp | ours since I8's first part: named reads (`status`, `sessions`, `session_lines`, `session`, `log`, `events`, `decisions`) into factory-api's types, failing as `McpError` (`Unavailable`, `Refused`, `Failed`, `Unreadable`); `status` gives factory-api's `StatusAnswer`, typed views read once (an object, refused otherwise). The workshop asks them through factory-read, whose `Reads` go over MCP by this client; `decisions_text` and `park_text` give `factory_decisions` and `factory_park` as one line of JSON for industry-mcp's `decisions` and `park-evidence`, which millwright asks. `call(tool, Value) -> Value` stays for `industry-mcp call` |
| `mcp::chat::Chat` | a sender's message to the workshop | itself | a fake chat server | ours |
| `millwright::Records` (`mcp::records::Records` until #1952) | millwright's decisions and inbox | `Store`, typed reads of millwright's own tickets index | none; the shapers take a test's rows | ours, in the index's own crate since #1952 |
| gateway model servers (no trait) | forwarding a pool's calls | hyper Client | fake model servers | the supplier's (adapter) |
| gateway records sink | appending usage records | a tokio writer | a channel | ours |
| `net::Resolver` (web-kit's before I7 step 3) | DNS lookup | GaiResolver | tests | ours |
| `testing::fake_host::Host` | a fake command host | itself | it is the fake | the supplier's: prefix-matched argv |
| settings (no trait) | the settings repository: settings reads and writes `industry.toml` and `factory.toml` alone (I5) | std::fs inline, 24 sites: lib.rs 14, edit.rs 4, checkout.rs 6, counted one way: the lines of each file that name a call of `std::fs::`. The edit's reads and writes go through the folders checkout.rs holds open, and the files crate's atomic write: `write_atomic_owned` keeps a root-written file the checkout user's (#2357); the copy's tree walk is rewrite.rs's | real temp dirs | ours |

Not reached through any port: the service config.json files (written
untyped, read typed). Millwright
reaches a factory's command line through `Backend` since I6's millwright
part, over its own ssh `Backend`; fleet did too from I6's second part
until its report went in #1932. What
millwright still reads over the same login with shell lines are its GAP
reads of the factory's files (the dispatcher's log, a parked run's
workspace, the agent images, the cleaner), which run no `tehas` command:
a written departure past 2.0 to 2.1 (D2, #2027), under R2 in
"Departures".

### The factory's MCP tools, named in one place

Three crates call the factory's MCP tools since the concierge and the
engineer went in 2.0: the workshop (with workshop-sync), mcp and
millwright. Named reads belong beside the transport, in the `mcp` crate
(mcp/src/reads.rs): I8. Its first part moved mcp's own verbs, and the
engineer and the concierge while they were here; its second part the
workshop, workshop-sync and millwright, which asks industry-mcp's
`decisions` and `park-evidence` verbs instead of `call`. Named reads in
factory-api would need either a transport trait of the shape `call(tool,
Value)`, which R2 rules out, or factory-api depending on `mcp::Client` and
so on hyper and tokio, which R8 rules out. `factory_api::mcp` parses the
answers and stays the owner of their shapes. The engineer's own factory
traits (`finder::FactoryApi`, `findings::FactoryReads`,
`scoring::CycleApi`), which I6 kept, went with the engineer.

### Why gate-client stays its own crate

The plan said gate-client folds into factory-api. It does not, because:

- It asks industry's gate, not a factory. Half of what it reads is
  industry's own (`status --json`, `usage --json`, whose shapes are
  wire's), so in factory-api
  it would mix industry's gate into the factory API (R1).
- It runs the gate with tokio's process and timeout. factory-api depends
  on nothing in the workspace and on no runtime (R8), and the end-to-end repository builds
  it.

Instead its reads are typed. The factory's reads are named in gate-client
and return factory-api's types: `factory_status`, `plugin_skills`,
`factory_api`, `factory_order_set`, `factory_order_clear` and
`factory_history_issue`, each with the words, the checks and the messages
the workshop had. Industry's own reads are named
too since I8's second part: `industry_status` and `industry_usage` give
wire's types (gate-client depends on wire, a shared crate). `Answer` is private and holds the gate's JSON text, checked to be
JSON. The owner decided on 2026-11-22 that gate-client stays a crate of
its own, separate and typed: I7 does not fold it into factory-api.

## Crate graph

Today's graph, then the target of step I7.

### Today

Normal dependencies on workspace crates, from each `Cargo.toml` at the
fork, with the changes since named. Lines of `src/` in brackets.

**Core** (pure decisions):

- decision (362): none
- ticket-text (565): none
- sandbox (216, since #1845): queue (for `login::is_login`). Who may enter a factory's sandbox (epic #1843): `enter`, the pure decision, and `ask`, the one question it needs, put to the identity port its caller hands it. The front door (#1847) will call both; nothing does yet
- queue (5,381; 5,116 at the fork, 5,336 at I7 step 3): none since I3 (settings at the fork)
- messages (since #662): queue (for `login`), redact (for `holds_secret`), ticket-text (for the title and the neutral pass). What one part of an industry may say to another, and what became of what it asked. Nothing calls it yet
- managers (since tehas-app/tehas-factory#3438): messages (for the names), queue (for the order, and `login`). What a manager may decide, what stands of a decision, and what a person is asked. Nothing calls it yet
- work-orders (tehas-app/tehas-industry#2398): none. What names a work order, what a reference of one is, and which state may follow which. Its `store` and `schema` keep them in a SQLite file of its own (ring, rusqlite, serde), so it is no pure crate as a whole, and the core's globs do not read it. It reads no clock: each call is given the time. Being built and switched off: only work-orders-sync calls it
- work-orders-sync (tehas-app/tehas-industry#2398): work-orders. What the tickets of a site do to the work orders: which get one, what changes on one, and what is left for a person. It writes to the store it is handed, and reads no settings, no site and no clock. Being built and switched off: nothing calls it
- control (649) is industry-loop's `control` module since I7 step 11, a module of a shell crate: see industry-loop below. The core globs follow it, and `loop-control-inward` holds it to the core's uses

**Shared types and helpers:**

- argv-owners (since #1978's remainder; provision's systemd.rs and git.rs): none, std only. The argv owners of systemctl and git, a leaf so every crate that runs either program may ask it: provision, industry-host, industry-loop, service-containers, the workshop, xtask and millwright name it
- factory-api (5,707): none. Since I7 step 14 it holds `factory::REFRESH_TIMEOUT`, the bound on `Backend::refresh` (provision's backend's before), which the backend and the loop's `REFRESH_WITHIN` read
- wire (2,247 since I11's second pull request, which added `events` to the status view, read one envelope at a time, `View::news` and `Envelope::id`; 2,151 since I11's first pull request, which added the `events` module: the names, payloads, envelope and dispatcher of industry's events, and the witness that builds them from the loop's reads; 732 before it; 713 before I7 step 12, which added `stamp`, the alerts' time stamp the disk guard and the status view write too, 719 before step 14, which added `disk::Frozen::line`, provision's `frozen_line` before, so the loop names no provision module): decision (since #2028, for `RECHECK`), factory-api, queue (and chrono; serde_json for its tests). The events sit here because the dispatcher is shared: industry-loop raises from the tick, the industry binary builds the dispatcher at its wiring, and the workshop relays to its `/obeya` stream the envelopes it reads from the status view (`View::news`, `Change::Event`); wire is the shared crate below all three, and `shared-inward` holds it to no settings, adapter or shell crate
- settings (8,447 since 2.0 removed the concierge, 8,900 since 2.0 removed the engineer's view; 9,290 since step 16's Obeya view, 9,174 before it with #1607's `view::push`; 9,008, 634 of them unit tests in src/tests.rs, edit.rs and rewrite.rs, since step 16's private items; 8,375 before them, 8,360 before #1609, 8,190 before I7 step 16, 8,414 before #1605, 8,143 before I12 PR 1, 7,777 at the fork, 8,023 at I7 step 3, 8,069 before step 12): decision, queue (since I3, for `bot_login`; since I7 step 4 also `is_login`, `is_repo`, `is_tag`), net (since I7 step 3, for the safe hosts), redact (since G10 slice S6, to ask whether a committed value looks like a secret). It holds web-kit's secret readers as `settings::secrets` since I7 step 4, and the file lock (`lock_as`, `Held`, `Locked`, industry's lib.rs before) since step 12, beside `write_atomic`: the loop, om, the millwright, the archive and the history take theirs there. Since I12's first pull request it owns the 1.0.x-to-2.0 config rewrite (`settings::rewrite`, `rewritten_copy`, `unused_secrets`) and what an instance is (`is_instance`), and one private reading of a tree's factories (`factory_dirs`) that `load_each` and the rewrite share: industry's upgrade and settings check and xtask's config-check call it, and hold no copy of the keys. Since I7 step 16 a consumer reads its part through its own view, `settings::view::<consumer>`, a narrow type built from a loaded `Settings`: the fleet's is `view::fleet::Fleet` (`[fleet]`, each factory's planned tag and the backend's user), which only tests build since #1932, and `[obeya]`'s two consumers, Obeya's container in service-containers and the workshop (its `ObeyaAccess`), through `view::obeya::Obeya` (`[obeya]`, the factories it is on for, the workshop's URL and port, the gateway's URL, the image, the bridge and the app; none without `[obeya]`). The engineer's view, `view::engineer`, went with the engineer in 2.0. A section read whole by one consumer has its loaded type in that view's module (`view::fleet::Industry`, `view::obeya::Section`). Since step 16's last pull request the `fleet` and `obeya` fields of `Settings` are `pub(crate)`, so the views are the only way in, and the five tests in gateway, industry-loop and provision that built a `Settings` by hand load the example tree. `view::obeya::Section` and `view::fleet::Industry` stay public, named by the views' own public fields. `settings-root-items` holds lib.rs's public items (132 since #2021, 133 since 2.0 removed the concierge, the engineer and the patrol; 162 since Obeya's view; 166 after the private items and #1607, 212 after the first views, 215 before them; the plan's aim is under 60) and `settings-items` the whole crate's (222 since #2021, 223 since 2.0's removals; 242 since Obeya's view; 234 before it, 280 after the first views, 270 before them). Step 16's second pull request made the items no other crate names private, 45 at the root and 8 in the modules, and took out 2 unused consts: the loader's checks, the `*_DEFAULT` and `*_MAX` bounds, the models.json helpers, the text edits and the rewrite of each file. Their tests moved into unit tests beside them or reach them through the public function that uses them. Public with no other crate naming them: what xtask's surface generator reads (the file lists, `ROLES`, `DEFAULT_ROLE`, `alert_span`, the secret-name prefixes), types a public field or signature names, `front`, which only settings' own tests call (`release_parse` went at #1663, `deploy_gate` at #1668), and the targets of doc links. `[engineer]` is read only to say it is ignored, a private `Gone` field since 2.0. `[obeya]` has readers that ask only whether it is there (industry-host, service-containers' workshop container, `bridge::obeya_door`): `Settings::obeya_on` is theirs. The plan's step 16 has the consumer map. Since #1607 it owns a factory's pushed form, in the view `settings::view::push`: `instance_env` with `Pushed` (the `[models]` lines, the acting app, the millwright's app, the size's `MAX_CYCLES` last), `files` (which of the factory's files reach its instance), `models` (industry's gateway copy) and `acting_app_id`; provision's create and upgrade and xtask's `config-check --render` call them, so the render shows what is pushed
- redact (814, since G10 slice S1; 800 before G10 N8-2/N8-3): none, std only. The one owner of what a secret looks like (the knowledge map's row), a leaf so every crate can ask it, github-client included (since G10 slice S4), which names no settings. It holds workshop-sessions' known secrets (`Known`, `Scrub` there until G10 slice S2, when its callers came to name it and scrub went)
- net (416, since I7 step 3; web-kit's connector and clock, settings' safe hosts): none
- site (1,146, since I7 step 5; web-kit's replies, gzip, modules and theme, 563 lines, and the workshop's markdown.rs, 581): none. web-kit (911 at the fork, 644 at I7 step 3) is gone; it named settings at the fork, none since step 3
- testing (3,192; `FakeRead`, a factory's read interface, since tehas-app/tehas-industry#3402; `ReadCommands`, the factory's commands for it, held to the factory's own programs by one table of scenes, `cargo xtask scenes <folder of the programs>`, since tehas-app/tehas-industry#3401; 2,903 at the fork, 3,009 before I7 step 12, which moved the fake GitHub of industry's tests/it/common in as `fake_github_app`, so provision's tests and industry's share it): none (dev only)

**Adapters:**

- github-client (53,226 since G10 slice S4, 25,917 of them its tests in src/tests and src/ports/tests; 3,142 at I7): files, net, queue, redact (redact since G10 slice S4, for github.com's token prefixes; queue since slice 5b, for the names of industry's own markers; github-app folded in as `app` at I7; web-kit before I7 step 3)
- gate-client (134): factory-api, wire (since I8's second part)
- model-client (190 since its chat with tools and images went in 2.3 with the chat about a ticket, 400 before): net, redact (since G10 N8-2/N8-3, for `Secret`) (web-kit before I7 step 3)
- mcp (1,658 since #1952 moved `industry-mcp` and its records into millwright; 3,385 since `industry-mcp failing-scores` went with the engineer in 2.0, 3,904 before it, 4,809 before industry's own MCP server went in I12): bounded (the quotes round what a factory wrote), factory-api, net (queue and settings until #1952, which moved `industry-mcp` and its records into millwright; site until I12, for the server's bearer; web-kit until I7 step 5)
- factory-read (since tehas-app/tehas-industry#3400): factory-api, files (the atomic write of a factory's record), mcp (the other road of `Reads`, until MCP goes), redact (for `Secret` and the mask). The answers, refusals and set-up commands of a factory's read interface, its HTTPS client, and the record of the one road a factory's reads go
- gateway (2,250): net, redact (since G10 N8-2/N8-3, for `Secret`), settings, site (web-kit until I7 step 5)

**Shell and features:**

- millwright (15,796): factory-api, factory-read (since tehas-app/tehas-industry#3401, by which `industry-mcp` reads a factory by the road of its record), github-client, mcp (since #1952, the words and the printed lines of `industry-mcp`), model-client, net, queue, redact (since G10 slice S3), settings, wire (rubrics until the engineer went in 2.0, its trait vocabulary in `mem` since; web-kit until I7 step 4). The engineer (4,438) and rubrics (586) went in 2.0
- workshop (17,072 at rc.1; 16,354 at I7 step 9; 36,685 at the fork, 36,658 before markdown.rs went to site at I7 step 5, 36,073 before the sessions went to workshop-sessions at I7 step 7, 31,408 before the sign-in went to workshop-auth at I7 step 8, 30,629 before the GitHub sync went to workshop-sync at I7 step 9): factory-api, github-client, mcp, model-client (until 2.3), net, queue, redact (since G10 slice S2; for `Secret` too since G10 N8-2/N8-3), settings (for Obeya's repository too, `view::annex::OBEYA.repo`, since #2527 A2, when the dependency on provision for `layout::release::OBEYA_REPO` went), site, ticket-text (for its list of the characters a person cannot see), wire, workshop-auth, workshop-sessions, workshop-sync (dev: millwright, rusqlite, serde, testing; gate-client until I7 step 9; web-kit until I7 step 5)
- workshop-sessions (4,555, since I7 step 7, less the feed at the grant pull request; the workshop's session, rpc, pacer, shift, ask, scrub, scratch, shell, leftovers, relay and line, and `Sink` from web.rs; 4,487 since G10 slice S1 moved scrub's known secrets to redact; 4,093 since G10 slice S2, where scrub went and its callers ask redact): net, queue, redact (since G10 slice S1), settings (dev: testing). It names no site: `line::shown`, the one reader of the Markdown renderer, stayed in the workshop as `web::shown`
- workshop-auth (533 since 2.4, when the sessions by cookie, the hand-offs and the frames by a cookie's session went with the workshop's own web server; 1,273 at I7 step 8, when it was made of the workshop's auth.rs and presence.rs): redact (since G10 N8-2/N8-3, for `Secret`), settings. What the workshop and workshop-sync both know of a signed-in person: `Person`, `Ends` (the sign-ins that ended lately), `Trades` (the places to trade a code in), `Sites` (the names of the workshop's sites), a frame's verifier, `Served`, and presence. It names no client of the adapter and holds no forge settings. The sign-ins themselves are the workshop's people.rs, and the browsers' sessions the Interface's.
- workshop-sync (14,478, since I7 step 9; the workshop's github, fields, milestones, ticket_chat, tickets, progress, flow, obeya with obeya/says, news, watch, store, the read halves activity and liveness, board and ports; the read half achievements and assistant until 2.3): base64, bounded and factory-read (since tehas-app/tehas-industry#3402), chrono, factory-api, gate-client, github-client, mcp, model-client (until 2.3), net, queue, redact (since G10 slice S2; for `Secret` too since G10 N8-2/N8-3), rusqlite, serde, serde_json, settings, site, tokio, wire, workshop-auth, workshop-sessions (dev: testing). It names no workshop: board.rs keeps `Known` (pages.rs's before) and the usage answer (`Usage`, `Book`, `SLOTS`, usage.rs's before), and the passes in watch.rs reach the board through `Hub::board` and the App through `watch::Hub` for the 8 calls that need it, which the App implements
- industry-loop (6,112; 647 before I7 step 14. Since I7 step 11 crates/control renamed, its lines as the `control` module; since step 14 industry's tick, status, alerts, liveness, line, reviews, usage, usage_db and refused, and in lib.rs the loop's lock and files, `lock`, `load`, `save`, `save_status`, `save_liveness`, `load_status`): chrono, decision, factory-api, futures-util, gateway, queue, rusqlite, serde, serde_json, settings, tehas-ports (since I4 slice 13, the reviews read through the ports, in place of github-client), tokio, wire (dev: testing). It names no net, which the plan's table gave it: nothing moved reads the clock or the connector. It names no provision, which names it for D3: the loop drives a factory through factory-api's `factory::Backend`, and the disk guard's hold comes in from main.rs in `tick::StateDir`, read with `provision::disk::hold_beside`. It names no service-containers: the workshop's container and state come in through the liveness `Probe`, which industry's `WorkshopProbe` implements. It names no industry-host, service-containers or industry (`industry-loop-inward`, 0)
- provision (8,656, since I7 step 12, 8,603 before step 13, which brought the check of a release file's signature, `layout::release::verify_industry` and `verify_signed`, from industry's host/release.rs; industry's create, adopt, lifecycle, hold, journal, archive, analytics, history (until 2.3), disk, backend.rs and github.rs, and the layout module; since step 14 `disk::hold_beside`, the hold the loop's caller reads beside the loop's state, tick.rs's `disk_hold` before): factory-api, github-client, industry-loop (`limit_known` alone, D3; held by `provision-loop`, 1), net, queue, redact (since G10 N8-2/N8-3, for `Secret`), settings, wire, and minisign-verify since step 13 (dev: testing, decision). It names no industry-host, service-containers, fleet or industry (`provision-inward`, 0)
- service-containers (4,998 since I7 step 13; industry's workshop, wizard, obeya and toolchain, and host/names.rs as `names`, with each container's units): files (since #3224, the lock the proxy's names are written under), github-client, provision, queue (`login::is_repo`), settings (patrol until the patrol went in 2.0) (dev: tehas-ports, testing, base64; wizard until it went in 2.1, #2745). It names no site: nothing moved renders a page. It reads no host record: main.rs reads the skills repositories and passes them in as `workshop::Skills`. It names no industry-host, industry-loop or industry (`service-containers-inward`, 0). `workshop-skills` stays in crates/industry/src, read by relative path, beside `release-programs`, which the packer reads too
- industry-host (4,917, since I7 step 15; industry's host/ modules but cli.rs: bootstrap, check, creds, front, github_setup, init, machine, preflight, prompt, release, settings_phase, skill_repos and upgrade, and ops.rs): github-client, net (`now`, for the clock of the adapter's app setup, until R3), provision, queue (the tag order, `login::is_login`), service-containers, settings, site (the one HTML escape, for the page of the adapter's app setup, and `callback`, the sign-in's address), and base64, rpassword, serde_json, sha2 and toml (dev: testing). It names no fleet, which the plan's table gave it: nothing moved reads it. It names no industry, industry-loop or feature crate beside it (`industry-host-inward`, 0): the version an upgrade compares a release with comes in from `host::cli` as `upgrade::run`'s `current`. The `elevate` lines (the `systemd-run` arguments that load the layers) went from host/cli.rs to creds.rs, since the upgrade uses one. The modules moved still public (14), so the crate's surface is wider than the table's seven names until its tests are written against its root (step 17). `release-programs` stays in crates/industry/src, read by relative path, since the packer reads it too
- industry (5,079 at rc.1; 4,714 since I11's first pull request; 4,700 before it; 29,034 at the fork, 28,552 before I7 step 12, 20,124 before step 13, 15,085 before step 14, 9,607 before step 15, which moved the host's modules to industry-host): industry-host (since I7 step 15), industry-loop (control until I7 step 11), factory-api, fleet (until 2.4), github-client, millwright, net, provision (since I7 step 12), queue, service-containers (since I7 step 13), settings, ticket-text, wire (again since I11's first pull request, to build the events' dispatcher in `run_loop`) (dev: base64, gateway, mcp, rusqlite, testing; decision, gateway and wire were dependencies until I7 step 14; base64, rpassword, site and toml until I7 step 15; concierge and wizard until I7 step 13, patrol a dependency until then; engineer until it went in 2.0; web-kit until I7 step 5). It keeps `WorkshopProbe`, the liveness `Probe` on the workshop's container, since the container's names are service-containers'. It keeps `host::cli` (the host's commands, parsed and run, and `is_root`), and this program's version and tag at its root, `industry::version()` and `industry::tag()`, which it gives the crates that install or compare a release
- xtask (4,602; 4,428 before I12 PR 1): factory-read (since tehas-app/tehas-industry#3402, for the record a hop's host has), settings (since I12 PR 1, for the config check), site (web-kit until I7 step 5)

**R8 breaks in the graph:**

- At the fork queue depended on settings for `same_login` alone (queue/src/blocked.rs:217,229, ticket.rs:293). I3 moved the login rule into queue::login and every caller asks it there, so the break is gone.
- control depends on factory-api and reads tehas's `Status` fields in `observe` (industry-loop/src/control/mod.rs:11,35-84, control/src/lib.rs before I7 step 11), its `Limit` and `LimitSet` (mod.rs:97-140) and `tehas refresh`'s exit outcomes in `refresh` (refresh.rs:23,448-484). A status type of control's own would copy most of `Status`, so I3 left it to I7, which folds control. At I7 step 11 crates/control became industry-loop, a shell crate, with its code as the `control` module, so the edge is industry-loop's and `core-inward` fell from 1 to 0. That is a move, not a fix: the module still reads tehas's types, and the use stays as a written R8 departure (under "Departures", R8). `loop-control-inward` (0) holds that the module uses nothing else outside the core.
- queue takes github.com's issue node as `Value` (blocked.rs:130-319) and control parses github.com's mergeable words (industry-loop/src/control/refresh.rs:54-66): supplier shapes inside the core, though no import shows it (`core-untyped` 8, `core-supplier-words` 23). Both gone in I4: queue's at slice 6, control's at slice 13, where the refresh scheduler reads the port's `Mergeable` and marks (`core-supplier-words` 0).
- At the fork rubrics read its directory itself (`load_dir`), and only tests called it. Since I3 the caller read the files and `RubricSet::from_files` parsed them (`core-effects` 0). rubrics went with the engineer in 2.0.
- At the fork web-kit, a helper every adapter uses, depended on settings, the shell's loader, for its connector's rule (`settings::safe_hosts::is_local_ip`). Since I7 step 3 the connector and the safe hosts are net's, so the break is gone (`shared-inward` 0). web-kit/src/util.rs was grouped by kind (hex, the constant-time compare, random bytes); the clock went to net at step 3, and the rest, with the secret readers, to `settings::secrets` at step 4.
- The adapters gateway and mcp depend on settings directly, so a supplier's adapter reads the industry's files.
- industry depends on millwright, a feature crate, for more than its general client of the adapter (a written departure past 2.0 to 2.1, D2, #2037). industry runs the millwright pass itself (industry/src/millwright.rs uses `millwright::run`, `facts` and `tickets`; main.rs:1442). industry-host used `millwright::github::Gh` in `creds::deploy_reader` until #1668 deleted it with epic #415's deploy code, so it names no millwright (`industry-host-millwright`, 0). The engineer used `millwright::file_issue` and `Gh` too, until 2.0 removed it.
- fleet dev-depended on industry, which depends on fleet. Since I7 step 12 fleet depends on provision for the host's layout and the release names, and the dev-dependency is gone.
- Module cycles inside crates (a written departure past 2.0 to 2.1, D2, #2037): workshop github and ticket_chat, github and fields, github and milestones (the adapter implements a domain trait and uses domain types); provision create and lifecycle (industry's before I7 step 12); service-containers names and workshop (at I7 step 13 the cycle of industry's host with workshop, wizard, obeya and concierge became this one: the containers name no host module, and the host asks them one way).
- The core's modules in the shell crates use adapter modules (a written departure past 2.0 to 2.1, D2, #2037): workshop obeya.rs and wizard_api.rs (`walk_back`, said to be pure) use `crate::github`; industry tick.rs and liveness.rs used provision's `backend::Output` until I7 step 14; in industry-loop they use factory-api's `factory::Output`, the port's own type.

### The target (I7)

The carve the owner chose on 2026-11-22 ("ports first"; plan, I7). The
crates are in R8's layers, and a crate depends only on crates in its own
layer or the layers above it in this list, as each layer's rule says. The
`.tehas/architecture.toml` check that holds each rule is named beside it; the
edge checks of a new crate come in the pull request that creates it.

**1. Core** (pure decisions; `core-effects`, `core-untyped`,
`core-supplier-words`, `core-inward`):

- decision, ticket-text, queue: none (rubrics too, until 2.0)
- sandbox: queue (since #1845)
- messages: queue, redact, ticket-text (since #662; redact is a pure leaf,
  std only, that every crate may ask)
- managers: messages, queue (since tehas-app/tehas-factory#3438; both of the
  core)
- work-orders: none (tehas-app/tehas-industry#2398; held by `work-orders-inward`, 0)
- work-orders-sync: work-orders (tehas-app/tehas-industry#2398; held by
  `work-orders-sync-inward`, 0)
- control's pure modules, as `industry-loop/src/control/` (a module of a
  shell crate since step 11). Its Cargo.toml no longer guards it, so two kinds
  of check do: the core globs follow it there (`core-effects`,
  `core-untyped`, `core-supplier-words`), and a source check added with
  the rename, `loop-control-inward` at max 0, finds no use of settings,
  gateway, github_client, gate_client, mcp, model_client, wire, net, site
  or web_kit in it, and no path to the crate's sibling modules. Its use of
  factory-api, control's `core-inward` break before step 11, stays as a
  written R8 departure.

**2. Shared types and helpers** (depend on the core only; `shared-inward`):

- argv-owners (new at #1978's remainder; the argv owners of systemctl and
  git, from provision): none
- factory-api: none. No item added in I7 (D1)
- wire: decision (since #2028, for `RECHECK`), factory-api, queue
- net (new; web-kit's connector, the safe hosts, `now`): none
- files (new at I4 slice 3D; settings' `lock_as`, `Held`, `Locked` and
  `write_atomic`, the one flock and atomic write that settings, which
  re-exports them, and github-client's file ledger share; service-containers'
  names take their lock from it since #3224): none
- site (new; web-kit's replies, gzip, modules and theme, the workshop's
  markdown): none
- testing (dev only): none

web-kit goes (D2), and went at step 5. Its break web-kit -> settings went at step 3, with the connector, which was the edge's only reader.

**3. Adapters, and settings beside them** (an adapter names no settings
and no shell crate, `adapters-inward`; settings names no adapter or shell
crate, `shared-inward`):

- github-client (with github-app as `app`): net
- gate-client (kept, typed; D1): factory-api, wire
- model-client: net
- mcp: factory-api, queue, net, site (its settings edge goes with its
  settings view)
- factory-read: factory-api, files, redact, and the adapter mcp, whose
  client is one of the two behind `Reads`; that edge goes with MCP in 3.0
- gateway: net, site (likewise)
- managers-store (new; the managers' file): managers, messages, queue
  (held by `managers-store-inward`, 0). Its tables are its own
  (`manager-tables`, 0) and its records are only added to
  (`manager-records-kept`, 0). Nothing opens it yet
- messages-store (new; the messages' file): messages (held by
  `messages-store-inward`, 0). Its tables are its own (`message-tables`, 0).
  Nothing opens it yet
- settings (with `settings::secrets`): decision, queue, net

**4. Shell libraries** (features; the edges between them below):

- workshop-sessions: site, net, settings, queue, wire, factory-api (at step 7: net, queue, settings; held by `workshop-sessions-inward`, 0). Since tehas-app/tehas-industry#2927 port-site and tehas-ports,
  for the readers of an item's page: a session asks no host
- workshop-auth: settings (at step 8, and site until 2.4; held by `workshop-auth-inward`, 0)
- workshop-sync: workshop-sessions, workshop-auth, github-client,
  gate-client, factory-api, factory-read, bounded, mcp, model-client, queue, wire,
  settings, net
  (at step 9, as drawn, and site, for the logbook's Markdown; held by
  `workshop-sync-inward`, 0)
- messages-pass (new; one pass over the messages): messages, messages-store,
  queue, ticket-text (held by `messages-pass-inward`, 0). Nothing runs it yet
- industry-loop (crates/control renamed): decision, factory-api, queue,
  wire, settings, gateway, github-client (reviews, until I4), net
  (at step 14: as drawn less net, which nothing moved reads; held by
  `industry-loop-inward`, 0). Since I4 slice 13 it names tehas-ports in
  place of github-client: the reviews read reaches the adapter through the
  ports on sites main.rs builds, and runs its passes through the bridge
  main.rs gives (github-client's `off_runtime`). Since
  tehas-app/tehas-industry#2927 it names port-site for `entry::web_host`
  alone, the compiled-in host of an alert's link: it opens no site and asks
  no adapter host, whose failure it may have to report.
- provision: factory-api, settings, wire, queue, github-client, net,
  industry-loop (`limit_known` only, D3) (at step 12, as drawn; held by
  `provision-inward` 0 and `provision-loop` 1)
- service-containers: provision, settings, github-client, site (at
  step 13: factory-api, github-client, net, provision, queue, settings;
  held by `service-containers-inward`, 0. No site, which nothing moved
  reads; factory-api, queue and net for the reasons in the crate's entry
  above)
- industry-host: provision, service-containers, fleet, github-client,
  settings, net (millwright, for `creds::deploy_reader`, until #1668
  deleted it with epic #415's deploy code)
  (at step 15: as drawn less fleet, which nothing moved reads, and with
  queue and site, for the tag order, the login rule and the HTML escape;
  held by `industry-host-inward` 0 and `industry-host-millwright` 0, 1
  until #1668)
- fleet, at step 12: factory-api, github-client, queue, settings, net, provision. It
  takes `provision::layout` and the release names there in place of its
  copies (`layout.rs`, `releases.rs`), and drops its dev-dependency on
  industry (done at step 12; releases.rs keeps the release check, less
  the copied names)
- millwright (and remanufacture, until 2.3 removed it): as today, with web-kit read as net, site
  or settings

Edges inside this layer, each held by a check over the new crate's
`Cargo.toml`, added with the crate: workshop-sessions and workshop-auth
name no workshop-sync, workshop or github-client (0); workshop-sync names
no workshop (0); provision names no
industry-host or service-containers (0: industry-host depends on
provision), and industry-loop once (D3);
service-containers names no industry-host or industry-loop (0);
industry-loop names no industry-host, service-containers or industry (0,
added at step 14, though the plan named none for it);
industry-host names no millwright (`industry-host-millwright`, 0 since
#1668; 1, added at step 15, for `creds::deploy_reader`), with
`industry-host-inward`, 0: no industry, industry-loop or feature crate
beside it).

**5. Binaries** (the shell's entry points; ExitCode for `industry` only
here, `exit-outside-industry`):

- industry: everything above it needs (main.rs, `host/cli.rs`,
  `release::version()`, om, the millwright glue, the gate dispatch; at
  step 15 the version is `industry::version()`, at the crate's root)
- workshop (`industry-workshop`): workshop-sync, workshop-sessions,
  workshop-auth, site, net and the rest
- wizard, xtask: as today, with web-kit read as net, site or
  settings

The edge that stayed until I4, the workshop's use of workshop-sync's `Gh`
(14 `as_person` calls), went at I4 slice 20b, when the ports' calls
replaced it. The other, industry-host -> millwright, went in #1668 with
`creds::deploy_reader`. Whether each crate's
tests reach 5 of its modules or fewer (D4) is `tests-reach`, listed per
crate by the `tests-reach-crates` report.

## Contract

### What v1.0.0 froze

From `docs/contract.md` and `api/surface-1.0.txt` (1,253 names in 26
kinds). Public within 1.x, only added to:

- The `industry` commands and flags (53 commands, 104 flags), the two usage texts, `tehas industry` and the `tehas` front.
- Exit statuses (8 lines): 0, 1, 3, 64, 69, 75, 77, 78 and their meanings.
- `industry status --json` with `"api": 1`, `api/status.schema.json` and its two samples. 2.0 prints `"api": 2`, without the disk guard's frozen cycles (contract, "Changed in 2.0").
- `industry.toml`, `factory.toml` and a factory directory's files: 12 files, 39 sections, 134 settings, 17 values; a malformed one stops with 78.
- The secrets' names (16) and the secrets file's grammar.
- factory-api's public items (366), under semver, with `LOWEST = v1.0.0` and the 16 feature words.
- The host bridge (`"bridge": 1`, 12 fields, 3 menu items) and the routes under `/host/`.
- The gateway: `/<pool>/v1/<path>` and models, the authorization and `x-tehas-issue` headers, 6 statuses. The cluster route and its 405 went in 2.0 (contract, "Changed in 2.0").
- The routes Obeya calls on the workshop and its x-industry headers (the wizard's went in 2.1, #2745).
- The senders' messages, `POST /api/<factory>/messages` and its answer.
- Labels and markers industry writes: `tehas:millwright-escalated`, 4 markers, 4 marker actions.
- Milestones: the title, 200 adjectives and 200 animals, the three slots, the release tracker's title and `## Parts`.
- The analytics copies in the archive, `analytics/copies/<project>-<time>.db`; posted to `[warehouse] url` up to 2.3 (contract, "Changed in 2.4").
- The update from 0.37.x of the state, store and usage database. Their shapes are internal. 2.0 updates from 1.0.x instead (`docs/upgrade-2.0.md`).

### Made public in this work

Obeya's answers, public from industry 2.0.0 by the owner's call of
2026-11-22 (#1552): the status and field names of 57 samples in
`crates/workshop/tests/samples/obeya/` (the 51 of tehas-obeya's MANIFEST
and six new), and the four sentences of `workshop_sync::obeya::says`, listed as
`obeya-sentence` in `api/surface-1.0.txt`. Four more Obeya samples and the
8 gateway samples are recorded only. The answer press of 2.0 (#1562),
`{issue, choice, text?, by}` on the act route's answer action, is public
from 2.0.0 with its five samples (`act.answer.*.json`). The old press, a
box's label, is gone, and so is reading a question's boxes: the ticket's
view offers `question.answers` and `stop.answers` from the factory's
`tehas question`. Industry 2.0 answers only by `tehas answer`, on a factory
whose features list `answer` and `question`. `docs/contract.md`, "Obeya's answers",
has the list, the sentences with their routes and statuses, and the rule
for a change.

Industry's events, public from 2.0.0 (#1608, agreed in tehas-obeya#102):
the envelope of each event industry raises about a factory, on that
factory's `/annex/obeya/f/<f>/events` stream (`/obeya/f/<f>/events` until 2.1) as `id: <source> <name> <key>`,
`event: <name>` and the envelope; the sample `events.envelopes.sse`; and
`events` in `industry status --json` (`api/status.schema.json`,
`$defs/event`), which carries them to the workshop. `wire::events`' Rust
items stay internal.

### What this work expects to change, and who reads it

| Item | Expected change | Readers |
| --- | --- | --- |
| factory-api's public items | I6 added `factory::{Backend, Factory, Asked, Output, OrderAsk}` and the builders beside them (expand); #1562's expand step added `Factory::answer` with `factory::{AnswerAsk, Choice, AnswerOutcome}` for `tehas answer` (the printed answer stays crate-private, and only the checked outcome crosses the gate), and its next step `Factory::question` with `factory::{Question, Offered, QuestionKind, QuestionOutcome}` for `tehas question`, which the end-to-end repository does not use yet; I8's first part (#1599) added, as an expand, `mcp::{StatusAnswer, SessionAnswer, SessionDetail, SessionStep, SessionRole, SessionLog, LogChunk}` and `Session`'s fields `failure_kind`, `failure_cause` and `park_reason` with `Session::outcome`, for the mcp crate's named reads, which the end-to-end repository does not use; I8's second part (#1602) added `Session::logs` and `StatusAnswer::time` and `issue_lines`, and `StatusAnswer` stopped wrapping the answer (its methods kept their signatures); I11's first pull request (#1604) added, as an expand, `Cycle`'s fields `cursor`, `failure_cause`, `repeat` and `how` with the enum `How` (1.x's `label` and `fixer` read as `Approved` and `Millwright`), `KnownLimitState` (the known states, with `TryFrom<LimitState>`), `cursor_seq`, and `Factory::history_read` with `factory::HistoryFailure`, for the loop's events, which the end-to-end repository does not use; the free `mcp::status_repo`, `mcp::overview` and `mcp::cycle_issues`, which `StatusAnswer` covers, go at the contract step (I9); I9 removes the argument builders (`LimitSet::args` and friends) once nothing uses them, and since 2.0 `LimitSet::args` and `HostMessageSet::args` are internal, their callers on `Factory::limit_set` and `Factory::host_message_set`; gate-client stays out of it (see "Why gate-client stays its own crate") and the MCP reads are typed in the `mcp` crate (I8); R4 removes `Value` from 14 pub fns (`mcp::Status::read(&Value)` and the rest) | the end-to-end repository (`tests/allowance.rs` uses `factory::Factory::limit_set` with a `Backend` of its own, `Api`, `LimitShow`, `LimitState`) |
| The `/annex/obeya/*` (`/obeya/*` until 2.1, #2263) routes and their answers (the `/wizard/*` routes went in 2.1, #2745) | Their handlers move in the workshop's carve (I7); answers typed (I8). The Obeya answers' shapes are public from industry 2.0.0 (#1552), so the typed answers must write the samples unchanged. The xtask surface generator reads these functions' syntax (surface/mod.rs:105-160,715-755), so it must move with them | tehas-obeya |
| The host bridge answer | Typed in place of `json!` (I8); its fields and limits stay | the factories' dashboards (tehas), tehas-obeya (its fragment) |
| The gateway's wire | The records and live.json readers typed (I8); the route, key and header stay | tehas-om (the route and its keys), every model caller |
| `tehas-app/tehas-factory` as the release repository, `RELEASE_REPO_DEFAULT` (it was `tehas-app/tehas`) | Done in I10: the new default, and `settings check` refuses the old name with 78. The host's front and xtask read the same constant. Industry's own schema ids name tehas-industry and do not change | hosts' settings, the end-to-end tests' own copy of the name |
| Labels industry writes | The contract names acts, not labels (the adapters); the backlog labels (`component:`, `severity:`, `from:millwright`, `untriaged`) are unclassified today; `om` labels are building | tehas, the skills, people reading the code host |
| `industry status --json` | Expected to stay; `wire::status::View` embeds factory-api's `Versions` and queue's line `Record`, so a domain refactor can change it without a schema change. Worth a guard | Obeya, dashboards, the skills, the gate's `status --json` |
| The commands and exit statuses | Exit literals named (I7); no change of meaning expected | the skills (`skills/millwright/scripts`), operators |
| `MW_PASS_MINUTES` and the other `millwright.env` keys | Internal by contract, yet they override the public `[workshop] pass_minutes` (settings/src/lib.rs:129,1245-1280); the owner decides which wins | the skills, operators |
| tehasbot commands industry runs | `tehasbot refresh --pr` became `tehas refresh --pr --json` (#1662); `tehasbot clean` needs a public verb in tehas | tehas (proposed there, rule 1) |

## Floors

A floor is a count above 0 that this work does not aim to bring to 0. Each
is in its check's `why` too.

The owner's decision of 2026-11-29 (D1): the floors below are seen and
accepted by name. The whole floors: `github-rest-paths` 2, `markers` 1,
`untyped-fakes` 106 and `provision-loop` 1. The floor parts of the mixed
counts: `github-web-urls` 4 of 13, `industry-headers` 4 of 12, `repo-names`
3 of 4 (3 of 3 since slice C11), `instance-env-keys` 16 of 23, `untyped-signatures` 89 of 235,
`untyped-fields` 39 of 44 and `untyped-defaults` 12 of 32. Each is named
by line or by group in its row. The rest of a mixed count is a written
departure for 2.0 ("Written departures past 2.0", below). The six
defaults once shown here as not decided are part of `untyped-defaults`' 12,
so D1 decides them as floors.

The owner's decision of 2026-11-29 (D3) adds the rows for the counts whose
cause is outside industry or technical: `tehasbot-commands`, `chat-wire`,
`tests-chat-wire`, `tests-incus-argv`, the 3 named places of `git-argv`, and
`factory-one-way`. Since #1978's remainder the 3 floors are all of `git-argv`'s count;
the 12 places past them before #1978 were a written departure past 2.0 (D2, #1978). The owner's decision of 2026-11-29 (D10) adds the factory
port's raw `Output`, which no check counts. D4 confirms `provision-loop`.

| Check | Floor | Why it stays |
| --- | --- | --- |
| `untyped-signatures` | 143 since the chat about a ticket went in 2.3 (tehas-app/tehas-industry#3129); 235 before 2.3, by group (the rc.1 batch took `industry-mcp call`'s, 236 before; I8, I4 slice 23b, and 2.0's removals: the concierge took 33 of the departures, the engineer 6 departures and 7 floors, the patrol 2 floors, less the runs page's one, which its whole-reads took; 244 before the model port took typed messages and tools): 89 floors (D1), 146 written departures to 2.1 (D2) | **Floors.** *Not serde_json's `Value`* (3): millwright/src/mem/mod.rs 2 (`rusqlite`), settings/src/edit.rs 1 (`toml_edit`); a rename would hide nothing. *The MCP wire and the factory's answers* (41): factory-api/src/mcp.rs 17 and lib.rs 3, mcp records.rs 6, lib.rs 5, chat.rs 4, main.rs 2, reads.rs 2, verbs.rs 2: JSON-RPC's params and a tool's content are JSON by the protocol, `industry-mcp call` passes a tool's answer on whole, and factory-api keeps whole the parts of the factory's answers that readers pass on as given (an overview's keys, an issue's lines, a cycle's record). *pi's RPC wire* (3): workshop-sessions rpc.rs 2 and session.rs 1, records pi writes by its own `docs/rpc.md`. *Files and wires of others kept as they are* (8): provision/src/history.rs 5 (the factory's history lines, rewritten line by line as tehas wrote them), settings/src/lib.rs 1 (a walk of a JSON config for its credentials), industry-loop/src/usage.rs 1 (the usage snapshot merged into a status's JSON), github-client/src/app.rs 1 (`Scope::json`, the mint's body, in the adapter). *Fakes and tests* (34): github-client/src/fake.rs 18, testing schema.rs 4, fake_mcp.rs 3 and fake_http.rs 1, factory-api/src/tests 6, github-client/src/ports/tests/filed_by.rs 2: a fake speaks its supplier's wire, a JSON Schema check reads any JSON. **Written departures to 2.1, open.** *The model's wire* (46): wizard/src/tools.rs 17 and turn.rs 1, workshop-sync/src/assistant.rs 13, model-client/src/chat.rs 8, prompt.rs 2 and lib.rs 1, millwright/src/run.rs 1, gateway/src/usage.rs 3: a chat's messages, a tool's schema and arguments and a reply's schema carried as JSON; 2.1 types them in model-client (#1948). *The stranger's reader* (7): github-client/src/anonymous.rs 5, wizard/src/issues.rs 2, with R2's `Anonymous` departure (#1767). *The pages' and Obeya's JSON* (93): workshop ticket_parts.rs 26, web.rs 20, wizard_api.rs 8, web/obeya.rs 6, fragment.rs 4, report.rs 1; workshop-sync ticket_chat.rs 11, flow.rs 4, obeya.rs 4, obeya/item.rs 1, news.rs 1; wizard web.rs 5 and workshop.rs 1; site/src/lib.rs 1: our own routes' request bodies and answers, read and built as JSON at the route and carried through the handlers; 2.1 types each route's body and answer (#1949) |
| `untyped-fakes` | 106: github-client/src/fake.rs 77, testing schema.rs 17, fake_mcp.rs 10, fake_http.rs 2 | The adapter's fake carries github.com's wire as the adapter reads it, its job, the adapter's own since I4 slice 23 (testing's before). schema.rs, as above. fake_http carries a body as the wire has it, its job. The MCP tool's `content` is JSON by the protocol |
| `untyped-fields` | 42 since the chat about a ticket went in 2.3 (tehas-app/tehas-industry#3129); 44 before 2.3, by group (I8, I4 slice 23b, less the engineer's 3, which went in 2.0): 39 floors (D1), 5 written departures to 2.1 (D2) | **Floors.** *Fakes* (32): xtask/src/hop/fake_github.rs 28, github-client's fake kept for as long as the hop from 2.1 runs, tehas-app/tehas-industry#3199 (the fake's script and record, github.com's wire as given) and testing/src/fake_mcp.rs 4 (a tool's content and a request's body, JSON by MCP). *The factory's answers kept whole* (7): factory-api/src/mcp.rs 6 and lib.rs 1 (`cycles`), the parts a reader passes on as the factory gave them. **Written departures to 2.1, open.** *The model's wire* (1): model-client's `Call.args` (#1948). *The pages' JSON* (4): wizard `workshop::Answer.body`, workshop `wizard_api::Reply.body` and `fragment::Kept.fragment`, workshop-sync `flow::Event.fields` (#1949) |
| `untyped-defaults` | 15 since the chat about a ticket went in 2.3 (tehas-app/tehas-industry#3129); 30 since 2.2's GitHub client crate went (32 before; 42 before the ticket wizard went, #2745, and the ticket page's parts went to the Interface, tehas-app/tehas-interface#22; I8, I4 slice 23b; 45 before #1776 took the patrol's 1, 44 before the model port typed a tool's arguments): 12 floors (D1), 20 written departures to 2.1 (D2) | A field defaulted where its absence is no failure, each in a reader of another's JSON. **Floors.** *Fakes* (4): testing/src/fake_mcp.rs 3, github-client/src/fake.rs 1. *pi's RPC* (2): workshop-sessions/src/rpc.rs, pi's records as pi writes them. *Shown, and decided as floors by D1* (6): github-client/src/setup.rs 2 (an installation's and a manifest's owner login, named in the setup's words), industry-host/src/preflight.rs 2 (`ip -j`'s interface and route names in a report), mcp/src/lib.rs 2 (a JSON-RPC error's code and message, said in a reason). **Written departures to 2.1, open.** *The model's wire* (13): workshop-sync/src/assistant.rs, a tool's arguments as the model gave them, a missing optional argument its default (#1948). *The pages' JSON* (7): workshop web.rs 3, workshop-sync ticket_chat.rs 2, flow.rs 1 and obeya.rs 1: a part of a view shown with nothing in its place (#1949) |
| `github-rest-paths` | 2 | workshop/src/main.rs:1398, a test's start naming the gone `--github-api` flag with github.com's default API root, which the help text a person reads named until v2.2.0-alpha.11; xtask/src/lib.rs:158, the codeload URL `cargo xtask tehas pull` fetches tehas's tarball from, the vendoring's own fetch and no port's. The lead's ruling on I4 slice 23. The check's other two lines (4 in all) are counted by name in its `why` |
| `github-web-urls` | 13, its count (14 before millwright's precedent address went, #1950; 16 before the wizard's and the workshop's GitHub issue fallbacks went, #1950; 19 at I4 slice 23b, before #1776 took the patrol's 3) | Floors (D1): xtask/src/lib.rs:112 (`repo_url`, from which the vendoring builds every tehas release and git URL); service-containers/src/toolchain.rs:110 (a pinned download of bun's release); factory-api/src/tests/host_message.rs:108 and tehas_samples.rs:156 (the addresses tehas's samples give). Open, a written departure for 2.0 to 2.1 (D2, #1950): industry-host/src/adapter_app_setup.rs:135,137,151,153,329, the App manifest's github.com pages a person opens, which belong in the adapter plugin's app setup; and 4 web addresses of a ticket or a repository built for a person to follow, industry-loop/src/alerts.rs:90,95, workshop-sessions/src/rpc.rs:346 and service-containers/src/workshop.rs:998 (a clone URL), which move to the link the ports carry (`WorkItem`'s `WebLink`). The wizard's and the workshop's issue links have no fallback to github.com: with no landing origin they draw no link, and millwright shows a precedent as its issue number alone |
| `markers` | 1, its count since tehas-app/tehas-interface#22; 2 before | queue/src/order.rs:188, the blocked marker's sentence in its owner. The same sentence as the page shows it is the Interface's (industry-chat-queue.model.js), held equal to order.rs by a test: a page cannot import Rust |
| `industry-headers` | 16 since `x-industry-other-person`, by which a page knows the 409 that says that somebody else is signed in, a constant of workshop/src/web.rs; 15 since `x-industry-account`, the number of the account a page's request names, a constant of workshop/src/web.rs; 14 since `x-industry-seen`, which tells the Interface's program what an answer of every factory was made from (tehas-app/tehas-interface#115), a constant of workshop/src/inside/board.rs; 13 since the two in which the host's Caddy tells the workshop the address a request came from and that it is Caddy who says so; 11 since `x-industry-read-failed`, which tells the Interface's program that a read of the workshop's failed (tehas-app/tehas-interface#151), a constant of workshop/src/inside/mod.rs; 10 since the program's `x-industry-person` and `x-industry-viewer` (tehas-app/tehas-interface#115), constants of workshop/src/inside/who.rs; 8 since `x-industry-login`, the person a page's press names (tehas-app/tehas-industry#3129), whose constant is in settings::view::annex; 4 since the wizard went in 2.1 (#2745); 12, its count at I4 slice 23b | Before 2.1: three header names (`x-industry-wizard`, `x-industry-session`, `x-industry-obeya`). Floors (D1): wizard/src/workshop.rs:29,30 (the constants), wizard/assets/industry-wizard.state.js:161 and workshop/assets/industry-ticket.state.js:23 (pages, which cannot import Rust). Open, a written departure for 2.0 to 2.1 (D2, #1980): workshop/src/web.rs:1501,1530,1598,1612,2950, web/fragments.rs:100 and service-containers/src/obeya.rs:108, wizard.rs:109 spell the names again; one module of constants (the wizard's, or a shared crate's) would hold them |
| `repo-names` | 3, its count, all floors since slice C11 (4 before it, 5 at I4 slice 23b, before #1824 took layout/release.rs's release repository) | Floors (D1): settings/src/view/annex.rs:244 (Obeya's, its registry entry, since #2527 A2; provision/src/layout/release.rs:37 before it), settings/src/lib.rs:1810 (tehas's release repository) and :1815 (its 1.x name, still read for an upgrade). Open: none. workshop/src/report.rs:8 named Obeya's repository again, a written departure for 2.0 to 2.1 (D2, #1980) until slice C11 closed it; its `REPO` reads `settings::view::annex::OBEYA.repo` now |
| `instance-env-keys` | 23, its count (I4 slice 23b) | Floors (D1): factory-api/src/tests/settings_rules.rs 16 (tehas's settings rules as its samples write them, a test's subject). Open, a written departure for 2.0 to 2.1 (D2, #1980): the factory's `instance.env` keys read outside settings, industry-host/src/adapter_app_setup.rs:432, provision/src/create.rs:3161, service-containers/src/wizard.rs:159 and workshop/src/config.rs:40,46,56; settings should own their names as constants |
| `provision-loop` | 1 | provision names industry-loop once, for `limit_known` (provision/src/lifecycle.rs:151): the owner's D3 of 2026-11-22 keeps it in `industry_loop::control`. 0 at the fork, where neither crate existed. The owner's decision of 2026-11-29 (D4) accepts this 1 against the fork's 0: the D3 of 2026-11-22 holds |
| `factory-one-way` | 2 since the read interface is being built (tehas-app/tehas-industry#3401), 1 before | Floor (D3): provision/src/adopt.rs:229-231, `on_source_line`, the one builder of the `tehas` lines `industry factory adopt` runs over ssh on the host a factory is adopted from: `tehas state pack`, and since the rc.1 batch `tehas state check --json`. That host is a standalone tehas host, which industry does not run, so no `Backend` of industry's reaches it; the arguments come from factory-api's `state_pack_args` and `store_check_args`, and the line is quoted with `factory_api::factory::quote`. Permanent while adopt moves a standalone factory (D3). The check's older label of open work came at I4 slice 23b (#1749), after I6's millwright part (#1725) had found it permanent, and no longer holds. Open, a written departure until the read interface ships (tehas-app/tehas-industry#3401): factory-read/src/host/channel.rs:148, which runs `tehas read-cert`, `tehas read-key` and `tehas read confirm` on a `Backend` itself, because a named method on `Factory` is a public name of factory-api and none is added for a feature that is being built. They move there with the feature word, and the count goes back to 1 |
| `tehasbot-commands` | 2 | provision/src/incus/factory.rs:148 (`Incus::cleaner`) and millwright/src/factory/backend.rs:64 (`Ssh::tehasbot`) run the factory's cleaner, `tehasbot clean`, directly. tehas's factory API names the cleaner only as `tehasbot clean` (vendor/tehas/host/docs/api.md:1341), with no `tehas` verb for it, and industry does not patch a factory (AGENTS.md rule 1): a `tehas` verb is tehas's to add. Until it does, the 2 stay (D3); the millwright one moves with the ssh adapter's own crate (#1907) |
| `chat-wire` | 7 since the wizard went in 2.1 (#2745), 14 before | Not the chat wire, which model-client and the gateway alone write: the wizard's offer tool's own `choices` field (wizard/src/tools.rs 6) and its store's column of a reply's buttons (wizard/src/store.rs:273), tehas question's `choices` field quoted from its schema and samples (factory-api/src/tests/question.rs 5), and the `role` of pi's records (workshop-sessions/src/rpc.rs:71,72). They are fields the wizard, tehas and pi name (D3) |
| `tests-chat-wire` | 17 since the wizard went in 2.1 (#2745), 25 before | The same fields in tests, not the chat wire: the wizard's offer `choices` (wizard/tests/it/turn.rs 7, common/mod.rs 1), tehas question's `choices` (factory-api/src/tests/question.rs 5, workshop/tests/it/ticket_page.rs 1, gate-client/tests/it/gate.rs 1) and pi's record `role` (workshop-sessions/tests/it/rpc.rs 7, session.rs 2, workshop/tests/it/serve.rs 1) (D3) |
| `tests-incus-argv` | 3 | industry/tests/it/gate.rs:813, journal_command.rs:16 and lifecycle_command.rs:98: the binary tests put a stub `incus` on PATH, since a binary cannot be given the machine port's fake; they run the real adapter end to end (D3) |
| `git-argv` | 2 since the wizard went in 2.1 (#2745); 3, its count since #1978's remainder (3 of 7 before it) | service-containers/src/workshop.rs:165 (wizard.rs:67 too until it went), `git` as an apt package name in `PACKAGES`, and settings/src/lib.rs:3352, an ssh remote's usual user: no git command is built (a ruling of 2026-11-27, D3) |
| the factory port's raw `Output` (no check; R6) | the type | `factory_api::factory::Output` (factory-api/src/factory.rs:29), the exit status and bytes `Backend::run` gives. Its fields, methods and struct are public in api/surface-2.0.txt (224-226, 389-393, 468), and since the 2.0 freeze (v2.0.0-beta.1) a public name is only added to, so replacing it is not add-only. Named outcomes come beside it, as the handle's typed readers, not in its place (D10) |

The R1 checks with no `allowed` count occurrences, not owners. Since
#1552 the ones whose owner exists name it: `gh-token`
(github-client, the should owner) and `beat-type`
(wire/src/liveness.rs since #1981). `industry-headers`, `repo-names`
and `pull-structs` have no owner yet; the step that makes
one puts it in `allowed` and lowers the aim to 0. `exit-literals` reached 0
at IND-G5 PR 2 (2026-11-27) with no owner file: the consts, `EX_...` in the
two files that end with them, are what holds it. `label-words-prompts` and
`industry-labels` are at 0 and their owner is outside their files.

### Written departures past 2.0

The owner's decision of 2026-11-29 (D2) makes these written departures
for 2.0, each with its issue and 2.1 as its target. D5, of the same date,
adds the install's plan and apply. Each is also under its rule in
"Departures", but for the github.com web addresses, which are named by
line in the `github-web-urls` row above. The rows from #1975 on are the
counts once labelled "open" for a beta; since the planned betas ended,
each is a departure under D2, named where its count is (the knowledge
map, the rule, or the check's `why`). The rows from #2027 on are the
programme manager's rulings of 2026-11-30 on the rc.1 list (#2026): every
bullet under "Departures" that had no issue and no 2.1 target (ruling 1),
`tehas-reads-untyped` (ruling 2), and millwright's GAP reads (ruling 5).

| Departure | Rule | What is left | Issue | Target |
| --- | --- | --- | --- | --- |
| The model's wire as `Value` | R4 | `untyped-signatures` 46, `untyped-fields` 1, `untyped-defaults` 13 | #1948 | 2.1 |
| Our own routes' bodies and answers as `Value` (the pages' and Obeya's JSON) | R4 | `untyped-signatures` 93, `untyped-fields` 4, `untyped-defaults` 7 | #1949 | 2.1 |
| The stranger's reader, `github_client::anonymous::Anonymous` | R2, R4 | gone with the wizard in 2.1 (#2745) | #1767 | 2.1 |
| `github_client::ports::text`'s items public for the tests' fixtures, named through `ports` since #1985 | R2 | the readers the tests alone use (`read`, `blocked`, `write`) | #1953 | 2.1 |
| github.com web addresses built outside the adapter | R1 | `github-web-urls` 3, its floors alone, since tehas-app/tehas-industry#2927 | #1950 | 2.1 |
| Other crates' SQLite tables queried | R1 | `foreign-sql` 2 | #1952 | 2.1 |
| settings is shallow | R5 | `settings-root-items` 132, `settings-items` 222 | #1951 | 2.1 |
| No plan and apply split in the install (D5) | R3 | provision/src/create.rs:2829-3057, `install` | #1927 | 2.1 |
| The wizard's calls of the workshop's own routes, and the workshop's branching on their status | R2, R6 | the calls gone with the wizard in 2.1 (#2745), `github-calls` 0; `github-statuses` 5 | #1975 | 2.1 |
| `gh auth token` asked outside github-client | R1 | none since #2904, `gh-token` 0 | #1976 | 2.1 |
| Remotes parsed to owner/name outside github-client | R1 | none since tehas-app/tehas-industry#2927: `github-remote-parse` 0 | #1977 | 2.1 |
| systemctl and git arguments spelled beside their owners | R1 | none since #1978's remainder: `git-argv` 3, its floors alone (4 of 7 before it), `systemctl-argv` 0 since #1978's first part | #1978 | 2.1 |
| Consumers' tests in github.com's and tehas's terms | R7 | `tests-github-paths` 27, `fake-github-shapes` 25, `hand-copied-tehas-fixtures` 24, `tests-tehas-argv` 32 | #1979 | 2.1 |
| Names spelled beside their owner's constants | R1 | `industry-headers` 8 of 12, `instance-env-keys` 7 of 23 (`repo-names`' 1 of 4 closed at slice C11) | #1980 | 2.1 |
| Readers with their own copy of an owner's shape | R1 | `live-json` 7 (`beat-type` and `pi-wire` 0 since #1981's first part) | #1981 | 2.1 |
| The factory's install layout spelled beside the machine adapter | R1 | `tehas-install-layout` 18 (millwright's 3 with #1907) | #1983 | 2.1 |
| kit.js's props typed as `object` | R4 | `pages-untyped` 0 here: kit.js is the Interface's, whose own check holds it at 1 | #1984 | 2.1 |
| Tests reach past a crate's root (step 1 of R5's plan, D6) | R5 | none above D4's aim: `tests-reach` 99 since #1952, where mcp's `records` went to millwright as a private module, and no crate above 5 (`tests-reach-crates`) since #1985's github-client step | #1985 | 2.1 |
| gateway depends on settings (mcp too until #1952) | R8 | `adapters-inward` 1 | #1986 | 2.1 |
| millwright's GAP reads of a factory's files over ssh (AGENTS.md hard rule 1) | R2 | the dispatcher's log, refresh.log, a parked run's workspace, `docker images` (kinds b to e) | #2027 | 2.1 |
| Words industry restates beside their owner | R1 | none since #2028 parts A, B and C: the gate's request words named in gate-client since part A, refresh outcome words, `decision::Why`, `bug` and `urgent` owned since parts B and C; ~~`ASKED_HOLDS` beside `RECHECK`~~ one `RECHECK`, decision's, since #2028 | #2028 | 2.1 |
| File grammars and names spelled twice | R1 | none since #2029's part D: every read of `instance.env`, a file tehas sources as shell, goes through settings' `env_value` or `env_assignments`, built on it, and none through envfile (#2433); millwright's own secrets parser went in its part A and tehas's release asset names in its part C, the `MW_*` grammar in bash is checked against its Rust owners since its part B, gh's config.yml and hosts.yml went in the rc.1 batch | #2029 | 2.1 |
| The gate, Runner and Backend seams in supplier terms | R2 | the workshop's gate spawn, `create::Runner`'s argv and `github_api()`, liveness `Probe::exec`, the async `Backend` over Incus, `Refused(Unsupported)` methods | #2030 | 2.1 |
| Decisions mixed with effects outside the core | R3 | the shell modules R3 lists (the wizard's turn loop went in 2.1, #2745) | #2031 | 2.1 |
| config.json written untyped, words as `String` across seams | R4 | service-containers obeya.rs (wizard.rs went in 2.1, #2745); `Ask.outcome`, `Factory.priority`, `Hold.why`, `Cycle.outcome`, `Problems` | #2032 | 2.1 |
| The depth moves after `tests-reach` and settings (step 3 of R5's plan, D6) | R5 | the god modules and the rest of R5's list | #2033 | 2.1 |
| Retries, time limits and string failures outside the adapters | R6 | the retries and time limits R6 lists, `Result<_, String>` ports | #2034 | 2.1 |
| A factory's answer read as words outside factory-api | R6 | `tehas-reads-untyped` 30 | #2035 | 2.1 |
| Recorded contracts and fakes in our terms for the other suppliers | R7 | GraphQL and token reads, the other github.com pages, om, mcp, pi, the model servers, vipune; argv fakes; `/wizard/*` literals 62 until they went in 2.1 (#2745); unread samples; lints in tests; the release gate's skips | #2036 | 2.1 |
| control reads factory-api's types, and the other R8 breaks in the graph | R8 | `Status`, `Limit`, `LimitSet`, `RefreshAsk` in industry-loop's `control`; industry on millwright; module cycles inside crates; core modules in shell crates using adapter modules | #2037 | 2.1 |

R4's three rows are the 181 written departures of the untyped counts
(146 signatures, 5 fields, 30 defaults), by group as in the Floors table.

### Written departures at the move to std4

The repository follows tehas-standard std4 since 2.1. std4 adds no
mechanical check, so the architecture test holds every count as it was
at v3; what std4 adds runs in the release gate and in review, and the
tree does not meet it yet. Each is a written departure until its issue
ends it. The proofs are a MUST with the 2.1.0 final as their target:
a 2.1 release candidate rides its written departure, and the final
needs them. The decisions with weight are a SHOULD, with 2.2 as their
target.

| Departure | Rule | What is left | Issue | Target |
| --- | --- | --- | --- | --- |
| Not every pure decision has its Kani proof, and the proofs run beside the quick checks | std4 repository §7 | `.github/workflows/release.yml` has a `proofs` job with a pinned Kani that `release` needs: a candidate and a final are published only when every proof in the code passed on the tag's commit, an alpha and a beta without them (the host_release test holds both). Proved, in industry-loop's control module: the sandbox law and the three scheduler laws, each over the plain values its decision reads; and the queue's graph core, for every graph of up to six issues. What is left: decision's `decide` and `place` (the pool's ceiling), sandbox's `enter` (who may enter a sandbox) and queue's release board `place` have no `#[cfg(kani)]` module yet. The standard wants the proofs after every other check; here they run beside the checks and the build, and the signing and the publication wait for all three | #2437 | 2.4 |
| The relay's property test runs a fixed number of cases, with no larger number for the release gate | R13 (std4) | `crates/workshop/tests/shell_relay.test.mjs`, the path check of `shell-relay.wire.js`: a pinned, seeded generator of 4000 cases on every run, no property testing library and no release gate step at a larger number, as the row above says of the five models | #2438 | 2.1.0 final |
| The relay reads its event stream itself, not with the kit's `stream()` | R11 (std4) | `crates/workshop/assets/shell-relay.wire.js`, `subscribe`: the plugin view element's relay contract wants one end for each stream and no reconnect, and the kit's `stream()` reconnects with a backoff, has no single end and lives inside an island's root. The relay reads the body with `fetch` and a pure event reader of its own until the kit offers a stream with one end, proposed in the factory | #2586 | 2.2 |
| Decisions with weight in Rust without proofs | std4 repository §7 (SHOULD) | the permission, limit and state transition decisions of the pure core named in the first row are made in Rust, unproved; whether a page's model decides a limit the server does not also hold (industry-chat-talk.model.js's text bound, `TEXT_MAX`) is to be read | #2439 | 2.2 |

### Written departure: the calls between industry and the Interface's program are internal

The standard calls a private socket internal when it is between two programs of
one repository. `ui.sock` is between two programs of two repositories, industry's
workshop and the program of tehas-app/tehas-interface (its
`docs/plans/2026-12-15-interface-program.md`, section 2). It is internal here all
the same, and has no reference page, no schemas and no row among the external APIs:

- **Two repositories, one release.** One tarball holds both programs, and
  industry builds with the Interface at one exact tag. At its start the program
  compares that tag and the number of the calls. On any difference it does not
  start, and exits with 78.
- **So a change needs both sides and nobody else.** It may come in any release.
  From a release's first beta on the calls stand still. The table of that plan
  (2.4) and the types of the Interface's `crates/model` say what they are, and
  workshop/src/inside/ answers them.

Two things in it are as the rule for one repository has them, and not as the rules
for an external API would:

- **There is no key.** Industry knows the program by the uid of its user, which
  the kernel tells. No other user is answered.
- **A stream ends without an event that says why.** The program does not need it:
  it asks for itself what it must know.

It ends when a program of anybody else is to use these calls.

### Written departure: where a patch's tag stands

The standard has a candidate and a final tagged on the default branch, patches
too (std5 `repository.md`, section 7, "Where a tag stands").

Here a patch of an older minor may be tagged on that minor's branch, named
`vX.Y`, once the default branch holds a tag of a later minor, an alpha too. A
fix for the older minor then has no other place to stand. The patch has the last
published final of its minor among its ancestors, and its fixes are on the
default branch too where they apply. The branch is protected as the default
branch is: changes by reviewed pull request, no force push, no deletion. No
patch is released from a branch that is not protected in this way.

The release workflow checks the place from the tags, the published releases and
the history. It cannot check the protection of the branch and of the `v*` tags,
which are rules on the code host, nor that a fix is on the default branch as
well. The person who approves the release does: they read `git log <last
final>..<commit>`, and every commit in it came by a pull request they know.

What ends the departure: an edition of the standard that allows this place.

### Written departure: build provenance

The standard asks that a release workflow whose output a host trusts makes
provenance of SLSA v1.1 Build Level 2 or better for it: signed, from a hosted
build platform (std5 repository.md, section 8).

No release carries provenance yet. In its place, each package that a host
installs is signed, and the host checks the signature with the public key it
already has before it takes the package. The packages are built on a hosted
runner, in a job that has no signing key. Another job signs them: it starts only
after a person has approved the run, it alone is given the key, it builds
nothing, and it compares each package with the sum the build gave. A release
that has no packages is its tag and its notes, and what uses it pins the tag's
commit.

What this leaves uncovered: there is no statement, signed by the build platform,
of which commit, which workflow and which machine made a package. The signature
says that the holder of the key let the package go, not how it was made. Who
wants to know that must trust the project or build the package again.

What ends the departure: the release workflow makes this provenance for every
package that a host installs, and says how to check it. The ticket for it is
tehas-app/tehas-factory#5950.

### Written departure: what the job `types` leaves out

The standard has every module that a person writes checked by the one pinned
checker of its language in a CI job named `types` (std5 `coding.md`, R12, and
`repository.md`, section 3). It checks the Python and the
shell scripts here, and leaves out two languages:

- **Rust.** Its checker, clippy with every warning an error, runs on every pull
  request too, but in the job `verify`: it is a step of `scripts/verify.sh`,
  which a person runs as well. A second run in `types` would build the
  workspace once more, on a runner and in a folder of its own, and find the
  same. Decided by the programme manager of 2.4 on the advice of its lane, 28
  December 2026. It ends when the standard says that such a checker may stand
  in another job.
- **JavaScript.** No `tsc` runs here. One place holds JavaScript of our own, since the
  prototype and its scenarios are the Interface's:
  `crates/workshop/tests/it/inside_presses/cut_press.mjs`, a test's helper. It
  sets Node's own `lookup` and a stand-in for `document`, and is the one file
  that the job would need Node's types and `tsc` for. It ends with
  tehas-app/tehas-interface#186: this helper gets its types and the job its
  `tsc`, or the helper goes too.

The standard's own `scripts/architecture.py` and `scripts/architecture_test.py`
are not checked here either. They are vendored byte for byte, and their types
are the standard's to give.

### Written departure: the jobs `jigs` and `types` use the network

The standard has the jobs of a pull request run with no network (std5
`repository.md`, section 3). These two download their programs on each run:
`jigs` the pinned `tehas-jig`, and `types` pip, mypy with what it needs, and
shellcheck. Each download is held to its sha256 before it runs. `jigs` also
fetches the standard's latest stamp, since this repository follows the line
`std5`, and that one has no sum. None of it needs a token. Decided by the
programme manager of 2.4 on the advice of its lane, 28 December 2026.

It ends for the programs once the runners bring them at the pinned versions.
The fetch of the stamp ends only if this repository freezes one.

### Fork values

Each check measured at the fork, industry 033fd78a, by today's
`scripts/architecture.py` and `.tehas/architecture.toml` (`--root` a checkout of
033fd78a, `--force`): the number the final review holds every max to. A
check whose files did not exist at the fork measures 0 there. A check whose
files moved since the fork is measured on today's paths, so code that was
at an older path then is missed; for those, "At fork-era paths" measures
again with each of the check's files mapped to where it was at the fork
(the workshop's files for workshop-sync's, industry's for industry-host's
and service-containers', `crates/control` for industry-loop's `control`,
industry's tests/it/common for testing's fake_github_app.rs,
testing/src/fake_github.rs for github-client's fake.rs (I4 slice 23),
industry/Cargo.toml for industry-host's), and that number is the one held.
Measured again at I4 slice 23b, so `github-calls` (63) and `markers` (9)
read as the fork measures by today's checks, and `fake-github-shapes` is 0
at today's path, its file then elsewhere. Six cells were measured again on
2026-11-30, because their check changed after the cell was written (see
below the table). A cell that says "held by" names the owner's ruling that holds the count at
that number in place of a measure.

| Check | Rule | At the fork | At fork-era paths | Max now |
| --- | --- | --- | --- | --- |
| `github-rest-paths` | R1 | 111 |  | 2 |
| `github-graphql` | R1 | 30 |  | 0 |
| `github-calls` | R2 | 63 |  | 5 |
| `github-calls-split` | R2 | 31 |  | 0 |
| `github-state-words` | R1 | 71 |  | 0 |
| `github-error-text` | R6 | 7 |  | 0 |
| `github-remote-parse` | R1 | 16 |  | 16 |
| `github-web-urls` | R1 | 23 |  | 13 |
| `gh-token` | R1 | 3 |  | 1 |
| `tests-github-paths` | R7 | 197 |  | 27 |
| `fake-github-shapes` | R7 | 0 | 25 | 25 |
| `mcp-tool-names` | R1 | 38 |  | 0 |
| `tehas-argv` | R1 | 32 |  | 0 |
| `factory-one-way` | R2 | 31 |  | 2 |
| `tehas-install-layout` | R1 | 49 |  | 18 |
| `tehasbot-commands` | R2 | 4 |  | 2 |
| `incus-argv` | R2 | 206 |  | 0 |
| `hand-copied-tehas-fixtures` | R7 | 24 |  | 24 |
| `label-words` | R1 | 19 |  | 0 |
| `label-words-prompts` | R1 | 11 |  | 0 |
| `industry-labels` | R1 | 7 |  | 0 |
| `markers` | R1 | 9 |  | 2 |
| `industry-headers` | R1 | 12 |  | 12 |
| `repo-names` | R1 | 7 |  | 3 |
| `instance-env-keys` | R1 | 23 |  | 23 |
| `token-shapes` | R1 | 19 |  | 0 |
| `settings-files` | R1 | 12 |  | 0 |
| `settings-root-items` | R5 | 229 |  | 132 |
| `settings-items` | R5 | 255 |  | 222 |
| `issue-max` | R1 | 8 |  | 0 |
| `tag-order` | R1 | 11 |  | 0 |
| `pull-structs` | R1 | 8 |  | 0 |
| `beat-type` | R1 | 2 |  | 0 |
| `live-json` | R1 | 8 |  | 7 |
| `foreign-sql` | R1 | 14 | 15 | 2 |
| `pi-wire` | R1 | 23 |  | 0 |
| `chat-wire` | R2 | 52 |  | 14 |
| `exit-literals` | R1 | 87 |  | 0 |
| `untyped-signatures` | R4 | 570 |  | 235 |
| `untyped-fields` | R4 | 53 |  | 44 |
| `untyped-fakes` | R4 | 108 | 108 | 106 |
| `core-effects` | R3 | 0 |  | 0 |
| `core-untyped` | R4 | 8 |  | 0 |
| `core-supplier-words` | R2 | 21 | 23 | 0 |
| `core-inward` | R8 | 1 |  | 0 |
| `untyped-defaults` | R4 | 141 |  | 42 |
| `github-statuses` | R6 | 25 | 47 | 5 |
| `tests-incus-argv` | R7 | 326 |  | 3 |
| `tests-tehas-argv` | R7 | 68 |  | 32 |
| `tests-chat-wire` | R7 | 63 |  | 25 |
| `tests-graphql-text` | R7 | 25 |  | 0 |
| `pages-untyped` | R4 | 23 |  | 1 |
| `pages-json-parse` | R4 | 4 |  | 0 |
| `feature-words` | R1 | 0 |  | 0 |
| `labels-tsv` | R1 | 0 |  | 0 |
| `factory-api-types` | R1 | 0 |  | 0 |
| `event-names` | R1 | 0 |  | 0 |
| `obeya-sentences` | R1 | 6 |  | 0 |
| `tests-reach` | R5 | 265 |  | 200 |
| `adapters-inward` | R8 | 2 |  | 2 |
| `shared-inward` | R8 | 0 |  | 0 |
| `loop-control-inward` | R8 | 0 |  | 0 |
| `loop-control-packages` | R8 | 0 |  | 0 |
| `exit-outside-industry` | R9 | 0 |  | 0 |
| `workshop-sessions-inward` | R8 | 0 |  | 0 |
| `workshop-auth-inward` | R8 | 0 |  | 0 |
| `workshop-sync-inward` | R8 | 0 |  | 0 |
| `provision-inward` | R8 | 0 |  | 0 |
| `provision-loop` | R8 | 0 | 1, held by D3: `limit_known` stays in `industry_loop::control` (the owner's D3, see Floors) | 1 |
| `industry-loop-inward` | R8 | 0 |  | 0 |
| `service-containers-inward` | R8 | 0 |  | 0 |
| `industry-host-inward` | R8 | 0 |  | 0 |
| `industry-host-millwright` | R8 | 0 | 1 | 0 |
| `wire-dispatcher` | R1 | 0 |  | 0 |
| `tehas-reads-untyped` | R6 | 121 | 111 or 103, by mapping (below) | 30 |
| `incus-unbounded` | R6 | 0 | 0 | 0 |
| `incus-stderr-text` | R6 | 4 | 4 | 0 |
| `systemctl-argv` | R1 | 55 | 55 | 0 |
| `git-argv` | R1 | 27 | 27 | 3 |

The last five rows were measured later, on 2026-11-29, in the same way. At
fork-era paths, four of them read the same files as today, and none of the
files they allow existed at the fork, so nothing was left out.

Six cells were measured again on 2026-11-30, at 25f5bc49, in the same way:

- `incus-argv` is 206, not 199, since #1870 widened its pattern to also
  catch `INCUS`, `'incus'` and `incus '`.
- `core-effects` is 0, not 2, since #1778 took rubrics' files out of the
  check with the crate, and its 2 places at the fork were there.
- `foreign-sql` is 14 and 15, not 16 and 17, since #1778 took the
  engineer's `scores` table out of its pattern.
- `fake-github-shapes` at fork-era paths is 25, not 31, since #1748 made
  github-client's fake.rs its one file, which maps to
  testing/src/fake_github.rs alone, without fake_github_app.rs.
- `untyped-fakes` at fork-era paths is 108, not 111, since #1724 deleted
  testing's fake_github_app.rs, mapped to industry's tests/it/common, so
  its files no longer take it in.
- `token-shapes` is new, added at #1994 after this table was written, and
  it had no row; it is 19 at the fork, every place outside crates/redact,
  which did not exist then.

`tehas-reads-untyped` reads only some crates, so its number at fork-era
paths depends on which fork files became which files of today. `git diff
-M30%` from the fork gives the renames. Of the 121 places at the fork:

- 12 are in files now in a crate the check does not read. Seven are now
  industry-host's: host/check.rs 2, host/creds.rs 2, host/preflight.rs 1,
  host/settings_phase.rs 1 and host/upgrade.rs 1. Five are now
  service-containers': workshop.rs 3, wizard.rs 1 and obeya.rs 1.
- 6 are in industry's backend.rs, now provision's incus/factory.rs, which
  the check allows.
- `crates/control` adds none.

Without all 18 the number is 103. Three of these renames are matches
under 52%: obeya.rs (36% the same), wizard.rs (42%) and backend.rs (51%).
With their 8 places kept, it is 111. Five more places are in millwright's factory/mod.rs. Part of that
file became factory/backend.rs, which the check allows, and those five are
not mapped: both numbers count them. This page chooses neither number. Both
are above the max now, 32.

### Temporary rises

The counts whose max is above their fork value at fork-era paths, each
with what raised it and the step that brings it back. The trio's gate
fails any count left above its fork value at the end, so each must be
cleared before readiness. `provision-loop` (0 at the fork, 1 now) is no
rise but a floor (see Floors). No count is a rise since IND-G1 B1, so the
table has no row. The one count above its fork value at today's paths is
`fake-github-shapes` (25): its 0 at the fork is a measure of the file then
living elsewhere, and it is 25 at fork-era paths, so the number is the
fake's own shape. Since #1846 the check counts every `/login/` route, and
one of the 25 is a route added since, the device flow's start.

| Check | At the fork | Max now | Why | Removed by | Rough date |
| --- | --- | --- | --- | --- | --- |

`incus-unbounded` was the table's one row: 0 at the fork, it opened at 11
with #1779, with the machine port, and counted the Incus calls that rode
the runner's flat bound. Its pattern names types that did not exist at the
fork, so it finds nothing there. It fell to 10 at IND-G7a and to 0, its
fork value, at IND-G1 B1, which gave each of those calls a bound of its own.

The like-for-like number, how many Incus calls had no bound at the fork, is
not known. A search of industry's source at 033fd78a for calls of `run_env`,
`run_last_error`, `runner.run` and `r.run`, outside the runner itself, finds
four lines: create.rs:2031 and :2032, archive.rs:315 and host/check.rs:36.
By reading, the runner waits on all of these with no time limit, and all
four can carry an Incus command. Not traced: which Incus steps reach
create.rs's two lines, fleet's calls, and any call through a variable of
another name. Four call lines at the fork and the ten adapter lines at
IND-G7a are different units, so neither stands for the other.

The other four late measures are below their fork values. They opened at
these counts: `tehas-reads-untyped` 93 (#1909), `incus-stderr-text` 4
(#1779), `systemctl-argv` 35 (#1840) and `git-argv` 21 (#1874). What is left:

- `incus-stderr-text`: none, since IND-G1 slice 8a.
- `systemctl-argv`: none, since #1978: every caller asks argv-owners/src/systemd.rs (provision/src/systemd.rs until #1978's remainder).
- `git-argv`, 3: two apt package names and one ssh username, its floors; xtask
  and the workshop ask the owner since #1978, and millwright since its
  remainder, when the owner moved to the
  argv-owners crate. Its `why` names them.
- `tehas-reads-untyped`, 30 (32 before the rc.1 batch took archive.rs's export read): its `why` names each. A written departure past 2.0 to 2.1 (D2, #2035).

Not in the table since #1671: `tests-chat-wire` (63 at the fork, 64 since #1562's answer press) fell to 56 when the terminal chat's tests went, under its fork value. The table has had no row since IND-G1 B1. A pull request that raises a count above its fork value adds a row here with the step that takes it back.

## Departures

By rule, with the file and line where each was found. A check that counts
the departure is named.

### R1 One owner per piece of knowledge

- github.com's paths and documents outside the adapter: none since I4 but the 2 written floors, and two lines counted by name since (`github-rest-paths` 4: the workshop's test naming the gone `--github-api` flag and xtask's codeload URL, the floors; the root of the fixture entry, tehas-app/tehas-industry#2919; the person's user path in the minting laws, the programme manager's grant of 2026-12-19). The gateway adapter's own github.com paths sit in their one named place (`github-rest-paths-place` 6: crates/gateway/src/adapter/app.rs, the API root, the web flow's exchange, a repository's installation, the App's path, the bot account's path and the access tokens); crates/gateway/src/adapter/paths.rs, which held the two forwarded routes from tehas-app/tehas-industry#2618, went with tehas-app/tehas-industry#2819; `github-graphql` 0 (111 and 30 at the fork).
- github.com's state words read outside the adapter: `github-state-words` 0 since I4 (71 at the fork). Open, to 2.1 with `Anonymous`: the stranger's REST answers compare a lower-case `state`, which the check does not read (wizard/src/tools.rs:298; #1767).
- Pull request types: `pull-structs` 0 since I4 slice 19 (8 at the fork); the callers read tehas-ports' `Change` and `ChangeItem`.
- The factory's install layout in 5 files (`tehas-install-layout` 18 since the rc.1 batch took adopt.rs's three `libexec/store` reads and moved millwright's `tehasbot` line into factory/backend.rs, 21 since IND-G3 host rows S2, 25 before with the four `runuser` lines of industry-host/src/settings_phase.rs, whose host-local runs ask the machine port; with the pattern widened at I6 to `{}/tehas/`; 40 at the fork with the narrower one): millwright/src/factory/backend.rs:54,64,108, provision/src/adopt.rs:177-272, create.rs:704-3157, factory-api/src/settings_rules.rs:22 and its test module src/tests/settings_rules.rs:44. A written departure past 2.0 to 2.1 (D2, #1983): the machine adapter alone spells it.
- ~~`bug` and `urgent` written outside the industry labels queue::ticket names, at queue/src/release.rs:482,484.~~: named at #2028 (2.1): `BUG` and `URGENT` in queue::ticket's industry labels, which release.rs reads, the issue type `bug` compared against the same `BUG` in any case. The label words in text and the other labels industry writes moved to their owner in I2 (`label-words`, `label-words-prompts`, `industry-labels` 0).
- Markers restated: `markers` 2 (9 at the fork by today's check), queue/src/order.rs:188 and its JS copy, both floors. Since I4 the adapter reads and writes every marker (`marker_text`, `marker_write`).
- The issue bound: `issue-max` 0 since slice C9 (8 at the fork). Each caller reads factory-api's `ISSUE_MAX` (factory-api/src/lib.rs:1072), and the refusals that name it are built from it.
- Repository names (`repo-names` 3, by line in Floors: three floors; workshop/src/report.rs:8 reads `settings::view::annex::OBEYA.repo` since slice C11, the entry's since #2527 A2). ~~Release asset names twice: provision/src/create.rs against xtask/src/lib.rs, industry-host/src/front.rs against xtask/src/lib.rs.~~: one owner since #2029, provision/src/layout/release.rs (`tehas_tarball`, `tehas_front`, `TEHAS_FRONT`), which create.rs, industry-host's front.rs and xtask read.
- One liveness beat: `beat-type` 0 since #1981 (1 before, industry-loop/src/liveness.rs's own struct); the session writes and the loop reads `wire::Beat`.
- live.json read through a private copy (`live-json` 7): industry-loop/src/usage.rs and usage_db.rs, industry/src/main.rs. A written departure past 2.0 to 2.1 (D2, #1981): read gateway::live's types.
- Foreign SQL (`foreign-sql` 2; 12 before #1952 moved `industry-mcp`'s reads of the tickets index into millwright, the crate that creates it; 17 before mcp/src/scores.rs went in 2.0, 13 before #1813 took the inbox's unread count): workshop-sync/src/activity.rs:76, millwright/src/mem/stats.rs:138. A written departure for 2.0 to 2.1, the owner's decision of 2026-11-29 (D2), #1952.
- pi's records read in rpc.rs alone: `pi-wire` 0 since #1981 (8 before, in workshop-sessions/src/session.rs); the session asks rpc.rs's `Response` and `streaming`.
- x-industry headers as literals (`industry-headers` 12, by line in Floors: four floors, eight open). The eight are a written departure past 2.0 to 2.1 (D2, #1980).
- instance.env keys with no constant (`instance-env-keys` 23, settings allowed, by line in Floors: factory-api's test samples 16 a floor, seven reads outside settings open). The seven are a written departure past 2.0 to 2.1 (D2, #1980).
- `industry.toml` and `factory.toml` opened, joined or written outside settings (`settings-files`): 12 at the fork, in industry/src/edit.rs, workshop.rs, create.rs, lifecycle.rs and fleet/src/push.rs; 0 since I5, which moved the writer into settings::edit.
- ~~Three env-file readers: settings envfile.rs:186 (`value_of`), lib.rs:5884 (`env_value`), and industry/src/millwright.rs:37-43 (`token`, its own `split_once('=')`).~~: two since #2029, both in settings: envfile's `value_of` reads the secrets file, millwright's gateway key among them, and `env_value` is the reader of the shell grammar, the files tehas sources as shell (`instance.env`, `millwright.env`). Since #2029's part D every read of `instance.env` goes through `env_value` or `env_assignments`, built on it, and none through envfile (#2433).
- ~~The service container recipe twice: service-containers/src/wizard.rs and obeya.rs (industry's before I7 step 13; the concierge's third went in 2.0) (root_dir, put_read, digest, check_address, check_sandbox, BOOTS)~~: gone at IND-B65 fold 1 (2026-11-26): service-containers/src/service.rs holds the recipe over a descriptor of what the two differ on, and the files keep their words and their own halves.
- ~~gh token and config files: provision/src/github.rs, and gh's config.yml and hosts.yml in github-client's `ports::gh_files`~~: gone in 2.2. No program asks `gh` for its token since #2904 (`gh-token` 0) and none writes its files since #2932. The `user` and `token` files of git's credential helper have one owner, port-site's `entry::git_files`.
- ~~Exit statuses as literals (`exit-literals` 78, 84 before the concierge and the engineer went in 2.0, 85 before the gate's exit 69 went): industry/src/main.rs (67), host/cli.rs (11).~~: named at IND-G5 PR 2 (2026-11-27): `pub const EX_...` in the two files that end with them, the meanings still docs/contract.md's, and the seven statuses still frozen in api/surface-2.0.txt.
- Refresh outcome words as text: ~~industry-loop/src/status.rs:153,196, wire/src/refreshes.rs:54-72~~ typed at #2028 (2.1): the snapshot's ask carries `wire::refreshes::AskOutcome`, a closed enum spelled as the same three words. ~~Open: `ASKED_HOLDS` restates `RECHECK` (wire/src/refreshes.rs:32), as industry-loop's control module may name no wire (`loop-control-inward` 0).~~ `RECHECK` is decision's since #2028: wire's `ASKED_HOLDS` is twice it, and control::refresh re-exports it, so the control module still names no wire. A written departure past 2.0 to 2.1 (D2, #2028).
- ~~decision::Why rendered twice: industry-loop/src/tick.rs:1344-1354, industry-loop/src/control/mod.rs:117-127.~~: owned at #2028 (2.1): `Why::word` and `Why::reason` in decision, the words unchanged. Two renderings stay, for two readers: one rendering with a prefix would change the words `industry status --json` carries and the reason the factory shows.
- ~~Secret token shapes known three times, and the three disagree~~: gone at G10 slice S3 (2026-11-30, #2003 in #2005). crates/redact is the one owner of the shapes, and `token-shapes` is 0 with max 0, so a new table of shapes outside redact fails the gate. S5 (#2004) and S6 (#2006) add none: their exits and settings' value check ask redact and name no prefix. Left, each written down: the audit's any-case, any-length match over a git configuration is its own rule on purpose, over `GITHUB_PREFIXES`; the replay keeps its own rule after github.com's prefixes and scrubs no other shape (G10 A4, #2012, under "Settings and secrets"). What it was: workshop-sessions/src/scrub.rs `SHAPES` (since I7 step 7; workshop/src/scrub.rs since the workshop prep, console.rs before), 11 prefixes with a least length after them (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`, `github_pat_` 16, `glpat-` 16, `xoxb-` and `xoxp-` 10, `sk-` 16, `AKIA` 16); millwright/src/audit_agent.rs:438 `TOKEN_PREFIXES` (gone at S3), github.com's six prefixes with no length; millwright/src/file_issue.rs:305 `TOKEN_RE` (gone at S3), github.com's prefixes with 20 or more after them, `sk-` with 20 or more, and private key blocks, which neither of the others knows. scrub is the workshop's one owner of its masking rules, not the workspace's. Home: step 7 of I7 (workshop-sessions, which takes scrub) puts the shapes in `settings::secrets`, which both workshop-sessions and millwright depend on, and millwright's two ask it there. Step 7 moved scrub with no change and left the shapes where they were: one table for the three changes what millwright's two refuse, a change of behaviour of its own, so it is a pull request of its own after the move. Since G10 slice S1 the owner is crates/redact, not `settings::secrets`: github-client must ask it too and depends on no settings. It holds scrub.rs's rules with private key blocks and JWTs added, with a test per shape on one corpus. It does not yet take file_issue's match of `gh[pousr]_`, `github_pat_` and `sk-` inside a word, the any-length github.com prefixes of audit_agent.rs and replay.rs, or audit_agent.rs's lowercasing; S3 and S4 decide those (S3: `holds_secret`, the gate a refusal asks, takes file_issue's prefix inside a word and the mask does not; the audit keeps its any-case, any-length match over a git configuration as its own rule; a name's value, `Bearer` and `Authorization` refuse only when they look like a credential, so prose passes); `token-shapes` counts the shapes still written elsewhere, and slices S2 to S7 move each caller and lower it to 0. S1 changes no caller's behaviour. S2 (8, from 24) takes the workshop's callers to redact and deletes scrub.rs: its three exits that masked now also hide private key blocks and JWTs. S4 (2, from 8) takes github-client's replay to `GITHUB_PREFIXES`. S3 (0, from 2) takes millwright's two: file-issue refuses through `holds_secret` and the audit reads `GITHUB_PREFIXES`.
- The adapter's fake restates about 40 REST shapes and routes 11 documents by query text: github-client/src/fake.rs (`fake-github-shapes` 25, the device flow's start among them since #1846), the adapter's own since I4 slice 23 (testing/src/fake_github.rs before), behind its `fake` feature, which only dev-dependencies turn on. The consumers' tests that mint its tokens still use it: the workshop's serve.rs and wizard_api.rs and workshop-sync's watch.rs. `fake-github-shapes` is a written departure past 2.0 to 2.1 (D2, #1979).

### R2 Ports in our terms

- **The wizard reads the code host through `github_client::anonymous::Anonymous` until 2.1** (written departure, the lead's ruling on I4 slice 21, #1714; a written departure for 2.0 by the owner's decision of 2026-11-29 (D2), ended by #1767). github.com's GraphQL takes no anonymous reader, and the adapter's `Board::work_item` and `Tickets::search` are GraphQL questions, which it refuses for `Actor::Anonymous` with nothing sent. The wizard (wizard/src/issues.rs, tools.rs) keeps `Anonymous`, its `_as` reads carrying its given token, and a tokenless read that finds github.com's anonymous allowance at the stranger's reserve makes the next reads wait for it to renew (the private `RESERVE`, ten, github-client/src/anonymous.rs:30; a search is not held to it). The concierge, its other user, went in 2.0, and with it the items only it used: `Seen`, `visibility`, `reserving`, `renews` and the no-token `issue` and `search` (tehas-5b's ruling, 2026-11-25). anonymous.rs keeps `clean_words`, `last_page` and `Anonymous` with `new`, `new_at`, `issue_as` and `search_as` public. 2.1 builds an anonymous REST mapping of those reads in the adapter, with the reserve as adapter policy by caller.
- **The tests that write 1.x's wire texts and labels into tehas's fake World read them through `github_client::ports` until 2.1** (written departure, the lead's ruling on I4 slice 23; a written departure for 2.0 by the owner's decision of 2026-11-29 (D2), ended by #1953). The adapter's reading and writing of its own wire text is public there (`mark_of`, `label_of`, `markers_of`, `read`, `blocked`, `write`), the `legacy` module's readers moved whole into `ports::text`, a module private to `ports` since #1985 that names them by a named list. Its callers outside tests: the millwright's index of schema 1, brought over to schema 2 through `markers_of` so a 1.x upgrade reads as before (millwright/src/tickets.rs, `Index::bring_over`); the workshop's labels as named on its pages and in its events (workshop-sync/src/open_work.rs, tickets.rs, ticket_chat.rs, obeya.rs, obeya/item.rs). The tests' fixtures (millwright/tests/it item.rs, tickets.rs, hold.rs, industry.rs, reserved.rs, rules.rs; workshop-sync/tests/it support.rs and the files that build on it; workshop/tests/it ports_fake.rs, ticket_page.rs, obeya_routes.rs, wizard_api.rs, web.rs, site_shaped.rs) still hold github.com's text and labels and turn them into typed marks and markers with these. 2.1 rewrites them to write typed marks and markers into the World, and the readers the tests alone use (`read`, `blocked`, `write`) go private then.
- ~~github-client's API is `call(method, path, Value)` and re-exports hyper types~~: gone at I4 slice 23 with the App's `Client`. `github-calls` (5) counts the wizard's calls of the workshop's own routes (wizard/src/workshop.rs), the same shape and no call of the adapter; `github-calls-split` is 0.
- ~~workshop `Gh::as_person(Method, path, token, Option<Value>)`~~: gone at I4 slice 20b with workshop-sync's `Gh`.
- ~~industry::github path helpers `get_as_app`, `get_anonymous`, `post_anonymous`, `repo_get`~~: gone by I4 slice 22b.
- ~~`ports::Issues::issue -> Option<Value>` in ISSUE_QUERY's shape~~: gone at I4 slice 17. The ticket pages read `Board::work_item` and press with `TicketWrites::apply` (workshop/src/ticket_port.rs); `ports::Reads::ticket` answers the board's `WorkItem`.
- `console::Consoles` (workshop/src/console.rs) is over factory-read's `Reads` and gives its `TicketRuns` and factory-api's types (`SessionDetail`, `LogChunk`, `StatusAnswer`), so it is no longer a departure.
- `model_client::Model::ask(&[Message], &[Tool])` (gone in 2.3 with the chat about a ticket, tehas-app/tehas-industry#3129) since the model port; the chat wire built by callers went then (`chat-wire` 14: what is left names the fields tehas, pi and the wizard own, not the gateway's wire, a floor by the owner's decision of 2026-11-29 (D3), see Floors). Open, after 2.0: a tool's schema and arguments and a reply's schema typed in model-client (the model's wire group of the untyped counts), a written departure for 2.0 by D2, #1948.
- `mcp::Client::call(tool, Value)` is crate-private since the rc.1 batch: `industry-mcp call` takes `mcp::ToolArgs` (a JSON object) through `Client::call_text`, and every other caller uses the named reads since I8's second part.
- `create::Runner` carries `github_api()` (provision/src/create.rs:361), and is a program-and-argv port: callers outside an adapter name systemd-creds and systemd-run (industry-host creds.rs, upgrade.rs), curl (provision analytics.rs) and logger (provision journal.rs); the loop's liveness `Probe::exec(&[String])` (industry-loop/src/liveness.rs) is the same shape. A written departure past 2.0 to 2.1 (D2, #2030): named steps of an adapter that alone names the program, and `github_api()` to the adapter's site. `Backend::run(factory, &[String]) -> Output` (factory-api/src/factory.rs), now behind the `Factory` handle's named methods; its `Output` is D10's floor.
- ~~Incus spelled by every caller (`incus-argv` 172, most through the `incus(` step helpers); no Incus adapter~~: gone at IND-G1. Every caller acts through the machine port, and the Incus adapter (provision/src/incus/) alone writes its lines (`incus-argv` 0) and reads its answers (`incus-stderr-text` 0). Since slice 13 the port's traits and their callers name no adapter: the binaries pass it in. Left, written here: the async factory API `Backend` over Incus (`provision::backend::Incus`, the adapter's incus/factory.rs) stays its own trait beside the sync port, a written departure past 2.0 to 2.1 (D2, #2030): it rides the machine port or is named as the one factory adapter.
- git spelled by every caller: a new check, `git-argv` 15 since the calls asked the owner (#1902 #1903 #1904), 21 at IND-G5 PR 1. IND-G5 gives git argv one owner, crates/provision/src/git.rs, whose one fn writes the program and the arguments of a git command. The count is a baseline, measured from the "Outside systems" table, not a target: 13 places folded, for good (service-containers workshop.rs 7, industry-host settings_phase.rs 2, provision lifecycle.rs and create.rs 1 each, fleet push.rs 2, which went whole in #1932), and the callers that stay are named in the check's `why`. Of the 15, the 3 that build no git command (two apt package names, an ssh remote's user) are floors by the owner's decision of 2026-11-29 (D3, see Floors); the other 12 are a written departure past 2.0 to 2.1 (D2, #1978). Since #1978, 7: xtask's 7 and the workshop's 1 ask the owner; 4 were left in the three crates with no path to provision. Since #1978's remainder, 3, the floors alone: the owner moved to crates/argv-owners/src/git.rs, which every crate may ask, and the 4 ask it.
- millwright's release tracker reads and writes through tehas's ports since I4 slice 15, and file-issue since slice 12; neither takes `Value`, search syntax or a file path now.
- ~~fleet's own ssh transport and factory backend, which its report used~~: gone in #1932 with the report. fleet's calls of the adapter went with #1741 (I4 slice 23's preparation): it opens no pull request.
- `tehasbot` run directly, not a `tehas` command (`tehasbot-commands` 2, a floor by the owner's decision of 2026-11-29 (D3), see Floors). adopt ran tehas's internal `libexec/store check` on both sides until the rc.1 batch (#2026). It asks `tehas state check --json` now, through `factory_api::store` (`StoreCheck`, `store_check_args`). The feature is `state-check` (`factory_api::STORE_CHECK`; vendor/tehas/host/docs/api.md, "tehas state check"). adopt refuses a machine whose tehas lacks it.
- millwright's GAP reads of a factory's files over ssh (millwright/src/factory/mod.rs, `Tehas::on_host`) go against AGENTS.md hard rule 1. They are the dispatcher's log for `decisions` and the sweep's held count, and `follow`'s tails of dispatch.log and refresh.log. They are also `park-evidence`'s read of the failing checks in a parked run's records, and `eras`' `docker images`. tehas 2.0's API has no answer to these; what it would need is asked in tehas-app/tehas-factory#3603. A written departure past 2.0 to 2.1 (D2, #2027): each read moves to the API command tehas ships for it, and `on_host` goes once nothing uses it. The cleaner, kind a of #2027, is the rc.1 batch's (#2026).
- Port methods the adapter does not build answer `Refused(Unsupported)`: the code host's `changed` and `remote` (github-client/src/ports/code_host.rs:485 and 500; `remote` first refuses a push by an actor that may not push), the blueprints' `comments_by_id`, `body_edits`, `comment_edits`, `search`, `fetch` and `changed` (blueprints.rs:455, 461, 465, 469, 499 and 503, each through `not_yet_blueprints` at 434), and the tickets' `note_edits`, `closed_since`, `recently_closed` and `changed` (tickets.rs:1547, 1577, 1621 and 1645). No production code outside github-client calls one; the adapter's own decorators (ports/health.rs, ports/words.rs) pass them on. The refusal is the port's own answer for a read the adapter does not hold. Not a D1 floor: a written departure past 2.0 to 2.1 (D2, #2030): the change that first needs one builds it in the adapter, or the set is written as a floor accepted by name.
- The core reads no github.com field (`core-supplier-words` 0 since I4; 23 at fork-era paths): queue's blocked rules and the loop's refresh read tehas-ports' types.

### R3 Pure core

- A sandbox in the pool (#1848, #1849): `decision::place` says whether the pool has room for one more, counting each factory's cycles and sandboxes against the ceiling as `decide` does, and `control::life` is the one rule for a sandbox's life, from its start, what the front door saw of its use and the clock, all passed in. industry-loop's `sandbox` module is the shell: it reads the factories through `factory_api`'s handle, asks the two, and starts or saves through `tehas session`. Its tests drive `factory_api::fake`, a fake factory that keeps sessions as the interface posted on tehas-factory #3424 says.
- The core reads no files since I3 (`core-effects` 0): rubrics took its files from its caller, until it went with the engineer in 2.0.
- Who may enter a sandbox (#1845): `sandbox::enter` decides from the login, the factory, the factories whose sandbox is on and the adapter's answer, all passed in, and keeps nothing, so each connection is judged on its own answer. `sandbox::ask` puts the question to the identity port it is handed and maps every failure to an unread answer; it opens no connection itself. `core-effects` reads crates/sandbox/src/** (0).
- The events (I11): wire's events module decides which events a poll holds (`events::witness`) and calls the listeners; industry-loop's `tick::raise_events` reads history, passes the time in and raises. `core-effects` reads crates/wire/src/events/** since I11's first pull request (0).
- industry tick.rs kept the gateway's SQLite inside the turn until IND-G10 S1 (2026-11-28): the turn asks `tick::Ledger` and passes its typed `Totals` to the pure fail-closed mapping (`spent_map`), as it had taken the disk guard's hold in beside `--state` (`provision::disk::hold_beside`); `usage_db::UsageDb` is the adapter and keeps rusqlite on its side, in industry-loop's `usage_db.rs`, until the grade's follow-up moves that module to the gateway or its own crate. Other code still holds parts of the gateway's file layout (the "Gateway live.json" and "Gateway records file and rotation name" rows). Both are a written departure past 2.0 to 2.1 (D2, #2031): `usage_db` moves to the gateway or its own crate, and the layout is read from the gateway's own module. status::view read the host's skills record from the disk until I7 step 10, which passes it in from main.rs.
- Effects beside the pure parts in one module: workshop-sync milestones.rs:644-657 (`write_extra`), activity.rs:49-100 (`read`) and github.rs:1570-1585 (`write_pair`); workshop record.rs:46-57 (`write`); industry-loop usage.rs:84-111 and 135-158 (`open_today` opens the files, with the folder and file starts that `rotated_files` reads; `lines_of` reads the records); industry om.rs. workshop-sync's liveness.rs:50-60 (`read_mark` and `write_mark`, beside the pure `due` at 23-41) left this list at IND-G10 S3: the mark's io went to the watch shell, beside `watch::keep_status`, which already read the clock, and liveness keeps the pure read only. IND-G10 slice 9 (2026-11-28) moved some of three of these into their own fns: `extra_text` and `extra_new` decide what the milestones' file holds, `text` makes the record's line, and `open_today` opens the usage read's files, after `rotated_files` has read the folder and each rotated file's start. The effects are still in those modules. A written departure past 2.0 to 2.1 (D2, #2031): each module keeps its decisions in pure fns and its io in the shell that calls them.
- Mixed rules and effects: workshop-sessions session.rs read HOME in its path builders and the process environment when it started a pi until IND-G10 S7, which takes home and pi's four variables (`KeptEnv`) as values the caller reads once at startup; provision's boot wait, in the Incus adapter (incus/mod.rs:372-410; industry create.rs:755 at the fork), times itself with `Instant`, a monotonic clock; lifecycle.rs:882 called `net::now()` in the upgrade flow (`web_kit::now()` before I7 step 3) until IND-G10 slice 9 (2026-11-28): the command passes its clock in, and the upgrade still reads it after the drain, just before the archive.
- No plan and execute split in long flows: provision/src/create.rs:2829-3057 (`install`; industry's before I7 step 12). A written departure to 2.1 by the owner's decision of 2026-11-29 (D5), #1927.
- The wizard's turn loop, which mixed decisions with store writes and calls (wizard/src/turn.rs's `apply` and `run`, beside a pure `plan`), went with the wizard in 2.1 (#2745), and its written departure (D2, #2031) with it.

### R4 Typed seams

Today's counts (I4 slice 23b). Every `Value` left in a function, a field
or a default is written by group (see Floors), as I8 asks: a floor, or a
written departure to 2.1 (the model's wire, the stranger's reader, the
pages' and Obeya's JSON). The departures are written
departures for 2.0 by the owner's decision of 2026-11-29 (D2): the model's
wire #1948, the stranger's reader #1767, the pages' and Obeya's JSON #1949
("Written departures past 2.0"), and the config.json writers and the words
as `String` below, #2032.

- `Value` in 235 function signatures in `src` (`untyped-signatures`; 236 before the rc.1 batch made `mcp::Client::call` crate-private, 244 before the model port took typed messages and tools, 570 at the fork, 528 at I8's second part, 312 at I4 slice 20b, 293 before 2.0's removals and the runs page's whole-reads one): floors: the MCP wire and the factory's answers 41, the fakes and tests 34, others' files and wires 8, pi's RPC 3, and 3 that are not serde_json's (`toml_edit`, `rusqlite`); written departures to 2.1: the pages' and Obeya's JSON 93, the model's wire 46, the stranger's reader 7. I4 typed the adapter's: no seam of ours to the adapter takes or gives `Value` but `anonymous::Anonymous` (R2, to 2.1).
- The workshop's store keeps typed records only since I7's workshop prep: a wizard draft's row is `store::Filed` and a change `store::ChangeRow`, each read and written in the JSON text the store kept before, so kept rows still read. No stored JSON of a shape industry does not read is left in store.rs.
- `Value` in 44 public fields (`untyped-fields`; 53 at the fork, 48 at I4 slice 18, 47 before 2.0 removed the engineer): the fakes 32 (github-client/src/fake.rs 28, testing/src/fake_mcp.rs 4), factory-api 7 (mcp.rs 6, lib.rs's `cycles`), the model's wire 1 (model-client `Call.args`) and the pages' JSON 4 (wizard `workshop::Answer.body`, workshop `wizard_api::Reply.body` and `fragment::Kept.fragment`, workshop-sync `flow::Event.fields`).
- The fakes carry `Value` (`untyped-fakes` 106: github-client/src/fake.rs 77, testing/src/schema.rs 17, fake_mcp.rs 10, fake_http.rs 2).
- The pages' JSDoc types and their JSON readings are the Interface's since tehas-app/tehas-interface#22: `pages-untyped` (1 before, kit.js's props; D2, #1984) and `pages-json-parse` are 0 here and count any page a crate draws again.
- The core takes no `Value` (`core-untyped` 0; 8 at the fork, queue/src/blocked.rs's, typed at I4 slice 6).
- Missing fields defaulted, not refused (`untyped-defaults` 32; 42 before the ticket wizard and the ticket page's parts went (#2745, tehas-app/tehas-interface#22), 141 at the fork, 123 when the terminal chat went, 46 at I4 slice 20b, 45 before #1776 took the patrol's 1, 44 before the model port typed a tool's arguments; a chain rustfmt splits over lines is not seen): workshop-sync/src/assistant.rs 13 (a tool's arguments), the pages' JSON 7 (workshop web.rs 3, workshop-sync ticket_chat.rs 2, flow.rs 1 and obeya.rs 1), pi's RPC 2 (workshop-sessions rpc.rs), the fakes 4, and 6 shown, decided as floors by the owner's decision of 2026-11-29 (D1) (github-client setup.rs 2, industry-host preflight.rs 2, mcp lib.rs 2). GitHub's answers read with a default went with I4 (industry-loop reviews.rs, millwright github.rs and stale.rs, industry-host github_setup.rs, queue blocked.rs).
- Request bodies parsed by hand at the route: workshop web.rs, web/obeya.rs (`object`) and ticket_acts.rs (`parse`; wizard_api.rs until the wizard went in 2.1, #2745); each refuses a body that is not a JSON object with 400. The wizard's web.rs (`read_body`), which read an empty body as `{}`, went with the wizard in 2.1 (#2745). Part of the pages' and Obeya's JSON, a written departure past 2.0 to 2.1 (D2, #1949).
- Untyped config.json writers: service-containers/src/obeya.rs (industry's before I7 step 13), as written at the fork, read typed by tehas-obeya. service-containers/src/wizard.rs and its reader, wizard/src/config.rs, went with the wizard in 2.1 (#2745). A written departure past 2.0 to 2.1 (D2, #2032): written from the type its reader reads, in one module.
- Words as `String` across a seam: wire::refreshes::Ask.outcome, wire::status Factory.priority, factory-api Hold.why, Cycle.outcome, settings `Problems(pub Vec<String>)`, as written at the fork. A written departure past 2.0 to 2.1 (D2, #2032): each word an enum or a named type, the wire text unchanged.

### R5 Deep modules

- `tests-reach` (82 since 2.4, where fleet's three went with it; 99 since #1952, where mcp's `records` went with `industry-mcp` to millwright as a private module whose items are named at the root, so millwright stays at 5; 100 since #1985's github-client step, when `ports::text` became private and no crate was left above 5; 200 since G10 slice S2 took workshop-sessions' `scrub`, 201 since #1932 took fleet's `github` and `report`, 203 since #1872 moved millwright's `pub mod bounded` into the new crates/bounded, 204 since 2.0 removed the concierge, the engineer and the patrol, 232 before; 259 at I7's first PR, 260 since #1556 added github-client's `app`, 259 since step 3, net, #1557, and at step 4, where web-kit's `util` became settings' `secrets`, 262 at step 5, site, where web-kit's three modules and the workshop's `markdown` moved into site, 262 since step 6's third part made the panels' HTML halves modules of their own: `achievements_panel`, `activity_panel`, `liveness_panel`. That is 3 more until workshop-sync's surface is narrowed: step 9 moves the read halves there, still public, and I4's workshop step puts them behind `Board` and the ports; 262 at step 7, where the workshop's twelve session modules became workshop-sessions' own, still public; 262 at step 10, where industry's `mcp` went, its `remanufacture` became remanufacture's `factory`, and host's `layout`, `answers` and `units` became `layout` with `answers`, `release` and `units`; 263 at step 11, where crates/control became industry-loop and its `refresh` is nested in the `control` module, one more; 262 at step 8, where the workshop's `auth` and `presence` went to workshop-auth, auth as a private module re-exported at its root, presence public; 264 at step 9, where the workshop's `board` and the new `ports` became public, the two modules of workshop-sync's target surface: workshop 33 to 18 at the root (15 modules moved still public), workshop-sync 17 (those 15 plus board and ports); 263 at #1562, where `queue::question` went; 262 at #1605, where mcp's `server` went; 273 at I11's first pull request, #1604, which counts wire now that it has integration tests: its 9 root modules and `events::witness` and `events::rfc3339`; 276 at step 16's first pull request, where settings' `view`, `view::engineer` and `view::fleet` came, the consumers' views of the plan's table; 275 at its second, where settings' `atomic` became private) counts the public modules a crate's tests can name, root and nested, factory-api aside (wire too until #1604); D4's aim is 5 or fewer in each crate, listed per crate by the reports `tests-reach-crates` and `tests-reach-nested`.
- God crates: workshop (17,072 lines of `src` and 17 `pub mod` at its root at rc.1; 36,685 lines, 45 `pub mod`, tests reach all 45; 48 since the panels' HTML halves split from their reads, I7 step 6; 47 and 36,073 lines since markdown.rs went to site, step 5; 35 and 31,408 lines since the sessions went to workshop-sessions, step 7; 33 and 30,190 lines since the sign-in went to workshop-auth, step 8; 18 and 16,354 lines since the GitHub sync went to workshop-sync, step 9, whose 17 public modules its tests name) and industry (5,079 lines of `src` and 4 `pub mod` at rc.1, since I7 carved it; 29,001 lines of Rust, 33 `pub mod`, tests reach 31, at the fork). millwright is a library for two crates and a binary of 14 verbs (21 `pub mod` in lib.rs, 34 in all).
- God modules: workshop/src/web.rs (5,351 lines at the fork; `App` had 29 fields and 48 pub methods, and has 20 fields since I7's workshop prep gathered its kept state and channels in workshop/src/board.rs, then a private module, as one `Board`; workshop-sync/src/board.rs since I7 step 9, public), web/obeya.rs (1,914), workshop-sync/src/github.rs (about 67 pub items; the workshop's before I7 step 9), watch.rs (1,036); provision/src/create.rs (3,006; industry's before I7 step 12), industry/src/main.rs (2,384, argv by hand, gate, loop); settings/src/lib.rs (6,993, 98 pub fns, `load_each` 556 lines); millwright/src/factory/mod.rs (1,221), github.rs (1,555, five ports in one adapter); workshop-sync/src/milestones.rs (2,144; the workshop's before I7 step 9), workshop-sessions/src/session.rs (1,482; the workshop's before I7 step 7); service-containers/src/workshop.rs (1,807; industry's before I7 step 13), industry-loop/src/tick.rs (1,380; industry's before I7 step 14); millwright/src/bin/industry_mcp.rs (910; mcp/src/main.rs, 1,369, before #1952). The `public-items` report lists the widest modules.
- mcp was four crates in one (client, chat client, skill CLI with SQL, building server). The building server went at #1605 and the skill CLI with its SQL at #1952, to millwright, so mcp is the client and the chat client. web-kit was a grab-bag (replies, theme, gzip, modules; the connector and the clock went to net at I7 step 3, random bytes and the secret readers to `settings::secrets` at step 4). What was left went to site at step 5, with the workshop's Markdown renderer, so site holds what the web servers share and web-kit is gone.
- Pass-throughs: settings `pub use atomic::write_atomic`. Gone: workshop `web::SignedIn` (with the sessions of workshop-auth's `Auth`, 2.4), workshop-sync's `Gh` and its forwarding methods (I4 slice 20b), github-client's 1.x `Client` (I4 slice 23), provision/src/github.rs's `Http::new` wrappers (I4 slice 22b), web-kit's double paths (I7 step 5).
- Wide all-pub data: tick::Memory 24 pub fields, built 93 times in tests; Settings 24 pub fields; queue's structs (engineer's 167 pub fields went with it in 2.0).
- workshop-sessions (since I7 step 7) is twelve modules moved whole: 12 `pub mod` and about 150 public items, where the plan's table names about 25 (`Session`, `Spec`, `Keep`, `Passed`, `Waits`, `Line`, `Kind`, `PASS_PROMPT` and the like). Its tests name the modules, so they stay public. Aim 5 modules or fewer; narrowed at I7 step 17, when its tests are written against the crate's root.
- workshop-sync (since I7 step 9) is seventeen modules moved whole, with github.rs and fields.rs whole until I4 splits them into the adapter: 17 `pub mod` and every public item they had, where the plan's table names `Board`, `spawn`, `ports::*`, `Releases` and `release_tracker`. Its tests and the workshop's routes name the modules, so they stay public; written as the R5 departure the plan's table gives it, wide until I4. Two seams came with the move: `ports` gathers the stand-in traits (`Forge` until I4 slice 19, `Issues` until slice 17, `Orders`, `Floor` with `Answering`, `Reads`) and `GitHubSignIn`, the one place I4 swaps; and `watch::Hub`, the 8 calls a pass needs of the App beyond the board (the store's notes and order, the alerts, the usage colours, the milestones' setups), which the App implements by its own methods; the 20 calls on the kept state alone are `Board`'s, which the passes reach through `Hub::board`. The 8 are a written departure past 2.0 to 2.1 (D2, #2033), until the passes' writes are Board's events.
- workshop-auth is auth.rs, ends.rs and presence.rs: 1 `pub mod` (presence) and the other items at the root. The cookie builders, the URL form helpers and the time limits went in 2.4 with `Auth`.
- `settings::secrets` holds hex, `random` and `random_id` beside the secret readers, and callers that hold no secret use them: millwright pseudonym.rs (`random_id` for a pseudonym). They came with web-kit's util.rs at I7 step 4, as the plan's table puts them; a home of their own for the helpers that are not about secrets is still open.
- settings is shallow, a written departure for 2.0 to 2.1 by the owner's decision of 2026-11-29 (D2), #1951: 132 public items in lib.rs (`settings-root-items`, since #2021; 133 before it; 146 before 2.0 removed the concierge, the engineer and the patrol, 148 before #1675 took `GITHUB_APP_ID` and `app_id_in`, unchanged when step 16 closed the fields; 151 before #1668 took epic #415's `deploy_gate`, `App` and `DEPLOY_TOKEN`, 150 before `Settings::patrolled`, 152 before the workshop's view, 153 before the names view, 220 before #1605, 215 before I7 step 16, 212 after its first pull request, 166 after the private items, 162 after Obeya's view) and 222 in the crate (`settings-items`, since #2021; 223 before it, 246 before 2.0's removals, 249 before #1675 added `Rewrite::unmoved_app_id`, the settings check's refusal of an app ID that would still move; 250 before step 16 closed the fields and `view::engineer::Section` went `pub(crate)`, 255 before #1668, 254 before `Settings::patrolled`, 253 before the workshop's view, 270 before step 16, 280 after its first pull request, 234 before Obeya's view, 250 before the names view, which deleted the test-only `release_parse`), and `Settings` has 17 public fields (19 when step 16 closed them, 22 before step 16 made `engineer`, `fleet` and `obeya` `pub(crate)`, 23 before #1668 took `apps`). Step 16 gives each consumer a view, one pull request per consumer; the engineer, industry-fleet, `[obeya]`'s two consumers (Obeya's container and the workshop), provision, service-containers' names and the workshop are on theirs, industry-host is done with no view, and the items no other crate names are private. Since #1663 the sites Caddy serves are `settings::view::names`; the wizard, workshop and gateway names stay at the root, since the loader refuses a project that takes one, and `workshop_files` stays as the layout beside `FACTORY_FILES`. None of the ten root items industry-host alone names is free to move: `skill_repos_text` stays beside `installed_skill_repos`, since it is half of the installed skills' record, whose reader other crates call; if the record leaves lib.rs, its whole format moves together into one module that is not a view. The workshop's view, `settings::view::workshop`, holds the endpoint list its landing page shows (`Endpoint`, `endpoints`); `app_id_in`, `NO_GITHUB` and `command_timeout` stay at the root, since every command finds the app's ID there and the loader checks a factory's command timeout. Step 16 is closed: the rest of the map needed no view, and its last pull request closed the fields. patrol read `[patrol] toolchain` through its own `patrol::toolchain`, beside `patrolled`, until the patrol went in 2.0. The views are public modules, so `tests-reach` counts each, which the target's `view::<consumer>` per consumer sets against D4's aim of 5 per crate; step 17 weighs the two.
- Dead or test-only code: none known. (provision's `backend::Incus::line` went before 2.4; settings' `edit::Retag` and `retag`, test-only since #1932, went with #3232; fleet's pull_request and releases went in #1741, and its push and report in #1932: no command called them, and the rest of the crate followed in 2.4; wizard's unused github-app dependency went at I7, industry/src/mcp.rs at I7 step 10, concierge's filing remnants at I12 (#1619), settings' release_parse.rs at #1663, and its deploy_gate.rs with the rest of epic #415's deploy code at #1668.)
- Each bullet above but `tests-reach` and settings (D6's steps 1 and 2, #1985 and #1951) is a written departure past 2.0 to 2.1 (D2, #2033): the god modules split by the knowledge each holds, mcp's parts apart, the pass-throughs and dead code gone, the wide data behind constructors, the helpers in a home of their own.
- The plan for R5, the owner's decision of 2026-11-29 (D6): R5 is accepted as "mostly" on this written plan, and the depth moves left go to the 2.1 milestone, in this order:
  1. `tests-reach` 200 toward D4's aim of 5 per crate. Ten crates are above 5 at the root (the `tests-reach-crates` report): millwright 19, workshop-sync 17, workshop 17, industry-host 14, queue 13, provision 11, workshop-sessions 10, industry-loop 10, wire 9, testing 6. Each crate is narrowed in a pull request of its own, its tests written against the crate's root, as I7 step 17 did for the wizard and fleet. Done in 2.1: since #1985's github-client step no crate is above 5, and `tests-reach` is 100.
  2. settings' 132 root items and 222 in the crate, by section (#1951).
  3. The god modules, each split by the knowledge it holds, one module a pull request (#2033): settings/src/lib.rs (5,964 lines, with step 2), workshop/src/web.rs (5,442), provision/src/create.rs (3,274; with the install's plan and apply, #1927), industry/src/main.rs (2,465) and workshop/src/web/obeya.rs (2,151).

### R6 Failures in the adapter

- Failures classified by error text: none (`github-error-text` 0, for good). The last, industry-host/src/github_setup.rs reading "(404)" from the App setup's reason, went at D2 slice C3: `app::installation` answers `Installation::Missing`.
- github.com's statuses branched on outside the adapter (`github-statuses` 5, added by #1552): workshop/src/web.rs:2968,4457 and web/obeya.rs:1833,2087,2092 branch on the status of the workshop's own `ticket_acts::Reply` (`wizard_api::Reply` until the wizard went in 2.1, #2745), not github.com's. A written departure past 2.0 to 2.1 (D2, #1975): named outcomes for those replies.
- Time limits and caches in the web layer: workshop web.rs, web/obeya.rs, web/debug_output.rs and fragment.rs; industry-loop reviews.rs and tick.rs. A written departure past 2.0 to 2.1 (D2, #2034): the adapter's policy, the caller giving a bound.
- Retries outside adapters: industry-host/src/settings_phase.rs, creds.rs and check.rs (shell loops and polls). The App setup's poll went to provision's releases.rs in 2.4. A written departure past 2.0 to 2.1 (D2, #2034): each retry the adapter's policy.
- No time limit: none known. xtask's runs, the last, have a bound each since 2.4 (#2034). The rc.1 batch bounded workshop-sessions relay.rs's gateway request (`relay::HEAD`, 120 s, the head only). provision/src/create.rs's `run` (launch, clone, apt, setup) has a bound on every ask and run. The bounds are `ASK_BOUND` (create.rs:549) and provision/src/bounds.rs.
- Incus calls riding the runner's flat bound: none since IND-G1 B1 (`incus-unbounded` 0, for good; 10 at IND-G7a, all in provision/src/incus/mod.rs: `how()` 2, launch 1, resize 1, set_nic 2, push 1, install_program 2 and the bridge probe's launch 1). Each of those writes has a bound of its own in provision/src/machines/call_bounds.rs, the port's, where the fake world names it too, and `Bound::Unbounded`, `How::RunEnv` and `How::RunLastError` went, so a run or a call with no bound cannot be written.
- The factory port gives callers a raw `Output` (an exit status, bytes, a line of stderr) and each caller reads the exit itself (`ok`, `not_yet`, `answered`): factory-api/src/factory.rs:29. `Output` is public and frozen (api/surface-2.0.txt), so it stays: a floor by the owner's decision of 2026-11-29 (D10, see Floors). Named outcomes come beside it, as the handle's typed readers (the `tehas-reads-untyped` count), not in its place.
- ~~Errors swallowed: industry/src/om.rs:318 (`let _ = save_state`); settings front at lib.rs:5982 (an unreadable factory.toml is `public = false`).~~ Fixed at #1809 and #1808 ("Found on the way").
- ~~No one owns the GitHub points budget (the plan's I4).~~ github-client owns it since I4: the ledger (src/ports/ledger.rs) and the pools (src/ports/pools.rs).
- `session::Keep` (since I7's workshop prep) returns `Result<_, String>` from each of its ten calls, the store's error text, and the session writes each failure to its log and goes on. It stays so until the named outcomes come with the ports, as for the other ports below.
- About a third of the local ports return `Result<_, String>` (by a grader's scan at rc.1, 13 of 37 `pub trait` blocks, among them industry om `Tracker`; industry-host `Prompt` names its outcome, `NoAnswer`, and millwright `SweepReads`, `ParkReads` and `Records` theirs, `NotRead`, since 2.4); the named outcomes are github-client Failure and WriteFailure, mcp's `McpError`, which gains `Unreadable` for an answer that does not read at I8's first part, factory-api StartAsk and RefreshAsk, milestones Merge, analytics Answer, disk Outcome, lifecycle Stop. With `session::Keep` above, a written departure past 2.0 to 2.1 (D2, #2034): named outcomes the callers branch on.
- A factory's answer read as words outside factory-api's readers (`tehas-reads-untyped` 30): most of the 30 are over-reads of bytes that are not a factory answer, named in the check's `why`; create.rs's `tehas {tag} refuses` line is a factory read. provision/src/archive.rs's own `Export` shape of `tehas export`'s answer went in the rc.1 batch: factory-api's `Export` reads it. A written departure past 2.0 to 2.1 (D2, #2035): the factory reads move onto factory-api's readers, and the pattern is narrowed to factory answers, so the count is 0 or a floor by line.

### R7 Tests at the interface

- Tests name github.com's paths in 8 files, a written departure past 2.0 to 2.1 with the other counted test checks (D2, #1979) (`tests-github-paths` 27 since #1932, 28 when the concierge went in 2.0; 185 in 36 files when #1552 counted the fakes, by crate below). The fakes in `crates/testing` count in the `github-*` and R4 checks since #1552: a fake shaped by the supplier's wire is an R7 break, as tehas-obeya counts its fixture: industry 77, millwright 54, workshop 37, wizard 5, testing 5, fleet 4 (engineer 1 until it went in 2.0).
- The adapter's fake answers by path and query text, and its pages are hand-written JSON (github-client/src/fake.rs, testing/src/fake_github.rs before I4 slice 23), as are the workshop fixtures issues-pages.json, closed-issues-pages.json and ticket-pages.json. A written departure past 2.0 to 2.1 (D2, #2036).
- Tests pin Incus's command line (`tests-incus-argv` 3 since the IND-G1 follow-up "one presence question" took the 1.x concierge check's `incus list` 6, 9 at IND-G1 slice 13 before that: the binary tests' stub `incus` 3, gate.rs, journal_command.rs and lifecycle_command.rs 1 each, under "Machines and the host"; 302 when the concierge went, five fewer since #1592 took out the old workshop containers' tests and one fewer since #1776 took the patrol's; the tests of the moved callers drive the machine port's fake since IND-G1 slices 4 to 12), tehas's (`tests-tehas-argv` 32 when IND-G3 slice S4 met, 61 when IND-G1 slice 5b met IND-B16, 63 when the concierge went, 66 added at that count; 68 before I6 (#1550) took gate.rs's two order-argument asserts), the chat wire (`tests-chat-wire` 25 since the model port, 32 since the concierge went, 48 before that, 56 before the engineer went in 2.0, 64 before the terminal chat went) and GraphQL text (`tests-graphql-text` 0 since rc.1 slice T9, when millwright/tests/it/industry.rs's fake GitHub stopped routing by query text and gave one answer to every question; 25 when #1552 added it: I4's slices 14 to 18 took the documents into the adapter, 20 to 11 to 1 to 0), all added by #1552 at their counts.
- Hand-copied tehas samples (`hand-copied-tehas-fixtures` 24, D2, #1979), and about 60 vendored samples no test reads (D2, #2036).
- Fakes in supplier terms: Backend fakes dispatch on tehas argv (industry-loop/tests/it/loop.rs:117-136, industry's before I7 step 14, rewritten in 8 files), about 20 Runner fakes match argv (the machine's lines are the adapter's over them, `over_runner`, or the machine port's fake world since IND-G1), container tests drive the machine port's fake since IND-G1 slice 9, the wizard tests drive the workshop's `/wizard/*` paths (62 literals at rc.1, 55 before the batch's E1 tests). A written departure past 2.0 to 2.1 (D2, #2036): fakes that take typed asks.
- The code host has recorded contract tests: `github-client` `src/ports/tests/recorded.rs` plays five live read-only recordings of a public repository (`src/ports/tests/samples/recorded/`) through the real `Site`, and its `#[ignore]`d recorder regenerates them. Its GraphQL and token reads wait for a recording an operator runs with the factory's credential. None yet for the other adapters (workshop-sync's and industry-host's pages are hand-written) or the om tracker (industry's om tests run on tehas's fake site), and none for `mcp::Client` against a factory's MCP server (its tests run on testing::fake_mcp), pi's RPC (workshop-sessions' fake-pi), the model servers behind model-client and the gateway, or vipune (wizard/src/memory.rs). Each is a written departure past 2.0 to 2.1 (D2, #2036): a recorded sample its contract test plays. adopt's `store check` went with the rc.1 batch (#2026): it asks `tehas state check --json`, whose sample and schema tehas vendors (vendor/tehas/api/state-check.*). The Incus answers have theirs since IND-G1 slice 2: `crates/provision/tests/it/incus/record.rs` is an `#[ignore]`d live recorder that writes `tests/samples/incus/live/recorded.json`, the law suite runs on the adapter over `Replay` on the `laws/` samples (`tests/it/incus/laws.rs` and `tests/it/machine_laws.rs`), and `incus/contract.rs` reads the recording's answers back.
- ~~Test layout: gate-client/tests/gate.rs, decision/tests/decision.rs and ticket-text/tests/neutral.rs are outside `tests/it/main.rs` (github-app's went into github-client's at I7).~~ Gone in the rc.1 batch (#2026): each is a module of its crate's `tests/it` binary (gate-client tests/it/gate.rs, decision tests/it/decision.rs, ticket-text tests/it/neutral.rs).
- A workspace lint lives in a crate's test: queue/tests/it/labels.rs:79-131 scans every crate; testing/tests/it/one_of_each.rs and workspace_members.rs likewise. These move into `.tehas/architecture.toml` (`label-words`) or xtask, a written departure past 2.0 to 2.1 (D2, #2036).
- ~~The release workflow runs the gate with no browser or tsc, so it skips the page and type checks (D2, #2036).~~ Gone at tehas-app/tehas-interface#23: the pages' tests and their type check are the Interface's, whose release runs its gate strict, and industry has no test that asks for either.

### R8 Inward dependencies

See "R8 breaks in the graph" under "Crate graph" (`core-inward` 1 until
I7 step 11, control's factory-api; queue's settings went in I3). Since I7's
first pull request two more edge checks hold the graph: `adapters-inward` 1
(gateway names settings; mcp did until #1952) and `shared-inward` 1 (web-kit named
settings), 0 since step 3 (net). The target graph, with its layers, is under
"Crate graph", "The target (I7)".

- The core's use of tehas's types (`core-inward` 0 since I7 step 11, by a
  move): control reads factory-api's `Status`, `Limit`, `LimitSet` and
  `RefreshAsk` (industry-loop/src/control/mod.rs:11,
  control/refresh.rs:24). Step 11 made control a module of industry-loop, a
  shell crate, so no core crate's Cargo.toml names factory-api and the
  check counts 0. The use did not change: it is written here, not fixed. A
  status type of control's own would copy most of `Status`. A written
  departure past 2.0 to 2.1 (D2, #2037): control reads a status and limit of
  its own, or factory-api is ruled a shared types crate the core may name.
  The module's
  other uses are held at 0 by `loop-control-inward` (no settings, adapter,
  wire, net, site or sibling module, by path, `use` or `extern crate`;
  `loop-control-packages` 0 refuses a renamed dependency that would hide one)
  and by the core globs of
  `core-effects`, `core-untyped` and `core-supplier-words`.
- The other R8 breaks in the graph: industry depends on millwright, a
  feature crate; module cycles inside crates; and the core's modules in the
  shell crates use adapter modules. Each is written under "R8 breaks in the
  graph", and each is a written departure past 2.0 to 2.1 (D2, #2037).

### R9 and R10

Not graded at I0. R9: the 2.x list is held by `api/surface-2.0.txt`,
written by `cargo xtask surface` from the code; the 1.x list went at I9
(#1740), which made the surface 2.0's. Two couplings to watch: the surface generator reads 26
source files of 12 crates by path (27 of 9 at I0; I7's new crates took
some: provision, service-containers and workshop-sync) and names about 29 functions and consts
(xtask/src/surface/mod.rs:105-1035), so any carve of those files moves the
generator in the same pull request; and `wire::status::View` embeds other
crates' types in the public `status --json`. `exit-outside-industry` (0)
keeps ExitCode out of library code outside crates/industry, so the
generator's walk of industry's exit statuses stays whole as I7 carves it.

### Found on the way

Not refactoring. Each changes behaviour, so each is the owner's before a
step takes it:

- ~~provision/src/lifecycle.rs:540: `tag_key` gives every pre-release one rank, so `newer` (lifecycle.rs:531) cannot order v1.1.0-rc.9 against v1.1.0-rc.10; industry-host/src/upgrade.rs orders them.~~ Fixed at #1807 (IND-B83 a, beta.1): the lifecycle reads the family's one order, `queue::milestone::Tag`.
- ~~industry/src/om.rs:318: a failed state write is dropped.~~ Fixed at #1809 (IND-B83 c, beta.1): the last save site that dropped its answer now says it and stops, as the other four.
- ~~settings/src/lib.rs:5982: an unreadable factory.toml reads as not public.~~ Fixed at #1808 (IND-B83 b, beta.1): `public` rides the loaded `Factory`; the front's second, guessing reader is gone and load's refusal stops the command.
- ~~mcp/src/main.rs:989: the tickets index is opened read-write and created if missing, beside a doc comment that says read.~~ Fixed at #1810 (IND-B83 d, beta.1): opened read-only, never created; a wrong path is refused by name.
- ~~mcp/src/main.rs:872,888: the inbox query selects a 14th column, a comment count, that no reader takes.~~ Fixed at #1813 (IND-B83 e, beta.1): the unread count and its argument are gone; the reader decides the label, as it always did.
- ~~`MW_PASS_MINUTES` (internal) overrides `[workshop] pass_minutes` (public), settings/src/lib.rs:130,1038-1067.~~ Settled at this pull request (tehas-5b 2026-11-26): no contradiction, the keys are internal, the file's name public, the internal key wins, and the contract says so.
- The gateway's records path has two sources: industry-loop/src/usage.rs:929 and deploy/system/industry-gateway.service.
- ~~A real person's login is the fake's filer of a made issue (github-client/src/fake.rs:1176) and a test's sample text (workshop-sync/src/flow.rs:467-470)~~ Fixed at #1812 (IND-B83 g, beta.1): the fake's own `LOGIN` and a test `PERSON` const name the made-up people; the wider sweep of the remaining test data goes as IND-B83 i.

## Risks and technical debt

arc42 section 11. It stands before "Grades", which this page keeps last so
a grader can cut it. The architecture test's counts above zero are under
"Floors" and "Departures" above.

### Fallbacks and the candidates for them (std6 R19)

A first draft for coding standard std6 R19 (tehas-standard
`std6/coding.md` §11, `std6/repository.md` §2.1), written at ce24ee6 and
checked row by row against v2.6 (8292dcdba) by reading the code, with no
run. Each row is a candidate: a place that answers a
condition the code's own invariants rule out with a default, a silent
drop or an older path kept beside the new one. A person decides for each
whether it goes, becomes a stop that is reported once, or stays with its
defect and issue. Left out: the expected failures R4 and R6 cover (input
that does not parse, a supplier or factory that does not answer) and the
compatibility cases the contract and the specs name (the 1.x and 2.1
upgrade paths, the factory's older answer shapes, the factory's legacy
dashboard until tehas 3.0, #2104). Paths are under `crates/`.

| Where | What it hides | Issue |
| --- | --- | --- |
| workshop/src/main.rs:832, :839 | `workshop.url` and `client_id` default to `""`, after the start has already refused settings without them (main.rs:591-600, :827) | #3676 |
| workshop/src/main.rs:1328 | the usage factory defaults to `""` where the comment above it says `Loaded` refused settings without one | #3657 |
| millwright/src/tickets.rs:634, :699, :704; millwright/src/records/store.rs:37 | an older read path: rows of `author_kind = 'legacy'` matched by name. Nothing writes that kind (`kind_word`, tickets.rs:234-241; the column's default is `'unknown'`, :69), and since schema 3 an older index is emptied, not brought over (tickets.rs:26). docs/contract.md still describes schema 2's carry of `legacy` rows "for one release" | #3658 |
| workshop-sync/src/store.rs:358, with the `Deserialize` at :336-352 | a stored press row that does not parse reads as `Pending`: a corrupt row of the store's own, or one in an older shape, shows as a press still waiting | #3659 |
| workshop-sync/src/store.rs:1245 | a stored `Cut` the store wrote that does not parse is dropped, and an older cut or none is taken | #3660 |
| workshop/src/web.rs:3463 | `port_step(...).unwrap_or_default()`: a label to remove that is no known mark, a fault of our own queue rules, becomes no step, and the labels stay on without a word | #3661 |
| workshop-sync/src/holders.rs:118 | an issue number defaults to 0 when the key is not a number, and "#0" is written | #3662 |
| workshop/src/web/obeya.rs:2583-2585 | an error reading the queue from our own store drops the stream's event with no log | #1234 |
| millwright/src/site.rs:32-35, millwright/src/sweep.rs:362-371 | `MW_GITHUB_API`, a retired test setting, still passed to each factory's environment "until the sweep leaves it out" | #3681 |
| port-site/src/entry.rs:499-529 (`web_host`, `label`, `settle_seconds`) | the shipped entry is compiled in (`include_str!`, entry.rs:112-114); if it does not parse, an empty web host, a made-up label and a default settle time are used instead of stopping | #3663 |
| industry-host/src/check.rs:90-92 | the same compiled-in entry not reading gives the firewall check no hosts to name; the other callers pass the error on (provision/src/releases.rs:1717, provision/src/create.rs:873) | #3663 |
| industry/src/main.rs:2391; workshop/src/inside/door.rs:327; workshop/src/web/obeya.rs:139; workshop/src/web.rs:4153, :4179 | serializing our own types with the error dropped: an empty line, an empty body or a dropped event. industry/src/main.rs:2606 uses `expect` for the same case | #3664 |
| industry/src/host/attended.rs:48 | a panic in the watcher thread reads as "the command goes on" | #3665 |
| bounded/src/lib.rs:809, :835, :842-844, :866-874 | a poisoned buffer or a reader thread that panicked gives empty output and no last line; the same file reports the panic at :677 | #3666 |
| gateway/src/adapter/mint.rs:520, :535, :555, :948, :1337, :1346 | a poisoned lock reads as "nothing kept", "forget nothing" or "refused"; the same file unwraps at :971, :1073, :1083. Kept: a poisoned keep gives no token out, and each request mints anew | none; stays |
| gateway/src/proxy.rs:484, gateway/src/proxy/relay.rs:418 | `let _ = self.records.send(...)`: if the records writer task has ended (it can stop at gateway/src/records.rs:310), usage records are dropped while the proxy goes on, with no gap recorded | #3677 |
| settings/src/bridge.rs:103-105 (`fixed_addresses`) | `unwrap_or(top)` and the like for a case the fixed `/24` rules out; the invented address could be the bridge's own | #3667 |
| industry/src/main.rs:1099-1101 | the loop's own `loop.json` not reading gives no held gaps, and the command goes on | #3678 |
| workshop/src/web.rs:1304-2090 (16 places); workshop/src/web/view_lists.rs:185, :191; port-site/src/sites.rs:358, :698; millwright/src/site.rs:46 | `let _ = ... .set(...)` on a `OnceLock`: a second set, a wiring fault, is dropped and the first value holds, with no sign. port-site's doc says so on purpose (#2926, closed) | #3679 |
| workshop/src/web.rs:186, workshop-sync/src/store.rs:562, :569, industry-loop/src/status.rs:131, :140, industry-loop/src/reviews.rs:405, :414, workshop-sync/src/watch.rs:118, :129, and about 30 more | a poisoned lock is taken over (`into_inner`), hiding an earlier panic. The store's sites say why (SQLite rolls back) and web.rs:184-185 says each value is whole between statements: a deliberate rule, to review as one | #1328 (two rules for a lock left held by a panic) |
| workshop-sync/src/activity.rs:105; millwright/src/mem/strays.rs:62 | values read from our own SQLite default to 0 (a negative issue number, a count that does not parse) | #3668 |
| provision/src/lifecycle.rs:94-98 (`upgrade_drained`) | an upgrade mark that does not read counts as not the upgrade's, so the drain is kept as a person's; `undrain_asked` (:716-736) stops on the same read error instead, two rules for one read | #3670 |
| workshop-sync/src/watch.rs:133-136 (`features`) | a failed read of whether industry manages a factory returns the last answer however old it is: the workshop's side of the second decider in R17's table | #3671 |
| service-containers/src/annex_key.rs:105 | `let _ = write(l, ANEW)`: a failure to write its own record is dropped; the comment at :103-104 says a later step fails instead | #3680 |
| provision/src/layout/units.rs:228-232 | an older path kept for the release before this one, "Dropped in the next release", a comment there since before 2.0; whether the supported upgrade from the previous release covers it is for review | #3669 |

## Grades

The grade at each point the plan names: the end of I0, the end of I4, and
before the final pull request. The grader sees only the code at the commit
and `docs/architecture-rubric.md`. This section stays last, so it can be
cut for a grader.

| Date | Commit | Grader | R1 | R2 | R3 | R4 | R5 | R6 | R7 | R8 | R9 | R10 | Pass line | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2026-11-21 | 1c56d28b | the session that wrote the plan; not a fresh reviewer | partial | partial | mostly | partial | partial | partial | partial | partial | mostly | not graded | below adopting | Baseline from the plan, before the fork. |
| 2026-11-21 | 9f93ef75 (end of I0) | three fresh graders, each on an export with no history or plan | mostly | mostly | mostly | partial | partial | partial | mostly | mostly | met | mostly | below adopting | Two of three agreed on every band, so none was lowered. R1 m/m/p, R2 m/m/p, R4 m/p/p, R7 m/m/p, R9 m/met/met, R10 m/met/m; R3, R5, R6 and R8 agreed. Pass line 3 of 3 below adopting: no CI job runs the architecture test or its own tests (`scripts/architecture_test.py`), a gate change asked of the owner, since made in #1544. Fixed after the grade: the toml header, the `untyped-defaults` check (137 now) and the `public-items` report, and the map gaps the graders named (god modules, gateway and mcp on settings, git and curl sites). The script needs git, so the next exports are git repositories. |
| 2026-11-22 | 9f93ef75 (end of I0) | regraded under the owner's reading of the bands (2026-11-22) | partial | partial | mostly | partial | partial | partial | partial | mostly | met | mostly | below adopting | The owner settled the split with tehas-docs-fa's independent grade, whose three graders gave R1, R2 and R7 partial, and R10 met by two of three. `mostly` needs the rule to hold in most modules and every break listed (rubric, from tehas-docs 7a281f3); widespread breaks are `partial` even when listed. The row above stays as it was graded. |
| 2026-11-25 | 5091727b (end of I4, tree d5f93e62) | three fresh opus graders, each on an export with no history or plan; confirmed by the owner, 2026-11-25 | partial | partial | met | partial | partial | partial | partial | mostly | mostly | mostly | adopting | Two of three agreed on every band, so none was lowered. R9 m/met/m, R10 m/m/p; the other eight agreed, R1, R2 and R4 to R7 partial, R3 met, R8 mostly. Pass line adopting, 3 of 3. R10 sampled (171 diffs; each grader read its third and ten or more in full, C also the twenty largest). Grader B ran the workspace's tests: 6410 passed, 0 failed, 1 ignored. All three named provision-loop (held by D3 since), the untyped floors' pages' JSON (96) as our own seam, stale counts in this file (brought to the tip since), and maxes whose why promised a later step (each says what holds now since). |
