//! Whether systemd gives each service the secrets its unit file names.
//!
//! `systemctl show` prints no value for `LoadCredentialEncrypted`, so the
//! lines `LoadCredential=` and `LoadCredentialEncrypted=` of the unit file and
//! its drop-ins are read, in systemd's order of the files. Sections and
//! continued lines are not known here, nor the other ways to give a secret
//! (`SetCredentialEncrypted=`, `ImportCredential=`). No secret is read.

use std::collections::BTreeMap;
use std::path::Path;

use provision::create::Runner;
use provision::layout::{ENABLE, Layout, units};
use settings::Settings;

use super::archives::Unit;
use super::check::credentials;

const ASKED: &str = "--property=Id,FragmentPath,DropInPaths,NeedDaemonReload";
/// The drop-in that the generator of a container's image lays for every
/// service.
const OF_A_CONTAINER: &str = "zzz-lxc-service.conf";

/// The services industry has on this host whose unit files name a layer.
fn services(l: &Layout, s: &Settings) -> Vec<String> {
    let millwright = s.millwright.as_ref();
    let factories: Option<Vec<String>> = millwright.map(|m| m.factories.keys().cloned().collect());
    let mut out = Vec::new();
    for (name, text) in units(l, Path::new(""), factories.as_deref()) {
        if !name.ends_with(".service") || credentials(&text).is_empty() {
            continue;
        }
        match name.split_once('@') {
            None => out.push(name),
            Some((of, kind)) if s.archive.is_some() => {
                out.extend(s.factories.keys().map(|f| format!("{of}@{f}{kind}")));
            }
            Some(_) => {}
        }
    }
    out
}

/// The layers that the unit file, the first of `files`, names and that are
/// taken away after it, with the file that takes them. An empty line of
/// either name empties the one list that both fill.
fn taken<'a>(files: &'a [(&'a str, String)]) -> Option<(&'a str, Vec<&'a str>)> {
    let mut layers: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for (n, (path, text)) in files.iter().enumerate() {
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            if !["LoadCredential", "LoadCredentialEncrypted"].contains(&key.trim()) {
                continue;
            }
            let layer = value.trim().split(':').next().unwrap_or_default();
            match (layer.is_empty(), n) {
                (true, 0) => layers.clear(),
                (true, _) => layers.values_mut().for_each(|by| *by = Some(path)),
                (false, 0) => drop(layers.insert(layer, None)),
                (false, _) => {
                    layers.entry(layer).and_modify(|by| *by = None);
                }
            }
        }
    }
    let by = layers.values().find_map(|by| *by)?;
    layers.retain(|_, by| by.is_some());
    Some((by, layers.into_keys().collect()))
}

/// What a person reads of `service`, from which the drop-in `by` takes `layers`.
fn in_words(service: &str, by: &str, layers: &[&str]) -> String {
    let what = format!(
        "{service}: systemd gives it no secrets from {}, though its unit file names them. The drop-in {by} takes them away",
        layers.join(" and ")
    );
    if Path::new(by)
        .file_name()
        .is_some_and(|n| n == OF_A_CONTAINER)
    {
        return format!(
            "{what}: industry runs on a machine or a virtual machine, not in a container"
        );
    }
    // A service that a timer starts is not started by hand: that is a run.
    let then = if ENABLE.contains(&service) {
        format!(", then sudo systemctl daemon-reload and sudo systemctl restart {service}")
    } else {
        ", then sudo systemctl daemon-reload, and its next run has them".to_owned()
    };
    // What stands under /run is made anew, so a change there does not last.
    let made = if Path::new(by).starts_with("/run") {
        "find what makes that file, and there "
    } else {
        ""
    };
    let from = if made.is_empty() {
        " out of that file"
    } else {
        " out"
    };
    format!(
        "{what}: {made}take the lines LoadCredential= and LoadCredentialEncrypted= with nothing after the ={from}{then}"
    )
}

/// Each service that systemd starts without a layer its unit file names fails
/// the check. One that is not installed is left out, and what cannot be known
/// is said.
pub(crate) fn check<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let services = services(l, s);
    let names: Vec<&str> = services.iter().map(String::as_str).collect();
    let show = argv_owners::systemd_argv_units("show", &[ASKED], &names);
    let args: Vec<String> = show[1..].iter().map(|a| (*a).to_owned()).collect();
    let answer = match r.ask(show[0], &args) {
        Ok(o) if o.ok() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => String::new(),
    };
    let mut unheard = Vec::new();
    for name in names {
        let mut shown = answer.split("\n\n").map(|u| Unit(u.trim()));
        let Some(unit) = shown.find(|u| u.get("Id") == name) else {
            unheard.push(name);
            continue;
        };
        let file = unit.get("FragmentPath");
        if file.is_empty() {
            continue;
        }
        let paths = std::iter::once(file).chain(unit.get("DropInPaths").split_whitespace());
        let files: Result<Vec<_>, _> = paths
            .map(|p| std::fs::read_to_string(p).map(|text| (p, text)))
            .collect();
        match files.as_deref().map(taken) {
            Ok(Some((by, layers))) => failed.push(in_words(name, by, &layers)),
            Ok(None) if unit.get("NeedDaemonReload") != "yes" => {}
            _ => say(&format!(
                "whether systemd gives {name} its secrets is not known: a file of it changed since systemd read it, or cannot be read (systemctl cat {name}). Run sudo systemctl daemon-reload, then sudo industry doctor"
            )),
        }
    }
    if !unheard.is_empty() {
        let names = unheard.join(" ");
        say(&format!(
            "whether systemd gives industry's services their secrets is not known: it did not answer (systemctl show {names})"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file under /run is made anew: what makes it is to be mended. The
    /// container's own is told by its name, also there.
    #[test]
    fn a_drop_in_under_run_is_mended_where_it_is_made() {
        let said = |by| in_words("industry-loop.service", by, &["industry.env"]);
        let line = said("/run/systemd/system/service.d/50-made.conf");
        let want = "50-made.conf takes them away: find what makes that file, and there take the \
                    lines LoadCredential= and LoadCredentialEncrypted= with nothing after the = \
                    out, then sudo systemctl daemon-reload and sudo systemctl restart \
                    industry-loop.service";
        assert!(line.ends_with(want), "{line}");
        let line = said("/etc/systemd/system/service.d/50-own.conf");
        assert!(!line.contains("find what makes"), "{line}");
        assert!(line.contains(" out of that file, then "), "{line}");
        let line = said("/run/systemd/system/service.d/zzz-lxc-service.conf");
        assert!(line.ends_with("not in a container"), "{line}");
    }
}
