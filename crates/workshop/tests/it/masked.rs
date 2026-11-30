//! The workshop's exits that mask what looks secret, each given redact's
//! whole corpus: an issue filed from a debug output (its title and body)
//! and a factory's console as a page shows it. Every sample is hidden and
//! every plain line stays, so a shape added to the corpus is tested here
//! with no new test.

use redact::{HIDDEN, plain_lines, secret_samples};
use workshop::console;
use workshop::report::{self, Report};

fn report_of(text: &str) -> Report {
    Report {
        title: text.to_owned(),
        expected: text.to_owned(),
        instead: text.to_owned(),
        output: text.to_owned(),
    }
}

#[test]
fn a_filed_report_hides_every_sample() {
    for s in secret_samples() {
        let r = report_of(&s.text);
        let title = report::title(&r);
        let body = report::body(&r);
        for (part, text) in [("title", &title), ("body", &body)] {
            assert!(
                !text.contains(&s.value),
                "{:?} in the {part}: {text}",
                s.shape
            );
            assert!(text.contains(HIDDEN), "{:?} in the {part}: {text}", s.shape);
        }
    }
}

#[test]
fn a_filed_report_keeps_every_plain_line() {
    for line in plain_lines() {
        let r = report_of(&line);
        assert_eq!(report::title(&r), line);
        assert_eq!(
            report::body(&r),
            format!(
                "## What did you expect to happen?\n\n{line}\n\n\
                 ## What happened instead?\n\n{line}\n\n\
                 ## Debug output\n\n```\n{line}\n```\n"
            )
        );
    }
}

#[test]
fn a_console_hides_every_sample() {
    for s in secret_samples() {
        let text = format!("step one\n{}\nstep two\n", s.text);
        let shown = console::clean(&text);
        assert!(!shown.contains(&s.value), "{:?}: {shown}", s.shape);
        assert!(shown.contains(HIDDEN), "{:?}: {shown}", s.shape);
        assert!(shown.starts_with("step one\n"), "{shown}");
        assert!(shown.ends_with("\nstep two\n"), "{shown}");
    }
}

#[test]
fn a_console_keeps_every_plain_line() {
    for line in plain_lines() {
        assert_eq!(console::clean(&line), line);
    }
    let all = plain_lines().join("\n");
    assert_eq!(console::clean(&all), all);
}
