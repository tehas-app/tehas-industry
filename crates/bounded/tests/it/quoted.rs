//! Words of another program in a sentence of ours: in quotes they cannot
//! close, and out of reach of a search for ours.

use bounded::{cut, outside_quotes, quoted, replace_outside, word};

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

/// Words in quotes stay as they were said.
#[test]
fn only_what_stands_outside_the_quotes_is_replaced() {
    let e = format!(
        "run it again; it said {}; run it again",
        quoted("run it again")
    );
    let want = "go; it said \"run it again\"; go";
    assert_eq!(replace_outside(&e, "run it again", "go"), want);
}

/// Letters, digits and signs of any script are read as they were said.
#[test]
fn a_message_in_any_script_can_be_read() {
    for said in [
        "\u{39b}\u{3ac}\u{3b8}\u{3bf}\u{3c2}: \u{3b4}\u{3b5}\u{3bd}",
        "\u{41e}\u{448}\u{438}\u{431}\u{43a}\u{430} \u{2116} 7",
        "\u{8a2d}\u{5b9a}\u{304c}\u{8aad}\u{3081}\u{307e}\u{305b}\u{3093}\u{3002}",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{661}\u{662}",
        "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
        "\u{2192} 5 \u{20ac}, \u{2713} \u{1f600}",
    ] {
        assert_eq!(quoted(said), format!("\"{said}\""));
    }
}

/// What acts, turns, hides or looks like a quote does not stay as it is.
#[test]
fn what_misleads_the_eye_is_written_out() {
    for c in [
        '\u{202e}', '\u{2066}', '\u{200b}', '\u{200f}', '\u{feff}', '\u{ad}', '\u{2028}', '\u{9b}',
        '\u{3164}', '\u{2800}', '\u{e000}', '\u{fe0f}',
    ] {
        assert_eq!(
            quoted(&format!("a{c}b")),
            format!("\"a{}b\"", c.escape_unicode())
        );
    }
    for c in [
        '\u{201d}', '\u{ff02}', '\u{2033}', '\u{301e}', '\u{275e}', '\u{2ba}', '\u{5f4}',
    ] {
        assert_eq!(quoted(&format!("a{c}b")), "\"a'b\"");
    }
    assert_eq!(quoted("\u{338}b"), "\"\\u{338}b\"");
}

/// A mark with nothing to stand on draws a sign of its own, such as a quote.
#[test]
fn a_mark_stands_on_a_letter_or_a_digit_alone() {
    for (words, shown) in [
        ("x \u{30e}. Next", r#""x \u{30e}. Next""#),
        ("x\u{a0}\u{30e}y", "\"x\u{a0}\\u{30e}y\""),
        ("x \u{30e}\u{30e}", r#""x \u{30e}\u{30e}""#),
        ("x \u{30b}", r#""x \u{30b}""#),
        ("x.\u{30e}", r#""x.\u{30e}""#),
        ("x\"\u{30e}", r#""x'\u{30e}""#),
        ("x\\\u{30e}", r#""x\\\u{30e}""#),
        ("x\u{2ee}\u{30e}", r#""x'\u{30e}""#),
        ("x\u{200b}\u{30e}", r#""x\u{200b}\u{30e}""#),
    ] {
        assert_eq!(quoted(words), shown, "{words:?}");
    }
    for c in ['\u{2032}', '\u{2f5}', '\u{2f6}', '\u{1cd3}', '\u{2e42}'] {
        assert_eq!(quoted(&format!("a{c}b")), "\"a'b\"", "{c:?}");
    }
}

/// Words as they are written, their marks as signs of their own too.
#[test]
fn letters_keep_their_marks() {
    for said in [
        "Pa\u{308}iva\u{308}\u{308} hyva\u{308}\u{308}, \u{e4}iti",
        "Ti\u{1ebf}ng Vi\u{1ec7}t, Vie\u{323}\u{302}t",
        "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940} \u{915}\u{93e}\u{930}\u{94d}\u{92f}",
        "\u{627}\u{644}\u{639}\u{64e}\u{631}\u{64e}\u{628}\u{650}\u{64a}\u{651}\u{64e}\u{629}",
        "\u{e20}\u{e32}\u{e29}\u{e32}\u{e44}\u{e17}\u{e22} \u{e17}\u{e35}\u{e48}",
        "\u{5e9}\u{5b8}\u{5c1}\u{5dc}\u{5d5}\u{5b9}\u{5dd}",
        "1\u{302}",
    ] {
        assert_eq!(quoted(said), format!("\"{said}\""));
    }
}
