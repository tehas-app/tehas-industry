//! The site: its setup, alone or split, the making of handles, the meter,
//! the holds of a spent pool, and the callers' names.

use std::collections::HashSet;
use std::sync::Arc;

use crate::fake;
use tehas_ports::fake::{FakeSite, MemoryLedger, NoticeLog, World};
use tehas_ports::{
    Actor, At, Health, HealthState, Holder, HolderId, Outcome, PersonKey, Pool, PortName, Realm,
    Refusal, SameItem, Scope, Secret, Setup, Site, Token, Whose,
};

use super::super::bridge::blocking;
use super::super::callers;
use super::super::identity::login;
use super::super::pools::Asked;
use super::super::replay::{Exchange, Heard, Player, Recording, Step};
use super::super::site::{self, GitHub, Options};
use super::super::wire::{Ask, Fault};
use super::{C, REPO, keyring, rig};
use crate::Method;

/// A site that sends nothing: it plays an empty recording.
fn quiet(realms: Vec<Realm>) -> Arc<GitHub> {
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, keyring);
    options.realms = realms;
    options.play = Some(Arc::new(Player::new(Recording {
        fixture: String::new(),
        steps: Vec::new(),
    })));
    GitHub::new(options).expect("a quiet site")
}

/// The read the holds' tests send: the fixture project.
const READ: &str = super::REPO_PATH;

fn refused<T>(got: tehas_ports::Got<T>) -> Option<Outcome> {
    got.err()
}

#[test]
fn github_alone_serves_both_realms() {
    let setup = site::setup(quiet(vec![Realm::CodeHost, Realm::Tickets]));
    let ours = Actor::Ours(Scope::Full);
    assert!(setup.identity(Realm::CodeHost, &ours, C).is_ok());
    assert!(setup.identity(Realm::Tickets, &ours, C).is_ok());
    // The code host's handle is slice 4's, the tickets and blueprints
    // handles slice 5's, each reached from the site.
    assert!(setup.code_host(&ours, C).is_ok());
    assert!(setup.code_host(&Actor::Anonymous, C).is_ok());
    assert!(setup.tickets(&ours, C).is_ok());
    assert!(setup.tickets(&Actor::Anonymous, C).is_ok());
    assert!(setup.blueprints(&ours, C).is_ok());
    assert!(setup.blueprints(&Actor::Anonymous, C).is_ok());
    // The board is slice 9's, the ticket and blueprint writes slice 8's,
    // the code host's writes slice 10's, each reached from the site; an
    // anonymous actor gets no write.
    assert!(setup.board(&ours, C).is_ok());
    assert!(setup.ticket_writes(&ours, C).is_ok());
    assert!(setup.blueprint_writes(&ours, C).is_ok());
    assert!(setup.code_host_writes(&ours, C).is_ok());
    assert_eq!(
        refused(setup.code_host_writes(&Actor::Anonymous, C)),
        Some(Outcome::Forbidden)
    );
    assert_eq!(
        refused(setup.ticket_writes(&Actor::Anonymous, C)),
        Some(Outcome::Forbidden)
    );
    assert_eq!(
        refused(setup.blueprint_writes(&Actor::Anonymous, C)),
        Some(Outcome::Forbidden)
    );
}

#[test]
fn github_as_the_code_host_of_a_split_setup() {
    let world = World::new();
    let tickets: Arc<dyn Site> = Arc::new(FakeSite::realm(&world, Realm::Tickets));
    let code_host = quiet(vec![Realm::CodeHost]);
    let setup = site::split(
        Arc::clone(&code_host),
        Arc::clone(&tickets),
        Arc::new(SameItem),
    )
    .expect("a split setup");
    assert!(matches!(setup, Setup::Split(_)));
    let ours = Actor::Ours(Scope::Full);
    // Tickets come from the tickets site; GitHub is asked for none.
    assert!(setup.tickets(&ours, C).is_ok());
    assert_eq!(
        refused(code_host.tickets(&ours, C)),
        Some(Outcome::Refused(Refusal::Unsupported))
    );
    assert!(setup.identity(Realm::CodeHost, &ours, C).is_ok());
    // The code host's and the blueprints' handles are GitHub's.
    assert!(setup.code_host(&ours, C).is_ok());
    assert!(code_host.code_host(&ours, C).is_ok());
    assert!(setup.blueprints(&ours, C).is_ok());
    assert!(code_host.blueprints(&ours, C).is_ok());
    assert!(code_host.blueprint_writes(&ours, C).is_ok());
    // GitHub as the code host alone writes no ticket and serves no board,
    // which joins both realms.
    let unsupported = Some(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(refused(code_host.ticket_writes(&ours, C)), unsupported);
    assert_eq!(refused(code_host.board(&ours, C)), unsupported);
    // A GitHub of both realms is no code host of a split.
    let both = quiet(vec![Realm::CodeHost, Realm::Tickets]);
    assert!(site::split(both, tickets, Arc::new(SameItem)).is_err());
}

#[test]
fn a_handle_is_made_only_for_an_actor_it_can_act_as() {
    let site = quiet(vec![Realm::CodeHost, Realm::Tickets]);
    let anonymous = Actor::Anonymous;
    assert!(site.identity(&anonymous, C).is_ok());
    assert_eq!(
        refused(site.ticket_writes(&anonymous, C)),
        Some(Outcome::Forbidden)
    );
    assert_eq!(
        refused(site.identity(&Actor::Person(PersonKey::new("nobody")), C)),
        Some(Outcome::SignedOut)
    );
    assert_eq!(
        refused(site.identity(&Actor::Deploy(PersonKey::new("nobody")), C)),
        Some(Outcome::SignedOut)
    );
    assert_eq!(
        refused(site.identity(&Actor::Ours(Scope::Unknown), C)),
        Some(Outcome::Forbidden)
    );
    assert_eq!(
        refused(site.identity(&Actor::Operator, C)),
        Some(Outcome::Refused(Refusal::Unsupported))
    );
}

#[tokio::test]
async fn a_spent_pool_is_held_with_no_request_until_its_reset() {
    let reset = net::now() + 600;
    let r = rig(|_| {});
    r.fake.with(|mut s| {
        s.limited = Some(fake::Limited {
            graphql: false,
            reset,
        });
        s
    });
    let site = Arc::clone(&r.site);
    let answers = blocking(&r.site, C, move |_| {
        let mut h = site.port(
            &Actor::Ours(Scope::Full),
            C,
            PortName::CodeHost,
            false,
            site.deadline(),
        )?;
        let holder = tehas_ports::Holder::Ours(tehas_ports::HolderId::new("installation:77"));
        let ask = || {
            let mut a = Ask::new(Method::GET, READ);
            a.token = Some(tehas_ports::Secret::new(fake::TOKEN));
            a
        };
        let first = h.exchange(Asked::Read, ask(), &holder)?;
        let first = super::super::outcome::of(&first, Asked::Read, net::now());
        let second = h.exchange(Asked::Read, ask(), &holder).map(|_| ());
        // Another pool of the same holder still goes out.
        let mut search = ask();
        search.path = "/search/issues?q=held".into();
        let other = h.exchange(Asked::Search, search, &holder).map(|a| a.status);
        Ok((first, second, other))
    })
    .await
    .expect("the pass");
    let spent = Outcome::Spent {
        pool: Pool::Calls,
        until: tehas_ports::At::new(reset),
    };
    assert_eq!(answers.0, Err(spent.clone()));
    assert_eq!(answers.1, Err(spent));
    assert!(answers.2.is_ok());
    assert_eq!(r.requests(), 2, "the held read was not sent");
}

#[test]
fn an_accounts_two_spellings_are_one_login() {
    let (rest, bot) = login("Acme-Industry[bot]");
    let (graphql, _) = login("acme-industry");
    assert_eq!(rest, graphql);
    assert!(bot);
    assert!(!login("someone").1);
}

#[test]
fn every_caller_has_a_name_of_its_own() {
    let mut seen = HashSet::new();
    for caller in callers::ALL {
        let name = caller.as_str();
        assert!(seen.insert(name), "{name} twice");
        let (program, what) = name.split_once('.').expect("program.what");
        assert!(!program.is_empty() && !what.is_empty(), "{name}");
    }
}

#[test]
fn a_port_this_copy_does_not_know_fails_closed() {
    let site = quiet(vec![Realm::CodeHost, Realm::Tickets]);
    let made = site.port(
        &Actor::Ours(Scope::Full),
        C,
        PortName::Unknown,
        false,
        site.deadline(),
    );
    assert_eq!(made.err(), Some(Outcome::Refused(Refusal::Unsupported)));
}

#[tokio::test]
async fn a_key_signed_in_again_is_told_of_its_next_sign_out_again() {
    let r = rig(|_| {});
    let key = PersonKey::new("given");
    let expired = || Token::new(Secret::new("ghs_pastitstime"), At::new(net::now() - 10));
    for round in 1..=2 {
        r.keyring.give(key.clone(), expired(), Scope::Read);
        let again = key.clone();
        let got = blocking(&r.site, C, move |h| {
            // Two handles meet the expired token: the keyring hears once.
            let first = h.identity(&Actor::Given(again.clone())).map(|_| ());
            let second = h.identity(&Actor::Given(again)).map(|_| ());
            Ok((first, second))
        })
        .await
        .expect("the pass");
        assert_eq!(got, (Err(Outcome::SignedOut), Err(Outcome::SignedOut)));
        assert_eq!(r.told(), round, "round {round}");
    }
    assert_eq!(r.requests(), 0);
}

/// A site that plays `steps`, each an answer to a `GET` of `READ`.
fn playing(steps: Vec<Heard>) -> (Arc<GitHub>, Arc<Player>) {
    playing_with(steps, None)
}

/// `playing`, wired to `health` when given, as a `Program` wires a site.
fn playing_with(steps: Vec<Heard>, health: Option<site::Health>) -> (Arc<GitHub>, Arc<Player>) {
    let player = Arc::new(Player::new(Recording {
        fixture: String::new(),
        steps: steps
            .into_iter()
            .map(|answer| {
                Step::Asked(Exchange {
                    method: "GET".to_owned(),
                    path: READ.to_owned(),
                    body: None,
                    tag: None,
                    bearer: None,
                    answer,
                })
            })
            .collect(),
    }));
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, keyring);
    options.play = Some(Arc::clone(&player));
    options.health = health;
    (GitHub::new(options).expect("a playing site"), player)
}

/// A ledger in memory, a sink the test reads, and the system's clock, as
/// two programs on one trust domain's ledger share them.
fn shared_health() -> (site::Health, Arc<MemoryLedger>, Arc<NoticeLog>) {
    let ledger = Arc::new(MemoryLedger::new());
    let sink = Arc::new(NoticeLog::new());
    let health = site::Health {
        ledger: Arc::clone(&ledger) as _,
        notices: Arc::clone(&sink) as _,
        clock: Arc::new(|| At::new(net::now())),
    };
    (health, ledger, sink)
}

/// A pool one site meets spent is kept in the ledger: another site on the
/// same ledger, another program's, holds its holder's calls in that pool
/// with no request, and the change is said once.
#[test]
fn a_spent_pool_in_the_ledger_holds_every_site_on_it() {
    let (health, ledger, sink) = shared_health();
    let (first, player) = playing_with(
        vec![Heard::Answer {
            status: 429,
            headers: vec![("retry-after".to_owned(), "600".to_owned())],
            body: String::new(),
        }],
        Some(health.clone()),
    );
    let holder = Holder::Ours(HolderId::new("installation:77"));
    let (got, _) = read(&first, &holder);
    let Err(Outcome::Spent { pool, until }) = got else {
        panic!("a 429 is spent: {got:?}");
    };
    assert!(player.misses().is_empty(), "{:?}", player.misses());
    let (second, nothing) = playing_with(Vec::new(), Some(health));
    let (held, _) = read(&second, &holder);
    assert_eq!(held, Err(Outcome::Spent { pool, until }));
    assert!(nothing.misses().is_empty(), "the held read was not sent");
    assert!(
        ledger.states().iter().any(
            |(_, whose, state)| *whose == Whose::Pool(holder.clone(), pool)
                && matches!(state, HealthState::Spent { .. })
        ),
        "{:?}",
        ledger.states()
    );
    // Counted here, over every notice told: a match on what it was, never
    // on one whole notice, so a second one with another time is counted.
    assert_eq!(
        sink.all()
            .iter()
            .filter(|n| matches!(n.what, Health::Spent { .. }))
            .count(),
        1
    );
}

/// A request that never left this side (past its deadline here) is not
/// GitHub's answer: nothing of it reaches the ledger.
#[test]
fn a_request_that_never_left_is_not_given_to_the_ledger() {
    let (health, ledger, sink) = shared_health();
    let (site, _) = playing_with(vec![Heard::Fault(Fault::Past)], Some(health));
    let holder = Holder::Ours(HolderId::new("installation:77"));
    let (got, _) = read(&site, &holder);
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: tehas_ports::Passing::Timeout,
            sent: tehas_ports::Sent::No,
        })
    );
    assert!(ledger.states().is_empty(), "{:?}", ledger.states());
    assert!(sink.all().is_empty());
}

fn read(site: &GitHub, holder: &Holder) -> (tehas_ports::Got<()>, tehas_ports::Got<()>) {
    let mut h = site
        .port(
            &Actor::Anonymous,
            C,
            PortName::CodeHost,
            false,
            site.deadline(),
        )
        .expect("a handle");
    let ask = || Ask::new(Method::GET, READ);
    let first = h
        .exchange(Asked::Read, ask(), holder)
        .and_then(|a| super::super::outcome::of(&a, Asked::Read, net::now()));
    let second = h.exchange(Asked::Read, ask(), holder).map(|_| ());
    (first, second)
}

#[test]
fn a_429_that_names_no_reset_is_held_too() {
    let (site, player) = playing(vec![Heard::Answer {
        status: 429,
        headers: Vec::new(),
        body: String::new(),
    }]);
    let holder = Holder::Ours(HolderId::new("installation:77"));
    let before = net::now();
    let (first, second) = read(&site, &holder);
    let Err(Outcome::Spent { pool, until }) = first else {
        panic!("a bare 429 is spent: {first:?}");
    };
    assert_eq!(pool, Pool::Calls);
    assert!(until.secs() >= before + 60);
    assert_eq!(second, Err(Outcome::Spent { pool, until }));
    assert!(player.misses().is_empty(), "{:?}", player.misses());
}

#[test]
fn a_request_that_may_have_gone_out_is_metered() {
    let (site, _) = playing(vec![Heard::Fault(Fault::Lost), Heard::Fault(Fault::Late)]);
    let holder = Holder::Ours(HolderId::new("installation:77"));
    let (first, second) = read(&site, &holder);
    let maybe = |why| Outcome::Unavailable {
        why,
        sent: tehas_ports::Sent::Maybe,
    };
    assert_eq!(first, Err(maybe(tehas_ports::Passing::Unreachable)));
    assert_eq!(second, Err(maybe(tehas_ports::Passing::Timeout)));
    let rows = site.meter();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].calls, rows[0].points), (2, 2));
}

#[test]
fn the_sites_marker_text_is_the_tables_in_a_setup_and_a_view() {
    use tehas_ports::{BlueprintNo, Marker, QuestionKind};
    let site = quiet(vec![Realm::CodeHost, Realm::Tickets]);
    let setup = site::setup(Arc::clone(&site));
    let question = Marker::Question {
        kind: QuestionKind::Park,
        blueprint: BlueprintNo::new(7).expect("a number"),
        turn: std::num::NonZeroU32::MIN,
    };
    let cleared = Marker::HoldCleared;
    for m in [question, cleared] {
        let text = super::super::words::marker_text(&m);
        assert!(!text.is_empty(), "{m:?}");
        assert_eq!(site.marker_text(&m), text);
        assert_eq!(setup.marker_text(Realm::Tickets, &m), text);
        assert_eq!(site.until(At::new(1)).marker_text(&m), text);
    }
    assert_eq!(site.marker_text(&Marker::Unknown), "");
}

/// Health's law of a held read, on the code host's anonymous handle of a
/// site wired to the ledger: during an outage, a read whose pool the
/// ledger holds spent answers `Spent` with no request and raises no
/// `Recovered`.
#[test]
fn health_a_held_read_raises_no_recovered() {
    let (health, ledger, sink) = shared_health();
    let (site, player) = playing_with(Vec::new(), Some(health));
    let mut h = site
        .code_host(&Actor::Anonymous, C)
        .expect("an anonymous code host handle");
    let host = tehas_ports::HostId::new("github.com");
    let requests = || u32::try_from(player.misses().len()).unwrap_or(u32::MAX);
    let law = tehas_ports::laws::health::a_held_read_raises_no_recovered(
        h.as_mut(),
        tehas_ports::laws::health::Wiring {
            ledger: ledger.as_ref(),
            sink: sink.as_ref(),
            host: &host,
            requests: &requests,
        },
        &Holder::Anonymous(tehas_ports::HolderId::new("anonymous")),
        tehas_ports::Pool::Calls,
        At::new(net::now()),
    );
    assert_eq!(law, Ok(()));
    assert!(player.misses().is_empty(), "{:?}", player.misses());
}
