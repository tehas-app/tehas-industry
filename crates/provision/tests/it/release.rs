//! The signature of a release file, industry's and Obeya's: the signature
//! holds for its key, and its trusted comment names that product's file of
//! that tag.

use std::path::Path;

use provision::layout::release::{is_key, verify_industry, verify_obeya};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn verify_accepts_our_signature() {
    let key = fixture("test-key.pub");
    let data = fixture("release.txt");
    let sig = fixture("release.txt.minisig");
    verify_industry(
        &key,
        data.as_bytes(),
        &sig,
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap();
    assert!(
        verify_industry(
            &key,
            b"something else",
            &sig,
            "v0.1.0",
            "industry-v0.1.0-linux-x86_64.tar.gz"
        )
        .is_err(),
        "other data"
    );
    assert!(
        verify_industry(
            &key,
            data.as_bytes(),
            &sig,
            "v0.2.0",
            "industry-v0.2.0-linux-x86_64.tar.gz"
        )
        .is_err(),
        "a signature of another release"
    );
}

#[test]
fn verify_refuses_another_products_file() {
    let e = verify_industry(
        &fixture("test-key.pub"),
        fixture("release.txt").as_bytes(),
        &fixture("other.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("tehas v0.10.0 install"), "{e}");
}

const OBEYA_FILE: &str = "tehas-obeya-v1.0.0-linux-x86_64.tar.gz";

#[test]
fn verify_obeya_accepts_obeyas_signature_of_that_file_of_that_tag() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    let sig = fixture("obeya-release.txt.minisig");
    verify_obeya(&key, data.as_bytes(), &sig, "v1.0.0", OBEYA_FILE).unwrap();
    assert!(
        verify_obeya(&key, b"something else", &sig, "v1.0.0", OBEYA_FILE).is_err(),
        "other data"
    );
    let e = verify_obeya(
        &key,
        data.as_bytes(),
        &sig,
        "v2.0.0",
        "tehas-obeya-v2.0.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("not as \"tehas-obeya v2.0.0"), "{e}");
    let e = verify_obeya(
        &key,
        data.as_bytes(),
        &sig,
        "v1.0.0",
        "tehas-obeya-v1.0.0-linux-aarch64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("signed as"), "another architecture's file: {e}");
}

#[test]
fn verify_obeya_refuses_industrys_files_and_industry_refuses_obeyas() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    // Obeya's key, the trusted comment industry's.
    let e = verify_obeya(
        &key,
        data.as_bytes(),
        &fixture("obeya-as-industry.txt.minisig"),
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("industry v1.0.0"), "{e}");
    // Obeya's signature is not industry's, whatever the key.
    let e = verify_industry(
        &key,
        data.as_bytes(),
        &fixture("obeya-release.txt.minisig"),
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("tehas-obeya v1.0.0"), "{e}");
    // Industry's key does not hold for Obeya's signature.
    assert!(
        verify_obeya(
            &fixture("test-key.pub"),
            data.as_bytes(),
            &fixture("obeya-release.txt.minisig"),
            "v1.0.0",
            OBEYA_FILE,
        )
        .is_err()
    );
}

#[test]
fn is_key_tells_a_public_key() {
    assert!(is_key(&fixture("obeya-test-key.pub")));
    assert!(is_key(&fixture("test-key.pub")));
    assert!(!is_key("a placeholder\n"));
    assert!(!is_key(""));
    assert!(!is_key(&fixture("obeya-release.txt.minisig")));
}
