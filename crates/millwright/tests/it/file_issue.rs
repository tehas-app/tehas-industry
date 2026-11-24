//! `file-issue`: the cases `skills/millwright/scripts/test.sh` held. What
//! each verb reads and writes runs on tehas's fake site, one `World` per
//! repository, as the operator (I4 slice 12). The script (which loads the
//! settings and hands over to the binary) and `industry-millwright
//! file-issue` itself are run for what stops before GitHub, against a
//! server of the test's own that logs every request and fails it.

use crate::github_reach;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use millwright::file_issue::{self, Places, Settings, Verb};
use tehas_ports::fake::{CodeHostOp, Wrote};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{
    Actor, At, BlueprintWrites, Blueprints, Board, Body, Caller, CloseReason, CodeHost,
    CodeHostWrites, Colour, Got, Identity, Mark, MarkName, MarkSpec, MeterRow, Outcome, Passing,
    Realm, Scope, Sent, Site, State, TicketKey, TicketWrites, Tickets, Write,
};
use testing::TestDir;
use testing::fake_http::{Answer, Fake, Seen};

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/file-issue")
}

/// A server that logs each request on a line of `gh.log` in `d` (its
/// method and where it went) and fails every one, as a GitHub that is
/// down: what stops before GitHub leaves the log empty.
fn logged(d: &Path, a: &Seen) -> Answer {
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(d.join("gh.log"))
            .unwrap();
        writeln!(f, "{} {}", a.method, a.path).unwrap();
    }
    Answer::new(502, r#"{"message":"bad gateway"}"#)
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Script,
    Binary,
}

const WAYS: [Way; 2] = [Way::Script, Way::Binary];

struct Rig {
    dir: TestDir,
    fake: Fake,
    way: Way,
    settings: Vec<(&'static str, String)>,
}

impl Rig {
    fn new(way: Way) -> Rig {
        let dir = TestDir::new("millwright-file-issue");
        github_reach::gh_on_path(&dir.join("stub"));
        let stub = dir.join("stub");
        let fake = testing::fake_http::start_with(move |a| logged(&stub, a));
        std::fs::write(dir.join("body.md"), "a finding\n").unwrap();
        let settings = vec![
            ("MW_INDUSTRY", "i1".to_owned()),
            ("MW_FACTORY", "f1".to_owned()),
            ("MW_ADAPTER", "tehas".to_owned()),
            ("MW_REPO", "o/r".to_owned()),
            ("MW_COMPONENTS", "comp-a=o/a comp-b=-".to_owned()),
            ("MW_BACKLOG", "o/backlog".to_owned()),
        ];
        Rig {
            dir,
            fake,
            way,
            settings,
        }
    }

    fn set(&mut self, key: &'static str, value: &str) {
        self.settings.retain(|(k, _)| *k != key);
        self.settings.push((key, value.to_owned()));
    }

    fn unset(&mut self, key: &str) {
        self.settings.retain(|(k, _)| *k != key);
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).display().to_string()
    }

    fn run(&self, args: &[&str]) -> Output {
        let stub = self.dir.join("stub");
        let bin_dir = Path::new(BIN).parent().unwrap();
        let mut cmd = match self.way {
            Way::Script => {
                let conf = self.dir.join("home/.config/millwright");
                std::fs::create_dir_all(&conf).unwrap();
                let text: String = self
                    .settings
                    .iter()
                    .map(|(k, v)| format!("{k}=\"{v}\"\n"))
                    .collect();
                std::fs::write(conf.join("f1.env"), text).unwrap();
                let mut c = Command::new("bash");
                c.arg(script()).env("MW_FACTORY", "f1").env(
                    "PATH",
                    format!("{}:{}:/usr/bin:/bin", stub.display(), bin_dir.display()),
                );
                c
            }
            Way::Binary => {
                let mut c = Command::new(BIN);
                c.arg("file-issue")
                    .envs(self.settings.iter().map(|(k, v)| (k, v)))
                    .env("PATH", format!("{}:/usr/bin:/bin", stub.display()));
                c
            }
        };
        cmd.env("MW_GITHUB_API", &self.fake.url)
            .env_remove("MW_FACTORY_FILE")
            .env_remove("MW_CONFIG_DIR")
            .env_remove("MW_SETTINGS_DIR")
            .env("HOME", self.dir.join("home"))
            .args(args);
        cmd.output().unwrap()
    }

    /// The exit code, and what went to stdout.
    fn code(&self, args: &[&str]) -> (i32, String) {
        let out = self.run(args);
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("stub/gh.log")).unwrap_or_default()
    }

    /// A `gh` on the PATH whose `auth token` fails, as one logged out.
    fn gh_logged_out(&self) {
        testing::write_exe(
            &self.dir.join("stub/gh"),
            "#!/bin/sh\necho 'not logged in to any hosts' >&2\nexit 1\n",
        );
    }
}

#[test]
fn settings_missing_or_aimed_at_a_component_stop_before_gh() {
    for way in WAYS {
        let mut r = Rig::new(way);
        let body = r.path("body.md");
        r.unset("MW_BACKLOG");
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &body]).0,
            78,
            "{way:?}"
        );
        assert_eq!(r.code(&["comment", "42", &body]).0, 78, "{way:?}");
        // The settings come first, as the script had it.
        assert_eq!(r.code(&["nonsense"]).0, 78, "{way:?}");
        r.set("MW_BACKLOG", "o/r");
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &body]).0,
            78,
            "{way:?}"
        );
        r.set("MW_BACKLOG", "o/a");
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &body]).0,
            78,
            "{way:?}"
        );
        assert_eq!(r.code(&["comment", "42", &body]).0, 78, "{way:?}");
        r.set("MW_BACKLOG", "o/backlog");
        for bad in [
            "comp-a",
            "=o/a",
            "comp-a=",
            "comp-a=not a repo",
            "comp-a=o/a/b",
        ] {
            r.set("MW_COMPONENTS", bad);
            assert_eq!(
                r.code(&["search", "x"]).0,
                78,
                "{way:?} MW_COMPONENTS={bad}"
            );
        }
        r.set("MW_COMPONENTS", "comp-a=o/a");
        r.set("MW_BACKLOG", "backlog");
        assert_eq!(r.code(&["search", "x"]).0, 78, "{way:?}");
        assert_eq!(r.log(), "", "{way:?}: gh was called");
    }
}

#[test]
fn the_binary_alone_needs_the_settings_the_loader_sets() {
    for key in ["MW_REPO", "MW_FACTORY", "MW_INDUSTRY"] {
        let mut r = Rig::new(Way::Binary);
        r.unset(key);
        let out = r.run(&["search", "x"]);
        assert_eq!(out.status.code(), Some(78), "{key}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("MW_REPO, MW_FACTORY and MW_INDUSTRY"),
            "{key}"
        );
    }
}

#[test]
fn bad_calls_exit_64_and_file_nothing() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        let missing = r.path("no-such.md");
        for args in [
            vec!["new", "comp-x", "high", "t", body.as_str()],
            vec!["new", "comp-a", "urgent", "t", body.as_str()],
            vec!["new", "comp-a", "high", "", body.as_str()],
            vec!["new", "comp-a", "high", "t", missing.as_str()],
            vec!["new", "comp-a", "high", "t3", body.as_str(), "secret"],
            vec!["new", "comp-a", "high", "t"],
            vec!["comment", "42", missing.as_str()],
            vec!["comment", "x42", body.as_str()],
            vec!["comment", "042", body.as_str()],
            vec!["comment", "42"],
            vec!["search"],
            vec!["visibility", "comp-x"],
            vec!["visibility"],
            vec!["nonsense"],
            vec![],
        ] {
            assert_eq!(r.code(&args).0, 64, "{way:?} {args:?}");
        }
        assert_eq!(r.log(), "", "{way:?}: gh was called");
    }
}

#[test]
fn a_body_with_a_token_is_neither_filed_nor_posted() {
    for way in WAYS {
        let r = Rig::new(way);
        let secret = r.path("secret.md");
        std::fs::write(&secret, "token ghp_abcdefghijklmnopqrstuvwxyz\n").unwrap();
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &secret]).0,
            65,
            "{way:?}"
        );
        assert_eq!(r.code(&["comment", "42", &secret]).0, 65, "{way:?}");
        assert_eq!(r.log(), "", "{way:?}: gh was called");
    }
}

/// An audit's agent files nothing (#1159): `new` and `comment` refuse with
/// 77 and reach no GitHub, and the read verbs still answer.
#[test]
fn an_audit_s_agent_files_nothing() {
    for way in WAYS {
        let mut r = Rig::new(way);
        r.set("MW_AUDIT", "1");
        let body = r.path("body.md");
        for args in [
            vec!["new", "comp-a", "high", "A finding", body.as_str()],
            vec!["comment", "42", body.as_str()],
        ] {
            let out = r.run(&args);
            assert_eq!(out.status.code(), Some(77), "{way:?} {args:?}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("return the finding as text"),
                "{way:?}: {out:?}"
            );
        }
        assert_eq!(r.log(), "", "{way:?}: nothing reached GitHub");
        let (code, _) = r.code(&["visibility", "comp-a"]);
        assert_ne!(code, 77, "{way:?}: a read is not refused");
    }
}

#[test]
fn the_script_without_the_binary_on_path_exits_78() {
    let r = Rig::new(Way::Script);
    let conf = r.dir.join("home/.config/millwright");
    std::fs::create_dir_all(&conf).unwrap();
    let text: String = r
        .settings
        .iter()
        .map(|(k, v)| format!("{k}=\"{v}\"\n"))
        .collect();
    std::fs::write(conf.join("f1.env"), text).unwrap();
    let out = Command::new("bash")
        .arg(script())
        .args(["search", "x"])
        .env("MW_FACTORY", "f1")
        .env("HOME", r.dir.join("home"))
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs industry-millwright on PATH"));
}

#[test]
fn the_token_check_is_the_scripts() {
    let long = "abcdefghijklmnopqrst";
    for text in [
        format!("ghp_{long}"),
        format!("x gho_{long}u y"),
        format!("ghs_{long}"),
        format!("github_pat_{long}_x"),
        format!("sk-{long}"),
        format!("sk-ant-{long}"),
        "-----BEGIN RSA PRIVATE KEY-----".to_owned(),
        "-----BEGIN OPENSSH PRIVATE KEY-----".to_owned(),
        "-----BEGIN PRIVATE KEY-----".to_owned(),
    ] {
        assert!(file_issue::holds_token(&text), "{text}");
    }
    for text in [
        "ghp_short".to_owned(),
        format!("ghx_{long}"),
        format!("sk_{long}"),
        "-----BEGIN PUBLIC KEY-----".to_owned(),
        "-----BEGIN RSA\nPRIVATE KEY".to_owned(),
        "a finding about tokens".to_owned(),
    ] {
        assert!(!file_issue::holds_token(&text), "{text}");
    }
}

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    |k| {
        pairs
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| (*v).to_owned())
    }
}

#[test]
fn settings_read_each_component_and_keep_a_name_given_twice_once() {
    let s = Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", "o/backlog"),
        ("MW_COMPONENTS", " a=o/a  b=-\tc=o/c a=o/a2 "),
    ]))
    .unwrap();
    assert_eq!(
        s.components,
        [
            ("a".to_owned(), Some("o/a2".to_owned())),
            ("b".to_owned(), None),
            ("c".to_owned(), Some("o/c".to_owned())),
        ]
    );
    let blank = Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", "o/backlog"),
        ("MW_COMPONENTS", "   "),
    ]));
    assert!(blank.is_err(), "{blank:?}");
}

#[test]
fn parse_takes_the_scripts_shapes() {
    let a = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        file_issue::parse(&a(&["search", "two", "words"])),
        Some(Verb::Search("two words".into()))
    );
    assert_eq!(
        file_issue::parse(&a(&["comment", "12", "b.md"])),
        Some(Verb::Comment {
            issue: 12,
            body: "b.md".into()
        })
    );
    assert_eq!(
        file_issue::parse(&a(&["new", "c", "low", "t", "b.md", "security"])),
        Some(Verb::New {
            component: "c".into(),
            severity: "low".into(),
            title: "t".into(),
            body: "b.md".into(),
            security: true,
            marks: vec![],
        })
    );
    assert_eq!(
        file_issue::parse(&a(&[
            "new",
            "c",
            "low",
            "t",
            "b.md",
            "improvement",
            "cross-project"
        ])),
        Some(Verb::New {
            component: "c".into(),
            severity: "low".into(),
            title: "t".into(),
            body: "b.md".into(),
            security: false,
            marks: vec!["tehas:improvement", "cross-project"],
        })
    );
    for bad in [
        &["new", "c", "low", "t", "b.md", "improvement", "improvement"][..],
        &["new", "c", "low", "t", "b.md", "security", "security"],
        &["new", "c", "low", "t", "b.md", "ready"],
        &["new", "c", "low", "t", "b.md", "tehas:ready"],
    ] {
        assert_eq!(file_issue::parse(&a(bad)), None, "{bad:?}");
    }
    assert_eq!(file_issue::parse(&a(&["search", ""])), None);
    assert_eq!(file_issue::parse(&a(&["visibility", "a", "b"])), None);
}

#[test]
fn a_gh_that_is_logged_out_or_a_github_that_fails_exits_1() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        let verbs = [
            vec!["search", "x"],
            vec!["new", "comp-a", "high", "t", body.as_str()],
            vec!["comment", "42", body.as_str()],
        ];
        // GitHub fails each request: nothing is filed, and it says why.
        for args in &verbs {
            let out = r.run(args);
            assert_eq!(out.status.code(), Some(1), "{way:?} {args:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("the site failed"),
                "{way:?} {args:?}: {out:?}"
            );
        }
        assert!(!r.log().is_empty(), "{way:?}: GitHub was not asked");
        // No credential: nothing is asked of GitHub.
        let _ = std::fs::remove_file(r.dir.join("stub/gh.log"));
        r.gh_logged_out();
        for args in &verbs {
            let out = r.run(args);
            assert_eq!(out.status.code(), Some(1), "{way:?} {args:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("not logged in"),
                "{way:?} {args:?}: {out:?}"
            );
        }
        assert_eq!(r.log(), "", "{way:?}: GitHub was asked with no credential");
    }
}

#[test]
fn a_component_whose_label_is_too_long_is_left_out_and_said() {
    let long = "c".repeat(41);
    for way in WAYS {
        let mut r = Rig::new(way);
        r.set("MW_COMPONENTS", &format!("comp-a=o/a comp-b=- {long}=o/l"));
        let out = r.run(&["visibility", "comp-b"]);
        assert_eq!(out.status.code(), Some(0), "{way:?}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "public\n");
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains(&format!("MW_COMPONENTS leaves out {long}: ")),
            "{way:?}: {out:?}"
        );
        let body = r.path("body.md");
        assert_eq!(r.code(&["new", &long, "high", "t", &body]).0, 64, "{way:?}");
        assert_eq!(r.log(), "", "{way:?}: GitHub was asked");
    }
}

// --- the verbs on tehas's fake site ---

const BACKLOG: &str = "o/backlog";

/// The places of the tests: one site per repository, as the operator
/// (or as the App, `by_app`), and every repository a verb asked for.
struct Sites {
    sites: HashMap<String, Arc<dyn Site>>,
    asked: Mutex<Vec<String>>,
    actor: Actor,
    now: At,
}

impl Sites {
    fn of(sites: Vec<(&str, Arc<dyn Site>)>) -> Sites {
        Sites {
            sites: sites.into_iter().map(|(r, s)| (r.to_owned(), s)).collect(),
            asked: Mutex::new(Vec::new()),
            actor: Actor::Operator,
            now: At::new(0),
        }
    }

    /// As the App's agent, as the engineer files, at `now`.
    fn by_app(mut self, now: At) -> Sites {
        self.actor = Actor::Ours(Scope::Agent);
        self.now = now;
        self
    }
}

impl Places for Sites {
    fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        self.asked.lock().unwrap().push(repo.to_owned());
        self.sites
            .get(repo)
            .cloned()
            .ok_or_else(|| format!("{repo}: no site"))
    }

    fn actor(&self) -> Actor {
        self.actor.clone()
    }

    fn caller(&self) -> Caller {
        Caller::new("test")
    }

    fn now(&self) -> At {
        self.now
    }
}

/// A site whose ticket writes handle is never made: the pass answers
/// `Unavailable{Timeout, sent: Maybe}` around the filing, as a pass the
/// runtime dropped. Every other port is the inner site's.
struct LostPass(FakeSite);

impl Site for LostPass {
    fn realms(&self) -> &[Realm] {
        self.0.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.0.tickets(by, caller)
    }
    fn ticket_writes(&self, _by: &Actor, _caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        })
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.0.blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.0.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.0.code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.0.code_host_writes(by, caller)
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.0.identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.0.board(by, caller)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.0.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.0.mark_name(mark)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        self.0.until(until)
    }
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn faulty(w: &World, op: Op, fault: Fault) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(op, fault))
}

fn settings() -> Settings {
    Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", BACKLOG),
        ("MW_COMPONENTS", "comp-a=o/a comp-b=-"),
    ]))
    .unwrap()
}

/// The backlog's world.
fn backlog() -> World {
    World::new().named(BACKLOG)
}

/// Runs `args` as the verb on `at`: its exit code, what it printed and
/// what it said.
async fn run(at: &Sites, dir: &TestDir, args: &[&str]) -> (u8, String, String) {
    let body = dir.path().join("body.md");
    std::fs::write(&body, "a finding\n").unwrap();
    let args: Vec<String> = args
        .iter()
        .map(|a| match *a {
            "BODY" => body.display().to_string(),
            a => a.to_owned(),
        })
        .collect();
    let verb = file_issue::parse(&args).expect("a verb");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = file_issue::run(&verb, &settings(), at, &mut out, &mut err).await;
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn project(label: &str) -> Mark {
    Mark::Project(MarkName::new(label).unwrap())
}

/// The writes `w` holds, each as its port's own value.
fn writes(w: &World) -> Vec<Write> {
    w.wrote()
        .into_iter()
        .map(|Wrote { what, .. }| what)
        .collect()
}

fn filed(w: &World) -> Vec<tehas_ports::NewTicket> {
    writes(w)
        .into_iter()
        .filter_map(|x| match x {
            Write::FileTicket(new) => Some(new),
            _ => None,
        })
        .collect()
}

fn component_spec(name: &str) -> MarkSpec {
    MarkSpec {
        name: MarkName::new(format!("component:{name}")).unwrap(),
        colour: Some(Colour::new("1d76db").unwrap()),
        about: None,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn new_files_in_the_backlog_with_its_labels_after_its_component_s_colour() {
    let dir = TestDir::new("millwright-file-issue-new");
    let w = backlog();
    let at = Sites::of(vec![(BACKLOG, site(&w))]);
    let (code, out, err) = run(&at, &dir, &["new", "comp-b", "critical", "t2", "BODY"]).await;
    assert_eq!(code, 0, "{err}");
    let made = filed(&w);
    assert_eq!(made.len(), 1);
    assert_eq!(out, "https://fake.test/o/backlog/t/1\n", "{err}");
    // The component's label is made, or put back in its colour, first.
    assert_eq!(
        writes(&w)[0],
        Write::EnsureMark(component_spec("comp-b")),
        "{:?}",
        writes(&w)
    );
    assert_eq!(made[0].title, "t2");
    assert_eq!(
        made[0].text,
        Body::Text(
            "a finding\n\n\n---\nFiled by the millwright of f1 (i1). Component: comp-b. Untriaged.\n"
                .to_owned()
        )
    );
    assert_eq!(
        made[0].marks,
        vec![
            project("component:comp-b"),
            project("severity:critical"),
            project("from:millwright"),
            project("untriaged"),
        ]
    );
    assert!(made[0].markers.is_empty() && made[0].kind.is_none() && made[0].parent.is_none());

    // security after untriaged; a cycle finding with tehas's improvement
    // mark and industry's own, and says who filed it.
    let (code, _, err) = run(
        &at,
        &dir,
        &["new", "comp-a", "high", "t3", "BODY", "security"],
    )
    .await;
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run(
        &at,
        &dir,
        &[
            "new",
            "comp-a",
            "low",
            "t4",
            "BODY",
            "improvement",
            "cross-project",
        ],
    )
    .await;
    assert_eq!(code, 0, "{err}");
    let made = filed(&w);
    assert_eq!(
        made[1].marks[3..],
        [project("untriaged"), project("security")]
    );
    assert_eq!(
        made[2].marks[3..],
        [
            project("untriaged"),
            Mark::State(State::Proposal),
            project("cross-project"),
        ]
    );
    let Body::Text(text) = &made[2].text else {
        panic!("a summed text")
    };
    assert!(text.contains("Filed by the cycle findings of f1"), "{text}");
    // Each filing put its component's colour back before it filed: a
    // label recoloured on the site is recoloured again.
    let ensured: Vec<Write> = writes(&w)
        .into_iter()
        .filter(|x| matches!(x, Write::EnsureMark(_)))
        .collect();
    assert_eq!(
        ensured,
        [
            Write::EnsureMark(component_spec("comp-b")),
            Write::EnsureMark(component_spec("comp-a")),
            Write::EnsureMark(component_spec("comp-a")),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_label_that_cannot_be_made_files_nothing() {
    let dir = TestDir::new("millwright-file-issue-label");
    let w = backlog();
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::EnsureMark), Fault::Forbidden),
    )]);
    let (code, out, err) = run(&at, &dir, &["new", "comp-a", "high", "t", "BODY"]).await;
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(
        err.contains("o/backlog: the label component:comp-a: "),
        "{err}"
    );
    assert!(filed(&w).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn an_open_issue_with_the_same_title_exits_3() {
    let dir = TestDir::new("millwright-file-issue-dedupe");
    let w = backlog()
        .ticket(7, |t| t.title("t"))
        .ticket(8, |t| t.title("t and more"))
        .ticket(9, |t| t.title("t").closed(CloseReason::Done));
    let at = Sites::of(vec![(BACKLOG, site(&w))]);
    let (code, out, err) = run(&at, &dir, &["new", "comp-a", "high", "t", "BODY"]).await;
    // Only the open one of the same title counts: not a longer title, not
    // a closed one.
    assert_eq!((code, out.as_str()), (3, ""));
    assert_eq!(err, "millwright: already open in o/backlog: #7\n");
    assert!(writes(&w).is_empty(), "{:?}", writes(&w));
    // A title found only in a text is no title.
    let w = backlog()
        .ticket(8, |t| t.title("t and more"))
        .ticket(9, |t| t.title("other").text("t"))
        .ticket(10, |t| t.title("t").closed(CloseReason::NotPlanned));
    let at = Sites::of(vec![(BACKLOG, site(&w))]);
    let (code, _, err) = run(&at, &dir, &["new", "comp-a", "high", "t", "BODY"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(filed(&w).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_search_that_fails_files_nothing() {
    let dir = TestDir::new("millwright-file-issue-search-fails");
    let w = backlog();
    let spent = Fault::Spent {
        pool: tehas_ports::Pool::Search,
        until: tehas_ports::At::new(2_000_000_000),
    };
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::Search), spent),
    )]);
    let (code, _, err) = run(&at, &dir, &["new", "comp-a", "high", "t", "BODY"]).await;
    assert_eq!(code, 1);
    assert!(err.contains("o/backlog: the search: "), "{err}");
    assert!(writes(&w).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_filing_whose_answer_was_lost_is_found_never_sent_again() {
    let dir = TestDir::new("millwright-file-issue-lost");
    let lost = |applied| Fault::TimeoutMaybe { applied };
    let new = ["new", "comp-a", "high", "t", "BODY"];
    // As the App, made before the time ran out: found among the newest,
    // ours and made since the attempt, and said.
    let w = backlog().ticket(3, |t| t.title("older"));
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), lost(true)),
    )])
    .by_app(w.now());
    let (code, out, err) = run(&at, &dir, &new).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "https://fake.test/o/backlog/t/4\n");
    assert!(err.contains("the issue was found filed"), "{err}");
    assert_eq!(filed(&w).len(), 1);
    // Not made: not found, and not sent again.
    let w = backlog();
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), lost(false)),
    )])
    .by_app(w.now());
    let (code, out, err) = run(&at, &dir, &new).await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(
        err.contains("it may have been filed")
            && err.contains("search the backlog before filing again"),
        "{err}"
    );
    assert!(filed(&w).is_empty());
    // An open issue of ours of the title as the adapter compares titles
    // (its space trimmed, so the exact same-title check before filing
    // passes it), made before the attempt, is not this filing.
    let w = backlog();
    w.set_now(At::new(1_000));
    let w = w.ticket(3, |t| t.title("u "));
    w.set_now(At::new(2_000));
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), lost(false)),
    )])
    .by_app(At::new(2_000));
    let (code, _, err) = run(&at, &dir, &["new", "comp-a", "high", "u", "BODY"]).await;
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("it may have been filed"), "{err}");
    // One made since the attempt by a person is no filing of ours either.
    let w = backlog().ticket(3, |t| t.title("v ").author("alice"));
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), lost(false)),
    )])
    .by_app(w.now());
    let (code, _, err) = run(&at, &dir, &["new", "comp-a", "high", "v", "BODY"]).await;
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("it may have been filed"), "{err}");
    // The same, by the App, is the filing.
    let w = backlog().ticket(3, |t| t.title("v "));
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), lost(false)),
    )])
    .by_app(w.now());
    let (code, out, err) = run(&at, &dir, &["new", "comp-a", "high", "v", "BODY"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "https://fake.test/o/backlog/t/3\n");
    // As the operator, who is never ours: made or not, it may have been,
    // and it is never sent again.
    for applied in [true, false] {
        let w = backlog();
        let at = Sites::of(vec![(
            BACKLOG,
            faulty(&w, Op::Tickets(TicketsOp::File), lost(applied)),
        )]);
        let (code, out, err) = run(&at, &dir, &new).await;
        assert_eq!((code, out.as_str()), (1, ""), "{applied}");
        assert!(
            err.contains("it may have been filed") && err.contains("is not ours"),
            "{applied}: {err}"
        );
        assert_eq!(filed(&w).len(), usize::from(applied));
    }
    // A filing the site refused is no lost answer: nothing is read.
    let w = backlog();
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::File), Fault::Forbidden),
    )]);
    let (code, _, err) = run(&at, &dir, &new).await;
    assert_eq!(code, 1);
    assert!(err.contains("o/backlog: the filing: "), "{err}");
    assert!(!err.contains("may have been"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_pass_lost_around_the_filing_is_settled_by_a_read() {
    let dir = TestDir::new("millwright-file-issue-lost-pass");
    // The pass answers `sent: Maybe`: settled as a lost answer, never a
    // plain failure. Nothing of ours of the title is there, so it may
    // have been filed.
    let w = backlog().ticket(3, |t| t.title("older"));
    let at = Sites::of(vec![(
        BACKLOG,
        Arc::new(LostPass(FakeSite::new(&w))) as Arc<dyn Site>,
    )])
    .by_app(w.now());
    let (code, out, err) = run(&at, &dir, &["new", "comp-a", "high", "t", "BODY"]).await;
    assert_eq!((code, out.as_str()), (1, ""), "{err}");
    assert!(
        err.contains("o/backlog: the filing: ") && err.contains("it may have been filed"),
        "{err}"
    );
    assert!(filed(&w).is_empty());
    // One of ours of the title, made since the attempt, is the filing.
    let w = backlog().ticket(3, |t| t.title("t2 "));
    let at = Sites::of(vec![(
        BACKLOG,
        Arc::new(LostPass(FakeSite::new(&w))) as Arc<dyn Site>,
    )])
    .by_app(w.now());
    let (code, out, err) = run(&at, &dir, &["new", "comp-a", "high", "t2", "BODY"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "https://fake.test/o/backlog/t/3\n");
    assert!(err.contains("the issue was found filed"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_body_or_title_with_a_marker_is_refused_before_any_request() {
    let dir = TestDir::new("millwright-file-issue-marker");
    let marker = "<!-- tehas:park reason=x -->";
    let w = backlog().ticket(42, |t| t.title("a finding"));
    let at = Sites::of(vec![(BACKLOG, site(&w))]);
    let body = dir.path().join("marked.md");
    std::fs::write(&body, format!("a finding\n{marker}\n")).unwrap();
    let body = body.display().to_string();
    for args in [
        vec!["new", "comp-a", "high", "t", body.as_str()],
        vec!["comment", "42", body.as_str()],
    ] {
        let verb =
            file_issue::parse(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = file_issue::run(&verb, &settings(), &at, &mut out, &mut err).await;
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, file_issue::MARKER, "{args:?}: {err}");
        assert!(err.contains("holds a marker"), "{err}");
    }
    // The library's own route, as the engineer files, refuses it too.
    let finding = file_issue::Finding {
        component: "comp-a".to_owned(),
        severity: "high".to_owned(),
        title: "t".to_owned(),
        text: format!("a finding\n{marker}"),
        security: false,
        marks: Vec::new(),
    };
    let stop = file_issue::file(&settings(), &at, &finding)
        .await
        .unwrap_err();
    assert_eq!(stop.code, file_issue::MARKER, "{stop:?}");
    assert!(stop.why.contains("holds a marker"), "{stop:?}");
    let stop = file_issue::comment(&settings(), &at, 42, marker)
        .await
        .unwrap_err();
    assert_eq!(stop.code, file_issue::MARKER, "{stop:?}");
    // Nothing was asked of any site: no search, no label, no write.
    assert!(at.asked.lock().unwrap().is_empty(), "{:?}", at.asked);
    assert!(writes(&w).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_left_out_component_s_repository_is_not_searched() {
    let dir = TestDir::new("millwright-file-issue-left-out");
    let long = "c".repeat(41);
    let s = Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", BACKLOG),
        ("MW_COMPONENTS", &format!("comp-a=o/a {long}=o/l")),
    ]))
    .unwrap();
    assert_eq!(s.searched(), [BACKLOG, "o/a"]);
    let l = World::new().named("o/l").ticket(1, |t| t.title("old one"));
    let at = Sites::of(vec![
        (BACKLOG, site(&backlog())),
        ("o/a", site(&World::new().named("o/a"))),
        ("o/l", site(&l)),
    ]);
    let (found, failed) = file_issue::search(&s, &at, "old one").await;
    assert!(failed.is_none() && found.is_empty(), "{found:?} {failed:?}");
    assert_eq!(*at.asked.lock().unwrap(), [BACKLOG, "o/a"]);
    drop(dir);
}

#[tokio::test(flavor = "current_thread")]
async fn comment_writes_one_note_on_the_backlog_issue() {
    let dir = TestDir::new("millwright-file-issue-comment");
    let w = backlog().ticket(42, |t| t.title("a finding"));
    let at = Sites::of(vec![(BACKLOG, site(&w))]);
    let (code, out, err) = run(&at, &dir, &["comment", "42", "BODY"]).await;
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("https://fake.test/"), "{out}");
    assert_eq!(
        writes(&w),
        [Write::TicketNote {
            ticket: TicketKey::Number(std::num::NonZeroU64::new(42).unwrap()),
            body: Body::Text("a finding\n".to_owned()),
            markers: Vec::new(),
        }]
    );
    assert_eq!(*at.asked.lock().unwrap(), [BACKLOG]);
    // A comment whose answer was lost is not posted again.
    let w = backlog().ticket(42, |t| t.title("a finding"));
    let lost = Fault::TimeoutMaybe { applied: true };
    let at = Sites::of(vec![(
        BACKLOG,
        faulty(&w, Op::Tickets(TicketsOp::Note), lost),
    )]);
    let (code, _, err) = run(&at, &dir, &["comment", "42", "BODY"]).await;
    assert_eq!(code, 1);
    assert!(err.contains("it may have been posted"), "{err}");
    assert_eq!(writes(&w).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn search_reads_the_backlog_and_each_component_with_a_repository() {
    let dir = TestDir::new("millwright-file-issue-search");
    let b = backlog()
        .ticket(5, |t| t.title("an old one").closed(CloseReason::Done))
        .ticket(6, |t| t.title("unrelated"));
    let a = World::new()
        .named("o/a")
        .ticket(2, |t| t.title("Docker").text("an old one, in the text"));
    let at = Sites::of(vec![(BACKLOG, site(&b)), ("o/a", site(&a))]);
    let (code, out, err) = run(&at, &dir, &["search", "old", "one"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "o/backlog#5 closed an old one\no/a#2 open Docker\n");
    assert_eq!(*at.asked.lock().unwrap(), [BACKLOG, "o/a"]);
    // A component's repository that fails stops the search there, after
    // what was found.
    let at = Sites::of(vec![
        (BACKLOG, site(&b)),
        (
            "o/a",
            faulty(&a, Op::Tickets(TicketsOp::Search), Fault::Timeout),
        ),
    ]);
    let (code, out, err) = run(&at, &dir, &["search", "old", "one"]).await;
    assert_eq!(code, 1);
    assert_eq!(out, "o/backlog#5 closed an old one\n");
    assert!(err.contains("o/a: the search: timed out"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn only_a_private_repository_reads_private() {
    let dir = TestDir::new("millwright-file-issue-visibility");
    let private = World::new().named("o/a").private();
    let at = Sites::of(vec![("o/a", site(&private))]);
    assert_eq!(
        run(&at, &dir, &["visibility", "comp-a"]).await,
        (0, "private\n".to_owned(), String::new())
    );
    let public = World::new().named("o/a");
    let at = Sites::of(vec![("o/a", site(&public))]);
    assert_eq!(
        run(&at, &dir, &["visibility", "comp-a"]).await,
        (0, "public\n".to_owned(), String::new())
    );
    // Facts that cannot be read count as public, and it says so.
    for fault in [Fault::Timeout, Fault::Malformed, Fault::Forbidden] {
        let at = Sites::of(vec![(
            "o/a",
            faulty(&private, Op::CodeHost(CodeHostOp::Facts), fault),
        )]);
        let (code, out, err) = run(&at, &dir, &["visibility", "comp-a"]).await;
        assert_eq!((code, out.as_str()), (0, "public\n"), "{fault:?}");
        assert!(
            err.contains("cannot read the visibility of o/a (")
                && err.contains("counting it as public"),
            "{fault:?}: {err}"
        );
    }
    // A component with no repository asks no site.
    let at = Sites::of(vec![]);
    assert_eq!(
        run(&at, &dir, &["visibility", "comp-b"]).await,
        (0, "public\n".to_owned(), String::new())
    );
    assert!(at.asked.lock().unwrap().is_empty());
}

#[test]
fn a_component_s_label_is_a_mark_s_name_or_left_out() {
    let forty = "c".repeat(40);
    let too_long = "c".repeat(41);
    let list = format!("a=o/a {forty}=o/f {too_long}=o/l b!=o/b {too_long}=-");
    let s = Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", BACKLOG),
        ("MW_COMPONENTS", &list),
    ]))
    .unwrap();
    assert_eq!(
        s.components,
        [
            ("a".to_owned(), Some("o/a".to_owned())),
            (forty.clone(), Some("o/f".to_owned())),
        ]
    );
    assert_eq!(s.left_out, [too_long.clone(), "b!".to_owned()]);
    assert!(
        s.left_out_notice()
            .unwrap()
            .starts_with(&format!("MW_COMPONENTS leaves out {too_long} b!: "))
    );
    assert_eq!(settings().left_out_notice(), None);
    // Every one left out is no component at all.
    let only = Settings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_FACTORY", "f1"),
        ("MW_INDUSTRY", "i1"),
        ("MW_BACKLOG", BACKLOG),
        ("MW_COMPONENTS", &format!("{too_long}=o/l")),
    ]));
    assert_eq!(only, Err("MW_COMPONENTS names no component".to_owned()));
}
