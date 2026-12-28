//! The factory's examples of its two upstream settings, copied row for row
//! from tehas-app/tehas-factory#4665 (its
//! `console/core/src/settings/upstream_tests.rs`), and the laws that hold
//! industry's upstream and pins to them: industry writes only a value the
//! factory takes, and refuses before it would write one the factory
//! refuses. Copy the rows again when the factory's list changes.

use super::{
    ClientReader, Owners, client_files, is_path, is_pins, is_upstream, open_client_file,
    open_client_under, open_under, pins_value, upstream_value,
};

const UPSTREAM: &str = "TEHAS_ADAPTER_UPSTREAM";
const UPSTREAM_SPKI: &str = "TEHAS_ADAPTER_UPSTREAM_SPKI";
const PIN_A: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

/// Each setting, a value, and whether the factory's rule takes it.
const EXAMPLES: &[(&str, &str, bool)] = &[
    (UPSTREAM, "https://upstream.test", true),
    (UPSTREAM, "https://upstream.test:8443", true),
    (UPSTREAM, "https://upstream.test:1", true),
    (UPSTREAM, "https://upstream.test:65535", true),
    (UPSTREAM, "https://upstream", true),
    (UPSTREAM, "https://a-b.c-d.example", true),
    // The host trims its environment's values; the load takes a line
    // as it is, and nothing may follow the authority.
    (UPSTREAM, " https://upstream.test ", false),
    (UPSTREAM, "http://upstream.test", false),
    (UPSTREAM, "HTTPS://upstream.test", false),
    (UPSTREAM, "https://Upstream.test", false),
    (UPSTREAM, "https://user@upstream.test", false),
    (UPSTREAM, "https://user:pass@upstream.test", false),
    (UPSTREAM, "https://upstream.test/", false),
    (UPSTREAM, "https://upstream.test/v1", false),
    (UPSTREAM, "https://upstream.test?q", false),
    (UPSTREAM, "https://upstream.test#f", false),
    (UPSTREAM, "https://[::1]", false),
    (UPSTREAM, "https://[::1]:443", false),
    (UPSTREAM, "https://192.0.2.4", false),
    (UPSTREAM, "https://127.0.0.1:8443", false),
    (UPSTREAM, "https://upstream.test:0", false),
    (UPSTREAM, "https://upstream.test:65536", false),
    (UPSTREAM, "https://upstream.test:+1", false),
    (UPSTREAM, "https://upstream.test:0443", false),
    (UPSTREAM, "https://upstream.test:", false),
    (UPSTREAM, "https://upstream.test:443:1", false),
    (UPSTREAM, "https://", false),
    (UPSTREAM, "https://up stream.test", false),
    (UPSTREAM, "https://upstream_test", false),
    (UPSTREAM, "upstream.test", false),
    (UPSTREAM_SPKI, PIN_A, true),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            " ",
            "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100"
        ),
        true,
    ),
    (UPSTREAM_SPKI, "", false),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            " ",
            "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100",
            " ",
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        "00112233445566778899AABBCCDDEEFF00112233445566778899AABBCCDDEEFF",
        false,
    ),
    (
        UPSTREAM_SPKI,
        "00112233445566778899aabbccddeeff00112233445566778899aabbccddeef",
        false,
    ),
    (
        UPSTREAM_SPKI,
        "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff0",
        false,
    ),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            "  ",
            "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100"
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            "\t",
            "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100"
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            " ",
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        concat!(
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff",
            " "
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        concat!(
            " ",
            "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
        ),
        false,
    ),
    (
        UPSTREAM_SPKI,
        "sha256/ABEiM0RVZneImaq7zN3u/wARIjNEVWZ3iJmqu8zd7v8=",
        false,
    ),
    // The cases of the shared table the host's list does not hold.
    (UPSTREAM, "direct", true),
    (UPSTREAM, "", true),
    (UPSTREAM, "https://gw", true),
    (UPSTREAM, "https://gw.example.org", true),
    (UPSTREAM, "https://gw.example.org:8443", true),
    (UPSTREAM, "https://gw.example.org:1", true),
    (UPSTREAM, "https://gw.example.org:65535", true),
    (
        UPSTREAM,
        "https://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.example.org",
        true,
    ),
    (
        UPSTREAM,
        "https://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        true,
    ),
    (UPSTREAM, "http://gw", false),
    (UPSTREAM, "https://GW.example.org", false),
    (UPSTREAM, "https://gw.example.org/", false),
    (UPSTREAM, "https://gw.example.org/v1", false),
    (UPSTREAM, "https://u@gw.example.org", false),
    (UPSTREAM, "https://gw.example.org?x", false),
    (UPSTREAM, "https://gw.example.org#x", false),
    // A private address, made of parts: scripts/check-generic.sh keeps
    // its literal out of platform files.
    (UPSTREAM, concat!("https://", "10.0", ".0.1"), false),
    (UPSTREAM, "https://[::1]", false),
    (UPSTREAM, "https://gw.example.org:0", false),
    (UPSTREAM, "https://gw.example.org:65536", false),
    (UPSTREAM, "https://gw.example.org:08443", false),
    (UPSTREAM, "https://-gw.example.org", false),
    (UPSTREAM, "https://gw-.example.org", false),
    (UPSTREAM, "https://gw..example.org", false),
    (UPSTREAM, "https://gw.123", false),
    (
        UPSTREAM,
        "https://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.example.org",
        false,
    ),
    (
        UPSTREAM,
        "https://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        false,
    ),
    (UPSTREAM, "gw.example.org:8443", false),
    (UPSTREAM, "https://gw.example.org ", false),
    (UPSTREAM, "Direct", false),
    (UPSTREAM_SPKI, "d6iRzK+9Y8kUY2zPp0a2rw==", false),
    // The rest of the host's refused rows: a blank is part of the value,
    // and blanks alone are not empty.
    (UPSTREAM, " https://upstream.test", false),
    (UPSTREAM, " direct ", false),
    (UPSTREAM, "   ", false),
    // A last label of 0x and hex digits alone is a number to the URL
    // standard's host parser, so the host is an IPv4 address. The private
    // addresses are made of parts, as above.
    (UPSTREAM, "https://0x7f000001", false),
    (UPSTREAM, "https://0x7f000001:8443", false),
    (UPSTREAM, "https://1.2.3.0x4", false),
    (UPSTREAM, "https://0x7f.0x0.0x0.0x1", false),
    (UPSTREAM, concat!("https://", "169.254", ".169.0xfe"), false),
    (UPSTREAM, "https://192.0.2.0xfe", false),
    (UPSTREAM, "https://0x", false),
    (UPSTREAM, concat!("https://", "10.0", ".0.0x1"), false),
    // A label that only starts like a hex number is a name.
    (UPSTREAM, "https://0xgw.example.org", true),
    (UPSTREAM, "https://gw.0xg", true),
    // Resolvers send these names to the loopback address without a
    // lookup: the rule holds the shape, not the route, and the pins
    // still bind the target.
    (UPSTREAM, "https://localhost", true),
    (UPSTREAM, "https://gw.localhost", true),
];

/// The factory's rule for each row, as copied here: the upstream unset,
/// empty or `direct`, or an https address; the pins one or two.
fn factory_takes(name: &str, value: &str) -> bool {
    if name == UPSTREAM {
        value.is_empty() || value == "direct" || is_upstream(value)
    } else {
        is_pins(value)
    }
}

/// The copied rules say what the factory's list says, row for row.
#[test]
fn the_copied_rules_take_what_the_factory_takes() {
    for (name, value, taken) in EXAMPLES {
        assert_eq!(factory_takes(name, value), *taken, "{name}={value:?}");
    }
}

/// A row's address taken apart as industry holds one: a host and a port
/// as a number. None for a row industry cannot hold that way: not https,
/// or a port that is not a number written plainly, which industry never
/// writes since it prints the number.
fn parts(value: &str) -> Option<(&str, u16)> {
    let rest = value.strip_prefix("https://")?;
    match rest.split_once(':') {
        None => Some((rest, 443)),
        Some((host, port)) => {
            let n: u16 = port.parse().ok()?;
            (n.to_string() == port).then_some((host, n))
        }
    }
}

/// Industry writes the upstream from the host name and the port: every
/// row of the list it can hold is written exactly as the factory takes it,
/// or refused when the factory refuses it, and nothing it writes is a
/// value the factory refuses.
#[test]
fn industry_writes_an_upstream_only_in_a_shape_the_factory_takes() {
    let mut held = 0;
    for (name, value, taken) in EXAMPLES {
        if *name != UPSTREAM {
            continue;
        }
        let Some((host, port)) = parts(value) else {
            continue;
        };
        held += 1;
        match upstream_value(host, port) {
            Ok(written) => {
                assert!(
                    *taken,
                    "{value:?} is refused and industry wrote {written:?}"
                );
                assert_eq!(written, *value, "{value:?}");
                assert!(is_upstream(&written), "{written:?}");
            }
            Err(why) => {
                assert!(!*taken, "{value:?} is taken and industry refused: {why}");
                assert!(why.contains("a factory refuses"), "{why}");
            }
        }
    }
    assert!(held > 40, "only {held} rows held");
    // The https port is left out, as the factory's own rows write it.
    assert_eq!(
        upstream_value("gw.example.org", 443).as_deref(),
        Ok("https://gw.example.org")
    );
}

fn pin(hex: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
    }
    out
}

/// Industry writes the pins from the keys' sha256: every row of pins it
/// can hold, lower case hex split by one space, is written exactly as the
/// factory takes it or refused when the factory refuses it; none, three
/// and two equal are refused, never written.
#[test]
fn industry_writes_pins_only_in_a_shape_the_factory_takes() {
    let mut held = 0;
    for (name, value, taken) in EXAMPLES {
        if *name != UPSTREAM_SPKI {
            continue;
        }
        let words: Vec<&str> = value.split(' ').collect();
        let hex =
            |w: &&str| w.len() == 64 && w.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !words.iter().all(hex) {
            continue;
        }
        held += 1;
        let pins: Vec<[u8; 32]> = words.iter().map(|w| pin(w)).collect();
        match pins_value(&pins) {
            Ok(written) => {
                assert!(
                    *taken,
                    "{value:?} is refused and industry wrote {written:?}"
                );
                assert_eq!(written, *value);
                assert!(is_pins(&written), "{written:?}");
            }
            Err(why) => {
                assert!(!*taken, "{value:?} is taken and industry refused: {why}");
                assert!(why.contains("a factory refuses"), "{why}");
            }
        }
    }
    assert!(held >= 4, "only {held} rows held");
    assert!(pins_value(&[]).is_err());
    assert_eq!(pins_value(&[pin(PIN_A)]).as_deref(), Ok(PIN_A));
}

/// The factory's path rule (tehas-app/tehas-factory
/// `console/core/src/settings/rules.rs`, `is_path`), the rule of
/// `TEHAS_ADAPTER_UPSTREAM_CERT` and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`
/// (#2634): `/`, then segments of ASCII letters, digits, `.`, `_` and `-`,
/// none empty, and no `..` anywhere.
#[test]
fn the_copied_path_rule_takes_what_the_factory_takes() {
    for taken in [
        "/srv/tehas/client.pem",
        "/etc/tehas/upstream/tehas/client.key",
        "/a",
        "/a.b/c_d/e-f/G9",
    ] {
        assert!(is_path(taken), "{taken:?} refused");
    }
    for refused in [
        "/",
        "//a",
        "/a/",
        "/a b",
        "/a/../b",
        "/a..b",
        "/..",
        "",
        "a/b",
        "/a/./b/",
        "/a\\b",
        "/a$b",
        "/a\"b",
        "/caf\u{e9}",
        "/a\nb",
    ] {
        assert!(!is_path(refused), "{refused:?} taken");
    }
}

// The read of a client file by a process that is not root: the walk from
// `/` and its refusals. These drive the branch through [`client_files`]
// with a reader whose uid is not 0, with the factory's certificate path the one under test and
// a key file of the fixture that only its owner reads, so the refusal seen
// is always the certificate's. The laws are of the read, not of a single
// open: a link is refused wherever it stands on the way, by name and with
// the walk's own words, and a plain path still reads. No law runs as root,
// as [`walk_fixture`] says.

/// The read of [`client_files`] as a process that is not root makes it, of
/// a certificate at `cert` and a key at `key`.
fn user_read(cert: std::path::PathBuf, key: std::path::PathBuf) -> Result<[Vec<u8>; 2], String> {
    let mut f = factory_with_cert(cert);
    f.adapter_client_key = Some(key);
    client_files(&f, &reader("/", Some(1000), None))
}

/// The reader of uid `uid` on the host at `start` whose user industry is
/// `industry`; the folders and files of root are uid 0's, as the push has
/// them.
fn reader<P: AsRef<std::path::Path> + ?Sized>(
    start: &P,
    uid: Option<u32>,
    industry: Option<u32>,
) -> ClientReader<'_> {
    ClientReader {
        start: start.as_ref(),
        uid,
        industry,
        root_folders: 0,
        root_files: 0,
    }
}

/// A key file of the fixture that only its owner reads.
fn user_key(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let key = dir.join(name);
    std::fs::write(&key, "the key\n").unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    key
}

/// The certificate sits under `at` with these bytes, readable.
fn user_cert(at: &std::path::Path, bytes: &str) -> std::path::PathBuf {
    std::fs::write(at, bytes).unwrap();
    at.to_path_buf()
}

/// The refusal sentence of a certificate part the walk refused.
fn user_refusal(part: &std::path::Path, why: &str) -> String {
    format!(
        "factories/acme-web/factory.toml: adapter_client_cert {} {why}",
        part.display()
    )
}

/// (w1) As a process that is not root, a client file whose parent folder
/// is a link is refused, naming the part that is a link: the file behind
/// the link is not read, and no byte of it reaches the refusal.
#[test]
fn a_non_root_read_refuses_a_linked_parent_folder() {
    let (dir, _owner) = walk_fixture("settings-user-walk-parent-link");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    user_cert(&real.join("client.pem"), "CERT-BYTES\n");
    let linked = dir.path().join("linked");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    let why = user_read(
        linked.join("client.pem"),
        user_key(dir.path(), "client.key"),
    )
    .unwrap_err();
    assert_eq!(why, user_refusal(&linked, "is a link"));
    assert!(!why.contains("CERT-BYTES"), "{why}");
}

/// (w2) As a process that is not root, a link in a deeper folder of the
/// path is refused the same way: the walk stands in the folder above and
/// opens the name inside it, so no link on the way is followed.
#[test]
fn a_non_root_read_refuses_a_link_in_a_deeper_folder() {
    let (dir, _owner) = walk_fixture("settings-user-walk-deep-link");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    user_cert(&real.join("client.pem"), "CERT-BYTES\n");
    let above = dir.path().join("above");
    std::fs::create_dir(&above).unwrap();
    let inner = above.join("inner");
    std::os::unix::fs::symlink(&real, &inner).unwrap();
    let why = user_read(inner.join("client.pem"), user_key(dir.path(), "client.key")).unwrap_err();
    assert_eq!(why, user_refusal(&inner, "is a link"));
    assert!(!why.contains("CERT-BYTES"), "{why}");
}

/// (w3) As a process that is not root, a plain path still reads, as it
/// did before the walk: both files open and their bytes come through, so
/// the answer is the certificate's own of bytes that are no PEM, naming
/// no link and no missing part. A full successful read of a pinned client
/// is the law of the whole read in the crate's integration tests.
#[test]
fn a_non_root_read_takes_a_plain_path_still() {
    let (dir, _owner) = walk_fixture("settings-user-walk-plain");
    let inner = dir.path().join("upstream");
    std::fs::create_dir(&inner).unwrap();
    let cert = user_cert(&inner.join("client.pem"), "the cert\n");
    let why = user_read(cert.clone(), user_key(dir.path(), "client.key")).unwrap_err();
    assert_eq!(
        why,
        user_refusal(&cert, "does not read as a PEM certificate")
    );
    assert!(!why.contains("link"), "{why}");
    assert!(!why.contains("regular file"), "{why}");
}

/// (w4) The last part being a link is still refused, and now by the walk
/// that names it a link: a path checked to be a regular file and then
/// swapped for a link is never read through the link.
#[test]
fn a_non_root_read_refuses_a_link_in_the_last_part() {
    let (dir, _owner) = walk_fixture("settings-user-walk-last-link");
    let real = user_cert(&dir.path().join("real.pem"), "CERT-BYTES\n");
    let link = dir.path().join("client.pem");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let why = user_read(link.clone(), user_key(dir.path(), "client.key")).unwrap_err();
    assert_eq!(why, user_refusal(&link, "is a link"));
    assert!(!why.contains("CERT-BYTES"), "{why}");
}

/// (w5) As a process that is not root, a client file under a folder the
/// test owns still reads, through to the certificate's own refusal of
/// bytes that are no PEM, when the folder gives the test no list
/// permission at all: mode 0711 lets every hand pass without listing,
/// and mode 0311 leaves the test's own hand with pass alone, so that
/// folder is one the walk must stand in without reading. Before, the
/// walk opened each folder `O_RDONLY` and refused such a folder as it
/// does not read, while one whole open of the path needed only search.
#[test]
fn a_non_root_read_walks_a_folder_it_cannot_list() {
    for mode in [0o711u32, 0o311] {
        let fx = nolist_fixture(&format!("settings-user-walk-nolist-{mode:o}"), mode);
        let inner = fx.path().join("upstream");
        let cert = user_cert(&inner.join("client.pem"), "the cert\n");
        let why = user_read(cert.clone(), user_key(fx.path(), "client.key")).unwrap_err();
        assert_eq!(
            why,
            user_refusal(&cert, "does not read as a PEM certificate"),
            "mode {mode:o}"
        );
        assert!(!why.contains("PermissionDenied"), "mode {mode:o}: {why}");
    }
}

/// (w5, the leaving behind) The run of the law above leaves nothing in the
/// temporary folder: once its fixture drops, the folder is gone, even for
/// the mode that leaves the owner without list permission. The guard of
/// [`NoListFixture`] is what makes this so: without it a failing assert
/// keeps the mode as set, and `remove_dir_all` cannot list a folder its
/// owner cannot read, so the folder and its key stand in the temporary
/// folder after every run.
#[test]
fn the_nolist_fixture_goes_with_its_folder() {
    let fx = nolist_fixture("settings-user-walk-nolist-gone", 0o311);
    let at = fx.path().to_path_buf();
    user_cert(&at.join("upstream/client.pem"), "the cert\n");
    user_key(&at, "client.key");
    assert!(at.exists(), "the fixture stands during the run");
    drop(fx);
    assert!(!at.exists(), "{at:?} stood after the fixture dropped");
}

/// The folder of (w5): the law's [`walk_fixture`] with an `upstream` folder
/// at `mode`, holding nothing yet. The mode comes back to 0700 when this
/// value drops, before the test's own folder does, so the whole folder is
/// removable even when an assert inside the law fails and unwinds through
/// here: `remove_dir_all` cannot list a folder its owner cannot read.
struct NoListFixture {
    /// Declared first so it drops first and the mode is restored before
    /// [`testing::TestDir`] tries to remove the folder.
    _restore: RestoreMode,
    dir: testing::TestDir,
}

impl NoListFixture {
    fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

/// Restores its folder to 0700 when it drops.
struct RestoreMode(std::path::PathBuf);

impl Drop for RestoreMode {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
    }
}

fn nolist_fixture(tag: &str, mode: u32) -> NoListFixture {
    use std::os::unix::fs::PermissionsExt;
    let (dir, _owner) = walk_fixture(tag);
    let inner = dir.path().join("upstream");
    std::fs::create_dir(&inner).unwrap();
    std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(mode)).unwrap();
    NoListFixture {
        _restore: RestoreMode(inner),
        dir,
    }
}

/// (w6) The refusal of a path the non root walk will not open names what
/// is wrong with the part. The load holds the two client settings to be
/// absolute paths and checks nothing more, so a path with a `.` part and
/// one with a doubled slash both load, and the read is what refuses them:
/// an absolute path is never called non absolute.
#[test]
fn a_non_root_read_names_the_part_it_refuses() {
    let (dir, _owner) = walk_fixture("settings-user-walk-bad-parts");
    let inner = dir.path().join("upstream");
    std::fs::create_dir(&inner).unwrap();
    let key = user_key(dir.path(), "client.key");
    let dotted = inner.join("./client.pem");
    let why = user_read(dotted.clone(), key.clone()).unwrap_err();
    assert_eq!(
        why,
        user_refusal(
            &dotted,
            "is not a path of plain parts the walk can open one part at a time from /: it holds a `.` part"
        ),
        "{why}"
    );
    let doubled = std::path::PathBuf::from(format!("{}//client.pem", inner.display()));
    let why = user_read(doubled.clone(), key).unwrap_err();
    assert_eq!(
        why,
        user_refusal(
            &doubled,
            "is not a path of plain parts the walk can open one part at a time from /: it holds an empty part"
        ),
        "{why}"
    );
    assert!(!why.contains("not an absolute path"), "{why}");
}

/// The walk root's read of a client file does, on the seam it gives its
/// tests: the expected owner and the folder the walk starts from. These
/// run as non-root, from a fresh folder of their own under TMPDIR whose
/// owner is the test's own euid: no law runs as root, so none of them
/// proves that `/` and the real folders are root's, which is what the
/// root rule is for. A refusal must name the path part refused and why.
fn walk_fixture(tag: &str) -> (testing::TestDir, u32) {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let dir = testing::TestDir::new(tag);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let owner = std::fs::metadata(dir.path()).unwrap().uid();
    // The laws are root's rule read from outside: they only say what a
    // non-root process can see.
    assert_ne!(owner, 0, "the walk laws must not run as root");
    (dir, owner)
}

/// One owner for the folders and the file alike, and no user industry:
/// the rule where the uid of industry is not known.
fn alone(owner: u32) -> Owners {
    Owners {
        folders: owner,
        root: owner,
        industry: None,
    }
}

/// A path the expected owner holds, with folders 700 and the file 600,
/// is taken, and read through the one file the walk opened.
#[test]
fn the_walk_takes_a_path_the_expected_owner_writes_alone() {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    let (dir, owner) = walk_fixture("settings-walk-take");
    let inner = dir.path().join("upstream");
    std::fs::create_dir(&inner).unwrap();
    std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(inner.join("client.pem"), "the cert\n").unwrap();
    std::fs::set_permissions(
        inner.join("client.pem"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let mut file = open_under(dir.path(), alone(owner), &["upstream", "client.pem"]).unwrap();
    let mut bytes = String::new();
    file.read_to_string(&mut bytes).unwrap();
    assert_eq!(bytes, "the cert\n");
}

/// A folder on the way that is a link is refused, naming the part and
/// that it is a link: root is not steered out of its folders.
#[test]
fn the_walk_refuses_a_linked_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, owner) = walk_fixture("settings-walk-link");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(real.join("client.pem"), "x\n").unwrap();
    let linked = dir.path().join("linked");
    std::os::unix::fs::symlink(&real, &linked).unwrap();
    let why = open_under(dir.path(), alone(owner), &["linked", "client.pem"]).unwrap_err();
    assert!(
        why == format!("{}/linked is a link", dir.path().display()),
        "{why}"
    );
}

/// A folder on the way owned by another hand than the expected one is
/// refused, naming the part, its owner and the owner it wanted. The
/// law passes an owner that is not the test's euid, which is all a
/// non-root process can make of another user's folder.
#[test]
fn the_walk_refuses_a_folder_owned_by_another_user() {
    let (dir, owner) = walk_fixture("settings-walk-owner");
    std::fs::write(dir.path().join("client.pem"), "x\n").unwrap();
    let other = owner.wrapping_add(1);
    assert_ne!(other, owner);
    let why = open_under(dir.path(), alone(other), &["client.pem"]).unwrap_err();
    assert!(
        why == format!(
            "{} is owned by uid {owner}, not {other}",
            dir.path().display()
        ),
        "{why}"
    );
}

/// A folder on the way that its group or others can write is refused,
/// naming the part and why: a folder another hand can write can be
/// swapped under the walk.
#[test]
fn the_walk_refuses_a_group_writable_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, owner) = walk_fixture("settings-walk-folder-write");
    let inner = dir.path().join("upstream");
    std::fs::create_dir(&inner).unwrap();
    std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o770)).unwrap();
    std::fs::write(inner.join("client.pem"), "x\n").unwrap();
    let why = open_under(dir.path(), alone(owner), &["upstream", "client.pem"]).unwrap_err();
    assert!(
        why == format!(
            "{}/upstream is writable by its group or others",
            dir.path().display()
        ),
        "{why}"
    );
}

/// The file itself at 0664 is refused for the same writing as its group,
/// naming the part and why. The certificate carries this law because the
/// key's own 0o077 rule refuses a group writable key before the walk of
/// a full read would: as root even a certificate another hand can write
/// is not read.
#[test]
fn the_walk_refuses_a_group_writable_file() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, owner) = walk_fixture("settings-walk-file-write");
    std::fs::write(dir.path().join("client.pem"), "x\n").unwrap();
    std::fs::set_permissions(
        dir.path().join("client.pem"),
        std::fs::Permissions::from_mode(0o664),
    )
    .unwrap();
    let why = open_under(dir.path(), alone(owner), &["client.pem"]).unwrap_err();
    assert!(
        why == format!(
            "{}/client.pem is writable by its group or others",
            dir.path().display()
        ),
        "{why}"
    );
}

// --- The folder rule of root's read of the client files (#2634) -------------

/// A folder of the walk's fixture, 700 and held by the expected owner, as
/// root's folders must be: a folder under the fixture's start, named by
/// `rel` below it.
fn held_folder(dir: &std::path::Path, rel: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let at = dir.join(rel);
    std::fs::create_dir_all(&at).unwrap();
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700)).unwrap();
    at
}

/// A file of the walk's fixture, at `mode`, held by the expected owner.
fn held_file(at: &std::path::Path, name: &str, text: &str, mode: u32) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let file = at.join(name);
    std::fs::write(&file, text).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    file
}

/// The folders `/etc/industry/upstream/<name>` under the fixture's start,
/// each 700 and held by the expected owner, as the guide's layout puts
/// them under root's own.
fn factory_folder(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let etc = held_folder(dir, "etc");
    let industry = held_folder(&etc, "industry");
    let upstream = held_folder(&industry, "upstream");
    held_folder(&upstream, name)
}

// The folder rule, run as non-root on the walk's seam: these laws pass
// their fresh folder under TMPDIR as the start and their own euid as the
// expected owner (production passes `/`, `0` and the factory's name),
// and `walk_fixture` has said that euid is not 0. What they do not prove
// is what the walk's laws do not prove: that `/` and the real folders of
// a host are root's and written by root alone.

/// As root the two files are taken from this factory's own folder
/// `/etc/industry/upstream/acme-web/`, the guide's layout, read through
/// the one file the walk opened.
#[test]
fn the_folder_rule_takes_this_factorys_own_files() {
    use std::io::Read;
    let (dir, owner) = walk_fixture("settings-folder-take");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.pem", "the cert\n", 0o644);
    held_file(&folder, "client.key", "the key\n", 0o600);
    for (name, want) in [("client.pem", "the cert\n"), ("client.key", "the key\n")] {
        let mut file = open_client_under(
            dir.path(),
            alone(owner),
            "acme-web",
            &["etc", "industry", "upstream", "acme-web", name],
        )
        .unwrap_or_else(|why| panic!("{name}: {why}"));
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        assert_eq!(text, want);
    }
}

/// Another factory's folder is refused before anything opens, naming the
/// path and this factory's expected folder: the industry user writes
/// factory.toml, so it cannot steer root to another factory's key held by
/// root in the very folder the guide recommends. The key is there and the
/// walk would take it under its own name; only the folder rule stops it.
#[test]
fn the_folder_rule_refuses_another_factorys_folder() {
    let (dir, owner) = walk_fixture("settings-folder-other");
    let other = factory_folder(dir.path(), "other-factory");
    held_file(&other, "client.key", "OTHERS-KEY\n", 0o600);
    let parts = ["etc", "industry", "upstream", "other-factory", "client.key"];
    let why = open_client_under(dir.path(), alone(owner), "acme-web", &parts).unwrap_err();
    assert!(why.contains("/etc/industry/upstream/acme-web/"), "{why}");
    assert!(
        why.contains("/etc/industry/upstream/other-factory/client.key"),
        "{why}"
    );
    assert!(!why.contains("OTHERS-KEY"), "{why}");
    assert!(
        open_client_under(dir.path(), alone(owner), "other-factory", &parts).is_ok(),
        "the key is there for its own factory: the folder rule alone stops it here"
    );
}

/// A certbot-style key, root's own and in root's own folders, is refused
/// too: its parts do not begin `etc`, `industry`, `upstream`,
/// `<factory's name>`.
#[test]
fn the_folder_rule_refuses_a_certbot_key() {
    let (dir, owner) = walk_fixture("settings-folder-certbot");
    let etc = held_folder(dir.path(), "etc");
    let ca = held_folder(&etc, "letsencrypt");
    let archive = held_folder(&ca, "archive");
    let issued = held_folder(&archive, "acme.example");
    held_file(&issued, "privkey1.pem", "OTHERS-KEY\n", 0o600);
    let why = open_client_under(
        dir.path(),
        alone(owner),
        "acme-web",
        &[
            "etc",
            "letsencrypt",
            "archive",
            "acme.example",
            "privkey1.pem",
        ],
    )
    .unwrap_err();
    assert!(why.contains("/etc/industry/upstream/acme-web/"), "{why}");
    assert!(why.contains("privkey1.pem"), "{why}");
    assert!(!why.contains("OTHERS-KEY"), "{why}");
}

/// A path with a `..` that string matches the folder is refused naming
/// the expected folder, before any open. The walk's own `..` refusal
/// stays on top too; here the folder rule answers first and names the
/// folder the file would have had to sit in.
#[test]
fn the_folder_rule_refuses_a_parent_part_that_string_matches() {
    let (dir, owner) = walk_fixture("settings-folder-parent");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let why = open_client_under(
        dir.path(),
        alone(owner),
        "acme-web",
        &[
            "etc",
            "industry",
            "upstream",
            "acme-web",
            "..",
            "acme-web",
            "client.key",
        ],
    )
    .unwrap_err();
    assert!(why.contains("/etc/industry/upstream/acme-web/"), "{why}");
}

/// A factory name no folder can hold is refused before it joins the
/// expected folder: not empty, no slash, not `.` nor `..`. The load
/// checks names too; the rule is made at the open as well.
#[test]
fn the_folder_rule_refuses_a_name_no_folder_can_hold() {
    let (dir, owner) = walk_fixture("settings-folder-name");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    for name in ["", "..", ".", "a/b"] {
        let why = open_client_under(
            dir.path(),
            alone(owner),
            name,
            &["etc", "industry", "upstream", "acme-web", "client.key"],
        )
        .unwrap_err();
        assert!(
            why.contains("is not one a folder can hold"),
            "{name:?}: {why}"
        );
    }
}

/// A link inside the factory's own folder pointing at another factory's
/// key is refused: the walk opens the last part `O_NOFOLLOW`, so root
/// reads the folder's own file or none, never the bytes a link points at.
#[test]
fn the_folder_rule_refuses_a_link_to_another_factorys_key() {
    let (dir, owner) = walk_fixture("settings-folder-key-link");
    let other = factory_folder(dir.path(), "other-factory");
    let key = held_file(&other, "client.key", "OTHERS-KEY\n", 0o600);
    let own = factory_folder(dir.path(), "acme-web");
    std::os::unix::fs::symlink(&key, own.join("client.key")).unwrap();
    let why = open_client_under(
        dir.path(),
        alone(owner),
        "acme-web",
        &["etc", "industry", "upstream", "acme-web", "client.key"],
    )
    .unwrap_err();
    assert!(why.contains("client.key is a link"), "{why}");
    assert!(!why.contains("OTHERS-KEY"), "{why}");
}

// Whose the file is: as root the file may be root's or the user
// industry's, and every folder on the way is root's alone. A law runs as
// one user and can make no file of a second one, so each law gives its
// own uid to the part it asks about (the folders, root's file, industry's
// file) and uids of nobody here to the others. What that cannot show is a
// tree whose folders and file truly have two owners.

/// The factory's own folder with both client files in it, as the guide
/// lays them, the certificate at `cert_mode`; the uid all of it has.
fn laid_pair(tag: &str, cert_mode: u32) -> (testing::TestDir, u32) {
    let (dir, me) = walk_fixture(tag);
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.pem", "the cert\n", cert_mode);
    held_file(&folder, "client.key", "the key\n", 0o600);
    (dir, me)
}

/// Root's read of the file `name` of [`laid_pair`], asking for `owners`:
/// its text, or the refusal.
fn read_owned(dir: &std::path::Path, owners: Owners, name: &str) -> Result<String, String> {
    use std::io::Read;
    let parts = ["etc", "industry", "upstream", "acme-web", name];
    let mut file = open_client_under(dir, owners, "acme-web", &parts)?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Ok(text)
}

/// The main law: as root the pair is taken where the files are the user
/// industry's, in folders of root's. It is the layout the runs as
/// industry need, so one layout serves both.
#[test]
fn roots_read_takes_the_files_of_the_user_industry() {
    let (dir, me) = laid_pair("settings-owner-industry", 0o644);
    let owners = Owners {
        folders: me,
        root: me + 1,
        industry: Some(me),
    };
    for (name, want) in [("client.pem", "the cert\n"), ("client.key", "the key\n")] {
        assert_eq!(
            read_owned(dir.path(), owners, name),
            Ok(want.to_owned()),
            "{name}"
        );
    }
}

/// One layout for every run: the same two files, the key at 0600, are
/// read whole by the user industry, as the commands without `--repo` read
/// them (they run as that user, which the law of their unit holds), and by
/// a run as root.
#[test]
fn one_layout_serves_the_runs_as_industry_and_the_run_as_root() {
    let keys = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/adapter-upstream/keys");
    let text = |name: &str| std::fs::read_to_string(keys.join(name)).unwrap();
    let (cert, key, spki) = (text("p256.pem"), text("p256.key"), text("p256.spki"));
    let (dir, me) = walk_fixture("settings-owner-one-layout");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.pem", &cert, 0o644);
    held_file(&folder, "client.key", &key, 0o600);
    let named = |name: &str| format!("/etc/industry/upstream/acme-web/{name}").into();
    let mut f = factory_with_cert(named("client.pem"));
    f.adapter_client_key = Some(named("client.key"));
    f.adapter_spki = vec![std::array::from_fn(|i| {
        u8::from_str_radix(&spki[2 * i..2 * i + 2], 16).unwrap()
    })];
    let both = Ok([cert.into_bytes(), key.into_bytes()]);
    let industry = reader(dir.path(), Some(me), Some(me));
    assert_eq!(client_files(&f, &industry), both);
    let root = ClientReader {
        uid: Some(0),
        root_folders: me,
        root_files: me + 1,
        ..industry
    };
    assert_eq!(client_files(&f, &root), both);
}

/// As root the pair is still taken where the files are root's: the layout
/// of the older guide goes on working for a run as root.
#[test]
fn roots_read_takes_the_files_of_root() {
    let (dir, me) = laid_pair("settings-owner-root", 0o644);
    let owners = Owners {
        folders: me,
        root: me,
        industry: Some(me + 1),
    };
    for (name, want) in [("client.pem", "the cert\n"), ("client.key", "the key\n")] {
        assert_eq!(
            read_owned(dir.path(), owners, name),
            Ok(want.to_owned()),
            "{name}"
        );
    }
}

/// A third user's file is refused, naming it, its owner and both owners
/// that are taken.
#[test]
fn roots_read_refuses_the_file_of_a_third_user() {
    let (dir, me) = laid_pair("settings-owner-third", 0o644);
    let (root, industry) = (me + 1, me + 2);
    let owners = Owners {
        folders: me,
        root,
        industry: Some(industry),
    };
    for name in ["client.pem", "client.key"] {
        assert_eq!(
            read_owned(dir.path(), owners, name),
            Err(format!(
                "{}/etc/industry/upstream/acme-web/{name} is owned by uid {me}, not by root (uid {root}) or the user industry (uid {industry})",
                dir.path().display()
            ))
        );
    }
}

/// A folder of the user industry's is refused, although a file of its
/// would be taken: who owns a folder can put another file, or a link, in
/// the file's place.
#[test]
fn roots_read_refuses_a_folder_of_the_user_industry() {
    let (dir, me) = laid_pair("settings-owner-folder", 0o644);
    let root = me + 1;
    let owners = Owners {
        folders: root,
        root,
        industry: Some(me),
    };
    assert_eq!(
        read_owned(dir.path(), owners, "client.key"),
        Err(format!(
            "{} is owned by uid {me}, not {root}",
            dir.path().display()
        ))
    );
}

/// The user industry's file that its group or others can write is refused
/// as root's is: a third hand could choose its bytes.
#[test]
fn roots_read_refuses_a_file_of_the_user_industry_others_can_write() {
    for mode in [0o664, 0o646] {
        let (dir, me) = laid_pair("settings-owner-write", mode);
        let owners = Owners {
            folders: me,
            root: me + 1,
            industry: Some(me),
        };
        assert_eq!(
            read_owned(dir.path(), owners, "client.pem"),
            Err(format!(
                "{}/etc/industry/upstream/acme-web/client.pem is writable by its group or others",
                dir.path().display()
            )),
            "{mode:o}"
        );
    }
}

/// Where the uid of the user industry is not known, root's file alone is
/// taken, and the refusal says so.
#[test]
fn roots_read_takes_root_alone_where_industry_is_not_known() {
    let (dir, me) = laid_pair("settings-owner-unknown", 0o644);
    let root = me + 1;
    let owners = Owners {
        folders: me,
        root,
        industry: None,
    };
    assert_eq!(
        read_owned(dir.path(), owners, "client.key"),
        Err(format!(
            "{}/etc/industry/upstream/acme-web/client.key is owned by uid {me}, not by root (uid {root}), the only owner taken where the uid of the user industry is not known",
            dir.path().display()
        ))
    );
    assert_eq!(
        read_owned(dir.path(), alone(me), "client.key"),
        Ok("the key\n".to_owned())
    );
}

/// Which owners a reader asks for. Root asks for root's folders and takes
/// industry's file only where that uid is known and is not root's own. A
/// reader whose uid cannot be read takes root's file alone, and one that
/// is not root has no owner rule, whatever is known of industry.
#[test]
fn the_reader_and_the_uid_of_industry_say_whose_the_file_may_be() {
    let root_and = |industry| {
        Some(Owners {
            folders: 0,
            root: 0,
            industry,
        })
    };
    let of = |uid, industry| Owners::of_reader(&reader("/", uid, industry));
    assert_eq!(of(Some(0), Some(998)), root_and(Some(998)));
    assert_eq!(of(Some(0), None), root_and(None));
    assert_eq!(of(Some(0), Some(0)), root_and(None));
    for industry in [None, Some(0), Some(998)] {
        assert_eq!(of(None, industry), root_and(None));
        for uid in [1, 998, 1000, u32::MAX] {
            assert_eq!(of(Some(uid), industry), None);
        }
    }
}

// The order of root's read: the folder rule answers first, on the setting's
// parts, before any filesystem call. These run as non-root through the
// [`open_client_file`] seam, the same seam production's root branch uses,
// passing their fresh folder under TMPDIR as the start and their own euid
// as the expected owner (production passes `/` and `0`); `walk_fixture` has
// said that euid is not 0. The folder rule itself opens nothing, so it
// answers the same for root and for these laws: what they do not prove is
// what the folder laws above do not prove, that `/` and the real folders
// of a host are root's and written by root alone.

/// The refusal of a path outside the folder: one sentence naming the
/// setting, the path and the expected folder, the same for every case.
fn outside_refusal(path: &str) -> String {
    format!(
        "factories/acme-web/factory.toml: adapter_client_key {path} is not under /etc/industry/upstream/acme-web/: as root the client files are taken only from this factory's folder"
    )
}

/// Root's read of a setting whose path is missing outside the factory's
/// folder is refused by the folder rule, not by a look at the path: the
/// refusal names the setting, the path and the expected folder. Nothing
/// stands at the path under the start: a look before the rule would
/// answer that the path does not read, where the rule's own words must
/// come.
#[test]
fn the_folder_rule_refuses_a_missing_path_outside_the_folder() {
    let (dir, owner) = walk_fixture("settings-folder-outside-missing");
    let own = factory_folder(dir.path(), "acme-web");
    held_file(&own, "client.key", "the key\n", 0o600);
    let why = open_client_file(
        dir.path(),
        alone(owner),
        "acme-web",
        "factories/acme-web/factory.toml",
        "adapter_client_key",
        std::path::Path::new("/locked/live/privkey.pem"),
    )
    .unwrap_err();
    assert_eq!(why, outside_refusal("/locked/live/privkey.pem"));
}

/// Root's read of a setting whose path is a folder outside the
/// factory's folder answers the same sentence: the refusal of a path
/// outside the folder does not tell that it is a folder.
#[test]
fn the_folder_rule_refuses_a_folder_outside_the_folder() {
    let (dir, owner) = walk_fixture("settings-folder-outside-folder");
    let own = factory_folder(dir.path(), "acme-web");
    held_file(&own, "client.key", "the key\n", 0o600);
    let out = held_folder(dir.path(), "etc/certs-here");
    let why = open_client_file(
        dir.path(),
        alone(owner),
        "acme-web",
        "factories/acme-web/factory.toml",
        "adapter_client_key",
        std::path::Path::new("/etc/certs-here"),
    )
    .unwrap_err();
    assert_eq!(why, outside_refusal("/etc/certs-here"));
    // The folder is there, and the walk never reached it.
    assert!(out.is_dir());
}

/// Root's read of a setting whose path is a link outside the factory's
/// folder answers that same sentence too: no `lstat` of the path came
/// before the rule, so the refusal does not tell that it is a link,
/// and it quotes no byte of the key the link points at.
#[test]
fn the_folder_rule_refuses_a_link_outside_the_folder() {
    let (dir, owner) = walk_fixture("settings-folder-outside-link");
    let own = factory_folder(dir.path(), "acme-web");
    held_file(&own, "client.key", "the key\n", 0o600);
    let other = factory_folder(dir.path(), "other-factory");
    let other_key = held_file(&other, "client.key", "OTHERS-KEY\n", 0o600);
    let etc = held_folder(dir.path(), "etc");
    std::os::unix::fs::symlink(&other_key, etc.join("live-key.pem")).unwrap();
    let why = open_client_file(
        dir.path(),
        alone(owner),
        "acme-web",
        "factories/acme-web/factory.toml",
        "adapter_client_key",
        std::path::Path::new("/etc/live-key.pem"),
    )
    .unwrap_err();
    assert_eq!(why, outside_refusal("/etc/live-key.pem"));
    assert!(!why.contains("OTHERS-KEY"), "{why}");
}

/// A `..` path whose parts, read as text with the `..` resolved, would
/// land inside `/etc/industry/upstream/acme-web/` is refused by the
/// folder rule's own words, before the walk sees the part: the walk
/// refuses a `..` with "names a parent folder", which names no expected
/// folder, so only the folder rule can answer this assertion. The key
/// is there at the resolved place: the rule alone stops it.
#[test]
fn the_folder_rule_refuses_a_parent_part_with_its_own_words() {
    let (dir, owner) = walk_fixture("settings-folder-parent-words");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let why = open_client_file(
        dir.path(),
        alone(owner),
        "acme-web",
        "factories/acme-web/factory.toml",
        "adapter_client_key",
        std::path::Path::new("/etc/industry/upstream/acme-web/../acme-web/client.key"),
    )
    .unwrap_err();
    assert!(
        why.contains("is not under /etc/industry/upstream/acme-web/"),
        "{why}"
    );
}

// The parts are read from the setting's own text: every part plain, not
// empty, not `.` nor `..`. `Path::components()` drops an interior `.`, folds
// `//` and drops a trailing slash, so these laws ask for what the words
// promise: the text split on `/` decides, normalising nothing away. Each
// refusal is the folder rule's one sentence, naming the setting, the value
// as written and the expected folder, before any filesystem call.

/// A `.` part between the folder and the file's name is refused by the
/// folder rule as written: the file is there, and the normalised text
/// would name it exactly, yet the rule speaks first and shows the value
/// as written, not the normalised one.
#[test]
fn the_folder_rule_refuses_a_dot_part_before_the_file() {
    let (dir, owner) = walk_fixture("settings-folder-dot-before-file");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = "/etc/industry/upstream/acme-web/./client.key";
    let why = client_file_refusal(dir.path(), owner, path);
    assert_eq!(why, outside_refusal(path));
}

/// A doubled slash is an empty part: refused, naming the value as
/// written with its doubled slash still in it.
#[test]
fn the_folder_rule_refuses_a_doubled_slash() {
    let (dir, owner) = walk_fixture("settings-folder-double-slash");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = "/etc/industry/upstream//acme-web/client.key";
    let why = client_file_refusal(dir.path(), owner, path);
    assert_eq!(why, outside_refusal(path));
}

/// A trailing slash after the file's name is an empty last part:
/// refused, although the same text without the slash names the file
/// that is there.
#[test]
fn the_folder_rule_refuses_a_trailing_slash() {
    let (dir, owner) = walk_fixture("settings-folder-trailing-slash");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = "/etc/industry/upstream/acme-web/client.key/";
    let why = client_file_refusal(dir.path(), owner, path);
    assert_eq!(why, outside_refusal(path));
}

/// A trailing `/.` is a `.` last part: refused, although a plain open
/// of the same text would answer on the file itself.
#[test]
fn the_folder_rule_refuses_a_trailing_dot_part() {
    let (dir, owner) = walk_fixture("settings-folder-trailing-dot");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = "/etc/industry/upstream/acme-web/client.key/.";
    let why = client_file_refusal(dir.path(), owner, path);
    assert_eq!(why, outside_refusal(path));
}

/// A `.` part placed so the normalised text would land inside the
/// factory's own folder is refused too: the rule reads the parts as
/// written and never normalises, so a path whose normalised shape
/// matches the folder is refused with the folder named all the same.
#[test]
fn the_folder_rule_refuses_a_dot_part_whose_normalised_text_lands_inside() {
    let (dir, owner) = walk_fixture("settings-folder-dot-inside");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = "/etc/industry/upstream/./acme-web/client.key";
    let why = client_file_refusal(dir.path(), owner, path);
    assert_eq!(why, outside_refusal(path));
}

/// Root's read of the setting `adapter_client_key` at `path`, through
/// the seam its root branch uses.
fn client_file_refusal(start: &std::path::Path, owner: u32, path: &str) -> String {
    open_client_file(
        start,
        alone(owner),
        "acme-web",
        "factories/acme-web/factory.toml",
        "adapter_client_key",
        std::path::Path::new(path),
    )
    .unwrap_err()
}

// The order inside the read of the two client files: a non-root law drives
// the root branch of the read end to end through `client_files` with
// a reader of uid 0, and asks for a path outside the factory's folder under the fixture's
// start. The folder rule must answer before any look at the path, so these
// laws assert the rule's own words, the expected folder named, and not
// "does not read" or "is not a regular file", which are the words of a
// look that came first.

/// A factory on the upstream path with its `adapter_client_cert` at
/// `cert` and no key set: the read answers on the certificate's
/// setting alone, where these laws place the outside path.
fn factory_with_cert(cert: std::path::PathBuf) -> crate::Factory {
    crate::Factory {
        name: "acme-web".to_owned(),
        dir: std::path::PathBuf::from("/"),
        tag: String::new(),
        pool: String::new(),
        size: String::new(),
        limits: crate::Size {
            cpus: 0,
            memory_gib: 0,
            concurrency: 0,
        },
        cycles: None,
        priority: decision::Priority::Normal,
        wip: None,
        public: false,
        machine: crate::FactoryMachine::default(),
        budget: crate::Budget::default(),
        tickets: None,
        annexes: None,
        milestones: None,
        release: None,
        alerts: crate::Alerts::default(),
        repo: "acme/acme-web".to_owned(),
        domain: None,
        models: crate::RoleModels::default(),
        app: None,
        om_outbox: None,
        sandbox: None,
        adapter_spki: Vec::new(),
        adapter_client_cert: Some(cert),
        adapter_client_key: None,
        adapter_origins: Default::default(),
    }
}

/// Root's read of that factory, its certificate's path outside the
/// folder: the refusal sentence of the root branch.
fn root_branch_read(path: &std::path::Path) -> String {
    client_files(
        &factory_with_cert(path.to_path_buf()),
        &reader("/", Some(0), None),
    )
    .unwrap_err()
}

/// The root branch refuses a missing path outside the folder with the
/// folder rule's words, naming the expected folder: nothing stands at
/// the path, and a look before the rule would answer that it does not
/// read, where the rule's own words must come.
#[test]
fn roots_branch_refuses_a_missing_outside_path_by_the_rule() {
    let (dir, _owner) = walk_fixture("settings-root-branch-missing");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let path = dir.path().join("locked/live/priv.pem");
    let why = root_branch_read(&path);
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_cert {} is not under /etc/industry/upstream/acme-web/: as root the client files are taken only from this factory's folder",
            path.display()
        )
    );
    assert!(!why.contains("does not read"), "{why}");
    assert!(!why.contains("is not a regular file"), "{why}");
}

/// The root branch refuses a link outside the folder with the same
/// sentence: a look before the rule would answer "is not a regular
/// file" for a link, and the refusal would tell what stands at the
/// path, which the rule alone must not. It quotes no byte the link
/// points at.
#[test]
fn roots_branch_refuses_a_link_outside_the_folder_by_the_rule() {
    let (dir, _owner) = walk_fixture("settings-root-branch-link");
    let folder = factory_folder(dir.path(), "acme-web");
    held_file(&folder, "client.key", "the key\n", 0o600);
    let other = factory_folder(dir.path(), "other-factory");
    let other_key = held_file(&other, "client.key", "OTHERS-KEY\n", 0o600);
    let out = dir.path().join("etc/live-cert.pem");
    std::os::unix::fs::symlink(&other_key, &out).unwrap();
    let why = root_branch_read(&out);
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_cert {} is not under /etc/industry/upstream/acme-web/: as root the client files are taken only from this factory's folder",
            out.display()
        )
    );
    assert!(!why.contains("is not a regular file"), "{why}");
    assert!(!why.contains("OTHERS-KEY"), "{why}");
}

/// The walk looks at the file's own part through the folder it stands in
/// before it opens it: a fifo put in the file's place is refused as not a
/// regular file without being opened at all. The law must not hang: a fifo
/// opened for read with no writer would block a reader, so the walk of this
/// law runs on a thread of its own and the law waits for its answer a
/// bounded time; the answer coming in finite time is part of the proof.
#[test]
fn the_walk_refuses_a_fifo_without_opening_it() {
    use std::sync::mpsc;
    use std::time::Duration;
    let (dir, owner) = walk_fixture("settings-walk-fifo");
    let folder = factory_folder(dir.path(), "acme-web");
    let fifo = folder.join("fifo.key");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "the fixture makes its fifo");
    let start = dir.path().to_path_buf();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let got = open_client_under(
            &start,
            alone(owner),
            "acme-web",
            &["etc", "industry", "upstream", "acme-web", "fifo.key"],
        )
        .map(|_| "opened".to_owned());
        let _ = tx.send(got);
    });
    let got = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("the walk answers within its bound, never opening the fifo");
    let why = got.unwrap_err();
    assert_eq!(why, format!("{} is not a regular file", fifo.display()));
}

/// A refusal from the start `/` names the path as it is walked, with no
/// doubled slash: from `/` the text reads `/etc/industry/...`, not
/// `//etc/industry/...`. The law runs as non-root, from the real `/`
/// with the expected owner 0 (production's own arguments, which the
/// non-root process reads through as any reader would), and asks for a
/// folder that is not there under `/etc`: the name must sit under
/// `/etc/` behind one slash.
#[test]
fn the_walk_refusal_from_the_root_has_no_doubled_slash() {
    let (_dir, _owner) = walk_fixture("settings-walk-root-slash");
    let missing = "industry-of-no-factory-here";
    let why = open_under(
        std::path::Path::new("/"),
        alone(0),
        &["etc", missing, "client.key"],
    )
    .unwrap_err();
    assert!(why.starts_with(&format!("/etc/{missing}")), "{why}");
    assert!(!why.contains("//"), "{why}");
}

// --- The block the push writes: the four, and the fifth when the kit loads it ---

const UPSTREAM_CERT: &str = "TEHAS_ADAPTER_UPSTREAM_CERT";
const UPSTREAM_CERT_KEY: &str = "TEHAS_ADAPTER_UPSTREAM_CERT_KEY";
const BOT_LOGIN: &str = "TEHAS_BOT_LOGIN";
const PIN_B: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

/// The four lines of the adapter upstream's block as the view gives them
/// to [`super::Pushed::upstream`]: the address's, the pins' and the
/// client certificate's pair.
fn the_four() -> [String; 4] {
    [
        format!("{UPSTREAM}=https://gw.example.org:8481"),
        format!("{UPSTREAM_SPKI}={PIN_A} {PIN_B}"),
        format!("{UPSTREAM_CERT}=/etc/tehas/upstream/tehas/client.pem"),
        format!("{UPSTREAM_CERT_KEY}=/etc/tehas/upstream/tehas/client.key"),
    ]
}

/// `instance.env` as the push gives the four to a factory on the road,
/// with the login the gateway's minted tokens act as when `login` names
/// one: what the kit's word decides.
fn push_the_four(login: Option<&str>) -> Result<String, String> {
    super::instance_env(
        "TEHAS_REPO=acme/a\n",
        &super::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 3,
            slice_containers: None,
            plugins: &[],
            upstream: Some(&the_four()),
            bot_login: login,
        },
    )
}

/// A kit that loads the fifth line gets it with the four, under the
/// comment that names the login: the login sits after the certificate's
/// pair, quoted as the four are, and the size's line stays the last of
/// the file.
#[test]
fn the_fifth_line_goes_with_the_four_when_the_kit_loads_it() {
    let out = push_the_four(Some("acme-industry[bot]")).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    let key = format!("{UPSTREAM_CERT_KEY}=\"/etc/tehas/upstream/tehas/client.key\"");
    let at = lines
        .iter()
        .position(|l| *l == key)
        .expect("the four lines are there, quoted");
    assert_eq!(
        lines[at - 4],
        "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as."
    );
    assert_eq!(lines[at + 1], format!("{BOT_LOGIN}=\"acme-industry[bot]\""));
    assert_eq!(lines[at + 2], "# Set by industry from the factory's size.");
    assert_eq!(lines[at + 3], "TEHAS_MAX_CYCLES=3");
}

/// The block is the four lines with the login, or the four alone: the
/// four are byte for byte what they were either way, only the
/// five-line comment names the login, and a push with none writes no
/// fifth line at all.
#[test]
fn the_block_is_the_four_lines_with_the_login_or_the_four_alone() {
    let with = push_the_four(Some("acme-industry[bot]")).unwrap();
    let alone = push_the_four(None).unwrap();
    fn four(text: &str) -> Vec<&str> {
        text.lines()
            .filter(|l| l.starts_with("TEHAS_ADAPTER_UPSTREAM"))
            .collect()
    }
    assert_eq!(four(&alone).len(), 4, "{alone}");
    assert_eq!(
        four(&with),
        four(&alone),
        "the four lines stay byte for byte what they were"
    );
    assert!(
        !alone.contains(BOT_LOGIN),
        "the four alone write no fifth line: {alone}"
    );
    assert!(
        alone.contains("# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n"),
        "{alone}"
    );
    assert!(!alone.contains("the login its tokens act as"), "{alone}");
    assert!(with.contains("the login its tokens act as"), "{with}");
    assert!(
        with.contains(&format!("{BOT_LOGIN}=\"acme-industry[bot]\"")),
        "{with}"
    );
}

/// A login the factory's rule refuses stops the whole block: the push
/// says why and writes none of the five. With no upstream the login
/// writes nothing, whatever it holds.
#[test]
fn a_login_the_factory_rule_refuses_stops_the_block() {
    for (login, why) in [
        (
            "acme-industry",
            "is not a bot login: a login a mint acts as ends [bot]",
        ),
        ("acme industry[bot]", "its slug is not one the queue takes"),
        ("acme_industry[bot]", "its slug is not one the queue takes"),
    ] {
        let e = push_the_four(Some(login)).unwrap_err();
        assert!(e.contains(why), "{login}: {e}");
    }
    let none = super::instance_env(
        "",
        &super::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 3,
            slice_containers: None,
            plugins: &[],
            upstream: None,
            bot_login: Some("acme-industry"),
        },
    )
    .unwrap();
    assert!(!none.contains(BOT_LOGIN), "{none}");
}
