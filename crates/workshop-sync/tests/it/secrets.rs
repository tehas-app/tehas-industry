//! Obeya's access prints `Secret(..)` in place of its key (G10, N8-3).

use redact::secret_samples;
use workshop_sync::obeya::ObeyaAccess;

#[test]
fn obeya_s_access_prints_no_key() {
    for s in secret_samples() {
        let a = ObeyaAccess::new("https://obeya.example.org".into(), s.value.clone());
        let shown = format!("{a:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert!(a.admits(Some(&s.value)));
        assert_eq!(a.key(), s.value);
    }
}
