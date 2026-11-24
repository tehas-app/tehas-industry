//! The release check: two reads of the code host port, nothing downloaded,
//! nothing written, and a refusal that names what to fix. GitHub is
//! tehas's fake site over a `World` (I4 slice 22c); `gh` is asked only for
//! its token.

use crate::common;

use common::Host;
use fleet::github::{self, Checked, Refusal, check};
use provision::layout::release::{self, REPO};
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Op, World};
use tehas_ports::{Actor, Body, Caller, NewRelease, Scope, Site, TagName};

const TOKEN: &str = "gho_fleetreleasetoken0123456789";
const AUTH: &str = "gh auth token";

/// A laptop signed in to `gh`, whose code host's latest release is
/// `latest`, and whose `tag` release carries `names`. The tag's release is
/// published first, so the latest is the last published.
fn laptop(latest: &str, tag: &str, names: &[String]) -> Host {
    let h = Host::default();
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    released(&h, latest, tag, names);
    h
}

/// `latest` and `tag` released on `h`'s code host, `tag` carrying `names`.
fn released(h: &Host, latest: &str, tag: &str, names: &[String]) {
    let world = h.code.world(REPO);
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b"x"[..])).collect();
    let world: World = world.release(tag, &files);
    world.advance(60);
    if latest != tag {
        let _ = world.release(latest, &[]);
    }
}

fn all(tag: &str, arch: &str) -> Vec<String> {
    release::files(tag, arch).to_vec()
}

/// How many requests the code host answered.
fn sent(h: &Host) -> u64 {
    h.code.world(REPO).sent()
}

/// Nothing written to the code host, and nothing on the laptop but the
/// token's read.
fn assert_only_reads(h: &Host) {
    assert!(h.code.world(REPO).wrote().is_empty(), "the check wrote");
    for c in h.calls.borrow().iter() {
        assert_eq!(c, AUTH, "the check ran {c}");
    }
    assert!(h.inputs.borrow().is_empty(), "the check wrote something");
}

#[test]
fn the_latest_tag_with_every_file_passes_naming_the_tag_it_compared_against() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let c = check(&h, "v0.9.3", "amd64").unwrap();
    assert_eq!(
        c,
        Checked {
            tag: "v0.9.3".to_owned(),
            latest: "v0.9.3".to_owned(),
            files: release::files("v0.9.3", "x86_64"),
        }
    );
}

#[test]
fn the_check_makes_exactly_the_two_reads_and_nothing_else() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "aarch64"));
    check(&h, "v0.9.3", "arm64").unwrap();
    assert_eq!(sent(&h), 2);
    assert_only_reads(&h);
}

#[test]
fn the_reads_go_as_the_operator_with_gh_s_token_and_nowhere_else() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    check(&h, "v0.9.3", "amd64").unwrap();
    assert_eq!(h.code.world(REPO).sent_by(&Actor::Operator), 2);
    assert!(h.code.reaches().iter().all(|(_, k)| *k == "operator"));
    h.assert_never_given(TOKEN.as_bytes());
}

#[test]
fn without_a_gh_sign_in_the_reads_go_as_a_stranger() {
    let h = Host::default();
    h.answer(AUTH, 1, "");
    released(&h, "v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    check(&h, "v0.9.3", "amd64").unwrap();
    assert_eq!(h.code.world(REPO).sent_by(&Actor::Anonymous), 2);
    assert!(h.code.reaches().iter().all(|(_, k)| *k == "anonymous"));
}

#[test]
fn a_tag_behind_the_latest_is_not_latest_naming_both_tags() {
    let h = laptop("v0.9.4", "v0.9.3", &all("v0.9.3", "x86_64"));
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
    assert_eq!(sent(&h), 2);
    assert_only_reads(&h);
}

#[test]
fn a_named_pre_release_newer_than_the_latest_passes() {
    // A pre-release is never GitHub's latest: a rollout of one names it.
    let h = laptop("v0.37.7", "v1.0.0-beta.1", &all("v1.0.0-beta.1", "x86_64"));
    let c = check(&h, "v1.0.0-beta.1", "amd64").unwrap();
    assert_eq!(
        (c.tag.as_str(), c.latest.as_str()),
        ("v1.0.0-beta.1", "v0.37.7")
    );
    assert_eq!(sent(&h), 2);
}

#[test]
fn a_pre_release_older_than_the_latest_is_not_latest() {
    let h = laptop("v1.0.0", "v1.0.0-rc.2", &all("v1.0.0-rc.2", "x86_64"));
    assert_eq!(
        check(&h, "v1.0.0-rc.2", "amd64").unwrap_err(),
        Refusal::NotLatest {
            planned: "v1.0.0-rc.2".to_owned(),
            latest: "v1.0.0".to_owned(),
        }
    );
}

#[test]
fn only_the_latest_or_a_newer_pre_release_may_roll_out() {
    for (planned, latest, may) in [
        ("v1.0.0", "v1.0.0", true),
        ("v1.0.0-beta.1", "v0.37.7", true),
        ("v1.0.0-rc.1", "v1.0.0-beta.3", true),
        ("v1.0.0-beta.10", "v1.0.0-beta.9", true),
        ("v1.0.0-beta.2", "v1.0.0-beta.2", true),
        // A final release that is not the latest stays refused, newer or not.
        ("v1.0.1", "v1.0.0", false),
        ("v0.37.6", "v0.37.7", false),
        ("v1.0.0-rc.2", "v1.0.0", false),
        ("v1.0.0-beta.1", "v1.0.0-rc.1", false),
        ("v1.0.0-dev.1", "v0.37.7", false),
    ] {
        assert_eq!(
            github::may_roll_out(planned, latest),
            may,
            "{planned} {latest}"
        );
    }
}

#[test]
fn a_release_without_its_signature_is_no_asset_naming_the_signature() {
    let [tarball, sha, sig] = release::files("v0.9.3", "x86_64");
    let h = laptop("v0.9.3", "v0.9.3", &[tarball, sha]);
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
        let h = laptop("v0.9.3", "v0.9.3", &names);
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
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&h, "v0.9.3", "arm64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.3".to_owned(),
            asset: release::tarball("v0.9.3", "aarch64"),
        }
    );
}

#[test]
fn a_tag_with_no_release_is_no_asset_not_a_failed_read() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&h, "v0.9.9", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.9".to_owned(),
            asset: release::tarball("v0.9.9", "x86_64"),
        }
    );
    assert_eq!(sent(&h), 2);
}

#[test]
fn a_release_read_github_refuses_is_a_failed_read_not_a_missing_file() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    h.code
        .fail(REPO, Op::CodeHost(CodeHostOp::Release), Fault::Forbidden);
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { what, why } if what == "the release v0.9.3" && why.contains("may not")),
        "{e:?}"
    );
}

#[test]
fn a_failed_latest_read_is_a_failed_read_and_stops_there() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    h.code.fail(
        REPO,
        Op::CodeHost(CodeHostOp::LatestRelease),
        Fault::Server { applied: false },
    );
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { what, .. } if what == "the latest release"),
        "{e:?}"
    );
    assert_eq!(h.code.reaches().len(), 1, "the release was not read");
}

#[test]
fn an_unreachable_github_is_a_failed_read() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    h.code.fail(
        REPO,
        Op::CodeHost(CodeHostOp::LatestRelease),
        Fault::Unreachable,
    );
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { why, .. } if why.contains("could not be reached")),
        "{e:?}"
    );
}

#[test]
fn no_latest_release_is_a_failed_read() {
    let h = Host::default();
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { why, .. } if why.contains("no latest release")),
        "{e:?}"
    );
}

/// A draft is no release: the planned tag's draft is no asset, as 1.x's
/// read by the tag never gave a draft.
#[test]
fn a_draft_is_no_release() {
    let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let world = h.code.world(REPO);
    let at = world.head("main").expect("main");
    let world = world.tag("v0.9.4", &at);
    let new = NewRelease {
        tag: TagName::new("v0.9.4").unwrap(),
        title: "v0.9.4".to_owned(),
        notes: Body::Text(String::new()),
        draft: true,
        prerelease: false,
    };
    FakeSite::new(&world)
        .code_host_writes(&Actor::Ours(Scope::Full), Caller::new("test"))
        .unwrap()
        .new_release(&new)
        .unwrap();
    let e = check(&h, "v0.9.4", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.4".to_owned(),
            asset: release::tarball("v0.9.4", "x86_64"),
        }
    );
}

#[test]
fn a_planned_tag_that_is_not_a_tag_is_refused_before_any_read() {
    for bad in ["0.9.3", "v0.9", "latest", "v0.9.3; rm -rf /", ""] {
        let h = laptop("v0.9.3", "v0.9.3", &[]);
        assert_eq!(
            check(&h, bad, "amd64").unwrap_err(),
            Refusal::BadTag(bad.to_owned())
        );
        assert!(h.calls.borrow().is_empty(), "{bad}: gh was asked");
        assert_eq!(sent(&h), 0, "{bad}: a read was made");
    }
}

#[test]
fn a_latest_tag_that_is_not_a_tag_is_refused() {
    // GitHub names a release by any ref name; a tag that is no release
    // tag is refused before the planned release is read.
    for bad in ["main", "v1.2", "release-candidate"] {
        let h = laptop(bad, "v0.9.3", &all("v0.9.3", "x86_64"));
        assert_eq!(
            check(&h, "v0.9.3", "amd64").unwrap_err(),
            Refusal::BadLatest(bad.to_owned())
        );
        assert_eq!(sent(&h), 1, "{bad:?}: the release was read");
    }
}

#[test]
fn the_arch_maps_as_arch_does_and_anything_else_is_refused_before_any_read() {
    for (given, name) in [("amd64", "x86_64"), ("arm64", "aarch64")] {
        let h = laptop("v0.9.3", "v0.9.3", &all("v0.9.3", name));
        assert_eq!(
            check(&h, "v0.9.3", given).unwrap().files[0],
            release::tarball("v0.9.3", name)
        );
    }
    for bad in ["riscv64", "", "i686"] {
        let h = laptop("v0.9.3", "v0.9.3", &[]);
        let e = check(&h, "v0.9.3", bad).unwrap_err();
        assert_eq!(e, Refusal::NoArch(bad.to_owned()));
        assert!(e.to_string().contains(&format!("{bad:?}")));
        assert_eq!(sent(&h), 0, "{bad}: a read was made");
    }
}

// The names fleet asks a release for are provision's, the ones an install
// downloads.

#[test]
fn the_files_are_named_for_the_tag_and_the_architecture() {
    assert_eq!(
        release::files("v0.2.0", "aarch64"),
        [
            "industry-v0.2.0-linux-aarch64.tar.gz",
            "industry-v0.2.0-linux-aarch64.tar.gz.sha256",
            "industry-v0.2.0-linux-aarch64.tar.gz.minisig",
        ]
    );
}
