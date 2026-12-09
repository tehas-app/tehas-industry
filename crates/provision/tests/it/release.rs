//! The signature of a release file, industry's and Obeya's: the signature
//! holds for its key, and its trusted comment names that product's file of
//! that tag.

use std::path::Path;

use provision::{
    layout::is_key, layout::sum_matches, layout::verify_industry, layout::verify_signed,
};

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
/// The word an annex's recipe gives [`verify_signed`] for Obeya: the program
/// its release workflow signs. The registry holds it; a test may name it.
const OBEYA_PROGRAM: &str = "tehas-obeya";

#[test]
fn verify_signed_accepts_obeyas_signature_of_that_file_of_that_tag() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    let sig = fixture("obeya-release.txt.minisig");
    verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        OBEYA_PROGRAM,
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap();
    assert!(
        verify_signed(
            &key,
            b"something else",
            &sig,
            OBEYA_PROGRAM,
            "v1.0.0",
            OBEYA_FILE
        )
        .is_err(),
        "other data"
    );
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        OBEYA_PROGRAM,
        "v2.0.0",
        "tehas-obeya-v2.0.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("not as \"tehas-obeya v2.0.0"), "{e}");
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        OBEYA_PROGRAM,
        "v1.0.0",
        "tehas-obeya-v1.0.0-linux-aarch64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("signed as"), "another architecture's file: {e}");
}

#[test]
fn verify_signed_refuses_industrys_files_and_industry_refuses_obeyas() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    // Obeya's key, the trusted comment industry's.
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &fixture("obeya-as-industry.txt.minisig"),
        OBEYA_PROGRAM,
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
        verify_signed(
            &fixture("test-key.pub"),
            data.as_bytes(),
            &fixture("obeya-release.txt.minisig"),
            OBEYA_PROGRAM,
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

/// `sha256sum`'s line for `file`, of `data`.
fn sum_line(file: &str, data: &[u8]) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {file}\n")
}

#[test]
fn sum_matches_takes_sha256sums_line_of_that_file_alone() {
    let data = b"a tarball";
    sum_matches(sum_line(OBEYA_FILE, data).as_bytes(), OBEYA_FILE, data).unwrap();
    let e = sum_matches(
        sum_line(OBEYA_FILE, b"another").as_bytes(),
        OBEYA_FILE,
        data,
    )
    .unwrap_err();
    assert_eq!(
        e,
        format!("{OBEYA_FILE}: its SHA-256 is not the one {OBEYA_FILE}.sha256 names")
    );
    let good = sum_line(OBEYA_FILE, data);
    let hex = &good[..64];
    let malformed =
        format!("{OBEYA_FILE}.sha256 is not the line sha256sum writes for {OBEYA_FILE}");
    for bad in [
        String::new(),
        format!("{hex}\n"),
        good.trim_end().to_owned(),
        format!("{hex} {OBEYA_FILE}\n"),
        format!("{hex} *{OBEYA_FILE}\n"),
        format!("{hex}  {OBEYA_FILE}\r\n"),
        format!("{good}{good}"),
        format!("{}  {OBEYA_FILE}\n", hex.to_uppercase()),
        format!("{hex}  other.tar.gz\n"),
    ] {
        let e = sum_matches(bad.as_bytes(), OBEYA_FILE, data).unwrap_err();
        assert!(e.starts_with(&malformed), "{bad:?}: {e}");
    }
    let e = sum_matches(b"\xff\xfe\n", OBEYA_FILE, data).unwrap_err();
    assert!(e.starts_with(&malformed), "{e}");
}
