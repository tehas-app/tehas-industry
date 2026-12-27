//! The board as somebody may see it. What a page or a call says of every
//! factory is made from a [`Seen`] and never from the board: [`Seen::of`]
//! joins the two, and what somebody may not read is left out here, in one
//! place. Each part is taken apart field by field, so that a new field is
//! looked at before it is shown. What is left goes to somebody not signed in
//! by way of [`nobody`].

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Value, json};
use wire::view_list::{PlaceKind, SourceKind, View as ListedView};
use workshop_sync::{ActivityKept, Failure};

use super::nobody::{self, To};
use super::readable::{Readable, Reader, SignedOut};
use super::relay::decode_once;
use super::{App, Arc, Known, auth, lock};
use crate::ui::spent::{self, Book, Flight, Flow, Group, LiveLine, SecondsRow};
use crate::ui::{self, usage::Panel};

/// What stands in place of a text that names a factory its reader may not
/// read.
pub(crate) const NOT_SHOWN: &str = "Not shown here.";
/// Who a person's local work is told of to somebody who may not read its
/// factory.
const OTHERS: &str = "others";

/// The board, for one reader.
pub(crate) struct Seen {
    app: Arc<App>,
    who: Reader,
    /// Whether some factory takes work from them: what belongs to the host
    /// and to no factory is for those alone.
    works_here: bool,
    names: Names,
    /// The loop's last status, whole.
    status: Option<wire::View>,
}

/// The status, with what is said of the factories left out of it.
pub(crate) struct Status {
    pub(crate) view: wire::View,
    /// The cycles that run in each pool of `view`, those of every factory.
    running: Vec<u64>,
    /// Whether the disk guard holds every factory.
    hold: bool,
}

impl Status {
    /// The status as the pages read it, the program's among them.
    pub(crate) fn drawn(&self) -> Result<ui::View, String> {
        let mut view = ui::status(&self.view)?;
        for (pool, runs) in view.pools.iter_mut().zip(&self.running) {
            pool.running = Some(*runs);
        }
        view.hold = self.hold;
        Ok(view)
    }
}

/// One tab of the chat.
#[derive(Serialize)]
pub(crate) struct Tab {
    name: String,
    waiting: bool,
    repo: Option<String>,
    origin: Option<String>,
    tickets: Option<String>,
}

/// One registered annex.
pub(crate) struct Annex {
    pub(crate) name: String,
    pub(crate) origin: Option<String>,
    pub(crate) view_origin: Option<String>,
    pub(crate) served: bool,
    pub(crate) pinned: Option<String>,
    pub(crate) factories: Vec<String>,
    /// The surfaces its own list puts in the menu.
    pub(crate) menu: Vec<ListedView>,
}

impl App {
    /// The board as `person`, or anybody where it is None, may see it.
    pub(crate) async fn seen(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
    ) -> Result<Seen, SignedOut> {
        let may = self.readable(person).await?;
        Ok(Seen::of(Arc::clone(self), person, may))
    }

    /// The same by what is known now, for a stream that looks each second.
    pub(crate) fn seen_now(self: &Arc<Self>, person: Option<&auth::Person>) -> Seen {
        Seen::of(Arc::clone(self), person, self.readable_now(person))
    }

    /// The board for the workshop's own pages, which show it whole where there
    /// is no sign-in.
    pub(super) async fn seen_here(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
    ) -> Result<Seen, SignedOut> {
        match self.open_to_all() {
            true => Ok(Seen::of(Arc::clone(self), None, Readable::all())),
            false => self.seen(person).await,
        }
    }

    /// The same by what is known now.
    pub(super) fn seen_here_now(self: &Arc<Self>, person: Option<&auth::Person>) -> Seen {
        match self.open_to_all() {
            true => Seen::of(Arc::clone(self), None, Readable::all()),
            false => self.seen_now(person),
        }
    }

    /// Whether an address names a factory `who` may not read.
    pub(super) fn leads_off(&self, who: &Reader, address: &str) -> bool {
        self.names(&who.may, None).lead(address)
    }

    /// The names of every factory, those `status` alone has among them, for
    /// somebody who may read those of `may`.
    fn names(&self, may: &Readable, status: Option<&wire::View>) -> Names {
        let known = lock(&self.board.known).clone();
        let pools = status.iter().flat_map(|s| &s.pools);
        let rows = pools.flat_map(|p| &p.factories).map(|f| f.name.as_str());
        let mut names: BTreeSet<&str> = rows.collect();
        names.extend(known.factories.iter().map(String::as_str));
        names.extend(self.board.tabs.keys().map(String::as_str));
        let names = names.into_iter().flat_map(|name| {
            let both = std::iter::once(name).chain(known.repos.get(name).map(String::as_str));
            let open = may.has(name);
            both.map(move |n| (n.to_lowercase(), open))
        });
        let mut names: Vec<(String, bool)> = names.collect();
        names.sort_by_key(|(name, open)| (std::cmp::Reverse(name.len()), *open));
        Names(names)
    }

    /// Whether some factory takes work from `login`.
    fn works_here(&self, login: &str) -> bool {
        let tickets = self.tickets.get();
        tickets.is_some_and(|t| t.setups.values().any(|s| s.takes_from(login)))
    }
}

impl Seen {
    fn of(app: Arc<App>, person: Option<&auth::Person>, may: Readable) -> Seen {
        let who = Reader::of(person, may);
        let status = app.board.status();
        Seen {
            names: app.names(&who.may, status.as_ref()),
            status,
            works_here: who.may.whole() || who.login.as_deref().is_some_and(|l| app.works_here(l)),
            who,
            app,
        }
    }

    pub(crate) fn may(&self) -> &Readable {
        &self.who.may
    }

    /// Whether there are factories and they may read none of them.
    pub(super) fn none(&self) -> bool {
        let known = lock(&self.app.board.known);
        !self.may().asking
            && !known.factories.is_empty()
            && !known.factories.iter().any(|f| self.may().has(f))
    }

    fn to(&self) -> To {
        To::of(&self.who)
    }

    pub(super) fn login(&self) -> Option<String> {
        self.who.login.clone()
    }

    /// The factories with a chat.
    pub(super) fn tabs(&self) -> Vec<String> {
        let tabs = self.app.board.tabs.keys();
        tabs.filter(|f| self.may().has(f)).cloned().collect()
    }

    /// The moment the pages are drawn at.
    pub(crate) fn at(&self) -> i64 {
        self.app.drawing_at()
    }

    /// `text`, where it names nothing they may not read.
    fn text(&self, text: String) -> String {
        if self.names.tell(&text) {
            NOT_SHOWN.to_owned()
        } else {
            text
        }
    }

    fn maybe(&self, text: Option<String>) -> Option<String> {
        text.map(|t| self.text(t))
    }

    /// The loop's last status; None before the first.
    pub(crate) fn status(&self) -> Option<Status> {
        let wire::View {
            api,
            at,
            pools,
            liveness,
            features,
            lines,
            disk,
            // Nothing that is drawn, and nothing that a page asks for.
            alerts: _,
            skill_repos: _,
            view_lists: _,
            events: _,
            apis: _,
            annexes,
        } = self.status.clone()?;
        let hold = disk.as_ref().is_some_and(|d| d.hold.holding);
        let of = |f: &Option<String>| f.as_deref().is_none_or(|f| self.may().has(f));
        // A pool or an annex that is left with no factory goes. So does one
        // that has none, once anything is left out: it would tell the two
        // apart.
        let mut rows = pools.iter().flat_map(|p| &p.factories).map(|f| &f.name);
        let mut on = annexes.iter().flat_map(|a| &a.factories);
        let has = |f: &String| self.may().has(f);
        let whole = rows.all(has) && on.all(has);
        let mut running = Vec::new();
        let mut seen = Vec::new();
        for pool in pools {
            let wire::Pool {
                name,
                ceiling,
                max_wait,
                factories,
            } = pool;
            let runs = factories.iter().map(|f| u64::from(f.running)).sum();
            let rows = factories.into_iter().filter(|f| self.may().has(&f.name));
            let factories: Vec<_> = rows.map(|f| self.factory(f)).collect();
            if whole || !factories.is_empty() {
                running.push(runs);
                seen.push(wire::Pool {
                    name,
                    ceiling,
                    max_wait,
                    factories,
                });
            }
        }
        let view = wire::View {
            api,
            at,
            pools: seen,
            liveness: liveness
                .into_iter()
                .filter(|p| of(&p.factory))
                .map(|p| {
                    let wire::Part {
                        name,
                        factory,
                        failing_since,
                        why,
                    } = p;
                    wire::Part {
                        name: self.text(name),
                        factory,
                        failing_since,
                        why: self.maybe(why),
                    }
                })
                .collect(),
            alerts: Vec::new(),
            features,
            lines: lines
                .into_iter()
                .filter(|l| self.may().has(&l.factory))
                .map(|l| {
                    let wire::Line {
                        factory,
                        record,
                        problem,
                    } = l;
                    wire::Line {
                        factory,
                        record,
                        problem: self.maybe(problem),
                    }
                })
                .collect(),
            disk: disk.filter(|_| self.works_here).map(|d| {
                let wire::Disk { host, hold } = d;
                let wire::disk::Hold {
                    holding,
                    why,
                    at,
                    stale,
                    fs,
                } = hold;
                let hold = wire::disk::Hold {
                    holding,
                    why: self.text(why),
                    at,
                    stale,
                    fs,
                };
                wire::Disk { host, hold }
            }),
            skill_repos: Vec::new(),
            view_lists: Vec::new(),
            annexes: annexes
                .into_iter()
                .map(|a| self.annex_row(a))
                .filter(|a| whole || !a.factories.is_empty())
                .collect(),
            events: Vec::new(),
            apis: Default::default(),
        };
        let view = match self.to() {
            To::Somebody => nobody::status_in_part(view, |f| self.may().as_anybody(f)),
            To::Nobody => nobody::status(view),
        };
        Some(Status {
            view,
            running,
            hold,
        })
    }

    /// The row of a factory they may read.
    fn factory(&self, f: wire::Factory) -> wire::Factory {
        let wire::Factory {
            name,
            priority,
            tag,
            installed,
            running,
            cycles,
            plan,
            why,
            held,
            passed_over,
            waiting,
            stuck,
            stuck_for,
            blockers,
            problem,
            limit_at,
            // No page draws these.
            hold: _,
            analytics: _,
            versions: _,
            alerts,
            refreshes: _,
            adapter: _,
        } = f;
        let alerts = alerts.into_iter().map(|a| {
            let wire::alerts::Alert {
                kind,
                since,
                text,
                link,
            } = a;
            let link = if self.names.lead(&link) {
                String::new()
            } else {
                link
            };
            wire::alerts::Alert {
                kind,
                since,
                text: self.text(text),
                link,
            }
        });
        wire::Factory {
            name,
            priority,
            tag,
            installed,
            running,
            cycles,
            plan,
            why: self.maybe(why),
            held,
            passed_over,
            waiting,
            stuck,
            stuck_for,
            blockers: blockers.into_iter().map(|b| self.text(b)).collect(),
            problem: self.maybe(problem),
            limit_at,
            hold: None,
            analytics: None,
            versions: None,
            alerts: alerts.collect(),
            refreshes: Default::default(),
            adapter: Default::default(),
        }
    }

    fn annex_row(&self, a: wire::Annex) -> wire::Annex {
        let wire::Annex {
            name,
            factories,
            release,
            reachable,
            view_list_at,
            fault,
            plugins: _,
            plugins_fault: _,
            door_fault: _,
        } = a;
        let has = |f: &String| self.may().has(f);
        wire::Annex {
            name,
            factories: factories.into_iter().filter(has).collect(),
            release,
            reachable,
            view_list_at,
            fault: self.maybe(fault),
            plugins: Vec::new(),
            plugins_fault: None,
            door_fault: None,
        }
    }

    /// What the settings say of the factories.
    pub(crate) fn known(&self) -> Known {
        let Known {
            mut factories,
            mut repos,
            mut endpoints,
        } = lock(&self.app.board.known).clone();
        factories.retain(|f| self.may().has(f));
        repos.retain(|f, _| self.may().has(f));
        if !self.works_here {
            endpoints.clear();
        }
        Known {
            factories,
            repos,
            endpoints,
        }
    }

    /// What millwright did, all that is kept of each factory.
    pub(crate) fn activity(&self) -> ActivityKept {
        let ActivityKept { last, failed } = lock(&self.app.board.activity).clone();
        let last = last.map(|(acts, at)| {
            let acts = acts.into_iter().filter(|a| self.may().has(&a.factory));
            let acts = acts.map(|a| {
                let workshop_sync::Act {
                    seq,
                    at,
                    factory,
                    issue,
                    verb,
                    detail,
                } = a;
                let act = workshop_sync::Act {
                    seq,
                    at,
                    factory,
                    issue,
                    verb: self.text(verb),
                    detail: self.text(detail),
                };
                match To::by_right(&self.who, &act.factory) {
                    To::Somebody => act,
                    To::Nobody => nobody::act(act),
                }
            });
            (acts.collect(), at)
        });
        ActivityKept { last, failed }
    }

    /// `then`, on the panel of the token use as it stands, and when its last
    /// read failed.
    pub(crate) fn usage_view<T>(&self, then: impl FnOnce(&Panel<'_>, Option<Failure>) -> T) -> T {
        self.usage_part(|read| &read.whole, then)
    }

    /// The same for `usage::live_parts` alone, which a stream draws each
    /// second: from the small copy that is kept for it.
    pub(super) fn live_view<T>(&self, then: impl FnOnce(&Panel<'_>, Option<Failure>) -> T) -> T {
        self.usage_part(|read| &read.streams, then)
    }

    fn usage_part<T>(
        &self,
        part: fn(&ui::TokenUse) -> &spent::Usage,
        then: impl FnOnce(&Panel<'_>, Option<Failure>) -> T,
    ) -> T {
        self.app.usage_view(part, |panel, failure| {
            let Panel::Read {
                usage,
                book,
                age,
                failed,
                live,
            } = panel
            else {
                return then(panel, failure);
            };
            let live = live.map(|l| self.live_of(l));
            // Its times were read before.
            let Ok(usage) = spent::Usage::read(self.usage_of(usage.answer())) else {
                return then(&Panel::Unavailable, failure);
            };
            let panel = Panel::Read {
                usage: &usage,
                book: &book_of(book, &usage, live.as_ref()),
                age: *age,
                failed: *failed,
                live: live.as_ref(),
            };
            then(&panel, failure)
        })
    }

    /// The gate's last live line, while it is fresh.
    pub(crate) fn live(&self) -> Option<LiveLine> {
        let line = lock(&self.app.board.usage).live().cloned()?;
        Some(self.live_of(&*self.app.drawn.live(&line)?))
    }

    fn usage_of(&self, a: &spent::Answer) -> spent::Answer {
        let spent::Answer {
            at,
            live_at,
            behind_bytes,
            in_flight,
            last_5m,
            last_60m,
            minutes,
            hours,
            days,
            by_issue,
            unreadable,
            // Its text can come from any line of the records.
            first_error: _,
        } = a;
        let mut by_issue = by_issue.clone();
        by_issue.retain(|f, _| self.may().has(f));
        spent::Answer {
            at: at.clone(),
            live_at: live_at.clone(),
            behind_bytes: *behind_bytes,
            in_flight: in_flight.as_deref().map(|rows| self.rows(rows)),
            last_5m: self.rows(last_5m),
            last_60m: self.rows(last_60m),
            minutes: self.rows(minutes),
            hours: self.rows(hours),
            days: self.rows(days),
            by_issue,
            unreadable: *unreadable,
            first_error: None,
        }
    }

    fn live_of(&self, line: &LiveLine) -> LiveLine {
        let LiveLine {
            at,
            live_at,
            in_flight,
            seconds,
        } = line;
        LiveLine {
            at: at.clone(),
            live_at: live_at.clone(),
            in_flight: in_flight.as_deref().map(|rows| self.rows(rows)),
            seconds: seconds.as_ref().map(|s| {
                let spent::Seconds { end, rows } = s;
                spent::Seconds {
                    end: end.clone(),
                    rows: self.rows(rows),
                }
            }),
        }
    }

    /// `rows`, those of the factories they may not read added up into rows of
    /// no factory and no ticket, for each time, pool and model: one of the
    /// factories' own work, and one of people's local work, whose person is
    /// [`OTHERS`]. The pool is named only where they may read a factory in it.
    fn rows<R: Row>(&self, rows: &[R]) -> Vec<R> {
        #[cfg(test)]
        tests::ROWS.with(|n| n.set(n.get() + rows.len()));
        let (mine, others): (Vec<&R>, Vec<&R>) =
            rows.iter().partition(|r| self.may().has(r.factory()));
        let status = self.status.iter().flat_map(|s| &s.pools);
        let theirs = status.filter(|p| p.factories.iter().any(|f| self.may().has(&f.name)));
        let mut pools: BTreeSet<&str> = theirs.map(|p| p.name.as_str()).collect();
        pools.extend(mine.iter().map(|r| r.pool()));
        let others = others.into_iter();
        let others = nobody::added(others.map(|r| r.nobodys(pools.contains(r.pool()))));
        let out: Vec<R> = mine.into_iter().cloned().chain(others).collect();
        match self.to() {
            To::Somebody => {
                let (anybodys, own): (Vec<R>, Vec<R>) = out
                    .into_iter()
                    .partition(|r| self.may().as_anybody(r.factory()));
                own.into_iter().chain(nobody::rows(&anybodys)).collect()
            }
            To::Nobody => nobody::rows(&out),
        }
    }

    /// The tabs of the chat, each with what waits in it, its site and where
    /// its tickets link; the last two are null without a sign-in, and the
    /// last also without ticket pages (#2098).
    pub(crate) fn factories(&self) -> Result<Vec<Tab>, String> {
        let app = &self.app;
        let tabs = app.board.tabs.keys().filter(|f| self.may().has(f));
        tabs.map(|f| {
            Ok(Tab {
                name: f.clone(),
                waiting: app.store.waits_for_admin(f)?,
                repo: lock(&app.board.known).repos.get(f).cloned(),
                origin: app.factory_origin(f),
                tickets: app.shell_ticket_base(f),
            })
        })
        .collect()
    }

    /// Every annex the settings register, in the registry's order. The pins
    /// are read once, so they are all of the same settings.
    pub(crate) fn annexes(&self) -> Vec<Annex> {
        let app = &self.app;
        let views = app.view_annexes.get();
        let mut pins = views.map(|(_, pins)| pins.all()).unwrap_or_default();
        let mut kept: std::collections::BTreeMap<_, _> =
            app.view_lists.fresh(net::now()).into_iter().collect();
        let menu = |v: &ListedView| {
            let drawn = v.place.kind == PlaceKind::Menu && v.source.kind == SourceKind::Surface;
            drawn && !self.names.lead(&v.source.path)
        };
        let annexes = app.view_lists.annexes().iter().map(|a| Annex {
            name: a.name.clone(),
            origin: a.origin.clone(),
            view_origin: app.view_site(&a.name),
            served: views.is_some_and(|(on, _)| on.contains(&a.name)),
            pinned: pins.remove(&a.name),
            factories: app
                .annex_factories(&a.name)
                .into_iter()
                .filter(|f| self.may().has(f))
                .map(str::to_owned)
                .collect(),
            menu: kept
                .remove(&a.name)
                .into_iter()
                .flat_map(|read| read.list.views)
                .filter(menu)
                .collect(),
        });
        annexes.collect()
    }

    pub(super) fn landing_site(&self) -> Option<String> {
        self.app.landing_site()
    }

    /// The pages that the rows of the factories link: Obeya's room, its view in
    /// industry's own shell.
    pub(super) fn rooms(&self) -> Vec<ui::AnnexPage> {
        vec![ui::AnnexPage {
            name: settings::view::annex::NAME.to_owned(),
            url: super::view_page::room_of("{factory}"),
            factories: self.app.obeya_rooms(&self.who),
        }]
    }

    /// The shell's bar of the landing page.
    pub(super) fn bar(&self) -> super::pages::Shell {
        self.app.shell_bar("/", &self.who, "")
    }

    /// What `/usage.json` answers: when the gate's answer was made and how
    /// long ago it was read, and the panel drawn from it, which the page
    /// swaps in, and no row.
    pub(super) fn usage_json(&self) -> impl Serialize + use<> {
        self.usage_view(|view, _| {
            let mut out = serde_json::Map::new();
            let mut read = None;
            if let Panel::Read { usage, age, .. } = view {
                let a = usage.answer();
                out.insert("at".to_owned(), json!(a.at));
                out.insert("live_at".to_owned(), json!(a.live_at));
                out.insert("behind_bytes".to_owned(), json!(a.behind_bytes));
                out.insert("unreadable".to_owned(), json!(a.unreadable));
                read = Some(age);
            }
            out.insert("age_seconds".to_owned(), json!(read));
            out.insert("panel".to_owned(), json!(ui::usage::body(view)));
            Value::Object(out)
        })
    }
}

/// The name and the repository of each factory, in small letters, and whether
/// somebody may read it: the longest first, as one may stand in another.
struct Names(Vec<(String, bool)>);

impl Names {
    /// Whether `text` names a factory, or a repository, they may not read.
    fn tell(&self, text: &str) -> bool {
        let mut text = text.to_lowercase();
        for (name, open) in &self.0 {
            if *open {
                text = without(&text, name);
            } else if at_word(&text, name).is_some() {
                return true;
            }
        }
        false
    }

    /// Whether an address names one, written plainly or encoded.
    fn lead(&self, address: &str) -> bool {
        let mut address = address.to_owned();
        for _ in 0..3 {
            if self.tell(&address) {
                return true;
            }
            match decode_once(&address) {
                Some(plain) if plain != address => address = plain,
                Some(_) => return false,
                // Nobody knows where it leads.
                None => return true,
            }
        }
        true
    }
}

/// Where `name` stands in `text` as a word of its own.
fn at_word(text: &str, name: &str) -> Option<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut found = text.match_indices(name).map(|(at, _)| at);
    found.find(|&at| {
        let (before, after) = (&text[..at], &text[at + name.len()..]);
        !name.is_empty() && !before.ends_with(part) && !after.starts_with(part)
    })
}

/// `text` with each `name` that stands in it as a word taken out.
fn without(text: &str, name: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = at_word(rest, name) {
        out.push_str(&rest[..at]);
        // No word, and the end of one.
        out.push('\n');
        rest = &rest[at + name.len()..];
    }
    out.push_str(rest);
    out
}

/// `book` with the models that stand in `usage` or in `live`, as somebody may see
/// them. It keeps some that are used no more, and those are nobody's to know. Each
/// that is left keeps its place, so a gap says that there was another.
fn book_of(book: &Book, usage: &spent::Answer, live: Option<&LiveLine>) -> Book {
    let groups = [&usage.minutes, &usage.hours, &usage.days];
    let groups = groups.into_iter().flatten().map(|r| &r.model);
    let flows = [&usage.last_5m, &usage.last_60m];
    let flows = flows.into_iter().flatten().map(|r| &r.model);
    let flights = [
        usage.in_flight.as_ref(),
        live.and_then(|l| l.in_flight.as_ref()),
    ];
    let flights = flights.into_iter().flatten().flatten().map(|r| &r.model);
    let seconds = live.and_then(|l| l.seconds.as_ref());
    let seconds = seconds.into_iter().flat_map(|s| &s.rows).map(|r| &r.model);
    let named: BTreeSet<&String> = groups.chain(flows).chain(flights).chain(seconds).collect();
    book.clone().map(|held| held.filter(|m| named.contains(m)))
}

/// The person of a summed row: a total names nobody, and says whether it is a
/// person's local work.
fn others(person: &str) -> String {
    match person {
        "" | spent::NO_PERSON => spent::NO_PERSON.to_owned(),
        _ => OTHERS.to_owned(),
    }
}

/// A row of the token use.
pub(super) trait Row: Clone {
    type Key: Eq + std::hash::Hash;
    fn factory(&self) -> &str;
    fn pool(&self) -> &str;
    fn person(&self) -> &str;
    /// The same, `person`'s.
    fn by(&self, person: &str) -> Self;
    /// The same with no factory and no ticket, [`OTHERS`] for its person, and
    /// with its pool's name where that is `named`.
    fn nobodys(&self, named: bool) -> Self;
    /// What rows that are added up have in common.
    fn key(&self) -> Self::Key;
    fn add(&mut self, other: &Self);
}

fn sums(into: &mut [&mut u64], from: &[u64]) {
    for (into, from) in into.iter_mut().zip(from) {
        **into = into.saturating_add(*from);
    }
}

/// A [`Row`]: the fields that are the key, those that name whose it was, and
/// those that are added up. One that is not named here does not compile.
macro_rules! row {
    ($row:ident, [$($key:ident),*], [$($whose:ident = $nobody:expr),*], [$($sum:ident),*]) => {
        impl Row for $row {
            type Key = (String, String, $(row!(@key $key),)* $(row!(@whose $whose),)*);
            fn factory(&self) -> &str {
                &self.factory
            }
            fn pool(&self) -> &str {
                &self.pool
            }
            fn person(&self) -> &str {
                &self.person
            }
            fn by(&self, person: &str) -> Self {
                let mut row = self.clone();
                row.person = person.to_owned();
                row
            }
            fn nobodys(&self, named: bool) -> Self {
                let $row { factory: _, person, $($key,)* $($whose: _,)* $($sum),* } = self;
                let mut row = $row {
                    factory: String::new(),
                    person: others(person),
                    $($key: $key.clone(),)*
                    $($whose: $nobody,)*
                    $($sum: *$sum),*
                };
                if !named {
                    row.pool = String::new();
                }
                row
            }
            fn key(&self) -> Self::Key {
                (
                    self.factory.clone(),
                    self.person.clone(),
                    $(self.$key.clone(),)*
                    $(self.$whose,)*
                )
            }
            fn add(&mut self, other: &Self) {
                sums(&mut [$(&mut self.$sum),*], &[$(other.$sum),*]);
            }
        }
    };
    (@key $key:ident) => { String };
    (@whose issue) => { Option<u64> };
}

row!(
    Group,
    [at, pool, model],
    [issue = None],
    [requests, unknown, input, output, cached, timed, rate_sum]
);
row!(
    Flow,
    [pool, model],
    [],
    [requests, unknown, input, output, cached, timed, rate_sum]
);
row!(Flight, [pool, model], [], [requests]);

impl Row for SecondsRow {
    type Key = (String, String, String, String);
    fn factory(&self) -> &str {
        &self.factory
    }
    fn pool(&self) -> &str {
        &self.pool
    }
    fn person(&self) -> &str {
        &self.person
    }
    fn by(&self, person: &str) -> SecondsRow {
        let person = person.to_owned();
        SecondsRow {
            person,
            ..self.clone()
        }
    }
    fn nobodys(&self, named: bool) -> SecondsRow {
        let SecondsRow {
            factory: _,
            person,
            pool,
            model,
            tokens,
        } = self;
        SecondsRow {
            factory: String::new(),
            person: others(person),
            pool: if named { pool.clone() } else { String::new() },
            model: model.clone(),
            tokens: tokens.clone(),
        }
    }
    fn key(&self) -> Self::Key {
        let SecondsRow {
            factory,
            person,
            pool,
            model,
            ..
        } = self;
        let clone = String::clone;
        (clone(factory), clone(person), clone(pool), clone(model))
    }
    fn add(&mut self, other: &SecondsRow) {
        for (into, from) in self.tokens.iter_mut().zip(&other.tokens) {
            *into = into.saturating_add(*from);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;

    use http_body_util::BodyExt;
    use tokio::sync::broadcast;
    use workshop_sync::{Board, FailureKind, Store};

    use super::*;
    use crate::ui::usage::live_parts;

    thread_local! {
        /// The rows that [`Seen::rows`] was handed on this thread.
        pub(super) static ROWS: Cell<usize> = const { Cell::new(0) };
    }

    /// How many rows `then` had looked at.
    fn rows_in<T>(then: impl FnOnce() -> T) -> (usize, T) {
        let before = ROWS.get();
        let made = then();
        (ROWS.get() - before, made)
    }

    fn app() -> (testing::TestDir, Arc<App>) {
        let dir = testing::TestDir::new("seen");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let app = App::new(store, broadcast::channel(4).0, Vec::new());
        app.draw_at(net::now());
        (dir, app)
    }

    const FACTORIES: &[&str] = &["acme-api", "acme-docs", "acme-web", "", "millwright"];
    /// More than there are colours.
    const MODELS: &[&str] = &["m1", "m2", "m3", "m4", "m5", "m6", "m7", "m8", "<m9>", "-"];
    const PEOPLE: &[&str] = &["-", "", "person-1", "person-2"];
    const POOLS: &[&str] = &["main", "side"];

    /// Boards made by a fixed seed, so the law reads the same ones each run.
    struct Boards(u64);

    impl Boards {
        fn below(&mut self, n: usize) -> usize {
            // xorshift64*
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) % n as u64) as usize
        }

        fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
            of[self.below(of.len())]
        }

        /// Up to `most` rows of `models`, each made by `row` of its factory,
        /// person, pool and model.
        fn rows<T>(
            &mut self,
            most: usize,
            models: &[&str],
            mut row: impl FnMut(&mut Boards, [String; 4]) -> T,
        ) -> Vec<T> {
            (0..self.below(most + 1))
                .map(|_| {
                    let whose = [FACTORIES, PEOPLE, POOLS, models];
                    let whose = whose.map(|of| self.one(of).to_owned());
                    row(self, whose)
                })
                .collect()
        }

        fn flow(&mut self, [factory, person, pool, model]: [String; 4]) -> wire::Flow {
            // Some have no speed, and some a count that is out of all bounds.
            let timed = self.below(3) as u64;
            let big = [1, 1, 1, u64::MAX / 2][self.below(4)];
            wire::Flow {
                factory,
                person,
                pool,
                model,
                requests: self.below(9) as u64,
                unknown: self.below(2) as u64,
                input: (self.below(5000) as u64).saturating_mul(big),
                output: (self.below(5000) as u64).saturating_mul(big),
                cached: self.below(50) as u64,
                timed,
                rate_sum: timed * self.below(90_000) as u64,
            }
        }

        fn group(&mut self, at: String, whose: [String; 4]) -> wire::Group {
            let flow = self.flow(whose);
            wire::Group {
                at,
                factory: flow.factory,
                person: flow.person,
                issue: None,
                pool: flow.pool,
                model: flow.model,
                requests: flow.requests,
                unknown: flow.unknown,
                input: flow.input,
                output: flow.output,
                cached: flow.cached,
                timed: flow.timed,
                rate_sum: flow.rate_sum,
            }
        }

        fn flights(&mut self) -> Option<Vec<wire::Flight>> {
            let known = self.below(5) > 0;
            known.then(|| {
                self.rows(12, MODELS, |b, [factory, person, pool, model]| {
                    let requests = b.below(40) as u64;
                    wire::Flight {
                        factory,
                        person,
                        pool,
                        model,
                        requests,
                    }
                })
            })
        }

        fn at(&mut self, second: bool) -> String {
            let (h, m, s) = (self.below(24), self.below(60), self.below(60));
            match second {
                true => format!("2026-11-03T{h:02}:{m:02}:{s:02}Z"),
                false => format!("2026-11-03T{h:02}"),
            }
        }

        fn answer(&mut self) -> wire::Answer {
            // Some models have nothing in the last five minutes.
            let lately = self.below(MODELS.len());
            let lately = &MODELS[lately..];
            wire::Answer {
                at: self.at(true),
                live_at: None,
                behind_bytes: self.below(2) as u64 * 100,
                in_flight: self.flights(),
                last_5m: self.rows(8, lately, Boards::flow),
                last_60m: self.rows(8, MODELS, Boards::flow),
                minutes: self.rows(20, MODELS, |b, w| b.group("2026-11-03T12:01".into(), w)),
                hours: self.rows(60, MODELS, |b, w| {
                    let at = b.at(false);
                    b.group(at, w)
                }),
                days: self.rows(20, MODELS, |b, w| b.group("2026-11-02".into(), w)),
                by_issue: BTreeMap::new(),
                unreadable: self.below(3) as u64,
                first_error: None,
            }
        }

        fn line(&mut self) -> wire::LiveLine {
            let seconds = match self.below(2) {
                0 => Value::Null,
                _ => json!({
                    "end": self.at(true),
                    "rows": self.rows(9, MODELS, |b, [factory, person, pool, model]| {
                        let tokens = vec![b.below(400); spent::LIVE_SECONDS];
                        json!({"factory": factory, "person": person, "pool": pool,
                            "model": model, "tokens": tokens})
                    }),
                }),
            };
            let line = json!({
                "at": self.at(true), "live_at": null,
                "in_flight": self.flights(), "seconds": seconds,
            });
            serde_json::from_value(line).unwrap()
        }

        /// One of what can happen to the token use on `app`.
        fn step(&mut self, app: &App) {
            let board: &Board = app.board();
            let at = net::now() - self.below(500) as i64;
            match self.below(10) {
                0 => {
                    let kind = FailureKind::NoAnswer;
                    board.usage_failed(Failure { kind, at });
                }
                1 => {
                    let mut bad = self.answer();
                    bad.at = "no time".to_owned();
                    assert!(app.set_usage(bad, at).is_err());
                }
                // Too old to draw.
                2 => board.set_live(self.line(), net::now() - 1000),
                3 | 4 => board.set_live(self.line(), net::now()),
                _ => app.set_usage(self.answer(), at).unwrap(),
            }
        }
    }

    /// Who looks: whoever may read all, some, one or none, and those of whom it
    /// is still asked.
    fn readers() -> Vec<(&'static str, Option<auth::Person>, Readable)> {
        let person = || {
            let (login, id) = ("person-1".to_owned(), "7".to_owned());
            Some(auth::Person::signed_in(
                login,
                id,
                "made-up".into(),
                i64::MAX,
            ))
        };
        vec![
            ("all", None, Readable::all()),
            ("some", person(), Readable::of(&FACTORIES[..2], false)),
            ("one", person(), Readable::of(&FACTORIES[2..3], false)),
            ("some asked", person(), Readable::of(&FACTORIES[..1], true)),
            ("none", person(), Readable::default()),
            ("all asked", person(), Readable::of(&[], true)),
            ("a visitor", None, Readable::default()),
        ]
    }

    /// What a view says beside its numbers.
    fn told(panel: &Panel<'_>, failure: Option<Failure>) -> String {
        let failure = failure.map(|f| f.at);
        match panel {
            Panel::Unread => format!("unread {failure:?}"),
            Panel::Unavailable => format!("unavailable {failure:?}"),
            Panel::Read {
                usage, age, failed, ..
            } => format!("{} {age} {failed} {failure:?}", usage.at),
        }
    }

    /// The live block is the same from the small copy as from the whole
    /// answer, for every reader and after everything that can happen to it.
    #[test]
    fn a_stream_draws_the_live_block_that_the_whole_answer_gives() {
        let mut met: BTreeMap<&str, usize> = BTreeMap::new();
        for seed in 1..=20 {
            let mut boards = Boards(seed * 7919);
            let (_dir, app) = app();
            for step in 0..12 {
                for (who, person, may) in readers() {
                    let seen = Seen::of(Arc::clone(&app), person.as_ref(), may);
                    let draw = |panel: &Panel<'_>, f| (told(panel, f), live_parts(panel));
                    let whole = seen.usage_view(draw);
                    let small = seen.live_view(draw);
                    assert_eq!(small, whole, "seed {seed}, step {step}: {who}");
                    let mut meet =
                        |what, is: bool| *met.entry(what).or_default() += usize::from(is);
                    seen.usage_view(|panel, _| match panel {
                        Panel::Read {
                            usage,
                            live,
                            failed,
                            ..
                        } => {
                            let flights = live.and_then(|l| l.in_flight.as_ref());
                            let flights = flights.or(usage.in_flight.as_ref());
                            let from_hours = flights.into_iter().flatten().any(|f| {
                                let speed = |timed: u64, model: &str| timed > 0 && model == f.model;
                                f.requests > 0
                                    && !usage.last_5m.iter().any(|r| speed(r.timed, &r.model))
                                    && usage.hours.iter().any(|r| speed(r.timed, &r.model))
                            });
                            meet("a speed of the hours", from_hours);
                            meet("a live line", live.is_some());
                            meet("seconds", live.is_some_and(|l| l.seconds.is_some()));
                            meet("a failed read after a good one", *failed);
                        }
                        Panel::Unread => meet("nothing read", true),
                        Panel::Unavailable => meet("never read", true),
                    });
                }
                boards.step(&app);
            }
        }
        assert_eq!(met.len(), 6, "{met:?}");
        assert!(met.values().all(|n| *n >= 20), "{met:?}");
    }

    /// A model that only factories of others use has its count and its speed
    /// for everybody, as on the whole panel, and no name of a factory, a person
    /// or a pool goes with it.
    #[test]
    fn a_stream_s_copy_names_nobody() {
        let (_dir, app) = app();
        let row = |more: Value| {
            let mut row = json!({"factory": "acme-web", "person": "person-2", "pool": "side",
                "model": "m1"});
            row.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            row
        };
        let hour = |rate_sum: u64| {
            row(
                json!({"at": "2026-11-03T12", "requests": 1, "unknown": 0, "input": 1,
                "output": 1, "cached": 0, "timed": 1, "rate_sum": rate_sum}),
            )
        };
        let answer = json!({
            "at": "2026-11-03T12:00:00Z", "live_at": null, "behind_bytes": 0,
            "in_flight": [row(json!({"requests": 2}))], "last_5m": [],
            "hours": [hour(10_000), hour(30_000)], "days": [], "unreadable": 0,
            "first_error": null,
        });
        app.set_usage(serde_json::from_value(answer).unwrap(), net::now())
            .unwrap();
        for (who, person, may) in readers() {
            let reads = may.has("acme-web");
            let seen = Seen::of(Arc::clone(&app), person.as_ref(), may);
            seen.live_view(|panel, _| {
                let (flights, _) = live_parts(panel).unwrap();
                assert!(flights.contains("≈ 40 tok/s"), "{who}: {flights}");
                let Panel::Read { usage, .. } = panel else {
                    panic!("{who}: it was read");
                };
                assert_eq!(usage.hours.len(), 1, "{who}");
                let held = json!(usage.answer()).to_string();
                for name in ["acme-web", "person-2", "side"] {
                    assert_eq!(held.contains(name), reads, "{who}: {name}: {held}");
                }
                assert!(!json!(usage.hours).to_string().contains("acme-web"));
            });
        }
    }

    /// The landing page's stream looks at the few rows that it draws, however
    /// long the lists of the hours, the days and the minutes are.
    #[tokio::test]
    async fn a_stream_leaves_the_long_lists_alone() {
        let (_dir, app) = app();
        let mut boards = Boards(5);
        let mut answer = boards.answer();
        while answer.hours.len() < 20 || answer.in_flight.is_none() {
            answer = boards.answer();
        }
        let short = answer.in_flight.iter().flatten().count() + answer.last_5m.len();
        answer.hours = vec![answer.hours; 100].concat();
        app.set_usage(answer, net::now()).unwrap();
        let seen = app.seen_here(None).await.ok().unwrap();
        let (all, whole) = rows_in(|| seen.usage_view(|panel, _| live_parts(panel)));
        assert!(all > 2000, "{all}");

        let before = ROWS.get();
        let ask = super::super::AxumRequest::new(axum::body::Body::empty());
        let answer = super::super::h_landing_live(axum::extract::State(Arc::clone(&app)), ask);
        let mut body = answer.await.into_body();
        let first = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(first, super::super::second(whole.unwrap()));
        let looked = ROWS.get() - before;
        assert!(looked > 0, "the stream is drawn on this thread");
        assert!(looked <= short + MODELS.len(), "{looked} rows");
    }

    /// Whoever draws the token use holds up nobody who reads or sets it.
    #[test]
    fn a_drawing_does_not_hold_the_board() {
        let (_dir, app) = app();
        let mut boards = Boards(3);
        app.set_usage(boards.answer(), net::now()).unwrap();
        app.board().set_live(boards.line(), net::now());
        let free = || app.board.usage.try_lock().is_ok();
        let seen = Seen::of(Arc::clone(&app), None, Readable::all());
        assert!(seen.usage_view(|_, _| free()));
        assert!(seen.live_view(|_, _| free()));
        assert!(app.factory_view("acme-web", To::Nobody, |_| free()));
    }
}
