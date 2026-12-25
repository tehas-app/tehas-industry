//! The streams of the workshop and of the Interface's program past their first
//! event: what they end with, where they go on after a cut, and what they bring
//! anew.

use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use interface_pages::routes::{Handler, Site, core_routes};
use serde_json::json;
use tokio::net::TcpStream;

use crate::inside::{NOW, State, fixture};
use crate::inside_public::send;
use crate::inside_routes::{Both, Who, host, request_of};
use crate::support::{FACTORY, LANDING};

/// Longer than either lets a stream go between two looks at who reads it.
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

    /// What it says to its end, and whether that comes while both look.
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

/// The stream `path` at `at`, of the one and the other.
async fn streams(
    both: &Both,
    at: &str,
    path: &str,
    cookies: &[Option<String>; 2],
    more: &[(&str, &str)],
) -> [Events; 2] {
    let mut two = Vec::new();
    for (addr, cookie) in both.addrs().into_iter().zip(cookies) {
        let mut with = vec![WINDOW, ("cookie", cookie.as_deref().unwrap())];
        with.extend(more);
        let stream = TcpStream::connect(addr).await.unwrap();
        let got = send(stream, ("GET", at, path), &with, Empty::<Bytes>::new()).await;
        assert_eq!(got.status(), 200, "{addr} {at}{path}");
        assert_eq!(got.headers()["content-type"], "text/event-stream");
        let text = String::new();
        let body = got.into_body();
        two.push(Events { body, text });
    }
    two.try_into().unwrap_or_else(|_| unreachable!())
}

/// Every stream there is, open at both and past its first event.
async fn every(both: &Both) -> Vec<(String, Handler, [Events; 2])> {
    let mut all = Vec::new();
    for site in Site::ALL {
        let cookies = both.cookies(site).await;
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
            let mut two = streams(both, &at, &path, &cookies, &[]).await;
            for events in &mut two {
                events.next().await.expect("a first event");
            }
            all.push((format!("{at}{path}"), route.handler, two));
        }
    }
    all
}

/// Something new on each stream.
fn say_new(both: &Both) {
    let app = &both.r.w.app;
    app.note(FACTORY, NEW);
    app.issues_fresh_for(-1);
    let mut moved = crate::ticket_page::issue(9, &["tehas:ready"], vec![]);
    moved["title"] = json!(NEW);
    crate::ports_fake::replace(&both.r.world, &moved);
    app.tickets_changed(FACTORY, &[9]);
}

/// Which of `all` ended, at the workshop and at the program. None of those that
/// did said a word of what is new.
async fn ended(all: Vec<(String, Handler, [Events; 2])>) -> Vec<(String, Handler, [bool; 2])> {
    let mut rest = tokio::task::JoinSet::new();
    for (what, handler, [ours, theirs]) in all {
        rest.spawn(async move {
            let (ours, theirs) = tokio::join!(ours.rest(), theirs.rest());
            for (side, (ended, said)) in [("workshop", &ours), ("program", &theirs)] {
                let new = said.iter().any(|event| event.contains(NEW));
                assert!(!(*ended && new), "{side} {what}: {said:?}");
            }
            (what, handler, [ours.0, theirs.0])
        });
    }
    rest.join_all().await
}

/// Without an end of anything each goes on, and brings what is new.
#[tokio::test]
async fn a_stream_goes_on_while_its_person_may_read() {
    let both = Both::of(Who::Reader).await;
    let all = every(&both).await;
    say_new(&both);
    for (what, handler, two) in all {
        for mut events in two {
            if matches!(handler, Handler::TicketEvents | Handler::Events) {
                events.until(NEW).await;
            } else {
                let next = tokio::time::timeout(LOOKED, events.next()).await;
                assert!(next.unwrap().is_some(), "{what}");
            }
        }
    }
    both.program.stop().await;
}

#[tokio::test]
async fn every_stream_ends_with_the_sign_in_at_both() {
    let both = Both::of(Who::Reader).await;
    let all = every(&both).await;
    let landing = both.cookies(Site::Landing).await;
    let origin = format!("https://{LANDING}");
    for (addr, cookie) in both.addrs().into_iter().zip(&landing) {
        let with = [("cookie", cookie.as_deref().unwrap()), ("origin", &*origin)];
        let stream = TcpStream::connect(addr).await.unwrap();
        let what = ("POST", LANDING, "/auth/signout");
        let got = send(stream, what, &with, Empty::<Bytes>::new()).await;
        assert!(got.status().as_u16() < 400, "{:?}", got.status());
    }
    say_new(&both);
    let all = ended(all).await;
    assert!(all.iter().all(|(.., both)| *both == [true; 2]), "{all:#?}");
    both.program.stop().await;
}

/// The program's session ends by itself too, a day after the sign-in, while the
/// workshop's sign-in behind it goes on. Its streams end by its own look, five
/// seconds later at the most, and wait for no next word, the first of which is due
/// after fifteen.
#[tokio::test]
async fn every_stream_of_the_program_ends_with_its_session() {
    let both = Both::of(Who::Reader).await;
    let all = every(&both).await;
    both.program
        .clock
        .store(NOW + 24 * 3600 + 1, Ordering::SeqCst);
    let mut rest = tokio::task::JoinSet::new();
    for (what, _, [mut ours, mut theirs]) in all {
        rest.spawn(async move {
            let soon = Duration::from_secs(10);
            let ended = async { while theirs.next().await.is_some() {} };
            let ended = tokio::time::timeout(soon, ended).await;
            assert!(ended.is_ok(), "{what} goes on at the program");
            // The workshop's own is not the program's: it is there still.
            let next = tokio::time::timeout(Duration::from_millis(1), ours.next()).await;
            assert!(!matches!(next, Ok(None)), "{what} ended at the workshop");
        });
    }
    rest.join_all().await;
    both.program.stop().await;
}

#[tokio::test]
async fn every_stream_of_a_repository_ends_with_the_right_to_it_at_both() {
    let mut both = Both::of(Who::Reader).await;
    let all = every(&both).await;
    both.r.persons.hide(true);
    both.r.w.app.rights_run_out();
    // A page of theirs brings the answer.
    let cookies = both.cookies(Site::Landing).await;
    let path = format!("/factory/{FACTORY}/milestones.json");
    let asked = (Handler::MilestonesJson, "GET", &*path);
    let at = (Site::Landing, FACTORY);
    let got = both.ask_at(at, asked, &cookies, &[]).await;
    assert_eq!(got.each_ref().map(|got| got.status), [403; 2], "{got:?}");
    say_new(&both);
    let all = ended(all).await;
    // That of all factories is of whoever is signed in.
    let right = |(_, handler, both): &(String, Handler, [bool; 2])| {
        *both == [*handler != Handler::LandingLive; 2]
    };
    assert!(all.iter().all(right), "{all:#?}");
    both.program.stop().await;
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

/// A browser that comes back names the last line it has. Both go on right after
/// it, whatever its address says, and say each line once.
#[tokio::test]
async fn the_chat_goes_on_after_a_cut_at_both() {
    let mut both = Both::of(Who::Reader).await;
    let app = std::sync::Arc::clone(&both.r.w.app);
    let at = host(Site::Chat, FACTORY);
    let cookies = both.cookies(Site::Chat).await;
    let path = format!("/api/{FACTORY}/events?viewer={}&tail=0", WINDOW.1);
    let mut two = streams(&both, &at, &path, &cookies, &[]).await;
    for events in &mut two {
        events.next().await.expect("a first event");
    }
    for text in ["one.", "two.", "three."] {
        app.note(FACTORY, text);
    }
    let first = [
        lines(&two[0].until("three.").await),
        lines(&two[1].until("three.").await),
    ];
    assert_eq!(first[0], first[1]);
    assert_eq!(first[0].len(), 3, "{first:?}");
    drop(two);
    app.note(FACTORY, "four.");
    let last = first[0][0].0.to_string();
    let start = first[0][0].0 - 1;
    for path in [
        path.clone(),
        format!("/api/{FACTORY}/events?viewer={}&after={start}", WINDOW.1),
    ] {
        let more = [("last-event-id", &*last)];
        let mut two = streams(&both, &at, &path, &cookies, &more).await;
        let again = [
            lines(&two[0].until("four.").await),
            lines(&two[1].until("four.").await),
        ];
        assert_eq!(again[0], again[1], "{path}");
        assert_eq!(again[0][..2], first[0][1..], "{path}");
        assert_eq!(again[0].len(), 3, "{path}: {again:?}");
    }
    // One that is no number is refused by both.
    let asked = (Handler::Events, "GET", &*path);
    let more = [("last-event-id", "the last one")];
    let got = both
        .ask_at((Site::Chat, FACTORY), asked, &cookies, &more)
        .await;
    assert_eq!(got.each_ref().map(|got| got.status), [400; 2], "{got:?}");
    assert!(both.wrong.is_empty(), "{}", both.wrong);
    both.program.stop().await;
}

/// A page that was opened before the numbers were read is told of them once they
/// are, without being loaded anew.
#[tokio::test]
async fn the_numbers_come_to_an_open_page_from_both() {
    for path in ["/live".to_owned(), format!("/factory/{FACTORY}/live")] {
        let both = Both::at(Who::Operator, State::UsageUnread).await;
        let app = &both.r.w.app;
        let cookies = both.cookies(Site::Landing).await;
        let mut two = streams(&both, LANDING, &path, &cookies, &[]).await;
        for events in &mut two {
            // Nothing to show yet, which is said without a word.
            assert_eq!(events.next().await.as_deref(), Some(": keep"), "{path}");
        }
        let used = serde_json::from_value(fixture("usage.json")).unwrap();
        app.set_usage(used, NOW - 20).unwrap();
        both.colours().await;
        let lines = async {
            loop {
                let line = crate::inside::live_line(true);
                let line = serde_json::from_value(line).unwrap();
                app.board().set_live(line, net::now());
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        };
        let [ours, theirs] = &mut two;
        let told = async {
            let word = "event: second";
            let two = tokio::join!(ours.until(word), theirs.until(word));
            assert_eq!(two.0.last(), two.1.last(), "{path}");
            assert!(two.0.last().unwrap().len() > 100, "{two:?}");
        };
        tokio::select! {
            () = told => {}
            () = lines => {}
        }
        both.program.stop().await;
    }
}
