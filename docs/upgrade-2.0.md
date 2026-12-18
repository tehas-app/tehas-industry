# Upgrading a host to industry 2.0

Industry 2.0 upgrades from 1.0.x only, and a host takes industry v1.0.1
first (step 0). Industry 2.0 manages tehas 2.0 factories, and the
two upgrade together (plan `docs/plans/2026-11-22-clean-house.md`, "The
owner's rule").

A 1.0.x configuration never fails to load in 2.0. It either loads as it is,
or `industry upgrade` rewrites it to the 2.0 form and says what changed.
2.0 then reads only the new form. Make the same change in the settings
repository first, so the host's checkout and the repository stay the same.
A setting 1.0 accepted and 2.0 removes is the exception: it stays where it
is, and 2.0 loads it with a note and reads nothing of it, through 2.x ("What
2.0 ignores").

One exception, the owner's call: tehas's repository was renamed, and 2.0
refuses an `industry.toml` whose `[backend] release_repo` is tehas's old
name. Change the line, or drop it, since the new name is the default:

```
release_repo = "tehas-app/tehas-factory"  # was "tehas-app/tehas"
```

The config check shows the old name as a `fail` line. Other settings that
name the old repository still load, each with a note: a factory's
`TEHAS_REPO` (the factory whose own project is tehas), `[backend]
platform` and `[[skills]] repo`. A
`[concierge.factory.*] repo` gives no note: 2.0 ignores `[concierge]`
whole. GitHub redirects the old name only until it is used again, so change
those too. 1.0.x reads the new name, so make every change
in the settings repository before the upgrade.

## The order

0. **Upgrade the host to industry v1.0.1 first.** A 1.0.0 host's upgrade to
   this release fails at the install and rolls back. This release no longer
   ships `industry-concierge` or `industry-patrol`, and 1.0.0's `industry
   upgrade` and `industry bootstrap` install every program 1.0.0's release
   named. 1.0.1's leave the programs the new release lacks, as they are
   (#1750, on `release/1.0.x`): 2.0's `workshop create` then takes
   `industry-patrol` away ("What the upgrade removes"), and `industry init
   --units-only` takes `industry-concierge` away ("The concierge's
   leftovers"). v2.0.0-alpha.1 still shipped both, so a 1.0.0 host could take
   alpha.1. `industry factory upgrade --tag` is the same in 1.0.0 and 1.0.1,
   so the steps below are the same on either. Bootstrap a 2.0 host from a
   laptop whose `industry` is 2.0 or 1.0.1, and install one with 2.0's own
   `deploy/install`.

1. **Check the settings.** From a checkout of industry at the 2.0 tag, run
   the config check on a checkout of the settings repository:

   ```
   cargo xtask config-check --settings <path>
   ```

   It copies each instance's files to a scratch folder, rewrites the copy
   as `industry upgrade` does, and loads it as 2.0. The checkout is only
   read. For each instance it prints a `changed <instance>: <what>` line
   for each change the rewrite makes, and a `note <instance>: <note>` line
   for each note of the load, a setting 2.0 ignores among them. A note
   fails nothing. Then it prints `pass
   <instance>/<factory>` for each factory it loaded and `pass <instance>`,
   or `fail <instance>: <reason>`. It exits 1 on any failure. A factory
   whose tehas tag is below v2.0.0-rc.1, the lowest industry 2.0
   manages, fails its instance with `factory <f>'s tehas <tag> is below
   the lowest industry 2.0 manages, v2.0.0-rc.1`. Steps 6 and 7 clear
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
   the 2.0 form too, so the hosts on 1.0.x keep running. The `changed`
   lines left are the drop of every `TEHAS_FIXER_<name>` line from a
   factory's `instance.env`. Merge those here, before step 3: 1.0.x reads
   nothing of them. tehas 2.0 refuses them, and in this order the
   factories reach tehas 2.0 under industry 1.0.x, which rewrites nothing.
   Run the check again: no `changed` line is left. Fix a
   `fail` line before you go on. A `note` line of a setting 2.0 ignores may
   stay ("What 2.0 ignores").

   When `industry.toml` has no `[adapter]`, add `[adapter] app_id` in the same
   pull request. 2.0 reads the app's ID nowhere else, and the config check
   reads no secret, so it cannot show this change. On a host whose app was
   made with `industry adapter setup` before the setting was merged, 1.0.x
   says the ID: `sudo industry adapter check` prints `INDUSTRY_GITHUB_APP_ID
   stands in until industry.toml has [adapter] app_id: add [adapter] app_id =
   <ID> in a pull request`. The new release's settings check stops the
   upgrade, with nothing changed, while `industry.env` holds the secret and
   `industry.toml` has no `[adapter]`. 1.0.x runs that check quietly, so it
   prints only `<tag> refuses the settings in <dir>; nothing was changed`.
   On a host whose `industry.toml` has no `[adapter]`, that line means the
   `[adapter] app_id` pull request is still missing. On a host with it, the
   same line means a factory's tehas is still below v2.0.0-alpha.1 (steps
   6 and 7); the config check names it. An upgrade run by 2.0 or later
   says each line the new release's check refused for.

   In the same settings change that takes the host to industry 2.0, set
   `[obeya.release] tag` to the Obeya release this industry names, and no
   sooner: it is `industry::COMPATIBLE_OBEYA`, the one const beside the
   version code, and the deploy manual's Obeya section shows it as the
   example tag (deploy/README.md). `industry obeya create`, which the host's
   upgrade runs, installs that release in that deploy, and the room changes
   once; any other tag stops it with 78, naming the release to set. The
   floor is `v1.0.0-alpha.1`: the new release's settings check refuses a
   lower tag with 78, naming the fix. Obeya 0.6.x sends an answer press
   industry 2.0 does not read, and was never tested against its answer
   routes.

3. **Stop the workshop, inside its container.**

   ```
   sudo incus exec workshop -- systemctl stop industry-workshop.service
   ```

   The workshop and Obeya answer a question by ticking a box, and tehas
   2.0 reads no tick of before 2.0. With the workshop stopped, a press in
   the window gets an error, not a silent "answered": it fails loudly.
   Obeya's press goes to the workshop's routes, so stopping the workshop
   stops it too. `industry-workshop-relay.service` and
   `industry-workshop-pull.timer` take no answer and can stay.

4. **Turn the loop and the millwright off, and keep them off.**

   ```
   sudo systemctl disable --now industry-loop.service industry-millwright.timer
   ```

   Disable, do not just stop: 1.0.x's `industry upgrade` try-restarts an
   enabled unit that is not running, so a unit that is only stopped fails
   its check and the upgrade rolls back. The millwright would read tehas
   2.0's parks with 1.x rules, and its starts only queue up behind the
   drains. Nothing is lost while it is off: people's words stay on
   GitHub, and it reads them on its next run. The gateway and
   `industry-pull.timer` stay up: a cycle that is still running calls its
   models through the gateway, and the bumps of steps 6 and 7 reach the
   host through the pull.

5. **Drain each factory by hand, first.**

   ```
   sudo industry factory drain <factory> --reason "2.0 upgrade"
   ```

   The loop is off, so drain by hand. Name no `--repo`: through the host
   it is the host user's own drain, and its hold note names the person. `factory upgrade` ends with an
   undrain that clears the limit it set, so a factory drained only by it
   would run the window with no limit. A drain a person holds stays held
   through the move, and step 11 clears it. A drain waits its running
   cycles out; it never stops one. A drain that does not finish in its 30
   minutes stays, with no cycle stopped: rerun it later.

6. **Move each factory to tehas 1.4.x, under industry 1.0.x.** tehas
   updates to 2.0 from 1.4.x only. For each factory whose tag is below
   v1.4.0, on the host that still runs industry 1.0.x:

   ```
   sudo industry factory upgrade <factory> --tag v1.4.1
   ```

   This needs neither the loop nor the workshop: it reads the settings
   and the secrets, and reaches the factory through Incus. It bumps the
   factory's `factory.toml`. Commit the bump to the settings repository,
   as for any factory upgrade. Each run ends "it was drained before, so
   it stays drained".

7. **Move each factory to the tehas 2.0 tag its settings pin names,
   still under industry 1.0.x.** Industry 2.0 refuses a factory below
   v2.0.0-rc.1 — that tag is the floor, and the settings' pin may
   name a higher 2.0 tag: target what the pin names. The factories move
   first, while 1.0.x, which takes any tag from v1.0.0, still runs the
   host. For each factory:

   ```
   sudo industry factory upgrade <factory> --tag <the pinned 2.0 tag>
   ```

   tehas 1.4.x's `tehas update --to` takes a prerelease only when its tag
   is named, as here; a plain `tehas update` never picks one. Commit each
   bump to the settings repository, and run the config check again: no
   factory's tehas is below the lowest.

   **From here on, answers go in words.** The workshop and Obeya are
   stopped, so a press in the window gets an error, not a silent
   "answered". But a box ticked by hand on GitHub is still lost: tehas 2.0
   reads no tick of before 2.0. Tell the people who answer to answer in
   words on GitHub, or with `tehas answer` on the factory, until the host
   is upgraded. Words wait behind the drain, and the millwright reads
   them on its next run. Do steps 8 to 10 in one sitting: the shorter the
   window between the last factory's move and the host's upgrade, the
   better.

8. **Bring the merge and the bumps to the host.**

   ```
   sudo systemctl start industry-pull
   ```

9. **Check each machine reports its tag.** Run `sudo industry factory
   upgrade <factory>` again, with no `--tag`: it must report the factory
   as already at the tag of step 7. Without `--tag`, 1.0.1 moves a
   factory that is behind: if this run starts a move, that factory was
   behind, so finish step 7 for it and check again. Do not go on while
   one is short: 2.0 cannot finish it.

10. **Upgrade the host.** On a host that runs the concierge, stop and
    delete its container first. 2.0 has no concierge and looks after no
    such container:

    ```
    sudo incus stop concierge
    sudo incus delete concierge
    ```

    While a container named `concierge` is there, 2.0's `industry upgrade`
    changes nothing and exits 78, and 2.0's settings check, run as root on
    the host, refuses with a line that says so. The upgrade from 1.0.x asks
    that check, so 1.0.x prints `<tag> refuses the settings in <dir>;
    nothing was changed`. The first `industry init --units-only` of a
    release that no longer carries `industry-concierge` takes away
    `/usr/local/bin/industry-concierge` and its `.prev`. Every upgrade runs
    it. Then run:

    ```
    sudo industry upgrade
    ```

    It reads the release that `latest` names, which is never a
    pre-release. For a pre-release, name its tag: `sudo industry upgrade
    --version <tag>`. The upgrade runs the new release's settings check before
    it swaps anything, and stops with nothing changed when the check
    fails. It enables and starts the loop and the millwright timer of
    step 4, and restarts the workshop of step 3.

11. **Check.** `sudo industry doctor` is clean, and `industry status`
    shows every factory. Then `sudo industry factory undrain <factory>`
    for each factory, with 2.0: it clears the drain and the hold note of
    step 5, written under 1.0.x. If the workshop is still down, start it:
    `sudo incus exec workshop -- systemctl start
    industry-workshop.service`, or `sudo industry workshop create`.
    Then, once no factory will go back to tehas 1.x, remove `TEHAS_TOP`,
    `TEHAS_SPEC_PIPE`, `TEHAS_WIKI` and `TEHAS_REVIEW` from each
    factory's `instance.env` in the settings checkout. Industry keeps them
    through the upgrade, because tehas 1.x still reads them (#1772), and
    tehas 2.0 warns about each one on every command until they go (#1857).

If a step fails, fix the cause and rerun that step: every step is its own
command, safe to rerun, and the state is visible in `systemctl
is-enabled` for the two units, in the drains of `industry status`, and in
the tags of each `factory.toml`. Keep steps 3 to 5 in force while any
factory runs tehas 2.0: do not bring the loop, the workshop or the
millwright back under 1.0.x then. If the host is already on 2.0 and one
factory is still short, go back with `sudo industry upgrade --version
v1.0.1 --force`, finish that factory under 1.0.x, and go up again.

A cycle that runs through the upgrade has its `cycle.started` raised a
second time: industry 1.x keyed it by its issue and start, and tehas 2.0
prints its cycle id, so the start is new to 2.0. Step 5 drains the
factories first, which avoids it.

## What the upgrade removes

`crates/settings/src/rewrite.rs` owns this list. The list below is what it
held when this guide was written. `cargo xtask config-check` prints each
change it makes on your own tree, so a case added later shows in your own
run even if this guide misses it.

In the settings:

- Any `TEHAS_FIXER_<name>` line in a factory's `instance.env`,
  millwright's names before the rename. Nothing reads them, and tehas 2.0
  refuses them.
- Nothing of the 1.x concierge. 2.0 has no concierge: see "The
  concierge's leftovers" below.

The app's ID, from the secrets into the settings, only when 2.0 or later
runs `industry upgrade`. The jump from 1.0.x is run by the 1.0.x program,
which makes neither change: a host without `[adapter]` is refused until
`[adapter] app_id` is merged (step 2), and a host with it keeps the secret
in every layer. 2.0 does not read it. The next upgrade unsets it, or unset
it yourself: `sudo industry secrets unset INDUSTRY_GITHUB_APP_ID`, and with
`--factory <name>` for millwright's, the 1.x concierge's or a factory's
layer.

- `INDUSTRY_GITHUB_APP_ID`, which 1.0 read while `industry.toml` had no
  `[adapter]`. With `[adapter] app_id` set, 1.0 acted as the setting, so it
  stays; a layer whose secret held another value, or no app ID, says so as
  the secret is unset. Without `[adapter]`, the shared layer's value goes
  into `[adapter] app_id` in the host's checkout, said as a change to make in
  the settings repository too. The upgrade stops with nothing changed when
  that value is no app ID, when only millwright's, the 1.x concierge's or
  a factory's layer holds the secret, or when one of them holds another
  value: 1.0 acted as that layer's value for its part, and 2.0 acts as one
  app. Unset the wrong one, or add `[adapter] app_id` yourself, and run the
  upgrade again. Then the secret is unset from every layer below.

In the secrets, each from industry's own layer, millwright's, the 1.x
concierge's and each factory's, and from the own layer of each app while
`industry.toml` still holds `[[app]]`, wherever it is set:

- `INDUSTRY_GITHUB_APP_ID`, once its value is in `[adapter] app_id`, when
  2.0 or later runs the upgrade (above).

- `GH_CYCLE_TOKEN`. tehas no longer takes it. An older industry put it in
  a factory's layer.
- Every `INDUSTRY_FOREMAN_<name>` and `INDUSTRY_CHAT_<name>` secret, the
  workshop's names before the renames.
- The secrets of the per-role apps before the one app in `[adapter]`:
  `INDUSTRY_GITHUB_APP_INSTALLATION`, `INDUSTRY_WORKSHOP_APP_KEY`,
  `INDUSTRY_WORKSHOP_CLIENT_ID`, `INDUSTRY_WORKSHOP_CLIENT_SECRET`,
  `INDUSTRY_CONCIERGE_APP_KEY` and `INDUSTRY_OAUTH_CLIENT_SECRET`.
- `INDUSTRY_MILLWRIGHT_TOKEN`. Industry acts as the app, never as a user.
- `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, the caller key of industry's own MCP
  server.
- `INDUSTRY_GATEWAY_KEY_CONCIERGE` and every
  `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>`, the concierge's keys.
- `INDUSTRY_DEPLOY_TOKEN`, an app's deploy token, from industry's own
  layers and each factory's. 1.0 asked for it in the app's own layer
  (`industry secrets set INDUSTRY_DEPLOY_TOKEN --factory <app>`), which
  the upgrade finds only by the app's name in `[[app]]`, so it reads that
  layer on every upgrade while `[[app]]` stays. Once you take `[[app]]`
  out, unset a token left there yourself: `sudo industry secrets unset
  INDUSTRY_DEPLOY_TOKEN --factory <app>`.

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

The night guard's patrol. 2.0 ships no `industry-patrol`, and no patrol
runs until tehas-plugin-guard's dependency advisories in 2.1. `workshop
create`, which the upgrade runs, no longer pushes `industry-patrol` into
the workshop's container or makes its scan user, folder and sudoers rule,
and it removes what 1.x left:

- In the workshop's container, after the workshop restarts:
  `/usr/local/bin/industry-patrol`, its sudoers rule
  `/etc/sudoers.d/industry-patrol` and the `.industry-patrol.new` a run
  left beside it, its folder `/var/lib/industry-patrol`, the patrol's
  token directory `/var/lib/industry-workshop/patrol-gh`, and the
  `patrol-scan` user with its home `/var/lib/patrol-scan` and its group.
  Each is taken away only where it is there.
- On the host, `/usr/local/bin/industry-patrol` and the
  `industry-patrol.prev` an upgrade kept beside it.

A host without the workshop runs no `workshop create`, so its copies stay
until you remove them: `sudo rm -f /usr/local/bin/industry-patrol
/usr/local/bin/industry-patrol.prev`. The millwright's memory keeps its 1.x
patrol rows, and nothing writes new ones.

### What 2.0 ignores

A setting 1.0 accepted and 2.0 removes still loads, through 2.x (the
owner, 2026-11-25). Every command that loads the settings says it is
ignored, `industry settings check` and the config check included, and
nothing in it is read or checked, so a value 1.0 refused loads too.
`industry upgrade` leaves it where it is. Each note ends "take it out of
the settings repository once no host that shares it runs industry 1.0.x":
take them out once no host that shares the repository runs industry
1.0.x. Each key, with what its note says after `industry.toml: ` or
`factories/<name>/factory.toml: `:

- `[mcp]` in `industry.toml`, the settings of industry's own MCP server:
  "[mcp] is ignored, since 2.0 has no MCP server of industry's own". When
  its `key_env` named a variable other than
  `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, unset that one by hand, as the note
  says: `sudo industry secrets unset <name>`.
- `[[app]]` in `industry.toml`, and an empty `app = []`: "[[app]] is
  ignored, since industry deploys no apps", once however many apps it
  holds.
- `[engineer]` and `[engineer.limits]` in `industry.toml`, the industrial
  engineer's cycle scoring: "[engineer] is ignored, since 2.0 scores no
  cycles", once for the table and its limits. `industry engineer scores`
  and `industry status --engineer` went with it and exit 64, so take them
  out of any script. The `industry-engineer` program was in no release,
  so nothing on a host runs it, and an `INDUSTRY_ENGINEER_GATEWAY_KEY`
  left in a layer does nothing.
- `[disk] pause_above`, `pause_undo` and `pause_free_bytes` in
  `industry.toml`: "[disk] pause_above is ignored, since 2.0 has no pause
  step and on a low disk the factory's own cycle stop acts", one for each
  key.
- `[workshop] host_label` in `industry.toml`, whatever its value: "[workshop]
  host_label is ignored, since every factory's host site is
  <factory>-host.<suffix>".
- `[workshop] terminal_chat` in `industry.toml`: "[workshop] terminal_chat
  is ignored, since 2.0 has no terminal chat; where it was true, no
  terminal signs in to a factory's site any more". The ticket page keeps
  each person's chat.
- `[patrol]` in `industry.toml` (`targets`, `toolchain`) and in a
  factory's `factory.toml` (`product`), the night guard's: "[patrol] is
  ignored, since 2.0 has no patrol", once for each file that holds it.
  Nothing in it is checked, so a malformed one loads too.
- `[concierge]` in `industry.toml`, the whole table with
  `[concierge.limits]` and `[concierge.factory.<project>]`: "[concierge] is
  ignored, since 2.0 has no concierge", once however much it holds, a
  malformed one too.
- `[workshop] retract_links` in a factory's `factory.toml`: "[workshop]
  retract_links is ignored, since the workshop always retracts a "blocked
  by" link its app wrote that no blocked marker names; where it was false,
  those links are now retracted", one for each factory that holds it. The
  note cannot say which factory held it `false`, since the load reads no
  value: check that in the settings repository. A person's link still
  stands; to keep one the app wrote, add it again yourself.

A line of a factory's `instance.env` that tehas 2.0 loads with a warning
stays too, since tehas 1.x still reads it: tehas warns of it, not
industry.

- `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and `TEHAS_ENERGY_SOURCE_URL`. Energy
  use left tehas core in 2.0.
- `TEHAS_WORK_DESCRIBE`, `TEHAS_WORK_FILES`, `TEHAS_WORK_ZIPS`,
  `TEHAS_WORK_COMMENTS`, `TEHAS_REVIEW`, `TEHAS_REVIEW_REPO` and
  `TEHAS_WIKI`. A cycle's describe, text files, zips and comment links, the
  review loop and the product wiki left tehas core in 2.0.
  `TEHAS_WORK_IMAGES` stays.
- `TEHAS_PROTOLAB_URL`, `TEHAS_PROTOLAB_ZIP_URL`,
  `TEHAS_PROTOLAB_ZIP_HOSTS` and `TEHAS_PROTOTYPE_FILE`. tehas 2.0 parked
  the Protolab.
- `TEHAS_OUTSOURCE`, `TEHAS_OUTSOURCE_TIMEOUT`, `TEHAS_OUTSOURCE_GRACE`,
  `TEHAS_OUTSOURCE_RETRIES`, `TEHAS_OUTSOURCE_REST`,
  `TEHAS_OUTSOURCE_REPOS`, `TEHAS_OUTSOURCE_CONTRACTORS`,
  `TEHAS_OUTSOURCE_JOIN_TTL`, `TEHAS_OUTSOURCE_PROXY_ADDR` and
  `TEHAS_OUTSOURCE_PROXY_IDLE`. Outsource, its model proxy and its
  contractors left tehas core in 2.0. No release had outsource on.
- `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and
  `TEHAS_MILLWRIGHT_MAX_RETRIES`. tehas 2.0 dropped the millwright's grant;
  a 1.x factory still reads them. Industry's millwright starts an issue at
  most twice after a person approved it, a limit of its own.
  `TEHAS_MILLWRIGHT_APP` stays: industry still writes it.
- `TEHAS_SPEC_PIPE`. The spec mark left tehas core in 2.0 (tehas#2892).
- `TEHAS_TOP`. The host panel left tehas core in 2.0. `tehas top` stays,
  and `tehas update` removes the `tehas-top.service` unit.

### The concierge's leftovers

2.0 has no concierge (`docs/contract.md`, "The concierge is gone"). What a
1.x concierge left goes as follows:

- The `concierge` Incus container: stop and delete it before the upgrade
  (step 5). 2.0's `industry upgrade` exits 78 while it is there.
- `/usr/local/bin/industry-concierge` and its `.prev`: the first `industry
  init --units-only` of 2.0 takes both away. Every upgrade runs it.
- The `concierge.<suffix>` site: it goes at the next names apply, `sudo
  industry init`, and no other site imports its guard any more.
- `INDUSTRY_GATEWAY_KEY_CONCIERGE` and each
  `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>`: 2.0's `industry upgrade` unsets
  them, from every layer, the 1.x concierge's `concierge.env` among them.
  Or unset them yourself: `sudo industry secrets unset
  INDUSTRY_GATEWAY_KEY_CONCIERGE`, and `--factory concierge` for that
  layer, which `secrets unset` still takes.
- `TEHAS_MCP_DASHBOARD_KEYS` in each factory's env: the factory's next
  `industry factory upgrade` writes the env without it.
- The `concierge` label on the repositories it served: remove it by hand
  on GitHub if you want it gone. Nothing reads it.
- `[concierge]` in the settings repository: take it out once no host that
  shares it runs 1.0.x ("What 2.0 ignores").

## Going back

To go back, `sudo industry upgrade --version <a 1.0.x tag> --force`,
where that tag is `v1.0.1`: 2.0 moves to no release older than v1.0.0.
The settings in the 2.0 form load in 1.0.x, so nothing else needs to
change. A 1.0.x concierge does not come back by itself: once 2.0's
upgrade has unset its keys and its container is gone, it needs `sudo
industry init` and `sudo industry concierge create` again.
