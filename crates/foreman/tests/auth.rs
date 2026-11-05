use foreman::auth::{
    Back, COOKIE, IDLE, Oauth, authorize_url, back_of, back_url, callback, clear_cookie, form,
    session_of, set_cookie, shared_domain, unform, wants_data,
};

fn oauth() -> Oauth {
    Oauth {
        client_id: "Iv1.abc".into(),
        client_secret: "never-shown".into(),
        web: "https://github.com/".into(),
        origin: "http://industry.tehas".into(),
    }
}

#[test]
fn the_authorize_url_sends_people_back_to_the_callback() {
    let u = authorize_url(&oauth(), "s123");
    assert!(
        u.starts_with("https://github.com/login/oauth/authorize?client_id=Iv1.abc&"),
        "{u}"
    );
    assert!(
        u.contains("redirect_uri=http%3A%2F%2Findustry.tehas%2Fauth%2Fcallback"),
        "{u}"
    );
    assert!(u.contains("state=s123"));
    assert!(!u.contains("never-shown"), "the secret is in the URL");
    assert_eq!(
        callback("http://industry.tehas/"),
        "http://industry.tehas/auth/callback"
    );
}

#[test]
fn an_oauth_s_debug_holds_no_secret() {
    assert!(!format!("{:?}", oauth()).contains("never-shown"));
    let p = foreman::auth::Person::new("janit".into(), "gho_secret".into());
    assert!(!format!("{p:?}").contains("gho_secret"));
}

#[test]
fn the_cookie_is_shared_by_both_sites_and_http_only() {
    let id = "a".repeat(64);
    let c = set_cookie("http://industry.tehas", &id);
    assert!(c.starts_with(&format!("{COOKIE}={id}; ")), "{c}");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax") && c.contains("Path=/"));
    assert!(c.contains("Domain=tehas"), "{c}");
    assert!(c.contains(&format!("Max-Age={IDLE}")));
    assert!(!c.contains("Secure"), "http has no Secure cookie");
    assert!(set_cookie("https://industry.example.org:8443", &id).contains("Secure"));
    assert!(set_cookie("https://industry.example.org:8443", &id).contains("Domain=example.org"));
    assert!(clear_cookie("http://industry.tehas").contains("Max-Age=0"));
}

#[test]
fn the_shared_domain_is_the_landing_host_less_industry() {
    assert_eq!(
        shared_domain("http://industry.tehas").as_deref(),
        Some("tehas")
    );
    assert_eq!(
        shared_domain("https://industry.a.b:9").as_deref(),
        Some("a.b")
    );
    assert_eq!(shared_domain("http://industry"), None);
    assert_eq!(shared_domain("http://other.tehas"), None);
}

#[test]
fn only_our_cookie_is_read() {
    let id = "0123456789abcdef".repeat(4);
    assert_eq!(
        session_of(&format!("x=1; {COOKIE}={id}; y=2")),
        Some(id.as_str())
    );
    assert_eq!(session_of("x=1"), None);
    assert_eq!(session_of(&format!("{COOKIE}=short")), None);
    assert_eq!(session_of(&format!("{COOKIE}={}", "z".repeat(64))), None);
}

#[test]
fn back_is_a_path_on_our_sites_only() {
    assert_eq!(back_of(false, Some("/factory/acme")).path, "/factory/acme");
    for bad in [
        "//evil.example/x",
        "https://evil.example/",
        "/a\\b",
        "x",
        "/a b",
        "",
    ] {
        assert_eq!(back_of(false, Some(bad)).path, "/", "{bad}");
    }
    assert_eq!(
        back_of(true, None),
        Back {
            chat: true,
            path: "/".into()
        }
    );
    assert_eq!(
        back_url("http://industry.tehas", &back_of(true, Some("/x"))),
        "http://chat.tehas/x"
    );
    assert_eq!(
        back_url("http://industry.tehas", &back_of(false, Some("/x"))),
        "http://industry.tehas/x"
    );
}

#[test]
fn data_answers_401_and_pages_the_sign_in() {
    for p in [
        "/usage.json",
        "/live",
        "/factory/acme/usage.json",
        "/factory/acme/live",
        "/api/factories",
        "/api/acme/events",
    ] {
        assert!(wants_data(p), "{p}");
    }
    for p in ["/", "/factory/acme"] {
        assert!(!wants_data(p), "{p}");
    }
}

#[test]
fn a_query_value_goes_and_comes_back() {
    for s in ["/factory/acme-web", "/a?b=c&d", "ä ö"] {
        assert_eq!(unform(&form(s)).as_deref(), Some(s));
    }
    assert_eq!(unform("%zz"), None);
}
