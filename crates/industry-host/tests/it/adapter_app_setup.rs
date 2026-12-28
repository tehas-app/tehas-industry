//! `industry github setup | check`: the manifest, the browser hand-off, the
//! conversion into the credstore, the wait for the installation, and the
//! reach of every repository the settings name. The site is tehas's fake
//! world behind the credential port, where a child host stands on a host;
//! what that child is (its pin, its account) is provision's, with its laws.

use crate::common;
use crate::host_settings::facts;

use std::collections::HashMap;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use common::Script;
use industry_host::{
    Clock, GithubDone as Done, GithubOptions as Options, GithubReport as Report,
    GithubStop as Stop, Never, NoAnswer, On, Prompt, code_of, data_link, factory_repos, form_url,
    manifest,
};
use provision::Output;
use provision::create::Runner;
use provision::layout::{Answers, Layout};
use provision::releases::Proof;
use provision::releases::Unanswered;
use sha2::Digest;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AppFacts, AppMade, Client, CredentialHolder, Credentials, Got, Login, Minted, Outcome, Passing,
    Reports, Scope, Secret, Sent, SetupCode, SignInCode, SignedIn, Site, WebLink,
};

/// A key made for the tests alone, the one testing keeps for the whole tree.
const KEY: &str = include_str!("../../../testing/fixtures/test-app-key.pem");
const NOW: u64 = 1_793_000_000;
const SECRET: &str = "0123abcdsecretvalue4567";
const CLIENT: &str = "Iv23liClientId";
const SLUG: &str = "example-org-industry";
/// The setup code the fake site handed out.
const CODE: &str = "abc123";
const LAYER: &str = "industry.env";
const URL: &str = "git@github.com:example-org/settings.git";
const GRANTS: [(&str, &str); 7] = [
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap()
}

/// What the site knows, shared by every port opened on it, and what it was
/// asked.
struct Net {
    /// The world the setup code is spent in.
    maker: World,
    slug: Mutex<String>,
    grants: Mutex<Vec<(String, String)>>,
    /// What a repository's `app` call is refused with.
    faults: Mutex<HashMap<String, Outcome>>,
    /// What the owner question and the conversion are refused with.
    group: Mutex<Option<Outcome>>,
    traded: Mutex<Option<Outcome>>,
    /// Repositories the app is not installed on.
    missing: Mutex<Vec<String>>,
    /// How many `app` calls come before the app is installed anywhere.
    pending: Mutex<usize>,
    /// How many more questions with no credential the site takes: each `app`
    /// call has one, and the owner question is one.
    anonymous: Mutex<usize>,
    /// What the site refuses the ones after those with.
    limited: Mutex<Outcome>,
    /// Each call: its word, its repository, and the app the call's proof
    /// names where one was signed.
    asked: Mutex<Vec<(&'static str, String, Option<String>)>>,
}

/// One child host's port, for one repository.
struct Door {
    net: Arc<Net>,
    repo: String,
    proof: Proof,
}

impl Door {
    fn saw(&self, word: &'static str) {
        let claims = self.proof.assertion().map(|t| {
            let part = t.secret.expose().split('.').nth(1).unwrap().to_owned();
            let bytes = URL_SAFE_NO_PAD.decode(part).unwrap();
            let claims: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            claims["iss"].as_str().unwrap().to_owned()
        });
        let row = (word, self.repo.clone(), claims);
        lock(&self.net.asked).push(row);
    }

    /// One question with no credential, where the site still takes one.
    fn anonymous(&self) -> Got<()> {
        let mut left = lock(&self.net.anonymous);
        *left = left
            .checked_sub(1)
            .ok_or_else(|| lock(&self.net.limited).clone())?;
        Ok(())
    }

    /// The repository's world as the site has it now.
    fn site(&self) -> FakeSite {
        let grants = lock(&self.net.grants);
        let grants: Vec<(&str, &str)> = grants.iter().map(|(p, l)| (&**p, &**l)).collect();
        let mut world = World::new()
            .named(&self.repo)
            .organisation("example-org")
            .with_app(&format!("{}[bot]", lock(&self.net.slug)), &grants);
        if *lock(&self.net.pending) == 0 && !lock(&self.net.missing).contains(&self.repo) {
            world = world.install(&self.repo, "77");
        }
        FakeSite::new(&world)
    }
}

impl Reports for Door {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        Ok(Vec::new())
    }
}

impl Credentials for Door {
    fn app(&mut self) -> Got<AppFacts> {
        self.saw("app");
        if let Some(o) = lock(&self.net.faults).get(&self.repo) {
            return Err(o.clone());
        }
        self.anonymous()?;
        let facts = self.site().app();
        let mut pending = lock(&self.net.pending);
        *pending = pending.saturating_sub(1);
        facts
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.saw("group");
        self.anonymous()?;
        match &*lock(&self.net.group) {
            Some(o) => Err(o.clone()),
            None => self.site().is_group(name),
        }
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        assert_eq!(scope, Scope::Read, "the check's token reads alone");
        self.saw("mint");
        self.site().mint(scope)
    }

    fn signed_in(&mut self, _: &SignInCode, _: &WebLink) -> Got<SignedIn> {
        panic!("no one signs in here")
    }

    /// The fake's answer, a code once, with a key that signs in it.
    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.saw("made");
        if let Some(o) = &*lock(&self.net.traded) {
            return Err(o.clone());
        }
        FakeSite::new(&self.net.maker).app_made(code)?;
        let slug = Login::new(lock(&self.net.slug).as_str());
        let mut made = AppMade::new("9".to_owned(), slug, Secret::new(KEY));
        made.client = Some(Client::new(CLIENT.to_owned(), Secret::new(SECRET)));
        Ok(made)
    }
}

/// The host's commands and its ports. The credstore keeps what is encrypted
/// into it; a command a rule's text is in answers with that rule's status.
struct Fake {
    net: Arc<Net>,
    stored: Mutex<HashMap<String, String>>,
    rules: Mutex<Vec<(String, i32)>>,
    calls: Mutex<Vec<(String, String)>>,
    /// Why no child host opens, when none does.
    closed: Mutex<Option<String>>,
    /// The ports are the real ones of this layout, not the fake site's.
    real: bool,
    /// The ports are those of a true child of these files, which is given no
    /// address to reach: nothing it is asked leaves the machine.
    shut: Option<industry_host::adapter::Pin>,
    shown: Vec<String>,
    /// systemd has no unit file of any unit.
    no_units: bool,
}

impl Default for Fake {
    fn default() -> Fake {
        let own = |(p, l): (&str, &str)| (p.to_owned(), l.to_owned());
        Fake {
            net: Arc::new(Net {
                maker: World::new().with_setup_code(CODE),
                slug: Mutex::new(SLUG.to_owned()),
                grants: Mutex::new(GRANTS.map(own).to_vec()),
                faults: Mutex::default(),
                group: Mutex::default(),
                traded: Mutex::default(),
                missing: Mutex::default(),
                pending: Mutex::default(),
                anonymous: Mutex::new(usize::MAX),
                limited: Mutex::new(Outcome::Forbidden),
                asked: Mutex::default(),
            }),
            stored: Mutex::default(),
            rules: Mutex::default(),
            calls: Mutex::default(),
            closed: Mutex::default(),
            real: false,
            shut: None,
            shown: Vec::new(),
            no_units: false,
        }
    }
}

impl Fake {
    /// A host whose `layer` holds `text`.
    fn holding(layer: &str, text: &str) -> Fake {
        let r = Fake::default();
        r.store(layer, text);
        r
    }

    fn store(&self, layer: &str, text: &str) {
        let mut stored = lock(&self.stored);
        stored.insert(layer.to_owned(), text.to_owned());
    }

    /// The value `name` has in `layer`.
    fn kept(&self, layer: &str, name: &str) -> Option<String> {
        let stored = lock(&self.stored);
        settings::envfile::value_of(stored.get(layer)?, name)
    }

    /// A line with `text` in it fails.
    fn fail(&self, text: &str) {
        lock(&self.rules).push((text.to_owned(), 1));
    }

    /// How many layers were written, the probe of one left out.
    fn writes(&self) -> usize {
        let calls = lock(&self.calls);
        let write = |l: &&(String, String)| {
            l.0.starts_with("systemd-creds encrypt") && !l.0.contains(".probe")
        };
        calls.iter().filter(write).count()
    }

    /// The repositories the site was asked `word` of, in order.
    fn asked(&self, word: &str) -> Vec<String> {
        let asked = lock(&self.net.asked);
        let of = asked.iter().filter(|(w, _, _)| *w == word);
        of.map(|(_, repo, _)| repo.clone()).collect()
    }

    /// Nothing of the site was asked and nothing was written.
    fn untouched(&self) {
        assert_eq!(*lock(&self.net.asked), [], "the site is not asked");
        assert_eq!(self.writes(), 0, "nothing is written");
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

    fn ask_env(&self, p: &str, args: &[String], _: &[(String, String)]) -> io::Result<Output> {
        self.input(p, args, b"")
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        let stdin = String::from_utf8_lossy(stdin).into_owned();
        lock(&self.calls).push((line.clone(), stdin.clone()));
        let rules = lock(&self.rules);
        let rule = rules.iter().find(|(text, _)| line.contains(text.as_str()));
        let mut status = rule.map_or(0, |(_, status)| *status);
        let file = |i: usize| args[i].rsplit('/').next().unwrap().to_owned();
        let mut stdout = Vec::new();
        match (program, args[0].as_str()) {
            ("systemd-creds", "encrypt") if status == 0 => self.store(&file(3), &stdin),
            ("systemd-creds", "decrypt") => match lock(&self.stored).get(&file(1)) {
                Some(text) => stdout = text.clone().into_bytes(),
                None => status = 1,
            },
            ("systemctl", "show") if self.no_units => stdout = b"not-found\n".to_vec(),
            ("systemctl", "try-restart") if self.no_units => status = 1,
            ("test", "-e") if !lock(&self.stored).contains_key(&file(1)) => status = 1,
            ("rm", "-f") => drop(lock(&self.stored).remove(&file(2))),
            ("mv", "-f") if status == 0 => {
                let text = lock(&self.stored).remove(&file(3)).unwrap();
                self.store(&file(4), &text);
            }
            _ => {}
        }
        Ok(Output {
            status: Some(status),
            stdout,
            stderr: if status == 0 { "" } else { "it failed" }.to_owned(),
            stderr_bytes: 0,
        })
    }

    fn app_port(
        &self,
        l: &Layout,
        repo: &str,
        proof: &Proof,
    ) -> Result<Box<dyn Credentials>, String> {
        if self.real {
            return provision::releases::child_credentials(l, repo, proof);
        }
        if let Some(pin) = &self.shut {
            return shut_port(l, pin, repo, Arc::new(proof.clone()));
        }
        match &*lock(&self.closed) {
            Some(why) => Err(why.clone()),
            None => Ok(Box::new(Door {
                net: self.net.clone(),
                repo: repo.to_owned(),
                proof: proof.clone(),
            })),
        }
    }

    fn release_site(&self, repo: &str) -> Result<(Arc<dyn Site>, bool), Unanswered> {
        let site = FakeSite::new(&World::new().named(repo));
        Ok((Arc::new(site), self.shown.iter().any(|s| s == repo)))
    }
}

/// The App's calls over a true child of the files `pin` names, which is given
/// no address.
fn shut_port(
    l: &Layout,
    pin: &industry_host::adapter::Pin,
    repo: &str,
    holder: Arc<dyn CredentialHolder>,
) -> Result<Box<dyn Credentials>, String> {
    provision::releases::child_credentials_of(l, pin, repo, holder, |_, _| {
        Ok(tehas_adapter_api::direct::direct(Vec::new(), None))
    })
}

/// A proof, and how often a child asked for its assertion.
#[derive(Default)]
struct Counted {
    proof: Proof,
    asked: Mutex<usize>,
}

impl CredentialHolder for Counted {
    fn assertion(&self) -> Option<tehas_ports::Token> {
        *lock(&self.asked) += 1;
        self.proof.assertion()
    }

    fn client(&self) -> Option<Client> {
        panic!("no one signs in here")
    }
}

/// The settings phase is a host's: the fake answers the machine port's
/// lines too.
impl industry_host::HostRunner for Fake {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        provision::over_runner(self)
    }
}

/// A clock that moves only when it sleeps, and what happens meanwhile, told
/// the seconds since the start.
struct Ticks<'a> {
    now: u64,
    slept: Vec<Duration>,
    meanwhile: Box<dyn Fn(u64) + 'a>,
}

impl Clock for Ticks<'_> {
    fn now(&mut self) -> u64 {
        self.now
    }

    fn sleep(&mut self, d: Duration) {
        self.now += d.as_secs();
        self.slept.push(d);
        (self.meanwhile)(self.now - NOW);
    }
}

fn ticks<'a>() -> Ticks<'a> {
    Ticks {
        now: NOW,
        slept: Vec::new(),
        meanwhile: Box::new(|_| {}),
    }
}

/// A host whose settings checkout is the example.
fn host() -> (testing::TestDir, Layout) {
    let root = testing::TestDir::new("industry-github");
    let l = Layout::under(&root);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    testing::copy_example(&example, &l.settings(), settings::adapter_cert_set);
    (root, l)
}

const NAMED: &str = "\n[adapter]\napp_id = 123456\n";

/// The same host before its settings name an app.
fn new_host() -> (testing::TestDir, Layout) {
    let (root, l) = host();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains(NAMED));
    std::fs::write(&toml, text.replace(NAMED, "\n")).unwrap();
    (root, l)
}

/// `text` at the end of the example factory's `file`.
fn append(l: &Layout, file: &str, text: &str) {
    let at = l.settings().join("factories/acme-web").join(file);
    let old = std::fs::read_to_string(&at).unwrap();
    std::fs::write(&at, old + text).unwrap();
}

fn answers() -> Answers {
    Answers {
        settings_url: URL.to_owned(),
        settings_dir: None,
        names: None,
    }
}

fn b64(s: &str) -> String {
    STANDARD.encode(s)
}

fn holds_key(name: &str) -> String {
    format!("{name}={}\n", b64(KEY))
}

/// `with` on the host `l`, its settings loaded.
fn on<T>(r: &Fake, l: &Layout, with: impl FnOnce(&On<Fake>) -> T) -> T {
    let loaded = industry_host::load(l, &l.settings()).unwrap();
    with(&On {
        r,
        l,
        s: &loaded.settings,
        dir: &l.settings(),
        settings_url: URL,
    })
}

/// The setup with `p` to answer and `clock` to wait by, and what it said:
/// never a secret, not in its end either, nor on a command line.
fn setup_by(
    r: &Fake,
    l: &Layout,
    o: &Options,
    p: &mut impl Prompt,
    clock: &mut Ticks,
) -> (Result<Done, Stop>, String) {
    let mut said = Vec::new();
    let done = on(r, l, |on| {
        industry_host::adapter_app_setup(on, o, p, clock, &mut |m| said.push(m.to_owned()))
    });
    let said = said.join("\n");
    let lines: Vec<String> = lock(&r.calls).iter().map(|(l, _)| l.clone()).collect();
    for text in [&said, &format!("{done:?}"), &lines.join("\n")] {
        for bad in ["BEGIN", SECRET, &b64(KEY)] {
            assert!(!text.contains(bad), "{text}");
        }
    }
    (done, said)
}

/// The setup with `then` told each line as it is said.
fn setup_and(
    r: &Fake,
    l: &Layout,
    o: &Options,
    p: &mut impl Prompt,
    then: impl Fn(&str),
) -> (Result<Done, Stop>, Vec<String>) {
    let mut said = Vec::new();
    let done = on(r, l, |on| {
        industry_host::adapter_app_setup(on, o, p, &mut ticks(), &mut |m| {
            then(m);
            said.push(m.to_owned());
        })
    });
    (done, said)
}

fn setup(r: &Fake, l: &Layout, o: &Options, p: &mut impl Prompt) -> (Result<Done, Stop>, String) {
    setup_by(r, l, o, p, &mut ticks())
}

/// A person who makes a new app with every default, then pastes `pasted`.
fn pastes(pasted: &str) -> Script {
    let mut p = Script::default();
    p.lines.extend(["new", "", "", pasted].map(str::to_owned));
    p
}

/// A person, and what happens on the host right before they answer the
/// question that starts with `at`.
struct Meanwhile<'a> {
    person: Script,
    at: &'static str,
    then: Box<dyn Fn() + 'a>,
}

impl Prompt for Meanwhile<'_> {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, NoAnswer> {
        if question.starts_with(self.at) {
            (self.then)();
        }
        self.person.line(question, default)
    }

    fn hidden(&mut self, question: &str) -> Result<String, NoAnswer> {
        if question.starts_with(self.at) {
            (self.then)();
        }
        self.person.hidden(question)
    }

    fn wait(&mut self, message: &str) -> Result<(), NoAnswer> {
        self.person.wait(message)
    }
}

/// The end of a new app's setup on a new host whose person pastes `pasted`.
fn new_app_with(r: &Fake, l: &Layout, pasted: &str) -> Stop {
    setup(r, l, &Options::default(), &mut pastes(pasted))
        .0
        .unwrap_err()
}

fn page_at(l: &Layout) -> PathBuf {
    l.state("github").join("new-app.html")
}

fn decoded(said: &str) -> String {
    let link = said
        .lines()
        .find_map(|l| l.strip_prefix("data:text/html;base64,"))
        .expect("the link");
    String::from_utf8(STANDARD.decode(link).unwrap()).unwrap()
}

#[test]
fn manifest_matches_tehas_permissions() {
    let callback = "https://chat.example.org/auth/callback";
    let m = manifest("acme-industry", "acme", &[callback.to_owned()]).unwrap();
    let m: serde_json::Value = serde_json::from_str(&m).unwrap();
    assert_eq!(m["name"], "acme-industry");
    assert_eq!(m["url"], "https://github.com/acme");
    assert_eq!(m["redirect_url"], "https://github.com/acme");
    assert_eq!(m["hook_attributes"]["active"], false);
    assert_eq!(m["default_events"], serde_json::json!([]));
    assert_eq!(m["public"], false);
    assert_eq!(m["callback_urls"], serde_json::json!([callback]));
    let want: serde_json::Map<String, serde_json::Value> = GRANTS
        .into_iter()
        .map(|(k, v)| (k.to_owned(), serde_json::json!(v)))
        .collect();
    assert_eq!(m["default_permissions"], serde_json::Value::Object(want));
    assert!(m["default_permissions"].get("workflows").is_none());
    let none = manifest("a", "acme", &[]).unwrap();
    let none: serde_json::Value = serde_json::from_str(&none).unwrap();
    assert_eq!(none["callback_urls"], serde_json::json!([]));
}

#[test]
fn org_and_user_form_urls() {
    assert_eq!(
        form_url("acme", true).unwrap(),
        "https://github.com/organizations/acme/settings/apps/new"
    );
    assert_eq!(
        form_url("acme", false).unwrap(),
        "https://github.com/settings/apps/new"
    );
    // A name that is no account's goes into no address.
    for bad in ["", "a/b", "a?b", "-a", "_a", "a.b", "a b"] {
        assert!(form_url(bad, true).is_err(), "{bad:?}");
        assert!(manifest("a", bad, &[]).is_err(), "{bad:?}");
    }
    // A managed user owns an app too.
    assert!(form_url("person-1_acme", false).is_ok());
    let theirs = manifest("a", "person-1_acme", &[]).unwrap();
    assert!(
        theirs.contains("https://github.com/person-1_acme"),
        "{theirs}"
    );
}

#[test]
fn data_link_posts_on_load() {
    let json = manifest("acme-industry", "acme", &[]).unwrap();
    let html = decoded(&data_link(
        &json,
        "https://github.com/settings/apps/new",
        "st4te",
    ));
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
    let html = industry_host::page(odd, odd, odd);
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
    for none in ["https://x?state=s", "a b", "", "a;b", &"a".repeat(101)] {
        assert_eq!(code_of(none), None, "{none:?}");
    }
}

#[test]
fn conversion_stores_three_secrets_never_prints_them() {
    let (_root, l) = new_host();
    let r = Fake::default();
    let (done, _) = setup(&r, &l, &Options::default(), &mut pastes(CODE));
    assert_eq!(done, Ok(Done::Made(9)));
    // The code goes to the site once, with no word of who the app is.
    let asked = lock(&r.net.asked);
    let made: Vec<_> = asked.iter().filter(|(w, _, _)| *w == "made").collect();
    assert_eq!(made, [&("made", "example-org/acme-web".to_owned(), None)]);
    let kept = |name| r.kept(LAYER, name);
    assert_eq!(kept(settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(kept(settings::ADAPTER_CLIENT_ID).as_deref(), Some(CLIENT));
    assert_eq!(
        kept(settings::ADAPTER_CLIENT_SECRET).as_deref(),
        Some(SECRET)
    );
    // The ID is no secret: it goes into [adapter] app_id by a pull request.
    assert_eq!(kept("INDUSTRY_ADAPTER_APP_ID"), None);
    assert_eq!(r.writes(), 1, "one write");
    let code = |(line, _): &(String, String)| line.contains(CODE);
    assert!(!lock(&r.calls).iter().any(code), "no command has the code");
}

#[test]
fn poll_finds_installation() {
    let (_root, l) = new_host();
    let r = Fake::default();
    *lock(&r.net.pending) = 2;
    let mut clock = ticks();
    let mut p = pastes(CODE);
    let (done, said) = setup_by(&r, &l, &Options::default(), &mut p, &mut clock);
    assert_eq!(done, Ok(Done::Made(9)));
    assert_eq!(clock.slept, vec![Duration::from_secs(20); 2]);
    assert!(said.contains("installed on example-org"), "{said}");
    // Each ask is signed as the new app.
    let asked = lock(&r.net.asked);
    let mut apps = asked.iter().filter(|(w, _, _)| *w == "app");
    assert!(apps.all(|(_, _, who)| who.as_deref() == Some("9")));
}

#[test]
fn poll_gives_up_after_ten_minutes() {
    let (_root, l) = new_host();
    let r = Fake::default();
    *lock(&r.net.pending) = usize::MAX;
    let mut clock = ticks();
    let mut p = pastes(CODE);
    let (done, said) = setup_by(&r, &l, &Options::default(), &mut p, &mut clock);
    let e = done.unwrap_err().to_string();
    let link = "https://github.com/apps/example-org-industry/installations/new";
    assert!(e.contains(link), "{e}");
    // Every 20 seconds for ten minutes, asked first and once more at the end.
    assert_eq!(clock.slept, vec![Duration::from_secs(20); 30]);
    assert_eq!(r.asked("app").len(), 31);
    let end = format!(
        "the app is not installed after ten minutes: install it at {link}, then, once the lines \
         above are merged, run sudo industry github check\nthe app's ID is kept nowhere else: \
         once the merge has reached this host (sudo systemctl start industry-pull), run sudo \
         industry init, which restarts the gateway and the loop with the app's key"
    );
    assert_eq!(e, end);
    let waits = "waiting for the installation (at most ten minutes)";
    assert_eq!(said.matches(waits).count(), 1, "{said}");
    // The ID is kept nowhere else: the person has it, whatever the wait ends
    // with.
    let (before, _) = said.split_once("waiting for the installation").unwrap();
    assert!(before.contains("[adapter]\napp_id = 9\n"), "{said}");
}

/// A setup whose app is installed `at` seconds into the wait, and what else
/// happens as the seconds pass: its end and what it said.
fn installed_at(r: &Fake, at: u64, and: impl Fn(u64)) -> (Result<Done, Stop>, String) {
    let (_root, l) = new_host();
    *lock(&r.net.pending) = usize::MAX;
    let mut clock = Ticks {
        meanwhile: Box::new(|passed| {
            and(passed);
            if passed >= at {
                *lock(&r.net.pending) = 0;
            }
        }),
        ..ticks()
    };
    let mut p = pastes(CODE);
    setup_by(r, &l, &Options::default(), &mut p, &mut clock)
}

/// The site takes 60 questions an hour with no credential from one address.
/// A person who needs nine of the ten minutes is waited for within them, and
/// the check after the wait has its own left.
#[test]
fn the_whole_wait_and_the_check_stay_within_sixty_questions() {
    let r = Fake::default();
    *lock(&r.net.anonymous) = 60;
    let (done, said) = installed_at(&r, 540, |_| {});
    assert_eq!(done, Ok(Done::Made(9)), "{said}");
    assert!(said.contains("a token of the app: made"), "{said}");
}

/// A limit that others on the host's address used up is waited out, by each
/// word the site's refusal comes back as, and the end of a wait that met
/// nothing else says it. A key the site does not take ends it at once.
#[test]
fn a_limit_met_in_the_wait_does_not_end_it() {
    let passing = [
        Outcome::Unread(tehas_ports::Unread::Malformed),
        Outcome::Forbidden,
        Outcome::Spent {
            pool: tehas_ports::Pool::Calls,
            until: tehas_ports::At::new(0),
        },
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        },
    ];
    for o in passing {
        let r = Fake::default();
        *lock(&r.net.anonymous) = 3;
        *lock(&r.net.limited) = o.clone();
        let freed = |passed| {
            if passed >= 300 {
                *lock(&r.net.anonymous) = 60;
            }
        };
        let (done, said) = installed_at(&r, 300, freed);
        assert_eq!(done, Ok(Done::Made(9)), "{o:?}: {said}");
        // Never freed, the wait lasts its time and says what it met.
        let r = Fake::default();
        *lock(&r.net.anonymous) = 3;
        *lock(&r.net.limited) = o.clone();
        let (done, _) = installed_at(&r, u64::MAX, |_| {});
        let e = done.unwrap_err().to_string();
        assert!(
            e.contains("after ten minutes") && e.contains(o.line()),
            "{e}"
        );
    }
    let r = Fake::default();
    let repo = "example-org/acme-web".to_owned();
    lock(&r.net.faults).insert(repo, Outcome::SignedOut);
    let (done, _) = installed_at(&r, 0, |_| {});
    let e = done.unwrap_err().to_string();
    assert!(e.contains(Outcome::SignedOut.line()), "{e}");
    assert_eq!(r.asked("app").len(), 1);
}

/// `industry github check` of the example, with other-org/releases added
/// (any TEHAS_*_REPO serves), as `with` sets the site up.
fn check_after(r: &Fake, with: impl FnOnce(&Net)) -> Result<Report, Stop> {
    let (_root, l) = host();
    append(
        &l,
        "instance.env",
        "TEHAS_RELEASE_REPO=other-org/releases\n",
    );
    with(&r.net);
    let secrets = holds_key(settings::GITHUB_APP_KEY);
    on(r, &l, |on| industry_host::github_check(on, &secrets))
}

#[test]
fn check_lists_missing_repos_with_link() {
    let r = Fake::default();
    let missing = |net: &Net| lock(&net.missing).push("other-org/releases".to_owned());
    let report = check_after(&r, missing).unwrap();
    let lines = report.lines.join("\n");
    for line in [
        "the app: example-org-industry[bot], ID 123456",
        "example-org/acme-web: ok",
        "example-org/settings: ok",
        "tehas-app/tehas-factory: ok",
        "other-org/releases: missing — install: https://github.com/apps/example-org-industry/installations/new",
        "a token of the app: made",
    ] {
        assert!(report.lines.iter().any(|l| l == line), "{line}: {lines}");
    }
    // Industry's releases need no credential (#1824): its repository is
    // never asked for.
    assert!(!lines.contains("tehas-app/tehas-industry"), "{lines}");
    assert!(!report.ok());
    assert!(!lines.contains("fake-read"), "never the token: {lines}");
    // What it did not ask is said too.
    let last = report.lines.last().unwrap();
    assert!(last.contains("through the gateway"), "{lines}");
    assert_eq!(r.asked("mint"), ["example-org/acme-web"], "one mint");
    // Each call is signed as the app the settings name.
    let asked = lock(&r.net.asked);
    let own = |(_, _, who): &(_, _, Option<String>)| who.as_deref() == Some("123456");
    assert!(asked.iter().all(own), "{asked:?}");
}

#[test]
fn check_lists_a_public_release_repository_as_needing_no_installation() {
    // A stranger sees tehas-app/tehas-factory, and the app is not installed
    // there: it must not be asked.
    let r = Fake {
        shown: vec!["tehas-app/tehas-factory".to_owned()],
        ..Fake::default()
    };
    let factory = "tehas-app/tehas-factory".to_owned();
    let report = check_after(&r, |net| lock(&net.missing).push(factory.clone())).unwrap();
    let lines = report.lines.join("\n");
    let public = "tehas-app/tehas-factory: ok (public, no installation needed)";
    assert!(lines.contains(public), "{lines}");
    assert!(!r.asked("app").contains(&factory));
    assert!(!lines.contains("tehas-app/tehas-industry"), "{lines}");
    assert!(report.ok(), "{lines}");
}

/// Each settings remote of `urls` adds the repositories `want` to the ones the
/// app must reach with no settings remote at all.
fn adds(urls: &[&str], want: &[&str]) {
    let (_root, l) = host();
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let repos = |url| industry_host::github_repos(&loaded.settings, &l.settings(), url);
    let without = repos("");
    for url in urls {
        let mut got = repos(url);
        got.retain(|r| !without.contains(r));
        assert_eq!(got, want, "{url:?}");
    }
}

#[test]
fn repos_takes_the_settings_repository_from_the_ssh_github_com_forms() {
    let taken = [
        "ssh://git@ssh.github.com:443/example-org/settings.git",
        "ssh://git@ssh.github.com/example-org/settings.git",
    ];
    adds(&taken, &["example-org/settings"]);
    let not = [
        "https://ssh.github.com.evil.example/example-org/settings.git",
        "ssh://git@ssh.github.com:22/example-org/settings.git",
        "ssh://git@ssh.github.com:4434/example-org/settings.git",
    ];
    adds(&not, &[]);
}

/// A factory's repositories are read from its instance.env as the shell
/// reads it: a line of a here document that looks like a `TEHAS_*_REPO`
/// adds no repository for the app to reach, and a line that sets two adds
/// both.
#[test]
fn factory_repos_reads_instance_env_as_the_shell_does() {
    let (_root, l) = host();
    let env = "TEHAS_REVIEW_REPO=acme/review TEHAS_RELEASE_REPO=acme/release\n\
               cat >/dev/null <<EOF\nTEHAS_BACKLOG_REPO=evil/backlog\nEOF\n";
    append(&l, "instance.env", env);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let (name, f) = loaded.settings.factories.iter().next().unwrap();
    assert_eq!(
        factory_repos(name, f, &l.settings()),
        ["example-org/acme-web", "acme/release", "acme/review"]
    );
}

#[test]
fn repos_takes_the_settings_repository_from_every_github_remote_form() {
    let taken = [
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
    ];
    adds(&taken, &["example-org/settings"]);
    // The case is kept as written, and one `.git` is stripped, not two.
    let cased = ["https://github.com/Example-Org/Settings"];
    adds(&cased, &["Example-Org/Settings"]);
    let twice = ["https://github.com/example-org/settings.git.git"];
    adds(&twice, &["example-org/settings.git"]);
    let not = [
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
    ];
    adds(&not, &[]);
}

/// The settings remote is read as it was given: a remote with whitespace
/// around it names no repository here, where the workshop's readers trim it.
#[test]
fn repos_takes_no_settings_repository_from_a_padded_remote_today() {
    let padded = [
        " https://github.com/example-org/settings.git",
        "https://github.com/example-org/settings.git ",
        "https://github.com/example-org/settings.git\n",
        "git@github.com:example-org/settings.git\n",
    ];
    adds(&padded, &[]);
}

/// The example's settings with a `[[skills]]` repository and Obeya, an
/// annex, run beside the workshop on a pool with a model server.
fn with_skills_and_an_annex(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    assert!(text.contains("\nservers = []\n"));
    let server = "\nservers = [{ url = \"https://models.example.org/v1\", \
                  token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }]\n";
    let mut text = text.replace("\nservers = []\n", server);
    text.push_str(
        "\n[[skills]]\nrepo = \"acme/skills\"\nref = \"v1.0.0\"\n\
         \n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nannexes = [\"obeya\"]\n\
         \n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
         \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    std::fs::write(dir.join("factories/acme-web/millwright.env"), "").unwrap();
}

/// `industry github setup` and `industry github check` reach the factories'
/// repositories and the settings repository, and leave out a `[[skills]]`
/// repository and an annex's (tehas-app/tehas-industry#2930): the app is
/// neither asked about them nor told to be installed there.
#[test]
fn setup_and_check_leave_the_skills_and_the_annex_repositories_out() {
    let (_root, l) = host();
    with_skills_and_an_annex(&l);
    let loaded = industry_host::load(&l, &l.settings()).unwrap();
    let s = &loaded.settings;
    assert_eq!(s.skills.len(), 1, "the skills repository is read");
    assert!(s.obeya_on(), "the annex is read");
    let annex = settings::view::annex::OBEYA.repo;
    let out = ["acme/skills", annex];
    let repos = industry_host::github_repos(s, &l.settings(), URL);
    for want in ["example-org/acme-web", "example-org/settings"] {
        assert!(repos.iter().any(|r| r == want), "{want}: {repos:?}");
    }
    for repo in out {
        assert!(!repos.iter().any(|r| r == repo), "{repo}: {repos:?}");
    }

    let r = Fake::default();
    let secrets = holds_key(settings::GITHUB_APP_KEY);
    let report = on(&r, &l, |on| industry_host::github_check(on, &secrets)).unwrap();
    let lines = report.lines.join("\n");
    for line in ["example-org/acme-web: ok", "example-org/settings: ok"] {
        assert!(report.lines.iter().any(|l| l == line), "{line}: {lines}");
    }
    for repo in out {
        assert!(!lines.contains(repo), "the check names {repo}: {lines}");
        assert!(!r.asked("app").iter().any(|a| a == repo), "{repo}");
    }

    let r = Fake::holding(LAYER, &holds_key(settings::GITHUB_APP_KEY));
    let mut p = Script::default();
    let (done, said) = setup(&r, &l, &Options::default(), &mut p);
    assert_eq!(done, Ok(Done::Checked));
    for line in ["example-org/acme-web: ok", "example-org/settings: ok"] {
        assert!(said.contains(line), "{line}: {said}");
    }
    for repo in out {
        assert!(!said.contains(repo), "the setup names {repo}: {said}");
        assert!(!r.asked("app").iter().any(|a| a == repo), "{repo}");
    }
}

/// The check's line for other-org/releases when its `app` call is refused
/// with `fault`, and how many problems the report counts.
fn check_line_for(fault: Option<Outcome>) -> (String, usize) {
    let report = check_after(&Fake::default(), |net| {
        let repo = "other-org/releases".to_owned();
        lock(&net.faults).extend(fault.map(|o| (repo, o)));
    })
    .unwrap();
    let of = |l: &&String| l.starts_with("other-org/releases");
    let mine: Vec<&String> = report.lines.iter().filter(of).collect();
    assert_eq!(mine.len(), 1, "{:?}", report.lines);
    (mine[0].clone(), report.problems)
}

#[test]
fn check_says_each_answer_on_an_installation_in_the_words_it_said() {
    // Any refusal or failure: the reason, in the port's own words.
    for fault in [
        Outcome::SignedOut,
        Outcome::Forbidden,
        Outcome::NotFound,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        },
    ] {
        let want = format!("other-org/releases: {}", fault.line());
        assert_eq!(check_line_for(Some(fault)), (want, 1));
    }
    assert_eq!(
        check_line_for(None),
        ("other-org/releases: ok".to_owned(), 0)
    );
}

#[test]
fn rerun_on_configured_host_does_not_create() {
    let (_root, l) = host();
    let r = Fake::holding(LAYER, &holds_key(settings::GITHUB_APP_KEY));
    lock(&r.net.grants).clear();
    let mut p = Script::default();
    let (done, said) = setup(&r, &l, &Options::default(), &mut p);
    assert_eq!(done, Ok(Done::Checked));
    assert!(p.asked.is_empty() && p.asked_hidden.is_empty());
    assert_eq!(r.asked("made").len() + r.writes(), 0, "nothing made");
    assert!(!page_at(&l).exists());
    assert!(said.contains("example-org/settings: ok"), "{said}");
    let lost = "permission contents: none, industry needs write";
    assert!(said.contains(lost), "{said}");
}

#[test]
fn setup_makes_a_new_app_end_to_end() {
    let (_root, l) = new_host();
    let r = Fake::default();
    let (done, all) = setup(&r, &l, &Options::default(), &mut pastes(CODE));
    assert_eq!(done, Ok(Done::Made(9)));
    let html = decoded(&all);
    let form = "https://github.com/organizations/example-org/settings/apps/new?state=";
    assert!(html.contains(form), "{html}");
    let page = page_at(&l);
    assert!(all.contains(&page.display().to_string()), "{all}");
    assert!(all.contains("on this host"), "{all}");
    assert!(!page.exists(), "the page is gone once the code is traded");
    for line in [
        "made the app example-org-industry[bot], ID 9",
        "https://github.com/apps/example-org-industry/installations/new",
        "[adapter]\napp_id = 9\nthe app's ID is kept nowhere else",
    ] {
        assert!(all.contains(line), "{line}: {all}");
    }
}

/// The settings of `l` with a workshop that a browser reaches at `url`.
fn workshop_at(l: &Layout, url: &str) {
    let toml = l.settings().join("industry.toml");
    let old = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    let workshop = format!(
        "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"{url}\"\n"
    );
    std::fs::write(&toml, old + &workshop).unwrap();
    std::fs::write(
        l.settings().join("factories/acme-web/millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
}

/// The addresses a new app's manifest registers for the sign-in, as the page
/// in `said` hands them to the site.
fn registered(said: &str) -> Vec<String> {
    let html = decoded(said).replace("&quot;", "\"");
    let (_, rest) = html.split_once("\"callback_urls\":[").expect("the list");
    let (list, _) = rest.split_once(']').unwrap();
    serde_json::from_str(&format!("[{list}]")).unwrap()
}

/// A person signs in on the landing site and on the chat's, each with an
/// address of its own, and a workshop stands on https or on plain http.
#[test]
fn a_new_app_registers_the_sign_in_of_both_sites() {
    for (url, both) in [
        (
            "https://industry.example.org:8443",
            [
                "https://industry.example.org:8443/auth/callback",
                "https://chat.example.org:8443/auth/callback",
            ],
        ),
        (
            "http://industry.tehas",
            [
                "http://industry.tehas/auth/callback",
                "http://chat.tehas/auth/callback",
            ],
        ),
    ] {
        let (_root, l) = new_host();
        workshop_at(&l, url);
        let (done, said) = setup(&Fake::default(), &l, &Options::default(), &mut pastes(CODE));
        assert_eq!(done, Ok(Done::Made(9)));
        assert_eq!(registered(&said), both, "{url}");
        assert!(!said.contains("[workshop] url is not set"), "{said}");
    }
}

/// Before the workshop has an address the person adds both later, so the
/// note names both, for a workshop on plain http too.
#[test]
fn a_new_app_before_the_workshops_url_is_told_both_callbacks() {
    let (_root, l) = new_host();
    let (_, said) = setup(&Fake::default(), &l, &Options::default(), &mut pastes(CODE));
    assert_eq!(registered(&said), [""; 0]);
    let note = said
        .lines()
        .find(|l| l.starts_with("[workshop] url is not set"))
        .expect("the note");
    for part in [
        "http://industry.tehas/auth/callback",
        "http://chat.tehas/auth/callback",
    ] {
        assert!(note.contains(part), "{part}: {note}");
    }
}

/// Sign-in stays on industry's app where the workshop has its address too.
#[test]
fn a_factorys_own_app_registers_no_callback() {
    let (_root, l) = host();
    workshop_at(&l, "https://industry.example.org");
    let (done, said) = setup(
        &Fake::default(),
        &l,
        &factory_options(),
        &mut names_and_pastes(),
    );
    assert_eq!(done, Ok(Done::Made(9)));
    assert_eq!(registered(&said), [""; 0]);
}

/// A pasted address that does not carry this run's state trades no code.
fn needs_the_state(query: &str) {
    let (_root, l) = new_host();
    let r = Fake::default();
    let url = format!("https://github.com/example-org?code=abc123{query}");
    let e = new_app_with(&r, &l, &url).to_string();
    assert!(e.contains("state"), "{e}");
    assert_eq!(r.asked("made").len(), 0);
}

#[test]
fn a_pasted_url_with_another_state_is_refused() {
    needs_the_state("&state=not-ours");
}

#[test]
fn a_pasted_url_without_a_state_is_refused() {
    needs_the_state("");
}

/// A second run before the `[adapter]` pull request is merged finds the key
/// the first run stored and makes no other app: it says what it waits for.
#[test]
fn a_rerun_after_make_without_github_waits_for_the_pull_request() {
    let (_root, l) = new_host();
    let r = Fake::default();
    let first = setup(&r, &l, &Options::default(), &mut pastes(CODE)).0;
    assert_eq!(first, Ok(Done::Made(9)));
    lock(&r.net.asked).clear();
    lock(&r.calls).clear();
    let mut p = Script::default();
    let (done, _) = setup(&r, &l, &Options::default(), &mut p);
    let waits = industry_host::waiting_for_app_id(None);
    assert!(waits.contains("[adapter] app_id"), "{waits}");
    assert!(waits.contains("--existing --app-id"), "{waits}");
    let then = "once it has reached this host run sudo industry init, which restarts the gateway \
                and the loop with the app's key.";
    assert!(waits.contains(then), "{waits}");
    assert_eq!(done, Err(Stop::Failed(waits)));
    assert!(p.asked.is_empty(), "{:?}", p.asked);
    r.untouched();
}

/// The key of a factory's own app goes to its machine, which init does not do.
#[test]
fn a_factory_s_app_that_waits_for_its_pull_request_names_the_create() {
    let waits = industry_host::waiting_for_app_id(Some("acme-web"));
    let then = "once it has reached this host run sudo industry factory create acme-web, which \
                gives its machine the app's key.";
    assert!(waits.contains(then), "{waits}");
    assert!(!waits.contains("industry init"), "{waits}");
}

#[test]
fn a_key_without_an_app_id_refuses_a_new_app() {
    for name in [settings::ADAPTER_APP_KEY, settings::GITHUB_APP_KEY] {
        let (_root, l) = new_host();
        let r = Fake::holding(LAYER, &holds_key(name));
        let e = new_app_with(&r, &l, CODE).to_string();
        assert!(e.contains("--existing --app-id"), "{e}");
        r.untouched();
        assert!(!page_at(&l).exists());
    }
}

#[test]
fn a_planted_symlink_for_the_page_is_refused() {
    let (root, l) = new_host();
    let target = root.join("elsewhere");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(l.state("x").parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, l.state("github")).unwrap();
    let e = new_app_with(&Fake::default(), &l, CODE).to_string();
    assert!(e.contains("symbolic link"), "{e}");
    assert!(!target.join("new-app.html").exists());
    // A link where the page goes is refused too, its target left alone.
    std::fs::remove_file(l.state("github")).unwrap();
    std::fs::create_dir_all(l.state("github")).unwrap();
    let victim = root.join("victim");
    std::fs::write(&victim, "keep").unwrap();
    std::os::unix::fs::symlink(&victim, page_at(&l)).unwrap();
    let _ = new_app_with(&Fake::default(), &l, "https://x?state=no&code=abc123");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
}

/// The options that take the app of 5452597, and the file of its key.
fn taking(root: &testing::TestDir) -> Options {
    let key = root.join("key.pem");
    std::fs::write(&key, KEY).unwrap();
    Options {
        existing: Some((5452597, key)),
        ..Options::default()
    }
}

#[test]
fn setup_takes_an_existing_app() {
    let (root, l) = new_host();
    let r = Fake::default();
    let (done, all) = setup(&r, &l, &taking(&root), &mut Never);
    assert_eq!(done, Ok(Done::Taken(5452597)));
    assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(r.kept(LAYER, "INDUSTRY_ADAPTER_APP_ID"), None);
    assert!(all.contains("[adapter]\napp_id = 5452597"), "{all}");
    assert_eq!(r.asked("made").len(), 0);
    // A key the site does not take as that app's is not kept.
    let r = Fake::default();
    let first = "example-org/acme-web".to_owned();
    lock(&r.net.faults).insert(first, Outcome::SignedOut);
    let (done, _) = setup(&r, &l, &taking(&root), &mut Never);
    assert!(matches!(done, Err(Stop::Failed(_))), "{done:?}");
    assert_eq!(r.writes(), 0);
}

/// The options that give the app the example's settings name a new key.
fn replacing(root: &testing::TestDir) -> Options {
    let mut o = taking(root);
    o.existing.as_mut().unwrap().0 = 123456;
    o
}

/// A host whose layer holds that app's key of before.
fn with_an_old_key() -> Fake {
    Fake::holding(LAYER, &format!("{}=b2xk\n", settings::ADAPTER_APP_KEY))
}

/// The units restarted on `r`, in order.
fn restarted(r: &Fake) -> Vec<String> {
    let calls = lock(&r.calls);
    let units = calls
        .iter()
        .filter_map(|(line, _)| line.strip_prefix("systemctl try-restart "));
    units.map(str::to_owned).collect()
}

/// Whether the gateway's mark and the loop's stand.
fn marked(l: &Layout) -> [bool; 2] {
    [l.gateway_stale(), l.loop_stale()].map(|mark| mark.exists())
}

const READERS: [&str; 2] = ["industry-gateway.service", "industry-loop.service"];

#[test]
fn a_replaced_key_restarts_the_units_that_read_it_and_says_so() {
    let (root, l) = host();
    let r = with_an_old_key();
    let (done, all) = setup(&r, &l, &replacing(&root), &mut Never);
    assert_eq!(done, Ok(Done::Taken(123456)));
    assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(restarted(&r), READERS, "{all}");
    let line = "restarted with the app's key as it is now: industry-gateway.service and \
                industry-loop.service. A factory may hold a copy of the old key";
    assert!(all.contains(line), "{all}");
    let calls = lock(&r.calls);
    let at = |text: &str| calls.iter().position(|(line, _)| line.contains(text));
    assert!(
        at("mv -f") < at("try-restart"),
        "restarted before the write"
    );
    assert!(at("industry-factory-create-*").is_some(), "{calls:?}");
}

/// The check of the app is said all the same, and the mark has the next init
/// restart the units.
#[test]
fn a_restart_that_fails_after_the_key_is_written_leaves_the_marks_and_keeps_the_old_key() {
    for unit in READERS {
        let (root, l) = host();
        let r = with_an_old_key();
        r.fail(&format!("try-restart {unit}"));
        let (done, all) = setup(&r, &l, &replacing(&root), &mut Never);
        let why = done.expect_err("the restart failed").to_string();
        assert!(why.contains(&format!("{unit} did not restart")), "{why}");
        assert!(why.contains("do not delete the old key yet"), "{why}");
        assert!(why.contains("Run sudo industry init"), "{why}");
        assert!(!all.contains("restarted with the app's key"), "{all}");
        assert_eq!(marked(&l), [true, true], "after {unit}");
        assert!(!r.asked("app").is_empty(), "the app is checked");
    }
}

/// The command ends between the write and the restart: right after the write,
/// and right before the restart where an init took the marks from before the
/// write.
#[test]
fn a_kill_between_the_write_and_the_restart_leaves_the_marks() {
    let (root, l) = host();
    let o = replacing(&root);
    for (dies_at, taken) in [
        ("INDUSTRY_ADAPTER_APP_KEY: written", false),
        ("whether a create or an upgrade", true),
    ] {
        let r = with_an_old_key();
        r.fail("list-units");
        let ends = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            on(&r, &l, |on| {
                let say = &mut |m: &str| {
                    if taken && m.starts_with("to read it: ") {
                        std::fs::remove_file(l.gateway_stale()).unwrap();
                        std::fs::remove_file(l.loop_stale()).unwrap();
                    }
                    assert!(!m.starts_with(dies_at), "killed");
                };
                industry_host::adapter_app_setup(on, &o, &mut Never, &mut ticks(), say)
            })
        }));
        assert!(ends.is_err(), "it was not killed");
        assert_eq!(restarted(&r), [""; 0]);
        assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
        assert_eq!(marked(&l), [true, true], "the first marks taken: {taken}");
        let _ = std::fs::remove_file(l.gateway_stale());
        let _ = std::fs::remove_file(l.loop_stale());
    }
}

/// The settings name another app: its gateway works, so no init before the merge
/// restarts it with the new app's key.
#[test]
fn the_key_of_another_app_than_the_settings_name_leaves_no_mark() {
    let (root, l, h) = crate::host_init::ready();
    let init = || industry_host::init::run(&h, &l, None, Some(answers()), &mut Never, &mut |_| {});
    init().unwrap();
    let r = with_an_old_key();
    let (done, said) = setup_and(&r, &l, &taking(&root), &mut Never, |_| {
        assert_eq!(marked(&l), [false, false], "a mark while it runs");
    });
    assert_eq!(done, Ok(Done::Taken(5452597)));
    assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(restarted(&r), [""; 0], "{said:?}");
    let last = said.last().unwrap();
    for part in [
        "the settings name another app",
        "run sudo systemctl restart industry-gateway industry-loop",
        "the old app's key must not be deleted",
    ] {
        assert!(last.contains(part), "{last}");
    }
    assert!(
        !said.join("\n").contains("acts as the app once"),
        "{said:?}"
    );
    crate::host_init::restarts(&h);
    init().unwrap();
    assert_eq!(
        crate::host_init::restarts(&h),
        (0, 0),
        "init before the merge"
    );
}

/// The settings name no app: nothing restarts, and the marks are for the init
/// after the merge. The old app is spoken of where there can be one.
#[test]
fn the_key_of_the_first_app_waits_for_the_init_after_the_merge() {
    for (r, old) in [(Fake::default(), false), (with_an_old_key(), true)] {
        let (root, l) = new_host();
        let (done, said) = setup_and(&r, &l, &taking(&root), &mut Never, |_| {});
        assert_eq!(done, Ok(Done::Taken(5452597)));
        assert_eq!(restarted(&r), [""; 0], "{said:?}");
        assert_eq!(marked(&l), [true, true]);
        let last = said.last().unwrap();
        let line = "run sudo industry init, which restarts the gateway and the loop";
        assert!(last.contains(line), "{last}");
        assert_eq!(last.contains("delete the old app's key"), old, "{last}");
    }
}

/// `mark` cannot be made: a folder stands in its place.
fn in_the_way(mark: &Path) {
    let _ = std::fs::remove_file(mark);
    std::fs::create_dir_all(mark).unwrap();
}

const NO_MARK: &str = "the file that has sudo industry init restart the gateway and the loop \
                       could not be made (";

/// The site gives a new app's key once: it is written though no mark can be,
/// and the last words name the reason and the way without one, also where the
/// app is never installed.
#[test]
fn a_mark_that_cannot_be_made_does_not_cost_the_key() {
    for pending in [0, usize::MAX] {
        let (_root, l) = new_host();
        in_the_way(&l.gateway_stale());
        let r = Fake::default();
        *lock(&r.net.pending) = pending;
        let (done, _) = setup(&r, &l, &Options::default(), &mut pastes(CODE));
        assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
        let why = done.expect_err("no mark").to_string();
        let last = why.lines().last().unwrap();
        assert!(last.contains(NO_MARK), "{why}");
        let run = "run sudo industry init and then sudo systemctl restart industry-gateway";
        assert!(last.contains(run), "{why}");
        assert_eq!(why.contains("not installed after ten minutes"), pending > 0);
    }
}

/// The marks after the write fail alone. Where the units restarted, that is said
/// and is no fault; where one did not, the way out needs no mark.
#[test]
fn a_mark_that_fails_after_the_write_is_said() {
    for restarts in [true, false] {
        let (root, l) = host();
        let r = with_an_old_key();
        if !restarts {
            r.fail("try-restart industry-loop.service");
        }
        let (done, said) = setup_and(&r, &l, &replacing(&root), &mut Never, |m| {
            if m.starts_with("to read it: ") {
                in_the_way(&l.loop_stale());
            }
        });
        let all = said.join("\n");
        if restarts {
            assert_eq!(done, Ok(Done::Taken(123456)));
            let line = said.iter().find(|m| m.starts_with(NO_MARK));
            let line = line.unwrap_or_else(|| panic!("the mark is not spoken of: {all}"));
            assert!(line.contains("nothing is left to do for it"), "{line}");
            assert!(said.last().unwrap().starts_with("restarted with"), "{all}");
        } else {
            let why = done.expect_err("the loop did not restart").to_string();
            assert!(why.contains(NO_MARK), "{why}");
            assert!(
                why.contains("Run sudo systemctl restart industry-gateway"),
                "{why}"
            );
            assert!(!why.contains("Run sudo industry init"), "{why}");
        }
    }
}

/// The check of the app fails after a restart that failed: both are told, and
/// what to do about the units comes last.
#[test]
fn a_restart_that_failed_is_told_after_a_check_that_failed() {
    let (root, l) = host();
    let r = with_an_old_key();
    r.fail("try-restart industry-gateway.service");
    let (done, _) = setup_and(&r, &l, &replacing(&root), &mut Never, |m| {
        if m.starts_with("took the app") {
            r.fail("systemd-creds decrypt");
        }
    });
    let why = done.unwrap_err().to_string();
    let told: Vec<&str> = why.lines().collect();
    assert!(told.len() > 1, "the check is not told: {why}");
    let last = told.last().unwrap();
    assert!(
        last.contains("industry-gateway.service did not restart"),
        "{why}"
    );
    assert!(last.contains("do not delete the old key yet"), "{why}");
}

/// A person may break the check off, so what the units need is said before it
/// begins: the restart after the merge for another app than the settings name,
/// and the reason where a unit of this one did not restart.
#[test]
fn what_the_units_need_is_said_before_the_check() {
    let took: fn(&testing::TestDir) -> Options = taking;
    for (options, needs) in [
        (
            took,
            "run sudo systemctl restart industry-gateway industry-loop",
        ),
        (replacing, "industry-gateway.service did not restart"),
    ] {
        let (root, l) = host();
        let r = with_an_old_key();
        r.fail("try-restart industry-gateway.service");
        let (_, said) = setup_and(&r, &l, &options(&root), &mut Never, |_| {});
        let check = said.iter().position(|m| m.starts_with("the app: "));
        let before = said[..check.expect("the check's report")].join("\n");
        assert!(
            before.contains(needs),
            "not said before the check: {before}"
        );
    }
}

#[test]
fn units_that_are_not_installed_are_not_said_to_be_restarted() {
    let (root, l) = host();
    let r = Fake {
        no_units: true,
        ..Fake::default()
    };
    let (done, said) = setup_and(&r, &l, &replacing(&root), &mut Never, |_| {});
    assert_eq!(done, Ok(Done::Taken(123456)));
    assert!(!said.join("\n").contains("restarted with"), "{said:?}");
    let last = said.last().unwrap();
    assert!(
        last.contains("sudo industry init starts them with the app's key"),
        "{last}"
    );
}

/// No unit of the host reads a factory's own layer: its machine has a copy.
#[test]
fn a_factorys_replaced_key_restarts_nothing_and_says_where_the_old_one_is() {
    let (root, l) = host();
    own_app(&l);
    let layer = "acme-web.env";
    let r = Fake::holding(layer, &format!("{}=b2xk\n", settings::FACTORY_APP_KEY));
    let o = Options {
        factory: Some("acme-web".to_owned()),
        ..taking(&root)
    };
    let (done, all) = setup(&r, &l, &o, &mut Never);
    assert_eq!(done, Ok(Done::Taken(5452597)));
    assert_eq!(restarted(&r), [""; 0]);
    assert_eq!(marked(&l), [false, false]);
    let line = "a machine that acme-web has keeps the app's key it was given";
    assert!(all.contains(line), "{all}");
}

/// What a person types of the app's client while the pair changes in the layer
/// is not written; the app's key is. A line of the layer that may be a value is
/// not shown.
#[test]
fn an_existing_apps_client_is_written_as_a_pair_or_not_at_all() {
    let (id, secret) = (settings::ADAPTER_CLIENT_ID, settings::ADAPTER_CLIENT_SECRET);
    let (root, l) = new_host();
    workshop_at(&l, "https://industry.example.org");
    let r = Fake::holding(LAYER, "bWFkZXVwMQ==\nbWFkZXVwMg=two words\n");
    let mut person = Script::default();
    person
        .hidden
        .extend(["typed-id", "typed"].map(str::to_owned));
    let mut p = Meanwhile {
        person,
        at: secret,
        then: Box::new(|| r.store(LAYER, &format!("bWFkZXVwMQ==\n{id}=theirs\n"))),
    };
    let (done, said) = setup(&r, &l, &taking(&root), &mut p);
    assert_eq!(done, Ok(Done::Taken(5452597)));
    assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(r.kept(LAYER, secret), None, "{said}");
    assert_eq!(r.kept(LAYER, id).as_deref(), Some("theirs"));
    let line = format!("what was typed for {id} and {secret} is not written");
    assert!(said.contains(&line), "{said}");
    let asked: Vec<String> = lock(&r.calls).iter().map(|(l, _)| l.clone()).collect();
    assert!(!format!("{said}\n{asked:?}").contains("bWFkZXVw"), "{said}");
}

/// The layer is another change's for minutes while an app is made: the setup
/// says each minute for whom it waits and what goes when it is broken off, and
/// then writes the key, its ID and its secret beside what that change wrote.
#[test]
fn a_made_apps_key_waits_for_the_layer_without_an_end() {
    let (_root, l) = new_host();
    let r = Fake::default();
    let at = l
        .names_lock()
        .with_file_name(format!("industry-secrets-{LAYER}.lock"));
    let held = std::cell::RefCell::new(None);
    let mut p = Meanwhile {
        person: pastes(CODE),
        at: "The address",
        then: Box::new(|| {
            held.replace(Some(files::Lock::new().take_as(&at, "industry").unwrap()));
        }),
    };
    let mut waits = Vec::new();
    let (done, waited) = files::paused(|| {
        on(&r, &l, |on| {
            let say = &mut |m: &str| {
                if m.starts_with("waiting for the change") {
                    waits.push(m.to_owned());
                }
                if waits.len() == 4 && held.borrow().is_some() {
                    r.store(LAYER, "OTHER=o\n");
                    held.take();
                }
            };
            let clock = &mut ticks();
            industry_host::adapter_app_setup(on, &Options::default(), &mut p, clock, say)
        })
    });
    assert_eq!(done, Ok(Done::Made(9)));
    let line = format!(
        "waiting for the change at work on {LAYER}: industry, process {}. The site gives the new \
         app's key once, and it is not kept yet: breaking this off loses it",
        std::process::id()
    );
    assert_eq!(waits, vec![line; 4]);
    assert_eq!(waited, Duration::from_secs(180));
    let kept = |name| r.kept(LAYER, name);
    assert_eq!(
        kept("OTHER").as_deref(),
        Some("o"),
        "the other change is lost"
    );
    assert_eq!(kept(settings::ADAPTER_APP_KEY), Some(b64(KEY)));
    assert_eq!(kept(settings::ADAPTER_CLIENT_ID).as_deref(), Some(CLIENT));
    assert_eq!(
        kept(settings::ADAPTER_CLIENT_SECRET).as_deref(),
        Some(SECRET)
    );
}

/// The key of an app that is taken waits as long, and says what a break leaves
/// out.
#[test]
fn a_taken_apps_key_waits_for_the_layer_without_an_end() {
    let (root, l) = new_host();
    let r = Fake::default();
    let at = l
        .names_lock()
        .with_file_name(format!("industry-secrets-{LAYER}.lock"));
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let mut held = Some(files::Lock::new().take_as(&at, "industry").unwrap());
    let mut waits = 0;
    let (done, _) = files::paused(|| {
        on(&r, &l, |on| {
            let say = &mut |m: &str| {
                let end = "The app's key is written once that has ended: breaking this off leaves \
                           it out";
                waits += usize::from(m.starts_with("waiting for the change") && m.ends_with(end));
                if waits == 4 {
                    held.take();
                }
            };
            industry_host::adapter_app_setup(on, &taking(&root), &mut Never, &mut ticks(), say)
        })
    });
    assert_eq!((done, waits), (Ok(Done::Taken(5452597)), 4));
    assert_eq!(r.kept(LAYER, settings::ADAPTER_APP_KEY), Some(b64(KEY)));
}

/// A lock that this host cannot give is found out before the code is spent.
#[test]
fn a_layer_that_cannot_be_locked_stops_before_the_code_is_spent() {
    let (_root, l) = new_host();
    let r = Fake::default();
    let at = l
        .names_lock()
        .with_file_name(format!("industry-secrets-{LAYER}.lock"));
    let done = meanwhile(&r, &l, CODE, || {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&at);
        std::os::unix::fs::symlink("elsewhere", &at).unwrap();
    });
    let why = done.unwrap_err().to_string();
    assert!(
        why.contains("industry-secrets-industry.env.lock: not a file"),
        "{why}"
    );
    assert!(
        why.contains("the code was not sent, so it is not spent"),
        "{why}"
    );
    assert_eq!(r.asked("made").len(), 0);
}

/// A host with no bridge yet.
fn init_host() -> common::Host {
    let h = common::Host::default();
    h.port().with_bridge(None);
    h
}

/// init's settings phase on `h`, and what it said.
fn phase<R: industry_host::HostRunner>(
    h: &R,
    l: &Layout,
    p: &mut impl Prompt,
) -> (Result<industry_host::Needs, String>, Vec<String>) {
    let mut said = Vec::new();
    let needs = industry_host::settings_phase_run(h, l, &answers(), &facts(), p, &mut |m| {
        said.push(m.to_owned())
    });
    (needs, said)
}

#[test]
fn init_runs_the_wizard_when_github_is_absent() {
    let (_root, l) = new_host();
    let mut p = Script::default();
    let needs = phase(&init_host(), &l, &mut p).0.unwrap();
    let asks = |q: &String| q.contains("A new app");
    assert!(p.asked.iter().any(asks), "it asked: {:?}", p.asked);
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
    let (needs, said) = phase(&init_host(), &l, &mut Never);
    let needs = needs.unwrap();
    assert!(needs.github && !needs.app_key, "still to run: {needs:?}");
    let told = |l: &String| l.contains("run sudo industry github setup");
    assert!(said.iter().any(told), "{said:#?}");
}

/// The settings phase's wizard reads the repositories the app must reach
/// from root's copy of the settings, never from the checkout the industry
/// user can change while it runs (#2357).
#[test]
fn the_settings_phase_reads_the_secrets_wizards_repositories_from_roots_copy() {
    let (root, l) = new_host();
    let r = Fake::default();
    // No bridge yet: the phase makes it.
    r.fail("network show incusbr0");
    // The industry user writes the checkout while root's command runs.
    let planted = "TEHAS_RELEASE_REPO=other-org/planted\n";
    let mut p = Meanwhile {
        person: Script::default(),
        at: "A new app",
        then: Box::new(|| append(&l, "instance.env", planted)),
    };
    let key = taking(&root).existing.unwrap().1.display().to_string();
    p.person
        .lines
        .extend(["existing".to_owned(), "5452597".to_owned(), key]);
    let (_, said) = phase(&r, &l, &mut p);
    let all = said.join("\n");
    assert!(all.contains("took the app example-org-industry"), "{all}");
    assert_eq!(restarted(&r), [""; 0], "init's own setup restarts nothing");
    assert_eq!(marked(&l), [true, true], "for the init after the merge");
    assert!(
        !all.contains("other-org/planted"),
        "the checkout was read after the copy: {all}"
    );
}

/// Once the wizard has stored the app's key, init waits for the pull request
/// that adds `[adapter]`, whatever a 1.0 secret beside the key says: the ID
/// is kept nowhere else, so nothing acts as the app before it.
#[test]
fn init_with_the_key_and_without_github_waits_for_the_pull_request() {
    let (_root, l) = new_host();
    let h = init_host();
    let key = holds_key(settings::GITHUB_APP_KEY);
    let layer = format!("INDUSTRY_GITHUB_APP_ID=9\n{key}");
    h.answer("systemd-creds decrypt", 0, &layer);
    let mut p = Script::default();
    let (needs, said) = phase(&h, &l, &mut p);
    let needs = needs.unwrap();
    assert!(needs.github && needs.app_key, "{needs:?}");
    let again = |q: &String| q.contains("A new app");
    assert!(!p.asked.iter().any(again), "no second app: {:?}", p.asked);
    let waits = |s: &String| s.contains("industry.toml has no [adapter] app_id yet");
    assert!(said.iter().any(waits), "{said:#?}");
}

#[test]
fn init_with_github_asks_only_the_app_key() {
    let (_root, l) = host();
    let needs = phase(&init_host(), &l, &mut Never).0.unwrap();
    assert_eq!(needs.secrets, [settings::ADAPTER_APP_KEY]);
    assert!(!needs.github);
}

#[test]
fn init_refuses_a_user_token() {
    let (_root, l) = host();
    let h = init_host();
    h.answer("systemd-creds decrypt", 0, "GH_TOKEN=ghp_x\n");
    let e = phase(&h, &l, &mut Never).0.unwrap_err();
    assert!(e.contains("GH_TOKEN is refused"), "{e}");
    assert!(!h.ran("systemd-creds encrypt"), "nothing is written");
}

#[test]
fn converted_debug_leaves_out_the_secrets() {
    let mut made = AppMade::new("1".into(), Login::new("a"), Secret::new(KEY));
    made.client = Some(Client::new(CLIENT.into(), Secret::new(SECRET)));
    let d = format!("{made:?}");
    assert!(!d.contains("BEGIN") && !d.contains(SECRET), "{d}");
}

/// The example's factory, with an app of its own.
fn own_app(l: &Layout) {
    let own = "\n[adapter]\napp_id = 9\nslug = \"acme-web-app\"\n";
    append(l, "factory.toml", own);
}

fn factory_options() -> Options {
    Options {
        factory: Some("acme-web".to_owned()),
        ..Options::default()
    }
}

/// A person who takes the factory app's default name, then pastes the code.
fn names_and_pastes() -> Script {
    let mut p = Script::default();
    p.lines.extend([String::new(), CODE.to_owned()]);
    p
}

#[test]
fn setup_makes_a_factory_app_with_its_key_in_the_factorys_layer() {
    let (_root, l) = host();
    let r = Fake::default();
    let (done, all) = setup(&r, &l, &factory_options(), &mut names_and_pastes());
    assert_eq!(done, Ok(Done::Made(9)));
    // The manifest has no sign-in callback: sign-in stays on industry's app.
    let html = decoded(&all);
    assert!(html.contains("&quot;callback_urls&quot;:[]"), "{html}");
    assert!(html.contains("acme-web"), "named for the factory: {html}");
    assert_eq!(
        r.kept("acme-web.env", settings::FACTORY_APP_KEY),
        Some(b64(KEY))
    );
    assert_eq!(r.kept("acme-web.env", settings::ADAPTER_CLIENT_ID), None);
    assert!(
        !lock(&r.stored).contains_key(LAYER),
        "industry's layer untouched"
    );
    // Only the factory's repositories are checked.
    for part in [
        "factories/acme-web/factory.toml",
        "[adapter]\napp_id = 9\nslug = \"example-org-industry\"",
        "Only select repositories: example-org/acme-web",
        "example-org/acme-web: ok",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
    let only = |repo: &String| repo == "example-org/acme-web";
    assert!(r.asked("app").iter().all(only));
}

#[test]
fn a_factory_with_its_app_and_key_is_only_checked() {
    let (_root, l) = host();
    own_app(&l);
    let r = Fake::holding("acme-web.env", &holds_key(settings::FACTORY_APP_KEY));
    *lock(&r.net.slug) = "acme-web-app".to_owned();
    let (done, all) = setup(&r, &l, &factory_options(), &mut Never);
    assert_eq!(done, Ok(Done::Checked));
    assert!(all.contains("acme-web: its own app"), "{all}");
    assert!(all.contains("example-org/acme-web: ok"), "{all}");
    assert!(!all.contains("the key is of another app"), "{all}");
    assert_eq!(r.asked("made").len() + r.writes(), 0, "nothing made");
    // A key of another app than the one factory.toml names is said.
    *lock(&r.net.slug) = "someone-else".to_owned();
    let (_, all) = setup(&r, &l, &factory_options(), &mut Never);
    assert!(all.contains("the key is of another app"), "{all}");
}

#[test]
fn a_factory_key_without_an_app_id_refuses_a_new_app() {
    let (_root, l) = host();
    let r = Fake::holding("acme-web.env", "INDUSTRY_FACTORY_APP_KEY=abc\n");
    let (done, _) = setup(&r, &l, &factory_options(), &mut Never);
    let e = done.unwrap_err().to_string();
    assert!(e.contains("--factory acme-web --existing"), "{e}");
    r.untouched();
}

#[test]
fn a_factory_without_an_app_of_its_own_has_none_to_check() {
    let (_root, l) = host();
    for (name, why) in [
        ("acme-web", "it acts as the adapter's app of industry"),
        ("nope", "no factory nope"),
    ] {
        let r = Fake::default();
        let check = |on: &On<Fake>| industry_host::github_check_factory(on, name, "");
        let e = on(&r, &l, check).unwrap_err().to_string();
        assert!(e.contains(why), "{e}");
    }
}

// GitHub's logins have single hyphens only, so a `--` is refused before any
// call: the App's slug, and the owner of a new app, industry's or a factory's.

#[test]
fn a_conversion_whose_slug_has_a_double_hyphen_is_refused() {
    let (_root, l) = new_host();
    let r = Fake::default();
    *lock(&r.net.slug) = "acme--industry".to_owned();
    let e = new_app_with(&r, &l, CODE).to_string();
    assert!(e.contains("the site's answer has no app slug"), "{e}");
    assert_eq!(r.writes(), 0);
}

/// The end of a setup by `o` for an owner no account can have.
fn odd_owner(l: &Layout, o: Options) {
    let r = Fake::default();
    let o = Options {
        owner: Some("acme.org".to_owned()),
        ..o
    };
    let e = setup(&r, l, &o, &mut pastes(CODE)).0.unwrap_err();
    let e = e.to_string();
    assert!(e.contains("is not an account name"), "{e}");
    r.untouched();
}

#[test]
fn a_new_apps_owner_no_account_can_be_is_refused_before_github_is_asked() {
    odd_owner(&new_host().1, Options::default());
}

#[test]
fn a_factory_apps_owner_no_account_can_be_is_refused_before_github_is_asked() {
    odd_owner(&host().1, factory_options());
}

/// The end of a new app's setup where `then` happens before the paste.
fn meanwhile(r: &Fake, l: &Layout, pasted: &str, then: impl Fn()) -> Result<Done, Stop> {
    let mut p = Meanwhile {
        person: pastes(pasted),
        at: "The address",
        then: Box::new(then),
    };
    setup(r, l, &Options::default(), &mut p).0
}

/// A setup that stops before the page: no link, no page, no code asked for
/// or traded, no key written. What it said at its end.
fn stops_before_the_page(r: &Fake) -> Stop {
    let (_root, l) = new_host();
    let mut p = pastes(CODE);
    let (done, said) = setup(r, &l, &Options::default(), &mut p);
    assert!(!said.contains("data:text/html"), "{said}");
    assert!(!page_at(&l).exists());
    assert!(!p.asked.iter().any(|q| q.contains("address")));
    assert_eq!(r.asked("made").len() + r.writes(), 0);
    done.unwrap_err()
}

/// A host whose installer has not laid the adapter's files, or laid others
/// than the pinned ones, is refused by the installer's name, as a host that
/// is not ready (78), by the setup of every kind and by the check.
#[test]
fn a_host_without_the_adapter_files_is_refused_naming_the_installer() {
    let r = Fake {
        real: true,
        ..Fake::default()
    };
    let refused = |e: Stop| {
        let Stop::NoOne(e) = e else { panic!("{e:?}") };
        assert!(e.contains("sudo industry init --units-only"), "{e}");
        assert!(e.contains("installer"), "{e}");
    };
    refused(stops_before_the_page(&r));
    let (root, l) = host();
    refused(setup(&r, &l, &taking(&root), &mut Never).0.unwrap_err());
    refused(check_after(&r, |_| {}).unwrap_err());
    let pin = industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN).unwrap();
    let dir = industry_host::adapter::program_dir(&l, &pin.tag);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tehas-adapter"), "another program").unwrap();
    refused(setup(&r, &l, &factory_options(), &mut Never).0.unwrap_err());
    assert_eq!(r.writes(), 0);
}

/// A root caller with no account to hand the child is refused before any
/// page: the opener's own line, by provision's one account rule, ends it.
#[test]
fn a_root_caller_with_no_account_for_the_child_is_refused_before_any_page() {
    let r = Fake::default();
    let why = "this process runs as root, and no account is to hand";
    *lock(&r.closed) = Some(why.to_owned());
    let Stop::NoOne(e) = stops_before_the_page(&r) else {
        panic!("not a host that is not ready")
    };
    assert!(e.contains(why), "{e}");
}

/// What the site does not say of the owner is asked of the person, whatever
/// kept it from saying: the limit on questions with no credential comes back
/// as a refusal.
#[test]
fn an_owner_question_with_no_answer_is_asked_of_the_person() {
    for o in [
        Outcome::NotFound,
        Outcome::Forbidden,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        },
    ] {
        for (answer, form) in [
            ("no", "\"https://github.com/settings/apps/new?"),
            ("yes", "/organizations/example-org/settings/apps/new?"),
        ] {
            let (_root, l) = new_host();
            let r = Fake::default();
            *lock(&r.net.group) = Some(o.clone());
            let mut p = pastes(answer);
            p.lines.push_back(CODE.to_owned());
            let (done, said) = setup(&r, &l, &Options::default(), &mut p);
            assert_eq!(done, Ok(Done::Made(9)), "{o:?}");
            assert!(decoded(&said).contains(form), "{o:?}: {said}");
        }
    }
}

/// Any word but yes or no is asked again: a guess would make the app in the
/// account of the person, where an organisation cannot install it.
#[test]
fn a_word_that_is_neither_yes_nor_no_is_asked_again() {
    let (_root, l) = new_host();
    let r = Fake::default();
    *lock(&r.net.group) = Some(Outcome::Forbidden);
    let mut p = pastes("y");
    p.lines.extend(["YES", CODE].map(str::to_owned));
    let (done, said) = setup(&r, &l, &Options::default(), &mut p);
    assert_eq!(done, Ok(Done::Made(9)), "{said}");
    assert!(said.contains("answer yes or no"), "{said}");
    assert!(
        decoded(&said).contains("/organizations/example-org/settings/apps/new?"),
        "{said}"
    );
}

/// A name whose slug would be no login is refused before the page: found
/// after the trade, it would cost the app's key.
#[test]
fn a_name_whose_slug_is_no_login_is_refused_before_any_page() {
    let long = "a".repeat(35);
    for name in [
        "my_app", "my.app", "-app", "app-", "a  b", "a - b", "", &long,
    ] {
        let (_root, l) = new_host();
        let r = Fake::default();
        let o = Options {
            name: Some(name.to_owned()),
            ..Options::default()
        };
        let mut p = Script::default();
        p.lines.extend(["new", "", CODE].map(str::to_owned));
        let (done, said) = setup(&r, &l, &o, &mut p);
        let e = done.unwrap_err().to_string();
        assert!(e.contains("is not an app name"), "{name:?}: {e}");
        assert!(!said.contains("data:text/html"), "{name:?}: {said}");
        r.untouched();
    }
}

/// A credstore that takes no write, a new layer or the one that is there,
/// stops the setup before the page.
#[test]
fn secrets_that_cannot_be_written_stop_it_before_any_page() {
    for (text, broken) in [("", "encrypt --name"), ("A=b\n", "test -w")] {
        let r = Fake::holding(LAYER, text);
        r.fail(broken);
        let e = stops_before_the_page(&r);
        assert!(matches!(e, Stop::Failed(_)), "{e:?}");
        assert!(e.to_string().contains("could not be kept"), "{e}");
    }
    // What was tried is taken away again, and what was there stands.
    let r = Fake::holding(LAYER, "A=b\n");
    let (_root, l) = host();
    industry_host::creds::probe_write(&r, &l, LAYER).unwrap();
    let stored = lock(&r.stored).clone();
    let only = HashMap::from([(LAYER.to_owned(), "A=b\n".to_owned())]);
    assert_eq!(stored, only);
}

/// What came to refuse while the person was in the browser is found before
/// the code is spent, and the person hears that the code still works.
#[test]
fn all_that_can_refuse_is_asked_again_before_the_code_is_spent() {
    let key = holds_key(settings::ADAPTER_APP_KEY);
    type Breaks<'a> = (&'a str, &'a dyn Fn(&Fake));
    let broken: [Breaks; 3] = [
        ("would replace it", &|r| r.store(LAYER, &key)),
        ("could not be kept", &|r| r.fail("encrypt --name")),
        ("no child", &|r| {
            *lock(&r.closed) = Some("no child stands".to_owned());
        }),
    ];
    for (why, breaks) in broken {
        let (_root, l) = new_host();
        let r = Fake::default();
        let e = meanwhile(&r, &l, CODE, || breaks(&r)).unwrap_err();
        let e = e.to_string();
        assert!(e.contains(why) && e.contains("is not spent"), "{e}");
        assert_eq!(r.asked("made").len() + r.writes(), 0, "{why}");
        // The code is good for the run after the mending.
        lock(&r.rules).clear();
        lock(&r.stored).clear();
        *lock(&r.closed) = None;
        let done = meanwhile(&r, &l, CODE, || {});
        assert_eq!(done, Ok(Done::Made(9)), "{why}");
    }
}

/// A refused trade says whether the code may be spent.
#[test]
fn a_refused_trade_says_whether_the_code_may_be_spent() {
    for (sent, says) in [
        (Sent::No, "is not spent"),
        (Sent::Maybe, "the code may be spent"),
    ] {
        let (_root, l) = new_host();
        let r = Fake::default();
        let why = Passing::Unreachable;
        *lock(&r.net.traded) = Some(Outcome::Unavailable { why, sent });
        let e = new_app_with(&r, &l, CODE).to_string();
        assert!(e.contains(says), "{e}");
    }
    // A code the site never gave, or one that is spent.
    let (_root, l) = new_host();
    let e = new_app_with(&Fake::default(), &l, "another").to_string();
    assert!(
        e.contains("may be spent") && e.contains("--existing"),
        "{e}"
    );
}

/// A write that fails once the code is spent: the person is told that the app
/// was made, its ID and its name, and where its key is made anew. [`setup_by`]
/// holds that the key is in nothing said.
#[test]
fn a_write_that_fails_after_the_trade_names_the_app_and_where_its_key_is_made_anew() {
    let place = "https://github.com/organizations/example-org/settings/apps/example-org-industry";
    for (o, mut p, layer, takes) in [
        (Options::default(), pastes(CODE), LAYER, "setup --existing"),
        (
            factory_options(),
            names_and_pastes(),
            "acme-web.env",
            "setup --factory acme-web --existing",
        ),
    ] {
        let (_root, l) = new_host();
        let r = Fake::default();
        r.fail(&format!("encrypt --name={layer} "));
        let (done, _) = setup(&r, &l, &o, &mut p);
        let e = done.unwrap_err();
        assert!(matches!(e, Stop::Failed(_)), "{e:?}");
        let e = e.to_string();
        for part in ["was made", "\"9\"", SLUG, place, takes] {
            assert!(e.contains(part), "{part}: {e}");
        }
        assert_eq!(r.asked("made").len(), 1);
        assert!(!page_at(&l).exists());
    }
}

/// The page stands, its owner's alone, while the person works, and is gone at
/// every end.
#[test]
fn the_page_is_gone_at_every_end() {
    let other = "https://github.com/example-org?code=abc123&state=not-ours";
    for pasted in [CODE, "another", other, "two words", ""] {
        let (_root, l) = new_host();
        let r = Fake::default();
        let stood = Mutex::new(false);
        let done = meanwhile(&r, &l, pasted, || {
            let mode = std::fs::metadata(page_at(&l)).unwrap().permissions();
            *lock(&stood) = mode.mode() & 0o777 == 0o600;
        });
        assert_eq!(done.is_ok(), pasted == CODE, "{pasted}: {done:?}");
        assert!(*lock(&stood), "{pasted}: the page stood, mode 600");
        assert!(!page_at(&l).exists(), "{pasted}");
    }
}

/// The key is let go once it is written: what signs the wait reads the layer
/// each time, so a key taken out of it signs no more.
#[test]
fn the_key_is_held_by_the_layer_alone_once_it_is_written() {
    let (_root, l) = new_host();
    let r = Fake::default();
    *lock(&r.net.pending) = 2;
    let mut clock = Ticks {
        meanwhile: Box::new(|_| r.store(LAYER, "")),
        ..ticks()
    };
    let mut p = pastes(CODE);
    let (done, _) = setup_by(&r, &l, &Options::default(), &mut p, &mut clock);
    let e = done.unwrap_err().to_string();
    assert!(e.contains("is not in industry's secrets"), "{e}");
    assert_eq!(r.asked("app").len(), 1, "no ask without the layer's key");
}

/// The files of `from`, a folder with folders in it, at `to`.
fn lay(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let at = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            lay(&e.path(), &at);
        } else {
            std::fs::copy(e.path(), at).unwrap();
        }
    }
}

/// The App's calls and the setup over a true child host, which the laws
/// above have a fake for. The child is given no address, and it looks none
/// up, so each call ends at its own way out, unsent: no network, no app. How
/// far it came is told by the assertion, which the child asks for once the
/// plugin's question has met its row of the table, and for no other row. A
/// person runs it with `TEHAS_SERVED_PROOF` naming a root that holds the
/// files of one adapter release under its own paths. Files of v2.2.0-alpha.16
/// and older do not serve these calls, and are refused as too old.
#[test]
#[ignore]
fn the_served_child_takes_the_apps_calls_and_sends_none_without_an_address() {
    let Some(from) = std::env::var_os("TEHAS_SERVED_PROOF") else {
        panic!("the proof stands only with TEHAS_SERVED_PROOF naming its own root");
    };
    let base = Path::new(&from).join("usr/local/lib/industry/adapter");
    let mut tags = std::fs::read_dir(&base).unwrap().map(|e| e.unwrap());
    let tag = tags.next().unwrap().file_name().into_string().unwrap();
    assert!(tags.next().is_none(), "one release stands there");
    let carried = common::carried_pin();
    let files = carried.files.into_keys().map(|name| {
        let bytes = std::fs::read(base.join(&tag).join(&name)).unwrap();
        let hash = sha2::Sha256::digest(bytes);
        (name, hash.iter().map(|b| format!("{b:02x}")).collect())
    });
    let pin = industry_host::adapter::Pin {
        files: files.collect(),
        tag,
    };
    eprintln!("proof: {} {:#?}", pin.tag, pin.files);
    let (_root, l) = new_host();
    let home = industry_host::adapter::program_dir(&l, &pin.tag);
    lay(&base.join(&pin.tag), &home);
    let repo = "example-org/acme-web";
    let holder = Arc::new(Counted::default());
    holder.proof.sign(9, &b64(KEY)).unwrap();
    let mut port = shut_port(&l, &pin, repo, holder.clone()).unwrap();
    assert_eq!(*lock(&holder.asked), 0, "the opening needs no app");
    let org = Login::new("example-org");
    // A code that never left is said to be unsent, which the setup's word on
    // it rests on. The mint's end alone does not say so.
    let unsent = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    let unread = Outcome::Unread(tehas_ports::Unread::Inconsistent);
    type Ask<'a> = &'a mut dyn FnMut(&mut dyn Credentials) -> Option<Outcome>;
    let calls: [(&str, usize, &Outcome, Ask); 4] = [
        ("app", 1, &unsent, &mut |p| p.app().err()),
        ("mint", 1, &unread, &mut |p| p.mint(Scope::Read).err()),
        ("is-group", 0, &unsent, &mut |p| p.is_group(&org).err()),
        ("app-made", 0, &unsent, &mut |p| {
            p.app_made(&SetupCode::new(CODE)).err()
        }),
    ];
    for (call, assertions, want, ask) in calls {
        *lock(&holder.asked) = 0;
        let end = ask(port.as_mut());
        let asked = *lock(&holder.asked);
        eprintln!("proof: {call}: {end:?}, the assertion asked {asked} times");
        assert_eq!((end.as_ref(), asked), (Some(want), assertions), "{call}");
    }
    drop(port);

    let r = Fake {
        shut: Some(pin),
        ..Fake::default()
    };
    let mut p = pastes("yes");
    p.lines.push_back(CODE.to_owned());
    let (done, said) = setup(&r, &l, &Options::default(), &mut p);
    let e = done.unwrap_err().to_string();
    eprintln!(
        "proof: the setup asked {:?}\nproof: and ended: {e}",
        p.asked
    );
    assert!(decoded(&said).contains("/organizations/example-org/"));
    assert!(
        e.contains("the app from the code") && e.contains("is not spent"),
        "{e}"
    );
    assert!(!page_at(&l).exists());
    r.untouched();
}
