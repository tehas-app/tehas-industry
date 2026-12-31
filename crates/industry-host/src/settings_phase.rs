//! init's settings phase: the settings checkout with its deploy key, the
//! factories' bridge at `[gateway] listen`, and the secrets the settings
//! name. What only a person can give (the deploy key added on GitHub, a
//! token) it asks for, or, on a preseeded run, lists as what it waits for.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use settings::{Settings, envfile};

use super::HostRunner;
use super::adapter_app_setup::{self, On, Options, RealClock, SIGN_IN, SignIn};
use super::creds;
use super::preflight::{self, BRIDGE, Facts};
use super::prompt::Prompt;
use argv_owners::git_argv;
use provision::create::Runner;
use provision::layout::Answers;
use provision::layout::Loaded;
use provision::layout::{Layout, USER};
use provision::{Bridge, BridgeSpec, MachineHost, NameSuffix};

/// What a preseeded run is left waiting for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// The deploy key to add on the settings repository, read-only.
    pub deploy_key: Option<String>,
    /// The secrets no one has given yet, by name.
    pub secrets: Vec<String>,
    /// industry.toml has no `[adapter]` yet: the host waits for the pull
    /// request that adds `[adapter] app_id` to reach it.
    pub github: bool,
    /// The app's key is already in the shared layer, stored by a person
    /// or by `industry github setup`: of `github`, only the merge is left.
    pub app_key: bool,
}

impl Needs {
    pub fn nothing(&self) -> bool {
        self.deploy_key.is_none() && self.secrets.is_empty() && !self.github
    }
}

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

fn ok_as<R: HostRunner>(r: &R, user: &str, cmd: &[String]) -> bool {
    r.ask_as(user, cmd).is_ok_and(|o| o.ok())
}

fn must_as<R: HostRunner>(r: &R, what: &str, user: &str, cmd: &[String]) -> Result<String, String> {
    let out = r.ask_as(user, cmd).map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn by_ssh(url: &str) -> bool {
    url.starts_with("git@") || url.starts_with("ssh://")
}

/// Whether git reads `url` as a path that does not begin at the root. It is a path
/// where no `://` stands in it and no `:` before its first `/`.
fn in_a_folder(url: &str) -> bool {
    let first = url.split('/').next().unwrap_or(url);
    !(url.starts_with('/') || url.contains("://") || first.contains(':'))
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
fn checkout<R: HostRunner, P: Prompt>(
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
    if in_a_folder(&a.settings_url) {
        // Not said back: `<token>@<host>/<owner>/<name>` is such a path to git.
        return Err(
            "settings_url, the address of the settings repository, is a path without its \
             beginning, and industry does not know the folder that it is in: give it from the \
             root, such as /srv/settings.git, in /etc/industry/init.toml or with init \
             --preseed FILE"
                .to_owned(),
        );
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
            must_as(
                r,
                "the deploy key",
                USER,
                &s(&[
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
                ]),
            )?;
            say("made a deploy key for the settings repository");
        }
    }
    let ssh = format!("core.sshCommand={}", ssh_command(l));
    // Git asks first where it stands, and industry may not look into the folder
    // that the person started `init` in, such as one in a home that is private.
    let reach = s(&git_argv(&[
        "-C",
        "/",
        "-c",
        &ssh,
        "ls-remote",
        &a.settings_url,
        "HEAD",
    ]));
    let mut tries = 0;
    while !ok_as(r, USER, &reach) {
        tries += 1;
        if tries > 5 || !by_ssh(&a.settings_url) {
            let why = r
                .ask_as(USER, &reach)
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
    must_as(
        r,
        "clone the settings",
        USER,
        &s(&git_argv(&[
            "-C",
            "/",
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

fn network(
    h: &impl MachineHost,
    b: (Ipv4Addr, u8),
    names: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let want = Bridge::At(b.0, b.1);
    let names = names
        .map(NameSuffix::new)
        .transpose()
        .map_err(|e| e.to_string())?;
    let bridge = |f| format!("the bridge: {f}");
    let named = |f| format!("the bridge's names: {f}");
    match h.bridge().map_err(bridge)? {
        Some(have) if have != want => {
            return Err(format!(
                "{BRIDGE} is at {have}, the settings want {want}; init does not change a bridge"
            ));
        }
        Some(_) => {
            say("the bridge: already there");
            if let Some(n) = &names
                && h.bridge_names(b.0).map_err(named)?.as_ref() != Some(n)
            {
                h.set_bridge_names(n, b.0).map_err(named)?;
                say("the bridge answers the factories' names");
            }
        }
        None => {
            let spec = BridgeSpec {
                at: b.0,
                prefix: b.1,
                names,
            };
            h.create_bridge(&spec).map_err(bridge)?;
            say(&format!("made the bridge {BRIDGE} at {want}"));
        }
    }
    if !matches!(h.profile_on_bridge(), Ok(true)) {
        h.attach_profile()
            .map_err(|f| format!("the default profile's network: {f}"))?;
    }
    Ok(())
}

/// A gateway or MCP key: 40 letters and digits from the system's random
/// source, so it is one tehas takes in `TEHAS_MCP_KEYS` too.
pub fn new_key() -> Result<String, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut key = String::new();
    while key.len() < 40 {
        let buf = settings::secrets::random::<64>()?;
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

/// Marks the loop for a restart by the next init, and the gateway where the
/// change of the shared layer is one it reads (`gateway`). The loop reads the
/// App's key and ID there, and a restart of it stops no cycle, so any change
/// marks it.
///
/// Made before the layer is written, for a run that is killed in between, and
/// once more after it: another init may have taken the first marks and
/// restarted the units while the layer was still the old one.
pub(crate) fn mark_stale(l: &Layout, gateway: bool) -> Result<(), String> {
    let gateway = gateway.then(|| l.gateway_stale());
    gateway
        .into_iter()
        .chain([l.loop_stale()])
        .try_for_each(|path| {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&path, "").map_err(|e| format!("{}: {e}", path.display()))
        })
}

/// The secrets the settings name: asked when a person can give them,
/// generated when they are keys, listed when no one is there. Without
/// `[adapter]`, the host waits for the pull request that adds `[adapter]
/// app_id`, since the ID is kept nowhere else, and the app's setup runs
/// first where its key is not there. With `[adapter]`, only the
/// app's key is asked (and the sign-in's client ID and secret for a
/// workshop).
///
/// Nobody holds the layer while a person is asked, so it is looked at again as
/// it is written: what has a value by then is kept, what the settings need and
/// was taken out since is missing and not made anew, and what is missing is
/// counted then.
fn secrets<R: HostRunner, P: Prompt>(
    r: &R,
    l: &Layout,
    s: &Settings,
    dir: &Path,
    settings_url: &str,
    p: &mut P,
    say: &mut impl FnMut(&str),
) -> Result<(Vec<String>, bool, bool), String> {
    let layer = creds::layer(None);
    let first = creds::read(r, l, &layer)?;
    let refused = settings::refused_secrets(&first);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    let no_app = s.github.is_none();
    if no_app && settings::app_key(&first).is_ok() {
        say("the app's key is in industry.env, and industry.toml has no [adapter] app_id yet");
    } else if no_app {
        let on = On {
            r,
            l,
            s,
            dir,
            settings_url,
        };
        match adapter_app_setup::setup(&on, &Options::default(), p, &mut RealClock, say) {
            Ok(_) => {}
            Err(adapter_app_setup::Stop::NoOne(e)) => say(&e),
            Err(adapter_app_setup::Stop::Failed(e)) => return Err(e),
        }
    }
    // The wizard writes the layer itself, so it is read after it.
    let before = creds::read(r, l, &layer)?;
    let mut gateway_reads: Vec<String> = Vec::new();
    let mut tokens: Vec<String> = Vec::new();
    if let Some(g) = &s.gateway {
        for servers in g.servers.values() {
            for name in servers.iter().filter_map(|v| v.token_env.as_ref()) {
                if !tokens.contains(name) {
                    tokens.push(name.clone());
                }
            }
        }
        gateway_reads.extend(tokens.iter().cloned());
    }
    // Every gateway has the adapter listener, also where the settings name
    // none of it. It mints as the App and makes the sign-in's code exchange:
    // with `[adapter]` set it reads the App's key and the sign-in client at
    // the gateway's start, so a change to any of the three under either
    // spelling leaves the running gateway on the old value until it starts
    // again.
    if s.github.is_some() {
        gateway_reads.extend(
            [
                settings::GITHUB_APP_KEY,
                settings::ADAPTER_APP_KEY,
                settings::GITHUB_CLIENT_ID,
                settings::ADAPTER_CLIENT_ID,
                settings::GITHUB_CLIENT_SECRET,
                settings::ADAPTER_CLIENT_SECRET,
            ]
            .map(str::to_owned),
        );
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
    // The key the workshop takes Obeya's calls with: the workshop and Obeya
    // both get it, from `workshop create` and `annex apply`.
    if s.obeya_on() {
        generated.push(settings::view::annex::ANNEX_OBEYA_KEY.to_owned());
    }
    // The workshop calls the gateway with millwright's key.
    if s.millwright.is_some() || s.workshop.is_some() {
        generated.push(settings::gateway_key_env(settings::MILLWRIGHT));
    }
    // The key the people's refresh tokens are kept sealed with (#1846): 32
    // bytes as hex, as github-client's `Kept` takes it. Made once: a new
    // key would open none of the tokens kept.
    if settings::view::Sandbox::of(s).is_some() {
        generated.push(creds::SANDBOX_TOKENS_KEY.to_owned());
    }
    let mut ask = |name: &str| p.hidden(name).ok();
    let mut typed: Vec<(&str, String)> = Vec::new();
    let mut client = SignIn::default();
    if !no_app {
        if settings::app_key(&before).is_err() {
            typed.extend(ask(settings::ADAPTER_APP_KEY).map(|v| (settings::ADAPTER_APP_KEY, v)));
        }
        // The workshop's sign-in: each client name is asked only when
        // neither spelling of its owner-held pair speaks. A host with
        // neither is a fresh one: the ask names the new spelling alone,
        // and the answer is written under it. Where the old one speaks
        // nothing is asked, and it goes on as it stands.
        if s.workshop.is_some() {
            client = SignIn::ask(&before, &mut ask);
        }
    }
    for name in &tokens {
        if envfile::value_of(&before, name).is_none() {
            typed.extend(ask(name).map(|v| (name.as_str(), v)));
        }
    }
    // The app's setup may have asked for a while as well, so what was there
    // before it counts too.
    let had = format!("{first}\n{before}");
    // The mark speaks to a machine, so it is made before the layer is taken.
    let (_locks, then) = new_mcp_keys(r, l, s, &had);
    let (mut missing, mut said) = (Vec::new(), Vec::new());
    let (mut app_key, mut marked) = (false, None);
    let obeyas = settings::view::annex::ANNEX_OBEYA_KEY;
    let mut first_key = false;
    creds::change(r, l, &layer, None, say, |now| {
        let refused = settings::refused_secrets(now);
        if !refused.is_empty() {
            return Err(refused.join("\n"));
        }
        let has_key = settings::app_key(now).is_ok();
        app_key = no_app && has_key;
        let has = |text: &str, name: &str| envfile::value_of(text, name).is_some();
        let mut text = now.to_owned();
        for (name, value) in &typed {
            let there = match *name {
                settings::ADAPTER_APP_KEY => has_key,
                name => has(now, name),
            };
            if there {
                said.push(creds::stays(name, &layer));
            } else {
                text = creds::set_value(&text, name, value)?;
            }
        }
        let (mut text, why) = client.written(text, &layer)?;
        said.extend(why);
        if !no_app {
            if settings::app_key(&text).is_err() {
                missing.push(settings::ADAPTER_APP_KEY.to_owned());
            }
            for (name, which) in SIGN_IN {
                if s.workshop.is_some() && settings::app_secret(&text, which).is_none() {
                    missing.push(name.to_owned());
                }
            }
        }
        missing.extend(tokens.iter().filter(|n| !has(&text, n)).cloned());
        for name in generated.iter().filter(|n| !has(now, n)) {
            if has(&had, name) {
                said.push(format!(
                    "{name} was taken out of {layer} while this ran: none is made in its place"
                ));
                missing.push(name.clone());
                continue;
            }
            let key = if name == creds::SANDBOX_TOKENS_KEY {
                settings::secrets::random_id()?
            } else {
                new_key()?
            };
            text = creds::set_value(&text, name, &key)?;
            first_key |= name == obeyas;
            said.push(format!("generated {name}"));
        }
        if text == now {
            return Ok(None);
        }
        let (old, new) = (envfile::parse(now), envfile::parse(&text));
        let stale = new.iter().any(|(name, value)| {
            old.get(name) != Some(value)
                && (name.starts_with(settings::GATEWAY_KEY_PREFIX) || gateway_reads.contains(name))
        });
        // Before the write, so a key is never there unnoticed. init restarts
        // the gateway only at its end: while a secret is still missing, a
        // restart could stop a gateway that runs.
        mark_stale(l, stale)?;
        marked = Some(stale);
        Ok(Some(text))
    })?;
    let again = marked.map(|gateway| mark_stale(l, gateway));
    said.iter().for_each(|line| say(line));
    if again.is_some() {
        say("the secrets: written");
    }
    then.iter().for_each(|line| say(line));
    let own = creds::layer(Some(settings::MILLWRIGHT));
    // Millwright's layer lies over this one.
    if first_key
        && creds::read(r, l, &own).is_ok_and(|own| envfile::value_of(&own, obeyas).is_none())
    {
        service_containers::first_annex_key(r, l, s, say);
    }
    again.transpose()?;
    Ok((missing, no_app, app_key))
}

/// Marks the install of each factory of the chat that has no MCP key, in
/// `before` or in a layer over it, and that has a machine, as `secrets renew`
/// does and before the new key is stored, so that the next upgrade hands it
/// over. The locks are to be held until then. The lines say, once it is stored,
/// what hands it over; a mark that could not be made stops nothing, and its line
/// names the way that makes the key and the mark together.
fn new_mcp_keys<R: HostRunner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    before: &str,
) -> (Vec<Option<settings::Held>>, Vec<String>) {
    let (mut locks, mut then) = (Vec::new(), Vec::new());
    for f in s.workshop.iter().flat_map(|w| &w.factories) {
        if envfile::value_of(before, &settings::mcp_key_env(f)).is_some() {
            continue;
        }
        let hands = format!(
            "sudo industry factory upgrade {f}, and after it sudo industry workshop create"
        );
        let tag = s.factories.get(f).map_or("", |f| &f.tag);
        let begun = match (creds::mcp_key_over(r, l, f), r.on_project_of(s)) {
            (Ok(Some(_)), _) => continue,
            (Err(e), _) => Err(settings::Locked::Failed(e)),
            (_, Some(r)) => provision::lifecycle::begin_again(&r, l, f, tag),
            (_, None) => provision::lifecycle::begin_again(r, l, f, tag),
        };
        let why = match begun {
            Ok((lock, there)) => {
                locks.push(lock);
                if there {
                    then.push(format!("{f} does not have its new MCP key yet: {hands}"));
                }
                continue;
            }
            Err(settings::Locked::Held(held)) if provision::lifecycle::by_a_drain(&held) => {
                "a drain or undrain of it runs".to_owned()
            }
            Err(settings::Locked::Held(_)) => "a create or upgrade of it runs".to_owned(),
            Err(settings::Locked::Failed(e)) => e,
        };
        then.push(format!(
            "{f} may not have its new MCP key, and its install is not marked for it: {why}. Once \
             that is over: sudo industry secrets renew {f}, then {hands}"
        ));
    }
    (locks, then)
}

/// The settings phase. `facts` is the preflight's, for the bridge's clash
/// check now that its address is known.
pub fn run<R: HostRunner, P: Prompt>(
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
    let loaded = load(l, &settings_dir(l, a))?;
    let s = &loaded.settings;
    let b = settings::bridge::bridge(s)?;
    let clashes = preflight::clashes(facts, b);
    if !clashes.is_empty() {
        return Err(clashes.join("\n"));
    }
    network(&r.host(), b, a.names.as_deref(), say)?;
    let (secrets, github, app_key) = secrets(r, l, s, loaded.dir(), &a.settings_url, p, say)?;
    Ok(Needs {
        deploy_key: None,
        secrets,
        github,
        app_key,
    })
}

/// The settings under `dir` on the host `l`, loaded as root loads them
/// ([`provision::layout::load_settings`]: from a copy of root's own when the command
/// runs as root), with every problem on a line of its own.
pub fn load(l: &Layout, dir: &Path) -> Result<Loaded, String> {
    provision::layout::load_settings(l, dir).map_err(|p| p.to_string())
}
