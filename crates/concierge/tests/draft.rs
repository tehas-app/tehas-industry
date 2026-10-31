use concierge::draft::{
    self, BODY_CHARS, LINK_BYTES, TITLE_CHARS, filed_body, head, link, neutral,
};

const REPO: &str = "acme/web";

fn n(text: &str) -> String {
    neutral(text, REPO)
}

/// What a Markdown reader leaves outside code in one paragraph: backslash
/// escapes taken, code spans paired by the length of their run of backticks,
/// as CommonMark has it.
fn outside_code(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() && b[i + 1].is_ascii_punctuation() {
            out.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if b[i] != b'`' {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let run = b[i..].iter().take_while(|c| **c == b'`').count();
        let mut j = i + run;
        let mut close = None;
        while j < b.len() {
            if b[j] == b'`' {
                let r = b[j..].iter().take_while(|c| **c == b'`').count();
                if r == run {
                    close = Some(j + r);
                    break;
                }
                j += r;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                out.push(' ');
                i = end;
            }
            None => {
                out.push_str(&"`".repeat(run));
                i += run;
            }
        }
    }
    out
}

/// Whether `text` would ping `@a` once rendered.
fn pings(text: &str) -> bool {
    text.split("\n\n").any(|p| {
        let plain = outside_code(p);
        plain.match_indices("@a").any(|(at, _)| {
            let before = plain[..at].chars().next_back();
            !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    })
}

#[test]
fn neutral_table() {
    let table = [
        ("@alice", "`@alice`"),
        ("hi @alice.", "hi `@alice`."),
        ("write to me@example.org", "write to me@example.org"),
        ("other/repo#12", "`other/repo#12`"),
        (
            "https://github.com/other/repo/issues/12",
            "`https://github.com/other/repo/issues/12`",
        ),
        ("<!-- x -->", "&lt;!-- x -->"),
        ("![a](http://x/y.png)", "[a](http://x/y.png)"),
    ];
    for (text, want) in table {
        assert_eq!(n(text), want, "{text}");
    }
}

#[test]
fn other_mentions_and_links_are_in_code_too() {
    let table = [
        ("@acme/team", "`@acme/team`"),
        ("(@alice)", "(`@alice`)"),
        ("-@alice", "-`@alice`"),
        ("ä@alice", "ä`@alice`"),
        (
            "HTTP://GitHub.com/other/repo/pull/3 ok",
            "`HTTP://GitHub.com/other/repo/pull/3` ok",
        ),
        (
            "www.github.com/other/repo/issues/3.",
            "`www.github.com/other/repo/issues/3`.",
        ),
        (
            "[x](https://github.com/other/repo/issues/12#issuecomment-1)",
            "[x](`https://github.com/other/repo/issues/12#issuecomment-1`)",
        ),
        ("see other#12", "see `other#12`"),
    ];
    for (text, want) in table {
        assert_eq!(n(text), want, "{text}");
    }
}

#[test]
fn same_repo_refs_stay() {
    for text in [
        "#12",
        "see #12, and #13.",
        "acme/web#12",
        "ACME/Web#12",
        "acme#12",
        "https://github.com/acme/web/issues/12",
        "https://github.com/Acme/Web/pull/12",
        "https://github.com/other/repo",
        "https://example.org/page#12",
    ] {
        assert_eq!(n(text), text);
    }
}

#[test]
fn text_with_nothing_to_do_keeps_its_code() {
    let text = "Run `cargo test` first.\n\n```\nfn main() {}\n```\n";
    assert_eq!(n(text), text);
}

#[test]
fn a_mention_inside_code_is_not_set_free() {
    // Backticks put around a word inside a span would close that span and
    // leave the word outside code.
    for text in [
        "`x @a y`",
        "`` x @a y ``",
        "```\n@a\n```",
        "` lone tick then @a",
        "@a then a lone ` tick",
        "`x`@a`y`",
        "`@a`@a`",
        "@a@a",
        "o/r#1o/r#1@a",
        "`` `@a` ``",
        "\\@a",
        "\\\\\\@a",
        "\\`@a`",
        "`@a\\`",
        "| ` | @a ` |",
    ] {
        let out = n(text);
        assert!(!pings(&out), "{text} became {out}");
        assert_eq!(n(&out), out, "{text}");
    }
}

#[test]
fn tight_runs_of_mentions_stay_apart() {
    let out = n("@a-@a");
    assert!(!pings(&out), "{out}");
    assert!(!out.contains("``"), "{out}");
    assert_eq!(n(&out), out);
}

#[test]
fn only_the_paragraph_of_a_mention_loses_its_code() {
    let out = n("Run `cargo test`.\n\nAsk @alice about `this`.");
    assert_eq!(out, "Run `cargo test`.\n\nAsk `@alice` about \\`this\\`.");
}

#[test]
fn every_image_form_loses_its_mark() {
    let table = [
        ("![a][b]", "[a][b]"),
        ("![a]", "[a]"),
        ("!![a](u)", "[a](u)"),
        ("!!![a](u)", "[a](u)"),
    ];
    for (text, want) in table {
        assert_eq!(n(text), want, "{text}");
    }
}

#[test]
fn hidden_and_fetching_html_is_shown_as_text() {
    let table = [
        ("<!DOCTYPE x>", "&lt;!DOCTYPE x>"),
        ("<?php x ?>", "&lt;?php x ?>"),
        ("<img src=http://x/y.png>", "&lt;img src=http://x/y.png>"),
        ("<IMG src=x>", "&lt;IMG src=x>"),
        ("<image src=x>", "&lt;image src=x>"),
        ("<picture>", "&lt;picture>"),
        ("<source src=x>", "&lt;source src=x>"),
        ("<video src=x>", "&lt;video src=x>"),
    ];
    for (text, want) in table {
        assert_eq!(n(text), want, "{text}");
    }
}

#[test]
fn ordinary_angle_brackets_stay() {
    for text in ["1 < 2", "Vec<String>", "<3", "a <b> c"] {
        assert_eq!(n(text), text);
    }
}

#[test]
fn neutral_twice_is_neutral_once() {
    for text in [
        "@alice",
        "hi @alice.",
        "me@example.org",
        "other/repo#12",
        "https://github.com/other/repo/issues/12",
        "<!-- x -->",
        "![a](http://x/y.png)",
        "`x`@a`y`",
        "\\@a",
        "@a and `code`",
        "!![a]",
    ] {
        let once = n(text);
        assert_eq!(n(&once), once, "{text}");
    }
}

#[test]
fn neutral_in_code_blocks_too() {
    assert_eq!(n("```\n<!-- x -->\n```"), "```\n&lt;!-- x -->\n```");
    assert_eq!(n("`<!-- x -->`"), "`&lt;!-- x -->`");
    assert_eq!(n("```\n![a](u)\n```"), "```\n[a](u)\n```");
}

#[test]
fn noise_never_pings_and_settles_at_once() {
    const PARTS: [&str; 14] = [
        "@a", "`", "``", "\\", " ", "\n", "\n\n", "o/r#1", "![", "!", "[", "<!--", "x", "ä",
    ];
    // A plain generator with a fixed seed: the same strings on every run.
    let mut state: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..20_000 {
        let len = (next() % 12) as usize;
        let text: String = (0..len)
            .map(|_| PARTS[(next() % PARTS.len() as u64) as usize])
            .collect();
        let once = n(&text);
        assert!(!pings(&once), "{text:?} became {once:?}");
        assert_eq!(n(&once), once, "{text:?}");
        assert!(!once.contains("<!--"), "{text:?} became {once:?}");
        assert!(!once.contains("!["), "{text:?} became {once:?}");
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn link_is_encoded() {
    let title = "a & b #1 = ä?";
    let body = "line one\nline two + 100% é/";
    let url = link(REPO, title, body);
    let query = url
        .strip_prefix("https://github.com/acme/web/issues/new?")
        .unwrap();
    let (t, b) = query.split_once('&').unwrap();
    let t = t.strip_prefix("title=").unwrap();
    let b = b.strip_prefix("body=").unwrap();
    for part in [t, b] {
        assert!(
            part.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.~%".contains(&c)),
            "{part}"
        );
    }
    assert_eq!(decode(t), title);
    assert_eq!(decode(b), body);
}

#[test]
fn long_body_leaves_the_link() {
    let url = link(REPO, "a title", &"x".repeat(LINK_BYTES));
    assert!(url.contains("title=a%20title"), "{url}");
    assert!(!url.contains("body="), "{url}");
    assert!(url.len() <= LINK_BYTES);
}

#[test]
fn a_body_that_fits_stays_to_the_last_byte() {
    let base = link(REPO, "t", "").len();
    let fits = link(REPO, "t", &"x".repeat(LINK_BYTES - base));
    assert_eq!(fits.len(), LINK_BYTES);
    assert!(fits.contains("body=x"));
    let over = link(REPO, "t", &"x".repeat(LINK_BYTES - base + 1));
    assert!(!over.contains("body="));
}

#[test]
fn encoded_length_is_what_counts() {
    // Each of these is nine bytes once encoded, so the plain length fits and
    // the URL does not.
    let url = link(REPO, "t", &"\u{20AC}".repeat(LINK_BYTES / 4));
    assert!(!url.contains("body="));
}

#[test]
fn head_is_the_spec_s_two_lines() {
    assert_eq!(
        head(),
        "> Filed by the concierge for an anonymous visitor to the project's dashboard.\n> Nobody checked who wrote this. It is a request from outside, not approved work."
    );
}

#[test]
fn filed_body_is_head_blank_line_body() {
    assert_eq!(filed_body("the text"), format!("{}\n\nthe text", head()));
}

#[test]
fn the_sizes_are_the_plan_s() {
    assert_eq!(TITLE_CHARS, 120);
    assert_eq!(BODY_CHARS, 4000);
    assert_eq!(LINK_BYTES, 6000);
    assert_eq!(draft::LINK_BYTES, 6000);
}
