//! The milestones of a managed factory, against GitHub held in memory: what a
//! pass makes and moves, what a press writes and as whom, and the tag after
//! a merge, a restart between them included.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use queue::milestone::{Closed, Version, history, next_name, title};
use testing::TestDir;
use workshop_sync::milestones::{
    As, Base, Bump, BumpRead, Buttons, Done, Epic, Held, InRelease, Kind, Lineup, Merge, Milestone,
    Offers, Opened, Pending, Press, Pull, READ_MARGIN, Refilled, Refused, Releases, Setup, Sort,
    Stage, Target, View, keep, keep_with, merge_gate, press, release_bump, sort_of, view,
};
use workshop_sync::ports::Forge;
use workshop_sync::store::Store;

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
    Merged {
        who: String,
        number: u64,
        head: String,
    },
    Closed {
        number: u64,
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
    /// What a merge answers instead of merging.
    merge_answer: Option<Merge>,
    /// The issues of each milestone, by its number, as GitHub has them now.
    members: Vec<(u64, InRelease)>,
    /// How many times the issues of a milestone were read.
    member_reads: usize,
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
            due: None,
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
        w: As<'_>,
        _: &str,
        base: &Base,
        bump: &Bump,
    ) -> Result<Opened, String> {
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
                head: Some(format!("head-{number}")),
                mergeable: Some(true),
                mergeable_state: Some("clean".into()),
                ..Pull::default()
            },
        ));
        h.wrote.push(Wrote::Bumped {
            who: who(w),
            base: base.sha.clone(),
            bump: bump.clone(),
        });
        Ok(Opened {
            number,
            head: Some(format!("head-{number}")),
            url: Some(format!("https://github.com/acme/acme-web/pull/{number}")),
        })
    }
    async fn merge(&self, token: &str, _: &str, number: u64, head: &str) -> Result<Merge, String> {
        let mut h = self.hub();
        h.wrote.push(Wrote::Merged {
            who: token.to_owned(),
            number,
            head: head.to_owned(),
        });
        if let Some(m) = h.merge_answer.clone() {
            return Ok(m);
        }
        if let Some((_, p)) = h.pulls.iter_mut().find(|(n, _)| *n == number) {
            p.open = false;
            p.merged = true;
            p.merge_sha = Some("merge-sha".into());
            p.merged_by = Some("bob".into());
        }
        Ok(Merge::Done)
    }
    async fn pull(&self, _: &str, number: u64) -> Result<Pull, String> {
        self.hub()
            .pulls
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, p)| p.clone())
            .ok_or_else(|| "no such pull request".to_owned())
    }
    async fn close_pull(&self, _: &str, number: u64) -> Result<(), String> {
        let mut h = self.hub();
        if let Some((_, p)) = h.pulls.iter_mut().find(|(n, _)| *n == number) {
            p.open = false;
        }
        h.wrote.push(Wrote::Closed { number });
        Ok(())
    }
    async fn members(&self, _: &str, milestone: u64) -> Result<Vec<InRelease>, String> {
        let mut h = self.hub();
        h.member_reads += 1;
        Ok(h.members
            .iter()
            .filter(|(m, _)| *m == milestone)
            .map(|(_, i)| i.clone())
            .collect())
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
        due: None,
    }
}

/// A project at 0.9.2 with its current 0.9, next 0.10 and backlog 0.11.
fn project() -> Fake {
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    let backlog = named(&[current.clone(), next.clone()], "0.11.0");
    let f = Fake::default();
    {
        let mut h = f.hub();
        h.tags = vec!["v0.9.0".into(), "v0.9.1".into(), "v0.9.2".into()];
        h.milestones = vec![
            open(1, &current, 1),
            open(2, &next, 0),
            Milestone {
                closed_issues: 0,
                ..open(3, &backlog, 0)
            },
        ];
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
async fn there_are_always_a_current_a_next_and_a_backlog() {
    let d = dir("always");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    let current = named(&[], "0.9.0");
    let next = named(std::slice::from_ref(&current), "0.10.0");
    let backlog = named(&[current.clone(), next.clone()], "0.11.0");
    assert_eq!(
        f.wrote(),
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
    keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert_eq!(f.wrote().len(), 3);
}

/// Merges the pending release's pull request, as a person does.
fn merge(f: &Fake) {
    f.hub().pulls[0].1 = Pull {
        open: false,
        merged: true,
        merge_sha: Some("merge-sha".into()),
        merged_by: Some("bob".into()),
        ..Pull::default()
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
    assert_eq!(got.backlog.as_ref().unwrap().title, second);
    let r = workshop_sync::obeya::releases_of(&got).unwrap();
    assert_eq!(
        (r.slots.current, r.slots.next, r.slots.backlog),
        (None, v("0.1.0"), v("0.2.0"))
    );
    // No patch before the first release, and 0.1.0 is a minor.
    assert_eq!(got.buttons.patch, None);
    assert_eq!(got.buttons.minor.as_deref(), Some("0.1.0"));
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
    // Once merged it is tagged and 0.1 is current. The backlog moves up to
    // 0.3 under its own name, and 0.2 is a fresh next.
    merge(&f);
    f.hub().wrote.clear();
    let (_, name) = queue::milestone::parse_title(&second).unwrap();
    let got = keep(&f, &setup(true), &s, 1300).await.unwrap();
    let wrote = f.wrote();
    assert_eq!(
        wrote[0],
        Wrote::Tagged {
            tag: "v0.1.0".into(),
            sha: "merge-sha".into()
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
    let f = Fake::default();
    f.hub().tags = vec!["v0.31.0".into(), "v0.32.0".into(), "v1.0.0-beta.9".into()];
    f.hub().files = vec![(
        "Cargo.toml".to_owned(),
        "[package]\nversion = \"1.0.0-beta.9\"\n".to_owned(),
    )];
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    let current = named(&[], "1.0.0");
    let next = named(std::slice::from_ref(&current), "1.1.0");
    let backlog = named(&[current.clone(), next.clone()], "1.2.0");
    assert_eq!(
        f.wrote(),
        vec![made(current.clone()), made(next.clone()), made(backlog)]
    );
    assert_eq!(got.latest.as_deref(), Some("1.0.0-beta.9"));
    assert_eq!(got.current.unwrap().version, "1.0");
    assert_eq!(got.next.unwrap().version, "1.1");
    assert_eq!(got.backlog.unwrap().version, "1.2");
    // It makes its own releases: no patch and no minor.
    assert!(got.own_releases);
    assert_eq!(got.buttons, Buttons::default());
    f.hub().wrote.clear();
    for p in [Press::Patch, Press::Release] {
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
    assert_eq!(open_versions(&f), ["1.0.0", "1.1.0", "1.2.0"]);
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
    assert!(said.said.contains("#40"), "{said:?}");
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
async fn a_major_a_person_made_is_left_alone() {
    let d = dir("major");
    let s = store(&d);
    let f = project();
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    let major = named(&titles, "1.0.0");
    f.hub().milestones.push(open(4, &major, 1));
    // A pass never makes, retitles or closes a major, and makes nothing
    // beside it: it is not one of the three.
    let got = keep(&f, &setup(true), &s, 1000).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert_eq!(got.next.as_ref().unwrap().version, "0.10");
    assert_eq!(got.backlog.as_ref().unwrap().version, "0.11");
    assert!(got.later.is_empty());
    assert_eq!(got.buttons.minor.as_deref(), Some("0.10.0"));
    // No pull goes into it.
    let refused = press(
        &f,
        &setup(true),
        &s,
        "alice",
        PERSON,
        &Press::Pull {
            epic: 40,
            into: Target::Milestone(4),
        },
        1000,
    )
    .await;
    assert!(matches!(refused, Err(Refused::Conflict(_))), "{refused:?}");
    // The release of the next one is a minor.
    press(&f, &setup(true), &s, "alice", PERSON, &Press::Release, 1100)
        .await
        .unwrap();
    let kept = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((kept.version.as_str(), kept.kind), ("0.10.0", Kind::Minor));
}

#[tokio::test]
async fn a_release_press_opens_a_bump_pull_request_as_the_person() {
    let d = dir("bump");
    let s = store(&d);
    let f = project();
    let said = press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 1000)
        .await
        .unwrap();
    assert!(said.said.contains("#100"), "{said:?}");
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
    assert_eq!(shown.buttons, Buttons::default());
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
        ..Pull::default()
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
        ..Pull::default()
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
    let titles: Vec<String> = f.hub().milestones.iter().map(|m| m.title.clone()).collect();
    assert_eq!(after[2], made(named(&titles[..3], "0.12.0")));
    assert_eq!(got.current.unwrap().version, "0.10");
    assert_eq!(got.next.unwrap().version, "0.11");
    assert_eq!(got.backlog.unwrap().version, "0.12");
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
    assert!(said.said.contains("#101"), "{said:?}");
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
    assert_eq!(got.buttons, Buttons::default());
    // The milestones are still there, and an epic can still be pulled in.
    assert!(got.current.is_some() && got.next.is_some() && got.backlog.is_some());
    assert_eq!(got.epics.len(), 1);
    for p in [Press::Patch, Press::Release] {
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
    // The presses industry 1.0 retired read as no press at all.
    for bad in [
        r#"{"action":"merge"}"#,
        r#"{"action":"pull","epic":4,"into":"later"}"#,
        r#"{"action":"major","confirm":"1.0.0"}"#,
        r#"{"action":"plan"}"#,
        r#"{}"#,
    ] {
        assert!(p(bad).is_err(), "{bad}");
    }
}

// --- Extra milestones and the target (spec 2026-11-12-release-target.md) ---

/// [`project`] as a factory left it from before industry kept three: 0.11,
/// planned as a later release and holding epic 60, sits between next and a
/// backlog 0.12. It is no slot.
fn with_extra() -> Fake {
    let f = project();
    {
        let mut h = f.hub();
        h.milestones[2].open_issues = 2;
        h.milestones[2].closed_issues = 2;
        let titles: Vec<String> = h.milestones.iter().map(|m| m.title.clone()).collect();
        let backlog = named(&titles, "0.12.0");
        h.milestones.push(Milestone {
            closed_issues: 0,
            ..open(4, &backlog, 0)
        });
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
async fn an_extra_milestone_is_left_alone_and_named() {
    let d = dir("extra");
    let s = store(&d);
    let f = with_extra();
    let extra = f.hub().milestones[2].title.clone();
    let got = keep(&f, &setup(false), &s, 1000).await.unwrap();
    // Nothing is made, closed, retitled or emptied for it.
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert_eq!(
        got.later
            .iter()
            .map(|m| m.title.clone())
            .collect::<Vec<_>>(),
        vec![extra.clone()]
    );
    assert_eq!(got.backlog.as_ref().unwrap().version, "0.12");
    let r = workshop_sync::obeya::releases_of(&got).unwrap();
    assert_eq!(r.slots.slot_of(v("0.11.0")), None);
    assert_eq!(r.slots.backlog, v("0.12.0"));
    // The pass writes it down where `industry doctor` reads it.
    workshop_sync::milestones::write_extra(d.path(), &setup(false), &got).unwrap();
    let path = workshop_sync::milestones::extra_path(d.path(), "acme-web");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("{extra}\n")
    );
    // And empties it once there is none.
    let none = keep(&project(), &setup(false), &s, 1100).await.unwrap();
    workshop_sync::milestones::write_extra(d.path(), &setup(false), &none).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
}

#[tokio::test]
async fn a_closed_backlog_is_opened_again_not_made_twice() {
    let d = dir("open-again");
    let s = store(&d);
    let f = project();
    f.hub().milestones[2].open = false;
    keep(&f, &setup(false), &s, 1000).await.unwrap();
    assert_eq!(
        f.wrote(),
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
    let f = with_extra();
    let pull = |epic, into| Press::Pull { epic, into };
    for (epic, into) in [
        (40, Target::Milestone(3)),
        (60, Target::Next),
        (40, Target::Milestone(4)),
    ] {
        press(
            &f,
            &setup(false),
            &s,
            "alice",
            PERSON,
            &pull(epic, into),
            1000,
        )
        .await
        .unwrap();
    }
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
            placed(61, 2),
            placed(40, 4),
            placed(41, 4),
            placed(42, 4)
        ]
    );
    // Not into an old milestone, a person's major, nor one of the
    // project's own.
    f.hub().milestones.push(open(5, "0.8 Sorja Käki", 0));
    f.hub().milestones.push(open(6, "Q4 launch", 0));
    f.hub().milestones.push(open(7, "1.0 Sorja Käki", 0));
    for m in [5, 6, 7, 99] {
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
async fn only_an_empty_extra_milestone_can_be_dropped() {
    let d = dir("drop");
    let s = store(&d);
    let f = with_extra();
    // An empty extra 0.12, and the backlog 0.13 after it.
    {
        let mut h = f.hub();
        h.milestones[3].title = h.milestones[3].title.replacen("0.12", "0.13", 1);
        let titles: Vec<String> = h.milestones.iter().map(|m| m.title.clone()).collect();
        let empty = named(&titles, "0.12.0");
        h.milestones.push(Milestone {
            closed_issues: 0,
            ..open(5, &empty, 0)
        });
    }
    let drop = |milestone| Press::Drop { milestone };
    for (m, why) in [
        (1, "the current one"),
        (2, "the next one"),
        (3, "it holds issues"),
        (4, "the backlog, empty as it is"),
    ] {
        let refused = press(&f, &setup(false), &s, "alice", PERSON, &drop(m), 1000).await;
        assert!(
            matches!(refused, Err(Refused::Conflict(_))),
            "{why}: {refused:?}"
        );
    }
    press(&f, &setup(false), &s, "alice", PERSON, &drop(5), 1000)
        .await
        .unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Edited {
            who: PERSON.into(),
            number: 5,
            title: None,
            open: Some(false)
        }]
    );
}

#[test]
fn the_view_names_the_target_and_shows_what_is_after_next() {
    let f = with_extra();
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
    // The next one has none open either: the extra one is the target.
    assert_eq!(got.target.as_deref(), Some(h.milestones[2].title.as_str()));
    h.milestones[2].open_issues = 0;
    h.milestones[3].open_issues = 4;
    let got = view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
    assert_eq!(got.target.as_deref(), Some(h.milestones[3].title.as_str()));
    h.milestones[3].open_issues = 0;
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

/// A project at 0.9.0 whose pass made current 0.9, next 0.10 and the
/// backlog 0.11, numbered 1 to 3.
async fn three(s: &Store) -> Fake {
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    keep_with(&f, &kept(), s, 1000, None).await.unwrap();
    f.hub().wrote.clear();
    f
}

#[tokio::test]
async fn kept_by_hand_a_pass_only_reads() {
    let d = dir("by-hand");
    let s = store(&d);
    let f = Fake::default();
    {
        let mut h = f.hub();
        h.tags = vec!["v1.1.0".into()];
        h.milestones = vec![
            open(1, "Someday", 0),
            Milestone {
                due: Some(5000),
                ..open(2, "Soon", 1)
            },
            open(3, "v1.2.0", 2),
            open(4, "1.1 the fixes", 0),
            Milestone {
                open: false,
                ..open(5, "1.0", 0)
            },
        ];
        h.closed = vec![Closed {
            number: 8,
            title: "fix: a typo".into(),
            completed: true,
            closed_at: 1200,
            ..Closed::default()
        }];
    }
    let l = lineup(&[(7, None)], 5000);
    for at in [1000, 1300] {
        let (got, refilled) = keep_with(&f, &by_hand(), &s, at, Some(&l)).await.unwrap();
        // Nothing made, retitled or closed, no stray or closed bug placed.
        assert!(f.wrote().is_empty(), "{:?}", f.wrote());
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
        Press::Patch,
        Press::Release,
        Press::Drop { milestone: 1 },
        Press::Pull {
            epic: 40,
            into: Target::Next,
        },
    ] {
        let r = press(&f, &by_hand(), &s, "alice", PERSON, &p, 1400).await;
        assert!(
            matches!(r, Err(Refused::Conflict(ref w)) if w.contains("by hand")),
            "{p:?}: {r:?}"
        );
    }
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

#[tokio::test]
async fn kept_by_hand_an_industry_title_counts_by_its_version() {
    let d = dir("by-hand-titles");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    f.hub().milestones = vec![open(1, "0.10 Ripeä Ilves", 0), open(2, "0.9", 0)];
    let (got, _) = keep_with(&f, &by_hand(), &s, 1000, None).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert_eq!(got.current.unwrap().title, "0.9");
    assert_eq!(got.next.unwrap().title, "0.10 Ripeä Ilves");
}

#[tokio::test]
async fn a_first_pass_makes_current_next_and_the_backlog() {
    let d = dir("three");
    let s = store(&d);
    let f = Fake::default();
    f.hub().tags = vec!["v0.9.0".into()];
    let (got, refilled) = keep_with(&f, &kept(), &s, 1000, None).await.unwrap();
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
    assert_eq!(versions, ["0.9.0", "0.10.0", "0.11.0"]);
    assert!(got.later.is_empty());
    assert_eq!(got.backlog.unwrap().version, "0.11");
    let r = s.releases("acme-web").unwrap();
    assert_eq!(r.refilled.as_deref(), Some("0.9.0"));
    assert_eq!(r.slots_at, Some(1000));
    // The next pass makes nothing more.
    f.hub().wrote.clear();
    keep_with(&f, &kept(), &s, 1100, None).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

#[tokio::test]
async fn the_four_from_before_keep_their_extra_and_it_is_next_in_turn() {
    // Obeya's pass before 1.0 kept live 0.9, current 0.10, next 0.11 and
    // the backlog 0.12. Now 0.9 is current, 0.10 next and 0.12 the
    // backlog; 0.11 is no slot.
    let d = dir("four-before");
    let s = store(&d);
    let f = Fake::default();
    let mut titles: Vec<String> = Vec::new();
    for ver in ["0.9.0", "0.10.0", "0.11.0", "0.12.0"] {
        titles.push(named(&titles, ver));
    }
    f.hub().tags = vec!["v0.9.0".into()];
    f.hub().milestones = titles
        .iter()
        .enumerate()
        .map(|(i, t)| open(i as u64 + 1, t, 0))
        .collect();
    s.update_releases("acme-web", |r| {
        r.refilled = Some("0.9.0".into());
        Ok(())
    })
    .unwrap();
    let (got, _) = keep_with(&f, &kept(), &s, 1000, Some(&lineup(&[], 900)))
        .await
        .unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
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
    let l = lineup(&[(7, Some("0.11.0"))], 1500);
    keep_with(&f, &kept(), &s, 2000, Some(&l)).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // 0.10.0 is out: 0.9 closes, 0.10 is current and 0.11 the next, with
    // nothing retitled and nothing made.
    f.hub().tags.push("v0.10.0".into());
    let (got, _) = keep_with(&f, &kept(), &s, 3000, None).await.unwrap();
    assert_eq!(
        f.wrote(),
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
    let f = three(&s).await;
    let before = titles(&f);
    let backlog = before[2].1.clone();
    let (_, name) = queue::milestone::parse_title(&backlog).unwrap();
    f.hub().tags.push("v0.10.0".into());
    let (got, refilled) = keep_with(&f, &kept(), &s, 2000, Some(&lineup(&[], 1500)))
        .await
        .unwrap();
    assert_eq!(refilled, None, "no sync has read the rolled milestones yet");
    let retitled = queue::milestone::title(v("0.12.0"), &name);
    let wrote = f.wrote();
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
    let r = s.releases("acme-web").unwrap();
    assert_eq!(r.refilled.as_deref(), Some("0.9.0"), "not refilled yet");
    assert_eq!(r.slots_at, Some(2000));
}

#[tokio::test]
async fn a_roll_that_stopped_after_the_retitle_is_not_rolled_twice() {
    // A pass retitled the backlog 0.11 to 0.12 after 0.10.0, then GitHub
    // refused the new next. The pass after it makes 0.11 and moves nothing.
    let d = dir("roll-resumed");
    let s = store(&d);
    let f = three(&s).await;
    let before = titles(&f);
    let (_, name) = queue::milestone::parse_title(&before[2].1).unwrap();
    let retitled = queue::milestone::title(v("0.12.0"), &name);
    {
        let mut h = f.hub();
        h.tags.push("v0.10.0".into());
        h.milestones[0].open = false;
        h.milestones[2].title = retitled.clone();
    }
    let (got, _) = keep_with(&f, &kept(), &s, 2000, None).await.unwrap();
    let wrote = f.wrote();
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
    let f = three(&s).await;
    f.hub().tags.push("v0.9.1".into());
    let (got, _) = keep_with(&f, &kept(), &s, 2000, Some(&lineup(&[], 1500)))
        .await
        .unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    assert_eq!(got.current.unwrap().version, "0.9");
    assert_eq!(got.buttons.patch.as_deref(), Some("0.9.2"));
}

#[tokio::test]
async fn the_refill_waits_for_a_sync_after_the_roll_and_fills_next_once() {
    let d = dir("obeya-refill");
    let s = store(&d);
    let f = three(&s).await;
    // 0.10 shipped 2 tickets.
    f.hub().milestones[1].closed_issues = 2;
    f.hub().tags.push("v0.10.0".into());
    keep_with(&f, &kept(), &s, 2000, None).await.unwrap();
    f.hub().wrote.clear();
    // The new next is milestone 4, at 0.11; the backlog is 3, now 0.12.
    let fresh = titles(&f)[3].clone();
    assert_eq!(fresh.0, 4);
    let tickets = [
        (30, Some("0.12.0")),
        (31, Some("0.12.0")),
        (32, Some("0.12.0")),
    ];
    // A sync that began before the roll read the old milestones.
    let (_, got) = keep_with(&f, &kept(), &s, 2100, Some(&lineup(&tickets, 2000)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // One that began after it: 0.10 shipped 2 tickets, so 2 move.
    let (_, got) = keep_with(&f, &kept(), &s, 2200, Some(&lineup(&tickets, 2050)))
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
    f.hub().wrote.clear();
    let (_, got) = keep_with(&f, &kept(), &s, 2300, Some(&lineup(&tickets, 2250)))
        .await
        .unwrap();
    assert_eq!(got, None);
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
}

#[tokio::test]
async fn the_refill_takes_as_many_as_the_release_shipped() {
    let d = dir("obeya-shipped");
    let s = store(&d);
    let f = three(&s).await;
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
    keep_with(&f, &kept(), &s, 2000, None).await.unwrap();
    f.hub().wrote.clear();
    let tickets: Vec<(u64, Option<&str>)> = (30..36).map(|n| (n, Some("0.12.0"))).collect();
    let (_, got) = keep_with(&f, &kept(), &s, 2100, Some(&lineup(&tickets, 2050)))
        .await
        .unwrap();
    assert_eq!(got.unwrap().tickets, vec![30, 31, 32]);
}

#[tokio::test]
async fn no_refill_while_the_tracker_counts_open_issues_in_next() {
    let d = dir("obeya-next-held");
    let s = store(&d);
    let f = three(&s).await;
    f.hub().tags.push("v0.10.0".into());
    keep_with(&f, &kept(), &s, 2000, None).await.unwrap();
    f.hub().milestones[3].open_issues = 1;
    f.hub().wrote.clear();
    let (_, got) = keep_with(
        &f,
        &kept(),
        &s,
        2100,
        Some(&lineup(&[(30, Some("0.12.0"))], 2050)),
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
    let f = three(&s).await;
    let mut l = lineup(
        &[(CONTROL, None), (5, None), (7, None), (8, Some("0.10.0"))],
        1500,
    );
    l.skip.insert(5);
    keep_with(&f, &kept(), &s, 2000, Some(&l)).await.unwrap();
    assert_eq!(
        f.wrote(),
        vec![Wrote::Placed {
            who: APP.into(),
            issue: 7,
            milestone: 3
        }]
    );
    // A control issue that did not read: no stray is placed at all.
    f.hub().wrote.clear();
    let unknown = Setup {
        control: None,
        ..kept()
    };
    keep_with(&f, &unknown, &s, 2100, Some(&l)).await.unwrap();
    assert!(f.wrote().is_empty(), "{:?}", f.wrote());
    // A sync that began before the milestones were made read none of them.
    f.hub().wrote.clear();
    l.read_from = 1000;
    keep_with(&f, &kept(), &s, 2200, Some(&l)).await.unwrap();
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
    let f = three(&s).await;
    let loose: Vec<(u64, Option<&str>)> = (100..150).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    keep_with(&f, &kept(), &s, 2000, Some(&l)).await.unwrap();
    let first: Vec<u64> = (100..100 + queue::budget::WRITES_PER_PASS as u64).collect();
    assert_eq!(placed(&f), first);
    // The same read again places nothing: it did not see those writes.
    f.hub().wrote.clear();
    keep_with(&f, &kept(), &s, 2300, Some(&l)).await.unwrap();
    assert!(placed(&f).is_empty(), "{:?}", f.wrote());
    // A sync after them reads them in the backlog, and the next few go.
    let mut fresh = lineup(&loose, 2100);
    for n in &first {
        fresh.view.releases.insert(*n, v("0.11.0"));
    }
    keep_with(&f, &kept(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&f), (120..140).collect::<Vec<u64>>());
}

#[tokio::test]
async fn a_spent_rate_limit_ends_the_pass_and_the_next_waits_for_a_fresh_read() {
    let d = dir("obeya-strays-limit");
    let s = store(&d);
    let f = three(&s).await;
    f.hub().places_left = Some(3);
    let loose: Vec<(u64, Option<&str>)> = (100..110).map(|n| (n, None)).collect();
    let l = lineup(&loose, 1500);
    let got = keep_with(&f, &kept(), &s, 2000, Some(&l)).await;
    assert!(
        matches!(&got, Err(w) if github_client::limit::is_spent(w)),
        "{got:?}"
    );
    assert_eq!(placed(&f), [100, 101, 102]);
    // The next pass on the same read writes nothing, so it does not knock
    // on the limit again; a fresh read places the rest.
    f.hub().places_left = None;
    f.hub().wrote.clear();
    keep_with(&f, &kept(), &s, 2300, Some(&l)).await.unwrap();
    assert!(placed(&f).is_empty(), "{:?}", f.wrote());
    let mut fresh = lineup(&loose, 2100);
    for n in 100..103 {
        fresh.view.releases.insert(n, v("0.11.0"));
    }
    keep_with(&f, &kept(), &s, 2600, Some(&fresh))
        .await
        .unwrap();
    assert_eq!(placed(&f), (103..110).collect::<Vec<u64>>());
}

fn bump_read(state: &str) -> BumpRead {
    BumpRead {
        number: 100,
        open: true,
        head: Some("head-100".into()),
        // GitHub says null while it works out whether it can merge.
        mergeable: (state != "unknown").then_some(state != "dirty"),
        mergeable_state: Some(state.into()),
    }
}

#[test]
fn a_bump_is_merged_only_when_clean_at_the_head_it_was_prepared_with() {
    let at = Some("head-100");
    assert_eq!(merge_gate(&bump_read("clean"), at), Ok(()));
    assert_eq!(merge_gate(&bump_read("has_hooks"), at), Ok(()));
    for (state, why) in [
        (
            "unstable",
            "The checks of the version bump have not passed yet.",
        ),
        (
            "blocked",
            "The version bump waits on a check or a review it needs.",
        ),
        ("behind", "The version bump is behind the main branch."),
        ("dirty", "The version bump has conflicts to resolve."),
        ("draft", "The version bump is a draft."),
        (
            "unknown",
            "Whether the version bump can be merged is not known yet.",
        ),
    ] {
        assert_eq!(merge_gate(&bump_read(state), at), Err(why), "{state}");
    }
    assert_eq!(
        merge_gate(&bump_read("clean"), Some("before")),
        Err("The version bump has changed since it was prepared.")
    );
    let closed = BumpRead {
        open: false,
        ..bump_read("clean")
    };
    assert_eq!(merge_gate(&closed, at), Err("The version bump is closed."));
    let unread = BumpRead {
        mergeable: None,
        ..bump_read("clean")
    };
    assert!(merge_gate(&unread, at).is_err());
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
    let f = project();
    let h = f.hub();
    view(
        &setup(true),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    )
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

    let f = project();
    let h = f.hub();
    let none = view(
        &setup(false),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        None,
    );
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
    read.bump = Some(bump_read("clean"));
    let o = offers(&read, true, Some(&p));
    assert!(o.minor.release.can, "{:?}", o.minor.release);
    read.bump = Some(bump_read("unstable"));
    let o = offers(&read, true, Some(&p));
    assert_eq!(
        o.minor.release.why.as_deref(),
        Some("The checks of the version bump have not passed yet.")
    );
    // The bump read is of another pull request: not this one's.
    read.bump = Some(BumpRead {
        number: 99,
        ..bump_read("clean")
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

#[tokio::test]
async fn prepare_then_release_merges_the_bump_as_the_person_and_the_pass_tags_it() {
    let d = dir("two-steps");
    let s = store(&d);
    let f = project();
    let refused = release_bump(&f, &setup(true), &s, PERSON, Kind::Minor).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict("Prepare the release first.".into()))
    );
    let pressed = press(&f, &setup(true), &s, "alice", PERSON, &Press::Release, 1000)
        .await
        .unwrap();
    let p = pressed.pending.unwrap();
    assert_eq!((p.pull, p.head.as_deref()), (100, Some("head-100")));
    assert_eq!(
        p.changes,
        vec![Held {
            issue: 50,
            title: "In the next".into(),
            kind: Sort::Chore,
        }]
    );
    assert!(!f.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
    let refused = release_bump(&f, &setup(true), &s, PERSON, Kind::Patch).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict(
            "Another version bump waits to be released.".into()
        ))
    );

    // The pass reads the bump for the gate.
    let shown = keep(&f, &setup(true), &s, 1100).await.unwrap();
    assert_eq!(shown.bump.as_ref().map(|b| b.number), Some(100));
    assert!(
        offers(&shown, true, shown.pending.as_ref())
            .minor
            .release
            .can
    );

    // Someone pushed to the bump since.
    f.hub().pulls[0].1.head = Some("pushed".into());
    let refused = release_bump(&f, &setup(true), &s, PERSON, Kind::Minor).await;
    assert_eq!(
        refused,
        Err(Refused::Conflict(
            "The version bump has changed since it was prepared.".into()
        ))
    );
    f.hub().pulls[0].1.head = Some("head-100".into());
    let done = release_bump(&f, &setup(true), &s, PERSON, Kind::Minor)
        .await
        .unwrap();
    assert_eq!((done.version.as_str(), done.pull), ("0.10.0", 100));
    assert!(f.wrote().contains(&Wrote::Merged {
        who: PERSON.into(),
        number: 100,
        head: "head-100".into(),
    }));
    keep(&f, &setup(true), &s, 1200).await.unwrap();
    assert!(f.wrote().contains(&Wrote::Tagged {
        tag: "v0.10.0".into(),
        sha: "merge-sha".into()
    }));
    let r = s.releases("acme-web").unwrap();
    assert!(r.pending.is_none());
    let last = r.done.last().unwrap();
    assert_eq!(
        (last.pressed_by.as_str(), last.merged_by.as_deref()),
        ("alice", Some("bob"))
    );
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

fn member(issue: u64, open: bool) -> InRelease {
    InRelease {
        issue,
        title: format!("feat: part {issue}"),
        kind: Sort::Feature,
        open,
        completed: !open,
        held: false,
        open_pull: None,
    }
}

/// The project at 0.9.2 with its next, 0.10, finished: #50 and #51 closed
/// as completed, nothing open. Current, 0.9, still has an open issue.
fn finished() -> Fake {
    let f = project();
    f.hub().members = vec![(2, member(50, false)), (2, member(51, false))];
    f
}

fn bumps(f: &Fake) -> Vec<(String, Bump)> {
    f.wrote()
        .into_iter()
        .filter_map(|w| match w {
            Wrote::Bumped { who, bump, .. } => Some((who, bump)),
            _ => None,
        })
        .collect()
}

fn rolled(s: &Store) -> Offers {
    let kept = s.releases("acme-web").unwrap();
    let f = project();
    let h = f.hub();
    let v = view(
        &rolling(),
        &h.milestones,
        &h.tags,
        &h.epics,
        Vec::new(),
        kept.pending.clone(),
    );
    workshop_sync::milestones::offers(&v, Some(settings::Roll::Prepare), &kept)
}

#[tokio::test]
async fn a_finished_release_does_not_roll_while_roll_is_off() {
    let d = dir("roll-off");
    let s = store(&d);
    let f = finished();
    keep(&f, &setup(true), &s, 1000).await.unwrap();
    assert!(bumps(&f).is_empty());
    assert_eq!(f.hub().member_reads, 0, "nothing is read for it");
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
    let f = finished();
    let got = keep(&f, &rolling(), &s, 1000).await.unwrap();
    let b = bumps(&f);
    let [(who, bump)] = b.as_slice() else {
        panic!("{b:?}")
    };
    assert_eq!(who, APP);
    assert_eq!(bump.branch, "release-v0.10.0");
    assert!(
        bump.body.contains("prepared by industry on its own"),
        "{}",
        bump.body
    );
    assert!(bump.body.contains("#50 feat: part 50"), "{}", bump.body);
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.pressed_by, workshop_sync::milestones::INDUSTRY);
    assert!(p.auto);
    assert_eq!((p.kind, p.version.as_str()), (Kind::Minor, "0.10.0"));
    assert_eq!(p.holds, vec![50, 51]);
    assert_eq!(got.pending.as_ref().map(|p| p.pull), Some(100));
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
    s.update_releases("acme-web", |r| {
        r.pending.as_mut().unwrap().auto = false;
        Ok(())
    })
    .unwrap();
    assert!(!rolled(&s).minor.roll.auto, "a person prepared it");
    s.update_releases("acme-web", |r| {
        r.pending.as_mut().unwrap().auto = true;
        Ok(())
    })
    .unwrap();
    // One bump at a time: the next pass opens no other.
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    assert_eq!(bumps(&f).len(), 1);
    // Nothing merges on its own.
    assert!(!f.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
}

#[tokio::test]
async fn the_patch_rolls_before_the_minor() {
    let d = dir("roll-patch-first");
    let s = store(&d);
    let f = finished();
    f.hub().milestones[0].open_issues = 0;
    f.hub().members.push((1, member(7, false)));
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    let b = bumps(&f);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!(b[0].1.branch, "release-v0.9.3");
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!((p.kind, p.holds), (Kind::Patch, vec![7]));
}

#[tokio::test]
async fn an_issue_open_on_github_now_keeps_it_back_whatever_the_counts_said() {
    let d = dir("roll-fresh-open");
    let s = store(&d);
    let f = finished();
    f.hub().members.push((2, member(52, true)));
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&f).is_empty());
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
    f.hub().members.retain(|(_, m)| m.issue != 52);
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    assert_eq!(bumps(&f).len(), 1);
}

#[tokio::test]
async fn a_close_the_sync_had_not_seen_is_seen_by_the_fresh_read() {
    let d = dir("roll-unseen-close");
    let s = store(&d);
    let f = finished();
    // The sync read #51 open in 0.10; GitHub has it closed now.
    let l = lineup(&[(51, Some("0.10.0"))], 900);
    keep_with(&f, &rolling(), &s, 1000, Some(&l)).await.unwrap();
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.holds, vec![50, 51]);
}

#[tokio::test]
async fn a_held_ticket_or_an_open_pull_request_keeps_a_minor_back() {
    let d = dir("roll-held");
    let s = store(&d);
    let f = finished();
    f.hub().members[1].1.open_pull = Some(77);
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&f).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("#51 is closed, but pull request #77 for it is still open.")
    );
    f.hub().members[1].1.open_pull = None;
    f.hub().members[1].1.held = true;
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    assert!(bumps(&f).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("#51 in 0.10 is held.")
    );
    // A person's hold, kept in the store, holds the same.
    f.hub().members[1].1.held = false;
    let hold = queue::ticket::Ticket::Held(queue::ticket::Hold {
        by: "alice".into(),
        reason: "wait".into(),
        waited_on: vec![],
    });
    s.set_ticket("acme-web", 50, &hold, None, &[], 1).unwrap();
    keep(&f, &rolling(), &s, 1200).await.unwrap();
    assert!(bumps(&f).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("#50 in 0.10 is held.")
    );
}

#[tokio::test]
async fn an_empty_release_never_rolls() {
    let d = dir("roll-empty");
    let s = store(&d);
    let f = project();
    f.hub().members = vec![(
        2,
        InRelease {
            completed: false,
            ..member(50, false)
        },
    )];
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    assert!(bumps(&f).is_empty());
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some("0.10 holds no finished ticket yet.")
    );
}

#[tokio::test]
async fn a_press_and_the_pass_at_once_open_one_bump() {
    let d = dir("roll-race");
    let s = store(&d);
    let f = finished();
    // A press in hand: the pass leaves the decision to the next one.
    {
        let _press = s.pressing("acme-web").unwrap();
        keep(&f, &rolling(), &s, 1000).await.unwrap();
        assert!(bumps(&f).is_empty());
        assert_eq!(f.hub().member_reads, 0);
    }
    // Both at once: one of them opens the bump, the other one does not.
    f.hub().bump_yields = true;
    let at = rolling();
    let (pressed, pass) = tokio::join!(
        press(&f, &at, &s, "alice", PERSON, &Press::Release, 1100),
        keep(&f, &at, &s, 1100),
    );
    assert!(pass.is_ok(), "{pass:?}");
    assert_eq!(bumps(&f).len(), 1, "{:?}", f.wrote());
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    match pressed {
        Ok(_) => assert_eq!(p.pressed_by, "alice"),
        Err(Refused::Conflict(_)) => assert_eq!(p.pressed_by, "industry"),
        Err(e) => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn a_declined_bump_is_not_reopened_until_what_it_holds_changes() {
    let d = dir("roll-declined");
    let s = store(&d);
    let f = finished();
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    // A person closes it on GitHub without merging it.
    f.hub().pulls[0].1.open = false;
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    let r = s.releases("acme-web").unwrap();
    assert_eq!(r.pending, None);
    let declined = r.declined.unwrap();
    assert_eq!(
        (declined.version.as_str(), declined.holds),
        ("0.10.0", vec![50, 51])
    );
    keep(&f, &rolling(), &s, 1200).await.unwrap();
    assert_eq!(bumps(&f).len(), 1, "not opened again");
    assert_eq!(
        rolled(&s).minor.roll.why.as_deref(),
        Some(
            "A person closed the version bump of 0.10. It rolls again once what it holds changes."
        )
    );
    // Another ticket closes into it: it rolls again.
    f.hub().members.push((2, member(53, false)));
    keep(&f, &rolling(), &s, 1300).await.unwrap();
    let b = bumps(&f);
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
    let f = finished();
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    f.hub().pulls[0].1.open = false;
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    let said = press(&f, &rolling(), &s, "alice", PERSON, &Press::Release, 1200)
        .await
        .unwrap();
    assert!(said.said.contains("#101"), "{said:?}");
    let p = s.releases("acme-web").unwrap().pending.unwrap();
    assert_eq!(p.pressed_by, "alice");
    assert!(!p.auto);
    // A person's bump closed unmerged is no decline.
    f.hub().pulls[1].1.open = false;
    s.update_releases("acme-web", |r| {
        r.declined = None;
        Ok(())
    })
    .unwrap();
    keep(&f, &setup(true), &s, 1300).await.unwrap();
    assert_eq!(s.releases("acme-web").unwrap().declined, None);
}

#[tokio::test]
async fn release_is_refused_and_the_bump_closed_when_a_ticket_came_in_since() {
    let d = dir("roll-gained");
    let s = store(&d);
    let f = finished();
    keep(&f, &rolling(), &s, 1000).await.unwrap();
    // A ticket is put in 0.10 after the bump was prepared.
    f.hub().members.push((2, member(60, true)));
    let r = release_bump(&f, &rolling(), &s, PERSON, Kind::Minor).await;
    assert_eq!(
        r,
        Err(Refused::Conflict(
            "0.10 gained a ticket since the bump was prepared. The bump is closed.".into()
        ))
    );
    assert!(f.wrote().contains(&Wrote::Closed { number: 100 }));
    assert!(!f.wrote().iter().any(|w| matches!(w, Wrote::Merged { .. })));
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.pending, None);
    // Closed by the refusal, not declined by a person.
    keep(&f, &rolling(), &s, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap();
    assert_eq!(kept.declined, None);
    assert_eq!(bumps(&f).len(), 1, "0.10 has an open ticket now");
    // Once it closes, the release is decided again with it.
    f.hub().members.retain(|(_, m)| m.issue != 60);
    f.hub().members.push((2, member(60, false)));
    keep(&f, &rolling(), &s, 1200).await.unwrap();
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().holds,
        vec![50, 51, 60]
    );
}

#[tokio::test]
async fn a_person_s_patch_is_not_held_to_an_empty_current() {
    let d = dir("roll-person-patch");
    let s = store(&d);
    let f = project();
    f.hub().members = vec![(1, member(7, false)), (1, member(8, true))];
    press(&f, &setup(true), &s, "alice", PERSON, &Press::Patch, 1000)
        .await
        .unwrap();
    release_bump(&f, &setup(true), &s, PERSON, Kind::Patch)
        .await
        .unwrap();
    assert!(!f.wrote().contains(&Wrote::Closed { number: 100 }));
}

#[tokio::test]
async fn a_minor_merged_on_github_with_a_new_ticket_is_tagged_and_the_ticket_moves_on() {
    let d = dir("roll-carry");
    let s = store(&d);
    let f = three(&s).await;
    // 0.10, milestone 2, finished with #50; the pass prepares it.
    {
        let mut h = f.hub();
        h.milestones[1].closed_issues = 1;
        h.members = vec![(2, member(50, false))];
        h.files = vec![("Cargo.toml".into(), "version = \"0.9.0\"\n".into())];
    }
    let at = Setup {
        control: Some(CONTROL),
        ..rolling()
    };
    keep_with(&f, &at, &s, 1100, None).await.unwrap();
    assert_eq!(
        s.releases("acme-web").unwrap().pending.unwrap().holds,
        vec![50]
    );
    // #61 comes into 0.10, and a person merges the bump on GitHub anyway.
    f.hub().members.push((2, member(61, true)));
    merge(&f);
    f.hub().wrote.clear();
    keep_with(&f, &at, &s, 2000, None).await.unwrap();
    assert!(f.wrote().contains(&Wrote::Tagged {
        tag: "v0.10.0".into(),
        sha: "merge-sha".into()
    }));
    assert_eq!(s.releases("acme-web").unwrap().carry, vec![61]);
    // The pass after a sync that read the roll refills the new next, 4,
    // then moves #61 into it.
    f.hub().wrote.clear();
    keep_with(&f, &at, &s, 2200, Some(&lineup(&[], 2100)))
        .await
        .unwrap();
    assert!(
        f.wrote().contains(&Wrote::Placed {
            who: APP.into(),
            issue: 61,
            milestone: 4
        }),
        "{:?}",
        f.wrote()
    );
    assert!(s.releases("acme-web").unwrap().carry.is_empty());
}

#[tokio::test]
async fn a_person_s_minor_is_released_as_today_while_roll_is_off() {
    let d = dir("roll-off-person-minor");
    let s = store(&d);
    let f = finished();
    press(&f, &setup(true), &s, "alice", PERSON, &Press::Release, 1000)
        .await
        .unwrap();
    // A ticket is put in 0.10 after a person prepared it.
    f.hub().members.push((2, member(60, true)));
    let reads = f.hub().member_reads;
    release_bump(&f, &setup(true), &s, PERSON, Kind::Minor)
        .await
        .unwrap();
    assert!(!f.wrote().contains(&Wrote::Closed { number: 100 }));
    merge(&f);
    keep(&f, &setup(true), &s, 1100).await.unwrap();
    let kept = s.releases("acme-web").unwrap();
    assert!(kept.carry.is_empty(), "{:?}", kept.carry);
    assert_eq!(f.hub().member_reads, reads, "nothing is read for it");
}
