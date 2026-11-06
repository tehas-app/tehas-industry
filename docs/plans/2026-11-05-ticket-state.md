# Ticket state in industry: implementation plan

> **For agentic workers:** each part below is one issue and one pull request
> from main, sized for one cycle. Use superpowers:subagent-driven-development
> or superpowers:executing-plans within a part. Steps use checkbox syntax.

**Goal:** a managed factory's tickets have one state in industry, are worked
from a ticket page with a per-person chat and a read-only logbook, carry
GitHub's own fields, and are released in named milestones; every person signs
in with GitHub.

**Architecture:** the decisions are pure functions in `crates/queue` (state,
label and field changes, milestone names), beside `queue::pick`. Foreman
(`crates/foreman`) reads GitHub, stores state, history and chats in its store,
serves the pages and writes to GitHub as the signed-in person. tehas is not
changed.

**Tech stack:** Rust, rusqlite, hyper as foreman uses it today, plain
JavaScript pages on the beesknees26 tokens of `crates/foreman/assets/theme.css`.

**Spec:** `docs/specs/2026-11-05-ticket-state.md` (PR #423), with mockups in
`docs/specs/2026-11-05-ticket-state/`.

## Global constraints

- tehas is unchanged; labels keep tehas's meaning (AGENTS.md rule 1).
- `[foreman] tickets` is `"managed"` or `"labels"`; unset is `"labels"`; any
  other value stops the settings loading (rule 2).
- No cycle is stopped to hold or lock a ticket (rule 3).
- Every decision is a pure function with its own tests: no network, clock or
  files (rule 4).
- A person's GitHub token lives only in foreman's memory; the App's client
  secret only in industry's Secrets (rule 5).
- A release press opens a pull request; nothing merges on its own (rule 6).
- No label name appears on a page; one table in the code holds the words.
- No new GitHub labels. No `tehas:ready` from this work.
- Plain direct prose in page copy, short sentences, no em dashes.

## Review focus

1. A label a person changes on GitHub while industry holds another state:
   their change stands and is never put back (part 3 test
   `a_persons_label_is_never_undone`).
2. A press that arrives after the state changed in another window (locked,
   waiting, already answered): refused on the server with a plain message
   (part 6 test `a_press_on_a_locked_ticket_is_refused`).
3. A chat reaching another person or another ticket: never (part 6 tests
   `a_chat_is_seen_only_by_its_person`, `a_stream_for_398_carries_nothing_of_399`).
4. Foreman restarted between a release press and its merge: the tag still
   follows the merge (part 8 test `the_tag_follows_a_merge_after_a_restart`).
5. A missing Priority field or Epic type in the organisation: left alone and
   said, not guessed (part 7 test `a_missing_priority_field_changes_nothing`).

## Owner steps, outside any part

- Merge the spec, #423.
- Turn on user authorization for foreman's GitHub App, with the callback
  `https://<landing>/auth/callback`, and put its client id and secret in
  industry's Secrets as `INDUSTRY_FOREMAN_CLIENT_ID` and
  `INDUSTRY_FOREMAN_CLIENT_SECRET` (part 2 needs them to run, not to merge).
- Give the App "Issues: write" and "Pull requests: write" if it lacks them
  (parts 7 and 8).
- Add the Priority issue field and, if wanted, the Epic issue type in the
  organisation (part 7).

## Order

1 and 3 first, from main, in parallel. 2 after 1. 4 after 1 and 3. 5 after 4.
6 after 2, 4 and 5. 7 after 4. 8 after 2 and 3. Each part starts from main
once the parts it waits on have merged: never stacked.

---

### Part 1: the `tickets` setting

**Files:**
- Modify: `crates/settings/src/lib.rs` (`ForemanFile`, `FactoryFile`,
  `Foreman`, `Factory`, `load`)
- Test: `crates/settings/tests/` beside the existing foreman cases

**Interfaces:**
- Produces: `pub enum Tickets { Labels, Managed }` and
  `Settings::tickets(&self, factory: &str) -> Tickets`, the factory's
  `[foreman] tickets` if set, else industry's, else `Labels`.

- [ ] Tests: `tickets_default_to_labels`; `a_factory_overrides_industry`
  (industry `managed`, factory `labels` gives `Labels` for that factory and
  `Managed` for another); `a_bad_tickets_value_stops_loading` (`"auto"` is a
  load problem naming the file and the key).
- [ ] Implement, run `cargo test -p settings`, commit.

### Part 2: GitHub sign-in for all of foreman

**Files:**
- Create: `crates/foreman/src/auth.rs`, `crates/foreman/assets/signin.html`
- Modify: `crates/foreman/src/web.rs` (`App::handle`), `crates/foreman/src/pages.rs`,
  `crates/foreman/src/config.rs`, `crates/foreman/src/presence.rs`
- Test: `crates/foreman/tests/auth.rs` (new), `crates/foreman/tests/web.rs`,
  `crates/foreman/tests/pages.rs`

**Interfaces:**
- Produces: `auth::Sessions` (in memory: random session id to
  `Person { login: String, token: String }`), `Sessions::person(&self,
  cookie: Option<&str>) -> Option<Person>`, routes `GET /auth/signin`,
  `GET /auth/callback`, `POST /auth/signout`. Every other route asks
  `person()` first.
- Consumes: the client id and secret from `config.rs`, read from the Secrets
  names above; foreman refuses to start without them.

- [ ] Tests: `every_route_without_a_session_is_the_signin_page` (each GET of
  pages.rs's page list answers 200 with the sign-in page);
  `json_and_streams_without_a_session_are_401` (`/usage.json`, `/live`,
  `/api/<f>/queue`); `the_callback_with_a_bad_state_is_400`;
  `a_signed_in_person_gets_the_page` (fake GitHub token exchange);
  `a_token_is_never_in_the_store_or_a_log`; `signout_forgets_the_session`;
  `the_signin_page_has_the_logo_and_one_button` (pages.rs, both modes).
  Built in #443 with a sign-in per site and host-only cookies; no page may
  be framed (the Tokens item is dropped).
- [ ] The viewer name of presence.rs shows the login; nothing that writes
  uses the typed name again.
- [ ] Implement, `scripts/verify.sh`, commit. Note in the PR the owner step.

### Part 3: ticket state as a pure function

**Files:**
- Create: `crates/queue/src/ticket.rs`
- Modify: `crates/queue/src/lib.rs`
- Test: `crates/queue/tests/ticket.rs` (new)

**Interfaces:**
- Produces:
  - `pub enum Ticket { Queued, Running, Planning, Refreshing, Held { reason: String, waited_on: Vec<u64> }, Waits(Vec<u64>), Question, NeedsPerson, InReview, Done, NotReady }`
  - `pub enum Source { Factory, Person(String), App }`
  - `pub enum Action { Start, Hold { reason: String }, Release, ToTop, Retry, Plan, Refine, Answer { choice: String } }`
  - `pub struct Step { pub ticket: Ticket, pub add: Vec<&'static str>, pub remove: Vec<&'static str>, pub comment: Option<String> }`
  - `pub fn read(labels: &BTreeSet<&str>, waits: &[u64], hold: Option<&Hold>) -> Ticket`
  - `pub fn act(now: &Ticket, action: &Action, by: &str) -> Result<Step, String>`
    (the `Err` is the plain sentence the page shows)
  - `pub fn words(label: &str, by: Option<&str>) -> String`, the one table of
    plain words ("janit assigned this to be worked on").
  - `pub const HOLD_MARKER: &str = "<!-- industry:hold -->"` and
    `pub fn hold_live(comments: &[(u64, &str)], ready_added_after: Option<u64>) -> Option<Hold>`.

- [ ] Tests: `read_matches_github_state_for_every_fixture` (the same issues
  as `crates/foreman/tests/github.rs` give the same answers as
  `github::state`, plus Held); `a_persons_label_is_never_undone`;
  `a_running_ticket_cannot_be_held`; `holding_a_blocked_ticket_removes_blocked_and_keeps_its_blockers`;
  `release_puts_ready_and_blocked_back`; `nothing_starts_a_ticket_that_waits`
  (Start, Retry, Plan, Refine are `Err` naming the blockers);
  `a_locked_ticket_takes_no_action` (Running, Planning, Refreshing);
  `a_question_between_turns_takes_an_answer`; `a_hold_is_live_until_ready_comes_after_it`;
  `words_never_name_a_label` (no output of `words` contains `tehas:`, except
  the hold comment, which names `tehas:ready`).
- [ ] Implement, `cargo test -p queue`, commit.

### Part 4: state, history and label events in foreman

**Files:**
- Modify: `crates/foreman/src/store.rs` (tables `tickets`, `ticket_history`,
  `holds`), `crates/foreman/src/github.rs` (`ISSUES_QUERY` reads timeline
  `LabeledEvent` and `UnlabeledEvent` with actor and time, and comments with
  the hold marker), `crates/foreman/src/watch.rs` (sync writes state through
  `queue::ticket::read`)
- Test: `crates/foreman/tests/store.rs`, `crates/foreman/tests/github.rs`,
  `crates/foreman/tests/watch.rs`, fixtures in `crates/foreman/tests/fixtures/`

**Interfaces:**
- Consumes: part 1 `Settings::tickets`, part 3 `read`, `hold_live`, `words`.
- Produces: `Store::ticket(&self, factory: &str, issue: u64) -> Option<(Ticket, Vec<HistoryRow>)>`,
  `Store::set_ticket(...)`, `HistoryRow { at: i64, before: String, after: String, source: Source, what: String }`.

- [ ] Tests: `a_labels_factory_gets_no_rows`; `a_sync_records_who_set_a_label`;
  `the_app_s_own_next_is_the_queue_s`; `a_lost_store_is_rebuilt_from_github`
  (holds included); `an_older_store_opens_and_gains_the_tables`;
  `a_hand_set_next_is_a_pin_and_is_not_removed` (changes `queue::labels`'
  caller for managed factories only).
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 5: holds on GitHub and the millwright

**Files:**
- Modify: `skills/millwright/SKILL.md`, `skills/millwright/scripts/queue`,
  `skills/millwright/scripts/reserved`, and the test in
  `skills/millwright/scripts/test.sh`; move the hold check into Rust in
  `crates/millwright` if the script holds logic (AGENTS.md style).
- Test: `crates/millwright/tests/` for the hold reading.

**Interfaces:**
- Consumes: part 3 `HOLD_MARKER`, `hold_live`.

- [ ] Tests: `a_held_issue_is_never_readied_by_the_millwright` (retry, feed and
  epic parts); `a_released_issue_is_readied_again_as_before`.
- [ ] Implement, `scripts/verify.sh`, commit.

### Part 6: the ticket page

**Files:**
- Create: `crates/foreman/assets/ticket.html`, `ticket.js`, `ticket.css`,
  `ticket.test.html`, `crates/foreman/src/ticket_chat.rs`
- Modify: `crates/foreman/src/web.rs` (routes `GET /<f>/ticket/<n>`,
  `GET /api/<f>/ticket/<n>`, `GET /api/<f>/ticket/<n>/events`,
  `POST /api/<f>/ticket/<n>/say`, `POST /api/<f>/ticket/<n>/act`),
  `crates/foreman/src/store.rs` (table `ticket_chat`, keyed by factory, issue
  and login), `crates/foreman/src/pages.rs`
- Test: `crates/foreman/tests/web.rs`, `pages.rs`, `store.rs`, `serve.rs`

**Interfaces:**
- Consumes: part 2 `Person`, part 3 `act`, `words`, part 4 `Store::ticket`.
- Produces: the page as the mockups draw it: the chat (per person, about this
  ticket only), the logbook (the issue's comments, read only), the lock line
  for Running, Planning and Refreshing, the waits line for an epic's part.

- [x] Tests: `a_chat_is_seen_only_by_its_person`;
  `a_stream_for_398_carries_nothing_of_399`; `add_to_logbook_posts_one_comment_as_the_person`;
  `a_press_on_a_locked_ticket_is_refused`; `a_waiting_part_cannot_be_started`;
  `a_decision_by_anyone_shows_in_every_chat`; `the_logbook_has_no_box_and_no_buttons`;
  `the_page_names_no_label`; `an_issue_number_out_of_range_is_400_and_unknown_is_404`;
  `a_labels_factory_shows_the_page_without_actions`; in `ticket.test.html`,
  phone and wide layouts without sideways scroll.
- [x] The assistant in the chat: a shift as `session.rs` runs one, scoped to
  the ticket, whose tools read this ticket, other tickets and their comments
  (read only), and the run's progress (step, time against the factory's
  usual, tokens, last activity). Tests: `the_assistant_has_no_tool_that_writes`,
  `the_assistant_reads_another_ticket_but_acts_only_on_this_one`.
  Built as `crates/foreman/src/assistant.rs`: a turn per message in Rust with
  three tools (`read_ticket`, `run_progress`, `propose`), not a pi process,
  for the reasons the concierge spec gives under "Why not pi". The model is
  reached through the relay (`serve --relay`). The time is shown without a
  usual to compare with, as "The progress line" settles.
- [x] Implement, `scripts/verify.sh`, commit. Split the assistant into its own
  pull request if the page alone fills a cycle.

### Part 7: GitHub's own fields

**Files:**
- Create: `crates/queue/src/fields.rs`
- Modify: `crates/foreman/src/github.rs`, `crates/foreman/src/watch.rs`
- Test: `crates/queue/tests/fields.rs`, `crates/foreman/tests/github.rs`

**Interfaces:**
- Produces: `pub fn fields(title: &str, place: &Place, now: &Fields, options: &Options) -> Changes`
  with type (Feature, Bug, Task, Epic when defined), priority (Urgent, High,
  Medium, Low by the field's own options), blocked-by links. Pure half in its
  own pull request. No assignee, by the owner's choice (GitHub takes no App bot
  as an assignee, see #430).

- [x] Tests: `feat_is_feature_fix_is_bug_the_rest_task`; `a_type_set_by_hand_is_kept`;
  `a_missing_priority_field_changes_nothing`; `an_epic_s_order_becomes_blocked_by`
  (#439); foreman's read and write in `crates/foreman/tests/fields.rs`.
- [x] First step, before code: check that GitHub takes the App's bot account
  as an assignee. It does not (404 for `tehas-app-bot[bot]`, 2026-11-05);
  commented on #430 for the owner.
- [x] Implement, `scripts/verify.sh`, commit.

### Part 8: milestones

**Files:**
- Create: `crates/queue/src/milestone.rs`, `crates/queue/src/names/animals.txt`,
  `crates/queue/src/names/adjectives.txt` (from the spec's lists),
  `crates/foreman/assets/milestones.html`, `milestones.js`
- Modify: `crates/settings/src/lib.rs` (a per-factory `[release]`: the files
  and the version pattern), `crates/foreman/src/web.rs`, `crates/foreman/src/github.rs`
- Test: `crates/queue/tests/milestone.rs`, `crates/foreman/tests/web.rs`,
  `crates/settings/tests/`

**Interfaces:**
- Produces: `pub fn next_name(history: &[(String, String)], version: &str) -> (String, String)`
  (adjective, animal; neither in the last 50 names; the same history and
  version give the same name), `pub fn next_version(latest: &str, major: bool) -> String`,
  `pub fn bump(files: &[(String, String)], pattern: &str, version: &str) -> Result<Vec<(String, String)>, String>`.

- [x] The Milestones view is served by foreman: the current and next
  milestone side by side, open epics in neither, progress, "Pull in", "Make
  it a major" (with a confirmation naming the version), "Release a patch",
  "Release the minor". It is not framed in the factory's dashboard: no page
  of foreman may be framed (owner, 2026-11-05, #447), so it is
  `/factory/<f>/milestones` on the landing site, linked from the factory's
  page.
- [x] Tests: `the_lists_hold_200_each_without_repeats`;
  `no_word_repeats_within_50`; `the_same_history_gives_the_same_name`;
  `a_patch_keeps_the_minor_s_name`; `a_major_only_on_a_persons_press`;
  `there_is_always_a_current_and_a_next`; `a_closed_bug_joins_the_current_milestone`;
  `a_release_press_opens_a_bump_pull_request_as_the_person`;
  `the_tag_follows_a_merge_after_a_restart`; `a_factory_without_release_settings_shows_no_buttons`.
- [x] Implement, `scripts/verify.sh`, commit.
