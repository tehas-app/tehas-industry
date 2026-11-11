//! What the concierge gave out before the wizard took filing over: the head
//! of a filed issue and a link to GitHub's form. The text itself is made
//! neutral by `ticket_text`.

/// The longest link to GitHub's form that is given out.
pub const LINK_BYTES: usize = 6000;

const HEAD: &str = "> Filed by the concierge for an anonymous visitor to the project's dashboard.
> Nobody checked who wrote this. It is a request from outside, not approved work.";

/// The two lines the server puts on top of a filed issue.
pub fn head() -> &'static str {
    HEAD
}

/// What is filed: the head, a blank line and the body.
pub fn filed_body(body: &str) -> String {
    format!("{HEAD}\n\n{body}")
}

/// `text` as one part of a URL's query.
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// GitHub's own form with the text filled in, without the head. A URL past
/// `LINK_BYTES` leaves the body out, and the card says to paste it.
pub fn link(repo: &str, title: &str, body: &str) -> String {
    let short = format!(
        "https://github.com/{repo}/issues/new?title={}",
        encoded(title)
    );
    let long = format!("{short}&body={}", encoded(body));
    if long.len() > LINK_BYTES { short } else { long }
}
