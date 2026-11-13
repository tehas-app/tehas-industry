use queue::epic::{Read, titled, to_label};

#[test]
fn a_title_is_marked_by_the_word_epic_and_what_follows_it() {
    for t in [
        "Epic: search",
        "EPIC: search",
        "epic search",
        "Epic\tsearch",
        "[Epic] search",
        "[epic]: search",
        "(Epic) search",
        "Epic) search",
    ] {
        assert!(titled(t), "{t:?} should be marked");
    }
    for t in [
        "",
        "Epic",
        "Epics: search",
        "Epicurean menu",
        "Search epic: parts",
        " Epic: search",
        "[[Epic] search",
        "Epi: search",
        "Épic: search",
    ] {
        assert!(!titled(t), "{t:?} should not be marked");
    }
}

fn read(title: &str) -> Read<'_> {
    Read {
        title,
        labelled: false,
        events: 0,
        whole: true,
    }
}

#[test]
fn a_marked_title_never_labelled_is_labelled() {
    assert!(to_label(&read("Epic: search")));
}

#[test]
fn an_unmarked_title_is_not_labelled() {
    assert!(!to_label(&read("Search")));
}

#[test]
fn an_issue_that_carries_the_label_gets_nothing() {
    let r = Read {
        labelled: true,
        events: 1,
        ..read("Epic: search")
    };
    assert!(!to_label(&r));
}

#[test]
fn a_label_someone_took_off_stays_off() {
    // Added once, then removed: the issue no longer carries it, and the
    // removal is final.
    let r = Read {
        events: 2,
        ..read("Epic: search")
    };
    assert!(!to_label(&r));
    let r = Read {
        events: 1,
        ..read("Epic: search")
    };
    assert!(!to_label(&r));
}

#[test]
fn a_timeline_that_may_be_cut_writes_nothing() {
    let r = Read {
        whole: false,
        ..read("Epic: search")
    };
    assert!(!to_label(&r));
}
