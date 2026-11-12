//! Scripts and styles sent compressed. A file named by the hash of its bytes
//! never changes, so it is compressed once, at the best level, the first time
//! a browser asks for it, and the same bytes go out to every browser after.
//! A proxy in front that compresses on the fly sees the `Content-Encoding`
//! and passes the reply through as it is.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::Mutex;

use bytes::Bytes;
use flate2::Compression;
use flate2::write::GzEncoder;
use hyper::header::{self, HeaderMap, HeaderValue};

/// `bytes` as gzip at the best level, or `None` when that is not smaller.
pub fn gzip(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = GzEncoder::new(Vec::new(), Compression::best());
    out.write_all(bytes).ok()?;
    let out = out.finish().ok()?;
    (out.len() < bytes.len()).then_some(out)
}

/// The request's `Accept-Encoding` takes gzip: it names `gzip`, `x-gzip` or
/// `*` with a weight above zero, and does not refuse `gzip` with `q=0`.
pub fn accepts_gzip(request: &HeaderMap) -> bool {
    let mut named = None;
    let mut any = false;
    for value in request.get_all(header::ACCEPT_ENCODING) {
        let Ok(value) = value.to_str() else { continue };
        for item in value.to_ascii_lowercase().split(',') {
            let mut parts = item.split(';');
            let coding = parts.next().unwrap_or("").trim();
            // A weight that does not parse counts as a refusal.
            let weight = parts
                .find_map(|p| p.trim().strip_prefix("q="))
                .map_or(1.0, |q| q.trim().parse::<f32>().unwrap_or(0.0));
            match coding {
                "gzip" | "x-gzip" => named = Some(named.unwrap_or(false) || weight > 0.0),
                "*" => any = weight > 0.0,
                _ => {}
            }
        }
    }
    named.unwrap_or(any)
}

/// The gzip form of each file a server sends compressed, by its path, made
/// on first use. Only hashed paths come here, a fixed list in the binary, so
/// the map stays as small as that list.
#[derive(Debug, Default)]
pub struct Packed(Mutex<BTreeMap<String, Option<Bytes>>>);

/// What to send for a file: its body, compressed or not.
#[derive(Clone, Debug)]
pub struct Body {
    pub bytes: Bytes,
    pub gzip: bool,
}

impl Packed {
    pub const fn new() -> Packed {
        Packed(Mutex::new(BTreeMap::new()))
    }

    /// The body for `path`, whose bytes are always `plain`: gzip when the
    /// request takes it and that is smaller, else `plain`.
    pub fn body(&self, path: &str, request: &HeaderMap, plain: Bytes) -> Body {
        if !accepts_gzip(request) {
            return Body {
                bytes: plain,
                gzip: false,
            };
        }
        let packed = {
            let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(path.to_owned())
                .or_insert_with(|| gzip(&plain).map(Bytes::from))
                .clone()
        };
        match packed {
            Some(bytes) => Body { bytes, gzip: true },
            None => Body {
                bytes: plain,
                gzip: false,
            },
        }
    }
}

impl Body {
    /// The headers that go with this body: `Content-Encoding` when it is
    /// gzip, and `Vary` always, so a cache keeps the two forms apart.
    pub fn mark(&self, headers: &mut HeaderMap) {
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        if self.gzip {
            headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        }
    }
}
