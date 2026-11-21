//! A factory's planning question, as tehas writes and reads it, and the
//! tick an answer press saves in it (spec `docs/specs/2026-11-05-ticket-state.md`,
//! "Answering a question").
//!
//! tehas posts the question as a comment of tick boxes with a marker line,
//! `<!-- tehas:question kind=plan issue=<n> turn=<t> -->`, the last box
//! always "End this planning session" (tehas `console/core/src/question.rs`).
//! It takes an answer from the comment's last editor when that account may
//! authorise work and exactly one box is ticked; a comment is a reply, which
//! runs a new turn (tehas `console/dispatch/src/questions.rs`). So an answer
//! is a tick, saved as the person, and never a comment.
//!
//! Pure (AGENTS.md rule 4): the caller reads the comment and saves the body
//! these give, with the person's own token.

/// The label of the last box of every planning question.
pub const END: &str = "End this planning session";

/// Why a box cannot be ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No box's label is the choice.
    NotAChoice,
    /// A box is ticked already, by an account whose tick counts, or the
    /// comment has no boxes left.
    Answered,
}

/// The turn of the planning question of issue `n` that `body` carries, by
/// its marker line: None when it carries none. tehas matches the marker
/// anywhere in the body, and reports the marker's issue for the caller to
/// compare; a marker of another issue or of a park is no question here.
pub fn plan_turn(body: &str, n: u64) -> Option<u64> {
    let head = format!("<!-- tehas:question kind=plan issue={n} turn=");
    body.match_indices(&head).find_map(|(at, _)| {
        let rest = &body[at + head.len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let turn = rest[..digits].parse().ok()?;
        rest[digits..].starts_with(" -->").then_some(turn)
    })
}

/// One tick box of a question: its line among the body's `\n` lines,
/// whether it is ticked, and its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tickbox<'a> {
    pub line: usize,
    pub ticked: bool,
    pub label: &'a str,
}

/// The boxes of a question body, as tehas reads them: a line that starts
/// `- [ ] `, `- [x] ` or `- [X] ` is a box, and its label is the rest of the
/// line. tehas splits on `\n` alone, so a body saved with `\r\n` keeps the
/// `\r` on the line; it is no part of the label here.
pub fn boxes(body: &str) -> Vec<Tickbox<'_>> {
    body.split('\n')
        .enumerate()
        .filter_map(|(line, l)| {
            if !l.starts_with("- [") {
                return None;
            }
            let ticked = match l.get(3..6)? {
                " ] " => false,
                "x] " | "X] " => true,
                _ => return None,
            };
            let label = &l[6..];
            let label = label.strip_suffix('\r').unwrap_or(label);
            Some(Tickbox {
                line,
                ticked,
                label,
            })
        })
        .collect()
}

/// `body` with the box labelled exactly `choice` ticked and every other box
/// empty, nothing else of it changed: tehas counts an answer only when one
/// box is ticked. `answered` says whether a box ticked now counts as an
/// answer, which the caller tells from who saved the comment last: a tick of
/// an account tehas would not take is no answer, and is taken off.
pub fn tick(body: &str, choice: &str, answered: bool) -> Result<String, Refused> {
    let all = boxes(body);
    if all.is_empty() {
        return Err(Refused::Answered);
    }
    if answered && all.iter().any(|b| b.ticked) {
        return Err(Refused::Answered);
    }
    let Some(chosen) = all.iter().find(|b| b.label == choice).map(|b| b.line) else {
        return Err(Refused::NotAChoice);
    };
    let lines: Vec<String> = body
        .split('\n')
        .enumerate()
        .map(|(i, l)| match all.iter().find(|b| b.line == i) {
            Some(_) => {
                let mark = if i == chosen { "x" } else { " " };
                format!("{}{mark}{}", &l[..3], &l[4..])
            }
            None => l.to_owned(),
        })
        .collect();
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A question as tehas renders it for turn 2 of issue 7.
    const BODY: &str = "Adopt?\n\n- [ ] Adopt all\n  Apply all five\n- [ ] Update this issue\n- [ ] End this planning session\n\nTick one box, or reply in a comment. Only an answer from an account that may authorise work counts.\n\n<!-- tehas:question kind=plan issue=7 turn=2 -->";

    #[test]
    fn the_marker_names_the_turn_of_its_own_issue_only() {
        assert_eq!(plan_turn(BODY, 7), Some(2));
        assert_eq!(plan_turn(BODY, 71), None);
        assert_eq!(
            plan_turn("<!-- tehas:question kind=park issue=7 turn=2 -->", 7),
            None
        );
        assert_eq!(
            plan_turn("<!-- tehas:question kind=plan issue=7 turn=x -->", 7),
            None
        );
        assert_eq!(plan_turn("text", 7), None);
    }

    #[test]
    fn only_an_exact_label_is_ticked() {
        let got = tick(BODY, "Update this issue", false).unwrap();
        assert_eq!(
            got,
            BODY.replace("- [ ] Update this issue", "- [x] Update this issue")
        );
        for near in [
            "update this issue",
            "Update this issue ",
            "Update",
            "Apply all five",
        ] {
            assert_eq!(tick(BODY, near, false), Err(Refused::NotAChoice), "{near}");
        }
    }

    #[test]
    fn the_last_box_ends_the_session() {
        let got = tick(BODY, END, false).unwrap();
        let b = boxes(&got);
        assert_eq!(b.last().unwrap().label, END);
        assert!(b.last().unwrap().ticked);
        assert_eq!(b.iter().filter(|b| b.ticked).count(), 1);
    }

    #[test]
    fn a_question_answered_already_is_not_ticked_again() {
        let answered = BODY.replace("- [ ] Adopt all", "- [x] Adopt all");
        assert_eq!(tick(&answered, END, true), Err(Refused::Answered));
        assert_eq!(tick("no boxes here", END, false), Err(Refused::Answered));
    }

    #[test]
    fn a_tick_that_does_not_count_is_taken_off() {
        // A stranger ticked two boxes: the person's is then the only one.
        let stray = BODY
            .replace("- [ ] Adopt all", "- [x] Adopt all")
            .replace("- [ ] Update this issue", "- [X] Update this issue");
        let got = tick(&stray, END, false).unwrap();
        assert_eq!(
            got,
            BODY.replace(&format!("- [ ] {END}"), &format!("- [x] {END}"))
        );
    }

    #[test]
    fn a_label_with_markdown_in_it_matches_as_written() {
        let body = "- [ ] Use `serde` and **keep** [the docs](https://example.org)\n- [ ] End this planning session\n<!-- tehas:question kind=plan issue=7 turn=1 -->";
        let label = "Use `serde` and **keep** [the docs](https://example.org)";
        let got = tick(body, label, false).unwrap();
        assert!(
            got.starts_with(&format!("- [x] {label}\n- [ ] {END}")),
            "{got}"
        );
        assert_eq!(
            tick(body, "Use serde and keep the docs", false),
            Err(Refused::NotAChoice)
        );
    }

    #[test]
    fn a_crlf_body_keeps_its_line_ends() {
        let body = BODY.replace('\n', "\r\n");
        assert_eq!(boxes(&body)[2].label, END);
        let got = tick(&body, END, false).unwrap();
        assert_eq!(
            got,
            body.replace(&format!("- [ ] {END}\r"), &format!("- [x] {END}\r"))
        );
    }

    #[test]
    fn lines_tehas_does_not_read_as_boxes_are_left_alone() {
        let body =
            "* [ ] star\n  - [ ] indented\n- [HIGH] finding\n- [ ] End this planning session";
        let b = boxes(body);
        assert_eq!(b.len(), 1);
        assert_eq!(tick(body, "star", false), Err(Refused::NotAChoice));
        assert_eq!(
            tick(body, END, false).unwrap(),
            "* [ ] star\n  - [ ] indented\n- [HIGH] finding\n- [x] End this planning session"
        );
    }
}
