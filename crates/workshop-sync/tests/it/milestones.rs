//! The milestones of a managed factory, against tehas's fake `World` (I4
//! slice 19): what a pass makes and moves, what a press writes and as
//! whom, the bump, its merge and the tag after it, a restart between them
//! included. The World is reached through [`Repo`]'s site, as the workshop
//! reaches GitHub's.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use queue::milestone::{Version, history, next_name, title};
use tehas_ports::fake::{ChangeSpec, FakeSite, Fault, Faulty, IdentityOp, Op, TicketsOp, World};
use tehas_ports::{
    AccountKind, At, CloseReason, Conclusion, Happened, Item, Mergeable, NotMergeable, Overall,
    Pool, Refusal, Standing, TargetEdit, TicketKey,
};
use testing::TestDir;
use workshop_sync::milestones::{
    BumpRead, Buttons, Done, Epic, Held, Kind, LeftOut, Lineup, Milestone, Offers, Pending, Press,
    READ_MARGIN, Refilled, Refused, Releases, Setup, Sites, Sort, Stage, Target, View, bump_words,
    keep, keep_with as pass_over, merge_gate, place, place_planned, press, public, release_bump,
    sort_of, view,
};
use workshop_sync::milestones::{Left, Planned, Waiting, Why};

use workshop_sync::{Store, keep_milestones};

use crate::milestones_site::{ALICE, APP, BOB, Repo, Wrote, key};
use crate::support::Hubbed;

/// One pass, with what it told of a refill, which is one thing at the most.
async fn keep_with(
    sites: &Sites,
    setup: &Setup,
    store: &Store,
    now: i64,
    lineup: Option<&Lineup>,
) -> Result<(View, Option<Refilled>), String> {
    let (view, mut told) = pass_over(sites, setup, store, now, lineup).await?;
    assert!(told.len() < 2, "{told:?}");
    Ok((view, told.pop()))
}

fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("workshop-milestones-{name}"))
}

fn store(d: &TestDir) -> Store {
    Store::open(&d.path().join("chat.db")).unwrap()
}

fn setup(release: bool) -> Setup {
    Setup {
        factory: "acme-web".to_owned(),
        repo: "acme/acme-web".to_owned(),
        release: release.then(|| settings::Release {
            files: vec!["Cargo.toml".to_owned()],
            pattern: "version = \"{version}\"".to_owned(),
            roll: settings::Roll::Off,
        }),
        mode: settings::Milestones::Industry,
        control: None,
        allowed: Default::default(),
    }
}

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// The title industry gives the milestone of `version` after `before`.
fn named(before: &[String], version: &str) -> String {
    let version = v(version);
    title(version, &next_name(&history(before, version), version))
}

/// A milestone made by the App, as a pass makes them.
fn made(title: impl Into<String>) -> Wrote {
    Wrote::Made {
        who: APP.to_owned(),
        title: title.into(),
    }
}

/// The presses that release, as a page sends them that names no version.
const PATCH: Press = Press::Patch { version: None };
const RELEASE: Press = Press::Release { version: None };

/// `alice`'s press.
async fn pressed(
    r: &Repo,
    at: &Setup,
    s: &Store,
    what: &Press,
    now: i64,
) -> Result<workshop_sync::milestones::Pressed, Refused> {
    press(&r.sites(), at, s, ALICE, key(ALICE), what, now).await
}

/// `alice`'s release of the prepared bump of `kind`.
async fn released(
    r: &Repo,
    at: &Setup,
    s: &Store,
    kind: Kind,
) -> Result<workshop_sync::milestones::Released, Refused> {
    release_bump(&r.sites(), at, s, key(ALICE), kind, None).await
}

/// The titles of current 0.9, next 0.10 and the backlog 0.11.
fn the_three() -> (String, String, String) {
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    let backlog = named(&[current.clone(), next.clone()], "0.11.0");
    (current, next, backlog)
}

/// A project at 0.9.2 with its current 0.9 (#1), next 0.10 (#2) and the
/// backlog 0.11 (#3): in 0.9 an open #5 and #7 closed as done, in 0.10 #50
/// closed as done, nothing open; the open epic #40 with its parts #41 and
/// #42 in none; the version file. What it holds closed before the first
/// pass.
fn project() -> Repo {
    let r = Repo::new();
    fill(&r);
    r
}

fn fill(r: &Repo) {
    r.world.set_now(At::new(900));
    let (current, next, backlog) = the_three();
    r.file("Cargo.toml", "[workspace.package]\nversion = \"0.9.2\"\n");
    r.tags(&["v0.9.0", "v0.9.1", "v0.9.2"]);
    r.milestone(1, &current, true);
    r.milestone(2, &next, true);
    r.milestone(3, &backlog, true);
    r.ticket(5, "fix: still open", Some(1), None);
    r.ticket(7, "fix: a crash", Some(1), Some(CloseReason::Done));
    r.ticket(50, "In the next", Some(2), Some(CloseReason::Done));
    r.epic(40, "An epic", None, &[41, 42]);
}

/// The bump pull request a press opened, the newest.
fn pull(r: &Repo) -> u64 {
    *r.pulls().last().expect("a bump was opened")
}

#[tokio::test]
async fn there_are_always_a_current_a_next_and_a_backlog() {
    let d = dir("always");
    let s = store(&d);
    let r = Repo::new();
    r.tags(&["v0.9.0"]);
    let got = keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    let (current, next, backlog) = the_three();
    assert_eq!(
        r.wrote(),
        vec![
            made(current.clone()),
            made(next.clone()),
            made(backlog.clone())
        ]
    );
    assert_eq!(got.current.unwrap().title, current);
    assert_eq!(got.next.unwrap().title, next);
    assert_eq!(got.backlog.unwrap().title, backlog);
    assert!(got.later.is_empty());
    // A second pass makes nothing more.
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert_eq!(r.wrote().len(), 3);
}

/// The versions of the milestones open in `r`, in their order.
fn open_versions(r: &Repo) -> Vec<String> {
    r.milestones()
        .into_iter()
        .filter(|m| m.2)
        .map(|m| queue::milestone::parse_title(&m.1).unwrap().0.to_string())
        .collect()
}

#[tokio::test]
async fn a_project_without_a_release_tag_starts_at_0_1() {
    let d = dir("untagged");
    let s = store(&d);
    let r = Repo::new();
    r.tags(&["nightly"]);
    let got = keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    let first = named(&[], "0.1.0");
    let second = named(std::slice::from_ref(&first), "0.2.0");
    assert_eq!(r.wrote(), vec![made(first.clone()), made(second.clone())]);
    assert_eq!(got.latest, None);
    assert_eq!(got.current, None);
    assert_eq!(got.next.as_ref().unwrap().title, first);
    assert_eq!(got.backlog.as_ref().unwrap().title, second);
    let rel = workshop_sync::obeya::releases_of(&got).unwrap();
    assert_eq!(
        (rel.slots.current, rel.slots.next, rel.slots.backlog),
        (None, v("0.1.0"), v("0.2.0"))
    );
    // No patch before the first release, and 0.1.0 is a minor.
    assert_eq!(got.buttons.patch, None);
    assert_eq!(got.buttons.minor.as_deref(), Some("0.1.0"));
    // A second pass makes, closes and tags nothing.
    r.clear();
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    let patch = pressed(&r, &setup(true), &s, &PATCH, 1150).await;
    assert!(
        matches!(patch, Err(Refused::Conflict(ref w)) if w.contains("no release yet")),
        "{patch:?}"
    );
    // The first release press makes 0.1.0.
    pressed(&r, &setup(true), &s, &RELEASE, 1200).await.unwrap();
    let bumps = r.bumps();
    let [(_, branch, bump_title, _)] = bumps.as_slice() else {
        panic!("{bumps:?}");
    };
    assert_eq!(bump_title, "release v0.1.0");
    assert_eq!(
        r.file_at(branch, "Cargo.toml"),
        "[package]\nversion = \"0.1.0\"\n"
    );
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((kept.version.as_str(), kept.kind), ("0.1.0", Kind::Minor));
    // Once merged it is tagged and 0.1 is current. The backlog moves up to
    // 0.3 under its own name, and 0.2 is a fresh next.
    let sha = r.merge(pull(&r));
    r.clear();
    let (_, name) = queue::milestone::parse_title(&second).unwrap();
    let got = keep(&r.sites(), &setup(true), &s, 1300).await.unwrap();
    let wrote = r.wrote();
    assert_eq!(
        wrote[0],
        Wrote::Tagged {
            tag: "v0.1.0".into(),
            sha,
        }
    );
    let moved = title(v("0.3.0"), &name);
    assert_eq!(
        wrote[1],
        Wrote::Edited {
            who: APP.into(),
            number: 2,
            title: Some(moved.clone()),
            open: None
        }
    );
    assert_eq!(wrote.len(), 3, "{wrote:?}");
    assert_eq!(got.current.unwrap().title, first);
    assert_eq!(got.next.unwrap().version, "0.2");
    assert_eq!(got.backlog.unwrap().title, moved);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.1.1"));
}

#[tokio::test]
async fn a_prerelease_makes_its_minor_current_and_offers_no_release_press() {
    let d = dir("beta");
    let s = store(&d);
    let r = Repo::new();
    r.file("Cargo.toml", "[package]\nversion = \"1.0.0-beta.9\"\n");
    r.tags(&["v0.31.0", "v0.32.0", "v1.0.0-beta.9"]);
    let got = keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    let current = named(&[], "1.0.0");
    let next = named(std::slice::from_ref(&current), "1.1.0");
    let backlog = named(&[current.clone(), next.clone()], "1.2.0");
    assert_eq!(
        r.wrote(),
        vec![made(current.clone()), made(next.clone()), made(backlog)]
    );
    assert_eq!(got.latest.as_deref(), Some("1.0.0-beta.9"));
    assert_eq!(got.current.unwrap().version, "1.0");
    assert_eq!(got.next.unwrap().version, "1.1");
    assert_eq!(got.backlog.unwrap().version, "1.2");
    // It makes its own releases: no patch and no minor.
    assert!(got.own_releases);
    assert_eq!(got.buttons, Buttons::default());
    r.clear();
    for p in [PATCH, RELEASE] {
        let got = pressed(&r, &setup(true), &s, &p, 1100).await;
        assert!(
            matches!(got, Err(Refused::Conflict(ref w)) if w.contains("its own releases")),
            "{p:?}: {got:?}"
        );
    }
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(s.releases("acme-web").unwrap().pending, None);
    // Its own final 1.0.0 moves no milestone, and its releases are then
    // industry's to press again.
    r.tags(&["v1.0.0"]);
    let got = keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert!(!got.own_releases);
    assert_eq!(got.current.unwrap().title, current);
    assert_eq!(got.buttons.patch.as_deref(), Some("1.0.1"));
    assert_eq!(got.buttons.minor.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn milestones_left_at_the_old_minor_close_when_a_prerelease_passes_them() {
    let d = dir("beta-close");
    let s = store(&d);
    let r = Repo::new();
    let old = named(&[], "0.32.0");
    let older = named(std::slice::from_ref(&old), "0.33.0");
    r.tags(&["v0.32.0", "v1.0.0-beta.1"]);
    r.milestone(1, &old, true);
    r.milestone(2, &older, true);
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    assert_eq!(open_versions(&r), ["1.0.0", "1.1.0", "1.2.0"]);
}

#[tokio::test]
async fn a_closed_bug_joins_the_current_milestone() {
    let d = dir("bug");
    let s = store(&d);
    let r = project();
    // The first pass says when industry started: what closed before stays.
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    r.closed_at(8, "fix: a typo", None, 1200);
    r.closed_at(9, "feat: a page", None, 1200);
    r.closed_at(3, "fix: long ago", None, 10);
    keep(&r.sites(), &setup(true), &s, 1300).await.unwrap();
    assert_eq!(
        r.wrote(),
        vec![Wrote::Placed {
            who: APP.into(),
            issue: 8,
            milestone: 1
        }]
    );
}

#[tokio::test]
async fn the_closed_read_starts_after_the_last_one() {
    let d = dir("cursor");
    let s = store(&d);
    let r = project();
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    // A busy factory: 90 bugs close between passes. Each pass reads from
    // the last one, less the margin, never from the first pass on.
    let gap = 2 * READ_MARGIN;
    for pass in 1..=9 {
        let at = 1000 + pass * gap;
        for i in 0..90 {
            let number = 1000 + (pass as u64) * 100 + i;
            r.closed_at(number, &format!("fix: crash {number}"), None, at - 1);
        }
        keep(&r.sites(), &setup(true), &s, at)
            .await
            .unwrap_or_else(|e| panic!("pass {pass}: {e}"));
        assert_eq!(
            r.closed_since().last(),
            Some(&(1000 + (pass - 1) * gap - READ_MARGIN).max(1000)),
            "pass {pass}"
        );
    }
    let placed = r
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Placed { .. }))
        .count();
    assert_eq!(placed, 810);
    // An issue closed before industry started still stays where it is, a
    // read from before `since` or not.
    r.closed_at(3, "fix: long ago", None, 999);
    keep(&r.sites(), &setup(true), &s, 1000 + 10 * gap)
        .await
        .unwrap();
    assert_eq!(
        r.wrote()
            .iter()
            .filter(|w| matches!(w, Wrote::Placed { .. }))
            .count(),
        810
    );
}

#[tokio::test]
async fn pulling_an_epic_in_moves_it_and_its_parts_as_the_person() {
    let d = dir("pull");
    let r = project();
    let said = pressed(
        &r,
        &setup(false),
        &store(&d),
        &Press::Pull {
            epic: 40,
            into: Target::Next,
        },
        1000,
    )
    .await
    .unwrap();
    let placed = |issue| Wrote::Placed {
        who: ALICE.into(),
        issue,
        milestone: 2,
    };
    assert_eq!(r.wrote(), vec![placed(40), placed(41), placed(42)]);
    assert!(said.said.contains("#40"), "{said:?}");
    let refused = pressed(
        &r,
        &setup(false),
        &store(&d),
        &Press::Pull {
            epic: 41,
            into: Target::Next,
        },
        1000,
    )
    .await;
    assert!(matches!(refused, Err(Refused::Conflict(_))));
}

/// Epic 60 that `who` filed by its title, naming 61 in its list, and the
/// same of alice, 70 and 71.
fn by_title(r: &Repo, who: &str) {
    for (n, who) in [(60, who), (70, ALICE)] {
        r.ticket(n + 1, &format!("part {n}"), None, None);
        let text = format!("- #{}", n + 1);
        r.ticket_with(n, "Epic: export", None, None, |t| t.author(who).text(&text));
    }
}

/// An epic whose text does not count is pulled nowhere, and one whose text
/// is not known to count waits.
#[tokio::test]
async fn an_epic_is_pulled_in_when_its_text_counts() {
    use tehas_ports::fake::{IdentityOp, World};
    use tehas_ports::{AccountKind, Standing};
    let pull = |epic| Press::Pull {
        epic,
        into: Target::Next,
    };
    let world = || World::new().with_account("rhea", AccountKind::Person, Standing::Read);
    let d = dir("pull-text");
    // The author's account is not read; the standing of the person who presses
    // is.
    let down = |w: &World| -> Arc<dyn tehas_ports::Site> {
        let op = Op::Identity(IdentityOp::AccountByLogin);
        Arc::new(Faulty::new(FakeSite::new(w)).on(op, Fault::Unreachable))
    };
    let up = |w: &World| -> Arc<dyn tehas_ports::Site> { Arc::new(FakeSite::new(w)) };
    for (site, why) in [
        (Repo::of(world(), up), "#60 is not an open epic"),
        (
            Repo::of(world(), down),
            "whose text makes #60 an epic could not be read; try again in a minute",
        ),
    ] {
        let r = site;
        r.tags(&["v0.1.0"]);
        keep(&r.sites(), &setup(false), &store(&d), 1000)
            .await
            .unwrap();
        by_title(&r, "rhea");
        r.clear();
        let got = pressed(&r, &setup(false), &store(&d), &pull(60), 1000).await;
        assert!(
            matches!(&got, Err(Refused::Conflict(w)) if w == why),
            "{got:?}"
        );
        assert_eq!(r.wrote(), vec![]);
        // One of a person of the list asks nobody.
        let mut listed = setup(false);
        listed.allowed = [ALICE.to_owned()].into();
        pressed(&r, &listed, &store(&d), &pull(70), 1000)
            .await
            .unwrap();
        assert_eq!(r.wrote().len(), 2);
    }
}

/// While a sync cannot tell whether an epic's text counts, the pass moves,
/// makes and opens nothing, and what closed since is read again.
#[tokio::test]
async fn a_pass_waits_while_an_epic_is_not_known() {
    let d = dir("unknown-epic");
    let s = store(&d);
    let r = three(&s).await;
    let read_from = s.releases("acme-web").unwrap().read_from;
    r.closed_at(8, "fix: a crash", None, 1200);
    r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
    r.file("Cargo.toml", "version = \"0.9.0\"\n");
    open_tickets(&r, [5], None);
    let at = Setup {
        control: Some(CONTROL),
        ..rolling()
    };
    let mut l = lineup(&[(5, None)], 1250);
    l.unknown = true;
    keep_with(&r.sites(), &at, &s, 1300, Some(&l))
        .await
        .unwrap();
    assert_eq!(r.wrote(), vec![]);
    let kept = s.releases("acme-web").unwrap();
    assert_eq!((kept.read_from, kept.pending), (read_from, None));
    l.unknown = false;
    keep_with(&r.sites(), &at, &s, 1300, Some(&l))
        .await
        .unwrap();
    let placed = r.wrote();
    for issue in [5, 8] {
        assert!(
            placed
                .iter()
                .any(|w| matches!(w, Wrote::Placed { issue: n, .. } if *n == issue)),
            "{placed:?}"
        );
    }
    assert!(s.releases("acme-web").unwrap().pending.is_some());
}

/// A bug closed as done, #n, filed by `author`, as `closer` closed it.
fn closed_bug(r: &Repo, n: u64, author: &str, closer: Option<tehas_ports::Closer>) {
    closed_bug_at(r, 1200, n, author, closer);
}

fn closed_bug_at(r: &Repo, at: i64, n: u64, author: &str, closer: Option<tehas_ports::Closer>) {
    let then = r.world.now();
    r.world.set_now(At::new(at));
    r.ticket_with(n, "fix: a crash", None, None, |t| {
        let t = t.author(author);
        match closer {
            Some(c) => t.closed_by(CloseReason::Done, c),
            None => t.closed(CloseReason::Done),
        }
    });
    r.world.set_now(then);
}

/// A repository with wanda, who may write, tom, who may sort tickets, and
/// rhea, who may read, after its first pass, its site with `faults`.
async fn with_people(
    s: &Store,
    faults: impl Fn(Faulty<FakeSite>) -> Faulty<FakeSite>,
) -> (Repo, Arc<Faulty<FakeSite>>) {
    use tehas_ports::{AccountKind, Standing};
    let people = [
        ("wanda", Standing::Write),
        ("tom", Standing::Triage),
        ("rhea", Standing::Read),
    ];
    let world = people
        .into_iter()
        .fold(tehas_ports::fake::World::new(), |w, (login, s)| {
            w.with_account(login, AccountKind::Person, s)
        });
    let mut site = None;
    let r = Repo::of(world, |w| {
        let made = Arc::new(faults(Faulty::new(FakeSite::new(w))));
        site = Some(Arc::clone(&made));
        made
    });
    r.world.set_now(At::new(900));
    r.tags(&["v0.9.0"]);
    keep_with(&r.sites(), &rolling(), s, 1000, None)
        .await
        .unwrap();
    r.clear();
    (r, site.unwrap())
}

fn by_person(r: &Repo, login: &str) -> Option<tehas_ports::Closer> {
    let a = r.world.account(login, tehas_ports::Realm::CodeHost);
    Some(tehas_ports::Closer::Account(a))
}

const CLOSERS: Op = Op::Tickets(tehas_ports::fake::TicketsOp::SeveralWithClosers);

/// A merged change of another project.
fn elsewhere() -> tehas_ports::Closer {
    use tehas_ports::{ItemName, ProjectName, WebLink};
    tehas_ports::Closer::change_elsewhere(
        ProjectName::new("acme/other"),
        ItemName::new("acme/other#7"),
        WebLink::new("https://github.com/acme/other/pull/7").unwrap(),
    )
}

/// A closed ticket joins the current release on its own when who filed it or
/// who closed it may write to the repository, or when a merged change or a
/// commit closed it. Who closed it is asked for only when who filed it may
/// not, and once.
#[tokio::test]
async fn a_closed_ticket_joins_by_who_closed_it() {
    use tehas_ports::{ChangeNo, ChangeState, Closer, CommitId};
    let d = dir("closed-own");
    let s = store(&d);
    let (r, site) = with_people(&s, |f| f).await;
    let no = ChangeNo::from(std::num::NonZeroU64::new(90).unwrap());
    let change = |merged| Some(Closer::Change { no, merged });
    let commit = Closer::Commit(CommitId::new("a".repeat(40)).unwrap());
    closed_bug(&r, 10, "wanda", by_person(&r, "rhea"));
    let sites = r.sites();
    keep_with(&sites, &rolling(), &s, 1210, None).await.unwrap();
    assert_eq!(placed(&r), [10]);
    assert_eq!(site.calls(CLOSERS), 0, "who filed it may");
    r.clear();
    for (n, by) in [
        (11, by_person(&r, "rhea")),
        (12, by_person(&r, "tom")),
        (13, by_person(&r, "wanda")),
        (14, change(true)),
        (15, change(false)),
        (16, Some(commit)),
        (17, by_person(&r, "rhea")),
        (18, by_person(&r, "rhea")),
        (19, Some(elsewhere())),
    ] {
        closed_bug(&r, n, "rhea", by);
    }
    // A pull request that names the ticket, merged, and one left open.
    for (no, n, state) in [
        (
            91,
            17,
            ChangeState::Merged {
                commit: None,
                by: None,
                at: At::new(1200),
            },
        ),
        (92, 18, ChangeState::Open),
    ] {
        let world = r.world.clone();
        world.change(no, &format!("b{no}"), |c| c.closes(n).state(state));
    }
    for now in [1220, 1230] {
        keep_with(&sites, &rolling(), &s, now, None).await.unwrap();
        assert_eq!(placed(&r), [13, 14, 16, 17], "#19 waits for a person");
        assert_eq!(site.calls(CLOSERS), 1);
    }
    // One of a person of the list asks nobody.
    let mut listed = rolling();
    listed.allowed = ["Rhea".to_owned()].into();
    keep_with(&sites, &listed, &s, 1240, None).await.unwrap();
    assert_eq!(placed(&r), [13, 14, 16, 17, 11, 12, 15, 18, 19]);
    assert_eq!(site.calls(CLOSERS), 1);
}

/// While it cannot be told who closed a ticket, or whether they may write,
/// the pass moves, makes and opens nothing; the pass that can tell does all
/// of it, however much later.
#[tokio::test]
async fn a_pass_waits_while_a_closed_ticket_is_not_known() {
    use tehas_ports::fake::IdentityOp;
    for op in [CLOSERS, Op::Identity(IdentityOp::Standing)] {
        let d = dir("closed-waits");
        let s = store(&d);
        let (r, _) = with_people(&s, |f| f.on(op, Fault::Unreachable).times(4)).await;
        r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
        r.file("Cargo.toml", "version = \"0.9.0\"\n");
        closed_bug(&r, 11, "rhea", by_person(&r, "wanda"));
        // A milestone to close and one to make.
        r.milestone(9, "0.8 Old", true);
        r.clear();
        let sites = r.sites();
        let read_from = s.releases("acme-web").unwrap().read_from;
        keep_with(&sites, &rolling(), &s, 1210, None).await.unwrap();
        assert_eq!(r.wrote(), vec![], "{op:?}");
        let k = s.releases("acme-web").unwrap();
        assert_eq!((k.read_from, k.pending), (read_from, None), "{op:?}");
        for pass in 0..5 {
            keep_with(&sites, &rolling(), &s, 90_000 + pass, None)
                .await
                .unwrap();
        }
        assert_eq!(placed(&r), [11], "{op:?}");
        assert!(s.releases("acme-web").unwrap().pending.is_some());
    }
}

/// One pass asks who closed twenty tickets, and the next goes on with the
/// rest, however many join nothing; they hold up nothing else.
#[tokio::test]
async fn many_closed_tickets_are_told_of_in_a_few_passes() {
    let d = dir("closed-many");
    let s = store(&d);
    let (r, site) = with_people(&s, |f| f).await;
    r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
    r.file("Cargo.toml", "version = \"0.9.0\"\n");
    for n in 100..145 {
        let by = if n < 140 { "rhea" } else { "wanda" };
        closed_bug(&r, n, "rhea", by_person(&r, by));
    }
    let sites = r.sites();
    let mut seen = Vec::new();
    for pass in 0..4 {
        keep_with(&sites, &rolling(), &s, 1210 + pass * READ_MARGIN, None)
            .await
            .unwrap();
        seen.push((placed(&r).len(), site.calls(CLOSERS)));
        assert!(s.releases("acme-web").unwrap().pending.is_some());
    }
    assert_eq!(seen, [(0, 1), (0, 2), (5, 3), (5, 3)]);
}

/// A ticket opened again and closed by somebody else is asked about for its
/// new close.
#[tokio::test]
async fn a_ticket_closed_again_is_told_of_anew() {
    let d = dir("closed-again");
    let s = store(&d);
    let (r, _) = with_people(&s, |f| f).await;
    let sites = r.sites();
    for (at, by, joins) in [(1200, "rhea", vec![]), (1300, "wanda", vec![11])] {
        closed_bug_at(&r, at, 11, "rhea", by_person(&r, by));
        keep_with(&sites, &rolling(), &s, at + 10, None)
            .await
            .unwrap();
        assert_eq!(placed(&r), joins, "closed by {by}");
    }
}

/// An answer on who closed the tickets that does not read is no answer: they
/// wait and the pass goes on. They are asked about again however much later,
/// those asked about least often first.
#[tokio::test]
async fn an_answer_that_does_not_read_is_asked_for_again() {
    for fault in [Fault::Malformed, Fault::Inconsistent, Fault::TooLarge] {
        let d = dir("closed-unread");
        let s = store(&d);
        let (r, site) = with_people(&s, |f| f.on(CLOSERS, fault).times(3)).await;
        let sites = r.sites();
        r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
        r.file("Cargo.toml", "version = \"0.9.0\"\n");
        for n in 100..145 {
            let by = if n < 140 { "rhea" } else { "wanda" };
            closed_bug(&r, n, "rhea", by_person(&r, by));
        }
        let read_from = s.releases("acme-web").unwrap().read_from;
        let mut seen = Vec::new();
        for pass in 0..6 {
            keep_with(&sites, &rolling(), &s, 90_000 + pass, None)
                .await
                .unwrap();
            let k = s.releases("acme-web").unwrap();
            assert!(k.pending.is_some(), "{fault:?}: the pass goes on");
            let held = k.read_from == read_from;
            seen.push((placed(&r).len(), site.calls(CLOSERS), held));
        }
        let waits = [(0, 1, true), (0, 2, true), (0, 3, true), (0, 4, true)];
        assert_eq!(seen[..4], waits, "{fault:?}");
        assert_eq!(seen[4..], [(5, 5, true), (5, 6, false)], "{fault:?}");
    }
}

/// A ticket with more changes than its read takes will not read later
/// either: it is asked about once, and who filed it decides.
#[tokio::test]
async fn a_closed_ticket_cut_at_its_bound_is_asked_about_once() {
    let d = dir("closed-cut");
    let s = store(&d);
    let (r, site) = with_people(&s, |f| f.on(CLOSERS, Fault::Cut).times(1)).await;
    let sites = r.sites();
    closed_bug(&r, 11, "rhea", by_person(&r, "wanda"));
    for now in [1210, 1220] {
        keep_with(&sites, &rolling(), &s, now, None).await.unwrap();
        assert_eq!((placed(&r), site.calls(CLOSERS)), (vec![], 1));
        assert_eq!(s.releases("acme-web").unwrap().read_from, Some(now));
    }
}

/// Who filed a ticket not being known stays not known beside a closer who
/// may not write; beside one who may, the ticket joins.
#[tokio::test]
async fn an_author_who_is_not_known_keeps_the_pass_unless_the_closer_may() {
    use tehas_ports::fake::IdentityOp;
    for (closer, joins) in [("tom", false), ("wanda", true)] {
        let d = dir("author-unread");
        let s = store(&d);
        let standing = Op::Identity(IdentityOp::Standing);
        let (r, _) = with_people(&s, |f| f.on(standing, Fault::Unreachable).times(1)).await;
        let sites = r.sites();
        closed_bug(&r, 11, "rhea", by_person(&r, closer));
        r.milestone(9, "0.8 Old", true);
        r.clear();
        let read_from = s.releases("acme-web").unwrap().read_from;
        keep_with(&sites, &rolling(), &s, 1210, None).await.unwrap();
        let went = s.releases("acme-web").unwrap().read_from != read_from;
        assert_eq!((went, r.wrote().is_empty()), (joins, !joins), "{closer}");
        keep_with(&sites, &rolling(), &s, 90_000, None)
            .await
            .unwrap();
        let want: &[u64] = if joins { &[11] } else { &[] };
        assert_eq!(placed(&r), want, "{closer}");
    }
}

const CLOSED: Op = Op::Board(tehas_ports::fake::BoardOp::ClosedWork);

/// More closed tickets than one read takes: the newest that fit are read and
/// join, the older ones are left out, and the pass goes on. The next pass
/// reads from there, those that wait among them, and so do the ones after it
/// when none wait: none looks for the start again.
#[tokio::test]
async fn more_closed_tickets_than_a_read_takes_do_not_stop_the_pass() {
    let d = dir("closed-over");
    let s = store(&d);
    let (r, site) = with_people(&s, |f| f).await;
    let sites = r.sites();
    for n in 1000..2000 {
        closed_bug_at(&r, 1100, n, "wanda", None);
    }
    for n in 100..125 {
        closed_bug(&r, n, "rhea", by_person(&r, "wanda"));
    }
    r.milestone(9, "0.8 Old", true);
    r.clear();
    keep_with(&sites, &rolling(), &s, 1210, None).await.unwrap();
    assert_eq!(placed(&r), (100..120).collect::<Vec<_>>());
    assert!(r.wrote().len() > 20, "the old milestone is closed");
    let reads = site.calls(CLOSED);
    keep_with(&sites, &rolling(), &s, 1220, None).await.unwrap();
    assert_eq!(placed(&r), (100..125).collect::<Vec<_>>());
    assert_eq!(site.calls(CLOSED), reads + 1);
    for (now, more) in [(1230, 2), (1240, 3), (1250, 4)] {
        keep_with(&sites, &rolling(), &s, now, None).await.unwrap();
        assert_eq!(site.calls(CLOSED), reads + more);
    }
}

/// The shorter reads find the earliest start that fits, wherever in the time
/// in question the many were closed. Those that wait are still read by the
/// next pass, though they were closed long before this one.
#[tokio::test]
async fn the_closed_tickets_are_read_from_the_earliest_time_that_fits() {
    for many in [20_000, 60_000] {
        let d = dir("closed-earliest");
        let s = store(&d);
        let (r, _) = with_people(&s, |f| f).await;
        let sites = r.sites();
        for n in 1000..2000 {
            closed_bug_at(&r, many, n, "wanda", None);
        }
        for n in 100..125 {
            closed_bug_at(&r, many + 500, n, "rhea", by_person(&r, "wanda"));
        }
        for (now, last) in [(100_000, 120), (100_010, 125)] {
            keep_with(&sites, &rolling(), &s, now, None).await.unwrap();
            assert_eq!(placed(&r), (100..last).collect::<Vec<_>>(), "{many}");
        }
    }
}

/// The closed tickets join the current milestone only while its own read
/// takes it with room to spare, its open tickets counted too; the pass goes
/// on without the rest.
#[tokio::test]
async fn closed_tickets_do_not_fill_a_milestone_past_its_read() {
    for some_open in [false, true] {
        let d = dir("closed-full");
        let s = store(&d);
        let (r, _) = with_people(&s, |f| f).await;
        let sites = r.sites();
        r.file("Cargo.toml", "version = \"0.9.0\"\n");
        for n in 1000..1895 {
            let done = (!some_open || n % 2 == 0).then_some(CloseReason::Done);
            r.ticket(n, "feat: part", Some(1), done);
        }
        for n in 100..110 {
            closed_bug(&r, n, "wanda", None);
        }
        for now in [1210, 1220] {
            keep_with(&sites, &rolling(), &s, now, None).await.unwrap();
            assert_eq!(placed(&r), [100, 101, 102, 103, 104]);
            let k = s.releases("acme-web").unwrap();
            // No release is made ready while a ticket of it is open.
            let ready = k.pending.is_some();
            assert_eq!((k.read_from, ready), (Some(now), !some_open));
        }
    }
}

/// A closed ticket that a person placed while the pass runs takes no room of
/// those that join.
#[tokio::test]
async fn a_closed_ticket_left_alone_takes_no_room() {
    let d = dir("closed-room");
    let s = store(&d);
    let (r, _) = with_people(&s, |f| f).await;
    for n in 1000..1898 {
        r.ticket(n, "feat: part", Some(1), Some(CloseReason::Done));
    }
    for n in 100..104 {
        closed_bug(&r, n, "wanda", None);
    }
    let r2 = r.clone();
    r.before("ticket_writes", 1, move || {
        r2.closed_at(100, "fix: a crash", Some(2), 1200);
    });
    keep_with(&r.sites(), &rolling(), &s, 1210, None)
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(101, 1), (102, 1)]);
}

/// A read of the closed tickets that failed is not one that is cut: the pass
/// stops there and changes nothing, at the first read and at a shorter one.
#[tokio::test]
async fn a_failed_read_of_the_closed_tickets_stops_the_pass() {
    for (cut, after) in [(false, 1), (true, 2)] {
        let d = dir("closed-fails");
        let s = store(&d);
        let faults = |f: Faulty<FakeSite>| {
            // The first pass of all reads them once.
            let f = f.on(CLOSED, Fault::Unreachable).after(after).times(1);
            if cut {
                f.on(CLOSED, Fault::Cut).after(1).times(1)
            } else {
                f
            }
        };
        let (r, _) = with_people(&s, faults).await;
        let sites = r.sites();
        closed_bug(&r, 11, "wanda", None);
        r.milestone(9, "0.8 Old", true);
        r.clear();
        let read_from = s.releases("acme-web").unwrap().read_from;
        let got = keep_with(&sites, &rolling(), &s, 1210, None).await;
        assert!(got.is_err(), "cut {cut}");
        assert_eq!(r.wrote(), vec![], "cut {cut}");
        assert_eq!(s.releases("acme-web").unwrap().read_from, read_from);
        keep_with(&sites, &rolling(), &s, 1220, None).await.unwrap();
        assert_eq!(placed(&r), [11], "cut {cut}");
    }
}

/// The pass reads the epics itself too: while it cannot tell of one that the
/// sync could, it prepares no release. One with no label is no epic yet, and
/// keeps nothing waiting.
#[tokio::test]
async fn a_pass_that_cannot_tell_of_an_epic_prepares_no_release() {
    use tehas_ports::fake::{IdentityOp, World};
    use tehas_ports::{AccountKind, Mark, Standing};
    for labelled in [true, false] {
        let d = dir("untold-epic");
        let s = store(&d);
        let world = World::new().with_account("rhea", AccountKind::Person, Standing::Read);
        let r = Repo::of(world, |w| {
            let op = Op::Identity(IdentityOp::Standing);
            Arc::new(Faulty::new(FakeSite::new(w)).on(op, Fault::Unreachable))
        });
        r.world.set_now(At::new(900));
        r.tags(&["v0.9.0"]);
        let at = Setup {
            control: Some(CONTROL),
            ..rolling()
        };
        keep_with(&r.sites(), &at, &s, 1000, None).await.unwrap();
        r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
        r.file("Cargo.toml", "version = \"0.9.0\"\n");
        r.ticket_with(60, "Epic: export", Some(3), None, |t| match labelled {
            true => t.author("rhea").mark(Mark::Epic),
            false => t.author("rhea"),
        });
        let l = lineup(&[], 1250);
        keep_with(&r.sites(), &at, &s, 1300, Some(&l))
            .await
            .unwrap();
        let pending = s.releases("acme-web").unwrap().pending;
        assert_eq!(pending.is_none(), labelled, "{pending:?}");
    }
}

/// A refill that waited for an epic not known yet is not stored as done: the
/// pass that knows makes it.
#[tokio::test]
async fn a_refill_that_waited_is_made_later() {
    let d = dir("refill-waited");
    let s = store(&d);
    let r = rolled_three(&s, 2, 30..33).await;
    let before = s.releases("acme-web").unwrap();
    let tickets: Vec<(u64, Option<&str>)> = (30..33).map(|n| (n, Some("0.12.0"))).collect();
    let mut l = lineup(&tickets, 2050);
    l.unknown = true;
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
        .await
        .unwrap();
    assert_eq!((got, r.wrote()), (None, vec![]));
    assert_eq!(s.releases("acme-web").unwrap().refilled, before.refilled);
    l.unknown = false;
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2200, Some(&l))
        .await
        .unwrap();
    assert_eq!(got.unwrap().tickets, vec![30, 31]);
}

/// A press acts on the epics as GitHub holds them now: a part a person
/// added since the pass read them is moved with the epic.
#[tokio::test]
async fn a_press_reads_the_epics_fresh() {
    let d = dir("pull-fresh");
    let r = project();
    keep(&r.sites(), &setup(false), &store(&d), 1000)
        .await
        .unwrap();
    r.ticket(43, "part 43", None, None);
    r.world.clone().ticket(40, |t| {
        t.part(tehas_ports::TicketKey::Number(
            std::num::NonZeroU64::new(43).unwrap(),
        ))
    });
    r.clear();
    pressed(
        &r,
        &setup(false),
        &store(&d),
        &Press::Pull {
            epic: 40,
            into: Target::Next,
        },
        1000,
    )
    .await
    .unwrap();
    let placed = |issue| Wrote::Placed {
        who: ALICE.into(),
        issue,
        milestone: 2,
    };
    assert_eq!(
        r.wrote(),
        vec![placed(40), placed(41), placed(42), placed(43)]
    );
}

#[tokio::test]
async fn a_major_a_person_made_is_left_alone() {
    let d = dir("major");
    let s = store(&d);
    let r = project();
    let titles: Vec<String> = r.milestones().into_iter().map(|m| m.1).collect();
    let major = named(&titles, "1.0.0");
    r.milestone(4, &major, true);
    r.ticket(60, "the major's work", Some(4), None);
    // A pass never makes, retitles or closes a major, and makes nothing
    // beside it: it is not one of the three.
    let got = keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(got.next.as_ref().unwrap().version, "0.10");
    assert_eq!(got.backlog.as_ref().unwrap().version, "0.11");
    assert!(got.later.is_empty());
    assert_eq!(got.buttons.minor.as_deref(), Some("0.10.0"));
    // No pull goes into it.
    let refused = pressed(
        &r,
        &setup(true),
        &s,
        &Press::Pull {
            epic: 40,
            into: Target::Milestone(4),
        },
        1000,
    )
    .await;
    assert!(matches!(refused, Err(Refused::Conflict(_))), "{refused:?}");
    // The release of the next one is a minor.
    pressed(&r, &setup(true), &s, &RELEASE, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((kept.version.as_str(), kept.kind), ("0.10.0", Kind::Minor));
}

#[tokio::test]
async fn a_release_press_opens_a_bump_pull_request_as_the_person() {
    let d = dir("bump");
    let s = store(&d);
    let r = project();
    let base = r.world.head("main").unwrap();
    let said = pressed(&r, &setup(true), &s, &PATCH, 1000).await.unwrap();
    let no = pull(&r);
    assert!(said.said.contains(&format!("#{no}")), "{said:?}");
    let wrote = r.wrote();
    let [
        Wrote::Bumped {
            who,
            base: from,
            branch,
            title,
            body,
        },
    ] = wrote.as_slice()
    else {
        panic!("{wrote:?}");
    };
    assert_eq!(who, ALICE);
    assert_eq!(from, base.as_str());
    assert_eq!(branch, "release-v0.9.3");
    assert_eq!(title, "release v0.9.3");
    assert_eq!(
        r.file_at(branch, "Cargo.toml"),
        "[workspace.package]\nversion = \"0.9.3\"\n"
    );
    assert!(body.contains("#7 fix: a crash"), "{body}");
    assert!(body.contains("@alice"), "{body}");
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(
        (kept.version.as_str(), kept.kind, kept.pull),
        ("0.9.3", Kind::Patch, no)
    );
    assert_eq!(kept.pressed_by, "alice");
    assert_eq!(kept.head.as_deref(), Some(r.head_of(no).as_str()));
    // Nothing merges on its own, and a second press waits for the first.
    let again = press(&r.sites(), &setup(true), &s, BOB, key(BOB), &PATCH, 1001).await;
    assert!(
        matches!(again, Err(Refused::Conflict(ref w)) if w.contains(&format!("#{no}"))),
        "{again:?}"
    );
    let shown = keep(&r.sites(), &setup(true), &s, 1002).await.unwrap();
    assert_eq!(shown.buttons, Buttons::default());
    assert_eq!(shown.pending.unwrap().pull, no);
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Tagged { .. })));
}

#[tokio::test]
async fn a_press_during_a_pass_is_kept() {
    let d = dir("press-in-pass");
    let s = Arc::new(store(&d));
    let r = project();
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    // The pass reads the releases, then a person presses for a patch while
    // it reads the closed tickets, then it writes where the next read
    // starts. The pass's first board handle is that read's.
    {
        let (r2, s2) = (r.clone(), Arc::clone(&s));
        let rt = tokio::runtime::Handle::current();
        r.before("board", 1, move || {
            rt.block_on(pressed(&r2, &setup(true), &s2, &PATCH, 1100))
                .unwrap();
        });
    }
    let shown = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    let no = pull(&r);
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.pending.as_ref().map(|p| p.pull), Some(no));
    assert_eq!(kept.read_from, Some(1100));
    assert_eq!(shown.pending.map(|p| p.pull), Some(no));
    // The pass after it still follows the bump.
    let sha = r.merge(no);
    keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
    assert!(r.wrote().contains(&Wrote::Tagged {
        tag: "v0.9.3".into(),
        sha,
    }));
}

#[tokio::test]
async fn two_presses_at_once_open_one_bump() {
    let d = dir("two-presses");
    let s = store(&d);
    let r = project();
    let at = setup(true);
    // A press in hand: the next one is refused for it and opens nothing.
    {
        let _press = s.pressing("acme-web").unwrap();
        let got = pressed(&r, &at, &s, &PATCH, 999).await;
        assert!(
            matches!(got, Err(Refused::Conflict(ref w)) if w.contains("another release press")),
            "{got:?}"
        );
        assert!(r.bumps().is_empty());
    }
    // Both at once: one opens its bump. The other is refused for the press
    // in hand or, when the first is already handled, for its pull request.
    let sites = r.sites();
    let (a, b) = tokio::join!(
        pressed(&r, &at, &s, &PATCH, 1000),
        press(&sites, &at, &s, BOB, key(BOB), &RELEASE, 1000),
    );
    assert_eq!(r.bumps().len(), 1, "{a:?} {b:?}");
    let no = pull(&r);
    let refused = |x: &Result<_, Refused>| matches!(x, Err(Refused::Conflict(w)) if w.contains("another release press") || w.contains(&format!("#{no}")));
    assert!(
        (a.is_ok() && refused(&b)) || (b.is_ok() && refused(&a)),
        "{a:?} {b:?}"
    );
    assert_eq!(s.releases("acme-web").unwrap().pending.unwrap().pull, no);
    // Once the first is handled, the next press is refused for its pull
    // request, not for the one in hand.
    let again = press(&r.sites(), &setup(true), &s, BOB, key(BOB), &RELEASE, 1001).await;
    assert!(
        matches!(again, Err(Refused::Conflict(ref w)) if w.contains(&format!("#{no}"))),
        "{again:?}"
    );
}

#[tokio::test]
async fn the_minor_waits_for_its_open_issues() {
    let d = dir("minor-waits");
    let r = project();
    for n in [51, 52, 53] {
        r.ticket(n, "feat: open", Some(2), None);
    }
    let got = pressed(&r, &setup(true), &store(&d), &RELEASE, 1000).await;
    assert!(
        matches!(got, Err(Refused::Conflict(ref w)) if w.contains("3 open issues")),
        "{got:?}"
    );
    assert!(r.wrote().is_empty());
}

#[tokio::test]
async fn the_tag_follows_a_merge_after_a_restart() {
    let d = dir("restart");
    let r = project();
    {
        let s = store(&d);
        pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    }
    // Workshop restarts: a new store on the same file. Meanwhile a person
    // merged the pull request.
    let sha = r.merge(pull(&r));
    let s = store(&d);
    r.clear();
    let got = keep(&r.sites(), &setup(true), &s, 2000).await.unwrap();
    let after = r.wrote();
    assert_eq!(
        after[0],
        Wrote::Tagged {
            tag: "v0.10.0".into(),
            sha,
        }
    );
    // 0.10 is the current one now: 0.9 closes. No pass handled a release
    // before, so nothing rolls: the backlog 0.11 is next, and a backlog is
    // made after it.
    assert_eq!(
        after[1],
        Wrote::Edited {
            who: APP.into(),
            number: 1,
            title: None,
            open: Some(false)
        }
    );
    let (c, n, b) = the_three();
    assert_eq!(after[2], made(named(&[c, n, b], "0.12.0")));
    assert_eq!(got.current.unwrap().version, "0.10");
    assert_eq!(got.next.unwrap().version, "0.11");
    assert_eq!(got.backlog.unwrap().version, "0.12");
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.pending, None);
    assert_eq!(kept.done[0].pressed_by, "alice");
    assert_eq!(kept.done[0].merged_by.as_deref(), Some("bob"));
    assert_eq!(kept.done[0].kind, Kind::Minor);
    // The next pass tags nothing again.
    keep(&r.sites(), &setup(true), &s, 2100).await.unwrap();
    let tags = r
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Tagged { .. }))
        .count();
    assert_eq!(tags, 1);
}

#[tokio::test]
async fn a_pull_request_closed_unmerged_tags_nothing_and_the_next_press_opens_anew() {
    let d = dir("closed");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &PATCH, 1000).await.unwrap();
    let first = pull(&r);
    r.close_pull(first);
    let got = keep(&r.sites(), &setup(true), &s, 2000).await.unwrap();
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Tagged { .. })));
    assert_eq!(got.pending, None);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.3"));
    // The same version can be pressed again: a new pull request on the
    // same branch, which the bump's own left commit is moved from.
    let said = pressed(&r, &setup(true), &s, &PATCH, 2100).await.unwrap();
    let second = pull(&r);
    assert_ne!(second, first);
    assert!(said.said.contains(&format!("#{second}")), "{said:?}");
    let branches: Vec<String> = r.bumps().into_iter().map(|b| b.1).collect();
    assert_eq!(branches, ["release-v0.9.3", "release-v0.9.3"]);
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().pull,
        second
    );
}

#[tokio::test]
async fn a_factory_without_release_settings_shows_no_buttons() {
    let d = dir("no-release");
    let s = store(&d);
    let r = project();
    let got = keep(&r.sites(), &setup(false), &s, 1000).await.unwrap();
    assert_eq!(got.buttons, Buttons::default());
    // The milestones are still there, and an epic can still be pulled in.
    assert!(got.current.is_some() && got.next.is_some() && got.backlog.is_some());
    assert_eq!(got.epics.len(), 1);
    for p in [PATCH, RELEASE] {
        let got = pressed(&r, &setup(false), &s, &p, 1000).await;
        assert!(
            matches!(got, Err(Refused::Conflict(ref w)) if w.contains("[release]")),
            "{got:?}"
        );
    }
    assert!(r.wrote().is_empty());
}

// --- The view, pure: what the pass read, as the page shows it -------------

fn open(number: u64, title: &str, open_issues: u64) -> Milestone {
    Milestone {
        number,
        title: title.to_owned(),
        open: true,
        open_issues,
        closed_issues: 2,
        due: None,
    }
}

/// What a pass reads of a project at 0.9.2: its current 0.9 (#1) with an
/// open issue, next 0.10 (#2) and the backlog 0.11 (#3); epic #40 in none
/// and #50 in the next.
fn read() -> (Vec<Milestone>, Vec<String>, Vec<Epic>) {
    let (current, next, backlog) = the_three();
    (
        vec![
            open(1, &current, 1),
            open(2, &next, 0),
            Milestone {
                closed_issues: 0,
                ..open(3, &backlog, 0)
            },
        ],
        vec!["v0.9.0".into(), "v0.9.1".into(), "v0.9.2".into()],
        vec![
            Epic {
                number: 40,
                title: "An epic".into(),
                milestone: None,
                parts: vec![41, 42],
            },
            Epic {
                number: 50,
                title: "In the next".into(),
                milestone: Some(2),
                parts: vec![],
            },
        ],
    )
}

#[test]
fn the_view_shows_epics_in_neither_and_each_milestone_s_own() {
    let (all, tags, epics) = read();
    let got = view(&setup(true), &all, &tags, &epics, Vec::new(), None);
    assert_eq!(got.latest.as_deref(), Some("0.9.2"));
    assert_eq!(
        got.epics.iter().map(|e| e.number).collect::<Vec<_>>(),
        vec![40]
    );
    assert_eq!(got.next.as_ref().unwrap().epics[0].number, 50);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.3"));
    assert_eq!(got.buttons.minor.as_deref(), Some("0.10.0"));
}

#[test]
fn a_press_reads_as_the_page_sends_it() {
    let p = |s: &str| serde_json::from_str::<Press>(s);
    assert_eq!(p(r#"{"action":"patch"}"#).unwrap(), PATCH);
    assert_eq!(p(r#"{"action":"release"}"#).unwrap(), RELEASE);
    let version = Some("0.11.0".to_owned());
    assert_eq!(
        p(r#"{"action":"release","version":"0.11.0"}"#).unwrap(),
        Press::Release { version }
    );
    assert_eq!(
        p(r#"{"action":"pull","epic":4,"into":"current"}"#).unwrap(),
        Press::Pull {
            epic: 4,
            into: Target::Current
        }
    );
    let version = Some("0.9.3".to_owned());
    assert_eq!(
        p(r#"{"action":"patch","version":"0.9.3"}"#).unwrap(),
        Press::Patch { version }
    );
    // The presses industry 1.0 retired read as no press at all.
    for bad in [
        r#"{"action":"merge"}"#,
        r#"{"action":"pull","epic":4,"into":"later"}"#,
        r#"{"action":"major","confirm":"1.0.0"}"#,
        r#"{"action":"plan"}"#,
        r#"{"action":"patch","version":11}"#,
        r#"{"action":"drop","milestone":4,"version":"0.11.0"}"#,
        r#"{}"#,
    ] {
        assert!(p(bad).is_err(), "{bad}");
    }
}

// --- Extra milestones and the target (spec 2026-11-12-release-target.md) ---

/// [`project`] as a factory left it from before industry kept three: 0.11
/// (#3), planned as a later release and holding epic #60 with its part
/// #61, an open #62 and two closed, sits between next and a backlog 0.12
/// (#4). It is no slot.
fn with_extra() -> Repo {
    let r = project();
    r.epic(60, "Wanted soon", Some(3), &[61]);
    r.ticket(62, "feat: soon", Some(3), None);
    r.ticket(63, "feat: done soon", Some(3), Some(CloseReason::Done));
    r.ticket(64, "feat: done too", Some(3), Some(CloseReason::Done));
    let titles: Vec<String> = r.milestones().into_iter().map(|m| m.1).collect();
    r.milestone(4, &named(&titles, "0.12.0"), true);
    r
}

#[tokio::test]
async fn an_extra_milestone_is_left_alone_and_named() {
    let d = dir("extra");
    let s = store(&d);
    let r = with_extra();
    let extra = r.title(3);
    let got = keep(&r.sites(), &setup(false), &s, 1000).await.unwrap();
    // Nothing is made, closed, retitled or emptied for it.
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(
        got.later
            .iter()
            .map(|m| m.title.clone())
            .collect::<Vec<_>>(),
        vec![extra.clone()]
    );
    assert_eq!(got.later[0].epics[0].number, 60);
    assert_eq!(got.backlog.as_ref().unwrap().version, "0.12");
    let rel = workshop_sync::obeya::releases_of(&got).unwrap();
    assert_eq!(rel.slots.slot_of(v("0.11.0")), None);
    assert_eq!(rel.slots.backlog, v("0.12.0"));
    // The pass writes it down where `industry doctor` reads it.
    workshop_sync::milestones::write_extra(d.path(), &setup(false), &got).unwrap();
    let path = workshop_sync::milestones::extra_path(d.path(), "acme-web");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("{extra}\n")
    );
    // And empties it once there is none.
    let none = keep(&project().sites(), &setup(false), &s, 1100)
        .await
        .unwrap();
    workshop_sync::milestones::write_extra(d.path(), &setup(false), &none).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
}

#[tokio::test]
async fn a_closed_backlog_is_opened_again_not_made_twice() {
    let d = dir("open-again");
    let s = store(&d);
    let r = project();
    r.edit(3, &TargetEdit::Close);
    keep(&r.sites(), &setup(false), &s, 1000).await.unwrap();
    assert_eq!(
        r.wrote(),
        vec![Wrote::Edited {
            who: APP.into(),
            number: 3,
            title: None,
            open: Some(true)
        }]
    );
}

#[tokio::test]
async fn an_epic_is_pulled_into_any_open_milestone_and_moved_between_them() {
    let d = dir("pull-later");
    let s = store(&d);
    let r = with_extra();
    let pull = |epic, into| Press::Pull { epic, into };
    for (epic, into) in [
        (40, Target::Milestone(3)),
        (60, Target::Next),
        (40, Target::Milestone(4)),
    ] {
        pressed(&r, &setup(false), &s, &pull(epic, into), 1000)
            .await
            .unwrap();
    }
    let placed = |issue, milestone| Wrote::Placed {
        who: ALICE.into(),
        issue,
        milestone,
    };
    assert_eq!(
        r.wrote(),
        vec![
            placed(40, 3),
            placed(41, 3),
            placed(42, 3),
            placed(60, 2),
            placed(61, 2),
            placed(40, 4),
            placed(41, 4),
            placed(42, 4)
        ]
    );
    // Not into an old milestone, a person's major, nor one of the
    // project's own.
    r.milestone(5, "0.8 Sorja Käki", true);
    r.milestone(6, "Q4 launch", true);
    r.milestone(7, "1.0 Sorja Käki", true);
    for m in [5, 6, 7, 99] {
        let refused = pressed(&r, &setup(false), &s, &pull(40, Target::Milestone(m)), 1000).await;
        assert!(
            matches!(refused, Err(Refused::Conflict(_))),
            "{m}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn only_an_empty_extra_milestone_can_be_dropped() {
    let d = dir("drop");
    let s = store(&d);
    let r = with_extra();
    // An empty extra 0.12, and the backlog 0.13 after it.
    let backlog = r.title(4).replacen("0.12", "0.13", 1);
    r.edit(4, &TargetEdit::Retitle(backlog));
    let titles: Vec<String> = r.milestones().into_iter().map(|m| m.1).collect();
    r.milestone(5, &named(&titles, "0.12.0"), true);
    let drop = |milestone| Press::Drop { milestone };
    for (m, why) in [
        (1, "the current one"),
        (2, "the next one"),
        (3, "it holds issues"),
        (4, "the backlog, empty as it is"),
    ] {
        let refused = pressed(&r, &setup(false), &s, &drop(m), 1000).await;
        assert!(
            matches!(refused, Err(Refused::Conflict(_))),
            "{why}: {refused:?}"
        );
    }
    pressed(&r, &setup(false), &s, &drop(5), 1000)
        .await
        .unwrap();
    assert_eq!(
        r.wrote(),
        vec![Wrote::Edited {
            who: ALICE.into(),
            number: 5,
            title: None,
            open: Some(false)
        }]
    );
}

/// [`read`] as [`with_extra`] holds it.
fn read_extra() -> (Vec<Milestone>, Vec<String>, Vec<Epic>) {
    let (mut all, tags, mut epics) = read();
    all[2].open_issues = 2;
    all[2].closed_issues = 2;
    let titles: Vec<String> = all.iter().map(|m| m.title.clone()).collect();
    all.push(Milestone {
        closed_issues: 0,
        ..open(4, &named(&titles, "0.12.0"), 0)
    });
    epics.push(Epic {
        number: 60,
        title: "Wanted soon".into(),
        milestone: Some(3),
        parts: vec![61],
    });
    (all, tags, epics)
}

#[test]
fn the_view_names_the_target_and_shows_what_is_after_next() {
    let (mut all, tags, epics) = read_extra();
    let got = view(&setup(true), &all, &tags, &epics, Vec::new(), None);
    // The current one has an open issue: patch work goes first.
    assert_eq!(got.target.as_deref(), Some(all[0].title.as_str()));
    assert_eq!(got.later.len(), 1);
    assert_eq!(got.later[0].epics[0].number, 60);
    assert_eq!(
        got.epics.iter().map(|e| e.number).collect::<Vec<_>>(),
        vec![40],
        "60 is in a shown milestone"
    );
    all[0].open_issues = 0;
    let got = view(&setup(true), &all, &tags, &epics, Vec::new(), None);
    // The next one has none open either: the extra one is the target.
    assert_eq!(got.target.as_deref(), Some(all[2].title.as_str()));
    all[2].open_issues = 0;
    all[3].open_issues = 4;
    let got = view(&setup(true), &all, &tags, &epics, Vec::new(), None);
    assert_eq!(got.target.as_deref(), Some(all[3].title.as_str()));
    all[3].open_issues = 0;
    let got = view(&setup(true), &all, &tags, &epics, Vec::new(), None);
    assert_eq!(got.target, None);
}

#[test]
fn the_new_presses_read_as_the_page_sends_them() {
    let p = |s: &str| serde_json::from_str::<Press>(s);
    assert_eq!(
        p(r#"{"action":"drop","milestone":7}"#).unwrap(),
        Press::Drop { milestone: 7 }
    );
    assert_eq!(
        p(r#"{"action":"pull","epic":4,"into":{"milestone":7}}"#).unwrap(),
        Press::Pull {
            epic: 4,
            into: Target::Milestone(7)
        }
    );
    for bad in [
        r#"{"action":"drop"}"#,
        r#"{"action":"pull","epic":4,"into":{"milestone":"x"}}"#,
    ] {
        assert!(p(bad).is_err(), "{bad}");
    }
}

// --- The three releases: the roll, strays and the refill, Obeya or not ----

const CONTROL: u64 = 1;

/// A factory whose milestones industry keeps, with its control issue.
fn kept() -> Setup {
    Setup {
        control: Some(CONTROL),
        ..setup(true)
    }
}

/// A factory whose milestones a person keeps by hand.
fn by_hand() -> Setup {
    Setup {
        mode: settings::Milestones::Hand,
        ..kept()
    }
}

fn item(n: u64) -> queue::Item {
    queue::Item {
        issue: n,
        title: format!("issue {n}"),
        state: queue::State::CanStart,
    }
}

/// The sync's read: `loose` tickets, each in the release of its version
/// when it has one, read from `read_from`.
fn lineup(loose: &[(u64, Option<&str>)], read_from: i64) -> Lineup {
    let mut view = queue::View {
        loose: loose.iter().map(|(n, _)| (*n, item(*n))).collect(),
        ..queue::View::default()
    };
    for (n, at) in loose {
        if let Some(at) = at {
            view.releases.insert(*n, v(at));
        }
    }
    Lineup {
        order: queue::Order {
            priority: vec![],
            epics: vec![],
            loose: loose.iter().map(|(n, _)| *n).collect(),
        },
        view,
        urgent: Default::default(),
        skip: Default::default(),
        unknown: false,
        read_from,
    }
}

/// A project at 0.9.0 whose pass made current 0.9, next 0.10 and the
/// backlog 0.11, numbered 1 to 3.
async fn three(s: &Store) -> Repo {
    let r = Repo::new();
    r.world.set_now(At::new(900));
    r.tags(&["v0.9.0"]);
    keep_with(&r.sites(), &kept(), s, 1000, None).await.unwrap();
    r.clear();
    r
}

/// Open tickets `numbers` in milestone `m` when given, which a pass may
/// place.
fn open_tickets(r: &Repo, numbers: impl IntoIterator<Item = u64>, m: Option<u64>) {
    for n in numbers {
        r.ticket(n, &format!("issue {n}"), m, None);
    }
}

#[tokio::test]
async fn kept_by_hand_a_pass_only_reads() {
    let d = dir("by-hand");
    let s = store(&d);
    let r = Repo::new();
    r.world.set_now(At::new(900));
    r.tags(&["v1.1.0"]);
    r.milestone(1, "Someday", true);
    r.milestone_due(2, "Soon", 5000);
    r.milestone(3, "v1.2.0", true);
    r.milestone(4, "1.1 the fixes", true);
    r.milestone(5, "1.0", false);
    r.ticket(20, "feat: soon", Some(2), None);
    r.ticket(21, "feat: next", Some(3), None);
    r.ticket(22, "feat: next too", Some(3), None);
    r.closed_at(8, "fix: a typo", None, 1200);
    open_tickets(&r, [7], None);
    let l = lineup(&[(7, None)], 5000);
    for at in [1000, 1300] {
        let (got, refilled) = keep_with(&r.sites(), &by_hand(), &s, at, Some(&l))
            .await
            .unwrap();
        // Nothing made, retitled or closed, no stray or closed bug placed.
        assert!(r.wrote().is_empty(), "{:?}", r.wrote());
        assert_eq!(refilled, None);
        assert!(got.hand);
        assert_eq!(got.current.as_ref().unwrap().title, "1.1 the fixes");
        assert_eq!(got.next.as_ref().unwrap().title, "v1.2.0");
        let later: Vec<&str> = got.later.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(later, ["Soon", "Someday"], "by due date, none last");
        assert_eq!(got.backlog, None);
        assert_eq!(got.target.as_deref(), Some("v1.2.0"));
        assert_eq!(got.buttons, Buttons::default());
        // Obeya has no slots to plan with here.
        assert!(workshop_sync::obeya::releases_of(&got).is_none());
    }
    for p in [
        PATCH,
        RELEASE,
        Press::Drop { milestone: 1 },
        Press::Pull {
            epic: 40,
            into: Target::Next,
        },
    ] {
        let got = pressed(&r, &by_hand(), &s, &p, 1400).await;
        assert!(
            matches!(got, Err(Refused::Conflict(ref w)) if w.contains("by hand")),
            "{p:?}: {got:?}"
        );
    }
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
}

#[tokio::test]
async fn kept_by_hand_an_industry_title_counts_by_its_version() {
    let d = dir("by-hand-titles");
    let s = store(&d);
    let r = Repo::new();
    r.tags(&["v0.9.0"]);
    r.milestone(1, "0.10 Ripeä Ilves", true);
    r.milestone(2, "0.9", true);
    let (got, _) = keep_with(&r.sites(), &by_hand(), &s, 1000, None)
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(got.current.unwrap().title, "0.9");
    assert_eq!(got.next.unwrap().title, "0.10 Ripeä Ilves");
}

#[tokio::test]
async fn a_first_pass_makes_current_next_and_the_backlog() {
    let d = dir("three");
    let s = store(&d);
    let r = Repo::new();
    r.tags(&["v0.9.0"]);
    let (got, refilled) = keep_with(&r.sites(), &kept(), &s, 1000, None)
        .await
        .unwrap();
    assert_eq!(refilled, None);
    let versions: Vec<String> = r
        .wrote()
        .iter()
        .filter_map(|w| match w {
            Wrote::Made { who, title } if who == APP => {
                Some(queue::milestone::parse_title(title).unwrap().0.to_string())
            }
            _ => None,
        })
        .collect();
    assert_eq!(versions, ["0.9.0", "0.10.0", "0.11.0"]);
    assert!(got.later.is_empty());
    assert_eq!(got.backlog.unwrap().version, "0.11");
    let kept_now = s.releases("acme-web").unwrap();
    assert_eq!(kept_now.refilled.as_deref(), Some("0.9.0"));
    assert_eq!(kept_now.slots_at, Some(1000));
    // The next pass makes nothing more.
    r.clear();
    keep_with(&r.sites(), &kept(), &s, 1100, None)
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
}

#[tokio::test]
async fn the_four_from_before_keep_their_extra_and_it_is_next_in_turn() {
    // Obeya's pass before 1.0 kept live 0.9, current 0.10, next 0.11 and
    // the backlog 0.12. Now 0.9 is current, 0.10 next and 0.12 the
    // backlog; 0.11 is no slot.
    let d = dir("four-before");
    let s = store(&d);
    let r = Repo::new();
    let mut titles: Vec<String> = Vec::new();
    for ver in ["0.9.0", "0.10.0", "0.11.0", "0.12.0"] {
        titles.push(named(&titles, ver));
    }
    r.tags(&["v0.9.0"]);
    for (i, t) in titles.iter().enumerate() {
        r.milestone(i as u64 + 1, t, true);
    }
    s.update_releases("acme-web", |k| {
        k.refilled = Some("0.9.0".into());
        Ok(())
    })
    .unwrap();
    let (got, _) = keep_with(&r.sites(), &kept(), &s, 1000, Some(&lineup(&[], 900)))
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(got.current.unwrap().version, "0.9");
    assert_eq!(got.next.unwrap().version, "0.10");
    assert_eq!(
        got.later
            .iter()
            .map(|m| m.version.as_str())
            .collect::<Vec<_>>(),
        ["0.11"]
    );
    assert_eq!(got.backlog.unwrap().version, "0.12");
    // A ticket in it stays there: no stray, no move.
    open_tickets(&r, [7], Some(3));
    let l = lineup(&[(7, Some("0.11.0"))], 1500);
    keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    // 0.10.0 is out: 0.9 closes, 0.10 is current and 0.11 the next, with
    // nothing retitled and nothing made.
    r.tags(&["v0.10.0"]);
    let (got, _) = keep_with(&r.sites(), &kept(), &s, 3000, None)
        .await
        .unwrap();
    assert_eq!(
        r.wrote(),
        vec![Wrote::Edited {
            who: APP.into(),
            number: 1,
            title: None,
            open: Some(false)
        }]
    );
    assert_eq!(got.next.unwrap().title, titles[2]);
    assert_eq!(got.backlog.unwrap().title, titles[3]);
    assert!(got.later.is_empty());
}

#[tokio::test]
async fn a_minor_release_rolls_the_backlog_up_under_its_name_and_makes_a_fresh_next() {
    let d = dir("roll");
    let s = store(&d);
    let r = three(&s).await;
    let before = r.milestones();
    let (_, name) = queue::milestone::parse_title(&before[2].1).unwrap();
    r.tags(&["v0.10.0"]);
    let (got, refilled) = keep_with(&r.sites(), &kept(), &s, 2000, Some(&lineup(&[], 1500)))
        .await
        .unwrap();
    assert_eq!(refilled, None, "no sync has read the rolled milestones yet");
    let retitled = queue::milestone::title(v("0.12.0"), &name);
    let wrote = r.wrote();
    assert_eq!(
        wrote[0],
        Wrote::Edited {
            who: APP.into(),
            number: 1,
            title: None,
            open: Some(false)
        },
        "the old current 0.9 closes once 0.10 is out"
    );
    assert_eq!(
        wrote[1],
        Wrote::Edited {
            who: APP.into(),
            number: 3,
            title: Some(retitled.clone()),
            open: None
        }
    );
    let Wrote::Made { who, title: fresh } = &wrote[2] else {
        panic!("{wrote:?}")
    };
    assert_eq!(who, APP);
    let (fresh_v, fresh_name) = queue::milestone::parse_title(fresh).unwrap();
    assert_eq!(fresh_v, v("0.11.0"));
    assert_ne!(fresh_name, name, "the new next takes a fresh name");
    assert_eq!(wrote.len(), 3, "{wrote:?}");
    // The old next is current.
    assert_eq!(got.current.unwrap().title, before[1].1);
    assert_eq!(got.next.unwrap().title, *fresh);
    assert_eq!(got.backlog.unwrap().title, retitled);
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.refilled.as_deref(), Some("0.9.0"), "not refilled yet");
    assert_eq!(kept.slots_at, Some(2000));
}

#[tokio::test]
async fn a_roll_that_stopped_after_the_retitle_is_not_rolled_twice() {
    // A pass retitled the backlog 0.11 to 0.12 after 0.10.0, then GitHub
    // refused the new next. The pass after it makes 0.11 and moves nothing.
    let d = dir("roll-resumed");
    let s = store(&d);
    let r = three(&s).await;
    let before = r.milestones();
    let (_, name) = queue::milestone::parse_title(&before[2].1).unwrap();
    let retitled = queue::milestone::title(v("0.12.0"), &name);
    r.tags(&["v0.10.0"]);
    r.edit(1, &TargetEdit::Close);
    r.edit(3, &TargetEdit::Retitle(retitled.clone()));
    let (got, _) = keep_with(&r.sites(), &kept(), &s, 2000, None)
        .await
        .unwrap();
    let wrote = r.wrote();
    let [Wrote::Made { title: fresh, .. }] = wrote.as_slice() else {
        panic!("{wrote:?}")
    };
    assert_eq!(queue::milestone::parse_title(fresh).unwrap().0, v("0.11.0"));
    assert_eq!(got.next.unwrap().title, *fresh);
    assert_eq!(got.backlog.unwrap().title, retitled);
}

#[tokio::test]
async fn a_patch_release_rolls_nothing() {
    let d = dir("patch-rolls-nothing");
    let s = store(&d);
    let r = three(&s).await;
    r.tags(&["v0.9.1"]);
    let (got, _) = keep_with(&r.sites(), &kept(), &s, 2000, Some(&lineup(&[], 1500)))
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(got.current.unwrap().version, "0.9");
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.2"));
}

/// [`three`] after 0.10.0 shipped `shipped` tickets: the pass rolled, so
/// the new next is milestone 4, at 0.11, and the backlog 3, now 0.12. The
/// backlog holds the open tickets `waiting`.
async fn rolled_three(s: &Store, shipped: u64, waiting: std::ops::Range<u64>) -> Repo {
    let r = three(s).await;
    for n in 0..shipped {
        r.ticket(11 + n, "feat: shipped", Some(2), Some(CloseReason::Done));
    }
    open_tickets(&r, waiting, Some(3));
    r.tags(&["v0.10.0"]);
    keep_with(&r.sites(), &kept(), s, 2000, None).await.unwrap();
    r.clear();
    r
}

#[tokio::test]
async fn the_refill_waits_for_a_sync_after_the_roll_and_fills_next_once() {
    let d = dir("obeya-refill");
    let s = store(&d);
    // 0.10 shipped 2 tickets.
    let r = rolled_three(&s, 2, 30..33).await;
    let fresh = r.milestones()[3].clone();
    assert_eq!(fresh.0, 4);
    let tickets = [
        (30, Some("0.12.0")),
        (31, Some("0.12.0")),
        (32, Some("0.12.0")),
    ];
    // A sync that began before the roll read the old milestones.
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&lineup(&tickets, 2000)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    // One that began after it: 0.10 shipped 2 tickets, so 2 move.
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2200, Some(&lineup(&tickets, 2050)))
        .await
        .unwrap();
    assert_eq!(
        got,
        Some(Refilled {
            release: fresh.1.clone(),
            tickets: vec![30, 31],
            left: vec![],
            stuck: None,
        })
    );
    assert_eq!(
        r.wrote(),
        vec![
            Wrote::Placed {
                who: APP.into(),
                issue: 30,
                milestone: 4
            },
            Wrote::Placed {
                who: APP.into(),
                issue: 31,
                milestone: 4
            }
        ]
    );
    assert_eq!(
        s.releases("acme-web").unwrap().refilled.as_deref(),
        Some("0.10.0")
    );
    // Once per release: the next pass, even on an empty next, fills nothing.
    r.clear();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2300, Some(&lineup(&tickets, 2250)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
}

#[tokio::test]
async fn the_refill_never_takes_what_the_pass_skips() {
    let d = dir("obeya-refill-skips");
    let s = store(&d);
    // 0.10 shipped 3 tickets, so the refill would take 3 from the backlog.
    let r = rolled_three(&s, 3, 30..33).await;
    // The old control issue and an issue in one of the project's own
    // milestones sit in the backlog too, first in its order.
    open_tickets(&r, [CONTROL, 5], Some(3));
    let mut l = lineup(
        &[
            (CONTROL, Some("0.12.0")),
            (5, Some("0.12.0")),
            (30, Some("0.12.0")),
            (31, Some("0.12.0")),
            (32, Some("0.12.0")),
        ],
        2050,
    );
    l.skip.insert(5);
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
        .await
        .unwrap();
    // Without the skip the first three in backlog order would be the
    // control issue, 5 and 30. The pass takes only the three ordinary
    // tickets and never a skipped one.
    assert_eq!(got.unwrap().tickets, vec![30, 31, 32]);
    assert_eq!(
        r.wrote(),
        vec![
            Wrote::Placed {
                who: APP.into(),
                issue: 30,
                milestone: 4
            },
            Wrote::Placed {
                who: APP.into(),
                issue: 31,
                milestone: 4
            },
            Wrote::Placed {
                who: APP.into(),
                issue: 32,
                milestone: 4
            },
        ]
    );
}

#[tokio::test]
async fn the_refill_takes_as_many_as_the_release_shipped() {
    let d = dir("obeya-shipped");
    let s = store(&d);
    s.update_releases("acme-web", |k| {
        k.done.push(Done {
            version: "0.10.0".into(),
            kind: Kind::Minor,
            pull: 100,
            pressed_by: "jules".into(),
            merged_by: None,
            sha: "sha".into(),
            tagged_at: 1900,
            holds: vec![11, 12, 13],
        });
        Ok(())
    })
    .unwrap();
    let r = rolled_three(&s, 0, 30..36).await;
    let tickets: Vec<(u64, Option<&str>)> = (30..36).map(|n| (n, Some("0.12.0"))).collect();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&lineup(&tickets, 2050)))
        .await
        .unwrap();
    assert_eq!(got.unwrap().tickets, vec![30, 31, 32]);
}

#[tokio::test]
async fn no_refill_while_the_tracker_counts_open_issues_in_next() {
    let d = dir("obeya-next-held");
    let s = store(&d);
    let r = rolled_three(&s, 0, 30..31).await;
    open_tickets(&r, [33], Some(4));
    let (_, got) = keep_with(
        &r.sites(),
        &kept(),
        &s,
        2100,
        Some(&lineup(&[(30, Some("0.12.0"))], 2050)),
    )
    .await
    .unwrap();
    assert_eq!(got, None);
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(
        s.releases("acme-web").unwrap().refilled.as_deref(),
        Some("0.10.0"),
        "decided: the next release was not empty"
    );
}

#[tokio::test]
async fn strays_go_to_the_backlog_but_not_the_control_issue_or_what_is_skipped() {
    let d = dir("obeya-strays");
    let s = store(&d);
    let r = three(&s).await;
    open_tickets(&r, [CONTROL, 5, 7], None);
    open_tickets(&r, [8], Some(2));
    let mut l = lineup(
        &[(CONTROL, None), (5, None), (7, None), (8, Some("0.10.0"))],
        1500,
    );
    l.skip.insert(5);
    keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert_eq!(
        r.wrote(),
        vec![Wrote::Placed {
            who: APP.into(),
            issue: 7,
            milestone: 3
        }]
    );
    // A factory without the line: the number is never required, so every
    // stray goes. The pass needs a sync that read these after the last one
    // placed: the store marks each stray pass.
    r.clear();
    let uncontrolled = Setup {
        control: None,
        ..kept()
    };
    open_tickets(&r, [9], None);
    let mut l2 = lineup(
        &[(CONTROL, None), (5, None), (9, None), (8, Some("0.10.0"))],
        2500,
    );
    l2.skip.insert(5);
    keep_with(&r.sites(), &uncontrolled, &s, 2600, Some(&l2))
        .await
        .unwrap();
    assert_eq!(
        r.wrote(),
        vec![
            Wrote::Placed {
                who: APP.into(),
                issue: CONTROL,
                milestone: 3
            },
            Wrote::Placed {
                who: APP.into(),
                issue: 9,
                milestone: 3
            }
        ]
    );
    // A sync that began before the milestones were made read none of them.
    r.clear();
    l2.read_from = 1000;
    keep_with(&r.sites(), &kept(), &s, 2700, Some(&l2))
        .await
        .unwrap();
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
}

fn placed(r: &Repo) -> Vec<u64> {
    r.wrote()
        .iter()
        .filter_map(|w| match w {
            Wrote::Placed { issue, .. } => Some(*issue),
            _ => None,
        })
        .collect()
}

/// What the pass put where, as the App: each ticket with its milestone.
fn by_app(r: &Repo) -> Vec<(u64, u64)> {
    let of = |w: Wrote| match w {
        Wrote::Placed {
            who,
            issue,
            milestone,
        } if who == APP => Some((issue, milestone)),
        _ => None,
    };
    r.wrote().into_iter().filter_map(of).collect()
}

/// The read of [`three`]'s queue at 1500: the epic #40 with its parts #41
/// and #42, and #5 and #7, all in no release.
fn before_the_press(r: &Repo) -> Lineup {
    r.epic(40, "epic: the board", None, &[41, 42]);
    open_tickets(r, [5, 7], None);
    let mut l = lineup(&[(5, None), (7, None)], 1500);
    let epic = queue::Epic {
        epic: 40,
        title: "epic: the board".into(),
        parts: vec![item(41), item(42)],
    };
    l.view.epics.insert(40, epic);
    l
}

/// A ticket or an epic that a person put in a release after the queue was
/// read stays there, by whichever way they did it: a pull on the milestones
/// page, a move from Obeya, or a milestone set on GitHub. The others are
/// placed.
#[tokio::test]
async fn what_a_person_placed_since_the_read_stays() {
    let d = dir("placed-since");
    for (way, left) in [
        ("pull", vec![(5, 3), (7, 3)]),
        ("obeya", vec![(7, 3), (40, 3), (41, 3), (42, 3)]),
        ("github", vec![(7, 3), (40, 3), (41, 3), (42, 3)]),
        ("own", vec![(7, 3), (40, 3), (41, 3), (42, 3)]),
    ] {
        let s = Store::open(&d.path().join(format!("{way}.db"))).unwrap();
        let r = three(&s).await;
        let l = before_the_press(&r);
        r.milestone(9, "The summer fair", true);
        r.clear();
        match way {
            "pull" => {
                let (epic, into) = (40, Target::Next);
                pressed(&r, &kept(), &s, &Press::Pull { epic, into }, 1700)
                    .await
                    .unwrap();
            }
            "obeya" => place(&r.sites(), key(ALICE), 5, 2).await.unwrap(),
            "github" => r.ticket(5, "issue 5", Some(1), None),
            _ => r.ticket(5, "issue 5", Some(9), None),
        }
        keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
            .await
            .unwrap();
        let mut got = by_app(&r);
        got.sort_unstable();
        assert_eq!(got, left, "{way}");
    }
}

/// So does one a person places while the pass runs, before the write.
#[tokio::test]
async fn what_a_person_places_during_the_pass_stays() {
    let d = dir("placed-during");
    let s = store(&d);
    let r = three(&s).await;
    open_tickets(&r, [5, 7], None);
    r.clear();
    let r2 = r.clone();
    r.before("ticket_writes", 2, move || {
        r2.ticket(7, "issue 7", Some(2), None);
    });
    let l = lineup(&[(5, None), (7, None)], 1500);
    keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(5, 3)]);
}

/// The refill takes no ticket that a person moved out of the backlog since
/// the read, and tells of none.
#[tokio::test]
async fn the_refill_leaves_what_a_person_moved() {
    let d = dir("refill-moved");
    let s = store(&d);
    let r = rolled_three(&s, 2, 30..33).await;
    let tickets: Vec<(u64, Option<&str>)> = (30..33).map(|n| (n, Some("0.12.0"))).collect();
    let l = lineup(&tickets, 2050);
    r.clear();
    place(&r.sites(), key(ALICE), 30, 2).await.unwrap();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(31, 4)]);
    assert_eq!(got.unwrap().tickets, vec![31]);
}

/// A closed ticket in no milestone joins the current release, unless a person
/// put it in a milestone while the pass runs, an old release's too.
#[tokio::test]
async fn a_closed_ticket_a_person_placed_joins_no_release() {
    let d = dir("joins-placed");
    for to in [2, 9] {
        let s = Store::open(&d.path().join(format!("{to}.db"))).unwrap();
        let r = three(&s).await;
        r.milestone(9, "0.8 Suulas Suokukko", false);
        r.closed_at(5, "fix: a crash", None, 1200);
        r.closed_at(7, "fix: another", None, 1200);
        r.clear();
        let r2 = r.clone();
        r.before("ticket_writes", 2, move || {
            r2.closed_at(7, "fix: another", Some(to), 1200);
        });
        keep_with(&r.sites(), &kept(), &s, 1300, None)
            .await
            .unwrap();
        assert_eq!(by_app(&r), [(5, 1)], "{to}");
    }
}

/// A ticket gone since the queue was read is left alone, and the pass goes on
/// with the others. An open one in a closed milestone is in no release, so it
/// is placed.
#[tokio::test]
async fn a_ticket_that_is_gone_ends_no_pass() {
    let d = dir("gone");
    let s = store(&d);
    let r = three(&s).await;
    r.milestone(9, "0.8 Suulas Suokukko", false);
    open_tickets(&r, [5], None);
    open_tickets(&r, [7], Some(9));
    r.clear();
    let l = lineup(&[(5, None), (6, None), (7, None)], 1500);
    keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(5, 3), (7, 3)]);
}

/// A refill of which every ticket was moved or is gone since the read is done, and says
/// of each why it is not in the release.
#[tokio::test]
async fn a_refill_that_moved_nothing_says_why() {
    let d = dir("refill-nothing");
    let s = store(&d);
    let r = rolled_three(&s, 2, 30..31).await;
    let backlog = Some("0.12.0");
    let l = lineup(&[(30, backlog), (31, backlog)], 2050);
    place(&r.sites(), key(ALICE), 30, 2).await.unwrap();
    r.clear();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
        .await
        .unwrap();
    let want = told(&[], vec![left(30, Why::Moved), left(31, Why::Gone)]);
    assert_eq!((unnamed(got), by_app(&r)), (Some(want), vec![]));
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.refilled.as_deref(), Some("0.10.0"));
}

/// A project whose release of 0.10 is due a refill of three from #30 to #33
/// in the backlog, its site with `faults`.
async fn due_a_refill(s: &Store, faults: impl Fn(Faulty<FakeSite>) -> Faulty<FakeSite>) -> Repo {
    due_a_refill_on(s, faults).await.0
}

/// [`due_a_refill`], and its site, which knows what it was asked.
async fn due_a_refill_on(
    s: &Store,
    faults: impl Fn(Faulty<FakeSite>) -> Faulty<FakeSite>,
) -> (Repo, Arc<Faulty<FakeSite>>) {
    let mut site = None;
    let r = Repo::of(tehas_ports::fake::World::new(), |w| {
        let made = Arc::new(faults(Faulty::new(FakeSite::new(w))));
        site = Some(Arc::clone(&made));
        made
    });
    r.world.set_now(At::new(900));
    r.tags(&["v0.9.0"]);
    let at = kept();
    keep_with(&r.sites(), &at, s, 1000, None).await.unwrap();
    for n in 11..14 {
        r.ticket(n, "feat: shipped", Some(2), Some(CloseReason::Done));
    }
    open_tickets(&r, 30..34, Some(3));
    r.tags(&["v0.10.0"]);
    keep_with(&r.sites(), &at, s, 2000, None).await.unwrap();
    r.clear();
    (r, site.unwrap())
}

const SET: Op = Op::Tickets(tehas_ports::fake::TicketsOp::SetTarget);

/// The queue of [`due_a_refill`], with `placed` in the next release already.
fn waiting(placed: &[u64], read_from: i64) -> Lineup {
    let of = |n| match placed.contains(&n) {
        true => (n, Some("0.11.0")),
        false => (n, Some("0.12.0")),
    };
    lineup(&[30, 31, 32, 33].map(of), read_from)
}

/// The queue of [`due_a_refill`] as a sync at `read_from` read it.
async fn passes(r: &Repo, s: &Store, now: i64) -> (Option<Refilled>, View) {
    let l = waiting(&[], now - 50);
    let (view, got) = keep_with(&r.sites(), &kept(), s, now, Some(&l))
        .await
        .unwrap();
    (got, view)
}

fn waits(issue: u64) -> Waiting {
    Waiting {
        issue,
        epic: None,
        refused: 0,
    }
}

fn left(issue: u64, why: Why) -> Left {
    Left { issue, why }
}

fn told(tickets: &[u64], left: Vec<Left>) -> Refilled {
    Refilled {
        release: String::new(),
        tickets: tickets.to_vec(),
        left,
        stuck: None,
    }
}

/// What was told, without the release's name, which has a word of chance.
fn unnamed(got: Option<Refilled>) -> Option<Refilled> {
    got.map(|g| {
        assert!(g.release.starts_with("0.11"), "{g:?}");
        Refilled {
            release: String::new(),
            ..g
        }
    })
}

/// An outage at the second of three tickets: the next pass places the other two and
/// tells of all three, once, and no later pass moves or tells anything.
#[tokio::test]
async fn a_filling_that_was_cut_off_is_ended_by_the_next_pass() {
    let d = dir("filling-goes-on");
    let s = store(&d);
    let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
    let r = due_a_refill(&s, once).await;
    let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&waiting(&[], 2050))).await;
    assert!(failed.is_err(), "{failed:?}");
    assert_eq!(by_app(&r), [(30, 4)]);
    r.clear();
    let (got, view) = passes(&r, &s, 2200).await;
    assert_eq!(unnamed(got), Some(told(&[30, 31, 32], vec![])));
    assert_eq!(view.left_out, []);
    assert_eq!(by_app(&r), [(31, 4), (32, 4)]);
    r.clear();
    assert_eq!(passes(&r, &s, 2300).await.0, None);
    assert_eq!(by_app(&r), []);
}

/// The first ticket was placed, the pass stopped there and a person took that ticket
/// back: it stays in the backlog, the others go on, and it stays there too when the next
/// release after that is filled, by a program that knows nothing of the first filling.
#[tokio::test]
async fn what_a_person_took_back_is_never_moved_again() {
    let d = dir("filling-taken-back");
    let s = store(&d);
    let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
    let r = due_a_refill(&s, once).await;
    let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&waiting(&[], 2050))).await;
    assert!(failed.is_err(), "{failed:?}");
    place(&r.sites(), key(ALICE), 30, 3).await.unwrap();
    r.clear();
    passes(&r, &s, 2200).await;
    assert_eq!(by_app(&r), [(31, 4), (32, 4)]);
    // 0.11 is out: the backlog is 0.13 now, and milestone 5 the empty next, 0.12.
    r.tags(&["v0.11.0"]);
    s.update_releases("acme-web", |k| {
        k.filling = None;
        Ok(())
    })
    .unwrap();
    keep_with(&r.sites(), &kept(), &s, 3000, None)
        .await
        .unwrap();
    r.clear();
    let l = lineup(&[(30, Some("0.13.0")), (33, Some("0.13.0"))], 3050);
    let (view, got) = keep_with(&r.sites(), &kept(), &s, 3100, Some(&l))
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(33, 5)]);
    let why = Why::TakenBack(ALICE.into());
    assert_eq!(got.unwrap().left, [left(30, why)]);
    let said = "alice took it out of a milestone".to_owned();
    assert_eq!(
        view.left_out,
        [LeftOut {
            issue: 30,
            why: said
        }]
    );
    let stands = public(&view);
    assert_eq!(stands.left_out, [], "it names an account");
}

/// The program ended between the write and the note of it: a ticket that is in the
/// release counts as placed and is not written again, and one that a person took back
/// before the program was there again stays.
#[tokio::test]
async fn a_ticket_placed_with_no_note_of_it_is_not_placed_twice() {
    let d = dir("filling-no-note");
    for back in [false, true] {
        let s = Store::open(&d.path().join(format!("{back}.db"))).unwrap();
        let r = due_a_refill(&s, |f| f).await;
        passes(&r, &s, 2100).await;
        s.update_releases("acme-web", |k| {
            let f = k.filling.as_mut().unwrap();
            f.placed.clear();
            f.waiting = vec![waits(30)];
            Ok(())
        })
        .unwrap();
        if back {
            place(&r.sites(), key(ALICE), 30, 3).await.unwrap();
        }
        r.clear();
        let got = unnamed(passes(&r, &s, 2200).await.0);
        let want = match back {
            false => told(&[30], vec![]),
            true => told(&[], vec![left(30, Why::TakenBack(ALICE.into()))]),
        };
        assert_eq!((got, by_app(&r)), (Some(want), vec![]), "{back}");
    }
}

/// Who took a ticket out of a milestone is what the code host says: a person or nobody
/// keeps it in the backlog, a program does not, and neither does a person who filed it
/// there. The next in line has the place of one that stays.
#[tokio::test]
async fn the_history_says_whether_a_ticket_may_be_taken() {
    let d = dir("filling-history");
    let put = |to: Option<&str>, by: Option<&str>| {
        let to = to.map(tehas_ports::TargetId::new);
        (Happened::Targeted(to), by.map(str::to_owned))
    };
    let bot = Some("other-bot");
    let person = Some(BOB);
    let cases = [
        ("filed", vec![put(Some("3"), person)], None),
        (
            "two events",
            vec![put(None, person), put(Some("3"), person)],
            Some(Why::TakenBack(BOB.into())),
        ),
        (
            "one event",
            vec![put(Some("2"), person), put(Some("3"), person)],
            Some(Why::TakenBack(BOB.into())),
        ),
        (
            "by a program",
            vec![put(Some("2"), person), put(Some("3"), bot)],
            None,
        ),
        (
            "a person, and a program filed it",
            vec![put(None, person), put(Some("3"), bot)],
            Some(Why::TakenBack(BOB.into())),
        ),
        (
            "by nobody",
            vec![put(None, None), put(Some("3"), None)],
            Some(Why::TakenBackByNobody),
        ),
    ];
    for (name, moves, why) in cases {
        let s = Store::open(&d.path().join(format!("{name}.db"))).unwrap();
        let r = rolled_three(&s, 1, 31..33).await;
        r.world
            .clone()
            .with_account("other-bot", AccountKind::Bot, Standing::Write);
        r.ticket_with(30, "issue 30", Some(3), None, |t| {
            moves.iter().fold(t, |t, (what, by)| {
                t.event(what.clone(), by.as_deref(), Some(At::new(500)))
            })
        });
        r.clear();
        let (got, view) = passes(&r, &s, 2100).await;
        let (placed, kept) = match why {
            None => (30, vec![]),
            Some(why) => (31, vec![left(30, why)]),
        };
        assert_eq!(by_app(&r), [(placed, 4)], "{name}");
        assert_eq!(view.left_out.len(), kept.len(), "{name}");
        assert_eq!(unnamed(got), Some(told(&[placed], kept)), "{name}");
    }
}

/// A person moves a ticket after the choice and right before its turn: it stays there.
#[tokio::test]
async fn a_ticket_moved_between_the_choice_and_its_turn_stays() {
    let d = dir("filling-between");
    for to in [2, 4] {
        let s = Store::open(&d.path().join(format!("{to}.db"))).unwrap();
        let r = due_a_refill(&s, |f| f).await;
        let r2 = r.clone();
        r.before("ticket_writes", 2, move || {
            r2.ticket(31, "issue 31", Some(to), None);
        });
        let (got, _) = passes(&r, &s, 2100).await;
        assert_eq!(by_app(&r), [(30, 4), (32, 4)], "{to}");
        // One that they put in the next release themselves is in it.
        let want = match to {
            4 => told(&[30, 31, 32], vec![]),
            _ => told(&[30, 32], vec![left(31, Why::Moved)]),
        };
        assert_eq!(unnamed(got), Some(want), "{to}");
    }
}

/// A ticket that the code host will not move holds up no other, is tried in three passes
/// and is then given up with our word for why, and never with the code host's.
#[tokio::test]
async fn one_ticket_that_cannot_be_placed_holds_up_no_other() {
    let d = dir("filling-refused");
    for (n, (fault, why)) in [
        (Fault::Refused(Refusal::Invalid), Why::Refused),
        (Fault::Forbidden, Why::NotAllowed),
    ]
    .into_iter()
    .enumerate()
    {
        let s = Store::open(&d.path().join(format!("{n}.db"))).unwrap();
        let never = |f: Faulty<FakeSite>| f.on(SET, fault).only(ticket_31());
        let r = due_a_refill(&s, never).await;
        s.update_releases("acme-web", |k| {
            k.carry = vec![14];
            Ok(())
        })
        .unwrap();
        let (got, _) = passes(&r, &s, 2100).await;
        assert_eq!((got, by_app(&r)), (None, vec![(30, 4), (32, 4)]));
        let carried = s.releases("acme-web").unwrap().carry;
        assert_eq!(carried, [0; 0], "the rest of the pass goes on");
        assert_eq!(passes(&r, &s, 2200).await.0, None);
        let (got, view) = passes(&r, &s, 2300).await;
        let want = told(&[30, 32], vec![left(31, why)]);
        assert_eq!(unnamed(got), Some(want));
        assert_eq!(view.left_out.len(), 1);
        let (got, view) = passes(&r, &s, 2400).await;
        assert_eq!(got, None, "told once");
        assert_eq!(
            view.left_out.len(),
            1,
            "the page has it until the next filling"
        );
    }
}

fn ticket_31() -> Item {
    Item::Ticket(TicketKey::Number(NonZeroU64::new(31).unwrap()))
}

/// Industry may move no ticket at all: that is no ticket's fault, so none is given up,
/// people are told once, and once it may the filling goes on.
#[tokio::test]
async fn an_app_that_may_move_nothing_gives_no_ticket_up() {
    let d = dir("filling-stuck");
    let s = store(&d);
    let no_right = |f: Faulty<FakeSite>| f.on(SET, Fault::Forbidden).times(15);
    let r = due_a_refill(&s, no_right).await;
    let mut said = Vec::new();
    for pass in 0..7 {
        said.push(unnamed(passes(&r, &s, 2100 + 100 * pass).await.0));
    }
    let stuck = Refilled {
        stuck: Some(Why::NotAllowed),
        ..told(&[], vec![])
    };
    let done = told(&[30, 31, 32], vec![]);
    let want = [Some(stuck), None, None, None, None, Some(done), None];
    assert_eq!(said, want);
    assert_eq!(by_app(&r), [(30, 4), (31, 4), (32, 4)]);
}

/// A ticket whose history never reads whole is not placed, and the next in line is.
#[tokio::test]
async fn a_ticket_that_does_not_read_is_left_out() {
    let d = dir("filling-unread");
    let s = store(&d);
    let history = Op::Tickets(TicketsOp::History);
    let r = due_a_refill(&s, |f| f.on(history, Fault::Malformed).only(ticket_31())).await;
    let got = unnamed(passes(&r, &s, 2100).await.0);
    assert_eq!(by_app(&r), [(30, 4), (32, 4), (33, 4)]);
    let want = told(&[30, 32, 33], vec![left(31, Why::Unread)]);
    assert_eq!(got, Some(want));
}

/// A ticket that is closed between two passes of a filling is not put in the release.
#[tokio::test]
async fn a_ticket_closed_meanwhile_is_left_out() {
    let d = dir("filling-closed");
    let s = store(&d);
    let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
    let r = due_a_refill(&s, once).await;
    let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&waiting(&[], 2050))).await;
    assert!(failed.is_err(), "{failed:?}");
    r.close(31);
    r.clear();
    let got = unnamed(passes(&r, &s, 2200).await.0);
    let want = told(&[30, 32], vec![left(31, Why::Closed)]);
    assert_eq!((got, by_app(&r)), (Some(want), vec![(32, 4)]));
}

/// More tickets that people took back than one pass reads stand at the head of the
/// backlog: a later pass comes to the first that may be taken, and it is.
#[tokio::test]
async fn many_that_were_taken_back_leave_no_release_empty() {
    let d = dir("filling-many");
    let s = store(&d);
    let r = rolled_three(&s, 1, 170..171).await;
    let mut all: Vec<(u64, Option<&str>)> = Vec::new();
    for n in 130..170 {
        r.ticket_with(n, "taken back", Some(3), None, |t| {
            t.event(Happened::Targeted(None), Some(ALICE), Some(At::new(500)))
        });
        all.push((n, Some("0.12.0")));
    }
    all.push((170, Some("0.12.0")));
    r.clear();
    let mut got = Vec::new();
    for now in [2100, 2200, 2300, 2400] {
        let l = lineup(&all, now - 50);
        let (_, told) = keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        got.extend(told);
    }
    assert_eq!(by_app(&r), [(170, 4)]);
    let [one] = got.as_slice() else {
        panic!("{got:?}")
    };
    assert_eq!((one.tickets.as_slice(), one.left.len()), (&[170][..], 40));
}

/// The queue of an epic #40 in the release `epic` with the parts #41 and #42 in `parts`.
fn an_epic(epic: &str, parts: [&str; 2], read_from: i64) -> Lineup {
    let item = |issue| queue::Item {
        issue,
        ..item(issue)
    };
    let mut l = lineup(&[], read_from);
    let of = queue::Epic {
        epic: 40,
        title: "epic: the board".into(),
        parts: vec![item(41), item(42)],
    };
    l.view.epics.insert(40, of);
    for (n, at) in [(40, epic), (41, parts[0]), (42, parts[1])] {
        l.view.releases.insert(n, v(at));
    }
    l.order.epics.push(40);
    l
}

/// A part that a person took back stays in the backlog while its epic is in the next
/// release, in every pass; one that is there because it was filed there joins its epic.
#[tokio::test]
async fn a_part_that_a_person_took_back_does_not_follow_its_epic() {
    let d = dir("strays-taken-back");
    let s = store(&d);
    let r = three(&s).await;
    r.epic(40, "epic: the board", Some(2), &[41, 42]);
    open_tickets(&r, [41, 42], Some(3));
    place(&r.sites(), key(ALICE), 41, 2).await.unwrap();
    place(&r.sites(), key(ALICE), 41, 3).await.unwrap();
    r.clear();
    for now in [2000, 2400, 2800] {
        let l = an_epic("0.10.0", ["0.11.0", "0.11.0"], now - 50);
        keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        assert_eq!(by_app(&r), [(42, 2)], "{now}");
    }
    assert_eq!(s.releases("acme-web").unwrap().stays.len(), 1);
    // Once she puts it in a release it is a ticket as any other.
    let l = an_epic("0.10.0", ["0.10.0", "0.10.0"], 3150);
    keep_with(&r.sites(), &kept(), &s, 3200, Some(&l))
        .await
        .unwrap();
    assert_eq!(s.releases("acme-web").unwrap().stays.len(), 0);
}

/// The harm: an outage cut the filling behind the epic and its first part, a person took the
/// epic back, and the next pass went on with its parts. None goes in behind her, the one
/// that is in goes back to its epic, and the note names none of them as placed.
#[tokio::test]
async fn the_parts_of_an_epic_that_a_person_took_back_halfway_stay_with_it() {
    let d = dir("filling-epic-back");
    // The epic alone, and whole as Obeya moves it.
    for back in [vec![40u64], vec![40, 41, 42]] {
        let s = Store::open(&d.path().join(format!("{}.db", back.len()))).unwrap();
        let cut = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(2).times(1);
        let r = due_a_refill(&s, cut).await;
        r.epic(40, "epic: the board", Some(3), &[41, 42]);
        open_tickets(&r, [41, 42], Some(3));
        r.clear();
        let l = an_epic("0.12.0", ["0.12.0", "0.12.0"], 2050);
        let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l)).await;
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(by_app(&r), [(40, 4), (41, 4)]);
        for n in &back {
            place(&r.sites(), key(ALICE), *n, 3).await.unwrap();
        }
        r.clear();
        let mut at = std::collections::BTreeMap::from([
            (41u64, if back.len() == 1 { 4 } else { 3 }),
            (42, 3),
        ]);
        let (mut wrote, mut got) = (Vec::new(), Vec::new());
        for now in [2200, 2300, 2400] {
            let part = |n: u64| if at[&n] == 4 { "0.11.0" } else { "0.12.0" };
            let l = an_epic("0.12.0", [part(41), part(42)], now - 50);
            let (_, told) = keep_with(&r.sites(), &kept(), &s, now, Some(&l))
                .await
                .unwrap();
            got.extend(unnamed(told));
            at.extend(by_app(&r));
            wrote.extend(by_app(&r));
            r.clear();
        }
        let home = if back.len() == 1 {
            vec![(41, 3)]
        } else {
            vec![]
        };
        assert_eq!(wrote, home, "{back:?}");
        assert_eq!(got, [told(&[], vec![left(40, Why::EpicOut)])], "{back:?}");
    }
}

/// The harm: a plan is applied while a pass is under way whose sync read the queue before
/// it, and that pass forgets it: the tickets count as taken back by a person for good.
#[tokio::test]
async fn a_sync_older_than_a_plan_does_not_forget_it() {
    let d = dir("filling-plan-older-sync");
    let s = store(&d);
    let r = three(&s).await;
    open_tickets(&r, [30], Some(3));
    place(&r.sites(), key(ALICE), 30, 2).await.unwrap();
    let event = place_planned(&r.sites(), key(ALICE), 30, 3).await.unwrap();
    s.update_releases("acme-web", |k| {
        let planned = Planned {
            out_of: 2,
            event: event.clone().expect("the event of the plan's move"),
            kept_at: 1990,
        };
        k.planned.insert(30, planned);
        Ok(())
    })
    .unwrap();
    // A sync of the same second can have begun before it.
    for (read_from, now, stands) in [(1950, 2000, true), (1990, 2100, true), (1991, 2200, false)] {
        let l = lineup(&[(30, Some("0.10.0"))], read_from);
        keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        let kept = s.releases("acme-web").unwrap().planned;
        assert_eq!(kept.contains_key(&30), stands, "{read_from}: {kept:?}");
    }
}

/// Strays that the code host refuses for good have not every place of each pass: more of
/// them than there are places keep no other ticket out of the backlog.
#[tokio::test]
async fn strays_that_are_refused_let_the_others_go_first() {
    let d = dir("strays-refused-many");
    let s = store(&d);
    let refused: Vec<u64> = (100..).take(queue::WRITES_PER_PASS + 5).collect();
    let r = due_a_refill(&s, |f| {
        refused.iter().fold(f, |f, n| {
            let one = Item::Ticket(TicketKey::Number(NonZeroU64::new(*n).unwrap()));
            f.on(SET, Fault::Refused(Refusal::Invalid)).only(one)
        })
    })
    .await;
    open_tickets(&r, refused.iter().copied().chain([200]), None);
    r.clear();
    let loose: Vec<(u64, Option<&str>)> = refused
        .iter()
        .map(|n| (*n, None))
        .chain([(200, None)])
        .collect();
    for (now, went) in [(2100, false), (2500, true), (2900, true)] {
        let l = lineup(&loose, now - 50);
        keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        assert_eq!(by_app(&r).contains(&(200, 3)), went, "{now}");
    }
    let kept = s.releases("acme-web").unwrap().refused_strays;
    assert_eq!(
        kept.keys().copied().collect::<Vec<_>>(),
        refused,
        "each was tried"
    );
    // The one that was tried longest ago has the next turn, so none is left at the first.
    assert_eq!(kept.values().min(), Some(&2500), "{kept:?}");
}

/// Parts that a person took back have none of the few places for strays that a pass has:
/// more of them than there are places keep no other ticket out of the backlog.
#[tokio::test]
async fn parts_that_stay_take_no_place_from_other_strays() {
    let d = dir("strays-starved");
    let s = store(&d);
    let r = three(&s).await;
    let parts: Vec<u64> = (41..).take(queue::WRITES_PER_PASS + 5).collect();
    r.epic(40, "epic: the board", Some(2), &parts);
    open_tickets(&r, parts.iter().copied(), Some(3));
    for n in &parts {
        place(&r.sites(), key(ALICE), *n, 2).await.unwrap();
        place(&r.sites(), key(ALICE), *n, 3).await.unwrap();
    }
    open_tickets(&r, [200], None);
    r.clear();
    for now in [2000, 2400, 2800] {
        let mut l = lineup(&[(200, None)], now - 50);
        let of = queue::Epic {
            epic: 40,
            title: "epic: the board".into(),
            parts: parts.iter().map(|n| item(*n)).collect(),
        };
        l.view.epics.insert(40, of);
        l.view.releases.insert(40, v("0.10.0"));
        for n in &parts {
            l.view.releases.insert(*n, v("0.11.0"));
        }
        l.order.epics.push(40);
        keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
    }
    assert_eq!(by_app(&r), [(200, 3)]);
    assert_eq!(s.releases("acme-web").unwrap().stays.len(), parts.len());
}

/// An epic that is given up has its parts stay with it: they go where it is.
#[tokio::test]
async fn the_parts_of_an_epic_that_is_given_up_stay_with_it() {
    let d = dir("filling-epic-refused");
    let s = store(&d);
    let epic = Item::Ticket(TicketKey::Number(NonZeroU64::new(40).unwrap()));
    let r = due_a_refill(&s, |f| {
        f.on(SET, Fault::Refused(Refusal::Invalid))
            .only(epic.clone())
    })
    .await;
    r.epic(40, "epic: the board", Some(3), &[41, 42]);
    open_tickets(&r, [41, 42], Some(3));
    r.clear();
    let mut got = Vec::new();
    for now in [2100, 2500, 2900, 3300, 3700] {
        let l = an_epic("0.12.0", ["0.12.0", "0.12.0"], now - 50);
        let (_, told) = keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        got.extend(unnamed(told));
    }
    assert_eq!(by_app(&r), []);
    assert_eq!(got, [told(&[], vec![left(40, Why::Refused)])]);
}

/// A part that the code host never moves ends no pass, neither as a part of the filling
/// nor as a stray behind it. While it waits in the filling a pass tries it once,
/// for it is no stray as well.
#[tokio::test]
async fn a_part_refused_for_good_ends_no_pass() {
    let d = dir("strays-refused");
    let s = store(&d);
    let part = Item::Ticket(TicketKey::Number(NonZeroU64::new(41).unwrap()));
    let (r, site) = due_a_refill_on(&s, |f| {
        f.on(SET, Fault::Refused(Refusal::Invalid))
            .only(part.clone())
    })
    .await;
    r.epic(40, "epic: the board", Some(3), &[41, 42]);
    open_tickets(&r, [41, 42], Some(3));
    r.clear();
    let tries = || {
        let asked = site.asked();
        let of_it = |c: &&tehas_ports::fake::Call| c.op == SET && c.item == Some(part.clone());
        asked.iter().filter(of_it).count()
    };
    let (mut got, mut seen) = (Vec::new(), Vec::new());
    for now in [2100, 2500, 2900, 3300, 3700] {
        let l = match now {
            2100 => an_epic("0.12.0", ["0.12.0", "0.12.0"], now - 50),
            _ => an_epic("0.11.0", ["0.12.0", "0.11.0"], now - 50),
        };
        let (_, told) = keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        got.extend(unnamed(told));
        seen.push(tries());
    }
    assert_eq!(by_app(&r), [(40, 4), (42, 4)]);
    assert_eq!(got, [told(&[42], vec![left(41, Why::Refused)])]);
    // The third pass gives it up, so it is a stray from that very pass on.
    assert_eq!(seen, [1, 2, 4, 5, 6]);
}

/// What an applied plan moved back is out of the release that was planned, and free for
/// the one after it. The code host's clock stands twenty minutes behind ours here. Taken back by hand after that, it stays for good.
#[tokio::test]
async fn a_plan_keeps_a_ticket_out_of_its_own_release_alone() {
    let d = dir("filling-planned");
    for by_hand in [false, true] {
        let s = Store::open(&d.path().join(format!("{by_hand}.db"))).unwrap();
        let r = due_a_refill(&s, |f| f).await;
        place(&r.sites(), key(ALICE), 30, 4).await.unwrap();
        let event = place_planned(&r.sites(), key(ALICE), 30, 3).await.unwrap();
        let planned = |out_of| Planned {
            out_of,
            event: event.clone().expect("the event of the plan's move"),
            kept_at: 2000,
        };
        if by_hand {
            // In the same second, as the world's clock stands still.
            place(&r.sites(), key(ALICE), 30, 4).await.unwrap();
            place(&r.sites(), key(ALICE), 30, 3).await.unwrap();
        }
        r.clear();
        for (out_of, free) in [(4, false), (2, true)] {
            s.update_releases("acme-web", |k| {
                k.refilled = Some("0.9.0".into());
                (k.filling, k.slots_at) = (None, None);
                k.stays.clear();
                k.planned.insert(30, planned(out_of));
                Ok(())
            })
            .unwrap();
            let (got, view) = passes(&r, &s, 2100).await;
            let name = format!("{by_hand} {out_of}");
            let first = got.unwrap().tickets.first().copied();
            assert_eq!(first == Some(30), free && !by_hand, "{name}");
            let why = view.left_out.first().map(|l| l.why.as_str());
            let want = match (by_hand, free) {
                (true, _) => Some("alice took it out of a milestone"),
                (_, true) => None,
                _ => Some("the release plan that alice applied moved it to the backlog"),
            };
            assert_eq!(why, want, "{name}");
            for n in [31, 32, 33] {
                r.ticket(n, "back again", Some(3), None);
            }
        }
    }
}

/// The milestones kept by hand halfway through a filling: it is dropped, and nothing goes
/// on when industry keeps them again.
#[tokio::test]
async fn a_filling_ends_where_a_person_keeps_the_milestones() {
    let d = dir("filling-by-hand");
    let s = store(&d);
    let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
    let r = due_a_refill(&s, once).await;
    let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&waiting(&[], 2050))).await;
    assert!(failed.is_err(), "{failed:?}");
    r.clear();
    keep_with(&r.sites(), &by_hand(), &s, 2200, None)
        .await
        .unwrap();
    assert_eq!(passes(&r, &s, 2300).await.0, None);
    assert_eq!(by_app(&r), []);
}

/// An epic is placed before its parts, and they stay where they are while it cannot be.
#[tokio::test]
async fn the_parts_of_an_epic_wait_for_it() {
    let d = dir("filling-epic");
    let s = store(&d);
    let refused = Fault::Refused(Refusal::Invalid);
    let once = |f: Faulty<FakeSite>| f.on(SET, refused).times(1);
    let r = due_a_refill(&s, once).await;
    r.epic(40, "epic: the board", Some(3), &[41, 42]);
    open_tickets(&r, [41, 42], Some(3));
    let l = an_epic("0.12.0", ["0.12.0", "0.12.0"], 2050);
    r.clear();
    let mut told_of = Vec::new();
    for now in [2100, 2200] {
        let (_, got) = keep_with(&r.sites(), &kept(), &s, now, Some(&l))
            .await
            .unwrap();
        told_of.push((by_app(&r), unnamed(got)));
    }
    let all = vec![(40, 4), (41, 4), (42, 4)];
    let want = [(vec![], None), (all, Some(told(&[41, 42], vec![])))];
    assert_eq!(told_of, want);
}

/// How many calls of `op` go before those of the filling: the first of them that may
/// fail with [`due_a_refill`] done.
async fn calls_before(d: &TestDir, op: TicketsOp) -> u32 {
    for n in 0..64 {
        let s = Store::open(&d.path().join(format!("before-{op:?}-{n}.db"))).unwrap();
        let seen = Arc::new(AtomicU32::new(0));
        let count = Arc::clone(&seen);
        due_a_refill(&s, |f| {
            let count = Arc::clone(&count);
            f.when(Op::Tickets(op), n + 1, move |_| {
                count.fetch_add(1, Ordering::Relaxed);
            })
        })
        .await;
        if seen.load(Ordering::Relaxed) == 0 {
            return n;
        }
    }
    panic!("{op:?} is called more than 64 times");
}

/// Each call that a filling makes fails once, one after the other, a write with and
/// without its effect: whichever it was, the passes behind it place each ticket once and
/// tell of all three once.
#[tokio::test]
async fn whichever_call_fails_each_ticket_is_placed_and_told_once() {
    let d = dir("filling-each-call");
    let ops = [
        TicketsOp::Targets,
        TicketsOp::History,
        TicketsOp::Several,
        TicketsOp::SetTarget,
    ];
    let mut failed = 0;
    for op in ops {
        // What the two passes of [`due_a_refill`] call before the filling is due.
        let made = calls_before(&d, op).await;
        for fault in [
            Fault::Unreachable,
            Fault::Server { applied: true },
            Fault::Server { applied: false },
        ] {
            let mut in_op = 0;
            for nth in 0..24 {
                let name = format!("{op:?} {nth} {fault:?}");
                let s = Store::open(&d.path().join(format!("{failed}-{nth}.db"))).unwrap();
                let one =
                    |f: Faulty<FakeSite>| f.on(Op::Tickets(op), fault).after(made + nth).times(1);
                let r = due_a_refill(&s, one).await;
                let (mut told_of, mut errors) = (Vec::new(), 0);
                for now in [2100, 2200, 2300, 2400] {
                    let l = waiting(&[], now - 50);
                    match keep_with(&r.sites(), &kept(), &s, now, Some(&l)).await {
                        Ok((_, got)) => told_of.extend(unnamed(got)),
                        Err(_) => errors += 1,
                    }
                }
                in_op += errors;
                assert!(errors <= 1, "{name}");
                assert_eq!(told_of, [told(&[30, 31, 32], vec![])], "{name}");
                assert_eq!(by_app(&r), [(30, 4), (31, 4), (32, 4)], "{name}");
            }
            assert!(in_op > 2, "{op:?} {fault:?}: {in_op} calls failed");
            failed += in_op;
        }
    }
}

/// The next release was let out before the filling came to its end: what is left stays in
/// the backlog, and is told of.
#[tokio::test]
async fn a_filling_of_a_release_that_is_out_ends() {
    let d = dir("filling-late");
    let s = store(&d);
    let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
    let r = due_a_refill(&s, once).await;
    let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&waiting(&[], 2050))).await;
    assert!(failed.is_err(), "{failed:?}");
    r.tags(&["v0.11.0"]);
    r.clear();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 3000, None)
        .await
        .unwrap();
    let late = |n| left(n, Why::Late);
    let want = told(&[30], vec![late(31), late(32)]);
    assert_eq!((unnamed(got), by_app(&r)), (Some(want), vec![]));
}

/// The record of a version before the filling had one reads, and is written without it
/// where there is none.
#[test]
fn a_store_without_a_filling_reads_as_before() {
    let before = r#"{"since":1,"read_from":2,"pending":null,"done":[],"refilled":"0.10.0"}"#;
    let read: Releases = serde_json::from_str(before).unwrap();
    assert_eq!(read.filling, None);
    assert_eq!(serde_json::to_string(&read).unwrap(), before);
}

/// A ticket that a refill did not come to, since the pass failed halfway, and
/// that a person then put in another release, stays there.
#[tokio::test]
async fn after_a_refill_that_failed_what_a_person_moved_stays() {
    let d = dir("refill-between");
    for fresh in [false, true] {
        let s = Store::open(&d.path().join(format!("{fresh}.db"))).unwrap();
        let once = |f: Faulty<FakeSite>| f.on(SET, Fault::Unreachable).after(1).times(1);
        let r = due_a_refill(&s, once).await;
        let old = waiting(&[], 2050);
        let failed = keep_with(&r.sites(), &kept(), &s, 2100, Some(&old)).await;
        assert!(failed.is_err(), "{failed:?}");
        place(&r.sites(), key(ALICE), 31, 2).await.unwrap();
        r.clear();
        let mut l = waiting(&[30], 2150);
        l.view.releases.insert(31, v("0.10.0"));
        let l = if fresh { l } else { old };
        keep_with(&r.sites(), &kept(), &s, 2200, Some(&l))
            .await
            .unwrap();
        assert_eq!(by_app(&r), [(32, 4)], "{fresh}");
    }
}

/// An epic with no ticket of its own to tell of is placed without a word.
#[tokio::test]
async fn a_refill_of_an_epic_alone_is_not_told() {
    let d = dir("refill-epic");
    let s = store(&d);
    let r = rolled_three(&s, 1, 0..0).await;
    r.epic(40, "epic: the board", Some(3), &[]);
    let mut l = lineup(&[], 2050);
    let epic = queue::Epic {
        epic: 40,
        title: "epic: the board".into(),
        parts: vec![],
    };
    l.view.epics.insert(40, epic);
    l.view.releases.insert(40, v("0.12.0"));
    l.order.epics.push(40);
    r.clear();
    let (_, got) = keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
        .await
        .unwrap();
    assert_eq!((got, by_app(&r)), (None, vec![(40, 4)]));
}

/// The refill goes by where a person put a ticket that the queue read in no
/// release: one put in the backlog is not taken from it, and one put in the
/// next release, while the pass runs, keeps it from being filled.
#[tokio::test]
async fn the_refill_sees_where_a_person_put_a_stray() {
    let d = dir("refill-stray");
    for (to, refill) in [(3, vec![(30, 4), (31, 4)]), (4, vec![])] {
        let s = Store::open(&d.path().join(format!("{to}.db"))).unwrap();
        let r = rolled_three(&s, 2, 30..33).await;
        open_tickets(&r, [5], None);
        r.clear();
        let r2 = r.clone();
        r.before("ticket_writes", 1, move || {
            r2.ticket(5, "issue 5", Some(to), None);
        });
        let backlog = Some("0.12.0");
        let l = lineup(
            &[(5, None), (30, backlog), (31, backlog), (32, backlog)],
            2050,
        );
        keep_with(&r.sites(), &kept(), &s, 2100, Some(&l))
            .await
            .unwrap();
        assert_eq!(by_app(&r), refill, "{to}");
    }
}

#[tokio::test]
async fn a_pass_places_a_few_strays_and_the_next_read_the_rest() {
    let d = dir("obeya-strays-budget");
    let s = store(&d);
    let r = three(&s).await;
    open_tickets(&r, 100..150, None);
    let loose: Vec<(u64, Option<&str>)> = (100..150).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    keep_with(&r.sites(), &kept(), &s, 2000, Some(&l))
        .await
        .unwrap();
    let first: Vec<u64> = (100..100 + queue::WRITES_PER_PASS as u64).collect();
    assert_eq!(placed(&r), first);
    // The same read again places nothing: it did not see those writes.
    r.clear();
    keep_with(&r.sites(), &kept(), &s, 2300, Some(&l))
        .await
        .unwrap();
    assert!(placed(&r).is_empty(), "{:?}", r.wrote());
    // A sync after them reads them in the backlog, and the next few go.
    let mut fresh = lineup(&loose, 2100);
    for n in &first {
        fresh.view.releases.insert(*n, v("0.11.0"));
    }
    keep_with(&r.sites(), &kept(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&r), (120..140).collect::<Vec<u64>>());
}

#[tokio::test]
async fn a_spent_budget_ends_the_pass_and_the_next_waits_for_a_fresh_read() {
    let d = dir("obeya-strays-limit");
    let s = store(&d);
    // The fourth target write meets a spent budget, once.
    let world = tehas_ports::fake::World::new();
    let r = Repo::of(world, |w| {
        Arc::new(
            Faulty::new(FakeSite::new(w))
                .on(
                    Op::Tickets(tehas_ports::fake::TicketsOp::SetTarget),
                    Fault::Spent {
                        pool: Pool::Writes,
                        until: At::new(4_000_000_000),
                    },
                )
                .after(3)
                .times(1),
        )
    });
    r.world.set_now(At::new(900));
    r.tags(&["v0.9.0"]);
    keep_with(&r.sites(), &kept(), &s, 1000, None)
        .await
        .unwrap();
    r.clear();
    open_tickets(&r, 100..110, None);
    let loose: Vec<(u64, Option<&str>)> = (100..110).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    let got = keep_with(&r.sites(), &kept(), &s, 2000, Some(&l)).await;
    assert!(matches!(&got, Err(w) if queue::is_spent(w)), "{got:?}");
    assert_eq!(placed(&r), [100, 101, 102]);
    // The next pass on the same read writes nothing, so it does not knock
    // on the budget again; a fresh read places the rest.
    r.clear();
    keep_with(&r.sites(), &kept(), &s, 2300, Some(&l))
        .await
        .unwrap();
    assert!(placed(&r).is_empty(), "{:?}", r.wrote());
    let mut fresh = lineup(&loose, 2100);
    for n in 100..103 {
        fresh.view.releases.insert(n, v("0.11.0"));
    }
    keep_with(&r.sites(), &kept(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&r), (103..110).collect::<Vec<u64>>());
}

// --- The gate: whether a prepared bump may be merged, pure -----------------

fn bump_read(merge: Mergeable, checks: Option<Overall>) -> BumpRead {
    let (mergeable, state) = bump_words(merge, checks);
    BumpRead {
        number: 100,
        open: true,
        head: Some("head-100".into()),
        mergeable,
        mergeable_state: Some(state.into()),
        merge,
        checks,
    }
}

fn clean() -> BumpRead {
    bump_read(Mergeable::Yes, Some(Overall::Pass))
}

#[test]
fn a_bump_is_merged_only_when_mergeable_and_checked_at_the_head_it_was_prepared_with() {
    let at = Some("head-100");
    assert_eq!(merge_gate(&clean(), at), Ok(()));
    // No checks at all: nothing to wait on.
    assert_eq!(
        merge_gate(&bump_read(Mergeable::Yes, Some(Overall::None)), at),
        Ok(())
    );
    const CHECKS: &str = "The checks of the version bump have not passed yet.";
    const UNKNOWN: &str = "Whether the version bump can be merged is not known yet.";
    for (merge, checks, why) in [
        // 1.x's `unstable`: mergeable, its checks not passed.
        (Mergeable::Yes, Some(Overall::Fail), CHECKS),
        (Mergeable::Yes, Some(Overall::Pending), CHECKS),
        (Mergeable::Yes, Some(Overall::Unknown), CHECKS),
        // Checks that did not read refuse, fail closed.
        (Mergeable::Yes, None, UNKNOWN),
        (
            Mergeable::No(NotMergeable::ChecksFailing),
            Some(Overall::Pass),
            CHECKS,
        ),
        (
            Mergeable::No(NotMergeable::Blocked),
            Some(Overall::Pass),
            "The version bump waits on a check or a review it needs.",
        ),
        (
            Mergeable::No(NotMergeable::ReviewWanted),
            Some(Overall::Pass),
            "The version bump waits on a check or a review it needs.",
        ),
        (
            Mergeable::No(NotMergeable::Behind),
            Some(Overall::Pass),
            "The version bump is behind the main branch.",
        ),
        (
            Mergeable::No(NotMergeable::Conflict),
            Some(Overall::Pass),
            "The version bump has conflicts to resolve.",
        ),
        (
            Mergeable::No(NotMergeable::Draft),
            Some(Overall::Pass),
            "The version bump is a draft.",
        ),
        (
            Mergeable::No(NotMergeable::Unknown),
            Some(Overall::Pass),
            UNKNOWN,
        ),
        (Mergeable::Unknown, Some(Overall::Pass), UNKNOWN),
    ] {
        assert_eq!(
            merge_gate(&bump_read(merge, checks), at),
            Err(why),
            "{merge:?} {checks:?}"
        );
    }
    assert_eq!(
        merge_gate(&clean(), Some("before")),
        Err("The version bump has changed since it was prepared.")
    );
    let closed = BumpRead {
        open: false,
        ..clean()
    };
    assert_eq!(merge_gate(&closed, at), Err("The version bump is closed."));
    let headless = BumpRead {
        head: None,
        ..clean()
    };
    assert_eq!(merge_gate(&headless, at), Err(UNKNOWN));
}

/// The page's `mergeable` and `mergeable_state` (ruling 5 of slice 19):
/// 1.x's words, our own now, one for each state the gate reads.
#[test]
fn the_page_reads_a_bump_in_1_x_words() {
    for (merge, checks, words) in [
        (Mergeable::Yes, Some(Overall::Pass), (Some(true), "clean")),
        (Mergeable::Yes, Some(Overall::None), (Some(true), "clean")),
        (
            Mergeable::Yes,
            Some(Overall::Fail),
            (Some(true), "unstable"),
        ),
        (
            Mergeable::Yes,
            Some(Overall::Pending),
            (Some(true), "unstable"),
        ),
        (
            Mergeable::Yes,
            Some(Overall::Unknown),
            (Some(true), "unstable"),
        ),
        (Mergeable::Yes, None, (Some(true), "unknown")),
        (
            Mergeable::No(NotMergeable::Conflict),
            None,
            (Some(false), "dirty"),
        ),
        (
            Mergeable::No(NotMergeable::Behind),
            None,
            (Some(true), "behind"),
        ),
        (
            Mergeable::No(NotMergeable::Draft),
            None,
            (Some(true), "draft"),
        ),
        (
            Mergeable::No(NotMergeable::Blocked),
            None,
            (Some(true), "blocked"),
        ),
        (
            Mergeable::No(NotMergeable::ReviewWanted),
            None,
            (Some(true), "blocked"),
        ),
        (
            Mergeable::No(NotMergeable::ChecksFailing),
            None,
            (Some(true), "unstable"),
        ),
        (
            Mergeable::No(NotMergeable::Unknown),
            None,
            (None, "unknown"),
        ),
        (Mergeable::Unknown, Some(Overall::Pass), (None, "unknown")),
    ] {
        assert_eq!(bump_words(merge, checks), words, "{merge:?} {checks:?}");
        let b = bump_read(merge, checks);
        let json = serde_json::to_value(&b).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "number": 100, "open": true, "head": "head-100",
                "mergeable": words.0, "mergeable_state": words.1,
            }),
            "the view's keys are 1.x's"
        );
    }
}

/// The offers for a factory with release settings or none, rolling off,
/// and `pending` in the store.
fn offers(v: &View, release: bool, pending: Option<&Pending>) -> Offers {
    let kept = Releases {
        pending: pending.cloned(),
        ..Releases::default()
    };
    workshop_sync::milestones::offers(v, release.then_some(settings::Roll::Off), &kept)
}

/// What the page reads for the project at 0.9.2: a patch of 0.9 and the
/// minor 0.10 offered.
fn offered_view() -> View {
    let (all, tags, epics) = read();
    view(&setup(true), &all, &tags, &epics, Vec::new(), None)
}

#[test]
fn a_release_can_be_prepared_exactly_when_the_page_offers_its_button() {
    let v = offered_view();
    assert_eq!(v.buttons.minor.as_deref(), Some("0.10.0"));
    let o = offers(&v, true, None);
    assert_eq!(o.minor.version.as_deref(), Some("0.10.0"));
    assert_eq!(o.minor.state, Stage::None);
    assert!(o.minor.prepare.can && o.minor.prepare.why.is_none());
    assert_eq!(
        o.minor.release.why.as_deref(),
        Some("Prepare the release first.")
    );
    assert_eq!(o.patch.version.as_deref(), Some("0.9.3"));
    assert!(o.patch.prepare.can);

    let mut open = v.clone();
    open.next.as_mut().unwrap().open_issues = 1;
    let o = offers(&open, true, None);
    assert!(!o.minor.prepare.can);
    assert_eq!(
        o.minor.prepare.why.as_deref(),
        Some("1 ticket in 0.10 is still open.")
    );
    open.next.as_mut().unwrap().open_issues = 3;
    let o = offers(&open, true, None);
    assert_eq!(
        o.minor.prepare.why.as_deref(),
        Some("3 tickets in 0.10 are still open.")
    );

    let (all, tags, epics) = read();
    let none = view(&setup(false), &all, &tags, &epics, Vec::new(), None);
    let o = offers(&none, false, None);
    assert_eq!(o.minor.version.as_deref(), Some("0.10.0"));
    assert_eq!(
        o.minor.prepare.why.as_deref(),
        Some("This factory has no release setting.")
    );
    assert_eq!(
        o.patch.prepare.why.as_deref(),
        Some("This factory has no release setting.")
    );

    let hand = View {
        hand: true,
        buttons: Buttons::default(),
        ..v.clone()
    };
    let o = offers(&hand, true, None);
    assert_eq!(
        o.minor.prepare.why.as_deref(),
        Some("The milestones are kept by hand.")
    );
    let own = View {
        own_releases: true,
        buttons: Buttons::default(),
        ..v.clone()
    };
    let o = offers(&own, true, None);
    assert_eq!(
        o.patch.prepare.why.as_deref(),
        Some("The project makes its own releases.")
    );

    let untagged = View {
        latest: None,
        current: None,
        buttons: Buttons {
            patch: None,
            ..v.buttons.clone()
        },
        ..v.clone()
    };
    let o = offers(&untagged, true, None);
    assert_eq!(o.patch.version, None);
    assert_eq!(
        o.patch.prepare.why.as_deref(),
        Some("There is no release yet. The first one is the next release.")
    );
}

fn pending(kind: Kind) -> Pending {
    Pending {
        version: "0.10.0".into(),
        kind,
        pull: 100,
        pressed_by: "alice".into(),
        pressed_at: 1,
        holds: vec![50],
        head: Some("head-100".into()),
        url: Some("https://github.com/acme/acme-web/pull/100".into()),
        changes: vec![Held {
            issue: 50,
            title: "In the next".into(),
            kind: Sort::Chore,
        }],
        auto: false,
    }
}

#[test]
fn a_prepared_release_waits_for_its_bump_and_blocks_the_other() {
    let p = pending(Kind::Minor);
    // Pressed since the pass: the store has it, the view not yet.
    let o = offers(&offered_view(), true, Some(&p));
    assert_eq!(o.minor.state, Stage::Prepared);
    assert_eq!(
        o.minor.prepare.why.as_deref(),
        Some("A version bump waits to be released.")
    );
    assert_eq!(
        o.minor.release.why.as_deref(),
        Some("Whether the version bump can be merged is not known yet.")
    );
    assert_eq!(o.minor.pull.as_ref().map(|p| p.number), Some(100));
    assert_eq!(o.minor.changes, p.changes);
    assert_eq!(o.minor.notes, None);
    assert_eq!(o.patch.state, Stage::None);
    assert!(o.patch.changes.is_empty());
    assert_eq!(
        o.patch.prepare.why.as_deref(),
        Some("A version bump waits to be released.")
    );
    assert_eq!(
        o.patch.release.why.as_deref(),
        Some("Another version bump waits to be released.")
    );

    let mut read = offered_view();
    read.pending = Some(p.clone());
    read.bump = Some(clean());
    let o = offers(&read, true, Some(&p));
    assert!(o.minor.release.can, "{:?}", o.minor.release);
    read.bump = Some(bump_read(Mergeable::Yes, Some(Overall::Fail)));
    let o = offers(&read, true, Some(&p));
    assert_eq!(
        o.minor.release.why.as_deref(),
        Some("The checks of the version bump have not passed yet.")
    );
    // The bump read is of another pull request: not this one's.
    read.bump = Some(BumpRead {
        number: 99,
        ..clean()
    });
    assert!(!offers(&read, true, Some(&p)).minor.release.can);
}

#[test]
fn a_change_is_sorted_by_its_type_or_else_its_title() {
    assert_eq!(sort_of(Some("Bug"), "x"), Sort::Bug);
    assert_eq!(sort_of(Some("Task"), "feat: x"), Sort::Chore);
    assert_eq!(sort_of(Some("Feature"), "x"), Sort::Feature);
    assert_eq!(sort_of(Some("Question"), "x"), Sort::Other);
    assert_eq!(sort_of(None, "fix: a crash"), Sort::Bug);
    assert_eq!(sort_of(None, "feat(ui): dark mode"), Sort::Feature);
    assert_eq!(sort_of(None, "Tidy the docs"), Sort::Chore);
}

// --- Prepare, then release: the bump's two presses --------------------------

#[tokio::test]
async fn prepare_then_release_merges_the_bump_as_the_person_and_the_pass_tags_it() {
    let d = dir("two-steps");
    let s = store(&d);
    let r = project();
    let refused = released(&r, &setup(true), &s, Kind::Minor).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict("Prepare the release first.".into()))
    );
    let pressed_minor = pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    let p = pressed_minor.pending.unwrap();
    let no = pull(&r);
    assert_eq!(
        (p.pull, p.head.as_deref()),
        (no, Some(r.head_of(no).as_str()))
    );
    assert_eq!(
        p.changes,
        vec![Held {
            issue: 50,
            title: "In the next".into(),
            kind: Sort::Chore,
        }]
    );
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
    let refused = released(&r, &setup(true), &s, Kind::Patch).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict(
            "Another version bump waits to be released.".into()
        ))
    );

    // The pass reads the bump for the gate: no checks, so nothing to wait
    // on.
    let shown = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert_eq!(shown.bump.as_ref().map(|b| b.number), Some(no));
    assert_eq!(
        shown
            .bump
            .as_ref()
            .and_then(|b| b.mergeable_state.as_deref()),
        Some("clean")
    );
    assert!(
        offers(&shown, true, shown.pending.as_ref())
            .minor
            .release
            .can
    );
    let done = released(&r, &setup(true), &s, Kind::Minor).await.unwrap();
    assert_eq!((done.version.as_str(), done.pull), ("0.10.0", no));
    let head = r.head_of(no);
    assert!(r.wrote().contains(&Wrote::Merged {
        who: ALICE.into(),
        number: no,
        head,
    }));
    let sha = r.merge_commit(no);
    keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
    assert!(r.wrote().contains(&Wrote::Tagged {
        tag: "v0.10.0".into(),
        sha,
    }));
    let kept = s.releases("acme-web").unwrap();
    assert!(kept.pending.is_none());
    let last = kept.done.last().unwrap();
    assert_eq!(
        (last.pressed_by.as_str(), last.merged_by.as_deref()),
        ("alice", Some("alice"))
    );
}

#[tokio::test]
async fn a_bump_pushed_to_since_it_was_prepared_is_refused_by_the_gate() {
    let d = dir("pushed");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    r.push_to("release-v0.10.0");
    let refused = released(&r, &setup(true), &s, Kind::Minor).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict(
            "The version bump has changed since it was prepared.".into()
        ))
    );
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
}

/// A push between the gate's read and the merge: the merge names the head
/// the gate read, so GitHub refuses it as a conflict, said as 1.x said it.
#[tokio::test]
async fn a_head_moved_since_the_gate_is_a_conflict() {
    let d = dir("moved");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    let r2 = r.clone();
    r.before("code_host_writes", 1, move || {
        r2.push_to("release-v0.10.0");
    });
    let refused = released(&r, &setup(true), &s, Kind::Minor).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict(
            "The version bump has changed since it was prepared.".into()
        ))
    );
    assert!(s.releases("acme-web").unwrap().pending.is_some());
}

/// The gate reads the bump's checks itself (ruling 5): pending or failed
/// checks refuse the merge, as 1.x refused an unstable bump.
#[tokio::test]
async fn checks_pending_or_failed_refuse_the_release() {
    let d = dir("checks");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    let head = r.head_of(pull(&r));
    r.check(&head, None);
    let checks = Err(Refused::Conflict(
        "The checks of the version bump have not passed yet.".into(),
    ));
    assert_eq!(released(&r, &setup(true), &s, Kind::Minor).await, checks);
    // The pass reads them for the page too.
    let shown = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert_eq!(
        shown
            .bump
            .as_ref()
            .and_then(|b| b.mergeable_state.as_deref()),
        Some("unstable")
    );
    r.check(&head, Some(Conclusion::Failed));
    assert_eq!(released(&r, &setup(true), &s, Kind::Minor).await, checks);
    r.check(&head, Some(Conclusion::Passed));
    released(&r, &setup(true), &s, Kind::Minor)
        .await
        .expect("merged once the checks pass");
}

/// A branch of the bump's name left by another account, one commit of the
/// bump's title over the default branch's history, is taken over (the
/// adapter's `Takeover::SameShape`); one that is not such a bump, or one
/// an open pull request uses, is refused, and nothing is recorded.
#[tokio::test]
async fn a_same_shape_branch_is_taken_over_and_any_other_refused() {
    let d = dir("takeover");
    let s = store(&d);
    let r = project();
    r.world.push("release-v0.9.3", "release v0.9.3", BOB);
    pressed(&r, &setup(true), &s, &PATCH, 1000)
        .await
        .expect("taken over");
    assert_eq!(r.bumps().len(), 1);

    let held = dir("takeover-refused");
    let s = store(&held);
    let r = project();
    r.world.push("release-v0.9.3", "bob's own work", BOB);
    let got = pressed(&r, &setup(true), &s, &PATCH, 1000).await;
    assert!(
        matches!(&got, Err(Refused::Failed(w)) if w.contains("release-v0.9.3")),
        "{got:?}"
    );
    assert_eq!(s.releases("acme-web").unwrap().pending, None);

    let held = dir("takeover-open");
    let s = store(&held);
    let r = project();
    r.world
        .clone()
        .change(90, "release-v0.9.3", |c| c.title("bob's"));
    let got = pressed(&r, &setup(true), &s, &PATCH, 1000).await;
    assert!(
        matches!(&got, Err(Refused::Failed(w)) if w.contains("open pull request")),
        "{got:?}"
    );
    assert_eq!(s.releases("acme-web").unwrap().pending, None);
}

/// Prepare pressed again while its pull request is open, the store having
/// lost the press: the same pull request, never a second (1.x asked GitHub
/// for a second and was refused).
#[tokio::test]
async fn prepare_pressed_twice_answers_the_open_pull_request() {
    let d = dir("twice");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &PATCH, 1000).await.unwrap();
    let first = pull(&r);
    s.update_releases("acme-web", |k| {
        k.pending = None;
        Ok(())
    })
    .unwrap();
    pressed(&r, &setup(true), &s, &PATCH, 1001).await.unwrap();
    assert_eq!(r.pulls(), vec![first]);
    assert_eq!(s.releases("acme-web").unwrap().pending.unwrap().pull, first);
}

/// The tag already on the merge commit is done; on another commit it is
/// said, and nothing is recorded as released.
#[tokio::test]
async fn a_tag_on_the_same_commit_is_done_and_on_another_is_said() {
    let d = dir("tag-there");
    let s = store(&d);
    let r = project();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    let sha = r.merge(pull(&r));
    r.world
        .clone()
        .tag("v0.10.0", &tehas_ports::CommitId::new(sha).unwrap());
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert_eq!(s.releases("acme-web").unwrap().done.len(), 1);

    let held = dir("tag-elsewhere");
    let s = store(&held);
    let r = project();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    let older = r.world.head("main").unwrap();
    r.merge(pull(&r));
    r.world.clone().tag("v0.10.0", &older);
    let got = keep(&r.sites(), &setup(true), &s, 1100).await;
    assert_eq!(
        got.map(|_| ()),
        Err("the tag v0.10.0 is already on another commit".to_owned())
    );
    assert!(s.releases("acme-web").unwrap().done.is_empty());
}

/// GitHub no longer taking a person's sign-in, on any write of a press,
/// is read from the outcome (`Refused::SignedOut`), never from a text.
#[tokio::test]
async fn a_signed_out_press_is_read_from_the_outcome() {
    use tehas_ports::fake::{CodeHostOp, TicketsOp};
    for (op, what) in [
        (Op::Tickets(TicketsOp::SetTarget), "pull"),
        (Op::Tickets(TicketsOp::EditTarget), "drop"),
        (Op::CodeHost(CodeHostOp::Propose), "prepare"),
        (Op::CodeHost(CodeHostOp::Merge), "release"),
        (Op::Tickets(TicketsOp::SetTarget), "place"),
    ] {
        let d = dir(&format!("signed-out-{what}"));
        let s = store(&d);
        let world = tehas_ports::fake::World::new();
        let r = Repo::of(world, |w| {
            Arc::new(
                Faulty::new(FakeSite::new(w))
                    .on(op, Fault::SignedOut)
                    .by(tehas_ports::Actor::Person(key(ALICE))),
            )
        });
        let base = project_on(&r);
        let at = setup(true);
        let got = match what {
            "pull" => pressed(
                &r,
                &at,
                &s,
                &Press::Pull {
                    epic: 40,
                    into: Target::Next,
                },
                1000,
            )
            .await
            .map(|_| ()),
            "drop" => {
                let titles: Vec<String> = r.milestones().into_iter().map(|m| m.1).collect();
                let backlog = r.title(3).replacen("0.11", "0.12", 1);
                r.edit(3, &TargetEdit::Retitle(backlog));
                r.milestone(4, &named(&titles, "0.11.0"), true);
                pressed(&r, &at, &s, &Press::Drop { milestone: 4 }, 1000)
                    .await
                    .map(|_| ())
            }
            "prepare" => pressed(&r, &at, &s, &RELEASE, 1000).await.map(|_| ()),
            "release" => {
                let p = Pending {
                    version: "0.10.0".into(),
                    kind: Kind::Minor,
                    pull: base,
                    pressed_by: "alice".into(),
                    pressed_at: 1000,
                    holds: vec![50],
                    head: Some(r.head_of(base)),
                    url: None,
                    changes: Vec::new(),
                    auto: false,
                };
                s.update_releases("acme-web", |k| {
                    k.pending = Some(p.clone());
                    Ok(())
                })
                .unwrap();
                released(&r, &at, &s, Kind::Minor).await.map(|_| ())
            }
            _ => place(&r.sites(), key(ALICE), 40, 2).await,
        };
        assert!(matches!(got, Err(Refused::SignedOut(_))), "{what}: {got:?}");
    }
}

/// A press that fails once a part of it is made, or whose write may have
/// been made, is told apart from one that did nothing.
#[tokio::test]
async fn a_press_that_may_have_begun_is_no_failure_of_nothing() {
    use tehas_ports::fake::{CodeHostOp, TicketsOp};
    let set = Op::Tickets(TicketsOp::SetTarget);
    let propose = Op::CodeHost(CodeHostOp::Propose);
    let lost = Fault::TimeoutMaybe { applied: true };
    let site = |w: &tehas_ports::fake::World| Faulty::new(FakeSite::new(w));
    let pull = Press::Pull {
        epic: 40,
        into: Target::Next,
    };
    type Site = Faulty<FakeSite>;
    type Case<'a> = (&'a str, &'a Press, Box<dyn Fn(Site) -> Site>, Option<bool>);
    let cases: [Case<'_>; 9] = [
        (
            "pull",
            &pull,
            Box::new(move |s| s.on(set, Fault::SignedOut).after(1)),
            Some(true),
        ),
        (
            "pull",
            &pull,
            Box::new(move |s| s.on(set, Fault::Forbidden).after(1)),
            Some(false),
        ),
        (
            "pull",
            &pull,
            Box::new(move |s| s.on(set, lost)),
            Some(false),
        ),
        (
            "pull",
            &pull,
            Box::new(move |s| s.on(set, Fault::Timeout)),
            None,
        ),
        (
            "bump",
            &RELEASE,
            Box::new(move |s| s.on(propose, lost)),
            Some(false),
        ),
        (
            "bump",
            &RELEASE,
            Box::new(move |s| s.on(propose, Fault::Timeout)),
            None,
        ),
        // An answer that does not read says nothing of what was sent.
        (
            "pull",
            &pull,
            Box::new(move |s| s.on(set, Fault::Malformed)),
            Some(false),
        ),
        (
            "bump",
            &RELEASE,
            Box::new(move |s| s.on(propose, Fault::Malformed)),
            Some(false),
        ),
        // The branch and its commit are made, and the pull request is not.
        (
            "half",
            &PATCH,
            Box::new(move |s| s.when(propose, 1, |w| w.forget_branch("main"))),
            Some(false),
        ),
    ];
    for (i, (what, press, fault, begun)) in cases.into_iter().enumerate() {
        let d = dir(&format!("begun-{i}"));
        let s = store(&d);
        let world = tehas_ports::fake::World::new();
        let r = Repo::of(world, |w| Arc::new(fault(site(w))));
        project_on(&r);
        let got = pressed(&r, &setup(true), &s, press, 1000).await;
        let is = match &got {
            Err(Refused::Begun { signed_out, .. }) => Some(*signed_out),
            Err(Refused::Failed(_)) => None,
            _ => panic!("{i} {what}: {got:?}"),
        };
        assert_eq!(is, begun, "{i} {what}: {got:?}");
    }
}

/// A release that names the version the person was shown is made for that one
/// alone, and compared within its own kind. Refused, it writes nothing.
#[tokio::test]
async fn a_release_is_of_the_version_that_was_shown() {
    let r = project();
    let d = dir("shown");
    let s = store(&d);
    let patch = |version: &str| Press::Patch {
        version: Some(version.to_owned()),
    };
    let release = |version: &str| Press::Release {
        version: Some(version.to_owned()),
    };
    let before = r.world.wrote().len();
    for (press, shown, now) in [
        (patch("0.9.2"), "0.9.2", "0.9.3"),
        (patch("0.10.0"), "0.10.0", "0.9.3"),
        (release("0.9.3"), "0.9.3", "0.10.0"),
        (release("0.10"), "another version", "0.10.0"),
        (release(""), "another version", "0.10.0"),
        (release("<b>soon</b>"), "another version", "0.10.0"),
    ] {
        let got = pressed(&r, &setup(true), &s, &press, 1000).await;
        let says =
            format!("The page showed {shown}, but the next release is {now}. Load the page again.");
        assert_eq!(got.unwrap_err(), Refused::Outdated(says), "{press:?}");
    }
    assert_eq!(r.world.wrote().len(), before);
    assert!(s.releases("acme-web").unwrap().pending.is_none());
    pressed(&r, &setup(true), &s, &release("0.10.0"), 1000)
        .await
        .unwrap();
    let pending = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(pending.version, "0.10.0");
}

/// The person's sign-in refused at the first question of a press, who
/// they are, is theirs, and nothing is written.
#[tokio::test]
async fn a_press_of_a_person_who_is_signed_out_says_so() {
    let d = dir("signed-out-first");
    let s = store(&d);
    let r = Repo::of(World::new(), |w| {
        Arc::new(
            Faulty::new(FakeSite::new(w))
                .on(Op::Identity(IdentityOp::Me), Fault::SignedOut)
                .by(tehas_ports::Actor::Person(key(ALICE))),
        )
    });
    let bump = project_on(&r);
    pending_bump(&r, &s, bump);
    let (at, wrote) = (setup(true), r.wrote());
    let first = pressed(&r, &at, &s, &Press::Patch { version: None }, 1000).await;
    let second = released(&r, &at, &s, Kind::Minor).await;
    let [pull, ..] = pulls();
    let third = pressed(&r, &at, &s, &pull, 1000).await;
    for got in [first.map(|_| ()), second.map(|_| ()), third.map(|_| ())] {
        let theirs = matches!(got, Err(Refused::SignedOut(_)));
        assert!(theirs, "{got:?}");
    }
    assert_eq!(r.wrote(), wrote);
}

/// The code host refusing the factory's app on one call of a press is no word
/// on the person's sign-in: the press failed, in a sentence that names whose
/// it was, and it wrote nothing. Pressed again once the app is taken, it is
/// done, and a third press does nothing over.
#[tokio::test]
async fn a_press_whose_app_call_is_refused_is_not_done_and_signs_nobody_out() {
    use tehas_ports::fake::{BoardOp, CodeHostOp, TicketsOp};
    let tags = Op::CodeHost(CodeHostOp::Tags);
    let targets = Op::Tickets(TicketsOp::Targets);
    let held = Op::Board(BoardOp::TargetWork);
    let minor = Press::Release { version: None };
    let patch = Press::Patch { version: None };
    let pull = Press::Pull {
        epic: 40,
        into: Target::Next,
    };
    // `None` is the second step, the release of the prepared bump; `gained`
    // is one whose release holds an open ticket since.
    let mut wrong = Vec::new();
    for (what, op, step, gained) in [
        ("the tags", tags, Some(&pull), false),
        ("the milestones", targets, Some(&pull), false),
        (
            "the epics",
            Op::Board(BoardOp::OpenWork),
            Some(&pull),
            false,
        ),
        ("a patch's tickets", held, Some(&patch), false),
        ("a minor's tickets", held, Some(&minor), false),
        (
            "the default branch",
            Op::CodeHost(CodeHostOp::Facts),
            Some(&minor),
            false,
        ),
        (
            "a release file",
            Op::CodeHost(CodeHostOp::File),
            Some(&minor),
            false,
        ),
        ("the bump", Op::CodeHost(CodeHostOp::Changes), None, false),
        ("the bump's milestones", targets, None, true),
        ("the bump's tickets", held, None, true),
        (
            "the bump's close",
            Op::CodeHost(CodeHostOp::CloseChange),
            None,
            true,
        ),
    ] {
        let d = dir("app-refused");
        let s = store(&d);
        let r = Repo::of(World::new(), |w| {
            Arc::new(
                Faulty::new(FakeSite::new(w))
                    .on(op, Fault::SignedOut)
                    .by(tehas_ports::Actor::Ours(tehas_ports::Scope::Full))
                    .times(1),
            )
        });
        let mut bump = 0;
        if step.is_none() {
            bump = project_on(&r);
            pending_bump(&r, &s, bump);
        } else {
            fill(&r);
        }
        if gained {
            s.update_releases("acme-web", |k| {
                k.pending.as_mut().unwrap().auto = true;
                Ok(())
            })
            .unwrap();
            r.ticket(60, "feat: late", Some(2), None);
        }
        let at = if gained { rolling() } else { setup(true) };
        let go = async || match step {
            Some(p) => pressed(&r, &at, &s, p, 1000).await.map(|_| ()),
            None => released(&r, &at, &s, Kind::Minor).await.map(|_| ()),
        };
        let (wrote, kept) = (r.wrote(), s.releases("acme-web").unwrap().pending);
        let got = go().await;
        let says = "GitHub no longer takes the adapter's app's token";
        match &got {
            Err(Refused::Failed(said)) if said.contains(says) => {
                if what == "the bump's close" {
                    assert_eq!(
                        said,
                        &format!(
                            "0.10 gained a ticket since the bump was prepared, so it is not \
                             released. The close of pull request #{bump}: {says}"
                        )
                    );
                }
            }
            _ => wrong.push(format!("{what}: {got:?}")),
        }
        assert_eq!(r.wrote(), wrote, "{what}: nothing is written");
        assert_eq!(s.releases("acme-web").unwrap().pending, kept, "{what}");
        let done = go().await;
        assert_eq!(
            matches!(done, Err(Refused::Closed(_))),
            gained,
            "{what}: {done:?}"
        );
        assert_eq!(done.is_ok(), !gained, "{what}: {done:?}");
        let after = r.wrote();
        assert!(after.len() > wrote.len(), "{what}: the next press writes");
        if step != Some(&pull) {
            let third = go().await;
            assert!(
                matches!(third, Err(Refused::Conflict(_))),
                "{what}: {third:?}"
            );
            assert_eq!(r.wrote(), after, "{what}: nothing twice");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// [`project`] on `r`'s World, with an open bump of 0.10.0 opened by the
/// factory: its pull request's number.
fn project_on(r: &Repo) -> u64 {
    project_on_with(r, |c| c)
}

/// [`project_on`], its bump made more of by `more`.
fn project_on_with(r: &Repo, more: impl FnOnce(ChangeSpec) -> ChangeSpec) -> u64 {
    r.world.set_now(At::new(900));
    let (current, next, backlog) = the_three();
    r.file("Cargo.toml", "[workspace.package]\nversion = \"0.9.2\"\n");
    r.tags(&["v0.9.0", "v0.9.1", "v0.9.2"]);
    r.milestone(1, &current, true);
    r.milestone(2, &next, true);
    r.milestone(3, &backlog, true);
    r.ticket(5, "fix: still open", Some(1), None);
    r.ticket(7, "fix: a crash", Some(1), Some(CloseReason::Done));
    r.ticket(50, "In the next", Some(2), Some(CloseReason::Done));
    r.epic(40, "An epic", None, &[41, 42]);
    r.world
        .clone()
        .change(80, "release-v0.10.0", |c| more(c.title("release v0.10.0")));
    80
}

/// The minor bump `no` of `r`, prepared by alice at its head, pending in `s`.
fn pending_bump(r: &Repo, s: &Store, no: u64) {
    s.update_releases("acme-web", |k| {
        k.pending = Some(Pending {
            version: "0.10.0".into(),
            kind: Kind::Minor,
            pull: no,
            pressed_by: "alice".into(),
            pressed_at: 1000,
            holds: vec![50],
            head: Some(r.head_of(no)),
            url: None,
            changes: Vec::new(),
            auto: false,
        });
        Ok(())
    })
    .unwrap();
}

/// A bump with more files and comments than a change's read is bound to
/// is read as its digest alone, as 1.x's `GET /pulls/{n}` read it: the
/// pass shows it and Release merges it, never `Unread(Cut)`.
#[tokio::test]
async fn a_bump_with_many_files_and_comments_reads_and_releases() {
    let d = dir("bump-big");
    let s = store(&d);
    let r = Repo::new();
    let no = project_on_with(&r, |c| {
        (0..150).fold(c, |c, i| {
            c.file(&format!("src/f{i}.rs"), 1, 0)
                .comment("bob", &format!("note {i}"))
        })
    });
    pending_bump(&r, &s, no);
    let v = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    let bump = v.bump.as_ref().expect("the bump is read");
    assert_eq!(bump.mergeable_state.as_deref(), Some("clean"), "{bump:?}");
    let got = released(&r, &setup(true), &s, Kind::Minor).await;
    assert!(got.is_ok(), "{got:?}");
    let merges = r
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Merged { .. }))
        .count();
    assert_eq!(merges, 1);
}

/// A bump whose digest does not read whole (`Unread(Cut)`) fails closed,
/// with the reason named: the pass fails (its last view stands on the
/// pages) and Release merges nothing.
#[tokio::test]
async fn a_bump_read_cut_short_fails_closed_with_the_reason() {
    use tehas_ports::fake::CodeHostOp;
    let d = dir("bump-cut");
    let s = store(&d);
    let world = tehas_ports::fake::World::new();
    let r = Repo::of(world, |w| {
        Arc::new(Faulty::new(FakeSite::new(w)).on(Op::CodeHost(CodeHostOp::Changes), Fault::Cut))
    });
    let no = project_on(&r);
    pending_bump(&r, &s, no);
    let said = format!("pull request #{no}: more than the read takes");
    let got = keep(&r.sites(), &setup(true), &s, 1100).await;
    assert!(matches!(&got, Err(w) if w.contains(&said)), "{got:?}");
    let got = released(&r, &setup(true), &s, Kind::Minor).await;
    assert!(
        matches!(&got, Err(Refused::Failed(w)) if w.contains(&said)),
        "{got:?}"
    );
    assert!(
        !r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })),
        "{:?}",
        r.wrote()
    );
}

/// A merge that may have landed (GitHub's error after it went out) is not
/// sent again: the press fails, and the next pass reads it merged and tags
/// it.
#[tokio::test]
async fn a_merge_that_may_have_landed_is_settled_by_the_next_read() {
    use tehas_ports::fake::CodeHostOp;
    let d = dir("merge-maybe");
    let s = store(&d);
    let world = tehas_ports::fake::World::new();
    let r = Repo::of(world, |w| {
        Arc::new(
            Faulty::new(FakeSite::new(w))
                .on(
                    Op::CodeHost(CodeHostOp::Merge),
                    Fault::Server { applied: true },
                )
                .times(1),
        )
    });
    let no = project_on(&r);
    s.update_releases("acme-web", |k| {
        k.pending = Some(Pending {
            version: "0.10.0".into(),
            kind: Kind::Minor,
            pull: no,
            pressed_by: "alice".into(),
            pressed_at: 1000,
            holds: vec![50],
            head: Some(r.head_of(no)),
            url: None,
            changes: Vec::new(),
            auto: false,
        });
        Ok(())
    })
    .unwrap();
    let got = released(&r, &setup(true), &s, Kind::Minor).await;
    assert!(matches!(got, Err(Refused::Begun { .. })), "{got:?}");
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    let merges = r
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Merged { .. }))
        .count();
    assert_eq!(merges, 1, "sent once");
    assert_eq!(s.releases("acme-web").unwrap().done.len(), 1, "tagged");
}

/// [`project_on`] with three pull requests that are not its bump of 0.10.0:
/// each number, and how the sentence about it ends.
fn with_others(r: &Repo) -> [(u64, &'static str); 3] {
    project_on(r);
    let titled = |c: ChangeSpec| c.title("release v0.10.0");
    r.world
        .clone()
        .change(81, "fix-the-door", titled)
        .change(82, "release-v0.10.0", |c| titled(c).fork(true))
        .default_branch("next")
        .change(83, "release-v0.10.0", titled)
        .default_branch("main");
    [
        (81, "because its branch is not release-v0.10.0."),
        (82, "because it comes from a fork."),
        (83, "because it does not go into the default branch."),
    ]
}

/// `said`, the sentence about a dropped release, gives the reason `why` and
/// ends with what a person can do next.
fn ends(said: &str, why: &str) -> bool {
    let next = " Tag the release by hand, or close the pull request and prepare the release again.";
    said.strip_suffix(next).is_some_and(|s| s.ends_with(why))
}

/// The pull request of a pending release is held to be the version's own
/// bump: from the bump's branch, in the repository itself, into the default
/// branch. Of any other nothing is tagged, the pending release goes, and the
/// sentence for the chat is told once.
#[tokio::test]
async fn a_pending_release_that_is_no_bump_of_ours_tags_nothing() {
    for at in 0..3 {
        let d = dir("no-bump-tag");
        let s = store(&d);
        let r = Repo::new();
        let (no, why) = with_others(&r)[at];
        pending_bump(&r, &s, no);
        r.merge(no);
        let got = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
        let wrote = r.wrote();
        assert!(
            !wrote.iter().any(|w| matches!(w, Wrote::Tagged { .. })),
            "#{no}: {wrote:?}"
        );
        assert_eq!(got.latest.as_deref(), Some("0.9.2"), "#{no}");
        assert_eq!(got.pending, None, "#{no}");
        let kept = s.releases("acme-web").unwrap();
        assert_eq!(
            (kept.pending, kept.done, kept.declined),
            (None, vec![], None)
        );
        let said = got.dropped.expect("a sentence for the chat");
        assert!(said.contains("release 0.10.0 is dropped"), "{said}");
        assert!(said.contains(&format!("pull request #{no} ")), "{said}");
        assert!(ends(&said, why), "{said}");
        let again = keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
        assert_eq!(again.dropped, None, "told once");
    }
}

/// A version of the store that does not read names no tag and no branch:
/// its release goes the same way, and the passes go on.
#[tokio::test]
async fn a_pending_release_without_a_version_tags_nothing() {
    let d = dir("no-version-tag");
    let s = store(&d);
    let r = Repo::new();
    let no = project_on(&r);
    pending_bump(&r, &s, no);
    s.update_releases("acme-web", |k| {
        k.pending.as_mut().unwrap().version = "the next".into();
        Ok(())
    })
    .unwrap();
    r.merge(no);
    let got = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Tagged { .. })));
    assert_eq!(got.pending, None);
    let said = got.dropped.expect("a sentence for the chat");
    assert!(ends(&said, "because its version does not read."), "{said}");
}

/// Release merges the version's own bump and no other pull request: the
/// press is refused with the sentence before anything is
/// written, a close included, and the next pass drops the release.
#[tokio::test]
async fn a_pending_release_that_is_no_bump_of_ours_is_merged_by_no_press() {
    for at in 0..3 {
        let d = dir("no-bump-merge");
        let s = store(&d);
        let r = Repo::new();
        let (no, why) = with_others(&r)[at];
        pending_bump(&r, &s, no);
        // An open ticket of the release would close an automatic bump.
        s.update_releases("acme-web", |k| {
            k.pending.as_mut().unwrap().auto = true;
            Ok(())
        })
        .unwrap();
        r.ticket(60, "feat: late", Some(2), None);
        let got = released(&r, &setup(true), &s, Kind::Minor).await;
        assert!(
            matches!(&got, Err(Refused::Conflict(w)) if ends(w, why)),
            "#{no}: {got:?}"
        );
        assert_eq!(r.wrote(), [], "#{no}: nothing is written");
        let shown = keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
        assert_eq!((shown.pending, shown.bump), (None, None), "#{no}");
        assert!(shown.dropped.is_some_and(|w| ends(&w, why)), "#{no}");
        assert_eq!(s.releases("acme-web").unwrap().pending, None, "#{no}");
    }
}

/// A pass that fails after it dropped a release leaves the sentence to the
/// next one, so the chat hears it.
#[tokio::test]
async fn the_sentence_of_a_dropped_release_outlives_a_failed_pass() {
    use tehas_ports::fake::TicketsOp;
    let d = dir("no-bump-failed");
    let s = store(&d);
    let world = tehas_ports::fake::World::new();
    let r = Repo::of(world, |w| {
        Arc::new(
            Faulty::new(FakeSite::new(w))
                .on(Op::Tickets(TicketsOp::Targets), Fault::Cut)
                .times(1),
        )
    });
    let (no, why) = with_others(&r)[0];
    pending_bump(&r, &s, no);
    assert!(keep(&r.sites(), &setup(true), &s, 1100).await.is_err());
    assert_eq!(s.releases("acme-web").unwrap().pending, None);
    let got = keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
    assert!(got.dropped.is_some_and(|w| ends(&w, why)));
}

/// The factory's loop puts the sentence in its chat, once.
#[tokio::test]
async fn the_chat_is_told_why_a_pending_release_was_dropped() {
    let d = dir("no-bump-chat");
    let s = Arc::new(store(&d));
    let r = Repo::new();
    let (no, why) = with_others(&r)[0];
    pending_bump(&r, &s, no);
    r.merge(no);
    let (notify, mut told) = tokio::sync::broadcast::channel(16);
    let hub = Hubbed::new(Arc::clone(&s), notify, Vec::new());
    let pass = keep_milestones(
        hub,
        Arc::clone(&s),
        r.sites(),
        setup(true),
        d.path().into(),
        Default::default(),
    );
    tokio::select! {
        () = pass => panic!("the loop ended"),
        got = tokio::time::timeout(std::time::Duration::from_secs(20), told.recv()) => {
            assert_eq!(got.expect("a line in time").unwrap().0, "acme-web");
        }
    }
    let lines = s.since("acme-web", 0, 10).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(ends(&lines[0].1.text, why), "{lines:?}");
}

/// Why a pass failed is told without a secret, and in a line that a page has
/// room for.
#[tokio::test]
async fn why_the_milestones_did_not_read_is_told_short_and_without_a_secret() {
    use tehas_ports::fake::TicketsOp;
    let d = dir("no-read");
    let s = Arc::new(store(&d));
    let r = Repo::of(tehas_ports::fake::World::new(), |w| {
        let cut = Op::Tickets(TicketsOp::Targets);
        Arc::new(Faulty::new(FakeSite::new(w)).on(cut, Fault::Cut))
    });
    let why = keep(&r.sites(), &setup(true), &s, 1000).await.unwrap_err();
    let secret: String = why.chars().take(12).collect();
    let scrub = redact::Known::default();
    scrub.add(&secret);
    let hub = Hubbed::new(Arc::clone(&s), tokio::sync::broadcast::channel(4).0, vec![]);
    let told = async {
        loop {
            if let Some(why) = hub.unread.lock().unwrap().take() {
                return why;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    let state = d.path().into();
    let pass = keep_milestones(Arc::clone(&hub), s, r.sites(), setup(true), state, scrub);
    let told = tokio::select! {
        () = pass => panic!("the loop ended"),
        told = tokio::time::timeout(std::time::Duration::from_secs(20), told) => told.unwrap(),
    };
    assert!(!told.contains(&secret), "{told} of {why}");
    assert!(told.chars().count() <= 121 && !told.is_empty(), "{told}");
}

/// What one pass asks of the site, by port, for an idle factory and for
/// one whose bump is pending: 1.x's reads, and the checks of a pending
/// bump (ruling 5's one read more). Each call is one handle.
#[tokio::test]
async fn the_requests_of_a_pass_are_pinned() {
    let d = dir("pinned");
    let s = store(&d);
    let r = project();
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    let pass = |before: &std::collections::BTreeMap<&str, usize>| {
        let after = r.handles_made();
        let of = |port| after.get(port).unwrap_or(&0) - before.get(port).unwrap_or(&0);
        (
            of("tickets"),
            of("code_host"),
            of("board"),
            of("ticket_writes") + of("code_host_writes"),
        )
    };
    let before = r.handles_made();
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    // The milestones twice (before and after the pass's own writes), the
    // tags; the closed tickets, the open epics and the current release's
    // closed tickets; no write.
    assert_eq!(pass(&before), (2, 1, 3, 0));
    // With a bump pending, its pull request and its checks besides.
    pressed(&r, &setup(true), &s, &PATCH, 1150).await.unwrap();
    let before = r.handles_made();
    keep(&r.sites(), &setup(true), &s, 1200).await.unwrap();
    assert_eq!(pass(&before), (2, 3, 3, 0));
}

// --- The release rolls on its own (#1502) -----------------------------------

/// A factory whose finished releases roll forward on their own.
fn rolling() -> Setup {
    let mut s = setup(true);
    if let Some(r) = s.release.as_mut() {
        r.roll = settings::Roll::Prepare;
    }
    s
}

/// The project at 0.9.2 with its next, 0.10, finished: #50 and #51 closed
/// as completed, nothing open. Current, 0.9, still has an open issue.
fn finished() -> Repo {
    let r = project();
    r.ticket(51, "feat: part 51", Some(2), Some(CloseReason::Done));
    r
}

fn bumps(r: &Repo) -> Vec<(String, String, String)> {
    r.bumps()
        .into_iter()
        .map(|(who, branch, _, body)| (who, branch, body))
        .collect()
}

fn rolled(s: &Store) -> Offers {
    let kept = s.releases("acme-web").unwrap();
    let (all, tags, epics) = read();
    let v = view(
        &rolling(),
        &all,
        &tags,
        &epics,
        Vec::new(),
        kept.pending.clone(),
    );
    workshop_sync::milestones::offers(&v, Some(settings::Roll::Prepare), &kept)
}

#[tokio::test]
async fn a_finished_release_does_not_roll_while_roll_is_off() {
    let d = dir("roll-off");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &setup(true), &s, 1000).await.unwrap();
    assert!(bumps(&r).is_empty());
    let o = offers(&offered_view(), true, None);
    assert_eq!(
        o.minor.roll.state,
        workshop_sync::milestones::RollState::Off
    );
    assert_eq!(o.minor.roll.mode, settings::Roll::Off);
}

#[tokio::test]
async fn a_finished_minor_is_prepared_as_the_app_with_what_was_read() {
    let d = dir("roll-minor");
    let s = store(&d);
    let r = finished();
    let got = keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    let b = bumps(&r);
    let [(who, branch, body)] = b.as_slice() else {
        panic!("{b:?}")
    };
    assert_eq!(who, APP);
    assert_eq!(branch, "release-v0.10.0");
    assert!(body.contains("prepared by industry on its own"), "{body}");
    assert!(body.contains("#51 feat: part 51"), "{body}");
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.pressed_by, workshop_sync::milestones::INDUSTRY);
    assert!(p.auto);
    assert_eq!((p.kind, p.version.as_str()), (Kind::Minor, "0.10.0"));
    assert_eq!(p.holds, vec![50, 51]);
    assert_eq!(got.pending.as_ref().map(|p| p.pull), Some(pull(&r)));
    assert_eq!(got.buttons, Buttons::default());
    let o = rolled(&s);
    assert_eq!(
        o.minor.roll.state,
        workshop_sync::milestones::RollState::Prepared
    );
    assert_eq!(o.minor.roll.at.as_deref(), Some("1970-01-01T00:16:40Z"));
    assert!(o.minor.roll.auto, "the roll prepared it");
    assert_eq!(
        o.patch.roll.state,
        workshop_sync::milestones::RollState::Waiting
    );
    assert!(!o.patch.roll.auto, "no bump of a patch is open");
    // The same bump, had a person pressed Prepare, is not the roll's.
    s.update_releases("acme-web", |k| {
        k.pending.as_mut().unwrap().auto = false;
        Ok(())
    })
    .unwrap();
    assert!(!rolled(&s).minor.roll.auto, "a person prepared it");
    s.update_releases("acme-web", |k| {
        k.pending.as_mut().unwrap().auto = true;
        Ok(())
    })
    .unwrap();
    // One bump at a time: the next pass opens no other.
    keep(&r.sites(), &rolling(), &s, 1100).await.unwrap();
    assert_eq!(bumps(&r).len(), 1);
    // Nothing merges on its own.
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
}

#[tokio::test]
async fn the_patch_rolls_before_the_minor() {
    let d = dir("roll-patch-first");
    let s = store(&d);
    let r = finished();
    r.close(5);
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    let b = bumps(&r);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!(b[0].1, "release-v0.9.3");
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((p.kind, p.holds), (Kind::Patch, vec![5, 7]));
}

#[tokio::test]
async fn an_issue_open_on_github_now_keeps_it_back_whatever_the_counts_said() {
    let d = dir("roll-fresh-open");
    let s = store(&d);
    let r = finished();
    // #52 comes into 0.10 after the pass read the counts, before its
    // fresh read of the release (the pass's second read of the tags).
    let r2 = r.clone();
    r.before("code_host", 2, move || {
        r2.ticket(52, "feat: late", Some(2), None);
    });
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&r).is_empty());
    let o = rolled(&s);
    assert_eq!(
        o.minor.roll.state,
        workshop_sync::milestones::RollState::Waiting
    );
    assert_eq!(
        o.minor.roll.why.as_deref(),
        Some("1 ticket in 0.10 is still open.")
    );
    assert_eq!(o.minor.roll.at.as_deref(), Some("1970-01-01T00:16:40Z"));
    // Once it closes, the next pass rolls.
    r.close(52);
    keep(&r.sites(), &rolling(), &s, 1100).await.unwrap();
    assert_eq!(bumps(&r).len(), 1);
}

#[tokio::test]
async fn a_close_the_sync_had_not_seen_is_seen_by_the_fresh_read() {
    let d = dir("roll-unseen-close");
    let s = store(&d);
    let r = finished();
    // The sync read #51 open in 0.10; GitHub has it closed now.
    let l = lineup(&[(51, Some("0.10.0"))], 900);
    keep_with(&r.sites(), &rolling(), &s, 1000, Some(&l))
        .await
        .unwrap();
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.holds, vec![50, 51]);
}

#[tokio::test]
async fn a_held_ticket_or_an_open_pull_request_keeps_a_minor_back() {
    let d = dir("roll-held");
    let s = store(&d);
    let r = finished();
    r.world.clone().change(77, "work-51", |c| c.closes(51));
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&r).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("#51 is closed, but pull request #77 for it is still open.")
    );
    r.close_pull(77);
    // A person's hold, kept in the store, holds it too.
    let hold = queue::ticket::Ticket::Held(queue::ticket::Hold {
        by: "alice".into(),
        reason: "wait".into(),
        waited_on: vec![],
    });
    s.set_ticket("acme-web", 50, &hold, None, &[], 1).unwrap();
    keep(&r.sites(), &rolling(), &s, 1200).await.unwrap();
    assert!(bumps(&r).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("#50 in 0.10 is held.")
    );
}

#[tokio::test]
async fn an_empty_release_never_rolls() {
    let d = dir("roll-empty");
    let s = store(&d);
    let r = project();
    r.world
        .clone()
        .ticket(50, |t| t.closed(CloseReason::NotPlanned));
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&r).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("0.10 holds no finished ticket yet.")
    );
}

#[tokio::test]
async fn a_press_and_the_pass_at_once_open_one_bump() {
    let d = dir("roll-race");
    let s = store(&d);
    let r = finished();
    // A press in hand: the pass leaves the decision to the next one.
    {
        let _press = s.pressing("acme-web").unwrap();
        keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
        assert!(bumps(&r).is_empty());
    }
    // Both at once: one of them opens the bump, the other one does not.
    let at = rolling();
    let sites = r.sites();
    let (got, pass) = tokio::join!(
        pressed(&r, &at, &s, &RELEASE, 1100),
        keep(&sites, &at, &s, 1100),
    );
    assert!(pass.is_ok(), "{pass:?}");
    assert_eq!(bumps(&r).len(), 1, "{:?}", r.wrote());
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    match got {
        Ok(_) => assert_eq!(p.pressed_by, "alice"),
        Err(Refused::Conflict(_)) => assert_eq!(p.pressed_by, "industry"),
        Err(e) => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn a_declined_bump_is_not_reopened_until_what_it_holds_changes() {
    let d = dir("roll-declined");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    // A person closes it on GitHub without merging it.
    r.close_pull(pull(&r));
    keep(&r.sites(), &rolling(), &s, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.pending, None);
    let declined = kept.declined.unwrap();
    assert_eq!(
        (declined.version.as_str(), declined.holds),
        ("0.10.0", vec![50, 51])
    );
    keep(&r.sites(), &rolling(), &s, 1200).await.unwrap();
    assert_eq!(bumps(&r).len(), 1, "not opened again");
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some(
            "A person closed the version bump of 0.10. It rolls again once what it holds changes."
        )
    );
    // Another ticket closes into it: it rolls again, and its branch is
    // moved from the bump left there.
    r.ticket(53, "feat: part 53", Some(2), Some(CloseReason::Done));
    keep(&r.sites(), &rolling(), &s, 1300).await.unwrap();
    let b = bumps(&r);
    assert_eq!(b.len(), 2);
    assert_eq!(b[1].0, APP);
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().holds,
        vec![50, 51, 53]
    );
}

#[tokio::test]
async fn a_person_may_prepare_a_declined_release() {
    let d = dir("roll-declined-press");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    r.close_pull(pull(&r));
    keep(&r.sites(), &rolling(), &s, 1100).await.unwrap();
    let said = pressed(&r, &rolling(), &s, &RELEASE, 1200).await.unwrap();
    let second = pull(&r);
    assert!(said.said.contains(&format!("#{second}")), "{said:?}");
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.pressed_by, "alice");
    assert!(!p.auto);
    // A person's bump closed unmerged is no decline.
    r.close_pull(second);
    s.update_releases("acme-web", |k| {
        k.declined = None;
        Ok(())
    })
    .unwrap();
    keep(&r.sites(), &setup(true), &s, 1300).await.unwrap();
    assert_eq!(s.releases("acme-web").unwrap().declined, None);
}

#[tokio::test]
async fn release_is_refused_and_the_bump_closed_when_a_ticket_came_in_since() {
    let d = dir("roll-gained");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    let no = pull(&r);
    // A ticket is put in 0.10 after the bump was prepared.
    r.ticket(60, "feat: late", Some(2), None);
    let got = released(&r, &rolling(), &s, Kind::Minor).await;
    assert_eq!(
        got,
        Err(Refused::Closed(
            "0.10 gained a ticket since the bump was prepared. The bump is closed.".into()
        ))
    );
    assert!(r.wrote().contains(&Wrote::Closed { number: no }));
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.pending, None);
    // Closed by the refusal, not declined by a person.
    keep(&r.sites(), &rolling(), &s, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.declined, None);
    assert_eq!(bumps(&r).len(), 1, "0.10 has an open ticket now");
    // Once it closes, the release is decided again with it.
    r.close(60);
    keep(&r.sites(), &rolling(), &s, 1200).await.unwrap();
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().holds,
        vec![50, 51, 60]
    );
}

/// Reads the project and may not write to it.
const CAROL: &str = "carol";

fn with_a_reader(r: &Repo) {
    let world = r.world.clone();
    world
        .with_account(CAROL, AccountKind::Person, Standing::Read)
        .person(key(CAROL).as_str(), CAROL);
}

/// `got` is the refusal of a person who may not write to the repository.
#[track_caller]
fn may_not(got: Result<impl std::fmt::Debug, Refused>) {
    let got = format!("{got:?}");
    let said = "Your account cannot merge in this repository.";
    assert!(got.starts_with("Err") && got.contains(said), "{got}");
}

/// Whoever may not write to the repository closes no bump by a press: it
/// stays open and prepared, also one that somebody who may write would have
/// closed.
#[tokio::test]
async fn a_bump_stays_as_it_is_for_a_person_who_may_not_write() {
    let d = dir("reader-bump");
    let s = store(&d);
    let r = finished();
    with_a_reader(&r);
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    r.ticket(60, "feat: late", Some(2), None);
    let prepared = s.releases("acme-web").unwrap().pending;
    assert!(prepared.as_ref().is_some_and(|p| p.auto));
    let wrote = r.wrote();
    let got = release_bump(&r.sites(), &rolling(), &s, key(CAROL), Kind::Minor, None).await;
    assert_eq!(r.wrote(), wrote);
    assert_eq!(s.releases("acme-web").unwrap().pending, prepared);
    may_not(got);
}

/// Whether the person may write is asked before the press keeps others from
/// theirs: it is the answer also while another press is being handled.
#[tokio::test]
async fn a_release_press_asks_first_whether_the_person_may_write() {
    let d = dir("reader-first");
    let s = store(&d);
    let r = finished();
    with_a_reader(&r);
    let _another = s.pressing("acme-web").unwrap();
    let (sites, at) = (r.sites(), setup(true));
    for what in [&PATCH, &RELEASE] {
        may_not(press(&sites, &at, &s, CAROL, key(CAROL), what, 900).await);
    }
    for kind in [Kind::Minor, Kind::Patch] {
        may_not(release_bump(&sites, &at, &s, key(CAROL), kind, None).await);
    }
    assert_eq!(r.wrote(), []);
}

/// A person the repository has no word of may not write to it.
#[tokio::test]
async fn a_release_press_is_refused_to_a_person_the_repository_does_not_know() {
    let d = dir("unknown-person");
    let s = store(&d);
    let r = finished();
    r.world.clone().person(key("dave").as_str(), "dave");
    let (sites, at) = (r.sites(), setup(true));
    may_not(press(&sites, &at, &s, "dave", key("dave"), &PATCH, 900).await);
    may_not(release_bump(&sites, &at, &s, key("dave"), Kind::Minor, None).await);
    assert_eq!(r.wrote(), []);
}

/// Every way to name the release an epic is pulled into.
fn pulls() -> [Press; 3] {
    [Target::Current, Target::Next, Target::Milestone(3)].map(|into| Press::Pull { epic: 40, into })
}

/// An epic is pulled into a release by a person who may write to the
/// repository; for another nothing is written.
#[tokio::test]
async fn a_pull_asks_whether_the_person_may_write() {
    let d = dir("reader-pull");
    let s = store(&d);
    let r = project();
    with_a_reader(&r);
    let (sites, at) = (r.sites(), setup(false));
    for what in &pulls() {
        let got = press(&sites, &at, &s, CAROL, key(CAROL), what, 900).await;
        let said = "Your account cannot write to this repository.";
        assert_eq!(got, Err(Refused::Conflict(said.into())), "{what:?}");
        assert_eq!(r.wrote(), [], "{what:?}");
    }
    for what in &pulls() {
        pressed(&r, &at, &s, what, 900).await.unwrap();
    }
    assert_eq!(r.wrote().len(), 9);
}

/// Where it cannot be read whether the person may write, a pull writes
/// nothing and says so, and the person's sign-in stands.
#[tokio::test]
async fn a_pull_does_nothing_while_the_standing_is_not_known() {
    for fault in [
        Fault::Malformed,
        Fault::Timeout,
        Fault::Unreachable,
        Fault::SignedOut,
    ] {
        let d = dir("standing-pull");
        let s = store(&d);
        let r = finished_with(fault);
        for what in &pulls() {
            let got = pressed(&r, &setup(false), &s, what, 900).await;
            let Err(Refused::Failed(why)) = &got else {
                panic!("{fault:?}: {got:?}");
            };
            assert!(why.contains("could not be read"), "{why}");
            assert_eq!(r.wrote(), [], "{fault:?}");
        }
    }
}

/// The finished project behind a site whose word on a standing is `fault`.
fn finished_with(fault: Fault) -> Repo {
    let standing = Op::Identity(IdentityOp::Standing);
    let site = |w: &World| Faulty::new(FakeSite::new(w)).on(standing, fault);
    let r = Repo::of(World::new(), |w| Arc::new(site(w)));
    fill(&r);
    r.ticket(51, "feat: part 51", Some(2), Some(CloseReason::Done));
    r
}

/// A standing that does not read is the code host's to judge by what the
/// person writes: they prepare and merge as ever, and nothing is written as
/// the factory for their press.
#[tokio::test]
async fn a_standing_that_does_not_read_leaves_the_press_to_the_person_s_own_writes() {
    let d = dir("standing-unread");
    let s = store(&d);
    let r = finished_with(Fault::Malformed);
    let at = setup(true);
    pressed(&r, &at, &s, &RELEASE, 900).await.unwrap();
    released(&r, &at, &s, Kind::Minor).await.unwrap();
    assert!(r.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
    let wrote = r.world.wrote();
    assert!(wrote.iter().all(|w| w.by.kind == AccountKind::Person));

    let d = dir("standing-unread-gained");
    let s = store(&d);
    let r = finished_with(Fault::Malformed);
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    r.ticket(60, "feat: late", Some(2), None);
    let (wrote, prepared) = (r.wrote(), s.releases("acme-web").unwrap().pending);
    assert!(prepared.is_some());
    let got = released(&r, &rolling(), &s, Kind::Minor).await;
    let said = "0.10 gained a ticket since the bump was prepared. Ask someone who may write to \
                the repository to release it.";
    assert_eq!(got, Err(Refused::Conflict(said.into())));
    assert_eq!(r.wrote(), wrote);
    assert_eq!(s.releases("acme-web").unwrap().pending, prepared);
}

/// A person whose account the code host tells no number of is nobody whose
/// standing can be asked for: they may not, though they write otherwise.
#[tokio::test]
async fn a_release_press_of_an_account_without_a_number_is_refused() {
    let d = dir("standing-no-number");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    r.tells_no_number();
    let (wrote, prepared) = (r.wrote(), s.releases("acme-web").unwrap().pending);
    assert!(prepared.is_some());
    may_not(released(&r, &rolling(), &s, Kind::Minor).await);
    may_not(pressed(&r, &rolling(), &s, &PATCH, 1100).await);
    assert_eq!(r.wrote(), wrote);
    assert_eq!(s.releases("acme-web").unwrap().pending, prepared);
}

/// Where the code host does not say whether the person may write, the press
/// is refused as failed, and nothing is done. That the factory's own sign-in
/// is refused is no word on the person's.
#[tokio::test]
async fn a_release_press_does_nothing_while_the_standing_is_not_known() {
    for fault in [Fault::Timeout, Fault::Unreachable, Fault::SignedOut] {
        let d = dir("standing-silent");
        let s = store(&d);
        let r = finished_with(fault);
        keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
        r.ticket(60, "feat: late", Some(2), None);
        let (wrote, prepared) = (r.wrote(), s.releases("acme-web").unwrap().pending);
        assert!(prepared.is_some());
        let got = released(&r, &rolling(), &s, Kind::Minor).await;
        assert!(matches!(got, Err(Refused::Failed(_))), "{got:?}");
        let got = pressed(&r, &rolling(), &s, &PATCH, 1100).await;
        assert!(matches!(got, Err(Refused::Failed(_))), "{got:?}");
        assert_eq!(r.wrote(), wrote);
        assert_eq!(s.releases("acme-web").unwrap().pending, prepared);
    }
}

#[tokio::test]
async fn a_person_s_patch_is_not_held_to_an_empty_current() {
    let d = dir("roll-person-patch");
    let s = store(&d);
    let r = project();
    r.ticket(8, "fix: open still", Some(1), None);
    pressed(&r, &setup(true), &s, &PATCH, 1000).await.unwrap();
    released(&r, &setup(true), &s, Kind::Patch).await.unwrap();
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Closed { .. })));
}

#[tokio::test]
async fn a_minor_merged_on_github_with_a_new_ticket_is_tagged_and_the_ticket_moves_on() {
    let d = dir("roll-carry");
    let s = store(&d);
    let r = three(&s).await;
    // 0.10, milestone 2, finished with #50; the pass prepares it.
    r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
    r.file("Cargo.toml", "version = \"0.9.0\"\n");
    let at = Setup {
        control: Some(CONTROL),
        ..rolling()
    };
    keep_with(&r.sites(), &at, &s, 1100, None).await.unwrap();
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().holds,
        vec![50]
    );
    // #61 comes into 0.10, and a person merges the bump on GitHub anyway.
    r.ticket(61, "feat: late", Some(2), None);
    let sha = r.merge(pull(&r));
    r.clear();
    keep_with(&r.sites(), &at, &s, 2000, None).await.unwrap();
    assert!(r.wrote().contains(&Wrote::Tagged {
        tag: "v0.10.0".into(),
        sha,
    }));
    assert_eq!(s.releases("acme-web").unwrap().carry, vec![61]);
    // The pass after a sync that read the roll refills the new next, 4,
    // then moves #61 into it.
    r.clear();
    keep_with(&r.sites(), &at, &s, 2200, Some(&lineup(&[], 2100)))
        .await
        .unwrap();
    assert!(
        r.wrote().contains(&Wrote::Placed {
            who: APP.into(),
            issue: 61,
            milestone: 4
        }),
        "{:?}",
        r.wrote()
    );
    assert!(s.releases("acme-web").unwrap().carry.is_empty());
}

/// A ticket carried over from a released minor goes to the new next; one a
/// person put in another release meanwhile stays there.
#[tokio::test]
async fn a_carried_ticket_a_person_placed_stays() {
    let d = dir("carry-placed");
    let s = store(&d);
    let r = three(&s).await;
    r.ticket(50, "feat: part 50", Some(2), Some(CloseReason::Done));
    r.file("Cargo.toml", "version = \"0.9.0\"\n");
    let at = Setup {
        control: Some(CONTROL),
        ..rolling()
    };
    keep_with(&r.sites(), &at, &s, 1100, None).await.unwrap();
    open_tickets(&r, [61, 62], Some(2));
    r.merge(pull(&r));
    keep_with(&r.sites(), &at, &s, 2000, None).await.unwrap();
    assert_eq!(s.releases("acme-web").unwrap().carry, vec![61, 62]);
    place(&r.sites(), key(ALICE), 61, 3).await.unwrap();
    r.clear();
    let l = lineup(&[(61, Some("0.10.0")), (62, Some("0.10.0"))], 2100);
    keep_with(&r.sites(), &at, &s, 2200, Some(&l))
        .await
        .unwrap();
    assert_eq!(by_app(&r), [(62, 4)]);
    assert!(s.releases("acme-web").unwrap().carry.is_empty());
}

#[tokio::test]
async fn a_person_s_minor_is_released_as_today_while_roll_is_off() {
    let d = dir("roll-off-person-minor");
    let s = store(&d);
    let r = finished();
    pressed(&r, &setup(true), &s, &RELEASE, 1000).await.unwrap();
    // A ticket is put in 0.10 after a person prepared it.
    r.ticket(60, "feat: late", Some(2), None);
    released(&r, &setup(true), &s, Kind::Minor).await.unwrap();
    assert!(!r.wrote().iter().any(|w| matches!(w, Wrote::Closed { .. })));
    keep(&r.sites(), &setup(true), &s, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap();
    assert!(kept.carry.is_empty(), "{:?}", kept.carry);
}

// --- The version the page showed --------------------------------------------

/// What a person is told whose page `showed` a version, but it is not next.
fn outdated<T>(showed: &str, now: &str) -> Result<T, Refused> {
    Err(Refused::Outdated(format!(
        "The page showed {showed}, but {now}. Load the page again."
    )))
}

#[tokio::test]
async fn a_release_of_another_version_than_shown_merges_nothing() {
    let d = dir("shown-release");
    let s = store(&d);
    let r = project();
    let (sites, at) = (r.sites(), setup(true));
    let release = |kind, shown| release_bump(&sites, &at, &s, key(ALICE), kind, shown);
    pressed(&r, &at, &s, &Press::Release { version: None }, 1000)
        .await
        .unwrap();
    let kept = s.releases("acme-web").unwrap();
    let wrote = r.wrote();
    let now = "0.10.0 waits to be released";
    for (shown, said) in [
        ("0.9.3", "0.9.3"),
        ("0.11.0", "0.11.0"),
        ("0.10", "another version"),
        ("", "another version"),
        ("<b>", "another version"),
    ] {
        let got = release(Kind::Minor, Some(shown)).await;
        assert_eq!(got, outdated(said, now), "{shown}");
        assert!(workshop_sync::milestones::wants_a_pass(&got), "{shown}");
    }
    // A bump of the other kind keeps its own sentence.
    assert_eq!(
        release(Kind::Patch, Some("0.9.3")).await,
        Err(Refused::Conflict(
            "Another version bump waits to be released.".into()
        ))
    );
    assert_eq!(s.releases("acme-web").unwrap(), kept);
    assert_eq!(r.wrote(), wrote);
    let done = release(Kind::Minor, Some("0.10.0")).await.unwrap();
    assert_eq!(done.version, "0.10.0");
}

/// An automatic bump that gained a ticket is closed by a press, but not by
/// one whose page showed another version.
#[tokio::test]
async fn a_release_of_another_version_than_shown_closes_no_bump() {
    let d = dir("shown-gained");
    let s = store(&d);
    let r = finished();
    keep(&r.sites(), &rolling(), &s, 1000).await.unwrap();
    r.ticket(60, "feat: late", Some(2), None);
    let (sites, at, wrote) = (r.sites(), rolling(), r.wrote());
    let got = release_bump(&sites, &at, &s, key(ALICE), Kind::Minor, Some("0.9.3")).await;
    assert_eq!(got, outdated("0.9.3", "0.10.0 waits to be released"));
    assert_eq!(r.wrote(), wrote);
    // It is told before the pull request is read: this one is closed.
    r.close_pull(pull(&r));
    let got = release_bump(&sites, &at, &s, key(ALICE), Kind::Minor, Some("0.9.3")).await;
    assert_eq!(got, outdated("0.9.3", "0.10.0 waits to be released"));
}

#[tokio::test]
async fn a_prepare_of_another_version_than_shown_opens_nothing() {
    let d = dir("shown-prepare");
    let s = store(&d);
    let r = project();
    let at = setup(true);
    let patch = |v: &str| Press::Patch {
        version: Some(v.to_owned()),
    };
    let minor = |v: &str| Press::Release {
        version: Some(v.to_owned()),
    };
    for (what, showed, now) in [
        (patch("0.9.2"), "0.9.2", "0.9.3"),
        (patch("0.10.0"), "0.10.0", "0.9.3"),
        (minor("0.9.3"), "0.9.3", "0.10.0"),
        (minor("0.10"), "another version", "0.10.0"),
    ] {
        let got = pressed(&r, &at, &s, &what, 1000).await;
        let now = format!("the next release is {now}");
        assert_eq!(got, outdated(showed, &now), "{what:?}");
    }
    assert!(r.wrote().is_empty(), "{:?}", r.wrote());
    assert_eq!(s.releases("acme-web").unwrap().pending, None);
    let done = pressed(&r, &at, &s, &patch("0.9.3"), 1000).await.unwrap();
    assert_eq!(done.pending.unwrap().version, "0.9.3");
}
