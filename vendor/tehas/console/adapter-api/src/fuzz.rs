//! The fuzz surface (#3352): the bodies the six adapter targets of the
//! workspace in ../../fuzz drive and the fixed-corpus tests at the foot of
//! this module run: the URL and path builder of the request gate, its
//! request and answer header filters, the origin reader and host name
//! check of the grants, the persisted operation reader and the adapter's
//! own body reader, the search rule that holds a search to one repository,
//! and the frame codec of the wire profile. Each body holds the property
//! of its parser, so the target, the corpus and the law have one owner.
//! The default-off `fuzzing` feature names this module for the fuzz
//! workspace, and `test` for the corpora: a build for shipping leaves it
//! out.

use std::time::{Duration, Instant};

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tehas_ports::{Got, Sent, Step, Token};
use url::Url;

use crate::bindings::tehas::adapter::http::{Error, Host, Outbound, Rule};
use crate::frame::{self, Bad, Calls, Connection, Item, MAX_CHUNK, MAX_FRAME, PROTOCOL_V};
use crate::http::grant::{
    Body, Call, Credential, Grant, Kind, Limits, Operation, Origin, Route, Type, Var,
};
use crate::http::rules;
use crate::http::wire::{dns_name, Fault, Keys, Outgoing, Wire};
use crate::http::{fuzz_one_repository, fuzz_operation_body, Gate};
use crate::typed;

/// The rules of 10.3 as the fuzz bodies name them: the lists and byte
/// rules restated here as the oracle the filters are held to, so a filter
/// that starts keeping what the spec refuses fails the corpus rather than
/// agreeing with itself. `http/rules.rs` stays their owner in the code.
const SENT: [&str; 3] = ["accept", "content-type", "if-none-match"];
const NEVER_SENT: [&str; 11] = [
    "host",
    "proxy-*",
    "forwarded",
    "x-forwarded-*",
    "connection",
    "transfer-encoding",
    "content-length",
    "authorization",
    "cookie",
    "tehas-*",
    "idempotency-key",
];
const READ: [&str; 6] = [
    "content-type",
    "content-length",
    "etag",
    "last-modified",
    "link",
    "retry-after",
];
const NEVER_READ: [&str; 10] = [
    "set-cookie",
    "set-cookie2",
    "www-authenticate",
    "proxy-authenticate",
    "authentication-info",
    "proxy-authentication-info",
    "location",
    "content-location",
    "refresh",
    "tehas-*",
];

/// The most bytes of one request header's value, as the gate holds it.
const VALUE_MAX: usize = 1024;

/// `p` percent-decoded, or None where a `%` is not followed by two hex
/// digits or the bytes are not UTF-8: the fuzz bodies' own decoder, so a
/// wrong decode alone bites in the corpus and not in both places at once.
fn decode(p: &str) -> Option<String> {
    let b = p.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether `name` is on `list`, a `*` ending a prefix entry, as the gate's
/// lists are read.
fn listed(name: &str, list: &[&str]) -> bool {
    let name = name.to_ascii_lowercase();
    list.iter().any(|l| match l.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == *l,
    })
}

/// Whether `name` is an HTTP header name (RFC 9110's token).
fn token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$&'*+-.^_`|~".contains(&b))
}

/// Whether `value` is an HTTP field value (RFC 9110, 5.5) of at most
/// `VALUE_MAX` bytes: visible ASCII, space and HTAB, no space or HTAB at
/// either end, and so no CR, LF, NUL, DEL or byte past ASCII anywhere.
fn field_value(value: &str) -> bool {
    let b = value.as_bytes();
    let blank = |c: &u8| *c == b' ' || *c == b'\t';
    b.len() <= VALUE_MAX
        && b.iter().all(|c| blank(c) || (b'!'..=b'~').contains(c))
        && !b.first().is_some_and(blank)
        && !b.last().is_some_and(blank)
}

/// The body of the `adapter_url` target: bytes as text through the URL and
/// path builder. The first byte chooses the mode (mod 4), the rest up to
/// the first NUL is the field: 0 the path rules of `path_ok`, 1 the
/// segment rules of `segment_of`, 2 the fill of a tag value into a fixed
/// template and its check by the gate, 3 the rebuild of a literal template
/// through the gate. None of them ever panics, and each claim below is
/// what the code of `http/rules.rs` and `http.rs` holds.
pub fn adapter_url(bytes: &[u8]) {
    let Some((mode, rest)) = bytes.split_first() else {
        return;
    };
    let field = rest.split(|b| *b == 0).next().unwrap_or(rest);
    let text = String::from_utf8_lossy(field);
    match mode % 4 {
        0 => paths(&text),
        1 => segments(&text),
        2 => tag_fill(&text),
        _ => rebuild(&text),
    }
}

/// What `path_ok` keeps holds the rules of 10.3, raw and decoded, and
/// overlaps itself; and the query rule answers a lone key of one type as
/// the type rule does.
fn paths(text: &str) {
    if rules::path_ok(text) {
        assert!(text.starts_with('/'), "{text:?} is not a path");
        assert!(
            text.bytes().all(|b| (b'!'..=b'~').contains(&b)),
            "{text:?} holds a byte outside the path rule"
        );
        let lower = text.to_ascii_lowercase();
        assert!(
            !lower.contains("%2f") && !lower.contains("%5c"),
            "{text:?} escapes a separator or a backslash"
        );
        let decoded = decode(text).expect("path_ok keeps only decodable text");
        for p in [text, decoded.as_str()] {
            assert!(!p.contains(['?', '#', '\\']), "{p:?} ends a path");
            assert!(!p.contains("//"), "{p:?} holds an empty segment");
            assert!(
                !p.split('/').any(|s| s == "." || s == ".."),
                "{p:?} holds a dot step"
            );
        }
        assert!(rules::overlap(text, text), "{text:?} overlaps no path");
    }
    // One query key of one type, answered the same as the type alone:
    // the pair rule of 10.3 over the same text.
    let keys = vec![("page".to_string(), Type::Number)];
    let query = vec![("page".to_string(), text.to_string())];
    assert_eq!(
        rules::query_ok(&keys, &query),
        rules::typed(text, Type::Number),
        "the query rule and the type rule disagree on {text:?}",
    );
}

/// What `segment_of` answers: None exactly for the values it refuses, and
/// otherwise one encoded segment that decodes back to the value. It
/// percent encodes the backslash, `?` and `#` that `path_ok` then refuses,
/// so a segment either passes the path rules or fails them only through
/// one of those three encodings: it is never claimed that it always
/// passes.
fn segments(text: &str) {
    let got = tehas_ports::reach::segment_of(text);
    let refused = text.is_empty()
        || text == "."
        || text == ".."
        || text.contains(['/', '%'])
        || text.chars().any(char::is_control);
    assert_eq!(
        got.is_some(),
        !refused,
        "segment_of read {text:?} as {got:?}"
    );
    if let Some(s) = got {
        assert!(!s.is_empty(), "an empty segment from {text:?}");
        assert!(
            s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)),
            "{s:?} is not one encoded segment"
        );
        assert_eq!(
            decode(&s).as_deref(),
            Some(text),
            "{s:?} does not decode back to {text:?}"
        );
        if !rules::path_ok(&format!("/{s}")) {
            let lower = s.to_ascii_lowercase();
            assert!(
                lower.contains("%5c") || lower.contains("%3f") || lower.contains("%23"),
                "{s:?} of {text:?} fails the path rules for another reason",
            );
        }
    }
}

/// The template of the two gate modes: one tag variable the adapter fills.
const TAG_TEMPLATE: &str = "/r/{mark}";

/// A tag value filled into a fixed template: `fill` Ok means the path
/// `fits` its template, and the gate's own check is the final word on the
/// path rules (a `Tag` may hold `#`, which `fill` encodes and `path_ok`
/// refuses), so the gate refuses with `Rule::Path` exactly when the fill
/// failed, the filled path fails `path_ok`, or the rebuild changes it.
fn tag_fill(text: &str) {
    let vars = vec![("mark".to_string(), Var::Adapter(Type::Tag))];
    let args = vec![("mark".to_string(), text.to_string())];
    let filled = rules::fill(TAG_TEMPLATE, &vars, &args);
    if let Ok(path) = &filled {
        assert!(
            rules::fits(TAG_TEMPLATE, &vars, path),
            "{path:?} does not fit the template that filled it"
        );
        assert!(
            rules::typed(text, Type::Tag),
            "{text:?} filled a tag variable without being one",
        );
    }
    assert!(rules::segment_type(Type::Tag), "a tag fills no segment");
    let whole = filled
        .as_deref()
        .is_ok_and(|p| rules::path_ok(p) && rebuild_holds(p));
    let e = ask(TAG_TEMPLATE, vars, &args);
    assert_eq!(
        matches!(e, Error::Refused(Rule::Path)),
        !whole,
        "the gate answered {e:?} for the tag {text:?} filled to {filled:?}",
    );
}

/// A literal appended to a fixed template, checked whole by the gate: the
/// gate refuses with `Rule::Path` exactly when the path fails `path_ok` or
/// the rebuild at the origin changes it under `Url::set_path`. A template
/// the call cannot name is refused before the call, as `Rule::NoCall`, and
/// so is one with a variable, which this route declares none of.
fn rebuild(text: &str) {
    let template = format!("/p/{text}");
    let e = ask(&template, Vec::new(), &[]);
    if !rules::template_ok(&template) || template.contains('{') {
        assert!(
            matches!(e, Error::Refused(Rule::NoCall)),
            "a call that could not begin answered {e:?} for {template:?}",
        );
        return;
    }
    assert_eq!(
        matches!(e, Error::Refused(Rule::Path)),
        !(rules::path_ok(&template) && rebuild_holds(&template)),
        "the gate answered {e:?} for the template {template:?}",
    );
}

/// The fixed origin of the two gate modes.
fn fixed_origin() -> Origin {
    Origin::new("api", "https://api.example", false, &["GET"], Body::None)
        .expect("the fixed origin is exact")
}

/// Whether the rebuild of `http.rs` keeps `path` whole on the fixed
/// origin: the same steps of the gate's check, the set path, the second
/// parse and the holding.
fn rebuild_holds(path: &str) -> bool {
    let origin = fixed_origin();
    let mut url = origin.url().clone();
    url.set_path(path);
    url.set_query(None);
    Url::parse(url.as_str()).is_ok_and(|again| origin.holds(&again) && again.path() == path)
}

/// One GET of `template` through the gate of one granted origin and one
/// begun call, over a wire that never answers: the error the gate gives
/// before any byte, or the fault of the wire once it leaves. A call that
/// `begin` refused is answered `Rule::NoCall`, which is what a gate with
/// no call in flight must answer.
fn ask(template: &str, vars: Vec<(String, Var)>, args: &[(String, String)]) -> Error {
    let route = Route {
        origin: "api".to_string(),
        method: "GET".to_string(),
        path: template.to_string(),
        vars,
        query: Vec::new(),
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    };
    let call = Call {
        method: "m".to_string(),
        credential: Credential::None,
        routes: vec![route],
        writes: 0,
    };
    let limits = Limits {
        request: Duration::from_secs(5),
        margin: Duration::from_millis(1),
        answer: 4096,
        body: 4096,
        call: 1000,
        pass: 1000,
        redirects: 3,
        unsent: 1_000_000,
        renew: Duration::from_secs(1),
    };
    let grant = Grant::new(vec![fixed_origin()], &[], &[]).expect("the fixed grant is kept");
    let mut gate = Gate::new("p", "i", None, grant, limits, NoWire, NoKeys);
    let begun = gate
        .begin(call, Instant::now() + Duration::from_secs(30), None)
        .is_ok();
    let req = Outbound {
        origin: "api".to_string(),
        method: "GET".to_string(),
        path: template.to_string(),
        args: args.to_vec(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    };
    let e = match gate.request(req) {
        Ok(a) => panic!("a wire that never answers returned {}", a.status),
        Err(e) => e,
    };
    assert_eq!(
        begun,
        !matches!(e, Error::Refused(Rule::NoCall)),
        "begin and the gate disagree about the call of {template:?}",
    );
    e
}

/// The body of the `adapter_headers` target: bytes as a header name, its
/// value and up to four grant extras (the fields, split at NUL) through
/// the request filter `sent` and the answer filter `read`. A header the
/// filters keep is on its list, compared without case, with a token name
/// and, for a sent value, a field value that holds no CR, LF or NUL; a
/// header off the list is never kept, even one a grant names: each answer
/// equals what the lists say, both ways, and what a grant may name as an
/// extra is held to the same never lists.
pub fn adapter_headers(bytes: &[u8]) {
    let mut fields = bytes.split(|b| *b == 0);
    let name = String::from_utf8_lossy(fields.next().unwrap_or_default());
    let value = String::from_utf8_lossy(fields.next().unwrap_or_default());
    let extras: Vec<String> = fields
        .take(4)
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    let named =
        |list: &[&str]| listed(&name, list) || extras.iter().any(|e| e.eq_ignore_ascii_case(&name));
    let kept = rules::sent(&name, &value, &extras);
    assert_eq!(
        kept,
        named(&SENT) && token(&name) && !listed(&name, &NEVER_SENT) && field_value(&value),
        "sent answered {kept} for {name:?}: {value:?}",
    );
    if kept {
        assert!(
            !name.contains(['\r', '\n', '\0']) && !value.contains(['\r', '\n', '\0']),
            "{name:?}: {value:?} ends a header line",
        );
    }
    let read = rules::read(&name, &extras);
    assert_eq!(
        read,
        named(&READ) && !listed(&name, &NEVER_READ),
        "read answered {read} for {name:?}",
    );
    // A grant takes no extra that is no token, so no gate asks with one.
    if read && extras.iter().all(|e| rules::extra_read_ok(e)) {
        assert!(
            !name.contains(['\r', '\n', '\0']),
            "{name:?} is read as a broken name",
        );
    }
    // The grant's own lists: what a grant may name as an extra, and no
    // more, holds for the filter's lists too.
    assert_eq!(
        rules::extra_sent_ok(&name),
        token(&name) && !listed(&name, &NEVER_SENT),
        "a grant named {name:?} as a sent extra against the filter",
    );
    assert_eq!(
        rules::extra_read_ok(&name),
        token(&name) && !listed(&name, &NEVER_READ),
        "a grant named {name:?} as a read extra against the filter",
    );
}

/// The body of the `adapter_origin` target: bytes as text through the
/// origin reader `Origin::new` and the name check `dns_name`, split at
/// NUL. What `Origin::new` accepts meets its own byte rules (10.1:
/// https only, a host of lowercase letters, digits, dots and hyphens, no
/// user information, no port, no path, query or fragment), and the URL
/// reader agrees where it parses. `dns_name` accepts any `xn--` label, so
/// its check is only that it never panics and never keeps a name the URL
/// reader reads as an address, where that reader succeeds.
pub fn adapter_origin(bytes: &[u8]) {
    let mut fields = bytes.split(|b| *b == 0);
    let text = String::from_utf8_lossy(fields.next().unwrap_or_default());
    let name = String::from_utf8_lossy(fields.next().unwrap_or_default());
    origins(&text);
    names(&name);
}

/// What `Origin::new` accepts is an exact https origin by its own rules,
/// and what it refuses is one of its own two refusals. That it accepts a
/// label beginning with a digit or ending with a hyphen, where vetting
/// refuses one, is a known gap of the adapter side (tehas-app/tehas-factory#3352):
/// it is not claimed here either way.
fn origins(text: &str) {
    let again = || Origin::new("api", text, false, &["GET"], Body::None);
    match again() {
        Ok(o) => {
            let trimmed = text.trim_end_matches('/');
            let host = trimmed
                .strip_prefix("https://")
                .expect("an accepted origin is https in its own words");
            assert!(
                !host.is_empty() && !host.contains(['/', '?', '#', '@', ':']),
                "{host:?} of {text:?} is no exact host",
            );
            assert!(!host.ends_with('.'), "{host:?} ends in a dot");
            assert!(
                host.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.'
                }),
                "{host:?} holds a byte no host of a grant holds",
            );
            assert_eq!(o.url().as_str(), format!("https://{host}/"), "{text:?}");
            assert!(o.holds(o.url()), "{text:?} does not hold its own origin");
            let parsed = Url::parse(text).expect("an accepted origin parses");
            assert!(
                matches!(parsed.host(), Some(url::Host::Domain(_))),
                "{text:?} reads as an address",
            );
            assert_eq!(parsed.host_str(), Some(host), "{text:?}");
            assert_eq!(parsed.path(), "/", "{text:?} holds a path");
            assert!(
                parsed.query().is_none() && parsed.fragment().is_none(),
                "{text:?} holds a query or a fragment",
            );
        }
        Err(why) => assert!(
            why.contains("not a URL") || why.contains("not an exact https origin"),
            "unknown refusal {why:?} for {text:?}",
        ),
    }
    assert_eq!(
        again().is_ok(),
        Origin::new("api", text, false, &["GET"], Body::None).is_ok(),
        "{text:?} answered twice two ways"
    );
}

/// What `dns_name` keeps, the URL reader never reads as an address where
/// it parses.
fn names(name: &str) {
    if dns_name(name) {
        if let Ok(u) = Url::parse(&format!("https://{name}")) {
            assert!(
                matches!(u.host(), Some(url::Host::Domain(_))),
                "{name:?} reads as an address",
            );
            assert_eq!(u.host_str(), Some(name), "{name:?} serializes otherwise");
        }
    }
}

/// The body of the `adapter_frame` target: the wire profile's three seams
/// over one stream of bytes. The first byte chooses the mode (mod 3): 0
/// the pure decoder `frame::decode`, 1 a stream of frames through
/// `Connection::take` and `Calls`, 2 the typed reader `typed::decode` of
/// a frame's body into two of the ports' own argument shapes. What the
/// subset cannot carry is refused, never bent: the decoder reads a float
/// head, a tag or an integer past `i64` as `Malformed` (`frame.rs`), and
/// the typed reader refuses the same shapes at the port boundary.
pub fn adapter_frame(bytes: &[u8]) {
    // The profile's two refusals, held to at this seam (typed.rs): what
    // it cannot carry is refused, never bent into a value it can carry.
    assert!(
        typed::encode(&1.5f64).is_err(),
        "a float crossed the profile",
    );
    assert!(
        typed::encode(&u64::MAX).is_err(),
        "an integer past i64 crossed the profile",
    );
    let Some((mode, rest)) = bytes.split_first() else {
        return;
    };
    match mode % 3 {
        0 => decoded(rest),
        1 => streamed(rest),
        _ => typed_body(rest),
    }
}

/// The decoder read whole: `TooLong` exactly for a frame naming more than
/// `MAX_FRAME` bytes, the reader's own two words never its answer (every
/// reader error maps to `Malformed`, `frame.rs`), and what it admits
/// survives its own encoder, names one of the six kinds, and carries a
/// version `take` knows or `take` refuses it.
fn decoded(bytes: &[u8]) {
    use crate::frame::Kind; // the module's `Kind` is the grant's operation kind
    let declared = bytes
        .get(..4)
        .map(|h| u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize);
    let got = frame::decode(bytes);
    assert_eq!(
        matches!(got, Err(Bad::TooLong)),
        declared.is_some_and(|len| len > MAX_FRAME),
        "TooLong answered for a frame naming {declared:?} bytes",
    );
    if let Err(why) = &got {
        assert!(
            !matches!(why, Bad::Nesting | Bad::DuplicateKey),
            "decode answered {why:?}, a word its mapping never gives",
        );
    }
    if let Ok(f) = &got {
        assert_eq!(
            frame::decode(&frame::encode(f)),
            Ok(f.clone()),
            "a frame did not survive its own encoder",
        );
        assert_eq!(
            Kind::parse(f.kind.name()),
            Some(f.kind),
            "a frame names no kind of the six",
        );
        let mut conn = Connection::new();
        let mut calls = Calls::new();
        if conn.take(f, &mut calls).is_ok() {
            assert_eq!(f.v, PROTOCOL_V, "take admitted an unknown version");
        }
    }
}

/// The stream the callers hand the codec, frame after frame, each fed
/// through `Connection::take` and `Calls` as `caller.rs` does. Every frame
/// `take` admits continues the numbering, breaks no call rule, and holds a
/// bytes body within `MAX_CHUNK`. The size rule covers a `Value::Bytes`
/// body only (`frame.rs`): a list or map body passes at any size, a known
/// gap of the profile (tehas-app/tehas-factory#3352), not claimed either
/// way here.
fn streamed(bytes: &[u8]) {
    use crate::frame::Kind; // the module's `Kind` is the grant's operation kind
    let mut conn = Connection::new();
    let mut calls = Calls::new();
    let mut expect: u64 = 0;
    let mut at = 0;
    while let Some(head) = bytes.get(at..at + 4) {
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let Some(end) = at.checked_add(4).and_then(|a| a.checked_add(len)) else {
            return;
        };
        let Some(whole) = bytes.get(at..end) else {
            return;
        };
        let Ok(f) = frame::decode(whole) else { return };
        // What the rules must say before `take` speaks: a take that
        // started admitting what the profile refuses bites here.
        let was_open = calls.has(f.call);
        let chunk = match f.body.item_of() {
            Item::Bytes(b) => Some(b.len()),
            _ => None,
        };
        if conn.take(&f, &mut calls).is_err() {
            return; // the profile closes the connection on this frame
        }
        assert_eq!(f.seq, expect, "take admitted a frame out of order");
        expect += 1;
        match f.kind {
            Kind::Call => assert!(!was_open, "take opened one call twice"),
            Kind::End | Kind::Cancel => {
                assert!(was_open, "take passed a frame for no call in flight")
            }
            Kind::Chunk => {
                if let Some(size) = chunk {
                    assert!(size <= MAX_CHUNK, "a chunk of {size} bytes passed");
                }
            }
            Kind::Ack | Kind::Callback => {}
        }
        at = end;
    }
}

/// A frame's body through the typed reader, into two of the ports'
/// argument shapes: a value they hold comes back whole through their own
/// encoder, and one they cannot hold is refused, never bent.
fn typed_body(bytes: &[u8]) {
    let Ok(f) = frame::decode(bytes) else { return };
    let item = f.body.item_of();
    port_whole::<Step>(&item, "a step");
    port_whole::<Got<u64>>(&item, "an outcome");
}

/// One port shape over the body: what `typed::decode` admits, its own
/// `typed::encode` gives back the same value.
fn port_whole<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    item: &Item,
    what: &str,
) {
    if let Ok(x) = typed::decode::<T>(item) {
        let again = typed::encode(&x)
            .unwrap_or_else(|why| panic!("a decoded {what} cannot go back: {why}"));
        assert_eq!(
            typed::decode::<T>(&again),
            Ok(x),
            "a {what} bent through its own encoder",
        );
    }
}

/// A wire that answers nothing: the gate refuses its request or faults
/// with this, never answers it.
struct NoWire;

impl Wire for NoWire {
    fn send(&mut self, _: &Outgoing<'_>) -> Result<crate::http::wire::Incoming, Fault> {
        Err(Fault::Unavailable(Sent::No))
    }
    fn upstream(&self) -> bool {
        false
    }
}

/// Keys with nothing to give: no token, and no secret to find.
struct NoKeys;

impl Keys for NoKeys {
    fn factory(&mut self, _: &str, _: Instant) -> Option<Token> {
        None
    }
    fn secret_in(&self, _: &[u8]) -> bool {
        false
    }
    fn longest_secret(&self) -> usize {
        0
    }
}

/// The most bytes of one text or body the two operation readers take.
const TEXT_MAX: usize = 64 * 1024;

/// The search rule of the reach these readers make their operations of:
/// the words a vetted entry holds for the origin, so the readers judge
/// what the gate judges, on one reach and not a copy.
fn fixture_search() -> tehas_ports::Search {
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    tehas_ports::Search {
        scope: "repo".to_string(),
        plain: words(&["is", "label", "sort", "in", "state", "no"]),
        dated: words(&["closed", "created", "updated"]),
        refused: vec![],
        field: Some("search".to_string()),
        argument: Some("query".to_string()),
        key: Some("q".to_string()),
        order: None,
    }
}

/// The reach of the two readers: its search alone is read.
fn fixture_reach() -> tehas_ports::Reach {
    tehas_ports::Reach {
        roots: vec![tehas_ports::Root {
            origin: "api".to_string(),
            path: "/workspaces/{owner}/{name}".to_string(),
            barred: vec![],
        }],
        locators: vec![],
        exact: vec![],
        chosen: vec![],
        persisted: None,
        search: Some(fixture_search()),
        authored: None,
        answers: None,
        headers: Default::default(),
    }
}

/// The one operation's name mode A reads every text as defining, and the
/// fixed route's persisted operation's name besides.
const OP_NAME: &str = "Op";

/// The body of the `graphql_operation` target: a persisted operation's
/// text and a kind bit through the operation reader `Operation::new`, or
/// the adapter's own body bytes through the reader the gate calls on a
/// graphql route, `operation_body` (http.rs:264). The first byte chooses
/// the reader (bit 0) and, for the operation reader, the kind (bit 1);
/// the rest is the text or the body, capped at 64 KiB. The sha256 is
/// computed from the text, so the hash check (grant.rs:220-226) passes
/// and the reader runs on what the bytes say.
pub fn graphql_operation(bytes: &[u8]) {
    let Some((head, rest)) = bytes.split_first() else {
        return;
    };
    let rest = &rest[..rest.len().min(TEXT_MAX)];
    if head & 1 == 0 {
        let kind = if head & 2 == 0 {
            Kind::Query
        } else {
            Kind::Mutation
        };
        let text = String::from_utf8_lossy(rest);
        read_operation(&text, kind);
    } else {
        read_body_bytes(rest);
    }
}

/// What `Operation::new` keeps is held to its own words (grant.rs:209-241
/// and the doc of `defines`, grant.rs:293-299): exactly one operation of
/// the kind and name it was given, fragments beside it alone, no
/// subscription at an operation head, a text whose every search reads one
/// variable (`searched`, which `new` needs to answer Some, grant.rs:231),
/// and declared and search variables that are words of letters, digits
/// and `_`, none empty. The head check is the body's own counter
/// (`heads`), which never reads the parser's decisions.
fn read_operation(text: &str, kind: Kind) {
    let sum: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let Ok(op) = Operation::new(OP_NAME, kind, &sum, text, &fixture_search()) else {
        return;
    };
    assert_eq!(op.name, OP_NAME, "{text:?} kept another name");
    assert_eq!(op.kind, kind, "{text:?} kept another kind");
    assert_eq!(op.text, text, "{text:?} is not the text kept");
    let searches = op
        .searches
        .as_ref()
        .expect("a kept text the search rule refused");
    // What `declared` (grant.rs:247-291) and the token read of `searched`
    // guarantee: a name of word characters, never empty. That a variable
    // may open with a digit, where a GraphQL name may not, is a known gap
    // of the reader (tehas-app/tehas-factory#3352): a text like
    // `query Op ($1x: String!) { a }` is kept with the variable `1x`. It
    // is not claimed here either way; the seed digit-named-variable.gql
    // stands as one.
    for (name, _) in op.variables.iter() {
        assert!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{name:?} is no word of the reader's own taking in {text:?}",
        );
    }
    for name in searches.iter() {
        assert!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{name:?} is no word of the reader's own taking in {text:?}",
        );
    }
    let (tail, heads) = heads(text);
    assert!(tail.is_empty(), "{text:?} holds words outside a definition");
    let mut count = 0;
    for head in heads {
        match head.as_slice() {
            [word, name] => {
                assert_ne!(
                    word, "subscription",
                    "{text:?} subscribes at an operation head"
                );
                assert!(
                    word == "query" || word == "mutation",
                    "{text:?} opens with {word:?}, no operation word",
                );
                let head_kind = if word == "query" {
                    Kind::Query
                } else {
                    Kind::Mutation
                };
                assert!(name_ok(name), "{name:?} of {text:?} is no name");
                assert_eq!(name, OP_NAME, "{text:?} names {name:?}, not {OP_NAME:?}");
                assert_eq!(head_kind, kind, "{text:?} is of no asked kind");
                count += 1;
            }
            [word, f, on, ty] => {
                assert!(word == "fragment" && on == "on", "{text:?} heads {head:?}");
                assert!(
                    name_ok(f) && f != "on" && name_ok(ty),
                    "{head:?} of {text:?} names no fragment"
                );
            }
            other => {
                panic!("the head {other:?} of {text:?} is no named query, mutation or fragment")
            }
        }
    }
    assert_eq!(count, 1, "{text:?} defines {count} operations");
}

/// Whether `s` is a GraphQL name: a letter or `_`, then those and digits
/// (the rule `name_ok` holds at grant.rs:429-432, written here again for
/// the body to hold the reader to).
fn name_ok(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The body's own counter of the heads of `text`: the words at the top,
/// between the braces that open a selection, strings and block strings
/// skipped. It returns the words of each definition's head and, last, the
/// words after the last one. It reads the bytes as they stand and never
/// asks `defines` (grant.rs:300), so it can hold the reader to its word.
fn heads(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    let mut heads: Vec<Vec<String>> = vec![Vec::new()];
    let mut word = String::new();
    let mut depth = 0usize;
    let mut i = 0;
    let push = |heads: &mut Vec<Vec<String>>, word: &mut String| {
        if !word.is_empty() {
            heads
                .last_mut()
                .expect("the first head is always open")
                .push(std::mem::take(word));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            if at(i, "\"\"\"") {
                i += 3;
                while !at(i, "\"\"\"") {
                    assert!(i < chars.len(), "a block string of {text:?} does not close");
                    i += if at(i, "\\\"\"\"") { 4 } else { 1 };
                }
                i += 3;
            } else {
                i += 1;
                loop {
                    match chars.get(i) {
                        None | Some('\n' | '\r') => {
                            panic!("a string of {text:?} does not close")
                        }
                        Some('\\') => i += 2,
                        Some('"') => break,
                        Some(_) => i += 1,
                    }
                }
                i += 1;
            }
            continue;
        }
        if matches!(c, '{' | '}' | '(' | '[' | ')' | ']') {
            push(&mut heads, &mut word);
            match c {
                '{' => {
                    if depth == 0 {
                        heads.push(Vec::new());
                    }
                    depth += 1;
                }
                '(' | '[' => depth += 1,
                _ => {
                    assert!(depth > 0, "a bracket of {text:?} closes none");
                    depth -= 1;
                }
            }
            i += 1;
            continue;
        }
        if depth == 0 {
            if matches!(c, ' ' | '\t' | '\n' | '\r') {
                push(&mut heads, &mut word);
            } else {
                word.push(c);
            }
        }
        i += 1;
    }
    push(&mut heads, &mut word);
    let (tail, defs) = heads.split_last().expect("the first head is always open");
    (tail.clone(), defs.to_vec())
}

/// The fixed route of mode B: one POST holding one persisted search
/// operation, its one search variable filled from the instance with a
/// string the search rule holds, and no other variable.
const SEARCH_TEXT: &str = "query Op ($q: String!) { search(type: ISSUE, query: $q) { nodes { ... on Issue { title } } } }";
const REPOSITORY: &str = "acme/widgets";
const HELD_QUERY: &str = "repo:acme/widgets is:open";

/// The fixed route, made new each time: its operation goes through the
/// reader that keeps it, so the route holds what a host's table would.
fn search_route() -> Route {
    let sum: String = Sha256::digest(SEARCH_TEXT.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let op = Operation::new(OP_NAME, Kind::Query, &sum, SEARCH_TEXT, &fixture_search())
        .expect("the fixed search operation is one");
    Route {
        origin: "api".to_string(),
        method: "POST".to_string(),
        path: "/operations".to_string(),
        vars: vec![("q".to_string(), Var::Instance(HELD_QUERY.to_string()))],
        query: Vec::new(),
        body: Some(4096),
        write: false,
        idempotent: false,
        persisted: Some(op),
    }
}

/// The adapter's own body bytes given to `operation_body` (http.rs:264)
/// against the fixed route: the answer is Ok exactly when the bytes are
/// one JSON object of `operation`, a string naming the route's operation,
/// and `variables`, an empty object (http.rs:270-283, and the name check
/// at :284-291); the body sent then holds the route's text as its query
/// and the operation's name (http.rs:327-331), and every search variable
/// of the operation passes `one_repository` of the repository
/// (http.rs:321-326).
fn read_body_bytes(bytes: &[u8]) {
    let route = search_route();
    let op = route
        .persisted
        .as_ref()
        .expect("the fixed route holds one operation");
    let alone = serde_json::from_slice::<Value>(bytes).is_ok_and(|top| match top {
        Value::Object(top) => {
            top.len() == 2
                && top.get("operation") == Some(&Value::String(OP_NAME.to_string()))
                && top.get("variables") == Some(&Value::Object(serde_json::Map::new()))
        }
        _ => false,
    });
    match fuzz_operation_body(
        [&route].into_iter(),
        Some(bytes),
        Some(REPOSITORY),
        Some(&fixture_reach()),
    ) {
        Ok((r, out)) => {
            assert!(
                alone,
                "an Ok for bytes that are no object of the two fields: {bytes:?}"
            );
            assert_eq!(
                r.path, "/operations",
                "the fixed route answered another path"
            );
            let sent: Value = serde_json::from_slice(&out).expect("the sent body is JSON");
            let fields = sent.as_object().expect("the sent body is an object");
            assert_eq!(
                fields.get("query").and_then(|v| v.as_str()),
                Some(SEARCH_TEXT),
                "the sent query is no longer the route's text",
            );
            assert_eq!(
                fields.get("operationName").and_then(|v| v.as_str()),
                Some(OP_NAME),
                "the sent body names another operation",
            );
            let vars = fields
                .get("variables")
                .and_then(|v| v.as_object())
                .expect("the sent body holds its variables");
            for name in op
                .searches
                .as_ref()
                .expect("the fixed operation reads its searches")
            {
                let given = vars
                    .get(name)
                    .and_then(|v| v.as_str())
                    .expect("a search variable filled from the instance");
                assert!(
                    fuzz_one_repository(&fixture_search(), given, REPOSITORY),
                    "the search variable {name:?} asks more than one repository: {given:?}",
                );
            }
        }
        Err(rule) => assert!(
            !alone,
            "a body of its two exact fields was refused {rule:?}: {bytes:?}"
        ),
    }
}

/// The body of the `adapter_search` target: a search string and a
/// repository's name, split at NUL, through `Search::one_repository`
/// (tehas-ports, reach/search.rs). It never panics; what it keeps asks
/// the issues of one repository alone, as its own doc says: a plain
/// `repo:` term naming the repository once, in any case, beside words,
/// phrases and qualifiers that name none.
pub fn adapter_search(bytes: &[u8]) {
    let mut fields = bytes.split(|b| *b == 0);
    let query = String::from_utf8_lossy(fields.next().unwrap_or_default());
    let repo = String::from_utf8_lossy(fields.next().unwrap_or_default());
    holds_one_repository(&query, &repo);
}

/// What `Search::one_repository` keeps is held to the rule its doc
/// states and its code holds (tehas-ports, reach/search.rs, with the
/// `repo` term and the count as `Search::searched` reads them): the
/// terms, split by the body's own read of the same split, hold exactly
/// one plain `repo:`
/// term, its value one owner and one repository name, and it is the given
/// repository in any case; a term of no `:` that opens with a quote is a
/// closed phrase.
fn holds_one_repository(query: &str, repo: &str) {
    let held = fuzz_one_repository(&fixture_search(), query, repo);
    if !held {
        return;
    }
    let (terms, closed) = terms(query);
    assert!(closed, "a held search {query:?} leaves a quote open");
    let mut named = 0;
    let mut value = String::new();
    for term in &terms {
        if term.is_empty() {
            continue;
        }
        if term.starts_with('"') {
            assert!(
                term.len() >= 2 && term.ends_with('"') && term.matches('"').count() == 2,
                "{query:?} holds {term:?}, no closed phrase",
            );
            continue;
        }
        if let Some((key, v)) = term.split_once(':') {
            if key.eq_ignore_ascii_case("repo") {
                named += 1;
                value = v.to_string();
            }
        }
    }
    assert_eq!(
        named, 1,
        "a held search {query:?} names {named} repositories"
    );
    assert_eq!(
        value.split('/').count(),
        2,
        "{query:?} asks {value:?}, not one owner and one repository",
    );
    assert!(
        value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/')),
        "{query:?} asks {value:?}, spelt otherwise than plain",
    );
    assert!(
        value.eq_ignore_ascii_case(repo),
        "{query:?} asks {value:?}, not {repo:?}",
    );
}

/// The body's own read of the split the search rule makes (the one
/// `Search::one_repository` reads): terms at the spaces outside quotes, the
/// quote marks kept in their term, and whether the last quote closed.
fn terms(q: &str) -> (Vec<String>, bool) {
    let mut terms = vec![String::new()];
    let mut quoted = false;
    for c in q.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c == ' ' && !quoted {
            terms.push(String::new());
            continue;
        }
        terms.last_mut().expect("a term is always open").push(c);
    }
    (terms, !quoted)
}

#[cfg(test)]
mod corpora {
    //! The fixed corpora of #3352, run as ordinary tests in CI: every file
    //! under `fuzz/corpora/<target>/` goes through the same body the
    //! cargo-fuzz target drives, so a parse that accepts what the spec
    //! refuses fails the gate without a campaign. The long nightly runs
    //! are the fuzz workspace's; this is the floor.

    use super::{
        adapter_frame, adapter_headers, adapter_origin, adapter_search, adapter_url,
        graphql_operation,
    };
    use std::path::PathBuf;

    /// Every file of one corpus, through one body.
    fn run(target: &str, body: impl Fn(&[u8])) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("fuzz")
            .join("corpora")
            .join(target);
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|why| panic!("the corpus of {target} must be checked in: {why}"))
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        assert!(
            !files.is_empty(),
            "the corpus of {target} holds nothing to run"
        );
        for file in files {
            let bytes = std::fs::read(&file)
                .unwrap_or_else(|why| panic!("{} does not read: {why}", file.display()));
            body(&bytes);
        }
    }

    #[test]
    fn the_adapter_url_corpus_builds_only_whole_paths() {
        run("adapter_url", adapter_url);
    }

    #[test]
    fn the_adapter_headers_corpus_keeps_only_listed_headers() {
        run("adapter_headers", adapter_headers);
    }

    #[test]
    fn the_adapter_origin_corpus_reads_only_exact_origins() {
        run("adapter_origin", adapter_origin);
    }

    #[test]
    fn the_graphql_operation_corpus_reads_only_single_operations() {
        run("graphql_operation", graphql_operation);
    }

    #[test]
    fn the_adapter_search_corpus_holds_one_repository() {
        run("adapter_search", adapter_search);
    }

    #[test]
    fn the_adapter_frame_corpus_reads_only_the_profiles_frames() {
        run("adapter_frame", adapter_frame);
    }
}
