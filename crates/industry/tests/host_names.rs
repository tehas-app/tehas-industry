//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right, and with `[foreman]`
//! sends the chat's names to its container and each chat factory's `/mcp`
//! to that factory's MCP server. The chat's site refuses the bridge, other
//! than the bridge's own address (spec `2026-11-01-chat-messages.md`,
//! "The door", and `deploy/README.md`); no other site carries that rule.

mod common;

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use common::Host;
use industry::foreman::CONTAINER;
use industry::host::layout::Layout;
use industry::host::names::{ForemanNames, REFUSED, apply, caddyfile};
use industry::host::settings_phase::PREFIX;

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
    let c = caddyfile("tehas", bridge(), PREFIX, None, None);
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
    // The refusal is the chat's site alone, so without [foreman] there is none.
    assert!(!refuses(&c), "{c}");
}

#[test]
fn with_chat_its_names_go_to_the_container() {
    let c = caddyfile("tehas", bridge(), PREFIX, Some(&chat()), None);
    let s = site(&c, CHAT_SITE);
    assert!(s.contains(&format!("name {CONTAINER}.incus")), "{s}");
    assert_eq!(CONTAINER, "foreman");
    assert!(
        s.contains("port 8490") && s.contains("resolvers 192.0.2.1:53"),
        "{s}"
    );
    // The wildcards are still there for every other factory.
    assert!(c.contains("http://*.tehas {") && c.contains("http://*.*.tehas {"));
}

/// The bridge's address, `[gateway] listen`, which is the address the refusal
/// excludes.
fn bridge() -> Ipv4Addr {
    "192.0.2.1".parse().unwrap()
}

/// The bridge's network: `bridge()`'s address with the bridge's prefix.
fn bridge_net() -> Ipv4Addr {
    "192.0.2.0".parse().unwrap()
}

/// Whether `s` carries the bridge refusal.
fn refuses(s: &str) -> bool {
    s.contains("@denied") || s.contains("403")
}

/// A client on the tailnet: outside the bridge, reached through the subnet
/// route, so the rule must not refuse it. (The tailnet's own range cannot
/// appear in a tracked file; RFC 5737 stands in for it.)
const TAILNET_CLIENT: &str = "203.0.113.9";

/// Whether `a` sits in `net`'s `/prefix`.
fn on(a: Ipv4Addr, net: Ipv4Addr, prefix: u8) -> bool {
    let mask = !(u32::MAX >> u32::from(prefix));
    u32::from(a) & mask == u32::from(net) & mask
}

fn chat() -> ForemanNames {
    ForemanNames {
        port: 8490,
        factories: vec!["acme-web".into(), "acme-api".into()],
    }
}

/// The chat's two names, as one site header.
const CHAT_SITE: &str = "http://chat.tehas, http://industry.tehas {";

/// The site block that starts with `head`, up to the next site: complete,
/// so a negative assertion on it means the site lacks the rule.
fn site<'a>(c: &'a str, head: &str) -> &'a str {
    let start = c
        .find(head)
        .unwrap_or_else(|| panic!("no {head:?} in\n{c}"));
    let rest = &c[start..];
    // The next site begins at a line that is exactly `http://`.
    let end = rest[1..].find("\nhttp://").map_or(rest.len(), |i| i + 1);
    let s = &rest[..end].trim_end_matches('\n');
    assert!(s.ends_with("\n}"), "truncated site for {head:?}:\n{c}");
    assert_eq!(
        s.matches('{').count(),
        s.matches('}').count(),
        "unbalanced site for {head:?}:\n{c}"
    );
    s
}

#[test]
fn the_chats_site_refuses_the_bridge_except_its_own_address() {
    let c = caddyfile("tehas", bridge(), PREFIX, Some(&chat()), None);
    let s = site(&c, CHAT_SITE);
    // Both names are one site, so the rule is written once, in full, and
    // ahead of the proxy: a respond after it would never be reached.
    assert_eq!(s.matches("@denied {").count(), 1, "{s}");
    assert_eq!(s.matches("respond @denied").count(), 1, "{s}");
    assert!(
        s.contains(&format!(
            "@denied {{\n        remote_ip {}/{PREFIX}\n        not remote_ip {}\n    }}\n    \
             respond @denied \"{REFUSED}\" 403",
            bridge_net(),
            bridge()
        )),
        "{s}"
    );
    assert!(
        s.find("@denied {").unwrap() < s.find("reverse_proxy").unwrap(),
        "{s}"
    );
    // A tailnet client arrives as its own address through the subnet route,
    // so it is on no range the rule refuses.
    let client: Ipv4Addr = TAILNET_CLIENT.parse().unwrap();
    assert!(!on(client, bridge_net(), PREFIX), "{client} is refused");
    assert!(
        on("192.0.2.77".parse().unwrap(), bridge_net(), PREFIX),
        "a factory on the bridge is not refused"
    );
}

#[test]
fn no_other_site_refuses_the_bridge() {
    let c = caddyfile("tehas", bridge(), PREFIX, Some(&chat()), None);
    // The chat's site does carry the rule, so the negatives below mean something.
    assert!(refuses(site(&c, CHAT_SITE)), "{c}");
    for head in ["http://*.tehas {", "http://*.*.tehas {"] {
        let s = site(&c, head);
        assert!(!refuses(s), "{head}");
    }
    for f in &chat().factories {
        let s = site(&c, &format!("http://{f}.tehas {{"));
        assert!(!refuses(s), "{f}");
    }
}

#[test]
fn the_refused_network_is_the_bridge_prefix() {
    // The mask Caddy refuses is the one the bridge is built with, and a
    // different prefix shows up in the generated text.
    assert_eq!(PREFIX, 24);
    let c = caddyfile("tehas", bridge(), PREFIX, Some(&chat()), None);
    let s = site(&c, CHAT_SITE);
    assert!(
        s.contains(&format!("remote_ip {}/{}", bridge_net(), PREFIX)),
        "{s}"
    );
    let c = caddyfile("tehas", bridge(), 16, Some(&chat()), None);
    let s = site(&c, CHAT_SITE);
    assert!(s.contains("remote_ip 192.0.0.0/16"), "{s}");
    assert!(!s.contains("/24"), "{s}");
}

#[test]
fn with_chat_each_of_its_factories_sends_mcp_to_8082() {
    let c = caddyfile("tehas", bridge(), PREFIX, Some(&chat()), None);
    for f in &chat().factories {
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
    // A factory not in [foreman] keeps only the wildcard: no /mcp for it.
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
    let ip = bridge();
    assert!(apply(&h, &l, "tehas", (ip, PREFIX), None, None, &mut |_| {}).unwrap());
    assert!(h.ran("apt-get install -y -q caddy"));
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
    assert!(h.ran("systemctl enable --now caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://*.tehas"));
    let dropin = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    assert!(dropin.contains("StartLimitIntervalSec=0") && dropin.contains("Restart=on-failure"));

    let h = Host::default();
    assert!(!apply(&h, &l, "tehas", (ip, PREFIX), None, None, &mut |_| {}).unwrap());
    assert!(!h.ran("systemctl restart caddy") && !h.ran("apt-get") && !h.ran("systemctl enable"));

    // [foreman] added: the file changes and Caddy is restarted for it.
    let h = Host::default();
    assert!(
        apply(
            &h,
            &l,
            "tehas",
            (ip, PREFIX),
            Some(&chat()),
            None,
            &mut |_| {}
        )
        .unwrap()
    );
    assert!(h.ran("systemctl restart caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://chat.tehas, http://industry.tehas {"));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_refused_network_follows_the_prefix() {
    let ip: Ipv4Addr = "198.51.100.77".parse().unwrap();
    for (prefix, net) in [
        (24, "198.51.100.0/24"),
        (16, "198.51.0.0/16"),
        (20, "198.51.96.0/20"),
        (28, "198.51.100.64/28"),
    ] {
        let s = site(
            &caddyfile("tehas", ip, prefix, Some(&chat()), None),
            CHAT_SITE,
        )
        .to_owned();
        assert!(s.contains(&format!("remote_ip {net}\n")), "{prefix}: {s}");
        assert!(s.contains("not remote_ip 198.51.100.77\n"), "{prefix}: {s}");
    }
}

#[test]
fn the_gateway_has_a_name_only_when_someone_is_to_call_it() {
    let ip = "192.0.2.1".parse().unwrap();
    let without = caddyfile("tehas", ip, PREFIX, None, None);
    assert!(!without.contains("gateway.tehas"), "{without}");
    let with = caddyfile(
        "tehas",
        ip,
        PREFIX,
        None,
        Some("192.0.2.1:8480".parse().unwrap()),
    );
    let g = site(&with, "http://gateway.tehas {");
    assert!(g.contains("reverse_proxy 192.0.2.1:8480"), "{g}");
    // The door is the chat's alone: people on the tailnet call the gateway.
    assert!(!refuses(g), "{g}");
    assert!(
        g.contains("flush_interval -1"),
        "streams go on as they come: {g}"
    );
    assert!(
        with.contains("default_bind 192.0.2.1"),
        "the bridge's address only"
    );
}
