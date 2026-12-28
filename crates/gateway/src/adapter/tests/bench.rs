//! The bench: the true adapter host against the true gateway. Every line
//! makes one call as a program of industry makes it, through
//! [`Sites`] over a rows file; the host of that row is the program of the
//! pinned release ([`program`]), started with the settings its unit writes;
//! it reaches the gateway's own listener over TLS with the row's client
//! certificate; and behind the gateway stands a provider that answers what
//! was recorded of it. No header, scope word or host is written here, so a
//! word the two sides spell unlike each other fails a line, where the laws
//! of each side alone stay green.
//!
//! A line that fails says what the program was told, what the host said on
//! its own log, what the gateway recorded and what reached the provider. A
//! line whose cure has not landed is named in `.tehas/riphub-red.list` with
//! its reason, and its cure takes it out.

mod program;

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::process::{Child, Command, Stdio};

use port_site::entry::{SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD};
use port_site::pass::{Handles, Marked, marked};
use port_site::sites::Sites;
use port_site::{callers, pass};
use settings::view::{Named, Place, Row};
use tehas_adapter_api::site::Lender;
use tehas_ports::{
    AccountId, Actor, At, Blobs, BoardAsk, Body, Bound, Branch, ChangeNo, ChangeStates, CommitId,
    Credentials, Depth, FileName, Filter, Got as Answered, HappenedKind, Mark, MarkName, Marker,
    NewChange, NewTicket, Outcome, Passing, PersonKey, PersonToken, Priority, Proposal, Refusal,
    RepoPath, Scope, Secret, Sent, Sha256, SignInCode, Site, State, Sum, TagName, Takeover,
    TicketKey, Token, WebLink, Window,
};

use super::mint_laws::{
    Goes, MINTED, SETTINGS_REPO, USER_TOKEN, as_app, github, mints, of_web, shipped_settings,
    start_shipped_reading, webflow,
};
use super::*;

/// The repository of the example's factory, and the settings repository:
/// the two the fake provider has the App installed on.
const FACTORY: &str = "acme/web";
const SETTINGS: &str = SETTINGS_REPO;
/// A person signed in to the workshop, as their session is named.
const SESSION: &str = "workshop:acme-dev";
const PERSONS: &str = "made-up-person-token";

/// The adapter host's unit, as the product writes it for each row.
const UNIT: &str = include_str!("../../../../../deploy/system/industry-adapter@.service");

/// One answer the provider was recorded with.
#[derive(Clone, serde::Deserialize)]
struct Recorded {
    method: String,
    host: String,
    path: String,
    /// The stored query it answers, where the path alone does not say.
    operation: Option<String>,
    status: u16,
    location: Option<String>,
    body: Option<serde_json::Value>,
    text: Option<String>,
}

#[derive(serde::Deserialize)]
struct Recording {
    answers: Vec<Recorded>,
}

/// The provider: the App's own questions and the mints as the minting laws
/// answer them, everything else as it was recorded. A request nothing was
/// recorded for is a `404`.
fn provider() -> Script {
    let text = std::fs::read_to_string(fixture("recorded.json")).expect("the recording stands");
    let recorded: Recording = serde_json::from_str(&text).expect("the recording reads");
    let Script::Route(app) = github(Goes::Minted) else {
        unreachable!("the minting laws' provider routes");
    };
    Script::Route(Arc::new(move |got: &Got| {
        let path = got.target.split('?').next().unwrap_or_default();
        let host = got.header("host").unwrap_or_default();
        let asked: serde_json::Value = serde_json::from_slice(&got.body).unwrap_or_default();
        let answer = recorded.answers.iter().find(|r| {
            r.method == got.method
                && r.host.as_bytes() == host
                && r.path == path
                && r.operation.as_deref() == asked["operationName"].as_str()
        });
        let (false, Some(answer)) = (as_app(got), answer) else {
            return app(got);
        };
        let mut headers = vec![("x-github-request-id", "BENCH:1".to_owned())];
        let body = match (&answer.text, &answer.body) {
            (Some(text), _) => {
                headers.push(("content-type", "application/octet-stream".to_owned()));
                text.clone().into_bytes()
            }
            (None, Some(body)) => {
                headers.push(("content-type", "application/json".to_owned()));
                body.to_string().into_bytes()
            }
            (None, None) => Vec::new(),
        };
        headers.extend(answer.location.clone().map(|to| ("location", to)));
        (answer.status, headers, body, Duration::ZERO)
    }))
}

/// The rows of `place`, as the settings name them.
fn rows_of(place: Place) -> Vec<Row> {
    let conf = testing::TestDir::new("bench-conf");
    settings::view::rows(
        &shipped_settings(conf.path()),
        place,
        &Named {
            settings: SETTINGS,
            backlog: None,
            components: &[],
            code_host: None,
        },
    )
    .expect("the rows of the example settings")
}

/// The client certificate of a row, by its letter among the fixtures. Each
/// row has one of its own; a and its pin are the factory's.
fn certificate(row: &Row) -> &'static str {
    match (row.place, row.repository.as_str()) {
        (Place::Host, FACTORY) => "b",
        (Place::Host, _) => "c",
        (Place::Workshop, FACTORY) => "d",
        (Place::Workshop, _) => "e",
    }
}

/// The rows file of one machine, of the shape its writer renders: the
/// gateway's listener, and each row with the pin of its certificate.
fn rows_file(listener: SocketAddr, rows: &[Row]) -> String {
    serde_json::json!({
        "api": 1,
        "listener": {
            "name": "localhost",
            "port": listener.port(),
            "addresses": [listener.ip()],
            "spki": [server_pin()],
        },
        "also": [],
        "rows": rows.iter().map(|row| serde_json::json!({
            "id": row.id.as_str(),
            "place": row.place.word(),
            "repository": row.repository,
            "spki": [hex_pin(certificate(row))],
        })).collect::<Vec<_>>(),
        "factories": [],
    })
    .to_string()
}

/// The pin of the listener's certificate, as the rows' units name it.
fn server_pin() -> String {
    let cert = CertificateDer::from_pem_file(fixture("server.pem")).unwrap();
    let pin = tls::spki_sha256(&cert).expect("the listener's key");
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

/// The host of one row, running. It ends with the line that started it.
struct Host {
    child: Child,
    /// What it said on its log.
    log: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Host {
    /// Start the host of `row` on the settings of its unit, its sockets
    /// under `state` as on a machine, and wait until they answer. The unit
    /// names the folders of a machine; where they stand instead, and the
    /// folder systemd loads the credentials into, is said beside them.
    fn start(state: &Path, listener: SocketAddr, row: &Row, files: bool) -> Host {
        let home = state.join(row.id.as_str());
        let (sock, creds) = (home.join("sock"), home.join("creds"));
        std::fs::create_dir_all(&sock).unwrap();
        std::fs::create_dir_all(&creds).unwrap();
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o750)).unwrap();
        let record = home.join("record");
        std::fs::write(&record, format!("{}\n", home.display())).unwrap();
        // The host of a row whose files the settings have read is told so by
        // its unit.
        let extra = match files {
            true => "Environment=TEHAS_ADAPTER_FOR=files\n",
            false => "",
        };
        let uid = std::fs::metadata(&sock).unwrap().uid();
        let unit = UNIT
            .replace("@REPO@", &row.repository)
            .replace("@ID@", row.id.as_str())
            .replace("@UID@", &uid.to_string())
            .replace("@LISTENER@", &format!("localhost:{}", listener.port()))
            .replace("@PINS@", &server_pin())
            .replace("@EXTRA_ENV@\n", extra);
        let log = home.join("log");
        let said = std::fs::File::create(&log).unwrap();
        let mut command = Command::new(program::program());
        command.env_clear();
        for line in unit.lines() {
            if let Some(setting) = line.strip_prefix("Environment=") {
                let (name, value) = setting.trim_matches('"').split_once('=').unwrap();
                command.env(name, value);
            }
            if let Some(credential) = line.strip_prefix("LoadCredential=") {
                let (name, from) = credential.split_once(':').unwrap();
                let end = from.rsplit_once('.').unwrap().1;
                let pair = format!("client-{}.{end}", certificate(row));
                std::fs::copy(fixture(&pair), creds.join(name)).unwrap();
            }
        }
        let child = command
            .env("TEHAS_ADAPTER_SOCK_DIR", &sock)
            .env("TEHAS_ADAPTER_INSTANCE_RECORD", &record)
            .env("CREDENTIALS_DIRECTORY", &creds)
            .stdin(Stdio::null())
            .stdout(said.try_clone().unwrap())
            .stderr(said)
            .spawn()
            .expect("the adapter host starts");
        let mut host = Host { child, log };
        let console = sock.join("console.sock");
        // The released program answers within seconds; a build without
        // optimisation compiles its component for a minute and a half.
        for _ in 0..6000 {
            if std::os::unix::net::UnixStream::connect(&console).is_ok() {
                return host;
            }
            if let Some(ended) = host.child.try_wait().unwrap() {
                panic!("the adapter host ended, {ended}: {}", host.said());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the adapter host opened no socket: {}", host.said());
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
}

/// One line's stand: the provider, the gateway, one row's host, and the
/// sites of the program that calls.
struct Bench {
    provider: Fake,
    web: Fake,
    gateway: Running,
    host: Host,
    sites: Sites,
    repo: &'static str,
    _state: testing::TestDir,
}

impl Bench {
    /// The stand of a program at `place` that calls on `repo`, at a gateway
    /// that holds the App's sign-in client.
    async fn of(place: Place, repo: &'static str) -> Bench {
        Bench::at(place, repo, true).await
    }

    /// As [`Bench::of`], at a gateway that holds a sign-in client or none.
    async fn at(place: Place, repo: &'static str, client: bool) -> Bench {
        Bench::stand(place, repo, client, repo == SETTINGS).await
    }

    /// As [`Bench::at`], the row's host told that it may ask the files token,
    /// or not.
    /// The gateway reads the machine's rows file, with the rows its two
    /// writers put there: the host's and the workshop's. The program reads
    /// the file of its own place.
    async fn stand(place: Place, repo: &'static str, client: bool, files: bool) -> Bench {
        let provider = fake("supplier", provider()).await;
        let web_fake = webfake(webflow()).await;
        let root = format!("http://{}", web_fake.addr);
        let web = client.then_some(root.as_str());
        // A row beside the settings repository's is told so where the settings
        // have the host read its files.
        let skills: &[&str] = match files && repo != SETTINGS {
            true => &[repo],
            false => &[],
        };
        let gateway =
            start_shipped_reading(provider.addr, web, SHIPPED_LIST, None, &[], None, skills).await;
        let mut machines = rows_of(Place::Workshop);
        machines.extend(rows_of(Place::Host));
        let machines = rows_file(gateway.addr, &machines);
        std::fs::write(gateway.dir.join("rows.json"), machines).unwrap();
        let state = testing::TestDir::new("bench");
        let rows = rows_of(place);
        let file = state.path().join("rows.json");
        std::fs::write(&file, rows_file(gateway.addr, &rows)).unwrap();
        let row = rows
            .into_iter()
            .find(|row| row.repository == repo)
            .expect("the settings name the repository");
        let (at, listener) = (state.path().to_owned(), gateway.addr);
        let host = tokio::task::spawn_blocking(move || Host::start(&at, listener, &row, files))
            .await
            .expect("the host stands");
        let sites = Sites::at(file, state.path()).expect("the rows file reads");
        sites.lend_people(Arc::new(People));
        Bench {
            provider,
            web: web_fake,
            gateway,
            host,
            sites,
            repo,
            _state: state,
        }
    }

    /// One pass of a program over the row's site.
    async fn pass<T: Send + 'static>(
        &self,
        what: &str,
        pass: impl FnOnce(&Handles) -> Answered<T> + Send + 'static,
    ) -> T {
        let site = self.sites.site(self.repo).expect("the row is there");
        let got = pass::blocking(&site, callers::HOST, pass).await;
        self.answered(what, got)
    }

    /// One call on the row's credential port.
    async fn credentials<T: Send + 'static>(
        &self,
        what: &str,
        call: impl FnOnce(&mut dyn Credentials) -> Answered<T> + Send + 'static,
    ) -> T {
        let got = self.asked(call).await;
        self.answered(what, got)
    }

    /// A call on the row's credential port that must be refused as `why`.
    /// What each side said of it is printed, for a run that is read.
    async fn refused<T: std::fmt::Debug + Send + 'static>(
        &self,
        what: &str,
        why: Outcome,
        call: impl FnOnce(&mut dyn Credentials) -> Answered<T> + Send + 'static,
    ) {
        let got = self.asked(call).await;
        let told = got.as_ref().err().map(Outcome::line);
        let said = self.host.said();
        let recorded = std::fs::read_to_string(&self.gateway.records).unwrap_or_default();
        let lines = format!(
            "{what}\nthe program was told: {told:?}\nthe host said: {said}\nthe gateway recorded: {recorded}"
        );
        println!("{lines}");
        assert_eq!(got.err(), Some(why), "{lines}");
    }

    /// What the row's credential port gave for `call`.
    async fn asked<T: Send + 'static>(
        &self,
        call: impl FnOnce(&mut dyn Credentials) -> Answered<T> + Send + 'static,
    ) -> Answered<T> {
        let entry = port_site::entry::adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).unwrap();
        let mut port = self
            .sites
            .credentials(self.repo, &entry)
            .expect("the row's credential port opens");
        tokio::task::spawn_blocking(move || call(&mut port))
            .await
            .unwrap()
    }

    /// What the call gave, or the line's failure with what each side of it
    /// saw. The records hold no token, and neither does this.
    #[track_caller]
    fn answered<T>(&self, what: &str, got: Answered<T>) -> T {
        got.unwrap_or_else(|why| {
            let seen: Vec<String> = self
                .provider
                .got
                .lock()
                .unwrap()
                .iter()
                .map(|g| format!("{} {}", g.method, g.target))
                .collect();
            panic!(
                "{what}: {}\nthe host said: {}\nthe gateway recorded: {}\nthe provider saw: {seen:?}",
                why.line(),
                self.host.said(),
                std::fs::read_to_string(&self.gateway.records).unwrap_or_default(),
            )
        })
    }

    /// The credentials the calls of this line reached the provider with, in
    /// order, the App's own requests left out.
    fn carried(&self) -> Vec<Option<String>> {
        self.provider
            .got
            .lock()
            .unwrap()
            .iter()
            .filter(|g| !as_app(g))
            .map(|g| {
                let held = g.header("authorization")?;
                Some(String::from_utf8_lossy(held).into_owned())
            })
            .collect()
    }
}

/// The workshop's lender: the token of the one person signed in.
struct People;

impl Lender for People {
    fn lend(&self) -> Option<Token> {
        None
    }
    fn person(&self, key: &PersonKey) -> Option<PersonToken> {
        let until = At::new(Utc::now().timestamp() + 3600);
        (key.as_str() == SESSION)
            .then(|| PersonToken::new(Token::new(Secret::new(PERSONS), until), AccountId::new("7")))
    }
}

fn person() -> Actor {
    Actor::Person(PersonKey::new(SESSION))
}

/// The `Authorization` of the first token the gateway minted.
fn minted() -> Option<String> {
    Some(format!("Bearer {MINTED}1"))
}

fn ticket(no: u64) -> TicketKey {
    TicketKey::Number(no.try_into().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_certificate_of_a_workshop_row_is_known() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let facts = bench
        .credentials("the App asked by a workshop row", |port| port.app())
        .await;
    assert!(facts.here, "the App is installed on the row's project");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_query_is_answered() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let tags = bench
        .pass("the project's tags", |h| {
            h.code_host(&Actor::Ours(Scope::Full))?
                .tags(Bound::new(100).unwrap())
        })
        .await;
    let names: Vec<&str> = tags.items().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["v0.9.0", "v1.0.0", "v1.1.0", "v1.2.0"]);
    assert_eq!(bench.carried(), [minted()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rest_read_is_answered() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let facts = bench
        .pass("the project's facts", |h| {
            h.code_host(&Actor::Ours(Scope::Read))?.facts()
        })
        .await;
    assert_eq!(facts.name.as_str(), FACTORY);
    assert_eq!(facts.default_branch.as_str(), "trunk");
    assert_eq!(bench.carried(), [minted()]);
    assert_eq!(
        mints(&bench.provider),
        [of_web(&[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read")
        ])],
        "a reading socket is minted reads alone"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rest_write_is_made() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let posted = bench
        .pass("a note on a ticket", |h| {
            h.ticket_writes(&Actor::Ours(Scope::Full))?.note(
                &ticket(7),
                "A note of the bench.",
                &[],
            )
        })
        .await;
    assert!(posted.link.as_str().contains(FACTORY), "{posted:?}");
    let carried = bench.carried();
    assert!(!carried.is_empty() && carried.iter().all(|c| *c == minted()));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_question_is_answered() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let facts = bench
        .credentials("the App's own facts", |port| port.app())
        .await;
    assert!(facts.here, "the App is installed on the row's project");
    assert!(
        facts
            .grants
            .contains(&("issues".to_owned(), "write".to_owned())),
        "{:?}",
        facts.grants
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mint_of_scope_read_is_given() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let minted = bench
        .credentials("a token of scope read", |port| port.mint(Scope::Read))
        .await;
    assert_eq!(minted.scope, Scope::Read);
    assert_eq!(minted.project.as_str(), FACTORY);
    assert_eq!(minted.token.secret.expose(), format!("{MINTED}1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mint_of_scope_files_is_given_to_the_settings_row() {
    files_are_minted_at(Place::Host).await;
}

/// The one the workshop's own pull of the settings asks.
#[tokio::test(flavor = "multi_thread")]
async fn a_mint_of_scope_files_is_given_to_the_workshops_settings_row() {
    files_are_minted_at(Place::Workshop).await;
}

/// The one a fetch of skills or of a release asks, over a row of the host
/// that is no settings repository's.
#[tokio::test(flavor = "multi_thread")]
async fn a_mint_of_scope_files_is_given_to_a_row_whose_files_the_host_reads() {
    let bench = Bench::stand(Place::Host, FACTORY, true, true).await;
    let minted = bench
        .credentials("a token of scope files", |port| port.mint(Scope::Files))
        .await;
    assert_eq!(minted.scope, Scope::Files);
    assert_eq!(minted.project.as_str(), FACTORY);
    assert_eq!(mints(&bench.provider), [of_web(&[("contents", "read")])]);
}

/// The settings repository's row at `place` is given its one token.
async fn files_are_minted_at(place: Place) {
    let bench = Bench::of(place, SETTINGS).await;
    let minted = bench
        .credentials("a token of scope files", |port| port.mint(Scope::Files))
        .await;
    assert_eq!(minted.scope, Scope::Files);
    assert_eq!(minted.project.as_str(), SETTINGS);
    assert_eq!(
        mints(&bench.provider),
        [of_web(&[("contents", "read")])],
        "contents read, and nothing else"
    );
}

/// Everything else the program asks on that row of the workshop is refused,
/// and nothing reaches the provider. The gateway refuses what a person asks
/// there too.
#[tokio::test(flavor = "multi_thread")]
async fn the_workshops_settings_row_is_refused_every_other_call() {
    let bench = Bench::of(Place::Workshop, SETTINGS).await;
    let left = || std::mem::take(&mut *bench.provider.got.lock().unwrap()).len();
    let site = bench.sites.site(SETTINGS).expect("the row is there");
    let mut wrong = Vec::new();
    for actor in [Actor::Ours(Scope::Full), Actor::Ours(Scope::Read), person()] {
        let who = format!("{actor:?}");
        let got = pass::blocking(&site, callers::HOST, move |h| h.code_host(&actor)?.facts()).await;
        wrong.push((who, got.is_ok(), left()));
    }
    let got = bench.asked(|port| port.app()).await;
    wrong.push(("the App".to_owned(), got.is_ok(), left()));
    wrong.retain(|(_, answered, left)| *answered || *left > 0);
    assert!(wrong.is_empty(), "was answered, or went out: {wrong:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_own_account_is_read() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let who = bench
        .pass("who the person is", |h| h.identity(&person())?.me())
        .await;
    assert_eq!(who.login.as_str(), "acme-dev");
    assert_eq!(bench.carried(), [Some(format!("Bearer {PERSONS}"))]);
    assert!(
        mints(&bench.provider).is_empty(),
        "nothing is minted for a person"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_persons_press_is_written_as_them() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let new = NewTicket {
        title: "A ticket of the bench".to_owned(),
        text: Body::Text("Filed by a person.".to_owned()),
        markers: Vec::new(),
        marks: Vec::new(),
        kind: None,
        priority: Priority::Normal,
        target: None,
        parent: None,
    };
    let filed = bench
        .pass("a ticket filed by a person", move |h| {
            h.ticket_writes(&person())?.file(&new)
        })
        .await;
    assert_eq!(filed.id, ticket(42));
    assert_eq!(bench.carried(), [Some(format!("Bearer {PERSONS}"))]);
    assert!(
        mints(&bench.provider).is_empty(),
        "nothing is minted for a person"
    );
}

/// A step as the ports take it, by the words `queue` decided it in.
fn port_step(step: &queue::ticket::Step) -> tehas_ports::Step {
    let marks = |labels: &[&str]| labels.iter().map(|l| queue::ticket::mark_of(l)).collect();
    tehas_ports::Step {
        note: Some(step.comment.clone()).filter(|c| !c.is_empty()),
        markers: step.markers.clone(),
        unmark: marks(&step.remove),
        mark: marks(&step.add),
        close: step.close.map(|_| tehas_ports::CloseReason::NotPlanned),
    }
}

/// A person's close, in the two steps the ticket page sends: the pinned program
/// makes each write of both, the close before any label goes.
#[tokio::test(flavor = "multi_thread")]
async fn a_persons_close_is_made_whole() {
    use queue::ticket::{Action, Reason, Ticket, act};
    let close = Action::Close {
        reason: Reason::NotPlanned,
        of: None,
        note: Some("Not this year.".to_owned()),
    };
    let step = act(&Ticket::Queued, &close, "acme-dev").unwrap();
    let (first, after) = step.close_first();
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    for (what, step) in [
        ("the close", port_step(&first)),
        ("its labels", port_step(&after)),
    ] {
        let asked = step.clone();
        let (applied, _) = bench
            .pass(what, move |h| {
                Ok(h.ticket_writes(&person())?.apply(&ticket(7), &asked))
            })
            .await;
        assert_eq!(applied.stopped, None, "{what}: {:?}", applied.done);
        assert!(!applied.done.is_empty(), "{what}");
    }
    let got = bench.provider.got.lock().unwrap();
    let sent: Vec<String> = got
        .iter()
        .filter(|g| !as_app(g) && g.method != "GET")
        .map(|g| {
            let (_, below) = g.target.split_once("/issues/7").expect("the ticket's own");
            format!("{} {below}", g.method)
        })
        .collect();
    let mut want = vec!["POST /comments".to_owned(), "PATCH ".to_owned()];
    let labels = queue::ticket::CLOSE_REMOVES.iter();
    want.extend(labels.map(|l| format!("DELETE /labels/{}", l.replace(':', "%3A"))));
    assert_eq!(sent, want);
}

/// The pinned program refuses a step of more writes than its own table names, and
/// sends nothing of it. So no press on a ticket is one, whatever the ticket's state.
#[test]
fn no_press_asks_more_writes_than_one_step_takes() {
    use queue::ticket::{Action, Hold, Reason, Ticket, act};
    let table = program::program().with_file_name("adapter/dist/routes.json");
    let table = std::fs::read_to_string(table).expect("the program's table");
    let table: serde_json::Value = serde_json::from_str(&table).expect("the table reads");
    let most = table["methods"]["ticket-writes.apply"]["writes"].as_u64();
    let most = usize::try_from(most.expect("the bound of a step")).unwrap();
    let held = |waited_on| {
        Ticket::Held(Hold {
            by: "acme-dev".to_owned(),
            reason: "not yet".to_owned(),
            waited_on,
        })
    };
    let states = [
        Ticket::Queued,
        Ticket::Running,
        Ticket::Planning,
        Ticket::Refreshing,
        held(vec![]),
        held(vec![1, 2]),
        Ticket::Waits(vec![1, 2]),
        Ticket::Blocked,
        Ticket::Question,
        Ticket::Phase("audit-review".to_owned()),
        Ticket::NeedsPerson,
        Ticket::InReview,
        Ticket::Done,
        Ticket::NotReady,
    ];
    let mut presses = vec![
        Action::Start,
        Action::Release,
        Action::Top,
        Action::Retry,
        Action::Plan,
    ];
    let words = || "Some words.".to_owned();
    presses.extend([
        Action::Hold { reason: words() },
        Action::Answer { choice: words() },
        Action::Reply { text: words() },
        Action::Log { text: words() },
    ]);
    presses.extend(Reason::ALL.map(|reason| Action::Close {
        reason,
        of: (reason == Reason::Duplicate).then_some(3),
        note: Some(words()),
    }));
    let writes = |step: &queue::ticket::Step| {
        let noted = !step.comment.is_empty() || !step.markers.is_empty();
        usize::from(noted) + step.remove.len() + step.add.len() + usize::from(step.close.is_some())
    };
    let mut made = std::collections::BTreeSet::new();
    for press in &presses {
        for state in &states {
            let Ok(step) = act(state, press, "acme-dev") else {
                continue;
            };
            let steps = match step.close {
                Some(_) => {
                    let (first, after) = step.close_first();
                    vec![first, after]
                }
                None => vec![step],
            };
            for step in steps {
                let asked = writes(&step);
                assert!(asked <= most, "{press:?} on {state:?}: {asked} of {most}");
            }
            made.insert(format!("{press:?}"));
        }
    }
    // Only an answer writes nothing on the tracker.
    assert_eq!(made.len(), presses.len() - 1, "{made:?}");
}

/// The largest version bump that industry makes: as many files as `[release] files`
/// may name, one of them with a NUL in it, which goes in a request of its own. Its
/// writes are as many as the program's own table lets one proposal make, so one more
/// would be refused.
#[tokio::test(flavor = "multi_thread")]
async fn the_largest_version_bump_fills_the_bound_of_a_proposal() {
    const FILES: usize = 20;
    let table = program::program().with_file_name("adapter/dist/routes.json");
    let table = std::fs::read_to_string(table).expect("the program's table");
    let table: serde_json::Value = serde_json::from_str(&table).expect("the table reads");
    let most = table["methods"]["code-host-writes.propose"]["writes"].as_u64();
    let texts: BTreeMap<String, Vec<u8>> = (0..FILES)
        .map(|n| {
            let end = if n == 0 { "\0" } else { "\n" };
            let text = format!("version = \"0.3.0\" # {n}{end}");
            (format!("part-{n}/VERSION"), text.into_bytes())
        })
        .collect();
    let blobs = Given(
        texts
            .values()
            .map(|text| (sum_of(text).sha256.as_str().to_owned(), text.clone()))
            .collect(),
    );
    let branch = Branch::new("release-v0.3.0").unwrap();
    let title = "release v0.3.0".to_owned();
    let bump = Proposal {
        base: CommitId::new("d4".repeat(20)).unwrap(),
        branch: branch.clone(),
        files: texts
            .iter()
            .map(|(path, text)| (RepoPath::new(path.clone()).unwrap(), sum_of(text)))
            .collect(),
        message: title.clone(),
        change: NewChange {
            head: branch,
            base: Branch::new("main").unwrap(),
            title: title.clone(),
            body: Body::Text("Release v0.3.0.".to_owned()),
            draft: false,
            closes: Vec::new(),
        },
        takeover: Takeover::SameShape { message: title },
    };
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let made = bench
        .pass("a version bump", move |h| {
            Ok(h.code_host_writes(&person())?.propose(&bump, &blobs))
        })
        .await
        .expect("the bump is made whole");
    assert_eq!(made.change.id, ChangeNo::new(9).unwrap());
    let got = bench.provider.got.lock().unwrap();
    let sent = got.iter().filter(|g| !as_app(g) && g.method != "GET");
    let sent: Vec<&str> = sent
        .filter_map(|g| g.target.split(FACTORY).nth(1))
        .collect();
    let each = [
        "/git/blobs",
        "/git/trees",
        "/git/commits",
        "/git/refs",
        "/pulls",
    ];
    assert_eq!(sent, each);
    assert_eq!(most, Some(sent.len() as u64), "the bound of a proposal");
}

fn sum_of(bytes: &[u8]) -> Sum {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Sum {
        len: bytes.len() as u64,
        sha256: Sha256::new(hex).unwrap(),
    }
}

/// The files of a proposal, by their sum.
struct Given(BTreeMap<String, Vec<u8>>);

impl Blobs for Given {
    fn open(&self, sum: &Sum) -> Option<Box<dyn std::io::Read + '_>> {
        let bytes = self.0.get(sum.sha256.as_str())?;
        Some(Box::new(bytes.as_slice()))
    }
}

/// The mark of a problem filed on Obeya: the workshop's row sets the
/// project's own label as the App, since the host lets no person set one
/// (tehas-app/tehas-industry#3115).
#[tokio::test(flavor = "multi_thread")]
async fn a_mark_of_the_workshop_is_set_as_the_app() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let bug = || Mark::Project(MarkName::new("bug").unwrap());
    let site = bench.sites.site(FACTORY).expect("the row is there");
    let refused = pass::blocking(&site, callers::WORKSHOP_SYNC, move |h| {
        h.ticket_writes(&person())?.mark(&ticket(42), &bug())
    })
    .await;
    assert!(refused.is_err(), "a person sets a mark");
    assert!(bench.carried().is_empty(), "and it reached the provider");
    bench
        .pass("a mark on a ticket", move |h| {
            h.ticket_writes(&Actor::Ours(Scope::Full))?
                .mark(&ticket(42), &bug())
        })
        .await;
    assert_eq!(bench.carried(), [minted()], "one write, as the App");
    // The recording answers the one path of ticket 42's labels alone; what
    // was sent there is the mark.
    let got = bench.provider.got.lock().unwrap();
    let sent = got.iter().rfind(|g| !as_app(g)).expect("the write");
    let body: serde_json::Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body, serde_json::json!({"labels": ["bug"]}));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_is_exchanged() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let signed = bench
        .credentials("a person's sign-in", |port| {
            port.signed_in(
                &SignInCode::new("c0de"),
                &WebLink::new("https://workshop.example.com/here").unwrap(),
            )
        })
        .await;
    assert_eq!(signed.account.login.as_str(), "acme-dev");
    assert_eq!(signed.token.secret.expose(), USER_TOKEN);
    assert_eq!(bench.web.got.lock().unwrap().len(), 1, "one exchange");
}

/// The workshop signs a person in over the row of its first factory. It
/// stands on plain http here, as the guide sets one up.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_to_a_workshop_on_plain_http_is_exchanged() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let signed = bench
        .credentials("a sign-in to the workshop", |port| {
            port.signed_in(
                &SignInCode::new("c0de"),
                &WebLink::new("https://chat.tehas/auth/callback").unwrap(),
            )
        })
        .await;
    assert_eq!(signed.account.login.as_str(), "acme-dev");
    let asked = bench.web.got.lock().unwrap();
    assert_eq!(asked.len(), 1, "one exchange");
    let asked: serde_json::Value = serde_json::from_slice(&asked[0].body).unwrap();
    assert_eq!(asked["redirect_uri"], "http://chat.tehas/auth/callback");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_code_is_told_as_refused() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    bench
        .refused("a code GitHub refuses", Outcome::Forbidden, |port| {
            port.signed_in(
                &SignInCode::new("bad"),
                &WebLink::new("https://workshop.example.com/here").unwrap(),
            )
        })
        .await;
    assert_eq!(bench.web.got.lock().unwrap().len(), 1, "asked once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_with_no_client_at_the_gateway_is_not_supported() {
    let bench = Bench::at(Place::Host, FACTORY, false).await;
    let why = Outcome::Refused(Refusal::Unsupported);
    bench
        .refused("a sign-in the gateway has no client for", why, |port| {
            port.signed_in(
                &SignInCode::new("c0de"),
                &WebLink::new("https://workshop.example.com/here").unwrap(),
            )
        })
        .await;
    assert!(
        bench.web.got.lock().unwrap().is_empty(),
        "nothing exchanged"
    );
}

/// The host refuses it by itself: its unit does not say that it may ask.
/// What the gateway says to one that asks is the rows' laws'.
#[tokio::test(flavor = "multi_thread")]
async fn a_mint_of_scope_files_is_refused_to_a_factorys_row() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    bench
        .refused(
            "a token of scope files",
            Outcome::Refused(Refusal::Unsupported),
            |port| port.mint(Scope::Files),
        )
        .await;
    assert!(mints(&bench.provider).is_empty(), "nothing is minted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_file_is_downloaded() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let file = bench
        .pass("a file of a release", |h| {
            let mut into = Vec::new();
            h.code_host(&Actor::Ours(Scope::Full))?.download(
                &TagName::new("v1.1.0").unwrap(),
                &FileName::new("tehas-v1.1.0-linux-x86_64.tar.gz.sha256").unwrap(),
                1 << 20,
                &mut into,
            )?;
            Ok(into)
        })
        .await;
    assert!(file.ends_with(b"tehas-v1.1.0-linux-x86_64.tar.gz\n"));
    assert_eq!(
        bench.carried().last(),
        Some(&None),
        "the store is read without a credential"
    );
}

/// A file an issue's text links to, read as the attach program reads it: the
/// supplier sends the reader on to its store. The file is public, and neither
/// step carries a credential (tehas-app/tehas-industry#3092).
#[tokio::test(flavor = "multi_thread")]
async fn a_public_file_of_an_issue_is_fetched() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let link = format!(
        "https://{}/user-attachments/files/4711/notes.txt",
        release_laws::host_of("web")
    );
    let file = bench
        .pass("a public file of an issue", move |h| {
            let mut port = h.blueprints(&Actor::Ours(Scope::Read))?;
            let held = port.attachments_in(&format!("The log: [notes.txt]({link})"))?;
            let mut into = Vec::new();
            let file = held.first().expect("the text links one file");
            port.fetch(&file.id, 1 << 20, &mut into)?;
            Ok(into)
        })
        .await;
    assert_eq!(file, b"The notes of the bench.\n");
    assert_eq!(bench.carried(), [None, None], "the link, then its store");
    assert!(mints(&bench.provider).is_empty(), "nothing is minted");
    lines(&bench.gateway.records, 2).await;
    let recorded = std::fs::read_to_string(&bench.gateway.records).unwrap();
    assert!(!recorded.contains("bench-signature"), "{recorded}");
}

impl Bench {
    /// What `ask` finds of the row's site, asked as a program asks before it
    /// files a text.
    async fn site_says<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn Site) -> T + Send + 'static,
    ) -> T {
        let site = self.sites.site(self.repo).expect("the row is there");
        tokio::task::spawn_blocking(move || ask(&site))
            .await
            .unwrap()
    }
}

/// The second text is a field report's own marker, escaped as each report
/// carries it: taken for a marker, no report would be filed.
#[tokio::test(flavor = "multi_thread")]
async fn a_plain_comment_is_no_marker_to_the_component() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    for text in [
        "```\n<!-- a plain note from the log -->\n```\n",
        "Filed by tehas-om from the live product.\n\n&lt;!-- tehas-om fingerprint=55e9e1dd33558317 -->\n",
    ] {
        let said = bench.site_says(move |site| marked(site, text)).await;
        assert_eq!(said, Marked::No, "{text}");
    }
}

/// The comment the component writes for a marker of its own, quoted in a
/// fence. Apart from the law of all three words, so that a component which
/// knows this one alone is told from one that knows none.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_of_tehas_is_a_marker_to_the_component() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let (wrote, said) = bench
        .site_says(|site| {
            let wrote = site.marker_text(&Marker::HoldCleared);
            let said = marked(site, &format!("```\n{wrote}\n```\n"));
            (wrote, said)
        })
        .await;
    assert!(wrote.contains("tehas:"), "{wrote:?}");
    assert_eq!(said, Marked::Yes, "{wrote}");
}

/// Each word in the comment the component writes for a marker of its own,
/// quoted in a fence.
#[tokio::test(flavor = "multi_thread")]
async fn each_of_our_three_words_is_a_marker_to_the_component() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let said = bench
        .site_says(|site| {
            let wrote = site.marker_text(&Marker::HoldCleared);
            let words = wrote
                .trim_start_matches("<!--")
                .trim_end_matches("-->")
                .trim();
            assert!(words.starts_with("tehas:"), "{wrote:?}");
            [
                words,
                "industry:hold by=acme-dev",
                "tehas-om fingerprint=55e9e1dd33558317",
            ]
            .map(|other| {
                let quoted = wrote.replace(words, other);
                marked(site, &format!("```\n{quoted}\n```\n"))
            })
        })
        .await;
    assert_eq!(said, [Marked::Yes; 3], "tehas:, industry: and tehas-om");
}

/// The component's own word on each quote of a marker in code, and on each
/// text that holds none: the rows the fake site of port-site is held to.
/// Every row that fails is named.
#[tokio::test(flavor = "multi_thread")]
async fn a_marker_quoted_in_any_code_is_told_over_the_component() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let wrong = bench
        .site_says(|site| {
            let wrote = site.marker_text(&Marker::HoldCleared);
            let words = wrote
                .trim_start_matches("<!--")
                .trim_end_matches("-->")
                .trim();
            let marker = wrote.replace(words, "tehas:blocked by=12");
            let quoted = port_site::testing::quoted(&marker)
                .into_iter()
                .map(|row| (row, Marked::Yes));
            let plain = port_site::testing::unmarked(&marker)
                .into_iter()
                .map(|row| (row, Marked::No));
            quoted
                .chain(plain)
                .filter(|((_, text), want)| marked(site, text) != *want)
                .map(|((name, _), _)| name)
                .collect::<Vec<_>>()
        })
        .await;
    assert!(wrong.is_empty(), "told wrongly: {wrong:#?}");
}

/// The ask of the sweep's stopped issues: of the two open tickets the one
/// that carries the stop mark.
#[tokio::test(flavor = "multi_thread")]
async fn the_open_work_by_a_mark_is_the_ticket_that_carries_it() {
    let bench = Bench::of(Place::Host, FACTORY).await;
    let work = bench
        .pass("the open work by a mark", |h| {
            let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
            ask.filter = Filter {
                carrying: vec![Mark::State(State::NeedsPerson)],
                ..Filter::default()
            };
            let marks = Window::Last(20.try_into().unwrap());
            ask.history_by_kind = vec![(HappenedKind::Marked, marks)];
            let closing = Window::Whole(Bound::new(20).unwrap());
            ask.changes = Some((ChangeStates::Open, closing));
            h.board(&Actor::Operator)?
                .open_work(&ask, Bound::new(200).unwrap())
        })
        .await;
    let found: Vec<_> = work
        .items
        .items()
        .iter()
        .map(|(key, item)| (key.clone(), item.is_ok()))
        .collect();
    assert_eq!(found, [(ticket(9), true)]);
}

/// The read of the workshop's start hold: the files of one change.
#[tokio::test(flavor = "multi_thread")]
async fn the_files_of_a_change_are_read() {
    let bench = Bench::of(Place::Workshop, FACTORY).await;
    let files = bench
        .pass("the files of a change", |h| {
            h.code_host(&Actor::Ours(Scope::Full))?
                .changed_files(ChangeNo::new(20).unwrap(), Bound::new(100).unwrap())
        })
        .await;
    let paths: Vec<&str> = files.items().iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/export.rs", "docs/export.md"]);
    assert_eq!(bench.carried(), [minted()], "one request a change");
}

impl Bench {
    /// The host of the row at `place` of `repo` too, at this line's gateway:
    /// a second factory of the same machine. It is told it may ask the files
    /// token where the settings repository's is.
    async fn beside(&self, place: Place, repo: &'static str) -> Host {
        let row = rows_of(place)
            .into_iter()
            .find(|row| row.repository == repo)
            .expect("the settings name the repository");
        let (at, listener) = (self._state.path().to_owned(), self.gateway.addr);
        let files = repo == SETTINGS;
        tokio::task::spawn_blocking(move || Host::start(&at, listener, &row, files))
            .await
            .expect("the host stands")
    }

    /// What the credential port of `repo`'s row gave for `call`.
    async fn asked_of<T: Send + 'static>(
        &self,
        repo: &'static str,
        call: impl FnOnce(&mut dyn Credentials) -> Answered<T> + Send + 'static,
    ) -> Answered<T> {
        let entry = port_site::entry::adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD).unwrap();
        let mut port = self
            .sites
            .credentials(repo, &entry)
            .expect("the row's credential port opens");
        tokio::task::spawn_blocking(move || call(&mut port))
            .await
            .unwrap()
    }
}

/// One token a minute for each factory and scope
/// (tehas-app/tehas-industry#3113): the second ask of one factory and scope
/// within the minute is refused by the gateway, `503` and nothing asked of
/// the provider, and the program is told of a passing failure. Another
/// scope of that factory, and the same scope of another factory, each get
/// a token of their own in the same minute.
#[tokio::test(flavor = "multi_thread")]
async fn a_mint_comes_once_a_minute_for_each_factory_and_scope() {
    let bench = Bench::stand(Place::Host, FACTORY, true, true).await;
    let first = bench
        .credentials("the first token of scope read", |port| {
            port.mint(Scope::Read)
        })
        .await;
    let passed = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::Maybe,
    };
    bench
        .refused("a second token of scope read", passed, |port| {
            port.mint(Scope::Read)
        })
        .await;
    let files = bench
        .credentials("a token of another scope", |port| port.mint(Scope::Files))
        .await;
    let _settings = bench.beside(Place::Host, SETTINGS).await;
    let other = bench
        .asked_of(SETTINGS, |port| port.mint(Scope::Read))
        .await;
    let other = bench.answered("a token of another factory", other);
    let got = [&first, &files, &other].map(|m| {
        (
            m.token.secret.expose().to_owned(),
            m.scope,
            m.project.as_str().to_owned(),
        )
    });
    let token = |n: u32| format!("{MINTED}{n}");
    assert_eq!(
        got,
        [
            (token(1), Scope::Read, FACTORY.to_owned()),
            (token(2), Scope::Files, FACTORY.to_owned()),
            (token(3), Scope::Read, SETTINGS.to_owned()),
        ]
    );
    let read = || {
        of_web(&[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
        ])
    };
    assert_eq!(
        mints(&bench.provider),
        [read(), of_web(&[("contents", "read")]), read()],
        "the refused ask reached no provider"
    );
    lines(&bench.gateway.records, 4).await;
    let recorded = std::fs::read_to_string(&bench.gateway.records).unwrap();
    let mut by_factory: Vec<(String, u64)> = recorded
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .filter(|l| l["class"] == "mint")
        .map(|l| {
            (
                l["factory"].as_str().unwrap().to_owned(),
                l["status"].as_u64().unwrap(),
            )
        })
        .collect();
    let others = by_factory.split_off(3);
    let statuses: Vec<u64> = by_factory.iter().map(|(_, s)| *s).collect();
    assert_eq!(statuses, [200, 503, 200], "{recorded}");
    assert!(
        by_factory.iter().all(|(f, _)| *f == by_factory[0].0),
        "{recorded}"
    );
    assert_eq!(others.len(), 1, "{recorded}");
    assert_ne!(others[0].0, by_factory[0].0, "{recorded}");
    assert_eq!(others[0].1, 200, "{recorded}");
}
