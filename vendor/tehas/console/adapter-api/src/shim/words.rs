//! The route words of a port call's arguments that have a shape of their
//! own (tehas-app/tehas-factory#4569): what the GitHub adapter's route table says the host fills
//! "from the typed arguments of the port call in flight", made as that
//! adapter's own fill makes them (the replay of its `adapter_export.rs`
//! over its `tests/recorded_transport`). Each word is a value of the
//! route's variable of its name; the gate types it by the route's `ty`
//! and refuses one the type does not take. An argument that narrows a
//! read where no word carries the narrowing holds the call (`None`): its
//! routes would otherwise leave the variable out, and answer more than
//! was asked.
//! Where a variable carries words rows, the host's fill turns each word
//! of the call by them: a history's kinds are asked in the caller's own
//! words, and the site's item type names stand in the table's rows.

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

pub(super) const ALIASED: usize = NUMBERS.len();

/// The number words of up to ten keys asked as their decimals: alias k is
/// `nk` beside `usek` true, `0` beside false past the keys asked; none past
/// the ten, the read splits first (tehas-app/tehas-factory#5604).
pub(super) fn numbers(nos: &[String]) -> Option<Words> {
    if nos.len() > NUMBERS.len() {
        return None;
    }
    let mut words = Words::new();
    for (k, (n, used)) in NUMBERS.iter().zip(USED).enumerate() {
        let (no, is) = nos
            .get(k)
            .map_or(("0".to_string(), "false"), |no| (no.clone(), "true"));
        words.push((n, vec![no]));
        words.push((used, vec![is.to_string()]));
    }
    Some(words)
}

/// The kinds of a whole history: every kind the caller's rule makes that
/// a history's item types give, in the order the caller's rule lists
/// them. The priority gives none, and a call that asks it leaves the route
/// out, fail closed. The unknown, which a ticket's move comes as, is read
/// only where a caller names it: an older table has no row for it, and a
/// whole history that asked it would be refused there.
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
/// give, in the order the caller's rule lists them, and the unknown. The
/// host's fill turns a call's words through a table's words rows for these
/// kinds alone: the priority spells no row word, and a kind of a newer
/// ports answers only the catch-all's word below, so a row that happens to
/// carry such a word answers no call. The fill refuses the kind, fail
/// closed, as a word no row names already is.
pub fn spelled_kind_words() -> [&'static str; HISTORY_KINDS.len() + 1] {
    let mut words = [kind_word(&HappenedKind::Unknown); HISTORY_KINDS.len() + 1];
    for (word, kind) in words.iter_mut().zip(&HISTORY_KINDS) {
        *word = kind_word(kind);
    }
    words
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
        _ => "",
    }
}

/// A history's `types`: the kinds of a whole history for no `only`, else
/// the kinds asked. None where no kind is named, which the types cannot
/// tell apart from every type; the history's routes then take no
/// `types`, and are refused. The words are the caller's own: the route's
/// words rows turn each into the item type names the site holds, at the
/// host's fill and in the table's order. A kind no row names, the
/// priority among them, leaves the route out of the call, fail closed as
/// the held reads already do.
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

/// A ticket filter's words where nothing of it may pass: none, for a
/// filter that narrows nothing. One that narrows holds the call. The
/// board's asks rest on it ([`open_work`], [`board_ask`]); the list and
/// the closed since read take `list_filter`, and the searches
/// `search_filter`.
pub(super) fn filter(f: &Filter) -> Option<Words> {
    (*f == Filter::default()).then(Vec::new)
}

/// A search's words for its ticket filter: none, since the plugin writes
/// the search string itself from the typed argument (`search_words` in its
/// `reads_lists.rs`) and keeps what the filter takes of each page
/// (`takes`). Both know the state, the marks, the kind and the target. A
/// blocker, a part and a mention they pass over without a word, and the
/// answer would hold more tickets than were asked for, so these hold the
/// call.
pub(super) fn search_filter(f: &Filter) -> Option<Words> {
    let passed_over = f.blocker.is_some() || f.part.is_some() || f.mention.is_some();
    (!passed_over).then(Vec::new)
}

/// A ticket filter's words for the list read: the `states` of its open
/// word and the `milestone` of a target that names a number, by the names
/// its route gives them. The marks narrow at the plugin, which filters
/// each page after the read by state, marks, kind and target, so the
/// adapter sends no `labels` word of its own, not even for a project
/// mark: the label is a word of GitHub and the plugin gives it (its
/// source adapter turn, tehas-app/tehas-plugin-github#305). `carrying`,
/// `carrying_any` and a kind therefore narrow nothing here and hold
/// nothing. A blocker, a part or a mention holds the call, as a target
/// that names no milestone number does: no word of the list carries
/// them. A filter of no narrowing is wordless.
pub(super) fn list_filter(f: &Filter) -> Option<Words> {
    if *f == Filter::default() {
        return Some(Vec::new());
    }
    if f.blocker.is_some() || f.part.is_some() || f.mention.is_some() {
        return None;
    }
    let mut words = Words::new();
    if let Some(open) = f.open {
        words.push((
            "states",
            vec![if open { "OPEN" } else { "CLOSED" }.to_string()],
        ));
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

/// The open work's ask's words: those of [`board_ask`], the marks and the
/// kind of its filter set aside. No word carries them, and the plugin
/// keeps the tickets that meet them itself once it has read every page
/// (`keeps` in its `adapter_export/board.rs`), so they hold nothing. The
/// rest of the filter holds the call as before: the plugin takes the open
/// word, a blocker, a part and a mention without narrowing by them, and
/// would answer more than was asked. A target it does narrow by, but no
/// program asks the open work by one, so it stays held too.
pub(super) fn open_work(a: &BoardAsk) -> Option<Words> {
    let rest = Filter {
        carrying: Vec::new(),
        carrying_any: Vec::new(),
        kind: None,
        ..a.filter.clone()
    };
    filter(&rest).map(|words| with_types(words, a))
}

/// The words of a board's ask of one ticket or of the closed ones: none
/// for its ticket filter, which holds the call where it narrows anything.
/// The plugin narrows neither read by a filter, so none may pass. The
/// ask's history names its `types` beside it ([`with_types`]).
pub(super) fn board_ask(a: &BoardAsk) -> Option<Words> {
    filter(&a.filter).map(|words| with_types(words, a))
}

/// The words of a board's ask of several tickets by their keys: its
/// history's alone. The read answers every key asked and applies no filter
/// (`work-items` in `api/adapter/adapter.wit`), so none holds the call.
pub(super) fn keyed_ask(a: &BoardAsk) -> Words {
    with_types(Words::new(), a)
}

/// `words` with the `types` of the ask's own history: the kinds of
/// `history_by_kind` in the order asked, every kind that gives an item
/// type for a bare `history`, and no types for an ask that reads no
/// history (tehas-app/tehas-factory#5608).
fn with_types(mut words: Words, a: &BoardAsk) -> Words {
    let kinds: Vec<String> = if !a.history_by_kind.is_empty() {
        a.history_by_kind
            .iter()
            .map(|(k, _)| kind_word(k).to_string())
            .collect()
    } else if a.history.is_some() {
        HISTORY_KINDS
            .iter()
            .map(|k| kind_word(k).to_string())
            .collect()
    } else {
        return words;
    };
    words.push(("types", kinds));
    words
}

/// A change filter's words. For numbers, the words of [`numbers`] beside
/// the ten aliases. Otherwise the `states` taken, the `order` and
/// `direction` of the list, updated newest first where a merge or an
/// update time is named and created oldest first otherwise, as its
/// `pulls_words`, and the `head` branch where one is named. An author,
/// closing blueprints and the times are taken by the adapter from what
/// the list selects, and give no word. Marks give none either: the
/// plugin holds each change to them where it filters the read itself
/// (`change_taken` in its `adapter_export.rs`), which it does for numbers
/// and for a list [`list_kept`] names. Held: one mark with nothing beside
/// it, which the plugin leaves to the list's `labels` word, and no word
/// here gives a label; and more numbers than the ten, which the read
/// splits part by part (tehas-app/tehas-factory#5604).
pub(super) fn change_filter(f: &ChangeFilter) -> Option<Words> {
    if !f.numbers.is_empty() {
        let nos: Vec<String> = f.numbers.iter().map(|n| n.get().to_string()).collect();
        return numbers(&nos);
    }
    if !f.carrying.is_empty() && !list_kept(f) {
        return None;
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

/// Whether the plugin keeps the changes of a list itself, the marks among
/// what it keeps by: its `filtered_by_the_component`.
fn list_kept(f: &ChangeFilter) -> bool {
    f.carrying.len() > 1
        || f.author.is_some()
        || !f.closing.is_empty()
        || f.merged_since.is_some()
        || f.updated_since.is_some()
}

/// A board's ask of changes: the `states` and the `head` of its filter,
/// which the board's lists carry alone. An author and the marks narrow
/// at the plugin after each page, so they hold nothing and give no word
/// here. Numbers give no word at all: the plugin asks each change by its
/// own number and holds it to the whole filter, and the lists, which need
/// `states`, stay out of the call. Held: closing blueprints and a merged
/// or updated time, which the plugin refuses on this ask.
pub(super) fn change_ask(a: &ChangeAsk) -> Option<Words> {
    let f = &a.filter;
    let past = !f.closing.is_empty() || f.merged_since.is_some() || f.updated_since.is_some();
    if past {
        return None;
    }
    Some(if f.numbers.is_empty() {
        states_and_head(f)
    } else {
        Words::new()
    })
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
    use super::{
        board_ask, change_ask, change_filter, history_types, keyed_ask, list_filter, numbers,
        open_work, search_filter, states_and_head, Words,
    };
    use std::num::NonZeroU64;
    use tehas_ports::{
        At, Author, BlueprintNo, BoardAsk, ChangeAsk, ChangeFilter, ChangeNo, Depth, Filter,
        HappenedKind, Kind, Mark, MarkName, TargetId, TicketKey, Window, ALL_MAX,
    };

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
                ("milestone", vec!["7".to_string()]),
            ]),
            "the two words the question names, in its order: the marks give no labels word, the plugin narrows them and gives that word itself"
        );
    }

    /// The marks and a kind narrow at the plugin, which filters each
    /// page after the read, so they hold nothing: a filter of marks and
    /// kinds alone is wordless. Held still are the narrowings no word of
    /// the list carries at all: a blocker, a part, a mention, and a
    /// target that names no milestone number.
    #[test]
    fn the_marks_narrow_at_the_plugin_and_only_the_wordless_holds_stay() {
        let wordless =
            |f: &Filter| assert_eq!(list_filter(f), Some(Vec::new()), "{f:?} is wordless");
        wordless(&Filter {
            carrying_any: vec![project("build")],
            ..Filter::default()
        });
        wordless(&Filter {
            carrying: vec![Mark::Epic],
            ..Filter::default()
        });
        wordless(&Filter {
            carrying: vec![project("build"), Mark::Epic],
            ..Filter::default()
        });
        wordless(&Filter {
            kind: Some(Kind::Task),
            ..Filter::default()
        });
        let held = |f: &Filter| assert_eq!(list_filter(f), None, "{f:?} is held");
        held(&Filter {
            target: Some(TargetId::new("spring")),
            ..Filter::default()
        });
        held(&Filter {
            target: Some(TargetId::new("")),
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

    /// A search passes all that the plugin narrows by, with no word of its
    /// own: the state, the marks, the kind and the target, whose number the
    /// plugin checks itself. A blocker, a part and a mention hold it, alone
    /// and beside the rest.
    #[test]
    fn a_search_passes_what_the_plugin_narrows_by_and_holds_the_rest() {
        let whole = Filter {
            open: Some(true),
            carrying: vec![project("build"), Mark::Epic],
            carrying_any: vec![project("gate")],
            kind: Some(Kind::Task),
            target: Some(TargetId::new("7")),
            ..Filter::default()
        };
        let closed = Filter {
            open: Some(false),
            ..Filter::default()
        };
        for f in [Filter::default(), closed, whole] {
            assert_eq!(search_filter(&f), Some(Vec::new()), "{f:?} passes");
            let held = [
                Filter {
                    blocker: Some(number(7)),
                    ..f.clone()
                },
                Filter {
                    part: Some(number(7)),
                    ..f.clone()
                },
                Filter {
                    mention: Some(number(7)),
                    ..f
                },
            ];
            for f in held {
                assert_eq!(search_filter(&f), None, "{f:?} is held");
            }
        }
    }

    /// A board's ask of the tickets `filter` takes, with their marks' history.
    fn asked(filter: &Filter) -> BoardAsk {
        let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
        ask.filter = filter.clone();
        ask.history_by_kind = vec![(HappenedKind::Marked, Window::Whole(ALL_MAX))];
        ask
    }

    /// The words of `asked` where its filter holds nothing: its history's.
    fn history_alone() -> Option<Words> {
        Some(vec![("types", vec!["marked".to_string()])])
    }

    /// The filters of marks and a kind, which the plugin narrows the open
    /// work by itself.
    fn by_marks_and_kind() -> [Filter; 4] {
        let marks = || vec![project("build"), Mark::Epic];
        [
            Filter {
                carrying: marks(),
                ..Filter::default()
            },
            Filter {
                carrying_any: marks(),
                ..Filter::default()
            },
            Filter {
                kind: Some(Kind::Task),
                ..Filter::default()
            },
            Filter {
                carrying: marks(),
                carrying_any: marks(),
                kind: Some(Kind::Task),
                ..Filter::default()
            },
        ]
    }

    /// The open work passes marks and a kind with no word of their own.
    /// Every other narrowing holds it, alone and beside a mark.
    #[test]
    fn the_open_work_passes_marks_and_a_kind_and_holds_the_rest() {
        assert_eq!(open_work(&asked(&Filter::default())), history_alone());
        for f in by_marks_and_kind() {
            assert_eq!(open_work(&asked(&f)), history_alone(), "{f:?} passes");
        }
        let rest = [
            Filter {
                open: Some(true),
                ..Filter::default()
            },
            Filter {
                target: Some(TargetId::new("7")),
                ..Filter::default()
            },
            Filter {
                blocker: Some(number(7)),
                ..Filter::default()
            },
            Filter {
                part: Some(number(7)),
                ..Filter::default()
            },
            Filter {
                mention: Some(number(7)),
                ..Filter::default()
            },
        ];
        for f in rest {
            assert_eq!(open_work(&asked(&f)), None, "{f:?} is held");
            let marked = Filter {
                carrying: vec![Mark::Epic],
                ..f
            };
            assert_eq!(open_work(&asked(&marked)), None, "{marked:?} is held");
        }
    }

    /// The plugin narrows the read of one ticket and of the closed ones by
    /// nothing, so a mark and a kind hold them still.
    #[test]
    fn the_other_board_asks_hold_marks_and_a_kind() {
        assert_eq!(board_ask(&asked(&Filter::default())), history_alone());
        for f in by_marks_and_kind() {
            assert_eq!(board_ask(&asked(&f)), None, "{f:?} is held");
        }
    }

    /// The read of several tickets by their keys applies no filter, so none
    /// holds the call that goes to the host, and its history's words go in it
    /// as they are.
    #[test]
    fn a_read_by_keys_is_held_by_no_filter() {
        let keys = [number(7)];
        for f in by_marks_and_kind() {
            let entry = super::super::reads::en_work_items(&keys, &asked(&f));
            assert!(!entry.held, "{f:?}");
            let beside = entry.values.into_iter().filter(|(word, _)| *word != "keys");
            assert_eq!(Some(beside.collect()), history_alone(), "{f:?}");
        }
    }

    /// The unknown is spelled where a caller names it, and a whole history
    /// does not ask it. A priority stays unspelled.
    #[test]
    fn the_unknown_kind_is_spelled_and_never_in_a_whole_history() {
        let spelled = super::spelled_kind_words();
        assert!(spelled.contains(&"unknown") && !spelled.contains(&"priority"));
        assert!(!spelled.contains(&""), "{spelled:?}");
        let whole = history_types(None);
        assert_eq!(whole[0].1.len(), super::HISTORY_KINDS.len());
        assert!(!whole[0].1.contains(&"unknown".to_string()));
        let mut ask = asked(&Filter::default());
        ask.history_by_kind = Vec::new();
        ask.history = Some(Window::Whole(ALL_MAX));
        assert_eq!(keyed_ask(&ask), whole);
    }

    /// The narrowings of a list of changes that the plugin keeps itself.
    fn kept_by_the_plugin() -> [ChangeFilter; 4] {
        [
            ChangeFilter {
                author: Some(Author::Me),
                ..ChangeFilter::default()
            },
            ChangeFilter {
                closing: BlueprintNo::new(3).into_iter().collect(),
                ..ChangeFilter::default()
            },
            ChangeFilter {
                merged_since: Some(At::new(0)),
                ..ChangeFilter::default()
            },
            ChangeFilter {
                updated_since: Some(At::new(0)),
                ..ChangeFilter::default()
            },
        ]
    }

    /// `f`, of the changes that carry `marks`.
    fn marked(f: &ChangeFilter, marks: &[Mark]) -> ChangeFilter {
        ChangeFilter {
            carrying: marks.to_vec(),
            ..f.clone()
        }
    }

    /// Marks pass a list of changes with no word of their own where the
    /// plugin keeps the list itself: more marks than one, and one mark
    /// beside a narrowing it keeps by. One mark alone is held, and so is
    /// one beside a head, which the site narrows by.
    #[test]
    fn a_list_of_changes_passes_the_marks_the_plugin_keeps_by() {
        let two = [project("build"), Mark::Epic];
        let plain = ChangeFilter::default();
        let of_a_head = ChangeFilter {
            head: tehas_ports::Branch::new("topic").ok(),
            ..ChangeFilter::default()
        };
        for f in [&plain, &of_a_head] {
            let words = change_filter(f);
            assert!(words.is_some(), "{f:?} passes");
            assert_eq!(change_filter(&marked(f, &two)), words, "{f:?} by two marks");
            assert_eq!(change_filter(&marked(f, &two[..1])), None, "{f:?} by one");
        }
        for f in kept_by_the_plugin() {
            let words = change_filter(&f);
            assert!(words.is_some(), "{f:?} passes");
            assert_eq!(change_filter(&marked(&f, &two[..1])), words, "{f:?}");
        }
    }

    /// Changes asked by number pass any mark: the plugin holds each change
    /// to the whole filter. The board's ask gives no word beside them, so
    /// no list can answer it, and holds what the plugin refuses there.
    #[test]
    fn changes_by_number_pass_a_mark() {
        let three = |f: &ChangeFilter| ChangeFilter {
            numbers: ChangeNo::new(3).into_iter().collect(),
            ..f.clone()
        };
        let ask = |filter: ChangeFilter| ChangeAsk {
            filter,
            files: None,
            closing: false,
            siblings: None,
            activity: None,
        };
        let plain = ChangeFilter::default();
        let epic = marked(&plain, &[Mark::Epic]);
        for f in [&plain, &epic] {
            let by_number = three(f);
            assert_eq!(change_filter(&by_number), numbers(&["3".to_string()]));
            assert_eq!(change_ask(&ask(by_number)), Some(Words::new()));
            assert_eq!(change_ask(&ask(f.clone())), Some(states_and_head(f)));
        }
        let [_, refused @ ..] = kept_by_the_plugin();
        for f in refused {
            assert_eq!(change_ask(&ask(three(&f))), None, "{f:?} is held");
            assert_eq!(change_ask(&ask(f)), None, "held without numbers too");
        }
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
