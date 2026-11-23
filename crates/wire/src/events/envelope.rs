//! What industry does with tehas's envelopes beyond raising them: the log's
//! line, a stream's id, and the envelope of an event the witness found.

use super::{Envelope, Event, Name};

/// The log's line of an envelope, as tehas's events spec writes it ("The
/// dispatcher"): `event ` and the envelope as compact JSON, or `event
/// <name> <key>` when it cannot be written.
pub fn line(e: &Envelope) -> String {
    match serde_json::to_string(e) {
        Ok(json) => format!("event {json}"),
        Err(_) => format!("event {} {}", e.event.name().as_str(), e.key.as_str()),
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
