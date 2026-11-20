use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use concierge::config::{self, Config};
use serde_json::{Value, json};
use testing::TestDir;

fn dir() -> TestDir {
    TestDir::new("concierge-config")
}

fn good() -> Value {
    json!({
        "concierge": {
            "listen": "0.0.0.0:8491",
            "url": "https://concierge.example.org",
            "address_header": "cf-connecting-ip",
            "label": "Ask the concierge",
            "model": "a-model",
            "pool": "main",
            "limits": {
                "tokens_per_day": 500000,
                "conversations_per_day": 100,
                "filed_per_day": 5,
                "messages_per_conversation": 12
            },
            "factories": {
                "acme-web": {
                    "repo": "acme/web",
                    "dashboard": "https://acme-web.example.org",
                    "mcp_url": "http://acme-web.example.org/mcp",
                    "managed": true
                }
            }
        },
        "gateway_url": "http://gateway.example.org:8490",
        "proxy": "192.0.2.10"
    })
}

fn write(d: &Path, v: &Value) -> PathBuf {
    let path = d.join("config.json");
    fs::write(&path, v.to_string()).unwrap();
    path
}

fn load(v: &Value) -> Result<Config, String> {
    config::load(&write(&dir(), v))
}

/// `good()` changed at `pointer`.
fn with(pointer: &str, value: Value) -> Value {
    let mut v = good();
    *v.pointer_mut(pointer).unwrap() = value;
    v
}

#[test]
fn good_config_loads() {
    let c = load(&good()).unwrap();
    assert_eq!(c.gateway_url, "http://gateway.example.org:8490");
    assert_eq!(c.concierge.factories["acme-web"].repo, "acme/web");
}

#[test]
fn config_round_trips() {
    let c = load(&good()).unwrap();
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<Config>(&text).unwrap(), c);
}

/// A file from an older `concierge create` has no `proxy`. It is refused
/// with the fix, not served with every visitor counted as one (#1306).
#[test]
fn a_config_without_a_proxy_is_refused_with_the_fix() {
    let mut v = good();
    v.as_object_mut().unwrap().remove("proxy");
    let err = load(&v).unwrap_err();
    assert!(err.contains("proxy is missing"), "{err}");
    assert!(err.contains("industry concierge create"), "{err}");
}

#[test]
fn missing_file_is_refused() {
    let err = config::load(&dir().join("none.json")).unwrap_err();
    assert!(err.contains("none.json"), "{err}");
}

#[test]
fn not_json_is_refused() {
    let d = dir();
    let path = d.join("config.json");
    fs::write(&path, "not json").unwrap();
    assert!(config::load(&path).is_err());
}

#[test]
fn unknown_field_is_refused() {
    let mut v = good();
    v["extra"] = json!(1);
    assert!(load(&v).is_err());
    let mut v = good();
    v["concierge"]["extra"] = json!(1);
    assert!(load(&v).is_err());
    let mut v = good();
    v["concierge"]["factories"]["acme-web"]["extra"] = json!(1);
    assert!(load(&v).is_err());
}

#[test]
fn what_settings_checked_is_checked_again() {
    let bad = [
        ("/gateway_url", json!("ftp://gateway")),
        ("/gateway_url", json!("")),
        // The gateway key and a factory's MCP key go over plain http only to
        // a local address (#1082).
        ("/gateway_url", json!("http://8.8.8.8:8480")),
        (
            "/concierge/factories/acme-web/mcp_url",
            json!("http://8.8.8.8/mcp"),
        ),
        ("/concierge/listen", json!("0.0.0.0:0")),
        (
            "/concierge/url",
            json!("https://concierge.example.org/path"),
        ),
        (
            "/concierge/url",
            json!("https://user@concierge.example.org"),
        ),
        ("/concierge/url", json!("https://concierge.example.org/")),
        ("/concierge/address_header", json!("cf connecting ip")),
        ("/concierge/address_header", json!("x-a\r\nx-b")),
        ("/concierge/label", json!("")),
        ("/concierge/label", json!("-starts-as-an-option")),
        ("/concierge/label", json!("a\nb")),
        ("/concierge/model", json!("")),
        ("/concierge/model", json!("a model")),
        ("/concierge/pool", json!("")),
        ("/concierge/pool", json!("../other")),
        ("/concierge/limits/tokens_per_day", json!(0)),
        ("/concierge/limits/conversations_per_day", json!(0)),
        ("/concierge/limits/filed_per_day", json!(0)),
        ("/concierge/limits/messages_per_conversation", json!(0)),
        ("/concierge/factories", json!({})),
        ("/concierge/factories/acme-web/repo", json!("acme")),
        ("/concierge/factories/acme-web/repo", json!("acme/web/more")),
        (
            "/concierge/factories/acme-web/dashboard",
            json!("*.example.org"),
        ),
        (
            "/concierge/factories/acme-web/dashboard",
            json!("https://user@acme-web.example.org"),
        ),
        (
            "/concierge/factories/acme-web/dashboard",
            json!("https://concierge.example.org:8443"),
        ),
        ("/concierge/factories/acme-web/mcp_url", json!("not a url")),
        (
            "/concierge/factories/acme-web/mcp_url",
            json!("https://user:key@acme-web.example.org/mcp"),
        ),
    ];
    for (pointer, value) in bad {
        let shown = value.to_string();
        assert!(load(&with(pointer, value)).is_err(), "{pointer} {shown}");
    }
}

#[test]
fn a_factory_may_not_take_the_service_s_name_or_a_bad_one() {
    for name in ["concierge", "Not-A-Name", "a/b", ""] {
        let mut v = good();
        let f = v["concierge"]["factories"]["acme-web"].take();
        v["concierge"]["factories"] = json!({ name: f });
        assert!(load(&v).is_err(), "{name}");
    }
}

#[test]
fn an_app_of_its_own_is_not_a_setting() {
    let mut v = good();
    v["concierge"]["app"] = json!({"id": 1});
    assert!(
        load(&v).is_err(),
        "the concierge acts as the industry's app"
    );
}

#[test]
fn every_problem_is_listed() {
    let mut v = with("/concierge/label", json!(""));
    v["concierge"]["pool"] = json!("");
    let err = load(&v).unwrap_err();
    assert!(err.contains("label") && err.contains("pool"), "{err}");
}

/// A secret file of `mode`. Not `write_exe`: `config::secret` reads it and
/// never exec's it, so no fork can hold it, and the mode is what each test
/// asserts. The file lives as long as the `TestDir` beside it.
fn secret_file(mode: u32, text: &str) -> (TestDir, PathBuf) {
    let d = dir();
    let path = d.join("secret");
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    (d, path)
}

#[test]
fn secret_reads_a_file_of_mode_600() {
    let (_d, path) = secret_file(0o600, "  a-secret\n");
    assert_eq!(config::secret(&path).unwrap(), "a-secret");
}

#[test]
fn secret_of_a_wider_mode_is_refused_and_not_shown() {
    let (_d, path) = secret_file(0o644, "a-secret");
    let err = config::secret(&path).unwrap_err();
    assert!(err.contains("600"), "{err}");
    assert!(
        !err.contains("a-secret\n") && !err.ends_with("a-secret"),
        "{err}"
    );
}

#[test]
fn a_secret_may_be_read_by_a_group_only_if_root_owns_it() {
    // Root's file, read through the service's group, is one the service
    // cannot write. A file the service owns has no such excuse.
    assert!(config::secret_mode_ok(0o600, 1000));
    assert!(config::secret_mode_ok(0o400, 1000));
    assert!(config::secret_mode_ok(0o640, 0));
    assert!(config::secret_mode_ok(0o440, 0));
    assert!(!config::secret_mode_ok(0o640, 1000));
    assert!(!config::secret_mode_ok(0o660, 0));
    assert!(!config::secret_mode_ok(0o644, 0));
    assert!(!config::secret_mode_ok(0o604, 1000));
}

#[test]
fn empty_secret_is_refused() {
    let (_d, path) = secret_file(0o600, " \n");
    assert!(config::secret(&path).is_err());
}
