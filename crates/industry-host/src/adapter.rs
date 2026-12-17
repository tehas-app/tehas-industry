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
use settings::view::{Place, RowId, credential_row, row_id, rows};

/// The pin compiled into this program: the tehas release its tag names,
/// and the hash of each member of that release's adapter folder. Written
/// by `cargo xtask tehas adapter <tag>` after the release's signature was
/// checked; never edited by hand.
pub const ADAPTER_PIN: &str = include_str!("../../../vendor/tehas-adapter.pin");

/// The name the release carries the adapter's files under at the top of
/// the package: one uncompressed tar, so a host of 2.1, which puts in
/// place every top-level file named `industry-` and lower-case words,
/// carries them as one file.
pub const ADAPTER_FILES: &str = "industry-adapter-files";

/// A certificate made by root lasts ten years and is renewed when fewer
/// than four hundred days are left: 400 days in seconds.
const RENEW_AFTER_SECONDS: u64 = 400 * 24 * 60 * 60;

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

/// The rows file.
pub fn rows_file(l: &Layout) -> PathBuf {
    etc(l).join("rows.json")
}

/// The client pair of one row.
pub fn cert_dir(l: &Layout, id: &str) -> PathBuf {
    etc(l).join(id)
}

/// The client pair industry made for one factory.
pub fn upstream_dir(l: &Layout, factory: &str) -> PathBuf {
    upstream_base(l).join(factory)
}

/// The folder holding each factory pair industry made.
pub fn upstream_base(l: &Layout) -> PathBuf {
    at(l, "etc/industry/upstream")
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

/// The record of one host: one line, the absolute path of its folder.
pub fn instance_record(l: &Layout, id: &str) -> PathBuf {
    at(l, "etc/tehas/instances").join(id)
}

/// The default name the hosts reach the listener by, and its port, when
/// `[gateway]` names none.
pub const LISTENER_NAME: &str = "adapter.industry.internal";
/// The listener's port beside that name.
pub const LISTENER_PORT: u16 = 8481;

/// The pinned program, read from the pin compiled into this program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The tehas release the adapter is from.
    pub tag: String,
    /// Each member of the release's adapter folder, by its path below the
    /// release's top folder, with the hex of the SHA-256 it must hold.
    pub files: BTreeMap<String, String>,
}

fn is_hex64(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The pin's text, read back: a `tag`, a `release` line, one `file` line
/// per member and a `shapes` line. A pin that does not read is refused.
pub fn parse_pin(text: &str) -> Result<Pin, String> {
    let mut tag = None;
    let mut files = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        match (words.next(), words.next(), words.next(), words.next()) {
            (Some("tag"), Some(t), None, None) => tag = Some(t.to_owned()),
            (Some("release"), Some(h), Some(_name), None) if is_hex64(h) => {}
            (Some("file"), Some(h), Some(p), None) if is_hex64(h) && p.starts_with("libexec/") => {
                files.insert(
                    p.strip_prefix("libexec/").unwrap_or(p).to_owned(),
                    h.to_owned(),
                );
            }
            (Some("shapes"), Some(h), None, None) if is_hex64(h) => {}
            _ => {
                return Err(format!(
                    "the adapter pin has a line it cannot read: {line:?}"
                ));
            }
        }
    }
    let tag = tag.ok_or("the adapter pin names no tag")?;
    if files.is_empty() {
        return Err("the adapter pin names no files".to_owned());
    }
    Ok(Pin { tag, files })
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

/// Stand the program folder of the pinned release, taking the members from
/// `src` when given (the package's `adapter/` folder), else from the tar
/// the old release put in the programs folder. True when the folder was
/// made anew. A folder that already holds exactly the pinned files is left;
/// with no good folder and no source the run says what to do instead.
pub fn place_program(
    l: &Layout,
    pin: &Pin,
    src: Option<&Path>,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let dir = program_dir(l, &pin.tag);
    if folder_holds(&dir, pin) {
        return Ok(false);
    }
    let members: BTreeMap<String, Vec<u8>> = match src {
        Some(from) => read_members(from, pin)?,
        None => {
            let tar = l.bin().join(ADAPTER_FILES);
            match std::fs::read(&tar) {
                Ok(bytes) => untar_plain(&bytes)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // The release's own paths put the tar here: a host
                    // whose init runs before them says so and lets each row
                    // answer for itself, the check naming those that do not.
                    say(&format!(
                        "{}: no adapter files here yet; install this release with its own install script or with bootstrap",
                        tar.display()
                    ));
                    return Ok(false);
                }
                Err(e) => return Err(format!("{}: {e}", tar.display())),
            }
        }
    };
    check_members(&members, pin)?;
    let fresh = dir.with_extension("new");
    let _ = std::fs::remove_dir_all(&fresh);
    for (member, bytes) in &members {
        let at = fresh.join(member);
        if let Some(p) = at.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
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
            std::os::unix::fs::PermissionsExt::from_mode(
                if member.ends_with(".wasm") || member.ends_with(".json") {
                    0o644
                } else {
                    0o755
                },
            ),
        )
        .map_err(|e| format!("{}: {e}", at.display()))?;
    }
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if let Some(p) = dir.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    std::fs::rename(&fresh, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    say(&format!(
        "{}: the pinned adapter program, hashed where it runs",
        dir.display()
    ));
    Ok(true)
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
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Stand one certificate and its key, made with the documented one-liner
/// when the file is not there or holds fewer than four hundred days; true
/// when it was made anew. `mode` is the key file's mode, and its owner
/// group only ever widens for the listener's key.
pub fn ensure_cert(
    r: &impl Runner,
    dir: &Path,
    base: &str,
    cn: &str,
    key_mode: &str,
    group: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cert = dir.join(format!("{base}.pem"));
    let key = dir.join(format!("{base}.key"));
    let good = format!(
        "test -f {} && test -f {} && openssl x509 -checkend {RENEW_AFTER_SECONDS} -noout -in {}",
        cert.display(),
        key.display(),
        cert.display()
    );
    if r.ask("sh", &["-c".to_owned(), good.clone()])
        .is_ok_and(|o| o.ok())
    {
        return Ok(false);
    }
    say(&format!("{}: making a certificate", cert.display()));
    // The making and the modes in one line, so a half pair never stands:
    // the certificate is world readable and its key belongs to the
    // certificate's owner alone, widened only for the listener's group.
    let make = format!(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
         -subj /CN={cn} -out {cert} -keyout {key} \
         && chmod 0644 {cert} && chmod {key_mode} {key}{group}",
        cert = cert.display(),
        key = key.display(),
        group = match group {
            Some(g) => format!(" && chgrp {g} {}", key.display()),
            None => String::new(),
        }
    );
    let out = r
        .ask("sh", &["-c".to_owned(), make])
        .map_err(|e| format!("{}: {e}", cert.display()))?;
    if !out.ok() {
        return Err(format!(
            "{}: the certificate did not make: {}",
            cert.display(),
            out.stderr
        ));
    }
    Ok(true)
}

/// The SHA-256 of the certificate's subject public key, sixty-four lower
/// case hex digits: what the host and the listener pin each other by.
/// None when the certificate is not there to read: the caller keeps the
/// pins it has and says nothing until one stands.
pub fn spki(r: &impl Runner, cert: &Path) -> Result<Option<String>, String> {
    if !cert.exists() {
        return Ok(None);
    }
    let line = format!(
        "openssl x509 -pubkey -noout -in {} | openssl pkey -pubin -outform der | \
         openssl dgst -sha256",
        cert.display()
    );
    let out = r
        .ask("sh", &["-c".to_owned(), line])
        .map_err(|e| format!("{}: {e}", cert.display()))?;
    if !out.ok() {
        return Err(format!("{}: {}", cert.display(), out.stderr));
    }
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let hex = said.rsplit([' ', '=']).next().unwrap_or("").to_owned();
    if !is_hex64(&hex) {
        return Err(format!(
            "{}: its pin is not sixty-four hex digits: {said:?}",
            cert.display()
        ));
    }
    Ok(Some(hex))
}

/// The shift of pins across a renewal: the new pin first, and the old one
/// kept for exactly one run after it.
pub fn shift_pins(have: &[String], now: &str) -> Vec<String> {
    if have.first().is_some_and(|p| p == now) {
        return vec![now.to_owned()];
    }
    let mut out = vec![now.to_owned()];
    out.extend(have.iter().cloned());
    out
}

/// One row of the rows file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowEntry {
    pub id: String,
    pub place: String,
    pub repository: String,
    pub spki: Vec<String>,
}

/// The factory pins industry made itself: a factory that names no client
/// pair and has no App of its own reaches the gateway as its factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryPin {
    pub factory: String,
    pub spki: Vec<String>,
}

/// The rows file's listener lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub name: String,
    pub port: u16,
    pub addresses: Vec<String>,
    pub spki: Vec<String>,
}

/// The whole rows file. It holds no secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowsDoc {
    pub listener: Listener,
    pub credential: String,
    pub client: String,
    pub also: Vec<String>,
    pub rows: Vec<RowEntry>,
    pub factories: Vec<FactoryPin>,
}

/// The rows file as its text: whole, with the keys its shape knows. The
/// value is built here and nowhere else, so no untyped value crosses out.
pub fn render_rows(d: &RowsDoc) -> String {
    let value = serde_json::json!({
        "api": 1,
        "listener": {
            "name": d.listener.name,
            "port": d.listener.port,
            "addresses": d.listener.addresses,
            "spki": d.listener.spki,
        },
        "credential": d.credential,
        "client": d.client,
        "also": d.also,
        "rows": d
            .rows
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.id,
                    "place": r.place,
                    "repository": r.repository,
                    "spki": r.spki,
                })
            })
            .collect::<Vec<_>>(),
        "factories": d
            .factories
            .iter()
            .map(|f| {
                serde_json::json!({
                    "factory": f.factory,
                    "spki": f.spki,
                })
            })
            .collect::<Vec<_>>(),
    });
    let mut out = serde_json::to_string_pretty(&value).expect("the document renders");
    out.push('\n');
    out
}

/// Read the rows file back. A key it does not know, or a shape it does not
/// hold, is refused whole: a file that does not read keeps the old rows.
pub fn parse_rows(text: &str) -> Result<RowsDoc, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("rows.json: {e}"))?;
    let obj = value.as_object().ok_or("rows.json: not an object")?;
    let known = [
        "api",
        "listener",
        "credential",
        "client",
        "also",
        "rows",
        "factories",
    ];
    for k in obj.keys() {
        if !known.contains(&k.as_str()) {
            return Err(format!("rows.json: unknown key {k:?}"));
        }
    }
    if obj.get("api").and_then(|v| v.as_u64()) != Some(1) {
        return Err("rows.json: api is not 1".to_owned());
    }
    let str_of =
        |o: &serde_json::Map<String, serde_json::Value>, k: &str| -> Result<String, String> {
            o.get(k)
                .and_then(|v| v.as_str())
                .map(str::to_owned)
                .ok_or_else(|| format!("rows.json: {k:?} is no string"))
        };
    let hex_list =
        |o: &serde_json::Map<String, serde_json::Value>, k: &str| -> Result<Vec<String>, String> {
            let v = o
                .get(k)
                .and_then(|v| v.as_array())
                .ok_or_else(|| format!("rows.json: {k:?} is no list"))?;
            let mut out = Vec::new();
            for e in v {
                let s = e
                    .as_str()
                    .ok_or_else(|| format!("rows.json: {k:?} holds no string"))?;
                if !is_hex64(s) {
                    return Err(format!("rows.json: {k:?} holds {s:?}, no pin"));
                }
                out.push(s.to_owned());
            }
            Ok(out)
        };
    let listener_v = obj
        .get("listener")
        .and_then(|v| v.as_object())
        .ok_or("rows.json: no listener")?;
    for k in listener_v.keys() {
        if !["name", "port", "addresses", "spki"].contains(&k.as_str()) {
            return Err(format!("rows.json: listener has unknown key {k:?}"));
        }
    }
    let listener = Listener {
        name: str_of(listener_v, "name")?,
        port: listener_v
            .get("port")
            .and_then(|v| v.as_u64())
            .and_then(|p| u16::try_from(p).ok())
            .ok_or("rows.json: listener port is no number")?,
        addresses: {
            let v = listener_v
                .get("addresses")
                .and_then(|v| v.as_array())
                .ok_or("rows.json: addresses is no list")?;
            v.iter()
                .map(|e| {
                    e.as_str()
                        .map(str::to_owned)
                        .ok_or("rows.json: addresses holds no string".to_owned())
                })
                .collect::<Result<_, _>>()?
        },
        spki: hex_list(listener_v, "spki")?,
    };
    let mut rows = Vec::new();
    for e in obj
        .get("rows")
        .and_then(|v| v.as_array())
        .ok_or("rows.json: rows is no list")?
    {
        let o = e.as_object().ok_or("rows.json: a row is no object")?;
        for k in o.keys() {
            if !["id", "place", "repository", "spki"].contains(&k.as_str()) {
                return Err(format!("rows.json: a row has unknown key {k:?}"));
            }
        }
        let place = str_of(o, "place")?;
        if !["host", "workshop"].contains(&place.as_str()) {
            return Err(format!("rows.json: place {place:?} is no host or workshop"));
        }
        rows.push(RowEntry {
            id: str_of(o, "id")?,
            place,
            repository: str_of(o, "repository")?,
            spki: hex_list(o, "spki")?,
        });
    }
    let mut factories = Vec::new();
    for e in obj
        .get("factories")
        .and_then(|v| v.as_array())
        .ok_or("rows.json: factories is no list")?
    {
        let o = e.as_object().ok_or("rows.json: a factory is no object")?;
        for k in o.keys() {
            if !["factory", "spki"].contains(&k.as_str()) {
                return Err(format!("rows.json: a factory has unknown key {k:?}"));
            }
        }
        factories.push(FactoryPin {
            factory: str_of(o, "factory")?,
            spki: hex_list(o, "spki")?,
        });
    }
    let also = {
        let v = obj
            .get("also")
            .and_then(|v| v.as_array())
            .ok_or("rows.json: also is no list")?;
        v.iter()
            .map(|e| {
                e.as_str()
                    .map(str::to_owned)
                    .ok_or("rows.json: also holds no string".to_owned())
            })
            .collect::<Result<_, _>>()?
    };
    Ok(RowsDoc {
        listener,
        credential: str_of(obj, "credential")?,
        client: str_of(obj, "client")?,
        also,
        rows,
        factories,
    })
}

/// Write the rows file whole and rename it into place, never fill it in.
pub fn write_rows(l: &Layout, d: &RowsDoc) -> Result<(), String> {
    let at = rows_file(l);
    if let Some(p) = at.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let text = render_rows(d);
    // Read back what was rendered: a shape this program cannot read again
    // never goes into place.
    parse_rows(&text).map_err(|e| format!("{}: {e}", at.display()))?;
    let fresh = at.with_extension("json.new");
    std::fs::write(&fresh, &text).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &at).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(())
}

/// Read the rows file as it stands: absent rows are the empty document.
pub fn read_rows(l: &Layout) -> Result<Option<RowsDoc>, String> {
    match std::fs::read_to_string(rows_file(l)) {
        Ok(text) => parse_rows(&text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", rows_file(l).display())),
    }
}

/// The listener as `[gateway]` names it, or the defaults. Returns the name,
/// the port, and the one address the hosts are allowed to reach.
pub fn listener_of(s: &Settings) -> (String, u16, String) {
    match s.gateway.as_ref() {
        Some(g) => {
            let name = g
                .adapter_name
                .clone()
                .unwrap_or_else(|| LISTENER_NAME.to_owned());
            match g.adapter_listen {
                Some(at) => (name, at.port(), at.ip().to_string()),
                None => (name, LISTENER_PORT, g.listen.ip().to_string()),
            }
        }
        None => (
            LISTENER_NAME.to_owned(),
            LISTENER_PORT,
            "127.0.0.1".to_owned(),
        ),
    }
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

/// Stand the adapter hosts of these settings up: the program's folder, the
/// users, the certificates and the factories' pairs, the directories and
/// records, the rows file, the units, and then systemd's word on each row.
/// A row that fails is said and does not stop the others.
pub fn sync<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    named: &Named,
    src: Option<&Path>,
    say: &mut impl FnMut(&str),
) -> Result<Sync, String> {
    let mut out = Sync::default();
    let pin = parse_pin(ADAPTER_PIN)?;
    // The program's folder first: every unit names it.
    let placed = place_program(l, &pin, src, say)?;
    out.changed |= placed;
    let host_rows = rows(s, Place::Host, named).map_err(|e| format!("the rows: {e}"))?;
    let cred = credential_row();
    let (name, port, address) = listener_of(s);
    // The address a host is told to reach: the name, and the port when it
    // is not the https one.
    let host = if port == 443 {
        name.clone()
    } else {
        format!("{name}:{port}")
    };
    let login_uid = uid_of(r, l)?;
    let had = read_rows(l)?;

    // One user per row, named as the factory's own bootstrap names it. The
    // sockets' group is the caller's own: the industry user, so a new row
    // needs no new group and a running program reaches it without a
    // restart.
    let mut ids: Vec<String> = host_rows.iter().map(|x| x.id.as_str().to_owned()).collect();
    ids.push(cred.as_str().to_owned());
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

    // Certificates, the factories' pairs with them.
    let listener_dir = etc(l);
    let names_listener = s
        .gateway
        .as_ref()
        .is_some_and(|g| g.adapter_cert.is_some() && g.adapter_cert_key.is_some());
    let mut listener_spki: Vec<String> = had
        .as_ref()
        .map(|h| h.listener.spki.clone())
        .unwrap_or_default();
    if names_listener {
        listener_spki = s
            .gateway
            .as_ref()
            .map(|g| g.adapter_server_spki.iter().map(hex32).collect())
            .unwrap_or_default();
    } else {
        let renewed = ensure_cert(
            r,
            &listener_dir,
            "listener",
            &name,
            "0640",
            Some(provision::layout::USER),
            say,
        )?;
        if let Some(pin_now) = spki(r, &listener_dir.join("listener.pem"))? {
            listener_spki = shift_pins(&listener_spki, &pin_now);
        }
        out.changed |= renewed;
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
        let renewed = match ensure_cert(r, &cert_dir(l, id), "client", id, "0600", None, say) {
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
    let mut factory_spki: BTreeMap<String, Vec<String>> = had
        .as_ref()
        .map(|h| {
            h.factories
                .iter()
                .map(|f| (f.factory.clone(), f.spki.clone()))
                .collect()
        })
        .unwrap_or_default();
    for (factory, f) in &s.factories {
        if !crosses_2_2(&f.tag) || f.app.is_some() || f.adapter_client_cert.is_some() {
            continue;
        }
        let dir = upstream_dir(l, factory);
        let renewed = match ensure_cert(r, &dir, "client", factory, "0600", None, say) {
            Ok(renewed) => renewed,
            Err(e) => {
                out.failures.push(e);
                continue;
            }
        };
        let pin_now = match spki(r, &dir.join("client.pem")) {
            Ok(p) => p,
            Err(e) => {
                out.failures.push(e);
                continue;
            }
        };
        let have = factory_spki.get(factory).cloned().unwrap_or_default();
        let Some(pin_now) = pin_now else {
            factory_spki.insert(factory.clone(), have);
            out.changed |= renewed;
            continue;
        };
        factory_spki.insert(factory.clone(), shift_pins(&have, &pin_now));
        out.changed |= renewed;
    }
    // A factory gone from the settings, or gone back below 2.2, or given an
    // App of its own again, loses its pin here and the files with it.
    let keep: BTreeSet<&str> = s
        .factories
        .iter()
        .filter(|(_, f)| crosses_2_2(&f.tag) && f.app.is_none() && f.adapter_client_cert.is_none())
        .map(|(name, _)| name.as_str())
        .collect();
    for gone in had
        .as_ref()
        .map(|h| {
            h.factories
                .iter()
                .map(|f| f.factory.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
    {
        if !keep.contains(gone.as_str()) {
            factory_spki.remove(&gone);
            out.changed = true;
            out.cleanup.push(upstream_dir(l, &gone));
        }
    }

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

    // The rows file, whole.
    let doc = RowsDoc {
        listener: Listener {
            name: name.clone(),
            port,
            addresses: vec![address.clone()],
            spki: listener_spki,
        },
        credential: cred.as_str().to_owned(),
        client: cred.as_str().to_owned(),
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
        factories: factory_spki
            .iter()
            .map(|(factory, spki)| FactoryPin {
                factory: factory.clone(),
                spki: spki.clone(),
            })
            .collect(),
    };
    write_rows(l, &doc)?;

    // The units, one per row and the credential host, each with its drop-in.
    let lib = lib(l).display().to_string();
    let mut want: BTreeMap<String, String> = BTreeMap::new();
    let mut rows_text = Vec::new();
    for row in &host_rows {
        let id = row.id.as_str();
        let extra_env: Vec<String> = if row.repository == named.settings {
            vec!["Environment=TEHAS_ADAPTER_FOR=files".to_owned()]
        } else {
            Vec::new()
        };
        let pins_now = row_spki.get(id).cloned().unwrap_or_default();
        for (name, text) in provision::layout::adapter_unit(&provision::layout::AdapterSpec {
            id,
            repo: &row.repository,
            lib: &lib,
            tag: &pin.tag,
            login_uid,
            listener: &host,
            pins: &pins_now,
            listener_addresses: std::slice::from_ref(&address),
            extra_env: &extra_env,
            extra_paths: &[],
        }) {
            want.insert(name.clone(), text.clone());
            rows_text.push((name, text));
        }
    }
    for (name, text) in provision::layout::adapter_unit(&provision::layout::AdapterSpec {
        id: cred.as_str(),
        repo: "",
        lib: &lib,
        tag: &pin.tag,
        login_uid,
        listener: &host,
        pins: &[],
        listener_addresses: std::slice::from_ref(&address),
        extra_env: &[],
        extra_paths: &[],
    }) {
        want.insert(name.clone(), text.clone());
        rows_text.push((name, text));
    }
    // A row whose unit file stands already and changes is restarted; one
    // whose file is written for the first time is new, and systemd is told
    // to enable and start it.
    let mut fresh: Vec<String> = Vec::new();
    for (name, text) in &rows_text {
        let at = l.units().join(name);
        let stood = at.exists();
        let changed = put(&at, text)?;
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
    let cred_unit = adapter_unit_name(cred.as_str());
    let probe = systemctl("is-enabled", &["--quiet"], &cred_unit);
    if !r.ask(&probe[0], &probe[1..]).is_ok_and(|o| o.ok()) {
        out.actions.push((
            format!("enable and start {cred_unit}"),
            systemctl("enable", &["--now"], &cred_unit),
        ));
    }
    Ok(out)
}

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

/// Whether a factory's tag is 2.2 or later.
pub fn crosses_2_2(tag: &str) -> bool {
    let (Some(now), Some(low)) = (
        queue::milestone::Tag::parse(tag),
        queue::milestone::Tag::parse("v2.2.0"),
    ) else {
        return false;
    };
    now >= low
}

/// The unit name of one row.
pub fn adapter_unit_name(id: &str) -> String {
    provision::layout::adapter_unit_name(id)
}

/// Write a file when its contents differ. True when it changed.
fn put(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Each row the rows file names, for the check to open.
pub fn openable_rows(l: &Layout) -> Vec<(String, PathBuf)> {
    read_rows(l)
        .ok()
        .flatten()
        .map(|d| {
            d.rows
                .iter()
                .map(|r| {
                    (
                        r.repository.clone(),
                        sock_dir(l, &r.id).join("console.sock"),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The credential host's socket, beside the rows'.
pub fn credential_socket(l: &Layout) -> PathBuf {
    sock_dir(l, credential_row().as_str()).join("console.sock")
}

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

/// `systemctl <verb> <flags> <unit>`, owned, so it can stand in a plan
/// until systemd is told: the words are the owner's.
fn systemctl(verb: &str, flags: &[&str], unit: &str) -> Vec<String> {
    argv_owners::systemd_argv(verb, flags, unit)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// The id of one repository's row at one place, for the tests and the
/// renderer alike.
pub fn id_for(place: Place, repository: &str) -> RowId {
    row_id(place, repository)
}
