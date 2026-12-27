//! om's writes as a real code host takes them: GitHub's adapter refuses a
//! text placed beside a marker when its reader would trim that text on the
//! way back (white space at its end, blank lines at its start), since the
//! text would not read back as sent. tehas's fake takes any text, so these
//! tests put that rule in front of it: om must file and raise with a text
//! the reader keeps as written.

use std::num::NonZeroU32;
use std::sync::Arc;

use industry::om::{self, Entry, OnPorts, Report, State};
use port_site::testing::Hosts;
use sha2::{Digest, Sha256};
use tehas_ports::fake::{FakeSite, World, Wrote};
use tehas_ports::{
    AccountId, Actor, Applied, At, BlueprintWrites, Blueprints, Board, Body, Bound, Caller, Cite,
    Cites, CloseReason, CodeHost, CodeHostWrites, Comment, CommentId, Cursor, Depth, Did, Edit,
    Filed, Filter, Got, HappenedKind, Identity, Item, Kind, Mark, MarkHeld, MarkName, MarkSpec,
    Marker, MarkerEdit, MarkerKey, MarkerKind, MeterRow, Named, NewTicket, Outcome, Part, Posted,
    Realm, Refusal, Report as Said, Reports, Revision, Site, SitePage, Step, StepPart, Target,
    TargetEdit, TargetId, Ticket, TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites,
    Tickets, Took, Unprepared, WebLink, Whole, Window, WithCloser, Within, Write,
};

const FP: &str = "55e9e1dd33558317";
const REPO: &str = "o/shop";

/// `text` as the reader leaves the text around a marker it took out:
/// without the white space at its end and the blank lines at its start.
/// The rule of tehas-plugin-github's `kept` (src/markers_edit.rs).
fn kept(text: &str) -> &str {
    let text = text.trim_end();
    let blank = text
        .split_inclusive('\n')
        .take_while(|l| l.trim().is_empty())
        .map(str::len)
        .sum::<usize>();
    &text[blank..]
}

/// Whether the adapter would take `text` beside `markers`: a text with no
/// marker is kept as it is, one beside a marker only if the reader keeps
/// it whole.
fn takes(text: &str, markers: &[Marker]) -> bool {
    markers.is_empty() || kept(text) == text
}

fn invalid() -> Outcome {
    Outcome::Refused(Refusal::Invalid)
}

/// A site whose ticket writes keep the adapter's rule of a text beside a
/// marker, and is the inner site for all else.
struct Strict(Arc<dyn Site>);

impl Site for Strict {
    fn realms(&self) -> &[Realm] {
        self.0.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.0.tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        Ok(Box::new(StrictWrites(self.0.ticket_writes(by, caller)?)))
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.0.blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.0.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.0.code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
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
        self.0.mark_name(mark)
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.0.holds_marker(text)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Strict(self.0.until(until)))
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.0.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.0.read_page(page)
    }
}

/// The inner writes, but a filing or a note whose text beside a marker the
/// reader would trim is refused, with no request, as the adapter refuses it.
struct StrictWrites(Box<dyn TicketWrites + Send>);

impl Reports for StrictWrites {
    fn take_reports(&mut self) -> Got<Vec<Said>> {
        self.0.take_reports()
    }
}

impl Cites for StrictWrites {
    fn cite(&self, what: &Cite) -> String {
        self.0.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0.link(what)
    }
}

impl Tickets for StrictWrites {
    fn ticket(&mut self, key: &TicketKey, depth: Depth, history: Option<Window>) -> Got<Ticket> {
        self.0.ticket(key, depth, history)
    }
    fn what_is(&mut self, number: std::num::NonZeroU64) -> Got<Item> {
        self.0.what_is(number)
    }
    fn what_are(
        &mut self,
        numbers: &[std::num::NonZeroU64],
    ) -> Vec<(std::num::NonZeroU64, Got<Item>)> {
        self.0.what_are(numbers)
    }
    fn list(&mut self, filter: &Filter, bound: Bound) -> Got<Whole<TicketDigest>> {
        self.0.list(filter, bound)
    }
    fn recent(&mut self, filter: &Filter, first: NonZeroU32) -> Got<Took<TicketDigest>> {
        self.0.recent(filter, first)
    }
    fn count(&mut self, filter: &Filter) -> Got<u64> {
        self.0.count(filter)
    }
    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        self.0.several(keys)
    }
    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        self.0.several_with_closers(keys)
    }
    fn history(
        &mut self,
        key: &TicketKey,
        window: Window,
        only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        self.0.history(key, window, only)
    }
    fn notes(&mut self, key: &TicketKey, window: Window) -> Got<Took<Comment>> {
        self.0.notes(key, window)
    }
    fn note_edits(&mut self, id: &CommentId, bound: Bound) -> Got<Whole<Edit>> {
        self.0.note_edits(id, bound)
    }
    fn blockers(&mut self, key: &TicketKey) -> Got<Whole<tehas_ports::Blocker>> {
        self.0.blockers(key)
    }
    fn parts(&mut self, key: &TicketKey) -> Got<Whole<Part>> {
        self.0.parts(key)
    }
    fn closed_since(
        &mut self,
        filter: &Filter,
        since: At,
        bound: Bound,
    ) -> Got<Whole<tehas_ports::ClosedTicket>> {
        self.0.closed_since(filter, since, bound)
    }
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        self.0.search(words, within, open, first)
    }
    fn filed_by(&mut self, by: &AccountId, since: At, bound: Bound) -> Got<Whole<Filed>> {
        self.0.filed_by(by, since, bound)
    }
    fn find_marked(
        &mut self,
        mark: &Mark,
        kind: &MarkerKind,
        key: &MarkerKey,
        open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        self.0.find_marked(mark, kind, key, open)
    }
    fn kinds(&mut self) -> Got<Whole<Kind>> {
        self.0.kinds()
    }
    fn marks(&mut self, bound: Bound) -> Got<Whole<MarkHeld>> {
        self.0.marks(bound)
    }
    fn targets(&mut self, bound: Bound) -> Got<Whole<Target>> {
        self.0.targets(bound)
    }
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<TicketDelta> {
        self.0.delta(from, bound)
    }
    fn new_ticket_link(&self, title: &str, text: &str) -> WebLink {
        self.0.new_ticket_link(title, text)
    }
}

impl TicketWrites for StrictWrites {
    fn apply(
        &mut self,
        key: &TicketKey,
        step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        self.0.apply(key, step)
    }
    fn prepare(&mut self) -> Result<(), Unprepared> {
        self.0.prepare()
    }
    fn prepare_one(&mut self, mark: &Mark) -> Did {
        self.0.prepare_one(mark)
    }
    fn ensure_mark(&mut self, spec: &MarkSpec) -> Did {
        self.0.ensure_mark(spec)
    }
    fn mark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.0.mark(key, mark)
    }
    fn unmark(&mut self, key: &TicketKey, mark: &Mark) -> Did {
        self.0.unmark(key, mark)
    }
    fn close(&mut self, key: &TicketKey, reason: &CloseReason) -> Did {
        self.0.close(key, reason)
    }
    fn note(&mut self, key: &TicketKey, body: &str, markers: &[Marker]) -> Got<Posted<CommentId>> {
        if !takes(body, markers) {
            return Err(invalid());
        }
        self.0.note(key, body, markers)
    }
    fn file(&mut self, new: &NewTicket) -> Got<Posted<TicketKey>> {
        if let Body::Text(text) = &new.text
            && !takes(text, &new.markers)
        {
            return Err(invalid());
        }
        self.0.file(new)
    }
    fn edit(
        &mut self,
        key: &TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &MarkerEdit,
        since: &Revision,
    ) -> Got<WebLink> {
        self.0.edit(key, title, text, markers, since)
    }
    fn set_kind(&mut self, key: &TicketKey, kind: Option<&Kind>) -> Did {
        self.0.set_kind(key, kind)
    }
    fn wait_on(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.0.wait_on(key, on)
    }
    fn stop_waiting(&mut self, key: &TicketKey, on: &Item) -> Did {
        self.0.stop_waiting(key, on)
    }
    fn assign(&mut self, key: &TicketKey, who: &AccountId) -> Did {
        self.0.assign(key, who)
    }
    fn add_part(&mut self, parent: &TicketKey, child: &TicketKey) -> Did {
        self.0.add_part(parent, child)
    }
    fn new_target(&mut self, title: &str, due: Option<At>) -> Got<TargetId> {
        self.0.new_target(title, due)
    }
    fn edit_target(&mut self, id: &TargetId, edit: &TargetEdit) -> Did {
        self.0.edit_target(id, edit)
    }
    fn set_target(&mut self, key: &TicketKey, target: Option<&TargetId>) -> Did {
        self.0.set_target(key, target)
    }
}

/// A draft of `action` whose body is `body`, as tehas-om writes one: its
/// body ends in a line's end.
fn entry(name: &str, action: &str, body: &str) -> Entry {
    let text = serde_json::json!({"om": 1, "draft": {
        "action": action, "fingerprint": FP, "priority": "p2", "alert": false,
        "title": "shop: TimeoutError in charge", "body": body,
        "signal": {}, "analysis": {}
    }})
    .to_string();
    Entry {
        name: name.into(),
        digest: format!("{:x}", Sha256::digest(text.as_bytes())),
        text,
    }
}

/// The bodies a draft may hold: tehas-om's own form, one with blank lines
/// and spaces after it, one with blank lines before it, and none.
const BODIES: [&str; 4] = [
    "## What the live product shows\n\n- Kind: `TimeoutError`\n",
    "## What the live product shows\n\n- Kind: `TimeoutError`  \n\n \n",
    "\n\n  \n## What the live product shows\n",
    "",
];

/// One intake pass over `w`, the adapter's rule in front of it.
async fn pass(entries: &[Entry], state: &mut State, w: &World) -> Report {
    let site: Arc<dyn Site> = Arc::new(Strict(Arc::new(FakeSite::new(w))));
    let hosts = Hosts::of(&[(REPO, site)]);
    let tracker = OnPorts::new(&hosts.sites(), REPO).expect("the row is there");
    let mut save = |_: &State| Ok(());
    om::intake(entries, REPO, state, &tracker, &net::now, &mut save).await
}

fn label(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).unwrap())
}

/// A draft is filed, its marker beside a text the adapter takes.
#[tokio::test(flavor = "current_thread")]
async fn a_filing_s_text_beside_its_marker_reads_back_as_sent() {
    for body in BODIES {
        let w = World::new().named(REPO);
        let mut st = State::default();
        let r = pass(&[entry("a.json", "file", body)], &mut st, &w).await;
        assert!(r.problems.is_empty(), "{body:?}: {:?}", r.problems);
        assert_eq!(r.opened.len(), 1, "{body:?}");
        let filed: Vec<NewTicket> = w
            .wrote()
            .into_iter()
            .filter_map(|Wrote { what, .. }| match what {
                Write::FileTicket(new) => Some(new),
                _ => None,
            })
            .collect();
        assert_eq!(filed.len(), 1, "{body:?}");
        assert_eq!(filed[0].markers, vec![om::marker(FP).unwrap()]);
    }
}

/// An elevation's note, the marker beside it, is a text the adapter takes.
#[tokio::test(flavor = "current_thread")]
async fn an_elevation_s_note_beside_its_marker_reads_back_as_sent() {
    for body in BODIES {
        let w = World::new()
            .named(REPO)
            .ticket(7, |t| t.title("filed").mark(label("om")));
        let mut st = State::default();
        st.issues.insert(FP.to_owned(), 7);
        let r = pass(&[entry("b.json", "elevate", body)], &mut st, &w).await;
        assert!(r.problems.is_empty(), "{body:?}: {:?}", r.problems);
        assert_eq!(r.raised, vec![(FP.to_owned(), 7)], "{body:?}");
        let noted = w
            .wrote()
            .into_iter()
            .filter(|Wrote { what, .. }| matches!(what, Write::TicketNote { .. }))
            .count();
        assert_eq!(noted, 1, "{body:?}");
    }
}

/// The rule itself, as the adapter keeps it: a text ending in white space
/// or starting with a blank line is refused beside a marker, and taken with
/// none.
#[test]
fn the_rule_refuses_what_the_reader_would_trim() {
    let m = [om::marker(FP).unwrap()];
    assert!(takes("a text", &m));
    assert!(takes("a text\n\n  indented", &m));
    assert!(!takes("a text\n", &m));
    assert!(!takes("a text ", &m));
    assert!(!takes("\na text", &m));
    assert!(!takes(" \na text", &m));
    assert!(takes("a text\n", &[]));
}
