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
//!   console update root-unit <root> <unit file> <id> <instance>
//!
//! Why the adapter host's unit of the instance <id> owes that step: what the
//! tree at <root> would write is not what stands. Nothing is printed for a unit
//! that is the same, that cannot be compared, or that a newer release left.
//! The tree's bootstrap.sh makes the text, as it does for root. Only the unit
//! is read, so a drop in beside it changes nothing. The drop ins that step
//! writes beside the instance's services are looked for as well, and one that
//! does not stand is owed. Exit 0, 64 usage.
//!
//! Root runs nothing that another account can change, and only what comes from
//! where this host takes its releases: a copy that is not root's alone, or was
//! cloned from elsewhere, is named and no command is printed for it. Every
//! name in a command is held to its shape first, and one that has not got it
//! is left for the person to fill in: a word in capitals, which the command
//! refuses as it stands. Brackets would be a redirection to a shell.

use super::{output, say, tell, timed, tree};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Stdio;
use tehas_core::home::{Home, State};
use tehas_core::plugin::{hosts, unit as units};
use tehas_core::release;
use tehas_core::settings::{load, rules};

/// The one place of root's copy.
const PLACE: &str = "/opt/tehas";
/// bootstrap.sh adapter-unit, which reads two files and the passwd.
const UNIT_LIMIT: u32 = 20;
/// The upstream's options of bootstrap.sh, each with the setting it takes.
const UPSTREAM: [(&str, &str); 4] = [
    ("--upstream", "TEHAS_ADAPTER_UPSTREAM"),
    ("--upstream-spki", "TEHAS_ADAPTER_UPSTREAM_SPKI"),
    ("--upstream-cert", "TEHAS_ADAPTER_UPSTREAM_CERT"),
    ("--upstream-cert-key", "TEHAS_ADAPTER_UPSTREAM_CERT_KEY"),
];

pub fn verb(given: &[String]) -> u8 {
    let [root] = given else {
        tell("console update root-step: usage: <root>");
        return 64;
    };
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    say(&plugins(Path::new(root), &crate::account::name(), &get));
    0
}

pub fn unit_verb(given: &[String]) -> u8 {
    let [root, unit, id, instance] = given else {
        tell("console update root-unit: usage: <root> <unit file> <id> <instance>");
        return 64;
    };
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    if let Some(why) = unit_owed(Path::new(root), Path::new(unit), id, instance, &get) {
        say(&why);
    }
    0
}

/// What install.sh's later line says of a unit that is not this version's,
/// and of the drop ins that do not stand beside the instance's services.
fn unit_owed(
    root: &Path,
    unit: &Path,
    id: &str,
    instance: &str,
    get: &dyn Fn(&str) -> String,
) -> Option<String> {
    let said = [
        text_owed(root, unit, id, instance, get),
        drop_ins_owed(unit, id),
    ];
    let said: Vec<String> = said.into_iter().flatten().collect();
    (!said.is_empty()).then(|| said.join("; "))
}

/// The drop ins of the services beside `unit` that do not stand. None too
/// where `unit` itself does not: that is owed by another line.
fn drop_ins_owed(unit: &Path, id: &str) -> Option<String> {
    let folder = unit.parent().filter(|_| unit.is_file())?;
    let missing: Vec<String> = units::missing_drop_ins(folder, id)
        .iter()
        .map(|drop_in| drop_in.display().to_string())
        .collect();
    let word = if missing.len() == 1 { "is" } else { "are" };
    (!missing.is_empty()).then(|| {
        format!(
            "{} {word} not there: that run writes what is missing beside a service",
            missing.join(", ")
        )
    })
}

/// What is said of a unit whose text is not the one of the tree at `root`.
fn text_owed(
    root: &Path,
    unit: &Path,
    id: &str,
    instance: &str,
    get: &dyn Fn(&str) -> String,
) -> Option<String> {
    let stands = fs::read_to_string(unit).ok()?;
    let history = Home::new(get("TEHAS_HOME")).state(State::ReleaseHistory);
    let history = fs::read_to_string(history).unwrap_or_default();
    if tree::named(root).is_some_and(|version| went_back(&version, &history)) {
        return None;
    }
    let mut ask = timed(UNIT_LIMIT, root.join("bootstrap.sh"));
    ask.args(["adapter-unit", id, instance, &get("TEHAS_REPO")]);
    if load::names_upstream(&get("TEHAS_ADAPTER_UPSTREAM")) {
        for (option, setting) in UPSTREAM {
            ask.args([option, &get(setting)]);
        }
    }
    let (rc, writes) = output(ask.stderr(Stdio::null()));
    (rc == 0 && writes != stands.trim_end_matches('\n')).then(|| {
        format!(
            "{} is not the one of this version, and the adapter host stays on it until that run goes",
            unit.display()
        )
    })
}

/// Whether `version` runs here after a newer one, as the history of the
/// switches has it: the unit may then be the newer one's, which is no older
/// unit to bring up.
fn went_back(version: &str, history: &str) -> bool {
    let mut switches = history.lines().rev();
    switches.next() == Some(version)
        && switches
            .find(|was| *was != version)
            .is_some_and(|was| super::release::older(version, was))
}

/// The plugins part for `user`, with the repository and the upstream of the
/// settings `get` reads.
pub(crate) fn plugins(root: &Path, user: &str, get: &dyn Fn(&str) -> String) -> String {
    let user = account(user);
    let part = plugins_part(user, get, &upstream(get));
    let after = format!(
        "then {}: what runs as {user} now does not have the group this puts it in",
        login_again(user)
    );
    step(root, get, &part, Some(after))
}

/// The plugins part for `user`, with the repository the settings `get` reads
/// and the upstream's options `upstream`.
fn plugins_part(user: &str, get: &dyn Fn(&str) -> String, upstream: &str) -> String {
    let repo = match get("TEHAS_REPO").as_str() {
        "" => String::new(),
        r if rules::is_repo(r) => format!(" --repo {r}"),
        _ => " --repo TEHAS_REPO".to_string(),
    };
    format!("plugins {user}{repo}{upstream}")
}

/// Root's step on the way back below 2.2 of a factory behind an upstream,
/// from the version `now` the host runs: root's copy, the plugins part of
/// `now` with the upstream taken off, which writes the adapter host's drop
/// in without the upstream's credentials (a 2.1 does not know that drop
/// in), then the plugins part of `to` the same way, which writes the unit
/// that version's install.sh holds instance.env to. Without `--upstream
/// direct` the bootstrap.sh of a 2.1 keeps the upstream the unit names.
pub(crate) fn upstream_off(now: Option<String>, to: &str) -> String {
    let get = |name: &str| std::env::var(name).unwrap_or_default();
    let setting = get("TEHAS_RELEASE_REPO");
    let project = release::repo_of(&setting);
    let stands = on_this_machine(project);
    let address = hosts::shipped().address_of(project);
    upstream_off_at(&stands, address, now, to, &crate::account::name(), &get)
}

fn upstream_off_at(
    stands: &Stands,
    address: Option<String>,
    now: Option<String>,
    to: &str,
    user: &str,
    get: &dyn Fn(&str) -> String,
) -> String {
    let part = plugins_part(account(user), get, " --upstream direct");
    // One line. Where root's copy cannot be put at the version that runs, the
    // part of `to` is not reached, and the drop in keeps nothing stale behind
    // a unit that looks done. That version's part itself ends 1 on a host that
    // does not give the plugins what they need, so whatever it ends with, the
    // part of `to` follows, and the line ends with the fault of either. One
    // refused before it wrote leaves the drop in with the upstream's
    // credentials beside a unit without them, so the words around the line
    // ask for it once more.
    let both = format!(
        "{{ {}; first=$?; {} && [ $first = 0 ]; }}",
        run_of(&part),
        part_at(to, &part)
    );
    worded(stands, address, now, &both, None)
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
    let stands = on_this_machine(project);
    worded(&stands, address, tree::named(root), &run_of(part), after)
}

/// `part` of root's copy at `version`. One line, so no part runs when the
/// version was not reached.
fn part_at(version: &str, part: &str) -> String {
    at(version, &run_of(part))
}

/// `then`, once root's copy is at `version`.
fn at(version: &str, then: &str) -> String {
    format!("sudo git -C {PLACE} checkout --detach {version} && {then}")
}

/// `part` of root's copy as it stands.
fn run_of(part: &str) -> String {
    format!("sudo {PLACE}/bootstrap.sh {part}")
}

fn worded(
    stands: &Stands,
    address: Option<String>,
    version: Option<String>,
    then: &str,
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
            return format!("  no command is printed: {why}. Root runs only a copy that comes from where the releases do and that no other account can change: put that right as root, or move the copy away and start with the clone, then ask again")
        }
    };
    // Never left out: the part of an older version takes away files this one
    // needs.
    [first, at(&version, then)]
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
    let given = if load::names_upstream(&address) {
        &UPSTREAM[..]
    } else {
        &UPSTREAM[..1]
    };
    given
        .iter()
        .map(|(option, setting)| match *option {
            // Two pins stand in one argument.
            "--upstream-spki" => format!(" {option} \"{}\"", held(setting)),
            _ => format!(" {option} {}", held(setting)),
        })
        .collect()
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

/// What stands at the one place of root's copy, on the machine of this run.
#[cfg(not(test))]
fn on_this_machine(project: &str) -> Stands {
    copy_of(Path::new("/"), Path::new(PLACE), 0, project)
}

/// The unit tests of this crate word the step for a machine with no copy, and
/// not for the one they run on: the work image of a cycle has a folder there.
/// A test of another copy hands it in; that a program asks its machine is held
/// by the whole runs of console/tests/update.rs.
#[cfg(test)]
fn on_this_machine(_: &str) -> Stands {
    Stands::Nothing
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
            &run_of(PART),
            Some("after".into()),
        );
        said.lines().map(String::from).collect()
    }

    #[test]
    fn the_step_that_takes_the_upstream_off_is_the_part_of_the_version_gone_back_to() {
        let get = |name: &str| match name {
            "TEHAS_REPO" => "acme/widget".to_string(),
            _ => String::new(),
        };
        // The copy's lines are worded's, held by the laws below; the part is
        // the plugins part of the version gone back to, with the upstream off.
        // The part of the version that runs comes first, so that its drop in
        // loses the upstream's credentials, then the part of the version gone
        // back to, on the same line and whatever the first ended with.
        let part = "plugins boss --repo acme/widget --upstream direct";
        let now = || Some("v2.2.0".to_string());
        let address = || Some("https://git.example/acme/tehas".to_string());
        for stands in [Stands::Nothing, Stands::Copy] {
            let said = upstream_off_at(&stands, address(), now(), "v2.1.4", "boss", &get);
            let both = format!(
                "{{ sudo /opt/tehas/bootstrap.sh {part}; first=$?; {} && [ $first = 0 ]; }}",
                part_at("v2.1.4", part)
            );
            assert_eq!(
                said,
                worded(&stands, address(), now(), &both, None),
                "{stands:?}"
            );
            assert_eq!(said.lines().count(), 2, "{said}");
        }
        let said = upstream_off_at(&Stands::Nothing, None, now(), "v2.1.4", "Not A Name", &get);
        let named = "plugins ACCOUNT_NAME --repo acme/widget --upstream direct";
        let second = part_at("v2.1.4", named);
        let both = format!(
            "{{ {}; first=$?; {second} && [ $first = 0 ]; }}",
            run_of(named)
        );
        assert_eq!(
            said.lines().nth(1),
            Some(format!("  {}", at("v2.2.0", &both)).as_str()),
            "{said}"
        );
    }

    /// The line as a shell runs it, with root's commands stood in for: a
    /// version that cannot be reached leaves the part of the version gone back
    /// to unreached. The first part, once it ran, is followed by the other
    /// whatever it ended with, and the line ends with the fault of either.
    #[test]
    fn a_first_part_that_ends_with_a_fault_does_not_keep_the_other_from_running() {
        let get = |_: &str| String::new();
        let d = dir("root-chain");
        let calls = d.0.join("calls");
        let run = |now: Option<String>, faulty: &str| {
            let said = upstream_off_at(&Stands::Copy, None, now, "v2.1.4", "boss", &get);
            let line = said
                .lines()
                .nth(1)
                .unwrap_or_default()
                .trim()
                .replace("sudo ", "run ");
            let _ = fs::remove_file(&calls);
            let script = format!(
                "run() {{ echo \"$*\" >>'{}'; case \"$*\" in *VERSION*|*v9.9.9*) return 1;; *bootstrap.sh*) case \" {faulty} \" in *\" $(grep -c bootstrap.sh '{0}') \"*) return 1;; esac;; esac; }}\n{line}\n",
                calls.display()
            );
            let ok = std::process::Command::new("sh")
                .arg("-c")
                .arg(script)
                .status()
                .unwrap();
            (ok.success(), fs::read_to_string(&calls).unwrap_or_default())
        };
        for refused in [None, Some("v9.9.9".to_string())] {
            let (ok, calls) = run(refused, "");
            assert!(!ok, "{calls}");
            assert!(
                !calls.contains("v2.1.4"),
                "the part of v2.1.4 was reached: {calls}"
            );
            assert!(!calls.contains("bootstrap.sh"), "{calls}");
        }
        // The parts that end with a fault, by their place.
        for faulty in ["", "1", "2", "1 2"] {
            let (ok, calls) = run(Some("v2.2.0".to_string()), faulty);
            assert_eq!(ok, faulty.is_empty(), "{faulty}: {calls}");
            let order: Vec<&str> = calls.lines().collect();
            assert_eq!(order.len(), 4, "{faulty}: {calls}");
            assert!(order[0].ends_with("checkout --detach v2.2.0"), "{calls}");
            assert!(order[2].ends_with("checkout --detach v2.1.4"), "{calls}");
            assert!(order[3].ends_with("--upstream direct"), "{calls}");
        }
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
        let said = worded(&Stands::Nothing, None, None, &run_of("dev boss"), None);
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

    /// The answer of the unit tests stands in no program: cargo sets `test` for
    /// a test build alone, and outside it the one body asks the machine, which
    /// both callers go through. Held in the source, since a program shows
    /// nothing of it: the other body has no words and a release no symbols.
    #[test]
    fn a_program_asks_its_machine_and_the_answer_of_the_tests_is_in_none() {
        let source = include_str!("root.rs");
        let shipped = tehas_core::testing::product_code(source);
        let asks = "#[cfg(not(test))]\nfn on_this_machine(project: &str) -> Stands {\n    copy_of(Path::new(\"/\"), Path::new(PLACE), 0, project)\n}\n";
        let answers =
            "#[cfg(test)]\nfn on_this_machine(_: &str) -> Stands {\n    Stands::Nothing\n}\n";
        // For tests alone: it is in the file, and not in what ships.
        assert_eq!(source.matches(answers).count(), 1);
        for (text, times) in [
            (asks, 1),
            ("fn on_this_machine(", 1),
            ("= on_this_machine(project);", 2),
            ("cfg(", 1),
            ("cfg!(", 0),
            ("cfg_attr(", 0),
            // No other way to the folder than `asks`.
            ("Path::new(PLACE)", 1),
        ] {
            assert_eq!(shipped.matches(text).count(), times, "{text}");
        }
    }

    /// The work image of a cycle has such a folder, for tehas-forge. A clone
    /// into it would end with a fault and so would a fetch, so neither is
    /// printed, and the line names the folder.
    #[test]
    fn a_folder_that_is_no_clone_is_named_and_no_command_is_printed_for_it() {
        let (_d, base, me) = copy("root-no-clone");
        let place = base.join("tehas");
        fs::remove_dir_all(place.join(".git")).unwrap();
        let seen = || copy_of(&base, &place, me, "acme/tehas");
        let why = format!(
            "{} is not seen to be a clone of acme/tehas with its own objects",
            place.display()
        );
        assert_eq!(seen(), Stands::NotRoots(why.clone()));
        assert_eq!(
            lines(&seen()),
            [format!("  no command is printed: {why}. Root runs only a copy that comes from where the releases do and that no other account can change: put that right as root, or move the copy away and start with the clone, then ask again")]
        );
        fs::remove_dir_all(&place).unwrap();
        assert_eq!(seen(), Stands::Nothing);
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
    fn the_verbs_take_their_arguments_and_no_others() {
        assert_eq!(verb(&[]), 64);
        assert_eq!(verb(&["a".into(), "b".into()]), 64);
        assert_eq!(unit_verb(&["a".into(), "b".into(), "c".into()]), 64);
    }

    const ID: &str = "0a1b2c3d";
    const INSTANCE: &str = "/srv/widget";
    const DIRECT: [&str; 4] = ["direct", "", "", ""];

    /// A release's tree with this checkout's bootstrap.sh and templates, and a
    /// home beside it.
    fn release_tree(d: &Dir, version: &str) -> std::path::PathBuf {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = d.0.join("tree");
        d.file("tree/VERSION", &format!("{version}\n"));
        for part in ["bootstrap.sh", "host"] {
            symlink(checkout.join(part), root.join(part)).unwrap();
        }
        root
    }

    fn settings(d: &Dir, repo: &str, up: [&str; 4]) -> impl Fn(&str) -> String {
        let home = d.0.join("home").display().to_string();
        let (repo, up) = (repo.to_string(), up.map(String::from));
        move |name| match name {
            "TEHAS_HOME" => home.clone(),
            "TEHAS_REPO" => repo.clone(),
            _ => UPSTREAM
                .iter()
                .position(|(_, setting)| *setting == name)
                .map_or(String::new(), |at| up[at].clone()),
        }
    }

    /// The unit root's step of `root` writes; test/bootstrap_plugins_test.sh
    /// holds adapter-unit to what the plugins part really wrote.
    fn unit_of(root: &Path, options: &[&str]) -> String {
        let mut ask = timed(UNIT_LIMIT, root.join("bootstrap.sh"));
        let (rc, text) = output(
            ask.args(["adapter-unit", ID, INSTANCE, "acme/widget"])
                .args(options),
        );
        assert_eq!(rc, 0);
        text + "\n"
    }

    #[test]
    fn a_unit_that_is_not_this_versions_owes_the_step_and_one_that_is_does_not() {
        let d = dir("root-unit");
        let root = release_tree(&d, "v2.2.0-beta.2");
        let pin = "a".repeat(64);
        let up = ["https://up.example", &pin, "/c.pem", "/k.pem"];
        let options: Vec<&str> = UPSTREAM
            .iter()
            .zip(up)
            .flat_map(|(o, v)| [o.0, v])
            .collect();
        for (up, text) in [
            (DIRECT, unit_of(&root, &[])),
            ([""; 4], unit_of(&root, &[])),
            (up, unit_of(&root, &options)),
        ] {
            let get = settings(&d, "acme/widget", up);
            let unit = d.file("etc/tehas-ad.service", &text);
            let owed = || unit_owed(&root, &unit, ID, INSTANCE, &get);
            assert_eq!(owed(), None);
            // A drop in of root's beside it is not the unit.
            d.file(
                "etc/tehas-ad.service.d/mine.conf",
                "[Service]\nCPUQuota=50%\n",
            );
            assert_eq!(owed(), None);
            // The unit of 2.2.0-beta.1, which had no order against the manager.
            let older: String = text
                .split_inclusive('\n')
                .filter(|l| !l.starts_with("Before=user@"))
                .collect();
            assert_ne!(older, text);
            fs::write(&unit, older).unwrap();
            let said = owed().unwrap();
            assert!(
                said.starts_with(&format!(
                    "{} is not the one of this version",
                    unit.display()
                )),
                "{said}"
            );
        }
    }

    /// A host whose units stand from before the drop ins is told the ones
    /// that are not there, of the services that are, and of no other
    /// instance's; once they stand nothing is said.
    #[test]
    fn a_service_without_its_drop_in_owes_the_step() {
        let d = dir("root-unit-drop-ins");
        let root = release_tree(&d, "v2.3.0-beta.1");
        let get = settings(&d, "acme/widget", DIRECT);
        let at = |role: &str| format!("etc/tehas-{role}-{ID}.service");
        let unit = d.file(at("ad"), &unit_of(&root, &[]));
        let owed = || unit_owed(&root, &unit, ID, INSTANCE, &get);
        d.file("etc/tehas-op-99999999.service", "another instance's\n");
        let drop_in = |role: &str| format!("{}.d/zzzz-tehas.conf", at(role));
        d.file(drop_in("ad"), "[Service]\n");
        assert_eq!(owed(), None, "the one service that stands has its own");
        d.file(at("op"), "[Service]\n");
        d.file(at("af"), "[Service]\n");
        let said = owed().unwrap();
        let path = |role: &str| d.0.join(drop_in(role)).display().to_string();
        assert!(
            said.starts_with(&format!("{}, {} are not there", path("op"), path("af")))
                && !said.contains(&path("ad")),
            "{said}"
        );
        d.file(drop_in("op"), "[Service]\n");
        assert!(owed()
            .unwrap()
            .starts_with(&format!("{} is not", path("af"))));
        d.file(drop_in("af"), "[Service]\n");
        assert_eq!(owed(), None);
        // Both owed are said together, in one line.
        fs::write(&unit, "an older one\n").unwrap();
        fs::remove_file(d.0.join(drop_in("op"))).unwrap();
        let said = owed().unwrap();
        assert!(
            said.contains("is not the one of this version")
                && said.contains(&format!("; {} is not there", path("op")))
                && !said.contains('\n'),
            "{said}"
        );
    }

    #[test]
    fn a_unit_that_cannot_be_compared_owes_nothing() {
        let d = dir("root-unit-silent");
        let root = release_tree(&d, "v2.2.0-beta.2");
        let unit = d.file("etc/tehas-ad.service", "another\n");
        let owed = |root: &Path, unit: &Path, repo: &str| {
            unit_owed(root, unit, ID, INSTANCE, &settings(&d, repo, DIRECT))
        };
        assert!(owed(&root, &unit, "acme/widget").is_some());
        // No unit, a tree that cannot say what it writes, a setting out of shape.
        assert_eq!(owed(&root, &d.0.join("none"), "acme/widget"), None);
        assert_eq!(owed(&d.0.join("home"), &unit, "acme/widget"), None);
        assert_eq!(owed(&root, &unit, "acme"), None);
        if fs::metadata(&unit).unwrap().uid() != 0 {
            mode(&unit, 0o000);
            assert_eq!(owed(&root, &unit, "acme/widget"), None);
        }
    }

    #[test]
    fn the_way_back_to_an_older_release_owes_no_step_for_the_newer_ones_unit() {
        let d = dir("root-unit-back");
        let root = release_tree(&d, "v2.2.0-beta.2");
        let unit = d.file("etc/tehas-ad.service", "a newer one\n");
        for (history, owes) in [
            ("", true),
            ("v2.2.0-beta.2\n", true),
            ("v2.2.0-beta.1\nv2.2.0-beta.2\n", true),
            ("v2.2.0-beta.3\nv2.2.0-beta.2\n", false),
            ("v2.2.0-beta.3\nv2.2.0-beta.2\nv2.2.0-beta.2\n", false),
            // A checkout's run after the releases: the history is not its own.
            ("v2.2.0-beta.2\nv2.2.0\n", true),
        ] {
            d.file("home/state/release-history", history);
            let said = unit_owed(
                &root,
                &unit,
                ID,
                INSTANCE,
                &settings(&d, "acme/widget", DIRECT),
            );
            assert_eq!(said.is_some(), owes, "{history:?}");
        }
    }
}
