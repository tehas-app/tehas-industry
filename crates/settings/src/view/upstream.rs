//! The upstream a factory is given for the gateway's adapter listener
//! (#1773): the four lines of its instance.env, `TEHAS_ADAPTER_UPSTREAM`,
//! the listener's host name and port as an https address,
//! `TEHAS_ADAPTER_UPSTREAM_SPKI`, the sha256 of the listener's server key,
//! the current and, before a rotation, the next, and the paths of the
//! factory's client certificate and key on its machine, and, for a
//! factory whose kit loads it, a fifth line with the login the gateway's
//! minted tokens act as ([`BOT_LOGIN`]). A factory pins the
//! gateway by that set and the name (the owner's ruling on #1773 of
//! 2026-11-25).
//!
//! The factory's rule for each value is copied here as it is in
//! tehas-app/tehas-factory#4665 (its `console/core/src/settings/rules.rs`),
//! and industry checks what it writes against the copy, so it never writes
//! a value the factory refuses. `upstream_tests.rs` holds the factory's
//! examples, row for row.

use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::Path;

use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;

use crate::{Factory, Settings};

/// The key of the listener's address in a factory's instance.env.
const UPSTREAM: &str = "TEHAS_ADAPTER_UPSTREAM";
/// The key of the listener's pins in a factory's instance.env.
const UPSTREAM_SPKI: &str = "TEHAS_ADAPTER_UPSTREAM_SPKI";
/// The key of the client certificate's path on the factory's machine.
const UPSTREAM_CERT: &str = "TEHAS_ADAPTER_UPSTREAM_CERT";
/// The key of the client key's path on the factory's machine.
const UPSTREAM_CERT_KEY: &str = "TEHAS_ADAPTER_UPSTREAM_CERT_KEY";
/// The key of the login the gateway's minted tokens act as, in a
/// factory's instance.env: the fifth line of the adapter upstream's
/// block, the login its pushes carry. Written with the four above, and
/// only when the factory's kit names the word that says it loads the
/// line, which provision holds beside the upstream's own word. A kit
/// that does not know that word refuses to load an instance.env holding
/// the line, so it goes to no factory whose release has not added it.
const BOT_LOGIN: &str = "TEHAS_BOT_LOGIN";
/// The port an https address leaves out.
const HTTPS_PORT: u16 = 443;

/// The most bytes of the client key industry reads: the adapter host's
/// `KEY_MAX` (tehas-factory `console/adapter/src/egress/config.rs`), the
/// bound of its read of the key credential, which refuses a longer file
/// so that its unit stops with 78 at start on it.
const KEY_MAX: u64 = 16 << 10;
/// The most bytes of the client certificate industry reads: the adapter
/// host's `CERT_MAX` (tehas-factory `console/adapter/src/egress/config.rs`),
/// the bound of its read of the certificate credential.
const CERT_MAX: u64 = 64 << 10;

/// What a factory on the upstream path is given of its client certificate
/// (tehas-app/tehas-industry#2634): the lines of instance.env that name
/// where the certificate and its key are on the machine,
/// `TEHAS_ADAPTER_UPSTREAM_CERT=<path>` and
/// `TEHAS_ADAPTER_UPSTREAM_CERT_KEY=<path>`, and the bytes of the two files
/// read once and checked, the certificate's first.
type Client = ([String; 2], [Vec<u8>; 2]);

/// Who reads the two files, and on what host, as the caller gives it and
/// [`ClientReader`] names it: where the walk begins; the effective uid of
/// the process, then the uid of the user `industry`, None where one is not
/// known; the uid of root's folders, then of root's files.
type Reader<'a> = (&'a Path, [Option<u32>; 2], [u32; 2]);

/// The upstream a factory must be given for the gateway's adapter
/// listener, as the two exact lines of its instance.env:
/// `TEHAS_ADAPTER_UPSTREAM=https://<adapter_name>[:<port>]` and
/// `TEHAS_ADAPTER_UPSTREAM_SPKI=<current>[ <next>]`, the port that of
/// `adapter_listen` (left out when it is 443) and the pins those of
/// `adapter_cert` and `adapter_cert_next`. It refuses, naming why:
/// - no `[gateway]`;
/// - a `[gateway]` with no `adapter_listen`;
/// - an `adapter_listen` without `adapter_name`;
/// - a name that is not a lower case host name a factory takes, or a
///   listener port of `0`, or an address the factory's rule refuses;
/// - no pin, two equal pins, more than two pins, or pins of a shape the
///   factory's rule refuses.
///
/// Settings that load never give the last two: the load refuses each of
/// them first.
///
/// With `client`, a factory on the upstream path, the two paths on its
/// machine its client certificate and key go to, the certificate's first,
/// and who reads the two files ([`Reader`]), it gives the [`Client`]
/// too, and refuses as well, naming the setting and the path and never a
/// byte of either file ([`client_files`]):
/// - a path on the machine the factory's rule refuses ([`is_path`]);
/// - `adapter_client_cert` or `adapter_client_key` not set;
/// - either not a regular file, or one that does not read;
/// - a key file that gives its group or others any permission, read,
///   write or execute;
/// - a certificate whose key's sha256 is not one of the factory's
///   `adapter_spki`, or that does not read;
/// - a key file whose key section carries none of the three labels the
///   adapter host reads ([`private_key_labelled`]);
/// - either file longer than the bound the adapter host reads it at
///   ([`KEY_MAX`], [`CERT_MAX`]).
pub fn adapter_upstream(
    s: &Settings,
    client: Option<(&Factory, [&str; 2], Reader)>,
) -> Result<([String; 2], Option<Client>), String> {
    let no_listener = "there is no adapter listener to give a factory";
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| format!("industry.toml has no [gateway]: {no_listener}"))?;
    let listen = g
        .adapter_listen
        .ok_or_else(|| format!("industry.toml: gateway has no adapter_listen: {no_listener}"))?;
    let name = g.adapter_name.as_deref().ok_or_else(|| {
        "industry.toml: gateway adapter_listen is set without adapter_name: a factory reaches the adapter listener by a host name, never an address"
            .to_owned()
    })?;
    let upstream = upstream_value(name, listen.port())?;
    let pins = pins_value(&g.adapter_server_spki)?;
    let pair = [
        format!("{UPSTREAM}={upstream}"),
        format!("{UPSTREAM_SPKI}={pins}"),
    ];
    let Some((f, [cert_at, key_at], reader)) = client else {
        return Ok((pair, None));
    };
    for (key, at) in [(UPSTREAM_CERT, cert_at), (UPSTREAM_CERT_KEY, key_at)] {
        if !is_path(at) {
            return Err(format!(
                "{key} would be {at:?} on the factory's machine, a path the factory refuses: the backend user names it"
            ));
        }
    }
    let (start, [uid, industry], [root_folders, root_files]) = reader;
    let files = client_files(
        f,
        &ClientReader {
            start,
            uid,
            industry,
            root_folders,
            root_files,
        },
    )?;
    let lines = [
        format!("{UPSTREAM_CERT}={cert_at}"),
        format!("{UPSTREAM_CERT_KEY}={key_at}"),
    ];
    Ok((pair, Some((lines, files))))
}

/// The bytes of factory `f`'s client certificate and key, the files
/// `adapter_client_cert` and `adapter_client_key` name on industry's host,
/// each read once through one open file, so what is checked is what is
/// given. Each read stops one byte past the bound the adapter host reads
/// the file at ([`KEY_MAX`], [`CERT_MAX`]), and a longer file is refused
/// naming the setting, the path and the bound. Refused, naming the setting
/// and the path alone: either setting
/// not set; either file not a regular file (a link is not one: both
/// reads walk the path and refuse a link anywhere on the way by name,
/// naming the part that is a link) or not
/// readable; a key file that gives its group or others any permission,
/// read, write or execute; a certificate that does not read, or whose
/// first certificate's key is not one of `f`'s pins; a key file whose key
/// section carries none of the three labels the adapter host reads, or
/// that holds a line opening a section that does not read
/// ([`private_key_labelled`]). The key is never decoded, and no error
/// quotes a byte of either file: a reader's own error can, so none is
/// passed on.
///
/// What is opened is what is read: each file opens once and its bytes
/// come through that one open file. When the effective uid is root, the
/// open is [`open_client_file`]: the folder rule first, on the setting's
/// own text split on `/` and before anything of the filesystem is
/// touched, so a path outside this factory's own folder
/// `/etc/industry/upstream/<factory>/`, one holding a `.` or a `..`
/// part, one holding a doubled slash and one ending in a slash or in
/// `/.` are each refused naming the setting, the value as written and
/// the expected folder, with the same words whether that path is
/// missing, a folder or a link. Then the walk of [`open_under`]: one part at a time from
/// `/`, no link followed, each folder `O_DIRECTORY | O_NOFOLLOW` and
/// the file `O_NOFOLLOW | O_NONBLOCK | O_NOCTTY`, each part opened
/// relative to the folder already open, every folder on the way, `/`
/// included, owned by root, the file owned by root or by the user
/// `industry` ([`Owners`]), and none of them group or other writable; a
/// link found on the way is refused by the walk, which
/// names the part that is a link, and a fifo, a device, a socket or a
/// folder put in the file's place is refused as not a regular file
/// before it opens, seen through the folder held above it with no link
/// followed, its type read from the opened file as well. Since every checked
/// part is plain and the walk follows no link, the walked path equals
/// the checked parts. Each refusal names the setting, the path part
/// refused and why, or the path and the expected folder, never a byte
/// of the file. A process whose effective uid cannot be read takes that
/// rule too, the stricter one, and then the file must be root's as well.
/// When the process is not root, which is
/// every test and the settings check run by a user, the open is the same
/// walk of [`open_unowned`] from `/`, with the owner rule taken out: a
/// link anywhere on the way is refused by name, with the same words as
/// root's walk. That walk opens each folder `O_PATH | O_DIRECTORY |
/// O_NOFOLLOW`, asking nothing of the folder it stands in, so a folder
/// the user may pass but not list is walked; the file itself opens as
/// before. The two rules that answer only for root stay root's: the
/// folder rule above, and the rule of who owns the file and every folder
/// on the way, none of them group or other writable. A process that
/// is not root has no owner rule, and none is added: it reads files under
/// folders of its own. The checks after the open stay as they were.
///
/// `reader` says who reads, and from where ([`ClientReader`]): whether the
/// root rule holds is asked of it alone. The laws of the order drive the
/// root branch end to end from a process that is not root by naming a
/// reader of uid 0 and a path outside the folder: the folder rule must
/// answer before any look at the path, so a missing path and a link
/// outside the folder are refused with the rule's own words naming the
/// expected folder, never with "does not read" or "is not a regular
/// file", which are the words of a look that came first.
pub(crate) fn client_files(f: &Factory, reader: &ClientReader) -> Result<[Vec<u8>; 2], String> {
    let owners = Owners::of_reader(reader);
    let at = format!("factories/{}/factory.toml", f.name);
    let read = |key: &str,
                path: Option<&Path>,
                private: bool,
                cap: u64|
     -> Result<Vec<u8>, String> {
        let path = path.ok_or_else(|| {
            format!("{at}: {key} is not set: a factory on the adapter upstream needs its client certificate and key")
        })?;
        let p = path.display();
        let not_regular = || format!("{at}: {key} {p} is not a regular file");
        let unread = |e: std::io::Error| format!("{at}: {key} {p} does not read: {}", e.kind());
        // Both reads walk the path from `/`, one part at a time, opening
        // each part inside the folder already held, so a link anywhere on
        // the way is refused by name, with the walk's own words
        // ([`open_under`], [`open_unowned`]). What is root's stays root's:
        // root opens only through root's folders, and only under this
        // factory's own one ([`open_client_file`], [`open_client_under`]),
        // the folder rule answering from the setting's parts before any
        // filesystem call, so the refusal of a path outside the folder
        // does not depend on what stands there. The read by a process that
        // is not root takes the walk without the owner rule: it has none
        // today, none is added here, and it reads files under folders of
        // its own. Its folders open `O_PATH`, which asks nothing of them,
        // so a folder it may pass but not list is walked through, as such
        // a folder read before the walk did. The checks after the open
        // stay as they were.
        let mut file = if let Some(owners) = owners {
            open_client_file(reader.start, owners, &f.name, &at, key, path)?
        } else {
            let parts = walk_parts(path).map_err(|why| format!("{at}: {key} {why}"))?;
            open_unowned(reader.start, &parts).map_err(|why| format!("{at}: {key} {why}"))?
        };
        let meta = file.metadata().map_err(unread)?;
        if !meta.file_type().is_file() {
            return Err(not_regular());
        }
        // Write is refused as read is: one who can write the key can give
        // the factory a key of their own.
        if private && meta.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "{at}: {key} {p} gives its group or others a permission; chmod 600 it"
            ));
        }
        let mut bytes = Vec::new();
        // Read one byte past the cap and refuse what is longer, as the
        // adapter host's read of these files does (its `read_regular`,
        // console/core/src/file.rs): a credential past the bound is one
        // the host refuses, and its unit stops with 78 at start on it.
        file.by_ref()
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .map_err(unread)?;
        if bytes.len() as u64 > cap {
            return Err(format!(
                "{at}: {key} {p} is longer than the {cap} bytes the adapter host reads"
            ));
        }
        Ok(bytes)
    };
    let cert = read(
        "adapter_client_cert",
        f.adapter_client_cert.as_deref(),
        false,
        CERT_MAX,
    )?;
    let key = read(
        "adapter_client_key",
        f.adapter_client_key.as_deref(),
        true,
        KEY_MAX,
    )?;
    let cert_path = f
        .adapter_client_cert
        .as_deref()
        .map(Path::display)
        .map(|p| p.to_string())
        .unwrap_or_default();
    let pin = certificates(&cert)
        .ok()
        .and_then(|chain| chain.first().and_then(|c| spki_sha256(c.as_ref())))
        .ok_or_else(|| {
            format!("{at}: adapter_client_cert {cert_path} does not read as a PEM certificate")
        })?;
    if !f.adapter_spki.contains(&pin) {
        return Err(format!(
            "{at}: adapter_client_cert {cert_path} is not pinned: the sha256 of its key is none of adapter_spki, so the adapter listener would refuse it"
        ));
    }
    let key_path = f
        .adapter_client_key
        .as_deref()
        .map(Path::display)
        .map(|p| p.to_string())
        .unwrap_or_default();
    if !private_key_labelled(&key)
        .map_err(|why| format!("{at}: adapter_client_key {key_path} {why}"))?
    {
        return Err(format!(
            "{at}: adapter_client_key {key_path} holds no PEM section labelled {}, the labels the adapter host reads",
            readable_labels()
        ));
    }
    Ok([cert, key])
}

/// Who reads a factory's client files, and on what host. The push says it
/// ([`adapter_upstream`]): this crate knows no process and no account. The
/// laws name a reader of their own: no law runs as root, and one user can
/// make no file of a second one, so a law says which uid stands for root's.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClientReader<'a> {
    /// Where the walk begins: `/`.
    pub(crate) start: &'a Path,
    /// The effective uid of the process, None where it cannot be read.
    pub(crate) uid: Option<u32>,
    /// The uid of the user `industry`, None where none is known.
    pub(crate) industry: Option<u32>,
    /// The uid whose the folders on the way must be: root's, 0.
    pub(crate) root_folders: u32,
    /// The uid whose a file of root's is: 0.
    pub(crate) root_files: u32,
}

/// Whose the parts of a client file's path must be where root reads it.
/// Every folder on the way is `folders`'; the file is `root`'s or, where
/// it is known, `industry`'s. In production `folders` and `root` are both
/// uid 0. They are two fields because the laws run
/// as one user, who can make no file of a second one: a law gives its own
/// uid to one of the three, and other uids to the rest.
///
/// Why the file may be the user `industry`'s: `industry factory create`
/// and `upgrade` without `--repo` read the pair as that user, so files of
/// root's alone, the key at 0600, stop them, and files of industry's stopped
/// a run as root. One layout has to serve both.
///
/// What that gives industry: as the file's owner it chooses the bytes a
/// run as root pushes to this one factory's machine. It writes
/// `factory.toml` too, the pins the certificate is held to among it, and
/// it is in incus-admin, which is root on the host, so it could give the
/// factory other bytes before. It gains no read: a file is taken only
/// where it stands in a folder of root's that root alone writes, so
/// industry can put no link there, neither a symbolic one nor a hard one
/// to a file it may not read, and cannot swap the file for another. A
/// folder of industry's would give it all of that, so the folders stay
/// root's alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Owners {
    pub(crate) folders: u32,
    pub(crate) root: u32,
    pub(crate) industry: Option<u32>,
}

impl Owners {
    /// The owners the read of `reader` asks for. None for a process that
    /// is not root: it has no owner rule. One whose uid cannot be read
    /// takes root's rule with root's file alone, the stricter answer, and
    /// so does root where no uid of industry's is known, or where it is 0,
    /// which names root and no second owner.
    pub(crate) fn of_reader(reader: &ClientReader) -> Option<Owners> {
        if reader.uid.is_some_and(|uid| uid != 0) {
            return None;
        }
        Some(Owners {
            folders: reader.root_folders,
            root: reader.root_files,
            industry: reader
                .industry
                .filter(|uid| reader.uid == Some(0) && *uid != 0),
        })
    }

    /// Why a folder of `uid` is not one the walk goes through, or None.
    fn folder_why(self, uid: u32) -> Option<String> {
        (uid != self.folders).then(|| format!("not {}", self.folders))
    }

    /// Why a file of `uid` is not taken, or None: the words name every
    /// owner that is.
    fn file_why(self, uid: u32) -> Option<String> {
        if uid == self.root || Some(uid) == self.industry {
            return None;
        }
        Some(match self.industry {
            Some(industry) => format!(
                "not by root (uid {}) or the user industry (uid {industry})",
                self.root
            ),
            None => format!(
                "not by root (uid {}), the only owner taken where the uid of the user industry is not known",
                self.root
            ),
        })
    }
}

/// The three whole labels [`READABLE_LABELS`] holds, named in a refusal so
/// an operator holding a file that says another one (an OpenSSH key from
/// ssh-keygen, say) can tell what the host reads: the last joined with
/// "or". The names are the host's, never read from the file.
fn readable_labels() -> String {
    let mut names = READABLE_LABELS
        .iter()
        .map(|label| String::from_utf8_lossy(label).into_owned());
    let last = names.next_back().unwrap_or_default();
    let first = names.collect::<Vec<_>>().join(", ");
    if first.is_empty() {
        last
    } else {
        format!("{first} or {last}")
    }
}

/// Open one part of a path below an already open folder, through
/// `/proc/self/fd/<fd of that folder>/<name>`, so the name resolves
/// inside the folder the walk stands in and nowhere else. A folder opens
/// with `folder`, the flags the caller's read stands on ( [`open_walk`]
/// says both spellings), and the last part, the file, `O_NOFOLLOW |
/// O_NONBLOCK | O_NOCTTY`: no link is followed anywhere on the way. Both
/// folder spellings hold `O_NOFOLLOW`, so a link answers `ELOOP` and the
/// walk refuses it by name. std sets `O_CLOEXEC` on every open. Safe std
/// throughout, as the workspace forbids unsafe code.
fn open_below(
    held: &std::fs::File,
    name: &str,
    folder: Option<libc::c_int>,
) -> Result<std::fs::File, (std::io::Error, String)> {
    let at = format!("/proc/self/fd/{}/{}", held.as_raw_fd(), name);
    let mut open = std::fs::OpenOptions::new();
    open.read(true);
    open.custom_flags(folder.unwrap_or(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY));
    open.open(&at).map_err(|e| (e, at))
}

/// The refusal of a part that did not open, naming its place on the way
/// (`shown`), never the `/proc` name it was opened by: a link is named as
/// one, and any other error keeps its kind. `O_DIRECTORY | O_NOFOLLOW`
/// answers a folder that is a link with not-a-directory rather than a
/// loop, so a link is read back by its name in the folder already open,
/// which opens no file: the read only says what to name in the refusal.
fn walk_why(e: std::io::Error, at: &str, shown: &str) -> String {
    let link = if e.raw_os_error() == Some(libc::ELOOP) {
        true
    } else if e.raw_os_error() == Some(libc::ENOTDIR) {
        std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink())
    } else {
        false
    };
    if link {
        format!("{shown} is a link")
    } else {
        format!("{shown} does not read: {}", e.kind())
    }
}

/// Why a part that opened is not one the walk takes, or None when it is:
/// `owner_why` says why its owner is not one that may have it, and its
/// group and others may not write it. The owner and the mode are asked of
/// `held`, the open file itself and never of a path, so they are those of
/// what the walk goes on with.
fn held_why(
    held: &std::fs::File,
    shown: &str,
    owner_why: impl Fn(u32) -> Option<String>,
) -> Option<String> {
    let meta = match held.metadata() {
        Ok(meta) => meta,
        Err(e) => return Some(format!("{shown} does not read: {}", e.kind())),
    };
    if let Some(why) = owner_why(meta.uid()) {
        return Some(format!("{shown} is owned by uid {}, {why}", meta.uid()));
    }
    if meta.mode() & 0o022 != 0 {
        return Some(format!("{shown} is writable by its group or others"));
    }
    None
}

/// The walk of root's read of a client file: [`open_walk`] with `owners`
/// as the expected owners of every part, the start and the file included
/// (`mode & 0o022 == 0` on each folder and on the file). Production
/// reaches it through [`open_client_file`] and [`open_client_under`]
/// alone, which start it at `/` with the owners of [`Owners::of_reader`]
/// after that folder rule; a test
/// starts at its own folder under TMPDIR with its own euid, which is all
/// a non-root process can prove: that `/` and the real folders are
/// root's is what the root rule is for, and no law runs as root. The read
/// by a process that is not root walks the same way with the owner rule
/// taken out and its folders opened `O_PATH` ([`open_unowned`]); the key
/// keeps its 0o077 rule on top of both reads.
pub(crate) fn open_under(
    start: &Path,
    owners: Owners,
    parts: &[&str],
) -> Result<std::fs::File, String> {
    open_walk(start, Some(owners), parts)
}

/// The walk of the read by a process that is not root: [`open_under`]
/// with the owner rule taken out, so every part is opened and no link is
/// followed, and no part is asked who owns it or who can write it. Its
/// folders open `O_PATH | O_DIRECTORY | O_NOFOLLOW`: the walk pins each
/// folder and asks no permission of it, so a folder the user may pass but
/// not list is walked, and the file itself opens as root's walk opens it.
/// The
/// two rules that answer only for root, the owner rule and the folder
/// rule of [`open_client_under`], stay root's: a process that is not root
/// reads files under folders of its own, and today's checks after the
/// open are its whole rule besides the walk.
pub(crate) fn open_unowned(start: &Path, parts: &[&str]) -> Result<std::fs::File, String> {
    open_walk(start, None, parts)
}

/// The walk of both reads: `parts` opens one part at a time from `start`,
/// no link followed, each part opened relative to the folder already
/// open. A folder on the way opens `O_DIRECTORY | O_NOFOLLOW` for root's
/// read, which reads each folder it stands in, and `O_PATH | O_DIRECTORY |
/// O_NOFOLLOW` for the read by a process that is not root, which pins the
/// folder without asking anything of it and opens every part through
/// `/proc/self/fd`; that read therefore walks folders it may pass but not
/// list. A `..` part is refused. The file's own part is looked at through
/// the folder already held, with no link followed, before it opens: a
/// fifo, a device, a socket or a folder put in the file's place is
/// refused as not a regular file without being opened, and the type of
/// what does open is read from the opened file as well. Each refusal
/// names the path part refused and why, and never a byte of the file; the
/// bytes come through the one file this opens, which the caller reads
/// under its own bounds. The owner rule is the argument: `Some` for
/// root's read, whose file and every folder on the way, the start
/// included, must be owned as [`Owners`] says and not group or other
/// writable, `None` for the read by a process that is not root, which has
/// no owner rule.
fn open_walk(
    start: &Path,
    owners: Option<Owners>,
    parts: &[&str],
) -> Result<std::fs::File, String> {
    // The two reads open a folder on the way differently. Root's reads
    // what it stands in, so it opens `O_RDONLY` and is refused a folder it
    // cannot list: that is its rule, held exactly as it was. The read by
    // a process that is not root only pins the folder with `O_PATH`: the
    // open asks nothing of the folder, and every part is opened through
    // `/proc/self/fd` below, so a folder the user may pass but not list
    // (search without read) is walked and not refused.
    let folder = libc::O_DIRECTORY | libc::O_NOFOLLOW;
    let folder = match owners {
        Some(_) => folder,
        None => folder | libc::O_PATH,
    };
    let folder_why = |dir: &std::fs::File, shown: &str| {
        owners.and_then(|owners| held_why(dir, shown, |uid| owners.folder_why(uid)))
    };
    let shown = start.display().to_string();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(folder)
        .open(start)
        .map_err(|e| walk_why(e, &shown, &shown))?;
    if let Some(why) = folder_why(&held, &shown) {
        return Err(why);
    }
    let (last, rest) = parts.split_last().ok_or("the path names no file")?;
    // The name shown in a refusal joins the parts with one slash: from
    // the root the text reads `/etc/industry/...`, not `//etc/...`, as
    // the root itself is the separator.
    let mut shown = shown;
    let mut sep = if shown.ends_with('/') { "" } else { "/" };
    let mut held = held;
    for part in rest {
        shown = format!("{shown}{sep}{part}");
        sep = "/";
        if *part == ".." {
            return Err(format!("{shown} names a parent folder"));
        }
        let next =
            open_below(&held, part, Some(folder)).map_err(|(e, at)| walk_why(e, &at, &shown))?;
        if let Some(why) = folder_why(&next, &shown) {
            return Err(why);
        }
        held = next;
    }
    shown = format!("{shown}{sep}{last}");
    if *last == ".." {
        return Err(format!("{shown} names a parent folder"));
    }
    // Look at the file's own part through the folder already held, with
    // no link followed, before opening it: a fifo, a device, a socket
    // or a folder put in the file's place is refused as not a regular
    // file without being opened at all. A link is left to the open
    // below, which refuses it as a link by name; the type of what does
    // open is read from the opened file as well.
    let probe = format!("/proc/self/fd/{}/{}", held.as_raw_fd(), last);
    let meta = std::fs::symlink_metadata(&probe).map_err(|e| walk_why(e, &probe, &shown))?;
    if !meta.file_type().is_file() && !meta.file_type().is_symlink() {
        return Err(format!("{shown} is not a regular file"));
    }
    let file = open_below(&held, last, None).map_err(|(e, at)| walk_why(e, &at, &shown))?;
    let file_why = owners.and_then(|owners| held_why(&file, &shown, |uid| owners.file_why(uid)));
    if let Some(why) = file_why {
        return Err(why);
    }
    Ok(file)
}

/// A path part the client walk may open: not empty, holding no slash,
/// and neither `.` nor `..`.
fn plain_part(part: &str) -> bool {
    !part.is_empty() && !part.contains('/') && part != "." && part != ".."
}

/// Why the factory name `name` is not one a folder can hold: not empty,
/// no slash, not `.` nor `..`; with no slash the name is one path part,
/// so the joined folder holds no dot segment either. The load checks
/// names too; the rule is made at the open as well.
fn name_why(name: &str) -> Option<String> {
    if name.is_empty() || name.contains('/') || name == "." || name == ".." {
        return Some(format!(
            "the factory name {name:?} is not one a folder can hold"
        ));
    }
    None
}

/// The refusal of `what`, naming the expected folder of factory `name`
/// and why the file cannot be taken from there. `name` is one the
/// grammar of [`name_why`] accepts, so the expected folder is one
/// folder name, never a path of several parts.
fn not_under(what: &str, name: &str) -> String {
    format!(
        "{what} is not under /etc/industry/upstream/{name}/: as root the client files are taken only from this factory's folder"
    )
}

/// Why the walked `parts` are not this factory's client file parts, or
/// None when they are. As root the two files sit only under this
/// factory's own folder, `/etc/industry/upstream/<name>/`, the one the
/// deploy guide's example uses: [`name_why`] first, before the name
/// joins that folder; then the parts the walk will open, each through
/// `/proc/self/fd` with `O_NOFOLLOW`, must begin `etc`, `industry`,
/// `upstream` and `name`, and hold at least the file's name after them,
/// every part a plain one ([`plain_part`]). The refusal names the parts
/// and the expected folder, never a byte of the file: root is not
/// steered to another factory's key, or to a certificate authority's,
/// sitting in root's own folders.
fn client_folder_why(name: &str, parts: &[&str]) -> Option<String> {
    if let Some(why) = name_why(name) {
        return Some(why);
    }
    let takes = matches!(parts, [etc, industry, upstream, own, rest @ ..]
        if *etc == "etc"
            && *industry == "industry"
            && *upstream == "upstream"
            && *own == name
            && !rest.is_empty());
    if !takes || !parts.iter().all(|part| plain_part(part)) {
        return Some(not_under(&format!("/{}", parts.join("/")), name));
    }
    None
}

/// Root's open of one of factory `name`'s client files, and the seam
/// the order's laws use: the folder rule first, on the setting's parts,
/// then the walk. Nothing of the filesystem is touched before the
/// folder rule answers: the path is checked by its own text split on
/// `/` alone, normalised nowhere, so a path outside the folder, one
/// holding a `.`, a `..` or an empty part, and one ending in a slash or
/// in `/.` are refused with the same words whether the path is missing,
/// a folder or a link, and the refusal tells nothing of what stands
/// there. The refusal of the rule names the setting, the value as
/// written and the expected folder; a link found later is refused by the walk
/// of [`open_under`], which names the part that is a link, with its own
/// words. Production passes `/`, root's [`Owners`] and the factory's name
/// ([`client_files`]); the laws pass their own folder and euid, as the
/// walk's laws do.
pub(crate) fn open_client_file(
    start: &Path,
    owners: Owners,
    name: &str,
    at: &str,
    key: &str,
    path: &Path,
) -> Result<std::fs::File, String> {
    let parts = match client_walk_parts(name, path) {
        Ok(parts) => parts,
        Err(why) => return Err(format!("{at}: {key} {why}")),
    };
    open_client_under(start, owners, name, &parts).map_err(|why| format!("{at}: {key} {why}"))
}

/// Root's folder rule and the walk beneath it, on parts already taken:
/// [`client_folder_why`] first, then the walk of [`open_under`] from
/// `start` with the expected `owners`. Production reaches it through
/// [`open_client_file`], which holds the setting's path to the rule
/// first and passes on the parts it read from that path; the laws call
/// it with their own parts, folder and euid. Since every accepted part
/// is plain and the walk follows no link, the walked path equals the
/// checked parts: the comparison is on the walked path, never a string
/// prefix of the setting's value. The walk, the owner rule and every
/// other check stay on top, unchanged.
pub(crate) fn open_client_under(
    start: &Path,
    owners: Owners,
    name: &str,
    parts: &[&str],
) -> Result<std::fs::File, String> {
    if let Some(why) = client_folder_why(name, parts) {
        return Err(why);
    }
    open_under(start, owners, parts)
}

/// The parts of `path` as root's client read takes them, or the refusal
/// of the folder rule, with no filesystem call on the way: [`name_why`]
/// first, before the name joins any expected folder; then the setting's
/// own text, split on `/`, read as it is written and normalised
/// nowhere: the value must begin `/`, and after it every part must be
/// UTF-8 text and a plain one ([`plain_part`] says what plain is), so a
/// `.` or a `..` part anywhere, a doubled slash, a trailing slash and a
/// trailing `/.` are each refused, by [`client_folder_why`]'s own words
/// naming the setting, the value as written and the expected folder,
/// before the walk of [`open_under`] ever sees the path. Ok gives the
/// parts the walk opens; every part is plain and the walk follows no
/// link, so the walked path equals these parts (decision 1446's
/// comparison, on the walked path, not a string prefix), and the name
/// grammar and the prefix check of [`client_folder_why`] follow as
/// they always did.
fn client_walk_parts<'p>(name: &str, path: &'p Path) -> Result<Vec<&'p str>, String> {
    use std::os::unix::ffi::OsStrExt;
    if let Some(why) = name_why(name) {
        return Err(why);
    }
    // The refusal always names the value as written, never the parts
    // rebuilt from it: an operator must be able to tell which setting
    // text was wrong.
    let written = path.display().to_string();
    let Some(rest) = path.as_os_str().as_bytes().strip_prefix(b"/") else {
        return Err(not_under(&written, name));
    };
    let mut parts = Vec::new();
    for raw in rest.split(|b| *b == b'/') {
        let Ok(part) = std::str::from_utf8(raw) else {
            return Err(not_under(&written, name));
        };
        if !plain_part(part) {
            return Err(not_under(&written, name));
        }
        parts.push(part);
    }
    if let Some(why) = client_folder_why(name, &parts) {
        return Err(why);
    }
    Ok(parts)
}

/// The parts of `path` as the read by a process that is not root walks
/// them: the same text root's read takes ([`client_walk_parts`]), minus
/// the folder rule, which is root's alone. The value must begin `/`, and
/// after it every part must be UTF-8 text and a plain one ([`plain_part`]
/// says what plain is), so a path that is not absolute, one holding a `.`
/// or a `..` part, one holding a doubled slash and one ending in a slash
/// or in `/.` are each refused naming the path as written and what is
/// wrong with the part (an empty part, a `.` part, a `..` part, a part
/// that is not UTF-8 text), before the walk of [`open_unowned`] ever
/// opens a part. The load's path rule checks only that the two client
/// settings are absolute paths, and nothing more: a path with a `.` part,
/// a doubled slash or a trailing slash loads, and this refusal is what
/// stops such a setting on the read, where the fix is to write the plain
/// absolute path the load's rule takes. The words "not an absolute path"
/// belong to the first case alone: an absolute path is never refused as
/// non absolute.
fn walk_parts(path: &Path) -> Result<Vec<&str>, String> {
    use std::os::unix::ffi::OsStrExt;
    let written = path.display().to_string();
    let Some(rest) = path.as_os_str().as_bytes().strip_prefix(b"/") else {
        return Err(format!(
            "{written} is not an absolute path: it does not begin with /"
        ));
    };
    let bad = |what: &str| -> Result<Vec<&str>, String> {
        Err(format!(
            "{written} is not a path of plain parts the walk can open one part at a time from /: it holds {what}"
        ))
    };
    let mut parts = Vec::new();
    for raw in rest.split(|b| *b == b'/') {
        let Ok(part) = std::str::from_utf8(raw) else {
            return bad("a part that is not UTF-8 text");
        };
        if part.is_empty() {
            return bad("an empty part");
        }
        if part == "." {
            return bad("a `.` part");
        }
        if part == ".." {
            return bad("a `..` part");
        }
        parts.push(part);
    }
    Ok(parts)
}

/// The whole labels of a key section the adapter host reads as its
/// credential: PKCS#8, SEC1 and PKCS#1, the three its
/// `PrivateKeyDer::from_pem_slice` takes (tehas-factory
/// `console/adapter/src/egress/config.rs`, "The credential of its key,
/// PEM: PKCS#8, SEC1 or PKCS#1"). Any other label, an OpenSSH one, a DSA
/// one and an encrypted one among them, names a credential the host
/// refuses, and the factory's unit stops with 78 at start on it.
const READABLE_LABELS: [&[u8]; 3] = [b"PRIVATE KEY", b"EC PRIVATE KEY", b"RSA PRIVATE KEY"];

/// Whether the PEM text `pem` holds a key section the adapter host can
/// read: a line opening one whose label is whole one of
/// [`READABLE_LABELS`], closed by the END line of the same label. Only
/// the opening and closing lines are read, never the text between them
/// (ruling 1286): the key is never decoded here. A label the host does
/// not read is refused as a missing one is, and the refusal names the
/// three the host reads ([`readable_labels`]), so an operator holding a
/// file that says another one knows what to change. A line that opens a
/// section and does not read is refused too, as the host's own reader
/// refuses the whole file on it (`IllegalSectionStart`): a file holding
/// one never reaches the section after it there, so the load must not
/// take it either. And a section holding a line that begins `-----END `
/// and does not close it is refused too: the host's reader takes such a
/// line for body and stops on it, so a file holding one never reads
/// there, and the load must not take it either. Labels only throughout,
/// no decoding (ruling 1286), and no refusal quotes a byte of the file.
fn private_key_labelled(pem: &[u8]) -> Result<bool, String> {
    let mut open: Option<&[u8]> = None;
    for line in pem.split(|b| *b == b'\n' || *b == b'\r') {
        if line.starts_with(b"-----BEGIN ") {
            open = Some(begin_label(line)?);
            continue;
        }
        let Some(label) = open else {
            continue;
        };
        let ends = line
            .strip_prefix(b"-----END ")
            .and_then(|rest| rest.strip_prefix(label))
            .is_some_and(|rest| rest.starts_with(b"-----"));
        if ends {
            if READABLE_LABELS.contains(&label) {
                return Ok(true);
            }
            open = None;
        } else if line.starts_with(b"-----END ") {
            return Err("a section in it holds an END line that does not close it".to_owned());
        }
    }
    Ok(false)
}

/// The upstream names a factory may not set, the longest first, so a
/// refusal names the longest of them the text holds where it matched.
/// The fifth refused name, [`BOT_LOGIN`], shares no prefix with these,
/// so the scan of the shared prefix below never reaches it and
/// [`upstream_in_env`] looks for it whole in the plain text.
const REFUSED_NAMES: [&str; 4] = [
    "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
    "TEHAS_ADAPTER_UPSTREAM_CERT",
    UPSTREAM_SPKI,
    UPSTREAM,
];

/// Why a factory's own `instance.env` may not carry what it sets of the
/// adapter upstream's settings, `TEHAS_ADAPTER_UPSTREAM` and every name
/// that begins so, and `TEHAS_BOT_LOGIN`, the fifth line of that block,
/// one reason a name, naming it and never its value: industry writes the
/// upstream from `[gateway]` ([`adapter_upstream`]), the client
/// certificate's are not a factory's to set by hand either, and the
/// login the gateway's minted tokens act as is industry's to write too,
/// beside the four and only when the kit opens the word that loads it
/// ([`bot_login_line`]). The refusal reads the factory's own text, never
/// what the push appends: the line industry writes itself passes.
///
/// The threat model is the factory's own for this file (tehas-factory
/// `console/ops/src/config.rs`): instance.env is the operator's own code,
/// and the check guards against a mistake, not against a file crafted to
/// pass it. So it refuses every plain spelling, and reads no shell
/// grammar to do so: once quotes, backslash newlines and carriage returns
/// are taken out, any text that holds `TEHAS_ADAPTER_UPSTREAM` is refused,
/// an assignment, an `export`, a `declare` or a `readonly` naming it, an
/// `eval`, a value, a comment and a here document alike, and any text
/// that holds `TEHAS_BOT_LOGIN` the same. A name the shell builds from
/// pieces the text does not hold whole (a backslash inside it, an ANSI-C
/// string, a variable) is a crafted file, and passes. The
/// refusal names the longest of [`REFUSED_NAMES`] the text holds where it
/// matched, and nothing after it. The load refuses the factory for any,
/// and so does the push ([`instance_env`](crate::view::instance_env)).
pub(crate) fn upstream_in_env(text: &str) -> Vec<String> {
    let plain = plain_text(text);
    let mut names: std::collections::BTreeSet<&str> = plain
        .match_indices(UPSTREAM)
        .map(|(at, _)| {
            REFUSED_NAMES
                .into_iter()
                .find(|name| plain[at..].starts_with(name))
                .unwrap_or(UPSTREAM)
        })
        .collect();
    // The fifth name shares no prefix with the four, so the scan above
    // never reaches it: the plain text holds it whole, or does not.
    if plain.contains(BOT_LOGIN) {
        names.insert(BOT_LOGIN);
    }
    names
        .into_iter()
        .map(|name| {
            // The four lines name the listener; the login line is
            // industry's for its own reason, beside the block.
            let why = if name == BOT_LOGIN {
                "beside the upstream block when the kit opens the login word"
            } else {
                "for the gateway's adapter listener"
            };
            format!("{name} is industry's to write {why}, never a factory's own; take it out")
        })
        .collect()
}

/// `text` without quotes, backslash newlines and carriage returns, so that a
/// name in it reads the same however it is spelled.
pub(crate) fn plain_text(text: &str) -> String {
    let plain: String = text
        .chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\r'))
        .collect();
    plain.replace("\\\n", "")
}

/// The sha256 of a certificate's subject public key, the whole DER of its
/// `SubjectPublicKeyInfo` (the pin a factory holds of the gateway, and the
/// gateway of a factory). None for a certificate, DER, that does not parse.
pub fn spki_sha256(cert: &[u8]) -> Option<[u8; 32]> {
    let der = rustls_pki_types::CertificateDer::from(cert);
    let parsed = webpki::EndEntityCert::try_from(&der).ok()?;
    let digest = ring::digest::digest(
        &ring::digest::SHA256,
        parsed.subject_public_key_info().as_ref(),
    );
    digest.as_ref().try_into().ok()
}

/// What the load reads of a server certificate: the sha256 of its key, and
/// whether it names `host`. The file at `path` is PEM, read by
/// [`certificates`]: every CERTIFICATE section must read, and the
/// certificate is the first, the one the listener shows first. Its key
/// must be of a type, curve, RSA modulus size and exponent the load takes
/// for the listener ([`servable`]); what the certificate does not show of
/// the key is not checked here. The load never decodes a key section: a
/// section of any other label, a private key's among them, is passed over
/// without being decoded, even when its text is not base64.
/// `Err` says why the certificate cannot be taken.
pub(crate) fn server_cert(path: &Path, host: &str) -> Result<([u8; 32], Names), String> {
    let pem = std::fs::read(path).map_err(|e| e.to_string())?;
    let chain = certificates(&pem)?;
    let first = chain.first().ok_or("no certificate in it")?;
    let parsed = webpki::EndEntityCert::try_from(first)
        .map_err(|e| format!("its first certificate does not parse: {e}"))?;
    servable(&parsed.subject_public_key_info())?;
    let pin = spki_sha256(first).ok_or("its first certificate does not parse")?;
    let mut exact = false;
    let mut wildcard = false;
    for name in parsed.valid_dns_names() {
        match name.strip_prefix("*.") {
            Some(parent) => {
                wildcard |= host
                    .split_once('.')
                    .is_some_and(|(_, rest)| rest.eq_ignore_ascii_case(parent));
            }
            None => exact |= name.eq_ignore_ascii_case(host),
        }
    }
    let names = if wildcard {
        Names::Wildcard
    } else if exact {
        Names::Exact
    } else {
        Names::None
    };
    Ok((pin, names))
}

/// The CERTIFICATE sections of the PEM text `pem`, in order, each decoded
/// alone. Sections are found by their BEGIN and END lines first, split as
/// the listener's PEM reader splits them (rustls-pki-types `pem.rs`), and a
/// section of any other label is passed over without its text being
/// decoded, so no private key byte is ever decoded here. A section with no
/// END line, or one that begins before the one before it ends, is refused,
/// as is a BEGIN line the listener's reader refuses.
fn certificates(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
    let mut chain = Vec::new();
    // The label of the open section and where its BEGIN line starts.
    let mut open: Option<(&[u8], usize)> = None;
    let mut at = 0;
    for line in pem.split(|b| *b == b'\n' || *b == b'\r') {
        let start = at;
        let end = start + line.len();
        at = end + 1;
        if line.starts_with(b"-----BEGIN ") {
            if open.is_some() {
                return Err("a section in it begins before the one before it ends".to_owned());
            }
            open = Some((begin_label(line)?, start));
            continue;
        }
        let Some((label, begin)) = open else {
            continue;
        };
        let ends = line
            .strip_prefix(b"-----END ")
            .and_then(|rest| rest.strip_prefix(label))
            .is_some_and(|rest| rest.starts_with(b"-----"));
        if !ends {
            continue;
        }
        open = None;
        if label == b"CERTIFICATE" {
            let cert = CertificateDer::from_pem_slice(&pem[begin..end])
                .map_err(|e| format!("a certificate in it does not read: {e}"))?;
            chain.push(cert);
        }
    }
    match open {
        Some(_) => Err("a section in it has no END line".to_owned()),
        None => Ok(chain),
    }
}

/// The label of a BEGIN line, as the listener's PEM reader takes it: the
/// text after `-----BEGIN ` up to a trailer of exactly five dashes, spaces
/// at the end of the line passed over.
fn begin_label(line: &[u8]) -> Result<&[u8], String> {
    let (mut dashes, mut pos) = (0, line.len());
    for (i, &b) in line.iter().enumerate().rev() {
        match b {
            b'-' => {
                dashes += 1;
                pos = i;
            }
            b' ' => continue,
            _ => break,
        }
    }
    match line.get(11..pos) {
        Some(label) if dashes == 5 => Ok(label),
        _ => Err("a section in it begins with a line that does not read".to_owned()),
    }
}

/// The keys the load takes for the listener, the one list of them, said in
/// every refusal of a certificate's key.
const SERVED: &str = "RSA of 2048, 3072 or 4096 bits with an odd public exponent of 65537 to 2^33 - 1, ECDSA P-256 or P-384 with an uncompressed point, or Ed25519";

/// Whether the key of a certificate whose `SubjectPublicKeyInfo`, DER with
/// its outer SEQUENCE, is `spki` is one the load takes for the adapter
/// listener. The listener's provider is ring's in rustls (gateway
/// `adapter/tls.rs`), whose key provider loads an RSA key of 2048, 3072 or
/// 4096 bits ([`rsa`]) with a public exponent of 65537 to 2^33 - 1, odd, an
/// ECDSA key on P-256 or P-384, or an Ed25519 key, and serves a certificate
/// only when its key is that key's own, in the same encoding:
/// rsaEncryption, an uncompressed curve point, or the 32 byte Ed25519 key.
/// This checks what the certificate shows: the key type, the curve and its
/// point's encoding, and the RSA modulus size and exponent. Any other is
/// refused, naming what it is. It cannot see how an RSA key was made, so a
/// key the listener still refuses, such as one of more than two primes, is
/// taken here. For `adapter_cert` that key is found when the gateway
/// starts. The gateway does not load the key of `adapter_cert_next` until
/// it is moved onto it as `adapter_cert`, so for the next certificate that
/// key is found only then, after factories already hold its pin.
pub(crate) fn servable(spki: &[u8]) -> Result<(), String> {
    use rustls_pki_types::alg_id;
    let refuse = |kind: &str| {
        Err(format!(
            "its key, {kind}, is not one the load takes for the adapter listener: it takes {SERVED}"
        ))
    };
    let Some((alg, key)) = der(spki, SEQUENCE)
        .filter(|(_, rest)| rest.is_empty())
        .and_then(|(body, _)| der(body, SEQUENCE))
        .and_then(|(alg, rest)| Some((alg, der(rest, BIT_STRING)?)))
        .filter(|(_, (_, rest))| rest.is_empty())
        .and_then(|(alg, (bits, _))| Some((alg, bits.strip_prefix(&[0])?)))
    else {
        return refuse("one whose encoding does not read");
    };
    let point = |len: usize, kind: &str| {
        if key.len() == len && key.first() == Some(&4) {
            Ok(())
        } else {
            refuse(&format!("{kind} with a point not written uncompressed"))
        }
    };
    if alg == alg_id::ED25519.as_ref() {
        if key.len() == 32 {
            Ok(())
        } else {
            refuse("Ed25519 of another length")
        }
    } else if alg == alg_id::ECDSA_P256.as_ref() {
        point(65, "ECDSA P-256")
    } else if alg == alg_id::ECDSA_P384.as_ref() {
        point(97, "ECDSA P-384")
    } else if alg == alg_id::RSA_ENCRYPTION.as_ref() {
        rsa(key).or_else(|kind| refuse(&kind))
    } else if alg == alg_id::ED448.as_ref() {
        refuse("Ed448")
    } else if alg == alg_id::ECDSA_P521.as_ref() {
        refuse("ECDSA P-521")
    } else if alg == alg_id::ECDSA_P256K1.as_ref() {
        refuse("ECDSA secp256k1")
    } else if alg.starts_with(OID_DSA) {
        refuse("DSA")
    } else if alg.starts_with(OID_RSA_PSS) {
        refuse("RSA-PSS")
    } else if alg.starts_with(OID_EC_PUBLIC_KEY) {
        refuse("ECDSA on another curve")
    } else {
        refuse("of another algorithm")
    }
}

/// Whether an RSA public key, DER, has the modulus size and exponent the
/// load takes: a modulus of 2048, 3072 or 4096 bits and an odd public
/// exponent of 65537 to 2^33 - 1. `Err` names the key.
///
/// ring 0.17 takes a private key of two primes only, with a modulus of
/// 2048 to 4096 bits whose primes are each half its length, rounded up,
/// and a multiple of 512 bits (`rsa/keypair.rs`, `PrivatePrime::new`), so
/// a modulus of 2047 to 2048, 3071 to 3072 or 4095 to 4096 bits. One bit
/// short of the round size it takes only for some primes, so those are
/// refused here though the listener serves some of them: for those the
/// load fails closed. The public key does not show how the key was made,
/// so a modulus of the round size whose key the listener still refuses,
/// one of more than two primes or of primes not each half its length, is
/// taken here: for `adapter_cert` it is found when the gateway starts, and
/// for `adapter_cert_next` only when the gateway is moved onto it as
/// `adapter_cert`, after factories already hold its pin.
fn rsa(key: &[u8]) -> Result<(), String> {
    let unread = || "RSA whose key does not read".to_owned();
    let (body, rest) = der(key, SEQUENCE).ok_or_else(unread)?;
    let (n, body) = der(body, INTEGER).ok_or_else(unread)?;
    let (e, body) = der(body, INTEGER).ok_or_else(unread)?;
    if !rest.is_empty() || !body.is_empty() {
        return Err(unread());
    }
    let n = match n {
        [0, rest @ ..] => rest,
        n => n,
    };
    let bits = match n.first() {
        Some(top) => n.len() * 8 - top.leading_zeros() as usize,
        None => 0,
    };
    if ![2048, 3072, 4096].contains(&bits) {
        return Err(format!("RSA of {bits} bits"));
    }
    let e = match e {
        [0, rest @ ..] => rest,
        e => e,
    };
    let value = (e.len() <= 5).then(|| e.iter().fold(0u64, |v, b| v << 8 | u64::from(*b)));
    match value {
        Some(v) if (65537..1 << 33).contains(&v) && v % 2 == 1 => Ok(()),
        _ => Err("RSA with a public exponent ring does not take".to_owned()),
    }
}

const SEQUENCE: u8 = 0x30;
const BIT_STRING: u8 = 0x03;
const INTEGER: u8 = 0x02;
/// The DER of the OID `id-dsa`, 1.2.840.10040.4.1, with its tag and length.
const OID_DSA: &[u8] = &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01];
/// The DER of the OID `id-RSASSA-PSS`, 1.2.840.113549.1.1.10.
const OID_RSA_PSS: &[u8] = &[
    0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a,
];
/// The DER of the OID `id-ecPublicKey`, 1.2.840.10045.2.1.
const OID_EC_PUBLIC_KEY: &[u8] = &[0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];

/// The contents of the DER element of `tag` that `input` starts with, and
/// what follows it. None when it starts with another tag or does not read.
fn der(input: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&t, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    if t != tag {
        return None;
    }
    let (len, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        0x81..=0x84 => {
            let n = usize::from(first & 0x7f);
            if rest.len() < n {
                return None;
            }
            let (len, rest) = rest.split_at(n);
            (
                len.iter().fold(0usize, |v, b| v << 8 | usize::from(*b)),
                rest,
            )
        }
        _ => return None,
    };
    (rest.len() >= len).then(|| rest.split_at(len))
}

/// How a server certificate's subject alternative names hold the host: a
/// dNSName equal to it, a wildcard over it, or neither. A common name is
/// never read, as no client of today reads one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Names {
    Exact,
    Wildcard,
    None,
}

/// The address a factory is given for `host` and `port`, written as the
/// factory's rule takes it: `https://<host>`, with `:<port>` unless it is
/// 443. A host or a port the rule refuses is refused here, before anything
/// is written.
pub(crate) fn upstream_value(host: &str, port: u16) -> Result<String, String> {
    if !is_host_name(host) {
        return Err(format!(
            "{host:?} is not a lower case host name, which a factory refuses as its upstream"
        ));
    }
    if port == 0 {
        return Err("port 0, which a factory refuses as its upstream's".to_owned());
    }
    let value = if port == HTTPS_PORT {
        format!("https://{host}")
    } else {
        format!("https://{host}:{port}")
    };
    if is_upstream(&value) {
        Ok(value)
    } else {
        Err(format!("{value:?} is a shape a factory refuses"))
    }
}

/// The pins a factory is given, the current first: each sha256 in 64 lower
/// case hex digits, split by one space. None, more than two, or two equal
/// are refused here, as the factory refuses them.
pub(crate) fn pins_value(pins: &[[u8; 32]]) -> Result<String, String> {
    match pins {
        [] => Err("no pin, which a factory refuses beside an upstream".to_owned()),
        [a, b] if a == b => Err("two equal pins, which a factory refuses".to_owned()),
        [_] | [_, _] => {
            let value = pins.iter().map(hex).collect::<Vec<_>>().join(" ");
            if is_pins(&value) {
                Ok(value)
            } else {
                Err(format!("{value:?} is a shape a factory refuses"))
            }
        }
        _ => Err(format!(
            "{} pins, which a factory refuses: at most two, the current and the next",
            pins.len()
        )),
    }
}

/// The fifth line of the adapter upstream's block, `TEHAS_BOT_LOGIN=<login>`,
/// the login the gateway's minted tokens act as and the factory's pushes
/// therefore carry. Refused, naming the login, is one that does not end in
/// `[bot]` with before it a slug the queue's rule takes
/// ([`queue::login::is_app_slug`]): the mint answers only such logins, and a
/// login it could not answer as never reaches a factory's instance.env.
/// [`instance_env`](crate::view::instance_env) quotes the value as it does
/// the four above; the line reaches a factory only beside them, and only
/// once its kit's words open the word that loads it.
pub(crate) fn bot_login_line(login: &str) -> Result<String, String> {
    let slug = login.strip_suffix("[bot]").ok_or_else(|| {
        format!("{login:?} is not a bot login: a login a mint acts as ends [bot]")
    })?;
    if !queue::login::is_app_slug(slug) {
        return Err(format!(
            "{login:?} is not a login a mint acts as: its slug is not one the queue takes"
        ));
    }
    Ok(format!("{BOT_LOGIN}={login}"))
}

fn hex(pin: &[u8; 32]) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

// The factory's rules, as tehas-app/tehas-factory#4665 wrote them.

/// `https://<host>` or `https://<host>:<port>`, the port 1 to 65535 with
/// no leading zero.
pub(crate) fn is_upstream(v: &str) -> bool {
    let Some(rest) = v.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    is_host_name(host) && port.is_none_or(|p| leading(p, 5) && p.parse::<u16>().is_ok())
}

/// A DNS name in lower case: 1 to 253 bytes, labels of 1 to 63 of a-z, 0-9
/// and inner dashes. A last label of digits alone, or of `0x` and hex
/// digits alone (none included), is a number to the URL standard's host
/// parser and makes the host an IPv4 address, so neither is.
pub(crate) fn is_host_name(s: &str) -> bool {
    let number = |l: &str| {
        all_digits(l)
            || l.strip_prefix("0x")
                .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    (1..=253).contains(&s.len())
        && s.split('.').all(label)
        && s.rsplit('.').next().is_some_and(|last| !number(last))
}

/// One or two sha256 in 64 lower case hex digits, split by one space, the
/// two different.
pub(crate) fn is_pins(v: &str) -> bool {
    let sha256 =
        |p: &str| p.len() == 64 && p.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match v.split(' ').collect::<Vec<_>>().as_slice() {
        [a] => sha256(a),
        [a, b] => sha256(a) && sha256(b) && a != b,
        _ => false,
    }
}

/// An absolute path: `/`, then segments split by `/`, each one or more
/// ASCII letters, digits, `.`, `_` or `-`, and no `..` anywhere in it, even
/// inside a segment.
pub(crate) fn is_path(v: &str) -> bool {
    v.strip_prefix('/').is_some_and(|rest| {
        rest.split('/').all(|p| {
            !p.is_empty()
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
    }) && !v.contains("..")
}

/// Digits alone, at least one.
fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// 1 to `max` digits, with no leading zero.
fn leading(s: &str, max: usize) -> bool {
    all_digits(s) && s.len() <= max && !s.starts_with('0')
}
