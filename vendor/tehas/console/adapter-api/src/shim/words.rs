//! The route words of a port call's arguments that have a shape of their
//! own (tehas-app/tehas-factory#4569): what the GitHub adapter's route table says the host fills
//! "from the typed arguments of the port call in flight", made as that
//! adapter's own fill makes them (the replay of its `adapter_export.rs`
//! over its `tests/recorded_transport`). Each word is a value of the
//! route's variable of its name; the gate types it by the route's `ty`
//! and refuses one the type does not take. An argument that narrows a
//! read where no word carries the narrowing holds the call (`None`): its
//! routes would otherwise send a null, and answer more than was asked.
//! Where a variable carries words rows, the host's fill turns each word
//! of the call by them: a history's kinds are asked in the caller's own
//! words, and the site's item type names stand in the table's rows.

use tehas_ports::{
    BoardAsk, Branch, ChangeAsk, ChangeFilter, ChangeStates, Filter, HappenedKind, Mark, TagName,
};

/// One call's words: each route variable's name and its values.
pub(super) type Words = Vec<(&'static str, Vec<String>)>;

/// The aliases of a question by number: alias k is `nk`, beside `usek`.
const NUMBERS: [&str; 10] = ["n0", "n1", "n2", "n3", "n4", "n5", "n6", "n7", "n8", "n9"];
const USED: [&str; 10] = [
    "use0", "use1", "use2", "use3", "use4", "use5", "use6", "use7", "use8", "use9",
];

/// The kinds of a whole history: every kind the caller's rule makes that
/// a history's item types give, in the order the caller's rule lists
/// them. The priority and the unknown give none: no table names a row
/// for them, and a call that asks them leaves the route out, fail closed.
const HISTORY_KINDS: [HappenedKind; 11] = [
    HappenedKind::Marked,
    HappenedKind::Unmarked,
    HappenedKind::Assigned,
    HappenedKind::Unassigned,
    HappenedKind::Targeted,
    HappenedKind::Retitled,
    HappenedKind::Closed,
    HappenedKind::Reopened,
    HappenedKind::Kind,
    HappenedKind::BlockerAdded,
    HappenedKind::BlockerRemoved,
];

/// The words the caller's rule spells: every kind a history's item types
/// give, in the order the caller's rule lists them. The host's fill
/// turns a call's words through a table's words rows for these kinds
/// alone: the priority and the unknown spell no row word, and a kind of
/// a newer ports answers only the catch-all's word below, so a row that
/// happens to carry such a word answers no call. The fill refuses the
/// kind, fail closed, as a word no row names already is.
pub fn spelled_kind_words() -> [&'static str; HISTORY_KINDS.len()] {
    HISTORY_KINDS.map(|k| kind_word(&k))
}

/// The kind word of the caller's rule: the word of `happened-kind` in
/// `api/adapter/adapter.wit`. A kind of a newer ports spells no word
/// here: it names no row of any table, so its call leaves the route out.
fn kind_word(kind: &HappenedKind) -> &'static str {
    match kind {
        HappenedKind::Marked => "marked",
        HappenedKind::Unmarked => "unmarked",
        HappenedKind::Kind => "kind",
        HappenedKind::Priority => "priority",
        HappenedKind::BlockerAdded => "blocker-added",
        HappenedKind::BlockerRemoved => "blocker-removed",
        HappenedKind::Assigned => "assigned",
        HappenedKind::Unassigned => "unassigned",
        HappenedKind::Targeted => "targeted",
        HappenedKind::Retitled => "retitled",
        HappenedKind::Closed => "closed",
        HappenedKind::Reopened => "reopened",
        HappenedKind::Unknown => "unknown",
        _ => "unknown",
    }
}

/// A history's `types`: the kinds of a whole history for no `only`, else
/// the kinds asked. None where no kind is named, which the types cannot
/// tell apart from every type; the history's routes then take no
/// `types`, and are refused. The words are the caller's own: the route's
/// words rows turn each into the item type names the site holds, at the
/// host's fill and in the table's order. A kind no row names, the
/// priority and the unknown among them, leaves the route out of the
/// call, fail closed as the held reads already do.
pub(super) fn history_types(only: Option<&[HappenedKind]>) -> Words {
    let types: Option<Vec<String>> = match only {
        None => Some(
            HISTORY_KINDS
                .iter()
                .map(|k| kind_word(k).to_string())
                .collect(),
        ),
        Some(only) if !only.is_empty() => {
            Some(only.iter().map(|k| kind_word(k).to_string()).collect())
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
/// that narrows holds the call: the closed since read and the board's ask
/// take no word of a ticket filter; the list's words are `list_filter`,
/// and the searches carry the filter to the adapter as a typed argument.
pub(super) fn filter(f: &Filter) -> Option<Words> {
    (*f == Filter::default()).then(Vec::new)
}

/// A ticket filter's words for the list read: the `states`, `labels` and
/// `milestone` of its question, by the names its route gives them, made
/// as the GitHub adapter's own fill makes them (its `list`: a `states` of
/// one IssueState for `open`, the `labels` of the marks it carries, and
/// the milestone number for a target of one). A mark's label is the
/// site's word for it: the fill names none, so a closed mark, whose name
/// the call does not carry, holds the call, and so does a filter the
/// question cannot narrow: `carrying_any`, which the adapter takes on the
/// search and not on the list, and a kind, a blocker, a part or a mention,
/// which name no word of it. A filter of no narrowing is wordless.
pub(super) fn list_filter(f: &Filter) -> Option<Words> {
    if *f == Filter::default() {
        return Some(Vec::new());
    }
    if !f.carrying_any.is_empty()
        || f.kind.is_some()
        || f.blocker.is_some()
        || f.part.is_some()
        || f.mention.is_some()
    {
        return None;
    }
    let mut words = Words::new();
    if let Some(open) = f.open {
        words.push((
            "states",
            vec![if open { "OPEN" } else { "CLOSED" }.to_string()],
        ));
    }
    let mut labels = Vec::new();
    for m in &f.carrying {
        let Mark::Project(name) = m else {
            return None;
        };
        labels.push(name.as_str().to_string());
    }
    if !labels.is_empty() {
        words.push(("labels", labels));
    }
    if let Some(target) = &f.target {
        let no = target.as_str();
        if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        words.push(("milestone", vec![no.to_string()]));
    }
    Some(words)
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

/// The `types` the shim gives for the kinds `only` names: the kinds in
/// the caller's own words, in the order asked. The table's rows, not the
/// shim, hold the site's item type names and their order; the host's
/// fill laws and the replay hold the turn.
#[cfg(test)]
mod laws {
    use super::{history_types, list_filter};
    use std::num::NonZeroU64;
    use tehas_ports::{Filter, HappenedKind, Kind, Mark, MarkName, TargetId, TicketKey};

    /// A project's own mark, by a name the call carries.
    fn project(name: &str) -> Mark {
        Mark::Project(MarkName::new(name).expect("a mark name"))
    }

    fn number(n: u64) -> TicketKey {
        TicketKey::Number(NonZeroU64::new(n).expect("a number"))
    }

    /// A filter that narrows nothing is wordless, and one that narrows
    /// fills only the three words the question names, by those names,
    /// with the adapter's own values: `OPEN` and `CLOSED` for the state,
    /// the marks' own names for the labels, and the milestone number for
    /// the target. A word the table does not name is never sent.
    #[test]
    fn the_list_fills_the_words_the_question_names() {
        assert_eq!(
            list_filter(&Filter::default()),
            Some(Vec::new()),
            "wordless"
        );
        let open = Filter {
            open: Some(true),
            ..Filter::default()
        };
        assert_eq!(
            list_filter(&open),
            Some(vec![("states", vec!["OPEN".to_string()])]),
            "the open state alone"
        );
        let closed = Filter {
            open: Some(false),
            ..Filter::default()
        };
        assert_eq!(
            list_filter(&closed),
            Some(vec![("states", vec!["CLOSED".to_string()])]),
            "the closed state alone"
        );
        let whole = Filter {
            open: Some(true),
            carrying: vec![project("build"), project("gate")],
            target: Some(TargetId::new("7")),
            ..Filter::default()
        };
        assert_eq!(
            list_filter(&whole),
            Some(vec![
                ("states", vec!["OPEN".to_string()]),
                ("labels", vec!["build".to_string(), "gate".to_string()]),
                ("milestone", vec!["7".to_string()]),
            ]),
            "the three words, in the order the question names them"
        );
    }

    /// Every narrowing the question carries on no word holds the call:
    /// `carrying_any`, which the adapter takes on the search; a closed
    /// mark, whose label the site names and the call does not carry; a
    /// target that is no milestone number; and a kind, a blocker, a part
    /// or a mention, which name no word of the question at all.
    #[test]
    fn a_narrowing_the_question_carries_on_no_word_holds_the_list() {
        let held = |f: &Filter| assert_eq!(list_filter(f), None, "{f:?} is held");
        held(&Filter {
            carrying_any: vec![project("build")],
            ..Filter::default()
        });
        held(&Filter {
            carrying: vec![Mark::Epic],
            ..Filter::default()
        });
        held(&Filter {
            carrying: vec![project("build"), Mark::Epic],
            ..Filter::default()
        });
        held(&Filter {
            target: Some(TargetId::new("spring")),
            ..Filter::default()
        });
        held(&Filter {
            target: Some(TargetId::new("")),
            ..Filter::default()
        });
        held(&Filter {
            kind: Some(Kind::Task),
            ..Filter::default()
        });
        held(&Filter {
            blocker: Some(number(7)),
            ..Filter::default()
        });
        held(&Filter {
            part: Some(number(7)),
            ..Filter::default()
        });
        held(&Filter {
            mention: Some(number(7)),
            ..Filter::default()
        });
    }

    /// The `types` of `only`, or None where the history is held.
    fn types(only: &[HappenedKind]) -> Option<Vec<String>> {
        history_types(Some(only))
            .into_iter()
            .find(|(n, _)| *n == "types")
            .map(|(_, t)| t)
    }

    #[test]
    fn a_history_of_kinds_asks_each_kind_in_the_caller_s_words() {
        assert_eq!(
            types(&[HappenedKind::Kind, HappenedKind::Targeted]),
            Some(["kind", "targeted"].map(String::from).to_vec()),
            "the kinds asked, in the order asked: the rows give the site's order"
        );
        assert_eq!(
            types(&[HappenedKind::Closed, HappenedKind::Marked]),
            Some(["closed", "marked"].map(String::from).to_vec())
        );
        assert_eq!(
            types(&[HappenedKind::BlockerRemoved]),
            Some(vec!["blocker-removed".to_string()])
        );
        assert_eq!(types(&[]), None, "no kind is wordless: no types, no route");
        assert_eq!(
            types(&[HappenedKind::Closed, HappenedKind::Priority]),
            Some(["closed", "priority"].map(String::from).to_vec()),
            "the priority is asked as it spells: no row names it, so the fill holds"
        );
        assert_eq!(
            types(&[HappenedKind::Unknown]),
            Some(vec!["unknown".to_string()]),
            "the unknown asks as it spells too"
        );
        assert_eq!(
            history_types(None)[0].1.len(),
            11,
            "every kind with item types"
        );
    }
}
