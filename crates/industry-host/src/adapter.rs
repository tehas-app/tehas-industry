//! The adapter hosts of an industry machine: the pinned program, the
//! certificates, the rows file, the records, and the units.
//!
//! One host program per row, run by systemd under its own user. Root's
//! `init --units-only` stands all of this up through [`sync`], and nothing
//! else starts or restarts a host: the words are always systemctl's.
//!
//! The program is the factory's own released adapter, taken only whole from
//! the pinned files: the folder holds exactly them, each a plain file with
//! no link followed, and each is hashed on the copy that will run against
//! the pin compiled into this program. The rows file is written whole and
//! renamed into place; keys it does not know are refused, never kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use provision::create::{Runner, Step};
use provision::layout::Layout;
use settings::Settings;
use settings::view::Named;
use settings::view::{Place, listener_of, rows};

/// The name the release carries the adapter's files under at the top of
/// the package: one uncompressed tar, so a host of 2.1, which puts in
/// place every top-level file named `industry-` and lower-case words,
/// carries them as one file.
pub const ADAPTER_FILES: &str = "industry-adapter-files";

/// The rules the adapter hosts stand by are provision's one copy, called
/// here and by the workshop's container alike: the certificate making and
/// renewal, the pin shape and the one run shift, and the rules a rows
/// file must pass. These names stand here as the machine's own words, so
/// every caller keeps asking them of this module.
pub use provision::{
    ADAPTER_PIN, CertSpec, FactoryPin, Listener, Pin, RowEntry, RowsDoc, ensure_cert, parse_pin,
    parse_rows, read_rows, render_rows, rows_file, shift_pins, spki,
};

/// Whether a factory's tag is of the 2.2 line or later, pre-releases and
/// all: provision's one answer, which the create and the upgrade ask too.
pub use provision::create::crosses_2_2;

/// Where the adapter's folders live under a layout's root.
fn at(l: &Layout, path: &str) -> PathBuf {
    l.root.join(path)
}

/// The base folder of the adapter's installed files.
pub fn lib(l: &Layout) -> PathBuf {
    at(l, "usr/local/lib/industry")
}

/// The program folder of one pinned release: it holds exactly the pinned
/// members, keyed by the release's tag so the old one stays for a rollback.
pub fn program_dir(l: &Layout, tag: &str) -> PathBuf {
    lib(l).join("adapter").join(tag)
}

/// The folder of the rows file and of the rows' client files.
pub fn etc(l: &Layout) -> PathBuf {
    at(l, "etc/industry/adapter")
}

/// The client pair of one row.
pub fn cert_dir(l: &Layout, id: &str) -> PathBuf {
    etc(l).join(id)
}

/// The folder the operator keeps one factory's client certificate and key
/// in. Industry reads the pair there and does nothing else: no file in it
/// is industry's to make, change or remove ([`unnamed_pairs`]).
pub fn upstream_dir(l: &Layout, factory: &str) -> PathBuf {
    upstream_base(l).join(factory)
}

/// The operator's folder of each factory's client files.
pub fn upstream_base(l: &Layout) -> PathBuf {
    at(l, "etc/industry/upstream")
}

/// The folders of the operator's client files that hold something while the
/// settings `s` name no `adapter_client_cert` for their factory, by the
/// factory's name; with no settings, every one that holds something. What is
/// in one is a pair that a release from v2.2.0-alpha.5 up to v2.2.1, or a
/// candidate of v2.2.2, made, or the operator's, and no mark tells the two
/// apart: those releases made a certificate of their own over an operator's
/// key too.
pub fn unnamed_pairs(l: &Layout, s: Option<&Settings>) -> Result<Vec<(String, PathBuf)>, String> {
    let base = upstream_base(l);
    let unread = |e: std::io::Error| format!("{}: {e}", base.display());
    let folders = match std::fs::read_dir(&base) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        folders => folders.map_err(unread)?,
    };
    let mut out = Vec::new();
    for folder in folders {
        let at = folder.map_err(unread)?.path();
        let Some(factory) = at.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let named = s
            .and_then(|s| s.factories.get(&factory))
            .is_some_and(|f| f.adapter_client_cert.is_some());
        // A folder that cannot be listed may hold a key: it is named too.
        let empty = std::fs::read_dir(&at).is_ok_and(|mut inside| inside.next().is_none());
        if !named && !empty {
            out.push((factory, at));
        }
    }
    out.sort();
    Ok(out)
}

/// Whether `adapter_spki` of `factory` names the key of the client files in
/// `folder`, so that a release that pins these files itself fails on it
/// ([`provision::check_rows`]). Those releases pin them for a factory of 2.2
/// without an app of its own alone. An error where the key does not read.
pub fn key_named(
    r: &impl Runner,
    s: &Settings,
    factory: &str,
    folder: &Path,
) -> Result<bool, String> {
    let mut s = s.clone();
    s.factories.retain(|name, f| {
        let pinned = crosses_2_2(&f.tag) && f.app.is_none();
        name == factory && pinned && !f.adapter_spki.is_empty()
    });
    let stands = |file: &&str| folder.join(file).exists();
    if s.factories.is_empty() || !["client.pem", "client.key"].iter().any(stands) {
        return Ok(false);
    }
    let pin = spki(r, &folder.join("client.pem"))?.ok_or("client.pem is not there")?;
    // What that release writes of these files in its rows file.
    let factory = factory.to_owned();
    let factories = vec![FactoryPin {
        factory,
        spki: vec![pin],
    }];
    let rows = RowsDoc {
        factories,
        ..RowsDoc::default()
    };
    Ok(provision::check_rows(&rows, &s).is_err())
}

/// The folder holding each row's socket folder.
pub fn tehas_home(l: &Layout) -> PathBuf {
    at(l, "var/lib/tehas")
}

/// The folder holding each host's one-line record.
pub fn instances_base(l: &Layout) -> PathBuf {
    at(l, "etc/tehas/instances")
}

/// The socket folder of one row: the five sockets the host binds.
pub fn sock_dir(l: &Layout, id: &str) -> PathBuf {
    tehas_home(l).join(id).join("sock")
}

/// The folder of one row's sockets' parent.
pub fn row_home(l: &Layout, id: &str) -> PathBuf {
    at(l, "var/lib/tehas").join(id)
}

/// The home one row's record names: the line in
/// `/etc/tehas/instances/<id>`, which the host's own files live under.
pub fn instance_home(l: &Layout, id: &str) -> PathBuf {
    at(l, "var/lib/industry/adapter").join(id)
}

/// There while the pinned files were put in place and the hosts that run
/// have not been told: a run that ends waiting for a person tells them
/// nothing, and the next one finds the files already standing.
pub fn hosts_stale(l: &Layout) -> PathBuf {
    at(l, "etc/industry/adapter-stale")
}

/// The record of one host: one line, the absolute path of its folder.
pub fn instance_record(l: &Layout, id: &str) -> PathBuf {
    at(l, "etc/tehas/instances").join(id)
}

/// Whether the folder at `dir` holds exactly the pinned members, each a
/// plain file, no link, with the hash its pin names.
pub fn folder_holds(dir: &Path, pin: &Pin) -> bool {
    if std::fs::read_dir(dir).is_err() {
        return false;
    }
    let mut seen: Vec<String> = Vec::new();
    for (member, hash) in &pin.files {
        let at = dir.join(member);
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            return false;
        };
        if !meta.is_file() {
            return false;
        }
        let Ok(bytes) = std::fs::read(&at) else {
            return false;
        };
        if sha256_hex(&bytes) != *hash {
            return false;
        }
        seen.push(member.clone());
    }
    // Nothing else may stand in the folder: walk it and check every file
    // is a pinned member, no link anywhere.
    let mut stack = vec![dir.to_path_buf()];
    while let Some(top) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&top) else {
            return false;
        };
        for e in entries.flatten() {
            let meta = match std::fs::symlink_metadata(e.path()) {
                Ok(m) => m,
                Err(_) => return false,
            };
            if meta.is_dir() {
                stack.push(e.path());
            } else if !meta.is_file() {
                return false;
            } else {
                let rel = match e.path().strip_prefix(dir) {
                    Ok(r) => r.display().to_string(),
                    Err(_) => return false,
                };
                if !seen.contains(&rel) {
                    return false;
                }
            }
        }
    }
    true
}

/// The mode the pinned `member` is put in place with: the adapter hosts' own
/// users read each file, and run those that are programs.
fn member_mode(member: &str) -> u32 {
    if member.ends_with(".wasm") || member.ends_with(".json") {
        0o644
    } else {
        0o755
    }
}

/// The members in `dir` that not everybody can read, or run where it is a
/// program, each with the mode that lets them: of its bits for reading, writing
/// and running none is taken, and none that makes it run as its owner is kept.
fn shut_members(dir: &Path, pin: &Pin) -> Result<Vec<(PathBuf, u32)>, String> {
    use std::os::unix::fs::PermissionsExt;
    let mut shut = Vec::new();
    for member in pin.files.keys() {
        let at = dir.join(member);
        let meta = std::fs::symlink_metadata(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        let (mode, all) = (
            meta.permissions().mode() & 0o7777,
            member_mode(member) & 0o555,
        );
        if mode & all != all || mode & 0o7000 != 0 {
            shut.push((at, mode & 0o777 | all));
        }
    }
    Ok(shut)
}

/// Whether everybody can read every pinned member and run each program: a
/// folder can hold the pinned bytes and still answer [`folder_holds`], yet
/// a program that its host's user cannot start is no program.
fn folder_endures(dir: &Path, pin: &Pin) -> bool {
    shut_members(dir, pin).is_ok_and(|shut| shut.is_empty())
}

/// Open the folders the adapter hosts' users go through to the program of
/// `pin`, whatever mode an earlier run left them with. They are industry's own,
/// from `/usr/local/lib/industry` down; what is not a folder there, a link
/// too, is left as it is.
pub fn open_program_folders(l: &Layout, pin: &Pin) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = program_dir(l, &pin.tag);
    let mut own: BTreeSet<PathBuf> = [lib(l), lib(l).join("adapter")].into();
    for member in pin.files.keys() {
        let at = dir.join(member);
        let above = at.ancestors().skip(1);
        own.extend(
            above
                .take_while(|p| p.starts_with(&dir))
                .map(Path::to_owned),
        );
    }
    for at in own {
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            continue;
        };
        let mode = meta.permissions().mode() & 0o7777;
        if meta.is_dir() && mode & 0o055 != 0o055 {
            std::fs::set_permissions(&at, PermissionsExt::from_mode(mode | 0o055))
                .map_err(|e| format!("{}: {e}", at.display()))?;
        }
    }
    Ok(())
}

/// Stand the program folder of the pinned release, taking the members from
/// `src` when given (the package's `adapter/` folder or its adapter tar), else from
/// what this host keeps ([`members_here`]). True when the folder was made
/// anew, or files of it opened. A folder that already holds exactly the pinned
/// files is left, but for the modes its hosts' users need; with
/// no good folder and no source the run says what to do instead.
/// `own_tag` is the tag of the release the running program is, when its
/// caller knows it.
pub fn place_program(
    l: &Layout,
    pin: &Pin,
    src: Option<&Path>,
    own_tag: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let dir = program_dir(l, &pin.tag);
    if folder_holds(&dir, pin) {
        let shut = shut_members(&dir, pin)?;
        // Through a link at the folder's own place no mode is changed.
        if shut.is_empty() || std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
            for (at, mode) in &shut {
                std::fs::set_permissions(at, std::os::unix::fs::PermissionsExt::from_mode(*mode))
                    .map_err(|e| format!("{}: {e}", at.display()))?;
                say(&format!(
                    "{}: its mode is put right for the adapter hosts",
                    at.display()
                ));
            }
            return Ok(!shut.is_empty());
        }
    }
    let members: BTreeMap<String, Vec<u8>> = match src {
        Some(from) => {
            // A plain file is the release's own adapter tar.
            let meta = std::fs::symlink_metadata(from).map_err(|e| format!("{from:?}: {e}"))?;
            if meta.is_file() {
                let bytes = std::fs::read(from).map_err(|e| format!("{from:?}: {e}"))?;
                untar_plain(&bytes)?
            } else {
                read_members(from, pin)?
            }
        }
        None => match members_here(l, pin, own_tag)? {
            Some(members) => members,
            // The release's own paths put its files here: a host whose
            // init runs before them says so and lets each row answer for
            // itself, the check naming those that do not.
            None => {
                say(&format!(
                    "{}: no adapter files here yet; install this release with its own install script or with bootstrap",
                    l.bin().join(ADAPTER_FILES).display()
                ));
                return Ok(false);
            }
        },
    };
    check_members(&members, pin)?;
    let fresh = dir.with_extension("new");
    let _ = std::fs::remove_dir_all(&fresh);
    for (member, bytes) in &members {
        let at = fresh.join(member);
        if let Some(p) = at.parent() {
            files::make_open_folders(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
        // Hash on the copy that will run, not on the bytes that came in.
        let back = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        if sha256_hex(&back) != pin.files[member] {
            let _ = std::fs::remove_dir_all(&fresh);
            return Err(format!("{}: its hash is not the pin's", at.display()));
        }
        std::fs::set_permissions(
            &at,
            std::os::unix::fs::PermissionsExt::from_mode(member_mode(member)),
        )
        .map_err(|e| format!("{}: {e}", at.display()))?;
    }
    put_in_place(&fresh, &dir, members.keys(), to_disk)?;
    say(&format!(
        "{}: the pinned adapter program, hashed where it runs",
        dir.display()
    ));
    Ok(true)
}

/// The folder `fresh`, which holds `members`, put at `dir`: all of it on the disk
/// before it takes its place, and its name after. `to_disk` writes out one file or folder.
fn put_in_place<'a>(
    fresh: &Path,
    dir: &Path,
    members: impl Iterator<Item = &'a String>,
    to_disk: impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    write_out(fresh, members, &to_disk)?;
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let parent = dir.parent().unwrap_or(dir);
    files::make_open_folders(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    std::fs::rename(fresh, dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    write_names(dir, &to_disk)
}

fn to_disk(at: &Path) -> std::io::Result<()> {
    std::fs::File::open(at)?.sync_all()
}

/// Each of `members` in `dir`, then the folders they are in, written out by `to_disk`.
fn write_out<'a>(
    dir: &Path,
    members: impl Iterator<Item = &'a String>,
    to_disk: &impl Fn(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let written = |at: &Path| to_disk(at).map_err(|e| format!("{}: {e}", at.display()));
    let mut folders = BTreeSet::from([dir.to_owned()]);
    for member in members {
        written(&dir.join(member))?;
        let inside = Path::new(member).ancestors().skip(1);
        folders.extend(inside.map(|f| dir.join(f)));
    }
    folders.iter().rev().try_for_each(|f| written(f))
}

/// The folders above `dir` written out by `to_disk`, up to the one that industry's own
/// is in: a run that stands the first adapter makes them too.
fn write_names(dir: &Path, to_disk: &impl Fn(&Path) -> std::io::Result<()>) -> Result<(), String> {
    let mut above = dir.ancestors().skip(1).take(3);
    above.try_for_each(|at| to_disk(at).map_err(|e| format!("{}: {e}", at.display())))
}

/// The pinned members from the files this host keeps, read whole: the
/// installer folder of the running release's own tag first, then the flat
/// tar in the programs folder. The tar may be an older release's: a 2.1
/// upgrade puts it there and never takes it away. So one that does not
/// answer the pin is passed over where the folder answers. `None` when
/// neither is there; where what is there does not answer, the error names
/// each, for a person to look at.
fn members_here(
    l: &Layout,
    pin: &Pin,
    own_tag: Option<&str>,
) -> Result<Option<BTreeMap<String, Vec<u8>>>, String> {
    let mut refused = Vec::new();
    let folder = own_tag
        .map(|t| program_dir(l, t))
        .filter(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir()));
    if let Some(folder) = folder {
        match read_members(&folder, pin).and_then(|m| check_members(&m, pin).map(|()| m)) {
            Ok(members) => return Ok(Some(members)),
            Err(e) => refused.push(format!("{}: {e}", folder.display())),
        }
    }
    match flat_members(l, pin) {
        Some(Ok(members)) => return Ok(Some(members)),
        Some(Err(e)) => refused.push(e),
        None => {}
    }
    if refused.is_empty() {
        Ok(None)
    } else {
        Err(refused.join("\n"))
    }
}

/// The members of the flat tar in the programs folder, where one stands
/// there, or why it does not answer the pin, naming it.
fn flat_members(l: &Layout, pin: &Pin) -> Option<Result<BTreeMap<String, Vec<u8>>, String>> {
    let tar = l.bin().join(ADAPTER_FILES);
    let read = match std::fs::read(&tar) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        read => read.map_err(|e| e.to_string()),
    };
    Some(
        read.and_then(|bytes| untar_plain(&bytes))
            .and_then(|m| check_members(&m, pin).map(|()| m))
            .map_err(|e| format!("{}: {e}", tar.display())),
    )
}

/// The pinned members read from a folder, each a plain file and no link.
fn read_members(from: &Path, pin: &Pin) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut out = BTreeMap::new();
    for member in pin.files.keys() {
        let at = from.join(member);
        let meta = std::fs::symlink_metadata(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        if !meta.is_file() {
            return Err(format!("{}: not a plain file", at.display()));
        }
        out.insert(
            member.clone(),
            std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?,
        );
    }
    Ok(out)
}

/// The members must hold exactly the pinned files: none missing, none
/// extra, and each its pin's hash.
fn check_members(members: &BTreeMap<String, Vec<u8>>, pin: &Pin) -> Result<(), String> {
    for member in pin.files.keys() {
        if !members.contains_key(member) {
            return Err(format!("the adapter source has no {member}"));
        }
    }
    for (member, bytes) in members {
        if !pin.files.contains_key(member) {
            return Err(format!(
                "the adapter source has {member}, which the pin does not name"
            ));
        }
        if sha256_hex(bytes) != pin.files[member] {
            return Err(format!("{member}: its hash is not the pin's"));
        }
    }
    Ok(())
}

/// The regular files of an uncompressed tar, by path: plain files and
/// folders only, no link of any kind, no path that leaves the folder, and
/// every header checked. Anything else refuses the whole tar.
fn untar_plain(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut out = BTreeMap::new();
    let mut at = 0usize;
    loop {
        if at + 512 > bytes.len() {
            return Err("the adapter tar ends inside a header".to_owned());
        }
        let block = &bytes[at..at + 512];
        if block.iter().all(|b| *b == 0) {
            return Ok(out);
        }
        if !header_sum_holds(block) {
            return Err("the adapter tar has a header whose checksum does not hold".to_owned());
        }
        let name_field = &block[0..100];
        let end = name_field.iter().position(|b| *b == 0).unwrap_or(100);
        let name = String::from_utf8(name_field[..end].to_vec())
            .map_err(|_| "the adapter tar holds a name that is not text".to_owned())?;
        let kind = block[156];
        let size = octal(&block[124..136]).ok_or("the adapter tar has a size it cannot read")?;
        let pad = (512 - size % 512) % 512;
        let data_end = at + 512 + size as usize;
        if data_end + pad as usize > bytes.len() {
            return Err(format!("the adapter tar ends inside {name:?}"));
        }
        match kind {
            b'0' | 0 => {
                let clean = name
                    .split('/')
                    .all(|c| !c.is_empty() && c != "." && c != ".." && !name.starts_with('/'));
                if !clean {
                    return Err(format!("the adapter tar holds the path {name:?}"));
                }
                out.insert(name, bytes[at + 512..data_end].to_vec());
            }
            b'5' => {}
            _ => {
                return Err(format!(
                    "the adapter tar holds {name:?}, which is no plain file"
                ));
            }
        }
        at = data_end + pad as usize;
    }
}

/// The tar header's own checksum rule: the sum of the block with the
/// checksum field read as spaces.
fn header_sum_holds(block: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, b) in block.iter().take(512).enumerate() {
        sum += if (148..156).contains(&i) {
            b' ' as u32
        } else {
            *b as u32
        };
    }
    let field = &block[148..156];
    let digits: Vec<u8> = field
        .iter()
        .copied()
        .take_while(|b| b.is_ascii_digit())
        .collect();
    let given = u32::from_str_radix(&String::from_utf8_lossy(&digits), 8).unwrap_or(u32::MAX);
    given == sum
}

/// An octal tar field: digits 0 to 7, spaces and NULs around.
fn octal(field: &[u8]) -> Option<u64> {
    let digits: Vec<u8> = field
        .iter()
        .copied()
        .skip_while(|b| *b == b' ' || *b == 0)
        .take_while(|b| (b'0'..=b'7').contains(b))
        .collect();
    if digits.is_empty() {
        return None;
    }
    let rest_ok = field
        .iter()
        .skip_while(|b| **b == b' ' || **b == 0)
        .skip(digits.len())
        .all(|b| *b == b' ' || *b == 0);
    if !rest_ok {
        return None;
    }
    u64::from_str_radix(&String::from_utf8_lossy(&digits), 8).ok()
}

/// The hex of the SHA-256 of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The pins of a listener whose certificate `[gateway]` names: the server
/// keys the load read from `adapter_cert` and `adapter_cert_next`.
fn hex32(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a run of [`sync`] says: whether anything changed, and the rows
/// that failed.
#[derive(Debug, Default)]
pub struct Sync {
    pub changed: bool,
    pub failures: Vec<String>,
    /// The systemd words to say after `daemon-reload`: what to say, and
    /// the command, its program first.
    pub actions: Vec<(String, Vec<String>)>,
    /// The paths of rows that are gone, to take away once their units are
    /// disabled.
    pub cleanup: Vec<PathBuf>,
}

/// The settings repository's `owner/name` from its git URL: the last two
/// path segments, with a trailing `.git` and slash left out.
pub fn settings_repo(url: &str) -> Result<String, String> {
    let cut = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = cut.rsplit(['/', ':']).take(2).collect();
    if parts.len() != 2 {
        return Err(format!(
            "{url:?} names no settings repository of owner/name"
        ));
    }
    let name = format!("{}/{}", parts[1], parts[0]);
    if !queue::login::is_repo(&name) {
        return Err(format!(
            "{url:?} names no settings repository of owner/name"
        ));
    }
    Ok(name)
}

/// Take the installer folder of the running release's own tag away, once
/// the folder of the pin stands, holds the pinned bytes and ends its
/// members runnable: the init read the adapter files from the installer
/// folder to stand that folder, and its work there is done. Only where
/// the two are not one folder: a release that pins a factory of its own
/// name has its installer folder BE the folder of the pin, and that one
/// stays while the units run on it. This is the sweep the upgrade may not
/// make: the old program cannot know the new release's pin, and would
/// take the folder the units run on. True when a folder was taken away.
pub fn take_installer_folder_away(l: &Layout, own_tag: &str, pin: &Pin) -> bool {
    installer_folder_away(l, own_tag, pin, &to_disk)
}

fn installer_folder_away(
    l: &Layout,
    own_tag: &str,
    pin: &Pin,
    to_disk: &impl Fn(&Path) -> std::io::Result<()>,
) -> bool {
    let installer = program_dir(l, own_tag);
    let home = program_dir(l, &pin.tag);
    if installer == home || !installer.exists() || !stands_for_good(&home, pin, to_disk) {
        return false;
    }
    std::fs::remove_dir_all(&installer).is_ok()
}

/// Whether the folder of the pin stands, answers the pin, ends its members runnable and
/// is on the disk. What it reads like comes from memory, so it is written out here,
/// whoever put it there: with its source gone, a power cut would else leave the host
/// no adapter program at all. Where it cannot be written out, the source stays.
fn stands_for_good(
    home: &Path,
    pin: &Pin,
    to_disk: &impl Fn(&Path) -> std::io::Result<()>,
) -> bool {
    folder_holds(home, pin)
        && folder_endures(home, pin)
        && write_out(home, pin.files.keys(), to_disk).is_ok()
        && write_names(home, to_disk).is_ok()
}

/// The sweep the upgrade may not make, made by the one who knows both
/// folders: once the folder of the pin stands, answers the pin and ends its
/// members runnable, what stood it has served its turn. That is the
/// installer folder of the running release's own tag
/// ([`take_installer_folder_away`]) and the flat tar of this release, which
/// 2.1 puts in the programs folder and neither reads nor takes away. A tar
/// that does not answer the pin is another release's: an upgrade whose
/// check fails may put that release back, so it stays until the upgrade has
/// settled. True when a source was taken away.
pub fn sweep_sources(l: &Layout, pin: &Pin, own_tag: Option<&str>) -> bool {
    sweep(l, pin, own_tag, &to_disk)
}

fn sweep(
    l: &Layout,
    pin: &Pin,
    own_tag: Option<&str>,
    to_disk: &impl Fn(&Path) -> std::io::Result<()>,
) -> bool {
    let mut swept = own_tag.is_some_and(|tag| installer_folder_away(l, tag, pin, to_disk));
    let home = program_dir(l, &pin.tag);
    if matches!(flat_members(l, pin), Some(Ok(_))) && stands_for_good(&home, pin, to_disk) {
        swept |= std::fs::remove_file(l.bin().join(ADAPTER_FILES)).is_ok();
    }
    swept
}

/// Stand the adapter hosts of these settings up, on the program's folder
/// that `init` placed before ([`place_program`]): the users, the
/// certificates, the directories and records, the rows file, the units, and
/// then systemd's word on each row. A row that fails is said and does not
/// stop the others.
pub fn sync<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    named: &Named,
    pin: &Pin,
    own_tag: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<Sync, String> {
    let mut out = Sync::default();
    // The program's files are new under the hosts that run: each is
    // restarted below, though its unit may read the same.
    let placed = hosts_stale(l).exists();
    let swept = sweep_sources(l, pin, own_tag);
    out.changed |= placed || swept;
    let host_rows = rows(s, Place::Host, named).map_err(|e| format!("the rows: {e}"))?;
    let (name, port, address) = listener_of(s);
    // The address a host is told to reach: the name, and the port when it
    // is not the https one.
    let host = if port == 443 {
        name.clone()
    } else {
        format!("{name}:{port}")
    };
    let login_uid = uid_of(r, l)?;
    match provision::stand_rows_folder(l) {
        Ok(line) => line.iter().for_each(|line| say(line)),
        Err(e) => out.failures.push(e),
    }
    let had = read_rows(l)?;

    // One user per row, named as the factory's own bootstrap names it. The
    // sockets' group is the caller's own: the industry user, so a new row
    // needs no new group and a running program reaches it without a
    // restart.
    let ids: Vec<String> = host_rows.iter().map(|x| x.id.as_str().to_owned()).collect();
    for id in &ids {
        let user = format!("tehas-ad-{id}");
        if !r
            .ask("id", std::slice::from_ref(&user))
            .is_ok_and(|o| o.ok())
        {
            let add = vec![
                "--system".to_owned(),
                "--no-create-home".to_owned(),
                "--home-dir".to_owned(),
                "/nonexistent".to_owned(),
                "--shell".to_owned(),
                provision::layout::SHELL.to_owned(),
                "--user-group".to_owned(),
                user.clone(),
            ];
            let o = r.ask("useradd", &add).map_err(|e| format!("{user}: {e}"))?;
            if !o.ok() {
                out.failures.push(format!("{user}: {}", o.stderr));
            }
            out.changed = true;
        }
    }

    // Certificates.
    let listener_dir = etc(l);
    let operator_cert = s
        .gateway
        .as_ref()
        .filter(|g| g.adapter_cert.is_some() && g.adapter_cert_key.is_some())
        .and_then(|g| g.adapter_cert.clone());
    let mut listener_spki: Vec<String> = had
        .as_ref()
        .map(|h| h.listener.spki.clone())
        .unwrap_or_default();
    // True when this run made the industry's own listener certificate anew:
    // the gateway holds the old bytes until it is made to serve the new.
    let mut listener_made = false;
    if let Some(cert) = operator_cert.as_ref() {
        // The file is the operator's, never industry's to write. Its bytes
        // are only asked: one line names what it lacks, and the sync goes
        // on without it.
        let asked = provision::cert_names(&cert.display().to_string(), &name);
        if !r.ask("sh", &["-c".to_owned(), asked]).is_ok_and(|o| o.ok()) {
            out.failures.push(format!(
                "{}: its certificate names no subject alternative name for {name}",
                cert.display()
            ));
        }
        listener_spki = s
            .gateway
            .as_ref()
            .map(|g| g.adapter_server_spki.iter().map(hex32).collect())
            .unwrap_or_default();
    } else {
        let renewed = ensure_cert(r, &listener_dir, &CertSpec::listener(&name), say)?;
        if let Some(pin_now) = spki(r, &listener_dir.join("listener.pem"))? {
            listener_spki = shift_pins(&listener_spki, &pin_now);
        }
        out.changed |= renewed;
        listener_made = renewed;
    }
    // Rows whose certificate or unit changed this run are restarted; the
    // others are left alone.
    let mut touch: BTreeMap<String, bool> = BTreeMap::new();
    let mut row_spki: BTreeMap<String, Vec<String>> = had
        .as_ref()
        .map(|h| {
            h.rows
                .iter()
                .map(|x| (x.id.clone(), x.spki.clone()))
                .collect()
        })
        .unwrap_or_default();
    for row in &host_rows {
        let id = row.id.as_str();
        let renewed = match ensure_cert(r, &cert_dir(l, id), &CertSpec::client(id), say) {
            Ok(renewed) => renewed,
            Err(e) => {
                out.failures.push(e);
                continue;
            }
        };
        let pin_now = match spki(r, &cert_dir(l, id).join("client.pem")) {
            Ok(p) => p,
            Err(e) => {
                out.failures.push(e);
                continue;
            }
        };
        let have = row_spki.get(id).cloned().unwrap_or_default();
        let Some(pin_now) = pin_now else {
            // No certificate to read a pin from: the row keeps what it had.
            row_spki.insert(id.to_owned(), have);
            out.changed |= renewed;
            continue;
        };
        let now = shift_pins(&have, &pin_now);
        if now != have {
            *touch.entry(id.to_owned()).or_default() = true;
        }
        row_spki.insert(id.to_owned(), now);
        out.changed |= renewed;
    }
    // The releases from v2.2.0-alpha.5 up to v2.2.1, and the candidates of
    // v2.2.2, kept a client pair for each factory of 2.2 that names none, in
    // the operator's own folder, and could not tell it from a pair of the operator's
    // (tehas-app/tehas-industry#3271). Nothing used it, so industry makes
    // none: the pins those releases wrote leave the rows file, and every
    // file stays, since nothing says whose it is.
    let dropped: Vec<FactoryPin> = had.iter().flat_map(|h| h.factories.clone()).collect();

    // Directories and records.
    for id in &ids {
        let home = row_home(l, id);
        for step in [
            Step::new(
                &format!("the row folder of {id}"),
                "install",
                vec![
                    "-d".into(),
                    "-m".into(),
                    "0755".into(),
                    "-o".into(),
                    "root".into(),
                    home.display().to_string(),
                ],
            ),
            Step::new(
                &format!("the sockets of {id}"),
                "install",
                vec![
                    "-d".into(),
                    "-m".into(),
                    "2750".into(),
                    "-o".into(),
                    format!("tehas-ad-{id}"),
                    "-g".into(),
                    provision::layout::USER.to_owned(),
                    sock_dir(l, id).display().to_string(),
                ],
            ),
        ] {
            let line = step
                .line()
                .ok_or("a directory step without a line")?
                .clone();
            let o = r
                .ask(line.program, &line.args)
                .map_err(|e| format!("{}: {e}", step.what))?;
            if !o.ok() {
                out.failures.push(format!("{}: {}", step.what, o.stderr));
            }
        }
        let record = instance_record(l, id);
        if let Some(p) = record.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        let line = format!("{}\n", instance_home(l, id).display());
        if std::fs::read_to_string(&record).ok().as_deref() != Some(&line) {
            std::fs::write(&record, &line).map_err(|e| format!("{}: {e}", record.display()))?;
            std::fs::set_permissions(&record, std::os::unix::fs::PermissionsExt::from_mode(0o644))
                .map_err(|e| format!("{}: {e}", record.display()))?;
            out.changed = true;
        }
    }

    // The rows file, whole. The rows' units dial by these same listener
    // pins, new first with the old beside after a renewal; the rows' own
    // client pins stand in the entries below alone.
    let unit_pins = listener_spki.clone();
    let mut doc = RowsDoc {
        listener: Listener {
            name: name.clone(),
            port,
            addresses: vec![address.clone()],
            spki: listener_spki,
        },
        also: Vec::new(),
        rows: host_rows
            .iter()
            .map(|x| RowEntry {
                id: x.id.as_str().to_owned(),
                place: x.place.word().to_owned(),
                repository: x.repository.clone(),
                spki: row_spki.get(x.id.as_str()).cloned().unwrap_or_default(),
            })
            .collect(),
        factories: Vec::new(),
    };
    // The workshop's rows are `workshop create`'s to write, and their pins
    // are in the container: each one that still stands is kept, from the
    // file as it is under the lock. A container that is not there has no
    // row, but one made since the question has pins of its own, so only
    // what was read before the question goes. The host's own entries come
    // first: a row of the workshop that clashes with one is left out, so
    // the container cannot hold them up.
    let before: Vec<RowEntry> = had
        .map(|h| h.rows)
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.place == Place::Workshop.word())
        .collect();
    let away =
        !before.is_empty() && matches!(service_containers::workshop::has_container(r), Ok(false));
    let shown =
        provision::workshop_rows(s, named.settings, say).map_err(|e| format!("the rows: {e}"))?;
    let mut left = Vec::new();
    provision::change_rows(l, s, |standing| {
        for row in standing.map(|d| d.rows).unwrap_or_default() {
            if row.place != Place::Workshop.word() {
                continue;
            }
            let Some(x) = shown.iter().find(|x| x.id.as_str() == row.id) else {
                left.push(format!(
                    "{}: the workshop's row is taken out: the settings give it none",
                    row.repository
                ));
                continue;
            };
            let repository = x.repository.clone();
            if away && before.contains(&row) {
                left.push(format!(
                    "{repository}: the workshop's row is taken out: its container is gone"
                ));
                continue;
            }
            doc.rows.push(RowEntry {
                repository: repository.clone(),
                ..row
            });
            if let Err(e) = provision::check_rows(&doc, s) {
                doc.rows.pop();
                left.push(format!(
                    "{repository}: the workshop's row is taken out: {e}"
                ));
            }
        }
        Ok(doc)
    })?;
    out.changed |= !left.is_empty();
    left.iter().for_each(|line| say(line));
    // Said once the file is written, so a run cut before it says it again.
    out.changed |= !dropped.is_empty();
    for FactoryPin { factory, spki } in &dropped {
        let stands = s.factories.get(factory);
        if stands.is_some_and(|f| f.adapter_client_cert.is_some()) {
            continue;
        }
        let at = upstream_dir(l, factory);
        // A factory that shows the gateway the key of a pin that goes here,
        // and not one the settings name, is refused from now on.
        let cut = stands.is_some_and(|f| {
            let named: Vec<String> = f.adapter_spki.iter().map(hex32).collect();
            spki.iter().any(|pin| !named.contains(pin))
        });
        let then = if cut {
            format!(
                ". If {factory} still goes through the gateway with a key its settings named \
                 before, the gateway refuses it from now on. Bring it onto the key of the \
                 adapter's app: where its tag moved, run sudo industry factory upgrade \
                 {factory}; else drain it, wait until no cycle runs, run sudo industry factory \
                 create {factory}, and undrain it"
            )
        } else {
            String::new()
        };
        say(&format!(
            "{factory}: industry does not use the files in {}, which no adapter_client_cert names, \
             and leaves them as they are{then}",
            at.display()
        ));
    }

    // The units, one per row, each with its drop-in. The credential host is
    // gone: a machine that still carries its unit loses it below, beside
    // the rows that are gone, where the scan of the units folder finds it.
    let lib = lib(l).display().to_string();
    let mut want: BTreeMap<String, String> = BTreeMap::new();
    let mut rows_text = Vec::new();
    for row in &host_rows {
        let id = row.id.as_str();
        let extra_env: Vec<String> = if row.files {
            vec!["Environment=TEHAS_ADAPTER_FOR=files".to_owned()]
        } else {
            Vec::new()
        };
        for (name, text) in provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id,
            repo: &row.repository,
            lib: &lib,
            tag: &pin.tag,
            login_uid,
            listener: &host,
            pins: &unit_pins,
            listener_addresses: std::slice::from_ref(&address),
            extra_env: &extra_env,
            extra_paths: &[],
        }) {
            want.insert(name.clone(), text.clone());
            rows_text.push((name, text));
        }
    }
    // A row whose unit file stands already and changes is restarted; one
    // whose file is written for the first time is new, and systemd is told
    // to enable and start it.
    // While the pinned program is not here, as after an upgrade that was
    // cut, a unit whose own program is stays as it is: the pull would end
    // the host with nothing to start in its place.
    let program = program_dir(l, &pin.tag).join("tehas-adapter");
    let waits = |id: &str| {
        let unit = std::fs::read_to_string(l.units().join(adapter_unit_name(id)));
        let runs = unit.ok().and_then(|text| {
            let line = text.lines().find_map(|e| e.strip_prefix("ExecStart="))?;
            Some(PathBuf::from(line))
        });
        !program.is_file() && runs.is_some_and(|p| p != program && p.is_file())
    };
    let waiting: Vec<&String> = ids.iter().filter(|id| waits(id)).collect();
    for id in &waiting {
        say(&format!(
            "{}: stays on the program it runs, since {} is not here yet",
            adapter_unit_name(id),
            program.display()
        ));
    }
    let mut fresh: Vec<String> = Vec::new();
    for (name, text) in &rows_text {
        if row_id_of_unit(name).is_some_and(|id| waiting.iter().any(|w| *w == id)) {
            continue;
        }
        let at = l.units().join(name);
        let stood = at.exists();
        let changed = if stood {
            // Where this run does not come to the restart, the next one does.
            put_marked(&mut || put(&hosts_stale(l), "").map(drop), &at, text)?
        } else {
            put(&at, text)?
        };
        out.changed |= changed;
        if let Some(id) = row_id_of_unit(name) {
            if !stood && name.ends_with(".service") {
                fresh.push(id.to_owned());
            } else if changed {
                *touch.entry(id.to_owned()).or_default() = true;
            }
        }
    }

    // Rows gone from the settings lose their unit, their key and their
    // sockets; rows new are enabled and started; rows whose unit,
    // certificate or program changed are restarted.
    let wanted: Vec<String> = want
        .keys()
        .filter_map(|n| row_id_of_unit(n))
        .map(str::to_owned)
        .collect();
    let mut gone: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(l.units()).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(rest) = name.strip_prefix("industry-adapter@") else {
            continue;
        };
        let Some(id) = rest
            .strip_suffix(".service")
            .or_else(|| rest.strip_suffix(".service.d"))
        else {
            continue;
        };
        if !id.is_empty() && !wanted.iter().any(|w| w == id) && !gone.iter().any(|g| g == id) {
            gone.push(id.to_owned());
        }
    }
    for id in &gone {
        out.actions.push((
            format!("{}: no row speaks for it any more", adapter_unit_name(id)),
            systemctl("disable", &["--now"], &adapter_unit_name(id)),
        ));
        for p in [
            l.units().join(adapter_unit_name(id)),
            l.units().join(format!("{}.d", adapter_unit_name(id))),
            cert_dir(l, id),
            row_home(l, id),
        ] {
            out.cleanup.push(p);
        }
        out.changed = true;
    }
    // The order of a renewal: the certificate made again, the rows file
    // written, then the listener made to serve the new certificate, and
    // only then the rows. The pin stays the same across a renewal from the
    // same key, so the rows file may stand equal byte for byte and the row
    // rules alone never move the listener, which would answer with the old
    // bytes until it reloads: this is the turn that bites, so it stands in
    // the plan before the rows', even on a run where nothing else moves.
    if listener_made {
        out.actions.push((
            format!("{GATEWAY}: the listener certificate stands again, its turn to serve it"),
            systemctl("try-restart", &[], GATEWAY),
        ));
    }
    for row in &host_rows {
        let id = row.id.as_str();
        let unit = adapter_unit_name(id);
        let enabled = {
            let probe = systemctl("is-enabled", &["--quiet"], &unit);
            r.ask(&probe[0], &probe[1..]).is_ok_and(|o| o.ok())
        };
        let (verb, flags, what): (&str, &[&str], String) =
            if !enabled || fresh.iter().any(|f| f == id) {
                ("enable", &["--now"], format!("enable and start {unit}"))
            } else if placed || touch.get(id).is_some_and(|t| *t) {
                ("try-restart", &[], format!("restart {unit}"))
            } else {
                continue;
            };
        out.actions.push((what, systemctl(verb, flags, &unit)));
    }
    Ok(out)
}

/// The gateway's unit: the listener it serves reads its certificate only at
/// its start, so a made-again certificate asks this turn (`sync`).
const GATEWAY: &str = "industry-gateway.service";

/// Run what [`sync`] planned, after systemd has read the units: each
/// enable, restart and disable in turn. A row that fails is said and does
/// not stop the others; the failures are returned with the rest.
pub fn sync_start<R: Runner>(r: &R, out: &mut Sync, say: &mut impl FnMut(&str)) {
    for (what, cmd) in out.actions.clone() {
        say(&what);
        match r.ask(&cmd[0], &cmd[1..]) {
            Ok(o) if o.ok() => {}
            Ok(o) => out.failures.push(format!("{what}: {}", o.stderr.trim())),
            Err(e) => out.failures.push(format!("{what}: {e}")),
        }
    }
    out.actions.clear();
    for p in std::mem::take(&mut out.cleanup) {
        let _ = std::fs::remove_dir_all(&p);
    }
}

/// The uid of the `industry` user, which every host admits as a peer.
/// `id` answers it; where the question cannot be answered, the owner of
/// the host's folder stands in, which a host `init` made is that user too.
fn uid_of(r: &impl Runner, l: &Layout) -> Result<u32, String> {
    if let Ok(o) = r.ask("id", &["-u".to_owned(), provision::layout::USER.to_owned()])
        && o.ok()
    {
        let said = String::from_utf8_lossy(&o.stdout).trim().to_owned();
        if let Ok(uid) = said.parse() {
            return Ok(uid);
        }
    }
    std::fs::metadata(&l.root)
        .map(|m| {
            use std::os::unix::fs::MetadataExt;
            m.uid()
        })
        .map_err(|e| {
            format!(
                "{}: {e}: {} has no known uid",
                l.root.display(),
                provision::layout::USER
            )
        })
}

/// The unit name of one row.
pub fn adapter_unit_name(id: &str) -> String {
    provision::layout::adapter_unit_name(id)
}

use super::machine::put_marked;
use service_containers::names::put;

/// Whether a socket answers: someone has bound it. The check opens every
/// row this way and says which do not answer.
pub fn answers(path: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(path).is_ok()
}

/// The row one unit or drop-in file belongs to: the identifier between
/// `industry-adapter@` and `.service`, None for any other name.
pub fn row_id_of_unit(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("industry-adapter@")?;
    let id = rest
        .strip_suffix(".service")
        .or_else(|| rest.strip_suffix(".service.d/zzzz-tehas.conf"))?;
    (!id.is_empty()).then_some(id)
}

/// The units of the host's adapter hosts whose files stand, by name and
/// in order: every row's, whatever the settings name now.
pub fn host_units(l: &Layout) -> Vec<String> {
    let mut units: Vec<String> = std::fs::read_dir(l.units())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".service") && row_id_of_unit(n).is_some())
        .collect();
    units.sort();
    units
}

/// The units of the workshop's adapter hosts that the host's own rows file
/// names, in its order: `workshop create` keeps the workshop's rows there
/// beside the host's, so the host can name them when the container cannot
/// be asked. None when the file does not read or names no workshop row.
pub fn workshop_units(l: &Layout) -> Option<Vec<String>> {
    let units: Vec<String> = read_rows(l)
        .ok()
        .flatten()?
        .rows
        .into_iter()
        .filter(|row| row.place == Place::Workshop.word() && provision::is_row_id(&row.id))
        .map(|row| format!("industry-adapter@{}.service", row.id))
        .collect();
    (!units.is_empty()).then_some(units)
}

/// `systemctl <verb> <flags> <unit>`, owned, so it can stand in a plan
/// until systemd is told: the words are the owner's.
fn systemctl(verb: &str, flags: &[&str], unit: &str) -> Vec<String> {
    argv_owners::systemd_argv(verb, flags, unit)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{ADAPTER_FILES, parse_pin, program_dir, put_in_place, sha256_hex, sweep};
    use provision::layout::Layout;
    use std::cell::RefCell;

    #[test]
    fn a_placed_folder_is_on_the_disk_before_it_takes_its_place_and_its_name_after() {
        let d = testing::TestDir::new("industry-adapter-to-disk");
        let (fresh, dir) = (
            d.join("lib/own/adapter/v1.new"),
            d.join("lib/own/adapter/v1"),
        );
        let members = ["program".to_owned(), "kit/bin/tool".to_owned()];
        std::fs::create_dir_all(fresh.join("kit/bin")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old"), "old").unwrap();
        for m in &members {
            std::fs::write(fresh.join(m), "new").unwrap();
        }
        // What was written out, and whether the old folder still stood then.
        let out = RefCell::new(Vec::new());
        put_in_place(&fresh, &dir, members.iter(), |at| {
            let at = at
                .strip_prefix(d.join("lib"))
                .unwrap()
                .display()
                .to_string();
            out.borrow_mut().push((at, dir.join("old").exists()));
            Ok(())
        })
        .unwrap();
        let before = ["program", "kit/bin/tool", "kit/bin", "kit", ""];
        let before = before.map(|f| {
            format!("own/adapter/v1.new/{f}")
                .trim_end_matches('/')
                .to_owned()
        });
        let after = ["own/adapter", "own", ""].map(|f| (f.to_owned(), false));
        let mut want: Vec<(String, bool)> = before.map(|f| (f, true)).to_vec();
        want.extend(after);
        assert_eq!(out.into_inner(), want);
        assert_eq!(std::fs::read(dir.join("kit/bin/tool")).unwrap(), b"new");

        // A folder that cannot be written out does not take the place of one that stands.
        std::fs::create_dir_all(&fresh).unwrap();
        let none = std::iter::empty();
        let full = |_: &std::path::Path| Err(std::io::Error::other("no room"));
        put_in_place(&fresh, &dir, none, full).unwrap_err();
        assert!(dir.join("program").exists());
    }

    /// A folder that a run before left whole in memory alone is written out before its
    /// source goes, and where that fails the source stays.
    #[test]
    fn a_source_goes_only_behind_a_folder_that_is_on_the_disk() {
        use std::os::unix::fs::PermissionsExt;
        let d = testing::TestDir::new("industry-adapter-sweep");
        let l = Layout::under(&d);
        let sum = sha256_hex(b"it");
        let pin = parse_pin(&format!("tag v2\nfile {sum} libexec/tehas-adapter\n")).unwrap();
        let member = pin.files.keys().next().unwrap().clone();
        let (home, installer) = (program_dir(&l, "v2"), program_dir(&l, "v1"));
        let flat = l.bin().join(ADAPTER_FILES);
        for folder in [&home, &installer] {
            let at = folder.join(&member);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, "it").unwrap();
            std::fs::set_permissions(&at, PermissionsExt::from_mode(0o755)).unwrap();
        }
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_ustar();
        header.set_size(2);
        header.set_mode(0o755);
        tar.append_data(&mut header, &member, &b"it"[..]).unwrap();
        std::fs::create_dir_all(l.bin()).unwrap();
        std::fs::write(&flat, tar.into_inner().unwrap()).unwrap();

        let full = |_: &std::path::Path| Err(std::io::Error::other("no room"));
        assert!(!sweep(&l, &pin, Some("v1"), &full));
        assert!(installer.exists() && flat.exists(), "a source went");

        // What was written out while each source was still there.
        let out = RefCell::new([Vec::new(), Vec::new()]);
        let note = |at: &std::path::Path| {
            for (i, source) in [&installer, &flat].into_iter().enumerate() {
                if source.exists() {
                    out.borrow_mut()[i].push(at.to_owned());
                }
            }
            Ok(())
        };
        assert!(sweep(&l, &pin, Some("v1"), &note));
        assert!(!installer.exists() && !flat.exists(), "a source stayed");
        let above = home.ancestors().take(4).map(|f| f.to_owned());
        for want in above.chain([home.join(&member)]) {
            let out = out.borrow();
            assert!(out.iter().all(|o| o.contains(&want)), "{want:?}: {out:#?}");
        }
    }
}
