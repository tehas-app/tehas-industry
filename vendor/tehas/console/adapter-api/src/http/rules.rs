//! The request gate's pure rules (spec 10.1 and 10.3): the path rules, a
//! template filled into one path, the typed values, and the header lists.
//! No effect: each takes text and answers whether it keeps its rule.

use super::grant::{Type, Var};

/// Whether `path` keeps 10.3's path rules, raw and once percent-decoded:
/// `^/[!-~]*$`, no `?`, `#` or `\`, no `%2F` or `%5C` in either case, no
/// `//` anywhere and no `.` or `..` segment.
pub fn path_ok(path: &str) -> bool {
    if !path.starts_with('/') || !path.bytes().all(|b| (b'!'..=b'~').contains(&b)) {
        return false;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2f") || lower.contains("%5c") {
        return false;
    }
    let Some(decoded) = decode(path) else {
        return false;
    };
    [path, decoded.as_str()].iter().all(|p| {
        !p.contains(['?', '#', '\\'])
            && !p.contains("//")
            && !p.split('/').any(|s| s == "." || s == "..")
    })
}

/// `p` percent-decoded, or None where a `%` is not followed by two hex
/// digits or the bytes are not UTF-8.
pub(crate) fn decode(p: &str) -> Option<String> {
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

/// The variable a template segment names, as `{name}`.
pub fn variable(segment: &str) -> Option<&str> {
    let name = segment.strip_prefix('{')?.strip_suffix('}')?;
    let ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    ok.then_some(name)
}

/// Whether `template` is a route's path template: the path rules, and every
/// `{` or `}` part of a whole-segment variable.
pub fn template_ok(template: &str) -> bool {
    path_ok(template)
        && template
            .split('/')
            .skip(1)
            .all(|s| variable(s).is_some() || !s.contains(['{', '}']))
}

/// Whether `a` and `b`, each a template or a filled path, can name one
/// path: as many segments, a trailing slash read as absent, and each pair
/// the same once percent-decoded, in any ASCII case, or one of the two a
/// variable and the other not empty. The one test of which routes a path
/// is charged to, and of which routes overlap: it errs on the side of
/// overlap, as a supplier may serve a path with a trailing slash as the
/// path without it and read a literal in either case, so a route set it
/// cannot tell apart never begins.
pub fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = (segments(a), segments(b));
    let same = |x: &str, y: &str| {
        x.eq_ignore_ascii_case(y)
            || decode(x).is_some_and(|d| decode(y).is_some_and(|e| d.eq_ignore_ascii_case(&e)))
    };
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(x, y)| match (variable(x), variable(y)) {
                (None, None) => same(x, y),
                _ => !x.is_empty() && !y.is_empty(),
            })
}

/// The segments of `path` split on `/`, a trailing empty one dropped but
/// the root's.
fn segments(path: &str) -> Vec<&str> {
    let mut s: Vec<&str> = path.split('/').collect();
    if s.len() > 2 && s.last() == Some(&"") {
        s.pop();
    }
    s
}

/// Why a template could not be filled.
#[derive(Debug, PartialEq, Eq)]
pub enum Unfilled {
    /// A variable has no value, or the adapter gave one the template does
    /// not name, or one twice.
    Args,
    /// The adapter gave a value the host fills, other than the host's.
    Host,
    /// A value is not of its type or breaks the segment rules.
    Value,
}

/// `template` filled from `vars` (the route's sources) and `args` (what the
/// adapter gave), each value checked and encoded as exactly one segment.
pub fn fill(
    template: &str,
    vars: &[(String, Var)],
    args: &[(String, String)],
) -> Result<String, Unfilled> {
    let mut used = vec![false; args.len()];
    let mut out = String::new();
    let last = template.split('/').next_back();
    for segment in template.split('/').skip(1) {
        out.push('/');
        let Some(name) = variable(segment) else {
            out.push_str(segment);
            continue;
        };
        let given = args.iter().position(|(k, _)| k == name);
        if let Some(i) = given {
            used[i] = true;
        }
        let given = given.map(|i| args[i].1.as_str());
        let source = vars.iter().find(|(k, _)| k == name).map(|(_, v)| v);
        let value = match (source, given) {
            (None, _) => return Err(Unfilled::Args),
            (Some(Var::Instance(_)), Some(_)) => return Err(Unfilled::Host),
            (Some(Var::Instance(v)), None) => v.as_str(),
            (Some(Var::Intent(_, v)), Some(g)) if g != v => return Err(Unfilled::Host),
            (Some(Var::Intent(_, v)), _) => v.as_str(),
            (Some(Var::Adapter(ty)), Some(g)) if typed(g, *ty) => g,
            (Some(Var::Adapter(_)), _) => return Err(Unfilled::Value),
            (Some(Var::Adapters(..)), _) => return Err(Unfilled::Value),
            (Some(Var::Argument(..) | Var::Arguments(..)), _) => return Err(Unfilled::Host),
        };
        // The path of a file of a project lies in folders: the last
        // segment, the adapter's text, is many segments. The whole was
        // held to its type above; every part goes through segment_of as
        // it stands, so an empty part, a dot part, two dots, a percent
        // sign and a control character are refused, and the parts are
        // joined with a slash.
        let filled = if matches!(source, Some(Var::Adapter(Type::Text(_)))) && Some(segment) == last
        {
            value
                .split('/')
                .map(|part| segment_of(part).ok_or(Unfilled::Value))
                .collect::<Result<Vec<String>, Unfilled>>()?
                .join("/")
        } else if matches!(source, Some(Var::Intent(Type::Ref, _))) && Some(segment) == last {
            // The last segments of a write: the branch of the call goes
            // out whole. The load admits a ref intent nowhere else, so
            // here the whole stands held to the ref rules and every
            // part through segment_of as it stands, joined with a slash.
            if !typed(value, Type::Ref) {
                return Err(Unfilled::Value);
            }
            value
                .split('/')
                .map(|part| segment_of(part).ok_or(Unfilled::Value))
                .collect::<Result<Vec<String>, Unfilled>>()?
                .join("/")
        } else if matches!(source, Some(Var::Adapter(Type::Label))) {
            // The mark of a proposal: its slash and space encoded inside
            // one segment, the dot standing.
            label_segment(value).ok_or(Unfilled::Value)?
        } else {
            segment_of(value).ok_or(Unfilled::Value)?
        };
        out.push_str(&filled);
    }
    let twice = args
        .iter()
        .enumerate()
        .any(|(i, (k, _))| args[..i].iter().any(|(j, _)| j == k));
    if twice || used.contains(&false) {
        return Err(Unfilled::Args);
    }
    Ok(out)
}

/// Whether `path`, a filled path such as a redirect's, is one `fill` could
/// have made of `template` and `vars`: as many segments, each literal one
/// the same once percent-decoded, and each variable's segment, decoded,
/// the host's value where the host fills it and of its type and the
/// segment rules where the adapter does.
pub fn fits(template: &str, vars: &[(String, Var)], path: &str) -> bool {
    let t: Vec<&str> = template.split('/').collect();
    let p: Vec<&str> = path.split('/').collect();
    let one = |x: &str, y: &str| -> bool {
        let Some(got) = decode(y) else {
            return false;
        };
        let Some(name) = variable(x) else {
            return decode(x).is_some_and(|want| want == got);
        };
        match vars.iter().find(|(k, _)| k == name).map(|(_, v)| v) {
            Some(Var::Instance(v)) | Some(Var::Intent(_, v)) => got == *v,
            Some(Var::Adapter(Type::Label)) => {
                typed(&got, Type::Label) && label_segment(&got).is_some()
            }
            Some(Var::Adapter(ty)) => typed(&got, *ty) && segment_of(&got).is_some(),
            Some(Var::Adapters(..) | Var::Argument(..) | Var::Arguments(..)) | None => false,
        }
    };
    // The tail of a file's path, and the last segments of a write: where
    // the template's last segment is the adapter's text or the ref
    // intent of the call, the rest of the path, one segment or more,
    // holds the fill's rules: the whole is of its type and every part
    // goes through segment_of as it stands. Everywhere else the number
    // of segments stays equal.
    enum Tail {
        Text(Type),
        Ref(String),
    }
    let tail = t
        .last()
        .and_then(|s| variable(s))
        .and_then(|name| {
            vars.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v)
                .and_then(|v| match v {
                    Var::Adapter(ty @ Type::Text(_)) => Some(Tail::Text(*ty)),
                    Var::Intent(Type::Ref, whole) => Some(Tail::Ref(whole.clone())),
                    _ => None,
                })
        })
        .map(|ty| (t.len() - 1, ty));
    match tail {
        None => t.len() == p.len() && t.iter().zip(&p).all(|(x, y)| one(x, y)),
        Some((k, Tail::Text(ty))) => {
            p.len() > k
                && t.iter().take(k).zip(&p).all(|(x, y)| one(x, y))
                && p[k..]
                    .iter()
                    .map(|y| decode(y))
                    .collect::<Option<Vec<String>>>()
                    .is_some_and(|parts| {
                        typed(&parts.join("/"), ty) && parts.iter().all(|s| segment_of(s).is_some())
                    })
        }
        Some((k, Tail::Ref(whole))) => {
            // The last segments of a write: the filled path is exactly
            // the parts of the call's own branch, each in the form
            // segment_of gives it, the whole held to the ref rules. No
            // other word of a ref fits, so no other branch moves.
            let want: Option<Vec<String>> = whole.split('/').map(segment_of).collect();
            typed(&whole, Type::Ref)
                && p.len() > k
                && t.iter().take(k).zip(&p).all(|(x, y)| one(x, y))
                && want.is_some_and(|want| {
                    p.len() == k + want.len()
                        && p[k..]
                            .iter()
                            .zip(&want)
                            .all(|(y, w)| decode(y).is_some_and(|got| got == *w))
                })
        }
    }
}

/// Whether `query`, a redirect's decoded query pairs, keeps the route's
/// `keys`: each key the route's, each once, and each value of its type.
pub fn query_ok(keys: &[(String, Type)], query: &[(String, String)]) -> bool {
    query.iter().enumerate().all(|(n, (k, v))| {
        let ty = keys.iter().find(|(q, _)| q == k).map(|(_, t)| *t);
        !query[..n].iter().any(|(j, _)| j == k) && ty.is_some_and(|t| typed(v, t))
    })
}

/// Whether a hop's `query` keeps the route's listed `keys` of their
/// types and lets every other key pass (tehas-app/tehas-factory#5526).
pub fn query_listed(keys: &[(String, Type)], query: &[(String, String)]) -> bool {
    query.iter().all(|(k, v)| {
        keys.iter()
            .find(|(q, _)| q == k)
            .is_none_or(|(_, t)| typed(v, *t))
    })
}

/// Whether a hop's carried pairs stand whole: each key once, no value
/// with a control character (tehas-app/tehas-factory#5526).
pub fn query_once(query: &[(String, String)]) -> bool {
    query.iter().enumerate().all(|(n, (k, v))| {
        !query[..n].iter().any(|(j, _)| j == k) && !v.chars().any(char::is_control)
    })
}

/// `value` percent-encoded as one segment, every byte but the unreserved
/// ones of RFC 3986; None where it is empty, `.` or `..`, or holds a `/`,
/// a `%`, a control character or NUL.
pub fn segment_of(value: &str) -> Option<String> {
    let refused = value.is_empty()
        || value == "."
        || value == ".."
        || value.contains(['/', '%'])
        || value.chars().any(char::is_control);
    if refused {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

/// `value` percent-encoded as one segment for the label kind: the slash
/// of a mark's name speaks its percent form inside the one segment and
/// the space its, the dot stands; every other byte as `segment_of`
/// speaks it. A value with an empty part, or a part that is a dot or two
/// dots (a leading or trailing slash is an empty part), is None.
pub fn label_segment(value: &str) -> Option<String> {
    Some(
        value
            .split('/')
            .map(segment_of)
            .collect::<Option<Vec<String>>>()?
            .join("%2F"),
    )
}

/// Whether a type may fill a path segment: text and a branch name may not
/// (a `ref` holds `/`), so they travel as a query value or in a body.
pub fn segment_type(ty: Type) -> bool {
    !matches!(ty, Type::Text(_) | Type::Ref | Type::Bool | Type::Cursor)
}

/// Whether a type is one the adapter may give a persisted route: a page
/// token's and the scalars a search's paging and marks are made of.
pub fn adapter_scalar(ty: Type) -> bool {
    matches!(
        ty,
        Type::Number | Type::BigId | Type::Bool | Type::Datetime | Type::Label | Type::Cursor
    )
}

/// Whether `value` is of the type `ty` (spec 10.1's typed values). The
/// one definition of each kind lives in `tehas-ports` beside the reach's
/// own words, so the gate and the reach's fill take the same values for
/// a kind: this matches the type onto those checks and adds nothing of
/// its own. The law `the_gate_and_the_fill_take_the_same_values_by_kind`
/// holds the pairing.
pub fn typed(value: &str, ty: Type) -> bool {
    use tehas_ports::reach as kinds;
    match ty {
        Type::Number => kinds::number_ok(value),
        Type::BigId => kinds::bigid_ok(value),
        Type::Sha => kinds::sha_ok(value),
        Type::Ref => kinds::git_ref_ok(value),
        Type::Tag => kinds::tag_ok(value),
        Type::Filename => kinds::filename_ok(value),
        Type::Label => kinds::label_ok(value),
        Type::Login => kinds::login_ok(value),
        Type::Datetime => kinds::datetime_ok(value),
        Type::Text(max) => kinds::text_ok(value, max),
        Type::Bool => kinds::bool_ok(value),
        Type::Cursor => kinds::cursor_ok(value),
    }
}

/// The request headers any adapter may send, lower case.
const SENT: [&str; 3] = ["accept", "content-type", "if-none-match"];

/// Request headers never sent from an adapter, whatever a grant names. A
/// `*` ends a prefix.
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

/// The answer headers any adapter may read, lower case.
const READ: [&str; 6] = [
    "content-type",
    "content-length",
    "etag",
    "last-modified",
    "link",
    "retry-after",
];

/// Answer headers that never reach an adapter, whatever a grant names:
/// session state; the origin's and a proxy's word on credentials; a pointer
/// elsewhere, as the gate follows redirects itself; the host's and the
/// upstream's own `tehas-` headers.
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

fn listed(name: &str, list: &[&str]) -> bool {
    let name = name.to_ascii_lowercase();
    list.iter().any(|l| match l.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => name == *l,
    })
}

/// Whether a grant may name `name` as an extra request header.
pub fn extra_sent_ok(name: &str) -> bool {
    token(name) && !listed(name, &NEVER_SENT)
}

/// Whether a grant may name `name` as an extra answer header.
pub fn extra_read_ok(name: &str) -> bool {
    token(name) && !listed(name, &NEVER_READ)
}

/// Whether the adapter may send the header `name: value`, with `extras`
/// the grant's.
pub fn sent(name: &str, value: &str, extras: &[String]) -> bool {
    let named = listed(name, &SENT) || extras.iter().any(|e| e.eq_ignore_ascii_case(name));
    named && token(name) && !listed(name, &NEVER_SENT) && field_value(value)
}

/// The most bytes of one request header's value.
const VALUE_MAX: usize = 1024;

/// Whether `value` is an HTTP field value (RFC 9110, 5.5) of at most
/// `VALUE_MAX` bytes: visible ASCII, space and HTAB, with no space or HTAB
/// at either end. No other control byte, no DEL and no byte past ASCII.
fn field_value(value: &str) -> bool {
    let b = value.as_bytes();
    let blank = |c: &u8| *c == b' ' || *c == b'\t';
    b.len() <= VALUE_MAX
        && b.iter().all(|c| blank(c) || (b'!'..=b'~').contains(c))
        && !b.first().is_some_and(blank)
        && !b.last().is_some_and(blank)
}

/// Whether the adapter may read the answer header `name`, with `extras` the
/// grant's.
pub fn read(name: &str, extras: &[String]) -> bool {
    let named = listed(name, &READ) || extras.iter().any(|e| e.eq_ignore_ascii_case(name));
    named && !listed(name, &NEVER_READ)
}

/// An HTTP header name (RFC 9110's token).
fn token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$&'*+-.^_`|~".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_paths_overlap_where_one_path_fits_both() {
        assert!(overlap("/items/{item}/{what}", "/items/{item}/lock"));
        assert!(overlap("/items/{item}/lock", "/items/9/lock"));
        assert!(overlap("/items/{item}", "/items/{other}"));
        assert!(overlap("/items/9/lock", "/items/9/%6Cock"));
        assert!(overlap("/items/kind:bug", "/items/kind%3Abug"));
        assert!(!overlap("/items/{item}", "/items/{item}/lock"));
        assert!(!overlap("/items/{item}/lock", "/items/{item}/unlock"));
        assert!(overlap("/items/{item}/lock", "/items/9/Lock"));
        assert!(overlap("/items/{item}/Lock", "/items/{item}/lock"));
        assert!(overlap("/items/{item}/LOCK", "/items/{item}/%6Cock"));
        assert!(!overlap("/items/{item}/lock", "/items/{item}/locks"));
        assert!(!overlap("/items/{item}", "/items/"));
        assert!(overlap("/items/{item}/{what}/", "/items/{item}/lock"));
        assert!(overlap("/items/{item}/lock", "/items/9/lock/"));
        assert!(overlap("/x/", "/x"));
        assert!(overlap("/", "/"));
        assert!(!overlap("/", "/x"));
        assert!(!overlap("/x//", "/x"));
    }

    #[test]
    fn the_path_rules_hold_raw_and_decoded() {
        assert!(path_ok("/items/7/marks"));
        assert!(path_ok("/items/kind%3Abug"));
        for p in [
            "items",
            "/a?b",
            "/a#b",
            "/a\\b",
            "/a//b",
            "//a",
            "/a/./b",
            "/a/../b",
            "/a/%2e%2e/b",
            "/a/%2E/b",
            "/a%2Fb",
            "/a%2fb",
            "/a%5Cb",
            "/a%5cb",
            "/a%3Fb",
            "/a%23b",
            "/a b",
            "/a\u{7f}",
            "/a%zz",
            "/a/%",
            "/é",
        ] {
            assert!(!path_ok(p), "{p}");
        }
    }

    #[test]
    fn a_label_with_a_colon_is_one_encoded_segment() {
        assert_eq!(segment_of("kind:bug").as_deref(), Some("kind%3Abug"));
        for v in ["", ".", "..", "a/b", "a%2Fb", "50%", "a\nb", "a\0b"] {
            assert_eq!(segment_of(v), None, "{v:?}");
        }
    }

    #[test]
    fn each_type_refuses_what_is_outside_it() {
        let cases: [(Type, &[&str], &[&str]); 10] = [
            (
                Type::Number,
                &["7", "1234567890"],
                &["", "12345678901", "-1", "7a"],
            ),
            (
                Type::BigId,
                &["12345678901234567890"],
                &["123456789012345678901", "x"],
            ),
            (
                Type::Sha,
                &[&"a".repeat(40)],
                &[&"A".repeat(40), &"a".repeat(39)],
            ),
            (
                Type::Ref,
                &["main", "feat/x"],
                &["a..b", "/a", "a/", "a.lock", "a b", "@", ""],
            ),
            (Type::Tag, &["v1.0.0"], &["v1/0", "v1..0"]),
            (
                Type::Label,
                &["kind:bug", "a_b-c", "a b", "kind/bug", "a.b"],
                &[&"a".repeat(51), ""],
            ),
            (
                Type::Login,
                &["octo-cat", "app[bot]", "name_company", "name_company[bot]"],
                &["-a", "a-", "a--b", "_a", "a_", "a__b", "", &"a".repeat(40)],
            ),
            (
                Type::Datetime,
                &["2026-12-07T08:00:00Z"],
                &[
                    "2026-12-07T08:00:00+00:00",
                    "2026-13-07T08:00:00Z",
                    "2026-12-07 08:00:00Z",
                ],
            ),
            (Type::Text(4), &["abcd", "é"], &["abcde", "a\nb", "a\0"]),
            (
                Type::Cursor,
                &["abc", "a1+/=_-", &"x".repeat(256)],
                &["", &"x".repeat(257), "a b", "a:b"],
            ),
        ];
        for (ty, good, bad) in cases {
            for v in good {
                assert!(typed(v, ty), "{ty:?} {v:?}");
            }
            for v in bad {
                assert!(!typed(v, ty), "{ty:?} {v:?}");
            }
        }
        assert!(!segment_type(Type::Text(10)) && !segment_type(Type::Ref));
        assert!(segment_type(Type::Label) && segment_type(Type::Tag));
    }

    #[test]
    fn the_gate_and_the_fill_take_the_same_values_by_kind() {
        // One definition, two callers: the kind word a reach row wears
        // and the type the gate names for the same kind must answer for
        // the same values, because both call the ports' checks and
        // nothing else. The pairing is the law: should either side grow
        // a rule of its own, a value here shows the two apart. The
        // reach's fill is seen calling `kind_ok` by the laws of the fill
        // in `reach::edge`.
        let cases: [(&str, Type, &[&str]); 12] = [
            (
                "number",
                Type::Number,
                &["7", "12345678901", "-1", "7a", ""],
            ),
            ("bigid", Type::BigId, &["42", "123456789012345678901", "x"]),
            (
                "sha",
                Type::Sha,
                &[
                    &"a".repeat(40),
                    &"A".repeat(40),
                    &"a".repeat(39),
                    &"a".repeat(64),
                ],
            ),
            ("ref", Type::Ref, &["main", "feat/x", "a..b", "/a", "@", ""]),
            ("tag", Type::Tag, &["v1.0.0", "v1/0", "v1..0", "v1 0"]),
            (
                "filename",
                Type::Filename,
                &[
                    "Cargo.lock",
                    "a/b",
                    "a%2Bb",
                    "a b",
                    "",
                    "..",
                    &"a".repeat(256),
                ],
            ),
            (
                "label",
                Type::Label,
                &["kind:bug", "a b", "kind/bug", "a.b", &"a".repeat(51), ""],
            ),
            (
                "login",
                Type::Login,
                &[
                    "octo-cat",
                    "app[bot]",
                    "name_company",
                    "_a",
                    "a_",
                    "a__b",
                    "-a",
                    "a--b",
                    &"a".repeat(40),
                ],
            ),
            (
                "datetime",
                Type::Datetime,
                &["2026-12-07T08:00:00Z", "yesterday", "2026-13-07T08:00:00Z"],
            ),
            ("text(4)", Type::Text(4), &["abcd", "é", "abcde", "a\nb"]),
            ("bool", Type::Bool, &["true", "false", "yes", "TRUE"]),
            (
                "cursor",
                Type::Cursor,
                &["abc", "a1+/=_-", "a b", &"x".repeat(257)],
            ),
        ];
        for (word, ty, values) in cases {
            for v in values {
                assert_eq!(
                    typed(v, ty),
                    tehas_ports::reach::kind_ok(word, v),
                    "the gate and the fill take different values for a {word} of {v:?}"
                );
            }
        }
    }

    #[test]
    fn a_template_is_filled_by_the_host_and_the_adapter() {
        let vars = vec![
            ("space".to_string(), Var::Instance("acme".to_string())),
            (
                "item".to_string(),
                Var::Intent(Type::Number, "7".to_string()),
            ),
            ("mark".to_string(), Var::Adapter(Type::Label)),
        ];
        let t = "/r/{space}/items/{item}/marks/{mark}";
        let arg = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(
            fill(t, &vars, &[arg("mark", "kind:bug")]).as_deref(),
            Ok("/r/acme/items/7/marks/kind%3Abug")
        );
        assert_eq!(
            fill(t, &vars, &[arg("mark", "x"), arg("item", "7")]).as_deref(),
            Ok("/r/acme/items/7/marks/x")
        );
        let cases = [
            (vec![arg("mark", "x"), arg("space", "acme")], Unfilled::Host),
            (vec![arg("mark", "x"), arg("item", "8")], Unfilled::Host),
            (vec![arg("mark", "kind%3Abug")], Unfilled::Value),
            (vec![], Unfilled::Value),
            (vec![arg("mark", "x"), arg("other", "y")], Unfilled::Args),
            (vec![arg("mark", "x"), arg("mark", "x")], Unfilled::Args),
        ];
        for (args, want) in cases {
            assert_eq!(fill(t, &vars, &args), Err(want), "{args:?}");
        }
        assert_eq!(fill("/a/{nope}", &vars, &[]), Err(Unfilled::Args));
    }

    #[test]
    fn an_intent_ref_goes_out_as_the_last_segments_of_a_write() {
        // The branch of the call moves its own ref: the load admits a
        // ref intent as the last segments of a write alone, and here
        // the whole stands held to the ref rules, each part encoded as
        // it stands (tehas-app/tehas-factory#5609).
        let vars = vec![
            ("repo".to_string(), Var::Instance("acme".to_string())),
            (
                "ref".to_string(),
                Var::Intent(Type::Ref, "heads/feat/x".to_string()),
            ),
        ];
        let arg = |k: &str, v: &str| (k.to_string(), v.to_string());
        let t = "/repos/{repo}/git/refs/{ref}";
        assert_eq!(
            fill(t, &vars, &[arg("ref", "heads/feat/x")]).as_deref(),
            Ok("/repos/acme/git/refs/heads/feat/x")
        );
        assert_eq!(
            fill(t, &vars, &[]).as_deref(),
            Ok("/repos/acme/git/refs/heads/feat/x")
        );
        assert_eq!(fill(t, &vars, &[arg("ref", "main")]), Err(Unfilled::Host));
        for whole in ["heads/ma..in", "/heads/x", "heads/x/", ""] {
            let bad = vec![
                ("repo".to_string(), Var::Instance("acme".to_string())),
                ("ref".to_string(), Var::Intent(Type::Ref, whole.to_string())),
            ];
            assert_eq!(fill(t, &bad, &[]), Err(Unfilled::Value), "{whole:?}");
        }
        // The middle of a template is no place for the branch: one
        // segment, and the slash falls.
        let mid = "/repos/{repo}/git/{ref}/move";
        assert_eq!(fill(mid, &vars, &[]), Err(Unfilled::Value));
        assert!(fits(t, &vars, "/repos/acme/git/refs/heads/feat/x"));
        assert!(!fits(t, &vars, "/repos/acme/git/heads/feat/x"));
    }

    fn branch_vars() -> Vec<(String, Var)> {
        vec![
            ("owner".to_string(), Var::Instance("acme".to_string())),
            ("repo".to_string(), Var::Instance("widgets".to_string())),
            (
                "ref".to_string(),
                Var::Intent(Type::Ref, "issue-5/a-b".to_string()),
            ),
        ]
    }

    #[test]
    fn the_path_with_the_branch_of_the_call_fits() {
        // Law 1: the filled path that is exactly the parts of the call's
        // own branch fits (tehas-app/tehas-factory#5609).
        let t = "/repos/{owner}/{repo}/git/refs/{ref}";
        assert!(fits(
            t,
            &branch_vars(),
            "/repos/acme/widgets/git/refs/issue-5/a-b"
        ));
    }

    #[test]
    fn no_other_word_fits_the_branch_of_the_call() {
        // Law 2: every other word is refused by itself. The wall is the
        // decoded equality alone (tehas-app/tehas-factory#5609).
        let t = "/repos/{owner}/{repo}/git/refs/{ref}";
        for other in [
            "heads/main",     // heads/main in its place
            "issue-9/z-y",    // another branch, same number of parts
            "issue-5/x",      // the same first part, another second
            "issue-5/a-b/c",  // a part too many at the end
            "issue-5",        // a part too few
            "issue%2F5/a-b",  // a part in percent signs that decodes to a slash
            "issue-5/%2Ea-b", // a part in percent signs that decodes to a dot
            "Issue-5/A-B",    // the same name in other letters, large for small
        ] {
            assert!(
                !fits(
                    t,
                    &branch_vars(),
                    &format!("/repos/acme/widgets/git/refs/{other}")
                ),
                "{other} must not fit"
            );
        }
    }

    #[test]
    fn a_mark_goes_out_encoded_inside_one_segment() {
        let vars = vec![("mark".to_string(), Var::Adapter(Type::Label))];
        let arg = |v: &str| vec![("mark".to_string(), v.to_string())];
        let t = "/r/marks/{mark}";
        assert_eq!(
            fill(t, &vars, &arg("kind/bug")).as_deref(),
            Ok("/r/marks/kind%2Fbug")
        );
        assert_eq!(
            fill(t, &vars, &arg("my mark")).as_deref(),
            Ok("/r/marks/my%20mark")
        );
        // The ruling's words name the slash and the space alone; the
        // colon keeps the percent form it has always kept on the road.
        assert_eq!(
            fill(t, &vars, &arg("a.b-c:d_e")).as_deref(),
            Ok("/r/marks/a.b-c%3Ad_e")
        );
        for bad in ["/x", "x/", "a//b", "a/./b", "a/../b", ""] {
            assert_eq!(fill(t, &vars, &arg(bad)), Err(Unfilled::Value), "{bad:?}");
        }
        assert_eq!(fill(t, &vars, &arg(&"l".repeat(51))), Err(Unfilled::Value));
        assert!(fits(t, &vars, "/r/marks/kind%2Fbug"));
        assert!(!fits(t, &vars, "/r/marks/a%2F..%2Fb"));
    }

    #[test]
    fn a_filled_path_fits_its_template_by_the_fill_rules() {
        let vars = vec![
            ("space".to_string(), Var::Instance("acme".to_string())),
            (
                "item".to_string(),
                Var::Intent(Type::Number, "7".to_string()),
            ),
            ("mark".to_string(), Var::Adapter(Type::Label)),
        ];
        let t = "/r/{space}/items/{item}/marks/{mark}";
        assert!(fits(t, &vars, "/r/acme/items/7/marks/kind%3Abug"));
        assert!(fits(t, &vars, "/r/acme/items/%37/marks/x"));
        assert!(fits(t, &vars, "/%72/acme/items/7/marks/x"));
        for p in [
            "/r/other/items/7/marks/x",
            "/r/acme/items/8/marks/x",
            "/r/acme/items/7/marks/",
            "/r/acme/items/7/marks/x/y",
            "/r/acme/things/7/marks/x",
            "/r/acme/items/7/marks/%zz",
        ] {
            assert!(!fits(t, &vars, p), "{p}");
        }
        assert!(!fits("/a/{nope}", &vars, "/a/x"));
        let keys = vec![("page".to_string(), Type::Number)];
        let q = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        assert!(query_ok(&keys, &[]));
        assert!(query_ok(&keys, &q(&[("page", "2")])));
        assert!(!query_ok(&keys, &q(&[("page", "x")])));
        assert!(!query_ok(&keys, &q(&[("sig", "abc")])));
        assert!(!query_ok(&keys, &q(&[("page", "1"), ("page", "2")])));
        // The carried hop: listed keys of their types, others standing,
        // no key twice and no control value (tehas-app/tehas-factory#5526).
        assert!(query_listed(&keys, &q(&[("page", "2"), ("sig", "abc")])));
        assert!(!query_listed(&keys, &q(&[("page", "x"), ("sig", "abc")])));
        assert!(query_once(&q(&[("sp", "1"), ("sig", "a")])));
        assert!(!query_once(&q(&[("sp", "1"), ("sp", "2")])));
        assert!(!query_once(&q(&[("sig", "a\u{1}b")])));
    }

    #[test]
    fn a_file_path_fills_and_fits_across_its_folders() {
        // The path of a file of a project lies in folders: the last
        // variable, the adapter's text, fills and fits one segment or
        // more, and every part keeps the segment rules whole.
        let vars = vec![
            ("owner".to_string(), Var::Instance("acme".to_string())),
            ("repo".to_string(), Var::Instance("kit".to_string())),
            ("path".to_string(), Var::Adapter(Type::Text(1024))),
        ];
        let t = "/r/{owner}/{repo}/contents/{path}";
        let arg = |k: &str, v: &str| (k.to_string(), v.to_string());
        assert_eq!(
            fill(t, &vars, &[arg("path", "a/b/c.txt")]).as_deref(),
            Ok("/r/acme/kit/contents/a/b/c.txt")
        );
        assert!(fits(t, &vars, "/r/acme/kit/contents/a/b/c.txt"));
        assert!(fits(t, &vars, "/r/acme/kit/contents/x"));
        for v in ["../x", "a/../b", "a//b", "/a", "a/", "a%2Fb", "."] {
            let got = fill(t, &vars, &[arg("path", v)]);
            assert_eq!(got, Err(Unfilled::Value), "{v:?}");
        }
        for p in [
            "/r/acme/kit/contents",
            "/r/acme/kit/contents/",
            "/r/acme/kit/contents/../x",
            "/r/acme/kit/contents/a/../b",
            "/r/acme/kit/contents/a//b",
            "/r/acme/kit/contents/a%2Fb",
            "/r/acme/kit/contents/.",
        ] {
            assert!(!fits(t, &vars, p), "{p}");
        }
    }

    #[test]
    fn templates_name_whole_segments() {
        assert!(template_ok("/r/{space}/items/{item}"));
        assert!(template_ok("/"));
        assert!(template_ok("/r/{space}/"));
        assert!(template_ok("/items/{item}/{what}/"));
        for t in [
            "/r/x{space}",
            "/r/{Space}",
            "/r/{}",
            "/r/{a",
            "/r/../{a}",
            "r/{a}",
        ] {
            assert!(!template_ok(t), "{t}");
        }
    }

    #[test]
    fn headers_go_by_allow_list() {
        let extras = vec!["X-Api-Version".to_string()];
        assert!(sent("Accept", "application/json", &extras));
        assert!(sent("x-api-version", "2022-11-28", &extras));
        assert!(!sent("X-Other", "1", &extras));
        assert!(!sent("Accept", "a\r\nb", &extras));
        assert!(!sent("Accept", "a\0", &extras));
        assert!(sent("Accept", "", &extras));
        assert!(sent(
            "Accept",
            "text/html,\tapplication/json; q=0.9",
            &extras
        ));
        assert!(sent("If-None-Match", "W/\"abc\"", &extras));
        assert!(sent("Accept", &"a".repeat(1024), &extras));
        assert!(!sent("Accept", &"a".repeat(1025), &extras));
        for v in [
            "a\u{1}b",
            "a\u{1f}",
            "a\u{7f}",
            "a\u{1b}[0m",
            "é",
            " a",
            "a ",
            "\ta",
            "a\t",
        ] {
            assert!(!sent("Accept", v, &extras), "{v:?}");
        }
        for name in [
            "Host",
            "Proxy-Authorization",
            "Forwarded",
            "X-Forwarded-For",
            "Connection",
            "Transfer-Encoding",
            "Content-Length",
            "Authorization",
            "Cookie",
            "Tehas-Call",
            "Idempotency-Key",
        ] {
            assert!(!extra_sent_ok(name), "{name}");
            assert!(!sent(name, "x", &[name.to_string()]), "{name}");
        }
        assert!(read("ETag", &[]) && read("link", &[]));
        assert!(!read("X-Other", &[]));
        for name in ["Set-Cookie", "WWW-Authenticate", "Location"] {
            assert!(!extra_read_ok(name));
            assert!(!read(name, &[name.to_string()]));
        }
    }

    #[test]
    fn kept_answer_headers_are_never_read() {
        for name in [
            "Set-Cookie2",
            "Proxy-Authenticate",
            "Authentication-Info",
            "Proxy-Authentication-Info",
            "Content-Location",
            "Refresh",
            "Tehas-Upstream-Error",
        ] {
            assert!(!extra_read_ok(name), "{name}");
            assert!(!read(name, &[name.to_string()]), "{name}");
        }
    }

    /// No shipped vetted entry names an answer header the host keeps.
    /// `api/plugins-default` holds the entries; `api/plugins-blessed`
    /// holds repository ids only.
    #[test]
    fn no_shipped_entry_names_a_kept_answer_header() {
        let api = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api");
        let blessed = std::fs::read_to_string(api.join("plugins-blessed")).expect("blessed list");
        assert!(blessed
            .lines()
            .all(|l| l.starts_with('#') || l.chars().all(|c| c.is_ascii_digit())));
        let text = std::fs::read_to_string(api.join("plugins-default")).expect("shipped entries");
        let all: serde_json::Value = serde_json::from_str(&text).expect("shipped entries read");
        let entries = all["entries"].as_array().expect("a list of entries");
        assert!(!entries.is_empty());
        let mut checked = 0;
        for entry in entries {
            let headers = &entry["entry"]["reach"]["headers"];
            let names = headers["read"].as_array().into_iter().flatten();
            for name in names.chain(headers.get("request_id")) {
                let name = name.as_str().expect("a header name");
                assert!(extra_read_ok(name), "a shipped entry names {name}");
                checked += 1;
            }
        }
        assert!(checked > 0, "no shipped entry names a header");
    }
}
