//! Who is looking at a factory's chat, and who is at its controls (spec,
//! "Shared, with one person at the controls").
//!
//! Pure: the clock comes in as seconds. A viewer is a browser window as one
//! person has it ([`Window`]).

use std::collections::BTreeMap;

use crate::Person;

/// A browser window of a person: by the random id its page makes, which is not
/// a secret and proves nothing, and by the account of who is signed in, or their
/// login where its number is not known. Whoever signs in after somebody else in
/// the same window is another viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window(String);

impl Window {
    /// The window `id` of `person`, or of nobody.
    pub fn of(id: &str, person: Option<&Person>) -> Window {
        // No id has a space, so no two of these are the same by chance.
        Window(match person.map(|p| (p.account(), &p.login)) {
            None => id.to_owned(),
            Some(("", login)) => format!("{id} login {}", login.to_ascii_lowercase()),
            Some((number, _)) => format!("{id} account {number}"),
        })
    }

    /// What a [`Presence`] knows it by.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A holder whose window has been gone this long holds nothing.
pub const GONE: i64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// The act may go ahead; `took` when it took free control.
    Ok { took: bool },
    /// Someone else has control.
    Locked { holder: String },
}

#[derive(Debug)]
struct Viewer {
    name: String,
    /// Open streams. A window that reconnects may hold two for a moment.
    streams: u32,
    /// When its last stream closed, or when it acted without one.
    left: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Presence {
    viewers: BTreeMap<String, Viewer>,
    named: u32,
    holder: Option<String>,
}

impl Presence {
    pub fn new() -> Presence {
        Presence::default()
    }

    /// The viewer, named when it is new. One that acts without a stream
    /// counts as gone from then, so its control lapses as a gone holder's.
    fn viewer(&mut self, viewer: &str, now: i64) -> &mut Viewer {
        let named = &mut self.named;
        self.viewers.entry(viewer.to_owned()).or_insert_with(|| {
            *named += 1;
            Viewer {
                name: format!("Viewer {named}"),
                streams: 0,
                left: Some(now),
            }
        })
    }

    /// A window opened the stream: its name.
    pub fn join(&mut self, viewer: &str, now: i64) -> String {
        let v = self.viewer(viewer, now);
        v.streams += 1;
        v.left = None;
        v.name.clone()
    }

    /// One of its streams closed.
    pub fn leave(&mut self, viewer: &str, now: i64) {
        if let Some(v) = self.viewers.get_mut(viewer)
            && v.streams > 0
        {
            v.streams -= 1;
            if v.streams == 0 {
                v.left = Some(now);
            }
        }
    }

    /// Windows with a stream open.
    pub fn here(&self, _now: i64) -> u32 {
        let n = self.viewers.values().filter(|v| v.streams > 0).count();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// The id of the viewer with control, if its control still holds.
    fn holding(&self, now: i64) -> Option<&str> {
        let id = self.holder.as_deref()?;
        let v = self.viewers.get(id)?;
        match v.left {
            Some(left) if v.streams == 0 && now - left > GONE => None,
            _ => Some(id),
        }
    }

    /// Who has control.
    pub fn holder(&self, now: i64) -> Option<String> {
        self.holding(now).map(|id| self.viewers[id].name.clone())
    }

    /// A message or a move from `viewer`.
    pub fn act(&mut self, viewer: &str, now: i64) -> Act {
        self.viewer(viewer, now);
        match self.holding(now) {
            Some(id) if id == viewer => Act::Ok { took: false },
            Some(id) => Act::Locked {
                holder: self.viewers[id].name.clone(),
            },
            None => {
                self.holder = Some(viewer.to_owned());
                Act::Ok { took: true }
            }
        }
    }

    /// Control taken by force: the name of the one who lost it, if anyone
    /// else had it.
    pub fn take(&mut self, viewer: &str, now: i64) -> Option<String> {
        self.viewer(viewer, now);
        let lost = self
            .holding(now)
            .filter(|id| *id != viewer)
            .map(|id| self.viewers[id].name.clone());
        self.holder = Some(viewer.to_owned());
        lost
    }

    /// `viewer`'s name, if it has one.
    pub fn name(&self, viewer: &str) -> Option<String> {
        self.viewers.get(viewer).map(|v| v.name.clone())
    }
}
