# Skills that evolve, part 1: recording

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Record which skills commit each shift ran and which skill files it read,
so a baseline exists before anything merges by itself.

**Architecture:** The release stamps `skills/COMMIT`, the install pushes it into the
container, and the keeper reads it at each new pi. The keeper opens a row in `chat.db`
per pi, counts reads of skill files from pi's stream, and passes the commit to pi as
`MW_SKILLS_COMMIT`, which `mw-mem` writes on every case and action.

**Tech Stack:** Rust (`crates/chat`, `crates/industry`), bash and sqlite3 (`mw-mem`).

**Spec:** `docs/specs/2026-11-01-skills-evolve.md`

## Global Constraints

- Recording never stops a shift: a failure is logged and the shift goes on. It
  is the one place no setting is checked, because no machine is touched.
- A commit is 40 lower-case hex characters. Anything else counts as unknown.
- Nothing goes in a skill's text: this part changes no agent's instructions.
- Comments explain why, no em dashes, `scripts/verify.sh` passes before the PR.

## Scope of this part

In: the shared commit on shifts, cases and actions, `skill_reads`, `--by-skills` with
cases, outcomes, shifts and hours.

Later, where the thing they read first exists: the settings commit (part 4, when the
factory layer exists), requeues per commit and `--by-lesson` (part 5), tokens per commit
(part 7, the host holds `usage.db`, not the container).

## Review Focus

- A release with no `COMMIT`, or a dev install: shifts record `null` and run as before.
- An old `memory.db` or `chat.db`: gains the new columns and tables and keeps its rows.
- A hand-run session, with no `MW_SKILLS_COMMIT`: `mw-mem` takes the skill checkout's
  commit, and outside git writes an empty commit.
- A read outside the skills, or a path with `..`, is not counted.
- A crash restart is a new shift: its row stays with no `ended`, and the next pi opens
  its own.

---

### Task 1: The release stamps its commit

**Files:** Modify `scripts/pack-release.sh`, `scripts/pack-release_test.sh`,
`crates/industry/src/chat.rs`. Test `crates/industry/tests/chat.rs`.

**Produces:** `skills/COMMIT` in the tarball and, when present, at
`/home/millwright/.pi/agent/skills/COMMIT`, owned by `millwright`, part of the chat's
fingerprint.

- [ ] Test in `pack-release_test.sh`: the tarball holds `skills/COMMIT`, equal to
  `git rev-parse HEAD`; the list of skills ignores that file.
- [ ] `pack-release.sh`: `git -C "$root" rev-parse HEAD >"$stage/skills/COMMIT"`.
- [ ] Test in `tests/chat.rs`: with a `COMMIT` beside the skills, `chat_steps` pushes
  it, and a change to it changes the fingerprint; with none, no step names it.
- [ ] `chat.rs`: push it after the skills, and add it to the fingerprint when it exists.
- [ ] Run `bash scripts/pack-release_test.sh` and `cargo test -p industry --test chat`.
- [ ] Commit.

### Task 2: The keeper's record

**Files:** Modify `crates/chat/src/shift.rs`, `crates/chat/src/store.rs`,
`crates/chat/src/rpc.rs`, `crates/chat/src/session.rs`, `crates/chat/src/main.rs`.
Test `crates/chat/tests/{shift,store,rpc,session}.rs`.

**Produces:**

```rust
// shift.rs
pub fn skills_commit(text: &str) -> Option<String>;
pub fn record(end: &ShiftEnd, ended: i64, handover: Option<&str>, skills: Option<&str>) -> String;
// rpc.rs
pub fn skill_read(raw: &str, skills: &Path) -> Option<String>;
// store.rs
pub fn open_shift(&self, factory: &str, started: i64, skills: Option<&str>) -> Result<i64, String>;
pub fn close_shift(&self, id: i64, end: &ShiftEnd, ended: i64) -> Result<(), String>;
pub fn add_skill_read(&self, shift: i64, path: &str) -> Result<(), String>;
pub fn skill_reads(&self, shift: i64) -> Result<Vec<(String, i64)>, String>;
// session.rs: Spec gains `pub skills: PathBuf`
```

Tables:

```sql
CREATE TABLE IF NOT EXISTS shifts (
    id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL, started INTEGER NOT NULL,
    ended INTEGER, why TEXT, minutes INTEGER, peak INTEGER, skills TEXT);
CREATE TABLE IF NOT EXISTS skill_reads (
    shift INTEGER NOT NULL REFERENCES shifts (id), path TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (shift, path));
```

- [ ] Tests: `skills_commit` takes 40 hex with a trailing newline and refuses a short,
  upper-case or empty text; `record` holds `"skills"`; `skill_read` takes a `read` tool
  start under the skills dir and gives the relative path, and gives none for `bash`,
  a path elsewhere, a path with `..`, or a line that is not JSON; the store counts
  reads, closes a shift, and an old `chat.db` opens and keeps its lines.
- [ ] Implement them. `skill_read` accepts the argument as `path` or `file_path`.
- [ ] Session test with fake-pi: a pi started with `skills/COMMIT` present gets
  `MW_SKILLS_COMMIT` in its environment, a row in `shifts`, and a planned change closes
  that row and opens another; a read reported on the stream lands in `skill_reads`.
- [ ] In `spawn`, read `COMMIT`, set the variable, open the row; in the stream, count
  reads; in `end_shift`, close the row and pass the commit to `keep_record`. Errors go
  to stderr only.
- [ ] `main.rs`: `skills` is `$HOME/.pi/agent/skills`; add `MW_CHAT_DB` to pi's
  environment, the path of `chat.db`.
- [ ] Run `cargo test -p chat`.
- [ ] Commit.

### Task 3: `mw-mem` stamps and compares

**Files:** Modify `skills/millwright/scripts/mw-mem`, `skills/millwright/scripts/test.sh`.

- [ ] Tests: `case add` and `act` write `MW_SKILLS_COMMIT`; with it unset in a git
  checkout they write that commit; `stats --by-skills` lists a row per commit with cases,
  shipped, parked again, pending, first and last; with `MW_CHAT_DB` it adds shifts and
  hours per commit, and with the file missing it says nothing of them; an old memory
  gains both columns and keeps its rows; migrating twice changes nothing.
- [ ] Add `cases.skills` and `actions.skills`, `TEXT NOT NULL DEFAULT ''`, to `create` and
  `migrate`; name the columns in the `actions` insert; extend `schema_flags` to six flags.
- [ ] Add `--by-skills`, and the line in the usage text, moving `usage`'s line range.
- [ ] Run `bash skills/millwright/scripts/test.sh`.
- [ ] Commit.

### Task 4: Docs and the gate

**Files:** Modify `deploy/README.md`, `docs/specs/2026-10-30-chat-shifts.md`,
`skills/millwright/references/learning.md`.

- [ ] Say what `COMMIT`, `shifts` and `skill_reads` hold, and that `--by-skills` is read
  as a question, not a verdict.
- [ ] Run `scripts/verify.sh`. Expected: every line `ok`.
- [ ] Commit, push with an explicit refspec, and open the pull request against `main`.
