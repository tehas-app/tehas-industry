//! `tehas` on the host, for `tehas industry`. The host runs no factory, so it
//! has no tehas of its own; tehas releases a small one for such a machine,
//! the front, which runs `tehas-<part>` from PATH. `init` and every upgrade
//! put the front `vendor/tehas-front.pin` names in place as
//! `/usr/local/bin/tehas`, a link to the file in `/usr/local/lib/industry`.
//! The pin holds the front's hash, taken by `cargo xtask tehas front <tag>`
//! after it checked tehas's signature, so the host checks its download
//! against a hash industry's own signed release carries.
//!
//! A `tehas` that is not that link is someone else's and is left.

use std::path::{Path, PathBuf};

use provision::create::Runner;
use provision::layout::Layout;

/// Where tehas's releases are.
pub const REPO: &str = "tehas-app/tehas";

/// The command a person types.
pub const PROGRAM: &str = "tehas";

const PIN: &str = include_str!("../../../vendor/tehas-front.pin");

/// The front a pin names: its tag, its file in that release, and the file's
/// SHA-256 in lowercase hex.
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

/// A pin's text: `tag <tag>` and `file <sha256> tehas-front-<tag>-linux-x86_64`.
/// Anything else is refused, so a pin cannot name a file outside the
/// directory or a front of another tag.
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
    if file != format!("tehas-front-{tag}-linux-x86_64") {
        return Err(format!(
            "the front's pin: {file:?} is not the front of {tag}"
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
/// under a test's root reads the same.
fn link_text(file: &str) -> PathBuf {
    Path::new("../lib/industry").join(file)
}

/// Whether a link's text is one industry wrote.
fn is_ours(text: &Path) -> bool {
    text.parent() == Some(Path::new("../lib/industry"))
        && text
            .file_name()
            .and_then(|f| f.to_str())
            .is_some_and(|f| f.starts_with("tehas-front-"))
}

/// Put the front of `pin` in place, for a host of `arch`. What to say when
/// something changed or was left, `None` when all was as it should be. An
/// error is said by the caller and stops nothing: `industry` still runs.
pub fn install<R: Runner>(
    r: &R,
    l: &Layout,
    pin: &Pin,
    arch: &str,
) -> Result<Option<String>, String> {
    let link = l.bin().join(PROGRAM);
    let shown = link.display();
    let want = link_text(&pin.file);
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
    let target = dir.join(&pin.file);
    let have = std::fs::read(&target).ok();
    let fetched = if have.as_deref().map(sha256_hex) == Some(pin.sha256.clone()) {
        false
    } else {
        fetch(r, &dir, pin)?;
        true
    };
    if current.as_deref() == Some(want.as_path()) && !fetched {
        return Ok(None);
    }
    std::fs::create_dir_all(l.bin()).map_err(|e| format!("{}: {e}", l.bin().display()))?;
    let fresh = l.bin().join(".tehas.new");
    let _ = std::fs::remove_file(&fresh);
    std::os::unix::fs::symlink(&want, &fresh).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &link).map_err(|e| format!("{shown}: {e}"))?;
    remove_others(&dir, &pin.file);
    Ok(Some(format!(
        "{shown}: the front of tehas {}, for tehas industry",
        pin.tag
    )))
}

/// Download the front into `dir`, check it against the pin's hash, and make
/// it the pin's file, mode 755. A download that does not match is removed.
fn fetch<R: Runner>(r: &R, dir: &Path, pin: &Pin) -> Result<(), String> {
    let part = dir.join(".download");
    let _ = std::fs::remove_dir_all(&part);
    let what = format!("download the front of tehas {}", pin.tag);
    let got = provision::github::download_release(
        r,
        REPO,
        &pin.tag,
        std::slice::from_ref(&pin.file),
        &part,
        &provision::github::Reach::Anonymous,
    )
    .map_err(|e| format!("{what}: {e}"))
    .and_then(|()| {
        let path = part.join(&pin.file);
        let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if sha256_hex(&data) != pin.sha256 {
            return Err(format!(
                "{what}: {} is not the file industry pins; nothing was put in place",
                pin.file
            ));
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let target = dir.join(&pin.file);
        std::fs::rename(&path, &target).map_err(|e| format!("{}: {e}", target.display()))
    });
    let _ = std::fs::remove_dir_all(&part);
    got
}

/// The fronts of other tags, which no link names any more.
fn remove_others(dir: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("tehas-front-") && name != keep {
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
