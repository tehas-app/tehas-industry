//! The answers `init` is given, kept in `/etc/industry/init.toml` so a second
//! run asks nothing, and read from a preseed file the same way. No secret is
//! ever one of them: the fields are fixed and unknown ones are refused.

use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Layout;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    /// The settings repository, as git clones it.
    pub settings_url: String,
    /// The directory in it that holds `industry.toml`; the root when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_dir: Option<String>,
    /// The suffix of the factories' names on the tailnet: `<project>.<names>`
    /// is a dashboard. None: no names, and no Caddy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<String>,
}

pub fn parse(text: &str) -> Result<Answers, String> {
    // The parser's error quotes the line it stopped at.
    let a: Answers = toml::from_str(text).map_err(|e| redact::mask(&e.to_string()))?;
    if a.settings_url.trim().is_empty() {
        return Err("settings_url is empty".to_owned());
    }
    if let Some(d) = &a.settings_dir
        && (d.starts_with('/') || d.split('/').any(|p| p == ".."))
    {
        return Err(format!(
            "settings_dir {d:?} must be a directory inside the checkout"
        ));
    }
    if let Some(n) = &a.names
        && !settings::is_name(n)
    {
        return Err(format!(
            "names {n:?} must be one DNS label: lowercase letters, digits and -"
        ));
    }
    Ok(a)
}

impl Answers {
    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("answers are TOML")
    }
}

/// The answers a previous `init` kept, or none.
pub fn load(l: &Layout) -> Result<Option<Answers>, String> {
    let path = l.answers();
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Keep the answers. They hold no secret, so anyone may read a new file of
/// them, and the gateway goes through their folder to the adapter's rows. A
/// file that stands keeps its mode, its owner and its group: a person may have
/// closed it or given it to a group. Where a link stands, the file it leads to
/// is written, and the link stays.
pub fn save(l: &Layout, a: &Answers) -> Result<(), String> {
    let path = l.answers();
    let said = |e: io::Error| format!("{}: {e}", path.display());
    if let Some(parent) = path.parent() {
        files::make_open_folders(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let (at, kept) = place(&path).map_err(said)?;
    let text = a.to_toml();
    match kept {
        Some((mode, owner)) => files::write_atomic_owned(&at, text.as_bytes(), mode, owner),
        None => files::write_atomic(&at, text.as_bytes(), 0o644),
    }
    .map_err(said)
}

/// The mode of a file, and its owner and group.
type Kept = (u32, (u32, u32));

/// The file that a write of `path` is of, past every link, and what it keeps
/// where it stands already.
fn place(path: &Path) -> io::Result<(PathBuf, Option<Kept>)> {
    // Asked first: a loop of links has no answer, so the walk below ends.
    let kept = match std::fs::metadata(path) {
        Ok(m) if !m.is_file() => return Err(io::Error::other("not a file")),
        Ok(m) => Some((m.mode() & 0o777, (m.uid(), m.gid()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut at = path.to_owned();
    while std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_symlink()) {
        let to = std::fs::read_link(&at)?;
        at = at.parent().unwrap_or(Path::new("")).join(to);
    }
    Ok((at, kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host with its folder of answers, and answers to keep there.
    fn host() -> (testing::TestDir, Layout, Answers) {
        let dir = testing::TestDir::new("provision-answers");
        let l = Layout::under(&dir);
        std::fs::create_dir_all(l.answers().parent().unwrap()).unwrap();
        let a = parse("settings_url = \"git@github.com:acme/settings.git\"").unwrap();
        (dir, l, a)
    }

    fn mode(at: &Path) -> u32 {
        std::fs::metadata(at).unwrap().mode() & 0o777
    }

    fn close(at: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn answers_that_stand_keep_their_mode() {
        let (_dir, l, mut a) = host();
        save(&l, &a).unwrap();
        assert_eq!(mode(&l.answers()), 0o644, "new ones");
        close(&l.answers());
        a.names = Some("acme".to_owned());
        save(&l, &a).unwrap();
        assert_eq!(load(&l).unwrap(), Some(a));
        assert_eq!(mode(&l.answers()), 0o600, "the ones a person closed");
    }

    /// The owner and the group are handed to the write on every host. That
    /// the file has them is seen where the user has a second group.
    #[test]
    fn answers_that_stand_keep_their_owner_and_group() {
        let (_dir, l, mut a) = host();
        save(&l, &a).unwrap();
        let at = l.answers();
        let was = std::fs::metadata(&at).unwrap();
        let kept = Some((0o644, (was.uid(), was.gid())));
        assert_eq!(place(&at).unwrap(), (at.clone(), kept));

        let Some(group) = testing::second_group(was.gid()) else {
            return;
        };
        std::os::unix::fs::chown(&at, None, Some(group)).unwrap();
        a.names = Some("acme".to_owned());
        save(&l, &a).unwrap();
        assert_eq!(load(&l).unwrap(), Some(a));
        let now = std::fs::metadata(&at).unwrap();
        assert_eq!((now.uid(), now.gid()), (was.uid(), group));
    }

    /// Two links, the second relative to a folder of its own.
    #[test]
    fn answers_behind_a_link_are_written_where_it_leads() {
        use std::os::unix::fs::symlink;
        for stands in [true, false] {
            let (dir, l, mut a) = host();
            std::fs::create_dir_all(dir.join("kept/deep")).unwrap();
            let (file, link) = (dir.join("kept/init.toml"), dir.join("kept/deep/link"));
            symlink("../init.toml", &link).unwrap();
            symlink(&link, l.answers()).unwrap();
            if stands {
                std::fs::write(&file, a.to_toml()).unwrap();
                close(&file);
            }
            a.names = Some("acme".to_owned());
            save(&l, &a).unwrap();
            let is_link = |at: &Path| std::fs::symlink_metadata(at).unwrap().is_symlink();
            assert!(is_link(&l.answers()), "the link is a file now");
            assert!(is_link(&link), "the second link is a file now");
            assert_eq!(
                std::fs::read_to_string(&file).unwrap_or_default(),
                a.to_toml(),
                "the file behind the link"
            );
            let want = if stands { 0o600 } else { 0o644 };
            assert_eq!(mode(&file), want, "stood: {stands}");
        }
    }

    /// Links that lead round, and one to what is no file, are refused and stay.
    #[test]
    fn answers_that_lead_to_no_file_are_refused() {
        use std::os::unix::fs::{FileTypeExt as _, symlink};
        let (dir, l, a) = host();
        let other = dir.join("other");
        symlink(&other, l.answers()).unwrap();
        symlink(l.answers(), &other).unwrap();
        let e = save(&l, &a).unwrap_err();
        assert!(e.contains("symbolic links"), "{e}");
        assert_eq!(std::fs::read_link(l.answers()).unwrap(), other);
        assert_eq!(std::fs::read_link(&other).unwrap(), l.answers());

        std::fs::remove_file(&other).unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(&other).unwrap();
        let e = save(&l, &a).unwrap_err();
        assert!(e.ends_with("init.toml: not a file"), "{e}");
        assert!(std::fs::metadata(&other).unwrap().file_type().is_socket());
    }

    /// Answers that do not parse are refused with the parser's error,
    /// which quotes the line: a token on it is hidden, plain, behind a
    /// written line end or behind a colour code, and the line's number is
    /// still said.
    #[test]
    fn a_broken_line_is_refused_without_its_secret() {
        let sample = redact::secret_samples()
            .into_iter()
            .find(|s| s.shape == redact::Shape::HostToken)
            .expect("the corpus has a host's token");
        let mut shown = Vec::new();
        for before in ["", r"x\n", "\u{1b}[31m"] {
            let broken = format!(
                "settings_url = \"git@github.com:acme/settings.git\"\nnames = \"x\"\nnote = {before}{}\n",
                sample.value
            );
            let e = parse(&broken).unwrap_err();
            assert!(e.contains("line 3"), "{before:?}: {e}");
            shown.extend(sample.shows_in(&e).then_some(e));
        }
        assert!(shown.is_empty(), "the token shows in {shown:#?}");
    }
}
