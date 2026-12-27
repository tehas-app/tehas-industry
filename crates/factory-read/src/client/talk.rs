//! The one request of a connection and the one answer to it.

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::client::conn::http1;
use hyper::header::{
    ACCEPT, AUTHORIZATION, CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, HOST, HeaderMap,
    HeaderName, HeaderValue, RETRY_AFTER, TRANSFER_ENCODING,
};
use hyper::{Request, Response, StatusCode, Uri, Version};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::time::timeout;

use super::{ANSWER_MOST, END_TIME, Failure, HEAD_MOST, REFUSAL_MOST, Said};

/// The request, the same at each try.
pub(super) struct Asked {
    pub(super) path: Uri,
    pub(super) host: HeaderValue,
    pub(super) key: HeaderValue,
}

/// What the factory said, when it is no failure yet.
pub(super) enum Heard {
    Answer(Bytes),
    /// It is busy, and when to ask again, if it says so in seconds.
    Busy(Option<Duration>),
}

/// Sends the request over `stream`, whose certificate was taken, and hears
/// the answer to its end.
pub(super) async fn ask<S>(stream: S, asked: &Asked) -> Result<Heard, Failure>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = Request::get(asked.path.clone())
        .header(HOST, asked.host.clone())
        .header(AUTHORIZATION, asked.key.clone())
        .header(ACCEPT, "application/json")
        .header(CONNECTION, "close")
        .body(Empty::<Bytes>::new())
        .map_err(|_| Failure::Unusable("the request"))?;
    let (mut sender, conn) = http1::Builder::new()
        .max_buf_size(HEAD_MOST)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|_| Failure::NotReached)?;

    let mut heard = std::pin::pin!(async {
        let answer = sender.send_request(request).await;
        hear(answer.map_err(|e| unanswered(&e))?).await
    });
    let mut conn = std::pin::pin!(conn.without_shutdown());
    let mut left = None;
    let heard = loop {
        tokio::select! {
            biased;
            heard = &mut heard => break heard?,
            over = &mut conn, if left.is_none() => left = Some(over),
        }
    };

    // The answer is whole. A byte after it is a second one, and then neither
    // is taken.
    let left = match left {
        Some(left) => left,
        None => conn.await,
    };
    let left = left.map_err(|_| Failure::NotUnderstood)?;
    let mut byte = [0];
    let mut stream = left.io.into_inner();
    let more = timeout(END_TIME, stream.read(&mut byte)).await;
    if !left.read_buf.is_empty() || matches!(more, Ok(Ok(1..))) {
        return Err(Failure::NotUnderstood);
    }
    Ok(heard)
}

/// What a connection that gave no answer means.
fn unanswered(e: &hyper::Error) -> Failure {
    if e.is_parse_too_large() {
        Failure::TooLarge
    } else if e.is_parse() {
        Failure::NotUnderstood
    } else {
        Failure::NotReached
    }
}

/// Reads `answer` to its end and says what it is.
async fn hear(answer: Response<Incoming>) -> Result<Heard, Failure> {
    let (head, body) = answer.into_parts();
    if head.version != Version::HTTP_11 || !framed(&head.headers) {
        return Err(Failure::NotUnderstood);
    }
    let status = head.status;
    if status == StatusCode::OK {
        return whole(body, ANSWER_MOST).await.map(Heard::Answer);
    }
    if !status.is_client_error() && !status.is_server_error() {
        return Err(Failure::NotUnderstood);
    }
    let body = whole(body, REFUSAL_MOST).await?;
    // A 503 with no time to come back is a factory that lacks its file.
    let after = head.headers.get(RETRY_AFTER);
    if status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::SERVICE_UNAVAILABLE && after.is_some())
    {
        return Ok(Heard::Busy(after.and_then(seconds)));
    }
    let said = Said {
        status: status.as_u16(),
        body,
    };
    Err(match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Failure::Refused(said),
        _ => Failure::Declined(said),
    })
}

/// Whether the headers say in one way where the body ends, and that it is
/// sent as it is: one length, or chunks, and no encoding.
fn framed(headers: &HeaderMap) -> bool {
    let count = |name: HeaderName| headers.get_all(name).iter().count();
    let chunks = headers
        .get(TRANSFER_ENCODING)
        .is_none_or(|v| v.as_bytes().eq_ignore_ascii_case(b"chunked"));
    chunks && count(CONTENT_LENGTH) + count(TRANSFER_ENCODING) == 1 && count(CONTENT_ENCODING) == 0
}

/// The whole of `body`, `most` bytes at most. One that names a larger length
/// is not read at all.
async fn whole(mut body: Incoming, most: usize) -> Result<Bytes, Failure> {
    use hyper::body::Body as _;
    if body.size_hint().lower() > most as u64 {
        return Err(Failure::TooLarge);
    }
    let mut all = BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| Failure::NotUnderstood)?;
        // Trailers are nothing the interface sends.
        let data = frame.into_data().map_err(|_| Failure::NotUnderstood)?;
        if data.len() > most - all.len() {
            return Err(Failure::TooLarge);
        }
        all.extend_from_slice(&data);
    }
    Ok(all.freeze())
}

/// A `Retry-After` in seconds.
fn seconds(after: &HeaderValue) -> Option<Duration> {
    let text = after.to_str().ok()?;
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| Duration::from_secs(text.parse().unwrap_or(u64::MAX)))
}
