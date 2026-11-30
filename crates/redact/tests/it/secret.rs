//! A `Secret` never prints its value.

use redact::Secret;
use redact::secret_samples;

#[test]
fn debug_prints_no_value() {
    for s in secret_samples() {
        let secret = Secret::new(s.value.clone());
        assert_eq!(format!("{secret:?}"), "Secret(..)");
        assert_eq!(format!("{secret:#?}"), "Secret(..)");
        assert_eq!(secret.expose(), s.value);
    }
}

#[test]
fn a_holder_that_derives_debug_prints_no_value() {
    #[derive(Debug, Clone)]
    #[allow(dead_code)]
    struct Holder {
        login: String,
        token: Secret,
    }
    let h = Holder {
        login: "someone".into(),
        token: Secret::new(format!("gho_{}", "made-up".repeat(4))),
    };
    let shown = format!("{:?}", h.clone());
    assert!(
        shown.contains("someone") && shown.contains("Secret(..)"),
        "{shown}"
    );
    assert!(!shown.contains("made-up"), "{shown}");
    assert!(h.token.expose().starts_with("gho_"));
}
