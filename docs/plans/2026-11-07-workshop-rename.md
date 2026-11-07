# Rename foreman to workshop

The foreman rename (`2026-11-03-foreman-rename.md`) named the process after
a person who directs the work. It directs nothing. The millwrights do the
work: one session per factory feeds its line, unsticks its runs, watches it
and learns. The process is where they work and where people come to talk to
them. It is a place, not a boss: the **workshop**, manned by millwrights.

Who is who after this:

- **Factory**: one per project, turns issues into pull requests.
- **Millwright**: the agent session that keeps one factory moving
  (`skills/millwright/SKILL.md`).
- **Workshop**: the long-running process the millwrights run in. It keeps
  a session on each factory and runs what they share: the watch, the pacer,
  shifts, the queue's sync, the App's token, the relay, the chat and the
  landing page.

## What changes

| Now | After |
| --- | --- |
| crate `foreman`, program `industry-foreman` | crate `workshop`, program `industry-workshop` |
| `industry foreman create` | `industry workshop create` |
| `[foreman]` in industry.toml, `settings::Foreman` | `[workshop]`, `settings::Workshop` |
| Incus container `foreman` | `workshop` |
| `/var/lib/industry-foreman`, `/var/lib/industry-foreman-relay` | `/var/lib/industry-workshop`, `/var/lib/industry-workshop-relay` |
| units `industry-foreman*.service`, `industry-foreman-pull.timer` | `industry-workshop*` |
| relay user `foreman-relay` | `workshop-relay` |
| `INDUSTRY_FOREMAN_APP_KEY`, `_GATE_KEY`, `_LISTEN`, `_CLIENT_ID`, `_CLIENT_SECRET` | `INDUSTRY_WORKSHOP_*` |
| `deploy/foreman/` | `deploy/workshop/` |
| `crates/industry/src/foreman-skills` | `workshop-skills` |

## What stays

- `chat.<domain>` and `industry.<domain>`.
- The user `millwright` in the container and `millwright` as the gateway
  caller. That is the role the sessions play.
- `crates/millwright` and `industry-millwright`. Its doc and the foreman
  plan call it "the dispatcher"; it is the millwright skill's helper (the
  verbs `overlap`, `takeover`, `stuck`, `titles`, `stale`, `merges`). The
  rename pull request fixes that wording and leaves the name.
- Dated specs and plans. They are history; new text links to this plan.

## The chat-era names go now

The foreman rename said the release after it drops `[chat]`, the
`INDUSTRY_CHAT_*` names, `industry chat create`, `industry-chat` in the
tarball and the `millwright` container rename. That never happened, so the
code carries two generations of old names. This plan drops the chat names
instead of adding a third generation beside them.

A host still under the chat names is refused, fail closed, with a message
that says to upgrade to v0.13.1 first and finish its foreman migration
(`deploy/README.md`, "From the chat to foreman"). A container called
`millwright` with no `foreman` or `workshop` is that host.

## Migration

The same shape as the foreman rename: one release carries both names, a
host upgrades first and changes its settings after.

1. **Settings.** `[workshop]` is read; `[foreman]` is still read as the same
   table, with a warning that names this plan. Both present is refused,
   whatever they hold. `[chat]` is refused with the message above.
2. **Secrets.** Each `INDUSTRY_WORKSHOP_*` falls back to its
   `INDUSTRY_FOREMAN_*` name with a warning. Both set to different values is
   refused.
3. **Command.** `industry foreman create` runs `workshop create` and says so.
4. **The container.** `workshop create`, when it finds `foreman` and no
   `workshop`: stops the old units, stops the container, `incus rename
   foreman workshop`, moves the state directories when the new ones are not
   there, renames the relay user, moves the gate's key, writes the new
   units, removes the old ones, starts. Each step is skipped when done. A
   host with two of `millwright`, `foreman` and `workshop` is refused: a
   person decides which is real. Stopping the container stops the
   millwright sessions mid-pass; no factory cycle runs there and a pass picks
   up from GitHub, as with any upgrade's restart.
5. **Upgrade.** `industry upgrade` looks for `workshop` or `foreman`. The
   release tarball carries the program as `industry-workshop` and as
   `industry-foreman`, for one release, so a host's old upgrade finds the
   name it knows. The second `upgrade --force --version <same tag>` puts
   `industry-workshop` in place and does the rename. `init` moves the App
   key's secret to its new name.
6. **Caddy.** `names.rs` writes `workshop`; the upgrade reloads Caddy after
   the rename.
7. **Skills.** `skills/millwright/scripts/queue` calls `industry-workshop`.
   No fallback: `workshop create` pushes the skills and the program
   together and takes the old program out of the container.
8. **Rollback.** `.prev` brings back `industry-foreman`, whose create step
   would make a fresh `foreman` container. The upgrade notes say: after the
   rename, roll back only by renaming the container back by hand.

The release after drops `[foreman]`, the `INDUSTRY_FOREMAN_*` names,
`foreman create`, `industry-foreman` in the tarball and the rename steps.
That release's pull request is opened with this one's, as a draft, so the
step is not forgotten again.

## Order of pull requests

1. This plan.
2. The rename: settings, crate, program, container, units, skills, docs,
   and the README's who-is-who. One pull request, for the reason the foreman
   rename gave: `settings.foreman` is read in every crate.
3. The release, with the upgrade notes in `deploy/README.md`, "From foreman
   to the workshop", then a settings pull request per host after its
   upgrade.
4. The release after, dropping the foreman names.

Nothing here touches `factory-api`, so the end-to-end run is not affected.

## Open

- Drop the chat names in this release, as above, or keep them for one more?
  This plan drops them.
