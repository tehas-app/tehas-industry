//! [`unpack`] and its reader [`contents_in`]: Obeya's program comes out of
//! its release tarball only when the tarball holds a regular file named
//! `tehas-obeya` of at most [`PROGRAM_MAX`], and besides it only regular
//! files and directories under `plugin/`: no link of any kind, no device or
//! fifo, no absolute path, no `.` or `..` part, no entry but the program
//! outside `plugin/`, and at most [`PLUGIN_ENTRIES_MAX`] entries and
//! [`PLUGIN_BYTES_MAX`] bytes under it. The plugin folders there are
//! checked by [`vouch::checked`]: each is a plugin folder with a manifest
//! claiming this annex at this release and carrying one repository and
//! commit for the package, a `dist/`, `skills/` only when the manifest
//! names skill files, and an index naming every other file with the digest
//! of its bytes, sorted by path as bytes, each path once, ending with a
//! newline; its own bytes are the package digest. The tarballs are built
//! here, entry by entry, as no release packer would make them, and a
//! refusal leaves nothing on disk.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tar::EntryType;

use super::{
    CAPS, Caps, PADDING_MAX, PLUGIN_BYTES_MAX, PLUGIN_ENTRIES_MAX, PROGRAM_MAX, as_checked,
    contents_in, unpack, vouch,
};

const NAME: &str = "tehas-obeya-v1.0.0-linux-x86_64.tar.gz";
const PROGRAM: &[u8] = b"the program";
/// The annex and release the plugin manifests of these tests claim, and
/// the registry entry the recipe of these tests reads: Obeya's, whose
/// program these tarballs hold (#2527 A2).
const ANNEX: &str = settings::view::annex::NAME;
const SPEC: &settings::view::annex::Spec = &settings::view::annex::OBEYA;
/// The claim the manifests of these tests make: the release, not the tag.
const VERSION: &str = "1.1";
const REPO_ID: &str = "MDEwOlJlcG9zaXRvcnk0MjA3";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// One entry, its path written into the header as it is: `tar::Builder`
/// would refuse a path with `..` in it.
struct Entry<'a> {
    path: &'a [u8],
    kind: EntryType,
    data: &'a [u8],
    link: Option<&'a str>,
    /// The size the header says, when it is not the data's.
    size: Option<u64>,
}

fn file<'a>(path: &'a [u8], data: &'a [u8]) -> Entry<'a> {
    Entry {
        path,
        kind: EntryType::Regular,
        data,
        link: None,
        size: None,
    }
}

fn other(path: &[u8], kind: EntryType) -> Entry<'_> {
    Entry {
        path,
        kind,
        data: b"",
        link: None,
        size: None,
    }
}

fn gzip(tar: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(tar).unwrap();
    gz.finish().unwrap()
}

/// A PAX record, `<length> <key>=<value>\n`, its length counting itself.
fn pax(key: &str, value: &str) -> Vec<u8> {
    let body = format!(" {key}={value}\n");
    let mut len = body.len();
    while format!("{len}{body}").len() != len {
        len = format!("{len}{body}").len();
    }
    format!("{len}{body}").into_bytes()
}

fn tar_of(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for e in entries {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..e.path.len()].copy_from_slice(e.path);
        h.set_entry_type(e.kind);
        h.set_mode(0o755);
        h.set_size(e.size.unwrap_or(e.data.len() as u64));
        if let Some(link) = e.link {
            h.set_link_name(link).unwrap();
        }
        h.set_cksum();
        b.append(&h, e.data).unwrap();
    }
    b.into_inner().unwrap()
}

fn tarball(entries: &[Entry<'_>]) -> Vec<u8> {
    gzip(&tar_of(entries))
}

/// A directory to unpack into, `bin` inside it not there yet.
fn place(test: &str) -> (testing::TestDir, PathBuf) {
    let root = testing::TestDir::new(&format!("industry-obeya-unpack-{test}"));
    let bin = root.join("bin");
    (root, bin)
}

/// `data` refused with `want` in the refusal, and nothing left: no `bin`,
/// and nothing else beside it.
fn refused(test: &str, data: &[u8], want: &str) {
    let (root, bin) = place(test);
    let e = unpack(SPEC, data, NAME, VERSION, &bin).expect_err("refused");
    assert!(e.contains(want), "{test}: {e}");
    assert!(!bin.exists(), "{test}: {e}");
    assert_eq!(left_in(&root), Vec::<String>::new(), "{test}");
}

fn left_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

// --- A plugin folder, made as a release packs it ------------------------------------

/// What one plugin folder holds, with its paths read from the folder's
/// root: `(path, bytes)`.
type FolderFile = (String, Vec<u8>);

/// The manifest an embedded plugin carries: this `annex` at each release
/// of `annexes` in `requires.annex`, its repository and commit, and the
/// skill files it names. Unknown fields of the factory's manifest pass
/// over unread.
fn manifest_named(
    name: &str,
    annexes: &[(&str, &str)],
    repo_id: Option<&str>,
    commit: Option<&str>,
    skills: &[&str],
) -> Vec<u8> {
    let annex: serde_json::Map<String, serde_json::Value> = annexes
        .iter()
        .map(|(k, v)| ((*k).to_owned(), serde_json::Value::String((*v).to_owned())))
        .collect();
    let mut m = serde_json::Map::new();
    m.insert("plugin".to_owned(), serde_json::json!(2));
    m.insert("name".to_owned(), serde_json::json!(name));
    m.insert(
        "requires".to_owned(),
        serde_json::Value::Object(
            [("annex".to_owned(), serde_json::Value::Object(annex))]
                .into_iter()
                .collect(),
        ),
    );
    if let Some(id) = repo_id {
        m.insert("repo_id".to_owned(), serde_json::json!(id));
    }
    if let Some(c) = commit {
        m.insert("commit".to_owned(), serde_json::json!(c));
    }
    m.insert("skills".to_owned(), serde_json::json!(skills));
    serde_json::to_vec(&serde_json::Value::Object(m)).unwrap()
}

fn manifest_with(
    annexes: &[(&str, &str)],
    repo_id: Option<&str>,
    commit: Option<&str>,
    skills: &[&str],
) -> Vec<u8> {
    manifest_named("room", annexes, repo_id, commit, skills)
}

fn manifest(annex: &str, release: &str, skills: &[&str]) -> Vec<u8> {
    manifest_with(&[(annex, release)], Some(REPO_ID), Some(COMMIT), skills)
}

/// The files of the `room` folder claiming `release` in `requires.annex`.
fn room_files_claiming(release: &str) -> Vec<FolderFile> {
    let mut files: Vec<FolderFile> = vec![
        (vouch::MANIFEST.to_owned(), manifest(ANNEX, release, &[])),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
    ];
    let index = index_of(&files);
    files.push((vouch::INDEX.to_owned(), index));
    files
}

/// The index of a plugin folder: one `sha256sum` line for every file but
/// the index itself, sorted by path as bytes.
fn index_of(files: &[FolderFile]) -> Vec<u8> {
    let mut lines: Vec<(&str, Vec<u8>)> = files
        .iter()
        .filter(|(p, _)| p != vouch::INDEX)
        .map(|(p, b)| (p.as_str(), vouch::hex(b).into_bytes()))
        .collect();
    lines.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut out = Vec::new();
    for (path, sum) in lines {
        out.extend_from_slice(&sum);
        out.extend_from_slice(b"  ");
        out.extend_from_slice(path.as_bytes());
        out.push(b'\n');
    }
    out
}

/// The files of one plugin folder: its manifest, its `dist/`, and with
/// `skills` one skill file; and the index naming every one of them.
fn room_files(skills: bool) -> Vec<FolderFile> {
    let mut files: Vec<FolderFile> = vec![
        (
            vouch::MANIFEST.to_owned(),
            manifest(ANNEX, VERSION, if skills { &["skills/read"] } else { &[] }),
        ),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
    ];
    if skills {
        files.push(("skills/read/SKILL.md".to_owned(), b"# room skill".to_vec()));
    }
    let index = index_of(&files);
    files.push((vouch::INDEX.to_owned(), index));
    files
}

/// The same files with their index rewritten over them: what a builder
/// makes when the files change.
fn reindexed(files: &[FolderFile]) -> Vec<FolderFile> {
    let kept: Vec<FolderFile> = files
        .iter()
        .filter(|(p, _)| p != vouch::INDEX)
        .cloned()
        .collect();
    let index = index_of(&kept);
    let mut kept = kept;
    kept.push((vouch::INDEX.to_owned(), index));
    kept
}

/// The files of the folder `room` as the entries of [`vouch::checked`],
/// with the folder itself as its one directory entry.
fn folder_entries(folder: &str, files: &[FolderFile]) -> (Vec<vouch::EntryFile>, Vec<String>) {
    let entries = files
        .iter()
        .map(|(p, b)| vouch::EntryFile {
            path: format!("plugin/{folder}/{p}"),
            bytes: b.clone(),
        })
        .collect();
    (entries, vec![format!("plugin/{folder}/")])
}

/// `vouch::checked` refusing the good folder once `files` are replaced,
/// with `want` in the refusal.
fn refused_folder(test: &str, files: &[FolderFile], want: &str) {
    let (entries, dirs) = folder_entries("room", files);
    let e = match vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION) {
        Ok(_) => panic!("{test}: accepted"),
        Err(e) => e,
    };
    assert!(e.contains(want), "{test}: {e}");
}

/// The release tarball: the program and the files of one plugin folder at
/// their paths, as a release workflow packs them.
fn package(files: &[FolderFile]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_path(SPEC.program).unwrap();
    h.set_mode(0o755);
    h.set_size(PROGRAM.len() as u64);
    h.set_cksum();
    b.append(&h, PROGRAM).unwrap();
    for (path, bytes) in files {
        if path.is_empty() {
            continue; // the folder's own entry, added below when wanted
        }
        let mut h = tar::Header::new_gnu();
        h.set_path(format!("plugin/room/{path}")).unwrap();
        h.set_mode(0o644);
        h.set_size(bytes.len() as u64);
        h.set_cksum();
        b.append(&h, bytes.as_slice()).unwrap();
    }
    gzip(&b.into_inner().unwrap())
}

/// The good tarball of one plugin folder, with `extra` entries appended at
/// their exact paths and kinds: duplicates, directories with data and
/// backslashes aside, as no release packer writes them.
fn packed(files: &[FolderFile], extra: &[Entry<'_>]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_path(SPEC.program).unwrap();
    h.set_mode(0o755);
    h.set_size(PROGRAM.len() as u64);
    h.set_cksum();
    b.append(&h, PROGRAM).unwrap();
    for (path, bytes) in files {
        let mut h = tar::Header::new_gnu();
        h.set_path(format!("plugin/room/{path}")).unwrap();
        h.set_mode(0o644);
        h.set_size(bytes.len() as u64);
        h.set_cksum();
        b.append(&h, bytes.as_slice()).unwrap();
    }
    for e in extra {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..e.path.len()].copy_from_slice(e.path);
        h.set_entry_type(e.kind);
        h.set_mode(0o644);
        h.set_size(e.size.unwrap_or(e.data.len() as u64));
        if let Some(link) = e.link {
            h.set_link_name(link).unwrap();
        }
        h.set_cksum();
        b.append(&h, e.data).unwrap();
    }
    gzip(&b.into_inner().unwrap())
}

/// The bytes of the file `path` of the good folder, changed: `vouch`'s
/// index then no longer matches them, until it is rewritten.
fn mutate(mut files: Vec<FolderFile>, path: &str) -> Vec<FolderFile> {
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == path)
        .unwrap_or_else(|| panic!("no {path}"));
    bytes.push(b'\n');
    files
}

// --- The program and the whole tarball ------------------------------------------------

#[test]
fn one_regular_file_named_tehas_obeya_is_unpacked() {
    let (_root, bin) = place("good");
    unpack(
        SPEC,
        &tarball(&[file(b"tehas-obeya", PROGRAM)]),
        NAME,
        VERSION,
        &bin,
    )
    .unwrap();
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
    assert_eq!(left_in(&bin), ["tehas-obeya"]);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&bin), 0o700);
    assert_eq!(mode(&bin.join("tehas-obeya")) & 0o700, 0o700);
    // A bin that is there already is not written into.
    let e = unpack(
        SPEC,
        &tarball(&[file(b"tehas-obeya", b"other")]),
        NAME,
        VERSION,
        &bin,
    )
    .expect_err("refused");
    assert!(e.contains(&bin.display().to_string()), "{e}");
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
}

#[test]
fn an_extra_member_outside_plugin_is_refused() {
    // A file outside plugin/ and beside the program.
    let extra = [file(b"tehas-obeya", PROGRAM), file(b"README", b"more")];
    refused(
        "extra-after",
        &tarball(&extra),
        &format!(
            "{NAME} holds \"README\": besides tehas-obeya it may hold only files under plugin/"
        ),
    );
    // The program twice.
    let twice = [
        file(b"tehas-obeya", PROGRAM),
        file(b"tehas-obeya", b"other"),
    ];
    refused(
        "twice",
        &tarball(&twice),
        &format!("{NAME} holds more than tehas-obeya"),
    );
    // Another file first.
    let extra = [file(b"README", b"more"), file(b"tehas-obeya", PROGRAM)];
    refused(
        "extra-before",
        &tarball(&extra),
        &format!(
            "{NAME} holds \"README\": besides tehas-obeya it may hold only files under plugin/"
        ),
    );
}

#[test]
fn a_symlink_named_tehas_obeya_is_refused() {
    let link = Entry {
        link: Some("/etc/shadow"),
        ..other(b"tehas-obeya", EntryType::Symlink)
    };
    refused(
        "symlink",
        &tarball(&[link]),
        &format!("{NAME}: \"tehas-obeya\" is a symbolic link, not a regular file"),
    );
    // After the program, so a write through it would land elsewhere.
    let link = Entry {
        link: Some("/etc/shadow"),
        ..other(b"tehas-obeya", EntryType::Symlink)
    };
    refused(
        "symlink-after",
        &tarball(&[file(b"tehas-obeya", PROGRAM), link]),
        "holds more than tehas-obeya",
    );
}

#[test]
fn a_hardlink_is_refused() {
    let link = Entry {
        link: Some("/usr/bin/sudo"),
        ..other(b"tehas-obeya", EntryType::Link)
    };
    refused(
        "hardlink",
        &tarball(&[link]),
        &format!("{NAME}: \"tehas-obeya\" is a hard link, not a regular file"),
    );
}

#[test]
fn a_directory_is_refused() {
    for (test, path) in [
        ("dir-dot", b"./".as_slice()),
        ("dir-bin", b"bin/".as_slice()),
        ("dir-named", b"tehas-obeya/".as_slice()),
        ("dir-bare", b"tehas-obeya".as_slice()),
    ] {
        let entries = [
            other(path, EntryType::Directory),
            file(b"tehas-obeya", PROGRAM),
        ];
        refused(
            test,
            &tarball(&entries),
            "is a directory, not a regular file",
        );
    }
}

#[test]
fn a_device_or_fifo_is_refused() {
    for (test, kind, want) in [
        ("char", EntryType::Char, "a character device"),
        ("block", EntryType::Block, "a block device"),
        ("fifo", EntryType::Fifo, "a fifo"),
        ("contiguous", EntryType::Continuous, "an entry of type '7'"),
    ] {
        refused(
            test,
            &tarball(&[other(b"tehas-obeya", kind)]),
            &format!("\"tehas-obeya\" is {want}, not a regular file"),
        );
    }
    // A GNU sparse file with no sparse map does not read at all.
    refused(
        "sparse",
        &tarball(&[other(b"tehas-obeya", EntryType::GNUSparse)]),
        "does not read as a tarball",
    );
}

#[test]
fn a_path_that_is_not_the_programs_name_is_refused() {
    for (test, path) in [
        ("parent", b"../tehas-obeya".as_slice()),
        ("dot", b"./tehas-obeya".as_slice()),
        ("dot-dot-inside", b"x/../tehas-obeya".as_slice()),
        ("absolute", b"/tehas-obeya".as_slice()),
        ("nested", b"bin/tehas-obeya".as_slice()),
        ("trailing", b"tehas-obeya/.".as_slice()),
        ("other", b"tehas-obeya2".as_slice()),
    ] {
        let shown = String::from_utf8_lossy(path);
        refused(
            test,
            &tarball(&[file(path, PROGRAM)]),
            &format!(
                "{NAME} holds {shown:?}: besides tehas-obeya it may hold only files under plugin/"
            ),
        );
    }
}

#[test]
fn a_tarball_without_the_program_is_refused() {
    refused(
        "empty",
        &tarball(&[]),
        &format!("{NAME} holds no tehas-obeya"),
    );
    refused(
        "not-gzip",
        b"not a tarball",
        &format!("{NAME} does not read as a tarball"),
    );
    // A header whose checksum does not hold.
    let mut raw = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_path("tehas-obeya").unwrap();
    h.set_size(PROGRAM.len() as u64);
    h.set_cksum();
    raw.append(&h, PROGRAM).unwrap();
    let mut raw = raw.into_inner().unwrap();
    raw[0] = b'x';
    refused(
        "checksum",
        &gzip(&raw),
        &format!("{NAME} does not read as a tarball"),
    );
}

#[test]
fn a_pax_path_over_the_name_is_the_path_checked() {
    let header = pax("path", "../evil");
    let entries = [
        Entry {
            data: &header,
            ..other(b"PaxHeaders/tehas-obeya", EntryType::XHeader)
        },
        file(b"tehas-obeya", PROGRAM),
    ];
    refused(
        "pax-path",
        &tarball(&entries),
        &format!(
            "{NAME} holds \"../evil\": besides tehas-obeya it may hold only files under plugin/"
        ),
    );
    // The same walk under plugin/ is refused for its .. part, not as an
    // entry outside it.
    let header = pax("path", "plugin/room/../../evil");
    let entries = [
        Entry {
            data: &header,
            ..other(b"PaxHeaders/tehas-obeya", EntryType::XHeader)
        },
        file(b"tehas-obeya", PROGRAM),
    ];
    refused(
        "pax-path-plugin",
        &tarball(&entries),
        "\"plugin/room/../../evil\" is not a plain path under plugin/",
    );
}

#[test]
fn a_gnu_long_name_over_the_name_is_the_path_checked() {
    let entries = [
        Entry {
            data: b"../evil\0",
            ..other(b"././@LongLink", EntryType::GNULongName)
        },
        file(b"tehas-obeya", PROGRAM),
    ];
    refused(
        "long-name",
        &tarball(&entries),
        &format!(
            "{NAME} holds \"../evil\": besides tehas-obeya it may hold only files under plugin/"
        ),
    );
}

#[test]
fn a_program_over_the_bound_is_refused_before_it_is_read() {
    let too_big = format!("{NAME}: tehas-obeya is more than the {PROGRAM_MAX} bytes");
    // The header claims a TiB and holds nothing: refused on the claim.
    let claims = Entry {
        size: Some(1 << 40),
        ..file(b"tehas-obeya", b"")
    };
    refused("claims-ustar", &tarball(&[claims]), &too_big);
    // So with the claim in a PAX size.
    let header = pax("size", &(PROGRAM_MAX + 1).to_string());
    let entries = [
        Entry {
            data: &header,
            ..other(b"PaxHeaders/tehas-obeya", EntryType::XHeader)
        },
        file(b"tehas-obeya", b""),
    ];
    refused("claims-pax", &tarball(&entries), &too_big);
    // A bound below the program, as the real one is below a bomb.
    let e = contents_in(
        &tarball(&[file(b"tehas-obeya", PROGRAM)]),
        NAME,
        SPEC.program,
        &Caps { program: 8, ..CAPS },
    )
    .unwrap_err();
    assert!(
        e.contains("is more than the 8 bytes a program may be"),
        "{e}"
    );
    assert_eq!(
        contents_in(
            &tarball(&[file(b"tehas-obeya", PROGRAM)]),
            NAME,
            SPEC.program,
            &Caps {
                program: 11,
                ..CAPS
            }
        )
        .unwrap()
        .program,
        PROGRAM
    );
}

#[test]
fn a_size_that_claims_less_than_the_data_is_refused() {
    // The rest of the data is read as a header, which does not hold.
    let data = [b'x'; 2048];
    let short = Entry {
        size: Some(5),
        ..file(b"tehas-obeya", &data)
    };
    refused(
        "short-ustar",
        &tarball(&[short]),
        &format!("{NAME} does not read as a tarball"),
    );
    // So with a PAX size below the header's.
    let header = pax("size", "5");
    let entries = [
        Entry {
            data: &header,
            ..other(b"PaxHeaders/tehas-obeya", EntryType::XHeader)
        },
        file(b"tehas-obeya", &data),
    ];
    refused(
        "short-pax",
        &tarball(&entries),
        &format!("{NAME} does not read as a tarball"),
    );
}

#[test]
fn data_after_the_tars_end_is_refused_and_zeros_are_not() {
    let tar = tar_of(&[file(b"tehas-obeya", PROGRAM)]);
    let after = format!("{NAME} holds data after the end of its tar");
    // Inside the one gzip member.
    let mut inside = tar.clone();
    inside.extend_from_slice(b"hidden");
    refused("trailing-inside", &gzip(&inside), &after);
    // In a second gzip member.
    let mut second = gzip(&tar);
    second.extend(gzip(b"hidden"));
    refused("trailing-member", &second, &after);
    // A whole second tar in a second member.
    let mut again = gzip(&tar);
    again.extend(gzip(&tar_of(&[file(b"tehas-obeya", b"other")])));
    refused("second-tar", &again, &after);
    // Bytes after the gzip that are no gzip member.
    let mut junk = gzip(&tar);
    junk.extend_from_slice(b"hidden");
    refused(
        "trailing-junk",
        &junk,
        &format!("{NAME} does not read as a tarball"),
    );
    // Zeros, as GNU tar pads to its record, in the member or in another.
    let mut padded = tar.clone();
    padded.resize(padded.len() + 10240, 0);
    assert_eq!(
        contents_in(&gzip(&padded), NAME, SPEC.program, &CAPS)
            .unwrap()
            .program,
        PROGRAM
    );
    let mut member = gzip(&tar);
    member.extend(gzip(&[0; 512]));
    assert_eq!(
        contents_in(&member, NAME, SPEC.program, &CAPS)
            .unwrap()
            .program,
        PROGRAM
    );
    // But not without end.
    let mut endless = tar;
    endless.resize(endless.len() + PADDING_MAX as usize + 1024, 0);
    refused(
        "padding",
        &gzip(&endless),
        &format!("{NAME} holds more than {PADDING_MAX} bytes of padding"),
    );
}

/// The program about to be installed is the checked tarball's, byte for
/// byte: one whose bytes are not is refused, though only root can change
/// it, and the one [`unpack`] wrote passes.
#[test]
fn a_program_whose_bytes_are_not_the_checked_tarballs_is_refused() {
    let root = testing::TestDir::new("obeya-as-checked");
    let l = provision::layout::Layout::under(&root);
    let data = gzip(&tar_of(&[file(b"tehas-obeya", PROGRAM)]));
    let bin = l.annex_releases(ANNEX).join("v1.0.0/bin");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    // Written by their owner alone, as on a host: the umask of the tests
    // may let the group write.
    let mut at = l.root.clone();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    for c in bin.parent().unwrap().strip_prefix(&l.root).unwrap() {
        at.push(c);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    unpack(SPEC, &data, NAME, VERSION, &bin).unwrap();
    as_checked(&l, SPEC, &bin, &data, NAME).unwrap();
    std::fs::write(bin.join("tehas-obeya"), b"another program").unwrap();
    let e = as_checked(&l, SPEC, &bin, &data, NAME).unwrap_err();
    assert_eq!(
        e,
        format!(
            "{}: not the program {NAME} holds, as it was checked",
            bin.join("tehas-obeya").display()
        )
    );
}

// --- plugin/: the entries the tarball may hold ----------------------------------------

#[test]
fn a_package_with_a_plugin_folder_is_unpacked_and_vouched() {
    let (_root, bin) = place("good-plugins");
    let files = room_files(true);
    let index = files
        .iter()
        .find(|(p, _)| p == vouch::INDEX)
        .unwrap()
        .1
        .clone();
    let data = package(&files);
    let plugins = unpack(SPEC, &data, NAME, VERSION, &bin).unwrap();
    // The program is installed; the plugin bytes are read and checked from
    // the kept tarball, not installed by this step (A1 vouches, A4 delivers).
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
    assert_eq!(left_in(&bin), ["tehas-obeya"]);
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].name, "room");
    assert_eq!(plugins[0].repo_id, REPO_ID);
    assert_eq!(plugins[0].commit, COMMIT);
    assert_eq!(plugins[0].package_sha256, vouch::hex(&index));
}

#[test]
fn a_package_without_a_plugin_folder_vouches_for_nothing() {
    let (_root, bin) = place("no-plugins");
    let plugins = unpack(
        SPEC,
        &tarball(&[file(b"tehas-obeya", PROGRAM)]),
        NAME,
        VERSION,
        &bin,
    )
    .unwrap();
    assert!(plugins.is_empty());
}

#[test]
fn an_empty_plugin_folder_vouches_for_nothing() {
    let (_root, bin) = place("empty-plugin");
    let plugins = unpack(
        SPEC,
        &tarball(&[
            other(b"plugin/", EntryType::Directory),
            file(b"tehas-obeya", PROGRAM),
        ]),
        NAME,
        VERSION,
        &bin,
    )
    .unwrap();
    assert!(plugins.is_empty());
}

#[test]
fn a_link_device_or_fifo_under_plugin_is_refused() {
    for (test, kind, want) in [
        ("symlink", EntryType::Symlink, "a symbolic link"),
        ("hardlink", EntryType::Link, "a hard link"),
        ("char", EntryType::Char, "a character device"),
        ("block", EntryType::Block, "a block device"),
        ("fifo", EntryType::Fifo, "a fifo"),
    ] {
        let manifest = manifest(ANNEX, VERSION, &[]);
        let link = Entry {
            link: Some("/etc/shadow"),
            ..other(b"plugin/room/dist/evil", kind)
        };
        let entries = [
            file(b"tehas-obeya", PROGRAM),
            link,
            file(b"plugin/room/tehas-plugin.json", &manifest),
        ];
        refused(
            test,
            &tarball(&entries),
            &format!("\"plugin/room/dist/evil\" is {want}, not a regular file or directory"),
        );
    }
}

#[test]
fn a_path_outside_plugin_other_than_the_program_is_refused() {
    for (test, path) in [
        ("absolute", b"/plugin/room/dist/main.js".as_slice()),
        ("beside", b"pluginx/room/dist/main.js".as_slice()),
    ] {
        let shown = String::from_utf8_lossy(path);
        let entries = [file(b"tehas-obeya", PROGRAM), file(path, b"payload")];
        refused(
            test,
            &tarball(&entries),
            &format!(
                "{NAME} holds {shown:?}: besides tehas-obeya it may hold only files under plugin/"
            ),
        );
    }
}

#[test]
fn a_plugin_path_that_is_not_plain_is_refused() {
    for (test, path) in [
        ("dot", b"plugin/room/./dist/main.js".as_slice()),
        ("dot-dot", b"plugin/room/dist/../secret".as_slice()),
        ("walk-out", b"plugin/room/../../escape".as_slice()),
        ("double", b"plugin//room/dist/main.js".as_slice()),
        ("trailing", b"plugin/room/dist/".as_slice()),
    ] {
        let shown = String::from_utf8_lossy(path);
        let entries = [file(b"tehas-obeya", PROGRAM), file(path, b"payload")];
        refused(
            test,
            &tarball(&entries),
            &format!("{NAME}: {shown:?} is not a plain path under plugin/"),
        );
    }
}

/// No path may be held twice under `plugin/`, the standard's archive rule
/// ("no two the same"): a second copy is never digest checked, and an
/// extractor where the last entry wins would write the unchecked bytes.
#[test]
fn a_path_held_twice_under_plugin_is_refused() {
    // The same dist file twice, the second with other bytes.
    refused(
        "file-then-file",
        &packed(
            &room_files(false),
            &[file(b"plugin/room/dist/driver/main.js", b"EVIL")],
        ),
        "twice",
    );
    // The manifest twice: only the first is read as the manifest.
    refused(
        "two-manifests",
        &packed(
            &room_files(false),
            &[file(b"plugin/room/tehas-plugin.json", b"other")],
        ),
        "twice",
    );
    // The index twice: only the first is read as the index.
    refused(
        "two-indexes",
        &packed(
            &room_files(false),
            &[file(b"plugin/room/tehas-package.sha256", b"other")],
        ),
        "twice",
    );
    // A file, then a directory, at one path.
    refused(
        "file-then-dir",
        &packed(
            &room_files(false),
            &[other(
                b"plugin/room/dist/driver/main.js/",
                EntryType::Directory,
            )],
        ),
        "twice",
    );
    // A directory, then a file, at one path.
    refused(
        "dir-then-file",
        &packed(
            &room_files(false),
            &[
                other(b"plugin/room/dist/other.js/", EntryType::Directory),
                file(b"plugin/room/dist/other.js", b"data"),
            ],
        ),
        "twice",
    );
}

/// A path may hold no backslash, the standard's archive rule ("no \\"):
/// neither under `plugin/` in the tarball nor in an index path.
#[test]
fn a_backslash_in_a_path_is_refused() {
    let shown = "plugin/room/dist/a\\b.js";
    refused(
        "backslash-tarball",
        &tarball(&[
            file(b"tehas-obeya", PROGRAM),
            file(shown.as_bytes(), b"payload"),
        ]),
        &format!("{NAME}: {shown:?} is not a plain path under plugin/"),
    );
    // An index path with a backslash is refused by the same plain check,
    // not by the package not holding the file.
    let mut files = room_files(false);
    let line = {
        let kept: Vec<FolderFile> = files
            .iter()
            .filter(|(p, _)| p != vouch::INDEX)
            .cloned()
            .collect();
        let mut lines: Vec<(&str, Vec<u8>)> = kept
            .iter()
            .map(|(p, b)| (p.as_str(), vouch::hex(b).into_bytes()))
            .collect();
        lines.push(("dist/a\\b.js", vouch::hex(b"whatever").into_bytes()));
        lines.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        let mut out = Vec::new();
        for (p, sum) in lines {
            out.extend_from_slice(&sum);
            out.extend_from_slice(b"  ");
            out.extend_from_slice(p.as_bytes());
            out.push(b'\n');
        }
        out
    };
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    *bytes = line;
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("an index path is plain"), "{e}");
}

#[test]
fn more_entries_under_plugin_than_the_cap_is_refused() {
    let files: Vec<FolderFile> = room_files(false);
    // Three of them, and the cap at two: refused.
    let caps = Caps {
        program: PROGRAM_MAX,
        entries: 2,
        bytes: PLUGIN_BYTES_MAX,
    };
    let mut entries = vec![file(b"tehas-obeya", PROGRAM)];
    let names: Vec<String> = files
        .iter()
        .map(|(path, _)| format!("plugin/room/{path}"))
        .collect();
    for (at, (_, bytes)) in names.iter().zip(&files) {
        entries.push(file(at.as_bytes(), bytes));
    }
    let e = contents_in(&tarball(&entries), NAME, SPEC.program, &caps).unwrap_err();
    assert!(e.contains("holds more than 2 entries under plugin/"), "{e}");
    // The whole folder, three files, passes the same cap raised to three.
    let caps = Caps { entries: 3, ..caps };
    contents_in(&tarball(&entries), NAME, SPEC.program, &caps).unwrap();
}

/// A directory entry may not carry data: the tar reader skips those bytes,
/// so they were neither counted against the cap nor kept.
#[test]
fn a_directory_holding_data_is_refused() {
    let with_data = Entry {
        data: b"hidden",
        ..other(b"plugin/room/dist/", EntryType::Directory)
    };
    refused(
        "dir-data",
        &tarball(&[file(b"tehas-obeya", PROGRAM), with_data]),
        "is a directory that holds bytes",
    );
}

#[test]
fn more_bytes_under_plugin_than_the_cap_is_refused() {
    let files: Vec<FolderFile> = room_files(false);
    let caps = Caps {
        program: PROGRAM_MAX,
        entries: PLUGIN_ENTRIES_MAX,
        bytes: 8,
    };
    let mut entries = vec![file(b"tehas-obeya", PROGRAM)];
    let names: Vec<String> = files
        .iter()
        .map(|(path, _)| format!("plugin/room/{path}"))
        .collect();
    for (at, (_, bytes)) in names.iter().zip(&files) {
        entries.push(file(at.as_bytes(), bytes));
    }
    let e = contents_in(&tarball(&entries), NAME, SPEC.program, &caps).unwrap_err();
    assert!(e.contains("holds more than 8 bytes under plugin/"), "{e}");
    // A header whose size claims more than the cap is refused on the claim,
    // before its bytes are read.
    let claim = Entry {
        size: Some(1 << 40),
        ..file(b"plugin/room/dist/main.js", b"few")
    };
    let entries = [file(b"tehas-obeya", PROGRAM), claim];
    let e = contents_in(&tarball(&entries), NAME, SPEC.program, &caps).unwrap_err();
    assert!(e.contains("holds more than 8 bytes under plugin/"), "{e}");
}

// --- plugin/: the folders, their layout, index and digests -----------------------------

#[test]
fn a_file_directly_under_plugin_is_refused() {
    let (mut entries, dirs) = folder_entries("room", &room_files(true));
    entries.push(vouch::EntryFile {
        path: "plugin/README.md".to_owned(),
        bytes: b"notes".to_vec(),
    });
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("is a file directly under plugin/, not in a plugin folder"),
        "{e}"
    );
}

#[test]
fn a_folder_under_plugin_that_is_not_a_plugin_folder_is_refused() {
    // An empty folder holds no manifest.
    let e =
        vouch::checked(NAME, &[], &[format!("plugin/{}/", "tools")], ANNEX, VERSION).unwrap_err();
    assert!(e.contains("plugin/tools holds no tehas-plugin.json"), "{e}");
    // A folder of source, beside the plugins: a prototype is source and
    // never in a package.
    let (mut entries, mut dirs) = folder_entries("room", &room_files(false));
    entries.push(vouch::EntryFile {
        path: "plugin/prototype/dist/main.js".to_owned(),
        bytes: b"driver".to_vec(),
    });
    dirs.push("plugin/prototype/".to_owned());
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("plugin/prototype holds no tehas-plugin.json"),
        "{e}"
    );
    // A folder whose name no plugin may carry.
    let (entries, dirs) = folder_entries("Room", &room_files(false));
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("plugin/Room is not a plugin folder"), "{e}");
}

/// The read of a folder asserts its uniqueness too, so every lookup of a
/// plugin file reads one entry: the tarball's seen set refuses a path held
/// twice first, and a caller of [`vouch::checked`] is held to it as well.
#[test]
fn a_folder_holding_one_path_twice_is_refused() {
    let (mut entries, dirs) = folder_entries("room", &room_files(false));
    entries.push(vouch::EntryFile {
        path: "plugin/room/dist/driver/main.js".to_owned(),
        bytes: b"other".to_vec(),
    });
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("twice"), "{e}");
}

#[test]
fn a_plugin_folder_without_its_manifest_is_refused() {
    let files: Vec<FolderFile> = room_files(true)
        .into_iter()
        .filter(|(p, _)| p != vouch::MANIFEST)
        .collect();
    refused_folder("no-manifest", &files, "holds no tehas-plugin.json");
}

/// A plugin folder is `plugin/<name>`, `<name>` the plugin's manifest name
/// (the standard's section 11): a folder whose manifest names another
/// plugin, or names none, is refused.
#[test]
fn a_plugin_whose_folder_and_manifest_name_differ_is_refused() {
    // The folder is other, the manifest names room.
    let (entries, dirs) = folder_entries("other", &room_files(false));
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("name is room") && e.contains("the folder is other"),
        "{e}"
    );
    // The manifest names no plugin at all.
    let mut files = room_files(false);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = serde_json::to_vec(&serde_json::json!({
        "plugin": 2,
        "requires": {"annex": {(ANNEX): VERSION}},
        "repo_id": REPO_ID,
        "commit": COMMIT,
        "skills": [],
    }))
    .unwrap();
    let files = reindexed(&files);
    refused_folder("no-name", &files, "name is needed");
}

/// A manifest that holds one key twice is refused instead of read by
/// keeping the last of the two: a reader that kept the first would read
/// another manifest than the one that was checked.
#[test]
fn a_manifest_holding_a_key_twice_is_refused() {
    // requires.annex names this annex twice, the last of them the fitting
    // version: read by keeping the last, the manifest fits.
    let raw = format!(
        "{{\"plugin\":2,\"name\":\"room\",\"requires\":{{\"annex\":{{\"{ANNEX}\":\"9\",\"\
         {ANNEX}\":\"{VERSION}\"}}}},\"repo_id\":\"{REPO_ID}\",\"commit\":\"{COMMIT}\",\
         \"skills\":[]}}"
    );
    let mut files = room_files(false);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = raw.into_bytes();
    let files = reindexed(&files);
    refused_folder("twice-annex", &files, "held twice");
    // A key twice at the root of the manifest, the last of them fitting.
    let raw = format!(
        "{{\"repo_id\":\"other\",\"repo_id\":\"{REPO_ID}\",\"plugin\":2,\"name\":\"room\",\
         \"requires\":{{\"annex\":{{\"{ANNEX}\":\"{VERSION}\"}}}},\"commit\":\"{COMMIT}\",\
         \"skills\":[]}}"
    );
    let mut files = room_files(false);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = raw.into_bytes();
    let files = reindexed(&files);
    refused_folder("twice-repo", &files, "held twice");
}

#[test]
fn a_manifest_that_does_not_read_is_refused() {
    let files = room_files(true);
    let files: Vec<FolderFile> = files
        .into_iter()
        .map(|(p, b)| {
            if p == vouch::MANIFEST {
                (p, b"not json at all".to_vec())
            } else {
                (p, b)
            }
        })
        .collect();
    let files = reindexed(&files);
    refused_folder("manifest-not-json", &files, "does not read as a manifest");
}

#[test]
fn a_manifest_naming_another_annex_is_refused() {
    let mut files = room_files(true);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = manifest("yokoten", VERSION, &["skills/read"]);
    let files = reindexed(&files);
    refused_folder(
        "other-annex",
        &files,
        "requires.annex names yokoten: the package is the annex",
    );
}

#[test]
fn a_manifest_naming_another_version_is_refused() {
    let mut files = room_files(true);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = manifest(ANNEX, "9.9.9", &["skills/read"]);
    let files = reindexed(&files);
    refused_folder("other-version", &files, "at 9.9.9: the release is 1.1");
}

#[test]
fn a_manifest_naming_two_annexes_is_refused() {
    let mut files = room_files(true);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = manifest_with(
        &[(ANNEX, VERSION), ("yokoten", VERSION)],
        Some(REPO_ID),
        Some(COMMIT),
        &["skills/read"],
    );
    let files = reindexed(&files);
    refused_folder("two-annexes", &files, "requires.annex names 2 annexes");
}

#[test]
fn a_manifest_naming_no_annex_is_refused() {
    let mut files = room_files(true);
    let (_, bytes) = files
        .iter_mut()
        .find(|(p, _)| p == vouch::MANIFEST)
        .unwrap();
    *bytes = manifest_with(&[], Some(REPO_ID), Some(COMMIT), &["skills/read"]);
    let files = reindexed(&files);
    refused_folder("no-annex", &files, "requires.annex is needed");
}

#[test]
fn a_manifest_without_its_repository_or_commit_is_refused() {
    let upper = COMMIT.to_uppercase();
    for (test, repo_id, commit, want) in [
        ("no-repo", None, Some(COMMIT), "repo_id is needed"),
        ("empty-repo", Some(""), Some(COMMIT), "repo_id is needed"),
        ("no-commit", Some(REPO_ID), None, "commit is needed"),
        (
            "short-commit",
            Some(REPO_ID),
            Some("0123456789"),
            "commit is needed and is 40 lowercase hex digits",
        ),
        (
            "upcase-commit",
            Some(REPO_ID),
            Some(upper.as_str()),
            "commit is needed and is 40 lowercase hex digits",
        ),
    ] {
        let mut files = room_files(true);
        let (_, bytes) = files
            .iter_mut()
            .find(|(p, _)| p == vouch::MANIFEST)
            .unwrap();
        *bytes = manifest_with(&[(ANNEX, VERSION)], repo_id, commit, &["skills/read"]);
        let files = reindexed(&files);
        refused_folder(test, &files, want);
    }
}

#[test]
fn plugins_that_do_not_share_one_repository_or_commit_are_refused() {
    // A second folder of the same shape, whose manifest carries another
    // repository.
    let (mut entries, mut dirs) = folder_entries("room", &room_files(false));
    let other: Vec<FolderFile> = vec![
        (
            vouch::MANIFEST.to_owned(),
            manifest_named(
                "board",
                &[(ANNEX, VERSION)],
                Some("other-repository-id"),
                Some(COMMIT),
                &[],
            ),
        ),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
    ];
    let other = reindexed(&other);
    for (path, bytes) in &other {
        entries.push(vouch::EntryFile {
            path: format!("plugin/board/{path}"),
            bytes: bytes.clone(),
        });
    }
    dirs.push("plugin/board/".to_owned());
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("carries repository") && e.contains("one annex repository"),
        "{e}"
    );
    // Two repositories are refused; two commits alike.
    let other: Vec<FolderFile> = vec![
        (
            vouch::MANIFEST.to_owned(),
            manifest_named(
                "board",
                &[(ANNEX, VERSION)],
                Some(REPO_ID),
                Some(&COMMIT.replace('7', "e")),
                &[],
            ),
        ),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
    ];
    let other = reindexed(&other);
    let (mut entries, mut dirs) = folder_entries("room", &room_files(false));
    for (path, bytes) in &other {
        entries.push(vouch::EntryFile {
            path: format!("plugin/board/{path}"),
            bytes: bytes.clone(),
        });
    }
    dirs.push("plugin/board/".to_owned());
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("carries commit") && e.contains("one commit"),
        "{e}"
    );
    // And two folders that do share one repository and commit pass.
    let other: Vec<FolderFile> = vec![
        (
            vouch::MANIFEST.to_owned(),
            manifest_named(
                "board",
                &[(ANNEX, VERSION)],
                Some(REPO_ID),
                Some(COMMIT),
                &[],
            ),
        ),
        ("dist/driver/main.js".to_owned(), b"driver".to_vec()),
    ];
    let other = reindexed(&other);
    let (mut entries, mut dirs) = folder_entries("room", &room_files(false));
    for (path, bytes) in &other {
        entries.push(vouch::EntryFile {
            path: format!("plugin/board/{path}"),
            bytes: bytes.clone(),
        });
    }
    dirs.push("plugin/board/".to_owned());
    let plugins = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap();
    assert_eq!(
        plugins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["board", "room"]
    );
}

#[test]
fn a_plugin_folder_holding_more_than_a_package_holds_is_refused() {
    for (test, path, want) in [
        ("readme", "README.md", "holds README.md at its root"),
        ("src", "src/main.js", "holds src/main.js at its root"),
        ("lockfile", "Cargo.lock", "holds Cargo.lock at its root"),
    ] {
        let mut files = room_files(false);
        files.push((path.to_owned(), b"more".to_vec()));
        let files = reindexed(&files);
        refused_folder(test, &files, want);
    }
    // A folder at the root that is neither dist nor skills, empty or not:
    // a release package root holds only dist/ and skills/.
    let (entries, mut dirs) = folder_entries("room", &reindexed(&room_files(false)));
    dirs.push("plugin/room/tests/".to_owned());
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("holds a folder tests/ at its root"), "{e}");
}

#[test]
fn skills_only_when_the_manifest_names_them() {
    // The folder holds skills the manifest does not name.
    let files = room_files(true);
    let mut files: Vec<FolderFile> = files
        .into_iter()
        .map(|(p, b)| {
            if p == vouch::MANIFEST {
                (p, manifest(ANNEX, VERSION, &[]))
            } else {
                (p, b)
            }
        })
        .collect();
    files = reindexed(&files);
    refused_folder(
        "unasked-skills",
        &files,
        "holds skills/ though its manifest names no skill files",
    );
    // The manifest names skills the folder does not hold.
    let files: Vec<FolderFile> = room_files(false)
        .into_iter()
        .map(|(p, b)| {
            if p == vouch::MANIFEST {
                (p, manifest(ANNEX, VERSION, &["skills/read"]))
            } else {
                (p, b)
            }
        })
        .collect();
    let files = reindexed(&files);
    refused_folder(
        "missing-skills",
        &files,
        "names skill files in its manifest and holds no skills/",
    );
}

#[test]
fn a_folder_without_its_index_is_refused() {
    let files: Vec<FolderFile> = room_files(true)
        .into_iter()
        .filter(|(p, _)| p != vouch::INDEX)
        .collect();
    refused_folder("no-index", &files, "holds no tehas-package.sha256");
}

#[test]
fn a_file_not_in_its_index_is_refused() {
    let mut files = room_files(false);
    files.push(("dist/extra.js".to_owned(), b"extra".to_vec()));
    refused_folder("not-in-index", &files, "dist/extra.js is not in its index");
}

#[test]
fn an_index_line_without_its_file_is_refused() {
    let mut files = room_files(false);
    let ghost = ("dist/ghost.js".to_owned(), b"gone".to_vec());
    let mut all = files.clone();
    all.push(ghost);
    let index = index_of(&all);
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    *bytes = index;
    refused_folder(
        "line-without-file",
        &files,
        "names dist/ghost.js, which the package does not hold",
    );
}

#[test]
fn one_byte_changed_eachwhere_refuses_or_moves_the_digest() {
    // One byte of the manifest, of a skill file, and of dist, each refused
    // by the index it no longer agrees with, and each moving the package
    // digest once its index is rewritten.
    let original = room_files(true);
    let (entries, dirs) = folder_entries("room", &original);
    let want = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION)
        .unwrap()
        .remove(0)
        .package_sha256;
    for what in [
        vouch::MANIFEST,
        "skills/read/SKILL.md",
        "dist/driver/main.js",
    ] {
        let changed = mutate(original.clone(), what);
        let (entries, dirs) = folder_entries("room", &changed);
        let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
        assert!(
            e.contains("is not the digest its index names"),
            "{what}: {e}"
        );
        // The same bytes, packed whole with an index that knows them, are a
        // different package by digest.
        let changed = reindexed(&changed);
        let (entries, dirs) = folder_entries("room", &changed);
        let got = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION)
            .unwrap()
            .remove(0)
            .package_sha256;
        assert_ne!(got, want, "{what}: the digest did not move");
    }
}

#[test]
fn an_index_line_that_is_not_sha256sums_is_refused() {
    let good = String::from_utf8(index_of(&room_files(false))).unwrap();
    let driver = vouch::hex(b"driver");
    for (test, line, want) in [
        (
            "one-space",
            good.replacen("  ", " ", 1),
            "not the line sha256sum writes",
        ),
        (
            "upcase",
            good.replacen(&driver[..8], &driver[..8].to_uppercase(), 1),
            "not the line sha256sum writes",
        ),
    ] {
        let mut files = room_files(false);
        let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
        *bytes = line.into_bytes();
        let (entries, dirs) = folder_entries("room", &files);
        let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
        assert!(e.contains(want), "{test}: {e}");
    }
    // No newline at the end.
    let mut files = room_files(false);
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    bytes.pop();
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("does not end with a newline"), "{e}");
    // An empty line.
    let mut files = room_files(false);
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    bytes.extend_from_slice(b"\n");
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("not the line sha256sum writes"), "{e}");
}

#[test]
fn an_index_that_is_not_sorted_or_names_a_path_twice_is_refused() {
    // Two lines, their order as bytes is tehas-plugin.json last; put it
    // first.
    let mut files = room_files(false);
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    *bytes = {
        let mut lines: Vec<String> = String::from_utf8(bytes.clone())
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        lines.swap(0, 1);
        let mut out = lines.join("\n");
        out.push('\n');
        out.into_bytes()
    };
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("is not sorted by path as bytes, or names a path twice"),
        "{e}"
    );
    // The same line written twice is refused the same way.
    let mut files = room_files(false);
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    let first = String::from_utf8(bytes.clone())
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_owned();
    bytes.extend_from_slice(format!("{first}\n").as_bytes());
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(
        e.contains("is not sorted by path as bytes, or names a path twice"),
        "{e}"
    );
}

#[test]
fn an_index_naming_itself_or_an_escaped_path_is_refused() {
    // The index names its own file.
    let mut files = room_files(false);
    let self_line = format!("{}  {}\n", vouch::hex(b"x"), vouch::INDEX).into_bytes();
    let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
    *bytes = self_line;
    let (entries, dirs) = folder_entries("room", &files);
    let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
    assert!(e.contains("names tehas-package.sha256 itself"), "{e}");
    // An index line whose path walks out of the folder.
    for (test, path) in [
        ("walk-out", "../outside.js"),
        ("absolute", "/etc/passwd"),
        ("empty-part", "dist//main.js"),
        ("dot-part", "./dist/main.js"),
    ] {
        let mut files = room_files(false);
        let line = {
            let kept: Vec<FolderFile> = files
                .iter()
                .filter(|(p, _)| p != vouch::INDEX)
                .cloned()
                .collect();
            let mut lines: Vec<(&str, Vec<u8>)> = kept
                .iter()
                .map(|(p, b)| (p.as_str(), vouch::hex(b).into_bytes()))
                .collect();
            lines.push((path, vouch::hex(b"whatever").into_bytes()));
            lines.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            let mut out = Vec::new();
            for (p, sum) in lines {
                out.extend_from_slice(&sum);
                out.extend_from_slice(b"  ");
                out.extend_from_slice(p.as_bytes());
                out.push(b'\n');
            }
            out
        };
        let (_, bytes) = files.iter_mut().find(|(p, _)| p == vouch::INDEX).unwrap();
        *bytes = line;
        let (entries, dirs) = folder_entries("room", &files);
        let e = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap_err();
        let _ = test;
        assert!(
            e.contains("an index path is plain") || e.contains("which the package does not hold"),
            "{e}"
        );
    }
}

/// The claim check compares `requires.annex.<annex>` with the pinned tag's
/// `<major>.<minor>` exactly (tehas-pm7 rulings of 2026-12-09): a "2.0"
/// claim is accepted against the tag v2.0.0-rc.2, and a "2.0.0" claim, one
/// written as the tag ("v2.0.0-rc.2" or "2.0.0-rc.2"), a bare major "2",
/// "2.0.x" and another minor "2.1" are each refused.
#[test]
fn the_claim_must_be_the_tags_major_and_minor_exactly() {
    let release = vouch::annex_release("v2.0.0-rc.2").unwrap();
    assert_eq!(release, "2.0");
    let (entries, dirs) = folder_entries("room", &room_files_claiming("2.0"));
    vouch::checked(NAME, &entries, &dirs, ANNEX, &release).unwrap();
    for claim in ["2.0.0", "2.0.0-rc.2", "v2.0.0-rc.2", "2", "2.0.x", "2.1"] {
        let (entries, dirs) = folder_entries("room", &room_files_claiming(claim));
        let e = vouch::checked(NAME, &entries, &dirs, ANNEX, &release)
            .expect_err(&format!("{claim} accepted against v2.0.0-rc.2"));
        assert!(
            e.contains(&format!("at {claim}: the release is 2.0")),
            "{claim}: {e}"
        );
    }
}

#[test]
fn the_digest_of_the_folder_is_the_digest_of_its_index() {
    // Every check passed: the package digest is the sha256 of the index
    // bytes themselves, so a package and its rebuild compare by it and no
    // claim about it is read.
    let files = room_files(true);
    let index = files
        .iter()
        .find(|(p, _)| p == vouch::INDEX)
        .unwrap()
        .1
        .clone();
    let (entries, dirs) = folder_entries("room", &files);
    let plugins = vouch::checked(NAME, &entries, &dirs, ANNEX, VERSION).unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0].package_sha256, vouch::hex(&index));
}

mod form_tests;
