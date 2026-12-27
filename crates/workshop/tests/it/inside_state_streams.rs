//! What the streams of the workshop and of the Interface's program say after
//! their first event: the state of the factory changes under both, and each
//! must come to say the same of it. No wait is for a time: a stream is read
//! until it has said the change.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use http_body_util::BodyExt;
use hyper::body::Incoming;
use interface_pages::routes::{Handler, Site};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use workshop_sessions::{Kind, Line};
use workshop_sync::BoardChange as Change;

use crate::inside::PERSON;
use crate::inside_public::send;
use crate::inside_reads::set_live;
use crate::inside_routes::{Asked, Both, Got, Who, host, settled};
use crate::inside_states::{NASTY, queue_of, with_floors};
use crate::ports_fake;
use crate::support::{FACTORY, REPO};
use crate::ticket_page::{comment, hold_comment, issue};

/// Longer than any of these waits takes when all is well.
const SOON: Duration = Duration::from_secs(10);
const TICKET: u64 = 9;
/// Longer than any row of these tests has waited, in seconds: each test makes its own.
const WAITED_MAX: u64 = 600;

/// A stream as a page holds it: the last of each part, and every line.
struct Heard {
    body: Incoming,
    held: String,
    parts: BTreeMap<String, String>,
}

impl Heard {
    async fn open(addr: SocketAddr, at: &str, path: &str, cookie: Option<&str>) -> Heard {
        let stream = TcpStream::connect(addr).await.unwrap();
        let cookie: Vec<_> = cookie.iter().map(|c| ("cookie", *c)).collect();
        let empty = http_body_util::Empty::<bytes::Bytes>::new();
        let got = send(stream, ("GET", at, path), &cookie, empty).await;
        assert_eq!(got.status(), 200, "{at}{path}");
        assert_eq!(got.headers()["content-type"], "text/event-stream");
        Heard {
            body: got.into_body(),
            held: String::new(),
            parts: BTreeMap::new(),
        }
    }

    /// The next piece that came, kept.
    async fn more(&mut self) {
        let piece = self.body.frame().await.expect("the stream is open");
        let piece = piece.unwrap().into_data().unwrap();
        self.held.push_str(std::str::from_utf8(&piece).unwrap());
        while let Some(end) = self.held.find("\n\n") {
            let event: String = self.held.drain(..end + 2).collect();
            let of = |name: &str| event.lines().find_map(|l| l.strip_prefix(name));
            let Some(name) = of("event: ") else {
                assert!(event.starts_with(':'), "{event}");
                continue;
            };
            // Each line of the chat is a part of its own.
            let name = name.to_owned()
                + of("id: ")
                    .map(|id| format!(" {id}"))
                    .as_deref()
                    .unwrap_or("");
            self.parts.insert(name, event);
        }
    }

    fn whole(&self) -> String {
        self.parts.values().map(String::as_str).collect()
    }
}

/// The two streams of one address, from the workshop and from the program.
struct Two {
    who: Who,
    handler: Handler,
    at: String,
    path: String,
    heard: [Heard; 2],
    /// Since when they may have been drawn.
    began: Instant,
    /// Which parts came at all.
    said: String,
}

impl Two {
    async fn open(both: &Both, who: Who, site: Site, handler: Handler, path: &str) -> Two {
        let at = host(site, FACTORY);
        let cookies = both.cookies(site).await;
        let [ours, theirs] = both.addrs();
        let began = Instant::now();
        let heard = [
            Heard::open(ours, &at, path, cookies[0].as_deref()).await,
            Heard::open(theirs, &at, path, cookies[1].as_deref()).await,
        ];
        Two {
            who,
            handler,
            at,
            path: path.to_owned(),
            heard,
            began,
            said: String::new(),
        }
    }

    /// How the two differ now, but for what is known.
    fn differ(&self) -> Option<String> {
        let got = |heard: &Heard| Got {
            status: 200,
            headers: Vec::new(),
            body: ageless(&heard.whole()),
            runs: false,
        };
        let [ours, theirs] = &self.heard;
        let (mut ours, mut theirs) = (got(ours), got(theirs));
        // What the program's stream says of its own, once: by which rights it
        // was drawn.
        theirs.body = without(&theirs.body, "seen");
        let asked = Asked {
            who: self.who,
            handler: self.handler,
            method: "GET",
            host: &self.at,
            of: FACTORY,
            path: &self.path,
            plain: None,
        };
        settled(asked, &[], &mut ours, &mut theirs);
        if ours.body == theirs.body {
            return self.waited_apart();
        }
        Some({
            let (ours, theirs): (Vec<_>, Vec<_>) =
                (ours.body.chars().collect(), theirs.body.chars().collect());
            let same = ours.iter().zip(&theirs).take_while(|(a, b)| a == b).count();
            let near = |of: &[char]| -> String {
                let from = of.iter().skip(same.saturating_sub(120));
                from.take(240).collect()
            };
            format!("workshop: {}\nprogram:  {}", near(&ours), near(&theirs))
        })
    }

    /// How long the rows of the chat have waited, where the two do not agree on it.
    /// Each stream counts by its own clock at the moment it draws, so they may be
    /// apart by the seconds these streams have been open, and one for the rounding.
    fn waited_apart(&self) -> Option<String> {
        let [ours, theirs] = self.heard.each_ref().map(|h| waited(&h.whole()));
        let open = self.began.elapsed().as_secs() + 1;
        let agree = |(a, b): (&u64, &u64)| a.abs_diff(*b) <= open && *a.max(b) < WAITED_MAX;
        let all = ours.len() == theirs.len() && ours.iter().zip(&theirs).all(agree);
        (!all).then(|| format!("waiting, workshop: {ours:?}\nwaiting, program:  {theirs:?}"))
    }

    /// Each says `word`, and then the same as the other.
    async fn say(&mut self, what: &str, word: &str) {
        let same = async {
            while !self.heard.iter().all(|h| h.whole().contains(word)) || self.differ().is_some() {
                let [ours, theirs] = &mut self.heard;
                tokio::select! {
                    () = ours.more() => {}
                    () = theirs.more() => {}
                }
            }
        };
        if tokio::time::timeout(SOON, same).await.is_err() {
            let has = self.heard.each_ref().map(|h| h.whole().contains(word));
            let differ = self.differ();
            let (who, at, path) = (self.who, &self.at, &self.path);
            panic!(
                "{who:?} {at}{path}, {what}: {word:?} said {has:?}\n{}",
                differ.unwrap_or_default()
            );
        }
        self.said += &self.heard[1].whole();
    }

    fn met(&self, words: &[&str]) {
        let gone: Vec<_> = words.iter().filter(|w| !self.said.contains(**w)).collect();
        assert!(gone.is_empty(), "no event has {gone:#?}");
    }
}

/// `whole` without the event `name`.
fn without(whole: &str, name: &str) -> String {
    let head = format!("event: {name}\n");
    let events = whole.split_inclusive("\n\n");
    events.filter(|e| !e.starts_with(&head)).collect()
}

/// `whole` without how old each thing was, and how long each row had waited, when it
/// was said.
fn ageless(whole: &str) -> String {
    let mut out = whole.to_owned();
    for name in ["\"age\":", "\"waiting\":"] {
        let mut parts = out.split(name);
        let mut less = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            less += name;
            less += part.trim_start_matches(|c: char| c.is_ascii_digit());
        }
        out = less;
    }
    out
}

/// How long each row of `whole` had waited, in seconds.
fn waited(whole: &str) -> Vec<u64> {
    let rows = whole.split("\"waiting\":").skip(1);
    rows.map(|row| {
        let end = row.find(|c: char| !c.is_ascii_digit());
        let digits = &row[..end.unwrap_or(row.len())];
        // What is no such number is as wrong as one that is too long.
        digits.parse().unwrap_or(u64::MAX)
    })
    .collect()
}

/// The chat of a factory: each kind of line, the queue as it moves and as it
/// stands, what waits, and who is here and has control.
#[tokio::test]
async fn the_chat_s_stream_goes_on_the_same_from_both() {
    for who in [Who::Operator, Who::Reader] {
        let both = with_floors(who).await;
        let r = &both.r;
        let app = &r.w.app;
        let viewer = "w0123456789abcdef01234567";
        let path = format!("/api/{FACTORY}/events?viewer={viewer}&tail=50");
        let mut two = Two::open(&both, who, Site::Chat, Handler::Events, &path).await;
        two.say("the first events", "\"here\":1").await;
        two.say("the last lines", "\"text\":\"two\"").await;
        for (n, kind) in [
            Kind::Millwright,
            Kind::Admin,
            Kind::Factory,
            Kind::Folded,
            Kind::Working,
            Kind::Question,
            Kind::Note,
            Kind::Sender,
        ]
        .into_iter()
        .enumerate()
        {
            let line = Line {
                kind,
                text: format!("{NASTY} {n}"),
                links: vec![format!("https://github.com/{REPO}/issues/{TICKET}?{NASTY}")],
                at: 1_793_800_000,
                from: Some(PERSON.to_owned()),
            };
            app.board().append(&r.w.store, FACTORY, &line).unwrap();
        }
        two.say("a line of each kind", "\u{e4} 7").await;
        app.synced(FACTORY, queue_of(|n| format!("moved {n}")), vec![9])
            .await
            .unwrap();
        two.say("the queue moved", "moved 11").await;
        app.board().paused(FACTORY, format!("the board: {NASTY}"));
        two.say("the queue stands", "\"paused\":\"the board: ")
            .await;
        app.synced(FACTORY, queue_of(|n| format!("again {n}")), vec![9])
            .await
            .unwrap();
        two.say("the queue goes on", "\"paused\":null").await;
        let text = format!(
            "What waits:\n\n- #9 https://github.com/{REPO}/pull/9 zebra \"'&amp; choices: a & b | Not yet\n"
        );
        let mut held = workshop_sessions::Keep::waits(&*r.w.store, FACTORY).unwrap();
        held.record(workshop_sessions::waits_of(&text, net::now()));
        workshop_sessions::Keep::set_waits(&*r.w.store, FACTORY, &held).unwrap();
        let _ = app.board().changes.send(Change::Waits(FACTORY.to_owned()));
        two.say("something waits", "Not yet").await;
        {
            let tab = &app.board().tabs[FACTORY];
            let mut presence = tab.presence.lock().unwrap();
            presence.join("wother", net::now());
            presence.take("wother", net::now());
        }
        let _ = app
            .board()
            .changes
            .send(Change::Presence(FACTORY.to_owned()));
        two.say("another window takes control", "\"holder\":\"Viewer 2\"")
            .await;
        two.met(&["\"here\":2", "event: activity"]);
        drop(two);
        assert!(both.wrong.is_empty());
        both.program.stop().await;
    }
}

/// A ticket's four parts, after a change of each of them.
#[tokio::test]
async fn a_ticket_s_stream_goes_on_the_same_from_both() {
    use queue::ticket::NEEDS_PERSON;
    for who in [Who::Operator, Who::Reader] {
        let both = with_floors(who).await;
        let r = &both.r;
        let app = &r.w.app;
        app.issues_fresh_for(-1);
        let moved = |v: &Value| {
            ports_fake::replace(&r.world, v);
            *app.board().floor_read.lock().unwrap() = Default::default();
            app.tickets_changed(FACTORY, &[TICKET]);
        };
        let made = |title: &str, labels: &[&str], comments: Vec<Value>| {
            let mut v = issue(TICKET, labels, comments);
            v["title"] = json!(format!("{NASTY} {title}"));
            v
        };
        let hold = hold_comment(PERSON, "not before the fair", &[]);
        for (site, handler, path) in [
            (
                Site::Chat,
                Handler::TicketEvents,
                format!("/api/{FACTORY}/ticket/{TICKET}/events"),
            ),
            (
                Site::Host,
                Handler::TicketEvents,
                format!("/api/ticket/{TICKET}/events"),
            ),
        ] {
            moved(&made("first", &["tehas:ready"], vec![]));
            let mut two = Two::open(&both, who, site, handler, &path).await;
            two.say("the first parts", "first").await;
            let word = vec![comment("person-2", &format!("a word {NASTY}"))];
            moved(&made("second", &["tehas:ready"], word.clone()));
            two.say("a comment", "a word").await;
            moved(&made(
                "runs",
                &["tehas:ready", "tehas:running"],
                word.clone(),
            ));
            two.say("a cycle runs", "runs").await;
            moved(&made("asks", &["tehas:question"], word.clone()));
            two.say("a question", "asks").await;
            moved(&made("stopped", &[NEEDS_PERSON], word.clone()));
            two.say("it stopped", "stopped").await;
            moved(&made("held", &[], vec![comment(PERSON, &hold)]));
            two.say("a hold", "not before the fair").await;
            let mut over = made("over", &[], word);
            over["state"] = json!("CLOSED");
            over["stateReason"] = json!("COMPLETED");
            moved(&over);
            two.say("closed", "over").await;
            two.met(&[
                "event: head",
                "event: chat",
                "event: logbook",
                "event: progress",
            ]);
        }
        both.program.stop().await;
    }
}

/// The numbers of the token panel as they come, on the landing page and on a
/// factory's.
#[tokio::test]
async fn the_live_numbers_go_on_the_same_from_both() {
    for who in [Who::Operator, Who::Reader, Who::Visitor] {
        let mut both = Both::of(who).await;
        // The stream goes on from a page, which the models get their colours
        // with.
        set_live(&both.r.w.app, 1);
        let cookies = both.cookies(Site::Landing).await;
        let page = (Handler::Landing, "GET", "/");
        both.ask_at((Site::Landing, FACTORY), page, &cookies, &[])
            .await;
        let app = &both.r.w.app;
        for (handler, path) in [
            (Handler::LandingLive, "/live".to_owned()),
            (Handler::FactoryLive, format!("/factory/{FACTORY}/live")),
        ] {
            // Everybody's numbers are for whoever is signed in.
            if handler == Handler::LandingLive && who == Who::Visitor {
                continue;
            }
            set_live(app, 1);
            let mut two = Two::open(&both, who, Site::Landing, handler, &path).await;
            let all = if handler == Handler::LandingLive {
                2
            } else {
                1
            };
            for n in [1, 3, 1_234_567] {
                set_live(app, n);
                let word = match n {
                    1_234_567 => format!(
                        "{} requests",
                        if all == 2 { "2,469,134" } else { "1,234,567" }
                    ),
                    n => format!("now, {} request", all * n),
                };
                two.say("a second", &word).await;
            }
        }
        both.program.stop().await;
    }
}
