//! `industry secrets`: each layer of industry's secrets is one credential,
//! encrypted with `systemd-creds` in the layout's credstore. A value only
//! ever travels on standard input. The `elevate` lines run a command as
//! another user with the layers it reads loaded.

use settings::envfile::sets;

use provision::create::Runner;
use provision::layout::{Layout, USER};
use std::path::Path;

/// The layer a factory's own secrets are in, or the shared one.
pub fn layer(factory: Option<&str>) -> String {
    format!("{}.env", factory.unwrap_or("industry"))
}

/// Refused unless `f` names a layer something reads: a factory's, under a
/// project name that is not one of industry's own, so no layer is written
/// that no factory reads or that holds another caller's key. Millwright's
/// and the concierge's layers are read over the shared one by their own
/// commands (`create::tokens`), so they stay.
fn project_layer(f: &str) -> Result<(), String> {
    if !settings::is_name(f) {
        return Err(format!("{f:?} is not a project name"));
    }
    if OWN_LAYERS.contains(&f) {
        return Ok(());
    }
    match settings::reserved_factory_name(f) {
        Some(why) => Err(format!("{f}: {why}")),
        None => Ok(()),
    }
}

/// The layers of industry's own that are not the shared one.
pub const OWN_LAYERS: [&str; 2] = [settings::MILLWRIGHT, settings::CONCIERGE];

/// Characters a value may have and stay unquoted.
fn plain(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_./:@+-".contains(&b))
}

/// `text` with `name` set to `value`: the line that sets it replaced, or one
/// added. Single-quoted when it needs quoting, the way tehas's shell reads
/// the factory's env. A value that cannot be quoted so is refused.
pub fn set_value(text: &str, name: &str, value: &str) -> Result<String, String> {
    if sets(&format!("{name}=")) != Some(name) {
        return Err(format!("{name:?} is not a variable name"));
    }
    if value.is_empty() {
        return Err(format!("{name}: an empty value"));
    }
    if value.contains(['\n', '\r', '\'']) {
        return Err(format!(
            "{name}: a value with a newline or a single quote cannot be stored"
        ));
    }
    let line = if plain(value) {
        format!("{name}={value}")
    } else {
        format!("{name}='{value}'")
    };
    let mut out = String::new();
    let mut done = false;
    for l in text.lines() {
        if sets(l) == Some(name) {
            if !done {
                out.push_str(&line);
                out.push('\n');
                done = true;
            }
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

/// `text` without the line that sets `name`, and every other line as it is.
pub fn without(text: &str, name: &str) -> Result<String, String> {
    if sets(&format!("{name}=")) != Some(name) {
        return Err(format!("{name:?} is not a variable name"));
    }
    Ok(text
        .lines()
        .filter(|l| sets(l) != Some(name))
        .map(|l| format!("{l}\n"))
        .collect())
}

/// The names a layer sets, in order, never their values.
pub fn names(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(sets)
        .map(str::to_owned)
        .collect()
}

fn path(l: &Layout, layer: &str) -> String {
    l.credstore().join(layer).display().to_string()
}

/// Whether the file at `at` exists, from `test -e`. Only exit 1 means
/// absent: a probe that could not run, or `test` failing any other way, is
/// an error, so a layer that is there is never taken for an empty one and
/// rewritten from nothing. `test` also exits 1 when stat fails for another
/// reason than a missing file (an I/O error); for root on a local credstore
/// that is a failing disk, which the encrypt after it would meet too.
fn exists<R: Runner>(r: &R, at: &str) -> Result<bool, String> {
    let out = r
        .ask("test", &["-e".to_owned(), at.to_owned()])
        .map_err(|e| format!("cannot tell whether {at} exists: {e}"))?;
    match out.status {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "cannot tell whether {at} exists: test {}",
            out.failure()
        )),
    }
}

/// A layer as plain text, or None when there is none yet.
fn load<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<Option<String>, String> {
    let at = path(l, layer);
    if !exists(r, &at).map_err(|e| format!("cannot read {layer}: {e}"))? {
        return Ok(None);
    }
    let out = r
        .ask("systemd-creds", &["decrypt".to_owned(), at, "-".to_owned()])
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("cannot decrypt {layer}: {}", out.failure()));
    }
    String::from_utf8(out.stdout)
        .map(Some)
        .map_err(|_| format!("{layer} is not text"))
}

/// A layer as plain text, or empty when there is none yet.
pub fn read<R: Runner>(r: &R, l: &Layout, layer: &str) -> Result<String, String> {
    load(r, l, layer).map(Option::unwrap_or_default)
}

/// Copy the encrypted layer to `<layer>.previous` beside it, before it is
/// replaced, so a person can put it back. Nothing restores it on its own:
/// a write that failed may have left the layer as it was, and restarting
/// the units again against a guess would be worse than stopping and saying
/// where the copy is.
fn keep_previous<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    say: &mut impl FnMut(&str),
) -> Result<String, String> {
    let at = path(l, layer);
    let kept = format!("{at}.previous");
    let out = r
        .ask("cp", &["-p".to_owned(), "--".to_owned(), at, kept.clone()])
        .map_err(|e| format!("cannot keep the previous {layer}, so it is not changed: {e}"))?;
    if !out.ok() {
        return Err(format!(
            "cannot keep the previous {layer}, so it is not changed: cp {}",
            out.failure()
        ));
    }
    say(&format!("the previous {layer} is kept at {kept}"));
    // systemd-creds checks the name inside against the file's name, so the
    // copy is read with --name, and put back by moving it.
    say(&format!(
        "to read it: systemd-creds decrypt --name={layer} {kept} -; to put it back: mv {kept} {}, then restart {}",
        path(l, layer),
        restart_list(layer)
    ));
    Ok(kept)
}

/// Write `text` as the layer, keeping the previous layer first when there
/// was one. A write that fails after the copy names it, and the caller
/// names it with [`kept_at`] for whatever fails later.
fn replace<R: Runner>(
    r: &R,
    l: &Layout,
    layer: &str,
    existed: bool,
    text: &str,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let kept = if existed {
        Some(keep_previous(r, l, layer, say)?)
    } else {
        None
    };
    write(r, l, layer, text).map_err(|e| kept_at(e, layer, kept.as_deref()))?;
    Ok(kept)
}

/// The units to restart after a layer is put back by hand, as words.
fn restart_list(layer: &str) -> String {
    match readers(layer) {
        [] => "the units that read it".to_owned(),
        units => units.join(" and "),
    }
}

/// `e`, naming the kept copy of `layer` when there is one.
fn kept_at(e: String, layer: &str, kept: Option<&str>) -> String {
    match kept {
        Some(k) => format!("{e}; the previous {layer} is kept at {k}"),
        None => e,
    }
}

/// Encrypt `text` as the layer, named so that a unit's
/// `LoadCredentialEncrypted=<layer>` finds it.
pub fn write<R: Runner>(r: &R, l: &Layout, layer: &str, text: &str) -> Result<(), String> {
    let args = [
        "encrypt".to_owned(),
        format!("--name={layer}"),
        "-".to_owned(),
        path(l, layer),
    ];
    let out = r
        .input("systemd-creds", &args, text.as_bytes())
        .map_err(|e| e.to_string())?;
    if out.ok() {
        Ok(())
    } else {
        Err(format!("cannot encrypt {layer}: {}", out.failure()))
    }
}

/// The running units that read `layer`, which must start again to see it:
/// systemd decrypts a unit's credentials once, when it starts. The loop
/// reads the shared layer for the App that counts pull requests awaiting
/// review.
pub fn readers(layer: &str) -> &'static [&'static str] {
    match layer {
        "industry.env" => &["industry-gateway.service", "industry-loop.service"],
        _ => &[],
    }
}

/// Set one name in one layer, then restart the units that read it.
pub fn set<R: Runner>(
    r: &R,
    l: &Layout,
    factory: Option<&str>,
    name: &str,
    value: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Some(f) = factory {
        project_layer(f)?;
    }
    let layer = layer(factory);
    let before = load(r, l, &layer)?;
    let text = set_value(before.as_deref().unwrap_or_default(), name, value)?;
    let kept = replace(r, l, &layer, before.is_some(), &text, say)?;
    say(&format!("{name} set in {layer}"));
    restart_readers(r, &layer, say).map_err(|e| kept_at(e, &layer, kept.as_deref()))
}

/// Remove `names` from one layer, then restart the units that read it, as
/// [`set`] does. Each name is checked as `set` checks it. A name the layer
/// does not set is an error, so a typo is not taken for a removal; that
/// holds for the names industry no longer uses too, which is what this is
/// mostly for. Every name is checked before anything is written: one bad
/// name refuses them all. The layer is written once and each unit restarted
/// once, however many names go, so a run of removals does not hit systemd's
/// start limit.
pub fn unset<R: Runner>(
    r: &R,
    l: &Layout,
    factory: Option<&str>,
    names_out: &[&str],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Some(f) = factory {
        project_layer(f)?;
    }
    if names_out.is_empty() {
        return Err("no name to remove".to_owned());
    }
    let layer = layer(factory);
    let before = load(r, l, &layer)?;
    let existed = before.is_some();
    let mut text = before.unwrap_or_default();
    let there = names(&text);
    let mut problems = Vec::new();
    for (i, name) in names_out.iter().enumerate() {
        if names_out[..i].contains(name) {
            continue;
        }
        match without(&text, name) {
            Err(e) => problems.push(e),
            Ok(_) if !there.iter().any(|n| n == name) => {
                problems.push(format!("{name} is not set in {layer}"));
            }
            Ok(t) => text = t,
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let kept = replace(r, l, &layer, existed, &text, say)?;
    for (i, name) in names_out.iter().enumerate() {
        if !names_out[..i].contains(name) {
            say(&format!("{name} removed from {layer}"));
        }
    }
    restart_readers(r, &layer, say).map_err(|e| kept_at(e, &layer, kept.as_deref()))?;
    // A name is often removed because it leaked; the copy still holds it.
    if let Some(k) = kept {
        say(&format!(
            "{k} still holds the removed names; delete it with rm {k} once the units run"
        ));
    }
    Ok(())
}

/// Restart the running units that read `layer`, so they see it changed.
/// A unit that systemd refuses to start because it started too often in a
/// short time (its start limit) is cleared with `systemctl reset-failed`
/// and tried once more: otherwise it stays down until someone clears it.
fn restart_readers<R: Runner>(
    r: &R,
    layer: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    for unit in readers(layer) {
        let restart = || {
            r.ask("systemctl", &["try-restart".to_owned(), (*unit).to_owned()])
                .map_err(|e| e.to_string())
        };
        let mut out = restart()?;
        if !out.ok() && start_limit_hit(&out) {
            say(&format!(
                "{unit} hit its start limit: systemctl reset-failed {unit}, then one more try"
            ));
            let reset = r
                .ask(
                    "systemctl",
                    &["reset-failed".to_owned(), (*unit).to_owned()],
                )
                .map_err(|e| e.to_string())?;
            if !reset.ok() {
                return Err(format!(
                    "{unit} did not restart: {}; systemctl reset-failed {unit}: {}",
                    out.failure(),
                    reset.failure()
                ));
            }
            out = restart()?;
        }
        if !out.ok() {
            return Err(format!("{unit} did not restart: {}", out.failure()));
        }
        say(&format!("{unit} restarted"));
    }
    Ok(())
}

/// Whether a failed `systemctl` said the unit hit its start limit. systemctl
/// says so in words only: "start of the service was attempted too often",
/// or "start-limit-hit" from the unit's result.
fn start_limit_hit(out: &provision::backend::Output) -> bool {
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
    text.contains("attempted too often") || text.contains("start-limit-hit")
}

/// A new key for person `name` of `developers` (spec
/// `2026-11-02-developer-callers.md`, "Keys"), stored in the shared layer,
/// which restarts the gateway. The key is returned for the person to put in
/// their tool; it is never on a command line. A name the settings do not
/// have gets nothing, so no key is made that no caller uses.
pub fn developer_key<R: Runner>(
    r: &R,
    l: &Layout,
    developers: &std::collections::BTreeMap<String, settings::Developer>,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<String, String> {
    if !developers.contains_key(name) {
        return Err(format!(
            "{name:?} is not a developer of industry.toml; add it in a pull request first"
        ));
    }
    let key = super::settings_phase::new_key()?;
    set(r, l, None, &settings::developer_key_env(name), &key, say)?;
    Ok(key)
}

/// The name of an app's deploy token in the app's own layer. A name of its
/// own, not `GH_TOKEN`, so a read that fell back to another layer's token
/// could not pass unnoticed.
pub const DEPLOY_TOKEN: &str = settings::DEPLOY_TOKEN;

/// The deploy token of `app`, read only from the app's own layer,
/// `<app>.env`. A missing layer, or one without the token, stops this app's
/// deploy and nothing else, and the refusal names the app and its layer.
///
/// Unlike [`super::upgrade::github_token`], this never falls back: not to
/// the GitHub App's credentials, not to the shared layer. An app's releases
/// are read as the app, or not at all.
pub fn deploy_token<R: Runner>(r: &R, l: &Layout, app: &str) -> Result<String, String> {
    // `industry` would name the shared layer.
    if !settings::is_name(app) || app == "industry" {
        return Err(format!("{app:?} is not an app name"));
    }
    let layer = layer(Some(app));
    let text = read(r, l, &layer).map_err(|e| format!("{app}: {e}"))?;
    match settings::envfile::value_of(&text, DEPLOY_TOKEN) {
        Some(t) if !t.trim().is_empty() => Ok(t),
        _ => Err(format!(
            "{app}: {DEPLOY_TOKEN} is not in its layer {layer}; set it with \
             `industry secrets set {DEPLOY_TOKEN} --factory {app}`"
        )),
    }
}

/// The GitHub reader a deploy or rollback of `app` reads tags and files
/// with, built from the app's own token only.
pub fn deploy_reader<R: Runner>(
    r: &R,
    l: &Layout,
    app: &str,
) -> Result<millwright::github::Gh, String> {
    deploy_token(r, l, app).map(millwright::github::Gh::new)
}

/// `systemd-run`'s arguments for a factory command as the industry user,
/// with the shared layer and the factory's own. `rest` is the command after
/// `factory`, its project second.
pub fn elevate(l: &Layout, settings: &Path, rest: &[String]) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        &format!("--uid={USER}"),
        "-p",
        "SupplementaryGroups=incus-admin",
        "-p",
        &format!("LoadCredentialEncrypted={}", layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if let Some(project) = rest.get(1) {
        a.push("-p".to_owned());
        a.push(format!("LoadCredentialEncrypted={}", layer(Some(project))));
    }
    a.push("--".to_owned());
    a.push(l.bin().join("industry").display().to_string());
    a.push("factory".to_owned());
    a.extend_from_slice(rest);
    a.push("--repo".to_owned());
    a.push(settings.display().to_string());
    a
}

/// `systemd-run`'s arguments for `workshop create` as root, with the shared
/// layer and, when the host has one, millwright's: the workshop shares
/// millwright's gateway key. Root, not industry: it writes the gate's
/// sudoers rule and the gate user's key, which only root may change.
/// industry is in incus-admin, root on the host, so this gives nothing
/// away.
pub fn elevate_workshop(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "workshop")
}

/// `systemd-run`'s arguments for `wizard create`, as `workshop create`'s: the
/// wizard's keys are millwright's and the workshop's, and it writes Caddy's names,
/// which are root's.
pub fn elevate_wizard(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "wizard")
}

/// `systemd-run`'s arguments for `obeya create`, as `wizard create`'s: Obeya
/// shares millwright's gateway key, and it writes Caddy's names, which are
/// root's.
pub fn elevate_obeya(l: &Layout, settings: &Path, millwright_layer: bool) -> Vec<String> {
    elevate_root(l, settings, millwright_layer, "obeya")
}

fn elevate_root(l: &Layout, settings: &Path, millwright_layer: bool, command: &str) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        "--uid=root",
        "-p",
        &format!("LoadCredentialEncrypted={}", layer(None)),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    if millwright_layer {
        a.push("-p".to_owned());
        a.push(format!(
            "LoadCredentialEncrypted={}",
            layer(Some(settings::MILLWRIGHT))
        ));
    }
    a.push("--".to_owned());
    a.push(l.bin().join("industry").display().to_string());
    a.extend([command.to_owned(), "create".to_owned(), "--repo".to_owned()]);
    a.push(settings.display().to_string());
    a
}

/// `systemd-run`'s arguments for `concierge create` as the industry user,
/// with the shared layer, where init puts the concierge's keys. Unlike `workshop
/// create` it changes nothing that is root's on the host.
pub fn elevate_concierge(l: &Layout, settings: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
        "--pipe",
        "--wait",
        "--collect",
        "--quiet",
        &format!("--uid={USER}"),
        "-p",
        "SupplementaryGroups=incus-admin",
        "-p",
        &format!("LoadCredentialEncrypted={}", layer(None)),
        "--",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    a.push(l.bin().join("industry").display().to_string());
    a.extend([
        "concierge".to_owned(),
        "create".to_owned(),
        "--repo".to_owned(),
    ]);
    a.push(settings.display().to_string());
    a
}
