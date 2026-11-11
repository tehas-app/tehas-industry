//! A fake HTTP server on 127.0.0.1 for a test: every request is kept, and
//! each is answered by the test's own function. It speaks just enough
//! HTTP/1.1 for one request per connection, the way a client that keeps no
//! connection asks.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// One request as the server read it.
#[derive(Debug, Clone, Default)]
pub struct Asked {
    pub method: String,
    /// The path with its query, as sent.
    pub path: String,
    /// The headers, each name in lower case.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Asked {
    /// The value of the header `name` (lower case), if it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// `METHOD path`.
    pub fn line(&self) -> String {
        format!("{} {}", self.method, self.path)
    }
}

/// An answer: a status, extra headers and a body.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    /// `status` with `body`.
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Answer {
        Answer {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// The same with the header `name: value` too.
    pub fn with_header(mut self, name: &str, value: &str) -> Answer {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }
}

type Handler = dyn Fn(&Asked) -> Answer + Send + Sync;

/// The server. It stops listening when the value drops.
pub struct Server {
    /// `http://127.0.0.1:<port>`, with no trailing `/`.
    pub url: String,
    asked: Arc<Mutex<Vec<Asked>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Server {
    /// A server that answers each request with `answer` of it.
    pub fn start(answer: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("fake_http: cannot bind");
        let url = format!(
            "http://{}",
            listener.local_addr().expect("fake_http: no address")
        );
        let asked = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answer: Arc<Handler> = Arc::new(answer);
        {
            let asked = Arc::clone(&asked);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                for conn in listener.incoming() {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    let Ok(conn) = conn else { continue };
                    let asked = Arc::clone(&asked);
                    let answer = Arc::clone(&answer);
                    std::thread::spawn(move || serve(conn, &asked, &*answer));
                }
            });
        }
        Server { url, asked, stop }
    }

    /// Every request so far, oldest first.
    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().expect("fake_http: lock").clone()
    }

    /// `METHOD path` of every request so far, one per line.
    pub fn lines(&self) -> String {
        self.asked()
            .iter()
            .map(|a| format!("{}\n", a.line()))
            .collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        // Wakes the accepting thread so it sees the stop.
        if let Some(addr) = self.url.strip_prefix("http://") {
            let _ = TcpStream::connect(addr);
        }
    }
}

fn serve(conn: TcpStream, asked: &Mutex<Vec<Asked>>, answer: &Handler) {
    let Ok(read) = conn.try_clone() else { return };
    let mut r = BufReader::new(read);
    let mut line = String::new();
    if r.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let mut a = Asked {
        method: parts.next().unwrap_or_default().to_owned(),
        path: parts.next().unwrap_or_default().to_owned(),
        ..Asked::default()
    };
    let mut length = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((n, v)) = h.split_once(':') {
            let (n, v) = (n.trim().to_ascii_lowercase(), v.trim().to_owned());
            if n == "content-length" {
                length = v.parse().unwrap_or(0);
            }
            a.headers.push((n, v));
        }
    }
    let mut body = vec![0u8; length];
    if r.read_exact(&mut body).is_err() {
        return;
    }
    a.body = String::from_utf8_lossy(&body).into_owned();
    asked.lock().expect("fake_http: lock").push(a.clone());
    let out = answer(&a);
    let mut w = conn;
    let mut head = format!(
        "HTTP/1.1 {} Fake\r\ncontent-length: {}\r\nconnection: close\r\n",
        out.status,
        out.body.len()
    );
    for (n, v) in &out.headers {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = w.write_all(head.as_bytes());
    let _ = w.write_all(&out.body);
    let _ = w.flush();
}
