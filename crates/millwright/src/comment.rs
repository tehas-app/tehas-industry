//! The comment millwright writes for a decision, and what it reads back from
//! its own earlier ones. The model's text goes in with what looks secret
//! hidden, every mention broken and every HTML comment shown: it was read
//! from logs, and the issue may be public. Its markers, the decision the dispatcher
//! reads and the script's question, go beside the text, for the adapter to
//! write ([`markers`]).

use queue::ticket::label::{ESCALATED, READY};

use crate::check::Decision;
use tehas_ports::Marker;

use crate::marker::{self, Action};

const NOTE_HEAD: &str = "**What a person needs to decide**";
const QUESTION_HEAD: &str = "**The question**";
const OPTIONS_HEAD: &str = "**The answers I see**";

/// Hide what looks secret ([`redact::mask`]), then break `@mentions` and
/// HTML comments, so the model's text leaks no token, pings nobody and
/// hides nothing. The mask goes first: a broken mention would cut the
/// address a password stands in.
pub fn defuse(text: &str) -> String {
    let text = redact::mask(text);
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

/// The comment for `d` on an issue of `repo`, read by `model`. A start is
/// the factory's `tehas start`, on the approval of `approved_by`: the
/// comment names the person whose act it carries out.
pub fn render(d: &Decision, repo: &str, model: &str, approved_by: &str) -> String {
    let mut out = vec![
        format!(
            "_Millwright, read by the model `{model}`. A model decided this from the earlier cycles of this issue and past tickets; a person can overrule it._"
        ),
        String::new(),
    ];
    out.push(
        match d.action {
            Action::Retry => "**Decision:** start this issue again as it is.",
            Action::Person => "**Decision:** leave this issue to a person.",
            Action::Ask => "**Decision:** ask a person before going on.",
        }
        .to_owned(),
    );
    out.push(String::new());
    out.push(defuse(&d.why));
    out.push(String::new());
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
            .map(|p| match &p.comment {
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
        Action::Retry => format!(
            "Millwright approves it from the host now, with `tehas start`, for `{}`'s approval; the dispatcher starts the cycle at a poll, under the holds every start passes.",
            defuse(approved_by).replace('`', "")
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

/// The markers of `d`'s comment: its decision, and the mark of the
/// script's question when it asked one. None when the issue's number or
/// the question's key is one no marker can hold: nothing is written then.
pub fn markers(d: &Decision) -> Option<Vec<Marker>> {
    let mut out = vec![marker::decision_marker(d.issue, d.action)?];
    if let Some(key) = d.asked {
        out.push(marker::asked_marker(key)?);
    }
    Some(out)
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
