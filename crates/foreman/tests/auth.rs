use foreman::auth::{
    COOKIE, IDLE, NONCE, Oauth, STATE_TTL, authorize_url, back_of, callback, clear_cookie,
    clear_nonce, form, nonce_cookie, same_origin, session_of, set_cookie, unform, wants_data,
};

fn oauth() -> Oauth {
    Oauth {
        client_id: "Iv1.abc".into(),
        client_secret: "never-shown".into(),
        web: "https://github.com/".into(),
        origin: "http://industry.koala".into(),
    }
}

#[test]
fn each_site_has_its_own_origin_and_callback() {
    assert_eq!(oauth().site(false), "http://industry.koala");
    assert_eq!(oauth().site(true), "http://chat.koala");
    assert_eq!(
        callback("http://chat.koala/"),
        "http://chat.koala/auth/callback"
    );
}

#[test]
fn the_authorize_url_sends_people_back_to_the_site_they_came_from() {
    let u = authorize_url(&oauth(), "http://chat.koala", "s123");
    assert!(
        u.starts_with("https://github.com/login/oauth/authorize?client_id=Iv1.abc&"),
        "{u}"
    );
    assert!(
        u.contains("redirect_uri=http%3A%2F%2Fchat.koala%2Fauth%2Fcallback"),
        "{u}"
    );
    assert!(u.contains("state=s123"));
    assert!(!u.contains("never-shown"), "the secret is in the URL");
}

#[test]
fn an_oauth_s_debug_holds_no_secret() {
    assert!(!format!("{:?}", oauth()).contains("never-shown"));
    let p = foreman::auth::Person::new("janit".into(), "gho_secret".into());
    assert!(!format!("{p:?}").contains("gho_secret"));
}

#[test]
fn the_cookie_is_host_only_and_http_only() {
    // A Domain on a one-label name such as koala is refused by browsers, and
    // where it is taken it reaches every factory's dashboard under the name.
    let id = "a".repeat(64);
    let c = set_cookie("http://industry.koala", &id);
    assert!(c.starts_with(&format!("{COOKIE}={id}; ")), "{c}");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax") && c.contains("Path=/"));
    assert!(!c.contains("Domain"), "{c}");
    assert!(c.contains(&format!("Max-Age={IDLE}")));
    assert!(!c.contains("Secure"), "http has no Secure cookie");
    assert!(set_cookie("https://industry.example.org:8443", &id).contains("Secure"));
    assert!(!set_cookie("https://industry.example.org", &id).contains("Domain"));
    assert!(clear_cookie("http://industry.koala").contains("Max-Age=0"));
}

#[test]
fn the_nonce_cookie_goes_to_the_sign_in_s_paths_only() {
    let c = nonce_cookie("http://chat.koala", "n1");
    assert!(
        c.starts_with(&format!("{NONCE}=n1; Path=/auth; HttpOnly; SameSite=Lax")),
        "{c}"
    );
    assert!(c.contains(&format!("Max-Age={STATE_TTL}")));
    assert!(!c.contains("Domain"));
    assert!(clear_nonce("http://chat.koala").contains("Max-Age=0"));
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
fn back_is_a_path_on_the_same_site_only() {
    assert_eq!(back_of(Some("/factory/acme")), "/factory/acme");
    for bad in [
        "//evil.example/x",
        "https://evil.example/",
        "/a\\b",
        "x",
        "/a b",
        "",
    ] {
        assert_eq!(back_of(Some(bad)), "/", "{bad}");
    }
    assert_eq!(back_of(None), "/");
}

#[test]
fn sign_out_takes_the_site_s_own_origin_only() {
    assert!(same_origin(Some("http://chat.koala"), "http://chat.koala"));
    assert!(!same_origin(
        Some("http://evil.example"),
        "http://chat.koala"
    ));
    assert!(!same_origin(
        Some("http://industry.koala"),
        "http://chat.koala"
    ));
    assert!(!same_origin(None, "http://chat.koala"));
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

#[test]
fn a_flood_of_starts_drops_the_oldest_and_locks_no_one_out() {
    use std::sync::Arc;
    let gh = Arc::new(foreman::github::Gh::new(1, 2, String::new()));
    let auth = foreman::auth::Auth::new(oauth(), gh);
    let site = oauth().site(false);
    for _ in 0..foreman::auth::STATES_MAX + 50 {
        auth.start(&site, "/", 1_000).unwrap();
    }
    assert_eq!(auth.pending(), foreman::auth::STATES_MAX);
    // A real person's start still goes through, after the flood.
    assert!(auth.start(&site, "/", 1_100).is_ok());
    assert_eq!(auth.pending(), foreman::auth::STATES_MAX);
    // Expired starts are swept before any is dropped.
    auth.start(&site, "/", 1_100 + STATE_TTL + 1).unwrap();
    assert_eq!(auth.pending(), 1);
}
