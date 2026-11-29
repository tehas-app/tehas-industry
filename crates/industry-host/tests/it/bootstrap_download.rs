//! bootstrap's download of industry's release, from object storage with no
//! credential (#1824): the laptop's `gh` sign-in is never asked.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use industry_host::bootstrap::download;
use provision::backend::Output;
use provision::create::Runner;
use provision::github::Reach;
use provision::layout::release::files;
use tehas_ports::Site;

const ROOT: &str = "https://downloads.example/tehas-industry";

/// A laptop that downloads from `shelf`, each URL's body, and runs no
/// program at all.
struct Laptop {
    shelf: HashMap<String, Vec<u8>>,
    /// A URL whose fetch fails, as a connection cut short does.
    broken: Option<String>,
    asked: Mutex<Vec<String>>,
    ran: Mutex<Vec<String>>,
}

impl Laptop {
    /// The release `tag` carrying `names`, each file's body its name but a
    /// `.sha256`'s, which is `sha256sum`'s line for its file.
    fn new(tag: &str, names: &[String]) -> Laptop {
        Laptop {
            shelf: names
                .iter()
                .map(|n| (format!("{ROOT}/{tag}/{n}"), body(n).into_bytes()))
                .collect(),
            broken: None,
            asked: Mutex::default(),
            ran: Mutex::default(),
        }
    }
}

/// The body [`Laptop::new`] gives the file `name`.
fn body(name: &str) -> String {
    match name.strip_suffix(".sha256") {
        Some(file) => sum_line(file, file),
        None => name.to_owned(),
    }
}

/// `sha256sum`'s line for `file`, of `data`.
fn sum_line(file: &str, data: &str) -> String {
    use sha2::Digest;
    let hex: String = sha2::Sha256::digest(data.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{hex}  {file}\n")
}

impl Runner for Laptop {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ran
            .lock()
            .unwrap()
            .push(format!("{program} {}", args.join(" ")));
        Err(io::Error::new(io::ErrorKind::NotFound, "not here"))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn code_host_site(&self, repo: &str, _: Reach) -> Result<Arc<dyn Site>, String> {
        panic!("no code host is asked for a release: {repo}")
    }

    fn downloads_root(&self) -> String {
        ROOT.to_owned()
    }

    fn fetch(&self, url: &str, _: u64, _: Duration) -> Result<Option<Vec<u8>>, String> {
        self.asked.lock().unwrap().push(url.to_owned());
        if self.broken.as_deref() == Some(url) {
            return Err(format!("{url}: the connection was cut"));
        }
        Ok(self.shelf.get(url).cloned())
    }
}

#[test]
fn bootstrap_downloads_the_release_with_no_credential() {
    let names = files("v0.2.0", "x86_64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new("v0.2.0", &names);
    download(&l, "v0.2.0", "x86_64", &dir).unwrap();
    for n in &names {
        assert_eq!(std::fs::read_to_string(dir.join(n)).unwrap(), body(n));
    }
    let want: Vec<String> = names.iter().map(|n| format!("{ROOT}/v0.2.0/{n}")).collect();
    assert_eq!(*l.asked.lock().unwrap(), want);
    assert!(l.ran.lock().unwrap().is_empty(), "gh is never asked");
}

#[test]
fn bootstrap_stops_when_the_release_lacks_a_file() {
    let [tarball, sha, sig] = files("v0.2.0", "x86_64");
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let l = Laptop::new("v0.2.0", &[tarball, sha]);
    let e = download(&l, "v0.2.0", "x86_64", &dir).unwrap_err();
    assert!(
        e.contains("download v0.2.0 for x86_64") && e.contains(&format!("has no {sig}")),
        "{e}"
    );
    assert!(!dir.join(&sig).exists());
}

#[test]
fn bootstrap_refuses_a_tag_that_is_no_release_tag_before_any_download() {
    let dir = testing::TestDir::new("industry-bootstrap-download");
    for tag in ["../v0.2.0", "v0.2", "main", "v0.2.0-dev.1", "v01.2.0"] {
        let l = Laptop::new(tag, &files(tag, "x86_64"));
        let e = download(&l, tag, "x86_64", &dir).unwrap_err();
        assert!(e.contains("is not a release tag"), "{tag}: {e}");
        assert!(l.asked.lock().unwrap().is_empty(), "{tag}");
    }
}

#[test]
fn a_fetch_that_fails_midway_leaves_nothing_written() {
    let names = files("v0.2.0", "x86_64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let mut l = Laptop::new("v0.2.0", &names);
    l.broken = Some(format!("{ROOT}/v0.2.0/{}", names[2]));
    let e = download(&l, "v0.2.0", "x86_64", &dir).unwrap_err();
    assert!(e.contains("the connection was cut"), "{e}");
    let left: Vec<_> = std::fs::read_dir(&*dir).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_symlink_left_as_a_part_file_is_not_written_through() {
    let names = files("v0.2.0", "x86_64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let elsewhere = dir.join("elsewhere");
    std::fs::write(&elsewhere, "kept").unwrap();
    std::os::unix::fs::symlink(&elsewhere, dir.join(format!("{}.part", names[0]))).unwrap();
    let l = Laptop::new("v0.2.0", &names);
    download(&l, "v0.2.0", "x86_64", &dir).unwrap();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "kept");
    assert_eq!(
        std::fs::read_to_string(dir.join(&names[0])).unwrap(),
        names[0]
    );
    assert!(!dir.join(format!("{}.part", names[0])).exists());
}

/// What bootstrap's download stops with when the release's `.sha256` holds
/// `sum`. bootstrap copies and installs only after the download, so a
/// refusal here installs nothing.
fn refused_for_its_sum(sum: &str) -> String {
    let names = files("v0.2.0", "x86_64").to_vec();
    let dir = testing::TestDir::new("industry-bootstrap-download");
    let mut l = Laptop::new("v0.2.0", &names);
    l.shelf.insert(
        format!("{ROOT}/v0.2.0/{}", names[1]),
        sum.as_bytes().to_vec(),
    );
    download(&l, "v0.2.0", "x86_64", &dir).unwrap_err()
}

#[test]
fn bootstrap_refuses_a_tarball_whose_sum_is_not_its_own() {
    let [tarball, _, _] = files("v0.2.0", "x86_64");
    let e = refused_for_its_sum(&sum_line(&tarball, "another file"));
    assert_eq!(
        e,
        format!(
            "download v0.2.0 for x86_64: {tarball}: its SHA-256 is not the one \
             {tarball}.sha256 names"
        )
    );
}

#[test]
fn bootstrap_refuses_a_sum_that_is_not_sha256sums_line() {
    let [tarball, _, _] = files("v0.2.0", "x86_64");
    let want = format!(
        "download v0.2.0 for x86_64: {tarball}.sha256 is not the line sha256sum writes for \
         {tarball}"
    );
    let good = sum_line(&tarball, &tarball);
    let hex = good[..64].to_owned();
    for bad in [
        String::new(),
        format!("{hex}\n"),
        format!("{hex}  other.tar.gz\n"),
        format!("{}  {tarball}\n", hex.to_uppercase()),
        format!("{good}{good}"),
        "\u{fffd}\n".to_owned(),
    ] {
        let e = refused_for_its_sum(&bad);
        assert!(e.starts_with(&want), "{bad:?}: {e}");
    }
}
