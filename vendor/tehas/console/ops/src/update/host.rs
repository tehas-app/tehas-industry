//! Four things install.sh asks of the console about the host it installs on.
//!
//!   console update keeps <home> <work dir>
//!   console update units
//!   console update featured <root>
//!   console update login <root> <login command> <marker>
//!
//! `keeps` moves each planning session's kept directory, an older tehas's
//! `<home>/state/plan-<n>.json.keep`, to beside the workspaces, where the
//! planning turn now keeps it: `<work dir>-plan-<n>.keep`. Only under the
//! issue's lock, `state/plan-<n>.json.lock`, and never over a path that is
//! there. A lock held by a running turn leaves the directory where it is, on a
//! `later:` line. Exit 0, 1 a directory could not be moved (the ones before it
//! were), 64 usage.
//!
//! `units` prints, on one line, the units a first install enables: the dispatch
//! timer and path, and each optional unit whose setting is on. A service its
//! timer starts is left to the timer. It reads the settings from its
//! environment. Exit 0, 64 usage.
//!
//! `featured` prints what the features that are on install besides the rest
//! (core/src/features.rs) from the tree at `<root>`, one per line: `program
//! <name>` for a program of the workspace, `file <path>` for a file a release
//! carries beside one, its path under the tree and under the home alike
//! (the adapter's component, its route table and its operations go
//! together), `unit <name>` for a unit of host/systemd, and
//! `refused <feature> <reason>` for a feature that is on and that the tree
//! cannot install: the adapter, whose component and route table only a
//! release carries. A release that lacks one of them is refused whole, on
//! `refused tree <reason>` (src/update/way.rs). Beside the trio it names the release's kit, held here to
//! the entry of the pinned component before install.sh writes a thing:
//! `kitdir <path>` for the folder the install must hold swept to the release
//! (its files, when the entry names a kit, follow as `kitfile <path>` for
//! kit.json and `kitprogram <path>` for each program of the kit, the modes
//! the install's own table names), and `refused kit <reason>` for a folder
//! that is not the one the entry names. It reads the settings from its
//! environment. Exit 0, 64 usage.
//!
//! `login` compares the command root installed for the other accounts,
//! `<login command>` (/usr/local/bin/tehas), with `<root>/host/login/tehas`.
//! Only where `bootstrap.sh dev` left its marker, `<marker>`
//! (/etc/tehas/manager), which names the tehas user. When the two differ it
//! prints the command that installs the checkout's copy, else nothing. The
//! command names a copy of the platform root owns, never `<root>`: the tehas
//! user can write `<root>`, and root would run what it holds. Exit 0,
//! 1 a file of the checkout is missing, 64 usage.

use super::{fault, say, tell, way};
use std::env;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use tehas_core::features;
use tehas_core::home::Home;
use tehas_core::settings::rules::switch;

pub fn keeps_verb(given: &[String]) -> u8 {
    let [home, work] = given else {
        tell("console update keeps: usage: <home> <work dir>");
        return 64;
    };
    let mut lines = Vec::new();
    let rc = keeps(Path::new(home), work, &mut lines);
    for line in lines {
        match line {
            Line::Out(text) => say(&text),
            Line::Err(text) => tell(&text),
        }
    }
    rc
}

#[derive(Debug, PartialEq)]
enum Line {
    Out(String),
    Err(String),
}

/// The issue numbers of the kept directories under `state`, in order. A
/// symbolic link is not one.
fn kept(state: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(state) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let n = name.strip_prefix("plan-")?.strip_suffix(".json.keep")?;
            let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| n.to_string())
        })
        .collect();
    found.sort();
    found
}

fn keeps(home: &Path, work: &str, lines: &mut Vec<Line>) -> u8 {
    let state = Home::new(home).state_dir();
    for n in kept(&state) {
        let keep = state.join(format!("plan-{n}.json.keep"));
        let to = PathBuf::from(format!("{work}-plan-{n}.keep"));
        let lock = state.join(format!("plan-{n}.json.lock"));
        // Held to the end of the move, so no turn starts on the issue meanwhile.
        let held = match lock.exists() {
            true => match File::open(&lock) {
                Ok(f) if f.try_lock().is_ok() => Some(f),
                _ => {
                    lines.push(Line::Out(format!(
                        "later: ./install.sh again when the planning turn of #{n} has ended   ({} stays where it is)",
                        keep.display()
                    )));
                    continue;
                }
            },
            false => None,
        };
        if to.symlink_metadata().is_ok() {
            lines.push(Line::Err(format!(
                "note: {} stays where it is: {} is there already",
                keep.display(),
                to.display()
            )));
            continue;
        }
        if move_dir(&keep, &to).is_err() {
            lines.push(Line::Err(format!(
                "tehas: could not move {} to {}",
                keep.display(),
                to.display()
            )));
            return 1;
        }
        drop(held);
        lines.push(Line::Out(format!(
            "moved: {} to {}",
            keep.display(),
            to.display()
        )));
    }
    0
}

/// A rename, or mv where the two are on different file systems.
fn move_dir(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            let ran = Command::new("mv")
                .arg("-T")
                .arg("--")
                .arg(from)
                .arg(to)
                .status()?;
            match ran.success() {
                true => Ok(()),
                false => Err(io::Error::other("mv failed")),
            }
        }
        other => other,
    }
}

pub fn units_verb(given: &[String]) -> u8 {
    if !given.is_empty() {
        tell("console update units: usage: (no arguments)");
        return 64;
    }
    say(&first_units(|name| env::var(name).ok()).join(" "));
    0
}

pub fn featured_verb(given: &[String]) -> u8 {
    let [root] = given else {
        tell("console update featured: usage: <root>");
        return 64;
    };
    for line in featured(Path::new(root), &|name| env::var(name).unwrap_or_default()) {
        say(&line);
    }
    0
}

fn featured(root: &Path, get: &dyn Fn(&str) -> String) -> Vec<String> {
    let (mut programs, units) = features::installs_in(get);
    let at = |p: &str| Path::new("libexec").join(p);
    // Only a release carries what the adapter host reads beside its program:
    // a checkout builds none, and an install that cannot give all of it gives
    // none of the adapter. A release that lacks any of it is no release of
    // ours, and install.sh stops on it.
    let on = programs.contains(&"tehas-adapter");
    let release = way::is_release(root);
    let refusal = match (on, release) {
        (false, _) => None,
        (true, true) => way::lacks(root).map(|why| format!("refused tree {why}{}", way::CURE)),
        (true, false) => {
            features::adapter_left_out(root).map(|why| format!("refused adapter {why}"))
        }
    };
    if refusal.is_some() {
        programs.retain(|p| *p != "tehas-adapter");
    }
    // The adapter host reads its component, and its table and operations
    // beside it.
    let files = (on && refusal.is_none()).then(|| {
        [
            features::ADAPTER_COMPONENT,
            features::ADAPTER_ROUTES,
            features::ADAPTER_OPERATIONS,
        ]
        .into_iter()
        .map(|p| format!("file {}", at(p).display()))
    });
    // The kit of the release goes with the trio, under the same gate: the
    // entry of the pinned component owns it, and the folder is held to the
    // entry here, before install.sh writes a thing.
    let (kit_lines, kit_refusal) = if on && refusal.is_none() {
        kit_check(root)
    } else {
        (Vec::new(), None)
    };
    let programs = programs.iter().map(|p| format!("program {p}"));
    programs
        .chain(files.into_iter().flatten())
        .chain(kit_lines)
        .chain(units.into_iter().map(|u| format!("unit {u}")))
        .chain(refusal)
        .chain(kit_refusal.map(|why| {
            let cure = if release { way::CURE } else { "" };
            format!("refused kit {why}{cure}")
        }))
        .collect()
}

/// The kit lines of a release, and the reason it was refused. When the
/// vetted entry of the pinned component names a kit, the tree must carry the
/// folder and hold to the entry: kit.json is the hash the entry names, every
/// program is the hash kit.json names, and the folder holds nothing else and
/// follows no link. When the entry names none, the tree must carry no
/// folder. Nothing here copies: install.sh stops on a refusal, and the lines
/// it gets on a pass name the folder to sweep and the files of the table
/// beside the trio.
fn kit_check(root: &Path) -> (Vec<String>, Option<String>) {
    let refused = |why: String| (Vec::new(), Some(why));
    let is_link = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    let Ok(pin) = fs::read_to_string(root.join(features::ADAPTER_PIN_FILE)) else {
        return refused(format!(
            "{} is missing from this release",
            features::ADAPTER_PIN_FILE
        ));
    };
    let Ok(defaults) = fs::read_to_string(root.join(features::PLUGINS_DEFAULT)) else {
        return refused(format!(
            "{} is missing from this release",
            features::PLUGINS_DEFAULT
        ));
    };
    let named = match crate::sandbox::entry_kit(&defaults, &pin) {
        Ok(named) => named,
        Err(why) => return refused(why),
    };
    let dir = root.join(features::ADAPTER_KIT);
    let Some((hash, _)) = named else {
        return match dir.symlink_metadata().is_ok() {
            true => refused("the release names no kit and the folder holds one".to_string()),
            // The folder is still named, for the sweep alone: a host going
            // back to a release without a kit must end without what an
            // earlier release left under it.
            false => (vec![format!("kitdir {}", features::ADAPTER_KIT)], None),
        };
    };
    if is_link(&dir) {
        return refused("the kit folder is a symbolic link".to_string());
    }
    if !dir.is_dir() {
        return refused("the release names a kit and the folder holds none".to_string());
    }
    let json = dir.join("kit.json");
    if is_link(&json) {
        return refused("the kit holds a symbolic link: kit.json".to_string());
    }
    let Ok(bytes) = fs::read(&json) else {
        return refused("the kit folder holds no kit.json".to_string());
    };
    if tehas_core::sum::sha256_hex(&bytes) != hash {
        return refused("kit.json is not the hash the entry names".to_string());
    }
    let kit = match tehas_core::plugin::kit::Kit::parse(&bytes) {
        Ok(kit) => kit,
        Err(why) => return refused(why),
    };
    // The folder holds nothing else: kit.json, and the bin with exactly the
    // programs the kit names. Nothing is followed on the way.
    let mut want: Vec<String> = kit
        .programs
        .iter()
        .map(|p| format!("bin/{}", p.name))
        .collect();
    want.push("kit.json".to_string());
    let mut have = Vec::new();
    let mut walk = vec![(dir.clone(), String::new())];
    while let Some((here, rel)) = walk.pop() {
        let Ok(entries) = fs::read_dir(&here) else {
            return refused(format!(
                "the kit folder cannot be read below {rel}, which holds nothing of ours"
            ));
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let at = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{}", name)
            };
            let path = e.path();
            if is_link(&path) {
                return refused(format!("the kit holds a symbolic link: {at}"));
            }
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk.push((path, at));
            } else if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                have.push(at);
            } else {
                return refused(format!(
                    "the kit holds {at}, which is no file and no directory"
                ));
            }
        }
    }
    for at in &have {
        if !want.contains(at) {
            return refused(format!(
                "the kit folder holds {at}, which the kit does not name"
            ));
        }
    }
    for p in &kit.programs {
        let at = dir.join("bin").join(&p.name);
        let Ok(bytes) = fs::read(&at) else {
            return refused(format!(
                "the kit names program {} and its folder holds no bin/{}",
                p.name, p.name
            ));
        };
        if tehas_core::sum::sha256_hex(&bytes) != p.sha256 {
            return refused(format!(
                "program {} is not the hash its record names",
                p.name
            ));
        }
    }
    let lines = std::iter::once(format!("kitdir {}", features::ADAPTER_KIT))
        .chain(std::iter::once(format!(
            "kitfile {}/kit.json",
            features::ADAPTER_KIT
        )))
        .chain(
            kit.programs
                .iter()
                .map(|p| format!("kitprogram {}/bin/{}", features::ADAPTER_KIT, p.name)),
        )
        .collect();
    (lines, None)
}

/// The units a first install enables, from the settings `get` reads.
fn first_units(get: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    let mut units = vec!["tehas-dispatch.timer", "tehas-dispatch.path"];
    let on = |name: &str| get(name).and_then(|v| switch(&v)) == Some(true);
    if on("TEHAS_PREVIEWS") {
        units.extend(["tehas-preview.timer", "tehas-preview-sweep.timer"]);
    }
    let featured = features::installs_in(&|name| get(name).unwrap_or_default()).1;
    units.extend(
        featured
            .iter()
            .copied()
            .filter(|u| !features::timed(u, &featured) && !features::template(u)),
    );
    units
}

pub fn login_verb(given: &[String]) -> u8 {
    let [root, bin, marker] = given else {
        tell("console update login: usage: <root> <login command> <marker>");
        return 64;
    };
    match login_fix(Path::new(root), Path::new(bin), Path::new(marker)) {
        Ok(Some(fix)) => {
            say(&fix);
            0
        }
        Ok(None) => 0,
        Err(missing) => {
            fault(&format!(
                "{} is missing from this checkout",
                missing.display()
            ));
            1
        }
    }
}

/// What root does to bring the login command to this checkout's copy, or
/// nothing when it is that copy or this host never ran `bootstrap.sh dev`.
/// The error is a file of the checkout that is not there.
fn login_fix(root: &Path, bin: &Path, marker: &Path) -> Result<Option<String>, PathBuf> {
    let Ok(text) = fs::read(marker) else {
        return Ok(None);
    };
    // Said as a missing checkout: a missing source is not a difference this
    // host can fix.
    let ours = root.join("host/login/tehas");
    for need in [&ours, &root.join("bootstrap.sh")] {
        if !need.is_file() {
            return Err(need.to_path_buf());
        }
    }
    let first = text.split(|b| *b == b'\n').next().unwrap_or_default();
    let user = std::str::from_utf8(first).unwrap_or_default();
    let same = match (fs::read(&ours), fs::read(bin)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    Ok((!same).then(|| super::root::dev(root, user)))
}

#[cfg(test)]
mod tests {
    use super::super::testing::dir;
    use super::*;
    use std::collections::HashMap;
    use std::os::unix::fs::symlink;

    #[test]
    fn a_kept_directory_moves_beside_the_workspaces() {
        let d = dir("keeps-move");
        d.file("home/state/plan-8.json.keep/plan-sessions/one", "kept");
        d.file("home/state/plan-8.json.lock", "");
        let home = d.0.join("home");
        let work = format!("{}/home/work/widget", d.0.display());
        let mut lines = Vec::new();
        assert_eq!(keeps(&home, &work, &mut lines), 0);
        let to = format!("{work}-plan-8.keep");
        assert_eq!(
            fs::read_to_string(format!("{to}/plan-sessions/one")).unwrap(),
            "kept"
        );
        assert!(!Home::new(&home).plan_file(8, ".keep").exists());
        assert_eq!(
            lines,
            [Line::Out(format!(
                "moved: {}/state/plan-8.json.keep to {to}",
                home.display()
            ))]
        );
    }

    #[test]
    fn a_held_lock_or_a_path_that_is_there_leaves_it_where_it_is() {
        let d = dir("keeps-stay");
        d.file("home/state/plan-3.json.keep/a", "");
        d.file("home/state/plan-4.json.keep/a", "");
        let lock = d.file("home/state/plan-3.json.lock", "");
        d.file("home/work/w-plan-4.keep/b", "");
        let home = d.0.join("home");
        let work = format!("{}/home/work/w", d.0.display());
        let holder = File::open(&lock).unwrap();
        holder.lock().unwrap();
        let mut lines = Vec::new();
        assert_eq!(keeps(&home, &work, &mut lines), 0);
        let state = Home::new(&home).state_dir();
        assert_eq!(
            lines,
            [
                Line::Out(format!(
                    "later: ./install.sh again when the planning turn of #3 has ended   ({}/plan-3.json.keep stays where it is)",
                    state.display()
                )),
                Line::Err(format!(
                    "note: {}/plan-4.json.keep stays where it is: {work}-plan-4.keep is there already",
                    state.display()
                )),
            ]
        );
        assert!(state.join("plan-3.json.keep/a").exists());
        assert!(state.join("plan-4.json.keep/a").exists());
    }

    #[test]
    fn only_a_directory_named_for_an_issue_is_moved() {
        let d = dir("keeps-names");
        d.file("home/state/plan-x1.json.keep/a", "");
        d.file("home/state/plan-.json.keep/a", "");
        d.file("home/state/plan-5.json.keep", "a file");
        d.file("elsewhere/a", "");
        let state = d.0.join("home/state");
        symlink(d.0.join("elsewhere"), state.join("plan-6.json.keep")).unwrap();
        d.file("home/state/plan-10.json.keep/a", "");
        d.file("home/state/plan-9.json.keep/a", "");
        assert_eq!(kept(&state), ["10", "9"]);
        assert!(kept(&d.0.join("none")).is_empty());
    }

    #[test]
    fn a_move_that_fails_stops_with_1() {
        let d = dir("keeps-fail");
        d.file("home/state/plan-2.json.keep/a", "");
        // The workspace's parent is a file, so it cannot be made.
        d.file("home/work", "not a directory");
        let home = d.0.join("home");
        let work = format!("{}/home/work/w", d.0.display());
        let mut lines = Vec::new();
        assert_eq!(keeps(&home, &work, &mut lines), 1);
        assert!(matches!(&lines[..], [Line::Err(l)] if l.starts_with("tehas: could not move ")));
        assert!(Home::new(&home).plan_file(2, ".keep").join("a").exists());
    }

    fn units(set: &[(&str, &str)]) -> String {
        let set: HashMap<String, String> = set
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        first_units(|name| set.get(name).cloned()).join(" ")
    }

    #[test]
    fn a_first_install_enables_the_dispatcher_and_the_units_whose_setting_is_on() {
        assert_eq!(units(&[]), "tehas-dispatch.timer tehas-dispatch.path");
        assert_eq!(
            units(&[("TEHAS_DOMAIN", ""), ("TEHAS_PREVIEWS", "0")]),
            "tehas-dispatch.timer tehas-dispatch.path"
        );
        assert_eq!(
            units(&[
                ("TEHAS_DOMAIN", "example.org"),
                ("TEHAS_PREVIEWS", "on"),
                // Energy use left core in 2.0: its unit is never enabled.
                ("TEHAS_ENERGY", "on"),
            ],),
            "tehas-dispatch.timer tehas-dispatch.path \
             tehas-preview.timer tehas-preview-sweep.timer"
        );
        // The shell case's own values, with previews spelled "1": the old
        // energy setting still enables nothing.
        assert_eq!(
            units(&[
                ("TEHAS_DOMAIN", "widget.test"),
                ("TEHAS_PREVIEWS", "1"),
                ("TEHAS_ENERGY", "on"),
            ],),
            "tehas-dispatch.timer tehas-dispatch.path \
             tehas-preview.timer tehas-preview-sweep.timer"
        );
    }

    #[test]
    fn a_domain_enables_no_timer_of_its_own_and_the_previews_bring_theirs() {
        let base = "tehas-dispatch.timer tehas-dispatch.path";
        assert_eq!(units(&[("TEHAS_DOMAIN", "example.org")]), base);
        assert_eq!(
            units(&[("TEHAS_DOMAIN", "example.org"), ("TEHAS_PREVIEWS", "on")]),
            format!("{base} tehas-preview.timer tehas-preview-sweep.timer")
        );
    }

    #[test]
    fn a_first_install_enables_the_plugins_gate() {
        let base = "tehas-dispatch.timer tehas-dispatch.path";
        // The switch alone turns the feature on in a release.
        assert_eq!(
            units(&[("TEHAS_PLUGIN", "on")]),
            format!("{base} tehas-plugin-gate.service")
        );
        assert_eq!(units(&[("TEHAS_PLUGIN", "off")]), base);
    }

    fn get(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> String {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
                .unwrap_or_default()
        }
    }

    /// A tree as a release unpacks it: the adapter's component in libexec/,
    /// with its route table and its operations beside it, and the pin and the
    /// default entries the pack read beside the tree's other api files. The
    /// copied entry is told to name no kit by the one helper [`super::super::testing::kit_told`]:
    /// the shipped entry names a kit of its own since the fourteenth plugin
    /// alpha, and a law of the trio stands on an entry that names none,
    /// which the law says itself (tehas-app/tehas-factory#5586).
    fn release_tree(name: &str) -> super::super::testing::Dir {
        let d = dir(name);
        for p in [
            features::ADAPTER_COMPONENT,
            features::ADAPTER_ROUTES,
            features::ADAPTER_OPERATIONS,
        ] {
            d.file(Path::new("libexec").join(p), "x");
        }
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        d.file(
            "api/adapter/component.pin",
            &fs::read_to_string(repo.join("api/adapter/component.pin")).unwrap(),
        );
        d.file(
            "api/plugins-default",
            &super::super::testing::kit_told(
                &fs::read_to_string(repo.join("api/plugins-default")).unwrap(),
                None,
            ),
        );
        d
    }

    const KIT_DIR: &str = "libexec/adapter/kit";
    const FORGE: &str = "#!/bin/sh\necho forge\n";

    /// The kit.json of a forge program, the hashes its bytes answer to.
    fn kit_json() -> String {
        format!(
            "{{\"kit\":1,\"programs\":[{{\"name\":\"forge\",\"path\":\"dist/kit/bin/forge\",\"sha256\":\"{}\"}}],\"env_prefixes\":[\"FORGE_\"]}}",
            tehas_core::sum::sha256_hex(FORGE.as_bytes())
        )
    }

    /// A release tree that carries a kit: its folder beside the trio, and the
    /// carried entry told to name that folder by the one helper
    /// [`super::super::testing::kit_told`], as a release whose pinned package
    /// carries a kit has them. With `named` false the entry names none while
    /// the folder stands: the ground of the other refusal, said by the law
    /// itself and not read from the shipped entry
    /// (tehas-app/tehas-factory#5586).
    fn kit_tree(name: &str, named: bool) -> super::super::testing::Dir {
        let d = release_tree(name);
        let json = kit_json();
        d.file(format!("{KIT_DIR}/kit.json"), &json);
        d.file(format!("{KIT_DIR}/bin/forge"), FORGE);
        if named {
            let hash = tehas_core::sum::sha256_hex(json.as_bytes());
            let path = d.0.join("api/plugins-default");
            let told = super::super::testing::kit_told(
                &fs::read_to_string(&path).unwrap(),
                Some((hash.as_str(), &["forge"])),
            );
            fs::write(&path, told).unwrap();
        }
        d
    }

    /// The lines a release of the trio installs, before anything of the kit.
    const TRIO: [&str; 4] = [
        "program tehas-adapter",
        "file libexec/adapter/adapter.wasm",
        "file libexec/adapter/dist/routes.json",
        "file libexec/adapter/dist/operations.json",
    ];

    #[test]
    fn the_entry_of_no_kit_names_no_folder_and_the_folder_of_an_entry_is_said() {
        // The entry of this tree names none and the tree carries none: the
        // trio, and the folder named for the sweep alone, so a host that
        // once had a kit ends without it.
        assert_eq!(
            featured(release_tree("kit-none").0.path(), &get(&[])),
            TRIO.into_iter()
                .chain(["kitdir libexec/adapter/kit"])
                .collect::<Vec<_>>()
        );
        // The entry names one: the folder's files join the install, the modes
        // the install's own table names and not the release's.
        let d = kit_tree("kit-named", true);
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            TRIO.into_iter()
                .chain([
                    "kitdir libexec/adapter/kit",
                    "kitfile libexec/adapter/kit/kit.json",
                    "kitprogram libexec/adapter/kit/bin/forge",
                ])
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_kit_the_folder_does_not_hold_to_the_entry_refuses_the_install() {
        let base: Vec<String> = TRIO.iter().map(|l| l.to_string()).collect();
        let refused = |why: &str| {
            let mut v = base.clone();
            v.push(format!("refused kit {why}"));
            v
        };
        // The folder missing, empty, and a kit.json of another hash.
        let d = kit_tree("kit-missing", true);
        fs::remove_dir_all(d.0.join(KIT_DIR)).unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the release names a kit and the folder holds none")
        );
        let d = kit_tree("kit-empty", true);
        fs::remove_dir_all(d.0.join(KIT_DIR)).unwrap();
        fs::create_dir_all(d.0.join(KIT_DIR)).unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the kit folder holds no kit.json")
        );
        let d = kit_tree("kit-tampered", true);
        fs::write(
            d.0.join(KIT_DIR).join("kit.json"),
            format!("{} ", kit_json()),
        )
        .unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("kit.json is not the hash the entry names")
        );
        // A program that is not the hash its record names.
        let d = kit_tree("kit-program", true);
        fs::write(
            d.0.join(KIT_DIR).join("bin/forge"),
            "#!/bin/sh\necho other\n",
        )
        .unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("program forge is not the hash its record names")
        );
        // And the folder holds nothing else.
        let d = kit_tree("kit-extra", true);
        d.file(format!("{KIT_DIR}/extra.txt"), "x");
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the kit folder holds extra.txt, which the kit does not name")
        );
        let d = kit_tree("kit-extra-bin", true);
        d.file(format!("{KIT_DIR}/bin/other"), FORGE);
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the kit folder holds bin/other, which the kit does not name")
        );
        // Nothing is followed when it is a link, the folder itself included.
        let d = kit_tree("kit-link", true);
        fs::remove_dir_all(d.0.join(KIT_DIR)).unwrap();
        d.file("elsewhere/kit.json", "{}");
        std::os::unix::fs::symlink(d.0.join("elsewhere"), d.0.join(KIT_DIR)).unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the kit folder is a symbolic link")
        );
        let d = kit_tree("kit-program-link", true);
        fs::remove_file(d.0.join(KIT_DIR).join("bin/forge")).unwrap();
        d.file("outside/forge", FORGE);
        std::os::unix::fs::symlink(
            d.0.join("outside/forge"),
            d.0.join(KIT_DIR).join("bin/forge"),
        )
        .unwrap();
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the kit holds a symbolic link: bin/forge")
        );
        // The entry of no kit with a folder standing is the other refusal.
        let d = kit_tree("kit-un-named", false);
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            refused("the release names no kit and the folder holds one")
        );
        // A release that cannot answer for its kit at all is refused too.
        let d = kit_tree("kit-no-pin", true);
        fs::remove_file(d.0.join("api/adapter/component.pin")).unwrap();
        let lines = featured(d.0.path(), &get(&[]));
        assert_eq!(&lines[..TRIO.len()], base.as_slice());
        assert!(
            lines
                .last()
                .unwrap()
                .starts_with("refused kit api/adapter/component.pin"),
            "{lines:?}"
        );
    }

    #[test]
    fn a_kit_refusal_leaves_no_kit_line_and_installs_nothing_of_the_kit() {
        // The refusal is the only kit line: install.sh stops the run on it,
        // so the folder must not reach the table half held.
        let d = kit_tree("kit-refused-quiet", true);
        fs::remove_dir_all(d.0.join(KIT_DIR)).unwrap();
        let lines = featured(d.0.path(), &get(&[]));
        assert!(
            !lines.iter().any(|l| l.contains("kit/kit.json")),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|l| l.contains("kit/bin")), "{lines:?}");
    }

    fn refused() -> String {
        format!("refused adapter {}", features::ADAPTER_LEFT_OUT)
    }

    fn table_refused() -> String {
        format!("refused adapter {}", features::ADAPTER_TABLE_LEFT_OUT)
    }

    #[test]
    fn featured_names_the_programs_and_units_of_the_features_that_are_on() {
        let tree = release_tree("featured-release");
        let root = tree.0.path();
        let adapter = [
            "program tehas-adapter",
            "file libexec/adapter/adapter.wasm",
            "file libexec/adapter/dist/routes.json",
            "file libexec/adapter/dist/operations.json",
            "kitdir libexec/adapter/kit",
        ];
        // The adapter is on with its selector unset: its host is installed
        // and its component beside it.
        assert_eq!(featured(root, &get(&[])), adapter);
        // Outsource was dropped in 2.0: its switch installs nothing.
        assert_eq!(
            featured(
                root,
                &get(&[
                    ("TEHAS_OUTSOURCE", "on"),
                    ("TEHAS_TEST_FEATURES", "outsource")
                ])
            ),
            adapter
        );
        // The switch alone turns plugins on in a release: the gate's
        // program and unit join what is installed.
        assert_eq!(
            featured(root, &get(&[("TEHAS_PLUGIN", "on")])),
            [
                "program tehas-plugin-gate",
                "program tehas-adapter",
                "file libexec/adapter/adapter.wasm",
                "file libexec/adapter/dist/routes.json",
                "file libexec/adapter/dist/operations.json",
                "kitdir libexec/adapter/kit",
                "unit tehas-plugin-gate.service"
            ]
        );
        // The adapter's selector given a value turns it off: nothing for it.
        assert!(featured(root, &get(&[("TEHAS_ADAPTER", "on")])).is_empty());
        // On, the gate's program and unit are installed.
        assert_eq!(
            featured(
                root,
                &get(&[("TEHAS_PLUGIN", "on"), ("TEHAS_TEST_FEATURES", "plugins")])
            ),
            [
                "program tehas-plugin-gate",
                "program tehas-adapter",
                "file libexec/adapter/adapter.wasm",
                "file libexec/adapter/dist/routes.json",
                "file libexec/adapter/dist/operations.json",
                "kitdir libexec/adapter/kit",
                "unit tehas-plugin-gate.service"
            ]
        );
    }

    #[test]
    fn a_checkout_leaves_the_adapter_out_with_its_reason_and_installs_the_rest() {
        let tree = dir("featured-checkout");
        tree.file("libexec/console", "");
        let root = tree.0.path();
        for set in [&[][..], &[("TEHAS_ADAPTER", "")][..]] {
            let pairs: &'static [(&'static str, &'static str)] = set;
            assert_eq!(featured(root, &get(pairs)), [refused()], "{set:?}");
        }
        assert_eq!(
            featured(
                root,
                &get(&[("TEHAS_PLUGIN", "on"), ("TEHAS_TEST_FEATURES", "plugins")])
            ),
            [
                "program tehas-plugin-gate".to_string(),
                "unit tehas-plugin-gate.service".to_string(),
                refused()
            ]
        );
    }

    #[test]
    fn a_release_tree_installs_the_adapter_and_its_component() {
        let tree = release_tree("featured-release-empty");
        for set in [&[][..], &[("TEHAS_ADAPTER", "")][..]] {
            let pairs: &'static [(&'static str, &'static str)] = set;
            assert_eq!(
                featured(tree.0.path(), &get(pairs)),
                [
                    "program tehas-adapter",
                    "file libexec/adapter/adapter.wasm",
                    "file libexec/adapter/dist/routes.json",
                    "file libexec/adapter/dist/operations.json",
                    "kitdir libexec/adapter/kit"
                ],
                "{set:?}"
            );
        }
    }

    #[test]
    fn a_tree_with_the_component_and_no_table_installs_no_part_of_the_adapter() {
        // The shape a release before #5102 carried: a host given the
        // component alone has no wire and refuses every request as off its
        // routes, so an install that cannot give all three gives none.
        for leave_out in [features::ADAPTER_ROUTES, features::ADAPTER_OPERATIONS] {
            let tree = release_tree("featured-no-table");
            fs::remove_file(tree.0.join("libexec").join(leave_out)).unwrap();
            assert_eq!(
                featured(tree.0.path(), &get(&[])),
                [table_refused()],
                "{leave_out}"
            );
        }
        // The component itself missing says so, whatever else stands there.
        let tree = release_tree("featured-no-component");
        fs::remove_file(tree.0.join("libexec").join(features::ADAPTER_COMPONENT)).unwrap();
        assert_eq!(featured(tree.0.path(), &get(&[])), [refused()]);
    }

    /// [`release_tree`] with the mark of a release, its pin and its entry told
    /// the sums of the files it carries.
    fn whole_release(name: &str) -> super::super::testing::Dir {
        let d = release_tree(name);
        d.file("VERSION", "v2.2.0\n");
        let sum = tehas_core::sum::sha256_hex(b"x");
        let read = |file: &str| fs::read_to_string(d.0.join(file)).unwrap();
        let pin = read(features::ADAPTER_PIN_FILE);
        let component = features::AdapterPin::parse(&pin).unwrap().component;
        let entries = read(features::PLUGINS_DEFAULT);
        let held: serde_json::Value = serde_json::from_str(&entries).unwrap();
        let routes = held["entries"][0]["entry"]["routes_sha256"].as_str();
        d.file(features::ADAPTER_PIN_FILE, &pin.replace(&component, &sum));
        d.file(
            features::PLUGINS_DEFAULT,
            &entries
                .replace(&component, &sum)
                .replace(routes.unwrap(), &sum),
        );
        d
    }

    #[test]
    fn a_release_that_lacks_a_part_of_its_adapter_is_refused_with_the_part_and_the_cure() {
        let whole = whole_release("whole");
        assert_eq!(
            featured(whole.0.path(), &get(&[])),
            TRIO.into_iter()
                .chain(["kitdir libexec/adapter/kit"])
                .collect::<Vec<_>>()
        );
        let refused = |d: &super::super::testing::Dir, why: &str| {
            assert_eq!(
                featured(d.0.path(), &get(&[])),
                [format!("refused tree {why}{}", way::CURE)]
            );
        };
        for (file, what) in [
            (features::ADAPTER_COMPONENT, "adapter component"),
            (features::ADAPTER_ROUTES, "adapter route table"),
            (features::ADAPTER_OPERATIONS, "table of adapter operations"),
        ] {
            let d = whole_release("lacks");
            fs::remove_file(d.0.join("libexec").join(file)).unwrap();
            refused(
                &d,
                &format!("this release carries no {what}, libexec/{file}"),
            );
        }
        // Another component or table than the pinned one is no part of it.
        let d = whole_release("other-component");
        d.file(Path::new("libexec").join(features::ADAPTER_COMPONENT), "y");
        refused(
            &d,
            "the component's sha256 is not the one this release pins",
        );
        let d = whole_release("other-table");
        d.file(Path::new("libexec").join(features::ADAPTER_ROUTES), "y");
        refused(
            &d,
            "libexec/adapter/dist/routes.json is not the route table this release's entry names",
        );
        // The kit keeps its own word, and gets the cure too.
        let d = whole_release("no-kit");
        let entries = fs::read_to_string(d.0.join(features::PLUGINS_DEFAULT)).unwrap();
        let hash = "a".repeat(64);
        d.file(
            features::PLUGINS_DEFAULT,
            &super::super::testing::kit_told(&entries, Some((hash.as_str(), &["forge"]))),
        );
        assert_eq!(
            featured(d.0.path(), &get(&[])).last().unwrap(),
            &format!(
                "refused kit the release names a kit and the folder holds none{}",
                way::CURE
            )
        );
        // A checkout has its source beside it and goes on without the adapter,
        // whatever else lies in it.
        let d = dir("checkout-version");
        d.file("VERSION", "v2.2.0\n");
        d.file("console/Cargo.toml", "");
        assert_eq!(
            featured(d.0.path(), &get(&[])),
            [format!("refused adapter {}", features::ADAPTER_LEFT_OUT)]
        );
    }

    #[test]
    fn featured_takes_the_root_and_nothing_else() {
        assert_eq!(featured_verb(&[]), 64);
        assert_eq!(featured_verb(&["a".to_string(), "b".to_string()]), 64);
    }

    #[test]
    fn an_install_switches_no_building_feature_on_whatever_its_settings_say() {
        use tehas_core::features::{Stage, FEATURES};
        let tree = dir("featured-building");
        for value in ["on", "1"] {
            let get = |name: &str| {
                let building = FEATURES.iter().filter(|f| f.stage == Stage::Building);
                let mut names = building
                    .flat_map(|f| std::iter::once(f.setting).chain(f.settings.iter().copied()));
                if names.any(|n| n == name) {
                    value.to_string()
                } else {
                    String::new()
                }
            };
            // Only the adapter, shipped and on, is named: left out of a
            // checkout.
            let installed = featured(tree.0.path(), &get);
            assert_eq!(installed, [refused()], "{value}");
            let units = first_units(|name| Some(get(name)));
            assert_eq!(units, ["tehas-dispatch.timer", "tehas-dispatch.path"]);
        }
    }

    #[test]
    fn the_login_command_is_compared_only_where_bootstrap_dev_left_its_marker() {
        let d = dir("login");
        let root = d.0.join("root");
        d.file("root/host/login/tehas", "#!/bin/sh\nexec tehas\n");
        d.file("root/bootstrap.sh", "");
        let bin = d.0.join("bin/tehas");
        let marker = d.0.join("etc/tehas/manager");
        assert_eq!(login_fix(&root, &bin, &marker), Ok(None));
        d.file("etc/tehas/manager", "boss\n");
        let fix = crate::update::root::dev(&root, "boss");
        assert!(
            fix.ends_with(" && sudo /opt/tehas/bootstrap.sh dev boss"),
            "{fix}"
        );
        assert_eq!(login_fix(&root, &bin, &marker), Ok(Some(fix.clone())));
        d.file("bin/tehas", "#!/bin/sh\nexec tehas\n");
        assert_eq!(login_fix(&root, &bin, &marker), Ok(None));
        d.file("bin/tehas", "#!/bin/sh\nexec tehas\n# older\n");
        assert_eq!(login_fix(&root, &bin, &marker), Ok(Some(fix)));
    }

    #[test]
    fn a_name_of_another_shape_is_left_for_the_person() {
        let d = dir("login-name");
        let root = d.0.join("root");
        d.file("root/host/login/tehas", "x");
        d.file("root/bootstrap.sh", "");
        let bin = d.0.join("bin/tehas");
        let marker = d.0.join("manager");
        let fix = |user: &str| format!(" && sudo /opt/tehas/bootstrap.sh dev {user}");
        for (text, user) in [
            ("someone\nsecond line\n", "someone"),
            ("_svc-1", "_svc-1"),
            ("", "ACCOUNT_NAME"),
            ("Boss\n", "ACCOUNT_NAME"),
            ("boss; rm -rf /\n", "ACCOUNT_NAME"),
            ("1boss\n", "ACCOUNT_NAME"),
        ] {
            d.file("manager", text);
            let said = login_fix(&root, &bin, &marker).unwrap().unwrap();
            assert!(said.ends_with(&fix(user)), "{text:?}: {said}");
        }
    }

    #[test]
    fn a_missing_file_of_the_checkout_is_said_as_one() {
        let d = dir("login-missing");
        let root = d.0.join("root");
        let marker = d.file("manager", "boss\n");
        let bin = d.0.join("bin/tehas");
        assert_eq!(
            login_fix(&root, &bin, &marker),
            Err(root.join("host/login/tehas"))
        );
        d.file("root/host/login/tehas", "x");
        assert_eq!(
            login_fix(&root, &bin, &marker),
            Err(root.join("bootstrap.sh"))
        );
    }
}
