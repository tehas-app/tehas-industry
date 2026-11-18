//! init's settings phase: the settings checkout with its deploy key, the
//! factories' bridge at `[gateway] listen`, and the secrets the settings
//! name. What only a person can give (the deploy key added on GitHub, a
//! token) it asks for, or, on a preseeded run, lists as what it waits for.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use settings::{Settings, envfile};

use super::answers::Answers;
use super::creds;
use super::github_setup::{self, RealClock};
use super::layout::{Layout, USER};
use super::preflight::{self, BRIDGE, Facts};
use super::prompt::Prompt;
use crate::create::Runner;

/// What a preseeded run is left waiting for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// The deploy key to add on the settings repository, read-only.
    pub deploy_key: Option<String>,
    /// The secrets no one has given yet, by name.
    pub secrets: Vec<String>,
    /// The industry has no GitHub App yet, and no one was there to run the
    /// wizard: `industry github setup` makes or takes one.
    pub github: bool,
}

impl Needs {
    pub fn nothing(&self) -> bool {
        self.deploy_key.is_none() && self.secrets.is_empty() && !self.github
    }
}

/// The bridge's prefix. Its address is `[gateway] listen`'s.
pub const PREFIX: u8 = 24;

fn s(a: &[&str]) -> Vec<String> {
    a.iter().map(|x| (*x).to_owned()).collect()
}

fn ok<R: Runner>(r: &R, program: &str, args: &[String]) -> bool {
    r.ask(program, args).is_ok_and(|o| o.ok())
}

fn must<R: Runner>(r: &R, what: &str, program: &str, args: &[String]) -> Result<String, String> {
    let out = r.ask(program, args).map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn as_user(args: &[String]) -> Vec<String> {
    let mut a = s(&["-u", USER, "--"]);
    a.extend_from_slice(args);
    a
}

fn by_ssh(url: &str) -> bool {
    url.starts_with("git@") || url.starts_with("ssh://")
}

fn key(l: &Layout) -> PathBuf {
    l.home().join(".ssh/settings")
}

fn ssh_command(l: &Layout) -> String {
    format!(
        "ssh -i {} -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=accept-new",
        key(l).display()
    )
}

/// The checkout, made when it is not there. Some(public key) when the
/// repository does not answer and no one is there to add the key.
fn checkout<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    a: &Answers,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let at = l.settings().display().to_string();
    if ok(r, "test", &s(&["-d", &format!("{at}/.git")])) {
        say("the settings checkout: already there");
        return Ok(None);
    }
    let key_path = key(l).display().to_string();
    if by_ssh(&a.settings_url) {
        let ssh_dir = l.home().join(".ssh").display().to_string();
        if !ok(r, "test", &s(&["-d", &ssh_dir])) {
            must(
                r,
                "the deploy key's directory",
                "install",
                &s(&["-d", "-m", "0700", "-o", USER, "-g", USER, &ssh_dir]),
            )?;
        }
        if !ok(r, "test", &s(&["-e", &key_path])) {
            must(
                r,
                "the deploy key",
                "runuser",
                &as_user(&s(&[
                    "ssh-keygen",
                    "-q",
                    "-t",
                    "ed25519",
                    "-N",
                    "",
                    "-C",
                    "industry-settings",
                    "-f",
                    &key_path,
                ])),
            )?;
            say("made a deploy key for the settings repository");
        }
    }
    let ssh = format!("core.sshCommand={}", ssh_command(l));
    let reach = as_user(&s(&[
        "git",
        "-c",
        &ssh,
        "ls-remote",
        &a.settings_url,
        "HEAD",
    ]));
    let mut tries = 0;
    while !ok(r, "runuser", &reach) {
        tries += 1;
        if tries > 5 || !by_ssh(&a.settings_url) {
            let why = r
                .ask("runuser", &reach)
                .map(|o| o.failure())
                .unwrap_or_else(|e| e.to_string());
            return Err(format!(
                "{} does not answer: {why}. A wrong URL is changed in /etc/industry/init.toml, \
                 or with init --preseed FILE",
                a.settings_url
            ));
        }
        let public = must(r, "the deploy key", "cat", &[format!("{key_path}.pub")])?;
        let public = public.trim().to_owned();
        let message = format!(
            "{} does not answer. Add this deploy key to it, read-only:\n\n  {public}\n",
            a.settings_url
        );
        if p.wait(&message).is_err() {
            say(&message);
            return Ok(Some(public));
        }
    }
    must(
        r,
        "clone the settings",
        "runuser",
        &as_user(&s(&[
            "git",
            "clone",
            "--quiet",
            "--config",
            &ssh,
            &a.settings_url,
            &at,
        ])),
    )?;
    say("cloned the settings");
    Ok(None)
}

/// The directory with `industry.toml`.
pub fn settings_dir(l: &Layout, a: &Answers) -> PathBuf {
    match &a.settings_dir {
        Some(d) => l.settings().join(d),
        None => l.settings(),
    }
}

/// The bridge's address: `[gateway] listen`, which must be IPv4.
pub fn bridge(s: &Settings) -> Result<(Ipv4Addr, u8), String> {
    let g = s.gateway.as_ref().ok_or(
        "industry.toml has no [gateway]; init puts the factories' bridge at its listen address",
    )?;
    match g.listen.ip() {
        IpAddr::V4(ip) => Ok((ip, PREFIX)),
        IpAddr::V6(_) => Err("[gateway] listen must be an IPv4 address: the bridge's".to_owned()),
    }
}

/// The concierge's address on the bridge: the last one of the prefix, or the
/// one before it if the bridge has that. Fixed by the settings, so `init`
/// names it to Caddy before its container exists, and `concierge create` pins
/// it on the container's network device.
pub fn concierge_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[0]
}

/// The wizard's address on the bridge: the one below the concierge's, never
/// the bridge's. Fixed as the concierge's is, and for the same reason: Caddy
/// lets this one address reach the workshop's `/wizard/*`, and shuts every other
/// site to it.
pub fn wizard_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[1]
}

/// Obeya's address on the bridge: the one below the wizard's, never the
/// bridge's. Fixed as the wizard's is: Caddy lets this one address reach the
/// workshop's `/obeya/*`, and shuts every other site to it.
pub fn obeya_address(bridge: Ipv4Addr) -> Ipv4Addr {
    fixed_addresses(bridge)[2]
}

/// The top addresses of the bridge's prefix, below its broadcast, leaving out
/// the bridge's own: the concierge's, the wizard's, then Obeya's.
fn fixed_addresses(bridge: Ipv4Addr) -> [Ipv4Addr; 3] {
    let host = u32::MAX >> PREFIX;
    let top = (u32::from(bridge) | host) - 1;
    let mut free = (top - 3..=top).rev().filter(|a| *a != u32::from(bridge));
    let first = free.next().unwrap_or(top);
    let second = free.next().unwrap_or(top - 1);
    let third = free.next().unwrap_or(top - 2);
    [
        Ipv4Addr::from(first),
        Ipv4Addr::from(second),
        Ipv4Addr::from(third),
    ]
}

fn network<R: Runner>(
    r: &R,
    b: (Ipv4Addr, u8),
    names: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let want = format!("{}/{}", b.0, b.1);
    // Every name under the suffix is the bridge's address, where Caddy is.
    // `address=` answers A only. `local=` makes dnsmasq answer every other
    // type for the zone itself: forwarded, an AAAA query comes back through
    // the tailnet's split DNS and hangs for 20 s, the MCP client's whole
    // budget.
    let dnsmasq = names.map(|n| format!("address=/{n}/{}\nlocal=/{n}/", b.0));
    if ok(r, "incus", &s(&["network", "show", BRIDGE])) {
        let have = must(
            r,
            "the bridge",
            "incus",
            &s(&["network", "get", BRIDGE, "ipv4.address"]),
        )?;
        if have.trim() != want {
            return Err(format!(
                "{BRIDGE} is at {}, the settings want {want}; init does not change a bridge",
                have.trim()
            ));
        }
        say("the bridge: already there");
        if let Some(d) = &dnsmasq {
            let have = must(
                r,
                "the bridge's names",
                "incus",
                &s(&["network", "get", BRIDGE, "raw.dnsmasq"]),
            )?;
            if have.trim() != d {
                must(
                    r,
                    "the bridge's names",
                    "incus",
                    &s(&["network", "set", BRIDGE, &format!("raw.dnsmasq={d}")]),
                )?;
                say("the bridge answers the factories' names");
            }
        }
    } else {
        let mut args = s(&[
            "network",
            "create",
            BRIDGE,
            &format!("ipv4.address={want}"),
            "ipv4.nat=true",
            "ipv6.address=none",
        ]);
        if let Some(d) = &dnsmasq {
            args.push(format!("raw.dnsmasq={d}"));
        }
        must(r, "the bridge", "incus", &args)?;
        say(&format!("made the bridge {BRIDGE} at {want}"));
    }
    if !ok(
        r,
        "incus",
        &s(&["profile", "device", "get", "default", "eth0", "network"]),
    ) {
        must(
            r,
            "the default profile's network",
            "incus",
            &s(&[
                "profile",
                "device",
                "add",
                "default",
                "eth0",
                "nic",
                &format!("network={BRIDGE}"),
                "name=eth0",
            ]),
        )?;
    }
    Ok(())
}

/// A gateway or MCP key: 40 letters and digits from the system's random
/// source, so it is one tehas takes in `TEHAS_MCP_KEYS` too.
pub fn new_key() -> Result<String, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut key = String::new();
    while key.len() < 40 {
        let buf = web_kit::random::<64>()?;
        // 248 is the largest multiple of 62 below 256: no letter is likelier.
        key.extend(
            buf.iter()
                .filter(|b| **b < 248)
                .map(|b| char::from(ALPHABET[usize::from(*b % 62)])),
        );
    }
    key.truncate(40);
    Ok(key)
}

fn mark_stale(path: PathBuf) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, "").map_err(|e| format!("{}: {e}", path.display()))
}

/// The shared layer with the workshop's App key, client id and client
/// secret under their new names: one kept under the old name only is moved,
/// and one under both names is left to a person when the two differ, since
/// either could be the real one. A secret under a chat-era name is refused:
/// this release does not know those names.
fn renamed_secrets(text: &str, say: &mut impl FnMut(&str)) -> Result<String, String> {
    let chat_era: Vec<String> = envfile::parse(text)
        .keys()
        .filter_map(|name| settings::chat_era_secret(name))
        .collect();
    if !chat_era.is_empty() {
        return Err(chat_era.join("\n"));
    }
    let mut text = text.to_owned();
    for (new, old) in [
        (settings::WORKSHOP_APP_KEY, settings::OLD_APP_KEY),
        (settings::WORKSHOP_CLIENT_ID, settings::OLD_CLIENT_ID),
        (
            settings::WORKSHOP_CLIENT_SECRET,
            settings::OLD_CLIENT_SECRET,
        ),
    ] {
        match (envfile::value_of(&text, new), envfile::value_of(&text, old)) {
            (_, None) => {}
            (Some(n), Some(o)) if n != o => {
                return Err(format!(
                    "{new} and {old} are both set and differ; {old} is its old name: \
                     sudo industry secrets set {new} with the right one, then run init again"
                ));
            }
            (n, Some(o)) => {
                if n.is_none() {
                    text = creds::set_value(&text, new, &o)?;
                }
                say(&format!("{old} is now {new}: moved"));
                text = creds::without(&text, old)?;
            }
        }
    }
    Ok(text)
}

/// The secrets the settings name: asked when a person can give them,
/// generated when they are keys, listed when no one is there. Without
/// `[github]` and without the ID an earlier industry kept as a secret, the
/// GitHub wizard runs first; with them, only the app's key is asked (and
/// the sign-in's client ID and secret for a workshop).
fn secrets<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<(Vec<String>, bool), String> {
    let layer = creds::layer(None);
    let first = creds::read(r, l, &layer)?;
    let refused = settings::refused_secrets(&first);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    for line in settings::obsolete(s, &first) {
        say(&line);
    }
    let mut no_app = false;
    if s.github.is_none() && envfile::value_of(&first, "INDUSTRY_GITHUB_APP_ID").is_none() {
        let o = github_setup::Options::default();
        match github_setup::setup(r, l, s, dir, settings_url, &o, p, &mut RealClock, say) {
            Ok(_) => {}
            Err(github_setup::Stop::NoOne(_)) => no_app = true,
            Err(github_setup::Stop::Failed(e)) => return Err(e),
        }
    }
    // The wizard writes the layer itself, so it is read after it.
    let before = creds::read(r, l, &layer)?;
    let mut gateway_reads: Vec<String> = Vec::new();
    let mut text = before.clone();
    if s.workshop.is_some() {
        text = renamed_secrets(&text, say)?;
    }
    let mut asked = Vec::new();
    if !no_app {
        if settings::app_key(&text).is_err() {
            asked.push(settings::GITHUB_APP_KEY.to_owned());
        }
        // The workshop's sign-in; the old names stand in while they are set.
        if s.workshop.is_some() {
            for (new, old) in [
                (settings::GITHUB_CLIENT_ID, settings::WORKSHOP_CLIENT_ID),
                (
                    settings::GITHUB_CLIENT_SECRET,
                    settings::WORKSHOP_CLIENT_SECRET,
                ),
            ] {
                if envfile::value_of(&text, old).is_none() {
                    asked.push(new.to_owned());
                }
            }
        }
    }
    if let Some(g) = &s.gateway {
        for servers in g.servers.values() {
            asked.extend(servers.iter().filter_map(|v| v.token_env.clone()));
            gateway_reads.extend(servers.iter().filter_map(|v| v.token_env.clone()));
        }
    }
    let mut generated: Vec<String> = s
        .factories
        .keys()
        .map(|f| settings::gateway_key_env(f))
        .collect();
    // Each factory's MCP key is industry's: factory create gives it to the
    // factory's server, and the workshop reads with it.
    if let Some(workshop) = &s.workshop {
        generated.extend(workshop.factories.iter().map(|f| settings::mcp_key_env(f)));
    }
    // The concierge's keys are industry's too: factory create gives each
    // factory its dashboard key.
    if let Some(concierge) = &s.concierge {
        generated.push(settings::gateway_key_env(settings::CONCIERGE));
        generated.extend(
            concierge
                .factories
                .keys()
                .map(|f| settings::concierge_mcp_key_env(f)),
        );
    }
    // The key the workshop takes the wizard's calls with: both get it, from
    // `workshop create` and `wizard create`.
    if s.wizard.is_some() {
        generated.push(settings::WIZARD_KEY.to_owned());
    }
    // The same for Obeya's key: the workshop and Obeya both get it.
    if s.obeya.is_some() {
        generated.push(settings::OBEYA_KEY.to_owned());
    }
    // The workshop calls the gateway with millwright's key.
    if s.millwright.is_some() || s.workshop.is_some() {
        generated.push(settings::gateway_key_env(settings::MILLWRIGHT));
    }
    let mut missing = Vec::new();
    for name in asked {
        if envfile::value_of(&text, &name).is_some() || missing.contains(&name) {
            continue;
        }
        match p.hidden(&name) {
            Ok(v) => text = creds::set_value(&text, &name, &v)?,
            Err(_) => missing.push(name),
        }
    }
    for name in generated {
        if envfile::value_of(&text, &name).is_none() {
            text = creds::set_value(&text, &name, &new_key()?)?;
            say(&format!("generated {name}"));
        }
    }
    if text != before {
        let (old, new) = (envfile::parse(&before), envfile::parse(&text));
        let stale = new.iter().any(|(name, value)| {
            old.get(name) != Some(value)
                && (name.starts_with(settings::GATEWAY_KEY_PREFIX) || gateway_reads.contains(name))
        });
        // Before the write, so a key is never there unnoticed. init restarts
        // the gateway only at its end: while a secret is still missing, a
        // restart could stop a gateway that runs.
        if stale {
            mark_stale(l.gateway_stale())?;
        }
        // The loop reads the App's key and ID from the same layer; a
        // restart of it stops no cycle, so any change restarts it.
        mark_stale(l.loop_stale())?;
        creds::write(r, l, &layer, &text)?;
        say("the secrets: written");
    }
    Ok((missing, no_app))
}

/// The settings phase. `facts` is the preflight's, for the bridge's clash
/// check now that its address is known.
pub fn run<R: Runner, P: Prompt>(
    r: &R,
    l: &Layout,
    a: &Answers,
    facts: &Facts,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<Needs, String> {
    if let Some(key) = checkout(r, l, a, p, say)? {
        return Ok(Needs {
            deploy_key: Some(key),
            ..Needs::default()
        });
    }
    let s = load(&settings_dir(l, a))?;
    let b = bridge(&s)?;
    let clashes = preflight::clashes(facts, b);
    if !clashes.is_empty() {
        return Err(clashes.join("\n"));
    }
    network(r, b, a.names.as_deref(), say)?;
    let dir = settings_dir(l, a);
    let (secrets, github) = secrets(r, l, &s, &dir, &a.settings_url, p, say)?;
    Ok(Needs {
        deploy_key: None,
        secrets,
        github,
    })
}

/// The settings, with every problem on a line of its own.
pub fn load(dir: &Path) -> Result<Settings, String> {
    settings::load(dir).map_err(|p| p.to_string())
}
