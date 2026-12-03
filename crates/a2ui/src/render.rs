//! The renderer: what a surface the reader holds says, as words, links
//! and presses (the UI layer spec §7.3, tehas-industry #2099).
//!
//! A drawing is never markup. The renderer resolves every bound word
//! against the surface's data model, expands the templates a list draws,
//! runs only the catalog's formatting calls, and hands the shell one
//! typed tree: a card of plain words, acts that become presses, opens
//! that become links. The rules, in the words of the spec and of the
//! copied protocol:
//!
//! - The read is one: the drawing is drawn from the surface as the reader
//!   holds it now. Lists of a stream build one tree, so a live answer
//!   keeps its parts while its words move.
//! - A word that cannot be read from the data model is not guessed: the
//!   element whose word is missing drops on its own and the rest of the
//!   drawing stands. A press whose context cannot be resolved is never
//!   handed out half a context: its act drops with it.
//! - A surface without its root card fails to plain: [`Drawing::Plain`]
//!   with "not available", the view's rest untouched (spec rule 4).
//! - Text is never markup: every word is a `String`; the shell draws it
//!   with its kit and nothing in a drawing carries style or script.
//! - A local call runs when it is one of the catalog's formatting
//!   functions and never otherwise. `openUrl` is never run by the
//!   renderer: it belongs to the person's own hand, behind a press, in
//!   the browser. `@index` gives a template item its place.
//! - The clock and the person's zone are given, never read: `now` and the
//!   minute offset enter as arguments, from the shell. Nothing here
//!   touches a machine, a network or a file (R3).
//!
//! ## The contract
//!
//! The renderer contract is what a part may count on the shell to draw
//! and answer for a view of this vocabulary. Its minimal core is the
//! room: the three rows of [`contract`], the live stream the surface
//! rides, the presses it sends, the attachments it shows. The helper's
//! offers are not rows of it: they come later as added rows in the same
//! contract. Obeya draws nothing of its own inside the shell: its #474
//! sends the room as a stream and a view list, which the reader reads
//! and this module draws, and nothing else.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::json::Json;
use crate::message::{ChildList, Component};
use crate::pointer;
use crate::reader::{Catalog, Surface};

/// The kind the surface draws from: the answer itself, the root of every
/// surface of the chat catalog.
const CARD: &str = "Card";
/// The parent the root stands on: the surface the protocol names.
const SURFACE: &str = "Surface";
/// The words a view shows when its source fails or its root is not
/// there: plain, the rest of the shell untouched (spec rule 4).
const NOT_AVAILABLE: &str = "not available";

/// One row of the renderer contract: what a part may count on the shell
/// to carry for its view, named in [`contract`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Row {
    /// The surface rides the industry's live stream: later lists and
    /// models of the same surface keep the tree and move its words.
    LiveStream,
    /// An act's press travels the same route as a press on the page, as
    /// the person, and the source checks it against the state as read
    /// then (a2ui rule 5).
    Presses,
    /// The view shows its attachments as plain names and links; the
    /// bytes stay with the source that holds them.
    Attachments,
}

/// The renderer contract's rows, in order. The room's minimal core: the
/// live stream, the presses and the attachments. The helper's offers are
/// not among them; when they come they are added rows of this contract,
/// and a part learns of them from here alone.
pub fn contract() -> [Row; 3] {
    [Row::LiveStream, Row::Presses, Row::Attachments]
}

/// What the shell draws for one surface.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Drawing {
    /// The view showed plain: these words, nothing else. The rest of the
    /// shell keeps working around it (spec rule 4).
    Plain { text: String },
    /// The answer: its root card.
    Card(Card),
}

/// One card: its own words and the elements laid under it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    /// The card's words, plain. A card may carry none.
    pub text: Option<String>,
    /// The elements under it, in the order the surface sent them.
    pub children: Vec<Element>,
    /// What the surface said for assistive technologies.
    pub say: Say,
}

/// One element of a drawing, a kind of the chat catalog and nothing
/// else: an element the catalog does not name, or the parent may not
/// hold, never reaches a drawing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Element {
    /// A card within the answer.
    Card(Card),
    /// A filled button: its table word, the lines beside it, and the
    /// press it sends.
    Act {
        label: String,
        notes: Vec<String>,
        press: Press,
        say: Say,
    },
    /// A quiet chip: pressing it says its label and nothing else.
    Reply { label: String, say: Say },
    /// A link that opens a view and changes nothing.
    Open {
        target: Target,
        label: String,
        issue: Option<u64>,
        say: Say,
    },
    /// A proposed ticket, shown before it is written.
    TicketDraft {
        title: String,
        body: String,
        say: Say,
    },
    /// A release plan: its name and the entries it would move.
    ReleasePlan {
        title: String,
        entries: Vec<String>,
        say: Say,
    },
}

/// The press an act sends: the shape the copied renderer-to-agent
/// document names an action, which the shell carries to the same route
/// as a press on the page, as the person. The shell adds the timestamp
/// and asks as its own rules ask.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Press {
    /// The act's name, one of the table's.
    pub name: String,
    /// The surface the act was drawn on.
    pub surface_id: String,
    /// The component that carries the act.
    pub component_id: String,
    /// The event's context, every bound value resolved; the act drops
    /// when one cannot be read, so a press never carries a hole.
    pub context: Json,
}

/// The view an open names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Target {
    PullRequest,
    Preview,
    CloseDialog,
    WizardSplit,
    Chat,
}

/// What a surface said of an element for assistive technologies, the
/// copied AccessibilityAttributes with its bound words read.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Say {
    pub label: Option<String>,
    pub description: Option<String>,
    /// The element's words are announced as they change.
    pub live: bool,
    /// The element is drawn unseen.
    pub hidden: bool,
}

/// Draw one surface: its words read from its data model, its templates
/// expanded, its presses and links typed. `now` is the moment the
/// drawing is made and `offset_minutes` the person's minutes east of
/// UTC, both given by the shell: the module reads no clock and no zone
/// of its own.
pub fn render(catalog: &Catalog, surface: &Surface, now: i64, offset_minutes: i64) -> Drawing {
    let plain = || Drawing::Plain {
        text: NOT_AVAILABLE.to_string(),
    };
    let Some(components) = surface.components() else {
        return plain();
    };
    // The last list that named an id says that component: the lists of
    // a stream build one tree, replaced under their ids.
    let mut by_id: BTreeMap<&str, &Component> = BTreeMap::new();
    for component in components {
        by_id.insert(component.id.as_str(), component);
    }
    let draw = Draw {
        catalog,
        by_id: &by_id,
        clock: Clock {
            now,
            offset_minutes,
        },
        surface_id: surface.id(),
    };
    let scope = Scope {
        model: surface.data_model(),
        index: None,
    };
    // The root of every surface of this catalog is one Card, standing on
    // the surface itself: no root, or any other standing, fails to plain.
    let Some(root) = by_id.get("root") else {
        return plain();
    };
    if root.name != CARD || !draw.may_stand_under(root, SURFACE) {
        return plain();
    }
    match draw.draw_card(root, &scope) {
        Some(card) => Drawing::Card(card),
        None => plain(),
    }
}

/// The document a bound word reads from, and the template place, if one
/// is being drawn: the item as its own document, its index for `@index`.
struct Scope<'a> {
    model: &'a Json,
    index: Option<usize>,
}

/// The moment and the person's zone, both given, never read.
struct Clock {
    now: i64,
    offset_minutes: i64,
}

/// Everything a drawing walk needs, held once.
struct Draw<'a> {
    catalog: &'a Catalog,
    by_id: &'a BTreeMap<&'a str, &'a Component>,
    clock: Clock,
    surface_id: &'a str,
}

/// The keys of a function call and of a binding.
const AT_PATH: &str = "@path";
const AT_CALL: &str = "@call";
const ARGS: &str = "args";
const OFFSET: &str = "offset";
/// The catalog's formatting functions, the calls the renderer runs, and
/// the one gesture it never runs.
const FORMAT_DATE: &str = "formatDate";
const FORMAT_NUMBER: &str = "formatNumber";
const FORMAT_RELATIVE: &str = "formatRelativeTime";
const OPEN_URL: &str = "openUrl";
const INDEX: &str = "@index";
/// The ceiling of `formatNumber`'s places. The catalog asks an integer
/// of at least zero with no maximum; no person's number words need more
/// places than this, and the count arrives from the agent's own stream,
/// so a larger one is refused as no word rather than asked of memory.
const DIGITS_CEILING: f64 = 100.0;

impl Draw<'_> {
    /// Whether the catalog lets this component stand under `parent`: its
    /// own `allowedParents`, and the parent's `allowedChildren` when it
    /// names any. A kind the catalog does not define stands nowhere.
    fn may_stand_under(&self, component: &Component, parent: &str) -> bool {
        let Some(own) = self.catalog.component(&component.name) else {
            return false;
        };
        if !stands_in(own.get("allowedParents"), parent) {
            return false;
        }
        match self.catalog.component(parent) {
            Some(holder) => match holder.get("allowedChildren") {
                Some(list) => stands_in(Some(list), &component.name),
                None => true,
            },
            // The surface itself: the protocol's container, no catalog
            // row of its own to ask.
            None => parent == SURFACE,
        }
    }

    /// One card: its words, its children, its say. None when a word it
    /// carries cannot be read: the element drops, the caller draws the
    /// rest.
    fn draw_card(&self, component: &Component, scope: &Scope) -> Option<Card> {
        let text = match component.properties.get("text") {
            Some(data) => Some(self.word(scope, data)?),
            None => None,
        };
        let children = self.draw_children(component, scope);
        let say = self.say_from(component, scope);
        Some(Card {
            text,
            children,
            say,
        })
    }

    /// The children a component holds, in the order the surface sent
    /// them: a static list of ids, or one component drawn once per item
    /// of a list, its bound words read from the item as its own
    /// document. A child that cannot be drawn drops on its own.
    fn draw_children(&self, component: &Component, scope: &Scope) -> Vec<Element> {
        let Some(data) = component.properties.get("children") else {
            return Vec::new();
        };
        let Ok(list) = ChildList::parse(data) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match list {
            ChildList::Ids(ids) => {
                for id in ids {
                    if let Some(child) = self.drawn_child(&component.name, &id, scope) {
                        out.push(child);
                    }
                }
            }
            ChildList::Template { component_id, path } => {
                let Some(items) = pointer::lookup(scope.model, &path).and_then(Json::as_array)
                else {
                    return Vec::new();
                };
                for (number, item) in items.iter().enumerate() {
                    let under = Scope {
                        model: item,
                        index: Some(number),
                    };
                    if let Some(child) = self.drawn_child(&component.name, &component_id, &under) {
                        out.push(child);
                    }
                }
            }
        }
        out
    }

    /// One child by id, if the parent may hold it and it can be drawn.
    fn drawn_child(&self, parent: &str, id: &str, scope: &Scope) -> Option<Element> {
        let child = self.by_id.get(id)?;
        if !self.may_stand_under(child, parent) {
            return None;
        }
        match child.name.as_str() {
            CARD => self.draw_card(child, scope).map(Element::Card),
            "Act" => self.draw_act(child, scope),
            "Reply" => self.draw_reply(child, scope),
            "Open" => self.draw_open(child, scope),
            "TicketDraft" => self.draw_ticket_draft(child, scope),
            "ReleasePlan" => self.draw_release_plan(child, scope),
            // The reader refused a kind the catalog does not name long
            // before here; a name this renderer does not draw is dropped.
            _ => None,
        }
    }

    fn draw_act(&self, component: &Component, scope: &Scope) -> Option<Element> {
        let label = self.word(scope, component.properties.get("label")?)?;
        let notes = component
            .properties
            .get("note")
            .and_then(|data| self.note_lines(scope, data))
            .unwrap_or_default();
        // The press, or nothing: a context that cannot be read would
        // make the act carry half its meaning, and an act carries only
        // what its row carries.
        let event = component
            .properties
            .get("action")?
            .get("event")?
            .as_object()?;
        let name = event.get("name")?.as_str()?;
        let mut context = BTreeMap::new();
        match event.get("context") {
            None | Some(Json::Null) => {}
            Some(Json::Object(fields)) => {
                for (key, value) in fields {
                    context.insert(key.clone(), self.value_of(scope, value)?);
                }
            }
            _ => return None,
        }
        Some(Element::Act {
            label,
            notes,
            press: Press {
                name: name.to_string(),
                surface_id: self.surface_id.to_string(),
                component_id: component.id.clone(),
                context: Json::Object(context),
            },
            say: self.say_from(component, scope),
        })
    }

    fn draw_reply(&self, component: &Component, scope: &Scope) -> Option<Element> {
        let label = self.word(scope, component.properties.get("label")?)?;
        Some(Element::Reply {
            label,
            say: self.say_from(component, scope),
        })
    }

    fn draw_open(&self, component: &Component, scope: &Scope) -> Option<Element> {
        let target = match component.properties.get("target")?.as_str()? {
            "pullRequest" => Target::PullRequest,
            "preview" => Target::Preview,
            "closeDialog" => Target::CloseDialog,
            "wizardSplit" => Target::WizardSplit,
            "chat" => Target::Chat,
            // The catalog's own list closed this at the reader; a name
            // outside it opens nothing.
            _ => return None,
        };
        let label = self.word(scope, component.properties.get("label")?)?;
        let issue = component
            .properties
            .get("issue")
            .and_then(|data| match data {
                Json::Number(value) if *value >= 1.0 && value.fract() == 0.0 => Some(*value as u64),
                _ => None,
            });
        let issue = match target {
            // The chat names its number; without one the link opens
            // nothing. The other targets name no ticket: a stray number
            // changes no link.
            Target::Chat => Some(issue?),
            _ => None,
        };
        Some(Element::Open {
            target,
            label,
            issue,
            say: self.say_from(component, scope),
        })
    }

    fn draw_ticket_draft(&self, component: &Component, scope: &Scope) -> Option<Element> {
        let title = self.word(scope, component.properties.get("title")?)?;
        let body = self.word(scope, component.properties.get("body")?)?;
        Some(Element::TicketDraft {
            title,
            body,
            say: self.say_from(component, scope),
        })
    }

    fn draw_release_plan(&self, component: &Component, scope: &Scope) -> Option<Element> {
        let title = self.word(scope, component.properties.get("title")?)?;
        // The entries are the plan's own word: a line that cannot be
        // read is not one line missing, it is a plan not drawn.
        let entries = self.note_lines(scope, component.properties.get("entries")?)?;
        Some(Element::ReleasePlan {
            title,
            entries,
            say: self.say_from(component, scope),
        })
    }

    /// The accessibility words of one component: a bound word that is
    /// not there says nothing and the element stands.
    fn say_from(&self, component: &Component, scope: &Scope) -> Say {
        let Some(access) = &component.accessibility else {
            return Say::default();
        };
        Say {
            label: access.get("label").and_then(|data| self.word(scope, data)),
            description: access
                .get("description")
                .and_then(|data| self.word(scope, data)),
            // `live` is the copied enum of announcement modes; any
            // mode but "off" says the words are announced. `hidden`
            // is a bound boolean, like every other boolean word.
            live: access
                .get("live")
                .and_then(Json::as_str)
                .is_some_and(|mode| mode != "off"),
            hidden: access
                .get("hidden")
                .map(|data| matches!(self.value_of(scope, data), Some(Json::Bool(true))))
                .unwrap_or(false),
        }
    }

    /// One word: a literal string, a bound string, or a formatting call
    /// that answers one. None when it is none of these: the element
    /// that asked drops.
    fn word(&self, scope: &Scope, data: &Json) -> Option<String> {
        match data {
            Json::String(text) => Some(text.clone()),
            Json::Object(fields) => {
                if let Some(path) = fields.get(AT_PATH).and_then(Json::as_str) {
                    match pointer::lookup(scope.model, path)? {
                        Json::String(text) => Some(text.clone()),
                        Json::Number(value) => Some(spoken_number(*value, None)),
                        Json::Bool(value) => Some(value.to_string()),
                        _ => None,
                    }
                } else {
                    self.call(scope, fields)
                }
            }
            _ => None,
        }
    }

    /// The catalog's formatting calls, and the renderer's own `@index`.
    /// `openUrl` is never run: a word that names it is no word, and the
    /// person opens addresses with their own hand, in the browser, on a
    /// press.
    fn call(&self, scope: &Scope, fields: &BTreeMap<String, Json>) -> Option<String> {
        let name = fields.get(AT_CALL)?.as_str()?;
        let args = fields.get(ARGS).and_then(Json::as_object);
        match name {
            OPEN_URL => None,
            INDEX => {
                let number = scope.index?;
                let offset = args
                    .and_then(|given| given.get(OFFSET))
                    .and_then(|data| self.number_of(scope, data))
                    .unwrap_or(0.0);
                Some(spoken_number(number as f64 + offset, None))
            }
            FORMAT_DATE => {
                let given = args?;
                let at = self.moment(scope, given.get("value")?)?;
                // No style says the day: the read keeps its shape, so
                // a missing style is a word and a wrong one is none.
                let style = given.get("style").and_then(Json::as_str);
                match style {
                    None | Some("date") => Some(self.date_words(at).0),
                    Some("time") => Some(self.date_words(at).1),
                    Some("dateTime") => {
                        let (date, time) = self.date_words(at);
                        Some(format!("{date} {time}"))
                    }
                    Some(_) => None,
                }
            }
            FORMAT_NUMBER => {
                let given = args?;
                let value = self.number_of(scope, given.get("value")?)?;
                let digits = match given.get("digits") {
                    Some(data) => {
                        let places = self.number_of(scope, data)?;
                        // The catalog asks an integer of at least zero
                        // and sets no ceiling, and the count arrives on
                        // the agent's own stream. No number words ask
                        // more places than this: past the ceiling there
                        // is no word, the element drops, the drawing
                        // stands.
                        if places < 0.0 || places.fract() != 0.0 || places > DIGITS_CEILING {
                            return None;
                        }
                        Some(places as u32)
                    }
                    None => None,
                };
                Some(spoken_number(value, digits))
            }
            FORMAT_RELATIVE => {
                let at = self.moment(scope, args?.get("value")?)?;
                Some(self.relative(at))
            }
            // A call outside the catalog's four formatting functions
            // and the renderer's own is no word: the element that asked
            // for one drops.
            _ => None,
        }
    }

    /// A datum of a context or of an argument list: a binding reads its
    /// place, a call runs if it is one the renderer runs, a literal is
    /// itself. None when one of them cannot be read.
    fn value_of(&self, scope: &Scope, data: &Json) -> Option<Json> {
        match data {
            Json::Object(fields) => {
                if let Some(path) = fields.get(AT_PATH).and_then(Json::as_str) {
                    return Some(pointer::lookup(scope.model, path)?.clone());
                }
                if fields.contains_key(AT_CALL) {
                    if let Some(text) = self.call(scope, fields) {
                        return Some(Json::String(text));
                    }
                    return self.number_of(scope, data).map(Json::Number);
                }
                let mut out = BTreeMap::new();
                for (key, value) in fields {
                    out.insert(key.clone(), self.value_of(scope, value)?);
                }
                Some(Json::Object(out))
            }
            Json::Array(items) => items
                .iter()
                .map(|item| self.value_of(scope, item))
                .collect::<Option<Vec<Json>>>()
                .map(Json::Array),
            other => Some(other.clone()),
        }
    }

    /// The lines beside an act, and the entries of a plan: a string, a
    /// list of them, a bound one, or a call answering one.
    fn note_lines(&self, scope: &Scope, data: &Json) -> Option<Vec<String>> {
        let read = match data {
            Json::String(text) => return Some(vec![text.clone()]),
            Json::Array(items) => {
                return items
                    .iter()
                    .map(|item| self.text_of(scope, item))
                    .collect::<Option<Vec<String>>>();
            }
            other => self.value_of(scope, other)?,
        };
        match read {
            Json::String(text) => Some(vec![text]),
            Json::Array(items) => items
                .iter()
                .map(|item| match item {
                    Json::String(text) => Some(text.clone()),
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    }

    /// One plain string from a datum, a bound one included.
    fn text_of(&self, scope: &Scope, data: &Json) -> Option<String> {
        match data {
            Json::String(text) => Some(text.clone()),
            _ => match self.value_of(scope, data)? {
                Json::String(text) => Some(text),
                _ => None,
            },
        }
    }

    /// A number where one is asked: a literal, a bound one, or `@index`
    /// answering its place.
    fn number_of(&self, scope: &Scope, data: &Json) -> Option<f64> {
        match data {
            Json::Number(value) => Some(*value),
            Json::Object(fields) => {
                if let Some(path) = fields.get(AT_PATH).and_then(Json::as_str) {
                    match pointer::lookup(scope.model, path)? {
                        Json::Number(value) => Some(*value),
                        _ => None,
                    }
                } else if fields.get(AT_CALL).and_then(Json::as_str) == Some(INDEX) {
                    // The renderer's own: the place, plus its offset.
                    let number = scope.index? as f64;
                    let offset = fields
                        .get(ARGS)
                        .and_then(Json::as_object)
                        .and_then(|given| given.get(OFFSET))
                        .and_then(|data| self.number_of(scope, data))
                        .unwrap_or(0.0);
                    Some(number + offset)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The moment a value names: epoch seconds, or an RFC 3339 instant
    /// as the copied `date-time` format writes it.
    fn moment(&self, scope: &Scope, data: &Json) -> Option<i64> {
        match data {
            Json::Number(value) => Some(*value as i64),
            Json::String(text) => parse_instant(text),
            Json::Object(fields) => {
                if fields.contains_key(AT_PATH) {
                    match self.value_of(scope, data)? {
                        Json::Number(value) => Some(value as i64),
                        Json::String(text) => parse_instant(&text),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// The civil date and the time of day of an instant, in the
    /// person's zone: `(date, time)` as "YYYY-MM-DD" and "HH:MM".
    fn date_words(&self, at: i64) -> (String, String) {
        let total = at + self.clock.offset_minutes * 60;
        let days = total.div_euclid(86_400);
        let seconds = total.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        (
            format!("{year:04}-{month:02}-{day:02}"),
            format!("{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60),
        )
    }

    /// A moment against the now the shell gave: three minutes ago, as
    /// the room shows it. An old or a far moment says its date instead.
    fn relative(&self, at: i64) -> String {
        let delta = self.clock.now - at;
        if delta < 0 {
            let ahead = -delta;
            if ahead < 3_600 {
                return format!("in {} minutes", (ahead + 30) / 60);
            }
            if ahead < 86_400 {
                return format!("in {} hours", ahead / 3_600);
            }
        } else if delta < 60 {
            return "just now".to_string();
        } else if delta < 3_600 {
            return match delta / 60 {
                1 => "a minute ago".to_string(),
                minutes => format!("{minutes} minutes ago"),
            };
        } else if delta < 86_400 {
            return match delta / 3_600 {
                1 => "an hour ago".to_string(),
                hours => format!("{hours} hours ago"),
            };
        } else if delta < 7 * 86_400 {
            return match delta / 86_400 {
                1 => "a day ago".to_string(),
                days => format!("{days} days ago"),
            };
        }
        self.date_words(at).0
    }
}

/// Whether a kind stands in a catalog list of names.
fn stands_in(list: Option<&Json>, name: &str) -> bool {
    match list {
        Some(list) => list
            .as_array()
            .is_some_and(|every| every.iter().any(|one| one.as_str() == Some(name))),
        None => true,
    }
}

/// One instant as its seconds since the epoch: `YYYY-MM-DDTHH:MM:SS`
/// with an optional fraction, then `Z` or a `±hh:mm` zone. The copied
/// format's shape, read without a library: a text of another shape
/// gives no moment, nothing is guessed.
fn parse_instant(text: &str) -> Option<i64> {
    let (date, time) = text.split_once('T')?;
    let mut days = date.split('-');
    let year: i64 = days.next()?.parse().ok()?;
    let month: u32 = days.next()?.parse().ok()?;
    let day: u32 = days.next()?.parse().ok()?;
    if days.next().is_some() {
        return None;
    }
    let (clock, zone) = if let Some(rest) = time.strip_suffix('Z') {
        (rest, 0)
    } else {
        // The sign of the zone opens where the time of day ends:
        // HH:MM:SS±hh:mm. The zone's own colon is the last colon of
        // the text, so the search is for the sign, never for a colon.
        let at = time.find(['+', '-'])?;
        let sign = if time.as_bytes()[at] == b'-' { -1 } else { 1 };
        (&time[..at], sign * zone_seconds(&time[at + 1..])?)
    };
    let (clock, _) = clock.split_once('.').unwrap_or((clock, ""));
    let mut parts = clock.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let second: f64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(
        days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second as i64
            - zone,
    )
}

/// The seconds of a `hh:mm` zone. A text that is not two plain numbers
/// coloned is no zone, and the instant that carried it is no moment.
fn zone_seconds(zone: &str) -> Option<i64> {
    let mut parts = zone.split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(hours * 3_600 + minutes * 60)
}

/// Days since the epoch of a civil date: Howard Hinnant's algorithm,
/// the one the calendars agree on.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = if month > 2 { month - 3 } else { month + 9 } as i64;
    let day_of_year = (153 * month_prime + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of a day count since the epoch, the same algorithm
/// walked back.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_prime + 2) / 5 + 1) as u32;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// A number as the person's number words: `digits` places when given,
/// the thousands grouped either way, whole numbers without a point.
fn spoken_number(value: f64, digits: Option<u32>) -> String {
    let written = match digits {
        Some(digits) => {
            let digits = digits as usize;
            format!("{value:.digits$}")
        }
        None if value.fract() == 0.0 => format!("{value:.0}"),
        None => value.to_string(),
    };
    let (sign, rest) = match written.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", written.as_str()),
    };
    let (whole, fraction) = match rest.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (rest, None),
    };
    let mut grouped = String::new();
    for (number, ch) in whole.chars().enumerate() {
        if number > 0 && (whole.len() - number) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    match fraction {
        Some(fraction) => format!("{sign}{grouped}.{fraction}"),
        None => format!("{sign}{grouped}"),
    }
}
