//! `industry github setup | check`: the manifest, the browser hand-off, the
//! conversion into the credstore, the wait for the installation, and the
//! reach of every repository the settings name.

use crate::common;

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::Script;
use industry_host::Never;
use industry_host::github_setup::{
    self, Clock, Converted, Done, Options, PERMISSIONS, code_of, data_link, form_url, manifest,
};
use provision::Output;
use provision::create::Runner;
use provision::github::App;
use provision::layout::Answers;
use provision::layout::Layout;
use testing::fake_http;

/// A key made for these tests alone.
const KEY: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;
const SECRET: &str = "0123abcdsecretvalue4567";
const CLIENT: &str = "Iv23liClientId";

/// A command's line, what it got on stdin.
type Call = (String, String);
/// A status, stdout and stderr.
type Answer = (i32, String, String);

type Rules = Vec<(String, Vec<Answer>)>;

/// Answers a command by the first rule whose text is in its line; a rule
/// with several answers gives them in turn, the last for every call after.
/// GitHub's API is a fake whose requests are answered by the same rules,
/// each seen as the line `GITHUB <METHOD> https://api.github.com<path>`
/// with its authorization header and its body as what it got: a status of 0 is a 200
/// (201 for a mint), any other the HTTP status its stderr names.
struct Fake {
    rules: Arc<Mutex<Rules>>,
    used: Arc<Mutex<Vec<usize>>>,
    calls: Arc<Mutex<Vec<Call>>>,
    github: fake_http::Fake,
}

impl Default for Fake {
    fn default() -> Fake {
        let rules: Arc<Mutex<Rules>> = Arc::default();
        let used: Arc<Mutex<Vec<usize>>> = Arc::default();
        let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
        let (r, u, c) = (rules.clone(), used.clone(), calls.clone());
        let github = fake_http::start_with(move |seen| {
            let line = format!("GITHUB {} https://api.github.com{}", seen.method, seen.path);
            let stdin = format!(
                "Authorization: {}\n{}",
                seen.header("authorization").unwrap_or_default(),
                seen.body
            );
            let (status, stdout, stderr) = answer(&r, &u, &c, line, stdin);
            let code = match status {
                0 if seen.method == "POST" => 201,
                0 => 200,
                _ => stderr
                    .rsplit("error: ")
                    .next()
                    .and_then(|n| n.trim().parse().ok())
                    .unwrap_or(500),
            };
            fake_http::Answer::new(code, stdout)
        });
        Fake {
            rules,
            used,
            calls,
            github,
        }
    }
}

/// The answer of the first rule `line` (with `stdin`) matches, recorded.
fn answer(
    rules: &Mutex<Rules>,
    used: &Mutex<Vec<usize>>,
    calls: &Mutex<Vec<Call>>,
    line: String,
    stdin: String,
) -> Answer {
    let full = format!("{line}\n{stdin}");
    calls.lock().unwrap().push((line, stdin));
    let rules = rules.lock().unwrap();
    let mut used = used.lock().unwrap();
    used.resize(rules.len(), 0);
    match rules.iter().position(|(t, _)| full.contains(t.as_str())) {
        Some(i) => {
            let answers = &rules[i].1;
            let a = answers[used[i].min(answers.len() - 1)].clone();
            used[i] += 1;
            a
        }
        None => (0, String::new(), String::new()),
    }
}

impl Fake {
    fn on(&self, text: &str, status: i32, stdout: &str, stderr: &str) -> &Fake {
        self.then(text, vec![(status, stdout, stderr)])
    }

    fn then(&self, text: &str, answers: Vec<(i32, &str, &str)>) -> &Fake {
        self.rules.lock().unwrap().push((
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
            .lock()
            .unwrap()
            .iter()
            .filter(|(l, _)| l.contains(text))
            .count()
    }

    fn input_of(&self, text: &str) -> Option<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .find(|(l, _)| l.contains(text))
            .map(|(_, i)| i.clone())
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl Runner for Fake {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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
        let stdin = String::from_utf8_lossy(stdin).into_owned();
        let (status, stdout, stderr) = answer(&self.rules, &self.used, &self.calls, line, stdin);
        Ok(Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr,
            stderr_bytes: 0,
        })
    }

    fn github_api(&self) -> String {
        self.github.url.clone()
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
fn host() -> (testing::TestDir, Layout) {
    let root = testing::TestDir::new("industry-github");
    let l = Layout::under(&root);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::give_example_listener_cert(&l.settings(), settings::adapter_cert_set);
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
fn page_escapes_every_field_as_the_site_does() {
    let odd = "a&b\"c'd<e>f";
    let html = github_setup::page(odd, odd, odd);
    let escaped = site::escape(odd);
    assert_eq!(escaped, "a&amp;b&quot;c&#39;d&lt;e&gt;f");
    assert_eq!(html.matches(escaped.as_str()).count(), 3, "{html}");
    assert!(!html.contains(odd), "{html}");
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
    let (_root, l) = host();
    let r = Fake::default();
    r.on("app-manifests", 0, &conversion(), "");
    let c = github_setup::convert(&r, "abc123").unwrap();
    // The code goes to GitHub in the request's path alone, with no auth.
    let (line, stdin) = r.calls()[0].clone();
    assert_eq!(
        line,
        "GITHUB POST https://api.github.com/app-manifests/abc123/conversions"
    );
    assert_eq!(stdin, "Authorization: \n");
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
    // The ID is no secret: it goes into [github] app_id by a pull request.
    assert_eq!(v("INDUSTRY_GITHUB_APP_ID"), None);
    assert_eq!(r.count("systemd-creds encrypt"), 1, "one write");
    for line in &said {
        for bad in ["BEGIN", SECRET, &b64(KEY)] {
            assert!(!line.contains(bad), "{line}");
        }
    }
    // No value on a command line.
    for (line, _) in r.calls().iter() {
        assert!(!line.contains(SECRET) && !line.contains("BEGIN"), "{line}");
    }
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
    // The JSON Web Token rides in the header under Bearer, never on a
    // command line.
    let (line, stdin) = r.calls()[0].clone();
    assert!(stdin.starts_with("Authorization: Bearer ey"), "{stdin}");
    assert!(line.starts_with("GITHUB GET "), "{line}");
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
    let (report, r) =
        check_with_installation(22, "", "curl: (22) The requested URL returned error: 404");
    let lines = report.lines.join("\n");
    assert!(lines.contains("example-org-industry[bot]"), "{lines}");
    assert!(lines.contains("example-org/acme-web: ok"), "{lines}");
    assert!(lines.contains("example-org/settings: ok"), "{lines}");
    assert!(lines.contains("tehas-app/tehas-factory: ok"), "{lines}");
    // Industry's releases need no credential (#1824): its repository is
    // never asked for.
    assert!(!lines.contains("tehas-app/tehas-industry"), "{lines}");
    assert!(
        lines.contains(
            "other-org/releases: missing — install: https://github.com/apps/example-org-industry/installations/new"
        ),
        "{lines}"
    );
    assert!(!report.ok());
    assert!(!lines.contains("ghs_secret_token"), "never the token");
    assert_eq!(r.count("access_tokens"), 1, "one mint");
    // The check's token reads code alone, over the one repository.
    let (_, mint) = r
        .calls()
        .into_iter()
        .find(|(_, body)| body.contains(r#""permissions""#))
        .expect("the mint");
    assert!(mint.contains(r#""contents":"read""#), "{mint}");
    assert!(!mint.contains("write"), "{mint}");
    assert!(mint.contains(r#""repositories":["acme-web"]"#), "{mint}");
}

#[test]
fn check_lists_a_public_release_repository_as_needing_no_installation() {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    r.on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{"contents":"write","issues":"write","pull_requests":"write","metadata":"read","actions":"read","checks":"read","statuses":"read"}}"#,
        "",
    )
    // A stranger sees tehas-app/tehas-factory, and the installation lookup there
    // would be a 404: it must not be asked.
    .on(
        "GET https://api.github.com/repos/tehas-app/tehas-factory\n",
        0,
        r#"{"full_name":"tehas-app/tehas-factory","private":false,"has_issues":true,"archived":false,"default_branch":"main"}"#,
        "",
    )
    .on(
        "/repos/tehas-app/tehas-factory/installation",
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
    let report =
        github_setup::check(&r, s, &l.settings(), &answers().settings_url, &secrets).unwrap();
    let lines = report.lines.join("\n");
    assert!(
        lines.contains("tehas-app/tehas-factory: ok (public, no installation needed)"),
        "{lines}"
    );
    // Industry's own repository is not asked for at all (#1824).
    assert!(!lines.contains("tehas-app/tehas-industry"), "{lines}");
    assert!(report.ok(), "{lines}");
}

#[test]
fn repos_takes_the_settings_repository_from_the_ssh_github_com_forms() {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    for url in [
        "ssh://git@ssh.github.com:443/example-org/settings.git",
        "ssh://git@ssh.github.com/example-org/settings.git",
    ] {
        let repos = github_setup::repos(s, &l.settings(), url);
        assert!(
            repos.contains(&"example-org/settings".to_owned()),
            "{url}: {repos:?}"
        );
    }
    for url in [
        "https://ssh.github.com.evil.example/example-org/settings.git",
        "ssh://git@ssh.github.com:22/example-org/settings.git",
        "ssh://git@ssh.github.com:4434/example-org/settings.git",
    ] {
        let repos = github_setup::repos(s, &l.settings(), url);
        assert!(
            !repos.contains(&"example-org/settings".to_owned()),
            "{url}: {repos:?}"
        );
    }
}

/// A factory's repositories are read from its instance.env as the shell
/// reads it: a line of a here document that looks like a `TEHAS_*_REPO`
/// adds no repository for the app to reach, and a line that sets two adds
/// both.
#[test]
fn factory_repos_reads_instance_env_as_the_shell_does() {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let (name, f) = s.factories.iter().next().unwrap();
    let env = l
        .settings()
        .join("factories")
        .join(name)
        .join("instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(
        &env,
        format!(
            "{text}TEHAS_REVIEW_REPO=acme/review TEHAS_RELEASE_REPO=acme/release\n\
             cat >/dev/null <<EOF\nTEHAS_BACKLOG_REPO=evil/backlog\nEOF\n"
        ),
    )
    .unwrap();
    let repos = github_setup::factory_repos(name, f, &l.settings());
    assert!(
        repos.contains(&"acme/review".to_owned()) && repos.contains(&"acme/release".to_owned()),
        "{repos:?}"
    );
    assert!(!repos.contains(&"evil/backlog".to_owned()), "{repos:?}");
}

/// The repositories `repos` adds for settings remote `url`, beyond the ones
/// it reaches with no settings remote at all.
fn settings_repos(url: &str) -> Vec<String> {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let without = github_setup::repos(s, &l.settings(), "");
    github_setup::repos(s, &l.settings(), url)
        .into_iter()
        .filter(|r| !without.contains(r))
        .collect()
}

#[test]
fn repos_takes_the_settings_repository_from_every_github_remote_form() {
    for url in [
        "https://github.com/example-org/settings",
        "https://github.com/example-org/settings.git",
        "https://github.com/example-org/settings/",
        "https://github.com/example-org/settings.git/",
        "https://github.com/example-org/settings//",
        "git@github.com:example-org/settings",
        "git@github.com:example-org/settings.git",
        "ssh://git@github.com/example-org/settings",
        "ssh://git@github.com/example-org/settings.git",
        "ssh://git@ssh.github.com:443/example-org/settings/",
    ] {
        assert_eq!(settings_repos(url), ["example-org/settings"], "{url}");
    }
    // The case is kept as written, and one `.git` is stripped, not two.
    assert_eq!(
        settings_repos("https://github.com/Example-Org/Settings"),
        ["Example-Org/Settings"]
    );
    assert_eq!(
        settings_repos("https://github.com/example-org/settings.git.git"),
        ["example-org/settings.git"]
    );
    for url in [
        "",
        "http://github.com/example-org/settings.git",
        "https://user:token@github.com/example-org/settings.git",
        "https://GitHub.com/example-org/settings.git",
        "https://github.com:443/example-org/settings.git",
        "ssh://git@github.com:22/example-org/settings.git",
        "ssh://github.com/example-org/settings.git",
        "git@ssh.github.com:example-org/settings.git",
        "https://gitlab.com/example-org/settings.git",
        "https://ghe.example.com/example-org/settings.git",
        "https://github.com.evil.example/example-org/settings.git",
        "https://github.com/example-org",
        "https://github.com/example-org/settings/tree/main",
        "https://github.com/../settings",
        "https://github.com//example-org/settings.git",
        "/srv/git/settings.git",
    ] {
        assert_eq!(settings_repos(url), Vec::<String>::new(), "{url}");
    }
}

/// The settings remote is read as it was given: a remote with whitespace
/// around it names no repository here, where the workshop's readers trim it.
#[test]
fn repos_takes_no_settings_repository_from_a_padded_remote_today() {
    for url in [
        " https://github.com/example-org/settings.git",
        "https://github.com/example-org/settings.git ",
        "https://github.com/example-org/settings.git\n",
        "git@github.com:example-org/settings.git\n",
    ] {
        assert_eq!(settings_repos(url), Vec::<String>::new(), "{url:?}");
    }
}

/// `industry github check` of the example, with other-org/releases added
/// (any TEHAS_*_REPO serves), when GitHub answers its installation look-up
/// with `status` (0 is a 200), `stdout` and `stderr`; every other
/// installation is there.
fn check_with_installation(
    status: i32,
    stdout: &str,
    stderr: &str,
) -> (github_setup::Report, Fake) {
    let (_root, l) = host();
    let env = l.settings().join("factories/acme-web/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_RELEASE_REPO=other-org/releases\n");
    std::fs::write(&env, text).unwrap();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    r.on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{"contents":"write","issues":"write","pull_requests":"write","metadata":"read","actions":"read","checks":"read","statuses":"read"}}"#,
        "",
    )
    .on(
        "/repos/other-org/releases/installation",
        status,
        stdout,
        stderr,
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_secret_token","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
    let secrets = format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(KEY));
    let report =
        github_setup::check(&r, s, &l.settings(), &answers().settings_url, &secrets).unwrap();
    (report, r)
}

/// The check's line for other-org/releases on that answer, and how many
/// problems the report counts.
fn check_line_for_installation(status: i32, stdout: &str, stderr: &str) -> (String, usize) {
    let (report, _) = check_with_installation(status, stdout, stderr);
    let mine: Vec<&String> = report
        .lines
        .iter()
        .filter(|l| l.starts_with("other-org/releases"))
        .collect();
    assert_eq!(mine.len(), 1, "{:?}", report.lines);
    (mine[0].clone(), report.problems)
}

#[test]
fn check_says_each_answer_on_an_installation_in_the_words_it_said() {
    let error = |n: u16| format!("curl: (22) The requested URL returned error: {n}");
    // Not installed: the link to install it, and nothing of GitHub's words.
    assert_eq!(
        check_line_for_installation(22, "", &error(404)),
        (
            "other-org/releases: missing — install: https://github.com/apps/example-org-industry/installations/new"
                .to_owned(),
            1
        )
    );
    // Any other refusal or failure: the reason, as it was.
    for n in [401, 403, 410, 500] {
        assert_eq!(
            check_line_for_installation(22, "", &error(n)),
            (
                format!(
                    "other-org/releases: the app's installation on other-org: GitHub did not \
                     give the App's installation on other-org ({n})"
                ),
                1
            ),
            "{n}"
        );
    }
    assert_eq!(
        check_line_for_installation(0, "{}", ""),
        (
            "other-org/releases: the app's installation on other-org: GitHub's answer has no \
             installation"
                .to_owned(),
            1
        )
    );
    assert_eq!(
        check_line_for_installation(0, r#"{"id":12}"#, ""),
        ("other-org/releases: ok".to_owned(), 0)
    );
}

#[test]
fn rerun_on_configured_host_does_not_create() {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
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
        s,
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
}

#[test]
fn setup_makes_a_new_app_end_to_end() {
    let (_root, l) = host();
    without_github(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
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
        s,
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
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_ID"),
        None
    );
    assert!(
        all.contains("https://github.com/apps/example-org-industry/installations/new"),
        "{all}"
    );
    assert!(
        all.contains("[github]\napp_id = 9\nthe app's ID is kept nowhere else"),
        "{all}"
    );
    for bad in ["BEGIN", SECRET, &b64(KEY)] {
        assert!(!all.contains(bad), "{all}");
    }
    assert!(
        p.asked.iter().any(|q| q.contains("example-org-industry"))
            || all.contains("example-org-industry")
    );
}

#[test]
fn a_pasted_url_with_another_state_is_refused() {
    let (_root, l) = host();
    without_github(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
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
        s,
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
}

/// The wizard's answers up to the paste, then `pasted`.
fn new_app_with(l: &Layout, r: &Fake, secrets: &str, pasted: &str) -> Result<Done, String> {
    let loaded = industry_host::load(l, &l.settings()).unwrap();
    let s = &loaded.settings;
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
        s,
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
    let (_root, l) = host();
    without_github(&l);
    let r = Fake::default();
    let e = new_app_with(&l, &r, "", "https://github.com/example-org?code=abc123").unwrap_err();
    assert!(e.contains("state"), "{e}");
    assert_eq!(r.count("app-manifests"), 0);
}

/// A second run before the `[github]` pull request is merged finds the key
/// the first run stored and makes no other app: it says what it waits for.
#[test]
fn a_rerun_after_make_without_github_waits_for_the_pull_request() {
    let (_root, l) = host();
    without_github(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    // The 1.0 secret beside the key is not read.
    r.on(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_GITHUB_APP_ID=9\nINDUSTRY_GITHUB_APP_KEY={}\n",
            b64(KEY)
        ),
        "",
    );
    let mut p = Script::default();
    p.lines.push_back("new".into());
    let e = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &Options::default(),
        &mut p,
        &mut ticks(),
        &mut |_| {},
    )
    .unwrap_err();
    let github_setup::Stop::Failed(e) = e else {
        panic!("{e:?}")
    };
    assert_eq!(e, github_setup::waiting_for_app_id());
    assert!(
        e.contains("[github] app_id") && e.contains("--existing --app-id"),
        "{e}"
    );
    assert!(p.asked.is_empty(), "{:?}", p.asked);
    assert_eq!(
        r.count("app-manifests") + r.count("/users/") + r.count("api.github.com"),
        0
    );
    assert_eq!(r.count("systemd-creds encrypt"), 0);
}

#[test]
fn a_key_without_an_app_id_refuses_a_new_app() {
    let (_root, l) = host();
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
}

#[test]
fn setup_takes_an_existing_app() {
    let (root, l) = host();
    without_github(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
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
        s,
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
        settings::envfile::value_of(&written, "INDUSTRY_GITHUB_APP_ID"),
        None
    );
    let all = said.join("\n");
    assert!(all.contains("[github]\napp_id = 5452597"), "{all}");
    assert!(!all.contains("BEGIN"), "{all}");
    assert_eq!(r.count("app-manifests"), 0);
}

/// A host with no bridge yet.
fn init_host() -> common::Host {
    let h = common::Host::default();
    h.port().with_bridge(None);
    h
}

fn facts() -> industry_host::preflight::Facts {
    industry_host::preflight::Facts {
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
        project: None,
    }
}

#[test]
fn init_runs_the_wizard_when_github_is_absent() {
    let (_root, l) = host();
    without_github(&l);
    let h = init_host();
    let mut p = Script::default();
    let mut said = Vec::new();
    let needs = industry_host::settings_phase_run(&h, &l, &answers(), &facts(), &mut p, &mut |m| {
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
        industry_host::settings_phase_run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap();
    assert!(needs.github, "{needs:?}");
    assert!(
        !needs.app_key,
        "no key, so setup is still to run: {needs:?}"
    );
}

/// The settings phase is a host's: the fake answers the machine port's
/// lines too.
impl industry_host::HostRunner for Fake {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        provision::over_runner(self)
    }
}

/// Answers the wizard as one who takes an existing app, and, when it is
/// first asked, writes a repository into the checkout's `instance.env`, as
/// the industry user may while root's command runs.
struct WritesTheCheckout {
    env: std::path::PathBuf,
    key: std::path::PathBuf,
    asked: usize,
}

impl industry_host::Prompt for WritesTheCheckout {
    fn line(&mut self, _: &str, _: Option<&str>) -> Result<String, String> {
        self.asked += 1;
        if self.asked == 1 {
            let mut text = std::fs::read_to_string(&self.env).unwrap();
            text.push_str("TEHAS_RELEASE_REPO=other-org/planted\n");
            std::fs::write(&self.env, text).unwrap();
        }
        Ok(match self.asked {
            1 => "existing".to_owned(),
            2 => "5452597".to_owned(),
            _ => self.key.display().to_string(),
        })
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        Err(format!("needs an answer: {question}"))
    }

    fn wait(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// The settings phase's wizard reads the repositories the app must reach
/// from root's copy of the settings, never from the checkout the industry
/// user can change while it runs (#2357).
#[test]
fn the_settings_phase_reads_the_secrets_wizards_repositories_from_roots_copy() {
    let (root, l) = host();
    without_github(&l);
    let key = root.join("key.pem");
    std::fs::write(&key, KEY).unwrap();
    let r = Fake::default();
    r.on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"example-org-industry","permissions":{}}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "")
    // No bridge yet: the phase makes it.
    .on("network show incusbr0", 1, "", "not found");
    let mut p = WritesTheCheckout {
        env: l.settings().join("factories/acme-web/instance.env"),
        key,
        asked: 0,
    };
    let mut said = Vec::new();
    industry_host::settings_phase_run(&r, &l, &answers(), &facts(), &mut p, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(p.asked >= 3, "the wizard took the app: {said:#?}");
    let all = said.join("\n");
    assert!(all.contains("took the app example-org-industry"), "{all}");
    assert!(
        !all.contains("other-org/planted"),
        "the checkout was read after the copy: {all}"
    );
}

/// Once the wizard has stored the app's key, init waits for the pull request
/// that adds `[github]`, whatever a 1.0 secret beside the key says: the ID is
/// kept nowhere else, so nothing acts as the app before it.
#[test]
fn init_with_the_key_and_without_github_waits_for_the_pull_request() {
    let (_root, l) = host();
    without_github(&l);
    let h = init_host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!(
            "INDUSTRY_GITHUB_APP_ID=9\nINDUSTRY_GITHUB_APP_KEY={}\n",
            b64(KEY)
        ),
    );
    let mut p = Script::default();
    let mut said = Vec::new();
    let needs = industry_host::settings_phase_run(&h, &l, &answers(), &facts(), &mut p, &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    assert!(needs.github, "{needs:?}");
    assert!(needs.app_key, "only the merge is left: {needs:?}");
    assert!(
        !p.asked.iter().any(|q| q.contains("new GitHub App")),
        "no second app: {:?}",
        p.asked
    );
    assert!(
        said.iter()
            .any(|s| s.contains("industry.toml has no [github] app_id yet")),
        "{said:#?}"
    );
}

#[test]
fn init_with_github_asks_only_the_app_key() {
    let (_root, l) = host();
    let h = init_host();
    let needs =
        industry_host::settings_phase_run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap();
    assert_eq!(needs.secrets, ["INDUSTRY_GITHUB_APP_KEY"]);
    assert!(!needs.github);
}

#[test]
fn init_refuses_a_user_token() {
    let (_root, l) = host();
    let h = init_host();
    h.answer("systemd-creds decrypt", 0, "GH_TOKEN=ghp_x\n");
    let e =
        industry_host::settings_phase_run(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {})
            .unwrap_err();
    assert!(e.contains("GH_TOKEN is refused"), "{e}");
    assert!(!h.ran("systemd-creds encrypt"), "nothing is written");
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

// --- A factory's own app: `--factory` ----------------------------------------

/// The example's factory, with an app of its own when `id` is given.
fn factory_app_id(l: &Layout, id: Option<u64>) {
    let toml = l.settings().join("factories/acme-web/factory.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    if let Some(id) = id {
        text.push_str(&format!(
            "\n[github]\napp_id = {id}\nslug = \"acme-web-app\"\n"
        ));
    }
    std::fs::write(&toml, text).unwrap();
}

fn factory_options() -> Options {
    Options {
        factory: Some("acme-web".to_owned()),
        ..Options::default()
    }
}

/// GitHub's answers for an app that is installed and reaches everything.
fn installed(r: &Fake) {
    r.on(
        "/app/installations\n",
        0,
        r#"[{"id":77,"account":{"login":"example-org"}}]"#,
        "",
    )
    .on(
        "https://api.github.com/app\n",
        0,
        r#"{"slug":"acme-web-app","permissions":{"contents":"write","issues":"write","pull_requests":"write","metadata":"read","actions":"read","checks":"read","statuses":"read"}}"#,
        "",
    )
    .on(
        "access_tokens",
        0,
        r#"{"token":"ghs_x","expires_at":"2026-10-24T20:00:00Z"}"#,
        "",
    )
    .on("/installation", 0, r#"{"id":77}"#, "");
}

#[test]
fn setup_makes_a_factory_app_with_its_key_in_the_factorys_layer() {
    let (_root, l) = host();
    factory_app_id(&l, None);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    r.on(
        "https://api.github.com/users/example-org",
        0,
        r#"{"type":"Organization"}"#,
        "",
    )
    .on("app-manifests", 0, &conversion(), "");
    installed(&r);
    let mut p = Script::default();
    // The name by default, then the code.
    p.lines.extend([String::new(), "abc123".into()]);
    let mut said = Vec::new();
    let done = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &factory_options(),
        &mut p,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Made(9));
    let all = said.join("\n");
    // The manifest has no sign-in callback: sign-in stays on industry's app.
    let link = all
        .lines()
        .find_map(|l| l.strip_prefix("data:text/html;base64,"))
        .unwrap();
    let html = String::from_utf8(STANDARD.decode(link).unwrap()).unwrap();
    assert!(html.contains("&quot;callback_urls&quot;:[]"), "{html}");
    assert!(html.contains("acme-web"), "named for the factory: {html}");
    let written = r
        .input_of("systemd-creds encrypt --name=acme-web.env")
        .expect("the factory's layer");
    assert_eq!(
        settings::envfile::value_of(&written, "INDUSTRY_FACTORY_APP_KEY"),
        Some(b64(KEY))
    );
    assert_eq!(
        r.count("--name=industry.env"),
        0,
        "industry's layer untouched"
    );
    assert!(
        all.contains("factories/acme-web/factory.toml")
            && all.contains("[github]\napp_id = 9\nslug = \"example-org-industry\""),
        "{all}"
    );
    assert!(
        all.contains("Only select repositories: example-org/acme-web"),
        "{all}"
    );
    // Only the factory's repositories are checked.
    assert!(all.contains("example-org/acme-web: ok"), "{all}");
    assert_eq!(r.count("/repos/example-org/settings/installation"), 0);
    assert_eq!(r.count("/repos/tehas-app/tehas-factory/installation"), 0);
    for bad in ["BEGIN", SECRET, &b64(KEY)] {
        assert!(!all.contains(bad), "{all}");
    }
}

#[test]
fn a_factory_with_its_app_and_key_is_only_checked() {
    let (_root, l) = host();
    factory_app_id(&l, Some(9));
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    r.on(
        "decrypt",
        0,
        &format!("INDUSTRY_FACTORY_APP_KEY={}\n", b64(KEY)),
        "",
    );
    installed(&r);
    let mut said = Vec::new();
    let done = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &factory_options(),
        &mut Never,
        &mut ticks(),
        &mut |m| said.push(m.to_owned()),
    )
    .unwrap();
    assert_eq!(done, Done::Checked);
    let all = said.join("\n");
    assert!(all.contains("acme-web: its own app"), "{all}");
    assert!(all.contains("example-org/acme-web: ok"), "{all}");
    assert_eq!(r.count("app-manifests"), 0);
    assert_eq!(r.count("systemd-creds encrypt"), 0, "nothing written");
}

#[test]
fn a_factory_key_without_an_app_id_refuses_a_new_app() {
    let (_root, l) = host();
    factory_app_id(&l, None);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    r.on("decrypt", 0, "INDUSTRY_FACTORY_APP_KEY=abc\n", "");
    let e = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &factory_options(),
        &mut Never,
        &mut ticks(),
        &mut |_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("--factory acme-web --existing"), "{e}");
    assert_eq!(r.count("app-manifests"), 0);
}

#[test]
fn a_factory_without_an_app_of_its_own_has_none_to_check() {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    let e = github_setup::check_factory(&r, s, &l.settings(), "acme-web", "").unwrap_err();
    assert!(e.contains("it acts as industry's app"), "{e}");
    let e = github_setup::check_factory(&r, s, &l.settings(), "nope", "").unwrap_err();
    assert!(e.contains("no factory nope"), "{e}");
}

// GitHub's logins have single hyphens only, so a `--` is refused before any
// call: the App's slug, and the owner of a new app, industry's or a factory's.

#[test]
fn a_conversion_whose_slug_has_a_double_hyphen_is_refused() {
    let r = Fake::default();
    let answer = conversion().replace("example-org-industry", "acme--industry");
    r.on("app-manifests", 0, &answer, "");
    let e = github_setup::convert(&r, "abc123").unwrap_err();
    assert!(e.contains("GitHub's answer has no app slug"), "{e}");
}

#[test]
fn a_new_apps_owner_with_a_double_hyphen_is_refused_before_github_is_asked() {
    let (_root, l) = host();
    without_github(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    let mut p = Script::default();
    p.lines.push_back("new".into());
    let o = Options {
        owner: Some("acme--org".to_owned()),
        ..Options::default()
    };
    let e = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &o,
        &mut p,
        &mut ticks(),
        &mut |_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("is not a GitHub account"), "{e}");
    assert_eq!(r.count("/users/"), 0, "GitHub is not asked");
    assert_eq!(r.count("app-manifests"), 0);
}

#[test]
fn a_factory_apps_owner_with_a_double_hyphen_is_refused_before_github_is_asked() {
    let (_root, l) = host();
    factory_app_id(&l, None);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    let r = Fake::default();
    let o = Options {
        owner: Some("acme--org".to_owned()),
        ..factory_options()
    };
    let e = github_setup::setup(
        &r,
        &l,
        s,
        &l.settings(),
        &answers().settings_url,
        &o,
        &mut Never,
        &mut ticks(),
        &mut |_| {},
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("is not a GitHub account"), "{e}");
    assert_eq!(r.count("/users/"), 0, "GitHub is not asked");
    assert_eq!(r.count("app-manifests"), 0);
}
