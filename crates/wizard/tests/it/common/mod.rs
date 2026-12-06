//! What the turn and web tests share: a directory, a model that answers
//! from a script, a stand-in for vipune and a project's checkout.

#![allow(dead_code)]

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use model_client::{Answer, Call, Failure, Message, Model, Part, Tool};
use serde_json::{Value, json};
use wizard::Store;
use wizard::Token;
use wizard::tools::Checkout;
use wizard::tools::Issues;
use wizard::tools::Tools;

/// A model that gives its answers in order, and keeps what it was asked and
/// offered. Past the last answer it fails.
#[derive(Default)]
pub struct Script {
    answers: Mutex<VecDeque<Answer>>,
    pub asked: Mutex<Vec<Vec<Message>>>,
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

    pub fn asked(&self) -> Vec<Vec<Message>> {
        self.asked.lock().unwrap().clone()
    }

    pub fn calls(&self) -> usize {
        self.offered.lock().unwrap().len()
    }
}

impl Model for Script {
    async fn ask(&self, messages: &[Message], tools: &[Tool]) -> Result<Answer, Failure> {
        self.asked.lock().unwrap().push(messages.to_vec());
        self.offered
            .lock()
            .unwrap()
            .push(tools.iter().map(|t| t.name.clone()).collect());
        self.answers
            .lock()
            .unwrap()
            .pop_front()
            .ok_or(Failure::Other)
    }
}

/// The content of a system message, as the model was given it.
pub fn system(message: &Message) -> &str {
    match message {
        Message::System(text) => text,
        other => panic!("not a system message: {other:?}"),
    }
}

/// The content of a tool result, as the model was given it.
pub fn tool_result(message: &Message) -> &str {
    match message {
        Message::ToolResult { content, .. } => content,
        other => panic!("not a tool result: {other:?}"),
    }
}

/// Every word of a request: the prompts, the person's lines, the
/// assistant's words and call arguments, and the tool results. A test looks
/// for a phrase in it, or for one that must not be there.
pub fn all_text(messages: &[Message]) -> String {
    messages
        .iter()
        .map(|m| match m {
            Message::System(text) | Message::User(text) => text.clone(),
            Message::UserContent(parts) => parts
                .iter()
                .map(|p| match p {
                    Part::Text(text) => text.clone(),
                    Part::ImageUrl(url) => url.clone(),
                })
                .collect::<Vec<String>>()
                .join(" "),
            Message::Assistant { text, calls } => {
                let mut words = text.clone().unwrap_or_default();
                for c in calls {
                    words.push_str(&c.name);
                    words.push_str(&c.args.to_string());
                }
                words
            }
            Message::ToolResult { id, content } => format!("{id} {content}"),
        })
        .collect::<Vec<String>>()
        .join("\n")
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

/// The call of `offer_choices` with these buttons.
pub fn offer(choices: Value) -> Call {
    call("offer_choices", json!({"choices": choices}))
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

/// The vipune version the factory pins, read from the vendored
/// versions.env as the wizard reads it.
pub fn vipune_pin() -> String {
    settings::envfile::value_of(
        include_str!("../../../../../vendor/tehas/host/versions.env"),
        "VIPUNE_VERSION",
    )
    .expect("the vendored versions.env names VIPUNE_VERSION")
}

/// What `vipune version --json` answers, for a stand-in at `version`.
pub fn vipune_version(version: &str) -> String {
    format!(
        "if [ \"$1\" = version ]; then echo '{{\"name\": \"vipune\", \"version\": \"{version}\"}}'; exit 0; fi"
    )
}

/// A stand-in for vipune at the pinned version that writes each search
/// to `log` and finds one memory.
pub fn vipune(dir: &Path) -> (String, PathBuf) {
    let log = dir.join("vipune.log");
    let bin = dir.join("vipune");
    write_script(
        &bin,
        &format!(
            "#!/bin/sh\n{}\necho \"$@\" >> '{}'\ncat <<'EOF'\n{{\"results\": [{{\"content\": \"never show a 0-token row\", \"similarity\": 0.8}}]}}\nEOF\n",
            vipune_version(&vipune_pin()),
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
/// What a factory without plugins answers.
pub fn no_skills() -> factory_api::PluginSkills {
    factory_api::PluginSkills::none(factory_api::ChatHost::Wizard)
}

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
    async fn ask(&self, messages: &[Message], tools: &[Tool]) -> Result<Answer, Failure> {
        if let Some(gate) = &self.1 {
            gate.acquire().await.map_err(|_| Failure::Other)?.forget();
        }
        self.0.ask(messages, tools).await
    }
}
