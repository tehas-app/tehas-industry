//! An App's installation token (`ghs_`) in its two forms: 36 letters and
//! digits, and since October 2026 the App's id and a JWT, with two dots.
//! Either goes whole, wherever it stands, and the text around it stays.

use redact::{HIDDEN, Shape, find, holds_secret, host_prefixes, inside_words, mask};

const APP: &str = "ghs_";

/// The three parts of a made-up token in the newer form. The middle part is
/// letters alone, so no test leans on a digit in it.
fn parts() -> [String; 3] {
    [
        format!("{APP}1234567_eyJ{}", "0eXAiOiJKV1QiLCJhbGciOiJSUzI1NiJ9"),
        format!("eyJ{}", "MadeUpClaims".repeat(10)),
        "Made_Up-5ignature".repeat(20),
    ]
}

fn newer() -> String {
    parts().join(".")
}

fn older() -> String {
    format!("{APP}{}", "MadeUp0Tok3n".repeat(3))
}

#[test]
fn it_goes_whole_wherever_it_stands() {
    for token in [newer(), older()] {
        for around in [
            "{}",
            "pushed with {} to main",
            "pushed with {}",
            "pushed with {}.",
            "it was {}, then another",
            "was it {}? yes: {}!",
            "it was {}. The next sentence stays.",
            "it was {}... and more",
            "\"{}\" '{}' `{}`",
            "({}) [{}] <{}> {{}}",
            r#"{"said":"{}","n":1}"#,
            r#"{"said":"see {}\nnext"}"#,
            "{} {}",
            "{},{};{}|{}",
            "a={}&b=2",
            "git clone https://{}@example.org/o/r",
            "https://example.org/{}/file",
            "first\n{}\nlast",
        ] {
            let text = around.replace("{}", &token);
            assert_eq!(mask(&text), around.replace("{}", HIDDEN), "{around}");
            assert_eq!(holds_secret(&text), Some(Shape::HostToken), "{around}");
        }
    }
}

#[test]
fn its_span_is_the_token_and_no_more() {
    let token = newer();
    let text = format!("with {token}.");
    let whole = 5..5 + token.len();
    assert_eq!(find(&text), [(Shape::HostToken, whole.clone())]);
    assert_eq!(inside_words(&text), [(Shape::HostToken, whole)]);
}

/// Cut off by a length limit anywhere after the least length, with the mark
/// of a cut after it or none: what is left of it goes whole.
#[test]
fn a_cut_one_goes_whole() {
    let token = newer();
    for len in APP.len() + 16..token.len() {
        let left = &token[..len];
        for end in ["", " (cut)", "\u{2026}", "\n"] {
            let masked = mask(&format!("with {left}{end}"));
            // A cut just after a dot leaves that dot, which says nothing.
            let dot = if left.ends_with('.') { "." } else { "" };
            assert_eq!(masked, format!("with {HIDDEN}{dot}{end}"), "{len}");
        }
    }
}

/// Split by a line end, the piece that shows the prefix goes whole. The
/// piece on the next line has nothing that tells it from any other word:
/// the known limit of a secret cut in two.
#[test]
fn split_by_a_line_end_the_piece_with_the_prefix_goes() {
    let [head, claims, signature] = parts();
    let (one, two) = signature.split_at(40);
    let text = format!("{head}.{claims}.{one}\n{two}");
    assert_eq!(mask(&text), format!("{HIDDEN}\n{two}"));
    let text = format!("{head}.{claims}.\n{signature}");
    assert_eq!(mask(&text), format!("{HIDDEN}.\n{signature}"));
}

/// The older form holds no dot, so a dot ends it. After the newer form a
/// dot with a word glued to it cannot be told from the token's own.
#[test]
fn a_dot_ends_the_older_form() {
    let token = older();
    for after in [".txt", ".tar.gz", ".The next sentence", ".example.com"] {
        assert_eq!(mask(&format!("{token}{after}")), format!("{HIDDEN}{after}"));
    }
    assert_eq!(mask(&format!("{}.txt", newer())), HIDDEN);
}

/// A JWT's common head is 36 letters and digits too, as many as the older
/// form has: `eyJ` in it says that its dots are the token's.
#[test]
fn a_jwt_head_of_the_older_length_is_not_the_older_form() {
    let head = format!("eyJ{}", "hbGciOiJSUzI1NiIsInR5cCI6IkpXVCJ9");
    assert_eq!(head.len(), 36);
    assert_eq!(mask(&format!("{APP}{head}.eyJtYWRl.c2ln")), HIDDEN);
}

/// The code host's own pattern counts the dots: 36 or more of letters, digits,
/// `.`, `-` and `_` are a token though the first dot comes early.
#[test]
fn all_that_the_host_s_pattern_takes_is_taken() {
    let long = format!("{APP}1.{}", "Ab1-".repeat(9));
    assert_eq!(mask(&long[..APP.len() + 36]), HIDDEN);
    let short = &long[..APP.len() + 35];
    assert_eq!(mask(short), short);
}

/// The gate's rule inside a word reaches as far: the span is the token's.
#[test]
fn inside_a_word_the_gate_s_span_is_the_whole_token() {
    let token = newer();
    let text = format!("NOTE=abc_{token}. y");
    let start = text.find(APP).unwrap();
    assert_eq!(
        inside_words(&text),
        [(Shape::HostToken, start..start + token.len())]
    );
}

/// The host's other tokens kept their form: a dot ends each of them.
#[test]
fn the_other_prefixes_take_no_dot() {
    assert!(host_prefixes().any(|p| p == APP));
    for prefix in host_prefixes().filter(|p| *p != APP) {
        let token = format!("{prefix}{}", "MadeUp0Tok3n_".repeat(4));
        let text = format!("{token}.example.com and {token}.txt");
        let want = format!("{HIDDEN}.example.com and {HIDDEN}.txt");
        assert_eq!(mask(&text), want, "{prefix}");
    }
}
