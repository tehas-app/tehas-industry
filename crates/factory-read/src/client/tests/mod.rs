//! The client against a server that means it harm.

mod answers;
mod hostile;
pub(crate) mod server;
mod times;
mod trust;

use std::sync::Arc;

use redact::Secret;
use rustls::pki_types::UnixTime;
use rustls::time_provider::TimeProvider;

use super::{Ask, Client, Failure, Pin};
use server::{Pair, Say, Server};

/// The key of the tests, in the factory's form and made up here.
const KEY: &str = "tehasr_0a1b2c3d_made-up-for-the-tests-and-good-for-nothing0";
const PATH: &str = "/v1/status?stage=queued";
const NAME: &str = "acme-web.factory.invalid";
/// The tests' clock.
const NOW: i64 = 1_800_000_000;

fn key() -> Secret {
    Secret::new(KEY)
}

/// A clock that stands, or that has no time.
#[derive(Debug)]
struct Stands(Option<i64>);

impl TimeProvider for Stands {
    fn current_time(&self) -> Option<UnixTime> {
        let since = u64::try_from(self.0?).unwrap();
        Some(UnixTime::since_unix_epoch(std::time::Duration::from_secs(
            since,
        )))
    }
}

/// A pin of `pair`, good for a day of the tests' clock.
fn pin(pair: &Pair) -> Pin {
    Pin {
        spki: pair.spki,
        ends: NOW + 86_400,
    }
}

/// A client of `server` that trusts `pins`, at the tests' clock.
fn client_with(server: &Server, pins: Vec<Pin>) -> Client {
    Client::with_clock(server.at, NAME, pins, Arc::new(Stands(Some(NOW)))).unwrap()
}

/// What the client makes of a factory that says `say`, and the factory.
async fn told(say: Vec<Say>) -> (Result<bytes::Bytes, Failure>, Server) {
    let pair = Pair::make();
    let pins = vec![pin(&pair)];
    let server = Server::start(pair.config(), say).await;
    let got = client_with(&server, pins)
        .read(&key(), PATH, Ask::Facts)
        .await;
    (got, server)
}

/// A whole answer: `head`, a line for each, then its length and `body`.
pub(crate) fn answer(head: &str, body: &[u8]) -> Vec<u8> {
    let length = body.len();
    let head = head.replace('\n', "\r\n");
    let mut all = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\n\r\n").into_bytes();
    all.extend_from_slice(body);
    all
}

/// The pin of `pair` as the factory's commands write it.
pub(crate) fn pin_text(pair: &Pair) -> String {
    pair.spki.iter().map(|b| format!("{b:02x}")).collect()
}
