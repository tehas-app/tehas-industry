//! The fake GitHub's issues side: a person files, the fake numbers and keeps
//! the issue with a time as GitHub writes one, and lists it back by creator.

use std::io::{Read, Write};
use std::net::TcpStream;

use github_client::fake::{self, Script, USER_TOKEN};

/// One HTTP/1.1 request with the person's token; the whole answer as text.
fn ask(url: &str, method: &str, path: &str, body: &str) -> String {
    let addr = url.trim_start_matches("http://");
    let mut s = TcpStream::connect(addr).unwrap();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nUser-Agent: t\r\n\
         Authorization: Bearer {USER_TOKEN}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn a_filed_issue_is_numbered_and_listed_with_the_time_it_was_made() {
    let gh = fake::start(Script::default());
    let made = ask(
        &gh.url,
        "POST",
        "/repos/acme/acme-web/issues",
        r#"{"title":"t","body":"b"}"#,
    );
    assert!(made.starts_with("HTTP/1.1 201"), "{made}");
    assert!(made.contains(r#""number":42"#), "{made}");
    let listed = ask(
        &gh.url,
        "GET",
        &format!(
            "/repos/acme/acme-web/issues?creator={}&state=all",
            fake::LOGIN
        ),
        "",
    );
    assert!(listed.contains(r#""title":"t""#), "{listed}");
    let at = listed.split(r#""created_at":""#).nth(1).unwrap();
    let at = &at[..20];
    assert!(at.starts_with("20") && at.ends_with('Z'), "{at}");
    assert_eq!(&at[10..11], "T", "{at}");
    assert_eq!(gh.calls().len(), 2);
}
