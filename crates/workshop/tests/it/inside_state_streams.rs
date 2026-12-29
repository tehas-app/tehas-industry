//! What the streams of the Interface's program over this workshop say after their
//! first event: the state of the factory changes, and each must come to say it. No
//! wait is for a time: a stream is read until it has said the change. What it holds
//! then is recorded, for the chat and for a ticket.

use std::collections::BTreeMap;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::body::Incoming;
use interface_pages::routes::Site;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use workshop_sessions::{Kind, Line};
use workshop_sync::BoardChange as Change;

use crate::doors::send;
use crate::inside::PERSON;
use crate::inside_reads::set_live;
use crate::inside_recorded::{Recorded, said};
use crate::inside_routes::{Front, Who, host};
use crate::inside_states::{NASTY, queue_of, with_floors};
use crate::ports_fake;
use crate::support::{FACTORY, REPO};
use crate::ticket_page::{comment, hold_comment, issue};

/// Longer than any of these waits takes when all is well.
const SOON: Duration = Duration::from_secs(10);
const TICKET: u64 = 9;

/// A stream as a page holds it: the last of each part, and every line.
struct Heard {
    who: Who,
    path: String,
    body: Incoming,
    held: String,
    parts: BTreeMap<String, String>,
    /// The number of each line of the chat, in the order they came.
    lines: Vec<u64>,
    /// The name of each part, in the order they first came.
    order: Vec<String>,
    /// Which parts came at all.
    said: String,
}

/// The recording of a test, and what it holds so far.
type Held = (Option<Recorded>, Recorded);

impl Heard {
    async fn open(front: &Front, site: Site, path: &str) -> Heard {
        let at = host(site, FACTORY);
        let cookie = front.cookie(site).await;
        let stream = TcpStream::connect(front.addr()).await.unwrap();
        let cookie: Vec<_> = cookie.iter().map(|c| ("cookie", c.as_str())).collect();
        let empty = http_body_util::Empty::<bytes::Bytes>::new();
        let got = send(stream, ("GET", &at, path), &cookie, empty).await;
        assert_eq!(got.status(), 200, "{at}{path}");
        assert_eq!(got.headers()["content-type"], "text/event-stream");
        Heard {
            who: front.who,
            path: format!("{at}{path}"),
            body: got.into_body(),
            held: String::new(),
            parts: BTreeMap::new(),
            lines: Vec::new(),
            order: Vec::new(),
            said: String::new(),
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
            let mut name = name.to_owned();
            // Each line of the chat is a part of its own.
            if let Some(id) = of("id: ") {
                self.lines.push(id.parse().unwrap());
                name += &format!(" {:>3}", id);
            }
            if !self.parts.contains_key(&name) {
                self.order.push(name.clone());
            }
            self.said += &event;
            self.parts.insert(name, event);
        }
    }

    fn whole(&self) -> String {
        self.parts.values().map(String::as_str).collect()
    }

    /// Reads on until it says `word`.
    async fn say(&mut self, what: &str, word: &str) {
        let says = async {
            while !self.whole().contains(word) {
                self.more().await;
            }
        };
        if tokio::time::timeout(SOON, says).await.is_err() {
            panic!("{:?}, {what}: no {word:?}: {}", self.who, self.whole());
        }
        // Each line came once, in its order, and none was left out.
        let next = self.lines.windows(2).all(|two| two[1] == two[0] + 1);
        assert!(next, "{what}: {:?}", self.lines);
    }

    /// [`Heard::say`], and on until it holds what the recording `was` has, which `all`
    /// keeps: the parts come one after the other.
    async fn says(&mut self, (was, all): &mut Held, what: &str, word: &str) {
        self.say(what, word).await;
        let question = format!("{:?} {}: {what}", self.who, self.path);
        let want = was.as_ref().and_then(|was| was.first(&question));
        let same = async {
            while Some(&self.now()) != want {
                self.more().await;
            }
        };
        // One that is not recorded yet is all that comes in this time.
        let soon = want.map_or(Duration::from_secs(2), |_| SOON);
        let _ = tokio::time::timeout(soon, same).await;
        all.keep(question, self.now());
    }

    /// Each part and line as a recording has it.
    fn now(&self) -> Value {
        let parts = self.parts.iter();
        let parts = parts.map(|(name, event)| (name.clone(), said(event.trim_end())));
        Value::Object(parts.collect())
    }

    fn met(&self, words: &[&str]) {
        let gone: Vec<_> = words.iter().filter(|w| !self.said.contains(**w)).collect();
        assert!(gone.is_empty(), "no event has {gone:#?}");
    }
}

/// The chat of a factory: each kind of line, the queue as it moves and as it
/// stands, what waits, and who is here and has control.
#[tokio::test]
async fn the_chat_s_stream_says_each_change() {
    let mut all = (Recorded::read("the_chat_s_stream"), Recorded::default());
    for who in [Who::Operator, Who::Reader] {
        let front = with_floors(who).await;
        let r = &front.r;
        let app = &r.w.app;
        let viewer = "w0123456789abcdef01234567";
        let path = format!("/api/{FACTORY}/events?viewer={viewer}&tail=50");
        let mut one = Heard::open(&front, Site::Chat, &path).await;
        one.says(&mut all, "the first events", "\"here\":1").await;
        one.says(&mut all, "the last lines", "\"text\":\"two\"")
            .await;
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
        one.says(&mut all, "a line of each kind", "\u{e4} 7").await;
        app.synced(FACTORY, queue_of(|n| format!("moved {n}")), vec![9])
            .await
            .unwrap();
        one.says(&mut all, "the queue moved", "moved 11").await;
        app.board().paused(FACTORY, format!("the board: {NASTY}"));
        one.says(&mut all, "the queue stands", "\"paused\":\"the board: ")
            .await;
        app.synced(FACTORY, queue_of(|n| format!("again {n}")), vec![9])
            .await
            .unwrap();
        one.says(&mut all, "the queue goes on", "\"paused\":null")
            .await;
        let text = format!(
            "What waits:\n\n- #9 https://github.com/{REPO}/pull/9 zebra \"'&amp; choices: a & b | Not yet\n"
        );
        let mut held = workshop_sessions::Keep::waits(&*r.w.store, FACTORY).unwrap();
        held.record(workshop_sessions::waits_of(&text, net::now()));
        workshop_sessions::Keep::set_waits(&*r.w.store, FACTORY, &held).unwrap();
        let _ = app.board().changes.send(Change::Waits(FACTORY.to_owned()));
        one.says(&mut all, "something waits", "Not yet").await;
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
        one.says(
            &mut all,
            "another window takes control",
            "\"holder\":\"Viewer 2\"",
        )
        .await;
        one.met(&["\"here\":2", "event: activity"]);
        front.program.stop().await;
    }
    all.1.is("the_chat_s_stream");
}

/// A ticket's four parts, after a change of each of them.
#[tokio::test]
async fn a_ticket_s_stream_says_each_change() {
    use queue::ticket::NEEDS_PERSON;
    let mut all = (Recorded::read("a_ticket_s_stream"), Recorded::default());
    for who in [Who::Operator, Who::Reader] {
        let front = with_floors(who).await;
        let r = &front.r;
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
        for (site, path) in [
            (Site::Chat, format!("/api/{FACTORY}/ticket/{TICKET}/events")),
            (Site::Host, format!("/api/ticket/{TICKET}/events")),
        ] {
            let first = made("first", &["tehas:ready"], vec![]);
            // The first site's walk ended with the ticket closed.
            if site == Site::Host {
                ports_fake::open_again(&r.world, &first, 9000 + TICKET);
            }
            moved(&first);
            let mut one = Heard::open(&front, site, &path).await;
            one.says(&mut all, "the first parts", "first").await;
            assert_eq!(one.order, workshop::PARTS);
            let word = vec![comment("person-2", &format!("a word {NASTY}"))];
            moved(&made("second", &["tehas:ready"], word.clone()));
            one.says(&mut all, "a comment", "a word").await;
            moved(&made(
                "runs",
                &["tehas:ready", "tehas:running"],
                word.clone(),
            ));
            one.says(&mut all, "a cycle runs", "runs").await;
            moved(&made("asks", &["tehas:question"], word.clone()));
            one.says(&mut all, "a question", "asks").await;
            moved(&made("stopped", &[NEEDS_PERSON], word.clone()));
            one.says(&mut all, "it stopped", "stopped").await;
            moved(&made("held", &[], vec![comment(PERSON, &hold)]));
            one.says(&mut all, "a hold", "not before the fair").await;
            let mut over = made("over", &[], word);
            over["state"] = json!("CLOSED");
            over["stateReason"] = json!("COMPLETED");
            moved(&over);
            one.says(&mut all, "closed", "over").await;
            one.met(&[
                "event: head",
                "event: chat",
                "event: logbook",
                "event: progress",
            ]);
        }
        front.program.stop().await;
    }
    all.1.is("a_ticket_s_stream");
}

/// The numbers of the token panel as they come, on the landing page and on a
/// factory's.
#[tokio::test]
async fn the_live_numbers_go_on() {
    for who in [Who::Operator, Who::Reader, Who::Visitor] {
        let front = Front::of(who).await;
        let app = &front.r.w.app;
        for (path, all) in [
            ("/live".to_owned(), 2),
            (format!("/factory/{FACTORY}/live"), 1),
        ] {
            // Everybody's numbers are for whoever is signed in.
            if all == 2 && who == Who::Visitor {
                continue;
            }
            set_live(app, 1);
            let mut one = Heard::open(&front, Site::Landing, &path).await;
            for n in [1, 3, 1_234_567] {
                set_live(app, n);
                let word = match n {
                    1_234_567 => format!(
                        "{} requests",
                        if all == 2 { "2,469,134" } else { "1,234,567" }
                    ),
                    n => format!("now, {} request", all * n),
                };
                one.say("a second", &word).await;
            }
        }
        front.program.stop().await;
    }
}
