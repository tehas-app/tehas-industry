# Upgrading a host to industry 2.0

Industry 2.0 upgrades from 1.0.x only. A host on an older release moves to
the newest 1.0.x first, and to industry v1.0.1 when it is released (step
0). Industry 2.0 manages tehas 2.0 factories, and the
two upgrade together (plan `docs/plans/2026-11-22-clean-house.md`, "The
owner's rule").

A 1.0.x configuration never fails to load in 2.0. It either loads as it is,
or `industry upgrade` rewrites it to the 2.0 form and says what changed.
2.0 then reads only the new form. Make the same change in the settings
repository first, so the host's checkout and the repository stay the same.

One exception, the owner's call: tehas's repository was renamed, and 2.0
refuses an `industry.toml` whose `[backend] release_repo` is tehas's old
name. Change the line, or drop it, since the new name is the default:

```
release_repo = "tehas-app/tehas-factory"  # was "tehas-app/tehas"
```

The config check shows the old name as a `fail` line. Other settings that
name the old repository still load, each with a note: a factory's
`TEHAS_REPO` (the factory whose own project is tehas), `[backend]
platform`, `[concierge.factory.*] repo`, `[patrol] targets` and
`[[skills]] repo`. GitHub redirects the old name only until it is used
again, so change those too. 1.0.x reads the new name, so make every change
in the settings repository before the upgrade.

## The order

0. **Put the host on industry v1.0.1, when it is released.** 1.0.1 lets a
   1.0.x host's `industry upgrade` and `industry bootstrap` take a 2.0
   release that no longer ships `industry-concierge` or `industry-patrol`:
   the host's copies stay, where 1.0.0 stops and rolls back (#1750, on
   `release/1.0.x`). v2.0.0-alpha.1 still ships both, so a 1.0.0 host can
   take alpha.1. From the 2.0 release that drops them, 1.0.1 is required.
   `industry factory upgrade --tag` is the same in 1.0.0 and 1.0.1, so the
   steps below are the same on either.

1. **Check the settings.** From a checkout of industry at the 2.0 tag, run
   the config check on a checkout of the settings repository:

   ```
   cargo xtask config-check --settings <path>
   ```

   It copies each instance's files to a scratch folder, rewrites the copy
   as `industry upgrade` does, and loads it as 2.0. The checkout is only
   read. For each instance it prints a `changed <instance>: <what>` line
   for each change the rewrite makes. Then it prints `pass
   <instance>/<factory>` for each factory it loaded and `pass <instance>`,
   or `fail <instance>: <reason>`. It exits 1 on any failure. A factory
   whose tehas tag is below v2.0.0-alpha.1, the lowest industry 2.0
   manages, fails its instance with `factory <f>'s tehas <tag> is below
   the lowest industry 2.0 manages, v2.0.0-alpha.1`. Steps 3 and 4 clear
   it.

   To see what each factory will be given, add `--render <out>`, an
   empty or missing directory outside the checkout. For each instance
   that loads, it writes into `<out>/<factory>/` the files provision
   pushes into the factory: `instance.env` with industry's lines, the
   `models.json` it runs on (its own, or industry's at the gateway), and
   its own `settings.json` and `sandbox.Dockerfile` when it has them. It
   prints a `rendered <instance>/<factory>: <path>` line for each. Run
   tehas's own config check on each of those directories. The render
   holds no secret, and the login of industry's app in a factory with an
   app of its own is a stand-in.

2. **Merge the changes there.** For each `changed` line, make that change
   in a pull request on the settings repository, and merge it. 1.0.x reads
   the 2.0 form too, so the hosts on 1.0.x keep running. Run the check
   again: no `changed` line is left. Fix a `fail` line before you go on.

   When `industry.toml` has no `[github]`, add `[github] app_id` in the same
   pull request. 2.0 reads the app's ID nowhere else, and the config check
   reads no secret, so it cannot show this change. On a host whose app was
   made with `industry github setup` before the setting was merged, 1.0.x
   says the ID: `sudo industry github check` prints `INDUSTRY_GITHUB_APP_ID
   stands in until industry.toml has [github] app_id: add [github] app_id =
   <ID> in a pull request`. The new release's settings check stops the
   upgrade, with nothing changed, while `industry.env` holds the secret and
   `industry.toml` has no `[github]`. 1.0.x runs that check quietly, so it
   prints only `<tag> refuses the settings in <dir>; nothing was changed`.
   On a host whose `industry.toml` has no `[github]`, that line means the
   `[github] app_id` pull request is still missing. On a host with it, the
   same line means a factory's tehas is still below v2.0.0-alpha.1 (steps
   3 and 4); the config check names it. An upgrade run by 2.0 or later
   says each line the new release's check refused for.

3. **Move each factory to tehas 1.4.x, under industry 1.0.x.** tehas
   updates to 2.0 from 1.4.x only. For each factory whose tag is below
   v1.4.0, on the host that still runs industry 1.0.x:

   ```
   sudo industry factory upgrade <factory> --tag v1.4.1
   ```

   It bumps the factory's `factory.toml`. Commit the bump to the settings
   repository, as for any factory upgrade.

4. **Move each factory to tehas v2.0.0-alpha.1, still under industry
   1.0.x.** Industry 2.0 refuses a factory below v2.0.0-alpha.1, so the
   factories move first, while 1.0.x, which takes any tag from v1.0.0,
   still runs the host. For each factory:

   ```
   sudo industry factory upgrade <factory> --tag v2.0.0-alpha.1
   ```

   tehas 1.4.x's `tehas update --to` takes a prerelease only when its tag
   is named, as here; a plain `tehas update` never picks one. Commit each
   bump to the settings repository, and run the config check again: no
   factory's tehas is below the lowest.

   **Answers are lost from the first factory upgraded here until step 5
   is done.** Industry 1.0.x's workshop and Obeya answer a question by
   ticking a box, and tehas 2.0 reads no tick: a box ticked in that window
   is lost without a word. Before this step, tell the people who answer to
   answer in words on GitHub, or with `tehas answer` on the factory, until
   the host is upgraded, or drain each factory (`tehas drain`). Run step 5
   straight after the last factory of this step. The window ends in the
   beta, where 2.0's own upgrade moves the factories.

5. **Upgrade the host.** Once the merge and the bumps have reached the
   host (`sudo systemctl start industry-pull`), run:

   ```
   sudo industry upgrade
   ```

   It reads GitHub's latest release, which is never a pre-release. For a
   pre-release, name it: `sudo industry upgrade --version
   v2.0.0-rc.1`. The upgrade runs the new release's settings check before
   it swaps anything, and stops with nothing changed when the check fails.

6. **Check.** `sudo industry doctor` is clean, and `industry status` shows
   every factory.

A cycle that runs through the upgrade has its `cycle.started` raised a
second time: industry 1.x keyed it by its issue and start, and tehas 2.0
prints its cycle id, so the start is new to 2.0. Drain the factories first
(`tehas drain`) to avoid it, or expect one repeated start per running
cycle.

## What the upgrade removes

`crates/settings/src/rewrite.rs` owns this list. The list below is what it
held when this guide was written. `cargo xtask config-check` prints each
change it makes on your own tree, so a case added later shows in your own
run even if this guide misses it.

In the settings:

- `[disk] pause_above`, `pause_undo` and `pause_free_bytes` in
  `industry.toml`. The pause step is gone. On a low disk the factory's own
  cycle stop acts.
- `[workshop] host_label` in `industry.toml` when it is `"-host"`. Every
  factory's host site is `<factory>-host.<suffix>`. Another value is
  refused, as 1.0 refuses it.

2.0 does not know the two keys above: a tree that still sets them after
the upgrade is refused at load, so take them out in the settings
repository with the rest (the config check shows each).
- `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and `TEHAS_ENERGY_SOURCE_URL` in a
  factory's `instance.env`. Energy use left tehas core in 2.0, and tehas no
  longer reads them.
- `TEHAS_WORK_DESCRIBE`, `TEHAS_WORK_FILES`, `TEHAS_WORK_ZIPS`,
  `TEHAS_WORK_COMMENTS`, `TEHAS_REVIEW`, `TEHAS_REVIEW_REPO` and
  `TEHAS_WIKI` in a factory's `instance.env`. A cycle's describe, text
  files, zips and comment links, the review loop and the product wiki left
  tehas core in 2.0, and tehas no longer reads them. `TEHAS_WORK_IMAGES`
  stays.
- `TEHAS_PROTOLAB_URL`, `TEHAS_PROTOLAB_ZIP_URL`,
  `TEHAS_PROTOLAB_ZIP_HOSTS` and `TEHAS_PROTOTYPE_FILE` in a factory's
  `instance.env`. tehas 2.0 parked the Protolab, and tehas no longer reads
  them.
- `TEHAS_OUTSOURCE`, `TEHAS_OUTSOURCE_TIMEOUT`, `TEHAS_OUTSOURCE_GRACE`,
  `TEHAS_OUTSOURCE_RETRIES`, `TEHAS_OUTSOURCE_REST`,
  `TEHAS_OUTSOURCE_REPOS`, `TEHAS_OUTSOURCE_CONTRACTORS`,
  `TEHAS_OUTSOURCE_JOIN_TTL`, `TEHAS_OUTSOURCE_PROXY_ADDR` and
  `TEHAS_OUTSOURCE_PROXY_IDLE` in a factory's `instance.env`. Outsource,
  its model proxy and its contractors left tehas core in 2.0, and tehas no
  longer reads them. No release had outsource on.
- `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and
  `TEHAS_MILLWRIGHT_MAX_RETRIES` in a factory's `instance.env`. tehas 2.0
  dropped the millwright's grant, and tehas no longer reads them.
  Industry's millwright starts an issue at most twice after a person
  approved it, a limit of its own. `TEHAS_MILLWRIGHT_APP` stays: industry
  still writes it.
- `TEHAS_SPEC_PIPE` in a factory's `instance.env`. The spec mark left
  tehas core in 2.0 (tehas#2892), and tehas drops the setting with a
  warning. `industry upgrade` removes the line and says so.
- `TEHAS_TOP` in a factory's `instance.env`. The host panel left tehas
  core in 2.0, and tehas no longer reads it. `tehas top` stays, and
  `tehas update` removes the `tehas-top.service` unit.
- The concierge's panel line. `industry concierge create` no longer prints
  a `tehas panel set` line: tehas 2.0 has no panels. Each factory the
  concierge serves shows it in its dashboard's menu instead, under
  `[concierge] label`, opening in the dock. A panel set by hand under 1.x
  is left on the host for a 2.1 plugin to migrate; nothing reads it.
- Any `TEHAS_FIXER_<name>` line in a factory's `instance.env`,
  millwright's names before the rename. Nothing reads them.
- `[mcp]` in `industry.toml`, the settings of industry's own MCP server,
  which 2.0 removes. No release started it. When its `key_env` named a
  variable other than `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, the change names
  that variable: unset it yourself.
- Every `[[app]]` in `industry.toml`, with its `schema_floor`: the apps
  of epic #415's deploy commands, which were never built. Nothing read
  them. The change names each app, and an empty `app = []` goes too. 1.0
  loaded a malformed app with a note, so each goes whatever it holds.
- `[concierge.limits] filed_per_day` in `industry.toml`. The concierge
  files no issues: the ticket wizard files them, under its own
  `[wizard.limits]`. The concierge's other limits stay.
- `[workshop] terminal_chat` in `industry.toml`, the switch of the
  terminal chat experiment (`tehas chat <n>`), which 2.0 removes. No tehas
  release has a `tehas chat` client. When it was `true`, the change names
  each factory of `[workshop]`. The ticket page keeps each person's chat.
- `[workshop] retract_links` in a factory's `factory.toml`. The workshop
  always retracts a "blocked by" link its app wrote that no blocked marker
  names any more. On a factory that held it `false` it now does so too, and
  the change names that factory. A person's link still stands; to keep one
  the app wrote, add it again yourself.

In the concierge's store, the first time the 2.0 concierge starts or
`industry concierge status` reads it, not at `industry upgrade`:

- The draft cards of chats 1.0.x kept. The concierge files no issues and
  2.0 has no card for a draft, so each becomes a line the concierge said,
  in the same place in its chat: "I drafted this issue:", then the draft's
  title and body, and "It was filed as" with the issue's address when it
  was filed. No text of a chat is removed. The store is marked as 2.0's,
  so the move is made once.

The app's ID, from the secrets into the settings, only when 2.0 or later
runs `industry upgrade`. The jump from 1.0.x is run by the 1.0.x program,
which makes neither change: a host without `[github]` is refused until
`[github] app_id` is merged (step 2), and a host with it keeps the secret
in every layer. 2.0 does not read it. The next upgrade unsets it, or unset
it yourself: `sudo industry secrets unset INDUSTRY_GITHUB_APP_ID`, and with
`--factory <name>` for millwright's, the concierge's or a factory's layer.

- `INDUSTRY_GITHUB_APP_ID`, which 1.0 read while `industry.toml` had no
  `[github]`. With `[github] app_id` set, 1.0 acted as the setting, so it
  stays; a layer whose secret held another value, or no app ID, says so as
  the secret is unset. Without `[github]`, the shared layer's value goes
  into `[github] app_id` in the host's checkout, said as a change to make in
  the settings repository too. The upgrade stops with nothing changed when
  that value is no app ID, when only millwright's, the concierge's or a
  factory's layer holds the secret, or when one of them holds another
  value: 1.0 acted as that layer's value for its part, and 2.0 acts as one
  app. Unset the wrong one, or add `[github] app_id` yourself, and run the
  upgrade again. Then the secret is unset from every layer below.

In the secrets, each from industry's own layer, millwright's, the
concierge's and each factory's, and from the own layer of each app while
`industry.toml` still holds `[[app]]`, wherever it is set:

- `INDUSTRY_GITHUB_APP_ID`, once its value is in `[github] app_id`, when
  2.0 or later runs the upgrade (above).

- `GH_CYCLE_TOKEN`. tehas no longer takes it. An older industry put it in
  a factory's layer.
- Every `INDUSTRY_FOREMAN_<name>` and `INDUSTRY_CHAT_<name>` secret, the
  workshop's names before the renames.
- The secrets of the per-role apps before the one app in `[github]`:
  `INDUSTRY_GITHUB_APP_INSTALLATION`, `INDUSTRY_WORKSHOP_APP_KEY`,
  `INDUSTRY_WORKSHOP_CLIENT_ID`, `INDUSTRY_WORKSHOP_CLIENT_SECRET`,
  `INDUSTRY_CONCIERGE_APP_KEY` and `INDUSTRY_OAUTH_CLIENT_SECRET`.
- `INDUSTRY_MILLWRIGHT_TOKEN`. Industry acts as the app, never as a user.
- `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, the caller key of industry's own MCP
  server.
- `INDUSTRY_DEPLOY_TOKEN`, an app's deploy token, from industry's own
  layers and each factory's. 1.0 asked for it in the app's own layer
  (`industry secrets set INDUSTRY_DEPLOY_TOKEN --factory <app>`), which
  the upgrade finds only by the app's name in `[[app]]`. Step 2 merges
  `[[app]]` away first, so the upgrade does not read that layer: unset the
  token yourself. The config check's `changed` line for each app names the
  command: `sudo industry secrets unset INDUSTRY_DEPLOY_TOKEN --factory
  <app>`.

Each one is said as it goes. 2.0 reads none of them.

The upgrade from 1.0.x is run by the 1.0.x program, which does not remove
them. 2.0's own `industry upgrade` removes what is left the next time it
runs. To remove them at once, unset them yourself, before or after the
upgrade:

```
sudo industry secrets list
sudo industry secrets unset GH_CYCLE_TOKEN INDUSTRY_MILLWRIGHT_TOKEN
sudo industry secrets unset INDUSTRY_CHAT_APP_KEY --factory acme-web
```

`secrets unset` refuses a name the layer does not hold, so name only what
`secrets list` shows.

## Going back

To go back, `sudo industry upgrade --force --version <a 1.0.x tag>`. 2.0
moves to no release older than v1.0.0. The settings in the 2.0 form load
in 1.0.x, so nothing else needs to change. The concierge's store opens in
1.0.x too: a draft that 2.0 made a line stays a line.
