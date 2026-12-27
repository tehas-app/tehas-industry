//! Which factories of the chat still have the MCP key from before each
//! factory's sessions had a user of their own, until each has another.
//!
//! What is kept is a sum of each such key, in a file of root's own on the
//! host: no session sees the host, and the key is not in it. A key that was
//! changed since is another's sum, whoever changed it. That the factory
//! itself goes by the new one is said only when the record of its install says
//! that it ended and the factory's own file holds that very key: the machine
//! gives the sum of what is there, never the key.
//!
//! The workshop's container has copies of each key, which `workshop create`
//! writes. They are asked in the same way, with a record or without one, so a
//! `create` that is still to come after a factory's install is named. `create`
//! asks the same ([`copies_off`]), so it writes a copy that is not the key also
//! where it has applied all before.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::time::Duration;

use provision::create::Runner;
use provision::layout::Layout;
use provision::{
    Ended, Install, MachineName, MachineState as _, Machines as _, Presence, Ran, Service, Target,
    install_read,
};
use sha2::{Digest as _, Sha256};

use crate::machine;
use crate::workshop::{self, Mill, SECRETS, USER};

const ON: Service = Service::Workshop;

/// The file, a line for each factory: its name, a space, the sum.
fn file(l: &Layout) -> PathBuf {
    l.root.join("var/lib/industry-chat-keys")
}

fn sum(key: &str) -> String {
    format!("{:x}", Sha256::digest(format!("mcp/{}", key.trim_end())))
}

/// Prints the sum of the MCP key in the file it is given.
const SUM_SH: &str = r#"key=$(sed -n "s/^$2=//p" "$1") && [ -n "$key" ] || exit 1
printf 'mcp/%s' "$key" | sha256sum"#;

/// Whether `factory`'s own file holds the key of `sum`, or None where its
/// machine does not say.
fn has<R: Runner>(r: &R, user: &str, factory: &str, sum: &str) -> Option<bool> {
    let (home, name) = (format!("/home/{user}"), settings::view::MCP_KEYS);
    let at = format!("{home}/.config/tehas/env");
    let ask = ["sh", "-c", SUM_SH, "sh", at.as_str(), name];
    let run = machine::as_user(user, &home, &[], &ask).ok()?;
    let on = Target::Factory(MachineName::new(factory).ok()?);
    let ran = r.machines().exec(&on, &run).ok()?;
    Some(said_sum(&ran)? == sum)
}

/// The sum that a machine answered, or None where its answer is none.
fn said_sum(ran: &Ran) -> Option<&str> {
    let said = std::str::from_utf8(&ran.stdout).ok()?;
    let sum = said.split_whitespace().next()?;
    let is_one = sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit());
    (ran.ended.ok() && is_one).then_some(sum)
}

/// What [`COPY_SH`] ends with where nothing is at the path.
const NOT_THERE: i32 = 3;

/// Prints the sum of the MCP key that is all of the file it is given, of which
/// it reads no more than any key has. A link is not followed, and what is no
/// file is not opened.
const COPY_SH: &str = r#"[ ! -L "$1" ] || exit 4
[ -e "$1" ] || exit 3
[ -f "$1" ] && key=$(head -c 4096 -- "$1") && [ -n "$key" ] || exit 4
printf 'mcp/%s' "$key" | sha256sum"#;

/// How long [`COPY_SH`] may take in the container, which ends it before the
/// host stops waiting, so nothing of it stays there.
const COPY_LIMIT: Duration = Duration::from_secs(10);

/// Whether every copy of `factory`'s key in the workshop's container is the key
/// of `sum`: the workshop's, and the one of the factory's sessions where
/// `users`, those of the container, have theirs. None where one does not say.
/// Each is asked as the user whose file it is, who reaches no more by it.
fn chat_has<R: Runner>(r: &R, users: &[String], factory: &str, sum: &str) -> Option<bool> {
    let (name, mill) = (settings::mcp_key_env(factory), Mill::of(factory));
    let copies = [
        (USER.to_owned(), SECRETS.to_owned()),
        (mill.user(), mill.keys()),
    ];
    let has = |(user, folder): &(String, String)| {
        let at = format!("{folder}/{name}");
        let run = machine::as_user(user, "/", &[], &["sh", "-c", COPY_SH, "sh", &at]).ok()?;
        let ran = r
            .machines()
            .exec(&Target::Service(ON), &run.limited(COPY_LIMIT));
        let ran = ran.ok()?;
        match ran.ended {
            Ended::Exit(NOT_THERE) => Some(false),
            _ => Some(said_sum(&ran)? == sum),
        }
    };
    let there = copies.iter().filter(|(user, _)| users.contains(user));
    let has: Vec<Option<bool>> = there.map(has).collect();
    match has.contains(&Some(false)) {
        true => Some(false),
        false => has.into_iter().collect::<Option<Vec<_>>>().map(|_| true),
    }
}

/// The factories of `mills`, whose users the container has, with a copy of their
/// key in it that is gone or is not the one in `secrets`. A copy that does not
/// tell is none of them.
pub(crate) fn copies_off<R: Runner>(r: &R, mills: &[Mill], secrets: &str) -> Vec<String> {
    let mut users: Vec<String> = mills.iter().map(Mill::user).collect();
    users.push(USER.to_owned());
    let off = |factory: &&String| {
        let key = key_of(factory, secrets);
        key.is_some_and(|key| chat_has(r, &users, factory, &sum(&key)) == Some(false))
    };
    let of = mills.iter().map(|mill| &mill.factory);
    of.filter(off).cloned().collect()
}

/// The users of the workshop's container, None where there is no container, or
/// why they are not known.
fn chat_users<R: Runner>(r: &R) -> Result<Option<Vec<String>>, String> {
    match r.machines().state(&Target::Service(ON)) {
        Ok(Presence::Missing) => Ok(None),
        Ok(Presence::Stopped) => Err("the workshop's container does not run".to_owned()),
        Ok(Presence::Running) => match workshop::users(r)? {
            users if users.iter().any(|u| u == USER) => Ok(Some(users)),
            _ => Err("the workshop's container does not say which users it has".to_owned()),
        },
        Err(e) => Err(e.to_string()),
    }
}

fn key_of(factory: &str, secrets: &str) -> Option<String> {
    settings::envfile::value_of(secrets, &settings::mcp_key_env(factory))
}

/// Keeps which keys in `secrets` are to be renewed: `create` calls it on a host
/// whose sessions had one user until then. `held` are the names of the keys that
/// the container had by then. One alone was shared with nobody, and then nothing
/// is kept; nor for a factory that came to the chat since.
///
/// Each other gets its line whether `factories`, those of the chat now, have it or
/// not: one that is out may come back with the key it had. A line of an earlier
/// run gives way to the key of now, which the sessions of a release before had
/// again. It stays where nothing tells of its factory now, by `held` or by a key.
/// No line is taken away once its key is renewed: [`chat_keys_left`] goes by the
/// chat's factories and by what each has.
pub(crate) fn keep(
    l: &Layout,
    factories: &[String],
    held: &BTreeSet<String>,
    secrets: &str,
) -> Result<(), String> {
    if held.len() < 2 {
        return Ok(());
    }
    let at = file(l);
    let earlier = match std::fs::read_to_string(&at) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|e| format!("{}: {e}", at.display()))?,
    };
    let earlier: Vec<(&str, &str)> = earlier.lines().filter_map(|l| l.split_once(' ')).collect();
    let shared = |f: &&String| held.contains(&settings::mcp_key_env(f));
    let mut of: Vec<String> = factories.iter().filter(shared).cloned().collect();
    let others = held.iter().filter_map(|name| Mill::of_key(name));
    let others = others.map(|mill| mill.factory);
    for factory in others.chain(earlier.iter().map(|(f, _)| (*f).to_owned())) {
        if !of.contains(&factory) {
            of.push(factory);
        }
    }
    let line = |f: &String| {
        let was = || earlier.iter().find(|(of, _)| of == f);
        let now = key_of(f, secrets).filter(|_| shared(&f)).map(|k| sum(&k));
        let sum = now.or_else(|| was().map(|(_, sum)| (*sum).to_owned()))?;
        Some(format!("{f} {sum}\n"))
    };
    let text: String = of.iter().filter_map(line).collect();
    let new = at.with_extension("new");
    let write = || {
        std::fs::create_dir_all(l.root.join("var/lib"))?;
        match std::fs::remove_file(&new) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut options = std::fs::OpenOptions::new();
        let mut to = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        to.write_all(text.as_bytes())?;
        to.sync_all()?;
        std::fs::rename(&new, &at)
    };
    write().map_err(|e: std::io::Error| format!("{}: {e}", at.display()))
}

/// A line for each factory of the chat whose key is still to be renewed, or
/// was and is not installed yet, or whose key its chat does not have, with what
/// to do. `secrets` has the text of industry's, all of it and that of the
/// layers `workshop create` gives the chat its keys from, or why it does not
/// read, which is said where a key was kept. What the workshop's container does
/// not tell goes to `say`, and so does what the machine of a factory in no
/// record does not.
pub fn chat_keys_left<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    secrets: Result<(&str, &str), &str>,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    let kept = match std::fs::read_to_string(file(l)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return vec![format!("{}: {e}", file(l).display())],
    };
    let (secrets, given) = match secrets {
        Ok(texts) => texts,
        Err(_) if kept.is_empty() => return Vec::new(),
        Err(why) => {
            return vec![format!(
                "which factories of the chat still have the MCP key from before their sessions \
                 had a user each is not known: {why}"
            )];
        }
    };
    let shown = s.workshop.as_ref().map_or(&[][..], |w| &w.factories);
    if shown.is_empty() {
        return Vec::new();
    }
    let users = chat_users(r);
    let in_chat = |factory: &str| match (&users, key_of(factory, given)) {
        (Err(why), _) => Err(why.clone()),
        (Ok(Some(users)), Some(key)) => chat_has(r, users, factory, &sum(&key))
            .ok_or_else(|| "the workshop's container does not say which key it has".to_owned()),
        // No container, or no key that a create would give it.
        _ => Ok(true),
    };
    let left = |factory: &String| {
        let was = kept.lines().find_map(|line| {
            let (name, sum) = line.split_once(' ')?;
            (name == factory).then_some(sum)
        });
        let then = format!(
            "sudo industry factory upgrade {factory}, and after the last one sudo industry workshop create"
        );
        let now = sum(&key_of(factory, secrets)?);
        if was == Some(now.as_str()) {
            return Some(format!(
                "factory {factory}: its MCP key is from before each factory's sessions had a user \
                 of their own: sudo industry secrets renew {factory}, then {then}"
            ));
        }
        let chat = in_chat(factory);
        let mut unknown = |why: &str| {
            say(&format!(
                "whether the chat of {factory} has its factory's MCP key is not known: {why}"
            ));
            None
        };
        // Without a record the chat's copy alone tells that the key was changed.
        match &chat {
            Ok(true) if was.is_none() => return None,
            Err(why) if was.is_none() => return unknown(why),
            _ => {}
        }
        match install_read(r, factory) {
            Ok(Some(Install::Begun(_))) => Some(format!(
                "factory {factory}: its new MCP key is not installed yet, and the old one goes on \
                 working: {then}"
            )),
            Ok(_) => {
                let settings::Backend::Incus { user, .. } = &s.backend;
                let not = match has(r, user, factory, &now) {
                    Some(true) => {
                        return match chat {
                            Ok(true) => None,
                            Ok(false) => Some(format!(
                                "factory {factory}: its new MCP key is installed, and its chat \
                                 does not have it, so the chat does not read the factory's \
                                 records: sudo industry workshop create"
                            )),
                            Err(why) => unknown(&why),
                        };
                    }
                    Some(false) => "the factory does not have it",
                    None if was.is_none() => {
                        return unknown("the factory does not say which key it has");
                    }
                    None => "whether the factory has it is not known",
                };
                // An upgrade to the tag it runs would find nothing to do.
                Some(format!(
                    "factory {factory}: its new MCP key is set on the host, and {not}: sudo \
                     industry factory drain {factory}, sudo industry factory create {factory} and \
                     sudo industry factory undrain {factory} give it that key; after the last \
                     factory, sudo industry workshop create"
                ))
            }
            Err(e) if was.is_none() => unknown(&e),
            Err(e) => Some(format!("factory {factory}: {e}")),
        }
    };
    shown.iter().filter_map(left).collect()
}
