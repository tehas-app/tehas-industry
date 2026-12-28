//! The laws of what a person's token may ask through a factory's own
//! certificate (tehas-app/tehas-industry#3339), over the listener as the
//! product plans it and the shipped entry: the calls of the methods served
//! and no other, on the factory's own project alone. Client a is the factory
//! acme-web of acme/web; b is a row of the host and c a row of the workshop,
//! both of acme/web.

use std::collections::BTreeSet;

use super::mint_laws::{
    SETTINGS_REPO, adapter_v2, forwarded, holds_no_secret, industry_toml, mints, own_project,
    request_v2, send_as, shipped, shipped_api, shipped_persisted, soon, start_shipped_as,
    start_shipped_saying, user_path, written,
};
use super::person_laws::{Ask, another, as_person, ask, presses, start_persons};
use super::rows_laws::place;
use super::*;
use crate::adapter::session::{LEFT_OUT, SERVED};
use port_site::entry::SHIPPED_LIST;
use tehas_adapter_api::lend::PERSON_METHODS;

/// A commit's name.
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Each method served with its calls past the project's own address, as the
/// adapter's table of routes has them and by the name the adapter host sends.
fn served() -> Vec<(&'static str, Vec<(&'static str, String)>)> {
    let own = |calls: &[(&'static str, &str)]| {
        calls
            .iter()
            .map(|(verb, past)| (*verb, past.replace("{sha}", COMMIT)))
            .collect::<Vec<_>>()
    };
    vec![
        ("code-host.facts", own(&[("GET", "")])),
        (
            "code-host.reviews",
            own(&[("GET", "/pulls/7/reviews?per_page=100&page=2")]),
        ),
        (
            "code-host.checks",
            own(&[
                (
                    "GET",
                    "/commits/{sha}/check-runs?filter=all&check_name=build%20it&per_page=100&page=1",
                ),
                ("GET", "/commits/{sha}/status?per_page=100&page=1"),
                ("GET", "/actions/runs?head_sha={sha}&per_page=100&page=1"),
            ]),
        ),
        ("blueprint-writes.open", own(&[("POST", "/issues")])),
        (
            "blueprint-writes.comment",
            own(&[("GET", "/issues/7"), ("POST", "/issues/7/comments")]),
        ),
        (
            "ticket-writes.mark",
            own(&[("GET", "/issues/7"), ("POST", "/issues/7/labels")]),
        ),
        (
            "ticket-writes.unmark",
            own(&[
                ("GET", "/issues/7"),
                ("DELETE", "/issues/7/labels/phase%3Abuild%20it"),
            ]),
        ),
        (
            "ticket-writes.ensure_mark",
            own(&[("POST", "/labels"), ("PATCH", "/labels/phase%3Abuild")]),
        ),
        (
            "code-host-writes.open_change",
            own(&[
                ("GET", ""),
                ("GET", "/pulls?state=open&head=acme%3Anext/one&per_page=100"),
                ("POST", "/pulls"),
            ]),
        ),
        (
            "code-host-writes.edit_change",
            own(&[("GET", "/pulls/7"), ("PATCH", "/pulls/7")]),
        ),
        (
            "code-host-writes.comment_change",
            own(&[
                ("GET", "/pulls/7"),
                ("GET", "/issues/7/comments?per_page=100&page=1"),
                ("POST", "/issues/7/comments"),
            ]),
        ),
    ]
}

/// Every call of [`served`] on the project at `root`.
fn calls_on(root: &str) -> Vec<Ask> {
    served()
        .into_iter()
        .flat_map(|(method, calls)| {
            calls
                .into_iter()
                .map(move |(verb, past)| ask(method, verb, format!("{root}{past}")))
        })
        .collect()
}

/// Every call served, on the factory's own project.
pub(super) fn calls() -> Vec<Ask> {
    calls_on(&own_project())
}

/// The body the laws send with a write.
const TEXTS: &str = r#"{"title":"One","body":"Two"}"#;

/// `ask` as a person sends it, with `body` and the header lines `extra`.
fn with_body((method, verb, path): &Ask, extra: &str, body: &str) -> String {
    request_v2(
        verb,
        "person",
        &format!("{}{path}", shipped_api()),
        &format!(
            "Authorization: {PERSON_TOKEN}\r\nTehas-Port-Method: {}\r\n{extra}",
            method.expect("a method")
        ),
        body,
        FAR,
    )
}

/// `ask` with the body its verb has.
fn whole(ask: &Ask) -> String {
    match ask.1 {
        "POST" | "PATCH" => with_body(ask, "", TEXTS),
        _ => with_body(ask, "", ""),
    }
}

/// Every request of `asks` by the client `letter` is refused with `status`
/// and `word`, and nothing is minted or sent for any. All that went another
/// way are named together.
async fn refused(
    (sup, run): (&Fake, &Running),
    letter: &str,
    (status, word): (u16, &str),
    asks: &[(String, String)],
) {
    let mut wrong = Vec::new();
    for (what, text) in asks {
        let got = send_as(run, letter, text).await;
        let left = std::mem::take(&mut *sup.got.lock().unwrap()).len();
        holds_no_secret(what, &got, true);
        assert!(!got.contains("person-token"), "{what}: {got}");
        if (status_of(&got), header_of(&got, UPSTREAM_ERROR), left) != (status, Some(word), 0) {
            wrong.push((what, got, left));
        }
    }
    assert!(wrong.is_empty(), "{letter} was not refused: {wrong:#?}");
}

/// `asks` as [`refused`] takes them, each named by itself.
fn named(asks: &[Ask]) -> Vec<(String, String)> {
    asks.iter()
        .map(|ask| (format!("{ask:?}"), whole(ask)))
        .collect()
}

const NO_CALL: (u16, &str) = (403, DESTINATION);
const NOT_THERE: (u16, &str) = (503, gate::NOT_SERVED);
/// The gate's own refusal of a path that breaks the protocol's rules, which
/// comes before any list is asked, and of a body over the bound.
const BROKEN: (u16, &str) = (400, "protocol");

/// Every ask of `asks`, put to the list itself without the gate before it, is
/// none of the calls: the list holds what the gate lets it have, and what the
/// gate would not.
fn no_call_by_the_list_alone(asks: &[Ask]) {
    by_the_list_alone(NO_CALL, asks);
}

/// As [`no_call_by_the_list_alone`], for a refusal of `how`.
fn by_the_list_alone(how: (u16, &str), asks: &[Ask]) {
    let table = shipped().reach;
    let headers = HeaderMap::new();
    for (method, verb, path) in asks {
        let (path, query) = match path.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (path.as_str(), None),
        };
        let asked = Asked {
            origin: "api",
            method: verb,
            path,
            query,
        };
        let judged = session::judge(&table, "acme/web", *method, &asked, &headers);
        let why = judged.call.expect_err(&format!("{method:?} {verb} {path}"));
        assert_eq!((why.status.as_u16(), why.word), (how.0, Some(how.1)));
    }
}

/// Each call of each method served goes out as it came: its verb, its path
/// and query and its body byte for byte, with the person's credential, and
/// nothing is minted for it. Its line names the method and the verb by the
/// listener's own words.
#[tokio::test]
async fn a_session_of_a_person_is_served_the_calls_of_its_methods() {
    let (sup, run) = start_persons().await;
    let asks = calls();
    for ask in &asks {
        let got = send_as(&run, "a", &whole(ask)).await;
        assert_eq!(status_of(&got), 200, "{ask:?}: {got}");
        assert!(mints(&sup).is_empty(), "{ask:?}: a mint for a person");
        let out = forwarded(&sup);
        sup.got.lock().unwrap().clear();
        assert_eq!(out.len(), 1, "{ask:?}");
        assert_eq!((out[0].method.as_str(), &out[0].target), (ask.1, &ask.2));
        assert_eq!(
            out[0].header("authorization"),
            Some(PERSON_TOKEN.as_bytes())
        );
        let body = match ask.1 {
            "POST" | "PATCH" => TEXTS,
            _ => "",
        };
        assert_eq!(out[0].body, body.as_bytes(), "{ask:?}");
    }
    // Each line is written after its answer, so two may change places.
    let mut kept: Vec<_> = lines(&run.records, asks.len())
        .await
        .into_iter()
        .map(|(seen, _)| (seen.port_method.unwrap(), seen.verb.unwrap()))
        .collect();
    let mut want: Vec<_> = asks
        .iter()
        .map(
            |(method, verb, _)| match method.unwrap().replace('_', "-") {
                opens if opens == "blueprint-writes.open" => {
                    (format!("{opens}-blueprint"), (*verb).to_owned())
                }
                other => (other, (*verb).to_owned()),
            },
        )
        .collect();
    kept.sort_unstable();
    want.sort_unstable();
    assert_eq!(kept, want);
    let methods: BTreeSet<_> = asks.iter().map(|ask| ask.0).collect();
    assert_eq!(methods.len() + 1, SERVED.len(), "all but the account");
}

/// A factory with an App of its own is served the same calls: a person's
/// token is no App's. Nothing is minted for it, another project is refused,
/// and what asks an App's token is refused as ever.
#[tokio::test]
async fn a_factory_with_its_own_app_is_served_the_same_calls() {
    let (sup, _) = start_persons().await;
    let own_app = |conf: &Path| {
        // The one toml of the factory's folder.
        let file = industry_toml(&conf.join("factories/acme-web"));
        let text = std::fs::read_to_string(&file).expect("the factory's settings");
        let app = "\n[adapter]\napp_id = 77\nslug = \"acme-web\"\n";
        std::fs::write(&file, format!("{text}{app}")).expect("they are written");
    };
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, own_app).await;
    let mut asks = calls();
    asks.push(ask("identity.me", "GET", user_path()));
    for ask in &asks {
        let got = send_as(&run, "a", &whole(ask)).await;
        assert_eq!(status_of(&got), 200, "{ask:?}: {got}");
        assert!(mints(&sup).is_empty(), "{ask:?}: a mint for a person");
        let out = forwarded(&sup);
        sup.got.lock().unwrap().clear();
        assert_eq!(out.len(), 1, "{ask:?}");
        assert_eq!(out[0].target, ask.2);
        assert_eq!(
            out[0].header("authorization"),
            Some(PERSON_TOKEN.as_bytes())
        );
    }
    refused((&sup, &run), "a", NO_CALL, &named(&calls_on(&another()))).await;
    let issues = format!("{}{}/issues", shipped_api(), own_project());
    let asks = [(
        "an App's token".to_owned(),
        adapter_v2(&issues, "read", FAR),
    )];
    refused((&sup, &run), "a", (503, "own-app"), &asks).await;
}

/// What the code host says of the token stays with the gateway: its scopes,
/// the sign-on of an organisation, a cookie and what a sign-in asks for are
/// in no answer, of a call that went well and of one it refused.
#[tokio::test]
async fn an_answer_says_nothing_of_the_token() {
    let sso: &'static str = {
        let host = shipped_api();
        let name = host.split('.').nth(1).expect("the code host's name");
        Box::leak(format!("x-{name}-sso").into_boxed_str())
    };
    let told = [
        "x-oauth-scopes",
        "x-accepted-oauth-scopes",
        "x-oauth-client-id",
        sso,
        "set-cookie",
        "www-authenticate",
    ];
    for status in [200, 401, 403] {
        let headers = told.map(|name| (name, "marker4f7a".to_owned())).to_vec();
        let sup = fake("supplier", Script::Answer(status, headers, b"{}".to_vec())).await;
        let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
        let mut asks = calls();
        asks.push(ask("identity.me", "GET", user_path()));
        for ask in &asks {
            let got = send_as(&run, "a", &whole(ask)).await;
            assert_eq!(status_of(&got), status, "{ask:?}: {got}");
            assert!(!got.contains("marker4f7a"), "{ask:?}: {got}");
            for name in told {
                assert_eq!(header_of(&got, name), None, "{ask:?}: {got}");
            }
        }
        let sent = sup.got.lock().unwrap().len();
        assert_eq!(sent, asks.len(), "each is asked once");
    }
}

/// The person's own account is read, and nothing else of it.
#[tokio::test]
async fn a_session_reads_the_account_of_its_person() {
    let (sup, run) = start_persons().await;
    let me = ask("identity.me", "GET", user_path());
    let got = send_as(&run, "a", &whole(&me)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(forwarded(&sup)[0].target, user_path());
    sup.got.lock().unwrap().clear();
    let user = user_path();
    let asks = [
        ask("identity.me", "PATCH", user.clone()),
        ask("identity.me", "GET", format!("{user}/{}", "emails")),
        ask("identity.me", "GET", format!("{user}?page=1")),
        ask("identity.me", "GET", own_project()),
    ];
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
}

/// Every call of every method is refused on a project that is not the
/// certificate's own, which the person's token may well reach: another
/// owner's, another of the same owner's, one whose name begins as ours does,
/// one reached by dots or by an escape, and one named past ours.
#[tokio::test]
async fn no_call_leaves_the_factorys_own_project() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let escaped = own.replace("acme/web", "acme%2Fweb");
    let twice = own.replace("acme", "%2561cme");
    for (roots, how) in [
        (
            vec![
                another(),
                own.replace("acme/web", "acme/other"),
                format!("{own}two"),
                format!("{own}{}", another()),
                twice,
            ],
            NO_CALL,
        ),
        (
            vec![
                format!("{own}/../../beta/web"),
                format!("{own}/%2e%2e/other"),
                format!("{own}/..%2f..%2fbeta%2fweb"),
                format!("/{own}"),
                escaped,
            ],
            BROKEN,
        ),
    ] {
        let asks: Vec<Ask> = roots.iter().flat_map(|root| calls_on(root)).collect();
        assert_eq!(asks.len(), roots.len() * calls().len());
        no_call_by_the_list_alone(&asks);
        refused((&sup, &run), "a", how, &named(&asks)).await;
    }
}

/// The factory's own project is its own in any case of the letters, as the
/// code host takes it; every other word of a path is written as it is.
#[tokio::test]
async fn the_own_project_is_known_in_any_case_and_a_path_in_one() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let facts = ask(
        "code-host.facts",
        "GET",
        own.replace("acme/web", "ACME/Web"),
    );
    let got = send_as(&run, "a", &whole(&facts)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    sup.got.lock().unwrap().clear();
    let edit = |path: &str| {
        ask(
            "code-host-writes.edit-change",
            "GET",
            format!("{own}{path}"),
        )
    };
    let asks = [
        edit("/Pulls/7"),
        edit("/PULLS/7"),
        edit("/%70ulls/7"),
        edit("/pulls/%37"),
    ];
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
    let twice = [edit("/%2570ulls/7"), edit("/pulls/%2537")];
    no_call_by_the_list_alone(&twice);
    refused((&sup, &run), "a", NO_CALL, &named(&twice)).await;
}

/// A path is one of the method's own to its last segment: nothing before,
/// between or behind, no empty segment, no dots, and each number, commit and
/// name what it is, once decoded.
#[tokio::test]
async fn a_path_is_the_methods_own_to_the_last_segment() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let (mut asks, mut broken) = (Vec::new(), Vec::new());
    // A path the gate does not take is one with an empty segment or a dot
    // segment, or an escape that brings a slash, at once or by a second one,
    // a backslash, a control character or no text.
    let gates = |past: &str| {
        let past = past.to_ascii_lowercase();
        [
            "//", "/.", "/%2e", "%2f", "%5c", "%252f", "%00", "%0a", "%ff",
        ]
        .iter()
        .any(|mark| past.contains(mark))
    };
    let mut put = |method: &'static str, verb: &'static str, pasts: &[&str]| {
        for past in pasts {
            let to = if gates(past) { &mut broken } else { &mut asks };
            to.push(ask(
                method,
                verb,
                format!("{own}{}", past.replace("{sha}", COMMIT)),
            ));
        }
    };
    put("code-host.facts", "GET", &["/", "/issues", "/keys", "/."]);
    put(
        "code-host.reviews",
        "GET",
        &[
            "/pulls/7",
            "/pulls/7/reviews/",
            "/pulls/7/reviews/9",
            "/pulls/7/files",
            "/pulls/7/merge",
            "/pulls//reviews",
            "/pulls//7/reviews",
            "//pulls/7/reviews",
            "/pulls/x/reviews",
            "/pulls/0/reviews",
            "/pulls/07/reviews",
            "/pulls/-7/reviews",
            "/pulls/12345678901/reviews",
            "/pulls/7/./reviews",
            "/pulls/8/../7/reviews",
            "/pulls/7%2Freviews",
        ],
    );
    put(
        "code-host.checks",
        "GET",
        &[
            "/commits/main/status",
            "/commits/0123456789abcdef/status",
            "/commits/0123456789ABCDEF0123456789abcdef01234567/status",
            "/commits/{sha}/pulls",
            "/commits/{sha}",
            "/actions/runs/7?head_sha={sha}",
            "/actions/secrets?head_sha={sha}",
        ],
    );
    put(
        "ticket-writes.unmark",
        "DELETE",
        &[
            "/issues/7",
            "/issues/7/labels",
            "/issues/7/labels/",
            "/issues/7/labels/a/b",
            "/issues/7/labels/a%2fb",
            "/issues/7/labels/a%2F..%2Fb",
            "/issues/7/labels/a%2F%2Fb",
            "/issues/7/labels/%61%2Fb",
            "/issues/7/labels/a%2Fb?x=1",
            "/issues/7%2F8/labels/a",
            "/issues/7/labels/a%252Fb",
            "/issues/7/labels/a%5Cb",
            "/issues/7/labels/a%3Bb",
            "/issues/7/labels/a%25b",
            "/issues/7/labels/a;b",
            "/issues/7/labels/a%00b",
            "/issues/7/labels/a%0Ab",
            "/issues/7/labels/..",
            "/issues/7/labels/%2e%2e",
            "/issues/7/labels/%2E",
            "/issues/7/labels/a%ffb",
            "/labels/a",
            "/issues/7/lock",
        ],
    );
    put(
        "ticket-writes.ensure-mark",
        "PATCH",
        &[
            "/labels",
            "/labels/a/b",
            "/labels/a%2Fb",
            "/labels/a%5Cb",
            "/labels/a%3Bb",
            "/labels/a%25b",
            "/labels/%2e%2e",
            "",
        ],
    );
    no_call_by_the_list_alone(&asks);
    no_call_by_the_list_alone(&broken);
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
    refused((&sup, &run), "a", BROKEN, &named(&broken)).await;
}

/// A label whose name holds a slash is taken off by the method that does so,
/// its path byte for byte with the person's credential, and the record names it
/// so; no other verb, method or project takes the name.
#[tokio::test]
async fn a_session_takes_off_a_label_whose_name_holds_a_slash() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mut sent = Vec::new();
    for name in ["kind%2Fbug", "my%20kind%2Fv2.2"] {
        let off = ask(
            "ticket-writes.unmark",
            "DELETE",
            format!("{own}/issues/7/labels/{name}"),
        );
        let got = send_as(&run, "a", &whole(&off)).await;
        assert_eq!(status_of(&got), 200, "{off:?}: {got}");
        assert!(mints(&sup).is_empty(), "{off:?}: a mint for a person");
        let out = forwarded(&sup);
        sup.got.lock().unwrap().clear();
        assert_eq!(out.len(), 1, "{off:?}");
        assert_eq!((out[0].method.as_str(), &out[0].target), (off.1, &off.2));
        assert_eq!(
            out[0].header("authorization"),
            Some(PERSON_TOKEN.as_bytes())
        );
        sent.push(off.2);
        lines(&run.records, sent.len()).await;
    }
    let kept: Vec<_> = lines(&run.records, sent.len())
        .await
        .into_iter()
        .map(|(seen, _)| seen.path.unwrap())
        .collect();
    assert_eq!(kept, sent, "the record names each path as it was sent");
    let on = |root: &str| format!("{root}/issues/7/labels/kind%2Fbug");
    let asks = [
        ask("ticket-writes.unmark", "GET", on(&own)),
        ask("ticket-writes.mark", "DELETE", on(&own)),
        ask("ticket-writes.ensure-mark", "DELETE", on(&own)),
    ];
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
    let asks = [
        ask("ticket-writes.unmark", "HEAD", on(&own)),
        ask("ticket-writes.unmark", "DELETE", on(&another())),
    ];
    refused((&sup, &run), "a", BROKEN, &named(&asks)).await;
}

/// A label's name is held by itself, whatever the reach before it refuses:
/// decoded once, it is one segment with no mark that a second reading would
/// open, and a slash in it stands escaped in one spelling.
#[test]
fn a_labels_name_is_one_segment_decoded_once() {
    let label = |given: &str| session::fits_part(&session::Part::Label, given);
    for good in [
        "bug",
        "phase%3Abuild",
        "phase:build%20it",
        "v2.3",
        "%C3%A4",
        "a%2Fb",
        "a%20b%2Fc%2Fd",
    ] {
        assert!(label(good), "{good}");
    }
    for bad in [
        "",
        ".",
        "..",
        "%2e",
        "%2E%2e",
        "a/b",
        "a%2fb",
        "%61%2Fb",
        "%2Fa",
        "a%2F",
        "a%2F%2Fb",
        "a%2F..%2Fb",
        "a%2Fb%3Bc",
        "a%2Fb%5Cc",
        "a%252Fb",
        "a%5Cb",
        "a%3Bb",
        "a;b",
        "a%0Ab",
        "a%ffb",
        "a%2",
        "a%zz",
    ] {
        assert!(!label(bad), "{bad}");
    }
}

/// An empty segment is no segment, on a project of any name: one that is
/// called as a collection is does not lend its own name to the path.
#[test]
fn an_empty_segment_lends_no_word_to_a_path() {
    let table = shipped().reach;
    let headers = HeaderMap::new();
    let judged = |path: &str| {
        let path = own_project().replace("acme/web", path);
        let asked = Asked {
            origin: "api",
            method: "POST",
            path: &path,
            query: None,
        };
        let open = Some("blueprint-writes.open");
        let judged = session::judge(&table, "acme/issues", open, &asked, &headers);
        // The list holds it by itself, whatever the reach before it refuses.
        let whole = session::past_the_root(&table, &asked).is_some();
        assert_eq!(whole, judged.call.is_ok(), "{path}");
        whole
    };
    assert!(judged("acme/issues/issues"));
    for bad in [
        "/acme/issues",
        "acme//issues",
        "acme/issues/",
        "acme/issues//issues",
    ] {
        assert!(!judged(bad), "{bad}");
    }
}

/// A verb is the call's own: what a method may read it may not write, and no
/// method reaches the project's own address by a verb that changes it.
#[tokio::test]
async fn a_verb_is_the_calls_own() {
    let (sup, run) = start_persons().await;
    let mut asks = Vec::new();
    for (method, calls) in served() {
        let own: BTreeSet<(&str, String)> = calls
            .iter()
            .map(|(verb, past)| (*verb, past.split('?').next().unwrap().to_owned()))
            .collect();
        for (_, past) in &own {
            for verb in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"] {
                if !own.contains(&(verb, past.clone())) {
                    asks.push(ask(method, verb, format!("{}{past}", own_project())));
                }
            }
        }
        for verb in ["POST", "PUT", "PATCH", "DELETE"] {
            asks.push(ask(method, verb, own_project()));
        }
    }
    // The answer to a HEAD has no body: its head is the same.
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
}

/// What a person may do on their project beyond the calls served, by the
/// name of each method that is: no key, no hook, no collaborator, no secret,
/// no release, no branch and no tag, no merge, and no other setting.
#[tokio::test]
async fn no_method_opens_the_rest_of_the_project() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mut asks = Vec::new();
    for (method, _) in SERVED {
        for (verb, past) in [
            ("POST", "/keys"),
            ("POST", "/hooks"),
            ("GET", "/hooks"),
            ("PUT", "/collaborators/person-2"),
            ("PUT", "/actions/secrets/ONE"),
            ("GET", "/actions/secrets"),
            ("POST", "/dispatches"),
            ("POST", "/actions/workflows/7/dispatches"),
            ("PUT", "/branches/main/protection"),
            ("POST", "/releases"),
            ("PUT", "/contents/README.md"),
            ("GET", "/contents/README.md"),
            ("POST", "/git/blobs"),
            ("POST", "/git/trees"),
            ("POST", "/git/commits"),
            ("POST", "/git/refs"),
            ("PATCH", "/git/refs/heads/main"),
            ("DELETE", "/git/refs/heads/main"),
            ("POST", "/merges"),
            ("PUT", "/pulls/7/merge"),
            ("PUT", "/pulls/7/update-branch"),
            ("PATCH", "/issues/7"),
            ("POST", "/issues/7/sub_issues"),
            ("GET", "/issues/7/parent"),
            ("PATCH", "/milestones/3"),
            ("POST", "/transfer"),
            ("POST", "/forks"),
        ] {
            asks.push(ask(method, verb, format!("{own}{past}")));
        }
    }
    no_call_by_the_list_alone(&asks);
    // Over the listener each of them once, the methods in turn.
    let methods = SERVED.len();
    let once: Vec<Ask> = (0..asks.len() / methods)
        .map(|n| asks[n + (n % methods) * (asks.len() / methods)].clone())
        .collect();
    let paths: BTreeSet<_> = once.iter().map(|ask| (ask.1, &ask.2)).collect();
    assert_eq!(paths.len(), asks.len() / methods);
    refused((&sup, &run), "a", NO_CALL, &named(&once)).await;
}

/// The keys of a query are the call's own, each once and with a value of its
/// kind, and the runs are read of one commit alone.
#[tokio::test]
async fn a_query_has_the_calls_own_keys_each_once() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mut asks = Vec::new();
    let mut put = |method: &'static str, verb: &'static str, pasts: &[&str]| {
        for past in pasts {
            asks.push(ask(
                method,
                verb,
                format!("{own}{}", past.replace("{sha}", COMMIT)),
            ));
        }
    };
    put(
        "code-host.reviews",
        "GET",
        &[
            "/pulls/7/reviews?page=1&page=2",
            "/pulls/7/reviews?page=1&%70age=2",
            "/pulls/7/reviews?Page=1",
            "/pulls/7/reviews?page",
            "/pulls/7/reviews?page=",
            "/pulls/7/reviews?page=x",
            "/pulls/7/reviews?page=1&",
            "/pulls/7/reviews?page=1;per_page=2",
            "/pulls/7/reviews?page%5B%5D=1",
            "/pulls/7/reviews?repo=beta/web",
            "/pulls/7/reviews?access_token=x",
        ],
    );
    put(
        "code-host.checks",
        "GET",
        &[
            "/actions/runs",
            "/actions/runs?per_page=100",
            "/actions/runs?head_sha=main",
            "/actions/runs?head_sha={sha}&actor=person-2",
            "/commits/{sha}/check-runs?check_name=a;b",
            "/commits/{sha}/check-runs?check_name=a%0Ab",
            "/commits/{sha}/check-runs?check_name=a%zz",
        ],
    );
    put(
        "code-host-writes.open-change",
        "GET",
        &[
            "/pulls",
            "/pulls?state=open",
            "/pulls?head=",
            "/pulls?head=acme:one&base=main",
        ],
    );
    put("code-host-writes.open-change", "POST", &["/pulls?head=a"]);
    put("blueprint-writes.comment", "GET", &["/issues/7?page=1"]);
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
}

/// The text of a key is of its own length at the most, counted in characters
/// once decoded.
#[tokio::test]
async fn a_querys_text_has_its_longest() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let checks = format!("{own}/commits/{COMMIT}/check-runs");
    for (method, before, most) in [
        (
            "code-host-writes.open-change",
            format!("{own}/pulls?head="),
            295,
        ),
        (
            "code-host-writes.open-change",
            format!("{own}/pulls?head=acme:one&state="),
            32,
        ),
        ("code-host.checks", format!("{checks}?check_name="), 255),
        ("code-host.checks", format!("{checks}?filter="), 32),
    ] {
        let of = |n: usize| ask(method, "GET", format!("{before}{}", "%C3%A4".repeat(n)));
        let got = send_as(&run, "a", &whole(&of(most))).await;
        assert_eq!(status_of(&got), 200, "{before}: {got}");
        sup.got.lock().unwrap().clear();
        refused((&sup, &run), "a", NO_CALL, &named(&[of(most + 1)])).await;
    }
}

/// No stored query and no search goes out with a person's token, by the name
/// of any method served.
#[tokio::test]
async fn a_session_asks_no_document_and_no_search() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let search = shipped().reach.search.expect("the entry names its search");
    let field = search.field.expect("the search has a field");
    let key = search.key.expect("the search has a key");
    let mut asks = Vec::new();
    for (method, _) in SERVED {
        for (verb, path) in [
            ("POST", shipped_persisted().path),
            ("GET", shipped_persisted().path),
            ("GET", format!("/{field}/issues?{key}=repo:acme/web")),
            ("GET", format!("{own}/issues?{key}=x")),
            ("GET", format!("{own}/{field}")),
            ("GET", format!("{own}/pulls?head=acme:one&{key}=x")),
        ] {
            asks.push(ask(method, verb, path));
        }
    }
    refused((&sup, &run), "a", NO_CALL, &named(&asks)).await;
}

/// An edit of a pull request changes its title and its text alone: the body
/// is one object of those two, each text and once, or nothing is sent. A
/// key written with an escape is the key it reads as.
#[tokio::test]
async fn an_edit_of_a_pull_request_holds_a_title_and_a_body_alone() {
    let (sup, run) = start_persons().await;
    let edit = ask(
        "code-host-writes.edit-change",
        "PATCH",
        format!("{}/pulls/7", own_project()),
    );
    let bad = [
        r#"{"title":"One","base":"main"}"#,
        r#"{"title":"One","state":"closed"}"#,
        r#"{"state":"closed"}"#,
        r#"{"maintainer_can_modify":true}"#,
        r#"{"title":"One","title":"Two"}"#,
        r#"{"body":"One","title":"One","body":"Two"}"#,
        r#"{"title":"One","\u0074itle":"Two"}"#,
        r#"{"title":"One","\u0073tate":"closed"}"#,
        r#"{"Title":"One"}"#,
        r#"{"title":null}"#,
        r#"{"title":["One"]}"#,
        r#"{"body":{"title":"One"}}"#,
        r#"{"title":"One"} {"state":"closed"}"#,
        r#"[{"title":"One"}]"#,
        r#"{}"#,
        "title=One&state=closed",
        "",
    ];
    let asks: Vec<_> = bad
        .iter()
        .map(|body| ((*body).to_owned(), with_body(&edit, "", body)))
        .collect();
    refused((&sup, &run), "a", NO_CALL, &asks).await;
    for body in [
        r#"{"title":"One"}"#,
        r#"{"body":""}"#,
        r#"{ "body" : "a \"state\": \"closed\"", "\u0074itle" : "One" }"#,
    ] {
        let got = send_as(&run, "a", &with_body(&edit, "", body)).await;
        assert_eq!(status_of(&got), 200, "{body}: {got}");
        let out = forwarded(&sup);
        sup.got.lock().unwrap().clear();
        assert_eq!(out[0].body, body.as_bytes(), "byte for byte");
    }
}

/// The judged body is read under the bound of every other: one over it is
/// refused for its size, before anything of it is judged.
#[tokio::test]
async fn an_edit_over_the_bound_is_refused_unjudged() {
    let (sup, run) = start_persons().await;
    let edit = ask(
        "code-host-writes.edit-change",
        "PATCH",
        format!("{}/pulls/7", own_project()),
    );
    let pad = "x".repeat(64 * 1024);
    let asks: Vec<_> = ["title", "state"]
        .iter()
        .map(|key| {
            let body = format!(r#"{{"{key}":"{pad}"}}"#);
            ((*key).to_owned(), with_body(&edit, "", &body))
        })
        .collect();
    refused((&sup, &run), "a", BROKEN, &asks).await;
}

/// A judged body that does not come is cut at the request's time.
#[tokio::test]
async fn an_edit_that_does_not_come_is_cut_at_its_time() {
    let (sup, run) = start_persons().await;
    let edit = ask(
        "code-host-writes.edit-change",
        "PATCH",
        format!("{}/pulls/7", own_project()),
    );
    let text = with_body(&edit, "", TEXTS).replacen(FAR, &soon(3), 1);
    let half = text[..text.len() - TEXTS.len() / 2].to_owned();
    refused(
        (&sup, &run),
        "a",
        (504, "deadline"),
        &[("half".to_owned(), half)],
    )
    .await;
}

/// A body that comes with a read or a removal is not judged: it goes on as it
/// came.
#[tokio::test]
async fn a_body_of_a_read_or_a_removal_goes_on_unjudged() {
    let (sup, run) = start_persons().await;
    let issue = format!("{}/issues/7", own_project());
    for ask in [
        ask(
            "ticket-writes.unmark",
            "DELETE",
            format!("{issue}/labels/bug"),
        ),
        ask("ticket-writes.unmark", "GET", issue),
    ] {
        let text = with_body(&ask, "Content-Type: text/plain\r\n", "no json");
        let got = send_as(&run, "a", &text).await;
        assert_eq!(status_of(&got), 200, "{ask:?}: {got}");
        let out = forwarded(&sup);
        sup.got.lock().unwrap().clear();
        assert_eq!(out[0].body, b"no json", "{ask:?}");
    }
}

/// A write is JSON by its kind, or names none: a form, a kind named twice
/// and a coding are refused unread.
#[tokio::test]
async fn a_write_is_json_by_its_kind() {
    let (sup, run) = start_persons().await;
    let mut asks = Vec::new();
    let writes: Vec<Ask> = calls()
        .into_iter()
        .filter(|(_, verb, _)| ["POST", "PATCH"].contains(verb))
        .collect();
    assert_eq!(writes.len(), 8);
    for ask in &writes {
        for kind in [
            "Content-Type: application/x-www-form-urlencoded\r\n",
            "Content-Type: text/plain\r\n",
            "Content-Type: application/json\r\nContent-Type: application/json\r\n",
            "Content-Encoding: gzip\r\n",
        ] {
            asks.push((format!("{ask:?} {kind}"), with_body(ask, kind, TEXTS)));
        }
    }
    refused((&sup, &run), "a", NO_CALL, &asks).await;
    for ask in &writes {
        let text = with_body(ask, "Content-Type: application/json\r\n", TEXTS);
        let got = send_as(&run, "a", &text).await;
        assert_eq!(status_of(&got), 200, "{ask:?}: {got}");
    }
}

/// A method left out is not served by any of the calls a workshop's press or
/// a session makes, and the refusal says why in its own words: of a merge,
/// that a session behind industry merges in the browser. The word is the one
/// a factory knows for what industry does not serve, never one of a fault.
#[tokio::test]
async fn a_method_left_out_is_not_served_and_says_why() {
    let (sup, run) = start_persons().await;
    let mut every: BTreeSet<(&str, String)> = BTreeSet::new();
    for (_, verb, path) in presses().into_iter().chain(calls()) {
        every.insert((verb, path));
    }
    for (method, why) in LEFT_OUT {
        let asks: Vec<Ask> = every
            .iter()
            .map(|(verb, path)| ask(method, verb, path.clone()))
            .collect();
        by_the_list_alone(NOT_THERE, &asks);
        refused((&sup, &run), "a", NOT_THERE, &named(&asks[..1])).await;
        let got = send_as(&run, "a", &whole(&asks[0])).await;
        assert_eq!(body_of(&got), format!("{why}\n"), "{method}");
    }
    // The nine presses of the workshop, over the listener: from a factory one
    // alone is served, the facts of the project.
    let left: Vec<Ask> = presses()
        .into_iter()
        .filter(|(method, _, _)| LEFT_OUT.iter().any(|(left, _)| *method == Some(*left)))
        .collect();
    assert!(left.len() >= 8, "{left:?}");
    refused((&sup, &run), "a", NOT_THERE, &named(&left)).await;
    let merge = ask(
        "code-host-writes.merge",
        "PUT",
        format!("{}/pulls/7/merge", own_project()),
    );
    let got = send_as(&run, "a", &whole(&merge)).await;
    assert!(
        body_of(&got).contains("a session behind industry merges in the browser"),
        "{got}"
    );
}

/// The reason is the method's own: of each merge the browser, of a method
/// that asks a stored query or a search that it does.
#[test]
fn a_method_left_out_has_its_own_reason() {
    let documents = [
        "blueprints.blueprint",
        "blueprints.comments",
        "tickets.ticket",
        "tickets.marks",
        "code-host.change",
        "code-host.changes",
        "code-host.conversation",
    ];
    let searches = ["blueprints.search", "tickets.recent"];
    let merges = ["code-host-writes.merge", "code-host-writes.merge-as"];
    for (methods, says) in [
        (&documents[..], "it asks a stored query"),
        (&searches[..], "it asks a search"),
        (
            &merges[..],
            "a session behind industry merges in the browser",
        ),
    ] {
        let told: BTreeSet<&str> = LEFT_OUT
            .iter()
            .filter(|(_, why)| why.contains(says))
            .map(|(method, _)| *method)
            .collect();
        assert_eq!(told, methods.iter().copied().collect(), "{says}");
    }
}

/// A name on neither list, and none at all, is not served.
#[tokio::test]
async fn a_method_of_no_list_is_not_served() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mut asks = named(&[
        ask("code-host.facts.x", "GET", own.clone()),
        ask("facts", "GET", own.clone()),
        ask("Code-Host.facts", "GET", own.clone()),
        ask("code-host.new-thing", "GET", own.clone()),
        ask("blueprint-writes.opens", "POST", format!("{own}/issues")),
    ]);
    asks.push(("no name".to_owned(), as_person(&(None, "GET", own))));
    refused((&sup, &run), "a", NOT_THERE, &asks).await;
}

/// The two lists together are the contract's list of a person's methods,
/// each name once. A method that joins the contract's turns this red until
/// somebody puts it on one of the two: until then it is not served.
#[test]
fn the_two_lists_are_the_contracts_list_of_a_persons_methods() {
    let mut ours: Vec<&str> = SERVED
        .iter()
        .map(|(name, _)| *name)
        .chain(LEFT_OUT.iter().map(|(name, _)| *name))
        .collect();
    let mut want: Vec<String> = PERSON_METHODS
        .iter()
        .map(|(port, method)| format!("{port}.{method}"))
        .collect();
    ours.sort_unstable();
    want.sort_unstable();
    assert_eq!(ours, want);
    ours.dedup();
    assert_eq!(ours.len(), PERSON_METHODS.len(), "no name twice");
}

/// The list is the factory's own certificate's alone. The workshop's row is
/// served its nine methods with the verbs they had, and by the name of any
/// other method nothing; a row of the host nothing at all; the settings
/// repository's row nothing; and version 1 opens it to nobody.
#[tokio::test]
async fn the_list_is_of_the_factorys_own_certificate_alone() {
    let nine: [(&str, &[&str]); 9] = [
        ("code-host.facts", &["GET"]),
        ("ticket-writes.file", &["POST"]),
        ("ticket-writes.edit", &["GET", "PATCH"]),
        ("ticket-writes.apply", &["GET", "POST", "PATCH", "DELETE"]),
        ("ticket-writes.add-part", &["GET", "POST"]),
        ("ticket-writes.set-target", &["GET", "PATCH"]),
        ("ticket-writes.edit-target", &["PATCH"]),
        ("code-host-writes.propose", &["GET", "POST", "PATCH"]),
        ("code-host-writes.merge", &["GET", "PUT"]),
    ];
    assert_eq!(person::SERVED, nine);
    let (sup, run) = start_persons().await;
    let others: Vec<Ask> = calls()
        .into_iter()
        .filter(|(method, _, _)| *method != Some("code-host.facts"))
        .collect();
    refused((&sup, &run), "c", NOT_THERE, &named(&others)).await;
    refused((&sup, &run), "b", NOT_THERE, &named(&calls())).await;
    let first: Vec<_> = calls()
        .iter()
        .map(|ask| {
            let text = whole(ask).replacen("/v2/person/", "/v1/person/", 1);
            (format!("{ask:?}"), text)
        })
        .collect();
    refused((&sup, &run), "a", NOT_THERE, &first).await;
    place(&run, &[("c", "workshop", "0000beef", SETTINGS_REPO)]);
    let settings = calls_on(&own_project().replace("acme/web", SETTINGS_REPO));
    refused((&sup, &run), "c", (403, "scope"), &named(&settings)).await;
}

/// The line of a refusal names the method where a list has it, and no verb;
/// nothing of the token, the query, a body or a name of no list is in any.
#[tokio::test]
async fn a_line_holds_the_lists_words_and_nothing_of_the_request() {
    let (_sup, run) = start_persons().await;
    let own = own_project();
    let edit = ask(
        "code-host-writes.edit_change",
        "PATCH",
        format!("{own}/pulls/7"),
    );
    let texts = [
        with_body(&edit, "", r#"{"title":"marker4f7a"}"#),
        with_body(&edit, "", r#"{"marker4f7a":"x"}"#),
        whole(&ask(
            "code-host.checks",
            "GET",
            format!("{own}/commits/{COMMIT}/check-runs?check_name=marker4f7a"),
        )),
        whole(&ask(
            "code-host-writes.merge",
            "PUT",
            format!("{own}/pulls/7/merge?marker4f7a=1"),
        )),
        whole(&ask("marker4f7a.facts", "GET", own.clone())),
        whole(&ask("code-host.facts", "GET", another())),
    ];
    for text in &texts {
        send_as(&run, "a", text).await;
    }
    let kept = lines(&run.records, texts.len()).await;
    let mut words: Vec<_> = kept
        .iter()
        .map(|(seen, _)| {
            (
                seen.status,
                seen.port_method.as_deref(),
                seen.verb.as_deref(),
            )
        })
        .collect();
    let edited = Some("code-host-writes.edit-change");
    let mut want = [
        (200, edited, Some("PATCH")),
        (403, edited, Some("PATCH")),
        (200, Some("code-host.checks"), Some("GET")),
        (503, Some("code-host-writes.merge"), None),
        (503, None, None),
        (403, Some("code-host.facts"), None),
    ];
    // Each line is written after its answer, so two may change places.
    words.sort_unstable();
    want.sort_unstable();
    assert_eq!(words, want);
    let text = written(&run).to_lowercase();
    assert!(!text.contains("marker4f7a"), "{text}");
    assert!(!text.contains("person-token"), "{text}");
}

/// An answer that sends the call elsewhere comes back as it came: the gateway
/// follows none, so the token goes to no other project by one.
#[tokio::test]
async fn an_answer_that_sends_elsewhere_is_not_followed() {
    let to = format!("https://{}{}", shipped_api(), another());
    let moved = Script::Answer(301, vec![("location", to.clone())], Vec::new());
    let sup = fake("supplier", moved).await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    for ask in calls() {
        let got = send_as(&run, "a", &whole(&ask)).await;
        assert_eq!(status_of(&got), 301, "{ask:?}: {got}");
        assert_eq!(header_of(&got, "location"), Some(to.as_str()));
        let out = std::mem::take(&mut *sup.got.lock().unwrap());
        assert_eq!(out.len(), 1, "{ask:?}: one request");
        assert_eq!(out[0].target, ask.2);
    }
}
