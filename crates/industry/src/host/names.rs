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
//! That chat site refuses the bridge (spec `2026-11-01-chat-messages.md`,
//! "The door"): a request from a factory, a cycle's container or the
//! millwright container answers 403. Only the bridge's own address is
//! excluded, so a tailnet client, which arrives through the subnet route as
//! its own address, is unaffected. The factories' own sites and the wildcards
//! carry no such rule.

use std::net::Ipv4Addr;
use std::path::Path;

use super::layout::Layout;
use crate::chat::CONTAINER;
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

/// The MCP server's port on a factory's machine.
const MCP_PORT: u16 = 8082;

/// The chat's site refuses a client on the bridge, other than the bridge
/// itself: a factory, a cycle's container or the millwright container are on
/// the bridge, and a tailnet client is not (spec
/// `2026-11-01-chat-messages.md`, "The door").
fn refuse_bridge(ip: Ipv4Addr, pad: usize) -> String {
    let p = " ".repeat(pad);
    let octets = ip.octets();
    let net = format!(
        "{}.{}.{}.0/{}",
        octets[0],
        octets[1],
        octets[2],
        super::settings_phase::PREFIX
    );
    format!(
        "{p}@denied {{\n{p}    remote_ip {net}\n{p}    not remote_ip {ip}\n{p}}}\n\
         {p}respond @denied \"refused\" 403\n"
    )
}

/// A `reverse_proxy` to `machine` (a Caddy placeholder or a name) on
/// `port`, found by the bridge's dnsmasq, indented by `pad` spaces.
fn proxy(machine: &str, port: u16, ip: Ipv4Addr, pad: usize) -> String {
    let p = " ".repeat(pad);
    format!(
        "{p}reverse_proxy {{\n{p}    dynamic a {{\n{p}        name {machine}.incus\n{p}        \
         port {port}\n{p}        resolvers {ip}:53\n{p}    }}\n{p}}}\n"
    )
}

pub fn caddyfile(domain: &str, ip: Ipv4Addr, chat: Option<&ChatNames>) -> String {
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n{}}}\n",
            proxy("{labels.1}", port, ip, 4)
        )
    };
    let mut out = format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    );
    if let Some(c) = chat {
        out.push_str(&format!(
            "\nhttp://{}.{domain}, http://{}.{domain} {{\n{}{}}}\n",
            settings::CHAT_NAME,
            settings::INDUSTRY_NAME,
            refuse_bridge(ip, 4),
            proxy(CONTAINER, c.port, ip, 4)
        ));
        for f in &c.factories {
            out.push_str(&format!(
                "\nhttp://{f}.{domain} {{\n    handle /mcp {{\n        request_body {{\n            \
                 max_size 64KB\n        }}\n{}    }}\n    handle {{\n{}    }}\n}}\n",
                proxy(f, MCP_PORT, ip, 8),
                proxy(f, 8080, ip, 8)
            ));
        }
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
        &caddyfile(domain, ip, chat),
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
