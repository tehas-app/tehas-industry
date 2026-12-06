//! `queue::blocked` on typed inputs: tehas-ports' markers as the adapter
//! reads them, and the native links as the caller read them. How a marker
//! is written in text is the adapter's, tested there.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use queue::Unnamed;
use queue::{
    BlockedLink, Held, Linked, Links, Note, Reads, Says, held_by, last_marker, link_numbers, links,
    marker, named,
};
use tehas_ports::{ItemName, MarkName, Marker, MarkerKind, ProjectName, Ref, TicketKey};

fn here(n: u64) -> Ref<TicketKey> {
    Ref::Here(TicketKey::Number(NonZeroU64::new(n).unwrap()))
}

fn on(ns: &[u64]) -> Marker {
    Marker::Blocked {
        by: ns.iter().map(|n| here(*n)).collect(),
    }
}

fn bare(read: Option<Marker>) -> Marker {
    Marker::Bare {
        kind: MarkerKind::Blocked,
        read: read.map(Box::new),
    }
}

fn unreadable() -> Marker {
    Marker::Unreadable {
        kind: MarkerKind::Blocked,
    }
}

#[test]
fn the_first_wrapped_marker_that_reads_counts_then_a_bare_one() {
    assert_eq!(marker(&[on(&[12, 34])], Reads::Any), Says::On(vec![12, 34]));
    assert_eq!(marker(&[], Reads::Any), Says::None);
    assert_eq!(
        marker(&[bare(Some(on(&[5]))), on(&[6])], Reads::Any),
        Says::On(vec![6])
    );
    assert_eq!(
        marker(&[bare(Some(on(&[5]))), unreadable()], Reads::Any),
        Says::On(vec![5])
    );
    assert_eq!(marker(&[bare(None)], Reads::Any), Says::Unreadable);
    // A hold reads only wrapped markers, and skips one that does not read.
    assert_eq!(marker(&[bare(Some(on(&[5])))], Reads::Wrapped), Says::None);
    assert_eq!(
        marker(
            &[bare(Some(on(&[5]))), unreadable(), on(&[6])],
            Reads::Wrapped
        ),
        Says::On(vec![6])
    );
    assert_eq!(
        marker(&[bare(Some(on(&[5]))), unreadable()], Reads::Wrapped),
        Says::Unreadable
    );
}

/// A marker the port would not let read, or one naming what the queue
/// cannot name, reads as unreadable: it holds, never as no marker.
#[test]
fn a_marker_outside_the_ports_limits_does_not_read() {
    let over: Vec<u64> = (1..=21).collect();
    assert_eq!(marker(&[on(&over)], Reads::Any), Says::Unreadable);
    assert_eq!(marker(&[on(&[])], Reads::Any), Says::Unreadable);
    let elsewhere = Marker::Blocked {
        by: vec![Ref::Elsewhere {
            project: ProjectName::new("acme/api"),
            item: ItemName::new("acme/api#5"),
        }],
    };
    assert_eq!(marker(&[elsewhere], Reads::Wrapped), Says::Unreadable);
    // Other kinds are not blocked markers.
    let other = Marker::Project {
        name: MarkName::new("industry:hold").unwrap(),
        key: None,
        fields: vec![],
    };
    assert_eq!(
        marker(&[other, Marker::HoldCleared, Marker::Unknown], Reads::Any),
        Says::None
    );
}

#[test]
fn the_newest_text_with_a_marker_says_it() {
    let a = [on(&[1])];
    let b: [Marker; 0] = [];
    let c = [unreadable()];
    assert_eq!(last_marker([&a[..], &b[..]]), Says::On(vec![1]));
    assert_eq!(last_marker([&a[..], &c[..], &b[..]]), Says::Unreadable);
    assert_eq!(last_marker([&b[..]]), Says::None);
}

#[test]
fn every_marker_of_every_text_is_named() {
    let body = [bare(Some(on(&[7])))];
    let one = [on(&[3, 4]), on(&[5])];
    let other = [on(&[4])];
    assert_eq!(
        named([&one[..], &other[..], &body[..]]),
        Some(vec![3, 4, 5, 7])
    );
    assert_eq!(named(std::iter::empty()), Some(vec![]));
}

/// The ports' law `markers::an_unreadable_marker_is_kept`, as the queue
/// takes it: a marker that does not read is never dropped, so it names
/// nothing for sure and holds.
#[test]
fn an_unreadable_marker_is_kept_and_names_nothing_for_sure() {
    for bad in [
        vec![unreadable()],
        vec![on(&[3]), unreadable()],
        vec![bare(None)],
    ] {
        assert_eq!(named([&bad[..]]), None, "{bad:?}");
    }
}

fn note(author: &str, markers: Vec<Marker>) -> Note {
    Note {
        author: Some(author.to_owned()),
        markers,
        ..Note::default()
    }
}

fn allowed() -> BTreeSet<String> {
    BTreeSet::from(["acme-bot".to_owned()])
}

#[test]
fn a_hold_reads_the_newest_counted_wrapped_marker() {
    let comments = [
        note("acme-bot", vec![on(&[1])]),
        note("acme-bot[bot]", vec![on(&[2])]),
        note("mallory", vec![on(&[3])]),
        note("acme-bot", vec![bare(Some(on(&[4])))]),
    ];
    assert_eq!(held_by(&comments, &[], &allowed()), Held::On(vec![2]));
    let newer = [
        note("acme-bot", vec![on(&[1])]),
        note("acme-bot", vec![unreadable()]),
    ];
    assert_eq!(held_by(&newer, &[], &allowed()), Held::Unreadable);
}

#[test]
fn a_hold_without_a_counted_marker_says_why() {
    assert_eq!(
        held_by(&[], &[], &allowed()),
        Held::Unnamed(Unnamed::NoMarker)
    );
    assert_eq!(
        held_by(&[], &[on(&[5])], &allowed()),
        Held::Unnamed(Unnamed::InBody)
    );
    let mut edited = note("acme-bot", vec![on(&[1])]);
    edited.edited = true;
    edited.editor = Some("mallory".into());
    assert_eq!(
        held_by(&[edited.clone()], &[], &allowed()),
        Held::Unnamed(Unnamed::Edited)
    );
    edited.editor = Some("acme-bot[bot]".into());
    assert_eq!(
        held_by(&[edited.clone()], &[], &allowed()),
        Held::On(vec![1])
    );
    edited.editor = None;
    assert_eq!(
        held_by(&[edited], &[], &allowed()),
        Held::Unnamed(Unnamed::Edited)
    );
}

fn link(n: u64, open: bool, repo: &str) -> BlockedLink {
    BlockedLink {
        number: Some(n),
        open: Some(open),
        repo: Some(repo.to_owned()),
    }
}

fn whole(links: Vec<BlockedLink>) -> Linked {
    Linked { links, whole: true }
}

#[test]
fn links_read_as_the_dispatcher_holds_on_them() {
    let repo = "acme/web";
    assert_eq!(links(&whole(vec![]), repo), Links::None);
    assert_eq!(
        links(&whole(vec![link(5, true, repo)]), repo),
        Links::On(vec![5])
    );
    assert_eq!(links(&whole(vec![link(5, false, repo)]), repo), Links::None);
    assert_eq!(
        links(
            &whole(vec![link(5, true, "acme/api"), link(9, true, "Acme/Web")]),
            repo
        ),
        Links::Elsewhere {
            on: vec![9],
            other: 1
        }
    );
    assert_eq!(
        links(&whole(vec![link(9, true, repo), link(3, true, repo)]), repo),
        Links::On(vec![3, 9])
    );
}

#[test]
fn links_split_into_named_and_held_on_something_unnamed() {
    assert_eq!(Links::None.split(), (vec![], false));
    assert_eq!(Links::On(vec![5]).split(), (vec![5], false));
    let elsewhere = Links::Elsewhere {
        on: vec![5],
        other: 1,
    };
    assert_eq!(elsewhere.split(), (vec![5], true));
    assert_eq!(Links::Unreadable.split(), (vec![], true));
}

#[test]
fn links_that_do_not_all_read_hold() {
    let repo = "acme/web";
    assert_eq!(links(&Linked::default(), repo), Links::Unreadable);
    let cut = Linked {
        links: vec![link(5, false, repo)],
        whole: false,
    };
    assert_eq!(links(&cut, repo), Links::Unreadable);
    let no_state = BlockedLink {
        open: None,
        ..link(5, true, repo)
    };
    assert_eq!(links(&whole(vec![no_state]), repo), Links::Unreadable);
}

#[test]
fn every_link_of_the_repository_counts_against_a_second_write() {
    let repo = "acme/web";
    let no_repo = BlockedLink {
        repo: None,
        ..link(7, true, repo)
    };
    let read = [
        link(9, false, repo),
        link(2, true, repo),
        link(4, true, "acme/api"),
        no_repo,
    ];
    assert_eq!(link_numbers(&read, repo), [2, 7, 9]);
    assert!(link_numbers(&[], repo).is_empty());
}
