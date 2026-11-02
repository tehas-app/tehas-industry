//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right, and with `[chat]`
//! sends the chat's names to its container and each chat factory's `/mcp`
//! to that factory's MCP server. The chat's site refuses the bridge, other
//! than the bridge's own address (spec `2026-11-01-chat-messages.md`,
//! "The door"); no other site carries that rule.

mod common;

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use common::Host;
use industry::chat::CONTAINER;
use industry::host::layout::Layout;
use industry::host::names::{ChatNames, apply, caddyfile};

fn root() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let r = std::env::temp_dir().join(format!(
        "industry-names-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&r);
    r
}

#[test]
fn the_caddyfile_routes_dashboards_and_edges_by_name() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), None);
    assert!(c.contains("default_bind 192.0.2.1"), "{c}");
    assert!(c.contains("auto_https off") && c.contains("admin off"));
    let dash = c.find("http://*.tehas {").unwrap();
    let edge = c.find("http://*.*.tehas {").unwrap();
    assert!(c[dash..edge].contains("port 8080") && c[edge..].contains("port 8081"));
    assert_eq!(c.matches("name {labels.1}.incus").count(), 2);
    assert_eq!(c.matches("resolvers 192.0.2.1:53").count(), 2);
    assert!(
        !c.contains("chat.tehas") && !c.contains("industry.tehas"),
        "{c}"
    );
    assert!(!c.contains("/mcp") && !c.contains("8082"), "{c}");
    // The refusal is the chat's site alone, so without [chat] there is none.
    assert!(!c.contains("@denied") && !c.contains("403"), "{c}");
}

fn chat() -> ChatNames {
    ChatNames {
        port: 8490,
        factories: vec!["acme-web".into(), "acme-api".into()],
    }
}

/// The site block that starts with `head`, up to the next site.
fn site<'a>(c: &'a str, head: &str) -> &'a str {
    let start = c
        .find(head)
        .unwrap_or_else(|| panic!("no {head:?} in\n{c}"));
    let rest = &c[start..];
    let end = rest[1..].find("\nhttp://").map_or(rest.len(), |i| i + 1);
    &rest[..end]
}

#[test]
fn with_chat_its_names_go_to_the_container() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()));
    let s = site(&c, "http://chat.tehas, http://industry.tehas {");
    assert!(s.contains(&format!("name {CONTAINER}.incus")), "{s}");
    assert_eq!(CONTAINER, "millwright");
    assert!(
        s.contains("port 8490") && s.contains("resolvers 192.0.2.1:53"),
        "{s}"
    );
    // The wildcards are still there for every other factory.
    assert!(c.contains("http://*.tehas {") && c.contains("http://*.*.tehas {"));
}

#[test]
fn the_chats_site_refuses_the_bridge_except_its_own_address() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()));
    let s = site(&c, "http://chat.tehas, http://industry.tehas {");
    // Both names are one site, so the rule is written once for the site.
    assert_eq!(s.matches("@denied {").count(), 1, "{s}");
    assert!(s.contains("remote_ip 192.0.2.0/24"), "{s}");
    assert!(s.contains("not remote_ip 192.0.2.1"), "{s}");
    assert!(s.contains("respond @denied \"refused\" 403"), "{s}");
    // A tailnet client arrives as its own address through the subnet route,
    // so it is on no range the rule refuses. (The tailnet's own range cannot
    // appear in a tracked file; 203.0.113.0/24 stands in for it.)
    let client: Ipv4Addr = "203.0.113.9".parse().unwrap();
    let net: Ipv4Addr = "192.0.2.0".parse().unwrap();
    let mask: u32 = u32::MAX << (32 - u32::from(industry::host::settings_phase::PREFIX));
    let (client, net) = (u32::from(client), u32::from(net));
    assert_ne!(client & mask, net & mask, "{client} is on the bridge");
    assert_eq!(u32::from(Ipv4Addr::new(192, 0, 2, 77)) & mask, net & mask);
}
#[test]
fn no_other_site_refuses_the_bridge() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()));
    for head in ["http://*.tehas {", "http://*.*.tehas {"] {
        let s = site(&c, head);
        assert!(!s.contains("@denied") && !s.contains("403"), "{s}");
    }
    for f in ["acme-web", "acme-api"] {
        let s = site(&c, &format!("http://{f}.tehas {{"));
        assert!(!s.contains("@denied") && !s.contains("403"), "{s}");
    }
}

#[test]
fn with_chat_each_of_its_factories_sends_mcp_to_8082() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()));
    for f in ["acme-web", "acme-api"] {
        let s = site(&c, &format!("http://{f}.tehas {{"));
        let mcp = s.find("handle /mcp {").unwrap_or_else(|| panic!("{s}"));
        let rest = s[mcp..].find("handle {").unwrap_or_else(|| panic!("{s}")) + mcp;
        let (mcp, rest) = (&s[mcp..rest], &s[rest..]);
        assert!(
            mcp.contains("request_body {") && mcp.contains("max_size 64KB"),
            "{mcp}"
        );
        assert!(mcp.contains(&format!("name {f}.incus")) && mcp.contains("port 8082"));
        // Its own site wins over the wildcard, so it serves the dashboard too.
        assert!(rest.contains(&format!("name {f}.incus")) && rest.contains("port 8080"));
        assert!(!rest.contains("8082"), "{rest}");
    }
    // A factory not in [chat] keeps only the wildcard: no /mcp for it.
    assert_eq!(c.matches("handle /mcp {").count(), 2, "{c}");
}

#[test]
fn chat_and_industry_cannot_be_factories() {
    // The chat's names are exact sites; a factory under either would be
    // shadowed. The settings refuse both names (settings tests,
    // chat_and_industry_are_not_factory_names); this keeps the names here
    // and there the same.
    assert_eq!(settings::CHAT_NAME, "chat");
    assert_eq!(settings::INDUSTRY_NAME, "industry");
}

#[test]
fn apply_installs_caddy_and_twice_changes_nothing() {
    let r = root();
    let l = Layout::under(&r);
    let h = Host::default();
    h.answer("sh -c command -v caddy", 1, "");
    h.answer("systemctl is-enabled --quiet caddy", 1, "");
    let ip = "192.0.2.1".parse().unwrap();
    assert!(apply(&h, &l, "tehas", ip, None, &mut |_| {}).unwrap());
    assert!(h.ran("apt-get install -y -q caddy"));
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
    assert!(h.ran("systemctl enable --now caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://*.tehas"));
    let dropin = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    assert!(dropin.contains("StartLimitIntervalSec=0") && dropin.contains("Restart=on-failure"));

    let h = Host::default();
    assert!(!apply(&h, &l, "tehas", ip, None, &mut |_| {}).unwrap());
    assert!(!h.ran("systemctl restart caddy") && !h.ran("apt-get") && !h.ran("systemctl enable"));

    // [chat] added: the file changes and Caddy is restarted for it.
    let h = Host::default();
    assert!(apply(&h, &l, "tehas", ip, Some(&chat()), &mut |_| {}).unwrap());
    assert!(h.ran("systemctl restart caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://chat.tehas, http://industry.tehas {"));
    std::fs::remove_dir_all(r).unwrap();
}
