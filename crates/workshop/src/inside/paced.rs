//! The body of a call that has to keep coming.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::body::Bytes;
use hyper::body::{Body, Frame, SizeHint};
use tokio::time::{Instant, Sleep};

/// The body `body`, which fails when a piece of it is waited for longer than
/// `within`. Time in which nobody waits for one does not count.
pub(super) struct Paced<B> {
    body: B,
    within: Duration,
    /// When the wait for the next piece is over, while somebody waits.
    until: Option<Pin<Box<Sleep>>>,
}

impl<B> Paced<B> {
    pub(super) fn new(body: B, within: Duration) -> Paced<B> {
        Paced {
            body,
            within,
            until: None,
        }
    }
}

impl<B> Body for Paced<B>
where
    B: Body<Data = Bytes> + Unpin,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let me = &mut *self;
        if let Poll::Ready(piece) = Pin::new(&mut me.body).poll_frame(cx) {
            me.until = None;
            return Poll::Ready(piece.map(|p| p.map_err(Into::into)));
        }
        let within = me.within;
        let until = me
            .until
            .get_or_insert_with(|| Box::pin(tokio::time::sleep_until(Instant::now() + within)));
        ready!(until.as_mut().poll(cx));
        Poll::Ready(Some(Err(io::Error::from(io::ErrorKind::TimedOut).into())))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use http_body_util::{BodyExt as _, Full};
    use tokio::sync::mpsc;

    use super::*;

    struct Pieces(mpsc::UnboundedReceiver<Bytes>);

    impl Body for Pieces {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
            self.0.poll_recv(cx).map(|p| p.map(|p| Ok(Frame::data(p))))
        }
    }

    /// Slow pieces go through, however long all of them take, and one that
    /// does not come ends the body.
    #[tokio::test(start_paused = true)]
    async fn a_body_ends_when_no_piece_comes_in_time() {
        let within = Duration::from_secs(30);
        let (tx, rx) = mpsc::unbounded_channel();
        let mut body = Paced::new(Pieces(rx), within);
        let says = tokio::spawn(async move {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_secs(29)).await;
                tx.send(Bytes::from_static(b"x")).unwrap();
            }
            tx
        });
        for n in 0..5 {
            assert!(body.frame().await.unwrap().is_ok(), "{n}");
        }
        let tx = says.await.unwrap();
        tokio::time::sleep(Duration::from_secs(300)).await;
        tx.send(Bytes::from_static(b"y")).unwrap();
        assert!(body.frame().await.unwrap().is_ok(), "nobody waited");
        let from = Instant::now();
        let end = tokio::time::timeout(Duration::from_secs(99), body.frame()).await;
        assert!(end.expect("it waits for ever").unwrap().is_err());
        assert_eq!(from.elapsed().as_secs(), 30);

        let whole = Paced::new(Full::new(Bytes::from_static(b"all")), within);
        assert_eq!(whole.size_hint().exact(), Some(3));
        assert!(!whole.is_end_stream());
        assert_eq!(whole.collect().await.unwrap().to_bytes(), "all");
    }
}
