//! That the queue's dead ends are said once (#1410).

use std::collections::{BTreeMap, BTreeSet};

use queue::{By, Hard, MOST, Pair, Report, Told, TooMany, Why, plan, report};

use crate::plan::by;

/// The report on a queue of these edges and holds, with these issues unread.
fn of(edges: &[Hard], held: &[(u64, Why)], unread: &[u64]) -> Report {
    let held: BTreeMap<u64, Why> = held.iter().copied().collect();
    let plan = plan(edges, &held, &BTreeSet::new()).map_err(|e| e.to_string());
    report("shop", 0, &unread.iter().copied().collect(), plan)
}

fn marked(pairs: &[(u64, u64)]) -> Vec<Hard> {
    by(By::Marker, pairs)
}

const NOTHING: [&str; 0] = [];

#[test]
fn a_dead_end_is_said_once_while_it_stands() {
    let held = [(5, Why::Approval)];
    let dead = of(&marked(&[(6, 5), (2, 3), (3, 2)]), &held, &[]);
    let lines = [
        "shop: queue: #5 needs approval. 1 issue waits on it: #6",
        "shop: queue: These wait on each other: #2 on #3 on #2. To cut: #2 waits on #3, \
         said by a blocked marker",
    ];
    let mut told = Told::default();
    assert_eq!(told.lines(&dead), lines);
    assert_eq!(told.lines(&dead), NOTHING);
    assert_eq!(told.lines(&of(&[], &[], &[])), NOTHING);
    assert_eq!(told.lines(&dead), lines, "it came back");
}

#[test]
fn more_behind_a_dead_end_is_no_news_and_another_reason_is() {
    let mut told = Told::default();
    let behind = |last: u64, why| {
        let edges: Vec<(u64, u64)> = (2..=last).map(|n| (n, 1)).collect();
        of(&marked(&edges), &[(1, why)], &[])
    };
    assert_eq!(told.lines(&behind(2, Why::Approval)).len(), 1);
    assert_eq!(told.lines(&behind(18, Why::Approval)), NOTHING);
    let asks = "shop: queue: #1 asks a question that nobody has answered. \
                1 issue waits on it: #2";
    assert_eq!(told.lines(&behind(2, Why::Question)), [asks]);
}

/// The edge to cut can change with who wrote what: the circle is the same.
#[test]
fn a_cycle_is_known_by_its_issues_in_their_order() {
    let mut told = Told::default();
    let round = of(&marked(&[(1, 5), (5, 9), (9, 1)]), &[], &[]);
    let mut listed = by(By::Part, &[(1, 5), (5, 9)]);
    listed.extend(marked(&[(9, 1)]));
    let listed = of(&listed, &[], &[]);
    assert_ne!(round.cycles[0].ask.cycle, listed.cycles[0].ask.cycle);
    assert_eq!(told.lines(&round).len(), 1);
    assert_eq!(told.lines(&listed), NOTHING);
    let other_way = of(&marked(&[(5, 1), (9, 5), (1, 9)]), &[], &[]);
    assert_eq!(told.lines(&other_way).len(), 1, "other edges");
}

#[test]
fn a_read_that_is_not_whole_forgets_nothing() {
    let held = [(5, Why::Person)];
    let mut stands = of(&marked(&[(6, 5), (2, 3), (3, 2)]), &held, &[]);
    stands.stays = vec![Pair { from: 8, on: 7 }];
    let mut told = Told::default();
    assert_eq!(told.lines(&stands).len(), 3);
    let failed = report("shop", 0, &BTreeSet::new(), Err("timed out".into()));
    assert_eq!(told.lines(&failed), NOTHING, "the loop says it");
    assert_eq!(told.lines(&of(&[], &[], &[9])), NOTHING);
    assert_eq!(told.lines(&stands), NOTHING);
    // What such a read does find is news all the same, once.
    let more = of(&marked(&[(6, 4)]), &[(4, Why::Person)], &[9]);
    assert_eq!(told.lines(&more).len(), 1);
    assert_eq!(told.lines(&more), NOTHING);
}

#[test]
fn a_refused_link_is_said_once() {
    let mut r = of(&[], &[], &[]);
    r.stays = vec![Pair { from: 3, on: 2 }];
    let mut told = Told::default();
    let line = "shop: queue: The code host refused to take back industry's link that says \
                #3 waits on #2. A person removes it on #3";
    assert_eq!(told.lines(&r), [line]);
    assert_eq!(told.lines(&r), NOTHING);
    r.stays.push(Pair { from: 4, on: 2 });
    assert_eq!(told.lines(&r).len(), 1);
}

#[test]
fn a_queue_over_the_limit_is_said_once_with_what_is_not_done() {
    let over = |plan: Option<usize>, places: Option<usize>| {
        let many = |found: Option<usize>| found.map(|found| TooMany { found, most: MOST });
        let failed = plan.map_or(Ok(Default::default()), |_| Err("over".to_owned()));
        let mut r = report("shop", 0, &BTreeSet::new(), failed);
        r.limit.plan = many(plan);
        r.limit.places = many(places);
        r
    };
    let start = "shop: queue: 257 issues have an edge, more than the 256 that are taken:";
    let mut told = Told::default();
    let cycles = format!("{start} no cycle is looked for");
    assert_eq!(told.lines(&over(Some(257), None)), [cycles.as_str()]);
    assert_eq!(told.lines(&over(Some(258), None)), NOTHING, "another count");
    let both = format!("{cycles}, and what others wait on keeps its own place in the order");
    assert_eq!(told.lines(&over(Some(257), Some(257))), [both.as_str()]);
    // A failed sync does not say that it is under the limit, a whole one does.
    let failed = report("shop", 0, &BTreeSet::new(), Err("timed out".into()));
    assert_eq!(told.lines(&failed), NOTHING);
    assert_eq!(told.lines(&over(Some(257), Some(257))), NOTHING);
    assert_eq!(told.lines(&over(None, None)), NOTHING);
    assert_eq!(told.lines(&over(Some(257), None)), [cycles]);
    let places = format!("{start} what others wait on keeps its own place in the order");
    assert_eq!(Told::default().lines(&over(None, Some(257))), [places]);
}
