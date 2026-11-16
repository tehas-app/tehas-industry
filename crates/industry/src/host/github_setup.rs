//! `industry github setup | check` (spec `2026-11-10-one-github-app.md`,
//! "The wizard"): make the industry's one GitHub App from a manifest, or
//! take one that exists, keep its key in the credstore, wait for its
//! installation, and check that it reaches every repository the settings
//! name.
//!
//! The browser is on the owner's own machine, the wizard in the host's shell.
//! The hand-off is one `data:` link that holds a page whose form posts the
//! manifest to GitHub on load; the same page is written to a file for a
//! browser that refuses such links. GitHub sends the owner back to their own
//! account's page with `?code=`, which they paste here. Nothing is installed
//! on their machine and nothing listens on the host.
//!
//! The key, the client ID and the client secret go from GitHub's answer
//! straight into the credstore: never printed, never on a command line, never
//! in a `Debug` (AGENTS.md rule 5).

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use settings::{Backend, Settings, Source, envfile};

use super::creds;
use super::layout::Layout;
use super::prompt::Prompt;
use super::release;
use super::settings_phase;
use crate::create::Runner;
use crate::github::{self, App};

/// The app's repository permissions (spec, "App permissions"): the same
/// seven a standalone factory's app holds. No workflows, no administration,
/// no organisation permissions, no events.
pub const PERMISSIONS: [(&str, &str); 7] = [
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];

/// How often the wizard asks for the installation, and for how long.
const POLL_EVERY: Duration = Duration::from_secs(5);
const POLL_FOR: u64 = 600;

/// The page the link holds, kept for a browser that refuses `data:` links.
const PAGE: &str = "new-app.html";

/// The time, and a wait, so the tests need not sleep.
pub trait Clock {
    fn now(&mut self) -> u64;
    fn sleep(&mut self, d: Duration);
}

/// The host's clock.
pub struct RealClock;

impl Clock for RealClock {
    fn now(&mut self) -> u64 {
        u64::try_from(web_kit::now()).unwrap_or(0)
    }

    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// What `industry github setup` was told on its command line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// `--existing --app-id N --app-key-file P`: take this app.
    pub existing: Option<(u64, PathBuf)>,
    /// `--owner O`: the account that owns a new app.
    pub owner: Option<String>,
    /// `--name N`: a new app's name.
    pub name: Option<String>,
    /// `--factory F`: the app of that factory alone, in place of industry's.
    pub factory: Option<String>,
}

/// What the wizard did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// The host had its app: checked, nothing made.
    Checked,
    /// A new app of this ID.
    Made(u64),
    /// An existing app of this ID, its key kept.
    Taken(u64),
}

/// Why the wizard stopped: no one was there to answer (a preseeded `init`),
/// or a step failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    NoOne(String),
    Failed(String),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::NoOne(e) | Stop::Failed(e) => f.write_str(e),
        }
    }
}

fn failed(e: impl Into<String>) -> Stop {
    Stop::Failed(e.into())
}

/// A GitHub login: letters, digits and single hyphens, as GitHub allows.
fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// An app's name as GitHub takes it: at most 34 characters, printable.
fn is_app_name(s: &str) -> bool {
    (1..=34).contains(&s.chars().count())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || " -_.".contains(c))
}

/// The manifest of a new app named `name` owned by `owner`: the
/// permissions, no hook, no events, private, and GitHub sends the owner back
/// to their own account's page with the code. `callback` is the workshop's
/// sign-in URL when its domain is known.
pub fn manifest(name: &str, owner: &str, callback: Option<&str>) -> String {
    let permissions: serde_json::Map<String, serde_json::Value> = PERMISSIONS
        .iter()
        .map(|(k, v)| ((*k).to_owned(), serde_json::json!(v)))
        .collect();
    serde_json::json!({
        "name": name,
        "url": format!("https://github.com/{owner}"),
        "hook_attributes": {"active": false},
        "redirect_url": format!("https://github.com/{owner}"),
        "callback_urls": callback.into_iter().collect::<Vec<_>>(),
        "request_oauth_on_install": false,
        "public": false,
        "default_permissions": permissions,
        "default_events": [],
    })
    .to_string()
}

/// Where GitHub takes a manifest: an organisation's settings, or the
/// signed-in user's.
pub fn form_url(owner: &str, is_org: bool) -> String {
    if is_org {
        format!("https://github.com/organizations/{owner}/settings/apps/new")
    } else {
        "https://github.com/settings/apps/new".to_owned()
    }
}

fn not_a_link(p: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => Err(format!(
            "{} is a symbolic link: the wizard does not write through one",
            p.display()
        )),
        _ => Ok(()),
    }
}

/// Write `html` as the page in `dir`, mode 600, through no symbolic link:
/// the state directory's parent is the industry user's home, so a link
/// could be planted there for root to follow.
fn write_page(dir: &Path, html: &str) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    if let Some(parent) = dir.parent() {
        not_a_link(parent)?;
        std::fs::create_dir_all(parent).map_err(|e| at(parent, e))?;
    }
    not_a_link(dir)?;
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(at(dir, e)),
    }
    not_a_link(dir)?;
    let file = dir.join(PAGE);
    // What an earlier run left, or anything planted there, goes first:
    // removing a link removes the link, never its target.
    match std::fs::remove_file(&file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(at(&file, e)),
    }
    // create_new is O_EXCL: it follows no link planted since.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| at(&file, e))?;
    f.write_all(html.as_bytes()).map_err(|e| at(&file, e))?;
    Ok(file)
}

/// The page that posts `manifest` to `action` with `state` as soon as it
/// loads, with a button for a browser that runs no script.
pub fn page(manifest: &str, action: &str, state: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>New GitHub App</title></head>\n\
         <body onload=\"document.forms[0].submit()\">\n\
         <form method=\"post\" action=\"{}?state={}\">\n\
         <input type=\"hidden\" name=\"manifest\" value=\"{}\">\n\
         <p>Sending the app's manifest to GitHub. <button type=\"submit\">Go on to GitHub</button></p>\n\
         </form>\n</body></html>\n",
        web_kit::escape(action),
        web_kit::escape(state),
        web_kit::escape(manifest)
    )
}

/// [`page`] as one link to paste into a browser's address bar.
pub fn data_link(manifest: &str, action: &str, state: &str) -> String {
    format!(
        "data:text/html;base64,{}",
        STANDARD.encode(page(manifest, action, state))
    )
}

fn is_code(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The value of `name` in the query of a pasted URL.
fn query_value<'a>(pasted: &'a str, name: &str) -> Option<&'a str> {
    let query = pasted.split_once('?')?.1;
    let query = query.split('#').next().unwrap_or_default();
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
}

/// The code in what the owner pasted: the URL GitHub sent them to, or the
/// code alone.
pub fn code_of(pasted: &str) -> Option<String> {
    let p = pasted.trim();
    let code = if p.contains('?') || p.contains("://") {
        query_value(p, "code")?
    } else {
        p
    };
    is_code(code).then(|| code.to_owned())
}

/// The app GitHub made from the manifest. The key and the client secret are
/// left out of its `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Converted {
    pub id: u64,
    pub slug: String,
    pub owner: String,
    pub pem: String,
    pub client_id: String,
    pub client_secret: String,
}

impl std::fmt::Debug for Converted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Converted")
            .field("id", &self.id)
            .field("slug", &self.slug)
            .field("owner", &self.owner)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// Trade the code for the app: `POST /app-manifests/{code}/conversions`,
/// which takes no auth. The code goes in a request's path alone, never on a
/// command line.
pub fn convert<R: Runner>(r: &R, code: &str) -> Result<Converted, String> {
    if !is_code(code) {
        return Err("that is not a code GitHub gives".to_owned());
    }
    let what = "the app from the code";
    let (status, body) = github::post_anonymous(r, &format!("/app-manifests/{code}/conversions"))
        .map_err(|e| format!("{what}: {e}"))?;
    if status != 201 {
        return Err(format!(
            "{what}: GitHub answered {status}. A code works once and lasts an hour: run sudo industry github setup again"
        ));
    }
    // The answer holds the key: what goes wrong is said without it.
    let v: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| format!("{what}: GitHub's answer could not be read"))?;
    let text = |k: &str| {
        v[k].as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{what}: GitHub's answer has no {k}"))
    };
    let c = Converted {
        id: v["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{what}: GitHub's answer has no id"))?,
        slug: text("slug")?,
        owner: v["owner"]["login"].as_str().unwrap_or_default().to_owned(),
        pem: text("pem")?,
        client_id: text("client_id")?,
        client_secret: text("client_secret")?,
    };
    github_app::key_pair(&c.pem).map_err(|e| format!("{what}: {e}"))?;
    if !is_login(&c.slug) {
        return Err(format!("{what}: GitHub's answer has no app slug"));
    }
    Ok(c)
}

/// Set `pairs` in the shared layer, `industry.env`, in one write.
fn write_secrets<R: Runner>(r: &R, l: &Layout, pairs: &[(&str, &str)]) -> Result<(), String> {
    write_layer(r, l, None, pairs)
}

/// Set `pairs` in `factory`'s layer, or the shared one, in one write.
fn write_layer<R: Runner>(
    r: &R,
    l: &Layout,
    factory: Option<&str>,
    pairs: &[(&str, &str)],
) -> Result<(), String> {
    let layer = creds::layer(factory);
    let mut text = creds::read(r, l, &layer)?;
    for (name, value) in pairs {
        text = creds::set_value(&text, name, value)?;
    }
    creds::write(r, l, &layer, &text)
}

/// The secret that holds the app's ID until `[github] app_id` is merged:
/// [`settings::app_id`] falls back to it, so the app works at once and a
/// second run of the wizard finds it and makes no other.
const APP_ID: &str = "INDUSTRY_GITHUB_APP_ID";

/// Keep the new app's ID, key (the base64 of its `.pem`), client ID and
/// client secret in the shared layer, in one write.
pub fn store<R: Runner>(
    r: &R,
    l: &Layout,
    c: &Converted,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let key = STANDARD.encode(c.pem.as_bytes());
    write_secrets(
        r,
        l,
        &[
            (APP_ID, &c.id.to_string()),
            (settings::GITHUB_APP_KEY, &key),
            (settings::GITHUB_CLIENT_ID, &c.client_id),
            (settings::GITHUB_CLIENT_SECRET, &c.client_secret),
        ],
    )?;
    say(&format!(
        "{APP_ID}, {}, {} and {}: written to industry.env",
        settings::GITHUB_APP_KEY,
        settings::GITHUB_CLIENT_ID,
        settings::GITHUB_CLIENT_SECRET
    ));
    Ok(())
}

/// Where the owner installs the app.
pub fn install_link(slug: &str) -> String {
    format!("https://github.com/apps/{slug}/installations/new")
}

/// The app's installations, each ID with the account it is on.
fn installations<R: Runner>(r: &R, app: &App) -> Result<Vec<(u64, String)>, String> {
    let what = "the app's installations";
    let body = github::get_as_app(r, app, "/app/installations", what)?;
    let v: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| format!("{what}: GitHub's answer could not be read"))?;
    let list = v
        .as_array()
        .ok_or_else(|| format!("{what}: GitHub's answer is not a list"))?;
    Ok(list
        .iter()
        .filter_map(|i| {
            let id = i["id"].as_u64().filter(|n| *n > 0)?;
            let account = i["account"]["login"].as_str().unwrap_or_default();
            Some((id, account.to_owned()))
        })
        .collect())
}

/// Wait for the app to be installed: ask every five seconds, for at most
/// ten minutes.
pub fn poll<R: Runner>(
    r: &R,
    app: &App,
    slug: &str,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Vec<(u64, String)>, String> {
    let start = clock.now();
    let mut said = false;
    loop {
        let now = clock.now();
        let found = installations(r, app)?;
        if !found.is_empty() {
            return Ok(found);
        }
        if now.saturating_sub(start) >= POLL_FOR {
            return Err(format!(
                "the app is not installed after ten minutes: install it at {}, then run sudo industry github check",
                install_link(slug)
            ));
        }
        if !said {
            say("waiting for the installation (at most ten minutes)");
            said = true;
        }
        clock.sleep(POLL_EVERY);
    }
}

/// `owner/name` of a GitHub URL as git takes it: `git@github.com:o/n.git`,
/// `ssh://git@github.com/o/n.git` or `https://github.com/o/n`.
fn github_repo(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("git@github.com:")
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .or_else(|| url.strip_prefix("https://github.com/"))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    github_app::installation_path(rest).ok()?;
    Some(rest.to_owned())
}

/// Every repository the app must reach, once each, in order: each factory's
/// `TEHAS_REPO` and the `TEHAS_*_REPO` its `instance.env` sets (the
/// improve, review, release and backlog repositories), the settings
/// repository, and the release repositories of tehas and of industry.
pub fn repos(s: &Settings, dir: &Path, settings_url: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |r: &str| {
        if github_app::installation_path(r).is_ok() && !out.iter().any(|o| o == r) {
            out.push(r.to_owned());
        }
    };
    for (name, f) in &s.factories {
        factory_repos(name, f, dir).iter().for_each(|r| add(r));
    }
    if let Some(r) = github_repo(settings_url) {
        add(&r);
    }
    let Backend::Incus { source, .. } = &s.backend;
    match source {
        Source::Release { repo } => add(repo),
        Source::Checkout { .. } => add(settings::RELEASE_REPO_DEFAULT),
    }
    add(release::REPO);
    out
}

/// The release repositories of `repos`: those industry only downloads
/// releases from. A public one needs no installation.
pub fn release_repos(s: &Settings) -> Vec<String> {
    let Backend::Incus { source, .. } = &s.backend;
    let mut out = vec![release::REPO.to_owned()];
    out.push(match source {
        Source::Release { repo } => repo.clone(),
        Source::Checkout { .. } => settings::RELEASE_REPO_DEFAULT.to_owned(),
    });
    out
}

/// The repositories a factory works on, once each, in order: its
/// `TEHAS_REPO` and the `TEHAS_*_REPO` its `instance.env` sets. An app of
/// the factory's own must reach these, and needs no other.
pub fn factory_repos(name: &str, f: &settings::Factory, dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |r: &str| {
        if github_app::installation_path(r).is_ok() && !out.iter().any(|o| o == r) {
            out.push(r.to_owned());
        }
    };
    add(&f.repo);
    let env = dir.join("factories").join(name).join("instance.env");
    let text = std::fs::read_to_string(env).unwrap_or_default();
    for (k, v) in envfile::parse(&text) {
        if k != "TEHAS_REPO" && k.starts_with("TEHAS_") && k.ends_with("_REPO") {
            add(&v);
        }
    }
    out
}

/// What `industry github check` found, a line each; how many are problems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<String>,
    pub problems: usize,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.problems == 0
    }

    fn bad(&mut self, line: String) {
        self.lines.push(line);
        self.problems += 1;
    }
}

/// The app's slug and the permissions it holds, from `GET /app`.
fn app_info<R: Runner>(
    r: &R,
    app: &App,
) -> Result<(String, serde_json::Map<String, serde_json::Value>), String> {
    let what = "the app";
    let body = github::get_as_app(r, app, "/app", what)?;
    let login = github_app::login_answer(&body).map_err(|e| format!("{what}: {e}"))?;
    let slug = login.trim_end_matches("[bot]").to_owned();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    let permissions = v["permissions"].as_object().cloned().unwrap_or_default();
    Ok((slug, permissions))
}

/// The check of `app` against what the settings name: its login, its
/// permissions, one token made, and its reach per repository. Never the
/// token.
fn check_app<R: Runner>(
    r: &R,
    app: &App,
    repos: Vec<String>,
    releases: &[String],
) -> Result<Report, String> {
    let mut report = Report::default();
    let (slug, have) = app_info(r, app)?;
    report
        .lines
        .push(format!("the app: {slug}[bot], ID {}", app.id));
    for (k, want) in PERMISSIONS {
        match have.get(k).and_then(|v| v.as_str()) {
            Some(v) if v == want => {}
            Some(v) => report.bad(format!(
                "permission {k}: {v}, industry needs {want}; change it on the app's settings page"
            )),
            None => report.bad(format!(
                "permission {k}: none, industry needs {want}; add it on the app's settings page"
            )),
        }
    }
    for (k, v) in &have {
        if !PERMISSIONS.iter().any(|(p, _)| p == k) {
            let v = v.as_str().unwrap_or_default();
            report
                .lines
                .push(format!("permission {k}: {v}, which industry does not need"));
        }
    }
    let mut reached = None;
    for repo in repos {
        if releases.contains(&repo) && github::is_public(r, &repo) {
            report
                .lines
                .push(format!("{repo}: ok (public, no installation needed)"));
            continue;
        }
        match github::installation(r, app, &repo) {
            Ok(_) => {
                report.lines.push(format!("{repo}: ok"));
                reached.get_or_insert(repo);
            }
            // GitHub answers 404 for an owner the app is not installed on.
            Err(e) if e.trim_end().ends_with("(404)") => report.bad(format!(
                "{repo}: missing — install: {}",
                install_link(&slug)
            )),
            Err(e) => report.bad(format!("{repo}: {e}")),
        }
    }
    match reached {
        Some(repo) => match github::mint(r, app, &repo, None) {
            Ok(_) => report.lines.push("a token of the app: made".to_owned()),
            Err(e) => report.bad(e),
        },
        None => report.bad(format!(
            "the app reaches none of the repositories: install it at {}",
            install_link(&slug)
        )),
    }
    Ok(report)
}

/// `industry github check`: the app of `[github]` and the key in `secrets`
/// (industry's shared layer as text), checked.
pub fn check<R: Runner>(
    r: &R,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    secrets: &str,
) -> Result<Report, String> {
    let app = App::from(settings::app_id(s, secrets)?, &settings::app_key(secrets)?)?;
    check_app(r, &app, repos(s, dir, settings_url), &release_repos(s))
}

/// `industry github check --factory F`, and the part of `industry github
/// check` for each factory with `[github] app_id`: the factory's own app
/// and its key in `secrets` (the factory's layer as text), checked against
/// the factory's repositories alone.
pub fn check_factory<R: Runner>(
    r: &R,
    s: &Settings,
    dir: &Path,
    name: &str,
    secrets: &str,
) -> Result<Report, String> {
    let f = factory_of(s, name)?;
    let Some(g) = &f.app else {
        return Err(format!(
            "{name} has no [github] app_id in its factory.toml: it acts as industry's app"
        ));
    };
    let app = App::from(g.app_id, &settings::factory_app_key(secrets, name)?)?;
    let mut report = check_app(r, &app, factory_repos(name, f, dir), &[])?;
    report.lines.insert(0, format!("{name}: its own app"));
    // check_app's first line names the app GitHub knows the key by.
    let want = format!("the app: {}, ID {}", g.login(), g.app_id);
    if report.lines.get(1).is_some_and(|l| *l != want) {
        report.bad(format!(
            "{name}'s factory.toml names {} (ID {}), and the key is of another app",
            g.login(),
            g.app_id
        ));
    }
    Ok(report)
}

fn factory_of<'a>(s: &'a Settings, name: &str) -> Result<&'a settings::Factory, String> {
    s.factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in the settings"))
}

/// The lines that name the app in `industry.toml`. init clones the settings
/// with a read-only deploy key and has no way to push them, so the owner
/// adds them in a pull request.
fn say_app_id(id: u64, say: &mut impl FnMut(&str)) {
    say("add these lines to industry.toml in the settings repository, in a pull request:");
    say("[github]");
    say(&format!("app_id = {id}"));
}

fn say_report(report: &Report, say: &mut impl FnMut(&str)) {
    report.lines.iter().for_each(|l| say(l));
    if !report.ok() {
        say("fix what is above, then run sudo industry github check");
    }
}

/// The owner a new app defaults to: the first factory's, else the settings
/// repository's.
fn default_owner(s: &Settings, settings_url: &str) -> Option<String> {
    s.factories
        .values()
        .map(|f| f.repo.clone())
        .chain(github_repo(settings_url))
        .find_map(|r| r.split_once('/').map(|(o, _)| o.to_owned()))
}

/// Whether `owner` is an organisation, by GitHub's public answer; None when
/// it could not say.
fn is_org<R: Runner>(r: &R, owner: &str) -> Option<bool> {
    if !is_login(owner) {
        return None;
    }
    let (status, body) = github::get_anonymous(r, &format!("/users/{owner}")).ok()?;
    if status != 200 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    match v["type"].as_str()? {
        "Organization" => Some(true),
        "User" => Some(false),
        _ => None,
    }
}

/// The workshop's sign-in callback on its chat site, when `[workshop] url`
/// names the domain.
pub fn callback(s: &Settings) -> Option<String> {
    let url = s.workshop.as_ref()?.url.as_deref()?;
    let chat = settings::dashboard_origin(url, settings::CHAT_NAME)?;
    Some(format!("{}/auth/callback", chat.trim_end_matches('/')))
}

/// The wizard: on a host that has its app, the check and nothing more;
/// else make a new app or take an existing one, then check it.
#[allow(clippy::too_many_arguments)]
pub fn setup<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    o: &Options,
    p: &mut P,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    if let Some(name) = &o.factory {
        return setup_factory(r, l, s, dir, name, o, p, clock, say);
    }
    let secrets = creds::read(r, l, &creds::layer(None)).map_err(failed)?;
    let configured = settings::app_id(s, &secrets).is_ok() && settings::app_key(&secrets).is_ok();
    if configured && o.existing.is_none() {
        say("this industry has its app (its ID and its key): checking it, making none");
        if s.github.is_none()
            && let Ok(id) = settings::app_id(s, &secrets)
        {
            say_app_id(id, say);
        }
        let report = check(r, s, dir, settings_url, &secrets).map_err(failed)?;
        say_report(&report, say);
        return Ok(Done::Checked);
    }
    // A key with no ID is an app made before: a new one would replace its key.
    let orphan_key = settings::app_key(&secrets).is_ok();
    let existing = match &o.existing {
        Some(e) => Some(e.clone()),
        None => {
            let a = p
                .line(
                    "A new GitHub App, or one you have? (new/existing)",
                    Some("new"),
                )
                .map_err(|e| {
                    Stop::NoOne(format!(
                        "industry needs its GitHub App: run sudo industry github setup ({e})"
                    ))
                })?;
            match a.trim() {
                "new" => None,
                "existing" => {
                    let id = p
                        .line("The app's ID", None)
                        .map_err(Stop::NoOne)?
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| failed("the app's ID is a number"))?;
                    let key = p
                        .line("The path of its private key (.pem) on this host", None)
                        .map_err(Stop::NoOne)?;
                    Some((id, PathBuf::from(key.trim())))
                }
                other => return Err(failed(format!("{other:?} is not new or existing"))),
            }
        }
    };
    if existing.is_none() && orphan_key {
        return Err(failed(format!(
            "{} is in industry.env but no app ID is set ([github] app_id, or {APP_ID}): \
             a new app would replace that key. Take the app it belongs to: \
             sudo industry github setup --existing --app-id N --app-key-file P",
            settings::GITHUB_APP_KEY
        )));
    }
    match existing {
        Some((id, key)) => take(r, l, s, dir, settings_url, id, &key, &secrets, p, say),
        None => make(r, l, s, dir, settings_url, o, p, clock, say),
    }
}

/// Take the app of `id` whose key is the file `key`.
#[allow(clippy::too_many_arguments)]
fn take<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    id: u64,
    key: &Path,
    secrets: &str,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    let pem =
        std::fs::read_to_string(key).map_err(|e| failed(format!("{}: {e}", key.display())))?;
    let b64 = STANDARD.encode(pem.as_bytes());
    let app = App::from(id, &b64).map_err(failed)?;
    // The key and the ID belong together only if GitHub says so.
    let (slug, _) = app_info(r, &app).map_err(failed)?;
    let mut pairs: Vec<(&str, String)> =
        vec![(APP_ID, id.to_string()), (settings::GITHUB_APP_KEY, b64)];
    if s.workshop.is_some() {
        for (name, old) in [
            (settings::GITHUB_CLIENT_ID, settings::WORKSHOP_CLIENT_ID),
            (
                settings::GITHUB_CLIENT_SECRET,
                settings::WORKSHOP_CLIENT_SECRET,
            ),
        ] {
            if envfile::value_of(secrets, name).is_some()
                || envfile::value_of(secrets, old).is_some()
            {
                continue;
            }
            match p.hidden(&format!("{name}, from the app's settings page")) {
                Ok(v) => pairs.push((name, v)),
                Err(_) => say(&format!(
                    "the workshop's sign-in needs {name}: printf '%s' \"$VALUE\" | sudo industry secrets set {name}"
                )),
            }
        }
    }
    let refs: Vec<(&str, &str)> = pairs.iter().map(|(n, v)| (*n, v.as_str())).collect();
    write_secrets(r, l, &refs).map_err(failed)?;
    say(&format!(
        "took the app {slug}[bot], ID {id}: its ID and key are in industry.env"
    ));
    say_app_id(id, say);
    let report =
        check_app(r, &app, repos(s, dir, settings_url), &release_repos(s)).map_err(failed)?;
    say_report(&report, say);
    Ok(Done::Taken(id))
}

/// Make a new app from the manifest.
#[allow(clippy::too_many_arguments)]
fn make<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    o: &Options,
    p: &mut P,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    let owner = match &o.owner {
        Some(owner) => owner.clone(),
        None => p
            .line(
                "The account that owns the app (an organisation or a user)",
                default_owner(s, settings_url).as_deref(),
            )
            .map_err(Stop::NoOne)?,
    };
    let owner = owner.trim().to_owned();
    if !is_login(&owner) {
        return Err(failed(format!("{owner:?} is not a GitHub account")));
    }
    let name = match &o.name {
        Some(n) => n.clone(),
        None => p
            .line("The app's name", Some(&format!("{owner}-industry")))
            .map_err(Stop::NoOne)?,
    };
    let name = name.trim().to_owned();
    if !is_app_name(&name) {
        return Err(failed(format!(
            "{name:?} is not an app name: at most 34 letters, digits, spaces, '-', '_' or '.'"
        )));
    }
    let org = match is_org(r, &owner) {
        Some(org) => org,
        None => {
            let a = p
                .line(
                    &format!("Is {owner} an organisation? (yes/no)"),
                    Some("yes"),
                )
                .map_err(Stop::NoOne)?;
            a.trim().eq_ignore_ascii_case("yes")
        }
    };
    let callback = callback(s);
    if callback.is_none() {
        say(
            "[workshop] url is not set, so the app has no sign-in callback: once it is, add \
             https://chat.<domain>/auth/callback on the app's settings page",
        );
    }
    let c = by_manifest(
        r,
        l,
        &manifest(&name, &owner, callback.as_deref()),
        &owner,
        org,
        p,
        say,
    )?;
    store(r, l, &c, say).map_err(failed)?;
    say(&format!("made the app {}[bot], ID {}", c.slug, c.id));
    say(&format!(
        "install it on {owner} (All repositories, unless you pick them): {}",
        install_link(&c.slug)
    ));
    let app = App {
        id: c.id,
        pem: c.pem.clone(),
    };
    let found = poll(r, &app, &c.slug, clock, say).map_err(failed)?;
    for (id, account) in &found {
        say(&format!("installed on {account}: installation {id}"));
    }
    say_app_id(c.id, say);
    let report =
        check_app(r, &app, repos(s, dir, settings_url), &release_repos(s)).map_err(failed)?;
    say_report(&report, say);
    Ok(Done::Made(c.id))
}

/// The lines that name a factory's own app in its `factory.toml`, which
/// the owner adds in a pull request, as for industry's.
fn say_factory_app_id(name: &str, id: u64, slug: &str, say: &mut impl FnMut(&str)) {
    say(&format!(
        "add these lines to factories/{name}/factory.toml in the settings repository, in a pull request:"
    ));
    say("[github]");
    say(&format!("app_id = {id}"));
    say(&format!("slug = \"{slug}\""));
    say(&format!(
        "then sudo industry factory create {name}: it acts as its own app, and trusts industry's app as its millwright"
    ));
}

/// `industry github setup --factory F`: an app of the factory's own, made
/// from the same manifest as industry's (no sign-in callback: sign-in stays
/// on industry's app), or taken with `--existing`. Its key goes into the
/// factory's layer as [`settings::FACTORY_APP_KEY`]; its ID goes into the
/// factory's `factory.toml` by a pull request. A factory that has both is
/// only checked.
#[allow(clippy::too_many_arguments)]
fn setup_factory<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    name: &str,
    o: &Options,
    p: &mut P,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    let f = factory_of(s, name).map_err(failed)?;
    let secrets = creds::read(r, l, &creds::layer(Some(name))).map_err(failed)?;
    let has_key = settings::factory_app_key(&secrets, name).is_ok();
    if let (Some(g), true, None) = (&f.app, has_key, &o.existing) {
        let id = g.app_id;
        say(&format!(
            "{name} has its own app (ID {id} and its key): checking it, making none"
        ));
        let report = check_factory(r, s, dir, name, &secrets).map_err(failed)?;
        say_report(&report, say);
        return Ok(Done::Checked);
    }
    if has_key && o.existing.is_none() {
        return Err(failed(format!(
            "{} is in {name}.env and {name}'s factory.toml has no [github] app_id: \
             a new app would replace that key. Add the app_id of the app it belongs to, \
             or take it: sudo industry github setup --factory {name} --existing --app-id N --app-key-file P",
            settings::FACTORY_APP_KEY
        )));
    }
    let repos = factory_repos(name, f, dir);
    let (app, slug) = match &o.existing {
        Some((id, key)) => {
            let pem = std::fs::read_to_string(key)
                .map_err(|e| failed(format!("{}: {e}", key.display())))?;
            let app = App::from(*id, &STANDARD.encode(pem.as_bytes())).map_err(failed)?;
            let (slug, _) = app_info(r, &app).map_err(failed)?;
            keep_factory_key(r, l, name, &pem, say)?;
            say(&format!("took the app {slug}[bot], ID {id}, for {name}"));
            (app, slug)
        }
        None => {
            let owner = f.repo.split_once('/').map(|(o, _)| o.to_owned());
            let owner = o.owner.clone().or(owner).unwrap_or_default();
            if !is_login(&owner) {
                return Err(failed(format!("{owner:?} is not a GitHub account")));
            }
            let app_name = match &o.name {
                Some(n) => n.clone(),
                None => p.line("The app's name", Some(name)).map_err(Stop::NoOne)?,
            };
            let app_name = app_name.trim().to_owned();
            if !is_app_name(&app_name) {
                return Err(failed(format!(
                    "{app_name:?} is not an app name: at most 34 letters, digits, spaces, '-', '_' or '.'"
                )));
            }
            let org = match is_org(r, &owner) {
                Some(org) => org,
                None => p
                    .line(
                        &format!("Is {owner} an organisation? (yes/no)"),
                        Some("yes"),
                    )
                    .map_err(Stop::NoOne)?
                    .trim()
                    .eq_ignore_ascii_case("yes"),
            };
            let c = by_manifest(
                r,
                l,
                &manifest(&app_name, &owner, None),
                &owner,
                org,
                p,
                say,
            )?;
            keep_factory_key(r, l, name, &c.pem, say)?;
            say(&format!(
                "made the app {}[bot], ID {}, for {name}",
                c.slug, c.id
            ));
            (
                App {
                    id: c.id,
                    pem: c.pem,
                },
                c.slug,
            )
        }
    };
    say(&format!(
        "install it on {} with Only select repositories: {}",
        repos
            .first()
            .and_then(|r| r.split_once('/'))
            .map_or("the factory's owner", |(o, _)| o),
        repos.join(", ")
    ));
    say(&install_link(&slug));
    let found = poll(r, &app, &slug, clock, say).map_err(failed)?;
    for (id, account) in &found {
        say(&format!("installed on {account}: installation {id}"));
    }
    say_factory_app_id(name, app.id, &slug, say);
    let report = check_app(r, &app, repos, &[]).map_err(failed)?;
    say_report(&report, say);
    Ok(match o.existing {
        Some(_) => Done::Taken(app.id),
        None => Done::Made(app.id),
    })
}

/// Keep a factory app's key (the base64 of its `.pem`) in the factory's
/// layer.
fn keep_factory_key<R: Runner>(
    r: &R,
    l: &Layout,
    name: &str,
    pem: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let key = STANDARD.encode(pem.as_bytes());
    write_layer(r, l, Some(name), &[(settings::FACTORY_APP_KEY, &key)]).map_err(failed)?;
    say(&format!(
        "{}: written to {}",
        settings::FACTORY_APP_KEY,
        creds::layer(Some(name))
    ));
    Ok(())
}

/// The hand-off of `json`, a manifest, to GitHub for `owner`: the link and
/// the page that post it, the code the owner pastes back, and the app GitHub
/// made of it. The page is gone once the code is traded.
fn by_manifest<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    json: &str,
    owner: &str,
    org: bool,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Converted, Stop> {
    let state = settings_phase::new_key().map_err(failed)?;
    let action = form_url(owner, org);
    let file = write_page(&l.state("github"), &page(json, &action, &state)).map_err(failed)?;
    say(&format!(
        "open this link in a browser signed in to GitHub as an owner of {owner}, \
         check the permissions and click Create GitHub App:"
    ));
    say(&data_link(json, &action, &state));
    say(&format!(
        "a browser that refuses the link opens the page {} instead: it is on this host, \
         so copy it to the machine your browser runs on first",
        file.display()
    ));
    say(&format!(
        "GitHub then sends you to https://github.com/{owner}?code=...; \
         paste that address or the code (it lasts an hour)"
    ));
    let pasted = p
        .line("The address GitHub sent you to, or its code", None)
        .map_err(Stop::NoOne)?;
    // An address must carry this run's state; the bare code is taken as it is.
    let pasted = pasted.trim();
    if pasted.contains('?') || pasted.contains("://") {
        match query_value(pasted, "state") {
            Some(st) if st == state => {}
            Some(_) => {
                return Err(failed(
                    "the address's state is not this run's: open the link this run printed",
                ));
            }
            None => {
                return Err(failed(
                    "the address has no state: paste the whole address GitHub sent you to, or the code alone",
                ));
            }
        }
    }
    let code = code_of(pasted).ok_or_else(|| failed("no code in what was pasted"))?;
    let c = convert(r, &code).map_err(failed)?;
    // The page has done its work; its state is spent.
    match std::fs::remove_file(&file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => say(&format!("{}: {e}", file.display())),
    }
    Ok(c)
}
