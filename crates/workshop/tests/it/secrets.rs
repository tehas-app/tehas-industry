//! The workshop's holders of a token or a key print `Secret(..)` in its
//! place: the wizard's read token, the answer that carries it and a
//! sender's key (G10, N8-2 and N8-3).

use std::collections::BTreeSet;

use redact::{Secret, secret_samples};
use serde_json::json;
use workshop::web::Sender;
use workshop::wizard_api::{Reply, Token};

#[test]
fn a_read_token_prints_no_value() {
    for s in secret_samples() {
        let t = Token {
            token: Secret::new(s.value.clone()),
            expires_at: "2027-01-15T08:00:00Z".into(),
            expires: 1,
        };
        let shown = format!("{t:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert!(shown.contains("2027-01-15T08:00:00Z"), "{shown}");
        assert_eq!(t.token.expose(), s.value);
    }
}

#[test]
fn a_reply_that_carries_a_token_prints_no_value() {
    for s in secret_samples() {
        let r = Reply {
            status: 200,
            body: json!({"token": s.value, "expires": 1}),
            signed_out: false,
        };
        for shown in [format!("{r:?}"), format!("{r:#?}")] {
            assert!(!shown.contains(&s.value), "{shown}");
            assert!(shown.contains("Secret(..)"), "{shown}");
        }
        assert_eq!(r.body["token"], json!(s.value));
    }
    let r = Reply {
        status: 400,
        body: json!({"error": "no such factory"}),
        signed_out: false,
    };
    let shown = format!("{r:?}");
    assert!(shown.contains("no such factory"), "{shown}");
    assert!(!shown.contains("Secret(..)"), "{shown}");
}

#[test]
fn a_sender_prints_no_key() {
    for s in secret_samples() {
        let sender = Sender {
            name: "release-script".into(),
            key: Secret::new(s.value.clone()),
            factories: BTreeSet::from(["acme".to_owned()]),
        };
        let shown = format!("{sender:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert!(shown.contains("release-script"), "{shown}");
    }
}
