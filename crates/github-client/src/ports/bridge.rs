//! The bridge between tehas's synchronous ports and industry's async
//! programs, as #1673 decided: a consumer reaches the ports only through
//! `blocking(site, caller, |h| ..)`. It runs the closure on tokio's
//! blocking pool with `h`, a `Pass` made for that pass, which makes the
//! pass's handles. Each handle drives its requests through the runtime
//! handle the site captured when it was built, so no second runtime
//! starts, and holds the pass's deadline: past it, a call answers
//! `Unavailable { Timeout, sent: No }` with no request.

use std::sync::Arc;
use std::time::Instant;

use tehas_ports::{
    Actor, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites, Got, Identity,
    Outcome, Passing, PortName, Sent, TicketWrites, Tickets,
};

use super::replay::Hook;
use super::site::GitHub;
use super::wire::InPass;

/// One pass of one caller: it makes the pass's handles, each bound to the
/// pass's deadline. Made by `blocking`, never by a caller.
pub(crate) struct Pass {
    site: Arc<GitHub>,
    caller: Caller,
    deadline: Instant,
}

impl Pass {
    /// The caller the meter counts this pass's requests under.
    pub(crate) fn caller(&self) -> Caller {
        self.caller
    }

    pub(crate) fn identity(&self, by: &Actor) -> Got<Box<dyn Identity + Send>> {
        self.site.identity_until(by, self.caller, self.deadline)
    }

    // Slice 5 routes `tickets` and `blueprints` through the site's
    // `tickets_until` and `blueprints_until`, as `identity` and
    // `code_host` are routed here.
    pub(crate) fn tickets(&self, by: &Actor) -> Got<Box<dyn Tickets + Send>> {
        self.not_yet(by, PortName::Tickets, false)
    }

    pub(crate) fn ticket_writes(&self, by: &Actor) -> Got<Box<dyn TicketWrites + Send>> {
        self.not_yet(by, PortName::Tickets, true)
    }

    pub(crate) fn blueprints(&self, by: &Actor) -> Got<Box<dyn Blueprints + Send>> {
        self.not_yet(by, PortName::Blueprints, false)
    }

    pub(crate) fn blueprint_writes(&self, by: &Actor) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.not_yet(by, PortName::Blueprints, true)
    }

    pub(crate) fn code_host(&self, by: &Actor) -> Got<Box<dyn CodeHost + Send>> {
        self.site.code_host_until(by, self.caller, self.deadline)
    }

    pub(crate) fn code_host_writes(&self, by: &Actor) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.not_yet(by, PortName::CodeHost, true)
    }

    pub(crate) fn board(&self, by: &Actor) -> Got<Box<dyn Board + Send>> {
        self.not_yet(by, PortName::Board, false)
    }

    /// A fixture's hook, run live, recorded or reached in a replay.
    pub(crate) fn hook(
        &self,
        hook: Hook,
        live: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.site.shared().wire.hook(hook, live)
    }

    fn not_yet<T>(&self, by: &Actor, port: PortName, write: bool) -> Got<T> {
        self.site
            .not_yet(by, self.caller, port, write, self.deadline)
    }
}

/// Runs `pass` on tokio's blocking pool with a `Pass` of `site` for
/// `caller`, its deadline the site's pass length from now, or the view's
/// `until` when `site` is a view (`GitHub::until_at`) and that comes first. The site is
/// shared; the pass and its handles are the closure's alone. A panic in the
/// closure goes on in the caller. A pass the runtime dropped before it
/// ended may have sent its requests: `Unavailable { Timeout, sent: Maybe }`.
pub(crate) async fn blocking<T, F>(site: &Arc<GitHub>, caller: Caller, pass: F) -> Got<T>
where
    T: Send + 'static,
    F: FnOnce(&Pass) -> Got<T> + Send + 'static,
{
    let h = Pass {
        site: Arc::clone(site),
        caller,
        deadline: site.deadline(),
    };
    let ran = tokio::task::spawn_blocking(move || {
        let _in = InPass::enter();
        pass(&h)
    })
    .await;
    match ran {
        Ok(got) => got,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }),
    }
}
