# Setup

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## Setup

A factory's settings come from two places. Run every script with
`MW_FACTORY=<factory>`.

1. **The industry's settings repository**, private and reviewed: a folder per
   factory, cloned on the machine the millwright runs on. In it,
   `millwright.env` holds what can be shared and reviewed:
   - `MW_REPO`, the repository the factory's work comes from, and
     `MW_ADAPTER`, the adapter that speaks to it;
   - `MW_RESERVED`, the issues to leave alone: numbers and ranges, space
     separated (`"51 417 250-257"`), empty for none;
   - `MW_TRAITS`, the project's traits, from the words in
     `traits/README.md` (`"lang=rust shape=cli tests=cargo gate=short ui=no"`);
   - `MW_BACKLOG` and `MW_COMPONENTS`, for filing findings (item 3);
   - `MW_DISK_FLOOR`, optional: a size like `30g` or `800m`, the free space
     under which a pass frees the disk (`millwright-disk`). `30g` when unset.
   - `MW_FACTORY_LOGIN`: the login the factory opens its pull requests as,
     `<slug>[bot]` for an App. `factory stuck` and `factory titles` stop
     with 78 without it. The chat sets it from the factory's
     `TEHAS_BOT_LOGIN` when that is set. `factory stale` and `factory merges`
     need it too, and so does the sweep's `merges` line, which the sweep
     simply omits without it.
   - `MW_MERGE_HOURS`, optional: how long a merge still counts as one, whole
     hours from 1 to 720. `48` when unset; any other value stops every script
     with 78. It is the window "Stop feeding when the line waits on merges"
     asks about.
   - `MW_STALE_HOURS`, optional: how long a ticket or an ask goes untouched
     before it counts as abandoned, whole hours from 1 to 720. `12` when
     unset; any other value stops every script with 78.
   - `MW_TAKEOVER_CHECK_SECONDS`, optional: how long each check of
     `factory takeover` may run, whole seconds from 1 to 14400. `1800` when
     unset; any other value stops the takeover with 78. A check past it is
     killed with all it started and fails, and the worktree stays.
   - `MW_MILLWRIGHT_LOGIN`, optional: the millwright's own login, `<name>`
     or `<slug>[bot]`. Its touches do not keep a ticket from going stale.
     The chat sets it from the factory's `TEHAS_MILLWRIGHT_LOGIN`. Unset,
     every touch counts, the millwright's too.
   - `MW_PASS_MINUTES`, `MW_IMPROVE_HOURS` and `MW_TRIAGE_HOURS`,
     optional: how often `industry-workshop` asks for the pass, the improve
     review and triage (10 minutes, 3 and 24 hours when unset). The
     scripts do not read them; `industry settings check` and
     `industry-workshop` refuse one that is not a whole number in range.
   - `MW_PASS_MAX_AGE`, optional: the seconds after which the industry
     loop reports this factory's millwright stopped, with no pass finished
     (three pass intervals when unset, from one interval to 86400). The
     scripts do not read it either. In the workshop a run open longer than
     this is ended.
   - `MW_COMMAND_TIMEOUT`, optional: the seconds one shell command of the
     workshop's session may run before it is killed with all it started
     (600 when unset, from 10 to 3600). The workshop's own shell reads it.

   Beside it, `millwright.md` holds notes about this factory only, in prose:
   who decides what, what is held and why, quirks of its product. Every pass
   reads it.
2. **The local file**, never committed: `~/.config/millwright/<factory>.env`
   (`MW_CONFIG_DIR` moves the directory). It sets `MW_INDUSTRY`,
   `MW_FACTORY`, `MW_SETTINGS_DIR` (the factory's folder in the clone),
   how to reach the host (the SSH host, user and key path) and anything else
   that belongs to this machine. It is read after `millwright.env`, so a
   value here wins. Without `MW_SETTINGS_DIR` everything is in this file.
   Two more settings belong here, both optional:
   - `MW_REACH`, `ssh` or `mcp`: how the adapter reaches the factory, over
     SSH as its user, or through its read-only MCP server. `ssh` when
     unset. Over MCP a verb the server has no tool for exits 69 and says
     which tool it waits for; the adapter's README lists them.
   - `MW_GRANT`, `owner` or `millwright`: whose rights the millwright acts
     with (see "Grant mode"). `owner` when unset.

   Any other value of either stops every script with 78.

   `MW_FEED`, `0` or `1`, goes in neither: the chat passes it, from the
   factory's settings (see "Grant mode"). `0` when unset, and any other value
   stops every script with 78.

   `MW_WATCHED` goes in neither too: the chat sets it to say it keeps the watch.

   No secrets in either: a key is named by its path, never pasted.
3. For filing findings: `MW_BACKLOG`, the private repository new issues go
   to, and `MW_COMPONENTS`, the parts a finding can be about
   (`name=owner/repo`, or `name=-` for one with no repository). Both are
   settings of the installation, never written into this skill. The
   backlog needs the labels `severity:critical`, `severity:high`,
   `severity:medium`, `severity:low`, `from:millwright`, `untriaged`,
   `triaged` and `security`;
   `file-issue` makes each `component:<name>` label itself.
4. `gh` logged in as an account the factory accepts approvals from.
5. `scripts/mw-mem init` once per machine; it also brings an older memory up
   to date in place. The memory is `~/.local/share/millwright/memory.db`
   (`MW_MEMORY` overrides it). One memory serves every factory.

Every script exits 78 with one line when a setting is missing or malformed:
`MW_SETTINGS_DIR` without its `millwright.env`, a reserved word that is not a
number or range, a trait outside the vocabulary. Fix the setting; do not work
around it.
