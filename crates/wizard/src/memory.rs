//! The project's memory, read through `vipune`.

use std::process::{Command, Stdio};

use serde::Deserialize;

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
/// machine, or with an answer that does not read, the list is empty and one
/// line is logged.
pub fn search(project: &str, topic: &str) -> Vec<Memory> {
    search_with("vipune", project, topic)
}

/// The same with another binary. For tests.
pub fn search_with(bin: &str, project: &str, topic: &str) -> Vec<Memory> {
    // A name that starts with a dash would be read as a flag.
    if project.is_empty() || project.starts_with('-') || topic.trim().is_empty() {
        return Vec::new();
    }
    let out = Command::new(bin)
        .args(["--project", project, "search"])
        .args(["--no-hybrid", "--recency", "0.0", "--limit", "5"])
        .args(["--no-touch", "--json", "--", topic])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let found = match out {
        Ok(o) if o.status.success() => serde_json::from_slice::<Found>(&o.stdout).ok(),
        _ => None,
    };
    match found {
        Some(f) => f.results,
        None => {
            eprintln!("wizard: memory is not available, so it is read as empty");
            Vec::new()
        }
    }
}
