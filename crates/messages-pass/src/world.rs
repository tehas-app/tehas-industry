//! What a pass is given of the industry it runs for.

use std::sync::Arc;
use std::time::Duration;

use messages::{FactoryName, Inbox, Read, Seconds, TicketRef};
use tehas_ports::{ProjectName, Site, TicketKey};
use ticket_text::Home;

/// The factories of the industry's settings, all of them: one that is not
/// here is taken for gone, and its drafts are dropped. Settings that were not
/// read make no world, and no pass.
pub struct World {
    pub factories: Vec<Factory>,
    /// Each blocked ticket with one that blocks it, as the queues know them.
    pub blocked: Vec<(TicketRef, TicketRef)>,
}

pub struct Factory {
    pub name: FactoryName,
    pub project: ProjectName,
    /// The host and the path of the project's page.
    pub host: String,
    pub path: String,
    pub site: Arc<dyn Site>,
    /// What it takes from others. None: nothing is set.
    pub inbox: Option<Inbox>,
    pub queue: Arc<dyn Queue>,
}

/// What the queue knows of the tickets of one factory.
pub trait Queue: Send + Sync {
    fn on(&self, ticket: &TicketKey) -> OnQueue;
}

/// A ticket as the queue sees it. A part it does not know is not read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnQueue {
    pub approved: Read<bool>,
    /// Whether a cycle runs on it.
    pub running: Read<bool>,
    pub in_review: Read<bool>,
}

pub trait Clock {
    /// The host's time, which somebody can set.
    fn now(&self) -> Seconds;
    /// How long the program runs, by a clock that nobody sets.
    fn steady(&self) -> Duration;
}

impl World {
    pub(crate) fn factory(&self, name: &FactoryName) -> Option<&Factory> {
        self.factories.iter().find(|f| f.name == *name)
    }
}

impl Factory {
    pub(crate) fn home(&self) -> Home<'_> {
        Home {
            repo: self.project.as_str(),
            host: &self.host,
            path: &self.path,
        }
    }
}
