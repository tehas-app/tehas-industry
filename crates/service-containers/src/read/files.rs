//! The key files of factories that are read over HTTPS no more, taken out of
//! the workshop's container.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use factory_read::{Reader, STAGED};
use provision::{Machines, Service, Target};

use super::ContainerKeys;
use super::place::owner;
use crate::machine::root;
use crate::workshop::MILLS_ROOT;

const ON: Target = Target::Service(Service::Workshop);

/// How long the files of all factories may take, or no factory is begun any
/// more. A step is one run in the container and is ended after 25 seconds; a
/// session's is run as the session's own user, who can hold it up for as long.
pub(super) const FILES: Duration = Duration::from_secs(8 * 60);

/// A factory whose files go, and whether it may have been read over HTTPS by
/// what the host kept of it.
pub(super) type Left = (String, bool);

/// The factories with a key in the folder of the watch and the console, or none
/// where that is not known. The watch's is the first that is placed.
pub(super) fn owners(machines: &impl Machines) -> BTreeSet<String> {
    ContainerKeys(machines).factories().unwrap_or_default()
}

/// Removes each key file of `factories` in the container. What is not removed is
/// said, with how a person ends it on the machines of `project`. A container that
/// is not there has none. `clock` gives the time.
pub(super) fn files_out(
    machines: &impl Machines,
    project: Option<&str>,
    factories: &[Left],
    clock: impl Fn() -> Instant,
) -> Vec<String> {
    if factories.is_empty() || machines.exists(&ON) == Ok(false) {
        return Vec::new();
    }
    let Some(users) = users(machines) else {
        return not_looked(project, factories);
    };
    let keys = ContainerKeys(machines);
    let end = clock() + FILES;
    let mut said = Vec::new();
    let mut passed_over = BTreeSet::new();
    // The sessions come last: only their steps can be held up by somebody.
    for reader in [Reader::Watch, Reader::Session] {
        for (factory, _) in factories {
            let (user, folder) = owner(reader, factory);
            // One whose sessions the workshop never had has no such user.
            if !users.contains(&user) {
                continue;
            }
            if clock() >= end {
                passed_over.insert(factory.as_str());
                continue;
            }
            if let Err(why) = keys.clear(reader, factory) {
                said.push(format!(
                    "factory {factory}: a file with a key to its read port may be left in \
                     {folder} of the workshop's container: it {why}. To remove it: {} runuser \
                     -u {user} -- {}",
                    in_it(project),
                    removal(&[factory], &folder)
                ));
            }
        }
    }
    if !passed_over.is_empty() {
        let names: Vec<&str> = passed_over.into_iter().collect();
        said.push(format!(
            "{}: the files with the keys to their read ports took too long, and those of these \
             factories may be left in the workshop's container. {}",
            names.join(", "),
            by_hand(project, &names)
        ));
    }
    said
}

/// What is said where nobody could look into the container.
fn not_looked(project: Option<&str>, factories: &[Left]) -> Vec<String> {
    let of = |was: bool| -> Vec<&str> {
        let of = factories.iter().filter(|(_, https)| *https == was);
        of.map(|(name, _)| name.as_str()).collect()
    };
    let mut said = Vec::new();
    let (read, never) = (of(true), of(false));
    if !read.is_empty() {
        said.push(format!(
            "{}: files with the keys to their read ports may be left in the workshop's \
             container, which does not run or does not answer. Once it runs: {}",
            read.join(", "),
            by_hand(project, &read)
        ));
    }
    if !never.is_empty() {
        said.push(format!(
            "{}: not read over HTTPS as far as this host knows. Whether a first step to it that \
             was cut off left a file was not looked at, since the workshop's container does not \
             run or does not answer",
            never.join(", ")
        ));
    }
    said
}

/// How a person removes the files of `factories`, and no others: the keys of the
/// rest may be in use.
fn by_hand(project: Option<&str>, factories: &[&str]) -> String {
    let folders = format!("{} {MILLS_ROOT}/*/read-keys", super::keys_folder());
    format!(
        "To remove them: {} sh -c '{}'",
        in_it(project),
        removal(factories, &folders)
    )
}

/// The beginning of a command that a person runs in the container.
fn in_it(project: Option<&str>) -> String {
    let project = project.map(|p| format!("--project {p} "));
    let project = project.unwrap_or_default();
    format!("sudo incus {project}exec {} --", ON.name())
}

/// The command that removes the key files of `factories` in `folders`, and what a
/// cut step staged of them, as `read-keys clear` does. It can stand in single
/// quotes.
fn removal(factories: &[&str], folders: &str) -> String {
    let of = |f: &&str| [format!("\"{f}.*\""), format!("\"{STAGED}{f}.*\"")];
    let names: Vec<String> = factories.iter().flat_map(of).collect();
    let names = names.join(" -o -name ");
    format!("find {folders} -maxdepth 1 \\( -name {names} \\) -delete")
}

/// The users of the container by name, or none where it does not say.
fn users(machines: &impl Machines) -> Option<BTreeSet<String>> {
    let ran = machines
        .exec(&ON, &root(&["getent", "passwd"]).ok()?)
        .ok()?;
    let names = ran
        .ended
        .ok()
        .then(|| String::from_utf8(ran.stdout).ok())??;
    let names = names.lines().filter_map(|line| line.split(':').next());
    let names: BTreeSet<String> = names.map(str::to_owned).collect();
    // A list without root is none.
    names.contains("root").then_some(names)
}
