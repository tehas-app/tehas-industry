//! Who a call is for. The program says it with a handle, a word the
//! workshop made for one sign-in, and never with a login; a call with none
//! is for nobody signed in. What a person or nobody may read is asked of the
//! same gate as the people's own address (`web/reader.rs`), and the
//! program's own question before a page does not stand in for it.

use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use workshop_auth::Person;

use super::{Inside, refuse, signed_out};
use crate::people::{Moment, People};

/// The person's handle.
pub(super) const PERSON: &str = "x-industry-person";
/// The window's id: it names a window, never a person.
pub(super) const VIEWER: &str = "x-industry-viewer";

/// The person a handle was made for.
pub type Handles = Arc<dyn Fn(&str) -> Option<Person> + Send + Sync>;

/// Those of `people`, each until it ends.
pub fn handles_of(people: Arc<People>) -> Handles {
    Arc::new(move |handle| people.person(handle, Moment::now()))
}

/// What a call that wants a person says to nobody, and one of a factory
/// that is not open to anyone, there or not: the two read the same.
pub(super) fn sign_in() -> Box<Response> {
    Box::new(refuse(StatusCode::UNAUTHORIZED, "sign in first"))
}

/// The handle a call names, or None for nobody. One that is no text is
/// refused, and never taken for nobody, and so are two.
pub(super) fn handle(headers: &HeaderMap) -> Result<Option<&str>, Box<Response>> {
    let mut handles = headers.get_all(PERSON).iter();
    let handle = match (handles.next(), handles.next()) {
        (None, _) => return Ok(None),
        (Some(h), None) => h.to_str().ok(),
        (Some(_), Some(_)) => None,
    };
    handle.map(Some).ok_or_else(|| Box::new(signed_out()))
}

impl Inside {
    /// The person of a call, or None for nobody. A handle the workshop does
    /// not know is refused, and never taken for nobody.
    pub(super) fn asker(&self, headers: &HeaderMap) -> Result<Option<Person>, Box<Response>> {
        let Some(handle) = handle(headers)? else {
            return Ok(None);
        };
        let person = (self.handles)(handle);
        person.map(Some).ok_or_else(|| Box::new(signed_out()))
    }

    /// Ends the sign-in a call names, there or not. More than one handle and
    /// each of them ends.
    pub(super) fn sign_out(&self, headers: &HeaderMap) -> Result<(), Box<Response>> {
        let mut handles = headers.get_all(PERSON).iter().peekable();
        if handles.peek().is_none() {
            return Err(sign_in());
        }
        let people = self.app.people();
        handles
            .filter_map(|h| h.to_str().ok())
            .for_each(|h| people.end(h));
        Ok(())
    }

    /// The person of a call that is for somebody signed in.
    pub(super) fn person(&self, headers: &HeaderMap) -> Result<Person, Box<Response>> {
        self.asker(headers)?.ok_or_else(sign_in)
    }

    /// Refuses a call for whoever may not read `f`'s repository. A public one
    /// anybody may read, signed in or not and whatever the code host says of
    /// the person: this is for what is shown of it to anybody, and
    /// [`Inside::reader`] for its chat and its tickets.
    pub(super) async fn may_read(&self, headers: &HeaderMap, f: &str) -> Result<(), Box<Response>> {
        match self.asker(headers)? {
            Some(person) => match self.reads(&person, f).await {
                Err(r) if r.status() != StatusCode::UNAUTHORIZED && self.app.open_to_anyone(f) => {
                    Ok(())
                }
                read => read,
            },
            None if self.app.open_to_anyone(f) => Ok(()),
            None => Err(sign_in()),
        }
    }

    /// The person of a call that is for a reader of `f`'s repository.
    pub(super) async fn reader(
        &self,
        headers: &HeaderMap,
        f: &str,
    ) -> Result<Person, Box<Response>> {
        let person = self.person(headers)?;
        self.reads(&person, f).await?;
        Ok(person)
    }

    /// `stream`, the answer of a call with `headers` on factory `f`, for as long
    /// as the call would be let in: until the handle ends, or until its person
    /// may not read `f` any more. Nobody has such a stream.
    pub(super) fn held(self: Arc<Self>, stream: Response, headers: HeaderMap, f: &str) -> Response {
        let person = match self.person(&headers) {
            Ok(person) => person,
            Err(refused) => return *refused,
        };
        let app = Arc::clone(&self.app);
        let lives = move || matches!(self.asker(&headers), Ok(Some(_)));
        app.held_for(stream, person, lives, f)
    }

    async fn reads(&self, person: &Person, f: &str) -> Result<(), Box<Response>> {
        match self.app.program_gate(person, f).await {
            // The code host takes their token no more, and the sign-in that
            // held it has ended.
            Some(r) if r.status() == StatusCode::UNAUTHORIZED => Err(Box::new(signed_out())),
            Some(refused) => Err(Box::new(refused)),
            None => Ok(()),
        }
    }
}
