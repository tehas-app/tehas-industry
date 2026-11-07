//! What the turn and web tests share: a directory, a model that answers
//! from a script, a stand-in for vipune and a project's checkout.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use concierge::model::{Answer, Call, Failure, Model};
use serde_json::{Value, json};
use wizard::Token;
use wizard::checkout::Checkout;
use wizard::issues::Issues;
use wizard::store::Store;
use wizard::tools::Tools;

/// A test directory, removed when the test ends.
pub struct Tmp(pub PathBuf);

impl std::ops::Deref for Tmp {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A directory of this test's own. The counter keeps two tests that start
/// in the same nanosecond apart: one's Drop would remove the other's.
pub fn tmp(name: &str) -> Tmp {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("wizard-{name}-{}-{nanos}-{n}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// A model that gives its answers in order, and keeps what it was asked and
/// offered. Past the last answer it fails.
#[derive(Default)]
pub struct Script {
    answers: Mutex<VecDeque<Answer>>,
    pub asked: Mutex<Vec<Vec<Value>>>,
    pub offered: Mutex<Vec<Vec<String>>>,
}

impl Script {
    pub fn new(answers: Vec<Answer>) -> Script {
        Script {
            answers: Mutex::new(answers.into()),
            ..Script::default()
        }
    }

    pub fn push(&self, answers: Vec<Answer>) {
        self.answers.lock().unwrap().extend(answers);
    }

    pub fn offered(&self) -> Vec<Vec<String>> {
        self.offered.lock().unwrap().clone()
    }

    pub fn asked(&self) -> Vec<Vec<Value>> {
        self.asked.lock().unwrap().clone()
    }

    pub fn calls(&self) -> usize {
        self.offered.lock().unwrap().len()
    }
}

impl Model for Script {
    async fn ask(&self, messages: &[Value], tools: &[Value]) -> Result<Answer, Failure> {
        self.asked.lock().unwrap().push(messages.to_vec());
        self.offered.lock().unwrap().push(
            tools
                .iter()
                .map(|t| t["function"]["name"].as_str().unwrap_or("").to_owned())
                .collect(),
        );
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or(Failure::Other)
    }
}

pub fn call(name: &str, args: Value) -> Call {
    Call {
        id: format!("c-{name}"),
        name: name.to_owned(),
        args,
    }
}

pub fn calls(calls: Vec<Call>) -> Answer {
    Answer {
        text: None,
        calls,
        tokens: 100,
        cut: false,
    }
}

pub fn says(text: &str) -> Answer {
    Answer {
        text: Some(text.to_owned()),
        calls: Vec::new(),
        tokens: 100,
        cut: false,
    }
}

pub fn memory_call() -> Call {
    call("search_memory", json!({"topic": "token panel"}))
}

pub fn propose_call() -> Call {
    call(
        "propose_ticket",
        json!({
            "kind": "feature",
            "part": "Token use panel",
            "title": "Show tokens per day in the Token use panel",
            "body": "The panel shows tokens per factory. Add a row per day.\n\n## Acceptance criteria\n\n- A row per day",
        }),
    )
}

/// Writes an executable script through a child process, so this process
/// never holds the file open for writing: a test thread forking just then
/// would carry that open file into its child and make running the script
/// fail with ETXTBSY.
pub fn write_script(path: &Path, body: &str) {
    use std::io::Write;
    let mut child = std::process::Command::new("sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success(), "{}", path.display());
}

/// A stand-in for vipune that writes each call to `log` and finds one
/// memory.
pub fn vipune(dir: &Path) -> (String, PathBuf) {
    let log = dir.join("vipune.log");
    let bin = dir.join("vipune");
    write_script(
        &bin,
        &format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\ncat <<'EOF'\n{{\"results\": [{{\"content\": \"never show a 0-token row\", \"similarity\": 0.8}}]}}\nEOF\n",
            log.display()
        ),
    );
    (bin.to_string_lossy().into_owned(), log)
}

pub fn vipune_calls(log: &Path) -> usize {
    fs::read_to_string(log).map_or(0, |s| s.lines().count())
}

/// The tools of factory `acme` on `acme/app`, reading a checkout of one
/// file and the issues at `github`.
pub fn tools(dir: &Path, github: &str) -> (Tools, PathBuf) {
    let root = dir.join("checkout");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(
        root.join("docs/tokens.md"),
        "# Token use panel\nTokens per factory.\n",
    )
    .unwrap();
    let (bin, log) = vipune(dir);
    let t = Tools::new(
        "acme",
        "acme",
        "acme/app",
        Arc::new(Checkout::at(&root, "acme/app")),
        Issues::at(github),
        Arc::new(Token::default()),
    )
    .with_memory_bin(&bin);
    (t, log)
}

pub fn store(dir: &Path) -> Store {
    Store::open(&dir.join("wizard.db")).unwrap()
}

/// A script the test keeps a hold of while the app owns the model. With a
/// gate, each call waits for the test to open it once.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<Script>, pub Option<Arc<tokio::sync::Semaphore>>);

impl Model for Shared {
    async fn ask(&self, messages: &[Value], tools: &[Value]) -> Result<Answer, Failure> {
        if let Some(gate) = &self.1 {
            gate.acquire().await.map_err(|_| Failure::Other)?.forget();
        }
        self.0.ask(messages, tools).await
    }
}
