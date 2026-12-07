//! Obeya's access and the door's key table print `Secret(..)` in place
//! of a key (G10, N8-3), and the table opens on each sample whole.

use redact::secret_samples;
use workshop_sync::obeya::{AnnexKeys, ObeyaAccess};

#[test]
fn obeya_s_access_prints_no_key() {
    for s in secret_samples() {
        let a = ObeyaAccess::new("https://obeya.example.org".into(), s.value.clone());
        let shown = format!("{a:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(shown.contains("Secret(..)"), "{shown}");
        assert_eq!(a.key(), s.value);
    }
}

#[test]
fn the_door_s_key_table_prints_no_key_and_admits_each_sample() {
    // #2311: what the access's own check held on these samples, the
    // door's table holds now.
    for s in secret_samples() {
        let keys = AnnexKeys::new().with_key("obeya".into(), s.value.clone());
        let shown = format!("{keys:?}");
        assert!(!shown.contains(&s.value), "{shown}");
        assert!(keys.admits(Some("obeya"), Some(&s.value)));
    }
}
