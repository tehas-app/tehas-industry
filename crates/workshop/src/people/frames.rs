//! The frames of the annexes: a person's one-use codes and the sessions they
//! are traded for (the Interface's
//! `docs/plans/2026-12-15-interface-program.md`, 3.4).
//!
//! The program asks a code for the page of an annex, bound to the challenge of
//! a verifier that the page keeps, as PKCE does. The annex trades the two for
//! a session, which it sends with its calls for the person. Code and session
//! are of one annex, by its name, and nothing at another's.
//!
//! Neither holds the person: each names the sign-in it came from, and a look
//! goes through that. So none outlives its sign-in, whichever way that ends.
//! The making, the trade and the end are each one step under the one lock.
//!
//! What a framed view asks its annex goes through industry, in a session of the
//! person there that industry makes for itself ([`People::frame_for`]) and keeps
//! for the next call. Its word is kept with it, as it is sent again; every other
//! session's is not.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use redact::Secret;
use settings::secrets::random_id;
use workshop_auth::{Person, answers};

use super::{Hashed, Held, Moment, People, SignIn};

/// How long a code is good.
const CODE_TTL: Duration = Duration::from_secs(60);
/// The most codes of one sign-in. One more drops the oldest of them.
const CODES_MAX: usize = 16;
/// How long a frame session lives without a call.
const FRAME_IDLE: Duration = Duration::from_secs(12 * 3600);
/// How long after its person's sign-in a frame session lives at the most: the
/// program's own bound, so that it holds when no word of the program comes.
const FRAME_AGE_MAX: Duration = Duration::from_secs(24 * 3600);
/// The most frame sessions of one sign-in. One more ends the one that was
/// longest without a call.
const FRAMES_MAX: usize = 128;

/// Why no code or session was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCode {
    /// The handle names nobody, or nobody any more.
    SignedOut,
    /// The system gave no random word.
    NoWord,
}

/// A code for the page of an annex, until the annex takes it.
pub(super) struct Code {
    /// The sign-in it is of.
    pub(super) of: Hashed,
    annex: String,
    challenge: String,
    made: Instant,
}

impl Code {
    fn is_over(&self, now: Moment) -> bool {
        now.steady.saturating_duration_since(self.made) >= CODE_TTL
    }
}

/// A session of an annex's page.
pub(super) struct Frame {
    /// The sign-in it is of.
    pub(super) of: Hashed,
    annex: String,
    /// Its last call.
    last: Instant,
    /// The session's word, of the one industry keeps for its own calls. It is
    /// here so that it goes with the session.
    word: Option<Secret>,
}

impl Frame {
    fn is_over(&self, now: Moment) -> bool {
        now.steady.saturating_duration_since(self.last) >= FRAME_IDLE
    }
}

impl SignIn {
    /// Whether its frames are over: with it, or at [`FRAME_AGE_MAX`].
    fn frames_are_over(&self, now: Moment) -> bool {
        self.is_over(now) || now.steady.saturating_duration_since(self.made) >= FRAME_AGE_MAX
    }
}

/// Takes the oldest of `its` out of `held` until there is room for one more
/// under `max`.
fn make_room<T>(
    held: &mut HashMap<Hashed, T>,
    max: usize,
    its: impl Fn(&T) -> bool,
    age: impl Fn(&T) -> Instant,
) {
    let mut all: Vec<(Instant, Hashed)> = held
        .iter()
        .filter(|(_, t)| its(t))
        .map(|(h, t)| (age(t), *h))
        .collect();
    let over = (all.len() + 1).saturating_sub(max);
    all.sort_by_key(|(at, _)| *at);
    for (_, oldest) in all.iter().take(over) {
        held.remove(oldest);
    }
}

impl Held {
    /// The sign-in a frame hangs on, while its frames live.
    fn of_frame(&self, of: &Hashed, now: Moment) -> Option<&SignIn> {
        let sign_in = self.sign_ins.get(of)?;
        (!sign_in.frames_are_over(now)).then_some(sign_in)
    }

    /// The session `id` of `annex` and its sign-in, while both live.
    fn frame(&self, annex: &str, id: &Hashed, now: Moment) -> Option<&SignIn> {
        let frame = self.frames.get(id).filter(|f| f.annex == annex)?;
        let sign_in = self.of_frame(&frame.of, now)?;
        (!frame.is_over(now)).then_some(sign_in)
    }

    /// Drops the codes and the sessions past their time.
    pub(super) fn sweep_frames(&mut self, now: Moment) {
        let sign_ins = &self.sign_ins;
        let over = |of: &Hashed| {
            let sign_in = sign_ins.get(of);
            sign_in.is_none_or(|s| s.frames_are_over(now))
        };
        self.codes.retain(|_, c| !c.is_over(now) && !over(&c.of));
        self.frames.retain(|_, f| !f.is_over(now) && !over(&f.of));
    }
}

impl People {
    /// A one-use code for the page of `annex`, for the person `handle` names,
    /// bound to `challenge`. The code is 64 lower-case hex digits, good for
    /// [`CODE_TTL`].
    pub fn frame_code(
        &self,
        handle: &str,
        annex: &str,
        challenge: &str,
        now: Moment,
    ) -> Result<Secret, NoCode> {
        let code = random_id().map_err(|_| NoCode::NoWord)?;
        let of = Hashed::of(handle);
        let mut held = self.held();
        if held.of_frame(&of, now).is_none() {
            return Err(NoCode::SignedOut);
        }
        make_room(&mut held.codes, CODES_MAX, |c| c.of == of, |c| c.made);
        let made = Code {
            of,
            annex: annex.to_owned(),
            challenge: challenge.to_owned(),
            made: now.steady,
        };
        held.codes.insert(Hashed::of(&code), made);
        Ok(Secret::new(code))
    }

    /// A session of `annex` for a code of its own and the verifier the code's
    /// challenge was made of. Its first try uses the code up, right or wrong.
    /// Another annex's leaves it as it is.
    pub fn frame_take(
        &self,
        annex: &str,
        code: &str,
        verifier: &str,
        now: Moment,
    ) -> Option<Secret> {
        let id = random_id().ok()?;
        let hashed = Hashed::of(code);
        let mut held = self.held();
        held.codes.get(&hashed).filter(|c| c.annex == annex)?;
        let code = held.codes.remove(&hashed)?;
        if code.is_over(now) || !answers(verifier, &code.challenge) {
            return None;
        }
        held.of_frame(&code.of, now)?;
        let of = code.of;
        make_room(&mut held.frames, FRAMES_MAX, |f| f.of == of, |f| f.last);
        let frame = Frame {
            of,
            annex: code.annex,
            last: now.steady,
            word: None,
        };
        held.frames.insert(Hashed::of(&id), frame);
        Some(Secret::new(id))
    }

    /// The session of `annex` that industry keeps for the person `handle`
    /// names, or a new one: one for each sign-in and annex. The look at the
    /// handle and the making are one step, so no session is made for one that
    /// has ended. It is a call of the session.
    pub fn frame_for(&self, handle: &str, annex: &str, now: Moment) -> Result<Secret, NoCode> {
        let of = Hashed::of(handle);
        let mut held = self.held();
        if held.of_frame(&of, now).is_none() {
            return Err(NoCode::SignedOut);
        }
        let mut frames = held.frames.values_mut();
        let its = |f: &&mut Frame| f.of == of && f.annex == annex && !f.is_over(now);
        let kept = frames.find(|f| f.word.is_some() && its(f));
        if let Some((frame, word)) = kept.and_then(|f| f.word.clone().map(|w| (f, w))) {
            frame.last = now.steady;
            return Ok(word);
        }
        let id = random_id().map_err(|_| NoCode::NoWord)?;
        make_room(&mut held.frames, FRAMES_MAX, |f| f.of == of, |f| f.last);
        let frame = Frame {
            of,
            annex: annex.to_owned(),
            last: now.steady,
            word: Some(Secret::new(id.clone())),
        };
        held.frames.insert(Hashed::of(&id), frame);
        Ok(Secret::new(id))
    }

    /// The person of the session `id` of `annex`, while it lives. It is a call
    /// of the session.
    pub fn frame_person(&self, annex: &str, id: &str, now: Moment) -> Option<Person> {
        let hashed = Hashed::of(id);
        let mut held = self.held();
        let person = held.frame(annex, &hashed, now)?.person.looked_up();
        if let Some(frame) = held.frames.get_mut(&hashed) {
            frame.last = now.steady;
        }
        Some(person)
    }

    /// Whether the session `id` of `annex` lives. An open stream asks this: it
    /// is no call of the session.
    pub fn frame_alive(&self, annex: &str, id: &str, now: Moment) -> bool {
        self.held().frame(annex, &Hashed::of(id), now).is_some()
    }

    /// Ends the session `id` of `annex`. Whether there was one.
    pub fn frame_end(&self, annex: &str, id: &str) -> bool {
        let hashed = Hashed::of(id);
        let mut held = self.held();
        let is_its = held.frames.get(&hashed).is_some_and(|f| f.annex == annex);
        is_its && held.frames.remove(&hashed).is_some()
    }
}

#[cfg(test)]
mod tests;
