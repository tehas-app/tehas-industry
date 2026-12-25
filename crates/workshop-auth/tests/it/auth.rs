use workshop_auth::{
    COOKIE, IDLE, NONCE, STATE_TTL, Sites, back_of, callback, clear_cookie, clear_nonce, form,
    nonce_cookie, same_origin, session_of, set_cookie, unform, wants_data,
};

/// The forge's sign-in page for `state` on `site`, faked as the caller
/// makes it (the workshop through tehas's identity port).
fn link(site: &str) -> impl FnOnce(&str) -> Result<String, String> + '_ {
    move |state| {
        Ok(format!(
            "https://forge.example/authorize?state={state}&back={}",
            form(&callback(site))
        ))
    }
}

fn sites() -> Sites {
    Sites {
        origin: "http://industry.tehas".into(),
    }
}

#[test]
fn each_site_has_its_own_origin_and_callback() {
    assert_eq!(sites().site(false), "http://industry.tehas");
    assert_eq!(sites().site(true), "http://chat.tehas");
    assert_eq!(
        callback("http://chat.tehas/"),
        "http://chat.tehas/auth/callback"
    );
}

#[test]
fn a_person_s_debug_holds_no_token() {
    let p = Person::new("jules".into(), "gho_secret".into());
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
    let auth = Auth::new(sites());
    let site = sites().site(false);
    for _ in 0..workshop_auth::STATES_MAX + 50 {
        auth.start(&site, "/", 1_000, link(&site)).unwrap();
    }
    assert_eq!(auth.pending(), workshop_auth::STATES_MAX);
    // A real person's start still goes through, after the flood.
    assert!(auth.start(&site, "/", 1_100, link(&site)).is_ok());
    assert_eq!(auth.pending(), workshop_auth::STATES_MAX);
    // Expired starts are swept before any is dropped.
    auth.start(&site, "/", 1_100 + STATE_TTL + 1, link(&site))
        .unwrap();
    assert_eq!(auth.pending(), 1);
}

// --- The forge's side, which the caller trades the code with -----------------

/// A sign-in started on the landing site: its state, and the browser's
/// cookie that holds its nonce.
fn started(a: &Auth) -> (String, String) {
    let s = a
        .start(
            "http://industry.tehas",
            "/acme-web",
            1_000,
            link("http://industry.tehas"),
        )
        .unwrap();
    let state = s.url.split("state=").nth(1).unwrap();
    let state = state[..state.find('&').unwrap()].to_owned();
    (state, format!("{NONCE}={}", s.nonce))
}

#[test]
fn a_sign_in_s_code_comes_back_for_the_caller_to_trade() {
    let a = Auth::new(sites());
    let (state, nonce) = started(&a);
    let f = a
        .finish("http://industry.tehas", "good", &state, Some(&nonce), 1_001)
        .unwrap();
    assert_eq!((f.code.as_str(), f.path.as_str()), ("good", "/acme-web"));
    assert!(
        !format!("{f:?}").contains("good"),
        "the code is no log line"
    );
    let id = a
        .open_session(Person::new("jules".into(), "gho_secret".into()), 1_001)
        .unwrap();
    let p = a.person(Some(&format!("{COOKIE}={id}")), 1_002).unwrap();
    assert_eq!((p.login.as_str(), p.token()), ("jules", "gho_secret"));
    assert!(
        a.finish("http://industry.tehas", "good", &state, Some(&nonce), 1_003)
            .is_err(),
        "a state is used once"
    );
}

#[test]
fn a_link_the_caller_cannot_make_starts_no_sign_in() {
    let a = Auth::new(sites());
    let e = a
        .start("http://industry.tehas", "/", 1_000, |_| {
            Err("no sign-in here".to_owned())
        })
        .unwrap_err();
    assert_eq!(e, "no sign-in here");
    assert_eq!(a.pending(), 0, "its state is not kept");
}

#[test]
fn nothing_is_traded_for_a_code_of_another_shape_or_a_state_not_ours() {
    let a = Auth::new(sites());
    let (state, nonce) = started(&a);
    let e = a
        .finish(
            "http://industry.tehas",
            "go od",
            &state,
            Some(&nonce),
            1_001,
        )
        .unwrap_err();
    assert_eq!(e, "the sign-in's answer holds no code");
    let (state, nonce) = started(&a);
    assert!(
        a.finish("http://chat.tehas", "good", &state, Some(&nonce), 1_001)
            .is_err(),
        "another site's state"
    );
    let (state, _) = started(&a);
    assert!(
        a.finish("http://industry.tehas", "good", &state, None, 1_001)
            .is_err(),
        "no nonce"
    );
}

// --- Sign-in inside a frame (tehas-obeya's spec 2026-11-18-obeya.md) ----------

use workshop_auth::{Auth, HANDOFF_TTL, Person, Seat, answers, challenge};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn auth() -> Auth {
    Auth::new(sites())
}

fn jules() -> Person {
    Person::new("jules".into(), "gho_secret".into())
}

#[test]
fn a_challenge_is_the_base64url_sha256_of_its_verifier() {
    // RFC 7636, appendix B.
    assert_eq!(
        challenge(VERIFIER),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

/// A verifier answers its own challenge alone, and one of another shape none.
#[test]
fn a_verifier_answers_its_own_challenge() {
    for (length, is_one) in [(42, false), (43, true), (128, true), (129, false)] {
        let verifier = "a".repeat(length);
        assert_eq!(
            answers(&verifier, &challenge(&verifier)),
            is_one,
            "{length}"
        );
    }
    let odd = VERIFIER.replace('-', "+");
    assert!(!answers(&odd, &challenge(&odd)));
    assert!(!answers(VERIFIER, &challenge(&"a".repeat(43))));
    assert!(!answers(VERIFIER, VERIFIER) && !answers(VERIFIER, ""));
}

#[test]
fn a_frame_code_is_used_once() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a
        .frame_take(Seat::Obeya, &code, VERIFIER, 1_010)
        .expect("a frame session");
    assert_eq!(
        a.frame_person(Seat::Obeya, &id, 1_020).unwrap().login,
        "jules"
    );
    assert_eq!(
        a.frame_person(Seat::Obeya, &id, 1_020).unwrap().token(),
        "gho_secret"
    );
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_011), None);
}

/// A code and a session are of one annex. Another's, by its name, takes
/// neither: it cannot trade or spend the code, read who the person is, see that the
/// session lives or end it.
#[test]
fn a_frame_is_of_one_annex() {
    let a = auth();
    let (mine, other) = (Seat::Annex("crane"), Seat::Annex("hoist"));
    for (mine, other) in [(mine, other), (Seat::Obeya, mine), (mine, Seat::Obeya)] {
        let code = a.frame_code(mine, &jules(), &challenge(VERIFIER), 1_000);
        let code = code.unwrap();
        assert_eq!(a.frame_take(other, &code, VERIFIER, 1_001), None);
        // Nor does its try spend the code.
        let id = a.frame_take(mine, &code, VERIFIER, 1_001).unwrap();
        assert!(a.frame_person(other, &id, 1_002).is_none());
        assert!(!a.frame_alive(other, &id, 1_002));
        assert!(!a.frame_end(other, &id));
        assert!(a.frame_alive(mine, &id, 1_002));
        assert_eq!(a.frame_person(mine, &id, 1_002).unwrap().login, "jules");
        assert!(a.frame_end(mine, &id));
        assert!(!a.frame_alive(mine, &id, 1_002));
    }
}

/// A person's sign-out ends their session at every annex, and nobody else's.
#[test]
fn a_sign_out_ends_the_persons_frames_at_every_annex() {
    let a = auth();
    let other = Person::new("ada".into(), "gho_other".into());
    let open = |seat, who: &Person| {
        let code = a.frame_code(seat, who, &challenge(VERIFIER), 1_000);
        a.frame_take(seat, &code.unwrap(), VERIFIER, 1_000).unwrap()
    };
    let seats = [Seat::Obeya, Seat::Annex("crane")];
    let ids = seats.map(|s| (s, open(s, &jules()), open(s, &other)));
    a.end_login("jules");
    for (seat, gone, kept) in &ids {
        assert!(!a.frame_alive(*seat, gone, 1_001));
        assert!(a.frame_alive(*seat, kept, 1_001));
    }
}

/// A refused token ends the person's sessions and frames up to the question it
/// was refused at. What was made since stays.
#[test]
fn a_refused_token_ends_what_was_there_when_it_was_asked() {
    let a = auth();
    let person = |login: &str| Person::new(login.into(), "gho_made_up".into());
    let open = |login: &str| {
        let id = a.open_session(person(login), 1_000).unwrap();
        format!("{COOKIE}={id}")
    };
    let lives = |cookie: &str| a.person(Some(cookie), 1_001);
    let framed = |cookie: &str| {
        let who = lives(cookie).unwrap();
        let code = a.frame_code(Seat::Obeya, &who, &challenge(VERIFIER), 1_000);
        a.frame_take(Seat::Obeya, &code.unwrap(), VERIFIER, 1_000)
            .unwrap()
    };
    let shows = |id: &str| a.frame_alive(Seat::Obeya, id, 1_001);

    let (asks, beside, other) = (open("jules"), open("Jules"), open("ada"));
    let frame = framed(&beside);
    let asked = lives(&asks).unwrap();
    let newer = open("jules");
    let new_frame = framed(&newer);
    a.end_refused(&asked);
    assert!(lives(&asks).is_none() && lives(&beside).is_none() && !shows(&frame));
    assert!(lives(&newer).is_some() && shows(&new_frame) && lives(&other).is_some());

    // Of a person nobody looked up it is not known when the question began.
    let unknown = person("ada");
    let id = a.open_session(unknown.clone(), 1_000).unwrap();
    let after = open("ada");
    a.end_refused(&unknown);
    let its = format!("{COOKIE}={id}");
    assert!([&other, &its, &after].iter().all(|s| lives(s).is_none()));
}

/// Obeya's seat is the one of its name, however it is written.
#[test]
fn obeyas_seat_is_the_one_of_its_name() {
    let a = auth();
    let named = Seat::Annex(settings::view::annex::NAME);
    for (made, asked) in [(Seat::Obeya, named), (named, Seat::Obeya)] {
        let code = a.frame_code(made, &jules(), &challenge(VERIFIER), 1_000);
        let id = a.frame_take(asked, &code.unwrap(), VERIFIER, 1_001);
        assert!(a.frame_end(made, &id.unwrap()));
    }
}

/// The room for codes under way is each program's own: one annex's flood
/// drops its own oldest, leaves another's code to be taken, and takes none
/// of the room for the next ones there.
#[test]
fn a_flood_of_one_programs_frame_codes_leaves_anothers() {
    let a = auth();
    let code = |seat, at| {
        a.frame_code(seat, &jules(), &challenge(VERIFIER), at)
            .unwrap()
    };
    // The oldest of all is Obeya's.
    let obeyas = code(Seat::Obeya, 999);
    let first = code(Seat::Annex("plant-a"), 1_000);
    for _ in 0..workshop_auth::STATES_MAX {
        code(Seat::Annex("plant-a"), 1_001);
    }
    assert!(
        a.frame_take(Seat::Obeya, &obeyas, VERIFIER, 1_002)
            .is_some()
    );
    let taken = a.frame_take(Seat::Annex("plant-a"), &first, VERIFIER, 1_002);
    assert_eq!(taken, None, "a full room drops its oldest");
    // Two people who sign in at Obeya at once during the flood.
    let both = [1_002, 1_003].map(|at| code(Seat::Obeya, at));
    for c in both {
        assert!(a.frame_take(Seat::Obeya, &c, VERIFIER, 1_004).is_some());
    }
}

#[test]
fn a_frame_code_needs_its_verifier() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let other = "x".repeat(43);
    assert_eq!(a.frame_take(Seat::Obeya, &code, &other, 1_001), None);
    // A wrong verifier uses the code up: no one gets to guess twice.
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_002), None);
    // A verifier too short to be one is refused, even with its own challenge.
    let short = "abc";
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(short), 1_000)
        .unwrap();
    assert_eq!(a.frame_take(Seat::Obeya, &code, short, 1_001), None);
    assert_eq!(
        a.frame_take(Seat::Obeya, "not-a-code", VERIFIER, 1_001),
        None
    );
}

#[test]
fn a_frame_code_is_dead_after_a_minute() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert_eq!(
        a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000 + HANDOFF_TTL + 1),
        None
    );
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert!(
        a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000 + HANDOFF_TTL)
            .is_some()
    );
}

#[test]
fn a_frame_session_ends_when_idle() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let id = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_000).unwrap();
    assert!(a.frame_person(Seat::Obeya, &id, 1_000 + IDLE).is_some());
    assert!(
        a.frame_person(Seat::Obeya, &id, 1_000 + 2 * IDLE + 1)
            .is_none()
    );
    assert!(a.frame_person(Seat::Obeya, "nope", 1_000).is_none());
}

#[test]
fn sign_out_ends_frame_sessions() {
    let a = auth();
    let landing = a.session_for(jules(), 1_000).unwrap();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    let other = Person::new("someone".into(), "gho_other".into());
    let code = a
        .frame_code(Seat::Obeya, &other, &challenge(VERIFIER), 1_000)
        .unwrap();
    let theirs = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    a.sign_out(Some(&format!("{COOKIE}={landing}")));
    assert!(a.frame_person(Seat::Obeya, &frame, 1_002).is_none());
    assert!(a.frame_person(Seat::Obeya, &theirs, 1_002).is_some());
    assert!(
        a.person(Some(&format!("{COOKIE}={landing}")), 1_002)
            .is_none()
    );
}

#[test]
fn a_frame_session_is_no_cookie_session() {
    let a = auth();
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001).unwrap();
    assert!(
        a.person(Some(&format!("{COOKIE}={frame}")), 1_002)
            .is_none()
    );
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
    let landing = a.session_for(jules(), 1_000).unwrap();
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
    let landing = a.session_for(jules(), 1_000).unwrap();
    let started = a
        .start(
            "http://industry.tehas",
            "/",
            1_000,
            link("http://industry.tehas"),
        )
        .unwrap();
    let state = started.url.split("state=").nth(1).unwrap();
    let state = &state[..state.find('&').unwrap()];
    assert!(
        a.pass(state, Some(&format!("{COOKIE}={landing}")), 1_001)
            .is_err()
    );
}

// --- The host site (spec 2026-11-08-host-bridge.md, "The host site") ---------

use workshop_auth::{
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
    let mut o = sites();
    o.origin = "https://industry.example.org".into();
    let a = Auth::new(o)
        .with_factories(["acme-web".to_owned()])
        .with_host_sites(true);
    let site = "https://acme-web-host.example.org";
    let landing = a.session_for(jules(), 1_000).unwrap();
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
        "jules"
    );
    a.sign_out_at(site, Some(&mine));
    assert!(a.person_at(site, Some(&mine), 1_004).is_none());
}

// --- The id source (IND-G10 S8) ------------------------------------------

use std::sync::atomic::{AtomicU32, Ordering};
use workshop_auth::IdSource;

/// The id `n` takes in the shape the rules keep: 64 lowercase hex
/// characters, so a cookie holding one reads back.
fn hid(n: u32) -> String {
    format!("{n:064x}")
}

/// A source that counts, so the states, nonces, codes and session ids of a
/// flow are known to the test.
#[derive(Default)]
struct Counting(AtomicU32);

impl IdSource for Counting {
    fn next_id(&self) -> Result<String, String> {
        Ok(hid(self.0.fetch_add(1, Ordering::Relaxed)))
    }
}

/// A source that has none.
struct NoIds;

impl IdSource for NoIds {
    fn next_id(&self) -> Result<String, String> {
        Err("no ids left".to_owned())
    }
}

#[test]
fn a_sign_in_walks_on_ids_from_the_source_it_was_given() {
    let a = Auth::new(sites()).with_ids(Counting::default());
    let site = sites().site(false);
    let s = a.start(&site, "/acme-web", 1_000, link(&site)).unwrap();
    assert!(s.url.contains(&format!("state={}", hid(0))), "{}", s.url);
    assert_eq!(s.nonce, hid(1));
    let f = a
        .finish(
            &site,
            "good",
            &hid(0),
            Some(&format!("{NONCE}={}", s.nonce)),
            1_001,
        )
        .unwrap();
    assert_eq!((f.code.as_str(), f.path.as_str()), ("good", "/acme-web"));
    let landing = a.open_session(jules(), 1_002).unwrap();
    assert_eq!(landing, hid(2));
    assert_eq!(
        a.person(Some(&format!("{COOKIE}={landing}")), 1_003)
            .unwrap()
            .login,
        "jules"
    );
}

#[test]
fn a_hand_off_and_a_frame_walk_on_counting_ids() {
    let a = Auth::new(sites())
        .with_ids(Counting::default())
        .with_factories(["acme-web".to_owned()]);
    let landing = a.session_for(jules(), 1_000).unwrap();
    assert_eq!(landing, hid(0));
    let asked = a
        .ask("http://chat.tehas", "/acme-web/ticket/7", 1_000)
        .unwrap();
    assert_eq!(state_of(&asked.url), hid(1));
    assert_eq!(asked.nonce, hid(2));
    let to = a
        .pass(
            state_of(&asked.url),
            Some(&format!("{COOKIE}={landing}")),
            1_001,
        )
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    assert_eq!(code, hid(3));
    let (chat, back) = a
        .take(
            "http://chat.tehas",
            code,
            Some(&format!("{NONCE}={}", asked.nonce)),
            1_002,
        )
        .unwrap();
    assert_eq!(chat, hid(4));
    assert_eq!(back, "/acme-web/ticket/7");
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_003)
        .unwrap();
    assert_eq!(code, hid(5));
    let frame = a.frame_take(Seat::Obeya, &code, VERIFIER, 1_004).unwrap();
    assert_eq!(frame, hid(6));
    assert_eq!(
        a.frame_person(Seat::Obeya, &frame, 1_005).unwrap().login,
        "jules"
    );
}

#[test]
fn a_source_without_ids_stops_the_flows_that_need_one() {
    let a = Auth::new(sites()).with_ids(NoIds);
    let site = sites().site(false);
    assert_eq!(
        a.start(&site, "/", 1_000, link(&site)).unwrap_err(),
        "no ids left"
    );
    assert_eq!(a.pending(), 0, "no state was kept");
    assert_eq!(
        a.ask("http://chat.tehas", "/x", 1_000).unwrap_err(),
        "no ids left"
    );
    assert!(a.session_for(jules(), 1_000).is_err());
    assert_eq!(
        a.frame_code(Seat::Obeya, &jules(), "c", 1_000).unwrap_err(),
        "no ids left"
    );
}

/// A source that counts, as [`Counting`] does, and has only so many ids.
struct Few(AtomicU32, u32);

impl IdSource for Few {
    fn next_id(&self) -> Result<String, String> {
        match self.0.fetch_add(1, Ordering::Relaxed) {
            n if n < self.1 => Ok(hid(n)),
            _ => Err("no ids left".to_owned()),
        }
    }
}

/// Each flow that draws an id stops at the draw that fails, and keeps
/// nothing under an id it did not get. What was used up by then stays used.
#[test]
fn a_source_that_runs_out_stops_each_flow_and_keeps_nothing() {
    let few = |n| {
        Auth::new(sites())
            .with_ids(Few(AtomicU32::new(0), n))
            .with_factories(["acme-web".to_owned()])
    };
    let site = sites().site(false);
    let none = "no ids left";
    let chat = "http://chat.tehas";

    // The state is drawn and the nonce is not.
    let a = few(1);
    assert_eq!(a.start(&site, "/", 1_000, link(&site)).unwrap_err(), none);
    assert_eq!(a.pending(), 0, "no state was kept");
    let a = few(1);
    assert_eq!(a.ask(chat, "/acme-web", 1_000).unwrap_err(), none);
    assert_eq!(a.pending(), 0, "no state was kept");

    // `pass` has no code to give: the session, the state and the nonce took
    // the three ids. The state is used up.
    let a = few(3);
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a.ask(chat, "/acme-web/ticket/7", 1_000).unwrap();
    let state = state_of(&asked.url);
    assert_eq!(a.pass(state, Some(&cookie), 1_001).unwrap_err(), none);
    assert_ne!(a.pass(state, Some(&cookie), 1_001).unwrap_err(), none);

    // `take` has no session to open. The code is used up.
    let a = few(4);
    let landing = a.session_for(jules(), 1_000).unwrap();
    let cookie = format!("{COOKIE}={landing}");
    let asked = a.ask(chat, "/acme-web/ticket/7", 1_000).unwrap();
    let to = a
        .pass(state_of(&asked.url), Some(&cookie), 1_001)
        .unwrap()
        .unwrap();
    let code = to.split("code=").nth(1).unwrap();
    let nonce = format!("{NONCE}={}", asked.nonce);
    assert_eq!(a.take(chat, code, Some(&nonce), 1_002).unwrap_err(), none);
    assert_ne!(a.take(chat, code, Some(&nonce), 1_002).unwrap_err(), none);

    // `frame_take` has no frame session to open, and opens none under an
    // empty id. The code is used up.
    let a = few(1);
    let code = a
        .frame_code(Seat::Obeya, &jules(), &challenge(VERIFIER), 1_000)
        .unwrap();
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
    assert!(a.frame_person(Seat::Obeya, "", 1_001).is_none());
    assert_eq!(a.frame_take(Seat::Obeya, &code, VERIFIER, 1_001), None);
}

/// Checks the ids' form, that 32 of them from four `Auth`s all differ, and
/// that each of their 64 places holds more than one digit. A counter fails
/// this, one for each `Auth` or one for them all. It does not show where the
/// ids come from, or that they cannot be guessed.
#[test]
fn ids_from_auths_made_without_with_ids_differ_and_vary_at_every_place() {
    let mut ids = Vec::new();
    for _ in 0..4 {
        let a = Auth::new(sites());
        for _ in 0..8 {
            let id = a.open_session(jules(), 1_000).unwrap();
            assert_eq!(
                a.person(Some(&format!("{COOKIE}={id}")), 1_001)
                    .unwrap()
                    .login,
                "jules"
            );
            ids.push(id);
        }
    }
    for id in &ids {
        assert_eq!(id.len(), 64, "the id keeps its shape");
        let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        assert!(id.bytes().all(hex), "lowercase hex");
    }
    let different: std::collections::BTreeSet<&String> = ids.iter().collect();
    assert_eq!(different.len(), ids.len(), "no id repeats");
    for place in 0..64 {
        let digits: std::collections::BTreeSet<u8> =
            ids.iter().map(|id| id.as_bytes()[place]).collect();
        assert!(digits.len() > 1, "place {place} is the same in every id");
    }
}

// The person's token lives in this process's memory alone (I-P15b,
// #2926): these are the laws of the session that keeps it.

/// The person as the gateway's exchange answered them: account 7, and a
/// token whose kept end is `ends`.
fn signed_in(login: &str, token: &str, ends: i64) -> Person {
    Person::signed_in(login.into(), "7".into(), token.into(), ends)
}

#[test]
fn two_browsers_of_one_login_are_two_sessions_with_two_keys() {
    // The key is the session's, not the login's and not the cookie's:
    // two browsers of one login are two sessions with two tokens.
    let a = Auth::new(sites());
    let one = signed_in("jules", "gho_first", i64::MAX);
    let two = signed_in("jules", "gho_second", i64::MAX);
    assert_ne!(one.key(), two.key(), "two sessions, two keys");
    let id_one = a.open_session(one.clone(), 1_000).unwrap();
    let id_two = a.open_session(two.clone(), 1_000).unwrap();
    // One browser signs out; the other still presses with its own token.
    a.sign_out(Some(&format!("{COOKIE}={id_one}")));
    let lent = a
        .person_by_key(two.key(), 1_001)
        .expect("the other session lends");
    assert_eq!(lent.token(), "gho_second");
    assert_eq!(lent.account(), "7");
    assert_eq!(lent.key(), two.key());
    assert_eq!(lent.ends(), i64::MAX);
    assert!(
        a.person(Some(&format!("{COOKIE}={id_two}")), 1_001)
            .is_some()
    );
    assert!(
        a.person_by_key(one.key(), 1_001).is_none(),
        "the signed-out key lends nothing"
    );
}

#[test]
fn a_key_of_no_session_lends_nothing() {
    let a = Auth::new(sites());
    a.open_session(signed_in("jules", "gho_first", i64::MAX), 1_000)
        .unwrap();
    assert!(a.person_by_key("no-such-key", 1_001).is_none());
}

#[test]
fn the_kept_end_ends_every_session_of_the_login() {
    // The kept end is end_login's second reason: a token that ends in the
    // middle of the day takes the whole login's sessions with it, and
    // after it nothing is lent.
    let a = Auth::new(sites());
    let p = signed_in("jules", "gho_dying", 2_000);
    let key = p.key().to_owned();
    let one = a.open_session(p.clone(), 1_000).unwrap();
    let two = a.open_session(p, 1_000).unwrap();
    assert!(a.person(Some(&format!("{COOKIE}={one}")), 1_999).is_some());
    assert!(a.person(Some(&format!("{COOKIE}={two}")), 2_000).is_none());
    assert!(
        a.person(Some(&format!("{COOKIE}={one}")), 2_000).is_none(),
        "the whole login ends, not the one browser"
    );
    assert!(
        a.person_by_key(&key, 2_000).is_none(),
        "nothing after the end"
    );
}

#[test]
fn neither_a_person_nor_the_auth_shows_the_token() {
    let a = Auth::new(sites());
    let p = signed_in("jules", "gho_secret", i64::MAX);
    a.open_session(p.clone(), 1_000).unwrap();
    let shown = format!("{p:?}");
    assert!(!shown.contains("gho_secret"), "{shown}");
    assert!(shown.contains("Secret"), "the token shows as a Secret");
    assert!(!format!("{a:?}").contains("gho_secret"));
}
