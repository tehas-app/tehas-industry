//! What stands right behind a written escape, as raw JSON, a debug line, an
//! address or a terminal's colours have one, starts a word: a token there is
//! hidden whole, and the escape stays as it was.

use redact::{HIDDEN, find, find_joined, holds_secret, host_prefixes, mask, mask_joined};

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
    let mut out: Vec<String> = host_prefixes()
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
    out.push(format!("tehasr_0a1b2c3d_{}", "Made-Up_4ReadKey".repeat(3)));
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

/// Rarer escapes, each whole: an address's percent encoded twice or more,
/// a colour code an address encoded, C's octal, Python's long `\U`, the bell
/// and the vertical tab, ESC as terminfo writes it, a sequence that ESC opens
/// without `[` (`ESC ( B` the likeliest in a terminal's output, `ESC M`), the
/// one character that opens a control sequence, `%u`, quoted-printable, and
/// Python's `\N` and `\B`.
const RARER: &[&str] = &[
    "%253D",
    "%25253D",
    "%1B%5B32m",
    "%1b%5b1;32m",
    r"\012",
    r"\177",
    r"\U0001F600",
    r"\v",
    r"\a",
    r"\E",
    r"\E[32m",
    "\u{1b}(B",
    "\u{1b})0",
    "\u{1b}M",
    "\u{1b}7",
    r"\x1b(B",
    r"\x1bM",
    r"\eM",
    r"\033(B",
    "%1BM",
    "\u{9b}32m",
    "\u{9b}m",
    r"\x9b1;32m",
    "%u000a",
    "%u001B",
    "=0A",
    "=1B",
    r"\N",
    r"\B",
];

#[test]
fn a_secret_behind_a_rarer_escape_goes_whole_and_the_escape_stays() {
    for escape in RARER {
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

/// A token's prefix behind underscores that start a word, or stand behind an
/// escape, starts the token. One behind a word's letters stays inside the
/// word (`abc_`), as `what_is_no_whole_escape_starts_no_word` keeps it.
#[test]
fn a_secret_behind_an_underscore_that_starts_a_word_goes_whole() {
    for underscore in ["_", "__", r"\n_", "\u{1b}[0m_", "%0A_"] {
        for secret in secrets() {
            for (before, after) in [("", ""), ("said ", " and more"), ("a \"", "\"}")] {
                let text = format!("{before}{underscore}{secret}{after}");
                let want = format!("{before}{underscore}{HIDDEN}{after}");
                assert_eq!(mask(&text), want, "{text:?}");
                assert!(holds_secret(&text).is_some(), "{text:?}");
            }
        }
    }
}

/// A colour code whose ESC is gone, as a log that dropped it shows it: a
/// token behind it goes whole, of the code host and of every other shape
/// but a model key. Not the model key: `sk-` ends words a person writes,
/// and `what_is_no_whole_escape_starts_no_word` keeps those words.
#[test]
fn every_token_but_a_model_key_behind_a_colour_code_whose_esc_is_gone_goes_whole() {
    let tokens: Vec<String> = secrets()
        .into_iter()
        .filter(|s| !s.starts_with("sk-"))
        .collect();
    assert!(tokens.iter().any(|t| t.starts_with("xoxb-")));
    assert!(tokens.iter().any(|t| t.starts_with("glpat-")));
    assert!(tokens.iter().any(|t| t.starts_with("AKIA")));
    assert!(tokens.iter().any(|t| t.starts_with("eyJ")));
    for gone in [
        "[32m", "[1;32m", "[0m", "[m", "[2K", "[-1m", "[38;5;1m", "[0;-1m",
    ] {
        for token in &tokens {
            for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                let text = format!("{before}{gone}{token}{after}");
                let want = format!("{before}{gone}{HIDDEN}{after}");
                assert_eq!(mask(&text), want, "{text:?}");
                assert!(holds_secret(&text).is_some(), "{text:?}");
            }
        }
    }
}

/// A colour code whose ESC is gone ends where a word starts for a name, a
/// flag and `Bearer` too: a name that names a secret, an `Authorization`
/// header, a `--` flag or `Bearer` right behind it is read from there, and
/// its value is hidden.
#[test]
fn a_name_a_flag_or_bearer_behind_a_colour_code_whose_esc_is_gone_is_hidden() {
    for gone in ["[32m", "[1;32m", "[0m", "[m", "[2K", "[38;5;1m", "[0;-1m"] {
        for (said, value) in [
            ("Bearer {}", "q1w2e3r4t5-fake"),
            ("BEARER {}", "q1w2e3r4t5-fake"),
            ("Authorization: Basic {}", "bWFkZTp1cA=="),
            ("authorization: token {}", "not-real-at-all9"),
            ("key={}", "madeup123"),
            ("pwd={}", "madeup123"),
            ("secret: {}", "s3cr3t-fake"),
            ("TOKEN={}", "abc123madeup"),
            ("TOKEN={}", "madeup-value"),
            ("--password {} --verbose", "hunter2-fake"),
            ("--key={}", "madeup123"),
            ("--key={}", "madeup-value"),
        ] {
            for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                let text = format!("{before}{gone}{}{after}", said.replace("{}", value));
                let masked = mask(&text);
                assert!(!masked.contains(value), "{text:?} shows as {masked:?}");
                assert!(masked.contains(HIDDEN), "{text:?}");
                assert!(holds_secret(&text).is_some(), "{text:?}");
            }
        }
    }
}

/// Raw JSON writes a line's end as `\n`: a `Bearer` word, an
/// `Authorization` header, a name that names a secret or a flag right
/// behind it, or behind another escape, starts a word all the same.
#[test]
fn a_name_a_flag_or_bearer_behind_a_written_escape_is_hidden() {
    for escape in [
        r"\n",
        r"\t",
        r"\r\n",
        r"\u000a",
        r"\u0009",
        r"\012",
        "%0A",
        "\u{1b}[0m",
        r"\x1b(B",
    ] {
        for (said, value) in [
            ("Bearer {}", "q1w2e3r4t5-fake"),
            ("Authorization: Basic {}", "bWFkZTp1cA=="),
            ("authorization: token {}", "not-real-at-all9"),
            ("key={}", "madeup123"),
            ("pwd={}", "madeup123"),
            ("secret: {}", "s3cr3t-fake"),
            ("TOKEN={}", "abc123madeup"),
            ("--password {} --verbose", "hunter2-fake"),
            ("--key={}", "madeup123"),
        ] {
            let text = format!(r#"{{"said":"ok{escape}{}"}}"#, said.replace("{}", value));
            let masked = mask(&text);
            assert!(!masked.contains(value), "{text:?} shows as {masked:?}");
            assert!(masked.contains(HIDDEN), "{text:?}");
            assert!(holds_secret(&text).is_some(), "{text:?}");
        }
    }
}

/// A text out of which something was taken, as a terminal's sequences: at
/// each join a word may start, so a token joined to the word before it goes
/// whole, and the word stays. Without the join it stays inside that word.
#[test]
fn a_token_at_a_join_goes_whole() {
    for secret in secrets() {
        let text = format!("said{secret} and more");
        let want = format!("said{HIDDEN} and more");
        assert_eq!(mask_joined(&text, &[4]), want, "{text:?}");
        assert_eq!(
            find_joined(&text, &[0, 4, 4, text.len()]),
            find_joined(&text, &[4])
        );
    }
    let text = format!("said{}", secrets()[0]);
    assert_eq!(mask(&text), text);
    assert_eq!(
        mask_joined("saidBearer q1w2e3r4t5-fake", &[4]),
        format!("saidBearer {HIDDEN}")
    );
}

/// Close variants of the escapes above, each whole, as a reader wrote them
/// to find one the mask lets through: a colour code or ESC ( B an address
/// encoded twice or three times, in either case, or encoded in part; ESC as
/// `\U` with eight hex digits, as caret notation, as HTML and as `\x{1b}`
/// and `\c[`; quoted-printable in small letters; a backslash an address
/// encoded; and the forms of a line's end.
const VARIANTS: &[&str] = &[
    "%251B%255B32m",
    "%25251B%25255B32m",
    "%251b%255b0m",
    r"\U0000001B[32m",
    r"\U0000001b[0m",
    "^[[32m",
    "^[[0m",
    "^[(B",
    "=0a",
    "=0A",
    "=0d=0a",
    r"\x1B[32M",
    "%1B%5B32M",
    r"\u001B[0m",
    "%1B(B",
    "%1B%28B",
    "%u001B[32m",
    "%u001b%u005b32m",
    r"\\n",
    r"\012\012",
    r"\x1b[0m\x1b[1m",
    "%0D%0A",
    "%0a",
    r"\r\n",
    "\u{1b}(B\u{1b}(B",
    r"\N{LF}",
    r"\c[[32m",
    r"\x{1b}[32m",
    r"\e[32m",
    r"\033[0;32m",
    "%5Cn",
    "%255Cn",
    r"\u{1b}[0m",
    "\u{1b}[0m",
    "\u{9b}0m",
    r"\E(B",
    "&#10;",
    "&#x1b;[32m",
    "\\\\u000a",
    r"\u000A",
    r"\U0000000A",
    r"\x0a",
    r"\x0A",
    "%u000A",
    "%U000a",
    "_\\n",
    r"\n_",
    "\u{1b}M",
    "\u{1b}[0m_",
];

/// What a reader put behind each variant: a token of the code host, a model
/// key, `Bearer`, a name, a flag and `Authorization`, each with the part of
/// it that must not show.
fn kinds() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = host_prefixes()
        .map(|p| format!("{p}{}", "MadeUp0Tok3n".repeat(3)))
        .map(|t| (t.clone(), t))
        .collect();
    let key = format!("sk-{}", "MadeUp0Key9x".repeat(2));
    out.push((key.clone(), key));
    for (said, value) in [
        ("Bearer {}", "q1w2e3r4t5-fake"),
        ("TOKEN={}", "abc123madeup"),
        ("--password {}", "hunter2-fake"),
        ("Authorization: Basic {}", "bWFkZTp1cA=="),
    ] {
        out.push((said.replace("{}", value), value.to_owned()));
    }
    out
}

/// The variants a second reader wrote: percent encoded again up to five
/// times, quoted-printable ESC and `[`, a written backslash written again,
/// ESC and `[` each written as HTML, as octal or as hex, with zeros before
/// the digits, by name as Python writes it, and the marks of longer colour
/// codes written as they stand or encoded; ESC ( B and other short
/// sequences written out; a terminal's title; tabs, NUL and line ends in
/// every form; and runs of them.
///
/// Underscores right after a word's letters (`said_`) are left out, as a
/// hyphen is: they are a word's own characters, and
/// `inside_words_gives_the_span_from_the_prefix_to_the_word_s_end` keeps a
/// prefix after `abc_` shown by the mask.
const MORE_VARIANTS: &[&str] = &[
    "%25251b%25255b32m",
    "%2525251B%2525255B32m",
    "%252525251B%252525255B32m",
    "%25252525251B%25252525255B32m",
    "%1b%5b32m",
    "%1B%5b32m",
    "%251B[32m",
    "%1B%255B32m",
    "=1B=5B32m",
    "=1b=5b32m",
    "=1B[32m",
    "=1B=5B0;32m",
    "=1B(B",
    "=1B=28B",
    r"\\x1b[32m",
    r"\\\\x1b[32m",
    r"\\e[32m",
    r"\\033[32m",
    r"\\u001b[32m",
    "%5Cx1b[32m",
    "%5cx1b%5b32m",
    "%255Cx1b[32m",
    "%5Cu001b[32m",
    "%5Ce[32m",
    "%5C033[32m",
    r"\x1B\x5B32m",
    r"\x1b\x5b32m",
    r"\u001B\u005B32m",
    r"\033\13332m",
    r"\e\x5b32m",
    "^[[32m^[[0m",
    r"\e[32m\e[0m",
    "&#27;[32m",
    "&#x1B;&#x5B;32m",
    "&#X1B;[32m",
    "&#027;[32m",
    "&#x0000001b;[32m",
    "&#91;",
    "&#x1b;&#91;32m",
    r"\x{1B}[32m",
    r"\u{1B}[32m",
    r"\u{00001b}[32m",
    r"\x9b32m",
    r"\u009b32m",
    "%C2%9B32m",
    "%c2%9b32m",
    "\u{1b}[32;1m",
    "\u{1b}[?25h",
    "\u{1b}[38;5;208m",
    r"\x1b[38;5;208m",
    r"\x1b[1;32;40m",
    "%1B%5B1%3B32m",
    "%1B%5B38%3B5%3B208m",
    r"\x1b(B",
    r"\x1b\x28B",
    r"\e(B",
    "&#27;(B",
    "^[(0",
    r"\x1b)0",
    r"\x1b#8",
    r"\x1b7",
    r"\x1b8",
    r"\x1bM",
    r"\x1bD",
    r"\eM",
    "%1BM",
    r"\x1b=",
    r"\x1b>",
    r"\x1b]0;title\x07",
    r"\x1b]8;;http://x\x1b\\",
    r"\e]0;t\a",
    r"\N{ESCAPE}[32m",
    r"\N{ESC}[32m",
    r"\N{esc}\N{LEFT SQUARE BRACKET}32m",
    r"\N{U+1B}[32m",
    r"\t",
    r"\\t",
    "%09",
    "&#9;",
    "&#x9;",
    r"\x09",
    r"\u0009",
    r"\011",
    "=09",
    "\\\\\\n",
    "%5C%5Cn",
    r"\0",
    r"\00",
    r"\000",
    "%0A%0A",
    "%0a%0d",
    "=0D=0A=0D=0A",
    "&#13;&#10;",
    "&#xA;",
    "&#xa;",
    "&#x0A;",
    "___\\n",
    "\\n__",
    "\u{1b}[0m__",
    r"\x1b[0m_",
    "x\u{1b}[0m",
    "x%1B%5B0m",
    "said\u{7}",
    "\\u001b[0m\\u001b[1m\\u001b[2m\\u001b[3m\\u001b[4m",
    r"\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n",
    "%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A%0A",
];

/// The kinds the second reader added: a name in camel case, `BEARER` in
/// capitals, a flag in capitals and `authorization` in small letters.
fn more_kinds() -> Vec<(String, String)> {
    [
        ("apiKey: {}", "abc123madeup"),
        ("BEARER {}", "q1w2e3r4t5-fake"),
        ("--API-KEY {}", "hunter2-fake"),
        ("authorization: Basic {}", "bWFkZTp1cA=="),
    ]
    .into_iter()
    .map(|(said, value)| (said.replace("{}", value), value.to_owned()))
    .collect()
}

/// Each variant of both readers, with each kind of secret behind it, at a
/// line's start, after a word, inside raw JSON and on a second line: where
/// the gate refuses the text, the mask hides the secret, and no end of it
/// shows.
///
/// A hyphen right before a token's prefix is no escape but a word's own
/// character: the mask leaves a prefix inside a word, as
/// `nothing_2_1_hid_is_shown` and `what_is_no_whole_escape_starts_no_word`
/// keep it, and the gate alone refuses it.
#[test]
fn a_secret_behind_a_variant_is_hidden_where_the_gate_refuses_it() {
    let mut refused = 0;
    let variants = VARIANTS.iter().chain(MORE_VARIANTS);
    let all: Vec<(String, String)> = kinds().into_iter().chain(more_kinds()).collect();
    for variant in variants {
        for (said, value) in &all {
            for (before, after) in [
                ("", ""),
                ("said", " and more"),
                ("{\"a\":\"ok", "\"}"),
                ("x\n", ""),
            ] {
                let text = format!("{before}{variant}{said}{after}");
                if holds_secret(&text).is_none() {
                    continue;
                }
                refused += 1;
                let masked = mask(&text);
                let end = &value[value.len() - 8..];
                assert!(
                    !masked.contains(value.as_str()) && !masked.contains(end),
                    "{text:?} shows as {masked:?}"
                );
            }
        }
    }
    assert!(
        refused >= (VARIANTS.len() + MORE_VARIANTS.len()) * 4 * 2,
        "{refused}"
    );
}

/// Each variant hides each kind in every place, also where the gate lets
/// the text through.
#[test]
fn a_secret_behind_a_variant_is_hidden() {
    for variant in VARIANTS {
        for (said, value) in kinds() {
            for (before, after) in [
                ("", ""),
                ("said", " and more"),
                ("{\"a\":\"ok", "\"}"),
                ("x\n", ""),
            ] {
                let text = format!("{before}{variant}{said}{after}");
                let masked = mask(&text);
                assert!(!masked.contains(&value), "{text:?} shows as {masked:?}");
            }
        }
    }
}

/// The ordinary lines a reader tried stay as they are, and a word after
/// `=` that starts with two small hex letters is no escape.
#[test]
fn ordinary_lines_beside_the_variants_stay() {
    for text in [
        "risk-free-investment-strategies-for-all",
        "see the_sk-learn-preprocessing-pipeline here",
        r"C:\new\task-list-for-everyone-today",
        "100%25 done",
        "id=DEADBEEF",
        "path/to/_ghp_helper.rs",
        "the bearer of news",
        r"\nBearer of bad news",
        "commit 3f2a1b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a",
        r"\tkey points: speed",
        "__init__.py",
        "office=desk-booking-for-the-whole-floor-today",
        "x=feedback-sk-learning-material-for-everyone",
        "^[[A pressed up arrow",
        "use ^[a-z]+$ to match",
        "=3D=3D=3D",
        "%2Fpath%2Fto%2Ffile",
        "ratio=1B:2C",
        r"C:\Temp\Easy\file.txt",
        "tokenizer=bpe",
        "&#0000; &#91;32 &#x5B;0 risk-free-investment-strategies",
        r"\N{LEFT SQUARE BRACKET}32m risk-free-investment-strategies",
        r"\13332 then risk-free-investment-strategies-for-all",
    ] {
        assert_eq!(mask(text), text);
    }
}

/// A `=` or `:` with no name before it, where a join stands, names nothing:
/// the mask reads it, shows it as it was and goes on to the next name.
#[test]
fn a_mark_with_no_name_at_a_join_names_nothing() {
    for (text, joins) in [
        ("=x", &[0][..]),
        ("=====", &[0, 5]),
        (": x", &[0]),
        ("ok =x", &[3]),
        ("a\n=x", &[2]),
        ("=== Summary ===", &[0, 15]),
        ("a\n: x\n=", &[0, 2, 7, 8]),
    ] {
        assert_eq!(mask_joined(text, joins), text, "{text:?} {joins:?}");
        assert!(find_joined(text, joins).is_empty(), "{text:?} {joins:?}");
    }
    assert_eq!(
        mask_joined("=TOKEN=abc123madeup", &[0, 1]),
        format!("=TOKEN={HIDDEN}")
    );
}

/// A join among the dots a dotted run ends with stands past the run: it is
/// read as no start of a JWT, and the JWT before it is still hidden.
#[test]
fn a_join_among_the_dots_a_run_ends_with_starts_nothing() {
    for (text, joins) in [("a...", &[3][..]), ("a..", &[2, 3]), ("x.y.. z", &[4])] {
        assert_eq!(mask_joined(text, joins), text, "{text:?} {joins:?}");
    }
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.c2lnbmF0dXJlMTIz";
    let text = format!("{jwt}...");
    let joins = [jwt.len() + 1, jwt.len() + 2];
    assert_eq!(mask_joined(&text, &joins), format!("{HIDDEN}..."));
}

/// A sequence's marks as they stand are read however many there are, before
/// the word and at its start: a colour code with hundreds of them still ends
/// where a word starts, its opening as it stands or written. An opening
/// written in marks alone may stand far inside a run of them.
#[test]
fn a_secret_behind_a_sequence_with_any_number_of_plain_marks_goes_whole() {
    for n in [64, 65, 130, 200] {
        let runs = [";".repeat(n), "0;".repeat(n / 2), "0".repeat(n)];
        for open in [
            "\u{1b}[",
            r"\x1b[",
            r"\033[",
            r"\u001b[",
            "\u{9b}",
            "&#x1b;&#91;",
            "&#27;&#91;",
            "%1B%5B",
        ] {
            for marks in &runs {
                for secret in secrets() {
                    for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                        let text = format!("{before}{open}{marks}m{secret}{after}");
                        let want = format!("{before}{open}{marks}m{HIDDEN}{after}");
                        assert_eq!(mask(&text), want, "{n} {open:?} {secret:?}");
                        assert!(holds_secret(&text).is_some(), "{n} {open:?}");
                    }
                }
            }
        }
        let token = &secrets()[0];
        let far = format!("x;{}&#27;&#91;{}m", ";".repeat(n), ";".repeat(n));
        assert_eq!(mask(&format!("{far}{token}")), format!("{far}{HIDDEN}"));
        let gone = format!("[{}m", ";".repeat(n));
        assert_eq!(mask(&format!("{gone}{token}")), format!("{gone}{HIDDEN}"));
        let prose = format!("{gone}sk-a-long-word-a-person-reads");
        assert_eq!(mask(&prose), prose);
    }
}

/// An opening whose ESC is gone, written in a sequence's marks alone
/// (`&#91;`), may stand far inside a long run of them, past the first 64
/// marks, which are read as the run is asked about: what follows the
/// letter that ends the run starts a word, as behind `[` itself. A token
/// there goes whole, of every shape but a model key, whose prefix starts no
/// word there.
#[test]
fn a_token_behind_an_opening_whose_esc_is_gone_far_inside_a_run_of_marks_goes_whole() {
    let tokens: Vec<String> = secrets()
        .into_iter()
        .filter(|s| !s.starts_with("sk-"))
        .collect();
    for n in [65, 130, 200] {
        let runs = [";".repeat(n), "0;".repeat(n / 2), "0".repeat(n)];
        for open in ["&#91;", "&#091;", "&#0091;"] {
            for marks in &runs {
                let far = format!("x;{marks}{open}{marks}m");
                for token in &tokens {
                    for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                        let text = format!("{before}{far}{token}{after}");
                        let want = format!("{before}{far}{HIDDEN}{after}");
                        assert_eq!(mask(&text), want, "{n} {open:?} {token:?}");
                        assert!(holds_secret(&text).is_some(), "{n} {open:?} {token:?}");
                    }
                }
                let prose = format!("{far}sk-a-long-word-a-person-reads");
                assert_eq!(mask(&prose), prose);
            }
        }
    }
}

/// `%` encoded again as `%25` before an escape's hex digits, up to 32 times,
/// is one escape: what follows it starts a word. One more is past the bound
/// the mask documents, and the gate refuses that line all the same.
#[test]
fn an_escape_whose_percent_is_encoded_again_up_to_32_times_ends_a_word() {
    for depth in 0..=32 {
        let again = "25".repeat(depth);
        for tail in ["0A", "0a", "3D", "u000a"] {
            for secret in secrets() {
                for (before, after) in [("", ""), ("said", " and more"), ("a ", "\"}")] {
                    let text = format!("{before}%{again}{tail}{secret}{after}");
                    let want = format!("{before}%{again}{tail}{HIDDEN}{after}");
                    assert_eq!(mask(&text), want, "{depth} {tail} {secret:?}");
                    assert!(holds_secret(&text).is_some(), "{depth} {tail}");
                }
            }
        }
    }
    let token = &secrets()[0];
    let past = format!("%{}0A{token}", "25".repeat(33));
    assert!(holds_secret(&past).is_some());
}
