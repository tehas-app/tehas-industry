use concierge::draft::{LINK_BYTES, filed_body, head, link};

const REPO: &str = "acme/web";

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn link_is_encoded() {
    let title = "a & b #1 = ä?";
    let body = "line one\nline two + 100% é/";
    let url = link(REPO, title, body);
    let query = url
        .strip_prefix("https://github.com/acme/web/issues/new?")
        .unwrap();
    let (t, b) = query.split_once('&').unwrap();
    let t = t.strip_prefix("title=").unwrap();
    let b = b.strip_prefix("body=").unwrap();
    for part in [t, b] {
        assert!(
            part.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.~%".contains(&c)),
            "{part}"
        );
    }
    assert_eq!(decode(t), title);
    assert_eq!(decode(b), body);
}

#[test]
fn long_body_leaves_the_link() {
    let url = link(REPO, "a title", &"x".repeat(LINK_BYTES));
    assert!(url.contains("title=a%20title"), "{url}");
    assert!(!url.contains("body="), "{url}");
    assert!(url.len() <= LINK_BYTES);
}

#[test]
fn a_body_that_fits_stays_to_the_last_byte() {
    let base = link(REPO, "t", "").len();
    let fits = link(REPO, "t", &"x".repeat(LINK_BYTES - base));
    assert_eq!(fits.len(), LINK_BYTES);
    assert!(fits.contains("body=x"));
    let over = link(REPO, "t", &"x".repeat(LINK_BYTES - base + 1));
    assert!(!over.contains("body="));
}

#[test]
fn encoded_length_is_what_counts() {
    // Each of these is nine bytes once encoded, so the plain length fits and
    // the URL does not.
    let url = link(REPO, "t", &"\u{20AC}".repeat(LINK_BYTES / 4));
    assert!(!url.contains("body="));
}

#[test]
fn head_is_the_spec_s_two_lines() {
    assert_eq!(
        head(),
        "> Filed by the concierge for an anonymous visitor to the project's dashboard.\n> Nobody checked who wrote this. It is a request from outside, not approved work."
    );
}

#[test]
fn filed_body_is_head_blank_line_body() {
    assert_eq!(filed_body("the text"), format!("{}\n\nthe text", head()));
}

#[test]
fn the_sizes_are_the_plan_s() {
    assert_eq!(LINK_BYTES, 6000);
}
