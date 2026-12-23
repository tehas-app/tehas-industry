//! The downloads in the meter and in the record of served calls. The
//! component answers the request of a sink and the shim sends it, so the
//! component's own meter never holds it: the host counts it. A program of
//! its own, since the record is named by a word of the environment.

use std::path::PathBuf;
use std::sync::Arc;

// The probe the laws of `tests/laws` run through: this law takes the
// adapter the host makes of it, and reads none of the rest.
#[path = "probe/mod.rs"]
pub mod probe;

use probe::Lie;
use tehas_adapter_api::bindings::tehas::adapter::http::{Error as HttpError, Rule};
use tehas_adapter_api::bindings::tehas::adapter::outcome::Sent as WSent;
use tehas_adapter_api::operator::{self, SOCK_DIR};
use tehas_adapter_api::record::LIVE_CALLS;
use tehas_adapter_api::serve::Served;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::*;

const C: Caller = Caller::new("test.record");

/// A directory of its own for one served site, or for the record.
fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rec-{}-{name}", std::process::id()));
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&dir)
        .expect("the laws may make a temporary directory");
    dir
}

/// The calls of the meter's line of `port`'s reads.
fn calls(meter: &[MeterRow], port: PortName) -> u32 {
    meter
        .iter()
        .filter(|r| (r.caller, r.port, r.pool) == (C, port, Pool::Calls))
        .map(|r| r.calls)
        .sum()
}

/// A fetch and a release file's download, each asked once of a host whose
/// `http` answers `lie`: the outcome of the fetch, the calls the host's
/// meter holds past the component's own, for each port, and the lines of
/// the record as method, outcome and requests.
fn asked(name: &str, lie: Lie) -> (Did, [u32; 2], Vec<String>) {
    let w = World::same_item().blueprint(1, |b| b.attachment("plan.pdf", b"%PDF-1.7 the plan"));
    let at = w.head("main").unwrap();
    let w = w
        .tag("v2.0.0", &at)
        .release("v2.0.0", &[("SUMS", b"the sums")]);
    let files = FakeSite::new(&w)
        .blueprints(&Actor::Ours(Scope::Full), C)
        .unwrap()
        .attachments(BlueprintNo::new(1).unwrap())
        .unwrap()
        .into_items();
    let home = dir(&format!("{name}-log"));
    let record = home.join("calls.tsv");
    std::env::set_var(LIVE_CALLS, &record);
    let fake = FakeSite::new(&w);
    let adapter = Arc::new(probe::adapter(fake.clone(), lie));
    let served = Served::start(&dir(name), adapter).expect("the sockets bind");
    let given = served.dir().display().to_string();
    let site = operator::site_with(
        &|word| (word == SOCK_DIR).then(|| given.clone()),
        Socket::Dispatch,
        Ok(None),
    );
    let by = Actor::Ours(Scope::Full);
    let mut into = Vec::new();
    let fetched = site
        .blueprints(&by, C)
        .unwrap()
        .fetch(&files[0].id, 1 << 20, &mut into);
    let _ = site.code_host(&by, C).unwrap().download(
        &TagName::new("v2.0.0").unwrap(),
        &FileName::new("SUMS").unwrap(),
        1 << 20,
        &mut into,
    );
    // A call's line is written after its end went out, and before the next
    // call of its connection is read: this question waits for both lines.
    let meter = site.meter();
    let past = [PortName::Blueprints, PortName::CodeHost]
        .map(|port| calls(&meter, port) - calls(&fake.meter(), port));
    drop(site);
    drop(served);
    let lines = lines_of(&record);
    scratch_goes(&home, &record);
    (fetched, past, lines)
}

/// Removes the record's scratch folder. The host writes the meter call's
/// own line after that call's end went out, on a connection thread the drop
/// of `Served` does not wait for, and with no held record each line opens
/// the file by its path to create and append. So under load the line can
/// land while the folder goes: the record file comes back between its
/// unlink and the folder's, and the removal finds the folder not empty.
/// It is asked again a few times; past those only that record file may be
/// left, never anything else.
fn scratch_goes(home: &std::path::Path, record: &std::path::Path) {
    for _ in 0..5 {
        match std::fs::remove_dir_all(home) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => panic!("the scratch goes: {e:?}"),
        }
    }
    let left: Vec<PathBuf> = std::fs::read_dir(home)
        .expect("the scratch is read")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    assert!(
        left.iter().all(|path| path == record),
        "the scratch keeps more than the record: {left:?}"
    );
}

/// The record's lines of the two downloads. A line holds its six words
/// and nothing else: no address, no file's name.
fn lines_of(record: &std::path::Path) -> Vec<String> {
    let whole = std::fs::read_to_string(record).expect("the record");
    assert!(!whole.contains("://") && !whole.contains("SUMS"), "{whole}");
    whole
        .lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(|l| ["fetch", "download"].contains(&l[2]))
        .map(|l| [l[2], l[4], l[5]].join(" "))
        .collect()
}

/// Each download is one request of the meter and of the record, sent or
/// not and whatever it ended in, and its line names how it ended. The
/// probe's fake counts one call of its own for each question, which the
/// record holds beside the download: two in all.
#[test]
fn a_download_is_counted_once_and_told_as_what_it_was() {
    let ends = [
        ("ok", Lie::None, "ok"),
        ("gone", Lie::Sink(404, b"no file".to_vec()), "not-found"),
        ("closed", Lie::Sink(403, b"no".to_vec()), "forbidden"),
        (
            "refused",
            Lie::SinkError(HttpError::Refused(Rule::Route)),
            "refused",
        ),
        (
            "failed",
            Lie::SinkError(HttpError::Timeout(WSent::Maybe)),
            "unavailable",
        ),
    ];
    for (name, lie, word) in ends {
        let (fetched, past, lines) = asked(name, lie);
        assert_eq!(fetched.is_ok(), word == "ok", "{name}: {fetched:?}");
        assert_eq!(past, [1, 1], "{name}: one call for each download");
        assert_eq!(
            lines,
            [format!("fetch {word} 2"), format!("download {word} 2")],
            "{name}"
        );
    }
}
