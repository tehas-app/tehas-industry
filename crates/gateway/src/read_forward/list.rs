//! The host's list of the factories whose read interface the workshop
//! reaches: a line for each, with the server name, one space, and the address
//! and port on the bridge, such as `acme-web.incus 192.0.2.21:8083`. The host
//! writes it and puts it in place whole. It is read for each connection, so a
//! change needs no restart.
//!
//! A line that is not so shuts its own factory and no other. So do two lines
//! with one name: nothing here knows which of them is right.

use std::fs::File;
use std::io::Read;
use std::net::SocketAddrV4;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustls::pki_types::DnsName;

use super::{Refused, Setup, on_the_bridge};

/// The longest list that is read. A longer one is none.
const MOST: u64 = 64 * 1024;

/// The list at `path`, or none. Only a plain file in its own place is read,
/// and nothing else there is waited for: a pipe would hold up everybody.
fn read(path: &Path) -> Option<Vec<u8>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = Vec::new();
    let read = file.take(MOST + 1).read_to_end(&mut text).ok()?;
    (read as u64 <= MOST).then_some(text)
}

/// Where the factory called `name` is, by the list of `setup`.
pub(super) fn find(setup: &Setup, name: &str) -> Result<SocketAddrV4, Refused> {
    let text = read(&setup.factories).ok_or(Refused::NoList)?;
    // A byte that is no text spoils its own line only.
    let text = String::from_utf8_lossy(&text);
    let mut found = None;
    for (n, line) in (1..).zip(text.split_inclusive('\n')) {
        let first = line.split_whitespace().next().unwrap_or_default();
        if !first.eq_ignore_ascii_case(name) {
            continue;
        }
        if found.is_some() {
            return Err(Refused::Damaged(n));
        }
        found = Some(entry(setup, line).ok_or(Refused::Damaged(n)));
    }
    found.unwrap_or(Err(Refused::Unknown))
}

/// The address of a whole line. A line without its end may have lost the last
/// digits of its port. The address must be a machine's on the bridge: neither
/// the host's own, whose ports are not the workshop's to reach, nor the
/// workshop's.
fn entry(setup: &Setup, line: &str) -> Option<SocketAddrV4> {
    let (name, at) = line.strip_suffix('\n')?.split_once(' ')?;
    let at: SocketAddrV4 = at.parse().ok()?;
    let good = DnsName::try_from(name).is_ok()
        && !name.contains(|c: char| c.is_ascii_uppercase())
        && on_the_bridge(*setup.listen.ip(), *at.ip())
        && *at.ip() != setup.workshop
        && at.port() != 0;
    good.then_some(at)
}
