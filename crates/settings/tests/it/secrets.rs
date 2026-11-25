//! A secret's file is read only by its mode, and the helpers for keys and
//! ids: hex, the constant-time compare and random ids.

use std::os::unix::fs::PermissionsExt;

use settings::secrets::{group_mode_ok, hex, random_id, same, secret};
use testing::TestDir;

#[test]
fn hex_is_lowercase_pairs() {
    assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    assert_eq!(hex(&[]), "");
}

#[test]
fn same_compares_whole_values() {
    assert!(same(b"key", b"key"));
    assert!(!same(b"key", b"kez"));
    assert!(!same(b"key", b"key2"));
    assert!(!same(b"", b"k"));
    assert!(same(b"", b""));
}

#[test]
fn random_ids_are_hex_and_differ() {
    let (a, b) = (random_id().unwrap(), random_id().unwrap());
    assert_eq!(a.len(), 64);
    assert!(
        a.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_ne!(a, b);
}

#[test]
fn secret_wants_mode_600_and_a_value() {
    let dir = TestDir::new("settings-secret");
    let f = dir.join("s");
    std::fs::write(&f, " v\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(secret(&f).unwrap(), "v");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
    let e = secret(&f).unwrap_err();
    assert!(e.ends_with("a secret's file must be mode 600"), "{e}");

    std::fs::write(&f, "\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(secret(&f).unwrap_err().ends_with(": empty"));
}

#[test]
fn group_secrets_may_be_roots_and_640() {
    assert!(group_mode_ok(0o100600, 1000));
    assert!(group_mode_ok(0o100640, 0));
    assert!(!group_mode_ok(0o100640, 1000));
    assert!(!group_mode_ok(0o100644, 0));
}
