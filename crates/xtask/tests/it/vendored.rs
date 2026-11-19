//! The vendored folder is exactly what `cargo xtask tehas pull` wrote: the
//! gate fails when a file in it differs from the tag its manifest names, or
//! one was added or removed by hand. `cargo xtask tehas check` pulls the tag
//! again to show the manifest itself is the release's.

use std::collections::BTreeMap;

use testing::TestDir;
use xtask::{
    KEY, MANIFEST, Manifest, VENDOR, check_folder, check_tag, differences, from_release,
    from_source, read_folder, root, sha256_hex, tag_commit, untar, verify_release,
};

#[test]
fn the_vendored_folder_matches_its_manifest() {
    let manifest = check_folder(&root().join(VENDOR)).unwrap();
    check_tag(&manifest.tag).unwrap();
    assert_eq!(manifest.commit.len(), 40, "{}", manifest.commit);
    for want in ["api/status.busy.json", "api/host-bridge.full.json", KEY] {
        assert!(manifest.files.contains_key(want), "{want}");
    }
}

#[test]
fn the_manifest_is_as_the_step_writes_it() {
    let dir = root().join(VENDOR);
    let text = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
    let parsed = Manifest::parse(&text).unwrap();
    assert_eq!(parsed.render(), text);
}

fn sample() -> (Manifest, BTreeMap<String, Vec<u8>>) {
    let files: BTreeMap<String, Vec<u8>> = [
        ("api/status.busy.json".to_owned(), b"{}\n".to_vec()),
        ("host/labels.tsv".to_owned(), b"tehas:ready\n".to_vec()),
    ]
    .into();
    let m = Manifest::of("v0.25.6", &"a".repeat(40), &"b".repeat(64), &files);
    (m, files)
}

#[test]
fn a_changed_added_or_missing_file_is_named() {
    let (m, mut files) = sample();
    assert!(differences(&m, &files).is_empty());
    files.insert("api/status.busy.json".into(), b"{\"x\":1}\n".to_vec());
    files.insert("api/extra.json".into(), b"{}".to_vec());
    files.remove("host/labels.tsv");
    assert_eq!(
        differences(&m, &files),
        [
            "api/status.busy.json: differs from v0.25.6",
            "host/labels.tsv: missing",
            "api/extra.json: not from v0.25.6",
        ]
    );
}

#[test]
fn a_folder_edited_by_hand_fails_the_check() {
    let dir = TestDir::new("xtask-vendored");
    let (m, files) = sample();
    xtask::write(&dir, &m, &files).unwrap();
    assert_eq!(check_folder(&dir).unwrap(), m);
    assert_eq!(read_folder(&dir).unwrap(), files);
    std::fs::write(dir.join("host/labels.tsv"), "tehas:ready\ntehas:new\n").unwrap();
    let err = check_folder(&dir).unwrap_err();
    assert_eq!(err, "host/labels.tsv: differs from v0.25.6");
}

#[test]
fn a_manifest_it_cannot_read_is_refused() {
    assert!(Manifest::parse("tag v0.25.6\ncommit x\n").is_err());
    assert!(Manifest::parse("tag main\ncommit x\nrelease t h\n").is_err());
    assert!(Manifest::parse("tag v0.25.6\ncommit x\nrelease t h\nsomething else\n").is_err());
}

#[test]
fn only_release_tags_go_into_a_url() {
    for good in ["v0.25.6", "v1.0.0-beta.7", "v1.0.0-alpha.1", "v1.2.3-rc.12"] {
        check_tag(good).unwrap();
    }
    for bad in [
        "0.25.6",
        "v0.25",
        "v0.25.6-rc1",
        "v0.25.6-rc.",
        "v0.25.6-rc.1a",
        "v0.25.6-pre.1",
        "v0.25.6-beta.1.2",
        "v0.25.6-beta.1/../x",
        "v0.25.6-",
        "v0.25.6/../x",
        "main",
        "v..1",
    ] {
        assert!(check_tag(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_step_takes_only_the_files_it_names() {
    for take in [
        "host/labels.tsv",
        "host/versions.env",
        KEY,
        "host/fun/theme-beesknees26.css",
        "host/fun/business.css",
        "host/fun/favicon.svg",
        "host/fun/tehas-logotype.svg",
        "host/fun/IBMPlex-OFL.txt",
        "host/fun/IBMPlexSans-400.woff2",
    ] {
        assert!(from_release(take), "{take}");
    }
    for leave in [
        "host/fun/business.html",
        "host/fun/business-view.js",
        "host/fun/IBMPlex/x.woff2",
        "host/env.sh",
        "bin/tehas",
    ] {
        assert!(!from_release(leave), "{leave}");
    }
    assert!(from_source("api/status.schema.json"));
    assert!(!from_source("api/"));
    assert!(!from_source("src/api/x.json"));
}

#[test]
fn an_annotated_tag_gives_the_commit_it_points_at() {
    let tag = "a".repeat(40);
    let commit = "b".repeat(40);
    let out = format!("{tag}\trefs/tags/v0.25.6\n{commit}\trefs/tags/v0.25.6^{{}}\n");
    assert_eq!(tag_commit(&out, "v0.25.6").unwrap(), commit);
    let light = format!("{commit}\trefs/tags/v0.25.6\n");
    assert_eq!(tag_commit(&light, "v0.25.6").unwrap(), commit);
    assert!(tag_commit("", "v0.25.6").is_err());
    assert!(tag_commit(&format!("{commit}\trefs/tags/v0.25.60\n"), "v0.25.6").is_err());
}

#[test]
fn untar_strips_the_top_folder_and_keeps_what_is_asked() {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, data) in [
        ("tehas-v0.25.6/host/labels.tsv", &b"labels"[..]),
        ("tehas-v0.25.6/host/env.sh", &b"env"[..]),
    ] {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        builder.append_data(&mut h, path, data).unwrap();
    }
    let raw = builder.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut gz, &raw).unwrap();
    let got = untar(&gz.finish().unwrap(), from_release).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got["host/labels.tsv"], b"labels");
}

#[test]
fn a_tarball_whose_hash_is_not_the_named_one_is_refused() {
    let key = std::fs::read_to_string(root().join(VENDOR).join(KEY)).unwrap();
    let err = verify_release(&key, b"data", "", "0000  x", "v0.25.6").unwrap_err();
    assert!(err.contains("its hash"), "{err}");
    let line = format!("{}  x", sha256_hex(b"data"));
    let err = verify_release(&key, b"data", "not a signature", &line, "v0.25.6").unwrap_err();
    assert!(err.contains("signature"), "{err}");
}
