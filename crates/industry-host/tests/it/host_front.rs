//! The tehas front on the host: the pin, and `install`, which puts the front
//! the pin names in place as `/usr/local/bin/tehas` from tehas's release.

use std::path::Path;

use industry_host::front::{self, Pin};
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
    front::parse(&format!(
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
    let p = front::pinned().unwrap();
    assert_eq!(p.file, format!("tehas-front-{}-linux-x86_64", p.tag));
}

#[test]
fn a_pin_of_another_shape_is_refused() {
    let good = format!(
        "tag v1.2.0\nfile {} tehas-front-v1.2.0-linux-x86_64\n",
        sha("x")
    );
    assert!(front::parse(&good).is_ok());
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
        assert!(front::parse(&bad).is_err(), "{bad}");
    }
}

#[test]
fn the_front_is_put_in_place_once_and_then_left() {
    let d = testing::TestDir::new("industry-front-once");
    let l = Layout::under(d.path());
    let h = host("v1.2.0", BODY);
    let said = front::install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("the front of tehas v1.2.0"));
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.2.0-linux-x86_64")
    );
    let file = front::dir(&l).join("tehas-front-v1.2.0-linux-x86_64");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), BODY);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    let asked = h.1.seen().len();
    assert_eq!(
        front::install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap(),
        None
    );
    assert_eq!(h.1.seen().len(), asked, "nothing is downloaded again");
}

#[test]
fn a_new_pin_moves_the_link_and_removes_the_old_front() {
    let d = testing::TestDir::new("industry-front-new");
    let l = Layout::under(d.path());
    front::install(&host("v1.2.0", BODY), &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    let newer = "#!/bin/sh\necho newer\n";
    front::install(&host("v1.3.0", newer), &l, &pin("v1.3.0", newer), "x86_64").unwrap();
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.3.0-linux-x86_64")
    );
    let names: Vec<String> = std::fs::read_dir(front::dir(&l))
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
    let err = front::install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap_err();
    assert!(err.contains("not the file industry pins"), "{err}");
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
    let left = std::fs::read_dir(front::dir(&l)).unwrap().count();
    assert_eq!(left, 0, "nothing is left in the directory");
}

#[test]
fn a_tehas_that_is_not_industrys_is_left() {
    let d = testing::TestDir::new("industry-front-theirs");
    let l = Layout::under(d.path());
    std::fs::create_dir_all(l.bin()).unwrap();
    let h = host("v1.2.0", BODY);
    std::fs::write(l.bin().join("tehas"), "theirs").unwrap();
    let said = front::install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("left as it is"));
    assert_eq!(
        std::fs::read_to_string(l.bin().join("tehas")).unwrap(),
        "theirs"
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink("/opt/tehas/bin/tehas", l.bin().join("tehas")).unwrap();
    let said = front::install(&h, &l, &pin("v1.2.0", BODY), "x86_64").unwrap();
    assert!(said.unwrap().contains("left as it is"));
    assert_eq!(link(&l), Path::new("/opt/tehas/bin/tehas"));
    assert!(h.1.seen().is_empty(), "nothing is downloaded");
}

#[test]
fn a_host_of_another_architecture_gets_no_front() {
    let d = testing::TestDir::new("industry-front-arch");
    let l = Layout::under(d.path());
    let h = host("v1.2.0", BODY);
    let said = front::install(&h, &l, &pin("v1.2.0", BODY), "aarch64").unwrap();
    assert!(said.unwrap().contains("no front for aarch64"));
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
}
