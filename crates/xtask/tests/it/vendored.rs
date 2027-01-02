//! The vendored folder is exactly what `cargo xtask tehas pull` wrote: the
//! gate fails when a file in it differs from the tag its manifest names, or
//! one was added or removed by hand. `cargo xtask tehas check` pulls the tag
//! again to show the manifest itself is the release's. The adapter pin beside
//! the folder holds the released program to the world the folder speaks: the
//! gate fails when its shapes line is the hash of any other bytes.

use std::collections::BTreeMap;

use queue::milestone::release_tag;
use testing::TestDir;
use xtask::{
    ADAPTER_BUILD_OUTPUTS, ADAPTER_MEMBERS, ADAPTER_PIN, AdapterPin, Commit, FRONT_PIN,
    INDUSTRY_BRANCH, KEY, KIT, LEGAL, MANIFEST, Manifest, Mode, PIN, Pin, REDACT_SHAPES,
    RELEASE_FILES, TEHAS_BRANCH, TRIAL_BRANCH, VENDOR, adapter_pin_refused, branch_head,
    check_folder, check_kit, check_mode, differences, from_release, from_source, front_pin,
    front_pin_from, is_world_file, kit_pin_refused, newest_prerelease, on_branch, pin_refused,
    pull_kit, read_folder, redact_shapes, redact_shapes_refused, root, sha256_hex, shapes_hash,
    tag_commit, take_commit, trial_manifest, untar, verify_release, with_kit, without_kit,
    write_pull,
};

/// A commit of 40 `c`s, or of any other hex digit.
fn commit(digit: char) -> Commit {
    Commit::parse(&digit.to_string().repeat(40)).unwrap()
}

/// The vendored folder holds to its manifest in either form. Which form
/// may merge where is the vendored job's: a plain check refuses a commit
/// pull, and the job asks --branch only on a pull request into
/// industry's v2 branch.
#[test]
fn the_vendored_folder_matches_its_manifest() {
    let manifest = check_folder(&root().join(VENDOR)).unwrap();
    if let Pin::Tag { tag, .. } = &manifest.pin {
        assert!(release_tag(tag).is_some(), "{tag}");
    }
    let pin = std::fs::read_to_string(root().join(VENDOR).join(PIN)).unwrap();
    assert_eq!(pin, manifest.name());
    for want in [
        "api/status.busy.json",
        "api/host-bridge.full.json",
        KEY,
        "console/adapter-api/Cargo.toml",
        "console/adapter-api/src/lib.rs",
        "console/adapter-api/src/caller.rs",
        "console/adapter-api/src/words.rs",
        "console/plugin-manifest/Cargo.toml",
        "console/plugin-manifest/src/lib.rs",
        "api/plugins-hosts",
    ] {
        assert!(manifest.files.contains_key(want), "{want}");
    }
}

/// The vendored adapter's recipe copies the world to `host-wit/` beside it
/// every time the crate builds. The manifest names none of those bytes,
/// yet they are the release's own, not a hand edit: the check passes with
/// the four build outputs standing there, keeps them in the folder it
/// reads (the check skips the names, not the folder), and fails any other
/// file under it.
#[test]
fn the_check_skips_the_build_output_of_the_adapter_recipe() {
    let dir = TestDir::new("xtask-vendored-build-output");
    let (m, files) = sample();
    xtask::write(&dir, &m, &files).unwrap();
    std::fs::create_dir_all(dir.join("console/adapter-api/host-wit")).unwrap();
    for name in ADAPTER_BUILD_OUTPUTS {
        std::fs::write(dir.join(name), b"the world as the recipe copies it").unwrap();
    }
    assert_eq!(check_folder(&dir).unwrap(), m);
    let have = read_folder(&dir).unwrap();
    for name in ADAPTER_BUILD_OUTPUTS {
        assert!(have.contains_key(name), "{name}");
    }
    std::fs::write(dir.join("console/adapter-api/host-wit/extra.wit"), "added").unwrap();
    let err = check_folder(&dir).unwrap_err();
    assert_eq!(
        err,
        "console/adapter-api/host-wit/extra.wit: not from v0.25.6"
    );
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
    let pin = Pin::Tag {
        tag: "v0.25.6".into(),
        release: "b".repeat(64),
        kit: None,
    };
    (Manifest::of(pin, &commit('a'), &files), files)
}

/// The same files as a commit pull.
fn sample_commit() -> (Manifest, BTreeMap<String, Vec<u8>>) {
    let (_, files) = sample();
    let pin = Pin::Commit {
        branch: TEHAS_BRANCH.into(),
    };
    (Manifest::of(pin, &commit('c'), &files), files)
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
        assert!(release_tag(good).is_some(), "{good}");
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
        assert!(release_tag(bad).is_none(), "{bad}");
    }
}

#[test]
fn a_number_with_a_leading_zero_goes_into_no_url() {
    for tag in ["v01.2.3", "v1.02.3", "v1.2.03", "v1.2.3-rc.01"] {
        assert!(release_tag(tag).is_none(), "{tag}");
    }
}

#[test]
fn the_step_takes_only_the_files_it_names() {
    for take in [
        "host/labels.tsv",
        "host/versions.env",
        KEY,
        "host/fun/theme-beesknees26.css",
        "host/fun/pages.css",
        "host/fun/favicon.svg",
        "host/fun/tehas-logotype.svg",
        "host/fun/IBMPlex-OFL.txt",
        "host/fun/IBMPlexSans-400.woff2",
        "host/fun/kit/MANIFEST",
        "host/fun/kit/vendor/solid.js",
        "host/release/install",
        "host/sandbox/tehas-git-credential",
        "bootstrap.sh",
    ] {
        assert!(from_release(take), "{take}");
    }
    for leave in [
        "host/fun/index.html",
        "host/fun/panels.js",
        "host/fun/IBMPlex/x.woff2",
        "host/env.sh",
        "host/sandbox/run.sh",
        "bin/tehas",
        "host/fun/kit/",
        "host/fun/kitchen.js",
        "install.sh",
        "host/docs/bootstrap.md",
    ] {
        assert!(!from_release(leave), "{leave}");
    }
    assert!(from_source("api/status.schema.json"));
    assert!(!from_source("api/"));
    assert!(!from_source("src/api/x.json"));
    assert!(from_source("console/ports/Cargo.toml"));
    assert!(from_source("console/ports/src/fake/world.rs"));
    assert!(!from_source("console/ports/"));
    assert!(from_source("console/adapter-api/Cargo.toml"));
    assert!(from_source("console/adapter-api/build.rs"));
    assert!(from_source("console/adapter-api/src/words.rs"));
    assert!(from_source("console/adapter-api/tests/caller_laws.rs"));
    assert!(!from_source("console/adapter-api/"));
    assert!(!from_source("console/adapter-api-x/src/lib.rs"));
    assert!(!from_source("console/adapter/src/host.rs"));
    assert!(from_source("console/plugin-manifest/Cargo.toml"));
    assert!(from_source("console/plugin-manifest/src/face.rs"));
    assert!(!from_source("console/plugin-manifest/"));
    assert!(!from_source("console/plugin-manifest-x/src/lib.rs"));
    assert!(!from_source("console/core/src/lib.rs"));
    assert!(from_source("console/ops/src/update/release.rs"));
    assert!(from_source("console/ops/src/update/mod.rs"));
    assert!(!from_source("console/ops/src/update/"));
    assert!(!from_source("console/ops/Cargo.toml"));
    for take in LEGAL {
        assert!(from_source(take), "{take}");
    }
    for leave in [
        "LICENSE.md",
        "LICENSE-MIT",
        "NOTICE.txt",
        "console/core/LICENSE",
        "host/NOTICE",
        "licence",
    ] {
        assert!(!from_source(leave), "{leave}");
    }
}

#[test]
fn an_annotated_tag_gives_the_commit_it_points_at() {
    let tag = "a".repeat(40);
    let commit = commit('b');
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

/// A kit as tehas writes it: files by their path inside the kit, with its
/// MANIFEST.
fn kit(files: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
    let mut out: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(p, d)| ((*p).to_owned(), d.as_bytes().to_vec()))
        .collect();
    let mut manifest = String::from("kit 1\n");
    for (p, d) in &out {
        manifest.push_str(&format!("file {} {} {p}\n", sha256_hex(d), d.len()));
    }
    out.insert(MANIFEST.to_owned(), manifest.into_bytes());
    out
}

#[test]
fn a_kit_holds_to_its_own_manifest() {
    let good = kit(&[("feed.js", "feed"), ("vendor/solid.js", "solid")]);
    assert_eq!(check_kit(&good).unwrap(), 1);

    let mut changed = good.clone();
    changed.insert("feed.js".into(), b"feed!".to_vec());
    assert_eq!(
        check_kit(&changed).unwrap_err(),
        "kit feed.js: not the file its MANIFEST names"
    );
    let mut extra = good.clone();
    extra.insert("more.js".into(), b"".to_vec());
    assert_eq!(
        check_kit(&extra).unwrap_err(),
        "kit more.js: not in its MANIFEST"
    );
    let mut missing = good.clone();
    missing.remove("vendor/solid.js");
    assert_eq!(
        check_kit(&missing).unwrap_err(),
        "kit vendor/solid.js: in its MANIFEST, not in the kit"
    );
    let mut unnumbered = good.clone();
    unnumbered.insert(MANIFEST.into(), b"kit one\n".to_vec());
    assert!(check_kit(&unnumbered).is_err());
    let mut none = good;
    none.remove(MANIFEST);
    assert!(check_kit(&none).is_err());
}

#[test]
fn the_vendored_kit_holds_to_its_own_manifest() {
    let all = read_folder(&root().join(VENDOR)).unwrap();
    let inside: BTreeMap<String, Vec<u8>> = all
        .iter()
        .filter_map(|(p, d)| Some((p.strip_prefix(KIT)?.to_owned(), d.clone())))
        .collect();
    assert_eq!(check_kit(&inside).unwrap(), 1);
    for want in [
        "island.js",
        "feed.js",
        "state.js",
        "parts.js",
        "kit.css",
        "vendor/solid.js",
    ] {
        assert!(inside.contains_key(want), "{want}");
    }
}

#[test]
fn a_kit_from_a_commit_replaces_only_the_kit_and_says_where_it_is_from() {
    let (m, files) = sample();
    let mut old = files.clone();
    old.insert(format!("{KIT}gone.js"), b"old".to_vec());
    let new: BTreeMap<String, Vec<u8>> = [(format!("{KIT}feed.js"), b"feed".to_vec())].into();
    let commit = commit('c');
    let (m2, files2) = with_kit(&m, &old, &new, &commit).unwrap();
    let Pin::Tag { kit, .. } = &m2.pin else {
        panic!("{:?}", m2.pin)
    };
    assert_eq!(kit.as_ref(), Some(&commit));
    assert_eq!((m2.name(), &m2.commit), (m.name(), &m.commit));
    assert!(!files2.contains_key(&format!("{KIT}gone.js")));
    assert_eq!(files2[&format!("{KIT}feed.js")], b"feed");
    assert_eq!(without_kit(&files2), files);
    assert!(differences(&m2, &files2).is_empty());

    let text = m2.render();
    assert!(text.contains(&format!("\nkit {commit}\n")), "{text}");
    assert_eq!(Manifest::parse(&text).unwrap(), m2);
    assert!(Manifest::parse(&text.replace(commit.as_str(), "main")).is_err());
}

#[test]
fn the_check_refuses_a_kit_from_a_commit() {
    let (m, files) = sample();
    assert_eq!(kit_pin_refused(&m), None);
    let commit = commit('c');
    let kit: BTreeMap<String, Vec<u8>> = [(format!("{KIT}feed.js"), b"feed".to_vec())].into();
    let (pinned, _) = with_kit(&m, &files, &kit, &commit).unwrap();
    let why = kit_pin_refused(&pinned).expect("a dev pin does not pass");
    assert!(
        why.contains(commit.as_str()) && why.contains("v0.25.6"),
        "{why}"
    );
}

#[test]
fn a_commit_pull_names_the_branch_the_commit_and_unsigned() {
    let (m, files) = sample_commit();
    let text = m.render();
    assert!(text.starts_with("# NOT A RELEASE, and unsigned."), "{text}");
    let lines: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        lines[..3],
        [
            format!("branch {TEHAS_BRANCH}"),
            format!("commit {}", "c".repeat(40)),
            "unsigned".to_owned(),
        ]
    );
    assert!(
        !text.contains("\ntag ") && !text.contains("\nrelease "),
        "{text}"
    );
    assert_eq!(Manifest::parse(&text).unwrap(), m);
    assert!(differences(&m, &files).is_empty());

    let dir = TestDir::new("xtask-vendored-commit");
    xtask::write(&dir, &m, &files).unwrap();
    assert_eq!(check_folder(&dir).unwrap(), m);
    std::fs::write(dir.join("host/labels.tsv"), "tehas:new\n").unwrap();
    let err = check_folder(&dir).unwrap_err();
    assert_eq!(
        err,
        format!("host/labels.tsv: differs from commit {}", "c".repeat(40))
    );
}

#[test]
fn a_manifest_of_neither_form_or_both_is_refused() {
    let (m, _) = sample_commit();
    let text = m.render();
    let c = "c".repeat(40);
    for (bad, why) in [
        (text.replace("unsigned\n", ""), "not marked unsigned"),
        (
            text.replace(&format!("branch {TEHAS_BRANCH}\n"), ""),
            "no branch",
        ),
        (text.replace(TEHAS_BRANCH, "main"), "branch main"),
        (
            text.replace("unsigned\n", "unsigned\ntag v1.2.0\n"),
            "one form or the other",
        ),
        (
            text.replace("unsigned\n", &format!("unsigned\nkit {c}\n")),
            "a kit line",
        ),
        (text.replace(&c, &c[..12]), "is not a commit"),
        (
            text.replace(&format!("commit {c}\n"), ""),
            "names no commit",
        ),
    ] {
        let err = Manifest::parse(&bad).unwrap_err();
        assert!(err.contains(why), "{why}: {err}");
    }
    let (t, _) = sample();
    let tag = t.render();
    let err =
        Manifest::parse(&tag.replace("tag v0.25.6\n", "tag v0.25.6\nunsigned\n")).unwrap_err();
    assert!(err.contains("one form or the other"), "{err}");
}

#[test]
fn a_plain_check_takes_only_a_tag_and_check_branch_only_a_commit() {
    let (tag, _) = sample();
    let (commit, files) = sample_commit();
    assert_eq!(pin_refused(&tag, false), None);
    assert_eq!(pin_refused(&commit, true), None);
    let why = pin_refused(&commit, false).expect("a plain check refuses a commit pull");
    assert!(
        why.contains("unsigned")
            && why.contains(INDUSTRY_BRANCH)
            && why.contains(commit.commit.as_str()),
        "{why}"
    );
    let why = pin_refused(&tag, true).expect("check --branch refuses a tag");
    assert!(why.contains("not a branch pull"), "{why}");
    let kit: BTreeMap<String, Vec<u8>> = [(format!("{KIT}feed.js"), b"feed".to_vec())].into();
    let err = with_kit(&commit, &files, &kit, &self::commit('d')).unwrap_err();
    assert!(err.contains("pull --commit"), "{err}");
}

#[test]
fn a_commit_pull_takes_only_a_full_sha() {
    Commit::parse(&"a".repeat(40)).unwrap();
    for bad in [
        "a".repeat(12),
        TEHAS_BRANCH.to_owned(),
        "main".to_owned(),
        "A".repeat(40),
        "g".repeat(40),
        format!("{}0", "a".repeat(40)),
        String::new(),
    ] {
        let err = Commit::parse(&bad).unwrap_err();
        assert!(err.contains("40 lower-case hex"), "{bad}: {err}");
    }
}

/// The commit's hash at HEAD of `dir`.
fn head(dir: &std::path::Path) -> String {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_commit_pull_takes_only_a_commit_the_branch_reaches() {
    let tehas = TestDir::new("xtask-branch");
    std::fs::write(tehas.join("a"), "a").unwrap();
    git(&tehas, &["init", "-q", "-b", TEHAS_BRANCH]);
    git(&tehas, &["add", "."]);
    git(&tehas, &["commit", "-q", "-m", "a"]);
    let behind = head(&tehas);
    git(&tehas, &["commit", "-q", "--allow-empty", "-m", "b"]);
    let tip = head(&tehas);
    git(&tehas, &["checkout", "-q", "-b", "elsewhere"]);
    git(&tehas, &["commit", "-q", "--allow-empty", "-m", "off"]);
    let off = head(&tehas);
    let remote = tehas.to_string_lossy().into_owned();

    let reach = |commit: &str, branch: &str| {
        let commit = Commit::parse(commit)?;
        let scratch = TestDir::new("xtask-branch-scratch");
        on_branch(&remote, branch, &commit, &scratch)
    };
    reach(&behind, TEHAS_BRANCH).unwrap();
    reach(&tip, TEHAS_BRANCH).unwrap();
    let err = reach(&off, TEHAS_BRANCH).unwrap_err();
    assert!(err.contains("does not reach"), "{err}");
    let err = reach(&"0".repeat(40), TEHAS_BRANCH).unwrap_err();
    assert!(err.contains("does not reach"), "{err}");
    let err = reach(&tip[..12], TEHAS_BRANCH).unwrap_err();
    assert!(err.contains("40 lower-case hex"), "{err}");
    let err = reach(&tip, "no-such-branch").unwrap_err();
    assert!(err.contains("no branch"), "{err}");

    // A branch moved so it no longer reaches the pinned commit.
    git(&tehas, &["checkout", "-q", "--orphan", "other"]);
    git(&tehas, &["commit", "-q", "-m", "a new root"]);
    git(&tehas, &["branch", "-f", TEHAS_BRANCH, "other"]);
    let err = reach(&tip, TEHAS_BRANCH).unwrap_err();
    assert!(err.contains("does not reach"), "{err}");
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.org",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_kit_is_taken_from_a_checkouts_committed_files() {
    let dir = TestDir::new("xtask-kit");
    let files = kit(&[("feed.js", "feed"), ("vendor/solid.js", "solid")]);
    for (p, d) in &files {
        let to = dir.join(KIT).join(p);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, d).unwrap();
    }
    std::fs::write(dir.join("README.md"), "not the kit").unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "kit"]);
    // Not committed, so not taken.
    std::fs::write(dir.join(KIT).join("feed.js"), "edited").unwrap();
    std::fs::write(dir.join(KIT).join("new.js"), "new").unwrap();

    let (_, got) = pull_kit(&dir, None).unwrap();
    let want: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(p, d)| (format!("{KIT}{p}"), d.clone()))
        .collect();
    assert_eq!(got, want);

    std::fs::write(dir.join(KIT).join("feed.js"), "feed?").unwrap();
    git(&dir, &["commit", "-q", "-am", "edit the kit by hand"]);
    let err = pull_kit(&dir, None).unwrap_err();
    assert_eq!(err, "kit feed.js: not the file its MANIFEST names");
}

#[test]
fn the_kit_is_taken_at_the_commit_named_and_not_at_head() {
    let dir = TestDir::new("xtask-kit-at");
    let first = kit(&[("feed.js", "feed")]);
    for (p, d) in &first {
        let to = dir.join(KIT).join(p);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, d).unwrap();
    }
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "kit"]);
    let at = String::from_utf8(
        std::process::Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&dir)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    for (p, d) in kit(&[("feed.js", "feed2"), ("press.js", "press")]) {
        std::fs::write(dir.join(KIT).join(p), d).unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "kit 2"]);

    let (commit, got) = pull_kit(&dir, Some(&at)).unwrap();
    assert_eq!(commit.as_str(), at);
    let want: BTreeMap<String, Vec<u8>> = first
        .iter()
        .map(|(p, d)| (format!("{KIT}{p}"), d.clone()))
        .collect();
    assert_eq!(got, want);
    let (head, _) = pull_kit(&dir, None).unwrap();
    assert_ne!(head.as_str(), at);

    let short = pull_kit(&dir, Some(&at[..12])).unwrap_err();
    assert!(short.contains("40 lower-case hex"), "{short}");
    let missing = pull_kit(&dir, Some(&"0".repeat(40))).unwrap_err();
    assert!(missing.contains("no commit"), "{missing}");
}

#[test]
fn the_front_pin_names_the_front_of_its_tag_and_its_hash() {
    // The front is no asset of its own: the signed release tarball carries
    // it as a member, and the pin names that member, which is what the
    // host looks for when it reads the front out of the package.
    assert_eq!(
        provision::layout::TEHAS_FRONT_MEMBER,
        "libexec/front/tehas-front"
    );
    let pin = front_pin("v1.2.0", b"front");
    let lines: Vec<&str> = pin.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        lines,
        [
            "tag v1.2.0".to_owned(),
            format!("file {} libexec/front/tehas-front", sha256_hex(b"front")),
        ]
    );
    let committed = std::fs::read_to_string(root().join(FRONT_PIN)).unwrap();
    assert!(committed.starts_with("# The tehas front"), "{committed}");
    assert!(
        committed.contains("file ") && committed.contains("libexec/front/tehas-front"),
        "{committed}"
    );
}

#[test]
fn a_front_with_no_good_signature_is_refused() {
    let key = std::fs::read_to_string(root().join(VENDOR).join(KEY)).unwrap();
    let file = provision::layout::tehas_tarball("v1.2.0");
    // Bytes that are no tarball at all: a tar read would have said
    // something else, so the signature is what stopped this.
    let err = front_pin_from(
        &key,
        b"front",
        "not a signature",
        &format!("{}  x", sha256_hex(b"front")),
        "v1.2.0",
    )
    .unwrap_err();
    assert!(err.contains(&format!("{file}'s signature")), "{err}");
    // A real tar holding the front both under the asset name and under
    // the member name the pin step reads it by, with its own correct hash
    // line: the same refusal stops it, and no pin comes back. The member
    // stands there under the name of its own, so this refusal can only
    // come from the signature, not from a front the tar does not carry.
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert(provision::layout::tehas_front("v1.2.0"), b"front".to_vec());
    files.insert(
        provision::layout::TEHAS_FRONT_MEMBER.to_owned(),
        b"front".to_vec(),
    );
    let tar = source_of("tehas-v1.2.0", &files);
    let err = front_pin_from(
        &key,
        &tar,
        "not a signature",
        &format!("{}  x", sha256_hex(&tar)),
        "v1.2.0",
    )
    .unwrap_err();
    assert!(err.contains(&format!("{file}'s signature")), "{err}");
}

#[test]
fn the_job_takes_a_commit_pull_only_into_industrys_v2_branch() {
    let (tag, _) = sample();
    let (pulled, _) = sample_commit();
    for base in [INDUSTRY_BRANCH, "main", ""] {
        assert_eq!(check_mode(&tag, base), Ok(Mode::Plain), "{base:?}");
    }
    assert_eq!(check_mode(&pulled, INDUSTRY_BRANCH), Ok(Mode::Branch));
    for (base, on) in [
        ("main", "a pull request into main"),
        ("", "a push"),
        (
            "refactor/coding-standard-v3",
            "into refactor/coding-standard-v3",
        ),
    ] {
        let why = check_mode(&pulled, base).unwrap_err();
        assert!(
            why.contains("unsigned") && why.contains(on),
            "{base:?}: {why}"
        );
    }
}

#[test]
fn the_pin_file_names_what_the_manifest_names() {
    for (m, files) in [sample(), sample_commit()] {
        let dir = TestDir::new("xtask-vendored-pin");
        xtask::write(&dir, &m, &files).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(PIN)).unwrap(), m.name());
        assert_eq!(check_folder(&dir).unwrap(), m);
        std::fs::write(dir.join(PIN), "v9.9.9").unwrap();
        let err = check_folder(&dir).unwrap_err();
        assert!(err.starts_with("PIN: \"v9.9.9\""), "{err}");
        std::fs::remove_file(dir.join(PIN)).unwrap();
        assert!(check_folder(&dir).unwrap_err().starts_with("PIN: "));
    }
}

/// A gzipped tarball of `files` below one top folder, as codeload gives a
/// commit's source.
fn source_of(top: &str, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, data) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        builder
            .append_data(&mut h, format!("{top}/{path}"), &data[..])
            .unwrap();
    }
    let raw = builder.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut gz, &raw).unwrap();
    gz.finish().unwrap()
}

#[test]
fn a_commit_source_with_every_file_and_the_trusted_key_is_taken() {
    let key = std::fs::read_to_string(root().join(VENDOR).join(KEY)).unwrap();
    let at = commit('e');
    let top = format!("tehas-{at}");
    let mut source: BTreeMap<String, Vec<u8>> = RELEASE_FILES
        .iter()
        .map(|p| ((*p).to_owned(), p.as_bytes().to_vec()))
        .collect();
    source.insert(KEY.into(), key.clone().into_bytes());
    source.insert("host/fun/IBMPlexSans-400.woff2".into(), b"font".to_vec());
    source.insert(format!("{KIT}feed.js"), b"feed".to_vec());
    source.insert("api/status.busy.json".into(), b"{}".to_vec());
    source.insert("console/ports/Cargo.toml".into(), b"[package]".to_vec());
    source.insert("console/ports/src/lib.rs".into(), b"//! ports".to_vec());
    source.insert(
        "console/adapter-api/Cargo.toml".into(),
        b"[package]".to_vec(),
    );
    source.insert(
        "console/adapter-api/src/lib.rs".into(),
        b"//! the adapter's world".to_vec(),
    );
    source.insert(
        "console/adapter-api/src/caller.rs".into(),
        b"// caller".to_vec(),
    );
    for file in ["Cargo.toml", "src/lib.rs"] {
        let path = format!("console/plugin-manifest/{file}");
        source.insert(path, b"the reader".to_vec());
    }
    source.insert(
        "console/ops/src/update/release.rs".into(),
        b"//! release".to_vec(),
    );
    source.insert("LICENSE".into(), b"Apache License".to_vec());
    source.insert("NOTICE".into(), b"tehas".to_vec());
    source.insert("host/env.sh".into(), b"not taken".to_vec());
    source.insert("LICENSE.md".into(), b"not taken".to_vec());

    let (m, files) = take_commit(&at, &source_of(&top, &source), &key).unwrap();
    assert_eq!(
        m.pin,
        Pin::Commit {
            branch: TEHAS_BRANCH.into()
        }
    );
    assert_eq!(m.commit, at);
    assert!(!files.contains_key("host/env.sh"));
    assert!(!files.contains_key("LICENSE.md"));
    assert_eq!(files["LICENSE"], b"Apache License");
    assert_eq!(files["NOTICE"], b"tehas");
    assert_eq!(files["console/adapter-api/src/caller.rs"], b"// caller");
    assert_eq!(files.len(), source.len() - 2);
    assert!(differences(&m, &files).is_empty());

    let mut missing = source.clone();
    missing.remove("host/labels.tsv");
    let err = take_commit(&at, &source_of(&top, &missing), &key).unwrap_err();
    assert_eq!(
        err,
        format!("tehas-app/tehas-factory at commit {at} has no host/labels.tsv")
    );
    let mut fontless = source.clone();
    fontless.remove("host/fun/IBMPlexSans-400.woff2");
    let err = take_commit(&at, &source_of(&top, &fontless), &key).unwrap_err();
    assert!(err.ends_with("has no fonts"), "{err}");
    let mut no_api = source.clone();
    no_api.remove("api/status.busy.json");
    let err = take_commit(&at, &source_of(&top, &no_api), &key).unwrap_err();
    assert!(
        err.ends_with("has no api/ at commit eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"),
        "{err}"
    );
    let mut no_ports = source.clone();
    no_ports.remove("console/ports/src/lib.rs");
    let err = take_commit(&at, &source_of(&top, &no_ports), &key).unwrap_err();
    assert!(err.ends_with("has no console/ports/src/lib.rs"), "{err}");
    // The caller's half is what industry links: a source whose adapter's
    // api crate has no manifest or lib is refused by those names.
    for want in [
        "console/adapter-api/Cargo.toml",
        "console/adapter-api/src/lib.rs",
    ] {
        let mut no_adapter = source.clone();
        no_adapter.remove(want);
        let err = take_commit(&at, &source_of(&top, &no_adapter), &key).unwrap_err();
        assert!(err.ends_with(&format!("has no {want}")), "{err}");
    }
    // The update module's release.rs is what the same-tag law reads: a
    // source without it is refused by that name.
    let mut no_update = source.clone();
    no_update.remove("console/ops/src/update/release.rs");
    let err = take_commit(&at, &source_of(&top, &no_update), &key).unwrap_err();
    assert!(
        err.ends_with("has no console/ops/src/update/release.rs"),
        "{err}"
    );
    for legal in LEGAL {
        let mut unlicensed = source.clone();
        unlicensed.remove(legal);
        let err = take_commit(&at, &source_of(&top, &unlicensed), &key).unwrap_err();
        assert!(err.ends_with(&format!("has no {legal}")), "{err}");
    }
    let mut other_key = source;
    other_key.insert(
        KEY.into(),
        b"untrusted comment: another key\nRWQ\n".to_vec(),
    );
    let err = take_commit(&at, &source_of(&top, &other_key), &key).unwrap_err();
    assert!(
        err.contains("a release key other than the trusted one"),
        "{err}"
    );
}

/// The names the vendored theme gives its tokens: `--good`, `--font` and so on.
fn theme_tokens(css: &str) -> std::collections::BTreeSet<String> {
    css.lines()
        .filter_map(|l| l.trim_start().strip_prefix("--"))
        .filter_map(|l| l.split_once(':'))
        .map(|(name, _)| name.to_owned())
        .collect()
}

#[test]
fn no_theme_token_or_font_file_is_a_copy() {
    let fun = read_folder(&root().join("vendor/tehas/host/fun")).unwrap();
    let theme = String::from_utf8(fun["theme-beesknees26.css"].clone()).unwrap();
    let tokens = theme_tokens(&theme);
    assert!(
        tokens.contains("good") && tokens.contains("font"),
        "{tokens:?}"
    );
    let crates = read_folder(&root().join("crates")).unwrap();
    for (path, bytes) in &crates {
        for (name, original) in &fun {
            assert!(bytes != original, "crates/{path} is a copy of {name}");
        }
        for ext in [".woff2", ".woff", ".ttf", ".otf"] {
            assert!(
                !path.ends_with(ext),
                "crates/{path}: fonts come from the pull step"
            );
        }
        if path.ends_with(".css") || path.ends_with(".html") {
            let text = String::from_utf8_lossy(bytes);
            let own: Vec<String> = theme_tokens(&text)
                .into_iter()
                .filter(|t| tokens.contains(t))
                .collect();
            assert!(own.is_empty(), "crates/{path} sets the theme's {own:?}");
        }
    }
}

/// The four members of a release's adapter package, as bytes named by path.
fn members() -> BTreeMap<String, Vec<u8>> {
    ADAPTER_MEMBERS
        .iter()
        .map(|p| ((*p).to_owned(), p.as_bytes().to_vec()))
        .collect()
}

/// A vendored folder with a world: the four WIT files and the shape record,
/// and three files that are not the world: one beside it, one deeper, and
/// one that reads like the shapes but is not.
fn world() -> BTreeMap<String, Vec<u8>> {
    [
        ("api/adapter/adapter.wit".to_owned(), b"wit a".to_vec()),
        ("api/adapter/blobs.wit".to_owned(), b"wit b".to_vec()),
        ("api/adapter/http.wit".to_owned(), b"wit h".to_vec()),
        ("api/adapter/log.wit".to_owned(), b"wit l".to_vec()),
        (
            "api/adapter/shapes-2.0.0.txt".to_owned(),
            b"shapes".to_vec(),
        ),
        (
            "api/adapter/component.pin".to_owned(),
            b"not the world".to_vec(),
        ),
        (
            "api/adapter/deep/other.wit".to_owned(),
            b"not the world".to_vec(),
        ),
        (
            "api/adapter/shapes.json".to_owned(),
            b"not the world".to_vec(),
        ),
        ("api/adapter-routes.sample.json".to_owned(), b"{}".to_vec()),
    ]
    .into()
}

#[test]
fn the_world_is_the_wit_and_the_shapes_directly_below_it() {
    for take in [
        "api/adapter/adapter.wit",
        "api/adapter/blobs.wit",
        "api/adapter/http.wit",
        "api/adapter/log.wit",
        "api/adapter/shapes-2.0.0.txt",
        "api/adapter/shapes-2.1.0-beta.3.txt",
    ] {
        assert!(is_world_file(take), "{take}");
    }
    for leave in [
        "api/adapter/component.pin",
        "api/adapter/shapes.json",
        "api/adapter/deep/adapter.wit",
        "api/adapter/",
        "api/adapter-routes.sample.json",
        "api/adapterx/adapter.wit",
        "console/adapter-api/src/words.rs",
        "host/labels.tsv",
    ] {
        assert!(!is_world_file(leave), "{leave}");
    }
}

#[test]
fn the_adapter_pin_names_the_release_its_members_and_the_shapes() {
    assert_eq!(
        provision::layout::tehas_tarball("v1.2.0"),
        "tehas-v1.2.0-linux-x86_64.tar.gz"
    );
    let pin = AdapterPin::of("v1.2.0", b"tarball", &members(), &world()).unwrap();
    let mut want = vec![
        "tag v1.2.0".to_owned(),
        format!(
            "release {} tehas-v1.2.0-linux-x86_64.tar.gz",
            sha256_hex(b"tarball")
        ),
    ];
    for path in ADAPTER_MEMBERS {
        want.push(format!("file {} {path}", sha256_hex(path.as_bytes())));
    }
    want.push(format!("shapes {}", shapes_hash(&world())));
    let lines: Vec<String> = pin
        .render()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(String::from)
        .collect();
    assert_eq!(lines, want);
    assert_eq!(AdapterPin::parse(&pin.render()).unwrap(), pin);
    // The shapes hold the world alone: the pin ignores every file that is
    // not the world, however it changes.
    let mut other = world();
    other.insert(
        "api/adapter/component.pin".to_owned(),
        b"a new sum".to_vec(),
    );
    other.insert("host/labels.tsv".to_owned(), b"tehas:ready\n".to_vec());
    assert_eq!(
        shapes_hash(&other),
        pin.shapes,
        "a file that is not the world"
    );
    let mut moved = world();
    moved.insert(
        "api/adapter/adapter.wit".to_owned(),
        b"an edited world".to_vec(),
    );
    assert_ne!(
        shapes_hash(&moved),
        pin.shapes,
        "an edited world is the same hash"
    );
}

#[test]
fn an_adapter_pin_that_does_not_read_is_refused() {
    let pin = AdapterPin::of("v1.2.0", b"tarball", &members(), &world()).unwrap();
    let good = pin.render();
    let release_line = format!("release {} tehas-v1.2.0-linux-x86_64.tar.gz", pin.release);
    let member_line = format!(
        "file {} libexec/tehas-adapter",
        pin.files["libexec/tehas-adapter"]
    );
    let cases: Vec<(String, &str)> = vec![
        (good.replace("tag v1.2.0\n", ""), "names no tag"),
        (good.replace("tag v1.2.0", "tag main"), "not a release tag"),
        (
            good.replace(&format!("{release_line}\n"), ""),
            "names no release",
        ),
        (
            good.replace(
                "tehas-v1.2.0-linux-x86_64.tar.gz",
                "tehas-factory-v1.2.0.tar.gz",
            ),
            "the release is",
        ),
        (
            good.replace(&format!("{member_line}\n"), ""),
            "has no file line for libexec/tehas-adapter",
        ),
        (
            format!(
                "{good}file {} libexec/extra\n",
                pin.files["libexec/tehas-adapter"]
            ),
            "a file it should not name: libexec/extra",
        ),
        (
            good.replace(&pin.shapes, &pin.shapes[..63]),
            "64 lower-case hex",
        ),
        (
            good.replace(&format!("shapes {}", pin.shapes), "shapes"),
            "a line it cannot read",
        ),
        (
            good.replace(&format!("shapes {}\n", pin.shapes), ""),
            "names no shapes",
        ),
        (format!("{good}extra words here\n"), "a line it cannot read"),
    ];
    for (bad, why) in cases {
        let err = AdapterPin::parse(&bad).unwrap_err();
        assert!(err.contains(why), "{why}: {err}");
    }
    assert!(AdapterPin::parse(&good).is_ok());
}

#[test]
fn the_check_refuses_a_pin_that_is_not_the_vendored_world() {
    let dir = TestDir::new("xtask-adapter-pin");
    let (m, files) = sample();
    xtask::write(&dir, &m, &files).unwrap();
    let to = dir.join("tehas-adapter.pin");
    let write_world = |dir: &std::path::Path, wit: &str| {
        for (name, bytes) in [
            ("adapter.wit", wit),
            ("blobs.wit", "wit b"),
            ("http.wit", "wit h"),
            ("log.wit", "wit l"),
            ("shapes-2.0.0.txt", "shapes"),
            ("component.pin", "not the world"),
        ] {
            std::fs::write(dir.join("api/adapter").join(name), bytes).unwrap();
        }
    };
    std::fs::create_dir_all(dir.join("api/adapter")).unwrap();
    write_world(&dir, "wit a");
    let pin = AdapterPin::of(
        "v1.2.0",
        b"tarball",
        &members(),
        &read_folder(&dir).unwrap(),
    )
    .unwrap();
    std::fs::write(&to, pin.render()).unwrap();
    assert_eq!(adapter_pin_refused(&to, &dir), None);
    // The world moves under the pin: the check says so by that name.
    std::fs::write(dir.join("api/adapter/adapter.wit"), "an edited world").unwrap();
    let why = adapter_pin_refused(&to, &dir).expect("an edited world is refused");
    assert!(why.contains("shapes"), "{why}");
    write_world(&dir, "wit a");
    assert_eq!(adapter_pin_refused(&to, &dir), None);
    // A pin that is gone is refused too: a folder alone claims nothing.
    std::fs::remove_file(&to).unwrap();
    let why = adapter_pin_refused(&to, &dir).expect("a missing pin is refused");
    assert!(why.contains(ADAPTER_PIN), "{why}");
}

#[test]
fn the_adapter_pin_and_the_vendored_folder_name_one_world() {
    let text = std::fs::read_to_string(root().join(ADAPTER_PIN)).unwrap();
    assert!(
        text.starts_with("# The adapter host industry runs"),
        "{text}"
    );
    let pin = AdapterPin::parse(&text).unwrap();
    assert_eq!(pin.render(), text, "the pin is as the step writes it");
    assert!(release_tag(&pin.tag).is_some(), "{}", pin.tag);
    assert_eq!(
        pin.shapes,
        shapes_hash(&read_folder(&root().join(VENDOR)).unwrap()),
        "the pin and the folder name one world"
    );
    let mut members = ADAPTER_MEMBERS.to_vec();
    members.sort_unstable();
    assert_eq!(pin.files.keys().collect::<Vec<_>>(), members);
}

/// The vetted list, from the repository's root.
const LIST: &str = "vendor/tehas/api/plugins-default";

#[test]
fn the_redact_table_is_the_vendored_entrys() {
    assert_eq!(redact_shapes_refused(&root()), None);
    let dir = TestDir::new("xtask-redact-shapes");
    for path in [LIST, REDACT_SHAPES] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::copy(root().join(path), dir.join(path)).unwrap();
    }
    assert_eq!(redact_shapes_refused(&dir), None);
    // A table edited by hand is refused, and so is one that is gone.
    let table = std::fs::read_to_string(dir.join(REDACT_SHAPES)).unwrap();
    let edited = table.replacen(", 16)", ", 17)", 1);
    assert_ne!(edited, table);
    std::fs::write(dir.join(REDACT_SHAPES), edited).unwrap();
    let why = redact_shapes_refused(&dir).expect("an edited table is refused");
    assert!(why.contains(REDACT_SHAPES), "{why}");
    std::fs::remove_file(dir.join(REDACT_SHAPES)).unwrap();
    let why = redact_shapes_refused(&dir).expect("a missing table is refused");
    assert!(why.contains(REDACT_SHAPES), "{why}");
    // A list that moves under the table is refused as well.
    std::fs::write(dir.join(REDACT_SHAPES), &table).unwrap();
    let list = std::fs::read_to_string(dir.join(LIST)).unwrap();
    let moved = list.replacen("\"least\": 16", "\"least\": 15", 1);
    assert_ne!(moved, list);
    std::fs::write(dir.join(LIST), moved).unwrap();
    assert!(redact_shapes_refused(&dir).is_some());
}

/// The files of a pull whose vetted list has these entries: a plugin's name,
/// its policy, and its `token_shapes` as JSON, or none for no such field.
fn vetted(entries: &[(&str, &str, Option<&str>)]) -> BTreeMap<String, Vec<u8>> {
    let entries: Vec<String> = entries
        .iter()
        .map(|(plugin, policy, shapes)| {
            let shapes = shapes.map_or(String::new(), |s| format!(r#", "token_shapes": {s}"#));
            format!(r#"{{"plugin": "{plugin}", "entry": {{"policy": "{policy}"{shapes}}}}}"#)
        })
        .collect();
    let list = format!(r#"{{"api": 1, "entries": [{}]}}"#, entries.join(", "));
    BTreeMap::from([("api/plugins-default".to_owned(), list.into_bytes())])
}

/// One row of `token_shapes`.
fn row(prefix: &str, least: usize) -> String {
    format!(r#"{{"prefix": "{prefix}", "rest": "alnum", "least": {least}}}"#)
}

const ADAPTER: &str = "tehas:adapter@3.0.0";
const PLUGIN: &str = "tehas:plugin@3.0.0";

#[test]
fn the_shapes_of_every_entry_are_taken_in_the_lists_order() {
    let sixteen: Vec<String> = (10..26).map(|i| row(&format!("b{i}_"), 10)).collect();
    let text = redact_shapes(&vetted(&[
        ("one", ADAPTER, Some(&format!("[{}]", row("a1_", 64)))),
        ("none", PLUGIN, None),
        ("null", PLUGIN, Some("null")),
        ("two", PLUGIN, Some(&format!("[{}]", sixteen.join(", ")))),
        (
            "three",
            ADAPTER,
            Some(&format!("[{}]", row("Sixteen-Long_16_", 20))),
        ),
    ]))
    .unwrap();
    let rows: Vec<&str> = text.lines().filter(|l| l.starts_with("    (")).collect();
    assert_eq!(rows.len(), 18, "{text}");
    assert_eq!(rows[0], r#"    ("a1_", 64),"#);
    assert_eq!(rows[1], r#"    ("b10_", 10),"#);
    assert_eq!(rows[17], r#"    ("Sixteen-Long_16_", 20),"#);
    assert!(text.contains("HOST: [(&str, usize); 18]"), "{text}");
}

#[test]
fn an_entry_whose_shapes_would_blind_the_mask_is_refused() {
    let seventeen: Vec<String> = (10..27).map(|i| row(&format!("b{i}_"), 16)).collect();
    let good = format!("[{}]", row("good_", 16));
    for (what, policy, shapes) in [
        ("no field", ADAPTER, None),
        ("null", ADAPTER, Some("null".to_owned())),
        ("an empty list", ADAPTER, Some("[]".to_owned())),
        (
            "17 rows",
            PLUGIN,
            Some(format!("[{}]", seventeen.join(", "))),
        ),
        (
            "a prefix of 2",
            PLUGIN,
            Some(format!("[{}]", row("a_", 16))),
        ),
        (
            "a prefix of 17",
            PLUGIN,
            Some(format!("[{}]", row("seventeen_long_17", 16))),
        ),
        (
            "a prefix with a dot",
            PLUGIN,
            Some(format!("[{}]", row("ab.c", 16))),
        ),
        (
            "a prefix of letters alone",
            PLUGIN,
            Some(format!("[{}]", row("token", 16))),
        ),
        ("a least of 9", PLUGIN, Some(format!("[{}]", row("ab_", 9)))),
        (
            "a least of 65",
            PLUGIN,
            Some(format!("[{}]", row("ab_", 65))),
        ),
        (
            "one prefix twice in one entry",
            PLUGIN,
            Some(format!("[{}, {}]", row("ab_", 16), row("ab_", 20))),
        ),
        ("a prefix another entry has", PLUGIN, Some(good.clone())),
    ] {
        // The entry before it is good: its shapes do not excuse the bad one.
        let files = vetted(&[
            ("fine", ADAPTER, Some(&good)),
            ("the-bad-one", policy, shapes.as_deref()),
        ]);
        let why = redact_shapes(&files).expect_err(what);
        assert!(why.contains("the-bad-one"), "{what}: {why}");
    }
    // No entry with a shape, no list, and one that does not read.
    assert!(redact_shapes(&vetted(&[("p", PLUGIN, None)])).is_err());
    assert!(redact_shapes(&BTreeMap::new()).is_err());
    let broken = BTreeMap::from([("api/plugins-default".to_owned(), b"{".to_vec())]);
    assert!(redact_shapes(&broken).is_err());
}

#[test]
fn a_pull_writes_the_table_beside_the_folder_and_a_refused_one_writes_nothing() {
    let dir = TestDir::new("xtask-write-pull");
    std::fs::create_dir_all(dir.join(REDACT_SHAPES).parent().unwrap()).unwrap();
    let pulled = |shapes: Option<&str>| {
        let files = vetted(&[("fine", ADAPTER, shapes)]);
        let manifest = Manifest::of(
            Pin::Commit {
                branch: TEHAS_BRANCH.to_owned(),
            },
            &commit('c'),
            &files,
        );
        (manifest, files)
    };
    let (manifest, files) = pulled(Some(&format!("[{}]", row("good_", 16))));
    write_pull(&dir, &manifest, &files).unwrap();
    assert_eq!(check_folder(&dir.join(VENDOR)).unwrap(), manifest);
    assert_eq!(redact_shapes_refused(&dir), None);
    let table = std::fs::read_to_string(dir.join(REDACT_SHAPES)).unwrap();
    assert!(table.contains("good_"), "{table}");

    let (refused, files) = pulled(None);
    let why = write_pull(&dir, &refused, &files).expect_err("an adapter with no shapes");
    assert!(why.contains("fine"), "{why}");
    assert_eq!(check_folder(&dir.join(VENDOR)).unwrap(), manifest);
    let after = std::fs::read_to_string(dir.join(REDACT_SHAPES)).unwrap();
    assert_eq!(after, table);
}

/// The trial of the factory's main takes the head its branch names, and
/// no other ref's (tehas-app/tehas-industry#3459).
#[test]
fn a_trial_takes_the_head_of_its_branch() {
    let listed = format!(
        "{a}\trefs/heads/mainline\n{b}\trefs/heads/{TRIAL_BRANCH}\n{a}\trefs/tags/{TRIAL_BRANCH}\n",
        a = "a".repeat(40),
        b = "b".repeat(40),
    );
    assert_eq!(branch_head(&listed, TRIAL_BRANCH).unwrap(), commit('b'));
    assert!(branch_head("", TRIAL_BRANCH).is_err());
    let short = format!("{}\trefs/heads/{TRIAL_BRANCH}\n", "b".repeat(12));
    assert!(branch_head(&short, TRIAL_BRANCH).is_err());
}

/// The trial of main never passes as a pin: its manifest names a branch
/// beside a tag, which the parse refuses, so no check takes the folder and
/// it cannot merge. The tag line is the one the laws hold the PIN to.
#[test]
fn a_trial_of_main_is_refused_as_a_pin() {
    let files = BTreeMap::from([("api/a.json".to_owned(), b"{}".to_vec())]);
    let trial = Manifest::of(
        Pin::Commit {
            branch: TRIAL_BRANCH.to_owned(),
        },
        &commit('c'),
        &files,
    );
    assert!(Manifest::parse(&trial.render()).is_err());
    let text = trial_manifest(&trial, "v2.2.3");
    assert!(text.lines().any(|l| l == "tag v2.2.3"));
    assert!(text.lines().any(|l| l == format!("branch {TRIAL_BRANCH}")));
    assert!(Manifest::parse(&text).is_err());
}

/// Tags as `git ls-remote --tags` lists them.
fn listed(tags: &[&str]) -> String {
    let sha = "d".repeat(40);
    tags.iter()
        .map(|t| format!("{sha}\trefs/tags/{t}\n"))
        .collect()
}

/// The newest prerelease is by tehas's tag order, not by the listing's,
/// and a final or a tag of another shape is never one.
#[test]
fn the_newest_prerelease_is_by_tag_order() {
    let tags = listed(&[
        "v2.2.3",
        "v2.3.0-alpha.9",
        "v2.3.0-beta.10",
        "v2.3.0-beta.10^{}",
        "v2.3.0-beta.2",
        "v2.2.3-rc.1",
        "v9.0.0-preview.1",
        "v3.0.0",
    ]);
    let newest = newest_prerelease(&tags, "v2.2.3").unwrap();
    assert_eq!(newest.as_deref(), Some("v2.3.0-beta.10"));
    assert_eq!(newest_prerelease(&listed(&["v2.2.3"]), "v2.2.3"), Ok(None));
    assert_eq!(newest_prerelease("", "v2.2.3"), Ok(None));
    assert!(newest_prerelease(&tags, "main").is_err());
}

/// Once the final of a minor is out, its candidates are behind a pin of
/// it: no prerelease is ahead, and the trial has nothing to take.
#[test]
fn no_prerelease_is_ahead_of_a_pinned_final() {
    let tags = listed(&["v2.3.0-rc.2", "v2.3.0-rc.3", "v2.3.0", "v2.2.4"]);
    assert_eq!(newest_prerelease(&tags, "v2.3.0"), Ok(None));
    assert_eq!(newest_prerelease(&tags, "v2.3.0-rc.3"), Ok(None));
}

/// A prerelease ahead of the pin is taken, the newest of them, and one
/// behind it never is.
#[test]
fn the_newest_prerelease_ahead_of_the_pin_is_taken() {
    let tags = listed(&["v2.3.0-rc.3", "v2.3.0", "v2.4.0-alpha.1", "v2.4.0-beta.1"]);
    let newest = newest_prerelease(&tags, "v2.3.0").unwrap();
    assert_eq!(newest.as_deref(), Some("v2.4.0-beta.1"));
    let newest = newest_prerelease(&tags, "v2.3.0-rc.2").unwrap();
    assert_eq!(newest.as_deref(), Some("v2.4.0-beta.1"));
    let newest = newest_prerelease(&listed(&["v2.3.0-rc.2", "v2.3.0-rc.3"]), "v2.3.0-rc.2");
    assert_eq!(newest.unwrap().as_deref(), Some("v2.3.0-rc.3"));
}
