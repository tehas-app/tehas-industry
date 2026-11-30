//! A signed-in person and the wizard's access print `Secret(..)` in place
//! of the token and the key they hold (G10, N8-3).

use redact::secret_samples;
use workshop_auth::{Person, WizardAccess};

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

#[test]
fn the_wizard_s_access_prints_no_key() {
    for s in secret_samples() {
        let a = WizardAccess::new("https://wizard.example.org".into(), s.value.clone());
        let shown = format!("{a:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert!(a.admits(Some(&s.value)));
        assert!(!a.admits(Some("another")));
    }
}
