//! The factories' names on the tailnet, with the answer `names`. The
//! tailnet sends every name under the suffix to the bridge's dnsmasq (a
//! split-DNS rule, the machine's own), which answers each with the bridge's
//! address, and Caddy there picks the factory by the name's second label
//! from the right: `<project>.<suffix>` is the dashboard on the factory's
//! port 8080, any name under it the edge router on 8081, which picks the
//! preview or the prototype by its first label. A new factory needs nothing
//! here. Plain HTTP: no authority signs a name under a made-up suffix, and
//! the tailnet is the login. Caddy binds the bridge's address only.

use std::net::Ipv4Addr;
use std::path::Path;

use super::layout::Layout;
use crate::create::{Runner, Step, run_steps};

pub fn caddyfile(domain: &str, ip: Ipv4Addr) -> String {
    let site = |pattern: &str, port: u16| {
        format!(
            "http://{pattern}.{domain} {{\n    reverse_proxy {{\n        dynamic a {{\n            \
             name {{labels.1}}.incus\n            port {port}\n            resolvers {ip}:53\n        \
             }}\n    }}\n}}\n"
        )
    };
    format!(
        "# Written by industry init: the factories' names on the tailnet.\n\
         {{\n    auto_https off\n    admin off\n    default_bind {ip}\n}}\n\n{}\n{}",
        site("*", 8080),
        site("*.*", 8081)
    )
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
    let file = put(&l.root.join("etc/caddy/Caddyfile"), &caddyfile(domain, ip))?;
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
