//! The route words of a port call's arguments that have a shape of their
//! own (tehas-app/tehas-factory#4569): what the GitHub adapter's route table says the host fills
//! "from the typed arguments of the port call in flight", made as that
//! adapter's own fill makes them (the replay of its `adapter_export.rs`
//! over its `tests/recorded_transport`). Each word is a value of the
//! route's variable of its name; the gate types it by the route's `ty`
//! and refuses one the type does not take. An argument that narrows a
//! read where no word carries the narrowing holds the call (`None`): its
//! routes would otherwise send a null, and answer more than was asked.

use tehas_ports::{
    BoardAsk, Branch, ChangeAsk, ChangeFilter, ChangeStates, Filter, HappenedKind, TagName,
};

/// One call's words: each route variable's name and its values.
pub(super) type Words = Vec<(&'static str, Vec<String>)>;

/// The aliases of a question by number: alias k is `nk`, beside `usek`.
const NUMBERS: [&str; 10] = ["n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9"];
const USED: [&str; 10] = [
    "use0", "use1", "use2", "use3", "use4", "use5", "use6", "use7", "use8", "use9",
];

/// The item types of a history's `types`, each with the kind of
/// happening it gives, in the order the adapter lists them.
const HISTORY_TYPES: [(HappenedKind, &str); 14] = [
    (HappenedKind::Marked, "LABELED_EVENT"),
    (HappenedKind::Unmarked, "UNLABELED_EVENT"),
    (HappenedKind::Assigned, "ASSIGNED_EVENT"),
    (HappenedKind::Unassigned, "UNASSIGNED_EVENT"),
    (HappenedKind::Targeted, "MILESTONED_EVENT"),
    (HappenedKind::Targeted, "DEMILESTONED_EVENT"),
    (HappenedKind::Retitled, "RENAMED_TITLE_EVENT"),
    (HappenedKind::Closed, "CLOSED_EVENT"),
    (HappenedKind::Reopened, "REOPENED_EVENT"),
    (HappenedKind::Kind, "ISSUE_TYPE_ADDED_EVENT"),
    (HappenedKind::Kind, "ISSUE_TYPE_CHANGED_EVENT"),
    (HappenedKind::Kind, "ISSUE_TYPE_REMOVED_EVENT"),
    (HappenedKind::BlockerAdded, "BLOCKED_BY_ADDED_EVENT"),
    (HappenedKind::BlockerRemoved, "BLOCKED_BY_REMOVED_EVENT"),
];

/// A history's `types`: every item type for no `only`, else the types of
/// the kinds named. None where the types cannot ask what `only` names: a
/// kind no item type gives (the priority, the unknown), or no kind, which
/// the types cannot tell apart from every type; the history's routes then
/// take no `types`, and are refused.
pub(super) fn history_types(only: Option<&[HappenedKind]>) -> Words {
    let types: Option<Vec<String>> = match only {
        None => Some(HISTORY_TYPES.iter().map(|(_, t)| t.to_string()).collect()),
        Some(only)
            if !only.is_empty()
                && only
                    .iter()
                    .all(|k| HISTORY_TYPES.iter().any(|(kind, _)| kind == k)) =>
        {
            Some(
                HISTORY_TYPES
                    .iter()
                    .filter(|(kind, _)| only.contains(kind))
                    .map(|(_, t)| t.to_string())
                    .collect(),
            )
        }
        Some(_) => None,
    };
    types.map(|t| vec![("types", t)]).unwrap_or_default()
}

/// A branch's `ref`: its name under `refs/heads/`.
pub(super) fn branch_ref(name: &Branch) -> Words {
    vec![("ref", vec![format!("refs/heads/{}", name.as_str())])]
}

/// A tag's `ref`: its name under `refs/tags/`.
pub(super) fn tag_ref(name: &TagName) -> Words {
    vec![("ref", vec![format!("refs/tags/{}", name.as_str())])]
}

/// A ticket filter's words: none, for a filter that narrows nothing. One
/// that narrows holds the call: the list's `states`, `labels` and
/// `milestone` are no words the adapter's fill makes, and no other read of
/// tickets takes a word of it.
pub(super) fn filter(f: &Filter) -> Option<Words> {
    (*f == Filter::default()).then(Vec::new)
}

/// A board's ask's words: none, for an ask whose ticket filter narrows
/// nothing. One that narrows holds the call, as a ticket filter does: no
/// read of the board takes a word of it.
pub(super) fn board_ask(a: &BoardAsk) -> Option<Words> {
    filter(&a.filter)
}

/// A change filter's words. For numbers, each alias `nk` the k-th number
/// beside `usek` true, every alias past them `0` beside false, as the
/// adapter's `by_number_words`. Otherwise the `states` taken, the `order`
/// and `direction` of the list, updated newest first where a merge or an
/// update time is named and created oldest first otherwise, as its
/// `pulls_words`, and the `head` branch where one is named. An author,
/// closing blueprints and the times are taken by the adapter from what
/// the list selects, and give no word. Held: more numbers than the ten
/// aliases, and a mark, which no word of the fill carries.
pub(super) fn change_filter(f: &ChangeFilter) -> Option<Words> {
    if !f.carrying.is_empty() || f.numbers.len() > NUMBERS.len() {
        return None;
    }
    if !f.numbers.is_empty() {
        let mut words = Words::new();
        for (k, (n, used)) in NUMBERS.iter().zip(USED).enumerate() {
            let (no, is) = match f.numbers.get(k) {
                Some(no) => (no.get().to_string(), "true"),
                None => ("0".to_string(), "false"),
            };
            words.push((n, vec![no]));
            words.push((used, vec![is.to_string()]));
        }
        return Some(words);
    }
    let (order, direction) = if f.merged_since.is_some() || f.updated_since.is_some() {
        ("UPDATED_AT", "DESC")
    } else {
        ("CREATED_AT", "ASC")
    };
    let mut words = states_and_head(f);
    words.push(("order", vec![order.to_string()]));
    words.push(("direction", vec![direction.to_string()]));
    Some(words)
}

/// A board's ask of changes: the `states` and the `head` of its filter,
/// which the board's lists carry alone. Held: a filter past them, an
/// author, a mark, closing blueprints, a time or numbers, which no word
/// of those lists carries.
pub(super) fn change_ask(a: &ChangeAsk) -> Option<Words> {
    let f = &a.filter;
    let past = f.author.is_some()
        || !f.carrying.is_empty()
        || !f.closing.is_empty()
        || f.merged_since.is_some()
        || f.updated_since.is_some()
        || !f.numbers.is_empty();
    (!past).then(|| states_and_head(f))
}

/// The `states` a change filter takes, as the adapter's `pull_states`,
/// and its `head` branch where one is named.
fn states_and_head(f: &ChangeFilter) -> Words {
    let states: &[&str] = match f.states {
        ChangeStates::Open => &["OPEN"],
        ChangeStates::Merged => &["MERGED"],
        ChangeStates::Closed => &["CLOSED"],
        ChangeStates::All => &["OPEN", "MERGED", "CLOSED"],
    };
    let mut words: Words = vec![("states", states.iter().map(|s| s.to_string()).collect())];
    if let Some(head) = &f.head {
        words.push(("head", vec![head.as_str().to_string()]));
    }
    words
}

/// A history's `types` for the kinds `only` names: each kind's item types,
/// in the adapter's order and not the order asked, written out here so a
/// change of the table fails the law.
#[cfg(test)]
mod laws {
    use super::history_types;
    use tehas_ports::HappenedKind;

    /// The `types` of `only`, or None where the history is held.
    fn types(only: &[HappenedKind]) -> Option<Vec<String>> {
        history_types(Some(only))
            .into_iter()
            .find(|(n, _)| *n == "types")
            .map(|(_, t)| t)
    }

    #[test]
    fn a_history_of_kinds_asks_each_kinds_item_types() {
        assert_eq!(
            types(&[HappenedKind::Kind, HappenedKind::Targeted]),
            Some(
                [
                    "MILESTONED_EVENT",
                    "DEMILESTONED_EVENT",
                    "ISSUE_TYPE_ADDED_EVENT",
                    "ISSUE_TYPE_CHANGED_EVENT",
                    "ISSUE_TYPE_REMOVED_EVENT",
                ]
                .map(String::from)
                .to_vec()
            )
        );
        assert_eq!(
            types(&[HappenedKind::Closed, HappenedKind::Marked]),
            Some(["LABELED_EVENT", "CLOSED_EVENT"].map(String::from).to_vec())
        );
        assert_eq!(
            types(&[HappenedKind::BlockerRemoved]),
            Some(vec!["BLOCKED_BY_REMOVED_EVENT".to_string()])
        );
        assert_eq!(types(&[]), None, "no kind is held");
        assert_eq!(
            types(&[HappenedKind::Closed, HappenedKind::Priority]),
            None,
            "a kind no item type gives is held"
        );
        assert_eq!(history_types(None)[0].1.len(), 14, "every item type");
    }
}
