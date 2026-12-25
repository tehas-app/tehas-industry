//! What the chat's verbs give the person when a text of theirs is refused on
//! a public repository: the workshop also holds a private one, so the
//! gateway lets no text of the chat out there. The verb prints the sentence
//! and the text on standard output and exits [`NOT_POSTED`].

use std::io::Write;

use tehas_ports::{Facts, Got, Outcome};

/// The exit of a text handed to the person: no second try can send it.
pub const NOT_POSTED: u8 = 76;

/// Why, up to what the chat does not do there.
const WHY: &str =
    "This repository is public, and this workshop also holds private ones, so the chat";

/// Whether a write refused as `Forbidden` was refused for being text on a
/// public repository, by the `facts` read after it. The refusal says no
/// kind, so the others are ruled out: an App that may not write gives no
/// facts either, and one that is private or archived has another reason. A
/// refusal of the code host's own for this one write is not told apart: the
/// adapter host gives the verbs no word of which it was.
pub(crate) fn shut(facts: &Got<Facts>) -> bool {
    matches!(facts, Ok(f) if f.public && !f.archived)
}

/// What the line of a failed write adds: a refused one wrote nothing.
pub(crate) fn nothing(o: &Outcome) -> &'static str {
    match o {
        Outcome::Forbidden => "; nothing was written",
        _ => "",
    }
}

/// The words for a comment on item `no` of `repo`.
pub(crate) fn comment(repo: &str, no: u64, text: &str) -> String {
    format!(
        "{WHY} posts nothing there. Here is the text, to post yourself.\n\nPost it as a comment on {repo}#{no}. Where the factory's planner waits for an answer there, your own comment answers it, and so does your press on the ticket's page in the workshop.\n\n{text}"
    )
}

/// The words for a new issue of `repo`, with the labels it was to have. One
/// about security is no public issue to open.
pub(crate) fn issue(
    repo: &str,
    title: &str,
    labels: &[String],
    text: &str,
    security: bool,
) -> String {
    if security {
        return format!(
            "{WHY} posts nothing there. This is a security matter, so do not open a public issue for it. If {repo} has \"Report a vulnerability\" on its Security page, report it there. If it does not, you decide who is told. Here is the text.\n\nIts title: {title}\n\n{text}"
        );
    }
    let labels = match labels {
        [] => String::new(),
        some => format!("\nIts labels: {}", some.join(", ")),
    };
    format!(
        "{WHY} posts nothing there. Here is the text, to post yourself.\n\nOpen a new issue in {repo} with it. Its title: {title}{labels}\n\n{text}"
    )
}

/// The words for a new text of item `no` of `repo`, and a new title where
/// there is one.
pub(crate) fn edit(repo: &str, no: u64, title: Option<&str>, text: &str) -> String {
    let title = title.map_or(String::new(), |t| format!(" Its new title: {t}"));
    format!(
        "{WHY} changes nothing there. Here is the text, to put in yourself.\n\nIt takes the place of the whole text of {repo}#{no}.{title}\n\n{text}"
    )
}

/// The words for the close of item `no` of `repo`.
pub(crate) fn close(repo: &str, no: u64, dropped: bool) -> String {
    let how = if dropped { "not planned" } else { "completed" };
    format!("{WHY} closes nothing there. Close {repo}#{no} yourself, as {how}.")
}

/// Prints `words` for the person and says on `err` that nothing was sent to
/// `repo`; the exit code.
pub(crate) fn hand(
    words: &str,
    repo: &str,
    out: &mut (impl Write + ?Sized),
    err: &mut (impl Write + ?Sized),
) -> u8 {
    let _ = writeln!(out, "{}", words.trim_end_matches('\n'));
    let _ = writeln!(
        err,
        "millwright: {repo}: not sent, and not to be tried again: give the person what is printed, whole"
    );
    NOT_POSTED
}
