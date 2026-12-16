//! The five sockets, one per caller, and their fixed port sets (plugin
//! spec 10.5: "One socket per caller, no confused deputy"). Callers are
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

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The five socket files, by name, in the order the host binds them.
pub const NAMES: [&str; 5] = [
    "dispatch.sock",
    "cycle.sock",
    "console.sock",
    "mcp.sock",
    "plugin-gate.sock",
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
    /// The cycle mint: the host is asked to mint the cycle's token
    /// through the upstream (tehas-factory #4421 G2a). No handle and
    /// no site method: it is served on the cycle's and the console's
    /// sockets alone, whose peer is any process of the instance's
    /// login user, and never under `site`, which the MCP server and
    /// the plugin gate also hold. No caller on a read socket can ask
    /// the host for a token.
    Mint,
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
            "mint" => Port::Mint,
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
            Port::Mint => "mint",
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
/// site methods. `board` stays off the gate's set until a call needs it
/// (the host answers `board` by the ports' default join over handles the
/// gate holds none of).
pub fn serves(socket: Socket, port: Port) -> bool {
    match socket {
        Socket::Cycle | Socket::Console => true,
        // The mint is no dispatcher's port: only the two sockets a cycle
        // works on serve it (10.5, #4421 G2a).
        Socket::Dispatch => port != Port::Mint,
        Socket::Mcp => !matches!(
            port,
            Port::TicketWrites | Port::BlueprintWrites | Port::CodeHostWrites | Port::Mint
        ),
        Socket::PluginGate => matches!(port, Port::Site | Port::Identity),
    }
}

/// The ten port words the world exports, in the order the mains' laws of
/// their sockets walk them when they open every port on their own socket.
///
/// The laws' own reading, named for their builds alone: the default-off
/// `test-ports` feature of this crate, which the four binaries enable for
/// their test builds, opens this name and [`opened_port`].
#[cfg(any(feature = "test-ports", test))]
pub const WORLD_PORTS: [&str; 10] = [
    "site",
    "tickets",
    "ticket-writes",
    "blueprints",
    "blueprint-writes",
    "code-host",
    "code-host-writes",
    "identity",
    "board",
    "mint",
];

/// Whether one port, opened as `caller` over `socket` on a host served
/// under `sock_dir`, stands opened: the read every main's law of its own
/// socket makes when it holds each port to the table of 10.5.
///
/// The nine ports of the world open through the site's own method under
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
    }
}

/// The listeners of the five sockets, in [`NAMES`]' order.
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
    bound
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
