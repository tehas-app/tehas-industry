//! Industry's events (docs/specs/2026-11-23-industry-events.md): the facts
//! industry learns from its polls of the factory API, named in the ports'
//! words, typed, and raised through a small in-process dispatcher.
//!
//! The events are tehas's own, `tehas_ports::events` (its
//! `docs/specs/2026-11-22-events.md`), vendored with the ports: their names,
//! payloads, keys and envelopes have one owner. Industry keeps what is its
//! own: the witness, which reads them from its polls, and the log's line and
//! a stream's id of an envelope. tehas-ports' dispatcher raises an envelope
//! with its `source`, the factory's name. The words are
//! the spec's:
//!
//! - **event**: a fact, recorded once, named and typed;
//! - **notify event**: the `after` side, raised after the fact, nothing waits;
//! - **gate**: the `before` side, where the act waits for an answer. Industry
//!   raises none;
//! - **payload**: the event's typed data, one type per name;
//! - **envelope**: `api`, `event`, `when`, `key`, `at`, the payload as `data`,
//!   and `source`, the factory's name, which industry sets;
//! - **key**: the event's identity within its name, made from the fact, its
//!   parts joined with `@`;
//! - **witness**: the read that shows the fact after it happened;
//! - **listener**: a function registered for one name, or for every name,
//!   with a priority;
//! - **stop**: a listener's answer that the later listeners are not called;
//! - **cycle id**: `<blueprint>-<attempt>`, such as `12-3`;
//! - **end**: the closed word a cycle ended with.
//!
//! Each event's name is written as a string in tehas-ports and nowhere in
//! industry (`event-names` in .tehas/architecture.toml). Code names
//! [`Name::CycleEnded`].

mod envelope;
mod witness;

pub use envelope::{envelope, id, line};
pub use tehas_ports::events::{
    API, Builder, CycleEnded, CycleId, CycleParked, CycleStarted, Dispatcher, End, Envelope, Event,
    Fault, Heard, How, Key, LOG, LimitChanged, LimitState, Name, Payload, QuestionAsked,
    QuestionChoice, QuestionNo, Raised, Refused, RunnerWord, Source, Stop, When, rfc3339,
};
pub use tehas_ports::{At, BlueprintNo, ChangeNo, Login, TicketKey};
pub use witness::{Gap, LimitSource, Lines, Started, Witness, line_events, ordered};
