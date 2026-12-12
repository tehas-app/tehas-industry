//! The bridge: passes run on the blocking pool, drive their requests
//! through the site's runtime, and stop at their deadline with no request.

use std::sync::Arc;
use std::time::Duration;

use crate::fake;
use tehas_ports::{Actor, Outcome, Passing, PersonKey, Pool, PortName, Scope, Secret, Sent, Site};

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
        assert_eq!(token.expect("a token").secret.expose(), fake::TOKEN);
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
        assert_eq!(token.secret.expose(), fake::TOKEN);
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
        Secret::new(fake::USER_TOKEN),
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
    let fake = Arc::new(fake::start(fake::Script::default()));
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
    assert_eq!(token.expect("a token").secret.expose(), fake::TOKEN);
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

/// A site of `repo` on `program` for `app`, playing `steps`, with the
/// factory's tokens for it kept in the program's store, whole and for
/// reading, so no mint is asked.
fn played_on(
    program: &super::super::site::Program,
    repo: &str,
    app: crate::App,
    bot: Option<u64>,
    steps: Vec<super::super::replay::Step>,
) -> (Arc<GitHub>, Arc<super::super::replay::Player>) {
    use super::super::replay::{Player, Recording};
    use tehas_ports::{At, Covers, SiteId, Token};
    let player = Arc::new(Player::new(Recording {
        fixture: "acme: hand-made in GitHub's shapes".to_owned(),
        steps,
    }));
    for scope in [Scope::Full, Scope::Read] {
        program.tokens().keep(
            &Covers::Site(SiteId::new(repo)),
            scope,
            &Token::new(
                Secret::new("ghs_keptforthereplay"),
                At::new(net::now() + 3600),
            ),
        );
    }
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", repo, keyring);
    options.app = Some(app);
    options.play = Some(Arc::clone(&player));
    options.bot = bot;
    (program.site_of(options).expect("a playing site"), player)
}

/// The App's bot account, as GitHub's REST answers it.
fn bot_rest(login: &str, id: u64) -> String {
    serde_json::json!({ "login": login, "type": "Bot", "id": id }).to_string()
}

/// Every step asked, in order, and nothing else.
fn asked_all(p: &super::super::replay::Player) {
    assert!(p.misses().is_empty(), "{:?}", p.misses());
    assert_eq!(p.left(), 0, "steps not asked");
}

/// The kind of account `id` as `site` reads it, as the factory, in one
/// pass of `blocking`.
async fn kind_of(site: &Arc<GitHub>, id: u64) -> tehas_ports::AccountKind {
    blocking(site, C, move |h| {
        h.identity(&Actor::Ours(Scope::Full))?
            .account(&tehas_ports::AccountId::new(id.to_string()))
    })
    .await
    .expect("the account")
    .kind
}

/// Every site a program builds for one App holds one cell of the App's bot
/// id (I4 slice 19): once `me` reads it through one queue site, a person
/// site and another queue site tell the factory's account `Ours` with no
/// identity request of their own; a spoof stays a bot on both; a site of
/// another App never takes the id.
#[tokio::test(flavor = "current_thread")]
async fn a_programs_sites_of_one_app_share_its_bot_id_once_any_reads_it() {
    use super::reads::{Q, ok};
    use tehas_ports::AccountKind;
    const BOT: u64 = 900;
    let state = testing::TestDir::new("gh-program-bot");
    let program = super::super::site::Program::new(state.path());
    let users = Q::Get("/users/acme-factory%5Bbot%5D".to_owned());
    let (queue, queue_played) = played_on(
        &program,
        REPO,
        super::app(),
        None,
        vec![
            Q::Get("/app".to_owned()).step(ok(r#"{"slug":"acme-factory","id":12345}"#)),
            users.step(ok(&bot_rest("acme-factory[bot]", BOT))),
        ],
    );
    let read = |id: u64, login: &str| Q::Get(format!("/user/{id}")).step(ok(&bot_rest(login, id)));
    let (person, person_played) = played_on(
        &program,
        REPO,
        super::app(),
        None,
        vec![read(BOT, "acme-factory[bot]"), read(7, "acme-factory[bot]")],
    );
    let (other, other_played) = played_on(
        &program,
        "acme/other",
        super::app(),
        None,
        vec![read(BOT, "acme-factory[bot]"), read(7, "acme-factory[bot]")],
    );
    let another_app = crate::App {
        id: 777,
        pem: super::app().pem,
    };
    let (theirs, theirs_played) = played_on(
        &program,
        "acme/theirs",
        another_app,
        None,
        vec![read(BOT, "acme-factory[bot]")],
    );
    // Before any read, no account is ours, on any site.
    assert_eq!(person.shared().bot(), None);
    let me = blocking(&queue, C, |h| h.identity(&Actor::Ours(Scope::Read))?.me())
        .await
        .expect("me reads");
    assert_eq!(me.kind, AccountKind::Ours);
    asked_all(&queue_played);
    // The person site and the other queue site take it, asking nothing of
    // who the App is.
    assert_eq!(kind_of(&person, BOT).await, AccountKind::Ours);
    assert_eq!(kind_of(&other, BOT).await, AccountKind::Ours);
    // A bot of the App's login and another id is no account of ours.
    assert_eq!(kind_of(&person, 7).await, AccountKind::Bot);
    assert_eq!(kind_of(&other, 7).await, AccountKind::Bot);
    asked_all(&person_played);
    asked_all(&other_played);
    // Another App's site keeps a cell of its own.
    assert_eq!(kind_of(&theirs, BOT).await, AccountKind::Bot);
    asked_all(&theirs_played);
}

/// An id the program gave stands for every site of the App: a `me` that
/// answers another id is inconsistent, and the given id is not replaced.
#[tokio::test(flavor = "current_thread")]
async fn a_given_bot_id_is_not_replaced_by_a_read_on_any_site_of_the_app() {
    use super::reads::{Q, ok};
    use tehas_ports::{AccountKind, Kept, SiteId, Unread};
    const BOT: u64 = 900;
    let state = testing::TestDir::new("gh-program-given-bot");
    let program = super::super::site::Program::new(state.path());
    let users = Q::Get("/users/acme-factory%5Bbot%5D".to_owned());
    let (queue, queue_played) = played_on(
        &program,
        REPO,
        super::app(),
        Some(BOT),
        vec![
            users.step(ok(&bot_rest("acme-factory[bot]", 7))),
            Q::Get("/app".to_owned()).step(ok(r#"{"slug":"acme-factory","id":12345}"#)),
            users.step(ok(&bot_rest("acme-factory[bot]", 7))),
        ],
    );
    program
        .tokens()
        .keep_fact(&SiteId::new(REPO), Kept::Me, "acme-factory[bot]");
    let (person, person_played) = played_on(
        &program,
        REPO,
        super::app(),
        None,
        vec![Q::Get(format!("/user/{BOT}")).step(ok(&bot_rest("acme-factory[bot]", BOT)))],
    );
    let me = blocking(&queue, C, |h| h.identity(&Actor::Ours(Scope::Read))?.me()).await;
    assert_eq!(
        me.map(|a| a.kind),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    asked_all(&queue_played);
    assert_eq!(person.shared().bot(), Some(BOT));
    assert_eq!(kind_of(&person, BOT).await, AccountKind::Ours);
    asked_all(&person_played);
}

/// The target a milestone's number names is the adapter's to write too,
/// the inverse of its reading (I4 slice 19).
#[test]
fn a_milestones_target_is_the_adapters_to_write() {
    use super::super::{milestone_of, target_of};
    assert_eq!(target_of(12), tehas_ports::TargetId::new("12"));
    for n in [1, 7, 12, 99_999] {
        assert_eq!(milestone_of(&target_of(n)), Some(n), "{n}");
    }
    // GitHub gives no milestone 0: its target names none a read answers.
    assert_eq!(milestone_of(&target_of(0)), None);
}

// --- The labels pass of a host command's check (#2685) ------------------------

/// The marks read's answer: one node per label of the vendored table,
/// each with an id of its own: what a project holds once `prepare` has
/// run over it.
fn labels_held_whole() -> String {
    let names: Vec<String> = super::writes_more::table()
        .into_iter()
        .enumerate()
        .map(|(i, (name, _))| format!(r#"{{"id":"LA{i}","name":"{name}"}}"#))
        .collect();
    format!(
        r#"{{"labels":{{"totalCount":{},"pageInfo":{{"hasNextPage":false,"endCursor":null}},"nodes":[{}]}}}}"#,
        names.len(),
        names.join(",")
    )
}

/// `prepare_labels` runs one host command's whole check: the write first,
/// then the read of the repository's marks over the same handle, and the
/// table's labels the read holds of none. A project the table covers
/// answers empty, and the pass sends no write.
#[tokio::test(flavor = "current_thread")]
async fn the_labels_pass_of_a_covered_project_sends_nothing_and_lacks_nothing() {
    use super::super::bridge::{blocking_on, prepare_labels};
    use super::super::tickets::MARKS;
    use super::issues::{all_played, body, data, ok, step, vars};
    use super::writes::{played_as, writes};
    use super::writes_more::{as_table, labels_found, labels_step};
    let (gh, player) = played_as(
        vec![
            labels_step(labels_found(as_table)),
            step(
                body(MARKS, &vars(None, Some(None))),
                ok(data(labels_held_whole())),
            ),
        ],
        &[Scope::Agent],
    );
    let site: Arc<dyn Site> = {
        let s: Arc<GitHub> = Arc::clone(&gh);
        s
    };
    let missing = blocking_on(&site, C, prepare_labels)
        .await
        .expect("the pass stands");
    assert!(missing.is_empty(), "{missing:?}");
    all_played(&player);
    assert_eq!(
        writes(&gh),
        0,
        "a project the table covers asks for no write"
    );
}

/// The why of a refused pass is the write's own, come back as the port
/// gave it: once the write has refused, the read is never asked.
#[tokio::test(flavor = "current_thread")]
async fn a_labels_pass_whose_write_refuses_answers_the_write_and_asks_no_read() {
    use super::super::bridge::{blocking_on, prepare_labels};
    use super::issues::all_played;
    use super::writes::played_as;
    use super::writes_more::{labels_found, labels_step, make_step, table};
    let first = table()[0].0;
    let (site, player) = played_as(
        vec![
            labels_step(labels_found(|_, _, _| None)),
            make_step(first, super::issues::status(500, "")),
        ],
        &[Scope::Agent],
    );
    let site: Arc<dyn Site> = site;
    let e = blocking_on(&site, C, prepare_labels)
        .await
        .expect_err("the write refuses");
    assert_eq!(
        e,
        Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        }
    );
    all_played(&player);
}
