//! `industry-fleet init-keys`: one key per industry, made once, private,
//! outside the repository.

use crate::common;

use std::os::unix::fs::PermissionsExt;

use common::{Host, TARGET, host};
use fleet::approval::{self, KEY_LEN, Made, Plan};
use testing::TestDir;

fn mode(p: &std::path::Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_made_key_is_32_private_bytes_and_a_second_call_keeps_it() {
    let dir = TestDir::new("fleet-init-keys");
    let repo = dir.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let keys_dir = approval::key_dir(&dir.join("config"));
    let made = approval::init_key(&keys_dir, "tehas", Some(&repo)).unwrap();
    let file = approval::key_file(&keys_dir, "tehas");
    assert_eq!(made, Made::Made(file.clone()));
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes.len(), KEY_LEN);
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&keys_dir), 0o700);
    assert!(!file.starts_with(&repo));
    assert_eq!(
        approval::init_key(&keys_dir, "tehas", Some(&repo)).unwrap(),
        Made::Kept(file.clone())
    );
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert!(approval::load_key(&keys_dir, "tehas", Some(&repo)).is_ok());
}

#[test]
fn each_industry_gets_its_own_key() {
    let dir = TestDir::new("fleet-init-keys-two");
    let keys_dir = approval::key_dir(&dir);
    approval::init_key(&keys_dir, "tehas", None).unwrap();
    approval::init_key(&keys_dir, "acme", None).unwrap();
    let a = std::fs::read(approval::key_file(&keys_dir, "tehas")).unwrap();
    let b = std::fs::read(approval::key_file(&keys_dir, "acme")).unwrap();
    assert_ne!(a, b);
}

#[test]
fn a_key_others_can_read_is_refused_naming_the_path() {
    let dir = TestDir::new("fleet-init-keys-mode");
    let keys_dir = approval::key_dir(&dir);
    approval::init_key(&keys_dir, "tehas", None).unwrap();
    let file = approval::key_file(&keys_dir, "tehas");
    let before = std::fs::read(&file).unwrap();
    for loose in [0o640, 0o604, 0o660, 0o644, 0o610] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(loose)).unwrap();
        for e in [
            approval::init_key(&keys_dir, "tehas", None).unwrap_err(),
            approval::load_key(&keys_dir, "tehas", None).unwrap_err(),
        ] {
            assert!(e.contains(&file.display().to_string()), "{e}");
            assert!(e.contains("chmod 600"), "{e}");
        }
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }
    // A key locked down to read-only is the owner's choice, and taken.
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o400)).unwrap();
    assert!(approval::load_key(&keys_dir, "tehas", None).is_ok());
    assert_eq!(
        approval::init_key(&keys_dir, "tehas", None).unwrap(),
        Made::Kept(file)
    );
}

#[test]
fn a_key_with_special_bits_is_refused() {
    let dir = TestDir::new("fleet-init-keys-special");
    let keys_dir = approval::key_dir(&dir);
    approval::init_key(&keys_dir, "tehas", None).unwrap();
    let file = approval::key_file(&keys_dir, "tehas");
    // A key's file holds bytes and never runs: the setuid, setgid and
    // sticky bits are refused, though the low nine bits read private.
    for special in [0o4600, 0o2600, 0o1600, 0o4700] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(special)).unwrap();
        let e = approval::load_key(&keys_dir, "tehas", None).unwrap_err();
        assert!(e.contains(&file.display().to_string()), "{e}");
        assert!(e.contains("chmod 600"), "{e}");
    }
}

#[test]
fn a_loose_key_stops_the_commit_before_any_command_runs() {
    let dir = TestDir::new("fleet-init-keys-first");
    let keys_dir = approval::key_dir(&dir);
    approval::init_key(&keys_dir, "tehas", None).unwrap();
    let file = approval::key_file(&keys_dir, "tehas");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    let h = Host::default();
    let plan = Plan {
        industry: "tehas".to_owned(),
        ..Plan::default()
    };
    let e = approval::commit(&h, TARGET, &host(), &plan, &keys_dir, None, 0).unwrap_err();
    assert!(e.contains(&file.display().to_string()), "{e}");
    assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    // So does a missing one, naming the step that makes it.
    let e = approval::commit(
        &h,
        TARGET,
        &host(),
        &Plan {
            industry: "acme".to_owned(),
            ..Plan::default()
        },
        &keys_dir,
        None,
        0,
    )
    .unwrap_err();
    assert!(e.contains("init-keys acme"), "{e}");
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn a_key_inside_the_repository_is_refused() {
    let dir = TestDir::new("fleet-init-keys-repo");
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    let keys_dir = dir.join("keys");
    let e = approval::init_key(&keys_dir, "tehas", Some(&dir)).unwrap_err();
    assert!(e.contains("inside the repository"), "{e}");
    assert!(!approval::key_file(&keys_dir, "tehas").exists());
    assert_eq!(approval::key_repository(&keys_dir), Some(dir.to_path_buf()));
}

#[test]
fn a_name_that_is_not_an_industry_is_refused() {
    let dir = TestDir::new("fleet-init-keys-name");
    let keys_dir = approval::key_dir(&dir);
    for bad in ["", "../x", "Tehas", "-x", "a/b"] {
        assert!(approval::init_key(&keys_dir, bad, None).is_err(), "{bad:?}");
    }
    assert!(!keys_dir.exists());
}

#[test]
fn a_short_key_is_refused() {
    let dir = TestDir::new("fleet-init-keys-short");
    let keys_dir = common::key_in(&dir, "tehas", &[1; 16]);
    let e = approval::load_key(&keys_dir, "tehas", None).unwrap_err();
    assert!(e.contains("32-byte"), "{e}");
}
