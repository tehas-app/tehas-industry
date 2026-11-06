//! The release check: two `gh release view` reads, nothing downloaded,
//! nothing written, and a refusal that names what to fix.

mod common;

use common::Host;
use fleet::releases::{self, Checked, Refusal, check};

const LATEST: &str = "gh release view -R tehas-app/tehas-industry --json tagName -q .tagName";

fn assets(tag: &str) -> String {
    format!("gh release view {tag} -R tehas-app/tehas-industry --json assets -q .assets[].name")
}

/// A host whose latest release is `latest` and whose `tag` release carries
/// `names`.
fn github(latest: &str, tag: &str, names: &[String]) -> Host {
    let h = Host::default();
    h.answer(LATEST, 0, &format!("{latest}\n"));
    h.answer(&assets(tag), 0, &(names.join("\n") + "\n"));
    h
}

fn all(tag: &str, arch: &str) -> Vec<String> {
    releases::files(tag, arch).to_vec()
}

/// No line a read must never be: a download, a write, a copy, a shell.
fn assert_only_reads(h: &Host) {
    const BANNED: [&str; 12] = [
        "gh release download",
        "curl",
        "wget",
        "scp",
        "ssh",
        "tar",
        "install",
        "mkdir",
        "rm",
        "cp",
        "mv",
        "tee",
    ];
    for c in h.calls.borrow().iter() {
        for b in BANNED {
            assert!(!c.starts_with(b), "a read that is not a read: {c}");
        }
        assert!(!c.contains("https://"), "a read carries a URL: {c}");
        assert!(!c.contains("download"), "a read downloads: {c}");
    }
    assert!(h.inputs.borrow().is_empty(), "the check wrote something");
}

#[test]
fn the_latest_tag_with_every_file_passes_naming_the_tag_it_compared_against() {
    let h = github("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let c = check(&h, "v0.9.3", "amd64").unwrap();
    assert_eq!(
        c,
        Checked {
            tag: "v0.9.3".to_owned(),
            latest: "v0.9.3".to_owned(),
            files: releases::files("v0.9.3", "x86_64"),
        }
    );
}

#[test]
fn the_check_makes_exactly_the_two_reads_and_nothing_else() {
    let h = github("v0.9.3", "v0.9.3", &all("v0.9.3", "aarch64"));
    check(&h, "v0.9.3", "arm64").unwrap();
    assert_eq!(*h.calls.borrow(), vec![LATEST.to_owned(), assets("v0.9.3")]);
    assert_only_reads(&h);
}

#[test]
fn a_tag_behind_the_latest_is_not_latest_naming_both_tags() {
    let h = github("v0.9.4", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NotLatest {
            planned: "v0.9.3".to_owned(),
            latest: "v0.9.4".to_owned(),
        }
    );
    let text = e.to_string();
    assert!(text.contains("v0.9.3") && text.contains("v0.9.4"), "{text}");
    assert_eq!(h.calls.borrow().len(), 2);
    assert_only_reads(&h);
}

#[test]
fn a_release_without_its_signature_is_no_asset_naming_the_signature() {
    let [tarball, sha, sig] = releases::files("v0.9.3", "x86_64");
    let h = github("v0.9.3", "v0.9.3", &[tarball, sha]);
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.3".to_owned(),
            asset: sig.clone(),
        }
    );
    assert!(e.to_string().contains(&sig));
}

#[test]
fn each_of_the_three_files_missing_is_named() {
    for missing in 0..3 {
        let mut names = all("v0.9.3", "aarch64");
        let gone = names.remove(missing);
        let h = github("v0.9.3", "v0.9.3", &names);
        assert_eq!(
            check(&h, "v0.9.3", "arm64").unwrap_err(),
            Refusal::NoAsset {
                tag: "v0.9.3".to_owned(),
                asset: gone,
            }
        );
    }
}

#[test]
fn files_of_another_architecture_do_not_count() {
    let h = github("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&h, "v0.9.3", "arm64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.3".to_owned(),
            asset: releases::tarball("v0.9.3", "aarch64"),
        }
    );
}

#[test]
fn a_tag_with_no_release_is_no_asset_not_a_failed_read() {
    let h = Host::default();
    h.answer(LATEST, 0, "v0.9.3\n");
    h.answer(&assets("v0.9.9"), 1, "");
    let e = check(&h, "v0.9.9", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.9".to_owned(),
            asset: releases::tarball("v0.9.9", "x86_64"),
        }
    );
    assert_eq!(*h.calls.borrow(), vec![LATEST.to_owned(), assets("v0.9.9")]);
}

#[test]
fn a_failed_latest_read_is_a_failed_read_and_stops_there() {
    let h = Host::default();
    h.answer(LATEST, 1, "");
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(matches!(e, Refusal::Read { .. }), "{e:?}");
    assert_eq!(*h.calls.borrow(), vec![LATEST.to_owned()]);
}

#[test]
fn a_planned_tag_that_is_not_a_tag_is_refused_before_any_read() {
    for bad in ["0.9.3", "v0.9", "latest", "v0.9.3; rm -rf /", ""] {
        let h = Host::default();
        assert_eq!(
            check(&h, bad, "amd64").unwrap_err(),
            Refusal::BadTag(bad.to_owned())
        );
        assert!(h.calls.borrow().is_empty(), "{bad}: a read was made");
    }
}

#[test]
fn a_latest_tag_that_is_not_a_tag_is_refused() {
    for bad in ["", "main", "v1.2", "not found"] {
        let h = github(bad, "v0.9.3", &all("v0.9.3", "x86_64"));
        assert_eq!(
            check(&h, "v0.9.3", "amd64").unwrap_err(),
            Refusal::BadLatest(bad.to_owned())
        );
        assert!(!h.ran(&assets("v0.9.3")), "{bad:?}: the assets were read");
    }
}

#[test]
fn the_arch_maps_as_arch_does_and_anything_else_is_refused_before_any_read() {
    for (given, name) in [("amd64", "x86_64"), ("arm64", "aarch64")] {
        let h = github("v0.9.3", "v0.9.3", &all("v0.9.3", name));
        assert_eq!(
            check(&h, "v0.9.3", given).unwrap().files[0],
            releases::tarball("v0.9.3", name)
        );
    }
    for bad in ["riscv64", "", "i686"] {
        let h = Host::default();
        let e = check(&h, "v0.9.3", bad).unwrap_err();
        assert_eq!(e, Refusal::NoArch(bad.to_owned()));
        assert!(e.to_string().contains(&format!("{bad:?}")));
        assert!(h.calls.borrow().is_empty(), "{bad}: a read was made");
    }
}

#[test]
fn the_latest_read_is_the_one_industry_upgrade_makes() {
    // `industry host upgrade` asks for the newest release with this line.
    assert_eq!(
        releases::latest_read().join(" "),
        format!(
            "release view -R {} --json tagName -q .tagName",
            industry::host::release::REPO
        )
    );
}

// The copies against the originals in `industry::host::release`, so a
// change on either side fails here rather than drifting.

#[test]
fn repo_follows_industry() {
    assert_eq!(releases::REPO, industry::host::release::REPO);
}

#[test]
fn arch_follows_industry() {
    for m in [
        "x86_64", "amd64", "aarch64", "arm64", "x86_64\n", "riscv64", "",
    ] {
        assert_eq!(releases::arch(m), industry::host::release::arch(m), "{m:?}");
    }
}

#[test]
fn tarball_and_files_follow_industry() {
    for (tag, arch) in [
        ("v0.2.0", "aarch64"),
        ("v0.9.3", "x86_64"),
        ("v1.0.0-rc.1", "x86_64"),
    ] {
        assert_eq!(
            releases::tarball(tag, arch),
            industry::host::release::tarball(tag, arch)
        );
        assert_eq!(
            releases::files(tag, arch),
            industry::host::release::files(tag, arch)
        );
    }
    assert_eq!(
        releases::files("v0.2.0", "aarch64"),
        [
            "industry-v0.2.0-linux-aarch64.tar.gz",
            "industry-v0.2.0-linux-aarch64.tar.gz.sha256",
            "industry-v0.2.0-linux-aarch64.tar.gz.minisig",
        ]
    );
}
