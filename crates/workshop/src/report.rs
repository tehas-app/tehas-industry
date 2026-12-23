//! A debug output filed as an issue, as the person (tehas-obeya#34): the
//! issue's text, laid out and masked here, and what a filing may hold. The
//! write is the route's (`POST /annex/obeya/f/<factory>/report`).

/// The one repository a debug output is filed in: Obeya's, as the annex
/// registry names it (#2527 A2). A fork changes it there.
pub const REPO: &str = settings::view::annex::OBEYA.repo;
/// The most characters of a title.
pub const TITLE_MAX: usize = 200;
/// The most characters of each of the person's two answers.
pub const SAID_MAX: usize = 4000;
/// The most bytes of the debug output sent.
pub const OUTPUT_MAX: usize = 2 * 1024 * 1024;
/// The most characters GitHub takes in an issue's body.
pub const BODY_MAX: usize = 65_536;
/// What a filing says on a workshop whose settings set up no Obeya annex,
/// and so give it no site of [`REPO`]: nothing is filed there.
pub const NO_OBEYA: &str = "Debug reports cannot be filed on this host: no Obeya is set up here.";
/// What a filing that cannot be made says.
pub fn cannot_file() -> String {
    format!("Your account cannot open issues in {REPO}.")
}
/// What a filing says that may have been made though no answer said so: it
/// was lost, did not read, or was a failure of the site's own. Nothing is
/// kept of it, so a second press files the report twice. The person looks
/// first, not the workshop: its look for a lost filing
/// (`ticket_acts::found`) reads as the App, which has no part in a report,
/// and nothing in a report tells it from another of the same title.
pub fn maybe_filed() -> String {
    format!(
        "The issue may have been filed, but no clear answer came back. \
         Look for it in {REPO} before you file it again."
    )
}

/// What a person asked to file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub title: String,
    pub expected: String,
    pub instead: String,
    pub output: String,
}

/// The filing in `v`, checked, or the sentence that says what is wrong.
pub fn report_of(v: &serde_json::Value) -> Result<Report, &'static str> {
    let text = |k: &str| v[k].as_str().map(str::trim).unwrap_or("");
    let chars = |s: &str| s.chars().count();
    let title = text("title");
    if title.is_empty() || chars(title) > TITLE_MAX || title.contains('\n') {
        return Err("The title must be one line of 1 to 200 characters.");
    }
    let expected = text("expected");
    if expected.is_empty() || chars(expected) > SAID_MAX {
        return Err("Say what you expected, in at most 4000 characters.");
    }
    let instead = text("instead");
    if chars(instead) > SAID_MAX {
        return Err("Say what happened instead in at most 4000 characters.");
    }
    if !v["instead"].is_null() && !v["instead"].is_string() {
        return Err("Say what happened instead in words.");
    }
    let output = v["body"].as_str().ok_or("The debug output is missing.")?;
    if output.len() > OUTPUT_MAX {
        return Err("The debug output is longer than 2 MiB.");
    }
    Ok(Report {
        title: title.to_owned(),
        expected: expected.to_owned(),
        instead: instead.to_owned(),
        output: output.to_owned(),
    })
}

/// A fence of backticks longer than any run of them in `text`, and at least
/// three.
fn fence(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

/// The newest lines of `text` that fit in `max` characters, whole lines
/// only, and how many lines were left out.
fn newest_lines(text: &str, max: usize) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let mut kept = 0;
    let mut size = 0;
    for l in lines.iter().rev() {
        let n = l.chars().count() + 1;
        if size + n > max {
            break;
        }
        size += n;
        kept += 1;
    }
    let from = lines.len() - kept;
    (lines[from..].join("\n"), from)
}

/// The issue's title, masked.
pub fn title(r: &Report) -> String {
    redact::mask(&r.title)
}

/// The issue's body: what the person expected, what happened instead (left
/// out when they said nothing), then the debug output in a fenced block.
/// Every part is masked again here, whatever the page did. Over GitHub's
/// limit, the output goes in a details block with its newest lines and a
/// note of what was left out.
pub fn body(r: &Report) -> String {
    let mut head = format!(
        "## What did you expect to happen?\n\n{}\n\n",
        redact::mask(&r.expected)
    );
    if !r.instead.is_empty() {
        head.push_str(&format!(
            "## What happened instead?\n\n{}\n\n",
            redact::mask(&r.instead)
        ));
    }
    head.push_str("## Debug output\n\n");
    let output = redact::mask(&r.output);
    let output = output.trim_end_matches('\n');
    let f = fence(output);
    let whole = format!("{head}{f}\n{output}\n{f}\n");
    if whole.chars().count() <= BODY_MAX {
        return whole;
    }
    // The fence is that of the whole output, so it stays longer than any
    // run of backticks in what is kept.
    let open = "<details>\n<summary>Debug output, its newest lines</summary>\n\n";
    let close = "</details>\n";
    // Room for the note's numbers and the fences, with some to spare.
    let frame = head.chars().count() + open.len() + close.len() + 2 * f.len() + 200;
    let (kept, left_out) = newest_lines(output, BODY_MAX.saturating_sub(frame));
    format!(
        "{head}{open}The output was longer than an issue takes: its first {left_out} lines are left out.\n\n{f}\n{kept}\n{f}\n\n{close}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(output: &str) -> Report {
        Report {
            title: "It stopped".into(),
            expected: "It goes on".into(),
            instead: String::new(),
            output: output.into(),
        }
    }

    #[test]
    fn the_body_is_laid_out_with_its_sections() {
        let mut r = report("line one\nline two\n");
        assert_eq!(
            body(&r),
            "## What did you expect to happen?\n\nIt goes on\n\n\
             ## Debug output\n\n```\nline one\nline two\n```\n"
        );
        r.instead = "It stopped".into();
        assert_eq!(
            body(&r),
            "## What did you expect to happen?\n\nIt goes on\n\n\
             ## What happened instead?\n\nIt stopped\n\n\
             ## Debug output\n\n```\nline one\nline two\n```\n"
        );
    }

    #[test]
    fn the_fence_is_longer_than_the_backticks_inside() {
        let b = body(&report("a ```` b"));
        assert!(b.contains("\n`````\na ```` b\n`````\n"), "{b}");
    }

    #[test]
    fn a_long_output_keeps_its_newest_lines_in_details() {
        let lines: Vec<String> = (0..20_000).map(|i| format!("line {i}")).collect();
        let b = body(&report(&lines.join("\n")));
        assert!(b.chars().count() <= BODY_MAX, "{}", b.chars().count());
        assert!(b.contains("<details>") && b.ends_with("</details>\n"));
        assert!(b.contains("line 19999\n```"));
        assert!(!b.contains("\nline 0\n"));
        assert!(b.contains("lines are left out"));
    }

    #[test]
    fn a_filing_is_checked() {
        let ok = json!({"title": " T ", "expected": "E", "body": "B"});
        assert_eq!(
            report_of(&ok),
            Ok(Report {
                title: "T".into(),
                expected: "E".into(),
                instead: String::new(),
                output: "B".into()
            })
        );
        for bad in [
            json!({"expected": "E", "body": "B"}),
            json!({"title": "x".repeat(201), "expected": "E", "body": "B"}),
            json!({"title": "T", "body": "B"}),
            json!({"title": "T", "expected": "x".repeat(4001), "body": "B"}),
            json!({"title": "T", "expected": "E", "instead": "x".repeat(4001), "body": "B"}),
            json!({"title": "T", "expected": "E"}),
            json!({"title": "T", "expected": "E", "body": "x".repeat(OUTPUT_MAX + 1)}),
        ] {
            assert!(report_of(&bad).is_err(), "{bad}");
        }
    }
}
