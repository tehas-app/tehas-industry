//! The analytics copy (spec `2026-10-17-industry.md`, "The analytics copy",
//! and #58): the archive job fetches each factory's `state/analytics.db`
//! into `<archive>/analytics/pending/`, then posts the waiting files, oldest
//! first, to the warehouse's `POST /v1/analytics/<project>` and deletes each
//! one the warehouse answers 200 for.
//!
//! The fetch from the factory is in [`crate::archive`], beside the export it
//! follows. This module owns the layout under `analytics/`, the post, and
//! what `industry status` says of it. A warehouse that is down makes the copy
//! late and never fails the job: the files wait for the next run.
//!
//! The key is `INDUSTRY_WAREHOUSE_ARCHIVE_KEY` from industry's secrets. It
//! reaches `curl` on its standard input as a header, never on a command line
//! or in a line this says (AGENTS.md rule 5).

use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::archive;
use crate::create::Runner;

/// The feature a factory's `tehas api --json` names when it has the command.
pub use factory_api::ANALYTICS as FEATURE;
/// What tehas 1.x says on standard error when the factory has
/// `TEHAS_ANALYTICS=off`, with exit 78 (its `tehas analytics` usage and the
/// Analytics page: it "says analytics is off and exits 78"). 78 is also
/// settings that are missing or malformed, and no `tehas api` field says
/// whether analytics is on, so only a 78 that says this is skipped. A tehas
/// that words it otherwise fails the run, which is the safe side.
pub const SAYS_OFF: &str = "analytics is off";
/// The exit tehas 1.x gives for missing or malformed settings, and for a
/// feature switched off.
pub const SETTINGS: i32 = 78;
/// The secret the post sends, in industry's secrets' `industry.env`.
pub const KEY_ENV: &str = settings::view::WAREHOUSE_ARCHIVE_KEY;
/// A copy or a wait older than this is shown on `industry status`: the
/// factory keeps ten days, so seven leaves time to act.
pub const STALE_AFTER: u64 = 7 * 24 * 60 * 60;
/// The most of a warehouse's reason kept, the same bound
/// [`crate::incus::factory::first_line`] keeps of a command's answer.
pub const REASON_MAX: usize = 200;
/// How long one post may take: a copy is at most 256 MB. It is curl's
/// `--max-time`, and the runner waits [`POST_SLACK`] more, so curl ends the
/// post and says why before the runner has to kill it.
pub const POST_MAX_TIME: Duration = Duration::from_secs(600);
/// What the runner waits past [`POST_MAX_TIME`].
const POST_SLACK: Duration = Duration::from_secs(30);
/// The mode of the analytics directories, as the history's.
const DIR_MODE: u32 = 0o750;

/// `<archive>/analytics`, where the state files are.
pub fn analytics_dir(dir: &Path) -> PathBuf {
    dir.join("analytics")
}

/// `<archive>/analytics/pending`, where fetched copies wait for the warehouse.
pub fn pending_dir(dir: &Path) -> PathBuf {
    analytics_dir(dir).join("pending")
}

/// A name that is not a factory's keeps the project out of the path, as
/// [`crate::archive::history_dir`] does.
fn safe(project: &str) -> &str {
    if settings::is_name(project) {
        project
    } else {
        "-"
    }
}

/// What the job keeps of `project`'s copies: `<archive>/analytics/<project>.json`.
pub fn state_path(dir: &Path, project: &str) -> PathBuf {
    analytics_dir(dir).join(state_name(project))
}

fn state_name(project: &str) -> String {
    format!("{}.json", safe(project))
}

/// The name a copy fetched at `at` waits under: the time is ten digits, so
/// the names sort as the times do.
pub fn pending_name(project: &str, at: u64) -> String {
    format!("{}-{at:010}.db", safe(project))
}

/// The time of a waiting copy of `project` named `name`, or None for a file
/// that is not one: another factory's, a partial copy, or a name a person
/// left. Those are never posted and never deleted.
pub fn pending_at(project: &str, name: &str) -> Option<u64> {
    let digits = name
        .strip_prefix(safe(project))?
        .strip_prefix('-')?
        .strip_suffix(".db")?;
    if digits.len() != 10 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The waiting copies of `project`, oldest first, each a plain file. A
/// directory not there yet holds none.
pub fn pending(dir: &Path, project: &str) -> Result<Vec<(u64, PathBuf)>, String> {
    let at = pending_dir(dir);
    let entries = match std::fs::read_dir(&at) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", at.display()))?;
        let name = entry.file_name();
        let plain = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", at.display()))?
            .is_file();
        if plain && let Some(t) = name.to_str().and_then(|n| pending_at(project, n)) {
            out.push((t, entry.path()));
        }
    }
    out.sort();
    Ok(out)
}

/// What the warehouse last refused of a factory's copies, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// The waiting file's name, under `pending/`.
    pub file: String,
    /// The warehouse's answer: its status and the first line of its reason.
    pub reason: String,
}

/// What the job keeps of one factory's copies and of its last good run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// When a copy last came off the factory.
    #[serde(default)]
    pub fetched: Option<u64>,
    /// The last copy the warehouse refused. Shown only while that file waits.
    #[serde(default)]
    pub refused: Option<Refusal>,
    /// When the last run of the archive that did not fail began, None when an
    /// earlier release's was the last. `industry doctor` says it.
    #[serde(default)]
    pub archived: Option<u64>,
    /// When a release that keeps `archived` first began a run for this factory
    /// ([`first_try`]), so that one that was never good has a time to count from.
    #[serde(default)]
    pub tried: Option<u64>,
    /// What that run said a person is to know though it did not fail, such as
    /// a first cycle it could not bring.
    #[serde(default)]
    pub left: Vec<String>,
}

/// The JSON in `path`, or None when the file is not there. The one way a
/// state file is read: absent means none, and a file that does not parse,
/// or cannot be read at all, names its path.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// `project`'s state, or the empty one when the job never kept any.
pub fn read_state(dir: &Path, project: &str) -> Result<State, String> {
    Ok(read_json(&state_path(dir, project))?.unwrap_or_default())
}

/// Write `project`'s state: staged at mode 600 under a name of this process,
/// then renamed, so a reader sees the old state or the new one.
pub fn write_state(dir: &Path, project: &str, state: &State) -> Result<(), String> {
    let at = analytics_dir(dir);
    make_dir(&at)?;
    let text = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    archive::write_in(&at, &state_name(project), &text)
}

/// Keep that a run of `project`'s archive begins at `now`, where no earlier one
/// is on record. No update, no failure and no new store of the factory moves that
/// time; one that is still to come cannot be true and is written anew. The caller
/// holds the archive's lock.
pub fn first_try(dir: &Path, project: &str, now: u64) -> Result<(), String> {
    let state = read_state(dir, project)?;
    if state.tried.is_some_and(|at| at <= now) {
        return Ok(());
    }
    let tried = Some(now);
    write_state(dir, project, &State { tried, ..state })
}

/// Make `path` and put it at the analytics directories' mode.
pub fn make_dir(path: &Path) -> Result<(), String> {
    archive::make_folder(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(DIR_MODE))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Where the copies go and the key they go with. Built only from
/// `[warehouse]` and the secret, so a post never happens without both.
pub struct Post<'a> {
    /// `[warehouse] url`, with no trailing slash.
    pub url: &'a str,
    /// The archive key, never printed.
    pub key: &'a str,
}

/// What the warehouse made of one post.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// 200: the copy is the warehouse's now.
    Taken,
    /// An answer that says the copy is wrong (422) or the request is (any
    /// other 4xx): the file stays and the reason is kept.
    Refused(String),
    /// No answer, or one that says try later (5xx): the file waits.
    Down(String),
}

/// The first line of a warehouse's reason, bounded, with no key in it: the
/// warehouse never echoes one, and this does not trust that it never will.
fn reason_of(body: &[u8], key: &str) -> String {
    let line = crate::incus::factory::first_line(body);
    let mut line: String = line.chars().take(REASON_MAX).collect();
    if !key.is_empty() && line.contains(key) {
        line = line.replace(key, "<key>");
    }
    line
}

/// What curl's output says: the body, then the status `-w` added on a line
/// of its own.
pub fn answer_of(stdout: &[u8], key: &str) -> Answer {
    let text = stdout;
    let split = text.iter().rposition(|&b| b == b'\n');
    let (body, code) = match split {
        Some(i) => (&text[..i], &text[i + 1..]),
        None => (&text[..0], text),
    };
    let code = std::str::from_utf8(code)
        .ok()
        .and_then(|c| c.trim().parse::<u16>().ok());
    let reason = reason_of(body, key);
    let said = |code: u16| {
        if reason.is_empty() {
            format!("{code}")
        } else {
            format!("{code}: {reason}")
        }
    };
    match code {
        Some(200) => Answer::Taken,
        Some(c @ 400..=499) => Answer::Refused(said(c)),
        Some(c) => Answer::Down(said(c)),
        None => Answer::Down("no status in curl's answer".to_owned()),
    }
}

/// Post one file. The key is the header curl reads from its standard input
/// (`-H @-`); the file is read by curl itself.
fn post_one<R: Runner>(runner: &R, post: &Post<'_>, project: &str, file: &Path) -> Answer {
    let url = format!("{}/v1/analytics/{}", post.url, safe(project));
    let max_time = POST_MAX_TIME.as_secs().to_string();
    let args: Vec<String> = [
        "-sS",
        "--max-time",
        &max_time,
        "-X",
        "POST",
        "-H",
        "@-",
        "-H",
        "Content-Type: application/octet-stream",
        "--data-binary",
        &format!("@{}", file.display()),
        "-w",
        "\n%{http_code}",
        &url,
    ]
    .map(str::to_owned)
    .to_vec();
    let header = format!("Authorization: Bearer {}\n", post.key);
    // Not `input`: a question is bounded to seconds, and a large copy over a
    // slow link takes minutes.
    match runner.input_within("curl", &args, header.as_bytes(), POST_MAX_TIME + POST_SLACK) {
        Ok(out) if out.ok() => answer_of(&out.stdout, post.key),
        Ok(out) => Answer::Down(format!(
            "curl: {}",
            out.failure().replace(post.key, "<key>")
        )),
        Err(e) => Answer::Down(format!("curl: {e}")),
    }
}

/// Send `project`'s waiting copies to the warehouse, oldest first. Never
/// fails: a copy the warehouse did not take waits for the next run, and what
/// happened is said. Without a warehouse, the files wait and that is said.
pub fn send<R: Runner>(
    runner: &R,
    dir: &Path,
    project: &str,
    post: Option<&Post<'_>>,
    say: &mut impl FnMut(&str),
) {
    let waiting = match pending(dir, project) {
        Ok(w) => w,
        Err(e) => return say(&format!("analytics: {e}")),
    };
    if waiting.is_empty() {
        return;
    }
    let Some(post) = post else {
        return say(&format!(
            "analytics: {} in {}; no [warehouse] takes them",
            wait(waiting.len()),
            pending_dir(dir).display()
        ));
    };
    let mut refused = None;
    let mut left = waiting.len();
    for (_, file) in &waiting {
        if runner.interrupted() {
            say(&format!(
                "analytics: interrupted; {} for the next run",
                wait(left)
            ));
            break;
        }
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match post_one(runner, post, project, file) {
            Answer::Taken => {
                if let Err(e) = std::fs::remove_file(file) {
                    say(&format!(
                        "analytics: the warehouse took {name}, and it stays: {}: {e}",
                        file.display()
                    ));
                } else {
                    left -= 1;
                    say(&format!("analytics: the warehouse took {name}"));
                }
            }
            Answer::Refused(reason) => {
                say(&format!(
                    "analytics: the warehouse refused {name}: {reason}"
                ));
                refused = Some(Refusal { file: name, reason });
            }
            Answer::Down(why) => {
                say(&format!(
                    "analytics: the warehouse did not take {name} ({why}); {} for the next run",
                    wait(left)
                ));
                break;
            }
        }
    }
    if let Some(r) = refused {
        let kept = read_state(dir, project).map(|mut s| {
            s.refused = Some(r);
            s
        });
        if let Err(e) = kept.and_then(|s| write_state(dir, project, &s)) {
            say(&format!("analytics: {e}"));
        }
    }
}

/// "1 copy waits", "2 copies wait".
fn wait(n: usize) -> String {
    if n == 1 {
        "1 copy waits".to_owned()
    } else {
        format!("{n} copies wait")
    }
}

/// What `industry status` says of a factory's copies, or None when there is
/// nothing to say. Pure: `fetched` and `refused` are the job's state,
/// `waiting` the times of the files that wait, oldest first, and `warehouse`
/// whether `[warehouse]` is set. A factory never copied says nothing: the job
/// has not been run for it, or its tehas has no analytics.
pub fn note(
    fetched: Option<u64>,
    refused: Option<&Refusal>,
    waiting: &[(u64, String)],
    warehouse: bool,
    now: u64,
) -> Option<String> {
    let mut parts = Vec::new();
    let days = |t: u64| now.saturating_sub(t) / (24 * 60 * 60);
    if let Some(t) = fetched
        && now.saturating_sub(t) > STALE_AFTER
    {
        parts.push(format!("last copied {} days ago", days(t)));
    }
    if !warehouse && !waiting.is_empty() {
        parts.push(format!(
            "{} in the archive; no [warehouse] takes them",
            wait(waiting.len())
        ));
    } else if let Some((t, _)) = waiting.first()
        && now.saturating_sub(*t) > STALE_AFTER
    {
        parts.push(format!(
            "{} waited {} days for the warehouse",
            if waiting.len() == 1 {
                "a copy has".to_owned()
            } else {
                format!("{} copies have", waiting.len())
            },
            days(*t)
        ));
    }
    if let Some(r) = refused
        && waiting.iter().any(|(_, n)| *n == r.file)
    {
        parts.push(format!("the warehouse refused {}: {}", r.file, r.reason));
    }
    (!parts.is_empty()).then(|| format!("analytics: {}", parts.join("; ")))
}

/// [`note`] for `project`, read from the archive `dir`. A state or a
/// directory that cannot be read is said, not hidden.
pub fn read_note(dir: &Path, project: &str, warehouse: bool, now: u64) -> Option<String> {
    let state = match read_state(dir, project) {
        Ok(s) => s,
        Err(e) => return Some(format!("analytics: {e}")),
    };
    let waiting = match pending(dir, project) {
        Ok(w) => w,
        Err(e) => return Some(format!("analytics: {e}")),
    };
    let waiting: Vec<(u64, String)> = waiting
        .into_iter()
        .map(|(t, p)| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (t, name)
        })
        .collect();
    note(
        state.fetched,
        state.refused.as_ref(),
        &waiting,
        warehouse,
        now,
    )
}

/// The archive key from `<secrets>/industry.env`, read only when
/// `[warehouse]` is set. A file anyone else can read, or no key in it, stops
/// the job before it touches a machine (AGENTS.md rule 2). The error names
/// the variable, never its value.
pub fn key(secrets: Option<&Path>) -> Result<String, String> {
    use std::os::unix::fs::MetadataExt;
    let secrets =
        secrets.ok_or_else(|| format!("[warehouse] is set: {KEY_ENV} needs --secrets"))?;
    let path = secrets.join(crate::create::SHARED);
    let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if crate::create::readable_by_others(meta.permissions().mode(), meta.gid()) {
        return Err(format!(
            "{}: readable by others; chmod 600 it",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    settings::envfile::checked(&path.display().to_string(), &text)?;
    match settings::envfile::parse(&text).remove(KEY_ENV) {
        Some(k) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_graphic()) => Ok(k),
        Some(_) => Err(format!("{}: {KEY_ENV} is not a key", path.display())),
        None => Err(format!(
            "[warehouse] is set and {} has no {KEY_ENV}",
            path.display()
        )),
    }
}
