//! Each shape of secret, from the shared corpus: found with its shape, named
//! by `holds_secret`, and masked whole. Every plain line stays as it was.

use redact::{HIDDEN, Shape, find, holds_secret, mask};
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
        assert!(!masked.contains(&s.value), "{shape:?}: {masked}");
    }
}

#[test]
fn a_github_token_is_found() {
    holds(Shape::GithubToken);
}

#[test]
fn a_fine_grained_github_token_is_found() {
    holds(Shape::GithubFineGrained);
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
        Shape::GithubToken,
        Shape::GithubFineGrained,
        Shape::GitlabToken,
        Shape::SlackToken,
        Shape::AwsKeyId,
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
        assert!(!masked.contains(&s.value), "{:?} in {masked}", s.shape);
    }
}

#[test]
fn github_prefixes_are_the_six_and_each_is_a_github_shape() {
    assert_eq!(redact::GITHUB_PREFIXES.len(), 6);
    for p in redact::GITHUB_PREFIXES {
        let token = format!("{p}{}", "Ab1".repeat(8));
        assert!(
            matches!(
                holds_secret(&token),
                Some(Shape::GithubToken | Shape::GithubFineGrained)
            ),
            "{token}"
        );
    }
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
