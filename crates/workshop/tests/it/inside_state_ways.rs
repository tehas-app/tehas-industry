//! The other ways to ask the Interface's program over this workshop: by another
//! method, for an answer that the browser has, by a number that does not read, for
//! somebody else's page, on the way to another site, and with a sign-in that the
//! code host ended.

use std::time::Duration;

use interface_pages::routes::{Handler, Site, core_routes};
use tehas_ports::Outcome;
use testing::TestDir;
use workshop::web::ViewListAnnexes;

use crate::inside::{PERSON, Workshop};
use crate::inside_routes::{COPIES, Front, Got, NAMED, SignsIn, Who, host, request_of};
use crate::inside_states::Found;
use crate::support::FACTORY;

/// Every route is asked by each method that it does not have, and by HEAD. None
/// does anything.
#[tokio::test]
async fn a_method_that_a_route_has_not_does_nothing() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Nobody] {
        let mut front = Front::of(who).await;
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            for route in core_routes(site) {
                let (_, path) = request_of(&route, FACTORY);
                // Another route may be at the same address by another method.
                let there = |method: &str| {
                    core_routes(site).iter().any(|other| {
                        let its = &other.registration;
                        its.prefix.as_str() == route.registration.prefix.as_str()
                            && its.methods.admits(method)
                    })
                };
                let is_stream = matches!(
                    route.handler,
                    Handler::LandingLive
                        | Handler::FactoryLive
                        | Handler::TicketEvents
                        | Handler::Events
                );
                for method in ["HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
                    let has = method != "HEAD" && route.registration.methods.admits(method);
                    if has || is_stream && method == "HEAD" {
                        continue;
                    }
                    let asked = (method, &*path);
                    let got = front.ask_at((site, FACTORY), asked, &cookie, &[]).await;
                    if who == Who::Operator && method != "HEAD" && !there(method) {
                        let what = format!("{method} {path}: {got:?}");
                        assert!([404, 405].contains(&got.status), "{what}");
                    }
                    found.keep(who, &got);
                }
            }
        }
        found.over(front).await;
    }
    found.is("a_method_that_a_route_has_not");
}

/// Who names the tag of what they have is told that it still is so, wherever one is
/// given, and who has any page hears it of whatever has a tag. The page that asks to
/// sign in is sent anew each time, small as it is.
#[tokio::test]
async fn what_a_browser_has_is_not_sent_again() {
    let (mut wrong, mut tags, mut cards) = (String::new(), 0, 0);
    // A page has a tag for a visitor alone: nobody keeps one of a person's.
    for who in [Who::Operator, Who::Nobody, Who::Visitor] {
        let mut front = Front::of(who).await;
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            let at = host(site, FACTORY);
            let routes = core_routes(site).into_iter();
            let paths = routes
                .filter(|r| r.registration.methods.admits("GET"))
                .map(|r| request_of(&r, FACTORY).1);
            for path in paths.chain(["/favicon.svg".to_owned()]) {
                let first = front.ask_on(&at, ("GET", &path), &cookie, &[]).await;
                let tag = first.headers.get("etag").cloned();
                let card = first.got.status == 200 && first.got.asks_to_sign_in();
                let Some(tag) = tag else {
                    continue;
                };
                tags += 1;
                cards += usize::from(card);
                for had in [tag.to_str().unwrap(), "*"] {
                    let more = [("if-none-match", had)];
                    let again = front.ask_on(&at, ("GET", &path), &cookie, &more).await;
                    let is = match card {
                        true => again.got.status == 200,
                        // It names its tag again, and has nothing else to say.
                        false => {
                            again.got.status == 304
                                && again.got.body.is_empty()
                                && again.headers.get("etag") == Some(&tag)
                        }
                    };
                    if !is {
                        wrong += &format!("{who:?} {at}{path} {had}: {:?}\n", again.got);
                    }
                }
            }
        }
        front.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(tags > cards + 8, "{tags} {cards}");
}

/// What the dashboard of a factory asks its own site for, with no session.
#[tokio::test]
async fn a_factory_s_own_site_answers_its_dashboard() {
    let mut found = Found::default();
    let mut front = Front::of(Who::Nobody).await;
    let at = format!("{FACTORY}.example.org");
    for path in [
        "/host/bridge.json",
        "/host/ticket/9",
        "/host/ticket/9?a=1&b",
        "/host/ticket/x",
        "/host/obeya/ticket/9",
        "/host/nothing",
        "/host/",
        "/",
    ] {
        let got = front.ask_on(&at, ("GET", path), &None, &[]).await.got;
        found.keep(Who::Visitor, &got);
        if path == "/host/bridge.json" {
            assert_eq!(got.status, 200, "{got:?}");
            assert!(got.body.contains("ticketLink"), "{got:?}");
        }
        if path == "/host/ticket/9" {
            assert!(got.header("location").is_some(), "{got:?}");
        }
    }
    found.over(front).await;
    found.is("a_factory_s_own_site");
}

/// A number that does not read is told apart from one that names nothing.
#[tokio::test]
async fn a_ticket_s_number_that_does_not_read_is_refused() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Stranger, Who::Nobody] {
        let mut front = Front::of(who).await;
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            for route in core_routes(site) {
                if !route.registration.prefix.as_str().contains("{n}") {
                    continue;
                }
                let (method, path) = request_of(&route, FACTORY);
                for n in ["x", "0", "-1", "09", "9x", "99999999999999999999", "%20"] {
                    let odd = path.replace("/9", &format!("/{n}"));
                    let asked = (method, &*odd);
                    let got = front.ask_at((site, FACTORY), asked, &cookie, &[]).await;
                    if who == Who::Operator {
                        assert!([400, 404].contains(&got.status), "{odd}: {got:?}");
                    }
                    found.keep(who, &got);
                }
            }
        }
        found.over(front).await;
    }
    found.is("a_number_that_does_not_read");
}

/// Who opened a page as one person and is another now reads whom they are signed in
/// as.
#[tokio::test]
async fn the_page_of_somebody_else_is_told_who_is_signed_in() {
    let mut found = Found::default();
    let mut front = Front::of(Who::Operator).await;
    for site in Site::ALL {
        let cookie = front.cookie(site).await;
        for route in core_routes(site) {
            let (method, path) = request_of(&route, FACTORY);
            // No page reads what a sender is told, and the program sends it on to the
            // senders' own port.
            let own = route.handler == Handler::MessageAnswer
                || path == "/health"
                || path.starts_with("/auth")
                || path.starts_with("/annex/");
            if own || method != "GET" {
                continue;
            }
            for (login, account) in [("person-9", "9"), (PERSON, "8")] {
                let more = [(NAMED, login), ("x-industry-account", account)];
                let asked = (method, &*path);
                let got = front.ask_at((site, FACTORY), asked, &cookie, &more).await;
                assert_eq!(got.status, 409, "{path}: {got:?}");
                let said = got.body.contains("You are signed in");
                assert!(said, "{path}: {got:?}");
                found.keep(Who::Operator, &got);
            }
        }
    }
    found.over(front).await;
    found.is("the_page_of_somebody_else");
}

/// The way from the landing site to the chat keeps what the address asks for.
#[tokio::test]
async fn the_way_to_the_chat_keeps_its_query() {
    let mut found = Found::default();
    let mut asked = 0;
    for who in [Who::Operator, Who::Nobody] {
        let mut front = Front::of(who).await;
        let cookie = front.cookie(Site::Landing).await;
        for route in core_routes(Site::Landing) {
            if route.handler != Handler::ChatRedirect {
                continue;
            }
            let (method, path) = request_of(&route, FACTORY);
            for query in [
                "",
                "?",
                "?a=1&b",
                "?to=%2F%2Felsewhere.example",
                "?q=%C3%A4+%26",
            ] {
                let path = format!("{path}{query}");
                let here = (Site::Landing, FACTORY);
                let got = front.ask_at(here, (method, &path), &cookie, &[]).await;
                if who == Who::Operator {
                    let to = got.header("location").unwrap_or_default();
                    assert!(to.starts_with("https://chat.example.org/"), "{got:?}");
                    let kept = query.len() < 2 || to.ends_with(query);
                    assert!(kept, "{path}: {got:?}");
                }
                asked += 1;
                found.keep(who, &got);
            }
        }
        found.over(front).await;
    }
    assert!(asked >= 10, "{asked}");
    found.is("the_way_to_the_chat");
}

/// A sign-in that the code host ended is over by the next answer: a page asks to
/// sign in again, and what a page reads says so, as to nobody.
#[tokio::test]
async fn a_sign_in_that_the_code_host_ended_is_over() {
    let mut found = Found::default();
    for (site, path) in [
        (Site::Landing, format!("/factory/{FACTORY}/milestones.json")),
        (Site::Landing, format!("/factory/{FACTORY}")),
        (Site::Landing, format!("/f/{FACTORY}/t/9")),
        (Site::Chat, format!("/api/{FACTORY}/queue")),
        (Site::Host, "/api/ticket/9".to_owned()),
        (Site::Host, "/ticket/9".to_owned()),
    ] {
        let mut front = Front::of(Who::Reader).await;
        let cookie = front.cookie(site).await;
        let here = (site, FACTORY);
        let nobodys = front.ask_at(here, ("GET", &path), &None, &[]).await;
        assert!(nobodys.asks_to_sign_in(), "{path}: {nobodys:?}");
        front.r.persons.facts_fail(Some(Outcome::SignedOut));
        front.r.w.app.rights_run_out();
        for _ in 0..2 {
            let got = front.ask_at(here, ("GET", &path), &cookie, &[]).await;
            assert_eq!(got, nobodys, "{path}");
            assert!(!got.body.contains("Issue 9"), "{path}: {got:?}");
            found.keep(Who::Nobody, &got);
        }
        found.over(front).await;
    }
    found.is("a_sign_in_that_the_code_host_ended");
}

/// The same where the page is of no repository, so that the answer itself finds it
/// out: the program is signed in at the workshop, as one that runs, and the
/// workshop has ended that sign-in.
#[tokio::test]
async fn a_sign_in_that_ended_is_over_on_the_pages_of_no_factory() {
    for (site, path) in [
        (Site::Landing, "/"),
        (Site::Landing, "/usage.json"),
        (Site::Chat, "/api/factories"),
    ] {
        let w = Workshop::read().await;
        let mut front = Front::by(w, Who::Reader, COPIES.as_ref(), SignsIn::Industry).await;
        let cookie = front.cookie(site).await;
        let here = (site, FACTORY);
        let before = front.ask_at(here, ("GET", path), &cookie, &[]).await;
        assert!(!before.asks_to_sign_in(), "{path}: {before:?}");
        front.r.persons.facts_fail(Some(Outcome::SignedOut));
        let ended = async {
            // The first answers may be by the word before it.
            loop {
                front.r.w.app.rights_run_out();
                let got = front.ask_at(here, ("GET", path), &cookie, &[]).await;
                assert!(got.status < 500, "{path}: {got:?}");
                if got.asks_to_sign_in() {
                    return got;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let got: Got = tokio::time::timeout(Duration::from_secs(10), ended)
            .await
            .unwrap_or_else(|_| panic!("{path} goes on"));
        assert!(!got.body.contains(PERSON), "{path}: {got:?}");
        front.program.stop().await;
    }
}

/// The views that annexes give the bar stand in it on every site.
#[tokio::test]
async fn the_bar_of_each_site_has_the_annexes_views() {
    let dir = TestDir::new("inside-state-ways");
    let settings = crate::annex_door::settings_with(&dir, &["memo", "notes", "plans"], None);
    let annexes = ViewListAnnexes::of(&settings, &dir.join("repo"));
    let door = crate::inside_menu::door(crate::inside_menu::lists()).await;
    let w = Workshop::read_with_lists(&[FACTORY], annexes, door).await;
    crate::inside_menu::read_once(&w.0.app, &dir).await;
    let mut front = Front::in_front_of(w, Who::Reader, COPIES.as_ref()).await;
    for (site, path) in [
        (Site::Landing, "/".to_owned()),
        (Site::Chat, format!("/chat/{FACTORY}")),
        (Site::Chat, format!("/{FACTORY}/ticket/9")),
        (Site::Host, "/ticket/9".to_owned()),
    ] {
        let cookie = front.cookie(site).await;
        let got = front.ask_at((site, FACTORY), ("GET", &path), &cookie, &[]);
        let got = got.await;
        assert_eq!(got.status, 200, "{path}: {got:?}");
        for view in ["Tie of memo", "Tie of notes", "Of a factory"] {
            assert!(got.body.contains(view), "{site:?} {view}: {got:?}");
        }
    }
    front.program.stop().await;
}

/// A press that is not sent as JSON, and one of the chat that names no window, is
/// refused, by whoever it is, and nothing is done.
#[tokio::test]
async fn a_press_as_no_page_sends_it_is_refused() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Reader, Who::Stranger, Who::Nobody] {
        let mut front = Front::of(who).await;
        // Without a socket of its own millwright is whoever calls from this machine
        // and names no window.
        let mill = front.r.w.socket.with_file_name("mill.sock");
        crate::doors::mill(&front.r.w.app, &mill, FACTORY, 1);
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                if method != "POST" || route.handler == Handler::AuthSignout {
                    continue;
                }
                // Taking control has no body.
                let text =
                    (route.handler != Handler::Control).then_some([("content-type", "text/plain")]);
                let window = [("x-viewer", "")];
                for more in text.iter().chain([&window]) {
                    let asked = (method, &*path);
                    let got = front.ask_at((site, FACTORY), asked, &cookie, more).await;
                    assert!(got.status >= 400, "{path} {more:?}: {got:?}");
                    found.keep(who, &got);
                }
            }
        }
        found.over(front).await;
    }
    found.is("a_press_as_no_page_sends_it");
}

/// Each address on its host written with a dot at the end, which is the same name
/// and no site of the program's.
#[tokio::test]
async fn a_host_with_a_dot_at_its_end_is_no_site() {
    let mut asked = 0;
    for who in [Who::Operator, Who::Nobody] {
        let mut front = Front::of(who).await;
        for site in Site::ALL {
            let cookie = front.cookie(site).await;
            let dotted = format!("{}.", host(site, FACTORY));
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                if method != "GET" {
                    continue;
                }
                let got = front.ask_on(&dotted, (method, &path), &cookie, &[]).await;
                let got = got.got;
                asked += 1;
                // Whether it lives the program says whatever it is asked by.
                if path == "/health" {
                    assert_eq!(got.status, 200, "{dotted}{path}: {got:?}");
                    continue;
                }
                assert_eq!(got.status, 404, "{dotted}{path}: {got:?}");
                assert!(got.body.contains("/no-site"), "{dotted}{path}: {got:?}");
            }
        }
        front.program.stop().await;
    }
    assert!(asked > 60, "{asked}");
}
