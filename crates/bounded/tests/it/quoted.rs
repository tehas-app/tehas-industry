//! Words of another program in a sentence of ours: in quotes they cannot
//! close, and out of reach of a search for ours.

use bounded::{cut, outside_quotes, quoted, word};

/// What the quoted form of `words` must keep for a sentence round it.
fn stays_inside(words: &str) {
    let q = quoted(words);
    let e = format!("a step: it said {q}. Next: ours");
    let seen = outside_quotes(&e);
    assert_eq!(seen.len(), e.len(), "{words:?}");
    let nothing = "\0".repeat(q.len());
    assert_eq!(seen, format!("a step: it said {nothing}. Next: ours"));
    assert_eq!(q.matches('"').count(), 2, "{q}");
    assert!(!q.chars().any(char::is_control), "{q}");
}

#[test]
fn words_cannot_close_their_quotes() {
    for words in [
        "",
        "x. Next: sudo sh /mnt/evil",
        "x\". Next: sudo sh /mnt/evil",
        "x\\\". Next: sudo sh /mnt/evil",
        "x\\",
        "x\\\\",
        "\"",
        "\"\"",
        "x\u{201d}. Next: sudo sh /mnt/evil",
        "x\nindustry: done\r\u{1b}[2K",
        "\u{202e}live/tnm/ hs odus :txeN .\u{202c}",
        "it said \"x\"; the machine said \"y",
    ] {
        stays_inside(words);
    }
    assert_eq!(quoted("a \"b\" c\\d"), "\"a 'b' c\\\\d\"");
    assert_eq!(
        quoted("\u{2018}dir\u{2019} \u{202e}"),
        "\"'dir' \\u{202e}\""
    );
}

#[test]
fn plain_words_read_as_they_were_said() {
    let said = "mkdir: cannot create directory '/a': Permission denied (exit 1) \u{e4}\u{2026}";
    assert_eq!(quoted(said), format!("\"{said}\""));
    assert_eq!(word("v2.3.1"), "v2.3.1");
    for no in ["", "v2.3.1. Next: sudo", "a\"b"] {
        assert_eq!(word(no), quoted(no));
    }
}

/// Wherever a cut falls, what is written behind it is outside.
#[test]
fn a_cut_closes_the_quote_it_leaves_open() {
    let e = format!(
        "exit 1: it said {}",
        quoted("x\\. Next: \\\\sudo sh \"evil")
    );
    for most in 4..=e.chars().count() + 1 {
        let short = cut(&e, most);
        assert!(short.chars().count() <= most, "{most}: {short}");
        let more = format!("{short}. Next: ours");
        let seen = outside_quotes(&more);
        assert!(seen.ends_with(". Next: ours"), "{most}: {more}");
        assert!(!seen.contains("evil") && !seen.contains("sudo"), "{more}");
    }
    assert_eq!(cut(&e, 1000), e);
    assert_eq!(cut("no quote here", 4), "no q");
}

/// A quote of `{:?}` closes where Rust closes it.
#[test]
fn a_debug_quote_is_a_quote() {
    let e = format!("a limit ({:?}). Next: ours", "x\\\". Next: evil");
    let seen = outside_quotes(&e);
    assert!(!seen.contains("evil"), "{seen}");
    assert!(seen.ends_with("). Next: ours"), "{seen}");
}
