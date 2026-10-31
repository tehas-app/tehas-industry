# Chat shifts: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The chat's agent hands over to a fresh agent every `shift_hours`, or once its context reaches `shift_context_tokens`, without showing in the chat, and stale lessons are retired with no person asking.

**Architecture:** The pure pacer decides when a shift ends and holds everything while the outgoing agent writes its handover. The keeper takes that turn's reply instead of chat lines, stops pi through its stdin, starts a new pi and gives it the handover through the path `Input::Resumed` already uses. Stale lessons are a step of the improve review plus two `mw-mem` commands, with no pacer or keeper code.

**Tech Stack:** Rust 2024 as the workspace has it (tokio, serde_json, rusqlite). Bash only where `mw-mem` already is bash.

**Spec:** `docs/specs/2026-10-30-chat-shifts.md`

**Parts and pull requests:** Part A (task 1), Part B (task 2), Part C (tasks 3 to 7). Each part is one pull request to `main`, opened after the previous one merged. Do not stack them: stacked pull requests here have merged into an old base and missed `main`. Part C needs Part B's settings.

## Global Constraints

- Gate: `scripts/verify.sh` passes before every pull request (names, format, clippy `-D warnings`, tests). The gate is the owner's; no task changes it. Run `skills/millwright/scripts/test.sh` by hand for Part A: the gate does not run it.
- No installation names and no private addresses in any file, commit message or branch (`scripts/check-generic.sh --messages main..HEAD`). Examples use `acme`, `acme-web` and the documentation ranges.
- Fail closed (AGENTS rule 2): a bad setting refuses before anything starts.
- The pacer stays pure: no clock, network or files (AGENTS rule 4). The time comes in `Tick` and `Down`.
- No shift change stops a run. Never stop a running cycle (AGENTS rule 3).
- Nothing merges on its own (AGENTS rule 6). The owner merges each pull request.
- No secret in any record, log or command line (AGENTS rule 5). The shift record is mode 600, as the transcript is.
- No millwright word in the keeper's or pacer's shift logic. Its prompts arrive in the `Shift` value.
- The `Shift` value stays plain data: no trait, no role, no `Option` for "no shifts".
- No new jq program. Style: plain prose, short sentences, no em dashes; comments say why.
- Values from the spec: `shift_hours` default 8, range 1 to 24. `shift_context_tokens` default 56000, 16000 up, below `contextWindow - 16384`. Floor 30 minutes. Short shift under 60 minutes. Hold 10 minutes. Handover 8000 characters. Grace 5 seconds. Three short shifts in a row give the note.

## Review Focus

1. **A quiet factory at a routine change:** the agent has nothing to hand over and replies `NOTHING_NEW`. Nothing shows in the chat, and the new agent still gets the instruction to stay quiet. Test: `nothing_new_as_a_handover_is_silent` (Task 6).
2. **A message typed during the hold** is not sent to the outgoing agent and is not lost, and the new agent reads it once, not also in the last chat lines. Test: `a_message_typed_in_the_hold_reaches_the_new_agent_once` (Task 6).
3. **A model that sends no usage** gives readings of zero. Only the hours end a shift, nothing breaks, and the record shows `peak: 0`. Tests: `a_reading_skips_zero_error_and_aborted` (Task 3), `zero_context_never_ends_a_shift` (Task 5).
4. **A steady run of events** keeps the pacer busy on every tick. The shift still happens at a settle, before what waited. Test: `a_shift_due_at_a_settle_goes_before_what_waited` (Task 5).
5. **pi will not exit** when its stdin closes. It is killed after the grace, and the chat carries on. Test: `a_pi_that_ignores_its_stdin_closing_is_killed` (Task 7).

---

## Part A: stale lessons

### Task 1: `lesson stale`, `lesson keep` and the review's step

**Files:**
- Modify: `skills/millwright/scripts/mw-mem`
- Modify: `skills/millwright-improve/SKILL.md` ("In the chat" section)
- Modify: `skills/millwright/references/learning.md` ("Lessons" list)
- Test: `skills/millwright/scripts/test.sh`

**Interfaces:**
- Produces: `mw-mem lesson stale <days>`, printing `#<id> | <last_seen> | <topic> | <rule> | <why>` one a line, at most 20, oldest first. `mw-mem lesson keep <id>`, exit 1 when the lesson is not this factory's.

- [ ] **Step 1: Write the failing tests** in `test.sh`, after the existing lesson cases, with lessons aged by `sqlite3 "$MW_MEMORY" "update lessons set last_seen = ..."`. One `check` each:
  - `lesson stale lists an old factory lesson`
  - `lesson stale leaves out a young lesson`
  - `lesson stale leaves out other scopes` (global, industry and trait lessons, all old)
  - `lesson stale leaves out another factory's lesson`
  - `lesson stale leaves out a retired lesson`
  - `lesson stale lists an old adopted lesson`
  - `lesson stale lists at most 20, oldest first`
  - `a kept lesson is not listed again until it ages`
  - `lesson keep refuses another factory's lesson` (exit 1)
  - `lesson stale takes a number of days` (a word exits 64)
  - `an older memory gains reviewed_at and keeps its rows`: build a `lessons` table without the column, run any command, assert the column exists and the rows are there.
  - `the usage text still names every command`: `m nosuch 2>&1 | grep -c 'lesson keep'` is 1.

- [ ] **Step 2: Run them to see them fail**

Run: `skills/millwright/scripts/test.sh`
Expected: the new cases print `FAIL`.

- [ ] **Step 3: Add the column.** `reviewed_at TEXT` in `lessons_ddl`. `schema_flags` prints a fourth flag for it. `migrate` compares to `1111` in both places it compares to `111`, and adds the `ALTER TABLE lessons ADD COLUMN reviewed_at TEXT` step before the copy of `lessons`. The copy's two column lists gain `reviewed_at`.

- [ ] **Step 4: Add the commands** under `lesson)`. The cutoff is `strftime('%Y-%m-%dT%H:%M:%SZ','now','-<days> days')`. `stale` selects `scope = 'factory' AND industry = $I AND factory = $F AND status != 'retired' AND last_seen < cutoff AND (reviewed_at IS NULL OR reviewed_at < cutoff)`, `ORDER BY last_seen, id LIMIT 20`. `keep` updates with the same factory test and exits 1 on `changes() = 0`.

- [ ] **Step 5: Add both to the header comment, and widen `usage()`'s `sed -n '6,51p'`** to the header's new last line. That range is fixed: new lines fall off it otherwise.

- [ ] **Step 6: Run the tests**

Run: `skills/millwright/scripts/test.sh`
Expected: every case `ok`, exit 0.

- [ ] **Step 7: Add the step to the skill.** A bullet in "In the chat" of `millwright-improve/SKILL.md`, with the rules of the spec's "Stale lessons": `lesson stale 14`; retire only with named evidence, then `mw-mem act 0 lesson-retired "#<id>: <the evidence>"`; otherwise `lesson keep`; when unsure, keep; never delete, never edit the skill. In `learning.md`, one line each for `lesson stale` and `lesson keep`.

- [ ] **Step 8: Run the gate and open the pull request**

Run: `scripts/verify.sh`
Expected: every line `ok`. Then commit, push and open a pull request, and stop.

---

## Part B: the settings

### Task 2: `shift_hours` and `shift_context_tokens`

**Files:**
- Modify: `crates/settings/src/lib.rs` (module doc near line 64, `Chat`, `ChatFile`, `chat()`, a new `context_window` beside `model_ids`)
- Modify: `docs/specs/2026-10-29-millwright-chat.md` (its settings, one line pointing at the shifts spec)
- Test: `crates/settings/tests/settings.rs`
- Modify for the new fields: the `settings::Chat` literals in `crates/settings/tests/settings.rs:1169`, `crates/industry/tests/gate.rs:14`, `crates/industry/tests/create.rs:1543`, `crates/gateway/tests/config.rs:294`

**Interfaces:**
- Produces: `settings::Chat { shift_hours: u32, shift_context_tokens: u64, .. }`. `pub const SHIFT_HOURS_DEFAULT: u32 = 8`, `SHIFT_HOURS_MAX: u32 = 24`, `SHIFT_CONTEXT_TOKENS_DEFAULT: u64 = 56000`, `SHIFT_CONTEXT_TOKENS_MIN: u64 = 16000`, `PI_RESERVE_TOKENS: u64 = 16384`.

- [ ] **Step 1: Update the fixtures.** `CHAT_MODELS` and the models at `settings.rs:1513` gain `"contextWindow":262144` on the chat's model. Any other `[chat]` fixture with its own `models.json`, such as `crates/industry/tests/host_settings.rs`, gets the same. Those that use `example/models.json` already have it.

- [ ] **Step 2: Write the failing tests** in `settings.rs`, with `chat_repo()` and `refused` as the `pass_minutes` tests do:
  - `chat_shifts_default_to_eight_hours_and_56000`
  - `chat_shift_hours_range`: `0` and `25` refused, naming `chat shift_hours`
  - `chat_shift_context_tokens_floor`: `15999` refused, naming `chat shift_context_tokens`
  - `chat_shift_limit_must_sit_below_the_window`: with `contextWindow` 72384, `56000` refused and `55999` loads
  - `chat_model_needs_a_context_window`: refused, naming the model and `contextWindow`
  - `chat_keys_are_still_exact`: an unknown key such as `shift_min_minutes` is refused

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p settings --test settings chat_`
Expected: does not compile, or the new cases fail.

- [ ] **Step 4: Implement.** Both optional in `ChatFile`. `fn context_window(models: &str, id: &str) -> Option<u64>` reads the model's `contextWindow` as `model_ids` reads ids. In `chat()`, check the ranges, and in the `Some(g)` arm check the limit against the window. A problem is pushed the way the others are, so `industry settings check` lists it. Add both to the module doc's `[chat]` block.

- [ ] **Step 5: Run the gate**

Run: `scripts/verify.sh`
Expected: every line `ok`. `crates/chat/tests/serve.rs` passes unchanged because it reads `example/models.json`.

- [ ] **Step 6: Commit, push, open the pull request, and stop.** Its body says that a settings repository whose `chat.model` has no `contextWindow` must add it before upgrading. `industry settings check` refuses until then.

---

## Part C: shifts

### Task 3: The context reading and the turn's reply

**Files:**
- Modify: `crates/chat/src/rpc.rs`
- Test: `crates/chat/tests/rpc.rs`

**Interfaces:**
- Produces: `FromPi::Context(u64)`. `Turn::reply(&self) -> Option<&str>`: the turn's last non-empty segment, trimmed. It does not filter `NOTHING_NEW`, so the keeper can tell it from no text. `Turn::lines` uses it and filters as it does today.

- [ ] **Step 1: Write the failing tests** in `tests/rpc.rs`:
  - `a_reading_is_the_total`: an assistant `message_end` with `totalTokens: 1748` parses to `FromPi::Context(1748)`
  - `a_reading_falls_back_to_the_sum`: `totalTokens` 0 with input 1000, output 50, cacheRead 29000 gives `Context(30050)`
  - `a_reading_skips_zero_error_and_aborted`: all-zero usage, `stopReason: "error"` and `stopReason: "aborted"` each parse to `FromPi::Other`
  - `only_the_assistant_gives_a_reading`: a `user` and a `system` `message_end` parse to `FromPi::Other`
  - `the_fixture_gives_its_readings`: `pi-turn.jsonl` gives `[1710, 1748]`
  - `reply_is_the_last_thing_said`: `Turn::reply` returns the last non-empty segment, returns `NOTHING_NEW` as it stands, and returns `None` for no text
  - `a_turn_with_a_reading_gives_the_same_lines`: `Context` pushed to a `Turn` changes nothing

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test rpc`
Expected: does not compile (`FromPi::Context` missing).

- [ ] **Step 3: Implement.** In `parse`, a `message_end` arm for role `assistant`, by the spec's rule. Add `Context` to the no-op arm of `Turn::push`. In `session.rs`, `FromPi::Context(_)` falls to the existing `e => self.turn.push(e)` arm for now.

- [ ] **Step 4: Run them**

Run: `cargo test -p chat --test rpc`
Expected: PASS.

- [ ] **Step 5: Commit** with the message `chat: read the context from pi's records`.

### Task 4: The `Shift` value and the millwright's prompts

**Files:**
- Create: `crates/chat/src/shift.rs` (and `pub mod shift;` in `lib.rs`)
- Modify: `crates/chat/src/system.md`
- Test: `crates/chat/tests/shift.rs`

**Interfaces:**
- Produces, in `chat::shift`:
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct Shift { pub hours: u32, pub context_tokens: u64, pub handover_prompt: &'static str, pub first_prompt: &'static str }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Why { Hours, Context }` with `pub fn as_str(self) -> &'static str` (`"hours"`, `"context"`)
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct ShiftEnd { pub why: Why, pub minutes: i64, pub peak: u64, pub start_size: Option<u64> }`
  - `pub const SHIFT_FLOOR_SECONDS: i64 = 1800`, `SHIFT_SHORT_SECONDS: i64 = 3600`, `HANDOVER_SECONDS: i64 = 600`, `HANDOVER_MAX: usize = 8000`, `STOP_GRACE_SECONDS: u64 = 5`, `SHORT_ALLOWED: u32 = 3`
  - `pub const SHORT_NOTE: &str = "Shifts are ending early. The context limit may be too low."`
  - `pub const NO_HANDOVER: &str = "Millwright changed shift without a handover."`
  - `pub const NOTHING_TO_HAND_OVER: &str = "Nothing to hand over."`
  - `pub fn cut(text: &str) -> &str`: at most `HANDOVER_MAX` characters, on a character boundary
  - `pub fn record(end: &ShiftEnd, ended: i64, handover: Option<&str>) -> String`: one JSON line, no trailing LF
  - `pub fn millwright(hours: u32, context_tokens: u64) -> Shift`

- [ ] **Step 1: Write the failing tests** in `tests/shift.rs`:
  - `cut_keeps_a_short_text`
  - `cut_stops_at_the_cap`
  - `cut_never_splits_a_character`: 8001 of `ä` gives 8000 of them
  - `a_record_is_one_line_of_json`: it parses, with `ended`, `minutes`, `why`, `peak`, `start_size` and `handover`
  - `a_record_without_a_handover_says_null`
  - `the_handover_prompt_asks_for_each_part`: it names the four parts of the spec's list, states the value of `HANDOVER_MAX`, forbids subagents, and says the reply is read only by the next agent
  - `the_first_prompt_allows_an_urgent_reply`: it holds `NOTHING_NEW` and "urgent", and says a message from the administrator gets an answer
  - `system_says_how_to_regain_the_skill`: `session::SYSTEM` tells the agent to read the skill again and names a handover

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test shift`
Expected: does not compile.

- [ ] **Step 3: Implement `shift.rs`.** `serde_json::json!` for `record`. The prompts are `const`s with the contents of the spec's "The handover" and "The change". Reword the opening of `system.md` and add its two lines. Its rules are otherwise unchanged.

- [ ] **Step 4: Run them**

Run: `cargo test -p chat --test shift`
Expected: PASS.

- [ ] **Step 5: Commit** with the message `chat: the shift value and the millwright's prompts`.

### Task 5: The pacer, and handing it the shift

**Files:**
- Modify: `crates/chat/src/pacer.rs`
- Modify: `crates/chat/src/session.rs` (`Session::start`, the action arms)
- Modify: `crates/chat/src/main.rs` (`ready`, `serve`)
- Test: `crates/chat/tests/pacer.rs`
- Modify for the new arguments: `Pacer::new` in `crates/chat/tests/pacer.rs` (5 sites), `Session::start` at `crates/chat/tests/session.rs:129,192,597`

**Interfaces:**
- Consumes: everything of Task 4, and `settings::Chat::{shift_hours, shift_context_tokens}` (Task 2).
- Produces, in `chat::pacer`:
  - `Pacer::new(schedule: Schedule, shift: Shift)`
  - `Input::Context(u64)`
  - `Action::Handover(String)`: send this prompt; its turn is not for the chat
  - `Action::EndShift(ShiftEnd)`: stop pi and start the next agent
  - `Action::Note(String)`: show this note
- Produces: `Session::start(spec, store, schedule, shift: Shift, notify)`.

- [ ] **Step 1: Write the failing tests** in `tests/pacer.rs`, with a helper `shift()` giving hours 8, 56000, and test prompts. Each asserts `on(..)` exactly:
  - `hours_end_a_shift_when_idle`
  - `the_context_ends_a_shift_after_the_floor`: reading 56000 at minute 31 gives `Action::Handover`
  - `the_context_waits_for_the_floor`: reading 56000 at minute 29 gives the pass, not the hold
  - `hours_ignore_the_floor`: hours 1, no reading
  - `zero_context_never_ends_a_shift`: no reading, past the floor, no hold
  - `a_shift_waits_for_a_run`
  - `a_shift_waits_for_reports_owed`
  - `the_report_goes_before_the_shift`
  - `the_shift_goes_before_the_pass`
  - `the_shift_goes_before_a_slower_job`
  - `a_shift_due_at_a_settle_goes_before_what_waited`: an event waits, `TurnEnd` gives `Handover`, not the event
  - `a_report_due_at_a_settle_goes_before_the_shift`
  - `the_hold_ends_at_the_settle`: `TurnEnd` gives `EndShift` with `why`, `minutes`, `peak` and `start_size`
  - `reports_owed_keep_the_hold`: `TurnEnd` with `Jobs(1)` gives nothing, then `Jobs(0)` and `TurnEnd` give `EndShift`
  - `the_timeout_ends_the_hold`: a tick 10 minutes on gives `EndShift`; a tick at 9 gives nothing
  - `admin_in_the_hold_sends_nothing`
  - `a_stranded_steer_in_the_hold_sends_nothing`
  - `events_in_the_hold_follow_the_first_prompt`: after `EndShift`, `Resumed("first")` gives `prompt("first")`, and its `TurnEnd` gives the event
  - `a_message_kept_for_the_new_agent_joins_the_first_prompt`: after `EndShift`, `Admin("m")` then `Resumed("first")` give `prompt("first\n\nm")`
  - `a_change_adds_no_stop`: ten changes, then four `Down`s within the hour restart
  - `an_exit_in_the_hold_is_a_stop`: `Down` gives `Restart`, then `Resumed` starts a normal shift with no `EndShift`
  - `the_pacer_gives_up_in_the_hold_as_ever`: the fifth `Down` gives `GiveUp`, and later ticks give nothing
  - `the_clocks_carry_over_a_change`: the report keeps its hour and no pass runs early
  - `a_new_agent_reads_zero`: the old reading does not end the next shift
  - `start_size_is_the_reading_as_the_first_pass_settles`: a first prompt, a report, then a pass, and `EndShift` carries the reading from that pass's settle
  - `start_size_is_none_with_no_pass`
  - `three_short_shifts_give_one_note`: the third gives `Action::Note(SHORT_NOTE)`, a fourth and fifth give none
  - `a_long_shift_resets_the_count`
  - `an_hours_shift_resets_the_count`

- [ ] **Step 2: Run them to see them fail**

Run: `cargo test -p chat --test pacer`
Expected: does not compile.

- [ ] **Step 3: Implement the pacer.** New fields: `shift`, `clock: i64`, `context: u64`, `peak: u64`, `start_size: Option<u64>`, `shift_start: Option<i64>`, `holding: Option<(i64, Why)>`, `first_pass: bool` (a first pass is running), `short: u32`, `warned: bool`. `Action` keeps its derives.

  - `Tick(now)` sets `clock`, and sets `shift_start` if pi is up and it is `None`. While holding, it ends the hold at `HANDOVER_SECONDS`.
  - `idle()` also needs `holding` to be `None`.
  - `job(now)` keeps the report first, then returns `None` while a shift is due. It sets `first_pass` when it returns `PASS_PROMPT` with `start_size` unset.
  - `TurnEnd` at `jobs == 0` takes `start_size` from `context` if `first_pass`, and ends the hold if holding.
  - `Admin` while holding does nothing, after the `!self.up` branch.
  - `Down` clears `holding`. `up()` clears `context`, `peak`, `start_size`, `first_pass`, `shift_start` and `holding`.

  At the end of `on`, before `flush`, run the step below. It is the one algorithm the tests do not fully fix:

  ```rust
  fn shift_step(&mut self) -> Option<Action> {
      if !self.idle() {
          return None;
      }
      let why = self.shift_due()?;
      if self.report_due(self.clock) {
          self.last_report = Some(self.clock);
          return Some(self.prompt(REPORT_PROMPT.to_string()));
      }
      self.holding = Some((self.clock, why));
      self.running = true;
      Some(Action::Handover(self.shift.handover_prompt.to_string()))
  }
  ```

  Ending the hold sets `up = false`, `running = false`, `jobs = 0`, updates `short` (a `Context` shift under `SHIFT_SHORT_SECONDS` adds one, any other resets it), and returns `EndShift`, followed by `Note(SHORT_NOTE)` the first time `short` reaches `SHORT_ALLOWED`.

- [ ] **Step 4: Hand it the shift.** `Session::start` takes `shift` and gives it to `Pacer::new`. The keeper's new arms: `Action::Handover(p)` sends `ToPi::Prompt(p)`, `Action::Note(t)` calls `note`, and `Action::EndShift(_)` does nothing until Task 6. `FromPi::Context(n)` feeds `Input::Context(n)`. `ready` builds the `Shift` once with `shift::millwright`, and `serve` hands a copy to each session. Session tests pass `shift::millwright(8, 56000)`, which never falls due in them.

- [ ] **Step 5: Run them**

Run: `cargo test -p chat`
Expected: PASS, the old tests included.

- [ ] **Step 6: Commit** with the message `chat: the pacer ends a shift and holds through the handover`.

### Task 6: The keeper carries out the change

**Files:**
- Modify: `crates/chat/src/session.rs`
- Modify: `crates/chat/tests/fixtures/fake-pi`
- Test: `crates/chat/tests/session.rs`

**Interfaces:**
- Consumes: `Shift`, `ShiftEnd`, `shift::cut`, `shift::record`, `NO_HANDOVER`, `NOTHING_TO_HAND_OVER` (Task 4), `Action::EndShift` (Task 5), `Turn::reply` (Task 3).

- [ ] **Step 1: Extend `fake-pi`.** A prompt holding `reply-quiet` answers with an assistant `message_start`, a `text_delta` of `NOTHING_NEW`, and `agent_settled`. A prompt `"empty"` answers with `agent_settled` alone. Say so in its header comment. The other behaviours needed are already there: `die` exits, `refuse` is refused, `strand` gives no answer, and any other prompt gives the recorded turn, whose reply is the handover and whose last reading is 1748.

- [ ] **Step 2: Write the failing tests** in `session.rs`. A helper `start_shifting(handover_prompt)` uses `context_tokens: 1000`, so the recorded turn's reading is over the limit, and a `first_prompt` holding `reply-quiet`. Drive the clock with `session.input(Input::Tick(t))`: `Tick(t0)` runs a pass, and after its reply `Tick(t0 + 1801)` is past the floor with no report due. Pick `t0` so no slower job falls between them.
  - `a_change_adds_no_line`: the lines after the pass's reply and after the change are equal, and `starts` reads 2
  - `the_handover_reaches_the_new_pi`: `records-2`'s first record holds `REPLY`, then "Where you left off"
  - `the_record_is_written`: one line in `state/shifts/acme-web.jsonl`, mode 600, with `why` `context`, `peak` 1748 and `handover`
  - `a_change_is_named_in_the_transcript`: a `shift ended` record
  - `nothing_new_as_a_handover_is_silent`: handover prompt holds `reply-quiet`. No note, `records-2` holds `NOTHING_TO_HAND_OVER` and the first prompt, and the record's `handover` is `null`
  - `an_empty_handover_gives_the_note`: prompt `empty`. One note `NO_HANDOVER`, and `records-2` holds the first prompt and the last lines
  - `a_refused_handover_gives_only_that_note`: prompt `refuse`. `NO_HANDOVER` shows and `REFUSED` does not
  - `an_exit_in_the_hold_restarts_as_any_stop`: prompt `die`. The "stopped unexpectedly" note, no `NO_HANDOVER`, no record
  - `a_timeout_stops_pi_and_gives_the_note`: prompt `strand`, then `Tick(t0 + 1801 + 600)`. `NO_HANDOVER`, `starts` reads 2
  - `a_message_typed_in_the_hold_reaches_the_new_agent_once`: prompt `strand`. The message is stored as the web server stores it and `Input::Admin` is sent, then the timeout tick. `records-1` does not hold it, and `records-2`'s first record holds it once
  - `a_steer_unread_at_the_stop_reaches_the_new_agent`: after the pass, `Admin("strand")`, `Tick(t0 + 1801)`, then `Admin("held")`. `records-2` holds `held`

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p chat --test session`
Expected: the new tests fail: `starts` stays 1.

- [ ] **Step 4: Implement the hold in the keeper.** New fields: `shift: Shift`, `handing_over: bool`, `handover: Option<String>`.

  - `feed_all`: `Action::Handover(p)` also sets `handing_over` and clears `handover`. While `handing_over`, `Input::TurnEnd` does not touch `unsettled`, `resent` or `steers`.
  - `on_pi`, `FromPi::TurnEnd`: while `handing_over`, keep `turn.reply()` in `handover` if it has text, and add no line. Feed `TurnEnd` as usual.
  - `on_pi`, `refused`: no `REFUSED` note while `handing_over`.
  - `on_pi`, pi's exit: clear `handing_over` and `handover`, before what it does today.

- [ ] **Step 5: Implement the change** as `async fn end_shift(&mut self, end: ShiftEnd) -> Vec<Input>`, called from the `Action::EndShift` arm, which extends `inputs` with what it returns:

  1. Clear `handing_over`, and call `stop()`.
  2. Take `handover` and apply `shift::cut`. Decide the body: a kept text; `NOTHING_TO_HAND_OVER` for `NOTHING_NEW`, with the record's `handover` `null`; nothing for no text, which also means the note.
  3. Write the record with `OpenOptions` mode 600 into `<state>/shifts/`, creating the folder. On failure `eprintln!` and go on. Write a `shift ended` record to the transcript.
  4. Add each message of `take(unsettled)` to `resent` if it is not there, so `summary` leaves it out, and collect `Input::Admin(m)` for it.
  5. Read `summary()`, then `spawn()`. On failure keep the body in `self.handover`, and return the `Input::Admin`s then `Input::Down(now())`. `spawn_input` puts a kept handover before its summary.
  6. Show the note if there was no text, after `summary`: the note is not news to pi.
  7. Return the `Input::Admin`s, then `Input::Resumed(first)`, where `first` joins `shift.first_prompt`, the body and the summary with blank lines. The order matters: the pacer must hear the messages while it is not up, so they join the prompt.

- [ ] **Step 6: Run them**

Run: `cargo test -p chat --test session`
Expected: PASS, the old session tests included.

- [ ] **Step 7: Commit** with the message `chat: change shift through a handover, and keep a record of it`.

### Task 7: The keeper stops pi in order

**Files:**
- Modify: `crates/chat/src/session.rs` (`stop`)
- Modify: `crates/chat/tests/fixtures/fake-pi`
- Modify: `docs/specs/2026-10-29-millwright-chat.md` (the state folder's contents, and a pointer to the shifts spec)
- Test: `crates/chat/tests/session.rs`

**Interfaces:**
- Produces: `Keeper::stop` closes stdin, waits up to `STOP_GRACE_SECONDS` for the child, then kills it. It keeps the generation bump, so records still on their way are not read.

- [ ] **Step 1: Extend `fake-pi`.** After its read loop ends, it writes `eof-<n>` to the log folder. A prompt `"stubborn"` gives the recorded turn and sets a flag, and with the flag set the fake then loops on `sleep 0.2` instead of exiting. Killing the fake then ends it, with no child left holding its stdout.

- [ ] **Step 2: Write the failing tests** in `session.rs`, using `start_shifting`:
  - `closing_stdin_stops_pi`: after a change, `eof-1` exists. A kill never writes it.
  - `a_pi_that_ignores_its_stdin_closing_is_killed`: prompt `stubborn`. `starts` reads 2 within ten seconds, `pid-1` no longer runs, and the change is otherwise whole.

- [ ] **Step 3: Run them to see them fail**

Run: `cargo test -p chat --test session stdin`
Expected: `closing_stdin_stops_pi` fails: `stop` kills at once.

- [ ] **Step 4: Implement.** Set `self.stdin = None`, then `tokio::time::timeout(Duration::from_secs(STOP_GRACE_SECONDS), child.wait())`, and on timeout `start_kill` and `wait`. `reap` stays as it is for `on_pi`: that pi has already closed its stdout.

- [ ] **Step 5: Run the gate**

Run: `scripts/verify.sh`
Expected: every line `ok`.

- [ ] **Step 6: Commit, push, open the pull request, and stop.** Its body names what only the owner can do: the steps below.

---

## What only the owner can do

None of this blocks the gate. Each blocks what follows it.

1. **Merge.** Part A, then Part B, then Part C, each after the gate. Part C cannot be opened against `main` until Part B has merged.
2. **Before upgrading the chat:** make sure `chat.model` has `contextWindow` in the settings repository's `models.json`, and that `industry settings check` passes. It is not known whether it does today.
3. **Release and deploy**, the usual way.
4. **After the first shifts, read `<state>/shifts/<factory>.jsonl`:**
   - `peak` above 0. If it is 0, the gateway sends no usage and only the hours end a shift.
   - `start_size` well below 56000.
   - `handover` reads as the next agent needs it.
   - `why` and `minutes`: `context` shifts near 30 minutes in a row mean the limit is too low for this factory.
5. **Raise `shift_context_tokens`** if the short-shift note appears.
