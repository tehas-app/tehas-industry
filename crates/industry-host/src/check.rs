//! The health check `init`, `doctor` and `upgrade` end with: the units run,
//! millwright's unit loads the layers the settings name, a container on the
//! bridge reaches the code host and the gateway, and the loop has written what it
//! decided. Millwright's last run and a secret that is asked for and not set
//! fail only `doctor`: `init` and `upgrade` say them, since they were so
//! before them and a failed upgrade check puts the old release back. Only
//! `doctor` asks whether systemd gives each service its secrets.

use service_containers::workshop::{
    NobodyAnswers, PastProxy, SERVED_BY, ServedBy, annexes_led_past, annexes_unheard,
    came_past_the_proxy, create_did_not_end, has_container, nobody_answers, sockets_not_open,
    what_leaves_the_record,
};
use settings::bridge::ANNEXES_PORT;
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

use settings::Settings;

use provision::create::{self, Runner};
use provision::layout::Layout;
use provision::layout::{ENABLE, READ_FORWARD, READ_PASS, units};
use provision::releases::EntryHost;
use provision::{
    BRIDGE, Bridge, BridgeProbe, GuestPath, HostName, MachineHost, MachineName, MachineState,
    Machines, Reach, Service, Status, Target,
};

use super::HostRunner;
use super::{creds, front};

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn ok<R: Runner>(r: &R, program: &str, args: &[String]) -> bool {
    r.ask(program, args).is_ok_and(|o| o.ok())
}

/// From a throwaway container on the bridge: each host of the code host's
/// plugin, and the gateway when there is one. A host no factory works without
/// fails the check, and the others are said. With `hosts` unread none is
/// asked, and that is said. A container that cannot be started gives its own
/// reason: a broken host is not a broken network.
fn reach(
    probe: &impl BridgeProbe,
    gateway: Option<SocketAddr>,
    hosts: Result<Vec<EntryHost>, String>,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let hosts = hosts.unwrap_or_else(|e| {
        say(&format!(
            "whether a container on the bridge reaches the code host is not checked: {e}"
        ));
        Vec::new()
    });
    let needed = |name: &HostName| hosts.iter().any(|h| h.needed && h.name == *name);
    let code_hosts = hosts.iter().map(|h| Reach::CodeHost(h.name.clone()));
    let targets: Vec<Reach> = code_hosts.chain(gateway.map(Reach::Gateway)).collect();
    let reached = match probe.reach(&targets) {
        Ok(reached) => reached,
        Err(e) => return failed.push(e.to_string()),
    };
    for (target, _) in reached.iter().filter(|(_, ok)| !ok) {
        match target {
            Reach::CodeHost(h) if needed(h) => failed.push(unreached(h.as_str())),
            Reach::CodeHost(h) => say(&format!(
                "a container on the bridge cannot reach {}: the factories download no file from it",
                h.as_str()
            )),
            Reach::Gateway(at) => failed.push(format!(
                "a container on the bridge cannot reach the gateway at {at}"
            )),
        }
    }
}

/// The check's line for a host no factory works without that a container
/// on the bridge cannot reach.
fn unreached(host: &str) -> String {
    format!("a container on the bridge cannot reach {host}")
}

/// The hosts no factory works without that `failed`, the lines of a failed
/// check, says a container on the bridge cannot reach, in the plugin's order.
/// The upgrade names them when it puts the host back, so that a firewall
/// is not read as a fault of the release.
pub fn unreached_code_hosts(failed: &str) -> Vec<String> {
    let hosts = provision::releases::vetted_entry()
        .and_then(|e| provision::releases::code_hosts(&e))
        .unwrap_or_default();
    hosts
        .into_iter()
        .filter(|h| h.needed)
        .map(|h| h.name.as_str().to_owned())
        .filter(|h| failed.lines().any(|l| l == unreached(h)))
        .collect()
}

/// One read says the machine is gone and the strict read says it is there:
/// nothing is guessed from a pair that disagrees.
const GONE_AND_THERE: &str = "its state says it is not there and the host's list says it is";

/// A factory's machine as init and the doctor read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The port's strict read answered, and the machine is not there.
    Missing,
    Running,
    Stopped,
    /// There, in a status that is neither running nor stopped: its word.
    Other(String),
}

/// What the host says of factory `name`'s machine. A name no machine can
/// have, or a read that cannot answer, is an error: whether a machine is
/// there is the port's strict read's answer, so a broken read never passes
/// as a machine not made.
pub fn found<R: Runner>(r: &R, name: &str) -> Result<Found, String> {
    let m = MachineName::new(name).map_err(|e| e.to_string())?;
    let t = Target::Factory(m);
    match r.machines().exists(&t) {
        Ok(false) => Ok(Found::Missing),
        Err(f) => Err(f.to_string()),
        // The machine is there; only its word is still unknown. A state
        // that still says it is not, or that does not read, is an error:
        // the two reads disagree, and nothing is guessed from that.
        Ok(true) => match r.machines().status(&t) {
            Ok(Status::Running) => Ok(Found::Running),
            Ok(Status::Stopped) => Ok(Found::Stopped),
            Ok(Status::Other(word)) => Ok(Found::Other(word)),
            Ok(Status::Missing) => Err(GONE_AND_THERE.to_owned()),
            Err(f) => Err(f.to_string()),
        },
    }
}

/// The units a host with these settings runs. The timer of the pass over the
/// factories' reads is one of them while a factory is read over HTTPS, which a
/// person said yes to: a record that says so is what tells.
pub fn running(l: &Layout, s: &Settings) -> Vec<&'static str> {
    let mut u = ENABLE.to_vec();
    if s.millwright.is_some() {
        u.push("industry-millwright.timer");
    }
    if !service_containers::over_https(l).is_empty() {
        u.push(READ_PASS[0]);
    }
    u
}

/// Those that `init` starts: with the pass goes the workshop's way to the read
/// ports. The check that an upgrade ends with does not ask for that one, as the
/// workshop's own `create` brings it up to date after it.
pub(crate) fn started(l: &Layout, s: &Settings) -> Vec<&'static str> {
    let mut u = running(l, s);
    if u.contains(&READ_PASS[0]) && l.units().join(READ_FORWARD).exists() {
        u.push(READ_FORWARD);
    }
    u
}

const MILLWRIGHT: &str = "industry-millwright.service";

/// The lines of a unit's text that name a layer of the secrets.
pub(crate) fn credentials(unit: &str) -> BTreeSet<&str> {
    unit.lines()
        .filter(|l| l.starts_with("LoadCredentialEncrypted="))
        .collect()
}

/// What the check does with millwright's last run, which systemd keeps
/// until the timer starts the service again, and with a secret not set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LastRun {
    /// `doctor`: a failed run or a missing secret fails the check.
    Fails,
    /// `init` and `upgrade`: it is said. It came before the change they
    /// made, so it says nothing of the change.
    Said,
}

/// The text of the shared layer, None when it cannot be read. Each secret
/// the settings ask a person for and it lacks is told with the command that
/// sets it, the warehouse's key among them, and so is the key of a factory's
/// own App that the factory's layer lacks. Those two stand here and not in
/// [`settings::secrets::unset`], since the gateway reads neither. Any layer
/// that cannot be read is told as that, whatever it is asked for.
fn secrets<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    mut tell: impl FnMut(String),
) -> Option<String> {
    let text = creds::read(r, l, &creds::layer(None))
        .map_err(&mut tell)
        .ok();
    if let Some(have) = text.as_deref().map(creds::names) {
        let has = |n: &str| have.iter().any(|h| h == n);
        let mut lacks = settings::secrets::unset(s, has);
        let archive = settings::view::WAREHOUSE_ARCHIVE_KEY;
        if s.warehouse.is_some() && !has(archive) {
            lacks.push(archive.to_owned());
        }
        for n in lacks {
            tell(format!(
                "{n} is not set: printf '%s' \"$VALUE\" | sudo industry secrets set {n}"
            ));
        }
    }
    if let Some(text) = text.as_deref().filter(|_| s.gateway.is_some()) {
        gateway_keys(s, text, &mut tell);
    }
    // The other layers: each must read, and a factory's with an App of its
    // own must hold the key.
    for layer in creds::layers(s).into_iter().skip(1) {
        let mut apps = s.factories.iter().filter(|(_, f)| f.app.is_some());
        let app = apps.find(|(n, _)| creds::layer(Some(n)) == layer);
        let own = creds::read(r, l, &layer);
        let lacks = own.and_then(|t| match app {
            Some((name, _)) => settings::factory_app_key(&t, name).map(drop),
            None => Ok(()),
        });
        if let Err(e) = lacks {
            tell(e);
        }
    }
    text
}

/// The callers the gateway takes from the settings (its
/// `Config::from_settings`), each as a person reads it, with the variable of
/// its key. A factory with models of its own is none.
fn callers(s: &Settings) -> Vec<(String, String)> {
    let factories = s.factories.values().filter(|f| !f.has_own_models());
    let own = s.millwright.is_some() || s.workshop.is_some();
    let own = own.then(|| {
        let key = settings::gateway_key_env(settings::MILLWRIGHT);
        ("millwright and the workshop".to_owned(), key)
    });
    let people = s.developers.keys();
    factories
        .map(|f| {
            (
                format!("factory {}", f.name),
                settings::gateway_key_env(&f.name),
            )
        })
        .chain(own)
        .chain(people.map(|d| (format!("developer {d}"), settings::developer_key_env(d))))
        .collect()
}

/// Why the gateway refuses the caller whose key is `var` of the shared layer
/// `text`, None when it does not: there is no usable key, or another caller
/// has the same (#3363). It never says the value. With it the keys to unset
/// before a new one is made: of callers with one key each, and all at once. A
/// machine holds the old key until its own create, and would be served as the
/// one that kept it.
fn no_gateway_key(s: &Settings, text: &str, var: &str) -> Option<(String, Vec<String>)> {
    let held = settings::envfile::value_of(text, var);
    let Some(key) = &held else {
        return Some((format!("{var} is not set"), Vec::new()));
    };
    if let Some(why) = settings::gateway_key_fault(key) {
        return Some((format!("{var} {why}"), vec![var.to_owned()]));
    }
    let mut same = callers(s);
    same.retain(|(_, v)| settings::envfile::value_of(text, v) == held);
    let twins = same.iter().filter(|(_, v)| v != var);
    let twins: Vec<String> = twins.map(|(who, _)| format!("of {who}")).collect();
    (!twins.is_empty()).then(|| {
        let why = format!("{var} is also the key {}", twins.join(" and "));
        (why, same.into_iter().map(|(_, v)| v).collect())
    })
}

/// Tells each caller of the gateway, a person aside, whose key in the shared
/// layer `text` is missing, cannot be one or is another caller's too: the
/// gateway runs and refuses it (#3318). `init` makes a key that is not there
/// and keeps one that is.
fn gateway_keys(s: &Settings, text: &str, tell: &mut impl FnMut(String)) {
    let factories = s.factories.values().filter(|f| !f.has_own_models());
    let own = s.millwright.is_some() || s.workshop.is_some();
    let own = own.then_some(settings::MILLWRIGHT);
    for name in factories.map(|f| f.name.as_str()).chain(own) {
        let key = &settings::gateway_key_env(name);
        let Some((why, unset)) = no_gateway_key(s, text, key) else {
            continue;
        };
        let make = match unset.len() {
            0 => "sudo industry init, which makes one".to_owned(),
            1 => format!(
                "sudo industry secrets unset {key} and sudo industry init, which makes a new one"
            ),
            _ => format!(
                "sudo industry secrets unset {} and sudo industry init, once for all of them, which makes new ones",
                unset.join(" ")
            ),
        };
        // The workshop holds the key too, and so does Obeya.
        let gives = match (s.workshop.is_some(), s.obeya_on()) {
            (_, true) => {
                ", then sudo industry workshop create and sudo industry annex apply obeya, which give it to them"
            }
            (true, false) => ", then sudo industry workshop create, which gives it to the workshop",
            (false, false) => "",
        };
        tell(match name == settings::MILLWRIGHT {
            true => format!(
                "millwright and the workshop: {why}, so the gateway refuses their model calls: run {make}{gives}"
            ),
            false => format!(
                "factory {name}: {why}, so the gateway refuses its model calls: run {make}, then sudo industry factory create {name}, which gives the factory its key (when it runs, sudo industry factory drain {name} before that create, and sudo industry factory undrain {name} after it)"
            ),
        });
    }
}

/// Millwright's unit against the settings: the credential lines it has and
/// the ones the settings give it, and its last run. Its timer stays active
/// while every run fails, so the timer alone says nothing of the runs.
fn millwright<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    last: LastRun,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let Some(m) = &s.millwright else {
        return;
    };
    let factories: Vec<String> = m.factories.keys().cloned().collect();
    let wanted = units(l, Path::new(""), Some(&factories))
        .into_iter()
        .find(|(n, _)| n == MILLWRIGHT)
        .map(|(_, text)| text)
        .unwrap_or_default();
    let path = l.units().join(MILLWRIGHT);
    match std::fs::read_to_string(&path) {
        Ok(have) => {
            let (want, have) = (credentials(&wanted), credentials(&have));
            for line in want.difference(&have) {
                failed.push(format!(
                    "{MILLWRIGHT} lacks {line}, which the settings' [millwright] factories need (sudo industry init --units-only)"
                ));
            }
            for line in have.difference(&want) {
                failed.push(format!(
                    "{MILLWRIGHT} has {line}, which the settings' [millwright] factories no longer name (sudo industry init --units-only)"
                ));
            }
        }
        Err(e) => failed.push(format!(
            "{}: {e} (sudo industry init --units-only)",
            path.display()
        )),
    }
    let show = argv_owners::systemd_argv("show", &["--property=Result", "--value"], MILLWRIGHT);
    let result = r.ask(show[0], &v(&show[1..]));
    let problem = match result {
        Ok(o) if o.ok() => {
            let said = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            (said != "success").then(|| {
                format!(
                    "{MILLWRIGHT}'s last run failed: {} (journalctl -u {MILLWRIGHT})",
                    if said.is_empty() { "no result" } else { &said }
                )
            })
        }
        _ => Some(format!(
            "cannot read the last result of {MILLWRIGHT} (systemctl show {MILLWRIGHT})"
        )),
    };
    match (problem, last) {
        (Some(p), LastRun::Fails) => failed.push(p),
        (Some(p), LastRun::Said) => say(&p),
        (None, _) => {}
    }
}

/// What a person needs to reach the gateway, said and not failed: the
/// factories run without it. A person with no key yet, with one that cannot
/// be a key or with another caller's, a key no person names any more, and a
/// host whose gateway has no name on the tailnet.
/// `text` is the shared layer, None when it does not read. A key no person
/// names is told by its name only where a person may be shown that name: a
/// line told by its number alone is left out, since what stands before its
/// `=` may be a part of a value.
fn developers(s: &Settings, text: Option<String>, named: bool, say: &mut impl FnMut(&str)) {
    if !s.developers.is_empty() && !named {
        say(
            "the settings name developers, but with no answer `names` the gateway has no name on the tailnet for them",
        );
    }
    let Some(text) = text else {
        return;
    };
    for d in s.developers.keys() {
        let key = settings::developer_key_env(d);
        if let Some((why, unset)) = no_gateway_key(s, &text, &key) {
            let (why, first) = match unset.len() {
                0 => (" has no key yet".to_owned(), String::new()),
                1 => (format!(": {why}"), String::new()),
                _ => {
                    let unset = unset.join(" ");
                    let first =
                        format!("sudo industry secrets unset {unset}, once for all of them, then ");
                    (format!(": {why}"), first)
                }
            };
            say(&format!(
                "developer {d}{why}: {first}sudo industry developer key {d}"
            ));
        }
    }
    let prefix = format!("{}DEV_", settings::GATEWAY_KEY_PREFIX);
    let shown = creds::shown_names(&text);
    for name in shown.iter().filter(|n| n.starts_with(&prefix)) {
        // A factory called dev-something has a key of this shape too.
        let used = s
            .developers
            .keys()
            .map(|d| settings::developer_key_env(d))
            .chain(s.factories.keys().map(|f| settings::gateway_key_env(f)))
            .any(|k| &k == name);
        if !used {
            say(&format!(
                "{name} is a key no developer of the settings uses; it can go"
            ));
        }
    }
}

/// The adapter hosts, as the check opens them: every row of the host that
/// the rows file names answers on its socket, every row of the workshop's
/// container has its pin there, and a factory of the 2.2 line on the gateway
/// holds no App key on its machine. Off the gateway a create and an upgrade
/// give it that key themselves, so nothing is said of it: a failed check
/// rolls `industry upgrade` back. For the same reason `init` and `upgrade`
/// fail on [`create::app_key_on_machine`] alone, and say each other name of the
/// key, a link in its place, the keys among the kept files and a folder that
/// cannot be listed: those fail `doctor`. The credential
/// host is gone and is knocked no more, nor said.
/// No rows file says nothing: `init` has not stood the hosts up yet.
fn adapter_hosts<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    last: LastRun,
    failed: &mut Vec<String>,
    say: &mut impl FnMut(&str),
) {
    let rows = match super::adapter::read_rows(l) {
        Ok(Some(d)) => d,
        Ok(None) => return,
        Err(e) => {
            failed.push(e);
            return;
        }
    };
    // A row that does not answer is said, not failed: the check names it
    // and a person decides, as with millwright's last run in `init`.
    let host = settings::view::Place::Host.word();
    let mut knock = |id: &str, who: &str| {
        let at = super::adapter::sock_dir(l, id).join("console.sock");
        if !super::adapter::answers(&at) {
            say(&format!(
                "the adapter host of {who} does not answer on {} (journalctl -u {})",
                at.display(),
                super::adapter::adapter_unit_name(id)
            ));
        }
    };
    // The workshop's rows have their sockets in its container.
    for row in rows.rows.iter().filter(|row| row.place == host) {
        knock(&row.id, &row.repository);
    }
    workshop_pins(r, l, s, &rows, say);
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    for (name, f) in &s.factories {
        // The question a create and an upgrade ask before they give the key.
        let pair = create::upstream_push(s, f, &r.kit_words(), &f.tag);
        if !create::crosses_2_2(&f.tag) || matches!(pair, Ok(None)) {
            continue;
        }
        match found(r, name) {
            Ok(Found::Running) => {}
            Ok(Found::Missing) => continue,
            Ok(Found::Stopped | Found::Other(_)) => {
                say(&format!(
                    "{name}: the machine is not running; whether it still holds the key of the adapter's app is not checked"
                ));
                continue;
            }
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
        }
        let m = create::Machine {
            name,
            user,
            image,
            cpus: f.limits.cpus,
            memory_gib: f.limits.memory_gib,
        };
        let lines = keys_kept(r, &m).unwrap_or_else(|e| {
            vec![(
                format!(
                    "{name}: whether its machine still holds the key of the adapter's app cannot be read: {e}"
                ),
                false,
            )]
        });
        for (line, fails) in lines {
            if fails || last == LastRun::Fails {
                failed.push(line);
            } else {
                say(&line);
            }
        }
    }
}

/// What `doctor` says while the settings give the workshop no project, for
/// `why`. None where the gateway's file holds no row of the workshop.
pub fn workshop_held(l: &Layout, why: &str) -> Option<String> {
    workshop_row(l).then(|| {
        format!(
            "the gateway serves the workshop the files of the settings repository and nothing \
             else: {why}. Put it right there and pull it (sudo systemctl start \
             industry-pull.service); the gateway needs no restart"
        )
    })
}

/// What `doctor` says of client files that no `factory.toml` names: a line
/// for each folder ([`super::adapter::unnamed_pairs`]). None is a fault, and
/// none is industry's to clear away.
fn unnamed_pairs(l: &Layout, s: &Settings, say: &mut impl FnMut(&str)) {
    match super::adapter::unnamed_pairs(l, Some(s)) {
        Ok(folders) => folders.iter().for_each(|(factory, at)| {
            say(&format!(
                "{factory}: {at} holds files, and no adapter_client_cert of the settings names a \
                 certificate for {factory}. Industry does not use them and never removes them. \
                 They are yours, or a pair that a release from v2.2.0-alpha.5 up to v2.2.1, \
                 or a candidate of v2.2.2, made; \
                 those also made a new certificate from a key of yours, so the certificate does \
                 not tell whose the key is. If you never put a key there, remove the folder with \
                 sudo rm -r {at}; if you did, keep the key somewhere else first",
                at = at.display()
            ));
        }),
        Err(e) => say(&format!(
            "whether client files stand there that no setting names is not known: {e}"
        )),
    }
}

/// Whether the gateway's file holds a row of the workshop.
fn workshop_row(l: &Layout) -> bool {
    let workshop = settings::view::Place::Workshop.word();
    let rows = super::adapter::read_rows(l).ok().flatten();
    rows.is_some_and(|d| d.rows.iter().any(|row| row.place == workshop))
}

/// Says each repository the workshop's container has a row for while the
/// rows file has no pin of it: the gateway takes a client by its pin alone,
/// so nothing that row sends gets through. Before them it says when the
/// settings name the workshop no factory, and when git's lock was left in
/// their checkout.
fn workshop_pins<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    rows: &super::adapter::RowsDoc,
    say: &mut impl FnMut(&str),
) {
    // With no answers on the host the settings repository has no name here,
    // and then no row of it is asked for either.
    let answers = provision::layout::load(l).ok().flatten();
    // What a file of the millwright names is said once, below.
    let held = match provision::workshop_rows(s, "", &mut |_| {}) {
        // Settings that load with no factory for it have no [workshop].
        Ok(shown) if shown.is_empty() => workshop_row(l).then(|| {
            "the settings have no [workshop], so the gateway serves the workshop the files of the \
             settings repository and nothing else. If you took [workshop] out on purpose, there is \
             nothing to do. If not, put it back there and pull it (sudo systemctl start \
             industry-pull.service); the gateway needs no restart"
                .to_owned()
        }),
        Ok(_) => answers.as_ref().and_then(|a| {
            let left = settings::files_now(&super::settings_dir(l, a)).1.err()?;
            Some(format!(
                "no pull of the settings gets through, and the gateway takes no change of them \
                 for the workshop: {left}"
            ))
        }),
        Err(why) => workshop_held(l, &why),
    };
    if let Some(line) = held {
        say(&line);
    }
    let mut unknown = provision::workshop_rows(s, &settings_repo(l), say).unwrap_or_default();
    unknown.retain(|want| {
        !rows
            .rows
            .iter()
            .any(|row| row.id == want.id.as_str() && !row.spki.is_empty())
    });
    if unknown.is_empty() || !matches!(service_containers::workshop::has_container(r), Ok(true)) {
        return;
    }
    for row in unknown {
        say(&format!(
            "the gateway does not know the workshop's certificate for {}: sudo industry workshop create",
            row.repository
        ));
    }
}

/// What is wrong with the network fence of the workshop's container, asked as
/// each user behind it: that of each factory's sessions, and the adapter host of each row.
/// Then each factory whose records its session does not reach through it. A
/// container that is stopped, or whose `[workshop]` is taken out of the
/// settings, is not asked.
fn workshop_fence<R: HostRunner>(r: &R, l: &Layout, s: &Settings) -> Vec<String> {
    let bridge = settings::bridge::bridge(s).map(|(ip, _)| ip.into());
    let (Some(_), Ok(bridge)) = (&s.workshop, bridge) else {
        return Vec::new();
    };
    if !service_containers::workshop_runs(r) {
        return Vec::new();
    }
    // What of the rows does not read is said with the adapter hosts' pins.
    let rows = provision::workshop_rows(s, &settings_repo(l), &mut |_| {}).unwrap_or_default();
    let hosts = rows.iter().map(|row| row.id.as_str());
    let shown = s.workshop.iter().flat_map(|w| &w.factories);
    let mills = shown.map(|f| service_containers::workshop::Mill::of(f).user());
    let mut users: Vec<String> = mills.collect();
    users.extend(hosts.map(service_containers::workshop::adapter_user));
    let mut out = service_containers::fence_problem(r, &users, bridge);
    out.extend(service_containers::records_shut(r, s, bridge));
    out
}

/// The factories of the chat whose MCP key is still to be renewed or given to
/// the chat ([`service_containers::chat_keys_left`]).
fn chat_keys<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Vec<String> {
    let layers = creds::layers(s);
    let read = layers.iter().map(|layer| creds::read(r, l, layer));
    let secrets = read.collect::<Result<Vec<_>, _>>().map(|texts| {
        let of = layers.iter().zip(&texts);
        let given = of.filter(|(layer, _)| creds::workshop_reads(layer));
        let given: String = given.map(|(_, text)| format!("{text}\n")).collect();
        (texts.join("\n"), given)
    });
    let secrets = secrets.as_ref().map(|(all, given)| (&**all, &**given));
    let secrets = secrets.map_err(String::as_str);
    service_containers::chat_keys_left(r, l, s, secrets, say)
}

/// Whether the workshop and Obeya go by the key that industry's secrets have:
/// millwright's layer lies over the shared one.
fn annex_key<R: HostRunner>(r: &R, l: &Layout, s: &Settings) -> Option<String> {
    let of = |layer: Option<&str>| {
        let text = creds::read(r, l, &creds::layer(layer))?;
        let name = settings::view::annex::ANNEX_OBEYA_KEY;
        Ok::<_, String>(settings::envfile::value_of(&text, name))
    };
    let key = of(Some(settings::MILLWRIGHT)).and_then(|own| match own {
        Some(own) => Ok(Some(own)),
        None => of(None),
    });
    service_containers::annex_key_off(r, l, s, key)
}

/// The settings' own repository, or no name on a host with no answers.
fn settings_repo(l: &Layout) -> String {
    let answers = provision::layout::load(l).ok().flatten();
    answers
        .and_then(|a| super::adapter::settings_repo(&a.settings_url).ok())
        .unwrap_or_default()
}

/// What a person reads of the App's keys that machine `m` holds though it runs
/// on the gateway, and whether a line fails the check that `init` and `upgrade`
/// end with. Settings that name a pair only ask for the gateway, and no upgrade
/// moves a running factory there: the machine is on it once an install has put
/// the client certificate in root's folder.
fn keys_kept<R: Runner>(r: &R, m: &create::Machine<'_>) -> Result<Vec<(String, bool)>, String> {
    let machine = Target::Factory(MachineName::new(m.name).map_err(|e| e.to_string())?);
    let cert =
        GuestPath::new(&create::client_cert_on_machine(m.user)).map_err(|e| e.to_string())?;
    let cert = r.machines().read(&machine, &cert);
    if cert.map_err(|e| e.to_string())?.is_none() {
        return Ok(Vec::new());
    }
    let keys = create::app_keys_there(r, m, create::ids(r, m)?)?;
    let name = m.name;
    let kept = create::kept_on_machine(m.user);
    let place = kept.trim_end_matches("/industry-kept");
    let mut lines = Vec::new();
    // First, since a create stops at the folder.
    if !keys.kept.is_empty() {
        let next = if keys.half_back {
            format!(
                "The previous files are not all in that folder and in place, as after a putting back that was cut, so it may hold the only copy of the factory's key: do not remove it as it is. Put what is in it back in {place} first, then remove the empty folder"
            )
        } else {
            format!(
                "Look first: where that run said to put the files back, put them back in {place}; where it said nothing, compare them with the files in place. Only then remove the folder"
            )
        };
        lines.push((
            format!(
                "{name}: {kept} on its machine holds the key of the adapter's app, at {}, with the previous files that a create or an upgrade kept and did not take away. The next create stops at that folder, and none takes this key away. {next}",
                keys.kept.join(" and ")
            ),
            false,
        ));
    }
    if !keys.there.is_empty() {
        let first = if keys.kept.is_empty() {
            String::new()
        } else {
            format!("see to {kept} first, then ")
        };
        lines.push((
            format!(
                "{name}: its machine still holds the key of the adapter's app at {}, which it no longer uses: it reaches the code host through the gateway ({first}drain it, then sudo industry factory create {name}, which takes the key away, then undrain it)",
                keys.there.join(" and ")
            ),
            keys.given,
        ));
    }
    Ok(lines)
}

/// Each factory machine whose limits or tehas.slice differ from its size,
/// a line for each: what `doctor` adds to the check. A machine not made yet
/// has nothing to differ, and a stopped one has no slice to read; both are
/// said, not failed.
pub fn sizes<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) -> Vec<String> {
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    let mut failed = Vec::new();
    for (name, f) in &s.factories {
        let size = &f.limits;
        let m = create::Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        let found = match found(r, name) {
            Ok(found) => found,
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                continue;
            }
        };
        if found == Found::Missing {
            say(&format!("{name}: no machine yet; its size is not checked"));
            continue;
        }
        let fix = format!("sudo industry factory create {name}");
        match create::limits_off(r, &m) {
            Ok(off) => failed.extend(
                off.iter()
                    .map(|o| format!("{name}: {o} (size {}): {fix}", f.size)),
            ),
            Err(e) => failed.push(format!("{name}: {e}")),
        }
        let not_running = match &found {
            Found::Stopped => Some("is stopped".to_owned()),
            Found::Other(word) => Some(format!("is not running ({word})")),
            Found::Missing | Found::Running => None,
        };
        if let Some(how) = not_running {
            say(&format!(
                "{name}: the machine {how}; its slice is not checked"
            ));
            continue;
        }
        if let Err(e) = create::check_slice(r, &m) {
            failed.push(format!("{name}: {e}: {fix}"));
        }
        match create::cycles_behind(r, &m, size.concurrency) {
            Ok(Some(line)) => failed.push(format!("{name}: {line}")),
            Ok(None) => {}
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    failed
}

/// What the host keeps for itself beside its factories: CPUs and GiB.
const HOST_CPUS: u32 = 2;
const HOST_MEMORY_GIB: u32 = 8;

/// Whether the factories' sizes fit a host of `cpus` CPUs and `memory_gib`
/// GiB less what it keeps for itself: a line for the cycles and one for the
/// memory that do not, each a note, since a size is a ceiling, not a
/// reservation, and the pool's ceiling bounds what runs together.
pub fn fits(s: &Settings, cpus: u32, memory_gib: u32) -> Vec<String> {
    let cycles: u32 = s.factories.values().map(|f| f.limits.concurrency).sum();
    let memory: u32 = s.factories.values().map(|f| f.limits.memory_gib).sum();
    let (cpus_left, memory_left) = (
        cpus.saturating_sub(HOST_CPUS),
        memory_gib.saturating_sub(HOST_MEMORY_GIB),
    );
    let mut notes = Vec::new();
    if cycles > cpus_left {
        notes.push(format!(
            "the factories run up to {cycles} cycles at once and the host has {cpus_left} CPUs for them ({cpus} less {HOST_CPUS}): the pool's ceiling bounds what runs together"
        ));
    }
    if memory > memory_left {
        notes.push(format!(
            "the factories' machines may use {memory} GiB together and the host has {memory_left} GiB for them ({memory_gib} less {HOST_MEMORY_GIB}): with every factory full, builds can run out of memory"
        ));
    }
    notes
}

/// Every failure, each on a line; none when the host is well. The check
/// `init` and `upgrade` end with: millwright's last run and a secret not set
/// are said.
pub fn run<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    check(r, l, s, (SERVED_BY, LastRun::Said, true, false), say)
}

/// [`run`] in an upgrade. Where the release in place is not this program's
/// `own`, the `tehas` command there is of that release's pin, so it is not held
/// to this one's. Where the upgrade has `stopped` the workshop, which it starts
/// itself at its end, nothing is said of who answers people.
pub(crate) fn run_in_upgrade<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    (own, stopped): (bool, bool),
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    check(r, l, s, (SERVED_BY, LastRun::Said, own, stopped), say)
}

/// The check `doctor` runs: as `run`, and millwright's last run, a secret not
/// set, a factory's archive that failed and a factory's read over HTTPS that
/// has something wrong fail it.
/// It also names each extra milestone ([`extra_milestones`]) and each line
/// of the secrets that may be a value with no name ([`creds::doubts`]), and
/// what the chat does not do where public and private share the workshop.
pub fn doctor<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    doctor_served_by(SERVED_BY, r, l, s, say)
}

/// [`doctor`], where `by` has the people's address: a test asks for both.
#[doc(hidden)]
pub fn doctor_served_by<R: HostRunner>(
    by: ServedBy,
    r: &R,
    l: &Layout,
    s: &Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    extra_milestones(r, s, say);
    doubts(r, l, s, say);
    unnamed_pairs(l, s, say);
    let shared = service_containers::public_text_notes(r, s);
    shared.iter().for_each(|n| say(n));
    check(r, l, s, (by, LastRun::Fails, true, false), say)
}

/// Says each line of the host's secrets that may be a value with no name, by
/// its layer and number. A note, not a failure: the line may be meant, and
/// what reads the layer takes it. A layer that cannot be read is told by
/// [`secrets`].
fn doubts<R: Runner>(r: &R, l: &Layout, s: &Settings, say: &mut impl FnMut(&str)) {
    for layer in creds::layers(s) {
        let text = creds::read(r, l, &layer).unwrap_or_default();
        let notes = creds::doubts(&layer, &layer, &text);
        notes.iter().for_each(|n| say(n));
    }
}

/// Says each open industry milestone between a factory's next and its
/// backlog, as the workshop's milestones pass last found them: no slot,
/// which industry leaves alone (spec `docs/specs/2026-11-12-release-target.md`,
/// "Three milestones"). A note, not a failure: nothing is wrong with the
/// host, and a person decides what goes. A file that cannot be read says
/// nothing; the workshop's own check covers the container.
pub fn extra_milestones<R: Runner>(r: &R, s: &Settings, say: &mut impl FnMut(&str)) {
    for name in s.factories.keys() {
        if s.tickets(name) != settings::Tickets::Managed
            || s.milestones(name) != settings::Milestones::Industry
        {
            continue;
        }
        let file = format!(
            "{}/{name}.extra",
            service_containers::workshop::MILESTONES_EXTRA
        );
        let Ok(file) = GuestPath::new(&file) else {
            continue;
        };
        let workshop = Target::Service(Service::Workshop);
        let Ok(Some(bytes)) = r.machines().read(&workshop, &file) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for title in text.lines().map(str::trim).filter(|t| !t.is_empty()) {
            say(&format!(
                "{name}: milestone {title:?} sits between next and the backlog, so it is no slot and industry leaves it alone; move its tickets and close it by hand, or drop it in the Milestones view once it is empty"
            ));
        }
    }
}

/// `why` nobody answers people, with the sockets the workshop waits for and
/// what starts it.
fn in_words<R: Runner>(r: &R, why: NobodyAnswers) -> String {
    let to_start = match why {
        NobodyAnswers::Program(words) => return words,
        NobodyAnswers::CreateStarts => "sudo industry workshop create".to_owned(),
        NobodyAnswers::SystemdStarts => {
            super::upgrade::in_container_as(r, "systemctl start industry-workshop.service")
        }
    };
    format!(
        "nobody answers people: the workshop does not run (its log: journalctl -u \
         industry-workshop, in the workshop's container){}. If no industry workshop create runs \
         now, this starts it: {to_start}",
        sockets_not_open(r)
    )
}

/// What is said where the workshop's container is not in the Incus project that
/// the run names. `industry workshop create` names none, so the same is asked
/// once more with none named: where the container is there, or that is not
/// known, nobody can tell by this run whether the workshop answers. None where
/// the run names no project, and where the container is in neither.
fn not_looked_at<R: HostRunner>(r: &R) -> Option<String> {
    let asked = r.project()?;
    if !matches!(has_container(r), Ok(false)) {
        return None;
    }
    let but = match has_container(&r.on_clients_project()) {
        Ok(false) => return None,
        Ok(true) => {
            let name = r.host().project().ok().flatten();
            let name = name.filter(|name| name != asked);
            let name = name.map_or(String::new(), |name| format!(", {name:?}"));
            format!("but in the one that the incus client has selected{name}")
        }
        Err(e) => format!(
            "and whether it is in the one that the incus client has selected is not known: {e}"
        ),
    };
    Some(format!(
        "whether the workshop answers people, annexes and senders is not known, and nothing in \
         its container was looked at: the container is not in the Incus project {asked:?}, where \
         it was looked for, {but}"
    ))
}

/// What `doctor` says where the bridge, whose address the host has as `have`,
/// is not where the settings `want` it. The people's proxy calls from the
/// bridge's address, and the Interface's program believes it from the settings'
/// one alone.
fn proxy_elsewhere(
    by: ServedBy,
    have: Result<Option<Bridge>, String>,
    want: Result<Ipv4Addr, String>,
) -> Option<String> {
    if by == ServedBy::Workshop {
        return None;
    }
    let at = match (have, want) {
        (Ok(Some(Bridge::At(have, _))), Ok(want)) if have == want => return None,
        (Ok(Some(have)), Ok(want)) => format!("{BRIDGE} is at {have}, the settings want {want}"),
        (Ok(None), Ok(want)) => format!("there is no {BRIDGE}, the settings want it at {want}"),
        (Err(why), _) => format!("where {BRIDGE} is cannot be read: {why}"),
        (_, Err(why)) => why,
    };
    Some(format!(
        "{at}. Where the people's proxy calls from another address than the settings say, all \
         visitors who are not signed in count as one, and share one part of the places"
    ))
}

/// What `doctor` says of the requests that came past industry's proxy, in the
/// program's own lines, on a host that has `names` or not. The program knows a
/// request as the proxy's by its address and its word alone, so what else
/// brought it is not known here.
fn past_the_proxy(came: &PastProxy, names: bool) -> Vec<String> {
    let mut out = Vec::new();
    if came.unread {
        out.push(
            "whether requests came past industry's proxy is not known: the log of the \
             Interface's program, in the workshop's container, could not be read, or not to its \
             end (journalctl -u industry-interface)"
                .to_owned(),
        );
    }
    if !came.lines.is_empty() {
        let own = if names {
            " Where a proxy of your own sends people to the container itself, let it send them \
             to Caddy (deploy/README.md, \"How Caddy names a visitor\")."
        } else {
            ""
        };
        out.push(format!(
            "past industry's proxy: in the last day the Interface's program had requests that it \
             did not know as the proxy's. They came without it, or while the two did not have \
             one word, as during industry workshop create.{own} The program's words: {}",
            came.lines.join(", ")
        ));
    }
    out
}

fn check<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    (by, last, own_front, stopped): (ServedBy, LastRun, bool, bool),
    say: &mut impl FnMut(&str),
) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    // First, so a cause stands before the unit that does not run for it.
    // Not in the check of `init` and `upgrade`: the host was so before them.
    if matches!(last, LastRun::Fails) {
        super::given::check(r, l, s, &mut failed, say);
    }
    let shared = secrets(r, l, s, |line| match last {
        LastRun::Fails => failed.push(line),
        LastRun::Said => say(&line),
    });
    for u in running(l, s) {
        let active = argv_owners::systemd_argv("is-active", &["--quiet"], u);
        if !ok(r, active[0], &v(&active[1..])) {
            failed.push(format!("{u} is not running (journalctl -u {u})"));
        }
    }
    millwright(r, l, s, last, &mut failed, say);
    let hosts =
        provision::releases::vetted_entry().and_then(|e| provision::releases::code_hosts(&e));
    let gateway = s.gateway.as_ref().map(|g| g.listen);
    reach(&r.host(), gateway, hosts, &mut failed, say);
    let status = format!(
        "for i in $(seq 30); do {} status --state {} >/dev/null 2>&1 && exit 0; sleep 2; done; exit 1",
        l.bin().join("industry").display(),
        l.state("loop").display()
    );
    if !ok(r, "sh", &v(&["-c", &status])) {
        failed.push("the loop has written no status (industry status)".to_owned());
    }
    let names = provision::layout::load(l)
        .ok()
        .flatten()
        .and_then(|a| a.names);
    let caddy = argv_owners::systemd_argv("is-active", &["--quiet"], "caddy");
    if names.is_some() && !ok(r, caddy[0], &v(&caddy[1..])) {
        failed.push("caddy, the front of the factories' names, is not running".to_owned());
    }
    match front::pinned() {
        Ok(pin) => {
            let amiss = if own_front {
                front::refused(l, &pin, std::env::consts::ARCH)
            } else {
                front::not_ours(l)
            };
            if let Some(m) = amiss {
                say(&m);
            }
        }
        Err(e) => say(&e),
    }
    developers(s, shared, names.is_some(), say);
    let mut not_known = Vec::new();
    // Not in the check an upgrade ends with: the workshop is brought up to
    // date, its fence with it, only after that.
    if matches!(last, LastRun::Fails) {
        failed.extend(workshop_fence(r, l, s));
        super::archives::check(r, l, s, &mut failed, say);
        let chats = s.workshop.iter().flat_map(|w| w.factories.clone());
        failed.extend(service_containers::workshop::chats_shut(
            r,
            &chats.collect::<Vec<_>>(),
        ));
        failed.extend(chat_keys(r, l, s, &mut |line| {
            not_known.push(line.to_owned())
        }));
        let (wrong, notes) = service_containers::reads_doctor(r, &r.machines(), l, s);
        failed.extend(wrong);
        notes.iter().for_each(|line| say(line));
    }
    adapter_hosts(r, l, s, last, &mut failed, say);
    let proxy = s.workshop.iter().flat_map(|_| -> Vec<String> {
        let have = r.host().bridge().map_err(|f| f.to_string());
        let want = settings::bridge::bridge(s).map(|(at, _)| at);
        // An upgrade makes the word right after its check, by itself.
        let asks = matches!(last, LastRun::Fails);
        let mut proxy: Vec<String> = proxy_elsewhere(by, have, want).into_iter().collect();
        if asks {
            proxy.extend(service_containers::names::word_off(r, l, s));
            proxy.extend(annex_key(r, l, s));
            proxy.extend(past_the_proxy(&came_past_the_proxy(r, by), names.is_some()));
        }
        proxy
    });
    let mut proxy: Vec<String> = proxy.chain(not_known).collect();
    if s.workshop.is_none() && matches!(last, LastRun::Fails) {
        proxy.extend(service_containers::names::word_off(r, l, s));
    }
    proxy.iter().for_each(|line| say(line));
    let chat = s.workshop.as_ref().filter(|_| !stopped);
    let amiss = chat.and_then(|chat| {
        if let Some(line) = not_looked_at(r) {
            Some(line)
        } else if service_containers::workshop::people_wait(r) {
            Some(
                "people's requests wait: an industry workshop create has not started the \
                 workshop at their address yet. If none runs now, run it again: sudo industry \
                 workshop create"
                    .to_owned(),
            )
        } else if let Some(why) = nobody_answers(r, by, chat.listen.port()) {
            Some(in_words(r, why))
        } else if annexes_led_past(r, l) {
            Some(format!(
                "the annexes and the senders get no answer: Caddy's names do not send them to \
                 port {ANNEXES_PORT} of the workshop's container, where the workshop waits for \
                 them. If no industry workshop create runs now, this writes the names: sudo \
                 industry workshop create"
            ))
        } else {
            annexes_unheard(r, l).then(|| {
                format!(
                    "nobody hears the annexes and the senders: Caddy sends them to port \
                     {ANNEXES_PORT} of the workshop's container, and the workshop does not have \
                     it yet. Until it has, everyone shares the sign-ins of one address, and \
                     where the answer names and [workshop] url have different suffixes the \
                     pages under names read 404. If no industry workshop create runs now, run \
                     it again: sudo industry workshop create"
                )
            })
        }
    });
    amiss.iter().for_each(|line| say(line));
    // Last, and only where no line has named the command, for whatever reason:
    // a person is told of it once.
    let named = |line: &String| line.contains("sudo industry workshop create");
    let cut = matches!(last, LastRun::Fails)
        && s.workshop.is_some()
        && !failed.iter().chain(&proxy).chain(&amiss).any(named)
        && create_did_not_end(r, l);
    if cut {
        say(&format!(
            "there is no record of a whole run of industry workshop create, as after one that was \
             cut off. So people may be answered by the programs of before while newer files wait \
             for the workshop's next start. {}",
            what_leaves_the_record(r, l)
        ));
    }
    if failed.is_empty() {
        say(if amiss.is_none() && proxy.is_empty() && !cut {
            "the check passed"
        } else {
            "the check passed, but for what it says of the workshop above"
        });
        Ok(())
    } else {
        Err(failed)
    }
}

#[cfg(test)]
mod tests {
    use provision::{Call, FakeMachines};

    use super::*;

    /// A bridge that is not where the settings want it is said where the
    /// program has the people's address, and only there.
    #[test]
    fn a_proxy_at_another_address_is_said() {
        let want = Ipv4Addr::new(192, 0, 2, 1);
        let said = |have| proxy_elsewhere(ServedBy::Program, have, Ok(want));
        assert_eq!(said(Ok(Some(Bridge::At(want, 24)))), None);
        let moved = || Ok(Some(Bridge::At(Ipv4Addr::new(192, 0, 2, 9), 24)));
        for (have, words) in [
            (moved(), "is at 192.0.2.9/24, the settings want 192.0.2.1."),
            (Ok(Some(Bridge::Other("none".to_owned()))), "is at none, "),
            (Ok(None), "there is no "),
            (Err("no answer".to_owned()), "cannot be read: no answer."),
        ] {
            let line = said(have).unwrap();
            assert!(line.contains(words), "{line}");
            assert!(line.contains("count as one"), "{line}");
        }
        let unset = proxy_elsewhere(ServedBy::Program, moved(), Err("no [gateway]".to_owned()));
        assert!(unset.unwrap().starts_with("no [gateway]. "));
        assert_eq!(proxy_elsewhere(ServedBy::Workshop, moved(), Ok(want)), None);
    }

    /// It blames no proxy of the operator's own, which it cannot know, and on a
    /// host without names it sends nobody to a Caddy that is not there.
    #[test]
    fn what_came_past_the_proxy_is_said_in_the_program_s_words() {
        let came = |lines: &[&str], unread| PastProxy {
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            unread,
        };
        assert_eq!(past_the_proxy(&came(&[], false), true), [""; 0]);
        let said = past_the_proxy(&came(&["\"one\"", "\"two\""], false), true);
        let [line] = said.as_slice() else {
            panic!("{said:#?}");
        };
        assert!(line.starts_with("past industry's proxy: "), "{line}");
        assert!(line.ends_with("\"one\", \"two\""), "{line}");
        assert!(
            line.contains("or while the two did not have one word"),
            "{line}"
        );
        assert!(line.contains("Where a proxy of your own"), "{line}");
        let bare = past_the_proxy(&came(&["\"one\""], false), false).concat();
        assert!(
            !bare.contains("your own") && !bare.contains("Caddy"),
            "{bare}"
        );

        let unread = past_the_proxy(&came(&["\"one\""], true), true);
        assert_eq!(unread.len(), 2, "{unread:#?}");
        assert!(unread[0].contains("could not be read"), "{unread:#?}");
        assert_eq!(past_the_proxy(&came(&[], true), true).len(), 1);
    }

    /// With no host to ask, the probe asks the gateway alone, the check says
    /// what it did not look at, and nothing fails for it.
    #[test]
    fn a_code_host_that_does_not_read_is_said_and_the_gateway_still_asked() {
        let at: SocketAddr = "192.0.2.1:8480".parse().unwrap();
        let gateway = Reach::Gateway(at);
        let (mut failed, mut said) = (Vec::new(), Vec::new());
        let port = FakeMachines::new();
        port.reachable(std::slice::from_ref(&gateway));
        let unread = Err("the vetted list does not read".to_owned());
        reach(&port, Some(at), unread, &mut failed, &mut |t: &str| {
            said.push(t.to_owned());
        });
        assert_eq!(port.calls(), [Call::Reach(vec![gateway])]);
        assert_eq!(failed, Vec::<String>::new());
        assert_eq!(
            said,
            [
                "whether a container on the bridge reaches the code host is not checked: \
              the vetted list does not read"
            ]
        );
    }
}
