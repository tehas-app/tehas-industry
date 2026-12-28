//! `industry github setup | check` (spec `2026-11-10-one-github-app.md`,
//! "The wizard"): make the adapter's one app from a manifest, or take one
//! that exists, keep its key in the credstore, wait for its installation,
//! and check that it reaches every repository the settings name.
//!
//! The browser is on the owner's own machine, the wizard in the host's shell.
//! The hand-off is one `data:` link that holds a page whose form posts the
//! manifest to the site on load; the same page is written to a file for a
//! browser that refuses such links. The site sends the owner back to their
//! own account's page with `?code=`, which they paste here. The site is
//! asked through child hosts of the pinned adapter alone
//! ([`provision::releases::child_credentials`]), and the addresses a person is
//! sent to are the pages of the vetted entry.
//!
//! The site gives the key of a new app once. So all that can refuse is asked
//! before the code is traded, and the key goes from the answer straight into
//! the credstore and is let go: what signs later reads the layer, for that
//! signing alone. No key, client secret or code is printed, on a command
//! line or in a `Debug` (AGENTS.md rule 5).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use queue::login::{is_app_slug, is_login, is_repo, login_slug};
use settings::{AppSecret, Backend, Settings, Source};
use tehas_ports::reach::pages;
use tehas_ports::{
    AppFacts, AppMade, Credentials, Login, Outcome, Reach, Scope, Sent, SetupCode, remote_repo,
};

use super::creds;
use super::handed::{self, GUIDE};
use super::prompt::Prompt;
use super::settings_phase;
use provision::create::Runner;
use provision::layout::Layout;
use provision::releases::Proof;

/// How often the wizard asks for the installation, and for how long. One of
/// the questions of each ask goes out with no credential, and the site takes
/// 60 of those an hour from one address: the wait uses half of them, and
/// leaves the rest to the check and to the other programs of the host.
const POLL_EVERY: Duration = Duration::from_secs(20);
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
        u64::try_from(net::now()).unwrap_or(0)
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
    /// `--owner O` and `--name N`, of a new app.
    pub owner: Option<String>,
    pub name: Option<String>,
    /// `--factory F`: the app of that factory alone, in place of industry's.
    pub factory: Option<String>,
}

/// The host the wizard works on, and its settings with the folder they were
/// loaded from and the address of their repository.
pub struct On<'a, R> {
    pub r: &'a R,
    pub l: &'a Layout,
    pub s: &'a Settings,
    pub dir: &'a Path,
    pub settings_url: &'a str,
}

/// What the wizard did: checked the host's app and made nothing, made a new
/// app of this ID, or took an existing one and kept its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    Checked,
    Made(u64),
    Taken(u64),
}

/// Why the wizard stopped: it could not begin, with no one there to answer
/// (a preseeded `init`) or no child host to ask with, or a step failed.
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

/// The address `page` fills from the pages of the vetted entry with `name`,
/// which is held to the shape of an account's name first.
fn address(
    name: &str,
    page: impl FnOnce(&Reach, &str) -> Result<String, &'static str>,
) -> Result<String, String> {
    if !is_login(name) {
        return Err(format!("{name:?} is not an account name"));
    }
    Ok(page(&provision::releases::vetted_entry()?.reach, name)?)
}

/// Where the site takes a manifest: an organisation's settings, or the
/// signed-in user's.
pub fn form_url(owner: &str, is_org: bool) -> Result<String, String> {
    address(owner, |reach, owner| pages::new_app(reach, owner, is_org))
}

/// Where the owner installs the app.
pub fn install_link(slug: &str) -> Result<String, String> {
    if !is_app_slug(slug) {
        return Err(format!("{slug:?} is not an app's slug"));
    }
    address(slug, pages::install)
}

/// The owner's own page, where the site sends them back with the code.
fn owner_page(owner: &str) -> Result<String, String> {
    Ok(address(owner, pages::home)? + owner)
}

/// An app's name that the site takes, at most 34 characters, and whose slug
/// [`keep`] takes: the site makes the slug of the name, and one that is no
/// slug would be found only once the key is given.
fn is_app_name(s: &str) -> bool {
    s.len() <= 34 && is_app_slug(&s.replace(' ', "-"))
}

/// The manifest of a new app named `name` owned by `owner`: the permissions
/// the child host asks for as the full scope, no hook, no events, private,
/// and the site sends the owner back to their own account's page with the
/// code. `callbacks` are the workshop's sign-in addresses, none before its
/// own address is known.
pub fn manifest(name: &str, owner: &str, callbacks: &[String]) -> Result<String, String> {
    let home = owner_page(owner)?;
    let permissions: BTreeMap<_, _> = permissions().iter().copied().collect();
    Ok(serde_json::json!({
        "name": name,
        "url": home,
        "hook_attributes": {"active": false},
        "redirect_url": home,
        "callback_urls": callbacks,
        "request_oauth_on_install": false,
        "public": false,
        "default_permissions": permissions,
        "default_events": [],
    })
    .to_string())
}

/// The app's repository permissions: the table the tokens are minted from.
fn permissions() -> &'static [(&'static str, &'static str)] {
    tehas_adapter_api::stamp::permissions(Scope::Full, false)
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

/// Take the page away: what an earlier run left or anything planted there
/// too. Removing a link removes the link, never its target.
fn remove_page(file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", file.display()))
        }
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
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(at(dir, e)),
        _ => {}
    }
    not_a_link(dir)?;
    let file = dir.join(PAGE);
    remove_page(&file)?;
    // create_new is O_EXCL: it follows no link planted since.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| at(&file, e))?;
    if let Err(e) = f.write_all(html.as_bytes()) {
        let _ = remove_page(&file);
        return Err(at(&file, e));
    }
    Ok(file)
}

/// The page that posts `manifest` to `action` with `state` as soon as it
/// loads, with a button for a browser that runs no script.
pub fn page(manifest: &str, action: &str, state: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>A new app for the adapter</title></head>\n\
         <body onload=\"document.forms[0].submit()\">\n\
         <form method=\"post\" action=\"{}?state={}\">\n\
         <input type=\"hidden\" name=\"manifest\" value=\"{}\">\n\
         <p>Sending the app's manifest to the site. <button type=\"submit\">Go on to the site</button></p>\n\
         </form>\n</body></html>\n",
        site::escape(action),
        site::escape(state),
        site::escape(manifest)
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
    let query = pasted.split_once('?')?.1.split('#').next()?;
    let mut pairs = query.split('&');
    pairs.find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
}

/// The code in what the owner pasted: the URL the site sent them to, or the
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

/// The name a new key is kept under: industry's, or the factory's own.
fn key_name(factory: Option<&str>) -> &'static str {
    factory.map_or(settings::ADAPTER_APP_KEY, |_| settings::FACTORY_APP_KEY)
}

/// The app's key in a layer's text, under any name it is read by.
fn key_in(text: &str, factory: Option<&str>) -> Result<String, String> {
    match factory {
        None => settings::app_key(text),
        Some(name) => settings::factory_app_key(text, name),
    }
}

/// The app the site is asked as, and where its key is read: at each signing,
/// and let go after it.
struct App<'a, R> {
    on: &'a On<'a, R>,
    id: u64,
    key: &'a dyn Fn() -> Result<String, String>,
}

impl<R: Runner> App<'_, R> {
    fn sign(&self, proof: &Proof) -> Result<(), Stop> {
        (self.key)()
            .and_then(|key| proof.sign(self.id, &key))
            .map_err(failed)
    }

    /// The app's calls for `repo`, signed now.
    fn port(&self, repo: &str) -> Result<(Box<dyn Credentials>, Proof), Stop> {
        let proof = Proof::default();
        self.sign(&proof)?;
        Ok((open(self.on, repo, &proof)?, proof))
    }

    /// What the site says of the app, asked for `repo`.
    fn facts(&self, repo: &str) -> Result<AppFacts, Stop> {
        let (mut port, _) = self.port(repo)?;
        port.app().map_err(|o| self.unknown(&o))
    }

    fn unknown(&self, o: &Outcome) -> Stop {
        failed(format!("the app of ID {}: {}", self.id, o.line()))
    }
}

/// A credential port for `repo` on a child host. Without one this host
/// cannot ask the site at all: nothing was begun.
fn open<R: Runner>(on: &On<R>, repo: &str, proof: &Proof) -> Result<Box<dyn Credentials>, Stop> {
    on.r.app_port(on.l, repo, proof)
        .map_err(|e| Stop::NoOne(format!("the site cannot be asked about {repo}: {e}")))
}

/// Set `pairs` in the layer, in one write, with what a person `typed` of the
/// app's client. It waits for its turn without an end, since what it writes may
/// be given once: `lost` says what goes when the wait is broken off. `marks`:
/// see [`marks`].
fn write_layer<R: Runner>(
    on: &On<R>,
    factory: Option<&str>,
    (pairs, marks): (&[(&str, &str)], bool),
    typed: &SignIn,
    lost: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let layer = creds::layer(factory);
    let mut names: Vec<&str> = pairs.iter().map(|(n, _)| *n).collect();
    let mut kept = None;
    creds::change(on.r, on.l, &layer, lost, say, |now| {
        if marks {
            // A mark that fails does not cost the key, which may be given once:
            // the one after the write tells it.
            let _ = settings_phase::mark_stale(on.l, true);
        }
        let set = |text: String, (name, value): &(&str, &str)| creds::set_value(&text, name, value);
        let text = pairs.iter().try_fold(now.to_owned(), set)?;
        let (text, why) = typed.written(text, &layer)?;
        if why.is_none() {
            names.extend(typed.names());
        }
        kept = why;
        Ok(Some(text))
    })?;
    say(&format!("{}: written to {layer}", names.join(", ")));
    if let Some(why) = kept {
        say(&why);
    }
    Ok(())
}

/// Whether a new key can be kept: none stands in its layer, and the layer can
/// be written. Asked before the page is made and before the code is traded.
fn can_keep<R: Runner>(on: &On<R>, factory: Option<&str>) -> Result<(), Stop> {
    let layer = creds::layer(factory);
    let text = creds::read(on.r, on.l, &layer).map_err(failed)?;
    if key_in(&text, factory).is_ok() {
        let why = format!("the key of an app is in {layer} already: a new one would replace it");
        return Err(failed(why));
    }
    let refused = |e| failed(format!("a new app's key could not be kept: {e}"));
    creds::probe_write(on.r, on.l, &layer).map_err(refused)
}

/// What a person does with a code that never left this host.
const UNSPENT: &str = "the code was not sent, so it is not spent: within its hour run the command \
                       again and paste the code alone";

/// Wait for the app to be installed: ask every [`POLL_EVERY`], for at most
/// ten minutes. The accounts it is on. The site's limit on questions with no
/// credential comes back as any of the refusals that may pass, so none of
/// them ends the wait; the last one is said at its end.
fn poll<R: Runner>(
    app: &App<R>,
    repo: &str,
    slug: &str,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Vec<Login>, Stop> {
    let (mut port, proof) = app.port(repo)?;
    let mut since = None;
    let why = loop {
        let passing = match port.app() {
            Ok(facts) if !facts.on.is_empty() => return Ok(facts.on),
            // The site may not know an app it made a moment ago.
            Ok(_) | Err(Outcome::NotFound) => None,
            // An outage may answer with a page of its own, which does not read.
            Err(
                o @ (Outcome::Forbidden
                | Outcome::Spent { .. }
                | Outcome::Unavailable { .. }
                | Outcome::Unread(_)),
            ) => Some(o),
            Err(o) => break format!("the app's installation: {}", o.line()),
        };
        let now = clock.now();
        let since = *since.get_or_insert_with(|| {
            say("waiting for the installation (at most ten minutes)");
            now
        });
        if now.saturating_sub(since) >= POLL_FOR {
            let last = passing.map(|o| format!(" (the site's last answer: {})", o.line()));
            break format!(
                "the app is not installed after ten minutes{}",
                last.unwrap_or_default()
            );
        }
        clock.sleep(POLL_EVERY);
        app.sign(&proof)?;
    };
    let link = install_link(slug).map_err(failed)?;
    Err(failed(format!(
        "{why}: install it at {link}, then, once the lines above are merged, run sudo industry \
         github check"
    )))
}

/// `owner/name` of the settings repository's URL, by the ports' reader of a
/// remote. A URL with space around it names none.
fn settings_repo(url: &str) -> Option<String> {
    if url.trim() != url {
        return None;
    }
    let url = url.trim_end_matches('/');
    remote_repo(url, "github.com", Some("ssh.github.com")).map(|r| r.as_str().to_owned())
}

/// Every repository the app must reach, once each, in order: each factory's,
/// the settings repository, and tehas's release repository. Not industry's
/// own: its releases are downloaded with no credential (tehas-industry#1824),
/// and an app installed there would hold write access to its source.
pub fn repos(s: &Settings, dir: &Path, settings_url: &str) -> Vec<String> {
    let factories = s.factories.iter();
    let each = factories.flat_map(|(n, f)| factory_repos(n, f, dir));
    let others = settings_repo(settings_url).into_iter();
    once(each.chain(others).chain(release_repos(s)))
}

fn once(repos: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in repos {
        if is_repo(&r) && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// The repositories industry only downloads releases from, tehas's: a public
/// one needs no installation.
fn release_repos(s: &Settings) -> Vec<String> {
    let Backend::Incus { source, .. } = &s.backend;
    vec![match source {
        Source::Release { repo } => repo.clone(),
        Source::Checkout { .. } => settings::RELEASE_REPO_DEFAULT.to_owned(),
    }]
}

/// The repositories a factory works on, all that an app of its own must
/// reach: its own and the `TEHAS_*_REPO` its `instance.env` sets.
pub fn factory_repos(name: &str, f: &settings::Factory, dir: &Path) -> Vec<String> {
    let env = dir.join("factories").join(name).join("instance.env");
    let text = std::fs::read_to_string(env).unwrap_or_default();
    let set: BTreeMap<_, _> = settings::env_assignments(&text).into_iter().collect();
    let others = set
        .into_iter()
        .filter(|(k, _)| k.starts_with("TEHAS_") && k.ends_with("_REPO"))
        .map(|(_, v)| v);
    once(std::iter::once(f.repo.clone()).chain(others))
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

/// What the check leaves open, said with what it found.
const NOT_THE_GATEWAY: &str = "this asked the site directly with the app's key: it does not show \
                               that calls get through the gateway";

/// The app's slug in its own facts, held to the shape of one.
fn slug_of(facts: &AppFacts) -> Result<String, Stop> {
    let slug = login_slug(facts.account.login.as_str());
    if !is_app_slug(slug) {
        return Err(failed("the site's answer has no app slug"));
    }
    Ok(slug.to_owned())
}

/// The check of `app` against what the settings name: its login, its
/// permissions, its reach per repository, each asked of a child host of
/// that repository, and one token made. Never the token.
fn check_app<R: Runner>(
    app: &App<R>,
    repos: &[String],
    releases: &[String],
) -> Result<Report, Stop> {
    let mut facts: Option<AppFacts> = None;
    let mut token = None;
    let mut rows = Report::default();
    for repo in repos {
        // Whether a stranger is shown it; one that cannot say is no.
        let shown = || app.on.r.release_site(repo).is_ok_and(|(_, shown)| shown);
        if releases.contains(repo) && shown() {
            rows.lines
                .push(format!("{repo}: ok (public, no installation needed)"));
            continue;
        }
        let (mut port, _) = app.port(repo)?;
        match port.app() {
            Ok(got) => {
                if got.here {
                    rows.lines.push(format!("{repo}: ok"));
                    token.get_or_insert_with(|| (repo, port.mint(Scope::Read).map(|_| ())));
                } else {
                    let link = slug_of(&got).map(|s| install_link(&s).unwrap_or_else(|e| e))?;
                    rows.bad(format!("{repo}: missing — install: {link}"));
                }
                facts.get_or_insert(got);
            }
            // The site does not take the key, or knows no such app: that is
            // the app's own answer, the same for every repository.
            Err(o @ (Outcome::SignedOut | Outcome::NotFound)) if facts.is_none() => {
                return Err(app.unknown(&o));
            }
            Err(o) => rows.bad(format!("{repo}: {}", o.line())),
        }
    }
    let facts = match facts {
        Some(facts) => facts,
        None => app.facts(first(repos)?)?,
    };
    let slug = slug_of(&facts)?;
    let mut report = Report {
        lines: vec![format!("the app: {slug}[bot], ID {}", app.id)],
        problems: rows.problems,
    };
    for (k, want) in permissions() {
        let have = facts.grants.iter().find(|(g, _)| g == k);
        let have = have.map_or("none", |(_, v)| v.as_str());
        if have != *want {
            report.bad(format!(
                "permission {k}: {have}, industry needs {want}; change it on the app's settings page"
            ));
        }
    }
    let more = |g: &&(String, String)| !permissions().iter().any(|(p, _)| *p == g.0);
    report.lines.extend(
        (facts.grants.iter().filter(more))
            .map(|(k, v)| format!("permission {k}: {v}, which industry does not need")),
    );
    report.lines.append(&mut rows.lines);
    match token {
        Some((_, Ok(()))) => report.lines.push("a token of the app: made".to_owned()),
        Some((repo, Err(o))) => {
            report.bad(format!("a token of the app for {repo}: {}", o.line()));
        }
        None => report.bad(format!(
            "the app reaches none of the repositories: install it at {}",
            install_link(&slug).map_err(failed)?
        )),
    }
    report.lines.push(NOT_THE_GATEWAY.to_owned());
    Ok(report)
}

/// The repository whose child host answers what is asked of none of them.
fn first(repos: &[String]) -> Result<&String, Stop> {
    repos
        .first()
        .ok_or_else(|| failed("the settings name no repository for the app to reach"))
}

/// `industry github check`: the app of `[adapter]` and the key in `secrets`
/// (industry's shared layer as text), checked.
pub fn check<R: Runner>(on: &On<R>, secrets: &str) -> Result<Report, Stop> {
    let id = settings::app_id(on.s).map_err(failed)?;
    let key = &|| settings::app_key(secrets);
    let repos = repos(on.s, on.dir, on.settings_url);
    check_app(&App { on, id, key }, &repos, &release_repos(on.s))
}

/// [`check`] of the factory `name`'s own app, for `--factory F` and for each
/// factory with `[adapter] app_id`: its key in `secrets` (the factory's layer
/// as text), and its reach of the factory's repositories alone.
pub fn check_factory<R: Runner>(on: &On<R>, name: &str, secrets: &str) -> Result<Report, Stop> {
    let f = factory_of(on.s, name)?;
    let Some(g) = &f.app else {
        return Err(failed(format!(
            "{name} has no [adapter] app_id in its factory.toml: it acts as the adapter's app of industry"
        )));
    };
    let (id, key) = (g.app_id, &|| settings::factory_app_key(secrets, name));
    let app = App { on, id, key };
    let mut report = check_app(&app, &factory_repos(name, f, on.dir), &[])?;
    report.lines.insert(0, format!("{name}: its own app"));
    // check_app's first line names the app the site knows the key by.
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

fn factory_of<'a>(s: &'a Settings, name: &str) -> Result<&'a settings::Factory, Stop> {
    s.factories
        .get(name)
        .ok_or_else(|| failed(format!("no factory {name} in the settings")))
}

fn say_report(report: &Report, say: &mut impl FnMut(&str)) {
    report.lines.iter().for_each(|l| say(l));
    if !report.ok() {
        say("fix what is above, then run sudo industry github check");
    }
}

/// The lines that name the app in its settings file, unless they are there.
/// init clones the settings with a read-only deploy key, so the owner adds
/// them in a pull request, and since the app's ID is kept nowhere else,
/// nothing acts as the app until the merge reaches the host.
fn say_app_id<R>(
    on: &On<R>,
    factory: Option<&str>,
    (id, slug): (u64, &str),
    say: &mut impl FnMut(&str),
) {
    if factory.is_none() && on.s.github.map(|g| g.app_id) == Some(id) {
        return;
    }
    match factory {
        None => {
            say("add these lines to industry.toml in the settings repository, in a pull request:")
        }
        Some(name) => say(&format!(
            "add these lines to {} in the settings repository, in a pull request:",
            settings::factory_file(name)
        )),
    }
    say("[adapter]");
    say(&format!("app_id = {id}"));
    match factory {
        None => {}
        Some(name) => {
            say(&format!("slug = \"{slug}\""));
            say(&format!(
                "then sudo industry factory create {name}: it acts as an adapter's app of its own, and trusts the adapter's app of industry as its millwright"
            ));
        }
    }
}

/// The command that takes an app a person has.
fn take_it(factory: Option<&str>) -> String {
    let of = factory.map_or_else(String::new, |f| format!(" --factory {f}"));
    format!("sudo industry github setup{of} --existing --app-id N --app-key-file P")
}

/// Where a person who signs in to the workshop at `url` is sent back to: an
/// address on the landing site and one on the chat's, each by the rules the
/// workshop itself builds it with.
fn callbacks(url: &str) -> Vec<String> {
    let chat = settings::dashboard_origin(url, settings::CHAT_NAME);
    std::iter::once(url.to_owned())
        .chain(chat)
        .map(|origin| site::callback(&origin))
        .collect()
}

/// Why the wizard stops where the app's key is stored and no `[adapter]`
/// names it: an earlier run's app waits for the pull request it printed.
pub fn waiting_for_app_id(factory: Option<&str>) -> String {
    let then = factory.map_or_else(
        || {
            "sudo industry init, which restarts the gateway and the loop with the app's key"
                .to_owned()
        },
        |f| format!("sudo industry factory create {f}, which gives its machine the app's key"),
    );
    format!(
        "the app's key is in {} and its settings have no [adapter] app_id: a new app would \
         replace that key. The app it belongs to waits for the pull request that adds [adapter] app_id, \
         which industry github setup printed: merge it, and once it has reached this host run \
         {then}. Or take the app again: {}",
        creds::layer(factory),
        take_it(factory)
    )
}

/// Whether the key of the app `id` leaves the marks that have an init restart
/// the units: for industry's own app, unless the settings name another. An init
/// before the merge would give a gateway that works a key that is not its app's.
fn marks<R>(on: &On<R>, factory: Option<&str>, id: u64) -> bool {
    factory.is_none() && on.s.github.is_none_or(|g| g.app_id == id)
}

/// Starts a new key without an init.
const BY_HAND: &str = "sudo systemctl restart industry-gateway industry-loop";

/// What comes after the key of the app `id` is written: the units that read it
/// start again where the settings name that app, and else once the merge has
/// reached the host. The marks stay after a restart too: one more does no harm.
/// The last line for the person, or what failed with what to run. `replaced`: a
/// key stood before; `marked`: how the marks after the write went.
fn at_work<R: Runner>(
    on: &On<R>,
    factory: Option<&str>,
    (id, replaced): (u64, bool),
    marked: Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let layer = creds::layer(factory);
    handed::at_work(on.r, &layer, say);
    if let Some(name) = factory {
        return Ok(replaced.then(|| {
            format!(
                "a machine that {name} has keeps the app's key it was given: follow \"{GUIDE}\" in \
                 deploy/README.md before the old key is deleted"
            )
        }));
    }
    let marked = marked.map_err(|e| {
        format!("the file that has sudo industry init restart the gateway and the loop could not be made ({e})")
    });
    let merged = "once the merge has reached this host (sudo systemctl start industry-pull)";
    match on.s.github {
        Some(g) if g.app_id == id => {}
        Some(_) => {
            return Ok(Some(format!(
                "the gateway and the loop are not restarted, as the settings name another app: \
                 {merged}, run {BY_HAND}. Until then a restart of them, also one by sudo industry \
                 init, leaves the gateway without its app, and the old app's key must not be deleted"
            )));
        }
        None => {
            let old = if replaced {
                ". Until then do not delete the old app's key"
            } else {
                ""
            };
            return match marked {
                Ok(()) => Ok(Some(format!(
                    "the app's ID is kept nowhere else: {merged}, run sudo industry init, which \
                     restarts the gateway and the loop with the app's key{old}"
                ))),
                Err(e) => Err(format!(
                    "the app's key is written, but {e}: {merged}, run sudo industry init and then \
                     {BY_HAND}{old}"
                )),
            };
        }
    }
    let restarted = creds::restart_readers(on.r, &layer, say).map_err(|why| {
        let run = match &marked {
            Ok(()) => "Run sudo industry init, which restarts the gateway and the loop".to_owned(),
            Err(e) => format!("Run {BY_HAND}, as {e}"),
        };
        format!(
            "{why}. The app's key is written, and a unit may still go by the old one: do not delete \
             the old key yet. {run}"
        )
    })?;
    if let Err(e) = marked {
        say(&format!(
            "{e}: nothing is left to do for it, as no unit goes by the old key"
        ));
    }
    Ok(Some(if restarted.is_empty() {
        "the gateway and the loop are not installed yet: sudo industry init starts them with the \
         app's key"
            .to_owned()
    } else {
        format!(
            "restarted with the app's key as it is now: {}. A factory may hold a copy of the old \
             key: follow \"{GUIDE}\" in deploy/README.md before it is deleted",
            restarted.join(" and ")
        )
    }))
}

/// The wizard: on a host that has its app, the check and nothing more; else
/// make a new app or take an existing one, have its key at work
/// ([`at_work`]), then check it. With `--factory`, the app of that factory's
/// own, with no sign-in callback (sign-in stays on industry's app), its key in
/// the factory's layer.
pub fn setup<R: Runner, P: Prompt>(
    on: &On<R>,
    o: &Options,
    p: &mut P,
    clock: &mut impl Clock,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    let factory = o.factory.as_deref();
    let f = factory.map(|name| factory_of(on.s, name)).transpose()?;
    let secrets = creds::read(on.r, on.l, &creds::layer(factory)).map_err(failed)?;
    let stood = key_in(&secrets, factory).is_ok();
    if stood && o.existing.is_none() {
        let its = f.map(|f| f.app.as_ref().map(|g| g.app_id));
        let id = its.unwrap_or(on.s.github.map(|g| g.app_id));
        let id = id.ok_or_else(|| failed(waiting_for_app_id(factory)))?;
        say(&format!(
            "{} has its app (ID {id} and its key): checking it, making none",
            factory.unwrap_or("this industry")
        ));
        let report = match factory {
            None => check(on, &secrets)?,
            Some(name) => check_factory(on, name, &secrets)?,
        };
        say_report(&report, say);
        return Ok(Done::Checked);
    }
    let existing = match (&o.existing, factory) {
        (None, None) => ask_existing(p)?,
        (existing, _) => existing.clone(),
    };
    let (repos, releases) = match (factory, f) {
        (Some(name), Some(f)) => (factory_repos(name, f, on.dir), Vec::new()),
        _ => (repos(on.s, on.dir, on.settings_url), release_repos(on.s)),
    };
    let repo = first(&repos)?;
    let (done, id, slug, owner) = match existing {
        Some((id, key)) => {
            let slug = take(on, factory, repo, (id, &key), p, say)?;
            (Done::Taken(id), id, slug, owner_of(repo))
        }
        None => {
            let (id, slug, owner) = make(on, factory, repo, o, p, say)?;
            (Done::Made(id), id, slug, owner)
        }
    };
    let marked = if marks(on, factory, id) {
        settings_phase::mark_stale(on.l, true)
    } else {
        Ok(())
    };
    // The last line of all, however the rest ends.
    let last = at_work(on, factory, (id, stood), marked, say);
    // The key is kept: no stop from here on says that nothing was begun.
    let begun = |e: Stop| failed(e.to_string());
    let layer = creds::layer(factory);
    let key = &|| creds::read(on.r, on.l, &layer).and_then(|text| key_in(&text, factory));
    let app = App { on, id, key };
    // Said before the wait: the ID is kept nowhere else, and the wait may end
    // without an installation.
    say_app_id(on, factory, (id, &slug), say);
    // Said here as well as at the end: the wait and the check take their time,
    // and a person may break them off.
    if let Ok(Some(line)) | Err(line) = &last {
        say(line);
    }
    if factory.is_some() || done == Done::Made(id) {
        let which = match factory {
            None => "All repositories, unless you pick them".to_owned(),
            Some(_) => format!("Only select repositories: {}", repos.join(", ")),
        };
        let on_them = install_link(&slug).map_err(failed).and_then(|link| {
            say(&format!("install it on {owner} ({which}): {link}"));
            poll(&app, repo, &slug, clock, say).map_err(begun)
        });
        match on_them {
            Ok(accounts) => accounts
                .iter()
                .for_each(|a| say(&format!("installed on {}", a.as_str()))),
            Err(e) => return ended(Err(e), last, say),
        }
    }
    let end = check_app(&app, &repos, &releases).map_err(begun);
    let end = end.map(|report| {
        say_report(&report, say);
        done
    });
    ended(end, last, say)
}

/// `end`, with the line that [`at_work`] left for the last.
fn ended(
    end: Result<Done, Stop>,
    last: Result<Option<String>, String>,
    say: &mut impl FnMut(&str),
) -> Result<Done, Stop> {
    match (end, last) {
        (Ok(done), Ok(last)) => {
            last.iter().for_each(|line| say(line));
            Ok(done)
        }
        (Ok(_), Err(why)) => Err(failed(why)),
        (Err(stop), Ok(None)) => Err(stop),
        (Err(stop), Ok(Some(last)) | Err(last)) => Err(failed(format!("{stop}\n{last}"))),
    }
}

fn owner_of(repo: &str) -> String {
    repo.split('/').next().unwrap_or_default().to_owned()
}

fn ask<P: Prompt>(p: &mut P, question: &str, default: Option<&str>) -> Result<String, Stop> {
    let answer = p.line(question, default).map_err(Stop::NoOne)?;
    Ok(answer.trim().to_owned())
}

/// Whether the person has an app: its ID and the file of its key.
fn ask_existing<P: Prompt>(p: &mut P) -> Result<Option<(u64, PathBuf)>, Stop> {
    let question = "A new app for the adapter, or one you have? (new/existing)";
    let which = ask(p, question, Some("new")).map_err(|e| {
        Stop::NoOne(format!(
            "industry needs its app: run sudo industry github setup ({e})"
        ))
    })?;
    match which.as_str() {
        "new" => Ok(None),
        "existing" => {
            let id = ask(p, "The app's ID", None)?
                .parse::<u64>()
                .map_err(|_| failed("the app's ID is a number"))?;
            let key = ask(p, "The path of its private key (.pem) on this host", None)?;
            Ok(Some((id, PathBuf::from(key))))
        }
        other => Err(failed(format!("{other:?} is not new or existing"))),
    }
}

/// Take the app of `id` whose key is in `file`: its slug.
fn take<R: Runner, P: Prompt>(
    on: &On<R>,
    factory: Option<&str>,
    repo: &str,
    (id, file): (u64, &Path),
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<String, Stop> {
    let pem =
        std::fs::read_to_string(file).map_err(|e| failed(format!("{}: {e}", file.display())))?;
    let b64 = STANDARD.encode(pem.as_bytes());
    // The key and the ID belong together only if the site says so.
    let key = &|| Ok(b64.clone());
    let slug = slug_of(&App { on, id, key }.facts(repo)?)?;
    let layer = creds::layer(factory);
    let secrets = creds::read(on.r, on.l, &layer).map_err(failed)?;
    let mut typed = SignIn::default();
    if factory.is_none() && on.s.workshop.is_some() {
        typed = SignIn::ask(&secrets, |name| {
            let answer = p.hidden(&format!("{name}, from the app's settings page"));
            if answer.is_err() {
                say(&needs_client(name));
            }
            answer.ok()
        });
    }
    let pairs = [(key_name(factory), b64.as_str())];
    let marks = marks(on, factory, id);
    let lost = "The app's key is written once that has ended: breaking this off leaves it out";
    write_layer(on, factory, (&pairs, marks), &typed, Some(lost), say).map_err(failed)?;
    let whose = factory.map(|f| format!(", for {f}")).unwrap_or_default();
    say(&format!(
        "took the app {slug}[bot], ID {id}{whose}: its key is in {layer}"
    ));
    Ok(slug)
}

/// The names of the app's client, which the workshop's sign-in reads.
pub(crate) const SIGN_IN: [(&str, AppSecret); 2] = [
    (settings::ADAPTER_CLIENT_ID, AppSecret::ClientId),
    (settings::ADAPTER_CLIENT_SECRET, AppSecret::ClientSecret),
];

/// What a person typed of the app's client. Its ID and its secret belong
/// together, so it is good only while the pair is the one that stood when it
/// was asked for. No `Debug`: it holds the secret.
#[derive(Default)]
pub(crate) struct SignIn {
    stood: [Option<String>; 2],
    typed: Vec<(&'static str, String)>,
}

impl SignIn {
    /// The pair in a layer's text, each half under whichever name it has.
    fn pair(text: &str) -> [Option<String>; 2] {
        SIGN_IN.map(|(_, which)| settings::app_secret(text, which))
    }

    /// `ask` for each half that `text` does not have, by the name it is written
    /// under.
    pub(crate) fn ask(text: &str, mut ask: impl FnMut(&'static str) -> Option<String>) -> SignIn {
        let stood = SignIn::pair(text);
        let mut typed = Vec::new();
        for ((name, _), had) in SIGN_IN.iter().zip(&stood) {
            if had.is_none()
                && let Some(value) = ask(name)
            {
                typed.push((*name, value));
            }
        }
        SignIn { stood, typed }
    }

    fn names(&self) -> Vec<&'static str> {
        self.typed.iter().map(|(name, _)| *name).collect()
    }

    /// `text`, what `layer` holds now, with what was typed; or, where the pair
    /// is another one by now, as it is and with why.
    pub(crate) fn written(
        &self,
        text: String,
        layer: &str,
    ) -> Result<(String, Option<String>), String> {
        if !self.typed.is_empty() && SignIn::pair(&text) != self.stood {
            let why = format!(
                "the app's client ID or its secret changed in {layer} since they were asked for, \
                 and the two belong together: what was typed for {} is not written. Set both with \
                 sudo industry secrets set",
                self.names().join(" and ")
            );
            return Ok((text, Some(why)));
        }
        let set =
            |text: String, (name, value): &(&str, String)| creds::set_value(&text, name, value);
        Ok((self.typed.iter().try_fold(text, set)?, None))
    }
}

fn needs_client(name: &str) -> String {
    format!(
        "the workshop's sign-in needs {name}: printf '%s' \"$VALUE\" | sudo industry secrets set {name}"
    )
}

/// Make a new app from the manifest and keep its key: its ID, its slug and
/// its owner.
fn make<R: Runner, P: Prompt>(
    on: &On<R>,
    factory: Option<&str>,
    repo: &str,
    o: &Options,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<(u64, String, String), Stop> {
    can_keep(on, factory)?;
    // The first child: a host that cannot stand one is asked no more.
    let mut port = open(on, repo, &Proof::default())?;
    let owner = match (&o.owner, factory) {
        (Some(owner), _) => owner.trim().to_owned(),
        (None, Some(_)) => owner_of(repo),
        (None, None) => {
            // The first factory's owner by default, else the settings'.
            let first = on.s.factories.values().next().map(|f| f.repo.clone());
            let usual = first.or_else(|| settings_repo(on.settings_url));
            let usual = usual.map(|repo| owner_of(&repo));
            let question = "The account that owns the app (an organisation or a user)";
            ask(p, question, usual.as_deref())?
        }
    };
    let home = owner_page(&owner).map_err(failed)?;
    let name = match (&o.name, factory) {
        (Some(name), _) => name.trim().to_owned(),
        (None, Some(of)) => ask(p, "The app's name", Some(of))?,
        (None, None) => {
            let usual = format!("{}-industry", owner.replace('_', "-"));
            ask(p, "The app's name", Some(&usual))?
        }
    };
    if !is_app_name(&name) {
        return Err(failed(format!(
            "{name:?} is not an app name: at most 34 letters and digits, with single spaces or \
             '-' between them"
        )));
    }
    let question = format!("Is {owner} an organisation? (yes/no)");
    let org = match port.is_group(&Login::new(owner.as_str())) {
        Ok(org) => org,
        // The site takes few questions with no credential, as this one is,
        // and the person knows the answer. That the child serves the app's
        // calls was asked when it was opened.
        Err(o) => {
            say(&format!(
                "the site does not say what {owner} is: {}",
                o.line()
            ));
            loop {
                match ask(p, &question, Some("yes"))?
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "yes" => break true,
                    "no" => break false,
                    // A guess would make the app in the wrong account.
                    _ => say("answer yes or no"),
                }
            }
        }
    };
    // A child serves half an hour and the code lives an hour: none waits.
    drop(port);
    let url = on.s.workshop.as_ref().and_then(|w| w.url.as_deref());
    let back = match (factory, url) {
        (None, Some(url)) => callbacks(url),
        (None, None) => {
            let example = "http://industry.tehas";
            say(&format!(
                "[workshop] url is not set, so the app has no sign-in callback: once it is, add \
                 both on the app's settings page, the landing site's and the chat's (for \
                 {example} they are {})",
                callbacks(example).join(" and ")
            ));
            Vec::new()
        }
        (Some(_), _) => Vec::new(),
    };
    let json = manifest(&name, &owner, &back).map_err(failed)?;
    let action = form_url(&owner, org).map_err(failed)?;
    let state = settings_phase::new_key().map_err(failed)?;
    let file = write_page(&on.l.state("github"), &page(&json, &action, &state)).map_err(failed)?;
    say(&format!(
        "open this link in a browser signed in to the site as an owner of {owner}, \
         check the permissions and press the button that creates the app:"
    ));
    say(&data_link(&json, &action, &state));
    say(&format!(
        "a browser that refuses the link opens the page {} instead: it is on this host, \
         so copy it to the machine your browser runs on first",
        file.display()
    ));
    let made = trade(on, factory, repo, (&home, &state), p, say);
    // Traded or refused, the page has done its work and its state is spent.
    if let Err(e) = remove_page(&file) {
        say(&e);
    }
    let (id, slug) = keep(on, factory, (&owner, org), made?, say)?;
    Ok((id, slug, owner))
}

/// The code the owner pastes back, traded for the app. All that can refuse
/// is asked again before the code is spent.
fn trade<R: Runner, P: Prompt>(
    on: &On<R>,
    factory: Option<&str>,
    repo: &str,
    (home, state): (&str, &str),
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<AppMade, Stop> {
    say(&format!(
        "the site then sends you to {home}?code=...; \
         paste that address or the code (it lasts an hour)"
    ));
    let pasted = ask(p, "The address the site sent you to, or its code", None)?;
    // An address must carry this run's state; the bare code is taken as it is.
    let address = pasted.contains('?') || pasted.contains("://");
    if address && query_value(&pasted, "state") != Some(state) {
        return Err(failed(
            "the address does not carry this run's state: open the link this run printed and \
             paste the whole address the site sends you to, or the code alone",
        ));
    }
    let code = code_of(&pasted).ok_or_else(|| failed("no code in what was pasted"))?;
    let unspent = |e: Stop| failed(format!("{e}; {UNSPENT}"));
    can_keep(on, factory).map_err(unspent)?;
    let mut port = open(on, repo, &Proof::default()).map_err(unspent)?;
    port.app_made(&SetupCode::new(&code)).map_err(|o| {
        let next = match &o {
            Outcome::Unavailable { sent: Sent::No, .. } => UNSPENT.to_owned(),
            _ => format!(
                "the code may be spent. Where the app stands among the owner's apps, make it a new \
                 private key on its page and run {}; else run this command again",
                take_it(factory)
            ),
        };
        failed(format!("the app from the code: {}; {next}", o.line()))
    })
}

/// Keep the key of the app just made (the base64 of its `.pem`) in one
/// write, in the shared layer with its client ID and secret: its ID and its
/// slug. The answer ends here, and after it no one holds the key but the
/// layer. The site gives the key no second time, so whatever fails names the
/// app that stands and where its key is made anew, never the key.
fn keep<R: Runner>(
    on: &On<R>,
    factory: Option<&str>,
    (owner, org): (&str, bool),
    made: AppMade,
    say: &mut impl FnMut(&str),
) -> Result<(u64, String), Stop> {
    let (app, login) = (made.app.clone(), made.login.as_str().to_owned());
    let lost = |why: &str| {
        let page = address(owner, |reach, owner| {
            pages::app_page(reach, owner, &login, org)
        })
        .unwrap_or_else(|_| "its settings page".to_owned());
        failed(format!(
            "the app {login:?}, ID {app:?}, was made and its key is not kept: {why}. The site \
             gives a key once: make the app a new private key at {page}, then run {} with that \
             ID and that key",
            take_it(factory)
        ))
    };
    if !is_app_slug(&login) {
        return Err(lost("the site's answer has no app slug"));
    }
    let id = app
        .parse::<u64>()
        .map_err(|_| lost("the site's answer has no app ID"))?;
    let key = STANDARD.encode(made.key.expose().as_bytes());
    let mut pairs = vec![(key_name(factory), key.as_str())];
    match &made.client {
        _ if factory.is_some() => {}
        None => SIGN_IN.iter().for_each(|(n, _)| say(&needs_client(n))),
        Some(client) => pairs.extend([
            (settings::ADAPTER_CLIENT_ID, client.id.as_str()),
            (settings::ADAPTER_CLIENT_SECRET, client.secret.expose()),
        ]),
    }
    let marks = marks(on, factory, id);
    let goes = "The site gives the new app's key once, and it is not kept yet: breaking this off \
                loses it";
    write_layer(
        on,
        factory,
        (&pairs, marks),
        &SignIn::default(),
        Some(goes),
        say,
    )
    .map_err(|e| lost(&e))?;
    let whose = factory.map(|f| format!(", for {f}")).unwrap_or_default();
    say(&format!("made the app {login}[bot], ID {id}{whose}"));
    Ok((id, login))
}
