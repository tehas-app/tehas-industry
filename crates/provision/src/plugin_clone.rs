//! A plugin's repository as a person cloned it (#3255): the commit of a
//! version's tag and the manifest at a commit, for a repository that answers
//! no stranger. No network and nobody's account is used.
//!
//! The clone is a person's folder, and its settings can name programs. So git
//! is run in it for three facts alone, which read no object: where its objects
//! are, what `origin` is, and what a tag's file says. The objects are read by a
//! git in a folder of this run's own, and each is taken under the name that
//! its content gives, so what is read at a commit is that commit's.

use std::path::{Path, PathBuf};

use crate::create::{Runner, Scratch};
use crate::plugin_at::{self, Git, LINE_MAX, MANIFEST, MANIFEST_MAX};
use crate::releases;

/// The most bytes a commit or the list of its root folder may have.
const OBJECT_MAX: usize = 1 << 20;
/// The file an object stands in while it is named.
const TAKEN: &str = "taken";
/// What a folder is that git takes for no clone, or not for its top.
const NO_CLONE: &str = "git reads no clone of yours there; name the top folder of one";

pub(crate) struct Clone<'a, R: ?Sized> {
    r: &'a R,
    /// As a person wrote it, in the form that is said: a folder's name can
    /// hold what a terminal acts on.
    pub(crate) named: String,
    /// What a git of this run's own is given to read the clone's objects.
    objects: Vec<(String, String)>,
    /// The clone's own folder, with no link in it.
    dir: PathBuf,
}

impl<'a, R: Runner + ?Sized> Clone<'a, R> {
    /// The clone whose top folder is `named`.
    pub(crate) fn at(r: &'a R, named: &Path) -> Result<Clone<'a, R>, String> {
        let dir = std::fs::canonicalize(named);
        let named = releases::plain(&named.to_string_lossy());
        let what = format!("the clone {named}");
        let dir = dir.map_err(|e| format!("{what}: {e}"))?;
        let mut clone = Clone {
            r,
            named,
            objects: Vec::new(),
            dir,
        };
        let said = clone.ask(
            &what,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--show-prefix",
            ],
        )?;
        // The second line is where in a clone the folder is.
        let (at, inside) = said.split_once('\n').unwrap_or((&said, ""));
        if !matches!(inside, "" | "\n") {
            return Err(format!("{what}: {NO_CLONE}"));
        }
        if !at.starts_with('/') || at.contains(char::is_control) {
            return Err(format!("{what}: its folder's name can't be handed to git"));
        }
        // git reads the list with a colon between two, and a quoted one whole.
        let quoted = at.replace('\\', "\\\\").replace('"', "\\\"");
        clone.objects = quiet(&[(
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            &format!("\"{quoted}/objects\""),
        )]);
        Ok(clone)
    }

    /// The address of `origin` as it is written there. Err where there is not
    /// one, and what it holds is not repeated.
    pub(crate) fn origin(&self) -> Result<String, String> {
        let what = format!("the origin of the clone {}", self.named);
        // A list, as asking for a key that is not there is a failure to git.
        let said = self.ask(
            &what,
            &["config", "--local", "--no-includes", "-z", "--list"],
        )?;
        let mut all = said
            .split('\0')
            .filter_map(|l| l.strip_prefix("remote.origin.url\n"));
        match (all.next(), all.next()) {
            (Some(one), None) => Ok(one.to_owned()),
            (None, _) => Err(format!("{what}: it has none")),
            _ => Err(format!("{what}: it has more than one address")),
        }
    }

    /// The commit the clone has the tag of `version` at, None when it has no
    /// such tag.
    pub(crate) fn tagged(&self, version: &str) -> Result<Option<String>, String> {
        let tag = format!("v{version}");
        let what = format!("the tag {tag:?} of the clone {}", self.named);
        let name = format!("refs/tags/{tag}");
        let line = ["for-each-ref", "--format=%(objectname) %(refname)", &name];
        // git gives the tags in a folder of that name too.
        let listed = self.ask(&what, &line)?;
        let id = listed
            .lines()
            .filter_map(|l| l.split_once(' '))
            .find(|(_, of)| *of == name);
        let Some((id, _)) = id else {
            return Ok(None);
        };
        if !settings::is_commit(id) {
            return Err(format!("{what}: that is no full commit"));
        }
        let own = Scratch::new("plugin").map_err(|e| format!("{what}: a folder: {e}"))?;
        let git = self.git(&own.0, &what, &[]);
        git.init()?;
        let read = self.git(&own.0, &what, &self.objects);
        let peeled = format!("{id}^{{commit}}");
        let said = read.here(
            &["rev-parse", "--verify", &peeled],
            LINE_MAX,
            "it is at no commit that the clone has",
        )?;
        Ok(Some(text(&what, &said)?.trim_end().to_owned()))
    }

    /// The bytes of the manifest at `commit`, by the commit's own object and
    /// not by the files in the folder.
    pub(crate) fn manifest(&self, commit: &str) -> Result<Vec<u8>, String> {
        let what = format!("{MANIFEST} of the clone {} at {commit}", self.named);
        if !settings::is_commit(commit) {
            return Err(format!("{what}: that is no full commit"));
        }
        let own = Scratch::new("plugin").map_err(|e| format!("{what}: a folder: {e}"))?;
        let git = self.git(&own.0, &what, &[]);
        git.init()?;
        let read = self.git(&own.0, &what, &self.objects);
        let take = |kind: &str, id: &str, most: usize| -> Result<Vec<u8>, String> {
            let lacks = format!(
                "git can't read its {kind} {id} in the clone; one made with --depth or --filter lacks some, so clone it again without them"
            );
            let bytes = read.here(&["cat-file", kind, id], most, &lacks)?;
            std::fs::write(own.0.join(TAKEN), &bytes).map_err(|e| format!("{what}: {e}"))?;
            // The name alone is the question. An old tool's folder list has
            // one that git would not write today.
            let line = [
                "hash-object",
                "-w",
                "--literally",
                "--no-filters",
                "-t",
                kind,
                "--",
                TAKEN,
            ];
            if text(&what, &git.run(&line, LINE_MAX)?)?.trim_end() != id {
                return Err(format!(
                    "{what}: the clone is damaged: its {kind} {id} has other content than that name says"
                ));
            }
            Ok(bytes)
        };
        let said = take("commit", commit, OBJECT_MAX)?;
        let tree = said
            .strip_prefix(b"tree ")
            .and_then(|l| l.get(..commit.len()))
            .and_then(|l| std::str::from_utf8(l).ok())
            .filter(|l| settings::is_commit(l))
            .ok_or_else(|| format!("{what}: that commit does not read"))?;
        take("tree", tree, OBJECT_MAX)?;
        let listed = git.run(&["ls-tree", "-z", commit, "--", MANIFEST], LINE_MAX)?;
        let listed = text(&what, &listed)?;
        let mut facts = listed.split(['\t', ' ']);
        if let (_, Some("blob"), Some(blob)) = (facts.next(), facts.next(), facts.next()) {
            take("blob", blob, MANIFEST_MAX)?;
        }
        // All of it is in the folder now, under names that hold.
        plugin_at::read(&git, commit)
    }

    /// What git says in the clone itself. `args` read no object: that could
    /// have a clone of a part ask its remote, with a program the clone names.
    fn ask(&self, what: &str, args: &[&str]) -> Result<String, String> {
        // A folder in another repository is not taken for that one's clone.
        let above = self.dir.parent().unwrap_or(&self.dir);
        let above = above
            .to_str()
            .ok_or_else(|| format!("{what}: the folder's name is not text"))?;
        let lent = quiet(&[("GIT_CEILING_DIRECTORIES", above)]);
        let git = self.git(&self.dir, what, &lent);
        let said = git.here(args, OBJECT_MAX, NO_CLONE)?;
        text(what, &said)
    }

    fn git<'b>(&'b self, dir: &'b Path, what: &'b str, lent: &'b [(String, String)]) -> Git<'b, R> {
        Git {
            r: self.r,
            dir,
            what,
            lent,
        }
    }
}

/// `more`, and what keeps git from fetching or writing for a question.
fn quiet(more: &[(&str, &str)]) -> Vec<(String, String)> {
    [
        ("GIT_ALLOW_PROTOCOL", ""),
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_OPTIONAL_LOCKS", "0"),
    ]
    .iter()
    .chain(more)
    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
    .collect()
}

fn text(what: &str, said: &[u8]) -> Result<String, String> {
    String::from_utf8(said.to_vec()).map_err(|_| format!("{what}: git's answer is not text"))
}

/// `origin` as it may be shown: an address can hold a password or a token.
pub(crate) fn shown(origin: &str) -> String {
    // `git@host:path` holds none, and `user:password@host` does.
    let user = origin.split_once('@').map_or("", |(user, _)| user);
    let secret = user.contains(':') || origin.contains("://") && origin.contains(['@', '?', '#']);
    if secret {
        return "an address with a user, a password or a query in it, which is not shown"
            .to_owned();
    }
    releases::plain(origin)
}

#[cfg(test)]
mod tests;
