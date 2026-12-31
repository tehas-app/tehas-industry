//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right, and with `[workshop]`
//! sends the chat's names to its container and each chat factory's `/mcp`
//! to that factory's MCP server and its `/host/*` to the workshop (spec
//! `2026-11-08-host-bridge.md`). With it the chat's site and the factories'
//! pages refuse the bridge, other than the bridge's own address (spec
//! `2026-11-01-chat-messages.md`, "The door", and `deploy/README.md`): a
//! program there reads `/mcp` and `GET /health` of a factory of `[workshop]`.

use crate::common;

use std::net::Ipv4Addr;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use common::Host;
use provision::layout::Layout;
use service_containers::names::{REFUSED, apply, caddyfile_of};
use service_containers::workshop::CONTAINER;
use settings::bridge::{CALLER_HEADER, PREFIX, obeya_address};
use settings::view::{ObeyaNames, Sites, WorkshopNames};
use sha2::{Digest, Sha256};

/// The sites of a chat and a gateway, and no Obeya.
fn two_sites(chat: Option<&WorkshopNames>, gateway: Option<std::net::SocketAddr>) -> Sites {
    Sites {
        chat: chat.cloned(),
        gateway,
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
    // Without [workshop] nothing refuses the bridge.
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

/// The factories' pages are for people: a program on the bridge reads a
/// factory's `/mcp`, with a key, and its health, and no page of any.
#[test]
fn a_factorys_pages_refuse_the_bridge_and_its_records_answer_it() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    // The chat's site does carry the rule, so the negatives below mean something.
    assert!(refuses(site(&c, CHAT_SITE)), "{c}");
    for head in ["http://*.tehas {", "http://*.*.tehas {"] {
        let s = site(&c, head);
        assert!(shut_first(s), "{s}");
        assert!(!s.contains("health"), "{s}");
    }
    for f in &chat().factories {
        let s = site(&c, &format!("http://{f}.tehas {{"));
        let (mcp, host, dash) = handles(s);
        assert!(!refuses(mcp), "{s}");
        assert!(refuses(host.unwrap()) && shut_first(dash), "{s}");
    }
}

/// The door in full, the bridge's own address let through, ahead of the
/// proxy.
fn shut_first(s: &str) -> bool {
    let lines: Vec<&str> = s.lines().map(str::trim).collect();
    let net = format!("remote_ip {}/{PREFIX}", bridge_net());
    let but = format!("not remote_ip {}", bridge());
    let door = ["@denied {", &net, &but, "}"];
    let at = lines.windows(4).position(|w| w == door);
    let refused = format!("respond @denied \"{REFUSED}\" 403");
    at.is_some_and(|at| lines[at + 4] == refused) && s.find("@denied") < s.find("reverse_proxy")
}

/// `GET /health` of a factory answers the bridge too: a sweep tells by it a
/// factory that is down from one whose key is wrong. It is that one page:
/// the path is matched whole and with case, any other method and any path
/// under it goes on to the pages, and the factory is asked for that path as
/// it is written here, whatever way the request spelled it.
#[test]
fn a_factorys_health_answers_the_bridge_and_nothing_beside_it() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    for f in &chat().factories {
        let s = site(&c, &format!("http://{f}.tehas {{"));
        let (_, _, dash) = handles(s);
        let health = s
            .split("    handle @health {\n")
            .nth(1)
            .unwrap_or_else(|| panic!("{s}"));
        let health = health.split("\n    }\n").next().unwrap();
        assert!(!refuses(health), "{health}");
        assert!(
            health.contains(&format!("name {f}.incus")) && health.contains("port 8080"),
            "{health}"
        );
        assert!(health.contains("rewrite * /health?\n"), "{health}");
        let which = "    @health {\n        method GET\n        path_regexp ^/health$\n    }\n";
        assert!(s.contains(which), "{s}");
        assert!(!dash.contains("health"), "{dash}");
        assert!(s.find("handle @health") < s.find("    handle {\n"), "{s}");
    }
    assert_eq!(c.matches("handle @health {").count(), 2, "{c}");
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

/// A site that sends the workshop the word is one whole name, or a few:
/// the workshop takes a name that comes with the word for one of this list.
#[test]
fn the_word_goes_with_whole_names_alone() {
    let mut chat = chat();
    chat.host_sites = true;
    let sites = Sites {
        chat: Some(chat),
        gateway: Some("192.0.2.1:8480".parse().unwrap()),
        obeya: Some(obeya_names()),
        annex_views: vec!["obeya".into()],
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &sites);
    let mut names = Vec::new();
    for s in c.split("\nhttp://").skip(1) {
        let head = s.split(" {").next().unwrap();
        if s.contains("industry-workshop.word") {
            names.extend(head.split(", ").map(|n| n.trim_start_matches("http://")));
        }
    }
    let want = [
        "chat.tehas",
        "industry.tehas",
        "acme-web.tehas",
        "acme-api.tehas",
        "acme-web-host.tehas",
        "acme-api-host.tehas",
        "obeya-view.tehas",
    ];
    assert_eq!(names, want, "{c}");
    assert_eq!(c.matches("industry-workshop.word").count(), want.len() - 1);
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
            obeya: Some(obeya_names()),
            annex_views: Vec::new(),
        },
    );
    assert!(!c.contains("not_the_concierge"), "{c}");
    assert!(!c.contains("@concierge"), "{c}");
    assert!(!c.contains("concierge."), "no site of its own: {c}");
}

#[test]
fn with_the_chat_alone_only_the_door_matches_an_address() {
    let c = caddyfile_of("tehas", bridge(), PREFIX, &two_sites(Some(&chat()), None));
    // The door of the chat's site, of the two wildcards, and of each
    // factory's `/host/*` and pages, is all that matches on an address.
    assert_eq!(
        c.matches("remote_ip").count(),
        2 * (3 + 2 * chat().factories.len()),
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

/// One write of the names on `l`, `h` answering the commands.
fn names_written(h: &Host, l: &Layout) -> Result<bool, String> {
    apply(
        h,
        l,
        "tehas",
        (bridge(), PREFIX),
        &Sites::default(),
        &mut |_| {},
    )
}

/// Caddy runs with the file that is written: a start or a reload that failed
/// is made again by the next run, and by that one alone.
#[test]
fn a_start_of_caddy_that_failed_is_made_again() {
    for failed in ["systemctl restart caddy", "systemctl daemon-reload"] {
        let r = root();
        let l = Layout::under(&r);
        let h = Host::default();
        h.answer(failed, 1, "");
        names_written(&h, &l).expect_err(failed);
        let h = Host::default();
        assert!(names_written(&h, &l).unwrap(), "{failed}");
        assert!(h.ran("systemctl daemon-reload"), "{failed}");
        assert!(h.ran("systemctl restart caddy"), "{failed}");
        let h = Host::default();
        assert!(!names_written(&h, &l).unwrap(), "{failed}");
        assert!(!h.ran("systemctl restart caddy"), "{failed}");
    }
}

fn mode(at: &Path) -> u32 {
    std::fs::metadata(at).unwrap().mode() & 0o777
}

fn set_mode(at: &Path, mode: u32) {
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// Caddy runs as a user of its own and reads its file, whatever the umask of
/// the shell that `init` runs in.
#[test]
fn a_new_file_of_caddys_is_open_under_a_strict_umask() {
    let name = "names::a_new_file_of_caddys_is_open_under_a_strict_umask";
    if !testing::under_umask("077", name) {
        return;
    }
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let etc = l.root.join("etc/caddy");
    let modes = [mode(&etc), mode(&etc.join("Caddyfile"))].map(|m| format!("{m:o}"));
    assert_eq!(modes, ["755", "644"], "the folder and the file");
}

/// The folder or the file, closed to Caddy with the right text, is opened, and
/// Caddy is started again for it, once. So it is where a run was cut between
/// the text and the mode, which leaves no record of a start.
#[test]
fn a_closed_file_or_folder_of_caddys_is_opened_and_caddy_started_again() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let etc = l.root.join("etc/caddy");
    let file = etc.join("Caddyfile");
    let text = std::fs::read_to_string(&file).unwrap();
    let above = etc.parent().unwrap();
    set_mode(above, 0o711);
    for (at, closed, open) in [
        (&file, 0o600, 0o644),
        (&file, 0o640, 0o644),
        (&etc, 0o700, 0o755),
        (&etc, 0o750, 0o755),
    ] {
        for cut in [false, true] {
            let of = format!("{} {closed:o}, cut: {cut}", at.display());
            set_mode(at, closed);
            if cut {
                std::fs::remove_file(l.caddy_started()).unwrap();
            }
            let h = Host::default();
            let changed = names_written(&h, &l).unwrap();
            assert_eq!(mode(at), open, "{of}: left at {:o}", mode(at));
            assert!(h.ran("systemctl restart caddy"), "{of}: not started");
            assert!(changed, "{of}: nothing changed");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
            let h = Host::default();
            assert!(!names_written(&h, &l).unwrap(), "{of}: changed again");
            assert!(!h.ran("systemctl restart caddy"), "{of}: started twice");
        }
    }
    assert_eq!(mode(above), 0o711, "the folder above");
}

/// The text in a closed file may be somebody's own: while it is not industry's
/// the file stays closed, and the next run finishes both.
#[test]
fn a_file_of_caddys_is_opened_after_its_text_is_written() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let file = l.root.join("etc/caddy/Caddyfile");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "somebody's own").unwrap();
    set_mode(&file, 0o400);
    if std::fs::OpenOptions::new().write(true).open(&file).is_ok() {
        eprintln!("NOT RUN: the user running this test writes a file closed to it");
        return;
    }
    names_written(&Host::default(), &l).expect_err("the text is not written");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "somebody's own");
    assert_eq!(
        mode(&file),
        0o400,
        "open with the old text: {:o}",
        mode(&file)
    );
    set_mode(&file, 0o600);
    let h = Host::default();
    names_written(&h, &l).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(mode(&file), 0o644);
    assert!(h.ran("systemctl restart caddy"));
}

/// A file that stands is written in place: another name of it follows.
#[test]
fn a_hard_link_beside_caddys_file_follows_it() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let file = l.root.join("etc/caddy/Caddyfile");
    let text = std::fs::read_to_string(&file).unwrap();
    let beside = l.root.join("beside");
    std::fs::hard_link(&file, &beside).unwrap();
    std::fs::write(&file, "other").unwrap();
    names_written(&Host::default(), &l).unwrap();
    let now = std::fs::read_to_string(&beside).unwrap();
    assert!(now == text, "the hard link holds {now:?}");
}

/// What was given to a group stays closed to all others, the file with the
/// right text and with a new one, and the folder. Caddy's own group gets in.
#[test]
fn a_file_or_folder_given_to_a_group_is_not_opened_to_all() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let etc = l.root.join("etc/caddy");
    let file = etc.join("Caddyfile");
    let mine = std::fs::metadata(&file).unwrap().gid();
    let Some(group) = testing::second_group(mine) else {
        return;
    };
    for at in [&etc, &file] {
        std::os::unix::fs::chown(at, None, Some(group)).unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    for (caddy, had, want) in [
        (group, (0o750, 0o640), (0o750, 0o640)),
        (group, (0o700, 0o600), (0o750, 0o640)),
        (group + 1, (0o700, 0o600), (0o700, 0o600)),
    ] {
        let line = format!("root:x:0:\ncaddy:x:{caddy}:\n");
        std::fs::write(l.root.join("etc/group"), line).unwrap();
        for before in [text.as_str(), "other"] {
            std::fs::write(&file, before).unwrap();
            set_mode(&etc, had.0);
            set_mode(&file, had.1);
            let h = Host::default();
            names_written(&h, &l).unwrap();
            let octal = |(d, f): (u32, u32)| format!("{d:o} {f:o}");
            let of = format!("{}, new text: {}", octal(had), before != text);
            assert_eq!(octal((mode(&etc), mode(&file))), octal(want), "{of}");
            assert_eq!(std::fs::metadata(&file).unwrap().gid(), group);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
            let starts = before != text || want != had;
            assert_eq!(h.ran("systemctl restart caddy"), starts, "{of}: starts");
        }
    }
}

/// A link in the place of Caddy's folder is left alone, and so is the folder it
/// leads to.
#[test]
fn a_link_to_caddys_folder_is_left_alone() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let (etc, to) = (l.root.join("etc/caddy"), l.root.join("elsewhere"));
    std::fs::rename(&etc, &to).unwrap();
    std::os::unix::fs::symlink("../elsewhere", &etc).unwrap();
    set_mode(&to, 0o700);
    names_written(&Host::default(), &l).unwrap();
    assert!(std::fs::symlink_metadata(&etc).unwrap().is_symlink());
    assert_eq!(mode(&to), 0o700, "{:o}", mode(&to));
}

/// Where Caddy's file is a link, the link stays, and the file it leads to is
/// written and opened, also where it was not there.
#[test]
fn a_link_to_caddys_file_stays_a_link() {
    // The mode of the file that a run makes anew is what this umask leaves of it.
    let name = "names::a_link_to_caddys_file_stays_a_link";
    if !testing::under_umask("022", name) {
        return;
    }
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let link = l.root.join("etc/caddy/Caddyfile");
    let file = l.root.join("kept");
    let text = std::fs::read_to_string(&link).unwrap();
    std::fs::rename(&link, &file).unwrap();
    std::os::unix::fs::symlink("../../kept", &link).unwrap();
    for before in [Some(text.as_str()), Some("other"), None] {
        match before {
            Some(before) => std::fs::write(&file, before).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        if before.is_some() {
            set_mode(&file, 0o600);
        }
        names_written(&Host::default(), &l).unwrap();
        let is_link = std::fs::symlink_metadata(&link).unwrap().is_symlink();
        assert!(is_link, "the link is a file now");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert_eq!(mode(&file), 0o644, "the file behind the link");
    }
}

/// A Caddy that somebody stopped stays stopped: its files are what it last
/// started with, so a run has nothing to start.
#[test]
fn a_caddy_stopped_on_purpose_stays_stopped() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let h = Host::default();
    h.answer("systemctl is-active --quiet caddy", 3, "");
    assert!(!names_written(&h, &l).unwrap());
    for start in ["restart caddy", "start caddy", "enable --now caddy"] {
        assert!(!h.ran(&format!("systemctl {start}")), "{start}");
    }
}

/// The record of the last start is gone before the file changes, so a run
/// that ends between the two is made good by the next.
#[test]
fn the_record_of_a_start_goes_before_caddys_file_changes() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    assert!(l.caddy_started().exists());
    // A folder where the file belongs: it cannot be written.
    let caddyfile = l.root.join("etc/caddy/Caddyfile");
    std::fs::remove_file(&caddyfile).unwrap();
    std::fs::create_dir_all(&caddyfile).unwrap();
    names_written(&Host::default(), &l).expect_err("the file is not written");
    assert!(!l.caddy_started().exists());
}

/// A host whose files are right and whose last start is not known, as one
/// that comes from a version without the record, starts Caddy once and says
/// so. The same goes for a record of other files.
#[test]
fn a_host_with_no_record_of_a_start_starts_caddy_once() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    // The file alone is not all Caddy starts with: there is the drop-in too.
    let file = std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).unwrap();
    let file = format!("{:x}\n", Sha256::digest(file));
    for other in [None, Some("other files"), Some(file.as_str())] {
        match other {
            None => std::fs::remove_file(l.caddy_started()).unwrap(),
            Some(text) => std::fs::write(l.caddy_started(), text).unwrap(),
        }
        let h = Host::default();
        let mut said = Vec::new();
        apply(
            &h,
            &l,
            "tehas",
            (bridge(), PREFIX),
            &Sites::default(),
            &mut |line| said.push(line.to_owned()),
        )
        .unwrap();
        assert!(h.ran("systemctl restart caddy"), "{other:?}");
        assert!(
            said.iter()
                .any(|line| line.contains("no record that Caddy started")),
            "{said:?}"
        );
        let h = Host::default();
        assert!(!names_written(&h, &l).unwrap(), "{other:?}");
        assert!(!h.ran("systemctl restart caddy"), "{other:?}");
    }
}

/// A drop-in that changes alone is read by systemd, and Caddy started with
/// it.
#[test]
fn a_changed_drop_in_alone_starts_caddy() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    std::fs::write(l.units().join("caddy.service.d/industry.conf"), "old").unwrap();
    let h = Host::default();
    let sites = Sites::default();
    let changed = apply(&h, &l, "tehas", (bridge(), PREFIX), &sites, &mut |line| {
        assert!(!line.contains("no record that Caddy started"), "{line}");
    });
    assert!(changed.unwrap());
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
}

/// What systemd goes by for `key` of `[Service]`: the last word on it, over the
/// texts in the order in which it reads them.
fn service_says(texts: &[&str], key: &str) -> Option<String> {
    let mut last = None;
    for text in texts {
        let mut section = "";
        for line in text.lines() {
            if line.starts_with('[') {
                section = line;
            }
            let value = line.strip_prefix(key).and_then(|v| v.strip_prefix('='));
            if let Some(value) = value.filter(|_| section == "[Service]") {
                last = Some(value.to_owned());
            }
        }
    }
    last
}

/// A Caddy that is told to end takes nobody new, and waits for each open stream.
/// So the time it has is industry's, over a longer one of the package's unit and
/// where that names none, which is 90 seconds.
#[test]
fn caddy_has_five_seconds_to_end_whatever_its_package_says() {
    let r = root();
    let l = Layout::under(&r);
    names_written(&Host::default(), &l).unwrap();
    let ours = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    for package in [
        "[Service]\nType=notify\nTimeoutStopSec=90s\n",
        "[Service]\nType=notify\n",
    ] {
        let time = service_says(&[package, &ours], "TimeoutStopSec");
        assert_eq!(time.as_deref(), Some("5s"), "{ours}");
    }
}

/// Caddy has started with the files when the record is written: what fails
/// after that does not start it again at each run.
#[test]
fn a_caddy_that_cannot_be_enabled_is_started_once() {
    let r = root();
    let l = Layout::under(&r);
    for starts in [true, false] {
        let h = Host::default();
        h.answer("systemctl is-enabled --quiet caddy", 1, "");
        h.answer("systemctl enable --now caddy", 1, "");
        let e = names_written(&h, &l).expect_err("not enabled");
        assert_eq!(h.ran("systemctl restart caddy"), starts);
        assert!(
            e.contains("Run this again after that: it sets Caddy to start with the host"),
            "{e}"
        );
        assert!(!e.contains("it starts Caddy"), "{e}");
    }
    let h = Host::default();
    h.answer("systemctl restart caddy", 1, "");
    let r = root();
    let l = Layout::under(&r);
    let e = names_written(&h, &l).expect_err("not started");
    assert!(
        e.ends_with("Run this again after that: it starts Caddy"),
        "{e}"
    );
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
        with.contains("default_bind 192.0.2.1"),
        "the bridge's address only"
    );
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
            obeya: Some(obeya_names()),
            annex_views: Vec::new(),
        },
    )
}

const OBEYA_GUARD: &str = "import not_the_obeya";

/// Obeya's address stays where it was: below the 1.x concierge's and the
/// 2.0 ticket wizard's, which stay held.
#[test]
fn obeya_has_the_third_fixed_address() {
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
        "the bridge has the 2.0 wizard's, which stays held"
    );
    assert_eq!(at("192.0.2.252"), "192.0.2.251", "the bridge has Obeya's");
    for b in ["192.0.2.1", "192.0.2.252", "192.0.2.253", "192.0.2.254"] {
        let b: Ipv4Addr = b.parse().unwrap();
        assert_ne!(obeya_address(b), b);
    }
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
}

#[test]
fn obeya_reaches_the_workshop_on_obeya_paths_and_nothing_else() {
    let c = with_obeya();
    let s = site(&c, CHAT_SITE);
    let door = format!(
        "    @denied {{\n        remote_ip {}/{PREFIX}\n        not remote_ip {}\n        \
         not {{\n            remote_ip 192.0.2.252\n            path_regexp ^/annex/obeya/\n        }}\n    }}\n    \
         respond @denied \"{REFUSED}\" 403\n",
        bridge_net(),
        bridge()
    );
    assert!(s.contains(&door), "{s}");
    assert_eq!(s.matches("not {").count(), 1, "one exception: {s}");
    assert!(!s.contains(OBEYA_GUARD), "{s}");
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
        assert_eq!(s.matches(OBEYA_GUARD).count(), 3, "its health too: {s}");
        let host = host.unwrap();
        assert!(refuses(host) && !host.contains("not {"), "{head}: {s}");
    }
}

#[test]
fn with_no_obeya_nothing_changes() {
    let sites = Sites {
        chat: Some(chat()),
        ..Sites::default()
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &sites);
    assert!(!c.contains("obeya"), "{c}");
}

/// Caddy sets the header, whatever the caller wrote, on every way to the
/// workshop and on no other.
#[test]
fn the_workshop_alone_is_told_the_address_a_request_came_from() {
    let sites = Sites {
        chat: Some(WorkshopNames {
            host_sites: true,
            ..chat()
        }),
        gateway: Some("192.0.2.1:8443".parse().unwrap()),
        obeya: Some(obeya_names()),
        annex_views: vec!["obeya".to_owned()],
    };
    let c = caddyfile_of("tehas", bridge(), PREFIX, &sites);
    let told = format!("header_up {CALLER_HEADER} {{remote_host}}\n");
    let ways: Vec<&str> = c.split("reverse_proxy ").skip(1).collect();
    let ours = |way: &&&str| way.contains(&format!("name {CONTAINER}.incus\n"));
    // Both names of the workshop, two factories' /host/*, their two host
    // sites and the annex's view site.
    assert_eq!(ways.iter().filter(ours).count(), 6, "{c}");
    for way in &ways {
        let block = way.split("\n}").next().unwrap();
        assert_eq!(block.contains(&told), ours(&way), "{way}");
        assert!(way.matches("header_up").count() <= 1, "{way}");
        assert_eq!(
            block.contains("import industry-workshop.word\n"),
            ours(&way)
        );
    }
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
    let annex = settings::view::annex::Registry::default()[0].name;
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
    let annex = settings::view::annex::Registry::default()[0].name;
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
