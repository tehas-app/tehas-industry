//! Whose text makes a ticket an epic and names its parts: an account the
//! factory takes work from, one that may write to the repository, or an
//! App, which its owner installed there. The author and the last editor both
//! count. A person who puts the label `epic` on says so in their place, and
//! speaks for the list as it stood then.
//!
//! What cannot be told moves nothing: no label is written, and the
//! milestones pass changes nothing until it can, or until an account was
//! waited for in vain ([`Judged::silent`]).

use std::collections::{BTreeMap, BTreeSet};

use queue::login::same_login;
use queue::{Reads, Says};
use tehas_ports::{
    Account, AccountKind, At, Comment, Happened, Mark, MarkName, Marker, Standing, WorkItem,
};

use crate::holders::Judged;
use crate::open_work::{epic_read, has_sub_issues, number};

/// The markers [`Epics::settle`] puts on what it read: the text makes no
/// epic, or names no parts. They are written nowhere, and those that an
/// issue's text carries itself are taken off.
pub const NO_EPIC: &str = "industry:no-epic";
pub const NO_LIST: &str = "industry:no-list";
/// The one that holds the sentence of why, for the ticket's page.
const WHY: &str = "industry:no-epic-why";

fn put(on: &mut Vec<Marker>, name: &str, says: &str) {
    if let Ok(name) = MarkName::new(name) {
        let fields = vec![("says".to_owned(), says.to_owned())];
        let key = None;
        on.push(Marker::Project { name, key, fields });
    }
}

/// What the marker `wanted` among `markers` says, if it is there.
pub fn on<'a>(markers: &'a [Marker], wanted: &str) -> Option<&'a str> {
    markers.iter().find_map(|m| match m {
        Marker::Project { name, fields, .. } if name.as_str() == wanted => {
            Some(fields.first().map_or("", |f| f.1.as_str()))
        }
        _ => None,
    })
}

/// The sentence of why the text of `item` does not count, when it does not.
pub fn says(item: &WorkItem) -> Option<&str> {
    on(&item.ticket.markers, WHY)
}

/// Puts `sentence`, which a sync gave `item` ([`Epics::said`]), on it.
pub fn say(item: &mut WorkItem, sentence: Option<&String>) {
    let markers = &mut item.ticket.markers;
    for name in [NO_EPIC, NO_LIST, WHY] {
        markers.retain(|m| on(std::slice::from_ref(m), name).is_none());
    }
    if let Some(s) = sentence {
        put(markers, WHY, s);
    }
}

/// Whether a text counts, or none when it is not known, and why it does not.
pub type Right = (Option<bool>, String);

impl Judged {
    /// The right of what `a` wrote. Of an account that is gone nothing
    /// counts.
    pub fn wrote(&self, a: Option<&Account>, allowed: &BTreeSet<String>) -> Right {
        let Some(a) = a else {
            let gone = "an account that is gone may not write to the repository";
            return (Some(false), gone.to_owned());
        };
        let login = a.login.as_str();
        let counts = matches!(a.kind, AccountKind::Ours | AccountKind::Bot)
            || allowed.iter().any(|l| same_login(l, login));
        let key = login.to_ascii_lowercase();
        let may = self.standings.get(&key).map(|s| *s >= Standing::Write);
        if !counts && may.is_none() && self.silent.contains(&key) {
            let why =
                format!("the code host does not say whether {login} may write to the repository");
            return (Some(false), why);
        }
        let why = format!("{login} may not write to the repository");
        (counts.then_some(true).or(may), why)
    }

    /// The right of a text of `author`, edited last by `editor` when it was.
    fn text(
        &self,
        author: Option<&Account>,
        editor: Option<Option<&Account>>,
        allowed: &BTreeSet<String>,
    ) -> Right {
        let own = self.wrote(author, allowed);
        match editor.map(|e| self.wrote(e, allowed)) {
            Some(edit) if own.0 != Some(false) && edit.0 != Some(true) => edit,
            _ => own,
        }
    }
}

/// The ticket's text as its site keeps its edits: when the last was, and by
/// whom.
fn edit(item: &WorkItem) -> Option<(At, Option<&Account>)> {
    let same = item.ticket.digest.key.same_item()?;
    let text = item.blueprints.iter().find(|b| b.no == same)?;
    Some((text.edited?, text.editor.as_ref()))
}

/// Whether `item`, an open ticket, is an epic by its label or title alone,
/// whatever its text says of [`NO_EPIC`].
fn by_text(item: &WorkItem) -> bool {
    let labelled = item.ticket.digest.marks.contains(&Mark::Epic);
    !has_sub_issues(item) && (labelled || queue::to_label(&epic_read(item)))
}

fn names_parts(c: &Comment) -> bool {
    queue::marker(&c.markers, Reads::Any) != Says::None
}

/// The accounts whose right decides what `item` is.
pub fn accounts(item: &WorkItem) -> Vec<&Account> {
    if !by_text(item) {
        return Vec::new();
    }
    let notes = item.ticket_comments().items.iter();
    let notes = notes.filter(|c| names_parts(c));
    let notes = notes.flat_map(|c| [c.author.as_ref(), c.editor.as_ref()]);
    let own = item.ticket.digest.author.as_ref();
    let all = notes.chain([own, edit(item).and_then(|e| e.1)]);
    all.flatten().collect()
}

/// When a person other than the author put the label `epic` on that `item`
/// carries: a template or an App that labels says nothing of its own.
fn word(item: &WorkItem) -> Option<At> {
    let (on, off) = (Happened::Marked(Mark::Epic), Happened::Unmarked(Mark::Epic));
    let mut events = item.ticket.history.items.iter().rev();
    let last = events.find(|e| e.what == on || e.what == off)?;
    let by = last.by.as_ref().filter(|a| a.kind == AccountKind::Person)?;
    let own = item.ticket.digest.author.as_ref();
    let own = own.is_some_and(|a| same_login(a.login.as_str(), by.login.as_str()));
    let labelled = item.ticket.digest.marks.contains(&Mark::Epic);
    last.at.filter(|_| last.what == on && labelled && !own)
}

/// What a sync made of the epics whose text it settled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Epics {
    /// Those it could not tell of. While there is one, nothing moves.
    pub unknown: BTreeSet<u64>,
    /// Those it could not tell of that carry no label: no epic yet, so they
    /// keep nothing waiting.
    pub unlabelled: BTreeSet<u64>,
    /// Those with a text that does not count, each with the sentence that
    /// says so.
    pub said: BTreeMap<u64, String>,
    /// Those of them that carry the label: they stay where they are. What
    /// such a text names is placed as any ticket.
    pub left_out: BTreeSet<u64>,
}

impl Epics {
    /// Marks the texts of `item` that do not count, for every reader of its
    /// epic (`open_work::is_epic`, `open_work::parts`).
    pub fn settle(&mut self, item: &mut WorkItem, judged: &Judged, allowed: &BTreeSet<String>) {
        say(item, None);
        let Some(n) = number(item).filter(|_| by_text(item)) else {
            return;
        };
        let labelled = item.ticket.digest.marks.contains(&Mark::Epic);
        let (word, edit) = (word(item), edit(item));
        let author = item.ticket.digest.author.as_ref();
        let (counts, says) = match (word, edit) {
            (Some(at), Some((edited, by))) if edited >= at => judged.wrote(by, allowed),
            (Some(_), _) => (Some(true), String::new()),
            _ => judged.text(author, edit.map(|e| e.1), allowed),
        };
        let mut why = None;
        let no_epic = counts != Some(true) && word.is_none() && !(counts.is_none() && labelled);
        if counts == Some(false) {
            why = Some(format!(
                "(What the text of this ticket says of an epic does not count: {says}. A person who may can put the label `epic` on it, and takes it off first when it is on.)"
            ));
            put(&mut item.ticket.markers, NO_LIST, "");
        } else if counts.is_none() {
            let of = if no_epic {
                &mut self.unlabelled
            } else {
                &mut self.unknown
            };
            of.insert(n);
        }
        if no_epic {
            put(&mut item.ticket.markers, NO_EPIC, "");
            self.left_out.extend(labelled.then_some(n));
        } else {
            // The newest note that counts names the parts.
            let same = item.ticket.digest.key.same_item();
            let own = item.blueprints.iter_mut().find(|b| Some(b.no) == same);
            let notes = own.map_or(&mut item.notes, |b| &mut b.comments);
            for c in notes.items.iter_mut().rev().filter(|c| names_parts(c)) {
                let editor = c.edited.map(|_| c.editor.as_ref());
                let (counts, says) = judged.text(c.author.as_ref(), editor, allowed);
                if counts != Some(false) {
                    self.unknown.extend(counts.is_none().then_some(n));
                    break;
                }
                put(&mut c.markers, NO_LIST, "");
                why = why.or(Some(format!(
                    "(A comment that names this epic's tickets does not count: {says}.)"
                )));
            }
        }
        if let Some(why) = why {
            put(&mut item.ticket.markers, WHY, &why);
            self.said.insert(n, why);
        }
    }
}
