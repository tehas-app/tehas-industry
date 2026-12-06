//! How the settings' own edits touch the checkout: `factory add`, `factory
//! set`, `pool set` and the tag bump read and write the settings files
//! there, and a person runs those commands as root on a host. The checkout
//! is in the `industry` user's home and that user can change it, so a read
//! or a write by path alone could follow a link into a file the settings
//! are not: run as root, that is every file on the host. The rule is the
//! copy's ([`super::rewrite::copy`], which is how root reads the tree at
//! all, `provision::layout::load_settings`): the way to the checkout is
//! walked from `/` with a link followed only while every folder above it is
//! root's, every name below it is seen unfollowed and owned, each file is
//! opened as the look saw it, and each write is staged beside it and
//! renamed, so no link is ever followed and a name swapped after the look
//! is refused. What is not the settings' own stops the command with its
//! path, before a byte is read or a file is changed: a link, a file of
//! another user's, one another hand can write, or one with a second name.

use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::rewrite::{ROOT, held_open, through, walked};

/// How a written file is kept: the mode and the owner of the file it
/// replaces, so a root-run edit leaves the file the checkout's user's, as
/// it was.
pub(crate) struct Kept {
    mode: u32,
    owner: (u32, u32),
}

/// What a look at a name in the checkout must see for an edit to go on.
/// `leaf` says whether the name holds the settings' file or a folder above
/// it. A group of the settings owner's choosing may write along with them;
/// what stops an edit is a name anyone outside it can write, for that is
/// the hand that can move it and put a link in its place.
fn owned(m: &std::fs::Metadata, shown: &str, who: u32, leaf: bool) -> Result<(), String> {
    if m.file_type().is_symlink() {
        return Err(format!(
            "{shown} is a symbolic link: the settings' edits follow no link into the checkout; \
             put the file or the folder itself in its place"
        ));
    }
    if m.uid() != who && m.uid() != 0 {
        return Err(format!(
            "{shown} is owned by uid {}, and the settings are uid {who}'s: an edit changes \
             only the settings' own files",
            m.uid()
        ));
    }
    if m.mode() & 0o002 != 0 {
        return Err(format!(
            "{shown} can be written by anyone outside it: an edit changes only files no other \
             hand can move out of their place"
        ));
    }
    if leaf {
        if !m.is_file() {
            return Err(format!("{shown} is not a file"));
        }
        if m.nlink() > 1 {
            return Err(format!(
                "{shown} has more than one name (a hard link): its other name may be outside \
                 the settings; put a copy of the file in its place"
            ));
        }
    } else if !m.is_dir() {
        return Err(format!("{shown} is not a folder"));
    }
    Ok(())
}

/// The folder that holds the files of an edit, held open below the
/// checkout: the way to it was walked as [`super::rewrite::copy`] walks it,
/// and every name of it was [`owned`]. Its entries are read and written
/// through the held folder, never by a path a folder above could be
/// swapped into.
pub(crate) struct Folder {
    dir: std::fs::File,
    /// the folder's path below the checkout; empty for the checkout itself
    shown: String,
    /// the user the checkout belongs to: a file of an edit is theirs or root's
    owner: u32,
}

/// `rel` as the path of its folder and the name of the file, as the
/// settings name them: [`crate::factory_file`] and `industry.toml`.
pub(crate) fn parent_and_name(rel: &str) -> (&str, &str) {
    match rel.rsplit_once('/') {
        Some((parent, name)) => (parent, name),
        None => ("", rel),
    }
}

/// The checkout `root` opened, and the folder inside it that holds `rel`,
/// the last name of which is the file's and is not looked at here.
pub(crate) fn folder(root: &Path, rel: &str) -> Result<(Folder, String), String> {
    let (parent, name) = parent_and_name(rel);
    let (dir, m) = walked(Path::new("/"), root, ROOT).map(|(d, m, _)| (d, m))?;
    owned(&m, &root.display().to_string(), m.uid(), false)?;
    let mut at = Folder {
        dir,
        shown: String::new(),
        owner: m.uid(),
    };
    for part in parent.split('/').filter(|p| !p.is_empty()) {
        if part == "." || part == ".." {
            return Err(format!(
                "{}: not a plain name in the settings",
                at.below(part)
            ));
        }
        at = at.sub(part)?;
    }
    Ok((at, name.to_owned()))
}

impl Folder {
    /// `name` shown below this folder.
    fn below(&self, name: &str) -> String {
        if self.shown.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{}", self.shown, name)
        }
    }

    /// The look at `name` that follows no link: None when it is not there.
    fn look(&self, name: &str) -> Result<Option<std::fs::Metadata>, String> {
        match std::fs::symlink_metadata(through(&self.dir, name)) {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", self.below(name))),
        }
    }

    /// This folder's subfolder `name`, seen to be a folder of the settings'
    /// own and opened as the look saw it.
    fn sub(&self, name: &str) -> Result<Folder, String> {
        let shown = self.below(name);
        let look = self
            .look(name)?
            .ok_or_else(|| format!("{shown}: not there"))?;
        owned(&look, &shown, self.owner, false)?;
        let (dir, _) = held_open(&through(&self.dir, name), &look, &shown, "looked at")?;
        Ok(Folder {
            dir,
            shown,
            owner: self.owner,
        })
    }

    /// The text of the file `name`, seen to be the settings' own before a
    /// byte of it is read.
    pub(crate) fn read(&self, name: &str) -> Result<(String, Kept), String> {
        let shown = self.below(name);
        let look = self
            .look(name)?
            .ok_or_else(|| format!("{shown}: not there"))?;
        owned(&look, &shown, self.owner, true)?;
        let (mut f, _) = held_open(&through(&self.dir, name), &look, &shown, "looked at")?;
        let mut text = String::new();
        f.read_to_string(&mut text)
            .map_err(|e| format!("{shown}: {e}"))?;
        Ok((
            text,
            Kept {
                mode: look.mode() & 0o755,
                owner: (look.uid(), look.gid()),
            },
        ))
    }

    /// `text` put at `name`, staged beside it and renamed over it, kept as
    /// the file it replaces was. A rename writes this folder's own: a link
    /// put in the file's place is replaced, never followed.
    pub(crate) fn write(&self, name: &str, text: &str, kept: &Kept) -> Result<(), String> {
        let shown = self.below(name);
        files::write_atomic_owned(
            &through(&self.dir, name),
            text.as_bytes(),
            kept.mode,
            kept.owner,
        )
        .map_err(|e| format!("{shown}: {e}"))
    }

    /// `bytes` written at `name`, which must not be there when it is
    /// looked at: the bytes are staged beside the name and renamed over
    /// it, so a name put there after the look is replaced by that rename,
    /// link included, and never opened nor followed.
    pub(crate) fn write_new(&self, name: &str, bytes: &[u8], mode: u32) -> Result<(), String> {
        let shown = self.below(name);
        if self.look(name)?.is_some() {
            return Err(format!("{shown} is there already"));
        }
        files::write_atomic(&through(&self.dir, name), bytes, mode)
            .map_err(|e| format!("{shown}: {e}"))
    }

    /// The folder `name` below this one: opened when it is there, made when
    /// it is not.
    pub(crate) fn dir(&self, name: &str) -> Result<Folder, String> {
        match self.look(name)? {
            Some(_) => self.sub(name),
            None => self.mkdir(name),
        }
    }

    /// The folder `name` made below this one, only while nothing is there:
    /// a name in another's hand, a link included, is refused with its path.
    pub(crate) fn mkdir(&self, name: &str) -> Result<Folder, String> {
        let shown = self.below(name);
        if let Some(m) = self.look(name)? {
            owned(&m, &shown, self.owner, false)?;
            return Err(format!("{shown} is there already"));
        }
        std::fs::create_dir(through(&self.dir, name)).map_err(|e| format!("{shown}: {e}"))?;
        self.sub(name)
    }

    /// The folder this command made below this one, given back in `made`,
    /// taken away: its entries go through `made`'s own descriptor, and only
    /// then is the name removed, through this folder's descriptor, and only
    /// while that name still holds the very folder `made` opened. Nothing
    /// is resolved by a path again, so no link at an earlier name can lead
    /// the removal elsewhere: a name swapped for a link, or for a folder of
    /// another hand, is refused with its path and left in place, as is a
    /// made folder holding more than the plain files this command wrote.
    pub(crate) fn remove_made(&self, name: &str, made: &Folder) -> Result<(), String> {
        let shown = self.below(name);
        let mine = made.dir.metadata().map_err(|e| format!("{shown}: {e}"))?;
        let mut entries: Vec<std::ffi::OsString> = std::fs::read_dir(through(&made.dir, ""))
            .and_then(|it| it.map(|e| e.map(|e| e.file_name())).collect())
            .map_err(|e| format!("{shown}: {e}"))?;
        entries.sort();
        for entry in entries {
            let at = through(&made.dir, &entry);
            let look = std::fs::symlink_metadata(&at).map_err(|e| format!("{shown}: {e}"))?;
            if !look.is_file() {
                return Err(format!(
                    "{shown}/{} is not a plain file this command wrote: the made folder is \
                     left in place",
                    entry.to_string_lossy()
                ));
            }
            std::fs::remove_file(&at).map_err(|e| format!("{shown}: {e}"))?;
        }
        match self.look(name)? {
            None => Ok(()),
            Some(l) if (l.dev(), l.ino()) == (mine.dev(), mine.ino()) && l.is_dir() => {
                std::fs::remove_dir(through(&self.dir, name)).map_err(|e| format!("{shown}: {e}"))
            }
            Some(_) => Err(format!(
                "{shown} is not the folder this command made: it is left in place"
            )),
        }
    }
}
