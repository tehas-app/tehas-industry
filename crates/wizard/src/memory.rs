//! The project's memory, read through `vipune`.

use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const TIMEOUT: Duration = Duration::from_secs(5);
const OUT_MAX: u64 = 1 << 20;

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
