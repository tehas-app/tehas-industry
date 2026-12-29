//! What industry answers the Interface's program, written down: the book
//! `tests/fixtures/inside-answers.json`. For each call of the program's client
//! it has the answer in each named state, as its status, its content type, the
//! headers that the client reads, and each field by its path with its kind. The
//! names of the Interface's made-up industry can be held to it.
//!
//! An entry is one call in one state, all of it from one answer. Nothing of two
//! states is put together, so a recording made by an entry is one that comes.
//! `sometimes` stands at a field that one element of a list has and another has
//! not, or one event of a stream and not another of its name. A field that is null,
//! and a list with nothing in it, say no more than that.
//!
//! The book is not the whole of what industry answers:
//!
//! - Under `not_seen_here` stands what is known to be missing: answers that industry
//!   has code for and that no state here shows, each with the test beside the book
//!   that holds its status, not always its sentence, or with the word that there is
//!   none. That list is not complete
//!   and does not say that it is. An answer that is neither in the book nor on the
//!   list may come all the same.
//! - It says how an answer is made, not what the program makes of it. Whether the
//!   program reads the answers under `not_judged` rightly, nobody has looked at
//!   for this book. A line goes out of [`NOT_JUDGED`] when a test holds it, as
//!   `inside_framed_calls.rs` does the relay.
//! - Nothing holds the Interface's own recordings to it yet: one that is wrong
//!   there is red in no test (tehas-app/tehas-interface#115).
//! - It does not hold the order of the fields, the values, and whether the answers
//!   of two calls fit each other.
//!
//! The test never writes the book. [`write_the_book`] does, for a change that is
//! meant: read what it changes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::header::HeaderMap;
use interface_inside::CALLS;
use serde_json::{Map, Value, json};
use tehas_ports::fake::{BoardOp, Fault, Faulty, Op};
use tehas_ports::{Outcome, Passing, Sent};
use testing::TestDir;
use tokio::net::UnixStream;
use workshop::Moment;
use workshop::web::BODY_MAX;
use workshop_auth::{Person, challenge};

use crate::doors::send;
use crate::inside::{State, Workshop, own_uid};
use crate::inside_held as held;
use crate::inside_people::{Row, STATE, door, landing};
use crate::inside_presses as presses;
use crate::inside_public::{VERIFIER, workshop};
use crate::inside_reads::{READER, SECOND, STRANGER, rig, rig_of, set_live};
use crate::inside_relay::{self, Annex, Does, PIECE, SOON};
use crate::support::{FACTORY, OBEYA, OFF};

const WINDOW: &str = "w0123456789abcdef01234567";
const PERSON: &str = "x-industry-person";
const VIEWER: &str = "x-industry-viewer";
/// The command that writes the book anew.
const WRITE: &str = "INSIDE_ANSWERS=write cargo test -p workshop --test it \
     inside_answers::write_the_book -- --ignored";

/// The headers that the client reads beside the content type.
const READ: [&str; 5] = [
    "age",
    "x-industry-annex-status",
    "x-industry-read-failed",
    "x-industry-relay",
    "x-industry-seen",
];

/// Those that it does not, each with why. A header on neither list is told.
const NOT_READ: [(&str, &str); 6] = [
    ("cache-control", "the program says itself what may be kept"),
    ("content-length", "of the one connection"),
    ("content-security-policy", "the program sets its own"),
    ("date", "of the moment"),
    ("transfer-encoding", "of the one connection"),
    ("x-content-type-options", "the program sets its own"),
];

/// Answers that industry has code for and no state here shows, one on a line: the
/// numbers of the calls, the status and the kind, the sentence or in brackets what
/// it says, and the test beside the book that holds the status of such an answer,
/// not always its sentence, or `none`. One that a state does show is told, but for
/// one in brackets, where only a field that is named can be looked for. `none` for a call is a path or a method that is
/// no call. The annexes' port is not the program's socket, and what it says of a
/// connection stands here for that reason alone.
const NOT_SEEN: &str = "\
none | 404 no-such-call | There is no such call. | inside_calls::a_call_that_is_not_there_says_so
none | 405 no-such-call | This call has no such method. | inside_calls::a_call_that_is_not_there_says_so
the annexes' port | 403 forbidden | This address may not ask here. | inside_public::a_good_key_does_not_let_a_stranger_in
the annexes' port | 503 unavailable | Too many of your calls are open here. Try again later. | inside_public::no_annex_takes_the_places_of_others
the annexes' port | 503 unavailable | Too many of your event streams are open here. Try again later. | inside_public::no_annex_takes_the_places_of_others
2 | pools[].factories[].limit_at | (a factory that was told of its limit) | inside_state_boards::the_status_is_drawn_the_same_by_both_in_each_state
2 | 500 internal | The status does not read. | none
4 10-17 | 403 forbidden | Only this factory's labellers may see its page here: ask one of them. | inside_presses::a_factory_without_a_chat_is_read_by_its_labellers_alone
4 27 | 503 unavailable | the workshop does not reach GitHub for this factory | inside_people::a_factory_that_is_not_reached_is_told_to_a_person
14 | 503 unavailable | the workshop does not reach GitHub for this factory | inside_presses::alike::a_press_does_not_say_why_where_a_read_does
10-13 15-17 | 503 unavailable | the workshop does not reach GitHub for this factory | none
10-17 | 503 unsure | GitHub was asked to read the repository: GitHub does not allow it | inside_reads::a_code_host_that_does_not_answer_lets_nobody_in
10-17 | 503 unsure | GitHub was asked to read the repository: it changed meanwhile | inside_reads::a_code_host_that_does_not_answer_lets_nobody_in
10-17 | 503 unsure | GitHub would not read the repository | inside_reads::a_code_host_that_does_not_answer_lets_nobody_in
12-17 | 503 unsure | GitHub was asked to read the repository: GitHub no longer takes the adapter's app's token | inside_reads::a_code_host_that_does_not_answer_lets_nobody_in
14 | 503 no-way-to-tell | There is nothing here by that name. | inside_presses::alike::a_press_does_not_say_why_where_a_read_does
12 | 502 bad-gateway | (what the code host said to the read of the ticket) | none
12 | 503 unavailable | There is no place to read the factory just now. Try again in a moment. | ticket_page::without_a_place_to_read_the_factory_the_page_and_the_press_say_so
14-16 | 500 internal | (what the store said) | none
17 | 500 internal | (what the store said) | web::a_waits_row_that_cannot_be_read_is_not_answered_as_an_empty_deck
14 | 400 bad-request | after is not a number | inside_reads::the_lines_begin_after_the_one_named
15 | 400 bad-request | after is not a number | none
15 | 400 bad-request | tail is not a number | web::stream_with_a_bad_tail_is_400
15 | 400 bad-request | viewer is missing or not a viewer id | inside_reads::two_windows_are_none
18 20-24 | 401 sign-in | sign in first | inside_presses::a_press_is_for_one_person_who_is_signed_in
18 20-24 | 408 bad-request | The press took too long. | inside_presses::a_call_whose_body_stays_away_is_let_go
18 20-24 | 400 bad-request | The press does not read. | none
18 | 504 internal | It is not known whether this was done. Look before you press again. | inside_presses::a_slow_press_is_not_known_and_goes_on
20 | 504 internal | It is not known whether this was done. Look before you press again. | inside_presses::a_press_that_waited_and_had_its_turn_is_not_known
21-24 | 504 internal | It is not known whether this was done. Look before you press again. | none
20 | 502 bad-gateway | It is not known whether this was done. Look before you press again. | inside_presses::an_answer_that_may_be_kept_is_not_known
18 21-24 | 502 bad-gateway | It is not known whether this was done. Look before you press again. | none
21-24 | 400 bad-request | The call names no window. | inside_presses::a_press_of_the_chat_names_its_window
24 | 413 too-large | The press is too long. | inside_presses::a_press_is_as_long_as_its_kind_may_be
18 | 400 bad-request | The page did not say which version it showed. Load it again. | inside_presses::a_release_names_the_version_the_page_showed
18 | 409 conflict | The page showed <n>.<n>.<n>, but the next release is <n>.<n>.<n>. Load the page again. | inside_presses::a_release_names_the_version_the_page_showed
18 | 409 conflict | The page showed another version, but the next release is <n>.<n>.<n>. Load the page again. | inside_presses::a_release_names_the_version_the_page_showed
18 | 409 conflict | Your account cannot write to this repository. | inside_presses::a_pull_over_the_socket_is_of_a_person_on_the_list_who_may_write
18 | 409 conflict | only a milestone between next and the backlog can be dropped | inside_presses::a_press_that_does_not_fit_says_why_and_does_nothing
18 | 409 conflict | (another no of a press on the milestones: of their state) | none
18 | 502 bad-gateway | (how much was done is not known, and what the code host said) | inside_presses::a_token_the_code_host_refuses_ends_the_sign_in
18 | 503 unavailable | the milestone of #<n>: GitHub could not be reached | inside_presses::a_failure_before_the_first_write_says_that_nothing_was_done
18 | 503 unavailable | GitHub is not set up here | inside_states::whom_the_code_host_answers_again_presses_by_both
18 | 503 unavailable | Nobody signs in here. | none
20 | 400 bad-request | There is nothing to add to the logbook. | inside_presses::by_the_program::a_press_that_is_refused_is_the_same_from_both
20 | 400 bad-request | the issue number is not a number from <n> to <n> | ticket_page::an_issue_number_out_of_range_is_400_and_unknown_is_404
20 | 400 bad-request | the question is not a number | ticket_page::a_press_goes_to_the_question_it_names_alone
20 | 400 bad-request | the body is not a close | none
20 | 400 bad-request | This page is from before an update. Load it again, then write to the logbook in its box. | none
20 | 403 forbidden | An answer is given as the account signed in, not as another. | ticket_page::the_answer_press_goes_to_tehas_answer_from_the_ticket_page
20 | 409 conflict | There is no ticket #<n> here. | inside_presses::a_close_whose_app_is_refused_names_the_factorys_sign_in
20 | 409 conflict | (another no of a press on a ticket: of its state, or of who may press) | ticket_page::a_press_on_a_locked_ticket_is_refused
20 | 413 too-large | the request is too big | inside_presses::a_press_is_as_long_as_its_kind_may_be
20 | 502 bad-gateway | It is not known whether the factory has the answer. Look at the ticket before you press again. | inside_presses::an_answer_that_may_be_kept_is_not_known
20 | 502 bad-gateway | It is not known yet whether the comment is posted: it is still on its way. Look at the logbook before you add it again. | inside_presses::a_note_sent_again_in_doubt_is_told_that_the_first_is_on_its_way
20 | 502 bad-gateway | The comment is posted, but the ticket could not be shown again. | inside_presses::a_press_that_is_done_and_not_shown_is_no_refusal
20 | 502 bad-gateway | GitHub was asked to read the repository: GitHub could not be reached | inside_presses::a_press_whose_right_ends_while_it_waits_is_not_made
20 | 502 bad-gateway | (the code host stopped in the middle, and what it said) | inside_presses::a_hold_that_may_be_written_is_never_told_as_not_done
20 | 503 unavailable | GitHub could not be reached just now. Look again in a minute. | inside_presses::a_failure_before_the_first_write_says_that_nothing_was_done
20 | 503 unavailable | GitHub does not take the factory's own sign-in. Look again in a minute. | inside_presses::a_close_whose_app_is_refused_names_the_factorys_sign_in
20 | 503 unavailable | The factory could not keep the answer. Try again. | inside_presses::an_answer_that_may_be_kept_is_not_known
20 | 503 unavailable | This was not done: an earlier press on this ticket is still under way. Wait a little, look at the ticket, and press again. | inside_presses::a_press_that_never_had_its_turn_was_not_done
20 | 503 unavailable | There is no place to read the factory just now. Nothing was sent. Try again in a moment. | ticket_page::where_a_factory_has_no_place_the_page_says_so_and_keeps_nothing
20 | 503 unavailable | The factory's question could not be read just now. Look again in a minute. | ticket_page::a_press_goes_to_the_question_it_names_alone
20 | 504 internal | An earlier press on this ticket is still under way. Load the page again and look before you press again. | inside_presses::by_the_program::a_press_whose_turn_does_not_come_is_the_same_from_both
20 | 504 internal | The factory did not say in time whether it has the answer. The ticket shows it on its next look. | none
21 | 400 bad-request | That is too long for one message key. | inside_presses::a_press_that_does_not_fit_says_why_and_does_nothing
21 | 400 bad-request | The message key is not a word. | inside_presses::by_the_program::a_press_that_is_refused_is_the_same_from_both
21 | 503 unavailable | The message was not sent. Send it again. | none
22 | 400 bad-request | the question is not a text | none
22 | 503 unavailable | What waits could not be read just now. Nothing was sent. Try again. | none
23 | 409 conflict | (there is no order of the work yet) | none
23 | 502 bad-gateway | The move is kept, but the queue could not be shown again. | inside_presses::a_press_that_is_done_and_not_shown_is_no_refusal
23 | 503 unavailable | (what the store said) | none
25 | 400 bad-request | The state is not one. | inside_people::a_sign_in_begins_on_its_own_sites_alone
25 | 503 unavailable | The sign-in is starting. Try again in a minute. | inside_people::a_sign_in_waits_for_its_row
25 | 503 unavailable | Nobody can sign in yet: this workshop has no factory. | inside_people::a_workshop_with_no_factory_says_so
25 | 503 unavailable | The sign-in did not finish. Try again. | inside_people::a_workshop_with_no_client_id_signs_nobody_in
26 | 400 bad-request | The code is not one. | inside_people::a_sign_in_begins_on_its_own_sites_alone
26 | 400 bad-request | This site signs nobody in. | inside_people::a_sign_in_begins_on_its_own_sites_alone
26 | 503 unavailable | The sign-in did not finish. Try again. | inside_people::a_trade_is_waited_for_in_its_time
26 | 503 unavailable | There is no room for another sign-in now. Try again later. | inside_people::a_full_house_keeps_the_code
26 | 503 unavailable | Many sign-ins are under way. Try again in a moment. | inside_people::the_program_trades_in_the_places_of_the_web
29 | 400 bad-request | The sign-in of this page does not read. Open it again. | inside_frame::a_page_that_may_not_ask_gets_no_code
29 | 401 sign-in | sign in first | inside_frame::without_a_good_handle_nothing_is_read
29 | 404 not-found | There is nothing to sign in to here. | inside_frame::with_no_open_door_there_is_nothing_to_sign_in_to
29 | 408 bad-request | The call took too long. | inside_frame::a_body_that_is_none_is_refused
29 | 503 unavailable | The sign-in could not go on. Try again. | none
32 | all its answers | (handed on as they are: the public API's own document has them) | inside_public::every_public_route_is_passed_on_or_says_why_not
33 | 400 bad-request | a relay header named twice | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 400 bad-request | not a method the relay sends | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 400 bad-request | not a path the relay sends | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 400 bad-request | not a version the relay sends | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 400 bad-request | the call's body is not JSON | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 400 bad-request | the call took too long to arrive | inside_relay::a_body_that_does_not_come_ends_the_call
33 | 400 bad-request | the call did not read | none
33 | 413 too-large | the call is too big | inside_relay::a_call_is_as_long_as_the_relay_s_at_the_most
33 | 502 bad-gateway | the annex's answer is not a final one | inside_relay::an_answer_that_does_not_come_is_told_by_what_is_known
33 | 502 bad-gateway | the annex's answer is too large | inside_relay::an_answer_that_does_not_come_is_told_by_what_is_known
33 | 502 bad-gateway | the annex's answer has no status the relay passes on | inside_relay::an_answer_that_does_not_come_is_told_by_what_is_known
33 | 503 unavailable | the annex cannot be reached | inside_relay::a_call_that_may_not_be_made_asks_nobody
33 | 503 unavailable | whether the person may read the factory is not known now | inside_relay::a_doubt_about_a_right_is_no_refusal
33 | 503 unavailable | no session can be made | none
33 | 504 internal | the annex did not answer in time | inside_relay::an_answer_that_does_not_come_is_told_by_what_is_known";
const ANSWERS: &str = "all its answers";

/// Each line of [`NOT_SEEN`]: the calls, what, what it says, and the test.
fn not_seen() -> Vec<[&'static str; 4]> {
    let of = |line: &'static str| line.split(" | ").collect::<Vec<_>>().try_into();
    let all = NOT_SEEN.lines().map(of).collect::<Result<_, _>>();
    all.expect("four parts in each line")
}

/// The numbers of `calls`, as `18 20-24`. None of a line that is of no call.
fn numbers(calls: &str) -> Vec<u8> {
    let one = |part: &str| {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        Some(from.parse().ok()?..=to.parse().ok()?)
    };
    let all: Option<Vec<_>> = calls.split(' ').map(one).collect();
    all.unwrap_or_default().into_iter().flatten().collect()
}

/// The answers of which this book does not say that the program reads them rightly.
const NOT_JUDGED: [(&str, &str); 4] = [
    ("28 people sign-out", "what the program makes of the answer"),
    ("9 to 17", UNREAD),
    ("18 to 24", UNREAD),
    ("34 held", UNREAD),
];
const UNREAD: &str = "the good answers, which the program hands on to the page unread";

/// The book: each call by its number and name, and in it each state.
type Book = BTreeMap<&'static str, BTreeMap<&'static str, Value>>;

/// One answer, and of a stream as much as was read.
struct Got {
    status: u16,
    headers: HeaderMap,
    body: Bytes,
}

/// One call: its method, path, headers and body.
struct Ask<'a> {
    method: &'a str,
    path: String,
    with: Vec<(&'a str, &'a str)>,
    body: String,
    /// The events that a stream is read for.
    events: &'a [&'a str],
}

fn get<'a>(path: impl Into<String>) -> Ask<'a> {
    Ask {
        method: "GET",
        path: path.into(),
        with: Vec::new(),
        body: String::new(),
        events: &[],
    }
}

fn post<'a>(path: impl Into<String>, body: impl ToString) -> Ask<'a> {
    Ask {
        method: "POST",
        body: body.to_string(),
        ..get(path)
    }
}

impl<'a> Ask<'a> {
    /// For the person of `handle`, or for nobody where it is empty.
    fn of(self, handle: &'a str) -> Ask<'a> {
        match handle {
            "" => self,
            handle => self.with(PERSON, handle),
        }
    }

    fn with(mut self, name: &'a str, value: &'a str) -> Ask<'a> {
        self.with.push((name, value));
        self
    }

    fn hears(mut self, events: &'a [&'a str]) -> Ask<'a> {
        self.events = events;
        self
    }

    /// Asks on `socket`. A stream is read until each of its events came.
    async fn ask(self, socket: &Path) -> Got {
        let stream = UnixStream::connect(socket).await.unwrap();
        let ask = (self.method, "ui.sock", self.path.as_str());
        let body = Full::new(Bytes::from(self.body));
        let got = send(stream, ask, &self.with, body).await;
        let (status, headers) = (got.status().as_u16(), got.headers().clone());
        let mut body = got.into_body();
        if !is_stream(&headers) {
            let body = body.collect().await.unwrap().to_bytes();
            return Got {
                status,
                headers,
                body,
            };
        }
        let mut text = Vec::new();
        let read = async {
            while !has_each(&text, self.events) {
                let frame = body.frame().await.expect("it ends too early").unwrap();
                text.extend_from_slice(&frame.into_data().unwrap_or_default());
            }
        };
        let came = tokio::time::timeout(SOON, read).await;
        came.unwrap_or_else(|_| panic!("{}: not each of {:?}", self.path, self.events));
        Got {
            status,
            headers,
            body: text.into(),
        }
    }
}

/// Whether `text` ends with a whole event and has each of `events`, or any.
fn has_each(text: &[u8], events: &[&str]) -> bool {
    let text = String::from_utf8_lossy(text);
    let blocks: Vec<&str> = text.split("\n\n").collect();
    let has = |e: &&str| {
        blocks
            .iter()
            .any(|b| b.lines().any(|l| l == format!("event: {e}")))
    };
    text.ends_with("\n\n") && events.iter().all(has)
}

fn is_stream(headers: &HeaderMap) -> bool {
    headers
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
}

// --- an answer as the book has it ------------------------------------------------

/// The entry of `got`, or what of it no entry can say.
fn entry(got: &Got) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("status".into(), got.status.into());
    let mut headers = Map::new();
    for name in got.headers.keys() {
        let mut all = got.headers.get_all(name).iter();
        let value = all.next().unwrap().to_str().map_err(|e| e.to_string())?;
        if all.next().is_some() {
            return Err(format!("the header {name} is there twice"));
        }
        let name = name.as_str();
        if name == "content-type" {
            out.insert("type".into(), value.into());
        } else if READ.contains(&name) {
            let form = form_of(name, value);
            let form = form.ok_or_else(|| format!("the header {name} has a form of its own"))?;
            headers.insert(name.to_owned(), form.into());
        } else if !NOT_READ.iter().any(|(n, _)| *n == name) {
            return Err(format!("the header {name} is on neither list"));
        }
    }
    if !headers.is_empty() {
        out.insert("headers".into(), headers.into());
    }
    let text = std::str::from_utf8(&got.body).map_err(|e| e.to_string())?;
    if is_stream(&got.headers) {
        out.insert("events".into(), events(text)?);
    } else if let Ok(body) = serde_json::from_str::<Value>(text) {
        if out.get("type") == Some(&json!("application/problem+json")) {
            // Its words are what a page shows, and no value of a person's.
            for key in ["type", "title"] {
                let word = body[key].as_str().ok_or("a problem with no words")?;
                out.insert(format!("problem {key}"), numberless(word).into());
            }
        }
        out.insert("fields".into(), fields(&[&body]));
    } else if !text.is_empty() {
        return Err(format!("a body that is no JSON: {text}"));
    }
    Ok(out.into())
}

/// How a header's value is written, with the word in it where it is one of a few.
/// None where it is written in no way that is known here: a value of the moment
/// never comes into the book as it is.
fn form_of(name: &str, value: &str) -> Option<String> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match name {
        "age" => digits(value).then(|| "whole seconds".into()),
        "x-industry-seen" => seen_form(value),
        "x-industry-read-failed" => failure_form(value),
        "x-industry-annex-status" => digits(value).then(|| value.into()),
        "x-industry-relay" => is_a_word(value).then(|| value.into()),
        _ => None,
    }
}

fn is_a_word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

/// Of which reading of the rights an answer is: a word and a mark.
fn seen_form(value: &str) -> Option<String> {
    let (word, mark) = value.split_once(' ')?;
    let hex = mark.len() == 16 && mark.bytes().all(|b| b.is_ascii_hexdigit());
    (hex && is_a_word(word)).then(|| format!("{word} <16 hex digits>"))
}

/// That the last try of a read failed: JSON with its kind and its time, or an
/// object with nothing in it.
fn failure_form(value: &str) -> Option<String> {
    let said: Map<String, Value> = serde_json::from_str(value).ok()?;
    if said.is_empty() {
        return Some("{}".into());
    }
    let kind = said.get("kind")?.as_str().filter(|k| is_a_word(k))?;
    let whole = said.len() == 2 && said.get("at")?.is_i64();
    whole.then(|| format!("{{at: whole number, kind: {kind}}}"))
}

/// `text` with a mark for each number in it.
fn numberless(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c.is_ascii_digit() {
            true if out.ends_with("<n>") => {}
            true => out.push_str("<n>"),
            false => out.push(c),
        }
    }
    out
}

/// Each event of a stream by its name: whether it has an id, and its data. A comment
/// is no event. Any other line, and an event with no data, is told.
fn events(text: &str) -> Result<Value, String> {
    let mut all: BTreeMap<&str, (bool, Vec<String>)> = BTreeMap::new();
    for block in text.split("\n\n") {
        let (mut name, mut id, mut data) = (None, None, Vec::new());
        let lines = block.lines().filter(|l| !l.starts_with(':'));
        for line in lines.clone() {
            let twice = match line.split_once(": ") {
                Some(("event", of)) => name.replace(of).is_some(),
                Some(("id", of)) => id.replace(of).is_some(),
                Some(("data", of)) => {
                    data.push(of);
                    false
                }
                _ => return Err(format!("a line that no stream has: {line}")),
            };
            if twice {
                return Err(format!("a line that is there twice: {line}"));
            }
        }
        if data.is_empty() {
            match lines.count() {
                0 => continue,
                _ => return Err(format!("an event with no data: {block}")),
            }
        }
        let event = all.entry(name.unwrap_or("message")).or_default();
        event.0 |= id.is_some();
        event.1.push(data.join("\n"));
    }
    let said = all.into_iter().map(|(name, (id, data))| {
        let read: Result<Vec<Value>, _> = data.iter().map(|d| serde_json::from_str(d)).collect();
        let data = match read {
            Ok(all) => fields(&all.iter().collect::<Vec<_>>()),
            Err(_) => "text that is no JSON".into(),
        };
        (name.to_owned(), json!({"id": id, "data": data}))
    });
    Ok(Value::Object(said.collect()))
}

/// Every field of `all` by its path, with its kinds.
fn fields(all: &[&Value]) -> Value {
    let mut out = BTreeMap::new();
    walk("", all, &mut out);
    Value::Object(out.into_iter().map(|(k, v)| (k, v.into())).collect())
}

/// `all` stand at one place, `at`: one value, or the elements of a list.
fn walk(at: &str, all: &[&Value], out: &mut BTreeMap<String, String>) {
    let kinds: BTreeSet<String> = all.iter().map(|v| kind(at, v)).collect();
    let kinds: Vec<String> = kinds.into_iter().collect();
    let name = if at.is_empty() { "(all)" } else { at };
    out.insert(name.to_owned(), kinds.join(" or "));
    let elements: Vec<&Value> = all.iter().filter_map(|v| v.as_array()).flatten().collect();
    if !elements.is_empty() {
        walk(&format!("{at}[]"), &elements, out);
    }
    let objects: Vec<_> = all.iter().filter_map(|v| v.as_object()).collect();
    let mut below: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for (key, v) in objects.iter().flat_map(|o| o.iter()) {
        let key = if is_a_name(key) { "*" } else { key };
        below.entry(key).or_default().push(v);
    }
    for (key, values) in below {
        let path = match at {
            "" => key.to_owned(),
            at => format!("{at}.{key}"),
        };
        walk(&path, &values, out);
        let in_each = key == "*" || objects.iter().all(|o| o.contains_key(key));
        if !in_each {
            out.get_mut(&path).unwrap().push_str(", sometimes");
        }
    }
}

/// Whether a key is a name or a number of what it holds, and no field.
fn is_a_name(key: &str) -> bool {
    key.bytes().all(|b| b.is_ascii_digit()) || [FACTORY, OFF, SECOND].contains(&key)
}

/// The fields that the client reads as one of a few words, by its own types:
/// `OriginSite` and `ReadsWord`. The two others of that sort are written by
/// [`seen_form`] and [`failure_form`].
const WORDS: [&str; 2] = ["origins[].site", "reads"];

/// The kind of a value, and the word itself where the client reads one of a few.
fn kind(at: &str, v: &Value) -> String {
    let kind = match v {
        Value::Null => "null",
        Value::Bool(_) => "yes or no",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "whole number",
        Value::String(word) if WORDS.contains(&at) => word,
        Value::String(s) if at == "seen" => return seen_form(s).unwrap_or_else(|| "text".into()),
        Value::String(s) if is_a_time(s) => "text of a time",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    };
    kind.to_owned()
}

/// Whether `s` begins as `2026-11-01T12:00:35` does.
fn is_a_time(s: &str) -> bool {
    let form = b"0000-00-00T00:00:00";
    let same = |(b, f): (u8, &u8)| {
        if *f == b'0' {
            b.is_ascii_digit()
        } else {
            b == *f
        }
    };
    s.len() > form.len() && s.bytes().zip(form).all(same)
}

// --- the states ------------------------------------------------------------------

/// Puts the answer of `ask` into the book as `call` in `state`.
async fn note(book: &mut Book, call: &'static str, state: &'static str, ask: Ask<'_>, on: &Path) {
    let got = ask.ask(on).await;
    let entry = entry(&got).unwrap_or_else(|why| panic!("{call}, {state}: {why}"));
    let was = book.entry(call).or_default().insert(state, entry);
    assert!(was.is_none(), "{call}, {state}: two answers");
}

const GOOD: &str = "good";
const NOBODY: &str = "nobody is signed in";
const OVER: &str = "the sign-in is over";
const AWAY: &str = "the code host is away";
const NOT_THEIRS: &str = "they may not read it";
const NO_FACTORY: &str = "there is no such factory";
const NO_TICKET: &str = "there is no such ticket";
/// The parts of a ticket's page, each an event.
const PARTS: [&str; 4] = ["head", "progress", "chat", "logbook"];
const OF_THE_CHAT: [&str; 5] = ["activity", "line", "presence", "queue", "waits"];

/// The reads of all factories.
const OF_ALL: [(&str, &str); 6] = [
    ("2 status", "status"),
    ("3 usage", "usage"),
    ("5 known", "known"),
    ("6 activity", "activity"),
    ("8 line", "line"),
    ("30 annexes", "annexes"),
];

/// The reads of the factory `f`, with the events of those that are streams.
fn of_factory(f: &str) -> [(&'static str, String, &'static [&'static str]); 9] {
    let at = |rest: &str| format!("/v1/f/{f}/{rest}");
    [
        ("4 live", format!("/v1/live?factory={f}"), &["second"]),
        ("10 milestones", at("milestones"), &[]),
        ("11 releases", at("releases"), &[]),
        ("12 ticket", at("ticket/9"), &[]),
        ("13 ticket events", at("ticket/9/events"), &PARTS),
        ("14 lines", at("lines"), &[]),
        ("15 events", at("events?after=0"), &OF_THE_CHAT),
        ("16 queue", at("queue"), &[]),
        ("17 waits", at("waits"), &[]),
    ]
}

async fn of_the_reads(book: &mut Book) {
    let bare = Workshop::bare(own_uid()).await;
    for (call, path) in [
        ("1 hello", "hello"),
        ("2 status", "status"),
        ("3 usage", "usage"),
        ("6 activity", "activity"),
        ("8 line", "line"),
    ] {
        let ask = get(format!("/v1/{path}"));
        note(book, call, "nothing is read yet", ask, &bare.socket).await;
    }

    const FAILED: &str = "the last try failed";
    const NEVER: &str = "it was never read, and the last try failed";
    for (call, path, state, is) in [
        ("3 usage", "usage", FAILED, State::GateDown),
        ("3 usage", "usage", NEVER, State::UsageNeverRead),
        ("6 activity", "activity", FAILED, State::ActivityFailed),
        ("6 activity", "activity", NEVER, State::ActivityNeverRead),
    ] {
        let (w, _) = Workshop::at(is).await;
        note(book, call, state, get(format!("/v1/{path}")), &w.socket).await;
    }

    let r = rig(false).await;
    let on = &r.w.socket;
    set_live(&r.w.app, 1);
    note(book, "1 hello", GOOD, get("/v1/hello"), on).await;
    for (state, handle) in [(GOOD, READER), (NOBODY, ""), (OVER, "no-such")] {
        for (call, path) in OF_ALL {
            let ask = get(format!("/v1/{path}")).of(handle);
            note(book, call, state, ask, on).await;
        }
        let ask = get("/v1/factories").of(handle);
        note(book, "9 factories", state, ask, on).await;
        reads_of(book, state, FACTORY, handle, on).await;
    }
    let all = get("/v1/live").of(READER).hears(&["seen", "second"]);
    note(book, "4 live", "good, of all factories", all, on).await;
    let ten = |rest: &str| get(format!("/v1/f/{FACTORY}/ticket/10{rest}")).of(READER);
    note(book, "12 ticket", NO_TICKET, ten(""), on).await;
    let events = ten("/events").hears(&["failed"]);
    note(book, "13 ticket events", NO_TICKET, events, on).await;
    reads_of(book, NO_FACTORY, "no-such", READER, on).await;
    r.persons.hide(true);
    reads_of(book, NOT_THEIRS, FACTORY, STRANGER, on).await;

    let away = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    for (state, facts, me) in [
        (AWAY, Some(away), None),
        ("the code host refuses them", Some(Outcome::Forbidden), None),
        (
            "the code host has no such account",
            None,
            Some(Outcome::NotFound),
        ),
    ] {
        let r = rig(false).await;
        r.persons.facts_fail(facts);
        r.persons.me_fails(me);
        reads_of(book, state, FACTORY, READER, &r.w.socket).await;
    }
}

/// Each read of the factory `f` for the person of `handle`, and whether they may
/// read it.
async fn reads_of(book: &mut Book, state: &'static str, f: &str, handle: &str, on: &Path) {
    for (call, path, events) in of_factory(f) {
        let ask = get(path).of(handle).with(VIEWER, WINDOW).hears(events);
        note(book, call, state, ask, on).await;
    }
    let ask = get(format!("/v1/people/reads/{f}")).of(handle);
    note(book, "27 people reads", state, ask, on).await;
}

/// The client's name of the press `n`.
fn press(n: u8) -> &'static str {
    match n {
        18 => "18 milestone press",
        20 => "20 ticket act",
        21 => "21 say",
        22 => "22 wait press",
        23 => "23 queue move",
        24 => "24 control",
        n => panic!("no press {n}"),
    }
}

fn pressed<'a>(p: &presses::Press, f: &str, handle: &'a str) -> Ask<'a> {
    let ask = post(format!("/v1/f/{f}/{}", p.path), p.text()).of(handle);
    match p.window {
        Some(window) => ask.with(VIEWER, window),
        None => ask,
    }
}

async fn of_the_presses(book: &mut Book) {
    for p in presses::presses() {
        // Each has a workshop that nobody pressed in.
        let r = presses::rig().await;
        let person = r.handle(presses::PERSON);
        let (call, on) = (press(p.n), &r.w.socket);
        note(book, call, OVER, pressed(&p, FACTORY, "no-such"), on).await;
        let ask = pressed(&p, "no-such", person);
        note(
            book,
            call,
            "there is no such factory, and no right of theirs is known",
            ask,
            on,
        )
        .await;
        if p.n != 20 {
            let ask = pressed(&p, FACTORY, r.handle(presses::READER));
            note(book, call, "they may read and not press", ask, on).await;
        }
        if p.n != 24 {
            let mut odd = pressed(&p, FACTORY, person);
            odd.body = "{".into();
            note(book, call, "the press does not read", odd, on).await;
            let mut long = pressed(&p, FACTORY, person);
            long.body = "x".repeat(if p.n == 20 { 1 << 20 } else { BODY_MAX + 1 });
            note(book, call, "the press is too long", long, on).await;
        }
        if [21, 22, 23].contains(&p.n) {
            let mut other = p.clone();
            other.window = Some(presses::OTHER);
            let ask = pressed(&other, FACTORY, person);
            note(book, call, "another window has control", ask, on).await;
        }
        note(book, call, GOOD, pressed(&p, FACTORY, person), on).await;
        note(book, call, NO_FACTORY, pressed(&p, "no-such", person), on).await;

        let (r, persons) = presses::rig_of_readers().await;
        persons.facts_fail(Some(Fault::Timeout.outcome()));
        let ask = pressed(&p, FACTORY, r.handle(presses::PERSON));
        note(book, call, AWAY, ask, &r.w.socket).await;
        let (r, persons) = presses::rig_of_readers().await;
        persons.hide(true);
        let ask = pressed(&p, FACTORY, r.handle(presses::READER));
        note(book, call, NOT_THEIRS, ask, &r.w.socket).await;
    }
    let of = |n: u8, body: Value| {
        let mut all = presses::presses().into_iter();
        let mut p = all.find(|p| p.n == n).unwrap();
        p.body = body;
        p
    };
    let r = presses::rig().await;
    let person = r.handle(presses::PERSON);
    for (n, body) in [
        (18, json!({"action": "pull", "epic": 9, "into": "next"})),
        (22, json!({"issue": 1260, "question": "Another one?"})),
        (23, json!({"kind": "loose", "issue": 77, "at": 0})),
    ] {
        let ask = pressed(&of(n, body), FACTORY, person);
        note(book, press(n), "it is not so any more", ask, &r.w.socket).await;
    }
    let read = Op::Board(BoardOp::WorkItem);
    let r = presses::rig_on(false, |site| {
        Arc::new(Faulty::new(site).on(read, Fault::Timeout).after(1))
    })
    .await;
    let hold = of(20, json!({"kind": "hold", "reason": "Wait."}));
    let ask = pressed(&hold, FACTORY, r.handle(presses::PERSON));
    note(book, press(20), "done, and not shown", ask, &r.w.socket).await;
}

async fn of_the_people(book: &mut Book) {
    let r = door(&Row::good()).await;
    let (on, site) = (&r.w.socket, landing());
    for (state, site) in [
        (GOOD, &*site),
        ("the site signs nobody in", "https://no.example"),
    ] {
        let ask = post("/v1/people/link", json!({"site": site, "state": STATE}));
        note(book, "25 people link", state, ask, on).await;
    }
    for (state, code) in [(GOOD, "good"), ("the code host refuses the code", "bad")] {
        let ask = post("/v1/people/exchange", json!({"site": site, "code": code}));
        note(book, "26 people exchange", state, ask, on).await;
    }
    for (call, path) in [
        ("25 people link", "link"),
        ("26 people exchange", "exchange"),
    ] {
        let ask = post(format!("/v1/people/{path}"), "{");
        note(book, call, "the call does not read", ask, on).await;
    }
    for (state, handle) in [(GOOD, READER), (NOBODY, "")] {
        let ask = Ask {
            method: "DELETE",
            ..get("/v1/people").of(handle)
        };
        note(book, "28 people sign-out", state, ask, on).await;
    }

    let (w, _) = workshop().await;
    let now = Moment::now();
    let ends = now.wall + 3600;
    let person = Person::signed_in("person-1".into(), "7".into(), "made-up".into(), ends);
    let handle = w.app.people().open(person, now).unwrap();
    let handle = handle.expose();
    let body = |origin: &str| json!({"origin": origin, "challenge": challenge(VERIFIER)});
    for (state, handle, body) in [
        (GOOD, handle, body(OBEYA).to_string()),
        (OVER, "no-such", body(OBEYA).to_string()),
        (
            "the page is no annex's",
            handle,
            body("http://no.example").to_string(),
        ),
        ("the call does not read", handle, "{".into()),
        ("the call is too long", handle, "x".repeat(BODY_MAX + 1)),
    ] {
        let ask = post("/v1/people/frame", body).of(handle);
        note(book, "29 people frame", state, ask, &w.socket).await;
    }
}

async fn of_the_relay(book: &mut Book) {
    const CALL: &str = "33 relay";
    let memo = Annex::new().await;
    let dir = TestDir::new("inside-answers");
    let read = inside_relay::with_annexes(&memo, &dir, &[FACTORY]).await;
    let r = rig_of(read, false).await;
    let person = r.w.person.clone().unwrap();
    let handle = &*inside_relay::open(&r, &person);
    let on = &r.w.socket;
    // This workshop serves the views of an annex, which `hello` names a site of.
    let word = redact::Secret::new("5ec2e7");
    r.w.app.behind([192, 0, 2, 1].into(), word);
    let state = "good, behind the people's proxy and with an annex's view";
    note(book, "1 hello", state, get("/v1/hello"), on).await;
    let to = |path: &str| get(format!("/v1/relay/{path}")).with("x-industry-factory", FACTORY);
    let reload = "HTTP/1.1 409 X\r\nx-industry-relay: reload\r\nconnection: close\r\n\r\n";
    for (state, does) in [
        (
            "the annex refuses",
            Does::Say(inside_relay::json(409, "{}")),
        ),
        (
            "the annex does not serve the version",
            Does::Say(reload.into()),
        ),
        ("the annex closes with no answer", Does::Cut),
        (
            "the annex answers what no view may have",
            Does::Say(inside_relay::typed(200, "text/html", "<p>")),
        ),
        (GOOD, Does::Say(inside_relay::json(200, "{}"))),
    ] {
        memo.does(does);
        note(book, CALL, state, to("memo/rooms").of(handle), on).await;
    }
    for (state, path, whom) in [
        (NOBODY, "memo/rooms", ""),
        (OVER, "memo/rooms", "no-such"),
        ("there is no such annex", "no-such/rooms", handle),
        ("the path is not a plain one", "memo/a/../b", handle),
    ] {
        note(book, CALL, state, to(path).of(whom), on).await;
    }
    let stream = inside_relay::typed(200, "text/event-stream", PIECE);
    memo.does(Does::Say(stream));
    let stream = to("memo/rooms").of(handle);
    let stream = stream.with("accept", "text/event-stream");
    note(book, CALL, "good, a stream", stream, on).await;
    r.persons.hide(true);
    let ends = Moment::now().wall + 3600;
    let stranger = Person::signed_in("person-2".into(), "8".into(), "made-up".into(), ends);
    let stranger = inside_relay::open(&r, &stranger);
    note(book, CALL, NOT_THEIRS, to("memo/rooms").of(&stranger), on).await;
}

/// What a factory holds for a person. It has a workshop of its own, since the
/// one of the other reads asks no factory for its status.
async fn of_the_held(book: &mut Book) {
    const CALL: &str = "34 held";
    let at = |f: &str| get(format!("/v1/f/{f}/held"));
    let mut rows = held::rows();
    let long =
        json!({"issue": 9, "why": "parked", "text": "It waits.", "clear": "x".repeat(1 << 13)});
    rows.as_array_mut().unwrap().push(long);
    let r = held::rig(held::prints(rows)).await;
    for (state, f, who) in [
        (GOOD, FACTORY, held::LABELLER),
        ("the factory has no chat", held::ALONE, held::ELSEWHERE),
        ("they may read and are no labeller", FACTORY, held::READER),
        (NOBODY, FACTORY, ""),
        (OVER, FACTORY, "no-such"),
        (NO_FACTORY, "no-such", held::LABELLER),
    ] {
        note(book, CALL, state, at(f).of(who), &r.w.socket).await;
    }
    for (state, holds) in [
        ("nothing is held", held::prints(json!([]))),
        ("the list was not read", held::Does::Fail),
    ] {
        let r = held::rig(holds).await;
        let ask = at(FACTORY).of(held::LABELLER);
        note(book, CALL, state, ask, &r.w.socket).await;
    }
    let r = held::rig(held::Does::Fail).await;
    *r.says.lock().unwrap() = Some(Fault::Timeout.outcome());
    let ask = at(FACTORY).of(held::LABELLER);
    note(book, CALL, AWAY, ask, &r.w.socket).await;
}

/// The whole book, of this build.
async fn answers() -> Book {
    let mut book = Book::new();
    of_the_reads(&mut book).await;
    of_the_presses(&mut book).await;
    of_the_people(&mut book).await;
    of_the_relay(&mut book).await;
    of_the_held(&mut book).await;
    book
}

fn written(book: &Book) -> Value {
    json!({
        "about": "What industry answers the Interface's program, as its own tests saw it, and not \
                  the whole of it. crates/workshop/tests/it/inside_answers.rs says how to read \
                  this and how it is written.",
        "headers_not_read": NOT_READ.into_iter().collect::<BTreeMap<_, _>>(),
        "not_seen_here": {
            "about": "Answers that are known to be missing in this book: the calls by their \
                      numbers, the status and the kind, what it says, and the test beside the \
                      book that holds the status of such an answer, not always its sentence. What \
                      stands in brackets is no sentence of industry's, and the book is not \
                      searched for it, but for a field that is named. This list is not complete: an answer that \
                      is neither in the book nor here may come all the same.",
            "all": NOT_SEEN.lines().collect::<Vec<_>>(),
        },
        "not_judged": {
            "about": "Whether the program reads these answers rightly is not said by this book.",
            "all": NOT_JUDGED.map(|(call, what)| json!([call, what])),
        },
        "calls": book,
    })
}

fn path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inside-answers.json")
}

fn the_book() -> Value {
    serde_json::from_str(&std::fs::read_to_string(path()).unwrap()).unwrap()
}

/// Where `book` and `real` part, each by its place in them.
fn differences(at: &str, book: &Value, real: &Value, out: &mut Vec<String>) {
    match (book, real) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let at = format!("{at} / {key}");
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => differences(&at, a, b, out),
                    (Some(a), None) => out.push(format!("{at}: only in the book: {a}")),
                    (None, Some(b)) => out.push(format!("{at}: not in the book: {b}")),
                    (None, None) => {}
                }
            }
        }
        (a, b) if a != b => out.push(format!("{at}: the book has {a}, industry answers {b}")),
        _ => {}
    }
}

// --- the tests -------------------------------------------------------------------

/// Industry answers each call in each state as the book has it.
#[tokio::test]
async fn industry_answers_as_the_book_has_it() {
    let real = written(&answers().await);
    let mut out = Vec::new();
    differences("", &the_book(), &real, &mut out);
    assert!(
        out.is_empty(),
        "industry does not answer as {} has it:\n{}\nPrograms that are out already read these \
         answers. If the change is meant, write the book anew, and read what that changes:\n{WRITE}",
        path().display(),
        out.join("\n")
    );
}

/// Writes the book anew, for a change that is meant.
#[tokio::test]
#[ignore = "it writes the book"]
async fn write_the_book() {
    if std::env::var("INSIDE_ANSWERS").as_deref() != Ok("write") {
        return;
    }
    let text = serde_json::to_string_pretty(&written(&answers().await)).unwrap();
    std::fs::write(path(), text + "\n").unwrap();
}

/// Each number of the client's own list is in the book with a good answer, or is
/// named as one whose answers are not.
#[test]
fn every_call_of_the_client_is_in_the_book() {
    let book = the_book();
    let good = |states: &Value| {
        let mut states = states.as_object().unwrap().values();
        states.any(|e| e["status"] == 200 || e["status"] == 204)
    };
    let calls = book["calls"].as_object().unwrap().iter();
    let have = calls.filter(|(_, states)| good(states));
    let named = not_seen().into_iter().filter(|line| line[1] == ANSWERS);
    let have = have.map(|(name, _)| number(name));
    let have: BTreeSet<u8> = have.chain(named.flat_map(|l| numbers(l[0]))).collect();
    let all: BTreeSet<u8> = CALLS.iter().map(|c| c.number).collect();
    assert_eq!(have, all);
}

/// The number of a call of the book.
fn number(name: &str) -> u8 {
    name.split(' ').next().unwrap().parse().unwrap()
}

/// What is named as not seen is in no entry of its calls. Of a line that has no
/// sentence but says in brackets what it is, only its field can be looked for.
#[test]
fn what_is_named_as_not_seen_is_in_no_entry() {
    let book = the_book();
    let calls = book["calls"].as_object().unwrap();
    for [of, what, says, _] in not_seen() {
        let of = numbers(of);
        // An answer of no call would be a wrong one of each.
        let is_of = |name: &str| of.is_empty() || of.contains(&number(name));
        let mut entries = 0;
        for (call, states) in calls.iter().filter(|(name, _)| is_of(name)) {
            for (state, entry) in states.as_object().unwrap() {
                entries += 1;
                let kind = entry["problem type"].as_str().unwrap_or_default();
                let kind = kind.rsplit(':').next().unwrap();
                let same = format!("{} {kind}", entry["status"]) == what;
                let shown = same && entry["problem title"] == says;
                assert!(!shown, "{call}, {state}: {what}, {says}");
                let field = entry["fields"].get(what);
                assert!(field.is_none(), "{call}, {state}: {what}");
            }
        }
        assert_eq!(entries == 0, what == ANSWERS, "{of:?}: {what}");
    }
}

/// The test that is said to hold an answer is there, in the file it is named by.
#[test]
fn each_test_that_is_named_is_there() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it");
    for [of, what, _, test] in not_seen() {
        if test == "none" {
            continue;
        }
        let parts: Vec<&str> = test.split("::").collect();
        let file = match parts[..] {
            [file, _] => format!("{file}.rs"),
            [file, "by_the_program", _] => format!("{file}_by_the_program.rs"),
            [file, under, _] => format!("{file}/{under}.rs"),
            _ => panic!("{test}"),
        };
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let name = format!("fn {}()", parts.last().unwrap());
        assert!(text.contains(&name), "{of}, {what}: no {test}");
    }
}

/// An answer that says less, more or something else is told by its place.
#[test]
fn each_way_in_which_two_answers_part_is_told() {
    let of = |body: Value| {
        let mut headers = HeaderMap::new();
        headers.insert("content-type", "application/json".parse().unwrap());
        headers.insert("age", "7".parse().unwrap());
        let body = Bytes::from(body.to_string());
        entry(&Got {
            status: 200,
            headers,
            body,
        })
    };
    let book = of(json!({"rows": [{"at": 1, "who": "a"}, {"at": 2}], "9": null})).unwrap();
    let want = json!({
        "status": 200, "type": "application/json", "headers": {"age": "whole seconds"},
        "fields": {
            "(all)": "object", "*": "null", "rows": "list", "rows[]": "object",
            "rows[].at": "whole number", "rows[].who": "text, sometimes",
        },
    });
    assert_eq!(book, want);
    let parts = |real: Value| {
        let mut out = Vec::new();
        differences("", &book, &of(real).unwrap(), &mut out);
        out
    };
    let none: [&str; 0] = [];
    let same = json!({"10": null, "rows": [{"at": 5}, {"at": 5, "who": "b"}, {"at": 5}]});
    assert_eq!(parts(same), none);
    let renamed = json!({"9": null, "rows": [{"when": 1, "who": "a"}, {"when": 1}]});
    assert_eq!(
        parts(renamed),
        [
            " / fields / rows[].at: only in the book: \"whole number\"",
            " / fields / rows[].when: not in the book: \"whole number\"",
        ]
    );
    let always = json!({"9": null, "rows": [{"at": "1", "who": "a"}]});
    assert_eq!(
        parts(always),
        [
            " / fields / rows[].at: the book has \"whole number\", industry answers \"text\"",
            " / fields / rows[].who: the book has \"text, sometimes\", industry answers \"text\"",
        ]
    );
    let mut headers = HeaderMap::new();
    headers.insert("x-new", "1".parse().unwrap());
    let odd = Got {
        status: 200,
        headers,
        body: Bytes::new(),
    };
    assert_eq!(
        entry(&odd).unwrap_err(),
        "the header x-new is on neither list"
    );
}

/// A word that is one of a few is in the book itself, and of a header no more than
/// how it is written: neither its time nor its mark.
#[test]
fn a_word_is_kept_and_a_value_of_the_moment_is_not() {
    let sites = json!({"origins": [{"site": "landing"}, {"site": "chat"}], "site": "landing"});
    let sites = fields(&[&sites]);
    assert_eq!(sites["origins[].site"], "chat or landing");
    assert_eq!(sites["site"], "text");
    let seen = json!({"seen": "whole 0123456789abcdef"});
    assert_eq!(fields(&[&seen])["seen"], "whole <16 hex digits>");
    for (name, value, form) in [
        ("age", "12", Some("whole seconds")),
        ("age", "soon", None),
        (
            "x-industry-seen",
            "waiting 0123456789abcdef",
            Some("waiting <16 hex digits>"),
        ),
        ("x-industry-seen", "0123456789abcdef", None),
        (
            "x-industry-read-failed",
            r#"{"at":1793880000,"kind":"no-answer"}"#,
            Some("{at: whole number, kind: no-answer}"),
        ),
        ("x-industry-read-failed", "{}", Some("{}")),
        ("x-industry-read-failed", r#"{"at":1793880000}"#, None),
        (
            "x-industry-read-failed",
            r#"{"at":1,"kind":"other","in":7}"#,
            None,
        ),
        ("x-industry-read-failed", "no-answer 1793880000", None),
        ("x-industry-annex-status", "409", Some("409")),
        ("x-industry-relay", "down", Some("down")),
        ("x-industry-relay", "down 1793880000", None),
    ] {
        assert_eq!(form_of(name, value).as_deref(), form, "{name}: {value}");
    }
}

/// A stream has its events, each with data, and comments. Anything else in it is
/// told.
#[test]
fn a_line_that_no_stream_has_is_told() {
    let good = ": keep\n\nid: 7\nevent: line\ndata: {\"a\": 1}\n\ndata: one\n\n";
    let want = json!({
        "line": {"id": true, "data": {"(all)": "object", "a": "whole number"}},
        "message": {"id": false, "data": "text that is no JSON"},
    });
    assert_eq!(events(good), Ok(want));
    for (odd, why) in [
        (
            "retry: 1\ndata: 1\n\n",
            "a line that no stream has: retry: 1",
        ),
        ("event: gone\n\n", "an event with no data: event: gone"),
        ("event: gone\ndata:\n\n", "a line that no stream has: data:"),
        (
            "event: a\nevent: b\ndata: 1\n\n",
            "a line that is there twice: event: b",
        ),
    ] {
        assert_eq!(events(odd), Err(why.to_owned()), "{odd}");
    }
}
