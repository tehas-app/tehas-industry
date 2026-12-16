//! The hop from 2.1 (tehas-app/tehas-interface#24): the released 2.1
//! programs run a made-up host, and this tree's programs go on from the
//! settings, the secrets and the state they left.
//!
//! The host is a folder of the run's own: the settings of
//! `tests/fixtures/hop-from-2.1`, made-up secrets, the loop's and the
//! workshop's state, and stand-ins for what a host has beside industry: an
//! `incus` that refuses everything, the gate's `ssh`, pi, and the shared
//! made-up GitHub and factory. Every program runs with that folder as its HOME and its
//! stand-ins first on the PATH, and listens on 127.0.0.1 alone, so a run
//! reaches no machine, no unit and no industry of the computer it is on.
//! `industry doctor` is not run: it is root's, and reads the computer's own
//! host.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bytes::Bytes;
use github_client::fake;
use http_body_util::{BodyExt, Full};
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use mcp::FactoryTool;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testing::fake_mcp;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::{copy, read, unpack};

/// The settings of a host on 2.1.
const FIXTURE: &str = "crates/xtask/tests/fixtures/hop-from-2.1";

/// The sites of the fixture's `[workshop] url`.
const LANDING: &str = "industry.example.org";
const CHAT: &str = "chat.example.org";

/// What is said to the session on 2.1, and the stand-in pi's reply.
const SAID: &str = "hello from 2.1";
const REPLY: &str = "It printed `hello-from-shell`.";

/// The issue pinned in the queue on 2.1.
const PINNED: u64 = 9;

/// How long one thing may take to come about.
const WITHIN: Duration = Duration::from_secs(30);

/// What a browser or a program asks of the workshop before and after the
/// hop, each signed in and signed out.
const ASKED: [(&str, &str); 16] = [
    (LANDING, "/"),
    (LANDING, "/health"),
    (LANDING, "/usage.json"),
    (LANDING, "/live"),
    (LANDING, "/factory/acme-web"),
    (LANDING, "/factory/acme-web/milestones"),
    (LANDING, "/factory/acme-web/releases"),
    (LANDING, "/factory/acme-web/usage.json"),
    (LANDING, "/f/acme-web/t/9"),
    (LANDING, "/nonsense"),
    (CHAT, "/"),
    (CHAT, "/acme-web/ticket/9"),
    (CHAT, "/api/factories"),
    (CHAT, "/api/acme-web/waits"),
    (CHAT, "/api/acme-web/events?viewer=w1"),
    ("acme-web.example.org", "/host/bridge.json"),
];

/// The pages whose scripts and styles are read too, signed in.
const PAGES: [(&str, &str); 4] = [
    (LANDING, "/"),
    (LANDING, "/factory/acme-web"),
    (LANDING, "/f/acme-web/t/9"),
    (CHAT, "/"),
];

/// The hop, one line for each thing that held; Err names the first that did
/// not, since what comes after stands on it.
pub(super) fn run(root: &Path, tag: &str, tarball: &[u8], scratch: &Path) -> Result<(), String> {
    let old = Programs {
        name: tag.to_owned(),
        industry: scratch.join("old/industry"),
        workshop: scratch.join("old/industry-workshop"),
    };
    std::fs::create_dir(scratch.join("old")).map_err(|e| format!("{tag}: {e}"))?;
    unpack(tarball, "industry", &old.industry)?;
    unpack(tarball, "industry-workshop", &old.workshop)?;
    let new = built(root)?;
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("the runtime: {e}"))?;
    let mut issue = fake::OpenIssue::new(PINNED, "Fix the map");
    issue.labels = vec![queue::ticket::READY.to_owned()];
    let github = fake::start(fake::Script {
        open_work: Some(vec![issue]),
        ..fake::Script::default()
    });
    let factory = fake_mcp::start(
        fake_mcp::Script::default()
            .tool(
                FactoryTool::Status.name(),
                json!({"status": "pass", "cycles": []}),
            )
            .tool(
                FactoryTool::Events.name(),
                json!({"events": [], "next": "c1"}),
            ),
    );
    let host = Host::new(root, &scratch.join("host"), &github.url, &factory.url)?;
    let hop = || -> Result<(), String> {
        let given = host.given()?;
        host.settings_read(&old, &new)?;
        let failing = host.loop_wrote(&old)?;
        let before = rt.block_on(host.workshop_wrote(&old))?;
        host.loop_read(&new, &failing)?;
        rt.block_on(host.workshop_read(&new, &before))?;
        let after = host.given()?;
        let changed: Vec<_> = given
            .iter()
            .chain(&after)
            .filter(|(p, _)| given.get(*p) != after.get(*p))
            .map(|(p, _)| p.display().to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if changed.is_empty() {
            ok("no settings file and no secret was written, added or taken away");
            Ok(())
        } else {
            Err(format!("settings or secrets changed: {changed:?}"))
        }
    };
    hop().map_err(|why| format!("FAIL from {tag} to this tree: {why}"))
}

fn ok(said: &str) {
    println!("ok   {said}");
}

/// The two programs of a release, or of this tree.
struct Programs {
    name: String,
    industry: PathBuf,
    workshop: PathBuf,
}

/// This tree's programs, from the gate's own build of every test
/// ([`xtask::quick::BUILD`]), which makes them too: after the gate's tests
/// nothing is left to build.
fn built(root: &Path) -> Result<Programs, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(&cargo)
        .args(xtask::quick::BUILD)
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("{cargo}: {e}"))?;
    if !out.status.success() {
        return Err("this tree does not build".into());
    }
    let said = String::from_utf8_lossy(&out.stdout);
    let program = |name: &str| {
        xtask::quick::program(&said, name).ok_or_else(|| format!("the build made no {name}"))
    };
    Ok(Programs {
        name: "this tree".into(),
        industry: program("industry")?,
        workshop: program("industry-workshop")?,
    })
}

/// What the 2.1 workshop answered and kept, for the same questions after.
struct Before {
    answers: Vec<(String, Shape)>,
    cookies: BTreeSet<String>,
    factories: Factories,
    lines: Lines,
    queue: Queue,
    files: Files,
}

/// The files the pages name, each with its status and bytes.
type Files = BTreeMap<String, (u16, Bytes)>;

/// A part the loop's `liveness.json` holds as failing, and since when.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct FailPart {
    #[serde(default)]
    since: Value,
}

/// The parts `liveness.json` holds as failing.
#[derive(Deserialize)]
struct Liveness {
    #[serde(default)]
    failing: BTreeMap<String, FailPart>,
}

/// What `status --json` says of the loop's liveness.
#[derive(Deserialize)]
struct StatusOut {
    #[serde(default)]
    liveness: Vec<StatusLine>,
}

/// One line of it: a part, and since when it fails, as `status` says it.
#[derive(Deserialize)]
struct StatusLine {
    #[serde(default)]
    name: String,
    #[serde(rename = "failing_since", default)]
    failing_since: Option<Value>,
}

/// What the queue answer says that the state keeps: the order a person
/// made, not when GitHub was last read. The rest of the answer is the
/// reading of the moment, and is not asked of.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Queue {
    #[serde(default)]
    order: Value,
    #[serde(default)]
    next: Value,
    #[serde(default)]
    view: Value,
}

/// The lines the chat keeps, whether the answer brings an array or one
/// line on its own.
#[derive(Clone, Debug, PartialEq)]
struct Lines {
    rows: Vec<Value>,
}

impl Lines {
    /// Whether these begin with `earlier`, row for row.
    fn begins_with(&self, earlier: &Lines) -> bool {
        self.rows.starts_with(&earlier.rows)
    }
}

impl<'de> Deserialize<'de> for Lines {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let whole = Value::deserialize(deserializer)?;
        Ok(Lines {
            rows: match whole {
                Value::Array(rows) => rows,
                other => vec![other],
            },
        })
    }
}

/// What the factories answer said, whole: the same answer must come after.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(transparent)]
struct Factories {
    given: Value,
}

/// The made-up host.
struct Host {
    dir: PathBuf,
    github: String,
    port: u16,
}

impl Host {
    /// The host's folders, settings, secrets and stand-ins under `dir`.
    fn new(root: &Path, dir: &Path, github: &str, mcp: &str) -> Result<Host, String> {
        for d in [
            "bin", "home", "log", "tmp", "state", "secrets", "gateway", "archive", "tickets",
        ] {
            let d = dir.join(d);
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let host = Host {
            dir: dir.to_owned(),
            github: github.to_owned(),
            port: free_port()?,
        };
        copy(&root.join(FIXTURE), &host.settings())?;
        let toml = host.settings().join(settings::INDUSTRY_FILE);
        let mut text = read(&toml)?.replace("\"/hop/", &format!("\"{}/", dir.display()));
        for (port, to) in [
            ("8490", host.port),
            ("8480", free_port()?),
            ("8493", free_port()?),
        ] {
            let port = format!("127.0.0.1:{port}");
            if !text.contains(&port) {
                return Err(format!("{FIXTURE}: no {port} to change"));
            }
            text = text.replace(&port, &format!("127.0.0.1:{to}"));
        }
        std::fs::write(&toml, text).map_err(|e| format!("{}: {e}", toml.display()))?;

        let env = host.settings().join("factories/acme-web/millwright.env");
        let text = format!("{}MW_MCP_URL={mcp}\n", read(&env)?);
        std::fs::write(&env, text).map_err(|e| format!("{}: {e}", env.display()))?;

        let pem = read(&root.join("crates/github-client/tests/fixtures/test-app-key.pem"))?;
        for (name, value) in [
            (settings::GITHUB_APP_KEY, pem.as_str()),
            (settings::GITHUB_CLIENT_ID, "client-id"),
            (settings::GITHUB_CLIENT_SECRET, "client-secret"),
            ("INDUSTRY_WORKSHOP_GATE_KEY", "not a real key"),
            ("INDUSTRY_MCP_KEY_ACME_WEB", fake_mcp::KEY),
            ("INDUSTRY_ANNEX_OBEYA_KEY", "not-a-real-annex-key"),
            (
                "INDUSTRY_WORKSHOP_SENDER_WORK_SESSION",
                "not-a-real-sender-key",
            ),
        ] {
            host.file(&format!("secrets/{name}"), value, 0o600)?;
        }

        let at = |p: &str| dir.join(p).display().to_string();
        host.file("bin/incus", "#!/bin/sh\nexit 1\n", 0o755)?;
        // The gate: `factory api` answers as a factory with the start order,
        // `factory order` holds the issues it is sent, and the status is
        // the one the program on the host gives, `bin/industry`.
        let api = json!({"api": 1, "repo": "acme/acme-web", "features":
            ["status", "limit", "start-order", "host-message", "refresh-pr", "host-start",
             "history", "mcp-dashboard-keys", "state-move", "clean", "disk", "cycle-writes",
             "settings-rules", "status-previews", "answer", "question"]});
        host.file(
            "bin/ssh",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n\
                 *' factory api '*) echo '{api}' ;;\n\
                 *' factory order '*)\n\
                 i=$(printf '%s' \"$*\" | sed -n 's/.*--issues \\([0-9,]*\\).*/\\1/p')\n\
                 echo '{{\"api\":1,\"state\":\"ok\",\"issues\":['\"$i\"'],\"only\":true,\
                 \"reason\":\"industry queue\"}}' ;;\n\
                 *' factory '*) exit 1 ;;\n\
                 *' status'*) exec '{}' status --json --repo '{}' --state '{}' ;;\n\
                 *) exit 1 ;;\nesac\n",
                at("bin/industry"),
                at("settings"),
                at("state/loop"),
            ),
            0o755,
        )?;
        let pi = root.join("crates/workshop-sessions/tests/fixtures/fake-pi");
        host.file(
            "bin/pi",
            &format!(
                "#!/bin/sh\nFAKE_PI_LOG='{}' exec '{}' \"$@\"\n",
                at("log"),
                pi.display()
            ),
            0o755,
        )?;
        Ok(host)
    }

    fn settings(&self) -> PathBuf {
        self.dir.join("settings")
    }

    fn file(&self, name: &str, text: &str, mode: u32) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let path = self.dir.join(name);
        std::fs::write(&path, text)
            .and_then(|()| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// `program` as this host runs it: nothing of the caller's environment.
    fn command(&self, program: &Path) -> Command {
        let mut c = Command::new(program);
        c.env_clear()
            .env("HOME", self.dir.join("home"))
            .env("TMPDIR", self.dir.join("tmp"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            )
            .current_dir(&self.dir)
            .stdin(Stdio::null());
        c
    }

    /// `industry <args>` of `p`: its exit, and all it said.
    fn industry(&self, p: &Programs, args: &[&str]) -> Result<(i32, String), String> {
        let out = self
            .command(&p.industry)
            .args(args)
            .output()
            .map_err(|e| format!("{}: {e}", p.industry.display()))?;
        Ok((
            out.status.code().unwrap_or(-1),
            format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
        ))
    }

    /// The settings and the secrets as they are: each file's mode and hash.
    fn given(&self) -> Result<BTreeMap<PathBuf, (u32, String)>, String> {
        use std::os::unix::fs::PermissionsExt;
        let mut found = BTreeMap::new();
        let mut dirs = vec![self.settings(), self.dir.join("secrets")];
        while let Some(dir) = dirs.pop() {
            let say = |e| format!("{}: {e}", dir.display());
            for entry in std::fs::read_dir(&dir).map_err(say)? {
                let path = entry.map_err(say)?.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let say = |e| format!("{}: {e}", path.display());
                let mode = std::fs::metadata(&path).map_err(say)?.permissions().mode();
                let bytes = std::fs::read(&path).map_err(say)?;
                found.insert(path, (mode, hex(&bytes)));
            }
        }
        Ok(found)
    }

    /// `settings check` of both programs on the same tree: 2.1's takes it,
    /// and this tree's says nothing 2.1's did not.
    fn settings_read(&self, old: &Programs, new: &Programs) -> Result<(), String> {
        let settings = self.settings().display().to_string();
        let ask = ["settings", "check", "--repo", &settings];
        let (code, said) = self.industry(old, &ask)?;
        if code != 0 {
            return Err(format!("{} refuses {FIXTURE}: {said}", old.name));
        }
        let (now, says) = self.industry(new, &ask)?;
        let more = new_lines(&said, &says);
        if now != 0 || !more.is_empty() {
            return Err(format!(
                "settings check exits {now} on 2.1's settings and says what {} does not:\n{}",
                old.name,
                more.join("\n")
            ));
        }
        ok("the settings of 2.1: settings check passes and says nothing new");
        Ok(())
    }

    fn at_work(&self, p: &Programs) -> Result<(), String> {
        let link = self.dir.join("bin/industry");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&p.industry, &link)
            .map_err(|e| format!("{}: {e}", link.display()))
    }

    /// One turn of `p`'s loop on the host's state, and what it then holds as
    /// failing.
    fn turn(&self, p: &Programs) -> Result<BTreeMap<String, FailPart>, String> {
        let settings = self.settings().display().to_string();
        let state = self.dir.join("state/loop");
        let dir = state.display().to_string();
        let (code, said) =
            self.industry(p, &["loop", "--once", "--repo", &settings, "--state", &dir])?;
        if code != 0 {
            return Err(format!("the loop of {} exits {code}:\n{said}", p.name));
        }
        // It starts afresh, and says so, on a liveness file it cannot read.
        if said.contains("starts afresh") {
            return Err(format!("the loop of {} lost its state:\n{said}", p.name));
        }
        let kept: Liveness = json_of(&read(&state.join("liveness.json"))?)?;
        Ok(kept.failing)
    }

    /// `status` of `p` on the state as it is, as a person and a program read
    /// it.
    fn status(&self, p: &Programs) -> Result<StatusOut, String> {
        let settings = self.settings().display().to_string();
        let state = self.dir.join("state/loop").display().to_string();
        let mut args = factory_api::status_args(&settings, &state);
        let asked: Vec<&str> = args.iter().map(String::as_str).collect();
        let (code, said) = self.industry(p, &asked)?;
        if code != 0 {
            return Err(format!("status of {} exits {code}:\n{said}", p.name));
        }
        args.push("--json".to_owned());
        let asked: Vec<&str> = args.iter().map(String::as_str).collect();
        let (code, said) = self.industry(p, &asked)?;
        if code != 0 {
            return Err(format!("status --json of {} exits {code}:\n{said}", p.name));
        }
        json_of(&said)
    }

    /// The 2.1 loop writes its state: a factory that does not answer, so
    /// alerts and failures are in it.
    fn loop_wrote(&self, old: &Programs) -> Result<BTreeMap<String, FailPart>, String> {
        self.at_work(old)?;
        let failing = self.turn(old)?;
        if failing.is_empty() {
            return Err(format!("the loop of {} held nothing as failing", old.name));
        }
        Ok(failing)
    }

    /// This tree reads the loop's state: `status` says what the 2.1 turn
    /// wrote, and a turn of its own goes on from it.
    fn loop_read(
        &self,
        new: &Programs,
        failing: &BTreeMap<String, FailPart>,
    ) -> Result<(), String> {
        self.at_work(new)?;
        let status = self.status(new)?;
        let said: BTreeMap<String, String> = status
            .liveness
            .iter()
            .filter_map(|p| {
                p.failing_since
                    .as_ref()
                    .filter(|v| !v.is_null())
                    .map(|v| (p.name.clone(), v.to_string()))
            })
            .collect();
        if said != since(failing) {
            return Err(format!(
                "status reads {said:?} of 2.1's state, which holds {failing:?}"
            ));
        }
        ok("the loop's state of 2.1: status reads it");
        let now = self.turn(new)?;
        if since(&now) != since(failing) {
            return Err(format!(
                "a turn of the loop holds {now:?}, where 2.1's held {failing:?}"
            ));
        }
        ok("the loop's state of 2.1: a turn of the loop goes on from it");
        Ok(())
    }

    /// The workshop of `p` at work on the host's state.
    async fn serve(&self, p: &Programs) -> Result<Served, String> {
        let mut c = self.command(&p.workshop);
        let at = |d: &str| self.dir.join(d);
        // The sign-in is read from --secrets, as a start that is not root
        // reads it: the one form both releases take without root.
        c.arg("serve")
            .arg("--repo")
            .arg(self.settings())
            .arg("--state")
            .arg(at("state/workshop"))
            .arg("--secrets")
            .arg(at("secrets"))
            .arg("--pi")
            .arg(at("bin/pi"))
            .args(["--github-api", &self.github, "--github-web", &self.github])
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = tokio::process::Command::from(c)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("{}: {e}", p.workshop.display()))?;
        let stderr = child.stderr.take().ok_or("the workshop has no stderr")?;
        let mut lines = BufReader::new(stderr).lines();
        let mut said = String::new();
        let listens = async {
            while let Ok(Some(line)) = lines.next_line().await {
                said.push_str(&line);
                said.push('\n');
                if line.starts_with("industry-workshop: listening on ") {
                    return true;
                }
            }
            false
        };
        if !tokio::time::timeout(WITHIN, listens).await.unwrap_or(false) {
            return Err(format!("the workshop of {} did not start:\n{said}", p.name));
        }
        // Read on, so it never waits on a full pipe.
        tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });
        Ok(Served { child })
    }

    /// The 2.1 workshop writes its state: a person signs in, talks to the
    /// session and pins an issue. What it answered is kept.
    async fn workshop_wrote(&self, old: &Programs) -> Result<Before, String> {
        let served = self.serve(old).await?;
        let mut b = Browser::new(self.port);
        b.sign_in().await?;
        // The queue is read from GitHub before a move is taken.
        b.until("the queue", "/api/acme-web/queue", |q: &Queue| {
            !q.view.is_null()
        })
        .await?;
        let pin = json!({"kind": "pin", "pin": {"issue": PINNED}, "at": 0});
        b.press("/api/acme-web/queue", &pin).await?;
        b.press("/api/acme-web/say", &json!({"text": SAID})).await?;
        b.until(
            "the session's reply",
            "/api/acme-web/lines?after=0",
            |l: &Lines| texts(l).iter().any(|t| t == REPLY),
        )
        .await?;
        let before = Before {
            answers: b.answers().await?,
            cookies: b.jar.keys().cloned().collect(),
            factories: b.json("/api/factories").await?,
            lines: b.json("/api/acme-web/lines?after=0").await?,
            queue: b.json("/api/acme-web/queue").await?,
            files: b.page_files().await?,
        };
        served.stop(old).await?;
        Ok(before)
    }

    /// This tree's workshop on that state: the same addresses answer in the
    /// same way, what was said and pinned is there, and the pages are drawn
    /// with the Interface's files.
    async fn workshop_read(&self, new: &Programs, before: &Before) -> Result<(), String> {
        let served = self.serve(new).await?;
        let mut b = Browser::new(self.port);
        b.sign_in().await?;
        let cookies: BTreeSet<String> = b.jar.keys().cloned().collect();
        if cookies != before.cookies {
            return Err(format!(
                "the sign-in sets {cookies:?}, where 2.1's set {:?}",
                before.cookies
            ));
        }
        ok("the workshop starts on 2.1's settings, secrets and state, and a person signs in");

        b.until("2.1's queue", "/api/acme-web/queue", |q: &Queue| {
            *q == before.queue
        })
        .await?;
        let lines: Lines = b.json("/api/acme-web/lines?after=0").await?;
        if !lines.begins_with(&before.lines) {
            return Err(format!(
                "the chat holds {lines:?}, which does not begin with 2.1's {:?}",
                before.lines
            ));
        }
        let factories: Factories = b.json("/api/factories").await?;
        if factories != before.factories {
            return Err(format!(
                "the factories are {factories:?}, where 2.1 said {:?}",
                before.factories
            ));
        }
        ok("the workshop's state of 2.1: the chat, the pin and the factories are there");

        // Some answers wait on a first read of GitHub or the gate.
        let end = Instant::now() + WITHIN;
        loop {
            let differ = differing(&before.answers, &b.answers().await?);
            if differ.is_empty() {
                break;
            }
            if Instant::now() > end {
                return Err(format!(
                    "an address answers otherwise than on 2.1:\n{}",
                    differ.join("\n")
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        ok(&format!(
            "{} addresses answer as on 2.1, signed in and signed out",
            ASKED.len()
        ));

        let files = b.page_files().await?;
        for (name, (status, body)) in &files {
            if let Some(why) = file_fault(name, *status, body) {
                return Err(format!("a page names {name}, {why}"));
            }
            // A browser keeps a file under its hashed name for good.
            if before
                .files
                .get(name)
                .is_some_and(|b| b != &(*status, body.clone()))
            {
                return Err(format!(
                    "{name} is served with other bytes than on 2.1, where a browser kept it"
                ));
            }
        }
        ok(&format!(
            "{} pages are served, and the {} files they name are the Interface's",
            PAGES.len(),
            files.len()
        ));
        served.stop(new).await
    }
}

/// A port of 127.0.0.1 that was free a moment ago.
fn free_port() -> Result<u16, String> {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("no free port on 127.0.0.1: {e}"))
}

/// A running workshop, killed when dropped.
struct Served {
    child: tokio::process::Child,
}

impl Served {
    /// Stops it as systemd does, so it ends its session and its writes.
    async fn stop(mut self, p: &Programs) -> Result<(), String> {
        let pid = self.child.id().ok_or("the workshop ended by itself")?;
        Command::new("sh")
            .args(["-c", "kill -TERM \"$0\"", &pid.to_string()])
            .status()
            .map_err(|e| format!("sh: {e}"))?;
        match tokio::time::timeout(WITHIN, self.child.wait()).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(s)) => Err(format!("the workshop of {} ended with {s}", p.name)),
            Ok(Err(e)) => Err(format!("the workshop of {}: {e}", p.name)),
            Err(_) => Err(format!("the workshop of {} did not stop", p.name)),
        }
    }
}

/// What of an answer must be the same after the hop: not the body, whose
/// pages may change with a release.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shape {
    status: u16,
    kind: String,
    /// Where it sends the browser, without the query, which holds a nonce.
    to: String,
    cookies: BTreeSet<String>,
}

struct Answer {
    shape: Shape,
    query: String,
    set: Vec<(String, String)>,
    body: Bytes,
}

/// A person's browser, one window: its cookies, for every site of the host.
struct Browser {
    port: u16,
    jar: BTreeMap<String, String>,
}

impl Browser {
    fn new(port: u16) -> Browser {
        Browser {
            port,
            jar: BTreeMap::new(),
        }
    }

    async fn ask(
        &self,
        method: &str,
        host: &str,
        path: &str,
        signed: bool,
        body: String,
    ) -> Result<Answer, String> {
        let said = |e: String| format!("{method} {host}{path}: {e}");
        let asked = async {
            let stream = tokio::net::TcpStream::connect(("127.0.0.1", self.port))
                .await
                .map_err(|e| e.to_string())?;
            let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
                .await
                .map_err(|e| e.to_string())?;
            tokio::spawn(conn);
            let mut req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, host)
                .header("x-viewer", "w1");
            if signed {
                let jar: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
                req = req.header(header::COOKIE, jar.join("; "));
            }
            let req = req
                .body(Full::new(Bytes::from(body)))
                .map_err(|e| e.to_string())?;
            let resp = tx.send_request(req).await.map_err(|e| e.to_string())?;
            let of = |name: header::HeaderName| {
                let v = resp.headers().get(name).and_then(|v| v.to_str().ok());
                v.unwrap_or("").to_owned()
            };
            let (kind, location) = (of(header::CONTENT_TYPE), of(header::LOCATION));
            let (to, query) = location.split_once('?').unwrap_or((&location, ""));
            let set: Vec<(String, String)> = resp
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|c| c.to_str().ok()?.split(';').next()?.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            let shape = Shape {
                status: resp.status().as_u16(),
                kind: kind.clone(),
                to: to.to_owned(),
                cookies: set.iter().map(|(k, _)| k.clone()).collect(),
            };
            // A stream has no end to read to.
            let body = if kind.starts_with("text/event-stream") {
                Bytes::new()
            } else {
                let body = resp.into_body().collect().await;
                body.map_err(|e| e.to_string())?.to_bytes()
            };
            Ok(Answer {
                shape,
                query: query.to_owned(),
                set,
                body,
            })
        };
        tokio::time::timeout(WITHIN, asked)
            .await
            .unwrap_or_else(|_| Err("no answer in time".to_owned()))
            .map_err(said)
    }

    async fn get(&self, host: &str, path: &str, signed: bool) -> Result<Answer, String> {
        self.ask("GET", host, path, signed, String::new()).await
    }

    /// Signs in on the chat's site through the made-up GitHub, as a person
    /// does, and keeps the cookies.
    async fn sign_in(&mut self) -> Result<(), String> {
        let start = self.get(CHAT, "/auth/signin?back=%2F", false).await?;
        let state = start
            .query
            .split('&')
            .find_map(|kv| kv.strip_prefix("state="))
            .ok_or_else(|| format!("the sign-in sends nobody to GitHub: {:?}", start.shape))?
            .to_owned();
        self.keep(start.set);
        let back = format!("/auth/callback?code=good&state={state}");
        let back = self.get(CHAT, &back, true).await?;
        let shape = back.shape;
        self.keep(back.set);
        let who = self.get(CHAT, "/api/factories", true).await?;
        if who.shape.status == 200 {
            Ok(())
        } else {
            Err(format!(
                "the sign-in did not go through: {shape:?}, then {:?}",
                who.shape
            ))
        }
    }

    fn keep(&mut self, set: Vec<(String, String)>) {
        self.jar.extend(set);
    }

    /// The JSON at `path` of the chat's site, read as `T`.
    async fn json<T>(&self, path: &str) -> Result<T, String>
    where
        T: DeserializeOwned,
    {
        let a = self.get(CHAT, path, true).await?;
        if a.shape.status != 200 {
            return Err(format!("{CHAT}{path}: {:?}", a.shape));
        }
        json_of(&String::from_utf8_lossy(&a.body))
    }

    async fn press(&self, path: &str, what: &impl Serialize) -> Result<(), String> {
        let body = serde_json::to_string(what).map_err(|e| format!("POST {CHAT}{path}: {e}"))?;
        let a = self.ask("POST", CHAT, path, true, body).await?;
        if a.shape.status == 200 {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&a.body);
        Err(format!("POST {CHAT}{path}: {:?}: {said}", a.shape))
    }

    /// Asks `path` until its JSON, read as `T`, is `good`, or says what it
    /// was last.
    async fn until<T>(
        &self,
        what: &str,
        path: &str,
        good: impl Fn(&T) -> bool,
    ) -> Result<(), String>
    where
        T: DeserializeOwned + std::fmt::Debug,
    {
        let end = Instant::now() + WITHIN;
        loop {
            let v: T = self.json(path).await?;
            if good(&v) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("{what} did not come: {v:?}"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Every file the [`PAGES`] name, each page being one of acme-web.
    async fn page_files(&self) -> Result<Files, String> {
        let mut files = Files::new();
        for (host, path) in PAGES {
            let page = self.get(host, path, true).await?;
            let shown = String::from_utf8_lossy(&page.body);
            let html = page.shape.kind.starts_with("text/html");
            if page.shape.status != 200 || !html || !shown.contains("acme-web") {
                return Err(format!(
                    "{host}{path} is not a page of acme-web: {:?}",
                    page.shape
                ));
            }
            let named = named_files(&shown);
            if named.is_empty() {
                return Err(format!("{host}{path} names no script and no style"));
            }
            for name in named {
                match files.entry(name) {
                    std::collections::btree_map::Entry::Vacant(e) => {
                        let file = self.get(host, e.key(), false).await?;
                        e.insert((file.shape.status, file.body));
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {}
                }
            }
        }
        Ok(files)
    }

    /// The shape of every answer to [`ASKED`], signed in and signed out.
    async fn answers(&self) -> Result<Vec<(String, Shape)>, String> {
        let mut all = Vec::new();
        for (host, path) in ASKED {
            for (signed, how) in [(true, "signed in"), (false, "signed out")] {
                let a = self.get(host, path, signed).await?;
                all.push((format!("{host}{path} {how}"), a.shape));
            }
        }
        Ok(all)
    }
}

fn json_of<T: DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("not JSON, {e}: {text}"))
}

fn hex(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The lines of `now` that `before` does not have.
fn new_lines<'a>(before: &str, now: &'a str) -> Vec<&'a str> {
    let had: BTreeSet<&str> = before.lines().collect();
    now.lines().filter(|l| !had.contains(l)).collect()
}

/// Each failing part of `liveness.json`, by name, with since when.
fn since(failing: &BTreeMap<String, FailPart>) -> BTreeMap<String, String> {
    failing
        .iter()
        .map(|(name, f)| (name.clone(), f.since.to_string()))
        .collect()
}

/// The text of each line the chat holds.
fn texts(lines: &Lines) -> Vec<String> {
    lines
        .rows
        .iter()
        .filter_map(|l| l["line"]["text"].as_str().map(str::to_owned))
        .collect()
}

/// Each address whose answer changed its shape.
fn differing(before: &[(String, Shape)], now: &[(String, Shape)]) -> Vec<String> {
    before
        .iter()
        .zip(now)
        .filter(|(b, n)| b != n)
        .map(|((at, b), (_, n))| format!("{at}: {n:?}, on 2.1 {b:?}"))
        .collect()
}

/// Each script and style `page` names, in its links and its import map.
fn named_files(page: &str) -> BTreeSet<String> {
    page.split('"')
        .filter(|w| w.starts_with('/') && !w.starts_with("//"))
        .filter(|w| w.ends_with(".js") || w.ends_with(".css"))
        .map(str::to_owned)
        .collect()
}

/// Why a file a page names is not served as the Interface has it, by the
/// Interface's own lookup in the pinned crate.
fn file_fault(name: &str, status: u16, body: &[u8]) -> Option<String> {
    let want = workshop::pages::asset(name).or_else(|| workshop::pages::ticket_asset(name));
    match want {
        _ if status != 200 => Some(format!("which answers {status}")),
        None => Some("which is no file of the Interface".to_owned()),
        Some((_, want)) if want != body => Some("which is not the Interface's file".to_owned()),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_s_files_are_read_from_its_links_and_its_import_map() {
        let page = r#"<link rel="stylesheet" href="/pages.f1aa6cca.css">
            <script type="importmap">{"imports":{"/kit.js":"/kit.444b2e6b.js"}}</script>
            <a href="/factory/acme-web">x</a><script src="//elsewhere/x.js"></script>"#;
        assert_eq!(
            named_files(page).into_iter().collect::<Vec<_>>(),
            ["/kit.444b2e6b.js", "/kit.js", "/pages.f1aa6cca.css"]
        );
    }

    /// A file that is missing, changed, or not the Interface's is a fault.
    #[test]
    fn a_file_that_is_not_the_interface_s_is_a_fault() {
        for name in [workshop::KIT_JS, workshop::PAGES_CSS, "/kit.js"] {
            let (_, bytes) = workshop::pages::asset(name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(file_fault(name, 200, bytes), None, "{name}");
            assert!(file_fault(name, 404, bytes).is_some());
            assert!(file_fault(name, 200, b"changed").is_some());
        }
        assert!(file_fault("/gone.00000000.js", 200, b"x").is_some());
    }

    #[test]
    fn only_a_line_2_1_did_not_say_is_new() {
        let before = "industry: a note\nindustry: the settings are good\n";
        assert!(new_lines(before, "industry: the settings are good\n").is_empty());
        assert_eq!(
            new_lines(before, "industry: unknown field `x`\n"),
            ["industry: unknown field `x`"]
        );
    }
}
