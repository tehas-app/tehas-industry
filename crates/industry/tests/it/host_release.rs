//! Releases: the names of their files, their signatures, and `bootstrap`.

use std::path::Path;

use industry::host::bootstrap::{init_command, install_steps};
use industry::host::release::{
    arch, files, is_key, obeya_files, verify, verify_obeya, verify_with,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn arch_maps_uname() {
    assert_eq!(arch("x86_64\n").unwrap(), "x86_64");
    assert_eq!(arch("aarch64").unwrap(), "aarch64");
    assert_eq!(arch("arm64").unwrap(), "aarch64");
    assert!(arch("riscv64").is_err());
}

#[test]
fn files_follow_the_release_names() {
    assert_eq!(
        files("v0.2.0", "aarch64"),
        [
            "industry-v0.2.0-linux-aarch64.tar.gz",
            "industry-v0.2.0-linux-aarch64.tar.gz.sha256",
            "industry-v0.2.0-linux-aarch64.tar.gz.minisig",
        ]
    );
}

#[test]
fn verify_accepts_our_signature() {
    let key = fixture("test-key.pub");
    let data = fixture("release.txt");
    let sig = fixture("release.txt.minisig");
    verify_with(
        &key,
        data.as_bytes(),
        &sig,
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap();
    assert!(
        verify_with(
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
        verify_with(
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
    let e = verify_with(
        &fixture("test-key.pub"),
        fixture("release.txt").as_bytes(),
        &fixture("other.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("tehas v0.10.0 install"), "{e}");
}

#[test]
fn the_release_key_is_not_the_test_key() {
    let e = verify(
        fixture("release.txt").as_bytes(),
        &fixture("release.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    );
    assert!(
        e.is_err(),
        "a file signed by the test key passes only with the test key"
    );
}

#[test]
fn obeya_files_follow_its_release_names() {
    assert_eq!(
        obeya_files("v0.1.0", "x86_64"),
        [
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.sha256",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.minisig",
        ]
    );
}

const OBEYA_FILE: &str = "tehas-obeya-v0.1.0-linux-x86_64.tar.gz";

#[test]
fn verify_obeya_accepts_obeyas_signature_of_that_file_of_that_tag() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    let sig = fixture("obeya-release.txt.minisig");
    verify_obeya(&key, data.as_bytes(), &sig, "v0.1.0", OBEYA_FILE).unwrap();
    assert!(
        verify_obeya(&key, b"something else", &sig, "v0.1.0", OBEYA_FILE).is_err(),
        "other data"
    );
    let e = verify_obeya(
        &key,
        data.as_bytes(),
        &sig,
        "v0.2.0",
        "tehas-obeya-v0.2.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("not as \"tehas-obeya v0.2.0"), "{e}");
    let e = verify_obeya(
        &key,
        data.as_bytes(),
        &sig,
        "v0.1.0",
        "tehas-obeya-v0.1.0-linux-aarch64.tar.gz",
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
        "v0.1.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("industry v0.1.0"), "{e}");
    // Obeya's signature is not industry's, whatever the key.
    let e = verify_with(
        &key,
        data.as_bytes(),
        &fixture("obeya-release.txt.minisig"),
        "v0.1.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("tehas-obeya v0.1.0"), "{e}");
    // Industry's key does not hold for Obeya's signature.
    assert!(
        verify_obeya(
            &fixture("test-key.pub"),
            data.as_bytes(),
            &fixture("obeya-release.txt.minisig"),
            "v0.1.0",
            OBEYA_FILE,
        )
        .is_err()
    );
}

#[test]
fn is_key_tells_a_public_key() {
    assert!(is_key(&fixture("obeya-test-key.pub")));
    assert!(is_key(release_key()));
    assert!(!is_key("a placeholder\n"));
    assert!(!is_key(""));
    assert!(!is_key(&fixture("obeya-release.txt.minisig")));
}

fn release_key() -> &'static str {
    industry::host::release::PUBLIC_KEY
}

#[test]
fn bootstrap_never_puts_a_secret_in_argv() {
    let steps = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        None,
    );
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        assert!(!s.args.iter().any(|a| a.contains("TOKEN")), "{}", s.what);
    }
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", s.program, s.args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/industry-v0.2.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v0.2.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/bin \
             industry industry-gateway industry-workshop industry-mcp industry-millwright \
             industry-concierge industry-wizard industry-patrol",
            "ssh root@factory-host sudo install -d -m 0755 /usr/local/share/industry",
            "ssh root@factory-host sudo rm -rf /usr/local/share/industry/skills",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/share/industry skills",
            "ssh root@factory-host rm -f /tmp/industry-v0.2.0.tar.gz",
        ]
    );
}

#[test]
fn bootstrap_runs_init_on_a_terminal() {
    assert_eq!(
        init_command("root@factory-host", None).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init"
    );
    assert_eq!(
        init_command("root@factory-host", Some("/tmp/industry-preseed.toml")).join(" "),
        "-t root@factory-host sudo /usr/local/bin/industry init --preseed /tmp/industry-preseed.toml"
    );
    let with = install_steps(
        "root@factory-host",
        "v0.2.0",
        "x86_64",
        Path::new("/tmp/d"),
        Some(Path::new("answers.toml")),
    );
    assert!(with.iter().any(
        |s| s.args.join(" ") == "-q answers.toml root@factory-host:/tmp/industry-preseed.toml"
    ));
}

/// `industry version` prints this, and industry-fleet reads it over ssh as
/// the host's release, so it must be a tag `settings::is_tag` takes.
#[test]
fn the_version_command_prints_the_release_tag() {
    let tag = industry::host::release::tag();
    assert_eq!(tag, format!("v{}", env!("CARGO_PKG_VERSION")));
    assert!(settings::is_tag(&tag), "{tag}");
}
