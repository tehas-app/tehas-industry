//! The release tracker on tehas's ports (I4 slice 15): what `release`
//! reads and writes of one repository, each read or write one pass of
//! `port_site::pass::blocking` over the `Site` the verb is given, as
//! its actor, counted under `MILLWRIGHT_RELEASE`. Nothing here reads a
//! GitHub path, field or word: the tracking issue is a blueprint, its parts
//! are what `what_are` says each number is, and the tags and releases are
//! the code host's.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, OnceLock};

use crate::by_hand;

use port_site::callers::MILLWRIGHT_RELEASE;
use port_site::pass::{self, Handles};
use tehas_ports::{
    ALL_MAX, Actor, At, BlueprintNo, Bound, ChangeDigest, ChangeFilter, ChangeNo, ChangeState,
    ChangeStates, Depth, Item, Lost, Mark, MarkerEdit, Outcome, Passing, Ref, Release, Revision,
    Sent, Site, Tag, TagName, TicketKey, TicketState, Unread,
};

/// The most pull requests `show` reads merged since the last release. Past
/// it the read is `Unread(Cut)`, which `show` says, never a list cut short.
pub const MERGED_MAX: u32 = 200;

/// The most a second read past [`MERGED_MAX`] takes, to tell how many
/// merged from more changed than one read of the code host takes.
pub const MERGED_COUNTED: u32 = 1000;

/// The most open pull requests read for the ones that close the parts.
const CLOSERS_MAX: u32 = 1000;

/// What failed: what was asked, and the outcome in the ports' words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub what: String,
    pub outcome: Outcome,
}

impl Failed {
    fn of(what: impl Into<String>) -> impl FnOnce(Outcome) -> Failed {
        let what = what.into();
        move |outcome| Failed { what, outcome }
    }

    /// One line: what was asked, then why it failed.
    pub fn line(&self) -> String {
        format!("{}: {}", self.what, self.outcome.line())
    }
}

/// The tracking issue as one read gives it: its title, its text without
/// our markers, and the revision an edit is held to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub body: String,
    pub revision: Revision,
}

/// How an edit held to a revision ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edited {
    Done,
    /// The issue changed since the revision: nothing was written.
    Changed,
}

/// How a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stands {
    Open,
    Merged,
    Closed,
}

/// An open pull request that closes a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closer {
    pub number: u64,
    pub draft: bool,
}

/// What a number in a tracker is, as the parts' read gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// Neither an issue nor a pull request of the repository.
    Missing,
    Pull {
        title: String,
        stands: Stands,
        draft: bool,
    },
    Issue {
        title: String,
        open: bool,
        /// The open pull request of the lowest number that closes it.
        closer: Option<Closer>,
        /// Its sub-issues in this repository, each with whether it is open.
        subs: Vec<(u64, bool)>,
        marks: Vec<Mark>,
    },
}

/// A pull request merged since a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub number: u64,
    /// The issues of this repository it closes.
    pub closes: Vec<u64>,
    pub title: String,
}

/// The release of a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// When it was published; none for a draft.
    pub at: Option<At>,
}

/// Makes a repository's site, when a verb first reaches GitHub.
type Reach = Box<dyn Fn() -> Result<Arc<dyn Site>, String>>;

/// The site and the runtime its passes run on, or why they were not made.
type Reached = Result<(Arc<dyn Site>, Arc<tokio::runtime::Runtime>), String>;

/// One repository's tracker reads and writes, over its site, as `by`. The
/// site and the runtime its passes run on are made when the verb first
/// reaches GitHub, so a verb that stops before never makes them.
pub struct Tracker {
    reach: Reach,
    by: Actor,
    made: OnceLock<Reached>,
}

fn number(n: u64) -> Result<NonZeroU64, Failed> {
    NonZeroU64::new(n).ok_or(Failed {
        what: format!("#{n}"),
        outcome: Outcome::NotFound,
    })
}

fn bound(n: u32) -> Bound {
    Bound::from(NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN))
}

fn stands(state: &ChangeState) -> Stands {
    match state {
        ChangeState::Open => Stands::Open,
        ChangeState::Merged { .. } => Stands::Merged,
        ChangeState::Closed { .. } => Stands::Closed,
    }
}

/// The issues of this repository a pull request names among `refs`.
fn here(refs: &[Ref<BlueprintNo>]) -> Vec<u64> {
    refs.iter()
        .filter_map(|r| match r {
            Ref::Here(no) => Some(no.get()),
            Ref::Elsewhere { .. } => None,
        })
        .collect()
}

fn digests_by_number(found: Vec<ChangeDigest>) -> Vec<(u64, ChangeDigest)> {
    found.into_iter().map(|d| (d.no.get(), d)).collect()
}

impl Tracker {
    /// The tracker of the repository `reach` makes the site of, read and
    /// written as `by`.
    pub fn new(by: Actor, reach: impl Fn() -> Result<Arc<dyn Site>, String> + 'static) -> Tracker {
        Tracker {
            reach: Box::new(reach),
            by,
            made: OnceLock::new(),
        }
    }

    /// The tracker of the repository `site` serves.
    pub fn on(site: Arc<dyn Site>, by: Actor) -> Tracker {
        Tracker::new(by, move || Ok(Arc::clone(&site)))
    }

    /// The runtime, then the site on it, made once. Either failing is the
    /// site that could not be reached, with nothing sent.
    fn reached(&self) -> Result<(Arc<dyn Site>, Arc<tokio::runtime::Runtime>), Failed> {
        let made = self.made.get_or_init(|| {
            let rt = crate::site::runtime()?;
            // The site is made on the runtime that drives its requests.
            let site = {
                let _on = rt.enter();
                (self.reach)()?
            };
            Ok((site, Arc::new(rt)))
        });
        made.clone().map_err(|why| Failed {
            what: why,
            outcome: Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            },
        })
    }

    /// One pass: `f` with the pass's handles and the actor. A pass the
    /// runtime lost is what `what` asked, failed.
    fn pass<T: Send + 'static>(
        &self,
        what: &str,
        f: impl FnOnce(&Handles, &Actor) -> Result<T, Failed> + Send + 'static,
    ) -> Result<T, Failed> {
        let (site, rt) = self.reached()?;
        let by = self.by.clone();
        rt.block_on(pass::blocking(&site, MILLWRIGHT_RELEASE, move |h| {
            Ok(f(h, &by))
        }))
        .map_err(Failed::of(what))?
    }

    /// Issue `n`'s title and text, and its revision.
    pub fn text(&self, n: u64) -> Result<Text, Failed> {
        let what = format!("#{n}");
        self.pass(&what.clone(), move |h, by| {
            let no = BlueprintNo::from(number(n)?);
            let b = h
                .blueprints(by)
                .and_then(|mut b| b.blueprint(no, Depth::Cut { notes: 0 }))
                .map_err(Failed::of(what))?;
            Ok(Text {
                title: b.title,
                body: b.body,
                revision: b.revision,
            })
        })
    }

    /// Writes issue `n`'s title, text or both, held to `since`: an issue
    /// that changed since is `Changed`, with nothing written. Our markers
    /// in its text are kept.
    pub fn edit(
        &self,
        n: u64,
        title: Option<String>,
        body: Option<String>,
        since: Revision,
    ) -> Result<Edited, Failed> {
        let what = format!("the edit of #{n}");
        self.pass(&what.clone(), move |h, by| {
            let no = BlueprintNo::from(number(n)?);
            let wrote = h.blueprint_writes(by).and_then(|mut w| {
                w.edit(
                    no,
                    title.as_deref(),
                    body.as_deref(),
                    &MarkerEdit::default(),
                    &since,
                )
            });
            match wrote {
                Ok(_) => Ok(Edited::Done),
                Err(Outcome::Conflict(Lost::Changed)) => Ok(Edited::Changed),
                Err(o) => Err(Failed { what, outcome: o }),
            }
        })
    }

    /// The repository's name, where an edit refused as `Forbidden` was
    /// refused for being text on a public one ([`by_hand::shut`]).
    pub(super) fn shut(&self) -> Option<String> {
        let facts = self.pass("the facts", |h, by| {
            let facts = h.code_host(by).and_then(|mut c| c.facts());
            facts.map_err(Failed::of("the facts"))
        });
        let facts = facts.map_err(|f| f.outcome);
        let shut = by_hand::shut(&facts);
        facts
            .ok()
            .filter(|_| shut)
            .map(|f| f.name.as_str().to_owned())
    }

    /// What each of `numbers` is: a pull request with its state, or an
    /// issue with its state, the open pull request that closes it, its
    /// sub-issues and its marks, or missing. In the order asked.
    pub fn parts(&self, numbers: &[u64]) -> Result<Vec<(u64, Part)>, Failed> {
        let numbers = numbers.to_vec();
        self.pass("the parts", move |h, by| read_parts(h, by, &numbers))
    }

    /// The newest release that is published and no prerelease: its tag
    /// and when it was published. None when there is none.
    pub fn latest_release(&self) -> Result<Option<(String, At)>, Failed> {
        self.pass("the latest release", |h, by| {
            let latest = h
                .code_host(by)
                .and_then(|mut c| c.latest_release())
                .map_err(Failed::of("the latest release"))?;
            latest
                .map(|r| published_at(&r).map(|at| (r.tag.as_str().to_owned(), at)))
                .transpose()
        })
    }

    /// When the release of `tag` was published. A draft, or no release of
    /// it, fails.
    pub fn published(&self, tag: &str) -> Result<At, Failed> {
        let what = format!("the release of {tag}");
        let tag = tag.to_owned();
        self.pass(&what.clone(), move |h, by| {
            let name = TagName::new(tag).map_err(|_| Failed {
                what: what.clone(),
                outcome: Outcome::NotFound,
            })?;
            let r = h
                .code_host(by)
                .and_then(|mut c| c.release(&name))
                .map_err(Failed::of(what))?;
            published_at(&r)
        })
    }

    /// The pull requests merged at or after `at`, at most `most`: more is
    /// `Unread(Cut)`.
    #[expect(
        clippy::field_reassign_with_default,
        reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
    )]
    pub fn merged_since(&self, at: At, most: u32) -> Result<Vec<Merged>, Failed> {
        self.pass("the pull requests merged since", move |h, by| {
            let mut filter = ChangeFilter::default();
            filter.states = ChangeStates::Merged;
            filter.merged_since = Some(at);
            let found = h
                .code_host(by)
                .and_then(|mut c| c.changes(&filter, bound(most)))
                .map_err(Failed::of("the pull requests merged since"))?;
            Ok(found
                .into_items()
                .into_iter()
                .map(|d| Merged {
                    number: d.no.get(),
                    closes: here(&d.closes),
                    title: d.title,
                })
                .collect())
        })
    }

    /// The newest tag, with when it was made (None for a lightweight tag). A
    /// repository with no tag fails, `NotFound`.
    pub fn last_tag(&self) -> Result<Tag, Failed> {
        self.pass("the newest tag", |h, by| {
            let newest = h
                .code_host(by)
                .and_then(|mut c| c.recent_tags(NonZeroU32::MIN))
                .map_err(Failed::of("the newest tag"))?;
            newest.items.into_iter().next().ok_or(Failed {
                what: "the newest tag".to_owned(),
                outcome: Outcome::NotFound,
            })
        })
    }

    /// The tag `name`, which must be there: one that is not fails,
    /// `NotFound`.
    pub fn resolve(&self, name: &str) -> Result<TagName, Failed> {
        let what = format!("the tag {name}");
        let name = name.to_owned();
        self.pass(&what.clone(), move |h, by| {
            let tag = TagName::new(name).map_err(|_| Failed {
                what: what.clone(),
                outcome: Outcome::NotFound,
            })?;
            h.code_host(by)
                .and_then(|mut c| c.resolve_tag(&tag))
                .map_err(Failed::of(what))?;
            Ok(tag)
        })
    }

    /// The release of `tag`, a draft too; None when there is none.
    pub fn release_of(&self, tag: &TagName) -> Result<Option<Published>, Failed> {
        let what = format!("the release of {}", tag.as_str());
        let tag = tag.clone();
        self.pass(&what.clone(), move |h, by| {
            match h.code_host(by).and_then(|mut c| c.release(&tag)) {
                Ok(r) if r.draft => Ok(Some(Published { at: None })),
                Ok(r) => published_at(&r).map(|at| Some(Published { at: Some(at) })),
                Err(Outcome::NotFound) => Ok(None),
                Err(o) => Err(Failed { what, outcome: o }),
            }
        })
    }

    /// When `tag` was made, from the whole list of tags, whatever its age:
    /// None for a tag with no time of its own (a lightweight tag). More
    /// tags than `ALL_MAX` fails `Unread(Cut)`: its age is not known.
    pub fn made(&self, tag: &TagName) -> Result<Option<At>, Failed> {
        let what = format!("when {} was made", tag.as_str());
        let tag = tag.clone();
        self.pass(&what.clone(), move |h, by| {
            let all = h
                .code_host(by)
                .and_then(|mut c| c.tags(ALL_MAX))
                .map_err(Failed::of(what.clone()))?;
            all.into_items()
                .into_iter()
                .find(|t| t.name == tag)
                .map(|t| t.at)
                .ok_or(Failed {
                    what,
                    outcome: Outcome::Unread(Unread::Cut),
                })
        })
    }
}

/// When `r` was published. A release that is no draft must say: one that
/// does not, does not read.
fn published_at(r: &Release) -> Result<At, Failed> {
    r.published.ok_or(Failed {
        what: format!("the release of {}", r.tag.as_str()),
        outcome: Outcome::Unread(Unread::Malformed),
    })
}

/// The parts' read, in one pass: `what_are` for every number, `several`
/// for the issues, `changes` for the pull requests and for the open ones
/// that close an open issue, and `parts` for each issue's sub-issues.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn read_parts(h: &Handles, by: &Actor, numbers: &[u64]) -> Result<Vec<(u64, Part)>, Failed> {
    let mut tickets = h.tickets(by).map_err(Failed::of("the parts"))?;
    let asked: Vec<NonZeroU64> = numbers.iter().filter_map(|n| NonZeroU64::new(*n)).collect();
    let mut issues: Vec<(u64, TicketKey)> = Vec::new();
    let mut pulls: Vec<ChangeNo> = Vec::new();
    let mut found: Vec<(u64, Part)> = Vec::new();
    for (n, what) in tickets.what_are(&asked) {
        match what {
            Ok(Item::Ticket(key)) => issues.push((n.get(), key)),
            Ok(Item::Change(no)) => pulls.push(no),
            Err(Outcome::NotFound) => found.push((n.get(), Part::Missing)),
            Err(o) => return Err(Failed::of(format!("#{n}"))(o)),
        }
    }
    let keys: Vec<TicketKey> = issues.iter().map(|(_, k)| k.clone()).collect();
    let mut digests = Vec::new();
    for (key, got) in tickets.several(&keys) {
        let n = issues
            .iter()
            .find(|(_, k)| *k == key)
            .map_or(0, |(n, _)| *n);
        match got {
            Ok(d) => digests.push((n, key, d)),
            Err(Outcome::NotFound) => found.push((n, Part::Missing)),
            Err(o) => return Err(Failed::of(format!("#{n}"))(o)),
        }
    }
    let mut code = h.code_host(by).map_err(Failed::of("the parts"))?;
    if !pulls.is_empty() {
        let mut filter = ChangeFilter::default();
        filter.states = ChangeStates::All;
        filter.numbers = pulls.clone();
        let read = code
            .changes(
                &filter,
                bound(u32::try_from(pulls.len()).unwrap_or(u32::MAX)),
            )
            .map_err(Failed::of("the parts' pull requests"))?;
        let read = digests_by_number(read.into_items());
        for no in &pulls {
            let n = no.get();
            let d = read
                .iter()
                .find(|(m, _)| *m == n)
                .map(|(_, d)| d)
                .ok_or(Failed {
                    what: format!("#{n}"),
                    outcome: Outcome::Unread(Unread::Inconsistent),
                })?;
            found.push((
                n,
                Part::Pull {
                    title: d.title.clone(),
                    stands: stands(&d.state),
                    draft: d.draft,
                },
            ));
        }
    }
    let open: Vec<BlueprintNo> = digests
        .iter()
        .filter(|(_, _, d)| d.state == TicketState::Open)
        .filter_map(|(_, k, _)| k.same_item())
        .collect();
    let closers = if open.is_empty() {
        Vec::new()
    } else {
        let mut filter = ChangeFilter::default();
        filter.states = ChangeStates::Open;
        filter.closing = open;
        code.changes(&filter, bound(CLOSERS_MAX))
            .map_err(Failed::of("the open pull requests that close the parts"))?
            .into_items()
    };
    for (n, key, d) in digests {
        let subs = tickets
            .parts(&key)
            .map_err(Failed::of(format!("the sub-issues of #{n}")))?
            .into_items()
            .into_iter()
            .filter_map(|p| match p.key {
                Ref::Here(TicketKey::Number(m)) => Some((m.get(), p.open)),
                Ref::Here(TicketKey::Key(_)) | Ref::Elsewhere { .. } => None,
            })
            .collect();
        let open = d.state == TicketState::Open;
        let closer = key.same_item().filter(|_| open).and_then(|no| {
            closers
                .iter()
                .filter(|c| c.closes.contains(&Ref::Here(no)))
                .min_by_key(|c| c.no.get())
                .map(|c| Closer {
                    number: c.no.get(),
                    draft: c.draft,
                })
        });
        found.push((
            n,
            Part::Issue {
                title: d.title,
                open,
                closer,
                subs,
                marks: d.marks,
            },
        ));
    }
    Ok(numbers
        .iter()
        .map(|n| {
            let part = found.iter().find(|(m, _)| m == n).map(|(_, p)| p.clone());
            (*n, part.unwrap_or(Part::Missing))
        })
        .collect())
}
