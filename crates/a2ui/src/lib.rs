//! The A2UI v1.0 reader and renderer: the agent's message stream,
//! parsed, applied and checked in pure Rust, and drawn as a tree of
//! words, links and presses, with no IO and no network.
//!
//! [`Message::parse`] reads one message of the agent-to-renderer stream
//! into typed data; [`Reader::apply`] applies it to the surfaces it
//! holds. A message is refused outright, never partly applied: an
//! unknown component, an unknown function, an update for a surface that
//! was never created, a key the envelope does not know. The catalog
//! ([`Catalog`]) decides what a component may carry and what a function
//! takes; the copied protocol documents in `api/a2ui/` are embedded and
//! are the one owner of the common shapes, as `architecture-rubric` R1
//! asks. Nothing of `serde_json` crosses the interface: data arrives as
//! [`Json`], the crate's own datum type.
//!
//! The protocol is A2UI v1.0 (`specification/v1_0`), the upstream of
//! `api/a2ui/` (tehas-industry #2099, UI layer spec §7.3).

mod json;
mod message;
mod pointer;
mod reader;
mod render;

pub use json::Json;
pub use message::{
    CallRendererFunction, ChildList, Component, CreateSurface, DeleteSurface, FunctionCall,
    FunctionError, FunctionResponse, Message, Metadata, UpdateComponents, UpdateDataModel, VERSION,
};
pub use reader::{Catalog, Error, Reader, Surface};
pub use render::{Card, Drawing, Element, Press, Row, Say, Target, contract, render};
