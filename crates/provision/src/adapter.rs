//! The rules the adapter hosts stand by: the certificate making and
//! renewal, the pin shape and the one run shift, and the rules a rows
//! file must pass before it goes into place, with the one writer of the
//! machine's, which both sides change.
//!
//! The adapter hosts of a machine and the adapter hosts of the workshop's
//! container stand their rows, certificates and pins by these rules and
//! no others: the machine keeps its call sites, paths and steps in
//! industry-host's `adapter`, the container keeps its rendering, units and
//! steps in service-containers' `workshop`, and both sides call this copy,
//! so each rule is written once. The rules are the machine's own, which
//! its host code kept beside its steps until both sides stood hosts by
//! them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use files::{Lock, Locked, write_atomic};
use settings::Settings;
use settings::view::{Named, Place, Row};

use crate::create::Runner;
use crate::layout::Layout;

/// The pin compiled into this program: the tehas release its tag names,
/// and the hash of each member of that release's adapter folder. Written
/// by `cargo xtask tehas adapter <tag>` after the release's signature was
/// checked; never edited by hand.
pub const ADAPTER_PIN: &str = include_str!("../../../vendor/tehas-adapter.pin");

/// A certificate made by root lasts ten years and is renewed when fewer
/// than four hundred days are left: 400 days in seconds.
const RENEW_AFTER_SECONDS: u64 = 400 * 24 * 60 * 60;

/// The pinned program, read from the pin compiled into this program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    /// The tehas release the adapter is from.
    pub tag: String,
    /// Each member of the release's adapter folder, by its path below the
    /// release's top folder, with the hex of the SHA-256 it must hold.
    pub files: BTreeMap<String, String>,
}

/// Sixty-four lower case hex digits: what a pin is.
pub fn is_hex64(h: &str) -> bool {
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

/// What one certificate stands on: the base of its file and its common
/// name, the key's mode and the group it widens for, and the alternative
/// name it carries, which only the listener's certificate has.
#[derive(Clone, Copy)]
pub struct CertSpec<'a> {
    pub base: &'a str,
    pub cn: &'a str,
    pub key_mode: &'a str,
    pub group: Option<&'a str>,
    pub name: Option<&'a str>,
}

impl<'a> CertSpec<'a> {
    /// The client certificate of a row or a factory: known by its pin
    /// alone, nameless, its key the owner's own.
    pub fn client(id: &'a str) -> CertSpec<'a> {
        CertSpec {
            base: "client",
            cn: id,
            key_mode: "0600",
            group: None,
            name: None,
        }
    }

    /// The listener's certificate: named as the rows reach it, its key
    /// readable by the gateway's group.
    pub fn listener(name: &'a str) -> CertSpec<'a> {
        CertSpec {
            base: "listener",
            cn: name,
            key_mode: "0640",
            group: Some(crate::layout::USER),
            name: Some(name),
        }
    }
}

/// The question a certificate still has its ten years' worth of days left,
/// its key is the one beside it, and the listener's name is among its
/// subject alternative names when one is asked: a certificate the industry
/// made that stands without its name or its key is made again, as one past
/// its days is. The public half of both files is compared, so no private
/// key is on a command line or in an output, and a key that does not read
/// is no match. The password named is none: openssl asks for none.
pub fn cert_probe(cert: &str, key: &str, name: Option<&str>) -> String {
    let pair = format!(
        "test -f {cert} && test -f {key} && openssl x509 -checkend {RENEW_AFTER_SECONDS} -noout -in {cert} \
         && public=$(openssl pkey -in {key} -passin pass: -pubout 2>/dev/null) \
         && test \"$public\" = \"$(openssl x509 -in {cert} -noout -pubkey)\""
    );
    match name {
        None => pair,
        Some(name) => format!("{pair} && {}", cert_names(cert, name)),
    }
}

/// The question whether the certificate names `name` among its subject
/// alternative names: an address asked of `x509 -checkip`, whose words
/// answer, and a host name by a grep of the printed alternative names,
/// which refuses the common name a certificate may hold alone. It only
/// asks the certificate: the operator's file is never touched.
pub fn cert_names(cert: &str, name: &str) -> String {
    if name.parse::<std::net::IpAddr>().is_ok() {
        // The openssl of this host prints the address as `IPAddress:` in
        // the extension line and expands IPv6, so the grep is never true
        // for an address. `-checkip` reads the alternative name alone and
        // the words answer: a match says `does match`, a miss `does NOT
        // match`, a missing file nothing. The exit code is not the test.
        format!("openssl x509 -in {cert} -noout -checkip {name} 2>/dev/null | grep -q 'does match'")
    } else {
        // No `-checkhost`: it answers from the common name when no
        // alternative name stands, and refusing that fallback is the very
        // case the name law must catch.
        let san = san_of(name).replace('.', "\\.");
        format!(
            "openssl x509 -in {cert} -noout -ext subjectAltName 2>/dev/null | tr -d ' \\n' | grep -qE '{san}(,|$)'"
        )
    }
}

/// The listener's name as a certificate's alternative name: `IP:` for an
/// address, `DNS:` for a name. The host's rows and the factories have
/// certificates known by their pins alone, which carry no name.
fn san_of(name: &str) -> String {
    match name.parse::<std::net::IpAddr>() {
        Ok(_) => format!("IP:{name}"),
        Err(_) => format!("DNS:{name}"),
    }
}

/// The documented one-liner, the making and the modes in one line, so a
/// half pair never stands: the certificate is world readable and its key
/// belongs to the certificate's owner alone, widened only for the
/// listener's group. `key_mode` is the key file's mode, and `group` its
/// owner group. `name` is the listener's name, carried beside the common
/// name as a subject alternative name; None makes a certificate known by
/// its pin alone. The pair is written beside the standing files and
/// renamed into place, so a making that fails half way leaves the old
/// pair standing. One cut between the two renames leaves a key that is not
/// the certificate's, which [`cert_probe`] refuses.
pub fn cert_make(
    cert: &str,
    key: &str,
    cn: &str,
    key_mode: &str,
    group: Option<&str>,
    name: Option<&str>,
) -> String {
    let addext = match name {
        Some(n) => format!(" -addext subjectAltName={}", san_of(n)),
        None => String::new(),
    };
    format!(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 3650 \
         -subj /CN={cn}{addext} -out {cert}.new -keyout {key}.new \
         && chmod 0644 {cert}.new && chmod {key_mode} {key}.new{group} \
         && mv {key}.new {key} && mv {cert}.new {cert}",
        group = match group {
            Some(g) => format!(" && chgrp {g} {key}.new"),
            None => String::new(),
        }
    )
}

/// The making of a certificate anew from the key that stands: the same
/// subject and the same extension, so the subject public key and every
/// pin a factory holds of the old certificate stay good across it.
fn cert_remake(cert: &str, key: &str, cn: &str, name: Option<&str>) -> String {
    let addext = match name {
        Some(n) => format!(" -addext subjectAltName={}", san_of(n)),
        None => String::new(),
    };
    format!(
        "openssl req -x509 -key {key} -nodes -days 3650 -subj /CN={cn}{addext} \
         -out {cert}.new && chmod 0644 {cert}.new && mv {cert}.new {cert}"
    )
}

/// The question that prints the certificate's pin.
pub fn cert_pin(cert: &str) -> String {
    format!(
        "openssl x509 -pubkey -noout -in {cert} | openssl pkey -pubin -outform der | openssl dgst -sha256"
    )
}

/// The SHA-256 of no bytes: what [`cert_pin`] prints, and ends well, where
/// openssl read no key out of the certificate. It is no pin.
const PIN_OF_NOTHING: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// The pin from what `openssl dgst -sha256` printed: its last word, and
/// none when the answer is not a pin.
pub fn pin_of(said: &str) -> Option<String> {
    let hex = said.rsplit([' ', '=']).next().unwrap_or("").trim();
    (is_hex64(hex) && hex != PIN_OF_NOTHING).then(|| hex.to_owned())
}

/// The shift of pins across a renewal: the new pin first, and the old one
/// kept for exactly one run after it. Each pin is there once, also where a
/// key comes back that was the old one.
pub fn shift_pins(have: &[String], now: &str) -> Vec<String> {
    if have.first().is_some_and(|p| p == now) {
        return vec![now.to_owned()];
    }
    let mut out = vec![now.to_owned()];
    out.extend(have.iter().filter(|p| *p != now).cloned());
    out
}

/// Stand one certificate and its key, made with the documented one-liner
/// when the file is not there, holds fewer than four hundred days, is not
/// of the key beside it, or when the spec names a listener, carries no
/// subject alternative name; true when it was made anew. A key that stands
/// is kept: the certificate is made again from it, so every pin held of
/// that key stays good.
pub fn ensure_cert(
    r: &impl Runner,
    dir: &Path,
    spec: &CertSpec,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let CertSpec {
        base,
        cn,
        key_mode,
        group,
        name,
    } = *spec;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cert = dir.join(format!("{base}.pem"));
    let key = dir.join(format!("{base}.key"));
    let good = cert_probe(
        &cert.display().to_string(),
        &key.display().to_string(),
        name,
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
    // A key that stands answers for the new certificate too: no new key is
    // generated, so the pins held of the old one stay good.
    let make = if key.is_file() {
        cert_remake(
            &cert.display().to_string(),
            &key.display().to_string(),
            cn,
            name,
        )
    } else {
        cert_make(
            &cert.display().to_string(),
            &key.display().to_string(),
            cn,
            key_mode,
            group,
            name,
        )
    };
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
    let line = cert_pin(&cert.display().to_string());
    let out = r
        .ask("sh", &["-c".to_owned(), line])
        .map_err(|e| format!("{}: {e}", cert.display()))?;
    if !out.ok() {
        return Err(format!("{}: {}", cert.display(), out.stderr));
    }
    let said = std::str::from_utf8(&out.stdout)
        .map_err(|_| format!("{}: its pin is not text", cert.display()))?
        .trim()
        .to_owned();
    let Some(hex) = pin_of(&said) else {
        return Err(format!(
            "{}: what was read of it is no pin: {said:?}",
            cert.display()
        ));
    };
    Ok(Some(hex))
}

/// One row of the rows file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowEntry {
    pub id: String,
    pub place: String,
    pub repository: String,
    pub spki: Vec<String>,
}

/// The pins of a factory's client pair that a release from v2.2.0-alpha.5
/// up to v2.2.1, or a candidate of v2.2.2, made. No later release makes one
/// (tehas-app/tehas-industry#3271): the list is read, for the files that
/// stand, and written empty, since those releases refuse a file without it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryPin {
    pub factory: String,
    pub spki: Vec<String>,
}

/// The rows file's listener lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listener {
    pub name: String,
    pub port: u16,
    pub addresses: Vec<String>,
    pub spki: Vec<String>,
}

/// The whole rows file. It holds no secret. The keys an older file carries
/// for the credential host, `credential` and `client`, are read as ignored
/// and written no more: the credential host left, and a file that stands
/// on a machine reads both ways.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowsDoc {
    pub listener: Listener,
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
    // `credential` and `client` are in the known keys above and read
    // nowhere: an older file that carries them reads, and this program
    // writes them no more.
    Ok(RowsDoc {
        listener,
        also,
        rows,
        factories,
    })
}

/// The rows file: the gateway and the seam of the host read it.
pub fn rows_file(l: &Layout) -> PathBuf {
    l.root.join("etc/industry/adapter/rows.json")
}

/// Read the rows file as it stands: absent rows are the empty document.
pub fn read_rows(l: &Layout) -> Result<Option<RowsDoc>, String> {
    match std::fs::read_to_string(rows_file(l)) {
        Ok(text) => parse_rows(&text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", rows_file(l).display())),
    }
}

/// The rows of the workshop's container that the machine's rows file holds:
/// none without a `[workshop]`. The settings repository's (`settings_repo`,
/// `owner/name`) is one of them. The gateway gives that row the files reads
/// and nothing else, since root on the host loads that repository and the
/// container holds the row's key.
///
/// The chat's verbs may act on what `millwright.env` names beside the
/// factory's own repository ([`settings::view::workshop_millwright_repos`]),
/// so each factory that the workshop shows adds those. A value that does not
/// read adds nothing and is said. A file that cannot be read is an error, as
/// it is for the settings' own check: what it names is not known, and no row
/// goes for that.
pub fn workshop_rows(
    s: &Settings,
    settings_repo: &str,
    say: &mut impl FnMut(&str),
) -> Result<Vec<Row>, String> {
    if s.workshop.is_none() {
        return Ok(Vec::new());
    }
    let (beside, refused) = settings::view::workshop_millwright_repos(s)?;
    for line in &refused {
        say(line);
    }
    let components: Vec<&str> = beside.iter().map(String::as_str).collect();
    let named = Named {
        settings: settings_repo,
        // Each factory may name one of its own, so they are among these.
        backlog: None,
        components: &components,
        code_host: None,
    };
    settings::view::rows(s, Place::Workshop, &named)
}

/// How long one run waits for another to write the rows file, and the
/// pause between two tries. The lock is held for one read and one write,
/// never while a command runs.
const ROWS_WAIT: (Duration, Duration) = (Duration::from_secs(30), Duration::from_millis(50));

/// Who owns the folder of the rows file, user and group, and its mode, as
/// `init` makes it and each settings pull sets it back
/// ([`stand_rows_folder`]). The gateway's user has to look into it. A key in
/// it is closed by its own mode.
pub const ROWS_FOLDER: (&str, u32) = ("root", 0o755);

/// The folder of the rows file, made where it is not there, with the owner
/// and the mode of [`ROWS_FOLDER`]. Nothing in it is touched. Where the
/// folder is a link it stays as it is, since root does not change what a
/// link names. The answer is what there is to say. Root is the owner of the
/// folder the layout is put under.
pub fn stand_rows_folder(l: &Layout) -> Result<Option<String>, String> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let file = rows_file(l);
    let at = file.parent().ok_or("the rows file has no folder")?;
    let said = |e: std::io::Error| format!("{}: {e}", at.display());
    let is_link = || std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink());
    if !is_link() {
        std::fs::create_dir_all(at).map_err(said)?;
    }
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(at);
    let folder = match opened {
        Ok(folder) => folder,
        Err(_) if is_link() => {
            return Ok(Some(format!(
                "{} is a link: its owner and mode stay as they are, and the user {} has to be \
                 able to look into it",
                at.display(),
                crate::layout::USER
            )));
        }
        Err(e) => return Err(said(e)),
    };
    let root = std::fs::metadata(&l.root).map_err(said)?;
    let has = folder.metadata().map_err(said)?;
    let (_, mode) = ROWS_FOLDER;
    let owned = (has.uid(), has.gid()) == (root.uid(), root.gid());
    if owned && has.mode() & 0o7777 == mode {
        return Ok(None);
    }
    if !owned {
        std::os::unix::fs::fchown(&folder, Some(root.uid()), Some(root.gid())).map_err(said)?;
    }
    folder
        .set_permissions(std::fs::Permissions::from_mode(mode))
        .map_err(said)?;
    Ok(Some(format!(
        "{}: owner and mode set back from {}:{} {:04o} to {}:{} {mode:04o}, so that the gateway \
         can look into it",
        at.display(),
        has.uid(),
        has.gid(),
        has.mode() & 0o7777,
        root.uid(),
        root.gid()
    )))
}

/// The one way the rows file changes: under a lock beside it, `change` is
/// given the file as it stands now and answers the whole new one, which is
/// checked and renamed into place. `init` and `workshop create` are two
/// processes that both write it, so what a run read before the lock is no
/// ground to write on. An error leaves the old file as it was.
pub fn change_rows(
    l: &Layout,
    s: &Settings,
    change: impl FnOnce(Option<RowsDoc>) -> Result<RowsDoc, String>,
) -> Result<(), String> {
    let at = rows_file(l);
    if let Some(p) = at.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let _held = Lock::new()
        .mode(0o600)
        .refuse_links()
        .wait(ROWS_WAIT.0, ROWS_WAIT.1)
        .take(&at.with_extension("lock"))
        .map_err(|e| match e {
            Locked::Held(p) => format!("{p}: another run holds the rows file; run this again"),
            Locked::Failed(e) => e,
        })?;
    let d = change(read_rows(l)?)?;
    check_rows(&d, s)?;
    let text = render_rows(&d);
    // Read back what was rendered: a shape this program cannot read again
    // never goes into place.
    parse_rows(&text)?;
    write_atomic(&at, text.as_bytes(), 0o644).map_err(|e| format!("{}: {e}", at.display()))
}

/// What the gateway refuses a whole rows file for, refused before it is
/// written: the gateway keeps its last read of a file it refuses, and does
/// not start on one. Beyond that, no row or factory has a pin of the
/// listener. `s` gives the pins the gateway holds from the settings.
pub fn check_rows(d: &RowsDoc, s: &Settings) -> Result<(), String> {
    for a in &d.listener.addresses {
        if a.parse::<std::net::IpAddr>().is_err() {
            return Err(format!(
                "rows.json: the listener address {a:?} is no address"
            ));
        }
    }
    // Whose each pin is. The listener's two certificates may share a key.
    let mut whose: BTreeMap<String, String> = d
        .listener
        .spki
        .iter()
        .map(|p| (p.clone(), "the gateway's listener".to_owned()))
        .collect();
    let mut claim = |pin: String, who: &str| match whose.insert(pin, who.to_owned()) {
        Some(other) => Err(format!(
            "rows.json: {who} has a pin of {other}; a pin stands in one place"
        )),
        None => Ok(()),
    };
    for (name, f) in &s.factories {
        for pin in &f.adapter_spki {
            let pin = pin.iter().map(|b| format!("{b:02x}")).collect();
            claim(pin, &format!("the factory {name} of the settings"))?;
        }
    }
    for f in &d.factories {
        for pin in &f.spki {
            claim(pin.clone(), &format!("the factory {}", f.factory))?;
        }
    }
    let mut ids: Vec<&str> = Vec::new();
    for row in &d.rows {
        let who = format!("the {}'s row of {}", row.place, row.repository);
        if !is_row_id(&row.id) {
            return Err(format!(
                "rows.json: {who} has the id {:?}, which is not eight lower case hex digits",
                row.id
            ));
        }
        if ids.contains(&row.id.as_str()) {
            return Err(format!("rows.json: {who} repeats the id {}", row.id));
        }
        ids.push(&row.id);
        if !queue::login::is_repo(&row.repository) {
            return Err(format!("rows.json: {who} names no owner/name"));
        }
        for pin in &row.spki {
            claim(pin.clone(), &who)?;
        }
    }
    Ok(())
}

/// Whether `id` is eight lower case hex digits, as the hosts' own reader
/// counts it.
pub fn is_row_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
