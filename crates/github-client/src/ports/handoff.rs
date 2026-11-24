//! pi-rukas's handoff marker, the line a cycle's agent leaves in a
//! comment when it stops: a comment opening, `pi-rukas:handoff`, the
//! issue's number and the cap it stopped on. It is not one of tehas's
//! markers (`host/markers.tsv` has no row for it), so a comment holding it
//! reads through the ports as text, the line kept in its body. Its reading
//! is industry's own, and lives here in the adapter, beside every other
//! reading of GitHub's text (the lead's ruling on I4 slice 21), as the
//! millwright read it before.

/// What opens a comment on GitHub.
const COMMENT: &str = "<!--";
/// pi-rukas's word for its handoff.
const WORD: &str = "pi-rukas:handoff";

/// What a handoff marker says: the issue it is of, as written when it is a
/// number written plainly, and its cap, None for `none` or one not given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handoff {
    pub issue: Option<u64>,
    pub cap: Option<String>,
}

/// The first handoff marker in `body`, None when there is none. One whose
/// issue is not followed by ` cap=` names no issue and no cap.
pub fn handoff(body: &str) -> Option<Handoff> {
    let open = format!("{COMMENT} {WORD} issue=");
    let at = body.find(&open)?;
    let rest = &body[at + open.len()..];
    let Some((number, rest)) = rest.split_once(" cap=") else {
        return Some(Handoff {
            issue: None,
            cap: None,
        });
    };
    let issue = number
        .parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == number);
    let cap = rest
        .split_whitespace()
        .next()
        .filter(|c| *c != "none")
        .map(str::to_owned);
    Some(Handoff { issue, cap })
}

/// Whether `body` names pi-rukas's handoff anywhere, as a stopped cycle's
/// comment does.
pub fn names_handoff(body: &str) -> bool {
    body.contains(WORD)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(rest: &str) -> String {
        format!("{COMMENT} {WORD} issue={rest} -->\ntext")
    }

    #[test]
    fn a_handoff_names_its_issue_and_its_cap() {
        assert_eq!(
            handoff(&marked("5 cap=lens-fix")),
            Some(Handoff {
                issue: Some(5),
                cap: Some("lens-fix".to_owned())
            })
        );
        assert_eq!(handoff(&marked("5 cap=none")).unwrap().cap, None);
        assert_eq!(handoff(&marked("05 cap=x")).unwrap().issue, None);
        assert_eq!(handoff(&marked("+5 cap=x")).unwrap().issue, None);
        assert_eq!(
            handoff(&marked("5")),
            Some(Handoff {
                issue: None,
                cap: None
            })
        );
        assert_eq!(handoff("no marker here"), None);
        assert!(names_handoff(&marked("5 cap=x")));
        assert!(!names_handoff("cycle stopped"));
    }
}
