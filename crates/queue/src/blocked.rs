//! The one reading of what blocks an issue (issue #823): what a
//! blocked marker names, what an epic's comments give as its parts, what
//! holds a blocked issue, and its native "blocked by" links. Every part of
//! industry that reads a marker or a link reads it here: the queue, the
//! ticket page and its history, the fields and the millwright's epic chain.
//! One difference stays: the chain reads the newest marker by any account,
//! since it does not know the accounts tehas counts, where the queue reads
//! only theirs ([`held_by`]).
//!
//! tehas owns the hold: its dispatcher holds an issue on its marker
//! (`blocked_ok`) and on its links (`links_ok`), and a factory run on its own
//! keeps both (owner, 2026-11-12, #1001, X-6). What is read here mirrors
//! them only so industry never ranks, orders or offers Start for an issue
//! the factory would hold.
//!
//! Pure (AGENTS.md rule 4): the caller reads the issue and hands over its
//! markers as tehas-ports' `Marker`, as the adapter read them from each
//! text: `Blocked` for a wrapped marker that reads, `Unreadable` of
//! `MarkerKind::Blocked` for one that does not, and `Bare` for the marker's
//! words without the wrapper. No marker text is read here.

use std::collections::BTreeSet;

use tehas_ports::{Marker, MarkerKind, Ref, TicketKey};

use crate::Unnamed;

/// What a text says with its blocked marker.
#[derive(Debug, PartialEq, Eq)]
pub enum Says {
    /// It carries no marker.
    None,
    /// The numbers of its marker.
    On(Vec<u64>),
    /// It carries a marker whose list does not read. This is not the same
    /// as no marker: someone meant to name blockers, and nobody can see them.
    Unreadable,
}

/// Which markers a reader takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reads {
    /// Only wrapped ones, as the dispatcher's `blockers` does for a hold.
    Wrapped,
    /// Bare ones too, by what their line reads as (`Bare.read`), for an
    /// epic's parts.
    Any,
}

/// One blocked marker as a reader takes it: what it names, whether it is
/// wrapped, or None for a marker of another kind, or a bare one `reads`
/// leaves out.
enum One {
    On { wrapped: bool, by: Vec<u64> },
    Unreadable,
}

fn one(m: &Marker, reads: Reads) -> Option<One> {
    match m {
        Marker::Blocked { .. } => {
            Some(numbers(m).map_or(One::Unreadable, |by| One::On { wrapped: true, by }))
        }
        Marker::Unreadable {
            kind: MarkerKind::Blocked,
            ..
        } => Some(One::Unreadable),
        Marker::Bare {
            kind: MarkerKind::Blocked,
            read,
            ..
        } if reads == Reads::Any => Some(
            read.as_deref()
                .and_then(numbers)
                .map_or(One::Unreadable, |by| One::On { wrapped: false, by }),
        ),
        _ => None,
    }
}

/// The numbers a `Blocked` marker names, as the port checks it (1 to 20),
/// or None when it does not read here: another kind, or a ticket that is
/// not a number of this project, which the queue cannot name.
fn numbers(m: &Marker) -> Option<Vec<u64>> {
    let Marker::Blocked { by, .. } = m.clone().checked() else {
        return None;
    };
    by.iter()
        .map(|t| match t {
            Ref::Here(TicketKey::Number(n)) => Some(n.get()),
            _ => None,
        })
        .collect()
}

/// The one reading of a text's blocked markers, for an epic's parts and for
/// a hold alike. The first wrapped marker that reads counts, else, when
/// `reads` takes them, the first bare one that reads. When there are
/// markers and none of them reads, the text is `Unreadable`: a marker that
/// does not read is kept, never dropped, and holds.
pub fn marker(markers: &[Marker], reads: Reads) -> Says {
    let mut seen = false;
    let mut bare = None;
    for m in markers {
        match one(m, reads) {
            None => {}
            Some(One::Unreadable) => seen = true,
            Some(One::On { wrapped: true, by }) => return Says::On(by),
            Some(One::On { wrapped: false, by }) => {
                seen = true;
                bare.get_or_insert(by);
            }
        }
    }
    match bare {
        Some(numbers) => Says::On(numbers),
        None if seen => Says::Unreadable,
        None => Says::None,
    }
}

/// What the newest of `texts` with a blocked marker says: each text's
/// markers, oldest first. Which comments count is the caller's.
pub fn last_marker<'a>(texts: impl IntoIterator<Item = &'a [Marker]>) -> Says {
    texts
        .into_iter()
        .map(|t| marker(t, Reads::Any))
        .filter(|m| *m != Says::None)
        .last()
        .unwrap_or(Says::None)
}

/// Every issue a blocked marker in `texts` names: each marker of each text
/// read on its own, wrapped or bare, sorted. The caller passes every
/// comment's markers, by any account, and the body's. What the field writer
/// keeps a link the App wrote for (spec
/// `docs/specs/2026-11-05-ticket-state.md`, "Relationships"). It reads far
/// more than a hold does, an old marker too, so a link is kept rather than
/// retracted while anything still names its blocker. None when any marker
/// does not read: someone meant to name blockers, and nobody can see which
/// (AGENTS.md rule 2).
pub fn named<'a>(texts: impl IntoIterator<Item = &'a [Marker]>) -> Option<Vec<u64>> {
    let mut on = BTreeSet::new();
    for m in texts.into_iter().flatten() {
        match one(m, Reads::Any) {
            None => {}
            Some(One::On { by, .. }) => on.extend(by),
            Some(One::Unreadable) => return None,
        }
    }
    Some(on.into_iter().collect())
}

/// A comment as a hold reads it: who wrote it, whether and by whom it was
/// edited, and its markers, as the adapter read them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// The author's login, None where the read names nobody.
    pub author: Option<String>,
    /// It was edited.
    pub edited: bool,
    /// The last editor's login, when it was edited and the read names one.
    pub editor: Option<String>,
    /// Its markers, in the order they stand.
    pub markers: Vec<Marker>,
}

/// What a hold reads of a blocked issue.
#[derive(Debug, PartialEq, Eq)]
pub enum Held {
    /// The blockers its counted marker names.
    On(Vec<u64>),
    /// Its counted marker does not read.
    Unreadable,
    /// It has no counted marker, for this reason.
    Unnamed(Unnamed),
}

/// What holds a blocked issue, as the dispatcher's `blocked_ok` reads it,
/// from its comments, oldest first, and its body's markers. It takes the
/// newest comment by one of `markers` that holds a wrapped blocked marker
/// (`Blocked`, or `Unreadable` of its kind), as the dispatcher picks it, so
/// a comment with only a bare marker never holds and a newer wrapped marker
/// that does not read never falls back to an older one. In that comment it
/// reads only wrapped markers and takes the first that reads, as the
/// dispatcher's `blockers` does. When someone else edited that comment it
/// counts for nothing (`Edited`); a comment none of whose wrapped markers
/// reads is `Unreadable`. The dispatcher does not read the body: it is
/// looked at only to say where a marker went (`InBody`), never to hold.
pub fn held_by(comments: &[Note], body: &[Marker], markers: &BTreeSet<String>) -> Held {
    let wrapped = |m: &Marker| {
        matches!(
            m,
            Marker::Blocked { .. }
                | Marker::Unreadable {
                    kind: MarkerKind::Blocked,
                    ..
                }
        )
    };
    let Some(newest) = comments.iter().rfind(|c| {
        c.markers.iter().any(wrapped)
            && c.author
                .as_deref()
                .is_some_and(|a| markers.iter().any(|m| crate::login::same_login(m, a)))
    }) else {
        return Held::Unnamed(match marker(body, Reads::Wrapped) {
            Says::None => Unnamed::NoMarker,
            Says::On(_) | Says::Unreadable => Unnamed::InBody,
        });
    };
    let by_author = match (newest.editor.as_deref(), newest.author.as_deref()) {
        (Some(e), Some(a)) => crate::login::same_login(e, a),
        (e, a) => e == a,
    };
    if newest.edited && !by_author {
        return Held::Unnamed(Unnamed::Edited);
    }
    // The comment holds a wrapped marker, so no reading here is `None`;
    // were it, nothing would read all the same.
    match marker(&newest.markers, Reads::Wrapped) {
        Says::On(on) => Held::On(on),
        Says::None | Says::Unreadable => Held::Unreadable,
    }
}

/// What an issue's native "blocked by" links hold it on, as the
/// dispatcher's `links_ok` reads them: any link to an open issue holds,
/// whatever the labels.
#[derive(Debug, PartialEq, Eq)]
pub enum Links {
    /// No link to an open issue.
    None,
    /// Open blockers in the issue's own repository, sorted.
    On(Vec<u64>),
    /// Open blockers in other repositories, which the queue cannot name, and
    /// those in its own (sorted, maybe none).
    Elsewhere { on: Vec<u64>, other: usize },
    /// The links did not all read: tehas may hold the issue on one nobody
    /// can see, so it is held.
    Unreadable,
}

impl Links {
    /// The open blockers of the repository it names, sorted, and whether a
    /// link it cannot name holds the issue too: what every reader of a hold
    /// takes from the links, so the queue and the millwright split them the
    /// same way.
    pub fn split(self) -> (Vec<u64>, bool) {
        match self {
            Links::None => (Vec::new(), false),
            Links::On(on) => (on, false),
            Links::Elsewhere { on, .. } => (on, true),
            Links::Unreadable => (Vec::new(), true),
        }
    }
}

/// One native "blocked by" link, as the caller read it. A part the read
/// did not give is None.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Link {
    /// The blocker's number.
    pub number: Option<u64>,
    /// Whether the blocker is open.
    pub open: Option<bool>,
    /// The blocker's repository, `owner/name`.
    pub repo: Option<String>,
}

/// An issue's links as read: the ones read, and whether that is all of
/// them. A list that is missing, or cut short of its count, is not whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linked {
    pub links: Vec<Link>,
    pub whole: bool,
}

/// The links an issue holds against `repo`, the factory's `owner/name`. A
/// list that is not whole, or a link without its number, state or
/// repository, is `Unreadable`, never no links (AGENTS.md rule 2).
pub fn links(read: &Linked, repo: &str) -> Links {
    if !read.whole {
        return Links::Unreadable;
    }
    let mut on = BTreeSet::new();
    let mut other = 0;
    for l in &read.links {
        let (Some(n), Some(open), Some(from)) = (l.number, l.open, l.repo.as_deref()) else {
            return Links::Unreadable;
        };
        if !open {
            continue;
        }
        if from.eq_ignore_ascii_case(repo) {
            on.insert(n);
        } else {
            other += 1;
        }
    }
    let on: Vec<u64> = on.into_iter().collect();
    match (on.is_empty(), other) {
        (true, 0) => Links::None,
        (false, 0) => Links::On(on),
        (_, other) => Links::Elsewhere { on, other },
    }
}

/// Every issue of `repo` that an issue is linked as blocked by, open or
/// closed: what the field writer must not link again. A link with no
/// repository read counts as one of `repo`, so a write is skipped rather
/// than doubled.
pub fn link_numbers(links: &[Link], repo: &str) -> Vec<u64> {
    let mut on: Vec<u64> = links
        .iter()
        .filter(|l| {
            l.repo
                .as_deref()
                .is_none_or(|r| r.eq_ignore_ascii_case(repo))
        })
        .filter_map(|l| l.number)
        .collect();
    on.sort_unstable();
    on.dedup();
    on
}
