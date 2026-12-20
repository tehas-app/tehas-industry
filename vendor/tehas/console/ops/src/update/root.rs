//! What a person does as root, as commands that run as they are printed: root's
//! own copy of the platform made, or brought to the version of this tree, and
//! then the part of its bootstrap.sh that is owed. This is the one place that
//! words them: the update, its report, setup and, through the verb, install.sh
//! ask here, and "Root runs its own copy" in the manual says the same.
//!
//!   console update root-step <root>
//!
//! The lines of the plugins part for the account that asks, from the settings
//! in the environment, for the tree at <root>. Exit 0, 64 usage.
//!
//! Root runs nothing that another account can change, and only what comes from
//! where this host takes its releases: a copy that is not root's alone, or was
//! cloned from elsewhere, is named and no command is printed for it. Every
//! name in a command is held to its shape first, and one that has not got it
//! is left for the person to fill in: a word in capitals, which the command
//! refuses as it stands. Brackets would be a redirection to a shell.

use super::{say, tell, tree};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use tehas_core::plugin::hosts;
use tehas_core::release;
use tehas_core::settings::{load, rules};

/// The one place of root's copy.
const PLACE: &str = "/opt/tehas";

pub fn verb(given: &[String]) -> u8 {
    let [root] = given else {
        tell("console update root-step: usage: <root>");
        return 64;
    };
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    say(&plugins(Path::new(root), &crate::account::name(), &get));
    0
}

/// The plugins part for `user`, with the repository and the upstream of the
/// settings `get` reads.
pub(crate) fn plugins(root: &Path, user: &str, get: &dyn Fn(&str) -> String) -> String {
    let (user, repo) = (account(user), get("TEHAS_REPO"));
    let repo = match repo.as_str() {
        "" => String::new(),
        r if rules::is_repo(r) => format!(" --repo {r}"),
        _ => " --repo TEHAS_REPO".to_string(),
    };
    let part = format!("plugins {user}{repo}{}", upstream(get));
    let after = format!(
        "then {}: what runs as {user} now does not have the group this puts it in",
        login_again(user)
    );
    step(root, get, &part, Some(after))
}

/// Root's step on the way back to a 2.1: what the plugins part of this version
/// set up stays, and the adapter host of 2.1 serves nobody on it until the
/// part of that version has run. None for every other target: 2.2 and later
/// run on it, and no version before 2.1 has the part.
pub(crate) fn way_back(tree: &Path, target: &str) -> Option<String> {
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    target.starts_with("v2.1.").then(|| {
        format!(
            "release: {target} cannot use what root's step set up for this version: until root has run the plugins part of {target}, every poll ends with 78, the adapter host serves no realm. Root's step, once {target} is installed and before the units start again, as \"Backups and restore\" in the manual says:\n{}",
            plugins(tree, &crate::account::name(), &get)
        )
    })
}

/// How what runs as `user` comes to have the group of root's step.
pub(crate) fn login_again(user: &str) -> String {
    let user = account(user);
    format!("reboot, or run sudo loginctl terminate-user {user} and log in again, either of which ends the cycles that run")
}

/// The dev part for `user`, which installs the login command.
pub(crate) fn dev(root: &Path, user: &str) -> String {
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    step(root, &get, &format!("dev {}", account(user)), None)
}

/// The slice part, which installs the slice the containers run in.
pub(crate) fn slice(root: &Path) -> String {
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    step(root, &get, "slice", None)
}

fn step(root: &Path, get: &dyn Fn(&str) -> String, part: &str, after: Option<String>) -> String {
    let setting = get("TEHAS_RELEASE_REPO");
    let project = release::repo_of(&setting);
    let address = hosts::shipped().address_of(project);
    let stands = copy_of(Path::new("/"), Path::new(PLACE), 0, project);
    worded(&stands, address, tree::named(root), part, after)
}

fn worded(
    stands: &Stands,
    address: Option<String>,
    version: Option<String>,
    part: &str,
    after: Option<String>,
) -> String {
    let version = version.unwrap_or_else(|| "VERSION".to_string());
    let first = match stands {
        Stands::Nothing => {
            let address = address.unwrap_or_else(|| "PLATFORM_REPOSITORY".to_string());
            format!("sudo git clone {address} {PLACE}")
        }
        Stands::Copy => format!("sudo git -C {PLACE} fetch --tags origin"),
        Stands::Shut => {
            return format!("  sudo chmod -R go+rX {PLACE}\n  then run the same command again for the rest of the step: {PLACE} is closed to this account, as a strict umask of root's leaves it, so where it was cloned from cannot be seen")
        }
        Stands::NotRoots(why) => {
            return format!("  no command is printed: {why}. Root runs only a copy that comes from where the releases do and that no other account can change: put that right as root, then ask again")
        }
    };
    // Never left out: the part of an older version takes away files this one
    // needs. One line, so no part runs when the version was not reached.
    let part = format!(
        "sudo git -C {PLACE} checkout --detach {version} && sudo {PLACE}/bootstrap.sh {part}"
    );
    [first, part]
        .into_iter()
        .chain(after)
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The upstream's options as bootstrap.sh takes them, none when the settings
/// name no upstream.
fn upstream(get: &dyn Fn(&str) -> String) -> String {
    let held = |name: &str| {
        let value = get(name);
        let holds = !value.is_empty() && rules::check(name, &value).is_ok();
        if holds {
            value
        } else {
            name.to_string()
        }
    };
    let address = get("TEHAS_ADAPTER_UPSTREAM");
    if address.is_empty() {
        return String::new();
    }
    let named = format!(" --upstream {}", held("TEHAS_ADAPTER_UPSTREAM"));
    if !load::names_upstream(&address) {
        return named;
    }
    format!(
        "{named} --upstream-spki \"{}\" --upstream-cert {} --upstream-cert-key {}",
        held("TEHAS_ADAPTER_UPSTREAM_SPKI"),
        held("TEHAS_ADAPTER_UPSTREAM_CERT"),
        held("TEHAS_ADAPTER_UPSTREAM_CERT_KEY")
    )
}

/// The shape of an account name bootstrap.sh takes. Any other is left for the
/// person to fill in.
fn account(name: &str) -> &str {
    let mut bytes = name.bytes();
    let holds = bytes
        .next()
        .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if holds {
        name
    } else {
        "ACCOUNT_NAME"
    }
}

/// What stands at `place`, for a host that takes its releases from `project`.
fn copy_of(base: &Path, place: &Path, owner: u32, project: &str) -> Stands {
    match stands(base, place, owner) {
        Stands::Copy => match cloned_from(place, project) {
            Some(true) => Stands::Copy,
            Some(false) => Stands::NotRoots(format!(
                "{} is not seen to be a clone of {project} with its own objects",
                place.display()
            )),
            None => Stands::Shut,
        },
        stands => stands,
    }
}

/// Whether `place` is a clone with its own objects, from this project or from
/// the name the built-in one had before, over a road nobody can change it on.
/// None where this account is not let in to look.
fn cloned_from(place: &Path, project: &str) -> Option<bool> {
    let denied = |e: &std::io::Error| e.kind() == ErrorKind::PermissionDenied;
    let look = |inside: &str| match fs::symlink_metadata(place.join(inside)) {
        Err(e) if denied(&e) => None,
        seen => Some(seen.ok()),
    };
    if !look(".git")?.is_some_and(|m| m.is_dir()) || look(".git/objects/info/alternates")?.is_some()
    {
        return Some(false);
    }
    if fs::File::open(place.join(".git/config")).is_err_and(|e| denied(&e)) {
        return None;
    }
    // With the file named, git asks nothing about who owns the folder.
    let config = [
        "config",
        "--file",
        ".git/config",
        "--get",
        "remote.origin.url",
    ];
    let origin = tree::git(place, &config).unwrap_or_default();
    let safe = ["https://", "ssh://", "git@"]
        .iter()
        .any(|road| origin.starts_with(road));
    let of = hosts::shipped().project_of(&origin);
    Some(of.filter(|_| safe).is_some_and(|of| {
        of.eq_ignore_ascii_case(project)
            || (project == release::pinned_repo() && of.eq_ignore_ascii_case(release::FORMER_REPO))
    }))
}

/// What stands at the place of root's copy.
#[derive(Debug, PartialEq)]
enum Stands {
    Nothing,
    Copy,
    /// Root's alone, and closed to this account.
    Shut,
    /// Not for root to use, and why.
    NotRoots(String),
}

/// The folders from `base` down to `place` and everything in it are `owner`'s
/// and no other account's to write: whoever can write one of them chooses what
/// root runs.
fn stands(base: &Path, place: &Path, owner: u32) -> Stands {
    let above = place.ancestors().skip(1).filter(|d| d.starts_with(base));
    let link = fs::symlink_metadata(place).is_ok_and(|m| m.is_symlink());
    let why = above
        .chain(link.then_some(place))
        .find_map(|d| {
            let link = fs::symlink_metadata(d).is_ok_and(|m| m.is_symlink());
            let why = link.then(|| format!("{} is a link", d.display()));
            why.or_else(|| changed_by_others(d, owner))
        })
        .or_else(|| changed_within(place, owner));
    if let Some(why) = why {
        return Stands::NotRoots(why);
    }
    match fs::symlink_metadata(place) {
        Ok(_) => Stands::Copy,
        Err(e) if e.kind() == ErrorKind::NotFound => Stands::Nothing,
        Err(e) => Stands::NotRoots(format!("{} cannot be looked at ({e})", place.display())),
    }
}

fn changed_within(path: &Path, owner: u32) -> Option<String> {
    changed_by_others(path, owner).or_else(|| {
        if !fs::symlink_metadata(path).ok()?.is_dir() {
            return None;
        }
        // One of root's that this account cannot read, it cannot write either.
        let mut inside = fs::read_dir(path).ok()?.flatten();
        inside.find_map(|e| changed_within(&e.path(), owner))
    })
}

fn changed_by_others(path: &Path, owner: u32) -> Option<String> {
    let m = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => {
            return None
        }
        Err(e) => return Some(format!("{} cannot be looked at ({e})", path.display())),
    };
    if m.uid() != owner {
        return Some(format!(
            "{} belongs to the uid {}, not to root",
            path.display(),
            m.uid()
        ));
    }
    // The mode of a link says nothing.
    (!m.is_symlink() && m.mode() & 0o022 != 0).then(|| {
        format!(
            "{} is open to the writes of others than root",
            path.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    const PART: &str = "plugins boss --repo acme/widget";

    fn lines(stands: &Stands) -> Vec<String> {
        let address = Some("https://git.example/acme/tehas".to_string());
        let said = worded(
            stands,
            address,
            Some("v9.8.7".into()),
            PART,
            Some("after".into()),
        );
        said.lines().map(String::from).collect()
    }

    #[test]
    fn with_no_copy_the_step_is_the_clone_the_part_only_after_the_detach_and_the_login_once() {
        assert_eq!(
            lines(&Stands::Nothing),
            [
                "  sudo git clone https://git.example/acme/tehas /opt/tehas",
                "  sudo git -C /opt/tehas checkout --detach v9.8.7 && sudo /opt/tehas/bootstrap.sh plugins boss --repo acme/widget",
                "  after",
            ]
        );
    }

    #[test]
    fn a_copy_that_stands_is_fetched_and_detached_before_the_part_and_never_cloned_again() {
        assert_eq!(
            lines(&Stands::Copy),
            [
                "  sudo git -C /opt/tehas fetch --tags origin",
                "  sudo git -C /opt/tehas checkout --detach v9.8.7 && sudo /opt/tehas/bootstrap.sh plugins boss --repo acme/widget",
                "  after",
            ]
        );
    }

    #[test]
    fn a_copy_that_is_not_roots_is_named_and_no_command_is_printed_for_it() {
        let said = lines(&Stands::NotRoots(
            "/opt/tehas belongs to the uid 1000, not to root".into(),
        ));
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("/opt/tehas belongs to the uid 1000, not to root"));
        assert!(!said[0].contains("sudo"), "{said:?}");
    }

    #[test]
    fn what_is_not_known_is_left_for_the_person_and_never_made_up() {
        let said = worded(&Stands::Nothing, None, None, "dev boss", None);
        assert_eq!(
            said,
            "  sudo git clone PLATFORM_REPOSITORY /opt/tehas\n  sudo git -C /opt/tehas checkout --detach VERSION && sudo /opt/tehas/bootstrap.sh dev boss"
        );
    }

    /// A folder standing for the one root's copy goes in, with a copy in it.
    fn copy(name: &str) -> (Dir, std::path::PathBuf, u32) {
        let d = dir(name);
        let base = d.0.join("opt");
        d.file("opt/tehas/bootstrap.sh", "");
        d.file("opt/tehas/.git/config", "");
        for shut in [
            "opt",
            "opt/tehas",
            "opt/tehas/.git",
            "opt/tehas/.git/config",
            "opt/tehas/bootstrap.sh",
        ] {
            mode(&d.0.join(shut), 0o755);
        }
        let me = fs::metadata(&base).unwrap().uid();
        (d, base, me)
    }

    fn mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_copy_is_used_only_when_nothing_in_it_or_above_it_is_another_accounts_to_write() {
        let (_d, base, me) = copy("root-copy");
        let place = base.join("tehas");
        let refused = |why: &str| match stands(&base, &place, me) {
            Stands::NotRoots(said) => assert!(said.contains(why), "{why}: {said}"),
            other => panic!("{why}: {other:?}"),
        };
        assert_eq!(stands(&base, &place, me), Stands::Copy);
        assert_eq!(stands(&base, &base.join("none"), me), Stands::Nothing);
        for open in ["", "tehas", "tehas/.git/config", "tehas/bootstrap.sh"] {
            for how in [0o775, 0o757] {
                mode(&base.join(open), how);
                refused("is open to the writes of others");
            }
            mode(&base.join(open), 0o755);
        }
        // A link inside is root's own; its mode says nothing.
        symlink("bootstrap.sh", place.join("link")).unwrap();
        assert_eq!(stands(&base, &place, me), Stands::Copy);
        // Nothing here is the next account's.
        let other = stands(&base, &place, me + 1);
        assert!(
            matches!(&other, Stands::NotRoots(why) if why.contains("not to root")),
            "{other:?}"
        );
        // An open folder above an empty place is refused before the clone.
        mode(&base, 0o777);
        assert!(matches!(
            stands(&base, &base.join("none"), me),
            Stands::NotRoots(_)
        ));
        mode(&base, 0o755);
        fs::rename(&place, base.join("moved")).unwrap();
        symlink("moved", &place).unwrap();
        refused("is a link");
    }

    #[test]
    fn a_copy_is_used_only_when_it_was_cloned_from_where_the_releases_come_from() {
        let d = dir("root-origin");
        let pinned = release::pinned_repo();
        let from = |url: &str, project: &str| {
            d.file(
                ".git/config",
                &format!("[remote \"origin\"]\n\turl = {url}\n"),
            );
            cloned_from(d.0.path(), project) == Some(true)
        };
        let host = hosts::shipped().listed()[0];
        assert!(from(&format!("https://{host}/{pinned}"), pinned));
        assert!(from(&format!("git@{host}:{pinned}.git"), pinned));
        assert!(from(
            &format!("https://{host}/{}", release::FORMER_REPO),
            pinned
        ));
        assert!(!from(
            &format!("https://{host}/{}", release::FORMER_REPO),
            "acme/tehas"
        ));
        assert!(!from(&format!("https://{host}/acme/tehas"), pinned));
        assert!(
            !from("/home/boss/tehas/platform", pinned),
            "files of an account"
        );
        assert!(!from(&format!("http://{host}/{pinned}"), pinned));
        assert!(from(&format!("ssh://git@{host}/{pinned}"), pinned));
        d.file(".git/objects/info/alternates", "/home/boss/objects\n");
        let seen = || cloned_from(d.0.path(), pinned);
        assert_eq!(seen(), Some(false), "the objects of an account");
        fs::remove_file(d.0.join(".git/objects/info/alternates")).unwrap();
        assert_eq!(seen(), Some(true));
        fs::remove_file(d.0.join(".git/config")).unwrap();
        assert_eq!(seen(), Some(false), "no copy of git's");
    }

    /// Root's clone under a umask of 077 is 0700 and root's: closed to the
    /// account that asks. Here that account owns the copy, so the bits it is
    /// asked by are the owner's.
    #[test]
    fn a_copy_closed_to_this_account_is_opened_and_never_called_foreign() {
        let (d, base, me) = copy("root-shut");
        if me == 0 {
            return; // nothing is closed to root
        }
        let (place, pinned) = (base.join("tehas"), release::pinned_repo());
        let host = hosts::shipped().listed()[0];
        d.file(
            "opt/tehas/.git/config",
            &format!("[remote \"origin\"]\n\turl = https://{host}/{pinned}\n"),
        );
        let seen = || copy_of(&base, &place, me, pinned);
        assert_eq!(seen(), Stands::Copy);
        for (shut, open) in [("", 0o755), (".git", 0o755), (".git/config", 0o644)] {
            mode(&place.join(shut), 0o000);
            let said = seen();
            mode(&place.join(shut), open);
            assert_eq!(said, Stands::Shut, "{shut:?}");
        }
        let said = lines(&Stands::Shut);
        assert_eq!(said[0], "  sudo chmod -R go+rX /opt/tehas");
        assert!(
            said.len() == 2 && said[1].starts_with("  then run the same command again"),
            "{said:?}"
        );
    }

    #[test]
    fn every_name_in_the_part_is_held_to_its_shape() {
        let part = |repo: &str, up: [&str; 4], user: &str| {
            let get = |name: &str| match name {
                "TEHAS_REPO" => repo.to_string(),
                "TEHAS_ADAPTER_UPSTREAM" => up[0].to_string(),
                "TEHAS_ADAPTER_UPSTREAM_SPKI" => up[1].to_string(),
                "TEHAS_ADAPTER_UPSTREAM_CERT" => up[2].to_string(),
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY" => up[3].to_string(),
                _ => String::new(),
            };
            let said = plugins(Path::new("/nonexistent"), user, &get);
            let line = said
                .lines()
                .find(|l| l.contains("bootstrap.sh"))
                .unwrap_or(&said);
            let (_, part) = line
                .split_once(" && sudo /opt/tehas/bootstrap.sh ")
                .unwrap();
            part.to_string()
        };
        let pin = "a".repeat(64);
        let none = [""; 4];
        assert_eq!(part("acme/widget", none, "boss"), PART);
        assert_eq!(
            part("a/b;id", none, "boss; id"),
            "plugins ACCOUNT_NAME --repo TEHAS_REPO"
        );
        assert_eq!(
            part("", ["direct", "", "", ""], "_b-1"),
            "plugins _b-1 --upstream direct"
        );
        assert_eq!(
            part("a/b", ["https://up.example", &pin, "/c.pem", "/k.pem"], "boss"),
            format!("plugins boss --repo a/b --upstream https://up.example --upstream-spki \"{pin}\" --upstream-cert /c.pem --upstream-cert-key /k.pem")
        );
        assert_eq!(
            part("a/b", ["https://up.example;id", "$(id)", "", "/k`id`"], "boss"),
            "plugins boss --repo a/b --upstream TEHAS_ADAPTER_UPSTREAM --upstream-spki \"TEHAS_ADAPTER_UPSTREAM_SPKI\" --upstream-cert TEHAS_ADAPTER_UPSTREAM_CERT --upstream-cert-key TEHAS_ADAPTER_UPSTREAM_CERT_KEY"
        );
    }

    #[test]
    fn the_verb_takes_one_tree() {
        assert_eq!(verb(&[]), 64);
        assert_eq!(verb(&["a".into(), "b".into()]), 64);
    }
}
