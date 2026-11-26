//! The fake host for the host tests, `testing::fake_host` on industry's
//! `Runner`, and a prompt that answers from a script.

#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use industry::backend::Output;
use industry::create::Runner;
use industry::host::prompt::Prompt;
use testing::fake_host::{self, Reply};
use testing::fake_http;

/// Where industry's releases are downloaded from on the fake host.
pub const DOWNLOADS: &str = "https://downloads.example/tehas-industry";

/// The object storage industry's releases are downloaded from with no
/// credential (#1824): each URL's body, and every URL asked, in order.
#[derive(Default)]
pub struct Shelf {
    files: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<String>>,
}

impl Shelf {
    /// `body` at `path` under [`DOWNLOADS`].
    pub fn put(&self, path: &str, body: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .insert(format!("{DOWNLOADS}/{path}"), body.to_vec());
    }

    /// Release `tag` carrying `files`, each a name and its body.
    pub fn release(&self, tag: &str, files: &[(&str, &str)]) {
        for (n, b) in files {
            self.put(&format!("{tag}/{n}"), b.as_bytes());
        }
    }

    /// Every URL asked, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// The fake host, with a fake GitHub its runner asks and the object
/// storage it downloads industry's releases from.
#[derive(Default)]
pub struct Host(fake_host::Host, pub GitHub, pub Shelf);

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.0
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
    })
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        out(self.call_within(program, args, bound))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }

    fn github_api(&self) -> String {
        self.1.url()
    }

    fn downloads_root(&self) -> String {
        DOWNLOADS.to_owned()
    }

    fn fetch(&self, url: &str, limit: u64, _: Duration) -> Result<Option<Vec<u8>>, String> {
        self.2.asked.lock().unwrap().push(url.to_owned());
        match self.2.files.lock().unwrap().get(url) {
            Some(b) if b.len() as u64 > limit => Err(format!("{url}: past {limit} bytes")),
            got => Ok(got.cloned()),
        }
    }
}

/// Answers questions from a script; a question past its end is refused, as
/// a preseeded run refuses every one.
#[derive(Default)]
pub struct Script {
    pub lines: VecDeque<String>,
    pub hidden: VecDeque<String>,
    pub asked: Vec<String>,
    pub asked_hidden: Vec<String>,
    pub waits: Vec<String>,
}

impl Prompt for Script {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, String> {
        self.asked.push(question.to_owned());
        match self.lines.pop_front() {
            Some(a) if a.is_empty() => default
                .map(str::to_owned)
                .ok_or_else(|| "no answer".to_owned()),
            Some(a) => Ok(a),
            None => Err(format!("needs an answer: {question}")),
        }
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        self.asked_hidden.push(question.to_owned());
        self.hidden
            .pop_front()
            .ok_or_else(|| format!("needs an answer: {question}"))
    }

    fn wait(&mut self, message: &str) -> Result<(), String> {
        self.waits.push(message.to_owned());
        Ok(())
    }
}

/// The installation token [`GitHub`] mints.
pub const MINTED: &str = "ghs_minted_by_the_fake";

/// The installation of the app the fake GitHub gives on any owner but
/// `nobody`.
pub const INSTALLATION: u64 = 174742089;

/// A fake GitHub: it mints [`MINTED`] for any installation, gives the app's
/// installation [`INSTALLATION`] on any owner but `nobody` and its login
/// `acme-industry[bot]`, and answers `METHOD path` what a test sets; anything
/// else is 404.
#[derive(Clone)]
pub struct GitHub {
    fake: fake_http::Fake,
    /// The storage a release's file redirects to: another origin, as
    /// GitHub's is, so a test sees which requests carry a token.
    storage: fake_http::Fake,
    answers: Arc<Mutex<HashMap<String, fake_http::Answer>>>,
}

/// The ID and slug of a factory's own app on the fake GitHub.
pub const FACTORY_APP: (&str, &str) = ("77", "acme-web-app");

/// The `iss` of the JSON Web Token in a request's authorization header.
fn jwt_issuer(s: &fake_http::Seen) -> Option<String> {
    use base64::Engine;
    let auth = s.headers.get("authorization")?;
    let jwt = auth.strip_prefix("Bearer ")?;
    let payload = jwt.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    match &v["iss"] {
        serde_json::Value::String(t) => Some(t.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Default for GitHub {
    fn default() -> GitHub {
        let answers: Arc<Mutex<HashMap<String, fake_http::Answer>>> = Arc::default();
        let table = answers.clone();
        let fake = fake_http::start_with(move |s| {
            let key = format!("{} {}", s.method, s.path);
            if let Some(a) = table.lock().unwrap().get(&key) {
                return a.clone();
            }
            if s.method == "POST" && s.path.ends_with("/access_tokens") {
                return fake_http::Answer::new(
                    201,
                    format!(r#"{{"token":"{MINTED}","expires_at":"2099-01-01T00:00:00Z"}}"#),
                );
            }
            if s.method == "GET"
                && s.path.starts_with("/repos/")
                && s.path.ends_with("/installation")
            {
                if s.path.starts_with("/repos/nobody/") {
                    return fake_http::Answer::new(404, r#"{"message":"Not Found"}"#);
                }
                return fake_http::Answer::new(200, format!(r#"{{"id":{INSTALLATION}}}"#));
            }
            if s.method == "GET" && s.path == "/app" {
                // The app is the one the JSON Web Token was signed as: a
                // factory's own app ([`FACTORY_APP`]) or industry's.
                if jwt_issuer(s).as_deref() == Some(FACTORY_APP.0) {
                    return fake_http::Answer::new(
                        200,
                        format!(r#"{{"slug":"{}","id":{}}}"#, FACTORY_APP.1, FACTORY_APP.0),
                    );
                }
                return fake_http::Answer::new(200, r#"{"slug":"acme-industry","id":5452597}"#);
            }
            fake_http::Answer::new(404, "")
        });
        let table = answers.clone();
        let storage = fake_http::start_with(move |s| {
            let key = format!("STORAGE {}", s.path);
            match table.lock().unwrap().get(&key) {
                Some(a) => a.clone(),
                None => fake_http::Answer::new(404, ""),
            }
        });
        GitHub {
            fake,
            storage,
            answers,
        }
    }
}

impl GitHub {
    /// `line` (`METHOD path`) answers `status` with `body`.
    pub fn set(&self, line: &str, status: u16, body: &str) {
        self.answers
            .lock()
            .unwrap()
            .insert(line.to_owned(), fake_http::Answer::new(status, body));
    }

    /// The release `tag` of `repo` carrying `files`, each a name and its
    /// body: GitHub's answer for the tag, and each file's download, which
    /// redirects to the fake storage as GitHub's does.
    pub fn release(&self, repo: &str, tag: &str, files: &[(&str, &str)]) {
        let mut answers = self.answers.lock().unwrap();
        let mut assets = Vec::new();
        for (name, body) in files {
            // Unique within this fake, as GitHub's asset ids are.
            let id = 1000 + answers.len();
            assets.push(format!(r#"{{"id":{id},"name":"{name}"}}"#));
            answers.insert(
                format!("GET /repos/{repo}/releases/assets/{id}"),
                fake_http::Answer::new(302, "")
                    .with_header("location", &format!("{}/{tag}/{name}", self.storage.url)),
            );
            answers.insert(
                format!("STORAGE /{tag}/{name}"),
                fake_http::Answer::new(200, *body),
            );
        }
        answers.insert(
            format!("GET /repos/{repo}/releases/tags/{tag}"),
            fake_http::Answer::new(
                200,
                format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, assets.join(",")),
            ),
        );
    }

    /// `repo`'s tarball at `commit`, `body`, redirected to the fake storage
    /// as GitHub's is.
    pub fn tarball(&self, repo: &str, commit: &str, body: &str) {
        let mut answers = self.answers.lock().unwrap();
        answers.insert(
            format!("GET /repos/{repo}/tarball/{commit}"),
            fake_http::Answer::new(302, "").with_header(
                "location",
                &format!("{}/tarball/{repo}/{commit}", self.storage.url),
            ),
        );
        answers.insert(
            format!("STORAGE /tarball/{repo}/{commit}"),
            fake_http::Answer::new(200, body),
        );
    }

    pub fn url(&self) -> String {
        self.fake.url.clone()
    }

    /// Every request so far.
    pub fn seen(&self) -> Vec<fake_http::Seen> {
        self.fake.seen()
    }

    /// Every request to the storage so far.
    pub fn stored(&self) -> Vec<fake_http::Seen> {
        self.storage.seen()
    }

    /// `METHOD path` of every request so far.
    pub fn lines(&self) -> Vec<String> {
        self.seen().iter().map(fake_http::Seen::line).collect()
    }
}
