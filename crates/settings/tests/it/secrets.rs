//! A secret's file is read only by its mode, and the helpers for keys and
//! ids: hex, the constant-time compare and random ids.

use std::os::unix::fs::PermissionsExt;

use settings::secrets::{group_mode_ok, hex, owner_mode_ok, random_id, same, secret};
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
fn secret_refuses_special_bits_and_non_regular_files() {
    let dir = TestDir::new("settings-secret-shape");
    let f = dir.join("s");
    std::fs::write(&f, "v\n").unwrap();
    // A secret's file holds bytes and never runs: setuid, setgid and
    // sticky modes are refused, though their low nine bits read 600.
    for special in [0o4600, 0o2600, 0o1600] {
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(special)).unwrap();
        let e = secret(&f).unwrap_err();
        assert!(e.ends_with("a secret's file must be mode 600"), "{e}");
    }
    // And only a regular file is opened: a directory answers with an
    // error, a FIFO or a socket would wait for a writer forever.
    let d = dir.join("d");
    std::fs::create_dir(&d).unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(secret(&d).unwrap_err().ends_with(": not a regular file"));
    let sock = dir.join("sock");
    std::os::unix::net::UnixListener::bind(&sock).unwrap();
    std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(secret(&sock).unwrap_err().ends_with(": not a regular file"));
}

#[test]
fn group_secrets_may_be_roots_and_640() {
    assert!(group_mode_ok(0o100600, 1000));
    assert!(group_mode_ok(0o100640, 0));
    assert!(!group_mode_ok(0o100640, 1000));
    assert!(!group_mode_ok(0o100644, 0));
    // The special bits ride in with neither rule.
    assert!(!group_mode_ok(0o104600, 1000));
    assert!(!group_mode_ok(0o102640, 0));
    assert!(!group_mode_ok(0o101600, 1000));
}

#[test]
fn owner_modes_are_owner_bits_only() {
    assert!(owner_mode_ok(0o100600));
    assert!(owner_mode_ok(0o100400));
    assert!(owner_mode_ok(0o100700));
    assert!(!owner_mode_ok(0o104600));
    assert!(!owner_mode_ok(0o102600));
    assert!(!owner_mode_ok(0o101600));
    assert!(!owner_mode_ok(0o100640));
    assert!(!owner_mode_ok(0o100604));
}
