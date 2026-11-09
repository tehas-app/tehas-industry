//! Releases: the names of their files, their signatures, and `bootstrap`.

use std::path::Path;

use industry::host::bootstrap::{download, init_command, install_steps};
use industry::host::release::{arch, files, verify, verify_with};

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
fn download_uses_the_laptops_gh() {
    let s = download("v0.2.0", "x86_64", Path::new("/tmp/d"));
    assert_eq!(s.program, "gh");
    assert_eq!(
        s.args.join(" "),
        "release download v0.2.0 -R tehas-app/tehas-industry -D /tmp/d --clobber \
-p industry-v0.2.0-linux-x86_64.tar.gz -p industry-v0.2.0-linux-x86_64.tar.gz.sha256 \
-p industry-v0.2.0-linux-x86_64.tar.gz.minisig"
    );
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
