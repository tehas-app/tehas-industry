use serde_json::{Value, json};
use wizard::config::{Config, problems};

fn good() -> Value {
    json!({
        "wizard": {
            "listen": "0.0.0.0:8492",
            "url": "http://wizard.example.org",
            "model": "qwen3.8-flash-next",
            "pool": "main",
            "limits": {
                "messages_per_10_minutes": 20,
                "drafts_per_person": 10,
                "filed_per_person_per_day": 5,
                "tokens_per_factory_per_day": 2000000,
                "messages_per_draft": 80,
                "tokens_per_draft": 200000
            }
        },
        "gateway_url": "http://127.0.0.1:8480",
        "workshop": {"url": "http://127.0.0.1:8490", "landing": "http://industry.example.org"},
        "factories": {
            "acme": {"repo": "acme/app", "project": "acme", "dashboard": "http://acme.example.org"},
            "beta": {"repo": "acme/beta", "project": "beta", "dashboard": null}
        }
    })
}

fn read(v: &Value) -> Config {
    serde_json::from_value(v.clone()).unwrap()
}

#[test]
fn a_good_config_has_no_problems() {
    assert_eq!(problems(&read(&good())), Vec::<String>::new());
}

#[test]
fn a_bad_config_is_refused_with_each_problem() {
    let mut v = good();
    v["factories"]["acme"]["dashboard"] = json!("http://wizard.example.org:8080");
    v["factories"]["beta"]["repo"] = json!("../etc");
    v["workshop"]["landing"] = json!("industry.example.org");
    v["wizard"]["limits"]["drafts_per_person"] = json!(0);
    let p = problems(&read(&v));
    assert_eq!(p.len(), 4, "{p:?}");
    assert!(p.iter().any(|p| p.contains("wizard's own host")));
    // A field this file does not know is refused, not ignored.
    let mut v = good();
    v["factories"]["acme"]["token"] = json!("x");
    assert!(serde_json::from_value::<Config>(v).is_err());
}

/// The gateway's key and the wizard's own go over plain http only to a local
/// address (#1080).
#[test]
fn a_key_goes_over_plain_http_only_to_a_local_address() {
    let mut v = good();
    v["gateway_url"] = json!("http://8.8.8.8:8480");
    v["workshop"]["url"] = json!("http://8.8.8.8:8490");
    let p = problems(&read(&v));
    assert_eq!(p.len(), 2, "{p:?}");
    assert!(p.iter().all(|p| p.contains("use https")), "{p:?}");
    assert!(
        p[0].starts_with("gateway_url") && p[1].starts_with("workshop url"),
        "{p:?}"
    );
}

#[test]
fn the_wizard_takes_no_app() {
    // The workshop mints the read tokens; a config that names an App is refused.
    let mut v = good();
    v["app"] = json!({"id": 1, "installation": 2});
    assert!(serde_json::from_value::<Config>(v).is_err());
}
