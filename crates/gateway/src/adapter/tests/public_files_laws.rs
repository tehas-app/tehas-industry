//! The laws of an issue's public files read through the gateway
//! (tehas-app/tehas-industry#3092), over the listener as the product plans
//! it and the shipped entry. The adapter host asks such a file as the
//! factory, on an origin that takes no credential: the gateway passes a
//! `GET` on an exact row of the entry on with no token at all, and refuses
//! everything else there as ever. The supplier answers with the signed
//! address of its store, which the adapter host asks in the class `none`.

use super::mint_laws::{
    Goes, github, own_project, request_v2, seen_bytes, send_as, shipped, start_shipped_as, written,
};
use super::release_laws::{SIGNED, download, host_of};
use super::*;
use port_site::entry::SHIPPED_LIST;

/// The port method the adapter host names for a file of an issue.
const FETCH: &str = "blueprints.fetch";
/// A credential no request of these laws may carry on.
const SECRET: &str = "a-secret-of-the-caller";

/// The rows of `origin` a file of an issue is read by, filled for `repo`:
/// each path, and whether the row names the project.
fn rows_of(origin: &str, repo: &str) -> Vec<(String, bool)> {
    let (owner, name) = repo.split_once('/').expect("an owner and a name");
    shipped()
        .reach
        .exact
        .iter()
        .filter(|r| r.origin == origin && r.methods.iter().any(|m| m == FETCH))
        .map(|r| {
            let path = r
                .path
                .replace("{owner}", owner)
                .replace("{name}", name)
                .replace("{no}", "4711")
                .replace("{at}", "42")
                .replace("{id}", "57451991-c6db-40db-b0d5-3fc13ee581bb")
                .replace("{file}", "shot.png");
            (path, r.path.contains("{owner}"))
        })
        .collect()
}

/// A request of the factory's class for `path` on the web origin, as the
/// adapter host asks a file of an issue.
fn asked(method: &str, path: &str, extra: &str, body: &str) -> String {
    asked_by("read", method, path, extra, body)
}

/// As [`asked`], by the scope word `word`.
fn asked_by(word: &str, method: &str, path: &str, extra: &str, body: &str) -> String {
    let target = format!("{}{path}", host_of("web"));
    let extra = format!("Tehas-Scope: {word}\r\nTehas-Port-Method: {FETCH}\r\n{extra}");
    request_v2(method, "adapter", &target, &extra, body, FAR)
}

/// The supplier, and the listener before it: client a is the factory of
/// acme/web, client c a row of beta/web.
async fn start_public() -> (Fake, Running) {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let rows = [("c", "0000abcd", "beta/web")];
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &rows, None).await;
    (sup, run)
}

/// Each of `texts`, asked as client a, is refused as a host outside the
/// origins is, and nothing reaches the supplier: no request and no mint.
async fn refused(sup: &Fake, run: &Running, texts: &[String]) {
    for text in texts {
        let got = send_a(run, text).await;
        assert_eq!(status_of(&got), 403, "{text}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(DESTINATION), "{text}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_public_file_passes_on_its_row_with_no_authorization() {
    let (sup, run) = start_public().await;
    let mut sent = Vec::new();
    for (client, repo) in [("a", "acme/web"), ("c", "beta/web")] {
        for (path, _) in rows_of("web", repo) {
            let got = send_as(&run, client, &asked("GET", &path, "", "")).await;
            assert_eq!(status_of(&got), 200, "{client} {path}: {got}");
            sent.push(path);
        }
    }
    assert_eq!(sent.len(), 8, "four rows of the entry, for two projects");
    let out = sup.got.lock().unwrap().clone();
    let seen: Vec<String> = out.iter().map(|g| g.target.clone()).collect();
    assert_eq!(seen, sent, "each file asked once, and nothing minted");
    for got in &out {
        assert_eq!(got.header("host"), Some(host_of("web").as_bytes()));
        assert_eq!(got.header("authorization"), None, "{}", got.target);
    }
}

/// The word is not judged where no token goes: a factory's read of a public
/// file under a word of its supervisor's is answered as under `read`, with
/// nothing minted.
#[tokio::test]
async fn a_public_file_is_answered_alike_under_a_supervisors_word() {
    let (sup, run) = start_public().await;
    for (path, _) in rows_of("web", "acme/web") {
        let mut bodies = Vec::new();
        for word in ["read", "cycle-lend", "cycle-issues"] {
            sup.got.lock().unwrap().clear();
            let got = send_a(&run, &asked_by(word, "GET", &path, "", "")).await;
            assert_eq!(status_of(&got), 200, "{word} {path}: {got}");
            bodies.push(body_of(&got).to_owned());
            let out = sup.got.lock().unwrap().clone();
            assert_eq!(out.len(), 1, "{word} {path}: the file and no mint");
            assert_eq!(out[0].target, path, "{word}");
            assert_eq!(out[0].header("authorization"), None, "{word} {path}");
        }
        assert!(bodies.iter().all(|b| *b == bodies[0]), "{path}: {bodies:?}");
    }
}

/// `Authorization` and `Cookie` end at the gate. A credential under another
/// name is not among the headers that go on.
#[tokio::test]
async fn a_credential_the_caller_sends_does_not_leave() {
    let (sup, run) = start_public().await;
    let (path, _) = rows_of("web", "acme/web").remove(0);
    for (name, status) in [
        ("Authorization", 400),
        ("Cookie", 400),
        ("Proxy-Authorization", 200),
        ("Private-Token", 200),
        ("X-Api-Key", 200),
    ] {
        let got = send_a(
            &run,
            &asked("GET", &path, &format!("{name}: {SECRET}\r\n"), ""),
        )
        .await;
        assert_eq!(status_of(&got), status, "{name}: {got}");
    }
    assert_eq!(sup.got.lock().unwrap().len(), 3, "the last three left");
    assert!(!seen_bytes(&sup).contains(SECRET), "a credential left");
    assert!(!written(&run).contains(SECRET), "a credential was recorded");
}

/// A path beside a row, one whose word is not of the row's kind, a page of
/// the own project, and the sign-in's row, which is an open call's alone.
#[tokio::test]
async fn the_neighbour_of_a_row_on_its_origin_is_refused() {
    let (sup, run) = start_public().await;
    let rows = rows_of("web", "acme/web");
    let row = &rows[0].0;
    let numbered = rows.iter().find(|(path, _)| path.contains("4711"));
    let exact = shipped().reach.exact;
    let signin = exact.iter().find(|r| r.origin == "web" && credentials(r));
    let texts = [
        format!("{row}/more"),
        row.replace("/assets/", "/asset/"),
        numbered
            .expect("a row with a number")
            .0
            .replace("4711", "word"),
        "/acme/web".to_owned(),
        "/acme/web/blob/trunk/README.md".to_owned(),
        signin.expect("the row of the sign-in").path.clone(),
        own_project(),
    ]
    .map(|path| asked("GET", &path, "", ""));
    refused(&sup, &run, &texts).await;
}

#[tokio::test]
async fn a_query_or_a_body_on_the_row_is_refused() {
    let (sup, run) = start_public().await;
    let (row, _) = rows_of("web", "acme/web").remove(0);
    let chunked = asked("GET", &row, "", "")
        .replace("Content-Length: 0\r\n", "Transfer-Encoding: chunked\r\n")
        + "0\r\n\r\n";
    let texts = [
        asked("GET", &format!("{row}?{SIGNED}"), "", ""),
        asked("GET", &format!("{row}?"), "", ""),
        asked("GET", &row, "", "a body"),
        chunked,
    ];
    refused(&sup, &run, &texts).await;
}

#[tokio::test]
async fn another_method_on_the_row_is_refused() {
    let (sup, run) = start_public().await;
    let (row, _) = rows_of("web", "acme/web").remove(0);
    let texts = ["HEAD", "POST", "PUT", "PATCH", "DELETE"].map(|m| asked(m, &row, "", ""));
    refused(&sup, &run, &texts).await;
}

#[tokio::test]
async fn another_projects_path_is_refused_where_the_row_names_the_project() {
    let (sup, run) = start_public().await;
    let texts: Vec<String> = rows_of("web", "beta/web")
        .into_iter()
        .filter(|(_, named)| *named)
        .map(|(path, _)| asked("GET", &path, "", ""))
        .collect();
    assert_eq!(texts.len(), 2, "two rows name the project");
    refused(&sup, &run, &texts).await;
}

/// A list the settings write is held to as it stands, and version 1 is
/// served as ever: neither is widened by the row.
#[tokio::test]
async fn a_list_of_the_settings_and_version_one_are_not_widened() {
    let (row, _) = rows_of("web", "acme/web").remove(0);
    let target = format!("{}{row}", host_of("web"));
    for (list, status) in [
        (BTreeMap::new(), 403),
        (BTreeMap::from([(host_of("objects"), false)]), 403),
        (BTreeMap::from([(host_of("web"), false)]), 200),
    ] {
        let sup = fake("supplier", github(Goes::Minted)).await;
        let run = start_shipped_as(sup.addr, SHIPPED_LIST, Some(list), &[], None).await;
        let got = send_a(&run, &asked("GET", &row, "", "")).await;
        assert_eq!(status_of(&got), status, "{got}");
        let left = sup.got.lock().unwrap().len();
        assert_eq!(left, usize::from(status == 200));
    }
    let (sup, run) = start_public().await;
    let first = "Tehas-Permissions: contents:read\r\n";
    let text = request("GET", "adapter", &target, first, "", FAR);
    refused(&sup, &run, &[text]).await;
}

/// The store's address of the supplier's redirect, on the store `origin`.
fn store(origin: &str) -> String {
    let (path, _) = rows_of(origin, "acme/web").remove(0);
    format!("{}{path}?{SIGNED}", host_of(origin))
}

/// The supplier's redirect to its store goes back to the adapter host and is
/// not followed here. The second step is the adapter host's own request of
/// the class `none`, which passes by the store's row with the signature as
/// it came. The signature stands in the two messages alone: the records
/// never hold it.
#[tokio::test]
async fn the_redirect_goes_back_and_its_second_step_passes_by_the_row_of_the_store() {
    let to = format!("https://{}", store("objects"));
    let (web, location) = (host_of("web"), to.clone());
    let sup = fake(
        "supplier",
        Script::Route(Arc::new(move |got: &Got| {
            let first = got.header("host") == Some(web.as_bytes());
            let (status, headers) = match first {
                true => (302, vec![("location", location.clone())]),
                false => (200, vec![("content-type", "image/png".to_owned())]),
            };
            (status, headers, b"bytes".to_vec(), Duration::ZERO)
        })),
    )
    .await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    let (row, _) = rows_of("web", "acme/web").remove(0);
    let got = send_a(&run, &asked("GET", &row, "", "")).await;
    assert_eq!(status_of(&got), 302, "{got}");
    assert_eq!(header_of(&got, "location"), Some(to.as_str()));
    assert_eq!(sup.got.lock().unwrap().len(), 1, "not followed here");
    let got = send_a(&run, &download(&store("objects"), FETCH)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = sup.got.lock().unwrap().clone();
    assert_eq!(out.len(), 2, "the second step left");
    assert!(out[1].target.ends_with(SIGNED), "the signature as it came");
    assert_eq!(out[1].header("authorization"), None);
    let seen = lines(&run.records, 2).await;
    let classes: Vec<_> = seen.iter().map(|(l, _)| l.class.as_deref()).collect();
    assert_eq!(classes, [Some("adapter"), Some("none")]);
    assert!(!written(&run).contains("sig="), "a signature was recorded");
}

/// The other store of an issue's files, whose name the fake's certificate
/// does not bear: the listener's own answer to the request lets it through.
#[test]
fn the_second_step_passes_to_the_store_of_pictures_too() {
    let vetted = shipped();
    let reach = Reach {
        table: Some(Arc::new(vetted.reach)),
        entry_origins: Some(Arc::new(origin_hosts(&vetted.origins))),
        ..idle()
    };
    let bound = Bound {
        origins: None,
        ..acme()
    };
    let req = Request::builder()
        .uri(format!("/v2/none/{}", store("user-asset")))
        .header("tehas-request-id", "r-1")
        .header("tehas-deadline", FAR)
        .header("tehas-port-method", FETCH)
        .body(())
        .unwrap();
    let Answer::Work(Work::Forward(out), _) = answer(&bound, &reach, &req, false, Utc::now())
    else {
        panic!("the second step is refused");
    };
    assert_eq!(out.query.as_deref(), Some(SIGNED));
    assert!(out.credential.is_none() && out.sink);
}

/// A redirect that names another place reaches nothing: another host is no
/// origin of the entry, a port and an address are no host name, and plain
/// http is no form of the target. Nor does a name of the entry that
/// resolves inside the network: at both steps its address is refused before
/// it is dialled. No answer and no record shows the signature.
#[tokio::test]
async fn no_step_reaches_an_address_inside_the_network() {
    let (sup, run) = start_public().await;
    let objects = host_of("objects");
    let signed = store("objects");
    let path = signed.strip_prefix(&objects).unwrap();
    for (to, status) in [
        (format!("inside.supplier.test{path}"), 403),
        (format!("localhost{path}"), 400),
        (format!("{}{path}", Ipv4Addr::LOCALHOST), 400),
        (format!("{objects}:8443{path}"), 400),
        (format!("http://{objects}{path}"), 400),
    ] {
        let got = send_a(&run, &download(&to, FETCH)).await;
        assert_eq!(status_of(&got), status, "{to}: {got}");
        assert!(!got.contains("sig="), "{to}: {got}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing left");
    assert!(!written(&run).contains("sig="), "a signature was recorded");

    // The names of the entry resolve to the address given; a private one is
    // never exempt from the checks.
    for inside in [[10, 0, 0, 7], [169, 254, 169, 254]] {
        let at = SocketAddr::from((inside, 443));
        let run = start_shipped_as(at, SHIPPED_LIST, None, &[], None).await;
        let (row, _) = rows_of("web", "acme/web").remove(0);
        for text in [asked("GET", &row, "", ""), download(&signed, FETCH)] {
            let got = send_a(&run, &text).await;
            assert_eq!(status_of(&got), 502, "{at}: {got}");
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("address"), "{at}");
            assert!(!got.contains("sig="), "{got}");
        }
        assert!(!written(&run).contains("sig="), "a signature was recorded");
    }
}
