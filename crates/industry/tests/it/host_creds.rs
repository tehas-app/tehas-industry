//! `industry secrets`: a layer is decrypted, changed and encrypted again,
//! the value only ever on standard input.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use industry::host::creds::{
    DEPLOY_TOKEN, deploy_reader, deploy_token, layer, names, set, set_value, unset,
};
use provision::backend::Output;
use provision::create::Runner;
use provision::layout::Layout;

#[derive(Default)]
struct Fake {
    /// What `systemd-creds decrypt` prints.
    stored: RefCell<String>,
    argv: RefCell<Vec<String>>,
    stdin: RefCell<Vec<String>>,
    /// What each `systemctl try-restart` answers, in order, as an exit code
    /// and standard error; 0 once these run out.
    restarts: RefCell<std::collections::VecDeque<(i32, &'static str)>>,
    /// The exit code of `systemctl reset-failed`.
    reset_fails: bool,
    /// How `test -e` answers: None runs no probe at all (the runner fails),
    /// otherwise its exit code. 0 when not set.
    probe: Option<Option<i32>>,
    /// The exit code of `cp`.
    cp: i32,
    /// The exit code of `systemd-creds encrypt`.
    encrypt: i32,
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.argv
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let stdout = if args.first().map(String::as_str) == Some("decrypt") {
            self.stored.borrow().clone().into_bytes()
        } else {
            Vec::new()
        };
        let (status, stderr) = match (program, args.first().map(String::as_str)) {
            ("test", _) => match self.probe {
                Some(None) => return Err(io::Error::other("incus exec: timed out")),
                Some(Some(code)) => (code, ""),
                None => (0, ""),
            },
            ("cp", _) => (self.cp, if self.cp == 0 { "" } else { "No space left" }),
            ("systemd-creds", Some("encrypt")) if self.encrypt != 0 => (self.encrypt, "no TPM"),
            ("systemctl", Some("try-restart")) => {
                self.restarts.borrow_mut().pop_front().unwrap_or((0, ""))
            }
            ("systemctl", Some("reset-failed")) if self.reset_fails => (1, "no such unit"),
            _ => (0, ""),
        };
        Ok(Output {
            status: Some(status),
            stdout,
            stderr: stderr.to_owned(),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let text = String::from_utf8_lossy(stdin).into_owned();
        self.stdin.borrow_mut().push(text.clone());
        if args.first().map(String::as_str) == Some("encrypt") && self.encrypt == 0 {
            *self.stored.borrow_mut() = text;
        }
        self.ask(program, args)
    }
}

const SECRET: &str = "ghp_not_a_real_token_0123456789";

fn host() -> Layout {
    Layout::under(Path::new("/nonexistent-host"))
}

#[test]
fn set_value_appends_and_replaces() {
    let t = set_value("A=1\nB=2\n", "B", "3").unwrap();
    assert_eq!(t, "A=1\nB=3\n");
    let t = set_value("A=1\n", "C", "x").unwrap();
    assert_eq!(t, "A=1\nC=x\n");
    let t = set_value("", "C", "x").unwrap();
    assert_eq!(t, "C=x\n");
}

#[test]
fn set_value_keeps_value_verbatim() {
    for v in ["a=b c\"", "plain", "with space", "x$HOME", "back\\slash"] {
        let t = set_value("", "K", v).unwrap();
        assert_eq!(
            settings::envfile::value_of(&t, "K").as_deref(),
            Some(v),
            "{t}"
        );
    }
    assert_eq!(
        set_value("", "K", "with space").unwrap(),
        "K='with space'\n"
    );
}

#[test]
fn set_value_refuses_newline() {
    assert!(set_value("", "K", "a\nb").is_err());
    assert!(
        set_value("", "K", "it's").is_err(),
        "a single quote cannot be quoted for tehas's shell"
    );
    assert!(
        set_value("", "K", "").is_err(),
        "an empty value is not a secret"
    );
    assert!(set_value("", "not a name", "x").is_err());
}

#[test]
fn layers_are_named_as_the_code_reads_them() {
    assert_eq!(layer(None), "industry.env");
    assert_eq!(layer(Some("acme-web")), "acme-web.env");
    assert_eq!(layer(Some("millwright")), "millwright.env");
}

#[test]
fn secret_never_in_argv() {
    let r = Fake::default();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    assert!(
        r.argv.borrow().iter().all(|a| !a.contains(SECRET)),
        "{:?}",
        r.argv.borrow()
    );
    assert!(r.stdin.borrow().iter().any(|s| s.contains(SECRET)));
    assert!(r.stored.borrow().contains(&format!("GH_TOKEN={SECRET}")));
    let argv = r.argv.borrow().join("\n");
    assert!(
        argv.contains("systemd-creds encrypt --name=industry.env - /nonexistent-host/etc/credstore.encrypted/industry.env"),
        "{argv}"
    );
}

#[test]
fn set_keeps_the_other_names() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\n".to_owned();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    assert_eq!(
        names(&r.stored.borrow()),
        ["INDUSTRY_MODEL_TOKEN_MAIN", "GH_TOKEN"]
    );
}

#[test]
fn set_restarts_the_gateway_and_the_loop_for_the_shared_layer() {
    let r = Fake::default();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert!(
            r.argv
                .borrow()
                .iter()
                .any(|a| *a == format!("systemctl try-restart {unit}")),
            "{unit}: {:?}",
            r.argv.borrow()
        );
    }
    let r = Fake::default();
    set(
        &r,
        &host(),
        Some("acme-web"),
        "GH_TOKEN",
        SECRET,
        &mut |_| {},
    )
    .unwrap();
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("industry-gateway")),
        "a factory's own layer is read by create, not by a running unit"
    );
}

#[test]
fn unset_removes_one_name_and_keeps_the_others() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\nGH_CYCLE_TOKEN=old\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["GH_CYCLE_TOKEN"], &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), "INDUSTRY_MODEL_TOKEN_MAIN=m\nB=2\n");
    assert_eq!(
        said[0],
        "the previous industry.env is kept at \
         /nonexistent-host/etc/credstore.encrypted/industry.env.previous"
    );
    assert_eq!(said[2], "GH_CYCLE_TOKEN removed from industry.env");
    // The units that read the shared layer start again to see it, as for set.
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert!(
            r.argv
                .borrow()
                .iter()
                .any(|a| *a == format!("systemctl try-restart {unit}")),
            "{unit}: {:?}",
            r.argv.borrow()
        );
    }
}

/// The names industry no longer uses are what unset is mostly for: each of
/// them is a name it takes out.
#[test]
fn unset_takes_out_each_name_industry_no_longer_uses() {
    for name in [
        "GH_CYCLE_TOKEN",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_GITHUB_APP_ID",
        "INDUSTRY_GITHUB_APP_INSTALLATION",
    ] {
        let r = Fake::default();
        *r.stored.borrow_mut() = format!("INDUSTRY_GITHUB_APP_KEY=k\n{name}=old\n");
        unset(&r, &host(), None, &[name], &mut |_| {}).unwrap();
        assert_eq!(
            names(&r.stored.borrow()),
            ["INDUSTRY_GITHUB_APP_KEY"],
            "{name}"
        );
    }
}

#[test]
fn unset_of_a_name_that_is_not_there_is_an_error_and_writes_nothing() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = unset(&r, &host(), None, &["GH_CYCLE_TOKEN"], &mut |_| {}).unwrap_err();
    assert_eq!(e, "GH_CYCLE_TOKEN is not set in industry.env");
    let e = unset(&r, &host(), Some("acme-web"), &["B"], &mut |_| {}).unwrap_err();
    assert!(e.contains("acme-web.env"), "{e}");
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn unset_checks_the_name_and_the_layer_as_set_does() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = unset(&r, &host(), None, &["not a name"], &mut |_| {}).unwrap_err();
    assert!(e.contains("is not a variable name"), "{e}");
    let e = unset(&r, &host(), Some("../etc/x"), &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("not a project"), "{e}");
    assert_eq!(*r.stored.borrow(), "A=1\n", "nothing written");
}

/// A layer under a name no factory may take is never written: it would be
/// read by no factory, or hold another caller's key.
#[test]
fn a_layer_for_a_reserved_name_is_refused() {
    let r = Fake::default();
    for name in ["industry", "engineer", "gateway", "mcp-caller"] {
        let e = set(&r, &host(), Some(name), "A", "1", &mut |_| {}).unwrap_err();
        assert!(e.starts_with(&format!("{name}: ")), "{e}");
        let e = unset(&r, &host(), Some(name), &["A"], &mut |_| {}).unwrap_err();
        assert!(e.starts_with(&format!("{name}: ")), "{e}");
    }
    assert!(r.argv.borrow().is_empty(), "nothing ran");
}

/// Millwright's and the concierge's layers are read over the shared one, so
/// they can be written though no factory may take those names.
#[test]
fn millwrights_and_the_concierges_layers_can_be_set() {
    for name in ["millwright", "concierge"] {
        let r = Fake::default();
        set(&r, &host(), Some(name), "A", "1", &mut |_| {}).unwrap();
        assert!(
            r.argv
                .borrow()
                .iter()
                .any(|a| a.ends_with(&format!("{name}.env"))),
            "{:?}",
            r.argv.borrow()
        );
    }
}

/// What `secrets set` writes is always inside the secrets file's grammar,
/// so a layer it made is never refused by a reader.
#[test]
fn set_value_writes_only_lines_the_grammar_takes() {
    let mut text = String::new();
    for (i, v) in [
        "plain",
        "with space",
        "x$HOME",
        "back\\slash",
        "a=b c\"",
        "~home",
        "semi;colon",
        "app[bot]",
        "tab\tin",
    ]
    .iter()
    .enumerate()
    {
        text = set_value(&text, &format!("K{i}"), v).unwrap();
        assert_eq!(
            settings::envfile::value_of(&text, &format!("K{i}")).as_deref(),
            Some(*v)
        );
    }
    assert!(settings::envfile::problems(&text).is_empty(), "{text}");
}

/// What systemctl says when a unit started too often in a short time.
const START_LIMIT: &str = "Job for industry-gateway.service failed because start of the \
                           service was attempted too often.";

#[test]
fn unset_takes_several_names_writes_once_and_restarts_each_reader_once() {
    let r = Fake::default();
    *r.stored.borrow_mut() =
        "INDUSTRY_GITHUB_APP_KEY=k\nGH_CYCLE_TOKEN=a\nINDUSTRY_GITHUB_APP_ID=1\n\
         INDUSTRY_GITHUB_APP_INSTALLATION=2\nB=2\n"
            .to_owned();
    let mut said = Vec::new();
    unset(
        &r,
        &host(),
        None,
        &[
            "GH_CYCLE_TOKEN",
            "INDUSTRY_GITHUB_APP_ID",
            "INDUSTRY_GITHUB_APP_INSTALLATION",
        ],
        &mut |l| said.push(l.to_owned()),
    )
    .unwrap();
    assert_eq!(*r.stored.borrow(), "INDUSTRY_GITHUB_APP_KEY=k\nB=2\n");
    let argv = r.argv.borrow();
    let count = |what: &str| argv.iter().filter(|a| a.starts_with(what)).count();
    assert_eq!(count("systemd-creds encrypt"), 1, "{argv:?}");
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert_eq!(
            count(&format!("systemctl try-restart {unit}")),
            1,
            "{argv:?}"
        );
    }
    assert_eq!(
        said[2..5],
        [
            "GH_CYCLE_TOKEN removed from industry.env",
            "INDUSTRY_GITHUB_APP_ID removed from industry.env",
            "INDUSTRY_GITHUB_APP_INSTALLATION removed from industry.env",
        ]
    );
}

#[test]
fn unset_refuses_every_name_when_one_is_bad_and_writes_nothing() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = unset(
        &r,
        &host(),
        None,
        &["A", "C", "not a name", "B"],
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.contains("C is not set in industry.env"), "{e}");
    assert!(e.contains("is not a variable name"), "{e}");
    assert!(
        !e.contains("A is not set") && !e.contains("B is not set"),
        "{e}"
    );
    assert_eq!(*r.stored.borrow(), "A=1\nB=2\n", "nothing written");
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
    // No name at all is refused too.
    let e = unset(&r, &host(), None, &[], &mut |_| {}).unwrap_err();
    assert!(e.contains("no name"), "{e}");
}

#[test]
fn unset_takes_a_name_given_twice_once() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["A", "A"], &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), "B=2\n");
    assert_eq!(
        said.iter().filter(|l| l.contains("removed from")).count(),
        1,
        "{said:?}"
    );
}

#[test]
fn a_unit_at_its_start_limit_is_reset_and_tried_once_more() {
    let r = Fake::default();
    r.restarts.borrow_mut().push_back((1, START_LIMIT));
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_X", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    let argv = r.argv.borrow();
    let systemctl: Vec<&String> = argv.iter().filter(|a| a.starts_with("systemctl")).collect();
    assert_eq!(
        systemctl,
        [
            "systemctl try-restart industry-gateway.service",
            "systemctl reset-failed industry-gateway.service",
            "systemctl try-restart industry-gateway.service",
            "systemctl try-restart industry-loop.service",
        ],
        "{argv:?}"
    );
    assert!(said.iter().any(|l| l.contains("start limit")), "{said:?}");
    assert!(said.contains(&"industry-gateway.service restarted".to_owned()));
}

#[test]
fn a_unit_that_fails_again_after_the_reset_is_an_error() {
    let r = Fake::default();
    r.restarts
        .borrow_mut()
        .extend([(1, START_LIMIT), (1, START_LIMIT)]);
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("industry-gateway.service did not restart") && e.contains("too often"),
        "{e}"
    );
    // Once more and no more: no loop of resets.
    let resets = r
        .argv
        .borrow()
        .iter()
        .filter(|a| a.contains("reset-failed"))
        .count();
    assert_eq!(resets, 1);
}

#[test]
fn a_reset_that_fails_is_said_with_the_restart() {
    let r = Fake {
        reset_fails: true,
        ..Fake::default()
    };
    r.restarts.borrow_mut().push_back((1, START_LIMIT));
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("too often") && e.contains("reset-failed industry-gateway.service"),
        "{e}"
    );
}

#[test]
fn a_restart_that_fails_for_another_reason_is_not_retried() {
    let r = Fake::default();
    r.restarts
        .borrow_mut()
        .push_back((1, "Job for industry-gateway.service failed: exit-code"));
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("did not restart"), "{e}");
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("reset-failed")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn names_lists_names_only() {
    assert_eq!(names("A=secret\n# B=no\nexport C='x y'\n"), ["A", "C"]);
}

#[test]
fn a_factory_layer_must_be_a_project_name() {
    let r = Fake::default();
    let e = set(
        &r,
        &host(),
        Some("../etc/x"),
        "GH_TOKEN",
        SECRET,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.contains("not a project"), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing ran");
}

fn developers() -> std::collections::BTreeMap<String, settings::Developer> {
    std::collections::BTreeMap::from([(
        "alice".to_owned(),
        settings::Developer {
            name: "alice".to_owned(),
            project: "acme-web".to_owned(),
            pool: "main".to_owned(),
        },
    )])
}

#[test]
fn a_developer_key_is_made_stored_and_given_back_never_on_a_command_line() {
    let r = Fake::default();
    let key =
        industry::host::creds::developer_key(&r, &host(), &developers(), "alice", &mut |_| {})
            .unwrap();
    assert!(key.len() >= settings::GATEWAY_KEY_MIN, "{key}");
    assert_eq!(
        settings::envfile::value_of(&r.stored.borrow(), "INDUSTRY_GATEWAY_KEY_DEV_ALICE")
            .as_deref(),
        Some(key.as_str())
    );
    assert!(r.argv.borrow().iter().all(|a| !a.contains(&key)));
    assert!(
        r.argv
            .borrow()
            .iter()
            .any(|a| a == "systemctl try-restart industry-gateway.service"),
        "{:?}",
        r.argv.borrow()
    );
    let again =
        industry::host::creds::developer_key(&r, &host(), &developers(), "alice", &mut |_| {})
            .unwrap();
    assert_ne!(again, key, "a new key replaces the old one");
}

#[test]
fn a_key_for_someone_the_settings_do_not_name_is_not_made() {
    let r = Fake::default();
    let e = industry::host::creds::developer_key(&r, &host(), &developers(), "eve", &mut |_| {})
        .unwrap_err();
    assert!(e.contains("not a developer"), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing touched");
}

/// Layers by file name, each decrypted as it is stored, and every command
/// line asked.
#[derive(Default)]
struct Layers {
    stored: std::collections::BTreeMap<String, String>,
    argv: RefCell<Vec<String>>,
}

impl Layers {
    fn with(mut self, layer: &str, text: &str) -> Layers {
        self.stored.insert(layer.to_owned(), text.to_owned());
        self
    }

    fn of(&self, args: &[String], at: usize) -> Option<&String> {
        let file = Path::new(args.get(at)?).file_name()?.to_str()?;
        self.stored.get(file)
    }

    fn argv(&self) -> String {
        self.argv.borrow().join("\n")
    }
}

impl Runner for Layers {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.argv
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let (status, stdout) = match (program, args.first().map(String::as_str)) {
            ("test", _) => (i32::from(self.of(args, 1).is_none()), Vec::new()),
            ("systemd-creds", Some("decrypt")) => (
                0,
                self.of(args, 1).cloned().unwrap_or_default().into_bytes(),
            ),
            _ => (0, Vec::new()),
        };
        Ok(Output {
            status: Some(status),
            stdout,
            stderr: String::new(),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

/// Everything the shared layer could offer an app: a token, the GitHub
/// App's credentials, and a deploy token of its own.
const SHARED: &str = "GH_TOKEN=ghp_shared_not_real\n\
INDUSTRY_GITHUB_APP_ID=1\n\
INDUSTRY_GITHUB_APP_INSTALLATION=2\n\
INDUSTRY_GITHUB_APP_KEY=not-a-key\n\
INDUSTRY_DEPLOY_TOKEN=ghs_shared_not_real\n";

#[test]
fn the_deploy_token_is_read_from_the_apps_own_layer() {
    let r = Layers::default()
        .with("industry.env", SHARED)
        .with("acme-web.env", &format!("INDUSTRY_DEPLOY_TOKEN={SECRET}\n"));
    assert_eq!(deploy_token(&r, &host(), "acme-web").unwrap(), SECRET);
    assert_eq!(DEPLOY_TOKEN, "INDUSTRY_DEPLOY_TOKEN");
    let argv = r.argv();
    assert!(
        argv.contains(
            "systemd-creds decrypt /nonexistent-host/etc/credstore.encrypted/acme-web.env -"
        ),
        "{argv}"
    );
    assert!(!argv.contains("industry.env"), "{argv}");
}

#[test]
fn a_missing_deploy_token_stops_that_app_and_names_its_layer() {
    for r in [
        // No layer of its own at all.
        Layers::default().with("industry.env", SHARED),
        // A layer, without the token.
        Layers::default()
            .with("industry.env", SHARED)
            .with("acme-web.env", "GH_TOKEN=ghp_factory_not_real\n"),
        // A layer whose token is empty.
        Layers::default()
            .with("industry.env", SHARED)
            .with("acme-web.env", "INDUSTRY_DEPLOY_TOKEN=''\n"),
    ] {
        let e = deploy_token(&r, &host(), "acme-web").unwrap_err();
        assert!(e.starts_with("acme-web:"), "{e}");
        assert!(e.contains("acme-web.env"), "{e}");
        assert!(e.contains(DEPLOY_TOKEN), "{e}");
        assert!(deploy_reader(&r, &host(), "acme-web").is_err());
        let argv = r.argv();
        assert!(
            !argv.contains("industry.env"),
            "the shared layer is never read: {argv}"
        );
    }
}

#[test]
fn the_app_path_never_reads_the_github_app_or_the_shared_layer() {
    let r = Layers::default().with("industry.env", SHARED);
    let e = deploy_token(&r, &host(), "acme-web").unwrap_err();
    for leaked in ["ghp_shared_not_real", "ghs_shared_not_real", "not-a-key"] {
        assert!(!e.contains(leaked), "{e}");
    }
    let e = deploy_token(&r, &host(), "industry").unwrap_err();
    assert!(e.contains("not an app name"), "{e}");
    assert!(deploy_token(&r, &host(), "../industry").is_err());
    assert!(!r.argv().contains("industry.env"), "{}", r.argv());

    // The deploy path's source names neither the GitHub App's credentials nor
    // the ambient login.
    let src = include_str!("../../src/host/creds.rs");
    let deploy = &src[src.find("pub const DEPLOY_TOKEN").unwrap()..];
    for name in [
        "INDUSTRY_GITHUB_APP_ID",
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        github_client::app::KEY,
        "github_client::app",
        "app::",
        "ambient",
        "GH_TOKEN\"",
    ] {
        assert!(!deploy.contains(name), "the deploy path names {name}");
    }
}

#[test]
fn the_deploy_token_travels_only_in_a_sensitive_header() {
    let r = Layers::default()
        .with("industry.env", SHARED)
        .with("acme-web.env", &format!("INDUSTRY_DEPLOY_TOKEN={SECRET}\n"));
    let fake = testing::fake_http::start_with(|_| {
        testing::fake_http::Answer::new(200, r#"[{"name":"v1.0.0"}]"#)
    });
    let reader = deploy_reader(&r, &host(), "acme-web")
        .unwrap()
        .with_api(&fake.url);
    assert_eq!(reader.tags("acme/web").unwrap(), ["v1.0.0"]);
    let asked = &fake.seen()[0];
    assert!(!asked.path.contains(SECRET), "{}", asked.path);
    assert_eq!(
        asked.header("authorization"),
        Some(format!("Bearer {SECRET}").as_str())
    );
    assert!(
        r.argv.borrow().iter().all(|a| !a.contains(SECRET)),
        "{}",
        r.argv()
    );
}

const KEPT: &str = "/nonexistent-host/etc/credstore.encrypted/industry.env.previous";

/// Whether anything was written or restarted.
fn touched(r: &Fake) -> bool {
    r.argv
        .borrow()
        .iter()
        .any(|a| a.contains("encrypt ") || a.contains("try-restart") || a.starts_with("cp "))
}

/// A probe that cannot run, or `test` failing other than "absent", stops
/// the command: the layer is not rewritten from an empty base.
#[test]
fn a_probe_that_fails_stops_set_and_unset_before_anything_is_touched() {
    for probe in [None, Some(2), Some(127)] {
        let r = Fake {
            probe: Some(probe),
            ..Fake::default()
        };
        *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\nA=1\n".to_owned();
        let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
        assert!(
            e.contains("cannot read industry.env") && e.contains("cannot tell whether"),
            "{probe:?}: {e}"
        );
        let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
        assert!(e.contains("cannot read industry.env"), "{probe:?}: {e}");
        assert!(!touched(&r), "{probe:?}: {:?}", r.argv.borrow());
        assert_eq!(*r.stored.borrow(), "INDUSTRY_MODEL_TOKEN_MAIN=m\nA=1\n");
        let e = industry::host::creds::read(&r, &host(), "industry.env").unwrap_err();
        assert!(e.contains("industry.env"), "{e}");
    }
    let r = Fake {
        probe: Some(None),
        ..Fake::default()
    };
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("timed out"), "the cause is named: {e}");
    let r = Fake {
        probe: Some(Some(2)),
        ..Fake::default()
    };
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("exit 2"), "the cause is named: {e}");
}

/// `test` exiting 1 is a layer that is not there yet: it reads empty, and
/// set makes it, with nothing to keep.
#[test]
fn a_layer_that_is_not_there_reads_empty_and_set_makes_it() {
    let r = Fake {
        probe: Some(Some(1)),
        ..Fake::default()
    };
    assert_eq!(
        industry::host::creds::read(&r, &host(), "acme-web.env").unwrap(),
        ""
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("decrypt")),
        "{:?}",
        r.argv.borrow()
    );
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), format!("GH_TOKEN={SECRET}\n"));
    assert!(
        !r.argv.borrow().iter().any(|a| a.starts_with("cp ")),
        "{:?}",
        r.argv.borrow()
    );
    assert!(!said.iter().any(|l| l.contains("previous")), "{said:?}");
}

#[test]
fn an_existing_layer_is_kept_before_it_is_replaced() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    let argv = r.argv.borrow();
    let cp = argv
        .iter()
        .position(|a| {
            *a == format!("cp -p -- /nonexistent-host/etc/credstore.encrypted/industry.env {KEPT}")
        })
        .unwrap_or_else(|| panic!("{argv:?}"));
    let encrypt = argv
        .iter()
        .position(|a| a.starts_with("systemd-creds encrypt"))
        .unwrap();
    assert!(cp < encrypt, "{argv:?}");
    assert!(
        said.contains(&format!("the previous industry.env is kept at {KEPT}")),
        "{said:?}"
    );
}

#[test]
fn a_copy_that_fails_stops_before_the_write() {
    let r = Fake {
        cp: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("cannot keep the previous industry.env") && e.contains("No space left"),
        "{e}"
    );
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("cannot keep the previous"), "{e}");
    let argv = r.argv.borrow();
    assert!(
        !argv
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{argv:?}"
    );
    assert_eq!(*r.stored.borrow(), "A=1\nB=2\n");
}

#[test]
fn a_write_or_restart_that_fails_after_the_copy_names_it() {
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("cannot encrypt industry.env") && e.ends_with(KEPT),
        "{e}"
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );

    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    r.restarts
        .borrow_mut()
        .push_back((1, "Job for industry-gateway.service failed: exit-code"));
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("did not restart") && e.ends_with(KEPT), "{e}");
}

#[test]
fn an_unset_whose_write_fails_after_the_copy_names_it_and_restarts_nothing() {
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("cannot encrypt industry.env") && e.ends_with(KEPT),
        "{e}"
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn the_kept_copy_says_how_to_read_it_and_put_it_back() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert!(
        said.iter().any(|l| l.contains(&format!(
            "systemd-creds decrypt --name=industry.env {KEPT} -"
        )) && l.contains(&format!(
            "mv {KEPT} /nonexistent-host/etc/credstore.encrypted/industry.env"
        )) && l.contains("industry-gateway.service and industry-loop.service")),
        "{said:?}"
    );
}

#[test]
fn an_unset_says_the_kept_copy_still_holds_the_removed_names() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["A"], &mut |l| said.push(l.to_owned())).unwrap();
    assert_eq!(
        said.last().unwrap(),
        &format!(
            "{KEPT} still holds the removed names; delete it with rm {KEPT} once the units run"
        )
    );
}

#[test]
fn secrets_dir_prefers_flag_then_credentials() {
    let creds = |v: &str| (v == "CREDENTIALS_DIRECTORY").then(|| "/run/credentials/x".to_owned());
    assert_eq!(
        industry::secrets_dir(Some(std::path::PathBuf::from("/flag")), creds),
        Some(std::path::PathBuf::from("/flag"))
    );
    assert_eq!(
        industry::secrets_dir(None, creds),
        Some(std::path::PathBuf::from("/run/credentials/x"))
    );
    assert_eq!(industry::secrets_dir(None, |_| None), None);
}
