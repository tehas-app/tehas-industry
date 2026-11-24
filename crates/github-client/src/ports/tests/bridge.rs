//! The bridge: passes run on the blocking pool, drive their requests
//! through the site's runtime, and stop at their deadline with no request.

use std::sync::Arc;
use std::time::Duration;

use tehas_ports::{Actor, Outcome, Passing, PersonKey, Pool, PortName, Scope, Secret, Sent, Site};
use testing::fake_github;

use super::super::bridge::blocking;
use super::super::callers;
use super::super::site::{GitHub, Options};
use super::{C, REPO, keyring, rig};

#[tokio::test(flavor = "current_thread")]
async fn two_passes_at_once_on_a_current_thread_runtime() {
    let r = rig(|_| {});
    let (first, second) = tokio::join!(
        blocking(&r.site, C, |h| h
            .identity(&Actor::Ours(Scope::Full))?
            .token(Scope::Full)),
        blocking(&r.site, callers::LOOP, |h| h
            .identity(&Actor::Ours(Scope::Full))?
            .token(Scope::Full)),
    );
    for token in [first, second] {
        assert_eq!(token.expect("a token").secret.expose(), fake_github::TOKEN);
    }
    let rows = r.site.meter();
    let calls = |caller| {
        rows.iter()
            .filter(|row| row.caller == caller && row.port == PortName::Identity)
            .map(|row| {
                assert_eq!(row.pool, Pool::Calls, "{row:?}");
                row.calls
            })
            .sum::<u32>()
    };
    // Both passes want the factory's token: one looks the installation up
    // and mints it, on the App's REST budget, while the other waits for it,
    // whichever comes first. One mint, two calls in all.
    assert_eq!(r.fake.mints(), 1);
    // One caller holds both calls, the other none.
    let mut split = [calls(C), calls(callers::LOOP)];
    split.sort_unstable();
    assert_eq!(split, [0, 2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn passes_share_one_site_on_a_runtime_of_threads() {
    let r = rig(|_| {});
    let passes = (0..4).map(|_| {
        let site = Arc::clone(&r.site);
        tokio::spawn(async move {
            blocking(&site, C, |h| {
                h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Full)
            })
            .await
        })
    });
    for pass in passes {
        let token = pass.await.expect("the task ran").expect("a token");
        assert_eq!(token.secret.expose(), fake_github::TOKEN);
    }
    // The first pass minted; the others found its token kept.
    assert_eq!(r.fake.mints(), 1);
}

#[tokio::test]
async fn a_pass_past_its_deadline_makes_no_request() {
    let r = rig(|o| o.pass = Duration::ZERO);
    let token = blocking(&r.site, C, |h| {
        h.identity(&Actor::Ours(Scope::Full))?.token(Scope::Full)
    })
    .await;
    let timeout = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    };
    assert_eq!(token.map(|_| ()), Err(timeout));
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty());
}

#[tokio::test]
async fn a_refused_connection_is_unreachable_and_never_sent() {
    let (keyring, _) = keyring();
    keyring.person(
        PersonKey::new("s1"),
        "someone",
        Secret::new(fake_github::USER_TOKEN),
    );
    let unreachable = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::No,
    };
    // Nothing listens on port 1, and `.invalid` names no host.
    for api in ["http://127.0.0.1:1", "http://no-such-host.invalid"] {
        let mut options = Options::new("industry-test", REPO, Arc::clone(&keyring));
        options.api = api.to_owned();
        let site = GitHub::new(options).expect("a site");
        let me = blocking(&site, C, |h| {
            h.identity(&Actor::Person(PersonKey::new("s1")))?.me()
        })
        .await;
        assert_eq!(me.map(|_| ()), Err(unreachable.clone()), "{api}");
    }
}

#[tokio::test]
async fn a_pass_reaches_the_routed_ports_and_fails_closed_on_the_rest() {
    let r = rig(|_| {});
    let answers = blocking(&r.site, C, |h| {
        let ours = Actor::Ours(Scope::Full);
        // The reads, the board and every write handle are reached; an
        // anonymous actor gets no write.
        assert!(h.tickets(&ours).is_ok());
        assert!(h.blueprints(&ours).is_ok());
        assert!(h.board(&ours).is_ok());
        assert!(h.ticket_writes(&ours).is_ok());
        assert!(h.blueprint_writes(&ours).is_ok());
        assert!(h.code_host_writes(&ours).is_ok());
        Ok((
            h.caller(),
            [
                h.ticket_writes(&Actor::Anonymous).err(),
                h.blueprint_writes(&Actor::Anonymous).err(),
                h.code_host_writes(&Actor::Anonymous).err(),
            ],
        ))
    })
    .await
    .expect("the pass");
    assert_eq!(answers.0, C);
    for answer in answers.1 {
        assert_eq!(answer, Some(Outcome::Forbidden));
    }
    assert_eq!(r.requests(), 0);
}

#[tokio::test]
async fn a_site_is_built_on_the_programs_runtime() {
    let (keyring, _) = keyring();
    let options = Options::new("industry-test", REPO, Arc::clone(&keyring));
    let site = std::thread::spawn(move || GitHub::new(options).map(|_| ()))
        .join()
        .expect("the thread ran");
    assert!(site.is_err(), "a live site with no runtime");
}

#[test]
fn a_handle_is_send_and_not_sync() {
    fn send<T: Send>() {}
    send::<super::super::site::Handle>();
    send::<Box<dyn tehas_ports::Identity + Send>>();

    // Ambiguous, and so not compiled, for a type that is `Sync`.
    trait AmbiguousIfSync<A> {
        fn some_item() {}
    }
    impl<T: ?Sized> AmbiguousIfSync<()> for T {}
    #[allow(
        dead_code,
        reason = "the second impl exists to make Sync types ambiguous"
    )]
    struct IsSync;
    impl<T: ?Sized + Sync> AmbiguousIfSync<IsSync> for T {}
    <super::super::site::Handle as AmbiguousIfSync<_>>::some_item();
}

#[cfg(debug_assertions)]
#[tokio::test]
#[should_panic(expected = "runtime thread")]
async fn a_handle_called_on_a_runtime_thread_fails_the_debug_assertion() {
    let r = rig(|_| {});
    let mut h = r
        .site
        .identity(&Actor::Ours(Scope::Full), C)
        .expect("a handle");
    let _ = h.token(Scope::Full);
}

/// A person's token read with a trailing newline cannot be a header: the
/// request is never built, and that is no outage of GitHub's to wait out.
#[tokio::test]
async fn a_credential_no_header_can_hold_is_signed_out_not_an_outage() {
    let r = rig(|_| {});
    r.keyring
        .person(PersonKey::new("s1"), "someone", Secret::new("ghu_x\n"));
    let me = blocking(&r.site, C, |h| {
        h.identity(&Actor::Person(PersonKey::new("s1")))?.me()
    })
    .await;
    assert_eq!(me.map(|_| ()), Err(Outcome::SignedOut));
    assert_eq!(r.requests(), 0);
    assert!(r.site.meter().is_empty(), "nothing went out to count");
}

/// `off_runtime` runs a consumer's pass off the runtime's threads, so a
/// handle of a live site may send from it: the pass reaches GitHub (a
/// stand-in) and mints the factory's token through a `Program`'s site, and
/// the token is kept in the program's store under the covers it gave.
#[tokio::test(flavor = "current_thread")]
async fn a_consumer_s_pass_off_the_runtime_sends_through_a_programs_site() {
    let fake = Arc::new(fake_github::start(fake_github::Script::default()));
    let state = testing::TestDir::new("gh-program");
    let program = super::super::site::Program::new(state.path());
    let (site, covers) = program
        .app_site("industry-test", REPO, super::app(), Some(&fake.url), None)
        .expect("a site of the stand-in");
    assert_eq!(
        covers,
        tehas_ports::Covers::Site(tehas_ports::SiteId::new(REPO))
    );
    let got = Arc::new(std::sync::Mutex::new(None));
    let put = Arc::clone(&got);
    let ran = super::super::bridge::off_runtime(Box::new(move || {
        let token = site
            .identity(&Actor::Ours(Scope::Read), callers::LOOP)
            .and_then(|mut i| i.token(Scope::Read));
        *put.lock().unwrap() = Some(token);
    }))
    .await;
    assert!(ran);
    let token = got.lock().unwrap().take().expect("the pass ran");
    assert_eq!(token.expect("a token").secret.expose(), fake_github::TOKEN);
    let kept = program.tokens().kept(&covers, Scope::Read, 0);
    assert!(kept.is_some(), "kept in the program's store");
    assert!(program.tokens().forget(&covers, None));
    assert!(program.tokens().kept(&covers, Scope::Read, 0).is_none());
}

/// A program's sites share one board cache (I4 slice 18), so a person's
/// press through the ticket pages' site drops what the sync's site kept of
/// the same project; and the sync's reuse reads through its own site.
#[tokio::test(flavor = "current_thread")]
async fn a_programs_sites_share_one_board_cache() {
    let state = testing::TestDir::new("gh-program-cache");
    let program = super::super::site::Program::new(state.path());
    let (_, kept) = program
        .queue_site(
            "industry-test",
            REPO,
            super::app(),
            Some("http://127.0.0.1:9"),
            None,
        )
        .unwrap();
    let (_, other) = program
        .queue_site(
            "industry-test",
            "acme/other",
            super::app(),
            Some("http://127.0.0.1:9"),
            None,
        )
        .unwrap();
    let people = super::super::site::People::new();
    let person = program
        .person_github(
            "industry-test",
            REPO,
            super::app(),
            Some("http://127.0.0.1:9"),
            None,
            &people,
            None,
        )
        .unwrap();
    assert!(Arc::ptr_eq(
        &person.shared().board_cache,
        program.board_cache()
    ));
    assert!(Arc::ptr_eq(
        &kept.site().shared().board_cache,
        program.board_cache()
    ));
    assert!(Arc::ptr_eq(
        &other.site().shared().board_cache,
        program.board_cache()
    ));
}

/// The adapter reads a milestone's number out of a target's id, and only
/// a plain number.
#[test]
fn a_targets_milestone_number_is_the_adapters_to_read() {
    use tehas_ports::TargetId;
    assert_eq!(super::super::milestone_of(&TargetId::new("12")), Some(12));
    for not in [
        "",
        "0",
        "012",
        "m-1",
        "1.0",
        "-3",
        "99999999999999999999999",
    ] {
        assert_eq!(
            super::super::milestone_of(&TargetId::new(not)),
            None,
            "{not}"
        );
    }
}
