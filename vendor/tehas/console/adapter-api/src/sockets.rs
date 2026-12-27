//! The five sockets, one per caller, and their fixed port sets (plugin
//! spec 10.5: "One socket per caller, no confused deputy"), beside the
//! agent's socket the host binds in a folder of its own where the unit
//! names the agent's uid ([`bind_agent`]). Callers are
//! separated by socket path; each socket serves a fixed set of port
//! methods, so a program that uses only its own socket, such as the MCP
//! server or the plugin gate, can't be made to act with another caller's
//! ports. The caller's text inside a frame names only the ledger pool: it
//! never decides a port set. The socket does.
//!
//! The sockets live in `/var/lib/tehas/<id>/sock`, a directory the
//! instance's bootstrap made for the adapter's user with the instance's
//! group and mode 2750. Each socket file is created 0660, so only the
//! login user, the holder of that group, can connect; the operator's user
//! holds no such group and reaches none of them. A stale socket from a
//! run that did not clean up is unlinked at start.
//!
//! Beside that folder stands the folder of the MCP server's own
//! ([`MCP_DIR`]), which the instance's bootstrap makes and which holds
//! the server's socket alone: the host binds it at bind time, answering
//! it as it answers the server's socket of the five, and the server's
//! container is given that folder, read only, and nothing of the folder
//! the other four stand in.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::frame::{MAX_END, MAX_FRAME};

/// The five socket files, by name, in the order the host binds them.
pub const NAMES: [&str; 5] = [
    "dispatch.sock",
    "cycle.sock",
    "console.sock",
    "mcp.sock",
    "plugin-gate.sock",
];

/// The agent's socket file, bound not in the socket folder but in the
/// folder of the agent's own beside it, and only where the unit names
/// the agent's uids: the host admits those and root there alone.
pub const AGENT_NAME: &str = "agent.sock";

/// The folder of the MCP server's socket of its own, beside the socket
/// folder and made by the instance's bootstrap with the instance's group
/// and mode 2711. It holds `mcp.sock` alone, the one socket the server's
/// container is given, and no other. Where the folder is not there, the
/// host binds no such socket and the container is given no folder: the
/// server's answers then carry no links, as they do with no adapter host.
pub const MCP_DIR: &str = "mcp";

/// The mode of the server's socket in [`MCP_DIR`]. Two accounts dial it:
/// the server's start, as the login user, who holds the instance's
/// group, the socket's group; and the server's container, as the login
/// user's uid and gid with no group beside them, so as other. Both need
/// the write bit. The host's peer check closes every account but the
/// login user and root before it reads a frame.
const MCP_MODE: u32 = 0o666;

/// The mode of the agent's socket: each of the agent's uids dials it as
/// other.
const AGENT_MODE: u32 = 0o606;

/// The scope words the agent's socket knows, and no others. A frame on
/// the agent's socket that carries a word outside this list is refused
/// before any credential of it is read: the host holds the scope, never
/// the frame text.
pub const AGENT_SCOPES: [&str; 2] = ["agent", "read"];

/// The writes of the code host that the agent's socket serves, and no
/// others. The list is closed: a write that it does not name is refused
/// there, one added to the port later too, until it is named here.
pub const AGENT_CHANGE_WRITES: [&str; 7] = [
    "open-change",
    "edit-change",
    "mark-change",
    "unmark-change",
    "comment-change",
    "close-change",
    "set-draft",
];

/// One caller's socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Socket {
    /// The dispatcher: reads and writes.
    Dispatch,
    /// The cycle supervisor: reads and writes.
    Cycle,
    /// The console, which serves the commands and the plugins' code host:
    /// reads and writes.
    Console,
    /// The MCP server: reads only.
    Mcp,
    /// The plugin gate: identity and access only.
    PluginGate,
}

/// A port the host serves: a handle the world exports, named by the
/// handle it makes, or the cycle's mint, served on the cycle's and the
/// console's sockets alone and no handle at all (10.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// The site itself: `realms`, `meter`, `mark-name`, `marker-text`,
    /// `until`.
    Site,
    /// The tickets read handle.
    Tickets,
    /// The tickets write handle.
    TicketWrites,
    /// The blueprints read handle.
    Blueprints,
    /// The blueprints write handle.
    BlueprintWrites,
    /// The code host read handle.
    CodeHost,
    /// The code host write handle.
    CodeHostWrites,
    /// Identity of the realm.
    Identity,
    /// The joined reads.
    Board,
    /// The runs read handle: the runs of the code host's automation. No
    /// runs write handle exists.
    Runs,
    /// The cycle mint: the host is asked to mint the cycle's token
    /// through the upstream (tehas-factory #4421 G2a). No handle and
    /// no site method: it is served on the cycle's and the console's
    /// sockets alone, whose peer is any process of the instance's
    /// login user, and never under `site`, which the MCP server and
    /// the plugin gate also hold. No caller on a read socket can ask
    /// the host for a token.
    Mint,
    /// The credential calls: `app`, `is-group`, `mint`, `signed-in` and
    /// `app-made`, answered by the credential port. No handle and no
    /// site method. A connection that asks it serves nothing else, and
    /// the host closes it when the call ends. The cycle and the console
    /// serve all five; the plugin gate the sign-in alone, which is the
    /// host's answer there; the dispatcher and the MCP server none.
    Credential,
}

impl Port {
    /// The port a call frame's word names, or nothing when no port is that
    /// name: a port that does not exist answers `Refused(Unsupported)`,
    /// while one the socket does not serve answers `Forbidden`.
    pub fn parse(word: &str) -> Option<Port> {
        Some(match word {
            "site" => Port::Site,
            "tickets" => Port::Tickets,
            "ticket-writes" => Port::TicketWrites,
            "blueprints" => Port::Blueprints,
            "blueprint-writes" => Port::BlueprintWrites,
            "code-host" => Port::CodeHost,
            "code-host-writes" => Port::CodeHostWrites,
            "identity" => Port::Identity,
            "board" => Port::Board,
            "runs" => Port::Runs,
            "mint" => Port::Mint,
            "credential" => Port::Credential,
            _ => return None,
        })
    }

    /// The port's word, as the table's rows name it.
    pub fn name(self) -> &'static str {
        match self {
            Port::Site => "site",
            Port::Tickets => "tickets",
            Port::TicketWrites => "ticket-writes",
            Port::Blueprints => "blueprints",
            Port::BlueprintWrites => "blueprint-writes",
            Port::CodeHost => "code-host",
            Port::CodeHostWrites => "code-host-writes",
            Port::Identity => "identity",
            Port::Board => "board",
            Port::Runs => "runs",
            Port::Mint => "mint",
            Port::Credential => "credential",
        }
    }
}

impl Socket {
    /// The socket the file `name` is, or nothing.
    pub fn parse(name: &str) -> Option<Socket> {
        Some(match name {
            "dispatch.sock" => Socket::Dispatch,
            "cycle.sock" => Socket::Cycle,
            "console.sock" => Socket::Console,
            "mcp.sock" => Socket::Mcp,
            "plugin-gate.sock" => Socket::PluginGate,
            _ => return None,
        })
    }

    /// The socket's file name.
    pub fn name(self) -> &'static str {
        match self {
            Socket::Dispatch => "dispatch.sock",
            Socket::Cycle => "cycle.sock",
            Socket::Console => "console.sock",
            Socket::Mcp => "mcp.sock",
            Socket::PluginGate => "plugin-gate.sock",
        }
    }
}

/// The port set of one socket, the table of 10.5 as code. `dispatch`,
/// `cycle` and `console` take every handle the world exports. `mcp` is
/// reads only: no ticket-writes, no blueprint-writes, no code-host-writes.
/// `plugin-gate` is identity and access only: `identity` plus the pure
/// site methods, plus the `credential` port for the sign-in alone.
/// `board` stays off the gate's set until a call needs it
/// (the host answers `board` by the ports' default join over handles the
/// gate holds none of).
pub fn serves(socket: Socket, port: Port) -> bool {
    match socket {
        // The cycle's and the console's sockets serve every handle the
        // world exports (10.5) beside the cycle mint (#4421 G2a) and the
        // credential port: the five calls are the world's own answer,
        // the desk answers them on these sockets, and their peer is any
        // process of the instance's login user
        // (tehas-app/tehas-factory#5179).
        Socket::Cycle | Socket::Console => true,
        // The mint and the credential calls are no dispatcher's ports.
        // The dispatcher and the MCP server are held by what they may not
        // serve, so a read port such as `runs` is theirs with no line of
        // its own here; the plugin gate's list names what it serves, and
        // `runs` is not on it.
        Socket::Dispatch => !matches!(port, Port::Mint | Port::Credential),
        Socket::Mcp => !matches!(
            port,
            Port::TicketWrites
                | Port::BlueprintWrites
                | Port::CodeHostWrites
                | Port::Mint
                | Port::Credential
        ),
        // The gate's socket holds the credential port for the person's
        // sign-in alone: the desk answers that one call there and turns
        // the other four away, so no other credential crosses the gate.
        Socket::PluginGate => matches!(port, Port::Site | Port::Identity | Port::Credential),
    }
}

/// The port set of the agent's socket: the reads the world exports and
/// their writes, the identity, the board and the runs, and no mint, no
/// credential.
/// Of the code host's writes it serves [`AGENT_CHANGE_WRITES`] alone. The
/// agent reads and writes its own work; it mints no token and answers
/// none of the credential port's five calls, on any frame.
pub fn serves_agent(port: Port) -> bool {
    matches!(
        port,
        Port::Site
            | Port::Tickets
            | Port::TicketWrites
            | Port::Blueprints
            | Port::BlueprintWrites
            | Port::CodeHost
            | Port::CodeHostWrites
            | Port::Identity
            | Port::Board
            | Port::Runs
    )
}

/// Which socket of the host answers a connection: one of the five caller
/// sockets of the service, the one socket of a child host, or the agent's
/// own. The socket decides the port set, never the frame text (10.5). The
/// agent's socket is no [`Socket`] of the five: a caller dials it by this
/// name, in the folder of the agent's own, and the host's peer check says
/// who may stand on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Serve {
    /// One of the five caller sockets of the service.
    Caller(Socket),
    /// The one socket of a child host, for the command that started it. It
    /// serves the ports of the service's socket of that name; only its
    /// longest answer is its own ([`Serve::most`]). A host answers as a
    /// child by [`crate::serve::answer_child`] alone: a caller that takes
    /// the service's socket for a child's gets no longer answer from it.
    Child(Socket),
    /// The agent's socket, in the folder of the agent's own.
    Agent,
}

impl From<Socket> for Serve {
    fn from(socket: Socket) -> Serve {
        Serve::Caller(socket)
    }
}

impl Serve {
    /// The row of the socket table this socket is held to; none for the
    /// agent's, which has a table of its own ([`serves_agent`]).
    pub fn caller(self) -> Option<Socket> {
        match self {
            Serve::Caller(socket) | Serve::Child(socket) => Some(socket),
            Serve::Agent => None,
        }
    }

    /// The socket's file name.
    pub fn name(self) -> &'static str {
        self.caller().map_or(AGENT_NAME, Socket::name)
    }

    /// The most bytes of one `end` on this socket (10.2). The dispatcher,
    /// a cycle and the console read whole lists and may ask for a long one.
    /// So may the command that started a child host, on whichever socket it
    /// bound: it reads all releases of a project with their texts. The
    /// others are answered within one frame, whatever their call names.
    pub fn most(self) -> usize {
        match self {
            Serve::Caller(Socket::Dispatch | Socket::Cycle | Socket::Console) | Serve::Child(_) => {
                MAX_END
            }
            Serve::Caller(Socket::Mcp | Socket::PluginGate) | Serve::Agent => MAX_FRAME,
        }
    }

    /// Whether this socket serves `port`: the table of 10.5 for the
    /// callers, [`serves_agent`] for the agent.
    pub fn serves(self, port: Port) -> bool {
        match self.caller() {
            Some(socket) => serves(socket, port),
            None => serves_agent(port),
        }
    }

    /// Whether this socket holds a kept place of its own: the
    /// dispatcher's, the console's and the MCP server's do, one each
    /// ([`KEEPERS`]). The cycle's, the agent's and the plugin gate's do
    /// not, for the cycles and the forge supervisors, of cycles, planning
    /// turns and dev sessions on the App's token, come many at once, and
    /// the gate answers the web; each of the three holds a bound of its
    /// own inside the shared places instead ([`MAX_CYCLE`], [`MAX_AGENT`],
    /// [`MAX_GATE`]).
    pub fn keeps(self) -> bool {
        matches!(self, Serve::Caller(socket) if KEEPERS.contains(&socket))
    }
}

/// The mark of a cycle's: the name tehas-cycle sets, with the cycles'
/// socket's own file name for its value, in the environment of every
/// program it starts (its status pass, its attachment checker, every
/// command of the console it runs). A caller that would ride the
/// console's socket rides the cycles' where it stands
/// ([`console_cycle_or_dispatch`]): its connection counts with the
/// cycles' under [`MAX_CYCLE`] and takes no place kept for the console.
/// The cycles' socket serves no port the console's does not, and admits
/// no person's frame the console's would refuse, so whoever sets the mark
/// by hand only moves a caller under the cycles' smaller bound; any other
/// value is no mark. The console's closed starts drop it with every other
/// name they do not pass, so a program the console starts in a closed
/// environment never carries it.
pub const CYCLE_MARK: &str = "TEHAS_CYCLE_MARK";

/// The mark of the dispatcher's: the name tehas-dispatch sets, with the
/// dispatcher's socket's own file name for its value, on the runs of its
/// poll it starts and on nothing else (`tehasbot status` and
/// `console tidy run`, and health). A caller that would ride the
/// console's socket rides the dispatcher's where it stands and no cycle's
/// mark does ([`console_cycle_or_dispatch`]): the run is the dispatcher's
/// own work, and takes the dispatcher's kept place, which the dispatcher
/// lets go of while the run goes, and no place kept for the console. The
/// dispatcher's socket serves no port the console's does not and admits
/// no person's frame at all, so whoever sets the mark by hand only moves
/// a caller onto the dispatcher's one place; any other value is no mark.
/// The console's closed starts drop it as they drop the cycle's.
pub const DISPATCH_MARK: &str = "TEHAS_DISPATCH_MARK";

/// The socket of a caller that would ride the console's: the cycles'
/// where `lookup` reads [`CYCLE_MARK`] as the cycles' socket's own file
/// name, else the dispatcher's where it reads [`DISPATCH_MARK`] as the
/// dispatcher's socket's own file name, the console's else. The cycle's
/// mark comes first: a run a cycle starts counts against the cycles'
/// bound, whatever else its environment carries. The operator's site and
/// the attachment checker both pick their socket here, and nowhere else.
pub fn console_cycle_or_dispatch(lookup: &dyn Fn(&str) -> Option<String>) -> Socket {
    if lookup(CYCLE_MARK).is_some_and(|word| word == Socket::Cycle.name()) {
        return Socket::Cycle;
    }
    if lookup(DISPATCH_MARK).is_some_and(|word| word == Socket::Dispatch.name()) {
        return Socket::Dispatch;
    }
    Socket::Console
}

/// The instances at once in the adapter host (10.9): past it a further
/// connection is closed unread, so one caller cannot make instances of
/// the adapter, and threads with them, without end (10.5, #4346). A cycle
/// that starts during a status poll holds several beside the long-lived
/// callers (tehas-app/tehas-factory#5719).
pub const MAX_LIVE: usize = 16;

/// The sockets that hold a place of [`MAX_LIVE`] of their own, one
/// each, that no other socket may take: the dispatcher's, the console's
/// and the MCP server's. Each takes its own place first, and past it a
/// place of the shared ones ([`MAX_SHARED`]) where one is free, so one
/// connection of each of them is served while every other socket asks
/// past its bound, and a second one only where a shared place is free.
/// The dispatcher's place is its poll's: the poll's own site holds it,
/// and lets go of its link before each run the poll starts, whose one
/// link then holds it ([`DISPATCH_MARK`]): the poll's status run and its
/// tidy each hold one host link at a time, their children's included. So
/// with every shared place taken, the poll's runs, one connection of a
/// person's console command and one of an MCP read are each served. A cycle's runs ride the
/// cycles' socket ([`CYCLE_MARK`]), so no run of a cycle or of the poll
/// takes the console's place.
pub const KEEPERS: [Socket; 3] = [Socket::Dispatch, Socket::Console, Socket::Mcp];

/// The places each socket of [`KEEPERS`] holds of its own.
pub const KEPT_EACH: usize = 1;

/// The kept places: [`KEPT_EACH`] for each socket of [`KEEPERS`].
pub const KEPT: usize = KEEPERS.len() * KEPT_EACH;

/// The places every socket may take, the cycle's, the agent's and the
/// plugin gate's, and a socket of [`KEEPERS`] past its own: all of
/// [`MAX_LIVE`] but the kept ones. Every cycle and every forge
/// supervisor, a cycle's, a planning turn's or a dev session's on the
/// App's token, share the one cycle socket. The supervisor of a dev
/// session on a person's token rides the console's, the one socket that
/// serves a person's credential, with one connection at most and only
/// while a call of it waits. The cycles', the agent's and the gate's sockets
/// each take them under a bound of their own besides ([`MAX_CYCLE`],
/// [`MAX_AGENT`], [`MAX_GATE`]): a connection takes its own count first,
/// then a shared place, then a place of the whole, and past the first
/// that is full it is closed unread, at once, and nothing of it is sent.
/// A connection whose peer the host does not admit is closed unread the
/// same way, before it takes any count, so its caller cannot tell the two
/// refusals apart ([`crate::caller::CLOSED_UNREAD`] says both); the host's
/// own log names which.
pub const MAX_SHARED: usize = MAX_LIVE - KEPT;

/// The cycle socket holds at most this many places at once, for all the
/// cycles, every forge supervisor, a cycle's, a planning turn's or a dev
/// session's on the App's token, and every program a cycle starts (its checker, its status
/// pass), which carry the cycle's mark ([`CYCLE_MARK`]) and ride this
/// socket: fewer than [`MAX_SHARED`],
/// so the cycles never take every shared place. It is below the cycles
/// an instance runs at once by default (`TEHAS_MAX_CYCLES`, 7): past it a
/// cycle's call is refused unsent until a place frees.
pub const MAX_CYCLE: usize = 4;

/// The agent holds at most this many places at once: its socket is one
/// caller among the host's, and no single account may spend the whole
/// host on it.
pub const MAX_AGENT: usize = 3;

/// The plugin gate's socket holds at most this many places at once. The
/// gate answers the web, up to 64 connections at once, and every one of
/// them that asks the host rides this socket: without a bound of its own
/// the web would take every shared place and leave none to the cycles
/// and the agent. Past it a call of the gate is refused unsent, as past
/// any bound, and the gate answers its web caller as it answers a host
/// that is not there: 503, or its own page saying the host could not be
/// asked. The gate holds one link for its access questions and a
/// connection of its own for each sign-in's exchange while it lasts, so
/// two places serve the link and one sign-in at a time.
pub const MAX_GATE: usize = 2;

// The host's whole is a kept place of its own for each of the three
// keepers and the shared places, nothing else; the cycles', the agent's
// and the gate's bounds lie inside the shared places, each leaving one to
// another socket, and the gate's leaves one to a cycle and one to the
// agent at once: however many connections the web makes, a cycle and the
// agent are each still served.
const _: () = assert!(
    KEEPERS.len() == 3
        && KEPT_EACH == 1
        && KEEPERS.len() * KEPT_EACH + MAX_SHARED == MAX_LIVE
        && MAX_CYCLE < MAX_SHARED
        && MAX_AGENT < MAX_SHARED
        && MAX_GATE < MAX_SHARED
        && MAX_GATE + 2 <= MAX_SHARED
);

/// The twelve port words the world's sockets serve, in the order the
/// mains' laws of their sockets walk them when they open every port on
/// their own socket. The credential port is the world's own answer, not
/// a handle the world exports: it joins the list because the socket
/// table holds it (tehas-app/tehas-factory#5179).
///
/// The laws' own reading, named for their builds alone: the default-off
/// `test-ports` feature of this crate, which the four binaries enable for
/// their test builds, opens this name and [`opened_port`].
#[cfg(any(feature = "test-ports", test))]
pub const WORLD_PORTS: [&str; 12] = [
    "site",
    "tickets",
    "ticket-writes",
    "blueprints",
    "blueprint-writes",
    "code-host",
    "code-host-writes",
    "identity",
    "board",
    "runs",
    "mint",
    "credential",
];

/// Whether one port, opened as `caller` over `socket` on a host served
/// under `sock_dir`, stands opened: the read every main's law of its own
/// socket makes when it holds each port to the table of 10.5.
///
/// The ten ports of the world open through the site's own method under
/// the caller, and what comes back of the handle decides nothing: the
/// opening stands or falls. The mint is the host's own port, asked by a
/// cycle of its host alone: the socket a cycle works on serves it, the
/// frame is answered on it, and with no upstream the end is the refusal
/// the wire gives with none, unsent; a socket that does not serve it
/// refuses the caller before anything is asked of the upstream, and only
/// that Forbidden ending reads as not opened, so a socket that served
/// the mint, or ended it any other way, reads as opened and fails against
/// the table.
///
/// The laws' own reading, named for their builds alone: the default-off
/// `test-ports` feature of this crate, which the four binaries enable for
/// their test builds, opens this name and [`WORLD_PORTS`].
#[cfg(any(feature = "test-ports", test))]
pub fn opened_port(
    site: &std::sync::Arc<dyn tehas_ports::Site>,
    by: &tehas_ports::Actor,
    caller: tehas_ports::Caller,
    sock_dir: &std::path::Path,
    socket: Socket,
    port: Port,
) -> bool {
    use tehas_ports::{Outcome, Passing, Sent};
    match port {
        Port::Site => !site.realms().is_empty(),
        Port::Tickets => site.tickets(by, caller).is_ok(),
        Port::TicketWrites => site.ticket_writes(by, caller).is_ok(),
        Port::Blueprints => site.blueprints(by, caller).is_ok(),
        Port::BlueprintWrites => site.blueprint_writes(by, caller).is_ok(),
        Port::CodeHost => site.code_host(by, caller).is_ok(),
        Port::CodeHostWrites => site.code_host_writes(by, caller).is_ok(),
        Port::Identity => site.identity(by, caller).is_ok(),
        Port::Board => site.board(by, caller).is_ok(),
        Port::Runs => site.runs(by, caller).is_ok(),
        Port::Mint => {
            let mut conn =
                crate::caller::Connection::connect(sock_dir, socket).expect("the host is up");
            let asked = conn.call(
                Port::Mint,
                "cycle",
                vec![(
                    "args".to_string(),
                    crate::typed::encode(&(false,)).expect("a bool encodes"),
                )],
                None,
                None,
                &mut |_| None,
            );
            if serves(socket, Port::Mint) {
                matches!(
                    asked,
                    Ok(crate::caller::End::Outcome(
                        Outcome::Unavailable {
                            why: Passing::Unreachable,
                            sent: Sent::No,
                        },
                        None
                    ))
                )
            } else {
                !matches!(
                    asked,
                    Ok(crate::caller::End::Outcome(Outcome::Forbidden, None))
                )
            }
        }
        Port::Credential => {
            // The probe is the reading that asks no credential and holds
            // no secret: `signed-in` with a code and a back of probe
            // words, on a connection of its own. The table rules the gate
            // to answer the sign-in alone, so the sign-in is the call
            // that reads an opened port wherever the port is served; a
            // socket that does not serve it refuses it whole.
            let mut conn =
                crate::caller::Connection::connect(sock_dir, socket).expect("the host is up");
            let asked = conn.call(
                Port::Credential,
                "signed-in",
                vec![(
                    "args".to_string(),
                    crate::frame::Item::Map(vec![
                        (
                            "code".to_string(),
                            crate::frame::Item::Text("tehas-probe".to_string()),
                        ),
                        (
                            "back".to_string(),
                            crate::frame::Item::Text("http://127.0.0.1/probe".to_string()),
                        ),
                    ]),
                )],
                None,
                None,
                &mut |_| None,
            );
            !matches!(
                asked,
                Ok(crate::caller::End::Outcome(Outcome::Forbidden, None))
            )
        }
    }
}

/// The listeners of the five sockets, in [`NAMES`]' order, with the
/// listener of the server's folder socket last where that folder stands.
pub struct Listeners {
    bound: Vec<(Socket, std::os::unix::net::UnixListener)>,
}

impl Listeners {
    /// The socket the listener at this index is.
    pub fn socket(&self, at: usize) -> Socket {
        self.bound[at].0
    }

    /// The listener to accept on.
    pub fn listener(&self, at: usize) -> &std::os::unix::net::UnixListener {
        &self.bound[at].1
    }

    /// Each socket with its listener, for a host that accepts on each
    /// from a thread of its own.
    pub fn into_bound(self) -> Vec<(Socket, std::os::unix::net::UnixListener)> {
        self.bound
    }
}

/// Binds the five sockets in `dir`, unlinking a stale one first. Each file
/// is made 0660, owner the adapter's user and, through the setgid bit of
/// the directory bootstrap made (2750), the instance's group.
///
/// The directory is taken on no trust: a link is not followed, and one the
/// host's user does not own, or one its group or others may write to, is
/// refused. Each socket is bound in a directory of the host's own, made
/// 0700, given its mode there, and only then moved into place, so it is
/// never reachable with the mode the umask gave it, and no link is
/// followed when its mode is set.
///
/// Where the instance's bootstrap made the folder of the MCP server's
/// own beside `dir`, the server's socket is bound in it at the same
/// time, as [`bind_sole`] does for the agent's ([`MCP_DIR`]). A folder
/// that is not there is not made here: it is the bootstrap's to make,
/// and the host binds the five alone until it stands.
pub fn bind(dir: &Path) -> io::Result<Listeners> {
    let refuse = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} {why}", dir.display()),
        ))
    };
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.file_type().is_dir() {
        return refuse("is not a directory, and a link is not followed");
    }
    if meta.mode() & 0o022 != 0 {
        return refuse("may be written by its group or by others");
    }
    let stage = dir.join(".b");
    if std::fs::symlink_metadata(&stage).is_ok() {
        // Left by a host that stopped mid bind: never a link followed,
        // since removing a link removes the link alone.
        std::fs::remove_dir_all(&stage).or_else(|_| std::fs::remove_file(&stage))?;
    }
    std::fs::DirBuilder::new().mode(0o700).create(&stage)?;
    let bound = bind_staged(dir, &stage, meta.uid());
    let _ = std::fs::remove_dir_all(&stage);
    let mut bound = bound?;
    // The server's folder of its own, beside this one: its one socket is
    // bound at the same time as these, and answering it takes a thread of
    // the host's own on the server's port set. The folder stays over a
    // start of the host: only its socket is replaced, for the container
    // holds the folder by its inode. The folder is sought only beside a
    // directory named `sock`, the one name the instance layout gives the
    // socket folder: a child host, or a test one, binds where it is told
    // and never in a folder that happens to stand beside it.
    if dir.file_name().is_some_and(|name| name == "sock") {
        if let Some(run) = dir.parent().filter(|run| !run.as_os_str().is_empty()) {
            if let Some(listener) =
                bind_sole(&run.join(MCP_DIR), Socket::Mcp.name(), false, MCP_MODE)?
            {
                bound.bound.push((Socket::Mcp, listener));
            }
        }
    }
    Ok(bound)
}

fn bind_staged(dir: &Path, stage: &Path, owner: u32) -> io::Result<Listeners> {
    // The stage was made by this process: its owner is the host's user.
    if std::fs::symlink_metadata(stage)?.uid() != owner {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not owned by the host's user", dir.display()),
        ));
    }
    let mut bound = Vec::with_capacity(NAMES.len());
    for (at, socket) in [
        Socket::Dispatch,
        Socket::Cycle,
        Socket::Console,
        Socket::Mcp,
        Socket::PluginGate,
    ]
    .into_iter()
    .enumerate()
    {
        let path: PathBuf = dir.join(socket.name());
        if std::fs::symlink_metadata(&path).is_ok() {
            // A socket another live host answers is not ours to unlink:
            // only a file whose process is gone is stale.
            if std::os::unix::net::UnixStream::connect(&path).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("a live host answers {}", path.display()),
                ));
            }
            std::fs::remove_file(&path)?;
        }
        // A short name in the stage, so its path is never longer than the
        // socket's own.
        let staged = stage.join(at.to_string());
        let listener = std::os::unix::net::UnixListener::bind(&staged)?;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o660))?;
        std::fs::rename(&staged, &path)?;
        bound.push((socket, listener));
    }
    Ok(Listeners { bound })
}

/// Binds the agent's socket in the folder of the agent's own, `dir`, the
/// folder the host holds beside the socket folder, making the folder
/// when the unit first names the agent ([`bind_sole`]). The host's peer
/// check admits the agent's uids and root alone on it.
pub fn bind_agent(dir: &Path) -> io::Result<std::os::unix::net::UnixListener> {
    bind_sole(dir, AGENT_NAME, true, AGENT_MODE)
        .map(|bound| bound.expect("the folder was made above when it was absent"))
}

/// Binds the one socket `name` in the folder `dir` of the host's own,
/// beside the socket folder. The folder is refused when it stands as a
/// link or a file, as a directory its group or others may write to, or as
/// a directory another account owns. When it is nowhere to be seen,
/// `make` says whether this command makes it, 0711: others may pass it
/// on their way to a path they already know, and list nothing in it.
/// With `make` off, a folder that is not there gives `None` and no
/// socket is bound: such a folder is the instance's bootstrap's to make
/// ([`MCP_DIR`]). The file is made `mode`, [`MCP_MODE`] or
/// [`AGENT_MODE`], reachable by its callers, and the host's peer check
/// admits their accounts alone, so a connection of any other account is
/// closed before it reads a frame. As [`bind`],
/// the file is bound in a stage of the host's own and moved into place,
/// a stale file is unlinked and a live host's is refused.
fn bind_sole(
    dir: &Path,
    name: &str,
    make: bool,
    mode: u32,
) -> io::Result<Option<std::os::unix::net::UnixListener>> {
    let refuse = |why: &str| {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} {why}", dir.display()),
        ))
    };
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return refuse("is not a directory, and a link is not followed");
            }
            if meta.mode() & 0o022 != 0 {
                return refuse("may be written by its group or by others");
            }
        }
        Err(why) if why.kind() == io::ErrorKind::NotFound => {
            if !make {
                return Ok(None);
            }
            std::fs::DirBuilder::new().mode(0o711).create(dir)?;
            // The mode is set outright, whatever the umask gave.
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o711))?;
        }
        Err(why) => return Err(why),
    }
    let path = dir.join(name);
    if std::fs::symlink_metadata(&path).is_ok() {
        // A socket another live host answers is not ours to unlink:
        // only a file whose process is gone is stale.
        if std::os::unix::net::UnixStream::connect(&path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("a live host answers {}", path.display()),
            ));
        }
        std::fs::remove_file(&path)?;
    }
    let stage = dir.join(".b");
    if std::fs::symlink_metadata(&stage).is_ok() {
        std::fs::remove_dir_all(&stage).or_else(|_| std::fs::remove_file(&stage))?;
    }
    std::fs::DirBuilder::new().mode(0o700).create(&stage)?;
    // The stage was made in this folder: if the folder is not the host's
    // own, the stage is not either, and nothing is bound in it.
    if std::fs::symlink_metadata(&stage)?.uid() != std::fs::symlink_metadata(dir)?.uid() {
        let _ = std::fs::remove_dir_all(&stage);
        return refuse("is not owned by the host's user");
    }
    let staged = stage.join("a");
    let listener = std::os::unix::net::UnixListener::bind(&staged)?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode))?;
    std::fs::rename(&staged, &path)?;
    let _ = std::fs::remove_dir_all(&stage);
    Ok(Some(listener))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixStream;

    /// The kept places are the dispatcher's, the console's and the MCP
    /// server's alone, one each; every socket shares the rest.
    #[test]
    fn the_kept_places_are_the_three_callers_of_the_host_alone() {
        let kept: Vec<&str> = NAMES
            .iter()
            .copied()
            .filter(|name| Serve::Caller(Socket::parse(name).expect("a socket")).keeps())
            .collect();
        assert_eq!(kept, ["dispatch.sock", "console.sock", "mcp.sock"]);
        assert!(!Serve::Agent.keeps());
        assert_eq!(KEPT, kept.len());
        assert_eq!(MAX_SHARED + KEPT, MAX_LIVE);
    }

    /// The cycle's mark moves a caller off the console's socket onto the
    /// cycles' alone, and only on its one word: a socket that serves no
    /// port the console's does not and holds no kept place.
    #[test]
    fn the_cycles_mark_moves_a_caller_onto_the_cycles_socket_alone() {
        let marked = |word: Option<&'static str>| {
            move |name: &str| {
                (name == CYCLE_MARK)
                    .then_some(word)
                    .flatten()
                    .map(str::to_string)
            }
        };
        assert_eq!(
            console_cycle_or_dispatch(&marked(Some("cycle.sock"))),
            Socket::Cycle
        );
        for word in [
            None,
            Some(""),
            Some("console.sock"),
            Some("dispatch.sock"),
            Some("cycle"),
        ] {
            assert_eq!(
                console_cycle_or_dispatch(&marked(word)),
                Socket::Console,
                "{word:?}"
            );
        }
        for word in WORLD_PORTS {
            let port = Port::parse(word).expect("a port");
            assert!(
                !serves(Socket::Cycle, port) || serves(Socket::Console, port),
                "{word}: the cycles' socket serves a port the console's does not"
            );
        }
        assert!(!Serve::Caller(Socket::Cycle).keeps());
    }

    /// The dispatcher's mark moves a caller off the console's socket onto
    /// the dispatcher's, only on its one word and only where no cycle's
    /// mark stands: the cycle's mark wins, so a run a cycle starts counts
    /// against the cycles' bound. The dispatcher's socket serves no port
    /// the console's does not.
    #[test]
    fn the_dispatchers_mark_moves_a_caller_onto_the_dispatchers_socket_unless_a_cycle_marked_it() {
        let marked = |cycle: Option<&'static str>, dispatch: Option<&'static str>| {
            move |name: &str| {
                match name {
                    CYCLE_MARK => cycle,
                    DISPATCH_MARK => dispatch,
                    _ => None,
                }
                .map(str::to_string)
            }
        };
        let dispatch = Some("dispatch.sock");
        assert_eq!(
            console_cycle_or_dispatch(&marked(None, dispatch)),
            Socket::Dispatch
        );
        assert_eq!(
            console_cycle_or_dispatch(&marked(Some("cycle.sock"), dispatch)),
            Socket::Cycle,
            "the cycle's mark wins"
        );
        for cycle in [None, Some(""), Some("console.sock"), Some("dispatch.sock")] {
            assert_eq!(
                console_cycle_or_dispatch(&marked(cycle, dispatch)),
                Socket::Dispatch,
                "{cycle:?}"
            );
        }
        for word in [
            None,
            Some(""),
            Some("console.sock"),
            Some("cycle.sock"),
            Some("dispatch"),
        ] {
            assert_eq!(
                console_cycle_or_dispatch(&marked(None, word)),
                Socket::Console,
                "{word:?}"
            );
        }
        for word in WORLD_PORTS {
            let port = Port::parse(word).expect("a port");
            assert!(
                !serves(Socket::Dispatch, port) || serves(Socket::Console, port),
                "{word}: the dispatcher's socket serves a port the console's does not"
            );
        }
        assert!(Serve::Caller(Socket::Dispatch).keeps());
    }

    /// A fresh instance directory of the host's own.
    fn temp_run(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let run = std::env::temp_dir().join(format!(
            "sk-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&run).expect("the instance directory is made");
        run
    }

    /// The socket folder of a fresh instance, mode as the bootstrap gives
    /// it. `folder` says whether the server's folder of its own stands
    /// beside it, as the bootstrap makes it.
    fn sockets(name: &str, folder: bool) -> PathBuf {
        let run = temp_run(name);
        let dir = run.join("sock");
        for (d, mode) in [(dir.as_path(), 0o750), (run.join(MCP_DIR).as_path(), 0o711)] {
            if d == run.join(MCP_DIR) && !folder {
                continue;
            }
            std::fs::create_dir_all(d).expect("the directory is made");
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(mode))
                .expect("its mode is set");
        }
        dir
    }

    #[test]
    fn the_servers_folder_holds_its_one_socket_alone() {
        let dir = sockets("one", true);
        let run = dir.parent().unwrap();
        let bound = bind(&dir).expect("the host binds");
        assert_eq!(
            bound.bound.len(),
            NAMES.len() + 1,
            "the five and the server's"
        );
        assert_eq!(
            bound.socket(NAMES.len()),
            Socket::Mcp,
            "the sixth answers as the server's"
        );
        let mut names: Vec<String> = std::fs::read_dir(run.join(MCP_DIR))
            .expect("the folder lists")
            .map(|e| {
                e.expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        assert_eq!(
            names,
            [Socket::Mcp.name().to_string()],
            "one socket and nothing else"
        );
        let file = run.join(MCP_DIR).join(Socket::Mcp.name());
        assert!(std::fs::symlink_metadata(&file)
            .expect("the socket")
            .file_type()
            .is_socket());
        assert_eq!(
            std::fs::metadata(run.join(MCP_DIR))
                .expect("the folder")
                .mode()
                & 0o022,
            0,
            "written by no group or other"
        );
        assert_eq!(
            std::fs::symlink_metadata(&file).expect("the socket").mode() & 0o777,
            0o666,
            "the login user by its group, the server's container as other"
        );
        drop(bound);
        std::fs::remove_dir_all(run).ok();
    }

    #[test]
    fn no_folder_binds_the_five_alone() {
        let dir = sockets("five", false);
        let bound = bind(&dir).expect("the host binds");
        assert_eq!(
            bound.bound.len(),
            NAMES.len(),
            "no sixth socket without the folder"
        );
        drop(bound);
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }

    #[test]
    fn a_second_start_binds_the_same_path_again_and_reaches_it() {
        let dir = sockets("again", true);
        let run = dir.parent().unwrap();
        let folder = run.join(MCP_DIR);
        let held = std::fs::symlink_metadata(&folder)
            .expect("the folder")
            .ino();
        let first = bind(&dir).expect("the host binds");
        drop(first);
        let again = bind(&dir).expect("the start again binds");
        assert_eq!(again.socket(NAMES.len()), Socket::Mcp);
        assert_eq!(
            std::fs::symlink_metadata(&folder)
                .expect("the folder")
                .ino(),
            held,
            "the folder stands over a start: only its socket is replaced"
        );
        UnixStream::connect(folder.join(Socket::Mcp.name()))
            .expect("the server reaches the socket");
        drop(again);
        std::fs::remove_dir_all(run).ok();
    }

    #[test]
    fn a_live_host_on_the_folder_socket_is_refused() {
        let dir = sockets("live", true);
        let bound = bind(&dir).expect("the host binds");
        let again = bind_sole(
            &dir.parent().unwrap().join(MCP_DIR),
            Socket::Mcp.name(),
            false,
            MCP_MODE,
        );
        let why = match again {
            Err(why) => why,
            Ok(_) => panic!("a live host's file is not ours to unlink"),
        };
        assert_eq!(why.kind(), io::ErrorKind::AlreadyExists);
        drop(bound);
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }

    /// Whether the kernel lets `uid` holding `gids` connect to a socket
    /// file of `mode` owned by `owner` and `group`: a connect needs the
    /// write bit of the one class the caller falls in, the owner's, else
    /// the group's, else the others'. Root passes on its capability.
    fn connects(mode: u32, owner: u32, group: u32, uid: u32, gids: &[u32]) -> bool {
        let bits = if uid == 0 {
            return true;
        } else if uid == owner {
            mode >> 6
        } else if gids.contains(&group) {
            mode >> 3
        } else {
            mode
        };
        bits & 0o2 != 0
    }

    /// The server's check of its own socket runs as the login user, who
    /// holds the instance's group, the socket's group: the mode lets it
    /// in. The server's container runs as the login user's uid and gid
    /// with no group beside them, so the others' bits must let it in too.
    /// The host's own user stays the owner. Any other account the mode
    /// lets reach the file is closed by the host's peer check before it
    /// reads a frame (`root_is_admitted_and_no_other_uid` in the
    /// adapter's `peer.rs`).
    #[test]
    fn the_login_user_in_the_sockets_group_and_the_container_connect() {
        let dir = sockets("group", true);
        let run = dir.parent().unwrap();
        let bound = bind(&dir).expect("the host binds");
        let file = std::fs::symlink_metadata(run.join(MCP_DIR).join(Socket::Mcp.name()))
            .expect("the socket");
        let (mode, owner, group) = (file.mode() & 0o777, file.uid(), file.gid());
        let (login, own_group) = (owner + 1, group + 1);
        assert!(
            connects(mode, owner, group, login, &[own_group, group]),
            "the login user, a member of the socket's group, is let in"
        );
        assert!(
            connects(mode, owner, group, login, &[own_group]),
            "the container's process, with no group beside its own, is let in"
        );
        assert!(
            connects(mode, owner, group, owner, &[group]),
            "the host's own user"
        );
        assert!(
            !connects(0o606, owner, group, login, &[own_group, group]),
            "the mode that left the group out shut the login user out"
        );
        assert!(
            !connects(0o660, owner, group, login, &[own_group]),
            "the group's mode alone would shut the container out"
        );
        drop(bound);
        std::fs::remove_dir_all(run).ok();
    }

    #[test]
    fn a_folder_written_by_its_group_is_refused() {
        let dir = sockets("written", true);
        let folder = dir.parent().unwrap().join(MCP_DIR);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o770))
            .expect("the folder is written by its group");
        let why = match bind(&dir) {
            Err(why) => why,
            Ok(_) => panic!("a written folder is refused"),
        };
        assert_eq!(why.kind(), io::ErrorKind::PermissionDenied);
        std::fs::remove_dir_all(dir.parent().unwrap()).ok();
    }

    #[test]
    fn the_folder_socket_writes_mints_and_credentials_nothing() {
        // The folder's socket answers on the server's port set, so over
        // it a write, a mint and a credential call are refused by the
        // table of 10.5, each by its own line.
        assert!(
            !serves(Socket::Mcp, Port::TicketWrites),
            "a ticket write reaches it not"
        );
        assert!(
            !serves(Socket::Mcp, Port::BlueprintWrites),
            "nor a blueprint write"
        );
        assert!(
            !serves(Socket::Mcp, Port::CodeHostWrites),
            "nor a code host write"
        );
        assert!(!serves(Socket::Mcp, Port::Mint), "nor a mint");
        assert!(
            !serves(Socket::Mcp, Port::Credential),
            "nor a credential call"
        );
    }

    #[test]
    fn each_world_port_reads_back_by_its_word() {
        assert_eq!(
            WORLD_PORTS.len(),
            12,
            "the ten of the world, the mint, the credential"
        );
        for word in WORLD_PORTS {
            let port = Port::parse(word).expect(word);
            assert_eq!(port.name(), word);
        }
        assert_eq!(Port::parse("runs"), Some(Port::Runs));
        for word in ["run", "Runs", "runs ", "recent", "runs.recent"] {
            assert_eq!(Port::parse(word), None, "{word:?}");
        }
    }

    #[test]
    fn the_runs_are_read_on_every_socket_but_the_plugin_gate() {
        for socket in [
            Socket::Dispatch,
            Socket::Cycle,
            Socket::Console,
            Socket::Mcp,
        ] {
            assert!(serves(socket, Port::Runs), "{socket:?}");
        }
        assert!(
            !serves(Socket::PluginGate, Port::Runs),
            "the gate reads none"
        );
        assert!(serves_agent(Port::Runs), "the agent reads them");
        assert!(Serve::Agent.serves(Port::Runs));
    }
}
