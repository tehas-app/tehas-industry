//! The recorded Obeya v2.0.0-rc.4 package, read by the real unpack and the
//! real vouch (tehas-app/tehas-industry#2584). The sample beside the other
//! recorded fixtures is that release's x86_64 tarball trimmed: every entry
//! under `plugin/` with its bytes as released (the tar headers are written
//! again, so they are not the release's own), and a stub in place of the
//! 10239968-byte program, so the test reads a package an annex actually
//! released and needs no program. Obeya's pack script and industry's reader
//! are two sides of one format, so a change on either side fails here before
//! it reaches a host. The variants a release must survive are built from the
//! sample's own entries, not made up. When Obeya's pin moves, the sample
//! moves with it.

use std::io::{Read, Write};

use tar::EntryType;

use super::{CAPS, contents_in, vouch};

/// The recorded release, and the file the trimmed copy is kept as.
const TAG: &str = "v2.0.0-rc.4";
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/obeya/tehas-obeya-v2.0.0-rc.4-linux-x86_64-trimmed.tar.gz"
);
const NAME: &str = "tehas-obeya-v2.0.0-rc.4-linux-x86_64-trimmed.tar.gz";

/// What the sample holds in place of the real program. The test never runs
/// a program, and `contents_in` only reads the bytes.
const STUB: &[u8] = b"#!/bin/sh\n\
     # Recorded sample stub for tehas-obeya: the real release program is\n\
     # 10239968 bytes and this test needs none of it.\n\
     exit 1\n";

/// The annex of the recorded package, and the release its tag stands for,
/// as [`vouch::annex_release`] folds it: what the room manifest claims in
/// `requires.annex`.
const ANNEX: &str = settings::view::annex::NAME;
const SPEC: &settings::view::annex::Spec = &settings::view::annex::OBEYA;
const RELEASE: &str = "2.0";

/// What the release's one embedded plugin is vouched with, as the release
/// ships them: the room plugin, its repository, its commit, and the sha256
/// of its index bytes.
const ROOM: &str = "room";
const REPO_ID: &str = "R_kgDOVzcirw";
const COMMIT: &str = "7206566eeac63490f29c482fac53c5d133a506c8";
const PACKAGE_SHA256: &str = "edb72011844a8be81487d5dad940815205c6995695b0e9440b60074253834b4a";

fn sample() -> Vec<u8> {
    std::fs::read(FIXTURE).expect("the recorded sample is beside the other fixtures")
}

/// The sample's entries in the tarball's order: its path as the tar holds
/// it, its kind, and its bytes.
fn entries() -> Vec<(String, EntryType, Vec<u8>)> {
    let mut out = Vec::new();
    let data = sample();
    let mut archive = tar::Archive::new(flate2::read::MultiGzDecoder::new(&data[..]));
    for entry in archive.entries().expect("the sample reads as a tarball") {
        let mut entry = entry.expect("an entry of the sample");
        let path = String::from_utf8(entry.path_bytes().to_vec()).expect("a path of the sample");
        let kind = entry.header().entry_type();
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .expect("the bytes of an entry");
        out.push((path, kind, bytes));
    }
    out
}

fn gzip(tar: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(tar).unwrap();
    gz.finish().unwrap()
}

/// `entries` as a tarball again, each path written into the header as it
/// is, exactly as [`super::contents_in`] read it.
fn rebuild(entries: &[(String, EntryType, Vec<u8>)]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (path, kind, data) in entries {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
        h.set_entry_type(*kind);
        h.set_mode(0o755);
        h.set_size(data.len() as u64);
        h.set_cksum();
        b.append(&h, &data[..]).unwrap();
    }
    gzip(&b.into_inner().unwrap())
}

/// The sample's bytes with one file's bytes replaced, its path otherwise
/// as recorded.
fn with(path: &str, bytes: Vec<u8>) -> Vec<u8> {
    let mut entries = entries();
    let entry = entries
        .iter_mut()
        .find(|(at, _, _)| at == path)
        .unwrap_or_else(|| panic!("the sample holds no {path}"));
    entry.2 = bytes;
    rebuild(&entries)
}

/// The checked package is what the release shipped: the stub program,
/// the recorded layout of `plugin/`, and one vouched plugin, the room,
/// with the repository, commit and package digest of the release.
#[test]
fn the_recorded_rc4_package_vouches_for_the_room_plugin() {
    assert_eq!(vouch::annex_release(TAG).unwrap(), RELEASE);
    let contents =
        contents_in(&sample(), NAME, SPEC.program, &CAPS).expect("the recorded package is refused");
    assert_eq!(
        contents.program, STUB,
        "the sample must hold the stub, not the release's program"
    );
    assert_eq!(contents.files.len(), 48, "the files of plugin/");
    assert_eq!(
        contents.dirs.join(" "),
        "plugin/ plugin/room/ plugin/room/dist/ plugin/room/dist/view/"
    );
    let plugins = vouch::checked(NAME, &contents.files, &contents.dirs, ANNEX, RELEASE)
        .expect("the recorded room plugin is refused");
    assert_eq!(plugins.len(), 1, "{plugins:?}");
    let room = &plugins[0];
    assert_eq!(room.name, ROOM);
    assert_eq!(room.repo_id, REPO_ID);
    assert_eq!(room.commit, COMMIT);
    assert_eq!(room.package_sha256, PACKAGE_SHA256);
}

/// A package whose index no longer names the digest of a file it lists is
/// refused: the first hex digit of one line's digest is changed in the
/// recorded bytes.
#[test]
fn a_changed_index_line_is_refused() {
    let mut bytes = sample_index();
    bytes[0] = if bytes[0] == b'0' { b'1' } else { b'0' };
    let data = with("plugin/room/tehas-package.sha256", bytes);
    let contents =
        contents_in(&data, NAME, SPEC.program, &CAPS).expect("the layout is still plain");
    let e = vouch::checked(NAME, &contents.files, &contents.dirs, ANNEX, RELEASE)
        .expect_err("an index that lies was accepted");
    assert!(e.contains("is not the digest its index names"), "{e}");
}

/// The bytes of the sample's index, read from the recorded tarball.
fn sample_index() -> Vec<u8> {
    entries()
        .into_iter()
        .find(|(at, _, _)| at == "plugin/room/tehas-package.sha256")
        .expect("the sample holds its index")
        .2
}

/// A manifest that claims its annex at another release is refused, read
/// before its index: the claim of the recorded manifest is changed in the
/// recorded bytes.
#[test]
fn a_changed_claim_is_refused() {
    let manifest = entries()
        .into_iter()
        .find(|(at, _, _)| at == "plugin/room/tehas-plugin.json")
        .expect("the sample holds its manifest")
        .2;
    let text = String::from_utf8(manifest.clone()).expect("the manifest is UTF-8");
    let claimed = "\"obeya\": \"2.0\"";
    assert!(
        text.contains(claimed),
        "the sample's claim is not the one this test changes"
    );
    let data = with(
        "plugin/room/tehas-plugin.json",
        text.replace(claimed, "\"obeya\": \"2.1\"").into_bytes(),
    );
    let contents =
        contents_in(&data, NAME, SPEC.program, &CAPS).expect("the layout is still plain");
    let e = vouch::checked(NAME, &contents.files, &contents.dirs, ANNEX, RELEASE)
        .expect_err("a manifest claiming another release was accepted");
    assert!(
        e.contains("requires.annex names obeya at 2.1: the release is 2.0"),
        "{e}"
    );
}

/// An entry outside `plugin/` besides the program stops the read of the
/// package, before anything is vouched: one recorded file added.
#[test]
fn an_extra_entry_outside_plugin_is_refused() {
    let mut entries = entries();
    entries.push((
        "notes.txt".to_owned(),
        EntryType::Regular,
        b"a note".to_vec(),
    ));
    let data = rebuild(&entries);
    let e = contents_in(&data, NAME, SPEC.program, &CAPS)
        .expect_err("an entry outside plugin/ was accepted");
    assert!(
        e.contains("besides tehas-obeya it may hold only files under plugin/"),
        "{e}"
    );
}
