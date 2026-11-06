//! The per-industry approval keys. They live on the laptop, outside any
//! repository, one per industry, readable by their owner only, and they
//! never leave the laptop: nothing here hands a key to a command.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

/// The length of a key, in bytes.
pub const KEY_LEN: usize = 32;

/// An approval key. Its `Debug` prints nothing of it.
pub struct Key(hmac::Key);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

impl Key {
    /// A key from its bytes, which must be `KEY_LEN` long.
    pub fn from_bytes(bytes: &[u8]) -> Option<Key> {
        (bytes.len() == KEY_LEN).then(|| Key(hmac::Key::new(hmac::HMAC_SHA256, bytes)))
    }

    pub(crate) fn hmac(&self) -> &hmac::Key {
        &self.0
    }
}

/// The keys directory under the laptop's config directory
/// (`$XDG_CONFIG_HOME`, or `~/.config`).
pub fn dir(config: &Path) -> PathBuf {
    config.join("industry-fleet/keys")
}

/// The key file of `industry` in `dir`.
pub fn path(dir: &Path, industry: &str) -> PathBuf {
    dir.join(format!("{industry}.key"))
}

/// The repository `start` is in: the nearest directory, `start` or above
/// it, that holds a `.git`.
pub fn repository(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|d| d.join(".git").exists())
        .map(Path::to_owned)
}

/// What `init` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Made {
    /// A new key at this path.
    Made(PathBuf),
    /// A key was there already, and is left as it was.
    Kept(PathBuf),
}

/// Make `industry`'s key in `dir` when it has none, from the system's
/// random source, at mode 0600. A key that is there is checked as `load`
/// checks it and left alone. `repo` is a repository the key must be
/// outside of.
pub fn init(dir: &Path, industry: &str, repo: Option<&Path>) -> Result<Made, String> {
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let file = path(dir, industry);
    if std::fs::symlink_metadata(&file).is_ok() {
        load(dir, industry, repo)?;
        return Ok(Made::Kept(file));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    outside(&file, dir, repo)?;
    let mut bytes = [0u8; KEY_LEN];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "the system random source failed".to_owned())?;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    out.write_all(&bytes)
        .and_then(|()| out.sync_all())
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Made::Made(file))
}

/// `industry`'s key from `dir`: a file only its owner can read, outside
/// `repo`, exactly `KEY_LEN` bytes. Every refusal names the path and no
/// message repeats a byte of the key.
pub fn load(dir: &Path, industry: &str, repo: Option<&Path>) -> Result<Key, String> {
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let file = path(dir, industry);
    let at = file.display();
    let meta = std::fs::symlink_metadata(&file)
        .map_err(|e| format!("{at}: {e}; make it with `industry-fleet init-keys {industry}`"))?;
    if !meta.is_file() {
        return Err(format!("{at}: not a file"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!("{at}: readable by others; chmod 600 it"));
    }
    outside(&file, dir, repo)?;
    let bytes = std::fs::read(&file).map_err(|e| format!("{at}: {e}"))?;
    Key::from_bytes(&bytes).ok_or_else(|| format!("{at}: not a {KEY_LEN}-byte key"))
}

fn outside(file: &Path, dir: &Path, repo: Option<&Path>) -> Result<(), String> {
    let Some(repo) = repo else {
        return Ok(());
    };
    let (Ok(dir), Ok(repo)) = (dir.canonicalize(), repo.canonicalize()) else {
        return Err(format!("{}: cannot resolve the path", file.display()));
    };
    if dir.starts_with(&repo) {
        return Err(format!(
            "{}: inside the repository; keys are kept outside it",
            file.display()
        ));
    }
    Ok(())
}
