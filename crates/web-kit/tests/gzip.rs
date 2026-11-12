use std::io::Read as _;

use bytes::Bytes;
use flate2::read::GzDecoder;
use hyper::header::{self, HeaderMap, HeaderValue};
use web_kit::gzip::{Packed, accepts_gzip, gzip};

fn asking(accept: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_str(accept).unwrap(),
    );
    h
}

fn gunzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut out).unwrap();
    out
}

const SCRIPT: &[u8] = b"function el(tag) { return document.createElement(tag); }\n\
    function el(tag) { return document.createElement(tag); }\n\
    function el(tag) { return document.createElement(tag); }\n";

#[test]
fn gzip_gives_back_the_same_bytes() {
    let packed = gzip(SCRIPT).expect("a repeated script compresses");
    assert!(packed.len() < SCRIPT.len());
    assert_eq!(gunzip(&packed), SCRIPT);
}

#[test]
fn gzip_is_left_out_when_it_is_not_smaller() {
    assert_eq!(gzip(b"a"), None);
    assert_eq!(gzip(b""), None);
}

#[test]
fn accept_encoding_is_read_with_its_weights() {
    assert!(accepts_gzip(&asking("gzip")));
    assert!(accepts_gzip(&asking("gzip, deflate, br, zstd")));
    assert!(accepts_gzip(&asking("br;q=1.0, GZIP;q=0.5")));
    assert!(accepts_gzip(&asking("x-gzip")));
    assert!(accepts_gzip(&asking("*")));
    assert!(!accepts_gzip(&asking("br, zstd")));
    assert!(!accepts_gzip(&asking("gzip;q=0")));
    assert!(!accepts_gzip(&asking("gzip;q=0, *")));
    assert!(!accepts_gzip(&asking("*;q=0")));
    assert!(!accepts_gzip(&asking("gzip;q=nope")));
    assert!(!accepts_gzip(&asking("identity")));
    assert!(!accepts_gzip(&HeaderMap::new()));
}

#[test]
fn a_request_that_takes_gzip_gets_it_and_one_that_does_not_gets_the_file() {
    let packed = Packed::new();
    let plain = Bytes::from_static(SCRIPT);

    let body = packed.body("/kit.0a1b2c3d.js", &asking("gzip"), plain.clone());
    assert!(body.gzip);
    assert_eq!(gunzip(&body.bytes), SCRIPT);
    let mut h = HeaderMap::new();
    body.mark(&mut h);
    assert_eq!(h[header::CONTENT_ENCODING], "gzip");
    assert_eq!(h[header::VARY], "accept-encoding");

    let body = packed.body("/kit.0a1b2c3d.js", &asking("br"), plain.clone());
    assert!(!body.gzip);
    assert_eq!(body.bytes, plain);
    let mut h = HeaderMap::new();
    body.mark(&mut h);
    assert!(h.get(header::CONTENT_ENCODING).is_none());
    assert_eq!(h[header::VARY], "accept-encoding");
}

#[test]
fn a_file_is_compressed_once() {
    let packed = Packed::new();
    let first = packed.body("/a.js", &asking("gzip"), Bytes::from_static(SCRIPT));
    let again = packed.body("/a.js", &asking("gzip"), Bytes::from_static(SCRIPT));
    // The same allocation: the second answer is the stored one.
    assert_eq!(first.bytes.as_ptr(), again.bytes.as_ptr());
}

#[test]
fn a_file_too_small_to_compress_goes_out_as_it_is() {
    let packed = Packed::new();
    let body = packed.body("/a.css", &asking("gzip"), Bytes::from_static(b"a{}"));
    assert!(!body.gzip);
    assert_eq!(&body.bytes[..], b"a{}");
}
