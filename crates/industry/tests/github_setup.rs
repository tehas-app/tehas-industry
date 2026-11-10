//! `industry github setup | check`: the manifest, the browser hand-off, the
//! conversion into the credstore, the wait for the installation, and the
//! reach of every repository the settings name.

mod common;

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::Script;
use industry::backend::Output;
use industry::create::Runner;
use industry::github_app::App;
use industry::host::answers::Answers;
use industry::host::github_setup::{
    self, Clock, Converted, Done, Options, PERMISSIONS, code_of, data_link, form_url, manifest,
};
use industry::host::layout::Layout;
use industry::host::prompt::Never;

/// A key made for these tests alone.
const KEY: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;
const SECRET: &str = "0123abcdsecretvalue4567";
const CLIENT: &str = "Iv23liClientId";

/// A command's line, what it got on stdin.
type Call = (String, String);
/// A status, stdout and stderr.
type Answer = (i32, String, String);

/// Answers a command by the first rule whose text is in its line; a rule
/// with several answers gives them in turn, the last for every call after.
#[derive(Default)]
struct Fake {
    rules: RefCell<Vec<(String, Vec<Answer>)>>,
    used: RefCell<Vec<usize>>,
    calls: RefCell<Vec<Call>>,
}

impl Fake {
    fn on(&self, text: &str, status: i32, stdout: &str, stderr: &str) -> &Fake {
        self.then(text, vec![(status, stdout, stderr)])
    }

    fn then(&self, text: &str, answers: Vec<(i32, &str, &str)>) -> &Fake {
        self.rules.borrow_mut().push((
            text.to_owned(),
            answers
                .into_iter()
                .map(|(s, o, e)| (s, o.to_owned(), e.to_owned()))
                .collect(),
        ));
        self
    }

    fn count(&self, text: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|(l, _)| l.contains(text))
            .count()
    }

    fn input_of(&self, text: &str) -> Option<String> {
        self.calls
            .borrow()
            .iter()
            .find(|(l, _)| l.contains(text))
            .map(|(_, i)| i.clone())
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.input(program, args, b"")
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.input(program, args, b"")
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        _env: &[(String, String)],
    ) -> io::Result<Output> {
        self.input(program, args, b"")
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        let full = format!("{line}\n{}", String::from_utf8_lossy(stdin));
        self.calls
            .borrow_mut()
            .push((line, String::from_utf8_lossy(stdin).into_owned()));
        let rules = self.rules.borrow();
        let mut used = self.used.borrow_mut();
        used.resize(rules.len(), 0);
        let (status, stdout, stderr) =
            match rules.iter().position(|(t, _)| full.contains(t.as_str())) {
                Some(i) => {
                    let answers = &rules[i].1;
                    let a = answers[used[i].min(answers.len() - 1)].clone();
                    used[i] += 1;
                    a
                }
                None => (0, String::new(), String::new()),
            };
        Ok(Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr,
        })
    }
}

/// A clock that moves only when it sleeps.
struct Ticks {
    now: u64,
    slept: Vec<Duration>,
}

impl Clock for Ticks {
    fn now(&mut self) -> u64 {
        self.now
    }

    fn sleep(&mut self, d: Duration) {
        self.now += d.as_secs();
        self.slept.push(d);
    }
}

fn ticks() -> Ticks {
    Ticks {
        now: NOW,
        slept: Vec::new(),
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// A host whose settings checkout is the example.
fn host() -> (PathBuf, Layout) {
    static N: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join(format!(
        "industry-github-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let l = Layout::under(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    (root, l)
}

fn without_github(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\n[github]\napp_id = 123456\n"));
    std::fs::write(&toml, text.replace("\n[github]\napp_id = 123456\n", "\n")).unwrap();
}

fn answers() -> Answers {
    Answers {
        settings_url: "git@github.com:example-org/settings.git".to_owned(),
        settings_dir: None,
        names: None,
    }
}

fn b64(s: &str) -> String {
    STANDARD.encode(s)
}

fn conversion() -> String {
    serde_json::json!({
        "id": 9,
        "slug": "example-org-industry",
        "owner": {"login": "example-org"},
        "pem": KEY,
        "client_id": CLIENT,
        "client_secret": SECRET,
        "webhook_secret": null,
    })
    .to_string()
}

#[test]
fn manifest_matches_tehas_permissions() {
    let m: serde_json::Value = serde_json::from_str(&manifest(
        "acme-industry",
        "acme",
        Some("https://chat.example.org/auth/callback"),
    ))
    .unwrap();
    assert_eq!(m["name"], "acme-industry");
    assert_eq!(m["url"], "https://github.com/acme");
    assert_eq!(m["redirect_url"], "https://github.com/acme");
    assert_eq!(m["hook_attributes"]["active"], false);
    assert_eq!(m["default_events"], serde_json::json!([]));
    assert_eq!(m["public"], false);
    assert_eq!(
        m["callback_urls"],
        serde_json::json!(["https://chat.example.org/auth/callback"])
    );
    let want: serde_json::Map<String, serde_json::Value> = [
        ("contents", "write"),
        ("issues", "write"),
        ("pull_requests", "write"),
        ("metadata", "read"),
        ("actions", "read"),
        ("checks", "read"),
        ("statuses", "read"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), serde_json::json!(v)))
    .collect();
    assert_eq!(m["default_permissions"], serde_json::Value::Object(want));
    assert_eq!(PERMISSIONS.len(), 7);
    assert!(m["default_permissions"].get("workflows").is_none());
    let none: serde_json::Value = serde_json::from_str(&manifest("a", "acme", None)).unwrap();
    assert_eq!(none["callback_urls"], serde_json::json!([]));
}

#[test]
fn org_and_user_form_urls() {
    assert_eq!(
        form_url("acme", true),
        "https://github.com/organizations/acme/settings/apps/new"
    );
    assert_eq!(
        form_url("acme", false),
        "https://github.com/settings/apps/new"
    );
}

#[test]
fn data_link_posts_on_load() {
    let json = manifest("acme-industry", "acme", None);
    let link = data_link(&json, "https://github.com/settings/apps/new", "st4te");
    let b = link.strip_prefix("data:text/html;base64,").unwrap();
    let html = String::from_utf8(STANDARD.decode(b).unwrap()).unwrap();
    assert!(html.contains("method=\"post\""), "{html}");
    assert!(
        html.contains("action=\"https://github.com/settings/apps/new?state=st4te\""),
        "{html}"
    );
    assert!(html.contains(".submit()"), "{html}");
    // The manifest field holds the JSON, escaped for the attribute.
    let at = html.find("name=\"manifest\" value=\"").unwrap() + 23;
    let end = at + html[at..].find('"').unwrap();
    let value = html[at..end]
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    assert_eq!(value, json);
}

#[test]
fn code_from_url_or_bare() {
    assert_eq!(
        code_of("https://github.com/acme?code=abc123&state=s").as_deref(),
        Some("abc123")
    );
    assert_eq!(code_of("  abc123\n").as_deref(), Some("abc123"));
    assert_eq!(code_of("https://x?state=s"), None);
    assert_eq!(code_of("a b"), None);
    assert_eq!(code_of(""), None);
}

#[test]
fn conversion_stores_three_secrets_never_prints_them() {
    let (root, l) = host();
    let r = Fake::default();
    r.on("app-manifests", 0, &conversion(), "");
    let c = github_setup::convert(&r, "abc123").unwrap();
    // The code goes to curl on its stdin, with no auth.
    let (line, stdin) = r.calls.borrow()[0].clone();
    assert!(!line.contains("abc123"), "{line}");
    assert!(
        stdin.contains("https://api.github.com/app-manifests/abc123/conversions"),
        "{stdin}"
    );
    assert!(!stdin.contains("Authorization"), "{stdin}");
    assert_eq!((c.id, c.slug.as_str()), (9, "example-org-industry"));
    let debug = format!("{c:?}");
    for bad in ["BEGIN", SECRET, &b64(KEY)] {
        assert!(!debug.contains(bad), "{debug}");
    }
    let mut said = Vec::new();
    github_setup::store(&r, &l, &c, &mut |m| said.push(m.to_owned())).unwrap();
    let written = r
        .input_of("systemd-creds encrypt --name=industry.env")
        .unwrap();
    let v = |n| settings::envfile::value_of(&written, n);
    assert_eq!(v("INDUSTRY_GITHUB_APP_KEY"), Some(b64(KEY)));
    assert_eq!(v("INDUSTRY_GITHUB_CLIENT_ID").as_deref(), Some(CLIENT));
    assert_eq!(v("INDUSTRY_GITHUB_CLIENT_SECRET").as_deref(), Some(SECRET));
    // The ID in the same write: until [github] is merged it stands in, so a
    // second run finds the app and makes no other.
    assert_eq!(v("INDUSTRY_GITHUB_APP_ID").as_deref(), Some("9"));
    assert_eq!(r.count("systemd-creds encrypt"), 1, "one write");
    for line in &said {
        for bad in ["BEGIN", SECRET, &b64(KEY)] {
            assert!(!line.contains(bad), "{line}");
        }
    }
    // No value on a command line.
    for (line, _) in r.calls.borrow().iter() {
        assert!(!line.contains(SECRET) && !line.contains("BEGIN"), "{line}");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn poll_finds_installation() {
    let r = Fake::default();
    r.then(
        "/app/installations",
        vec![
            (0, "[]", ""),
            (0, "[]", ""),
            (0, r#"[{"id":77,"account":{"login":"example-org"}}]"#, ""),
        ],
    );
    let app = App {
        id: 9,
        pem: KEY.to_owned(),
    };
    let mut clock = ticks();
    let found =
        github_setup::poll(&r, &app, "example-org-industry", &mut clock, &mut |_| {}).unwrap();
    assert_eq!(found, vec![(77, "example-org".to_owned())]);
    assert_eq!(r.count("/app/installations"), 3);
    assert_eq!(clock.slept, vec![Duration::from_secs(5); 2]);
    // The JSON Web Token rides on stdin under Bearer, never on the line.
    let (line, stdin) = r.calls.borrow()[0].clone();
    assert!(stdin.starts_with("Authorization: Bearer "), "{stdin}");
    assert!(line.contains("-H @-"), "{line}");
}

#[test]
fn poll_gives_up_after_ten_minutes() {
    let r = Fake::default();
    r.on("/app/installations", 0, "[]", "");
    let app = App {
        id: 9,
        pem: KEY.to_owned(),
    };
    let mut clock = ticks();
    let e = github_setup::poll(&r, &app, "acme-industry", &mut clock, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("https://github.com/apps/acme-industry/installations/new"),
        "{e}"
    );
    assert!(
        clock.now - NOW >= 600 && clock.now - NOW <= 610,
        "{}",
        clock.now
    );
}

#[test]
fn check_lists_missing_repos_with_link() {
    let (root, l) = host();
    let env = l.settings().join("factories/acme-web/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_IMPROVE_REPO=other-org/improve\n");
    std::fs::write(&env, text).unwrap();
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let r = Fake::default();
    r.on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{"contents":"write","issues":"write","pull_requests":"write","metadata":"read","actions":"read","checks":"read","statuses":"read"}}"#,
        "",
    )
    .on(
        "/repos/other-org/improve/installation",
        22,
        "",
        "curl: (22) The requested URL returned error: 404",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_secret_token","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let secrets = format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(KEY));
    let report = github_setup::check(
        &r,
        &s,
        &l.settings(),
        &answers().settings_url,
        &secrets,
        NOW,
    )
    .unwrap();
    let lines = report.lines.join("\n");
    assert!(lines.contains("example-org-industry[bot]"), "{lines}");
    assert!(lines.contains("example-org/acme-web: ok"), "{lines}");
    assert!(lines.contains("example-org/settings: ok"), "{lines}");
    assert!(lines.contains("tehas-app/tehas: ok"), "{lines}");
    assert!(lines.contains("tehas-app/tehas-industry: ok"), "{lines}");
    assert!(
        lines.contains(
            "other-org/improve: missing — install: https://github.com/apps/example-org-industry/installations/new"
        ),
        "{lines}"
    );
    assert!(!report.ok());
    assert!(!lines.contains("ghs_secret_token"), "never the token");
    assert_eq!(r.count("access_tokens"), 1, "one mint");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn rerun_on_configured_host_does_not_create() {
    let (root, l) = host();
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let r = Fake::default();
    r.on(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(KEY)),
        "",
    )
    .on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{}}"#,
        "",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_x","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let mut p = Script::default();
    let mut said = Vec::new();
    let done = github_setup::setup(
        &r,
        &l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Checked);
    assert!(
        p.asked.is_empty() && p.asked_hidden.is_empty(),
        "{:?}",
        p.asked
    );
    assert_eq!(r.count("app-manifests"), 0);
    assert_eq!(r.count("systemd-creds encrypt"), 0, "nothing written");
    assert!(!l.state("github").join("new-app.html").exists());
    assert!(r.count("/installation") >= 1, "reach was checked");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn setup_makes_a_new_app_end_to_end() {
    let (root, l) = host();
    without_github(&l);
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let r = Fake::default();
    r.on(
        "https://api.github.com/users/example-org",
        0,
        r#"{"type":"Organization"}"#,
        "",
    )
    .on("app-manifests", 0, &conversion(), "")
    .on(
        "/app/installations\n",
        0,
        r#"[{"id":77,"account":{"login":"example-org"}}]"#,
        "",
    )
    .on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{}}"#,
        "",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_x","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let mut p = Script::default();
    // new, the owner and the name by default, then the redirect URL.
    p.lines.extend(["new".into(), String::new(), String::new()]);
    let mut said = Vec::new();
    // The state is random: answer with the bare code.
    p.lines.push_back("abc123".into());
    let done = github_setup::setup(
        &r,
        &l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Made(9));
    let all = said.join("\n");
    assert!(all.contains("data:text/html;base64,"), "{all}");
    let link = all
        .lines()
        .find_map(|l| l.strip_prefix("data:text/html;base64,"))
        .unwrap();
    let html = String::from_utf8(STANDARD.decode(link).unwrap()).unwrap();
    assert!(
        html.contains("https://github.com/organizations/example-org/settings/apps/new?state="),
        "{html}"
    );
    let page = l.state("github").join("new-app.html");
    assert!(all.contains(&page.display().to_string()), "{all}");
    assert!(all.contains("on this host"), "{all}");
    assert!(!page.exists(), "the page is gone once the code is traded");
    let written = r
        .input_of("systemd-creds encrypt --name=industry.env")
        .unwrap();
    assert_eq!(
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_ID").as_deref(),
        Some("9")
    );
    assert!(
        all.contains("https://github.com/apps/example-org-industry/installations/new"),
        "{all}"
    );
    assert!(all.contains("[github]\napp_id = 9"), "{all}");
    for bad in ["BEGIN", SECRET, &b64(KEY)] {
        assert!(!all.contains(bad), "{all}");
    }
    assert!(
        p.asked.iter().any(|q| q.contains("example-org-industry"))
            || all.contains("example-org-industry")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_pasted_url_with_another_state_is_refused() {
    let (root, l) = host();
    without_github(&l);
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let r = Fake::default();
    r.on(
        "https://api.github.com/users/example-org",
        0,
        r#"{"type":"User"}"#,
        "",
    );
    let mut p = Script::default();
    p.lines.extend([
        "new".into(),
        String::new(),
        String::new(),
        "https://github.com/example-org?code=abc123&state=not-ours".into(),
    ]);
    let e = github_setup::setup(
        &r,
        &l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.to_string().contains("state"), "{e}");
    assert_eq!(r.count("app-manifests"), 0);
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(l.state("github").join("new-app.html"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let _ = std::fs::remove_dir_all(root);
}

/// The wizard's answers up to the paste, then `pasted`.
fn new_app_with(l: &Layout, r: &Fake, secrets: &str, pasted: &str) -> Result<Done, String> {
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    r.on("systemd-creds decrypt", 0, secrets, "");
    r.on(
        "https://api.github.com/users/example-org",
        0,
        r#"{"type":"User"}"#,
        "",
    );
    let mut p = Script::default();
    p.lines
        .extend(["new".into(), String::new(), String::new(), pasted.into()]);
    github_setup::setup(
        r,
        l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |_| {},
    )
    .map_err(|e| e.to_string())
}

#[test]
fn a_pasted_url_without_a_state_is_refused() {
    let (root, l) = host();
    without_github(&l);
    let r = Fake::default();
    let e = new_app_with(&l, &r, "", "https://github.com/example-org?code=abc123").unwrap_err();
    assert!(e.contains("state"), "{e}");
    assert_eq!(r.count("app-manifests"), 0);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_rerun_after_make_without_github_only_checks() {
    let (root, l) = host();
    without_github(&l);
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let r = Fake::default();
    r.on(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_GITHUB_APP_ID=9\nINDUSTRY_GITHUB_APP_KEY={}\n",
            b64(KEY)
        ),
        "",
    )
    .on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{}}"#,
        "",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_x","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let mut p = Script::default();
    p.lines.push_back("new".into());
    let mut said = Vec::new();
    let done = github_setup::setup(
        &r,
        &l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Checked);
    assert!(p.asked.is_empty(), "{:?}", p.asked);
    assert_eq!(r.count("app-manifests") + r.count("/users/"), 0);
    assert_eq!(r.count("systemd-creds encrypt"), 0);
    let all = said.join("\n");
    assert!(
        all.contains("[github]\napp_id = 9"),
        "the lines again: {all}"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_key_without_an_app_id_refuses_a_new_app() {
    let (root, l) = host();
    without_github(&l);
    let r = Fake::default();
    let e = new_app_with(
        &l,
        &r,
        &format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(KEY)),
        "abc123",
    )
    .unwrap_err();
    assert!(e.contains("--existing --app-id"), "{e}");
    assert_eq!(r.count("app-manifests") + r.count("/users/"), 0);
    assert!(!l.state("github").join("new-app.html").exists());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_planted_symlink_for_the_page_is_refused() {
    let (root, l) = host();
    without_github(&l);
    let target = root.join("elsewhere");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(l.state("x").parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, l.state("github")).unwrap();
    let r = Fake::default();
    let e = new_app_with(&l, &r, "", "abc123").unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert!(!target.join("new-app.html").exists());
    // A link where the page goes is refused too, its target left alone.
    std::fs::remove_file(l.state("github")).unwrap();
    std::fs::create_dir_all(l.state("github")).unwrap();
    let victim = root.join("victim");
    std::fs::write(&victim, "keep").unwrap();
    std::os::unix::fs::symlink(&victim, l.state("github").join("new-app.html")).unwrap();
    let _ = new_app_with(&l, &Fake::default(), "", "https://x?state=no&code=abc123");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn setup_takes_an_existing_app() {
    let (root, l) = host();
    without_github(&l);
    let s = industry::host::settings_phase::load(&l.settings()).unwrap();
    let key = root.join("key.pem");
    std::fs::write(&key, KEY).unwrap();
    let r = Fake::default();
    r.on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{}}"#,
        "",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_x","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let o = Options {
        existing: Some((5452597, key.clone())),
        ..Options::default()
    };
    let mut said = Vec::new();
    let done = github_setup::setup(
        &r,
        &l,
        &s,
        &l.settings(),
        &answers().settings_url,
        &o,
        &mut Never,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Taken(5452597));
    let written = r
        .input_of("systemd-creds encrypt --name=industry.env")
        .unwrap();
    assert_eq!(
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_KEY"),
        Some(b64(KEY))
    );
    assert_eq!(
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_ID").as_deref(),
        Some("5452597")
    );
    let all = said.join("\n");
    assert!(all.contains("[github]\napp_id = 5452597"), "{all}");
    assert!(!all.contains("BEGIN"), "{all}");
    assert_eq!(r.count("app-manifests"), 0);
    let _ = std::fs::remove_dir_all(root);
}

fn init_host() -> common::Host {
    let h = common::Host::default();
    h.answer("incus network show incusbr0", 1, "");
    h.answer("incus profile device get default eth0", 1, "");
    h
}

fn facts() -> industry::host::preflight::Facts {
    industry::host::preflight::Facts {
        kernel: (6, 18),
        systemd: 257,
        cgroup2: true,
        apt: true,
        lxd: false,
        incus: Some((7, 2)),
        docker: false,
        ufw: false,
        firewalld: false,
        nets: Vec::new(),
    }
}

#[test]
fn init_runs_the_wizard_when_github_is_absent() {
    let (root, l) = host();
    without_github(&l);
    let h = init_host();
    let mut p = Script::default();
    let mut said = Vec::new();
    let needs =
        industry::host::settings_phase::run(&h, &l, &answers(), &facts(), &mut p, &mut |m| {
            said.push(m.to_owned())
        })
        .unwrap();
    assert!(
        p.asked.iter().any(|q| q.contains("new GitHub App")),
        "the wizard asked: {:?}",
        p.asked
    );
    assert!(needs.github, "{needs:?}");
    assert!(!needs.nothing());
    for old in [
        "GH_TOKEN",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_MILLWRIGHT_TOKEN",
    ] {
        assert!(!p.asked_hidden.iter().any(|a| a == old), "{old} asked");
        assert!(!needs.secrets.iter().any(|a| a == old), "{old} needed");
    }
    // A preseeded run is told to run the wizard itself.
    let h = init_host();
    let needs =
        industry::host::settings_phase::run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap();
    assert!(needs.github, "{needs:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn init_with_github_asks_only_the_app_key() {
    let (root, l) = host();
    let h = init_host();
    let needs =
        industry::host::settings_phase::run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap();
    assert_eq!(needs.secrets, ["INDUSTRY_GITHUB_APP_KEY"]);
    assert!(!needs.github);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn init_says_obsolete_names_once_and_refuses_user_tokens() {
    let (root, l) = host();
    let h = init_host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_GITHUB_APP_KEY={}\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n",
            b64(KEY)
        ),
    );
    let mut said = Vec::new();
    industry::host::settings_phase::run(&h, &l, &answers(), &facts(), &mut Never, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    let line =
        "INDUSTRY_GITHUB_APP_INSTALLATION is no longer used: industry acts as the app in [github]";
    assert_eq!(said.iter().filter(|m| *m == line).count(), 1, "{said:?}");

    let h = init_host();
    h.answer(
        "systemd-creds decrypt",
        0,
        "GH_TOKEN=ghp_x\nINDUSTRY_MILLWRIGHT_TOKEN=ghp_y\n",
    );
    let e =
        industry::host::settings_phase::run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap_err();
    assert!(e.contains("GH_TOKEN is refused"), "{e}");
    assert!(e.contains("INDUSTRY_MILLWRIGHT_TOKEN is refused"), "{e}");
    assert!(!h.ran("systemd-creds encrypt"), "nothing is written");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn converted_debug_leaves_out_the_secrets() {
    let c = Converted {
        id: 1,
        slug: "a".into(),
        owner: "o".into(),
        pem: KEY.into(),
        client_id: CLIENT.into(),
        client_secret: SECRET.into(),
    };
    let d = format!("{c:?}");
    assert!(!d.contains("BEGIN") && !d.contains(SECRET), "{d}");
}
