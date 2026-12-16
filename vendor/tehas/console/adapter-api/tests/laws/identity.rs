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
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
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
        assert_eq!(through.account(who), direct.account(who));
        assert_eq!(through.assignable(who), direct.assignable(who));
    }
    for login in [Login::new("alice"), Login::new("no-such-login")] {
        assert_eq!(
            through.account_by_login(&login),
            direct.account_by_login(&login)
        );
        assert_eq!(
            through.is_organisation(&login),
            direct.is_organisation(&login)
        );
    }
    let state = SignInState::new("state-1");
    assert_eq!(through.sign_in_link(&state), direct.sign_in_link(&state));
    assert_eq!(through.take_reports(), direct.take_reports());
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
fn an_answer_that_does_not_read_is_unread_never_a_value() {
    let w = World::new();
    for text in [
        "http://example.test/sign-in",
        "https://user@example.test/",
        "not a link",
    ] {
        let adapter = probe::adapter(FakeSite::new(&w), Lie::WebLink(text.to_string()));
        let h = adapter.identity(&full(), C).unwrap();
        assert_eq!(
            h.sign_in_link(&SignInState::new("s")),
            Err(Outcome::Unread(Unread::Malformed)),
            "{text}"
        );
    }
    let adapter = probe::adapter(
        FakeSite::new(&w),
        Lie::WebLink("https://example.test/sign-in".to_string()),
    );
    let h = adapter.identity(&full(), C).unwrap();
    assert_eq!(
        h.sign_in_link(&SignInState::new("s")),
        Ok(WebLink::new("https://example.test/sign-in").unwrap())
    );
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
    assert_eq!(h.take_reports(), vec![want]);
}

#[test]
fn what_core_answers_never_crosses() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.identity(&full(), C).unwrap();
    let unsupported = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(h.token(Scope::Full).map(|_| ()), Err(unsupported.clone()));
    assert_eq!(
        h.token_over(Scope::Read, &[ProjectName::new("a/b")])
            .map(|_| ()),
        Err(unsupported.clone())
    );
    assert_eq!(
        h.signed_in(&SignInCode::new("code")).map(|_| ()),
        Err(unsupported)
    );
    // The host traps on every call it is asked: none of these was asked.
    assert_eq!(h.take_reports(), Vec::new());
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
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 2);
    drop(one);
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 1);
    drop(two);
    assert_eq!(held.load(std::sync::atomic::Ordering::SeqCst), 0);
}
