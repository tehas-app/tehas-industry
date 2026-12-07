//! The lines a report says wait, which the page reads out of the transcript
//! it already holds and draws as rows with a button per choice.

use workshop_sessions::{CHOICES, WAITS_HEAD, deck, from_report, parse_waits};

/// A waits-line as the skill tells the model to write it.
fn waits(issue: u64, question: &str, opts: &[&str]) -> String {
    format!(
        "- #{issue} https://github.com/o/r/pull/{issue} {question} {CHOICES} {}",
        opts.join(" | ")
    )
}

#[test]
fn a_waits_line_reads_as_a_row_of_the_deck() {
    let a = parse_waits(&waits(
        1260,
        "Read and merge, or restart?",
        &[
            "Read and merge (my pick)",
            "Restart with raised build memory",
            "Leave it",
        ],
    ))
    .expect("a line the model was told to write reads");
    assert_eq!((a.id, a.issue), (None, Some(1260)));
    assert_eq!(a.question, "Read and merge, or restart?");
    assert_eq!(
        a.options,
        vec![
            "Read and merge (my pick)",
            "Restart with raised build memory",
            "Leave it"
        ]
    );
    assert_eq!(a.link.as_deref(), Some("o/r/pull/1260"));

    let (rows, broken) = deck(&[a], &[], "2026-11-04T13:33");
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].options.len(), 3);
    // No stamp of its own: the page says it does not know the wait rather
    // than showing a time nobody recorded.
    assert_eq!(rows[0].waiting, None);
}

#[test]
fn a_line_that_is_not_a_waits_line_is_no_row() {
    for no in [
        "",
        "nothing new",
        "nothing waits",
        // no bullet
        "#1260 https://github.com/o/r/pull/1260 q choices: Yes",
        // the id is bare
        "- 1260 https://github.com/o/r/pull/1260 q choices: Yes",
        // no issue 0
        "- #0 https://github.com/o/r/pull/0 q choices: Yes",
        // no scheme
        "- #1260 github.com/o/r/pull/1260 q choices: Yes",
        // not https
        "- #1260 http://github.com/o/r/pull/1260 q choices: Yes",
        // not GitHub
        "- #1260 https://example.org/o/r/pull/1260 q choices: Yes",
        // not a plain page
        "- #1260 https://github.com/o/r/pull/1260/commits q choices: Yes",
        // the page is another issue's: a row that would open the wrong page
        // is refused rather than drawn without its link
        "- #1260 https://github.com/o/r/pull/1 q choices: Yes",
        // the heading alone
        "# What waits:",
    ] {
        assert_eq!(parse_waits(no), None, "{no:?}");
    }
    // An ask may wait with no choices: the row shows the question and the
    // typed box answers it, which beats a wait nobody sees.
    let no_choices =
        parse_waits("- #7 https://github.com/o/r/issues/7 Which raise? choices:").unwrap();
    assert_eq!(no_choices.options, Vec::<String>::new());
}

/// A waits line naming `page` as the page of issue `issue`.
fn waits_on(issue: u64, page: &str) -> String {
    format!("- #{issue} {page} Merge it? {CHOICES} Yes | No")
}

#[test]
fn a_waits_line_names_the_plain_page_on_github_com_alone() {
    for page in [
        "https://github.com/o/r/pull/7/",
        "https://github.com/o/r/pull/7#issuecomment-1",
        "https://github.com/o/r/pull/7?x=y",
        "https://github.com/o/r/Pull/7",
        "https://GitHub.com/o/r/pull/7",
        "https://github.com:443/o/r/pull/7",
        "https://user:token@github.com/o/r/pull/7",
        "https://github.com//r/pull/7",
        "https://github.com/o/r`x/pull/7",
        "(https://github.com/o/r/pull/7)",
    ] {
        assert_eq!(parse_waits(&waits_on(7, page)), None, "{page}");
    }
    // The tail is at most 256 bytes long.
    let name = "r".repeat(256 - "o//pull/7".len());
    let longest = parse_waits(&waits_on(7, &format!("https://github.com/o/{name}/pull/7")))
        .expect("a tail of 256 bytes");
    assert_eq!(longest.link, Some(format!("o/{name}/pull/7")));
    let too_long = waits_on(7, &format!("https://github.com/o/{name}x/pull/7"));
    assert_eq!(parse_waits(&too_long), None);
}

/// The owner and the repository are only checked for being there, and the
/// number for being digits that end the page as the row's own issue; an
/// owner that starts with `.` or holds a `:` passes the page check and
/// loses the row on the link's.
#[test]
fn a_waits_line_takes_any_owner_its_link_reads_today() {
    for (page, want) in [
        ("https://github.com/O/R/issues/7", "O/R/issues/7"),
        ("https://github.com/o%20x/r/pull/7", "o%20x/r/pull/7"),
        ("https://github.com/o@x/r/pull/7", "o@x/r/pull/7"),
    ] {
        let a = parse_waits(&waits_on(7, page)).unwrap_or_else(|| panic!("{page}"));
        assert_eq!(a.link.as_deref(), Some(want), "{page}");
    }
    let long = parse_waits(&waits_on(
        12_345_678_901,
        "https://github.com/o/r/pull/12345678901",
    ))
    .expect("a number past nine digits");
    assert_eq!(long.issue, Some(12_345_678_901));
    for page in [
        "https://github.com/../r/pull/7",
        "https://github.com/.o/r/pull/7",
        "https://github.com/o:x/r/pull/7",
        // a leading zero does not end the page as `/7`
        "https://github.com/o/r/pull/07",
    ] {
        assert_eq!(parse_waits(&waits_on(7, page)), None, "{page}");
    }
}

#[test]
fn a_question_holding_the_marker_is_read_up_to_it() {
    // The question is everything up to the first marker, which is where the
    // skill puts it. Text before that point is the question however it reads,
    // and what follows is the list of choices.
    let a =
        parse_waits("- #1260 https://github.com/o/r/pull/1260 pick your choices: now choices: Yes")
            .unwrap();
    assert_eq!(a.question, "pick your");
    assert_eq!(a.options, vec!["now choices: Yes"]);
    // A pipe among the choices is the list the report writes, and it is read
    // as the choices it was.
    let joined = "- #1260 https://github.com/o/r/pull/1260 Restart? choices: Leave it | Pause | Keep polling";
    let a = parse_waits(joined).unwrap();
    assert_eq!(a.options, vec!["Leave it", "Pause", "Keep polling"]);
}

#[test]
fn the_waits_of_a_report_are_read_in_the_order_they_are_written() {
    let report = format!(
        "2 pushes, 1 merged.\n\n{WAITS_HEAD}\n\n{}\n{}\n{}\n\nNothing else waits.",
        waits(
            1260,
            "Read and merge, or restart?",
            &["Read and merge", "Restart"]
        ),
        waits(1207, "Name the findings backlog.", &[]),
        waits(1260, "A second line for the same issue.", &["Yes"]),
    );
    let asks = from_report(&report);
    assert_eq!(asks.len(), 2, "a wait named twice is one wait");
    assert_eq!(asks[0].question, "Read and merge, or restart?");
    assert_eq!(asks[1].question, "Name the findings backlog.");
    assert!(
        asks[1].options.is_empty(),
        "an ask may wait with no choices"
    );

    // A heading with its row on the same line is one row.
    let one = from_report(&format!(
        "{WAITS_HEAD} {}",
        waits(9, "Grant the path?", &["Yes"])
    ));
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].issue, Some(9));
    // Prose after the heading is no row, and neither is a report without one.
    assert!(from_report(&format!("{WAITS_HEAD}\nprose, not a row")).is_empty());
    assert!(from_report("NOTHING_NEW").is_empty());
}

/// The page draws this JSON by name and keeps text as text. Both are the
/// contract: a renamed field shows an empty row, and a question that reached
/// the page as markup would be the report problem back again.
#[test]
fn the_row_the_page_draws_carries_its_fields_by_name() {
    let a = parse_waits(&waits(
        1260,
        "Read and merge, or restart?",
        &["Read and merge", "Leave it"],
    ))
    .unwrap();
    let (rows, _) = deck(&[a], &[], "2026-11-04T13:33");
    let json = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(json["issue"], 1260);
    assert_eq!(json["question"], "Read and merge, or restart?");
    assert_eq!(json["options"][0], "Read and merge");
    assert_eq!(json["options"][1], "Leave it");
    assert_eq!(json["link"], "o/r/pull/1260");
    assert_eq!(json["waiting"], serde_json::Value::Null);
    assert_eq!(json["newer_above"], false);

    // A question that reads with markup in it is no row at all: `reads()`
    // refuses it, so nothing reaches the page that a reader could mistake for
    // part of it. The named fields are what the page draws.
    let risky = parse_waits(&waits(7, "Merge <b>now</b>?", &["Yes"]));
    assert_eq!(risky, None, "markup in a question is no row");
    let clean = parse_waits(&waits(7, "Merge now, or wait?", &["Merge now", "Wait"])).unwrap();
    let (rows, _) = deck(&[clean], &[], "2026-11-04T13:33");
    let json = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(json["question"], "Merge now, or wait?");
    assert_eq!(json["options"][1], "Wait");
}
