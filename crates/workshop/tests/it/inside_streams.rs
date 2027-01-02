//! The streams of the Interface's program over this workshop past their first
//! event: what they end with, where they go on after a cut, and what they bring
//! anew.

use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use interface_pages::routes::{Handler, Site, core_routes};
use serde_json::{Value, json};
use tokio::net::TcpStream;

use crate::doors::send;
use crate::inside::{NOW, State, fixture};
use crate::inside_routes::{Front, Who, host, request_of};
use crate::support::{FACTORY, LANDING};

/// Longer than a stream goes between two looks at who reads it.
const LOOKED: Duration = Duration::from_secs(25);
const NEW: &str = "Something new after the end.";

const WINDOW: (&str, &str) = ("x-viewer", "w0123456789abcdef01234567");

/// One stream as it comes.
struct Events {
    body: Incoming,
    text: String,
}

impl Events {
    /// The next event or comment, or None at the end.
    async fn next(&mut self) -> Option<String> {
        loop {
            if let Some((event, rest)) = self.text.split_once("\n\n") {
                let event = event.to_owned();
                self.text = rest.to_owned();
                return Some(event);
            }
            let frame = self.body.frame().await?.ok()?;
            if let Ok(data) = frame.into_data() {
                self.text += std::str::from_utf8(&data).unwrap();
            }
        }
    }

    /// Everything up to the event with `word`, which has to come soon.
    async fn until(&mut self, word: &str) -> Vec<String> {
        let mut all = Vec::new();
        let read = async {
            while all.last().is_none_or(|e: &String| !e.contains(word)) {
                all.push(self.next().await.expect("it goes on"));
            }
        };
        let read = tokio::time::timeout(Duration::from_secs(10), read).await;
        assert!(read.is_ok(), "no {word}: {all:?}");
        all
    }

    /// What it says to its end, and whether that comes in the time of a look.
    async fn rest(mut self) -> (bool, Vec<String>) {
        let mut all = Vec::new();
        let read = async {
            while let Some(event) = self.next().await {
                all.push(event);
            }
        };
        let ended = tokio::time::timeout(LOOKED, read).await.is_ok();
        (ended, all)
    }
}

/// The stream `path` at `at`.
async fn stream(
    front: &Front,
    at: &str,
    path: &str,
    cookie: &Option<String>,
    more: &[(&str, &str)],
) -> Events {
    let mut with = vec![WINDOW, ("cookie", cookie.as_deref().unwrap())];
    with.extend(more);
    let stream = TcpStream::connect(front.addr()).await.unwrap();
    let got = send(stream, ("GET", at, path), &with, Empty::<Bytes>::new()).await;
    assert_eq!(got.status(), 200, "{at}{path}");
    assert_eq!(got.headers()["content-type"], "text/event-stream");
    Events {
        body: got.into_body(),
        text: String::new(),
    }
}

/// Every stream there is, open and past its first event.
async fn every(front: &Front) -> Vec<(String, Handler, Events)> {
    let mut all = Vec::new();
    for site in Site::ALL {
        let cookie = front.cookie(site).await;
        let at = host(site, FACTORY);
        for route in core_routes(site) {
            if !matches!(
                route.handler,
                Handler::LandingLive
                    | Handler::FactoryLive
                    | Handler::TicketEvents
                    | Handler::Events
            ) {
                continue;
            }
            let (_, mut path) = request_of(&route, FACTORY);
            if route.handler == Handler::Events {
                path += &format!("?viewer={}", WINDOW.1);
            }
            let mut events = stream(front, &at, &path, &cookie, &[]).await;
            events.next().await.expect("a first event");
            all.push((format!("{at}{path}"), route.handler, events));
        }
    }
    assert_eq!(all.len(), 6);
    all
}

/// Something new on each stream.
fn say_new(front: &Front) {
    let app = &front.r.w.app;
    app.note(FACTORY, NEW);
    app.issues_fresh_for(-1);
    let mut moved = crate::ticket_page::issue(9, &["tehas:ready"], vec![]);
    moved["title"] = json!(NEW);
    crate::ports_fake::replace(&front.r.world, &moved);
    app.tickets_changed(FACTORY, &[9]);
}

/// Which of `all` ended. None of those that did said a word of what is new.
async fn ended(all: Vec<(String, Handler, Events)>) -> Vec<(String, Handler, bool)> {
    let mut rest = tokio::task::JoinSet::new();
    for (what, handler, events) in all {
        rest.spawn(async move {
            let (ended, said) = events.rest().await;
            let new = said.iter().any(|event| event.contains(NEW));
            assert!(!(ended && new), "{what}: {said:?}");
            (what, handler, ended)
        });
    }
    rest.join_all().await
}

/// Without an end of anything each goes on, and brings what is new.
#[tokio::test]
async fn a_stream_goes_on_while_its_person_may_read() {
    let front = Front::of(Who::Reader).await;
    let all = every(&front).await;
    say_new(&front);
    for (what, handler, mut events) in all {
        if matches!(handler, Handler::TicketEvents | Handler::Events) {
            events.until(NEW).await;
        } else {
            let next = tokio::time::timeout(LOOKED, events.next()).await;
            assert!(next.unwrap().is_some(), "{what}");
        }
    }
    front.program.stop().await;
}

#[tokio::test]
async fn every_stream_ends_with_the_sign_in() {
    let front = Front::of(Who::Reader).await;
    let all = every(&front).await;
    let cookie = front.cookie(Site::Landing).await;
    let out = ("POST", LANDING.to_owned(), "/auth/signout");
    let got = front.ask_one(out, &cookie, "").await;
    assert_eq!(got.status, 303, "{got:?}");
    say_new(&front);
    let all = ended(all).await;
    assert!(all.iter().all(|(.., ended)| *ended), "{all:#?}");
    front.program.stop().await;
}

/// The program's session ends by itself too, a day after the sign-in, while the
/// workshop's sign-in behind it goes on. Its streams end by its own look, five
/// seconds later at the most, and wait for no next word, the first of which is due
/// after fifteen.
#[tokio::test]
async fn every_stream_ends_with_its_session() {
    let front = Front::of(Who::Reader).await;
    let all = every(&front).await;
    front
        .program
        .clock
        .store(NOW + 24 * 3600 + 1, Ordering::SeqCst);
    let mut rest = tokio::task::JoinSet::new();
    for (what, _, mut events) in all {
        rest.spawn(async move {
            let soon = Duration::from_secs(10);
            let ended = async { while events.next().await.is_some() {} };
            let ended = tokio::time::timeout(soon, ended).await;
            assert!(ended.is_ok(), "{what} goes on");
        });
    }
    rest.join_all().await;
    // The workshop still knows the person whom the program asked for.
    let path = format!("/v1/f/{FACTORY}/queue");
    let (status, _, _) = front.r.w.call_as("made-up", "GET", &path).await;
    assert_eq!(status, 200);
    front.program.stop().await;
}

#[tokio::test]
async fn every_stream_of_a_repository_ends_with_the_right_to_it() {
    let mut front = Front::of(Who::Reader).await;
    let all = every(&front).await;
    front.r.persons.hide(true);
    front.r.w.app.rights_run_out();
    // A page of theirs brings the answer.
    let cookie = front.cookie(Site::Landing).await;
    let path = format!("/factory/{FACTORY}/milestones.json");
    let at = (Site::Landing, FACTORY);
    let got = front.ask_at(at, ("GET", &path), &cookie, &[]).await;
    assert_eq!(got.status, 403, "{got:?}");
    assert!(got.body.contains(":not-a-reader"), "{got:?}");
    say_new(&front);
    let all = ended(all).await;
    // That of all factories is of whoever is signed in.
    let right = |(_, handler, ended): &(String, Handler, bool)| {
        *ended != (*handler == Handler::LandingLive)
    };
    assert!(all.iter().all(right), "{all:#?}");
    front.program.stop().await;
}

/// The lines of the chat in `events`, each with its number.
fn lines(events: &[String]) -> Vec<(i64, String)> {
    let mut all = Vec::new();
    for event in events {
        let field = |name: &str| event.lines().find_map(|l| l.strip_prefix(name));
        if let (Some(id), Some(data)) = (field("id: "), field("data: ")) {
            all.push((id.parse().unwrap(), data.to_owned()));
        }
    }
    all
}

/// A browser that comes back names the last line it has. The stream goes on right
/// after it, whatever its address says, and says each line once.
#[tokio::test]
async fn the_chat_goes_on_after_a_cut() {
    let mut front = Front::of(Who::Reader).await;
    let app = std::sync::Arc::clone(&front.r.w.app);
    let at = host(Site::Chat, FACTORY);
    let cookie = front.cookie(Site::Chat).await;
    let path = format!("/api/{FACTORY}/events?viewer={}&tail=0", WINDOW.1);
    let mut events = stream(&front, &at, &path, &cookie, &[]).await;
    events.next().await.expect("a first event");
    for text in ["one.", "two.", "three."] {
        app.note(FACTORY, text);
    }
    let first = lines(&events.until("three.").await);
    let says = |lines: &[(i64, String)], words: [&str; 3]| {
        let each = lines.iter().zip(words);
        let start = lines[0].0;
        let mut each = each.enumerate();
        let is = each.all(|(n, ((id, line), word))| {
            let line: Value = serde_json::from_str(line).unwrap();
            *id == start + n as i64 && line["line"]["text"] == word
        });
        assert!(is && lines.len() == 3, "{lines:?}, not {words:?}");
    };
    says(&first, ["one.", "two.", "three."]);
    drop(events);
    app.note(FACTORY, "four.");
    let last = first[0].0.to_string();
    let start = first[0].0 - 1;
    for path in [
        path.clone(),
        format!("/api/{FACTORY}/events?viewer={}&after={start}", WINDOW.1),
    ] {
        let more = [("last-event-id", &*last)];
        let mut events = stream(&front, &at, &path, &cookie, &more).await;
        let again = lines(&events.until("four.").await);
        says(&again, ["two.", "three.", "four."]);
        assert_eq!(again[..2], first[1..], "{path}");
    }
    // One that is no number is refused.
    let more = [("last-event-id", "the last one")];
    let got = front.ask_at((Site::Chat, FACTORY), ("GET", &path), &cookie, &more);
    let got = got.await;
    assert_eq!(got.status, 400, "{got:?}");
    assert!(got.body.contains("after is not a number"), "{got:?}");
    front.program.stop().await;
}

/// A page that was opened before the numbers were read is told of them once they
/// are, without being loaded anew.
#[tokio::test]
async fn the_numbers_come_to_an_open_page() {
    for path in ["/live".to_owned(), format!("/factory/{FACTORY}/live")] {
        let front = Front::at(Who::Operator, State::UsageUnread).await;
        let app = &front.r.w.app;
        let cookie = front.cookie(Site::Landing).await;
        let mut events = stream(&front, LANDING, &path, &cookie, &[]).await;
        // Nothing to show yet, which is said without a word.
        assert_eq!(events.next().await.as_deref(), Some(": keep"), "{path}");
        let used = serde_json::from_value(fixture("usage.json")).unwrap();
        app.set_usage(used, NOW - 20).unwrap();
        let lines = async {
            loop {
                let line = crate::inside::live_line(true);
                let line = serde_json::from_value(line).unwrap();
                app.board().set_live(line, net::now());
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        let told = async {
            let said = events.until("event: second").await;
            let last = said.last().unwrap();
            assert!(last.contains("now, 2 requests in flight"), "{path}: {last}");
        };
        tokio::select! {
            () = told => {}
            () = lines => {}
        }
        front.program.stop().await;
    }
}
