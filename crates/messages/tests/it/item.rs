//! Which ticket a name and a number stand for.

use messages::Item;
use tehas_ports::{
    At, Branch, Facts, Got, Outcome, ProjectId, ProjectName, Revision, StableId, TicketDigest,
    TicketState, WebLink,
};

use crate::support::number;

fn item(name: &str, project: Option<&str>, id: Option<&str>) -> Item {
    Item {
        project: ProjectName::new(name),
        project_id: project.map(ProjectId::new),
        id: id.map(|id| StableId::new(id).unwrap()),
    }
}

/// What the site says today of the same.
fn now(item: &Item) -> (Got<Facts>, TicketDigest) {
    let mut facts = Facts::new(item.project.clone(), Branch::new("main").unwrap());
    facts.id = item.project_id.clone();
    let link = WebLink::new("https://example.org/port/5").unwrap();
    let (at, revision) = (At::new(1), Revision::new("r1"));
    let mut ticket = TicketDigest::new(number(5), TicketState::Open, at, at, revision, link);
    ticket.stable_id = item.id.clone();
    (Ok(facts), ticket)
}

fn is(kept: &Item, today: &Item) -> Option<bool> {
    let (facts, ticket) = now(today);
    kept.is(&facts, Some(&ticket))
}

#[test]
fn a_ticket_is_told_from_another_with_its_name_and_number() {
    let kept = item("acme/port", Some("p1"), Some("i5"));
    let same = [
        kept.clone(),
        // It was renamed, or the site gives less today.
        item("acme/pier", Some("p1"), Some("i5")),
        item("acme/port", Some("p1"), None),
        item("Acme/Port", None, Some("i5")),
        item("acme/port", None, None),
    ];
    for today in same {
        assert_eq!(is(&kept, &today), Some(true), "{today:?}");
        assert_eq!(is(&today, &kept), Some(true), "{today:?}");
    }
    let others = [
        item("acme/port", Some("p2"), Some("i5")),
        item("acme/port", Some("p1"), Some("i6")),
        item("acme/port", Some("p2"), None),
        item("acme/port", None, Some("i6")),
        item("acme/pier", None, None),
    ];
    for today in others {
        assert_eq!(is(&kept, &today), Some(false), "{today:?}");
        assert_eq!(is(&today, &kept), Some(false), "{today:?}");
    }
}

/// A site that says nothing of the project decides by the ticket's id, and
/// without one nothing is known.
#[test]
fn what_was_not_read_is_not_known() {
    let kept = item("acme/port", Some("p1"), Some("i5"));
    let (facts, ticket) = now(&kept);
    let failed = || Err(Outcome::Forbidden);
    assert_eq!(kept.is(&failed(), Some(&ticket)), Some(true));
    assert_eq!(kept.is(&failed(), None), None);
    assert_eq!(kept.is(&facts, None), Some(true));
    let (_, other) = now(&item("acme/port", Some("p1"), Some("i6")));
    assert_eq!(kept.is(&failed(), Some(&other)), Some(false));
}
