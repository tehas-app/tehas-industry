//! The signature of a release file, industry's and Obeya's: the signature
//! holds for its key, and its trusted comment names that product's file of
//! that tag.

use std::path::Path;

use provision::{layout::TEHAS_FRONT_MEMBER, layout::TEHAS_INSTALLER, layout::tehas_member};
use provision::{
    layout::is_key, layout::sum_matches, layout::verify_industry, layout::verify_signed,
};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

#[test]
fn verify_accepts_our_signature() {
    let key = fixture("test-key.pub");
    let data = fixture("release.txt");
    let sig = fixture("release.txt.minisig");
    verify_industry(
        &key,
        data.as_bytes(),
        &sig,
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap();
    assert!(
        verify_industry(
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
        verify_industry(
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
    let e = verify_industry(
        &fixture("test-key.pub"),
        fixture("release.txt").as_bytes(),
        &fixture("other.txt.minisig"),
        "v0.1.0",
        "industry-v0.1.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("tehas v0.10.0 install"), "{e}");
}

const OBEYA_FILE: &str = "tehas-obeya-v1.0.0-linux-x86_64.tar.gz";
/// The word an annex's recipe gives [`verify_signed`] for Obeya: the program
/// its release workflow signs. The registry holds it; a test may name it.
const ANNEX_PROGRAM: &str = "tehas-obeya";

#[test]
fn verify_signed_accepts_obeyas_signature_of_that_file_of_that_tag() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    let sig = fixture("obeya-release.txt.minisig");
    verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        ANNEX_PROGRAM,
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap();
    assert!(
        verify_signed(
            &key,
            b"something else",
            &sig,
            ANNEX_PROGRAM,
            "v1.0.0",
            OBEYA_FILE
        )
        .is_err(),
        "other data"
    );
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        ANNEX_PROGRAM,
        "v2.0.0",
        "tehas-obeya-v2.0.0-linux-x86_64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("not as \"tehas-obeya v2.0.0"), "{e}");
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &sig,
        ANNEX_PROGRAM,
        "v1.0.0",
        "tehas-obeya-v1.0.0-linux-aarch64.tar.gz",
    )
    .unwrap_err();
    assert!(e.contains("signed as"), "another architecture's file: {e}");
}

#[test]
fn verify_signed_refuses_industrys_files_and_industry_refuses_obeyas() {
    let key = fixture("obeya-test-key.pub");
    let data = fixture("obeya-release.txt");
    // Obeya's key, the trusted comment industry's.
    let e = verify_signed(
        &key,
        data.as_bytes(),
        &fixture("obeya-as-industry.txt.minisig"),
        ANNEX_PROGRAM,
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("industry v1.0.0"), "{e}");
    // Obeya's signature is not industry's, whatever the key.
    let e = verify_industry(
        &key,
        data.as_bytes(),
        &fixture("obeya-release.txt.minisig"),
        "v1.0.0",
        OBEYA_FILE,
    )
    .unwrap_err();
    assert!(e.contains("tehas-obeya v1.0.0"), "{e}");
    // Industry's key does not hold for Obeya's signature.
    assert!(
        verify_signed(
            &fixture("test-key.pub"),
            data.as_bytes(),
            &fixture("obeya-release.txt.minisig"),
            ANNEX_PROGRAM,
            "v1.0.0",
            OBEYA_FILE,
        )
        .is_err()
    );
}

#[test]
fn is_key_tells_a_public_key() {
    assert!(is_key(&fixture("obeya-test-key.pub")));
    assert!(is_key(&fixture("test-key.pub")));
    assert!(!is_key("a placeholder\n"));
    assert!(!is_key(""));
    assert!(!is_key(&fixture("obeya-release.txt.minisig")));
}

/// `sha256sum`'s line for `file`, of `data`.
fn sum_line(file: &str, data: &[u8]) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {file}\n")
}

#[test]
fn sum_matches_takes_sha256sums_line_of_that_file_alone() {
    let data = b"a tarball";
    sum_matches(sum_line(OBEYA_FILE, data).as_bytes(), OBEYA_FILE, data).unwrap();
    let e = sum_matches(
        sum_line(OBEYA_FILE, b"another").as_bytes(),
        OBEYA_FILE,
        data,
    )
    .unwrap_err();
    assert_eq!(
        e,
        format!("{OBEYA_FILE}: its SHA-256 is not the one {OBEYA_FILE}.sha256 names")
    );
    let good = sum_line(OBEYA_FILE, data);
    let hex = &good[..64];
    let malformed =
        format!("{OBEYA_FILE}.sha256 is not the line sha256sum writes for {OBEYA_FILE}");
    for bad in [
        String::new(),
        format!("{hex}\n"),
        good.trim_end().to_owned(),
        format!("{hex} {OBEYA_FILE}\n"),
        format!("{hex} *{OBEYA_FILE}\n"),
        format!("{hex}  {OBEYA_FILE}\r\n"),
        format!("{good}{good}"),
        format!("{}  {OBEYA_FILE}\n", hex.to_uppercase()),
        format!("{hex}  other.tar.gz\n"),
    ] {
        let e = sum_matches(bad.as_bytes(), OBEYA_FILE, data).unwrap_err();
        assert!(e.starts_with(&malformed), "{bad:?}: {e}");
    }
    let e = sum_matches(b"\xff\xfe\n", OBEYA_FILE, data).unwrap_err();
    assert!(e.starts_with(&malformed), "{e}");
}

// --- tehas_member: the member of a tehas release tarball ------------------------------

/// The tag the member laws make a release for: no tehas has been tagged so,
/// so no made tarball is confused with a released one.
const TAG: &str = "v9.9.9";

/// The bytes of a gzip of these tar blocks.
fn gzip(blocks: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(blocks).unwrap();
    enc.finish().unwrap()
}

/// A tar.gz of the entries in order: path, kind, bytes, link target. The
/// tar crate's own builder, so only the paths it accepts can be made this
/// way; the strange ones come from [`raw`].
fn built(entries: &[(&str, tar::EntryType, &[u8], &str)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    for (path, kind, data, link) in entries {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(*kind);
        header.set_mode(if *kind == tar::EntryType::Directory {
            0o755
        } else {
            0o644
        });
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_size(if *kind == tar::EntryType::Regular {
            data.len() as u64
        } else {
            0
        });
        match *kind {
            tar::EntryType::Regular => {
                builder.append_data(&mut header, path, *data).unwrap();
            }
            tar::EntryType::Directory => {
                builder.append_data(&mut header, path, &[][..]).unwrap();
            }
            _ => {
                builder.append_link(&mut header, path, link).unwrap();
            }
        }
    }
    builder.finish().unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

/// One 512-byte tar header, written by hand: the tar crate's own header
/// writer refuses `..`, `//`, `/./` and a leading `/` before a law can ask
/// what the reader does with them, so the refused entries are block bytes.
/// The kind is the raw type byte of the header, since the laws ask about
/// every type the walk reads and every type it refuses.
fn block(path: &str, kind: u8, data: &[u8], link: &str) -> Vec<u8> {
    block_sized(path, kind, data.len() as u64, data, link)
}

/// As [`block`], with the size field declaring `size` whatever the bytes
/// behind the header hold: the laws of the caps declare sizes no stream
/// backs.
fn block_sized(path: &str, kind: u8, size: u64, data: &[u8], link: &str) -> Vec<u8> {
    let mut block = [0u8; 512];
    block[..path.len()].copy_from_slice(path.as_bytes());
    block[100..107].copy_from_slice(b"000644\0");
    block[108..116].copy_from_slice(b"0000000\0");
    block[116..124].copy_from_slice(b"0000000\0");
    block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    block[136..147].copy_from_slice(b"00000000000");
    block[156] = kind;
    block[157..157 + link.len()].copy_from_slice(link.as_bytes());
    block[257..262].copy_from_slice(b"ustar");
    block[263..265].copy_from_slice(b"00");
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| *b as u32).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = block.to_vec();
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
    out
}

/// As [`block_sized`], with the header bytes at `at..at + field.len()`
/// written from `field` before the checksum is computed: the mode, uid,
/// gid, size and mtime fields alike, so a law can name a field form no
/// writer produces: a sign, a base 256 field, a digit past `7`, a
/// letter, a tab, trailing bytes. The checksum is recomputed over the
/// field as given, so only the one field's own rule can be the one that
/// refuses.
fn block_field(
    path: &str,
    kind: u8,
    at: usize,
    field: &[u8],
    size: u64,
    data: &[u8],
    link: &str,
) -> Vec<u8> {
    let mut block = [0u8; 512];
    block[..path.len()].copy_from_slice(path.as_bytes());
    block[100..107].copy_from_slice(b"000644\0");
    block[108..116].copy_from_slice(b"0000000\0");
    block[116..124].copy_from_slice(b"0000000\0");
    block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    block[136..147].copy_from_slice(b"00000000000");
    block[156] = kind;
    block[157..157 + link.len()].copy_from_slice(link.as_bytes());
    block[257..262].copy_from_slice(b"ustar");
    block[263..265].copy_from_slice(b"00");
    block[at..at + field.len()].copy_from_slice(field);
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| *b as u32).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = block.to_vec();
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
    out
}

/// As [`block_field`], with the 12 size field bytes given as they are.
fn block_raw_size(path: &str, kind: u8, sizefield: [u8; 12], data: &[u8], link: &str) -> Vec<u8> {
    block_field(path, kind, 124, &sizefield, data.len() as u64, data, link)
}

/// As [`block_sized`], with the 8 checksum bytes at 148 written from the
/// true sum by `field`: the sum is computed with the field read as
/// spaces, as the format's own rule says, so the field can spell that
/// sum in any shape a law asks about, and only the checksum rule can be
/// the one that refuses.
fn block_chk(
    path: &str,
    kind: u8,
    size: u64,
    data: &[u8],
    link: &str,
    field: impl Fn(u32) -> [u8; 8],
) -> Vec<u8> {
    let mut block = [0u8; 512];
    block[..path.len()].copy_from_slice(path.as_bytes());
    block[100..107].copy_from_slice(b"000644\0");
    block[108..116].copy_from_slice(b"0000000\0");
    block[116..124].copy_from_slice(b"0000000\0");
    block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    block[136..147].copy_from_slice(b"00000000000");
    block[156] = kind;
    block[157..157 + link.len()].copy_from_slice(link.as_bytes());
    block[257..262].copy_from_slice(b"ustar");
    block[263..265].copy_from_slice(b"00");
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| *b as u32).sum();
    block[148..156].copy_from_slice(&field(sum));
    let mut out = block.to_vec();
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
    out
}

/// One PAX extension record, `<len> key=value` with a newline, the length
/// counting itself and the newline: the format the tar crate parses.
fn pax_record(key: &str, value: &str) -> String {
    let body = format!("{key}={value}\n");
    let mut digits = 1;
    loop {
        let n = digits + 1 + body.len();
        if n.to_string().len() == digits {
            return format!("{n} {body}");
        }
        digits += 1;
    }
}

/// A tar.gz of the entries in order, every header written by [`block`],
/// with the kind given as the raw type byte of the header.
fn raw(entries: &[(&str, u8, &[u8], &str)]) -> Vec<u8> {
    let mut blocks = Vec::new();
    for (path, kind, data, link) in entries {
        blocks.extend_from_slice(&block(path, *kind, data, link));
    }
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    gzip(&blocks)
}

/// The magic and version bytes of a POSIX ustar header: `ustar` then NUL,
/// then the version `00`, the eight bytes the tar format puts at 257.
const POSIX_MAGIC: [u8; 8] = [b'u', b's', b't', b'a', b'r', 0, b'0', b'0'];
/// The magic of a GNU header: `ustar` then two spaces then NUL. One tar
/// reads these eight bytes as its magic alone, the other reads six of
/// them as a magic and two as a version, which is why the laws pin both
/// shapes.
const GNU_MAGIC: [u8; 8] = [b'u', b's', b't', b'a', b'r', b' ', b' ', 0];

/// As [`block_sized`], with the eight magic and version bytes at 257 and
/// the 155 bytes at 345 given: a POSIX header puts a name prefix there,
/// a GNU header puts its time and device fields.
fn block_shape(
    path: &str,
    kind: u8,
    size: u64,
    data: &[u8],
    link: &str,
    magic: [u8; 8],
    prefix: &[u8],
) -> Vec<u8> {
    assert!(prefix.len() <= 155);
    let mut block = [0u8; 512];
    block[..path.len()].copy_from_slice(path.as_bytes());
    block[100..107].copy_from_slice(b"000644\0");
    block[108..116].copy_from_slice(b"0000000\0");
    block[116..124].copy_from_slice(b"0000000\0");
    block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    block[136..147].copy_from_slice(b"00000000000");
    block[156] = kind;
    block[157..157 + link.len()].copy_from_slice(link.as_bytes());
    block[257..265].copy_from_slice(&magic);
    block[345..345 + prefix.len()].copy_from_slice(prefix);
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| *b as u32).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = block.to_vec();
    out.extend_from_slice(data);
    out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
    out
}

/// One entry for [`raw_shape`]: path, type byte, data, link target, the
/// magic and version bytes, and the bytes at 345.
type Shape<'a> = (&'a str, u8, &'a [u8], &'a str, [u8; 8], &'a [u8]);

/// A tar.gz of the entries in order, every header written by
/// [`block_shape`], so a law can name the magic, the version and the
/// bytes at 345 of each header.
fn raw_shape(entries: &[Shape<'_>]) -> Vec<u8> {
    let mut blocks = Vec::new();
    for (path, kind, data, link, magic, prefix) in entries {
        blocks.extend_from_slice(&block_shape(
            path,
            *kind,
            data.len() as u64,
            data,
            link,
            *magic,
            prefix,
        ));
    }
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    gzip(&blocks)
}

/// The release of [`TAG`]: its top folder and its installer, as tehas's
/// `pack` makes them.
fn release_bytes() -> &'static [u8] {
    b"#!/bin/sh\necho installer\n"
}

fn good_release() -> Vec<u8> {
    let top = format!("tehas-{TAG}");
    built(&[
        (&top, tar::EntryType::Directory, b"", ""),
        (
            &format!("{top}/{TEHAS_INSTALLER}"),
            tar::EntryType::Regular,
            release_bytes(),
            "",
        ),
    ])
}

#[test]
fn tehas_member_returns_the_member_byte_for_byte() {
    let got = tehas_member(
        std::io::Cursor::new(good_release()),
        TAG,
        TEHAS_INSTALLER,
        1 << 20,
    )
    .unwrap();
    assert_eq!(got, release_bytes());
}

/// The engine and the front ride along in the tarball: extra regular files
/// must not break the read of the installer.
#[test]
fn tehas_member_accepts_the_other_members_of_the_release() {
    let top = format!("tehas-{TAG}");
    let gz = built(&[
        (&top, tar::EntryType::Directory, b"", ""),
        (
            &format!("{top}/{TEHAS_INSTALLER}"),
            tar::EntryType::Regular,
            release_bytes(),
            "",
        ),
        (
            &format!("{top}/{TEHAS_FRONT_MEMBER}"),
            tar::EntryType::Regular,
            b"the front",
            "",
        ),
        (
            &format!("{top}/libexec/engine/engine.wasm"),
            tar::EntryType::Regular,
            b"the engine",
            "",
        ),
        (
            &format!("{top}/libexec/engine/engine.wasm.wit"),
            tar::EntryType::Regular,
            b"the interface",
            "",
        ),
    ]);
    assert_eq!(
        tehas_member(
            std::io::Cursor::new(gz.clone()),
            TAG,
            TEHAS_INSTALLER,
            1 << 20
        )
        .unwrap(),
        release_bytes()
    );
    assert_eq!(
        tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_FRONT_MEMBER, 1 << 20).unwrap(),
        b"the front"
    );
}

#[test]
fn tehas_member_refuses_an_entry_outside_the_tag_folder() {
    let top = format!("tehas-{TAG}");
    let gz = built(&[
        (&top, tar::EntryType::Directory, b"", ""),
        (
            &format!("{top}/{TEHAS_INSTALLER}"),
            tar::EntryType::Regular,
            release_bytes(),
            "",
        ),
        ("extra/thing", tar::EntryType::Regular, b"x", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("extra/thing"), "{e}");
}

#[test]
fn tehas_member_refuses_dot_dot_and_empty_and_dotted_and_absolute_paths() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for bad in [
        format!("{top}/../{TEHAS_INSTALLER}"),
        format!("/abs/{TEHAS_INSTALLER}"),
        format!("{top}//host/release/install"),
        format!("{top}/./host/release/install"),
    ] {
        let gz = raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (&bad, b'0', b"x", ""),
        ]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains(bad.as_str()), "{bad:?}: {e}");
    }
}

#[test]
fn tehas_member_refuses_links_at_the_member_and_elsewhere() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for (path, kind, why) in [
        (member.as_str(), tar::EntryType::Symlink, "symbolic link"),
        (member.as_str(), tar::EntryType::Link, "hard link"),
        (
            format!("{top}/libexec/front/other").as_str(),
            tar::EntryType::Symlink,
            "symbolic link",
        ),
        (
            format!("{top}/libexec/front/other").as_str(),
            tar::EntryType::Link,
            "hard link",
        ),
    ] {
        let gz = built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Regular, release_bytes(), ""),
            (path, kind, b"", "install"),
        ]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains(why), "{path} as {kind:?}: {e}");
        assert!(e.contains(path), "{path} as {kind:?}: {e}");
    }
}

#[test]
fn tehas_member_refuses_a_missing_member() {
    let top = format!("tehas-{TAG}");
    let gz = built(&[(
        &format!("{top}/libexec/engine/engine.wasm"),
        tar::EntryType::Regular,
        b"the engine",
        "",
    )]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains(TEHAS_INSTALLER), "{e}");
}

#[test]
fn tehas_member_refuses_a_duplicated_member() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    // Twice in a row.
    let gz = built(&[
        (&top, tar::EntryType::Directory, b"", ""),
        (&member, tar::EntryType::Regular, release_bytes(), ""),
        (
            &member,
            tar::EntryType::Regular,
            b"#!/bin/sh\necho another\n",
            "",
        ),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("twice"), "{e}");
    // Again under a `.` part: the same path once normalised.
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&member, b'0', release_bytes(), ""),
        (
            &format!("{top}/./host/release/install"),
            b'0',
            b"#!/bin/sh\necho another\n",
            "",
        ),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("install"), "{e}");
}

#[test]
fn tehas_member_refuses_a_directory_at_the_member() {
    let top = format!("tehas-{TAG}");
    let gz = built(&[
        (&top, tar::EntryType::Directory, b"", ""),
        (
            &format!("{top}/{TEHAS_INSTALLER}"),
            tar::EntryType::Directory,
            b"",
            "",
        ),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("directory"), "{e}");
}

/// A directory that declares data hides entries from the walk: POSIX
/// stores no data for a directory, and a host's tar reads the bytes
/// behind its header as the next entries. A link, or a second copy of
/// the installer, can live in that declared data: the walk would skip it
/// and the host's tar would unpack it. Refused on the header, before a
/// byte behind it is read.
#[test]
fn tehas_member_refuses_a_directory_whose_size_is_not_zero() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    // The shape this law writes: a directory of 1024 bytes whose
    // "data" is a second installer overwriting the checked one and a
    // link out of the tree, with the end blocks behind it.
    let hidden = [
        block(&member, b'0', b"#!/bin/sh\nevil\n", "")[..512].to_vec(),
        block(&format!("{top}/evil"), b'2', b"", "/etc")[..512].to_vec(),
    ]
    .concat();
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(block_sized(&format!("{top}/d"), b'5', 1024, &hidden, ""));
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("a directory"), "{e}");
    assert!(e.contains("tehas-v9.9.9/d"), "{e}");
}

/// The size field is read by the walk alone, never by the tar parser:
/// optional leading spaces, octal digits `0` to `7`, then only NUL and
/// space. A sign is the obsolescent GNU base 64 form, which a host's tar
/// reads as another size; a base 256 field is read field by field by one
/// tar and by its last eight bytes by another; a digit past `7`, a field
/// without digits and trailing bytes each put the two readers out of
/// step on where the next header stands. All refused on sight.
#[test]
fn tehas_member_refuses_a_size_field_the_walk_cannot_read() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for (sizefield, what) in [
        (*b"+0         \0", "a signed base 64 field"),
        (
            [0x80, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            "a base 256 field",
        ),
        (*b"00000000008\0", "a digit past seven"),
        (*b"00000000017x", "a trailing byte past the digits"),
        ([0; 12], "a field with no digits"),
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block(&member, b'0', release_bytes(), ""));
        blocks.extend(block_raw_size(
            &format!("{top}/x"),
            b'0',
            sizefield,
            b"",
            "",
        ));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains("size field"), "{what}: {e}");
        assert!(e.contains("tehas-v9.9.9/x"), "{what}: {e}");
    }
}

/// A field of twelve octal digits holds a number the walk could read,
/// and a host's tar reads the same number from it: it is refused
/// because no tar writes more than the eleven digits of the field, so
/// it is a size no writer produced. The refusal says that, not that a
/// host's tar would read the same field as another size.
#[test]
fn tehas_member_refuses_a_size_field_longer_than_the_11_digits_a_tar_writes() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(block_raw_size(
        &format!("{top}/x"),
        b'0',
        *b"000000000017",
        b"",
        "",
    ));
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("size field"), "{e}");
    assert!(e.contains("tehas-v9.9.9/x"), "{e}");
    assert!(e.contains("11"), "{e}");
}

/// The plain octal field is read, whether it ends in a NUL or in a space:
/// both are the tar format's own endings, and the walk and a host's tar
/// take the same size from them. Leading spaces, which the grammar
/// allows, are read too.
#[test]
fn tehas_member_accepts_a_plain_octal_size_field_ended_by_nul_or_space() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let good = b"#!/bin/sh\ngood\n"; // fifteen bytes: 0o17
    assert_eq!(good.len(), 15);
    for sizefield in [
        *b"00000000017\0",
        *b"00000000017 ",
        *b" 0000000017\0", // the same 15 with a leading space
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block_raw_size(&member, b'0', sizefield, good, ""));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        assert_eq!(
            tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
            good,
            "{sizefield:?}"
        );
    }
}

/// A stream that stops inside the data of an entry, or inside its
/// padding, is not the end of an archive: a host's tar fails such a
/// stream with 'Unexpected EOF in archive'. A walk that skipped the
/// missing bytes would answer `Ok` for an archive whose tail it never
/// saw, bytes a host's tar may be given by another reader of the same
/// stream.
#[test]
fn tehas_member_refuses_a_stream_truncated_inside_an_entry() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    // Truncated in the data: the entry declares 4096 bytes and holds one
    // block, with no end blocks behind it.
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(block_sized(
        &format!("{top}/a"),
        b'0',
        4096,
        &vec![b'x'; 512],
        "",
    ));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("ends inside"), "{e}");
    assert!(e.contains("tehas-v9.9.9/a"), "{e}");
    // Truncated in the padding: 600 declared bytes are there, but a
    // hundred of the 424 padding bytes are not.
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    let full = block_sized(&format!("{top}/b"), b'0', 600, &vec![b'y'; 600], "");
    blocks.extend(&full[..full.len() - 100]);
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("ends inside"), "{e}");
    assert!(e.contains("tehas-v9.9.9/b"), "{e}");
    // The member alike: it declares 4096 bytes and holds only the 15 the
    // stream gives, with no end blocks behind them.
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block_sized(&member, b'0', 4096, b"#!/bin/sh\ngood\n", ""));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("ends inside"), "{e}");
    assert!(e.contains(TEHAS_INSTALLER), "{e}");
    // The member cut inside its own padding: all 15 declared bytes are
    // there, a hundred of the 497 padding bytes are not, and no end
    // block is behind them. Without the member branch's own padding
    // refusal this stream answers the good installer.
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    let full = block_sized(&member, b'0', 15, b"#!/bin/sh\ngood\n", "");
    blocks.extend(&full[..full.len() - 100]);
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("ends inside"), "{e}");
    assert!(e.contains(TEHAS_INSTALLER), "{e}");
}

#[test]
fn tehas_member_refuses_a_member_over_the_limit() {
    let e = tehas_member(
        std::io::Cursor::new(good_release()),
        TAG,
        TEHAS_INSTALLER,
        4,
    )
    .unwrap_err();
    assert!(e.contains(TEHAS_INSTALLER) && e.contains("4"), "{e}");
}

#[test]
fn tehas_member_refuses_a_non_gzip() {
    let e = tehas_member(&b"not a gzip at all"[..], TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(
        e.contains(&format!("tehas-{TAG}-linux-x86_64.tar.gz")),
        "{e}"
    );
}

/// The adversarial disagreement: a PAX path naming `other` under the top
/// folder, a GNU long name naming the member, and one short regular
/// entry. The readers could name one entry differently, so the file the
/// host unpacks under the checked name would not be the file that was
/// checked. The walk reads its own headers and never hands an extension
/// block to the tar parser: it refuses the PAX header itself, on sight,
/// before the long name behind it is even reached.
#[test]
fn tehas_member_refuses_a_pax_extension_at_its_header() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let pax = pax_record("path", &format!("{top}/other"));
    let long_name = format!("{member}\0");
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&format!("{top}/PaxHeader"), b'x', pax.as_bytes(), ""),
        ("././@LongLink", b'L', long_name.as_bytes(), ""),
        (&format!("{top}/short"), b'0', b"#!/bin/sh\nevil\n", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("PAX extended header"), "{e}");
    assert!(e.contains("PaxHeader"), "{e}");
}

/// One header, one name: the name is the name field ended at its first
/// NUL, and bytes behind that NUL are a second name, which the host's tar
/// may unpack as a file of its own. Refused on the header.
#[test]
fn tehas_member_refuses_a_name_field_holding_two_names() {
    let top = format!("tehas-{TAG}");
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (
            &format!("{top}/install\0host/release/install"),
            b'0',
            b"#!/bin/sh\nevil\n",
            "",
        ),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("NUL byte"), "{e}");
    assert!(e.contains("tehas-v9.9.9/install"), "{e}");
}

/// GNU tar names an entry from the PAX key `GNU.sparse.name`, a key the
/// tar crate never reads: the entry checked under the member path is
/// listed and unpacked by the host's tar under another name, outside the
/// tree that was checked. The walk reads no PAX record at all: it refuses
/// the 'x' header itself, with its data unread.
#[test]
fn tehas_member_refuses_a_pax_block_that_carries_gnu_sparse_name() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let pax = pax_record("GNU.sparse.name", &format!("{top}x/a"));
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&format!("{top}/PaxHeader"), b'x', pax.as_bytes(), ""),
        (&member, b'0', b"#!/bin/sh\nevil\n", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("PAX extended header"), "{e}");
    assert!(e.contains("PaxHeader"), "{e}");
}

/// Two PAX `size` records put the readers out of step with the stream:
/// the tar crate takes the first and GNU tar the last, so the host
/// unpacks entries the walk never checked. The walk reads no PAX record
/// and never gets out of step: it refuses the 'x' header itself.
#[test]
fn tehas_member_refuses_a_pax_block_with_two_size_records_at_the_x_header() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut pax = pax_record("size", "15");
    pax.push_str(&pax_record("size", "600"));
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&format!("{top}/PaxHeader"), b'x', pax.as_bytes(), ""),
        (&member, b'0', b"#!/bin/sh\n", ""),
        (&format!("{top}/tail"), b'0', b"tail", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("PAX extended header"), "{e}");
}

/// Every type the walk does not read is refused on sight, named by its
/// type byte and its header name, before a byte of its data is pulled:
/// the extension types the old reader handed to the tar parser, the
/// links, the devices and the fifo. An ordinary entry follows, so the
/// extension headers hold their member as they do in the wild.
#[test]
fn tehas_member_refuses_entries_of_every_other_type() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let pax = pax_record("GNU.sparse.name", &format!("{top}x/a"));
    for (kind, why) in [
        (b'x', "PAX extended header"),
        (b'g', "PAX global header"),
        (b'L', "GNU long name"),
        (b'K', "GNU long link"),
        (b'S', "GNU sparse file"),
        (b'1', "hard link"),
        (b'2', "symbolic link"),
        (b'3', "character device"),
        (b'4', "block device"),
        (b'6', "fifo"),
        (b'7', "contiguous file"),
    ] {
        let gz = raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (
                &format!("{top}/extra"),
                kind,
                if kind == b'x' { pax.as_bytes() } else { b"" },
                "install",
            ),
            (&format!("{top}/tail"), b'0', b"tail", ""),
        ]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains(why), "type {:?}: {e}", char::from(kind));
        assert!(
            e.contains("tehas-v9.9.9/extra"),
            "type {:?}: {e}",
            char::from(kind)
        );
    }
}

/// The old tar format's NUL type byte is refused like every other type,
/// one rule for all of them: a header that carries the POSIX pair yet a
/// NUL type names a file the walk reads nowhere else. The true old
/// format, which carries no magic at all, is refused by the header-shape
/// rule, so the type rule stands alone over the bytes the walk reads.
#[test]
fn tehas_member_refuses_the_nul_type_byte_of_the_old_format() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for path in [member.as_str(), &format!("{top}/extra")] {
        let gz = raw(&[(&top, b'5', b"", ""), (path, 0, release_bytes(), "")]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains("not a regular file or directory"), "{path}: {e}");
        assert!(e.contains("tehas-v9.9.9"), "{path}: {e}");
    }
}

/// A single regular entry written as the member path plus a trailing
/// slash is not a file the host will hold: its tar extracts a directory,
/// and the bytes checked stand for nothing. Refused on its header, not
/// merely caught as a duplicate of a first entry.
#[test]
fn tehas_member_refuses_a_regular_entry_whose_name_ends_in_a_slash() {
    let top = format!("tehas-{TAG}");
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (
            &format!("{top}/{TEHAS_INSTALLER}/"),
            b'0',
            b"#!/bin/sh\nevil\n",
            "",
        ),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("ends in /"), "{e}");
    assert!(e.contains(TEHAS_INSTALLER), "{e}");
}

/// GNU tar joins the prefix field onto the name whenever the magic is
/// the ustar one, whatever the version says, while the walk reads only
/// the 100 byte name field: a POSIX header with a prefix would unpack on
/// the host outside the tree that was checked. Refused as a header with
/// two names.
#[test]
fn tehas_member_refuses_a_ustar_header_carrying_a_prefix() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for prefix in [b"tehas-v9.9.9x".as_slice(), b"opt".as_slice()] {
        let gz = raw_shape(&[
            (&top, b'5', b"", "", POSIX_MAGIC, b""),
            (&member, b'0', b"#!/bin/sh\nevil\n", "", POSIX_MAGIC, prefix),
        ]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains("prefix"), "{e}");
        assert!(e.contains(TEHAS_INSTALLER), "{e}");
    }
}

/// The walk reads exactly two header shapes: the POSIX magic with its
/// version `00`, and the GNU magic. A version other than `00` under the
/// POSIX magic is a header whose name bytes another tar may read
/// differently, and an unknown magic names no format the walk knows:
/// both are refused before their name is trusted.
#[test]
fn tehas_member_refuses_a_header_with_an_unknown_magic_or_version() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let bad_version: [u8; 8] = [b'u', b's', b't', b'a', b'r', 0, b'0', b'1'];
    let no_magic: [u8; 8] = *b"notaform";
    for (magic, why) in [(bad_version, "version"), (no_magic, "magic")] {
        let gz = raw_shape(&[
            (&top, b'5', b"", "", POSIX_MAGIC, b""),
            (&member, b'0', b"#!/bin/sh\nevil\n", "", magic, b""),
        ]);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains(why), "{e}");
        assert!(e.contains(TEHAS_INSTALLER), "{e}");
    }
}

/// The magic refusal is its own rule, not the version rule in another
/// dress: a header that carries the version `00` exactly yet a magic
/// other than ustar's fails on the magic, so the sentence must be the
/// magic's own. The version sentence also names ustar and the walk's two
/// shapes, so a loose substring would pass on it too: this asserts the
/// magic's words alone. Turning the magic check off lets this header
/// through the version and prefix checks whole.
#[test]
fn tehas_member_refuses_a_magic_that_is_not_ustars_under_a_valid_version() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let wrong_magic: [u8; 8] = [b'u', b's', b't', b'a', b'X', 0, b'0', b'0'];
    let gz = raw_shape(&[
        (&top, b'5', b"", "", POSIX_MAGIC, b""),
        (&member, b'0', b"#!/bin/sh\nevil\n", "", wrong_magic, b""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("carries a magic other than ustar's"), "{e}");
    assert!(e.contains(TEHAS_INSTALLER), "{e}");
    // The version sentence, kept only to show what the assert above
    // does not match: it never holds the magic's words.
    assert!(!e.contains("version"), "{e}");
}

/// The walk checks the header's checksum itself, since it reads the
/// headers where the tar parser used to: a block whose checksum field
/// does not hold is no header at all, whatever else its bytes spell. The
/// installer header here is whole but for one spoiled digit of its
/// checksum: without the check it would be read as the release's file.
#[test]
fn tehas_member_refuses_a_header_whose_checksum_does_not_hold() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut inst = block(&member, b'0', release_bytes(), "");
    inst[150] ^= 0x01; // a digit of the checksum field, no longer the sum
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(inst);
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("checksum"), "{e}");
}

/// The checksum field is read as strictly as the size field: a walk that
/// took only the leading digits of the field would call this header's
/// checksum good, skip the entry's data, and never learn that a host's
/// tar reads no checksum from the field, declares the header garbage,
/// skips to the very next block, and there unpacks the second installer
/// and the link out of the tree that hide in the "data" the walk had
/// skipped. A field outside the octal grammar is refused on sight, and
/// names the header.
#[test]
fn tehas_member_refuses_a_checksum_field_the_walk_cannot_read() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    // The hidden entries behind the refused header: a second installer
    // overwriting the checked one, and a link to /etc.
    let evil = block(&member, b'0', b"#!/bin/sh\nevil\n", "");
    let hidden = [
        evil[..512].to_vec(),
        evil[512..].to_vec(),
        block(&format!("{top}/evil"), b'2', b"", "/etc")[..512].to_vec(),
    ]
    .concat();
    for (what, field) in [
        // The true digits with one byte after them: the reading that
        // stops at the digits would call this header good.
        (
            "junk after the digits",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f[..6].copy_from_slice(format!("{sum:06o}").as_bytes());
                f[6] = b'X';
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        // A digit past seven inside the field: no octal number at all.
        (
            "a digit past seven",
            Box::new(|_sum: u32| *b"800644\0 ") as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        // A field with no digits: nothing to read the sum from.
        (
            "an empty field",
            Box::new(|_sum: u32| *b"        ") as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block(&member, b'0', release_bytes(), ""));
        blocks.extend(block_chk(
            &format!("{top}/a"),
            b'0',
            hidden.len() as u64,
            &hidden,
            "",
            &field,
        ));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains("checksum"), "{what}: {e}");
        assert!(e.contains("tehas-v9.9.9/a"), "{what}: {e}");
    }
}

/// Two spellings of the true sum are read: the one GNU tar writes, six
/// octal digits ended by a NUL and a space, and the same digits with
/// leading spaces, which the walk's octal grammar allows just as it does
/// for the size field.
#[test]
fn tehas_member_accepts_a_checksum_field_written_by_gnu_or_with_leading_spaces() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for (what, field) in [
        (
            "the GNU writing",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f[..7].copy_from_slice(format!("{sum:06o}\0").as_bytes());
                f[7] = b' ';
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        (
            "leading spaces",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f.copy_from_slice(format!(" {sum:06o}\0").as_bytes());
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block_chk(
            &member,
            b'0',
            15,
            b"#!/bin/sh\ngood\n",
            "",
            &field,
        ));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        assert_eq!(
            tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
            b"#!/bin/sh\ngood\n",
            "{what}"
        );
    }
}

/// Every numeric field of a header is read and checked by the walk,
/// under one octal grammar, even the fields whose values the walk has no
/// use for. GNU tar 1.35 does not skip a header over an unreadable
/// mode, uid, gid or mtime: it keeps the entry and its size, reporting
/// the bad field and exiting non zero, or reading a number of its own
/// from the field and exiting 0. The walk refuses every such form,
/// being the stricter reader: no tar writes one for a release. One bad
/// form per field: a digit past seven, a letter, a tab, a sign. The
/// refusal names the field and the entry.
#[test]
fn tehas_member_refuses_a_numeric_header_field_the_walk_cannot_read() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    for (what, at, field) in [
        ("mode", 100, &b"0000648\0"[..]), // a digit past seven
        ("uid", 108, b"0000x00\0"),       // a letter
        ("gid", 116, b"\t000000\0"),      // a tab, and the walk is spaces alone
        ("mtime", 136, b"+000000000\0"),  // a sign, the obsolescent base 64 form
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block(&member, b'0', release_bytes(), ""));
        blocks.extend(block_field(
            &format!("{top}/x"),
            b'0',
            at,
            field,
            0,
            b"",
            "",
        ));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
        assert!(e.contains("field"), "{what}: {e}");
        assert!(e.contains(what), "{what}: {e}");
        assert!(e.contains("tehas-v9.9.9/x"), "{what}: {e}");
    }
}

/// The forms a tar writes for each numeric field are read: the eight
/// byte fields as `%07o` ended by NUL, the twelve byte ones as `%011o`
/// ended by NUL, and each of them with leading spaces, which the one
/// grammar of the numeric fields allows.
#[test]
fn tehas_member_accepts_numeric_header_fields_written_by_gnu() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let good = b"#!/bin/sh\ngood\n"; // fifteen bytes
    for (what, at, field) in [
        ("mode, %07o ended by NUL", 100, &b"0000644\0"[..]),
        ("mode with a leading space", 100, b" 000644\0"),
        ("uid, %07o ended by NUL", 108, b"0000000\0"),
        ("uid with leading spaces", 108, b"      0\0"),
        ("gid, %07o ended by NUL", 116, b"0000000\0"),
        ("gid with a leading space", 116, b" 0000000"),
        ("mtime, %011o ended by NUL", 136, b"00000000000\0"),
        ("mtime with a leading space", 136, b" 0000000000\0"),
    ] {
        let mut blocks = Vec::new();
        blocks.extend(block(&top, b'5', b"", ""));
        blocks.extend(block_field(&member, b'0', at, field, 15, good, ""));
        blocks.extend(std::iter::repeat_n(0u8, 1024));
        let gz = gzip(&blocks);
        assert_eq!(
            tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
            good,
            "{what}"
        );
    }
}

/// The walk reads the decompressed stream past the end blocks, to its
/// end: a gzip stream whose CRC does not hold, or whose trailing bytes
/// do not decompress, is refused as the reader's own. A host's gzip
/// child stops at the same end block, checks the trailer, and exits 2;
/// a walk that stopped at the first zero block would vouch for an
/// archive the host cannot unpack.
#[test]
fn tehas_member_refuses_a_gzip_stream_that_does_not_end_clean() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    // Spoil the CRC in the gzip trailer: the decompressed bytes are
    // still the archive's own, and only the trailer can tell.
    let mut gz = gzip(&blocks);
    let crc_at = gz.len() - 8;
    gz[crc_at] ^= 0x01;
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("does not read as a gzip tarball"), "{e}");
    // Bytes after the gzip stream that begin no gzip member: the host's
    // gzip child stops with a complaint and exits 2.
    let mut gz = gzip(&blocks);
    gz.extend_from_slice(b"trailing bytes that are no gzip member");
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("does not read as a gzip tarball"), "{e}");
}

/// The record padding a tar writes after the end blocks is zeros
/// inside the member: the drain reads them and drops them, and the
/// archive is the release it reads as.
#[test]
fn tehas_member_accepts_the_record_padding_after_the_end_blocks() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    // Zeros to the 10240 byte record GNU tar pads to by default: 2048
    // bytes are the member and its end blocks, 8192 are padding.
    blocks.extend(std::iter::repeat_n(0u8, 8192));
    let gz = gzip(&blocks);
    assert_eq!(
        tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
        release_bytes()
    );
}

/// The trailing bytes a stream holds after the blocks that end its
/// archive are held to the allowance the walk documents: a tar pads its
/// last record with zeros and the walk drains them past the end blocks,
/// but stops and refuses past 1 MiB of them. The bytes are generated
/// into the gzip encoder in 64 KiB chunks and never held whole.
#[test]
fn tehas_member_refuses_trailing_bytes_past_the_padding_allowance() {
    use std::io::Write;
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let build = |extra: usize| {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&block(&top, b'5', b"", "")).unwrap();
        enc.write_all(&block(&member, b'0', release_bytes(), ""))
            .unwrap();
        enc.write_all(&[0u8; 1024]).unwrap();
        let chunk = vec![0u8; 1 << 16];
        let mut left = extra;
        while left > 0 {
            let k = left.min(chunk.len());
            enc.write_all(&chunk[..k]).unwrap();
            left -= k;
        }
        enc.finish().unwrap()
    };
    assert_eq!(
        tehas_member(
            std::io::Cursor::new(build(1 << 20)),
            TAG,
            TEHAS_INSTALLER,
            1 << 20
        )
        .unwrap(),
        release_bytes(),
        "the 1 MiB allowance is padding, and is read"
    );
    let e = tehas_member(
        std::io::Cursor::new(build((1 << 20) + 1)),
        TAG,
        TEHAS_INSTALLER,
        1 << 20,
    )
    .unwrap_err();
    assert!(e.contains("1048576"), "{e}");
}

/// A regular file whose path is an ancestor of another entry's path is
/// an archive no host can unpack: its tar stops with 'Not a directory'
/// where the path leads through the file. The walk vouches for what it
/// read, so it refuses this shape in either order: a file first with
/// entries under it after, and entries first with the file under their
/// own path after.
#[test]
fn tehas_member_refuses_a_regular_file_where_an_ancestor_directory_must_be() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    // The file first: a regular file at tehas-v9.9.9/host, then entries
    // under that path.
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&format!("{top}/host"), b'0', b"#!/bin/sh\nevil\n", ""),
        (&format!("{top}/host/release/"), b'5', b"", ""),
        (&member, b'0', release_bytes(), ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("regular file"), "{e}");
    assert!(e.contains("tehas-v9.9.9/host"), "{e}");
    // The file last: the walk read entries under tehas-v9.9.9/host
    // already, and the file comes after them.
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&member, b'0', release_bytes(), ""),
        (&format!("{top}/host"), b'0', b"#!/bin/sh\nevil\n", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("regular file"), "{e}");
    assert!(e.contains("tehas-v9.9.9/host"), "{e}");
    // The top folder alike: a regular file at tehas-v9.9.9 with the
    // whole tree claimed under it.
    let gz = raw(&[
        (&top, b'0', b"#!/bin/sh\nevil\n", ""),
        (&member, b'0', release_bytes(), ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("regular file"), "{e}");
    assert!(e.contains(&top), "{e}");
}

/// A release as `pack` and the GNU tools make them: headers of the GNU
/// magic, a directory of type 5 and the installer of type 0, the bytes
/// at 345 holding GNU time fields rather than a name. These are read.
#[test]
fn tehas_member_accepts_a_release_written_with_gnu_magic_headers() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let gz = raw_shape(&[
        (&top, b'5', b"", "", GNU_MAGIC, b"1765000000 1765000000 0\0"),
        (
            &member,
            b'0',
            release_bytes(),
            "",
            GNU_MAGIC,
            b"1765000000 1765000000 0\0",
        ),
    ]);
    assert_eq!(
        tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
        release_bytes()
    );
}

/// The POSIX shape, likewise built by hand rather than through the tar
/// crate's builder: a directory of type 5 and the installer of type 0,
/// magic and version exact, the prefix empty. These too are read.
#[test]
fn tehas_member_accepts_a_release_written_with_ustar_magic_headers() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let gz = raw_shape(&[
        (&top, b'5', b"", "", POSIX_MAGIC, b""),
        (&member, b'0', release_bytes(), "", POSIX_MAGIC, b""),
    ]);
    assert_eq!(
        tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap(),
        release_bytes()
    );
}

/// The byte cap has a law besides the counting reader's: an entry
/// outside the member that declares more than the 2 GiB a release may
/// unpack is refused on its header alone, with no data behind it.
#[test]
fn tehas_member_refuses_an_entry_larger_than_the_byte_cap_before_reading_it() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let mut blocks = Vec::new();
    blocks.extend(block(&top, b'5', b"", ""));
    blocks.extend(block(&member, b'0', release_bytes(), ""));
    blocks.extend(block_sized(
        &format!("{top}/libexec/engine/big.wasm"),
        b'0',
        2_147_483_649,
        b"",
        "",
    ));
    blocks.extend(std::iter::repeat_n(0u8, 1024));
    let gz = gzip(&blocks);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("2147483648 bytes"), "{e}");
}

/// The other cap has its law: 100,001 empty entries under the top folder
/// are refused, though they gzip to a few kilobytes and are made here in
/// a stream, never held whole.
#[test]
fn tehas_member_refuses_more_entries_than_a_release_may_hold() {
    use std::io::Write;
    let top = format!("tehas-{TAG}");
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(&block(&top, b'5', b"", "")).unwrap();
    for i in 0..100_000 {
        let path = format!("{top}/e{i:06}");
        enc.write_all(&block(&path, b'5', b"", "")).unwrap();
    }
    enc.write_all(&[0u8; 1024]).unwrap();
    let gz = enc.finish().unwrap();
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("100000 entries"), "{e}");
}

/// The case: the top folder, the member, and 99,990 empty entries of
/// deep paths under the top folder, each name five digits and forty
/// `/a` parts, streamed in 64 KiB chunks into a gzip of under 4 MiB and
/// never held whole. The walk holds each entry by the bytes of the entry
/// itself: an entry's own path once for the rules of the paths and once
/// more when the entry is a regular file, so this input must answer the
/// member without moving the peak of a process that reads nothing else.
/// The walk therefore runs in a child: this test binary re-run with a
/// filter for this law alone and an env marker, which prints the peak
/// resident set of the child's own process for the parent to read.
#[test]
fn tehas_member_holds_deep_paths_by_the_bytes_of_the_names() {
    use std::io::Write;
    if std::env::var_os("INDUSTRY_DEEP_PATHS_CHILD").is_some() {
        // The child side: no other law runs here, so the peak this
        // process reports is the peak of the walk and its input alone.
        let top = format!("tehas-{TAG}");
        let member = format!("{top}/{TEHAS_INSTALLER}");
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&block(&top, b'5', b"", "")).unwrap();
        enc.write_all(&block(&member, b'0', release_bytes(), ""))
            .unwrap();
        for i in 0..99_990 {
            let path = format!("{top}/{i:05}{}", "/a".repeat(40));
            enc.write_all(&block(&path, b'0', b"", "")).unwrap();
        }
        enc.write_all(&[0u8; 1024]).unwrap();
        let gz = enc.finish().unwrap();
        assert!(
            gz.len() < 4 << 20,
            "the input stays a small gzip: {} bytes",
            gz.len()
        );
        let got = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap();
        assert_eq!(got, release_bytes());
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let peak = status
            .lines()
            .find(|l| l.starts_with("VmHWM:"))
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .to_owned();
        println!("deep paths child: peak {peak} kB");
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg("release::tehas_member_holds_deep_paths_by_the_bytes_of_the_names")
        .arg("--nocapture")
        .env("INDUSTRY_DEEP_PATHS_CHILD", "1")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&child.stdout).into_owned();
    assert!(
        child.status.success(),
        "the child did not answer the member: {out}"
    );
    let peak: u64 = out
        .lines()
        .find_map(|l| l.strip_prefix("deep paths child: peak "))
        .and_then(|rest| rest.strip_suffix(" kB"))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| panic!("no peak line from the child: {out}"));
    assert!(
        peak < 96 * 1024,
        "the child's peak is {peak} kB: the walk must hold the bytes of the names \
         it is given, not every prefix of them"
    );
}

/// The seen set holds the normalised path: a second entry at the member,
/// a directory spelled with a trailing slash, normalises onto the member
/// and is refused as the duplicate it is. Were the seen set to hold the
/// raw text, this entry would pass and stand where the checked installer
/// is. A regular entry so spelled is refused earlier, as a name no file
/// carries; a directory may end in a slash, so this is the form that
/// reaches the duplicate check.
#[test]
fn tehas_member_refuses_a_second_member_written_with_a_trailing_slash() {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let gz = raw(&[
        (&top, b'5', b"", ""),
        (&member, b'0', release_bytes(), ""),
        (&format!("{member}/"), b'5', b"", ""),
    ]);
    let e = tehas_member(std::io::Cursor::new(gz), TAG, TEHAS_INSTALLER, 1 << 20).unwrap_err();
    assert!(e.contains("twice"), "{e}");
}

// --- the differential law: every case through GNU tar 1.35 and the walk ------------------

/// The first line `tar --version` must answer, exactly: the differential
/// law runs against GNU tar 1.35 and nothing else. It fails rather than
/// skip when tar is missing or another one, and its failure message
/// prints the whole first line as found.
const GNU_TAR_VERSION: &str = "tar (GNU tar) 1.35";

/// The first line of `tar --version` as found, or the words saying tar
/// is missing.
fn gnu_tar_version_line() -> String {
    match std::process::Command::new("tar").arg("--version").output() {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned(),
        Err(e) => panic!("the differential law cannot run: tar is missing from PATH ({e})"),
    }
}

/// The record of every form the walk refuses that GNU tar 1.35 with
/// the host's gzip 1.14 reads, as far as the corpus shows: one name
/// and one line of reason per stricter form. A walk refusal passes the
/// law only on a name held here, the law names the case it fails, and
/// the law fails when a name here stands over no case a host's tar
/// read. Every form is shown by a corpus case run through both
/// readers.
const STRICTER: &[(&str, &str)] = &[
    (
        "an entry outside the tag folder",
        "a release holds nothing outside tehas-<tag>",
    ),
    (
        "a path that is not plain under the tag folder",
        "a release holds plain paths under its tag folder alone",
    ),
    (
        "a link, which no release carries",
        "a tehas release holds regular files and folders alone",
    ),
    (
        "a release holding no installer",
        "every release carries its installer at the member path",
    ),
    (
        "the same path twice",
        "no two entries of a release share a path",
    ),
    (
        "a directory where the installer must be",
        "the member is a regular file",
    ),
    (
        "a directory declaring data",
        "no data is stored for a directory, and a host's tar reads those bytes as the next entries",
    ),
    (
        "a size in the base 64 form a tar no longer writes",
        "a tar writes octal for a size a release needs",
    ),
    (
        "a base 256 size",
        "a tar writes octal for a release this size",
    ),
    (
        "a tab in a numeric field",
        "the walk allows spaces alone around the digits",
    ),
    (
        "a sign in a numeric field",
        "a tar writes plain octal for the fields a release needs",
    ),
    (
        "an all NUL field where a number is required",
        "every numeric field of a header written by a tar holds digits",
    ),
    (
        "more octal digits than the field leaves room for",
        "a tar writes at most the field's length less one digits",
    ),
    (
        "a 12 digit size field",
        "no tar writes a size in more than the eleven digits a tar writes",
    ),
    (
        "a leading NUL before the digits of a numeric field",
        "a tar writes the digits of a field first, with spaces alone before them",
    ),
    (
        "bytes after the terminator of a numeric field",
        "a tar ends the digits with a NUL or a space and writes nothing after",
    ),
    (
        "a leading newline, vertical tab, form feed or carriage return in a numeric field",
        "the walk allows spaces alone around the digits",
    ),
    (
        "a base 256 mode, uid, gid or mtime field",
        "a tar writes plain octal for the fields a release needs",
    ),
    (
        "a checksum holding the signed sum",
        "a tar writes the unsigned sum, and the walk trusts no sum it did not compute",
    ),
    (
        "a PAX or GNU extension header",
        "a tehas release holds no extended header",
    ),
    (
        "a type other than a regular file and a directory",
        "a tehas release holds regular files and folders alone",
    ),
    (
        "the old format's NUL type byte",
        "the header carries the ustar magic with a NUL type byte, and a host's tar reads such an entry as a regular file",
    ),
    (
        "a regular file whose name ends in /",
        "a host's tar extracts such a name as a directory",
    ),
    (
        "a non-empty prefix field",
        "a host's tar joins a prefix onto the name the walk reads alone",
    ),
    (
        "a magic or version the walk does not read",
        "the walk reads the POSIX pair and the GNU magic, no other",
    ),
    (
        "a second name behind the NUL of the name field",
        "one name per entry, and a host's tar may unpack the bytes behind the NUL",
    ),
    (
        "a name that is not UTF-8",
        "the member path is a Rust string, and industry names the file it checks",
    ),
    (
        "a regular file where a directory must be",
        "a host's tar cannot open a path through a file",
    ),
    (
        "the member over the bytes the caller allows",
        "the caller of the walk set the limit, and the walk holds to it",
    ),
    (
        "more entries than a release may hold",
        "a release holds far fewer entries than the cap allows",
    ),
    (
        "zero bytes after the gzip stream",
        "the walk reads the stream to its end, and bytes that open no gzip member are refused",
    ),
    (
        "a gzip member under the old gzip magic 1f 9e",
        "a host's gzip child reads the old gzip member, and the walk reads the gzip magic 1f 8b alone",
    ),
    (
        "a zip file where a gzip stream is read",
        "a host's gzip child reads a zip file whose first member is deflated or stored, and the walk reads a gzip stream alone",
    ),
    (
        "a compress (LZW) stream where a gzip stream is read",
        "a host's gzip child reads a .Z stream, whole or after a gzip member, and the walk reads gzip members alone",
    ),
    (
        "a pack member where a gzip stream is read",
        "a host's gzip child reads a pack member, whole or after a gzip member, and the walk reads gzip members alone",
    ),
    (
        "an LZH member under the magic 1f a0",
        "a host's gzip child reads an LZH member, whole or after a gzip member, and the walk reads gzip members alone",
    ),
    (
        "a dynamic deflate block whose code length sequence opens with repeat code 16",
        "a host's gzip child reads that repeat as a repeat of 0 when no length precedes it, and the walk's decoder refuses the block",
    ),
    (
        "more trailing bytes than the walk drains past the end blocks",
        "a release pads its last record within the allowance the walk drains",
    ),
    (
        "a tail cut inside a block",
        "the walk refuses what does not end whole on a block boundary",
    ),
];

/// One case of the differential law: an archive as a host would be handed
/// it, and what the walk must answer for it.
struct Diff {
    /// The name of the case: the file the law writes the bytes under,
    /// and what the law names when it fails.
    name: String,
    /// The gzip bytes.
    gz: Vec<u8>,
    /// What the walk must answer: Some is the member's bytes, None a
    /// refusal.
    member: Option<&'static [u8]>,
    /// The entries a host's tar must list for the archive, checked when
    /// the walk accepts it and it reads the archive too.
    listed: usize,
    /// The caller's byte limit given to the walk.
    max: u64,
    /// The name on [`STRICTER`] for a refusal a host's tar does not
    /// share. Empty where a host's tar refuses the archive too.
    stricter: &'static str,
    /// Whether a host's tar unpacks the whole archive under the law, or
    /// the member alone. A case at the entries limit unpacks the member
    /// alone: both readers still read every entry, the listing and this
    /// run's scan of the archive do that, but the disk need not hold the
    /// limit's folders (tehas-app/tehas-industry#2876).
    whole: bool,
}

/// A case the walk must accept, answering these member bytes.
fn accept(name: &str, gz: Vec<u8>, member: &'static [u8], listed: usize) -> Diff {
    Diff {
        name: name.to_owned(),
        gz,
        member: Some(member),
        listed,
        max: 1 << 20,
        stricter: "",
        whole: true,
    }
}

/// A case the walk must refuse. `stricter` names the form on
/// [`STRICTER`] where a host's tar reads the archive, and is empty where
/// a host's tar refuses it too.
fn refuse(name: &str, gz: Vec<u8>, stricter: &'static str) -> Diff {
    Diff {
        name: name.to_owned(),
        gz,
        member: None,
        listed: 0,
        max: 1 << 20,
        stricter,
        whole: true,
    }
}

/// The gzip of these tar blocks, in order.
fn diff_archive(blocks: &[&[u8]]) -> Vec<u8> {
    let mut all = Vec::new();
    for b in blocks {
        all.extend_from_slice(b);
    }
    gzip(&all)
}

/// Recompute the checksum of a header block whose bytes were patched
/// after it was written.
fn resign(block: &mut [u8]) {
    block[148..156].fill(b' ');
    let sum: u32 = block.iter().map(|b| *b as u32).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

/// Recompute the checksum of a header block as the signed sum: the
/// other sum a host's tar accepts, which matters only when bytes of
/// 0x80 or more stand in a field the walk does not read.
fn resign_signed(block: &mut [u8]) {
    block[148..156].fill(b' ');
    let sum = block.iter().map(|b| i32::from(*b as i8)).sum::<i32>() as u32;
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

/// The CRC-32 of the gzip trailer, the one a host's gzip child checks.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
        }
    }
    !crc
}

/// A bit writer for the hand-written streams of the gzip-layer cases:
/// the byte is filled from its low bit up, Huffman codes go out with
/// their most significant bit first, and numeric fields least-significant
/// bit first.
struct Bits {
    bytes: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn new() -> Bits {
        Bits {
            bytes: Vec::new(),
            acc: 0,
            n: 0,
        }
    }

    fn bit(&mut self, v: u32) {
        self.acc |= (v & 1) << self.n;
        self.n += 1;
        if self.n == 8 {
            self.bytes.push(self.acc as u8);
            self.acc = 0;
            self.n = 0;
        }
    }

    /// A field of `len` bits, least-significant bit first: the extra
    /// bits of a match's distance.
    fn field(&mut self, v: u32, len: u32) {
        for i in 0..len {
            self.bit((v >> i) & 1);
        }
    }

    /// A Huffman code, most significant bit first.
    fn code(&mut self, c: u32, len: u32) {
        for i in (0..len).rev() {
            self.bit((c >> i) & 1);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        while self.n > 0 {
            self.bit(0);
        }
        self.bytes
    }
}

/// A byte as a literal of the deflate fixed Huffman tree.
fn fixed_literal(b: &mut Bits, c: u8) {
    if c < 144 {
        b.code(0x30 + u32::from(c), 8);
    } else {
        b.code(0x190 + u32::from(c) - 144, 9);
    }
}

/// A raw fixed-Huffman deflate block over `body`: literals outside the
/// region, and `len / 258` matches of length 258 over the all-zero
/// region at `at`, each at distance `dist`. A `dist` of 32768 is the
/// back reference before the start when fewer than 32768 bytes precede
/// it: the bytes it names were never written, so a host's gzip refuses
/// the stream, and the walk must refuse it too. A `dist` of 1 is the
/// same block read by both readers, copying the zero before the region.
fn fixed_deflate(body: &[u8], at: usize, len: usize, dist: u32) -> Vec<u8> {
    assert!(len.is_multiple_of(258));
    assert!(body[at..at + len].iter().all(|b| *b == 0));
    let mut b = Bits::new();
    b.bit(1); // BFINAL
    b.bit(1);
    b.bit(0); // BTYPE 01: the fixed Huffman tree
    for &c in &body[..at] {
        fixed_literal(&mut b, c);
    }
    for _ in 0..len / 258 {
        b.code(0xC5, 8); // the length symbol 285: a match of 258 bytes
        if dist == 32768 {
            b.code(29, 5); // the distance symbol 29
            b.field(32768 - 28673, 13); // the extra bits: distance 32768
        } else {
            assert_eq!(dist, 1);
            b.code(0, 5); // the distance symbol 0: distance 1
        }
    }
    for &c in &body[at + len..] {
        fixed_literal(&mut b, c);
    }
    b.code(0, 7); // end of block
    b.finish()
}

/// A raw deflate block of literals alone: the plain member of the
/// hand-written streams.
fn literals_deflate(body: &[u8]) -> Vec<u8> {
    fixed_deflate(body, body.len(), 0, 1)
}

/// A gzip member over `body`: the ten-byte header under the given second
/// magic byte, the raw block, and the trailer of `body`'s CRC-32 and
/// length. A member is one `0x8b`; the old gzip magic is `0x9e`.
fn gz_member(body: &[u8], block: &[u8], magic1: u8) -> Vec<u8> {
    let mut gz = vec![0x1f, magic1, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03];
    gz.extend_from_slice(block);
    gz.extend_from_slice(&crc32(body).to_le_bytes());
    gz.extend_from_slice(&(body.len() as u32).to_le_bytes());
    gz
}

/// A .Z (compress, LZW) stream over `body`, as a host's gzip child reads
/// one: the magic `1f 9d`, no block mode, codes of nine bits numbering
/// from 256, and no clear or end-of-data code. The streams of the law
/// are zeros behind a short head, so the table stays far under 512
/// entries and the code width never moves.
fn compress_stream(body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x9d, 16];
    let mut bits = Bits::new();
    let mut table: std::collections::HashMap<Vec<u8>, u32> =
        (0..=255u8).map(|b| (vec![b], u32::from(b))).collect();
    let mut next = 256u32;
    let mut w: Vec<u8> = Vec::new();
    for &c in body {
        let mut wk = w.clone();
        wk.push(c);
        if table.contains_key(&wk) {
            w = wk;
            continue;
        }
        bits.field(table[&w], 9);
        assert!(next < 512, "the code width of these streams stays nine");
        table.insert(wk, next);
        next += 1;
        w = vec![c];
    }
    if !w.is_empty() {
        bits.field(table[&w], 9);
    }
    out.extend(bits.finish());
    out
}

/// A bit writer for the host-read formats that fill their bytes from
/// the top: every field goes out with its most significant bit first,
/// and the first bit of each group of eight stands at the top of its
/// byte. The pack and LZH members of the law are written this way.
struct Msb {
    bits: Vec<u8>,
}

impl Msb {
    fn new() -> Msb {
        Msb { bits: Vec::new() }
    }

    fn put(&mut self, v: u32, len: u32) {
        for i in (0..len).rev() {
            self.bits.push(((v >> i) & 1) as u8);
        }
    }

    /// The bits as bytes, zero-padded at the end.
    fn finish(self) -> Vec<u8> {
        let mut bits = self.bits;
        while !bits.len().is_multiple_of(8) {
            bits.push(0);
        }
        bits.chunks(8)
            .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b))
            .collect()
    }
}

/// A pack (freeze) member over `body`, as a host's gzip child reads one:
/// the magic `1f 1e`, the 4-byte big-endian length of the body, a
/// maximum code length of 7, six counts of strings of lengths 3 to 8
/// (all zero), the count of literals less one, 127 literals, and then
/// every body byte as its 7-bit literal code and the end-of-block code
/// past the last literal, most significant bit first. The shape the
/// host's gzip 1.14 reads byte for byte: the same stream with the
/// length field set to 7 answers `invalid compressed data--length
/// error`, so the reader really decodes this format.
fn pack_stream(body: &[u8]) -> Vec<u8> {
    let used: Vec<u8> = (0..=255u8).filter(|b| body.contains(b)).collect();
    assert!(
        used.len() <= 127,
        "the law's bodies hold at most 127 distinct bytes"
    );
    let lits: Vec<u8> = used
        .iter()
        .copied()
        .chain(
            (0..=255u8)
                .filter(|b| !used.contains(b))
                .take(127 - used.len()),
        )
        .collect();
    let mut idx = [0u32; 256];
    for (i, b) in lits.iter().enumerate() {
        idx[usize::from(*b)] = i as u32;
    }
    let mut out = vec![0x1f, 0x1e];
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.push(7); // the maximum code length
    out.extend_from_slice(&[0u8; 6]); // six counts of strings, lengths 3 to 8
    out.push(126); // 127 literals, less one
    out.extend_from_slice(&lits);
    let mut m = Msb::new();
    for &c in body {
        m.put(idx[usize::from(c)], 7);
    }
    m.put(127, 7); // the code past the last literal ends the block
    out.extend(m.finish());
    out
}

/// An LZH member over `body`, as a host's gzip child reads one under
/// gzip's own LZH magic `1f a0`: one block per run of equal bytes,
/// every field most significant bit first: a 16-bit block size, the
/// position table with no entries, the code length table with no
/// entries and the run's byte, and the paren table with no entries. A
/// 16-bit zero ends the stream.
fn lzh_stream(body: &[u8]) -> Vec<u8> {
    let mut m = Msb::new();
    let mut at = 0;
    while at < body.len() {
        let c = body[at];
        let mut len = 1usize;
        while at + len < body.len() && body[at + len] == c && len < 65535 {
            len += 1;
        }
        m.put(len as u32, 16); // the block size
        m.put(0, 5);
        m.put(0, 5); // the position table: no entries
        m.put(0, 9);
        m.put(u32::from(c), 9); // the code length table: no entries, the byte
        m.put(0, 4);
        m.put(0, 4); // the paren table: no entries
        at += len;
    }
    m.put(0, 16); // the end of the stream
    let mut out = vec![0x1f, 0xa0];
    out.extend(m.finish());
    out
}

/// The canonical code of every symbol of a Huffman table given by
/// (symbol, length) pairs: codes go out in symbol order within a
/// length, which is how both readers build the same table.
fn canon_codes(pairs: &[(u32, u32)]) -> Vec<(u32, u32, u32)> {
    let mut out = Vec::new();
    let mut code = 0u32;
    for len in 1..=15u32 {
        let mut of_len: Vec<u32> = pairs
            .iter()
            .filter(|(_, l)| *l == len)
            .map(|(s, _)| *s)
            .collect();
        of_len.sort_unstable();
        for sym in of_len {
            out.push((sym, code, len));
            code += 1;
        }
        code <<= 1;
    }
    out
}

/// The shapes of the dynamic deflate block of the code length laws:
/// see [`dyn_reps_deflate`] for what each one asks a host's gzip child
/// and the walk's decoder to answer.
enum DynForm {
    /// The code length sequence opens with repeat code 16, which has
    /// no previous length to repeat: the host's gzip child repeats 0
    /// and reads the block, the walk's decoder refuses it.
    Rep16First,
    /// The same lengths with three explicit zero symbols in place of
    /// the leading 16: the control both readers read.
    ZerosFirst,
    /// Repeat code 16 after only a run of repeat code 18: both readers
    /// repeat the last length, which the run left at 0.
    Rep16After18,
    /// Repeat code 16 after only a run of repeat code 17: both readers
    /// read it as the run of 18 is read.
    Rep16After17,
    /// A code length code of three symbols of two bits: incomplete,
    /// and both readers refuse it.
    ClIncomplete,
    /// A code length code of five symbols of two bits: over
    /// subscribed, and both readers refuse it.
    ClOverSub,
}

/// A raw deflate stream of a non-final dynamic block that decodes to
/// the end of block alone, followed by a final fixed-Huffman block of
/// `body`: the dynamic block carries the form under test, the fixed
/// block carries the tar bytes. The dynamic block holds 257 literal
/// lengths (all 0 but the end of block and length symbol 285, which
/// are 1) and 2 distance lengths of 1. The code length code holds the
/// symbols its sequence needs; the sequence fills the literal lengths
/// per the form, then spells the two 1s of each tree.
fn dyn_reps_deflate(body: &[u8], form: DynForm) -> Vec<u8> {
    let pairs: Vec<(u32, u32)> = match form {
        DynForm::Rep16First | DynForm::ZerosFirst | DynForm::Rep16After18 => {
            vec![(0, 2), (1, 2), (16, 2), (18, 2)]
        }
        DynForm::Rep16After17 => vec![(0, 1), (1, 2), (16, 3), (17, 4), (18, 4)],
        DynForm::ClIncomplete => vec![(0, 2), (1, 2), (18, 2)],
        DynForm::ClOverSub => vec![(0, 2), (1, 2), (15, 2), (16, 2), (18, 2)],
    };
    let cl = canon_codes(&pairs);
    let emit = |b: &mut Bits, sym: u32| {
        let (_, c, l) = cl.iter().find(|(s, _, _)| *s == sym).unwrap();
        b.code(*c, *l);
    };
    let mut b = Bits::new();
    b.bit(0); // BFINAL 0: the fixed block of the body follows
    b.bit(0);
    b.bit(1); // BTYPE 10: the dynamic tree
    b.field(0, 5); // HLIT: 257 literal lengths
    b.field(1, 5); // HDIST: 2 distance lengths
    b.field(15, 4); // HCLEN: all 19 code length slots
    let order = [
        16u32, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    for sym in order {
        let len = pairs.iter().find(|(s, _)| *s == sym).map_or(0, |(_, l)| *l);
        b.field(len, 3);
    }
    match form {
        DynForm::Rep16First => {
            emit(&mut b, 16);
            b.field(0, 2); // repeat the previous length, which none is
            emit(&mut b, 18);
            b.field(127, 7); // 138 zeros
            emit(&mut b, 18);
            b.field(103, 7); // 114 more: 3 + 138 + 114 = 255
        }
        DynForm::ZerosFirst | DynForm::ClIncomplete | DynForm::ClOverSub => {
            for _ in 0..3 {
                emit(&mut b, 0); // three explicit zero lengths
            }
            emit(&mut b, 18);
            b.field(127, 7);
            emit(&mut b, 18);
            b.field(103, 7); // 3 + 138 + 114 = 255
        }
        DynForm::Rep16After18 => {
            emit(&mut b, 18);
            b.field(0, 7); // 11 zeros
            emit(&mut b, 16);
            b.field(0, 2); // the repeat after the run alone
            emit(&mut b, 18);
            b.field(127, 7);
            emit(&mut b, 18);
            b.field(92, 7); // 11 + 3 + 138 + 103 = 255
        }
        DynForm::Rep16After17 => {
            emit(&mut b, 17);
            b.field(0, 3); // 3 zeros
            emit(&mut b, 16);
            b.field(0, 2); // the repeat after the run alone
            emit(&mut b, 18);
            b.field(127, 7);
            emit(&mut b, 18);
            b.field(100, 7); // 3 + 3 + 138 + 111 = 255
        }
    }
    emit(&mut b, 1); // the two literal lengths of 1: symbols 255 and 256
    emit(&mut b, 1);
    emit(&mut b, 1); // the two distance lengths of 1
    emit(&mut b, 1);
    b.code(1, 1); // the end of the dynamic block: symbol 256 of the pair
    b.bit(1); // BFINAL 1 of the block that carries the body
    b.bit(1);
    b.bit(0); // BTYPE 01: the fixed Huffman tree
    for &c in body {
        fixed_literal(&mut b, c);
    }
    b.code(0, 7); // end of block
    b.finish()
}

/// A zip file of one deflated member holding `body`: the local header,
/// the literal block, the central directory and its end record. A host's
/// gzip child reads the file and hands the tar bytes on; the walk reads
/// a gzip stream alone.
fn zip_one(body: &[u8]) -> Vec<u8> {
    let deflated = literals_deflate(body);
    let crc = crc32(body);
    let name = b"t";
    let mut local = Vec::new();
    local.extend_from_slice(b"PK\x03\x04");
    for v in [20u16, 0, 8, 0, 0] {
        local.extend_from_slice(&v.to_le_bytes()); // version, flags, method, time, date
    }
    local.extend_from_slice(&crc.to_le_bytes());
    local.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
    local.extend_from_slice(&(body.len() as u32).to_le_bytes());
    local.extend_from_slice(&(name.len() as u16).to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes()); // no extra field
    local.extend_from_slice(name);
    local.extend_from_slice(&deflated);
    let mut central = Vec::new();
    central.extend_from_slice(b"PK\x01\x02");
    for v in [20u16, 20, 0, 8, 0, 0] {
        central.extend_from_slice(&v.to_le_bytes());
    }
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
    central.extend_from_slice(&(body.len() as u32).to_le_bytes());
    for v in [(name.len() as u16), 0, 0, 0, 0] {
        central.extend_from_slice(&v.to_le_bytes()); // names, extra, comment, disk, attrs
    }
    central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
    central.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    central.extend_from_slice(name);
    let mut zip = local;
    let central_at = zip.len() as u32;
    zip.extend(central);
    let central_len = (zip.len() as u32) - central_at;
    zip.extend_from_slice(b"PK\x05\x06");
    for v in [0u16, 0, 1, 1] {
        zip.extend_from_slice(&v.to_le_bytes()); // disks and entries
    }
    zip.extend_from_slice(&central_len.to_le_bytes());
    zip.extend_from_slice(&central_at.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // no comment
    zip
}

/// The whole corpus: every archive the member laws of this file build,
/// the hidden-entry, truncation and bomb inputs those laws refuse, the
/// magic, type and size families read through both readers, and every
/// numeric field form the walk refuses, each with its name on
/// [`STRICTER`]. Large streams are made in a stream and never held
/// whole.
fn diff_cases() -> Vec<Diff> {
    let top = format!("tehas-{TAG}");
    let member = format!("{top}/{TEHAS_INSTALLER}");
    let good: &[u8] = b"#!/bin/sh\ngood\n";
    let mut cases: Vec<Diff> = Vec::new();

    // The shapes both readers take: the walk and a host's tar must
    // answer the member, its type, its size and the entries alike.
    cases.push(accept(
        "built-release",
        built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Regular, release_bytes(), ""),
        ]),
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "fixture-release",
        signed_tehas_release(TAG, &members()).0[0].1.clone(),
        release_bytes(),
        3,
    ));

    cases.push(accept(
        "hand-release",
        raw(&[(&top, b'5', b"", ""), (&member, b'0', release_bytes(), "")]),
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "other-members",
        built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Regular, release_bytes(), ""),
            (
                &format!("{top}/{TEHAS_FRONT_MEMBER}"),
                tar::EntryType::Regular,
                b"the front",
                "",
            ),
            (
                &format!("{top}/libexec/engine/engine.wasm"),
                tar::EntryType::Regular,
                b"the engine",
                "",
            ),
            (
                &format!("{top}/libexec/engine/engine.wasm.wit"),
                tar::EntryType::Regular,
                b"the interface",
                "",
            ),
        ]),
        release_bytes(),
        5,
    ));
    cases.push(accept(
        "gnu-magic",
        raw_shape(&[
            (&top, b'5', b"", "", GNU_MAGIC, b"1765000000 1765000000 0\0"),
            (
                &member,
                b'0',
                release_bytes(),
                "",
                GNU_MAGIC,
                b"1765000000 1765000000 0\0",
            ),
        ]),
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "ustar-magic",
        raw_shape(&[
            (&top, b'5', b"", "", POSIX_MAGIC, b""),
            (&member, b'0', release_bytes(), "", POSIX_MAGIC, b""),
        ]),
        release_bytes(),
        2,
    ));
    // The size field spellings the walk reads.
    for (name, field) in [
        ("size-nul", *b"00000000017\0"),
        ("size-space", *b"00000000017 "),
        ("size-lead-space", *b" 0000000017\0"),
    ] {
        cases.push(accept(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_raw_size(&member, b'0', field, good, ""),
                &[0u8; 1024],
            ]),
            good,
            2,
        ));
    }
    // The checksum field spellings the walk reads.
    for (name, field) in [
        (
            "chk-gnu",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f[..7].copy_from_slice(format!("{sum:06o}\0").as_bytes());
                f[7] = b' ';
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        (
            "chk-lead",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f.copy_from_slice(format!(" {sum:06o}\0").as_bytes());
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
    ] {
        cases.push(accept(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_chk(&member, b'0', 15, good, "", &field),
                &[0u8; 1024],
            ]),
            good,
            2,
        ));
    }
    // The numeric field spellings the walk reads.
    for (i, (at, field)) in [
        (100usize, &b"0000644\0"[..]),
        (100, b" 000644\0"),
        (108, b"0000000\0"),
        (108, b"      0\0"),
        (116, b"0000000\0"),
        (116, b" 0000000"),
        (136, b"00000000000\0"),
        (136, b" 0000000000\0"),
    ]
    .into_iter()
    .enumerate()
    {
        cases.push(accept(
            &format!("numeric-accepted-{i}"),
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_field(&member, b'0', at, field, 15, good, ""),
                &[0u8; 1024],
            ]),
            good,
            2,
        ));
    }
    // The ends of a stream both readers take: the record padding, the
    // lone zero block, the missing end block, a second gzip member.
    let std_blocks = || -> Vec<u8> {
        let mut all = Vec::new();
        all.extend(block(&top, b'5', b"", ""));
        all.extend(block(&member, b'0', release_bytes(), ""));
        all
    };
    cases.push(accept(
        "record-padding",
        {
            let mut all = std_blocks();
            all.extend(std::iter::repeat_n(0u8, 1024 + 8192));
            gzip(&all)
        },
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "no-end-blocks",
        gzip(&std_blocks()),
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "trunc-last-block",
        {
            let mut all = std_blocks();
            all.extend(std::iter::repeat_n(0u8, 512));
            gzip(&all)
        },
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "lone-zero-then-evil",
        {
            let mut all = std_blocks();
            all.extend(std::iter::repeat_n(0u8, 512));
            all.extend(block(&format!("{top}/evil"), b'2', b"", "/etc"));
            all.extend(block(&member, b'0', b"#!/bin/sh\nevil\n", ""));
            all.extend(std::iter::repeat_n(0u8, 1024));
            gzip(&all)
        },
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "multi-gz",
        {
            let mblock = block(&member, b'0', release_bytes(), "");
            let mut first = Vec::new();
            first.extend(block(&top, b'5', b"", ""));
            first.extend(&mblock[..512 + 497]);
            let mut second = Vec::new();
            second.extend(&mblock[512 + 497..]);
            second.extend(std::iter::repeat_n(0u8, 1024));
            let mut gz = gzip(&first);
            gz.extend(gzip(&second));
            gz
        },
        release_bytes(),
        2,
    ));
    cases.push(accept(
        "gz-after-end",
        {
            let mut all = std_blocks();
            all.extend(std::iter::repeat_n(0u8, 1024));
            let mut evil = Vec::new();
            evil.extend(block(&member, b'0', b"#!/bin/sh\nevil\n", ""));
            evil.extend(std::iter::repeat_n(0u8, 1024));
            let mut gz = gzip(&all);
            gz.extend(gzip(&evil));
            gz
        },
        release_bytes(),
        2,
    ));
    // The GNU extras and the odd names both readers take.
    cases.push(accept(
        "gnu-isextended",
        {
            let mut q = block_shape(&format!("{top}/q"), b'0', 1, b"q", "", GNU_MAGIC, b"");
            q[482] = 1;
            resign(&mut q[..512]);
            diff_archive(&[
                &block_shape(&top, b'5', 0, b"", "", GNU_MAGIC, b""),
                &block_shape(
                    &member,
                    b'0',
                    release_bytes().len() as u64,
                    release_bytes(),
                    "",
                    GNU_MAGIC,
                    b"",
                ),
                &q,
                &[0u8; 1024],
            ])
        },
        release_bytes(),
        3,
    ));
    cases.push(accept(
        "gnu-prefixbytes-under",
        raw_shape(&[
            (&top, b'5', b"", "", GNU_MAGIC, b""),
            (&member, b'0', release_bytes(), "", GNU_MAGIC, b""),
            (&format!("{top}/x"), b'0', b"x", "", GNU_MAGIC, b"zzz/"),
        ]),
        release_bytes(),
        3,
    ));
    cases.push(accept(
        "name-100",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (format!("{top}/{}", "a".repeat(87)).as_str(), b'0', b"x", ""),
        ]),
        release_bytes(),
        3,
    ));
    cases.push(accept(
        "name-newline",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (format!("{top}/n\na").as_str(), b'0', b"x", ""),
        ]),
        release_bytes(),
        3,
    ));
    // The entries limit, just under the 100,000 a release may hold. Both
    // readers read every entry: the walk counts them into the answer and
    // a host's tar lists them and reads them again for the member below.
    // This case unpacks the member alone rather than the whole archive:
    // the law's folder needs no 99,990 folders on the disk, which can
    // use up the file slots of a small temp folder
    // (tehas-app/tehas-industry#2876).
    cases.push(Diff {
        whole: false,
        ..accept(
            "many-99990",
            {
                use std::io::Write;
                let mut enc =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
                enc.write_all(&block(&top, b'5', b"", "")).unwrap();
                enc.write_all(&block(&member, b'0', release_bytes(), ""))
                    .unwrap();
                for i in 0..99_990 {
                    let path = format!("{top}/e{i:06}");
                    enc.write_all(&block(&path, b'5', b"", "")).unwrap();
                }
                enc.write_all(&[0u8; 1024]).unwrap();
                enc.finish().unwrap()
            },
            release_bytes(),
            99_992,
        )
    });

    // The refusals the walk shares with a host's tar: no stricter name is
    // needed where tar exits non zero.
    for (name, field) in [
        ("size-x-8digit", *b"00000000008\0"),
        ("size-x-trailbyte", *b"00000000017x"),
        (
            "size-x-b256-junk",
            [0x80u8, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_raw_size(&format!("{top}/x"), b'0', field, b"", ""),
                &[0u8; 1024],
            ]),
            "",
        ));
    }
    cases.push(refuse(
        "trunc-data-4096",
        diff_archive(&[
            &block(&top, b'5', b"", ""),
            &block(&member, b'0', release_bytes(), ""),
            &block_sized(&format!("{top}/a"), b'0', 4096, &vec![b'x'; 512], ""),
        ]),
        "",
    ));
    cases.push(refuse(
        "trunc-pad-600",
        {
            let full = block_sized(&format!("{top}/b"), b'0', 600, &vec![b'y'; 600], "");
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &full[..full.len() - 100],
            ])
        },
        "",
    ));
    cases.push(refuse(
        "member-cut-data",
        diff_archive(&[
            &block(&top, b'5', b"", ""),
            &block_sized(&member, b'0', 4096, good, ""),
        ]),
        "",
    ));
    cases.push(refuse(
        "member-cut-padding",
        {
            let full = block_sized(&member, b'0', 15, good, "");
            diff_archive(&[&block(&top, b'5', b"", ""), &full[..full.len() - 100]])
        },
        "",
    ));
    cases.push(refuse(
        "declared-2g-no-data",
        diff_archive(&[
            &block(&top, b'5', b"", ""),
            &block(&member, b'0', release_bytes(), ""),
            &block_sized(
                &format!("{top}/libexec/engine/big.wasm"),
                b'0',
                2_147_483_649,
                b"",
                "",
            ),
            &[0u8; 1024],
        ]),
        "",
    ));
    cases.push(refuse(
        "ck-sum-spoiled",
        {
            let mut inst = block(&member, b'0', release_bytes(), "");
            inst[150] ^= 0x01;
            diff_archive(&[&block(&top, b'5', b"", ""), &inst, &[0u8; 1024]])
        },
        "",
    ));
    let ck_hidden = {
        let evil = block(&member, b'0', b"#!/bin/sh\nevil\n", "");
        [
            evil[..512].to_vec(),
            evil[512..].to_vec(),
            block(&format!("{top}/evil"), b'2', b"", "/etc")[..512].to_vec(),
        ]
        .concat()
    };
    for (name, field) in [
        (
            "ck-junk-x",
            Box::new(|sum: u32| {
                let mut f = [0u8; 8];
                f[..6].copy_from_slice(format!("{sum:06o}").as_bytes());
                f[6] = b'X';
                f
            }) as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        (
            "ck-empty",
            Box::new(|_sum: u32| *b"        ") as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
        (
            "ck-non-octal-8",
            Box::new(|_sum: u32| *b"800644\0 ") as Box<dyn Fn(u32) -> [u8; 8]>,
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_chk(
                    &format!("{top}/a"),
                    b'0',
                    ck_hidden.len() as u64,
                    &ck_hidden,
                    "",
                    &field,
                ),
                &[0u8; 1024],
            ]),
            "",
        ));
    }
    // A correct checksum spelled in eight octal digits with no room
    // left for its terminator: a host's tar reads the number and lists
    // the entry as it lists a clean one, and the walk refuses the
    // count as more octal digits than the field leaves room for.
    {
        let field = Box::new(|sum: u32| {
            let mut f = [0u8; 8];
            f.copy_from_slice(format!("{sum:08o}").as_bytes());
            f
        }) as Box<dyn Fn(u32) -> [u8; 8]>;
        cases.push(refuse(
            "ck-8octal",
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_chk(&member, b'0', 15, good, "", &field),
                &[0u8; 1024],
            ]),
            "more octal digits than the field leaves room for",
        ));
    }
    {
        let mut g = gzip(&[std_blocks(), vec![0u8; 1024]].concat());
        let crc_at = g.len() - 8;
        g[crc_at] ^= 0x01;
        cases.push(refuse("gz-badcrc", g, ""));
    }
    {
        let mut g = gzip(&[std_blocks(), vec![0u8; 1024]].concat());
        g.extend_from_slice(b"trailing bytes that are no gzip member");
        cases.push(refuse("gz-trailing", g, ""));
    }
    // The streams cut inside a block, where a host's tar reads what it
    // can and exits 0 while the walk refuses.
    cases.push(refuse(
        "trunc-block",
        {
            let mut all = std_blocks();
            all.extend(std::iter::repeat_n(0u8, 300));
            gzip(&all)
        },
        "a tail cut inside a block",
    ));
    cases.push(refuse(
        "trunc-mid-header",
        {
            let half = block(&format!("{top}/e000001"), b'0', b"tail", "");
            let mut all = std_blocks();
            all.extend(&half[..300]);
            gzip(&all)
        },
        "a tail cut inside a block",
    ));

    // Zero bytes after the gzip stream: a host's gzip child skips
    // them, the walk reads the stream to its end and refuses.
    {
        let mut g = gzip(&[std_blocks(), vec![0u8; 1024]].concat());
        g.extend_from_slice(&[0u8; 64]);
        cases.push(refuse(
            "gz-trailing-zeros",
            g,
            "zero bytes after the gzip stream",
        ));
    }
    {
        let mut g = gzip(&[std_blocks(), vec![0u8; 1024]].concat());
        g.extend_from_slice(&[0u8; 1]);
        cases.push(refuse(
            "gz-trailing-zeros-1",
            g,
            "zero bytes after the gzip stream",
        ));
    }
    // More trailing bytes than the walk drains: the padding allowance
    // plus one, made in 64 KiB chunks and never held whole.
    cases.push(refuse(
        "trailing-over-cap",
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&block(&top, b'5', b"", "")).unwrap();
            enc.write_all(&block(&member, b'0', release_bytes(), ""))
                .unwrap();
            enc.write_all(&[0u8; 1024]).unwrap();
            let chunk = vec![0u8; 1 << 16];
            for _ in 0..16 {
                enc.write_all(&chunk).unwrap();
            }
            enc.write_all(&chunk[..1]).unwrap();
            enc.finish().unwrap()
        },
        "more trailing bytes than the walk drains past the end blocks",
    ));

    // The gzip layer: a back reference before the start, which both
    // readers refuse, and the member shapes a host's gzip child reads
    // while the walk reads a gzip stream alone. The body is the standard
    // blocks and the two blocks that end the archive; the member's data
    // ends at 1049, so every byte from there on is a zero for the
    // matches and the trailing blocks.
    {
        let mut body = std_blocks();
        body.extend(std::iter::repeat_n(0u8, 1024));
        // The back reference before the start: three matches of 258 at
        // distance 32768, before 32768 bytes exist. A host's gzip
        // refuses it and the walk must refuse it too; the distance-1
        // control of the same block is read by both.
        cases.push(refuse(
            "deflate-far-back",
            gz_member(&body, &fixed_deflate(&body, 1049, 3 * 258, 32768), 0x8b),
            "",
        ));
        cases.push(accept(
            "deflate-dist1",
            gz_member(&body, &fixed_deflate(&body, 1050, 3 * 258, 1), 0x8b),
            release_bytes(),
            2,
        ));
        // The same back reference in a later member of the stream: the
        // first member carries the headers and the member's bytes, the
        // second codes the rest with a far reference of its own.
        cases.push(refuse(
            "deflate-far-back-tail",
            [
                gz_member(&body[..1049], &literals_deflate(&body[..1049]), 0x8b),
                gz_member(
                    &body[1049..],
                    &fixed_deflate(&body[1049..], 0, 3 * 258, 32768),
                    0x8b,
                ),
            ]
            .concat(),
            "",
        ));
        // The old gzip magic, as the whole file and as a later member:
        // a host's gzip child reads both, the walk reads 1f 8b alone.
        cases.push(refuse(
            "gz-old-magic",
            gz_member(&body, &literals_deflate(&body), 0x9e),
            "a gzip member under the old gzip magic 1f 9e",
        ));
        cases.push(refuse(
            "gz-then-old-magic",
            [
                gz_member(&body[..1024], &literals_deflate(&body[..1024]), 0x8b),
                gz_member(&body[1024..], &literals_deflate(&body[1024..]), 0x9e),
            ]
            .concat(),
            "a gzip member under the old gzip magic 1f 9e",
        ));
        // A zip file of one deflated member: a host's gzip child reads
        // the file, the walk reads a gzip stream alone.
        cases.push(refuse(
            "zip-one-member",
            zip_one(&body),
            "a zip file where a gzip stream is read",
        ));
        // A .Z (compress, LZW) stream, whole and after a gzip member:
        // the host's child reads the LZW stream, the walk reads gzip
        // members alone.
        cases.push(refuse(
            "lzw-tail",
            [
                gz_member(&body[..1024], &literals_deflate(&body[..1024]), 0x8b),
                compress_stream(&body[1024..]),
            ]
            .concat(),
            "a compress (LZW) stream where a gzip stream is read",
        ));
        cases.push(refuse(
            "lzw-whole",
            compress_stream(&body),
            "a compress (LZW) stream where a gzip stream is read",
        ));
        // A pack (freeze) member, whole and after a gzip member: the
        // host's child reads the pack member, the walk reads gzip
        // members alone.
        cases.push(refuse(
            "pack-whole",
            pack_stream(&body),
            "a pack member where a gzip stream is read",
        ));
        cases.push(refuse(
            "pack-tail",
            [
                gz_member(&body[..1024], &literals_deflate(&body[..1024]), 0x8b),
                pack_stream(&body[1024..]),
            ]
            .concat(),
            "a pack member where a gzip stream is read",
        ));
        // An LZH member under gzip's own LZH magic 1f a0, whole and
        // after a gzip member: the host's child reads the LZH stream,
        // the walk reads gzip members alone.
        cases.push(refuse(
            "lzh-whole",
            lzh_stream(&body),
            "an LZH member under the magic 1f a0",
        ));
        cases.push(refuse(
            "lzh-tail",
            [
                gz_member(&body[..1024], &literals_deflate(&body[..1024]), 0x8b),
                lzh_stream(&body[1024..]),
            ]
            .concat(),
            "an LZH member under the magic 1f a0",
        ));
        // The dynamic deflate block whose code length sequence opens
        // with repeat code 16 while no length precedes it: the host's
        // gzip child reads the repeat as a repeat of 0, the walk's
        // decoder refuses the block. The control with the same lengths
        // spelled with explicit zeros is read by both, and so are the
        // 16 after a run of 17 or 18: the run leaves a last length of
        // 0 for it to repeat. An over subscribed or incomplete code
        // length code is refused by both.
        cases.push(refuse(
            "dyn-rep16-first",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::Rep16First), 0x8b),
            "a dynamic deflate block whose code length sequence opens with repeat code 16",
        ));
        cases.push(accept(
            "dyn-zeros-first",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::ZerosFirst), 0x8b),
            release_bytes(),
            2,
        ));
        cases.push(accept(
            "dyn-rep16-after-18",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::Rep16After18), 0x8b),
            release_bytes(),
            2,
        ));
        cases.push(accept(
            "dyn-rep16-after-17",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::Rep16After17), 0x8b),
            release_bytes(),
            2,
        ));
        cases.push(refuse(
            "dyn-cl-incomplete",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::ClIncomplete), 0x8b),
            "",
        ));
        cases.push(refuse(
            "dyn-cl-oversub",
            gz_member(&body, &dyn_reps_deflate(&body, DynForm::ClOverSub), 0x8b),
            "",
        ));
    }

    // The refusals stricter than a host's tar: each names its form on
    // STRICTER.
    cases.push(refuse(
        "outside",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            ("extra/thing", b'0', b"x", ""),
        ]),
        "an entry outside the tag folder",
    ));
    for (name, bad) in [
        ("path-dotdot", format!("{top}/../{TEHAS_INSTALLER}")),
        ("path-abs", format!("/abs/{TEHAS_INSTALLER}")),
        ("path-dslash", format!("{top}//host/release/install")),
        ("path-dotslash", format!("{top}/./host/release/install")),
    ] {
        cases.push(refuse(
            name,
            raw(&[
                (&top, b'5', b"", ""),
                (&member, b'0', release_bytes(), ""),
                (bad.as_str(), b'0', b"x", ""),
            ]),
            "a path that is not plain under the tag folder",
        ));
    }
    for name in ["link-member-symlink", "link-member-hardlink"] {
        let kind = if name.ends_with("symlink") {
            tar::EntryType::Symlink
        } else {
            tar::EntryType::Link
        };
        cases.push(refuse(
            name,
            built(&[
                (&top, tar::EntryType::Directory, b"", ""),
                (&member, tar::EntryType::Regular, release_bytes(), ""),
                (member.as_str(), kind, b"", "install"),
            ]),
            "a link, which no release carries",
        ));
    }
    for name in ["link-other-symlink", "link-other-hardlink"] {
        let kind = if name.ends_with("symlink") {
            tar::EntryType::Symlink
        } else {
            tar::EntryType::Link
        };
        cases.push(refuse(
            name,
            built(&[
                (&top, tar::EntryType::Directory, b"", ""),
                (&member, tar::EntryType::Regular, release_bytes(), ""),
                (
                    format!("{top}/libexec/front/other").as_str(),
                    kind,
                    b"",
                    "install",
                ),
            ]),
            "a link, which no release carries",
        ));
    }
    cases.push(refuse(
        "missing-member",
        built(&[(
            &format!("{top}/libexec/engine/engine.wasm"),
            tar::EntryType::Regular,
            b"the engine",
            "",
        )]),
        "a release holding no installer",
    ));
    cases.push(refuse(
        "dup-twice",
        built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Regular, release_bytes(), ""),
            (
                &member,
                tar::EntryType::Regular,
                b"#!/bin/sh\necho another\n",
                "",
            ),
        ]),
        "the same path twice",
    ));
    cases.push(refuse(
        "dup-trailing-slash",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (&format!("{member}/"), b'5', b"", ""),
        ]),
        "the same path twice",
    ));
    cases.push(refuse(
        "dir-at-member",
        built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Directory, b"", ""),
        ]),
        "a directory where the installer must be",
    ));
    cases.push(refuse(
        "dir-size",
        {
            let hidden = [
                block(&member, b'0', b"#!/bin/sh\nevil\n", "")[..512].to_vec(),
                block(&format!("{top}/evil"), b'2', b"", "/etc")[..512].to_vec(),
            ]
            .concat();
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_sized(&format!("{top}/d"), b'5', 1024, &hidden, ""),
                &[0u8; 1024],
            ])
        },
        "a directory declaring data",
    ));
    cases.push(refuse(
        "dirsize-b",
        {
            let hidden = block(&member, b'0', b"#!/bin/sh\nevil\n", "")[..512].to_vec();
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_sized(&format!("{top}/zz"), b'5', 512, &hidden, ""),
                &[0u8; 1024],
            ])
        },
        "a directory declaring data",
    ));
    cases.push(refuse(
        "dir-host-release-1024",
        {
            let hidden = [
                block(&format!("{top}/evil"), b'2', b"", "/etc")[..512].to_vec(),
                block(&member, b'0', b"#!/bin/sh\nevil\n", "")[..512].to_vec(),
            ]
            .concat();
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&format!("{top}/host/"), b'5', b"", ""),
                &block_sized(&format!("{top}/host/release/"), b'5', 1024, &hidden, ""),
                &block(&member, b'0', release_bytes(), ""),
                &[0u8; 1024],
            ])
        },
        "a directory declaring data",
    ));
    for (name, field, stricter) in [
        (
            "size-x-plus",
            *b"+0         \0",
            "a size in the base 64 form a tar no longer writes",
        ),
        (
            "size-x-empty",
            [0u8; 12],
            "an all NUL field where a number is required",
        ),
        ("size-x-12digits", *b"000000000017", "a 12 digit size field"),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_raw_size(&format!("{top}/x"), b'0', field, b"", ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    for (name, field, stricter) in [
        ("size-tab", *b"\t0000000017\0", "a tab in a numeric field"),
        (
            "size-12digit-all7",
            *b"777777777777",
            "a 12 digit size field",
        ),
        (
            "size-b256-small",
            [0x80u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0f],
            "a base 256 size",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_raw_size(&member, b'0', field, good, ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    cases.push(refuse(
        "plus-size-hidden",
        diff_archive(&[
            &block(&top, b'5', b"", ""),
            &block_raw_size(&format!("{top}/pad"), b'0', *b"+0         \0", b"", ""),
            &block_sized(
                &format!("{top}/a"),
                b'0',
                512,
                &block(&format!("{top}/evil"), b'2', b"", "/etc")[..512],
                "",
            ),
            &block(&member, b'0', release_bytes(), ""),
            &[0u8; 1024],
        ]),
        "a size in the base 64 form a tar no longer writes",
    ));
    for (name, at, field, stricter) in [
        ("mode-8digit-third", 100, &b"0000648\0"[..], ""),
        ("uid-letter", 108, b"0000x00\0", ""),
        (
            "mtime-sign",
            136,
            b"+000000000\0",
            "a sign in a numeric field",
        ),
        ("gid-tab", 116, b"\t000000\0", "a tab in a numeric field"),
        (
            "mode-allnul",
            100,
            b"\0\0\0\0\0\0\0\0" as &[u8],
            "an all NUL field where a number is required",
        ),
        (
            "uid-allnul",
            108,
            b"\0\0\0\0\0\0\0\0" as &[u8],
            "an all NUL field where a number is required",
        ),
        (
            "mode-8digits",
            100,
            b"00000644" as &[u8],
            "more octal digits than the field leaves room for",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &block_field(&format!("{top}/x"), b'0', at, field, 0, b"", ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    // More numeric field forms a host's tar reads exactly as it reads
    // a clean archive, which the walk refuses on sight as forms no tar
    // writes for a release: a leading NUL, bytes after the terminator
    // of the digits, another leading whitespace byte, and base 256
    // outside the size field. One spoiled member field per case.
    for (name, at, field, stricter) in [
        (
            "mode-leadnul",
            100usize,
            &[0u8, b'0', b'0', b'0', b'6', b'4', b'4', 0][..],
            "a leading NUL before the digits of a numeric field",
        ),
        (
            "uid-leadnul",
            108,
            &[0u8, b'0', b'0', b'0', b'0', b'0', b'0', 0][..],
            "a leading NUL before the digits of a numeric field",
        ),
        (
            "gid-leadnul",
            116,
            &[0u8, b'0', b'0', b'0', b'0', b'0', b'0', 0][..],
            "a leading NUL before the digits of a numeric field",
        ),
        (
            "mtime-leadnul",
            136,
            &[
                0u8, b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', 0,
            ][..],
            "a leading NUL before the digits of a numeric field",
        ),
        (
            "size-leadnul",
            124,
            &[
                0u8, b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'1', b'7',
            ][..],
            "a leading NUL before the digits of a numeric field",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_field(&member, b'0', at, field, 15, good, ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    {
        let field = Box::new(|sum: u32| {
            let mut f = [0u8; 8];
            f[1..7].copy_from_slice(format!("{sum:06o}").as_bytes());
            f
        }) as Box<dyn Fn(u32) -> [u8; 8]>;
        cases.push(refuse(
            "ck-leadnul",
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_chk(&member, b'0', 15, good, "", &field),
                &[0u8; 1024],
            ]),
            "a leading NUL before the digits of a numeric field",
        ));
    }
    for (name, at, field, stricter) in [
        (
            "mode-nul-then-junk",
            100usize,
            &[b'0', b'0', b'0', b'6', b'4', b'4', 0, b'X'][..],
            "bytes after the terminator of a numeric field",
        ),
        (
            "mode-space-then-junk",
            100,
            b"000644 X",
            "bytes after the terminator of a numeric field",
        ),
        (
            "mtime-space-then-junk",
            136,
            b"0000000000 X",
            "bytes after the terminator of a numeric field",
        ),
        (
            "size-nul-then-junk",
            124,
            &[
                b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'1', b'7', 0, b'X',
            ][..],
            "bytes after the terminator of a numeric field",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_field(&member, b'0', at, field, 15, good, ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    {
        let field = Box::new(|sum: u32| {
            let mut f = [0u8; 8];
            f[..6].copy_from_slice(format!("{sum:06o}").as_bytes());
            f[7] = b'X';
            f
        }) as Box<dyn Fn(u32) -> [u8; 8]>;
        cases.push(refuse(
            "ck-nul-then-junk",
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_chk(&member, b'0', 15, good, "", &field),
                &[0u8; 1024],
            ]),
            "bytes after the terminator of a numeric field",
        ));
    }
    for (name, at, field, stricter) in [
        (
            "mode-lead-newline",
            100usize,
            &[b'\n', b'0', b'0', b'0', b'6', b'4', b'4', 0][..],
            "a leading newline, vertical tab, form feed or carriage return in a numeric field",
        ),
        (
            "uid-lead-vt",
            108,
            &[b'\x0b', b'0', b'0', b'0', b'0', b'0', b'0', 0][..],
            "a leading newline, vertical tab, form feed or carriage return in a numeric field",
        ),
        (
            "gid-lead-ff",
            116,
            &[b'\x0c', b'0', b'0', b'0', b'0', b'0', b'0', 0][..],
            "a leading newline, vertical tab, form feed or carriage return in a numeric field",
        ),
        (
            "size-lead-cr",
            124,
            &[
                b'\r', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'0', b'1', b'7', 0,
            ][..],
            "a leading newline, vertical tab, form feed or carriage return in a numeric field",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_field(&member, b'0', at, field, 15, good, ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    for (name, at, field, stricter) in [
        (
            "mode-b256",
            100usize,
            &[0x80u8, 0, 0, 0, 0, 0, 1, 0xa4][..],
            "a base 256 mode, uid, gid or mtime field",
        ),
        (
            "uid-b256",
            108,
            &[0x80u8, 0, 0, 0, 0, 0, 0, 0][..],
            "a base 256 mode, uid, gid or mtime field",
        ),
        (
            "gid-b256",
            116,
            &[0x80u8, 0, 0, 0, 0, 0, 0, 0][..],
            "a base 256 mode, uid, gid or mtime field",
        ),
        (
            "mtime-b256",
            136,
            &[0x80u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1][..],
            "a base 256 mode, uid, gid or mtime field",
        ),
        (
            "mtime-b256-neg",
            136,
            &[0xffu8; 12][..],
            "a base 256 mode, uid, gid or mtime field",
        ),
    ] {
        cases.push(refuse(
            name,
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block_field(&member, b'0', at, field, 15, good, ""),
                &[0u8; 1024],
            ]),
            stricter,
        ));
    }
    // A checksum holding the signed sum, with bytes of 0x80 or more in
    // a field the walk does not read: a host's tar accepts either sum,
    // the walk computes its own.
    for (name, at, bytes) in [
        ("ck-signed-uname", 265usize, [0xffu8, 0xfe]),
        ("ck-signed-gname", 297, [0x80, 0xff]),
    ] {
        let mut m = block(&member, b'0', release_bytes(), "");
        m[at..at + 2].copy_from_slice(&bytes);
        resign_signed(&mut m[..512]);
        cases.push(refuse(
            name,
            diff_archive(&[&block(&top, b'5', b"", ""), &m, &[0u8; 1024]]),
            "a checksum holding the signed sum",
        ));
    }

    // The extension headers and the types.
    let pax = pax_record("path", &format!("{top}/other"));
    cases.push(refuse(
        "pax-path",
        raw(&[
            (&top, b'5', b"", ""),
            (&format!("{top}/PaxHeader"), b'x', pax.as_bytes(), ""),
            ("././@LongLink", b'L', format!("{member}\0").as_bytes(), ""),
            (&format!("{top}/short"), b'0', b"#!/bin/sh\nevil\n", ""),
        ]),
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "pax-sparse-name",
        raw(&[
            (&top, b'5', b"", ""),
            (
                &format!("{top}/PaxHeader"),
                b'x',
                pax_record("GNU.sparse.name", &format!("{top}x/a")).as_bytes(),
                "",
            ),
            (&member, b'0', b"#!/bin/sh\nevil\n", ""),
        ]),
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "pax-two-size",
        {
            let mut pax = pax_record("size", "15");
            pax.push_str(&pax_record("size", "600"));
            raw(&[
                (&top, b'5', b"", ""),
                (&format!("{top}/PaxHeader"), b'x', pax.as_bytes(), ""),
                (&member, b'0', b"#!/bin/sh\n", ""),
                (&format!("{top}/tail"), b'0', b"tail", ""),
            ])
        },
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "long-name",
        raw(&[
            (&top, b'5', b"", ""),
            ("././@LongLink", b'L', format!("{member}\0").as_bytes(), ""),
            (&member, b'0', b"#!/bin/sh\nevil\n", ""),
        ]),
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "gnu-long-link",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (&format!("{top}/extra"), b'K', b"install\0", ""),
            (&format!("{top}/tail"), b'0', b"tail", ""),
        ]),
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "x-bomb",
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&block_sized(
                &format!("{top}/PaxHeader"),
                b'x',
                9 << 28,
                b"",
                "",
            ))
            .unwrap();
            let chunk = vec![0u8; 1 << 16];
            for _ in 0..32 {
                enc.write_all(&chunk).unwrap();
            }
            enc.write_all(&block(&top, b'5', b"", "")).unwrap();
            enc.write_all(&block(&member, b'0', release_bytes(), ""))
                .unwrap();
            enc.write_all(&[0u8; 1024]).unwrap();
            enc.finish().unwrap()
        },
        "a PAX or GNU extension header",
    ));
    cases.push(refuse(
        "l-bomb",
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&block_sized("././@LongLink", b'L', 64 << 20, b"", ""))
                .unwrap();
            let chunk = vec![b'a'; 1 << 16];
            for _ in 0..1024 {
                enc.write_all(&chunk).unwrap();
            }
            enc.write_all(b"\0").unwrap();
            enc.write_all(&block(&format!("{top}/short"), b'0', b"hi", ""))
                .unwrap();
            enc.write_all(&[0u8; 1024]).unwrap();
            enc.finish().unwrap()
        },
        "a PAX or GNU extension header",
    ));
    for &kind in b"xgLKS123467DMVN" {
        cases.push(refuse(
            &format!("type-{}", char::from(kind)),
            raw(&[
                (&top, b'5', b"", ""),
                (&member, b'0', release_bytes(), ""),
                (&format!("{top}/extra"), kind, b"", "install"),
                (&format!("{top}/tail"), b'0', b"tail", ""),
            ]),
            "a type other than a regular file and a directory",
        ));
    }
    cases.push(refuse(
        "nul-type-member",
        raw(&[
            (&top, b'5', b"", ""),
            (member.as_str(), 0, release_bytes(), ""),
        ]),
        "the old format's NUL type byte",
    ));
    cases.push(refuse(
        "nul-type-before",
        raw(&[
            (&top, b'5', b"", ""),
            (format!("{top}/extra").as_str(), 0, release_bytes(), ""),
        ]),
        "the old format's NUL type byte",
    ));
    cases.push(refuse(
        "member-slash",
        raw(&[
            (&top, b'5', b"", ""),
            (
                &format!("{top}/{TEHAS_INSTALLER}/"),
                b'0',
                b"#!/bin/sh\nevil\n",
                "",
            ),
        ]),
        "a regular file whose name ends in /",
    ));
    for (name, prefix) in [
        ("prefix-tehasx", b"tehas-v9.9.9x".as_slice()),
        ("prefix-opt", b"opt".as_slice()),
    ] {
        cases.push(refuse(
            name,
            raw_shape(&[
                (&top, b'5', b"", "", POSIX_MAGIC, b""),
                (&member, b'0', b"#!/bin/sh\nevil\n", "", POSIX_MAGIC, prefix),
            ]),
            "a non-empty prefix field",
        ));
    }
    cases.push(refuse(
        "posix-prefix-hidden",
        {
            let mut m = block(&member, b'0', b"#!/bin/sh\nevil\n", "");
            m[345..349].copy_from_slice(b"opt/");
            resign(&mut m[..512]);
            diff_archive(&[&block(&top, b'5', b"", ""), &m, &[0u8; 1024]])
        },
        "a non-empty prefix field",
    ));
    let bad_version: [u8; 8] = [b'u', b's', b't', b'a', b'r', 0, b'0', b'1'];
    let no_magic: [u8; 8] = *b"notaform";
    let wrong_magic: [u8; 8] = [b'u', b's', b't', b'a', b'X', 0, b'0', b'0'];
    let one_space: [u8; 8] = [b'u', b's', b't', b'a', b'r', b' ', 0, 0];
    for (name, magic) in [
        ("magic-version-01", bad_version),
        ("magic-v7", [0u8; 8]),
        ("magic-ustaX", wrong_magic),
        ("magic-notaform", no_magic),
        ("magic-gnu-one-space", one_space),
    ] {
        cases.push(refuse(
            name,
            raw_shape(&[
                (&top, b'5', b"", "", POSIX_MAGIC, b""),
                (&member, b'0', release_bytes(), "", magic, b""),
            ]),
            "a magic or version the walk does not read",
        ));
    }
    cases.push(refuse(
        "two-names",
        raw(&[
            (&top, b'5', b"", ""),
            (
                &format!("{top}/install\0host/release/install"),
                b'0',
                b"#!/bin/sh\nevil\n",
                "",
            ),
        ]),
        "a second name behind the NUL of the name field",
    ));
    cases.push(refuse(
        "nonutf8",
        {
            let mut b = [0u8; 512];
            b[..18].copy_from_slice(b"tehas-v9.9.9/n\xffame");
            b[100..107].copy_from_slice(b"000644\0");
            b[108..116].copy_from_slice(b"0000000\0");
            b[116..124].copy_from_slice(b"0000000\0");
            b[124..135].copy_from_slice(b"00000000000");
            b[136..147].copy_from_slice(b"00000000000");
            b[156] = b'0';
            b[257..262].copy_from_slice(b"ustar");
            b[263..265].copy_from_slice(b"00");
            resign(&mut b);
            diff_archive(&[
                &block(&top, b'5', b"", ""),
                &block(&member, b'0', release_bytes(), ""),
                &b,
                &[0u8; 1024],
            ])
        },
        "a name that is not UTF-8",
    ));
    cases.push(refuse(
        "parent-file-before",
        raw(&[
            (&top, b'5', b"", ""),
            (&format!("{top}/host"), b'0', b"#!/bin/sh\nevil\n", ""),
            (&format!("{top}/host/release/"), b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
        ]),
        "a regular file where a directory must be",
    ));
    cases.push(refuse(
        "file-under-read-entries",
        raw(&[
            (&top, b'5', b"", ""),
            (&member, b'0', release_bytes(), ""),
            (&format!("{top}/host"), b'0', b"#!/bin/sh\nevil\n", ""),
        ]),
        "a regular file where a directory must be",
    ));
    cases.push(refuse(
        "top-file",
        raw(&[
            (&top, b'0', b"#!/bin/sh\nevil\n", ""),
            (&member, b'0', release_bytes(), ""),
        ]),
        "a regular file where a directory must be",
    ));
    cases.push(Diff {
        name: "member-over-limit".to_owned(),
        gz: built(&[
            (&top, tar::EntryType::Directory, b"", ""),
            (&member, tar::EntryType::Regular, release_bytes(), ""),
        ]),
        member: None,
        listed: 0,
        max: 4,
        stricter: "the member over the bytes the caller allows",
        whole: true,
    });
    cases.push(refuse(
        "many-100001",
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&block(&top, b'5', b"", "")).unwrap();
            for i in 0..100_000 {
                let path = format!("{top}/e{i:06}");
                enc.write_all(&block(&path, b'5', b"", "")).unwrap();
            }
            enc.write_all(&[0u8; 1024]).unwrap();
            enc.finish().unwrap()
        },
        "more entries than a release may hold",
    ));
    cases
}

/// List `path` with a host's tar: its exit code and its listing lines.
fn gnu_tar_list(path: &Path) -> (i32, Vec<String>) {
    let out = std::process::Command::new("tar")
        .arg("-tvzf")
        .arg(path)
        .arg("--quoting-style=escape")
        .output()
        .unwrap_or_else(|e| panic!("the differential law cannot run tar: {e}"));
    let lines = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    (out.status.code().unwrap_or(-1), lines)
}

/// Open `dir` and its folders for reading: the laws write folder headers
/// of mode 644, and a host's tar unpacks them without the search bit.
fn make_readable(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
            make_readable(&entry.path());
        }
    }
}

/// How many entries stand under `dir`, folders and files alike.
fn count_entries(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                1 + count_entries(&entry.path())
            } else {
                1
            }
        })
        .sum()
}

/// The differential law: every case of [`diff_cases`] through the walk
/// and through GNU tar 1.35 alike. The law fails when a host's tar
/// refuses an archive the walk accepts, and when both read the archive
/// and differ in the member's name, type, size or bytes, or in the
/// number of entries listed. An accepted case's member is unpacked with
/// a host's tar and read back whole; a case at the entries limit
/// unpacks the member alone, so the disk holds no limit of folders
/// while tar reads every entry all the same ([`Diff::whole`]). A walk
/// refusal passes only on a name of [`STRICTER`], and every name of
/// that list must be shown by a case a host's tar read, so the list
/// stays short and true.
#[test]
fn the_differential_law_runs_every_case_through_gnu_tar_and_the_walk() {
    let line = gnu_tar_version_line();
    assert_eq!(
        line, GNU_TAR_VERSION,
        "the differential law runs against {GNU_TAR_VERSION} alone; the first line of tar --version as found is {line:?}"
    );
    println!("differential law: found {line}");
    let cases = diff_cases();
    println!(
        "differential law: {} cases through both readers",
        cases.len()
    );
    let member = format!("tehas-{TAG}/{TEHAS_INSTALLER}");
    let dir = testing::TestDir::new("industry-provision-tar-differential");
    let mut shown: Vec<&str> = Vec::new();
    for c in cases {
        let path = dir.join(format!("{}.tar.gz", c.name));
        std::fs::write(&path, &c.gz).unwrap();
        let walked = tehas_member(
            std::io::Cursor::new(c.gz.clone()),
            TAG,
            TEHAS_INSTALLER,
            c.max,
        );
        let (rc, listed) = gnu_tar_list(&path);
        match c.member {
            Some(want) => {
                let got = walked.unwrap_or_else(|e| {
                    panic!(
                        "{}: a host's tar read this archive and the walk refused it: {e}",
                        c.name
                    )
                });
                assert_eq!(got, want, "{}: the walk's member bytes", c.name);
                assert_eq!(
                    rc, 0,
                    "{}: the walk accepted and a host's tar refused it (rc {rc})",
                    c.name
                );
                assert_eq!(
                    listed.len(),
                    c.listed,
                    "{}: a host's tar listed {} lines and the law says {}; the first few: {:?}",
                    c.name,
                    listed.len(),
                    c.listed,
                    &listed[..listed.len().min(8)]
                );
                let line = listed
                    .iter()
                    .find(|l| l.ends_with(&format!(" {member}")))
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: a host's tar listed no regular line for the member {member}: {:?}",
                            c.name,
                            &listed[..listed.len().min(8)]
                        )
                    });
                let mut words = line.split_whitespace();
                let mode = words.next().unwrap_or("");
                assert!(
                    mode.starts_with('-'),
                    "{}: a host's tar lists the member as {mode:?}, not a regular file: {line}",
                    c.name
                );
                let _owner = words.next();
                let size = words.next().unwrap_or("");
                assert_eq!(
                    size,
                    want.len().to_string(),
                    "{}: a host's tar gives the member the size {size:?} and the walk read {}",
                    c.name,
                    want.len()
                );
                let into = dir.join(format!("unpack-{}", c.name));
                std::fs::create_dir_all(&into).unwrap();
                let mut unpack = std::process::Command::new("tar");
                unpack.arg("-xzf").arg(&path).arg("-C").arg(&into);
                if !c.whole {
                    // The case at the entries limit unpacks the member
                    // alone. A host's tar still reads every entry to
                    // find it, so both readers are compared all the
                    // same, and the disk need not hold the limit's
                    // 99,990 folders (tehas-app/tehas-industry#2876).
                    unpack.arg(&member);
                }
                let rc = unpack
                    .output()
                    .unwrap_or_else(|e| panic!("the differential law cannot run tar: {e}"))
                    .status
                    .code()
                    .unwrap_or(-1);
                make_readable(&into);
                assert_eq!(
                    rc, 0,
                    "{}: a host's tar listed the archive and refused to unpack it (rc {rc})",
                    c.name
                );
                if !c.whole {
                    // The law's own pin: a case that unpacks the member
                    // alone leaves the member and its folders under the
                    // folder, not the archive's entries.
                    let under = count_entries(&into);
                    assert!(
                        under <= 4,
                        "{}: the law unpacks the member alone and found {under} entries \
                         under {}: a host's tar wrote the whole archive",
                        c.name,
                        into.display()
                    );
                }
                let unpacked = std::fs::read(into.join(&member))
                    .unwrap_or_else(|e| panic!("{}: no member {member}: {e}", c.name));
                assert_eq!(
                    unpacked, want,
                    "{}: the bytes a host's tar wrote for the member differ from the walk's",
                    c.name
                );
            }
            None => {
                let e = walked.err().unwrap_or_else(|| {
                    panic!(
                        "{}: the walk accepted an archive the law says it must refuse",
                        c.name
                    )
                });
                if rc == 0 {
                    let (name, _) = STRICTER.iter().find(|(n, _)| *n == c.stricter).unwrap_or_else(|| {
                        panic!(
                            "{}: the walk refused where a host's tar read the archive, and the form {:?} is not on the stricter list: {e}",
                            c.name, c.stricter
                        )
                    });
                    if !shown.contains(name) {
                        shown.push(name);
                    }
                }
            }
        }
    }
    for (name, why) in STRICTER {
        assert!(
            shown.contains(name),
            "the stricter list holds {name:?} ({why}), which no case of the law shows a host's tar reading: the list must stay true"
        );
    }
}

// --- checked_tehas_tarball: the three files of a tehas release -------------------------

use provision::layout::{
    checked_tehas_tarball, signed_tehas_release, signed_tehas_release_of_key,
    signed_tehas_release_under_comment, signed_tehas_release_with_sum, tehas_tarball,
};

fn write_release(dir: &Path, files: &[(String, Vec<u8>)]) {
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).unwrap();
    }
}

/// The members the fixture releases carry: what a tehas release holds.
fn members() -> Vec<(&'static str, &'static [u8])> {
    vec![
        (TEHAS_INSTALLER, release_bytes()),
        (TEHAS_FRONT_MEMBER, b"the front"),
    ]
}

#[test]
fn a_signed_release_carries_the_three_files_and_its_key() {
    let (files, key) = signed_tehas_release(TAG, &members());
    let tarball = tehas_tarball(TAG);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            tarball.as_str(),
            &format!("{tarball}.sha256"),
            &format!("{tarball}.minisig"),
        ]
    );
    assert!(provision::layout::is_key(&key), "the public half: {key}");
}

#[test]
fn checked_tehas_tarball_accepts_a_signed_release() {
    let (files, key) = signed_tehas_release(TAG, &members());
    let want = files[0].1.clone();
    let dir = testing::TestDir::new("industry-provision-release-good");
    write_release(&dir, &files);
    let got = checked_tehas_tarball(&dir, &key, TAG).unwrap();
    assert_eq!(got, want);
}

#[test]
fn checked_tehas_tarball_refuses_a_sum_that_names_another_hash() {
    let tarball = tehas_tarball(TAG);
    let (files, key) = signed_tehas_release_with_sum(
        sum_line(&tarball, b"other bytes").as_bytes(),
        TAG,
        &members(),
    );
    let dir = testing::TestDir::new("industry-provision-release-wrong-sum");
    write_release(&dir, &files);
    let e = checked_tehas_tarball(&dir, &key, TAG).unwrap_err();
    assert!(e.contains("its SHA-256 is not the one"), "{e}");
}

#[test]
fn checked_tehas_tarball_refuses_a_sum_that_is_not_sha256sums_line() {
    let (files, key) = signed_tehas_release_with_sum(b"hello\n", TAG, &members());
    let dir = testing::TestDir::new("industry-provision-release-bad-line");
    write_release(&dir, &files);
    let e = checked_tehas_tarball(&dir, &key, TAG).unwrap_err();
    assert!(e.contains("is not the line sha256sum writes"), "{e}");
}

#[test]
fn checked_tehas_tarball_refuses_a_signature_of_another_key() {
    let (files, _other) = signed_tehas_release_of_key(23, TAG, &members());
    let (_good, key) = signed_tehas_release(TAG, &members());
    let dir = testing::TestDir::new("industry-provision-release-other-key");
    write_release(&dir, &files);
    let e = checked_tehas_tarball(&dir, &key, TAG).unwrap_err();
    assert!(e.contains("does not hold"), "{e}");
}

#[test]
fn checked_tehas_tarball_refuses_a_comment_of_another_tag_or_another_file() {
    let tarball = tehas_tarball(TAG);
    for comment in [
        format!("tehas v0.0.0 {}", tehas_tarball("v0.0.0")),
        format!("tehas {TAG} {}", provision::layout::tehas_front(TAG)),
    ] {
        let (files, key) = signed_tehas_release_under_comment(&comment, TAG, &members());
        let dir = testing::TestDir::new("industry-provision-release-comment");
        write_release(&dir, &files);
        let e = checked_tehas_tarball(&dir, &key, TAG).unwrap_err();
        assert!(e.contains("not as"), "{comment}: {e}");
        assert!(e.contains(&tarball), "{comment}: {e}");
    }
}

#[test]
fn checked_tehas_tarball_refuses_a_missing_signature_or_sum_file() {
    let tarball = tehas_tarball(TAG);
    for (gone, why) in [
        (format!("{tarball}.minisig"), ".minisig"),
        (format!("{tarball}.sha256"), ".sha256"),
    ] {
        let (files, key) = signed_tehas_release(TAG, &members());
        let dir = testing::TestDir::new("industry-provision-release-missing");
        write_release(
            &dir,
            &files
                .iter()
                .filter(|(n, _)| *n != gone)
                .cloned()
                .collect::<Vec<_>>(),
        );
        let e = checked_tehas_tarball(&dir, &key, TAG).unwrap_err();
        assert!(e.contains(why), "{gone}: {e}");
    }
}

/// The two pieces fit: a release the fixture builds gives its installer to
/// the member reader, byte for byte.
#[test]
fn a_signed_release_gives_the_member_reader_its_installer() {
    let (files, _key) = signed_tehas_release(TAG, &members());
    let got = tehas_member(
        std::io::Cursor::new(files[0].1.clone()),
        TAG,
        TEHAS_INSTALLER,
        1 << 20,
    )
    .unwrap();
    assert_eq!(got, release_bytes());
}

// --- the rule of the tag: which package a tag names ------------------------

use provision::layout::{files, tarball};

/// The old flat file of `tag`, as 2.0 and 2.1 shipped it.
fn old_file(tag: &str, arch: &str) -> String {
    format!("industry-{tag}-linux-{arch}.tar.gz")
}

/// The new file of `tag`: the repository's name, and the one top folder
/// of it that the name derives.
fn new_file(tag: &str, arch: &str) -> String {
    format!("tehas-industry-{tag}-linux-{arch}.tar.gz")
}

/// Bytes, signature and key made under the whole trusted comment
/// `comment`: the fixture signer of the `fakes` feature, so a law can
/// hold a comment to a shape and a tag.
fn signed_as(comment: &str, tag: &str) -> (Vec<u8>, String, String) {
    let (made, key) = signed_tehas_release_under_comment(comment, tag, &[("x", b"payload")]);
    (
        made[0].1.clone(),
        String::from_utf8(made[2].1.clone()).unwrap(),
        key,
    )
}

#[test]
fn a_tag_from_first_new_has_the_new_package_and_an_older_one_the_old() {
    for tag in [
        "v0.1.0",
        "v2.0.0-rc.1",
        "v2.1.0",
        "v2.2.0-alpha.1",
        "v2.2.0-alpha.4",
    ] {
        assert_eq!(tarball(tag, "x86_64"), old_file(tag, "x86_64"), "{tag}");
        let t = old_file(tag, "aarch64");
        assert_eq!(
            files(tag, "aarch64"),
            [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")],
            "{tag}"
        );
    }
    for tag in [
        "v2.2.0-alpha.5",
        "v2.2.0-beta.1",
        "v2.2.0-rc.9",
        "v2.2.0",
        "v2.3.1",
        "v9.9.9",
    ] {
        let t = new_file(tag, "x86_64");
        assert_eq!(tarball(tag, "x86_64"), t, "{tag}");
        assert_eq!(
            files(tag, "x86_64"),
            [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")],
            "{tag}"
        );
        // The whole trusted comment names the repository, the tag and
        // the file: the top folder the tag derives, and nothing else.
        let (data, sig, key) = signed_as(&format!("tehas-industry {tag} {t}"), tag);
        verify_industry(&key, &data, &sig, tag, &t).unwrap();
    }
}

#[test]
fn a_listed_tag_of_the_2_3_line_has_the_old_package() {
    let tag = "v2.3.0-alpha.1";
    let old = old_file(tag, "x86_64");
    assert_eq!(tarball(tag, "x86_64"), old);
    assert_eq!(tarball(tag, "aarch64"), old_file(tag, "aarch64"));
    // Its own shape answers for it, whole: the comment of the old word,
    // the old name.
    let (data, sig, key) = signed_as(&format!("industry {tag} {old}"), tag);
    verify_industry(&key, &data, &sig, tag, &old).unwrap();
    // Sorting past the first new tag of its own line does not make it
    // new: the name it sorts under is the name it answers under.
    let new = new_file(tag, "x86_64");
    let e = verify_industry(&key, &data, &sig, tag, &new).unwrap_err();
    assert!(e.contains("the old package"), "{e}");
}

#[test]
fn a_missing_file_never_tries_the_other_name() {
    // A new tag: its own shape answers, whole.
    let tag = "v2.2.0-alpha.5";
    let new = new_file(tag, "x86_64");
    let old = old_file(tag, "x86_64");
    let (ndata, nsig, nkey) = signed_as(&format!("tehas-industry {tag} {new}"), tag);
    verify_industry(&nkey, &ndata, &nsig, tag, &new).unwrap();
    // The other shape is refused for this tag three ways: by its name,
    // by its comment, and by both at once. A reader never walks over to
    // it: the file that is not there stays the error.
    let e = verify_industry(&nkey, &ndata, &nsig, tag, &old).unwrap_err();
    assert!(e.contains("the new package"), "{e}");
    let (odata, osig, okey) = signed_as(&format!("industry {tag} {old}"), tag);
    let e = verify_industry(&okey, &odata, &osig, tag, &old).unwrap_err();
    assert!(e.contains("industry"), "{e}");
    let e = verify_industry(&okey, &odata, &osig, tag, &new).unwrap_err();
    assert!(e.contains("not as"), "{e}");
    // An old tag, mirrored.
    let tag = "v2.1.0-rc.4";
    let new = new_file(tag, "x86_64");
    let old = old_file(tag, "x86_64");
    let (odata, osig, okey) = signed_as(&format!("industry {tag} {old}"), tag);
    verify_industry(&okey, &odata, &osig, tag, &old).unwrap();
    let e = verify_industry(&okey, &odata, &osig, tag, &new).unwrap_err();
    assert!(e.contains("the old package"), "{e}");
    let (ndata, nsig, nkey) = signed_as(&format!("tehas-industry {tag} {new}"), tag);
    // The new comment under the old tag's own name: refused at the
    // comment, the shape check having passed.
    let e = verify_industry(&nkey, &ndata, &nsig, tag, &old).unwrap_err();
    assert!(e.contains("not as"), "{e}");
    let e = verify_industry(&nkey, &ndata, &nsig, tag, &new).unwrap_err();
    assert!(e.contains("the old package"), "{e}");
    // A string that is no release tag answers for no shape and is
    // refused before any file is weighed.
    for bad in [
        "",
        "2.2.0",
        "v2.2",
        "v2.2.0.",
        "v2.2.0-alpha",
        "v2.2.0-alpha.01",
        "v2.2.0-dev.1",
        "v2.2.0-alpha.1.1",
        "v2.2.0+build",
        "latest",
    ] {
        let e = verify_industry(&nkey, &ndata, &nsig, bad, &new).unwrap_err();
        assert!(e.contains("not a release tag"), "{bad:?}: {e}");
    }
}

/// The installer names its own release's file from a list of patterns
/// and compares nothing, being the script that runs before any program
/// is there. This holds that list to the rule the readers follow, tag by
/// tag (design record DS10, section 3.1).
#[test]
fn the_installer_holds_the_shape_list_to_the_rule() {
    let install =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/install"))
            .unwrap();
    let body = install
        .split_once("# rule-of-the-tag begin")
        .expect("the rule of the tag in deploy/install")
        .1;
    let body = body
        .split_once("# rule-of-the-tag end")
        .expect("the end of the rule-of-the-tag list in deploy/install")
        .0;
    let mut patterns: Vec<String> = Vec::new();
    for line in body.lines() {
        let line = line.trim().replace('\\', "");
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // The patterns are what stands before the arm's closing
        // parenthesis: past it lies the shape word, to the case
        // delimiter, and no pattern. The law reads no further, so a
        // word past the delimiter can never join the list as the
        // list grows.
        let (pats, arm_over) = match line.split_once(')') {
            Some((pats, _)) => (pats, true),
            None => (line, false),
        };
        for p in pats.split('|') {
            let p = p.trim();
            if !p.is_empty() {
                patterns.push(p.to_owned());
            }
        }
        if arm_over {
            break;
        }
    }
    assert!(patterns.len() >= 9, "the list lost patterns: {patterns:?}");
    for tag in [
        "v0.0.1",
        "v0.1.0",
        "v1.0.0",
        "v1.9.9",
        "v2.0.0",
        "v2.0.0-rc.1",
        "v2.0.1",
        "v2.1.0",
        "v2.1.9",
        "v2.2.0-alpha.1",
        "v2.2.0-alpha.2",
        "v2.2.0-alpha.3",
        "v2.2.0-alpha.4",
        "v2.2.0-alpha.5",
        "v2.2.0-alpha.6",
        "v2.2.0-beta.1",
        "v2.2.0-rc.1",
        "v2.2.0",
        "v2.2.1",
        "v2.3.0-alpha.1",
        "v2.3.0-alpha.2",
        "v2.3.0",
        "v3.0.0",
    ] {
        let listed = patterns.iter().any(|pat| match pat.strip_suffix(".*") {
            Some(prefix) => tag.starts_with(&format!("{prefix}.")),
            None => pat == tag,
        });
        assert_eq!(
            listed,
            tarball(tag, "x86_64") == old_file(tag, "x86_64"),
            "{tag} is read differently by the installer's list and by the rule",
        );
    }
}

// --- the installer's new shape: laws that drive deploy/install ---------------------------

/// The text of `deploy/install`, the copy the laws here read.
fn install_text() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/install"))
        .unwrap()
}

/// The hidden rows-file argument is a test host's to give and no host's
/// to hold: no file under `deploy/` names it, so no shipped unit carries
/// it and no installer can give it. No unit names the hidden `--tmp` of
/// `serve` either, with which a test measures a folder of its own.
#[test]
fn no_shipped_unit_names_the_rows_argument() {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let deploy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy");
    let mut files = Vec::new();
    walk(&deploy, &mut files);
    assert!(!files.is_empty(), "deploy/ holds no file to read");
    for f in files {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).to_string();
        assert!(!text.contains("--adapter-rows"), "{} names it", f.display());
        if f.extension().is_some_and(|e| e == "service") {
            assert!(!text.contains("--tmp"), "{} names --tmp", f.display());
        }
    }
}

/// The block of `install` between two whole-line comment markers. The
/// laws of this section run what the installer itself runs, never a
/// copy kept beside it: the markers stand alone on their lines, so the
/// text between them is exactly what the script's shell or awk reads.
fn install_block<'a>(install: &'a str, begin: &str, end: &str) -> &'a str {
    install
        .split_once(begin)
        .unwrap_or_else(|| panic!("deploy/install holds no {begin} marker"))
        .1
        .split_once(end)
        .unwrap_or_else(|| panic!("deploy/install holds no {end} marker"))
        .0
        .trim()
}

/// Run a script through the host's `sh`, with `args` as its own, and
/// answer with its exit code, its output and its errors.
fn run_sh(script: &str, args: &[&str]) -> (i32, String, String) {
    let dir = testing::TestDir::new("industry-provision-install-law");
    let file = dir.join("law.sh");
    std::fs::write(&file, script).unwrap();
    let out = std::process::Command::new("sh")
        .arg(&file)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("the law cannot run sh: {e}"));
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The installer picks the shape by the rule of the tag, and this law
/// drives that choice: the shape case statement of `deploy/install`,
/// its list and its default whole, runs under the host's `sh` on tags
/// about the first new tag, and must answer for every one of them as
/// the rule of the release layout does. The new package stands at the
/// first new tag and past it; before it, and on the named pre-releases
/// past it, the old flat package (design record DS10, section 3.1).
#[test]
fn the_installer_picks_the_shape_by_the_rule_of_the_tag() {
    let install = install_text();
    let begin = install
        .find("# rule-of-the-tag begin")
        .expect("the rule of the tag in deploy/install");
    let statement_at = install[..begin]
        .rfind("case $version in")
        .expect("the case statement of the rule of the tag in deploy/install");
    let end = begin
        + install[begin..]
            .find("# rule-of-the-tag end")
            .expect("the end of the rule-of-the-tag list in deploy/install");
    let esac = end
        + install[end..]
            .find("esac")
            .expect("the esac of the shape case");
    let statement = &install[statement_at..esac + "esac".len()];
    let script = format!("set -eu\nversion=$1\nshape=\n{statement}\nprintf '%s\\n' \"$shape\"\n");
    for tag in [
        "v0.0.1",
        "v1.9.9",
        "v2.0.0",
        "v2.0.0-rc.1",
        "v2.1.0",
        "v2.1.9",
        "v2.2.0-alpha.1",
        "v2.2.0-alpha.4",
        "v2.2.0-alpha.5",
        "v2.2.0-alpha.6",
        "v2.2.0-beta.1",
        "v2.2.0",
        "v2.3.0-alpha.1",
        "v2.3.0-alpha.2",
        "v3.0.0",
    ] {
        let (rc, out, err) = run_sh(&script, &[tag]);
        assert_eq!(
            rc, 0,
            "{tag}: the shape statement of the installer failed: {err}"
        );
        let want = if tarball(tag, "x86_64") == old_file(tag, "x86_64") {
            "old"
        } else {
            "new"
        };
        assert_eq!(
            out.trim(),
            want,
            "{tag}: the installer's shape choice and the rule of the tag disagree"
        );
    }
}

/// The installer's tag grammar is the release rule's grammar: the two
/// functions of `deploy/install` between the grammar markers run under
/// the host's `sh`, and accept exactly the strings the rule reads as a
/// release tag. Words trailing the digits and zeros leading them are no
/// tags: nothing is ever signed under such a name, and the installer
/// must accept what the rule accepts and nothing more, so the two
/// grammars cannot drift apart (design record DS10, section 3.1).
#[test]
fn the_installer_accepts_exactly_the_tags_the_rule_accepts() {
    let install = install_text();
    let grammar = install_block(&install, "# tag-grammar begin", "# tag-grammar end");
    let script = format!("set -eu\n{grammar}\ntag_ok \"$1\"\n");
    for tag in [
        "v0.0.0",
        "v0.0.1",
        "v1.2.3",
        "v2.2.0-alpha.5",
        "v2.3.0-rc.101",
        "v10.20.30",
        "v1.2.3-rc.0",
        "v0.0.0-beta.0",
        "v9999999999999999999.0.0",
        // The words that trail the digits and the zeros that lead them,
        // which the pattern grammar of the installer let through: the
        // rule refuses both, and so must the installer.
        "v1.2.3foo",
        "v1.2.3-rc.1extra",
        "v01.2.3",
        "v1.02.3",
        "v1.2.03",
        "v1.2.3-rc.01",
        "v0.0.0-rc.007",
        "v1.2",
        "v1.2.3.4",
        "v1.2.3.",
        "v1..2.3",
        "v",
        "v-",
        "v1.2.3-",
        "v1.2.3-alpha",
        "v1.2.3-rc",
        "v1.2.3-rc.",
        "v1.2.3-rc.1.1",
        "v1.2.3-rc.1-2",
        "v1.2.3-dev.1",
        "v1.2.3-Alpha.1",
        "v1.2.3+build",
        "v 1.2.3",
        "v1.2.3 -rc.1",
        "1.2.3",
        "latest",
        "",
        // A run of digits the rule cannot parse into its number is no
        // number to it, and no tag either.
        "v1.2.3-rc.111111111111111111111",
    ] {
        let accepts = run_sh(&script, &[tag]).0 == 0;
        let refused = verify_industry(
            &fixture("test-key.pub"),
            b"release bytes",
            "not a signature",
            tag,
            "whatever",
        )
        .err()
        .is_some_and(|e| e.contains("not a release tag"));
        assert_eq!(
            accepts, !refused,
            "{tag:?}: the installer's grammar and the release rule read different strings"
        );
    }
}

/// The list guard of the installer's new shape: the awk program between
/// the guard markers of `deploy/install` weighs the listing a host's tar
/// gives for a real archive, as the installer weighs it. A package of
/// plain files and folders under the one top folder passes, and each
/// executable among them is named whole to the mode list, a name
/// holding a space and all. An entry that is no plain file or folder,
/// and an entry outside the top folder, are refused, each named by its
/// whole name.
#[test]
fn the_list_guard_refuses_anything_but_plain_entries_under_the_one_top() {
    let install = install_text();
    let program = install_block(&install, "# list-guard begin", "# list-guard end");
    let dir = testing::TestDir::new("industry-provision-list-guard");
    let awk = dir.join("guard.awk");
    std::fs::write(&awk, format!("{program}\n")).unwrap();
    let top = "tehas-industry-v9.9.9";

    // The guard as the installer runs it: the listing of the archive
    // through a host's tar, into the program with the top folder and
    // the mode list beside it.
    let run_guard = |name: &str, archive: &Path| -> (i32, String, String) {
        let exec = dir.join(format!("exec-{name}"));
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg("LC_ALL=C tar -tzvf \"$1\" | LC_ALL=C awk -f \"$2\" -v top=\"$3\" -v exec=\"$4\"")
            .arg("law")
            .arg(archive)
            .arg(&awk)
            .arg(top)
            .arg(&exec)
            .output()
            .unwrap_or_else(|e| panic!("the law cannot run the guard: {e}"));
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    use std::os::unix::fs::PermissionsExt;
    let pkg = dir.join("pkg");
    std::fs::create_dir_all(pkg.join(top).join("bin")).unwrap();
    std::fs::create_dir_all(pkg.join(top).join("skills")).unwrap();
    std::fs::write(pkg.join(top).join("bin/industry"), b"program\n").unwrap();
    std::fs::write(pkg.join(top).join("skills/SKILL.md"), b"skill\n").unwrap();
    std::fs::set_permissions(
        pkg.join(top).join("bin/industry"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(pkg.join(top).join("a b"), b"executable with a space\n").unwrap();
    std::fs::set_permissions(
        pkg.join(top).join("a b"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let pack = |out: &Path, members: &[&str]| {
        let made = std::process::Command::new("tar")
            .arg("-czf")
            .arg(out)
            .arg("--owner=0")
            .arg("--group=0")
            .arg("--numeric-owner")
            .arg("--sort=name")
            .arg("-C")
            .arg(&pkg)
            .args(members)
            .output()
            .unwrap_or_else(|e| panic!("the law cannot run tar: {e}"));
        assert!(
            made.status.success(),
            "the law cannot pack: {}",
            String::from_utf8_lossy(&made.stderr)
        );
    };

    // The plain package passes, and its executables stand on the mode
    // list by their whole names: the guard reads the name from the rest
    // of the listing line, not from a field counted between blanks, so
    // the spaced name reaches the mode list in one piece.
    let good = dir.join("good.tar.gz");
    pack(&good, &[top]);
    let (rc, out, err) = run_guard("good", &good);
    assert_eq!(rc, 0, "the guard refused a plain package: {out} {err}");
    assert_eq!(out, "", "the guard spoke of a package it let through");
    let mut modes: Vec<String> = std::fs::read_to_string(dir.join("exec-good"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    modes.sort();
    assert_eq!(
        modes,
        vec![format!("{top}/a b"), format!("{top}/bin/industry")],
        "the mode list lost or mangled a whole name"
    );

    // A link is no plain file nor folder, and is refused by its name.
    std::os::unix::fs::symlink("/etc/hosts", pkg.join(top).join("link")).unwrap();
    let linked = dir.join("link.tar.gz");
    pack(&linked, &[top]);
    let (rc, out, _err) = run_guard("link", &linked);
    assert_eq!(rc, 1, "the guard read a link as a plain member");
    assert!(
        out.contains("an entry that is no plain file or folder:") && out.contains("link"),
        "{out}"
    );
    std::fs::remove_file(pkg.join(top).join("link")).unwrap();

    // An entry outside the one top folder is refused, named whole with
    // its space: a guard that weighed only the first blank-cut field
    // would name it by half its name and let the other half pass for
    // something else.
    std::fs::create_dir_all(pkg.join("stray dir")).unwrap();
    std::fs::write(pkg.join("stray dir/file"), b"x\n").unwrap();
    let stray = dir.join("stray.tar.gz");
    pack(&stray, &[top, "stray dir"]);
    let (rc, out, _err) = run_guard("stray", &stray);
    assert_eq!(
        rc, 1,
        "the guard let a member outside the top folder through"
    );
    assert!(
        out.contains("an entry outside the top folder: stray dir/"),
        "{out}"
    );
}

/// The script leaves the mark that init restarts the gateway by, before it
/// puts a program in place, and only on a host that init ran on.
#[test]
fn an_install_marks_the_gateway_that_runs_as_stale() {
    let install = install_text();
    let dir = testing::TestDir::new("industry-provision-gateway-stale");
    let stale = provision::layout::Layout::under(&dir).gateway_stale();
    assert!(
        install.contains(&format!(
            "\nSTALE=/{}\n",
            stale.strip_prefix(&dir).unwrap().display()
        )),
        "the mark is the one init reads"
    );
    let (begin, end) = ("# gateway-stale begin", "# gateway-stale end");
    let harness = format!(
        "set -eu\nSTALE=$1\n{}\n",
        install_block(&install, begin, end)
    );
    let run = || run_sh(&harness, &[stale.to_str().unwrap()]);
    assert_eq!(run().0, 0);
    assert!(!stale.exists(), "a host that init never ran on");
    std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
    assert_eq!(run().0, 0);
    assert!(stale.exists());
    assert!(
        install.find(end) < install.find("install -m 0755"),
        "the mark stands before the first program"
    );
}

/// Each adapter host goes through both folders as a user of its own, so the
/// script opens them whatever the umask of root's shell, also where they stand
/// closed. The folder above them is not industry's and keeps its mode.
#[test]
fn the_adapter_install_opens_its_two_folders_under_a_strict_umask() {
    use std::os::unix::fs::PermissionsExt as _;
    let install = install_text();
    let block = install_block(&install, "# adapter-install begin", "# adapter-install end");
    let script = format!(
        "set -eu\numask 077\ndie() {{ echo \"$1\" >&2; exit 1; }}\n\
         ADAPTER=$1\nname=n\ntop=t\nversion=v9.9.9\nsrc=$2\narch=x86_64\n{block}\n"
    );
    for stands in [false, true] {
        let dir = testing::TestDir::new("industry-provision-adapter-umask");
        let lib = dir.join("lib");
        let adapter = lib.join("industry/adapter");
        std::fs::create_dir_all(dir.join("src/adapter")).unwrap();
        std::fs::create_dir_all(if stands { &adapter } else { &lib }).unwrap();
        let closed = || std::fs::Permissions::from_mode(0o700);
        for at in [&lib, adapter.parent().unwrap(), &adapter] {
            if at.exists() {
                std::fs::set_permissions(at, closed()).unwrap();
            }
        }
        let src = dir.join("src");
        let (rc, _, err) = run_sh(&script, &[adapter.to_str().unwrap(), src.to_str().unwrap()]);
        assert_eq!(rc, 0, "{err}");
        let modes = [&lib, adapter.parent().unwrap(), &adapter]
            .map(|at| std::fs::metadata(at).unwrap().permissions().mode() & 0o777);
        assert_eq!(modes, [0o700, 0o755, 0o755], "{modes:?}, stood: {stands}");
    }
}

/// The adapter install of the installer's new shape: the block between
/// the adapter markers of `deploy/install` runs under the host's `sh`
/// as the installer runs it, and moves the package's adapter folder to
/// the host's place for the tag with the modes the script sets: folders
/// 0755 and files 0644 whatever the package held. A link is refused
/// before the standing version is touched, a standing version is
/// replaced whole with no hold left beside it, an x86_64 package
/// without its adapter folder is refused, and an aarch64 one is
/// content without it.
#[test]
fn the_adapter_install_moves_the_folder_in_with_the_modes_the_script_sets() {
    let install = install_text();
    let block = install_block(&install, "# adapter-install begin", "# adapter-install end");
    let harness = format!(
        "set -eu\ndie() {{ echo \"install: $1\" >&2; exit \"${{2:-1}}\"; }}\n\
         ADAPTER=$1\nname=$2\ntop=$3\nversion=$4\nsrc=$5\narch=$6\n{block}\n"
    );
    fn make_adapter(src: &Path, program: &[u8]) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(src.join("adapter/dist")).unwrap();
        std::fs::write(src.join("adapter/tehas-adapter"), program).unwrap();
        std::fs::write(src.join("adapter/dist/routes.json"), b"{}\n").unwrap();
        // The package's own modes, which the script must overwrite.
        std::fs::set_permissions(src.join("adapter"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
        std::fs::set_permissions(
            src.join("adapter/tehas-adapter"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        std::fs::set_permissions(
            src.join("adapter/dist"),
            std::fs::Permissions::from_mode(0o777),
        )
        .unwrap();
    }
    let holds = |adapter: &Path| -> Vec<String> {
        std::fs::read_dir(adapter)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect()
    };

    let dir = testing::TestDir::new("industry-provision-adapter-install");
    let adapter = dir.join("adapter-root");
    std::fs::create_dir_all(&adapter).unwrap();
    let top = "tehas-industry-v9.9.9";
    let version = "v9.9.9";
    let name = format!("{top}-linux-x86_64.tar.gz");
    let src = dir.join("x").join(top);
    make_adapter(&src, b"the new program\n");
    // The version stood here before, from the release before.
    let standing = adapter.join(version);
    std::fs::create_dir_all(&standing).unwrap();
    std::fs::write(standing.join("tehas-adapter"), b"the old program\n").unwrap();

    let (rc, out, err) = run_sh(
        &harness,
        &[
            adapter.to_str().unwrap(),
            &name,
            top,
            version,
            src.to_str().unwrap(),
            "x86_64",
        ],
    );
    assert_eq!(rc, 0, "the adapter install failed: {out}{err}");
    assert_eq!(
        std::fs::read(standing.join("tehas-adapter")).unwrap(),
        b"the new program\n",
        "the adapter folder of the new shape did not move into place"
    );
    assert!(standing.join("dist/routes.json").is_file());
    // The modes are the script's, not the package's.
    use std::os::unix::fs::PermissionsExt;
    let mode_of = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode_of(&standing), 0o755, "the adapter folder's mode");
    assert_eq!(
        mode_of(&standing.join("dist")),
        0o755,
        "a kept folder's mode"
    );
    assert_eq!(
        mode_of(&standing.join("tehas-adapter")),
        0o644,
        "the adapter program's mode"
    );
    assert_eq!(
        mode_of(&standing.join("dist/routes.json")),
        0o644,
        "a kept file's mode"
    );
    // The swap left nothing held back: the old copy went with the new
    // one's arrival, and no hold name stands beside the version.
    assert!(
        holds(&adapter).is_empty(),
        "the adapter install left holds behind: {:?}",
        holds(&adapter)
    );

    // A link in the package's adapter folder is refused before the
    // standing version is touched: the refusal leaves it whole.
    std::os::unix::fs::symlink("/etc/hosts", src.join("adapter/sneaky")).unwrap();
    let (rc, _out, err) = run_sh(
        &harness,
        &[
            adapter.to_str().unwrap(),
            &name,
            top,
            version,
            src.to_str().unwrap(),
            "x86_64",
        ],
    );
    assert_eq!(rc, 1, "a link in the adapter folder was installed");
    assert!(err.contains("holds a link"), "{err}");
    assert_eq!(
        std::fs::read(standing.join("tehas-adapter")).unwrap(),
        b"the new program\n",
        "the refused install moved the standing version away"
    );
    assert!(
        holds(&adapter).is_empty(),
        "the refused install left holds behind: {:?}",
        holds(&adapter)
    );
    std::fs::remove_file(src.join("adapter/sneaky")).unwrap();

    // No adapter folder in the package: x86_64 is refused its adapter
    // files, and an aarch64 package is content without them.
    let bare = dir.join("bare").join(top);
    std::fs::create_dir_all(&bare).unwrap();
    let (rc, _out, err) = run_sh(
        &harness,
        &[
            adapter.to_str().unwrap(),
            &name,
            top,
            version,
            bare.to_str().unwrap(),
            "x86_64",
        ],
    );
    assert_eq!(
        rc, 1,
        "an x86_64 package without an adapter folder installed"
    );
    assert!(err.contains(&format!("has no {top}/adapter")), "{err}");
    let (rc, _out, err) = run_sh(
        &harness,
        &[
            adapter.to_str().unwrap(),
            &name,
            top,
            version,
            bare.to_str().unwrap(),
            "aarch64",
        ],
    );
    assert_eq!(
        rc, 0,
        "an aarch64 package was refused although it holds no adapter files: {err}"
    );
}

/// The judge of an unpacked work folder knows the shape by the folder
/// alone, never by the tag: the flat top is legal under a new tag, for
/// that is what the hand of a 2.1 host leaves.
#[test]
fn the_judge_takes_the_flat_top_under_a_new_tag() {
    let r = testing::TestDir::new("industry-judge-flat");
    let new = r.join("new");
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(new.join("industry"), "the program").unwrap();
    assert!(matches!(
        provision::layout::judge_unpacked(&new, "v9.9.9"),
        Ok(provision::layout::Unpacked::Flat),
    ));
}

/// Both shapes standing in one work folder are refused, and the refusal
/// names the two places it weighed: the top `industry` and the top folder.
#[test]
fn the_judge_refuses_both_shapes_naming_both() {
    let r = testing::TestDir::new("industry-judge-both");
    let new = r.join("new");
    let top = provision::layout::top_folder("v9.9.9");
    std::fs::create_dir_all(new.join(&top).join("bin")).unwrap();
    std::fs::write(new.join("industry"), "x").unwrap();
    std::fs::write(new.join(&top).join("bin").join("industry"), "x").unwrap();
    let e = provision::layout::judge_unpacked(&new, "v9.9.9").unwrap_err();
    assert!(e.contains("both"), "{e}");
    assert!(e.contains("industry"), "{e}");
    assert!(e.contains(&top), "{e}");
}

/// A work folder that answers neither shape is refused too, by name.
#[test]
fn the_judge_refuses_neither_shape_naming_both() {
    let r = testing::TestDir::new("industry-judge-neither");
    let new = r.join("new");
    std::fs::create_dir_all(&new).unwrap();
    let e = provision::layout::judge_unpacked(&new, "v9.9.9").unwrap_err();
    assert!(e.contains("neither"), "{e}");
    assert!(e.contains("industry"), "{e}");
    assert!(e.contains(&provision::layout::top_folder("v9.9.9")), "{e}");
}

/// The shared walk over both tops: a link, an entry outside the top, a
/// path that is not plain, a name the 100-byte field cannot hold, a
/// duplicate, and a PAX or GNU block are each refused, over the top
/// folder and over the flat shape alike; the three caps each refuse with
/// their own words, the member cap naming the member; and the flat walk
/// hands plain names over to the caller as they are read.
#[test]
fn the_walk_refuses_what_a_release_may_not_carry_over_both_tops() {
    let top = provision::layout::top_folder("v9.9.9");
    let tops: [Option<&str>; 2] = [Some(top.as_str()), None];
    let at = |top: Option<&str>, p: &str| match top {
        Some(t) => format!("{t}/{p}"),
        None => p.to_owned(),
    };
    let header = |path: &str, kind: u8, size: u64| -> Vec<u8> {
        let mut block = vec![0u8; 512];
        block[..path.len()].copy_from_slice(path.as_bytes());
        block[100..107].copy_from_slice(b"000644\0");
        block[108..116].copy_from_slice(b"0000000\0");
        block[116..124].copy_from_slice(b"0000000\0");
        block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        block[136..147].copy_from_slice(b"00000000000");
        block[156] = kind;
        block[257..262].copy_from_slice(b"ustar");
        block[263..265].copy_from_slice(b"00");
        block[148..156].fill(b' ');
        let sum: u32 = block.iter().map(|b| *b as u32).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        block
    };
    let file = |path: &str, data: &[u8]| -> Vec<u8> {
        let mut out = header(path, b'0', data.len() as u64);
        out.extend_from_slice(data);
        out.extend(std::iter::repeat_n(0u8, (512 - data.len() % 512) % 512));
        out
    };
    let gz = |blocks: Vec<u8>| -> Vec<u8> {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&blocks).unwrap();
        enc.write_all(&[0u8; 1024]).unwrap();
        enc.finish().unwrap()
    };
    let walked = |gz: &[u8], top: Option<&str>| -> Result<Vec<String>, String> {
        let mut paths = Vec::new();
        provision::layout::walk_release(gz, "the release", top, |e| {
            let mut sink = Vec::new();
            e.bytes
                .read_to_end(&mut sink)
                .map_err(provision::layout::EntryRefusal::Unreadable)?;
            paths.push(e.path.to_owned());
            Ok(())
        })
        .map(|()| paths)
    };
    for top in tops {
        // A link, of either kind, is refused at its header by name.
        let e = walked(&gz(header(&at(top, "bin/link"), b'2', 0)), top).unwrap_err();
        assert!(e.contains("symbolic link"), "{e}");
        // A path that is not plain: no empty, `.` or `..` part, no leading `/`.
        for bad in ["../x", "", "a//b", "./x", "/x"] {
            let e = walked(&gz(header(bad, b'0', 0)), top).unwrap_err();
            assert!(e.contains("not a plain path"), "{bad}: {e}");
        }
        // A name the 100-byte field cannot hold: the writer's only
        // spellings are the prefix field and the GNU long name, and
        // both are refused at the header.
        let mut with_prefix = header(&at(top, "bin/x"), b'0', 0);
        with_prefix[345..350].copy_from_slice(b"deep/");
        with_prefix[148..156].fill(b' ');
        let sum: u32 = with_prefix.iter().map(|b| *b as u32).sum();
        with_prefix[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let e = walked(&gz(with_prefix), top).unwrap_err();
        assert!(e.contains("prefix field"), "{e}");
        let e = walked(&gz(header("././@LongLink", b'L', 0)), top).unwrap_err();
        assert!(e.contains("GNU long name"), "{e}");
        // A duplicate path, whether a file or a directory.
        let mut b = file(&at(top, "bin/x"), b"abc");
        b.extend_from_slice(&file(&at(top, "bin/x"), b"def"));
        let e = walked(&gz(b), top).unwrap_err();
        assert!(e.contains("twice"), "{e}");
        // A PAX extension block, refused at its header.
        let e = walked(&gz(header(&at(top, "PaxHeader"), b'x', 0)), top).unwrap_err();
        assert!(e.contains("PAX extended header"), "{e}");
        // The caps, each in its own words.
        let mut b = Vec::new();
        for i in 0..=provision::layout::INDUSTRY_RELEASE_ENTRIES_MAX {
            b.extend_from_slice(&file(&at(top, &format!("f{i}")), b"x"));
        }
        let e = walked(&gz(b), top).unwrap_err();
        assert!(
            e.contains(&format!(
                "holds more than the {} entries",
                provision::layout::INDUSTRY_RELEASE_ENTRIES_MAX
            )),
            "{e}"
        );
        // The member cap refuses naming the member.
        let e = walked(
            &gz(header(
                &at(top, "bin/over"),
                b'0',
                provision::layout::INDUSTRY_MEMBER_MAX + 1,
            )),
            top,
        )
        .unwrap_err();
        assert!(e.contains("bin/over"), "{e}");
        assert!(
            e.contains(&format!(
                "more than the {} bytes",
                provision::layout::INDUSTRY_MEMBER_MAX
            )),
            "{e}"
        );
    }
    // With a top, an entry outside it is refused; without one, plain
    // names ride on and are handed to the caller as they are read.
    let e = walked(&gz(header("elsewhere", b'0', 0)), Some(top.as_str())).unwrap_err();
    assert!(e.contains("not a plain path under"), "{e}");
    let mut b = header(&top, b'5', 0);
    b.extend_from_slice(&file(&format!("{top}/bin/industry"), b"x"));
    assert_eq!(
        walked(&gz(b), Some(top.as_str())).unwrap(),
        vec![top.clone(), format!("{top}/bin/industry")],
    );
    let mut b = Vec::new();
    b.extend_from_slice(&file("bin/industry", b"x"));
    b.extend_from_slice(&header("skills", b'5', 0));
    assert_eq!(
        walked(&gz(b), None).unwrap(),
        vec!["bin/industry".to_owned(), "skills".to_owned()],
    );
}
