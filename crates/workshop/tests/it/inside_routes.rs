//! Every route of the Interface's own table, asked of the workshop and of the
//! Interface's program in front of the same workshop: by who may read the
//! repository and give the factory work, by who may not, by nobody, and of a
//! factory that is not there. How the two answers may differ is [`KNOWN`].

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
use interface_model::seen::Seen;
use interface_pages::pages::{self, MenuEntry, PluginFrame, Shell, TicketHome};
use interface_pages::routes::{Handler, Route, Site, core_routes};
use interface_program::sessions::Industry;
use tokio::net::TcpStream;

use crate::inside::{
    ACCOUNT, NOW, PERSON, Program, State, Workshop, cookie_of, cut_run, cut_seen, fixture,
};
use crate::inside_reads::{Rig, SECOND, rig_reached};
use crate::inside_state_boards::NOBODYS;
use crate::inside_states::LABEL;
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

/// An answer, as far as it is to be the same from both.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Got {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
    /// Whether the page names a run of the program.
    pub(crate) runs: bool,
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

    /// Has `name` say `value` alone.
    fn set(&mut self, name: &str, value: &str) {
        self.headers.retain(|(k, _)| k != name);
        self.headers.push((name.to_owned(), value.to_owned()));
        self.headers.sort();
    }

    /// The same, where `name` says `value` alone.
    fn with(mut self, name: &str, value: &str) -> Got {
        self.set(name, value);
        self
    }

    /// The same as `asked` has it: HEAD has no body.
    fn to(mut self, asked: Asked<'_>) -> Got {
        if asked.method == "HEAD" {
            self.body.clear();
        }
        self
    }
}

const NO_CACHE: &str = "no-cache";
pub(crate) const PRIVATE: &str = "private, no-store";

/// An answer written down whole, which a cache may keep as `kept` says.
fn answer(status: u16, kept: &str, kind: &str, body: String) -> Got {
    let headers = [
        ("cache-control", kept),
        ("content-type", kind),
        ("x-content-type-options", "nosniff"),
    ];
    Got {
        status,
        headers: headers.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
        body,
        runs: false,
    }
}

/// A problem of the kind `kind`, whose whole name it is.
fn problem(status: u16, kept: &str, kind: &str, title: &str) -> Got {
    let body = format!(r#"{{"type":"{kind}","title":"{title}","status":{status}}}"#);
    answer(status, kept, "application/problem+json", body)
}

/// One that the workshop names, as it and the program say it.
fn refusal(status: u16, kept: &str, kind: &str, title: &str) -> Got {
    problem(status, kept, &format!("urn:tehas:industry:{kind}"), title)
}

/// One of the program's own.
fn of_the_program(status: u16, kind: &str, title: &str) -> Got {
    let kind = format!("https://interface.tehas/problems/{kind}");
    problem(status, NO_CACHE, &kind, title)
}

/// A page's word that there is nothing.
fn nothing(kept: &str) -> Got {
    let kind = "text/plain; charset=utf-8";
    answer(404, kept, kind, "Not found.\n".to_owned())
}

/// The same at what a page reads.
fn nothing_to_read() -> Got {
    let title = "There is nothing here by that name.";
    refusal(404, NO_CACHE, "not-found", title)
}

fn page(kept: &str, body: String) -> Got {
    let got = answer(200, kept, "text/html; charset=utf-8", body);
    got.with("content-security-policy", POLICY)
}

pub(crate) fn not_a_reader(kept: &str) -> Got {
    let title = "Your account cannot read this factory's repository.";
    refusal(403, kept, "not-a-reader", title)
}

fn no_site() -> Got {
    let title = "no site of this listener answers that Host";
    of_the_program(404, "no-site", title)
}

fn not_for_programs() -> Got {
    let title = "This address takes no messages from programs. Who runs this industry can \
                 say which one does. Nothing was done.";
    of_the_program(404, "not-for-programs", title)
}

const NO_NUMBER: &str = "the issue number is not a number from 1 to 999999999";

/// A bar of these links.
fn bar(login: Option<&str>, links: &[(&str, &str)]) -> Shell {
    let entries = links.iter().map(|(label, href)| MenuEntry {
        label: (*label).to_owned(),
        href: (*href).to_owned(),
        current: false,
        annex: None,
        view: None,
    });
    Shell::bar(login, entries.collect()).of_account(login.map(|_| ACCOUNT))
}

/// The header in which a page names its person.
pub(crate) const NAMED: &str = "x-industry-login";

/// Whether the workshop's answer is `was` and the program's `is`, each whole. Then
/// the first becomes the second.
fn instead(ours: &mut Got, theirs: &Got, was: &Got, is: Got) -> bool {
    let met = *ours == *was && *theirs == is;
    if met {
        *ours = is;
    }
    met
}

/// The answer to one request. Of a stream it is its first event: the next ones
/// come by a clock. What is made up anew for each answer has a mark in its
/// place, and the tag of a page that names the program's run is left out with
/// the run.
async fn ask(addr: SocketAddr, what: (&str, &str, &str), headers: &[(&str, &str)]) -> Got {
    ask_saying(addr, what, headers, "{}").await.got
}

type Line = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

thread_local! {
    /// The connection to each side, kept from one question to the next: a test asks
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
    let got = Got {
        status,
        headers: said,
        body,
        runs,
    };
    Came { got, headers: head }
}

/// `value` with a mark for the state, the nonce, the code or the session of a
/// sign-in, and for the address of whoever signs people in, which is made up for the
/// program here. Only what is made up as such a one is gets the mark.
fn marked(value: &str) -> String {
    let made_up = |v: &str| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some((name, rest)) = value.split_once("industry_signin=")
        && let Some((nonce, rest)) = rest.split_once(';')
        && made_up(nonce.split('.').next().unwrap())
    {
        // The way back is not made up.
        let back = nonce.split_once('.').map_or("", |(_, back)| back);
        return format!("{name}industry_signin=<nonce>.{back};{rest}");
    }
    if let Some((name, rest)) = value.split_once("industry_session=")
        && let Some((id, rest)) = rest.split_once(';')
        && made_up(id)
    {
        return format!("{name}industry_session=<session>;{rest}");
    }
    if let Some((to, code)) = value.split_once("/auth/take?code=")
        && made_up(code)
    {
        return format!("{to}/auth/take?code=<code>");
    }
    match value.split_once("state=") {
        Some((to, _)) if !to.contains(".example.org/") => "<whoever signs people in>".to_owned(),
        Some((to, state)) if made_up(state) => format!("{to}state=<state>"),
        _ => value.to_owned(),
    }
}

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

/// One question, put to both.
#[derive(Clone, Copy)]
pub(crate) struct Asked<'a> {
    pub(crate) who: Who,
    pub(crate) handler: Handler,
    pub(crate) method: &'a str,
    pub(crate) host: &'a str,
    /// The factory.
    pub(crate) of: &'a str,
    pub(crate) path: &'a str,
    /// What the two said to the plain question that this one stands beside
    /// ([`Both::plain`]).
    pub(crate) plain: Option<&'a [Got; 2]>,
}

/// Which differences were met, each with the routes it was met at.
pub(crate) type Met = BTreeSet<(&'static str, String)>;

/// One way the program's answer differs from the workshop's own, and why.
pub(crate) struct Known {
    pub(crate) name: &'static str,
    why: &'static str,
    /// The routes whose answers may have it: with none, those of every route.
    on: &'static [Handler],
    /// Takes the difference out of the workshop's answer and the program's, in
    /// this order, and says whether there was one. It names what each side says, or
    /// the one change of it, and leaves the rest as it is: nothing else may hide
    /// behind it ([`Both::nothing_hides`]).
    undo: fn(Asked<'_>, &mut Got, &mut Got) -> bool,
}

impl Known {
    /// Takes the difference out of the two answers to `asked`, and says whether
    /// there was one. Between two that are the same there is none.
    fn undone(&self, asked: Asked<'_>, ours: &mut Got, theirs: &mut Got) -> bool {
        let may = self.on.is_empty() || self.on.contains(&asked.handler);
        may && ours != theirs && (self.undo)(asked, ours, theirs)
    }

    /// Where it was not `met`: at one of its routes, or anywhere.
    pub(crate) fn gone(&self, met: &Met) -> Option<String> {
        let here = met.iter().filter(|(name, _)| *name == self.name);
        let here: BTreeSet<_> = here.map(|(_, handler)| handler.clone()).collect();
        let on = self.on.iter().map(|handler| format!("{handler:?}"));
        let gone: Vec<_> = on.filter(|handler| !here.contains(handler)).collect();
        let is = here.is_empty() || !gone.is_empty();
        is.then(|| format!("{:?} at {gone:?}: {}", self.name, self.why))
    }

    /// The same, of those of its routes alone that are among `asked`.
    pub(crate) fn gone_of(&self, asked: &[Handler], met: &Met) -> Option<String> {
        let on = asked.iter().filter(|handler| self.on.contains(handler));
        let mut on = on.map(|handler| (self.name, format!("{handler:?}")));
        let gone = on.find(|at| !met.contains(at));
        gone.map(|(name, at)| format!("{name:?} at {at}: {}", self.why))
    }
}

/// The policy of a page that nobody frames.
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; \
     font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// Differences that only some states meet. A test that makes such a state names them
/// ([`Both::aside`]), so that nothing else hides behind them in any other. One that is
/// OPEN waits for a word on it, or for its cure.
pub(crate) const FAILED_SIGN_IN: Known = Known {
    name: "a failed sign-in as a browser asks",
    why: "the program draws a page with the workshop's sentence and a way to \
          sign in again",
    on: &[
        Handler::AuthCallback,
        Handler::AuthFrame,
        Handler::AuthPass,
        Handler::AuthTake,
    ],
    undo: |asked, ours, theirs| {
        let said: serde_json::Value = serde_json::from_str(&ours.body).unwrap_or_default();
        let said = said["title"].as_str().unwrap_or_default();
        // From where another sign-in begins, by the step and the site.
        let landing = format!("https://{LANDING}/");
        let again = match asked.handler {
            Handler::AuthCallback => "/auth/signin?back=%2F",
            _ if [LANDING, CHAT].contains(&asked.host) => "/",
            _ => &landing,
        };
        let page = pages::signin_failed(said, again);
        let is = ours.body == refusal(400, NO_CACHE, "bad-request", said).body
            && ours.header("content-type") == Some("application/problem+json")
            && theirs.body == page;
        is && {
            ours.set("content-type", "text/html; charset=utf-8");
            ours.set("content-security-policy", POLICY);
            ours.set("cache-control", PRIVATE);
            ours.set("vary", "accept");
            ours.body = page;
            true
        }
    },
};

pub(crate) const SESSION_LIFE: Known = Known {
    name: "how long a browser keeps a session",
    why: "the program ends a sign-in a day after it at the latest, and gives its \
          cookie that day; the workshop's cookie has the twelve hours of a \
          session that is not used",
    on: &[Handler::AuthCallback, Handler::AuthTake],
    undo: |_, ours, theirs| {
        let is = |name: &str, v: &str| name == "set-cookie" && v.contains("_session=<session>;");
        let mut met = false;
        for (name, value) in &mut ours.headers {
            let new = value.replacen("; Max-Age=43200", "; Max-Age=86400", 1);
            let there = theirs.headers.contains(&(name.clone(), new.clone()));
            if is(name, value) && *value != new && there {
                *value = new;
                met = true;
            }
        }
        met
    },
};

pub(crate) const NONCE_TAKEN_BACK: Known = Known {
    name: "the mark of a sign-in that was refused at its end",
    why: "the program takes it back from the browser, and the workshop leaves it \
          until it runs out; the state it belongs to is used up at both",
    on: &[Handler::AuthCallback],
    undo: |_, ours, theirs| {
        let back = "__Host-industry_signin=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0; Secure";
        let is = ours.status >= 400
            && ours.header("set-cookie").is_none()
            && theirs.header("set-cookie") == Some(back);
        is && {
            ours.set("set-cookie", back);
            true
        }
    },
};

pub(crate) const NO_TICKET_SETUP: Known = Known {
    name: "the ticket page of a factory without a ticket setup",
    why: "the workshop has no such page, and the program draws it, with data that \
          there is none of; the workshop gives every factory with a chat a ticket \
          setup, so nobody meets it",
    on: &[
        Handler::ChatTicketPage,
        Handler::HostTicketPage,
        Handler::ShellTicketPage,
    ],
    undo: |asked, ours, theirs| {
        let at = match asked.handler {
            Handler::ShellTicketPage => String::new(),
            _ => format!("https://{LANDING}"),
        };
        let link = |path: &str| format!("{at}{path}");
        let own = format!("/factory/{SECOND}");
        let first = format!("/factory/{FACTORY}");
        let of_first = format!("/factory/{FACTORY}/releases");
        let mut links = vec![
            ("Industry", link("/")),
            ("Chat", link("/chat")),
            (SECOND, link(&own)),
            (FACTORY, link(&first)),
            ("Room", link("/room")),
            ("Releases", link(&of_first)),
        ];
        if asked.who == Who::Stranger {
            // They may read the second alone.
            links.retain(|(_, to)| !to.contains(&first));
        }
        let links: Vec<_> = links.iter().map(|(l, to)| (*l, to.as_str())).collect();
        let shell = bar(Some(PERSON), &links);
        let home = match asked.handler {
            Handler::HostTicketPage => TicketHome::Host,
            _ => TicketHome::Chat,
        };
        let drawn = pages::ticket_at(home, SECOND, 9, Some(PERSON), Some(&shell));
        let is = page(PRIVATE, drawn);
        asked.of == SECOND && instead(ours, theirs, &nothing(PRIVATE), is)
    },
};

pub(crate) const ENDED_BY_THE_CODE_HOST: Known = Known {
    name: "a sign-in that the code host ended",
    why: "the workshop says so once, on the answer that found it out, and the \
          program treats the person as nobody at once: a page asks to sign in, and \
          what a page reads says `sign in first`",
    on: &[
        Handler::FactoryPage,
        Handler::HostTicketPage,
        Handler::MilestonesJson,
        Handler::Queue,
        Handler::ShellTicketPage,
        Handler::TicketJson,
    ],
    undo: |asked, ours, theirs| {
        let title = "GitHub does not accept your sign-in. Sign in again.";
        // The workshop marks it as it does every answer to somebody signed in. That is
        // no difference where the program leads to the sign-in, which nobody keeps, and
        // is taken out before this where it does not.
        let kept = match asked.handler {
            Handler::HostTicketPage => PRIVATE,
            _ => NO_CACHE,
        };
        let was = refusal(401, kept, "sign-in", title);
        // To nobody both say the same.
        let nobody = asked.plain.map(|[_, theirs]| unmarked(theirs));
        nobody.is_some_and(|nobody| instead(ours, theirs, &was, nobody))
    },
};

pub(crate) const NUMBER_FIRST: Known = Known {
    name: "a press on a ticket whose number does not read",
    why: "the program says of the number before it asks who may read the \
          repository, of any factory alike, and the workshop after it",
    on: &[Handler::TicketAct],
    undo: |asked, ours, theirs| {
        let is = refusal(400, PRIVATE, "bad-request", NO_NUMBER);
        asked.who == Who::Stranger && instead(ours, theirs, &not_a_reader(PRIVATE), is)
    },
};

pub(crate) const BLANK_NUMBER: Known = Known {
    name: "a ticket's address with a blank for its number",
    why: "the program has no page at such an address, and the workshop reads the \
          blank as a number that is none",
    on: &[
        Handler::ChatTicketPage,
        Handler::HostTicketPage,
        Handler::ShellTicketPage,
        Handler::TicketAct,
        Handler::TicketEvents,
        Handler::TicketJson,
    ],
    undo: |asked, ours, theirs| {
        use Handler::{ChatTicketPage, HostTicketPage, ShellTicketPage};
        let was = match asked.who {
            Who::Stranger => not_a_reader(NO_CACHE),
            _ => refusal(400, NO_CACHE, "bad-request", NO_NUMBER),
        };
        let is = match asked.handler {
            ChatTicketPage | HostTicketPage | ShellTicketPage => nothing(NO_CACHE),
            _ => nothing_to_read(),
        };
        asked.path.contains("%20") && instead(ours, theirs, &was, is)
    },
};

pub(crate) const HEALTH_BY_ANOTHER_METHOD: Known = Known {
    name: "the health by another method",
    why: "the program's health answers HEAD and says 405 to the rest; the workshop \
          has it for GET alone, and what it says to the rest is what it says where \
          nothing is. Only a probe asks for it",
    on: &[Handler::Health],
    undo: |asked, ours, theirs| {
        let head = asked.method == "HEAD";
        let kept = if head { NO_CACHE } else { PRIVATE };
        let was = match (asked.who, asked.host) {
            (Who::Nobody, LANDING) => {
                let links = [
                    ("Industry", "/"),
                    ("Sign in", "/signin"),
                    ("Chat", "/chat"),
                    ("Room", "/room"),
                ];
                let href = "/auth/signin?back=%2Fhealth";
                let card = page(NO_CACHE, pages::signin(href, Some(&bar(None, &links))));
                // The tag of a page is the workshop's to choose.
                let tag = ours.header("etag").filter(|_| head);
                let tagged = tag.map(|tag| card.clone().with("etag", tag));
                tagged.unwrap_or(card)
            }
            (Who::Nobody, _) => {
                let to = format!("https://{LANDING}/auth/pass?state=<state>");
                let nonce = "__Host-industry_signin=<nonce>.; Path=/; HttpOnly; SameSite=Lax; \
                             Max-Age=600; Secure";
                let mut got = nothing(NO_CACHE).with("location", &to);
                (got.status, got.body) = (303, String::new());
                got.with("set-cookie", nonce)
            }
            _ => nothing(kept),
        };
        let is = match head {
            true => answer(200, NO_CACHE, "text/plain; charset=utf-8", String::new()),
            false => Got {
                status: 405,
                headers: vec![("allow".to_owned(), "GET,HEAD".to_owned())],
                body: String::new(),
                runs: false,
            },
        };
        instead(ours, theirs, &was.to(asked), is)
    },
};

pub(crate) const SENDERS_BY_ANOTHER_METHOD: Known = Known {
    name: "a sender's address by another method",
    why: "senders ask on the port of their own, and the program says so whatever \
          the method is",
    on: &[Handler::PostMessage, Handler::MessageAnswer],
    undo: |asked, ours, theirs| {
        let was = match asked.who {
            Who::Nobody => refusal(401, NO_CACHE, "sign-in", "sign in first"),
            _ => nothing_to_read(),
        };
        instead(ours, theirs, &was.to(asked), not_for_programs().to(asked))
    },
};

pub(crate) const BACK_BY_ANOTHER_METHOD: Known = Known {
    name: "the way back of a sign-in begun by another method",
    why: "the program's cookie holds the address that was asked; no page and no \
          browser begins a sign-in by another method than GET",
    on: &[Handler::AuthSignin],
    undo: |_, ours, theirs| {
        let with = format!("<nonce>.{};", URL_SAFE_NO_PAD.encode("/auth/signin"));
        let mut met = false;
        for (name, value) in &mut ours.headers {
            let whole = value.replacen("<nonce>.;", &with, 1);
            let is = name == "set-cookie" && whole != *value;
            if is && theirs.headers.contains(&(name.clone(), whole.clone())) {
                *value = whole;
                met = true;
            }
        }
        met
    },
};

pub(crate) const INDUSTRY_FIRST: Known = Known {
    name: "where Industry stands in a bar",
    why: "the program puts it before every view of an annex, and the workshop by its \
          number among them",
    on: &[
        Handler::ChatPage,
        Handler::ChatTicketPage,
        Handler::HostTicketPage,
        Handler::Landing,
    ],
    undo: |_, ours, theirs| {
        let is = |line: &&str| line.contains("shell-nav-btn") && line.ends_with(">Industry</a>");
        let first = |body: &str| body.lines().position(|line| line.contains("shell-nav-btn"));
        let mut lines: Vec<&str> = ours.body.split('\n').collect();
        let (Some(at), Some(to)) = (lines.iter().position(is), first(&theirs.body)) else {
            return false;
        };
        let line = lines.remove(at);
        // It stands there in the program's, and nothing else is moved.
        if at == to || theirs.body.lines().nth(to).is_none_or(|l| !is(&l)) {
            return false;
        }
        lines.insert(to, line);
        let moved = lines.join("\n");
        ours.body = moved;
        true
    },
};

pub(crate) const VIEW_NOT_THEIRS: Known = Known {
    name: "a view of a factory that is not theirs",
    why: "the workshop says whose repository they may not read, and the \
          program that there is no such page",
    on: &[Handler::ViewPage],
    undo: |asked, ours, theirs| {
        let was = not_a_reader(PRIVATE);
        asked.who == Who::Stranger && instead(ours, theirs, &was, nothing(PRIVATE))
    },
};

pub(crate) const VIEW_KEEPS_ITS_QUERY: Known = Known {
    name: "a view that keeps its query over a sign-in",
    why: "who signs in at the program comes back to the view with the factory \
          that its address names, and at the workshop without it",
    on: &[Handler::ViewPage],
    undo: |asked, ours, theirs| {
        let Some((path, _)) = asked.path.split_once('?') else {
            return false;
        };
        let link = |back: &str| {
            let mut link = String::from("href=\"/auth/signin?back=");
            for b in back.bytes() {
                match b {
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        link.push(char::from(b));
                    }
                    _ => link += &format!("%{b:02X}"),
                }
            }
            link + "\""
        };
        let (was, is) = (link(path), link(asked.path));
        let met = matches!(asked.who, Who::Nobody | Who::Visitor)
            && ours.body.matches(&was).count() == 1
            && theirs.body.matches(&is).count() == 1;
        if met {
            theirs.body = theirs.body.replace(&is, &was);
        }
        met
    },
};

pub(crate) const VIEW_OF_NOTHING_THEIRS: Known = Known {
    name: "a view for somebody who may read no factory",
    why: "the workshop draws its page with no factory in it, and the program says \
          that there is no such page",
    on: &[Handler::ViewPage],
    undo: |asked, ours, theirs| {
        // The version is made of the view's files.
        let at = "https://obeya-view.example.org/_v/";
        let policy = ours.header("content-security-policy").unwrap_or_default();
        let version = policy.split_once(at).and_then(|(_, rest)| rest.get(..16));
        let version = version.unwrap_or_default().to_owned();
        let folder = format!("{at}{version}/plugin/room/");
        let frame = PluginFrame {
            name: "room".to_owned(),
            origin: "https://obeya-view.example.org".to_owned(),
            src: format!("{folder}dist/view/index.html"),
            version,
            annex: "obeya".to_owned(),
            view: "room".to_owned(),
        };
        let shell = bar(
            Some(PERSON),
            &[("Industry", "/"), ("Chat", "/chat"), ("Room", "/room")],
        );
        let drawn = pages::view_page(&frame, LABEL, None, Some(&shell));
        let policy = format!("{POLICY}; frame-src {folder}");
        let was = page(PRIVATE, drawn).with("content-security-policy", &policy);
        asked.who == Who::Stranger && instead(ours, theirs, &was, nothing(PRIVATE))
    },
};

/// What the program says of every name, a factory's or none, while it is still being
/// found out what somebody may read.
fn still_checked() -> Got {
    let title = "What your account may do is still being checked. Try again.";
    refusal(502, NO_CACHE, "bad-gateway", title)
}

/// The routes that read one factory, whose answer hangs on the right to.
const OF_ONE_FACTORY: &[Handler] = &[
    Handler::ChatRedirect,
    Handler::FactoryPage,
    Handler::FactoryUsage,
    Handler::FactoryLive,
    Handler::MilestonesPage,
    Handler::MilestonesJson,
    Handler::ReleasesPage,
    Handler::ReleasesJson,
    Handler::ShellTicketPage,
    Handler::TicketJson,
    Handler::TicketEvents,
    Handler::ChatPage,
    Handler::ChatTicketPage,
    Handler::Lines,
    Handler::Events,
    Handler::Queue,
    Handler::Waits,
];

/// Those of them that a page's script reads.
const DATA_OF_ONE: &[Handler] = &[
    Handler::FactoryUsage,
    Handler::MilestonesJson,
    Handler::ReleasesJson,
    Handler::TicketJson,
    Handler::TicketEvents,
    Handler::Lines,
    Handler::Events,
    Handler::Queue,
    Handler::Waits,
];

/// The presses of one factory.
pub(crate) const PRESSES_OF_ONE: &[Handler] = &[
    Handler::PressMilestone,
    Handler::TicketAct,
    Handler::MoveQueue,
    Handler::PressWait,
    Handler::Say,
    Handler::Control,
];

/// What stands where there is nothing of the name that `handler` was asked for.
fn none_of(handler: Handler, kept: &str) -> Got {
    let title = "There is nothing here by that name.";
    match handler {
        Handler::PressMilestone => nothing(kept),
        _ if DATA_OF_ONE.contains(&handler) || PRESSES_OF_ONE.contains(&handler) => {
            refusal(404, kept, "not-found", title)
        }
        _ => nothing(kept),
    }
}

const ASKED_OF_THE_HOST: &str =
    "GitHub was asked to read the repository: GitHub could not be reached";
/// What a press is told while it is not known whether who presses may.
const PRESS_IN_DOUBT: &str =
    "What your account may do could not be checked. Try again in a moment.";
const NOT_REACHED: &str = "the workshop does not reach GitHub for this factory";

/// What the workshop says of why a right could not be looked up.
fn why_not_known(asked: Asked<'_>, ours: &mut Got, theirs: &Got) -> bool {
    let was = refusal(502, NO_CACHE, "bad-gateway", ASKED_OF_THE_HOST);
    asked.of == FACTORY && instead(ours, theirs, &was, still_checked())
}

pub(crate) const WHY_NOT_KNOWN: Known = Known {
    name: "why a right could not be looked up, while it is awaited",
    why: "the workshop says what it asked of the code host and what became of it; \
          that would tell a factory from a name that is none, so the program says \
          for every name that it is still being checked",
    on: OF_ONE_FACTORY,
    undo: |asked, ours, theirs| why_not_known(asked, ours, theirs),
};

pub(crate) const WHY_NOT_KNOWN_AT_HOME: Known = Known {
    name: "why a right could not be looked up, on the factory's own site",
    why: "the same as on the others, on the one site whose address names the factory",
    on: &[Handler::HostTicketPage],
    undo: |asked, ours, theirs| why_not_known(asked, ours, theirs),
};

pub(crate) const NOT_REACHED_YET: Known = Known {
    name: "a factory that is not reached, while a right is awaited",
    why: "the workshop knows that it asks nobody for this one and says so at once; \
          that too would tell that there is such a factory, so the program says \
          what it says of every name",
    on: OF_ONE_FACTORY,
    undo: |asked, ours, theirs| {
        let was = refusal(503, NO_CACHE, "unavailable", NOT_REACHED);
        asked.of == NOBODYS && instead(ours, theirs, &was, still_checked())
    },
};

pub(crate) const NO_FACTORY_YET: Known = Known {
    name: "a name of no factory, while a right is awaited",
    why: "the workshop says that there is none, by which whoever asks learns which \
          names are factories; the program says what it says of every name",
    on: OF_ONE_FACTORY,
    undo: |asked, ours, theirs| {
        let was = none_of(asked.handler, NO_CACHE);
        [SECOND, NONE].contains(&asked.of) && instead(ours, theirs, &was, still_checked())
    },
};

pub(crate) const NO_VIEW_YET: Known = Known {
    name: "a view that there is not, while a right is awaited",
    why: "the workshop says that there is none; the program learns who may see a view \
          by the factories that a person reads, and says what it says of every name",
    on: &[Handler::ViewPage],
    undo: |_, ours, theirs| {
        let is = still_checked().with("cache-control", PRIVATE);
        instead(ours, theirs, &nothing(PRIVATE), is)
    },
};

/// The answer to a press while it is not known whether who presses may, of the
/// workshop, which is side 0, and of the program.
pub(crate) fn press_in_doubt(side: usize) -> Got {
    let (status, kind) = [(502, "bad-gateway"), (503, "unsure")][side];
    refusal(status, PRIVATE, kind, PRESS_IN_DOUBT)
}

pub(crate) const PRESS_AWAITED: Known = Known {
    name: "a press while a right is awaited",
    why: "the program passes on what industry says to its call, by the status and the \
          kind of the calls; the sentence is the workshop's own and nothing is done",
    on: PRESSES_OF_ONE,
    undo: |_, ours, theirs| {
        // It is the same whatever name is asked for.
        instead(ours, theirs, &press_in_doubt(0), press_in_doubt(1))
    },
};

/// What the workshop says to the press `asked` where whoever it is may not act.
fn no_press_of(asked: Asked<'_>) -> Option<Got> {
    use Handler::{Control, MoveQueue, PressWait, Say};
    let why = "Only the factory's allowed labellers may act in its chat. Add the person's \
               login to TEHAS_ALLOWED_LABELERS in the factory's instance.env.";
    match asked.who {
        Who::Stranger => Some(not_a_reader(PRIVATE)),
        Who::Reader if matches!(asked.handler, Control | MoveQueue | PressWait | Say) => {
            Some(refusal(403, PRIVATE, "forbidden", why))
        }
        _ => None,
    }
}

pub(crate) const PRESS_AS_TEXT: Known = Known {
    name: "a press that is not sent as JSON",
    why: "the program says so before it reads one, and the workshop reads what it \
          holds; no page sends one so, and nothing is done",
    on: &[
        Handler::MoveQueue,
        Handler::PressMilestone,
        Handler::PressWait,
        Handler::Say,
        Handler::TicketAct,
    ],
    undo: |asked, ours, theirs| {
        let why = match asked.handler {
            Handler::MoveQueue => "the body is not a queue move",
            Handler::PressMilestone => "not a press of this view",
            Handler::PressWait => "the wait has no issue",
            Handler::Say => "the message has no text",
            _ => "the body is not a press",
        };
        let was = no_press_of(asked);
        let was = was.unwrap_or_else(|| refusal(400, PRIVATE, "bad-request", why));
        let title = "a press is sent as application/json";
        let is = refusal(415, PRIVATE, "bad-request", title);
        instead(ours, theirs, &was, is)
    },
};

pub(crate) const WINDOW_FIRST: Known = Known {
    name: "a press of the chat that names no window",
    why: "the program asks for the window before it asks who may press, and the \
          workshop after it; the answer is the same for every factory",
    on: &[
        Handler::Control,
        Handler::MoveQueue,
        Handler::PressWait,
        Handler::Say,
    ],
    undo: |asked, ours, theirs| {
        let is = refusal(400, PRIVATE, "bad-request", "X-Viewer is missing");
        no_press_of(asked).is_some_and(|was| instead(ours, theirs, &was, is))
    },
};

pub(crate) const DOT_AT_THE_END: Known = Known {
    name: "a host with a dot at its end",
    why: "the workshop takes it for the same site, whose landing page then knows \
          neither its name nor the way to the others; the program has no site by \
          that name",
    on: &[],
    undo: |asked, ours, theirs| {
        let Some([was, _]) = asked.plain.filter(|_| asked.host.ends_with('.')) else {
            return false;
        };
        let mut was = was.clone();
        kept_less(asked, &mut was, theirs);
        if asked.handler == Handler::Landing {
            for part in ["<title>example.org<", " title=\"example.org\""] {
                let nameless = part.replace("example.org", "Industry");
                was.body = was.body.replace(part, &nameless);
            }
            while cut(&mut was.body, "<a href=\"//", "</a>") {}
        }
        // Its ages may have counted on since.
        if between(asked.handler, [&was.body, &ours.body, &ours.body]) {
            was.body.clone_from(&ours.body);
        }
        instead(ours, theirs, &was, no_site())
    },
};

pub(crate) const ANY_TAG: Known = Known {
    name: "the page that asks to sign in, to a browser that has any page",
    why: "the program sends it anew each time, small as it is, and the workshop says \
          that it still is the same; no browser asks by such a tag",
    on: &[],
    undo: |asked, ours, theirs| {
        let Some([ours_plain, theirs_plain]) = asked.plain else {
            return false;
        };
        let mut was = ours_plain.clone();
        (was.status, was.runs) = (304, false);
        was.body.clear();
        was.headers.retain(|(name, _)| name != "content-type");
        // The tag of a page is the workshop's to choose, and has to be there.
        let tag = ours.header("etag").unwrap_or("none");
        let was = was.with("etag", tag);
        let is = unmarked(theirs_plain);
        is.body.contains("class=\"signin-button\"") && instead(ours, theirs, &was, is)
    },
};

pub(crate) const DEEDS_AWAITED: Known = Known {
    name: "what millwright did, while a right is awaited",
    why: "the workshop draws the panel for whoever is signed in, and the \
          program for whoever may read a factory by then",
    on: &[Handler::Landing],
    undo: |asked, ours, theirs| {
        let (tab, panel) = (
            "<a class=\"tab\" href=\"#activity\">",
            "<section class=\"panel activity\" id=\"activity\"",
        );
        let is = asked.handler == Handler::Landing
            && theirs.body.contains("class=\"shell-few\"")
            && ![tab, panel].iter().any(|part| theirs.body.contains(part));
        is && cut(&mut ours.body, tab, "</a>") && {
            assert!(cut(&mut ours.body, panel, "</section>\n"));
            true
        }
    },
};

pub(crate) const SET_OF_NO_USE: Known = Known {
    name: "the set beside a token use that was never read",
    why: "the program's answer has a place for it, which is empty",
    on: &[Handler::UsageJson],
    undo: |asked, ours, theirs| {
        asked.handler == Handler::UsageJson
            && ours.body.starts_with("{\"age_seconds\":null")
            && cut(&mut theirs.body, ",\"seen\":null", "}")
            && {
                theirs.body.push('}');
                true
            }
    },
};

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

/// Whether `got` begins a sign-in: it leads away with a mark for the browser, as a page
/// of the chat or of a factory's own site does too.
fn begins(got: &Got) -> bool {
    let sets = got.header("set-cookie");
    got.status == 303 && sets.is_some_and(|set| set.contains("<nonce>"))
}

/// Whether the program lets nobody keep its answer to `asked`: a route of the sign-in's
/// that both have, or an answer that begins one.
fn is_nobodys_to_keep(asked: Asked<'_>, ours: &Got, theirs: &Got) -> bool {
    OF_THE_SIGN_IN.contains(&asked.handler) && ours.status != 404 || begins(theirs)
}

/// What no cache keeps of the workshop's, where the program lets one ask again. Never
/// an answer of the sign-in, which the program lets nobody keep either.
fn kept_less(asked: Asked<'_>, ours: &mut Got, theirs: &mut Got) -> bool {
    let own = asked.handler == Handler::Health || ours.status >= 300;
    let own = own && !is_nobodys_to_keep(asked, ours, theirs);
    let is = !matches!(asked.who, Who::Nobody | Who::Visitor)
        && own
        && ours.header("cache-control") == Some(PRIVATE)
        && theirs.header("cache-control") == Some(NO_CACHE);
    if is {
        ours.set("cache-control", NO_CACHE);
    }
    is
}

/// What nobody keeps of the program's sign-in, where the workshop lets one ask again:
/// its own routes, and the way to it that a page of the chat or of a factory's own
/// site answers, with the mark of its browser.
fn kept_by_nobody(asked: Asked<'_>, ours: &mut Got, theirs: &mut Got) -> bool {
    let is = is_nobodys_to_keep(asked, ours, theirs)
        && ours.status == theirs.status
        && ours.header("cache-control") == Some(NO_CACHE)
        && theirs.header("cache-control") == Some(PRIVATE);
    if is {
        ours.set("cache-control", PRIVATE);
    }
    is
}

/// A page of the program without the marks that its pages have and the workshop's
/// do not.
fn unmarked(theirs: &Got) -> Got {
    let mut got = theirs.clone();
    got.runs = false;
    cut_seen(&mut got.body);
    got
}

/// The program's sentence for who may not read a factory.
const EVERY_FACTORY: &str = "This factory's pages are for those who may read its repository or, \
                             where it has none, for the people on its list.";

/// What a press on the milestones of a name without any is answered where the right is
/// known, of the workshop, which is side 0, and of the program.
pub(crate) fn no_milestones(side: usize) -> Got {
    let title = "There is nothing here by that name.";
    [nothing(PRIVATE), refusal(404, PRIVATE, "not-found", title)][side].clone()
}

/// Whether the program says one of its answers to who asks what a factory holds for
/// a person, where the workshop has no such address.
fn held_by_the_program(ours: &mut Got, theirs: &Got) -> bool {
    let kept = ours.header("cache-control").unwrap_or_default().to_owned();
    let was = refusal(
        404,
        &kept,
        "not-found",
        "There is nothing here by that name.",
    );
    let told = |said: &str| {
        let body = serde_json::json!({"held": null, "said": said}).to_string();
        answer(200, PRIVATE, "application/json", body)
    };
    // What a cache may keep is the same of both.
    let refused = |status, kind, title| refusal(status, &kept, kind, title);
    let all = [
        told("What this factory holds for a person was not read."),
        told("What waits for a person is shown for a factory with a chat."),
        refused(
            403,
            "forbidden",
            "Only the factory's allowed labellers may ask this.",
        ),
        refused(
            403,
            "forbidden",
            "GitHub does not let you read the repository",
        ),
        refused(403, "not-a-reader", EVERY_FACTORY),
        refused(503, "unavailable", NOT_REACHED),
        still_checked(),
    ];
    all.into_iter().any(|is| instead(ours, theirs, &was, is))
}

/// How the program may answer otherwise than the workshop. A difference that is
/// not here fails the test, and so does one here that is gone.
const KNOWN: &[Known] = &[
    Known {
        name: "a press on the milestones of a name that has none",
        why: "the workshop answers with the text of a page, of which the page's script \
              could say no more than that the press failed; the program hands on the \
              answer of the calls, whose title the script shows",
        on: &[Handler::PressMilestone],
        undo: |asked, ours, theirs| {
            // Of a name without milestones, by somebody whose right to it is known.
            asked.method == "POST"
                && [OFF, NONE].contains(&asked.of)
                && instead(ours, theirs, &no_milestones(0), no_milestones(1))
        },
    },
    Known {
        name: "what no cache keeps",
        why: "the workshop marks every answer to somebody signed in, and the \
              program its pages and their data and the sign-in: not a refusal \
              or the word that it is there",
        on: &[],
        undo: kept_less,
    },
    Known {
        name: "what nobody keeps of the sign-in",
        why: "an answer of the sign-in, or the address it was asked by, has a code, a \
              state, a nonce or a session in it, so the program lets no browser keep \
              one; the workshop says so to somebody signed in alone",
        on: &[],
        undo: kept_by_nobody,
    },
    Known {
        name: "the chat of no factory",
        why: "the workshop says at once that there is none, and the program \
              leads to the chat's site, which says so",
        on: &[Handler::ChatRedirect],
        undo: |asked, ours, theirs| {
            let to = format!("https://{CHAT}/chat/{NONE}");
            let mut is = nothing(PRIVATE).with("location", &to);
            (is.status, is.body) = (303, String::new());
            asked.of == NONE && instead(ours, theirs, &nothing(PRIVATE), is)
        },
    },
    Known {
        name: "the program's run",
        why: "the program makes one call of a press that a browser sends \
              twice, and knows by its run whether it still has the first",
        on: &[],
        undo: |_, ours, theirs| {
            let differs = theirs.runs && !ours.runs;
            theirs.runs &= !differs;
            differs
        },
    },
    Known {
        name: "the set a page was drawn by",
        why: "the program's script loads the page again when it changes",
        on: &[],
        undo: |_, ours, theirs| !cut_seen(&mut ours.body) && cut_seen(&mut theirs.body),
    },
    Known {
        name: "the set beside the token use",
        why: "the program's file ends with the mark of the rights it was drawn by, \
              as its pages have it in their bar",
        on: &[Handler::UsageJson],
        undo: |asked, _, theirs| {
            asked.handler == Handler::UsageJson && {
                let last = theirs.body.rsplit_once(",\"seen\":\"");
                let is = last.filter(|(_, end)| {
                    let mark = end.strip_suffix("\"}");
                    mark.and_then(Seen::read).is_some()
                });
                let rest = is.map(|(rest, _)| format!("{rest}}}"));
                rest.map(|rest| theirs.body = rest).is_some()
            }
        },
    },
    Known {
        name: "the words of a list",
        why: "industry tells a factory without a repository from another, the program does not",
        on: &[],
        undo: |asked, ours, theirs| {
            let was = "Only this factory's labellers may see its page here: ask one of them.";
            let was = refusal(403, NO_CACHE, "forbidden", was);
            let is = refusal(403, NO_CACHE, "not-a-reader", EVERY_FACTORY);
            asked.of == OFF && instead(ours, theirs, &was, is)
        },
    },
    Known {
        name: "the words of a 403",
        why: "the program has one sentence that is true of every factory",
        on: &[],
        undo: |_, ours, theirs| {
            let own = "Your account cannot read this factory's repository.";
            let was = theirs.body.clone();
            if ours.body.contains(own) {
                theirs.body = was.replacen(EVERY_FACTORY, own, 1);
            }
            was != theirs.body
        },
    },
    Known {
        name: "an origin that is no annex's",
        why: "the workshop's words name Obeya, and the program knows more annexes",
        on: &[Handler::AuthFrame],
        undo: |asked, ours, theirs| {
            asked.handler == Handler::AuthFrame
                && ours.body.contains("the origin is not Obeya's")
                && theirs.body.contains("the origin is not one")
                && {
                    let old = "the origin is not Obeya's";
                    ours.body = ours.body.replacen(old, "the origin is not one", 1);
                    true
                }
        },
    },
    Known {
        name: "the way back of a sign-in",
        why: "the workshop keeps it, and the program's cookie holds it beside the \
              mark of its browser",
        on: &[],
        undo: |asked, ours, theirs| {
            let with = format!("<nonce>.{};", URL_SAFE_NO_PAD.encode(way_back(asked)));
            let mut met = false;
            for (name, value) in &mut ours.headers {
                let whole = value.replacen("<nonce>.;", &with, 1);
                let is = name == "set-cookie" && whole != *value;
                if is && theirs.headers.contains(&(name.clone(), whole.clone())) {
                    *value = whole;
                    met = true;
                }
            }
            met
        },
    },
    Known {
        name: "what a factory holds for a person",
        why: "the page of a factory asks for it, and the program alone has the \
              address; the workshop's page, without an answer, shows no such part. \
              What industry says to the program's call is held by inside_held.rs",
        on: &[Handler::FactoryHeld],
        undo: |asked, ours, theirs| {
            asked.handler == Handler::FactoryHeld && held_by_the_program(ours, theirs)
        },
    },
    Known {
        name: "a sender's call",
        why: "senders ask on the port of their own, and the program says so",
        on: &[Handler::PostMessage, Handler::MessageAnswer],
        undo: |_, ours, theirs| {
            let was = refusal(401, NO_CACHE, "sign-in", "a sender's key is needed");
            instead(ours, theirs, &was, not_for_programs())
        },
    },
    Known {
        name: "a host that is no site",
        why: "the program says in a problem of its own that it has no such site",
        on: &[],
        undo: |asked, ours, theirs| {
            let is = asked.host.starts_with(asked.of) && asked.of != FACTORY;
            is && instead(ours, theirs, &nothing(NO_CACHE), no_site())
        },
    },
];

/// Where the sign-in that `asked` begins leads back to, by the workshop's own rule.
fn way_back(asked: Asked<'_>) -> String {
    let (path, query) = asked.path.split_once('?').unwrap_or((asked.path, ""));
    if asked.handler != Handler::AuthSignin {
        return workshop_auth::back_of(Some(path));
    }
    let back = query.split('&').find_map(|part| part.strip_prefix("back="));
    workshop_auth::back_of(back.and_then(workshop_auth::unform).as_deref())
}

/// Takes the first piece of `body` from `start` to the `end` after it out, and
/// says whether it was there.
fn cut(body: &mut String, start: &str, end: &str) -> bool {
    let at = body.find(start);
    let to = at.and_then(|at| Some(at + body[at..].find(end)? + end.len()));
    at.zip(to).map(|(at, to)| body.drain(at..to)).is_some()
}

/// Every way in which a test changes the answer `got` to see whether the change
/// would be found: what it says, and each header gone and saying something else.
fn others(got: &Got) -> Vec<(String, Got)> {
    let mut all = Vec::new();
    let mut other = |what: String, change: &dyn Fn(&mut Got)| {
        let mut changed = got.clone();
        change(&mut changed);
        if changed != *got {
            all.push((what, changed));
        }
    };
    other("status".to_owned(), &|got| got.status = 500);
    other("words after the body".to_owned(), &|got| got.body += "told");
    other("other words".to_owned(), &|got| {
        got.body = "told".to_owned();
    });
    other("no body".to_owned(), &|got| got.body.clear());
    let cookie = ("set-cookie".to_owned(), "a=b; Path=/".to_owned());
    other("a cookie".to_owned(), &|got| {
        got.headers.push(cookie.clone());
        got.headers.sort();
    });
    for (n, (name, _)) in got.headers.iter().enumerate() {
        other(format!("no {name}"), &|got| drop(got.headers.remove(n)));
        other(format!("another {name}"), &|got| {
            got.headers[n].1 = "public".to_owned();
        });
    }
    all
}

/// Takes the known differences out of the two answers to `asked`, those of every test
/// and those of `aside`, and names the ones that were there.
pub(crate) fn settled(
    asked: Asked<'_>,
    aside: &[&'static Known],
    ours: &mut Got,
    theirs: &mut Got,
) -> BTreeSet<&'static str> {
    let all = KNOWN.iter().chain(aside.iter().copied());
    let met = all.filter(|known| known.undone(asked, ours, theirs));
    met.map(|known| known.name).collect()
}

/// What the answer of `handler` counts by the clock, in whole seconds: how old the
/// queue is, and how long each row has waited. No other answer counts anything.
fn counted(handler: Handler) -> Option<&'static str> {
    match handler {
        Handler::Queue => Some("\"age\":"),
        Handler::Waits => Some("\"waiting\":"),
        _ => None,
    }
}

/// `body` in the pieces between its ages, and the ages: the numbers after `name`.
fn ages<'a>(body: &'a str, name: &str) -> (Vec<&'a str>, Vec<u64>) {
    let (mut pieces, mut all, mut rest) = (Vec::new(), Vec::new(), body);
    while let Some(at) = rest.find(name) {
        let (before, after) = rest.split_at(at + name.len());
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        pieces.push(before);
        all.extend(after[..digits].parse::<u64>());
        rest = &after[digits..];
    }
    pieces.push(rest);
    (pieces, all)
}

/// Whether two answers of `handler`, the workshop's and then the program's, are the
/// same but for ages, each of which is one second more in the second at most.
fn a_second_apart(handler: Handler, ours: &str, theirs: &str) -> bool {
    let Some(name) = counted(handler) else {
        return false;
    };
    let [ours, theirs] = [ours, theirs].map(|body| ages(body, name));
    let mut all = ours.1.iter().zip(&theirs.1);
    ours.0 == theirs.0
        && ours.1.len() == theirs.1.len()
        && all.all(|(ours, theirs)| (*ours..=ours + 1).contains(theirs))
}

/// Whether the second of three answers of `handler`, asked one after the other, has
/// no age that is not between those of the first and the last: the clock went on,
/// and nothing else is different.
fn between(handler: Handler, asked: [&str; 3]) -> bool {
    let Some(name) = counted(handler) else {
        return false;
    };
    let [first, theirs, then] = asked.map(|body| ages(body, name));
    let same = first.0 == theirs.0 && theirs.0 == then.0;
    let counts = [&first, &theirs, &then].map(|(_, all)| all.len());
    let mut all = first.1.iter().zip(&theirs.1).zip(&then.1);
    same && counts[0] == counts[1]
        && counts[1] == counts[2]
        && all.all(|((first, age), then)| (first..=then).contains(&age))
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

/// The two in front of one workshop, and what was found of them.
pub(crate) struct Both {
    pub(crate) who: Who,
    pub(crate) r: Rig,
    pub(crate) program: Program,
    /// The session on the workshop's landing site, and on the program's.
    landing: [String; 2],
    pub(crate) asked: usize,
    /// The differences that were met, and where.
    pub(crate) met: Met,
    /// The kinds of answers that [`Both::nothing_hides`] looked at.
    looked: BTreeSet<String>,
    pub(crate) wrong: String,
    /// What a call that sends something sends.
    pub(crate) says: &'static str,
    /// The differences that the state of this test alone meets.
    pub(crate) aside: &'static [&'static Known],
    /// The two answers to the plain question, where the next one is the same but for
    /// what a known difference is about.
    pub(crate) plain: Option<[Got; 2]>,
}

impl Both {
    pub(crate) async fn of(who: Who) -> Both {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        let w = Workshop::read().await;
        if who == Who::Operator {
            // Lines that did not read, which both are to count.
            let mut used = fixture("usage.json");
            used["unreadable"] = serde_json::json!(2);
            let used = serde_json::from_value(used).unwrap();
            w.0.app.set_usage(used, NOW - 20).unwrap();
        }
        Both::in_front_of(w, who, copies).await
    }

    /// The two in front of a workshop in `state`.
    pub(crate) async fn at(who: Who, state: State) -> Both {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        Both::in_front_of(Workshop::at(state).await, who, copies).await
    }

    /// The two in front of `w`, with the copies of the annexes' views in
    /// `copies`.
    pub(crate) async fn in_front_of(
        w: (Workshop, String),
        who: Who,
        copies: &std::path::Path,
    ) -> Both {
        Both::by(w, who, copies, SignsIn::Provider).await
    }

    /// The same, where `signs_in` answers the program.
    pub(crate) async fn by(
        w: (Workshop, String),
        who: Who,
        copies: &std::path::Path,
        signs_in: SignsIn,
    ) -> Both {
        Both::over((w, true), who, copies, signs_in).await
    }

    /// [`Both::of`], where the workshop has a way to the code host for the factory
    /// only if that is `reached`.
    async fn reached(who: Who, reached: bool) -> Both {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        let w = Workshop::read().await;
        Both::over((w, reached), who, copies, SignsIn::Provider).await
    }

    async fn over(
        (w, reached): ((Workshop, String), bool),
        who: Who,
        copies: &std::path::Path,
        signs_in: SignsIn,
    ) -> Both {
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
        let landing = [r.cookie.clone(), program.sign_in().await];
        Both {
            who,
            r,
            program,
            landing,
            asked: 0,
            met: BTreeSet::new(),
            looked: BTreeSet::new(),
            wrong: String::new(),
            says: "{}",
            aside: &[],
            plain: None,
        }
    }

    pub(crate) fn addrs(&self) -> [SocketAddr; 2] {
        [self.r.w.addr, self.program.addr]
    }

    /// The cookies of who asks on `site`, of the one and the other. None for
    /// nobody.
    pub(crate) async fn cookies(&self, site: Site) -> [Option<String>; 2] {
        self.cookies_of(site, FACTORY).await
    }

    /// The same on the site of the factory `f`, where it has one of its own.
    pub(crate) async fn cookies_of(&self, site: Site, f: &str) -> [Option<String>; 2] {
        match self.who {
            Who::Nobody | Who::Visitor => [None, None],
            _ => self.sessions_of(site, f).await,
        }
    }

    /// The cookies of [`PERSON`] on `site` of the factory `f`, of the one and the
    /// other.
    async fn sessions_of(&self, site: Site, f: &str) -> [Option<String>; 2] {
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
                // Its pages open for a visitor, whom they send to no sign-in.
                Site::Host if self.who == Who::Guest => return [None, None],
                _ => session_on(addr, &host(site, f), landing, path).await,
            });
        }
        all
    }

    /// The cookies of somebody signed in on each site, of [`FACTORY`]'s own too where
    /// its pages open for a visitor and send nobody to the sign-in.
    pub(crate) async fn signed_in(&self) -> [[Option<String>; 2]; 3] {
        let mut all = Vec::new();
        for site in Site::ALL {
            let mut cookies = self.cookies(site).await;
            if site == Site::Host && self.who == Who::Guest {
                for (n, addr) in self.addrs().into_iter().enumerate() {
                    let at = host(site, FACTORY);
                    let landing = &self.landing[n];
                    cookies[n] = Some(session_on(addr, &at, landing, "/auth/signin").await);
                }
            }
            all.push(cookies);
        }
        all.try_into().unwrap()
    }

    /// Asks both for `route` of `site`, of the factory `f`, and keeps how the
    /// answers differ.
    async fn ask(&mut self, (site, f): (Site, &str), route: &Route, cookies: &[Option<String>; 2]) {
        let (method, path) = request_of(route, f);
        let asked = (route.handler, method, path.as_str());
        self.ask_at((site, f), asked, cookies, &[]).await;
    }

    /// The same for the path `path` of a route, with `more` headers. Gives the
    /// workshop's answer and the program's as they came.
    pub(crate) async fn ask_at(
        &mut self,
        (site, f): (Site, &str),
        (handler, method, path): (Handler, &str, &str),
        cookies: &[Option<String>; 2],
        more: &[(&str, &str)],
    ) -> [Got; 2] {
        let at = host(site, f);
        self.ask_on((&at, f), (handler, method, path), cookies, more)
            .await
    }

    /// The answer of one `side` alone to a press at `path` of `site` that says `says`,
    /// by a page of [`PERSON`]'s.
    pub(crate) async fn press(
        &self,
        (side, site): (usize, Site),
        path: &str,
        cookie: &Option<String>,
        says: &'static str,
    ) -> Got {
        let asked = ("POST", host(site, FACTORY), path);
        self.ask_one(side, asked, cookie, says).await
    }

    /// The answer of one `side` alone to `method` at `path` of the host `at`, as a page
    /// of [`PERSON`]'s asks it.
    pub(crate) async fn ask_one(
        &self,
        side: usize,
        (method, at, path): (&str, String, &str),
        cookie: &Option<String>,
        says: &'static str,
    ) -> Got {
        let origin = format!("https://{at}");
        let mut with = vec![
            ("origin", origin.as_str()),
            ("content-type", "application/json"),
            ("x-viewer", "w0123456789abcdef01234567"),
        ];
        with.extend(of_its_person(method, cookie));
        let asked = (method, at.as_str(), path);
        ask_saying(self.addrs()[side], asked, &with, says).await.got
    }

    /// Has the landing page drawn by both for somebody signed in: the models
    /// get their colours with it, and a visitor is not given that page.
    pub(crate) async fn colours(&self) {
        let at = host(Site::Landing, FACTORY);
        for (cookie, addr) in self.landing.iter().zip(self.addrs()) {
            let got = ask(addr, ("GET", &at, "/"), &[("cookie", cookie)]).await;
            assert_eq!(got.status, 200, "{got:?}");
        }
    }

    /// The same on the host `at`.
    pub(crate) async fn ask_on(
        &mut self,
        (at, f): (&str, &str),
        (handler, method, path): (Handler, &str, &str),
        cookies: &[Option<String>; 2],
        more: &[(&str, &str)],
    ) -> [Got; 2] {
        let asked = (handler, method, [path, path]);
        let two = self.ask_each((at, f), asked, cookies, more).await;
        two.map(|came| came.got)
    }

    /// The same, where each side is asked by its own of `paths`, which name what
    /// that side made up. Of `more` a header with no value is not sent at all. Whatever
    /// does more than read names its person, as each page of theirs does.
    pub(crate) async fn ask_each(
        &mut self,
        (at, f): (&str, &str),
        (handler, method, paths): (Handler, &str, [&str; 2]),
        cookies: &[Option<String>; 2],
        more: &[(&str, &str)],
    ) -> [Came; 2] {
        let who = self.who;
        let path = paths[0];
        let origin = format!("https://{at}");
        let mut two = Vec::new();
        for (n, addr) in self.addrs().into_iter().enumerate() {
            let (cookie, path) = (&cookies[n], paths[n]);
            let mut with = vec![
                ("origin", origin.as_str()),
                ("content-type", "application/json"),
                ("x-viewer", "w0123456789abcdef01234567"),
            ];
            with.extend(of_its_person(method, cookie));
            with.retain(|(name, _)| more.iter().all(|(other, _)| other != name));
            with.extend(more.iter().filter(|(_, value)| !value.is_empty()));
            two.push(ask_saying(addr, (method, at, path), &with, self.says).await);
            // A second may turn between the two questions. Then the program's age is one
            // more. The workshop is asked again, and it has to be between its two answers.
            if let [ours, theirs] = &mut two[..]
                && method == "GET"
                && ours.got.body != theirs.got.body
                && a_second_apart(handler, &ours.got.body, &theirs.got.body)
            {
                if let (Some(ours), Some(theirs)) = (&cookies[0], &cookies[1]) {
                    let theirs = ("cookie", theirs.as_str());
                    with.retain(|header| *header != theirs);
                    with.push(("cookie", ours));
                }
                let addr = self.r.w.addr;
                let then = ask_saying(addr, (method, at, path), &with, self.says).await;
                let [first, last] = [&ours.got.body, &then.got.body];
                if between(handler, [first, &theirs.got.body, last]) {
                    ours.got.body.clone_from(&theirs.got.body);
                }
            }
        }
        for (came, path) in two.iter_mut().zip(paths) {
            // A page may name the address it was asked by.
            let made_up = path.split_once("state=").filter(|_| paths[0] != paths[1]);
            if let Some((_, state)) = made_up {
                came.got.body = came.got.body.replace(state, "<state>");
            }
        }
        let came: [Came; 2] = two.try_into().unwrap();
        let [mut ours, mut theirs] = came.each_ref().map(|came| came.got.clone());
        self.asked += 1;
        let asked = Asked {
            who,
            handler,
            method,
            host: at,
            of: f,
            // The program's own way back is in its cookie.
            path: paths[1],
            plain: self.plain.as_ref(),
        };
        let met = settled(asked, self.aside, &mut ours, &mut theirs);
        let hidden = match met.is_empty() || ours != theirs {
            true => String::new(),
            false => Both::nothing_hides(&mut self.looked, asked, self.aside, (&came, &met)),
        };
        self.wrong += &hidden;
        self.met
            .extend(met.into_iter().map(|name| (name, format!("{handler:?}"))));
        if ours != theirs {
            let said = difference(&ours, &theirs);
            let _ = write!(self.wrong, "{who:?}: {method} {at}{path}\n{said}");
        }
        came
    }

    /// Behind the differences `met` between the two answers `came` no other can hide:
    /// whatever else the program's answer said, it would be a difference. Each kind of
    /// answer is looked at once. Gives what would not be found.
    fn nothing_hides(
        looked: &mut BTreeSet<String>,
        asked: Asked<'_>,
        aside: &[&'static Known],
        (came, met): (&[Came; 2], &BTreeSet<&'static str>),
    ) -> String {
        let Asked { who, handler, .. } = asked;
        let (method, at, path) = (asked.method, asked.host, asked.path);
        let [ours, theirs] = came.each_ref().map(|came| &came.got);
        let (from, to) = (ours.status, theirs.status);
        let mut out = String::new();
        if !looked.insert(format!("{who:?} {handler:?} {method} {from} {to} {met:?}")) {
            return out;
        }
        for (what, mut other) in others(theirs) {
            let mut ours = ours.clone();
            let also = settled(asked, aside, &mut ours, &mut other);
            // One of them alone may be what is changed.
            if ours == other && also.is_superset(met) {
                let _ = writeln!(
                    out,
                    "{who:?}: {method} {at}{path}: {what} would hide behind {met:?}"
                );
            }
        }
        out
    }
}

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

/// Nobody keeps an answer of the program's sign-in, whoever asks and whatever it says,
/// nor one by which a page begins a sign-in. Each side is held to its own header, since
/// two that are the same can both be wrong: the workshop lets nobody keep what it says
/// to somebody signed in, and has nobody signed in ask again.
#[tokio::test]
async fn an_answer_of_the_sign_in_has_the_header_it_must_have_at_each() {
    let mut wrong = String::new();
    for who in [Who::Nobody, Who::Operator] {
        let mut both = Both::of(who).await;
        let (mut own, mut begun, mut led) = (BTreeSet::new(), 0, 0);
        for site in Site::ALL {
            for route in core_routes(site) {
                let page = [Handler::ChatPage, Handler::HostTicketPage].contains(&route.handler);
                let of_it = OF_THE_SIGN_IN.contains(&route.handler);
                if !(of_it || page && who == Who::Nobody) {
                    continue;
                }
                let (method, path) = request_of(&route, FACTORY);
                let asked = (route.handler, method, &*path);
                let cookies = both.cookies(site).await;
                let [ours, theirs] = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
                if of_it {
                    own.insert(format!("{:?}", route.handler));
                } else {
                    assert!(begins(&theirs), "{site:?} {path}: {theirs:?}");
                    begun += 1;
                }
                led += usize::from(theirs.status == 303);
                // It ends the sign-in of every site.
                if route.handler == Handler::AuthSignout {
                    both.program.stop().await;
                    both = Both::of(who).await;
                }
                let must = match who {
                    Who::Nobody => [NO_CACHE, PRIVATE],
                    _ => [PRIVATE, PRIVATE],
                };
                for (got, must) in [ours, theirs].iter().zip(must) {
                    if got.header("cache-control") != Some(must) || got.header("etag").is_some() {
                        let _ = writeln!(wrong, "{who:?} {site:?} {path}, not {must}: {got:?}");
                    }
                }
            }
        }
        assert_eq!(own.len(), OF_THE_SIGN_IN.len(), "{own:?}");
        assert_eq!(begun, if who == Who::Nobody { 4 } else { 0 });
        assert!(led > 0, "{who:?} was led nowhere");
        both.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[tokio::test]
async fn every_route_is_answered_the_same_by_both() {
    let mut met = BTreeSet::new();
    let (mut wrong, mut asked) = (String::new(), 0);
    for who in [
        Who::Operator,
        Who::Stranger,
        Who::Guest,
        Who::Nobody,
        Who::Visitor,
    ] {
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
    let gone: Vec<_> = KNOWN.iter().filter_map(|known| known.gone(&met)).collect();
    assert!(gone.is_empty(), "take these off the list: {gone:#?}");
    assert!(asked > 200, "only {asked} were asked");
}

/// Nobody signed in has the chat of a public repository from either of the two:
/// each address of it answers as that of a private one does. What a public
/// repository shows to anybody, both show.
#[tokio::test]
async fn the_chat_of_a_public_repository_wants_a_sign_in_of_both() {
    use Handler::{
        ChatPage, ChatRedirect, Events, FactoryHeld, Lines, Queue, TicketEvents, TicketJson, Waits,
    };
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
            let persons = chat || matches!(route.handler, FactoryHeld | TicketJson | TicketEvents);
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
    assert_eq!((shut, open), (13, 10));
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
pub(crate) fn know_the_second(both: &Both) {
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

/// An age is one that counted on between the two asks, or a difference.
#[test]
fn an_age_is_let_through_only_between_two_answers() {
    let of = |n: u64| format!("[{{\"issue\":7,\"waiting\":{n}}}]");
    let between = |all: [&str; 3]| between(Handler::Waits, all);
    assert!(between([&of(0), &of(1), &of(1)]));
    assert!(between([&of(0), &of(0), &of(1)]));
    for (first, theirs, then) in [(0, 1, 0), (1, 0, 1), (0, 2, 1)] {
        assert!(!between([&of(first), &of(theirs), &of(then)]));
    }
    assert!(!between([
        &of(0),
        "[{\"issue\":7,\"waiting\":null}]",
        &of(1)
    ]));
}

/// The program is asked second, so its age may be one second more, and not two, nor
/// less. All else is the same, and an answer that counts nothing is so whole.
#[test]
fn an_age_is_one_second_more_at_most() {
    let of = |age: &str, held: u8| format!("{{{age}\"held\":{held},\"waiting\":3}}");
    let was = of("\"age\":1,", 5);
    let is = |handler, theirs: &str| a_second_apart(handler, &was, theirs);
    assert!(is(Handler::Queue, &was));
    assert!(is(Handler::Queue, &of("\"age\":2,", 5)));
    for (age, held) in [
        ("\"age\":3,", 5),
        ("\"age\":0,", 5),
        ("\"age\":2,", 6),
        ("\"age\":null,", 5),
        ("", 5),
    ] {
        assert!(!is(Handler::Queue, &of(age, held)), "{age} {held}");
    }
    let waits = was.replace("\"waiting\":3", "\"waiting\":4");
    assert!(!is(Handler::Queue, &waits));
    assert!(is(Handler::Waits, &waits));
    for other in [Handler::Waits, Handler::Lines, Handler::UsageJson] {
        assert!(!is(other, &of("\"age\":2,", 5)), "{other:?}");
    }
}
