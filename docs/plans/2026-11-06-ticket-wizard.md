# The ticket wizard: implementation plan

> **For agentic workers:** each part below is one issue and one pull request
> from main, sized for one cycle. Use superpowers:subagent-driven-development
> or superpowers:executing-plans within a part. Steps use checkbox syntax.

**Goal:** a signed-in person opens "New ticket" on a factory's dashboard,
shapes a feature or a bug with a chat that knows the project, files it only
on a press, and carries on from the ticket's page.

**Architecture:** a new crate and service, `crates/wizard`
(`industry-wizard`), in its own unprivileged container, shown on each
dashboard as a tehas panel. It reuses `concierge::model` (the `Model` trait
and the gateway client) and `concierge::draft` (the limits on a title and a
body), and has its own tools, turn loop, store and pages. It never holds a
person's GitHub token: foreman does, and the wizard asks foreman, with a key
of its own and the person's session, to file, withdraw and change. Its
decisions are pure functions in `crates/wizard/src/decide.rs`.

**Tech stack:** Rust, hyper and rusqlite as the concierge uses them, plain
JavaScript pages on the tokens of `crates/foreman/assets/theme.css`.

**Spec:** `docs/specs/2026-11-06-ticket-wizard.md` (PR #472), mockup in
`docs/specs/2026-11-06-ticket-wizard/mockup.html`.

**Prerequisite:** parts 1 to 6 can start now. Part 7 needs the ticket page,
#429 (part 6 of `docs/plans/2026-11-05-ticket-state.md`), merged.

## Global constraints

- tehas is unchanged. Industry runs `tehas panel` only as the factory's
  user, through `factory-api` (AGENTS.md rule 1).
- `[foreman] wizard` is `true` or `false`, with a per-factory override in
  `factory.toml`. Unset is `false`. Any other value stops the settings
  loading (rule 2).
- Withdraw and "Change it" are refused while a cycle, a planning turn or a
  refresh runs. Nothing here stops a run (rule 3).
- Every decision is a pure function with its own tests (rule 4).
- A person's token lives only in foreman's memory. The wizard's key to
  foreman (`INDUSTRY_WIZARD_KEY`) and the App's installation token are in
  Secrets, never on a command line, in a log or in a URL (rule 5).
- Nothing reaches GitHub before "File it on GitHub". Before that press the
  wizard makes only GET calls to GitHub.
- The model has no tool that writes outside the wizard's own store.
- Filing never applies `tehas:ready`, `tehas:plan` or `tehas:prototype`.
- No label name appears on a page.
- Plain direct prose in page copy, short sentences, no em dashes. The copy
  in the mockup is the copy.
- foreman keeps `frame-ancestors 'none'` on every page except those part 7
  names. The wizard's pages send `frame-ancestors <the factory's dashboard
  origin>`, one exact origin.

## Review focus

1. A person who cannot read the repository opens the wizard on a private
   factory: they get "You can't see this project on GitHub", and no tool
   runs. Test in part 5.
2. A model that calls a tool with a path outside the checkout (`../`, an
   absolute path, a symlink out): the tool says "not in this project" and
   reads nothing. Test in part 4.
3. Two tabs on the same draft: a message from the older tab after the newer
   one changed an answer is refused with "This draft changed in another tab"
   and the page reloads it. Test in part 5.
4. "File it" pressed twice, or pressed again after a network error: one
   issue, never two. Test in parts 3 and 5.
5. A sign-out on the landing site while the dock is open: the next request
   from the frame gets the sign-in button, and the draft is still there after
   signing in again. Test in parts 2 and 5.

---

### Part 1: the panel command in factory-api

**Files:**
- Modify: `crates/factory-api/src/lib.rs`
- Create: `crates/factory-api/tests/fixtures/tehas/panels.json`
- Modify: `crates/factory-api/tests/fixtures/tehas/SOURCE`,
  `crates/factory-api/tests/factory_api.rs`, `tehas_samples.rs`

**Interfaces:**
- Produces: `pub struct Panel { pub id: String, pub label: String, pub url:
  String }`, `pub struct Panels { pub panels: Vec<Panel> }` with `pub fn
  parse(json: &str) -> Result<Panels, Error>`, and `pub struct PanelSet {
  pub id, pub label, pub url }` with `pub fn args(&self) -> Option<Vec<String>>`
  giving `["panel", "set", id, "--label", label, "--url", url]`, `None` when a
  field breaks tehas's rules (id `[a-z0-9-]{1,32}`, label one line of 1 to 24
  characters, url `http(s)://`, a host, no user, at most 512 bytes). `pub fn
  panel_clear(id: &str) -> Option<Vec<String>>`. `pub const PANELS_MAX:
  usize = 4`. Feature word `"panels"`, checked with `Api::has`. `NEEDED` is
  unchanged.

- [ ] Copy `tehas panel --json` output for one panel from tehas's sample at
  tag v0.25.0 into `panels.json`. Name the tag in `SOURCE`.
- [ ] Tests: `the_panels_sample_parses`, `a_panel_set_builds_tehas_arguments`,
  `a_label_of_25_characters_is_refused`, `a_url_with_a_user_is_refused`,
  `an_id_with_a_capital_is_refused`, `api_2_panels_is_refused`.
- [ ] Implement, `scripts/verify.sh`, commit.
- [ ] The pull request says this changes public items of `factory-api` and
  can break the end-to-end run. Open the end-to-end repository's own pull
  request with the new commit in its manifest.

### Part 2: settings and foreman's side of the frame sign-in

**Files:**
- Modify: `crates/settings/src/lib.rs` (`Foreman.wizard: bool`, a factory's
  `[foreman] wizard`, `pub fn wizard(&self, factory: &str) -> bool`, and a
  new `[wizard]` section in `industry.toml`)
- Modify: `crates/foreman/src/auth.rs`, `crates/foreman/src/web.rs`
- Test: `crates/settings/tests/settings.rs`, `crates/foreman/tests/auth.rs`,
  `crates/foreman/tests/web.rs`

**Interfaces:**
- Produces in settings: `pub struct Wizard { pub listen: SocketAddr, pub
  url: String, pub model: String, pub pool: String, pub limits:
  WizardLimits }` (`url` an origin, see `is_origin`), and `pub struct
  WizardLimits { pub messages_per_10_minutes: u32, pub drafts_per_person:
  u32, pub filed_per_person_per_day: u32, pub tokens_per_factory_per_day:
  u64, pub messages_per_draft: u32, pub tokens_per_draft: u64 }` with
  defaults 20, 10, 5, 2_000_000, 80 and 200_000. `[wizard]` may be absent;
  `foreman wizard = true` with no `[wizard]` is refused.
- Produces in foreman:
  - `GET /auth/frame?origin=<wizard origin>&challenge=<base64url sha256>` on
    the landing site. Signed in: a page whose only script posts `{code}` to
    `window.opener` with `targetOrigin` set to the exact wizard origin from
    settings, then closes. Not signed in: the sign-in page, which comes back
    here. An origin other than the settings' `wizard.url` is 400.
  - `Auth::frame_code(&self, person: &Person, challenge: &str, now: i64) ->
    String`, one use, good for `HANDOFF_TTL`.
  - `Auth::frame_take(&self, code: &str, verifier: &str, now: i64) ->
    Option<String>`: checks `sha256(verifier) == challenge`, returns a new
    frame session id bound to the same `Person`. Frame sessions share
    `IDLE` and end with `sign_out` of that person.
  - `POST /wizard/take`, `GET /wizard/who`, the actions of part 3: served
    only with header `X-Industry-Wizard: <INDUSTRY_WIZARD_KEY>` and
    `X-Industry-Session: <frame session>`. Missing or wrong key is 401
    whatever else the request holds.

- [ ] Tests: `wizard_is_off_when_unset`, `a_wizard_value_of_yes_stops_loading`,
  `a_factory_turns_its_wizard_off`, `wizard_on_without_a_wizard_section_stops_loading`,
  `the_frame_page_posts_only_to_the_wizard_origin`,
  `a_frame_code_is_used_once`, `a_frame_code_needs_its_verifier`,
  `a_frame_code_is_dead_after_a_minute`, `sign_out_ends_frame_sessions`,
  `wizard_routes_without_the_key_are_401`, `the_frame_page_is_not_framable`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 3: foreman files, withdraws and changes for the wizard

**Files:**
- Create: `crates/foreman/src/wizard_api.rs`
- Modify: `crates/foreman/src/github.rs`, `crates/foreman/src/web.rs`,
  `crates/queue/src/lib.rs` (or the module where `queue::state` lives)
- Test: `crates/foreman/tests/wizard_api.rs`, `crates/queue/tests/offer.rs`

**Interfaces:**
- Produces in queue, pure: `pub fn may_withdraw(state: &State, has_pr:
  bool, cycle_started: bool) -> bool`, true for new, held, queued, and
  planning with no turn running; false while a planning turn or a refresh
  runs, once a cycle started, or with a pull request. `pub fn may_change(state:
  &State) -> bool`, false while a cycle, a planning turn or a refresh runs.
- Produces in foreman, behind part 2's two headers:
  - `GET /wizard/who?factory=<f>` → `{"login", "can_read", "can_file",
    "visibility": "public"|"private"}`, asked of GitHub with the person's
    token, kept 5 minutes.
  - `POST /wizard/file {factory, draft, title, body}` → `{"number", "url"}`.
    Written with the person's token. The body starts with
    `concierge::draft::head`'s wizard twin, the line "Shaped with the ticket
    wizard.". Idempotent on `(factory, draft)`: a second call returns the
    first issue.
  - `POST /wizard/withdraw {factory, number, reason}`: comment "Withdrawn by
    <login>: <reason>", then close as not planned, both with the person's
    token. Refused with 409 when `may_withdraw` is false.
  - `POST /wizard/change {factory, number, title, body}`: edits the issue
    with the person's token, and the history records it. Refused with 409
    when `may_change` is false.
  - `who` says, per number, `may_withdraw` and `may_change` for this person:
    the filer, or anyone GitHub's permission check says may close it.

- [ ] Tests: `filing_twice_makes_one_issue`, `filing_writes_as_the_person`,
  `filing_applies_no_label`, `withdraw_while_planning_runs_is_409`,
  `withdraw_between_planning_turns_is_allowed`,
  `withdraw_after_a_cycle_started_is_409`,
  `withdraw_comments_then_closes_not_planned`,
  `change_while_a_cycle_runs_is_409`, `a_stranger_may_not_withdraw`,
  `who_on_a_private_repo_the_person_cannot_read_says_so`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 4: the wizard's reading tools

**Files:**
- Create: `crates/wizard/Cargo.toml`, `src/lib.rs`, `src/checkout.rs`,
  `src/read.rs`, `src/memory.rs`, `src/issues.rs`
- Modify: `Cargo.toml` (workspace member)
- Test: `crates/wizard/tests/read.rs`, `memory.rs`, `issues.rs`

**Interfaces:**
- Produces:
  - `Checkout::at(root: &Path, repo: &str) -> Checkout`; `async fn
    refresh(&self, token: &Secret) -> Result<(), String>`: `git clone
    --depth 1` or `git fetch --depth 1` plus reset to the default branch,
    with the token given through `GIT_ASKPASS` reading a file the process
    made, never in the arguments. Refreshed at most every 10 minutes.
  - `read::search(root: &Path, words: &str, docs_only: bool) -> Vec<Hit>`,
    `Hit { path, line, text }`, at most 20, skipping `.git`, `target`,
    binaries and files over 256 KiB. Docs are `*.md` and `docs/`.
  - `read::file(root: &Path, path: &str, from: u32, lines: u32) ->
    Result<String, NotHere>`: the path is resolved and must stay under
    `root`, following no symlink out. At most 200 lines.
  - `memory::search(project: &str, topic: &str) -> Vec<Memory>`: runs
    `vipune --project <project> search <topic> --no-hybrid --recency 0.0
    --limit 5 --no-touch --json`. No `vipune` on the machine: an empty list
    and one log line.
  - `issues::search(repo, words)` and `issues::get(repo, number)`, GET only,
    as the App for a private repository and anonymous for a public one,
    built on `concierge::github` where it fits.

- [ ] Tests: `a_path_with_dot_dot_is_not_here`, `an_absolute_path_is_not_here`,
  `a_symlink_out_of_the_checkout_is_not_here`, `search_skips_target_and_git`,
  `search_returns_at_most_20`, `docs_only_reads_markdown`,
  `no_vipune_is_an_empty_memory`, `the_token_is_not_in_git_arguments`,
  `issues_makes_only_get_requests`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 5: the wizard's turns, store and API

**Files:**
- Create: `crates/wizard/src/decide.rs`, `src/store.rs`, `src/tools.rs`,
  `src/turn.rs`, `src/system.md`, `src/web.rs`, `src/foreman.rs`,
  `src/main.rs`
- Test: `crates/wizard/tests/decide.rs`, `store.rs`, `turn.rs`, `web.rs`

**Interfaces:**
- Consumes: part 4's reading tools, `concierge::model::{Model, Gateway,
  Call, Answer}`, `concierge::draft::{TITLE_CHARS, BODY_CHARS, neutral}`,
  part 2's `WizardLimits`, part 3's foreman routes.
- Produces, pure, in `decide.rs`:
  - `pub enum Kind { Feature, Bug }`.
  - `pub fn audience(visibility: Visibility, repo: &str) -> String`: "This
    will be public on GitHub." or "This will be visible to everyone with
    access to <repo>.".
  - `pub fn expiry(touched: i64, now: i64) -> Expiry`, `Expiry::{Fresh,
    Soon { days_left: u32 }, Gone}`: gone after 30 days, soon in the last 3.
  - `pub fn drafts_order(drafts: &mut [DraftRow])`: newest touched first.
  - `pub fn may_send(l: &WizardLimits, c: &Count) -> Result<(), Refusal>` and
    `may_file`, in the concierge's shape, with this spec's words.
- Produces in `store.rs`: tables `drafts (id, factory, login, kind, title,
  body, touched, kept, filed_number, version)` and `lines (draft, at, who,
  text, step)`. `discard(draft)`, `discard_all(factory, login) -> u32`,
  `bump(draft, seen_version) -> Result<u32, Stale>`. `supersede(draft,
  step)` marks the lines from that step on as superseded, kept for the record
  but not sent to the model. `sweep(now)` deletes drafts `expiry` says are
  gone; filed drafts are never swept.
- Produces in `tools.rs`: the model's tools: `search_memory`,
  `search_code`, `search_docs`, `read_file`, `search_issues`, `issue`, and
  `propose_ticket {kind, part, title, body}`, which only stores the draft.
  No tool takes a repository, a factory or a login.
- Produces in `turn.rs`: `pub async fn run<M: Model>(model: &M, tools:
  &Tools, store: &Store, draft: i64, now: i64) -> Outcome`, patterned on
  `concierge::turn::run`: at most 3 rounds of 3 calls, the last round
  without reading tools, the reply stored by the loop.
- Produces in `web.rs` (all JSON under `/api/<factory>/`, each needing the
  frame session header, which is checked with foreman's `/wizard/who`):
  `GET /f/<factory>` (the page), `POST session {code, verifier}`, `GET
  drafts`, `POST drafts {kind}`, `GET drafts/<id>?after=<at>` (a `fetch`
  stream of lines), `POST drafts/<id>/say {text, version}`, `POST
  drafts/<id>/change {step, version}`, `POST drafts/<id>/keep`, `DELETE
  drafts/<id>`, `POST drafts/discard-all {count}` (refused unless `count`
  matches), `POST drafts/<id>/file {version}` (calls foreman's
  `/wizard/file`, then marks the draft filed).
- `system.md` tells the model the order: feature or bug, describe, match
  against memory, code, docs and open issues, shape, propose. It asks one
  question at a time, names parts by what people see, never a label.

- [ ] Tests in `decide.rs`: `a_private_repo_says_everyone_with_access`,
  `a_draft_of_28_days_is_soon_with_2_days_left`, `a_draft_of_31_days_is_gone`.
- [ ] Tests in `turn.rs` with a fake model: `a_turn_reads_memory_before_proposing`,
  `propose_ticket_writes_only_the_store`, `a_tool_past_three_rounds_is_not_run`,
  `the_last_round_has_no_reading_tools`.
- [ ] Tests in `web.rs` with a fake GitHub and a fake foreman:
  `a_whole_talk_closed_before_filing_makes_no_github_write`,
  `file_twice_files_once`, `a_stale_version_is_refused`,
  `discard_all_with_a_wrong_count_is_refused`,
  `a_person_who_cannot_read_gets_no_tool`,
  `a_signed_out_session_keeps_the_draft`,
  `another_persons_draft_is_404`, `change_supersedes_later_lines`,
  `sweep_deletes_a_31_day_draft_but_not_a_filed_one`,
  `a_limit_hit_keeps_the_draft_and_says_which`, `pages_send_frame_ancestors_of_their_dashboard_only`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 6: the wizard's page

**Files:**
- Create: `crates/wizard/assets/wizard.html`, `wizard.js`, `wizard.css`,
  `wizard.test.html`
- Test: `crates/wizard/tests/pages.rs`, `wizard.test.html`

**Interfaces:**
- Consumes: part 5's API.
- Produces: the page as the mockup draws it, state by state: the drafts list
  ("Carry on", "Discard", "Discard all", "Start a new ticket"); the opening
  with "Something new or better" and "Something is broken"; bubbles with a
  "change" link on each of the person's answers; the typing box that always
  works; "Close" in the wizard's own header with "Throw it away", "Keep it
  for later", "Stay"; the review card with `audience` and "Back to the talk";
  "File it on GitHub" apart from the chat's buttons; the sign-in button that
  opens part 2's `/auth/frame` in a pop-up with a fresh challenge.

- [ ] Tests: `the_page_names_no_label`, `file_it_is_not_among_the_chips`,
  `typing_yes_does_not_file`, `discard_all_asks_with_the_count`,
  `close_says_nothing_was_filed`, `cannot_file_is_said_before_starting`, `the_page_takes_a_code_only_from_the_landing_origin`;
  in `wizard.test.html`, the dock's width and a phone's without sideways
  scroll, light and dark.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 7: the hand-off to the ticket page (after #429)

**Files:**
- Modify: `crates/foreman/src/web.rs` (the ticket page's routes `GET
  /<f>/ticket/<n>` and `/api/<f>/ticket/<n>/...`), `crates/foreman/assets/ticket.js`
- Modify: `crates/wizard/assets/wizard.js`
- Test: `crates/foreman/tests/web.rs`, `crates/wizard/tests/pages.rs`

**Interfaces:**
- Consumes: part 2's frame session, part 3's actions.
- Produces: `GET /<f>/ticket/<n>?frame=1` sends `frame-ancestors <the
  factory's dashboard origin>` and takes the frame session header instead of
  the cookie; its stream is a `fetch` stream. Withdraw and "Change it" in the
  ticket page's chat, shown when `who` says so. After filing, the wizard's
  frame goes to that page, which opens with "Filed as #N. Nothing is being
  worked on yet." and "Ask for a plan", "Change it", "Withdraw".

- [ ] Tests: `only_the_frame_form_of_the_ticket_page_is_framable`,
  `the_framed_ticket_page_refuses_a_cookie_alone`,
  `withdraw_is_not_offered_while_a_turn_runs`,
  `after_filing_the_frame_shows_the_ticket`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 8: the host, the panel and the concierge

**Files:**
- Create: `crates/industry/src/wizard.rs`, `deploy/wizard/industry-wizard.service`
- Modify: `crates/industry/src/main.rs` (`industry wizard create`),
  `deploy/install`, `scripts/pack-release.sh`, `crates/industry/src/host/names.rs`
- Modify: `crates/concierge/src/tools.rs`, `src/turn.rs`, `src/system.md`
- Modify: `docs/specs/2026-10-30-concierge.md`,
  `docs/specs/2026-11-05-ticket-state.md`, the operating docs
- Test: `crates/industry/tests/wizard.rs`, `crates/concierge/tests/tools.rs`

**Interfaces:**
- Consumes: part 1's `PanelSet`, part 2's settings.
- Produces:
  - `industry wizard create`, patterned on `concierge create` in the
    unmerged `concierge-host` branch: the container and unit, the wizard's
    name beside the dashboard's, `INDUSTRY_WIZARD_KEY` in Secrets, and on
    every run `tehas panel set ticket --label "New ticket" --url
    <wizard.url>/f/<factory>` for each factory with `wizard(f)` true, and
    `tehas panel clear ticket` for each with it false. A factory without the
    `panels` feature is skipped and named.
  - The concierge's `propose_issue` tool is removed. A new tool
    `offer_wizard {}` shows the visitor a card "Open the ticket wizard",
    linking to the wizard for the same factory.
  - The ticket state spec: the framing rule names part 7's exception, and
    Withdraw and "Change it" are added to the ticket page.
  - The concierge spec: its filing is replaced by the wizard.

- [ ] Tests: `create_sets_the_panel_on_each_factory_with_the_wizard_on`,
  `create_clears_it_where_it_is_off`, `a_factory_without_panels_is_named_and_skipped`,
  `a_bad_setting_stops_create_before_any_machine`,
  `the_concierge_has_no_tool_that_drafts`, `offer_wizard_links_the_same_factory`.
- [ ] Implement, `scripts/verify.sh`, commit.

## Left open

- Whose `vipune` store the wizard reads on the host (spec, "Left to the
  builder"). Part 4 runs `vipune` with its default database. Before part 8
  ships, the owner decides whether the host gets the team's store and how it
  is kept in step.
