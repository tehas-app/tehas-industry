//! The two forms an annex's release comes in: the plugin standard's (§11a),
//! named for the repository, its tarball one top folder; and the older one,
//! which Obeya's alone may have, named for the program, its tarball flat. The
//! names of the files say which, and that form alone is read: its names, the
//! words of its signatures and the layout of its tarball go together, and
//! none is tried after another.

use std::collections::HashSet;
use std::io::Read;

use provision::layout::{annex_files, annex_requires};
use settings::view::annex::{Plant, Spec};
use tar::EntryType;

/// One form of the release of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Form<'a> {
    /// The word its files and its signatures are named with.
    pub(super) named: &'a str,
    pub(super) tag: &'a str,
    /// Whether everything in its tarball is under one top folder.
    folder: bool,
}

impl<'a> Form<'a> {
    /// The form of the release of `spec` at `tag` whose files `there` has: the
    /// standard's, and for Obeya alone, whose earlier releases have it, the
    /// older one, which goes first when a release has both declarations.
    pub(super) fn found(spec: &Spec, tag: &'a str, there: impl Fn(&str) -> bool) -> Form<'a> {
        let standard = Form {
            named: spec.repo.rsplit('/').next().unwrap_or(spec.repo),
            tag,
            folder: true,
        };
        let older = Form {
            named: spec.program,
            tag,
            folder: false,
        };
        let has = |f: &Form<'_>| there(&f.requires()[0]);
        match spec.plant {
            Plant::Obeya if has(&older) || !has(&standard) => older,
            Plant::Obeya | Plant::Own => standard,
        }
    }

    pub(super) fn requires(&self) -> [String; 2] {
        annex_requires(self.named, self.tag)
    }

    pub(super) fn files(&self, arch: &str) -> [String; 3] {
        annex_files(self.named, self.tag, arch)
    }

    pub(super) fn tarball<'n>(&self, name: &'n str) -> Tarball<'n>
    where
        'a: 'n,
    {
        Tarball {
            name,
            top: self.folder.then_some((self.named, self.tag)),
        }
    }
}

/// A tarball's name, and the repository and tag its one top folder is named
/// for when it has one. A name alone is a flat one, the older form's: only the
/// tests of that form make it so.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tarball<'a> {
    pub(super) name: &'a str,
    top: Option<(&'a str, &'a str)>,
}

impl<'a> From<&'a str> for Tarball<'a> {
    fn from(name: &'a str) -> Self {
        Tarball { name, top: None }
    }
}

/// The files at the top of the one folder, which the standard has there.
const TOP: [&str; 3] = ["VERSION", "COMMIT", "LICENSE"];

/// The most bytes one of [`TOP`] may have.
const TOP_MAX: u64 = 1024 * 1024;

/// What was read at the top of the one folder. `COMMIT` is held to its shape
/// alone: which commit it names is the signer's word, compared with nothing.
#[derive(Default)]
pub(super) struct Tops(HashSet<String>);

impl Tarball<'_> {
    /// Where the program lies, below the top folder when there is one.
    pub(super) fn program(&self, program: &str) -> String {
        match self.top {
            Some(_) => format!("bin/{program}"),
            None => program.to_owned(),
        }
    }

    /// `path` as it is below the top folder.
    pub(super) fn below<'p>(&self, path: &'p [u8]) -> Result<&'p [u8], String> {
        let Some((repository, tag)) = self.top else {
            return Ok(path);
        };
        let top = format!("{repository}-{tag}");
        match path.strip_prefix(top.as_bytes()) {
            Some([]) => Ok(b""),
            Some([b'/', rest @ ..]) => Ok(rest),
            _ => Err(format!(
                "{} holds {:?}: everything in it is under one folder, {top}/",
                self.name,
                String::from_utf8_lossy(path)
            )),
        }
    }

    /// Whether the entry at `path`, below the top folder, is that folder, its
    /// `bin/` or a file of [`TOP`], which is checked here. False for a flat
    /// tarball, which has none of them.
    pub(super) fn top_entry(
        &self,
        tops: &mut Tops,
        path: &[u8],
        entry: &mut tar::Entry<'_, impl Read>,
    ) -> Result<bool, String> {
        let Some((_, tag)) = self.top else {
            return Ok(false);
        };
        let name = self.name;
        let kind = entry.header().entry_type();
        let path = std::str::from_utf8(path).unwrap_or("?");
        let folder = matches!(path, "" | "bin" | "bin/");
        if !folder && !TOP.contains(&path) {
            return Ok(false);
        }
        let want = match folder {
            true => EntryType::Directory,
            false => EntryType::Regular,
        };
        if kind != want || (folder && entry.size() != 0) {
            let is = super::kind_of(kind);
            return Err(format!("{name}: {path:?} in its top folder is {is}"));
        }
        if !tops.0.insert(path.trim_end_matches('/').to_owned()) {
            return Err(format!("{name} holds {path:?} twice in its top folder"));
        }
        if folder {
            return Ok(true);
        }
        let mut text = Vec::new();
        entry
            .take(TOP_MAX + 1)
            .read_to_end(&mut text)
            .map_err(|e| format!("{name} does not read as a tarball: {e}"))?;
        if text.len() as u64 > TOP_MAX {
            return Err(format!("{name}: {path} is more than {TOP_MAX} bytes"));
        }
        let hex = |b: &u8| b.is_ascii_digit() || (b'a'..=b'f').contains(b);
        match path {
            "VERSION" if text != format!("{tag}\n").as_bytes() => {
                Err(format!("{name}: VERSION is not the one line {tag}"))
            }
            "COMMIT" if text.len() != 41 || text[40] != b'\n' || !text[..40].iter().all(hex) => {
                Err(format!(
                    "{name}: COMMIT is not the commit it is built from, 40 lowercase hex digits \
                     on one line"
                ))
            }
            _ => Ok(true),
        }
    }

    /// What the tarball may hold, for the refusal of anything else.
    pub(super) fn may_hold(&self, program: &str) -> String {
        match self.top {
            Some(_) => format!(
                "in its top folder it may hold only {}, {program} and files under plugin/",
                TOP.join(", ")
            ),
            None => format!("besides {program} it may hold only files under plugin/"),
        }
    }

    /// All of [`TOP`] were there, when there is a top folder.
    pub(super) fn tops_there(&self, tops: &Tops) -> Result<(), String> {
        let missing = |f: &&&str| self.top.is_some() && !tops.0.contains(**f);
        match TOP.iter().find(missing) {
            Some(f) => Err(format!("{} holds no {f} in its top folder", self.name)),
            None => Ok(()),
        }
    }
}
