//! A person at the pages of a hop's made-up host: the browser that signs in,
//! reads and presses, what an answer is and says, how it may differ from the
//! one before, and what the answers hold that the state keeps.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::fake_github::LOGIN;
use super::host::{WITHIN, json_of};
use super::units::is_for_the_annexes;

/// The sites of the fixtures' `[workshop] url`.
pub(super) const LANDING: &str = "industry.example.org";
pub(super) const CHAT: &str = "chat.example.org";

/// How the queue says that a ticket can start, and that it waits for a person's
/// approval, as one does that is held.
pub(super) const CAN_START: &str = "CanStart";
pub(super) const NEEDS_APPROVAL: &str = "NeedsApproval";

/// A name no factory has.
pub(super) const NONE: &str = "acme-none";

/// The addresses of the chat of a factory, `{f}` in them. None answers somebody who is not
/// signed in, whatever the factory's repository is.
pub(super) const CHATS: [(&str, &str); 6] = [
    (LANDING, "/chat/{f}"),
    (CHAT, "/chat/{f}"),
    (CHAT, "/api/{f}/lines?after=0"),
    (CHAT, "/api/{f}/events?viewer=w1"),
    (CHAT, "/api/{f}/queue"),
    (CHAT, "/api/{f}/waits"),
];

/// An address whose answer changed: what it is on the release and now.
pub(super) struct Changed {
    pub(super) at: &'static str,
    pub(super) before: Look,
    pub(super) now: Look,
    /// The rule of this tree that the change stands on.
    pub(super) rule: &'static str,
}

/// A [`Shape`] that is written down.
pub(super) struct Look {
    pub(super) status: u16,
    pub(super) kind: &'static str,
    pub(super) to: &'static str,
    pub(super) tells: bool,
    pub(super) cookies: &'static [&'static str],
}

/// A page of the factory.
pub(super) const OPEN: Look = Look {
    status: 200,
    kind: "text/html; charset=utf-8",
    to: "",
    tells: true,
    cookies: &[],
};

/// The page that asks for a sign-in, the same for a factory that is not there.
pub(super) const SHUT: Look = Look {
    tells: false,
    ..OPEN
};

impl Look {
    pub(super) fn is_of(&self, shape: &Shape) -> bool {
        *shape
            == Shape {
                status: self.status,
                kind: self.kind.to_owned(),
                to: self.to.to_owned(),
                tells: self.tells,
                cookies: self.cookies.iter().map(|c| (*c).to_owned()).collect(),
            }
    }
}

/// The files the pages name.
pub(super) type Files = BTreeMap<String, File>;

/// A file a page names, as it is served.
pub(super) struct File {
    pub(super) status: u16,
    pub(super) body: Bytes,
    /// Whether a browser asks each time before it uses the copy it has.
    pub(super) asks_first: bool,
}

/// What the queue answer says that the state keeps: the order a person
/// made, not when GitHub was last read. The rest of the answer is the
/// reading of the moment, and is not asked of.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct Queue {
    #[serde(default)]
    pub(super) order: Value,
    #[serde(default)]
    pub(super) next: Value,
    #[serde(default)]
    pub(super) view: Value,
}

impl Queue {
    /// Whether the ticket `issue`, the only one there is, is pinned and stands at
    /// `state` in it, and is next where it can start. A press is answered before the
    /// ticket is read again, so until then the queue has what stood before.
    pub(super) fn has(&self, issue: u64, state: &str) -> bool {
        let next = match state {
            CAN_START => json!([issue]),
            _ => json!([]),
        };
        self.order["priority"][0]["issue"] == issue
            && self.view["loose"][issue.to_string()]["state"] == state
            && self.next == next
    }
}

/// The lines the chat keeps, whether the answer brings an array or one
/// line on its own.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lines {
    pub(super) rows: Vec<Value>,
}

impl Lines {
    /// Whether these begin with `earlier`, row for row.
    pub(super) fn begins_with(&self, earlier: &Lines) -> bool {
        self.rows.starts_with(&earlier.rows)
    }
}

impl<'de> Deserialize<'de> for Lines {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let whole = Value::deserialize(deserializer)?;
        Ok(Lines {
            rows: match whole {
                Value::Array(rows) => rows,
                other => vec![other],
            },
        })
    }
}

/// What the factories answer said, whole: the same answer must come after.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(transparent)]
pub(super) struct Factories {
    pub(super) given: Value,
}

/// What of an answer must be the same after the hop: not the body, whose
/// pages may change with a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) status: u16,
    pub(super) kind: String,
    /// Where it sends the browser, without the query, which holds a nonce.
    pub(super) to: String,
    /// Whether it tells of the factory asked for: not so where a factory that is not there
    /// gets the same answer.
    pub(super) tells: bool,
    pub(super) cookies: BTreeSet<String>,
}

#[derive(Debug)]
pub(super) struct Answer {
    pub(super) shape: Shape,
    pub(super) query: String,
    pub(super) set: Vec<(String, String)>,
    /// Every header, by name.
    pub(super) headers: Vec<(String, String)>,
    pub(super) asks_first: bool,
    pub(super) body: Bytes,
}

/// A person's browser, one window: its cookies, for every site of the host.
pub(super) struct Browser {
    port: u16,
    /// Where the Interface's program has the people's address: the annexes' port,
    /// which is asked from its own address, the bridge's, as Caddy does. A press then says
    /// what the program wants of every page: whom the page was drawn for, and
    /// that it sends JSON.
    door: Option<SocketAddr>,
    pub(super) jar: BTreeMap<String, String>,
    /// Words that are said to people who are signed in alone: an answer to
    /// somebody who is not, with one of them in its body or in a header, as it
    /// is or [`decoded`], is a fault. Empty where that is not asked.
    pub(super) kept_back: &'static [&'static str],
}

impl Browser {
    pub(super) fn new(port: u16) -> Browser {
        Browser {
            port,
            door: None,
            jar: BTreeMap::new(),
            kept_back: &[],
        }
    }

    /// What is for the annexes' port is asked at `door` from now on, and all
    /// else of the Interface's program.
    pub(super) fn asks_the_program(&mut self, door: SocketAddr) {
        self.door = Some(door);
    }

    async fn ask(
        &self,
        method: &str,
        host: &str,
        path: &str,
        signed: bool,
        body: String,
    ) -> Result<Answer, String> {
        let mut headers = vec![(header::HeaderName::from_static("x-viewer"), "w1".to_owned())];
        if signed {
            let jar: Vec<String> = self.jar.iter().map(|(k, v)| format!("{k}={v}")).collect();
            headers.push((header::COOKIE, jar.join("; ")));
        }
        if method == "POST" {
            headers.push((header::ORIGIN, format!("https://{host}")));
            if self.door.is_some() {
                let names = header::HeaderName::from_static(settings::view::annex::LOGIN_HEADER);
                headers.push((names, LOGIN.to_owned()));
                headers.push((header::CONTENT_TYPE, "application/json".to_owned()));
            }
        }
        let answer = self.ask_with(method, host, path, headers, body).await?;
        if !signed && let Some((word, place)) = said_in(&answer, self.kept_back) {
            return Err(format!(
                "{method} {host}{path} says {word:?} in {place} to somebody who is not signed in, which was \
                 said to a person who is"
            ));
        }
        Ok(answer)
    }

    /// The answer to a request with these `headers` and no others but the host.
    pub(super) async fn ask_with(
        &self,
        method: &str,
        host: &str,
        path: &str,
        headers: Vec<(header::HeaderName, String)>,
        body: String,
    ) -> Result<Answer, String> {
        let said = |e: String| format!("{method} {host}{path}: {e}");
        let at = match self.door {
            Some(door) if is_for_the_annexes(path) => door,
            _ => SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
        };
        let asked = async {
            let connects = async {
                let socket = tokio::net::TcpSocket::new_v4()?;
                socket.bind(SocketAddr::new(at.ip(), 0))?;
                socket.connect(at).await
            };
            let stream = connects.await.map_err(|e| e.to_string())?;
            let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
                .await
                .map_err(|e| e.to_string())?;
            tokio::spawn(conn);
            let mut req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, host);
            for (name, value) in headers {
                req = req.header(name, value);
            }
            let req = req
                .body(Full::new(Bytes::from(body)))
                .map_err(|e| e.to_string())?;
            let resp = tx.send_request(req).await.map_err(|e| e.to_string())?;
            let of = |name: header::HeaderName| {
                let v = resp.headers().get(name).and_then(|v| v.to_str().ok());
                v.unwrap_or("").to_owned()
            };
            let (kind, location) = (of(header::CONTENT_TYPE), of(header::LOCATION));
            let (to, query) = location.split_once('?').unwrap_or((&location, ""));
            let set: Vec<(String, String)> = resp
                .headers()
                .get_all(header::SET_COOKIE)
                .iter()
                .filter_map(|c| c.to_str().ok()?.split(';').next()?.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect();
            let headers = resp.headers().iter();
            let headers = headers
                .map(|(k, v)| {
                    let v = String::from_utf8_lossy(v.as_bytes());
                    (k.to_string(), v.into_owned())
                })
                .collect();
            let shape = Shape {
                status: resp.status().as_u16(),
                kind: kind.clone(),
                to: to.to_owned(),
                tells: true,
                cookies: set.iter().map(|(k, _)| k.clone()).collect(),
            };
            let asks_first = of(header::CACHE_CONTROL).contains("no-cache");
            // A stream has no end to read to.
            let body = if kind.starts_with("text/event-stream") {
                Bytes::new()
            } else {
                let body = resp.into_body().collect().await;
                body.map_err(|e| e.to_string())?.to_bytes()
            };
            Ok(Answer {
                shape,
                query: query.to_owned(),
                set,
                headers,
                asks_first,
                body,
            })
        };
        tokio::time::timeout(WITHIN, asked)
            .await
            .unwrap_or_else(|_| Err("no answer in time".to_owned()))
            .map_err(said)
    }

    pub(super) async fn get(&self, host: &str, path: &str, signed: bool) -> Result<Answer, String> {
        self.ask("GET", host, path, signed, String::new()).await
    }

    /// Signs in on the chat's site through the made-up GitHub, as a person
    /// does, and keeps the cookies.
    pub(super) async fn sign_in(&mut self) -> Result<(), String> {
        let start = self.get(CHAT, "/auth/signin?back=%2F", false).await?;
        let state = start
            .query
            .split('&')
            .find_map(|kv| kv.strip_prefix("state="))
            .ok_or_else(|| format!("the sign-in sends nobody to GitHub: {:?}", start.shape))?
            .to_owned();
        self.keep(start.set);
        let back = format!("/auth/callback?code=good&state={state}");
        let back = self.get(CHAT, &back, true).await?;
        let shape = back.shape;
        self.keep(back.set);
        let who = self.get(CHAT, "/api/factories", true).await?;
        if who.shape.status == 200 {
            Ok(())
        } else {
            Err(format!(
                "the sign-in did not go through: {shape:?}, then {:?}",
                who.shape
            ))
        }
    }

    pub(super) fn keep(&mut self, set: Vec<(String, String)>) {
        self.jar.extend(set);
    }

    /// The JSON at `path` of the chat's site, read as `T`.
    pub(super) async fn json<T>(&self, path: &str) -> Result<T, String>
    where
        T: DeserializeOwned,
    {
        let a = self.get(CHAT, path, true).await?;
        if a.shape.status != 200 {
            return Err(format!("{CHAT}{path}: {:?}", a.shape));
        }
        json_of(&String::from_utf8_lossy(&a.body))
    }

    pub(super) async fn press(&self, path: &str, what: &impl Serialize) -> Result<(), String> {
        let body = serde_json::to_string(what).map_err(|e| format!("POST {CHAT}{path}: {e}"))?;
        let a = self.ask("POST", CHAT, path, true, body).await?;
        if a.shape.status == 200 {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&a.body);
        Err(format!("POST {CHAT}{path}: {:?}: {said}", a.shape))
    }

    /// Asks `path` until its JSON, read as `T`, is `good`, and gives that, or says
    /// what it was last.
    pub(super) async fn until<T>(
        &self,
        what: &str,
        path: &str,
        good: impl Fn(&T) -> bool,
    ) -> Result<T, String>
    where
        T: DeserializeOwned + std::fmt::Debug,
    {
        let end = Instant::now() + WITHIN;
        loop {
            let v: T = self.json(path).await?;
            if good(&v) {
                return Ok(v);
            }
            if Instant::now() > end {
                return Err(format!("{what} did not come: {v:?}"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Every file that `pages` name, each page being one of `factory`.
    pub(super) async fn page_files(
        &self,
        factory: &str,
        pages: &[(&str, &str)],
    ) -> Result<Files, String> {
        let mut files = Files::new();
        for &(host, path) in pages {
            let page = self.get(host, path, true).await?;
            let shown = String::from_utf8_lossy(&page.body);
            let html = page.shape.kind.starts_with("text/html");
            if page.shape.status != 200 || !html || !shown.contains(factory) {
                return Err(format!(
                    "{host}{path} is not a page of {factory}: {:?}",
                    page.shape
                ));
            }
            let named = named_files(&shown);
            if named.is_empty() {
                return Err(format!("{host}{path} names no script and no style"));
            }
            for name in named {
                match files.entry(name) {
                    std::collections::btree_map::Entry::Vacant(e) => {
                        let file = self.get(host, e.key(), false).await?;
                        e.insert(File {
                            status: file.shape.status,
                            asks_first: file.asks_first,
                            body: file.body,
                        });
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {}
                }
            }
        }
        Ok(files)
    }

    /// No address of the chat of `factory` ([`CHATS`]) answers somebody who is not signed in:
    /// each refuses with 401, sends them to the sign-in, or draws a page that
    /// asks for it. Such a page must be the one a factory that is not there
    /// gets, so it tells nothing of this one.
    pub(super) async fn the_chat_is_shut(&self, factory: &str) -> Result<(), String> {
        for (host, path) in CHATS {
            let none = path.replace("{f}", NONE);
            let path = path.replace("{f}", factory);
            let out = self.get(host, &path, false).await?;
            let none = self.get(host, &none, false).await?;
            if !is_shut(&out, &none, factory) {
                return Err(format!(
                    "the chat answers somebody who is not signed in: {host}{path}: {:?}",
                    out.shape
                ));
            }
        }
        Ok(())
    }

    /// Every answer to `asked`, signed in and signed out, where an address
    /// with `factory` in its path is one of that factory.
    pub(super) async fn answers(
        &self,
        factory: &str,
        asked: &[(&str, impl AsRef<str>)],
    ) -> Result<Vec<(String, Answer)>, String> {
        let mut all = Vec::new();
        for (host, path) in asked {
            let path = path.as_ref();
            for (signed, how) in [(true, "signed in"), (false, "signed out")] {
                let mut a = self.get(host, path, signed).await?;
                if path.contains(factory) {
                    let none = self.get(host, &path.replace(factory, NONE), signed).await?;
                    a.shape.tells = !tells_nothing(&a, &none, factory);
                }
                all.push((format!("{host}{path} {how}"), a));
            }
        }
        Ok(all)
    }
}

/// The text of each line the chat holds.
pub(super) fn texts(lines: &Lines) -> Vec<String> {
    lines
        .rows
        .iter()
        .filter_map(|l| l["line"]["text"].as_str().map(str::to_owned))
        .collect()
}

/// The first of `words` that stands in `a`, in its body or in
/// any header, and where.
pub(super) fn said_in(
    a: &Answer,
    words: &'static [&'static str],
) -> Option<(&'static str, String)> {
    let body = String::from_utf8_lossy(&a.body);
    let headers = a.headers.iter();
    let headers = headers.map(|(k, v)| (format!("the header {k}"), v.as_str()));
    [("the body".to_owned(), body.as_ref())]
        .into_iter()
        .chain(headers)
        .find_map(|(place, text)| {
            let texts = [text.to_owned(), decoded(text)];
            let has = |w: &&str| texts.iter().any(|t| t.contains(*w));
            words.iter().copied().find(has).map(|w| (w, place))
        })
}

/// `text` with every `%20`, `+`, `\u0020`, `&#32;` and `&#x20;` read as the
/// character it stands for, one of them inside another too.
pub(super) fn decoded(text: &str) -> String {
    let mut text = text.to_owned();
    // Each pass takes one layer off.
    for _ in 0..4 {
        let next = one_layer(&text);
        if next == text {
            break;
        }
        text = next;
    }
    text.replace('+', " ")
}

/// [`decoded`], one layer of it.
pub(super) fn one_layer(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((byte, after)) = numbered(rest, "%", 16, 2, 2) {
            // Bytes, since a character can be several of them.
            out.extend(u8::try_from(byte));
            rest = after;
            continue;
        }
        let one = numbered(rest, "\\u", 16, 4, 4)
            .or_else(|| numbered(rest, "&#x", 16, 1, 6))
            .or_else(|| numbered(rest, "&#X", 16, 1, 6))
            .or_else(|| numbered(rest, "&#", 10, 1, 7))
            .and_then(|(n, after)| Some((char::from_u32(n)?, after)));
        let (c, after) = match one {
            Some((c, after)) if rest.starts_with('&') => {
                (c, after.strip_prefix(';').unwrap_or(after))
            }
            Some(one) => one,
            None => (c, &rest[c.len_utf8()..]),
        };
        out.extend(c.encode_utf8(&mut [0; 4]).bytes());
        rest = after;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The number that `text` begins with after `mark`, of `least` to `most`
/// digits to the base `radix`, and what follows it.
pub(super) fn numbered<'a>(
    text: &'a str,
    mark: &str,
    radix: u32,
    least: usize,
    most: usize,
) -> Option<(u32, &'a str)> {
    let rest = text.strip_prefix(mark)?;
    let digits = rest.chars().take(most).take_while(|c| c.is_digit(radix));
    let (digits, after) = rest.split_at(digits.count());
    if digits.len() < least {
        return None;
    }
    Some((u32::from_str_radix(digits, radix).ok()?, after))
}

/// Whether `out`, an answer for `factory`, is the one that [`NONE`] gets at
/// the same address: `none`.
pub(super) fn tells_nothing(out: &Answer, none: &Answer, factory: &str) -> bool {
    let page = |a: &Answer, f: &str| String::from_utf8_lossy(&a.body).replace(f, "");
    out.shape.status == none.shape.status
        && out.shape.to == none.shape.to
        && page(out, factory) == page(none, NONE)
}

/// Whether `out` keeps somebody who is not signed in out of the chat of
/// `factory`, where `none` is what [`NONE`] gets at the same address.
pub(super) fn is_shut(out: &Answer, none: &Answer, factory: &str) -> bool {
    let to_sign_in = match out.shape.status {
        401 => true,
        // The chat's site asks the landing page's who signed in there.
        303 => ["/auth/signin", "/auth/pass"]
            .iter()
            .any(|way| out.shape.to.ends_with(way)),
        200 => String::from_utf8_lossy(&out.body).contains("/auth/signin"),
        _ => false,
    };
    to_sign_in && tells_nothing(out, none, factory)
}

/// Each address whose answer is not the one that is known: the one on the
/// release `was`, as `alike` has it of this tree, or for one of `changed` what
/// its row has. A change that is known and did not come is named too.
pub(super) fn differing(
    before: &[(String, Answer)],
    now: &[(String, Answer)],
    changed: &[Changed],
    was: &str,
    alike: impl Fn(&Shape) -> Shape,
) -> Vec<String> {
    let known = |at: &str| changed.iter().find(|c| c.at == at);
    before
        .iter()
        .zip(now)
        .map(|((at, b), (_, n))| (at, &b.shape, &n.shape))
        .filter(|(at, b, n)| match known(at) {
            Some(c) => !c.before.is_of(b) || !c.now.is_of(n),
            None => **n != alike(b),
        })
        .map(|(at, b, n)| format!("{at}: {n:?}, on {was} {b:?}"))
        .collect()
}

/// Each script and style `page` names, in its links and its import map.
pub(super) fn named_files(page: &str) -> BTreeSet<String> {
    page.split('"')
        .filter(|w| w.starts_with('/') && !w.starts_with("//"))
        .filter(|w| w.ends_with(".js") || w.ends_with(".css"))
        .map(str::to_owned)
        .collect()
}

/// Why a file a page names is not served as the Interface has it, by the
/// Interface's own lookup in the pinned crate.
pub(super) fn file_fault(name: &str, status: u16, body: &[u8]) -> Option<String> {
    let want = workshop::pages::asset(name).or_else(|| workshop::pages::ticket_asset(name));
    match want {
        _ if status != 200 => Some(format!("which answers {status}")),
        None => Some("which is no file of the Interface".to_owned()),
        Some((_, want)) if want != body => Some("which is not the Interface's file".to_owned()),
        Some(_) => None,
    }
}

#[cfg(test)]
pub(super) fn answer(status: u16, to: &str, body: &str) -> Answer {
    Answer {
        shape: Shape {
            status,
            kind: "text/html".into(),
            to: to.into(),
            tells: true,
            cookies: BTreeSet::new(),
        },
        query: String::new(),
        set: Vec::new(),
        headers: Vec::new(),
        asks_first: false,
        body: Bytes::from(body.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A queue that was read before the press, or halfway, is not yet what the press
    /// made of it.
    #[test]
    fn a_queue_has_a_ticket_only_as_it_stands() {
        let queue = |state: &str, next: Value| Queue {
            order: json!({"priority": [{"issue": 9}]}),
            view: json!({"loose": {"9": {"state": state}}}),
            next,
        };
        let free = queue(CAN_START, json!([9]));
        assert!(free.has(9, CAN_START) && !free.has(9, NEEDS_APPROVAL) && !free.has(4, CAN_START));
        let held = queue(NEEDS_APPROVAL, json!([]));
        assert!(held.has(9, NEEDS_APPROVAL) && !held.has(9, CAN_START));
        assert!(!queue(CAN_START, json!([])).has(9, CAN_START));
        let unpinned = Queue {
            order: json!({"priority": []}),
            ..free
        };
        assert!(!unpinned.has(9, CAN_START));
    }

    #[test]
    fn a_page_s_files_are_read_from_its_links_and_its_import_map() {
        let page = r#"<link rel="stylesheet" href="/pages.f1aa6cca.css">
            <script type="importmap">{"imports":{"/kit.js":"/kit.444b2e6b.js"}}</script>
            <a href="/factory/acme-web">x</a><script src="//elsewhere/x.js"></script>"#;
        assert_eq!(
            named_files(page).into_iter().collect::<Vec<_>>(),
            ["/kit.444b2e6b.js", "/kit.js", "/pages.f1aa6cca.css"]
        );
    }

    /// A file that is missing, changed, or not the Interface's is a fault.
    #[test]
    fn a_file_that_is_not_the_interface_s_is_a_fault() {
        for name in [workshop::KIT_JS, workshop::PAGES_CSS, "/kit.js"] {
            let (_, bytes) = workshop::pages::asset(name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(file_fault(name, 200, bytes), None, "{name}");
            assert!(file_fault(name, 404, bytes).is_some());
            assert!(file_fault(name, 200, b"changed").is_some());
        }
        assert!(file_fault("/gone.00000000.js", 200, b"x").is_some());
    }

    /// The chat is shut by a refusal, by the way to the sign-in or by a page
    /// that asks for it and tells nothing of the factory, and by no other
    /// answer.
    #[test]
    fn a_chat_that_answers_or_tells_of_its_factory_is_not_shut() {
        let signin = r#"acme-web <a href="/auth/signin">"#;
        let other = r#"acme-none <a href="/auth/signin">"#;
        assert!(is_shut(
            &answer(401, "", "{}"),
            &answer(401, "", "{}"),
            "acme-web"
        ));
        assert!(is_shut(
            &answer(303, "/auth/signin", ""),
            &answer(303, "/auth/signin", ""),
            "acme-web"
        ));
        assert!(is_shut(
            &answer(200, "", signin),
            &answer(200, "", other),
            "acme-web"
        ));
        // Open, also with a way to sign in beside it.
        assert!(!is_shut(
            &answer(200, "", "[]"),
            &answer(200, "", "[]"),
            "acme-web"
        ));
        assert!(!is_shut(
            &answer(200, "", &format!("{signin} hello")),
            &answer(200, "", other),
            "acme-web"
        ));
        assert!(!is_shut(
            &answer(200, "", signin),
            &answer(401, "", other),
            "acme-web"
        ));
        assert!(!is_shut(
            &answer(303, "/f", ""),
            &answer(303, "/f", ""),
            "acme-web"
        ));
        // A fault of the server shuts nothing.
        assert!(!is_shut(
            &answer(500, "", ""),
            &answer(500, "", ""),
            "acme-web"
        ));
    }
}
