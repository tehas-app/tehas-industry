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

use super::*;
use super::ask::{self, Asker};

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
