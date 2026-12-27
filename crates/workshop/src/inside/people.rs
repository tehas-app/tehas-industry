//! The calls about people (the design's 2.4 endpoints 25 to 28): how somebody
//! signs in at the code host and out again, and whether they may read a
//! factory's repository. The workshop holds each person's token and tells the
//! program the handle of their sign-in alone.
//!
//! The state of a sign-in is the program's to make and to check. The workshop
//! looks at the site itself, and makes the address the code host sends the
//! browser back to.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use interface_model::people::{
    ExchangeAsk, Exchanged, Link, LinkAsk, ReadsAnswer, ReadsWord, Secret,
};
use serde::de::DeserializeOwned;

use super::{Inside, answer, as_browser, refuse, signed_out};
use crate::people::{Moment, NoHandle};
use crate::web::{HomeRow, NoTrade, Reads, SIGN_IN_REFUSED};

/// The largest body of a call here, and how long it may take to come.
const ASK_MAX: usize = 8 << 10;
const ASK_WAIT: Duration = Duration::from_secs(5);
/// How long a trade is waited for: 5 seconds for a row whose host has just
/// started, 5 to connect to the gateway and 29 for its answer.
const TRADE_WAIT: Duration = Duration::from_secs(40);
/// The most characters of a state or a code.
const WORD_MAX: usize = 256;

const BUSY: &str = "Many sign-ins are under way. Try again in a moment.";
const FULL: &str = "There is no room for another sign-in now. Try again later.";
const NO_FACTORY: &str = "Nobody can sign in yet: this workshop has no factory.";
const STARTING: &str = "The sign-in is starting. Try again in a minute.";

/// What a call asks, or its refusal, which repeats nothing of the body.
async fn asked<T: DeserializeOwned>(req: Request) -> Result<T, Box<Response>> {
    let body = axum::body::to_bytes(req.into_body(), ASK_MAX);
    let body = tokio::time::timeout(ASK_WAIT, body).await;
    let ask = body.ok().and_then(Result::ok);
    ask.and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| no(StatusCode::BAD_REQUEST, "The call does not read."))
}

/// Whether `word` can stand in an address as it is, with `least` characters or
/// more.
fn is_word(word: &Secret, least: usize) -> bool {
    let word = word.expose();
    (least..=WORD_MAX).contains(&word.len())
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn no(status: StatusCode, title: &str) -> Box<Response> {
    Box::new(refuse(status, title))
}

fn failed(status: StatusCode) -> Box<Response> {
    no(status, SIGN_IN_REFUSED)
}

fn busy() -> Box<Response> {
    no(StatusCode::SERVICE_UNAVAILABLE, BUSY)
}

impl Inside {
    /// The site `origin` names, as the settings spell it: the landing site or
    /// the chat's, which sign in at the code host. No other does.
    fn signs_in(&self, origin: &str) -> Result<String, Box<Response>> {
        let sites = [self.app.landing_site(), self.app.chat_site()];
        let its = |site: &String| as_browser(site).is_some_and(|(own, _)| own == origin);
        let site = sites.into_iter().flatten().find(its);
        site.ok_or_else(|| no(StatusCode::BAD_REQUEST, "This site signs nobody in."))
    }
}

/// Endpoint 25: the code host's address that signs somebody in.
pub(super) async fn h_link(State(s): State<Arc<Inside>>, req: Request) -> Response {
    link(&s, req).await.unwrap_or_else(|refused| *refused)
}

async fn link(s: &Inside, req: Request) -> Result<Response, Box<Response>> {
    let ask: LinkAsk = asked(req).await?;
    let site = s.signs_in(&ask.site)?;
    if !is_word(&ask.state, 16) {
        return Err(no(StatusCode::BAD_REQUEST, "The state is not one."));
    }
    match s.app.home_row().await {
        HomeRow::Takes => {}
        HomeRow::Starting => return Err(no(StatusCode::SERVICE_UNAVAILABLE, STARTING)),
        HomeRow::None => return Err(no(StatusCode::SERVICE_UNAVAILABLE, NO_FACTORY)),
    }
    let url = s.app.sign_in_link(&site, ask.state.expose());
    let url = url.map_err(|why| {
        eprintln!("industry-workshop: {why}");
        failed(StatusCode::SERVICE_UNAVAILABLE)
    })?;
    let url = Secret::new(url);
    Ok(answer(&Link { url }))
}

/// Endpoint 26: the person of a code, by a new handle.
pub(super) async fn h_exchange(State(s): State<Arc<Inside>>, req: Request) -> Response {
    exchange(&s, req).await.unwrap_or_else(|refused| *refused)
}

async fn exchange(s: &Inside, req: Request) -> Result<Response, Box<Response>> {
    let ask: ExchangeAsk = asked(req).await?;
    let site = s.signs_in(&ask.site)?;
    if !is_word(&ask.code, 1) {
        return Err(no(StatusCode::BAD_REQUEST, "The code is not one."));
    }
    let people = s.app.people();
    let full = || {
        eprintln!("industry-workshop: the program's sign-ins are at their most, one is refused");
        no(StatusCode::SERVICE_UNAVAILABLE, FULL)
    };
    // Looked at first, so that a code is not spent for nothing.
    if !people.has_room(Moment::now()) {
        return Err(full());
    }
    let place = s.app.auth.get().and_then(|auth| auth.trade(None));
    let place = place.ok_or_else(busy)?;
    let code = ask.code.expose().to_owned();
    let traded = tokio::time::timeout(TRADE_WAIT, s.app.trade(place, &site, code)).await;
    let person = match traded.unwrap_or(Err(NoTrade::Silent)) {
        Ok(person) => person,
        Err(NoTrade::Refused) => return Err(failed(StatusCode::FORBIDDEN)),
        Err(NoTrade::Silent | NoTrade::Odd) => {
            return Err(failed(StatusCode::SERVICE_UNAVAILABLE));
        }
    };
    let now = Moment::now();
    let (login, ends) = (person.login.clone(), person.ends());
    let account = Some(person.account().to_owned()).filter(|a| !a.is_empty());
    let handle = people.open(person, now).map_err(|why| match why {
        NoHandle::Full => full(),
        NoHandle::Ending | NoHandle::NoWord => {
            eprintln!("industry-workshop: a sign-in got no handle: {why:?}");
            failed(StatusCode::SERVICE_UNAVAILABLE)
        }
    })?;
    // The first page asks this of every factory at once.
    if let Some(person) = people.person(handle.expose(), now) {
        let app = Arc::clone(&s.app);
        tokio::spawn(async move { app.readable(Some(&person)).await });
    }
    Ok(answer(&Exchanged {
        login,
        handle: Secret::new(handle.expose()),
        ends_at: Some(ends),
        account,
    }))
}

/// Endpoint 28: the sign-in of the call's handle ends, with all that hangs on
/// it. One that names nobody is as good as ended.
pub(super) async fn h_sign_out(State(s): State<Arc<Inside>>, headers: HeaderMap) -> Response {
    match s.sign_out(&headers) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(refused) => *refused,
    }
}

/// Endpoint 27: whether the person of the call, or anybody for a call with
/// none, may read `f`'s repository. A person hears `none` of a name that is
/// no factory; nobody hears `no` of it, as of a private one. A handle that names nobody is refused
/// before the factory is looked at. Where the code host refuses the person the
/// question, or is not reached for `f`, the answer is the refusal of `f`'s
/// page: asking again tells no more.
pub(super) async fn h_reads(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let person = match s.asker(&headers) {
        Ok(person) => person,
        Err(refused) => return *refused,
    };
    // A yes for nobody is of the factory's public pages, never of its chat.
    let reads = match s.app.reads(person.as_ref(), &f, None).await {
        Reads::Yes => ReadsWord::Yes,
        Reads::No => ReadsWord::No,
        Reads::Unsure | Reads::Shut => match s.app.shut(person.as_ref(), &f).await {
            Some(refused) => return refused,
            None => ReadsWord::Unsure,
        },
        // The pinned model has no word for it yet.
        Reads::NoFactory => return answer(&serde_json::json!({"reads": "none"})),
        Reads::SignedOut => return signed_out(),
    };
    answer(&ReadsAnswer { reads })
}
