//! The factories' names on the tailnet, with the answer `names`. The
//! tailnet sends every name under the suffix to the bridge's dnsmasq (a
//! split-DNS rule, the machine's own), which answers each with the bridge's
//! address, and Caddy there picks the factory by the name's second label
//! from the right: `<project>.<suffix>` is the dashboard on the factory's
//! port 8080, any name under it the edge router on 8081, which picks the
//! preview by its first label. A new factory needs nothing here. Plain
//! HTTP: no authority signs a name under a made-up suffix, and the tailnet
//! is the login. Caddy binds the bridge's address only.
//!
//! With `[workshop]` (spec `2026-10-29-millwright-chat.md`, "The name"),
//! `chat.<suffix>` and `industry.<suffix>` go to the workshop's container on
//! `[workshop] listen`'s port, and each factory named in `[workshop]` gets a site of
//! its own that sends `/mcp` to the factory's MCP server on 8082 (tehas
//! `host/docs/mcp-server.md`, "Switching it on", step 4), `/host/*` to the
//! workshop (spec `2026-11-08-host-bridge.md`: the host bridge, a
//! terminal's routes and the ticket link on to the host site, with no
//! session) and the rest to its dashboard.
//! Caddy takes an exact name over a wildcard, which is why the settings
//! refuse a factory called `chat` or `industry`.
//!
//! With `[workshop] url`, each factory of `[workshop]` also gets a host
//! site, `<factory>-host.<suffix>`, that goes to the workshop whole,
//! behind the same door: its ticket pages and their session, on a site apart
//! from the factory's and the previews under it (spec
//! `2026-11-08-host-bridge.md`, "The host site"). The factory site keeps
//! `/host/*`, where the workshop answers the bridge and a terminal, and
//! sends a ticket link on to the host site. The settings refuse a host site with a factory's
//! name, so no exact name here takes a factory's.
//!
//! With `[workshop]` the workshop's site, and each factory site's `/host/*`,
//! refuse a client on the bridge; the rule, its one exception and its limits
//! are written once in `deploy/README.md`, "The door". Only these tailnet
//! names route `/host/*` to the workshop: a public proxy points at a
//! factory's port 8080, where tehas answers 404 under `/host/`.
//!
//! With a `[[developer]]` (spec `2026-11-02-developer-callers.md`, "On the
//! tailnet"), `gateway.<suffix>` goes to the gateway's own `[gateway] listen`
//! on the bridge, so people on the tailnet reach it by name. Every call there
//! needs a key, as it does from a factory.
//!
//! With `[annex.obeya]` (tehas-obeya's spec `2026-11-18-obeya.md`),
//! `obeya.<suffix>` goes to its own container on `[annex.obeya] listen`'s
//! port. Obeya reaches the workshop through Caddy, as the landing site: the
//! workshop's site lets Obeya's one fixed address in on `/annex/obeya/*`
//! alone, and every other site answers that address with 403.
//!
//! An annex the settings register and industry runs (#3224) gets the same
//! three: its site `<annex>.<suffix>`, its guard on every other site, and
//! its way to the workshop on `/annex/<annex>/*`. The way is written only when
//! the annex's container is found at its address, isolated, pinned and
//! filtered there ([`stands`]), and that is asked each time the names are
//! written.
//!
//! With an annex the settings register with a release (#2528), its view
//! site, `<annex>-view.<suffix>`, goes to the workshop whole, behind the
//! same door as a host site: the workshop serves the annex's embedded
//! plugin files there, read only, from the copy industry vouched for. The
//! settings refuse a factory of that name.
//!
//! Every site but the gateway's sends pages, scripts, styles and JSON
//! compressed to a client that asks for it; a stream goes out as it is.
//! The gateway's answers are for a factory's harness, not a browser.

use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use crate::gone;
use crate::machine;
use crate::service;
use crate::workshop::{CONTAINER, Stop};
use files::{Held, Lock, Locked};
use provision::create::{Runner, Step, run_steps};
use provision::layout::{Layout, Loaded};
use provision::{Machines, Service, Target};
use settings::Settings;
use settings::view::Sites;
use settings::view::annex::{Spec, registered};

/// The MCP server's port on a factory's machine.
const MCP_PORT: u16 = 8082;

/// The body of the refusal: for a human at a terminal with `curl`, nothing
/// matches on it.
pub const REFUSED: &str = "refused";

/// The workshop's site refuses a client on the bridge's network, other than `ip`
/// itself: a factory, a cycle's container or the workshop's container are on
/// the bridge, and a tailnet client is not (spec
/// `2026-11-01-chat-messages.md`, "The door"; the rule and its limits are in
/// `deploy/README.md`).
///
/// `ip` and `prefix` are the pair `settings::bridge::bridge` reports, so the
/// refused network is the one the bridge is actually built with. Passing any
/// other pair writes a door that refuses the wrong addresses: `settings_phase`
/// checks the bridge is at `{ip}/{prefix}` before `init` gets here.
/// `pad` is the site's indentation, the 4 `proxy` uses.
///
/// `programs` are the exceptions besides `ip`: each a program's fixed
/// address, and only for its own paths, the routes it calls with its key:
/// Obeya's on `/annex/obeya/...`. A regular expression, as Caddy's `path`
/// matcher ignores case and would let `/ANNEX/OBEYA/` through too. Caddy
/// matches the cleaned path, so `/annex/obeya/../x` is `/x` and refused.
/// `marked` puts [`PROXY_STATUS`] on its 403.
fn refuse_bridge(
    ip: Ipv4Addr,
    prefix: u8,
    programs: &[(Ipv4Addr, String)],
    pad: usize,
    marked: bool,
) -> String {
    let p = " ".repeat(pad);
    // The network is the address masked by the prefix, whatever the prefix,
    // so the door covers exactly the bridge's addresses.
    let mask = !u32::MAX.checked_shr(u32::from(prefix)).unwrap_or(0);
    let net = Ipv4Addr::from(u32::from(ip) & mask);
    let exceptions: String = programs
        .iter()
        .map(|(a, paths)| {
            format!(
                "{p}    not {{\n{p}        remote_ip {a}\n{p}        path_regexp {paths}\n{p}    }}\n"
            )
        })
        .collect();
    let line = mark("denied", pad, marked);
    format!(
        "{p}@denied {{\n{p}    remote_ip {net}/{prefix}\n{p}    not remote_ip {ip}\n{exceptions}{p}}}\n\
         {line}{p}respond @denied \"{REFUSED}\" 403\n"
    )
}

/// What of the workshop's the annex `name` calls, its own door (#2263), as
/// Caddy's `path_regexp`, which is case-sensitive.
fn door_paths(name: &str) -> String {
    format!("^/annex/{name}/")
}

/// The header (RFC 9209) by which an annex tells a 403 of the proxy's own
/// from one of the site it asked (#3346). Every `reverse_proxy` takes it out
/// of the header of a final answer from behind. Caddy lets a trailer of that
/// name through, and where answers are compressed puts it in the header of
/// one without a body (seen on 2.6.2). So a site behind can still claim it.
/// That fools no annex, as all it gets through to is its own site and the
/// workshop, which sends none: the contract promises that much and no more.
///
/// The file has neither before the settings give an annex a release, so a
/// host without one keeps its file. Obeya's guard says nothing of itself: its
/// line stays as the released ones write it.
const PROXY_STATUS: &str = "Proxy-Status";

/// What [`PROXY_STATUS`] says: the proxy itself refused the request.
const PROXY_REFUSED: &str = "\"industry; error=http_request_denied\"";

/// The line that marks the 403 of `matcher`, when it is `marked`.
fn mark(matcher: &str, pad: usize, marked: bool) -> String {
    match marked {
        true => format!(
            "{}header @{matcher} {PROXY_STATUS} {PROXY_REFUSED}\n",
            " ".repeat(pad)
        ),
        false => String::new(),
    }
}

/// The line of a `reverse_proxy` that takes the mark out of what comes from
/// behind, when refusals are `marked`.
fn unmark(pad: usize, marked: bool) -> String {
    match marked {
        true => format!("{}header_down -{PROXY_STATUS}\n", " ".repeat(pad)),
        false => String::new(),
    }
}

/// The snippet that compresses a site's answers.
const COMPRESS: &str = "compress";

/// Pages, scripts, styles and JSON go out compressed to a client that asks.
/// The types are named rather than Caddy's default list, whose `text/*`
/// takes in `text/event-stream`: a stream's events go out as they come, never
/// through an encoder.
const COMPRESS_TYPES: [&str; 6] = [
    "text/html*",
    "text/css*",
    "text/javascript*",
    "application/javascript*",
    "application/json*",
    "image/svg+xml*",
];

fn compress_snippet() -> String {
    let types: String = COMPRESS_TYPES
        .iter()
        .map(|t| format!("            header Content-Type {t}\n"))
        .collect();
    format!(
        "({COMPRESS}) {{\n    encode zstd gzip {{\n        match {{\n{types}        }}\n    }}\n}}\n\n"
    )
}

/// An annex at the proxy: its site, its guard and its way to the workshop.
struct Door<'a> {
    name: &'a str,
    address: Ipv4Addr,
    /// Where it listens in its container.
    port: u16,
    /// Whether the workshop's site lets its address in on its own paths.
    open: bool,
    /// Whether its guard's 403 has [`PROXY_STATUS`].
    marked: bool,
}

impl Door<'_> {
    /// The snippet that shuts a site to the annex.
    fn guard(&self) -> String {
        format!("not_the_{}", self.name)
    }
}

/// What the names need of an annex the settings register and industry runs:
/// one with a release and a slot (#3224).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annex {
    pub spec: Spec,
    /// The address its slot stands for on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[annex.<name>] listen`, in its container.
    pub port: u16,
}

impl Annex {
    /// Those of the settings `s` on the bridge at `bridge`, in the
    /// registry's order. Obeya is not among them: [`Sites`] has it. Nor is an
    /// entry without a release, which runs elsewhere: the load refuses it a
    /// slot, and refuses a release without a `listen`.
    pub fn of(s: &Settings, bridge: Ipv4Addr) -> Vec<Self> {
        s.registry
            .iter()
            .filter_map(|spec| {
                let a = registered(s, spec.name)?;
                Some(Self {
                    spec: *spec,
                    address: slot_address(bridge, a.slot?),
                    port: a.listen?.port(),
                })
            })
            .collect()
    }
}

/// The address `[annex.<name>] slot` stands for on the bridge at `bridge`:
/// slot 1's is the one below Obeya's, and each slot after it the next one
/// down, the bridge's own left out. The number alone decides it, so an
/// annex's address stays when another annex comes or goes (#3224).
fn slot_address(bridge: Ipv4Addr, slot: u8) -> Ipv4Addr {
    let obeya = u32::from(settings::bridge::obeya_address(bridge));
    let at = obeya - u32::from(slot);
    let passed = (at..obeya).contains(&u32::from(bridge));
    Ipv4Addr::from(at - u32::from(passed))
}

/// A `reverse_proxy` to `machine` (a Caddy placeholder or a name) on
/// `port`, found by the bridge's dnsmasq, indented by `pad` spaces.
fn proxy(machine: &str, port: u16, ip: Ipv4Addr, pad: usize, marked: bool) -> String {
    let p = " ".repeat(pad);
    let line = unmark(pad + 4, marked);
    format!(
        "{p}reverse_proxy {{\n{p}    dynamic a {{\n{p}        name {machine}.incus\n{p}        \
         port {port}\n{p}        resolvers {ip}:53\n{p}    }}\n{line}{p}}}\n"
    )
}

/// The Caddyfile of `sites`, with no annex but Obeya. Only tests call this: a
/// host's file comes from [`write`].
pub fn caddyfile_of(domain: &str, ip: Ipv4Addr, prefix: u8, sites: &Sites) -> String {
    caddyfile_with(domain, ip, prefix, sites, &[])
}

/// The Caddyfile of `sites` and the annexes the settings register, each with
/// whether its container [`stands`].
pub fn caddyfile_with(
    domain: &str,
    ip: Ipv4Addr,
    prefix: u8,
    sites: &Sites,
    annexes: &[(Annex, bool)],
) -> String {
    let (chat, gateway) = (sites.chat.as_ref(), sites.gateway);
    let obeya = sites.obeya.iter().map(|o| Door {
        name: settings::view::annex::NAME,
        address: o.address,
        port: o.port,
        open: true,
        marked: false,
    });
    let doors: Vec<Door> = obeya
        .chain(annexes.iter().map(|(a, stands)| Door {
            name: a.spec.name,
            address: a.address,
            port: a.port,
            open: *stands,
            marked: true,
        }))
        .collect();
    let marked = !annexes.is_empty();
    let to = |machine: &str, port, pad| proxy(machine, port, ip, pad, marked);
    let shut =
        |programs: &[(Ipv4Addr, String)], pad| refuse_bridge(ip, prefix, programs, pad, marked);
    let guard = |pad: usize| {
        let p = " ".repeat(pad);
        doors
            .iter()
            .map(|d| format!("{p}import {}\n", d.guard()))
            .collect::<String>()
    };
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            guard(4),
            to("{labels.1}", port, 4)
        )
    };
    let mut snippet = compress_snippet();
    for d in &doors {
        let line = mark(d.name, 4, d.marked);
        snippet.push_str(&format!(
            "({}) {{\n    @{n} remote_ip {}\n{line}    respond @{n} 403\n}}\n\n",
            d.guard(),
            d.address,
            n = d.name
        ));
    }
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{snippet}{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        // An annex is let in by the door alone, on its own paths: its guard
        // here would shut those too. One with no way in is refused as any
        // other client on the bridge.
        let programs: Vec<(Ipv4Addr, String)> = doors
            .iter()
            .filter(|d| d.open)
            .map(|d| (d.address, door_paths(d.name)))
            .collect();
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
            shut(&programs, 4),
            to(CONTAINER, c.port, 4)
        ));
    }
    for d in &doors {
        // Its own site alone is open to it. Another annex's is not.
        let others: String = doors
            .iter()
            .filter(|o| o.name != d.name)
            .map(|o| format!("    import {}\n", o.guard()))
            .collect();
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{others}{}}}\n",
            d.name,
            to(d.name, d.port, 4)
        ));
    }
    let chat_factories = chat.map_or(&[][..], |c| &c.factories);
    for f in chat_factories {
        let mcp_guard = guard(8);
        // The host bridge's paths go to the workshop, behind its own door.
        // Only a factory of [workshop] has ticket pages; an annex's exception
        // is left out, as no path here is one of its own.
        let host = chat
            .filter(|c| c.factories.contains(f))
            .map_or_else(String::new, |c| {
                format!(
                    "    handle /host/* {{\n{}{}    }}\n",
                    shut(&[], 8),
                    to(CONTAINER, c.port, 8)
                )
            });
        out.push_str(&format!(
            "\nhttp://{f}.{domain} {{\n    import {COMPRESS}\n    handle /mcp {{\n        request_body {{\n            \
             max_size 64KB\n        }}\n{mcp_guard}{}    }}\n{host}    handle {{\n{}{}    }}\n}}\n",
            to(f, MCP_PORT, 8),
            guard(8),
            to(f, 8080, 8)
        ));
    }
    // Each host site is the workshop's whole, behind the same door as the
    // factory site's /host/*.
    if let Some(c) = chat.filter(|c| c.host_sites) {
        let label = settings::HOST_LABEL;
        for f in &c.factories {
            out.push_str(&format!(
                "\nhttp://{f}{label}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
                shut(&[], 4),
                to(CONTAINER, c.port, 4)
            ));
        }
    }
    // Each annex's view site is the workshop's whole, behind the same door
    // as a host site: the workshop serves the annex's embedded plugin files
    // there, read only, from the copy industry vouched for (#2528).
    if let Some(c) = chat {
        let label = settings::view::annex::VIEW_LABEL;
        for a in &sites.annex_views {
            out.push_str(&format!(
                "\nhttp://{a}{label}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
                shut(&[], 4),
                to(CONTAINER, c.port, 4)
            ));
        }
    }
    if let Some(g) = gateway {
        // A streamed answer goes on as it comes, as it does to a factory.
        let line = unmark(8, marked);
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n{}    reverse_proxy {g} {{\n        flush_interval -1\n{line}    }}\n}}\n",
            settings::GATEWAY_NAME,
            guard(4)
        ));
    }
    out
}

/// Caddy may start before Incus brings the bridge up, when it cannot bind
/// the address yet: it starts again until it can, and never gives up.
const DROPIN: &str = "# Written by industry init.\n[Unit]\nStartLimitIntervalSec=0\n\n\
[Service]\nRestart=on-failure\nRestartSec=5s\n";

fn put(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Whether the annex's container is found at the address its slot stands
/// for, isolated, pinned and filtered there. A machine that is not there, is
/// stopped or does not answer is not. The pin and the filter hold the
/// container to the address; that it has it, it says itself. So this keeps
/// the way shut while something else got the address. It proves nobody's
/// name: what an annex may do at the workshop, its key decides.
fn stands<R: Runner>(r: &R, a: &Annex) -> bool {
    let Some(service) = Service::annex(&a.spec) else {
        return false;
    };
    let held = r.machines().nic(&Target::Service(service));
    held.is_ok_and(|n| n.is_some_and(|n| n.covers(&machine::pinned(a.address))))
        && service::found_at(r, service, a.address)
}

/// How long a run waits for others that write the names. The longest is one
/// that installs Caddy: when its `apt-get` takes longer than this, the run
/// that waits gives up and has to be run again.
pub(crate) const WAIT: Duration = Duration::from_secs(10 * 60);

/// The lock the names are written under, for as long as the returned value
/// lives. Two runs at once, an annex's apply and `init` say, could else ask
/// the host in one order and write in the other, and the older answer would
/// stand: a way to the workshop for an annex that has lost its address. The
/// kernel lets go of it when the run ends, however it ends. Its file is
/// root's alone, as whoever can open it can hold it.
///
/// Each run loaded its settings before it comes here: [`unchanged`].
pub(crate) fn alone(
    l: &Layout,
    wait: Duration,
    say: &mut impl FnMut(&str),
) -> Result<Held, String> {
    let path = l.names_lock();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let lock = Lock::new().mode(0o600).refuse_links();
    let held = match lock.take(&path) {
        Err(Locked::Held(_)) => {
            say("another run writes the proxy's names; waiting for it");
            lock.wait(wait, Duration::from_millis(200)).take(&path)
        }
        taken => taken,
    };
    held.map_err(|e| match e {
        Locked::Held(path) => format!(
            "waited {} minutes for another run that writes the proxy's names, so this run did \
             not write them. Run this again when that one has ended, and leave its lock {path} \
             where it is",
            wait.as_secs() / 60
        ),
        Locked::Failed(why) => why,
    })
}

/// Refused when the settings of the checkout no longer give the names that
/// `loaded` gives. Asked under the lock: a run that loaded them, did its work
/// or waited, and then wrote what it had loaded, would take away the guard of
/// an annex that another run has written since, or give one that was taken
/// out its way back. It is refused rather than given the new ones, as what it
/// did before it came here was by the old. The suffix `domain` is not of the
/// settings but of the host's answers, which an `init` may have written since;
/// a run that writes no names gives none, and is not asked for it.
fn unchanged(l: &Layout, domain: Option<&str>, loaded: &Loaded) -> Result<(), Stop> {
    let changed = |what: &str| {
        Stop::Failed(format!(
            "{what} changed since this run read them, and now give other names for the proxy. \
             This run did not write the names; run this again"
        ))
    };
    let answers = provision::layout::load(l).map_err(Stop::Settings)?;
    if domain.is_some() && answers.is_some_and(|a| a.names.as_deref() != domain) {
        return Err(changed("init's answers"));
    }
    let now = provision::layout::load_settings(l, loaded.checkout()).map_err(|p| {
        Stop::Settings(format!(
            "the settings changed since this run read them and no longer load; this run did not \
             write the proxy's names:\n{p}"
        ))
    })?;
    let domain = domain.unwrap_or("names");
    if whole(domain, &now.settings)? == whole(domain, &loaded.settings)? {
        return Ok(());
    }
    Err(changed("the settings"))
}

/// The lock of [`alone`], once the settings are found [`unchanged`] under it.
pub(crate) fn settled(
    l: &Layout,
    domain: Option<&str>,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<Held, Stop> {
    let held = alone(l, WAIT, say).map_err(Stop::Failed)?;
    unchanged(l, domain, loaded)?;
    Ok(held)
}

/// Caddy's file for the settings alone, as if every annex's container stood:
/// all of the settings that the names come from is in it.
fn whole(domain: &str, s: &Settings) -> Result<String, Stop> {
    let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let annexes: Vec<_> = Annex::of(s, bridge.0)
        .into_iter()
        .map(|a| (a, true))
        .collect();
    let sites = Sites::of(s, bridge.0);
    Ok(caddyfile_with(domain, bridge.0, bridge.1, &sites, &annexes))
}

/// The names the settings `loaded` give, written for Caddy: the one way `init`,
/// `workshop create` and an annex's apply write them, so none opens a door
/// another would not. Whether an annex's container [`stands`] is asked here
/// each time: one that lost its filter or its address since loses its way to
/// the workshop, and that is said. The container of an annex the settings no
/// longer run, or no longer at its address, is stopped first, as its guard
/// goes with this write. One run at a time, from that question to Caddy's
/// start ([`alone`]).
pub fn write<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    let s = &loaded.settings;
    let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let sites = Sites::of(s, bridge.0);
    let _alone = settled(l, Some(domain), loaded, say)?;
    let annexes = Annex::of(s, bridge.0);
    let stopped = gone::stop(r, l, &annexes, say).map_err(Stop::Failed)?;
    let annexes: Vec<(Annex, bool)> = annexes
        .into_iter()
        .map(|a| {
            let stands = stands(r, &a);
            (a, stands)
        })
        .collect();
    for (a, _) in annexes.iter().filter(|(_, stands)| !stands) {
        let name = a.spec.name;
        say(&format!(
            "annex {name}: its container is not found at {}, isolated, pinned and filtered \
             there, so the proxy gives it no way to the workshop. Every other site refuses \
             that address, whichever machine has it",
            a.address
        ));
    }
    let text = caddyfile_with(domain, bridge.0, bridge.1, &sites, &annexes);
    let changed = put_names(r, l, &text, say).map_err(Stop::Failed)?;
    stopped.forget().map_err(Stop::Failed)?;
    Ok(changed)
}

/// Caddy installed, configured for `sites` and running. True when anything
/// changed. Only tests call this: it knows no annex but Obeya, and a host's
/// names are [`write`]'s.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    sites: &Sites,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    put_names(r, l, &caddyfile_of(domain, ip, prefix, sites), say)
}

/// Caddy installed, running, and configured by the Caddyfile `text`. True
/// when anything changed.
fn put_names<R: Runner>(
    r: &R,
    l: &Layout,
    text: &str,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let install = Step::new(
        "install Caddy",
        "apt-get",
        vec!["install".into(), "-y".into(), "-q".into(), "caddy".into()],
    )
    .unless_cmd("sh", &["-c", "command -v caddy"]);
    let installed = !r
        .ask("sh", &["-c".to_owned(), "command -v caddy".to_owned()])
        .is_ok_and(|o| o.ok());
    run_steps(r, &[install], say)?;
    // There from before the write until Caddy runs with it, so a run that ends
    // in between leaves the reload and the restart to the next one.
    let owed = l.names_lock().with_extension("restart");
    let late = owed.exists();
    put(&owed, "")?;
    let file = put(&l.root.join("etc/caddy/Caddyfile"), text)?;
    let unit = put(&l.units().join("caddy.service.d/industry.conf"), DROPIN)?;
    let mut steps = Vec::new();
    if unit || late {
        steps.push(systemctl_step(
            "systemd: read Caddy's drop-in",
            &argv_owners::systemd_argv_no_unit("daemon-reload", &[]),
        ));
    }
    if file || unit || late {
        steps.push(systemctl_step(
            "Caddy: the factories' names",
            &argv_owners::systemd_argv("restart", &[], "caddy"),
        ));
    }
    let enabled = argv_owners::systemd_argv("is-enabled", &["--quiet"], "caddy");
    steps.push(
        systemctl_step(
            "start Caddy",
            &argv_owners::systemd_argv("enable", &["--now"], "caddy"),
        )
        .unless_cmd(enabled[0], &enabled[1..]),
    );
    run_steps(r, &steps, say)?;
    std::fs::remove_file(&owed).map_err(|e| format!("{}: {e}", owed.display()))?;
    Ok(installed || file || unit || late)
}

/// A host step that runs the systemctl words its owner wrote: the first
/// word is the program, the rest its arguments.
fn systemctl_step(what: &str, words: &[&'static str]) -> Step {
    Step::new(
        what,
        words[0],
        words[1..].iter().map(|w| (*w).to_owned()).collect(),
    )
}

#[cfg(test)]
mod lock_laws {
    use super::*;

    /// A lock that is never let go ends the wait, says what holds it and
    /// what to do; a link at its path is not followed.
    #[test]
    fn a_wait_ends_and_a_link_is_refused() {
        let d = testing::TestDir::new("names-lock");
        let l = Layout::under(&d);
        let first = alone(&l, Duration::ZERO, &mut |_| ()).unwrap();
        let mut said = Vec::new();
        let why = alone(&l, Duration::ZERO, &mut |s| said.push(s.to_owned())).unwrap_err();
        assert!(why.contains("industry-names.lock"), "{why}");
        assert!(why.contains("Run this again"), "{why}");
        assert_eq!(
            said,
            ["another run writes the proxy's names; waiting for it"]
        );
        drop(first);
        std::fs::remove_file(l.names_lock()).unwrap();
        let other = d.join("other");
        std::fs::write(&other, "").unwrap();
        std::os::unix::fs::symlink(&other, l.names_lock()).unwrap();
        let why = alone(&l, Duration::ZERO, &mut |_| ()).unwrap_err();
        assert!(why.contains("not a file"), "{why}");
    }

    /// Whoever can open the lock's file can hold it, so only its owner can.
    #[test]
    fn the_locks_file_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = testing::TestDir::new("names-lock");
        let l = Layout::under(&d);
        let _held = alone(&l, Duration::ZERO, &mut |_| ()).unwrap();
        let mode = std::fs::metadata(l.names_lock())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
