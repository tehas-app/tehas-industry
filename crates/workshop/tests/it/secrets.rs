//! The workshop's holders of a key print `Secret(..)` in its place: a
//! sender's key (G10, N8-2 and N8-3).

use std::collections::BTreeSet;

use redact::{Secret, secret_samples};
use workshop::web::Sender;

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
