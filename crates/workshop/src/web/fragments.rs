//! The poll of Obeya's bridge fragments ([`crate::fragment`]). The bridge
//! answer reads only settings and what is kept, so it stays fast however
//! Obeya is doing: this asks Obeya in the background and keeps each
//! factory's last good fragment, which [`fragment::merge`] uses while it is
//! fresh.
//!
//! Obeya is asked through Caddy on the bridge's own address
//! ([`settings::bridge::obeya_door`]), with the `Host` its site is served
//! under: the workshop's container and Obeya's are port isolated and cannot
//! reach each other directly. The key stays on the host's bridge, whatever
//! `[annex.obeya] url`'s scheme.

use super::ask::{self, Asker};
use super::*;

impl App {
    /// Asks Obeya for each factory's fragment now, and every
    /// [`fragment::POLL`] after, for as long as the workshop runs. Without
    /// Obeya's access it returns at once.
    pub async fn keep_fragments(self: Arc<Self>) {
        if self.obeya.get().is_none() {
            return;
        }
        let client = asker();
        loop {
            self.fragments_round(&client).await;
            tokio::time::sleep(fragment::POLL).await;
        }
    }

    /// One round of [`App::keep_fragments`], for a test that will not wait
    /// for the poll.
    pub async fn read_fragments(&self) {
        self.fragments_round(&asker()).await;
    }

    async fn fragments_round(&self, client: &Asker) {
        let Some(o) = self.obeya.get() else {
            return;
        };
        for f in o.served() {
            let fault = match ask_fragment(client, o, f).await {
                Ask::Read(kept) => {
                    lock(&self.fragments).insert(f.to_owned(), kept);
                    None
                }
                // Obeya does not serve it now: nothing of it is shown.
                Ask::NotServed => {
                    lock(&self.fragments).remove(f);
                    None
                }
                // Down, slow or malformed: the last good one ages out.
                Ask::Failed(kind) => Some(kind),
            };
            self.fragment_fault(f, fault);
        }
    }

    /// Logs a failed ask of Obeya by its kind only, never the key or the
    /// body, and only when the kind changes, so a poll that stays broken
    /// says so once and not every round.
    fn fragment_fault(&self, f: &str, fault: Option<String>) {
        ask::fault_said(
            &self.fragment_faults,
            f,
            fault,
            |f, kind| format!("industry-workshop: {f}: Obeya's bridge fragment: {kind}"),
            |f| format!("industry-workshop: {f}: Obeya's bridge fragment is read again"),
        );
    }
}

#[derive(Debug)]
enum Ask {
    Read(fragment::Kept),
    NotServed,
    /// Why, in one word or two: `timeout`, `refused`, `status <n>`,
    /// `malformed`, or `no door`.
    Failed(String),
}

async fn ask_fragment(client: &Asker, o: &workshop_sync::obeya::ObeyaAccess, f: &str) -> Ask {
    let failed = |kind: &str| Ask::Failed(kind.to_owned());
    let raw = ask::ask_obeya(
        client,
        o,
        &format!("/bridge/{f}.json"),
        true,
        fragment::BODY_MAX,
        fragment::TIMEOUT,
    )
    .await;
    match raw {
        ask::Raw::Ok(body) => {
            fragment::read(&body, f, now()).map_or_else(|| failed("malformed"), Ask::Read)
        }
        // Obeya answers 404 for it, which the round reads as not served.
        ask::Raw::NotFound => Ask::NotServed,
        // A body over the cap or broken mid-read reads as malformed here,
        // and a request that could not be made: the last good fragment
        // ages out under any of them.
        ask::Raw::TooLarge | ask::Raw::BrokenBody | ask::Raw::CannotAsk => failed("malformed"),
        ask::Raw::Timeout => failed("timeout"),
        ask::Raw::Refused => failed("refused"),
        ask::Raw::NoDoor => failed("no door"),
        ask::Raw::Status(status) => Ask::Failed(format!("status {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::asker;
    use std::net::SocketAddr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use workshop_sync::obeya::ObeyaAccess;

    const ORIGIN: &str = "https://obeya.example.org";
    const KEY: &str = "test-key";
    const FACTORY: &str = "acme-api";

    /// A door answering every ask with these bytes, then closing.
    async fn canned_door(response: Vec<u8>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let response = response.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                            break;
                        }
                        head.push(byte[0]);
                    }
                    let _ = stream.write_all(&response).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        door
    }

    fn access(door: SocketAddr, key: &str) -> ObeyaAccess {
        ObeyaAccess::new(ORIGIN.to_owned(), key.to_owned())
            .with_factories(vec![FACTORY.to_owned()])
            .with_door(door)
    }

    /// A 200 answer with this body, head included.
    fn answered(body: &[u8]) -> Vec<u8> {
        let mut response =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn malformed(ask: &Ask) -> bool {
        matches!(ask, Ask::Failed(kind) if kind == "malformed")
    }

    #[tokio::test]
    async fn a_fresh_answer_is_read() {
        let time = chrono::Utc::now().to_rfc3339();
        let body = format!(
            "{{\"fragment\":{},\"factory\":\"{FACTORY}\",\"time\":\"{time}\"}}",
            fragment::VERSION
        );
        let door = canned_door(answered(body.as_bytes())).await;
        assert!(matches!(
            ask_fragment(&asker(), &access(door, KEY), FACTORY).await,
            Ask::Read(_)
        ));
    }

    #[tokio::test]
    async fn an_answer_over_the_cap_folds_to_malformed() {
        // A real, fresh fragment padded past the cap: the read would
        // keep it, so only the cap can refuse this answer.
        let time = chrono::Utc::now().to_rfc3339();
        let pad = "x".repeat(fragment::BODY_MAX + 512);
        let body = format!(
            "{{\"fragment\":{},\"factory\":\"{FACTORY}\",\"time\":\"{time}\",\"pad\":\"{pad}\"}}",
            fragment::VERSION
        );
        assert!(
            body.len() > fragment::BODY_MAX,
            "the pad must exceed the cap"
        );
        let door = canned_door(answered(body.as_bytes())).await;
        let ask = ask_fragment(&asker(), &access(door, KEY), FACTORY).await;
        assert!(malformed(&ask), "{ask:?}");
    }

    #[tokio::test]
    async fn an_answer_broken_mid_read_folds_to_malformed() {
        // The head promises 1000 bytes; ten come, then the door closes.
        let mut response = b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n".to_vec();
        response.extend_from_slice(b"0123456789");
        let door = canned_door(response).await;
        let ask = ask_fragment(&asker(), &access(door, KEY), FACTORY).await;
        assert!(malformed(&ask), "{ask:?}");
    }

    #[tokio::test]
    async fn an_unreadable_answer_folds_to_malformed() {
        let door = canned_door(answered(b"not json")).await;
        let ask = ask_fragment(&asker(), &access(door, KEY), FACTORY).await;
        assert!(malformed(&ask), "{ask:?}");
    }

    #[tokio::test]
    async fn an_ask_that_cannot_be_made_folds_to_malformed() {
        // A key the header builder cannot take: no request goes out, and
        // the poll still reads the fault as malformed.
        let door = canned_door(Vec::new()).await;
        let ask = ask_fragment(&asker(), &access(door, "bad key\n"), FACTORY).await;
        assert!(malformed(&ask), "{ask:?}");
    }
}
