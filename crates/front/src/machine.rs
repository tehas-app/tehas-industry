//! Where a factory's machine is: its address on the Incus bridge, from
//! `incus query /1.0/instances/<name>/state`.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

/// How long an address is kept before Incus is asked again, in seconds.
pub const KEEP: i64 = 60;
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
/// The container's own interface. Inside it Docker adds bridges of its
/// own, whose addresses the proxy cannot reach.
const INTERFACE: &str = "eth0";

pub trait Machines: Send + Sync {
    /// The address of factory `name`'s machine.
    fn address(&self, name: &str) -> impl Future<Output = io::Result<IpAddr>> + Send;
}

/// The machine's global address on `eth0`, IPv4 first, from the answer of
/// `incus query /1.0/instances/<name>/state`.
pub fn address_from_state(state: &[u8]) -> Option<IpAddr> {
    let v: serde_json::Value = serde_json::from_slice(state).ok()?;
    let addresses = v
        .get("network")?
        .get(INTERFACE)?
        .get("addresses")?
        .as_array()?;
    let global = |family: &str| {
        addresses.iter().find_map(|a| {
            let ok = a.get("family")?.as_str()? == family && a.get("scope")?.as_str()? == "global";
            ok.then(|| a.get("address")?.as_str()?.parse().ok())
                .flatten()
        })
    };
    global("inet").or_else(|| global("inet6"))
}

/// The machines of the `incus` backend: one container per factory, named
/// after the project.
pub struct Incus;

impl Machines for Incus {
    async fn address(&self, name: &str) -> io::Result<IpAddr> {
        let child = Command::new("incus")
            .args(["query", &format!("/1.0/instances/{name}/state")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("incus: {e}")))?;
        let out = tokio::time::timeout(QUERY_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "incus: no answer in time"))??;
        if !out.status.success() {
            return Err(io::Error::other(format!(
                "incus query {name}: {}",
                out.status
            )));
        }
        address_from_state(&out.stdout)
            .ok_or_else(|| io::Error::other(format!("{name}: no global address on {INTERFACE}")))
    }
}

/// Addresses already asked for, by factory.
#[derive(Default)]
pub struct Kept {
    addresses: HashMap<String, (IpAddr, i64)>,
}

impl Kept {
    pub fn get(&self, name: &str, now: i64) -> Option<IpAddr> {
        self.addresses
            .get(name)
            .filter(|(_, at)| now >= *at && now - at < KEEP)
            .map(|(a, _)| *a)
    }

    pub fn put(&mut self, name: &str, address: IpAddr, now: i64) {
        self.addresses.insert(name.to_owned(), (address, now));
    }

    /// Forget an address that could not be reached; the machine may have
    /// a new one.
    pub fn forget(&mut self, name: &str) {
        self.addresses.remove(name);
    }
}
