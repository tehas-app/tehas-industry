//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right, and with `[chat]`
//! sends the chat's names to its container and each chat factory's `/mcp`
//! to that factory's MCP server.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use common::Host;
use industry::chat::CONTAINER;
use industry::host::layout::Layout;
use industry::host::names::{ChatNames, ConciergeNames, apply, caddyfile};
use industry::host::settings_phase::concierge_address;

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
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), None, None);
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
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()), None);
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
fn with_chat_each_of_its_factories_sends_mcp_to_8082() {
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap(), Some(&chat()), None);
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

/// Where the concierge is kept out.
const GUARD: &str = "import not_the_concierge";

fn concierge() -> ConciergeNames {
    ConciergeNames {
        address: "192.0.2.254".parse().unwrap(),
        address_header: "cf-connecting-ip".to_owned(),
        port: 8491,
        factories: vec!["acme-web".into(), "acme-site".into()],
    }
}

fn ip() -> std::net::Ipv4Addr {
    "192.0.2.1".parse().unwrap()
}

#[test]
fn concierge_has_its_name() {
    let c = caddyfile("tehas", ip(), None, Some(&concierge()));
    let s = site(&c, "http://concierge.tehas {");
    assert!(s.contains("name concierge.incus"), "{s}");
    assert!(s.contains("port 8491") && s.contains("resolvers 192.0.2.1:53"));
    assert!(
        !s.contains("/mcp"),
        "the service's own name has no /mcp: {s}"
    );
    assert_eq!(settings::CONCIERGE, "concierge");
    assert!(c.contains("http://*.tehas {") && c.contains("http://*.*.tehas {"));
    assert!(!c.contains("chat.tehas"), "no [chat], no chat's name: {c}");
}

#[test]
fn managed_factory_gets_mcp_once() {
    let chat = ChatNames {
        port: 8490,
        factories: vec!["acme-web".into(), "acme-api".into()],
    };
    let c = caddyfile("tehas", ip(), Some(&chat), Some(&concierge()));
    for f in ["acme-web", "acme-api", "acme-site"] {
        let head = format!("http://{f}.tehas {{");
        assert_eq!(c.matches(&head).count(), 1, "{f}: {c}");
        let s = site(&c, &head);
        assert_eq!(s.matches("handle /mcp {").count(), 1, "{s}");
        assert!(s.contains(&format!("name {f}.incus")) && s.contains("port 8082"));
    }
    assert_eq!(c.matches("handle /mcp {").count(), 3, "{c}");
}

fn concierge_settings() -> settings::Concierge {
    let factory = |managed| settings::ConciergeFactory {
        repo: "acme/web".into(),
        dashboard: "https://acme.example.org".into(),
        mcp_url: "https://acme.example.org/mcp".into(),
        managed,
    };
    settings::Concierge {
        listen: "0.0.0.0:8491".parse().unwrap(),
        url: "https://concierge.example.org".into(),
        address_header: "cf-connecting-ip".into(),
        label: settings::CONCIERGE_LABEL_DEFAULT.into(),
        model: "qwen3.8-flash-next".into(),
        pool: "main".into(),
        app: None,
        limits: settings::Limits::default(),
        factories: [
            ("acme-site".to_owned(), factory(false)),
            ("acme-web".to_owned(), factory(true)),
        ]
        .into(),
    }
}

#[test]
fn not_managed_gets_no_site() {
    let names = ConciergeNames::new(&concierge_settings(), ip());
    assert_eq!(names.port, 8491);
    assert_eq!(names.factories, ["acme-web"]);
    let c = caddyfile("tehas", ip(), None, Some(&names));
    assert!(c.contains("http://acme-web.tehas {"), "{c}");
    assert!(!c.contains("acme-site"), "it has a host of its own: {c}");
}

#[test]
fn no_concierge_no_change() {
    let c = caddyfile("tehas", ip(), Some(&chat()), None);
    assert!(!c.contains("concierge"), "{c}");
    let c = caddyfile("tehas", ip(), None, None);
    assert_eq!(
        c,
        "# Written by industry init: the factories' names on the tailnet.\n\
         {\n    auto_https off\n    admin off\n    default_bind 192.0.2.1\n}\n\n\
         http://*.tehas {\n    reverse_proxy {\n        dynamic a {\n            \
         name {labels.1}.incus\n            port 8080\n            \
         resolvers 192.0.2.1:53\n        }\n    }\n}\n\n\
         http://*.*.tehas {\n    reverse_proxy {\n        dynamic a {\n            \
         name {labels.1}.incus\n            port 8081\n            \
         resolvers 192.0.2.1:53\n        }\n    }\n}\n"
    );
}

#[test]
fn apply_writes_the_concierges_name() {
    let r = root();
    let l = Layout::under(&r);
    let h = Host::default();
    assert!(apply(&h, &l, "tehas", ip(), None, Some(&concierge()), &mut |_| {}).unwrap());
    assert!(h.ran("systemctl restart caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://concierge.tehas {"), "{text}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_concierge_has_the_last_address_of_the_bridge() {
    let at = |a: &str| concierge_address(a.parse().unwrap()).to_string();
    assert_eq!(at("192.0.2.1"), "192.0.2.254");
    assert_eq!(at("198.51.100.1"), "198.51.100.254");
    assert_eq!(at("192.0.2.200"), "192.0.2.254");
    assert_eq!(at("192.0.2.254"), "192.0.2.253", "the bridge has that one");
}

#[test]
fn the_concierge_cannot_reach_the_login_free_chat() {
    let c = caddyfile("tehas", ip(), Some(&chat()), Some(&concierge()));
    assert!(
        c.contains(
            "(not_the_concierge) {\n    @concierge remote_ip 192.0.2.254\n    \
             respond @concierge 403\n}\n"
        ),
        "{c}"
    );
    let at = |t: &str, what: &str| c.find(t).unwrap_or_else(|| panic!("no {what}: {c}"));
    assert!(at("(not_the_concierge)", "snippet") < at("http://*.tehas", "first site"));
    let site = site(&c, "http://chat.tehas, http://industry.tehas {");
    assert!(site.contains(GUARD), "{site}");
    assert!(site.find(GUARD) < site.find("reverse_proxy"), "{site}");
}

#[test]
fn the_concierge_cannot_reach_a_dashboard_or_a_preview() {
    let c = caddyfile("tehas", ip(), Some(&chat()), Some(&concierge()));
    for head in ["http://*.tehas {", "http://*.*.tehas {"] {
        assert!(site(&c, head).contains(GUARD), "{head}: {c}");
    }
}

#[test]
fn the_concierge_reaches_the_mcp_of_its_own_factories_and_no_more() {
    let chat = ChatNames {
        port: 8490,
        factories: vec!["acme-web".to_owned(), "only-chat".to_owned()],
    };
    let c = caddyfile("tehas", ip(), Some(&chat), Some(&concierge()));
    let mine = site(&c, "http://acme-web.tehas {");
    let (mcp, rest) = mine.split_once("    handle {\n").unwrap();
    assert!(mcp.contains("handle /mcp"), "{mine}");
    assert!(
        !mcp.contains(GUARD),
        "its own /mcp stays open to it: {mine}"
    );
    assert!(rest.contains(GUARD), "the dashboard does not: {mine}");
    let other = site(&c, "http://only-chat.tehas {");
    let (mcp, rest) = other.split_once("    handle {\n").unwrap();
    assert!(
        mcp.contains(GUARD),
        "another factory's /mcp is shut: {other}"
    );
    assert!(rest.contains(GUARD), "{other}");
}

#[test]
fn with_no_concierge_there_is_no_guard() {
    let c = caddyfile("tehas", ip(), Some(&chat()), None);
    assert!(!c.contains("not_the_concierge"), "{c}");
    assert!(!c.contains("remote_ip"), "{c}");
}

#[test]
fn the_concierges_site_sets_the_address_header_from_the_peer() {
    let c = caddyfile("tehas", ip(), None, Some(&concierge()));
    let site = site(&c, "http://concierge.tehas {");
    assert!(
        site.contains("header_up cf-connecting-ip {remote_host}\n"),
        "a client's own value must not reach the service: {site}"
    );
}

#[test]
fn the_header_is_the_one_the_settings_name() {
    let mut names = concierge();
    names.address_header = "x-real-ip".to_owned();
    let c = caddyfile("tehas", ip(), None, Some(&names));
    assert!(c.contains("header_up x-real-ip {remote_host}\n"), "{c}");
    assert!(!c.contains("cf-connecting-ip"), "{c}");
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
    assert!(apply(&h, &l, "tehas", ip, None, None, &mut |_| {}).unwrap());
    assert!(h.ran("apt-get install -y -q caddy"));
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
    assert!(h.ran("systemctl enable --now caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://*.tehas"));
    let dropin = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    assert!(dropin.contains("StartLimitIntervalSec=0") && dropin.contains("Restart=on-failure"));

    let h = Host::default();
    assert!(!apply(&h, &l, "tehas", ip, None, None, &mut |_| {}).unwrap());
    assert!(!h.ran("systemctl restart caddy") && !h.ran("apt-get") && !h.ran("systemctl enable"));

    // [chat] added: the file changes and Caddy is restarted for it.
    let h = Host::default();
    assert!(apply(&h, &l, "tehas", ip, Some(&chat()), None, &mut |_| {}).unwrap());
    assert!(h.ran("systemctl restart caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://chat.tehas, http://industry.tehas {"));
    std::fs::remove_dir_all(r).unwrap();
}
