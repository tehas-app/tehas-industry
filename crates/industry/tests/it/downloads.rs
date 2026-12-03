//! The reading of `latest` and the shape of a download's URL (#1824).

use industry::downloads::{ROOT, read_latest, url};

#[test]
fn latest_is_one_stable_tag_alone() {
    assert_eq!(read_latest(b"v2.0.0\n").unwrap(), "v2.0.0");
    assert_eq!(read_latest(b"v2.0.10").unwrap(), "v2.0.10");
    for bad in [
        &b""[..],
        b"\n",
        b"v2.0.0-beta.1\n",
        b"2.0.0\n",
        b"v2.0\n",
        b"v2.0.0\n\n",
        b"v2.0.0 \n",
        b"v02.0.0\n",
        b"../v2.0.0\n",
        b"v2.0.0\r\n",
        b"\xff",
    ] {
        assert!(read_latest(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_file_is_under_its_tag() {
    assert_eq!(
        url("https://o.example/r", "v2.0.0", "install"),
        "https://o.example/r/v2.0.0/install"
    );
}

#[test]
fn the_root_is_tls_with_no_trailing_slash() {
    assert!(ROOT.starts_with("https://"), "{ROOT}");
    assert!(!ROOT.ends_with('/'), "{ROOT}");
}

#[test]
fn the_release_workflow_copies_to_the_root() {
    let wf = include_str!("../../../../.github/workflows/release.yml");
    assert!(
        wf.contains(&format!("RELEASES_ROOT: {ROOT}\n")),
        "release.yml's RELEASES_ROOT is not {ROOT}"
    );
}

#[test]
fn the_installer_downloads_from_the_root() {
    let install = include_str!("../../../../deploy/install");
    assert!(
        install.contains(&format!("\nROOT={ROOT}\n")),
        "deploy/install's ROOT is not {ROOT}"
    );
}

#[test]
fn fetch_answers_from_inside_a_runtime() {
    // `industry upgrade` runs under the CLI's `#[tokio::main]` runtime, and
    // 1.0.2 built a runtime of its own there: "Cannot start a runtime from
    // within a runtime" stopped the upgrade at its download step. From
    // inside a runtime it must answer, not panic. An unreachable host is
    // enough: the call ends with an error either way.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let got = rt.block_on(async {
        let outside = industry::downloads::fetch(
            "https://example.invalid/x",
            64,
            std::time::Duration::from_secs(2),
        );
        let inside = industry::downloads::fetch(
            "https://example.invalid/x",
            64,
            std::time::Duration::from_secs(2),
        );
        (outside, inside)
    });
    assert!(
        got.0.is_err(),
        "an unreachable host is an error, not a panic"
    );
    assert!(
        got.1.is_err(),
        "the same fetch from inside the runtime, not a panic"
    );
}
