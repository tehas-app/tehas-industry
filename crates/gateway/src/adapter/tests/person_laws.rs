//! The laws of what a signed-in person reaches through the gateway on a
//! project's root, over the listener as the product plans it and the
//! shipped entry: the project of the workshop's row alone, for the methods
//! a person is served alone, each with its own verbs. Client a is the
//! factory acme-web, b a row of the host and c a row of the workshop, all
//! of acme/web. Unless a law says otherwise it asks as c, in version 2 and
//! the class `person`.

use super::mint_laws::{
    Goes, SETTINGS_REPO, forwarded, github, holds_no_secret, mints, own_project, request_v2,
    send_as, shipped, shipped_api, shipped_persisted, start_shipped_as, user_path,
};
use super::rows_laws::place;
use super::*;
use port_site::entry::SHIPPED_LIST;
use tehas_adapter_api::lend::PERSON_METHODS;

/// A fake supplier and a listener of the shipped entry before it, with the
/// two rows of acme/web at their places.
pub(super) async fn start_persons() -> (Fake, Running) {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    place(
        &run,
        &[
            ("b", "host", "0000abcd", "acme/web"),
            ("c", "workshop", "0000beef", "acme/web"),
        ],
    );
    (sup, run)
}

/// Another project, as the shipped root writes it.
pub(super) fn another() -> String {
    own_project().replace("acme", "beta")
}

/// One ask: the port method it names, where it names one, its verb, and its
/// path and query on the api host.
pub(super) type Ask = (Option<&'static str>, &'static str, String);

/// The ask `verb` of `path` under the port method `method`.
pub(super) fn ask(method: &'static str, verb: &'static str, path: String) -> Ask {
    (Some(method), verb, path)
}

/// `ask` as a person sends it, their token with it.
pub(super) fn as_person((method, verb, path): &Ask) -> String {
    let named = method
        .map(|m| format!("Tehas-Port-Method: {m}\r\n"))
        .unwrap_or_default();
    request_v2(
        verb,
        "person",
        &format!("{}{path}", shipped_api()),
        &format!("Authorization: {PERSON_TOKEN}\r\n{named}"),
        "",
        FAR,
    )
}

/// Every ask of `asks` by the client `letter` is refused `503` and
/// `not-served`, and nothing is minted or sent for any. All that went
/// another way are named together.
async fn refused(sup: &Fake, run: &Running, letter: &str, asks: &[Ask]) {
    let mut wrong = Vec::new();
    for ask in asks {
        let got = send_as(run, letter, &as_person(ask)).await;
        let word = header_of(&got, UPSTREAM_ERROR).map(str::to_owned);
        let left = std::mem::take(&mut *sup.got.lock().unwrap()).len();
        if (status_of(&got), word.as_deref(), left) != (503, Some(gate::NOT_SERVED), 0) {
            wrong.push((ask.clone(), status_of(&got), word, left));
        }
    }
    assert!(wrong.is_empty(), "{letter} was not refused: {wrong:#?}");
}

/// Every ask of `asks` by the workshop's row goes out as it came, with the
/// person's credential byte for byte, and nothing is minted for it.
async fn passed(sup: &Fake, run: &Running, asks: &[Ask]) {
    let mut wrong = Vec::new();
    for ask in asks {
        let got = send_as(run, "c", &as_person(ask)).await;
        assert!(mints(sup).is_empty(), "{ask:?}: a mint for a person");
        let out = forwarded(sup);
        sup.got.lock().unwrap().clear();
        let went = out.len() == 1
            && out[0].method == ask.1
            && out[0].target == ask.2
            && out[0].header("authorization") == Some(PERSON_TOKEN.as_bytes());
        if status_of(&got) != 200 || !went {
            wrong.push((ask.clone(), status_of(&got), out.len()));
        }
    }
    assert!(wrong.is_empty(), "did not go out: {wrong:#?}");
}

/// What the workshop's presses send: each port method with the verbs and
/// the paths of its calls, as the plugin's own table of routes has them.
pub(super) fn presses() -> Vec<Ask> {
    let calls: [(&str, &[(&str, &str)]); 9] = [
        ("code-host.facts", &[("GET", "")]),
        ("ticket-writes.file", &[("POST", "/issues")]),
        (
            "ticket-writes.edit",
            &[("GET", "/issues/7"), ("PATCH", "/issues/7")],
        ),
        (
            "ticket-writes.apply",
            &[
                ("GET", "/issues/7"),
                ("PATCH", "/issues/7"),
                ("GET", "/issues/7/comments?per_page=100&page=2"),
                ("POST", "/issues/7/comments"),
                ("POST", "/issues/7/labels"),
                ("DELETE", "/issues/7/labels/phase%3Abuild"),
            ],
        ),
        (
            "ticket-writes.add_part",
            &[
                ("GET", "/issues/7"),
                ("GET", "/issues/7/parent"),
                ("POST", "/issues/7/sub_issues"),
            ],
        ),
        (
            "ticket-writes.set_target",
            &[("GET", "/issues/7"), ("PATCH", "/issues/7")],
        ),
        ("ticket-writes.edit_target", &[("PATCH", "/milestones/3")]),
        (
            "code-host-writes.propose",
            &[
                ("GET", ""),
                ("GET", "/pulls?state=open"),
                ("GET", "/git/ref/heads/trunk"),
                ("GET", "/compare/trunk...next"),
                ("POST", "/git/blobs"),
                ("POST", "/git/trees"),
                ("POST", "/git/commits"),
                ("POST", "/git/refs"),
                ("PATCH", "/git/refs/heads/next"),
                ("POST", "/pulls"),
            ],
        ),
        (
            "code-host-writes.merge",
            &[("GET", "/pulls/7"), ("PUT", "/pulls/7/merge")],
        ),
    ];
    calls
        .iter()
        .flat_map(|(method, calls)| {
            calls
                .iter()
                .map(|(verb, path)| ask(method, verb, format!("{}{path}", own_project())))
        })
        .collect()
}

/// Each press of the workshop goes out as the person who pressed. The
/// methods that open the root are a part of the vendored contract's list of
/// a person's methods, so a factory that takes a name away turns this red.
#[tokio::test]
async fn a_person_of_the_workshop_reaches_the_own_project_for_the_nine_methods() {
    for (name, _) in person::SERVED {
        let named = name.split_once('.').expect("a port and its method");
        assert!(PERSON_METHODS.contains(&named), "{name} serves no person");
    }
    let presses = presses();
    let pairs: std::collections::BTreeSet<_> = presses.iter().map(|(_, v, p)| (v, p)).collect();
    assert_eq!(pairs.len(), 22, "the pairs of verb and path");
    let (sup, run) = start_persons().await;
    passed(&sup, &run, &presses).await;
}

/// A person's token reaches every project of theirs, and through the row
/// the row's own alone: no other project, no name that only begins with
/// ours, no barred word and no key that names a project.
#[tokio::test]
async fn a_persons_request_stays_on_the_rows_own_project() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let barred = shipped().reach.roots[0].barred[0].clone();
    let asks = [
        ask("code-host.facts", "GET", another()),
        ask("code-host.facts", "GET", format!("{own}two")),
        ask("code-host.facts", "GET", format!("{own}/{barred}/x")),
        ask(
            "ticket-writes.file",
            "POST",
            format!("{own}/issues?repo=beta/web"),
        ),
    ];
    refused(&sup, &run, "c", &asks).await;
}

/// No stored query and no search goes out as a person: their token would
/// read every project of theirs. Neither the released query nor the
/// provider's own search stands on the root, and under it the words a
/// search rides by are refused however they are written.
#[tokio::test]
async fn a_person_reads_no_document_and_no_search() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let search = shipped().reach.search.expect("the entry names its search");
    let field = search.field.expect("the search has a field");
    let key = search.key.expect("the search has a key");
    let edit = |path: String| ask("ticket-writes.edit", "GET", path);
    let mut asks = vec![
        edit(format!("/{field}/issues?{key}=repo:beta/web")),
        edit(format!("{own}/issues?{key}=repo:beta/web")),
        edit(format!("{own}/issues?page=1&%{:02x}=x", key.as_bytes()[0])),
        edit(format!("{own}/issues?{}=x", key.to_uppercase())),
        edit(format!("{own}/{field}")),
        edit(format!("{own}/%{:02X}{}", field.as_bytes()[0], &field[1..])),
    ];
    for method in ["tickets.what-is", "ticket-writes.apply"] {
        asks.push(ask(method, "POST", shipped_persisted().path));
        asks.push(ask(method, "GET", shipped_persisted().path));
    }
    refused(&sup, &run, "c", &asks).await;
}

/// A method is known by its name alone, with either mark between its
/// words. One that is not served, though the contract lets the host serve
/// it, opens nothing, and neither does a request that names none.
#[tokio::test]
async fn a_person_is_served_the_named_methods_alone() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let part = format!("{own}/issues/7/sub_issues");
    let both = [
        ask("ticket-writes.add-part", "POST", part.clone()),
        ask("ticket-writes.add_part", "POST", part),
    ];
    passed(&sup, &run, &both).await;
    let asks = [
        ask(
            "ticket-writes.mark",
            "POST",
            format!("{own}/issues/7/labels"),
        ),
        ask("runs.run", "GET", format!("{own}/actions/runs/7")),
        ask("tickets.what-is", "GET", format!("{own}/issues/7")),
        ask("tickets.filed-by", "GET", format!("{own}/issues")),
        ask("identity.me", "GET", own.clone()),
        ask("facts", "GET", own.clone()),
        ask("code-host.facts.x", "GET", own.clone()),
        (None, "GET", own),
    ];
    refused(&sup, &run, "c", &asks).await;
}

/// The root opens to a person from the workshop, where people sign in, and
/// from no row of the host. What a factory's own certificate is served is
/// `session_laws`'.
#[tokio::test]
async fn a_person_of_no_workshop_row_stands_on_no_root() {
    let (sup, run) = start_persons().await;
    let mut asks = presses();
    asks.extend(super::session_laws::calls());
    refused(&sup, &run, "b", &asks).await;
}

/// Nothing goes out as a person on the workshop's row of the settings
/// repository, though that repository is the row's own project: root on the
/// host loads what is in it. Neither a press does nor the read of an
/// account, in either version of the protocol.
#[tokio::test]
async fn no_person_goes_out_on_the_workshops_settings_row() {
    let (sup, run) = start_persons().await;
    place(&run, &[("c", "workshop", "0000beef", SETTINGS_REPO)]);
    assert_eq!(another(), own_project().replace("acme/web", SETTINGS_REPO));
    let mut asks = presses();
    for ask in &mut asks {
        ask.2 = ask.2.replace(&own_project(), &another());
    }
    asks.push(ask("identity.me", "GET", user_path()));
    let mut wrong = Vec::new();
    for ask in &asks {
        let text = as_person(ask);
        for (word, text) in [
            ("scope", text.clone()),
            ("version", text.replacen("/v2/person/", "/v1/person/", 1)),
        ] {
            let got = send_as(&run, "c", &text).await;
            let left = std::mem::take(&mut *sup.got.lock().unwrap()).len();
            holds_no_secret(word, &got, true);
            if (status_of(&got), header_of(&got, UPSTREAM_ERROR), left) != (403, Some(word), 0) {
                wrong.push((word, ask.clone(), status_of(&got), left));
            }
        }
    }
    assert!(wrong.is_empty(), "was not refused: {wrong:#?}");
}

/// A method opens the root for the verbs of its own calls.
#[tokio::test]
async fn a_persons_verb_is_its_methods() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let asks = [
        ask("ticket-writes.file", "DELETE", format!("{own}/issues/7")),
        ask(
            "code-host-writes.propose",
            "PUT",
            format!("{own}/pulls/7/merge"),
        ),
        ask("code-host.facts", "POST", format!("{own}/issues")),
        ask("ticket-writes.edit", "PUT", format!("{own}/issues/7")),
    ];
    refused(&sup, &run, "c", &asks).await;
}

/// The project's own address is read and never changed: no rename, no
/// opening to the public, no deleting, with or without a last slash.
#[tokio::test]
async fn a_person_changes_nothing_at_the_root_itself() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    passed(&sup, &run, &[ask("code-host.facts", "GET", own.clone())]).await;
    let asks = [
        ask("ticket-writes.apply", "DELETE", own.clone()),
        ask("ticket-writes.apply", "DELETE", format!("{own}/")),
        ask("ticket-writes.edit", "PATCH", own.clone()),
        ask("code-host-writes.propose", "PATCH", format!("{own}/")),
        ask("code-host-writes.merge", "PUT", own),
    ];
    refused(&sup, &run, "c", &asks).await;
}

/// A `verb` of `path` in `class` by the client that may ask it: the factory
/// under its whole scope, or the person of the workshop.
async fn sent_in(run: &Running, class: &str, verb: &'static str, path: &str) -> String {
    if class == "person" {
        let asked = ask("ticket-writes.apply", verb, path.to_owned());
        return send_as(run, "c", &as_person(&asked)).await;
    }
    let target = format!("{}{path}", shipped_api());
    let text = request_v2(verb, class, &target, "Tehas-Scope: full\r\n", "", FAR);
    send_as(run, "a", &text).await
}

/// A label whose name holds a slash is taken off, and is read, as the factory
/// and as a person: the path goes out as it came, and the record names it so
/// (tehas-app/tehas-factory#5752).
#[tokio::test]
async fn a_label_whose_name_holds_a_slash_is_taken_off() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mut sent = Vec::new();
    for class in ["adapter", "person"] {
        for (verb, past) in [
            ("DELETE", "issues/7/labels/kind%2Fbug"),
            ("DELETE", "issues/7/labels/my%20kind%2Fv2.2"),
            ("GET", "issues/7/labels/kind%2Fbug"),
            ("GET", "labels/kind%2Fbug"),
        ] {
            let path = format!("{own}/{past}");
            let got = sent_in(&run, class, verb, &path).await;
            let out = forwarded(&sup);
            sup.got.lock().unwrap().clear();
            assert_eq!(status_of(&got), 200, "{class} {verb} {path}: {got}");
            assert_eq!(out.len(), 1, "{class} {verb} {path}");
            assert_eq!(
                (out[0].method.as_str(), out[0].target.as_str()),
                (verb, path.as_str())
            );
            // Each line is waited for, so they stand in the order sent.
            sent.push((class.to_owned(), path));
            lines(&run.records, sent.len()).await;
        }
    }
    let kept: Vec<_> = lines(&run.records, sent.len())
        .await
        .into_iter()
        .map(|(seen, _)| (seen.class.unwrap(), seen.path.unwrap()))
        .collect();
    assert_eq!(kept, sent, "the record names each path as it was sent");
}

/// A path with an escaped slash that is no label row, or not in the one
/// spelling of a name, is refused by the path rules: nothing is minted for
/// it and nothing goes out.
#[tokio::test]
async fn a_path_with_an_escaped_slash_goes_out_on_a_label_row_alone() {
    let (sup, run) = start_persons().await;
    let own = own_project();
    let mark = |name: &str| ("DELETE", format!("{own}/issues/7/labels/{name}"));
    let long = format!("{}%2Fb", "l".repeat(49));
    let mut asks: Vec<(&'static str, String)> = [
        "kind%2fbug",
        "kind%252Fbug",
        "%6Bind%2Fbug",
        "%2Fx",
        "x%2F",
        "a%2F%2Fb",
        "a%2F.%2Fb",
        "a%2F..%2Fb",
        "a%2F%2E%2E%2Fb",
        "a%5Cb%2Fc",
        "a%2Fb/c",
        "a%2Fb/",
        "/a%2Fb",
        "a%2Fb?x=1",
        "a%2Fb?",
        long.as_str(),
    ]
    .into_iter()
    .map(mark)
    .collect();
    asks.extend([
        ("PATCH", format!("{own}/labels/kind%2Fbug")),
        ("POST", format!("{own}/issues/7/labels/kind%2Fbug")),
        ("PUT", format!("{own}/issues/7/labels/kind%2Fbug")),
        ("DELETE", format!("{own}/labels/kind%2Fbug")),
        ("DELETE", format!("{own}/issues/7%2F8/labels/bug")),
        ("DELETE", format!("{own}/issues/7/labels%2Fbug")),
        ("DELETE", format!("{own}/issues//labels/kind%2Fbug")),
        ("DELETE", format!("{own}/issues/../labels/kind%2Fbug")),
        (
            "DELETE",
            format!("{own}/issues/7/dependencies/blocked_by/1%2F2"),
        ),
        (
            "DELETE",
            format!("{}/issues/7/labels/kind%2Fbug", another()),
        ),
        ("GET", format!("{own}/contents/a%2Fb")),
        ("GET", format!("{own}%2Fissues")),
        ("GET", format!("{}%2F7", user_path())),
    ]);
    for class in ["adapter", "person"] {
        for (verb, path) in &asks {
            let got = sent_in(&run, class, verb, path).await;
            let left = std::mem::take(&mut *sup.got.lock().unwrap()).len();
            assert_eq!(
                (status_of(&got), header_of(&got, UPSTREAM_ERROR), left),
                (400, Some("protocol"), 0),
                "{class} {verb} {path}"
            );
        }
    }
}
