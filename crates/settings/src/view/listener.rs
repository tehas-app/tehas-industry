//! The adapter listener's defaults, in their one place: the gateway and
//! the host both read these words and never keep a second table. Where
//! `[gateway]` names `adapter_listen`, `adapter_name` and the certificate
//! pair, those are used; where it names none, these stand.

use crate::Settings;

/// The default name the hosts reach the adapter listener by, when
/// `[gateway]` names none.
pub const LISTENER_NAME: &str = "adapter.industry.internal";
/// The listener's port beside that name.
pub const LISTENER_PORT: u16 = 8481;
/// The loopback address the listener stands on when the host has no
/// bridge at all: with no `[gateway]` there is no bridge, so the rows,
/// units of the host itself, are the only clients.
pub const LISTENER_LOOPBACK: &str = "127.0.0.1";
/// The certificate industry makes itself, where the settings name none:
/// the place the host's provisioning writes it.
pub const LISTENER_CERT_PATH: &str = "/etc/industry/adapter/listener.pem";
/// That certificate's private key.
pub const LISTENER_CERT_KEY_PATH: &str = "/etc/industry/adapter/listener.key";

/// The adapter listener as `[gateway]` names it, or the defaults. Returns
/// the name, the port, and the one address the hosts are allowed to
/// reach. Every industry has the listener: no reading of it is absent.
pub fn listener_of(s: &Settings) -> (String, u16, String) {
    match s.gateway.as_ref() {
        Some(g) => {
            let name = g
                .adapter_name
                .clone()
                .unwrap_or_else(|| LISTENER_NAME.to_owned());
            match g.adapter_listen {
                Some(at) => (name, at.port(), at.ip().to_string()),
                None => (name, LISTENER_PORT, g.listen.ip().to_string()),
            }
        }
        None => (
            LISTENER_NAME.to_owned(),
            LISTENER_PORT,
            LISTENER_LOOPBACK.to_owned(),
        ),
    }
}
