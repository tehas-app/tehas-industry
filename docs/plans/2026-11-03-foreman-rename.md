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

The hosts that run the chat today upgrade into it. One release carries both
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
5. **Upgrade.** `industry upgrade` calls the create step when the container
   is there (#347), and now looks for either name. A host's upgrade runs the
   program it has, which knows only `industry-chat`, so the release tarball
   carries `industry-foreman` under both names for one release. The second
   `upgrade --force --version <same tag>`, as for any new program, puts
   `industry-foreman` in place and does the rename. `init` moves the App
   key's secret to its new name.
6. **Caddy.** The names point at the container by name; `names.rs` writes
   `foreman` and the upgrade reloads Caddy after the rename.
7. **Skills.** `skills/millwright/scripts/queue` calls `industry-foreman`.
   No fallback: `foreman create` pushes the skills and the program together,
   and takes the old program out of the container.
8. **Rollback.** `.prev` brings back `industry-chat`, but its create step
   would make a fresh `millwright` container. The upgrade notes say: after
   the rename, roll back only by renaming the container back by hand. A
   rollback note in `host upgrade`'s refusal text says the same.

The release after removes `[chat]`, the old secret name, `chat create`,
`industry-chat` in the tarball and the rename steps.

## Order of pull requests

One pull request for the settings, the crate and program, and
the container. The parts touch the same files (`settings.chat` is read in
every crate), so separate pull requests would conflict or stack. Then the
release, with the upgrade notes in `deploy/README.md`, "From the chat to
foreman", and a settings pull request per host after its upgrade. The
release after drops the old names.

## Open

- Rename the in-container user `millwright` too? This plan keeps it.
- Rename `industry.<domain>` to something else? This plan keeps it.
