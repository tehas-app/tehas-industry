//! The deck of what waits on the administrator: the row shape, its choices,
//! its links, its order, and the answer a button sends.
//!
//! The row form is the millwright's own: `mw-mem ask open` prints one ask per
//! line with its five fields separated by a tab. The last test writes the
//! asks table as the script writes it and prints the row as the script prints
//! it, because the shape this file reads back is the shape that script prints,
//! and a test of both against a fixture only agrees with itself. The database
//! is the seam between them; the `sqlite3` CLI is only how the script reaches
//! it on a host, so the test drives it with rusqlite, the engine under it.

use std::path::Path;

use foreman::ask::{
    Ask, OPTIONS_MAX, ROWS_MAX, TEXT_MAX, deck, link, open_row, options, parse_row, waited_seconds,
};
use rusqlite::{Connection, params};

/// A stamp as `ask open` prints it: to the minute, which is what the tool
/// keeps, so the tests say what the deck really receives.
const NOW: &str = "2026-11-04T13:33";

fn ask(id: u64, issue: u64, at: &str, question: &str, opts: &[&str]) -> Ask {
    Ask {
        id: Some(id),
        issue: Some(issue),
        question: question.to_owned(),
        options: opts.iter().map(|o| (*o).to_owned()).collect(),
        link: link(question, Some(issue)),
        at: Some(at.to_owned()),
    }
}

#[test]
fn a_row_is_its_question_and_its_choices() {
    let a = ask(
        7,
        1260,
        "2026-11-04T12:49",
        "PR #1260 is stopped: read and merge, or restart with raised build memory?",
        &["Read and merge", "Restart with raised build memory"],
    );
    let (rows, broken) = deck(&[a], &[], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!((r.id, r.issue), (Some(7), Some(1260)));
    assert_eq!(r.options.len(), 2);
    // 12:49Z to 13:33Z, read from the ask's own time.
    assert_eq!(r.waiting, Some(44 * 60));
    assert_eq!(r.link, None);
    assert!(!r.newer_above);
}

#[test]
fn newest_waits_first_and_the_oldest_row_says_a_younger_one_is_above() {
    let old = ask(
        1,
        1153,
        "2026-10-01T03:00",
        "Close #1153 as completed?",
        &["Yes", "No"],
    );
    let new = ask(2, 1235, "2026-11-04T13:30", "Queue #1235?", &["Yes", "No"]);
    let (rows, _) = deck(&[old, new], &[], NOW);
    assert_eq!(
        rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![Some(2), Some(1)],
        "the younger ask waited 3 minutes, the older one over a month"
    );
    assert!(!rows[0].newer_above);
    assert!(rows[1].newer_above);
}

#[test]
fn a_step_with_no_ask_row_is_listed_and_has_no_choices() {
    let a = Ask::step(
        Some(1207),
        "Name the findings backlog: it unblocks 57 improve reviews.",
        None,
    );
    assert_eq!((a.id, a.options.len()), (None, 0));
    let (rows, broken) = deck(&[], &[a], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 1);
    // No time of its own: the wait is not known, and it is not shown as new.
    assert_eq!(rows[0].waiting, None);
}

#[test]
fn a_step_of_no_text_is_named_and_listed_rather_than_left_blank() {
    // A step's text is what the person reads. Nothing to read is not a row of
    // blanks: it is named for what it is, and still listed, because the fact
    // that something waits is what must never be hidden.
    let blank = Ask::step(Some(15), "   ", None);
    let (rows, broken) = deck(&[], &[blank], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].issue, Some(15));
    assert!(
        !rows[0].question.trim().is_empty(),
        "{:?}",
        rows[0].question
    );
    assert!(rows[0].options.is_empty(), "a step has no choices to press");
}

#[test]
fn an_undated_step_waits_below_the_dated_ones() {
    let dated = ask(3, 9, "2026-09-01T00:00", "Old", &["Yes"]);
    let undated = Ask::step(Some(10), "A close the harness refused", None);
    let (rows, _) = deck(&[dated], &[undated], NOW);
    assert_eq!(
        rows.iter().map(|r| r.issue).collect::<Vec<_>>(),
        vec![Some(9), Some(10)]
    );
    assert!(rows[1].newer_above);
}

#[test]
fn a_row_that_does_not_read_is_left_out_and_named() {
    let markup = ask(4, 11, NOW, "Merge <script>now</script>?", &["Yes"]);
    let long = ask(6, 13, NOW, &"q".repeat(TEXT_MAX + 1), &["Yes"]);
    let zero_id = Ask {
        id: Some(0),
        issue: Some(14),
        question: "Which?".into(),
        options: vec!["Yes".into()],
        link: None,
        at: Some(NOW.into()),
    };
    let zero_issue = Ask {
        issue: Some(0),
        ..zero_id.clone()
    };
    let (rows, broken) = deck(&[markup.clone(), long, zero_id, zero_issue], &[], NOW);
    assert!(rows.is_empty(), "{rows:?}");
    assert_eq!(broken, vec!["ask #4", "ask #6", "ask #0", "ask #0"]);
    // What does read, reads: markup in a choice and a URL named in a
    // question cost the buttons and the link, never the row. A wait nobody
    // sees is the failure this deck exists to prevent.
    let choice_markup = ask(20, 20, NOW, "Which?", &["yes <b>now</b>"]);
    let named = ask(
        21,
        1260,
        NOW,
        "merge https://github.com/o/r/pull/1260?",
        &["Yes"],
    );
    let commits = ask(
        22,
        22,
        NOW,
        "see https://github.com/o/r/pull/1/commits",
        &["Yes"],
    );
    let (rows, broken) = deck(&[choice_markup, named, commits], &[], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .find(|r| r.id == Some(20))
            .unwrap()
            .options
            .is_empty(),
        "a choice with markup offers no button"
    );
    assert_eq!(
        rows.iter()
            .find(|r| r.id == Some(21))
            .unwrap()
            .link
            .as_deref(),
        Some("o/r/pull/1260")
    );
    assert_eq!(
        rows.iter().find(|r| r.id == Some(22)).unwrap().link,
        None,
        "a URL that is not an issue or a pull request is no link"
    );
}

#[test]
fn the_deck_holds_what_a_person_can_read() {
    let many: Vec<Ask> = (1..=(ROWS_MAX + 20) as u64)
        .map(|n| ask(n, n, NOW, &format!("Which #{n}?"), &["Yes"]))
        .collect();
    let (rows, _) = deck(&many, &[], NOW);
    assert_eq!(rows.len(), ROWS_MAX);
}

#[test]
fn a_row_offers_the_choices_a_button_can_answer() {
    // More choices than the page answers is an ask told badly, and one choice
    // carrying markup is the same. Either way the row is still listed, so the
    // administrator sees it waits, and the typed box is how it is answered.
    let marked = Ask {
        id: Some(30),
        issue: Some(30),
        question: "Which?".into(),
        options: vec!["yes <b>now</b>".into()],
        link: None,
        at: Some("2026-11-04T13:00".into()),
    };
    let (rows, broken) = deck(std::slice::from_ref(&marked), &[], NOW);
    assert_eq!(broken, Vec::<String>::new(), "a row that reads is listed");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].options.is_empty(), "{:?}", rows[0].options);
    // Four choices is still a decision a button answers.
    let four: Vec<String> = (1..=OPTIONS_MAX).map(|n| n.to_string()).collect();
    let ok = Ask {
        options: four.clone(),
        ..marked.clone()
    };
    assert!(ok.reads_fully());
    assert_eq!(deck(std::slice::from_ref(&ok), &[], NOW).0[0].options, four);
}

#[test]
fn the_choices_of_an_ask_are_read_as_they_were_written() {
    assert_eq!(options("   "), Vec::<String>::new());
    assert_eq!(
        options(" Pause | Keep polling "),
        vec!["Pause", "Keep polling"]
    );
    assert_eq!(options("a | b | c"), vec!["a", "b", "c"]);
    // A pipe inside a choice is text when it is not spaced.
    assert_eq!(options("push a|b"), vec!["push a|b"]);
    // A part that reads as nothing means the list was written wrongly, so
    // none of it is offered rather than a list with a hole in it. The same
    // for a part carrying markup: a button must not reach the page with it.
    assert_eq!(options("Yes |   | No"), Vec::<String>::new());
    assert_eq!(options("Yes | <b>No</b>"), Vec::<String>::new());
    // Past what a button answers is not a decision this page asks, and the
    // limit is held here rather than at the record so both readers agree.
    let many = (1..=OPTIONS_MAX + 1)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" | ");
    assert_eq!(options(&many), Vec::<String>::new());
    let answerable = (1..=OPTIONS_MAX)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(" | ");
    assert_eq!(options(&answerable).len(), OPTIONS_MAX);
}

#[test]
fn a_row_the_tool_printed_reads_back_as_the_values_it_was_made_from() {
    let (id, at, issue) = (21u64, "2026-11-04T12:49", 1260u64);
    let question = "Read and merge https://github.com/o/r/pull/1260, then what?";
    let opts = "Read and merge | Restart with raised build memory | Leave it";
    let a = parse_row(&open_row(id, at, issue, question, opts)).expect("the tool's own row reads");
    assert_eq!((a.id, a.issue), (Some(21), Some(1260)));
    assert_eq!(a.at.as_deref(), Some(at));
    assert_eq!(a.question, question);
    assert_eq!(
        a.options,
        vec![
            "Read and merge",
            "Restart with raised build memory",
            "Leave it"
        ]
    );
    assert_eq!(a.link.as_deref(), Some("o/r/pull/1260"));
}

#[test]
fn an_ask_never_shows_a_link_to_a_page_other_than_its_own() {
    // The ask's own issue is the one the answer will settle. A link to a
    // second page is left off, because pressing a button for this ask and
    // landing on another issue's page misleads the person reading it.
    let a = parse_row(&open_row(
        21,
        "2026-11-04T12:49",
        1260,
        "merge https://github.com/o/r/pull/9 and https://github.com/o/r/pull/1260?",
        "Yes",
    ))
    .unwrap();
    assert_eq!(a.link, None, "the question names two pages");

    // The ask's own page, however it is written, is the one that opens.
    let own = parse_row(&open_row(
        22,
        "2026-11-04T12:49",
        1260,
        "merge https://github.com/o/r/pull/1260, or wait?",
        "Yes",
    ))
    .unwrap();
    assert_eq!(own.link.as_deref(), Some("o/r/pull/1260"));
}

#[test]
fn a_question_holding_a_pipe_or_a_colon_is_still_one_field() {
    let row = open_row(
        3,
        "2026-11-04T12:49",
        14,
        "Split a | b: yes or no?",
        "Yes | No",
    );
    let a = parse_row(&row).unwrap();
    assert_eq!(a.question, "Split a | b: yes or no?");
    assert_eq!(a.options, vec!["Yes", "No"]);
}

#[test]
fn an_ask_recorded_with_no_choices_has_an_empty_last_field() {
    let row = open_row(4, "2026-11-04T12:49", 14, "Name the findings backlog.", "");
    let a = parse_row(&row).unwrap();
    assert_eq!(a.options, Vec::<String>::new());
    assert_eq!(a.question, "Name the findings backlog.");
}

#[test]
fn a_row_the_tool_could_not_have_printed_is_not_read_as_one() {
    for bad in [
        "x\t2026-11-04T12:49\t1\tq\ta",      // id is not a number
        "0\t2026-11-04T12:49\t1\tq\ta",      // id 0 is not an ask
        "21\tnot a time\t1\tq\ta",           // the stamp does not read
        "21\t2026-11-04T12:49\tx\tq\ta",     // issue is not a number
        "21\t2026-11-04T12:49\t0\tq\ta",     // issue 0 is not an issue
        "21\t2026-11-04T12:49\t1\t\t",       // no question
        "21\t2026-11-04T12:49\t1\tq",        // one field short
        "#21\t2026-11-04T12:49\t1\tq\ta",    // the tool prints no '#'
        "21 | 2026-11-04T12:49 | 1 | q | a", // the pipe form is not a row
        "",
        "   ",
    ] {
        assert_eq!(parse_row(bad), None, "{bad:?}");
    }
}

#[test]
fn a_link_is_only_a_github_issue_or_pull() {
    assert_eq!(
        link("see https://github.com/o/r/pull/1260 for it", None),
        Some("o/r/pull/1260".into())
    );
    assert_eq!(
        link("https://github.com/o/r/issues/44", None),
        Some("o/r/issues/44".into())
    );
    for no in [
        "https://evil.example.org/o/r/pull/1",
        "http://github.com/o/r/pull/1",
        "https://github.com/o/r/pull/1/commits",
        "https://github.com/o/r/compare/main...x",
        "https://github.com/o/r/pull/x",
        "https://github.com/o/r/pull/",
        "https://github.com/o",
        "https://github.com/o/r/pull/1?x=y",
        "no link here",
    ] {
        assert_eq!(link(no, None), None, "{no}");
    }
}

#[test]
fn a_link_joined_to_punctuation_still_opens_its_page() {
    // "merge https://github.com/o/r/pull/1260, then close it" is how an ask
    // is written, and a row with no link is worse for the reader than one
    // that cuts the comma off the end.
    for (text, want) in [
        (
            "merge https://github.com/o/r/pull/1260, then close it",
            "o/r/pull/1260",
        ),
        ("<https://github.com/o/r/issues/9>", "o/r/issues/9"),
        ("see (https://github.com/o/r/pull/8).", "o/r/pull/8"),
        ("https://github.com/o/r/pull/7: it waits", "o/r/pull/7"),
        (
            "Should @janit merge https://github.com/o/r/pull/18: hand-push, or grant the path?",
            "o/r/pull/18",
        ),
    ] {
        assert_eq!(link(text, None), Some(want.into()), "{text}");
    }
}

#[test]
fn a_wait_is_counted_from_the_ask_its_own_time() {
    assert_eq!(waited_seconds("2026-11-04T12:49", NOW), Some(44 * 60));
    assert_eq!(waited_seconds(NOW, NOW), Some(0));
    // A stamp ahead of now is a clock disagreeing, not a wait.
    assert_eq!(waited_seconds("2026-11-05T13:33:00Z", NOW), None);
    assert_eq!(waited_seconds("2026-11-04T25:00:00Z", NOW), None);
    assert_eq!(waited_seconds("2026-11-04T13:33:00", NOW), None);
    // A date the calendar does not have is no wait, and no crash.
    assert_eq!(waited_seconds("2026-02-30T00:00:00Z", NOW), None);
    assert_eq!(waited_seconds("2026-13-01T00:00:00Z", NOW), None);
    assert_eq!(waited_seconds("yesterday", NOW), None);
    // Across a month and a leap day, where a naive count of days goes wrong.
    assert_eq!(
        waited_seconds("2024-02-28T00:00:00Z", "2024-03-01T00:00:00Z"),
        Some(2 * 86400)
    );
    assert_eq!(
        waited_seconds("2023-02-28T00:00:00Z", "2023-03-01T00:00:00Z"),
        Some(86400)
    );
    assert_eq!(
        waited_seconds("2026-10-31T23:59:59Z", "2026-11-01T00:00:01Z"),
        Some(2)
    );
}

/// The `asks` table as `mw-mem init` makes it, and the row the same engine
/// prints for one ask. The store is the millwright's own, the row is the
/// tool's own shape (`ask open`'s five fields, the time cut to the minute),
/// and `foreman::ask` is what reads it back. sqlite3 is how the script
/// reaches this table on a host; the database itself is the shared part, so
/// the test drives it with the same engine and does not need the CLI on the
/// path to check the seam.
struct Millwright {
    db: Connection,
}

impl Millwright {
    fn open(path: &Path) -> Self {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE asks (
               id INTEGER PRIMARY KEY,
               at TEXT NOT NULL, industry TEXT NOT NULL, factory TEXT NOT NULL,
               issue INTEGER NOT NULL, question TEXT NOT NULL,
               options TEXT NOT NULL DEFAULT '',
               answer TEXT, answered_at TEXT);",
        )
        .unwrap();
        Self { db }
    }

    /// `ask add`: the record, and the id `ask open` prints as the row's first
    /// field. An ask recorded without choices leaves its options empty.
    fn add(&self, issue: i64, question: &str, options: &str) -> i64 {
        self.db
            .execute(
                "INSERT INTO asks (at, industry, factory, issue, question, options)
                 VALUES ('2026-11-04T12:49:00Z', 'i1', 'f1', ?1, ?2, ?3)",
                params![issue, question, options],
            )
            .unwrap();
        self.db.last_insert_rowid()
    }

    /// `ask answer`: what the administrator's button sends, recorded against
    /// the ask's own id, which is what takes its row out of the deck.
    fn answer(&self, id: i64, choice: &str) {
        self.db
            .execute(
                "UPDATE asks SET answer = ?2, answered_at = '2026-11-04T13:00:00Z'
                 WHERE id = ?1",
                params![id, choice],
            )
            .unwrap();
    }

    /// `ask open`: one ask a line, its fields separated by a tab, unanswered
    /// asks of this factory only, oldest record first.
    fn open_asks(&self) -> Vec<String> {
        let mut q = self
            .db
            .prepare(
                "SELECT id, substr(at, 1, 16), issue, question, options
                 FROM asks WHERE industry = 'i1' AND factory = 'f1' AND answer IS NULL
                 ORDER BY id",
            )
            .unwrap();
        q.query_map([], |r| {
            let id: i64 = r.get(0)?;
            let at: String = r.get(1)?;
            let issue: i64 = r.get(2)?;
            let question: String = r.get(3)?;
            let options: String = r.get(4)?;
            Ok(open_row(id as u64, &at, issue as u64, &question, &options))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
    }
}

/// The row the deck reads is the row the millwright's tool prints. Both
/// sides are checked here: the tool's own record and its own row, and the
/// chat's reading of it, so neither can drift from the other with a fixture
/// to agree with.
#[test]
fn what_ask_open_prints_is_what_the_deck_reads() {
    let home = std::env::temp_dir().join(format!("chat-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mw = Millwright::open(&home.join("m.db"));

    mw.add(
        1260,
        "Read and merge, or restart?",
        "Read and merge | Restart with raised build memory | Leave it",
    );
    mw.add(1207, "Name the findings backlog.", "");

    let first = mw.open_asks();
    let rows: Vec<&str> = first.iter().map(String::as_str).collect();
    assert_eq!(rows.len(), 2, "{first:?}");
    let a = parse_row(rows[0]).expect("ask open's first row reads");
    assert_eq!((a.id, a.issue), (Some(1), Some(1260)));
    assert_eq!(
        a.options,
        vec![
            "Read and merge",
            "Restart with raised build memory",
            "Leave it"
        ]
    );
    let b = parse_row(rows[1]).expect("ask open's second row reads");
    assert_eq!((b.id, b.issue), (Some(2), Some(1207)));
    assert_eq!(b.options, Vec::<String>::new());

    // What the tool stores is what the row carries: the memory keeps the full
    // second, `ask open` prints the minute, and an ask's issue is its own, so
    // the page can name and link the wait from the row alone.
    assert_eq!(a.at.as_deref(), Some("2026-11-04T12:49"));

    // The deck shows both, and after an answer the tool stops printing the
    // row, which is what takes the buttons away.
    let (rows, broken) = deck(&[a, b], &[], NOW);
    assert_eq!(broken, Vec::<String>::new());
    assert_eq!(rows.len(), 2);
    mw.answer(1, "Read and merge");
    assert_eq!(mw.open_asks().len(), 1);

    // The separator is what makes a row, so a field carrying one is refused at
    // the door: `ask add` stops with 64 before such a record is written,
    // because the row of such an ask cannot be read back.
    let refused = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts/mw-mem"),
    )
    .expect("the millwright's memory script is there");
    assert!(
        refused.contains("*$'\\t'*)")
            && refused.contains("may not hold a tab")
            && refused.contains("exit 64"),
        "ask add no longer refuses a tab in an issue, a question or a choice"
    );
    let _ = std::fs::remove_dir_all(&home);
}
