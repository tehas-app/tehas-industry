//! The tehas front on the host: the pin, and `install`, which puts the front
//! the pin names in place as `/usr/local/bin/tehas` from tehas's release.

use std::path::Path;

use industry_host::{Pin, dir, install, parse, pinned};
use provision::layout::Layout;
use settings::RELEASE_REPO_DEFAULT as REPO;
use sha2::{Digest, Sha256};

use crate::common::Host;

const BODY: &str = "#!/bin/sh\necho front\n";

fn sha(data: &str) -> String {
    Sha256::digest(data.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn pin(tag: &str, body: &str) -> Pin {
    parse(&format!(
        "# a pin\ntag {tag}\nfile {} tehas-front-{tag}-linux-x86_64\n",
        sha(body)
    ))
    .unwrap()
}

fn host(tag: &str, body: &str) -> Host {
    let h = Host::default();
    let file = format!("tehas-front-{tag}-linux-x86_64");
    h.1.release(REPO, tag, &[(&file, body)]);
    h
}

fn link(l: &Layout) -> std::path::PathBuf {
    std::fs::read_link(l.bin().join("tehas")).unwrap()
}

#[test]
fn the_pin_this_program_carries_reads() {
    let p = pinned().unwrap();
    assert_eq!(p.file, format!("tehas-front-{}-linux-x86_64", p.tag));
}

/// A fresh host install goes through the pin this program carries, as
/// `init` does, so the version a host gets is the one `cargo xtask tehas
/// front` pinned. The tag is named here once on purpose: moving the pin
/// without looking at what the host will install turns this red.
#[test]
fn a_fresh_host_install_takes_the_version_the_pin_names() {
    let d = testing::TestDir::new("industry-front-carried");
    let l = Layout::under(d.path());
    let carried = pinned().unwrap();
    assert_eq!(
        carried.tag, "v2.1.0-beta.2",
        "the front industry puts on a host"
    );
    // The tag and the file name come from the carried pin. Its hash is
    // this test's own, since the fake release holds the bytes below and
    // not the real front; `init` passes `pinned()` unchanged.
    let pin = Pin {
        sha256: sha(BODY),
        ..carried
    };
    let h = host(&pin.tag, BODY);
    let said = install(&h, &l, &pin, "x86_64").unwrap();
    assert!(
        said.unwrap()
            .contains(&format!("the front of tehas {}", pin.tag))
    );
    assert_eq!(link(&l), Path::new("../lib/industry").join(&pin.file));
    assert_eq!(
        std::fs::read_to_string(dir(&l).join(&pin.file)).unwrap(),
        BODY
    );
}

#[test]
fn a_pin_of_another_shape_is_refused() {
    let good = format!(
        "tag v1.2.0\nfile {} tehas-front-v1.2.0-linux-x86_64\n",
        sha("x")
    );
    assert!(parse(&good).is_ok());
    for bad in [
        format!(
            "tag v1.2.0\nfile {} tehas-front-v1.1.0-linux-x86_64\n",
            sha("x")
        ),
        format!(
            "tag v1.2.0\nfile {} ../tehas-front-v1.2.0-linux-x86_64\n",
            sha("x")
        ),
        "tag v1.2.0\nfile 00 tehas-front-v1.2.0-linux-x86_64\n".to_owned(),
        format!(
            "tag v1.2.0/..\nfile {} tehas-front-v1.2.0/..-linux-x86_64\n",
            sha("x")
        ),
        format!("file {} tehas-front-v1.2.0-linux-x86_64\n", sha("x")),
        "tag v1.2.0\n".to_owned(),
        format!("{good}more\n"),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_front_is_put_in_place_once_and_then_left() {
    let d = testing::TestDir::new("industry-front-once");
    let l = Layout::under(d.path());
    let h = host("v1.2.0", BODY);
    let said = install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("the front of tehas v1.2.0"));
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.2.0-linux-x86_64")
    );
    let file = dir(&l).join("tehas-front-v1.2.0-linux-x86_64");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BODY);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    let asked = h.1.sent();
    assert_eq!(
        install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap(),
        None
    );
    assert_eq!(h.1.sent(), asked, "nothing is downloaded again");
}

#[test]
fn a_new_pin_moves_the_link_and_removes_the_old_front() {
    let d = testing::TestDir::new("industry-front-new");
    let l = Layout::under(d.path());
    install(&host("v1.2.0", BODY), &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    let newer = "#!/bin/sh\necho newer\n";
    install(&host("v1.3.0", newer), &l, &pin("v1.3.0", newer), "x86_64").unwrap();
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.3.0-linux-x86_64")
    );
    let names: Vec<String> = std::fs::read_dir(dir(&l))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["tehas-front-v1.3.0-linux-x86_64"]);
}

#[test]
fn a_download_that_is_not_the_pinned_file_is_refused() {
    let d = testing::TestDir::new("industry-front-hash");
    let l = Layout::under(d.path());
    let h = host("v1.2.0", "#!/bin/sh\necho someone else\n");
    let err = install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap_err();
    assert!(err.contains("not the file industry pins"), "{err}");
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
    let left = std::fs::read_dir(dir(&l)).unwrap().count();
    assert_eq!(left, 0, "nothing is left in the directory");
}

#[test]
fn a_tehas_that_is_not_industrys_is_left() {
    let d = testing::TestDir::new("industry-front-theirs");
    let l = Layout::under(d.path());
    std::fs::create_dir_all(l.bin()).unwrap();
    let h = host("v1.2.0", BODY);
    std::fs::write(l.bin().join("tehas"), "theirs").unwrap();
    let said = install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("left as it is"));
    assert_eq!(
        std::fs::read_to_string(l.bin().join("tehas")).unwrap(),
        "theirs"
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink("/opt/tehas/bin/tehas", l.bin().join("tehas")).unwrap();
    let said = install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("left as it is"));
    assert_eq!(link(&l), Path::new("/opt/tehas/bin/tehas"));
    assert_eq!(h.1.sent(), 0, "nothing is downloaded");
}

#[test]
fn a_host_of_another_architecture_gets_no_front() {
    let d = testing::TestDir::new("industry-front-arch");
    let l = Layout::under(d.path());
    let h = host("v1.2.0", BODY);
    let said = install(&h, &l, &pin("v1.2.0", BODY), "aarch64").unwrap();
    assert!(said.unwrap().contains("no front for aarch64"));
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
}
