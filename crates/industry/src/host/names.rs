//! The factories' names on the tailnet, with the answer `names`. The
//! tailnet sends every name under the suffix to the bridge's dnsmasq (a
//! split-DNS rule, the machine's own), which answers each with the bridge's
//! address, and Caddy there picks the factory by the name's second label
//! from the right: `<project>.<suffix>` is the dashboard on the factory's
//! port 8080, any name under it the edge router on 8081, which picks the
//! preview or the prototype by its first label. A new factory needs nothing
//! here. Plain HTTP: no authority signs a name under a made-up suffix, and
//! the tailnet is the login. Caddy binds the bridge's address only.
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
//! With `[concierge]` (spec `2026-10-30-concierge.md`, "The name"),
//! `concierge.<suffix>` goes to its own container on `[concierge] listen`'s
//! port, and each managed factory gets the same site of its own, once
//! whether it is in `[workshop]` too or not. One only under `[concierge]`
//! has no ticket pages, so its site has no `/host/*`.
//!
//! With `[wizard]` (spec `2026-11-06-ticket-wizard.md`), `wizard.<suffix>`
//! goes to its own container on `[wizard] listen`'s port. The wizard reaches
//! the workshop through Caddy, as the landing site: the workshop's site lets the
//! wizard's one fixed address in on `/wizard/*` and nothing else, and every
//! other site answers that address with 403, as it does the concierge's.
//!
//! With `[obeya]` (tehas-obeya's spec `2026-11-18-obeya.md`), the same holds
//! for Obeya: `obeya.<suffix>` goes to its own container on `[obeya]
//! listen`'s port, the workshop's site lets Obeya's one fixed address in on
//! `/obeya/*` alone, and every other site answers that address with 403.
//!
//! Every site but the gateway's sends pages, scripts, styles and JSON
//! compressed to a client that asks for it; a stream goes out as it is.
//! The gateway's answers are for a factory's harness, not a browser.
//!
//! The concierge must reach Caddy for `/mcp`, and the dashboards have no
//! login: on the bridge, the name is all that picks them. So every other
//! site answers its one fixed address, pinned on its container and filtered
//! there, with 403. Port isolation does not help here, as it stops only the
//! way between containers. Its own site takes `address_header` from the
//! peer, as the proxy in front does on the public way in: a client's own
//! value would let it pick the address its rates count under.

use std::net::Ipv4Addr;
use std::path::Path;

use crate::concierge::CONTAINER as CONCIERGE_CONTAINER;
use crate::workshop::CONTAINER;
use provision::create::{Runner, Step, run_steps};
use provision::layout::Layout;
use settings::bridge::{concierge_address, obeya_address, wizard_address};

/// What the names need of `[workshop]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopNames {
    /// The port of `[workshop] listen`, in the workshop's container.
    pub port: u16,
    /// The factories with a session, whose MCP server the workshop reads.
    pub factories: Vec<String>,
    /// Whether each factory has a host site, `<factory>-host`: with
    /// `[workshop] url`, where the sign-in sends people back.
    pub host_sites: bool,
}

impl From<&settings::Workshop> for WorkshopNames {
    fn from(c: &settings::Workshop) -> Self {
        Self {
            port: c.listen.port(),
            factories: c.factories.clone(),
            host_sites: c.url.is_some(),
        }
    }
}

/// What the names need of `[concierge]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConciergeNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The header the service reads a visitor's address from.
    pub address_header: String,
    /// The port of `[concierge] listen`, in the concierge's container.
    pub port: u16,
    /// The managed factories, whose MCP server the concierge reads here. One
    /// that is not managed is served on a host of its own.
    pub factories: Vec<String>,
}

impl ConciergeNames {
    /// `c`'s names on the bridge at `bridge`.
    pub fn new(c: &settings::Concierge, bridge: Ipv4Addr) -> Self {
        Self {
            address: concierge_address(bridge),
            address_header: c.address_header.clone(),
            port: c.listen.port(),
            factories: c
                .factories
                .iter()
                .filter(|(_, f)| f.managed)
                .map(|(name, _)| name.clone())
                .collect(),
        }
    }
}

/// What the names need of `[wizard]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[wizard] listen`, in the wizard's container.
    pub port: u16,
}

impl WizardNames {
    /// `w`'s names on the bridge at `bridge`.
    pub fn new(w: &settings::Wizard, bridge: Ipv4Addr) -> Self {
        Self {
            address: wizard_address(bridge),
            port: w.listen.port(),
        }
    }
}

/// What the names need of `[obeya]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObeyaNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[obeya] listen`, in Obeya's container.
    pub port: u16,
}

impl ObeyaNames {
    /// `o`'s names on the bridge at `bridge`.
    pub fn new(o: &settings::Obeya, bridge: Ipv4Addr) -> Self {
        Self {
            address: obeya_address(bridge),
            port: o.listen.port(),
        }
    }
}

/// The sites besides the factories' wildcards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sites {
    pub chat: Option<WorkshopNames>,
    pub concierge: Option<ConciergeNames>,
    /// See [`gateway_site`].
    pub gateway: Option<std::net::SocketAddr>,
    pub wizard: Option<WizardNames>,
    pub obeya: Option<ObeyaNames>,
}

impl Sites {
    /// The sites the settings `s` name, on the bridge at `bridge`. One list
    /// for every writer of the Caddyfile, so none drops a site another wrote.
    pub fn of(s: &settings::Settings, bridge: Ipv4Addr) -> Self {
        Self {
            chat: s.workshop.as_ref().map(WorkshopNames::from),
            concierge: s.concierge.as_ref().map(|c| ConciergeNames::new(c, bridge)),
            gateway: gateway_site(s),
            wizard: s.wizard.as_ref().map(|w| WizardNames::new(w, bridge)),
            obeya: s.obeya.as_ref().map(|o| ObeyaNames::new(o, bridge)),
        }
    }
}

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
/// the wizard's on `/wizard/...`, Obeya's on `/obeya/...`. A regular
/// expression, as Caddy's `path` matcher ignores case and would let
/// `/WIZARD/` through too. Caddy matches the cleaned path, so `/wizard/../x`
/// is `/x` and refused.
fn refuse_bridge(ip: Ipv4Addr, prefix: u8, programs: &[(Ipv4Addr, &str)], pad: usize) -> String {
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
    format!(
        "{p}@denied {{\n{p}    remote_ip {net}/{prefix}\n{p}    not remote_ip {ip}\n{exceptions}{p}}}\n\
         {p}respond @denied \"{REFUSED}\" 403\n"
    )
}

/// What of the workshop's the wizard calls (`crates/wizard/src/workshop.rs`), as
/// Caddy's `path_regexp`, which is case-sensitive.
pub const WIZARD_PATHS: &str = "^/wizard/";
/// What of the workshop's Obeya calls, the same way.
pub const OBEYA_PATHS: &str = "^/obeya/";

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

/// The snippet that shuts a site to the concierge.
const GUARD: &str = "not_the_concierge";
/// The snippet that shuts a site to the wizard.
const WIZARD_GUARD: &str = "not_the_wizard";
/// The snippet that shuts a site to Obeya.
const OBEYA_GUARD: &str = "not_the_obeya";

/// A `reverse_proxy` to `machine` (a Caddy placeholder or a name) on
/// `port`, found by the bridge's dnsmasq, indented by `pad` spaces, with
/// `extra` lines inside it.
fn proxy_with(machine: &str, port: u16, ip: Ipv4Addr, pad: usize, extra: &[String]) -> String {
    let p = " ".repeat(pad);
    let extra: String = extra.iter().map(|l| format!("{p}    {l}\n")).collect();
    format!(
        "{p}reverse_proxy {{\n{p}    dynamic a {{\n{p}        name {machine}.incus\n{p}        \
         port {port}\n{p}        resolvers {ip}:53\n{p}    }}\n{extra}{p}}}\n"
    )
}

fn proxy(machine: &str, port: u16, ip: Ipv4Addr, pad: usize) -> String {
    proxy_with(machine, port, ip, pad, &[])
}

/// `gateway` is `[gateway] listen` when the settings name a person, so the
/// gateway has a name on the tailnet only when someone is to call it there.
pub fn caddyfile(
    domain: &str,
    ip: Ipv4Addr,
    prefix: u8,
    chat: Option<&WorkshopNames>,
    concierge: Option<&ConciergeNames>,
    gateway: Option<std::net::SocketAddr>,
) -> String {
    caddyfile_of(
        domain,
        ip,
        prefix,
        &Sites {
            chat: chat.cloned(),
            concierge: concierge.cloned(),
            gateway,
            wizard: None,
            obeya: None,
        },
    )
}

/// The Caddyfile of `sites`.
pub fn caddyfile_of(domain: &str, ip: Ipv4Addr, prefix: u8, sites: &Sites) -> String {
    let (chat, concierge, gateway) = (sites.chat.as_ref(), sites.concierge.as_ref(), sites.gateway);
    let wizard = sites.wizard.as_ref();
    let obeya = sites.obeya.as_ref();
    let guard_of = |pad: usize, concierge_too: bool| {
        let p = " ".repeat(pad);
        let mut out = String::new();
        if concierge_too && concierge.is_some() {
            out.push_str(&format!("{p}import {GUARD}\n"));
        }
        if wizard.is_some() {
            out.push_str(&format!("{p}import {WIZARD_GUARD}\n"));
        }
        if obeya.is_some() {
            out.push_str(&format!("{p}import {OBEYA_GUARD}\n"));
        }
        out
    };
    // On a program's own site, the guards of the others.
    let others = |me: &str| {
        let mut out = String::new();
        if concierge.is_some() {
            out.push_str(&format!("    import {GUARD}\n"));
        }
        if wizard.is_some() && me != WIZARD_GUARD {
            out.push_str(&format!("    import {WIZARD_GUARD}\n"));
        }
        if obeya.is_some() && me != OBEYA_GUARD {
            out.push_str(&format!("    import {OBEYA_GUARD}\n"));
        }
        out
    };
    let guard = |pad: usize| guard_of(pad, true);
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            guard(4),
            proxy("{labels.1}", port, ip, 4)
        )
    };
    let mut snippet = compress_snippet();
    if let Some(c) = concierge {
        snippet.push_str(&format!(
            "({GUARD}) {{\n    @concierge remote_ip {}\n    respond @concierge 403\n}}\n\n",
            c.address
        ));
    }
    if let Some(w) = wizard {
        snippet.push_str(&format!(
            "({WIZARD_GUARD}) {{\n    @wizard remote_ip {}\n    respond @wizard 403\n}}\n\n",
            w.address
        ));
    }
    if let Some(o) = obeya {
        snippet.push_str(&format!(
            "({OBEYA_GUARD}) {{\n    @obeya remote_ip {}\n    respond @obeya 403\n}}\n\n",
            o.address
        ));
    }
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{snippet}{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        // The wizard and Obeya are let in by the door alone, each on its own
        // paths: their guards here would shut those too.
        let programs: Vec<(Ipv4Addr, &str)> = wizard
            .map(|w| (w.address, WIZARD_PATHS))
            .into_iter()
            .chain(obeya.map(|o| (o.address, OBEYA_PATHS)))
            .collect();
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n    import {COMPRESS}\n{}{}{}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
            refuse_bridge(ip, prefix, &programs, 4),
            match concierge {
                Some(_) => format!("    import {GUARD}\n"),
                None => String::new(),
            },
            proxy(CONTAINER, c.port, ip, 4)
        ));
    }
    if let Some(c) = concierge {
        let peer = [format!("header_up {} {{remote_host}}", c.address_header)];
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            settings::CONCIERGE,
            guard_of(4, false),
            proxy_with(CONCIERGE_CONTAINER, c.port, ip, 4, &peer)
        ));
    }
    if let Some(w) = wizard {
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            settings::WIZARD_NAME,
            others(WIZARD_GUARD),
            proxy(crate::wizard::CONTAINER, w.port, ip, 4)
        ));
    }
    if let Some(o) = obeya {
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n    import {COMPRESS}\n{}{}}}\n",
            settings::OBEYA_NAME,
            others(OBEYA_GUARD),
            proxy(settings::OBEYA_NAME, o.port, ip, 4)
        ));
    }
    let chat_factories = chat.map_or(&[][..], |c| &c.factories);
    let concierge_factories = concierge.map_or(&[][..], |c| &c.factories);
    let only_concierge = concierge_factories
        .iter()
        .filter(|f| !chat_factories.contains(f));
    for f in chat_factories.iter().chain(only_concierge) {
        let mcp_guard = guard_of(8, !concierge_factories.contains(f));
        // The host bridge's paths go to the workshop, behind its own door.
        // Only a factory of [workshop] has ticket pages; the wizard's
        // exception is left out, as no path here is one of its own.
        let host = chat
            .filter(|c| c.factories.contains(f))
            .map_or_else(String::new, |c| {
                format!(
                    "    handle /host/* {{\n{}{}{}    }}\n",
                    refuse_bridge(ip, prefix, &[], 8),
                    match concierge {
                        Some(_) => format!("        import {GUARD}\n"),
                        None => String::new(),
                    },
                    proxy(CONTAINER, c.port, ip, 8)
                )
            });
        out.push_str(&format!(
            "\nhttp://{f}.{domain} {{\n    import {COMPRESS}\n    handle /mcp {{\n        request_body {{\n            \
             max_size 64KB\n        }}\n{mcp_guard}{}    }}\n{host}    handle {{\n{}{}    }}\n}}\n",
            proxy(f, MCP_PORT, ip, 8),
            guard(8),
            proxy(f, 8080, ip, 8)
        ));
    }
    // Each host site is the workshop's whole, behind the same door as the
    // factory site's /host/*.
    if let Some(c) = chat.filter(|c| c.host_sites) {
        let label = settings::HOST_LABEL;
        for f in &c.factories {
            out.push_str(&format!(
                "\nhttp://{f}{label}.{domain} {{\n    import {COMPRESS}\n{}{}{}}}\n",
                refuse_bridge(ip, prefix, &[], 4),
                match concierge {
                    Some(_) => format!("    import {GUARD}\n"),
                    None => String::new(),
                },
                proxy(CONTAINER, c.port, ip, 4)
            ));
        }
    }
    if let Some(g) = gateway {
        // A streamed answer goes on as it comes, as it does to a factory.
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n{}    reverse_proxy {g} {{\n        flush_interval -1\n    }}\n}}\n",
            settings::GATEWAY_NAME,
            guard(4)
        ));
    }
    out
}

/// The gateway's address for its tailnet name: there is one only when the
/// settings name a person and run a gateway.
pub fn gateway_site(s: &settings::Settings) -> Option<std::net::SocketAddr> {
    if s.developers.is_empty() {
        return None;
    }
    s.gateway.as_ref().map(|g| g.listen)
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

/// Caddy installed, configured and running. True when anything changed.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    (ip, prefix): (Ipv4Addr, u8),
    sites: &Sites,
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
    let file = put(
        &l.root.join("etc/caddy/Caddyfile"),
        &caddyfile_of(domain, ip, prefix, sites),
    )?;
    let unit = put(&l.units().join("caddy.service.d/industry.conf"), DROPIN)?;
    let mut steps = Vec::new();
    if unit {
        steps.push(Step::new(
            "systemd: read Caddy's drop-in",
            "systemctl",
            vec!["daemon-reload".into()],
        ));
    }
    if file || unit {
        steps.push(Step::new(
            "Caddy: the factories' names",
            "systemctl",
            vec!["restart".into(), "caddy".into()],
        ));
    }
    steps.push(
        Step::new(
            "start Caddy",
            "systemctl",
            vec!["enable".into(), "--now".into(), "caddy".into()],
        )
        .unless_cmd("systemctl", &["is-enabled", "--quiet", "caddy"]),
    );
    run_steps(r, &steps, say)?;
    Ok(installed || file || unit)
}
