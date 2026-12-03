//! The project's memory, read through `vipune`.
//!
//! Only the vipune the factory pins is searched (#2292): a vipune of another
//! version ranks memories by another model, so its answers would shift
//! without a word. The first search asks the installed vipune its version
//! (`vipune version --json`, which opens no store) and keeps the verdict for
//! the life of the process. The version picks the model: vipune builds its
//! model and revision in, and versions.env names the ones that version asks
//! for, so the model files are not hashed here. A vipune that is not there
//! reads as empty, as before.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use queue::milestone::Version;
use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const TIMEOUT: Duration = Duration::from_secs(5);
const OUT_MAX: u64 = 1 << 20;
/// The most bytes `vipune version --json` may answer.
const VERSION_MAX: u64 = 4096;

/// The factory's versions.env, as `cargo xtask tehas pull` vendors it: the
/// one place the vipune version is named.
const VERSIONS: &str = include_str!("../../../vendor/tehas/host/versions.env");

/// The vipune version the factory pins, empty when versions.env names none
/// (then no version matches it, which is loud, not silent).
fn pinned() -> String {
    settings::envfile::value_of(VERSIONS, "VIPUNE_VERSION").unwrap_or_default()
}

/// The version each vipune answered, by the name it is started with, kept
/// for the life of the process. A vipune that is not there, or that does
/// not say its version this time, is asked again at the next search.
static ANSWERED: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// What a search of memory gives the model.
pub(crate) enum Search {
    /// The memories found, none when vipune is not there or did not answer.
    Found(Vec<Memory>),
    /// Memory is off, and the sentence that says why.
    Off(String),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Memory {
    #[serde(rename = "content")]
    pub text: String,
    pub similarity: f64,
}

#[derive(Deserialize)]
struct Found {
    results: Vec<Memory>,
}

/// Up to five memories of `project` near `topic`, asked of `bin` (`vipune`,
/// or a test's stand-in). Without it on the machine, after a failure, a
/// timeout, or an answer that is too large or does not read, the list is
/// empty and one line is logged.
pub async fn search_with(bin: &str, project: &str, topic: &str) -> Vec<Memory> {
    if !askable(project, topic) {
        return Vec::new();
    }
    match tokio::time::timeout(TIMEOUT, ask(bin, project, topic, None)).await {
        Ok(Some(found)) => found,
        _ => {
            // No topic text here: it is what a person typed.
            eprintln!("wizard: memory is not available, so it is read as empty");
            Vec::new()
        }
    }
}

/// `search_with` with the children's environment read through `look`
/// instead of the wizard's own: for tests, so one can hold a planted
/// secret-looking name without touching the process of anyone else.
pub async fn search_with_env(
    bin: &str,
    project: &str,
    topic: &str,
    look: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
) -> Vec<Memory> {
    if !askable(project, topic) {
        return Vec::new();
    }
    match tokio::time::timeout(TIMEOUT, ask(bin, project, topic, Some(&look))).await {
        Ok(Some(found)) => found,
        _ => {
            // No topic text here: it is what a person typed.
            eprintln!("wizard: memory is not available, so it is read as empty");
            Vec::new()
        }
    }
}

/// Up to five memories of `project` near `topic`, asked of `bin`, when
/// `bin` is the vipune the factory pins; otherwise memory is off, with the
/// reason.
pub(crate) async fn search_pinned(bin: &str, project: &str, topic: &str) -> Search {
    if !askable(project, topic) {
        return Search::Found(Vec::new());
    }
    let pin = pinned();
    match version_of(bin).await {
        // The start that failed logged its kind; the line after it is the
        // one a missing vipune has always logged.
        Answer::Absent => {
            eprintln!("wizard: memory is not available, so it is read as empty");
            Search::Found(Vec::new())
        }
        Answer::Said(found) if is_pin(&found, &pin) => {
            Search::Found(search_with(bin, project, topic).await)
        }
        Answer::Said(found) => Search::Off(format!(
            "memory is off: the installed vipune is {found}, and this wizard reads only \
             vipune {pin}, the version its factory pins, since another version can rank \
             memories differently. Nothing was read; go on without memory"
        )),
        Answer::Unsaid => Search::Off(format!(
            "memory is off: the installed vipune does not say its version, and this \
             wizard reads only vipune {pin}, the version its factory pins. Nothing was \
             read; go on without memory"
        )),
    }
}

/// Whether `found`, a version vipune answered, is the pin. A pin that does
/// not read as a version matches nothing.
fn is_pin(found: &str, pin: &str) -> bool {
    Version::parse(pin).is_some_and(|pin| Version::parse(found) == Some(pin))
}

/// What a vipune said of its version.
enum Answer {
    /// It could not be started: not there, as before the check.
    Absent,
    /// It started and did not answer a version that reads.
    Unsaid,
    /// The version it answered, now or earlier in this process.
    Said(String),
}

/// What `vipune version --json` answers, of which only the version is read.
#[derive(Deserialize)]
struct Answered {
    version: String,
}

/// The version `bin` answers, asked once per process. The first answer
/// that is not the pin is logged once, with both versions.
async fn version_of(bin: &str) -> Answer {
    let kept = ANSWERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(bin)
        .cloned();
    if let Some(found) = kept {
        return Answer::Said(found);
    }
    let answer = match tokio::time::timeout(TIMEOUT, ask_version(bin)).await {
        Ok(answer) => answer,
        Err(_) => Answer::Unsaid,
    };
    match &answer {
        Answer::Said(found) => {
            let pin = pinned();
            let first = ANSWERED
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(bin.to_owned(), found.clone())
                .is_none();
            if first && !is_pin(found, &pin) {
                eprintln!("wizard: vipune is {found}, the factory pins {pin}, so memory is off");
            }
        }
        Answer::Unsaid => {
            eprintln!("wizard: vipune does not say its version, so memory is off");
        }
        Answer::Absent => {}
    }
    answer
}

async fn ask_version(bin: &str) -> Answer {
    let mut cmd = Command::new(bin);
    crate::child_env(&mut cmd)
        .args(["version", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let Ok(mut child) = crate::spawn(&mut cmd, "vipune").await else {
        return Answer::Absent;
    };
    let mut out = Vec::new();
    let Some(stdout) = child.stdout.take() else {
        return Answer::Unsaid;
    };
    if stdout
        .take(VERSION_MAX + 1)
        .read_to_end(&mut out)
        .await
        .is_err()
        || out.len() as u64 > VERSION_MAX
    {
        return Answer::Unsaid;
    }
    if !child.wait().await.is_ok_and(|s| s.success()) {
        return Answer::Unsaid;
    }
    // Read as queue's one version reader reads it, so what is logged and
    // told is a version and nothing else a child printed.
    match serde_json::from_slice::<Answered>(&out) {
        Ok(v) => Version::parse(&v.version).map_or(Answer::Unsaid, |v| Answer::Said(v.to_string())),
        Err(_) => Answer::Unsaid,
    }
}

/// A question `vipune` can take: a name that starts with a dash would
/// be read as a flag.
fn askable(project: &str, topic: &str) -> bool {
    !project.is_empty() && !project.starts_with('-') && !topic.trim().is_empty()
}

async fn ask(
    bin: &str,
    project: &str,
    topic: &str,
    look: Option<&crate::ChildEnv<'_>>,
) -> Option<Vec<Memory>> {
    let mut cmd = Command::new(bin);
    match look {
        None => crate::child_env(&mut cmd),
        Some(look) => crate::child_env_by(&mut cmd, |name| look(name)),
    }
    .args(["--project", project, "search"])
    .args(["--no-hybrid", "--recency", "0.0", "--limit", "5"])
    .args(["--no-touch", "--json", "--", topic])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    let mut child = crate::spawn(&mut cmd, "vipune").await.ok()?;
    let mut out = Vec::new();
    // One byte past the limit tells "too large" from "exactly the limit".
    child
        .stdout
        .take()?
        .take(OUT_MAX + 1)
        .read_to_end(&mut out)
        .await
        .ok()?;
    if out.len() as u64 > OUT_MAX {
        return None;
    }
    if !child.wait().await.ok()?.success() {
        return None;
    }
    serde_json::from_slice::<Found>(&out)
        .ok()
        .map(|f| f.results)
}
