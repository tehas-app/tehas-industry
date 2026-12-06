//! [`unpack`]: Obeya's program comes out of its release tarball only when
//! the tarball holds exactly one entry, a regular file named `tehas-obeya`
//! of at most [`PROGRAM_MAX`], with nothing but zeros after the tar's end,
//! and a refusal leaves nothing on disk. The tarballs are built here, entry
//! by entry, as no release packer would make them.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tar::EntryType;

use super::{PADDING_MAX, PROGRAM_MAX, as_checked, program_in, unpack};

const NAME: &str = "tehas-obeya-v1.0.0-linux-x86_64.tar.gz";
const PROGRAM: &[u8] = b"the program";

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
    let e = unpack(data, NAME, &bin).expect_err("refused");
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
    unpack(&tarball(&[file(b"tehas-obeya", PROGRAM)]), NAME, &bin).unwrap();
    assert_eq!(std::fs::read(bin.join("tehas-obeya")).unwrap(), PROGRAM);
    assert_eq!(left_in(&bin), ["tehas-obeya"]);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&bin), 0o700);
    assert_eq!(mode(&bin.join("tehas-obeya")) & 0o700, 0o700);
    // A bin that is there already is not written into.
    let e = unpack(&tarball(&[file(b"tehas-obeya", b"other")]), NAME, &bin).expect_err("refused");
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
        &format!("{NAME} holds \"../evil\": its one file is tehas-obeya"),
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
        &format!("{NAME} holds \"../evil\": its one file is tehas-obeya"),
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
    let e = program_in(&tarball(&[file(b"tehas-obeya", PROGRAM)]), NAME, 8).unwrap_err();
    assert!(
        e.contains("is more than the 8 bytes a program may be"),
        "{e}"
    );
    assert_eq!(
        program_in(&tarball(&[file(b"tehas-obeya", PROGRAM)]), NAME, 11).unwrap(),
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
        program_in(&gzip(&padded), NAME, PROGRAM_MAX).unwrap(),
        PROGRAM
    );
    let mut member = gzip(&tar);
    member.extend(gzip(&[0; 512]));
    assert_eq!(program_in(&member, NAME, PROGRAM_MAX).unwrap(), PROGRAM);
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
    let bin = l.obeya_releases().join("v1.0.0/bin");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    // Written by their owner alone, as on a host: the umask of the tests
    // may let the group write.
    let mut at = l.root.clone();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    for c in bin.parent().unwrap().strip_prefix(&l.root).unwrap() {
        at.push(c);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    unpack(&data, NAME, &bin).unwrap();
    as_checked(&l, &bin, &data, NAME).unwrap();
    std::fs::write(bin.join("tehas-obeya"), b"another program").unwrap();
    let e = as_checked(&l, &bin, &data, NAME).unwrap_err();
    assert_eq!(
        e,
        format!(
            "{}: not the program {NAME} holds, as it was checked",
            bin.join("tehas-obeya").display()
        )
    );
}
