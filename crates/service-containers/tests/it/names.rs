//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right, and with `[workshop]`
//! sends the chat's names to its container and each chat factory's `/mcp`
//! to that factory's MCP server and its `/host/*` to the workshop (spec
//! `2026-11-08-host-bridge.md`). The chat's site and each factory site's
//! `/host/*` refuse the bridge, other than the bridge's own address (spec
//! `2026-11-01-chat-messages.md`, "The door", and `deploy/README.md`); no
//! other site or path carries that rule.

use crate::common;

use std::net::Ipv4Addr;

use common::Host;
use provision::layout::Layout;
use service_containers::names::{REFUSED, apply, caddyfile_of};
use service_containers::workshop::CONTAINER;
use settings::bridge::{PREFIX, obeya_address, wizard_address};
use settings::view::{ObeyaNames, Sites, WizardNames, WorkshopNames};

/// The sites of a chat and a gateway, and no wizard or Obeya.
fn two_sites(chat: Option<&WorkshopNames>, gateway: Option<std::net::SocketAddr>) -> Sites {
    Sites {
        chat: chat.cloned(),
        gateway,
        wizard: None,
        obeya: None,
        annex_views: Vec::new(),
    }
}

fn root() -> testing::TestDir {
    testing::TestDir::new("industry-names")
}

#[test]
fn the_caddyfile_routes_dashboards_and_edges_by_name() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(None, None));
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
    // The refusal is the chat's site alone, so without [workshop] there is none.
    assert!(!refuses(&c), "{c}");
}

#[test]
fn with_chat_its_names_go_to_the_container() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    let s = site(&c, CHAT_SITE);
    assert!(s.contains(&format!("name {CONTAINER}.incus")), "{s}");
    assert_eq!(CONTAINER, "workshop");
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

fn chat() -> WorkshopNames {
    WorkshopNames {
        port: 8490,
        factories: vec!["acme-web".into(), "acme-api".into()],
        host_sites: false,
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
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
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
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    // The chat's site does carry the rule, so the negatives below mean something.
    assert!(refuses(site(&c, CHAT_SITE)), "{c}");
    for head in ["http://*.tehas {", "http://*.*.tehas {"] {
        let s = site(&c, head);
        assert!(!refuses(s), "{head}");
    }
    // A factory's site refuses on `/host/*` alone: `/mcp` and the dashboard
    // are reached from the bridge as before.
    for f in &chat().factories {
        let (mcp, host, dash) = handles(site(&c, &format!("http://{f}.tehas {{")));
        assert!(!refuses(mcp) && !refuses(dash), "{f}");
        assert!(refuses(host.unwrap()), "{f}");
    }
}

/// A factory site's three handles: `/mcp`, `/host/*` if it has one, and the
/// dashboard's catch-all, in the order Caddy reads them.
fn handles(s: &str) -> (&str, Option<&str>, &str) {
    let mcp = s
        .find("    handle /mcp {\n")
        .unwrap_or_else(|| panic!("{s}"));
    let dash = s.find("    handle {\n").unwrap_or_else(|| panic!("{s}"));
    match s.find("    handle /host/* {\n") {
        Some(host) => {
            assert!(mcp < host && host < dash, "{s}");
            (&s[mcp..host], Some(&s[host..dash]), &s[dash..])
        }
        None => (&s[mcp..dash], None, &s[dash..]),
    }
}

#[test]
fn with_chat_each_of_its_factories_sends_host_to_the_workshop() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    for f in &chat().factories {
        let (_, host, dash) = handles(site(&c, &format!("http://{f}.tehas {{")));
        let host = host.unwrap_or_else(|| panic!("no /host for {f}: {c}"));
        assert!(
            host.contains(&format!("name {CONTAINER}.incus")) && host.contains("port 8490"),
            "{host}"
        );
        // The same door as the workshop's own site, ahead of the proxy.
        assert!(
            host.contains(&format!(
                "@denied {{\n            remote_ip {}/{PREFIX}\n            not remote_ip {}\n        }}\n        \
                 respond @denied \"{REFUSED}\" 403\n",
                bridge_net(),
                bridge()
            )),
            "{host}"
        );
        assert!(host.find("@denied") < host.find("reverse_proxy"), "{host}");
        // The dashboard is the factory's own, never the workshop's.
        assert!(
            !dash.contains(CONTAINER) && dash.contains("port 8080"),
            "{dash}"
        );
    }
    assert_eq!(c.matches("handle /host/* {").count(), 2, "{c}");
}

#[test]
fn with_a_url_each_factory_gets_a_host_site_of_the_workshop_s() {
    let mut chat = chat();
    // No url, no sign-in and no host site.
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat), None));
    assert!(!c.contains("-host.tehas"), "{c}");
    chat.host_sites = true;
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat), None));
    for f in &chat.factories {
        let head = format!("http://{f}-host.tehas {{");
        assert_eq!(c.matches(&head).count(), 1, "{f}: {c}");
        let s = site(&c, &head);
        // The workshop whole, behind the door.
        assert!(
            s.contains(&format!("name {CONTAINER}.incus")) && s.contains("port 8490"),
            "{s}"
        );
        assert!(refuses(s), "{s}");
        assert!(s.find("@denied") < s.find("reverse_proxy"), "{s}");
        assert!(!s.contains(GUARD), "{s}");
        assert!(
            !s.contains("handle /mcp") && !s.contains("port 8080"),
            "{s}"
        );
        // The factory site keeps its /host/* for the bridge and the link on.
        let (_, host, _) = handles(site(&c, &format!("http://{f}.tehas {{")));
        assert!(host.is_some_and(refuses), "{f}");
    }
}

#[test]
fn the_refused_network_is_the_bridge_prefix() {
    // The mask Caddy refuses is the one the bridge is built with, and a
    // different prefix shows up in the generated text.
    assert_eq!(PREFIX, 24);
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    let s = site(&c, CHAT_SITE);
    assert!(
        s.contains(&format!("remote_ip {}/{}", bridge_net(), PREFIX)),
        "{s}"
    );
    let c = caddyfile_of("tehas", bridge(), 16, &two_sites(Some(&chat()), None));
    let s = site(&c, CHAT_SITE);
    assert!(s.contains("remote_ip 192.0.0.0/16"), "{s}");
    assert!(!s.contains("/24"), "{s}");
}

#[test]
fn with_chat_each_of_its_factories_sends_mcp_to_8082() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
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
    // A factory not in [workshop] keeps only the wildcard: no /mcp for it.
    assert_eq!(c.matches("handle /mcp {").count(), 2, "{c}");
}

/// The 1.x concierge's guard, which no site imports.
const GUARD: &str = "import not_the_concierge";

#[test]
fn no_site_shuts_out_the_concierge() {
    let mut chat = chat();
    chat.host_sites = true;
    let c = caddyfile_of(
        "tehas",
        bridge(),
        PREFIX,
        &Sites {
            chat: Some(chat),
            gateway: Some("192.0.2.1:8480".parse().unwrap()),
            wizard: Some(wizard_names()),
            obeya: Some(obeya_names()),
            annex_views: Vec::new(),
        },
    );
    assert!(!c.contains("not_the_concierge"), "{c}");
    assert!(!c.contains("@concierge"), "{c}");
    assert!(!c.contains("concierge."), "no site of its own: {c}");
}

#[test]
fn with_the_chat_alone_only_its_door_matches_an_address() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    // The chat's own door, and the same on each factory's `/host/*`, is all
    // that matches on an address.
    assert_eq!(
        c.matches("remote_ip").count(),
        2 * (1 + chat().factories.len()),
        "{c}"
    );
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
    assert!(
        apply(
            &h,
            &l,
            "tehas",
            (ip, PREFIX),
            &Sites::default(),
            &mut |_| {}
        )
        .unwrap()
    );
    assert!(h.ran("apt-get install -y -q caddy"));
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
    assert!(h.ran("systemctl enable --now caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://*.tehas"));
    let dropin = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    assert!(dropin.contains("StartLimitIntervalSec=0") && dropin.contains("Restart=on-failure"));

    let h = Host::default();
    assert!(
        !apply(
            &h,
            &l,
            "tehas",
            (ip, PREFIX),
            &Sites::default(),
            &mut |_| {}
        )
        .unwrap()
    );
    assert!(!h.ran("systemctl restart caddy") && !h.ran("apt-get") && !h.ran("systemctl enable"));

    // [workshop] added: the file changes and Caddy is restarted for it.
    let h = Host::default();
    assert!(
        apply(
            &h,
            &l,
            "tehas",
            (ip, PREFIX),
            &Sites {
                chat: Some(chat()),
                ..Sites::default()
            },
            &mut |_| {}
        )
        .unwrap()
    );
    assert!(h.ran("systemctl restart caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://chat.tehas, http://industry.tehas {"));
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
            &caddyfile_of("tehas", ip, prefix, &two_sites(Some(&chat()), None)),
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
    let without = caddyfile_of("tehas", ip, PREFIX, &two_sites(None, None));
    assert!(!without.contains("gateway.tehas"), "{without}");
    let with = caddyfile_of(
        "tehas",
        ip,
        PREFIX,
        &two_sites(None, Some("192.0.2.1:8480".parse().unwrap())),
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

// --- The wizard (spec 2026-11-06-ticket-wizard.md) ----------------------------

fn wizard_names() -> WizardNames {
    WizardNames {
        address: wizard_address(bridge()),
        port: 8492,
    }
}

fn with_wizard() -> String {
    caddyfile_of(
        "tehas",
        bridge(),
        PREFIX,
        &Sites {
            chat: Some(chat()),
            gateway: Some("192.0.2.1:8480".parse().unwrap()),
            wizard: Some(wizard_names()),
            obeya: None,
            annex_views: Vec::new(),
        },
    )
}

const WIZARD_GUARD: &str = "import not_the_wizard";

#[test]
fn the_wizard_has_the_second_fixed_address() {
    let at = |a: &str| wizard_address(a.parse().unwrap()).to_string();
    assert_eq!(at("192.0.2.1"), "192.0.2.253");
    assert_eq!(
        at("192.0.2.254"),
        "192.0.2.252",
        "the bridge has the 1.x concierge's, which stays held"
    );
    assert_eq!(
        at("192.0.2.253"),
        "192.0.2.252",
        "the bridge has the wizard's"
    );
    for b in ["192.0.2.1", "192.0.2.253", "192.0.2.254"] {
        let b: Ipv4Addr = b.parse().unwrap();
        assert_ne!(wizard_address(b), b);
    }
}

#[test]
fn the_wizard_has_its_name() {
    let c = with_wizard();
    let s = site(&c, "http://wizard.tehas {");
    assert!(
        s.contains("name wizard.incus") && s.contains("port 8492"),
        "{s}"
    );
    assert!(!s.contains(WIZARD_GUARD), "its own site: {s}");
    assert!(!s.contains(GUARD), "{s}");
    assert_eq!(service_containers::wizard::CONTAINER, "wizard");
}

/// The door of the workshop's site, in full: the bridge refused, but its own
/// address and the wizard's on `/wizard/*`.
fn door() -> String {
    format!(
        "    @denied {{\n        remote_ip {}/{PREFIX}\n        not remote_ip {}\n        \
         not {{\n            remote_ip 192.0.2.253\n            path_regexp ^/wizard/\n        }}\n    }}\n    \
         respond @denied \"{REFUSED}\" 403\n",
        bridge_net(),
        bridge()
    )
}

#[test]
fn the_wizard_reaches_the_workshop_on_wizard_paths_and_nothing_else() {
    let c = with_wizard();
    let s = site(&c, CHAT_SITE);
    assert!(s.contains(&door()), "{s}");
    assert_eq!(s.matches("not {").count(), 1, "one exception: {s}");
    // Its guard here would shut /wizard/* too: the door alone lets it in.
    assert!(!s.contains(WIZARD_GUARD), "{s}");
    assert!(s.find("@denied") < s.find("reverse_proxy"), "{s}");
}

#[test]
fn another_bridge_address_is_still_refused_on_wizard_paths() {
    let c = with_wizard();
    let s = site(&c, CHAT_SITE);
    // The exception names one address, and the refusal the whole bridge.
    let exception = s.split("not {").nth(1).unwrap();
    let exception = &exception[..exception.find('}').unwrap()];
    assert_eq!(exception.matches("remote_ip").count(), 1, "{exception}");
    assert!(exception.contains("remote_ip 192.0.2.253\n"), "{exception}");
    assert!(exception.contains("path_regexp ^/wizard/\n"), "{exception}");
    // Case-sensitive: Caddy's plain `path` matcher is not.
    assert!(!exception.contains("path /"), "{exception}");
    assert!(!exception.contains("192.0.2.0"), "{exception}");
    assert!(s.contains(&format!("remote_ip {}/{PREFIX}\n", bridge_net())));
}

#[test]
fn every_other_site_refuses_the_wizard() {
    let c = with_wizard();
    assert!(
        c.contains(
            "(not_the_wizard) {\n    @wizard remote_ip 192.0.2.253\n    respond @wizard 403\n}\n"
        ),
        "{c}"
    );
    for head in [
        "http://*.tehas {",
        "http://*.*.tehas {",
        "http://gateway.tehas {",
    ] {
        let s = site(&c, head);
        assert!(s.contains(WIZARD_GUARD), "{head}: {s}");
        assert!(
            s.find(WIZARD_GUARD) < s.find("reverse_proxy"),
            "{head}: {s}"
        );
    }
    // A factory's /mcp and its dashboard.
    for head in ["http://acme-web.tehas {", "http://acme-api.tehas {"] {
        let s = site(&c, head);
        let (mcp, host, rest) = handles(s);
        assert!(mcp.contains(WIZARD_GUARD), "{head}: {s}");
        assert!(rest.contains(WIZARD_GUARD), "{head}: {s}");
        // `/host/*` is behind the door, which takes no exception there.
        let host = host.unwrap();
        assert!(refuses(host) && !host.contains("not {"), "{head}: {s}");
    }
}

#[test]
fn with_no_wizard_nothing_changes() {
    let sites = Sites {
        chat: Some(chat()),
        ..Sites::default()
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &sites);
    assert!(!c.contains("wizard"), "{c}");
}

// --- Obeya (tehas-obeya's spec 2026-11-18-obeya.md) ----------------------------

fn obeya_names() -> ObeyaNames {
    ObeyaNames {
        address: obeya_address(bridge()),
        port: 8493,
    }
}

fn with_obeya() -> String {
    caddyfile_of(
        "tehas",
        bridge(),
        PREFIX,
        &Sites {
            chat: Some(chat()),
            gateway: Some("192.0.2.1:8480".parse().unwrap()),
            wizard: Some(wizard_names()),
            obeya: Some(obeya_names()),
            annex_views: Vec::new(),
        },
    )
}

const OBEYA_GUARD: &str = "import not_the_obeya";

#[test]
fn obeya_has_the_address_below_the_wizard_s() {
    let at = |a: &str| obeya_address(a.parse().unwrap()).to_string();
    assert_eq!(at("192.0.2.1"), "192.0.2.252");
    assert_eq!(
        at("192.0.2.254"),
        "192.0.2.251",
        "the bridge has the 1.x concierge's, which stays held"
    );
    assert_eq!(
        at("192.0.2.253"),
        "192.0.2.251",
        "the bridge has the wizard's"
    );
    assert_eq!(at("192.0.2.252"), "192.0.2.251", "the bridge has Obeya's");
    for b in ["192.0.2.1", "192.0.2.252", "192.0.2.253", "192.0.2.254"] {
        let b: Ipv4Addr = b.parse().unwrap();
        let (o, w) = (obeya_address(b), wizard_address(b));
        assert!(o != w && o != b, "{b}: {o} {w}");
    }
    // The wizard's stays where it was, below the 1.x concierge's.
    assert_eq!(wizard_address(bridge()).to_string(), "192.0.2.253");
}

#[test]
fn obeya_has_its_name() {
    let c = with_obeya();
    let s = site(&c, "http://obeya.tehas {");
    assert!(
        s.contains("name obeya.incus") && s.contains("port 8493"),
        "{s}"
    );
    assert!(!s.contains(OBEYA_GUARD), "its own site: {s}");
    assert!(!s.contains(GUARD), "{s}");
    assert!(s.contains(WIZARD_GUARD), "{s}");
    let w = site(&c, "http://wizard.tehas {");
    assert!(w.contains(OBEYA_GUARD), "{w}");
    assert!(!w.contains(WIZARD_GUARD), "{w}");
}

#[test]
fn obeya_reaches_the_workshop_on_obeya_paths_and_nothing_else() {
    let c = with_obeya();
    let s = site(&c, CHAT_SITE);
    let door = format!(
        "    @denied {{\n        remote_ip {}/{PREFIX}\n        not remote_ip {}\n        \
         not {{\n            remote_ip 192.0.2.253\n            path_regexp ^/wizard/\n        }}\n        \
         not {{\n            remote_ip 192.0.2.252\n            path_regexp ^/annex/obeya/\n        }}\n    }}\n    \
         respond @denied \"{REFUSED}\" 403\n",
        bridge_net(),
        bridge()
    );
    assert!(s.contains(&door), "{s}");
    assert_eq!(s.matches("not {").count(), 2, "two exceptions: {s}");
    assert!(!s.contains(OBEYA_GUARD) && !s.contains(WIZARD_GUARD), "{s}");
    assert!(s.find("@denied") < s.find("reverse_proxy"), "{s}");
}

#[test]
fn every_other_site_refuses_obeya() {
    let c = with_obeya();
    assert!(
        c.contains(
            "(not_the_obeya) {\n    @obeya remote_ip 192.0.2.252\n    respond @obeya 403\n}\n"
        ),
        "{c}"
    );
    for head in [
        "http://*.tehas {",
        "http://*.*.tehas {",
        "http://gateway.tehas {",
        "http://wizard.tehas {",
    ] {
        let s = site(&c, head);
        assert!(s.contains(OBEYA_GUARD), "{head}: {s}");
        assert!(s.find(OBEYA_GUARD) < s.find("reverse_proxy"), "{head}: {s}");
    }
    for head in ["http://acme-web.tehas {", "http://acme-api.tehas {"] {
        let s = site(&c, head);
        let (mcp, host, rest) = handles(s);
        assert!(mcp.contains(OBEYA_GUARD), "{head}: {s}");
        assert!(rest.contains(OBEYA_GUARD), "{head}: {s}");
        let host = host.unwrap();
        assert!(refuses(host) && !host.contains("not {"), "{head}: {s}");
    }
}

#[test]
fn with_no_obeya_nothing_changes() {
    let c = with_wizard();
    assert!(!c.contains("obeya"), "{c}");
}

/// The `compress` snippet, which every site but the gateway's imports.
fn compress(c: &str) -> &str {
    let start = c.find("(compress) {").expect("a compress snippet");
    let end = c[start..].find("\n}\n").unwrap() + start + 2;
    &c[start..end]
}

#[test]
fn every_site_but_the_gateways_compresses_what_a_browser_loads() {
    let s = Sites {
        chat: Some(chat()),
        gateway: Some("192.0.2.1:8443".parse().unwrap()),
        wizard: Some(WizardNames {
            address: wizard_address(bridge()),
            port: 8491,
        }),
        obeya: Some(obeya_names()),
        annex_views: Vec::new(),
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &s);
    let snippet = compress(&c);
    assert!(snippet.contains("encode zstd gzip {"), "{snippet}");
    for kind in [
        "text/html*",
        "text/css*",
        "text/javascript*",
        "application/javascript*",
        "application/json*",
    ] {
        assert!(
            snippet.contains(&format!("header Content-Type {kind}\n")),
            "{kind}: {snippet}"
        );
    }
    // A stream's events go out as they come, never held by an encoder.
    assert!(!snippet.contains("text/*"), "{snippet}");
    assert!(!snippet.contains("event-stream"), "{snippet}");
    for head in [
        "http://*.tehas {",
        "http://*.*.tehas {",
        CHAT_SITE,
        "http://wizard.tehas {",
        "http://obeya.tehas {",
        "http://acme-web.tehas {",
        "http://acme-api.tehas {",
    ] {
        let site = site(&c, head);
        assert_eq!(site.matches("import compress\n").count(), 1, "{site}");
    }
    let gateway = site(&c, "http://gateway.tehas {");
    assert!(!gateway.contains("import compress"), "{gateway}");
}

#[test]
fn without_optional_sites_the_wildcards_still_compress() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(None, None));
    assert!(compress(&c).contains("encode zstd gzip"), "{c}");
    assert_eq!(c.matches("import compress\n").count(), 2, "{c}");
}

// --- An annex's view site (#2528) ---------------------------------------------

/// Each annex the settings register with a release gets its view site,
/// `<annex>-view.<suffix>`, an exact name that goes to the workshop whole:
/// the workshop serves the annex's embedded plugin files there, read only,
/// from the copy industry vouched for. The name is the registry's, built
/// with its label, and the site stands behind the same door as a host site.
#[test]
fn each_annex_with_a_release_gets_its_view_site_on_the_workshop() {
    let annex = settings::view::annex::REGISTRY[0].name;
    let view = format!("{annex}{}", settings::view::annex::VIEW_LABEL);
    let sites = Sites {
        chat: Some(chat()),
        annex_views: vec![annex.to_owned()],
        ..Sites::default()
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &sites);
    let s = site(&c, &format!("http://{view}.tehas {{"));
    assert!(s.contains(&format!("name {CONTAINER}.incus")), "{s}");
    assert!(s.contains("port 8490"), "{s}");
    assert!(refuses(s), "{s}");
    // Not under a wildcard of its own, and only the one name.
    assert_eq!(c.matches(&format!("{view}.tehas")).count(), 1, "{c}");
}

/// Without the workshop there is nothing to serve the view files, and an
/// annex with no release has none to serve: no view site either way.
#[test]
fn no_view_site_without_the_workshop_or_a_release() {
    let annex = settings::view::annex::REGISTRY[0].name;
    let view = format!("{annex}{}", settings::view::annex::VIEW_LABEL);
    let no_workshop = Sites {
        annex_views: vec![annex.to_owned()],
        ..Sites::default()
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &no_workshop);
    assert!(!c.contains(&view), "{c}");
    let no_release = Sites {
        chat: Some(chat()),
        ..Sites::default()
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &no_release);
    assert!(!c.contains(&view), "{c}");
}
