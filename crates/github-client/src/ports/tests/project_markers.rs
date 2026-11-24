//! Industry's own 1.0 markers read by the adapter's reader as the ports'
//! `Marker::Project`: the hold, with the same 1.0 samples and expectations
//! as `legacy`'s tests (crates/github-client/tests/it/legacy.rs), which
//! pin what a running 1.0.x install wrote; om's fingerprint; and the
//! millwright's own question. Marker words come from the reader's names
//! and slice 1's rows, never written by hand.

use tehas_ports::{Act, Mark, MarkName, Marker, MarkerKey, MarkerKind};

use super::super::marker_text::{ASKED, HOLD, OM, project_line, read};

/// om's word in the text 1.0 wrote.
const OM_WORD: &str = "tehas-om";
use super::super::words::{mark_name, marker_row_of};

/// The comment's opening, as the table writes it.
fn open() -> &'static str {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    &row.open[..row.open.find(row.word).unwrap()]
}

fn hold() -> MarkName {
    MarkName::new(HOLD).unwrap()
}

fn held(fields: &[(&str, &str)]) -> Marker {
    Marker::Project {
        name: hold(),
        key: None,
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

fn unreadable(name: &str) -> Marker {
    Marker::Unreadable {
        kind: MarkerKind::Project(MarkName::new(name).unwrap()),
    }
}

/// legacy's `a_one_zero_hold_comment_reads_as_a_project_marker`, through
/// the reader: the same samples, the same markers.
#[test]
fn a_one_zero_hold_comment_reads_as_a_project_marker() {
    let o = open();
    let ready = mark_name(&Mark::Act(Act::Approve));
    let text = format!(
        "{o}{HOLD} by=janit waited_on=1,2 -->\nHeld by janit: later It waited on #1 and #2.\n\nAdd `{ready}` again to release it."
    );
    let want = held(&[("by", "janit"), ("waited_on", "1,2")]);
    let r = read(&text, None);
    assert_eq!(r.markers, std::slice::from_ref(&want));
    assert!(r.text.starts_with("Held by janit: later"), "{}", r.text);
    let (m, rest) = project_line(&text, &hold()).unwrap();
    assert_eq!(m, want);
    assert!(rest.starts_with("Held by janit: later"));
    // The same comment as GitHub's web editor keeps it, with CRLF endings.
    let crlf = format!("{o}{HOLD} by=janit waited_on=1,2 -->\r\nHeld by janit: later\r\n");
    let r = read(&crlf, None);
    assert_eq!(r.markers, [want]);
    assert!(r.text.starts_with("Held by janit: later"), "{}", r.text);
    for text in [
        format!("\n{o}{HOLD} by=janit -->\nHeld by janit: later"),
        format!("> {o}{HOLD} by=janit -->\n> Held by janit: later"),
        format!("{o}{HOLD} by=janit"),
        format!("{o}{HOLD} by janit -->"),
    ] {
        assert_eq!(read(&text, None).markers, [unreadable(HOLD)], "{text:?}");
    }
    for text in [
        "Held by janit: later".to_owned(),
        String::new(),
        format!("We talked about `{o}{HOLD} by=janit -->` here."),
        format!("first\n{o}{HOLD} by=janit -->\nHeld by janit: later"),
    ] {
        assert!(read(&text, None).markers.is_empty(), "{text:?}");
    }
}

/// legacy's `a_project_marker_writes_as_it_reads`, its written text read
/// by the reader.
#[test]
fn a_hold_as_one_zero_wrote_it_reads_back() {
    let text = format!(
        "{}{HOLD} by=janit waited_on=4 -->\nHeld by janit: later",
        open()
    );
    let r = read(&text, None);
    assert_eq!(r.markers, [held(&[("by", "janit"), ("waited_on", "4")])]);
    assert_eq!(r.text, "Held by janit: later");
}

#[test]
fn a_hold_stands_beside_tehas_markers_in_order() {
    let row = marker_row_of(&MarkerKind::HoldCleared).unwrap();
    let text = format!("{}{HOLD} by=janit -->\nHeld.\n\n{}", open(), row.open);
    let r = read(&text, None);
    assert_eq!(r.markers, [held(&[("by", "janit")]), Marker::HoldCleared]);
    assert_eq!(r.text, "Held.");
}

const PRINT: &str = "0123456789abcdef";

fn fingerprint() -> Marker {
    Marker::Project {
        name: MarkName::new(OM).unwrap(),
        key: Some(MarkerKey::new(format!("fingerprint={PRINT}")).unwrap()),
        fields: vec![("fingerprint".to_owned(), PRINT.to_owned())],
    }
}

/// om's body as industry 1.0 files it: its head line, the text, and the
/// marker last.
#[test]
fn oms_fingerprint_reads_as_a_project_marker_found_by_it() {
    let body = format!(
        "Filed by om.\n\nThe finding.\n\n{}{OM_WORD} fingerprint={PRINT} -->\n",
        open()
    );
    let r = read(&body, None);
    assert_eq!(r.markers, [fingerprint()]);
    assert_eq!(r.text, "Filed by om.\n\nThe finding.");
}

#[test]
fn oms_fingerprint_that_does_not_read_is_unreadable_and_a_quoted_one_text() {
    let o = open();
    for bad in [
        format!("{o}{OM_WORD} fingerprint=0123 -->"),
        format!("{o}{OM_WORD} fingerprint=0123456789ABCDEF -->"),
        format!("{o}{OM_WORD} fingerprint={PRINT} extra=1 -->"),
        format!("{o}{OM_WORD} fingerprint={PRINT}"),
    ] {
        assert_eq!(read(&bad, None).markers, [unreadable(OM)], "{bad}");
    }
    let quoted = format!("> {o}{OM_WORD} fingerprint={PRINT} -->");
    assert!(read(&quoted, None).markers.is_empty());
    let code = format!("`{o}{OM_WORD} fingerprint={PRINT} -->`");
    assert!(read(&code, None).markers.is_empty());
}

#[test]
fn the_millwrights_own_question_reads_as_a_project_marker_found_by_its_key() {
    let row = marker_row_of(&MarkerKind::Millwright).unwrap();
    let text = format!(
        "Reply in a comment.\n{}{} asked=no-park -->",
        open(),
        row.word
    );
    let r = read(&text, Some(tehas_ports::BlueprintNo::new(7).unwrap()));
    assert_eq!(
        r.markers,
        [Marker::Project {
            name: MarkName::new(ASKED).unwrap(),
            key: Some(MarkerKey::new("asked=no-park").unwrap()),
            fields: vec![("asked".to_owned(), "no-park".to_owned())],
        }]
    );
    assert_eq!(r.text, "Reply in a comment.");
    // A field beside it is no question of the millwright's: its row reads
    // it, and it does not read.
    let both = format!("{}{} issue=7 asked=no-park -->", open(), row.word);
    assert_eq!(
        read(&both, Some(tehas_ports::BlueprintNo::new(7).unwrap())).markers,
        [Marker::Unreadable {
            kind: MarkerKind::Millwright
        }]
    );
    let quoted = format!("> {}{} asked=no-park -->", open(), row.word);
    assert!(read(&quoted, None).markers.is_empty());
}

#[test]
fn a_millwright_question_whose_key_is_no_marker_key_reads_by_the_millwright_row() {
    let row = marker_row_of(&MarkerKind::Millwright).unwrap();
    let millwright = Marker::Unreadable {
        kind: MarkerKind::Millwright,
    };
    for key in ["<b>x</b>", "=x"] {
        let text = format!("{}{} asked={key} -->", open(), row.word);
        assert_eq!(
            read(&text, None).markers,
            std::slice::from_ref(&millwright),
            "{key}"
        );
    }
    // The fixed key 1.0 wrote (millwright's check.rs) reads.
    let text = format!("{}{} asked=no-park -->", open(), row.word);
    assert!(matches!(
        read(&text, None).markers.as_slice(),
        [Marker::Project { key: Some(k), .. }] if k.as_str() == "asked=no-park"
    ));
}

/// The typed names are the queue's, the one owner; the 1.0 text stays as
/// 1.0 wrote it.
#[test]
fn industrys_marker_names_are_the_queues() {
    assert_eq!(HOLD, queue::ticket::HOLD);
    assert_eq!(ASKED, "industry:asked");
    assert_eq!(OM, "industry:om");
    for name in [HOLD, ASKED, OM] {
        assert!(MarkName::new(name).is_ok(), "{name}");
    }
}
