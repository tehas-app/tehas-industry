//! What the host lets an adapter reach (spec 10.1, 10.3 and 10.9): the
//! granted origins, the routes of one port call, and the caps. The caller
//! builds them from the manifest, the signed vetted entry and the route
//! table; each is checked when made, so the gate holds only kept rules.

use std::time::Duration;

use sha2::{Digest, Sha256};
use url::Url;

use super::rules;

/// What an origin takes as a request's body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    None,
    /// At most this many bytes.
    Bounded(u32),
}

/// One granted origin: in the manifest and in the signed entry, with the
/// same `credential` flag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub id: String,
    url: Url,
    /// Whether the host attaches the credential to its requests.
    pub credential: bool,
    pub methods: Vec<String>,
    pub body: Body,
}

impl Origin {
    /// An origin of `url`, which must be exact: `https`, a lowercase
    /// domain, no port, user, path, query or fragment.
    pub fn new(
        id: &str,
        url: &str,
        credential: bool,
        methods: &[&str],
        body: Body,
    ) -> Result<Origin, String> {
        let parsed = Url::parse(url).map_err(|_| format!("{id}: not a URL"))?;
        let exact = parsed.scheme() == "https"
            && matches!(parsed.host(), Some(url::Host::Domain(_)))
            && parsed.port().is_none()
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.path() == "/"
            && parsed.query().is_none()
            && parsed.fragment().is_none()
            && url.trim_end_matches('/') == parsed.as_str().trim_end_matches('/')
            && parsed.host_str().is_some_and(|h| {
                !h.ends_with('.')
                    && h.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.'
                    })
            });
        if !exact {
            return Err(format!("{id}: not an exact https origin"));
        }
        let methods: Vec<String> = methods.iter().map(|m| m.to_string()).collect();
        if methods.is_empty() || !methods.iter().all(|m| method_ok(m)) {
            return Err(format!("{id}: methods are capitals, at least one"));
        }
        Ok(Origin {
            id: id.to_string(),
            url: parsed,
            credential,
            methods,
            body,
        })
    }

    /// The origin's URL, with the path `/`.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Whether `url` is on this origin: the same scheme, host and port.
    pub fn holds(&self, url: &Url) -> bool {
        url.scheme() == self.url.scheme()
            && url.host_str() == self.url.host_str()
            && url.port_or_known_default() == self.url.port_or_known_default()
    }
}

fn method_ok(m: &str) -> bool {
    !m.is_empty() && m.bytes().all(|b| b.is_ascii_uppercase())
}

/// What one adapter may reach: its granted origins, and the headers its
/// vetted entry adds to the lists of 10.3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    origins: Vec<Origin>,
    sent: Vec<String>,
    read: Vec<String>,
}

impl Grant {
    /// A grant of `origins`, each id once, with the extra request headers
    /// `sent` and answer headers `read`. An extra on a refused list is a
    /// grant that is never made.
    pub fn new(origins: Vec<Origin>, sent: &[&str], read: &[&str]) -> Result<Grant, String> {
        for (i, o) in origins.iter().enumerate() {
            if origins[..i].iter().any(|p| p.id == o.id || p.url == o.url) {
                return Err(format!("{}: granted twice", o.id));
            }
        }
        if let Some(h) = sent.iter().find(|h| !rules::extra_sent_ok(h)) {
            return Err(format!("{h}: a request header no grant names"));
        }
        if let Some(h) = read.iter().find(|h| !rules::extra_read_ok(h)) {
            return Err(format!("{h}: an answer header no grant names"));
        }
        Ok(Grant {
            origins,
            sent: sent.iter().map(|h| h.to_string()).collect(),
            read: read.iter().map(|h| h.to_string()).collect(),
        })
    }

    pub fn origin(&self, id: &str) -> Option<&Origin> {
        self.origins.iter().find(|o| o.id == id)
    }

    /// The granted origin `url` is on.
    pub fn origin_of(&self, url: &Url) -> Option<&Origin> {
        self.origins.iter().find(|o| o.holds(url))
    }

    pub(crate) fn sent(&self) -> &[String] {
        &self.sent
    }

    pub(crate) fn read(&self) -> &[String] {
        &self.read
    }
}

/// A typed value of the route table (10.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    /// A decimal of at most 10 digits.
    Number,
    /// A decimal of at most 20 digits.
    BigId,
    /// 40 lowercase hex.
    Sha,
    /// A branch name under git's rules. Never a path segment.
    Ref,
    /// A tag name under git's rules, with no `/`.
    Tag,
    /// At most 50 bytes of letters, digits, `:`, `-` and `_`.
    Label,
    /// A supplier account name.
    Login,
    /// An RFC 3339 time in UTC with a `Z`, to the second.
    Datetime,
    /// At most this many bytes of UTF-8 with no control character. Never a
    /// path segment.
    Text(u32),
    /// `true` or `false`. Never a path segment.
    Bool,
}

/// Where a template variable's value comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Var {
    /// The host's instance, such as its repository: the adapter may not
    /// name it.
    Instance(String),
    /// The port call's typed intent: what the adapter gives must equal it.
    Intent(String),
    /// The adapter, a value of this type.
    Adapter(Type),
    /// The port call in flight: its argument of the variable's name, a
    /// value of this type as the host read it from the call's typed
    /// arguments, or None for a null. A persisted operation's variable
    /// alone; the adapter never gives it.
    Argument(Type, Option<String>),
    /// As `Argument`, a list of values of this type.
    Arguments(Type, Vec<String>),
}

/// A GraphQL operation's type. A subscription is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Query,
    Mutation,
}

/// A persisted GraphQL operation of the adapter's vetted
/// `dist/operations.json` (10.3): the adapter names it, the host fills
/// its variables and sends this text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) text: String,
    /// Its search variables, found once when it is made: None for a text
    /// the search rule refuses, which `new` never makes.
    pub(crate) searches: Option<Vec<String>>,
    /// The variables its text declares, each of which its route fills.
    pub(crate) variables: Vec<String>,
}

impl Operation {
    /// The operation `name` of `kind`, whose text `text` is and whose
    /// sha256 `sha256` is: a text that defines exactly that one operation,
    /// with fragments beside it alone, each of its searches taking its
    /// query from one variable, or the reason it is not one.
    ///
    /// The hash check proves only that the text and the hash agree. The
    /// caller takes `sha256` from the signed vetted entry or the host's
    /// corpus, never from the plugin's own `dist/operations.json`, whose
    /// text and hash a plugin writes together.
    pub fn new(name: &str, kind: Kind, sha256: &str, text: &str) -> Result<Operation, String> {
        let sum: String = Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if sum != sha256 {
            return Err(format!("{name}: the text is not of its sha256"));
        }
        let (k, n) = defines(text).map_err(|why| format!("{name}: {why}"))?;
        if n != name || k != kind {
            return Err(format!("{name}: the text defines another operation"));
        }
        let Some(searches) = super::searched(text) else {
            return Err(format!("{name}: a search whose query is not one variable"));
        };
        Ok(Operation {
            name: name.to_string(),
            kind,
            text: text.to_string(),
            searches: Some(searches),
            variables: declared(text),
        })
    }
}

/// The variables `text`, which [`defines`] one operation of, declares:
/// each `$` name at the top of the brackets after the operation's name,
/// strings skipped. Only those brackets open at the top of the text.
fn declared(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let at = |i: usize, s: &[u8]| b.get(i..i + s.len()) == Some(s);
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut inside = false;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' if at(i, b"\"\"\"") => {
                i += 3;
                while i < b.len() && !at(i, b"\"\"\"") {
                    i += if at(i, b"\\\"\"\"") { 4 } else { 1 };
                }
                i += 2;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'(' if depth == 0 => {
                inside = true;
                depth += 1;
            }
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => {
                depth = depth.saturating_sub(1);
                inside &= depth > 0;
            }
            b'$' if inside && depth == 1 => {
                let name: String = text[i + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                i += name.len();
                out.push(name);
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The type and name of the one operation `text` defines. Fragments may
/// stand beside it; a second operation, an operation with no name, a
/// subscription, a comment, a directive on the operation, variables
/// anywhere but once after the operation's name, a list or a word
/// outside a definition, text that does not close, or outside a string a
/// character that is neither printable ASCII nor GraphQL's whitespace is
/// the reason it defines none.
fn defines(text: &str) -> Result<(Kind, String), &'static str> {
    const OPEN: &str = "text that does not close";
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(k, c)| chars.get(i + k) == Some(&c))
    };
    // The words before each definition's selection at the top, and the
    // words after the last selection.
    let mut heads: Vec<String> = vec![String::new()];
    let mut open: Vec<char> = Vec::new();
    // Whether the head at the top took its variables: nothing but its
    // selection may follow them.
    let mut closed = false;
    // The last mark before this one outside whitespace: within the
    // variables a bracket opens a list type or a default value alone.
    let mut prev = ' ';
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            if at(i, "\"\"\"") {
                i += 3;
                while !at(i, "\"\"\"") {
                    i += if at(i, "\\\"\"\"") { 4 } else { 1 };
                    if i >= chars.len() {
                        return Err(OPEN);
                    }
                }
                i += 3;
            } else {
                i += 1;
                loop {
                    match chars.get(i) {
                        None | Some('\n' | '\r') => return Err(OPEN),
                        Some('\\') => i += 2,
                        Some('"') => break,
                        Some(_) => i += 1,
                    }
                }
                i += 1;
            }
            if open.is_empty() {
                return Err("a word outside a definition");
            }
            prev = '"';
            continue;
        }
        if !matches!(c, ' '..='~' | '\t' | '\n' | '\r') {
            return Err("a character GraphQL skips or does not take");
        }
        if open.is_empty() && closed && !c.is_whitespace() && c != '{' {
            return Err("a word between an operation's variables and its selection");
        }
        let opens = match c {
            '{' => "=",
            '[' => ":=",
            _ => "",
        };
        if open == ['('] && !opens.is_empty() && !opens.contains(prev) {
            return Err("a selection among an operation's variables");
        }
        if !c.is_whitespace() {
            prev = c;
        }
        match c {
            '#' => return Err("a comment"),
            '(' if open.is_empty() => {
                let head = heads.last().map_or("", String::as_str);
                let named = matches!(
                    head.split_whitespace().collect::<Vec<_>>().as_slice(),
                    ["query" | "mutation", n] if name_ok(n)
                );
                if !named {
                    return Err("variables that follow no operation's name");
                }
                open.push(c);
            }
            '[' if open.is_empty() => return Err("a list outside a definition"),
            '{' | '(' | '[' => {
                if open.is_empty() && c == '{' {
                    heads.push(String::new());
                    closed = false;
                }
                open.push(c);
            }
            '}' | ')' | ']' => {
                let want = match c {
                    '}' => '{',
                    ')' => '(',
                    _ => '[',
                };
                if open.pop() != Some(want) {
                    return Err("a bracket closes that never opened");
                }
                closed |= open.is_empty() && c == ')';
            }
            _ if open.is_empty() => heads.last_mut().map_or((), |h| h.push(c)),
            _ => {}
        }
        i += 1;
    }
    if !open.is_empty() {
        return Err(OPEN);
    }
    let Some((after, definitions)) = heads.split_last() else {
        return Err(OPEN);
    };
    if !after.trim().is_empty() {
        return Err("a word outside a definition");
    }
    let mut operation = None;
    for head in definitions {
        let words: Vec<&str> = head.split_whitespace().collect();
        let kind = match words.as_slice() {
            ["fragment", f, "on", t] if name_ok(f) && *f != "on" && name_ok(t) => continue,
            ["query", n] if name_ok(n) => (Kind::Query, n.to_string()),
            ["mutation", n] if name_ok(n) => (Kind::Mutation, n.to_string()),
            _ => return Err("a definition that is no named query, mutation or fragment"),
        };
        if operation.replace(kind).is_some() {
            return Err("two operations");
        }
    }
    operation.ok_or("no operation")
}

/// A GraphQL name: a letter or `_`, then those and digits.
fn name_ok(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// One route of a port call: a method and a path template on an origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub origin: String,
    pub method: String,
    /// Such as `/items/{item}/marks`.
    pub path: String,
    /// The source of each variable of `path`.
    pub vars: Vec<(String, Var)>,
    /// The query keys allowed, each with its type.
    pub query: Vec<(String, Type)>,
    /// The most bytes of its body; None takes no body.
    pub body: Option<u32>,
    /// Whether it changes what the supplier holds.
    pub write: bool,
    /// Whether sending it twice does what sending it once does.
    pub idempotent: bool,
    /// For a graphql route, the one operation it sends: a mutation on a
    /// write route alone, a query on a read route alone. Its path has no
    /// variable, and its `vars` fill every variable of the operation:
    /// the repository's from the instance, the others from the instance
    /// or the port call's arguments.
    pub persisted: Option<Operation>,
}

/// Whose credential a port call's requests carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Credential {
    /// The factory's, minted by core for the call.
    Factory,
    /// The person's the call serves, handed in with it.
    Person,
    /// None.
    None,
}

/// One port call, as the route table maps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The port method, such as `code-host-writes.mark_change`.
    pub method: String,
    pub credential: Credential,
    pub routes: Vec<Route>,
    /// The most writes it may make, a conditional one too.
    pub writes: u32,
}

impl Call {
    /// Whether every route keeps its rules against `grant`: a granted
    /// origin, one of its methods, a template of whole-segment variables
    /// each with a source, a segment type, no body on a read method, no
    /// write in a call of no writes, and no two routes of one origin and
    /// method of another class (write or idempotent) that can name one
    /// path, a trailing slash read as absent and a literal in any case, so
    /// a request is charged the same whichever route names it.
    ///
    /// A route of a persisted operation has no path variable and no query
    /// key, takes a body whose cap holds its operation's text, fills every variable
    /// the text declares and no other, each once, from the instance or
    /// the port call's arguments, a repository's locator from the
    /// instance alone, and sends a mutation on a write route or a query
    /// on a read route; no two routes send one operation, and no route of
    /// no operation names its path. A mutation and a query on one path
    /// are two classes, so one call never mixes them. Only a persisted
    /// operation's variable is filled from the port call's arguments.
    ///
    /// A route of no operation never names the GraphQL endpoint: its last
    /// segment, decoded, is no `graphql` in any case, and no route there
    /// takes a query key, whose text no check reads. A route whose path
    /// has a `search` segment takes each query key once, and no key of
    /// free text but `q`, which the gate holds to the search rule.
    pub fn check(&self, grant: &Grant) -> Result<(), String> {
        for (i, r) in self.routes.iter().enumerate() {
            let at = format!("{} {} {}", self.method, r.method, r.path);
            let Some(o) = grant.origin(&r.origin) else {
                return Err(format!("{at}: the origin is not granted"));
            };
            if !o.methods.contains(&r.method) {
                return Err(format!("{at}: not a method of the origin"));
            }
            if !rules::template_ok(&r.path) {
                return Err(format!("{at}: not a path template"));
            }
            let names: Vec<&str> = r.path.split('/').filter_map(rules::variable).collect();
            if r.persisted.is_none() && super::documents(&r.path) {
                return Err(format!(
                    "{at}: only a persisted operation's route names the GraphQL endpoint"
                ));
            }
            if super::documents(&r.path) && !r.query.is_empty() {
                return Err(format!(
                    "{at}: a route at the GraphQL endpoint takes no query key"
                ));
            }
            if super::searching(&r.path) {
                let held = r.query.iter().enumerate().all(|(n, (k, ty))| {
                    super::search_key(k, *ty) && !r.query[..n].iter().any(|(j, _)| j == k)
                });
                if !held {
                    return Err(format!("{at}: a query key the search rule cannot hold"));
                }
            }
            if let Some(op) = &r.persisted {
                let cap = match o.body {
                    Body::None => 0,
                    Body::Bounded(n) => r.body.map_or(0, |b| b.min(n)),
                };
                persisted_ok(r, op, &self.routes[..i], cap)
                    .map_err(|why| format!("{at}: {why}"))?;
            } else if r
                .vars
                .iter()
                .any(|(_, v)| matches!(v, Var::Argument(..) | Var::Arguments(..)))
            {
                return Err(format!(
                    "{at}: only a persisted operation's variable is the port call's argument"
                ));
            }
            for n in &names {
                match r.vars.iter().find(|(k, _)| k == n).map(|(_, v)| v) {
                    None => return Err(format!("{at}: {n} has no source")),
                    Some(Var::Adapter(ty)) if !rules::segment_type(*ty) => {
                        return Err(format!("{at}: {n} is not a segment's type"))
                    }
                    Some(_) => {}
                }
            }
            let unused = r.vars.iter().any(|(k, _)| !names.contains(&k.as_str()));
            if unused && r.persisted.is_none() {
                return Err(format!("{at}: a source of no variable"));
            }
            if r.body.is_some() && matches!(r.method.as_str(), "GET" | "HEAD") {
                return Err(format!("{at}: a read method takes no body"));
            }
            if r.body.is_some() && o.body == Body::None {
                return Err(format!("{at}: the origin takes no body"));
            }
            if r.write && self.writes == 0 {
                return Err(format!("{at}: a write in a call of no writes"));
            }
            let other = self.routes[..i].iter().find(|p| {
                p.origin == r.origin
                    && p.method == r.method
                    && (p.write, p.idempotent) != (r.write, r.idempotent)
                    && rules::overlap(&p.path, &r.path)
            });
            if let Some(p) = other {
                return Err(format!(
                    "{at}: names a path of {}, of another class",
                    p.path
                ));
            }
            let plain = self.routes[..i].iter().any(|p| {
                p.origin == r.origin
                    && p.method == r.method
                    && p.persisted.is_some() != r.persisted.is_some()
                    && rules::overlap(&p.path, &r.path)
            });
            if plain {
                return Err(format!(
                    "{at}: a route of a persisted operation and a route of none name one path"
                ));
            }
        }
        Ok(())
    }
}

/// Why graphql route `r` of `op` breaks the rules of one, `before` the
/// routes of its call before it and `cap` the most bytes its body may
/// hold: a path with a variable or a query key; a variable of the text with no source,
/// a source of no variable of it, one filled twice, by the adapter or a
/// write's intent, or a repository's locator from the port call; no body,
/// or a cap below the text; a mutation on a read route or a query on a
/// write one; or an operation a route before it sends.
fn persisted_ok(r: &Route, op: &Operation, before: &[Route], cap: u32) -> Result<(), &'static str> {
    if r.path.split('/').any(|s| rules::variable(s).is_some()) {
        return Err("a route of a persisted operation has no path variable");
    }
    for (n, (k, v)) in r.vars.iter().enumerate() {
        let host = match v {
            Var::Instance(_) => true,
            Var::Argument(..) | Var::Arguments(..) => !super::locator(k),
            Var::Intent(_) | Var::Adapter(_) => false,
        };
        if !host || r.vars[..n].iter().any(|(j, _)| j == k) {
            return Err("the host fills each variable once, a repository's from the instance");
        }
        if !op.variables.contains(k) {
            return Err("a source of no variable of the operation");
        }
    }
    if op
        .variables
        .iter()
        .any(|v| !r.vars.iter().any(|(k, _)| k == v))
    {
        return Err("a variable of the operation with no source");
    }
    if !r.query.is_empty() {
        return Err("a route of a persisted operation takes no query key");
    }
    if r.body.is_none() {
        return Err("a route of a persisted operation takes a body");
    }
    let text = serde_json::json!({"query": op.text, "operationName": op.name, "variables": {}});
    if serde_json::to_vec(&text).map_or(true, |t| t.len() > cap as usize) {
        return Err("a route's cap is below its operation's own text");
    }
    if r.write != (op.kind == Kind::Mutation) {
        return Err("a mutation goes on a write route, a query on a read route");
    }
    if before
        .iter()
        .any(|p| p.persisted.as_ref().is_some_and(|o| o.name == op.name))
    {
        return Err("an operation sent by two routes");
    }
    Ok(())
}

/// The caps of 10.9, which tehas core and the plugins lead tune.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// One request, redirects in.
    pub request: Duration,
    /// Kept from the port call's deadline at each hop.
    pub margin: Duration,
    /// One answer's body.
    pub answer: u32,
    /// One request's body.
    pub body: u32,
    /// Requests of one port call: the paging limit.
    pub call: u32,
    /// Requests of one pass: the request budget.
    pub pass: u32,
    /// Redirects one request may follow.
    pub redirects: u32,
    /// Requests of one pass answered without being sent, refused or held
    /// before their first byte. Past it each is answered `cut`, and only
    /// the first of those is recorded.
    pub unsent: u32,
    /// A token with less than this left is renewed before it is sent.
    pub renew: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            request: Duration::from_secs(20),
            margin: Duration::from_secs(1),
            answer: 16 << 20,
            body: 8 << 20,
            call: 100,
            pass: 1000,
            redirects: 2,
            unsent: 100,
            renew: crate::lend::RENEW,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_origin_is_exact() {
        assert!(Origin::new("api", "https://api.example.com", true, &["GET"], Body::None).is_ok());
        for url in [
            "http://api.example.com",
            "https://api.example.com:8443",
            "https://u:p@api.example.com",
            "https://api.example.com/v3",
            "https://api.example.com?a",
            "https://192.0.2.1",
            "https://[2001:db8::1]",
            "https://api.example.com.",
            "https://API.example.com",
            "https://*.example.com",
            "api.example.com",
        ] {
            assert!(
                Origin::new("api", url, true, &["GET"], Body::None).is_err(),
                "{url}"
            );
        }
        assert!(Origin::new("api", "https://a.example", true, &[], Body::None).is_err());
        assert!(Origin::new("api", "https://a.example", true, &["get"], Body::None).is_err());
    }

    #[test]
    fn a_grant_names_no_refused_header_and_each_origin_once() {
        let o = || Origin::new("api", "https://a.example", false, &["GET"], Body::None).unwrap();
        assert!(Grant::new(vec![o()], &["X-Api-Version"], &["X-Request-Id"]).is_ok());
        assert!(Grant::new(vec![o(), o()], &[], &[]).is_err());
        assert!(Grant::new(vec![o()], &["Authorization"], &[]).is_err());
        assert!(Grant::new(vec![o()], &["X-Forwarded-Host"], &[]).is_err());
        assert!(Grant::new(vec![o()], &[], &["Set-Cookie"]).is_err());
    }

    #[test]
    fn a_call_keeps_the_route_rules() {
        let grant = Grant::new(
            vec![Origin::new(
                "api",
                "https://a.example",
                true,
                &["GET", "POST"],
                Body::Bounded(1024),
            )
            .unwrap()],
            &[],
            &[],
        )
        .unwrap();
        let route = Route {
            origin: "api".to_string(),
            method: "POST".to_string(),
            path: "/items/{item}/marks".to_string(),
            vars: vec![("item".to_string(), Var::Adapter(Type::Number))],
            query: vec![],
            body: Some(512),
            write: true,
            idempotent: true,
            persisted: None,
        };
        let call = |r: Route, writes| Call {
            method: "m".to_string(),
            credential: Credential::Factory,
            routes: vec![r],
            writes,
        };
        assert!(call(route.clone(), 1).check(&grant).is_ok());
        assert!(call(route.clone(), 0).check(&grant).is_err());
        let bad = [
            Route {
                origin: "other".to_string(),
                ..route.clone()
            },
            Route {
                method: "PUT".to_string(),
                ..route.clone()
            },
            Route {
                path: "/items/{nope}/marks".to_string(),
                ..route.clone()
            },
            Route {
                path: "/items//marks".to_string(),
                ..route.clone()
            },
            Route {
                vars: vec![("item".to_string(), Var::Adapter(Type::Text(10)))],
                ..route.clone()
            },
            Route {
                vars: vec![("item".to_string(), Var::Adapter(Type::Ref))],
                ..route.clone()
            },
            Route {
                vars: vec![
                    ("item".to_string(), Var::Adapter(Type::Number)),
                    ("extra".to_string(), Var::Adapter(Type::Number)),
                ],
                ..route.clone()
            },
            Route {
                method: "GET".to_string(),
                ..route.clone()
            },
        ];
        for r in bad {
            assert!(call(r.clone(), 1).check(&grant).is_err(), "{r:?}");
        }
    }
}
