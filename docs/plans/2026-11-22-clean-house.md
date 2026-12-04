# Clean house: the inventory and the order of pull requests

Date: 2026-11-22. Status: planned. This is the annex of step I12 in
`docs/plans/2026-11-21-coding-standard-v2.md`. It lists what industry
2.0 removes, what it keeps and why, and the order of the pull requests.
An inventory workflow wrote it from the branch at 7c1eadec, and a
skeptic's review cut it down.

## The owner's rule

The owner set this on 2026-11-22, through work-a7, the trio's program
manager.

1. No backwards compatibility. No compat adapters, aliases, deprecated
   flags or toggles that keep the old behaviour of a previous API.
2. No support for tehas before 2.0. Industry 2.0 manages tehas 2.0
   factories only. The trio upgrades together, and mixed versions are not
   supported. The ports adopted at I4 are not affected.
3. The experiments of 0.37 to 1.x that never became core go.
4. Migrations cover only 1.0.x to 2.0. The stores' own steps from 0.x
   stay (the owner, 2026-11-23), since a store 1.0.x never opened can
   still be on a host.

One requirement holds over all four: an existing configuration either
loads as it is, or `industry upgrade` rewrites it to the 2.0 form and
says what changed. A 1.0.x configuration never fails to load. 2.0 then
reads only the new form.

`industry om intake` and `[om] outbox` stay untouched. tehas-om is
outside the trio. Nothing here changes them without work-a7's answer.

## The config check

`cargo xtask config-check --settings <path>` proves the requirement on
real configurations. It was agreed with tehas's session.

- It copies each instance's `industry.toml`, `factory.toml`, fleet files
  and unit layouts out of the settings checkout.
- It runs `industry upgrade`'s config rewrite on the copy, never on the
  checkout.
- It loads the result with the 2.0 loader.
- It prints one line per instance: `pass <instance>`, `fail <instance>:
  <reason>`, or `changed <instance>: <what>`. Before an instance's
  `pass <instance>` line, it prints `pass <instance>/<factory>` for each
  factory it loaded, in name order, so the lines show the coverage, and
  with `--render` a `rendered <instance>/<factory>: <path>` line for each
  factory written. A failure keeps its one `fail <instance>: <reason>`
  line.
- It exits 1 on any failure, and 78 when `--settings` is missing or names
  no directory. It never skips.
- With `--render <out>` (asked for by the trio's program manager for the
  final end-to-end check), it also writes each loaded factory's pushed
  form into `<out>/<factory>/`: the files `settings::view::push::files` picks,
  with `instance.env` as provision pushes it, from the same function
  (`settings::view::push::instance_env`, which `factory create` and `factory
  upgrade` call). tehas's own config check then runs on each directory.
  Nothing is written for an instance that fails: its factories are
  written into a staging directory inside `<out>` and moved into place
  once all are written. It reads no secret: the app ID is
  `settings::view::push::acting_app_id`'s, from `[github]` or the
  factory's own app, as every reader's is since #1675, and the login of industry's app, which provision
  asks GitHub for, is the stand-in `industry-app-stand-in[bot]`. A factory on the gateway gets industry's
  `models.json`, from `settings::view::push::models` as `factory create`
  pushes it, each key named by its variable. `<out>` must be
  outside the checkout and empty or missing, else it exits 78, as it does
  when `--render` has no value.

The final review runs it against the private settings checkout. The gate
tests the same rewrite on committed, cleaned fixtures, with no host or
client names in them.

## What each name needs

- **1.0 refuses it already.** No 1.0.x configuration can hold the name,
  so its refusal goes with no rewrite.
- **1.0 accepts it, with a note or a warning.** A 1.0.x configuration may
  still hold it. Deleting it outright would break the requirement, so
  `industry upgrade` takes it out and reports that. This covers `[disk]
  pause_*`, `[workshop] host_label`, `[workshop] retract_links`,
  `[workshop] terminal_chat`, `[concierge.limits] filed_per_day`,
  `[[app]]`, `GH_CYCLE_TOKEN` and `INDUSTRY_GITHUB_APP_ID`, which the
  upgrade moves into `[github] app_id` before it unsets it.

The kinds below follow the inventory's own labels, with duplicate
findings merged into one row. "Public" means named in
`api/surface-1.0.txt` or `docs/contract.md`. Paths and lines are as at
7c1eadec.

## Compat levers

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| Foreman-era and chat-era refusals: `[foreman]` and `[chat]` tables, `INDUSTRY_FOREMAN_*` and `INDUSTRY_CHAT_*` secrets, `CHAT_ERA_UPGRADE` (points at v0.13.1), `foreman_secret`, `chat_era_secret`, `foreman_table`, `old_workshop_tables` | settings/src/lib.rs:172, 1361-1402, 1801, 3831-3890, 4812-4820, 6107-6112; industry host/settings_phase.rs:288-341; industry workshop.rs:1224-1227 | no | settings::refused_names, load_each, factory load, other_key_of; settings_phase::secrets; workshop_secrets | Delete all of them and their calls, and drop the prefixes from other_key_of. Check first that industry.toml's top struct denies unknown tables. 1.0 refuses these names, so no rewrite is needed. Add them to retired.names. Done (#1592): industry.toml's and factory.toml's structs deny unknown fields, so `[foreman]` and `[chat]` now fail as unknown tables. 1.0's load refuses both tables, so no 1.0.x tree holds one. A 1.0.x host may still hold an `INDUSTRY_FOREMAN_*` or `INDUSTRY_CHAT_*` secret (1.0 refused the chat-era ones only with a workshop), and without the prefixes in `other_key_of` `[mcp] key_env` could name one, so `industry upgrade` unsets every such secret in the shared and factory layers (`settings::unused_secrets`), after the gates, as it does `GH_CYCLE_TOKEN`. |
| Per-role app settings parsed only to refuse them: `[workshop]` and `[concierge]` app_id/installation/login, `[millwright] login`, `[front] client_id`, plus `retired_setting` and the `obsolete` vec | settings/src/lib.rs:176-185, 1739-1745, 2762-2765, 2862-2911, 4048-4076, 4390; xtask surface/mod.rs:60-69 | no | settings load; xtask NOT_PUBLIC | Delete the fields so that deny_unknown_fields refuses them. Delete their NOT_PUBLIC entries. 1.0 refuses these keys. Add them to retired.names. Done (#1598): each is now an unknown field, still 78. 1.0's load refused every one (settings lib.rs:4356 at v1.0.0), so no 1.0.x tree holds one and the rewrite needs no case. |
| `RETIRED_SECRETS` (INDUSTRY_GITHUB_APP_INSTALLATION, INDUSTRY_WORKSHOP_APP_KEY/CLIENT_ID/CLIENT_SECRET, INDUSTRY_CONCIERGE_APP_KEY, INDUSTRY_OAUTH_CLIENT_SECRET) and `INDUSTRY_MILLWRIGHT_TOKEN` | settings/src/lib.rs:1640-1665, 1709-1737, 1794-1801, 6088, 6117; xtask surface/mod.rs:72 | no | refused_names, foreman_secret, other_key_of FIXED, NOT_PUBLIC | Delete both, and fix the stale doc at lib.rs:1640. Keep the GH_TOKEN refusal, which is policy and not compat. Add them to retired.names. Done (#1598): 1.0 refused them in the shared layer at upgrade and in a factory's tokens at create, but `industry secrets set` took one and 1.0's upgrade read no factory's layer, so a 1.0.x host may still hold one. `settings::unused_secrets` lists all seven, and `industry upgrade` unsets them from every layer after the gates. `settings::is_unused_secret` refuses `[mcp] key_env` or a pool's `token_env` naming any name the upgrade unsets, so no live key is configured under one. Only the code names go in retired.names: the unset and the wizard's scrub still name the secrets. |
| `OBSOLETE_INSTANCE` (TEHAS_GITHUB_APP_INSTALLATION, TEHAS_BOT_LOGIN, TEHAS_MILLWRIGHT_LOGIN), refused at load and stripped in with_app_id | settings/src/lib.rs:4743-4748, 5155-5161; provision create.rs:1059-1075 | no | factory load, with_app_id | Delete the constant and the filter term. Keep the TEHAS_GITHUB_APP_ID and MILLWRIGHT_APP filters. tehas 2.0's settings-rules check still refuses these names. Add them to retired.names. Done (#1598): 1.0's load refused the three in every factory's instance.env (settings lib.rs:4709 at v1.0.0), so no 1.0.x tree holds one. |
| `TEHAS_FIXER_*` rename refusal | settings/src/lib.rs:5352-5358 | no | decides_in_env | Delete the loop. Add `TEHAS_FIXER_` to retired.names. Done (#1598): 1.0 refused these only in a factory millwright decides for, so another factory's instance.env may still hold one. The rewrite of a factory's instance.env (`settings::rewrite_instance_env`, from #1597) drops any `TEHAS_FIXER_<rest>` line too, with a cleaned fixture. |
| `[workshop] host_label` accepted as "-host" with a note | settings/src/lib.rs:2769-2774, 4024-4049; xtask surface/mod.rs:73 | no | load_each (note only) | 1.0 accepts this key. `industry upgrade` removes it from industry.toml and reports that. Then delete the field and the block. retired.names already has the patterns (#1401). Done (v2/i12-annex-12): the field, the note and the refusal went, so 2.0 refuses the key as unknown; #1581's rewrite takes a `"-host"` out first, and `settings check` judges the rewritten copy. |
| `GH_CYCLE_TOKEN` (CYCLE_TOKEN): warned of, and filtered out of a factory's tokens | settings/src/lib.rs:1705-1707, 1746-1774; provision create.rs:2126-2160, 2501-2505; lifecycle.rs:913 | no | settings::obsolete, create::factory_tokens | See "Kept, and why". The warning goes. `industry upgrade` unsets the secret and reports it. The filter (or a refusal by name) stays until that runs, so the token is never pushed (hard rule 5). Done (fix/ind-gh-cycle-token-warning): `settings::obsolete` and its four calls go, with the upgrade's filter that kept it from naming what the rewrite unsets. The create filter and the rewrite's unset stay. |
| Stray old-press emitter in the terminal | workshop terminal.rs:174 | no | terminal chat | Goes with the terminal chat experiment (see Toggles). Done (#1671): `terminal::pick` was read only by the terminal routes, so it went whole with terminal.rs, by the owner's decision of 2026-11-22. |

## Aliases

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| `History` and `HistoryLines` key `cycles`, with `runs` only as an alias | factory-api lib.rs:1210-1252; mcp.rs:406 | yes (the Rust fields) | provision disk.rs:889, history.rs:248, millwright factory read.rs and mod.rs, the end-to-end repository | Use `#[serde(rename = "runs")]` with no alias. Keeping the Rust name `cycles` changes nothing public. Renaming it to `runs` is a factory-api change: run `cargo xtask surface`, add the old name to retired.names, and note it for the end-to-end repository. Done (#1630): `rename = "runs"` with no alias, the Rust name `cycles` kept, so nothing public changes and the end-to-end repository (which reads no history) is not affected. tehas has printed `runs` since 1.0. |
| `Disk` key `generatedAt` as an alias of `time` | factory-api disk.rs:114-117 | no (pub(crate)) | backend.rs:58, millwright factory mod.rs:499 | Drop the alias and the "before it" sentence. Done (#1630): tehas has printed `time` since 1.0. |

## Pre-2.0 tehas paths

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| Refresh runs `tehasbot refresh --pr N`, the 1.x alias | provision backend.rs:79, 159-175; factory-api lib.rs:1089-1096, factory.rs:103-112; industry-loop control/refresh.rs:3, 164, 470-478; adapter README:451 | yes (refresh_pr_args docs, the arguments built) | industry-loop refresh asks, the end-to-end repository | Run `<home>/tehas/bin/tehas refresh --pr N`. Optionally add `--json` and read the refresh object. Fix the docs and log texts. Note the change for the end-to-end repository. `tehasbot clean` stays. Done (#1662): the backend runs `<home>/tehas/bin/tehas refresh --pr N --json`, with the same `HOME` and `PATH`. `refresh_pr_args` keeps its name and now builds the arguments after `tehas`, `--json` last. `RefreshAsk::from_exit` takes the standard output too: the exit status still decides, the object (`Refresh`, crate-private, read against the vendored samples) gives a decline's reason, and an object that says the other way from the exit is `Broken`. Without an object the reason is read from standard error, as before. A decline's reason, from either source, is one line of at most 200 characters. No public name changes, so the surface stays; the end-to-end tests use neither item. docs/contract.md records both changes under "The refresh ask is `tehas refresh --pr N --json`". The docs and the loop's log lines say `tehas refresh`. |
| `hoist_progress` lets the pre-1.0 top-level step fields win over `progress` | factory-api lib.rs:376-427, 1300-1352 | yes (Running step fields) | Running::deserialize, history line deserializer | Read `progress` only, through a nested struct or a hoist where `progress` wins. Check against status.busy.json and history.sample.json. Do not touch top-level fields such as `cap`. Done (#1630): a hoist where only `progress` gives the step fields (a per-type list), dropping those fields at the top and anything else in `progress`; `Running`'s public fields unchanged. The vendored status.busy.json, history.sample.json and export.sample.json give them only under `progress`. |
| `TEHAS_TICKET_CONCURRENCY` (RENAMED_MAX_CYCLES) | provision create.rs:1398-1426, 1996-2000; settings lib.rs:3652-3662 | no | create push check, concurrency_in_env | Drop the constant and the arm. Keep the TEHAS_MAX_CYCLES checks. Done (#1587): 1.0 refuses the name in a factory's instance.env at load, and it is no key of industry.toml, so no 1.0.x tree holds it and the rewrite needs no case. |
| `OPTIONAL` feature fallbacks for words every 2.0 factory lists: settings-rules (NO_SUCH_VERB), cycle-writes and history/clean (Via::Feature), disk (DiskUnread::Lacks, exit 69), history (Read::NoHistory), state-move, analytics, mcp-dashboard-keys | factory-api lib.rs:52-133, settings_rules.rs:4-26; provision create.rs:2803-2835, 2986, disk.rs:250-254, 775-785, 865-873, 1095-1168, backend.rs:23-47, history.rs:56-185, adopt.rs:302, archive.rs:410; industry main.rs:1765-1775, concierge.rs:89-90, 465-490 | yes (OPTIONAL, the constants, NO_SUCH_VERB) | create/upgrade settings check, disk guard, gate exit 69 (millwright adapter), adopt, archive, concierge create | At the trio, fold the words into NEEDED so that check_manageable refuses an older factory once. Then delete the has() branches. Keep the Api::Silent failure path, the constants the argument builders use, and Option on `previews`. Change the adapter's exit-69 handling in the same PR. |
| Millwright's label start: `StartBy::Label` when `host-start` is missing, `comment::render`, and `Action::Change` offered only under Label | millwright facts.rs:25-39, 416-418, run.rs:290-296, comment.rs:38-42; industry millwright.rs:97-129, 222 | no | industry millwright batch, millwright run and decide, rules.rs tests | Move HOST_START into NEEDED and delete StartBy::Label and render(). Decide whether Action::Change goes or gets a host form: this changes what millwright offers. Done in #1585, `Action::Change` with it. |
| `answer` feature fallback: `AnswerRefused::NoVerb`, `NO_VERB`, the Option in answer_read and answer_of, `has_answer` | workshop watch.rs:95-123, 388; web.rs:1709-1720; ticket_chat.rs:473-584, 911-926 | yes (the 409 row "features do not list answer") | both act routes, the ticket view | After ANSWER is in NEEDED, delete NoVerb and the Some(false) arm. Update the contract's 409 row. |
| The box parser: `flow::checkbox`, `has_boxes`, `ticked` and `edit_events`' box edits, and the ticket chat's `question` kind found by boxes. tehas#2843 (T12.2, T12.3) makes factories write no boxes and read no ticks, so nothing is left to parse | workshop-sync flow.rs:75-102, 155-200; ticket_chat.rs:548 (lines as at b82e214a) | no | the ticket page's flow and chat | Delete them with their tests once tehas T12.2 and T12.3 are vendored. Mark a factory's question from `tehas question`, not from a box. `millwright::release`'s own `checkbox` stays: it reads industry's release tracker, not a factory's question. Done (#1596): the four go with `Gh::comment_edits`, its query and the fake forge's `comment_edits`, since the debug output's `edit` events listed only edits of comments with boxes; the logbook marks as `question` the comment `tehas question` names by its id. |
| The workshop sync's own `start-order` check, a second copy of NEEDED | workshop watch.rs:90-124, 384-395 | no | queue_pass | Drop Features.start_order and the check. Have the api read call check_manageable. |
| Example tags below 2.0: acme-web `v1.0.0`, fleet example `v0.10.2` | example/factories/acme-web/factory.toml:1; example/industry.toml:176 | no | settings tests, retired.rs | Change to v2.0.0 in the same PR as the LOWEST raise. |
| Docs that assume tehas 1.x: the deploy README tehas notes, the adapter README ("tehas 1.x only", "every tehas 1.x", v0.18.0, v0.14.5), the 2026-10-17 industry spec's version history, the v0.25.1 clause in docs/mcp.md | deploy/README.md:283, 656, 801-831, 1062, 1408; skills/millwright/adapters/tehas/README.md:91, 227, 236, 250, 528; triage.md:47; docs/specs/2026-10-17-industry.md:3-1008; docs/mcp.md:104 | no | operators, millwright sessions, code doc comments | Rewrite as plain 2.0 statements, with the LOWEST raise. Leave the tick guidance until T12.1d. |

## Old migrations

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| Pre-0.37 workshop containers: `OLD_CONTAINERS` foreman/millwright, and "foreman" in `WORKSHOP_CONTAINERS` | settings lib.rs:1367-1369, 4140-4148; industry workshop.rs:84-86, 836-855, 1693; main.rs:236-238 | no | container_here, the factory-name check, usage text | Delete OLD_CONTAINERS and reduce the list to the one container. The refusal text cites docs/upgrade-1.0.md, so change it with that doc. Update the two test asserts. Done (#1592): `settings::WORKSHOP_CONTAINER` is the one name, `container_here` asks only for it and can no longer fail, and the upgrade's and create's guards on old containers go. 1.0's upgrade refuses a host with a workshop and an old container, and without a workshop nothing asks for one. |
| Usage db schema moves 1 to 4 | industry usage_db.rs:25-61, 152-208, 485-524 | no | Store::open | Create version 4 directly for a new file and accept only 4. Keep the test that an old-tables file at version 0 is refused, not overwritten. Kept (the owner, 2026-11-23): every move stays, since a file no release from 0.9.0 on opened can still be on a host, and 2.0 opens it as 1.0.x did. Two dumps of what the v1.0.0 tag's code leaves, a file it made and one it moved up from 1, are fixtures, and tests open them under 2.0 and read on. |
| Millwright mem.db column adds and rebuilds (Flags) | millwright mem/db.rs:1-16, 165-310 | no | mem::db::open | Keep the CREATE IF NOT EXISTS. Replace the steps with one probe that refuses a memory older than 1.0 with a clear message. The memory may live on a laptop. Kept (the owner, 2026-11-23): every step stays, and an older memory is brought up to date as under 1.0.x, not refused. Two dumps of what the v1.0.0 tag's code leaves, a memory it made and its oldest one after `mem init`, are fixtures, and tests show `init` changes nothing in them and they take what 1.0 added. |
| Wizard and workshop store column adds and the drafts.token backfill | wizard store.rs:88, 271-294; workshop store.rs:312 | no | Store::open | Delete add_column, the probes, the ALTERs and the UPDATE. Keep SCHEMA. Kept (the owner, 2026-11-23): the adds, the probes and the backfill stay, as every store migration does. For the wizard it matters most: it is off by default, so a 0.x `wizard.db` can wait under 1.0.x unopened. For each store, two dumps of what the v1.0.0 tag's code leaves are fixtures: a store it made, and one it brought up to date at `Store::open` (for the wizard its oldest store, for the workshop one whose chat is from before shaped answers). Tests open them under 2.0, read their rows back and write what only a 1.0 store takes. |
| Disk guard: thaw of pre-#828 freezes, Finding.frozen and freezes, Via::Earlier and Act::Earlier, factory-api `Freeze`, `thaw_args`, `FREEZE`, and `hold.frozen` and `hold.freezes` in status.json | provision disk.rs:19-460, 688, 993, 1169-1260; industry main.rs:1095-1097, status.rs:404; wire disk.rs:72; workshop alerts.rs:57, pages.rs:636; factory-api lib.rs:61-63, 1359-1380; api/status.schema.json:264-297 | yes (Freeze, thaw_args, the freeze word, the status.json fields) | disk guard turn, status, workshop alerts and pages, the end-to-end repository (check first) | Delete thaw and the Earlier variants. Make sure an old disk.json still reads: serde default, no deny-unknown. For status.json, either keep the fields as always-empty arrays or bump `api`. Then `cargo xtask surface` and retired.names. Done (#1629): the fields went and the view's `api` is 2, since empty arrays kept for old readers are the compatibility lever the owner's rule refuses, and version 1 promised only additions (it also covers `all_hands`, gone in #1584). A 1.0.x disk.json still reads: Finding denies no unknown field, and 1.0.x wrote only the `via` and `act` values 2.0 keeps. The end-to-end tests use none of the removed items. |
| Pre-0.37 upgrade docs: docs/upgrade-1.0.md, the deploy README sections "From foreman to the workshop", "From the chat to foreman", "Names that are no longer used" and "Moving an existing industry", "update from 0.37.x" in the contract and architecture, docs/architecture.md "What v1.0.0 froze" | docs/upgrade-1.0.md; README.md:43; deploy/README.md:219, 773-843, 1291-1335; docs/contract.md:102, 431-438; docs/architecture.md:448-468 | yes (contract.md:102) | operators, retired.rs (scans deploy/ and README) | Write docs/upgrade-2.0.md (from 1.0.x only), listing what upgrade rewrites. Delete the old sections in the same PR as their code, since retired.rs couples them. Keep the millwright-layers note, dated to the release after 2.0. "From foreman to the workshop" and "From the chat to foreman" went in #1592. Done (#1600) but for "Names that are no longer used" (#1598): docs/upgrade-2.0.md replaces docs/upgrade-1.0.md, "Moving an existing industry" goes, and the contract's state row says 1.0.x. "What v1.0.0 froze" is a record of 1.0 and stays, with a note that 2.0 updates from 1.0.x. |
| serde defaults whose stated reason is files from pre-1.0 releases | wire status.rs:21-220; industry tick.rs:235, liveness.rs:246, usage.rs:629; queue line.rs:104; gateway records.rs:24 | no | snapshot and state readers, usage rebuild | Comments only. Making the fields required brings back the post-upgrade status window and breaks rebuilds of old rotated records. Done (v2/i12-annex-19): the comments say why each stays (the window after an upgrade, the rebuild from rotated records), with one note on wire's `Snapshot` and one on the gateway's `Record`. |

## Old release paths

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| `industry upgrade` floor `OLDEST = v0.37.0`, `OLD_WORKSHOP_COPY` industry-foreman, and "industry-chat" in not_a_hosts | industry host/upgrade.rs:37-45, 76-86, 226-230; scripts/pack-release.sh:11-13; pack-release_test.sh:31; skills/millwright/scripts/test.sh:722-727 | no | upgrade::run, not_a_hosts, host_upgrade tests | Set OLDEST to v1.0.0. Delete the old program names and fix the comments and tests. Rolling back to 0.x becomes impossible, which is intended. Done (#1600): no release from 1.0.0 carries either old name (v1.0.0's pack-release_test.sh checks it), so a release's `industry-*` programs need no exception but the laptop's. |
| Deploy README "Upgrading industry": the v0.19.2 rule, "or its old one", the 30-second note about a missing `tag` | deploy/README.md:906-918 | no | operators | Delete. Say that an upgrade starts from 1.0.x. Done (#1600), with "the old one" of the workshop's container. |

## Unused settings

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| `[disk] pause_above`, `pause_undo` and `pause_free_bytes` (DiskFile::gone) | settings lib.rs:333, 2685-2709, 4321; xtask surface/mod.rs:70 | no | load notes | 1.0 accepts these keys with a note. Upgrade removes them and reports that. Then delete the fields and gone(). Add them to retired.names. |
| `[[app]]`, `schema_floor` and `INDUSTRY_DEPLOY_TOKEN` (deploy epic #415, read by nothing) | settings lib.rs:361-380, 686, 1054-1074, 1702, 2620, 2743, 4387, 4580-4690, 6093; example/industry.toml:121; contract.md:390, 569; xtask surface/mod.rs:86-88 | no (building) | settings tests, test struct literals | Decided by the owner, 2026-11-22: #415's code goes. So upgrade removes `[[app]]` and reports it, then the parse, the secret and the example go. Add them to retired.names. Done (#1668): the owner dropped the epic's code on 2026-11-22. 1.0 loaded any `[[app]]`, a malformed one with a note, so `rewrite_industry` drops every `[[app]]` (or an inline `app` array, or an empty `app = []`) and names each app, with three cleaned fixtures, and a 2.0 load refuses `app` as an unknown key. 1.0 asked for `INDUSTRY_DEPLOY_TOKEN` in the app's own layer, `<app>.env`, which is no factory's, so while industry.toml still holds `[[app]]`, `Rewrite::app_layers` lists each app's name and `industry upgrade` reads those layers beside the shared one and each factory's, and now millwright's and the concierge's too; `unused_secrets` unsets the token from each. docs/upgrade-2.0.md merges `[[app]]` away before the upgrade, so each app's change line names the command that unsets the token from its layer by hand. `settings::App`, `Settings::apps`, `AppFile`, the loader's `apps` and `settings::DEPLOY_TOKEN` go, with the example's commented `[[app]]`, the contract's building rows and xtask's two `NOT_PUBLIC` entries. The table, the key and the secret's name stay off retired.names: the rewrite names them. |
| `[concierge.limits] filed_per_day`: concierge filings no longer happen | settings lib.rs:294, 1441-1450, 2876, 6571-6579; concierge config.rs:73-79, limits.rs:141; example; api/surface-1.0.txt:1234 | yes | config zero-check, tests | Upgrade removes the key and reports it. Then delete it, run `cargo xtask surface`, and add it to retired.names. Done (#1619): 1.0 read the key only to refuse a 0, so a 1.0.x tree may hold it. `rewrite_industry` drops it from `[concierge.limits]`, a table or an inline one, with two cleaned fixtures, and a 2.0 load refuses it as an unknown key. `concierge create` no longer writes it into the concierge's config. |

## Toggles

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| `[workshop] retract_links`: setting it false keeps the pre-1.0 behaviour of not retracting links | settings lib.rs:747-759, 2409, 3000, 4989; workshop main.rs:364, 665, watch.rs:74, 273; queue fields.rs:70 | yes (contract.md:532, surface:1204) | workshop field sync | Upgrade removes the key and reports it, naming factories that had it false, since their behaviour changes. Then always retract. Update the contract and surface, and add it to retired.names. Done (#1622): 1.0 read the key, true by default, so a 1.0.x factory.toml may hold it. The rewrite now reads each factory's factory.toml (`rewrite_factory`, from #1581's first draft): a bool goes, and a `false` names the factory in the change. A value that is not a bool is left for the loader, as 1.0 refused it. Four cleaned fixtures and an as-is case. `queue::fields::retract` takes no options, and `Options::retract`, workshop-sync's `fields::Rules` (now the App's login alone) and the watch's `retract_links` go. The key stays off retired.names: the rewrite names it. The deploy README's way to hold it off goes. |
| Terminal chat experiment: `[workshop] terminal_chat`, `/host/cli/sign-in` and `/host/cli/ticket/{n}`, the bridge field `chat`, terminal sign-ins in workshop-auth | settings lib.rs:160-162, 1121-1123, 2778, 5547; workshop main.rs:919, web.rs:393-433, 2324-2530, terminal.rs; workshop-auth auth.rs:78-90, 202-300; xtask surface/mod.rs:79-85; deploy/README.md:1395-1417; docs/specs/2026-11-11-terminal-chat.md; contract.md:388, 553 | no (building) | workshop behind the setting, workshop-auth | Decided by the owner, 2026-11-22. Check whether tehas 2.0 has a `tehas chat` client. Findings disagree, and the vendored 2.0 surface has none. Upgrade removes `terminal_chat` and reports it. Delete the code, the routes and the field. Mark the spec withdrawn. Add the names to retired.names. Done (#1671): the vendored tehas 2.0 surface has no `tehas chat` (`api/commands.txt` names only `plugin skills --chat`, and the host-bridge schema no `chat` field). 1.0 read `terminal_chat` in industry.toml's `[workshop]` alone, so `rewrite_industry` drops a bool there, naming each factory of `[workshop]` when it was `true`, with three cleaned fixtures and a 1.0.x-shaped workshop tree, and a 2.0 load refuses it as an unknown key. `Workshop::terminal_chat`, the factory site's `/host/cli/sign-in` and `/host/cli/ticket/{n}`, the host site's `/cli/approve`, the bridge's `chat`, the workshop's `terminal` module and `TERMINAL_*` constants, and workshop-auth's terminal sessions go, with xtask's two `NOT_PUBLIC` entries and the deploy README's section. The spec is marked withdrawn. The code names and routes are in retired.names; the key stays off, since the rewrite names it. The contract's "Changed in 2.0" has the entry. |

## Dead commands

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| Stubs `industry foreman` and `industry chat` that only print a refusal (exit 78) | industry host/cli.rs:954-971; main.rs:572 | no | a person typing an old command | Delete both arms, so the commands fall to usage with exit 64. Add the sentences to retired.names. Done (#1592). |

## Dead code

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| `settings::deploy_gate` and `settings::release_parse` | settings deploy_gate.rs, release_parse.rs, lib.rs:426, 430; tests/it/release_gate.rs, release_parse.rs | no | tests only | Decided by the owner, 2026-11-22 (epic #415). Delete the modules and their tests. Update architecture.md:611. Add them to retired.names. Done: `release_parse` in #1663, and `deploy_gate` (`decide`, `Gate`, `Reason`) with tests/it/release_gate.rs in #1668. |
| creds `deploy_token` and `deploy_reader` | industry host/creds.rs:398-435; tests/it/host_creds.rs:620-710 | no | tests only | Decided by the owner, 2026-11-22 (epic #415). Delete, together with `[[app]]`. Done (#1668): `creds::DEPLOY_TOKEN`, `deploy_token` and `deploy_reader` and their four tests in host_creds.rs, with the test-only `Layers` fake. industry-host no longer depends on millwright, so `industry-host-millwright` is 0. |
| Millwright Gh `own_token`, `tags` and `file_at` | millwright github.rs:502-560; tests/it/deploy_reader.rs | no | tests only | Delete. Check that Token::Given still has a reader, or clippy fails. Done (#1668): `own_token`, `tags` and `file_at` had no reader but `creds::deploy_reader` and tests/it/deploy_reader.rs, so all three go with that file. `Token::Given` is still read by `as_person` and the token lookup. `escape`'s `slash` mode, used only by `file_at`, goes too. The workshop's tag list is workshop-sync's `Forge::tags`, not Gh's, and stays. |
| `Factory::state_check` and adopt `store_schema` and `read_store_schema` | factory-api factory.rs:197, 347; tests/factory.rs; provision adopt.rs:250-267; api/surface-1.0.txt:369 | yes | tests only (the end-to-end repository does not use it) | Delete, run `cargo xtask surface`, and add them to retired.names. Say in the PR that the end-to-end repository needs no change. Done (#1591), with factory-api's `STATE_CHECK` and `state_check_args` and adopt's `schema_of`, whose only other reader was `store_schema`. |
| Unreachable tick path: question::tick and Refused, ticket::Tick and Step.tick, answer_tick, Issues::tick and save_tick, press_on's Answer branch, write_press's tick arms | queue question.rs:1-106, ticket.rs:385-411; workshop ticket_chat.rs:91-128, 426-449, github.rs:1490-1540, web.rs:3700-3735, 3948-3955 | no | tests and fakes only | Done (#1562, the `tehas question` pull request): deleted with `queue::question` whole (`plan_turn` and `boxes` too, since the view now lists `tehas question`'s choices), `plan_question`, `choices`, `CHANGED` and `trusted`. |
| Concierge filing remnants: add_draft, mark_filed, note_filed, draft, may_file, ADDRESS_FILED, draft::head, filed_body, reach::recheck, and the closed_outside_a_round arm | concierge store.rs:587-788, limits.rs:11, 137, draft.rs:14-19, reach.rs:233-263, keeper.rs:80 | no | tests only | Delete. Keep the store columns until the draft-card PR. Done (#1619), with `Count`'s `address_filed` and `factory_filed` and `Conversation::filed`, which only the filing read, and `Live`'s `closed` notice, which only `recheck` sent. The tests that show a 1.0.x draft line as a card write the row as 1.0 did (concierge tests/it/old_draft.rs). `stats` still reports `filed` from its column, always 0 now. |
| Concierge draft cards and the fileDraft press to a 404 route | concierge web.rs:738, turn.rs:130, store.rs:44, 153, 545, draft.rs; assets wire.js:42, render.js:57, 340, model.js:52, 131 | no | old stored conversations | Delete, with a 1.0.x-to-2.0 store step that drops draft rows. Run `cargo xtask web`. See "Kept, and why". Done (#1656), but no row is dropped (work-8d's decision: the step loses no visitor's text). The store had no version, so `Store::open` now keeps one in `user_version`: 0 is 1.0.x's file or a new one, 1 is 2.0's, and any other is refused and left as it is. The one move, in one transaction, makes each draft line a `concierge` line with the draft's title and body, and the issue it was filed as, in its place and with its number. `Kind::Draft`, `Draft`, the join, `draft.rs`, the page's card, `fileDraft` and its styles go. The `drafts` table and the columns only drafts fed stay, unused, and `stats` still reports `drafts` and `filed`. |
| The `concierge` label that `industry concierge create` still makes on each repository, described "Filed by the concierge for an anonymous visitor". Nothing files under it since the filing went (#1619) | service-containers concierge.rs:496-525 (`make_labels`), :655; queue ticket.rs:243 (`ticket::industry::CONCIERGE`); settings tests/it/settings.rs (the const's pin to `settings::CONCIERGE`) | undecided (`queue::ticket::industry`, outside `ALL`; architecture.toml's `industry-labels` leaves whether it is public to the owner) | `concierge create` | Ask the owner whether it is public. If not, `concierge create` stops making it, and `make_labels` and `ticket::industry::CONCIERGE` go; the label already on a repository stays for a person to delete. If it is public, it goes in "Changed in 2.0". Found in #1619's review. |
| MCP server: mcp::server, `[mcp]` settings, INDUSTRY_GATEWAY_KEY_MCP_CALLER | mcp server.rs, lib.rs:12; settings lib.rs:677, 1622, 5743; xtask surface/mod.rs:75; docs/mcp.md | no (building) | tests only | Decided by the owner, 2026-11-23: it was planned, not abandoned, and it goes. Keep mcp::records and the industry-mcp client. Done (#1605), by the owner's decision of 2026-11-23 to drop it: `mcp::server` and its tests, `api/mcp/`, `[mcp]` (`McpOptions`, `Settings::mcp`, the `mcp` feature word), `mcp_caller_key_env`, `other_key_of`, `is_mcp_key_env`, `MCP_KEY_MIN`, and `industry_loop::status::schedule` with `Schedule` and `SchedulePool`, which only the server read. 1.0 accepted `[mcp]`, so `industry upgrade` drops the table (`rewrite_industry`) and unsets `INDUSTRY_GATEWAY_KEY_MCP_CALLER` from every layer (`unused_secrets`). A factory named `mcp-caller` is refused, since the upgrade would unset its gateway key. The industry-mcp command, `mcp::Client` with its named reads and `mcp::records` stay. |
| MW_MEM_SCRIPT test lever | millwright tests/it/mem.rs:6-66 | no | mem tests | Delete script() and its branches. Done (#1586). |
| Small test-only helpers: set_releases, READING, SYNC_AFTER, is_client_id, age_of, CARDS_DAYS, issue_days, copy_to, names::caddyfile | workshop store.rs:545, achievements_kept.rs:31, 295; wizard tools.rs:32; patrol lib.rs:130; settings lib.rs:6825; industry usage_db.rs:464, host/names.rs:298; engineer store.rs:686 | no | tests | Delete. Point the host_names tests at caddyfile_of. Check that the patrol and wizard rules live elsewhere. Done (#1586): the wizard's last call keeps its rule in `last_schemas`, the patrol skill syncs on every patrol, and the panel's own `read_at` holds the older-of-two rule, now tested at the panel. |
| xtask `Why::Old` entries and the variant | xtask surface/mod.rs:49-74 | no | cargo xtask surface, surface.rs | Remove each entry in its key's PR. Remove the variant last. Done (v2/i12-annex-12): the last two entries, `[disk] pause_*` and `[workshop] host_label`, went with their keys, and the variant with them. |

## Stale docs (not covered above)

| What | Where | Public? | Readers | Removal |
|---|---|---|---|---|
| docs/contract.md is still "the contract of industry 1.x" (freeze, "refused in 1.1", the v1.0.0 plan wins, the first-draft appendix) | contract.md:1-23, 432, 579 | yes | the end-to-end repository, Obeya, operators | Rewrite in the PR that makes api/surface-2.0.txt. Add the "Changed in 2.0" section. |
| AGENTS.md: "only before the freeze (v1.0.0-rc.1)", surface-1.0.txt | AGENTS.md:171, 177 | no | every agent | AGENTS.md is the owner's file; the proposed wording is in #1671's text, and work-8d said yes as chief (2026-11-23). It lands with I9's contract pull request once the owner confirms. |
| README "Building" cites the 1.0 contract and the v1.0.0 plan | README.md:43-54 | no | readers, retired.rs | Point it at the contract and upgrade-2.0. Done (v2/i12-annex-19): it points at the contract's "What is building" and docs/upgrade-2.0.md. |
| Spec status lines say "not built" for built features: chat-messages, token-dashboard, night-guard, skills-evolve. skills-evolve also proposes self-merging skills, against hard rule 6 | docs/specs/2026-11-01-*.md, 2026-11-08-night-guard.md | no | code comments, agents | Mark them built. Mark the self-merge parts of skills-evolve as not adopted. Do that one first. Done (v2/i12-annex-19): chat-messages, token-dashboard and night-guard are marked built; skills-evolve says part 1 (the recording, #251) is built, the rest is not, and its merges with no person (parts 4 and 6, the rule 6 exception) are not adopted. |
| Concierge spec: "read, warned about and ignored", foreman, Draft status | docs/specs/2026-10-30-concierge.md:3-5 | no | agents | Reword the note and mark the spec built. Done (v2/i12-annex-19): the note says the old settings are refused at load, and the status says built, with names as of its date. |
| Built specs that use the pre-rename names (millwright-chat, chat-shifts, liveness, ticket-state, ticket-wizard, achievements, live-token-line, factory-token-view, the install spec, and others) | docs/specs/* | no | code doc comments | Add one "names as of" header line. Fix the install spec's program table. Done (v2/i12-annex-19): one note after the title in fifteen specs (the chat became foreman on 2026-11-03, foreman is the workshop now), and the install spec's table lists the host programs of `release-programs`. |
| Plans that target v1.1.0 (github-reads, change-feed) | docs/plans/2026-11-19-github-reads-v1.1.0.md, 2026-11-17-change-feed.md | no | coding-standard-v2 plan, ports-needs | Retarget to after 2.0. Rename the file and update the three citing paths. Done (v2/i12-annex-19): both say after 2.0; the file is `2026-11-19-github-reads.md`, cited so in coding-standard-v2.md and ports-needs.md. |
| solid-ui plan: the "no import map" design contradicts AGENTS.md | docs/plans/2026-11-19-solid-ui.md:3, 19 | no | workshop page work | Mark it superseded. Drop 0.41 and the v1.1.0 kit. Done (v2/i12-annex-19), not as superseded: the no-import-map design is what `cargo xtask web` does now (`PLAIN`), so AGENTS.md's import-map paragraph is the stale one, the owner's to change. Its status drops 0.41 and the v1.1.0 kit and calls the rest a record. |
| Quotes of tehas's old `held.clear` text ("ticking Retry on the park comment") and words that tell a person to tick a box. The new `held.clear` text is "edit the body, or reply `retry` to the park comment" | skills/millwright/adapters/tehas/planning.md:19, 29 and README.md:295 (as at b82e214a); any page or test that quotes `held.clear` | no | people, the millwright skill | Quote the new text, or none, at the pull that brings tehas#2843. Say that a person answers in words or with `retry`. Done (#1596): no page or test quoted `held.clear`; the adapter (README, causes, parks, planning, triage), the references (report, unstick, feed) and millwright-shape say a reply naming the choice's word, or its number for a planning question, or `tehas answer`, and the README quotes the new `held.clear` text. |
| Deploy README one-off notes: the milestones note, the panel from before v0.20.0, the old wizard key | deploy/README.md:1450, 1610, 1619 | no | operators | Delete the first two. Keep the wizard key note while the wizard scrub stays (see Kept). |

## Open questions, and their answers

These six waited for an answer before anything removed or changed them.
Each answer is in the plan's Log and in this list.

1. **`industry github setup`'s first-run flow.** It writes
   `INDUSTRY_GITHUB_APP_ID` (github_setup.rs:340-358, 800) as the bridge
   to `[github] app_id`. The stand-in can go only once setup stops writing
   it, and that changes the first-run flow. Then upgrade rewrites it.
   Decided: the owner, 2026-11-22 (the quote in 2): the first-run legacy
   paths go; their removal is a pull request of its own.
   Done (#1675): `industry github setup` stores the app's key and the
   sign-in's client ID and secret, prints the `[github] app_id` lines, and
   keeps the ID nowhere else. `industry init` waits for that merge
   (`waiting for [github] app_id in industry.toml`), and a second setup run
   before it stops with what it waits for, never making a second app. Every
   reader asks `settings::app_id`, which reads `[github] app_id` alone:
   `app_id_in`, `app_id_of`, `app_id_with`, `GITHUB_APP_ID`, the workshop's
   `config::app_id`, the upgrade's `old_app_id` and the workshop's copy of
   the secret go. 1.0 acted as `[github] app_id` whenever it was set and as
   the secret only without it (the shared layer's, a part's own layer over
   it), and `industry upgrade` keeps that choice: without `[github]` the
   shared value moves into `[github] app_id`, refused when it is no app ID,
   found only in a part's layer, or different there; with `[github]` it
   stays, and a layer whose secret differed says so. Then the secret is
   unset from every layer, each named. The new release's settings check
   refuses settings without `[github]` whose shared layer holds the secret,
   so a 1.0.x program's upgrade, which runs no rewrite, stops before any
   change.
2. **Epic #415's deploy-epic code.** `[[app]]`, `schema_floor`,
   `INDUSTRY_DEPLOY_TOKEN`, `settings::deploy_gate`,
   `settings::release_parse`, creds `deploy_token` and `deploy_reader`,
   and millwright's Gh `own_token`, `tags` and `file_at`. They go only if
   #415 is no longer planned. Decided: the owner, 2026-11-22: "Industry
   2.0 drops: GitHub first-run legacy paths, epic #415 deploy code,
   industry-mcp, workshop terminal chat; keeps fleet." (industry-mcp was
   later narrowed to the MCP server alone, see 3.) Done in #1668,
   with the upgrade's drop of `[[app]]` and unset of the deploy token
   (`release_parse` went in #1663).
3. **The MCP server.** `mcp::server`, the `[mcp]` settings and
   `INDUSTRY_GATEWAY_KEY_MCP_CALLER`. It was planned, not abandoned. If it
   goes, `mcp::records` and the industry-mcp client stay. Decided: the
   owner dropped it on 2026-11-23, keeping the industry-mcp command,
   `mcp::Client` with its named reads (#1599, #1602) and `mcp::records`.
   Done (#1605), with the upgrade's rewrite of `[mcp]` and unset of the
   caller key.
4. **The workshop's terminal chat.** `[workshop] terminal_chat`, the
   `/host/cli/*` routes, the bridge field `chat`, the terminal sign-ins,
   and the stray old-press emitter in terminal.rs. The findings disagree
   on whether tehas 2.0 has a `tehas chat` client. Decided: the owner,
   2026-11-22; done in #1671. The vendored tehas 2.0 surface has no
   `tehas chat` client.
5. **AGENTS.md's v1.0.0 freeze wording.** "only before the freeze
   (v1.0.0-rc.1)" and `surface-1.0.txt`. AGENTS.md is the owner's file; the
   proposed wording is in #1671's text. work-8d, the trio's program
   manager and chief in the owner's absence, said yes to it (2026-11-23).
   It lands with I9's contract pull request once the owner confirms it in
   the industry lead's session; it does not block readiness.
6. **Fleet.** The fleet rollout machinery and the `industry-fleet` front.
   The coding-standard-v2 plan keeps fleet (I7 step 12, #1572), and its
   names are public. Kept: the owner's decision of 2026-11-22 keeps
   fleet.

## Kept, and why

The skeptic's review keeps these, or keeps part of them.

- **The old answer press**: no longer kept. It went in #1562 with the
  dead tick path, once tehas T12.1d (`tehas question`, tehas#2830) gave
  the choices' words: the owner's no-compat rule, and Obeya moves to
  `question.answers` and the new press inside the trio. A body without
  `by` is now a 400. That pull request waits for Obeya's ack of the sample
  changes before it is ready to merge.
- **`LOWEST` and the tag-floor machinery** (below_lowest,
  check_supported, unsupported). This is how the floor fails closed (hard
  rule 2), not a 1.x path. Only the value changes, to v2.0.0, at the
  trio's signed pull.
- **The millwright unit's `LoadCredentialEncrypted` layers.** v1.0.0's
  check.rs, run by v1.0.0's settle(), rolls the upgrade back without them.
  They go in the release after 2.0, and so does deploy/README.md:810-812.
- **`GH_CYCLE_TOKEN`'s filter.** 1.0 only warns of the secret, so a 1.0.x
  host may still hold it. Dropping the filter would push it to a factory
  (hard rule 5). The warning goes. The filter, or a refusal by name, stays
  until upgrade has unset it.
- **The rewrite of `[disk] pause_*` and `[workshop] host_label`.** A 1.0.x
  tree may still hold these keys. The skeptic asks for a refusal by name,
  not silence. The owner's requirement goes further: upgrade rewrites them
  and reports that. Only the accept-and-note path goes.
- **The bare `industry` command.** It is the program, not an alias.
  Units, sudoers, skills and AGENTS.md all run it. Retiring it is the
  owner's call.
- **The wizard's scrub of `INDUSTRY_WORKSHOP_APP_KEY`.** Upgrade does not
  recreate the wizard, so an older wizard may still carry the key. The
  scrub serves hard rule 5, and it costs one array entry.
- **The `usermod --shell` init step.** It is the only thing that holds the
  no-login-shell invariant for a user that already exists. Keep it and
  rewrite the comment.
- **`DiskFull.stopped_containers` as an Option.** The 2.0 schema does not
  require it. Only its comment goes.
- **The serde defaults whose reason is files from before 1.0.** Making
  the fields required breaks programs that parse `industry status --json`
  (its version only adds fields), brings back the window after an upgrade
  for the one field 1.0.x lacks (`events`), and breaks rebuilds of old
  rotated records. Only their comments change.
- **Done plans, docs/handover/ and docs/gateway-check/.** These are
  records, and code cites them. At most, add a "done" or "record" line.
- **Concierge draft rows, in part.** The cards and the press go, but a
  1.0.x store may still hold Kind::Draft lines. Either a 1.0.x-to-2.0
  store step drops them, or the reader still accepts the kind. Neither, in
  the end (#1656): the step turns each into a line the concierge said, so
  the text stays and no reader takes the old kind. What stays is the
  `drafts` table and the columns only drafts fed, which nothing writes.

## The order of pull requests

Each pull request removes one lever, or a closely related set, with its
tests, its NOT_PUBLIC entries, its `retired.names` lines and the docs
`retired.rs` couples to it. Each passes `scripts/verify.sh`. "2.0
contract" marks one that also adds to the "Changed in 2.0" section of
`docs/contract.md`.

1. **The upgrade rewrite and config-check.** The base the later pull
   requests need, and the one that adds behaviour. `industry upgrade`
   rewrites a 1.0.x configuration and reports each change. `cargo xtask
   config-check --settings <path>` as in "The config check", with the
   cleaned fixtures in the gate. Every later pull request that removes a
   key 1.0 accepts adds its rewrite and a fixture here.
   Done (#1581): the rewrite takes out `[disk] pause_*` and `[workshop]
   host_label` set to `-host`, each said with what 2.0 does instead, and
   upgrade unsets `GH_CYCLE_TOKEN`. These are read only to say they are
   unused, so taking them out changes nothing that runs. The upgrade
   applies the rewrite only after every gate that refuses, and
   `industry settings check` judges a rewritten copy, so 1.0.x's jump to
   2.0 passes. Deploy order: config-check on the settings repository,
   merge there, then upgrade. A key still read (13 and 15) and those
   the owner decided to drop add their rewrite in the pull request that
   removes them.
2. **Test-only helpers and MW_MEM_SCRIPT.** No behaviour change.
   Done (#1586).
3. **`Factory::state_check` and store_schema.** 2.0 contract: a
   factory-api public item. The pull request says the end-to-end repository needs no
   change.
   Done (#1591).
4. **Foreman-era and chat-era refusals:** the commands, tables, secrets,
   `OLD_CONTAINERS`, `WORKSHOP_CONTAINERS`, and the two deploy README
   sections.
   Done (#1592): 1.0 refuses the tables at load, and `industry upgrade`
   unsets the secrets under the old names (pull request 1's rewrite).
5. **Per-role app refusals:** RETIRED_SECRETS, the retired_setting
   fields, MILLWRIGHT_TOKEN, OBSOLETE_INSTANCE, TEHAS_FIXER_*, and the
   deploy README's "Names that are no longer used" but for the parts still
   live.
   Done (#1598): the settings are unknown fields (1.0 refused them at
   load), `industry upgrade` unsets the seven secrets from every layer,
   and the rewrite drops `TEHAS_FIXER_*` from a factory's instance.env.
   The README section keeps `GH_TOKEN`, the two warnings,
   `TEHAS_CYCLE_LOGIN` and the millwright layers.
6. **The upgrade floor:** OLDEST v1.0.0, OLD_WORKSHOP_COPY, the
   pack-release comment, the skill test. docs/upgrade-2.0.md replaces
   docs/upgrade-1.0.md. 2.0 contract: "update from 0.37.x" becomes 1.0.x.
   Done (#1600): docs/upgrade-2.0.md gives the deploy order (config-check,
   merge in the settings repository, then upgrade) and every name the
   rewrite removes, and the contract's "Changed in 2.0" says the floor.
7. **TEHAS_TICKET_CONCURRENCY.** Done (#1587), with no rewrite: 1.0
   refuses it already.
8. **Store migrations,** in three small pull requests: usage_db, then
   mem.db with its probe, then the wizard and workshop stores. Kept (the
   owner, 2026-11-23): every step stays. One pull request adds dumps of
   what v1.0.0 leaves and tests that 2.0 opens them; see the Old
   migrations rows.
9. **The disk guard's thaw and Earlier, factory-api's Freeze, thaw_args
   and FREEZE.** 2.0 contract: the public factory-api items, and
   `hold.frozen` and `hold.freezes` (kept empty, or `api` bumped). Check
   the end-to-end repository first.
   Done (#1629): the fields removed and the view's `api` bumped to 2 (no
   compatibility lever); `OPTIONAL` is 11 words; the end-to-end repository uses only
   `Api`, `LimitSet`, `LimitShow` and `LimitState`, none of which reaches
   the removed items, so it needs no change.
10. **factory-api aliases:** `runs` and `generatedAt`, then
    hoist_progress. 2.0 contract only if `History::cycles` is renamed.
    Note it for the end-to-end repository.
    Done (#1630): `History::cycles` keeps its name, so no contract change,
    and the end-to-end repository is not affected.
11. **Refresh through `tehas refresh --pr N`.** 2.0 contract: the tehas
    arguments factory-api builds. A the end-to-end repository pull request of its own.
    Done (#1662): `refresh_pr_args` builds `refresh --pr N --json` for
    `tehas`, and `RefreshAsk::from_exit` reads the object too. No public
    name changes, and the end-to-end tests call neither item, so they
    need no pull request of their own. docs/contract.md's "Changed in
    2.0" records both items' change.
12. **Keys 1.0 accepts,** each with its rewrite in pull request 1:
    `[disk] pause_*`, `[workshop] host_label`, and `GH_CYCLE_TOKEN`'s
    warning (the filter stays until upgrade has unset it).
    Done (#1675) for `INDUSTRY_GITHUB_APP_ID`, which goes with it: the
    rewrite moves it into `[github] app_id` as 1.0 chose between the two
    (`Rewrite::move_app_id`, from seven cleaned 1.0.x fixtures: only the
    secret, only the setting, both equal, both different, and the three
    refusals), and `unused_secrets` unsets it from every layer.
    Done (v2/i12-annex-12) for `[disk] pause_*` and `[workshop] host_label`: settings
    no longer parses them (`DiskFile`'s three pause fields and its notes,
    `WorkshopFile::old_host_label` and its note and refusal), so 2.0
    refuses each as an unknown key. #1581's rewrite takes them out of a
    1.0.x tree and `settings check` judges the rewritten copy, so a 1.0.x
    tree still passes, as a test with both keys shows. The keys stay off
    retired.names, since the rewrite names them; the loader's names for
    them are on it. `GH_CYCLE_TOKEN`'s warning is left for its own pull
    request. Done (fix/ind-gh-cycle-token-warning): the warning goes, and
    `settings::obsolete` is on retired.names. The filter and the rewrite's
    unset stay, so the name stays off it.
13. **`[concierge.limits] filed_per_day` and the concierge filing
    remnants.** 2.0 contract: a public setting goes. Adds its rewrite and
    fixture to pull request 1's (dropped: the concierge files no issues).
    Done (#1619): the contract's "The concierge's filing limit is gone",
    and docs/upgrade-2.0.md lists the key.
14. **Concierge draft cards,** with the store step that drops draft rows.
    Done (#1656): the step drops none. It turns each draft line into a
    line the concierge said, with the draft's text, the first time 2.0
    opens the store, and docs/upgrade-2.0.md says so.
15. **`[workshop] retract_links`.** 2.0 contract: a public setting goes
    and behaviour changes. The upgrade report names the factories
    affected. Adds its rewrite and fixture to pull request 1's, reading
    each factory.toml.
    Done (#1622): the contract's "The retraction of \"blocked by\" links
    cannot be held off", and docs/upgrade-2.0.md lists the key.
16. **Dead tick path,** in the `tehas question` pull request, as the owner
    said. Done in #1562.
17. **At the trio's signed pull:** LOWEST v2.0.0-alpha.1, OPTIONAL folded
    into NEEDED (ANSWER and the rest), NoVerb, the start-order copy,
    NO_SUCH_VERB, the example tags, and the tehas 1.x docs (deploy
    README, adapter README, the industry spec, mcp.md). 2.0
    contract: LOWEST's value, OPTIONAL, NO_SUCH_VERB, the 409 "features do
    not list answer" row, the adapter's exit 69.
    LOWEST is v2.0.0-alpha.1, not v2.0.0 as first written:
    `provision::lifecycle`'s `tag_key` orders a prerelease before its
    release, so v2.0.0 would refuse every alpha and beta factory, while
    every v2.0.0 prerelease orders the same, so v2.0.0-alpha.1 takes them
    all. The example tags are v2.0.0-alpha.1 too: acme-web's tehas tag,
    the lowest, and the commented `[fleet]`'s industry release.
    Done (v2/vendor-tehas-alpha1, at the pull of the signed tehas
    v2.0.0-alpha.1): NEEDED holds 16 words; OPTIONAL holds `analytics`
    alone, since tehas 2.0's beta takes out its cost and views (TF-B50).
    The sync, the answer routes and the gate's `factory disk` read
    `check_manageable`; `NO_SUCH_VERB`, `NO_VERB`, `AnswerRefused::NoVerb`
    and `DiskUnread` went, and the gate's exit 69 with it. The other
    has() branches of the table's row (the disk guard's `Via::Feature`,
    history's `Read::NoHistory`, adopt, archive and the concierge) stay
    as they are, each still failing closed; they go in the beta.
    Done for the disk guard, history and adopt (fix/ind-provision-needed-features):
    each reads `check_manageable`, and `Via::Feature`, `Read::NoHistory`
    and `refuses_history` went. archive's branch checks `analytics`,
    which is in OPTIONAL, so it stays; the concierge went with IND-B60 (#1805).
    HOST_START into NEEDED and StartBy::Label go earlier, before tehas's
    grant step: every tehas industry manages has `host-start`, and every
    millwright start goes through `tehas start` (I9, "What tehas 2.0
    removes"). That part is done in #1585.
18. **The contract step,** after Obeya O4.6 and tehas T12.1d: the old
    press, act.answer.json, the greyed buttons, answer_why. 2.0 contract:
    OLD_PRESS and the label body. A body without `by` becomes a 400. Done
    in #1562, with 16, in the `tehas question` pull request.
19. **Docs sweep:** contract.md for 2.0 with api/surface-2.0.txt; the spec
    status lines (skills-evolve first); the plans that target v1.1.0;
    solid-ui; "names as of" headers; the README's "Building" section; the
    serde default comments.
    Done (v2/i12-annex-19) but for contract.md and api/surface-2.0.txt, which come
    with I9's contract pull request: the four specs' status lines
    (skills-evolve's recording built, its merges with no person not
    adopted) and the concierge's, the two plans retargeted to after 2.0
    (`2026-11-19-github-reads.md` renamed), solid-ui's status, a "names as
    of" note in fifteen specs and the install spec's program table, the
    README's "Building", and the serde default comments.
20. **xtask `Why::Old`,** once no entry is left. Done (v2/i12-annex-12), with item 12's
    last two keys.
21. **The box parser and the old `held.clear` text,** at the pull that
    brings tehas#2843 (T12.2, T12.3). The answer path itself is done
    (#1580): industry answers only through `tehas answer` and reads
    `tehas question`. Done (#1596), after the pull at 12a04bed (#1593).

Each item of "Open questions, and their answers" gets its pull
request once it is answered, placed by what it touches: the deploy-epic
code after 2, the terminal chat and the MCP server after 15, the
`INDUSTRY_GITHUB_APP_ID` rewrite with 12 (done, #1675), AGENTS.md's wording in 19 (a
proposal to the owner), and fleet as its own step if it goes. A removal
of a key 1.0 accepts (`[[app]]`, `terminal_chat`) adds its rewrite to pull
request 1's rewrite first.

## Changes to the 2.0 contract

These go in docs/contract.md "Changed in 2.0", and their names go in retired.names:

- factory-api: `Factory::state_check`, `Freeze`, `thaw_args`, `FREEZE`, `OPTIONAL`, `settings_rules::NO_SUCH_VERB`, the refresh program and arguments, and `History::cycles` and `HistoryLines::cycles` if renamed. `LOWEST` changes value and is not deleted.
- Settings: `[workshop] retract_links` (done in #1622; the rewrite names it to drop it, so it stays off retired.names) and `[concierge.limits] filed_per_day`.
- status.json: `hold.frozen` and `hold.freezes`, removed, with the view's `api` at 2 (#1629).
- Act routes: the 409 rows for NoVerb and OLD_PRESS, and the old label body.
- The upgrade floor: 1.0.x instead of 0.37.x.
- Building names leave the contract, as the owner decided: `[[app]]`, terminal chat, `[mcp]`. `[mcp]` went (#1605), by the owner's decision. `[[app]]` and `INDUSTRY_DEPLOY_TOKEN` went (#1668), by the owner's decision of 2026-11-22. The terminal chat (`[workshop] terminal_chat`, `/host/cli/*` and the bridge's `chat`) went (#1671), by the same decision.

Every other removal is not public. It needs only retired.names and, where it applies, a NOT_PUBLIC entry removed.
