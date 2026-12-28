//! The first message of a TLS connection, read for its server name and kept
//! as it came. rustls reads it, and no TLS is ended by that: it is asked for
//! no answer, and has no certificate to give one with.

use rustls::server::Acceptor;
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

use super::Refused;

/// The most that is read before the hello is whole. The readers' own have
/// some hundred bytes, and one with a post-quantum key under 2 KiB.
pub(super) const MOST: usize = 8 * 1024;

/// What a caller sent up to its whole hello, and the name in it.
pub(super) struct Hello {
    /// A DNS name in lower case.
    pub(super) name: String,
    /// Every byte that was read, for the factory.
    pub(super) bytes: Vec<u8>,
}

/// Reads the hello of `caller`. rustls refuses one that names a server twice
/// or by what is no DNS name.
pub(super) async fn read(caller: &mut TcpStream) -> Result<Hello, Refused> {
    let mut acceptor = Acceptor::default();
    let mut bytes = Vec::new();
    let mut buffer = [0; 2048];
    loop {
        let room = buffer.len().min(MOST - bytes.len());
        if room == 0 {
            return Err(Refused::TooLong);
        }
        let n = caller.read(&mut buffer[..room]).await.unwrap_or(0);
        if n == 0 {
            return Err(Refused::NotHello);
        }
        bytes.extend_from_slice(&buffer[..n]);
        let mut fresh = &buffer[..n];
        while !fresh.is_empty() {
            if !matches!(acceptor.read_tls(&mut fresh), Ok(1..)) {
                return Err(Refused::NotHello);
            }
            // The alert that rustls would answer with is dropped.
            if let Some(hello) = acceptor.accept().map_err(|_| Refused::NotHello)? {
                let name = hello.client_hello().server_name().map(str::to_owned);
                let name = name.ok_or(Refused::NoName)?;
                return Ok(Hello { name, bytes });
            }
        }
    }
}
