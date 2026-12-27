//! The other ways to ask the workshop and the Interface's program: by another
//! method, for an answer that the browser has, by a number that does not read, for
//! somebody else's page, on the way to another site, and with a sign-in that the
//! code host ended.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use interface_pages::routes::{Handler, Site, core_routes};
use tehas_ports::Outcome;
use testing::TestDir;
use workshop::web::ViewListAnnexes;

use crate::inside::{PERSON, Workshop};
use crate::inside_routes::{
    ANY_TAG, BACK_BY_ANOTHER_METHOD, BLANK_NUMBER, Both, DOT_AT_THE_END, ENDED_BY_THE_CODE_HOST,
    Got, HEALTH_BY_ANOTHER_METHOD, INDUSTRY_FIRST, NUMBER_FIRST, PRESS_AS_TEXT,
    SENDERS_BY_ANOTHER_METHOD, SignsIn, WINDOW_FIRST, Who, host, request_of,
};
use crate::inside_states::Found;
use crate::support::FACTORY;

/// Every route is asked by each method that it does not have, and by HEAD. None
/// does anything, and both say so in the same words.
#[tokio::test]
async fn a_method_that_a_route_has_not_is_answered_the_same_by_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Nobody] {
        let mut both = Both::of(who).await;
        both.aside = &[
            &BACK_BY_ANOTHER_METHOD,
            &HEALTH_BY_ANOTHER_METHOD,
            &SENDERS_BY_ANOTHER_METHOD,
        ];
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for route in core_routes(site) {
                let (_, path) = request_of(&route, FACTORY);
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
                    let asked = (route.handler, method, &*path);
                    let got = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
                    found.keep(who, &got);
                }
            }
        }
        found.over(both).await;
    }
    found.same();
}

/// The files that the pages load are the same at both, with their kind and how
/// long they are kept.
#[tokio::test]
async fn the_files_of_the_pages_are_the_same_from_both() {
    let mut found = Found::default();
    let mut both = Both::of(Who::Operator).await;
    let mut asked = 0;
    for (site, page) in [
        (Site::Landing, "/".to_owned()),
        (Site::Landing, format!("/factory/{FACTORY}")),
        (Site::Chat, format!("/chat/{FACTORY}")),
        (Site::Host, "/ticket/9".to_owned()),
    ] {
        let cookies = both.cookies(site).await;
        let what = (Handler::Landing, "GET", &*page);
        let got = both.ask_at((site, FACTORY), what, &cookies, &[]).await;
        let mut files = BTreeSet::from(["/favicon.svg".to_owned()]);
        for got in &got {
            for tag in ["src=\"/", "href=\"/"] {
                for rest in got.body.split(tag).skip(1) {
                    let path = rest.split('"').next().unwrap();
                    let kinds = [".js", ".css", ".svg", ".png", ".woff2"];
                    if kinds.iter().any(|kind| path.ends_with(kind)) {
                        files.insert(format!("/{path}"));
                    }
                }
            }
        }
        assert!(files.len() > 2, "{page}: {files:?}");
        for file in &files {
            let what = (Handler::Landing, "GET", &**file);
            let got = both.ask_at((site, FACTORY), what, &cookies, &[]).await;
            assert_eq!(got[0].status, 200, "{file}");
            found.keep(Who::Operator, &got);
            asked += 1;
        }
    }
    assert!(asked > 10, "{asked}");
    found.over(both).await;
    found.same();
}

/// Who names the tag of what they have is told that it still is so, by each of its
/// own tags, wherever one is given.
#[tokio::test]
async fn what_a_browser_has_is_not_sent_again_by_either() {
    let mut wrong = String::new();
    let (mut tags, mut cards) = ([0, 0], 0);
    // A page has a tag for a visitor alone: nobody keeps one of a person's.
    for who in [Who::Operator, Who::Visitor] {
        let mut both = Both::of(who).await;
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            let at = host(site, FACTORY);
            let routes = core_routes(site).into_iter();
            let mut asked: Vec<_> = routes
                .filter(|r| r.registration.methods.admits("GET"))
                .map(|r| (r.handler, request_of(&r, FACTORY).1))
                .collect();
            asked.push((Handler::Landing, "/favicon.svg".to_owned()));
            for (handler, path) in asked {
                let what = (handler, "GET", [&*path, &*path]);
                let first = both.ask_each((&at, FACTORY), what, &cookies, &[]).await;
                let tag = first
                    .each_ref()
                    .map(|came| came.headers.get("etag").cloned());
                let mut again = [None, None];
                for n in [0, 1] {
                    let Some(tag) = &tag[n] else { continue };
                    tags[n] += 1;
                    let more = [("if-none-match", tag.to_str().unwrap())];
                    let came = both.ask_each((&at, FACTORY), what, &cookies, &more).await;
                    again[n] = Some(came[n].got.status);
                }
                // The program sends the page that asks to sign in anew each time, small
                // as it is: nobody sees a difference.
                let card = first[1].got.body.contains("signin-button");
                let theirs = if card { 200 } else { 304 };
                cards += usize::from(card);
                if again != [None; 2] && again != [Some(304), Some(theirs)] {
                    wrong += &format!("{at}{path}: {again:?}\n");
                }
            }
        }
        both.program.stop().await;
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(tags.iter().all(|n| *n > cards + 8), "{tags:?} {cards}");
}

/// What the dashboard of a factory asks its own site for, with no session.
#[tokio::test]
async fn a_factory_s_own_site_is_the_same_from_both() {
    let mut found = Found::default();
    let mut both = Both::of(Who::Nobody).await;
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
        let asked = (Handler::Health, "GET", path);
        let got = both.ask_on((&at, FACTORY), asked, &[None, None], &[]).await;
        found.keep(Who::Visitor, &got);
        if path == "/host/bridge.json" {
            assert_eq!(got[0].status, 200, "{got:?}");
            assert!(got[0].body.contains("ticketLink"), "{got:?}");
        }
        if path == "/host/ticket/9" {
            assert!(got[0].header("location").is_some(), "{got:?}");
        }
    }
    found.over(both).await;
    found.same();
}

/// A number that does not read is told apart from one that names nothing.
#[tokio::test]
async fn a_ticket_s_number_that_does_not_read_is_answered_the_same_by_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Stranger, Who::Nobody] {
        let mut both = Both::of(who).await;
        both.aside = &[&BLANK_NUMBER, &NUMBER_FIRST];
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            for route in core_routes(site) {
                if !route.registration.prefix.as_str().contains("{n}") {
                    continue;
                }
                let (method, path) = request_of(&route, FACTORY);
                for n in ["x", "0", "-1", "09", "9x", "99999999999999999999", "%20"] {
                    let odd = path.replace("/9", &format!("/{n}"));
                    let asked = (route.handler, method, &*odd);
                    let got = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
                    found.keep(who, &got);
                }
            }
        }
        found.over(both).await;
    }
    found.same();
}

/// Who opened a page as one person and is another now reads whom they are signed in
/// as, in the same words from both.
#[tokio::test]
async fn the_page_of_somebody_else_is_told_the_same_by_both() {
    let mut found = Found::default();
    let mut both = Both::of(Who::Operator).await;
    for site in Site::ALL {
        let cookies = both.cookies(site).await;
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
                let more = [("x-industry-login", login), ("x-industry-account", account)];
                let asked = (route.handler, method, &*path);
                let got = both.ask_at((site, FACTORY), asked, &cookies, &more).await;
                assert_eq!(got[0].status, 409, "{path}: {got:?}");
                let said = got[0].body.contains("You are signed in");
                assert!(said, "{path}: {got:?}");
                found.keep(Who::Operator, &got);
            }
        }
    }
    found.over(both).await;
    found.same();
}

/// The way from the landing site to the chat keeps what the address asks for.
#[tokio::test]
async fn the_way_to_the_chat_keeps_its_query_at_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Nobody] {
        let mut both = Both::of(who).await;
        let cookies = both.cookies(Site::Landing).await;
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
                let asked = (route.handler, method, &*path);
                let got = both
                    .ask_at((Site::Landing, FACTORY), asked, &cookies, &[])
                    .await;
                if who == Who::Operator && query.len() > 1 {
                    let to = got[0].header("location").unwrap_or_default();
                    assert!(to.ends_with(query), "{path}: {got:?}");
                }
                found.keep(who, &got);
            }
        }
        found.over(both).await;
    }
    found.same();
}

/// A sign-in that the code host ended is over at both by the next answer: a page
/// asks to sign in again, and what a page reads says so. What the program says at once
/// is what both say to nobody.
#[tokio::test]
async fn a_sign_in_that_the_code_host_ended_is_over_at_both() {
    let mut found = Found::default();
    for (site, path, handler) in [
        (
            Site::Landing,
            format!("/factory/{FACTORY}/milestones.json"),
            Handler::MilestonesJson,
        ),
        (
            Site::Landing,
            format!("/factory/{FACTORY}"),
            Handler::FactoryPage,
        ),
        (
            Site::Landing,
            format!("/f/{FACTORY}/t/9"),
            Handler::ShellTicketPage,
        ),
        (Site::Chat, format!("/api/{FACTORY}/queue"), Handler::Queue),
        (Site::Host, "/api/ticket/9".to_owned(), Handler::TicketJson),
        (Site::Host, "/ticket/9".to_owned(), Handler::HostTicketPage),
    ] {
        let mut both = Both::of(Who::Reader).await;
        both.aside = &[&ENDED_BY_THE_CODE_HOST];
        let cookies = both.cookies(site).await;
        let asked = (handler, "GET", &*path);
        let nobodys = both
            .ask_at((site, FACTORY), asked, &[None, None], &[])
            .await;
        both.plain = Some(nobodys);
        both.r.persons.facts_fail(Some(Outcome::SignedOut));
        both.r.w.app.rights_run_out();
        for _ in 0..2 {
            let got = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
            for got in &got {
                assert!([200, 303, 401].contains(&got.status), "{path}: {got:?}");
                assert!(!got.body.contains("Issue 9"), "{path}: {got:?}");
            }
            found.keep(Who::Nobody, &got);
        }
        found.over(both).await;
    }
    found.same();
}

/// The same where the page is of no repository, so that the answer itself finds it
/// out: the program is signed in at the workshop, as one that runs, and the
/// workshop has ended that sign-in.
#[tokio::test]
async fn a_sign_in_that_ended_is_over_on_the_pages_of_no_factory_at_both() {
    let mut found = Found::default();
    for (site, path, handler) in [
        (Site::Landing, "/", Handler::Landing),
        (Site::Landing, "/usage.json", Handler::UsageJson),
        (Site::Chat, "/api/factories", Handler::Factories),
    ] {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        let w = Workshop::read().await;
        let mut both = Both::by(w, Who::Reader, copies, SignsIn::Industry).await;
        let cookies = both.cookies(site).await;
        both.r.persons.facts_fail(Some(Outcome::SignedOut));
        let ended = async {
            loop {
                both.r.w.app.rights_run_out();
                let asked = (handler, "GET", path);
                let got = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
                assert!(got.iter().all(|got| got.status < 500), "{path}: {got:?}");
                let person = got.each_ref().map(|got| got.body.contains(PERSON));
                let over = |got: &Got| match handler {
                    Handler::Landing => got.body.contains("signin-button"),
                    _ => got.status == 401,
                };
                if got.iter().all(over) {
                    assert_eq!(person, [false; 2], "{path}");
                    return got;
                }
                // The first answers may be by the word before it.
                both.wrong.clear();
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let got = tokio::time::timeout(Duration::from_secs(10), ended).await;
        found.keep(
            Who::Nobody,
            &got.unwrap_or_else(|_| panic!("{path} goes on")),
        );
        found.over(both).await;
    }
    found.same();
}

/// The views that annexes give the bar stand in it on every site.
#[tokio::test]
async fn the_bar_of_each_site_has_the_annexes_views_from_both() {
    let dir = TestDir::new("inside-state-ways");
    let settings = crate::annex_door::settings_with(&dir, &["memo", "notes", "plans"], None);
    let annexes = ViewListAnnexes::of(&settings, &dir.join("repo"));
    let door = crate::inside_menu::door(crate::inside_menu::lists()).await;
    let w = Workshop::read_with_lists(&[FACTORY], annexes, door).await;
    crate::inside_menu::read_once(&w.0.app, &dir).await;
    let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
    let mut both = Both::in_front_of(w, Who::Reader, copies).await;
    both.aside = &[&INDUSTRY_FIRST];
    let mut found = Found::default();
    for (site, path, handler) in [
        (Site::Landing, "/".to_owned(), Handler::Landing),
        (Site::Chat, format!("/chat/{FACTORY}"), Handler::ChatPage),
        (
            Site::Chat,
            format!("/{FACTORY}/ticket/9"),
            Handler::ChatTicketPage,
        ),
        (Site::Host, "/ticket/9".to_owned(), Handler::HostTicketPage),
    ] {
        let cookies = both.cookies(site).await;
        let asked = (handler, "GET", &*path);
        let got = both.ask_at((site, FACTORY), asked, &cookies, &[]).await;
        assert!(got[0].body.contains("Tie of memo"), "{site:?}: {got:?}");
        found.keep(Who::Reader, &got);
    }
    found.over(both).await;
    found.same();
}

/// A press that is not sent as JSON, and one of the chat that names no window, is
/// refused by both, by whoever it is, and nothing is done.
#[tokio::test]
async fn a_press_as_no_page_sends_it_is_refused_by_both() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Reader, Who::Stranger, Who::Nobody] {
        let mut both = Both::of(who).await;
        both.aside = &[&PRESS_AS_TEXT, &WINDOW_FIRST];
        // Without a socket of its own millwright is whoever calls from this machine
        // and names no window.
        let mill = both.r.w.socket.with_file_name("mill.sock");
        let mill = workshop::MillSocket {
            name: workshop::mill_socket(FACTORY),
            listener: std::os::unix::net::UnixListener::bind(mill).unwrap(),
            uid: 1,
        };
        tokio::spawn(workshop::serve_mill(Arc::clone(&both.r.w.app), mill));
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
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
                    let asked = (route.handler, method, &*path);
                    let got = both.ask_at((site, FACTORY), asked, &cookies, more).await;
                    for got in &got {
                        assert!(got.status >= 400, "{path} {more:?}: {got:?}");
                    }
                    found.keep(who, &got);
                }
            }
        }
        found.over(both).await;
    }
    found.same();
}

/// Each address on its host written with a dot at the end, which is the same name.
#[tokio::test]
async fn a_host_with_a_dot_at_its_end_is_no_site_of_the_program_s() {
    let mut found = Found::default();
    for who in [Who::Operator, Who::Stranger, Who::Nobody] {
        let mut both = Both::of(who).await;
        both.aside = &[&DOT_AT_THE_END];
        both.colours().await;
        for site in Site::ALL {
            let cookies = both.cookies(site).await;
            let at = host(site, FACTORY);
            let dotted = format!("{at}.");
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                if method != "GET" {
                    continue;
                }
                let asked = (route.handler, method, &*path);
                let plain = both.ask_on((&at, FACTORY), asked, &cookies, &[]).await;
                both.plain = Some(plain);
                let got = both.ask_on((&dotted, FACTORY), asked, &cookies, &[]).await;
                both.plain = None;
                // Whether it lives the program says whatever it is asked by.
                let there = if path == "/health" { 200 } else { 404 };
                assert_eq!(got[1].status, there, "{dotted}{path}: {got:?}");
                found.keep(who, &got);
            }
        }
        found.over(both).await;
    }
    found.same();
}

/// Who asks for a page unless it is any that they have hears at both that they have
/// it. The program sends the one that asks to sign in all the same.
#[tokio::test]
async fn whoever_has_any_page_is_told_so_by_both_but_for_the_sign_in() {
    let mut found = Found::default();
    let mut kept = 0;
    for who in [Who::Nobody, Who::Visitor] {
        let mut both = Both::of(who).await;
        both.aside = &[&ANY_TAG];
        for site in Site::ALL {
            let at = host(site, FACTORY);
            for route in core_routes(site) {
                let (method, path) = request_of(&route, FACTORY);
                if method != "GET" {
                    continue;
                }
                let what = (route.handler, method, [&*path, &*path]);
                let (at, none) = ((&*at, FACTORY), [None, None]);
                let plain = both.ask_each(at, what, &none, &[]).await;
                let tags = plain
                    .each_ref()
                    .map(|came| came.headers.get("etag").cloned());
                both.plain = Some(plain.map(|came| came.got));
                let any = [("if-none-match", "*")];
                let wrong = both.wrong.len();
                let got = both.ask_each(at, what, &none, &any).await;
                both.plain = None;
                if got.iter().all(|came| came.got.status == 304) {
                    // Each names its own tag, which its page had, and nothing else.
                    let again = got.each_ref().map(|came| came.headers.get("etag").cloned());
                    assert_eq!(again, tags, "{path}");
                    let [ours, theirs] = got.each_ref().map(|came| {
                        let mut got = came.got.clone();
                        got.headers.retain(|(name, _)| name != "etag");
                        got
                    });
                    assert_eq!(ours, theirs, "{path}");
                    both.wrong.truncate(wrong);
                    kept += 1;
                }
                found.keep(who, &got.map(|came| came.got));
            }
        }
        found.over(both).await;
    }
    found.same();
    assert!(kept > 5, "{kept}");
}
