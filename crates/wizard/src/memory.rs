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

/// Up to five memories of `project` near `topic`. Without `vipune` on the
/// machine, after a failure, a timeout, or an answer that is too large or
/// does not read, the list is empty and one line is logged.
pub async fn search(project: &str, topic: &str) -> Vec<Memory> {
    search_with("vipune", project, topic).await
}

/// The same with another binary. For tests.
pub async fn search_with(bin: &str, project: &str, topic: &str) -> Vec<Memory> {
    // A name that starts with a dash would be read as a flag.
    if project.is_empty() || project.starts_with('-') || topic.trim().is_empty() {
        return Vec::new();
    }
    match tokio::time::timeout(TIMEOUT, ask(bin, project, topic)).await {
        Ok(Some(found)) => found,
        _ => {
            // No topic text here: it is what a person typed.
            eprintln!("wizard: memory is not available, so it is read as empty");
            Vec::new()
        }
    }
}

async fn ask(bin: &str, project: &str, topic: &str) -> Option<Vec<Memory>> {
    let mut cmd = Command::new(bin);
    crate::scrubbed(&mut cmd)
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
