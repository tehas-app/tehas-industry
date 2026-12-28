//! The fixtures several queue test modules build the same way: an item,
//! a view from short tuples, and a version from its text.

use std::collections::BTreeMap;

use proptest::prelude::ProptestConfig;
use proptest::test_runner::RngSeed;
use queue::milestone::Version;
use queue::{Epic, Item, State, View};

pub fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("issue {issue}"),
        state,
    }
}

/// A view from short tuples: epics as (epic, parts in chain order), loose
/// issues on their own.
pub fn view(epics: Vec<(u64, Vec<(u64, State)>)>, loose: Vec<(u64, State)>) -> View {
    View {
        epics: epics
            .into_iter()
            .map(|(epic, parts)| {
                let parts = parts.into_iter().map(|(n, s)| item(n, s)).collect();
                (
                    epic,
                    Epic {
                        epic,
                        title: format!("epic {epic}"),
                        parts,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>(),
        loose: loose
            .into_iter()
            .map(|(n, s)| (n, item(n, s)))
            .collect::<BTreeMap<_, _>>(),
        releases: BTreeMap::new(),
        working: Default::default(),
        refreshing: Default::default(),
        unread: Default::default(),
    }
}

pub fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

/// How the property tests run: the same cases each time, so a red run is the
/// change's and not the day's, and no file of failures beside the tests.
/// `PROPTEST_CASES` asks for more cases.
pub fn fixed() -> ProptestConfig {
    ProptestConfig {
        rng_seed: RngSeed::Fixed(1408),
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}
