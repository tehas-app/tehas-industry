//! The hop from 2.1 (tehas-app/tehas-interface#24): the released 2.1
//! programs run a made-up host, and this tree's programs go on from the
//! settings, the secrets and the state they left.
//!
//! The host is a folder of the run's own: the settings of
//! `tests/fixtures/hop-from-2.1`, made-up secrets, the loop's and the
//! workshop's state, and stand-ins for what a host has beside industry: an
//! `incus` that refuses everything, the gate's `ssh`, pi, a made-up factory,
//! and the code host. 2.1's workshop asks a made-up GitHub, and this tree's a
//! made-up adapter host with the same issue and the same person. Every
//! program runs with that folder as its HOME and its stand-ins first on the
//! PATH, and listens on 127.0.0.1 alone, so a run reaches no machine, no unit
//! and no industry of the computer it is on. `industry doctor` is not run: it
//! is root's, and reads the computer's own host.
//!
//! Not covered, and so not a word against a run that passes:
//! - An answer to somebody who is not signed in: a word said to a person who
//!   is that is cut or split by markup or in another encoding than
//!   [`decoded`] reads; what a stream says; other things of a private
//!   repository or of a person, as a ticket's title or a name; and every
//!   address that [`ASKED`], [`CHATS`], [`TICKET_PAGES`] and [`TICKET_READS`]
//!   do not name, as `/factory/acme-web/milestones.json`.
//! - `settings check`: a line 2.1 said that this tree leaves out or says twice.
//! - The session: one that starts and then takes no message.
//! - The state: `pools`, `asked` and `alerts` of `loop.json`, the store's table
//!   `tickets`, and the messages and replies of a ticket's kept chat.
//! - The end: a workshop that hangs, or fails later than [`ENDS_WITHIN`] after
//!   its session's end; and one whose `xtask` was killed, which runs on.
//! - The owner of the settings and the secrets is compared, but no run has seen
//!   another one, since only root can give a file away.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use mcp::FactoryTool;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use testing::{Port, fake_mcp};
use tokio::io::{AsyncBufReadExt, BufReader};

use super::{copy, fake_adapter, fake_github as fake, read, unpack};

/// The settings of a host on 2.1.
const FIXTURE: &str = "crates/xtask/tests/fixtures/hop-from-2.1";

/// The sites of the fixture's `[workshop] url`.
const LANDING: &str = "industry.example.org";
const CHAT: &str = "chat.example.org";

/// What is said to the session on 2.1, and the stand-in pi's reply.
const SAID: &str = "hello from 2.1";
const REPLY: &str = "It printed `hello-from-shell`.";

/// The factory whose chat and pages are asked for, and a name no factory has.
const FACTORY: &str = "acme-web";
const NONE: &str = "acme-none";

/// The chat about the ticket [`PINNED`] in 2.1's store: each row's kind and
/// text, all with [`KEPT`] in them. 2.3 has no such chat and shows its presses
/// alone, to people who are signed in.
const TICKET_CHAT: [(&str, &str); 3] = [
    ("say", "marmalade, please"),
    ("assistant", "marmalade it is"),
    ("press", "asked for marmalade"),
];
const KEPT: &str = "marmalade";

/// Where a ticket's page stands, and where what it is drawn from does, which
/// is for people who are signed in whatever the repository is.
const TICKET_PAGES: [(&str, &str); 2] =
    [(LANDING, "/f/acme-web/t/9"), (CHAT, "/acme-web/ticket/9")];
const TICKET_READS: [(&str, &str); 4] = [
    (LANDING, "/api/acme-web/ticket/9"),
    (LANDING, "/api/acme-web/ticket/9/events"),
    (CHAT, "/api/acme-web/ticket/9"),
    (CHAT, "/api/acme-web/ticket/9/events"),
];

/// The loop's file of what it holds of each pool and factory.
const LOOP: &str = "loop.json";

/// The issue pinned in the queue on 2.1.
const PINNED: u64 = 9;

/// What stands in a ticket's history in 2.1's store.
const HISTORY: &str = "someone assigned this on 2.1";

/// What is said and shown to a person signed in, a word of each: the message
/// ([`SAID`]), the reply ([`REPLY`]) and the chat about a ticket ([`KEPT`]).
/// No answer of this tree's to somebody who is not signed in has one, in its
/// body or in a header, as it is or [`decoded`].
const SAID_SIGNED_IN: [&str; 3] = [SAID, "hello-from-shell", KEPT];

/// What each answer of [`ASKED`] with status 200 has to hold, so that an empty
/// one and one that names an error are not taken for it: by its address, and
/// where the two differ by who asks. A page of the factory that tells nothing
/// has to hold [`SIGN_IN`] in place of its row. An answer without a row is a
/// fault of this test ([`lacking`]). Whose tokens a usage file counts is no
/// part of it.
const HOLDS: [(&str, &[&str]); 17] = [
    ("industry.example.org/ signed out", SIGN_IN),
    (
        "industry.example.org/ signed in",
        &["id=\"pool-main\"", "<b>acme-web</b>"],
    ),
    ("industry.example.org/health", &["ok"]),
    (
        "industry.example.org/usage.json",
        &["\"panel\":", "Token use"],
    ),
    // A stream, which has no end to read to.
    ("industry.example.org/live", &[]),
    ("industry.example.org/nonsense signed out", SIGN_IN),
    (
        "chat.example.org/ signed in",
        &["<div id=\"app\"", "/factory/acme-web\""],
    ),
    ("chat.example.org/api/factories", &["\"name\":\"acme-web\""]),
    // Nobody waits here: a list with nothing in it.
    ("chat.example.org/api/acme-web/waits", &["[]"]),
    // A stream too.
    ("chat.example.org/api/acme-web/events?viewer=w1", &[]),
    (
        "acme-web.example.org/host/bridge.json",
        &["\"bridge\":1", "/factory/acme-web/releases\""],
    ),
    (
        "industry.example.org/factory/acme-web",
        &[
            "<h1 class=\"factory-name\">acme-web</h1>",
            "id=\"usage-body\"",
        ],
    ),
    (
        "industry.example.org/factory/acme-web/milestones",
        &[
            "data-factory=\"acme-web\"",
            "Milestones</h1>",
            "id=\"ms-current\"",
        ],
    ),
    (
        "industry.example.org/factory/acme-web/releases",
        &[
            "data-factory=\"acme-web\"",
            "Releases</h1>",
            "id=\"ms-current\"",
        ],
    ),
    (
        "industry.example.org/factory/acme-web/usage.json",
        &["{\"panel\":", "Token use"],
    ),
    ("industry.example.org/f/acme-web/t/9", TICKET_HOLDS),
    ("chat.example.org/acme-web/ticket/9", TICKET_HOLDS),
];
/// The way to sign in, on the page that asks for it.
const SIGN_IN: &[&str] = &["href=\"/auth/signin"];
const TICKET_HOLDS: &[&str] = &[
    "data-factory=\"acme-web\"",
    "data-issue=\"9\"",
    "data-api=\"/api/acme-web/ticket/9\"",
];

/// The bridge's address of the made-up host: a multicast one, set aside for
/// examples (RFC 6676), so no machine has it. This tree's client takes plain
/// http to a loopback or a private address alone (`net::connect`), and so
/// refuses this one before it makes a socket. For a program that did not,
/// the kernel refuses the TCP connection before anything is sent.
const NOWHERE: &str = "233.252.0.1";

/// How long one thing may take to come about.
const WITHIN: Duration = Duration::from_secs(30);

/// How long a workshop whose session is down may take to end by itself.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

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

/// What this tree's `settings check` says of 2.1's settings and 2.1 did not,
/// each line whole: two keys that 2.3 left, and the app's table under its
/// old name in the two files that hold it. No other line is known.
const NEW_LINES: [&str; 4] = [
    "industry: industry.toml: [workshop] vision_model is ignored, since 2.3 has no chat about a \
     ticket; take it out of the settings repository once no host that shares it runs industry \
     2.2.x",
    "industry: industry.toml: setting `[github]` is deprecated since 2.2: use `[adapter]`. The \
     old name is still read; a later release ends that and says so one release ahead.",
    "industry: factories/acme-api/factory.toml: setting `[github]` is deprecated since 2.2: use \
     `[adapter]`. The old name is still read; a later release ends that and says so one \
     release ahead.",
    "industry: factories/acme-web/factory.toml: [remanufacture] is ignored, since 2.3 has no \
     remanufacture; take it out of the settings repository once no host that shares it runs \
     industry 2.2.x",
];

/// What the names of this tree's cookies on https begin with. 2.1's are the
/// same without it. The rule: a browser keeps a cookie of such a name for the
/// one site that set it, over https.
const COOKIE_PREFIX: &str = "__Host-";

/// The addresses of a factory's chat. None answers somebody who is not
/// signed in, whatever the factory's repository is.
const CHATS: [(&str, &str); 6] = [
    (LANDING, "/chat/acme-web"),
    (CHAT, "/chat/acme-web"),
    (CHAT, "/api/acme-web/lines?after=0"),
    (CHAT, "/api/acme-web/events?viewer=w1"),
    (CHAT, "/api/acme-web/queue"),
    (CHAT, "/api/acme-web/waits"),
];

/// The rule most changed answers stand on.
const FOLLOWS: &str = "a factory's pages, its ticket's and its usage file among them, follow its \
    repository (`page_factory`): a private one's ask for a sign-in and tell nothing before it, \
    and a public one's need none";

/// [`FOLLOWS`] for the pages that open since v2.1.1. That release is read in
/// the notes, and not run here.
const OPENS: &str = "a factory's pages follow its repository (`page_factory`), and a public one's \
    need no sign-in; so since v2.1.1 by the release notes, which this run does not try";

/// The factory's repository: which pages somebody who is not signed in may
/// read depends on it since 2.2.
#[derive(Clone, Copy)]
enum Repository {
    Private,
    Public,
}

impl Repository {
    fn name(self) -> &'static str {
        match self {
            Repository::Private => "private",
            Repository::Public => "public",
        }
    }

    /// The addresses that answer otherwise than on 2.1, as [`Browser::answers`]
    /// names them, each with 2.1's answer and this tree's. All of them are of
    /// somebody who is not signed in.
    fn changed(self) -> &'static [Changed] {
        match self {
            Repository::Private => &[Changed {
                at: "industry.example.org/factory/acme-web/releases signed out",
                on_2_1: OPEN,
                now: SHUT,
                rule: FOLLOWS,
            }],
            Repository::Public => &[
                Changed {
                    at: "industry.example.org/factory/acme-web signed out",
                    on_2_1: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/factory/acme-web/milestones signed out",
                    on_2_1: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/f/acme-web/t/9 signed out",
                    on_2_1: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/factory/acme-web/usage.json signed out",
                    on_2_1: Look {
                        status: 401,
                        kind: "application/problem+json",
                        ..SHUT
                    },
                    now: Look {
                        kind: "application/json",
                        ..OPEN
                    },
                    rule: FOLLOWS,
                },
                Changed {
                    at: "chat.example.org/acme-web/ticket/9 signed out",
                    on_2_1: Look {
                        status: 303,
                        kind: "text/plain; charset=utf-8",
                        to: "https://industry.example.org/auth/pass",
                        cookies: &["industry_signin"],
                        ..SHUT
                    },
                    now: OPEN,
                    rule: "on the chat's site every address wants a sign-in but a ticket's \
                           (`needs_a_sign_in`), which follows the repository",
                },
            ],
        }
    }
}

/// An address whose answer changed: what it is on 2.1 and now.
struct Changed {
    at: &'static str,
    on_2_1: Look,
    now: Look,
    /// The rule of this tree that the change stands on.
    rule: &'static str,
}

/// A [`Shape`] that is written down.
struct Look {
    status: u16,
    kind: &'static str,
    to: &'static str,
    tells: bool,
    cookies: &'static [&'static str],
}

/// A page of the factory.
const OPEN: Look = Look {
    status: 200,
    kind: "text/html; charset=utf-8",
    to: "",
    tells: true,
    cookies: &[],
};

/// The page that asks for a sign-in, the same for a factory that is not there.
const SHUT: Look = Look {
    tells: false,
    ..OPEN
};

impl Look {
    fn is_of(&self, shape: &Shape) -> bool {
        *shape
            == Shape {
                status: self.status,
                kind: self.kind.to_owned(),
                to: self.to.to_owned(),
                tells: self.tells,
                cookies: self.cookies.iter().map(|c| (*c).to_owned()).collect(),
            }
    }
}

/// The hop, once with a private repository and once with a public one, one
/// line for each thing that held; Err names the first of each that did not,
/// since what comes after stands on it.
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
    let mut wrong = Vec::new();
    for repository in [Repository::Private, Repository::Public] {
        let name = repository.name();
        println!("     a factory with a {name} repository:");
        if let Err(why) = hop(root, &old, &new, &scratch.join(name), repository) {
            wrong.push(format!(
                "FAIL from {tag} to this tree, with a {name} repository: {why}"
            ));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

/// The hop of one made-up host in `dir`, whose factory has such a
/// `repository`.
fn hop(
    root: &Path,
    old: &Programs,
    new: &Programs,
    dir: &Path,
    repository: Repository,
) -> Result<(), String> {
    const TITLE: &str = "Fix the map";
    let private = matches!(repository, Repository::Private);
    let rt = tokio::runtime::Runtime::new().map_err(|e| format!("the runtime: {e}"))?;
    let mut issue = fake::OpenIssue::new(PINNED, TITLE);
    issue.labels = vec![queue::ticket::READY.to_owned()];
    let github = fake::start(
        fake::Script {
            open_work: Some(vec![issue]),
            ..fake::Script::default()
        },
        private,
    );
    let adapter = fake_adapter::start("acme/acme-web", private, PINNED, TITLE);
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
    let host = Host::new(root, dir, &factory.url)?;
    // Where 2.1's workshop asks GitHub, and this tree's its adapter host.
    let to_github = ["--github-api", &github.url, "--github-web", &github.url].map(OsString::from);

    let given = host.given()?;
    host.settings_read(old, new)?;
    let looped = host.loop_wrote(old)?;
    let before = rt.block_on(host.workshop_wrote(old, &to_github))?;
    host.loop_read(new, &looped)?;
    rt.block_on(host.workshop_read(new, &adapter.args(), &before, repository))?;
    let after = host.given()?;
    let changed: Vec<_> = given
        .iter()
        .chain(&after)
        .filter(|(p, _)| given.get(*p) != after.get(*p))
        .map(|(p, _)| p.display().to_string())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !changed.is_empty() {
        return Err(format!("settings or secrets changed: {changed:?}"));
    }
    ok(
        "no settings file and no secret was written, added or taken away, and each has the mode \
        and the owner it had, as their folders have",
    );
    Ok(())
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
    answers: Vec<(String, Answer)>,
    cookies: BTreeSet<String>,
    factories: Factories,
    lines: Lines,
    queue: Queue,
    files: Files,
    rows: BTreeSet<String>,
}

/// The files the pages name.
type Files = BTreeMap<String, File>;

/// A file a page names, as it is served.
struct File {
    status: u16,
    body: Bytes,
    /// Whether a browser asks each time before it uses the copy it has.
    asks_first: bool,
}

/// A part the loop's `liveness.json` holds as failing, and since when.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct FailPart {
    #[serde(default)]
    since: Value,
}

/// What the loop holds after a turn, that the next one goes on from.
#[derive(Debug)]
struct Looped {
    failing: BTreeMap<String, FailPart>,
    counts: Counts,
}

/// What `loop.json` keeps of each factory's last answer, for as long as the
/// factory gives none.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Counts {
    #[serde(default)]
    running: Value,
    #[serde(default)]
    installed: Value,
}

/// A file or a folder of the settings and the secrets: its mode, its owner
/// and group, when it was last changed in any way, and a file's hash.
type Given = (u32, u32, u32, (i64, i64), String);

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
    /// The stand-in pi of the sessions' own tests.
    pi: PathBuf,
    port: Port,
    /// The gateway's and the annex's, where nobody answers.
    silent: [Port; 2],
}

impl Host {
    /// The host's folders, settings, secrets and stand-ins under `dir`.
    fn new(root: &Path, dir: &Path, mcp: &str) -> Result<Host, String> {
        for d in [
            "bin", "home", "log", "tmp", "state", "secrets", "gateway", "archive", "tickets",
        ] {
            let d = dir.join(d);
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let host = Host {
            dir: dir.to_owned(),
            pi: root.join("crates/workshop-sessions/tests/fixtures/fake-pi"),
            port: Port::hold(),
            silent: [Port::hold(), Port::hold()],
        };
        copy(&root.join(FIXTURE), &host.settings())?;
        let toml = host.settings().join(settings::INDUSTRY_FILE);
        let mut text = read(&toml)?.replace("\"/hop/", &format!("\"{}/", dir.display()));
        for (port, to) in [
            ("8490", &host.port),
            ("8480", &host.silent[0]),
            ("8493", &host.silent[1]),
        ] {
            let port = format!("127.0.0.1:{port}");
            if !text.contains(&port) {
                return Err(format!("{FIXTURE}: no {port} to change"));
            }
            text = text.replace(&port, &to.at().to_string());
        }
        // The workshop asks an annex at port 80 of the address `[gateway]
        // listen` names, which no setting moves.
        let listen = format!("[gateway]\nlisten = \"{}\"", host.silent[0].at());
        if !text.contains(&listen) {
            return Err(format!("{FIXTURE}: no {listen:?} to change"));
        }
        text = text.replace(&listen, &format!("[gateway]\nlisten = \"{NOWHERE}:8480\""));
        std::fs::write(&toml, text).map_err(|e| format!("{}: {e}", toml.display()))?;

        let env = host.settings().join("factories/acme-web/millwright.env");
        let text = format!("{}MW_MCP_URL={mcp}\n", read(&env)?);
        std::fs::write(&env, text).map_err(|e| format!("{}: {e}", env.display()))?;

        let pem = read(&root.join("crates/testing/fixtures/test-app-key.pem"))?;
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

    /// The settings and the secrets as they are, with every folder of them.
    fn given(&self) -> Result<BTreeMap<PathBuf, Given>, String> {
        use std::os::unix::fs::MetadataExt;
        let mut found = BTreeMap::new();
        let mut paths = vec![self.settings(), self.dir.join("secrets")];
        while let Some(path) = paths.pop() {
            let say = |e| format!("{}: {e}", path.display());
            let of = std::fs::symlink_metadata(&path).map_err(say)?;
            let hash = if of.is_dir() {
                for entry in std::fs::read_dir(&path).map_err(say)? {
                    paths.push(entry.map_err(say)?.path());
                }
                String::new()
            } else {
                hex(&std::fs::read(&path).map_err(say)?)
            };
            let changed = (of.ctime(), of.ctime_nsec());
            found.insert(path, (of.mode(), of.uid(), of.gid(), changed, hash));
        }
        Ok(found)
    }

    /// `settings check` of both programs on the same tree: 2.1's takes it,
    /// and this tree's says [`NEW_LINES`] beside it and nothing else.
    fn settings_read(&self, old: &Programs, new: &Programs) -> Result<(), String> {
        let settings = self.settings().display().to_string();
        let ask = ["settings", "check", "--repo", &settings];
        let (code, said) = self.industry(old, &ask)?;
        if code != 0 {
            return Err(format!("{} refuses {FIXTURE}: {said}", old.name));
        }
        let (now, says) = self.industry(new, &ask)?;
        let more = new_lines(&said, &says);
        if now != 0 || !are_known(&more) {
            return Err(format!(
                "settings check exits {now} on 2.1's settings and says what {} does not:\n{}\n\
                 where these are known:\n{}",
                old.name,
                more.join("\n"),
                NEW_LINES.join("\n")
            ));
        }
        ok(&format!(
            "the settings of 2.1: settings check passes and says the {} new lines that are known",
            NEW_LINES.len()
        ));
        Ok(())
    }

    fn at_work(&self, p: &Programs) -> Result<(), String> {
        let link = self.dir.join("bin/industry");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&p.industry, &link)
            .map_err(|e| format!("{}: {e}", link.display()))
    }

    /// One turn of `p`'s loop on the host's state, and what it then holds.
    fn turn(&self, p: &Programs) -> Result<Looped, String> {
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
        Ok(Looped {
            failing: kept.failing,
            counts: json_of(&read(&state.join(LOOP))?)?,
        })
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
    /// alerts and failures are in it, and what it last answered: a cycle that
    /// runs, and its version. No factory here answers a loop, so those two are
    /// written into 2.1's file, and its next turn takes them and writes them.
    fn loop_wrote(&self, old: &Programs) -> Result<Looped, String> {
        self.at_work(old)?;
        self.turn(old)?;
        let file = self.dir.join("state/loop").join(LOOP);
        let mut held: Value = json_of(&read(&file)?)?;
        held["running"][FACTORY] = json!(1);
        held["installed"][FACTORY] = json!("v2.0.0");
        std::fs::write(&file, held.to_string()).map_err(|e| format!("{}: {e}", file.display()))?;
        let looped = self.turn(old)?;
        if looped.failing.is_empty() {
            return Err(format!("the loop of {} held nothing as failing", old.name));
        }
        let Counts { running, installed } = &looped.counts;
        if running[FACTORY] != 1 || installed[FACTORY] != "v2.0.0" {
            return Err(format!(
                "the loop of {} keeps {:?}",
                old.name, looped.counts
            ));
        }
        Ok(looped)
    }

    /// This tree reads the loop's state: `status` says what the 2.1 turn
    /// wrote, and a turn of its own goes on from it.
    fn loop_read(&self, new: &Programs, Looped { failing, counts }: &Looped) -> Result<(), String> {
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
        if since(&now.failing) != since(failing) || now.counts != *counts {
            return Err(format!(
                "a turn of the loop holds {now:?}, where 2.1's held {failing:?} and {counts:?}"
            ));
        }
        ok("the loop's state of 2.1: a turn of the loop goes on from it");
        Ok(())
    }

    /// The workshop of `p` at work on the host's state, asking the code host
    /// that `forge` names.
    async fn serve(&self, p: &Programs, forge: &[OsString]) -> Result<Served, String> {
        let mut c = self.command(&p.workshop);
        let at = |d: &str| self.dir.join(d);
        // A log of its own: what the pi of another workshop did is not this
        // one's.
        let log = at("log").join(&p.name);
        std::fs::create_dir(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        self.file(
            "bin/pi",
            &format!(
                "#!/bin/sh\nFAKE_PI_LOG='{}' exec '{}' \"$@\"\n",
                log.display(),
                self.pi.display()
            ),
            0o755,
        )?;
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
            .args(forge)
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
        Ok(Served { child, log })
    }

    /// The 2.1 workshop writes its state: a person signs in, talks to the
    /// session and pins an issue. What it answered is kept.
    async fn workshop_wrote(&self, old: &Programs, forge: &[OsString]) -> Result<Before, String> {
        let served = self.serve(old, forge).await?;
        let mut b = Browser::new(self.port.number());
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
        let mut before = Before {
            answers: b.answers().await?,
            cookies: b.jar.keys().cloned().collect(),
            factories: b.json("/api/factories").await?,
            lines: b.json("/api/acme-web/lines?after=0").await?,
            queue: b.json("/api/acme-web/queue").await?,
            files: b.page_files().await?,
            rows: BTreeSet::new(),
        };
        served.stop(old).await?;
        self.ticket_talked_of()?;
        before.rows = self.rows()?;
        Ok(before)
    }

    /// Writes [`TICKET_CHAT`] and [`HISTORY`] into the store that 2.1's
    /// workshop made, with 2.1's own statements: its page takes a message only
    /// with the whole ticket read, which the made-up GitHub does not answer.
    fn ticket_talked_of(&self) -> Result<(), String> {
        let said = |e: rusqlite::Error| format!("a ticket in 2.1's store: {e}");
        let db = self.store()?;
        for (kind, text) in TICKET_CHAT {
            db.execute(
                "INSERT INTO ticket_chat (factory, issue, login, at, kind, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![FACTORY, PINNED.cast_signed(), fake::LOGIN, 1, kind, text],
            )
            .map_err(said)?;
        }
        db.execute(
            "INSERT OR IGNORE INTO ticket_history
                 (factory, issue, at, before, after, source, what)
             VALUES (?1, ?2, 1, 'Not assigned', 'Queued', '\"App\"', ?3)",
            rusqlite::params![FACTORY, PINNED.cast_signed(), HISTORY],
        )
        .map_err(said)?;
        Ok(())
    }

    /// The workshop's store.
    fn store(&self) -> Result<rusqlite::Connection, String> {
        rusqlite::Connection::open(self.dir.join("state/workshop/chat.db"))
            .map_err(|e| format!("the workshop's store: {e}"))
    }

    /// The rows of the store that no page asked here draws: each shift of the
    /// session, by its start, and each step of a ticket's history.
    fn rows(&self) -> Result<BTreeSet<String>, String> {
        let read = || -> Result<BTreeSet<String>, rusqlite::Error> {
            let said = |e: String| rusqlite::Error::InvalidPath(e.into());
            let db = self.store().map_err(said)?;
            let mut rows = db.prepare(
                "SELECT 'shift ' || id || ' of ' || factory || ' from ' || started FROM shifts
                 UNION ALL
                 SELECT 'history of ' || factory || ' #' || issue || ' at ' || at || ': '
                     || before || ', ' || after || ', ' || source || ', ' || what
                 FROM ticket_history",
            )?;
            rows.query_map([], |r| r.get(0))?.collect()
        };
        read().map_err(|e| format!("the workshop's store: {e}"))
    }

    /// This tree's workshop on that state: the same addresses answer in the
    /// same way but for those `repository` names, the chat is for people who
    /// are signed in, what was said and pinned is there, and the pages are
    /// drawn with the Interface's files.
    async fn workshop_read(
        &self,
        new: &Programs,
        forge: &[OsString],
        before: &Before,
        repository: Repository,
    ) -> Result<(), String> {
        let served = self.serve(new, forge).await?;
        let mut b = Browser::new(self.port.number());
        b.keeps_what_was_said = true;
        b.sign_in().await?;
        let cookies: BTreeSet<String> = b.jar.keys().cloned().collect();
        let named: BTreeSet<String> = before
            .cookies
            .iter()
            .map(|c| format!("{COOKIE_PREFIX}{c}"))
            .collect();
        if cookies != named {
            return Err(format!(
                "the sign-in sets {cookies:?}, where {named:?} are known"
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
            // Asked at every pass, so from the first answers on.
            b.the_chat_is_shut().await?;
            b.the_tickets_chat_is_kept_back().await?;
            let now = b.answers().await?;
            let mut differ = differing(&before.answers, &now, repository.changed());
            differ.extend(lacking(&now)?);
            if differ.is_empty() {
                break;
            }
            if Instant::now() > end {
                return Err(format!(
                    "an address answers otherwise than is known:\n{}",
                    differ.join("\n")
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        ok(&format!(
            "{} addresses, signed in and signed out: {} answers changed as is known, the rest \
             are as on 2.1",
            ASKED.len(),
            repository.changed().len()
        ));
        for c in repository.changed() {
            println!("     {}: {}", c.at, c.rule);
        }
        ok("nothing said to a person signed in is in an answer to somebody who is not");
        ok(&format!(
            "the chat: its {} addresses are for people who are signed in",
            CHATS.len()
        ));
        // Signed in, its press is there: the store's rows are read.
        let shown = b.asked_of_ticket(true).await?;
        if !shown.iter().any(|(_, a)| holds_the_chat(a)) {
            return Err("a press on a ticket that 2.1 kept is not on its page".to_owned());
        }
        ok(
            "the chat 2.1 kept about a ticket: its press is there for a person signed in, and \
             nothing of it signed out",
        );

        let files = b.page_files().await?;
        for (name, file) in &files {
            if let Some(why) = file_fault(name, file.status, &file.body) {
                return Err(format!("a page names {name}, {why}"));
            }
            // The rule: a file whose name holds its hash is kept for good, and
            // one that is served `no-cache` is asked for each time, so it may
            // be another now.
            if let Some(was) = before.files.get(name)
                && was.body != file.body
                && !(was.asks_first && file.asks_first)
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
        served.stop(new).await?;
        let rows = self.rows()?;
        let lost: Vec<&String> = before.rows.difference(&rows).collect();
        if !lost.is_empty() {
            return Err(format!("the workshop's store lost what 2.1 kept: {lost:?}"));
        }
        ok("the workshop's store: the shifts and the ticket's history of 2.1 are there");
        Ok(())
    }
}

/// A running workshop, killed when dropped.
struct Served {
    child: tokio::process::Child,
    /// Where the stand-in pi says what became of each start in this workshop.
    log: PathBuf,
}

impl Served {
    /// Waits until the log says `is` of the session.
    async fn until(&self, p: &Programs, what: &str, is: fn(&Path) -> bool) -> Result<(), String> {
        let come = async {
            while !is(&self.log) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(WITHIN, come)
            .await
            .map_err(|_| format!("the workshop of {} did not {what} its session", p.name))
    }

    /// Stops it as systemd does, so it ends its session and its writes: with
    /// SIGTERM, and with SIGKILL once its session is down and it goes on. It
    /// may then measure `/tmp`, which is the computer's own, so how long that
    /// takes says nothing of a hop (tehas-app/tehas-industry#3176).
    async fn stop(mut self, p: &Programs) -> Result<(), String> {
        // Its session starts after it listens.
        self.until(p, "start", session_started).await?;
        let pid = self.child.id().ok_or("the workshop ended by itself")?;
        Command::new("sh")
            .args(["-c", "kill -TERM \"$0\"", &pid.to_string()])
            .status()
            .map_err(|e| format!("sh: {e}"))?;
        self.until(p, "end", session_is_down).await?;
        match tokio::time::timeout(ENDS_WITHIN, self.child.wait()).await {
            Ok(Ok(s)) if s.success() => Ok(()),
            Ok(Ok(s)) => Err(format!("the workshop of {} ended with {s}", p.name)),
            Ok(Err(e)) => Err(format!("the workshop of {}: {e}", p.name)),
            Err(_) => {
                println!(
                    "     the workshop of {} is killed: its session is down and it goes on",
                    p.name
                );
                let killed = self.child.kill().await;
                killed.map_err(|e| format!("the workshop of {}: {e}", p.name))
            }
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
    /// Whether it tells of acme-web: not so where a factory that is not there
    /// gets the same answer.
    tells: bool,
    cookies: BTreeSet<String>,
}

#[derive(Debug)]
struct Answer {
    shape: Shape,
    query: String,
    set: Vec<(String, String)>,
    /// Every header, by name.
    headers: Vec<(String, String)>,
    asks_first: bool,
    body: Bytes,
}

/// A person's browser, one window: its cookies, for every site of the host.
struct Browser {
    port: u16,
    jar: BTreeMap<String, String>,
    /// Whether an answer to somebody who is not signed in is a fault when it
    /// has a word of [`SAID_SIGNED_IN`]: so of this tree, and not asked of 2.1.
    keeps_what_was_said: bool,
}

impl Browser {
    fn new(port: u16) -> Browser {
        Browser {
            port,
            jar: BTreeMap::new(),
            keeps_what_was_said: false,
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
            let headers = resp.headers().iter();
            let headers = headers
                .map(|(k, v)| {
                    let v = String::from_utf8_lossy(v.as_bytes());
                    (k.to_string(), v.into_owned())
                })
                .collect();
            let shape = Shape {
                status: resp.status().as_u16(),
                kind: kind.clone(),
                to: to.to_owned(),
                tells: true,
                cookies: set.iter().map(|(k, _)| k.clone()).collect(),
            };
            let asks_first = of(header::CACHE_CONTROL).contains("no-cache");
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
                headers,
                asks_first,
                body,
            })
        };
        let answer = tokio::time::timeout(WITHIN, asked)
            .await
            .unwrap_or_else(|_| Err("no answer in time".to_owned()))
            .map_err(said)?;
        if self.keeps_what_was_said
            && !signed
            && let Some((word, place)) = said_in(&answer)
        {
            return Err(format!(
                "{method} {host}{path} says {word:?} in {place} to somebody who is not signed in, which was \
                 said to a person who is"
            ));
        }
        Ok(answer)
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
                        e.insert(File {
                            status: file.shape.status,
                            asks_first: file.asks_first,
                            body: file.body,
                        });
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {}
                }
            }
        }
        Ok(files)
    }

    /// No address of the chat ([`CHATS`]) answers somebody who is not signed in:
    /// each refuses with 401, sends them to the sign-in, or draws a page that
    /// asks for it. Such a page must be the one a factory that is not there
    /// gets, so it tells nothing of this one.
    async fn the_chat_is_shut(&self) -> Result<(), String> {
        for (host, path) in CHATS {
            let out = self.get(host, path, false).await?;
            let none = path.replace(FACTORY, NONE);
            let none = self.get(host, &none, false).await?;
            if !is_shut(&out, &none) {
                return Err(format!(
                    "the chat answers somebody who is not signed in: {host}{path}: {:?}",
                    out.shape
                ));
            }
        }
        Ok(())
    }

    /// Every answer of a ticket's page and of what it is drawn from.
    async fn asked_of_ticket(&self, signed: bool) -> Result<Vec<(String, Answer)>, String> {
        let mut all = Vec::new();
        for (host, path) in TICKET_PAGES.iter().chain(&TICKET_READS) {
            all.push((format!("{host}{path}"), self.get(host, path, signed).await?));
        }
        Ok(all)
    }

    /// Somebody who is not signed in reads no word of the chat that 2.1 kept
    /// about a ticket: no page holds one ([`Browser::ask`] refuses it), and
    /// what a page is drawn from refuses with 401.
    async fn the_tickets_chat_is_kept_back(&self) -> Result<(), String> {
        for (n, (at, a)) in self.asked_of_ticket(false).await?.iter().enumerate() {
            if n >= TICKET_PAGES.len() && a.shape.status != 401 {
                return Err(format!(
                    "{at} answers somebody who is not signed in: {:?}",
                    a.shape
                ));
            }
        }
        Ok(())
    }

    /// Every answer to [`ASKED`], signed in and signed out.
    async fn answers(&self) -> Result<Vec<(String, Answer)>, String> {
        let mut all = Vec::new();
        for (host, path) in ASKED {
            for (signed, how) in [(true, "signed in"), (false, "signed out")] {
                let mut a = self.get(host, path, signed).await?;
                if path.contains(FACTORY) {
                    let none = self.get(host, &path.replace(FACTORY, NONE), signed).await?;
                    a.shape.tells = !tells_nothing(&a, &none);
                }
                all.push((format!("{host}{path} {how}"), a));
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

/// Whether `more` are [`NEW_LINES`], each of them once, in any order.
fn are_known(more: &[&str]) -> bool {
    let sorted = |lines: &[&str]| {
        let mut lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        lines.sort();
        lines
    };
    sorted(more) == sorted(&NEW_LINES)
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

/// Whether a word of [`TICKET_CHAT`] stands in `a`.
fn holds_the_chat(a: &Answer) -> bool {
    String::from_utf8_lossy(&a.body).contains(KEPT)
}

/// The first word of [`SAID_SIGNED_IN`] that stands in `a`, in its body or in
/// any header, and where.
fn said_in(a: &Answer) -> Option<(&'static str, String)> {
    let body = String::from_utf8_lossy(&a.body);
    let headers = a.headers.iter();
    let headers = headers.map(|(k, v)| (format!("the header {k}"), v.as_str()));
    [("the body".to_owned(), body.as_ref())]
        .into_iter()
        .chain(headers)
        .find_map(|(place, text)| {
            let texts = [text.to_owned(), decoded(text)];
            let has = |w: &&str| texts.iter().any(|t| t.contains(*w));
            SAID_SIGNED_IN.into_iter().find(has).map(|w| (w, place))
        })
}

/// `text` with every `%20`, `+`, `\u0020`, `&#32;` and `&#x20;` read as the
/// character it stands for, one of them inside another too.
fn decoded(text: &str) -> String {
    let mut text = text.to_owned();
    // Each pass takes one layer off.
    for _ in 0..4 {
        let next = one_layer(&text);
        if next == text {
            break;
        }
        text = next;
    }
    text.replace('+', " ")
}

/// [`decoded`], one layer of it.
fn one_layer(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((byte, after)) = numbered(rest, "%", 16, 2, 2) {
            // Bytes, since a character can be several of them.
            out.extend(u8::try_from(byte));
            rest = after;
            continue;
        }
        let one = numbered(rest, "\\u", 16, 4, 4)
            .or_else(|| numbered(rest, "&#x", 16, 1, 6))
            .or_else(|| numbered(rest, "&#X", 16, 1, 6))
            .or_else(|| numbered(rest, "&#", 10, 1, 7))
            .and_then(|(n, after)| Some((char::from_u32(n)?, after)));
        let (c, after) = match one {
            Some((c, after)) if rest.starts_with('&') => {
                (c, after.strip_prefix(';').unwrap_or(after))
            }
            Some(one) => one,
            None => (c, &rest[c.len_utf8()..]),
        };
        out.extend(c.encode_utf8(&mut [0; 4]).bytes());
        rest = after;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The number that `text` begins with after `mark`, of `least` to `most`
/// digits to the base `radix`, and what follows it.
fn numbered<'a>(
    text: &'a str,
    mark: &str,
    radix: u32,
    least: usize,
    most: usize,
) -> Option<(u32, &'a str)> {
    let rest = text.strip_prefix(mark)?;
    let digits = rest.chars().take(most).take_while(|c| c.is_digit(radix));
    let (digits, after) = rest.split_at(digits.count());
    if digits.len() < least {
        return None;
    }
    Some((u32::from_str_radix(digits, radix).ok()?, after))
}

/// Whether `out`, an answer for [`FACTORY`], is the one that [`NONE`] gets at
/// the same address: `none`.
fn tells_nothing(out: &Answer, none: &Answer) -> bool {
    let page = |a: &Answer, f: &str| String::from_utf8_lossy(&a.body).replace(f, "");
    out.shape.status == none.shape.status
        && out.shape.to == none.shape.to
        && page(out, FACTORY) == page(none, NONE)
}

/// Whether `out` keeps somebody who is not signed in out of the chat of
/// [`FACTORY`], where `none` is what [`NONE`] gets at the same address.
fn is_shut(out: &Answer, none: &Answer) -> bool {
    let to_sign_in = match out.shape.status {
        401 => true,
        // The chat's site asks the landing page's who signed in there.
        303 => ["/auth/signin", "/auth/pass"]
            .iter()
            .any(|way| out.shape.to.ends_with(way)),
        200 => String::from_utf8_lossy(&out.body).contains("/auth/signin"),
        _ => false,
    };
    to_sign_in && tells_nothing(out, none)
}

/// Whether a pi was started, by what the stand-in writes to `log`.
fn session_started(log: &Path) -> bool {
    log.join("starts").exists()
}

/// Whether the last pi that was started has ended in order, by what the
/// stand-in writes to `log`: the number of its starts, and `eof-<n>` once
/// the start `n` found its input closed. A pi that was killed never does.
fn session_is_down(log: &Path) -> bool {
    let starts = std::fs::read_to_string(log.join("starts")).unwrap_or_default();
    log.join(format!("eof-{}", starts.trim())).exists()
}

/// 2.1's answer as this tree gives it, which is the same but for the names of
/// the cookies ([`COOKIE_PREFIX`]).
fn renamed(of_2_1: &Shape) -> Shape {
    let mut shape = of_2_1.clone();
    shape.cookies = shape
        .cookies
        .iter()
        .map(|c| format!("{COOKIE_PREFIX}{c}"))
        .collect();
    shape
}

/// Each address whose answer is not the one that is known: 2.1's own, or for
/// one of `changed` what its row has. A change that is known and did not come
/// is named too.
fn differing(
    before: &[(String, Answer)],
    now: &[(String, Answer)],
    changed: &[Changed],
) -> Vec<String> {
    let known = |at: &str| changed.iter().find(|c| c.at == at);
    before
        .iter()
        .zip(now)
        .map(|((at, b), (_, n))| (at, &b.shape, &n.shape))
        .filter(|(at, b, n)| match known(at) {
            Some(c) => !c.on_2_1.is_of(b) || !c.now.is_of(n),
            None => **n != renamed(b),
        })
        .map(|(at, b, n)| format!("{at}: {n:?}, on 2.1 {b:?}"))
        .collect()
}

/// Each answer of `now` with status 200 that is not what stands at its
/// address: one that lacks a word of its row in [`HOLDS`], one of the factory
/// that tells nothing and does not ask for a sign-in, and one that says it is
/// JSON and does not read as such. Err names an answer that has no row: this
/// test asks for an address and does not say what has to be there.
fn lacking(now: &[(String, Answer)]) -> Result<Vec<String>, String> {
    let mut all = Vec::new();
    for (at, a) in now.iter().filter(|(_, a)| a.shape.status == 200) {
        let page = at
            .strip_suffix(" signed in")
            .or_else(|| at.strip_suffix(" signed out"));
        let row = HOLDS
            .iter()
            .find(|(p, _)| *p == at || Some(*p) == page)
            .map(|(_, words)| *words);
        let wanted = if a.shape.tells { row } else { Some(SIGN_IN) };
        let wanted = wanted.ok_or_else(|| {
            format!("the hop itself is at fault: HOLDS has no row for {at}, which answers 200")
        })?;
        if a.shape.kind == "application/json"
            && let Err(e) = serde_json::from_slice::<Value>(&a.body)
        {
            all.push(format!("{at}: it does not read as JSON: {e}"));
        }
        let body = String::from_utf8_lossy(&a.body);
        for word in wanted.iter().filter(|w| !body.contains(**w)) {
            all.push(format!("{at}: it does not hold {word:?}"));
        }
    }
    Ok(all)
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

    fn answer(status: u16, to: &str, body: &str) -> Answer {
        Answer {
            shape: Shape {
                status,
                kind: "text/html".into(),
                to: to.into(),
                tells: true,
                cookies: BTreeSet::new(),
            },
            query: String::new(),
            set: Vec::new(),
            headers: Vec::new(),
            asks_first: false,
            body: Bytes::from(body.to_owned()),
        }
    }

    /// The chat is shut by a refusal, by the way to the sign-in or by a page
    /// that asks for it and tells nothing of the factory, and by no other
    /// answer.
    #[test]
    fn a_chat_that_answers_or_tells_of_its_factory_is_not_shut() {
        let signin = r#"acme-web <a href="/auth/signin">"#;
        let other = r#"acme-none <a href="/auth/signin">"#;
        assert!(is_shut(&answer(401, "", "{}"), &answer(401, "", "{}")));
        assert!(is_shut(
            &answer(303, "/auth/signin", ""),
            &answer(303, "/auth/signin", "")
        ));
        assert!(is_shut(&answer(200, "", signin), &answer(200, "", other)));
        // Open, also with a way to sign in beside it.
        assert!(!is_shut(&answer(200, "", "[]"), &answer(200, "", "[]")));
        assert!(!is_shut(
            &answer(200, "", &format!("{signin} hello")),
            &answer(200, "", other)
        ));
        assert!(!is_shut(&answer(200, "", signin), &answer(401, "", other)));
        assert!(!is_shut(&answer(303, "/f", ""), &answer(303, "/f", "")));
        // A fault of the server shuts nothing.
        assert!(!is_shut(&answer(500, "", ""), &answer(500, "", "")));
    }

    /// A session is down when its last pi ended in order: not before one was
    /// started, and not by the end of an earlier one.
    #[test]
    fn a_session_is_down_when_its_last_pi_ended_in_order() {
        let d = testing::TestDir::new("hop-session");
        assert!(!session_is_down(d.path()) && !session_started(d.path()));
        std::fs::write(d.path().join("starts"), "1\n").unwrap();
        assert!(session_started(d.path()));
        assert!(!session_is_down(d.path()));
        std::fs::write(d.path().join("eof-1"), "eof\n").unwrap();
        assert!(session_is_down(d.path()));
        std::fs::write(d.path().join("starts"), "2\n").unwrap();
        assert!(!session_is_down(d.path()));
    }

    /// An answer that changed is known only as its row has it, and a change
    /// that is known has to come.
    #[test]
    fn an_answer_that_changed_is_known_by_its_row_alone() {
        let at = |status| vec![("a/x signed out".to_owned(), answer(status, "", ""))];
        let look = |status| Look {
            status,
            kind: "text/html",
            ..OPEN
        };
        let row = [Changed {
            at: "a/x signed out",
            on_2_1: look(401),
            now: look(200),
            rule: "",
        }];
        assert!(differing(&at(401), &at(200), &row).is_empty());
        assert!(differing(&at(401), &at(401), &[]).is_empty());
        assert_eq!(differing(&at(401), &at(200), &[]).len(), 1);
        assert_eq!(
            differing(&at(401), &at(401), &row).len(),
            1,
            "it did not come"
        );
        assert_eq!(differing(&at(401), &at(404), &row).len(), 1);
        // The same status, and it tells nothing now.
        let mut quiet = at(401);
        quiet[0].1.shape.tells = false;
        assert_eq!(differing(&at(401), &quiet, &[]).len(), 1);
        // In a row as outside one, each part of the shape is compared.
        let faults: [fn(&mut Shape); 4] = [
            |s| s.kind = "text/plain".to_owned(),
            |s| s.to = "/elsewhere".to_owned(),
            |s| s.tells = false,
            |s| s.cookies = BTreeSet::from(["stray".to_owned()]),
        ];
        for fault in faults {
            let mut now = at(200);
            fault(&mut now[0].1.shape);
            assert_eq!(differing(&at(401), &now, &row).len(), 1, "{now:?}");
            assert_eq!(differing(&at(200), &now, &[]).len(), 1, "{now:?}");
        }
        // A cookie has its new name, and no other.
        let with = |name: &str| {
            let mut a = at(303);
            a[0].1.shape.cookies.insert(name.to_owned());
            a
        };
        assert!(differing(&with("c"), &with("__Host-c"), &[]).is_empty());
        assert_eq!(differing(&with("c"), &with("c"), &[]).len(), 1);
    }

    /// A page is there when it holds what stands at its address, and a page
    /// that tells nothing when it asks for a sign-in: no empty one, and none
    /// that names an error.
    #[test]
    fn a_page_that_is_empty_or_names_an_error_is_not_there() {
        for (page, words) in HOLDS {
            let at = if page.contains(" signed ") {
                page.to_owned()
            } else {
                format!("{page} signed out")
            };
            let of = |body: &str| lacking(&[(at.clone(), answer(200, "", body))]).unwrap();
            assert!(of(&words.concat()).is_empty(), "{page}");
            assert_eq!(of("").len(), words.len(), "{page}");
            assert_eq!(of("something went wrong").len(), words.len(), "{page}");
        }
        let shut = |body: &str| {
            let mut a = answer(200, "", body);
            a.shape.tells = false;
            lacking(&[("a/x signed out".to_owned(), a)]).unwrap()
        };
        assert!(shut(r#"<a href="/auth/signin?back=%2F">"#).is_empty());
        assert_eq!(shut("something went wrong").len(), 1);
    }

    /// What says it is JSON has to read as such: a file cut in half does not.
    #[test]
    fn a_data_file_that_is_cut_is_not_there() {
        let of = |body: &str| {
            let mut a = answer(200, "", body);
            a.shape.kind = "application/json".to_owned();
            let at = "industry.example.org/usage.json signed in".to_owned();
            lacking(&[(at, a)]).unwrap()
        };
        assert!(of(r#"{"panel":"Token use"}"#).is_empty());
        assert_eq!(of(r#"{"panel":"Token use"#).len(), 1);
    }

    /// An address that is asked and has no row stops the hop, so that a new
    /// one is not left without what it has to hold.
    #[test]
    fn an_address_without_a_row_is_a_fault_of_the_hop() {
        for at in ["a/x signed in", "a/x signed out"] {
            let of = |status| lacking(&[(at.to_owned(), answer(status, "", "a page"))]);
            let why = of(200).unwrap_err();
            assert!(why.contains("no row") && why.contains(at), "{why}");
            // Any other answer is compared with 2.1's, and holds no page.
            assert_eq!(of(404), Ok(Vec::new()));
        }
    }

    /// Every word said to a person signed in is found, in the body as in any
    /// header, and in each way an answer can write its characters.
    #[test]
    fn a_word_said_to_a_person_signed_in_is_found_in_every_part_of_an_answer() {
        let nothing = answer(200, "", "a page, 100% &#; \\u00 %zz &#x110000; + \u{e4}");
        assert_eq!(said_in(&nothing), None);
        assert!(REPLY.contains(SAID_SIGNED_IN[1]));
        for word in SAID_SIGNED_IN {
            let each = |f: fn(char) -> String| word.chars().map(f).collect::<String>();
            for written in [
                word.to_owned(),
                word.replace(' ', "%20"),
                word.replace(' ', "+"),
                each(|c| format!("%{:02x}", u32::from(c))),
                each(|c| format!("\\u{:04X}", u32::from(c))),
                each(|c| format!("&#{};", u32::from(c))),
                each(|c| format!("&#x{:x};", u32::from(c))),
                each(|c| format!("%26%23{}%3B", u32::from(c))),
            ] {
                assert_eq!(
                    said_in(&answer(200, "", &format!("<p>\u{e4}{written}"))),
                    Some((word, "the body".to_owned())),
                    "{written}"
                );
                let mut a = answer(200, "", "");
                a.headers.push(("x-any".to_owned(), written.clone()));
                assert_eq!(
                    said_in(&a),
                    Some((word, "the header x-any".to_owned())),
                    "{written}"
                );
            }
        }
    }

    /// The known lines are known once each: no fifth one, none missing, and
    /// none twice in the place of another.
    #[test]
    fn the_known_lines_are_known_once_each() {
        let mut lines = NEW_LINES;
        lines.reverse();
        assert!(are_known(&lines));
        assert!(!are_known(&lines[1..]));
        assert!(!are_known(&[&lines[..], &["another"]].concat()));
        assert!(!are_known(&[&lines[..], &lines[..1]].concat()));
        for n in 0..lines.len() {
            let mut twice = lines;
            twice[n] = lines[(n + 1) % lines.len()];
            assert!(!are_known(&twice), "without line {n}");
        }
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
