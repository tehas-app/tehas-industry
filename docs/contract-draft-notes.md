# Notes on the surface draft

A draft of `api/surface-1.0.txt`, read by hand from origin/main at 600049ab
on 2026-11-19, for the plan `docs/plans/2026-11-19-v1.0.0.md` (PR #1442).
It is the input to the generator and the contract page, not their output.
Nothing in it is decided. No code was changed.

Owner decisions applied (2026-11-19, after the plan was written): every
built part ships in 1.0 with its surface frozen, the concierge, the night
guard, remanufacture, the engineer's scoring and achievements included.
Building stays only for Kubernetes, gateway limits, messages, the merge
queue, the contractors view and webhooks. `industry-millwright` and the
`mw-*` scripts are internal. The "Make it a major" and "Plan a later
release" presses are removed.

"Read" below means the code was read. "Grep" means only a search was run.

## Counts

1453 names.

| Kind | Lines | How |
| --- | --- | --- |
| command | 58 | Read: both `USAGE` texts and both parsers (`main.rs` `args`, `edit_args`, `ops.rs`, `host/cli.rs` `main`), and `crates/patrol/src/main.rs` |
| flag | 105 | Read: the parsers' match arms, checked against the usage texts |
| exit | 171 | Read: every `ExitCode` in each command's function in `main.rs` and `host/cli.rs`, and the `lifecycle::Stop` mapping. Helpers that return a code (`first_settings`, `utc_of`, `root`) were followed one level |
| file | 12 | Read: `FACTORY_FILES`, `MILLWRIGHT_FILES`, `creds::layer` |
| section, setting | 37, 135 | Read: the `*File` structs with `deny_unknown_fields` in `crates/settings/src/lib.rs`, `ROLES`, and the `MW_*` checks |
| secret | 16 | Read: the `const ... = "INDUSTRY_..."` definitions and the `*_key_env` functions |
| mcp-tool, mcp-argument | 5, 5 | Read: `Tool` and `Tool::keys` in `crates/mcp/src/server.rs`, `docs/mcp.md` |
| gateway-route, -header, -status | 3, 2, 7 | Read: `Gateway::handle` in `crates/gateway/src/proxy.rs` |
| route, header, field, bridge-menu-item | 31, 3, 8, 3 | Read: `wizard_route`, `obeya_route`, `obeya_factory`, `factory_site`, `bridge_answer`, `fragment::merge`. Callers: grep of tehas-obeya origin/main |
| concierge-route | 2 | Read: `concierge::panel_lines`; `/health` by grep |
| sends | 1 | Read: head of `crates/industry/src/analytics.rs` |
| label, marker, marker-action, release-tracker | 2, 4, 4, 2 | Read: `crates/queue/src/ticket.rs`, `crates/millwright/src/marker.rs`, `crates/queue/src/blocked.rs` by grep, `obeya.rs` tracker check by grep |
| milestone-title, -adjective, -animal | 1, 200, 200 | Read: `crates/queue/src/names/*.txt`, no duplicates |
| feature-word | 16 | Read: the feature consts of `crates/factory-api/src/lib.rs` |
| factory-api | 420 | A script over `crates/factory-api/src` (column-0 `pub` items, `pub` fields, variants, inherent `pub fn`). Trait impls and `pub(crate)` are not counted. Not checked item by item |

factory-api by item: 52 struct, 218 field, 51 method, 33 const, 29 fn,
9 enum, 28 variant.

## Left out, and why

Before the freeze (plan, "Before the freeze"):

- `factory_api::HOST_MESSAGE_HEALTH` and `REFRESH_PR_STARTS`, and their
  feature words. The `fixer` fallback is a private field (`old_fixer`), so
  it has no public name to leave out.
- `[foreman]` in both files, the `INDUSTRY_FOREMAN_*` secrets,
  `industry foreman create`, `chat create` (refused already), `[chat]`.
- `[workshop] host_label` (#1401).
- The major and later presses: `Press::Major` and `Press::Plan` in
  `crates/workshop/src/milestones.rs`, its button in
  `assets/milestones.js`, `milestone::majors`, `milestone::later`,
  `Version::next_major`. None of them was on the list: they are page and
  internal names. They go to `retired.names` when deleted.
- Read and ignored with a warning: `[workshop]` and `[concierge]` `app_id`,
  `installation`, `login`; `[millwright] login`; `[front] client_id`;
  `[disk] pause_above`, `pause_undo`, `pause_free_bytes`; the obsolete
  secrets (`INDUSTRY_WORKSHOP_APP_KEY`, `_CLIENT_ID`, `_CLIENT_SECRET`,
  `INDUSTRY_CONCIERGE_APP_KEY`, `INDUSTRY_GITHUB_APP_ID`,
  `INDUSTRY_GITHUB_APP_INSTALLATION`, `INDUSTRY_OAUTH_CLIENT_SECRET`,
  `GH_CYCLE_TOKEN`); `INDUSTRY_MILLWRIGHT_TOKEN` (refused). The plan says
  these are refused with 78 in 1.0.

Building:

- Gateway limits: `[pool.<name>.budget]`, a factory's `[budget]`
  (`tokens_per_day`, `tokens_per_month`) and the `--tokens-per-day`,
  `--tokens-per-month` and `--no-budget` flags. See "Unsure" 1.
- Messages: `[workshop.senders.<name>]`, `INDUSTRY_WORKSHOP_SENDER_<NAME>`,
  `POST /api/<factory>/messages`. See "Unsure" 2.
- `[[app]]` and `INDUSTRY_DEPLOY_TOKEN`: the settings say "read by nothing
  yet", the deploy commands of epic #415. Not in the plan's building list.

Internal:

- `industry-millwright`, the `mw-*` scripts (owner).
- Pages, CSS, scripts, the landing and factory pages, the host site's
  ticket page and its `/api/ticket/<n>` routes (called by the page's own
  script), `POST /factory/<name>/milestones`, `/factory/<name>/*.json`.
- `/usage.json` and `/live` on the landing site. The only caller found is
  `crates/workshop/assets/landing.js`. See "Unsure" 3.
- `[workshop] terminal_chat` and `/host/cli/*`: "experimental" in the code.
  See "Unsure" 4.
- The gate's words (`status --json`, `usage --json <p>`, `live --json`,
  `factory drain|undrain|hold|api|disk|clean|history|status|order <p>`).
  See "Unsure" 5.
- `industry-concierge`, `industry-engineer`, `industry-workshop`,
  `industry-wizard`, `industry-fleet` and their verbs. Their `industry`
  verbs are listed. See "Unsure" 6.
- State and store shapes, the gateway's records file, the archive's layout
  under `[archive] dir`, `remanufacture-<project>.json`.
- Environment names that are not secrets: `INDUSTRY_BY` (set by the host
  form), `INDUSTRY_WORKSHOP_PI`, `INDUSTRY_WORKSHOP_LISTEN`, `INDUSTRY_TSC`,
  `INDUSTRY_TEST_BROWSER`, `INDUSTRY_VERSION`.
- tehas's labels industry writes (`tehas:ready`, `tehas:blocked`,
  `tehas:plan`, `tehas:refine`, `tehas:improvement`): tehas owns them in
  `host/labels.tsv`. Only `cross-project` and `tehas:millwright-escalated`
  are listed, as the plan names them.
- `<!-- tehas:park ...` and `<!-- pi-rukas:handoff ...`: read, not written.

## Unsure: the owner decides

1. **The budget is built.** The loop enforces `[budget]` and pool budgets
   today ("at it the loop starts no new cycle"), and `factory set` and
   `pool set` take the flags. The plan calls gateway limits building
   because the gateway has none. Left out; ship it or mark it building in
   the contract page by name.
2. **Senders.** `[workshop.senders.*]` comes from the chat-messages spec,
   not from the messages-between-factories epic (#660 to #671). Left out as
   messages. If it is the chat's sender feature, it is built and ships.
3. **`/usage.json` and `/live`.** Left out: only industry's own page reads
   them. #1132 treats `/usage.json` as a contract question, so someone may
   read it outside.
4. **Terminal chat.** `tehas chat <n>` on a factory calls `/host/cli/*`.
   tehas is another program, so if terminal chat ships these routes are
   public.
5. **The gate's words.** The workshop calls them over SSH. The workshop's
   container is updated by `workshop create`, which `industry upgrade` runs,
   so both sides ship together. The usage text of `millwright-gate` names
   only some of them (no `live`, `factory status`, `history --issue`,
   `order`). Recommended: internal, with the usage text fixed.
6. **The service binaries.** The owner's "include their commands" was
   applied as: the `industry` verbs of each part, plus `industry-patrol`'s
   five verbs, since the night guard has no `industry` verb. The plan's row
   calls `industry-patrol` internal. Confirm.
7. **The MCP server is not shipped.** `docs/mcp.md`: "no release program
   starts the server", no unit, no Caddy route. Listed, since the plan's
   table and the owner say it ships. Freezing a server nobody runs is
   cheap, but its tools have no schema or sample.
8. **`millwright.env` keys** (`MW_PASS_MINUTES` and five more) are checked
   by `settings`, but belong to the skill, which is internal. Listed.
9. **`[fleet.<industry>]` and `[patrol]`** are read only by `industry-fleet`
   and `industry-patrol`. Listed, as keys of `industry.toml`.
10. **Achievements** has no names of its own outside its panel's markup and
    the gate's `factory history`. Nothing listed for it.
11. **The wizard's `/wizard/*` routes** are called by `industry-wizard`,
    from this repository, but its container is updated by `wizard create`,
    which `industry upgrade` does not run. So the two can skew: listed.
12. **The concierge's `/f/<project>`** is listed because the `tehas panel
    set` line concierge create prints stores that URL in a factory. The
    wizard's `/f/<factory>` is not, since the bridge answer builds it live.
13. **Gateway statuses.** Listed: 400, 401, 404, 405, 413, 502, 503. 499 is
    only in the records file. Whether a status is a name at all is a format
    question.
14. **The host form** (`sudo industry factory ...` without `--repo`, and
    `workshop|wizard|obeya|concierge create`) is a second form of the same
    commands. Not listed separately.
15. **Enum values in settings** (`priority`, `tickets`, `[obeya] memory`,
    `[backend] kind`, `"off"` in `[alerts]`) are not listed. tehas lists
    none either. They should be, if a value going is a break.

## Contract problems seen

- **No exit table per command.** The statuses above are what the code can
  return today, read one level deep. `bootstrap`, the host forms and
  `industry-patrol sandbox` pass through another program's status, so they
  have no fixed table. `millwright-gate` returns 69 and 75, which the plan's
  list of statuses (0, 1, 3, 64, 75, 77, 78) does not name for it.
- **`industry status --json` has no version key, no schema, and is the
  state file.** `json_value` prints `wire::status::Snapshot`, the snapshot
  the loop writes, so freezing the output freezes a state file the plan
  calls internal. `remanufacture count --json` (`remanufacture::Report`)
  and `concierge status` have no version key either. Only the gate's
  `{"api":1,"lines":[...]}` has one. No `--json` field is on this list yet.
- **No enum in factory-api reads an unknown value.** None of its 9 enums
  has `#[non_exhaustive]` or `#[serde(other)]`. Five are deserialized from
  tehas: `LimitState`, `OrderState`, `CycleKind`, `HostMessageLevel`,
  `settings_rules::When`. A tehas 1.x that adds a value fails the parse.
  `StartAsk` and `RefreshAsk` map exits; `Error` and `Cycles` are
  industry's.
- **factory-api exposes 420 items**, many of them argument builders and
  parsers. Under semver each is frozen. A smaller public set before 1.0
  would be cheaper to keep; tehas-e2e's use decides what can go.
- **Usage text and parser differ.** `factory add` takes `--app-id`,
  `--app-slug` and the budget flags in the parser but not in the usage
  text. The budget flags appear only in the usage's description, not its
  synopsis. The gate's usage text lists fewer words than `gate::parse`.
- **The MCP server's status line** in `docs/mcp.md` contradicts the plan's
  "public": see "Unsure" 7.
- **Secret names are derived** (`INDUSTRY_GATEWAY_KEY_<PROJECT>` upper-cases
  and maps `-` to `_`), so a factory's name can collide with a fixed key.
  The load refuses a developer whose key would be factory `dev-<name>`'s,
  and reserves `concierge`, `chat` and `industry`. Whether `millwright` and
  `mcp-caller` are refused as factory names was not read (grep only). The
  names a factory may not take are #1169, still open.
- **`[[pool.<name>.servers]] token_env`** names a secret the operator
  chooses. Its shape (must it be `INDUSTRY_`?) was not read.
