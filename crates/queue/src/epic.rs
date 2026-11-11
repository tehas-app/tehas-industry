//! Epics are industry's. An epic is an open issue with sub-issues or the
//! label `epic`, and only its parts start (`pick`). Industry also writes the
//! label: an open issue whose title starts with an epic marker gets it,
//! once. A removal by anyone is final, since industry never takes the label
//! off.

/// Whether `title` starts with an epic marker: `epic` after an optional `[`
/// or `(`, followed by `:`, `)`, `]` or a space, in any case. `Epic: search`,
/// `[EPIC] search` and `(epic) search` are marked; `Epics: search` and
/// `Epicurean menu` are not. The factory's poll used the same rule, so a
/// title it labelled reads as an epic here too.
pub fn titled(title: &str) -> bool {
    let rest = title
        .strip_prefix(['[', '('])
        .unwrap_or(title)
        .as_bytes();
    let Some((word, after)) = rest.split_at_checked(4) else {
        return false;
    };
    word.eq_ignore_ascii_case(b"epic")
        && after
            .first()
            .is_some_and(|&b| matches!(b, b':' | b')' | b']') || b.is_ascii_whitespace())
}

/// What an issue's read says of its `epic` label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Read<'a> {
    pub title: &'a str,
    /// The issue carries `epic` now.
    pub labelled: bool,
    /// How many label events of `epic` its timeline holds, added or removed.
    pub events: usize,
    /// The timeline is whole: it was read, and the read was not cut at its
    /// limit. When it may be cut, an old removal could be missing from it.
    pub whole: bool,
}

/// Whether industry puts `epic` on the issue `read` describes: its title is
/// marked, it does not carry the label, and its timeline is whole and has
/// never seen the label. Any event of the label means a person took it off,
/// which is final, or the label is on and the read lags. Either way it is
/// not this pass's to write. A timeline that may be cut writes nothing:
/// a missing label is better than one written over a person's removal.
pub fn to_label(read: &Read<'_>) -> bool {
    titled(read.title) && !read.labelled && read.events == 0 && read.whole
}
