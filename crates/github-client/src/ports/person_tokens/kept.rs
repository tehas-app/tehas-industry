//! The people's refresh tokens, kept sealed per login: one file each,
//! named by the login in lower case, in a folder that is the owner's
//! alone. Each file is the token and its time sealed with AES-256-GCM
//! under the caller's key, with a nonce of its own, and the login bound in
//! as associated data: another key, a changed byte or a file moved to
//! another login's name does not open. A file is replaced whole, 0600.
//! The key's bytes, a token in clear and a file opened are wiped before
//! their memory is freed.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use tehas_ports::{At, Login, Secret, Token};
use zeroize::Zeroizing;

/// The first byte of a file: how it is sealed.
const VERSION: u8 = 1;
/// What the login is bound in after.
const BOUND: &[u8] = b"industry person refresh token 1\n";
/// The key's length, in bytes.
const KEY_LEN: usize = 32;

/// The people's refresh tokens in one folder.
#[derive(Clone)]
pub struct Kept {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    key: LessSafeKey,
}

// The key is left out (rule 5).
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("dir", &self.inner.dir)
            .finish_non_exhaustive()
    }
}

/// `text` as bytes, two hex digits each, or None: wiped when dropped.
fn unhex(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |b: u8| {
        char::from(b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    // Made whole first, so it never grows and leaves a copy behind.
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() / 2));
    for pair in text.as_bytes().chunks(2) {
        bytes.push(digit(pair[0])? << 4 | digit(pair[1])?);
    }
    Some(bytes)
}

impl Kept {
    /// The tokens kept in `dir`, sealed with `key`, 32 bytes as hex. The
    /// folder is made if it is not there, and made the owner's alone; a
    /// link in its place is refused.
    pub fn open(dir: &Path, key: &Secret) -> Result<Kept, String> {
        let bytes = unhex(key.expose())
            .filter(|b| b.len() == KEY_LEN)
            .ok_or_else(|| "the key of the kept tokens is not 32 bytes as hex".to_owned())?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes[..])
            .map_err(|_| "the key of the kept tokens is refused".to_owned())?;
        let shown = dir.display();
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {shown}: {e}"))?;
        let meta =
            std::fs::symlink_metadata(dir).map_err(|e| format!("cannot read {shown}: {e}"))?;
        if !meta.is_dir() {
            return Err(format!("{shown} is not a folder"));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot make {shown} the owner's alone: {e}"))?;
        Ok(Kept {
            inner: Arc::new(Inner {
                dir: dir.to_owned(),
                key: LessSafeKey::new(key),
            }),
        })
    }

    /// The file of `login`, or why it has none: text that is no GitHub
    /// login names no file.
    pub(crate) fn file_of(&self, login: &Login) -> Result<PathBuf, String> {
        let name = login.as_str();
        if !queue::login::is_login(name) {
            return Err("a kept token is named by a GitHub login, and this is none".to_owned());
        }
        Ok(self.inner.dir.join(name.to_ascii_lowercase()))
    }

    /// What the login of `file` is bound in with.
    fn aad(file: &Path) -> Vec<u8> {
        let name = file
            .file_name()
            .map(|n| n.as_encoded_bytes())
            .unwrap_or_default();
        [BOUND, name].concat()
    }

    /// `refresh` kept for `login`, in place of any kept before.
    pub fn keep(&self, login: &Login, refresh: &Token) -> Result<(), String> {
        let file = self.file_of(login)?;
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| "the system random source failed".to_owned())?;
        let token = refresh.secret.expose().as_bytes();
        // Room for the tag too, so the token in clear is never left behind
        // in a buffer that grew; wiped when dropped.
        let mut sealed =
            Zeroizing::new(Vec::with_capacity(8 + token.len() + AES_256_GCM.tag_len()));
        sealed.extend_from_slice(&refresh.until.secs().to_be_bytes());
        sealed.extend_from_slice(token);
        self.inner
            .key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(Self::aad(&file)),
                &mut *sealed,
            )
            .map_err(|_| "a token could not be sealed".to_owned())?;
        let mut bytes = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        bytes.push(VERSION);
        bytes.extend_from_slice(&nonce);
        bytes.extend_from_slice(&sealed);
        files::write_atomic(&file, &bytes, 0o600)
            .map_err(|e| format!("cannot keep the token of {}: {e}", login.as_str()))
    }

    /// The refresh token kept for `login`, past its time or not: None when
    /// none is kept. A file that does not open is an error: another key,
    /// a changed byte, or another login's file.
    pub fn take(&self, login: &Login) -> Result<Option<Token>, String> {
        let file = self.file_of(login)?;
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("cannot read the token of {}: {e}", login.as_str())),
        };
        let unopened = || {
            format!(
                "the kept token of {} does not open: another key, or a changed file",
                login.as_str()
            )
        };
        let (Some((&VERSION, rest)), true) = (bytes.split_first(), bytes.len() > 1 + NONCE_LEN)
        else {
            return Err(unopened());
        };
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| unopened())?;
        // Opened in place, so the token in clear is in this buffer alone,
        // wiped when dropped.
        let mut sealed = Zeroizing::new(sealed.to_vec());
        let open = self
            .inner
            .key
            .open_in_place(nonce, Aad::from(Self::aad(&file)), &mut sealed[..])
            .map_err(|_| unopened())?;
        if open.len() < 8 {
            return Err(unopened());
        }
        let (until, token) = open.split_at(8);
        let until = i64::from_be_bytes(until.try_into().map_err(|_| unopened())?);
        let token = std::str::from_utf8(token).map_err(|_| unopened())?;
        Ok(Some(Token::new(Secret::new(token), At::new(until))))
    }

    /// Nothing kept for `login` any more.
    pub fn forget(&self, login: &Login) -> Result<(), String> {
        let file = self.file_of(login)?;
        match std::fs::remove_file(&file) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!(
                "cannot forget the token of {}: {e}",
                login.as_str()
            )),
        }
    }
}
