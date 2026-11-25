//! Releases: the names of their files, their signatures, and `bootstrap`.

use std::path::Path;

use crate::common::Host;

use industry::host::bootstrap::{init_command, install_steps, put_on_host};
use industry::host::release::{
    self, MAY_DROP, arch, files, is_key, obeya_files, verify, verify_obeya, verify_with,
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
        &[],
        None,
    )
    .unwrap();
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

/// What `tar -tzf` lists for a release: every host program but `without`,
/// the laptop's, and the skills.
fn listing(without: &[&str]) -> String {
    let mut l: Vec<&str> = release::host_programs()
        .unwrap()
        .into_iter()
        .filter(|p| !without.contains(p))
        .collect();
    l.extend(["industry-fleet", "skills/", "skills/millwright/SKILL.md"]);
    l.join("\n") + "\n"
}

/// A downloaded release of `tag` in a directory of its own, and a host whose
/// `tar -tzf` lists `listed`.
fn downloaded(tag: &str, listed: &str) -> (testing::TestDir, Host) {
    let d = testing::TestDir::new("industry-bootstrap");
    let [tarball, _, sig] = release::files(tag, "x86_64");
    std::fs::write(d.join(tarball), "a tarball").unwrap();
    std::fs::write(d.join(sig), "a signature").unwrap();
    let h = Host::default();
    h.answer("tar -tzf", 0, listed);
    (d, h)
}

fn signed(_: &[u8], _: &str, _: &str, _: &str) -> Result<(), String> {
    Ok(())
}

/// Puts `tag` on the host, and gives back the programs the host's tar was
/// named, and what was said.
fn put(tag: &str, listed: &str) -> (Vec<String>, Vec<String>) {
    let (d, h) = downloaded(tag, listed);
    let mut said = Vec::new();
    put_on_host(
        &h,
        "root@factory-host",
        tag,
        "x86_64",
        &d,
        None,
        signed,
        &mut |s: &str| said.push(s.to_owned()),
    )
    .unwrap();
    let calls = h.calls.borrow();
    let line = calls
        .iter()
        .find(|c| c.contains("-C /usr/local/bin"))
        .unwrap_or_else(|| panic!("{calls:#?}"));
    let named = line
        .split(' ')
        .skip_while(|a| *a != "/usr/local/bin")
        .skip(1)
        .map(str::to_owned)
        .collect();
    (named, said)
}

#[test]
fn bootstrap_leaves_out_what_a_later_major_release_dropped() {
    let (named, said) = put("v2.0.0", &listing(&MAY_DROP));
    for p in MAY_DROP {
        assert!(!named.iter().any(|n| n == p), "{p}: {named:?}");
        assert!(
            said.iter()
                .any(|l| l.starts_with(&format!("v2.0.0 has no {p}:"))),
            "{said:#?}"
        );
    }
    assert!(named.iter().any(|n| n == "industry-wizard"), "{named:?}");
}

#[test]
fn bootstrap_leaves_out_only_the_one_dropped() {
    let (named, _) = put("v2.0.0", &listing(&["industry-patrol"]));
    assert!(named.iter().any(|n| n == "industry-concierge"), "{named:?}");
    assert!(!named.iter().any(|n| n == "industry-patrol"), "{named:?}");
}

#[test]
fn bootstrap_still_names_every_other_program_the_release_lacks() {
    // A listing with nothing but the two: the rest is still named, so tar
    // fails on the host rather than leaving them out.
    let (named, _) = put("v2.0.0", "industry-concierge\nindustry-patrol\n");
    for p in release::host_programs().unwrap() {
        assert!(named.iter().any(|n| n == p), "{p}: {named:?}");
    }
}

#[test]
fn a_1_x_release_may_drop_nothing() {
    let (named, said) = put("v1.0.2", &listing(&["industry-patrol"]));
    assert!(named.iter().any(|n| n == "industry-patrol"), "{named:?}");
    assert!(!said.iter().any(|l| l.contains("has no")), "{said:#?}");
}

#[test]
fn a_dotted_name_counts_as_there() {
    let mut l = listing(&MAY_DROP);
    l.push_str("./industry-concierge\n./industry-patrol\n");
    let (named, _) = put("v2.0.0", &l);
    for p in MAY_DROP {
        assert!(named.iter().any(|n| n == p), "{p}: {named:?}");
    }
}

#[test]
fn a_directory_of_a_programs_name_stops_before_the_copy() {
    for entry in ["industry-patrol/", "./industry-concierge/bin"] {
        let mut l = listing(&MAY_DROP);
        l.push_str(entry);
        l.push('\n');
        let (d, h) = downloaded("v2.0.0", &l);
        let e = put_on_host(
            &h,
            "root@factory-host",
            "v2.0.0",
            "x86_64",
            &d,
            None,
            signed,
            &mut |_: &str| {},
        )
        .unwrap_err();
        assert!(e.contains("is a directory"), "{entry}: {e}");
        assert!(
            !h.ran("scp") && !h.ran("ssh"),
            "{entry}: {:#?}",
            h.calls.borrow()
        );
    }
}

#[test]
fn only_a_release_of_major_2_or_later_may_drop() {
    let none = |_: &str| false;
    for tag in ["v2.0.0", "v2.0.0-beta.1", "v10.0.0"] {
        assert_eq!(release::dropped(tag, none), MAY_DROP, "{tag}");
    }
    for tag in ["v1.99.0", "v1.0.2", "2.0.0", "vX", "v+2.0.0", "v", ""] {
        assert!(release::dropped(tag, none).is_empty(), "{tag}");
    }
    assert!(release::dropped("v2.0.0", |_| true).is_empty());
}

#[test]
fn a_listing_that_fails_stops_before_the_copy() {
    let (d, h) = downloaded("v2.0.0", "");
    h.answer("tar -tzf", 2, "");
    let e = put_on_host(
        &h,
        "root@factory-host",
        "v2.0.0",
        "x86_64",
        &d,
        None,
        signed,
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("tar -tzf"), "{e}");
    assert!(!h.ran("scp") && !h.ran("ssh"), "{:#?}", h.calls.borrow());
}

#[test]
fn the_listing_comes_after_the_signature_check() {
    let (d, h) = downloaded("v2.0.0", &listing(&[]));
    let refused =
        |_: &[u8], _: &str, _: &str, _: &str| Err("the signature does not hold".to_owned());
    let e = put_on_host(
        &h,
        "root@factory-host",
        "v2.0.0",
        "x86_64",
        &d,
        None,
        refused,
        &mut |_: &str| {},
    )
    .unwrap_err();
    assert!(e.contains("does not hold"), "{e}");
    assert!(h.calls.borrow().is_empty(), "{:#?}", h.calls.borrow());
    let (named, _) = put("v2.0.0", &listing(&[]));
    assert_eq!(named, release::host_programs().unwrap());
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
        &[],
        Some(Path::new("answers.toml")),
    )
    .unwrap();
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
    let programs = industry::host::release::programs().unwrap();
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
        sorted(industry::host::upgrade::programs().unwrap()),
        sorted(industry::host::release::host_programs().unwrap()),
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
        industry::host::release::programs()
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
    assert_eq!(
        line,
        industry::host::release::host_programs().unwrap().join(" ")
    );
}

/// The programs the host's own code runs or pushes into the workshop's
/// container from the host are programs the release gives a host: a name
/// added there and not to the list would be neither installed nor upgraded.
#[test]
fn the_programs_the_host_runs_are_in_the_list() {
    let host = industry::host::release::host_programs().unwrap();
    for p in industry::workshop::PROGRAMS
        .iter()
        .chain([&industry::concierge::PROGRAM, &industry::wizard::PROGRAM])
    {
        assert!(host.contains(p), "{p} is not a host program of the list");
    }
}
