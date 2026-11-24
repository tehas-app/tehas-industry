//! The board's cache (slice 9), on a clock the test sets: a kept answer is
//! served only plainly as kept, only to the same reader of the same ask,
//! only while young enough and nothing was written since; a failure keeps
//! nothing and moves nothing on; a REST read asked again sends its ETag,
//! and a 304 serves what was kept, or is no answer when nothing was. With
//! the tests of workshop-sync's reads and github-client's cache that
//! pinned these rules, ported to replays of the board.

use tehas_ports::{
    Act, Actor, Board, BoardAsk, Bound, ChangeAsk, ChangeFilter, Depth, Filter, Mark, OpenWork,
    Outcome, PersonKey, Pool, Site as _, Unread,
};

use super::super::board::Closers;
use super::super::board::files_path;
use super::super::board_cache::{
    EPICS_REUSE, KEPT_AGE_MAX, KEPT_MAX, Served, Stamp, TAGGED_AGE_MAX, TAGGED_MAX, Vouch, key_of,
    still,
};
use super::super::replay::{Exchange, Heard, Step};
use super::board::{
    bound, cache, key, list_q, open_which, parts_q, queue_ask, seven_and_eight, whole_page, work_as,
};
use super::code_host_reads::{page, pr};
use super::reads::{PERSON, Played, answer, ok, ours, played};

/// The person the tests sign in.
fn signed_in() -> Actor {
    Actor::Person(PersonKey::new(PERSON))
}

fn open_q(ask: &BoardAsk) -> Step {
    list_q(&open_which(&ask.filter), ask, Closers::None, false, None)
        .step(ok(&whole_page(&seven_and_eight())))
}

/// When a read began, at `t` on both clocks.
fn st(t: i64) -> Stamp {
    Stamp { mono: t, wall: t }
}

fn kept_at(s: &Served<OpenWork>) -> Option<i64> {
    match s {
        Served::Kept { at, .. } => Some(*at),
        Served::Fresh(_) => None,
    }
}

/// A board read at time 0 and kept, then the same ask at `t`.
fn reused_at(t: i64) -> (Played, Option<i64>) {
    let ask = queue_ask();
    let p = played(vec![open_q(&ask), open_q(&ask)]);
    let (c, clock) = cache();
    let mut w = work_as(&p, &ours(), &c);
    w.open_work(&ask, bound(100)).expect("the first read");
    clock.set(t);
    let served = w
        .open_work_kept(&ask, bound(100), EPICS_REUSE)
        .expect("an answer");
    (p, kept_at(&served))
}

/// workshop-sync's `open_epics`: within `EPICS_REUSE` the queue's last
/// read is served, plainly as kept, with no request.
#[test]
fn epics_reuse_serves_the_kept_read_at_179_seconds_and_not_at_180_or_181() {
    let (p, at) = reused_at(179);
    assert_eq!(at, Some(0), "kept, read at 0");
    assert_eq!(p.calls(Pool::Priced), 1, "no request for the kept answer");
    for t in [180, 181] {
        let (p, at) = reused_at(t);
        assert_eq!(at, None, "at {t} s it is read fresh");
        assert_eq!(p.calls(Pool::Priced), 2);
        p.all_asked();
    }
}

#[test]
fn a_kept_answer_says_when_it_was_read_and_under_which_generation() {
    let ask = queue_ask();
    let p = played(vec![open_q(&ask)]);
    let (c, clock) = cache();
    let mut w = work_as(&p, &ours(), &c);
    let fresh = w.open_work(&ask, bound(100)).unwrap();
    clock.set(30);
    match w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap() {
        Served::Kept {
            answer,
            at,
            generation,
        } => {
            assert_eq!(*answer, fresh);
            assert_eq!((at, generation), (0, 0));
        }
        Served::Fresh(_) => panic!("read again"),
    }
    assert_eq!(c.served(), 1);
}

#[test]
fn another_credential_or_another_ask_is_never_served_anothers_answer() {
    let ask = queue_ask();
    let mut other = queue_ask();
    other.depth = Depth::Cut { notes: 0 };
    let p = played(vec![open_q(&ask), open_q(&ask), open_q(&other)]);
    let (c, clock) = cache();
    work_as(&p, &ours(), &c)
        .open_work(&ask, bound(100))
        .unwrap();
    clock.set(10);
    let person = work_as(&p, &signed_in(), &c)
        .open_work_kept(&ask, bound(100), EPICS_REUSE)
        .unwrap();
    assert_eq!(
        kept_at(&person),
        None,
        "a person's credential is not the factory's"
    );
    let asked_otherwise = work_as(&p, &ours(), &c)
        .open_work_kept(&other, bound(100), EPICS_REUSE)
        .unwrap();
    assert_eq!(kept_at(&asked_otherwise), None, "another ask");
    p.all_asked();
    // Nor another bound.
    assert!(
        c.kept(
            &key_of("acme/web", "ours Full", &ask, bound(99)),
            EPICS_REUSE
        )
        .is_none()
    );
}

#[test]
fn a_failure_neither_overwrites_nor_extends_a_kept_answer() {
    let ask = queue_ask();
    let failing = list_q(
        &open_which(&Filter::default()),
        &ask,
        Closers::None,
        false,
        None,
    )
    .step(answer(502, "<html>bad gateway</html>"));
    let p = played(vec![open_q(&ask), failing, open_q(&ask)]);
    let (c, clock) = cache();
    let mut w = work_as(&p, &ours(), &c);
    w.open_work(&ask, bound(100)).unwrap();
    clock.set(100);
    assert!(w.open_work(&ask, bound(100)).is_err());
    clock.set(179);
    let kept = w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap();
    assert_eq!(kept_at(&kept), Some(0), "still the read of 0");
    clock.set(180);
    let fresh = w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap();
    assert_eq!(kept_at(&fresh), None, "its life was not moved on");
    p.all_asked();
}

/// github-client's `a_write_drops_what_was_kept_of_its_repository_alone`
/// and `a_read_that_began_while_a_write_was_out_is_not_served_after_it`.
#[test]
fn a_write_drops_what_was_kept_of_its_repository_alone() {
    let (c, _) = cache();
    let ask = queue_ask();
    let here = key_of("Acme/Web", "ours Full", &ask, bound(10));
    let there = key_of("acme/other", "ours Full", &ask, bound(10));
    let g = c.generation("acme/web");
    c.keep(here.clone(), st(0), g, OpenWork::default());
    c.keep(there.clone(), st(0), 0, OpenWork::default());
    assert!(c.kept(&here, 60).is_some());
    c.wrote("acme/web");
    assert!(c.kept(&here, 60).is_none());
    assert!(c.kept(&there, 60).is_some());
    // A read that began before the write is kept under the older
    // generation, and never served.
    c.keep(here.clone(), st(0), g, OpenWork::default());
    assert!(c.kept(&here, 60).is_none());
}

/// github-client's `a_read_is_usable_while_young_and_no_write_came_since`.
#[test]
fn a_kept_answer_is_served_while_younger_than_the_age_asked() {
    let (c, clock) = cache();
    let k = key_of("acme/web", "ours Full", &queue_ask(), bound(10));
    c.keep(k.clone(), st(0), 0, OpenWork::default());
    clock.set(59);
    assert!(c.kept(&k, 60).is_some());
    clock.set(60);
    assert!(c.kept(&k, 60).is_none());
    assert!(c.kept(&k, 120).is_some(), "young enough for another caller");
    assert!(c.kept(&k, 0).is_none());
}

#[test]
fn at_most_kept_max_answers_are_kept_and_none_past_kept_age_max() {
    let (c, clock) = cache();
    let keys: Vec<_> = (0..=KEPT_MAX as u32)
        .map(|i| key_of("acme/web", "ours Full", &queue_ask(), bound(i + 1)))
        .collect();
    clock.set(KEPT_MAX as i64);
    for (t, k) in keys.iter().enumerate() {
        c.keep(k.clone(), st(t as i64), 0, OpenWork::default());
    }
    assert_eq!(c.sizes().0, KEPT_MAX);
    assert!(c.kept(&keys[0], 600).is_none(), "the oldest went");
    assert!(c.kept(&keys[1], 600).is_some());
    clock.set(KEPT_AGE_MAX + KEPT_MAX as i64);
    assert_eq!(c.sizes().0, 0, "all past the age");
}

#[test]
fn at_most_tagged_max_tags_are_kept_the_oldest_going_first_and_none_past_their_age() {
    let (c, clock) = cache();
    for i in 0..=TAGGED_MAX {
        c.put_tag(
            "ours Full",
            &format!("k{i}"),
            "\"t\"",
            bytes::Bytes::from_static(b"[]"),
        );
    }
    assert_eq!(c.sizes().1, TAGGED_MAX);
    assert!(c.tag("ours Full", "k0").is_none());
    assert!(c.tag("ours Full", "k1").is_some());
    // Kept again, a tag is the newest.
    c.put_tag("ours Full", "k1", "\"u\"", bytes::Bytes::from_static(b"[]"));
    c.put_tag(
        "ours Full",
        "another",
        "\"t\"",
        bytes::Bytes::from_static(b"[]"),
    );
    assert!(c.tag("ours Full", "k1").is_some());
    assert!(c.tag("ours Full", "k2").is_none());
    // Another reader's tag is never this one's.
    assert!(c.tag("ours Read", "k1").is_none());
    clock.set(TAGGED_AGE_MAX);
    assert_eq!(c.sizes().1, 0);
}

// ----- the digest-vouched fields -----

#[test]
fn a_read_of_every_open_ticket_vouches_for_their_fields_while_young() {
    let ask = queue_ask();
    let p = played(vec![open_q(&ask)]);
    let (c, clock) = cache();
    let mut w = work_as(&p, &ours(), &c);
    w.open_work(&ask, bound(100)).unwrap();
    let (vouch, at) = w.vouching().expect("vouched");
    assert_eq!(at, 0);
    assert_eq!(
        vouch.iter().map(|v| v.key.clone()).collect::<Vec<_>>(),
        [key(7), key(8)]
    );
    assert!(still(&vouch, &vouch, true));
    assert!(!still(&vouch, &vouch, false), "a read after the queue's");
    let mut moved = vouch.clone();
    moved[1].updated += 1;
    assert!(!still(&vouch, &moved, true));
    assert!(!still(&vouch[..1], &vouch, true), "another set of tickets");
    clock.set(179);
    assert!(w.vouching().is_some());
    clock.set(180);
    assert!(w.vouching().is_none());
}

#[test]
fn a_filtered_read_or_one_with_a_failed_item_vouches_for_nothing() {
    let mut ask = queue_ask();
    ask.filter.carrying = vec![Mark::Act(Act::Approve)];
    let p = played(vec![open_q(&ask)]);
    let (c, _) = cache();
    let mut w = work_as(&p, &ours(), &c);
    w.open_work(&ask, bound(100)).unwrap();
    assert!(w.vouching().is_none(), "not every open ticket");
    let failed = Vouch {
        key: key(1),
        title: String::new(),
        updated: 0,
        kind: None,
        blockers: Vec::new(),
    };
    assert!(!still(&[failed], &[], true));
    let mut open = OpenWork::default();
    open.items = tehas_ports::Whole::new(vec![(key(1), Err(Outcome::Forbidden))]);
    assert_eq!(super::super::board_cache::vouch(&open), None);
}

// ----- ETag and 304 -----

const FILES: &str = r#"[{"filename":"src/a.rs","additions":3,"deletions":1},{"filename":"README.md","additions":1,"deletions":0}]"#;

fn files_step(tag: Option<&str>, heard: Heard) -> Step {
    Step::Asked(Exchange {
        method: "GET".to_owned(),
        path: files_path("acme", "web", tehas_ports::ChangeNo::new(1).unwrap(), 1),
        body: None,
        tag: tag.map(str::to_owned),
        bearer: None,
        answer: heard,
    })
}

fn tagged(status: u16, body: &str, etag: Option<&str>) -> Heard {
    Heard::Answer {
        status,
        headers: etag
            .map(|t| vec![("etag".to_owned(), t.to_owned())])
            .unwrap_or_default(),
        body: body.to_owned(),
    }
}

/// The list's page of `files_ask`, which gives no files, so they are
/// read by REST as a change the page holds less of.
fn pulls_step() -> Step {
    pulls_step_of(&files_ask())
}

/// `pulls_step` for `ask`.
fn pulls_step_of(ask: &ChangeAsk) -> Step {
    parts_q(ask, None).step(ok(&page(1, None, &[pr(1, "OPEN", &[], "null")], None)))
}

fn files_ask() -> ChangeAsk {
    ChangeAsk {
        filter: ChangeFilter::default(),
        files: Bound::new(100),
        closing: false,
        siblings: None,
        activity: None,
    }
}

fn files_of(w: &mut super::super::board::Work) -> Result<Vec<String>, Outcome> {
    w.open_changes(&files_ask(), bound(10)).map(|all| {
        all.items()[0]
            .files
            .as_ref()
            .unwrap()
            .items()
            .iter()
            .map(|f| f.path.as_str().to_owned())
            .collect()
    })
}

fn points(p: &Played, pool: Pool) -> u32 {
    p.site
        .meter()
        .iter()
        .filter(|r| r.pool == pool)
        .map(|r| r.points)
        .sum()
}

/// github-client's `a_list_is_asked_again_with_its_etag_and_a_304_costs_
/// nothing`, for a change's files: the second read sends the ETag, GitHub's
/// 304 serves the kept body, counted as served, at no cost.
#[test]
fn files_are_asked_again_with_their_etag_and_a_304_serves_the_kept_answer() {
    let p = played(vec![
        pulls_step(),
        files_step(None, tagged(200, FILES, Some("\"f1\""))),
        pulls_step(),
        files_step(Some("\"f1\""), tagged(304, "", None)),
    ]);
    let (c, _) = cache();
    let mut w = work_as(&p, &ours(), &c);
    let cold = files_of(&mut w).expect("the files");
    assert_eq!(cold, ["src/a.rs", "README.md"]);
    assert_eq!(c.served(), 0);
    let warm = files_of(&mut w).expect("the files again");
    assert_eq!(warm, cold);
    assert_eq!(c.served(), 1, "served from what was kept");
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 2, "two REST requests");
    assert_eq!(points(&p, Pool::Calls), 1, "the 304 cost nothing");
}

#[test]
fn a_304_with_nothing_kept_is_no_answer() {
    let p = played(vec![pulls_step(), files_step(None, tagged(304, "", None))]);
    let (c, _) = cache();
    assert_eq!(
        files_of(&mut work_as(&p, &ours(), &c)),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    p.all_asked();
}

#[test]
fn a_failure_leaves_the_kept_tag_and_another_reader_sends_none() {
    let p = played(vec![
        pulls_step(),
        files_step(None, tagged(200, FILES, Some("\"f1\""))),
        pulls_step(),
        files_step(Some("\"f1\""), answer(502, "<html>bad gateway</html>")),
        pulls_step(),
        files_step(Some("\"f1\""), tagged(304, "", None)),
        pulls_step(),
        files_step(None, tagged(200, FILES, Some("\"f1\""))),
    ]);
    let (c, _) = cache();
    let mut w = work_as(&p, &ours(), &c);
    files_of(&mut w).unwrap();
    assert!(files_of(&mut w).is_err());
    assert_eq!(files_of(&mut w).unwrap().len(), 2, "the tag was kept");
    files_of(&mut work_as(&p, &signed_in(), &c)).unwrap();
    p.all_asked();
}

#[test]
fn an_answer_with_no_etag_drops_the_old_tag() {
    let p = played(vec![
        pulls_step(),
        files_step(None, tagged(200, FILES, Some("\"f1\""))),
        pulls_step(),
        files_step(Some("\"f1\""), tagged(200, FILES, None)),
        pulls_step(),
        files_step(None, tagged(200, FILES, None)),
    ]);
    let (c, _) = cache();
    let mut w = work_as(&p, &ours(), &c);
    for _ in 0..3 {
        files_of(&mut w).unwrap();
    }
    p.all_asked();
}

// ----- what each read costs, cold and warm -----

#[test]
fn the_cheapest_reads_cost_one_question_cold_and_none_kept() {
    let ask = queue_ask();
    let p = played(vec![open_q(&ask)]);
    let (c, _) = cache();
    let mut w = work_as(&p, &ours(), &c);
    w.open_work(&ask, bound(100)).unwrap();
    assert_eq!(p.calls(Pool::Priced), 1, "open_work cold");
    let warm = w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap();
    assert!(matches!(warm, Served::Kept { .. }));
    assert_eq!(p.calls(Pool::Priced), 1, "open_work kept: no request");
    p.all_asked();
}

// ----- after the first read -----

#[test]
fn an_age_is_young_only_from_its_start_to_just_before_its_bound() {
    use super::super::board_cache::young;
    assert!(young(10, 10, 5));
    assert!(young(14, 10, 5));
    assert!(!young(15, 10, 5), "at the bound");
    assert!(!young(9, 10, 5), "begun after now: a clock that went back");
}

#[test]
fn a_clock_stepped_back_expires_what_was_kept() {
    let (c, clock) = cache();
    let k = key_of("acme/web", "ours Full", &queue_ask(), bound(10));
    clock.set(100);
    c.keep(k.clone(), st(100), 0, OpenWork::default());
    c.keep_vouch("acme/web", "ours Full", st(100), 0, Vec::new());
    c.put_tag(
        "ours Full",
        "files",
        "\"t\"",
        bytes::Bytes::from_static(b"[]"),
    );
    assert!(c.kept(&k, EPICS_REUSE).is_some());
    clock.set(99);
    assert!(c.kept(&k, EPICS_REUSE).is_none(), "never young again");
    assert!(c.vouching("acme/web", "ours Full").is_none());
    assert!(c.tag("ours Full", "files").is_none());
    assert_eq!(c.sizes(), (0, 0), "dropped, not kept for later");
}

/// A clock whose wall time is not its monotonic time.
struct Split(std::sync::atomic::AtomicI64);

impl super::super::board_cache::Clock for Split {
    fn now(&self) -> i64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn wall(&self) -> i64 {
        1_800_000_000 + self.now()
    }
}

#[test]
fn a_kept_answer_shows_the_wall_time_its_read_began_and_ages_by_the_other() {
    let clock = std::sync::Arc::new(Split(std::sync::atomic::AtomicI64::new(5)));
    let c = super::super::board_cache::BoardCache::new(clock.clone());
    let k = key_of("acme/web", "ours Full", &queue_ask(), bound(10));
    c.keep(k.clone(), c.stamp(), 0, OpenWork::default());
    clock
        .0
        .store(5 + EPICS_REUSE - 1, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        c.kept(&k, EPICS_REUSE).as_ref().and_then(kept_at),
        Some(1_800_000_005)
    );
    clock
        .0
        .store(5 + EPICS_REUSE, std::sync::atomic::Ordering::SeqCst);
    assert!(c.kept(&k, EPICS_REUSE).is_none());
}

#[test]
fn of_two_overlapping_reads_the_one_begun_last_is_kept() {
    let (c, clock) = cache();
    clock.set(20);
    let k = key_of("acme/web", "ours Full", &queue_ask(), bound(10));
    let mut later = OpenWork::default();
    later.items = tehas_ports::Whole::new(vec![(key(1), Err(Outcome::NotFound))]);
    c.keep(k.clone(), st(10), 0, later.clone());
    // The read begun at 5 ends after it.
    c.keep(k.clone(), st(5), 0, OpenWork::default());
    match c.kept(&k, EPICS_REUSE) {
        Some(Served::Kept { answer, at, .. }) => {
            assert_eq!((*answer).clone(), later);
            assert_eq!(at, 10);
        }
        other => panic!("{other:?}"),
    }
}

/// A write is marked before it goes and again when its answer is back
/// (workshop-sync's `Client`): a read begun before the second mark is not
/// kept, whenever it ends.
#[test]
fn a_read_begun_while_a_write_was_out_is_not_kept() {
    let (c, _) = cache();
    let k = key_of("acme/web", "ours Full", &queue_ask(), bound(10));
    c.wrote("acme/web"); // the write goes
    let began = c.stamp();
    let generation = c.generation("acme/web");
    c.wrote("acme/web"); // its answer is back
    c.keep(k.clone(), began, generation, OpenWork::default());
    c.keep_vouch("acme/web", "ours Full", began, generation, Vec::new());
    assert_eq!(c.sizes().0, 0, "not kept");
    assert!(c.vouching("acme/web", "ours Full").is_none());
    // A read begun after both is kept.
    c.keep(
        k.clone(),
        c.stamp(),
        c.generation("acme/web"),
        OpenWork::default(),
    );
    assert!(c.kept(&k, EPICS_REUSE).is_some());
}

#[test]
fn two_handles_on_one_cache_see_each_others_kept_answers_and_writes() {
    let ask = queue_ask();
    let p = played(vec![open_q(&ask)]);
    let (c, clock) = cache();
    work_as(&p, &ours(), &c)
        .open_work(&ask, bound(100))
        .unwrap();
    clock.set(10);
    let mut other = work_as(&p, &ours(), &c);
    let kept = other.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap();
    assert_eq!(kept_at(&kept), Some(0));
    p.all_asked();
    c.wrote("acme/web");
    let k = key_of("acme/web", "ours Full", &ask, bound(100));
    assert!(
        c.kept(&k, EPICS_REUSE).is_none(),
        "the write drops it for both"
    );
}

#[test]
fn a_person_is_known_by_key_and_login_and_a_given_token_without_one_is_never_kept() {
    use super::super::board_cache::who;
    use super::super::site::Cred;
    let key = PersonKey::new(PERSON);
    let cred = Cred::Person(key, tehas_ports::Secret::new("gho_x"));
    assert_ne!(who(&cred, Some("one")), who(&cred, Some("another")));
    let ask = queue_ask();
    let p = played(vec![open_q(&ask), open_q(&ask)]);
    let given = PersonKey::new("handed-in");
    p.site.shared().keyring.give(
        given.clone(),
        tehas_ports::Token::new(
            tehas_ports::Secret::new("ghs_given"),
            tehas_ports::At::new(net::now() + 3600),
        ),
        tehas_ports::Scope::Full,
    );
    let (c, _) = cache();
    let mut w = work_as(&p, &Actor::Given(given), &c);
    w.open_work(&ask, bound(100)).unwrap();
    let again = w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap();
    assert_eq!(
        kept_at(&again),
        None,
        "read fresh: no login names the reader"
    );
    assert_eq!(c.sizes().0, 0);
    p.all_asked();
}

#[test]
fn a_partly_failed_answer_is_never_kept_and_never_replaces_a_good_one() {
    use super::board::{key_node, list_page};
    let ask = queue_ask();
    let issues = seven_and_eight();
    let mut bad = issues[1].clone();
    bad.state = "SIDEWAYS";
    let nodes = vec![issues[0].json(), bad.json()];
    let keys: Vec<String> = issues.iter().map(|i| key_node(i, None)).collect();
    let malformed = list_q(&open_which(&ask.filter), &ask, Closers::None, false, None)
        .step(ok(&list_page(2, None, &nodes, &keys)));
    let p = played(vec![open_q(&ask), malformed]);
    let (c, clock) = cache();
    let mut w = work_as(&p, &ours(), &c);
    let good = w.open_work(&ask, bound(100)).unwrap();
    clock.set(10);
    let partly = w.open_work(&ask, bound(100)).unwrap();
    assert!(partly.items.items()[1].1.is_err(), "the item fails alone");
    clock.set(20);
    match w.open_work_kept(&ask, bound(100), EPICS_REUSE).unwrap() {
        Served::Kept { answer, at, .. } => {
            assert_eq!(*answer, good, "the good answer still");
            assert_eq!(at, 0);
        }
        Served::Fresh(_) => panic!("read again"),
    }
}

#[test]
fn an_answer_with_an_item_not_found_is_kept() {
    let mut open = OpenWork::default();
    open.items = tehas_ports::Whole::new(vec![(key(1), Err(Outcome::NotFound))]);
    assert!(super::super::board::keepable(&open));
    open.items = tehas_ports::Whole::new(vec![(key(1), Err(Outcome::Forbidden))]);
    assert!(!super::super::board::keepable(&open));
}

const HEAD: &str = "2222222222222222222222222222222222222222";

fn files_page_step(page: u32, body: &str) -> Step {
    Step::Asked(Exchange {
        method: "GET".to_owned(),
        path: files_path("acme", "web", tehas_ports::ChangeNo::new(1).unwrap(), page),
        body: None,
        tag: None,
        bearer: None,
        answer: tagged(200, body, None),
    })
}

fn head_step(oid: &str) -> Step {
    super::reads::Q::Ask(super::super::issue_reads::body(
        super::super::board::HEAD_QUESTION,
        &super::issues::vars(Some(1), None),
    ))
    .step(ok(&format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{"headRefOid":"{oid}"}}}}}}}}"#
    )))
}

fn hundred_files() -> String {
    let files: Vec<String> = (0..100)
        .map(|i| format!(r#"{{"filename":"src/f{i}.rs","additions":1,"deletions":0}}"#))
        .collect();
    format!("[{}]", files.join(","))
}

#[test]
fn files_over_two_pages_read_the_head_again_and_a_moved_head_is_inconsistent() {
    let mut ask = files_ask();
    ask.files = Bound::new(200);
    let run = |oid: &str| {
        let p = played(vec![
            pulls_step_of(&ask),
            files_page_step(1, &hundred_files()),
            files_page_step(2, FILES),
            head_step(oid),
        ]);
        let (c, _) = cache();
        let got = work_as(&p, &ours(), &c)
            .open_changes(&ask, bound(10))
            .map(|w| w.items()[0].files.as_ref().unwrap().items().len());
        p.all_asked();
        got
    };
    assert_eq!(run(HEAD), Ok(102));
    assert_eq!(
        run("9999999999999999999999999999999999999999"),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}
