//! The calls about people over the program's socket (`src/inside/people.rs`),
//! asked with the pinned Interface's own client.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use interface_inside::{Call, PeopleError, Reads, SignedIn as SignedInHere};
use interface_model::hello::{Hello, OriginSite};
use interface_model::people::Secret;
use serde_json::json;
use tehas_ports::fake::World;
use tehas_ports::{
    Account, AccountId, AccountKind, AppFacts, AppMade, At, Credentials, Got, Login, Minted,
    Outcome, Passing, Pool, Realm, Report, Reports, Scope, Sent, SetupCode, SignInCode, SignedIn,
    Standing, Token, WebLink,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use workshop::Moment;
use workshop::web::{CredentialOpener, HomeRow};
use workshop_auth::{Person, TRADES_MAX};
use workshop_sync::ticket_chat::Setup;

use crate::inside::{FACTORY_SITE, PERSON, Workshop};
use crate::inside_reads::{GONE, READER, Rig, STRANGER, of, rig};
use crate::ports_fake::{Counted, PersonSite};
use crate::support::{FACTORY, LANDING, OFF, REPO};

/// Whom a call names, with what `reads` says to them of `f`.
async fn reads<const N: usize>(r: &Rig, f: &str, who: [&str; N]) -> [Reads; N] {
    let mut said = [Reads::Unsure; N];
    for (said, handle) in said.iter_mut().zip(who) {
        let call = if handle.is_empty() {
            Call::none()
        } else {
            of(handle)
        };
        *said = r.inside.reads(f, &call).await;
    }
    said
}

/// Nobody signed in reads a public repository and nothing else; a person what
/// the code host lets them; and a handle comes before the factory.
#[tokio::test]
async fn who_may_read_a_repository_is_one_word() {
    use Reads::{No, NoFactory, SignedOut, Yes};
    let r = rig(true).await;
    let who = ["", READER, "no-such"];
    assert_eq!(reads(&r, FACTORY, who).await, [Yes, Yes, SignedOut]);
    // A factory with no known repository has a list of its own, here none.
    assert_eq!(reads(&r, OFF, who).await, [No, No, SignedOut]);
    assert_eq!(reads(&r, "no-such", who).await, [No, NoFactory, SignedOut]);

    let r = rig(false).await;
    assert_eq!(reads(&r, FACTORY, who).await, [No, Yes, SignedOut]);
    r.persons.hide(true);
    assert_eq!(reads(&r, FACTORY, [STRANGER]).await, [No]);
    r.persons.hide(false);
    assert_eq!(reads(&r, FACTORY, [GONE]).await, [SignedOut]);
}

/// The answer to nobody signed in reads the same for a private repository, for
/// a factory with none and for a name that is no factory.
#[tokio::test]
async fn nobody_hears_the_same_of_all_that_is_not_public() {
    let r = rig(false).await;
    for f in [FACTORY, OFF, "no-such"] {
        let got = r.w.call("GET", &format!("/v1/people/reads/{f}")).await;
        assert_eq!(got, (200, br#"{"reads":"no"}"#.to_vec().into()), "{f}");
    }
}

/// What the code host does not say of a person is never a no and never a yes,
/// and is not asked again at once.
#[tokio::test]
async fn what_the_code_host_does_not_say_is_no_no() {
    let quiet = |why| Outcome::Unavailable {
        why,
        sent: Sent::Maybe,
    };
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: At::new(net::now() + 600),
    };
    for o in [quiet(Passing::Timeout), quiet(Passing::Unreachable), spent] {
        let r = rig(false).await;
        r.persons.facts_fail(Some(o.clone()));
        let (status, said) = word_of(&r, READER, FACTORY).await;
        assert_eq!((status, said), (200, json!({"reads": "unsure"})), "{o:?}");
        let said = reads(&r, FACTORY, [READER, ""]).await;
        assert_eq!(said, [Reads::Unsure, Reads::No], "{o:?}");
        let asked = r.persons.facts_asked();
        r.persons.facts_fail(None);
        let said = reads(&r, FACTORY, [READER, ""]).await;
        assert_eq!(said, [Reads::Unsure, Reads::No], "{o:?}");
        assert_eq!(r.persons.facts_asked(), asked, "{o:?}");
    }
}

/// What 27 answers the person of `handle` about `f`, as it is written.
async fn word_of(r: &Rig, handle: &str, f: &str) -> (u16, serde_json::Value) {
    let path = format!("/v1/people/reads/{f}");
    let (status, _, body) = r.w.call_as(handle, "GET", &path).await;
    (status, serde_json::from_slice(&body).unwrap())
}

/// [`word_of`], whose answer is a problem: its status, its kind and its title.
async fn refusal_of(r: &Rig, handle: &str, f: &str) -> (u16, String, String) {
    let (status, said) = word_of(r, handle, f).await;
    let text = |k: &str| said[k].as_str().unwrap_or_default().to_owned();
    assert!(said.get("reads").is_none(), "{said}");
    let kind = text("type").replace("urn:tehas:industry:", "");
    (status, kind, text("title"))
}

/// A person whom the code host refuses the question hears it as their page
/// does, for the factory it is about and no other. It is no word of who may
/// read and no end of their sign-in. A program that knows no such answer has
/// it as a doubt.
#[tokio::test]
async fn whom_the_code_host_refuses_hears_why() {
    for of_the_account in [false, true] {
        let r = rig(false).await;
        let forbidden = Some(Outcome::Forbidden);
        match of_the_account {
            true => r.persons.me_fails(forbidden),
            false => r.persons.facts_fail(forbidden),
        }
        let why = "GitHub does not let you read the repository";
        let want = (403, "forbidden".to_owned(), why.to_owned());
        assert_eq!(refusal_of(&r, READER, FACTORY).await, want);
        let asked = r.persons.facts_asked();
        assert_eq!(refusal_of(&r, READER, FACTORY).await, want);
        assert_eq!(r.persons.facts_asked(), asked, "it is asked again at once");
        assert_eq!(
            reads(&r, FACTORY, [READER, ""]).await,
            [Reads::Unsure, Reads::No]
        );
        for (handle, f, said) in [
            (READER, "no-such", "none"),
            (READER, OFF, "no"),
            ("", FACTORY, "no"),
            ("", "no-such", "no"),
        ] {
            let want = (200, json!({"reads": said}));
            assert_eq!(word_of(&r, handle, f).await, want, "{handle} {f}");
        }
        r.persons.facts_fail(None);
        r.persons.me_fails(None);
        r.inside.reads(FACTORY, &of(STRANGER)).await;
        let (status, _, _) = r.w.call_as(READER, "GET", "/v1/status").await;
        assert_eq!(status, 200, "their sign-in stands");
    }
}

/// A factory whose repository the workshop has no way to is said so to a person,
/// and to nobody signed in as every other that is not public.
#[tokio::test]
async fn a_factory_that_is_not_reached_is_told_to_a_person() {
    let r = rig(false).await;
    r.w.app.set_known(workshop_sync::Known {
        factories: [FACTORY, OFF].map(str::to_owned).into(),
        repos: [(FACTORY, REPO), (OFF, "acme/acme-api")]
            .map(|(f, repo)| (f.to_owned(), repo.to_owned()))
            .into(),
        endpoints: Vec::new(),
    });
    let why = "the workshop does not reach GitHub for this factory";
    let want = (503, "unavailable".to_owned(), why.to_owned());
    assert_eq!(refusal_of(&r, READER, OFF).await, want);
    let path = format!("/v1/live?factory={OFF}");
    let (status, _, body) = r.w.call_as(READER, "GET", &path).await;
    let live: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((status, &live["title"]), (503, &json!(why)));
    assert_eq!(
        reads(&r, OFF, [READER, ""]).await,
        [Reads::Unsure, Reads::No]
    );
    assert_eq!(reads(&r, FACTORY, [READER]).await, [Reads::Yes]);
    let none = (200, json!({"reads": "none"}));
    assert_eq!(word_of(&r, READER, "no-such").await, none);
}

/// Where the code host knows no account of the sign-in, asking again tells no
/// more, and the answer says so in a kind of its own. The kind tells it from
/// a factory that is not reached.
#[tokio::test]
async fn an_account_that_is_not_found_is_marked_as_no_way_to_tell() {
    let r = rig(false).await;
    r.persons.me_fails(Some(Outcome::NotFound));
    let (status, kind, title) = refusal_of(&r, READER, FACTORY).await;
    assert_eq!((status, kind.as_str()), (503, "no-way-to-tell"));
    assert_eq!(title, "GitHub finds no account for your sign-in");
    // Every other call that reads says the same, and a press says what each says in
    // doubt.
    let doubt = "What your account may do could not be checked. Try again in a moment.";
    for (method, path) in [
        ("GET", "/v1/live?factory=acme-web"),
        ("GET", "/v1/f/acme-web/milestones"),
        ("GET", "/v1/f/acme-web/waits"),
        ("POST", "/v1/f/acme-web/milestones"),
        ("POST", "/v1/f/acme-web/ticket/9/act"),
    ] {
        let (status, _, body) = r.w.call_as(READER, method, path).await;
        let said: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let (kind, title) = match method {
            "POST" => ("urn:tehas:industry:unsure", doubt),
            _ => ("urn:tehas:industry:no-way-to-tell", &*title),
        };
        let got = (status, &said["type"], &said["title"]);
        assert_eq!(got, (503, &json!(kind), &json!(title)), "{method} {path}");
    }
    assert_eq!(reads(&r, FACTORY, [READER]).await, [Reads::Unsure]);
}

/// A person is told `none` of a name that is no factory, in a word of its own.
#[tokio::test]
async fn a_person_is_told_which_name_is_no_factory() {
    let r = rig(false).await;
    for (f, handle, said) in [
        ("no-such", READER, "none"),
        ("no-such", STRANGER, "none"),
        ("no-such", "", "no"),
        (OFF, READER, "no"),
        (OFF, "", "no"),
    ] {
        let path = format!("/v1/people/reads/{f}");
        let want = format!(r#"{{"reads":"{said}"}}"#).into_bytes();
        let (status, _, body) = r.w.call_as(handle, "GET", &path).await;
        assert_eq!((status, body.to_vec()), (200, want), "{f} {handle}");
    }
}

/// Who asks waits eight seconds for the code host. Those who ask the same share
/// one question, and its answer is there for the next one.
#[tokio::test]
async fn a_slow_code_host_is_asked_once() {
    let r = std::sync::Arc::new(rig(false).await);
    let hold = r.persons.hold();
    // The clock moves by this test alone while a read waits.
    tokio::time::pause();
    let ask = || {
        let r = std::sync::Arc::clone(&r);
        tokio::spawn(async move { reads(&r, FACTORY, [READER]).await[0] })
    };
    let both = [ask(), ask()];
    let began = std::time::Instant::now();
    while r.persons.facts_asked() == 0 {
        assert!(began.elapsed() < Duration::from_secs(10), "nothing asked");
        tokio::task::yield_now().await;
    }
    settle().await;
    tokio::time::advance(Duration::from_millis(7900)).await;
    settle().await;
    assert!(both.iter().all(|asked| !asked.is_finished()));
    tokio::time::advance(Duration::from_millis(200)).await;
    // The clock stands at 8.1 seconds until each has heard.
    let began = std::time::Instant::now();
    while !both.iter().all(|asked| asked.is_finished()) {
        let waited = began.elapsed();
        assert!(waited < Duration::from_secs(10), "no word after 8 seconds");
        tokio::task::yield_now().await;
    }
    for asked in both {
        assert_eq!(asked.await.unwrap(), Reads::Unsure);
    }
    // One that comes meanwhile waits for the same question.
    let late = ask();
    settle().await;
    assert_eq!(r.persons.facts_asked(), 1);
    drop(hold);
    assert_eq!(late.await.unwrap(), Reads::Yes);
    tokio::time::resume();
    assert_eq!(reads(&r, FACTORY, [READER]).await, [Reads::Yes]);
    assert_eq!(r.persons.facts_asked(), 1);
}

/// Those who ask at once hear each their own answer.
#[tokio::test]
async fn each_hears_their_own_answer() {
    let r = rig(false).await;
    let hold = r.persons.hold();
    let one = async |handle| reads(&r, FACTORY, [handle]).await[0];
    let let_go = async {
        let began = std::time::Instant::now();
        while r.persons.facts_asked() < 2 {
            assert!(
                began.elapsed() < Duration::from_secs(5),
                "each person is asked of"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(hold);
    };
    let (reader, nobody, gone, ()) = tokio::join!(one(READER), one(""), one(GONE), let_go);
    let want = [Reads::Yes, Reads::No, Reads::SignedOut];
    assert_eq!([reader, nobody, gone], want);
}

/// Lets what is ready run, the socket's own work too.
async fn settle() {
    let began = std::time::Instant::now();
    while began.elapsed() < Duration::from_millis(100) {
        tokio::task::yield_now().await;
    }
}

/// A person whose token the code host takes no more hears `signed-out`, and
/// their sign-in is over.
#[tokio::test]
async fn a_refused_question_ends_the_sign_in() {
    let r = rig(false).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let ends = now.wall + 3600;
    let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), ends);
    let handle = people.open(person, now).unwrap();
    let asked = people.person(handle.expose(), now).unwrap();
    r.w.people.lock().unwrap().insert("asked".into(), asked);
    assert_eq!(reads(&r, FACTORY, ["asked"]).await, [Reads::SignedOut]);
    assert!(people.person(handle.expose(), now).is_none());
}

/// A refusal is of the token the question was asked with. It ends the sign-ins
/// of that person up to the question, and one made while it was under way stays.
#[tokio::test]
async fn a_sign_in_newer_than_a_refused_question_stays() {
    let r = rig(false).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let sign_in = || {
        let ends = now.wall + 3600;
        let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), ends);
        people.open(person, now).unwrap()
    };
    let lives = |handle: &redact::Secret| people.person(handle.expose(), now).is_some();
    let (asks, beside) = (sign_in(), sign_in());
    let asked = people.person(asks.expose(), now).unwrap();
    // It opened after the call looked the person up, and before the question.
    let between = sign_in();
    r.w.people.lock().unwrap().insert("asked".into(), asked);
    let wait = r.persons.hold();
    let meanwhile = async {
        while r.persons.facts_asked() == 0 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let newer = sign_in();
        drop(wait);
        newer
    };
    let (said, newer) = tokio::join!(reads(&r, FACTORY, ["asked"]), meanwhile);
    assert_eq!(said, [Reads::SignedOut]);
    assert!(!lives(&asks) && !lives(&beside) && !lives(&between));
    assert!(lives(&newer));
}

/// Two factories asked about at once are two questions, each with its own
/// answer, for a person and for nobody signed in.
#[tokio::test]
async fn each_factory_has_its_own_answer() {
    let (w, _) = Workshop::read().await;
    let repos = [(FACTORY, REPO), (OFF, "acme/acme-api")];
    let named = |(f, repo): (&str, &str)| (f.to_owned(), repo.to_owned());
    w.app.set_known(workshop_sync::Known {
        factories: BTreeSet::from([FACTORY.to_owned(), OFF.to_owned()]),
        repos: repos.map(named).into(),
        endpoints: Vec::new(),
    });
    let person = w.person.clone().unwrap();
    let site = |world: World| {
        let world = world.with_account(PERSON, AccountKind::Person, Standing::Read);
        let world = world.person(person.key(), PERSON);
        PersonSite::new(Counted::new(&world).site())
    };
    let (open, shut) = (site(World::new()), site(World::new().private()));
    shut.hide(true);
    let setup = |(f, repo): (&str, &str)| Setup {
        factory: f.into(),
        repo: repo.into(),
        tickets: settings::Tickets::Managed,
        markers: Default::default(),
        machine: Default::default(),
    };
    let sites = [(FACTORY, &open), (OFF, &shut)].map(|(f, s)| (f.to_owned(), s.site()));
    let sites = BTreeMap::from(sites);
    w.app.read_public_words(&sites).await;
    w.app.keep_tickets(repos.map(setup).into(), sites);
    w.people.lock().unwrap().insert(READER.to_owned(), person);
    let inside = interface_inside::Inside::new(&w.socket);
    let holds = (open.hold(), shut.hold());
    let let_go = async {
        // Until the person's questions are under way, beside the reads ahead,
        // or for as long as they take when they are not.
        let began = std::time::Instant::now();
        while open.facts_asked() < 2 || shut.facts_asked() < 2 {
            if began.elapsed() > Duration::from_secs(5) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(holds);
    };
    let (reader, nobody) = (of(READER), Call::none());
    let (a, b, c, d, ()) = tokio::join!(
        inside.reads(FACTORY, &reader),
        inside.reads(OFF, &reader),
        inside.reads(FACTORY, &nobody),
        inside.reads(OFF, &nobody),
        let_go
    );
    let want = [Reads::Yes, Reads::No, Reads::Yes, Reads::No];
    assert_eq!([a, b, c, d], want);
}

/// The answer to one request, written as it is, without the headers that are
/// of the moment.
async fn plain(addr: SocketAddr, ask: &str) -> String {
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(ask.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let end = tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut got)).await;
    end.expect("an answer that ends").unwrap();
    let got = String::from_utf8_lossy(&got);
    let moment = |l: &&str| {
        let l = l.to_ascii_lowercase();
        !["date:", "etag:", "set-cookie:", "location:"]
            .iter()
            .any(|h| l.starts_with(h))
    };
    got.lines().filter(moment).collect::<Vec<_>>().join("\n")
}

/// A workshop that was handed no socket answers the call to nobody. At the
/// people's address it reads as a call that there is not, in each spelling, on
/// each site, and whoever asks.
#[tokio::test]
async fn without_its_socket_the_call_is_nowhere() {
    let (w, cookie) = Workshop::unhanded().await;
    let far = 4_000_000_000;
    let person = Person::signed_in("person-3".into(), "9".into(), "made-up".into(), far);
    let handle = w.app.people().open(person, Moment::now()).unwrap();
    let handle = format!("x-industry-person: {}\r\n", handle.expose());
    let cookie = format!("cookie: {cookie}\r\n");
    let both = format!("{cookie}{handle}");
    let spelled: [fn(&str) -> String; 14] = [
        |word| format!("/v1/people/{word}/{FACTORY}"),
        |word| format!("/v1/people/{word}/{FACTORY}/"),
        |word| format!("/v1/people/{word}/{FACTORY}?f={FACTORY}"),
        |word| format!("//v1/people/{word}/{FACTORY}"),
        |word| format!("/v1//people/{word}/{FACTORY}"),
        |word| format!("/V1/People/{word}/{FACTORY}"),
        |word| format!("/%761/people/{word}/{FACTORY}"),
        |word| format!("/v1%2Fpeople%2F{word}%2F{FACTORY}"),
        |word| format!("/x/../v1/people/{word}/{FACTORY}"),
        |word| format!("/v1/public/../people/{word}/{FACTORY}"),
        |word| format!("/v1/public/v1/people/{word}/{FACTORY}"),
        |word| format!("/people/{word}/{FACTORY}"),
        |word| format!("/f/{FACTORY}/v1/people/{word}/{FACTORY}"),
        |word| format!("http://ui.sock/v1/people/{word}/{FACTORY}"),
    ];
    for host in [
        LANDING,
        "chat.example.org",
        FACTORY_SITE,
        "acme-web-host.example.org",
        "ui.sock",
    ] {
        for with in ["", &cookie, &handle, &both] {
            for path in spelled {
                for method in ["GET", "HEAD", "POST"] {
                    let ask = |word: &str| {
                        let path = path(word);
                        format!(
                            "{method} {path} HTTP/1.1\r\nhost: {host}\r\n{with}\
                             content-length: 0\r\nconnection: close\r\n\r\n"
                        )
                    };
                    let said = plain(w.addr, &ask("reads")).await;
                    let none = plain(w.addr, &ask("words")).await;
                    let asked = format!("{method} {} on {host}", path("reads"));
                    assert!(said.starts_with("HTTP/1.1 "), "{asked}");
                    assert!(!said.contains(r#"{"reads""#), "{asked}: {said}");
                    assert_eq!(said.replace("reads", "words"), none, "{asked}");
                }
            }
        }
    }
    // Nothing listens where its socket would be.
    assert!(!w.socket.exists());
}

/// What the home row's adapter answers a trade.
type Answer = Box<dyn Fn(&str) -> Got<SignedIn> + Send + Sync>;

/// The home row, whose adapter answers a code by `answer`, once `gate` lets it.
pub(crate) struct Row {
    takes: AtomicBool,
    looks: AtomicU32,
    answer: Answer,
    gate: (Mutex<bool>, Condvar),
    /// Each trade: the code, and the address it came back to.
    asked: Mutex<Vec<(String, String)>>,
}

/// Lets every trade of a row go on when it is dropped.
struct Gate(Arc<Row>);

impl Drop for Gate {
    fn drop(&mut self) {
        *self.0.gate.0.lock().unwrap() = false;
        self.0.gate.1.notify_all();
    }
}

impl Row {
    fn of(answer: impl Fn(&str) -> Got<SignedIn> + Send + Sync + 'static) -> Arc<Row> {
        Arc::new(Row {
            takes: AtomicBool::new(true),
            looks: AtomicU32::new(0),
            answer: Box::new(answer),
            gate: Default::default(),
            asked: Mutex::default(),
        })
    }

    /// One that takes the code "good" for `login` and refuses each other.
    pub(crate) fn good() -> Arc<Row> {
        Row::of(|code| match code {
            "good" => Ok(signed_in("person-3", Some("9"), FAR)),
            _ => Err(Outcome::Forbidden),
        })
    }

    fn shut(self: &Arc<Self>) -> Gate {
        *self.gate.0.lock().unwrap() = true;
        Gate(Arc::clone(self))
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

const FAR: i64 = 4_000_000_000;
const TOKEN: &str = "hush-token";
/// A state as the program makes it.
pub(crate) const STATE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn signed_in(login: &str, account: Option<&str>, ends: i64) -> SignedIn {
    let mut who = Account::new(Realm::CodeHost, Login::new(login), AccountKind::Person);
    who.id = account.map(AccountId::new);
    SignedIn::new(
        who,
        Token::new(tehas_ports::Secret::new(TOKEN), At::new(ends)),
    )
}

/// The row as the workshop opens it.
struct Opener(Arc<Row>);

impl CredentialOpener for Opener {
    fn open(&self) -> Result<Box<dyn Credentials>, String> {
        if !self.0.takes.load(SeqCst) {
            return Err("the row's sockets do not stand".to_owned());
        }
        Ok(Box::new(Port(Arc::clone(&self.0))))
    }

    fn home_row(&self) -> HomeRow {
        self.0.looks.fetch_add(1, SeqCst);
        match self.0.takes.load(SeqCst) {
            true => HomeRow::Takes,
            false => HomeRow::Starting,
        }
    }
}

struct Port(Arc<Row>);

impl Reports for Port {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        Err(Outcome::Forbidden)
    }
}

impl Credentials for Port {
    fn app(&mut self) -> Got<AppFacts> {
        Err(Outcome::Forbidden)
    }
    fn is_group(&mut self, _: &Login) -> Got<bool> {
        Err(Outcome::Forbidden)
    }
    fn mint(&mut self, _: Scope) -> Got<Minted> {
        Err(Outcome::Forbidden)
    }
    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        let asked = (code.as_str().to_owned(), back.as_str().to_owned());
        self.0.asked.lock().unwrap().push(asked);
        let shut = self.0.gate.0.lock().unwrap();
        drop(self.0.gate.1.wait_while(shut, |shut| *shut).unwrap());
        (self.0.answer)(code.as_str())
    }
    fn app_made(&mut self, _: &SetupCode) -> Got<AppMade> {
        Err(Outcome::Forbidden)
    }
}

/// A workshop that signs people in through `row`.
pub(crate) async fn door(row: &Arc<Row>) -> Rig {
    let r = rig(false).await;
    // The made-up site knows no one who signs in here. It hides its
    // repository from them, where it would refuse their token.
    r.persons.hide(true);
    r.w.app.sign_in_via("client-id".into());
    r.w.app.credential_via(Arc::new(Opener(Arc::clone(row))));
    r
}

/// The landing site, as `hello` names it.
pub(crate) fn landing() -> String {
    format!("https://{LANDING}")
}

impl Rig {
    async fn exchange(&self, code: &str) -> Result<SignedInHere, PeopleError> {
        let code = Secret::new(code);
        self.inside.exchange(&landing(), &code, &Call::none()).await
    }
}

/// The status and the title of a refusal.
fn refused<T: std::fmt::Debug>(got: Result<T, PeopleError>) -> (u16, String) {
    match got {
        Err(PeopleError::Refused(r)) => (r.status().as_u16(), r.title().unwrap_or("").to_owned()),
        got => panic!("no refusal: {got:?}"),
    }
}

const FAILED: &str = "The sign-in did not finish. Try again.";
const FULL: &str = "There is no room for another sign-in now. Try again later.";
const BUSY: &str = "Many sign-ins are under way. Try again in a moment.";

/// A person signs in with the pinned program's own calls, is known by the handle
/// alone, and is nobody after the sign-out.
#[tokio::test]
async fn a_person_signs_in_and_out() {
    let row = Row::good();
    let r = door(&row).await;
    let hello: Hello = serde_json::from_slice(&r.w.call("GET", "/v1/hello").await.1).unwrap();
    let (host, site) = (&hello.adapter.web_host, landing());
    let (state, call) = (Secret::new(STATE), Call::none());
    let link = r.inside.sign_in_link(host, &site, &state, &call);
    let link = link.await.unwrap();
    let back = format!("{}/auth/callback", landing());
    assert!(link.expose().contains(STATE));
    let form = back.replace(':', "%3A").replace('/', "%2F");
    assert!(link.expose().contains(&form), "the way back");
    let code_host = "https://github.com/login/oauth/authorize?";
    assert!(link.expose().starts_with(code_host));
    assert!(link.expose().contains("client_id=client-id"));

    let who = r.exchange("good").await.unwrap();
    assert_eq!((who.login.as_str(), who.ends_at), ("person-3", Some(FAR)));
    assert_eq!(who.account.as_deref(), Some("9"));
    assert_eq!(*row.asked.lock().unwrap(), [("good".to_owned(), back)]);
    let people = r.w.app.people();
    let person = people.person(who.handle.expose(), Moment::now()).unwrap();
    assert_eq!((person.token(), person.account()), (TOKEN, "9"));
    assert_ne!(person.key(), who.handle.expose());

    let other = r.exchange("good").await.unwrap();
    assert_ne!(other.handle.expose(), who.handle.expose());
    let call = Call::none().person(who.handle.clone());
    assert_eq!(r.inside.reads(FACTORY, &call).await, Reads::No);
    for _ in 0..2 {
        r.inside.sign_out(&call).await.unwrap();
        assert_eq!(r.inside.reads(FACTORY, &call).await, Reads::SignedOut);
    }
    let call = Call::none().person(other.handle);
    assert_eq!(r.inside.reads(FACTORY, &call).await, Reads::No);
}

/// A sign-out says nothing of the handle, and one that names none is refused.
#[tokio::test]
async fn a_sign_out_answers_the_same_for_every_handle() {
    let r = door(&Row::good()).await;
    let who = r.exchange("good").await.unwrap();
    let handle = who.handle.expose();
    let people = r.w.app.people();
    let sent = async |lines: &str| {
        let ask = format!(
            "DELETE /v1/people HTTP/1.1\r\nhost: ui.sock\r\nconnection: close\r\n{lines}\r\n"
        );
        let mut s = tokio::net::UnixStream::connect(&r.w.socket).await.unwrap();
        s.write_all(ask.as_bytes()).await.unwrap();
        let mut got = String::new();
        s.read_to_string(&mut got).await.unwrap();
        got
    };
    assert!(sent("").await.starts_with("HTTP/1.1 401 "));
    for odd in ["no-such", "", &handle.to_uppercase()] {
        let said = sent(&format!("x-industry-person: {odd}\r\n")).await;
        assert!(said.starts_with("HTTP/1.1 204 "), "{said}");
    }
    assert!(people.person(handle, Moment::now()).is_some());
    let said = sent(&format!(
        "x-industry-person: no-such\r\nx-industry-person: {handle}\r\n"
    ))
    .await;
    assert!(said.starts_with("HTTP/1.1 204 "), "{said}");
    assert!(people.person(handle, Moment::now()).is_none());
}

/// Only the two sites that sign in at the code host do, each spelled as `hello`
/// spells it; and a state or a code is a word of letters and digits.
#[tokio::test]
async fn a_sign_in_begins_on_its_own_sites_alone() {
    let row = Row::good();
    let r = door(&row).await;
    let ask = async |call: &str, body: String| {
        let (status, body) = r.w.post(&format!("/v1/people/{call}"), body).await;
        (status, String::from_utf8(body.to_vec()).unwrap())
    };
    let of = |site: &str, word: &str, value: &str| json!({"site": site, word: value}).to_string();
    let site = landing();
    for odd in [
        format!("{site}/"),
        format!("{site}:443"),
        format!("{site}:8443"),
        format!("{site}.example.net"),
        format!("https://person-1@{LANDING}"),
        format!("http://{LANDING}"),
        format!("https://{}", LANDING.to_uppercase()),
        format!("https://{FACTORY_SITE}"),
        format!("https://host-{FACTORY_SITE}"),
        LANDING.to_owned(),
        String::new(),
    ] {
        for (call, word, value) in [("link", "state", STATE), ("exchange", "code", "good")] {
            let (status, said) = ask(call, of(&odd, word, value)).await;
            assert_eq!(status, 400, "{odd}");
            assert!(said.contains("This site signs nobody in."), "{said}");
        }
    }
    let long = "a".repeat(256);
    for (call, word, good) in [("link", "state", &STATE[..16]), ("exchange", "code", "x")] {
        for odd in [
            "",
            "a b",
            "a%20b0123456789abc",
            "a&b=0123456789abc",
            &format!("{long}a"),
        ] {
            let (status, said) = ask(call, of(&site, word, odd)).await;
            assert_eq!(status, 400, "{word}");
            assert!(odd.is_empty() || !said.contains(odd));
        }
        for fits in [good, &long] {
            assert_ne!(ask(call, of(&site, word, fits)).await.0, 400, "{word}");
        }
    }
    assert_eq!(ask("link", of(&site, "state", &STATE[..15])).await.0, 400);
    let traded = row.asked();
    for body in [
        String::new(),
        "{}".to_owned(),
        format!(r#"{{"site":"{site}","code":7}}"#),
        of(&site, "code", "good") + &" ".repeat(8 << 10),
    ] {
        let (status, said) = ask("exchange", body).await;
        assert_eq!(
            (status, said.contains("does not read")),
            (400, true),
            "{said}"
        );
    }
    assert_eq!(row.asked(), traded);
}

/// Each site that signs in has its own way back, in the address of the code
/// host and in the trade, and the state goes over whole.
#[tokio::test]
async fn each_site_signs_in_with_its_own_way_back() {
    let row = Row::good();
    let r = door(&row).await;
    let hello: Hello = serde_json::from_slice(&r.w.call("GET", "/v1/hello").await.1).unwrap();
    let mut backs = Vec::new();
    for of in [OriginSite::Landing, OriginSite::Chat] {
        let site = hello.origins.iter().find(|o| o.site == of);
        let site = &site.expect("it has a site").origin;
        let (state, code, call) = (Secret::new(STATE), Secret::new("good"), Call::none());
        let host = &hello.adapter.web_host;
        let link = r.inside.sign_in_link(host, site, &state, &call);
        let link = link.await.unwrap();
        let of = |name: &str| {
            let (_, query) = link.expose().split_once('?').expect("a query");
            let mut its = query.split('&').filter_map(|p| p.split_once('='));
            let value = its.find(|(k, _)| *k == name).expect("it is there").1;
            value.replace("%3A", ":").replace("%2F", "/")
        };
        let back = format!("{site}/auth/callback");
        assert_eq!(
            (of("redirect_uri"), of("state")),
            (back.clone(), STATE.to_owned())
        );
        r.inside.exchange(site, &code, &call).await.unwrap();
        backs.push(("good".to_owned(), back));
    }
    assert_ne!(backs[0], backs[1]);
    assert_eq!(*row.asked.lock().unwrap(), backs);
}

/// Each way a sign-in fails has its status, and leaves nobody signed in.
#[tokio::test]
async fn a_sign_in_that_fails_says_why() {
    let quiet = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    let soon = net::now() + 30;
    let answers: [(Got<SignedIn>, u16); 6] = [
        (Err(Outcome::Forbidden), 403),
        (Err(quiet), 503),
        (Ok(signed_in("person-3", None, FAR)), 503),
        (Ok(signed_in("person-3", Some(""), FAR)), 503),
        (Ok(signed_in("person 3", Some("9"), FAR)), 503),
        (Ok(signed_in("person-3", Some("9"), soon)), 503),
    ];
    for (answer, status) in answers {
        let r = door(&Row::of(move |_| answer.clone())).await;
        let got = refused(r.exchange("good").await);
        assert_eq!(got, (status, FAILED.to_owned()));
        assert_eq!(r.w.app.people().count(), 0);
    }
}

/// A row whose host is not up yet is said before anybody goes to the code host,
/// from one look for all who ask.
#[tokio::test]
async fn a_sign_in_waits_for_its_row() {
    let row = Row::good();
    row.takes.store(false, SeqCst);
    let r = door(&row).await;
    let (site, state) = (landing(), Secret::new(STATE));
    let call = Call::none();
    let link = || r.inside.sign_in_link("github.com", &site, &state, &call);
    let (one, two) = tokio::join!(link(), link());
    for got in [one, two] {
        let (status, said) = refused(got);
        assert_eq!(
            (status, said.contains("is starting")),
            (503, true),
            "{said}"
        );
    }
    assert_eq!(row.looks.load(SeqCst), 1);
    assert_eq!(refused(r.exchange("good").await), (503, FAILED.to_owned()));
}

/// The web and the program trade codes in the same places. A trade keeps
/// its place until it ends, also when nobody waits for it any more, and whoever
/// then comes keeps their code.
#[tokio::test]
async fn the_program_trades_in_the_places_of_the_web() {
    let row = Row::good();
    let r = Arc::new(door(&row).await);
    let gate = row.shut();
    let mut trades = tokio::task::JoinSet::new();
    for _ in 0..TRADES_MAX {
        let r = Arc::clone(&r);
        trades.spawn(async move { r.exchange("good").await });
    }
    until(|| row.asked() == TRADES_MAX).await;
    trades.shutdown().await;
    assert_eq!(refused(r.exchange("good").await), (503, BUSY.to_owned()));
    let auth = r.w.auth.clone().unwrap();
    assert!(auth.trade(None).is_none(), "the web has no other");
    assert_eq!(row.asked(), TRADES_MAX);
    drop(gate);
    until(|| auth.trade(None).is_some()).await;
    assert_eq!(r.w.app.people().count(), 0, "nobody asked for them");
    assert!(r.exchange("good").await.is_ok());
}

/// A trade gives its place back however it ends: with a person, with a code
/// that is refused, and when it breaks off. A call with no code has none. More
/// of each come than there are places, one after another.
#[tokio::test]
async fn a_place_comes_back_however_the_trade_ends() {
    let row = Row::of(|code| match code {
        "good" => Ok(signed_in("person-3", Some("9"), FAR)),
        "breaks" => panic!("the test's own panic"),
        _ => Err(Outcome::Forbidden),
    });
    let r = door(&row).await;
    let more = 2 * TRADES_MAX;
    for (code, want, trades) in [
        ("good", 200, more),
        ("refused", 403, more),
        ("breaks", 503, more),
        ("", 400, 0),
    ] {
        let exchange = async |code: &str| {
            let body = json!({"site": landing(), "code": code}).to_string();
            r.w.post("/v1/people/exchange", body).await.0
        };
        let (asked, people) = (row.asked(), r.w.app.people().count());
        for n in 0..more {
            assert_eq!(exchange(code).await, want, "{code:?}, {n}");
        }
        assert_eq!(row.asked() - asked, trades, "{code:?}");
        if want != 200 {
            assert_eq!(r.w.app.people().count(), people, "{code:?}");
        }
        assert_eq!(exchange("good").await, 200, "after {code:?}");
    }
}

/// A trade is waited for forty seconds.
#[tokio::test]
async fn a_trade_is_waited_for_in_its_time() {
    let row = Row::good();
    let r = Arc::new(door(&row).await);
    let gate = row.shut();
    let asking = {
        let r = Arc::clone(&r);
        tokio::spawn(async move { r.exchange("good").await })
    };
    until(|| row.asked() == 1).await;
    // The clock moves by this test alone while the trade waits.
    tokio::time::pause();
    settle().await;
    tokio::time::advance(Duration::from_millis(39_000)).await;
    settle().await;
    assert!(!asking.is_finished());
    tokio::time::advance(Duration::from_millis(1100)).await;
    settle().await;
    assert!(asking.is_finished());
    tokio::time::resume();
    assert_eq!(refused(asking.await.unwrap()), (503, FAILED.to_owned()));
    drop(gate);
    let auth = r.w.auth.clone().unwrap();
    let places = || {
        (0..TRADES_MAX)
            .map(|_| auth.trade(None))
            .collect::<Option<Vec<_>>>()
    };
    until(|| places().is_some()).await;
    assert_eq!(r.w.app.people().count(), 0);
}

/// With every sign-in the workshop holds taken, one more is refused before its
/// code is sent.
#[tokio::test]
async fn a_full_house_keeps_the_code() {
    let row = Row::good();
    let r = door(&row).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let mut last = None;
    for n in 0..8192 {
        let person = Person::signed_in("person-4".into(), n.to_string(), "made-up".into(), FAR);
        last = Some(people.open(person, now).unwrap());
    }
    assert_eq!(refused(r.exchange("good").await), (503, FULL.to_owned()));
    assert_eq!(row.asked(), 0);
    people.end(last.unwrap().expose());
    assert!(r.exchange("good").await.is_ok());
}

/// An account that has as many sign-ins as it may changes its oldest for a new
/// one, also when the workshop holds no more.
#[tokio::test]
async fn a_full_house_lets_an_account_change_its_oldest() {
    let row = Row::good();
    let r = door(&row).await;
    let (people, now) = (r.w.app.people(), Moment::now());
    let open = |account: String| {
        let person = Person::signed_in("person-4".into(), account, "made-up".into(), FAR);
        people.open(person, now).unwrap()
    };
    // Account 9 is the one of the code "good".
    let its: Vec<_> = (0..32).map(|_| open("9".to_owned())).collect();
    for n in 32..8192 {
        open(format!("1{n}"));
    }
    let who = r.exchange("good").await.unwrap();
    let live = |handle: &str| people.person(handle, Moment::now()).is_some();
    assert!(live(who.handle.expose()));
    assert_eq!(its.iter().filter(|h| live(h.expose())).count(), 31);
    assert_eq!(people.count(), 8192);
}

/// With no factory there is no home row to sign in through, and the person is
/// not told to wait for one that starts.
#[tokio::test]
async fn a_workshop_with_no_factory_says_so() {
    let r = rig(false).await;
    r.w.app.sign_in_via("client-id".into());
    let (site, state, call) = (landing(), Secret::new(STATE), Call::none());
    let link = r.inside.sign_in_link("github.com", &site, &state, &call);
    let (status, said) = refused(link.await);
    assert_eq!(
        (status, said.contains("has no factory")),
        (503, true),
        "{said}"
    );
}

/// A workshop that was not told its client id sends nobody to the code host.
#[tokio::test]
async fn a_workshop_with_no_client_id_signs_nobody_in() {
    let r = rig(false).await;
    r.w.app.credential_via(Arc::new(Opener(Row::good())));
    let (site, state, call) = (landing(), Secret::new(STATE), Call::none());
    let link = r.inside.sign_in_link("github.com", &site, &state, &call);
    assert_eq!(refused(link.await), (503, FAILED.to_owned()));
}

/// The look at the home row and the trade have threads of their own: with the
/// pool of the passes full, a person signs in through the program.
#[tokio::test]
async fn a_person_signs_in_while_the_passes_wait() {
    let r = door(&Row::good()).await;
    let (free, wait) = std::sync::mpsc::channel::<()>();
    let wait = Arc::new(Mutex::new(wait));
    for _ in 0..600 {
        let wait = Arc::clone(&wait);
        tokio::task::spawn_blocking(move || {
            let _ = wait.lock().unwrap().recv();
        });
    }
    let pass = tokio::task::spawn_blocking(|| ());
    let pass = tokio::time::timeout(Duration::from_millis(200), pass).await;
    let (site, state, call) = (landing(), Secret::new(STATE), Call::none());
    let link = r.inside.sign_in_link("github.com", &site, &state, &call);
    let link = link.await.map(|_| ());
    let who = r.exchange("good").await.map(|_| ());
    drop(free);
    assert!(pass.is_err(), "the pool is full");
    assert!(link.is_ok() && who.is_ok(), "{link:?} {who:?}");
}

/// The first page's questions are under way when a sign-in is answered.
#[tokio::test]
async fn a_sign_in_begins_the_first_page_s_questions() {
    let r = door(&Row::good()).await;
    r.exchange("good").await.unwrap();
    until(|| r.persons.facts_asked() > 0).await;
}

async fn until(what: impl Fn() -> bool) {
    let met = async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(20), met)
        .await
        .expect("it comes");
}
