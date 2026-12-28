//! The check of the pairs, on records written here, and industry's own.

use testing::TestDir;

use xtask::root;

use super::*;

/// A feature's table; `more` is further lines of it.
fn feature(name: &str, state: &str, more: &str) -> String {
    format!(
        "[features.{name}]\nstate = \"{state}\"\ndescription = \"d\"\nadded = 2026-12-28\n{more}\n"
    )
}

/// The Interface's feature `ui` in `state`, which replaces `old`.
fn ui(state: &str, old: &str) -> String {
    feature("ui", state, &format!("replaces = \"{old}\""))
}

const OLD: &str = "tehas-industry:web";
const REMOVED: &str = "[removed]\nweb = \"2.4.0\"\n";

/// What the check says of industry's record and the Interface's.
fn said(ours: &str, theirs: &str) -> (Vec<String>, Vec<String>) {
    judge(&parse(ours).unwrap(), &parse(theirs).unwrap())
}

/// The one failure of the two records, with nothing said to hold.
fn refused(ours: &str, theirs: &str) -> String {
    let (good, mut bad) = said(ours, theirs);
    assert_eq!((good.len(), bad.len()), (0, 1), "{good:?} {bad:?}");
    let line = bad.remove(0);
    assert!(line.starts_with("FAIL  "), "{line}");
    line
}

/// The one line of two records that hold.
fn held(ours: &str, theirs: &str) -> String {
    let (mut good, bad) = said(ours, theirs);
    assert_eq!((good.len(), bad.len()), (1, 0), "{good:?} {bad:?}");
    good.remove(0)
}

#[test]
fn a_part_that_both_offer_fails_and_says_what_to_do() {
    for state in ["shipped", "retiring"] {
        let line = refused(&feature("web", "shipped", ""), &ui(state, OLD));
        assert!(line.contains("offered both"), "{line}");
        assert!(line.contains("take the code of web out"), "{line}");
        assert!(line.contains("[removed]"), "{line}");
    }
}

#[test]
fn a_part_that_nobody_offers_fails() {
    let line = refused(REMOVED, &ui("building", OLD));
    assert!(line.contains("nobody offers it"), "{line}");
    for state in ["building", "experimental"] {
        let line = refused(&feature("web", state, ""), &ui("building", OLD));
        assert!(line.contains("nobody offers it"), "{state}: {line}");
    }
}

#[test]
fn an_experimental_feature_that_replaces_one_fails() {
    for ours in [&feature("web", "shipped", ""), REMOVED] {
        let line = refused(ours, &ui("experimental", OLD));
        assert!(line.contains("replaces nothing"), "{line}");
    }
}

#[test]
fn a_part_that_industry_never_recorded_fails() {
    for state in ["shipped", "retiring"] {
        let line = refused(&feature("another", "shipped", ""), &ui(state, OLD));
        assert!(line.contains("never recorded"), "{line}");
    }
    // Still building, it is offered by nobody as well: both are said.
    let (good, bad) = said("", &ui("building", OLD));
    assert_eq!((good.len(), bad.len()), (0, 2), "{good:?} {bad:?}");
}

#[test]
fn a_part_that_one_of_the_two_offers_holds() {
    for state in ["shipped", "retiring"] {
        let line = held(REMOVED, &ui(state, OLD));
        assert!(line.starts_with("ok    ui "), "{line}");
        assert!(line.ends_with("web is removed in 2.4.0"), "{line}");
    }
    let line = held(&feature("web", "shipped", ""), &ui("building", OLD));
    assert!(line.starts_with("ok    ui "), "{line}");
    assert!(line.ends_with("industry offers web"), "{line}");
}

/// Another repository's part is said to be passed over, and is no pair.
#[test]
fn a_part_of_another_repository_is_passed_over_with_a_line() {
    let theirs = ui("shipped", "tehas-factory:web");
    let (good, bad) = said(REMOVED, &theirs);
    assert_eq!((good.len(), bad.len()), (1, 1), "{good:?} {bad:?}");
    assert!(good[0].starts_with("skip  ui "), "{good:?}");
    assert!(good[0].contains("tehas-factory:web"), "{good:?}");
    assert!(bad[0].contains("no pair"), "{bad:?}");

    let pair = feature("ui-2", "shipped", &format!("replaces = \"{OLD}\""));
    let (good, bad) = said(REMOVED, &(theirs + &pair));
    assert_eq!((good.len(), bad.len()), (2, 0), "{good:?} {bad:?}");
}

#[test]
fn no_pair_at_all_fails() {
    for theirs in [String::new(), feature("ui", "shipped", "")] {
        let line = refused(&feature("web", "shipped", ""), &theirs);
        assert!(line.contains("no pair"), "{line}");
    }
}

#[test]
fn two_features_that_replace_the_same_one_fail() {
    let twin = feature("ui-2", "shipped", &format!("replaces = \"{OLD}\""));
    let (_, bad) = said(REMOVED, &(ui("shipped", OLD) + &twin));
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains("ui and ui-2"), "{bad:?}");
}

#[test]
fn every_failure_is_listed() {
    let theirs = ["a", "b", "c"].map(|old| {
        let replaces = format!("replaces = \"tehas-industry:{old}\"");
        feature(&format!("ui-{old}"), "shipped", &replaces)
    });
    let ours = feature("a", "shipped", "") + &feature("b", "shipped", "");
    let (good, bad) = said(&ours, &theirs.concat());
    assert_eq!((good.len(), bad.len()), (0, 3), "{good:?} {bad:?}");
}

#[test]
fn a_record_that_breaks_a_rule_the_check_stands_on_is_refused() {
    let misspelt = feature("ui", "shipped", "replace = \"tehas-industry:web\"");
    let both = feature("web", "shipped", "") + REMOVED;
    for (text, why) in [
        (misspelt, "unknown field `replace`"),
        (feature("ui", "retired", ""), "unknown variant `retired`"),
        ("[feature.ui]\n".to_owned(), "unknown field `feature`"),
        ("[features.ui]\n".to_owned(), "missing field"),
        (both, "web is both a feature and removed"),
    ] {
        let err = parse(&text).unwrap_err();
        assert!(err.contains(why), "{err}");
    }
    for old in [
        "web",
        "tehas-industry:",
        ":web",
        "tehas-industry:Web",
        "a:b:c",
        "a: b",
        "a:b-",
    ] {
        let err = parse(&ui("shipped", old)).unwrap_err();
        assert!(err.contains("no <repository>:<feature>"), "{err}");
    }
}

/// The two folders as the command reads them, each failure with its file.
#[test]
fn a_record_that_is_missing_or_does_not_read_fails_with_its_file() {
    let dir = TestDir::new("xtask-pairs");
    let (ours, theirs) = (dir.join("ours"), dir.join("theirs"));
    let write = |folder: &Path, text: &str| {
        std::fs::create_dir_all(folder.join(".tehas")).unwrap();
        std::fs::write(folder.join(RECORD), text).unwrap();
    };
    let failures = || compared(&ours, Ok(&theirs)).1;
    let names = |line: &str, folder: &Path| {
        line.starts_with("FAIL  ") && line.contains(&folder.join(RECORD).display().to_string())
    };

    let bad = failures();
    assert_eq!(bad.len(), 2, "{bad:?}");
    assert!(names(&bad[0], &ours) && names(&bad[1], &theirs), "{bad:?}");

    write(&ours, REMOVED);
    write(&theirs, "[features");
    let bad = failures();
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(names(&bad[0], &theirs), "{bad:?}");

    write(&theirs, &ui("shipped", OLD));
    assert_eq!(failures(), [""; 0]);

    let why = "cargo names no folder".to_owned();
    let bad = compared(&ours, Err(&why)).1;
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains(RECORD) && bad[0].contains(&why), "{bad:?}");
}

/// Industry's own record, against the Interface's as it is once its program
/// is recorded there.
#[test]
fn industry_records_its_web_server() {
    let ours = read(&root()).unwrap();
    assert_eq!(ours.features["web-server"].state, State::Shipped);
    let theirs = parse(&ui("shipped", "tehas-industry:web-server")).unwrap();
    let (good, bad) = judge(&ours, &theirs);
    assert_eq!((good.len(), bad.len()), (0, 1), "{good:?} {bad:?}");
    assert!(
        bad[0].contains("take the code of web-server out"),
        "{bad:?}"
    );
}
