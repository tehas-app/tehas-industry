use std::sync::{Arc, Mutex};

use workshop::auth::{
    COOKIE, Exchange, IDLE, NONCE, Oauth, STATE_TTL, SignIn, back_of, callback, clear_cookie,
    clear_nonce, form, nonce_cookie, same_origin, session_of, set_cookie, unform, wants_data,
};

/// The forge's side of a sign-in, faked: its page names the state as
/// GitHub's does, and the code `good` is janit's; any other is refused.
/// It keeps the codes it was asked to trade.
#[derive(Default)]
struct Forge {
    codes: Mutex<Vec<String>>,
}

impl SignIn for Forge {
    fn authorize_url(&self, _: &Oauth, site: &str, state: &str) -> String {
        format!(
            "https://forge.example/authorize?state={state}&back={}",
            form(&callback(site))
        )
    }

    fn exchange<'a>(&'a self, _: &'a Oauth, code: &'a str) -> Exchange<'a> {
        Box::pin(async move {
            self.codes.lock().unwrap().push(code.to_owned());
            if code == "good" {
                Ok(Person::new("janit".into(), "gho_secret".into()))
            } else {
                Err("the forge refused the sign-in".to_owned())
            }
        })
    }
}

fn oauth() -> Oauth {
    Oauth {
        client_id: "Iv1.abc".into(),
        client_secret: "never-shown".into(),
        web: "https://github.com/".into(),
        origin: "http://industry.tehas".into(),
    }
}

#[test]
fn each_site_has_its_own_origin_and_callback() {
    assert_eq!(oauth().site(false), "http://industry.tehas");
    assert_eq!(oauth().site(true), "http://chat.tehas");
    assert_eq!(
        callback("http://chat.tehas/"),
        "http://chat.tehas/auth/callback"
    );
}

#[test]
fn an_oauth_s_debug_holds_no_secret() {
    assert!(!format!("{:?}", oauth()).contains("never-shown"));
    let p = Person::new("janit".into(), "gho_secret".into());
    assert!(!format!("{p:?}").contains("gho_secret"));
}

#[test]
fn the_cookie_is_host_only_and_http_only() {
    // A Domain on a one-label name such as tehas is refused by browsers, and
    // where it is taken it reaches every factory's dashboard under the name.
    let id = "a".repeat(64);
    let c = set_cookie("http://industry.tehas", &id);
    assert!(c.starts_with(&format!("{COOKIE}={id}; ")), "{c}");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax") && c.contains("Path=/"));
    assert!(!c.contains("Domain"), "{c}");
    assert!(c.contains(&format!("Max-Age={IDLE}")));
    assert!(!c.contains("Secure"), "http has no Secure cookie");
    assert!(set_cookie("https://industry.example.org:8443", &id).contains("Secure"));
    assert!(!set_cookie("https://industry.example.org", &id).contains("Domain"));
    assert!(clear_cookie("http://industry.tehas").contains("Max-Age=0"));
}

#[test]
fn the_nonce_cookie_goes_to_the_sign_in_s_paths_only() {
    let c = nonce_cookie("http://chat.tehas", "n1");
    assert!(
        c.starts_with(&format!("{NONCE}=n1; Path=/auth; HttpOnly; SameSite=Lax")),
        "{c}"
    );
    assert!(c.contains(&format!("Max-Age={STATE_TTL}")));
    assert!(!c.contains("Domain"));
    assert!(clear_nonce("http://chat.tehas").contains("Max-Age=0"));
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
    assert!(same_origin(Some("http://chat.tehas"), "http://chat.tehas"));
    assert!(!same_origin(
        Some("http://evil.example"),
        "http://chat.tehas"
    ));
    assert!(!same_origin(
        Some("http://industry.tehas"),
        "http://chat.tehas"
    ));
    assert!(!same_origin(None, "http://chat.tehas"));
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
        "/api/ticket/7",
        "/api/ticket/7/events",
    ] {
        assert!(wants_data(p), "{p}");
    }
    for p in ["/", "/factory/acme", "/host/ticket/7"] {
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
    let auth = Auth::new(oauth(), Arc::new(Forge::default()));
    let site = oauth().site(false);
    for _ in 0..workshop::auth::STATES_MAX + 50 {
        auth.start(&site, "/", 1_000).unwrap();
    }
    assert_eq!(auth.pending(), workshop::auth::STATES_MAX);
    // A real person's start still goes through, after the flood.
    assert!(auth.start(&site, "/", 1_100).is_ok());
    assert_eq!(auth.pending(), workshop::auth::STATES_MAX);
    // Expired starts are swept before any is dropped.
    auth.start(&site, "/", 1_100 + STATE_TTL + 1).unwrap();
    assert_eq!(auth.pending(), 1);
}

// --- The forge's side, through SignIn ----------------------------------------

/// A sign-in started on the landing site: its state, and the browser's
/// cookie that holds its nonce.
fn started(a: &Auth) -> (String, String) {
    let s = a
        .start("http://industry.tehas", "/acme-web", 1_000)
        .unwrap();
    let state = s.url.split("state=").nth(1).unwrap();
    let state = state[..state.find('&').unwrap()].to_owned();
    (state, format!("{NONCE}={}", s.nonce))
}

#[tokio::test]
async fn a_sign_in_s_code_is_traded_through_its_sign_in() {
    let forge = Arc::new(Forge::default());
    let a = Auth::new(oauth(), Arc::clone(&forge));
    let (state, nonce) = started(&a);
    let (id, back) = a
        .finish("http://industry.tehas", "good", &state, Some(&nonce), 1_001)
        .await
        .unwrap();
    assert_eq!(back, "/acme-web");
    let p = a.person(Some(&format!("{COOKIE}={id}")), 1_002).unwrap();
    assert_eq!((p.login.as_str(), p.token()), ("janit", "gho_secret"));
    assert_eq!(*forge.codes.lock().unwrap(), ["good"]);
}

#[tokio::test]
async fn a_code_the_sign_in_refuses_opens_no_session() {
    let forge = Arc::new(Forge::default());
    let a = Auth::new(oauth(), Arc::clone(&forge));
    let (state, nonce) = started(&a);
    let e = a
        .finish("http://industry.tehas", "bad", &state, Some(&nonce), 1_001)
        .await
        .unwrap_err();
    assert_eq!(e, "the forge refused the sign-in");
    assert_eq!(*forge.codes.lock().unwrap(), ["bad"]);
}

#[tokio::test]
async fn nothing_is_traded_for_a_code_of_another_shape_or_a_state_not_ours() {
    let forge = Arc::new(Forge::default());
    let a = Auth::new(oauth(), Arc::clone(&forge));
    let (state, nonce) = started(&a);
    let e = a
        .finish(
            "http://industry.tehas",
            "go od",
            &state,
            Some(&nonce),
            1_001,
        )
        .await
        .unwrap_err();
    assert_eq!(e, "GitHub's answer holds no code");
    let (state, nonce) = started(&a);
    assert!(
        a.finish("http://chat.tehas", "good", &state, Some(&nonce), 1_001)
            .await
            .is_err(),
        "another site's state"
    );
    let (state, _) = started(&a);
    assert!(
        a.finish("http://industry.tehas", "good", &state, None, 1_001)
            .await
            .is_err(),
        "no nonce"
    );
    assert!(
        forge.codes.lock().unwrap().is_empty(),
        "the forge was asked"
    );
}

// --- Sign-in inside a frame (spec 2026-11-06-ticket-wizard.md) ---------------

use workshop::auth::{Auth, HANDOFF_TTL, Person, Seat, challenge};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn auth() -> Auth {
    Auth::new(oauth(), Arc::new(Forge::default()))
}

fn janit() -> Person {
    Person::new("janit".into(), "gho_secret".into())
}

#[test]
fn a_challenge_is_the_base64url_sha256_of_its_verifier() {
    // RFC 7636, appendix B.
    assert_eq!(
        challenge(VERIFIER),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn a_frame_code_is_used_once() {
    let a = auth();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a
        .frame_take(Seat::Wizard, &code, VERIFIER, 1_010)
        .expect("a frame session");
    assert_eq!(
        a.frame_person(Seat::Wizard, &id, 1_020).unwrap().login,
        "janit"
    );
    assert_eq!(
        a.frame_person(Seat::Wizard, &id, 1_020).unwrap().token(),
        "gho_secret"
    );
    assert_eq!(a.frame_take(Seat::Wizard, &code, VERIFIER, 1_011), None);
}

#[test]
fn a_frame_code_needs_its_verifier() {
    let a = auth();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let other = "x".repeat(43);
    assert_eq!(a.frame_take(Seat::Wizard, &code, &other, 1_001), None);
    // A wrong verifier uses the code up: no one gets to guess twice.
    assert_eq!(a.frame_take(Seat::Wizard, &code, VERIFIER, 1_002), None);
    // A verifier too short to be one is refused, even with its own challenge.
    let short = "abc";
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(short), 1_000)
        .unwrap();
    assert_eq!(a.frame_take(Seat::Wizard, &code, short, 1_001), None);
    assert_eq!(
        a.frame_take(Seat::Wizard, "not-a-code", VERIFIER, 1_001),
        None
    );
}

#[test]
fn a_frame_code_is_dead_after_a_minute() {
    let a = auth();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert_eq!(
        a.frame_take(Seat::Wizard, &code, VERIFIER, 1_000 + HANDOFF_TTL + 1),
        None
    );
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert!(
        a.frame_take(Seat::Wizard, &code, VERIFIER, 1_000 + HANDOFF_TTL)
            .is_some()
    );
}

#[test]
fn a_frame_session_ends_when_idle() {
    let a = auth();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a.frame_take(Seat::Wizard, &code, VERIFIER, 1_000).unwrap();
    assert!(a.frame_person(Seat::Wizard, &id, 1_000 + IDLE).is_some());
    assert!(
        a.frame_person(Seat::Wizard, &id, 1_000 + 2 * IDLE + 1)
            .is_none()
    );
    assert!(a.frame_person(Seat::Wizard, "nope", 1_000).is_none());
}

#[test]
fn sign_out_ends_frame_sessions() {
    let a = auth();
    let landing = a.session_for(janit(), 1_000).unwrap();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Wizard, &code, VERIFIER, 1_001).unwrap();
    let other = Person::new("someone".into(), "gho_other".into());
    let code = a
        .frame_code(Seat::Wizard, &other, &challenge(VERIFIER), 1_000)
        .unwrap();
    let theirs = a.frame_take(Seat::Wizard, &code, VERIFIER, 1_001).unwrap();
    a.sign_out(Some(&format!("{COOKIE}={landing}")));
    assert!(a.frame_person(Seat::Wizard, &frame, 1_002).is_none());
    assert!(a.frame_person(Seat::Wizard, &theirs, 1_002).is_some());
    assert!(
        a.person(Some(&format!("{COOKIE}={landing}")), 1_002)
            .is_none()
    );
}

#[test]
fn a_frame_session_is_no_cookie_session() {
    let a = auth();
    let code = a
        .frame_code(Seat::Wizard, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Wizard, &code, VERIFIER, 1_001).unwrap();
    assert!(
        a.person(Some(&format!("{COOKIE}={frame}")), 1_002)
            .is_none()
    );
}

#[test]
fn the_wizard_key_is_compared_whole_and_never_shown() {
    let w = workshop::auth::WizardAccess::new("http://wizard.tehas".into(), "k-secret".into());
    assert!(w.admits(Some("k-secret")));
    for bad in [
        None,
        Some(""),
        Some("k-secre"),
        Some("k-secret "),
        Some("K-SECRET"),
    ] {
        assert!(!w.admits(bad), "{bad:?}");
    }
    assert!(!format!("{w:?}").contains("k-secret"));
}

#[test]
fn a_frame_code_and_session_belong_to_one_seat() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    // The wrong seat uses the code up, as a wrong verifier does.
    assert_eq!(a.frame_take(Seat::Wizard, &code, VERIFIER, 1_001), None);
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
    let code = a
        .frame_code(Seat::Obeya, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    assert_eq!(
        a.frame_person(Seat::Obeya, &id, 1_002).unwrap().login,
        "janit"
    );
    assert!(a.frame_person(Seat::Wizard, &id, 1_002).is_none());
    assert!(a.frame_alive(Seat::Obeya, &id, 1_002));
    assert!(!a.frame_alive(Seat::Wizard, &id, 1_002));
    // Ending it takes its own seat too, and ends that one session alone.
    let code = a
        .frame_code(Seat::Obeya, &janit(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let other = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    assert!(!a.frame_end(Seat::Wizard, &id));
    assert!(a.frame_end(Seat::Obeya, &id));
    assert!(!a.frame_end(Seat::Obeya, &id));
    assert!(a.frame_person(Seat::Obeya, &id, 1_003).is_none());
    assert!(a.frame_person(Seat::Obeya, &other, 1_003).is_some());
}

// --- A factory site (spec 2026-11-08-host-bridge.md) -------------------------

fn with_sites() -> Auth {
    auth().with_factories(["acme-web".to_owned()])
}

#[test]
fn a_factory_site_is_one_of_workshop_on_the_landing_suffix() {
    let a = with_sites();
    assert_eq!(
        a.factory_site("acme-web").as_deref(),
        Some("http://acme-web.tehas")
    );
    assert_eq!(a.factory_site("acme-api"), None, "not in [workshop]");
    assert_eq!(auth().factory_site("acme-web"), None, "none given, none");
}

#[test]
fn only_the_chat_and_host_sites_may_ask_for_a_hand_off() {
    let a = with_sites().with_host_sites(true);
    for site in ["http://chat.tehas", "http://acme-web-host.tehas"] {
        let s = a.ask(site, "/x", 1_000).unwrap();
        assert!(
            s.url.starts_with("http://industry.tehas/auth/pass?state="),
            "{}",
            s.url
        );
    }
    // A factory's own site holds no session, so it asks for none (#816).
    for site in [
        "http://acme-web.tehas",
        "http://industry.tehas",
        "http://acme-api.tehas",
        "http://acme-api-host.tehas",
        "http://acme-web.evil.example",
        "https://acme-web-host.tehas",
        "http://acme-web-host.tehas.evil",
        "http://evil.example",
        "",
    ] {
        assert!(a.ask(site, "/x", 1_000).is_err(), "{site}");
    }
    // Without a label there is no host site to ask either.
    assert!(
        with_sites()
            .ask("http://acme-web.tehas", "/x", 1_000)
            .is_err()
    );
}

/// The state in a hand-off's URL.
fn state_of(url: &str) -> &str {
    url.split("state=").nth(1).unwrap()
}

#[test]
fn the_chat_s_hand_off_is_as_before() {
    let a = with_sites();
    let landing = a.session_for(janit(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a
        .ask("http://chat.tehas", "/acme-web/ticket/7", 1_000)
        .unwrap();
    let to = a
        .pass(state_of(&asked.url), Some(&cookie), 1_001)
        .unwrap()
        .unwrap();
    assert!(to.starts_with("http://chat.tehas/auth/take?code="), "{to}");
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{NONCE}={}", asked.nonce);
    assert!(
        a.take("http://acme-web.tehas", code, Some(&nonce), 1_002)
            .is_err(),
        "a factory site takes no code the chat asked for"
    );
}

#[test]
fn a_github_sign_in_s_state_is_no_hand_off() {
    let a = with_sites();
    let landing = a.session_for(janit(), 1_000).unwrap();
    let started = a.start("http://industry.tehas", "/", 1_000).unwrap();
    let state = started.url.split("state=").nth(1).unwrap();
    let state = &state[..state.find('&').unwrap()];
    assert!(
        a.pass(state, Some(&format!("{COOKIE}={landing}")), 1_001)
            .is_err()
    );
}

// --- The host site (spec 2026-11-08-host-bridge.md, "The host site") ---------

use workshop::auth::{
    HOST_COOKIE, HOST_NONCE, clear_host_site_cookie, clear_host_site_nonce, host_names,
    host_site_cookie, host_site_nonce_cookie,
};

fn with_host_sites() -> Auth {
    with_sites().with_host_sites(true)
}

#[test]
fn a_host_site_is_a_sibling_of_its_factory_s_site() {
    let a = with_host_sites();
    assert_eq!(
        a.host_site("acme-web").as_deref(),
        Some("http://acme-web-host.tehas")
    );
    assert_eq!(a.host_site("acme-api"), None, "not in [workshop]");
    assert_eq!(with_sites().host_site("acme-web"), None, "no label, none");
    assert_eq!(a.host_factory("acme-web-host"), Some("acme-web"));
    for first in [
        "acme-web",
        "acme-api-host",
        "host",
        "-host",
        "acme-web-hostx",
    ] {
        assert_eq!(a.host_factory(first), None, "{first}");
    }
}

#[test]
fn a_host_site_s_cookies_take_the_host_prefix_on_https() {
    let id = "a".repeat(64);
    assert_eq!(
        host_names("https://acme-web-host.example.org"),
        (HOST_COOKIE, HOST_NONCE)
    );
    assert_eq!(host_names("http://acme-web-host.tehas"), (COOKIE, NONCE));
    assert_eq!(HOST_COOKIE, "__Host-industry_session");
    let c = host_site_cookie("https://acme-web-host.example.org", &id);
    assert!(
        c.starts_with(&format!(
            "{HOST_COOKIE}={id}; Path=/; HttpOnly; SameSite=Lax"
        )) && c.ends_with("; Secure")
            && !c.contains("Domain"),
        "{c}"
    );
    let n = host_site_nonce_cookie("https://acme-web-host.example.org", "n1");
    assert!(
        n.starts_with(&format!("{HOST_NONCE}=n1; Path=/;")) && n.contains("Secure"),
        "{n}"
    );
    let site = "https://acme-web-host.example.org";
    assert!(clear_host_site_cookie(site).starts_with(&format!("{HOST_COOKIE}=;")));
    assert!(clear_host_site_nonce(site).contains("Max-Age=0"));
    let c = host_site_cookie("http://acme-web-host.tehas", &id);
    assert!(
        c.starts_with(&format!("{COOKIE}={id}; Path=/;")) && !c.contains("Secure"),
        "{c}"
    );
}

#[test]
fn with_host_sites_only_a_host_site_and_the_chat_ask_for_a_hand_off() {
    let a = with_host_sites();
    for site in ["http://chat.tehas", "http://acme-web-host.tehas"] {
        assert!(a.ask(site, "/x", 1_000).is_ok(), "{site}");
    }
    for site in [
        "http://acme-web.tehas",
        "http://acme-api-host.tehas",
        "https://acme-web-host.tehas",
        "http://acme-web-host.tehas.evil",
    ] {
        assert!(a.ask(site, "/x", 1_000).is_err(), "{site}");
    }
}

#[test]
fn an_https_host_site_reads_its_prefixed_cookie_alone() {
    let mut o = oauth();
    o.origin = "https://industry.example.org".into();
    let a = Auth::new(o, Arc::new(Forge::default()))
        .with_factories(["acme-web".to_owned()])
        .with_host_sites(true);
    let site = "https://acme-web-host.example.org";
    let landing = a.session_for(janit(), 1_000).unwrap();
    let asked = a.ask(site, "/ticket/7", 1_000).unwrap();
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to
        .strip_prefix("https://acme-web-host.example.org/auth/take?code=")
        .unwrap_or_else(|| panic!("{to}"));
    // The nonce without the prefix, as another name could set it, is none.
    let plain = format!("{NONCE}={}", asked.nonce);
    assert!(a.take(site, code, Some(&plain), 1_002).is_err());
    let asked = a.ask(site, "/ticket/7", 1_000).unwrap();
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{HOST_NONCE}={}", asked.nonce);
    let (id, back) = a.take(site, code, Some(&nonce), 1_002).unwrap();
    assert_eq!(back, "/ticket/7");
    assert!(
        a.person_at(site, Some(&format!("{COOKIE}={id}")), 1_003)
            .is_none()
    );
    let mine = format!("{HOST_COOKIE}={id}");
    assert_eq!(
        a.person_at(site, Some(&mine), 1_003).unwrap().login,
        "janit"
    );
    a.sign_out_at(site, Some(&mine));
    assert!(a.person_at(site, Some(&mine), 1_004).is_none());
}

#[test]
fn a_terminal_code_reads_plainly() {
    use workshop::auth::terminal_code;
    assert_eq!(terminal_code(&[0, 1, 2, 3, 28, 29, 30, 31]), "ABCD-6789");
    // Each byte picks one of 32 letters, so every byte value is a letter.
    assert_eq!(terminal_code(&[32, 255, 64, 96, 0, 0, 0, 0]), "A9AA-AAAA");
}
