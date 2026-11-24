//! The one runner of the JavaScript tests: a `*.test.html` page opened in a
//! headless Chrome or Chromium, from `cargo test`, so the gate runs it.
//!
//! The pages run their own checks against stand-in servers and end by setting
//! the document title to `PASS` or `FAIL` (the wizard's page adds its state
//! and reasons). The runner serves the workspace over HTTP on 127.0.0.1, so
//! the pages' relative links to other crates and to `vendor/` resolve, and
//! adds one small script to the head of each test page as it serves it. That script waits
//! for the verdict in the title and posts it, with the page's report, back to
//! the runner. A page that never gives one fails at the time limit, with the
//! errors it threw.
//!
//! The browser runs in real time, not in virtual time: the pages wait on
//! animation frames, which `--virtual-time-budget` does not run.
//!
//! The page runs in a frame of the size asked for, on a page of the runner's
//! own. Chrome's headless window is never narrower than 500px, and the
//! ticket page is checked at a phone's 390px; a frame of that width is the
//! page's viewport, with the same media queries and `innerWidth`.
//!
//! The browser is `INDUSTRY_TEST_BROWSER` (a path) when it is set, and then
//! it must run: a browser that is not there, will not start or ends before
//! the verdict fails the test. The verify workflow (verify.yml, on every pull
//! request and on main) always sets it to the browser it installs, as it
//! names its `tsc` in `INDUSTRY_TSC`, so there the pages run or the gate
//! fails. Otherwise it is the first of the usual names on `PATH`. With
//! neither, the pages are skipped, and said so on the test's stderr past
//! cargo's capture and in the GitHub Actions job summary: a machine without
//! a browser, such as a laptop, still runs the rest of the gate. The release
//! workflow (release.yml) runs the gate again and installs no browser, so
//! there the pages are skipped this way: the gate a release passes is not
//! whole until release.yml installs and names the same browser.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How long a page may take to give its verdict. The slowest page passes in
/// a few seconds; the rest is room for a loaded runner.
const LIMIT: Duration = Duration::from_secs(90);

/// The names a Chrome or Chromium goes by on `PATH`, the smallest first.
const NAMES: [&str; 6] = [
    "chrome-headless-shell",
    "headless_shell",
    "chromium",
    "chromium-browser",
    "google-chrome-stable",
    "google-chrome",
];

/// Where the reporter posts. Not a path of the workspace.
const REPORT: &str = "/__browser-test/report";
const ERROR: &str = "/__browser-test/error";
const FRAME: &str = "/__browser-test/frame";

/// Added after `<head>` of every `*.test.html` the runner serves: first, so
/// it holds the real `fetch` before a page puts its stand-in server there,
/// and hears the errors of every script after it.
const REPORTER: &str = r#"<script>
(() => {
  const realFetch = window.fetch.bind(window);
  const post = (path, body) => realFetch(path, { method: "POST", body });
  window.addEventListener("error", (e) => post("/__browser-test/error", String(e.message)));
  window.addEventListener("unhandledrejection", (e) => post("/__browser-test/error", String(e.reason)));
  const wait = () => {
    if (!/^(PASS|FAIL)/.test(document.title)) return setTimeout(wait, 50);
    const box = document.getElementById("report") || document.getElementById("result");
    post("/__browser-test/report", document.title + "\n" + (box ? box.textContent : ""));
  };
  wait();
})();
</script>
"#;

/// What a page said.
#[derive(Debug)]
pub struct Verdict {
    /// The document title: `PASS`, `FAIL` or the wizard's `PASS <state>`.
    pub title: String,
    /// The page's report: one line per check, or the wizard's reasons.
    pub report: String,
}

impl Verdict {
    pub fn passed(&self) -> bool {
        self.title.starts_with("PASS")
    }

    /// The report's failed checks (`FAIL  <name>: <why>`), repeated at the
    /// end of a failing page's panic: the gate keeps only the last lines of
    /// a test's output, and a long report would push them out.
    pub fn failed(&self) -> String {
        let failed: Vec<&str> = self
            .report
            .lines()
            .filter(|l| l.starts_with("FAIL"))
            .collect();
        if failed.is_empty() {
            return "no check said FAIL".to_owned();
        }
        format!("failed:\n{}", failed.join("\n"))
    }
}

/// The page at `page` (relative to the workspace root, with any query) in a
/// window `width` by `height`, run to its verdict.
///
/// Panics with the page's report when it fails, and when the browser cannot
/// start or the page gives no verdict in time. None when there is no browser
/// to run it in, which `skipped` has told.
pub fn run_page(page: &str, width: u32, height: u32) -> Option<Verdict> {
    let verdict = open_page(page, width, height)?;
    assert!(
        verdict.passed(),
        "{page} at {width}x{height}: {}\n{}\n{}",
        verdict.title,
        verdict.report,
        verdict.failed()
    );
    Some(verdict)
}

/// As `run_page`, but returns a failing verdict instead of panicking on it.
pub fn open_page(page: &str, width: u32, height: u32) -> Option<Verdict> {
    let Some(browser) = find_browser() else {
        skipped(page);
        return None;
    };
    let frame = framing(page, width, height);
    let server = Server::start(workspace_root(), frame);
    let url = format!("http://127.0.0.1:{}{FRAME}", server.port);
    let mut child = launch(&browser, &url, width.max(500), height);
    let started = Instant::now();
    let mut errors = Vec::new();
    let verdict = loop {
        let left = LIMIT.saturating_sub(started.elapsed());
        if left.is_zero() {
            break None;
        }
        if let Ok(Some(status)) = child.try_wait() {
            stop(&mut child);
            panic!(
                "{} ended ({status}) before {page} gave a verdict; errors: {errors:?}",
                browser.display()
            );
        }
        match server
            .posts
            .recv_timeout(left.min(Duration::from_millis(200)))
        {
            Ok(Post::Report(text)) => break Some(text),
            Ok(Post::Error(text)) => errors.push(text),
            Err(_) => {}
        }
    };
    stop(&mut child);
    let Some(text) = verdict else {
        panic!(
            "{page} gave no verdict in {}s; errors it threw: {errors:?}",
            LIMIT.as_secs()
        );
    };
    let (title, report) = text.split_once('\n').unwrap_or((&text, ""));
    Some(Verdict {
        title: title.to_string(),
        report: report.to_string(),
    })
}

/// Tells that `page` did not run. Straight to stderr, not through
/// `eprintln!`, which cargo's test harness keeps for failing tests only; and
/// to the job summary in GitHub Actions, which shows on a green run too.
fn skipped(page: &str) {
    let line = format!(
        "SKIPPED {page}: no headless browser, so this page did not run and the gate \
         is not whole. Install Chromium or Chrome (one of {} on PATH) or name one in \
         INDUSTRY_TEST_BROWSER.\n",
        NAMES.join(", ")
    );
    let _ = std::io::stderr().write_all(line.as_bytes());
    if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY").filter(|v| !v.is_empty()) {
        let _ = std::fs::OpenOptions::new()
            .append(true)
            .open(summary)
            .and_then(|mut f| f.write_all(line.as_bytes()));
    }
}

/// The runner's page: `page` in a frame `width` by `height` at the top left.
fn framing(page: &str, width: u32, height: u32) -> String {
    let src = page.replace('&', "&amp;").replace('"', "&quot;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{src}</title>\
         <style>html,body{{margin:0}}iframe{{display:block;border:0}}</style></head>\
         <body><iframe src=\"/{src}\" width=\"{width}\" height=\"{height}\"></iframe></body></html>"
    )
}

/// The workspace root: this crate is `crates/testing`.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("browser: the workspace root")
}

/// `INDUSTRY_TEST_BROWSER`, or the first of `NAMES` on `PATH`.
pub fn find_browser() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("INDUSTRY_TEST_BROWSER").filter(|v| !v.is_empty()) {
        // Named on purpose: a wrong name fails, it does not fall back.
        let path = PathBuf::from(named);
        assert!(
            path.is_file(),
            "INDUSTRY_TEST_BROWSER is {}, which is not a file",
            path.display()
        );
        return Some(path);
    }
    let path = std::env::var_os("PATH")?;
    NAMES.iter().find_map(|name| {
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
    })
}

fn launch(browser: &Path, url: &str, width: u32, height: u32) -> Child {
    Command::new(browser)
        .args([
            "--headless",
            // The pages are the workspace's own, served on 127.0.0.1; runners
            // and containers often cannot give Chrome its sandbox.
            "--no-sandbox",
            "--disable-gpu",
            "--disable-extensions",
            "--no-first-run",
            "--no-default-browser-check",
            "--mute-audio",
            &format!("--window-size={width},{height}"),
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own group, so stopping it stops the processes it starts.
        .process_group(0)
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start {}: {e}", browser.display()))
}

/// Ends the browser and every process of its group: TERM first, so it removes
/// its temporary profile, then KILL.
fn stop(child: &mut Child) {
    let group = format!("-{}", child.id());
    let _ = Command::new("kill")
        .args(["-TERM", "--", &group])
        .stderr(Stdio::null())
        .status();
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("kill")
        .args(["-KILL", "--", &group])
        .stderr(Stdio::null())
        .status();
    let _ = child.wait();
}

enum Post {
    Report(String),
    Error(String),
}

/// A static file server of `root` on 127.0.0.1, which also takes the
/// reporter's posts. It stops with the test process.
struct Server {
    port: u16,
    posts: Receiver<Post>,
}

impl Server {
    fn start(root: PathBuf, frame: String) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("browser: cannot bind 127.0.0.1:0");
        let port = listener.local_addr().unwrap().port();
        let (tx, posts) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let root = root.clone();
                let tx = tx.clone();
                let frame = frame.clone();
                std::thread::spawn(move || {
                    let _ = serve(stream, &root, &frame, &tx);
                });
            }
        });
        Server { port, posts }
    }
}

fn serve(stream: TcpStream, root: &Path, frame: &str, posts: &Sender<Post>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length.min(1 << 20)];
    reader.read_exact(&mut body)?;
    let path = target.split(['?', '#']).next().unwrap_or("");
    let mut out = stream;
    if method == "POST" && (path == REPORT || path == ERROR) {
        let text = String::from_utf8_lossy(&body).into_owned();
        let _ = posts.send(if path == REPORT {
            Post::Report(text)
        } else {
            Post::Error(text)
        });
        return respond(&mut out, "204 No Content", "text/plain", b"");
    }
    if method != "GET" {
        return respond(&mut out, "405 Method Not Allowed", "text/plain", b"");
    }
    if path == FRAME {
        return respond(
            &mut out,
            "200 OK",
            "text/html; charset=utf-8",
            frame.as_bytes(),
        );
    }
    let Some(file) = resolve(root, path) else {
        return respond(&mut out, "404 Not Found", "text/plain", b"");
    };
    let Ok(mut bytes) = std::fs::read(&file) else {
        return respond(&mut out, "404 Not Found", "text/plain", b"");
    };
    if path.ends_with(".test.html") {
        bytes = with_reporter(&bytes);
    }
    respond(&mut out, "200 OK", content_type(&file), &bytes)
}

/// `path` under `root`, or None when it leaves it.
fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = Path::new(path.trim_start_matches('/'));
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    Some(root.join(relative))
}

fn with_reporter(page: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(page);
    match text.find("<head>") {
        Some(at) => {
            let at = at + "<head>".len();
            format!("{}\n{REPORTER}{}", &text[..at], &text[at..]).into_bytes()
        }
        None => format!("{REPORTER}{text}").into_bytes(),
    }
}

fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn respond(out: &mut TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    out.write_all(body)?;
    out.flush()
}
