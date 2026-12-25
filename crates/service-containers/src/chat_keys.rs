//! Which factories of the chat still have the MCP key from before each
//! factory's sessions had a user of their own, until each has another.
//!
//! What is kept is a sum of each such key, in a file of root's own on the
//! host: no session sees the host, and the key is not in it. A key that was
//! changed since is another's sum, whoever changed it. That the factory
//! itself goes by the new one is said only when the record of its install says
//! that it ended and the factory's own file holds that very key: the machine
//! gives the sum of what is there, never the key.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use provision::create::Runner;
use provision::layout::Layout;
use provision::{Install, MachineName, Machines as _, Target, install_read};
use sha2::{Digest as _, Sha256};

use crate::machine;
use crate::workshop::Mill;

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
    let said = String::from_utf8(ran.stdout).ok()?;
    let there = said.split_whitespace().next()?;
    (ran.ended.ok() && there.len() == 64).then_some(there == sum)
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
/// was and is not installed yet, with what to do. `secrets` is the text of
/// industry's, or why it does not read, which is said where a key was kept.
pub fn chat_keys_left<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    secrets: Result<&str, &str>,
) -> Vec<String> {
    let kept = match std::fs::read_to_string(file(l)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![format!("{}: {e}", file(l).display())],
    };
    let secrets = match secrets {
        Ok(text) => text,
        Err(_) if kept.is_empty() => return Vec::new(),
        Err(why) => {
            return vec![format!(
                "which factories of the chat still have the MCP key from before their sessions \
                 had a user each is not known: {why}"
            )];
        }
    };
    let shown = s.workshop.iter().flat_map(|w| &w.factories);
    let left = |factory: &String| {
        let was = kept.lines().find_map(|line| {
            let (name, sum) = line.split_once(' ')?;
            (name == factory).then_some(sum)
        })?;
        let then = format!(
            "sudo industry factory upgrade {factory}, and after the last one sudo industry workshop create"
        );
        let now = sum(&key_of(factory, secrets)?);
        if now == was {
            return Some(format!(
                "factory {factory}: its MCP key is from before each factory's sessions had a user \
                 of their own: sudo industry secrets renew {factory}, then {then}"
            ));
        }
        match install_read(r, factory) {
            Ok(Some(Install::Begun(_))) => Some(format!(
                "factory {factory}: its new MCP key is not installed yet, and the old one goes on \
                 working: {then}"
            )),
            Ok(_) => {
                let settings::Backend::Incus { user, .. } = &s.backend;
                let not = match has(r, user, factory, &now) {
                    Some(true) => return None,
                    Some(false) => "the factory does not have it",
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
            Err(e) => Some(format!("factory {factory}: {e}")),
        }
    };
    shown.filter_map(left).collect()
}
