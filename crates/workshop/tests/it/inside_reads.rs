//! The calls behind the pages a script draws, and the streams, over the
//! program's socket (`src/inside/`): asked with the pinned Interface's own
//! client, and held to what the same App answers a browser.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use interface_inside::{Call, Error, Event, Events, Inside, Live, PersonHandle, Start};
use interface_model::usage::LiveLine;
use serde_json::{Value, json};
use tehas_ports::fake::World;
use tehas_ports::{AccountKind, Lost, Outcome, Passing, Refusal, Sent, Standing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use workshop::web::App;
use workshop_auth::Person;
use workshop_sessions::Keep;
use workshop_sync::ticket_chat::Setup;

use crate::doors::send;
use crate::inside::{ACCOUNT, PERSON, Program, State, Workshop, cut_run, cut_seen};
use crate::ports_fake::{self, Counted, PersonSite};
use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING, OFF, REPO};
use crate::ticket_page::issue;
use crate::web::{milestone_view, report};

const CHAT: &str = "chat.example.org";
/// The handle of [`PERSON`], who reads the repository.
pub(crate) const READER: &str = "handle-of-the-reader";
/// The handle of somebody the repository does not know.
pub(crate) const STRANGER: &str = "handle-of-a-stranger";
/// The handle of somebody whose token the code host takes no more.
pub(crate) const GONE: &str = "handle-of-one-gone";
const WINDOW: &str = "w0123456789abcdef01234567";
const UNSURE: &str = "urn:tehas:industry:unsure";
/// Longer than any of these waits takes when all is well.
const SOON: Duration = Duration::from_secs(10);

pub(crate) struct Rig {
    pub(crate) w: Workshop,
    pub(crate) cookie: String,
    pub(crate) inside: Inside,
    pub(crate) world: World,
    /// The site as a person reaches it, which can hide its repository.
    pub(crate) persons: PersonSite,
    /// The same for a second factory, [`SECOND`], which a test makes known.
    pub(crate) second: PersonSite,
}

/// A factory that is not known until a test says so.
pub(crate) const SECOND: &str = "acme-second";

/// A workshop with something to answer to each call, whose one repository is
/// public or not.
pub(crate) async fn rig(public: bool) -> Rig {
    rig_of(Workshop::read().await, public).await
}

/// [`rig`] of a workshop that is there already.
pub(crate) async fn rig_of(read: (Workshop, String), public: bool) -> Rig {
    rig_with(read, public, true, Default::default()).await
}

/// [`rig`], where the word whether the repository is public was `heard`
/// ahead of the calls, or never yet, and whose factory takes work from
/// `markers`.
pub(crate) async fn rig_with(
    read: (Workshop, String),
    public: bool,
    heard: bool,
    markers: BTreeSet<String>,
) -> Rig {
    rig_reached(read, (public, heard), markers, true).await
}

/// [`rig_with`], where the workshop has a way to the code host for its first
/// factory only if that is `reached`.
pub(crate) async fn rig_reached(
    (w, cookie): (Workshop, String),
    (public, heard): (bool, bool),
    markers: BTreeSet<String>,
    reached: bool,
) -> Rig {
    let world = World::new().with_account(PERSON, AccountKind::Person, Standing::Read);
    let world = world.with_account("stranger", AccountKind::Person, Standing::None);
    let world = if public { world } else { world.private() };
    let person = |login: &str| Person::new(login.to_owned(), "made-up".into());
    let reader = w.person.clone().unwrap();
    let stranger = person("stranger");
    for p in [&reader, &stranger] {
        world.clone().person(p.key(), p.login.as_str());
    }
    let people = [
        (READER, reader),
        (STRANGER, stranger),
        (GONE, person("gone")),
    ];
    let people = people.map(|(handle, p)| (handle.to_owned(), p));
    *w.people.lock().unwrap() = BTreeMap::from(people);
    let site = Counted::new(&world);
    site.name(&ports_fake::put(
        &world,
        &issue(9, &["tehas:ready"], vec![]),
    ));
    let persons = PersonSite::new(site.site());
    let of_second = World::new().with_account(PERSON, AccountKind::Person, Standing::Read);
    let reader = w.person.as_ref().unwrap();
    let of_second = of_second.private().person(reader.key(), PERSON);
    let second = PersonSite::new(Counted::new(&of_second).site());
    let mut sites = BTreeMap::from([(SECOND.to_owned(), second.site())]);
    if reached {
        sites.insert(FACTORY.to_owned(), persons.site());
    }
    w.app.keep_tickets(
        vec![Setup {
            factory: FACTORY.into(),
            repo: REPO.into(),
            tickets: settings::Tickets::Managed,
            markers,
            machine: Default::default(),
        }],
        sites,
    );
    // Read ahead, and not by the person's site, which counts what is asked.
    let ahead = BTreeMap::from([(FACTORY.to_owned(), site.site())]);
    if heard {
        w.app.read_public_words(&ahead).await;
    }
    if !w.milestones_unread {
        w.app.milestones_read(FACTORY, Ok(milestone_view(true)));
    }
    w.app.note(FACTORY, "one");
    w.app.note(FACTORY, "two");
    let mut held = w.store.waits(FACTORY).unwrap();
    held.record(workshop_sessions::waits_of(report(), net::now()));
    w.store.set_waits(FACTORY, &held).unwrap();
    let inside = Inside::new(&w.socket);
    Rig {
        w,
        cookie,
        inside,
        world,
        persons,
        second,
    }
}

pub(crate) fn of(handle: &str) -> Call {
    Call::none().person(PersonHandle::new(handle))
}

/// What a call was answered, in one word or its status and kind.
fn said<T>(got: Result<T, Error>) -> String {
    match got {
        Ok(_) => "answered".to_owned(),
        Err(Error::SignedOut { .. }) => "signed-out".to_owned(),
        // The client says so of a 5xx that says nothing of itself.
        Err(Error::Quiet(_)) => "quiet".to_owned(),
        Err(Error::Problem { status, kind, .. }) => {
            format!("{} {}", status.as_u16(), kind.unwrap_or_default())
        }
        Err(e) => panic!("{e}"),
    }
}

/// Every call for a person, 9 to 17, of factory `f`: its number and what it
/// was answered.
async fn every(r: &Rig, f: &str, call: &Call) -> Vec<(u8, String)> {
    let i = &r.inside;
    let window = call.clone().window(WINDOW);
    vec![
        (9, said(i.factories(call).await)),
        (10, said(i.milestones(f, call).await)),
        (11, said(i.releases(f, call).await)),
        (12, said(i.ticket(f, 9, call).await)),
        (13, said(i.ticket_events(f, 9, None, call).await)),
        (14, said(i.lines(f, None, call).await)),
        (15, said(i.events(f, None, None, &window).await)),
        (16, said(i.queue(f, call).await)),
        (17, said(i.waits(f, call).await)),
    ]
}

fn json(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

/// `v` with no age in it, which counts on between two asks.
fn ageless(mut v: Value) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.remove("age");
    }
    for row in v.as_array_mut().into_iter().flatten() {
        if let Some(o) = row.as_object_mut() {
            o.remove("waiting");
        }
    }
    v
}

// --- what is answered -----------------------------------------------------------

#[tokio::test]
async fn each_read_is_what_a_browser_is_answered() {
    let r = rig(true).await;
    let (i, call) = (&r.inside, of(READER));
    let reads: [(&str, &str, Result<Bytes, Error>); 8] = [
        (
            CHAT,
            "/api/factories",
            i.factories(&call).await.map(|(body, _)| body),
        ),
        (
            LANDING,
            "/factory/acme-web/milestones.json",
            i.milestones(FACTORY, &call).await,
        ),
        (
            LANDING,
            "/factory/acme-web/releases.json",
            i.releases(FACTORY, &call).await,
        ),
        (
            LANDING,
            "/api/acme-web/ticket/9",
            i.ticket(FACTORY, 9, &call).await,
        ),
        (
            CHAT,
            "/api/acme-web/lines",
            i.lines(FACTORY, None, &call).await,
        ),
        (
            CHAT,
            "/api/acme-web/lines?after=1",
            i.lines(FACTORY, Some(1), &call).await,
        ),
        (CHAT, "/api/acme-web/queue", i.queue(FACTORY, &call).await),
        (CHAT, "/api/acme-web/waits", i.waits(FACTORY, &call).await),
    ];
    for (host, path, got) in reads {
        let got = json(&got.unwrap_or_else(|e| panic!("{path}: {e}")));
        let cookie = [("cookie", r.cookie.as_str())];
        let (status, _, want) = raw(r.w.addr, "GET", host, path, &cookie, None).await;
        assert_eq!(status, 200, "{path}");
        assert_eq!(ageless(got.clone()), ageless(json(&want)), "{path}");
        let empty = [json!([]), json!({}), Value::Null].contains(&got);
        assert!(!empty, "{path} has nothing to compare");
    }
}

/// The lines after the one named, and what is no number.
#[tokio::test]
async fn the_lines_begin_after_the_one_named() {
    let r = rig(true).await;
    let all = json(&r.inside.lines(FACTORY, None, &of(READER)).await.unwrap());
    let all = all.as_array().unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
    let first = all[0]["seq"].as_u64().unwrap();
    let rest = r.inside.lines(FACTORY, Some(first), &of(READER)).await;
    assert_eq!(json(&rest.unwrap()), json!([all[1]]));
    let path = "/v1/f/acme-web/lines?after=x";
    let (status, _, body) = r.w.call_as(READER, "GET", path).await;
    assert_eq!(status, 400);
    assert_eq!(json(&body)["title"], "after is not a number");
}

// --- who is answered ------------------------------------------------------------

fn all_but(word: &str, others: &[(u8, &str)]) -> Vec<(u8, String)> {
    let word = |n| {
        let other = others.iter().find(|(m, _)| *m == n);
        other.map_or(word, |(_, w)| *w).to_owned()
    };
    (9..=17).map(|n| (n, word(n))).collect()
}

/// What the code host said of one sign-in is that sign-in's alone, also where
/// another has the same login: here one that may read the repository, and one
/// of another account that may not.
#[tokio::test]
async fn each_sign_in_of_a_login_reads_its_own_answer_on_the_socket() {
    let r = rig(false).await;
    let next = "next-of-the-login";
    let person = Person::signed_in(PERSON.into(), "9".into(), "made-up".into(), i64::MAX);
    r.world.clone().person(person.key(), "stranger");
    r.w.people.lock().unwrap().insert(next.to_owned(), person);
    let own = all_but("answered", &[]);
    assert_eq!(every(&r, FACTORY, &of(READER)).await, own);
    // The site hides the repository from whoever is asked about from now on.
    r.persons.hide(true);
    let want = all_but("403 not-a-reader", &[(9, "answered")]);
    assert_eq!(every(&r, FACTORY, &of(next)).await, want);
    assert_eq!(every(&r, FACTORY, &of(READER)).await, own, "what was kept");
}

/// What the socket answers of a factory with a public repository to nobody
/// signed in, with why. Every other call under `/v1/f/` wants a person.
const OPEN_TO_NOBODY: [(&str, &str, &str); 2] = [
    (
        "GET",
        "/v1/f/{f}/milestones",
        "the Milestones page of a public repository is shown to anybody",
    ),
    (
        "GET",
        "/v1/f/{f}/releases",
        "the Releases page of a public repository is shown to anybody",
    ),
];

/// Why a call that is of every factory may answer nobody.
const BY_CALLER: &str = "of each factory what its caller may read";
/// Why the call of a framed view, which names its factory in a header, may.
const OF_A_VIEW: &str = "it wants a person, and says so before it looks at the path";

/// Every call that is not under `/v1/f/{f}/`, with why it may answer one that
/// names no person. A factory's own calls belong under that path, where each is
/// shut by [`every_call_of_a_factory_wants_a_person_or_is_named`].
const OUTSIDE_A_FACTORY: [(&str, &str, &str); 17] = [
    (
        "GET",
        "/v1/hello",
        "the program's start: it names every factory, which is right for the \
         program's own socket",
    ),
    ("GET", "/v1/status", BY_CALLER),
    ("GET", "/v1/usage", BY_CALLER),
    ("GET", "/v1/live", BY_CALLER),
    ("GET", "/v1/known", BY_CALLER),
    ("GET", "/v1/activity", BY_CALLER),
    ("GET", "/v1/line", BY_CALLER),
    ("GET", "/v1/annexes", BY_CALLER),
    ("ANY", "/v1/public/{*rest}", "the public addresses alone"),
    ("ANY", "/v1/relay/", OF_A_VIEW),
    ("ANY", "/v1/relay/{*rest}", OF_A_VIEW),
    ("DELETE", "/v1/people", "a sign-out, which tells nothing"),
    ("POST", "/v1/people/link", "a sign-in has nobody yet"),
    ("POST", "/v1/people/exchange", "a sign-in has nobody yet"),
    ("GET", "/v1/people/reads/{f}", BY_CALLER),
    ("GET", "/v1/factories", "it wants a person"),
    ("POST", "/v1/people/frame", "it wants a person"),
];

/// A call outside a factory's path is on [`OUTSIDE_A_FACTORY`] with its why, so
/// that none tells of a factory where the law of those calls does not look.
#[test]
fn every_call_outside_a_factory_is_named() {
    let routes = crate::inside_calls::routes().into_iter();
    let outside = routes.filter(|(_, shape)| !shape.starts_with("/v1/f/{f}/"));
    let outside: BTreeSet<_> = outside.collect();
    let named = OUTSIDE_A_FACTORY.map(|(method, shape, _)| (method.to_owned(), shape.to_owned()));
    assert_eq!(outside, BTreeSet::from(named), "the router, and the list");
}

/// Every call of a factory that the router has, read from the router itself,
/// refuses nobody signed in also where the repository is public, but for
/// [`OPEN_TO_NOBODY`]. So a call that is added is shut, or named there.
#[tokio::test]
async fn every_call_of_a_factory_wants_a_person_or_is_named() {
    let r = rig(true).await;
    let mut wrong = Vec::new();
    let (mut open, mut walked) = (BTreeSet::new(), 0);
    for (method, shape) in crate::inside_calls::routes() {
        let Some(rest) = shape.strip_prefix("/v1/f/{f}/") else {
            // [`OUTSIDE_A_FACTORY`] has it.
            continue;
        };
        let rest = rest.split('/').map(|part| match part {
            "{n}" => "9",
            part if part.starts_with('{') => "1",
            part => part,
        });
        let path = format!("/v1/f/{FACTORY}/{}", rest.collect::<Vec<_>>().join("/"));
        let named = OPEN_TO_NOBODY
            .iter()
            .find(|o| (o.0, o.1) == (&method, &shape));
        // Whatever takes every method is asked by each.
        let methods = match method.as_str() {
            "ANY" => vec!["GET", "POST", "PUT", "PATCH", "DELETE"],
            one => vec![one],
        };
        for method in methods {
            let stream = UnixStream::connect(&r.w.socket).await.unwrap();
            let body = Full::new(Bytes::from(if method == "GET" { "" } else { "{}" }));
            let with = [("x-industry-viewer", WINDOW)];
            let got = send(stream, (method, "ui.sock", &path), &with, body).await;
            let status = got.status().as_u16();
            // What is let in may be a stream, which has no end to read to.
            let kind = match status {
                401 => {
                    let body = got.into_body().collect().await.unwrap().to_bytes();
                    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                    body["type"].as_str().unwrap_or_default().to_owned()
                }
                _ => String::new(),
            };
            let shut = (status, kind.as_str()) == (401, "urn:tehas:industry:sign-in");
            walked += 1;
            match named {
                Some((method, shape, _)) if status == 200 => {
                    open.insert((*method, *shape));
                }
                None if shut => {}
                _ => wrong.push(format!("{method} {shape}: {status} {kind}")),
            }
        }
    }
    assert!(wrong.is_empty(), "to nobody signed in: {wrong:#?}");
    let named = OPEN_TO_NOBODY.map(|(method, shape, _)| (method, shape));
    assert_eq!(open, BTreeSet::from(named), "take off what is no more");
    assert!(walked >= 14, "only {walked} were walked");
}

/// What nobody signed in is answered of `f`, whole but for its date.
async fn whole(r: &Rig, f: &str, rest: &str) -> (u16, hyper::HeaderMap, Bytes) {
    let path = format!("/v1/f/{f}/{rest}");
    let (status, mut headers, body) = r.w.call_with_headers("GET", &path).await;
    headers.remove("date");
    (status, headers, body)
}

/// Nobody signed in reads what a public repository shows anyone, which its
/// chat is not, and of a private one no more than of a name that is no factory.
///
/// Two locks hold the chat's stream: the call asks for a person, and what holds
/// the stream refuses nobody as well. With one of them gone this stays green.
#[tokio::test]
async fn nobody_reads_a_public_repository_alone() {
    let r = rig(true).await;
    let want = all_but("401 sign-in", &[(10, "answered"), (11, "answered")]);
    assert_eq!(every(&r, FACTORY, &Call::none()).await, want);
    for rest in ["milestones", "releases"] {
        let path = format!("/v1/f/{FACTORY}/{rest}");
        let (_, _, body) = r.w.call_with_headers("GET", &path).await;
        assert!(json(&body)["view"].is_object(), "{rest}: {body:?}");
    }
    let shut = [
        "ticket/9",
        "ticket/9/events",
        "lines",
        "events",
        "queue",
        "waits",
    ];
    let mut of_the_public = Vec::new();
    for rest in shut {
        of_the_public.push(whole(&r, FACTORY, rest).await);
    }
    for f in [OFF, "no-such"] {
        let want = all_but("401 sign-in", &[]);
        assert_eq!(every(&r, f, &Call::none()).await, want, "{f}");
    }
    let r = rig(false).await;
    for f in [FACTORY, "no-such"] {
        let want = all_but("401 sign-in", &[]);
        assert_eq!(every(&r, f, &Call::none()).await, want, "{f}");
    }
    for (rest, public) in shut.into_iter().zip(of_the_public) {
        assert_eq!(whole(&r, FACTORY, rest).await, public, "{rest}");
    }
    for rest in [
        "milestones",
        "releases",
        "ticket/9",
        "ticket/9/events",
        "lines",
        "events",
        "queue",
        "waits",
        "held",
    ] {
        let none = whole(&r, "no-such", rest).await;
        assert_eq!(whole(&r, FACTORY, rest).await, none, "{rest}");
    }
}

/// The status of a page or a call, whose body is not read: it may be a stream.
async fn status_of(r: &Rig, host: Option<&str>, path: &str, with: &[(&str, &str)]) -> u16 {
    let nothing = Full::new(Bytes::new());
    let got = match host {
        None => {
            let stream = UnixStream::connect(&r.w.socket).await.unwrap();
            send(stream, ("GET", "ui.sock", path), with, nothing).await
        }
        Some(host) => {
            let stream = tokio::net::TcpStream::connect(r.w.addr).await.unwrap();
            send(stream, ("GET", host, path), with, nothing).await
        }
    };
    got.status().as_u16()
}

/// A person has of a public repository what nobody signed in has, whatever the
/// code host says of them, at the first try as at each after it. Its chat, a
/// ticket's data and their streams ask for the person's own right.
#[tokio::test]
async fn a_public_repository_is_shown_to_a_person_as_to_nobody() {
    let away = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    for (o, strict, page) in [
        (Outcome::Forbidden, "403 forbidden", 403),
        (Outcome::NotFound, "403 not-a-reader", 403),
        (away, "503 unsure", 502),
    ] {
        // Each door is the first one that is tried.
        for first in 0..4 {
            let r = rig(true).await;
            r.persons.facts_fail(Some(o.clone()));
            for at in 0..12 {
                let said = format!("{o:?}, try {at} from {first}");
                match (first + at) % 4 {
                    0 => {
                        let word = r.inside.reads(FACTORY, &of(READER)).await;
                        assert_eq!(word, interface_inside::Reads::Yes, "{said}");
                    }
                    1 => {
                        let as_a_person = [("x-industry-person", READER)];
                        let path = "/v1/live?factory=acme-web";
                        let live = status_of(&r, None, path, &as_a_person).await;
                        assert_eq!(live, 200, "{said}");
                    }
                    2 => {
                        let open = [(9, "answered"), (10, "answered"), (11, "answered")];
                        let got = every(&r, FACTORY, &of(READER)).await;
                        assert_eq!(got, all_but(strict, &open), "{said}");
                    }
                    _ => {
                        let cookie = [("cookie", r.cookie.as_str())];
                        for (host, path, nobody, person) in [
                            (LANDING, "/factory/acme-web", 200, 200),
                            (LANDING, "/factory/acme-web/milestones", 200, 200),
                            (LANDING, "/factory/acme-web/milestones.json", 200, 200),
                            (LANDING, "/factory/acme-web/releases", 200, 200),
                            (LANDING, "/factory/acme-web/releases.json", 200, 200),
                            (LANDING, "/factory/acme-web/live", 200, 200),
                            (LANDING, "/f/acme-web/t/9", 200, 200),
                            (CHAT, "/acme-web/ticket/9", 200, 200),
                            (LANDING, "/api/acme-web/ticket/9", 401, page),
                            (LANDING, "/api/acme-web/ticket/9/events", 401, page),
                            (CHAT, "/api/acme-web/lines", 401, page),
                            (CHAT, "/api/acme-web/events?viewer=w1", 401, page),
                            (CHAT, "/api/acme-web/waits", 401, page),
                            (CHAT, "/api/acme-web/queue", 401, page),
                        ] {
                            let got = [
                                status_of(&r, Some(host), path, &[]).await,
                                status_of(&r, Some(host), path, &cookie).await,
                            ];
                            assert_eq!(got, [nobody, person], "{said}: {host}{path}");
                        }
                    }
                }
            }
        }
    }
}

/// A person reads a private repository when the code host lets them.
#[tokio::test]
async fn a_person_reads_what_they_may_read() {
    let r = rig(false).await;
    let want = all_but("answered", &[]);
    assert_eq!(every(&r, FACTORY, &of(READER)).await, want);
    // The list is answered to anybody signed in, with what they may read.
    let nine = (9, "answered");
    r.persons.hide(true);
    let want = all_but("403 not-a-reader", &[nine]);
    assert_eq!(every(&r, FACTORY, &of(STRANGER)).await, want);
    r.persons.hide(false);
    let want = all_but("signed-out", &[]);
    assert_eq!(every(&r, FACTORY, &of(GONE)).await, want);
    // A name that is no factory is not there for somebody signed in.
    let want = all_but("404 not-found", &[nine]);
    assert_eq!(every(&r, "no-such", &of(READER)).await, want);
    // Nor is a ticket that there is not. The call is there.
    let none = r.inside.ticket(FACTORY, 77, &of(READER)).await;
    assert_eq!(said(none), "404 not-found");
}

/// A handle that names nobody is refused everywhere, also where nobody
/// signed in is answered.
#[tokio::test]
async fn a_handle_nobody_has_is_refused() {
    let r = rig(true).await;
    for handle in ["no-such-handle", PERSON] {
        let want = all_but("signed-out", &[]);
        assert_eq!(every(&r, FACTORY, &of(handle)).await, want, "{handle}");
    }
}

/// The handles of the workshop's own people: each names its person until it
/// ends.
#[tokio::test]
async fn a_handle_names_its_person_until_it_ends() {
    let r = rig(false).await;
    let people = r.w.app.people();
    let now = workshop::Moment::now();
    let handle = people.open(r.w.person.clone().unwrap(), now).unwrap();
    let handles = workshop::handles_of(people.clone());
    let person = handles(handle.expose()).unwrap();
    assert_eq!(person.login, PERSON);
    assert!(
        handles(person.key()).is_none(),
        "the lender's key is no handle"
    );
    people.end(handle.expose());
    assert!(handles(handle.expose()).is_none());
}

/// A read that the code host refuses for the person's token ends every handle
/// of theirs. That is all: their session on the web goes on, and so does a
/// later sign-in when a call that was under way with an ended one is refused.
#[tokio::test]
async fn a_refused_read_ends_the_handles_of_its_person() {
    let r = rig(false).await;
    let (people, now) = (r.w.app.people(), workshop::Moment::now());
    let open = || {
        let account = "7".to_owned();
        let person = Person::signed_in(PERSON.into(), account, "made-up".into(), now.wall + 3600);
        people.open(person, now).unwrap()
    };
    let (gone, other) = (open(), open());
    let lives = |handle: &redact::Secret| people.person(handle.expose(), now);
    let asked = lives(&gone).unwrap();
    r.w.people.lock().unwrap().insert("asked".into(), asked);
    let mut later = Vec::new();
    for _ in 0..2 {
        let queue = r.inside.queue(FACTORY, &of("asked")).await;
        assert_eq!(said(queue), "signed-out");
        assert!(lives(&gone).is_none() && lives(&other).is_none());
        assert!(later.iter().all(|handle| lives(handle).is_some()));
        later.push(open());
    }
    let cookie = [("cookie", r.cookie.as_str())];
    let (status, _, _) = raw(r.w.addr, "GET", CHAT, "/api/factories", &cookie, None).await;
    assert_eq!(status, 200);
}

/// What `path` answers the header lines `lines`, sent as they are.
async fn written(r: &Rig, path: &str, lines: &[u8]) -> String {
    let mut s = tokio::net::UnixStream::connect(&r.w.socket).await.unwrap();
    let ask = format!("GET {path} HTTP/1.0\r\nHost: x\r\n");
    let ask = [ask.as_bytes(), lines, b"\r\n"].concat();
    s.write_all(&ask).await.unwrap();
    let mut got = String::new();
    let end = tokio::time::timeout(SOON, s.read_to_string(&mut got)).await;
    end.expect("an answer that ends").unwrap();
    got
}

/// A handle that is empty or no text is a handle still, and two are none
/// that is good. None is taken for nobody, who is told to sign in.
#[tokio::test]
async fn an_odd_handle_or_two_are_refused() {
    let r = rig(true).await;
    let queue = "/v1/f/acme-web/queue";
    let ask = async |handles: &[&[u8]]| {
        let line = |h: &&[u8]| [b"x-industry-person: ", *h, b"\r\n"].concat();
        let lines: Vec<u8> = handles.iter().flat_map(line).collect();
        written(&r, queue, &lines).await
    };
    let good = READER.as_bytes();
    let got = ask(&[good]).await;
    assert!(got.starts_with("HTTP/1.0 200 "), "{got}");
    let got = ask(&[]).await;
    assert!(got.starts_with("HTTP/1.0 401 "), "{got}");
    assert!(got.contains("urn:tehas:industry:sign-in"), "{got}");
    let joined = format!("{READER}, {READER}");
    let odd: [&[&[u8]]; 7] = [
        &[b""],
        &[b"\xff"],
        &[joined.as_bytes()],
        &[good, good],
        &[good, b"no-such"],
        &[b"no-such", good],
        &[b"", good],
    ];
    for handles in odd {
        let got = ask(handles).await;
        assert!(got.starts_with("HTTP/1.0 401 "), "{handles:?}: {got}");
        assert!(got.contains("urn:tehas:industry:signed-out"), "{got}");
    }
}

/// A call that names two windows is refused as one that names none.
#[tokio::test]
async fn two_windows_are_none() {
    let r = rig(true).await;
    let person = format!("x-industry-person: {READER}\r\n");
    let two = format!("{person}x-industry-viewer: {WINDOW}\r\nx-industry-viewer: another\r\n");
    for lines in [&two, &person] {
        let got = written(&r, "/v1/f/acme-web/events", lines.as_bytes()).await;
        assert!(got.starts_with("HTTP/1.0 400 "), "{lines}: {got}");
    }
    let tab = &r.w.app.board().tabs[FACTORY];
    assert_eq!(tab.presence.lock().unwrap().here(net::now()), 0);
}

/// Where the code host does not say who may read, nobody reads: a failure of
/// its own opens a repository to no person, and its silence to nobody signed
/// in, though the repository is public. A person hears that it is not known,
/// whatever was answered in the word's place, and that they may not only where
/// it refuses the person themselves.
#[tokio::test]
async fn a_code_host_that_does_not_answer_lets_nobody_in() {
    let away = |why| Outcome::Unavailable {
        why,
        sent: Sent::Maybe,
    };
    // Each with what a page at the people's address has it as.
    let no_word = [
        (away(Passing::Server), 502),
        (away(Passing::Timeout), 502),
        (Outcome::Forbidden, 403),
        (Outcome::Conflict(Lost::Changed), 502),
        (Outcome::Refused(Refusal::Invalid), 422),
    ];
    let unsure = all_but("503 unsure", &[(9, "answered")]);
    let forbidden = all_but("403 forbidden", &[(9, "answered")]);
    let answered = all_but("answered", &[]);
    for (o, page) in no_word {
        let read = Workshop::read().await;
        let r = rig_with(read, true, false, Default::default()).await;
        r.persons.facts_fail(Some(o.clone()));
        let want = all_but("401 sign-in", &[]);
        assert_eq!(every(&r, FACTORY, &Call::none()).await, want, "{o:?}");
        let (want, live) = match o {
            Outcome::Forbidden => (&forbidden, (403, json!("urn:tehas:industry:forbidden"))),
            _ => (&unsure, (503, json!(UNSURE))),
        };
        assert_eq!(&every(&r, FACTORY, &of(READER)).await, want, "{o:?}");
        let path = "/v1/live?factory=acme-web";
        let (status, _, body) = r.w.call_as(READER, "GET", path).await;
        let kind = json(&body)["type"].clone();
        assert_eq!((status, kind), live, "{o:?}");

        // The sentence is the page's, which keeps its status.
        let cookie = [("cookie", r.cookie.as_str())];
        let path = "/factory/acme-web/milestones.json";
        let (status, _, web) = raw(r.w.addr, "GET", LANDING, path, &cookie, None).await;
        assert_eq!(status, page, "{o:?}");
        let path = "/v1/f/acme-web/milestones";
        let (_, _, body) = r.w.call_as(READER, "GET", path).await;
        assert_eq!(json(&body)["title"], json(&web)["title"], "{o:?}");

        // The person is known then, and what they may do is not.
        r.persons.facts_fail(None);
        r.persons.standing_fails(Some(o.clone()));
        assert_eq!(every(&r, FACTORY, &of(READER)).await, unsure, "{o:?}");
        // A doubt is not kept as a no.
        r.persons.standing_fails(None);
        assert_eq!(every(&r, FACTORY, &of(READER)).await, answered, "{o:?}");
    }
    // Whose sign-in it is, is not found; and the App's own was refused.
    let r = rig(true).await;
    let open = [(9, "answered"), (10, "answered"), (11, "answered")];
    let unsure = all_but("503 unsure", &open);
    r.persons.me_fails(Some(Outcome::NotFound));
    let no_way = all_but("503 no-way-to-tell", &open);
    assert_eq!(every(&r, FACTORY, &of(READER)).await, no_way);
    r.persons.me_fails(None);
    r.persons.standing_fails(Some(Outcome::SignedOut));
    assert_eq!(every(&r, FACTORY, &of(READER)).await, unsure);
    r.persons.standing_fails(None);
    assert_eq!(every(&r, FACTORY, &of(READER)).await, answered);
}

// --- the streams ----------------------------------------------------------------

async fn next(s: &mut Events) -> Event {
    let got = tokio::time::timeout(SOON, s.next()).await;
    got.expect("an event in time").unwrap().expect("an event")
}

/// The next event named `name`.
async fn named(s: &mut Events, name: &str) -> Event {
    loop {
        let e = next(s).await;
        if e.event == name {
            return e;
        }
    }
}

async fn chat(r: &Rig, start: Option<Start>, last: Option<&str>) -> Events {
    let call = of(READER).window(WINDOW);
    r.inside.events(FACTORY, start, last, &call).await.unwrap()
}

async fn texts(s: &mut Events, count: usize) -> Vec<String> {
    let mut out = Vec::new();
    while out.len() < count {
        let data = json(named(s, "line").await.data.as_bytes());
        out.push(data["line"]["text"].as_str().unwrap().to_owned());
    }
    out
}

/// Where the chat's stream begins: after the last id, else after the line
/// asked for, else with the last so many, else with the next line.
#[tokio::test]
async fn the_chat_s_stream_begins_where_it_is_asked_to() {
    let r = rig(true).await;
    let first = {
        let mut s = chat(&r, Some(Start::Tail(5)), None).await;
        let one = named(&mut s, "line").await;
        assert_eq!(texts(&mut s, 1).await, ["two"]);
        one.id.unwrap()
    };
    let after = Some(Start::After(first.parse().unwrap()));
    let (all, last) = (Some(Start::After(0)), Some(first.as_str()));
    let mut asked = [
        (chat(&r, Some(Start::Tail(1)), None).await, vec!["two"]),
        (chat(&r, after, None).await, vec!["two"]),
        (chat(&r, all, None).await, vec!["one", "two"]),
        (chat(&r, all, last).await, vec!["two"]),
        (chat(&r, None, None).await, vec![]),
    ];
    r.w.app.note(FACTORY, "three");
    for (at, (stream, want)) in asked.iter_mut().enumerate() {
        want.push("three");
        assert_eq!(texts(stream, want.len()).await, *want, "stream {at}");
    }
}

/// What a page of the chat is sent first, and that its window is here while
/// the stream is held and gone after.
#[tokio::test]
async fn a_window_is_here_while_its_stream_is_held() {
    let r = rig(true).await;
    let mut s = chat(&r, None, None).await;
    let first = [next(&mut s).await, next(&mut s).await];
    assert_eq!(
        first.each_ref().map(|e| e.event.as_str()),
        ["presence", "queue"]
    );
    assert_eq!(json(first[0].data.as_bytes())["here"], 1);
    let queue = r.inside.queue(FACTORY, &of(READER)).await.unwrap();
    let sent = json(first[1].data.as_bytes());
    assert_eq!(ageless(sent), ageless(json(&queue)));
    let waits = json(named(&mut s, "waits").await.data.as_bytes());
    let asked = r.inside.waits(FACTORY, &of(READER)).await.unwrap();
    assert_eq!(ageless(waits), ageless(json(&asked)));
    drop(s);
    let tab = &r.w.app.board().tabs[FACTORY];
    let gone = async {
        while tab.presence.lock().unwrap().here(net::now()) > 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(SOON, gone).await.expect("it left");
    // A stream with no window is refused, and so is a name that is none.
    for call in [of(READER), of(READER).window("no window")] {
        let got = r.inside.events(FACTORY, None, None, &call).await;
        assert_eq!(said(got), "400 bad-request");
    }
}

/// The chat's stream and a ticket's, each opened by `call` and past what it
/// says first.
async fn both(r: &Rig, call: &Call) -> [(&'static str, Events); 2] {
    let call = call.clone().window(WINDOW);
    let mut chat = r.inside.events(FACTORY, None, None, &call).await.unwrap();
    named(&mut chat, "waits").await;
    let ticket = r.inside.ticket_events(FACTORY, 9, None, &call).await;
    let mut ticket = ticket.unwrap();
    let mut parts = std::collections::BTreeSet::new();
    while parts.len() < workshop::PARTS.len() {
        parts.insert(next(&mut ticket).await.event);
    }
    [("chat", chat), ("ticket", ticket)]
}

/// The factory says something new on each stream, and each of `streams` ends
/// without a word of it.
async fn end_unsaid(r: &Rig, streams: [(&'static str, Events); 2]) {
    r.w.app.note(FACTORY, "three");
    r.w.app.issues_fresh_for(-1);
    let mut moved = issue(9, &["tehas:ready"], vec![]);
    moved["title"] = json!("Another name");
    ports_fake::replace(&r.world, &moved);
    r.w.app.tickets_changed(FACTORY, &[9]);
    for (what, mut s) in streams {
        let rest = async {
            while let Ok(Some(e)) = s.next().await {
                let new = e.data.contains("three") || e.data.contains("Another name");
                assert!(!new, "{what}: {}", e.data);
            }
        };
        // An idle one is looked at every 15 seconds.
        let ended = tokio::time::timeout(Duration::from_secs(20), rest).await;
        assert!(ended.is_ok(), "{what} went on");
    }
}

/// Each stream of a factory ends with the sign-in it was opened with, and the
/// person's other sign-in keeps its own.
#[tokio::test]
async fn a_stream_ends_with_its_sign_in() {
    let r = rig(false).await;
    let (one, other) = (both(&r, &of(READER)).await, {
        let twin = Person::new(PERSON.to_owned(), "made-up".into());
        r.world.clone().person(twin.key(), PERSON);
        r.w.people.lock().unwrap().insert("twin".to_owned(), twin);
        chat_of(&r, "twin").await
    });
    r.w.people.lock().unwrap().remove(READER);
    end_unsaid(&r, one).await;
    let mut other = other;
    assert_eq!(texts(&mut other, 1).await, ["three"]);
}

async fn chat_of(r: &Rig, handle: &str) -> Events {
    let call = of(handle).window("w1123456789abcdef01234567");
    r.inside.events(FACTORY, None, None, &call).await.unwrap()
}

/// Each ends when its person may not read the repository any more, by the next
/// answer of the code host.
#[tokio::test]
async fn a_stream_ends_with_the_right_to_read() {
    let r = rig(false).await;
    let streams = both(&r, &of(READER)).await;
    r.persons.hide(true);
    r.w.app.rights_run_out();
    // A page of theirs brings the answer.
    let queue = r.inside.queue(FACTORY, &of(READER)).await;
    assert_eq!(said(queue), "403 not-a-reader");
    end_unsaid(&r, streams).await;
}

/// Each ends once the last answer is five minutes old, while the code host
/// gives none.
#[tokio::test]
async fn a_stream_ends_where_nobody_knows_who_may_read() {
    let r = rig(false).await;
    let streams = both(&r, &of(READER)).await;
    r.persons.facts_fail(Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    }));
    r.w.app.rights_run_out();
    end_unsaid(&r, streams).await;
}

/// A reader that takes nothing holds up neither the other streams nor the
/// calls.
/// It is given more than the channels and the socket hold.
#[tokio::test]
async fn a_slow_reader_holds_up_nobody() {
    let r = rig(true).await;
    let _slow = chat(&r, Some(Start::After(0)), None).await;
    let _slow_live = r.inside.live(None, None, &Call::none()).await.unwrap();
    let mut quick = chat(&r, None, None).await;
    let long = "x".repeat(4000);
    for n in 0..300 {
        r.w.app.note(FACTORY, &format!("{n} {long}"));
        r.w.app.board().set_live(line(n), net::now());
    }
    let got = texts(&mut quick, 300).await;
    assert!(got[299].starts_with("299 "));
    let call = of(READER);
    let asked = tokio::time::timeout(SOON, every(&r, FACTORY, &call));
    assert_eq!(asked.await.unwrap(), all_but("answered", &[]));
}

/// A ticket's stream sends every part, then those that changed.
#[tokio::test]
async fn a_ticket_s_stream_sends_its_parts() {
    let r = rig(true).await;
    let call = of(READER);
    let opened = r.inside.ticket_events(FACTORY, 9, None, &call).await;
    let mut s = opened.unwrap();
    let mut parts = BTreeMap::new();
    while parts.len() < workshop::PARTS.len() {
        let e = next(&mut s).await;
        assert_eq!(e.id, None);
        parts.insert(e.event, e.data);
    }
    let names: Vec<&str> = parts.keys().map(String::as_str).collect();
    let mut want = workshop::PARTS.to_vec();
    want.sort_unstable();
    assert_eq!(names, want);
    assert!(parts["head"].contains("Issue 9"), "{}", parts["head"]);
    r.w.app.issues_fresh_for(-1);
    let mut moved = issue(9, &["tehas:ready"], vec![]);
    moved["title"] = json!("Another name");
    ports_fake::replace(&r.world, &moved);
    r.w.app.tickets_changed(FACTORY, &[9]);
    loop {
        let head = named(&mut s, "head").await;
        if head.data.contains("Another name") {
            break;
        }
    }
    let number = r.inside.ticket_events(FACTORY, 10, None, &call).await;
    let mut none = number.unwrap();
    let failed = json(next(&mut none).await.data.as_bytes());
    assert_eq!(failed["status"], 404);
}

// --- the live lines -------------------------------------------------------------

/// A line of the gate with `n` requests of each factory in flight.
fn line(n: u64) -> wire::LiveLine {
    let flight = |f: &str| {
        json!({"factory": f, "person": "-", "pool": "main", "model": "m",
            "requests": n})
    };
    let row = |f: &str| {
        json!({"factory": f, "person": "-", "pool": "main", "model": "m",
            "tokens": vec![n; interface_model::usage::LIVE_SECONDS]})
    };
    let v = json!({"at": "2026-11-01T12:00:35Z", "live_at": "2026-11-01T12:00:35Z",
        "in_flight": [flight(FACTORY), flight(OFF)],
        "seconds": {"end": "2026-11-01T12:00:35Z", "rows": [row(FACTORY), row(OFF)]}});
    serde_json::from_value(v).unwrap()
}

/// The first event of a stream of every factory: what its reader may read.
async fn seen(s: &mut Live) -> String {
    let got = tokio::time::timeout(SOON, s.next()).await;
    let event = got.expect("an event in time").unwrap().expect("an event");
    assert_eq!((event.id.as_ref(), event.event.as_str()), (None, "seen"));
    let data: Value = serde_json::from_str(&event.data).unwrap();
    data["seen"].as_str().unwrap().to_owned()
}

/// `line` as anybody sees it, who may read [`FACTORY`] alone.
fn anybodys(mut line: LiveLine) -> LiveLine {
    for f in line.in_flight.iter_mut().flatten() {
        if f.factory == OFF {
            f.factory = String::new();
        }
    }
    for r in line.seconds.iter_mut().flat_map(|s| &mut s.rows) {
        if r.factory == OFF {
            r.factory = String::new();
        }
    }
    line
}

async fn second(s: &mut Live) -> LiveLine {
    let got = tokio::time::timeout(SOON, s.next()).await;
    let event = got.expect("a line in time").unwrap().expect("a line");
    assert_eq!((event.id.as_ref(), event.event.as_str()), (None, "second"));
    event.line().unwrap()
}

pub(crate) fn set_live(app: &App, n: u64) -> LiveLine {
    app.board().set_live(line(n), net::now());
    serde_json::from_value(serde_json::to_value(line(n)).unwrap()).unwrap()
}

/// Each line of the gate as the program's own model, the kept one first;
/// one factory's stream has the rows of that factory alone.
#[tokio::test]
async fn the_live_lines_go_over_one_event_each() {
    let r = rig(true).await;
    let none = Call::none();
    let first = set_live(&r.w.app, 1);
    let mut all = r.inside.live(None, Some("7"), &none).await.unwrap();
    let mut one = r.inside.live(Some(FACTORY), None, &none).await.unwrap();
    assert!(seen(&mut all).await.starts_with("whole "));
    assert_eq!(second(&mut all).await, anybodys(first.clone()));
    let narrow = of_the_factory(&first);
    assert_eq!(second(&mut one).await, narrow);
    assert_eq!(narrow.in_flight.as_ref().unwrap().len(), 1);
    let next = set_live(&r.w.app, 2);
    assert_eq!(second(&mut all).await, anybodys(next.clone()));
    assert_eq!(second(&mut one).await, of_the_factory(&next));
    let unknown = r.inside.live(Some("no-such"), None, &none).await;
    assert_eq!(said(unknown), "404 not-found");
}

/// The stream ends when its reader goes, before another line or tick comes,
/// and a reader that takes nothing keeps no line from being heard.
#[tokio::test]
async fn a_live_stream_ends_with_its_reader_and_waits_for_none() {
    let r = rig(true).await;
    let live = &r.w.app.board().live;
    let first = set_live(&r.w.app, 1);
    let mut s = r.inside.live(None, None, &Call::none()).await.unwrap();
    seen(&mut s).await;
    assert_eq!(second(&mut s).await, anybodys(first));
    assert_eq!(live.receiver_count(), 1);
    let soon = async |done: &dyn Fn() -> bool| {
        let wait = async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(SOON, wait).await.is_ok()
    };
    // More than the channels and the socket hold.
    for _ in 0..1000 {
        set_live(&r.w.app, u64::from(u32::MAX));
        tokio::task::yield_now().await;
    }
    assert!(soon(&|| live.is_empty()).await, "the stream waits");
    drop(s);
    assert!(soon(&|| live.receiver_count() == 0).await, "it is held");
}

/// The streams of the program take none of the places that callers with no
/// sign-in have for theirs, of which there are 64.
#[tokio::test]
async fn the_program_s_streams_take_no_place_of_the_others() {
    let r = rig(true).await;
    set_live(&r.w.app, 1);
    let call = of(READER).window(WINDOW);
    let (mut live, mut chats) = (Vec::new(), Vec::new());
    for n in 0..70 {
        let of = [None, Some(FACTORY)][n % 2];
        live.push(r.inside.live(of, None, &Call::none()).await.unwrap());
        chats.push(r.inside.events(FACTORY, None, None, &call).await.unwrap());
    }
    assert_eq!((live.len(), chats.len()), (70, 70));
}

/// Asks `path` of `host` at `addr` with `cookie`: the connection, and how the
/// answer begins.
async fn opened(
    addr: std::net::SocketAddr,
    (host, path): (&str, &str),
    cookie: &str,
) -> (tokio::net::TcpStream, String) {
    let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
    let ask = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\ncookie: {cookie}\r\n\r\n");
    c.write_all(ask.as_bytes()).await.unwrap();
    let mut buf = [0; 1024];
    let n = tokio::time::timeout(SOON, c.read(&mut buf)).await;
    let n = n.expect("an answer in time").unwrap();
    (c, String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// The program holds a stream for each page of each person and counts them
/// itself. So it has every one it asks for, also for one person, and while that
/// person has their whole share at the people's address, where the streams of
/// all kinds are one count.
#[tokio::test]
async fn the_program_s_streams_are_in_no_account_s_share() {
    testing::needs_files(2048);
    let r = rig(true).await;
    set_live(&r.w.app, 1);
    let factory = format!("/factory/{FACTORY}/live");
    let chat = format!("/api/{FACTORY}/events?viewer=v");
    let ticket = format!("/api/{FACTORY}/ticket/9/events");
    let kinds = [
        (LANDING, "/live"),
        (LANDING, &factory),
        (CHAT, &chat),
        (CHAT, &ticket),
    ];
    let mut held = Vec::new();
    for n in 0..24 {
        let (c, got) = opened(r.w.addr, kinds[n % 4], &r.cookie).await;
        assert!(got.starts_with("HTTP/1.1 200 "), "{n}: {got}");
        held.push(c);
    }
    for kind in kinds {
        let got = opened(r.w.addr, kind, &r.cookie).await.1;
        assert!(got.starts_with("HTTP/1.1 503 "), "{kind:?}: {got}");
        assert!(got.contains("Close one."), "{kind:?}: {got}");
    }
    let call = of(READER).window(WINDOW);
    let (mut live, mut events) = (Vec::new(), Vec::new());
    for n in 0..200 {
        let i = &r.inside;
        match n % 4 {
            0 => live.push(i.live(None, None, &call).await.unwrap()),
            1 => live.push(i.live(Some(FACTORY), None, &call).await.unwrap()),
            2 => events.push(i.events(FACTORY, None, None, &call).await.unwrap()),
            _ => events.push(i.ticket_events(FACTORY, 9, None, &call).await.unwrap()),
        }
    }
    assert_eq!(live.len() + events.len(), 200);
    // The first and the last are open: each has something to say.
    for one in [0, 99] {
        let said = tokio::time::timeout(SOON, live[one].next()).await;
        assert!(said.expect("a line in time").unwrap().is_some());
    }
    // One that ends leaves its place to the same person.
    held.pop();
    for _ in 0..500 {
        let (_c, got) = opened(r.w.addr, kinds[0], &r.cookie).await;
        if got.starts_with("HTTP/1.1 200 ") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the place did not come back");
}

/// A line too old to draw is none: the stream opens with no line.
#[tokio::test]
async fn an_old_live_line_is_not_sent() {
    let r = rig(true).await;
    r.w.app.board().set_live(line(1), net::now() - 60);
    let mut s = r.inside.live(None, None, &Call::none()).await.unwrap();
    seen(&mut s).await;
    let nothing = tokio::time::timeout(Duration::from_millis(300), s.next()).await;
    assert!(nothing.is_err(), "{nothing:?}");
    let next = set_live(&r.w.app, 2);
    assert_eq!(second(&mut s).await, anybodys(next));
}

fn of_the_factory(line: &LiveLine) -> LiveLine {
    let mut line = line.clone();
    let flights = line.in_flight.as_mut().unwrap();
    flights.retain(|f| f.factory == FACTORY);
    let seconds = line.seconds.as_mut().unwrap();
    seconds.rows.retain(|r| r.factory == FACTORY);
    line
}

/// The page's own stream, from the workshop and from the program that asks
/// it: the same blocks for the same line.
#[tokio::test]
async fn the_landing_s_stream_is_the_same_from_both() {
    let (w, cookie) = Workshop::open(State::Read).await;
    set_live(&w.app, 3);
    let program = Program::start(&w).await;
    let theirs = program.sign_in().await;
    let want = blocks(w.addr, &cookie, 1).await.remove(0);
    assert!(want.contains("now, 6 requests in flight"), "{want}");
    // The program's first block is of the numbers alone.
    let got = blocks(program.addr, &theirs, 2).await.remove(1);
    assert!(got == want, "the blocks differ");
    program.stop().await;
}

/// A token use of `rows`, each a factory, a model and its tokens in the hour.
fn used(rows: &[(&str, &str, u64)]) -> wire::Answer {
    let rows = rows.iter().map(|(f, model, tokens)| {
        json!({"at": "2026-11-01T11", "factory": f, "person": "-", "pool": "main",
            "model": model, "requests": 1, "unknown": 0, "input": tokens,
            "output": 0, "cached": 0})
    });
    serde_json::from_value(json!({
        "at": "2026-11-01T12:00:07Z", "live_at": null, "behind_bytes": 0,
        "in_flight": null, "last_5m": [], "hours": rows.collect::<Vec<_>>(),
        "days": [], "unreadable": 0, "first_error": null,
    }))
    .unwrap()
}

/// A model has one colour on the workshop's own pages and on the program's, after
/// each start of the program and whichever page is asked for first: where another
/// model is the biggest now, where one is gone, and where there are more models
/// than colours.
#[tokio::test]
async fn a_model_has_the_same_colour_from_both_over_a_restart() {
    let (w, cookie) = Workshop::open(State::Read).await;
    let before = [(OFF, "gone", 90), (OFF, "large", 80), (FACTORY, "small", 7)];
    w.app.set_usage(used(&before), net::now()).unwrap();
    let now = [(OFF, "large", 5), (FACTORY, "small", 70)];
    let mut many = now.to_vec();
    many.extend(["a", "b", "c", "d", "e"].map(|m| (OFF, m, 50)));
    many.push((FACTORY, "least", 1));
    let one = format!("/factory/{FACTORY}");
    let files = ["/usage.json".to_owned(), format!("{one}/usage.json")];
    let panel = async |addr, cookie: &str, path: &str| {
        let with = [("cookie", cookie)];
        let (status, _, body) = raw(addr, "GET", LANDING, path, &with, None).await;
        assert_eq!(status, 200, "{path}");
        json(&body)["panel"].as_str().unwrap().to_owned()
    };
    for rows in [&now[..], &many] {
        w.app.set_usage(used(rows), net::now()).unwrap();
        for first in ["/", &one] {
            let program = Program::start(&w).await;
            let theirs = program.sign_in().await;
            let with = [("cookie", theirs.as_str())];
            let (status, _, _) = raw(program.addr, "GET", LANDING, first, &with, None).await;
            assert_eq!(status, 200);
            for file in &files {
                let want = panel(w.addr, &cookie, file).await;
                assert!(want.contains("swatch m"), "{file}: {want}");
                let got = panel(program.addr, &theirs, file).await;
                assert_eq!(got, want, "{first} first, {file}");
            }
            program.stop().await;
        }
    }
}

/// The first `count` blocks of `/live` at `addr`.
async fn blocks(addr: std::net::SocketAddr, cookie: &str, count: usize) -> Vec<String> {
    let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let io = hyper_util::rt::TokioIo::new(stream);
    let (mut tx, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
    tokio::spawn(conn);
    let req = hyper::Request::get("/live")
        .header("host", LANDING)
        .header("cookie", cookie)
        .body(http_body_util::Empty::<Bytes>::new())
        .unwrap();
    let mut body = tx.send_request(req).await.unwrap().into_body();
    let (mut held, mut out) = (String::new(), Vec::new());
    while out.len() < count {
        let frame = tokio::time::timeout(SOON, body.frame()).await;
        let frame = frame.expect("a block in time").expect("open").unwrap();
        held.push_str(std::str::from_utf8(&frame.into_data().unwrap()).unwrap());
        while let Some(end) = held.find("\n\n") {
            let block: String = held.drain(..end + 2).collect();
            if block.starts_with("event: second\n") {
                out.push(block);
            }
        }
    }
    out
}

/// The room's page, which is drawn from the calls behind every page's bar.
#[tokio::test]
async fn the_room_is_the_same_from_both() {
    let (w, cookie) = Workshop::open(State::Read).await;
    let program = Program::start(&w).await;
    let theirs = program.sign_in().await;
    let ask = async |addr, cookie: &str| {
        let with = [("cookie", cookie)];
        let (status, _, body) = raw(addr, "GET", LANDING, "/room", &with, None).await;
        (status, String::from_utf8(body.to_vec()).unwrap())
    };
    let (status, ours) = ask(w.addr, &cookie).await;
    assert_eq!(status, 200);
    let link = format!("href=\"/factory/{FACTORY}\">{FACTORY}</a>");
    assert!(ours.contains(&link), "{ours}");
    // The landing page's list of differences has the two, with why.
    let (status, mut page) = ask(program.addr, &theirs).await;
    assert!(cut_run(&mut page) && cut_seen(&mut page), "{page}");
    let named = format!(" data-account=\"{ACCOUNT}\"");
    assert_eq!(ours.matches(&named).count(), 1, "{ours}");
    assert_eq!((status, page), (200, ours));
    program.stop().await;
}

/// The program drops a read while the code host is slow, as it does when its
/// browser goes and when the read takes too long. The question goes on: the
/// person's next read waits for the same answer, and no second one is asked.
#[tokio::test]
async fn a_question_outlasts_the_call_that_began_it() {
    let r = rig(false).await;
    let before = r.persons.facts_asked();
    let answer = r.persons.hold();
    let mut call = UnixStream::connect(&r.w.socket).await.unwrap();
    let ask = format!(
        "GET /v1/f/{FACTORY}/queue HTTP/1.1\r\nhost: industry\r\n\
         x-industry-person: {READER}\r\n\r\n"
    );
    call.write_all(ask.as_bytes()).await.unwrap();
    while r.persons.facts_asked() == before {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    call.shutdown().await.unwrap();
    // The socket has let go of the call once it closes its own end.
    let mut said = Vec::new();
    let _ = call.read_to_end(&mut said).await;
    assert!(said.is_empty(), "it was answered before the code host was");
    let release = async { drop(answer) };
    let reader = of(READER);
    let (next, ()) = tokio::join!(r.inside.queue(FACTORY, &reader), release);
    assert_eq!(self::said(next), "answered");
    assert_eq!(r.persons.facts_asked() - before, 1, "the questions");
}
