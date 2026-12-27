//! The calls that are of every factory: each is answered from the board as
//! the person of the call may see it ([`Seen`]), or as anybody may for a call
//! with none. A function here is handed that and nothing else, and [`of`] says
//! beside each answer what it was made from.

use std::future::Future;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use workshop_auth::Person;

use super::{Inside, answer, reading, refuse, said, signed_out, unread};
use crate::ui::{self, usage::Panel};
use crate::web::{self, Seen, SignedOut};

/// The header that says whether the word on some factory is still missing, and
/// the mark of the set the answer was made from
/// ([`crate::web::Seen::may`]).
const SEEN: &str = "x-industry-seen";

/// `r` with [`SEEN`], where it is an answer.
pub(super) fn marked(mut r: Response, seen: &Seen) -> Response {
    if r.status() == StatusCode::OK {
        let mark = HeaderValue::try_from(seen.may().mark());
        r.headers_mut()
            .insert(SEEN, mark.expect("a word and digits"));
    }
    r
}

impl Inside {
    /// The board for the person of a call, or for nobody.
    pub(super) async fn seen(&self, person: Option<&Person>) -> Result<Seen, Box<Response>> {
        let seen = self.app.seen(person).await;
        seen.map_err(|SignedOut| Box::new(signed_out()))
    }
}

type Answering = std::pin::Pin<Box<dyn Future<Output = Response> + Send>>;

/// The handler of a call that `draw` answers.
pub(super) fn of(
    draw: fn(&Seen) -> Response,
) -> impl Fn(State<Arc<Inside>>, HeaderMap) -> Answering + Clone + Send + Sync + 'static {
    move |State(s), headers| {
        Box::pin(async move {
            let seen = match s.asker(&headers) {
                Ok(person) => s.seen(person.as_ref()).await,
                Err(refused) => Err(refused),
            };
            said(seen.map(|seen| marked(draw(&seen), &seen)))
        })
    }
}

/// The status as the pages read it, from the loop's last. Beside the rows go
/// the cycles that run in each whole pool, and that the disk guard holds.
pub(super) fn status(seen: &Seen) -> Response {
    let Some(status) = seen.status() else {
        return unread("The status");
    };
    match status.drawn() {
        Ok(v) => answer(&v),
        Err(e) => {
            eprintln!("industry-workshop: {e}");
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The status does not read.",
            )
        }
    }
}

/// The gate's last answer of the token use. Beside it goes the last line of
/// seconds, while it is new enough to draw, so that a page has its graph
/// before its stream begins, and the colours the board keeps for the models of
/// both, which a program that starts anew does not know.
pub(super) fn usage(seen: &Seen) -> Response {
    seen.usage_view(|panel, failed| {
        let last = match panel {
            Panel::Read {
                usage,
                book,
                age,
                live,
                ..
            } => {
                let sent = ui::UsageSent {
                    answer: usage.answer(),
                    live_line: *live,
                    colours: book,
                };
                Some((answer(&sent), *age))
            }
            Panel::Unread | Panel::Unavailable => None,
        };
        reading("the token use", last, failed)
    })
}

pub(super) fn known(seen: &Seen) -> Response {
    answer(&ui::known(&seen.known()))
}

/// What millwright did, of the last read that worked.
pub(super) fn activity(seen: &Seen) -> Response {
    let kept = seen.activity();
    let age = kept
        .last
        .as_ref()
        .map(|(_, at)| seen.at().saturating_sub(*at));
    let acts = ui::activity(&kept).acts;
    let last = acts.zip(age).map(|(acts, age)| (answer(&acts), age.max(0)));
    reading("millwright's activity", last, kept.failed)
}

/// The line's table, worked out now from the status's records.
pub(super) fn line(seen: &Seen) -> Response {
    match seen.status() {
        Some(status) => answer(&ui::line_rows(&status.view, seen.at())),
        None => unread("The status"),
    }
}

/// The tabs of the chat, for anybody signed in.
pub(super) async fn h_factories(State(s): State<Arc<Inside>>, headers: HeaderMap) -> Response {
    let seen = match s.person(&headers) {
        Ok(person) => s.seen(Some(&person)).await,
        Err(refused) => Err(refused),
    };
    said(seen.map(|seen| marked(web::factories(&seen), &seen)))
}
