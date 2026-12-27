//! Samples the tests share.

use std::collections::BTreeMap;

use managers::{Manager, RawManagers, RawSeat};
use messages::FactoryName;

pub fn factory(name: &str) -> FactoryName {
    FactoryName::new(name)
}

pub fn project(name: &str) -> Manager {
    Manager::Project(factory(name))
}

pub fn raw_seat(charter: &[(&str, &str)]) -> RawSeat {
    let line = |(a, m): &(&str, &str)| ((*a).to_owned(), (*m).to_owned());
    RawSeat {
        pool: "managers".into(),
        model: "coder".into(),
        tokens_per_day: 200_000,
        charter: charter.iter().map(line).collect(),
    }
}

/// A program manager and the manager of the factory `web`, with these lines.
pub fn raw(program: &[(&str, &str)], web: &[(&str, &str)]) -> RawManagers {
    RawManagers {
        people: vec!["alice".into()],
        program: Some(raw_seat(program)),
        projects: BTreeMap::from([(factory("web"), raw_seat(web))]),
    }
}
