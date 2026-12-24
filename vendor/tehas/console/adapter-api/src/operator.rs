//! Where a program takes its ports: from the operator, and only from there
//! (10.6, tehas-factory #3325). Each program names its own caller socket;
//! the directory the sockets are in is given by the operator in the
//! program's environment, as [`SOCK_DIR`]. With no directory given, one set
//! to bytes that are no text, or no host answering in it, the site answers
//! every handle with the
//! ports' own outcome for a host that cannot be reached, so nothing is
//! read as allow and nothing is written (hard rule 2, 10.7).
//!
//! There is one way in. A test hands a program under test the directory
//! of a `serve::Served` answering from the ports' fake, through the same
//! name, and the program reaches it by the same path as on a host.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tehas_ports as p;

use crate::caller::Down;
use crate::site::{AdapterSite, Lender, LinkBook};
use crate::sockets::Socket;

/// The name the operator gives a program its socket directory by. It is
/// internal, no setting: the instance's units set it, and a test sets it
/// for the program it runs.
pub const SOCK_DIR: &str = "TEHAS_ADAPTER_SOCK_DIR";

/// The socket directory `lookup` gives, or why there is none. A value the
/// lookup read from bytes that are no text comes back lossily, marked by
/// the replacement character, and is refused by name: never is it taken as
/// a directory, and never as no value at all. A value that is valid text
/// holding U+FFFD is refused the same way, with the same reason: it cannot
/// be told from a lossy read.
pub fn sock_dir(lookup: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf, Down> {
    match lookup(SOCK_DIR) {
        Some(dir) if dir.contains('\u{FFFD}') => Err(Down {
            why: format!(
                "{SOCK_DIR} is not readable as text: name the adapter host's socket directory in plain text"
            ),
            turned_away: false,
        }),
        Some(dir) if !dir.trim().is_empty() => Ok(PathBuf::from(dir)),
        Some(_) => Err(Down {
            why: format!(
                "{SOCK_DIR} is set but empty: name the adapter host's socket directory"
            ),
            turned_away: false,
        }),
        None => Err(Down {
            why: format!("the operator gave no adapter socket directory ({SOCK_DIR})"),
            turned_away: false,
        }),
    }
}

/// The site of `socket`'s caller over the directory `lookup` gives, its
/// realms asked at once: `Down` when no directory is given or no host
/// answers. The program that must stop before any work (the plugin gate)
/// stops on the `Down`. `pin` is the project's id on record as the
/// program read it, which the site holds its writes to
/// ([`AdapterSite::connect`]). `bot` is the factory's own account id
/// as the program read it from its records, which every open names to
/// the host ([`AdapterSite::connect_as`]); None names none.
///
/// `keys` is where the program's lent tokens come from (10.4): with
/// none, it lends nothing, and the host sends nothing that needs the
/// factory's token.
pub fn connect_with(
    lookup: &dyn Fn(&str) -> Option<String>,
    socket: Socket,
    pin: Result<Option<p::ProjectId>, String>,
    bot: Option<u64>,
    keys: Option<Arc<dyn Lender>>,
) -> Result<AdapterSite, Down> {
    let dir = sock_dir(lookup)?;
    AdapterSite::connect_as(&dir, socket, pin, bot, keys)
}

/// As [`connect_with`], sending with each board call the links `book`
/// holds at that call ([`AdapterSite::connect_linked`]). It names no bot
/// id, so nothing it reads is the factory's own.
pub fn connect_linked(
    lookup: &dyn Fn(&str) -> Option<String>,
    socket: Socket,
    pin: Result<Option<p::ProjectId>, String>,
    keys: Option<Arc<dyn Lender>>,
    book: Arc<dyn LinkBook>,
) -> Result<AdapterSite, Down> {
    let dir = sock_dir(lookup)?;
    AdapterSite::connect_linked(&dir, socket, pin, keys, book)
}

/// The value of `name` in the process's environment, read with `var_os`:
/// a value set to bytes that are no text is set too, given back with those
/// bytes replaced so that [`sock_dir`] can tell such a value and refuse it.
fn env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
}

/// [`connect_with`] over the process's environment.
pub fn connect(
    socket: Socket,
    pin: Result<Option<p::ProjectId>, String>,
) -> Result<AdapterSite, Down> {
    connect_with(&env, socket, pin, None, None)
}

/// The ports of `socket`'s caller: the operator's site, or, when it cannot
/// be reached, a site whose every handle answers as a host that cannot be
/// reached does. This is what each program's wiring takes its `Site` from.
pub fn site(socket: Socket, pin: Result<Option<p::ProjectId>, String>) -> Arc<dyn p::Site> {
    site_with(&env, socket, pin)
}

/// [`site`] over `lookup`.
pub fn site_with(
    lookup: &dyn Fn(&str) -> Option<String>,
    socket: Socket,
    pin: Result<Option<p::ProjectId>, String>,
) -> Arc<dyn p::Site> {
    match connect_with(lookup, socket, pin, None, None) {
        Ok(site) => Arc::new(site),
        Err(down) => Arc::new(Unreached { why: down.why }),
    }
}

/// [`site`] at a directory given outright, for a caller that has it.
pub fn site_at(
    dir: &Path,
    socket: Socket,
    pin: Result<Option<p::ProjectId>, String>,
) -> Arc<dyn p::Site> {
    match AdapterSite::connect(dir, socket, pin) {
        Ok(site) => Arc::new(site),
        Err(down) => Arc::new(Unreached { why: down.why }),
    }
}

/// The operator's site when it could not be reached: no realm, no meter,
/// and every handle `Unavailable(Unreachable)`, not sent (10.7). It keeps
/// why, for the program's own words.
#[derive(Debug, Clone)]
pub struct Unreached {
    /// Why the site could not be reached.
    pub why: String,
}

fn unreached<T>() -> p::Got<T> {
    Err(p::Outcome::Unavailable {
        why: p::Passing::Unreachable,
        sent: p::Sent::No,
    })
}

impl p::Site for Unreached {
    fn realms(&self) -> &[p::Realm] {
        &[]
    }
    fn tickets(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::Tickets + Send>> {
        unreached()
    }
    fn ticket_writes(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::TicketWrites + Send>> {
        unreached()
    }
    fn blueprints(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::Blueprints + Send>> {
        unreached()
    }
    fn blueprint_writes(
        &self,
        _: &p::Actor,
        _: p::Caller,
    ) -> p::Got<Box<dyn p::BlueprintWrites + Send>> {
        unreached()
    }
    fn code_host(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::CodeHost + Send>> {
        unreached()
    }
    fn code_host_writes(
        &self,
        _: &p::Actor,
        _: p::Caller,
    ) -> p::Got<Box<dyn p::CodeHostWrites + Send>> {
        unreached()
    }
    fn identity(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::Identity + Send>> {
        unreached()
    }
    fn board(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::Board + Send>> {
        unreached()
    }
    fn runs(&self, _: &p::Actor, _: p::Caller) -> p::Got<Box<dyn p::Runs + Send>> {
        unreached()
    }
    fn meter(&self) -> Vec<p::MeterRow> {
        Vec::new()
    }
    fn mark_name(&self, _: &p::Mark) -> String {
        String::new()
    }
    /// The site reached nothing: it names no answer of its own, and both
    /// readings fail as a host that cannot be reached does, so a caller
    /// waits instead of ending its turn on a nothing it was never given.
    fn read_names(&self, _: &str) -> p::Got<Vec<p::Named>> {
        unreached()
    }
    fn read_page(&self, _: &p::SitePage) -> p::Got<Option<p::WebLink>> {
        unreached()
    }
    fn until(&self, _: p::At) -> Arc<dyn p::Site> {
        Arc::new(self.clone())
    }
}
