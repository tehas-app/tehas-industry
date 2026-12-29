//! Each shape of secret, from the shared corpus: found with its shape, named
//! by `holds_secret`, and masked whole. Every plain line stays as it was.

use redact::{HIDDEN, Shape, find, holds_secret, host_prefixes, inside_words, mask};
use redact::{Sample, plain_lines, secret_samples};

fn samples_of(shape: Shape) -> Vec<Sample> {
    let all: Vec<Sample> = secret_samples()
        .into_iter()
        .filter(|s| s.shape == shape)
        .collect();
    assert!(!all.is_empty(), "the corpus has no sample of {shape:?}");
    all
}

/// The checks every sample of `shape` must pass.
fn holds(shape: Shape) {
    for s in samples_of(shape) {
        assert!(
            s.text.contains(&s.value),
            "{shape:?}: the value must stand in the text"
        );
        assert_eq!(holds_secret(&s.text), Some(shape), "{:?}", s.text);
        let found = find(&s.text);
        assert!(
            found
                .iter()
                .any(|(f, r)| *f == shape && s.text[r.clone()].contains(&s.value)),
            "{shape:?}: no span of this shape covers the value in {:?}: {found:?}",
            s.text
        );
        let masked = mask(&s.text);
        assert!(masked.contains(HIDDEN), "{masked}");
        assert!(!s.shows_in(&masked), "{shape:?}: {masked}");
    }
}

#[test]
fn a_token_of_the_code_host_is_found() {
    holds(Shape::HostToken);
}

#[test]
fn a_gitlab_token_is_found() {
    holds(Shape::GitlabToken);
}

#[test]
fn a_slack_token_is_found() {
    holds(Shape::SlackToken);
}

#[test]
fn a_model_key_is_found() {
    holds(Shape::ModelKey);
}

#[test]
fn an_aws_key_id_is_found() {
    holds(Shape::AwsKeyId);
}

#[test]
fn a_read_key_is_found() {
    holds(Shape::ReadKey);
}

/// It goes from its prefix to the end of its word, wherever it stands, as in the
/// factory's own mask: glued to a letter, cut at any place, ending in `-` or `_`. Over a
/// line end the part after it has nothing to be known by, as with every token.
#[test]
fn a_read_key_goes_whole_wherever_it_stands_and_cut() {
    let secret = "Zk3vQ9sLx1TfYb7RrWm2HdUe8KcNq5JpAo4GiVtBzX";
    for last in ["y", "-", "_"] {
        let key = format!("tehasr_0a1b2c3d_{secret}{last}");
        for (text, want) in [
            (format!("key {key} end"), "key [hidden] end"),
            (format!(r#"{{"said":"{key}"}}"#), r#"{"said":"[hidden]"}"#),
            (
                format!("sent Bearer {key}, twice"),
                "sent Bearer [hidden], twice",
            ),
            (format!("x{key} end"), "x[hidden] end"),
            (format!("{key} {key}."), "[hidden] [hidden]."),
        ] {
            assert_eq!(mask(&text), want, "{text}");
            assert!(holds_secret(&text).is_some(), "{text}");
        }
        for end in 17..=key.len() {
            assert_eq!(mask(&format!("has {}.", &key[..end])), "has [hidden].");
        }
        let (first, rest) = key.split_at(40);
        assert_eq!(
            mask(&format!("{first}\n{rest}")),
            format!("{HIDDEN}\n{rest}")
        );
    }
    let form = "tehasr_<id>_<secret>";
    assert_eq!((mask(form), holds_secret(form)), (form.to_owned(), None));
}

#[test]
fn a_private_key_is_found() {
    holds(Shape::PrivateKey);
}

#[test]
fn a_jwt_is_found() {
    holds(Shape::Jwt);
}

#[test]
fn what_follows_bearer_is_found() {
    holds(Shape::Bearer);
}

#[test]
fn an_authorization_value_is_found() {
    holds(Shape::Authorization);
}

#[test]
fn a_password_in_an_address_is_found() {
    holds(Shape::UrlPassword);
}

#[test]
fn the_value_of_a_secret_name_is_found() {
    holds(Shape::NamedValue);
}

#[test]
fn every_shape_has_a_test_and_a_sample() {
    // A new shape fails here until it has samples and a test above.
    for shape in Shape::ALL {
        samples_of(shape);
    }
    assert_eq!(Shape::ALL.len(), 12);
}

#[test]
fn plain_lines_stay_as_they_are() {
    for line in plain_lines() {
        assert_eq!(find(&line), [], "{line}");
        assert_eq!(holds_secret(&line), None, "{line}");
        assert_eq!(mask(&line), line);
    }
}

/// OpenSSH's security key types start `sk-`, and one is long enough to read
/// as a model key: the plain lines hold both (G10 slice S6). The rule looks
/// at what follows the word, so a model key before another `@` still counts.
#[test]
fn an_ssh_key_type_is_no_model_key_and_a_model_key_stays_one() {
    let key = format!("sk-{}", "madeupkey".repeat(4));
    assert_eq!(
        holds_secret(&format!("{key}@example.org")),
        Some(Shape::ModelKey)
    );
}

/// The ssh key type rule is about `sk-` alone: any other token before
/// `@openssh.com` is still found and masked.
#[test]
fn only_a_model_key_shape_gives_way_to_an_ssh_key_type() {
    let tokens = [
        Shape::HostToken,
        Shape::GitlabToken,
        Shape::SlackToken,
        Shape::AwsKeyId,
        Shape::ReadKey,
    ];
    for shape in tokens {
        for s in samples_of(shape) {
            let text = format!("key {}@openssh.com here", s.value);
            assert_eq!(holds_secret(&text), Some(shape), "{text}");
            assert!(!mask(&text).contains(&s.value), "{text}");
        }
    }
}

#[test]
fn a_whole_private_key_block_goes_as_one() {
    let body = "TWFkZVVwS2V5Qm9keUxpbmVPbmVNYWRlVXBLZXlCb2R5";
    let text = format!(
        "before\n-----BEGIN EC PRIVATE KEY-----\n{body}\n{body}\n-----END EC PRIVATE KEY-----\nafter"
    );
    assert_eq!(mask(&text), format!("before\n{HIDDEN}\nafter"));
}

#[test]
fn a_private_key_cut_before_its_end_hides_its_body_lines() {
    let body = "TWFkZVVwS2V5Qm9keUxpbmVPbmVNYWRlVXBLZXlCb2R5";
    let text = format!("-----BEGIN RSA PRIVATE KEY-----\n{body}\n{body}==\nnext line");
    assert_eq!(mask(&text), format!("{HIDDEN}\nnext line"));
}

#[test]
fn a_private_key_as_json_writes_it_goes_whole() {
    let text =
        r#"{"pem":"-----BEGIN PRIVATE KEY-----\nTWFkZVVwS2V5\n-----END PRIVATE KEY-----\n"}"#;
    assert_eq!(mask(text), format!(r#"{{"pem":"{HIDDEN}\n"}}"#));
}

#[test]
fn a_jwt_after_bearer_goes_once() {
    let jwt = secret_samples()
        .into_iter()
        .find(|s| s.shape == Shape::Jwt)
        .map(|s| s.value)
        .unwrap_or_default();
    assert_eq!(
        mask(&format!("sent Bearer {jwt} ok")),
        format!("sent Bearer {HIDDEN} ok")
    );
    assert_eq!(mask(&format!("({jwt}).")), format!("({HIDDEN})."));
}

#[test]
fn spans_are_in_order_and_apart() {
    let text = secret_samples()
        .into_iter()
        .map(|s| s.text)
        .collect::<Vec<_>>()
        .join("\n");
    let found = find(&text);
    assert!(found.len() >= secret_samples().len(), "{found:?}");
    for pair in found.windows(2) {
        assert!(pair[0].1.end <= pair[1].1.start, "{pair:?}");
    }
    let masked = mask(&text);
    for s in secret_samples() {
        assert!(!s.shows_in(&masked), "{:?} in {masked}", s.shape);
    }
}

#[test]
fn the_host_s_prefixes_are_not_empty_and_each_is_a_host_token() {
    assert!(host_prefixes().next().is_some());
    for p in host_prefixes() {
        let token = format!("{p}{}", "Ab1".repeat(8));
        assert_eq!(holds_secret(&token), Some(Shape::HostToken), "{token}");
    }
}

/// The rule of industry 2.1 for the code host's tokens, written out here and
/// never read from the table under test: the floor no later list may go
/// under. A list that drops a prefix or asks for more after one fails here.
mod floor {
    use std::ops::Range;

    pub const PREFIXES: [&str; 6] = ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"];
    const WHOLE: usize = 16;
    const INSIDE: usize = 20;

    fn word(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_' || c == '-'
    }

    /// The length of the word characters `text` starts with.
    fn run(text: &str) -> usize {
        text.chars().take_while(|c| word(*c)).count()
    }

    /// What the mask hid: a whole word that starts with a prefix and goes on
    /// for 16 or more.
    pub fn masked(text: &str) -> Vec<Range<usize>> {
        starts(text, WHOLE)
            .into_iter()
            .filter(|r| !text[..r.start].chars().next_back().is_some_and(word))
            .collect()
    }

    /// What the gate refused beside it: a prefix anywhere with 20 or more
    /// word characters after it.
    pub fn refused(text: &str) -> Vec<Range<usize>> {
        starts(text, INSIDE)
    }

    fn starts(text: &str, least: usize) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        for p in PREFIXES {
            for (at, _) in text.match_indices(p) {
                let tail = run(&text[at + p.len()..]);
                if tail >= least {
                    out.push(at..at + p.len() + tail);
                }
            }
        }
        out
    }
}

/// Every text the 2.1 rule hid is hidden, whole, every one it refused is
/// refused, and nothing more of these texts is: prose stays readable.
#[test]
fn nothing_2_1_hid_is_shown() {
    let (mut hidden, mut refused, mut plain) = (0, 0, 0);
    for prefix in floor::PREFIXES {
        for pattern in ["a1B2c", "a1_B2", "a1-B2", "a_1-B"] {
            for len in 0..=40 {
                let tail: String = pattern.chars().cycle().take(len).collect();
                for before in ["", " ", "x", "abc_", "x-", "\"", "=", "\u{e9}"] {
                    for after in ["", " ", ".", "\"", "@openssh.com", "\u{e9}"] {
                        let text = format!("{before}{prefix}{tail}{after}");
                        let masked = floor::masked(&text);
                        let inside = floor::refused(&text);
                        let found = find(&text);
                        let in_words = inside_words(&text);
                        for want in &masked {
                            assert!(
                                found
                                    .iter()
                                    .any(|(_, r)| r.start <= want.start && want.end <= r.end),
                                "{want:?} not in {found:?} of {text:?}"
                            );
                        }
                        for want in &inside {
                            assert!(
                                in_words
                                    .iter()
                                    .any(|(_, r)| r.start <= want.start && want.end <= r.end),
                                "{want:?} not in {in_words:?} of {text:?}"
                            );
                        }
                        if masked.is_empty() {
                            assert_eq!(found, [], "{text:?}");
                            assert_eq!(mask(&text), text);
                        } else {
                            assert_eq!(mask(&text), format!("{before}{HIDDEN}{after}"), "{text:?}");
                            hidden += 1;
                        }
                        if masked.is_empty() && inside.is_empty() {
                            assert_eq!(holds_secret(&text), None, "{text:?}");
                            plain += 1;
                        } else {
                            assert_eq!(holds_secret(&text), Some(Shape::HostToken), "{text:?}");
                            refused += 1;
                        }
                    }
                }
            }
        }
    }
    // Both sides of each bound are asked: the five places before a prefix
    // that end a word, with 16 to 40 after it, are hidden; those and the
    // three inside a word, with 20 to 40 after it, are refused.
    let kinds = 6 * 4 * 6;
    assert_eq!(hidden, kinds * 5 * 25);
    assert_eq!(refused, kinds * (5 * 25 + 3 * 21));
    assert_eq!(hidden + plain + kinds * 3 * 21, kinds * 8 * 41);
}

#[test]
fn a_cut_block_does_not_run_into_the_next_one() {
    let body = "TWFkZVVwS2V5Qm9keUxpbmVPbmVNYWRlVXBLZXlCb2R5";
    let text = format!(
        "-----BEGIN RSA PRIVATE KEY-----\n{body}\nsaid between\n\
         -----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----"
    );
    assert_eq!(mask(&text), format!("{HIDDEN}\nsaid between\n{HIDDEN}"));
}

/// Two blocks written one after the other with no character between stay
/// two spans: the merge joins spans that overlap, never two that merely
/// touch. The mask cannot tell the cases apart (both halves go), so the
/// spans are what pin it.
#[test]
fn two_touching_private_key_blocks_stay_two_spans() {
    let one = r#"-----BEGIN PRIVATE KEY-----\nTWFkZVVwS2V5\n-----END PRIVATE KEY-----"#;
    let text = format!("{one}{one}");
    assert_eq!(
        find(&text),
        vec![
            (Shape::PrivateKey, 0..one.len()),
            (Shape::PrivateKey, one.len()..text.len()),
        ]
    );
}

/// The run is a JWT up to its last base64 character: a trailing dot that
/// stands inside the word does not join the span, and does not make the
/// token an empty-part one either.
#[test]
fn a_jwt_with_a_trailing_dot_loses_only_the_dot() {
    let jwt = secret_samples()
        .into_iter()
        .find(|s| s.shape == Shape::Jwt)
        .map(|s| s.value)
        .unwrap_or_default();
    assert!(!jwt.is_empty(), "the corpus lost its JWT");
    let text = format!("token {jwt}.");
    assert_eq!(find(&text), vec![(Shape::Jwt, 6..6 + jwt.len())]);
    assert_eq!(mask(&text), format!("token {HIDDEN}."));
}

/// A dotted run with a part of nothing in it is no token.
#[test]
fn a_dotted_run_with_an_empty_part_is_no_jwt() {
    let text = "made up eyJabcdefgh..U2FsdGVkZ2V0 here";
    assert_eq!(find(text), []);
    assert_eq!(mask(text), text);
}

/// The head is a head at ten characters, not before: nine is prose, ten is
/// a token.
#[test]
fn a_jwt_head_shorter_than_ten_is_no_token_and_ten_is() {
    let short = "made up eyJAb1Cd2.x1.y2 here";
    assert_eq!(find(short), []);
    assert_eq!(mask(short), short);
    let long = "made up eyJAb1Cd2E.x1.y2 here";
    let found = find(long);
    assert_eq!(found, vec![(Shape::Jwt, 8..8 + "eyJAb1Cd2E.x1.y2".len())]);
    assert!(!mask(long).contains("eyJAb1Cd2E"));
}

/// A dotted run reads as a JWT only when some part after the head carries a
/// digit or a capital: `eyJabcdefgh.example.com` is a host, and the words
/// between the dots are what tell the two. The head is not its own witness:
/// `eyJ` carries a capital of its own.
#[test]
fn a_lowercase_dotted_run_is_a_host_and_no_jwt() {
    let text = "see eyJabcdefgh.example.com now";
    assert_eq!(find(text), []);
    assert_eq!(mask(text), text);
    // The kept case proves the reading is on ANY part after the head, not
    // the last one alone and not every one: the last part here is base64 of
    // letters only, so the digit and capital witness sits in the middle
    // part by itself. A check of the last part only, or a demand that every
    // part carry the witness, loses this token here.
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.signaturecheck";
    let found = find(jwt);
    assert_eq!(found, vec![(Shape::Jwt, 0..jwt.len())]);
}

/// A PGP block writes BLOCK after the words, at both ends: the label runs to
/// the hyphens that close it, and no ` BLOCK-----` stands after the mask.
#[test]
fn a_pgp_block_hides_its_label_tails() {
    let body = "TWFkZVVwS2V5Qm9keUxpbmVPbmVNYWRlVXBLZXlCb2R5";
    let text = format!(
        "-----BEGIN PGP PRIVATE KEY BLOCK-----\n{body}\n-----END PGP PRIVATE KEY BLOCK-----\n"
    );
    let masked = mask(&text);
    assert_eq!(masked, format!("{HIDDEN}\n"));
    assert!(!masked.contains("BLOCK-----"), "{masked}");
}

/// The old encrypted PEM has headers before the blank line that parts it
/// from the body, and no END line: all of it is the block's.
#[test]
fn an_encrypted_pem_without_end_hides_its_headers_and_body() {
    let body = "U2FsdGVkX19mYWRlLXVwLWtleQ==";
    let text = format!(
        "-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,0123456789ABCDEF0123456789ABCDEF\n\n{body}\n{body}\n(cut)"
    );
    assert_eq!(mask(&text), format!("{HIDDEN}\n(cut)"));
}

/// Body lines carry a log prefix: a line is key text when it holds a run of
/// base64 long enough for a body line, prefix aside.
#[test]
fn a_log_prefixed_key_body_goes_with_the_block() {
    let body = "TWFkZVVwS2V5Qm9keUxpbmVPbmVNYWRlVXBLZXlCb2R5";
    let text = format!(
        "-----BEGIN PRIVATE KEY-----\n2026-12-03 12:00:01 INFO {body}\n2026-12-03 12:00:02 INFO {body}\n(cut)"
    );
    assert_eq!(mask(&text), format!("{HIDDEN}\n(cut)"));
}
