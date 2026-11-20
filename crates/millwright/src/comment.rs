//! The comment millwright writes for a decision, and what it reads back from
//! its own earlier ones. The model's text goes in with every mention broken
//! and every HTML comment shown, under a marker the dispatcher reads.

use queue::ticket::label::{ESCALATED, READY};

use crate::check::Decision;
use crate::facts::StartBy;
use crate::marker::{self, Action};

const CHANGE_HEAD: &str = "**What the next cycle does differently**";
const NOTE_HEAD: &str = "**What a person needs to decide**";
const QUESTION_HEAD: &str = "**The question**";
const OPTIONS_HEAD: &str = "**The answers I see**";

/// Break `@mentions` and HTML comments, so the model's text pings nobody
/// and hides nothing.
pub fn defuse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '@' && chars.peek().is_some_and(|n| n.is_ascii_alphanumeric()) {
            out.push('\u{200b}');
        }
    }
    out.replace("<!--", "&lt;!--")
}

fn quoted(text: &str) -> String {
    defuse(text)
        .lines()
        .map(|l| format!("> {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The comment for `d` on an issue of `repo`, read by `model`, for a
/// factory that starts on millwright's `tehas:ready`.
pub fn render(d: &Decision, repo: &str, model: &str) -> String {
    render_by(d, repo, model, StartBy::Label)
}

/// The comment for `d`, saying how the start is asked for: `by`.
pub fn render_by(d: &Decision, repo: &str, model: &str, by: StartBy) -> String {
    let mut out = vec![
        marker::line(d.issue, d.action),
        format!(
            "_Millwright, read by the model `{model}`. A model decided this from the earlier cycles of this issue and past tickets; a person can overrule it._"
        ),
        String::new(),
    ];
    out.push(
        match d.action {
            Action::Retry => "**Decision:** start this issue again as it is.",
            Action::Change => "**Decision:** start this issue again, and work differently.",
            Action::Person => "**Decision:** leave this issue to a person.",
            Action::Ask => "**Decision:** ask a person before going on.",
        }
        .to_owned(),
    );
    out.push(String::new());
    out.push(defuse(&d.why));
    out.push(String::new());
    if let Some(change) = d.change.as_deref().filter(|_| d.action == Action::Change) {
        out.extend([
            CHANGE_HEAD.to_owned(),
            String::new(),
            quoted(change),
            String::new(),
        ]);
    }
    if let Some(note) = d.note.as_deref().filter(|_| d.action == Action::Person) {
        out.extend([
            NOTE_HEAD.to_owned(),
            String::new(),
            defuse(note),
            String::new(),
        ]);
    }
    if d.action == Action::Ask {
        out.extend([
            QUESTION_HEAD.to_owned(),
            String::new(),
            quoted(&d.question),
            String::new(),
        ]);
        out.extend([OPTIONS_HEAD.to_owned(), String::new()]);
        out.extend(
            d.options
                .iter()
                .map(|o| format!("- {}", defuse(o).replace('\n', " "))),
        );
        out.push(String::new());
    }
    if !d.precedent.is_empty() {
        let refs: Vec<String> = d
            .precedent
            .iter()
            .map(|p| match p.comment {
                None => format!("#{}", p.issue),
                Some(c) => format!(
                    "https://github.com/{repo}/issues/{}#issuecomment-{c}",
                    p.issue
                ),
            })
            .collect();
        out.push(format!("**Precedent:** {}", refs.join(", ")));
        out.push(String::new());
    }
    out.push(match d.action {
        Action::Retry | Action::Change if by == StartBy::Host => "Millwright approves it from the host now, with `tehas start`; the dispatcher starts the cycle at a poll, under the holds every start passes.".to_owned(),
        Action::Retry | Action::Change => format!(
            "Millwright applies `{READY}` now; the dispatcher starts the cycle within the millwright's grant."
        ),
        Action::Person => format!(
            "To hand it back to millwright, take `{ESCALATED}` off. To start a cycle, apply `{READY}`."
        ),
        Action::Ask => format!(
            "Reply in a comment: an answer from an account in the factory's allowed labellers with write access to this repository, other than the factory's bot, hands it back. Millwright carries the answer into its next decision, and takes `{ESCALATED}` off when it starts the issue again. Or edit the body and apply `{READY}` yourself."
        ),
    });
    out.join("\n")
}

/// The quoted block under `head` in one of millwright's comments.
fn block(body: &str, head: &str) -> Option<String> {
    let mut lines = body.lines().skip_while(|l| l.trim_end() != head).skip(1);
    let mut got = Vec::new();
    for l in lines.by_ref() {
        if let Some(rest) = l.strip_prefix("> ") {
            got.push(rest);
        } else if l == ">" {
            got.push("");
        } else if !got.is_empty() {
            break;
        }
    }
    (!got.is_empty()).then(|| got.join("\n"))
}

/// The change an earlier comment of millwright's asked for.
pub fn change_of(body: &str) -> Option<String> {
    block(body, CHANGE_HEAD)
}

/// The question an earlier comment of millwright's asked.
pub fn question_of(body: &str) -> Option<String> {
    block(body, QUESTION_HEAD)
}

/// Text compared for sameness: lower case, words only.
pub fn norm(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
