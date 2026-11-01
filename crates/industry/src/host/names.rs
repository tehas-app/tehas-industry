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
//! With `[chat]` (spec `2026-10-29-millwright-chat.md`, "The name"),
//! `chat.<suffix>` and `industry.<suffix>` go to the chat's container on
//! `[chat] listen`'s port, and each factory named in `[chat]` gets a site of
//! its own that sends `/mcp` to the factory's MCP server on 8082 (tehas
//! `host/docs/mcp-server.md`, "Switching it on", step 4) and the rest to its
//! dashboard. Caddy takes an exact name over a wildcard, which is why the
//! settings refuse a factory called `chat` or `industry`.
//!
//! With `[concierge]` (spec `2026-10-30-concierge.md`, "The name"),
//! `concierge.<suffix>` goes to its own container on `[concierge] listen`'s
//! port, and each managed factory gets the same site of its own, once
//! whether it is in `[chat]` too or not.
//!
//! The concierge must reach Caddy for `/mcp`, and the chat and the dashboards
//! have no login: on the bridge, the name is all that picks them. So every
//! other site answers its one fixed address, pinned on its container and
//! filtered there, with 403. Port isolation does not help here, as it stops
//! only the way between containers. Its own site takes `address_header` from
//! the peer, as the proxy in front does on the public way in: a client's own
//! value would let it pick the address its rates count under.

use std::net::Ipv4Addr;
use std::path::Path;

use super::layout::Layout;
use super::settings_phase::concierge_address;
use crate::chat::CONTAINER;
use crate::concierge::CONTAINER as CONCIERGE_CONTAINER;
use crate::create::{Runner, Step, run_steps};

/// What the names need of `[chat]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatNames {
    /// The port of `[chat] listen`, in the chat's container.
    pub port: u16,
    /// The factories with a session, whose MCP server the chat reads.
    pub factories: Vec<String>,
}

impl From<&settings::Chat> for ChatNames {
    fn from(c: &settings::Chat) -> Self {
        Self {
            port: c.listen.port(),
            factories: c.factories.clone(),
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

/// The MCP server's port on a factory's machine.
const MCP_PORT: u16 = 8082;

/// The snippet that shuts a site to the concierge.
const GUARD: &str = "not_the_concierge";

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

pub fn caddyfile(
    domain: &str,
    ip: Ipv4Addr,
    chat: Option<&ChatNames>,
    concierge: Option<&ConciergeNames>,
) -> String {
    let guard = |pad: usize| match concierge {
        Some(_) => format!("{}import {GUARD}\n", " ".repeat(pad)),
        None => String::new(),
    };
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n{}{}}}\n",
            guard(4),
            proxy("{labels.1}", port, ip, 4)
        )
    };
    let snippet = concierge.map_or_else(String::new, |c| {
        format!(
            "({GUARD}) {{\n    @concierge remote_ip {}\n    respond @concierge 403\n}}\n\n",
            c.address
        )
    });
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{snippet}{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n{}{}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
            guard(4),
            proxy(CONTAINER, c.port, ip, 4)
        ));
    }
    if let Some(c) = concierge {
        let peer = [format!("header_up {} {{remote_host}}", c.address_header)];
        out.push_str(&format!(
            "\nhttp://{}.{domain} {{\n{}}}\n",
            settings::CONCIERGE,
            proxy_with(CONCIERGE_CONTAINER, c.port, ip, 4, &peer)
        ));
    }
    let chat_factories = chat.map_or(&[][..], |c| &c.factories);
    let concierge_factories = concierge.map_or(&[][..], |c| &c.factories);
    let only_concierge = concierge_factories
        .iter()
        .filter(|f| !chat_factories.contains(f));
    for f in chat_factories.iter().chain(only_concierge) {
        let mcp_guard = if concierge_factories.contains(f) {
            String::new()
        } else {
            guard(8)
        };
        out.push_str(&format!(
            "\nhttp://{f}.{domain} {{\n    handle /mcp {{\n        request_body {{\n            \
             max_size 64KB\n        }}\n{mcp_guard}{}    }}\n    handle {{\n{}{}    }}\n}}\n",
            proxy(f, MCP_PORT, ip, 8),
            guard(8),
            proxy(f, 8080, ip, 8)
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

/// Caddy installed, configured and running. True when anything changed.
pub fn apply<R: Runner>(
    r: &R,
    l: &Layout,
    domain: &str,
    ip: Ipv4Addr,
    chat: Option<&ChatNames>,
    concierge: Option<&ConciergeNames>,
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
        &caddyfile(domain, ip, chat, concierge),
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
