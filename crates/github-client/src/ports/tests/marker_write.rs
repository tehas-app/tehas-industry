//! The writer of markers: where each kind goes, that what it writes reads
//! back, and the bytes of each kind industry 1.0 wrote, byte for byte, so
//! a running install and the adapter read each other's comments. Marker
//! words come from slice 1's rows and the reader's names, never by hand;
//! where 1.0's writer is out of this crate's reach, its expected bytes are
//! copied with the file and line they come from, the word from the table.

use std::num::NonZeroU64;

use tehas_ports::{
    BlueprintNo, FinishMarker, FinishResult, LastAttemptMarker, MarkName, Marker, MarkerEdit,
    MarkerKey, MarkerKind, MillwrightAction, MillwrightMarker, Outcome, Ref, Refusal, Sha256,
    TicketKey,
};

use super::super::marker_text::{ASKED, ASKED_FIELD, HOLD, OM, OM_FINGERPRINT, OM_WORD, read};
use super::super::marker_write::{Place, edit, foreign_text, laid_out, place, render, write};
use super::super::words::{marker_row_of, marker_text};
use super::marker_text::every_kind;
use super::markers_oracle::{Class, oracle};

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn millwright(action: MillwrightAction) -> Marker {
    Marker::Millwright(MillwrightMarker::new(no(7), action))
}

fn hold(fields: &[(&str, &str)]) -> Marker {
    Marker::Project {
        name: MarkName::new(HOLD).unwrap(),
        key: None,
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn asked(key: &str) -> Marker {
    Marker::Project {
        name: MarkName::new(ASKED).unwrap(),
        key: Some(MarkerKey::new(format!("{ASKED_FIELD}={key}")).unwrap()),
        fields: vec![(ASKED_FIELD.to_owned(), key.to_owned())],
    }
}

fn om(print: &str) -> Marker {
    Marker::Project {
        name: MarkName::new(OM).unwrap(),
        key: Some(MarkerKey::new(format!("{OM_FINGERPRINT}={print}")).unwrap()),
        fields: vec![(OM_FINGERPRINT.to_owned(), print.to_owned())],
    }
}

fn millwright_word() -> &'static str {
    marker_row_of(&MarkerKind::Millwright).unwrap().word
}

// Bytes, per kind industry 1.0 wrote.

/// The hold: 1.0's own writer, called. `queue::ticket::hold` makes the
/// comment's text and its marker, and `text::write` writes them as 1.0
/// wrote a hold (crates/github-client/src/ports/text.rs, `write`).
#[test]
fn a_hold_is_written_byte_for_byte_as_one_zero_wrote_it() {
    for waited in [&[][..], &[4, 5][..]] {
        let (text, marker) = queue::ticket::hold("alice", "waits for the review", waited);
        let want = crate::ports::text::write(&text, std::slice::from_ref(&marker)).unwrap();
        let got = write(&text, std::slice::from_ref(&marker), Some(no(7))).unwrap();
        assert_eq!(got, want);
        assert_eq!(read(&got, Some(no(7))).markers, [marker]);
    }
}

/// The millwright's decision: its line first, the text on the next.
/// Copied from millwright/src/marker.rs lines 93 to 98 (`line`) and
/// millwright/src/comment.rs lines 40 to 44, which join the lines with a
/// line end; the word is the table's, which 1.0's literal spells.
#[test]
fn a_millwright_decision_is_written_byte_for_byte_as_one_zero_wrote_it() {
    let word = millwright_word();
    let text =
        "_Millwright, read by the model `m`._\n\n**Decision:** start this issue again as it is.";
    for (action, said) in [
        (MillwrightAction::Retry, "retry"),
        (MillwrightAction::Person, "person"),
        (MillwrightAction::Ask, "ask"),
    ] {
        let want = format!("<!-- {word} issue=7 action={said} -->\n{text}");
        assert_eq!(
            write(text, &[millwright(action)], Some(no(7))).unwrap(),
            want
        );
    }
}

/// The millwright's own question: the text, then its line on the next, as
/// 1.0's millwright wrote it (its marker.rs and comment.rs, before I4
/// slice 14 gave the writing to this adapter).
#[test]
fn the_millwrights_own_question_is_written_byte_for_byte_as_one_zero_wrote_it() {
    let word = millwright_word();
    let text = "Reply in a comment.";
    let want = format!("{text}\n<!-- {word} {ASKED_FIELD}=no-park -->");
    let got = write(text, &[asked("no-park")], None).unwrap();
    assert_eq!(got, want);
    assert_eq!(read(&got, None).markers, [asked("no-park")]);
}

/// om's marker: after the text and a blank line, a line end after it.
/// Copied from industry/src/om.rs lines 79 to 81 (`marker`) and 96 to 100
/// (`text`), its word the reader's.
#[test]
fn oms_marker_is_written_byte_for_byte_as_one_zero_wrote_it() {
    let print = "55e9e1dd33558317";
    let text = "## Where it surfaces\n\nRead at `v1.4.2`.";
    let want = format!("{text}\n\n<!-- {OM_WORD} {OM_FINGERPRINT}={print} -->\n");
    let got = write(text, &[om(print)], None).unwrap();
    assert_eq!(got, want);
    let back = read(&got, None);
    assert_eq!(back.markers, [om(print)]);
    assert_eq!(back.text, text);
}

// Where each kind goes.

#[test]
fn each_kind_goes_where_one_x_and_one_zero_put_it() {
    let lead = [
        millwright(MillwrightAction::Retry),
        Marker::Finish(FinishMarker::new(no(7), FinishResult::Opened)),
        hold(&[("by", "alice")]),
    ];
    for m in &lead {
        assert_eq!(place(m), Place::Lead, "{m:?}");
        let got = write("Text.", std::slice::from_ref(m), Some(no(7))).unwrap();
        assert_eq!(got, format!("{}\nText.", render(m).unwrap()));
    }
    assert_eq!(place(&asked("k")), Place::Next);
    assert_eq!(place(&om("0123456789abcdef")), Place::After);
    for m in every_kind() {
        if matches!(m.kind(), MarkerKind::Millwright | MarkerKind::Finish) {
            continue;
        }
        assert_eq!(place(&m), Place::After, "{m:?}");
        let got = write("Text.", std::slice::from_ref(&m), Some(no(7))).unwrap();
        assert_eq!(got, format!("Text.\n\n{}", marker_text(&m)), "{m:?}");
    }
}

#[test]
fn every_kind_reads_back_as_written_alone_and_together() {
    for m in every_kind() {
        for text in ["", "One line.", "Two\n\nparagraphs."] {
            let got = write(text, std::slice::from_ref(&m), Some(no(7)));
            let Ok(body) = got else {
                // Two leading markers of one text are refused, not here.
                panic!("{m:?} beside {text:?}: {got:?}");
            };
            let back = read(&body, Some(no(7)));
            assert_eq!(back.markers, std::slice::from_ref(&m), "{body:?}");
            assert_eq!(back.text, text, "{body:?}");
        }
    }
    let tail: Vec<Marker> = every_kind()
        .into_iter()
        .filter(|m| place(m) == Place::After)
        // One block of a kind in a text.
        .filter(|m| m.kind() != MarkerKind::LastAttempt)
        .collect();
    let mut all = vec![millwright(MillwrightAction::Ask)];
    all.extend(tail);
    all.push(asked("k"));
    all.push(om("0123456789abcdef"));
    let body = write("Text.", &all, Some(no(7))).unwrap();
    let back = read(&body, Some(no(7)));
    assert_eq!(back.markers, laid_out(&all));
    assert_eq!(back.text, "Text.");
}

#[test]
fn a_hold_and_a_question_and_om_keep_their_one_zero_places_together() {
    let body = write("Held.", &[asked("k"), hold(&[("by", "alice")])], None).unwrap();
    let o = &body[..body.find(HOLD).unwrap()];
    assert_eq!(
        body,
        format!(
            "{o}{HOLD} by=alice -->\nHeld.\n<!-- {} {ASKED_FIELD}=k -->",
            millwright_word()
        )
    );
}

#[test]
fn a_text_with_no_marker_is_kept_as_it_is() {
    for text in ["", "a  \n\n", "\n\nlead", "x\r\ny"] {
        assert_eq!(write(text, &[], None).unwrap(), text);
    }
}

#[test]
fn foreign_text_finds_ours_and_lets_another_projects_line_pass() {
    let other = format!("<!-- {}:handoff issue=7 cap=budget -->", "pi-rukas");
    assert!(!foreign_text(&other));
    assert!(!foreign_text("plain words with tehas in them"));
    assert!(!foreign_text("<!-- a comment of a person -->"));
    let cleared = marker_row_of(&MarkerKind::HoldCleared).unwrap().open;
    assert!(foreign_text(cleared));
    assert!(foreign_text(&format!("```\n{cleared}\n```")));
    // A project marker of industry's in another case.
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    let o = &row.open[..row.open.find(row.word).unwrap()];
    assert!(foreign_text(&format!(
        "{o}{} by=x -->",
        HOLD.to_ascii_uppercase()
    )));
}

#[test]
fn a_cited_marker_is_refused_in_a_text() {
    for m in every_kind() {
        let cited = super::super::marker_text::cite(&m);
        assert!(foreign_text(&cited), "{cited:?}");
        assert!(write(&format!("See {cited}."), &[], None).is_err());
    }
}

#[test]
fn a_hold_naming_tickets_reads_back_its_fields_in_order() {
    let m = hold(&[("by", "alice"), ("waited_on", "1,2")]);
    let body = write("Held by alice: later", std::slice::from_ref(&m), None).unwrap();
    assert_eq!(read(&body, None).markers, [m]);
}

/// The markers that restrain the factory: a missed one makes it do more.
fn restraints() -> Vec<Marker> {
    let mut out: Vec<Marker> = every_kind()
        .into_iter()
        .filter(|m| {
            matches!(
                m.kind(),
                MarkerKind::Question
                    | MarkerKind::Blocked
                    | MarkerKind::Declined
                    | MarkerKind::Park
                    | MarkerKind::Finish
                    | MarkerKind::LastAttempt
                    | MarkerKind::HoldCleared
            )
        })
        .collect();
    out.push(millwright(MillwrightAction::Ask));
    out.push(millwright(MillwrightAction::Person));
    out.push(hold(&[("by", "alice")]));
    out.push(asked("no-park"));
    out
}

/// Texts whose end could swallow what follows them, as a renderer or a
/// reader reads them.
fn swallowing_ends() -> Vec<&'static str> {
    vec![
        "Before.\n```\nunclosed fence",
        "Before.\n~~~\nunclosed tilde fence",
        "Before.\n<div>\nan open block",
        "Before.\n<pre>\nan open pre block",
        "Before.\n- a list item",
        "Before.\n> a quote line",
        "| a | table |\n| --- | --- |\n| a | row |",
        "A paragraph with a single ` backtick run",
        "Before.\n    indented code",
    ]
}

/// Every restraint written after any text either reads back live, typed,
/// in the whole composed body, or is refused: a body whose restraint is
/// dead is never made. The refused pairs are the ones the whole-body read
/// back catches.
#[test]
fn a_restraint_after_any_text_reads_live_or_is_refused() {
    let mut refused = Vec::new();
    for m in restraints() {
        for text in swallowing_ends() {
            match write(text, std::slice::from_ref(&m), Some(no(7))) {
                Ok(body) => {
                    let back = read(&body, Some(no(7)));
                    assert!(back.markers.contains(&m), "{m:?} dead in {body:?}");
                    assert_eq!(back.text, text, "{body:?}");
                }
                Err(o) => {
                    assert_eq!(
                        o,
                        tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid),
                        "{m:?} after {text:?}"
                    );
                    refused.push((place(&m), text));
                }
            }
        }
    }
    // Only a marker after the text can be swallowed: one on the first
    // line never is, and an unclosed fence always swallows what follows.
    assert!(
        refused.iter().all(|(p, _)| *p != Place::Lead),
        "{refused:?}"
    );
    // Today's reader: only a fence the text leaves open swallows the
    // marker after it, for every kind placed after the text.
    assert!(
        refused.iter().all(|(_, t)| t.contains("fence")),
        "{refused:?}"
    );
    assert!(refused.iter().any(|(_, t)| t.contains("unclosed fence")));
}

/// Texts that end with something open, which may swallow what follows:
/// tehas's `OPEN_ENDINGS` (console/github/tests/markers_restraint.rs at
/// da5c55804), the same texts in the same order, so both repositories hold
/// their writers to one case set.
const OPEN_ENDINGS: &[&str] = &[
    "Said:\n```\nperson text",
    "~~~\nx",
    "<div>\nx",
    "<pre>\nx",
    "<script>\nx",
    "<!-- open",
    "- item",
    "1. item\n   more",
    "> quoted",
    "> quoted\nlazy",
    "| a | b |\n|---|---|\n| 1 | 2 |",
    "p\na | b\n-|-",
    "a ` b",
    "    indented",
];

/// That comrak, the oracle of where GitHub shows a marker, holds every
/// occurrence of `m`'s word in `body` as hidden HTML: the reader's own
/// read back is not the only judge of a posted restraint.
fn hidden(m: &Marker, body: &str) {
    let words = render(m).unwrap();
    let word = words.split(' ').nth(1).unwrap();
    let classes = oracle(body, word);
    assert!(
        !classes.is_empty() && classes.iter().all(|c| *c == Class::Live),
        "{m:?} posted as {classes:?}: {body:?}"
    );
}

/// Whether each write and each in-place edit of `m` after each open
/// ending is posted: a body posted with `m` dead panics. A dead read of a
/// restraint makes the factory do more, so the writer reads the whole
/// composed body back and refuses it unless every marker it wrote reads.
fn outcomes(m: &Marker) -> Vec<(&'static str, bool, bool)> {
    let mut out = Vec::new();
    for text in OPEN_ENDINGS {
        let written = write(text, std::slice::from_ref(m), Some(no(7)));
        if let Ok(body) = &written {
            assert!(
                read(body, Some(no(7))).markers.contains(m),
                "{m:?} written dead after {text:?}: {body:?}"
            );
            hidden(m, body);
        }
        let asked = MarkerEdit {
            set: vec![m.clone()],
            ..Default::default()
        };
        let edited = edit(text, None, &asked, Some(no(7)));
        if let Ok(Some(body)) = &edited {
            assert!(
                read(body, Some(no(7))).markers.contains(m),
                "{m:?} edited in dead after {text:?}: {body:?}"
            );
            hidden(m, body);
        }
        out.push((*text, written.is_ok(), matches!(edited, Ok(Some(_)))));
    }
    out
}

#[test]
fn a_restraint_is_posted_live_or_refused_whatever_the_text_leaves_open() {
    for m in restraints() {
        for (text, written, edited) in outcomes(&m) {
            eprintln!("{m:?}\t{text:?}\twrite {written}\tedit {edited}");
        }
    }
}

#[test]
fn a_restraint_after_an_unclosed_fence_is_refused() {
    // A marker after the text would be code to the text's end; one on the
    // first line stands before the text and reads. (In an open <pre> block
    // a marker is hidden HTML, and reads.)
    for m in restraints() {
        let leads = place(&m) == Place::Lead;
        for (text, written, edited) in outcomes(&m) {
            if text.starts_with("Said:\n```") || text.starts_with("~~~") {
                assert_eq!(written, leads, "{m:?} after {text:?}");
                assert_eq!(edited, leads, "{m:?} after {text:?}");
            }
        }
    }
}

fn unsupported() -> Outcome {
    Outcome::Refused(Refusal::Unsupported)
}

/// A text to replace found once, but across a comment the reader holds as
/// a marker (unknown here), is refused: replacing it there would rewrite
/// the marker's bytes. The same edit with the marker on its own line away
/// from the text is made.
#[test]
fn a_text_replaced_across_a_markers_bytes_is_refused() {
    // A comment of ours with a word no row has, from the rows' wrapper.
    let w = super::super::marker_text::wrap().unwrap();
    let unknown = |words: &str| format!("{}{}zzz {words}{}", w.open, w.ours, w.close);
    let across = format!("a\n{}\nb", unknown("a\nb "));
    let back = read(&across, None);
    assert_eq!(
        (back.text.as_str(), back.markers),
        ("a\nb", vec![Marker::Unknown])
    );
    assert_eq!(
        edit(&across, Some("a\n b"), &MarkerEdit::default(), None),
        Err(unsupported())
    );
    let away = format!("a\nb\n\n{}", unknown("c "));
    assert_eq!(
        edit(&away, Some("a\n b"), &MarkerEdit::default(), None),
        Ok(Some(format!("a\n b\n\n{}", unknown("c "))))
    );
}

/// The same across a marker that reads: a last attempt's note holds the
/// text the reader leaves around the block.
#[test]
fn a_text_replaced_across_a_readable_markers_bytes_is_refused() {
    let mut last = LastAttemptMarker::new(Sha256::new("b".repeat(64)).unwrap());
    last.note = "a\nb".to_owned();
    let m = Marker::LastAttempt(last);
    let body = format!("a\n{}\nb", render(&m).unwrap());
    let back = read(&body, Some(no(7)));
    assert_eq!((back.text.as_str(), back.markers), ("a\nb", vec![m]));
    assert_eq!(
        edit(&body, Some("a\n b"), &MarkerEdit::default(), Some(no(7))),
        Err(unsupported())
    );
}

/// Beside a marker that does not read, a set and a drop change only their
/// own markers, in place, and the unreadable one stays byte for byte.
#[test]
fn a_set_and_a_drop_beside_an_unreadable_marker_are_made_in_place() {
    let bad = marker_row_of(&MarkerKind::Question).unwrap().open;
    let cleared = render(&Marker::HoldCleared).unwrap();
    let blocked = Marker::Blocked {
        by: vec![Ref::Here(TicketKey::Number(NonZeroU64::new(3).unwrap()))],
    };
    let by = render(&blocked).unwrap();
    let was = format!("Words.\n\n{bad}\n{cleared}");
    let both = MarkerEdit {
        set: vec![blocked.clone()],
        drop: vec![(MarkerKind::HoldCleared, None)],
    };
    assert_eq!(
        edit(&was, None, &both, Some(no(7))),
        Ok(Some(format!("Words.\n\n{bad}\n{by}")))
    );
    let set = MarkerEdit {
        set: vec![blocked],
        ..Default::default()
    };
    assert_eq!(
        edit(&was, Some("New."), &set, Some(no(7))),
        Ok(Some(format!("New.\n\n{bad}\n{cleared}\n{by}")))
    );
}

/// A marker taken out of a CRLF body takes its own line end with it and
/// leaves every other CR where it was.
#[test]
fn a_drop_from_a_crlf_body_keeps_its_line_ends() {
    let cleared = render(&Marker::HoldCleared).unwrap();
    let drop = MarkerEdit {
        drop: vec![(MarkerKind::HoldCleared, None)],
        ..Default::default()
    };
    let dropped = |body: String| edit(&body, None, &drop, Some(no(7)));
    assert_eq!(
        dropped(format!("Words.\r\n\r\n{cleared}\r\nMore.\r\n")),
        Ok(Some("Words.\r\n\r\nMore.\r\n".to_owned()))
    );
    assert_eq!(
        dropped(format!("Words.\r\n\r\n{cleared}")),
        Ok(Some("Words.\r\n".to_owned()))
    );
    assert_eq!(
        dropped(format!("Words. {cleared} more\r\nnext")),
        Ok(Some("Words. more\r\nnext".to_owned()))
    );
}

/// Tehas's Decided 116 (tehas#3114), one rule in both repositories: a
/// wrapper with no close runs to its line's end, and a text replaced over
/// it is refused. A bare marker's words are text, so the cut is no
/// wrapper's; the edit's other rules still hold: a new text that keeps
/// the words is ours (`foreign_text`, `Invalid`), and one that drops them
/// loses a marker the body held (read back, `Unsupported`).
#[test]
fn an_unclosed_wrapper_counts_and_a_bare_markers_words_do_not() {
    let w = super::super::marker_text::wrap().unwrap();
    let open = format!("a {}{}zzz b\nc", w.open, w.ours);
    assert_eq!(read(&open, None).markers, [Marker::Unknown]);
    assert_eq!(
        edit(&open, Some("other"), &MarkerEdit::default(), None),
        Err(unsupported())
    );
    let row = marker_row_of(&MarkerKind::Question).unwrap();
    let words = render(&super::marker_text::question(7)).unwrap();
    let bare = words
        .strip_prefix(&row.open[..row.open.find(row.word).unwrap()])
        .and_then(|b| b.strip_suffix(w.close))
        .unwrap();
    let was = format!("Please {bare}");
    let before = read(&was, Some(no(7)));
    assert!(matches!(before.markers.as_slice(), [Marker::Bare { .. }]));
    let none = MarkerEdit::default();
    let now = format!("Now please {bare}");
    assert_eq!(
        edit(&was, Some(&now), &none, Some(no(7))),
        Err(tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid))
    );
    assert_eq!(
        edit(&was, Some("Now."), &none, Some(no(7))),
        Err(unsupported())
    );
}

/// Decided 116's second case: another item's wrapper in this item's body is
/// text, as a marker reads only for its own item and restrains nothing
/// here; a text replaced over it is made. A new text that holds one is
/// still refused by `foreign_text` (`Invalid`), as every text a caller
/// gives that holds our wrapper is: the rule is the cut's, not the text's.
#[test]
fn a_text_replaced_over_another_items_wrapper_is_made() {
    let eight = render(&super::marker_text::question(8)).unwrap();
    let was = format!("See {eight} there.");
    let before = read(&was, Some(no(7)));
    assert!(before.markers.is_empty(), "{before:?}");
    let none = MarkerEdit::default();
    assert_eq!(
        edit(&was, Some("Now here."), &none, Some(no(7))),
        Ok(Some("Now here.".to_owned()))
    );
    let kept = format!("Now see {eight} here.");
    assert_eq!(
        edit(&was, Some(&kept), &none, Some(no(7))),
        Err(tehas_ports::Outcome::Refused(tehas_ports::Refusal::Invalid))
    );
}

/// tehas's own cases of Decided 116 (tehas#3114's
/// `an_edit_whose_text_cut_overlaps_a_marker_is_refused`), the same
/// bodies built from the wrapper's parts: where a marker splits the text,
/// the text found once in the body may stand inside the marker, and the
/// cut is refused.
#[test]
fn tehas_bodies_whose_text_cut_overlaps_a_marker_are_refused() {
    let w = super::super::marker_text::wrap().unwrap();
    let none = MarkerEdit::default();
    let unknown = format!("a\n{}{}zzz a\nb{}\nb", w.open, w.ours, w.close);
    assert_eq!(read(&unknown, Some(no(7))).text, "a\nb");
    assert_eq!(read(&unknown, Some(no(7))).markers, [Marker::Unknown]);
    assert_eq!(
        edit(&unknown, Some("a\n b"), &none, Some(no(7))),
        Err(unsupported())
    );

    let marker = format!("{}{}zzz c\nd{}", w.open, w.ours, w.close);
    let apart = format!("a\nb\n\n{marker}");
    assert_eq!(read(&apart, Some(no(7))).markers, [Marker::Unknown]);
    assert_eq!(
        edit(&apart, Some("a\n b"), &none, Some(no(7))),
        Ok(Some(format!("a\n b\n\n{marker}")))
    );

    let mut last = LastAttemptMarker::new(Sha256::new("a".repeat(64)).unwrap());
    last.note = "xa\nby".to_owned();
    let last = Marker::LastAttempt(last);
    let block = format!("a\n{}\nb", render(&last).unwrap());
    assert_eq!(read(&block, Some(no(7))).text, "a\nb");
    assert_eq!(read(&block, Some(no(7))).markers, [last]);
    assert_eq!(
        edit(&block, Some("a\n b"), &none, Some(no(7))),
        Err(unsupported())
    );
}
