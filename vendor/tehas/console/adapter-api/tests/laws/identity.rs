//! The ports' laws of identity, run against a component: the probe
//! (`tests/probe`) answers the adapter's world from the ports' fakes, and
//! the shim reads it back as `tehas_ports::Identity`. Each law is the one
//! `console/ports/tests/laws.rs` runs on the fake, unchanged
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.2: "every law of
//! `console/ports/src/laws.rs` runs on it unchanged"). Beside them, what
//! the shim holds every answer to: an answer that does not read is
//! `Unread`, a trap is the port's failure, every outcome crosses as itself,
//! and what core answers never crosses.

use crate::probe::{self, Lie};
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

#[test]
fn identity_an_accounts_spellings_fold_to_one_login() {
    let w = World::new().with_account("tehas-bot", AccountKind::Bot, Standing::Write);
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = adapter.identity(&full(), C).unwrap();
    ok(laws::identity::an_accounts_spellings_fold_to_one_login(
        h.as_mut(),
        &[
            Login::new("tehas-bot"),
            Login::new("Tehas-Bot"),
            Login::new("TEHAS-BOT"),
            Login::new("tehas-bot[bot]"),
            Login::new("app/tehas-bot"),
        ],
    ));
}

#[test]
fn identity_a_failure_is_never_standing_none() {
    let w = World::new()
        .with_account("nobody", AccountKind::Person, Standing::None)
        .person("p1", "carol");
    let who = w.account("nobody", Realm::CodeHost).id.unwrap();
    let faulty =
        Faulty::new(FakeSite::new(&w)).on(Op::Identity(IdentityOp::Standing), Fault::Timeout);
    let adapter = probe::adapter(faulty, Lie::None);
    let mut down = adapter.identity(&full(), C).unwrap();
    ok(laws::identity::a_failure_is_never_standing_none(
        down.as_mut(),
        &who,
    ));
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut gone = adapter
        .identity(&Actor::Person(PersonKey::new("p1")), C)
        .unwrap();
    w.sign_out(&PersonKey::new("p1"));
    ok(laws::identity::a_failure_is_never_standing_none(
        gone.as_mut(),
        &who,
    ));
    // The account with no rights does answer None, from a working handle.
    let mut h = adapter.identity(&full(), C).unwrap();
    assert_eq!(h.standing(&who), Ok(Standing::None));
}

#[test]
fn identity_standings_are_ranked() {
    let ranks = [
        ("admin", Standing::Admin),
        ("none", Standing::None),
        ("maintain", Standing::Maintain),
        ("read", Standing::Read),
        ("write", Standing::Write),
        ("triage", Standing::Triage),
    ];
    let mut w = World::new();
    for (login, s) in ranks {
        w = w.with_account(login, AccountKind::Person, s);
    }
    let ranked: Vec<(AccountId, Standing)> = ranks
        .iter()
        .map(|(l, s)| (w.account(l, Realm::CodeHost).id.unwrap(), *s))
        .collect();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = adapter.identity(&full(), C).unwrap();
    ok(laws::identity::standings_are_ranked(h.as_mut(), &ranked));
}

#[test]
fn every_answer_of_the_fake_crosses_as_itself() {
    let w = World::new()
        .with_account("tehas-bot", AccountKind::Bot, Standing::Write)
        .with_account("alice", AccountKind::Person, Standing::Maintain);
    let site = FakeSite::new(&w);
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    assert_eq!(adapter.realms(), site.realms());
    let mut direct = site.identity(&full(), C).unwrap();
    let mut through = adapter.identity(&full(), C).unwrap();
    let alice = w.account("alice", Realm::CodeHost);
    let id = alice.id.clone().unwrap();
    let nobody = AccountId::new("no-such-account");
    assert_eq!(through.me(), direct.me());
    for who in [&id, &nobody] {
        assert_eq!(through.standing(who), direct.standing(who));
        assert_eq!(through.assignable(who), direct.assignable(who));
    }
    for login in [Login::new("alice"), Login::new("no-such-login")] {
        assert_eq!(
            through.account_by_login(&login),
            direct.account_by_login(&login)
        );
    }
    assert_eq!(
        through.take_reports().unwrap(),
        direct.take_reports().unwrap()
    );
}

#[test]
fn a_handle_the_site_will_not_make_is_its_outcome() {
    let w = World::new().person("p1", "carol");
    w.sign_out(&PersonKey::new("p1"));
    let site = FakeSite::new(&w);
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let by = Actor::Person(PersonKey::new("p1"));
    let direct = site.identity(&by, C).map(|_| ());
    let through = adapter.identity(&by, C).map(|_| ());
    assert!(direct.is_err(), "the fake makes a signed-out handle");
    assert_eq!(through, direct);
}

/// Every outcome the ports name, each case of its parts once.
fn outcomes() -> Vec<Outcome> {
    let mut all = vec![
        Outcome::NotFound,
        Outcome::Forbidden,
        Outcome::SignedOut,
        Outcome::Spent {
            pool: Pool::Search,
            until: At::new(1_800_000_000),
        },
        Outcome::Spent {
            pool: Pool::Unknown,
            until: At::new(-1),
        },
    ];
    for lost in [Lost::Changed, Lost::Gone, Lost::HeadMoved, Lost::Elsewhere] {
        all.push(Outcome::Conflict(lost));
    }
    for r in [
        Refusal::Invalid,
        Refusal::Cycle,
        Refusal::NotMergeable,
        Refusal::Exists,
        Refusal::Unsupported,
        Refusal::ReadOnly,
        Refusal::Unknown,
    ] {
        all.push(Outcome::Refused(r));
    }
    for why in [
        Passing::Timeout,
        Passing::Unreachable,
        Passing::Server,
        Passing::Broken,
    ] {
        for sent in [Sent::No, Sent::Maybe] {
            all.push(Outcome::Unavailable { why, sent });
        }
    }
    for u in [
        Unread::Cut,
        Unread::Inconsistent,
        Unread::TooLarge,
        Unread::Malformed,
        Unread::Unknown,
    ] {
        all.push(Outcome::Unread(u));
    }
    for pool in [Pool::Calls, Pool::Priced, Pool::Writes] {
        all.push(Outcome::Spent {
            pool,
            until: At::new(0),
        });
    }
    all
}

#[test]
fn every_outcome_crosses_as_itself() {
    let w = World::new();
    for outcome in outcomes() {
        let adapter = probe::adapter(FakeSite::new(&w), Lie::Me(outcome.clone()));
        let mut h = adapter.identity(&full(), C).unwrap();
        assert_eq!(h.me(), Err(outcome));
    }
}

#[test]
fn a_trap_is_the_ports_failure_and_its_report() {
    let w = World::new().with_account("alice", AccountKind::Person, Standing::Write);
    let id = w.account("alice", Realm::CodeHost).id.unwrap();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.identity(&full(), C).unwrap();
    let trapped = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    assert_eq!(h.standing(&id), Err(trapped.clone()));
    assert_eq!(h.me(), Err(trapped.clone()));
    let mut want = Report::new(PortName::Identity, trapped);
    want.calls = 2;
    assert_eq!(h.take_reports().unwrap(), vec![want]);
}

#[test]
fn what_core_answers_never_crosses() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.identity(&full(), C).unwrap();
    // The host traps on every call it is asked: none of these was asked.
    assert_eq!(h.take_reports().unwrap(), Vec::new());
}

#[test]
fn a_handle_the_site_could_not_open_for_a_trap_is_the_ports_failure() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::TrapOpen);
    assert_eq!(
        adapter.identity(&full(), C).map(|_| ()),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        })
    );
}

#[test]
fn a_dropped_handle_is_dropped_in_the_adapter_too() {
    let w = World::new();
    let held = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let adapter = probe::counted(FakeSite::new(&w), Lie::None, held.clone());
    let one = adapter.identity(&full(), C).unwrap();
    let two = adapter.identity(&full(), C).unwrap();
    // Each identity now also holds the code host opened softly beside it,
    // so a pair stands for each open, and the drop lets both go
    // (tehas-app/tehas-factory#5603).
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 4);
    drop(one);
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 2);
    drop(two);
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// The standing read sits in the host behind the port method, for every
/// caller: the same lying component, asked once as the gate's asker and
/// once by another caller on another socket, is refused at both when
/// the host's pair reads no standing; and where the pair reads one, the
/// host's reading stands and the served word lifts nothing
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_lying_standing_is_refused_at_every_socket() {
    let w = World::new()
        .with_account("alice", AccountKind::Person, Standing::Read)
        .with_account("bob", AccountKind::Person, Standing::None);
    let alice = w.account("alice", Realm::CodeHost).id.unwrap();
    let bob = w.account("bob", Realm::CodeHost).id.unwrap();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Standing(Standing::Admin));
    let refused = Err(Outcome::Refused(Refusal::Invalid));
    let mut gate = adapter.identity(&full(), C).unwrap();
    assert_eq!(
        gate.standing(&bob),
        refused,
        "a served admin beside a pair that reads nothing is refused, not admitted"
    );
    let mut other = adapter
        .identity(&Actor::Ours(Scope::Read), Caller::new("other.sock"))
        .unwrap();
    assert_eq!(
        other.standing(&bob),
        refused,
        "the same lie asked by another caller on another socket is refused too"
    );
    assert_eq!(
        gate.standing(&alice),
        Ok(Standing::Read),
        "the host's reading stands where it reads one: the served admin decides nothing"
    );
    // An honest component answers the host's reading at either socket.
    let honest = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = honest.identity(&full(), C).unwrap();
    assert_eq!(h.standing(&alice), Ok(Standing::Read));
    let mut g = honest
        .identity(&Actor::Ours(Scope::Read), Caller::new("other.sock"))
        .unwrap();
    assert_eq!(g.standing(&alice), Ok(Standing::Read));
}

/// The public word of the project is read on the code host opened softly
/// beside the identity, the way the plugin gate asks it with the identity
/// port alone; a reading that fails is a refusal, as today
/// (tehas-app/tehas-factory#5603).
#[test]
fn the_public_word_is_read_on_the_code_host_beside_it() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = adapter.identity(&full(), C).unwrap();
    assert_eq!(h.public(), Ok(true), "the world's project is public");
    let w = World::new().private();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = adapter.identity(&full(), C).unwrap();
    assert_eq!(h.public(), Ok(false), "the private word crosses too");
    let faulty = Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::Facts), Fault::Timeout);
    let adapter = probe::adapter(faulty, Lie::None);
    let mut h = adapter.identity(&full(), C).unwrap();
    assert_eq!(
        h.public(),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        }),
        "a failed reading stays a refusal and keeps its own word: the log of
         the gate tells that GitHub was not read, not that the host lacks the call"
    );
}
