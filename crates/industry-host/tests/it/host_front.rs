//! The tehas front on the host: the pin, and the install that puts the
//! front the pin names in place as `/usr/local/bin/tehas`, read out of the
//! member `libexec/front/tehas-front` of the signed release tarball, and
//! the check's word about it (tehas-app/tehas-industry#3101). The laws
//! hand the fake site at the reader's seam; no law of them starts a child.

use std::path::Path;
use std::sync::Arc;

use industry_host::{Pin, dir, install_from, parse, pinned, refused};
use provision::layout::{Layout, TEHAS_FRONT_MEMBER, tehas_tarball};
use settings::RELEASE_REPO_DEFAULT as REPO;
use sha2::{Digest, Sha256};
use tehas_ports::Site;
use tehas_ports::fake::{FakeSite, World};

const BODY: &str = "#!/bin/sh\necho front\n";

/// How a line on a front that is not in order ends. That the command mends
/// it is held in host_init.rs, where it runs.
const MENDS: &str = "(sudo industry init --units-only)";

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The release tarball of `tag` as the laws make it: the release's top
/// folder, and the front member inside it.
fn tarball(tag: &str, body: &[u8]) -> Vec<u8> {
    let enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut builder = tar::Builder::new(enc);
    let mut header = tar::Header::new_ustar();
    header.set_size(body.len() as u64);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o755);
    header.set_mtime(0);
    header.set_uid(0);
    header.set_gid(0);
    let path = format!("tehas-{tag}/{TEHAS_FRONT_MEMBER}");
    builder.append_data(&mut header, &path, body).unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

/// The site that reads the release of `tag`: one world, its tarball
/// holding the front member with exactly these bytes.
/// The release tarball's name comes from its one owner, so the laws ask
/// the front for that name and no second spelling stands.
fn release_site(tag: &str, body: &[u8]) -> Arc<dyn Site> {
    let tar = tehas_tarball(tag);
    let bytes = tarball(tag, body);
    let world = World::new()
        .named(REPO)
        .release(tag, &[(tar.as_str(), bytes.as_slice())]);
    Arc::new(FakeSite::new(&world))
}

fn pin(tag: &str, body: &str) -> Pin {
    parse(&format!(
        "# a pin\ntag {tag}\nfile {} {TEHAS_FRONT_MEMBER}\n",
        sha(body.as_bytes())
    ))
    .unwrap()
}

fn link(l: &Layout) -> std::path::PathBuf {
    std::fs::read_link(l.bin().join("tehas")).unwrap()
}

#[test]
fn the_pin_this_program_carries_reads() {
    let p = pinned().unwrap();
    assert_eq!(p.file, TEHAS_FRONT_MEMBER);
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
        carried.tag, "v2.3.0-alpha.4",
        "the front industry puts on a host"
    );
    // The tag and the member name come from the carried pin. Its hash is
    // this test's own, since the fake release holds the bytes below and
    // not the real front; `init` passes `pinned()` unchanged.
    let pin = Pin {
        sha256: sha(BODY.as_bytes()),
        ..carried
    };
    let said = install_from(&l, &pin, "x86_64", || {
        Ok(release_site(&pin.tag, BODY.as_bytes()))
    })
    .unwrap();
    assert!(
        said.unwrap()
            .contains(&format!("the front of tehas {}", pin.tag))
    );
    assert_eq!(
        link(&l),
        Path::new("../lib/industry").join(format!("tehas-front-{}-linux-x86_64", pin.tag))
    );
    assert_eq!(
        std::fs::read_to_string(dir(&l).join(format!("tehas-front-{}-linux-x86_64", pin.tag)))
            .unwrap(),
        BODY
    );
}

#[test]
fn a_pin_of_another_shape_is_refused() {
    let good = format!("tag v1.2.0\nfile {} {TEHAS_FRONT_MEMBER}\n", sha(b"x"));
    assert!(parse(&good).is_ok());
    for bad in [
        format!("tag v1.2.0\nfile {} libexec/front/tehas\n", sha(b"x")),
        format!(
            "tag v1.2.0\nfile {} ../libexec/front/tehas-front\n",
            sha(b"x")
        ),
        "tag v1.2.0\nfile 00 libexec/front/tehas-front\n".to_owned(),
        "tag v1.2.0/..\n".to_owned(),
        format!("file {} {TEHAS_FRONT_MEMBER}\n", sha(b"x")),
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
    let got = install_from(&l, &pin("v1.2.0", BODY), "x86_64", || {
        Ok(release_site("v1.2.0", BODY.as_bytes()))
    })
    .unwrap();
    assert!(got.unwrap().contains("the front of tehas v1.2.0"));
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
    let again = install_from(&l, &pin("v1.2.0", BODY), "x86_64", || {
        panic!("the standing front asks the release for nothing")
    })
    .unwrap();
    assert_eq!(again, None, "nothing is downloaded again");
}

#[test]
fn a_new_pin_moves_the_link_and_removes_the_old_front() {
    let d = testing::TestDir::new("industry-front-new");
    let l = Layout::under(d.path());
    install_from(&l, &pin("v1.2.0", BODY), "x86_64", || {
        Ok(release_site("v1.2.0", BODY.as_bytes()))
    })
    .unwrap();
    let newer = "#!/bin/sh\necho newer\n";
    install_from(&l, &pin("v1.3.0", newer), "x86_64", || {
        Ok(release_site("v1.3.0", newer.as_bytes()))
    })
    .unwrap();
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

/// An upgrade from 2.1 finds the front that line put in place, by its
/// name, and moves it out of the way when the new one stands.
#[test]
fn the_old_front_of_the_2_1_line_goes_when_the_new_one_stands() {
    let d = testing::TestDir::new("industry-front-2-1");
    let l = Layout::under(d.path());
    let old = dir(&l).join("tehas-front-v2.1.0-beta.2-linux-x86_64");
    std::fs::create_dir_all(dir(&l)).unwrap();
    std::fs::write(&old, "#!/bin/sh\necho old\n").unwrap();
    install_from(&l, &pin("v1.3.0", BODY), "x86_64", || {
        Ok(release_site("v1.3.0", BODY.as_bytes()))
    })
    .unwrap();
    assert!(!old.exists(), "the front the 2.1 line left goes");
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.3.0-linux-x86_64")
    );
}

#[test]
fn a_download_that_is_not_the_pinned_member_is_refused() {
    let d = testing::TestDir::new("industry-front-hash");
    let l = Layout::under(d.path());
    let err = install_from(&l, &pin("v1.2.0", BODY), "x86_64", || {
        Ok(release_site("v1.2.0", b"#!/bin/sh\necho someone else\n"))
    })
    .unwrap_err();
    assert!(err.contains("is not the member industry pins"), "{err}");
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
    let left = std::fs::read_dir(dir(&l)).unwrap().count();
    assert_eq!(left, 0, "nothing is left in the directory");
}

#[test]
fn a_tehas_that_is_not_industrys_is_left() {
    let d = testing::TestDir::new("industry-front-theirs");
    let l = Layout::under(d.path());
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("tehas"), "theirs").unwrap();
    let none = || -> Result<Arc<dyn Site>, String> {
        panic!("a tehas that is left asks the release for nothing")
    };
    let said = install_from(&l, &pin("v1.2.0", BODY), "x86_64", none)
        .unwrap()
        .unwrap();
    assert!(said.contains("left as it is"));
    assert_eq!(
        std::fs::read_to_string(l.bin().join("tehas")).unwrap(),
        "theirs"
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink("/opt/tehas/bin/tehas", l.bin().join("tehas")).unwrap();
    let said = install_from(&l, &pin("v1.2.0", BODY), "x86_64", none)
        .unwrap()
        .unwrap();
    assert!(said.contains("left as it is"));
    assert_eq!(link(&l), Path::new("/opt/tehas/bin/tehas"));
}

#[test]
fn a_host_of_another_architecture_gets_no_front() {
    let d = testing::TestDir::new("industry-front-arch");
    let l = Layout::under(d.path());
    let said = install_from(&l, &pin("v1.2.0", BODY), "aarch64", || {
        panic!("a host without a front of its line asks the release for nothing")
    })
    .unwrap();
    assert!(said.unwrap().contains("no front for aarch64"));
    assert!(std::fs::symlink_metadata(l.bin().join("tehas")).is_err());
}

/// What `check` says of a host that never got its front, or lost it.
#[test]
fn the_check_says_a_missing_front() {
    let d = testing::TestDir::new("industry-front-check-missing");
    let l = Layout::under(d.path());
    let p = pin("v1.2.0", BODY);
    let said = refused(&l, &p, "x86_64").unwrap();
    assert!(said.contains("is missing"), "{said}");
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("tehas"), "theirs").unwrap();
    assert!(
        refused(&l, &p, "x86_64")
            .unwrap()
            .contains("a tehas of its own")
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink("/opt/tehas/bin/tehas", l.bin().join("tehas")).unwrap();
    assert!(
        refused(&l, &p, "x86_64")
            .unwrap()
            .contains("not industry's")
    );
}

/// The check asks for the program only where the installation puts one
/// (tehas-app/tehas-industry#3106): on an arch the release has no front
/// for, the absent link is no refusal, and a healthy aarch64 host hears
/// nothing. A link that is there and is someone else's is still refused
/// there; on x86_64 the absent link still is refused.
#[test]
fn the_check_asks_for_the_front_only_where_the_install_puts_one() {
    let d = testing::TestDir::new("industry-front-check-arch");
    let l = Layout::under(d.path());
    let p = pin("v1.2.0", BODY);
    assert_eq!(
        refused(&l, &p, "aarch64"),
        None,
        "a host the release has no front for is not told its check fails"
    );
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("tehas"), "theirs").unwrap();
    assert!(
        refused(&l, &p, "aarch64")
            .unwrap()
            .contains("a tehas of its own")
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    std::os::unix::fs::symlink("/opt/tehas/bin/tehas", l.bin().join("tehas")).unwrap();
    assert!(
        refused(&l, &p, "aarch64")
            .unwrap()
            .contains("not industry's")
    );
    std::fs::remove_file(l.bin().join("tehas")).unwrap();
    // The same host on an arch whose release has a front: the absent link
    // is a refusal, as it was.
    let why = refused(&l, &p, "x86_64").unwrap();
    assert!(why.contains("is missing"), "{why}");
    assert!(why.ends_with(MENDS), "{why}");
}

/// And what it says of a link that stands at another front, or at a file
/// that is no longer the pinned one. A host whose front reads says nothing.
#[test]
fn the_check_says_a_front_that_is_not_the_pinned_one() {
    let d = testing::TestDir::new("industry-front-check-wrong");
    let l = Layout::under(d.path());
    let p = pin("v1.2.0", BODY);
    install_from(&l, &p, "x86_64", || {
        Ok(release_site("v1.2.0", BODY.as_bytes()))
    })
    .unwrap();
    assert_eq!(
        refused(&l, &p, "x86_64"),
        None,
        "a standing front says nothing"
    );
    let why = refused(&l, &pin("v1.3.0", BODY), "x86_64").unwrap();
    assert!(why.contains("is not the front of tehas v1.3.0"), "{why}");
    assert!(why.ends_with(MENDS), "{why}");
    std::fs::write(dir(&l).join("tehas-front-v1.2.0-linux-x86_64"), "tampered").unwrap();
    let why = refused(&l, &p, "x86_64").unwrap();
    assert!(why.contains("does not read as"), "{why}");
    assert!(why.ends_with(MENDS), "{why}");
}

/// The name of the release tarball the front reads is its one owner's,
/// `provision::layout::tehas_tarball`: the release that carries its
/// package under another name is refused, and the error names the file
/// the owner names (tehas-app/tehas-industry#3106).
#[test]
fn the_front_reads_its_tarball_by_the_name_its_owner_names() {
    let bytes = tarball("v1.2.0", BODY.as_bytes());
    let d = testing::TestDir::new("industry-front-owner-name");
    let l = Layout::under(d.path());
    let p = pin("v1.2.0", BODY);
    let world = World::new().named(REPO).release(
        "v1.2.0",
        &[("tehas-v1.2.0-linux-amd64.tar.gz", bytes.as_slice())],
    );
    let err = install_from(&l, &p, "x86_64", || Ok(Arc::new(FakeSite::new(&world)))).unwrap_err();
    assert!(err.contains(&tehas_tarball("v1.2.0")), "{err}");
    assert!(
        std::fs::symlink_metadata(l.bin().join("tehas")).is_err(),
        "a release read under another name puts nothing in place"
    );
    // The owner's own name is the one that reads.
    let d = testing::TestDir::new("industry-front-owner-name-good");
    let l = Layout::under(d.path());
    let world = World::new().named(REPO).release(
        "v1.2.0",
        &[(tehas_tarball("v1.2.0").as_str(), bytes.as_slice())],
    );
    install_from(&l, &p, "x86_64", || Ok(Arc::new(FakeSite::new(&world)))).unwrap();
    assert_eq!(
        link(&l),
        Path::new("../lib/industry/tehas-front-v1.2.0-linux-x86_64")
    );
}
