//! The three reads the real adapter host refuses whole on a handle of a
//! person (the laws of tehas-app/tehas-factory#5591): `board.work_item`,
//! `tickets.what_is` and `tickets.filed_by`. The test site must answer as
//! that host does, so a read of these three on a person's handle cannot
//! stand green here while it is refused on a real host. The App takes
//! them; the person does not, and is refused with nothing sent.

use std::num::NonZeroU64;
use std::sync::Arc;

use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountId, Actor, At, BoardAsk, Bound, Caller, Depth, Outcome, PersonKey, Scope, Site,
};

fn caller() -> Caller {
    Caller::new("workshop.test")
}

/// A world with ticket 7 and one person, and the site over it.
fn rigged() -> (World, crate::ports_forward::PassSite) {
    let world = World::new();
    world
        .clone()
        .ticket(7, |t| t.title("seven").author("jules"));
    world.clone().person("a-person-key", "jules");
    let site = crate::ports_forward::PassSite::with(
        Arc::new(FakeSite::new(&world)),
        crate::ports_forward::Hooks::default(),
    );
    (world, site)
}

fn filed(bound: u32) -> Bound {
    Bound::new(bound).unwrap_or(tehas_ports::ALL_MAX)
}

/// The three reads as the App: taken, as the host takes them.
#[test]
fn the_app_takes_the_reads_of_a_ticket_its_number_and_its_filings() {
    let (world, site) = rigged();
    site.board(&Actor::Ours(Scope::Read), caller())
        .expect("the App opens the board")
        .work_item(&world.key(7), &BoardAsk::new(Depth::All))
        .expect("the App reads the ticket");
    let mut tickets = site
        .tickets(&Actor::Ours(Scope::Read), caller())
        .expect("the App opens the tickets");
    tickets
        .what_is(NonZeroU64::new(7).unwrap())
        .expect("the App asks what the number is");
    tickets
        .filed_by(&AccountId::new("7"), At::new(0), filed(10))
        .expect("the App looks through what an account filed");
}

/// The same three reads on a handle of a person: refused whole, with
/// nothing sent, as the host refuses them (decision 14, the laws of
/// tehas-app/tehas-factory#5591). What a person may still read stands
/// elsewhere on the site; these three do not.
#[test]
fn a_person_is_refused_the_ticket_its_number_and_the_filings() {
    let (world, site) = rigged();
    let person = Actor::Person(PersonKey::new("a-person-key"));
    assert_eq!(
        site.board(&person, caller())
            .expect("a person opens a board")
            .work_item(&world.key(7), &BoardAsk::new(Depth::All)),
        Err(Outcome::Forbidden),
        "the host refuses a person's read of a ticket whole"
    );
    let mut tickets = site
        .tickets(&person, caller())
        .expect("a person opens the tickets");
    assert_eq!(
        tickets.what_is(NonZeroU64::new(7).unwrap()),
        Err(Outcome::Forbidden),
        "the host refuses a person's asking what a number is"
    );
    assert_eq!(
        tickets.filed_by(&AccountId::new("7"), At::new(0), filed(10)),
        Err(Outcome::Forbidden),
        "the host refuses a person's search for filings"
    );
}
