//! Requests that come back.

use messages::{CHAIN_MAX, FactoryName, TicketRef, Verdict, Why, chain, circle, may_go_on};

use crate::support::{factory, filed, person, senders, ticket};

fn names(list: &[&str]) -> Vec<FactoryName> {
    list.iter().map(|f| factory(f)).collect()
}

#[test]
fn a_ticket_nobody_asked_for_starts_a_chain() {
    let a1 = ticket("a", 1);
    assert_eq!(chain(&a1, &[]), names(&["a"]));
    // A request of its own is not one it was filed for.
    let own = filed(1, &a1, &ticket("b", 5), &["a"]);
    assert_eq!(chain(&a1, &[own]), names(&["a"]));
}

#[test]
fn a_ticket_of_a_request_goes_on_with_its_chain() {
    let (a1, b5, c9) = (ticket("a", 1), ticket("b", 5), ticket("c", 9));
    let first = filed(1, &a1, &b5, &["a"]);
    assert_eq!(chain(&b5, std::slice::from_ref(&first)), names(&["a", "b"]));
    let second = filed(2, &b5, &c9, &["a", "b"]);
    assert_eq!(
        chain(&c9, &[first, second.clone()]),
        names(&["a", "b", "c"])
    );
    // The first one is over and gone from the list: the chain stays whole.
    assert_eq!(chain(&c9, &[second]), names(&["a", "b", "c"]));
}

#[test]
fn a_ticket_filed_for_two_requests_carries_both_chains() {
    let b5 = ticket("b", 5);
    let open = [
        filed(1, &ticket("a", 1), &b5, &["a"]),
        filed(2, &ticket("c", 3), &b5, &["a", "c"]),
    ];
    assert_eq!(chain(&b5, &open), names(&["a", "c", "b"]));
}

#[test]
fn a_request_that_comes_back_needs_a_person() {
    let b5 = ticket("b", 5);
    let open = [filed(1, &ticket("a", 1), &b5, &["a"])];
    let through = chain(&b5, &open);
    for by in senders() {
        let want = if by == person() {
            Verdict::Take
        } else {
            Verdict::AskPerson(Why::ComesBack)
        };
        assert_eq!(may_go_on(&through, &factory("a"), &by), want, "{by:?}");
        assert_eq!(may_go_on(&through, &factory("c"), &by), Verdict::Take);
    }
}

#[test]
fn a_fourth_factory_needs_a_person() {
    assert_eq!(CHAIN_MAX, 3);
    let agent = &senders()[1];
    let d = factory("d");
    assert_eq!(may_go_on(&names(&["a"]), &d, agent), Verdict::Take);
    assert_eq!(may_go_on(&names(&["a", "b"]), &d, agent), Verdict::Take);
    let three = names(&["a", "b", "c"]);
    assert_eq!(
        may_go_on(&three, &d, agent),
        Verdict::AskPerson(Why::LongChain)
    );
    assert_eq!(may_go_on(&three, &d, &person()), Verdict::Take);
}

#[test]
fn a_circle_through_a_blocked_ticket_is_found() {
    let (a1, b5, b6) = (ticket("a", 1), ticket("b", 5), ticket("b", 6));
    // a1 asked b and got b5, and b6 asked a and got a1.
    let requests = [(a1.clone(), b5.clone()), (b6.clone(), a1.clone())];
    assert_eq!(circle(&requests), None);
    // b5 is blocked by b6, which no request says.
    let mut waits = requests.to_vec();
    waits.push((b5.clone(), b6.clone()));
    assert_eq!(circle(&waits), Some(vec![b5, b6, a1, ticket("b", 5)]));
}

#[test]
fn a_ticket_that_waits_on_itself_is_a_circle() {
    let a1 = ticket("a", 1);
    assert_eq!(
        circle(&[(a1.clone(), a1.clone())]),
        Some(vec![a1.clone(), a1])
    );
}

#[test]
fn the_same_number_of_two_factories_is_two_tickets() {
    let (a1, b1) = (ticket("a", 1), ticket("b", 1));
    assert_eq!(circle(&[(a1, b1.clone()), (b1, ticket("a", 2))]), None);
}

/// Every set of waits between three tickets: a circle is given exactly when
/// one is there, and each step of it is one of the waits.
#[test]
fn a_circle_is_given_exactly_when_there_is_one() {
    let nodes = [ticket("a", 1), ticket("a", 2), ticket("b", 1)];
    let pairs: Vec<(usize, usize)> = (0..3).flat_map(|f| (0..3).map(move |t| (f, t))).collect();
    let mut found = 0;
    for set in 0..1_u32 << pairs.len() {
        let on: Vec<(usize, usize)> = (0..pairs.len())
            .filter(|i| set & (1 << i) != 0)
            .map(|i| pairs[i])
            .collect();
        // Who reaches whom, by one more step each time.
        let mut reach = [[false; 3]; 3];
        for &(f, t) in &on {
            reach[f][t] = true;
        }
        for via in 0..3 {
            for f in 0..3 {
                for t in 0..3 {
                    reach[f][t] |= reach[f][via] && reach[via][t];
                }
            }
        }
        let there = (0..3).any(|n| reach[n][n]);
        let waits: Vec<(TicketRef, TicketRef)> = on
            .iter()
            .map(|&(f, t)| (nodes[f].clone(), nodes[t].clone()))
            .collect();
        let got = circle(&waits);
        assert_eq!(got.is_some(), there, "{on:?}");
        if let Some(path) = got {
            found += 1;
            assert!(path.len() >= 2, "{on:?}");
            assert_eq!(path.first(), path.last(), "{on:?}");
            for step in path.windows(2) {
                assert!(
                    waits.contains(&(step[0].clone(), step[1].clone())),
                    "{on:?}: {path:?}"
                );
            }
        }
    }
    assert!(found > 0);
}
