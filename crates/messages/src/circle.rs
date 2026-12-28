//! Requests that come back: through a chain of factories, or as tickets
//! that wait on each other.

use std::collections::HashMap;

use queue::{Graph, would_cycle};

use crate::{FactoryName, Request, Sender, TicketRef, Verdict, Why};

/// The most factories a request goes through without a person, the first
/// asking one and the asked one counted.
pub const CHAIN_MAX: usize = 3;

/// The factories a request from `asking` came through: those of each request
/// that `asking` was filed for, then its own.
pub fn chain(asking: &TicketRef, open: &[Request]) -> Vec<FactoryName> {
    let came = open.iter().filter(|r| r.filed() == *asking);
    let mut chain: Vec<FactoryName> = Vec::new();
    for factory in came.flat_map(|r| &r.through).chain([&asking.factory]) {
        if !chain.contains(factory) {
            chain.push(factory.clone());
        }
    }
    chain
}

/// Whether a request that came through `chain` may go on to `to`. One that
/// comes back to a factory, or reaches one too many, needs a person.
pub fn may_go_on(chain: &[FactoryName], to: &FactoryName, by: &Sender) -> Verdict {
    if matches!(by, Sender::Person { .. }) {
        Verdict::Take
    } else if chain.contains(to) {
        Verdict::AskPerson(Why::ComesBack)
    } else if chain.len() >= CHAIN_MAX {
        Verdict::AskPerson(Why::LongChain)
    } else {
        Verdict::Take
    }
}

/// Tickets that wait on each other in a circle, the first one again at the
/// end, or None. Each pair is a ticket and one it waits on: the asking
/// ticket on its request's issue, and a blocked ticket on its blocker.
/// Without the second sort a circle through a blocked ticket is missed.
pub fn circle(waits: &[(TicketRef, TicketRef)]) -> Option<Vec<TicketRef>> {
    // The queue's graph takes numbers, so each ticket gets one.
    let mut tickets: Vec<&TicketRef> = Vec::new();
    let mut numbers: HashMap<&TicketRef, u64> = HashMap::new();
    let mut number = |t| {
        *numbers.entry(t).or_insert_with(|| {
            tickets.push(t);
            tickets.len() as u64 - 1
        })
    };
    let edges: Vec<(u64, u64)> = waits.iter().map(|(f, o)| (number(f), number(o))).collect();
    let mut graph = Graph::default();
    for (from, on) in edges {
        if let Some(path) = would_cycle(&graph, from, on) {
            return Some(path.iter().map(|&n| tickets[n as usize].clone()).collect());
        }
        graph.add(from, on);
    }
    None
}
