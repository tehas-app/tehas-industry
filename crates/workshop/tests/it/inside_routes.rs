//! Every route of the Interface's own table, asked of the Interface's program in
//! front of this workshop: by who may read the repository and give the factory
//! work, by who may not, by nobody, and of a factory that is not there. The
//! Interface's own tests ask an industry that is made up.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use interface_pages::routes::{Handler, Route, Site, core_routes};
use interface_program::sessions::Industry;
use tokio::net::TcpStream;

use crate::inside::{ACCOUNT, NOW, PERSON, Program, State, Workshop, cookie_of, fixture};
use crate::inside_reads::{READER, Rig, SECOND, rig_reached};
use crate::inside_recorded::{Recorded, as_recorded};
use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING, OFF, REPO};
use crate::web::{CredOpener, CredPort};

mod nobody;

pub(crate) const CHAT: &str = "chat.example.org";
/// A name that is no factory.
pub(crate) const NONE: &str = "no-such";

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    /// Who may read the private repository, and give the factory work.
    Operator,
    /// Who may read it, and gives the factory no work.
    Reader,
    /// Who is signed in and may not read it.
    Stranger,
    /// Nobody signed in, of a private repository.
    Nobody,
    /// Nobody signed in, of a public repository.
    Visitor,
    /// Who is signed in, gives the factory no work and is named nowhere at it, of a
    /// public repository.
    Guest,
}

/// An answer, without what each connection decides for itself.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Got {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
}

/// An answer as it is compared, and with its headers as they came.
#[derive(Clone, Debug)]
pub(crate) struct Came {
    pub(crate) got: Got,
    pub(crate) headers: hyper::HeaderMap,
}

impl Got {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let is = self.headers.iter().find(|(k, _)| k == name);
        is.map(|(_, v)| v.as_str())
    }

    /// Whether it asks to sign in: by a page with the button, by a word to a page's
    /// script, or on the way to where people sign in.
    pub(crate) fn asks_to_sign_in(&self) -> bool {
        match self.status {
            200 => self.body.contains("class=\"signin-button\""),
            303 => self
                .header("set-cookie")
                .is_some_and(|set| set.contains("industry_signin=<")),
            _ => self.status == 401,
        }
    }
}

pub(crate) const PRIVATE: &str = "private, no-store";

/// A refusal that the workshop names, as the program says it to a press.
fn refusal(status: u16, kind: &str, title: &str) -> Got {
    let kind = format!("urn:tehas:industry:{kind}");
    let body = format!(r#"{{"type":"{kind}","title":"{title}","status":{status}}}"#);
    let headers = [
        ("cache-control", PRIVATE),
        ("content-type", "application/problem+json"),
        ("x-content-type-options", "nosniff"),
    ];
    Got {
        status,
        headers: headers.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
        body,
    }
}

/// The answer to a press of who may not read the factory.
pub(crate) fn not_a_reader() -> Got {
    let title = "Your account cannot read this factory's repository.";
    refusal(403, "not-a-reader", title)
}

/// The answer to a press while it is not known whether who presses may.
pub(crate) fn press_in_doubt() -> Got {
    let title = "What your account may do could not be checked. Try again in a moment.";
    refusal(503, "unsure", title)
}

/// The answer to a press on the milestones of a name without any, where the right is
/// known.
pub(crate) fn no_milestones() -> Got {
    refusal(404, "not-found", "There is nothing here by that name.")
}

/// The header in which a page names its person.
pub(crate) const NAMED: &str = "x-industry-login";

/// The answer to one request. Of a stream it is its first event: the next ones
/// come by a clock. What is made up anew for each answer has a mark in its
/// place.
async fn ask(addr: SocketAddr, what: (&str, &str, &str), headers: &[(&str, &str)]) -> Got {
    ask_saying(addr, what, headers, "{}").await.got
}

type Line = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

thread_local! {
    /// The connection to each program, kept from one question to the next: a test asks
    /// thousands of them, and each connection that is closed is remembered by the
    /// machine for a minute.
    static LINES: RefCell<HashMap<SocketAddr, Line>> = RefCell::default();
}

/// Sends `request` to `addr` over the connection that is kept, or a new one where
/// there is none or it was closed meanwhile.
async fn on_the_line(
    addr: SocketAddr,
    request: Request<Full<Bytes>>,
) -> (Line, Response<Incoming>) {
    let mut request = request;
    let kept = LINES.with_borrow_mut(|lines| lines.remove(&addr));
    if let Some(mut line) = kept
        && line.ready().await.is_ok()
    {
        match line.try_send_request(request).await {
            Ok(got) => return (line, got),
            // It never went out, so nothing is done twice.
            Err(mut e) => request = e.take_message().expect("a connection that broke"),
        }
    }
    let stream = TcpStream::connect(addr).await.unwrap();
    let shaken = hyper::client::conn::http1::handshake(TokioIo::new(stream));
    let (mut line, conn) = shaken.await.unwrap();
    tokio::spawn(conn);
    let got = line.send_request(request).await.unwrap();
    (line, got)
}

/// The same, with `said` as what a call that sends something sends.
async fn ask_saying(
    addr: SocketAddr,
    (method, host, path): (&str, &str, &str),
    headers: &[(&str, &str)],
    said: &'static str,
) -> Came {
    // Taking control says all it says in its path.
    let sends = method == "POST" && !path.ends_with("/control");
    let body = Full::new(Bytes::from(if sends { said } else { "" }));
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", host);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let (mut line, got) = on_the_line(addr, req.body(body).unwrap()).await;
    let status = got.status().as_u16();
    let head = got.headers().clone();
    let mut body = got.into_body();
    let mut all = Vec::new();
    let is_stream = head
        .get("content-type")
        .is_some_and(|t| t == "text/event-stream");
    let read = async {
        while let Some(Ok(frame)) = body.frame().await {
            if let Ok(data) = frame.into_data() {
                all.extend_from_slice(&data);
            }
            if is_stream && all.windows(2).any(|w| w == b"\n\n") {
                break;
            }
        }
    };
    let read = tokio::time::timeout(Duration::from_secs(10), read).await;
    read.unwrap_or_else(|_| panic!("{host}{path}: no whole answer"));
    // A stream that was left takes its connection with it.
    if !is_stream && line.ready().await.is_ok() {
        LINES.with_borrow_mut(|lines| lines.insert(addr, line));
    }
    let mut body = String::from_utf8_lossy(&all).into_owned();
    if is_stream {
        let first = body.find("\n\n").unwrap_or(body.len());
        body.truncate(first);
    }
    let mut said: Vec<_> = head
        .iter()
        // The time, how the bytes are framed, and whether the connection
        // stays.
        .filter(|(k, _)| !["connection", "date", "content-length"].contains(&k.as_str()))
        .map(|(k, v)| (k.to_string(), marked(v.to_str().unwrap())))
        .collect();
    said.sort();
    let got = Got {
        status,
        headers: said,
        body,
    };
    Came { got, headers: head }
}

/// `text` with a mark for each state, nonce, code and session of a sign-in in it: the
/// words of sixty-four hex digits, which are made up each time. The way back that the
/// browser's mark of a sign-in has beside it is written out.
fn marked(text: &str) -> String {
    let no_hex = |c: char| !c.is_ascii_hexdigit();
    let mut out = String::new();
    for part in text.split_inclusive(no_hex) {
        let word = part.trim_end_matches(no_hex);
        // The two digits of a letter that is written in percent are none of a word's.
        let letter = if out.ends_with('%') {
            2.min(word.len())
        } else {
            0
        };
        out += &word[..letter];
        let word_alone = &word[letter..];
        out += match word_alone.len() {
            64 => MADE_UP,
            _ => word_alone,
        };
        out += &part[word.len()..];
    }
    let begun = format!("industry_signin={MADE_UP}.");
    if let Some((name, rest)) = out.split_once(&begun)
        && let Some((back, rest)) = rest.split_once(';')
        && let Ok(way) = URL_SAFE_NO_PAD.decode(back)
    {
        let way = marked(std::str::from_utf8(&way).unwrap());
        return format!("{name}{begun}({way});{rest}");
    }
    out
}

const MADE_UP: &str = "<made up>";

/// The session on `host` of who has the session `landing` on the landing site.
pub(crate) async fn session_on(addr: SocketAddr, host: &str, landing: &str, path: &str) -> String {
    let (status, headers, _) = raw(addr, "GET", host, path, &[], None).await;
    assert_eq!(status, 303, "{host} hands off");
    let nonce = cookie_of(&headers);
    let to = headers["location"].to_str().unwrap();
    let to = &to[to.find("/auth/pass").unwrap()..];
    let (status, headers, _) = raw(addr, "GET", LANDING, to, &[("cookie", landing)], None).await;
    assert_eq!(status, 303, "the landing site passes");
    let to = headers["location"].to_str().unwrap();
    let to = &to[to.find("/auth/take").unwrap()..];
    let (status, headers, _) = raw(addr, "GET", host, to, &[("cookie", &nonce)], None).await;
    assert_eq!(status, 303, "{host} takes");
    cookie_of(&headers)
}

/// The host of `site`, for the factory `f`.
pub(crate) fn host(site: Site, f: &str) -> String {
    match site {
        Site::Landing => LANDING.to_owned(),
        Site::Chat => CHAT.to_owned(),
        Site::Host => format!("{f}{}.example.org", settings::HOST_LABEL),
    }
}

/// The presses of one factory.
pub(crate) const PRESSES_OF_ONE: &[Handler] = &[
    Handler::PressMilestone,
    Handler::TicketAct,
    Handler::MoveQueue,
    Handler::PressWait,
    Handler::Say,
    Handler::Control,
];

/// The routes of the sign-in. Whatever they answer has a code, a state, a nonce or a
/// session in it, or may have one in the address it was asked by.
pub(crate) const OF_THE_SIGN_IN: [Handler; 6] = [
    Handler::AuthSignin,
    Handler::AuthCallback,
    Handler::AuthSignout,
    Handler::AuthPass,
    Handler::AuthFrame,
    Handler::AuthTake,
];

/// The method and the path by which `route` is asked for the factory `f`.
pub(crate) fn request_of(route: &Route, f: &str) -> (&'static str, String) {
    let admits = |m: &&str| route.registration.methods.admits(m);
    let method = ["GET", "POST"].into_iter().find(admits).unwrap();
    let shape = route.registration.prefix.as_str();
    let path = shape
        .replace("{factory}", f)
        .replace("{n}", "9")
        .replace("{id}", "1")
        .replace("{part}", "obeya")
        .replace("{view}", "room");
    assert!(!path.contains('{'), "this test fills no such path: {shape}");
    (method, path)
}

/// Who signs people in at the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignsIn {
    /// A made-up provider, whose person has the workshop's session.
    Provider,
    /// The workshop, over its socket, as in a program that runs.
    Industry,
}

/// The `cookie` of [`PERSON`], and beside it their name where `method` does more than
/// read: so a page of theirs sends each of its presses.
fn of_its_person<'c>(method: &str, cookie: &'c Option<String>) -> Vec<(&'c str, &'c str)> {
    let cookie = cookie.as_deref().map(|c| ("cookie", c));
    let named = cookie.filter(|_| !["GET", "HEAD"].contains(&method));
    let named = named.map(|_| (NAMED, PERSON));
    cookie.into_iter().chain(named).collect()
}

/// The program in front of one workshop, and what it was asked.
pub(crate) struct Front {
    pub(crate) who: Who,
    pub(crate) r: Rig,
    pub(crate) program: Program,
    /// The session on the program's landing site.
    landing: String,
    /// What a call that sends something sends.
    pub(crate) says: &'static str,
    /// What was asked, and what was answered.
    pub(crate) recorded: Recorded,
}

impl Front {
    pub(crate) async fn of(who: Who) -> Front {
        let w = Workshop::read().await;
        if who == Who::Operator {
            // Lines that did not read, which are to be counted.
            let mut used = fixture("usage.json");
            used["unreadable"] = serde_json::json!(2);
            let used = serde_json::from_value(used).unwrap();
            w.0.app.set_usage(used, NOW - 20).unwrap();
        }
        Front::in_front_of(w, who, COPIES.as_ref()).await
    }

    /// The program in front of a workshop in `state`.
    pub(crate) async fn at(who: Who, state: State) -> Front {
        Front::in_front_of(Workshop::at(state).await, who, COPIES.as_ref()).await
    }

    /// The program in front of `w`, with the copies of the annexes' views in
    /// `copies`.
    pub(crate) async fn in_front_of(
        w: (Workshop, String),
        who: Who,
        copies: &std::path::Path,
    ) -> Front {
        Front::by(w, who, copies, SignsIn::Provider).await
    }

    /// The same, where `signs_in` answers the program.
    pub(crate) async fn by(
        w: (Workshop, String),
        who: Who,
        copies: &std::path::Path,
        signs_in: SignsIn,
    ) -> Front {
        Front::over((w, true), who, copies, signs_in).await
    }

    /// [`Front::of`], where the workshop has a way to the code host for the factory
    /// only if that is `reached`.
    async fn reached(who: Who, reached: bool) -> Front {
        let w = Workshop::read().await;
        Front::over((w, reached), who, COPIES.as_ref(), SignsIn::Provider).await
    }

    async fn over(
        (w, reached): ((Workshop, String), bool),
        who: Who,
        copies: &std::path::Path,
        signs_in: SignsIn,
    ) -> Front {
        let gives = !matches!(who, Who::Reader | Who::Guest);
        let gives = gives.then(|| PERSON.to_owned());
        let markers = BTreeSet::from_iter(gives);
        let public = matches!(who, Who::Visitor | Who::Guest);
        let r = rig_reached(w, (public, true), markers, reached).await;
        r.w.app.sign_in_via("client-id".into());
        let port = CredPort::of(PERSON, "made-up");
        r.w.app
            .credential_via(std::sync::Arc::new(CredOpener(port)));
        r.persons.hide(who == Who::Stranger);
        if who == Who::Operator {
            let dir = testing::TestDir::new("inside-routes-list");
            let instance = dir.join("instance.env");
            std::fs::write(&instance, format!("TEHAS_ALLOWED_LABELERS={PERSON}\n")).unwrap();
            r.w.app.read_labellers(&[workshop::web::Chatless {
                setup: workshop_sync::ticket_chat::Setup {
                    factory: OFF.into(),
                    repo: "acme/acme-api".into(),
                    tickets: settings::Tickets::Managed,
                    markers: BTreeSet::new(),
                    machine: Default::default(),
                },
                instance,
            }]);
        }
        let program = match signs_in {
            SignsIn::Provider => Program::start_with(&r.w, copies).await,
            SignsIn::Industry => {
                r.persons.knows(&r.world, PERSON);
                let industry = Industry::at(&r.w.socket, port_site::entry::web_host());
                Program::start_by(&r.w, copies, industry).await
            }
        };
        let landing = program.sign_in().await;
        Front {
            who,
            r,
            program,
            landing,
            says: "{}",
            recorded: Recorded::default(),
        }
    }

    pub(crate) fn addr(&self) -> SocketAddr {
        self.program.addr
    }

    /// The cookie of who asks on `site`. None for nobody.
    pub(crate) async fn cookie(&self, site: Site) -> Option<String> {
        self.cookie_of(site, FACTORY).await
    }

    /// The same on the site of the factory `f`, where it has one of its own.
    pub(crate) async fn cookie_of(&self, site: Site, f: &str) -> Option<String> {
        match self.who {
            Who::Nobody | Who::Visitor => None,
            _ => self.session_of(site, f).await,
        }
    }

    /// The cookie of [`PERSON`] on `site` of the factory `f`.
    async fn session_of(&self, site: Site, f: &str) -> Option<String> {
        // One that wants a sign-in: a ticket's page is anybody's where the
        // repository is public.
        let private = self.who != Who::Visitor;
        let path = match site {
            Site::Host if private => "/ticket/9",
            _ => "/",
        };
        Some(match site {
            Site::Landing => self.landing.clone(),
            // Its pages open for a visitor, whom they send to no sign-in.
            Site::Host if self.who == Who::Guest => return None,
            _ => session_on(self.addr(), &host(site, f), &self.landing, path).await,
        })
    }

    /// The cookies of somebody signed in on each site, of [`FACTORY`]'s own too where
    /// its pages open for a visitor and send nobody to the sign-in.
    pub(crate) async fn signed_in(&self) -> [Option<String>; 3] {
        let mut all = [None, None, None];
        for (site, cookie) in Site::ALL.into_iter().zip(&mut all) {
            *cookie = self.cookie(site).await;
            if site == Site::Host && self.who == Who::Guest {
                let at = host(site, FACTORY);
                let its = session_on(self.addr(), &at, &self.landing, "/auth/signin").await;
                *cookie = Some(its);
            }
        }
        all
    }

    /// The answer to `route` of `site`, of the factory `f`.
    async fn ask(
        &mut self,
        (site, f): (Site, &str),
        route: &Route,
        cookie: &Option<String>,
    ) -> Got {
        let (method, path) = request_of(route, f);
        self.ask_at((site, f), (method, &path), cookie, &[]).await
    }

    /// The same for the path `path` of a route, with `more` headers.
    pub(crate) async fn ask_at(
        &mut self,
        (site, f): (Site, &str),
        asked: (&str, &str),
        cookie: &Option<String>,
        more: &[(&str, &str)],
    ) -> Got {
        self.ask_on(&host(site, f), asked, cookie, more).await.got
    }

    /// The answer to a press at `path` of `site` that says `says`, by a page of
    /// [`PERSON`]'s. It is not recorded.
    pub(crate) async fn press(
        &self,
        site: Site,
        path: &str,
        cookie: &Option<String>,
        says: &'static str,
    ) -> Got {
        let asked = ("POST", host(site, FACTORY), path);
        self.ask_one(asked, cookie, says).await
    }

    /// The answer to `method` at `path` of the host `at`, as a page of [`PERSON`]'s
    /// asks it. It is not recorded.
    pub(crate) async fn ask_one(
        &self,
        (method, at, path): (&str, String, &str),
        cookie: &Option<String>,
        says: &'static str,
    ) -> Got {
        let origin = format!("https://{at}");
        let mut with = as_a_page(&origin).to_vec();
        with.extend(of_its_person(method, cookie));
        let asked = (method, at.as_str(), path);
        ask_saying(self.addr(), asked, &with, says).await.got
    }

    /// The answer on the host `at`, recorded. Of `more` a header with no value is not
    /// sent at all. Whatever does more than read names its person, as each page of
    /// theirs does.
    pub(crate) async fn ask_on(
        &mut self,
        at: &str,
        asked: (&str, &str),
        cookie: &Option<String>,
        more: &[(&str, &str)],
    ) -> Came {
        let says = self.says;
        let came = self.sent(at, asked, cookie, more, says).await;
        self.keep(at, asked, more, says, &came.got);
        came
    }

    /// The answer of [`Front::ask_on`] to what says `says`, not recorded.
    async fn sent(
        &self,
        at: &str,
        (method, path): (&str, &str),
        cookie: &Option<String>,
        more: &[(&str, &str)],
        says: &'static str,
    ) -> Came {
        let origin = format!("https://{at}");
        let mut with = as_a_page(&origin).to_vec();
        with.extend(of_its_person(method, cookie));
        with.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
        with.extend(more.iter().filter(|(_, value)| !value.is_empty()));
        let mut came = ask_saying(self.addr(), (method, at, path), &with, says).await;
        // A page may name the address it was asked by.
        came.got.body = marked(&came.got.body);
        came
    }

    /// Records `got` as the answer to that question.
    fn keep(
        &mut self,
        at: &str,
        (method, path): (&str, &str),
        more: &[(&str, &str)],
        says: &str,
        got: &Got,
    ) {
        let mut question = format!("{:?} {method} {at}{}", self.who, marked(path));
        for (name, value) in more {
            let _ = write!(question, " [{name}: {value}]");
        }
        if method == "POST" && says != "{}" {
            let _ = write!(question, " {says}");
        }
        self.recorded.keep(question, as_recorded(got));
    }

    /// The answers to `all`, each a method, a host and a path, with the cookie and what
    /// it says: several at once, where each waits a while. They are recorded in their
    /// order.
    pub(crate) async fn ask_all(&mut self, all: &[Question]) -> Vec<Got> {
        let mut answers = Vec::new();
        // No more than a person has places.
        for some in all.chunks(4) {
            let one = async |n: usize| match some.get(n) {
                Some(q) => Some(self.one_of(q).await),
                None => None,
            };
            let four = tokio::join!(one(0), one(1), one(2), one(3));
            let got = [four.0, four.1, four.2, four.3].into_iter().flatten();
            for (q, got) in some.iter().zip(got) {
                self.keep(&q.at, (q.method, &q.path), &[], q.says, &got);
                answers.push(got);
            }
        }
        answers
    }

    async fn one_of(&self, q: &Question) -> Got {
        let asked = (q.method, q.path.as_str());
        self.sent(&q.at, asked, &q.cookie, &[], q.says).await.got
    }
}

/// One question among several.
pub(crate) struct Question {
    pub(crate) method: &'static str,
    pub(crate) at: String,
    pub(crate) path: String,
    pub(crate) cookie: Option<String>,
    pub(crate) says: &'static str,
}

/// Where the program finds the copies of the annexes' views, of which there are none.
pub(crate) const COPIES: &str = interface_program::views::COPIES_FOLDER;

/// What a page's request has beside its cookie.
fn as_a_page(origin: &str) -> [(&'static str, &str); 3] {
    [
        ("origin", origin),
        ("content-type", "application/json"),
        ("x-viewer", WINDOW),
    ]
}

/// The window of a page of the chat.
const WINDOW: &str = "w0123456789abcdef01234567";

/// The presses that the tests of a doubt and of the names go through are all there are:
/// every route of the program's table that takes a `POST`, but for the sign-in's and
/// the one of the senders, whose calls are no person's.
#[test]
fn the_presses_of_one_factory_are_all_the_program_has() {
    let routes = Site::ALL.into_iter().flat_map(core_routes);
    let presses = routes.filter(|r| r.registration.methods.admits("POST"));
    let named = |of: &mut dyn Iterator<Item = Handler>| -> BTreeSet<String> {
        of.map(|handler| format!("{handler:?}")).collect()
    };
    let others = [
        Handler::AuthSignout,
        Handler::AuthOther,
        Handler::PostMessage,
    ];
    let mut presses = presses.map(|r| r.handler).filter(|h| !others.contains(h));
    assert_eq!(
        named(&mut PRESSES_OF_ONE.iter().copied()),
        named(&mut presses)
    );
}

/// Whether `got` is what `who` is to have of `route` of [`FACTORY`], where they are
/// `signed_in` on its site. What a refusal says is recorded.
fn rightly(who: Who, route: &Route, signed_in: bool, got: &Got) -> bool {
    if OF_THE_SIGN_IN.contains(&route.handler) || route.handler == Handler::ShellSignin {
        return got.status < 404;
    }
    let presses = PRESSES_OF_ONE.contains(&route.handler);
    if !presses && !route.follows_repository() {
        // It is of no one factory.
        return got.status < 500 && !(signed_in && got.asks_to_sign_in());
    }
    let wants_person = presses || route.wants_person();
    match who {
        _ if !signed_in && (who == Who::Nobody || wants_person) => got.asks_to_sign_in(),
        Who::Stranger => got.status == 403,
        // A press that says nothing, and a stream that names no window, come past the
        // question who may.
        Who::Operator => [200, 303, 400].contains(&got.status) && !got.asks_to_sign_in(),
        Who::Guest if wants_person => !got.asks_to_sign_in(),
        _ => got.status == 200 && !got.asks_to_sign_in(),
    }
}

/// Every route of the program's tables, by each of those who can ask, over this
/// workshop: none is without an answer, somebody signed in is asked to sign in by
/// none, nobody has what wants a person, and who may not read the factory has none of
/// it. Of the calls and the streams the whole answers are recorded, and of the pages
/// the status and the type.
#[tokio::test]
async fn every_route_is_answered_over_the_real_workshop() {
    let (mut recorded, mut wrong) = (Recorded::default(), String::new());
    let mut asked = 0;
    for who in [
        Who::Operator,
        Who::Stranger,
        Who::Guest,
        Who::Nobody,
        Who::Visitor,
    ] {
        let mut front = Front::of(who).await;
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            for f in [FACTORY, OFF, NONE] {
                for route in core_routes(site) {
                    let of_f = route.registration.prefix.as_str().contains("{factory}");
                    // A sign-out ends the sign-in of the rest, on every site.
                    let last = route.handler == Handler::AuthSignout;
                    if last || !(f == FACTORY || of_f || site == Site::Host) {
                        continue;
                    }
                    let got = front.ask((site, f), &route, &cookie).await;
                    asked += 1;
                    if f == FACTORY && !rightly(who, &route, cookie.is_some(), &got) {
                        let at = format!("{who:?} {site:?} {:?}", route.handler);
                        let _ = writeln!(wrong, "{at}: {got:?}");
                    }
                }
            }
        }
        front.program.stop().await;
        recorded.extend(front.recorded);
    }
    assert!(wrong.is_empty(), "of {asked} answers:\n{wrong}");
    assert!(asked > 600, "only {asked} were asked");
    recorded.is("every_route");
}

/// Nobody signed in has the chat of a public repository: each address of it
/// answers as that of a private one does. What a public repository shows to
/// anybody is shown.
#[tokio::test]
async fn the_chat_of_a_public_repository_wants_a_sign_in() {
    let fronts = [Front::of(Who::Visitor).await, Front::of(Who::Nobody).await];
    let (mut wrong, mut shut, mut open) = (BTreeSet::new(), 0, 0);
    for site in Site::ALL {
        for route in core_routes(site) {
            if !route.follows_repository() {
                continue;
            }
            let persons = is_of_the_chat(route.handler)
                || matches!(
                    route.handler,
                    Handler::FactoryHeld | Handler::TicketJson | Handler::TicketEvents
                );
            *if persons { &mut shut } else { &mut open } += 1;
            let at = host(site, FACTORY);
            let (method, path) = request_of(&route, FACTORY);
            let mut two = Vec::new();
            for front in &fronts {
                let with = [("x-viewer", WINDOW)];
                two.push(ask(front.addr(), (method, &at, &path), &with).await);
            }
            // Two errors that are the same say nothing.
            let is = match persons {
                true => two[0] == two[1] && two[0].asks_to_sign_in(),
                false => two[0].status == 200 && two[1].asks_to_sign_in(),
            };
            if !is {
                wrong.insert(format!("{at}{path}: {} {}", two[0].status, two[1].status));
            }
        }
    }
    for front in fronts {
        front.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!((shut, open), (13, 10));
}

/// Whether `handler` answers with the chat of a factory, or leads there.
fn is_of_the_chat(handler: Handler) -> bool {
    use Handler::{ChatPage, ChatRedirect, Events, Lines, Queue, Waits};
    matches!(
        handler,
        ChatPage | ChatRedirect | Lines | Events | Queue | Waits
    )
}

/// The chat's site and the way there tell nobody signed in which names are
/// factories: each address answers the same, by its status, its headers and its
/// body, of a public factory and of a private one, of one without a chat and of
/// a name that is none.
#[tokio::test]
async fn the_chat_tells_nobody_which_names_are_factories() {
    let public = Front::of(Who::Visitor).await;
    let private = Front::of(Who::Nobody).await;
    let (mut wrong, mut asked) = (BTreeSet::new(), 0);
    for site in Site::ALL {
        for route in core_routes(site) {
            if !is_of_the_chat(route.handler) || !route.follows_repository() {
                continue;
            }
            asked += 1;
            let at = host(site, FACTORY);
            let mut first = None;
            for (front, f) in [
                (&private, FACTORY),
                (&private, OFF),
                (&private, NONE),
                (&public, FACTORY),
            ] {
                let (method, path) = request_of(&route, f);
                let with = [("x-viewer", WINDOW)];
                let mut got = ask(front.addr(), (method, &at, &path), &with).await;
                assert!(got.status < 404, "{at}{path}: {got:?}");
                // The name is the visitor's own word, also in the way back
                // that the browser keeps of a hand-off.
                let own = |text: &str| text.replace(f, "<name>");
                got.body = own(&got.body);
                // The tag of a page is of its bytes.
                got.headers.retain(|(k, _)| k != "etag");
                got.headers.iter_mut().for_each(|(_, v)| *v = own(v));
                if *first.get_or_insert_with(|| got.clone()) != got {
                    wrong.insert(format!("{at}{path}: {}", got.status));
                }
            }
        }
    }
    for front in [public, private] {
        front.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(asked, 6);
}

/// No line of a chat goes to nobody signed in, also where the repository is
/// public. Each call of the chat's page is refused, and what its address and the
/// way there answer has none of it.
#[tokio::test]
async fn no_line_of_a_public_repository_s_chat_goes_to_nobody() {
    const WORD: &str = "persimmon";
    let front = Front::of(Who::Visitor).await;
    front.r.w.app.note(FACTORY, WORD);
    let page = format!("/chat/{FACTORY}");
    let calls = [
        "lines",
        "queue",
        "waits",
        "events?viewer=",
        "events?tail=9&viewer=",
    ];
    let calls = calls.map(|call| match call.ends_with('=') {
        true => format!("/api/{FACTORY}/{call}{WINDOW}"),
        false => format!("/api/{FACTORY}/{call}"),
    });
    let addr = front.addr();
    // Somebody signed in reads it.
    let kept = session_on(addr, CHAT, &front.landing, "/").await;
    let with = [("cookie", kept.as_str()), ("x-viewer", WINDOW)];
    let read = ask(addr, ("GET", CHAT, &calls[0]), &with).await;
    assert!(read.body.contains(WORD), "{read:?}");
    let with = [("x-viewer", WINDOW)];
    for host in [LANDING, CHAT] {
        let got = ask(addr, ("GET", host, &page), &with).await;
        assert!(got.asks_to_sign_in(), "{host}{page}: {got:?}");
        assert!(!format!("{got:?}").contains(WORD), "{host}{page}: {got:?}");
    }
    for call in &calls {
        let got = ask(addr, ("GET", CHAT, call), &with).await;
        assert_eq!(got.status, 401, "{call}: {got:?}");
        assert!(!got.body.contains(WORD), "{call}: {got:?}");
    }
    front.program.stop().await;
}

/// The one route that the test of every route leaves out.
#[tokio::test]
async fn a_sign_out_is_answered_and_ends_the_sign_in() {
    let mut recorded = Recorded::default();
    for who in [Who::Operator, Who::Nobody] {
        for site in Site::ALL {
            let mut front = Front::of(who).await;
            let cookie = front.cookie(site).await;
            let routes = core_routes(site).into_iter();
            let out: Vec<_> = routes
                .filter(|r| r.handler == Handler::AuthSignout)
                .collect();
            assert_eq!(out.len(), 1, "{site:?}");
            front.ask((site, FACTORY), &out[0], &cookie).await;
            // It is over on every site, whichever it was begun at.
            let path = format!("/factory/{FACTORY}/milestones.json");
            let landing = (who == Who::Operator).then(|| front.landing.clone());
            let asked = ("GET", path.as_str());
            let after = front.ask_at((Site::Landing, FACTORY), asked, &landing, &[]);
            assert_eq!(after.await.status, 401, "{who:?} {site:?}");
            front.program.stop().await;
            recorded.extend(front.recorded);
        }
    }
    recorded.is("a_sign_out");
}

/// A page names its person in all it reads, its stream and the small file by
/// which it asks whose it is among it. For somebody else's page each says 409 and
/// opens nothing, on every site; for the page's own person, for a page that names
/// nobody and with no session the names change nothing. Nothing else there says
/// 409, which would load the page again and again, and the header by which the
/// page knows this 409 is on each of these answers and on no other.
#[tokio::test]
async fn a_page_of_somebody_else_reads_nothing() {
    let front = Front::of(Who::Operator).await;
    let addr = front.addr();
    let mut asked = 0;
    for site in Site::ALL {
        let at = host(site, FACTORY);
        let cookie = front.cookie(site).await.unwrap();
        let mut paths = vec!["/favicon.svg".to_owned(), "/page-press.wire.js".to_owned()];
        for route in core_routes(site) {
            let (method, path) = request_of(&route, FACTORY);
            // Whether the server lives is said to everybody, an annex's call has the
            // person of its session, and what is a sender's no page reads.
            let compared = path != "/health"
                && route.handler != Handler::MessageAnswer
                && !["/auth", "/annex/"].iter().any(|of| path.starts_with(of));
            if method == "GET" && compared {
                let viewer = format!("?viewer={WINDOW}");
                let of_chat = route.handler == Handler::Events;
                paths.push(path + if of_chat { &viewer } else { "" });
            }
        }
        assert!(paths.len() > 3, "{site:?}: {paths:?}");
        for path in &paths {
            for (login, account, other) in [
                (Some("person-9"), Some(ACCOUNT), true),
                (Some(PERSON), Some("8"), true),
                (Some(PERSON), Some(ACCOUNT), false),
                (Some(PERSON), Some(""), false),
                (Some(PERSON), None, false),
                (None, None, false),
            ] {
                let mut with = vec![];
                with.extend(login.map(|l| (NAMED, l)));
                with.extend(account.map(|a| ("x-industry-account", a)));
                let word = |got: &Got| got.header("x-industry-other-person").map(str::to_owned);
                let nobodys = ask(addr, ("GET", &at, path), &with).await;
                assert_ne!(nobodys.status, 409, "{at}{path}: {nobodys:?}");
                assert_eq!(word(&nobodys), None, "{at}{path}: {nobodys:?}");
                with.push(("cookie", &cookie));
                let got = ask(addr, ("GET", &at, path), &with).await;
                let what = format!("{at}{path} {login:?} {account:?}: {got:?}");
                assert_eq!(got.status == 409, other, "{what}");
                assert_eq!(word(&got), other.then(|| "true".to_owned()), "{what}");
                asked += 1;
            }
        }
    }
    front.program.stop().await;
    assert!(asked > 150, "{asked}");
}

/// The value of `name` in the first tag of `page` that has it.
pub(crate) fn attribute<'p>(page: &'p str, name: &str) -> Option<&'p str> {
    let (_, rest) = page.split_once(&format!(" {name}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// What a person who is signed in is given is kept by no cache, the browser's own
/// neither: a page, its data and a stream alike. No refusal has anything to be asked
/// by.
///
/// Each of their pages names the account it was drawn for, and is loaded anew
/// when a browser that held it goes back to it.
#[tokio::test]
async fn what_a_person_is_given_is_kept_by_no_cache() {
    let front = Front::of(Who::Operator).await;
    let addr = front.addr();
    let (mut given, mut refused, mut pages) = (0, 0, 0);
    for site in Site::ALL {
        let cookie = front.cookie(site).await.unwrap();
        let at = host(site, FACTORY);
        for route in core_routes(site) {
            // Whether the server lives is nobody's.
            if [Handler::AuthSignout, Handler::Health].contains(&route.handler) {
                continue;
            }
            let (method, path) = request_of(&route, FACTORY);
            let origin = format!("https://{at}");
            let cookie = Some(cookie.clone());
            let mut with = as_a_page(&origin).to_vec();
            with.extend(of_its_person(method, &cookie));
            // Nothing is there to be asked by.
            with.push(("if-none-match", "*"));
            let got = ask(addr, (method, &at, &path), &with).await;
            let what = format!("{method} {at}{path}: {got:?}");
            let kept = got.header("cache-control");
            assert_eq!(got.header("etag"), None, "{what}");
            assert_ne!(got.status, 304, "{what}");
            if got.status >= 400 {
                assert!([Some(PRIVATE), Some("no-cache")].contains(&kept), "{what}");
                refused += 1;
                continue;
            }
            // The way to another site has nothing of theirs, but for a sign-in's.
            if got.status != 303 || OF_THE_SIGN_IN.contains(&route.handler) {
                assert_eq!(kept, Some(PRIVATE), "{what}");
            }
            given += 1;
            // The page that hands a sign-in on is no page of the shell.
            if !got.body.contains("shell-bar") {
                continue;
            }
            assert_eq!(
                attribute(&got.body, "data-account"),
                Some(ACCOUNT),
                "{what}"
            );
            let held = got.body.split("src=\"");
            let held = held.into_iter().find(|s| s.starts_with("/page-held"));
            let held = held.unwrap_or_else(|| panic!("{what}: no page-held.js"));
            let held = held.split('"').next().unwrap();
            let with = [("cookie", cookie.as_deref().unwrap())];
            let file = ask(addr, ("GET", &at, held), &with).await;
            assert_eq!(file.status, 200, "{at}{held}");
            assert!(file.body.contains("location.reload()"), "{at}{held}");
            let kept = file.header("cache-control").unwrap();
            assert!(!kept.contains("private"), "{at}{held}: {kept}");
            pages += 1;
        }
    }
    // Nobody's page goes by its tag.
    let nobodys = ask(addr, ("GET", LANDING, "/"), &[]).await;
    assert!(nobodys.asks_to_sign_in(), "{nobodys:?}");
    assert_eq!(nobodys.header("cache-control"), Some("no-cache"));
    front.program.stop().await;
    assert!(given > 20 && pages > 5, "{given} answers, {pages} pages");
    assert!(refused > 5, "{refused}");
}

/// Every file of the pages is the same for somebody signed in as for nobody, and may be
/// kept: for good by the name of its bytes, and by its plain one until it is asked for
/// again.
#[tokio::test]
async fn a_file_is_everybodys_and_may_be_kept() {
    let front = Front::of(Who::Operator).await;
    let addr = front.addr();
    let mut files = 0;
    for site in Site::ALL {
        let cookie = front.cookie(site).await.unwrap();
        let at = host(site, FACTORY);
        let hashed = interface_pages::assets::FILES.iter().map(|a| a.path);
        let plain = interface_pages::assets::PLAIN.iter().map(|(path, _)| *path);
        for path in hashed.chain(plain).chain(["/favicon.svg"]) {
            let nobodys = ask(addr, ("GET", &at, path), &[]).await;
            if site == Site::Host && nobodys.status != 200 {
                // It serves the files of its one page alone.
                continue;
            }
            assert_eq!(nobodys.status, 200, "{at}{path}");
            let theirs = ask(addr, ("GET", &at, path), &[("cookie", &cookie)]).await;
            assert_eq!(theirs, nobodys, "{at}{path}");
            let kept = match interface_pages::pages::hashed(path) {
                true => "public, max-age=31536000, immutable",
                false => "no-cache",
            };
            assert_eq!(theirs.header("cache-control"), Some(kept), "{at}{path}");
            files += 1;
        }
    }
    front.program.stop().await;
    assert!(files > 100, "{files}");
}

/// How far it is known whether the person may read the second factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Word {
    /// It is still asked.
    Asked,
    /// The code host gave no answer.
    None,
    Known,
}

/// From now on the workshop knows the second factory, of which nobody has asked
/// yet who may read it.
pub(crate) fn know_the_second(front: &Front) {
    front.r.w.app.set_known(workshop_sync::Known {
        factories: [FACTORY, OFF, SECOND].map(str::to_owned).into(),
        repos: [(FACTORY, REPO), (SECOND, "acme/second")]
            .map(|(f, repo)| (f.to_owned(), repo.to_owned()))
            .into(),
        endpoints: Vec::new(),
    });
}

/// While it is not known yet whether a person may read some factory, each page
/// with a bar says that something may be missing, and its script, which may run
/// there, looks again. Once it is known no page says so, and nobody's page does.
#[tokio::test]
async fn every_page_with_a_bar_says_that_a_word_is_missing() {
    const SAID: &str = "<p class=\"shell-few\" role=\"status\">Industry is still finding out \
                        which factories you may read. What is missing comes by itself.</p>";
    use Handler::{
        ChatPage, ChatTicketPage, FactoryPage, HostTicketPage, Landing, MilestonesPage, Room,
        ShellSignin, ShellTicketPage,
    };
    // A new page with a bar is added here. No annex has a view here: its page is
    // held by the tests of `view_lists.rs`.
    let with_a_bar = [
        ChatPage,
        ChatTicketPage,
        FactoryPage,
        HostTicketPage,
        Landing,
        MilestonesPage,
        Room,
        ShellSignin,
        ShellTicketPage,
    ];
    let with_a_bar = BTreeSet::from(with_a_bar.map(|h| format!("{h:?}")));
    for word in [Word::Asked, Word::None, Word::Known] {
        let front = Front::of(Who::Operator).await;
        let mut asks = Vec::new();
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                // What a page's script reads has no bar.
                let data = [".json", "/live", "/events"]
                    .iter()
                    .any(|end| path.ends_with(end))
                    || path.starts_with("/api/");
                if method == "GET" && !data && !path.starts_with("/auth") {
                    asks.push((
                        route.handler,
                        host(site, FACTORY),
                        path,
                        cookie.clone().unwrap(),
                    ));
                }
            }
        }
        know_the_second(&front);
        if word == Word::None {
            front
                .r
                .second
                .facts_fail(Some(tehas_ports::Outcome::Unavailable {
                    why: tehas_ports::Passing::Timeout,
                    sent: tehas_ports::Sent::Maybe,
                }));
        }
        let hold = (word == Word::Asked).then(|| front.r.second.hold());
        let addr = front.addr();
        // Several at once, since each page waits a while for the word, and no more
        // than a person has places.
        let mut answers = Vec::new();
        for some in asks.chunks(4) {
            let some = some.iter().cloned().map(|(handler, at, path, cookie)| {
                tokio::spawn(async move {
                    let with = [("cookie", cookie.as_str())];
                    let theirs = ask(addr, ("GET", &at, &path), &with).await;
                    let nobodys = ask(addr, ("GET", &at, &path), &[]).await;
                    (handler, at, path, cookie, theirs, nobodys)
                })
            });
            for answer in some.collect::<Vec<_>>() {
                answers.push(answer.await.unwrap());
            }
        }
        let mut met = BTreeSet::new();
        for answer in answers {
            let (handler, at, path, cookie, theirs, nobodys) = answer;
            let (at, cookie) = (at.as_str(), cookie.as_str());
            let what = format!("{word:?} {at}{path}");
            assert!(!nobodys.body.contains("shell-few"), "{what}: {nobodys:?}");
            if !theirs.body.contains("class=\"shell-bar\"") {
                continue;
            }
            assert_eq!(theirs.status, 200, "{what}");
            met.insert(format!("{handler:?}"));
            let missing = word != Word::Known;
            assert_eq!(theirs.body.contains(SAID), missing, "{what}: {theirs:?}");
            let script = theirs
                .body
                .split("<script type=\"module\" src=\"")
                .find(|s| s.starts_with("/page-seen."))
                .and_then(|s| s.split_once("\"></script>"));
            assert!(missing <= script.is_some(), "{what}: no script");
            let Some((script, _)) = script.filter(|_| missing) else {
                continue;
            };
            let policy = theirs
                .headers
                .iter()
                .find(|(name, _)| name == "content-security-policy");
            for may in ["script-src 'self';", "connect-src 'self';"] {
                assert!(policy.unwrap().1.contains(may), "{what}: {policy:?}");
            }
            let served = ask(addr, ("GET", at, script), &[("cookie", cookie)]).await;
            assert_eq!(served.status, 200, "{what}: {script}");
            for import in served.body.split(" from \"").skip(1) {
                let import = import.split('"').next().unwrap().trim_start_matches('.');
                let got = ask(addr, ("GET", at, import), &[("cookie", cookie)]).await;
                assert_eq!(got.status, 200, "{what}: {import}");
            }
        }
        drop(hold);
        assert_eq!(met, with_a_bar, "{word:?}");
        front.program.stop().await;
    }
}

/// The page of a public repository's factory, which somebody not signed in may
/// open, says nothing of their rights: nobody's are asked.
#[tokio::test]
async fn the_page_of_a_visitor_says_nothing_of_rights() {
    let front = Front::of(Who::Visitor).await;
    know_the_second(&front);
    for path in ["/", "/signin", &format!("/factory/{FACTORY}")] {
        let got = ask(front.addr(), ("GET", LANDING, path), &[]).await;
        assert_eq!(got.status, 200, "{path}");
        assert!(got.body.contains("class=\"shell-bar\""), "{path}: {got:?}");
        assert!(!got.body.contains("shell-few"), "{path}: {got:?}");
    }
    front.program.stop().await;
}

/// Why it is not found out whether a person may read a factory, where asking
/// again tells no more.
#[derive(Clone, Copy, Debug)]
enum Doubt {
    /// The code host refuses the person the question.
    Forbidden,
    /// The workshop has no way to the code host for this factory.
    NotReached,
}

/// Every read of the factory at the program, asked by who is signed in while
/// `doubt` stands: none opens, and none leads to the sign-in, whether or not
/// the program knows the refusal that the workshop's socket gives it.
async fn in_doubt_the_program_opens_nothing(doubt: Doubt) {
    let front = Front::reached(Who::Operator, !matches!(doubt, Doubt::NotReached)).await;
    let cookies = front.signed_in().await;
    if let Doubt::Forbidden = doubt {
        let forbidden = Some(tehas_ports::Outcome::Forbidden);
        front.r.persons.facts_fail(forbidden);
    }
    let status = match doubt {
        Doubt::Forbidden => 403,
        Doubt::NotReached => 503,
    };
    // The state is there: the workshop's own answer to the program is that.
    let path = format!("/v1/f/{FACTORY}/queue");
    let (own, _, body) = front.r.w.call_as(READER, "GET", &path).await;
    assert_eq!(own, status, "{doubt:?}: {body:?}");
    let mut asked = 0;
    for (site, cookie) in Site::ALL.into_iter().zip(&cookies) {
        let at = host(site, FACTORY);
        let cookie = cookie.as_deref().unwrap();
        for route in core_routes(site) {
            let of_f = route.registration.prefix.as_str().contains("{factory}");
            let (method, path) = request_of(&route, FACTORY);
            if method != "GET" || !of_f {
                continue;
            }
            let got = ask(front.addr(), (method, &at, &path), &[("cookie", cookie)]).await;
            let what = format!("{doubt:?}: {at}{path}: {got:?}");
            assert!(matches!(got.status, 403 | 404 | 502 | 503), "{what}");
            asked += 1;
        }
    }
    assert!(asked > 5, "only {asked} were asked");
    let with = [("cookie", front.landing.as_str())];
    let landing = ask(front.addr(), ("GET", LANDING, "/"), &with).await;
    assert_eq!(landing.status, 200, "{doubt:?}: {landing:?}");
    assert!(!landing.asks_to_sign_in(), "{doubt:?}: {landing:?}");
    front.program.stop().await;
}

#[tokio::test]
async fn whom_the_code_host_refuses_is_let_in_by_no_program() {
    in_doubt_the_program_opens_nothing(Doubt::Forbidden).await;
}

#[tokio::test]
async fn a_factory_that_is_not_reached_is_opened_by_no_program() {
    in_doubt_the_program_opens_nothing(Doubt::NotReached).await;
}
