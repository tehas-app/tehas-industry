//! A sign-in that succeeds, step by step as a browser goes through it, at the
//! workshop and at the Interface's program: where each step leads, the cookies
//! with their attributes, the page at the end, how long it lives and how it ends.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use interface_pages::routes::{Handler, Site, core_routes};

use crate::inside::{NOW, PERSON, Workshop};
use crate::inside_routes::{
    Both, CHAT, Came, FAILED_SIGN_IN, NONCE_TAKEN_BACK, OF_THE_SIGN_IN, PRIVATE, SESSION_LIFE,
    SignsIn, Who, host,
};
use crate::inside_states::Found;
use crate::support::{FACTORY, LANDING};

const HOUR: i64 = 3600;

/// The cookies one browser keeps, by host and name.
#[derive(Default)]
struct Jar(BTreeMap<(String, String), String>);

impl Jar {
    /// Keeps what an answer of `host` sets, and drops what it takes back.
    fn take(&mut self, host: &str, came: &Came) {
        for set in came.headers.get_all("set-cookie") {
            let set = set.to_str().unwrap();
            let (name, value) = set.split(';').next().unwrap().split_once('=').unwrap();
            let key = (host.to_owned(), name.to_owned());
            if value.is_empty() || set.contains("Max-Age=0") {
                self.0.remove(&key);
            } else {
                self.0.insert(key, value.to_owned());
            }
        }
    }

    fn of(&self, host: &str) -> Option<String> {
        let its = self.0.iter().filter(|((at, _), _)| at == host);
        let its: Vec<_> = its.map(|((_, name), v)| format!("{name}={v}")).collect();
        (!its.is_empty()).then(|| its.join("; "))
    }

    /// The hosts it has a session of.
    fn sessions(&self) -> Vec<&(String, String)> {
        let is = |(_, name): &&(String, String)| name.contains("session");
        self.0.keys().filter(is).collect()
    }
}

/// One browser at each side, which go the same way.
struct Browsers {
    both: Both,
    /// What it takes, beside its cookies.
    takes: &'static [(&'static str, &'static str)],
    jars: [Jar; 2],
}

/// The route of `site` that `path` is of, among those a sign-in leads over.
fn handler_of(site: Site, path: &str) -> Handler {
    let path = path.split('?').next().unwrap();
    let is = |shape: &str| {
        let shape = shape.replace("{factory}", FACTORY).replace("{n}", "9");
        shape == path
    };
    let routes = core_routes(site).into_iter();
    let route = routes
        .into_iter()
        .find(|r| is(r.registration.prefix.as_str()));
    route
        .unwrap_or_else(|| panic!("no route for {path}"))
        .handler
}

/// The site and the path that `to` names, for one asked at `host`. None where
/// people are signed in, which is elsewhere.
fn place(to: &str, host: &str) -> Option<(String, String)> {
    let Some(rest) = to.strip_prefix("https://") else {
        return Some((host.to_owned(), to.to_owned()));
    };
    let (at, path) = rest.split_at(rest.find('/').unwrap());
    let ours = at.ends_with(".example.org");
    ours.then(|| (at.to_owned(), path.to_owned()))
}

/// The address of whoever signs people in, without the state.
fn no_state(to: &str) -> String {
    let (start, state) = to.split_once("state=").unwrap();
    let rest = state.split_once('&').map_or("", |(_, rest)| rest);
    format!("{start}{rest}")
}

impl Browsers {
    async fn new() -> Browsers {
        let copies = std::path::Path::new(interface_program::views::COPIES_FOLDER);
        let w = Workshop::read().await;
        let mut both = Both::by(w, Who::Operator, copies, SignsIn::Industry).await;
        both.aside = &[&SESSION_LIFE];
        let jars = Default::default();
        let takes = &[];
        Browsers { both, jars, takes }
    }

    async fn ask(&mut self, method: &str, at: &str, paths: [&str; 2]) -> [Came; 2] {
        let sites = Site::ALL.into_iter();
        let site = sites.into_iter().find(|s| host(*s, FACTORY) == at).unwrap();
        let handler = handler_of(site, paths[0]);
        let cookies = self.jars.each_ref().map(|jar| jar.of(at));
        let asked = (handler, method, paths);
        let came = self
            .both
            .ask_each((at, FACTORY), asked, &cookies, self.takes)
            .await;
        // Each step of the way has a code, a state, a nonce or a session: the program
        // says of each that nobody keeps it, also where the workshop does not.
        if OF_THE_SIGN_IN.contains(&handler) {
            let kept = came[1].got.header("cache-control");
            assert_eq!(kept, Some(PRIVATE), "{at}{}: {:?}", paths[1], came[1].got);
        }
        for (jar, came) in self.jars.iter_mut().zip(&came) {
            jar.take(at, came);
        }
        let sessions = self.jars.each_ref().map(Jar::sessions);
        assert_eq!(sessions[0], sessions[1], "{at}{paths:?}");
        came
    }

    /// Goes to `path` on `at` and on to wherever that leads, and signs in with
    /// `code` where it is asked to. Gives the steps, and the last answers.
    async fn go(&mut self, at: &str, path: &str, code: &str) -> (Vec<String>, [Came; 2]) {
        let mut now = [
            (at.to_owned(), path.to_owned()),
            (at.to_owned(), path.to_owned()),
        ];
        let mut steps = Vec::new();
        loop {
            assert!(steps.len() < 12, "round and round: {steps:#?}");
            assert_eq!(now[0].0, now[1].0, "after {steps:?}");
            let at = now[0].0.clone();
            let paths = [now[0].1.as_str(), now[1].1.as_str()];
            // What is made up stands in the query alone.
            let step = paths[0].split(['?', '#']).next().unwrap();
            steps.push(format!("{at}{step}"));
            let came = self.ask("GET", &at, paths).await;
            let mut links = Vec::new();
            let to = [0, 1].map(|n| {
                let came = &came[n];
                let Some(to) = came.headers.get("location") else {
                    // One that failed ends here, whatever its page offers.
                    if came.got.status >= 400 {
                        return None;
                    }
                    // The page that asks to sign in has one button.
                    let button = "class=\"signin-button\" href=\"";
                    let to = came.got.body.split_once(button)?.1;
                    let to = to.split('"').next().unwrap();
                    // Its address names the state it was asked by.
                    let own = paths[n].split_once("state=").map_or("", |(_, state)| state);
                    return Some((at.clone(), to.replace("<state>", own)));
                };
                let to = to.to_str().unwrap();
                Some(place(to, &at).unwrap_or_else(|| {
                    links.push(no_state(to));
                    let state = to.split_once("state=").unwrap().1;
                    let state = state.split('&').next().unwrap();
                    let path = format!("/auth/callback?code={code}&state={state}");
                    (LANDING.to_owned(), path)
                }))
            });
            assert!(
                links.is_empty() || links.len() == 2 && links[0] == links[1],
                "{links:?}"
            );
            now = match to {
                [Some(ours), Some(theirs)] => [ours, theirs],
                [None, None] => return (steps, came),
                _ => panic!("one goes on: {steps:?}\n{}", self.both.wrong),
            };
        }
    }

    /// Whether each side still knows the person of the landing site's session.
    async fn alive(&mut self, after: i64, from: i64) -> [bool; 2] {
        let origin = format!("https://{LANDING}");
        let auth = self.both.r.w.auth.as_ref().unwrap();
        let ours = auth.person_at(&origin, self.jars[0].of(LANDING).as_deref(), from + after);
        let program = &self.both.program;
        program.clock.store(NOW + after, Ordering::SeqCst);
        let path = format!("/factory/{FACTORY}/milestones.json");
        let cookie = self.jars[1].of(LANDING).unwrap();
        let with = [("cookie", cookie.as_str())];
        let got = crate::route_snapshots::raw(program.addr, "GET", LANDING, &path, &with, None);
        let status = got.await.0;
        assert!([200, 401].contains(&status), "{status}");
        [ours.is_some(), status == 200]
    }
}

/// From each site, with no session anywhere and with one of the landing site
/// alone: every step says the same, the browser ends where it began, signed in,
/// and nowhere else for a way back that is not ours.
#[tokio::test]
async fn a_sign_in_is_the_same_from_both_step_by_step() {
    let ticket = host(Site::Host, FACTORY);
    let chat = format!("/chat/{FACTORY}");
    let mut found = Found::default();
    for (at, path, end) in [
        (LANDING, "/auth/signin", "/"),
        (
            LANDING,
            "/auth/signin?back=%2Ffactory%2Facme-web%3Fa%3D1%26b",
            "/factory/acme-web",
        ),
        (LANDING, "/auth/signin?back=%2F%2Felsewhere.example%2F", "/"),
        (
            LANDING,
            "/auth/signin?back=https%3A%2F%2Felsewhere.example%2F",
            "/",
        ),
        (CHAT, &*chat, &*chat),
        (&*ticket, "/ticket/9", "/ticket/9"),
    ] {
        let mut b = Browsers::new().await;
        let (steps, came) = b.go(at, path, "good").await;
        assert_eq!(
            steps.last(),
            Some(&format!("{at}{end}")),
            "{steps:#?} {}",
            b.both.wrong
        );
        let back = |step: &String| step.ends_with("/auth/callback");
        assert_eq!(
            steps.iter().filter(|step| back(step)).count(),
            1,
            "{steps:#?}"
        );
        for came in &came {
            assert_eq!(came.got.status, 200, "{at}{path}: {:?}", came.got);
            assert!(came.got.body.contains(PERSON), "{at}{path}");
        }
        // The session of the landing site is enough for every other one.
        for (at, path) in [(LANDING, "/"), (CHAT, &*chat), (&*ticket, "/ticket/9")] {
            let (steps, came) = b.go(at, path, "none").await;
            assert_eq!(steps.last(), Some(&format!("{at}{path}")), "{steps:#?}");
            assert!(came.iter().all(|came| came.got.status == 200), "{steps:#?}");
        }
        // And it ends for each of them.
        b.ask("POST", LANDING, ["/auth/signout"; 2]).await;
        for (at, path) in [
            (LANDING, format!("/factory/{FACTORY}/milestones.json")),
            (CHAT, "/api/factories".to_owned()),
            (&*ticket, "/api/ticket/9".to_owned()),
        ] {
            let came = b.ask("GET", at, [&path; 2]).await;
            assert!(
                came.iter().all(|came| came.got.status == 401),
                "{at}: {came:?}"
            );
        }
        found.over(b.both).await;
    }
    found.same();
}

/// A code that is taken by nobody signs nobody in, and the browser that began it
/// has no session after it.
#[tokio::test]
async fn a_sign_in_that_is_refused_at_the_end_is_the_same_from_both() {
    let mut found = Found::default();
    let page = &[("accept", "text/html")];
    let known: [(_, &[_]); 2] = [
        (&[][..], &[&NONCE_TAKEN_BACK]),
        (page, &[&FAILED_SIGN_IN, &NONCE_TAKEN_BACK]),
    ];
    for (takes, aside) in known {
        let mut b = Browsers::new().await;
        (b.takes, b.both.aside) = (takes, aside);
        let (steps, came) = b.go(LANDING, "/auth/signin?back=%2F", "bad").await;
        assert_eq!(steps.len(), 2, "{steps:#?}");
        assert!(came.iter().all(|came| came.got.status >= 400), "{came:?}");
        assert!(b.jars.iter().all(|jar| jar.sessions().is_empty()));
        found.over(b.both).await;
    }
    found.same_on(&[Handler::AuthCallback]);
}

/// A session that is not used for twelve hours is over on both. One that is used
/// goes on at the workshop, and is over at the program a day after the sign-in:
/// that is how the program is written down.
#[tokio::test]
async fn a_sign_in_lives_as_long_at_both_but_for_the_day_s_end() {
    for (asked, last) in [
        (&[HOUR][..], (13 * HOUR + 1, [false, false])),
        (&[HOUR, 12 * HOUR], (24 * HOUR + 1, [false, false])),
        (&[HOUR, 13 * HOUR], (25 * HOUR - 1, [true, false])),
        (
            &[11 * HOUR, 22 * HOUR, 24 * HOUR],
            (24 * HOUR + 1, [true, false]),
        ),
    ] {
        let mut b = Browsers::new().await;
        b.go(LANDING, "/auth/signin", "good").await;
        let from = net::now();
        for after in asked {
            assert_eq!(b.alive(*after, from).await, [true, true], "after {after}");
        }
        let (after, lives) = last;
        assert_eq!(b.alive(after, from).await, lives, "after {after}");
        b.both.program.stop().await;
    }
}
