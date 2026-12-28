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
//!   its session's end; and one whose `xtask` was killed, where that
//!   is a release's, which runs on.
//! - That the workshop refuses to start where the program's user is its own: it is
//!   told another uid for itself ([`super::units`]).
//! - What Caddy sends to the annexes' port: that port is there, and nothing here
//!   asks it. The hop from 2.2 does, as a sender.
//! - The owner of the settings and the secrets is compared, but no run has seen
//!   another one, since only root can give a file away.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use mcp::FactoryTool;
use serde_json::{Value, json};
use testing::fake_mcp;

use super::browser::{
    Answer, Browser, CAN_START, CHAT, CHATS, Changed, Factories, Files, LANDING, Lines, Look, OPEN,
    Queue, SHUT, Shape, differing, file_fault, texts,
};
use super::host::{Host, Programs, Said, Tree, WITHIN, new_lines};
use super::{fake_adapter, fake_github as fake};

/// The settings of a host on 2.1.
const FIXTURE: &str = "crates/xtask/tests/fixtures/hop-from-2.1";

/// What is said to the session on 2.1, and the stand-in pi's reply.
const SAID: &str = "hello from 2.1";
const REPLY: &str = "It printed `hello-from-shell`.";

/// The factory whose chat and pages are asked for.
const FACTORY: &str = "acme-web";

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
/// each line whole: two keys that 2.3 left, two that 2.4 left, and the app's
/// table under its old name in the two files that hold it. No other line is known.
const NEW_LINES: [&str; 6] = [
    "industry: industry.toml: [fleet] is ignored, since 2.4 has no industry-fleet; take it out of \
     the settings repository once no host that shares it runs industry 2.3.x",
    "industry: industry.toml: [warehouse] is ignored, since 2.4 posts no analytics copy: the \
     copies stay in the archive, in analytics/copies, for the program that reads them there; take \
     it out of the settings repository once no host that shares it runs industry 2.3.x",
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
    /// Those of 2.1's answers that are not what they are once GitHub and the gate are
    /// read: signed in, each address is there but the one that is none, and one of
    /// [`Repository::changed`] is as its row has it.
    fn not_read(self, now: &[(String, Answer)]) -> Vec<String> {
        let read = |at: &str, a: &Answer| match self.changed().iter().find(|c| c.at == at) {
            Some(c) => c.before.is_of(&a.shape),
            None => {
                !at.ends_with(" signed in") || at.contains("/nonsense") || a.shape.status == 200
            }
        };
        now.iter()
            .filter(|(at, a)| !read(at, a))
            .map(|(at, a)| format!("{at}: {:?}", a.shape))
            .collect()
    }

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
                before: OPEN,
                now: SHUT,
                rule: FOLLOWS,
            }],
            Repository::Public => &[
                Changed {
                    at: "industry.example.org/factory/acme-web signed out",
                    before: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/factory/acme-web/milestones signed out",
                    before: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/f/acme-web/t/9 signed out",
                    before: SHUT,
                    now: OPEN,
                    rule: OPENS,
                },
                Changed {
                    at: "industry.example.org/factory/acme-web/usage.json signed out",
                    before: Look {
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
                    before: Look {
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

/// The hop, once with a private repository and once with a public one, one
/// line for each thing that held; Err names the first of each that did not,
/// since what comes after stands on it.
pub(super) fn run(
    root: &Path,
    tag: &str,
    tarball: &[u8],
    scratch: &Path,
    tree: &Tree,
    said: &Said,
) -> Result<(), String> {
    let old = Programs::unpacked(tag, tarball, &scratch.join("old"), false)?;
    let new = tree.programs(root)?;
    let mut wrong = Vec::new();
    for repository in [Repository::Private, Repository::Public] {
        let name = repository.name();
        said.line(&format!("     a factory with a {name} repository:"));
        if let Err(why) = hop(root, &old, &new, &scratch.join(name), repository, said) {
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
    said: &Said,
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
    let adapter = fake_adapter::start(&[fake_adapter::Repo {
        name: "acme/acme-web",
        private,
        issue: PINNED,
        title: TITLE,
    }]);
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
    let host = Host::new(root, dir, FIXTURE, &[FACTORY], &factory.url, said)?;
    // Where 2.1's workshop asks GitHub, and this tree's its adapter host.
    let to_github = ["--github-api", &github.url, "--github-web", &github.url].map(OsString::from);

    let given = host.given()?;
    host.settings_read(old, new)?;
    let looped = host.loop_wrote(old, FACTORY)?;
    let before = rt.block_on(host.workshop_wrote(old, &to_github, repository))?;
    host.loop_read(new, "2.1", &looped)?;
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
    said.ok(
        "no settings file and no secret was written, added or taken away, and each has the mode \
        and the owner it had, as their folders have",
    );
    Ok(())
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

impl Host {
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
        self.said.ok(&format!(
            "the settings of 2.1: settings check passes and says the {} new lines that are known",
            NEW_LINES.len()
        ));
        Ok(())
    }

    /// The 2.1 workshop writes its state: a person signs in, talks to the
    /// session and pins an issue. What it answered is kept.
    async fn workshop_wrote(
        &self,
        old: &Programs,
        forge: &[OsString],
        repository: Repository,
    ) -> Result<Before, String> {
        let served = self.serve(old, forge).await?;
        let mut b = self.browser(old);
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
        // What is kept is kept once it is what it is after the first read of GitHub
        // and the gate, and the pin is in the queue.
        let queue = b.until("the pin", "/api/acme-web/queue", |q: &Queue| {
            q.has(PINNED, CAN_START)
        });
        let queue = queue.await?;
        let end = Instant::now() + WITHIN;
        let answers = loop {
            let now = b.answers(FACTORY, &ASKED).await?;
            let early = repository.not_read(&now);
            if early.is_empty() {
                break now;
            }
            if Instant::now() > end {
                return Err(format!(
                    "an address of 2.1 answers otherwise than is known:\n{}",
                    early.join("\n")
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        };
        let mut before = Before {
            answers,
            cookies: b.jar.keys().cloned().collect(),
            factories: b.json("/api/factories").await?,
            lines: b.json("/api/acme-web/lines?after=0").await?,
            queue,
            files: b.page_files(FACTORY, &PAGES).await?,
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
        let mut b = self.browser(new);
        b.kept_back = &SAID_SIGNED_IN;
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
        self.said
            .ok("the workshop starts on 2.1's settings, secrets and state, and a person signs in");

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
        self.said
            .ok("the workshop's state of 2.1: the chat, the pin and the factories are there");

        // Some answers wait on a first read of GitHub or the gate.
        let end = Instant::now() + WITHIN;
        loop {
            // Asked at every pass, so from the first answers on.
            b.the_chat_is_shut(FACTORY).await?;
            b.the_tickets_chat_is_kept_back().await?;
            let now = b.answers(FACTORY, &ASKED).await?;
            let mut differ = differing(&before.answers, &now, repository.changed(), "2.1", renamed);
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
        self.said.ok(&format!(
            "{} addresses, signed in and signed out: {} answers changed as is known, the rest \
             are as on 2.1",
            ASKED.len(),
            repository.changed().len()
        ));
        for c in repository.changed() {
            self.said.line(&format!("     {}: {}", c.at, c.rule));
        }
        self.said
            .ok("nothing said to a person signed in is in an answer to somebody who is not");
        self.said.ok(&format!(
            "the chat: its {} addresses are for people who are signed in",
            CHATS.len()
        ));
        // Signed in, its press is there: the store's rows are read.
        let shown = b.asked_of_ticket(true).await?;
        if !shown.iter().any(|(_, a)| holds_the_chat(a)) {
            return Err("a press on a ticket that 2.1 kept is not on its page".to_owned());
        }
        self.said.ok(
            "the chat 2.1 kept about a ticket: its press is there for a person signed in, and \
             nothing of it signed out",
        );

        let files = b.page_files(FACTORY, &PAGES).await?;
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
        self.said.ok(&format!(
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
        self.said
            .ok("the workshop's store: the shifts and the ticket's history of 2.1 are there");
        Ok(())
    }
}

impl Browser {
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

/// Whether a word of [`TICKET_CHAT`] stands in `a`.
fn holds_the_chat(a: &Answer) -> bool {
    String::from_utf8_lossy(&a.body).contains(KEPT)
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

#[cfg(test)]
mod tests {
    use super::super::browser::{answer, said_in};
    use super::*;

    /// What the load of the hop's settings notes is known, `[warehouse]` among
    /// it, read here with no release and no network.
    #[test]
    fn the_notes_of_the_settings_are_known_lines() {
        let notes = settings::load(&xtask::root().join(FIXTURE)).unwrap().notes;
        let said: Vec<String> = notes.iter().map(|n| format!("industry: {n}")).collect();
        let of = |lines: &[&str]| lines.iter().any(|l| l.contains("[warehouse]"));
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        assert!(of(&said) && of(&NEW_LINES), "{said:#?}");
        assert!(said.iter().all(|l| NEW_LINES.contains(l)), "{said:#?}");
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

    fn differing(
        before: &[(String, Answer)],
        now: &[(String, Answer)],
        changed: &[Changed],
    ) -> Vec<String> {
        super::differing(before, now, changed, "2.1", renamed)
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
            before: look(401),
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

    fn said(a: &Answer) -> Option<(&'static str, String)> {
        said_in(a, &SAID_SIGNED_IN)
    }

    /// Every word said to a person signed in is found, in the body as in any
    /// header, and in each way an answer can write its characters.
    #[test]
    fn a_word_said_to_a_person_signed_in_is_found_in_every_part_of_an_answer() {
        let nothing = answer(200, "", "a page, 100% &#; \\u00 %zz &#x110000; + \u{e4}");
        assert_eq!(said(&nothing), None);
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
                    said(&answer(200, "", &format!("<p>\u{e4}{written}"))),
                    Some((word, "the body".to_owned())),
                    "{written}"
                );
                let mut a = answer(200, "", "");
                a.headers.push(("x-any".to_owned(), written.clone()));
                assert_eq!(
                    said(&a),
                    Some((word, "the header x-any".to_owned())),
                    "{written}"
                );
            }
        }
    }
}
