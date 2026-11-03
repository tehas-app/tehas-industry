# Rename the chat process to foreman

`industry-chat` does more than chat: a millwright session per factory, the
watch, the pacer, shifts, the queue's sync, the App's token, the relay, and
two web sites. "Chat" names one of its windows. The process becomes
**foreman**: it keeps a millwright on each factory and is who people talk to.

## What changes

| Now | After |
| --- | --- |
| crate `chat`, program `industry-chat` | crate `foreman`, program `industry-foreman` |
| `industry chat create` | `industry foreman create` |
| `[chat]` in industry.toml | `[foreman]` |
| Incus container `millwright` | `foreman` |
| `/var/lib/industry-chat`, `/var/lib/industry-chat-relay` | `/var/lib/industry-foreman`, `/var/lib/industry-foreman-relay` |
| units `industry-chat*.service`, `industry-chat-pull.timer` | `industry-foreman*` |
| relay user `chat-relay` | `foreman-relay` |
| `INDUSTRY_CHAT_APP_KEY`, `INDUSTRY_CHAT_GATE_KEY`, `INDUSTRY_CHAT_LISTEN` | `INDUSTRY_FOREMAN_*` |
| `deploy/chat/` | `deploy/foreman/` |

## What stays

- `chat.<domain>` and its page. That page is a chat.
- `industry.<domain>`, the landing page.
- The user `millwright` in the container, and `millwright` as the gateway
  caller. The usage rows are keyed by that name, and it is the role the
  sessions play.
- `crates/millwright` and `industry-millwright`, the dispatcher.
- The GitHub App. Its name lives on GitHub, not here.
- Dated specs and plans. They are history; new text links to this plan.

## Migration

Two hosts run the chat today, koala and nessie. One release carries both
names, so a host upgrades first and changes its settings after.

1. **Settings.** `[foreman]` is read; `[chat]` is still read as the same
   table, with a warning that names this plan. Both present is refused
   (fail closed), whatever they hold.
2. **Secrets.** Each `INDUSTRY_FOREMAN_*` falls back to its
   `INDUSTRY_CHAT_*` name with a warning. Both set to different values is
   refused.
3. **Command.** `industry chat create` runs `foreman create` and says so.
4. **The container.** `foreman create`, when it finds `millwright` and no
   `foreman`: stops the old units, stops the container, `incus rename
   millwright foreman`, moves the state directories when the new ones are
   not there, writes the new units, removes the old ones, starts. Each step
   is skipped when done, like the rest of `create`. A host with both
   containers is refused: a person decides which is real.
   Stopping the container stops the millwright sessions mid-pass. No factory
   cycle runs there (rule 3 is about cycles), and a pass picks up from GitHub,
   so this is the same as the restart an upgrade already does.
5. **Upgrade.** `industry host upgrade` already calls the create step when
   the container is there (#347). It looks for either name, so the upgrade
   to this release does the rename.
6. **Caddy.** The names point at the container by name; `names.rs` writes
   `foreman` and the upgrade reloads Caddy after the rename.
7. **Skills.** `skills/millwright/scripts/queue` calls `industry-foreman`,
   falling back to `industry-chat` for one release, since an old skill copy
   may meet a new program and the other way round.
8. **Rollback.** `.prev` brings back `industry-chat`, but its create step
   would make a fresh `millwright` container. The upgrade notes say: after
   the rename, roll back only by renaming the container back by hand. A
   rollback note in `host upgrade`'s refusal text says the same.

The release after removes `[chat]`, the old secret names, `chat create` and
the queue fallback.

## Order of pull requests

1. **Settings and secrets**: `[foreman]` and the fallbacks, with tests for
   both, either and neither. No behaviour change on a host.
2. **The crate and program**: `git mv crates/chat crates/foreman`, the
   binary, release workflow and `pack-release.sh`, the skill's `queue`
   fallback, `deploy/foreman/`. Docs that are not dated.
3. **The container**: the rename in `foreman create`, upgrade finding
   either name, Caddy, `chat create` as the alias. Tests in
   `crates/industry/tests/chat.rs` (renamed `foreman.rs`) and
   `host_upgrade.rs` for each starting state: old only, new only, both,
   half done.
4. **Release** with upgrade notes: upgrade, then a settings pull request
   per host that renames `[chat]`, then the secret names.
5. **Next release**: drop the fallbacks.

Each is its own pull request off main, not stacked.

## Open

- Rename the in-container user `millwright` too? This plan keeps it.
- Rename `industry.<domain>` to something else? This plan keeps it.
