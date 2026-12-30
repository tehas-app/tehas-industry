//! A reader whose key was renewed while it read: what a refused key leads to, and what
//! it never leads to.

use chrono::TimeDelta;

use super::*;
use crate::client::Failure;
use crate::reads::{ReadError, Reads};
use crate::record::{HttpsRoad, Reader, Record};
use crate::writing::Writing;

/// The watch's reads as they were before what `then` does to the factory and the record.
async fn before(then: impl AsyncFnOnce(&Bench)) -> (Bench, std::sync::Arc<Reads>) {
    let bench = Bench::new().await;
    let reads = bench.reader(Reader::Watch).reads().unwrap();
    then(&bench).await;
    bench.world().state().sent.clear();
    (bench, reads)
}

/// The ids of the keys that the port was sent, in their order.
fn sent(bench: &Bench) -> Vec<String> {
    let sent = bench.world().state().sent.clone();
    let id = |key: &String| key.split('_').nth(1).unwrap().to_owned();
    sent.iter().map(id).collect()
}

/// The host gives each reader a new key, and the old ones go. The watch had its old key
/// in hand before: its file is put back for that.
async fn renewed(bench: &Bench) {
    let old = Reader::Watch.key_file(NAME, &bench.road().keys.watch);
    let old = bench.keys().join(old);
    let key = std::fs::read(&old).unwrap();
    let passed = bench.host().renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    files::write_atomic(&old, &key, 0o600).unwrap();
}

/// The record of the factory, changed.
fn write(bench: &Bench, change: impl FnOnce(&mut HttpsRoad)) {
    let mut road = bench.road();
    change(&mut road);
    let held = Writing::take_now(&bench.records(), NAME).unwrap();
    Record::https(NAME, road).write(&held, real_now()).unwrap();
}

fn is_refused(e: &ReadError) -> bool {
    matches!(e, ReadError::Refused(refused) if refused.status == 401)
}

/// A renewal between the record's read and the port's answer costs no read: it is made
/// once more, with the key that the record names now.
#[tokio::test]
async fn a_read_with_a_key_that_was_just_renewed_is_made_once_more() {
    let (bench, reads) = before(renewed).await;
    let old = format!("{:08x}", 0x10000);
    assert!(reads.status().await.is_ok());
    assert_eq!(
        sent(&bench),
        [old, bench.road().keys.watch.as_str().to_owned()]
    );
    bench.asked_no_mcp("a renewed key");

    // Its file went before it was looked at: the new key alone is sent.
    let (bench, reads) = before(async |bench| {
        let passed = bench.host().renew_keys(&bench.asked()).await;
        assert_eq!(passed.faults, []);
    })
    .await;
    assert!(reads.status().await.is_ok());
    assert_eq!(sent(&bench), [bench.road().keys.watch.as_str()]);
}

/// The new key is refused too: there is no third read, whatever the record says then.
#[tokio::test]
async fn a_second_key_that_is_refused_is_the_last() {
    let (bench, reads) = before(async |bench| {
        renewed(bench).await;
        bench.world().state().keys.clear();
    })
    .await;
    assert!(is_refused(&reads.status().await.unwrap_err()));
    assert_eq!(sent(&bench).len(), 2);
    bench.asked_no_mcp("two keys refused");
}

/// Where the record names no other key, or says no road of HTTPS that is sound, the
/// refusal is the answer.
#[tokio::test]
async fn a_refused_key_alone_leads_nowhere() {
    type Then = fn(&Bench);
    let rows: [(&str, Then); 4] = [
        ("the same key", |_| {}),
        ("another reader's new key", |bench| {
            write(bench, |road| {
                road.keys.console = crate::KeyId::new("0dd0dd00").unwrap()
            });
        }),
        ("MCP", |bench| {
            let held = Writing::take_now(&bench.records(), NAME).unwrap();
            Record::leave(&held, real_now()).unwrap();
        }),
        ("no record", |bench| {
            std::fs::remove_file(bench.records().join(NAME).join("record.json")).unwrap();
        }),
    ];
    for (when, then) in rows {
        let (bench, reads) = before(async |bench| {
            bench.world().state().keys.clear();
            then(bench);
        })
        .await;
        assert!(is_refused(&reads.status().await.unwrap_err()), "{when}");
        assert_eq!(sent(&bench).len(), 1, "{when}");
        bench.asked_no_mcp(when);
    }
}

/// A key that lacks the right is no key that was renewed: a refusal with 403 sends no
/// other key, though the record names one.
#[tokio::test]
async fn a_key_without_the_right_leads_to_no_other_key() {
    let (bench, reads) = before(async |bench| {
        renewed(bench).await;
        bench.world().state().says = Some(("403 Forbidden", "{}".into()));
    })
    .await;
    let e = reads.status().await.unwrap_err();
    assert!(
        matches!(&e, ReadError::Refused(refused) if refused.status == 403),
        "{e:?}"
    );
    assert_eq!(sent(&bench), [format!("{:08x}", 0x10000)]);
    bench.asked_no_mcp("a key without the right");
}

/// The new record is taken whole. Its key goes to nobody who does not show a certificate
/// of that record, not to one that shows the old one either.
#[tokio::test]
async fn a_new_key_goes_to_the_new_records_certificate_alone() {
    let (bench, reads) = before(async |bench| {
        renewed(bench).await;
        // The port goes on showing the certificate of before.
        let args = ["read-cert", "make", "--json"].map(str::to_owned);
        factory_api::factory::Backend::run(bench, NAME, &args)
            .await
            .unwrap();
        let new = bench.world().state().certs[1].pin();
        write(bench, |road| {
            let ends = real_now() + TimeDelta::days(60);
            (road.pin, road.waiting) = (crate::Pinned::kept(new, ends, real_now()), None);
        });
    })
    .await;
    let e = reads.status().await.unwrap_err();
    assert!(
        matches!(e, ReadError::Failed(Failure::NotThisFactory { .. })),
        "{e:?}"
    );
    assert_eq!(sent(&bench), [format!("{:08x}", 0x10000)]);

    // No certificate of it is trusted, or it agreed with the factory too long ago.
    let stopped: [fn(&mut HttpsRoad); 2] = [
        |road| (road.pin, road.waiting) = (None, road.pin.take()),
        |road| road.compared -= TimeDelta::days(4),
    ];
    for change in stopped {
        let (bench, reads) = before(async |bench| {
            renewed(bench).await;
            write(bench, change);
        })
        .await;
        assert!(reads.status().await.is_err());
        assert_eq!(sent(&bench).len(), 1);
    }
}
