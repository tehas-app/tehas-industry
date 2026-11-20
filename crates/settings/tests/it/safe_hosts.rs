//! Where a key may travel: the rule of `settings::safe_hosts`, and the names
//! the industry MCP server's caller key may not take.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use settings::safe_hosts::{Names, is_local_ip, local_suffix, problem};

// This repository holds no private address as text (scripts/check-generic.sh),
// so the private ones are made from their parts.

fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, d))
}

fn v6(segments: [u16; 8]) -> IpAddr {
    let [a, b, c, d, e, f, g, h] = segments;
    IpAddr::V6(Ipv6Addr::new(a, b, c, d, e, f, g, h))
}

/// A private address of the bridge's kind, and one of the tailnet's.
fn bridge() -> IpAddr {
    v4(10, 1, 0, 1)
}
fn tailnet() -> IpAddr {
    v4(100, 101, 102, 103)
}
/// A cloud's metadata service: link-local.
fn metadata() -> IpAddr {
    v4(169, 254, 169, 254)
}

#[test]
fn local_addresses_are_this_machine_the_private_networks_and_the_documentation_ranges() {
    for a in [
        v4(127, 0, 0, 1),
        v4(127, 1, 2, 3),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        bridge(),
        v4(172, 16, 0, 1),
        v4(172, 31, 255, 254),
        v4(192, 168, 1, 20),
        tailnet(),
        v4(100, 64, 0, 1),
        v4(100, 127, 255, 254),
        v6([0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 1]),
        v6([0xfc00, 0, 0, 0, 0, 0, 0, 1]),
        v6([0, 0, 0, 0, 0, 0xffff, 0x0a00, 0x0001]),
        "192.0.2.1".parse().unwrap(),
        "198.51.100.7".parse().unwrap(),
        "203.0.113.5".parse().unwrap(),
        "2001:db8::1".parse().unwrap(),
    ] {
        assert!(is_local_ip(a), "{a}");
    }
    for a in [
        v4(8, 8, 8, 8),
        v4(1, 1, 1, 1),
        v4(172, 32, 0, 1),
        v4(100, 128, 0, 1),
        v4(100, 63, 255, 255),
        metadata(),
        v6([0xfe80, 0, 0, 0, 0, 0, 0, 1]),
        v4(0, 0, 0, 0),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        v6([0, 0, 0, 0, 0, 0xffff, 0x0808, 0x0808]),
        "2606:4700::1111".parse().unwrap(),
    ] {
        assert!(!is_local_ip(a), "{a}");
    }
}

#[test]
fn the_local_suffix_is_a_plain_http_landing_site_s() {
    assert_eq!(local_suffix(Some("http://industry.tehas")), Some("tehas"));
    assert_eq!(local_suffix(Some("http://industry.lan:8080")), Some("lan"));
    assert_eq!(
        local_suffix(Some("http://industry.corp.example")),
        Some("corp.example")
    );
    // An https landing site says nothing about plain http, and a landing
    // site that is not `industry.` names no suffix.
    assert_eq!(local_suffix(Some("https://industry.example.org")), None);
    assert_eq!(local_suffix(Some("http://dash.tehas")), None);
    assert_eq!(local_suffix(Some("http://industry")), None);
    assert_eq!(local_suffix(None), None);
}

#[test]
fn https_takes_a_key_to_any_host() {
    for url in [
        "https://models.example.org/v1".to_owned(),
        "https://8.8.8.8:8443/v1".to_owned(),
        "https://tehas.app/mcp".to_owned(),
        format!("https://{}/x", metadata()),
    ] {
        assert_eq!(problem(&url, Names::Under(None)), None, "{url}");
        assert_eq!(problem(&url, Names::AtConnect), None, "{url}");
    }
}

#[test]
fn plain_http_takes_a_key_only_to_a_local_address() {
    let tehas = Names::Under(Some("tehas"));
    for url in [
        format!("http://{}:8480", bridge()),
        format!("http://{}/mcp", tailnet()),
        "http://192.0.2.1:8480".to_owned(),
        "http://127.0.0.1:8082/mcp".to_owned(),
        "http://[::1]:8480/v1".to_owned(),
        "http://localhost:8080".to_owned(),
        "http://acme-web.tehas/mcp".to_owned(),
        "http://ACME-WEB.TEHAS/mcp".to_owned(),
        "http://gateway.tehas:80/main/v1".to_owned(),
    ] {
        assert_eq!(problem(&url, tehas), None, "{url}");
    }
    for url in [
        "http://8.8.8.8:8480".to_owned(),
        format!("http://{}/latest", metadata()),
        "http://[2606:4700::1111]/v1".to_owned(),
        // A factory's dashboard on a public name.
        "http://tehas.app/mcp".to_owned(),
        "http://tehas/mcp".to_owned(),
        "http://evil.tehas.example.org/mcp".to_owned(),
        "http://nottehas/mcp".to_owned(),
        "http://x.nottehas/mcp".to_owned(),
    ] {
        let p = problem(&url, tehas).unwrap_or_else(|| panic!("{url} was taken"));
        assert!(p.contains("use https"), "{url}: {p}");
    }
    // Without a landing site in plain http no name is local but localhost.
    assert!(problem("http://acme-web.tehas/mcp", Names::Under(None)).is_some());
    assert_eq!(problem("http://localhost:1/x", Names::Under(None)), None);
}

#[test]
fn at_the_connect_a_name_is_left_to_the_connector_and_an_address_is_not() {
    assert_eq!(problem("http://acme-web.tehas/mcp", Names::AtConnect), None);
    assert_eq!(problem("http://tehas.app/mcp", Names::AtConnect), None);
    assert!(problem("http://8.8.8.8/mcp", Names::AtConnect).is_some());
    let bridge = format!("http://{}/mcp", bridge());
    assert_eq!(problem(&bridge, Names::AtConnect), None);
}

#[test]
fn a_url_that_could_carry_a_key_itself_is_refused() {
    for url in [
        "ftp://192.0.2.1/",
        "http://user:pw@192.0.2.1/",
        "http://192.0.2.1/?key=x",
        "http:///v1",
        "http://:80/v1",
        "192.0.2.1:8480",
    ] {
        assert!(problem(url, Names::AtConnect).is_some(), "{url}");
    }
}

// --- The caller's key of the industry MCP server (#1196) --------------------

/// The rule asks the names industry makes, from the functions that make
/// them, so a change to any of them is seen here.
#[test]
fn the_caller_key_is_named_apart_from_every_other_key() {
    let none: [&str; 0] = [];
    let caller = settings::mcp_caller_key_env();
    assert_eq!(settings::other_key_of(&caller, ["acme-web"], none), None);
    for other in [
        settings::mcp_key_env("acme-web"),
        settings::mcp_key_env("anything"),
        settings::concierge_mcp_key_env("acme-web"),
        settings::gateway_key_env("acme-web"),
        settings::gateway_key_env(settings::MILLWRIGHT),
        settings::gateway_key_env(settings::CONCIERGE),
        settings::developer_key_env("alice"),
        settings::sender_key_env("obeya"),
        settings::ENGINEER_GATEWAY_KEY.to_owned(),
        settings::WIZARD_KEY.to_owned(),
        settings::OBEYA_KEY.to_owned(),
        settings::GITHUB_APP_KEY.to_owned(),
        settings::MILLWRIGHT_TOKEN.to_owned(),
        "INDUSTRY_WORKSHOP_APP_KEY".to_owned(),
        settings::FACTORY_APP_KEY.to_owned(),
        settings::WAREHOUSE_ARCHIVE_KEY.to_owned(),
        settings::DEPLOY_TOKEN.to_owned(),
        "INDUSTRY_OAUTH_CLIENT_SECRET".to_owned(),
    ] {
        assert!(
            settings::other_key_of(&other, ["acme-web"], none).is_some(),
            "{other}"
        );
    }
    // A model server's token.
    assert!(
        settings::other_key_of(
            "INDUSTRY_MODEL_TOKEN_MAIN",
            none,
            ["INDUSTRY_MODEL_TOKEN_MAIN"]
        )
        .is_some()
    );
    assert_eq!(
        settings::other_key_of("INDUSTRY_MODEL_TOKEN_MAIN", none, none),
        None
    );
}

/// A factory named `mcp-caller` folds to the caller's own name, so that
/// factory's gateway key would open the MCP server.
#[test]
fn a_factory_whose_gateway_key_is_the_caller_s_name_is_named() {
    let none: [&str; 0] = [];
    let caller = settings::mcp_caller_key_env();
    assert_eq!(settings::gateway_key_env("mcp-caller"), caller);
    let held = settings::other_key_of(&caller, ["acme-web", "mcp-caller"], none).unwrap();
    assert!(held.contains("mcp-caller"), "{held}");
}
