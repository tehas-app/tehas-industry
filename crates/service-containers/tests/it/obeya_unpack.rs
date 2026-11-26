//! `obeya::unpack`: Obeya's program comes out of its release tarball only
//! when the tarball holds exactly one entry, a regular file named
//! `tehas-obeya`, and a refusal leaves nothing on disk. The tarballs are
//! built here, entry by entry, as no release packer would make them.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use service_containers::obeya;
use tar::EntryType;

const NAME: &str = "tehas-obeya-v0.1.0-linux-x86_64.tar.gz";
const PROGRAM: &[u8] = b"the program";

/// One entry, its path written into the header as it is: `tar::Builder`
/// would refuse a path with `..` in it.
struct Entry<'a> {
    path: &'a [u8],
    kind: EntryType,
    data: &'a [u8],
    link: Option<&'a str>,
}

fn file<'a>(path: &'a [u8], data: &'a [u8]) -> Entry<'a> {
    Entry {
        path,
        kind: EntryType::Regular,
        data,
        link: None,
    }
}

fn other(path: &[u8], kind: EntryType) -> Entry<'_> {
    Entry {
        path,
        kind,
        data: b"",
        link: None,
    }
}

fn gzip(tar: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(tar).unwrap();
    gz.finish().unwrap()
}

fn tarball(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for e in entries {
        let mut h = tar::Header::new_gnu();
        h.as_old_mut().name[..e.path.len()].copy_from_slice(e.path);
        h.set_entry_type(e.kind);
        h.set_mode(0o755);
        h.set_size(e.data.len() as u64);
        if let Some(link) = e.link {
            h.set_link_name(link).unwrap();
        }
        h.set_cksum();
        b.append(&h, e.data).unwrap();
    }
    gzip(&b.into_inner().unwrap())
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
    let e = obeya::unpack(data, NAME, &bin).expect_err("refused");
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

#[test]
fn one_regular_file_named_tehas_obeya_is_unpacked() {
    let (_root, bin) = place("good");
    obeya::unpack(&tarball(&[file(b"tehas-obeya", PROGRAM)]), NAME, &bin).unwrap();
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
    assert_eq!(left_in(&bin), ["tehas-obeya"]);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&bin), 0o700);
    assert_eq!(mode(&bin.join("tehas-obeya")) & 0o700, 0o700);
    // A bin that is there already is not written into.
    let e = obeya::unpack(&tarball(&[file(b"tehas-obeya", b"other")]), NAME, &bin)
        .expect_err("refused");
    assert!(e.contains(&bin.display().to_string()), "{e}");
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
}

#[test]
fn an_extra_member_is_refused() {
    let want = format!("{NAME} holds more than tehas-obeya");
    let extra = [file(b"tehas-obeya", PROGRAM), file(b"README", b"more")];
    refused(
        "extra-after",
        &tarball(&extra),
        &format!("{want}: \"README\" too"),
    );
    // The program twice.
    let twice = [
        file(b"tehas-obeya", PROGRAM),
        file(b"tehas-obeya", b"other"),
    ];
    refused("twice", &tarball(&twice), &want);
    // Another file first.
    let extra = [file(b"README", b"more"), file(b"tehas-obeya", PROGRAM)];
    refused(
        "extra-before",
        &tarball(&extra),
        &format!("{NAME} holds \"README\": its one file is tehas-obeya"),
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
            &format!("{NAME} holds {shown:?}: its one file is tehas-obeya, at its top"),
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
