//! The laws of a release read through the gateway: the listener planned as
//! the product plans its own, over the shipped entry, so its hosts and its
//! rows are the true ones. The rows file binds industry's own repositories
//! and a factory of no `adapter_origins` is the one a create makes; both
//! reach what the entry names. The file itself is read from the store the
//! supplier sends the reader to, at an address the store signed.

use serde_json::json;

use super::mint_laws::{
    MINTED, adapter_v2, forwarded, github, own_project, request_v2, send_as, shipped_api,
    start_shipped_as,
};
use super::*;
use port_site::entry::{SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD};

/// The signature a store puts on an address it hands out, in part.
pub(super) const SIGNED: &str = "sp=r&se=2999-01-01T00%3A00%3A00Z&sig=abc%2Bdef%3D";

/// The two reads of a release in `project`: the release by its tag, then
/// one of its files by its id, which the supplier answers with the signed
/// address of its store.
fn release_reads(project: &str) -> [String; 2] {
    let api = shipped_api();
    [
        format!("{api}{project}/releases/tags/v9.9.9"),
        format!("{api}{project}/releases/assets/4711"),
    ]
}

/// The entry's origin `id`, as the shipped list names it.
pub(super) fn host_of(id: &str) -> String {
    port_site::entry::adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
        .expect("the shipped entry reads")
        .origins
        .into_iter()
        .find(|o| o.id == id)
        .unwrap_or_else(|| panic!("the shipped entry names no origin {id}"))
        .host
}

/// A download of the `none` class, as the adapter host asks it.
pub(super) fn download(target: &str, port: &str) -> String {
    let port = format!("Tehas-Port-Method: {port}\r\n");
    request_v2("GET", "none", target, &port, "", FAR)
}

/// A row of the rows file reads a release of its own repository: the hosts
/// are the entry's, the fence the entry's reach, the token the App's for
/// that one repository. Another repository stays refused.
#[tokio::test]
async fn a_row_reads_a_release_of_its_repository_over_the_hosts_of_the_entry() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let rows = [("c", "0000abcd", "beta/web")];
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &rows, None).await;
    let theirs = own_project().replace("acme", "beta");
    for target in release_reads(&theirs) {
        let got = send_as(&run, "c", &adapter_v2(&target, "read", FAR)).await;
        assert_eq!(status_of(&got), 200, "{target}: {got}");
    }
    let out = forwarded(&sup);
    assert_eq!(out.len(), 2, "both reads left for the wire");
    for got in &out {
        assert_eq!(
            got.header("authorization"),
            Some(format!("Bearer {MINTED}1").as_bytes()),
            "the minted token of that repository, and nothing else"
        );
    }
    let [other, _] = release_reads(&own_project());
    let got = send_as(&run, "c", &adapter_v2(&other, "read", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"));
    assert_eq!(forwarded(&sup).len(), 2, "nothing more left");
}

/// A factory whose settings write no `adapter_origins` reaches the hosts
/// of the entry, each in its own class; a host the entry does not name is
/// refused in every class.
#[tokio::test]
async fn a_factory_without_a_list_of_its_own_reaches_the_hosts_of_the_entry_alone() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    let [release, _] = release_reads(&own_project());
    let got = send_a(&run, &adapter_v2(&release, "read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    for text in [
        download(&release, "code-host.download"),
        download("files.supplier.test/a", "code-host.download"),
        adapter_v2(
            &format!("files.supplier.test{}", own_project()),
            "read",
            FAR,
        ),
        adapter_v2(&format!("{}/a", host_of("assets")), "read", FAR),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 403, "{text}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(DESTINATION), "{text}");
    }
    assert_eq!(forwarded(&sup).len(), 1, "the one read alone left");
}

/// A list the settings write is held to as it stands: a host of the entry
/// it leaves out is not reached.
#[tokio::test]
async fn a_list_of_the_settings_is_not_widened_by_the_entry() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let list = BTreeMap::from([("files.supplier.test".to_owned(), false)]);
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, Some(list), &[], None).await;
    let [release, _] = release_reads(&own_project());
    let got = send_a(&run, &adapter_v2(&release, "read", FAR)).await;
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(DESTINATION));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// A factory closed on purpose stays closed: a list written empty is no
/// list left out, and reaches no host of the entry in any class or version.
#[tokio::test]
async fn a_list_written_empty_reaches_nothing() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let list = Some(BTreeMap::new());
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, list, &[], None).await;
    let [release, _] = release_reads(&own_project());
    let store = format!("{}/a", host_of("objects"));
    let person = format!("Authorization: {PERSON_TOKEN}\r\nTehas-Port-Method: code-host.facts\r\n");
    for text in [
        adapter_v2(&release, "read", FAR),
        download(&store, "code-host.download"),
        request_v2("GET", "person", &release, &person, "", FAR),
        none_get(&store),
        person_get(&release),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 403, "{text}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(DESTINATION), "{text}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

/// Hosts that come from the entry come with its rows, whatever version a
/// request is written in: a factory without a list sends no path of its
/// own choice by writing version 1. A row of the rows file is not served
/// version 1 at all.
#[tokio::test]
async fn version_one_asks_the_rows_of_the_entry_where_the_hosts_are_the_entrys() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let rows = [("c", "0000abcd", "beta/web")];
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &rows, None).await;
    let api = shipped_api();
    for (who, status, word) in [("a", 503, gate::NOT_SERVED), ("c", 403, "version")] {
        for text in [
            person_get(&format!("{api}/of/no/row")),
            none_get(&format!("{}/of/no/row", host_of("objects"))),
        ] {
            let got = send_as(&run, who, &text).await;
            assert_eq!(status_of(&got), status, "{who} {text}: {got}");
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some(word), "{who} {text}");
        }
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing was sent");
}

/// A download follows the signed address of a store the entry has a row
/// for: the row is held by its path, the store's signature goes out as it
/// came, and no credential rides it. The same signature on a path of no
/// row, on a request that is no download, and one past the bound, are
/// refused.
#[tokio::test]
async fn a_download_follows_the_signed_address_of_a_store_by_its_row() {
    let sup = fake("supplier", github(mint_laws::Goes::Minted)).await;
    let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
    let store = host_of("objects");
    let row = port_site::entry::adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
        .expect("the shipped entry reads")
        .reach
        .exact
        .into_iter()
        .find(|r| r.origin == "objects")
        .expect("the shipped entry has a row for the store of files");
    let path = row.path.replace("{no}", "4711").replace("{at}", "42");
    let signed = format!("{path}?{SIGNED}");
    let got = send_a(
        &run,
        &download(&format!("{store}{signed}"), &row.methods[0]),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1, "the download left");
    assert_eq!(out[0].target, signed, "the signature as it came");
    assert_eq!(out[0].header("authorization"), None, "no credential");
    for text in [
        download(&format!("{store}/else{signed}"), &row.methods[0]),
        download(&format!("{store}{signed}"), "blueprints.blueprint"),
        download(
            &format!("{store}{signed}{}", "a".repeat(SIGNED_QUERY)),
            &row.methods[0],
        ),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{text}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some(gate::NOT_SERVED),
            "{text}"
        );
    }
    assert_eq!(forwarded(&sup).len(), 1, "nothing more left");
}

/// The shipped list with a row for the store of release files, where the
/// entry has none of its own.
fn list_with_the_release_store() -> String {
    let mut list: serde_json::Value = serde_json::from_str(SHIPPED_LIST).unwrap();
    let rows = list["entries"][0]["entry"]["reach"]["exact"]
        .as_array_mut()
        .expect("the rows of the shipped entry");
    if !rows.iter().any(|r| r["origin"] == "assets") {
        rows.push(json!({
            "origin": "assets",
            "method": "GET",
            "path": "/github-production-release-asset/{no}/{id}",
            "vars": {
                "no": {"ty": "bigid", "source": "adapter"},
                "id": {"ty": "tag", "source": "adapter"},
            },
            "keys": {},
            "body": null,
            "credential": "none",
            "methods": ["code-host.download"],
        }));
    }
    list.to_string()
}

/// The last step of a release's download, the signed address of the store
/// of release files, passes once the entry has the row of that store: the
/// gateway needs nothing more for it.
#[test]
fn a_release_file_is_read_from_its_store_where_the_entry_has_the_row() {
    let vetted =
        port_site::entry::adapter(&list_with_the_release_store(), SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the entry reads with the row of the store");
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
        .uri(format!(
            "/v2/none/{}/github-production-release-asset/1411216280/57451991-c6db-40db-b0d5-3fc13ee581bb?{SIGNED}",
            host_of("assets")
        ))
        .header("tehas-request-id", "r-1")
        .header("tehas-deadline", FAR)
        .header("tehas-port-method", "code-host.download")
        .body(())
        .unwrap();
    let now: DateTime<Utc> = "2026-12-20T12:00:00Z".parse().unwrap();
    match answer(&bound, &reach, &req, false, now) {
        Answer::Work(Work::Forward(out), _) => {
            assert_eq!(
                out.query.as_deref(),
                Some(SIGNED),
                "the signature as it came"
            );
            assert!(out.credential.is_none(), "no credential rides it");
        }
        Answer::Done(reply, _) => panic!("refused with {}", reply.status()),
        Answer::Work(..) => panic!("another work than the forwarding"),
    }
}
