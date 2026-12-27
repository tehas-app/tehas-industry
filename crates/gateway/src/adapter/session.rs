//! What a person's token may ask through a factory's own certificate
//! (tehas-app/tehas-industry#3339).
//!
//! A dev session on a person's own login works on that person's token, which
//! the factory's host holds and sends with each call. Such a token is made
//! for no one project, and may do on this one whatever the person may. So the
//! gateway holds each call to the factory's own project, as the reach's root
//! does for every class, and to the calls of [`SERVED`]: for each port method
//! its verbs, each with the one path it is sent to, the keys its query may
//! have, and what its body is held to. Every other method of the contract's
//! list for a person stands in [`LEFT_OUT`] with its reason, and a name on
//! neither list is not served.
//!
//! The gateway does not know whose session a token is of: the factory's host
//! answers for that. The port method is the caller's own word, so what a
//! holder of the certificate and of a person's token may ask is all of
//! [`SERVED`] together, and nothing beside it. The workshop's rows are held
//! by [`super::person`], and no other row asks here.

use hyper::{HeaderMap, StatusCode};
use tehas_ports::json::{Word, read as read_json};
use tehas_ports::{Asked, Class as ReachClass, Fit as ReachFit, label_segment};

use super::gate::percent_decoded;
use super::{DESTINATION, Failure, NOT_SERVED, ReachTable, board, credentials, gate};

/// One segment of a path past the project's own address.
pub(super) enum Part {
    /// This word, as it stands here.
    Word(&'static str),
    /// The number of an issue or a pull request.
    Number,
    /// A commit, forty hex digits.
    Commit,
    /// A label's name, escaped or not.
    Label,
}

/// What the value of a query's key is.
pub(super) enum Kind {
    Number,
    Commit,
    /// Text of this many characters at most, once decoded.
    Text(usize),
}

/// One key a query may have, once.
pub(super) struct Key {
    name: &'static str,
    kind: Kind,
    /// Whether the call is refused without it.
    must: bool,
}

/// What the gateway holds the body of a call to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holds {
    /// A read, or a call that sends none: nothing.
    Nothing,
    /// JSON by its kind, passed on as it comes.
    Json,
    /// One JSON object with these keys alone, each text and at most once,
    /// and at least one of them.
    Texts(&'static [&'static str]),
}

/// One call of a port method.
pub(super) struct Call {
    pub(super) verb: &'static str,
    path: &'static [Part],
    keys: &'static [Key],
    holds: Holds,
}

const fn get(path: &'static [Part]) -> Call {
    list(path, &[])
}

const fn list(path: &'static [Part], keys: &'static [Key]) -> Call {
    Call {
        verb: "GET",
        path,
        keys,
        holds: Holds::Nothing,
    }
}

const fn send(verb: &'static str, path: &'static [Part], holds: Holds) -> Call {
    Call {
        verb,
        path,
        keys: &[],
        holds,
    }
}

const fn key(name: &'static str, kind: Kind) -> Key {
    Key {
        name,
        kind,
        must: false,
    }
}

const fn must(name: &'static str, kind: Kind) -> Key {
    Key {
        name,
        kind,
        must: true,
    }
}

use Part::{Commit, Label, Number, Word as W};

const PER_PAGE: Key = key("per_page", Kind::Number);
const PAGE: Key = key("page", Kind::Number);

const ISSUE: &[Part] = &[W("issues"), Number];
const COMMENTS: &[Part] = &[W("issues"), Number, W("comments")];
const PULL: &[Part] = &[W("pulls"), Number];

/// The port methods served, each with its calls. The person's own account
/// is no address of the project: it stands on an exact row of the entry,
/// and has no call here.
pub(super) const SERVED: [(&str, &[Call]); 12] = [
    ("identity.me", &[]),
    ("code-host.facts", &[get(&[])]),
    (
        "code-host.reviews",
        &[list(&[W("pulls"), Number, W("reviews")], &[PER_PAGE, PAGE])],
    ),
    (
        "code-host.checks",
        &[
            list(
                &[W("commits"), Commit, W("check-runs")],
                &[
                    key("filter", Kind::Text(32)),
                    key("check_name", Kind::Text(255)),
                    PER_PAGE,
                    PAGE,
                ],
            ),
            list(&[W("commits"), Commit, W("status")], &[PER_PAGE, PAGE]),
            list(
                &[W("actions"), W("runs")],
                &[must("head_sha", Kind::Commit), PER_PAGE, PAGE],
            ),
        ],
    ),
    (
        "blueprint-writes.open-blueprint",
        &[send("POST", &[W("issues")], Holds::Json)],
    ),
    (
        "blueprint-writes.comment",
        &[get(ISSUE), send("POST", COMMENTS, Holds::Json)],
    ),
    (
        "ticket-writes.mark",
        &[
            get(ISSUE),
            send("POST", &[W("issues"), Number, W("labels")], Holds::Json),
        ],
    ),
    (
        "ticket-writes.unmark",
        &[
            get(ISSUE),
            send(
                "DELETE",
                &[W("issues"), Number, W("labels"), Label],
                Holds::Nothing,
            ),
        ],
    ),
    (
        "ticket-writes.ensure-mark",
        &[
            send("POST", &[W("labels")], Holds::Json),
            send("PATCH", &[W("labels"), Label], Holds::Json),
        ],
    ),
    (
        "code-host-writes.open-change",
        &[
            get(&[]),
            list(
                &[W("pulls")],
                &[
                    must("head", Kind::Text(295)),
                    key("state", Kind::Text(32)),
                    PER_PAGE,
                ],
            ),
            send("POST", &[W("pulls")], Holds::Json),
        ],
    ),
    (
        "code-host-writes.edit-change",
        &[
            get(PULL),
            send("PATCH", PULL, Holds::Texts(&["title", "body"])),
        ],
    ),
    (
        "code-host-writes.comment-change",
        &[
            get(PULL),
            list(COMMENTS, &[PER_PAGE, PAGE]),
            send("POST", COMMENTS, Holds::Json),
        ],
    ),
];

const PRESS: &str = "not served to a factory: a press or a read of the workshop alone";
const DOCUMENT: &str =
    "not served to a factory: it asks a stored query, and none goes out with a person's token";
const SEARCH: &str =
    "not served to a factory: it asks a search, and none goes out with a person's token";
const IN_THE_BROWSER: &str =
    "not served to a factory: a session behind industry merges in the browser";
const EDIT: &str =
    "not served to a factory: a session behind industry edits an issue's text in the browser";
const PROPOSE: &str = "not served to a factory: a session's branch comes by git, and its pull request by the method that opens one";
const NOT_WITH_A_PERSONS: &str =
    "not served to a factory: industry does not serve it with a person's token";

/// The other port methods of the contract's list for a person, each with why
/// it is not served to a factory. The reason is what the refusal says.
pub(super) const LEFT_OUT: [(&str, &str); 29] = [
    ("tickets.what-is", PRESS),
    ("tickets.filed-by", PRESS),
    ("ticket-writes.file", PRESS),
    ("ticket-writes.edit", PRESS),
    ("ticket-writes.apply", PRESS),
    ("ticket-writes.add-part", PRESS),
    ("ticket-writes.set-target", PRESS),
    ("ticket-writes.edit-target", PRESS),
    ("blueprints.blueprint", DOCUMENT),
    ("blueprints.comments", DOCUMENT),
    ("tickets.ticket", DOCUMENT),
    ("tickets.marks", DOCUMENT),
    ("code-host.change", DOCUMENT),
    ("code-host.changes", DOCUMENT),
    ("code-host.conversation", DOCUMENT),
    ("blueprints.search", SEARCH),
    ("tickets.recent", SEARCH),
    ("code-host-writes.merge", IN_THE_BROWSER),
    ("code-host-writes.merge-as", IN_THE_BROWSER),
    ("blueprint-writes.edit", EDIT),
    ("code-host-writes.propose", PROPOSE),
    ("code-host.diff", NOT_WITH_A_PERSONS),
    ("code-host.merge-ways", NOT_WITH_A_PERSONS),
    ("code-host.untold", NOT_WITH_A_PERSONS),
    ("code-host-writes.set-draft", NOT_WITH_A_PERSONS),
    ("blueprints.untold", NOT_WITH_A_PERSONS),
    ("runs.recent", NOT_WITH_A_PERSONS),
    ("runs.run", NOT_WITH_A_PERSONS),
    ("tickets.label-names", NOT_WITH_A_PERSONS),
];

/// The entry's own word for the method that opens an issue, which no
/// underscore tells from the port's.
const OPENS: (&str, &str) = ("blueprint-writes.open", "blueprint-writes.open-blueprint");

/// A call of a method that is served, which is none of its calls on the
/// factory's own project. One text, true of each.
const NO_CALL: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    DESTINATION,
    "the request is not a call a person's token is served for this method on the factory's own project",
);

/// How a request came out: the method by its own name on either list, and
/// the call it is, or the refusal.
pub(super) struct Judged {
    pub(super) method: Option<&'static str>,
    pub(super) call: Result<Stands, Failure>,
}

/// A call that stands: its verb, and what its body is held to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stands {
    pub(super) verb: &'static str,
    pub(super) holds: Holds,
}

/// The judgement of a person's request on a factory's own certificate: of
/// `port_method`, asking `asked` on the project `repo`, by the reach `table`.
pub(super) fn judge(
    table: &ReachTable,
    repo: &str,
    port_method: Option<&str>,
    asked: &Asked<'_>,
    headers: &HeaderMap,
) -> Judged {
    let name = port_method.map(|given| {
        let given = given.replace('_', "-");
        if given == OPENS.0 {
            OPENS.1.to_owned()
        } else {
            given
        }
    });
    let is = |listed: &str| name.as_deref() == Some(listed);
    let served = SERVED.iter().find(|(listed, _)| is(listed));
    let left_out = LEFT_OUT.iter().find(|(listed, _)| is(listed));
    let method = served
        .map(|(listed, _)| *listed)
        .or(left_out.map(|(listed, _)| *listed));
    let fits = table.filled(repo, ReachClass::Person, asked);
    // The person's own account, on its exact row and by whatever name.
    let account = fits
        .iter()
        .any(|fit| matches!(fit, ReachFit::Exact(row) if !credentials(row)));
    let call = if account && asked.method == "GET" {
        Ok(Stands {
            verb: "GET",
            holds: Holds::Nothing,
        })
    } else if let Some((_, calls)) = served {
        // The path alone is the reach's to judge here: the keys are held to
        // the call's own list, each by its name.
        let path = Asked {
            query: None,
            ..*asked
        };
        let rooted = table
            .filled(repo, ReachClass::Person, &path)
            .iter()
            .any(|fit| matches!(fit, ReachFit::Root));
        past_the_root(table, asked)
            .filter(|_| rooted)
            .and_then(|past| calls.iter().find(|call| fits_call(call, &past, asked)))
            .filter(|call| call.holds == Holds::Nothing || board::speaks_json(headers))
            .map(|call| Stands {
                verb: call.verb,
                holds: call.holds,
            })
            .ok_or(NO_CALL)
    } else {
        Err(match left_out {
            Some((_, why)) => Failure::of(StatusCode::SERVICE_UNAVAILABLE, gate::NOT_SERVED, why),
            None => NOT_SERVED,
        })
    };
    Judged { method, call }
}

/// The segments of the path past the project's own address, as they are sent
/// on. The reach has found the address itself to be the certificate's own.
/// None for a path that ends in a slash or has an empty segment.
pub(super) fn past_the_root<'a>(table: &ReachTable, asked: &Asked<'a>) -> Option<Vec<&'a str>> {
    let mut segments: Vec<&str> = asked.path.strip_prefix('/')?.split('/').collect();
    if segments.iter().any(|s| s.is_empty()) {
        return None;
    }
    let root = table.roots.iter().find(|r| r.origin == asked.origin)?;
    let own = root.path.split('/').filter(|s| !s.is_empty()).count();
    (segments.len() >= own).then(|| segments.split_off(own))
}

/// Whether the request is `call`: its verb, each segment of its path in its
/// place, and the keys of its query.
fn fits_call(call: &Call, past: &[&str], asked: &Asked<'_>) -> bool {
    call.verb == asked.method
        && call.path.len() == past.len()
        && call
            .path
            .iter()
            .zip(past)
            .all(|(part, given)| fits_part(part, given))
        && fits_keys(call.keys, asked.query)
}

/// Whether the segment `given`, as it is sent on, is `part`. A word, a
/// number and a commit are written with no escape; a label's name is decoded
/// once, as the code host decodes it, and is one segment still: a slash in it
/// stands escaped, in the one spelling the reach takes.
pub(super) fn fits_part(part: &Part, given: &str) -> bool {
    match part {
        Part::Word(word) => *word == given,
        Part::Number => is_number(given),
        Part::Commit => is_commit(given),
        Part::Label => decoded(given).is_some_and(|name| {
            !name.is_empty()
                && name != "."
                && name != ".."
                && !name.contains(['\\', '%', ';'])
                && (!name.contains('/') || label_segment(&name).as_deref() == Some(given))
        }),
    }
}

/// Whether `query` has these keys alone, each at most once, those that must
/// be there among them, and each with a value of its kind.
fn fits_keys(keys: &[Key], query: Option<&str>) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    if let Some(query) = query {
        for pair in query.split('&') {
            let Some((name, value)) = pair.split_once('=') else {
                return false;
            };
            let fits = keys.iter().any(|key| {
                key.name == name
                    && match key.kind {
                        Kind::Number => is_number(value),
                        Kind::Commit => is_commit(value),
                        Kind::Text(most) => {
                            is_plain(value)
                                && decoded(value)
                                    .is_some_and(|text| (1..=most).contains(&text.chars().count()))
                        }
                    }
            });
            if !fits || seen.contains(&name) {
                return false;
            }
            seen.push(name);
        }
    }
    keys.iter().all(|key| !key.must || seen.contains(&key.name))
}

/// Whether a value is written as a query writes one: visible, and with no
/// mark that opens another key, a query or a fragment.
fn is_plain(given: &str) -> bool {
    given
        .bytes()
        .all(|b| b.is_ascii_graphic() && !b"\\?#;&".contains(&b))
}

/// A number as a path or a key writes one: no sign, no leading zero, no more
/// than ten digits.
fn is_number(given: &str) -> bool {
    (1..=10).contains(&given.len())
        && !given.starts_with('0')
        && given.bytes().all(|b| b.is_ascii_digit())
}

/// A commit's name: forty hex digits, the letters in lower case.
fn is_commit(given: &str) -> bool {
    given.len() == 40
        && given
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `given` with its escapes decoded once: None for an escape that is none,
/// for bytes that are no text, and for a control character.
fn decoded(given: &str) -> Option<String> {
    let text = String::from_utf8(percent_decoded(given.as_bytes())?).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

/// Whether the body of a call that stands is what it `holds` to: read whole
/// by the ports' strict reader, which keeps a key that comes twice.
pub(super) fn body_fits(holds: Holds, body: &[u8]) -> Result<(), Failure> {
    let Holds::Texts(names) = holds else {
        return Ok(());
    };
    let Some(Word::Object(entries)) = read_json(body) else {
        return Err(NO_CALL);
    };
    let fits = !entries.is_empty()
        && entries.iter().enumerate().all(|(n, (name, value))| {
            names.contains(&name.as_str())
                && matches!(value, Word::Text(_))
                && !entries[..n].iter().any(|(held, _)| held == name)
        });
    if fits { Ok(()) } else { Err(NO_CALL) }
}
