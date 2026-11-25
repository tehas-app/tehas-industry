//! What slice 4's tests of the identity and code host reads share: a site
//! that plays a hand-made recording, each request named as the adapter
//! asks it, and the failures every request of a read is tested with.
//!
//! The samples under `samples/` are made by hand in GitHub's shapes, with
//! the fixture's names alone. A GraphQL request's body is built by the code
//! that sends it, so a replay matches the question the adapter asks.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tehas_ports::{
    Actor, At, CodeHost, Covers, Identity, Outcome, Passing, PersonKey, Pool, Scope, Secret, Sent,
    SiteId, Token, TokenStore, Unread,
};

use super::super::identity::graphql_body;
use super::super::pools::GRAPHQL;
use super::super::replay::{Exchange, Heard, Player, Recording, Step};
use super::super::site::{GitHub, Options};
use super::super::tokens::Tokens;
use super::super::wire::Fault;
use super::{C, REPO, keyring};

/// The person whose session the tests sign in.
pub(super) const PERSON: &str = "s1";

/// One request as the adapter sends it.
#[derive(Clone)]
pub(super) enum Q {
    /// A REST read of a path under the API root.
    Get(String),
    /// A GraphQL question, by its body.
    Ask(String),
}

impl Q {
    /// A GraphQL question of `query` with `variables`, as the adapter
    /// sends it.
    pub(super) fn ask(query: &str, variables: &impl serde::Serialize) -> Q {
        Q::Ask(graphql_body(query, variables))
    }

    fn graphql(&self) -> bool {
        matches!(self, Q::Ask(_))
    }

    /// The pool a request of this kind spends.
    pub(super) fn pool(&self) -> Pool {
        if self.graphql() {
            Pool::Priced
        } else {
            Pool::Calls
        }
    }

    pub(super) fn step(&self, answer: Heard) -> Step {
        let (method, path, body) = match self {
            Q::Get(path) => ("GET", path.clone(), None),
            Q::Ask(body) => ("POST", GRAPHQL.to_owned(), Some(body.clone())),
        };
        Step::Asked(Exchange {
            method: method.to_owned(),
            path,
            body,
            tag: None,
            bearer: None,
            answer,
        })
    }
}

/// GitHub's answer of `status` and `body`, no header.
pub(super) fn answer(status: u16, body: &str) -> Heard {
    Heard::Answer {
        status,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

/// A 200 of `body`.
pub(super) fn ok(body: &str) -> Heard {
    answer(200, body)
}

/// A site of `REPO` that plays `steps`, with the factory's token kept and
/// a person signed in, and how often the keyring told of a sign-out.
pub(super) struct Played {
    pub(super) site: Arc<GitHub>,
    pub(super) player: Arc<Player>,
    pub(super) tokens: Arc<Tokens>,
    told: Arc<std::sync::atomic::AtomicUsize>,
}

pub(super) fn played(steps: Vec<Step>) -> Played {
    played_with_bot(steps, None)
}

/// `played`, on a site given `bot` as the user id of the App's bot
/// account.
pub(super) fn played_with_bot(steps: Vec<Step>, bot: Option<u64>) -> Played {
    played_as(steps, bot, false)
}

/// `played_with_bot`, on a site that holds the App's key, so it can read
/// the App's login from `/app`.
pub(super) fn played_keyed(steps: Vec<Step>, bot: Option<u64>) -> Played {
    played_as(steps, bot, true)
}

fn played_as(steps: Vec<Step>, bot: Option<u64>, keyed: bool) -> Played {
    let player = Arc::new(Player::new(Recording {
        fixture: "acme/web, hand-made in GitHub's shapes".to_owned(),
        steps,
    }));
    let (keyring, told) = keyring();
    keyring.person(
        PersonKey::new(PERSON),
        "octo-person",
        Secret::new("gho_personsession"),
    );
    let tokens = Arc::new(Tokens::new());
    let kept = Token::new(Secret::new("ghs_keptforreads"), At::new(net::now() + 3600));
    tokens.keep(&Covers::Site(SiteId::new(REPO)), Scope::Full, &kept);
    let mut options = Options::new("industry-test", REPO, keyring);
    options.tokens = Arc::clone(&tokens) as _;
    options.play = Some(Arc::clone(&player));
    options.bot = bot;
    if keyed {
        options.app = Some(super::app());
    }
    Played {
        site: GitHub::new(options).expect("a playing site"),
        player,
        tokens,
        told,
    }
}

/// A code host handle of `site` for `by`, bound to `deadline`, by the
/// route `Site::code_host` and a pass take.
pub(super) fn code_host_of(
    site: &GitHub,
    by: &Actor,
    deadline: Instant,
) -> Box<dyn CodeHost + Send> {
    site.code_host_until(by, C, deadline)
        .expect("a code host handle")
}

/// The factory's account, as most reads are asked.
pub(super) fn ours() -> Actor {
    Actor::Ours(Scope::Full)
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

impl Played {
    pub(super) fn code_host(&self, by: &Actor) -> Box<dyn CodeHost + Send> {
        code_host_of(&self.site, by, deadline())
    }

    pub(super) fn identity(&self, by: &Actor) -> Box<dyn Identity + Send> {
        self.site
            .identity_until(by, C, deadline())
            .expect("an identity handle")
    }

    /// Every step was asked, in order, and nothing else.
    pub(super) fn all_asked(&self) {
        assert!(
            self.player.misses().is_empty(),
            "{:?}",
            self.player.misses()
        );
        assert_eq!(self.player.left(), 0, "steps not asked");
    }

    /// How many requests the meter counted, by pool.
    pub(super) fn calls(&self, pool: Pool) -> u32 {
        tehas_ports::Site::meter(self.site.as_ref())
            .iter()
            .filter(|r| r.pool == pool)
            .map(|r| r.calls)
            .sum()
    }

    pub(super) fn told(&self) -> usize {
        self.told.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Whether the factory's kept token is still kept.
    pub(super) fn token_kept(&self) -> bool {
        self.tokens
            .kept(&Covers::Site(SiteId::new(REPO)), Scope::Full, 0)
            .is_some()
    }
}

/// A read of one operation: the requests its cheapest whole answer makes,
/// each with its good answer, and the operation itself.
pub(super) struct Read {
    pub(super) name: &'static str,
    pub(super) steps: Vec<(Q, Heard)>,
    pub(super) run: fn(&Played) -> Result<(), Outcome>,
    /// The failures a request answers otherwise, by its index and the
    /// failure's name: a 404 that the read asks after, a 204 with no body.
    pub(super) unlike: Vec<(usize, &'static str)>,
}

/// One failure GitHub answers a request with, by name, and the outcome it
/// is, given the pool the request spends.
pub(super) fn failures(q: &Q) -> Vec<(&'static str, Heard, Outcome)> {
    let pool = q.pool();
    let spent = Outcome::Spent {
        pool,
        until: At::new(0),
    };
    let mut all = vec![
        (
            "401",
            answer(401, r#"{"message":"Bad credentials"}"#),
            Outcome::SignedOut,
        ),
        (
            "403",
            answer(
                403,
                r#"{"message":"Resource not accessible by integration"}"#,
            ),
            Outcome::Forbidden,
        ),
        (
            "403 limit",
            Heard::Answer {
                status: 403,
                headers: vec![
                    ("x-ratelimit-remaining".to_owned(), "0".to_owned()),
                    (
                        "x-ratelimit-reset".to_owned(),
                        (net::now() + 600).to_string(),
                    ),
                ],
                body: r#"{"message":"API rate limit exceeded for installation ID 77."}"#.to_owned(),
            },
            spent.clone(),
        ),
        (
            "429",
            Heard::Answer {
                status: 429,
                headers: vec![("retry-after".to_owned(), "30".to_owned())],
                body: String::new(),
            },
            spent,
        ),
        (
            "404",
            answer(404, r#"{"message":"Not Found"}"#),
            Outcome::NotFound,
        ),
        (
            "502",
            answer(502, "<html>bad gateway</html>"),
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
        (
            "late",
            Heard::Fault(Fault::Late),
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ),
        (
            "malformed",
            ok(r#"{"half an answer":"#),
            Outcome::Unread(Unread::Malformed),
        ),
    ];
    if q.graphql() {
        all.push((
            "errors with data",
            ok(
                r#"{"data":{"repository":null},"errors":[{"type":"FORBIDDEN","path":["repository"],"message":"Resource not accessible by integration"}]}"#,
            ),
            Outcome::Forbidden,
        ));
        all.push((
            "rate limited",
            ok(
                r#"{"data":null,"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#,
            ),
            Outcome::Spent {
                pool,
                until: At::new(0),
            },
        ));
    }
    all
}

/// Two outcomes alike, a spent pool's time aside: it is GitHub's clock.
fn alike(a: &Outcome, b: &Outcome) -> bool {
    match (a, b) {
        (Outcome::Spent { pool: p, .. }, Outcome::Spent { pool: q, .. }) => p == q,
        _ => a == b,
    }
}

/// The read whole, then each failure on each of its requests in turn:
/// the failure's outcome, and no request after it.
pub(super) fn every_failure(read: &Read) {
    let whole = played(read.steps.iter().map(|(q, a)| q.step(a.clone())).collect());
    assert_eq!((read.run)(&whole), Ok(()), "{} whole", read.name);
    whole.all_asked();
    for (at, (q, _)) in read.steps.iter().enumerate() {
        for (name, failure, want) in failures(q) {
            if read.unlike.contains(&(at, name)) {
                continue;
            }
            let mut steps: Vec<Step> = read.steps[..at]
                .iter()
                .map(|(q, a)| q.step(a.clone()))
                .collect();
            steps.push(q.step(failure));
            let p = played(steps);
            let got = (read.run)(&p);
            assert!(
                got.as_ref().err().is_some_and(|o| alike(o, &want)),
                "{}: {name} on request {at} answered {got:?}, not {want:?}",
                read.name
            );
            p.all_asked();
        }
    }
}

/// A sample answer of `samples/`.
macro_rules! sample {
    ($name:literal) => {
        include_str!(concat!("samples/", $name))
    };
}
pub(super) use sample;
