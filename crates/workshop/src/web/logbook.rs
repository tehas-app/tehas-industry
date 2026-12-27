//! "Add to logbook" on the ticket page: the text of the logbook's box,
//! posted on the ticket as the person who pressed (tehas-app/tehas-industry#3129).
//!
//! The box says "not posted" for an answer below 500, and the person then
//! posts again. So once a comment is written, or may be, no answer of this
//! press is below 500 but its success, and a press sent again under the same
//! key posts nothing more.

use super::*;
use workshop_sync::CommentKey;

/// The body of a press: a text of [`LOG_MAX`] characters as JSON, each at
/// most a pair of `\uXXXX`, and [`BODY_MAX`] for the rest of it.
pub(super) const ACT_BODY_MAX: usize = LOG_MAX * 12 + BODY_MAX;

/// What a press of the page before 2.3 is told, which names a message of the
/// ticket chat that has gone.
const OLD_PAGE: &str = "This page is from before an update. Load it again, then write to the \
     logbook in its box.";
/// What a press is told whose comment may still be on its way.
const ON_ITS_WAY: &str = "It is not known yet whether the comment is posted: it is still on its \
     way. Look at the logbook before you add it again.";
/// What a press is told that lost its sign-in after it began.
const SIGNED_OUT: &str = "Your sign-in ended before it was known whether all of this was done. Sign \
     in again, and look at the ticket before you press again.";
/// What a press is told whose comment is on the ticket, when the ticket
/// cannot be shown after it.
const POSTED_UNSEEN: &str = "The comment is posted, but the ticket could not be shown again.";

/// Marks the answer of a press that may have written something although it
/// failed: its note, or the ticket's place in the work order. It stays in the
/// server.
#[derive(Clone, Copy)]
struct Begun;

/// `r`, the refusal of a press that may have written something.
pub(super) fn begun(mut r: Box<Response<Out>>) -> Box<Response<Out>> {
    r.extensions_mut().remove::<Untouched>();
    r.extensions_mut().insert(Begun);
    r
}

/// Marks the answer of a press that failed and surely wrote nothing. It
/// stays in the server.
#[derive(Clone, Copy)]
struct Untouched;

/// The answer of a press that failed before it wrote anything.
pub(super) fn untouched(status: StatusCode, why: &str) -> Box<Response<Out>> {
    wrote_nothing(refuse(status, why))
}

/// `r` as said before a press wrote anything.
pub(super) fn wrote_nothing(mut r: Box<Response<Out>>) -> Box<Response<Out>> {
    r.extensions_mut().insert(Untouched);
    r
}

pub(super) fn is_untouched(r: &Response<Out>) -> bool {
    r.extensions().get::<Untouched>().is_some()
}

/// Marks the refusal of a press that did nothing itself, sent again while
/// the first under its key may be on its way. It stays in the server.
#[derive(Clone, Copy)]
struct FirstPending;

/// What the program is told of a press marked by [`FirstPending`]: the same as
/// where the right to read is not in doubt.
pub(super) fn first_pending(r: &Response<Out>) -> Option<Box<Response<Out>>> {
    r.extensions().get::<FirstPending>()?;
    Some(refuse(StatusCode::BAD_GATEWAY, ON_ITS_WAY))
}

/// The refusal `r` as said to the person: as it is, or as
/// [`after_writing`] when it is marked by [`begun`].
pub(super) async fn as_said(r: Box<Response<Out>>) -> Box<Response<Out>> {
    if r.extensions().get::<Begun>().is_some() {
        return after_writing(r).await;
    }
    r
}

/// The refusal `r` as said after something was written: a 502 in place of
/// anything below 500 and of a 503, for a page reads those as "nothing was
/// done".
pub(super) async fn after_writing(mut r: Box<Response<Out>>) -> Box<Response<Out>> {
    r.extensions_mut().remove::<Untouched>();
    let status = r.status();
    if status == StatusCode::UNAUTHORIZED {
        return refuse(StatusCode::BAD_GATEWAY, SIGNED_OUT);
    }
    if !status.is_client_error() && status != StatusCode::SERVICE_UNAVAILABLE {
        return r;
    }
    with_status(*r, StatusCode::BAD_GATEWAY, POSTED_UNSEEN).await
}

/// The refusal `r` as one of `status`, with its sentence, or with `or` when
/// it has none.
pub(super) async fn with_status(
    r: Response<Out>,
    status: StatusCode,
    or: &str,
) -> Box<Response<Out>> {
    refuse(status, &sentence(r, or).await)
}

/// The sentence of the refusal `r`, or `or` when it has none.
pub(super) async fn sentence(r: Response<Out>, or: &str) -> String {
    let why = refusal(r).await;
    why["error"].as_str().unwrap_or(or).to_owned()
}

/// The box's text and its key, read from the press.
struct Comment {
    text: String,
    /// The key as [`Store::claim`] keeps it.
    key: Option<String>,
}

/// `key` of the box as the store keeps it, beside the keys of Obeya's
/// comments. It begins with a space, which a key of Obeya's never does, since
/// those are trimmed: neither can be taken for the other. The text is part of
/// it, so another text under the same key is another comment.
fn kept_key(key: &str, text: &str) -> String {
    format!(" logbook {}", with_text(key, text))
}

/// `key` and the sum of `text`, so another text under one key is another.
pub(super) fn with_text(key: &str, text: &str) -> String {
    use sha2::Digest;
    let text = sha2::Sha256::digest(text.as_bytes());
    let text: String = text.iter().map(|b| format!("{b:02x}")).collect();
    format!("{key} {text}")
}

/// The key `given` by a page with its text, a `what`, trimmed, or the refusal
/// of one that is no key.
pub(super) fn key_of<'a>(given: &'a str, what: &str) -> Result<&'a str, String> {
    match given.trim() {
        "" => Err(format!("The {what} key is empty.")),
        k if k.len() > obeya::COMMENT_KEY_MAX => {
            Err(format!("That is too long for one {what} key."))
        }
        k => Ok(k),
    }
}

impl Comment {
    fn read(asked: &Value) -> Result<Comment, Box<Response<Out>>> {
        let bad = |why: &str| refuse(StatusCode::BAD_REQUEST, why);
        if asked.get("row").is_some() {
            return Err(bad(OLD_PAGE));
        }
        let Some(text) = asked["text"].as_str().map(str::trim) else {
            return Err(bad("the body is not a press"));
        };
        if text.is_empty() {
            return Err(bad("There is nothing to add to the logbook."));
        }
        if text.chars().count() > LOG_MAX {
            return Err(bad(&format!(
                "That is too long for one comment on {}.",
                port_site::entry::label()
            )));
        }
        let key = match &asked["key"] {
            Value::Null => None,
            Value::String(k) => {
                let k = key_of(k, "comment").map_err(|why| bad(&why))?;
                Some(kept_key(k, text))
            }
            _ => return Err(bad("The comment key is not a word.")),
        };
        Ok(Comment {
            text: text.to_owned(),
            key,
        })
    }
}

/// Refuses the press `body` of the logbook's box where it is no note, whatever
/// ticket it is for.
pub(super) fn is_a_note(body: &[u8]) -> Result<(), Box<Response<Out>>> {
    Comment::read(&serde_json::from_slice(body).unwrap_or_default()).map(|_| ())
}

/// The key of a comment that a press claimed.
pub(super) struct Claim<'a> {
    key: &'a str,
    /// Whether the press may free it: no other one can be on its way under it.
    own: bool,
}

impl<'a> Claim<'a> {
    /// `found` is what the claim of `key` answered, and `cut` whether the press
    /// had read a cut one. Where it had, another press may take that and be on
    /// its way, and to free the key would let a third one post.
    pub(super) fn of(key: &'a str, found: &CommentKey, cut: bool) -> Claim<'a> {
        let own = *found == CommentKey::Claimed && !cut;
        Claim { key, own }
    }
}

impl App {
    /// What the note `body` on ticket `n` of `f` is told in place of a refusal
    /// where it may have been posted before: by an earlier press under its key, or
    /// by an equal one of `person` that is on its way.
    pub(super) async fn note_before(
        &self,
        f: &str,
        n: &str,
        person: &auth::Person,
        body: &[u8],
    ) -> Option<Box<Response<Out>>> {
        let told = |why| Some(refuse(StatusCode::BAD_GATEWAY, why));
        let (t, _, number) = self.ticket_of(f, n).ok()?;
        let asked: Value = serde_json::from_slice(body).ok()?;
        if let Some(key) = Comment::read(&asked).ok()?.key {
            match self.key_claim(f, number, person, &key, true).await {
                Ok(CommentKey::Posted(_)) => return told(POSTED_UNSEEN),
                Ok(CommentKey::Pending) => return told(ON_ITS_WAY),
                Ok(CommentKey::Claimed) => {}
                Err(_) => return told(LOOK_FIRST),
            }
        }
        let by = Presser::of(person);
        let equal = t.turn(f, number).is_there(&What { by, asked });
        equal.then(|| refuse(StatusCode::BAD_GATEWAY, LOOK_FIRST))
    }

    /// The press of the logbook's box, `{"kind": "log", "text", "key"?}`, on
    /// ticket `n` of `f` as `a`. It runs to its end whatever becomes of the
    /// connection, so a comment that was posted is known under its key when
    /// the person, who saw no answer, presses again.
    pub(super) async fn press_logbook(
        self: Arc<Self>,
        f: &str,
        n: u64,
        a: Asker,
        asked: &Value,
    ) -> Result<Value, Box<Response<Out>>> {
        let comment = Comment::read(asked)?;
        let f = f.to_owned();
        let press = async move { self.log_whole(&f, n, &a, comment).await };
        tokio::spawn(press).await.unwrap_or_else(|_| {
            // The panic's own words may hold the person's text.
            eprintln!("industry-workshop: a press of the logbook's box ended early");
            Err(refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The press was cut short.",
            ))
        })
    }

    async fn log_whole(
        self: &Arc<Self>,
        f: &str,
        n: u64,
        a: &Asker,
        c: Comment,
    ) -> Result<Value, Box<Response<Out>>> {
        let (t, setup, n) = self.ticket_of(f, &n.to_string())?;
        let f = setup.factory.as_str();
        // A key that posted is answered from what was kept, whatever has
        // become of the ticket since, and posts nothing more.
        let posted = match &c.key {
            Some(key) => matches!(
                self.key_claim(f, n, &a.person, key, true).await?,
                CommentKey::Posted(_)
            ),
            None => false,
        };
        // The page shows the ticket to those who may read its repository,
        // and so does the answer of a press.
        if let Some(r) = self.read_gate(&a.person, f).await {
            let mut r = Box::new(r);
            if posted {
                return Err(after_writing(r).await);
            }
            // A doubt says nothing of the first press under the key, which
            // may have written.
            if let Some(key) = &c.key
                && reader::is_doubt(&r)
                && !matches!(
                    self.key_claim(f, n, &a.person, key, true).await,
                    Ok(CommentKey::Claimed)
                )
            {
                r.extensions_mut().insert(FirstPending);
                return Err(r);
            }
            return Err(wrote_nothing(r));
        }
        if !posted {
            self.log_once(t, setup, n, &a.person, &c).await?;
        }
        match self.view_for(t, setup, n, a).await {
            Ok(v) => Ok(v),
            Err(r) => {
                eprintln!(
                    "industry-workshop: {f}: #{n}: read after a comment: {}",
                    r.status()
                );
                Err(refuse(StatusCode::BAD_GATEWAY, POSTED_UNSEEN))
            }
        }
    }

    /// Posts `c` on `n`, once for its key. A press that wrote nothing leaves
    /// the key free for the next. One that may have written keeps it, and the
    /// next press of the same text looks for the note on the ticket first
    /// ([`ticket_chat::Cut::noted`]). A press that ended without any word,
    /// as when the workshop was stopped, holds its key for
    /// [`ticket_chat::PENDING_STALE`]; after that the same key posts.
    async fn log_once(
        &self,
        t: &Tickets,
        setup: &TicketSetup,
        n: u64,
        person: &auth::Person,
        c: &Comment,
    ) -> Result<(), Box<Response<Out>>> {
        let f = setup.factory.as_str();
        let action = queue::ticket::Action::Log {
            text: c.text.clone(),
        };
        let cut = self.cut_of(f, n, super::whose(person), &action)?;
        let claim = match &c.key {
            Some(key) => match self.key_claim(f, n, person, key, false).await? {
                CommentKey::Posted(_) => return Ok(()),
                CommentKey::Pending if cut.is_none() => {
                    return Err(refuse(StatusCode::BAD_GATEWAY, ON_ITS_WAY));
                }
                found => Some(Claim::of(key, &found, cut.is_some())),
            },
            None => None,
        };
        let done = self
            .press_on(t, setup, n, person, &action, Some(cut), |_| Ok(()))
            .await;
        let wrote = self.end_key(f, n, person, claim.as_ref(), &action, &done)?;
        match done {
            Ok(_) => Ok(()),
            Err(r) if wrote => Err(after_writing(r).await),
            Err(r) => Err(r),
        }
    }

    /// Ends `claim` as its press of `action` came to `done`: the address of a
    /// comment is kept with the key, a press that may have written keeps it
    /// waiting, and one that wrote nothing frees it where it may. The answer
    /// is whether the press may have written.
    pub(super) fn end_key(
        &self,
        f: &str,
        n: u64,
        person: &auth::Person,
        claim: Option<&Claim<'_>>,
        action: &queue::ticket::Action,
        done: &Result<String, Box<Response<Out>>>,
    ) -> Result<bool, Box<Response<Out>>> {
        let who = super::whose(person);
        let wrote = match done {
            Ok(_) => true,
            Err(r) => {
                r.extensions().get::<Begun>().is_some() || self.cut_of(f, n, who, action)?.is_some()
            }
        };
        let kept = match (claim, done) {
            (Some(c), Ok(url)) => self.store.record(f, n, who, c.key, url),
            (Some(c), Err(_)) if c.own && !wrote => self.store.release(f, n, who, c.key),
            _ => Ok(()),
        };
        if let Err(e) = kept {
            eprintln!("industry-workshop: {f}: #{n}: the comment key: {e}");
        }
        Ok(wrote)
    }

    /// [`Store::claim`] on a thread of its own, since it can wait for the
    /// write lock.
    async fn key_claim(
        &self,
        f: &str,
        n: u64,
        person: &auth::Person,
        key: &str,
        peek: bool,
    ) -> Result<CommentKey, Box<Response<Out>>> {
        let store = Arc::clone(&self.store);
        let (f, person, key) = (f.to_owned(), person.clone(), key.to_owned());
        tokio::task::spawn_blocking(move || {
            store.claim(&f, n, super::whose(&person), &key, now(), peek)
        })
        .await
        .unwrap_or_else(|_| Err("store: the comment key was not read".to_owned()))
        .map_err(|e| untouched(StatusCode::INTERNAL_SERVER_ERROR, &e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Obeya's keys are trimmed before they are kept, so none is a key of
    /// the box, and one key with two texts is two comments.
    #[test]
    fn a_key_of_the_box_is_never_one_of_obeyas() {
        let kept = kept_key("log-1", "One");
        assert_ne!(kept.trim(), kept);
        assert_ne!(kept, kept_key("log-1", "Two"));
        assert_eq!(kept, kept_key("log-1", "One"));
        assert!(!kept.contains("One"), "{kept}");
    }

    /// Whatever a page reads as "nothing was done" is a 502 once something
    /// was written, with its sentence, and the rest stays as it is.
    #[tokio::test]
    async fn no_refusal_after_a_write_says_that_nothing_was_done() {
        let ended = after_writing(refuse(StatusCode::UNAUTHORIZED, "sign in first")).await;
        assert_eq!(ended.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(refusal(*ended).await["error"], SIGNED_OUT);
        for (status, said) in [
            (StatusCode::CONFLICT, StatusCode::BAD_GATEWAY),
            (StatusCode::SERVICE_UNAVAILABLE, StatusCode::BAD_GATEWAY),
            (StatusCode::BAD_GATEWAY, StatusCode::BAD_GATEWAY),
            (StatusCode::GATEWAY_TIMEOUT, StatusCode::GATEWAY_TIMEOUT),
        ] {
            let r = after_writing(refuse(status, "It does not answer.")).await;
            assert_eq!(r.status(), said, "{status}");
            assert_eq!(
                refusal(*r).await["error"],
                "It does not answer.",
                "{status}"
            );
        }
    }
}
