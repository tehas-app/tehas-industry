//! `file-issue`: the cases `skills/millwright/scripts/test.sh` held, run
//! against the script (which loads the settings and hands over to the binary)
//! and against `industry-millwright file-issue` itself, with a fake GitHub
//! of the test's own that logs what it is asked.

use crate::github_reach;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use millwright::file_issue::{self, Settings, Verb};
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{Answer, Fake, Seen};

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/file-issue")
}

/// A fake GitHub that logs each request on a line of `gh.log` in `d`
/// (`METHOD path`, then the body of a write, or `search` and its query),
/// answers a search from `open`, keeps the body of a new issue in
/// `body.out`, answers `GET /repos/...` from `repo.json` and fails every
/// request while `fail` is there.
fn github(d: &Path, a: &Seen) -> Answer {
    let body: Value = serde_json::from_str(&a.body).unwrap_or_default();
    let line = match body["variables"]["q"].as_str() {
        Some(q) => format!("search {q}"),
        None if a.method == "GET" => a.line(),
        None => format!("{} {}", a.line(), a.body),
    };
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(d.join("gh.log"))
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
    if d.join("fail").exists() {
        return Answer::new(502, r#"{"message":"bad gateway"}"#);
    }
    if a.path == "/graphql" {
        let open: Value = std::fs::read_to_string(d.join("open"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| json!([]));
        return Answer::new(
            200,
            json!({"data": {"search": {"pageInfo": {"hasNextPage": false}, "nodes": open}}})
                .to_string(),
        );
    }
    match (a.method.as_str(), a.path.as_str()) {
        ("POST", p) if p.ends_with("/labels") => Answer::new(201, "{}"),
        ("POST", "/repos/o/backlog/issues") => {
            std::fs::write(
                d.join("body.out"),
                body["body"].as_str().unwrap_or_default(),
            )
            .unwrap();
            Answer::new(
                201,
                r#"{"html_url":"https://example.test/o/backlog/issues/1"}"#,
            )
        }
        ("POST", p) if p.ends_with("/comments") => {
            let n = p.split('/').nth(5).unwrap_or_default();
            Answer::new(
                201,
                json!({"html_url": format!("https://example.test/o/backlog/issues/{n}#issuecomment-1")})
                    .to_string(),
            )
        }
        ("GET", p) if p.starts_with("/repos/") => {
            match std::fs::read_to_string(d.join("repo.json")) {
                Ok(t) => Answer::new(200, t),
                Err(_) => Answer::new(404, r#"{"message":"Not Found"}"#),
            }
        }
        _ => Answer::new(404, r#"{"message":"Not Found"}"#),
    }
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
        let fake = testing::fake_http::start_with(move |a| github(&stub, a));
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

    fn clear_log(&self) {
        let _ = std::fs::remove_file(self.dir.join("stub/gh.log"));
    }

    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.dir.join("stub").join(name), text).unwrap();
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

#[test]
fn an_open_issue_with_the_same_title_exits_3() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        r.put(
            "open",
            r#"[{"number": 7, "title": "t"}, {"number": 8, "title": "t and more"}]"#,
        );
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &body]).0,
            3,
            "{way:?}"
        );
        assert!(
            r.log()
                .contains("search repo:o/backlog is:issue is:open t in:title"),
            "{}",
            r.log()
        );
        assert!(
            !r.log().contains("POST /repos/o/backlog/issues "),
            "{way:?}"
        );
        // Only the same title counts: a search hit on a longer one does not.
        r.put("open", r#"[{"number": 8, "title": "t and more"}]"#);
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t", &body]).0,
            0,
            "{way:?}"
        );
    }
}

#[test]
fn new_files_in_the_backlog_with_its_labels() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        let (code, out) = r.code(&["new", "comp-b", "critical", "t2", &body]);
        assert_eq!(code, 0, "{way:?}");
        assert_eq!(out, "https://example.test/o/backlog/issues/1\n", "{way:?}");
        let log = r.log();
        assert!(
            log.contains(
                r#"POST /repos/o/backlog/labels {"name":"component:comp-b","color":"1d76db"}"#
            ),
            "{log}"
        );
        let create: Vec<Value> = log
            .lines()
            .filter_map(|l| l.strip_prefix("POST /repos/o/backlog/issues "))
            .map(|b| serde_json::from_str(b).unwrap())
            .collect();
        assert_eq!(create.len(), 1, "{way:?}: {log}");
        assert_eq!(create[0]["title"], "t2");
        assert_eq!(
            create[0]["labels"],
            json!([
                "component:comp-b",
                "severity:critical",
                "from:millwright",
                "untriaged"
            ]),
            "{way:?}"
        );
        let filed = std::fs::read_to_string(r.dir.join("stub/body.out")).unwrap();
        assert_eq!(
            filed,
            "a finding\n\n\n---\nFiled by the millwright of f1 (i1). Component: comp-b. Untriaged.\n"
        );
        r.clear_log();
        assert_eq!(
            r.code(&["new", "comp-a", "high", "t3", &body, "security"])
                .0,
            0
        );
        assert!(
            r.log()
                .lines()
                .any(|l| l.starts_with("POST /repos/o/backlog/issues ")
                    && l.contains(r#""untriaged","security"]"#)),
            "{way:?}: {}",
            r.log()
        );
        // A cycle finding gets exactly industry's labels, and says who filed it.
        r.clear_log();
        assert_eq!(
            r.code(&["new", "comp-a", "low", "t4", &body, "improvement"])
                .0,
            0
        );
        let create: Vec<Value> = r
            .log()
            .lines()
            .filter_map(|l| l.strip_prefix("POST /repos/o/backlog/issues "))
            .map(|b| serde_json::from_str(b).unwrap())
            .collect();
        assert_eq!(
            create[0]["labels"],
            json!([
                "component:comp-a",
                "severity:low",
                "from:millwright",
                "untriaged",
                "tehas:improvement"
            ]),
            "{way:?}"
        );
        let filed = std::fs::read_to_string(r.dir.join("stub/body.out")).unwrap();
        assert!(
            filed.contains("Filed by the cycle findings of f1"),
            "{filed}"
        );
    }
}

#[test]
fn comment_posts_one_comment_to_the_backlog() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        let (code, out) = r.code(&["comment", "42", &body]);
        assert_eq!(code, 0, "{way:?}");
        assert_eq!(
            out,
            "https://example.test/o/backlog/issues/42#issuecomment-1\n"
        );
        assert_eq!(
            r.log(),
            "POST /repos/o/backlog/issues/42/comments {\"body\":\"a finding\\n\"}\n"
        );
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
fn search_reads_the_backlog_and_each_component_with_a_repository() {
    for way in WAYS {
        let r = Rig::new(way);
        r.put(
            "open",
            r#"[{"number": 5, "state": "CLOSED", "title": "an old one"}]"#,
        );
        let (code, out) = r.code(&["search", "some", "words"]);
        assert_eq!(code, 0, "{way:?}");
        assert_eq!(
            out,
            "o/backlog#5 CLOSED an old one\no/a#5 CLOSED an old one\n"
        );
        let log = r.log();
        let mut repos: Vec<&str> = log
            .lines()
            .map(|l| l.split_whitespace().nth(1).unwrap())
            .collect();
        repos.sort_unstable();
        assert_eq!(repos, ["repo:o/a", "repo:o/backlog"], "{way:?}");
        assert!(log.contains(" is:issue some words\n"), "{log}");
        assert_eq!(
            github_reach::queries(&r.fake)[0].0["first"],
            10,
            "the limit is 10"
        );
    }
}

#[test]
fn a_gh_that_fails_exits_1() {
    for way in WAYS {
        let r = Rig::new(way);
        let body = r.path("body.md");
        r.put("fail", "");
        for args in [
            vec!["search", "x"],
            vec!["new", "comp-a", "high", "t", body.as_str()],
            vec!["comment", "42", body.as_str()],
        ] {
            let out = r.run(&args);
            assert_eq!(out.status.code(), Some(1), "{way:?} {args:?}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("bad gateway"));
        }
    }
}

#[test]
fn only_a_plain_true_reads_private() {
    for way in WAYS {
        let r = Rig::new(way);
        r.put("repo.json", r#"{"private": true}"#);
        assert_eq!(r.code(&["visibility", "comp-a"]), (0, "private\n".into()));
        assert!(
            r.log().lines().any(|l| l == "GET /repos/o/a"),
            "{}",
            r.log()
        );
        r.put("repo.json", r#"{"private": false}"#);
        let out = r.run(&["visibility", "comp-a"]);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "public\n");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{way:?}");
        for answer in [r#"{"private": "true"}"#, r#"{"private": null}"#, "{}"] {
            r.put("repo.json", answer);
            assert_eq!(
                r.code(&["visibility", "comp-a"]),
                (0, "public\n".into()),
                "{answer}"
            );
        }
        for unread in [Some("not json"), None] {
            match unread {
                Some(a) => r.put("repo.json", a),
                None => std::fs::remove_file(r.dir.join("stub/repo.json")).unwrap(),
            }
            let out = r.run(&["visibility", "comp-a"]);
            assert_eq!(out.status.code(), Some(0));
            assert_eq!(String::from_utf8_lossy(&out.stdout), "public\n");
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains("cannot read the visibility of o/a; counting it as public"),
                "{way:?} {unread:?}"
            );
        }
        r.clear_log();
        assert_eq!(r.code(&["visibility", "comp-b"]), (0, "public\n".into()));
        assert_eq!(
            r.log(),
            "",
            "{way:?}: a component with no repository asked GitHub"
        );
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
