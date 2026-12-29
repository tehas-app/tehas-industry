//! A sign-in that succeeds, step by step as a browser goes through it at the
//! Interface's program, which asks this workshop for the person: where each step
//! leads, the cookies with their attributes, the page at the end, how long it lives
//! and how it ends.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use interface_pages::routes::{Handler, Site, core_routes};

use crate::inside::{ACCOUNT, NOW, PERSON, Workshop};
use crate::inside_recorded::Recorded;
use crate::inside_routes::{
    CHAT, COPIES, Came, Front, OF_THE_SIGN_IN, PRIVATE, SignsIn, Who, attribute, host,
};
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

    /// Whether it has a session of any host.
    fn has_a_session(&self) -> bool {
        self.0.keys().any(|(_, name)| name.contains("session"))
    }
}

/// A browser at the program.
struct Browser {
    front: Front,
    /// What it takes, beside its cookies.
    takes: &'static [(&'static str, &'static str)],
    jar: Jar,
}

/// The route of `site` that `path` is of, among those a sign-in leads over.
fn handler_of(site: Site, path: &str) -> Handler {
    let path = path.split('?').next().unwrap();
    let is = |shape: &str| {
        let shape = shape.replace("{factory}", FACTORY).replace("{n}", "9");
        shape == path
    };
    let mut routes = core_routes(site).into_iter();
    let route = routes.find(|r| is(r.registration.prefix.as_str()));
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

impl Browser {
    async fn new() -> Browser {
        let w = Workshop::read().await;
        let front = Front::by(w, Who::Operator, COPIES.as_ref(), SignsIn::Industry).await;
        Browser {
            front,
            jar: Jar::default(),
            takes: &[],
        }
    }

    async fn ask(&mut self, method: &str, at: &str, path: &str) -> Came {
        let mut sites = Site::ALL.into_iter();
        let site = sites.find(|s| host(*s, FACTORY) == at).unwrap();
        let cookie = self.jar.of(at);
        let asked = self.front.ask_on(at, (method, path), &cookie, self.takes);
        let came = asked.await;
        // Each step of the way has a code, a state, a nonce or a session, so nobody
        // keeps it.
        if OF_THE_SIGN_IN.contains(&handler_of(site, path)) {
            let kept = came.got.header("cache-control");
            assert_eq!(kept, Some(PRIVATE), "{at}{path}: {:?}", came.got);
        }
        self.jar.take(at, &came);
        came
    }

    /// Goes to `path` on `at` and on to wherever that leads, and signs in with
    /// `code` where it is asked to. Gives the steps, and the last answer.
    async fn go(&mut self, at: &str, path: &str, code: &str) -> (Vec<String>, Came) {
        let (mut at, mut path) = (at.to_owned(), path.to_owned());
        let mut steps = Vec::new();
        loop {
            assert!(steps.len() < 12, "round and round: {steps:#?}");
            // What is made up stands in the query alone.
            let step = path.split(['?', '#']).next().unwrap();
            steps.push(format!("{at}{step}"));
            let came = self.ask("GET", &at, &path).await;
            let to = match came.headers.get("location") {
                Some(to) => to.to_str().unwrap().to_owned(),
                // One that failed ends here, whatever its page offers.
                None if came.got.status >= 400 => return (steps, came),
                // The page that asks to sign in has one button.
                None => match came.got.body.split_once("class=\"signin-button\" href=\"") {
                    Some((_, to)) => {
                        // Its address names the state it was asked by.
                        let own = path.split_once("state=").map_or("", |(_, state)| state);
                        to.split('"').next().unwrap().replace("<made up>", own)
                    }
                    None => return (steps, came),
                },
            };
            let to = to.as_str();
            (at, path) = place(to, &at).unwrap_or_else(|| {
                let state = to.split_once("state=").unwrap().1;
                let state = state.split('&').next().unwrap();
                let path = format!("/auth/callback?code={code}&state={state}");
                (LANDING.to_owned(), path)
            });
        }
    }

    /// Whether the program still knows the person of the landing site's session,
    /// `after` seconds after its sign-in.
    async fn is_alive(&mut self, after: i64) -> bool {
        self.front
            .program
            .clock
            .store(NOW + after, Ordering::SeqCst);
        let path = format!("/factory/{FACTORY}/milestones.json");
        let asked = ("GET", host(Site::Landing, FACTORY), path.as_str());
        let cookie = self.jar.of(LANDING);
        let status = self.front.ask_one(asked, &cookie, "").await.status;
        assert!([200, 401].contains(&status), "{status}");
        status == 200
    }

    async fn over(self, recorded: &mut Recorded) {
        self.front.program.stop().await;
        recorded.extend(self.front.recorded);
    }
}

/// From each site, with no session anywhere and with one of the landing site
/// alone: each step is as it was recorded, the browser ends where it began, signed
/// in, and nowhere else for a way back that is not ours.
#[tokio::test]
async fn a_sign_in_goes_step_by_step_and_ends_where_it_began() {
    let ticket = host(Site::Host, FACTORY);
    let chat = format!("/chat/{FACTORY}");
    let mut recorded = Recorded::default();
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
        let mut b = Browser::new().await;
        let (steps, came) = b.go(at, path, "good").await;
        assert_eq!(steps.last(), Some(&format!("{at}{end}")), "{steps:#?}");
        let back = |step: &&String| step.ends_with("/auth/callback");
        assert_eq!(steps.iter().filter(back).count(), 1, "{steps:#?}");
        assert_eq!(came.got.status, 200, "{at}{path}: {:?}", came.got);
        assert!(came.got.body.contains(PERSON), "{at}{path}");
        // The session of the landing site is enough for every other one.
        for (at, path) in [(LANDING, "/"), (CHAT, &*chat), (&*ticket, "/ticket/9")] {
            let (steps, came) = b.go(at, path, "none").await;
            assert_eq!(steps.last(), Some(&format!("{at}{path}")), "{steps:#?}");
            assert_eq!(came.got.status, 200, "{steps:#?}");
            // The number of the account that the workshop heard of, on each site.
            let account = attribute(&came.got.body, "data-account");
            assert_eq!(account, Some(ACCOUNT), "{at}{path}: {:?}", came.got);
        }
        // And it ends for each of them.
        b.ask("POST", LANDING, "/auth/signout").await;
        for (at, path) in [
            (LANDING, format!("/factory/{FACTORY}/milestones.json")),
            (CHAT, "/api/factories".to_owned()),
            (&*ticket, "/api/ticket/9".to_owned()),
        ] {
            let came = b.ask("GET", at, &path).await;
            assert_eq!(came.got.status, 401, "{at}: {came:?}");
        }
        b.over(&mut recorded).await;
    }
    recorded.is("a_sign_in");
}

/// A code that is taken by nobody signs nobody in, and the browser that began it
/// has no session after it.
#[tokio::test]
async fn a_sign_in_that_is_refused_at_the_end_leaves_no_session() {
    let mut recorded = Recorded::default();
    for takes in [&[][..], &[("accept", "text/html")]] {
        let mut b = Browser::new().await;
        b.takes = takes;
        let (steps, came) = b.go(LANDING, "/auth/signin?back=%2F", "bad").await;
        assert_eq!(steps.len(), 2, "{steps:#?}");
        assert_eq!(came.got.status, 400, "{came:?}");
        assert!(!b.jar.has_a_session());
        b.over(&mut recorded).await;
    }
    recorded.is("a_sign_in_refused");
}

/// A session that is not used for twelve hours is over, and so is one that is used,
/// a day after the sign-in.
#[tokio::test]
async fn a_sign_in_lives_for_twelve_idle_hours_and_a_day_at_most() {
    for (asked, over) in [
        (&[HOUR][..], 13 * HOUR + 1),
        (&[HOUR, 12 * HOUR], 24 * HOUR + 1),
        (&[HOUR, 13 * HOUR], 25 * HOUR - 1),
        (&[11 * HOUR, 22 * HOUR, 24 * HOUR], 24 * HOUR + 1),
    ] {
        let mut b = Browser::new().await;
        b.go(LANDING, "/auth/signin", "good").await;
        for after in asked {
            assert!(b.is_alive(*after).await, "after {after}");
        }
        assert!(!b.is_alive(over).await, "after {over}");
        b.front.program.stop().await;
    }
}
