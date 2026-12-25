//! Every route of the Interface's own table, asked of the workshop and of the
//! Interface's program in front of the same workshop: by who may read the
//! repository and give the factory work, by who may not, by nobody, and of a
//! factory that is not there. How the two answers may differ is [`KNOWN`].

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use interface_model::seen::Seen;
use interface_pages::routes::{Handler, Route, Site, core_routes};
use tokio::net::TcpStream;

use crate::inside::{
    ACCOUNT, NOW, PERSON, Program, Workshop, cookie_of, cut_run, cut_seen, fixture,
};
use crate::inside_public::send;
use crate::inside_reads::{Rig, SECOND, rig_reached};
use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING, OFF, REPO};

mod nobody;

const CHAT: &str = "chat.example.org";
/// A name that is no factory.
const NONE: &str = "no-such";

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    /// Who may read the private repository, and give the factory work.
    Operator,
    /// Who is signed in and may not read it.
    Stranger,
    /// Nobody signed in, of a private repository.
    Nobody,
    /// Nobody signed in, of a public repository.
    Visitor,
}

/// An answer, as far as it is to be the same from both.
#[derive(Debug, PartialEq)]
struct Got {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    /// Whether the page names a run of the program.
    runs: bool,
}

/// The answer to one request. Of a stream it is its first event: the next ones
/// come by a clock. What is made up anew for each answer has a mark in its
/// place, and the tag of a page that names the program's run is left out with
/// the run.
async fn ask(
    addr: SocketAddr,
    (method, host, path): (&str, &str, &str),
    headers: &[(&str, &str)],
) -> Got {
    let stream = TcpStream::connect(addr).await.unwrap();
    // Taking control says all it says in its path.
    let sends = method == "POST" && !path.ends_with("/control");
    let body = Full::new(Bytes::from(if sends { "{}" } else { "" }));
    let got = send(stream, (method, host, path), headers, body).await;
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
    let mut body = String::from_utf8_lossy(&all).into_owned();
    if is_stream {
        let first = body.find("\n\n").unwrap_or(body.len());
        body.truncate(first);
    }
    let runs = cut_run(&mut body);
    let is_page = body.starts_with("<!doctype html>");
    let mut said: Vec<_> = head
        .iter()
        // The time, how the bytes are framed, and whether the connection
        // stays, which each program decides for itself.
        .filter(|(k, _)| !["connection", "date", "content-length"].contains(&k.as_str()))
        .filter(|(k, _)| !(is_page && *k == "etag"))
        .map(|(k, v)| (k.to_string(), marked(v.to_str().unwrap())))
        .collect();
    said.sort();
    Got {
        status,
        headers: said,
        body,
        runs,
    }
}

/// `value` with a mark for the state or the nonce of a sign-in, and for the
/// address of whoever signs people in, which is made up for the program here.
fn marked(value: &str) -> String {
    if let Some((name, rest)) = value.split_once("industry_signin=")
        && let Some((nonce, rest)) = rest.split_once(';')
        && !nonce.is_empty()
    {
        // The way back is not made up.
        let back = nonce.split_once('.').map_or("", |(_, back)| back);
        return format!("{name}industry_signin=<nonce>.{back};{rest}");
    }
    match value.split_once("state=") {
        Some((to, _)) if to.contains(".example.org/") => format!("{to}state=<state>"),
        Some(_) => "<whoever signs people in>".to_owned(),
        None => value.to_owned(),
    }
}

/// The session on `host` of who has the session `landing` on the landing site.
async fn session_on(addr: SocketAddr, host: &str, landing: &str, path: &str) -> String {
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
fn host(site: Site, f: &str) -> String {
    match site {
        Site::Landing => LANDING.to_owned(),
        Site::Chat => CHAT.to_owned(),
        Site::Host => format!("{f}{}.example.org", settings::HOST_LABEL),
    }
}

/// One question, put to both.
#[derive(Clone, Copy)]
struct Asked<'a> {
    who: Who,
    handler: Handler,
    host: &'a str,
    /// The factory.
    of: &'a str,
}

/// One way the program's answer differs from the workshop's own, and why.
struct Known {
    name: &'static str,
    why: &'static str,
    /// Takes the difference out of the workshop's answer and the program's, in
    /// this order, and says whether there was one.
    undo: fn(Asked<'_>, &mut Got, &mut Got) -> bool,
}

/// How the program may answer otherwise than the workshop. A difference that is
/// not here fails the test, and so does one here that is gone.
const KNOWN: &[Known] = &[
    Known {
        name: "what no cache keeps",
        why: "the workshop marks every answer to somebody signed in, and the \
              program its pages and their data: not a refusal, the sign-in or \
              the word that it is there",
        undo: |asked, ours, theirs| {
            use Handler::{AuthCallback, AuthFrame, AuthPass, AuthSignin, AuthTake, Health};
            let own = matches!(
                asked.handler,
                AuthCallback | AuthFrame | AuthPass | AuthSignin | AuthTake | Health
            ) || ours.status >= 300;
            let of = |got: &Got| {
                let kept = got.headers.iter().find(|(k, _)| k == "cache-control");
                kept.map(|(_, v)| v.clone())
            };
            let is = matches!(asked.who, Who::Operator | Who::Stranger)
                && own
                && of(ours).as_deref() == Some("private, no-store")
                && of(theirs).as_deref() == Some("no-cache");
            if is {
                let kept = ours.headers.iter_mut().find(|(k, _)| k == "cache-control");
                kept.unwrap().1 = "no-cache".to_owned();
            }
            is
        },
    },
    Known {
        name: "the chat of no factory",
        why: "the workshop says at once that there is none, and the program \
              leads to the chat's site, which says so",
        undo: |asked, ours, theirs| {
            let to = format!("https://{CHAT}/chat/{NONE}");
            let is = asked.handler == Handler::ChatRedirect
                && asked.of == NONE
                && (ours.status, theirs.status) == (404, 303)
                && theirs.headers.contains(&("location".to_owned(), to));
            is && same(ours, theirs)
        },
    },
    Known {
        name: "the program's run",
        why: "the program makes one call of a press that a browser sends \
              twice, and knows by its run whether it still has the first",
        undo: |_, ours, theirs| {
            let differs = theirs.runs && !ours.runs;
            theirs.runs &= !differs;
            differs
        },
    },
    Known {
        name: "the set a page was drawn by",
        why: "the program's script loads the page again when it changes",
        undo: |_, ours, theirs| !cut_seen(&mut ours.body) && cut_seen(&mut theirs.body),
    },
    Known {
        name: "the set beside the token use",
        why: "the program's file ends with the mark of the rights it was drawn by, \
              as its pages have it in their bar",
        undo: |asked, _, theirs| {
            asked.handler == Handler::UsageJson && {
                let last = theirs.body.rsplit_once(",\"seen\":\"");
                let is = last.filter(|(_, end)| {
                    let mark = end.strip_suffix("\"}");
                    // Nothing is asked about any more, as in `cut_seen`.
                    let seen = mark.and_then(Seen::read);
                    seen.is_some_and(|seen| !seen.waiting)
                });
                let rest = is.map(|(rest, _)| format!("{rest}}}"));
                rest.map(|rest| theirs.body = rest).is_some()
            }
        },
    },
    Known {
        name: "the words of a list",
        why: "industry tells a factory without a repository from another, the program does not",
        undo: |asked, ours, theirs| {
            let is = asked.of == OFF
                && (ours.status, theirs.status) == (403, 403)
                && ours.body.contains("Only this factory's labellers")
                && theirs.body.contains("not-a-reader");
            is && same(ours, theirs)
        },
    },
    Known {
        name: "the words of a 403",
        why: "the program has one sentence that is true of every factory",
        undo: |_, ours, theirs| {
            let own = "Your account cannot read this factory's repository.";
            let one = "This factory's pages are for those who may read its repository \
                       or, where it has none, for the people on its list.";
            let was = theirs.body.clone();
            if ours.body.contains(own) {
                theirs.body = was.replacen(one, own, 1);
            }
            was != theirs.body
        },
    },
    Known {
        name: "an origin that is no annex's",
        why: "the workshop's words name Obeya, and the program knows more annexes",
        undo: |asked, ours, theirs| {
            asked.handler == Handler::AuthFrame
                && ours.body.contains("the origin is not Obeya's")
                && theirs.body.contains("the origin is not one")
                && {
                    ours.body = theirs.body.clone();
                    true
                }
        },
    },
    Known {
        name: "the cookies of a sign-in",
        why: "each keeps its own: the program's names begin with `__Host-` on \
              every site, and its nonce holds the way back",
        undo: |_, ours, theirs| {
            let before = [&*ours, &*theirs].map(|got| got.headers.clone());
            let differs = before[0] != before[1];
            for got in [ours, theirs] {
                for (name, value) in &mut got.headers {
                    if name == "set-cookie" {
                        *value = plain_cookie(value);
                    }
                }
            }
            differs
                && before
                    .iter()
                    .flatten()
                    .any(|(name, _)| name == "set-cookie")
        },
    },
    Known {
        name: "a sender's call",
        why: "senders ask on the port of their own, and the program says so",
        undo: |asked, ours, theirs| {
            let is = matches!(asked.handler, Handler::PostMessage | Handler::MessageAnswer)
                && (ours.status, theirs.status) == (401, 404)
                && theirs
                    .body
                    .contains("interface.tehas/problems/not-for-programs");
            is && same(ours, theirs)
        },
    },
    Known {
        name: "a host that is no site",
        why: "the program says in a problem of its own that it has no such site",
        undo: |asked, ours, theirs| {
            let is = asked.host.starts_with(asked.of)
                && asked.of != FACTORY
                && (ours.status, theirs.status) == (404, 404)
                && theirs.body.contains("interface.tehas/problems/no-site");
            let kind = |got: &mut Got| got.headers.retain(|(k, _)| k != "content-type");
            is && {
                kind(ours);
                kind(theirs);
                ours.body = theirs.body.clone();
                true
            }
        },
    },
];

/// A cookie without what the two write otherwise.
fn plain_cookie(cookie: &str) -> String {
    let cookie = cookie.strip_prefix("__Host-").unwrap_or(cookie);
    let cookie = cookie.replace("; Path=/auth;", "; Path=/;");
    match cookie.split_once("<nonce>.") {
        Some((name, rest)) => {
            let rest = rest.split_once(';').map_or("", |(_, rest)| rest);
            format!("{name}<nonce>;{rest}")
        }
        None => cookie,
    }
}

/// Makes `ours` the answer `theirs` is.
fn same(ours: &mut Got, theirs: &Got) -> bool {
    ours.status = theirs.status;
    ours.headers.clone_from(&theirs.headers);
    ours.body.clone_from(&theirs.body);
    true
}

/// Where `ours` and `theirs` differ, for a person to read.
fn difference(ours: &Got, theirs: &Got) -> String {
    let mut out = format!("  status {} and {}\n", ours.status, theirs.status);
    for (a, b, side) in [(ours, theirs, "workshop"), (theirs, ours, "program")] {
        for (name, value) in a.headers.iter().filter(|h| !b.headers.contains(h)) {
            let _ = writeln!(out, "  {side}: {name}: {value:.200}");
        }
    }
    let line = ours.body.lines().zip(theirs.body.lines());
    let line = line.enumerate().find(|(_, (a, b))| a != b);
    let line = line.map_or(ours.body.lines().count(), |(at, _)| at);
    if ours.body != theirs.body {
        for (side, body) in [("workshop", &ours.body), ("program", &theirs.body)] {
            let text = body.lines().nth(line).unwrap_or_default();
            let _ = writeln!(out, "  {side}: line {}: {text}", line + 1);
        }
    }
    out
}

/// The method and the path by which `route` is asked for the factory `f`.
fn request_of(route: &Route, f: &str) -> (&'static str, String) {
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

/// The two in front of one workshop, and what was found of them.
struct Both {
    who: Who,
    r: Rig,
    program: Program,
    /// The session on the workshop's landing site, and on the program's.
    landing: [String; 2],
    asked: usize,
    /// The names of [`KNOWN`] that were met.
    met: BTreeSet<&'static str>,
    wrong: String,
}

impl Both {
    async fn of(who: Who) -> Both {
        let both = Both::reached(who, true).await;
        let view = crate::web::milestone_view(true);
        both.r.w.app.milestones_read(FACTORY, Ok(view));
        both
    }

    /// The two, where the milestones were not read yet, and where the workshop has a
    /// way to the code host for the factory only if that is `reached`.
    async fn reached(who: Who, reached: bool) -> Both {
        let markers = BTreeSet::from([PERSON.to_owned()]);
        let read = Workshop::read().await;
        let r = rig_reached(read, (who == Who::Visitor, true), markers, reached).await;
        r.w.app.sign_in_via("client-id".into());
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
        if who == Who::Operator {
            // Lines that did not read, which both are to count.
            let mut used = fixture("usage.json");
            used["unreadable"] = serde_json::json!(2);
            let used = serde_json::from_value(used).unwrap();
            r.w.app.set_usage(used, NOW - 20).unwrap();
        }
        let program = Program::start(&r.w).await;
        let landing = [r.cookie.clone(), program.sign_in().await];
        Both {
            who,
            r,
            program,
            landing,
            asked: 0,
            met: BTreeSet::new(),
            wrong: String::new(),
        }
    }

    fn addrs(&self) -> [SocketAddr; 2] {
        [self.r.w.addr, self.program.addr]
    }

    /// The cookies of who asks on `site`, of the one and the other. None for
    /// nobody.
    async fn cookies(&self, site: Site) -> [Option<String>; 2] {
        match self.who {
            Who::Operator | Who::Stranger => self.sessions(site).await,
            Who::Nobody | Who::Visitor => [None, None],
        }
    }

    /// The cookies of [`PERSON`] on `site`, of the one and the other.
    async fn sessions(&self, site: Site) -> [Option<String>; 2] {
        let mut all = [None, None];
        for (n, addr) in self.addrs().into_iter().enumerate() {
            let landing = &self.landing[n];
            // One that wants a sign-in: a ticket's page is anybody's where the
            // repository is public.
            let private = self.who != Who::Visitor;
            let path = match site {
                Site::Host if private => "/ticket/9",
                _ => "/",
            };
            all[n] = Some(match site {
                Site::Landing => landing.clone(),
                _ => session_on(addr, &host(site, FACTORY), landing, path).await,
            });
        }
        all
    }

    /// Asks both for `route` of `site`, of the factory `f`, and keeps how the
    /// answers differ.
    async fn ask(&mut self, (site, f): (Site, &str), route: &Route, cookies: &[Option<String>; 2]) {
        let who = self.who;
        let at = host(site, f);
        let (method, path) = request_of(route, f);
        let origin = format!("https://{at}");
        let mut two = Vec::new();
        for (cookie, addr) in cookies.iter().zip(self.addrs()) {
            let mut with = vec![
                ("origin", origin.as_str()),
                ("content-type", "application/json"),
                ("x-viewer", "w0123456789abcdef01234567"),
            ];
            with.extend(cookie.as_deref().map(|c| ("cookie", c)));
            two.push(ask(addr, (method, &at, &path), &with).await);
        }
        let (mut theirs, mut ours) = (two.pop().unwrap(), two.pop().unwrap());
        self.asked += 1;
        let asked = Asked {
            who,
            handler: route.handler,
            host: &at,
            of: f,
        };
        for known in KNOWN {
            if (known.undo)(asked, &mut ours, &mut theirs) {
                self.met.insert(known.name);
            }
        }
        if ours != theirs {
            let said = difference(&ours, &theirs);
            let _ = write!(self.wrong, "{who:?}: {method} {at}{path}\n{said}");
        }
    }
}

#[tokio::test]
async fn every_route_is_answered_the_same_by_both() {
    let mut met = BTreeSet::new();
    let (mut wrong, mut asked) = (String::new(), 0);
    for who in [Who::Operator, Who::Stranger, Who::Nobody, Who::Visitor] {
        let mut both = Both::of(who).await;
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for f in [FACTORY, OFF, NONE] {
                for route in core_routes(site) {
                    let of_f = route.registration.prefix.as_str().contains("{factory}");
                    // A sign-out ends the sign-in of the rest, on every site.
                    let last = route.handler == Handler::AuthSignout;
                    if !last && (f == FACTORY || of_f || site == Site::Host) {
                        both.ask((site, f), &route, &cookies).await;
                    }
                }
            }
        }
        both.program.stop().await;
        met.extend(both.met);
        wrong += &both.wrong;
        asked += both.asked;
    }
    assert!(wrong.is_empty(), "of {asked} answers:\n{wrong}");
    let gone = KNOWN.iter().filter(|known| !met.contains(known.name));
    let gone: Vec<_> = gone.map(|known| (known.name, known.why)).collect();
    assert!(gone.is_empty(), "take these off the list: {gone:#?}");
    assert!(asked > 200, "only {asked} were asked");
}

/// Nobody signed in has the chat of a public repository from either of the two:
/// each address of it answers as that of a private one does. What a public
/// repository shows to anybody, both show.
#[tokio::test]
async fn the_chat_of_a_public_repository_wants_a_sign_in_of_both() {
    use Handler::{ChatPage, ChatRedirect, Events, Lines, Queue, TicketEvents, TicketJson, Waits};
    let rigs = [Both::of(Who::Visitor).await, Both::of(Who::Nobody).await];
    let (mut wrong, mut shut, mut open) = (BTreeSet::new(), 0, 0);
    for site in Site::ALL {
        for route in core_routes(site) {
            if !route.follows_repository() {
                continue;
            }
            let chat = matches!(
                route.handler,
                ChatPage | ChatRedirect | Lines | Events | Queue | Waits
            );
            let persons = chat || matches!(route.handler, TicketJson | TicketEvents);
            *if persons { &mut shut } else { &mut open } += 1;
            let at = host(site, FACTORY);
            let (method, path) = request_of(&route, FACTORY);
            let with = [("x-viewer", "w0123456789abcdef01234567")];
            for (n, of) in ["workshop", "program"].into_iter().enumerate() {
                let mut two = Vec::new();
                for both in &rigs {
                    two.push(ask(both.addrs()[n], (method, &at, &path), &with).await);
                }
                if persons != (two[0] == two[1]) {
                    wrong.insert(format!("{of}: {at}{path}: {}", two[0].status));
                }
            }
        }
    }
    for both in rigs {
        both.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!((shut, open), (12, 10));
}

/// The chat's site and the way there tell nobody signed in which names are
/// factories: each address answers the same, by its status, its headers and its
/// body, of a public factory and of a private one, of one without a chat and of
/// a name that is none. Both programs do.
#[tokio::test]
async fn the_chat_tells_nobody_which_names_are_factories() {
    use Handler::{ChatPage, ChatRedirect, Events, Lines, Queue, Waits};
    let rigs = [Both::of(Who::Visitor).await, Both::of(Who::Nobody).await];
    let (mut wrong, mut asked) = (BTreeSet::new(), 0);
    for site in Site::ALL {
        for route in core_routes(site) {
            let chat = matches!(
                route.handler,
                ChatPage | ChatRedirect | Lines | Events | Queue | Waits
            );
            if !chat || !route.follows_repository() {
                continue;
            }
            asked += 1;
            let at = host(site, FACTORY);
            let with = [("x-viewer", "w0123456789abcdef01234567")];
            for (n, of) in ["workshop", "program"].into_iter().enumerate() {
                let mut first = None;
                for (both, f) in [
                    (&rigs[1], FACTORY),
                    (&rigs[1], OFF),
                    (&rigs[1], NONE),
                    (&rigs[0], FACTORY),
                ] {
                    let (method, path) = request_of(&route, f);
                    let mut got = ask(both.addrs()[n], (method, &at, &path), &with).await;
                    // The name is the visitor's own word, also in the way back
                    // that the browser keeps of a hand-off.
                    let back = URL_SAFE_NO_PAD.encode(&path);
                    let own = |text: &str| text.replace(&back, "<back>").replace(f, "<name>");
                    got.body = own(&got.body);
                    got.headers.iter_mut().for_each(|(_, v)| *v = own(v));
                    let first = first.get_or_insert_with(|| format!("{got:?}"));
                    if *first != format!("{got:?}") {
                        wrong.insert(format!("{of}: {at}{path}: {}", got.status));
                    }
                }
            }
        }
    }
    for both in rigs {
        both.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(asked, 6);
}

/// No line of a chat goes to nobody signed in, by either of the two, also where
/// the repository is public. Each call of the chat's page is refused, and what
/// its address and the way there answer has none of it.
#[tokio::test]
async fn no_line_of_a_public_repository_s_chat_goes_to_nobody() {
    const WORD: &str = "persimmon";
    let both = Both::of(Who::Visitor).await;
    both.r.w.app.note(FACTORY, WORD);
    let window = "w0123456789abcdef01234567";
    let page = format!("/chat/{FACTORY}");
    let calls = [
        "lines",
        "queue",
        "waits",
        "events?viewer=",
        "events?tail=9&viewer=",
    ];
    let calls = calls.map(|call| match call.ends_with('=') {
        true => format!("/api/{FACTORY}/{call}{window}"),
        false => format!("/api/{FACTORY}/{call}"),
    });
    for (n, addr) in both.addrs().into_iter().enumerate() {
        // Somebody signed in reads it.
        let kept = session_on(addr, CHAT, &both.landing[n], "/").await;
        let with = [("cookie", kept.as_str()), ("x-viewer", window)];
        let read = ask(addr, ("GET", CHAT, &calls[0]), &with).await;
        assert!(read.body.contains(WORD), "{addr}: {read:?}");
        let with = [("x-viewer", window)];
        for host in [LANDING, CHAT] {
            let got = ask(addr, ("GET", host, &page), &with).await;
            assert!(!format!("{got:?}").contains(WORD), "{host}{page}: {got:?}");
        }
        for call in &calls {
            let got = ask(addr, ("GET", CHAT, call), &with).await;
            assert_eq!(got.status, 401, "{call}: {got:?}");
            assert!(!got.body.contains(WORD), "{call}: {got:?}");
        }
    }
    both.program.stop().await;
}

/// The one route that the test of every route leaves out.
#[tokio::test]
async fn a_sign_out_is_answered_the_same_by_both() {
    for who in [Who::Operator, Who::Nobody] {
        for site in Site::ALL {
            let mut both = Both::of(who).await;
            let cookies = both.cookies(site).await;
            let routes = core_routes(site).into_iter();
            let out = routes.filter(|r| r.handler == Handler::AuthSignout);
            for route in out {
                both.ask((site, FACTORY), &route, &cookies).await;
            }
            both.program.stop().await;
            assert_eq!(both.asked, 1, "{site:?}");
            assert!(both.wrong.is_empty(), "{}", both.wrong);
        }
    }
}

/// A page names its person in all it reads, its stream and the small file by
/// which it asks whose it is among it. For somebody else's page each says 409 and
/// opens nothing, on every site; for the page's own person, for a page that names
/// nobody and with no session the names change nothing. Nothing else there says
/// 409, which would load the page again and again.
///
/// The workshop says it by a header too, on each of these answers and on no
/// other: by the name that the pages of the pin look for, where they do.
#[tokio::test]
async fn a_page_of_somebody_else_reads_nothing_from_both() {
    const OTHER_PERSON: &str = "x-industry-other-person";
    let both = Both::of(Who::Operator).await;
    let script = ask(
        both.addrs()[0],
        ("GET", LANDING, "/page-press.wire.js"),
        &[],
    )
    .await;
    assert_eq!(script.status, 200);
    let looked_for = script
        .body
        .split_once("const OTHER_PERSON_HEADER = \"")
        .and_then(|(_, rest)| rest.split_once('"'));
    let header = looked_for.map_or(OTHER_PERSON, |(name, _)| name);
    let word = |got: &Got| {
        let said = got.headers.iter().find(|(name, _)| name == header);
        said.map(|(_, value)| value.clone())
    };
    let mut asked = 0;
    for site in Site::ALL {
        let at = host(site, FACTORY);
        let cookies = both.cookies(site).await;
        let mut paths = vec!["/favicon.svg".to_owned(), "/page-press.wire.js".to_owned()];
        for route in core_routes(site) {
            let (method, path) = request_of(&route, FACTORY);
            // Whether the server lives is said to everybody, and an annex's
            // call has the person of its session.
            let compared =
                path != "/health" && !["/auth", "/annex/"].iter().any(|of| path.starts_with(of));
            if method == "GET" && compared {
                let viewer = "?viewer=w0123456789abcdef01234567";
                let of_chat = route.handler == Handler::Events;
                paths.push(path + if of_chat { viewer } else { "" });
            }
        }
        assert!(paths.len() > 3, "{site:?}: {paths:?}");
        for path in &paths {
            for (cookie, addr) in cookies.iter().zip(both.addrs()) {
                let cookie = cookie.as_deref().unwrap();
                for (login, account, other) in [
                    (Some("person-9"), Some(ACCOUNT), true),
                    (Some(PERSON), Some("8"), true),
                    (Some(PERSON), Some(ACCOUNT), false),
                    (Some(PERSON), Some(""), false),
                    (Some(PERSON), None, false),
                    (None, None, false),
                ] {
                    let mut with = vec![];
                    with.extend(login.map(|l| ("x-industry-login", l)));
                    with.extend(account.map(|a| ("x-industry-account", a)));
                    let nobodys = ask(addr, ("GET", &at, path), &with).await;
                    assert_ne!(nobodys.status, 409, "{at}{path}: {nobodys:?}");
                    assert_eq!(word(&nobodys), None, "{at}{path}: {nobodys:?}");
                    with.push(("cookie", cookie));
                    let got = ask(addr, ("GET", &at, path), &with).await;
                    let what = format!("{at}{path} {login:?} {account:?}: {got:?}");
                    // The program leaves what no page reads to the workshop.
                    if addr == both.addrs()[1] && got.body.contains("/not-for-programs") {
                        assert_eq!(got.status, 404, "{what}");
                        continue;
                    }
                    assert_eq!(got.status == 409, other, "{what}");
                    if addr == both.addrs()[0] {
                        assert_eq!(word(&got), other.then(|| "true".to_owned()), "{what}");
                    }
                    asked += 1;
                }
            }
        }
    }
    both.program.stop().await;
    assert!(asked > 300, "{asked}");
}

/// The value of `name` in the first tag of `page` that has it.
fn attribute<'p>(page: &'p str, name: &str) -> Option<&'p str> {
    let (_, rest) = page.split_once(&format!(" {name}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// What a person who is signed in is answered is kept by no cache, the
/// browser's own neither: a page, its data, a stream and a refusal alike. The
/// files of the pages are the same for everybody and are kept as before.
///
/// Each of their pages names the account it was drawn for, and is loaded anew
/// when a browser that held it goes back to it.
#[tokio::test]
async fn what_a_person_is_answered_is_kept_by_no_cache() {
    let both = Both::of(Who::Operator).await;
    let addr = both.r.w.addr;
    let (mut asked, mut pages, mut files) = (0, 0, 0);
    for site in Site::ALL {
        let [cookie, _] = both.cookies(site).await;
        let cookie = cookie.unwrap();
        // Every file, by the name of its bytes and by its plain one.
        let hashed = interface_pages::assets::FILES.iter().map(|a| a.path);
        let plain = interface_pages::assets::PLAIN.iter().map(|(path, _)| *path);
        for path in hashed.chain(plain).chain(["/favicon.svg"]) {
            let at = host(site, FACTORY);
            let nobodys = ask(addr, ("GET", &at, path), &[]).await;
            if site == Site::Host && nobodys.status != 200 {
                // It serves the files of its one page alone.
                continue;
            }
            assert_eq!(nobodys.status, 200, "{at}{path}");
            let theirs = ask(addr, ("GET", &at, path), &[("cookie", &cookie)]).await;
            assert_eq!(theirs, nobodys, "{at}{path}");
            let kept = theirs.headers.iter().find(|(k, _)| k == "cache-control");
            let kept = &kept.unwrap_or_else(|| panic!("{at}{path}")).1;
            let by = match interface_pages::pages::hashed(path) {
                true => "public, max-age=31536000, immutable",
                false => "no-cache",
            };
            assert_eq!(kept, by, "{at}{path}");
            files += 1;
        }
        for route in core_routes(site) {
            if route.handler == Handler::AuthSignout {
                continue;
            }
            let at = host(site, FACTORY);
            let (method, path) = request_of(&route, FACTORY);
            let origin = format!("https://{at}");
            let with = [
                ("origin", origin.as_str()),
                ("content-type", "application/json"),
                ("x-viewer", "w0123456789abcdef01234567"),
                ("cookie", cookie.as_str()),
                // Nothing is there to be asked by.
                ("if-none-match", "*"),
            ];
            let got = ask(addr, (method, &at, &path), &with).await;
            let of = |name: &str| {
                let header = got.headers.iter().find(|(k, _)| k == name);
                header.map(|(_, v)| v.as_str())
            };
            let what = format!("{method} {at}{path}: {}", got.status);
            assert_eq!(of("cache-control"), Some("private, no-store"), "{what}");
            assert_eq!(of("etag"), None, "{what}");
            assert_ne!(got.status, 304, "{what}");
            asked += 1;
            if !got.body.starts_with("<!doctype html>") {
                continue;
            }
            // The page that hands a sign-in on is no page of the shell.
            if !got.body.contains("shell-bar") {
                continue;
            }
            assert_eq!(
                attribute(&got.body, "data-account"),
                Some(ACCOUNT),
                "{what}"
            );
            let held = got
                .body
                .split("src=\"")
                .find(|s| s.starts_with("/page-held"));
            let held = held.unwrap_or_else(|| panic!("{what}: no page-held.js"));
            let held = held.split('"').next().unwrap();
            let file = ask(addr, ("GET", &at, held), &with[3..4]).await;
            assert_eq!(file.status, 200, "{at}{held}");
            assert!(file.body.contains("location.reload()"), "{at}{held}");
            let kept = file.headers.iter().find(|(k, _)| k == "cache-control");
            let kept = &kept.unwrap().1;
            assert!(!kept.contains("private"), "{at}{held}: {kept}");
            pages += 1;
        }
    }
    // Nobody's page goes by its tag, as before.
    let nobodys = ask(addr, ("GET", LANDING, "/"), &[]).await;
    assert!(
        !nobodys
            .headers
            .iter()
            .any(|(k, v)| k == "cache-control" && v.contains("private"))
    );
    both.program.stop().await;
    assert!(asked > 30 && pages > 5, "{asked} answers, {pages} pages");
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
fn know_the_second(both: &Both) {
    both.r.w.app.set_known(workshop_sync::Known {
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
        let both = Both::of(Who::Operator).await;
        let mut asks = Vec::new();
        for site in Site::ALL {
            let [cookie, _] = both.cookies(site).await;
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                if method == "GET" && !path.starts_with("/auth") {
                    asks.push((
                        route.handler,
                        host(site, FACTORY),
                        path,
                        cookie.clone().unwrap(),
                    ));
                }
            }
        }
        know_the_second(&both);
        if word == Word::None {
            both.r
                .second
                .facts_fail(Some(tehas_ports::Outcome::Unavailable {
                    why: tehas_ports::Passing::Timeout,
                    sent: tehas_ports::Sent::Maybe,
                }));
        }
        let hold = (word == Word::Asked).then(|| both.r.second.hold());
        let addr = both.r.w.addr;
        // All at once, since each page waits a while for the word.
        let answers: Vec<_> = asks
            .into_iter()
            .map(|(handler, at, path, cookie)| {
                tokio::spawn(async move {
                    let with = [("cookie", cookie.as_str())];
                    let theirs = ask(addr, ("GET", &at, &path), &with).await;
                    let nobodys = ask(addr, ("GET", &at, &path), &[]).await;
                    (handler, at, path, cookie, theirs, nobodys)
                })
            })
            .collect();
        let mut met = BTreeSet::new();
        for answer in answers {
            let (handler, at, path, cookie, theirs, nobodys) = answer.await.unwrap();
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
        both.program.stop().await;
    }
}

/// The page of a public repository's factory, which somebody not signed in may
/// open, says nothing of their rights: nobody's are asked.
#[tokio::test]
async fn the_page_of_a_visitor_says_nothing_of_rights() {
    let both = Both::of(Who::Visitor).await;
    know_the_second(&both);
    for path in ["/", "/signin", &format!("/factory/{FACTORY}")] {
        let got = ask(both.r.w.addr, ("GET", LANDING, path), &[]).await;
        assert_eq!(got.status, 200, "{path}");
        assert!(got.body.contains("class=\"shell-bar\""), "{path}: {got:?}");
        assert!(!got.body.contains("shell-few"), "{path}: {got:?}");
    }
    both.program.stop().await;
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
    let both = Both::reached(Who::Operator, !matches!(doubt, Doubt::NotReached)).await;
    let mut cookies = Vec::new();
    for site in Site::ALL {
        cookies.push(both.cookies(site).await);
    }
    if let Doubt::Forbidden = doubt {
        let forbidden = Some(tehas_ports::Outcome::Forbidden);
        both.r.persons.facts_fail(forbidden);
    }
    let status = match doubt {
        Doubt::Forbidden => 403,
        Doubt::NotReached => 503,
    };
    // The state is there: the workshop says so itself.
    let cookie = both.landing[0].clone();
    let path = format!("/factory/{FACTORY}");
    let own = ask(
        both.addrs()[0],
        ("GET", LANDING, &path),
        &[("cookie", &cookie)],
    )
    .await;
    assert_eq!(own.status, status, "{doubt:?}: {}", own.body);
    let mut asked = 0;
    for (site, cookies) in Site::ALL.into_iter().zip(&cookies) {
        let at = host(site, FACTORY);
        let cookie = cookies[1].as_deref().unwrap();
        for route in core_routes(site) {
            let of_f = route.registration.prefix.as_str().contains("{factory}");
            let (method, path) = request_of(&route, FACTORY);
            if method != "GET" || !of_f {
                continue;
            }
            let got = ask(both.addrs()[1], (method, &at, &path), &[("cookie", cookie)]).await;
            let what = format!("{doubt:?}: {at}{path}: {got:?}");
            assert!(matches!(got.status, 403 | 404 | 502 | 503), "{what}");
            asked += 1;
        }
    }
    assert!(asked > 5, "only {asked} were asked");
    let cookie = both.landing[1].clone();
    let landing = ask(
        both.addrs()[1],
        ("GET", LANDING, "/"),
        &[("cookie", &cookie)],
    )
    .await;
    assert_eq!(landing.status, 200, "{doubt:?}: {landing:?}");
    both.program.stop().await;
}

#[tokio::test]
async fn whom_the_code_host_refuses_is_let_in_by_no_program() {
    in_doubt_the_program_opens_nothing(Doubt::Forbidden).await;
}

#[tokio::test]
async fn a_factory_that_is_not_reached_is_opened_by_no_program() {
    in_doubt_the_program_opens_nothing(Doubt::NotReached).await;
}
