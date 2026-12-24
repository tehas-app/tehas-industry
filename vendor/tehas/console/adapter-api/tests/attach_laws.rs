//! The attach program's own fetch over the true road: its caller on the
//! console socket, the host's side of that socket, and the shim over a
//! component (`tests/probe`). The ports' fakes stand behind the component
//! alone, so each answer attach acts on is one the caller and the shim
//! made, in the words it meets on a host.

use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "probe/mod.rs"]
pub mod probe;

use attach::sniff::Sniffer;
use attach::take::{issue_entry, sniffed, Children, Failure, Handle, IssueRun, Net};
use attach::take::{Sniffed, Unzipped, Wants};
use probe::Lie;
use serde_json::{json, Value};
use tehas_adapter_api::serve::Served;
use tehas_adapter_api::sockets::Socket;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{Attachment, Relation, Site};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The most bytes of pictures an issue is given.
const MOST: usize = 10 * 1024 * 1024;

/// The program's net as it stands on a host, its child alone run in this
/// process: what the bytes of a file say needs no second program here.
struct Program(Children<'static>);

impl Net for Program {
    fn fetch(&self, link: &str, file: &str, most: i64) -> i32 {
        self.0.fetch(link, file, most)
    }
    fn sniff(&self, file: &str) -> Result<Sniffed, Failure> {
        let mut sniffer = Sniffer::default();
        sniffer.feed(&std::fs::read(file).expect("the file fetched stands"));
        let said = sniffer.finish();
        sniffed(
            &json!({"bytes": said.bytes, "sha256": said.sha256, "image": said.image,
                "zip": said.zip, "text": said.text})
            .to_string(),
        )
    }
    fn unpack(&self, _: &[String]) -> Result<Vec<Unzipped>, Failure> {
        unreachable!("no issue of these laws links an archive")
    }
    fn listed(&self, text: &str) -> Vec<String> {
        self.0.listed(text)
    }
    fn told(&self, held: &[Attachment]) {
        self.0.told(held)
    }
    fn open(&self, blues: Handle) {
        self.0.open(blues)
    }
    fn why(&self) -> String {
        self.0.why()
    }
    fn ask_said(&self) -> String {
        self.0.ask_said()
    }
}

/// A folder of one law, gone when the value drops.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let at = std::env::temp_dir().join(format!("attach-laws-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(at.join("home/libexec")).expect("a temporary folder");
        std::fs::write(at.join("home/libexec/tehas-adapter"), "").expect("the host's program");
        Folder(at)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn picture(len: usize) -> Vec<u8> {
    let mut bytes = PNG.to_vec();
    bytes.resize(len, 7);
    bytes
}

/// `attach issue` of issue 7, which holds `pictures` in this order: the
/// answer of the program, and the folder it made.
fn issue(at: &Path, pictures: &[(&str, Vec<u8>)]) -> (Result<(), String>, PathBuf) {
    let w = World::new().relation("alice", Relation::Member);
    let w = w.ticket(7, |t| {
        let t = t
            .title("The issue")
            .text("See the pictures")
            .author("alice");
        pictures
            .iter()
            .fold(t, |t, (name, b)| t.attachment(name, b))
    });
    let sockets = at.join("s");
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&sockets)
        .expect("the folder of the sockets");
    // The probe compiles once per process: here, not inside the connection's
    // make, where the first question waits only the quiet limit.
    let _ = probe::probe(probe::Kind::Forward);
    let served = Served::start_with(&sockets, move |_| {
        Arc::new(probe::adapter(FakeSite::new(&w), Lie::Unmeasured)) as Arc<dyn Site>
    })
    .expect("the sockets bind");
    let images = at.join("images");
    let given = sockets.display().to_string();
    let site = served.site(Socket::Console);
    let got = issue_entry(
        &IssueRun {
            issue: "7",
            dir: &images.to_string_lossy(),
            repo: "acme/widget",
            approved: "approved",
            record: "",
            wants: Wants::of("1", "0", "0"),
            data: "",
        },
        &Program(Children::new("attach-under-law")),
        None,
        &|name| match name {
            "TEHAS_TEST_FEATURES" => Some("adapter".to_string()),
            "TEHAS_ADAPTER_SOCK_DIR" => Some(given.clone()),
            _ => None,
        },
        Some(&at.join("home")),
        &move |_, _, _| Ok(Box::new(site.clone())),
    );
    (got, images)
}

/// An issue with a picture over the limit starts all the same, whichever
/// comes first: the picture under it is there, whole, the other is named
/// as left out with its reason, and no byte of it stays in the folder.
#[test]
fn a_picture_over_the_limit_is_left_out_and_the_issue_starts() {
    let small = picture(4096);
    let large = picture(MOST + 1);
    for (name, pictures) in [
        (
            "first",
            [("large.png", large.clone()), ("small.png", small.clone())],
        ),
        (
            "last",
            [("small.png", small.clone()), ("large.png", large.clone())],
        ),
    ] {
        let folder = Folder::new(name);
        let (got, images) = issue(&folder.0, &pictures);
        assert_eq!(got, Ok(()), "{name}: the issue starts");
        let text = std::fs::read_to_string(images.join("manifest.json")).expect("a manifest");
        let m: Value = serde_json::from_str(&text).expect("the manifest reads");
        assert_eq!(m["images"].as_array().map(Vec::len), Some(1), "{name}: {m}");
        assert_eq!(m["images"][0]["bytes"], 4096, "{name}: {m}");
        assert_eq!(
            m["leftOut"].as_array().map(Vec::len),
            Some(1),
            "{name}: {m}"
        );
        assert_eq!(
            m["leftOut"][0]["reason"], "Over the 10 MB limit of an issue.",
            "{name}: {m}"
        );
        assert_ne!(m["leftOut"][0]["link"], m["images"][0]["link"], "{name}");
        let mut there: Vec<String> = std::fs::read_dir(&images)
            .expect("the folder")
            .map(|e| e.expect("an entry").file_name().to_string_lossy().into())
            .collect();
        there.sort();
        assert_eq!(there, ["image-1.png", "manifest.json"], "{name}");
        assert_eq!(
            std::fs::read(images.join("image-1.png")).expect("the picture"),
            small,
            "{name}: the picture under the limit is whole"
        );
    }
}
