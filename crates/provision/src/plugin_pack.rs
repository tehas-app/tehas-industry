//! The code of a plugin whose repository is not public, for a factory that
//! cannot fetch it (#3309): the one commit its settings pin, fetched on this
//! host with a token that reads that repository alone, as one file that the
//! factory's `tehas plugin take` reads.
//!
//! The token is in git's environment and nowhere else: in no argument, no
//! file and no line that is shown. Git sends it to the address of the vetted
//! entry alone and follows no redirect.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use crate::create::{Runner, Scratch};
use crate::plugin_at::{Git, LINE_MAX};

pub(crate) mod finish;
pub(crate) mod floor;
pub(crate) mod settle;
pub(crate) mod take;

/// The most bytes a pack may have: the factory takes no more.
const PACK_MAX: u64 = 64 << 20;
/// The one name in the folder of the fetch, so that what is packed is what
/// it leads to.
const KEPT: &str = "refs/industry/pinned";

/// What one git is given to read one private repository.
pub(crate) struct Lent {
    pub(crate) env: [(String, String); 3],
    /// No text that is shown may hold one of them.
    secrets: [String; 2],
}

impl Lent {
    /// `token`, for the code host at `root` and no other address.
    pub(crate) fn new(root: &str, token: &str) -> Result<Lent, String> {
        let [user, secret] =
            port_site::entry::git_files(token)?.map(|(_, text)| text.trim_end().to_owned());
        let word = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret}"));
        let env = [
            ("GIT_CONFIG_COUNT", "1".to_owned()),
            ("GIT_CONFIG_KEY_0", format!("http.{root}.extraHeader")),
            ("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {word}")),
        ]
        .map(|(k, v)| (k.to_owned(), v));
        Ok(Lent {
            env,
            secrets: [word, secret],
        })
    }

    /// `text` without what was lent.
    pub(crate) fn clean(&self, text: String) -> String {
        self.secrets
            .iter()
            .fold(text, |text, secret| text.replace(secret, "[removed]"))
    }
}

/// A plugin's pack, in a folder of this run's own that goes with it.
pub(crate) struct Pack {
    _dir: Scratch,
    pub(crate) file: PathBuf,
}

/// The pack of `repo` at `commit`: that commit and all it holds, without its
/// history. The same commit gives the same bytes from the same git.
pub(crate) fn pack<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    commit: &str,
    lent: &Lent,
) -> Result<Pack, String> {
    packed(r, repo, commit, lent, PACK_MAX).map_err(|why| lent.clean(why))
}

fn packed<R: Runner + ?Sized>(
    r: &R,
    repo: &str,
    commit: &str,
    lent: &Lent,
    max: u64,
) -> Result<Pack, String> {
    let what = format!("the code of {repo} at {commit}");
    if !settings::is_commit(commit) {
        return Err(format!("{what}: that is no full commit"));
    }
    let dir = Scratch::new("pack").map_err(|e| format!("{what}: a folder for it: {e}"))?;
    let mut git = Git {
        r,
        dir: &dir.0,
        what: &what,
        lent: &lent.env,
    };
    git.fetch(repo, commit)?;
    // What follows asks no server.
    git.lent = &[];
    git.run(&["update-ref", KEPT, commit], LINE_MAX)?;
    // One pack of what the name leads to: what else the server sent goes,
    // and how it had packed it leaves no trace.
    git.run(
        &["repack", "-a", "-d", "-F", "-q", "--no-write-bitmap-index"],
        LINE_MAX,
    )?;
    let file = one_pack(&dir.0.join("objects/pack")).map_err(|why| format!("{what}: {why}"))?;
    let size = std::fs::metadata(&file)
        .map_err(|e| format!("{what}: its pack: {e}"))?
        .len();
    if size > max {
        return Err(format!(
            "{what}: it has {size} bytes packed, and a factory takes {max} at the most"
        ));
    }
    Ok(Pack { _dir: dir, file })
}

/// The one pack in `dir`.
fn one_pack(dir: &Path) -> Result<PathBuf, String> {
    let mut packs = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("its pack: {e}"))? {
        let path = entry.map_err(|e| format!("its pack: {e}"))?.path();
        if path.extension().is_some_and(|e| e == "pack") {
            packs.push(path);
        }
    }
    match <[PathBuf; 1]>::try_from(packs) {
        Ok([pack]) => Ok(pack),
        Err(packs) => Err(format!("git made {} packs of it, not one", packs.len())),
    }
}

#[cfg(test)]
mod tests;

/// Words of a factory or of its machine, for a person to read: one line of
/// plain characters, cut where it goes on for too long. The two lines that
/// may be kept of a command's error, each of 200 characters, fit.
pub(crate) fn heard(words: &str) -> String {
    const LONGEST: usize = 500;
    let mut plain = crate::releases::plain(words);
    if plain.len() > LONGEST {
        plain = bounded::cut(&plain, LONGEST);
        plain.push_str("...");
    }
    plain
}
