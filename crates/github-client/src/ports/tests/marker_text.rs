//! tehas's markers read out of a text: this item's taken out and typed in
//! order, another item's left in the text, an unreadable one kept, and a
//! cited, quoted or code one no marker. Every marker text here is written
//! from slice 1's rows or by the adapter's own `typed`, never by hand.

use std::num::{NonZeroU32, NonZeroU64};

use tehas_ports::{
    BlueprintNo, FinishMarker, FinishResult, KeyText, LastAttemptMarker, Marker, MarkerKind,
    MillwrightAction, MillwrightMarker, ParkMarker, QuestionKind, Ref, Sha256, TicketKey,
};

use super::super::marker_text::{cite, read, typed};
use super::super::words::marker_row_of;

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn here(n: u64) -> Ref<TicketKey> {
    Ref::Here(TicketKey::Number(NonZeroU64::new(n).unwrap()))
}

fn sha(c: char) -> Sha256 {
    Sha256::new(c.to_string().repeat(64)).unwrap()
}

pub(super) fn question(blueprint: u64) -> Marker {
    Marker::Question {
        kind: QuestionKind::Plan,
        blueprint: no(blueprint),
        turn: NonZeroU32::new(2).unwrap(),
    }
}

/// One marker of each kind the table has a row for, of blueprint 7.
pub(super) fn every_kind() -> Vec<Marker> {
    let mut park = ParkMarker::new(no(7), sha('a'));
    park.step = tehas_ports::MarkerWord::new("tests").unwrap();
    park.provider = true;
    let mut finish = FinishMarker::new(no(7), FinishResult::Opened);
    finish.by_poll = true;
    let mut last = LastAttemptMarker::new(sha('b'));
    last.note = "What the cycle learned.\nTwo lines.".to_owned();
    vec![
        question(7),
        Marker::Blocked {
            by: vec![here(12), here(13)],
        },
        Marker::HoldCleared,
        Marker::Park(park),
        Marker::Finish(finish),
        Marker::Finish(FinishMarker::new(no(7), FinishResult::Refused)),
        Marker::LastAttempt(last),
        Marker::Millwright(MillwrightMarker::new(no(7), MillwrightAction::Retry)),
        Marker::TicketOf(here(7)),
        Marker::TicketOf(Ref::Here(TicketKey::Key(KeyText::new("ABC-12").unwrap()))),
        Marker::Link {
            blueprint: no(7),
            remove: false,
        },
        Marker::Link {
            blueprint: no(8),
            remove: true,
        },
    ]
}

pub(super) fn text_of(m: &Marker) -> String {
    typed(m).expect("a writable marker")
}

#[test]
fn every_kind_is_taken_out_and_typed_in_order() {
    let all = every_kind();
    let mut body = String::from("Before.\n");
    for m in &all {
        body.push_str(&text_of(m));
        body.push('\n');
    }
    body.push_str("After.");
    let r = read(&body, Some(no(7)));
    assert_eq!(r.markers, all);
    assert_eq!(r.text, "Before.\nAfter.");
}

#[test]
fn another_items_marker_stays_in_the_text_and_is_not_answered() {
    let other = text_of(&question(8));
    let body = format!("{other}\n{}", text_of(&question(7)));
    let r = read(&body, Some(no(7)));
    assert_eq!(r.markers, vec![question(7)]);
    assert_eq!(r.text, other);
}

#[test]
fn an_unreadable_marker_of_this_item_is_kept_where_it_stands() {
    let good = text_of(&question(7));
    let cases = [
        good.replace("turn=2", "turn=02"),
        good.replace("turn=2", "turn=x"),
        good.replace("kind=plan", "kind=nope"),
        good.replace(" turn=2", ""),
        good.replace("turn=2", "turn=2 turn=3"),
    ];
    for bad in cases {
        let body = format!("{bad}\n{good}\n{bad}");
        let r = read(&body, Some(no(7)));
        let unreadable = Marker::Unreadable {
            kind: MarkerKind::Question,
        };
        assert_eq!(
            r.markers,
            vec![unreadable.clone(), question(7), unreadable],
            "{bad}"
        );
    }
    let many: Vec<String> = (1..=21).map(|n| n.to_string()).collect();
    let row = marker_row_of(&MarkerKind::Blocked).unwrap();
    let over = row.open.replace("{by}", &many.join(","));
    assert_eq!(
        read(&over, None).markers,
        vec![Marker::Unreadable {
            kind: MarkerKind::Blocked
        }]
    );
    let block = marker_row_of(&MarkerKind::LastAttempt).unwrap();
    let open_only = format!("{}\nnote", block.open.replace("{base}", &"b".repeat(64)));
    assert_eq!(
        read(&open_only, None).markers,
        vec![Marker::Unreadable {
            kind: MarkerKind::LastAttempt
        }]
    );
}

#[test]
fn a_cited_quoted_or_code_marker_is_text() {
    let m = text_of(&question(7));
    for body in [
        cite(&question(7)),
        format!("> {m}"),
        format!("```\n{m}\n```"),
        format!("~~~\n{m}\n~~~"),
        format!("say `{m}` here"),
    ] {
        let r = read(&body, Some(no(7)));
        assert!(r.markers.is_empty(), "{body}");
        assert_eq!(r.text, body);
    }
    assert!(cite(&question(7)).contains(&m));
    assert_eq!(cite(&Marker::Unknown), "");
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::Question,
    };
    assert_eq!(cite(&unreadable), "");
}

#[test]
fn a_bare_marker_is_bare_and_stays_as_prose() {
    let row = marker_row_of(&MarkerKind::Question).unwrap();
    let wrapped = text_of(&question(7));
    let bare = wrapped
        .strip_prefix(&row.open[..row.open.find(row.word).unwrap()])
        .unwrap()
        .strip_suffix(" -->")
        .unwrap()
        .to_owned();
    let body = format!("Please {bare}");
    let r = read(&body, Some(no(7)));
    assert_eq!(
        r.markers,
        vec![Marker::Bare {
            kind: MarkerKind::Question,
            read: Some(Box::new(question(7)))
        }]
    );
    assert_eq!(r.text, body);
    // The kind's words with no field are prose.
    let prose = format!("about {} today", row.word);
    assert!(read(&prose, Some(no(7))).markers.is_empty());
}

#[test]
fn our_prefix_with_a_word_no_row_has_is_unknown() {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    let unknown = row.open.replace(row.word, &format!("{}x", row.word));
    assert_eq!(read(&unknown, None).markers, vec![Marker::Unknown]);
}

#[test]
fn two_blocks_of_one_kind_are_each_unreadable() {
    let mut last = LastAttemptMarker::new(sha('b'));
    last.note = "n".to_owned();
    let m = text_of(&Marker::LastAttempt(last));
    let r = read(&format!("{m}\n{m}"), None);
    let bad = Marker::Unreadable {
        kind: MarkerKind::LastAttempt,
    };
    assert_eq!(r.markers, vec![bad.clone(), bad]);
}

/// The finish marker of the first read's probes, of blueprint 7.
fn finish() -> Marker {
    Marker::Finish(FinishMarker::new(no(7), FinishResult::Opened))
}

fn dead_in(body: &str) {
    let r = read(body, Some(no(7)));
    assert!(r.markers.is_empty(), "{body:?} read {:?}", r.markers);
    assert_eq!(r.text, body);
}

fn live_in(body: &str) {
    assert_eq!(read(body, Some(no(7))).markers, vec![finish()], "{body:?}");
}

#[test]
fn a_fence_closed_by_a_shorter_fence_is_still_open() {
    let m = text_of(&finish());
    dead_in(&format!("````\n```\n{m}\n````"));
    dead_in(&format!("~~~~\n~~~\n{m}\n~~~~"));
}

#[test]
fn a_fence_with_words_after_it_does_not_close_one() {
    let m = text_of(&finish());
    dead_in(&format!("```\n```rust\n{m}\n```"));
}

#[test]
fn a_fence_indented_four_spaces_does_not_close_one() {
    let m = text_of(&finish());
    dead_in(&format!("```\n    ```\n{m}\n```"));
}

#[test]
fn an_escaped_backtick_opens_no_span() {
    let m = text_of(&finish());
    dead_in(&format!("x \\`` {m} `"));
}

#[test]
fn a_backtick_fence_with_a_backtick_in_its_words_opens_none() {
    let m = text_of(&finish());
    live_in(&format!("``` a`b\n{m}"));
}

// The cases of tehas's console/github/tests/markers_dead.rs at
// 87ad93355, the same bodies and answers: where a marker is text, as
// GitHub renders it.

#[test]
fn a_marker_on_a_line_that_lazily_continues_a_quote_is_text() {
    let m = text_of(&finish());
    dead_in(&format!("> quoted\nlazy {m}"));
    // The lazy paragraph runs on to its next line too.
    dead_in(&format!("> quoted\nlazy\nmore {m}"));
}

#[test]
fn a_blank_line_ends_the_quote_and_the_marker_after_it_reads() {
    let m = text_of(&finish());
    live_in(&format!("> quoted\n\n{m}"));
}

#[test]
fn a_marker_line_right_after_a_quote_starts_a_block_of_its_own_and_reads() {
    // A `<!--` at a line's start opens an HTML block, which ends the
    // quote's paragraph rather than continuing it.
    let m = text_of(&finish());
    live_in(&format!("> quoted\n{m}"));
}

#[test]
fn a_marker_in_an_indented_code_block_after_a_blank_line_is_text() {
    let m = text_of(&finish());
    dead_in(&format!("para\n\n    {m}"));
    dead_in(&format!("para\n\n\t{m}"));
    // At the text's start, and on the block's later lines.
    dead_in(&format!("    {m}"));
    dead_in(&format!("para\n\n    code\n\n    {m}"));
}

#[test]
fn a_line_indented_under_a_paragraph_continues_it_and_its_marker_reads() {
    // CommonMark: an indented code block cannot interrupt a paragraph.
    let m = text_of(&finish());
    live_in(&format!("para\n    {m}"));
}

#[test]
fn an_indented_line_in_a_list_item_is_the_item_s_text_as_before() {
    let m = text_of(&finish());
    live_in(&format!("- item\n\n    {m}"));
    // A paragraph that ends the list makes the next indented line code.
    dead_in(&format!("- item\n\npara\n\n    {m}"));
}

/// A known departure: a code span that crosses a line end is read as no
/// span, so a marker inside one reads.
#[test]
fn a_code_span_across_line_ends_is_a_known_departure_and_reads_as_no_span() {
    let m = text_of(&finish());
    live_in(&format!("a `x\nb {m} `"));
}

#[test]
fn a_text_ending_in_a_quote_reads_back_with_its_markers_after_it() {
    let q = Marker::Question {
        kind: QuestionKind::Park,
        blueprint: no(7),
        turn: NonZeroU32::new(1).unwrap(),
    };
    let body = format!(
        "Said:\n> quoted\n\n{}\n{}",
        text_of(&Marker::HoldCleared),
        text_of(&q)
    );
    assert_eq!(
        read(&body, Some(no(7))).markers,
        vec![Marker::HoldCleared, q]
    );
}

#[test]
fn a_first_line_marker_before_an_indented_text_reads_back() {
    let body = format!("{}\n    indented first line\nmore", text_of(&finish()));
    let back = read(&body, Some(no(7)));
    assert_eq!(back.markers, vec![finish()]);
    assert_eq!(back.text, "    indented first line\nmore");
}

#[test]
fn the_old_millwright_word_of_this_item_is_unreadable_and_of_another_stays() {
    let row = marker_row_of(&MarkerKind::Millwright).unwrap();
    let word = row.word.replace("millwright", "fixer");
    let open = &row.open[..row.open.find(row.word).unwrap()];
    let own = format!("{open}{word} issue=7 action=retry -->");
    let r = read(&own, Some(no(7)));
    assert_eq!(
        r.markers,
        vec![Marker::Unreadable {
            kind: MarkerKind::Millwright
        }]
    );
    let other = format!("{open}{word} issue=8 action=retry -->");
    let r = read(&other, Some(no(7)));
    assert!(r.markers.is_empty());
    assert_eq!(r.text, other);
}
