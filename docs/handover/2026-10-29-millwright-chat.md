# Handover, 2026-10-29: the first millwright chat

For the owner. The steps, in order, from where things stand today to a
working chat for the operator's first factory. Each step is one command or
one click, with what to check after it. Do not go on past a check that fails.

Read with the spec, `docs/specs/2026-10-29-millwright-chat.md`, "First
deployment", and `deploy/README.md`, "The chat". `<project>` is the
factory's name, `<PROJECT>` the same name in capitals with `-` as `_`, and
`<domain>` the zone the factories' names are in.

## Where things stand

- **This repository.** The chat's crates (`crates/queue`, `crates/chat`,
  `crates/mcp`) and the gate are on main. `industry chat create`, and `init`
  asking for the chat's secrets, are in the open pull request "industry chat
  create: the millwright container". No industry release carries the chat
  yet.
- **tehas.** The chat reads a factory through its MCP server. The live watch
  needs `factory_events`, which is not released: the epic tehas-app/tehas#1027,
  with #1023 (`factory_events`) first. Until it ships, the chat runs with
  passes only: every `pass_minutes` it does a pass, and no events arrive
  between them.
- **The machine repository.** A draft pull request documents the chat on the
  host: its two names, its port, the names no factory may take, and why the
  names, the `/mcp` routes and the gate need nothing in that repository
  (`industry init` writes the Caddy file, not cloud-init). It changes no
  resource, so it needs no apply.
- **The settings repository.** A draft pull request adds the chat's
  settings for the first factory: `[chat]` in `industry.toml`, commented
  out; `factories/<project>/millwright.env` and `millwright.md`; and
  `TEHAS_MCP=1` and `TEHAS_MILLWRIGHT_LOGIN` in its `instance.env`. Its CI
  is red until an industry release knows `millwright.env` and
  `millwright.md`. Do not weaken the check: wait for the release.

## What must land first

These are build work, not owner steps. The owner steps below assume them.

1. The pull request "industry chat create: the millwright container" merged.
2. `industry init` writing the chat's Caddy lines: `chat.<domain>` and
   `industry.<domain>` to the `millwright` container on the port of
   `[chat] listen`, and `handle /mcp` on each `<project>.<domain>` in
   `[chat]` to the factory's port 8082
   (`crates/industry/src/host/names.rs`). Written, with `[chat]` set only.
3. `industry factory create` giving a factory in `[chat]` its MCP server:
   the key in the factory's `TEHAS_MCP_KEYS`, and `tehas-mcp.service`
   switched on (tehas `host/docs/mcp-server.md`, "Switching it on"). Not
   written yet. Until it is, the chat's MCP calls to that factory fail and
   millwright says so.
4. An industry release with all of the above. If its notes say it does not
   ship `industry-chat`, `industry-mcp` and the skills, put them on the host
   by hand as `deploy/README.md`, "The chat", step 4, says.

## The steps

### 1. Wait for tehas

1. Check that the epic tehas-app/tehas#1027 is closed and a tehas release
   carries `factory_events`.

   ```
   gh issue view 1027 -R tehas-app/tehas --json state -q .state
   ```

   Check: `CLOSED`, and the release's notes name `factory_events`. Without
   it the chat still works, with passes only: go on and come back to step
   1.2 later.

2. Move the factory's `tag` to that release, in a pull request to the
   settings repository, and merge it.

   ```
   industry factory set <project> --repo . --tag <tehas release>
   ```

   Check: the settings repository's CI is green, then the merge.

3. Upgrade the factory to the tag.

   ```
   sudo industry factory upgrade <project>
   ```

   Check: it ends with the factory undrained, and `industry status --state
   /var/lib/industry/state/loop` shows the factory not held.

### 2. Upgrade industry to the release with the chat

1. Upgrade the host.

   ```
   sudo industry upgrade --version <industry release>
   ```

   Check: `sudo industry doctor` passes. `ls -l
   /usr/local/bin/industry-chat /usr/local/bin/industry-mcp
   /usr/local/share/industry/skills` lists all three; if not, install them
   by hand (`deploy/README.md`, "The chat", step 4).

2. Re-run CI on the draft PR in the settings repository: "Re-run all jobs"
   on its failed run.

   Check: "industry's own check" passes with `[chat]` still commented out.

### 3. Make the GitHub App

1. In the operator's organisation: Settings, Developer settings, GitHub
   Apps, "New GitHub App". Permissions, as the spec's "First deployment"
   step 1 says:
   - Issues: read and write
   - Pull requests: read and write
   - Metadata: read
   - Contents: read
   - Administration: none. No webhook.

   The spec asks for Contents write on the settings repository only. A
   GitHub App has one level per permission for every repository it is
   installed on, so write there would be write on the factory's repository
   too, which the spec's "Safety" rules out. Choose read. Millwright then
   cannot push a priority pull request; it says so in the chat, and a
   person opens it. Whether to give priority pull requests a second App is
   the owner's call.

   Check: the App's page shows its slug and its App ID. Note both.

2. "Generate a private key". Keep the downloaded `.pem` off every repository.

   Check: one key is listed on the App's page.

3. "Install App" on the factory's repository, on the settings repository,
   and on the backlog repository if `MW_BACKLOG` will name one. Only those.

   Check: the installation's page lists exactly those repositories. Note the
   installation id from its URL.

### 4. Finish the draft PR in the settings repository

In the PR's branch, then push.

1. Uncomment `[chat]` in `industry.toml` and fill in `app_id`,
   `installation` and `login` (`<slug>[bot]`) from step 3.
2. Set `TEHAS_MILLWRIGHT_LOGIN=<slug>[bot]` in
   `factories/<project>/instance.env`, the same login as `[chat] login`.
3. Read `MW_TRAITS` in `factories/<project>/millwright.env`: the gate and
   shape traits there are a reading of the factory's CI, not a record.
   Correct them if they are wrong.
4. If findings should go to a backlog, set `MW_BACKLOG` to it and check the
   App is installed there (step 3.3). Otherwise leave it out.
5. Settle where `TEHAS_MCP=1` belongs. tehas reads it as a host setting in
   `~/.config/tehas/env`, while industry's check wants it in
   `instance.env`. It works from `instance.env`, since tehas sources that
   file. One of the two docs should change; until then leave it where
   the check wants it.

Check: `industry settings check --repo .` passes in the branch, and the PR's
CI is green. Then "Ready for review", review, merge.

Check after the merge: within five minutes `git -C
/var/lib/industry/settings log -1` on the host shows the merge.

### 5. Finish the draft PR in the machine repository

1. Check the PR's section against the release: the port (`[chat] listen`),
   the names, and the commands it lists. Correct what differs.
2. Mark it "Ready for review", review, merge. It changes no resource:
   no apply.

### 6. Store the secrets

1. Make the factory's MCP key, as the factory's user (the `user` in its
   `factory.toml`), on its machine:

   ```
   sudo incus exec <project> -- runuser -l <factory user> -c 'tehas mcp key' > mcp-key
   ```

   Check: `mcp-key` holds one line of at least 32 characters of
   `A-Za-z0-9_-`. It is written nowhere else: keep it off every repository
   and every log.

2. Run init. With `[chat]` in the settings it asks for the App's key and
   each chat factory's MCP key, and generates millwright's gateway key.

   ```
   sudo industry init
   ```

   Give it the App's key (the `.pem` from step 3.2, as base64: `base64 -w0
   app.pem`) for `INDUSTRY_CHAT_APP_KEY`, and the contents of `mcp-key` for
   `INDUSTRY_MCP_KEY_<PROJECT>`. Or set them yourself:

   ```
   base64 -w0 app.pem | sudo industry secrets set INDUSTRY_CHAT_APP_KEY
   sudo industry secrets set INDUSTRY_MCP_KEY_<PROJECT> < mcp-key
   ```

   Check: `sudo industry secrets list` names `INDUSTRY_CHAT_APP_KEY`,
   `INDUSTRY_MCP_KEY_<PROJECT>` and millwright's gateway key. `getent passwd
   industry-gate` shows the gate's user with `/bin/sh`.

3. Delete the local copies.

   ```
   shred -u app.pem mcp-key
   ```

   Check: `ls app.pem mcp-key` finds neither.

### 7. Bring the factory and the chat up

1. Give the factory the login and its MCP server.

   ```
   sudo industry factory create <project>
   ```

   Check: it ends without an error, and `industry status --state
   /var/lib/industry/state/loop` shows the factory not held.

2. Make the chat's container.

   ```
   sudo industry chat create
   ```

   Check: it ends without an error. `sudo incus exec millwright --
   systemctl is-active industry-chat` prints `active`.

3. Check that the container reaches the host on the Incus bridge, through
   the gate.

   ```
   sudo incus exec millwright -- runuser -u millwright -- ssh -o BatchMode=yes gate status --json
   ```

   Check: it prints the status JSON. A refusal at the network (port 22 for
   the gate, port 80 for Caddy) is `industry init`'s to fix, not the machine
   repository's.

### 8. Check it works

The spec's "First deployment", step 5.

1. Open `industry.<domain>`.

   Check: the landing page lists the factory.

2. Open `chat.<domain>`.

   Check: the factory's tab is there. With `factory_events` released and the
   factory on it (step 1), events arrive in the tab between passes. Without
   it, a pass's lines arrive every `pass_minutes`, and millwright says the
   watch is not available.

3. In the factory's tab, ask "how is epic N doing", with N an epic of the
   factory's repository.

   Check: the answer names the epic's issues and their state, from `chain`.
