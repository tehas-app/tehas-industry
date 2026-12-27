//! `tehas` on the host, for `tehas industry`. The host runs no factory, so it
//! has no tehas of its own; tehas releases a small one for such a machine,
//! the front, which runs `tehas-<part>` from PATH. `init` and every upgrade
//! put the front `vendor/tehas-front.pin` names in place as
//! `/usr/local/bin/tehas`, a link to the file in `/usr/local/lib/industry`.
//! The pin holds the front's hash, taken by `cargo xtask tehas front <tag>`
//! from the member `libexec/front/tehas-front` of the signed release
//! tarball, so the host reads the member out of that same tarball and
//! checks it against the pin before the link stands. A release of the 2.2
//! line holds no tehas-front file of its own: the front stands inside the
//! signed package alone (tehas-app/tehas-industry#3101).
//!
//! A `tehas` that is not that link is someone else's and is left.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use provision::layout::{self, Layout};
use tehas_ports::Site;

/// The most bytes the front member may unpack to: the front is a small
/// program, and a tar that claims more is refused where it stands.
const FRONT_MEMBER_MAX: u64 = 64 * 1024 * 1024;

/// The command a person types.
pub const PROGRAM: &str = "tehas";

const PIN: &str = include_str!("../../../vendor/tehas-front.pin");

/// The front a pin names: its tag, the member of the signed release
/// tarball that carries it, and the member's SHA-256 in lowercase hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub tag: String,
    pub file: String,
    pub sha256: String,
}

/// The pin this program carries.
pub fn pinned() -> Result<Pin, String> {
    parse(PIN)
}

/// A pin's text: `tag <tag>` and `file <sha256> libexec/front/tehas-front`.
/// Anything else is refused, so a pin cannot name a member outside the
/// release or a front of another tag.
pub fn parse(text: &str) -> Result<Pin, String> {
    let (mut tag, mut file) = (None, None);
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        match line.split(' ').collect::<Vec<_>>().as_slice() {
            ["tag", t] => tag = Some((*t).to_owned()),
            ["file", h, f] => file = Some(((*h).to_owned(), (*f).to_owned())),
            _ => return Err(format!("the front's pin: a line it cannot read: {line:?}")),
        }
    }
    let tag = tag.ok_or("the front's pin names no tag")?;
    let (sha256, file) = file.ok_or("the front's pin names no file")?;
    let good_tag = tag.starts_with('v')
        && tag.len() > 1
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if !good_tag {
        return Err(format!("the front's pin: {tag:?} is not a tag"));
    }
    if file != layout::TEHAS_FRONT_MEMBER {
        return Err(format!(
            "the front's pin: {file:?} is not the front member of a tehas release"
        ));
    }
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!("the front's pin: {sha256:?} is not a SHA-256"));
    }
    Ok(Pin { tag, file, sha256 })
}

/// The directory the fronts are kept in.
pub fn dir(l: &Layout) -> PathBuf {
    l.root.join("usr/local/lib/industry")
}

/// What `<bin>/tehas` points at when it is industry's: relative, so a host
/// under a test's root reads the same. The placed file carries the tag, as
/// the 2.1 front did, so an upgrade from 2.1 finds the old one beside it.
fn link_text(tag: &str) -> PathBuf {
    Path::new("../lib/industry").join(layout::tehas_front(tag))
}

/// Whether a link's text is one industry wrote.
fn is_ours(text: &Path) -> bool {
    text.parent() == Some(Path::new("../lib/industry"))
        && text
            .file_name()
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.starts_with(layout::TEHAS_FRONT))
}

/// Put the front of `pin` in place, for a host of `arch`. What to say when
/// something changed or was left, `None` when all was as it should be. An
/// error is said by the caller and stops nothing: `industry` still runs.
pub fn install(l: &Layout, pin: &Pin, arch: &str) -> Result<Option<String>, String> {
    install_from(l, pin, arch, || {
        provision::releases::stranger_site(l, settings::RELEASE_REPO_DEFAULT)
    })
}

/// [`install`] over a release reader made only where bytes are wanted:
/// production arrives through [`install`], the child host of the pinned
/// adapter, and the laws hand their fake site over the fake world.
pub fn install_from(
    l: &Layout,
    pin: &Pin,
    arch: &str,
    site: impl FnOnce() -> Result<Arc<dyn Site>, String>,
) -> Result<Option<String>, String> {
    let link = l.bin().join(PROGRAM);
    let shown = link.display();
    let want = link_text(&pin.tag);
    let current = match std::fs::symlink_metadata(&link) {
        Err(_) => None,
        Ok(m) if m.file_type().is_symlink() => {
            let text = std::fs::read_link(&link).map_err(|e| format!("{shown}: {e}"))?;
            if !is_ours(&text) {
                return Ok(Some(format!(
                    "{shown} is a link to {}, not industry's; left as it is",
                    text.display()
                )));
            }
            Some(text)
        }
        Ok(_) => {
            return Ok(Some(format!(
                "{shown} is a tehas of its own, not industry's; left as it is"
            )));
        }
    };
    if arch != "x86_64" {
        return Ok(Some(format!(
            "tehas {} has no front for {arch}; tehas industry waits for one",
            pin.tag
        )));
    }
    let dir = dir(l);
    let target = dir.join(layout::tehas_front(&pin.tag));
    let placed = std::fs::read(&target)
        .ok()
        .filter(|bytes| sha256_hex(bytes) == pin.sha256)
        .is_some();
    let fresh = if placed {
        false
    } else {
        fetch(&dir, pin, site)?;
        true
    };
    if current.as_deref() == Some(want.as_path()) && !fresh {
        return Ok(None);
    }
    std::fs::create_dir_all(l.bin()).map_err(|e| format!("{}: {e}", l.bin().display()))?;
    let fresh_link = l.bin().join(".tehas.new");
    let _ = std::fs::remove_file(&fresh_link);
    std::os::unix::fs::symlink(&want, &fresh_link)
        .map_err(|e| format!("{}: {e}", fresh_link.display()))?;
    std::fs::rename(&fresh_link, &link).map_err(|e| format!("{shown}: {e}"))?;
    remove_others(&dir, &layout::tehas_front(&pin.tag));
    Ok(Some(format!(
        "{shown}: the front of tehas {}, for tehas industry",
        pin.tag
    )))
}

/// The command that lays the front of the pin anew, whatever industry left
/// at its place: [`install`] is a part of it. An upgrade to the release that
/// runs is refused, so it is none.
const MENDS: &str = "sudo industry init --units-only";

/// What `check` says of `<bin>/tehas`, for a host of `arch`: nothing when
/// the link stands at the front of the pin, and one line naming what to
/// mend when it is missing on an arch whose release has a front, is
/// someone else's, or stands at a file that is not the front of the pin.
/// On an arch the release has no front for the installation puts no
/// program in place, so its absence is health and nothing is refused
/// (tehas-app/tehas-industry#3106); a link that is there and is someone
/// else's is refused on every arch.
pub fn refused(l: &Layout, pin: &Pin, arch: &str) -> Option<String> {
    if let Some(why) = not_ours(l) {
        return Some(why);
    }
    let link = l.bin().join(PROGRAM);
    let shown = link.display();
    match std::fs::symlink_metadata(&link) {
        Err(_) if arch != "x86_64" => None,
        Err(_) => Some(format!(
            "{shown} is missing: the front of tehas {} is not in place ({MENDS})",
            pin.tag
        )),
        Ok(_) => {
            if std::fs::read_link(&link).ok() != Some(link_text(&pin.tag)) {
                return Some(format!(
                    "{shown} is not the front of tehas {} ({MENDS})",
                    pin.tag
                ));
            }
            let good = std::fs::read(dir(l).join(layout::tehas_front(&pin.tag)))
                .ok()
                .filter(|bytes| sha256_hex(bytes) == pin.sha256)
                .is_some();
            (!good).then(|| {
                format!(
                    "{shown} does not read as the front of tehas {} ({MENDS})",
                    pin.tag
                )
            })
        }
    }
}

/// What [`refused`] says of a `<bin>/tehas` that is there and not industry's,
/// whichever release is in place.
pub(crate) fn not_ours(l: &Layout) -> Option<String> {
    let link = l.bin().join(PROGRAM);
    let shown = link.display();
    let m = std::fs::symlink_metadata(&link).ok()?;
    if !m.file_type().is_symlink() {
        return Some(format!("{shown} is a tehas of its own, not industry's"));
    }
    match std::fs::read_link(&link) {
        Ok(text) if is_ours(&text) => None,
        Ok(text) => Some(format!(
            "{shown} is a link to {}, not industry's",
            text.display()
        )),
        Err(e) => Some(format!("{shown}: {e}")),
    }
}

/// Read the front member out of the signed release tarball of the pin's
/// tag, check it against the pin's hash, and make it the placed file,
/// mode 755. A member that does not match is refused and nothing stands.
fn fetch(
    dir: &Path,
    pin: &Pin,
    site: impl FnOnce() -> Result<Arc<dyn Site>, String>,
) -> Result<(), String> {
    let what = format!("read the front of tehas {}", pin.tag);
    let part = dir.join(".download");
    let _ = std::fs::remove_dir_all(&part);
    let got = (|| {
        std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let tar = layout::tehas_tarball(&pin.tag);
        let site = site()?;
        provision::releases::download_release(
            &site,
            settings::RELEASE_REPO_DEFAULT,
            &pin.tag,
            std::slice::from_ref(&tar),
            &part,
        )
        .map_err(|e| format!("{what}: {e}"))?;
        let bytes = std::fs::read(part.join(&tar)).map_err(|e| format!("{tar}: {e}"))?;
        let member = provision::layout::tehas_member(
            bytes.as_slice(),
            &pin.tag,
            &pin.file,
            FRONT_MEMBER_MAX,
        )
        .map_err(|e| format!("{what}: {e}; nothing was put in place"))?;
        if sha256_hex(&member) != pin.sha256 {
            return Err(format!(
                "{what}: {} is not the member industry pins; nothing was put in place",
                pin.file
            ));
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(dir.join(".member"), &member)
            .map_err(|e| format!("the front member: {e}"))?;
        std::fs::set_permissions(dir.join(".member"), std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("the front member: {e}"))?;
        let target = dir.join(layout::tehas_front(&pin.tag));
        std::fs::rename(dir.join(".member"), &target)
            .map_err(|e| format!("{}: {e}", target.display()))
    })();
    let _ = std::fs::remove_dir_all(&part);
    got
}

/// The fronts of other tags, which no link names any more: the old front
/// an upgrade from 2.1 left goes with them (tehas-app/tehas-industry#3101).
fn remove_others(dir: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(layout::TEHAS_FRONT) && name != keep {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
