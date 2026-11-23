//! The dispatcher, in the manner of Symfony's EventDispatcher: listeners
//! registered at a program's wiring, called in order in the raiser's thread,
//! and a listener's answer that stops the later ones.
//!
//! There is no global dispatcher and no registration after `build`. A
//! listener gets the payload or the envelope read only, and has no handle on
//! the dispatcher; a raise inside a raise is refused all the same, as a
//! fault. A listener's failure or panic is a fault for the raiser to log,
//! and the next listener is called: a raise never fails the raiser.

use std::cell::Cell;
use std::cmp::Reverse;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::{Envelope, Event, Name, Payload, rfc3339};

/// A listener's answer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Heard {
    /// Go on to the next listener.
    Go,
    /// Call no later listener for this raise. It never undoes the fact and
    /// never reaches the raiser.
    Stop,
    /// The listener failed; the next one is called.
    Failed(String),
}

/// A listener that failed or panicked, and why.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fault {
    pub listener: &'static str,
    pub why: String,
}

/// What a raise did: the listener that stopped it, if any, and the faults.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Raised {
    pub stopped_by: Option<&'static str>,
    pub faults: Vec<Fault>,
}

/// The id of the log listener, which runs first, at `i16::MAX`, so a stop
/// never hides an event from the log.
pub const LOG: &str = "log";

type Listen = Box<dyn Fn(&Envelope) -> Heard + Send + Sync>;

struct Listener {
    id: &'static str,
    priority: i16,
    /// None listens to every name.
    name: Option<Name>,
    listen: Listen,
}

/// The listeners, by name and priority, before the dispatcher is built.
#[derive(Default)]
pub struct Builder {
    listeners: Vec<Listener>,
}

impl Builder {
    pub fn new() -> Self {
        Builder::default()
    }

    /// Listen to `P`'s name. A higher priority runs first; equal priorities
    /// run in the order registered. `i16::MAX` is the log's: a listener
    /// asking for it gets one less.
    pub fn on<P: Payload>(
        &mut self,
        listener: &'static str,
        priority: i16,
        f: impl Fn(&P) -> Heard + Send + Sync + 'static,
    ) -> &mut Self {
        self.push(
            listener,
            reserved(priority),
            Some(P::NAME),
            Box::new(move |e: &Envelope| P::peek(&e.event).map_or(Heard::Go, &f)),
        )
    }

    /// Listen to every name, for the bridges that take every event as JSON.
    pub fn on_any(
        &mut self,
        listener: &'static str,
        priority: i16,
        f: impl Fn(&Envelope) -> Heard + Send + Sync + 'static,
    ) -> &mut Self {
        self.push(listener, reserved(priority), None, Box::new(f))
    }

    /// The log listener: one line per event, written by `write`, before any
    /// other listener.
    pub fn log(&mut self, write: impl Fn(&str) + Send + Sync + 'static) -> &mut Self {
        self.push(
            LOG,
            i16::MAX,
            None,
            Box::new(move |e: &Envelope| {
                write(&line(e));
                Heard::Go
            }),
        )
    }

    fn push(
        &mut self,
        id: &'static str,
        priority: i16,
        name: Option<Name>,
        listen: Listen,
    ) -> &mut Self {
        self.listeners.push(Listener {
            id,
            priority,
            name,
            listen,
        });
        self
    }

    pub fn build(mut self) -> Dispatcher {
        // A stable sort keeps the order of registration within a priority.
        self.listeners.sort_by_key(|l| Reverse(l.priority));
        Dispatcher {
            listeners: self.listeners,
        }
    }
}

/// `i16::MAX` is the log listener's alone.
fn reserved(priority: i16) -> i16 {
    priority.min(i16::MAX - 1)
}

thread_local! {
    /// Whether this thread is inside a raise, so a raise inside a raise is
    /// refused.
    static RAISING: Cell<bool> = const { Cell::new(false) };
}

/// Built once at a program's wiring, then read only.
pub struct Dispatcher {
    listeners: Vec<Listener>,
}

impl Dispatcher {
    /// Call the listeners of `p`'s name in order until one stops it. The
    /// envelope has no source.
    pub fn raise<P: Payload>(&self, p: P) -> Raised {
        self.raise_envelope(&Envelope::new(p))
    }

    /// Call the listeners of `e`'s name, and those of every name, in order
    /// until one stops it.
    pub fn raise_envelope(&self, e: &Envelope) -> Raised {
        let mut raised = Raised::default();
        if RAISING.with(|r| r.replace(true)) {
            raised.faults.push(Fault {
                listener: "dispatcher",
                why: format!(
                    "{} raised inside a raise; no listener called",
                    e.event.name().as_str()
                ),
            });
            return raised;
        }
        let name = e.event.name();
        for l in &self.listeners {
            if l.name.is_some_and(|n| n != name) {
                continue;
            }
            match catch_unwind(AssertUnwindSafe(|| (l.listen)(e))) {
                Ok(Heard::Go) => {}
                Ok(Heard::Stop) => {
                    raised.stopped_by = Some(l.id);
                    break;
                }
                Ok(Heard::Failed(why)) => raised.faults.push(Fault {
                    listener: l.id,
                    why,
                }),
                Err(panic) => raised.faults.push(Fault {
                    listener: l.id,
                    why: panic_text(panic.as_ref()),
                }),
            }
        }
        RAISING.with(|r| r.set(false));
        raised
    }
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    let said = panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_owned());
    format!("panicked: {said}")
}

/// The log's line of an envelope: its source when it has one, its name, key
/// and time.
pub fn line(e: &Envelope) -> String {
    let name = e.event.name().as_str();
    let at = rfc3339::text(e.at).unwrap_or_default();
    match &e.source {
        Some(s) => format!("{}: event {name} {} at {at}", s.as_str(), e.key.as_str()),
        None => format!("event {name} {} at {at}", e.key.as_str()),
    }
}

/// The event's identity as a stream of many factories writes it,
/// `<source> <name> <key>` (tehas's events spec, "The front end"): a key is
/// unique only within its name and its factory. None without a source, and
/// for an unknown event.
pub fn id(e: &Envelope) -> Option<String> {
    let source = e.source.as_ref()?;
    let name = e.event.name();
    (name != Name::Unknown)
        .then(|| format!("{} {} {}", source.as_str(), name.as_str(), e.key.as_str()))
}

/// The notify envelope of `event`, as [`Envelope::new`] makes it of its
/// payload; none for an unknown one.
pub fn envelope(event: Event) -> Option<Envelope> {
    Some(match event {
        Event::CycleStarted(p) => Envelope::new(p),
        Event::CycleParked(p) => Envelope::new(p),
        Event::QuestionAsked(p) => Envelope::new(p),
        Event::CycleEnded(p) => Envelope::new(p),
        Event::ChangeOffered(p) => Envelope::new(p),
        Event::FactoryLimitChanged(p) => Envelope::new(p),
        Event::TicketActed(p) => Envelope::new(p),
        Event::TicketClosed(p) => Envelope::new(p),
        Event::ChangeMerged(p) => Envelope::new(p),
        _ => return None,
    })
}
