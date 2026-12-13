//! A signed-in person prints `Secret(..)` in place of the token it holds
//! (G10, N8-3).

use redact::secret_samples;
use workshop_auth::Person;

#[test]
fn a_person_prints_no_token() {
    for s in secret_samples() {
        let p = Person::new("someone".into(), s.value.clone());
        let shown = format!("{p:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert!(shown.contains("someone"), "{shown}");
        assert_eq!(p.token(), s.value);
    }
}
