//! The factories' names on the tailnet: Caddy on the bridge address picks
//! the factory by the name's second label from the right.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use common::Host;
use industry::host::layout::Layout;
use industry::host::names::{apply, caddyfile};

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
    let c = caddyfile("tehas", "192.0.2.1".parse().unwrap());
    assert!(c.contains("default_bind 192.0.2.1"), "{c}");
    assert!(c.contains("auto_https off") && c.contains("admin off"));
    let dash = c.find("http://*.tehas {").unwrap();
    let edge = c.find("http://*.*.tehas {").unwrap();
    assert!(c[dash..edge].contains("port 8080") && c[edge..].contains("port 8081"));
    assert_eq!(c.matches("name {labels.1}.incus").count(), 2);
    assert_eq!(c.matches("resolvers 192.0.2.1:53").count(), 2);
}

#[test]
fn apply_installs_caddy_and_twice_changes_nothing() {
    let r = root();
    let l = Layout::under(&r);
    let h = Host::default();
    h.answer("sh -c command -v caddy", 1, "");
    h.answer("systemctl is-enabled --quiet caddy", 1, "");
    let ip = "192.0.2.1".parse().unwrap();
    assert!(apply(&h, &l, "tehas", ip, &mut |_| {}).unwrap());
    assert!(h.ran("apt-get install -y -q caddy"));
    assert!(h.ran("systemctl daemon-reload"));
    assert!(h.ran("systemctl restart caddy"));
    assert!(h.ran("systemctl enable --now caddy"));
    let text = std::fs::read_to_string(r.join("etc/caddy/Caddyfile")).unwrap();
    assert!(text.contains("http://*.tehas"));
    let dropin = std::fs::read_to_string(l.units().join("caddy.service.d/industry.conf")).unwrap();
    assert!(dropin.contains("StartLimitIntervalSec=0") && dropin.contains("Restart=on-failure"));

    let h = Host::default();
    assert!(!apply(&h, &l, "tehas", ip, &mut |_| {}).unwrap());
    assert!(!h.ran("systemctl restart caddy") && !h.ran("apt-get") && !h.ran("systemctl enable"));
    std::fs::remove_dir_all(r).unwrap();
}
