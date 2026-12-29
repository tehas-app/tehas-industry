//! `/v1/relay/<annex>/<path>` on the program's socket (`src/inside/relay.rs`):
//! asked byte by byte, of an annex that keeps every byte it hears. What the
//! annex is told, what the program is answered, and when the annex is not
//! asked at all.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};
use tokio::sync::broadcast;
use workshop::web::ViewListAnnexes;
use workshop::{AnnexAccess, Moment};
use workshop_auth::Person;
use workshop_sync::Known;

use crate::annex_door::settings_with;
use crate::inside::Workshop;
use crate::inside_reads::{GONE, SECOND, STRANGER};
use crate::support::{FACTORY, OFF, REPO};

const KEY: &str = "memo-key-made-up";
/// Longer than any of these waits takes when all is well.
pub(crate) const SOON: Duration = Duration::from_secs(20);
/// One piece of a stream.
pub(crate) const PIECE: &str = "data: one\n\n";

/// What the annex does with a call it has read.
#[derive(Clone)]
pub(crate) enum Does {
    Say(String),
    /// Closes with no answer.
    Cut,
    /// Says nothing but what the test gives it.
    Wait,
    /// Opens a stream, and sends what the test gives it.
    Stream,
}

/// An annex at its own address, which keeps the bytes of every call.
pub(crate) struct Annex {
    at: SocketAddr,
    does: Arc<Mutex<Does>>,
    heard: Arc<Mutex<Vec<String>>>,
    /// The connections that were closed under a stream or a wait.
    closed: Arc<AtomicUsize>,
    pub(crate) pieces: broadcast::Sender<String>,
    pub(crate) serves: tokio::task::JoinHandle<()>,
}

impl Annex {
    pub(crate) async fn new() -> Annex {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let does = Arc::new(Mutex::new(Does::Say(json(200, "{}"))));
        let (heard, closed) = (Arc::default(), Arc::default());
        let pieces = broadcast::channel(64).0;
        let (d, h, c, p) = (
            Arc::clone(&does),
            Arc::clone(&heard),
            Arc::clone(&closed),
            pieces.clone(),
        );
        let serves = tokio::spawn(async move {
            while let Ok((s, _)) = listener.accept().await {
                let (d, h, c) = (Arc::clone(&d), Arc::clone(&h), Arc::clone(&c));
                tokio::spawn(answered(s, d, h, c, p.subscribe()));
            }
        });
        Annex {
            at,
            does,
            heard,
            closed,
            pieces,
            serves,
        }
    }

    pub(crate) fn does(&self, what: Does) {
        *self.does.lock().unwrap() = what;
    }

    /// The calls since the last look.
    pub(crate) fn heard(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.lock().unwrap())
    }

    pub(crate) async fn has_heard(&self) {
        until("the annex to hear a call", || {
            !self.heard.lock().unwrap().is_empty()
        })
        .await;
    }

    pub(crate) async fn has_closed(&self, n: usize) {
        until("the annex's connections to close", || {
            self.closed.load(Ordering::SeqCst) >= n
        })
        .await;
    }
}

async fn answered(
    mut s: TcpStream,
    does: Arc<Mutex<Does>>,
    heard: Arc<Mutex<Vec<String>>>,
    closed: Arc<AtomicUsize>,
    mut pieces: broadcast::Receiver<String>,
) {
    let mut call = Vec::new();
    while !whole(&call) {
        if s.read_buf(&mut call).await.unwrap_or(0) == 0 {
            return;
        }
    }
    heard.lock().unwrap().push(String::from_utf8(call).unwrap());
    let does = does.lock().unwrap().clone();
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    match does {
        Does::Say(answer) => {
            let _ = s.write_all(answer.as_bytes()).await;
            return;
        }
        Does::Cut => return,
        Does::Wait => {}
        Does::Stream => s.write_all(head.as_bytes()).await.unwrap(),
    }
    let mut nothing = [0; 1];
    loop {
        tokio::select! {
            got = s.read(&mut nothing) => {
                assert_eq!(got.unwrap_or(0), 0);
                break;
            }
            piece = pieces.recv() => match piece.as_deref() {
                Ok("end") | Err(_) => return,
                Ok(piece) => if s.write_all(piece.as_bytes()).await.is_err() {
                    break;
                },
            }
        }
    }
    closed.fetch_add(1, Ordering::SeqCst);
}

/// Whether `call` has its head and the body the head names.
fn whole(call: &[u8]) -> bool {
    let text = String::from_utf8_lossy(call);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = header(head, "content-length").map_or(0, |n| n.parse().unwrap());
    body.len() >= length
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut all = head.lines().filter_map(|l| l.split_once(": "));
    all.find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

pub(crate) async fn until(what: &str, is: impl Fn() -> bool) {
    let waits = async {
        while !is() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let came = tokio::time::timeout(SOON, waits).await;
    came.unwrap_or_else(|_| panic!("waited too long for {what}"));
}

pub(crate) fn typed(status: u16, kind: &str, body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {length}\r\n\
         connection: close\r\n\r\n{body}"
    )
}

pub(crate) fn json(status: u16, body: &str) -> String {
    typed(status, "application/json", body)
}

struct Rig {
    r: crate::inside_reads::Rig,
    memo: Annex,
    dir: TestDir,
    /// The person who reads the repository, and a handle of theirs.
    person: Person,
    handle: String,
}

/// A workshop whose one repository is private, with `memo` served, pinned, on
/// for [`FACTORY`] and open. Beside it `notes` has no address industry could
/// ask it at, `plans` has no open door and `third` has no release.
async fn rig() -> Rig {
    rig_on(&[FACTORY]).await
}

/// [`rig`] with `memo` on for `on`.
async fn rig_on(on: &[&str]) -> Rig {
    rig_where(on, &ALL, None).await
}

/// [`rig_on`], where the settings have the annexes of `own` on for [`FACTORY`], and
/// `notes`, if it is given, has a door too.
async fn rig_where(on: &[&str], own: &[&str], notes: Option<&Annex>) -> Rig {
    let memo = Annex::new().await;
    let dir = TestDir::new("inside-relay");
    let read = registered(&memo, &dir, on, own, notes).await;
    let r = crate::inside_reads::rig_of(read, false).await;
    let person = r.w.person.clone().unwrap();
    let handle = open(&r, &person);
    Rig {
        r,
        memo,
        dir,
        person,
        handle,
    }
}

/// The annexes that the settings of these tests register.
const ALL: [&str; 5] = ["obeya", "memo", "notes", "plans", "third"];

/// The workshop of [`rig_on`], with its settings in `dir`, and the session of
/// its person.
pub(crate) async fn with_annexes(memo: &Annex, dir: &TestDir, on: &[&str]) -> (Workshop, String) {
    registered(memo, dir, on, &ALL, None).await
}

/// [`with_annexes`], where the settings have the annexes of `own` on, and `notes`
/// has a door if it is given.
async fn registered(
    memo: &Annex,
    dir: &TestDir,
    on: &[&str],
    own: &[&str],
    notes: Option<&Annex>,
) -> (Workshop, String) {
    settings_with(dir, &ALL[1..], Some(own));
    let repo = dir.join("repo");
    std::fs::write(repo.join("release.pub"), b"key").unwrap();
    let file = repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    for (slot, annex) in ["memo", "notes", "plans"].into_iter().enumerate() {
        let (entry, slot) = (format!("[annex.{annex}]\n"), slot + 1);
        text = text.replace(
            &entry,
            &format!("{entry}slot = {slot}\nlisten = \"0.0.0.0:850{slot}\"\n"),
        );
        text.push_str(&format!(
            "\n[annex.{annex}.release]\ntag = \"v1.0.0\"\nkey = \"release.pub\"\n"
        ));
    }
    std::fs::write(&file, text).unwrap();
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));
    // No list of an annex's views is asked for here.
    let nowhere = SocketAddr::from(([127, 0, 0, 1], 9));
    let annexes = ViewListAnnexes::of(&s, &repo);
    let read = Workshop::read_with_lists(&[FACTORY, SECOND], annexes, nowhere).await;
    let access = |name: &str| AnnexAccess::new(format!("http://{name}.tehas"), [FACTORY.into()]);
    read.0.app.annexes_with(BTreeMap::from([
        (
            "memo".into(),
            AnnexAccess::new("http://memo.tehas".into(), on.iter().map(|f| (*f).into()))
                .with_door(memo.at, KEY.into()),
        ),
        (
            "notes".into(),
            match notes {
                Some(notes) => access("notes").with_door(notes.at, KEY.into()),
                None => access("notes"),
            },
        ),
        (
            "third".into(),
            access("third").with_door(memo.at, KEY.into()),
        ),
    ]));
    read
}

/// Makes [`SECOND`] a factory with a repository, which the person reads too.
fn know_the_second(rig: &Rig) {
    rig.r.w.app.set_known(Known {
        factories: [FACTORY, OFF, SECOND].map(str::to_owned).into(),
        repos: [(FACTORY, REPO), (SECOND, "acme/second")]
            .map(|(f, repo)| (f.to_owned(), repo.to_owned()))
            .into(),
        endpoints: Vec::new(),
    });
}

pub(crate) fn open(r: &crate::inside_reads::Rig, person: &Person) -> String {
    let handle = r.w.app.people().open(person.clone(), Moment::now());
    handle.unwrap().expose().to_owned()
}

/// What the program is answered.
#[derive(Debug)]
struct Got {
    status: u16,
    head: String,
    body: String,
}

impl Got {
    fn of(bytes: &[u8]) -> Got {
        let text = String::from_utf8_lossy(bytes);
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head.split(' ').nth(1).unwrap_or_default();
        Got {
            status: status.parse().unwrap_or_else(|_| panic!("{text}")),
            head: head.to_owned(),
            body: body.to_owned(),
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        header(&self.head, name)
    }

    /// The answer in a word: industry's own, the annex's status or the kind of
    /// a problem. Two of them at once are all in it.
    fn says(&self) -> String {
        let mut said = self.status.to_string();
        if let Some(word) = self.header("x-industry-relay") {
            said = format!("{said} {word}");
        }
        if let Some(status) = self.header("x-industry-annex-status") {
            said = format!("{said} annex {status}");
        }
        if self.body.contains("signed-out") {
            said = format!("{said} signed-out");
        }
        said
    }
}

/// One call, not yet sent.
struct Call {
    head: String,
    body: String,
}

fn call(method: &str, path: &str) -> Call {
    Call {
        head: format!("{method} /v1/relay/{path} HTTP/1.1\r\nhost: ui.sock\r\nconnection: close"),
        body: String::new(),
    }
}

impl Call {
    fn with(mut self, name: &str, value: &str) -> Call {
        self.head = format!("{}\r\n{name}: {value}", self.head);
        self
    }
    fn of(self, handle: &str) -> Call {
        self.with("x-industry-person", handle)
    }
    fn factory(self, f: &str) -> Call {
        self.with("x-industry-factory", f)
    }
    fn stream(self) -> Call {
        self.with("accept", "text/event-stream")
    }
    fn json(mut self, body: &str) -> Call {
        self.body = body.to_owned();
        self.with("content-length", &body.len().to_string())
            .with("content-type", "application/json")
    }

    /// Its connection, once it is sent.
    async fn sent(&self, rig: &Rig) -> UnixStream {
        let mut s = UnixStream::connect(&rig.r.w.socket).await.unwrap();
        let text = format!("{}\r\n\r\n{}", self.head, self.body);
        s.write_all(text.as_bytes()).await.unwrap();
        s
    }

    async fn ask(self, rig: &Rig) -> Got {
        let mut s = self.sent(rig).await;
        answer(&mut s).await
    }
}

/// The whole answer. Longer than the relay waits for anything is no answer,
/// also where a test moves the clock.
async fn answer(s: &mut UnixStream) -> Got {
    let mut bytes = Vec::new();
    let read = tokio::time::timeout(Duration::from_secs(60), s.read_to_end(&mut bytes));
    read.await.expect("the answer has no end").unwrap();
    Got::of(&bytes)
}

/// The four writes, with a body, a read and a stream, all of one path.
fn every_kind() -> Vec<Call> {
    let writes = ["POST", "PUT", "PATCH", "DELETE"];
    let mut calls: Vec<Call> = writes
        .iter()
        .map(|m| call(m, "memo/rooms/7?since=3").json(r#"{"n": 1}"#))
        .collect();
    calls.push(call("GET", "memo/rooms/7?since=3"));
    calls.push(call("GET", "memo/rooms/7?since=3").stream());
    calls
}

// --- what the annex hears ------------------------------------------------------

/// The annex's key stands once in all the bytes of a call, in its header, and
/// nothing a caller brings but what the relay names.
#[tokio::test]
async fn the_key_stands_once_in_the_whole_call() {
    let rig = rig().await;
    for of in every_kind() {
        let kind = of.head.clone();
        let stream = kind.contains("event-stream");
        if stream {
            rig.memo
                .does(Does::Say(typed(200, "text/event-stream", PIECE)));
        }
        let brought = [
            ("authorization", "Bearer brought"),
            ("cookie", "session=brought"),
            ("origin", "http://brought.example"),
            ("x-industry-annex-key", "key-brought"),
            ("x-industry-session", "session-brought"),
            ("x-industry-login", "login-brought"),
            ("x-industry-relay", "call-brought"),
            ("x-industry-method", "DELETE"),
            ("x-request-id", "id-brought"),
        ];
        let of = brought.iter().fold(of, |of, (k, v)| of.with(k, v));
        let got = of.of(&rig.handle).factory(FACTORY).ask(&rig).await;
        assert_eq!(got.says(), "200 annex 200", "{kind}");
        let heard = rig.memo.heard();
        let [heard] = &heard[..] else {
            panic!("{kind}: {heard:?}");
        };
        assert_eq!(heard.matches(KEY).count(), 1, "{heard}");
        assert_eq!(header(heard, "x-industry-annex-key"), Some(KEY));
        assert_eq!(header(heard, "x-industry-factory"), Some(FACTORY));
        assert_eq!(heard.matches(FACTORY).count(), 1, "{heard}");
        for word in ["brought", &rig.handle, &rig.person.login, rig.person.key()] {
            assert!(!heard.contains(word), "{word}: {heard}");
        }
        let (head, body) = heard.split_once("\r\n\r\n").unwrap();
        let (line, _) = kind.split_once("\r\n").unwrap();
        let line = line.replace("/v1/relay/memo/", "/api/");
        assert!(head.starts_with(&line), "{head}");
        let names = head.lines().skip(1).filter_map(|l| l.split_once(": "));
        let mut names: Vec<&str> = names.map(|(k, _)| k).collect();
        names.sort();
        let mut wanted = vec![
            "accept",
            "host",
            "x-industry-annex-key",
            "x-industry-factory",
            "x-industry-session",
        ];
        if !kind.starts_with("GET") {
            wanted.splice(1..1, ["content-length", "content-type"]);
        }
        assert_eq!(names, wanted, "{kind}");
        let sent = if kind.starts_with("GET") {
            ""
        } else {
            r#"{"n": 1}"#
        };
        assert_eq!(body, sent);
        let session = header(heard, "x-industry-session").unwrap();
        for word in [KEY, session, &rig.handle] {
            assert!(!format!("{got:?}").contains(word), "{word}: {got:?}");
        }
    }
}

/// The annex is told the factory a view was opened for, or that there is none.
#[tokio::test]
async fn a_view_of_no_factory_names_none() {
    let rig = rig().await;
    let before = rig.r.persons.facts_asked();
    for of in every_kind() {
        let kind = of.head.clone();
        of.of(&rig.handle).ask(&rig).await;
        let heard = rig.memo.heard();
        assert_eq!(heard.len(), 1, "{kind}");
        assert_eq!(header(&heard[0], "x-industry-factory"), None, "{kind}");
    }
    assert_eq!(rig.r.persons.facts_asked(), before);
}

/// Every path at the annex is under its API root, as the view wrote it.
#[tokio::test]
async fn a_call_stays_under_the_annex_s_api_root() {
    let rig = rig().await;
    for path in [
        "../annex/keys",
        "a/../../b",
        "a/..",
        "a/.",
        "%2e%2e/b",
        "a/%2E%2e/b",
        "a%2fb",
        "a%2F..%2Fb",
        "a%5c..%5cb",
        "a%255cb",
        "a/..;/b",
        "a/..;x=1/b",
        "a//b",
        "/a",
        "//annex.example/a",
        "http://annex.example/a",
        "a%0d%0ab",
        "a%zz",
        "a?b=%0a",
        "a%c3%28",
        "?a=b",
        "",
    ] {
        for method in ["GET", "POST"] {
            let got = call(method, &format!("memo/{path}")).of(&rig.handle);
            assert_eq!(got.ask(&rig).await.says(), "400 refused", "{method} {path}");
        }
    }
    let long = format!("memo/{}", "a".repeat(2049));
    let got = call("GET", &long).of(&rig.handle).ask(&rig).await;
    assert_eq!(got.says(), "400 refused");
    assert!(rig.memo.heard().is_empty());
    for path in ["a?b=/../c", "a%20b/", "a?b=http://x/%2f", "a;b=1/c", "a/b?"] {
        let got = call("GET", &format!("memo/{path}")).of(&rig.handle);
        assert_eq!(got.ask(&rig).await.says(), "200 annex 200", "{path}");
        let heard = rig.memo.heard().concat();
        assert!(
            heard.starts_with(&format!("GET /api/{path} HTTP/1.1\r\n")),
            "{heard}"
        );
    }
}

/// A sign-in has one session at an annex, however many calls it makes, and no
/// two sign-ins share one.
#[tokio::test]
async fn a_sign_in_has_one_session_at_an_annex() {
    let rig = rig().await;
    let other = open(&rig.r, &rig.person);
    let mut sessions = Vec::new();
    for handle in [&rig.handle, &rig.handle, &other, &rig.handle] {
        call("GET", "memo/rooms").of(handle).ask(&rig).await;
        let heard = rig.memo.heard().concat();
        sessions.push(header(&heard, "x-industry-session").unwrap().to_owned());
    }
    assert_eq!(sessions[0], sessions[1]);
    assert_eq!(sessions[0], sessions[3]);
    assert_ne!(sessions[0], sessions[2]);
}

/// The annex hears each sign-in's own person, whoever called first, and the
/// end of one is not the other's.
#[tokio::test]
async fn each_sign_in_is_heard_as_its_own_person() {
    let rig = rig().await;
    let people = rig.r.w.app.people();
    let of = |account: &str| {
        let person = Person::signed_in(
            "person-1".into(),
            account.into(),
            "made-up".into(),
            i64::MAX,
        );
        (open(&rig.r, &person), person)
    };
    let (first, second) = (of("71"), of("72"));
    for (handle, person) in [&first, &second, &first, &second] {
        call("GET", "memo/rooms").of(handle).ask(&rig).await;
        let heard = rig.memo.heard().concat();
        let session = header(&heard, "x-industry-session").unwrap();
        let named = people.frame_person("memo", session, Moment::now()).unwrap();
        assert_eq!(named.account(), person.account());
        assert_eq!(named.key(), person.key());
    }
    let asked = people.person(&first.0, Moment::now()).unwrap();
    assert!(people.end_refused(&asked, Moment::now()));
    let ask = |handle: &str| call("GET", "memo/rooms").of(handle).ask(&rig);
    assert_eq!(ask(&first.0).await.says(), "401 signed-out");
    assert_eq!(ask(&second.0).await.says(), "200 annex 200");
}

// --- who is not let through ----------------------------------------------------

/// Whoever may not make a call hears so, and the annex hears nothing.
#[tokio::test]
async fn a_call_that_may_not_be_made_asks_nobody() {
    let rig = rig().await;
    let r = &rig.r;
    let of = |who: &str| {
        let person = r.w.people.lock().unwrap()[who].clone();
        open(r, &person)
    };
    let (stranger, gone) = (of(STRANGER), of(GONE));
    let h = rig.handle.as_str();
    let get = |path: &str| call("GET", path).of(h);
    let post = |body: &str| call("POST", "memo/a").of(h).json(body);
    let refused = [
        ("nobody", call("GET", "memo/a"), "401 refused"),
        (
            "no such handle",
            call("GET", "memo/a").of("x"),
            "401 signed-out",
        ),
        (
            "no such handle, and nothing else right",
            call("GET", "no-such/%2e").of("x").factory("no-such"),
            "401 signed-out",
        ),
        ("two handles", get("memo/a").of(h), "401 signed-out"),
        ("no such annex", get("no-such/a"), "404 refused"),
        ("other letters", get("MEMO/a"), "404 refused"),
        ("no release", get("third/a"), "404 refused"),
        ("a shut door", get("plans/a"), "404 refused"),
        ("no address", get("notes/a"), "503 down"),
        ("no annex", get(""), "404 refused"),
        ("an annex alone", get("memo"), "400 refused"),
        ("HEAD", call("HEAD", "memo/a").of(h), "400 refused"),
        ("OPTIONS", call("OPTIONS", "memo/a").of(h), "400 refused"),
        (
            "a method in small",
            call("post", "memo/a").of(h),
            "400 refused",
        ),
        (
            "no version",
            get("memo/a").with("x-industry-framed", "../1"),
            "400 refused",
        ),
        (
            "two versions",
            get("memo/a")
                .with("x-industry-framed", "1")
                .with("x-industry-framed", "1"),
            "400 refused",
        ),
        (
            "an old version",
            get("memo/a").with("x-industry-framed", "1"),
            "409 reload",
        ),
        ("no JSON", post("{"), "400 refused"),
        (
            "a factory that is off",
            get("memo/a").factory(OFF),
            "404 refused",
        ),
        (
            "no such factory",
            get("memo/a").factory("no-such"),
            "404 refused",
        ),
        (
            "a factory in capitals",
            get("memo/a").factory("ACME-WEB"),
            "404 refused",
        ),
        ("no name", get("memo/a").factory(""), "404 refused"),
        ("no text", get("memo/a").factory("acm\u{e9}"), "404 refused"),
        (
            "two factories",
            get("memo/a").factory(FACTORY).factory(FACTORY),
            "400 refused",
        ),
        (
            "a stranger",
            call("GET", "memo/a").of(&stranger).factory(FACTORY),
            "404 refused",
        ),
        (
            "one whose token is taken no more",
            call("GET", "memo/a").of(&gone).factory(FACTORY),
            "401 signed-out",
        ),
        (
            "and their next call",
            call("GET", "memo/a").of(&gone),
            "401 signed-out",
        ),
    ];
    for (what, call, says) in refused {
        if what == "a stranger" {
            rig.r.persons.hide(true);
        }
        let got = call.ask(&rig).await;
        rig.r.persons.hide(false);
        assert_eq!(got.says(), says, "{what}: {got:?}");
        assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{what}");
    }
}

/// Whoever may not make a call makes it in no kind, a write no more than a
/// read: the annex hears nothing. Where the factory is the reason, the answer is
/// to the letter the one for a factory that is not there. Each kind has a
/// workshop of its own, so no answer is one kept from the kind before.
#[tokio::test]
async fn whoever_may_not_make_a_call_makes_it_in_no_kind() {
    for n in 0..every_kind().len() {
        let rig = rig().await;
        let people = rig.r.w.app.people();
        let kind = every_kind().swap_remove(n).head;
        // Its person reads the second factory, which the annex is not on for.
        know_the_second(&rig);
        let of = |who: &str| open(&rig.r, &rig.r.w.people.lock().unwrap()[who].clone());
        let (stranger, gone, ended) = (of(STRANGER), of(GONE), open(&rig.r, &rig.person));
        people.end(&ended);
        let ask = |handle: &str, factory: Option<&str>| {
            let call = every_kind().swap_remove(n).of(handle);
            let call = match factory {
                Some(f) => call.factory(f),
                None => call,
            };
            call.ask(&rig)
        };
        let whole = |got: &Got| {
            let head = got.head.lines().filter(|l| !l.starts_with("date: "));
            (head.collect::<Vec<_>>().join("\n"), got.body.clone())
        };
        let unknown = ask(&rig.handle, Some("no-such")).await;
        assert_eq!(unknown.says(), "404 refused", "{kind}");
        let asked = || (rig.r.persons.facts_asked(), rig.r.second.facts_asked());
        // Who calls, the factory, the answer, and how often the code host is
        // asked for it.
        for (what, handle, factory, says, questions) in [
            ("a stranger", &stranger, Some(FACTORY), "404 refused", 1),
            ("off", &rig.handle, Some(OFF), "404 refused", 0),
            ("off, read", &rig.handle, Some(SECOND), "404 refused", 0),
            ("ended", &ended, Some(FACTORY), "401 signed-out", 0),
            ("ended, no factory", &ended, None, "401 signed-out", 0),
            ("a refused token", &gone, Some(FACTORY), "401 signed-out", 1),
            ("its next call", &gone, None, "401 signed-out", 0),
        ] {
            let before = asked();
            // The code host shows the repository to no stranger.
            rig.r.persons.hide(what == "a stranger");
            let got = ask(handle, factory).await;
            rig.r.persons.hide(false);
            assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{what}: {kind}");
            assert_eq!(got.says(), says, "{what}: {kind}");
            if says == "404 refused" {
                assert_eq!(whole(&got), whole(&unknown), "{what}: {kind}");
            }
            let wanted = (before.0 + questions, before.1);
            assert_eq!(asked(), wanted, "{what}: {kind}");
        }
        // The same call goes on for who may make it.
        if kind.contains("event-stream") {
            let stream = typed(200, "text/event-stream", PIECE);
            rig.memo.does(Does::Say(stream));
        }
        let got = ask(&rig.handle, Some(FACTORY)).await;
        assert_eq!(got.says(), "200 annex 200", "{kind}");
        assert_eq!(rig.memo.heard().len(), 1, "{kind}");
    }
}

/// The right is asked for the factory the call names, and for no other that the
/// annex is on for, whatever the kind.
#[tokio::test]
async fn a_call_is_asked_about_the_factory_it_names() {
    for n in 0..every_kind().len() {
        for (named, other) in [(SECOND, FACTORY), (FACTORY, SECOND)] {
            for reads_it in [false, true] {
                let rig = rig_on(&[FACTORY, SECOND]).await;
                know_the_second(&rig);
                let (own, others) = match named {
                    FACTORY => (&rig.r.persons, &rig.r.second),
                    _ => (&rig.r.second, &rig.r.persons),
                };
                // Its person reads one of the two alone.
                own.hide(!reads_it);
                others.hide(reads_it);
                let of = every_kind().swap_remove(n).of(&rig.handle);
                let case = format!("{named}, reads it: {reads_it}: {}", of.head);
                if of.head.contains("event-stream") {
                    let stream = typed(200, "text/event-stream", PIECE);
                    rig.memo.does(Does::Say(stream));
                }
                let before = (own.facts_asked(), others.facts_asked());
                let got = of.factory(named).ask(&rig).await;
                let asked = (
                    own.facts_asked() - before.0,
                    others.facts_asked() - before.1,
                );
                assert_eq!(asked, (1, 0), "{case}");
                let heard = rig.memo.heard();
                if !reads_it {
                    assert_eq!(got.says(), "404 refused", "{case}");
                    assert_eq!(heard, Vec::<String>::new(), "{case}");
                    continue;
                }
                assert_eq!(got.says(), "200 annex 200", "{case}");
                let [heard] = &heard[..] else {
                    panic!("{case}: {heard:?}");
                };
                assert_eq!(header(heard, "x-industry-factory"), Some(named), "{case}");
                assert!(!heard.contains(other), "{case}: {heard}");
            }
        }
    }
}

/// Every plain no about a factory reads the same, and the same as for an annex
/// that is not there.
#[tokio::test]
async fn a_no_does_not_say_why() {
    let rig = rig().await;
    let get = |path: &str| call("GET", path).of(&rig.handle);
    let unknown = get("no-such/a").ask(&rig).await.body;
    for f in [OFF, "no-such"] {
        let got = get("memo/a").factory(f).ask(&rig).await;
        assert_eq!(got.body, unknown, "{f}");
    }
    rig.r
        .persons
        .facts_fail(Some(tehas_ports::Outcome::NotFound));
    let asked = rig.r.persons.facts_asked();
    let got = get("memo/a").factory(FACTORY).ask(&rig).await;
    assert_eq!(got.body, unknown);
    assert_eq!(rig.r.persons.facts_asked(), asked + 1);
}

/// No answer about the right is no no, whatever the kind: the call may be made
/// again. The annex is not asked meanwhile.
#[tokio::test]
async fn a_doubt_about_a_right_is_no_refusal() {
    for n in 0..every_kind().len() {
        a_doubt_is_no_refusal_of(n).await;
    }
}

/// [`a_doubt_about_a_right_is_no_refusal`] for the kind `n` of [`every_kind`],
/// in a workshop of its own.
async fn a_doubt_is_no_refusal_of(n: usize) {
    use tehas_ports::{At, Outcome, Passing, Pool, Sent};
    let rig = rig().await;
    let kind = every_kind().swap_remove(n).head;
    // Each is asked for: another sign-in has no doubt kept.
    let ask = || {
        let person = Person::signed_in("person-1".into(), "1".into(), "made-up".into(), i64::MAX);
        let of = every_kind().swap_remove(n).of(&open(&rig.r, &person));
        of.factory(FACTORY)
    };
    for o in [
        Outcome::Forbidden,
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
        Outcome::Spent {
            pool: Pool::Calls,
            until: At::new(net::now() + 600),
        },
    ] {
        rig.r.persons.facts_fail(Some(o.clone()));
        let says = ask().ask(&rig).await.says();
        assert_eq!(says, "503 down", "{o:?}: {kind}");
    }
    rig.r.persons.facts_fail(None);
    let held = rig.r.persons.hold();
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    let asked = rig.r.persons.facts_asked();
    let mut s = ask().sent(&rig).await;
    let clock = async {
        while began.elapsed() < Duration::from_secs(30) {
            // Real time for the bytes and the question to go their way.
            let real = std::time::Instant::now();
            while real.elapsed() < Duration::from_millis(20) {
                tokio::task::yield_now().await;
            }
            tokio::time::advance(Duration::from_millis(500)).await;
        }
    };
    let got = tokio::select! {
        got = answer(&mut s) => got,
        () = clock => panic!("no answer: {kind}"),
    };
    let took = began.elapsed().as_secs();
    tokio::time::resume();
    drop(held);
    assert_eq!(got.says(), "503 down", "{kind}");
    assert!((8..10).contains(&took), "{took}: {kind}");
    assert_eq!(rig.r.persons.facts_asked(), asked + 1, "{kind}");
    assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{kind}");
}

/// A factory whose repository was not read yet is one more doubt.
#[tokio::test]
async fn a_repository_that_was_not_read_yet_is_a_doubt() {
    let rig = rig().await;
    rig.r.w.app.set_known(Known::default());
    let ask = call("GET", "memo/a").of(&rig.handle).factory(FACTORY);
    assert_eq!(ask.ask(&rig).await.says(), "503 down");
    assert_eq!(rig.memo.heard(), Vec::<String>::new());
}

/// A sign-in that ends while a call is under way: before the annex is
/// asked it ends the call, and after that a write is told as it went.
#[tokio::test]
async fn a_sign_out_during_a_call_is_heard() {
    let rig = rig().await;
    let people = rig.r.w.app.people();
    let handle = open(&rig.r, &rig.person);
    let late = call("POST", "memo/a")
        .of(&handle)
        .with("content-length", "2");
    let mut s = late.sent(&rig).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    people.end(&handle);
    s.write_all(b"{}").await.unwrap();
    assert_eq!(answer(&mut s).await.says(), "401 signed-out");
    assert_eq!(rig.memo.heard(), Vec::<String>::new());

    for (method, says) in [("GET", "401 refused"), ("POST", "200 annex 201")] {
        let handle = open(&rig.r, &rig.person);
        rig.memo.does(Does::Wait);
        let mut s = call(method, "memo/a").of(&handle).sent(&rig).await;
        rig.memo.has_heard().await;
        people.end(&handle);
        rig.memo.pieces.send(json(201, "{}")).unwrap();
        assert_eq!(answer(&mut s).await.says(), says, "{method}");
        assert_eq!(rig.memo.heard().len(), 1);
    }
}

/// A write is nobody's when its sign-in ends between the parts of its body, by
/// a sign-out or a refused token: the annex hears nothing of it, whether it had
/// a session of the sign-in before or not, and has none afterwards.
#[tokio::test]
async fn a_write_whose_sign_in_ends_between_its_parts_reaches_no_annex() {
    for had_one in [false, true] {
        for ends in ["stays", "signs out", "is refused"] {
            let case = format!("{ends}, had one: {had_one}");
            let rig = rig().await;
            let people = rig.r.w.app.people();
            let session = |heard: Vec<String>| {
                let heard = heard.concat();
                header(&heard, "x-industry-session").unwrap().to_owned()
            };
            let mut before = None;
            if had_one {
                call("GET", "memo/a").of(&rig.handle).ask(&rig).await;
                before = Some(session(rig.memo.heard()));
            }
            let body = r#"{"title":"A"}"#;
            let (one, two) = body.split_at(5);
            let mut write = call("POST", "memo/a").of(&rig.handle).factory(FACTORY);
            write = write.with("content-length", &body.len().to_string());
            write.body = one.to_owned();
            let asked = rig.r.persons.facts_asked();
            let mut s = write.sent(&rig).await;
            until("the question", || rig.r.persons.facts_asked() > asked).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            match ends {
                "signs out" => people.end(&rig.handle),
                "is refused" => {
                    let asked = people.person(&rig.handle, Moment::now()).unwrap();
                    assert!(people.end_refused(&asked, Moment::now()));
                }
                _ => {}
            }
            s.write_all(two.as_bytes()).await.unwrap();
            let says = answer(&mut s).await.says();
            let heard = rig.memo.heard();
            if ends == "stays" {
                assert_eq!((says.as_str(), heard.len()), ("200 annex 200", 1), "{case}");
                assert!(heard[0].ends_with(body), "{case}: {heard:?}");
                let its = session(heard);
                assert!(before.is_none_or(|b| b == its), "{case}");
                assert!(people.frame_alive("memo", &its, Moment::now()), "{case}");
                continue;
            }
            assert_eq!(says, "401 signed-out", "{case}");
            assert_eq!(heard, Vec::<String>::new(), "{case}");
            let left = before.is_some_and(|b| people.frame_alive("memo", &b, Moment::now()));
            assert!(!left, "{case}");
        }
    }
}

/// A sign-out while the code host is slow to say who reads the factory: its yes
/// comes too late, and the annex gets nothing of a call of any kind.
#[tokio::test]
async fn a_yes_that_comes_after_the_sign_out_is_none() {
    for of in every_kind() {
        let rig = rig().await;
        rig.memo.does(Does::Stream);
        let held = rig.r.persons.hold();
        let asked = rig.r.persons.facts_asked();
        let of = of.of(&rig.handle).factory(FACTORY);
        let mut s = of.sent(&rig).await;
        until("the question", || rig.r.persons.facts_asked() > asked).await;
        rig.r.w.app.people().end(&rig.handle);
        drop(held);
        let got = answer(&mut s).await;
        assert_eq!(got.says(), "401 signed-out", "{}", of.head);
        assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{}", of.head);
        // The yes did come: another sign-in of the person needs no question.
        rig.memo.does(Does::Say(json(200, "{}")));
        let other = open(&rig.r, &rig.person);
        let next = call("GET", "memo/a").of(&other).factory(FACTORY);
        assert_eq!(next.ask(&rig).await.says(), "200 annex 200");
        assert_eq!(rig.r.persons.facts_asked(), asked + 1);
    }
}

/// A refusal is of the token. It counts when the sign-in it was asked for is
/// over too: the person's other sign-in ends with its stream, and one made
/// after the question stays.
#[tokio::test]
async fn a_refusal_that_comes_after_the_sign_out_ends_the_other_sign_in() {
    let rig = rig().await;
    let people = rig.r.w.app.people();
    let sign_in = || {
        let person = Person::signed_in("person-1".into(), "1".into(), "made-up".into(), i64::MAX);
        open(&rig.r, &person)
    };
    let (asker, other) = (sign_in(), sign_in());
    rig.memo.does(Does::Stream);
    let mut theirs = Open::of(&rig, &other, None).await;
    let held = rig.r.persons.hold();
    let asked = rig.r.persons.facts_asked();
    let failed = tehas_ports::Outcome::SignedOut;
    rig.r.persons.facts_fail(Some(failed));
    let of = call("GET", "memo/events").of(&asker).stream();
    let mut s = of.factory(FACTORY).sent(&rig).await;
    until("the question", || rig.r.persons.facts_asked() > asked).await;
    people.end(&asker);
    let newer = sign_in();
    drop(held);
    assert_eq!(answer(&mut s).await.says(), "401 signed-out");
    theirs.ends().await;
    assert!(people.person(&other, Moment::now()).is_none());
    assert!(people.person(&newer, Moment::now()).is_some());
}

/// A body that does not come ends the call after ten seconds.
#[tokio::test]
async fn a_body_that_does_not_come_ends_the_call() {
    let rig = rig().await;
    let late = call("POST", "memo/a")
        .of(&rig.handle)
        .with("content-length", "2");
    let mut s = late.sent(&rig).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    assert_eq!(answer(&mut s).await.says(), "400 refused");
    assert!((9..11).contains(&began.elapsed().as_secs()));
    assert_eq!(rig.memo.heard(), Vec::<String>::new());
}

/// A refusal waits until the call has come, so that a program which is still
/// writing hears it, and it waits ten seconds at the most.
#[tokio::test]
async fn a_refusal_is_heard_after_a_long_body() {
    let rig = rig().await;
    let body = format!("\"{}\"", "a".repeat(300 << 10));
    let (sent_first, rest) = body.split_at(1 << 10);
    let long = |c: Call| c.with("content-length", &body.len().to_string());
    let mine = |path: &str| call("POST", path).of(&rig.handle);
    let refused = || {
        let old = mine("memo/a").with("x-industry-framed", "1");
        [
            (call("POST", "memo/a"), "401 refused"),
            (call("POST", "memo/a").of("x"), "401 signed-out"),
            (mine("memo/a").of(&rig.handle), "401 signed-out"),
            (mine("memo/%2e%2e/a"), "400 refused"),
            (mine("nope/a"), "404 refused"),
            (mine("memo/a").factory("nope"), "404 refused"),
            (old, "409 reload"),
        ]
    };
    for (c, says) in refused() {
        let mut c = long(c);
        c.body = sent_first.to_owned();
        let mut s = c.sent(&rig).await;
        let mut early = [0; 1];
        let waits = tokio::time::timeout(Duration::from_millis(200), s.read(&mut early));
        assert!(waits.await.is_err(), "{says}: before the call has come");
        s.write_all(rest.as_bytes()).await.unwrap();
        assert_eq!(answer(&mut s).await.says(), says, "{}", c.head);
    }
    for (c, says) in refused() {
        let mut s = long(c).sent(&rig).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        tokio::time::pause();
        let began = tokio::time::Instant::now();
        assert_eq!(answer(&mut s).await.says(), says);
        assert!((9..11).contains(&began.elapsed().as_secs()));
        tokio::time::resume();
    }
    let over = mine("nope/a").with("content-length", &((16 << 20) + 1).to_string());
    let began = std::time::Instant::now();
    assert_eq!(over.ask(&rig).await.says(), "404 refused");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(rig.memo.heard(), Vec::<String>::new());
}

/// A body over the bound is refused before it is read, and one at the bound
/// goes on whole.
#[tokio::test]
async fn a_call_is_as_long_as_the_relay_s_at_the_most() {
    let rig = rig().await;
    let most = 16 << 20;
    let long = call("POST", "memo/a").of(&rig.handle);
    let long = long.with("content-length", &(most + 1).to_string());
    assert_eq!(long.ask(&rig).await.says(), "413 refused");
    let body = format!("\"{}\"", "a".repeat(most - 2));
    let most = call("POST", "memo/a").of(&rig.handle).json(&body);
    assert_eq!(most.ask(&rig).await.says(), "200 annex 200");
    let heard = rig.memo.heard().concat();
    assert!(heard.ends_with(&body));
}

// --- what the program hears ----------------------------------------------------

/// The annex's answer comes with its status beside it, whatever it is, and
/// with nothing else of it but its type and its body.
#[tokio::test]
async fn the_annex_s_answer_is_told_from_industry_s() {
    let rig = rig().await;
    let ask = || call("GET", "memo/a").of(&rig.handle);
    let problem = "application/problem+json";
    let plain = "text/plain; charset=utf-8";
    for (status, kind, body, told) in [
        (200, "application/json", "{}", "application/json"),
        (
            201,
            "Application/JSON; charset=utf-8",
            "{}",
            "application/json",
        ),
        (404, problem, "{}", problem),
        (401, problem, r#"{"type":"x:signed_out"}"#, problem),
        (503, "text/plain", "x", plain),
        (302, "text/plain", "x", plain),
        (599, "text/plain", "x", plain),
    ] {
        rig.memo.does(Does::Say(typed(status, kind, body)));
        let got = ask().ask(&rig).await;
        assert_eq!(got.says(), format!("200 annex {status}"));
        assert_eq!(got.header("content-type"), Some(told));
        assert_eq!(got.body, body);
    }
    let bare = "HTTP/1.1 204 No\r\nconnection: close\r\n\r\n";
    rig.memo.does(Does::Say(bare.into()));
    assert_eq!(ask().ask(&rig).await.says(), "200 annex 204");
    let brought = json(200, "{}").replace(
        "connection: close",
        "connection: close\r\nx-industry-relay: refused\r\nx-industry-annex-status: 500\r\n\
         set-cookie: a=b\r\nlocation: /x\r\nx-industry-person: y",
    );
    rig.memo.does(Does::Say(brought));
    let got = ask().ask(&rig).await;
    assert_eq!(got.says(), "200 annex 200");
    for name in ["set-cookie", "location", "x-industry-person"] {
        assert_eq!(got.header(name), None);
    }
    let twice = got.head.matches("x-industry-annex-status").count();
    assert_eq!(twice, 1, "{}", got.head);
}

/// What the relay does not pass on, and a call whose answer does not come.
#[tokio::test]
async fn an_answer_that_does_not_come_is_told_by_what_is_known() {
    let rig = rig().await;
    let long = "a".repeat((1 << 20) + 1);
    // The annex has the call and its answer stops in the middle: a write may be
    // done, so none of them is told as one that was not sent.
    let short = typed(200, "application/json", "{\"n\": 1}").replace("length: 8", "length: 20");
    let chunk = "HTTP/1.1 200 X\r\ncontent-type: application/json\r\n\
                 transfer-encoding: chunked\r\n\r\n2\r\n{}\r\n";
    let reload = "HTTP/1.1 409 X\r\nx-industry-relay: reload\r\nconnection: close\r\n\r\n";
    for (does, says) in [
        (Does::Say(typed(200, "text/html", "x")), "502 failed"),
        (Does::Say(typed(200, "text/plain", &long)), "502 failed"),
        (Does::Say(typed(600, "text/plain", "x")), "502 failed"),
        (Does::Say(typed(999, "text/plain", "x")), "502 failed"),
        (Does::Say(typed(101, "text/plain", "")), "502 failed"),
        (Does::Say(reload.into()), "409 reload"),
        (Does::Cut, "502 down"),
        (Does::Say("x\r\n\r\n".into()), "502 down"),
        (Does::Say("HTTP/1.1 200 X\r\ncontent-".into()), "502 down"),
        (Does::Say(short), "502 down"),
        (Does::Say(chunk.into()), "502 down"),
    ] {
        rig.memo.does(does);
        for method in ["GET", "POST"] {
            let got = call(method, "memo/a").of(&rig.handle).ask(&rig).await;
            assert_eq!(got.says(), says, "{method}: {}", got.head);
        }
    }
    rig.memo.heard();
    rig.memo.does(Does::Wait);
    let mut s = call("POST", "memo/a").of(&rig.handle).sent(&rig).await;
    rig.memo.has_heard().await;
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    assert_eq!(answer(&mut s).await.says(), "504 down");
    assert!((29..32).contains(&began.elapsed().as_secs()));
}

/// An annex that takes no connection got nothing, and the program hears so.
#[tokio::test]
async fn a_shut_annex_got_nothing() {
    let rig = rig().await;
    rig.memo.serves.abort();
    until("the annex to be gone", || rig.memo.serves.is_finished()).await;
    for method in ["GET", "POST"] {
        let got = call(method, "memo/a").of(&rig.handle).ask(&rig).await;
        assert_eq!(got.says(), "503 down", "{method}");
    }
}

/// An annex that is gone, and one that takes a call and says nothing, hold up
/// their own callers and nobody else's.
#[tokio::test]
async fn an_annex_that_is_down_or_slow_leaves_the_others_calls_working() {
    let notes = Annex::new().await;
    let rig = rig_where(&[FACTORY], &ALL, Some(&notes)).await;
    let get = |path: &str| call("GET", path).of(&rig.handle);
    notes.does(Does::Wait);
    let mut slow = get("notes/a").sent(&rig).await;
    notes.has_heard().await;
    // A third of what the relay waits for an annex.
    let quick = tokio::time::timeout(Duration::from_secs(10), get("memo/a").ask(&rig));
    assert_eq!(
        quick.await.expect("memo's caller waited").says(),
        "200 annex 200"
    );
    let early = tokio::time::timeout(Duration::from_millis(50), slow.read_u8()).await;
    assert!(early.is_err(), "a silent annex answered");
    assert_eq!((rig.memo.heard().len(), notes.heard().len()), (1, 1));

    notes.serves.abort();
    until("the annex to be gone", || notes.serves.is_finished()).await;
    assert_eq!(get("notes/a").ask(&rig).await.says(), "503 down");
    assert_eq!(get("memo/a").ask(&rig).await.says(), "200 annex 200");
}

/// An annex with a release and an open door that the settings have on for no
/// factory is not served, and so no call goes to it, nor to another in its place.
#[tokio::test]
async fn an_annex_that_is_not_served_is_not_asked() {
    for (own, says, hears) in [
        (&ALL[..], "200 annex 200", 1),
        (&["obeya", "memo"], "404 refused", 0),
    ] {
        let notes = Annex::new().await;
        let rig = rig_where(&[FACTORY], own, Some(&notes)).await;
        let got = call("GET", "notes/a").of(&rig.handle).ask(&rig).await;
        assert_eq!(got.says(), says, "{own:?}: {got:?}");
        assert_eq!(notes.heard().len(), hears, "{own:?}");
        assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{own:?}");
    }
}

// --- streams -------------------------------------------------------------------

/// An open stream as the program holds it.
struct Open {
    s: UnixStream,
    seen: String,
}

impl Open {
    async fn of(rig: &Rig, handle: &str, factory: Option<&str>) -> Open {
        let call = call("GET", "memo/events").of(handle).stream();
        let call = match factory {
            Some(f) => call.factory(f),
            None => call,
        };
        let s = call.sent(rig).await;
        let seen = String::new();
        let mut open = Open { s, seen };
        open.until("\r\n\r\n").await;
        let got = Got::of(open.seen.as_bytes());
        assert_eq!(got.says(), "200 annex 200");
        assert_eq!(got.header("content-type"), Some("text/event-stream"));
        rig.memo.has_heard().await;
        assert_eq!(rig.memo.heard().len(), 1);
        open
    }

    /// Reads until `what` was seen, and forgets it.
    async fn until(&mut self, what: &str) {
        let reads = async {
            while !self.seen.contains(what) {
                let mut some = [0; 4096];
                let n = self.s.read(&mut some).await.unwrap();
                assert_ne!(n, 0, "the end before {what:?}: {}", self.seen);
                self.seen += std::str::from_utf8(&some[..n]).unwrap();
            }
        };
        tokio::time::timeout(SOON, reads).await.unwrap();
        if what == PIECE {
            self.seen.clear();
        }
    }

    /// Reads to the end, which comes as a good end of the answer.
    async fn ends(&mut self) {
        let mut rest = Vec::new();
        let read = self.s.read_to_end(&mut rest);
        tokio::time::timeout(SOON, read).await.unwrap().unwrap();
        assert!(rest.ends_with(b"0\r\n\r\n"), "{rest:?}");
    }

    async fn is_open(&mut self, rig: &Rig) {
        rig.memo.pieces.send(PIECE.into()).unwrap();
        self.until(PIECE).await;
    }
}

/// The pieces come as the annex sends them, and its end is the stream's.
#[tokio::test]
async fn a_stream_is_passed_on_as_it_comes() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    let mut open = Open::of(&rig, &rig.handle, Some(FACTORY)).await;
    for _ in 0..3 {
        open.is_open(&rig).await;
    }
    rig.memo.pieces.send("end".into()).unwrap();
    open.ends().await;
}

/// A refused token ends every stream of its person, in whichever browser it
/// is, and a sign-out those of its own sign-in. Nobody else's end with them,
/// and the annex sees each connection close.
#[tokio::test]
async fn a_sign_in_that_ends_ends_its_streams() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    let people = rig.r.w.app.people();
    // The person of the rig is of account 1.
    let stranger = Person::signed_in("person-2".into(), "2".into(), "made-up".into(), i64::MAX);
    let (one, two) = (open(&rig.r, &rig.person), open(&rig.r, &rig.person));
    let mut other = Open::of(&rig, &open(&rig.r, &stranger), None).await;
    let mut first = Open::of(&rig, &rig.handle, None).await;
    let mut theirs = [
        Open::of(&rig, &one, None).await,
        Open::of(&rig, &one, Some(FACTORY)).await,
        Open::of(&rig, &two, None).await,
        Open::of(&rig, &two, Some(FACTORY)).await,
    ];

    let began = std::time::Instant::now();
    people.end(&rig.handle);
    first.ends().await;
    rig.memo.has_closed(1).await;
    assert!(began.elapsed() < Duration::from_secs(3));
    for open in &mut theirs {
        open.is_open(&rig).await;
    }

    let began = std::time::Instant::now();
    let asked = people.person(&one, Moment::now()).unwrap();
    assert!(people.end_refused(&asked, Moment::now()));
    for open in &mut theirs {
        open.ends().await;
    }
    rig.memo.has_closed(5).await;
    assert!(began.elapsed() < Duration::from_secs(3));
    other.is_open(&rig).await;
    assert_eq!(rig.memo.closed.load(Ordering::SeqCst), 5);
}

/// A program that goes, or takes nothing, does not hold the annex.
#[tokio::test]
async fn a_program_that_is_gone_or_takes_nothing_holds_no_stream() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    drop(Open::of(&rig, &rig.handle, None).await);
    rig.memo.has_closed(1).await;

    let _full = Open::of(&rig, &rig.handle, None).await;
    let piece = format!("data: {}\n\n", "a".repeat(1 << 20));
    for _ in 0..16 {
        rig.memo.pieces.send(piece.clone()).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    rig.r.w.app.people().end(&rig.handle);
    rig.memo.has_closed(2).await;
}

/// What lets a stream open is asked again while it is open. It goes on while
/// nobody can say who reads its factory, though a new call does not, and ends
/// when the annex has no release.
#[tokio::test]
async fn a_stream_ends_with_what_let_it_open() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    let mut of_factory = Open::of(&rig, &rig.handle, Some(FACTORY)).await;
    let mut of_none = Open::of(&rig, &rig.handle, None).await;
    rig.r.w.app.set_known(Known::default());
    tokio::time::sleep(Duration::from_millis(6500)).await;
    let again = call("GET", "memo/events").of(&rig.handle).factory(FACTORY);
    assert_eq!(again.stream().ask(&rig).await.says(), "503 down");
    of_factory.is_open(&rig).await;
    of_none.is_open(&rig).await;
    let file = rig.dir.join("repo/industry.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let (before, _) = text.split_once("\n[annex.memo.release]").unwrap();
    std::fs::write(&file, before).unwrap();
    of_factory.ends().await;
    of_none.ends().await;
    rig.memo.has_closed(2).await;
}

/// A factory that is there no more is no doubt: its stream ends at the next
/// question, and a new call of any kind is refused. A stream of no factory goes
/// on.
#[tokio::test]
async fn a_factory_that_is_gone_is_no_doubt() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    let mut of_factory = Open::of(&rig, &rig.handle, Some(FACTORY)).await;
    let mut of_none = Open::of(&rig, &rig.handle, None).await;
    rig.r.w.app.set_known(Known {
        factories: [OFF.to_owned()].into(),
        ..Known::default()
    });
    for of in every_kind() {
        let kind = of.head.clone();
        let got = of.of(&rig.handle).factory(FACTORY).ask(&rig).await;
        assert_eq!(got.says(), "404 refused", "{kind}");
        assert_eq!(rig.memo.heard(), Vec::<String>::new(), "{kind}");
    }
    of_factory.ends().await;
    of_none.is_open(&rig).await;
    rig.memo.has_closed(1).await;
}

/// The annex may end the session itself, or another of the sign-in may take
/// its room: the stream ends with it, though the person is still signed in. A
/// session is at one annex, and another one's end of it changes nothing.
#[tokio::test]
async fn a_stream_ends_with_its_session() {
    let rig = rig().await;
    rig.memo.does(Does::Stream);
    let call = call("GET", "memo/events").of(&rig.handle).stream();
    for busy in [false, true] {
        let mut s = call.sent(&rig).await;
        rig.memo.has_heard().await;
        let heard = rig.memo.heard().concat();
        let session = header(&heard, "x-industry-session").unwrap();
        let people = rig.r.w.app.people();
        assert!(!people.frame_end("notes", session));
        assert!(people.frame_end("memo", session));
        let began = std::time::Instant::now();
        if busy {
            rig.memo.pieces.send(PIECE.into()).unwrap();
        }
        let ends = tokio::time::timeout(SOON, answer(&mut s)).await.unwrap();
        assert!(began.elapsed() < Duration::from_secs(3), "{busy}");
        assert!(!ends.body.contains("data"), "{ends:?}");
        assert!(people.person(&rig.handle, Moment::now()).is_some());
    }
    rig.memo.has_closed(2).await;
}
