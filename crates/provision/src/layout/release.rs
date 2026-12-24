//! The names of industry's releases and their files, and an annex's: what a
//! tag's files are called for an architecture, the line of a file's
//! `.sha256`, an annex's declaration of the APIs it needs, and the signature
//! each file carries: industry's made with industry's own key, an annex's
//! with its own. An annex's program name and repository are the registry's
//! (`settings::view::annex`, #2527 A2), so nothing here names an annex. This
//! program's own version and industry's key are `host::release`'s.
//!
//! Industry's own release has two shapes, and the rule of the tag says which
//! one a tag has: one function answers for a tag, and the naming and the
//! checking of a file both ask it, so a name, a top folder and a trusted
//! comment that belong together can only come from here. The readers go on
//! asking [`files`] and [`tarball`], which ask the rule.

use minisign_verify::{PublicKey, Signature};
use std::path::Path;

/// Where industry's releases are downloaded from with no credential, and
/// the reads of them (tehas-industry#1824).
pub use crate::downloads::{ROOT, download, latest, read_latest, url};
use sha2::{Digest, Sha256};

/// `uname -m` as a release's architecture.
pub fn arch(uname_m: &str) -> Result<&'static str, String> {
    match uname_m.trim() {
        "x86_64" | "amd64" => Ok("x86_64"),
        "aarch64" | "arm64" => Ok("aarch64"),
        other => Err(format!("no release is built for {other}")),
    }
}

/// The first tag whose release is the new package:
/// `tehas-industry-<tag>-linux-<arch>.tar.gz` with one top folder named
/// `tehas-industry-<tag>`, its programs standing in `bin/`, its `.sha256`
/// and `.minisig` beside it and the trusted comment naming the repository
/// (design record DS10, section 3.1). The next tag cut after the pack of
/// both files landed. It is written once and never moves.
const FIRST_NEW: &str = "v2.2.0-alpha.5";

/// Tags past [`FIRST_NEW`] that still have the old three, the flat
/// package of 2.0 and 2.1: pre-releases cut on the 2.3 line before that
/// line merged 2.2, which nobody upgrades to. When that line cuts one
/// more before the merge, its name goes here and into the list of
/// patterns in `deploy/install`; the test
/// `the_installer_holds_the_shape_list_to_the_rule` refuses when the two
/// lists stop answering the same for a tag.
const OLD_PAST_FIRST_NEW: [&str; 1] = ["v2.3.0-alpha.1"];

/// Whether `tag` names the new package: at or past [`FIRST_NEW`], save
/// the named pre-releases of the 2.3 line. `None` is a string that is not
/// a release tag: the naming of [`tarball`] holds such a string to the
/// old name, as it did before the rule existed, and [`verify_industry`]
/// refuses it, so nothing that trusts a name reads one out of a tag no
/// reader can weigh. A missing file of the shape a tag has is an error,
/// never a reason to try the other name.
fn is_new(tag: &str) -> Option<bool> {
    if OLD_PAST_FIRST_NEW.contains(&tag) {
        return Some(false);
    }
    let first = release_tag(FIRST_NEW)?;
    Some(release_tag(tag)? >= first)
}

/// A release tag read to be compared. Versions compare as tags do: the
/// three numbers first, then the pre-release, alpha under beta under rc
/// under no pre-release at all, so `v2.2.0-rc.1` stands under `v2.2.0`
/// and over `v2.2.0-beta.9`. `None` is a string that is not a release
/// tag: `v`, three dot-separated numbers, and an optional `-alpha.N`,
/// `-beta.N` or `-rc.N` whose number carries no leading zero.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct ReleaseTag {
    major: u64,
    minor: u64,
    patch: u64,
    /// The pre-release kind and number: 0 alpha, 1 beta, 2 rc, 3 none,
    /// and the number reads 0 where there is none.
    pre: (u8, u64),
}

fn release_tag(text: &str) -> Option<ReleaseTag> {
    let rest = text.strip_prefix('v')?;
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let mut parts = core.split('.');
    let major = tag_number(parts.next()?)?;
    let minor = tag_number(parts.next()?)?;
    let patch = tag_number(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        None => (3, 0),
        Some(pre) => {
            let (kind, num) = pre.split_once('.')?;
            let kind = match kind {
                "alpha" => 0,
                "beta" => 1,
                "rc" => 2,
                _ => return None,
            };
            (kind, tag_number(num)?)
        }
    };
    Some(ReleaseTag {
        major,
        minor,
        patch,
        pre,
    })
}

/// One dot-separated number of a tag: ASCII digits, no leading zero save
/// a `0` alone.
fn tag_number(text: &str) -> Option<u64> {
    if text.is_empty()
        || !text.bytes().all(|b| b.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return None;
    }
    text.parse().ok()
}

/// The tarball of a tag for an architecture, by the rule of the tag: the
/// new package at and past [`FIRST_NEW`], the old flat one before it. The
/// name is fixed by the tag: the readers download what is named here and
/// nothing else.
pub fn tarball(tag: &str, arch: &str) -> String {
    match is_new(tag) {
        Some(true) => format!("tehas-industry-{tag}-linux-{arch}.tar.gz"),
        _ => format!("industry-{tag}-linux-{arch}.tar.gz"),
    }
}

/// The tarball, its hash and its signature.
pub fn files(tag: &str, arch: &str) -> [String; 3] {
    let t = tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// The one top folder of the new package of a tag: `tehas-industry-<tag>`,
/// the folder every member of a [`tarball`] of the new shape stands under.
/// The name is fixed by the tag, whatever the tag's shape: a work folder
/// is judged by what stands in it, not by what the rule says of the tag.
pub fn top_folder(tag: &str) -> String {
    format!("tehas-industry-{tag}")
}

/// Whether `tag` names the new package: at and past [`FIRST_NEW`], save
/// the named pre-releases of the 2.3 line. A reader that must choose the
/// shape of a download by the tag alone asks this; a reader of an already
/// unpacked release asks [`judge_unpacked`] instead, which knows the shape
/// by the folder. A string that is not a release tag is not new, as
/// [`tarball`] holds such a string to the old name.
pub fn release_is_new(tag: &str) -> bool {
    is_new(tag).unwrap_or(false)
}

/// The shape of an unpacked release in a work folder: the flat top of the
/// old package of 2.0 and 2.1, or the one top folder of the new one.
#[derive(Debug)]
pub enum Unpacked {
    /// The programs stand at the top of the folder and its skills beside
    /// them: the flat package of a tag before [`FIRST_NEW`], and the
    /// folder a 2.1 host's hand leaves for its successor whatever the tag.
    Flat,
    /// Every member stands under `tehas-industry-<tag>`: the new package.
    New,
}

/// The shape of the release unpacked in `new`, known by the folder alone
/// and never by a guess: [`Unpacked::Flat`] when `new/industry` is a
/// regular file and no folder named [`top_folder`] of `tag` stands in
/// `new`, and [`Unpacked::New`] when `new/<top>/bin/industry` is a regular
/// file and no regular file `industry` stands at the top of `new`. Every
/// host read of an unpacked release asks this and reads what it answers.
/// Both answers standing at once is refused, and so is neither: each
/// refusal names the two places it weighed. A link is neither answer,
/// both standing on `symlink_metadata`.
pub fn judge_unpacked(new: &Path, tag: &str) -> Result<Unpacked, String> {
    let top = top_folder(tag);
    let file = |p: std::path::PathBuf| std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file());
    let dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let flat = file(new.join("industry"));
    let folder = dir(&new.join(&top));
    let fresh = file(new.join(&top).join("bin").join("industry"));
    if flat && folder {
        return Err(format!(
            "{} holds both a regular industry at its top and the folder {top}: the \
             unpacked release stands in both shapes at once",
            new.display()
        ));
    }
    if fresh && !flat {
        return Ok(Unpacked::New);
    }
    if flat && !folder {
        return Ok(Unpacked::Flat);
    }
    Err(format!(
        "{} holds neither a regular industry at its top nor {top}/bin/industry: the \
         unpacked release answers no shape",
        new.display()
    ))
}

/// What every front of tehas's releases is called before its tag.
pub const TEHAS_FRONT: &str = "tehas-front-";
/// The factory's installer inside tehas's release tarball: the member path
/// tehas's `pack` writes, the one place it is named
/// (tehas-app/tehas-industry#1358, decision 1365).
pub const TEHAS_INSTALLER: &str = "host/release/install";
/// The front a machine that runs no factory gets, inside tehas's release
/// tarball: the member path tehas's `pack` writes beside
/// [`TEHAS_INSTALLER`], the one place it is named
/// (tehas-app/tehas-industry#1358, decision 1365).
pub const TEHAS_FRONT_MEMBER: &str = "libexec/front/tehas-front";

/// tehas's release tarball of a tag: what industry installs on a factory's
/// machine and what the vendoring takes its files from.
pub fn tehas_tarball(tag: &str) -> String {
    format!("tehas-{tag}-linux-x86_64.tar.gz")
}

/// tehas's front of a tag: a small `tehas` for a machine that runs no
/// factory.
pub fn tehas_front(tag: &str) -> String {
    format!("{TEHAS_FRONT}{tag}-linux-x86_64")
}

/// The word tehas's release workflow signs its files with: the first word
/// of a tehas release's trusted comment.
const TEHAS_PRODUCT: &str = "tehas";

/// The most entries and the most entry data [`tehas_member`] reads: a
/// release holds far fewer of each, so a gzip bomb ends in a refusal, not
/// in memory, even though the bytes carry a signature. The paths the walk
/// holds while reading are the entries' own names too: an entry's path
/// once for the rules of the paths, and once more when the entry is a
/// regular file, at most the 100 bytes of a name each time. The two caps count
/// different things, and each is named by what it bounds: the byte cap
/// holds the data of the entries, counted by the walk, and the reader
/// under the walk holds the whole stream, header blocks and padding
/// included, to the byte cap plus the framing of one 512-byte header and
/// up to 511 bytes of padding for each entry the entries cap allows, the
/// two 512-byte blocks that end an archive, and at most
/// [`TEHAS_MEMBER_PADDING_MAX`] of trailing bytes the walk drains after
/// them, refusing past them. The walk reads the
/// header blocks itself, in the raw tar format, and refuses a PAX or GNU
/// extension entry at its header, before any of its bytes are pulled: no
/// block of the tar format is ever read whole into memory.
const TEHAS_MEMBER_ENTRIES_MAX: u64 = 100_000;
const TEHAS_MEMBER_BYTES_MAX: u64 = 2 * 1024 * 1024 * 1024;

/// The most bytes the reader under the walk takes after the blocks that
/// end an archive: a tar pads its last record with zeros, 10 KiB by
/// default, and the walk drains them past the end blocks rather than
/// stop short of a gzip trailer it has not checked. The walk stops on
/// the first of the two blocks, so the drain takes the second as well,
/// and at most this many bytes past it: past the allowance the drain
/// refuses, as the annex reader does for the padding of a packed
/// release. The count is of decompressed bytes. Empty gzip members
/// after the end blocks unpack to nothing and are drained in full:
/// that drain costs time linear in the compressed input, and no memory
/// past the decoder's own buffers.
const TEHAS_MEMBER_PADDING_MAX: u64 = 1024 * 1024;

/// The member `inner` of tehas's release tarball of `tag`, its bytes read
/// from the gzip `gz` in process, as an annex's release is (the annex
/// reader in service-containers). The whole archive is walked in the raw
/// tar format: each 512-byte header block is read by the walk itself, and
/// the tar parser is never asked to process a PAX or GNU extension block.
/// An entry is refused at its header, before any of its data is read,
/// unless its bytes hold one of the two shapes the walk and a host's tar
/// read alike: the GNU magic, or the POSIX pair of the magic `ustar` and
/// the version `00` with an empty prefix field. The header's checksum
/// field must hold one to seven octal digits, optional leading spaces
/// then NULs and spaces to the end, and their value must equal the sum
/// of the block with that field read as spaces. The size field must be
/// octal digits alone, one to eleven of them, optional leading spaces
/// then NULs and spaces to the end, with no sign and no base 256.
/// The mode, uid, gid and mtime fields must hold the same shape, of at
/// most the seven or eleven octal digits their field leaves room for,
/// though the walk has no use for their values.
/// A directory must declare no data. The only types read are the regular
/// file (`0`) and the directory (`5`): a PAX header, a GNU long name or
/// long link, a GNU sparse file, a link, the old format's NUL type byte
/// and every other type are refused on sight. An entry's name is the
/// 100-byte name field of its header, ended at its first NUL; bytes
/// behind that NUL are refused as a second name. A regular file whose
/// name ends in `/` is refused; a directory's name may end in `/`. The
/// walk is refused unless every entry is `tehas-<tag>` or under
/// `tehas-<tag>/`, and holds no empty, `.` or `..` part and no leading
/// `/`. No two entries may share a path once its trailing slash is taken
/// off, so no second copy can stand where the one read was checked, and
/// no regular file may stand on the path another entry needs as a
/// directory, whether it was read first or last. A
/// stream that ends inside an entry's data or padding is refused, and
/// the decompressed stream is read to its end, so a gzip stream whose
/// trailer does not hold is refused as well. The data of the entries
/// counts toward the byte cap, and the reader under
/// the walk holds the whole stream to the cap plus the framing one header
/// and its padding per allowed entry: the bytes an entry makes the walk
/// hold are its own, bounded by `max` at the member, and its name, at
/// most 100 bytes, held once for the rules of the paths and once more
/// when the entry is a regular file. The one regular file at
/// `tehas-<tag>/<inner>` is
/// returned; it is refused missing, as a directory, or over `max` bytes.
/// The refusal of a type is a plain sentence naming the type and the
/// entry's header name. A refusal of a header's shape, of a size field
/// the walk cannot read, of a checksum field the walk cannot read, of a
/// mode, uid, gid or mtime field the walk cannot read, of a
/// second name, of a path, of a duplicate, of a regular file standing on
/// the path another entry needs as a directory, and of a stream that
/// ends inside an entry names the tarball and the entry's header name. The
/// cap refusal names the tarball and both caps and no entry, the
/// refusal that a header's checksum does not equal the sum and the
/// refusal of more trailing bytes than a release may carry name the
/// tarball alone, and the refusals of the member's absence and over-size
/// name the member path as asked for.
pub fn tehas_member(
    gz: impl std::io::Read,
    tag: &str,
    inner: &str,
    max: u64,
) -> Result<Vec<u8>, String> {
    tehas_member_capped(
        gz,
        tag,
        inner,
        max,
        TEHAS_MEMBER_ENTRIES_MAX,
        TEHAS_MEMBER_BYTES_MAX,
    )
}

/// [`tehas_member`] with the caps given, so the laws of the caps can run
/// on small archives: the public one passes the constants. The walk reads
/// every 512-byte block itself, in the raw tar format, so the tar parser
/// never processes a PAX or GNU extension block and none is ever read
/// whole: an entry of any type the walk does not read is refused at its
/// header, before a byte of its block is pulled from the stream. The
/// reader under the walk refuses the stream once it has yielded
/// `bytes_max` plus the framing the tar format adds around the bytes
/// themselves: one 512-byte header and up to 511 bytes of padding for
/// each entry the `entries_max` cap allows, the two 512-byte blocks that
/// end an archive, and at most the [`TEHAS_MEMBER_PADDING_MAX`] the walk
/// drains after them, refusing the stream past that allowance, so a
/// gzip trailer that does not hold and trailing bytes that decompress
/// as no member are refused too. The data of the entries
/// counts toward `bytes_max` in the walk; the framing above it is what
/// the reader allows on top.
fn tehas_member_capped(
    gz: impl std::io::Read,
    tag: &str,
    inner: &str,
    max: u64,
    entries_max: u64,
    bytes_max: u64,
) -> Result<Vec<u8>, String> {
    let name = tehas_tarball(tag);
    let top = format!("tehas-{tag}");
    let member = format!("{top}/{inner}");
    let mut found: Option<Vec<u8>> = None;
    let mut on = |e: ReleaseEntry<'_>| {
        if e.path != member {
            return Ok(());
        }
        if e.dir {
            return Err(EntryRefusal::Say(format!(
                "{name}: {:?} is {}, not a regular file",
                e.shown,
                member_kind(b'5')
            )));
        }
        let too_big = || format!("{name}: {inner} is more than the {max} bytes it may be");
        if e.size > max {
            return Err(EntryRefusal::Say(too_big()));
        }
        // The header names the bytes the entry holds, and the check
        // above holds them to `max`, so this read fills the buffer or
        // the stream ended inside the entry's data.
        let mut bytes = vec![0u8; e.size as usize];
        let mut got = 0;
        while got < bytes.len() {
            match e.bytes.read(&mut bytes[got..]) {
                Ok(0) => return Err(EntryRefusal::Say(ends_inside(&name, e.shown))),
                Ok(n) => got += n,
                Err(err) => return Err(EntryRefusal::Unreadable(err)),
            }
        }
        found = Some(bytes);
        Ok(())
    };
    walk_entries(
        gz,
        &name,
        Some(&top),
        Caps {
            entries_max,
            bytes_max,
            member_max: None,
            member: Some(&member),
        },
        &mut on,
    )?;
    found.ok_or_else(|| format!("{name} holds no {member}"))
}

/// An industry release's most entries and most decompressed bytes, and
/// the most bytes one member may hold: a release packs far fewer of each,
/// so a gzip bomb ends in a refusal and not in memory, even though the
/// bytes carry a signature. A member over [`INDUSTRY_MEMBER_MAX`] is
/// refused naming the member.
pub const INDUSTRY_RELEASE_ENTRIES_MAX: u64 = 2000;
pub const INDUSTRY_RELEASE_BYTES_MAX: u64 = 512 * 1024 * 1024;
pub const INDUSTRY_MEMBER_MAX: u64 = 128 * 1024 * 1024;

/// One entry of a release as the shared walk hands it to the caller, its
/// bytes still on the stream: `path` is the entry's plain path, with the
/// top folder inside it when the package has one, `shown` is its header
/// name for refusals, `dir` says a directory (whose `size` is 0 and whose
/// `bytes` yield nothing), `mode` is the permission bits of the header's
/// mode field as the tarball gives them (setuid, setgid and sticky
/// included: the caller decides what it keeps), and `bytes` yields the
/// entry's data, at most `size` of them, the walk taking the rest when
/// the caller leaves any.
pub struct ReleaseEntry<'a> {
    pub path: &'a str,
    pub shown: &'a str,
    pub dir: bool,
    pub mode: u32,
    pub size: u64,
    pub bytes: &'a mut dyn std::io::Read,
}

/// Why the caller refused the entry the walk handed it: its own sentence,
/// or the io error the stream answered under its read, which the walk
/// turns into the words it keeps for such streams.
pub enum EntryRefusal {
    Say(String),
    Unreadable(std::io::Error),
}

/// The walk of industry's release tarball named `tarball`, its gzip bytes
/// read from `gz`, every member handed to `on_entry` as it is read: the
/// whole package is never in memory, and no member is held beyond the
/// bytes the caller reads as it goes. `top` is [`top_folder`] of the tag
/// when the package has one top folder; `None` is the flat shape, whose
/// names are still plain and still held to the caps. The refusals are the
/// ones [`tehas_member`] keeps, told of the tarball by name; a member
/// over [`INDUSTRY_MEMBER_MAX`] is refused naming the member.
pub fn walk_release<G, F>(
    gz: G,
    tarball: &str,
    top: Option<&str>,
    mut on_entry: F,
) -> Result<(), String>
where
    G: std::io::Read,
    F: FnMut(ReleaseEntry<'_>) -> Result<(), EntryRefusal>,
{
    walk_entries(
        gz,
        tarball,
        top,
        Caps {
            entries_max: INDUSTRY_RELEASE_ENTRIES_MAX,
            bytes_max: INDUSTRY_RELEASE_BYTES_MAX,
            member_max: Some(INDUSTRY_MEMBER_MAX),
            member: None,
        },
        &mut on_entry,
    )
}

/// The one strict walk, shared by [`tehas_member`] and [`walk_release`]:
/// never a second one. It reads every 512-byte block itself, in the raw
/// tar format, under the rules [`tehas_member`]'s page names, and hands
/// each entry to the caller as it is read. `top` is the one top folder
/// every entry must stand under, `None` for the flat shape with no top
/// (whose names are still plain and within the caps); `member`, when
/// given, names the path the caller is bound to take whole: the walk
/// holds no size check ahead of it that the caller does not make itself.
/// `member_max`, when given, bounds every member and is refused naming
/// the member. The reader under the walk refuses the stream once it has
/// yielded `bytes_max` plus the framing the tar format adds around the
/// bytes themselves, exactly as [`tehas_member`]'s page says.
/// The caps one walk holds to: the entries and total bytes the archive
/// may unpack to, the bytes one member may hold when the caller bounds
/// every member, and the one path the caller is bound to take whole.
struct Caps<'a> {
    entries_max: u64,
    bytes_max: u64,
    member_max: Option<u64>,
    member: Option<&'a str>,
}

fn walk_entries<G, F>(
    gz: G,
    name: &str,
    top: Option<&str>,
    caps: Caps<'_>,
    on_entry: &mut F,
) -> Result<(), String>
where
    G: std::io::Read,
    F: FnMut(ReleaseEntry<'_>) -> Result<(), EntryRefusal>,
{
    use std::io::Read as _;
    let Caps {
        entries_max,
        bytes_max,
        member_max,
        member,
    } = caps;
    let blown = std::rc::Rc::new(std::cell::Cell::new(false));
    let unreadable = |e: std::io::Error| {
        if blown.get() {
            member_bomb(name, bytes_max, entries_max)
        } else {
            format!("{name} does not read as a gzip tarball: {e}")
        }
    };
    let framing = entries_max.saturating_mul(1024) + 2 * 512 + TEHAS_MEMBER_PADDING_MAX;
    let mut stream = Counting {
        gz: flate2::read::MultiGzDecoder::new(gz),
        read: 0,
        max: bytes_max.saturating_add(framing),
        blown: blown.clone(),
    };
    // Paths held already, files and directories alike, each without its
    // trailing slash: no two entries may share one, so every later lookup
    // reads the one file that was checked. The set is ordered so a path
    // can be asked whether any entry was read under it, by a lookup on
    // the paths themselves: the walk stores no prefixes of a name, so
    // what an entry makes it hold is its own bytes alone.
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    // The paths read as regular files: they hold the rule that no
    // regular file stands on the path another entry needs as a
    // directory, weighed against each entry's ancestors as it is read.
    let mut files: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut entries = 0u64;
    let mut unpacked = 0u64;
    let mut block = [0u8; 512];
    loop {
        match read_block(&mut stream, &mut block).map_err(unreadable)? {
            Block::End => break,
            Block::Header if block.iter().all(|b| *b == 0) => break,
            Block::Header => {}
        }
        entries += 1;
        if entries > entries_max || unpacked > bytes_max {
            return Err(member_bomb(name, bytes_max, entries_max));
        }
        // The name is the 100-byte name field of the header, ended at its
        // first NUL: the walk takes no name from anywhere else, and no
        // block it refused counts as one. Bytes behind the NUL are a
        // second name, which a host's tar may read where this reader
        // would not see it.
        let field = &block[0..100];
        let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
        let shown = String::from_utf8_lossy(&field[..end]).into_owned();
        // The checksum field is read by the walk alone, under the same
        // grammar as the size field. A field outside it is one where a
        // host's tar reads no checksum from the field, declares the
        // header garbage, and moves to the very next block, which puts
        // the two readers out of step on where the entries stand; a
        // shape the walk cannot read but a host's tar reads a sum from
        // is refused too, the walk being the stricter reader. The
        // digits must also equal the sum of the block with the field
        // itself read as spaces.
        let given = checksum_field(&block).ok_or_else(|| checksum_refusal(name, &shown))?;
        if given != header_sum(&block) {
            return Err(unreadable(std::io::Error::other(
                "a header's checksum does not hold",
            )));
        }
        // Every numeric field of the header is read and checked, even
        // the ones the walk has no use for. GNU tar 1.35 does not skip
        // a header over an unreadable mode, uid, gid or mtime: it keeps
        // the entry, uses its size, and either reports the bad field
        // and exits non zero or reads a number of its own from the
        // field and exits 0. The walk refuses every such form on sight,
        // because no tar writes one for a release, and is the stricter
        // reader rather than an out-of-step one. The size and the
        // checksum are read by their own rules, above and at the entry,
        // under the same grammar of [`octal_digits`]. Some forms those
        // rules cannot read are the desync class: from a checksum of
        // spaces alone, a checksum with a non-octal digit such as 8 or a
        // letter among its digits, digits followed by a byte such as X
        // before the terminator, or a size with a letter among its
        // digits, a host's tar reads no number, declares the header
        // garbage and moves to the very next block. From the forms it
        // does read a number from it lists the entry as it lists a clean
        // one: a leading NUL or carriage return before the digits, bytes
        // after the terminator, the base 256 spelling of a small size,
        // and a correct checksum spelled in eight octal digits with no
        // room left for its terminator. The walk refuses all of these as
        // the stricter reader.
        // The mode is the one of these fields the walk hands on: its
        // permission bits go to the caller, which judges them itself.
        let Some(mode) = header_number(&block[100..108], 7) else {
            return Err(numeric_refusal(name, &shown, "mode"));
        };
        for (at, len, digits_max, field) in [
            (108usize, 8usize, 7usize, "uid"),
            (116, 8, 7, "gid"),
            (136, 12, 11, "mtime"),
        ] {
            if header_number(&block[at..at + len], digits_max).is_none() {
                return Err(numeric_refusal(name, &shown, field));
            }
        }
        // The type is refused on sight, before a byte of the entry's data
        // is pulled from the stream: a regular file is type `0` and a
        // directory is type `5`, no other byte. The old format's NUL type
        // byte is refused like every other type, one rule for all of
        // them: the header-shape rule below already refuses the old
        // format, which carries no magic, so nothing is read under it. A
        // PAX header (`x` and `g`), a GNU long name or long link (`L` and
        // `K`), a GNU sparse file (`S`), a link and every other type
        // never reach the walk as an entry at all.
        let kind = block[156];
        if kind != b'0' && kind != b'5' {
            return Err(format!(
                "{name}: {shown:?} is {}, not a regular file or directory",
                member_kind(kind)
            ));
        }
        // The walk reads exactly two header shapes: the GNU magic, the
        // eight bytes `ustar` two spaces NUL, and the POSIX pair, the
        // magic `ustar` NUL with the version `00`. GNU tar joins the
        // prefix field onto the name whenever the magic reads ustar,
        // whatever the version bytes say, while the walk names an entry
        // by its 100 byte name field alone: a POSIX header that is not
        // the exact pair, or that carries a prefix, is a header the two
        // readers could name differently, so it is refused here. Under
        // the GNU magic the bytes at 345 are the GNU time and device
        // fields, not a name, and nothing is checked in them.
        let magic = &block[257..265];
        if magic != &b"ustar  \0"[..] {
            if block[257..262] != *b"ustar" || block[262] != 0 {
                return Err(format!(
                    "{name}: {shown:?} carries a magic other than ustar's: the walk \
                     reads the POSIX pair and the GNU magic, no other"
                ));
            }
            if block[263..265] != *b"00" {
                return Err(format!(
                    "{name}: {shown:?} carries a ustar version other than 00: the \
                     walk reads the POSIX pair and the GNU magic, no other"
                ));
            }
            if block[345..500].iter().any(|b| *b != 0) {
                return Err(format!(
                    "{name}: {shown:?} carries a non-empty prefix field: a host's \
                     tar joins a prefix onto the name, and the walk reads only the \
                     100 byte name field. One name per entry."
                ));
            }
        }
        if field[end..].iter().any(|b| *b != 0) {
            return Err(format!(
                "{name}: {shown:?} holds a NUL byte in its name field with bytes \
                 behind it: one name per entry, and a host's tar may read the bytes \
                 behind the NUL as a second name"
            ));
        }
        let text = String::from_utf8(field[..end].to_vec())
            .map_err(|_| format!("{name}: {shown:?} is not a path a release may hold"))?;
        // A regular file whose name ends in `/` is what a host's tar
        // extracts as a directory, so the bytes checked there would stand
        // for no file. A directory may end in `/`.
        if kind != b'5' && text.ends_with('/') {
            return Err(format!(
                "{name}: {shown:?} is a regular file whose name ends in /: a host's \
                 tar extracts it as a directory, and the bytes checked would not \
                 stand for a file"
            ));
        }
        let plain = text.strip_suffix('/').unwrap_or(&text);
        // The rules of a plain path hold with a top or without one; the
        // top folder, when the package has one, is the one place under
        // which every entry stands.
        let under = match top {
            Some(top) => plain == top || plain.strip_prefix(&format!("{top}/")).is_some(),
            None => true,
        };
        if !under
            || !plain
                .split('/')
                .all(|c| !c.is_empty() && c != "." && c != "..")
        {
            let outside = match top {
                Some(top) => format!(
                    "{name}: {shown:?} is not a plain path under {top}/: every entry is \
                     {top} or under it, with no empty part, no . part, no .. part and no \
                     leading /"
                ),
                None => format!(
                    "{name}: {shown:?} is not a plain path: no entry holds an empty part, \
                     a . part, a .. part or a leading /"
                ),
            };
            return Err(outside);
        }
        if !seen.insert(plain.to_owned()) {
            return Err(format!(
                "{name} holds {shown:?} twice: no two entries share a path, whether a \
                 file or a directory"
            ));
        }
        // No regular file may stand on the path another entry needs as a
        // directory: a host's tar stops with 'Not a directory' where the
        // path leads through a file, and an archive its host cannot
        // unpack is not one this walk vouches for. Both orders count.
        for anc in ancestors(plain) {
            if files.contains(anc) {
                return Err(format!(
                    "{name}: {shown:?} stands under {anc:?}, which the walk read as \
                     a regular file: a host's tar cannot open a path through a file"
                ));
            }
        }
        if kind != b'5' {
            // A regular file may not stand on a path the walk read
            // entries under already: ask the ordered paths whether the
            // first one at or under this path plus a slash really
            // starts under it.
            let under = format!("{plain}/");
            if seen
                .range(under.clone()..)
                .next()
                .is_some_and(|k| k.starts_with(&under))
            {
                return Err(format!(
                    "{name}: {shown:?} is a regular file the walk read entries under \
                     already: a host's tar cannot unpack those through a file"
                ));
            }
            files.insert(plain.to_owned());
        }
        let requested = member == Some(plain);
        let size = entry_size(&block, name, &shown)?;
        if !requested {
            // POSIX stores no data for a directory, and GNU tar reads no
            // data for one either: the bytes behind a directory header
            // are its next entries. A walk that skipped them would never
            // see what a host's tar unpacks there, so a directory that
            // declares data is refused on its header, before a byte
            // behind it is read.
            if kind == b'5' && size != 0 {
                return Err(format!(
                    "{name}: {shown:?} is {} holding {size} bytes: no data is stored \
                     for a directory, and a host's tar reads those bytes as the next \
                     entries",
                    member_kind(kind)
                ));
            }
            if let Some(cap) = member_max
                && size > cap
            {
                return Err(format!(
                    "{name}: {shown:?} is more than the {cap} bytes one member of a \
                     release may hold"
                ));
            }
            let left = bytes_max - unpacked;
            if size > left {
                return Err(member_bomb(name, bytes_max, entries_max));
            }
        }
        // The entry is handed over as it is read: the caller takes its
        // bytes through `entry` and the walk takes whatever the caller
        // leaves, every byte through the counting reader under it. The
        // header names the bytes the entry holds: fewer than that and
        // the stream ended inside the entry's data, the state a host's
        // tar calls an error rather than the end of an archive.
        let mut entry = EntryRead {
            stream: &mut stream,
            left: size,
        };
        let handed = on_entry(ReleaseEntry {
            path: plain,
            shown: &shown,
            dir: kind == b'5',
            mode: (mode & 0o7777) as u32,
            size,
            bytes: &mut entry,
        });
        match handed {
            Ok(()) => {}
            Err(EntryRefusal::Say(s)) => return Err(s),
            Err(EntryRefusal::Unreadable(e)) => return Err(unreadable(e)),
        }
        while entry.left > 0 {
            let mut sink = [0u8; 1024];
            match entry.read(&mut sink) {
                Ok(0) => return Err(ends_inside(name, &shown)),
                Ok(_) => {}
                Err(e) => return Err(unreadable(e)),
            }
        }
        unpacked += size;
        if !skip_padding(&mut stream, size).map_err(unreadable)? {
            return Err(ends_inside(name, &shown));
        }
    }
    // The decompressed stream is read to its end, through the same
    // counting reader: a gzip trailer whose CRC does not hold, or
    // trailing bytes that decompress as no gzip member, refuse here
    // rather than after the walk has vouched for the archive. The host's
    // gzip child checks the same trailer and exits 2. The walk stopped
    // on the first of the two blocks that end an archive, so the drain
    // takes the second as well. Past the end blocks the stream may
    // trail at most TEHAS_MEMBER_PADDING_MAX bytes: the record padding a
    // tar writes is zeros inside that allowance, it drains clean, and
    // bytes past the allowance are refused rather than drained for free.
    // The count is of decompressed bytes: empty gzip members trailing
    // the archive unpack to nothing and are drained in full, the drain
    // costing time linear in the compressed input and no memory past
    // the decoder's own buffers.
    let drained = std::io::copy(
        &mut (&mut stream).take(512 + TEHAS_MEMBER_PADDING_MAX + 1),
        &mut std::io::sink(),
    )
    .map_err(unreadable)?;
    if drained > 512 + TEHAS_MEMBER_PADDING_MAX {
        return Err(trailing_too_long(name));
    }
    Ok(())
}

/// The data of one entry as the walk hands it over: yields the entry's
/// own bytes, no more, every one through the counting reader under the
/// walk. The walk drains what the caller leaves.
struct EntryRead<'a, G> {
    stream: &'a mut Counting<G>,
    left: u64,
}

impl<G: std::io::Read> std::io::Read for EntryRead<'_, G> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = buf.len().min(self.left as usize);
        if want == 0 {
            return Ok(0);
        }
        let n = self.stream.read(&mut buf[..want])?;
        self.left -= n as u64;
        Ok(n)
    }
}

/// One 512-byte block of the walk: a header, or the clean end of the
/// stream met on a block boundary.
enum Block {
    Header,
    End,
}

/// Fill `block` from `stream`: `Block::End` only when the stream ends
/// whole, on a block boundary; an error when it ends in the middle of a
/// block, where a header was owed.
fn read_block<R: std::io::Read>(stream: &mut R, block: &mut [u8; 512]) -> std::io::Result<Block> {
    let mut got = 0;
    while got < block.len() {
        match stream.read(&mut block[got..])? {
            0 if got == 0 => return Ok(Block::End),
            0 => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the stream ends in the middle of a block",
                ));
            }
            n => got += n,
        }
    }
    Ok(Block::Header)
}

/// The bytes that pad an entry of `size` data to a 512-byte multiple,
/// read and dropped: the walk holds no bytes it does not check. Whether
/// all of them were there: false when the stream ended inside the
/// padding.
fn skip_padding<R: std::io::Read>(stream: &mut R, size: u64) -> std::io::Result<bool> {
    use std::io::Read;
    let pad = (512 - size % 512) % 512;
    let read = std::io::copy(&mut stream.take(pad), &mut std::io::sink())?;
    Ok(read == pad)
}

/// The refusal of a stream that ends inside the data or the padding of
/// the entry named by `shown`: a host's tar stops on such a stream with
/// an error, and a walk that answered `Ok` would vouch for an archive it
/// never saw the end of.
fn ends_inside(name: &str, shown: &str) -> String {
    format!("{name}: the tarball ends inside {shown:?}")
}

/// The refusal of a stream that trails more bytes after the blocks that
/// end its archive than the padding allowance the walk drains: the
/// annex reader refuses the same shape past its own allowance.
fn trailing_too_long(name: &str) -> String {
    format!(
        "{name} trails more than the {TEHAS_MEMBER_PADDING_MAX} bytes a release may \
         carry after the blocks that end it"
    )
}

/// The strict ancestors of a plain path: each prefix that ends before a
/// `/` part, the path itself excluded. The one who knows which paths an
/// entry stands under.
fn ancestors(plain: &str) -> impl Iterator<Item = &str> {
    (1..plain.len())
        .filter(move |i| plain.as_bytes()[*i] == b'/')
        .map(move |i| &plain[..i])
}

/// The octal digits of a header field: optional leading spaces, then
/// digits `0` to `7`, then only NUL and space bytes to the end of the
/// field. `None` is the refusal of a field outside that grammar: one
/// with no digits, or with a byte the tar format leaves no room for.
/// The one grammar of the numeric header fields, read by the size rule
/// and the checksum rule alike.
fn octal_digits(field: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    while field.get(at) == Some(&b' ') {
        at += 1;
    }
    let start = at;
    while field.get(at).is_some_and(|b| (b'0'..=b'7').contains(b)) {
        at += 1;
    }
    if at == start || field[at..].iter().any(|b| *b != 0 && *b != b' ') {
        return None;
    }
    Some(&field[start..at])
}

/// The value the octal digits of a field spell. `None` is a run that
/// spells no number, too large to count, and the caller refuses it.
fn octal_value(digits: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(digits).ok()?;
    u64::from_str_radix(text, 8).ok()
}

/// The value a numeric header field holds: `field` read under the
/// grammar of [`octal_digits`], of at most `digits_max` octal digits,
/// the most the field leaves room for. `None` is every other form: a
/// sign, a base 256 field, a digit past `7`, a letter, a tab, junk after
/// the digits, an all NUL field, or more digits than the field holds
/// room for. This is the reading of the mode, uid, gid and mtime
/// fields. The size field is read by [`size_field`] and the checksum
/// field by [`checksum_field`]: those two share the grammar of
/// [`octal_digits`], each with its own digit count and parse.
fn header_number(field: &[u8], digits_max: usize) -> Option<u64> {
    let digits = octal_digits(field)?;
    if digits.len() > digits_max {
        return None;
    }
    octal_value(digits)
}

/// The refusal of an entry whose mode, uid, gid or mtime field the walk
/// cannot read. The sentence names the field and the entry: the walk
/// reads these fields even where it has no use for their values, and
/// refuses on sight every form no tar writes for a release. GNU tar
/// 1.35 keeps such an entry and its size, reporting the bad field and
/// exiting non zero, or reading a number of its own from it and
/// exiting 0: the walk is the stricter reader, not an out-of-step one.
fn numeric_refusal(name: &str, shown: &str, field: &str) -> String {
    format!(
        "{name}: {shown:?} carries a {field} field the walk cannot read: the walk \
         reads octal digits alone, with no sign and no base 256; a host's tar keeps \
         the entry and its size over such a field, reporting it and exiting non \
         zero, or reading a number of its own from it and exiting 0"
    )
}

/// What the walk's reading of a 12 byte size field came to.
enum SizeField {
    /// One to eleven octal digits, and the value they hold.
    Value(u64),
    /// Octal digits past the eleven the field holds room for: a number
    /// no tar writes, so no tar of `pack`'s making carries one. A
    /// host's tar reads the same number from such a field: the walk
    /// trusts no size it cannot see a writer produce.
    TooLong,
    /// Outside the grammar of [`octal_digits`]: a sign (the obsolescent
    /// GNU base 64 form), a base 256 field (the high bit set in the
    /// first byte), a field without digits, and any byte the tar format
    /// leaves no room for. From a form a host's tar reads no number
    /// from, a letter among the digits, it declares the header garbage
    /// and moves to the very next block, which puts the two readers out
    /// of step on where the next header stands. From a form it does read
    /// a number from, a leading NUL, a carriage return, bytes after the
    /// terminator or the base 256 spelling of a small size, it lists the
    /// entry as it lists a clean one, and the walk is the stricter
    /// reader that refuses the shape.
    Unreadable,
}

/// The size of an entry, read from its 12 byte size field by the walk
/// alone, under the octal grammar above.
fn size_field(block: &[u8; 512]) -> SizeField {
    let digits = match octal_digits(&block[124..136]) {
        None => return SizeField::Unreadable,
        Some(digits) if digits.len() > 11 => return SizeField::TooLong,
        Some(digits) => digits,
    };
    match octal_value(digits) {
        Some(size) => SizeField::Value(size),
        None => SizeField::Unreadable,
    }
}

/// The size of an entry for the walk, or the refusal its size field
/// earned: the two readings of [`size_field`] each answer in their own
/// true sentence.
fn entry_size(block: &[u8; 512], name: &str, shown: &str) -> Result<u64, String> {
    match size_field(block) {
        SizeField::Value(size) => Ok(size),
        SizeField::TooLong => Err(size_too_long_refusal(name, shown)),
        SizeField::Unreadable => Err(size_refusal(name, shown)),
    }
}

/// The refusal of an entry whose size field the walk cannot read: the
/// same two true shapes as the checksum refusal, the form a host's tar
/// reads no number from and the form it reads a number from.
fn size_refusal(name: &str, shown: &str) -> String {
    format!(
        "{name}: {shown:?} carries a size field the walk cannot read: the walk reads \
         octal digits alone, with no sign and no base 256; a host's tar reads no \
         number from such a form and moves on to the next block, or reads a number \
         from it and lists the entry as it lists a clean one"
    )
}

/// The refusal of an entry whose size field holds more octal digits than
/// a tar ever writes. The sentence is true of this form: a host's tar
/// reads the same number from such a field, so it is refused as a field
/// no writer produces, not as one the two readers could weigh
/// differently.
fn size_too_long_refusal(name: &str, shown: &str) -> String {
    format!(
        "{name}: {shown:?} carries a size field the walk cannot read: the field is \
         longer than the 11 octal digits a tar writes for a size, and the walk trusts \
         no size that no writer can write"
    )
}

/// The sum of the 512-byte header with its own checksum field read as
/// spaces: the tar format's own rule for the checksum of a header.
fn header_sum(block: &[u8; 512]) -> u32 {
    let mut sum = 0u32;
    for (i, b) in block.iter().enumerate() {
        sum += if (148..156).contains(&i) {
            b' ' as u32
        } else {
            *b as u32
        };
    }
    sum
}

/// The sum the 8 byte checksum field of a header declares, read by the
/// walk alone under the grammar of [`octal_digits`], of one to seven
/// octal digits. `None` is the refusal of a field outside it: a host's
/// tar that reads no checksum from the field declares the header
/// garbage and moves on to the very next block as if the entry were
/// never there, and a host's tar that reads a sum from a shape the
/// walk cannot read reads one the walk did not compute. The walk takes
/// neither: it is the stricter reader.
fn checksum_field(block: &[u8; 512]) -> Option<u32> {
    let digits = octal_digits(&block[148..156])?;
    if digits.len() > 7 {
        return None;
    }
    let text = std::str::from_utf8(digits).ok()?;
    u32::from_str_radix(text, 8).ok()
}

/// The refusal of an entry whose checksum field the walk cannot read.
fn checksum_refusal(name: &str, shown: &str) -> String {
    format!(
        "{name}: {shown:?} carries a checksum field the walk cannot read: the walk \
         reads one to seven octal digits, with only spaces and NULs around them; a \
         host's tar reads no checksum from such a field and moves on to the next \
         block, or reads a sum from a shape the walk cannot read"
    )
}

/// The refusal of an archive that unpacks more bytes, or holds more
/// entries, than a release may.
fn member_bomb(name: &str, bytes_max: u64, entries_max: u64) -> String {
    format!(
        "{name} unpacks more than the {bytes_max} bytes or holds more than the \
         {entries_max} entries a release may"
    )
}

/// A reader that refuses the unpacked stream once `max` bytes have passed
/// through it, setting `blown` so the walk turns the error into the cap
/// refusal. The cap sits under the walk, not beside it: every header
/// block, every data byte and every padding byte the walk pulls passes
/// through here, so the walk's own counters of entries and entry data
/// have a bound on the whole stream under them.
struct Counting<G> {
    gz: G,
    read: u64,
    max: u64,
    blown: std::rc::Rc<std::cell::Cell<bool>>,
}

impl<G: std::io::Read> std::io::Read for Counting<G> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.gz.read(buf)?;
        self.read = self.read.saturating_add(n as u64);
        if self.read > self.max {
            self.blown.set(true);
            return Err(std::io::Error::other(
                "the stream unpacks more bytes than a release may hold",
            ));
        }
        Ok(n)
    }
}

/// What an entry that is neither a regular file nor a directory is, for a
/// refusal. The word names the type byte of the header, since the walk
/// reads headers itself and refuses every type it does not read.
fn member_kind(kind: u8) -> String {
    match kind {
        b'5' => "a directory".to_owned(),
        b'1' => "a hard link".to_owned(),
        b'2' => "a symbolic link".to_owned(),
        b'3' => "a character device".to_owned(),
        b'4' => "a block device".to_owned(),
        b'6' => "a fifo".to_owned(),
        b'7' => "a contiguous file".to_owned(),
        b'D' => "a GNU dump directory".to_owned(),
        b'x' => "a PAX extended header".to_owned(),
        b'g' => "a PAX global header".to_owned(),
        b'L' => "a GNU long name".to_owned(),
        b'K' => "a GNU long link".to_owned(),
        b'S' => "a GNU sparse file".to_owned(),
        b'V' => "a volume label".to_owned(),
        other => format!("an entry of type {:?}", char::from(other)),
    }
}

/// An annex's tarball for a tag and an architecture, `named` for its
/// repository, or for its program in the older form: what industry downloads
/// for `industry annex apply` (#2527 A2). The word is the registry's, so no
/// annex is named here.
pub fn annex_tarball(named: &str, tag: &str, arch: &str) -> String {
    format!("{named}-{tag}-linux-{arch}.tar.gz")
}

/// An annex's tarball, its hash and its signature.
pub fn annex_files(named: &str, tag: &str, arch: &str) -> [String; 3] {
    let t = annex_tarball(named, tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// An annex's declaration of a tag and its signature: the industry APIs and
/// versions the release needs and serves, one file per tag, not per
/// architecture, signed with the annex's key like the tarball
/// (docs/specs/2026-12-01-ui-layer.md, section 11.4).
pub fn annex_requires(named: &str, tag: &str) -> [String; 2] {
    let r = format!("{named}-{tag}-requires.json");
    [r.clone(), format!("{r}.minisig")]
}

/// `data` has the SHA-256 that `line`, the release's `<file>.sha256`, names.
/// The line must be exactly the one `sha256sum <file> > <file>.sha256`
/// writes, as industry's and Obeya's releases do: `<hex>  <file>\n`, the hex
/// 64 lowercase digits, alone. Anything else is refused, never read loosely.
pub fn sum_matches(line: &[u8], file: &str, data: &[u8]) -> Result<(), String> {
    let named = named_sum(line, file).ok_or_else(|| {
        format!(
            "{file}.sha256 is not the line sha256sum writes for {file}: 64 lowercase hex \
             digits, two spaces, the file's name and a newline, alone"
        )
    })?;
    let hex: String = Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hex.as_bytes() != named {
        return Err(format!(
            "{file}: its SHA-256 is not the one {file}.sha256 names"
        ));
    }
    Ok(())
}

/// The hex `line` names for `file`, if it is `sha256sum`'s line for it.
/// The one reader of that format: a package index line is checked with it
/// too (tehas-industry#2527), so no second one is written.
pub fn named_sum<'a>(line: &'a [u8], file: &str) -> Option<&'a [u8]> {
    let hex = line
        .strip_suffix(b"\n")?
        .strip_suffix(file.as_bytes())?
        .strip_suffix(b"  ")?;
    let is_hex = hex.len() == 64
        && hex
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b));
    is_hex.then_some(hex)
}

/// `data` is `product`'s release `file` of `tag`, signed with `key`, its
/// trusted comment `<product> <tag> <file>`: the signature is good and names
/// that file of that tag, so a signed file of another release or another
/// product is refused. An annex's recipe gives `product` the word the form of
/// its release is named for: the repository's name, or in the older form,
/// which Obeya's alone may have, the program's (tehas-app/tehas-industry#2933).
pub fn verify_signed(
    key: &str,
    data: &[u8],
    signature: &str,
    product: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    let key = PublicKey::decode(key).map_err(|e| format!("the release key: {e}"))?;
    let sig = Signature::decode(signature).map_err(|e| format!("{file}'s signature: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|e| format!("{file}: the signature does not hold: {e}"))?;
    let want = format!("{product} {tag} {file}");
    if sig.trusted_comment() != want {
        return Err(format!(
            "{file}: signed as {:?}, not as {want:?}",
            sig.trusted_comment()
        ));
    }
    Ok(())
}

/// Whether `key` reads as a minisign public key.
pub fn is_key(key: &str) -> bool {
    PublicKey::decode(key).is_ok()
}

/// `data` is industry's release `file` of `tag`, signed with `key`. The
/// rule of the tag says the shape, and with it the whole trusted comment
/// the signature must carry: `industry <tag> <file>` for the old flat
/// package of a tag before [`FIRST_NEW`], and `tehas-industry <tag>
/// <file>` for the new package of one at and past it. So Obeya's files,
/// industry's of another tag, and the other shape's file of this very
/// tag are all refused: what a tag's release is, one function says.
pub fn verify_industry(
    key: &str,
    data: &[u8],
    signature: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    let new = is_new(tag).ok_or_else(|| format!("not a release tag: {tag}"))?;
    let (word, other_shape) = if new {
        ("tehas-industry", format!("industry-{tag}-"))
    } else {
        ("industry", format!("tehas-industry-{tag}-"))
    };
    if file.starts_with(&other_shape) {
        let shape = if new { "new" } else { "old" };
        return Err(format!(
            "{file}: the release of {tag} is the {shape} package, so no file of the \
             other shape answers for it"
        ));
    }
    verify_signed(key, data, signature, word, tag, file)
}

/// The tarball of tehas `tag` in `dir`, read whole once its own checks
/// hold, as an annex's tarball is (the annex reader in
/// service-containers): the tarball is there with its `.sha256` and its
/// `.minisig`, its SHA-256 is the one the `.sha256` names, and it is
/// signed with `key` as tehas's tarball of that tag, the trusted comment
/// naming that file of that tag. What is returned is what was checked.
/// Every refusal names the file it came from.
pub fn checked_tehas_tarball(dir: &Path, key: &str, tag: &str) -> Result<Vec<u8>, String> {
    let tarball = tehas_tarball(tag);
    let sum = format!("{tarball}.sha256");
    let sig = format!("{tarball}.minisig");
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(&sum)).map_err(|e| format!("{sum}: {e}"))?;
    sum_matches(&line, &tarball, &data)?;
    let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| format!("{sig}: {e}"))?;
    verify_signed(key, &data, &signature, TEHAS_PRODUCT, tag, &tarball)?;
    Ok(data)
}

/// The seed the fixture key is made from, so a made release always signs
/// to these bytes.
#[cfg(feature = "fakes")]
const TEHAS_TEST_SEED: u8 = 7;

/// The public half of the seeded fixture key the made releases sign with:
/// the text a fetch under the `fakes` feature trusts beside the vendored
/// one, so a test can build a release without tehas's private key. The
/// same bytes [`signed_tehas_release`] returns as its key.
#[cfg(feature = "fakes")]
pub fn tehas_fixture_key() -> String {
    TestKey::from_seed(TEHAS_TEST_SEED).public_text()
}

/// tehas's release of `tag` for the tests: the tarball, its `.sha256` and
/// its `.minisig`, as the name and bytes each ships under, and the public
/// half of the key that holds them. The tarball is a real gzip tar: the
/// folder `tehas-<tag>/` and one regular file per member of `members`, a
/// member path without the top folder and its bytes. It is signed with a
/// seeded test key and the trusted comment `tehas <tag> <tarball>`, so
/// [`checked_tehas_tarball`] accepts it under the returned key, and
/// [`tehas_member`] reads its members. The other crates' tests build a
/// release through the `fakes` feature rather than carry a tarball of
/// their own (tehas-app/tehas-industry#1358).
#[cfg(feature = "fakes")]
pub fn signed_tehas_release(
    tag: &str,
    members: &[(&str, &[u8])],
) -> (Vec<(String, Vec<u8>)>, String) {
    signed_release(TEHAS_TEST_SEED, None, None, tag, members)
}

/// As [`signed_tehas_release`], signed by the seeded key of `seed`: good
/// under the key it returns and refused under another.
#[cfg(feature = "fakes")]
pub fn signed_tehas_release_of_key(
    seed: u8,
    tag: &str,
    members: &[(&str, &[u8])],
) -> (Vec<(String, Vec<u8>)>, String) {
    signed_release(seed, None, None, tag, members)
}

/// As [`signed_tehas_release`], whose signature carries `comment` as its
/// trusted comment: refused when it does not name the tarball of the tag.
#[cfg(feature = "fakes")]
pub fn signed_tehas_release_under_comment(
    comment: &str,
    tag: &str,
    members: &[(&str, &[u8])],
) -> (Vec<(String, Vec<u8>)>, String) {
    signed_release(TEHAS_TEST_SEED, Some(comment), None, tag, members)
}

/// As [`signed_tehas_release`], whose `.sha256` holds `line` where the
/// tarball's hash should be: refused unless it is that line.
#[cfg(feature = "fakes")]
pub fn signed_tehas_release_with_sum(
    line: &[u8],
    tag: &str,
    members: &[(&str, &[u8])],
) -> (Vec<(String, Vec<u8>)>, String) {
    signed_release(TEHAS_TEST_SEED, None, Some(line), tag, members)
}

#[cfg(feature = "fakes")]
fn signed_release(
    seed: u8,
    comment: Option<&str>,
    sum: Option<&[u8]>,
    tag: &str,
    members: &[(&str, &[u8])],
) -> (Vec<(String, Vec<u8>)>, String) {
    let tarball = tehas_tarball(tag);
    let data = release_tar(tag, members);
    let key = TestKey::from_seed(seed);
    let line = match sum {
        Some(line) => line.to_vec(),
        None => {
            let hex: String = Sha256::digest(&data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            format!("{hex}  {tarball}\n").into_bytes()
        }
    };
    let signed_as = comment
        .unwrap_or(&format!("{TEHAS_PRODUCT} {tag} {tarball}"))
        .to_owned();
    let signature = key.sign(&data, &signed_as);
    (
        vec![
            (tarball.clone(), data),
            (format!("{tarball}.sha256"), line),
            (format!("{tarball}.minisig"), signature.into_bytes()),
        ],
        key.public_text(),
    )
}

/// tehas's release tarball of `tag`: a gzip tar with the one top folder
/// `tehas-<tag>/` and one regular file per member, nothing else.
#[cfg(feature = "fakes")]
fn release_tar(tag: &str, members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let top = format!("tehas-{tag}");
    let mut dir_header = tar::Header::new_ustar();
    dir_header.set_entry_type(tar::EntryType::Directory);
    dir_header.set_mode(0o755);
    dir_header.set_mtime(0);
    dir_header.set_uid(0);
    dir_header.set_gid(0);
    dir_header.set_size(0);
    builder.append_data(&mut dir_header, &top, &[][..]).unwrap();
    for (inner, bytes) in members {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_size(bytes.len() as u64);
        builder
            .append_data(&mut header, format!("{top}/{inner}"), *bytes)
            .unwrap();
    }
    builder.finish().unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

/// The key a made release signs with: one made here from a fixed seed, so
/// the signed bytes are always these. Ported from the seeded signer of the
/// annex tests (service-containers' obeya laws). It is a test key alone:
/// no law verifies a made file under the vendored key, or a released file
/// under this one.
#[cfg(feature = "fakes")]
struct TestKey {
    pair: ring::signature::Ed25519KeyPair,
    key_id: [u8; 8],
}

#[cfg(feature = "fakes")]
impl TestKey {
    /// A key made from a fixed seed, its id the first bytes of its public
    /// half as minisign writes them.
    fn from_seed(seed: u8) -> TestKey {
        use ring::signature::KeyPair as _;
        let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let mut key_id = [0u8; 8];
        key_id.copy_from_slice(&pair.public_key().as_ref()[..8]);
        TestKey { pair, key_id }
    }

    /// The public half as a key file: the comment and the base64 of the
    /// algorithm, the key id and the key, as minisign writes them.
    fn public_text(&self) -> String {
        use base64::Engine as _;
        use ring::signature::KeyPair as _;
        let mut raw = Vec::new();
        raw.extend_from_slice(b"Ed");
        raw.extend_from_slice(&self.key_id);
        raw.extend_from_slice(self.pair.public_key().as_ref());
        let id: String = self.key_id.iter().map(|b| format!("{b:02X}")).collect();
        format!(
            "untrusted comment: minisign public key {id}\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(raw)
        )
    }

    /// `data` signed as tehas's release workflow signs `file` of `tag`:
    /// prehash mode, the raw signature over the blake2b-512 of the data,
    /// and the global one over it and the trusted comment, in minisign's
    /// four lines.
    fn sign(&self, data: &[u8], comment: &str) -> String {
        use base64::Engine as _;
        use blake2::{Blake2b512, Digest};
        let sig = self.pair.sign(&Blake2b512::digest(data));
        let mut raw = Vec::new();
        raw.extend_from_slice(b"ED");
        raw.extend_from_slice(&self.key_id);
        raw.extend_from_slice(sig.as_ref());
        let mut global_msg = sig.as_ref().to_vec();
        global_msg.extend_from_slice(comment.as_bytes());
        let global = self.pair.sign(&global_msg);
        format!(
            "untrusted comment: signature from a test key\n{}\ntrusted comment: \
             {comment}\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(&raw),
            base64::engine::general_purpose::STANDARD.encode(global.as_ref())
        )
    }
}

/// The laws of the two caps, through the capped reader with small caps so
/// they run in seconds, and the laws that the walk reads its own headers:
/// an extension block must be refused at its header, with no copy of it
/// ever made. The public [`tehas_member`] passes the constants; these
/// laws ask that the reader under the walk, not only the walk of the
/// entries, holds the stream.
#[cfg(test)]
mod cap_laws {
    use super::{TEHAS_INSTALLER, tehas_member_capped};
    use std::io::Write;

    const TAG: &str = "v9.9.9";

    /// One 512-byte tar header written by hand, checksum holding: the tar
    /// crate's own builder refuses the sizes these laws declare.
    fn header(path: &str, kind: u8, size: u64) -> [u8; 512] {
        let mut block = [0u8; 512];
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
    }

    /// The peak resident set of this process, in kilobytes: the laws
    /// below read it before and after the read, and refuse any growth
    /// that a whole extension block would cost.
    fn hwm_kb() -> u64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status
            .lines()
            .find(|l| l.starts_with("VmHWM:"))
            .unwrap()
            .to_owned();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    /// `n` bytes streamed into `enc`, never held whole: a run of one byte
    /// gzips away, so the laws build their large inputs in seconds.
    fn write_repeated(enc: &mut flate2::write::GzEncoder<Vec<u8>>, byte: u8, n: usize) {
        let chunk = vec![byte; 1 << 16];
        let mut left = n;
        while left > 0 {
            let k = left.min(chunk.len());
            enc.write_all(&chunk[..k]).unwrap();
            left -= k;
        }
    }

    /// An entry whose header declares more data than the byte cap, behind
    /// the member: the walk must refuse it on the header, before its data
    /// is read, and the reader under the walk must hold the stream even
    /// where the entry counters would not cut it.
    #[test]
    fn the_byte_cap_cuts_a_regular_entry_larger_than_the_cap() {
        let top = format!("tehas-{TAG}");
        let member = format!("{top}/{TEHAS_INSTALLER}");
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&header(&top, b'5', 0)).unwrap();
        enc.write_all(&header(&member, b'0', 10)).unwrap();
        write_repeated(&mut enc, b'x', 10);
        enc.write_all(&[0u8; 502]).unwrap();
        enc.write_all(&header(&format!("{top}/libexec/big.wasm"), b'0', 9 << 28))
            .unwrap();
        write_repeated(&mut enc, 0, 1 << 16);
        enc.write_all(&[0u8; 1024]).unwrap();
        let gz = enc.finish().unwrap();
        let e =
            tehas_member_capped(&gz[..], TAG, TEHAS_INSTALLER, 1 << 20, 16, 1 << 16).unwrap_err();
        assert!(e.contains("unpacks more than the 65536 bytes"), "{e}");
    }

    /// The adversarial PAX bomb: an 'x' header declaring 2.25 GiB of
    /// bytes, with sixteen MiB of zeros behind it streamed in, and caps
    /// low enough for the reader under the walk to answer in seconds. The
    /// walk reads headers itself, so it must refuse the 'x' at its header
    /// and never pull a byte of the block: the peak of this process may
    /// not move. (The old reader handed the block to the tar parser,
    /// which allocated a buffer of the declared size before the counter
    /// could cut it.)
    #[test]
    fn a_pax_extension_header_is_refused_at_its_header_and_not_in_memory() {
        let top = format!("tehas-{TAG}");
        let member = format!("{top}/{TEHAS_INSTALLER}");
        let before = hwm_kb();
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&header(&top, b'5', 0)).unwrap();
        enc.write_all(&header(&format!("{top}/PaxHeader"), b'x', 9 << 28))
            .unwrap();
        write_repeated(&mut enc, 0, 16 << 20);
        enc.write_all(&header(&member, b'0', 10)).unwrap();
        write_repeated(&mut enc, b'x', 10);
        enc.write_all(&[0u8; 502]).unwrap();
        enc.write_all(&[0u8; 1024]).unwrap();
        let gz = enc.finish().unwrap();
        let mid = hwm_kb();
        let e =
            tehas_member_capped(&gz[..], TAG, TEHAS_INSTALLER, 1 << 20, 16, 8 << 20).unwrap_err();
        let after = hwm_kb();
        assert!(e.contains("PAX extended header"), "{e}");
        assert!(e.contains("PaxHeader"), "{e}");
        assert!(
            after < mid + 4 * 1024,
            "VmHWM: {before} kB before the read, {mid} kB after building, {after} kB after"
        );
    }

    /// The reader under the walk refuses the stream once it has yielded
    /// more bytes than its bound, and tells the walk so: without this
    /// refusal the walk's own counters alone would hold the archive, and
    /// the byte they count is only the entries' data. With the bound
    /// removed from `Counting::read`, both asserts here fail: the read
    /// answers `Ok` past the bound and `blown` never lights.
    #[test]
    fn the_counting_reader_refuses_the_stream_past_its_bound() {
        use super::Counting;
        use std::io::Read;
        let blown = std::rc::Rc::new(std::cell::Cell::new(false));
        let mut reader = Counting {
            gz: std::io::Cursor::new(vec![b'x'; 64]),
            read: 0,
            max: 10,
            blown: blown.clone(),
        };
        let mut got = Vec::new();
        let e = reader.read_to_end(&mut got).unwrap_err();
        assert!(
            e.to_string().contains("more bytes than a release may hold"),
            "{e}"
        );
        assert!(blown.get(), "the walk must learn the cap was blown");
        // At the bound the reader still answers, so the bound is the
        // framing allowance itself and not a byte early.
        let mut at_bound = Counting {
            gz: std::io::Cursor::new(vec![b'x'; 10]),
            read: 0,
            max: 10,
            blown: blown.clone(),
        };
        let mut got = Vec::new();
        assert_eq!(at_bound.read_to_end(&mut got).unwrap(), 10);
    }

    /// The framing under the walk is one header block and up to 511 bytes
    /// of padding per entry the entries cap allows, the two 512-byte
    /// blocks that end an archive, and the padding allowance the walk
    /// drains after them: the reader holds `bytes_max` plus that whole
    /// stream, not the data alone. Two entries, a header's worth only and
    /// the member, pull the byte cap of 0 plus exactly that framing:
    /// 2 * 1024 + 2 * 512 + 1048576 = 1051648 bytes. The stream at the
    /// bound is read whole, and the first byte past it, the 1051649th, is
    /// refused as the cap. Set the framing term to 0 and the first assert
    /// fails: the reader blows at the member's header. Raise the reader's
    /// bound above all counting and the second fails: the over byte is
    /// read and the member is returned.
    #[test]
    fn the_framing_allowance_holds_the_stream_over_the_data_cap() {
        let top = format!("tehas-{TAG}");
        let member = format!("{top}/{TEHAS_INSTALLER}");
        // Two entries: a plain file of no bytes, and the member of `size`
        // bytes with its padding, then the two blocks that end an archive.
        let build = |size: u64| {
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&header(&format!("{top}/x"), b'0', 0))
                .unwrap();
            enc.write_all(&header(&member, b'0', size)).unwrap();
            write_repeated(&mut enc, b'x', size as usize);
            let pad = ((512 - size % 512) % 512) as usize;
            enc.write_all(&vec![0u8; pad]).unwrap();
            enc.write_all(&[0u8; 1024]).unwrap();
            enc.finish().unwrap()
        };
        // 512 + 512 + 1049600 + 0 + 512 + 512 = 1051648 bytes pulled: the
        // cap of 0 plus the framing of two entries, the end blocks and
        // the drain after them, exactly.
        let gz = build(1049600);
        assert_eq!(
            super::tehas_member_capped(&gz[..], TAG, TEHAS_INSTALLER, 1 << 21, 2, 0)
                .unwrap()
                .len(),
            1049600
        );
        // The member one block longer: the 1051649th byte, the first past
        // the reader's bound, is read by the drain and refused as the cap.
        let gz = build(1050112);
        let e =
            super::tehas_member_capped(&gz[..], TAG, TEHAS_INSTALLER, 1 << 21, 2, 0).unwrap_err();
        assert!(e.contains("unpacks more than the 0 bytes"), "{e}");
    }

    /// The second memory input: a GNU 'L' header declaring a 64 MiB long
    /// name, sixteen MiB of 'a' streamed behind it and one short regular
    /// entry. The walk must refuse the 'L' at its header, not read the
    /// name and copy it about: the peak may not move either.
    #[test]
    fn a_gnu_long_name_is_refused_at_its_header_and_not_in_memory() {
        let top = format!("tehas-{TAG}");
        let before = hwm_kb();
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&header(&top, b'5', 0)).unwrap();
        enc.write_all(&header("././@LongLink", b'L', 64 << 20))
            .unwrap();
        // The name is 64 MiB less its NUL, plus the NUL: a whole number of
        // blocks, so the next header follows its data without padding.
        write_repeated(&mut enc, b'a', (64 << 20) - 1);
        enc.write_all(b"\0").unwrap();
        enc.write_all(&header(&format!("{top}/short"), b'0', 2))
            .unwrap();
        enc.write_all(b"hi").unwrap();
        enc.write_all(&[0u8; 510]).unwrap();
        enc.write_all(&[0u8; 1024]).unwrap();
        let gz = enc.finish().unwrap();
        let mid = hwm_kb();
        let e =
            tehas_member_capped(&gz[..], TAG, TEHAS_INSTALLER, 1 << 20, 16, 16 << 20).unwrap_err();
        let after = hwm_kb();
        assert!(e.contains("GNU long name"), "{e}");
        assert!(e.contains("LongLink"), "{e}");
        assert!(
            after < mid + 8 * 1024,
            "VmHWM: {before} kB before the read, {mid} kB after building, {after} kB after"
        );
    }
}

/// The byte cap of the shared walk, run on both tops through
/// [`walk_entries`] with small caps so it answers in seconds: the walk
/// refuses the archive at the header of the entry whose data would take
/// the total past the cap, before a byte of it is read.
#[cfg(test)]
mod industry_walk_laws {
    use super::{Caps, EntryRefusal, ReleaseEntry, walk_entries};
    use std::io::Write;

    /// One 512-byte tar header written by hand, checksum holding.
    fn header(path: &str, kind: u8, size: u64) -> [u8; 512] {
        let mut block = [0u8; 512];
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
    }

    #[test]
    fn the_byte_cap_cuts_the_stream_over_the_total_over_both_tops() {
        for top in [Some("tehas-industry-v9.9.9"), None] {
            let at = |p: &str| match top {
                Some(t) => format!("{t}/{p}"),
                None => p.to_owned(),
            };
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&header(&at("bin/industry"), b'0', 10))
                .unwrap();
            enc.write_all(b"x---------").unwrap();
            enc.write_all(&[0u8; 502]).unwrap();
            // The next member declares more than the byte cap, under the
            // member cap: the walk refuses at its header.
            enc.write_all(&header(&at("bin/big"), b'0', 16 << 20))
                .unwrap();
            enc.write_all(&[0u8; 1024]).unwrap();
            let gz = enc.finish().unwrap();
            let mut on = |e: ReleaseEntry<'_>| {
                let mut sink = Vec::new();
                std::io::Read::read_to_end(e.bytes, &mut sink).map_err(EntryRefusal::Unreadable)?;
                Ok(())
            };
            let e = walk_entries(
                &gz[..],
                "the release",
                top,
                Caps {
                    entries_max: 16,
                    bytes_max: 1 << 16,
                    member_max: Some(16 << 20),
                    member: None,
                },
                &mut on,
            )
            .unwrap_err();
            assert!(e.contains("unpacks more than the 65536 bytes"), "{e}");
        }
    }
}
