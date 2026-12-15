//! Releases: the names of their files, industry's own key, and `bootstrap`.
//! The check of a signature with a given key is provision's, and its tests
//! are there (provision's tests/it/release.rs).

use crate::common::line;
use std::path::Path;

use industry_host::{PUBLIC_KEY, verify};
use industry_host::{bootstrap_install_steps as install_steps, init_command};
use provision::layout::{
    annex_files, annex_requires, arch, files, is_key, tehas_front, tehas_tarball,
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
fn tehas_s_files_follow_its_release_names() {
    assert_eq!(tehas_tarball("v2.1.0"), "tehas-v2.1.0-linux-x86_64.tar.gz");
    assert_eq!(tehas_front("v2.1.0"), "tehas-front-v2.1.0-linux-x86_64");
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

/// The key `verify` holds a release to reads as a minisign public key.
#[test]
fn the_release_key_is_a_key() {
    assert!(is_key(PUBLIC_KEY));
}

#[test]
fn obeya_files_follow_its_release_names() {
    assert_eq!(
        annex_files("tehas-obeya", "v0.1.0", "x86_64"),
        [
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.sha256",
            "tehas-obeya-v0.1.0-linux-x86_64.tar.gz.minisig",
        ]
    );
}

/// One declaration per tag, not per architecture: the file Obeya's release
/// workflow writes from `tehas-obeya requires --json`, and its signature.
#[test]
fn obeya_requires_follow_its_release_names() {
    assert_eq!(
        annex_requires("tehas-obeya", "v0.1.0"),
        [
            "tehas-obeya-v0.1.0-requires.json",
            "tehas-obeya-v0.1.0-requires.json.minisig",
        ]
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
    )
    .unwrap();
    for s in &steps {
        assert!(s.env.is_empty() && s.stdin.is_none(), "{}", s.what);
        assert!(
            !line(s).args.iter().any(|a| a.contains("TOKEN")),
            "{}",
            s.what
        );
    }
    let lines: Vec<String> = steps
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        lines,
        [
            "scp -q /tmp/d/industry-v0.2.0-linux-x86_64.tar.gz root@factory-host:/tmp/industry-v0.2.0.tar.gz",
            "ssh root@factory-host sudo tar -xzf /tmp/industry-v0.2.0.tar.gz -C /usr/local/bin \
             industry industry-gateway industry-workshop industry-mcp industry-millwright",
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
    )
    .unwrap();
    assert!(with.iter().any(|s| line(s).args.join(" ")
        == "-q answers.toml root@factory-host:/tmp/industry-preseed.toml"));
}

/// A file of the repository, from this crate.
fn repo_file(path: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path),
    )
    .unwrap()
}

fn sorted(names: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    let mut v: Vec<String> = names.into_iter().map(Into::into).collect();
    v.sort();
    v
}

#[test]
fn the_release_programs_list_reads_and_names_each_program_once() {
    let programs = industry_host::programs().unwrap();
    let names = sorted(programs.iter().map(|(p, _)| *p));
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(names, unique, "a program named twice");
    assert!(programs.iter().any(|(p, _)| *p == "industry"));
}

/// The upgrade puts in place every program of the release a host runs, and
/// no other: a program packed for a host is never left out of an upgrade.
#[test]
fn the_upgrade_puts_in_place_the_programs_the_release_gives_a_host() {
    assert_eq!(
        sorted(industry_host::upgrade::programs().unwrap()),
        sorted(industry_host::host_programs().unwrap()),
    );
}

/// The packer stages each program of the list, by the name the list gives.
#[test]
fn the_packer_stages_the_programs_of_the_list() {
    let script = repo_file("scripts/pack-release.sh");
    let staged = sorted(script.lines().filter_map(|l| {
        let l = l.trim();
        l.starts_with("install -m 0755 ")
            .then(|| l.rsplit_once("\"$stage/")?.1.strip_suffix('"'))
            .flatten()
    }));
    let listed = sorted(
        industry_host::programs()
            .unwrap()
            .into_iter()
            .map(|(p, _)| p),
    );
    assert_eq!(staged, listed);
    assert!(
        script.contains("crates/industry/src/release-programs"),
        "the packer reads the list it packs by"
    );
}

/// `deploy/install` runs on a host before industry is there, so it carries
/// its own copy of the host's programs: this holds it to the list.
#[test]
fn the_install_script_installs_the_programs_of_a_host() {
    let install = repo_file("deploy/install");
    let line = install
        .lines()
        .find_map(|l| l.strip_prefix("PROGRAMS=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("a PROGRAMS line in deploy/install");
    assert_eq!(line, industry_host::host_programs().unwrap().join(" "));
}

/// The programs the host's own code runs or pushes into the workshop's
/// container from the host are programs the release gives a host: a name
/// added there and not to the list would be neither installed nor upgraded.
#[test]
fn the_programs_the_host_runs_are_in_the_list() {
    let host = industry_host::host_programs().unwrap();
    for p in &service_containers::workshop::PROGRAMS {
        assert!(host.contains(p), "{p} is not a host program of the list");
    }
}

/// The programs of 2.0.2's list that its upgrade puts on a host, in order.
pub fn host_programs_of_2_0() -> Vec<String> {
    fixture("release-programs-2.0")
        .lines()
        .filter_map(|l| l.strip_suffix(" host"))
        .map(str::to_owned)
        .collect()
}

/// The upgrade of 2.0 installs every host program its own list names from
/// the release it moves to, and stops when one is not there (#2868).
#[test]
fn the_release_carries_every_host_program_of_the_last_2_0_release() {
    let packed: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    let of_2_0 = host_programs_of_2_0();
    assert!(of_2_0.iter().any(|p| p == "industry"), "{of_2_0:?}");
    for p in of_2_0 {
        assert!(
            packed.contains(&p.as_str()),
            "{p} is not in the release, and an upgrade from 2.0 installs it"
        );
    }
}

/// A stub of a program that is gone is in the release and on no host:
/// neither installed nor upgraded, and taken away where an older industry
/// put it.
#[test]
fn a_program_that_is_gone_is_no_hosts() {
    let gone: Vec<&str> = industry_host::programs()
        .unwrap()
        .into_iter()
        .filter(|(_, g)| *g == industry_host::Goes::Gone)
        .map(|(p, _)| p)
        .collect();
    assert_eq!(gone, ["industry-wizard"]);
    let host = industry_host::host_programs().unwrap();
    let r = testing::TestDir::new("industry-gone");
    let l = provision::layout::Layout::under(&r);
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in gone {
        assert!(!host.contains(&p), "{p}");
        std::fs::write(l.bin().join(p), "a stub").unwrap();
        industry_host::init::take_away_left_behind(&l, &host, &mut |_| {});
        assert!(!l.bin().join(p).exists(), "{p} stays on the host");
    }
}
