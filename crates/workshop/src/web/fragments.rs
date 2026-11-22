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
//! `[obeya] url`'s scheme.

use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;

use super::*;

type Asker = Client<net::Https, Full<Bytes>>;

impl App {
    /// Asks Obeya for each factory's fragment now, and every
    /// [`fragment::POLL`] after, for as long as the workshop runs. Without
    /// Obeya's access it returns at once.
    pub async fn keep_fragments(self: Arc<Self>) {
        if self.obeya.get().is_none() {
            return;
        }
        let client: Asker = Client::builder(TokioExecutor::new()).build(net::https());
        loop {
            self.fragments_round(&client).await;
            tokio::time::sleep(fragment::POLL).await;
        }
    }

    /// One round of [`App::keep_fragments`], for a test that will not wait
    /// for the poll.
    pub async fn read_fragments(&self) {
        let client: Asker = Client::builder(TokioExecutor::new()).build(net::https());
        self.fragments_round(&client).await;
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
        let mut faults = lock(&self.fragment_faults);
        match fault {
            Some(kind) if faults.get(f) != Some(&kind) => {
                eprintln!("industry-workshop: {f}: Obeya's bridge fragment: {kind}");
                faults.insert(f.to_owned(), kind);
            }
            Some(_) => {}
            None => {
                if faults.remove(f).is_some() {
                    eprintln!("industry-workshop: {f}: Obeya's bridge fragment is read again");
                }
            }
        }
    }
}

enum Ask {
    Read(fragment::Kept),
    NotServed,
    /// Why, in one word or two: `timeout`, `refused`, `status <n>`,
    /// `malformed`, or `no door`.
    Failed(String),
}

async fn ask_fragment(client: &Asker, o: &workshop_sync::obeya::ObeyaAccess, f: &str) -> Ask {
    let failed = |kind: &str| Ask::Failed(kind.to_owned());
    // Told no door, nothing is asked: no key goes where it was not meant to.
    let Some(door) = o.door() else {
        return failed("no door");
    };
    let Ok(req) = Request::get(format!("http://{door}/bridge/{f}.json"))
        .header(header::HOST, o.authority())
        .header("x-industry-obeya", o.key())
        .body(Full::new(Bytes::new()))
    else {
        return failed("malformed");
    };
    let answer = async {
        let Ok(resp) = client.request(req).await else {
            return Err("refused");
        };
        let status = resp.status();
        let body = Limited::new(resp.into_body(), fragment::BODY_MAX)
            .collect()
            .await
            .map_err(|_| "malformed")?
            .to_bytes();
        Ok((status, body))
    };
    match tokio::time::timeout(fragment::TIMEOUT, answer).await {
        Err(_) => failed("timeout"),
        Ok(Err(kind)) => failed(kind),
        Ok(Ok((StatusCode::OK, body))) => {
            fragment::read(&body, f, now()).map_or_else(|| failed("malformed"), Ask::Read)
        }
        Ok(Ok((StatusCode::NOT_FOUND, _))) => Ask::NotServed,
        Ok(Ok((status, _))) => Ask::Failed(format!("status {}", status.as_u16())),
    }
}
