//! The milestones of a managed factory, against GitHub held in memory: what a
//! pass makes and moves, what a press writes and as whom, and the tag after
//! a merge, a restart between them included.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use queue::milestone::{Closed, Version, history, next_name, title};
use testing::TestDir;
use workshop::milestones::{
    As, Base, Bump, Buttons, Done, Epic, Forge, Kind, Lineup, Milestone, Press, Pull, READ_MARGIN,
    Refilled, Refused, Setup, Target, keep, keep_with, press, view,
};
use workshop::store::Store;

const APP: &str = "app";
const PERSON: &str = "gho_person";

/// A write, as who made it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Wrote {
    Made {
        who: String,
        title: String,
    },
    Edited {
        who: String,
        number: u64,
        title: Option<String>,
        open: Option<bool>,
    },
    Placed {
        who: String,
        issue: u64,
        milestone: u64,
    },
    Bumped {
        who: String,
        base: String,
        bump: Bump,
    },
    Tagged {
        tag: String,
        sha: String,
    },
}

#[derive(Default)]
struct Hub {
    /// How many placements GitHub takes before its rate limit refuses the
    /// rest; None: no limit.
    places_left: Option<usize>,
    milestones: Vec<Milestone>,
    tags: Vec<String>,
    epics: Vec<Epic>,
    /// What a recent read gave, when it differs from GitHub now: the
    /// sync's read, before an edit made in GitHub.
    recent: Option<Vec<Epic>>,
    closed: Vec<Closed>,
    closed_in: Vec<(u64, u64, String)>,
    files: Vec<(String, String)>,
    pulls: Vec<(u64, Pull)>,
    wrote: Vec<Wrote>,
    /// The `since` of every read of closed issues.
    read_since: Vec<i64>,
    /// What happens while the next read of closed issues waits on GitHub:
    /// a press landing in the middle of a pass.
    during_closed: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
    /// Bumps yield once before they write, as a call to GitHub does.
    bump_yields: bool,
}

/// The most closed issues one read gives: `Gh` reads 10 pages of 100.
const CLOSED_MAX: usize = 1000;

#[derive(Default)]
struct Fake(Mutex<Hub>);

fn who(w: As<'_>) -> String {
    match w {
        As::App => APP.to_owned(),
        As::Person(t) => t.to_owned(),
    }
}

/// A milestone the App made, as a pass makes them.
fn made(title: impl Into<String>) -> Wrote {
    Wrote::Made {
        who: APP.to_owned(),
        title: title.into(),
    }
}

impl Fake {
    fn hub(&self) -> std::sync::MutexGuard<'_, Hub> {
        self.0.lock().unwrap()
    }
    fn wrote(&self) -> Vec<Wrote> {
        self.hub().wrote.clone()
    }
}

impl Forge for Fake {
    async fn milestones(&self, _: &str) -> Result<Vec<Milestone>, String> {
        Ok(self.hub().milestones.clone())
    }
    async fn tags(&self, _: &str) -> Result<Vec<String>, String> {
        Ok(self.hub().tags.clone())
    }
    async fn epics(&self, _: &str) -> Result<Vec<Epic>, String> {
        Ok(self.hub().epics.clone())
    }
    async fn recent_epics(&self, _: &str) -> Result<Vec<Epic>, String> {
        let h = self.hub();
        Ok(h.recent.clone().unwrap_or_else(|| h.epics.clone()))
    }
    /// GitHub's `since` is the time of last change, which here is the close:
    /// a placed issue counts again only once a read starts before its close.
    /// More than [`CLOSED_MAX`] is refused, as `Gh`'s list refuses more pages
    /// than it reads.
    async fn closed(&self, _: &str, since: i64) -> Result<Vec<Closed>, String> {
        let during = self.hub().during_closed.take();
        if let Some(during) = during {
            during.await;
        }
        let mut h = self.hub();
        h.read_since.push(since);
        let got: Vec<Closed> = h
            .closed
            .iter()
            .filter(|c| c.closed_at >= since)
            .cloned()
            .collect();
        if got.len() > CLOSED_MAX {
            return Err("the list of closed issues gave more than 10 pages".into());
        }
        Ok(got)
    }
    async fn closed_in(&self, _: &str, m: u64) -> Result<Vec<(u64, String)>, String> {
        Ok(self
            .hub()
            .closed_in
            .iter()
            .filter(|(of, _, _)| *of == m)
            .map(|(_, n, t)| (*n, t.clone()))
            .collect())
    }
    async fn make_milestone(&self, w: As<'_>, _: &str, title: &str) -> Result<u64, String> {
        let mut h = self.hub();
        let number = h.milestones.len() as u64 + 1;
        h.milestones.push(Milestone {
            number,
            title: title.to_owned(),
            open: true,
            open_issues: 0,
            closed_issues: 0,
        });
        h.wrote.push(Wrote::Made {
            who: who(w),
            title: title.to_owned(),
        });
        Ok(number)
    }
    async fn edit_milestone(
        &self,
        w: As<'_>,
        _: &str,
        number: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> Result<(), String> {
        let mut h = self.hub();
        let m = h
            .milestones
            .iter_mut()
            .find(|m| m.number == number)
            .ok_or("no such milestone")?;
        if let Some(t) = title {
            m.title = t.to_owned();
        }
        if let Some(o) = open {
            m.open = o;
        }
        h.wrote.push(Wrote::Edited {
            who: who(w),
            number,
            title: title.map(str::to_owned),
            open,
        });
        Ok(())
    }
    async fn set_milestone(
        &self,
        w: As<'_>,
        _: &str,
        issue: u64,
        milestone: u64,
    ) -> Result<(), String> {
        let mut h = self.hub();
        if let Some(left) = h.places_left.as_mut() {
            if *left == 0 {
                return Err(format!(
                    "{}: try again at 12:00",
                    github_client::limit::SPENT
                ));
            }
            *left -= 1;
        }
        for c in h.closed.iter_mut().filter(|c| c.number == issue) {
            c.in_milestone = true;
        }
        h.wrote.push(Wrote::Placed {
            who: who(w),
            issue,
            milestone,
        });
        Ok(())
    }
    async fn base(&self, _: &str, paths: &[String]) -> Result<Base, String> {
        let h = self.hub();
        Ok(Base {
            branch: "main".to_owned(),
            sha: "base-sha".to_owned(),
            files: h
                .files
                .iter()
                .filter(|(p, _)| paths.contains(p))
                .cloned()
                .collect(),
        })
    }
    async fn open_bump(
        &self,
        token: &str,
        _: &str,
        base: &Base,
        bump: &Bump,
    ) -> Result<u64, String> {
        let yields = self.hub().bump_yields;
        if yields {
            tokio::task::yield_now().await;
        }
        let mut h = self.hub();
        let number = 100 + h.pulls.len() as u64;
        h.pulls.push((
            number,
            Pull {
                open: true,
                ..Pull::default()
            },
        ));
        h.wrote.push(Wrote::Bumped {
            who: token.to_owned(),
            base: base.sha.clone(),
            bump: bump.clone(),
        });
        Ok(number)
    }
    async fn pull(&self, _: &str, number: u64) -> Result<Pull, String> {
        self.hub()
            .pulls
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, p)| p.clone())
            .ok_or_else(|| "no such pull request".to_owned())
    }
    async fn tag(&self, _: &str, tag: &str, sha: &str) -> Result<(), String> {
        let mut h = self.hub();
        h.tags.push(tag.to_owned());
        h.wrote.push(Wrote::Tagged {
            tag: tag.to_owned(),
            sha: sha.to_owned(),
        });
        Ok(())
    }
}

fn only_plan(v: &str) -> Buttons {
    Buttons {
        plan: Some(v.to_owned()),
        ..Buttons::default()
    }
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
        }),
        obeya: false,
        control: None,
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

fn open(number: u64, title: &str, open_issues: u64) -> Milestone {
    Milestone {
        number,
        title: title.to_owned(),
        open: true,
        open_issues,
        closed_issues: 2,
    }
}

/// A project at 0.9.2 with its current 0.9 and next 0.10.
fn project() -> Fake {
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    let f = Fake::default();
    {
        let mut h = f.hub();
        h.tags = vec!["v0.9.0".into(), "v0.9.1".into(), "v0.9.2".into()];
        h.milestones = vec![open(1, &current, 1), open(2, &next, 0)];
        h.files = vec![(
            "Cargo.toml".to_owned(),
            "[workspace.package]\nversion = \"0.9.2\"\n".to_owned(),
        )];
        h.epics = vec![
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
        ];
        h.closed_in = vec![(1, 7, "fix: a crash".into()), (2, 50, "In the next".into())];
    }
    f
}

#[tokio::test]
async fn there_is_always_a_current_and_a_next() {
    let d = dir("always");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    assert_eq!(f.wrote(), vec![made(current.clone()), made(next.clone())]);
    assert_eq!(got.current.unwrap().title, current);
    assert_eq!(got.next.unwrap().title, next);
    // A second pass makes nothing more.
    keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert_eq!(f.wrote().len(), 2);
}

/// Merges the pending release's pull request, as a person does.
fn merge(f: &Fake) {
    f.hub().pulls[0].1 = Pull {
        open: false,
        merged: true,
        merge_sha: Some("merge-sha".into()),
        merged_by: Some("bob".into()),
    };
}

/// The versions of the milestones open in `f`, in their order.
fn open_versions(f: &Fake) -> Vec<String> {
    f.hub()
        .milestones
        .iter()
        .filter(|m| m.open)
        .map(|m| {
            queue::milestone::parse_title(&m.title)
                .unwrap()
                .0
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn a_project_without_a_release_tag_starts_at_0_1() {
    let d = dir("untagged");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["nightly".into()];
    f.hub().files = vec![(
        "Cargo.toml".to_owned(),
        "[package]\nversion = \"0.0.0\"\n".to_owned(),
    )];
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    let first = named(&[], "0.1.0");
    let second = named(std::slice::from_ref(&first), "0.2.0");
    assert_eq!(f.wrote(), vec![made(first.clone()), made(second.clone())]);
    assert_eq!(got.latest, None);
    assert_eq!(got.current, None);
    assert_eq!(got.next.as_ref().unwrap().title, first);
    assert_eq!(got.later[0].title, second);
    // No patch before the first release, and 0.1.0 is a minor.
    assert_eq!(got.buttons.patch, None);
    assert_eq!(got.buttons.minor.as_deref(), Some("0.1.0"));
    assert_eq!(got.buttons.major.as_deref(), Some("1.0.0"));
    // A second pass makes, closes and tags nothing.
    f.hub().wrote.clear();
    keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    let patch = press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 1150).await;
    assert!(
        matches!(patch, Err(Refused::Conflict(ref w)) if w.contains("no release yet")),
        "{patch:?}"
    );
    // The first release press makes 0.1.0.
    press(&f, &setup(true), &s, "alice", PERSON, &Press::Release, 1200)
        .await
        .unwrap();
    let wrote = f.wrote();
    let [Wrote::Bumped { bump, .. }] = wrote.as_slice() else {
        panic!("{wrote:?}");
    };
    assert_eq!(bump.title, "release v0.1.0");
    assert_eq!(bump.files[0].1, "[package]\nversion = \"0.1.0\"\n");
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((kept.version.as_str(), kept.kind), ("0.1.0", Kind::Minor));
    // Once merged it is tagged, 0.1 is current and 0.2 stays next.
    merge(&f);
    f.hub().wrote.clear();
    let got = keep(&f, &setup(true), &s, 1300).await.unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Tagged {
            tag: "v0.1.0".into(),
            sha: "merge-sha".into()
        }]
    );
    assert_eq!(got.current.unwrap().title, first);
    assert_eq!(got.next.unwrap().title, second);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.1.1"));
}

#[tokio::test]
async fn with_obeya_a_project_without_a_release_tag_has_no_live_release() {
    let d = dir("untagged-obeya");
    let s = store(&d);
    let f = Fake::default();
    let got = keep(&f, &with_obeya(), &s, 1000).await.unwrap();
    assert_eq!(open_versions(&f), ["0.1.0", "0.2.0", "0.3.0"]);
    assert_eq!(got.current, None);
    let r = workshop::obeya::releases_of(&got).unwrap();
    assert_eq!(r.slots.live, None);
    assert_eq!(
        (r.slots.current, r.slots.next, r.slots.backlog),
        (v("0.1.0"), v("0.2.0"), v("0.3.0"))
    );
    // Nothing rolls until 0.1.0 is out.
    f.hub().wrote.clear();
    keep(&f, &with_obeya(), &s, 1100).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // The first release: 0.1 is live, the backlog moves up to 0.4 under its
    // name and 0.3 is the new next.
    f.hub().tags.push("v0.1.0".into());
    let backlog = f.hub().milestones[2].title.clone();
    keep(&f, &with_obeya(), &s, 1200).await.unwrap();
    let mut open = open_versions(&f);
    open.sort_by_key(|o| v(o));
    assert_eq!(open, ["0.1.0", "0.2.0", "0.3.0", "0.4.0"]);
    let moved = &f.hub().milestones[2].title;
    assert_eq!(
        moved.split_once(' ').unwrap().1,
        backlog.split_once(' ').unwrap().1
    );
    assert!(moved.starts_with("0.4 "), "{moved}");
}

#[tokio::test]
async fn a_prerelease_makes_its_minor_current_and_offers_no_release_press() {
    let d = dir("beta");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.31.0".into(), "v0.32.0".into(), "v1.0.0-beta.9".into()];
    f.hub().files = vec![(
        "Cargo.toml".to_owned(),
        "[package]\nversion = \"1.0.0-beta.9\"\n".to_owned(),
    )];
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    let current = named(&[], "1.0.0");
    let next = named(std::slice::from_ref(&current), "1.1.0");
    assert_eq!(f.wrote(), vec![made(current.clone()), made(next.clone())]);
    assert_eq!(got.latest.as_deref(), Some("1.0.0-beta.9"));
    assert_eq!(got.current.unwrap().version, "1.0");
    assert_eq!(got.next.unwrap().version, "1.1");
    // It makes its own releases: no patch, minor or major, only planning.
    assert!(got.own_releases);
    assert_eq!(got.buttons, only_plan("1.2"));
    f.hub().wrote.clear();
    for p in [
        Press::Patch,
        Press::Release,
        Press::Major {
            confirm: "2.0.0".into(),
        },
    ] {
        let r = press(&f, &setup(true), &s, "alice", PERSON, &p, 1100).await;
        assert!(
            matches!(r, Err(Refused::Conflict(ref w)) if w.contains("its own releases")),
            "{p:?}: {r:?}"
        );
    }
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert_eq!(s.releases("acme-web").unwrap().pending, None);
    // Its own final 1.0.0 moves no milestone, and its releases are then
    // industry's to press again.
    f.hub().tags.push("v1.0.0".into());
    let got = keep(&f, &setup(true), &s, 1200).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert!(!got.own_releases);
    assert_eq!(got.current.unwrap().title, current);
    assert_eq!(got.buttons.patch.as_deref(), Some("1.0.1"));
    assert_eq!(got.buttons.minor.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn milestones_left_at_the_old_minor_close_when_a_prerelease_passes_them() {
    let d = dir("beta-close");
    let s = store(&d);
    let f = Fake::default();
    let old = named(&[], "0.32.0");
    let older = named(std::slice::from_ref(&old), "0.33.0");
    f.hub().tags = vec!["v0.32.0".into(), "v1.0.0-beta.1".into()];
    f.hub().milestones = vec![open(1, &old, 0), open(2, &older, 0)];
    keep(&f, &setup(true), &s, 1000).await.unwrap();
    assert_eq!(open_versions(&f), ["1.0.0", "1.1.0"]);
}

#[tokio::test]
async fn a_closed_bug_joins_the_current_milestone() {
    let d = dir("bug");
    let s = store(&d);
    let f = project();
    // The first pass says when industry started: what closed before stays.
    keep(&f, &setup(true), &s, 1000).await.unwrap();
    f.hub().closed = vec![
        Closed {
            number: 8,
            title: "fix: a typo".into(),
            completed: true,
            closed_at: 1200,
            ..Closed::default()
        },
        Closed {
            number: 9,
            title: "feat: a page".into(),
            completed: true,
            closed_at: 1200,
            ..Closed::default()
        },
        Closed {
            number: 3,
            title: "fix: long ago".into(),
            completed: true,
            closed_at: 10,
            ..Closed::default()
        },
    ];
    keep(&f, &setup(true), &s, 1300).await.unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Placed {
            who: APP.into(),
            issue: 8,
            milestone: 1
        }]
    );
}

#[tokio::test]
async fn the_closed_read_starts_after_the_last_one_and_stays_under_the_page_cap() {
    let d = dir("cursor");
    let s = store(&d);
    let f = project();
    keep(&f, &setup(true), &s, 1000).await.unwrap();
    // A busy factory: 100 bugs close between passes, far more in all than
    // one read can hold. Each pass reads from the last one, less the margin.
    let gap = 2 * READ_MARGIN;
    for pass in 1..=15 {
        let at = 1000 + pass * gap;
        {
            let mut h = f.hub();
            for i in 0..100 {
                let number = 1000 + (pass as u64) * 100 + i;
                h.closed.push(Closed {
                    number,
                    title: format!("fix: crash {number}"),
                    completed: true,
                    closed_at: at - 1,
                    ..Closed::default()
                });
            }
        }
        keep(&f, &setup(true), &s, at)
            .await
            .unwrap_or_else(|e| panic!("pass {pass}: {e}"));
        assert_eq!(
            f.hub().read_since.last(),
            Some(&(1000 + (pass - 1) * gap - READ_MARGIN).max(1000)),
            "pass {pass}"
        );
    }
    let placed = f
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Placed { .. }))
        .count();
    assert_eq!(placed, 1500);
    // An issue closed before industry started still stays where it is, a
    // read from before `since` or not.
    f.hub().closed.push(Closed {
        number: 3,
        title: "fix: long ago".into(),
        completed: true,
        closed_at: 999,
        ..Closed::default()
    });
    keep(&f, &setup(true), &s, 1000 + 16 * gap).await.unwrap();
    assert_eq!(
        f.wrote()
            .iter()
            .filter(|w| matches!(w, Wrote::Placed { .. }))
            .count(),
        1500
    );
}

#[tokio::test]
async fn pulling_an_epic_in_moves_it_and_its_parts_as_the_person() {
    let d = dir("pull");
    let f = project();
    let said = press(
        &f,
        &setup(false),
        &store(&d),
        "alice",
        PERSON,
        &Press::Pull {
            epic: 40,
            into: Target::Next,
        },
        1000,
    )
    .await
    .unwrap();
    let placed = |issue| Wrote::Placed {
        who: PERSON.into(),
        issue,
        milestone: 2,
    };
    assert_eq!(f.wrote(), vec![placed(40), placed(41), placed(42)]);
    assert!(said.contains("#40"), "{said}");
    let refused = press(
        &f,
        &setup(false),
        &store(&d),
        "alice",
        PERSON,
        &Press::Pull {
            epic: 41,
            into: Target::Next,
        },
        1000,
    )
    .await;
    assert!(matches!(refused, Err(Refused::Conflict(_))));
}

/// A press acts on the epics as GitHub holds them now, not on a recent read
/// that predates an edit made in GitHub; the background pass may use that
/// read.
#[tokio::test]
async fn a_press_reads_the_epics_fresh_after_a_recent_read() {
    let d = dir("pull-fresh");
    let f = project();
    // The recent read is from before a person added #42 to the epic.
    f.hub().recent = Some(vec![Epic {
        number: 40,
        title: "An epic".into(),
        milestone: None,
        parts: vec![41],
    }]);
    keep(&f, &setup(false), &store(&d), 1000).await.unwrap();
    f.hub().wrote.clear();
    press(
        &f,
        &setup(false),
        &store(&d),
        "alice",
        PERSON,
        &Press::Pull {
            epic: 40,
            into: Target::Next,
        },
        1000,
    )
    .await
    .unwrap();
    let placed = |issue| Wrote::Placed {
        who: PERSON.into(),
        issue,
        milestone: 2,
    };
    assert_eq!(f.wrote(), vec![placed(40), placed(41), placed(42)]);
}

#[tokio::test]
async fn a_major_only_on_a_persons_press() {
    let d = dir("major");
    let s = store(&d);
    let f = project();
    // A pass never makes a major.
    keep(&f, &setup(true), &s, 1000).await.unwrap();
    assert!(f.wrote().is_empty());
    let next = f.hub().milestones[1].title.clone();
    let wrong = press(
        &f,
        &setup(true),
        &s,
        "alice",
        PERSON,
        &Press::Major {
            confirm: "0.10.0".into(),
        },
        1000,
    )
    .await;
    assert!(
        matches!(wrong, Err(Refused::Conflict(ref w)) if w.contains("1.0.0")),
        "{wrong:?}"
    );
    assert!(f.wrote().is_empty());
    press(
        &f,
        &setup(true),
        &s,
        "alice",
        PERSON,
        &Press::Major {
            confirm: "1.0.0".into(),
        },
        1000,
    )
    .await
    .unwrap();
    let renamed = next.replacen("0.10", "1.0", 1);
    assert_eq!(
        f.wrote(),
        vec![Wrote::Edited {
            who: PERSON.into(),
            number: 2,
            title: Some(renamed.clone()),
            open: None
        }]
    );
    // The major counts as the next one: nothing is made beside it.
    let got = keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert_eq!(got.next.unwrap().title, renamed);
    assert_eq!(f.wrote().len(), 1);
    assert_eq!(got.buttons.major, None);
    assert_eq!(got.buttons.minor.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_release_press_opens_a_bump_pull_request_as_the_person() {
    let d = dir("bump");
    let s = store(&d);
    let f = project();
    let said = press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 1000)
        .await
        .unwrap();
    assert!(said.contains("#100"), "{said}");
    let wrote = f.wrote();
    let [Wrote::Bumped { who, base, bump }] = wrote.as_slice() else {
        panic!("{wrote:?}");
    };
    assert_eq!(who, PERSON);
    assert_eq!(base, "base-sha");
    assert_eq!(bump.branch, "release-v0.9.3");
    assert_eq!(bump.title, "release v0.9.3");
    assert_eq!(
        bump.files,
        vec![(
            "Cargo.toml".to_owned(),
            "[workspace.package]\nversion = \"0.9.3\"\n".to_owned()
        )]
    );
    assert!(bump.body.contains("#7 fix: a crash"), "{}", bump.body);
    assert!(bump.body.contains("@alice"), "{}", bump.body);
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(
        (kept.version.as_str(), kept.kind, kept.pull),
        ("0.9.3", Kind::Patch, 100)
    );
    assert_eq!(kept.pressed_by, "alice");
    // Nothing merges on its own, and a second press waits for the first.
    let again = press(&f, &setup(true), &s, "bob", PERSON, &Press::Patch, 1001).await;
    assert!(
        matches!(again, Err(Refused::Conflict(ref w)) if w.contains("#100")),
        "{again:?}"
    );
    let shown = keep(&f, &setup(true), &s, 1002).await.unwrap();
    assert_eq!(shown.buttons, only_plan("0.11"));
    assert_eq!(shown.pending.unwrap().pull, 100);
    assert!(!f.wrote().iter().any(|w| matches!(w, Wrote::Tagged { .. })));
}

#[tokio::test]
async fn a_press_during_a_pass_is_kept() {
    let d = dir("press-in-pass");
    let s = Arc::new(store(&d));
    let f = Arc::new(project());
    keep(&*f, &setup(true), &s, 1000).await.unwrap();
    // The pass reads the releases, then a person presses for a patch while
    // it reads the closed issues, then it writes where the next read starts.
    {
        let (f2, s2) = (Arc::clone(&f), Arc::clone(&s));
        f.hub().during_closed = Some(Box::pin(async move {
            let at = setup(true);
            press(&*f2, &at, &s2, "alice", PERSON, &Press::Patch, 1100)
                .await
                .unwrap();
        }));
    }
    let shown = keep(&*f, &setup(true), &s, 1100).await.unwrap();
    assert!(f.hub().during_closed.is_none(), "the press ran");
    let r = s.releases("acme-web").unwrap();
    assert_eq!(r.pending.as_ref().map(|p| p.pull), Some(100));
    assert_eq!(r.read_from, Some(1100));
    assert_eq!(shown.pending.map(|p| p.pull), Some(100));
    // The pass after it still follows the bump.
    f.hub().pulls[0].1 = Pull {
        open: false,
        merged: true,
        merge_sha: Some("merge-sha".into()),
        merged_by: Some("bob".into()),
    };
    keep(&*f, &setup(true), &s, 1200).await.unwrap();
    assert!(f.wrote().contains(&Wrote::Tagged {
        tag: "v0.9.3".into(),
        sha: "merge-sha".into()
    }));
}

#[tokio::test]
async fn two_presses_at_once_open_one_bump() {
    let d = dir("two-presses");
    let s = store(&d);
    let f = project();
    f.hub().bump_yields = true;
    let at = setup(true);
    let (a, b) = tokio::join!(
        press(&f, &at, &s, "alice", PERSON, &Press::Patch, 1000),
        press(&f, &at, &s, "bob", PERSON, &Press::Release, 1000),
    );
    assert!(a.is_ok(), "{a:?}");
    assert!(
        matches!(b, Err(Refused::Conflict(ref w)) if w.contains("another release press")),
        "{b:?}"
    );
    let bumps = f
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Bumped { .. }))
        .count();
    assert_eq!(bumps, 1);
    assert_eq!(s.releases("acme-web").unwrap().pending.unwrap().pull, 100);
    // Once the first is handled, the next press is refused for its pull
    // request, not for the one in hand.
    let again = press(&f, &setup(true), &s, "bob", PERSON, &Press::Release, 1001).await;
    assert!(
        matches!(again, Err(Refused::Conflict(ref w)) if w.contains("#100")),
        "{again:?}"
    );
}

#[tokio::test]
async fn the_minor_waits_for_its_open_issues() {
    let d = dir("minor-waits");
    let f = project();
    f.hub().milestones[1].open_issues = 3;
    let r = press(
        &f,
        &setup(true),
        &store(&d),
        "alice",
        PERSON,
        &Press::Release,
        1000,
    )
    .await;
    assert!(
        matches!(r, Err(Refused::Conflict(ref w)) if w.contains("3 open issues")),
        "{r:?}"
    );
    assert!(f.wrote().is_empty());
}

#[tokio::test]
async fn the_tag_follows_a_merge_after_a_restart() {
    let d = dir("restart");
    let f = project();
    {
        let s = store(&d);
        press(&f, &setup(true), &s, "alice", PERSON, &Press::Release, 1000)
            .await
            .unwrap();
    }
    // Workshop restarts: a new store on the same file. Meanwhile a person
    // merged the pull request.
    f.hub().pulls[0].1 = Pull {
        open: false,
        merged: true,
        merge_sha: Some("merge-sha".into()),
        merged_by: Some("bob".into()),
    };
    let s = store(&d);
    let before = f.wrote().len();
    let got = keep(&f, &setup(true), &s, 2000).await.unwrap();
    let after = f.wrote()[before..].to_vec();
    assert_eq!(
        after[0],
        Wrote::Tagged {
            tag: "v0.10.0".into(),
            sha: "merge-sha".into()
        }
    );
    // 0.10 is the current one now: 0.9 closes and a new next is made.
    assert_eq!(
        after[1],
        Wrote::Edited {
            who: APP.into(),
            number: 1,
            title: None,
            open: Some(false)
        }
    );
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    assert_eq!(after[2], made(named(&titles[..2], "0.11.0")));
    assert_eq!(got.current.unwrap().version, "0.10");
    assert_eq!(got.next.unwrap().version, "0.11");
    let r = s.releases("acme-web").unwrap();
    assert_eq!(r.pending, None);
    assert_eq!(r.done[0].pressed_by, "alice");
    assert_eq!(r.done[0].merged_by.as_deref(), Some("bob"));
    assert_eq!(r.done[0].kind, Kind::Minor);
    // The next pass tags nothing again.
    keep(&f, &setup(true), &s, 2100).await.unwrap();
    let tags = f
        .wrote()
        .iter()
        .filter(|w| matches!(w, Wrote::Tagged { .. }))
        .count();
    assert_eq!(tags, 1);
}

#[tokio::test]
async fn a_pull_request_closed_unmerged_tags_nothing() {
    let d = dir("closed");
    let s = store(&d);
    let f = project();
    press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 1000)
        .await
        .unwrap();
    f.hub().pulls[0].1.open = false;
    let got = keep(&f, &setup(true), &s, 2000).await.unwrap();
    assert!(!f.wrote().iter().any(|w| matches!(w, Wrote::Tagged { .. })));
    assert_eq!(got.pending, None);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.3"));
    // The same version can be pressed again: a new pull request on the same
    // branch, which `Gh` moves when it is left from the closed one.
    let said = press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 2100)
        .await
        .unwrap();
    assert!(said.contains("#101"), "{said}");
    let branches: Vec<String> = f
        .wrote()
        .iter()
        .filter_map(|w| match w {
            Wrote::Bumped { bump, .. } => Some(bump.branch.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(branches, ["release-v0.9.3", "release-v0.9.3"]);
    assert_eq!(s.releases("acme-web").unwrap().pending.unwrap().pull, 101);
}

#[tokio::test]
async fn a_factory_without_release_settings_shows_no_buttons() {
    let d = dir("no-release");
    let s = store(&d);
    let f = project();
    let got = keep(&f, &setup(false), &s, 1000).await.unwrap();
    // Planning a later release makes no release, so it needs no settings.
    assert_eq!(got.buttons, only_plan("0.11"));
    // The milestones are still there, and an epic can still be pulled in.
    assert!(got.current.is_some() && got.next.is_some());
    assert_eq!(got.epics.len(), 1);
    for p in [
        Press::Patch,
        Press::Release,
        Press::Major {
            confirm: "1.0.0".into(),
        },
    ] {
        let r = press(&f, &setup(false), &s, "alice", PERSON, &p, 1000).await;
        assert!(
            matches!(r, Err(Refused::Conflict(ref w)) if w.contains("[release]")),
            "{r:?}"
        );
    }
    assert!(f.wrote().is_empty());
}

#[test]
fn the_view_shows_epics_in_neither_and_each_milestone_s_own() {
    let f = project();
    let h = f.hub();
    let got = view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
    assert_eq!(got.latest.as_deref(), Some("0.9.2"));
    assert_eq!(
        got.epics.iter().map(|e| e.number).collect::<Vec<_>>(),
        vec![40]
    );
    assert_eq!(got.next.as_ref().unwrap().epics[0].number, 50);
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.3"));
    assert_eq!(got.buttons.minor.as_deref(), Some("0.10.0"));
    assert_eq!(got.buttons.major.as_deref(), Some("1.0.0"));
}

#[test]
fn a_press_reads_as_the_page_sends_it() {
    let p = |s: &str| serde_json::from_str::<Press>(s);
    assert_eq!(p(r#"{"action":"patch"}"#).unwrap(), Press::Patch);
    assert_eq!(p(r#"{"action":"release"}"#).unwrap(), Press::Release);
    assert_eq!(
        p(r#"{"action":"pull","epic":4,"into":"current"}"#).unwrap(),
        Press::Pull {
            epic: 4,
            into: Target::Current
        }
    );
    assert_eq!(
        p(r#"{"action":"major","confirm":"1.0.0"}"#).unwrap(),
        Press::Major {
            confirm: "1.0.0".into()
        }
    );
    for bad in [
        r#"{"action":"merge"}"#,
        r#"{"action":"pull","epic":4,"into":"later"}"#,
        r#"{"action":"major"}"#,
        r#"{}"#,
    ] {
        assert!(p(bad).is_err(), "{bad}");
    }
}

// --- Later milestones and the target (spec 2026-11-12-release-target.md) ---

/// [`project`] with a later 0.11 planned, holding epic 60.
fn with_later() -> Fake {
    let f = project();
    {
        let mut h = f.hub();
        let titles: Vec<String> = h.milestones.iter().map(|m| m.title.clone()).collect();
        let later = named(&titles, "0.11.0");
        h.milestones.push(open(3, &later, 2));
        h.epics.push(Epic {
            number: 60,
            title: "Wanted soon".into(),
            milestone: Some(3),
            parts: vec![61],
        });
    }
    f
}

#[tokio::test]
async fn a_person_plans_a_later_release_as_themselves() {
    let d = dir("plan");
    let s = store(&d);
    let f = project();
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    let said = press(&f, &setup(false), &s, "alice", PERSON, &Press::Plan, 1000)
        .await
        .unwrap();
    let later = named(&titles, "0.11.0");
    assert_eq!(
        f.wrote(),
        vec![Wrote::Made {
            who: PERSON.into(),
            title: later.clone()
        }]
    );
    assert!(said.contains(&later), "{said}");
    // A pass keeps it, makes nothing beside it, and shows it after the next.
    let got = keep(&f, &setup(false), &s, 1100).await.unwrap();
    assert_eq!(f.wrote().len(), 1);
    assert_eq!(
        got.later
            .iter()
            .map(|m| m.title.clone())
            .collect::<Vec<_>>(),
        vec![later]
    );
    assert_eq!(got.buttons.plan.as_deref(), Some("0.12"));
}

#[tokio::test]
async fn a_dropped_later_release_is_opened_again_not_made_twice() {
    let d = dir("plan-again");
    let s = store(&d);
    let f = project();
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    let later = named(&titles, "0.11.0");
    f.hub().milestones.push(Milestone {
        open: false,
        ..open(3, &later, 0)
    });
    press(&f, &setup(false), &s, "alice", PERSON, &Press::Plan, 1000)
        .await
        .unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Edited {
            who: PERSON.into(),
            number: 3,
            title: None,
            open: Some(true)
        }]
    );
}

#[tokio::test]
async fn an_epic_is_pulled_into_a_later_release_and_moved_between_them() {
    let d = dir("pull-later");
    let s = store(&d);
    let f = with_later();
    let pull = |epic, into| Press::Pull { epic, into };
    press(
        &f,
        &setup(false),
        &s,
        "alice",
        PERSON,
        &pull(40, Target::Milestone(3)),
        1000,
    )
    .await
    .unwrap();
    press(
        &f,
        &setup(false),
        &s,
        "alice",
        PERSON,
        &pull(60, Target::Next),
        1000,
    )
    .await
    .unwrap();
    let placed = |issue, milestone| Wrote::Placed {
        who: PERSON.into(),
        issue,
        milestone,
    };
    assert_eq!(
        f.wrote(),
        vec![
            placed(40, 3),
            placed(41, 3),
            placed(42, 3),
            placed(60, 2),
            placed(61, 2)
        ]
    );
    // Not into an old milestone, nor one of the project's own.
    f.hub().milestones.push(open(4, "0.8 Sorja Käki", 0));
    f.hub().milestones.push(open(5, "Q4 launch", 0));
    for m in [4, 5, 99] {
        let refused = press(
            &f,
            &setup(false),
            &s,
            "alice",
            PERSON,
            &pull(40, Target::Milestone(m)),
            1000,
        )
        .await;
        assert!(
            matches!(refused, Err(Refused::Conflict(_))),
            "{m}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn only_an_empty_later_release_can_be_dropped() {
    let d = dir("drop");
    let s = store(&d);
    let f = with_later();
    let drop = |milestone| Press::Drop { milestone };
    for (m, why) in [
        (1, "the current one"),
        (2, "the next one"),
        (3, "it holds issues"),
    ] {
        let refused = press(&f, &setup(false), &s, "alice", PERSON, &drop(m), 1000).await;
        assert!(
            matches!(refused, Err(Refused::Conflict(_))),
            "{why}: {refused:?}"
        );
    }
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    let empty = named(&titles, "0.12.0");
    f.hub().milestones.push(Milestone {
        closed_issues: 0,
        ..open(4, &empty, 0)
    });
    press(&f, &setup(false), &s, "alice", PERSON, &drop(4), 1000)
        .await
        .unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Edited {
            who: PERSON.into(),
            number: 4,
            title: None,
            open: Some(false)
        }]
    );
}

#[tokio::test]
async fn a_major_moves_the_later_releases_and_keeps_their_names() {
    let d = dir("major-later");
    let s = store(&d);
    let f = with_later();
    let (next, later) = {
        let h = f.hub();
        (h.milestones[1].title.clone(), h.milestones[2].title.clone())
    };
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    assert_eq!(
        got.renames,
        vec![("0.10".into(), "1.0".into()), ("0.11".into(), "1.1".into())]
    );
    let said = press(
        &f,
        &setup(true),
        &s,
        "alice",
        PERSON,
        &Press::Major {
            confirm: "1.0.0".into(),
        },
        1000,
    )
    .await
    .unwrap();
    let edited = |number, title: String| Wrote::Edited {
        who: PERSON.into(),
        number,
        title: Some(title),
        open: None,
    };
    let (next_to, later_to) = (
        next.replacen("0.10", "1.0", 1),
        later.replacen("0.11", "1.1", 1),
    );
    // The last one first, so a pass in between never reads it as the next.
    assert_eq!(
        f.wrote(),
        vec![edited(3, later_to.clone()), edited(2, next_to.clone())]
    );
    assert!(
        said.contains(&next_to) && said.contains(&later_to),
        "{said}"
    );
    let got = keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert_eq!(got.next.unwrap().title, next_to);
    assert_eq!(got.later[0].title, later_to);
    assert_eq!(f.wrote().len(), 2, "nothing made beside them");
}

#[test]
fn the_view_names_the_target_and_shows_later_releases() {
    let f = with_later();
    let mut h = f.hub();
    let got = view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
    // The current one has an open issue: patch work goes first.
    assert_eq!(got.target.as_deref(), Some(h.milestones[0].title.as_str()));
    assert_eq!(got.later.len(), 1);
    assert_eq!(got.later[0].epics[0].number, 60);
    assert_eq!(
        got.epics.iter().map(|e| e.number).collect::<Vec<_>>(),
        vec![40],
        "60 is in a shown milestone"
    );
    h.milestones[0].open_issues = 0;
    let got = view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
    // The next one has none open either: the later one is the target.
    assert_eq!(got.target.as_deref(), Some(h.milestones[2].title.as_str()));
    h.milestones[2].open_issues = 0;
    let got = view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
    assert_eq!(got.target, None);
}

#[test]
fn the_new_presses_read_as_the_page_sends_them() {
    let p = |s: &str| serde_json::from_str::<Press>(s);
    assert_eq!(p(r#"{"action":"plan"}"#).unwrap(), Press::Plan);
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

// --- With Obeya on: four milestones, the roll, strays and the refill ------

const CONTROL: u64 = 1;

fn with_obeya() -> Setup {
    Setup {
        obeya: true,
        control: Some(CONTROL),
        ..setup(true)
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
        read_from,
    }
}

fn titles(f: &Fake) -> Vec<(u64, String, bool)> {
    f.hub()
        .milestones
        .iter()
        .map(|m| (m.number, m.title.clone(), m.open))
        .collect()
}

/// A project at 0.9.0 whose pass with Obeya made live 0.9, current 0.10,
/// next 0.11 and the backlog 0.12, numbered 1 to 4.
async fn four(s: &Store) -> Fake {
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    keep_with(&f, &with_obeya(), s, 1000, None).await.unwrap();
    f.hub().wrote.clear();
    f
}

#[tokio::test]
async fn without_obeya_a_pass_is_as_it_was() {
    let d = dir("no-obeya");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    let l = lineup(&[(7, None)], 5000);
    let (got, refilled) = keep_with(&f, &setup(true), &s, 1000, Some(&l))
        .await
        .unwrap();
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    assert_eq!(f.wrote(), vec![made(current), made(next)]);
    assert_eq!(refilled, None);
    assert!(got.later.is_empty());
    // A release later: no roll, no backlog, no stray placed.
    f.hub().tags.push("v0.10.0".into());
    f.hub().wrote.clear();
    keep_with(&f, &setup(true), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert!(
        f.wrote().iter().all(|w| !matches!(
            w,
            Wrote::Placed { .. } | Wrote::Edited { title: Some(_), .. }
        )),
        "{:?}",
        f.wrote()
    );
    let kept = s.releases("acme-web").unwrap();
    assert_eq!((kept.refilled, kept.slots_at), (None, None));
    let stored = serde_json::to_value(s.releases("acme-web").unwrap()).unwrap();
    assert!(stored.get("refilled").is_none() && stored.get("slots_at").is_none());
}

#[tokio::test]
async fn with_obeya_there_are_live_current_next_and_a_backlog() {
    let d = dir("obeya-four");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    let (got, refilled) = keep_with(&f, &with_obeya(), &s, 1000, None).await.unwrap();
    assert_eq!(refilled, None);
    let made_titles: Vec<String> = f
        .wrote()
        .iter()
        .filter_map(|w| match w {
            Wrote::Made { who, title } if who == APP => Some(title.clone()),
            _ => None,
        })
        .collect();
    let versions: Vec<String> = made_titles
        .iter()
        .map(|t| queue::milestone::parse_title(t).unwrap().0.to_string())
        .collect();
    assert_eq!(versions, ["0.9.0", "0.10.0", "0.11.0", "0.12.0"]);
    assert_eq!(got.later.len(), 2);
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.refilled.as_deref(), Some("0.9.0"));
    assert_eq!(kept.slots_at, Some(1000));
    // The next pass makes nothing more.
    f.hub().wrote.clear();
    keep_with(&f, &with_obeya(), &s, 1100, None).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

#[tokio::test]
async fn a_release_rolls_the_backlog_up_under_its_name_and_makes_a_fresh_next() {
    let d = dir("obeya-roll");
    let s = store(&d);
    let f = four(&s).await;
    let before = titles(&f);
    let backlog = before[3].1.clone();
    let (_, name) = queue::milestone::parse_title(&backlog).unwrap();
    f.hub().tags.push("v0.10.0".into());
    let (_, refilled) = keep_with(&f, &with_obeya(), &s, 2000, Some(&lineup(&[], 1500)))
        .await
        .unwrap();
    assert_eq!(refilled, None, "no sync has read the rolled milestones yet");
    let retitled = queue::milestone::title(v("0.13.0"), &name);
    let wrote = f.wrote();
    assert_eq!(
        wrote[0],
        Wrote::Edited {
            who: APP.into(),
            number: 1,
            title: None,
            open: Some(false)
        },
        "live 0.9 closes once 0.10 is out"
    );
    assert_eq!(
        wrote[1],
        Wrote::Edited {
            who: APP.into(),
            number: 4,
            title: Some(retitled.clone()),
            open: None
        }
    );
    let Wrote::Made { who, title: fresh } = &wrote[2] else {
        panic!("{wrote:?}")
    };
    assert_eq!(who, APP);
    let (fresh_v, fresh_name) = queue::milestone::parse_title(fresh).unwrap();
    assert_eq!(fresh_v, v("0.12.0"));
    assert_ne!(fresh_name, name, "the new next takes a fresh name");
    assert_eq!(wrote.len(), 3, "{wrote:?}");
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.refilled.as_deref(), Some("0.9.0"), "not refilled yet");
    assert_eq!(kept.slots_at, Some(2000));
}

#[tokio::test]
async fn the_refill_waits_for_a_sync_after_the_roll_and_fills_next_once() {
    let d = dir("obeya-refill");
    let s = store(&d);
    let f = four(&s).await;
    // 0.10 shipped 2 tickets.
    f.hub().milestones[1].closed_issues = 2;
    f.hub().tags.push("v0.10.0".into());
    keep_with(&f, &with_obeya(), &s, 2000, None).await.unwrap();
    f.hub().wrote.clear();
    // The new next is milestone 5, at 0.12; the backlog is 4, now 0.13.
    let fresh = titles(&f)[4].clone();
    assert_eq!(fresh.0, 5);
    let tickets = [
        (30, Some("0.13.0")),
        (31, Some("0.13.0")),
        (32, Some("0.13.0")),
    ];
    // A sync that began before the roll read the old milestones.
    let (_, got) = keep_with(&f, &with_obeya(), &s, 2100, Some(&lineup(&tickets, 2000)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // One that began after it: 0.10 shipped 2 tickets, so 2 move.
    let (_, got) = keep_with(&f, &with_obeya(), &s, 2200, Some(&lineup(&tickets, 2050)))
        .await
        .unwrap();
    assert_eq!(
        got,
        Some(Refilled {
            release: fresh.1.clone(),
            tickets: vec![30, 31]
        })
    );
    assert_eq!(
        f.wrote(),
        vec![
            Wrote::Placed {
                who: APP.into(),
                issue: 30,
                milestone: 5
            },
            Wrote::Placed {
                who: APP.into(),
                issue: 31,
                milestone: 5
            }
        ]
    );
    assert_eq!(
        s.releases("acme-web").unwrap().refilled.as_deref(),
        Some("0.10.0")
    );
    // Once per release: the next pass, even on an empty next, fills nothing.
    f.hub().wrote.clear();
    let (_, got) = keep_with(&f, &with_obeya(), &s, 2300, Some(&lineup(&tickets, 2250)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

#[tokio::test]
async fn the_refill_takes_as_many_as_the_release_shipped() {
    let d = dir("obeya-shipped");
    let s = store(&d);
    let f = four(&s).await;
    s.update_releases("acme-web", |r| {
        r.done.push(Done {
            version: "0.10.0".into(),
            kind: Kind::Minor,
            pull: 100,
            pressed_by: "janit".into(),
            merged_by: None,
            sha: "sha".into(),
            tagged_at: 1900,
            holds: vec![11, 12, 13],
        });
        Ok(())
    })
    .unwrap();
    f.hub().tags.push("v0.10.0".into());
    keep_with(&f, &with_obeya(), &s, 2000, None).await.unwrap();
    f.hub().wrote.clear();
    let tickets: Vec<(u64, Option<&str>)> = (30..36).map(|n| (n, Some("0.13.0"))).collect();
    let (_, got) = keep_with(&f, &with_obeya(), &s, 2100, Some(&lineup(&tickets, 2050)))
        .await
        .unwrap();
    assert_eq!(got.unwrap().tickets, vec![30, 31, 32]);
}

#[tokio::test]
async fn no_refill_while_the_tracker_counts_open_issues_in_next() {
    let d = dir("obeya-next-held");
    let s = store(&d);
    let f = four(&s).await;
    f.hub().tags.push("v0.10.0".into());
    keep_with(&f, &with_obeya(), &s, 2000, None).await.unwrap();
    f.hub().milestones[4].open_issues = 1;
    f.hub().wrote.clear();
    let (_, got) = keep_with(
        &f,
        &with_obeya(),
        &s,
        2100,
        Some(&lineup(&[(30, Some("0.13.0"))], 2050)),
    )
    .await
    .unwrap();
    assert_eq!(got, None);
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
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
    let f = four(&s).await;
    let mut l = lineup(
        &[(CONTROL, None), (5, None), (7, None), (8, Some("0.10.0"))],
        1500,
    );
    l.skip.insert(5);
    keep_with(&f, &with_obeya(), &s, 2000, Some(&l))
        .await
        .unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Placed {
            who: APP.into(),
            issue: 7,
            milestone: 4
        }]
    );
    // A control issue that did not read: no stray is placed at all.
    f.hub().wrote.clear();
    let unknown = Setup {
        control: None,
        ..with_obeya()
    };
    keep_with(&f, &unknown, &s, 2100, Some(&l)).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // A sync that began before the milestones were made read none of them.
    f.hub().wrote.clear();
    l.read_from = 1000;
    keep_with(&f, &with_obeya(), &s, 2200, Some(&l))
        .await
        .unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

fn placed(f: &Fake) -> Vec<u64> {
    f.wrote()
        .iter()
        .filter_map(|w| match w {
            Wrote::Placed { issue, .. } => Some(*issue),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_pass_places_a_few_strays_and_the_next_read_the_rest() {
    let d = dir("obeya-strays-budget");
    let s = store(&d);
    let f = four(&s).await;
    let loose: Vec<(u64, Option<&str>)> = (100..150).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    keep_with(&f, &with_obeya(), &s, 2000, Some(&l))
        .await
        .unwrap();
    let first: Vec<u64> = (100..100 + queue::budget::WRITES_PER_PASS as u64).collect();
    assert_eq!(placed(&f), first);
    // The same read again places nothing: it did not see those writes.
    f.hub().wrote.clear();
    keep_with(&f, &with_obeya(), &s, 2300, Some(&l))
        .await
        .unwrap();
    assert!(placed(&f).is_empty(), "{:?}", f.wrote());
    // A sync after them reads them in the backlog, and the next few go.
    let mut fresh = lineup(&loose, 2100);
    for n in &first {
        fresh.view.releases.insert(*n, v("0.12.0"));
    }
    keep_with(&f, &with_obeya(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&f), (120..140).collect::<Vec<u64>>());
}

#[tokio::test]
async fn a_spent_rate_limit_ends_the_pass_and_the_next_waits_for_a_fresh_read() {
    let d = dir("obeya-strays-limit");
    let s = store(&d);
    let f = four(&s).await;
    f.hub().places_left = Some(3);
    let loose: Vec<(u64, Option<&str>)> = (100..110).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    let got = keep_with(&f, &with_obeya(), &s, 2000, Some(&l)).await;
    assert!(
        matches!(&got, Err(w) if github_client::limit::is_spent(w)),
        "{got:?}"
    );
    assert_eq!(placed(&f), [100, 101, 102]);
    // The next pass on the same read writes nothing, so it does not knock
    // on the limit again; a fresh read places the rest.
    f.hub().places_left = None;
    f.hub().wrote.clear();
    keep_with(&f, &with_obeya(), &s, 2300, Some(&l))
        .await
        .unwrap();
    assert!(placed(&f).is_empty(), "{:?}", f.wrote());
    let mut fresh = lineup(&loose, 2100);
    for n in 100..103 {
        fresh.view.releases.insert(n, v("0.12.0"));
    }
    keep_with(&f, &with_obeya(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&f), (103..110).collect::<Vec<u64>>());
}
