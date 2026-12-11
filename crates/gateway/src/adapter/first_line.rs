//! The first line of a request on the adapter listener, read before hyper
//! reads it. hyper's target parser drops a `#` and all after it, so the
//! gate could not see a raw `#` the path rules refuse; the line as the
//! client sent it is read here, with a time limit and a length cap, and
//! every byte read is handed back to hyper unchanged ([`Replay`]).
//!
//! The listener serves one request per connection, so the one line read
//! here is the line of the one request the connection carries.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::{Buf, Bytes};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use super::UPSTREAM_ERROR;
use super::gate::PROTOCOL;

/// The most bytes read before the first line's end: hyper's own limit on
/// a request's head (its default read buffer, which the listener sets
/// again by this name), so no line the gate could be given is cut, and a
/// line hyper would refuse is refused here first.
pub(crate) const MAX: usize = 8192 + 4096 * 100;

/// How long the first line may take after the handshake. A factory sends
/// its request line in one short write right after its handshake, so 5 s
/// is ample; the head's own limit then runs for the rest of the head.
pub(crate) const TIME: Duration = Duration::from_secs(5);

/// How long a refusal of the first line has to be written.
const REFUSAL_WRITE: Duration = Duration::from_secs(2);

/// The first line read: every byte read so far, and whether the line
/// itself held a raw `#`.
pub(crate) struct Read {
    pub(crate) bytes: Vec<u8>,
    pub(crate) raw_hash: bool,
}

/// Why no first line was read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// More than [`MAX`] bytes and no line end.
    OverLong,
    /// No line end within [`TIME`].
    Late,
    /// The client closed, or the read failed, before a line end.
    Gone,
}

/// Read `io` up to the end of the first request line, which is the first
/// line that is not empty (the parser skips empty lines before it).
pub(crate) async fn read<S: AsyncRead + Unpin>(
    io: &mut S,
    max: usize,
    time: Duration,
) -> Result<Read, Stop> {
    let mut bytes = Vec::new();
    // Where the line starts, past the empty lines, and how far it is
    // scanned for its end.
    let (mut start, mut scanned) = (0, 0);
    let found = tokio::time::timeout(time, async {
        let mut chunk = vec![0u8; 8192];
        loop {
            while scanned < bytes.len() {
                let b = bytes[scanned];
                scanned += 1;
                if start + 1 == scanned && matches!(b, b'\r' | b'\n') {
                    start = scanned;
                } else if b == b'\n' {
                    return Ok(scanned - 1);
                }
            }
            if bytes.len() > max {
                return Err(Stop::OverLong);
            }
            // Never past one byte over the cap.
            let want = (max + 1 - bytes.len()).min(chunk.len());
            match io.read(&mut chunk[..want]).await {
                Ok(0) | Err(_) => return Err(Stop::Gone),
                Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await
    .map_err(|_| Stop::Late)??;
    let raw_hash = bytes[start..found].contains(&b'#');
    Ok(Read { bytes, raw_hash })
}

/// Answer `400` on `io` for a first line that was not read, with the word
/// [`PROTOCOL`] as every refusal of the gate, and close it. A client that
/// is gone or does not read in time gets nothing.
pub(crate) async fn refuse<S: AsyncWrite + Unpin>(io: &mut S, why: &str) {
    let text = format!(
        "HTTP/1.1 400 Bad Request\r\ncontent-type: text/plain\r\n{UPSTREAM_ERROR}: {PROTOCOL}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{why}\n",
        why.len() + 1
    );
    let _ = tokio::time::timeout(REFUSAL_WRITE, async {
        io.write_all(text.as_bytes()).await?;
        io.shutdown().await
    })
    .await;
}

/// A stream that gives back the bytes read before it, then the stream's
/// own; writes go to the stream.
pub(crate) struct Replay<S> {
    read: Bytes,
    io: S,
}

impl<S> Replay<S> {
    pub(crate) fn new(read: Vec<u8>, io: S) -> Replay<S> {
        Replay {
            read: Bytes::from(read),
            io,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Replay<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.read.has_remaining() {
            let n = this.read.len().min(buf.remaining());
            buf.put_slice(&this.read[..n]);
            this.read.advance(n);
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.io).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Replay<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write(cx, buf)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().io).poll_shutdown(cx)
    }
}
