//! The adapter's words: the label each of tehas's marks is on GitHub, and
//! how each of tehas's markers is written. Both come from tehas's vendored
//! tables, compiled in: the labels from `host/labels.tsv`'s first column
//! (the label), second (its colour), third (its text) and fourth (the
//! port's word for it), the markers from `host/markers.tsv`. No word is written here, so a label or a marker
//! tehas adds, renames or drops reaches the adapter with the next pull.
//!
//! Each port word and marker kind is read by tehas-ports' own Deserialize,
//! so this module holds no copy of the ports' names. A row that does not
//! read is left out, and the tests hold both files to none left out: a mark
//! with no row names `""`, which is never written.

use std::sync::OnceLock;

use serde_json::json;
// Named apart: a retired name of industry's own (see `retired.names`)
// is spelled by the full path of tehas's millwright word for a change.
use tehas_ports::MillwrightAction as Wright;
use tehas_ports::{
    Act, Choice, FinishResult, Mark, Marker, MarkerKind, QuestionKind, Ref, State, TicketKey,
};

/// tehas's labels: name, colour, text and the port's word, a tab between.
const LABELS: &str = include_str!("../../../../vendor/tehas/host/labels.tsv");

/// tehas's markers: kind, open text, close text and fields, a tab between.
const MARKERS: &str = include_str!("../../../../vendor/tehas/host/markers.tsv");

/// How an HTML comment opens, before a marker's word.
const COMMENT: &str = "<!-- ";

/// One row of the markers' table, as the adapter writes and finds it. Its
/// fields are left to the marker's reader, which takes them through
/// `Marker`'s Deserialize.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MarkerRow {
    pub(crate) kind: MarkerKind,
    /// The word after the comment's opening, such as the question's.
    pub(crate) word: &'static str,
    /// The open line, `{name}` standing for each field's value.
    pub(crate) open: &'static str,
    /// The close line of a block, None for a one-line marker.
    pub(crate) close: Option<&'static str>,
}

/// One row of the labels' table: the label, its colour and its text, and
/// the mark it is.
struct LabelRow {
    name: &'static str,
    colour: &'static str,
    about: &'static str,
    mark: Mark,
}

struct Words {
    labels: Vec<LabelRow>,
    markers: Vec<MarkerRow>,
}

fn words() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(|| Words {
        labels: rows(LABELS).filter_map(label_row).collect(),
        markers: rows(MARKERS).filter_map(marker_row).collect(),
    })
}

/// A table's rows: its lines but the empty ones and the `#` comments.
fn rows(table: &'static str) -> impl Iterator<Item = &'static str> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
}

fn label_row(line: &'static str) -> Option<LabelRow> {
    let cols: Vec<&str> = line.split('\t').collect();
    let [name, colour, about, word] = cols[..] else {
        return None;
    };
    let mark = port_word(word)?;
    (!name.is_empty()).then_some(LabelRow {
        name,
        colour,
        about,
        mark,
    })
}

/// A mark from the port's word in the labels' table, `Act::Approve` or
/// `Mark::Epic`, read by `Mark`'s Deserialize. A word this copy of the
/// ports does not know is no word.
fn port_word(word: &str) -> Option<Mark> {
    let (group, name) = word.split_once("::")?;
    let shape = match group {
        "Mark" => json!({ "type": name }),
        _ => json!({ "type": group, "value": name }),
    };
    let mark: Mark = serde_json::from_value(shape).ok()?;
    let unknown = matches!(
        mark,
        Mark::Unknown
            | Mark::Project(_)
            | Mark::Act(Act::Unknown)
            | Mark::State(State::Unknown)
            | Mark::Choice(Choice::Unknown)
    );
    (!unknown).then_some(mark)
}

fn marker_row(line: &'static str) -> Option<MarkerRow> {
    let cols: Vec<&str> = line.split('\t').collect();
    let [kind, open, close, _fields] = cols[..] else {
        return None;
    };
    let kind: MarkerKind = serde_json::from_value(json!({ "type": kind })).ok()?;
    if matches!(kind, MarkerKind::Unknown | MarkerKind::Project(_)) {
        return None;
    }
    let word = open.strip_prefix(COMMENT)?.split(' ').next()?;
    (!word.is_empty()).then_some(MarkerRow {
        kind,
        word,
        open,
        close: Some(close).filter(|c| !c.is_empty()),
    })
}

/// `Site::mark_name`: a mark as GitHub spells it, its label. A project's
/// own mark is its name; `""` for a mark no label is, which is never
/// written.
pub(crate) fn mark_name(mark: &Mark) -> String {
    match mark {
        Mark::Project(name) => name.as_str().to_owned(),
        _ => words()
            .labels
            .iter()
            .find(|row| row.mark == *mark)
            .map(|row| row.name.to_owned())
            .unwrap_or_default(),
    }
}

/// The mark a label is: tehas's word, else a project's own mark by its
/// name. None for a name no mark can have. A name equal to a row of the
/// table ignoring ASCII case is that row's mark, as the ports' fake holds
/// a ticket of `Epic` as holding tehas's `epic` and as `prepare` compares
/// a name: the site finds one label per name whatever the case, so a row
/// spelled differently is that row, never a project's own mark beside it.
/// The table's names and every name a mark can carry are ASCII, so ASCII
/// case is the whole fold here.
pub(crate) fn mark_of(label: &str) -> Option<Mark> {
    match words()
        .labels
        .iter()
        .find(|row| row.name.eq_ignore_ascii_case(label))
    {
        Some(row) => Some(row.mark.clone()),
        None => tehas_ports::MarkName::new(label).ok().map(Mark::Project),
    }
}

/// `Cite::Mark`: a mark's label as GitHub shows code, so a reader knows it
/// for a label. `""` for a mark no label is.
pub(crate) fn cite_mark(mark: &Mark) -> String {
    let name = mark_name(mark);
    if name.is_empty() {
        return name;
    }
    cite_name(&name)
}

/// A label name as GitHub shows code, the fence rule of `cite_mark`.
fn cite_name(name: &str) -> String {
    let longest = name.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if name.starts_with('`') || name.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{name}{pad}{fence}")
}

/// Every one of tehas's labels with its colour, as the table gives them,
/// in its order: what `TicketWrites::prepare` makes on a project.
pub(crate) fn label_colours() -> impl Iterator<Item = (&'static str, &'static str)> {
    words().labels.iter().map(|row| (row.name, row.colour))
}

/// The colour of one of tehas's labels, as the table gives it. None for a
/// name that is not one of them.
pub(crate) fn label_colour(label: &str) -> Option<&'static str> {
    words()
        .labels
        .iter()
        .find(|row| row.name == label)
        .map(|row| row.colour)
}

/// The text of one of tehas's labels, as the table gives it. None for a
/// name that is not one of them.
pub(crate) fn label_about(label: &str) -> Option<&'static str> {
    words()
        .labels
        .iter()
        .find(|row| row.name == label)
        .map(|row| row.about)
}

/// Every row of the markers' table, in its order.
pub(crate) fn marker_rows() -> &'static [MarkerRow] {
    &words().markers
}

/// The row of a marker's kind. None for a project's own kind, whose text is
/// the consumer's, and for a kind the table has no row of.
pub(crate) fn marker_row_of(kind: &MarkerKind) -> Option<&'static MarkerRow> {
    words().markers.iter().find(|r| r.kind == *kind)
}

/// A marker's fields as its row of the table names them, each with its
/// value, None for an optional field left out, and the text a block holds.
struct Fields<'a> {
    values: Vec<(&'static str, Option<String>)>,
    note: Option<&'a str>,
}

/// The values of `marker`'s fields, by the table's names. None for a marker
/// the table writes no row of: a project's own, whose text is the
/// consumer's, and any kind or value this copy does not know.
fn fields_of(marker: &Marker) -> Option<Fields<'_>> {
    let one = |values: Vec<(&'static str, Option<String>)>| Fields { values, note: None };
    let n = |v: u64| Some(v.to_string());
    Some(match marker {
        Marker::Question {
            kind,
            blueprint,
            turn,
        } => {
            let kind = match kind {
                QuestionKind::Plan => "plan",
                QuestionKind::Park => "park",
                _ => return None,
            };
            one(vec![
                ("kind", Some(kind.to_owned())),
                ("issue", n(blueprint.get())),
                ("turn", n(u64::from(turn.get()))),
            ])
        }
        Marker::Blocked { by } => {
            let mut numbers = Vec::with_capacity(by.len());
            for t in by {
                let Ref::Here(TicketKey::Number(no)) = t else {
                    return None;
                };
                numbers.push(no.get().to_string());
            }
            one(vec![("by", Some(numbers.join(",")))])
        }
        Marker::HoldCleared => one(Vec::new()),
        Marker::Park(park) => one(vec![
            ("issue", n(park.blueprint.get())),
            ("step", Some(park.step.as_str().to_owned())),
            ("kind", Some(park.kind.as_str().to_owned())),
            ("provider", n(u64::from(park.provider))),
            ("sig", Some(park.sig.as_str().to_owned())),
        ]),
        Marker::Finish(finish) => {
            let result = match finish.result {
                FinishResult::Opened => "opened",
                FinishResult::Refused => "refused",
                FinishResult::Stopped => "stopped",
            };
            one(vec![
                ("issue", n(finish.blueprint.get())),
                ("result", Some(result.to_owned())),
                ("by", finish.by_poll.then(|| "poll".to_owned())),
            ])
        }
        Marker::LastAttempt(last) => Fields {
            values: vec![("base", Some(last.base.as_str().to_owned()))],
            note: Some(&last.note),
        },
        Marker::Millwright(m) => {
            let action = match m.action {
                Wright::Retry => "retry",
                Wright::Change => "change",
                Wright::Answer => "answer",
                Wright::Finish => "finish",
                Wright::Person => "person",
                Wright::Ask => "ask",
            };
            one(vec![
                ("issue", n(m.blueprint.get())),
                ("action", Some(action.to_owned())),
            ])
        }
        Marker::TicketOf(Ref::Here(key)) => {
            let key = match key {
                TicketKey::Number(no) => no.get().to_string(),
                TicketKey::Key(k) => k.as_str().to_owned(),
            };
            one(vec![("ticket", Some(key))])
        }
        Marker::Link { blueprint, remove } => one(vec![
            ("blueprint", n(blueprint.get())),
            ("remove", remove.then(|| "1".to_owned())),
        ]),
        Marker::Declined { question } => {
            one(vec![("question", Some(question.as_str().to_owned()))])
        }
        // A project's own marker, a ticket of elsewhere, an unreadable or
        // bare marker, and a kind this copy does not know: no text.
        _ => return None,
    })
}

/// `Site::marker_text`: the text a person types to make `marker` on
/// GitHub, from its row of the table, not quoted. Each `{name}` is that
/// field's value; an optional field with no value goes with the space
/// before it. A block is its open line, the text it holds and its close
/// line. `""` for a marker that is not `Marker::writable`, and for one the
/// table has no row of.
pub(crate) fn marker_text(marker: &Marker) -> String {
    if !marker.writable() {
        return String::new();
    }
    let (Some(fields), Some(row)) = (fields_of(marker), marker_row_of(&marker.kind())) else {
        return String::new();
    };
    let mut text = row.open.to_owned();
    for (name, value) in fields.values {
        let slot = format!("{{{name}}}");
        text = match value {
            Some(value) => text.replace(&slot, &value),
            None => text.replace(&format!(" {name}={slot}"), ""),
        };
    }
    // A slot left unfilled is a row this copy cannot write whole.
    if text.contains('{') {
        return String::new();
    }
    match (fields.note, row.close) {
        (Some(note), Some(close)) => format!("{text}\n{note}\n{close}"),
        (None, None) => text,
        // A block with no close line, or a note with no block: no text.
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::{
        Actor, At, Attachment, AttachmentId, Blueprint, BlueprintDelta, BlueprintHit, BlueprintNo,
        BlueprintWrites, Blueprints, Board, Bound, Caller, ChangeToken, Cite, Cites, CodeHost,
        CodeHostWrites, Comment, CommentId, Cursor, Depth, Did, Edit, Got, Identity, MarkName,
        Marker, MarkerEdit, MeterRow, NewBlueprint, Posted, Realm, Report, Reports, Revision,
        Scope, Site, TicketKey, TicketWrites, Tickets, Took, WebLink, Whole, Within, laws,
    };

    use super::*;

    const C: Caller = Caller::new("github-client.words");

    /// The fake's site, naming and citing marks as this adapter does, so
    /// the ports' laws of marks run against the adapter's words.
    struct Named(Arc<dyn Site>);

    impl Site for Named {
        fn realms(&self) -> &[Realm] {
            self.0.realms()
        }
        fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
            self.0.tickets(by, caller)
        }
        fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
            self.0.ticket_writes(by, caller)
        }
        fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
            self.0.blueprints(by, caller)
        }
        fn blueprint_writes(
            &self,
            by: &Actor,
            caller: Caller,
        ) -> Got<Box<dyn BlueprintWrites + Send>> {
            Ok(Box::new(Cited(self.0.blueprint_writes(by, caller)?)))
        }
        fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
            self.0.code_host(by, caller)
        }
        fn code_host_writes(
            &self,
            by: &Actor,
            caller: Caller,
        ) -> Got<Box<dyn CodeHostWrites + Send>> {
            self.0.code_host_writes(by, caller)
        }
        fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
            self.0.identity(by, caller)
        }
        fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
            self.0.board(by, caller)
        }
        fn meter(&self) -> Vec<MeterRow> {
            self.0.meter()
        }
        fn mark_name(&self, mark: &Mark) -> String {
            if let Some(name) = retired_mark_name(mark) {
                return name.to_owned();
            }
            mark_name(mark)
        }
        fn marker_text(&self, marker: &Marker) -> String {
            self.0.marker_text(marker)
        }
        fn until(&self, until: At) -> Arc<dyn Site> {
            Arc::new(Named(self.0.until(until)))
        }
    }

    /// The fake's blueprint writes, citing a mark as this adapter does.
    struct Cited(Box<dyn BlueprintWrites + Send>);

    impl Reports for Cited {
        fn take_reports(&mut self) -> Vec<Report> {
            self.0.take_reports()
        }
    }

    impl Cites for Cited {
        fn cite(&self, what: &Cite) -> String {
            match what {
                Cite::Mark(m) => match retired_mark_name(m) {
                    Some(name) => cite_name(name),
                    None => cite_mark(m),
                },
                other => self.0.cite(other),
            }
        }
        fn link(&self, what: &Cite) -> Option<WebLink> {
            self.0.link(what)
        }
    }

    impl Blueprints for Cited {
        fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
            self.0.blueprint(no, depth)
        }
        fn several(
            &mut self,
            nos: &[BlueprintNo],
            depth: Depth,
        ) -> Vec<(BlueprintNo, Got<Blueprint>)> {
            self.0.several(nos, depth)
        }
        fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
            self.0.comments(no, bound)
        }
        fn comments_by_id(&mut self, ids: &[CommentId]) -> Vec<(CommentId, Got<Comment>)> {
            self.0.comments_by_id(ids)
        }
        fn body_edits(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Edit>> {
            self.0.body_edits(no, bound)
        }
        fn comment_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
            self.0.comment_edits(id, bound)
        }
        // A forwarding handle forwards the plurals too, so the inner
        // handle's batch is kept (tehas's Decided 119).
        fn body_edits_of(
            &mut self,
            nos: &[BlueprintNo],
            bound: Bound,
        ) -> Vec<(BlueprintNo, Got<Whole<Edit>>)> {
            self.0.body_edits_of(nos, bound)
        }
        fn comment_edits_of(
            &mut self,
            ids: &[CommentId],
            bound: Bound,
        ) -> Vec<(CommentId, Got<Whole<Edit>>)> {
            self.0.comment_edits_of(ids, bound)
        }
        fn search(
            &mut self,
            words: &str,
            within: Within,
            open: Option<bool>,
            first: NonZeroU32,
        ) -> Got<Took<BlueprintHit>> {
            self.0.search(words, within, open, first)
        }
        fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>> {
            self.0.attachments(no)
        }
        fn attachments_in(&self, text: &str) -> Vec<Attachment> {
            self.0.attachments_in(text)
        }
        fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
            self.0.fetch(a, limit, into)
        }
        fn changed(&mut self, since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
            self.0.changed(since)
        }
        fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
            self.0.delta(from, bound)
        }
    }

    impl BlueprintWrites for Cited {
        fn open(&mut self, new: &NewBlueprint) -> Got<Posted<BlueprintNo>> {
            self.0.open(new)
        }
        fn edit(
            &mut self,
            no: BlueprintNo,
            title: Option<&str>,
            body: Option<&str>,
            markers: &MarkerEdit,
            since: &Revision,
        ) -> Got<WebLink> {
            self.0.edit(no, title, body, markers, since)
        }
        fn comment(
            &mut self,
            no: BlueprintNo,
            body: &str,
            markers: &[Marker],
        ) -> Got<Posted<CommentId>> {
            self.0.comment(no, body, markers)
        }
        fn edit_comment(
            &mut self,
            id: &CommentId,
            body: &str,
            markers: &MarkerEdit,
            since: &Revision,
        ) -> Got<WebLink> {
            self.0.edit_comment(id, body, markers, since)
        }
        fn close(&mut self, no: BlueprintNo, done: bool) -> Did {
            self.0.close(no, done)
        }
    }

    fn ok(law: laws::Law) {
        if let Err(broken) = law {
            panic!("{}: {}", broken.law, broken.what);
        }
    }

    fn project() -> Vec<Mark> {
        vec![Mark::Project(MarkName::new("bug").unwrap())]
    }

    /// rc.1 stopped creating the pause label; the act still parses and is
    /// still named from `queue::ticket::PAUSE`, as the factory's
    /// adapter names it.
    fn retired_mark_name(mark: &Mark) -> Option<&'static str> {
        (*mark == Mark::Act(Act::Pause)).then_some(queue::ticket::PAUSE)
    }

    #[test]
    fn factory_marks_each_have_a_row_of_the_labels_table() {
        // rc.1 stopped creating the pause label; the act still parses and
        // is still named, so it is the one mark with no row of the table.
        let marks: Vec<Mark> = laws::marks::factory_marks()
            .into_iter()
            .filter(|m| *m != Mark::Act(Act::Pause))
            .collect();
        assert_eq!(marks.len(), rows(LABELS).count(), "a row with no mark");
        for m in &marks {
            assert!(!mark_name(m).is_empty(), "{m:?} has no label");
        }
    }

    #[test]
    fn every_mark_names_a_word() {
        for w in [World::same_item(), World::split()] {
            ok(laws::marks::every_mark_names_a_word(
                &Named(Arc::new(FakeSite::new(&w))),
                &project(),
            ));
        }
    }

    #[test]
    fn a_cited_mark_reads_back_as_its_name() {
        for w in [World::same_item(), World::split()] {
            let no = match w.key(1) {
                TicketKey::Number(_) => 1,
                _ => 101,
            };
            let w = w.blueprint(no, |b| b.title("a plan"));
            let site = Named(Arc::new(FakeSite::new(&w)));
            let mut h = site.blueprint_writes(&Actor::Ours(Scope::Full), C).unwrap();
            let no = BlueprintNo::new(no).unwrap();
            for m in laws::marks::factory_marks().iter().chain(&project()) {
                ok(laws::marks::a_cited_mark_reads_back_as_its_name(
                    &site,
                    h.as_mut(),
                    no,
                    m,
                ));
            }
            let setup = tehas_ports::Setup::One(Arc::new(site));
            assert_eq!(
                setup.mark_name(Realm::Tickets, &Mark::Epic),
                mark_name(&Mark::Epic)
            );
        }
    }

    #[test]
    fn every_row_of_both_tables_reads() {
        let w = words();
        assert_eq!(w.labels.len(), rows(LABELS).count(), "a label row left out");
        assert_eq!(
            w.markers.len(),
            rows(MARKERS).count(),
            "a marker row left out"
        );
    }

    #[test]
    fn a_label_reads_back_as_its_mark() {
        for LabelRow { name, mark, .. } in &words().labels {
            assert_eq!(mark_of(name).as_ref(), Some(mark), "{name}");
            assert_eq!(&mark_name(mark), name);
        }
        let own = mark_of("area: docs").unwrap();
        assert_eq!(own, Mark::Project(MarkName::new("area: docs").unwrap()));
        assert_eq!(mark_name(&own), "area: docs");
        assert_eq!(mark_name(&Mark::Unknown), "");
        assert_eq!(mark_name(&Mark::Act(Act::Unknown)), "");
        assert_eq!(cite_mark(&Mark::Unknown), "");
    }

    /// The labels departure for alpha.1 (#1736, ends at 2.1): a label
    /// whose name is outside tehas's `MarkName` rule is no mark, so a
    /// ticket's read leaves it out and the workshop never shows it.
    #[test]
    fn a_label_outside_the_mark_name_rule_is_left_out() {
        for name in [
            "won't fix",
            "good first issue \u{1f680}",
            "p(1)",
            &"x".repeat(51),
        ] {
            assert_eq!(mark_of(name), None, "{name}");
        }
        assert!(mark_of("wontfix").is_some());
    }

    /// Every label of the table comes with the colour and the text its
    /// row gives: six hex digits, and a text GitHub keeps (at most 100
    /// characters).
    #[test]
    fn every_label_has_its_rows_colour_and_text() {
        let all: Vec<(&str, &str)> = label_colours().collect();
        assert_eq!(all.len(), rows(LABELS).count());
        for line in rows(LABELS) {
            let cols: Vec<&str> = line.split('\t').collect();
            assert!(all.contains(&(cols[0], cols[1])), "{line}");
            assert_eq!(label_about(cols[0]), Some(cols[2]), "{line}");
        }
        for (name, colour) in all {
            assert!(tehas_ports::Colour::new(colour).is_ok(), "{name}");
            let about = label_about(name).unwrap();
            assert!(!about.is_empty() && about.chars().count() <= 100, "{name}");
        }
        assert_eq!(label_about("area: docs"), None);
    }

    #[test]
    fn a_port_word_outside_this_copy_is_no_word() {
        for word in [
            "Act::Bogus",
            "State::Unknown",
            "Mark::Bogus",
            "Mark::Project",
            "Bogus::Approve",
            "Act Approve",
            "",
        ] {
            assert_eq!(port_word(word), None, "{word:?}");
        }
        assert_eq!(port_word("Mark::Epic"), Some(Mark::Epic));
        assert_eq!(port_word("Act::Approve"), Some(Mark::Act(Act::Approve)));
    }

    #[test]
    fn a_marker_row_outside_this_copy_is_left_out() {
        for line in [
            "Bogus\t<!-- x -->\t\t",
            "Project\t<!-- x -->\t\t",
            "Unreadable\t<!-- x -->\t\t",
            "HoldCleared\tno comment\t\t",
            "HoldCleared\t<!-- x -->\t",
        ] {
            assert_eq!(marker_row(line), None, "{line:?}");
        }
    }

    #[test]
    fn each_marker_kind_has_one_row_and_one_word() {
        let rows = marker_rows();
        for (i, r) in rows.iter().enumerate() {
            assert_eq!(marker_row_of(&r.kind), Some(r));
            assert!(r.open.contains(r.word), "{r:?}");
            for other in &rows[i + 1..] {
                assert_ne!(r.kind, other.kind);
                assert_ne!(r.word, other.word);
            }
            if let Some(close) = r.close {
                assert!(close.starts_with(COMMENT), "{r:?}");
            }
        }
        let own = MarkerKind::Project(MarkName::new("hold").unwrap());
        assert_eq!(marker_row_of(&own), None);
    }

    fn no(n: u64) -> BlueprintNo {
        BlueprintNo::new(n).unwrap()
    }

    const SIG: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// One writable marker of each kind the table writes, in the order of
    /// their texts in `tests/samples/markers_written.json`, written by hand
    /// from `host/markers.tsv`.
    fn written() -> Vec<Marker> {
        use std::num::NonZeroU64;
        use tehas_ports::{
            FinishMarker, LastAttemptMarker, MarkerWord, MillwrightMarker, ParkMarker, Sha256,
        };
        let ticket = |n| Ref::Here(TicketKey::Number(NonZeroU64::new(n).unwrap()));
        let mut park = ParkMarker::new(no(7), Sha256::new(SIG).unwrap());
        park.step = MarkerWord::new("verify").unwrap();
        park.kind = MarkerWord::new("tests").unwrap();
        park.provider = true;
        let mut by_poll = FinishMarker::new(no(7), FinishResult::Stopped);
        by_poll.by_poll = true;
        let mut last = LastAttemptMarker::new(Sha256::new(SIG).unwrap());
        last.note = "what it learned".to_owned();
        vec![
            Marker::Question {
                kind: QuestionKind::Plan,
                blueprint: no(7),
                turn: NonZeroU32::new(2).unwrap(),
            },
            Marker::Blocked {
                by: vec![ticket(3), ticket(12)],
            },
            Marker::HoldCleared,
            Marker::Park(park),
            Marker::Finish(FinishMarker::new(no(7), FinishResult::Opened)),
            Marker::Finish(by_poll),
            Marker::LastAttempt(last),
            Marker::Millwright(MillwrightMarker::new(no(7), Wright::Ask)),
            Marker::TicketOf(ticket(9)),
            Marker::Link {
                blueprint: no(7),
                remove: false,
            },
            Marker::Link {
                blueprint: no(7),
                remove: true,
            },
            Marker::Declined {
                question: CommentId::new("1234567890123"),
            },
        ]
    }

    #[test]
    fn a_marker_is_written_by_its_row_of_the_table() {
        let texts: Vec<String> =
            serde_json::from_str(include_str!("tests/samples/markers_written.json")).unwrap();
        let cases = written();
        assert_eq!(cases.len(), texts.len());
        for (m, text) in cases.iter().zip(&texts) {
            assert_eq!(&marker_text(m), text, "{m:?}");
        }
        // Every row of the table is written by one case at least.
        for r in marker_rows() {
            assert!(
                cases.iter().any(|m| m.kind() == r.kind),
                "no case writes {:?}",
                r.kind
            );
        }
    }

    #[test]
    fn a_marker_that_is_not_writable_has_no_text() {
        use std::num::NonZeroU64;
        let elsewhere = Ref::Elsewhere {
            project: tehas_ports::ProjectName::new("acme/tools"),
            item: tehas_ports::ItemName::new("4"),
        };
        for m in [
            Marker::Unknown,
            Marker::Unreadable {
                kind: MarkerKind::Blocked,
            },
            Marker::Bare {
                kind: MarkerKind::HoldCleared,
                read: None,
            },
            Marker::Blocked { by: Vec::new() },
            Marker::Blocked {
                by: vec![elsewhere.clone()],
            },
            Marker::TicketOf(elsewhere),
            Marker::Question {
                kind: QuestionKind::Unknown,
                blueprint: no(7),
                turn: NonZeroU32::MIN,
            },
            Marker::Question {
                kind: QuestionKind::Park,
                blueprint: no(1_000_000_000),
                turn: NonZeroU32::MIN,
            },
            Marker::Declined {
                question: CommentId::new("0123"),
            },
            Marker::Project {
                name: MarkName::new("industry:hold").unwrap(),
                key: None,
                fields: vec![("by".to_owned(), "someone".to_owned())],
            },
        ] {
            assert_eq!(marker_text(&m), "", "{m:?}");
        }
        let ticket = Ref::Here(TicketKey::Number(NonZeroU64::MIN));
        let too_many = Marker::Blocked {
            by: vec![ticket; tehas_ports::BLOCKED_MAX + 1],
        };
        assert_eq!(marker_text(&too_many), "");
    }

    /// A vendored value written by serde and read back: the same value.
    macro_rules! round {
        ($v:expr, $t:ty) => {{
            let text = serde_json::to_string($v).unwrap();
            let back: $t = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(&back, $v, "{text}");
            back
        }};
    }

    #[test]
    fn the_tables_types_read_back_through_serde() {
        for LabelRow { name, mark, .. } in &words().labels {
            round!(mark, Mark);
            round!(&Mark::Project(MarkName::new(*name).unwrap()), Mark);
        }
        for r in marker_rows() {
            round!(&r.kind, MarkerKind);
            // The kind's word, read as a marker, is of that kind: a known
            // tag with no payload reads as Unreadable of its kind, or the
            // marker itself where it carries none.
            let m: Marker = serde_json::from_value(serde_json::to_value(&r.kind).unwrap())
                .unwrap_or_else(|e| panic!("{r:?}: {e}"));
            assert_eq!(m.kind(), r.kind, "{r:?}");
            assert_eq!(round!(&m, Marker).kind(), r.kind);
        }
    }
}
