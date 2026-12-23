//! The presses of a person that the Interface's program brings
//! ([`crate::inside`]), done by the functions that do them at the people's
//! address. The program has checked what a browser's request is checked for,
//! its site and the login its page names, and the socket who the person is.
//! What the person may do is asked here.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::http::StatusCode;
use hyper::Response;
use serde::Deserialize;

use super::{App, Asker, BODY_MAX, Out, Tab, Who, auth, logbook, not_found, refuse};

/// What a press is told that left no word of what came of it.
pub(crate) const LOOK_FIRST: &str =
    "It is not known whether this was done. Look before you press again.";
/// How long a press is waited for, from its call's head on, in milliseconds.
/// The program itself waits 150 seconds.
pub(super) const PRESS_WAIT: u64 = 120_000;

/// `r` as the program reads it: a failure that surely wrote nothing is a 503,
/// and any other is no 500.
async fn to_program(r: Response<Out>) -> Response<Out> {
    let status = match (r.status(), logbook::is_untouched(&r)) {
        (StatusCode::INTERNAL_SERVER_ERROR | StatusCode::BAD_GATEWAY, true) => {
            StatusCode::SERVICE_UNAVAILABLE
        }
        (StatusCode::INTERNAL_SERVER_ERROR, false) => StatusCode::BAD_GATEWAY,
        _ => return r,
    };
    *logbook::with_status(r, status, LOOK_FIRST).await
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

    /// Whether it is made from a window, which it then has to name.
    pub(crate) fn has_window(&self) -> bool {
        !matches!(self, Pressed::Milestone | Pressed::Ticket(_))
    }

    /// Whether its answer shows what the repository holds and the press does
    /// not ask who may read that by itself, as the logbook's does.
    fn shows_the_repository(&self, body: &[u8]) -> bool {
        #[derive(Deserialize)]
        struct Kind {
            kind: Option<String>,
        }
        match self {
            Pressed::Ticket(_) => {
                let read = serde_json::from_slice::<Kind>(body);
                !read.is_ok_and(|k| k.kind.as_deref() == Some("log"))
            }
            Pressed::Move => true,
            _ => false,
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

    /// How long the program's call is kept for its press.
    pub(crate) fn press_limit(&self) -> Duration {
        Duration::from_millis(self.press_wait.load(Ordering::Relaxed))
    }

    /// Refuses the press `body` when its answer would show `person` a
    /// repository they may not read.
    pub(crate) async fn may_be_shown(
        &self,
        f: &str,
        what: &Pressed,
        person: &auth::Person,
        body: &[u8],
    ) -> Result<(), Box<Response<Out>>> {
        if !what.shows_the_repository(body) {
            return Ok(());
        }
        match self.press_gate(person, f).await {
            Some(r) => Err(Box::new(
                to_program(*logbook::wrote_nothing(Box::new(r))).await,
            )),
            None => Ok(()),
        }
    }

    /// The press `body` of `person`, from the window `viewer` where it has
    /// one. What [`App::may_press`] says is asked again, just before it.
    pub(crate) async fn press(
        self: Arc<Self>,
        f: &str,
        what: &Pressed,
        person: auth::Person,
        viewer: &str,
        body: &[u8],
    ) -> Result<Response<Out>, Box<Response<Out>>> {
        self.may_press(f, what, &person)?;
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
                Arc::clone(&self).ticket_act_as(f, n, number, a, body).await
            }
            Pressed::Word => {
                let login = Some(person.login);
                self.say_as(f, self.tab(f)?, login, viewer, body)
            }
            Pressed::Wait => self.press_wait_as(f, self.tab(f)?, viewer, body),
            Pressed::Move => {
                let who = Who::Viewer(viewer.to_owned());
                self.move_queue_as(f, self.tab(f)?, who, body).await
            }
            Pressed::Control => self.control_as(f, self.tab(f)?, viewer),
        };
        Ok(to_program(done).await)
    }
}
