//! The presses of a person that the Interface's program brings
//! ([`crate::inside`]), done by the functions that do them at the people's
//! address. The program has checked what a browser's request is checked for,
//! its site and the login its page names, and the socket who the person is.
//! What the person may do is asked here.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use hyper::Response;
use serde::Deserialize;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::{
    App, Asker, BODY_MAX, Out, Tab, Window, auth, in_doubt, kit, lock, logbook, not_found,
    readable, reader, refuse,
};

/// The kind of an answer that could not be found out who may read a factory:
/// a doubt, and no word on the person.
pub(crate) const UNSURE: &str = "unsure";

/// The kind of an answer that it cannot be found out who may read a factory,
/// and that asking again does not help.
const NO_WAY_TO_TELL: &str = "no-way-to-tell";

/// What a press is told that left no word of what came of it.
pub(crate) const LOOK_FIRST: &str =
    "It is not known whether this was done. Look before you press again.";
/// How long a press is waited for, from its call's head on, in milliseconds.
/// The program itself waits 150 seconds.
pub(super) const PRESS_WAIT: u64 = 120_000;

/// Whether a doubt of this status says itself why there is no word on the
/// person: the code host refuses them the question, or the workshop does not
/// reach it for the factory. The page has the same status and sentence.
fn says_why(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::FORBIDDEN | StatusCode::SERVICE_UNAVAILABLE
    )
}

/// The doubt `r` with its sentence, as a problem of `status` and `kind`.
async fn doubt(r: Response<Out>, status: StatusCode, kind: &str) -> Response<Out> {
    let why = logbook::sentence(r, readable::NO_ANSWER).await;
    kit(site::problem(status, kind, &why))
}

/// The refusal `r` of a gate as the program reads it: of a doubt that asking
/// again does not help, its page's own word or [`NO_WAY_TO_TELL`].
async fn told(r: Response<Out>) -> Response<Out> {
    let status = r.status();
    match reader::is_doubt(&r) {
        true if says_why(status) => doubt(r, status, site::kind_of(status)).await,
        true if status == StatusCode::NOT_FOUND => {
            doubt(r, StatusCode::SERVICE_UNAVAILABLE, NO_WAY_TO_TELL).await
        }
        true => doubt(r, StatusCode::SERVICE_UNAVAILABLE, UNSURE).await,
        false => r,
    }
}

/// `r` as the program reads it: a failure that surely wrote nothing is a 503,
/// one that ran out of time too, and any other is no 500.
async fn to_program(r: Response<Out>) -> Response<Out> {
    if let Some(told) = logbook::first_pending(&r) {
        return *told;
    }
    let status = match (r.status(), logbook::is_untouched(&r)) {
        (
            StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::GATEWAY_TIMEOUT,
            true,
        ) => StatusCode::SERVICE_UNAVAILABLE,
        (StatusCode::INTERNAL_SERVER_ERROR, false) => StatusCode::BAD_GATEWAY,
        _ => return r,
    };
    *logbook::with_status(r, status, LOOK_FIRST).await
}

/// A call of the program, as the press it brought sees it. The press is no
/// part of the call, so that it runs to its end without it, and learns here
/// that the call is over while it only waits: for the answer whether its person
/// may still read the repository, once its body is here, or for its turn.
#[derive(Default)]
pub(crate) struct Call {
    stand: Mutex<Stand>,
    over: Notify,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Stand {
    /// The press does not wait.
    #[default]
    Free,
    /// It does.
    Waits,
    /// The call is over.
    Over,
}

impl Call {
    /// The call is over. True when its press was waiting: it is not made then,
    /// and answers at once.
    pub(crate) fn ends(&self) -> bool {
        let was = std::mem::replace(&mut *lock(&self.stand), Stand::Over);
        self.over.notify_one();
        was == Stand::Waits
    }

    /// Waits for `turn`, or an answer, as long as the call lasts. None when that
    /// is over first: the press must not be made then.
    pub(super) async fn waits<T>(&self, turn: impl Future<Output = T>) -> Option<T> {
        self.stands(Stand::Waits)?;
        let turn = tokio::select! {
            biased;
            () = self.over.notified() => return None,
            turn = turn => turn,
        };
        self.stands(Stand::Free)?;
        Some(turn)
    }

    /// Sets how the press stands, or None when the call is over.
    fn stands(&self, now: Stand) -> Option<()> {
        let mut stand = lock(&self.stand);
        if *stand == Stand::Over {
            return None;
        }
        *stand = now;
        Some(())
    }
}

/// Which press of a factory it is.
pub(crate) enum Pressed {
    /// On its Milestones view.
    Milestone,
    /// On the ticket of this number, as the path has it.
    Ticket(String),
    /// The operator's word in its chat.
    Word,
    /// A row of what waits.
    Wait,
    /// A move in its queue.
    Move,
    /// Control of its chat.
    Control,
}

impl Pressed {
    pub(crate) fn body_max(&self) -> usize {
        match self {
            Pressed::Ticket(_) => logbook::ACT_BODY_MAX,
            _ => BODY_MAX,
        }
    }

    /// How long its body may take, as at the people's address.
    pub(crate) fn body_time(&self) -> Duration {
        match self {
            Pressed::Ticket(_) => reader::LOG_TIME,
            _ => super::PRESS_TIME,
        }
    }

    /// Whether it is made from a window, which it then has to name.
    pub(crate) fn has_window(&self) -> bool {
        !matches!(self, Pressed::Milestone | Pressed::Ticket(_))
    }

    /// The number of the ticket that the press `body` is a note for the logbook
    /// of.
    fn note(&self, body: &[u8]) -> Option<&str> {
        #[derive(Deserialize)]
        struct Kind {
            kind: Option<String>,
        }
        match self {
            Pressed::Ticket(n) => {
                let read = serde_json::from_slice::<Kind>(body).ok()?;
                (read.kind.as_deref() == Some("log")).then_some(n)
            }
            _ => None,
        }
    }
}

impl App {
    fn tab(&self, f: &str) -> Result<&Tab, Box<Response<Out>>> {
        let tab = self.board.tabs.get(f);
        tab.ok_or_else(|| Box::new(not_found()))
    }

    /// Refuses a press on what there is not, and one that `person` may not
    /// make whatever its body says.
    pub(crate) fn may_press(
        &self,
        f: &str,
        what: &Pressed,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        match what {
            Pressed::Milestone => {
                let there = self.milestone_setup(f).is_some();
                there.then_some(()).ok_or_else(|| Box::new(not_found()))
            }
            Pressed::Ticket(n) => self.ticket_of(f, n).map(|_| ()),
            _ => {
                self.tab(f)?;
                self.operator_as(f, person.clone()).map(|_| ())
            }
        }
    }

    /// Why `person` may not read `f`'s repository, or None when they may, as
    /// the program reads it: where it could not be found out, the page's own
    /// refusal if the code host lets the person ask for nothing or is not
    /// reached for `f`, [`NO_WAY_TO_TELL`] if it finds no account of theirs,
    /// and else [`UNSURE`], whatever the code host said instead. A factory without a chat refuses as its page does.
    pub(crate) async fn program_gate(
        self: &Arc<Self>,
        person: &auth::Person,
        f: &str,
    ) -> Option<Response<Out>> {
        if let Some(refused) = self.not_a_labeller(person, f) {
            return Some(refused);
        }
        Some(told(self.read_gate(person, f).await?).await)
    }

    /// What the program is told in place of [`reader::Reads::Unsure`] where
    /// asking again about `person` and `f` tells no more
    /// ([`reader::Reads::Shut`]), or None where it may.
    pub(crate) async fn shut(
        &self,
        person: Option<&auth::Person>,
        f: &str,
    ) -> Option<Response<Out>> {
        Some(told(self.shut_page(person?, f)?).await)
    }

    /// How long the program's call is kept for its press.
    pub(crate) fn press_limit(&self) -> Duration {
        Duration::from_millis(self.press_wait.load(Ordering::Relaxed))
    }

    /// Refuses the press of a `person` who may not read `f`'s repository, and
    /// then what [`App::may_press`] does, before its body is here. Where the
    /// first cannot be found out a press on a ticket goes on to its body, since
    /// one for the logbook may have posted before and then says so, and so does
    /// one on a factory that is not there: [`App::may_be_shown`] refuses the
    /// others.
    pub(crate) async fn may_begin(
        &self,
        f: &str,
        what: &Pressed,
        person: &auth::Person,
    ) -> Result<(), Box<Response<Out>>> {
        match self.press_gate(person, f).await {
            None => self.may_press(f, what, person),
            Some(r) if reader::is_doubt(&r) && matches!(what, Pressed::Ticket(_)) => {
                let may = self.may_press(f, what, person);
                may.or_else(|r| match r.status() {
                    StatusCode::NOT_FOUND => Ok(()),
                    _ => Err(r),
                })
            }
            Some(r) => Err(Box::new(told(r).await)),
        }
    }

    /// Refuses the press `body` of a `person` who may not read `f`'s
    /// repository, or whose `call` ends while that is asked. A note for the
    /// logbook that may have been posted before is told that.
    ///
    /// A note waits for the right here, so that several on one ticket do not wait
    /// one behind the other. It asks again when it has its turn, just before it is
    /// posted ([`App::ticket_act_as`]).
    pub(crate) async fn may_be_shown(
        self: &Arc<Self>,
        f: &str,
        what: &Pressed,
        person: &auth::Person,
        body: &[u8],
        call: &Call,
    ) -> Result<(), Box<Response<Out>>> {
        let note = what.note(body);
        if note.is_some() {
            logbook::is_a_note(body)?;
        }
        match call.waits(self.press_gate(person, f)).await {
            Some(None) => return Ok(()),
            Some(Some(r)) if !reader::is_doubt(&r) => return Err(Box::new(r)),
            // In doubt, or its call is over.
            _ => {}
        }
        if let Some(n) = note
            && let Some(before) = self.note_before(f, n, person, body).await
        {
            return Err(before);
        }
        Err(Box::new(told(in_doubt::refused()).await))
    }

    /// The press `body` of `person`, from the window `viewer` where it has
    /// one, brought by `call`. What [`App::may_press`] says is asked again, just
    /// before it.
    pub(crate) async fn press(
        self: Arc<Self>,
        f: &str,
        what: &Pressed,
        person: auth::Person,
        viewer: &str,
        body: &[u8],
        call: &Call,
    ) -> Result<Response<Out>, Box<Response<Out>>> {
        let came = Instant::now();
        let who = person.clone();
        self.may_press(f, what, &person)?;
        let window = Window::of(viewer, Some(&person));
        let done = match what {
            Pressed::Milestone => {
                let m = self.milestones.get();
                let m = m.and_then(|m| Some((m, m.setups.get(f)?)));
                let m = m.ok_or_else(|| Box::new(not_found()))?;
                let auth = self.auth.get().ok_or_else(|| {
                    let why = "Nobody signs in here.";
                    refuse(StatusCode::SERVICE_UNAVAILABLE, why)
                })?;
                self.press_milestone_as(f, m, (auth, &person), body).await
            }
            Pressed::Ticket(n) => {
                let (_, _, number) = self.ticket_of(f, n)?;
                let a = Asker { person };
                let app = Arc::clone(&self);
                app.ticket_act_as(f, n, number, a, body, Some(call)).await
            }
            Pressed::Word => {
                let login = Some(person.login);
                self.say_as(f, self.tab(f)?, login, &window, body)
            }
            Pressed::Wait => self.press_wait_as(f, self.tab(f)?, &window, body),
            Pressed::Move => {
                let tab = self.tab(f)?;
                self.move_queue_as(f, tab, Some((window, Some(person.login))), body)
                    .await
            }
            Pressed::Control => self.control_as(f, self.tab(f)?, &window),
        };
        if logbook::is_untouched(&done) && reader::is_doubt(&done) {
            // Told outside its turn, which others wait for.
            return Ok(told(self.told_in_doubt(&who, came).await).await);
        }
        Ok(to_program(done).await)
    }
}

#[cfg(test)]
mod tests {
    use interface_inside::{Inside, PersonHandle, PressError};

    use super::*;

    /// A call that ends in the instant its press gets the turn was told that
    /// the press is not made, so it must not be.
    #[tokio::test]
    async fn a_turn_that_comes_as_the_call_ends_is_not_taken() {
        let call = Call::default();
        let turn = async { assert!(call.ends(), "it waits") };
        assert!(call.waits(turn).await.is_none());
    }

    /// Who waits longest for a press is who asked first: the page, then its
    /// program, then the workshop, whose whole time holds the wait for the
    /// turn on a ticket. So each is told by the next one how it ended.
    #[tokio::test(start_paused = true)]
    async fn a_press_ends_here_before_its_program_and_its_page_give_up() {
        let dir = testing::TestDir::new("press-times");
        let socket = dir.path().join("ui.sock");
        let _silent = tokio::net::UnixListener::bind(&socket).unwrap();
        let call = interface_inside::Call::none().person(PersonHandle::new("made-up"));
        let began = tokio::time::Instant::now();
        let got = Inside::new(&socket)
            .act_on_ticket("acme-web", 9, "{}".into(), &call)
            .await;
        assert!(matches!(got, Err(PressError::NotKnown { .. })), "{got:?}");
        let program = began.elapsed().as_millis() as u64;

        let mut files = interface_pages::assets::FILES.iter();
        let page = files.find(|a| a.path == interface_pages::assets::PAGE_PRESS_WIRE_JS);
        let page = str::from_utf8(page.unwrap().bytes).unwrap();
        let (_, page) = page.split_once("export const PRESS_MS = ").unwrap();
        let page: u64 = page.split_once(';').unwrap().0.parse().unwrap();

        assert!(
            PRESS_WAIT < program && program < page,
            "{PRESS_WAIT} {program} {page}"
        );
    }

    /// A failure that surely wrote nothing is a 503 with its own sentence,
    /// whichever it was. One that may have written stays not known.
    #[tokio::test]
    async fn a_failure_that_wrote_nothing_is_told_from_one_that_may_have() {
        let why = "It took too long.";
        for (failed, untouched, told) in [
            (500, true, 503),
            (502, true, 503),
            (503, true, 503),
            (504, true, 503),
            (409, true, 409),
            (500, false, 502),
            (502, false, 502),
            (504, false, 504),
        ] {
            let status = StatusCode::from_u16(failed).unwrap();
            let r = match untouched {
                true => logbook::untouched(status, why),
                false => refuse(status, why),
            };
            let r = to_program(*r).await;
            assert_eq!(r.status().as_u16(), told, "{failed} {untouched}");
            assert_eq!(logbook::sentence(r, "").await, why, "{failed}");
        }
    }
}
