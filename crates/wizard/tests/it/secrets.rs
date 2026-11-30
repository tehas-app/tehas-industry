//! The wizard's holders of a read token print `Secret(..)` in its place:
//! the typed token and the workshop's answer that carries it (G10, N8-2).

use redact::secret_samples;
use serde_json::json;
use wizard::{Answer, ReadToken, Secret};

#[test]
fn a_read_token_prints_no_value() {
    for s in secret_samples() {
        let t = ReadToken {
            token: Secret::new(s.value.clone()),
            expires: 1,
        };
        let shown = format!("{t:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert_eq!(t.token.expose(), s.value);
    }
}

#[test]
fn an_answer_that_carries_a_token_prints_no_value() {
    for s in secret_samples() {
        let a = Answer {
            status: 200,
            body: json!({"token": s.value, "expires": 1, "expires_at": "2027-01-15T08:00:00Z"}),
        };
        for shown in [format!("{a:?}"), format!("{a:#?}")] {
            assert!(!shown.contains(&s.value), "{shown}");
            assert!(shown.contains("Secret(..)"), "{shown}");
            assert!(shown.contains("2027-01-15T08:00:00Z"), "{shown}");
        }
        // The body itself is untouched: the wire is what it was.
        assert_eq!(a.body["token"], json!(s.value));
    }
}

#[test]
fn an_answer_with_no_token_prints_its_body() {
    let a = Answer {
        status: 400,
        body: json!({"error": "the body is not a JSON object"}),
    };
    let shown = format!("{a:?}");
    assert!(shown.contains("the body is not a JSON object"), "{shown}");
    assert!(!shown.contains("Secret(..)"), "{shown}");
}
