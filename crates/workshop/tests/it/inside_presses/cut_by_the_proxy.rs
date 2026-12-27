//! Caddy ends while a person's press is under way, as at each start again: it
//! takes nobody new and waits for what is open, and systemd ends it with that
//! after `TimeoutStopSec` (service-containers/src/names.rs). A real Caddy with
//! industry's own file stands before the workshop, and before the Interface's
//! program, and the scripts each of the two serves press through it. The page
//! says that it is not known whether the press was done, since both may be so.

use std::io::Read as _;
use std::process::{Child, Command, Stdio};

use interface_pages::assets::PLAIN;
use service_containers::names::{Split, caddyfile_split};
use settings::view::{Sites as Names, WorkshopNames};
use testing::TestDir;
use tokio::net::TcpListener;
use tokio::sync::watch;

use super::by_the_program::{By, Page};
use super::*;

/// What becomes of a press on its way behind Caddy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    /// It goes on, and its answer waits.
    Answer,
    /// It waits itself, and does not get there.
    Press,
}

/// The way from Caddy to `door`: a press is kept as `kept` says until it is let
/// go, and says so when it is there. Everything else passes.
struct Way {
    port: u16,
    came: watch::Receiver<bool>,
    let_go: watch::Sender<bool>,
}

impl Way {
    async fn to(door: std::net::SocketAddr, kept: Kept) -> Way {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (says, came) = watch::channel(false);
        let (let_go, gone) = watch::channel(false);
        let says = Arc::new(says);
        tokio::spawn(async move {
            while let Ok((caddy, _)) = listener.accept().await {
                tokio::spawn(pass(caddy, door, kept, Arc::clone(&says), gone.clone()));
            }
        });
        Way { port, came, let_go }
    }
}

async fn pass(
    mut caddy: TcpStream,
    door: std::net::SocketAddr,
    kept: Kept,
    says: Arc<watch::Sender<bool>>,
    mut gone: watch::Receiver<bool>,
) {
    let mut door = TcpStream::connect(door).await.unwrap();
    let (mut asks, mut told) = ([0; 65536], [0; 65536]);
    let mut pressed = false;
    loop {
        tokio::select! {
            n = caddy.read(&mut asks) => {
                let n = n.unwrap_or(0);
                if n == 0 {
                    return;
                }
                if asks.starts_with(b"POST ") {
                    pressed = true;
                    if kept == Kept::Press {
                        says.send_replace(true);
                        let _ = gone.wait_for(|gone| *gone).await;
                        return;
                    }
                }
                door.write_all(&asks[..n]).await.unwrap();
            }
            n = door.read(&mut told) => {
                let n = n.unwrap_or(0);
                if n == 0 {
                    return;
                }
                if pressed {
                    says.send_replace(true);
                    let _ = gone.wait_for(|gone| *gone).await;
                }
                if caddy.write_all(&told[..n]).await.is_err() {
                    return;
                }
            }
        }
    }
}

/// A real Caddy with industry's file, on loopback.
struct Caddy {
    child: Child,
    http: u16,
    dir: TestDir,
}

impl Drop for Caddy {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Caddy {
    /// The file as it is where `by` answers people, whose way is at `people`.
    async fn start(real: &testing::RealCaddy, by: By, people: u16) -> Caddy {
        let names = Names {
            chat: Some(WorkshopNames {
                port: 8490,
                factories: vec![FACTORY.to_owned()],
                host_sites: true,
            }),
            ..Names::default()
        };
        let split = Split {
            registered: &[],
            suffix: None,
        };
        let split = (by == By::Program).then_some(&split);
        let bridge = "192.0.2.1".parse().unwrap();
        let text = caddyfile_split("example.org", bridge, 24, &names, &[], split);
        let held = testing::Port::hold();
        let http = held.number();
        let mut text = text.replace(
            "    default_bind 192.0.2.1\n",
            &format!("    default_bind 127.0.0.1\n    http_port {http}\n"),
        );
        let mut sent = 0;
        for pad in ["        ", "    "] {
            let named = format!(
                "{pad}    dynamic a {{\n{pad}        name workshop.incus\n{pad}        port 8490\n\
                 {pad}        resolvers 192.0.2.1:53\n{pad}    }}\n"
            );
            // The name without the port, which is this test's alone.
            let here =
                format!("{pad}    to 127.0.0.1:{people}\n{pad}    header_up Host {{host}}\n");
            sent += text.matches(&named).count();
            text = text.replace(&named, &here);
        }
        assert!(
            sent >= 2 && text.contains("default_bind 127.0.0.1"),
            "{text}"
        );
        let dir = TestDir::new("cut-by-caddy");
        std::fs::write(dir.join("Caddyfile"), &text).unwrap();
        let word = "header_up x-industry-caller-word made-up\n";
        std::fs::write(dir.join("industry-workshop.word"), word).unwrap();
        let log = std::fs::File::create(dir.join("log")).unwrap();
        let child = real
            .command()
            .args(["run", "--adapter", "caddyfile", "--config"])
            .arg(dir.join("Caddyfile"))
            .env("HOME", dir.path())
            .env("XDG_DATA_HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path())
            .stderr(log)
            .spawn()
            .unwrap();
        let caddy = Caddy { child, http, dir };
        for _ in 0..200 {
            if TcpStream::connect(("127.0.0.1", http)).await.is_ok() {
                return caddy;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let log = std::fs::read_to_string(caddy.dir.join("log"));
        panic!("Caddy does not start: {log:?}");
    }

    /// What systemd sends first.
    fn told_to_end(&self) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill").args(["-TERM", &pid]).status();
        assert!(sent.expect("kill runs").success());
    }

    fn runs(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

/// A real Caddy and a Node, where there are both.
fn looked_for() -> Option<testing::RealCaddy> {
    testing::real_caddy(&["node"], "no press is cut")
}

/// The page that presses `p`, by the door's own scripts.
fn pressing(caddy: &Caddy, page: &Page, p: &Press) -> Child {
    let kind = match p.n {
        20 => "ticket",
        21 => "say",
        23 => "move",
        _ => "control",
    };
    let path = if p.n == 20 { &p.web.1 } else { p.path };
    let what = json!({
        "port": caddy.http,
        "landing": LANDING,
        "files": PLAIN.map(|(path, _)| path),
        "origin": format!("https://{}", p.web.0),
        "cookie": page.cookies[p.web.0],
        "viewer": p.window,
        "login": PERSON,
        "press": {"kind": kind, "factory": FACTORY, "path": path, "body": p.body},
    });
    let folder = caddy.dir.join("page");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("press.mjs"), format!("export default {what};")).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/it/inside_presses/cut_press.mjs");
    Command::new("node")
        .arg(script)
        .arg(folder)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

/// What the page came to say, and whether it took the press for done.
async fn said(mut node: Child) -> (bool, String) {
    for _ in 0..200 {
        if node.try_wait().unwrap().is_some() {
            let mut out = String::new();
            let mut pipe = node.stdout.take().unwrap();
            pipe.read_to_string(&mut out).unwrap();
            let v: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out:?}"));
            let said = v["said"].as_str().unwrap().to_owned();
            return (v["done"].as_bool().unwrap(), said);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = node.kill();
    let _ = node.wait();
    panic!("the page still waits");
}

/// The presses whose words the page's scripts give: on a ticket, a message, a
/// move in the queue and control.
fn of_a_page() -> impl Iterator<Item = Press> {
    presses().into_iter().filter(|p| ![18, 22].contains(&p.n))
}

/// At both doors a press that Caddy's end cuts is not known, whether it got there
/// or not, and is told neither as done nor as undone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_that_caddys_end_cuts_is_not_known() {
    let Some(real) = looked_for() else {
        return;
    };
    for by in [By::Workshop, By::Program] {
        for p in of_a_page() {
            for kept in [Kept::Answer, Kept::Press] {
                let what = format!("{by:?} {kept:?} {p:?}");
                let page = Page::by(by).await;
                let before = page.left();
                let mut way = Way::to(page.addr(), kept).await;
                let mut caddy = Caddy::start(&real, by, way.port).await;
                let node = pressing(&caddy, &page, &p);
                let there = way.came.wait_for(|came| *came);
                tokio::time::timeout(SOON, there)
                    .await
                    .expect(&what)
                    .unwrap();
                caddy.told_to_end();
                tokio::time::sleep(Duration::from_millis(500)).await;
                assert!(caddy.runs(), "{what}: Caddy does not wait for the press");
                caddy.child.kill().unwrap();
                let (done, said) = said(node).await;
                assert!(!done, "{what}: told as done");
                assert!(said.contains("not known whether"), "{what}: {said}");
                let undone = ["not sent.", "did not change.", "could not be taken."];
                assert!(!undone.iter().any(|no| said.contains(no)), "{what}: {said}");
                // Both are so: it was done, or it was not.
                assert_eq!(page.left() != before, kept == Kept::Answer, "{what}");
                page.stop().await;
            }
        }
    }
}

/// A press that ends within the time that Caddy has to end is answered, at both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_press_that_ends_before_caddy_is_answered() {
    let Some(real) = looked_for() else {
        return;
    };
    for by in [By::Workshop, By::Program] {
        for p in of_a_page() {
            let what = format!("{by:?} {p:?}");
            let page = Page::by(by).await;
            let mut way = Way::to(page.addr(), Kept::Answer).await;
            let caddy = Caddy::start(&real, by, way.port).await;
            let node = pressing(&caddy, &page, &p);
            let there = way.came.wait_for(|came| *came);
            tokio::time::timeout(SOON, there)
                .await
                .expect(&what)
                .unwrap();
            caddy.told_to_end();
            tokio::time::sleep(Duration::from_millis(300)).await;
            way.let_go.send_replace(true);
            assert_eq!(said(node).await, (true, String::new()), "{what}");
            page.stop().await;
        }
    }
}
