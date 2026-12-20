//! What stands right behind a written escape, as raw JSON, a debug line, an
//! address or a terminal's colours have one, starts a word: a token there is
//! hidden whole, and the escape stays as it was.

use redact::{GITHUB_PREFIXES, HIDDEN, find, holds_secret, mask};

/// Escapes, each whole. The last letter or digit of most would else count as
/// the first of the word after it.
const ESCAPES: &[&str] = &[
    r"\n",
    r"\r",
    r"\t",
    r"\b",
    r"\f",
    r"\0",
    r#"\""#,
    r"\'",
    r"\/",
    r"\\",
    r"\\n",
    r"\r\n",
    r"\u000a",
    r"\u003D",
    r"\u{a}",
    r"\u{1F600}",
    r"\x0a",
    r"\x3D",
    "%3D",
    "%0a",
    "%20%22",
    "\u{1b}[m",
    "\u{1b}[32m",
    "\u{1b}[1;32m",
    "\u{1b}[38:5:1m",
    "\u{1b}[?25h",
    "\u{1b}[2K",
    "\u{1b}[>4;2m",
    "\u{1b}[0 q",
    // A hyphen or a dot among the marks is a word's character too.
    "\u{1b}[-1m",
    "\u{1b}[0;-1m",
    "\u{1b}[-m",
    "\u{1b}[1.5m",
    r"\u001b[3-4m",
    r"\x1b[-.-1m",
    // Here `%` is a mark, and no address's escape with what follows it.
    "\u{1b}[%A",
    r"\x1b[0m",
    r"\x1B[1;31m",
    r"\u001b[32m",
    r"\u001B[0;32m",
    r"\\u001b[32m",
    r"\u{1b}[32m",
    r"\033[1;32m",
    r"\e[32m",
];

/// A made-up token of every known shape, a JWT and a private key.
fn secrets() -> Vec<String> {
    let mut out: Vec<String> = GITHUB_PREFIXES
        .into_iter()
        .map(|p| format!("{p}{}", "MadeUp0Tok3n".repeat(3)))
        .collect();
    let head = "0eXAiOiJKV1QiLCJhbGciOiJSUzI1NiJ9";
    let jwt = format!(
        "eyJ{head}.eyJ{}.{}",
        "pc3MiOiJtYWRlLXVwIn0",
        "Made_Up-5ign".repeat(4)
    );
    out.push(format!("ghs_1234567_{jwt}"));
    out.push(jwt);
    out.push(format!("glpat-{}", "fakeGL4b".repeat(3)));
    out.push(format!("xoxb-{}", "1234-made-up"));
    out.push(format!("xoxp-{}", "98765-not-real"));
    out.push(format!("sk-{}", "madeupkey".repeat(4)));
    out.push(format!("AKIA{}", "MADEUP0EXAMPLE00"));
    let body = "TWFkZVVwS2V5Qm9keU5vdEFSZWFsS2V5".repeat(2);
    out.push(format!(
        r"-----BEGIN {0}-----\n{body}\n-----END {0}-----",
        "PRIVATE KEY"
    ));
    out
}

#[test]
fn a_secret_behind_any_escape_goes_whole_and_the_escape_stays() {
    for escape in ESCAPES {
        for secret in secrets() {
            for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                let text = format!("{before}{escape}{secret}{after}");
                let want = format!("{before}{escape}{HIDDEN}{after}");
                assert_eq!(mask(&text), want, "{text:?}");
                assert!(holds_secret(&text).is_some(), "{text:?}");
            }
        }
    }
}

#[test]
fn each_token_of_a_list_in_raw_json_goes() {
    let secrets = secrets();
    for escape in [r"\n", "%0A", r"\u001b[0m"] {
        let hidden = vec![HIDDEN; secrets.len()];
        assert_eq!(mask(&secrets.join(escape)), hidden.join(escape));
    }
}

/// Only a whole escape ends where a word starts. A prefix behind other
/// letters is inside a word, as it was: the mask leaves it, so that a long
/// hyphenated word a person reads keeps its end.
#[test]
fn what_is_no_whole_escape_starts_no_word() {
    let tail = "a-long-word-a-person-reads";
    for before in [
        "n",
        "the",
        r"\q",
        r"\new-",
        r"\nthe",
        r"\u00",
        r"\u00zz",
        r"\x1",
        r"\xzz",
        "%3",
        "%n",
        "%3Dthe",
        "3D",
        "[32m",
        r"\u001b32m",
        r"\x1b[32",
        "[-1m",
        r"\x1b-1m",
        r"\x1b[-1_",
    ] {
        let text = format!("{before}sk-{tail}");
        assert_eq!(mask(&text), text);
    }
}

#[test]
fn plain_words_behind_an_escape_stay() {
    for text in [
        r"C:\new\ghp and C:\nghp_short",
        r"C:\temp\task-runner-of-the-whole-team",
        r"\risk-free-words-that-go-on-and-on",
        r"one\nsk-ecdsa-sha2-nistp256@openssh.com AAAAmadeup",
        r"a\neyJabcdefgh.example.com now",
        "100%nghp_short and 5%3Dsk-short",
    ] {
        assert_eq!(find(text), [], "{text}");
        assert_eq!(mask(text), text);
    }
}
