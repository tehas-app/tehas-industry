# Upgrading a host to industry 1.0

Industry 1.0 upgrades from 0.37.x only, the host and its settings tree both
(plan `docs/plans/2026-11-19-v1.0.0.md`, Decisions). It refuses names that
0.37.x still read with a warning, and a stricter secrets file. Run this
checklist on the host while it still runs 0.37.x, and fix what it finds
there. Each refused name stops a 1.0 command with 78 and a message that
names the fix, so nothing here is silent if it is missed, but a host that
is clean first is upgraded in one run.

0.37.x warns of every old name below. The warnings on any command, and
`industry settings check`, list what is left.

## Before the upgrade

1. **The newest 0.37.x.** `industry version` says 0.37.x. Move to the newest
   0.37.x release first with `sudo industry upgrade`. To reach a pre-release
   of 1.0, the host needs a 0.37.x that reads `-beta.N` tags (#1456).

2. **No `[foreman]`.** No `[foreman]` table in `industry.toml` or in any
   `factories/<project>/factory.toml`. Rename it `[workshop]`, and
   `[foreman.senders.<name>]` to `[workshop.senders.<name>]`, in a pull
   request on the settings.

3. **No `INDUSTRY_FOREMAN_*` secret.** `sudo industry secrets list` shows
   none. For each one, set the value under `INDUSTRY_WORKSHOP_<rest>`, then
   take the old one out:

   ```
   sudo industry secrets set INDUSTRY_WORKSHOP_<rest>   (the value on stdin)
   sudo industry secrets unset INDUSTRY_FOREMAN_<rest>
   ```

   The app key and the sign-in client go one step further, to the app's
   names (item 5).

4. **None of the per-role app settings.** Industry acts as the one app of
   `[github]`. These are refused in 1.0:

   - in `industry.toml`: `app_id`, `installation` and `login` under
     `[workshop]` and `[concierge]`, `login` under `[millwright]`, and
     `client_id` under `[front]`;
   - in a factory's `instance.env`: `TEHAS_GITHUB_APP_INSTALLATION`,
     `TEHAS_BOT_LOGIN` and `TEHAS_MILLWRIGHT_LOGIN`;
   - in the secrets: `INDUSTRY_GITHUB_APP_INSTALLATION`,
     `INDUSTRY_CONCIERGE_APP_KEY` and `INDUSTRY_OAUTH_CLIENT_SECRET`.

   Take the settings out in a pull request, and the secrets with `sudo
   industry secrets unset`. `GH_CYCLE_TOKEN` and `INDUSTRY_GITHUB_APP_ID`
   are still only warned of in 1.0.

5. **The app's own secret names.** `INDUSTRY_GITHUB_APP_KEY`,
   `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` are set.
   A host that holds only `INDUSTRY_WORKSHOP_APP_KEY`,
   `INDUSTRY_WORKSHOP_CLIENT_ID` or `INDUSTRY_WORKSHOP_CLIENT_SECRET` is
   refused by 1.0: set each `INDUSTRY_GITHUB_*` name first, with the same
   value, then unset the `INDUSTRY_WORKSHOP_*` one. In that order: 0.37.x
   reads the old name only while the new one is missing.

6. **`host_label`.** If `[workshop]` sets `host_label`, it is exactly
   `"-host"`. Every factory's host site is `<factory>-host.<suffix>` in
   1.0 (#1401). 1.0 accepts `host_label = "-host"` with a note, and any
   other value is refused. Keep the key while any host may still run
   0.37.x, which needs it when `url` is set. Take it out once every host
   runs 1.0: 1.1 refuses it.

7. **The settings check.** Run the 1.0 release's own check against the
   host's settings and secrets, as root, before the upgrade:

   ```
   sudo industry settings check --repo <settings checkout>
   sudo industry settings check --repo <settings checkout> --secrets <secrets directory>
   ```

   The `--secrets` form (#1458) reads industry's own layer and each
   factory's `<project>.env`, and lists every line the 1.0 grammar refuses,
   not only the first. 0.37.x's program does not have it. Run it from the
   1.0 release unpacked in a directory of its own, after checking the
   tarball's hash and signature as `industry upgrade` does, or let `sudo
   industry upgrade` run it: the upgrade runs the new release's check before
   it swaps anything, and stops with nothing changed when the check fails.
   `sudo industry init --dump` names the settings checkout.

8. **Hand-kept secrets.** A secrets file written only by `industry secrets
   set` is inside the grammar. Check any file kept by hand, and any directory
   passed with `--secrets`, against it (`docs/specs/2026-10-23-install.md`,
   "The secrets file's grammar"): a line is blank, a comment, or
   `[export ]NAME=value [# comment]`. The value is a bare word with no
   character the shell treats specially, `'...'`, or `"..."` with no `\`,
   `$` or backquote inside. No carriage return or other control character.
   Step 7's `--secrets` check finds what is outside it.

9. **No workshop container under an old name.** `incus list` shows the
   workshop's container as `workshop`, and no `foreman` or `millwright`
   container. 0.37.x renamed it. 1.0 no longer renames one, and refuses a
   host where a container under an old name is there.

## The upgrade

10. **A final release:** `sudo industry upgrade`. It reads GitHub's latest
    release, which is never a pre-release.

    **A pre-release** (`vX.Y.Z-beta.N` or `vX.Y.Z-rc.N`): name it,

    ```
    sudo industry upgrade --version v1.0.0-beta.1
    ```

    A plain `sudo industry upgrade` never moves a host to a pre-release, and
    never moves it off one to an older final release without `--force`.

## After the upgrade

11. **The concierge.** On a host with `[concierge]`, run `sudo industry
    concierge create` again (#1459). The concierge now trusts the address
    header only from the proxy its `config.json` names, and only `concierge
    create` writes that. Until it runs again, every visitor through Caddy
    counts as one address.

12. **`[workshop] milestones`** (#1479), in a factory's `factory.toml`:
    `"industry"`, `"hand"` or `"none"`, by default industry's when the
    tickets are managed and none when they are kept by labels. Set it after
    the upgrade, as 0.37.x refuses the key.

13. **`[workshop] retract_links`** (#1490), in a factory's `factory.toml`:
    true by default, and 1.0 retracts a "blocked by" link the App wrote that
    no blocked marker names any more. To hold that off, set it `false`
    after the upgrade, as 0.37.x refuses the key.

14. **The check.** `sudo industry doctor` is clean, and `industry status`
    shows every factory.

To go back, `sudo industry upgrade --force --version <a 0.37.x tag>`. 1.0
moves to no release older than v0.37.0. Keep the settings readable by both
releases until every host runs 1.0: that is why `host_label` stays in item
6.
