//! The readers of src/attach.rs on real files of each kind (fixtures in
//! tests/fixtures/attach, made by hand so each holds known text).

use workshop::attach::{Format, format_of, read_document};

fn read(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/attach/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).unwrap();
    let format = format_of(name).unwrap();
    read_document(format, &bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn word_reads_its_paragraphs_tabs_and_breaks_but_not_fields() {
    assert_eq!(
        read("note.docx"),
        "Login fails on Safari & Firefox\nStep\tone\ntwo"
    );
}

#[test]
fn slides_read_in_their_numbers_order() {
    assert_eq!(
        read("deck.pptx"),
        "## Slide 1\nRoadmap\n\n## Slide 2\nSecond\n\n## Slide 10\nLast"
    );
}

#[test]
fn open_document_reads_headings_spaces_and_breaks() {
    assert_eq!(read("spec.odt"), "Spec\nFirst line\nsecond span");
}

#[test]
fn a_spreadsheet_reads_as_tab_separated_rows_under_its_sheet() {
    assert_eq!(
        read("data.xlsx"),
        "## Sheet: Costs\nItem\tCost\nRunner\t42.5"
    );
}

#[test]
fn a_pdf_reads_its_text() {
    assert_eq!(read("report.pdf"), "Crash report for ticket 1235");
}

#[test]
fn a_zip_that_unpacks_past_the_limit_is_refused() {
    // One part that says it unpacks to 100 MiB of zeros.
    let mut bytes = std::fs::read(format!(
        "{}/tests/fixtures/attach/note.docx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    // The central directory's uncompressed size of the first entry, made huge.
    let cd = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    bytes[cd + 24..cd + 28].copy_from_slice(&(100u32 << 20).to_le_bytes());
    assert_eq!(
        read_document(Format::Word, &bytes).unwrap_err(),
        "unpacks to too much"
    );
}
