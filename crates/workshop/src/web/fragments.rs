//! The poll of Obeya's bridge fragments ([`crate::fragment`]). The bridge
//! answer reads only settings and what is kept, so it stays fast however
//! Obeya is doing: this asks Obeya in the background and keeps each
//! factory's last good fragment, which [`fragment::merge`] uses while it is
//! fresh.
//!
//! Obeya is asked at its fixed address on the host's bridge, with the
//! `Host` its site is served under, never through the public site: its key
//! never leaves the host, whatever `[obeya] url`'s scheme.

use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;

use super::*;

type Asker = Client<web_kit::Https, Full<Bytes>>;

impl App {
    /// Asks Obeya for each factory's fragment now, and every
    /// [`fragment::POLL`] after, for as long as the workshop runs. Without
    /// Obeya's access it returns at once.
    pub async fn keep_fragments(self: Arc<Self>) {
        if self.obeya.get().is_none() {
            return;
        }
        let client: Asker = Client::builder(TokioExecutor::new()).build(web_kit::https());
        loop {
            self.fragments_round(&client).await;
            tokio::time::sleep(fragment::POLL).await;
        }
    }

    /// One round of [`App::keep_fragments`], for a test that will not wait
    /// for the poll.
    pub async fn read_fragments(&self) {
        let client: Asker = Client::builder(TokioExecutor::new()).build(web_kit::https());
        self.fragments_round(&client).await;
    }

    async fn fragments_round(&self, client: &Asker) {
        let Some(o) = self.obeya.get() else {
            return;
        };
        for f in o.served() {
            match ask_fragment(client, o, f).await {
                Ask::Read(kept) => {
                    lock(&self.fragments).insert(f.to_owned(), kept);
                }
                // Obeya does not serve it now: nothing of it is shown.
                Ask::NotServed => {
                    lock(&self.fragments).remove(f);
                }
                // Down, slow or malformed: the last good one ages out.
                Ask::Failed => {}
            }
        }
    }
}

enum Ask {
    Read(fragment::Kept),
    NotServed,
    Failed,
}

async fn ask_fragment(client: &Asker, o: &auth::ObeyaAccess, f: &str) -> Ask {
    // Told no door, nothing is asked: no key goes where it was not meant to.
    let Some(door) = o.door() else {
        return Ask::Failed;
    };
    let Ok(req) = Request::get(format!("http://{door}/bridge/{f}.json"))
        .header(header::HOST, o.authority())
        .header("x-industry-obeya", o.key())
        .body(Full::new(Bytes::new()))
    else {
        return Ask::Failed;
    };
    let answer = async {
        let resp = client.request(req).await.ok()?;
        let status = resp.status();
        let body = Limited::new(resp.into_body(), fragment::BODY_MAX)
            .collect()
            .await
            .ok()?
            .to_bytes();
        Some((status, body))
    };
    match tokio::time::timeout(fragment::TIMEOUT, answer).await {
        Ok(Some((StatusCode::OK, body))) => {
            fragment::read(&body, f, now()).map_or(Ask::Failed, Ask::Read)
        }
        Ok(Some((StatusCode::NOT_FOUND, _))) => Ask::NotServed,
        _ => Ask::Failed,
    }
}
