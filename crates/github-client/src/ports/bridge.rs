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
    ALL_MAX, Actor, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites, Got,
    Identity, Outcome, Passing, PortName, Scope, Sent, Site, TicketWrites, Tickets,
};

use super::replay::Hook;
use super::site::GitHub;
use super::wire::InPass;
use super::words;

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

    /// The adapter's own handle for `by`, bound to the pass's deadline:
    /// for what no port of tehas's asks, a person's user tokens.
    pub(crate) fn handle(&self, by: &Actor) -> Got<super::site::Handle> {
        self.site
            .port(by, self.caller, PortName::Identity, false, self.deadline)
    }

    pub(crate) fn identity(&self, by: &Actor) -> Got<Box<dyn Identity + Send>> {
        self.site.identity_until(by, self.caller, self.deadline)
    }

    pub(crate) fn tickets(&self, by: &Actor) -> Got<Box<dyn Tickets + Send>> {
        self.site.tickets_until(by, self.caller, self.deadline)
    }

    pub(crate) fn ticket_writes(&self, by: &Actor) -> Got<Box<dyn TicketWrites + Send>> {
        self.site
            .ticket_writes_until(by, self.caller, self.deadline)
    }

    pub(crate) fn blueprints(&self, by: &Actor) -> Got<Box<dyn Blueprints + Send>> {
        self.site.blueprints_until(by, self.caller, self.deadline)
    }

    pub(crate) fn blueprint_writes(&self, by: &Actor) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site
            .blueprint_writes_until(by, self.caller, self.deadline)
    }

    pub(crate) fn code_host(&self, by: &Actor) -> Got<Box<dyn CodeHost + Send>> {
        self.site.code_host_until(by, self.caller, self.deadline)
    }

    pub(crate) fn code_host_writes(&self, by: &Actor) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site
            .code_host_writes_until(by, self.caller, self.deadline)
    }

    pub(crate) fn board(&self, by: &Actor) -> Got<Box<dyn Board + Send>> {
        self.site.board_until(by, self.caller, self.deadline)
    }

    /// A fixture's hook, run live, recorded or reached in a replay.
    pub(crate) fn hook(
        &self,
        hook: Hook,
        live: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        self.site.shared().wire.hook(hook, live)
    }
}

/// One pass of one caller over any `Site`, as a consumer outside this
/// crate holds it: what `ports::blocking` gives the closure. Each handle is
/// the site's own, so it holds the deadline the site gives it (GitHub's:
/// the pass length from when it was made).
pub struct Handles {
    site: Arc<dyn Site>,
    caller: Caller,
}

impl Handles {
    /// The caller the site counts this pass's requests under.
    pub fn caller(&self) -> Caller {
        self.caller
    }

    /// A code host handle for `by`.
    pub fn code_host(&self, by: &Actor) -> Got<Box<dyn CodeHost + Send>> {
        self.site.code_host(by, self.caller)
    }

    /// A code host writes handle for `by` (slice 16, the millwright's
    /// `titles`).
    pub fn code_host_writes(&self, by: &Actor) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site.code_host_writes(by, self.caller)
    }

    /// A tickets handle for `by`.
    pub fn tickets(&self, by: &Actor) -> Got<Box<dyn Tickets + Send>> {
        self.site.tickets(by, self.caller)
    }

    /// A ticket writes handle for `by`.
    pub fn ticket_writes(&self, by: &Actor) -> Got<Box<dyn TicketWrites + Send>> {
        self.site.ticket_writes(by, self.caller)
    }

    /// A blueprints handle for `by`.
    pub fn blueprints(&self, by: &Actor) -> Got<Box<dyn Blueprints + Send>> {
        self.site.blueprints(by, self.caller)
    }

    /// A board handle for `by`.
    pub fn board(&self, by: &Actor) -> Got<Box<dyn Board + Send>> {
        self.site.board(by, self.caller)
    }

    /// An identity handle for `by`.
    pub fn identity(&self, by: &Actor) -> Got<Box<dyn Identity + Send>> {
        self.site.identity(by, self.caller)
    }

    /// A blueprint writes handle for `by`: the release tracker's edit
    /// (slice 15).
    pub fn blueprint_writes(&self, by: &Actor) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site.blueprint_writes(by, self.caller)
    }
}

/// One host command's check of tehas's labels on `h`'s project: every one
/// of them made or put back as the table gives it, by the tickets port's
/// `prepare` under the App's agent, and then the marks read of the same
/// handle held row by row against the table. A row is held when the read
/// names it, its name compared ignoring ASCII case: the table's names and
/// every mark name are ASCII, so ASCII case is the whole fold here. The
/// site compares a label name that way, and `prepare` keeps the case the
/// project's label has, putting right only the colour and the text that
/// differ, so the read back and `prepare` must agree on case or a
/// repository that spells a row differently passes `prepare`, which keeps
/// the case the project's label has, and then stops the pass that reads
/// it back. Ok: the table's labels the
/// read does not hold, each by its name, empty when it holds every row.
/// Err: the step's own outcome, the write's or the read's. Nothing is
/// sent twice by this: `prepare` makes or puts back only what differs, so
/// a pass over a repository that already has them sends no request.
pub fn prepare_labels(h: &Handles) -> Got<Vec<String>> {
    let mut w = h.ticket_writes(&Actor::Ours(Scope::Agent))?;
    w.prepare().map_err(|u| u.why)?;
    let held = w.marks(ALL_MAX)?;
    let have: Vec<String> = held
        .items()
        .iter()
        .map(|m| words::mark_name(&m.mark))
        .collect();
    Ok(words::label_colours()
        .map(|(name, _)| name)
        .filter(|name| !have.iter().any(|have| have.eq_ignore_ascii_case(name)))
        .map(str::to_owned)
        .collect())
}

/// `ports::blocking` for a consumer: runs `pass` on tokio's blocking pool
/// with the `Handles` of `site` for `caller`, as `blocking` runs a pass of
/// GitHub. The site is the caller's: the adapter's (`app_site`) or a fake.
pub async fn blocking_on<T, F>(site: &Arc<dyn Site>, caller: Caller, pass: F) -> Got<T>
where
    T: Send + 'static,
    F: FnOnce(&Handles) -> Got<T> + Send + 'static,
{
    let h = Handles {
        site: Arc::clone(site),
        caller,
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

/// One pass of `caller` for a program that is not async, as a host command
/// or the fleet's laptop tool is: a runtime of its own, made for the pass,
/// the site `make` builds on it, and `pass` run as `blocking_on` runs it.
/// The runtime runs, and is dropped, on a thread of its own, so this may
/// be called from inside another runtime too. Err: no runtime could be
/// made, or `make` made no site: why. A panic in `pass` goes on in the
/// caller.
pub fn on_own_runtime<T, F>(
    make: impl FnOnce() -> Result<Arc<dyn Site>, String>,
    caller: Caller,
    pass: F,
) -> Result<Got<T>, String>
where
    T: Send + 'static,
    F: FnOnce(&Handles) -> Got<T> + Send + 'static,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime to reach GitHub on: {e}"))?;
    let made = {
        let _in = rt.enter();
        make()
    };
    let site = match made {
        Ok(site) => site,
        Err(why) => {
            // Dropped where blocking is allowed, as below.
            let _ = std::thread::spawn(move || drop(rt)).join();
            return Err(why);
        }
    };
    let ran = std::thread::scope(|s| {
        s.spawn(move || {
            let got = rt.block_on(blocking_on(&site, caller, pass));
            drop(site);
            drop(rt);
            got
        })
        .join()
    });
    match ran {
        Ok(got) => Ok(got),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// Runs `pass` on tokio's blocking pool as a pass, for a consumer that
/// holds its sites through tehas-ports alone and so cannot name `Handles`
/// (industry-loop, slice 13). Public because only this crate can mark a
/// thread as running a pass, which the wire's guard against a handle on a
/// runtime thread reads: its closure makes its handles from the sites
/// it holds, and they may send from here. False when the runtime dropped
/// the pass before it ended: what it sent, if anything, is unknown. A
/// panic in the closure goes on in the caller.
pub async fn off_runtime(pass: Box<dyn FnOnce() + Send>) -> bool {
    let ran = tokio::task::spawn_blocking(move || {
        let _in = InPass::enter();
        pass();
    })
    .await;
    match ran {
        Ok(()) => true,
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        Err(_) => false,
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
