//! The reading of `latest` and the shape of a download's URL (#1824).

use std::io;

use provision::Output;
use provision::create::Runner;
use provision::layout::{ROOT, read_latest, url};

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
    // `industry upgrade` is a `#[tokio::main]` program that calls this
    // synchronously; 2.0.0 built a current-thread runtime there and
    // panicked ("Cannot start a runtime from within a runtime"), so the
    // host could never self-upgrade. It must answer, not panic.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        for _ in 0..2 {
            let got = Fetches.fetch(
                "https://example.invalid/x",
                64,
                std::time::Duration::from_secs(2),
            );
            assert!(got.is_err(), "{got:?}");
        }
    });
}

/// A runner that keeps the GET every runner has unless a test gives its
/// own, the downloads module's `fetch`, and asks and runs nothing else.
struct Fetches;

impl Runner for Fetches {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "asks nothing"))
    }

    fn run(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "runs nothing"))
    }
}

#[test]
fn the_readme_checks_the_installer_from_the_root_with_the_release_key() {
    let readme = include_str!("../../../../deploy/README.md");
    let key = include_str!("../../../../deploy/minisign.pub")
        .lines()
        .nth(1)
        .unwrap();
    assert!(
        readme.contains(&format!("\nroot={ROOT}\n")),
        "deploy/README.md's root is not {ROOT}"
    );
    assert!(
        readme.contains(&format!("minisign -Vm install -P {key} |")),
        "deploy/README.md does not check install with deploy/minisign.pub"
    );
}
