//! The release check: two reads of GitHub's API through `github-client`,
//! nothing downloaded, nothing written, and a refusal that names what to
//! fix. GitHub is a fake; `gh` is asked only for its token.

use crate::common;

use common::Host;
use fleet::releases::{self, Checked, Refusal, check};
use serde_json::json;
use testing::fake_http::{self, Answer, Fake};

const TOKEN: &str = "gho_fleetreleasetoken0123456789";
const LATEST: &str = "/repos/tehas-app/tehas-industry/releases/latest";
const AUTH: &str = "gh auth token";

fn assets(tag: &str) -> String {
    format!("/repos/tehas-app/tehas-industry/releases/tags/{tag}")
}

/// A fake GitHub whose latest release is `latest` and whose `tag` release
/// carries `names`; any other path is 404.
fn fake(latest: &str, tag: &str, names: &[String]) -> Fake {
    let latest = latest.to_owned();
    let release = assets(tag);
    let files: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, n)| json!({"id": i + 1, "name": n}))
        .collect();
    let body = json!({"tag_name": tag, "assets": files}).to_string();
    fake_http::start_with(move |s| {
        if s.path == LATEST {
            Answer::new(200, json!({"tag_name": latest}).to_string())
        } else if s.path == release {
            Answer::new(200, body.clone())
        } else {
            Answer::new(404, "")
        }
    })
}

/// A laptop signed in to `gh`, against `github`.
fn laptop(github: &Fake) -> Host {
    let h = Host::with_github(&github.url);
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    h
}

fn all(tag: &str, arch: &str) -> Vec<String> {
    releases::files(tag, arch).to_vec()
}

/// The paths GitHub was asked, in order.
fn paths(github: &Fake) -> Vec<String> {
    github.seen().iter().map(|s| s.path.clone()).collect()
}

/// Every request a read, and nothing on the laptop but the token's read.
fn assert_only_reads(h: &Host, github: &Fake) {
    for s in github.seen() {
        assert_eq!(s.method, "GET", "a read that is not a read: {}", s.line());
        assert!(
            !s.path.contains("/assets/"),
            "a read downloads: {}",
            s.line()
        );
    }
    for c in h.calls.borrow().iter() {
        assert_eq!(c, AUTH, "the check ran {c}");
    }
    assert!(h.inputs.borrow().is_empty(), "the check wrote something");
}

#[test]
fn the_latest_tag_with_every_file_passes_naming_the_tag_it_compared_against() {
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let c = check(&laptop(&g), "v0.9.3", "amd64").unwrap();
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
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "aarch64"));
    let h = laptop(&g);
    check(&h, "v0.9.3", "arm64").unwrap();
    assert_eq!(paths(&g), vec![LATEST.to_owned(), assets("v0.9.3")]);
    assert_only_reads(&h, &g);
}

#[test]
fn the_reads_carry_gh_s_token_in_a_header_and_nowhere_else() {
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let h = laptop(&g);
    check(&h, "v0.9.3", "amd64").unwrap();
    for s in g.seen() {
        assert_eq!(
            s.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str()),
            "{}",
            s.line()
        );
    }
    h.assert_never_given(TOKEN.as_bytes());
}

#[test]
fn without_a_gh_sign_in_the_reads_go_as_a_stranger() {
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let h = Host::with_github(&g.url);
    h.answer(AUTH, 1, "");
    check(&h, "v0.9.3", "amd64").unwrap();
    assert_eq!(g.seen().len(), 2);
    assert!(g.seen().iter().all(|s| s.header("authorization").is_none()));
}

#[test]
fn a_tag_behind_the_latest_is_not_latest_naming_both_tags() {
    let g = fake("v0.9.4", "v0.9.3", &all("v0.9.3", "x86_64"));
    let h = laptop(&g);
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
    assert_eq!(g.seen().len(), 2);
    assert_only_reads(&h, &g);
}

#[test]
fn a_named_pre_release_newer_than_the_latest_passes() {
    // A pre-release is never GitHub's latest: a rollout of one names it.
    let g = fake("v0.37.7", "v1.0.0-beta.1", &all("v1.0.0-beta.1", "x86_64"));
    let c = check(&laptop(&g), "v1.0.0-beta.1", "amd64").unwrap();
    assert_eq!(
        (c.tag.as_str(), c.latest.as_str()),
        ("v1.0.0-beta.1", "v0.37.7")
    );
    assert_eq!(g.seen().len(), 2);
}

#[test]
fn a_pre_release_older_than_the_latest_is_not_latest() {
    let g = fake("v1.0.0", "v1.0.0-rc.2", &all("v1.0.0-rc.2", "x86_64"));
    assert_eq!(
        check(&laptop(&g), "v1.0.0-rc.2", "amd64").unwrap_err(),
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
            releases::may_roll_out(planned, latest),
            may,
            "{planned} {latest}"
        );
    }
}

#[test]
fn a_release_without_its_signature_is_no_asset_naming_the_signature() {
    let [tarball, sha, sig] = releases::files("v0.9.3", "x86_64");
    let g = fake("v0.9.3", "v0.9.3", &[tarball, sha]);
    let e = check(&laptop(&g), "v0.9.3", "amd64").unwrap_err();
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
        let g = fake("v0.9.3", "v0.9.3", &names);
        assert_eq!(
            check(&laptop(&g), "v0.9.3", "arm64").unwrap_err(),
            Refusal::NoAsset {
                tag: "v0.9.3".to_owned(),
                asset: gone,
            }
        );
    }
}

#[test]
fn files_of_another_architecture_do_not_count() {
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&laptop(&g), "v0.9.3", "arm64").unwrap_err();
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
    let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", "x86_64"));
    let e = check(&laptop(&g), "v0.9.9", "amd64").unwrap_err();
    assert_eq!(
        e,
        Refusal::NoAsset {
            tag: "v0.9.9".to_owned(),
            asset: releases::tarball("v0.9.9", "x86_64"),
        }
    );
    assert_eq!(paths(&g), vec![LATEST.to_owned(), assets("v0.9.9")]);
}

#[test]
fn a_release_read_github_refuses_is_a_failed_read_not_a_missing_file() {
    let g = fake_http::start_with(|s| {
        if s.path == LATEST {
            Answer::new(200, r#"{"tag_name":"v0.9.3"}"#)
        } else {
            Answer::new(403, "")
        }
    });
    let e = check(&laptop(&g), "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { what, why } if what == "the release v0.9.3" && why.contains("403")),
        "{e:?}"
    );
}

#[test]
fn a_failed_latest_read_is_a_failed_read_and_stops_there() {
    let g = fake_http::start_with(|_| Answer::new(500, ""));
    let e = check(&laptop(&g), "v0.9.3", "amd64").unwrap_err();
    assert!(matches!(e, Refusal::Read { .. }), "{e:?}");
    assert_eq!(paths(&g), vec![LATEST.to_owned()]);
}

#[test]
fn an_unreachable_github_is_a_failed_read() {
    let h = Host::default();
    let e = check(&h, "v0.9.3", "amd64").unwrap_err();
    assert!(
        matches!(&e, Refusal::Read { why, .. } if why.contains("could not be reached")),
        "{e:?}"
    );
}

#[test]
fn a_planned_tag_that_is_not_a_tag_is_refused_before_any_read() {
    for bad in ["0.9.3", "v0.9", "latest", "v0.9.3; rm -rf /", ""] {
        let g = fake("v0.9.3", "v0.9.3", &[]);
        let h = laptop(&g);
        assert_eq!(
            check(&h, bad, "amd64").unwrap_err(),
            Refusal::BadTag(bad.to_owned())
        );
        assert!(h.calls.borrow().is_empty(), "{bad}: gh was asked");
        assert!(g.seen().is_empty(), "{bad}: a read was made");
    }
}

#[test]
fn a_latest_tag_that_is_not_a_tag_is_refused() {
    for bad in ["", "main", "v1.2", "not found"] {
        let g = fake(bad, "v0.9.3", &all("v0.9.3", "x86_64"));
        assert_eq!(
            check(&laptop(&g), "v0.9.3", "amd64").unwrap_err(),
            Refusal::BadLatest(bad.to_owned())
        );
        assert_eq!(
            g.asked(&assets("v0.9.3")),
            0,
            "{bad:?}: the assets were read"
        );
    }
}

#[test]
fn the_arch_maps_as_arch_does_and_anything_else_is_refused_before_any_read() {
    for (given, name) in [("amd64", "x86_64"), ("arm64", "aarch64")] {
        let g = fake("v0.9.3", "v0.9.3", &all("v0.9.3", name));
        assert_eq!(
            check(&laptop(&g), "v0.9.3", given).unwrap().files[0],
            releases::tarball("v0.9.3", name)
        );
    }
    for bad in ["riscv64", "", "i686"] {
        let g = fake("v0.9.3", "v0.9.3", &[]);
        let h = laptop(&g);
        let e = check(&h, "v0.9.3", bad).unwrap_err();
        assert_eq!(e, Refusal::NoArch(bad.to_owned()));
        assert!(e.to_string().contains(&format!("{bad:?}")));
        assert!(g.seen().is_empty(), "{bad}: a read was made");
    }
}

// The copies against the originals in `industry::layout::release`, so a
// change on either side fails here rather than drifting.

#[test]
fn repo_follows_industry() {
    assert_eq!(releases::REPO, industry::layout::release::REPO);
}

#[test]
fn arch_follows_industry() {
    for m in [
        "x86_64", "amd64", "aarch64", "arm64", "x86_64\n", "riscv64", "",
    ] {
        assert_eq!(
            releases::arch(m),
            industry::layout::release::arch(m),
            "{m:?}"
        );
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
            industry::layout::release::tarball(tag, arch)
        );
        assert_eq!(
            releases::files(tag, arch),
            industry::layout::release::files(tag, arch)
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
