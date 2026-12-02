//! The poll of the view lists the annex parts publish
//! ([`crate::view_list`]), beside the bridge-fragment poll it follows as
//! the precedent (docs/specs/2026-12-01-ui-layer.md, section 7.2). It asks
//! in the background and keeps each part's last good list while the part
//! is down or slow, as [`super::fragments`] does for fragments. A list
//! that fails to read whole, and a part that stops serving its list,
//! leaves that part's views out at once, as the spec's rule 3 says.
//!
//! The part industry asks today is Obeya, at `GET /view-list` under the
//! address `[obeya] url` gives, over the bridge's own door with the `Host`
//! its site is served under, as the fragment poll asks: the workshop's
//! container and Obeya's are port isolated and cannot reach each other
//! directly. The list is a public document and the key is not sent with
//! the ask. A second annex adds its own setting and its own ask here;
//! the list's reader takes the base URL as a parameter, so nothing else
//! of the shape changes.

use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;

use super::*;
use crate::view_list;

type Asker = Client<net::Https, Full<Bytes>>;

/// The part industry's list poll asks today.
const PART: &str = "obeya";

/// What the list poll keeps: each part's last good list, and each part's
/// last failed ask by kind, so a poll that stays broken says so once.
#[derive(Default)]
pub(crate) struct Kept {
    /// Each part's last good list, by the part's name.
    lists: Mutex<BTreeMap<String, view_list::Read>>,
    /// Each part's last failed ask, by its kind.
    faults: Mutex<BTreeMap<String, String>>,
    /// The views each part's last read left out and said, so a list that
    /// keeps leaving the same view out says it once and not every round.
    said: Mutex<BTreeMap<String, Vec<String>>>,
}

impl Kept {
    /// The part's last good list, as the poll kept it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "read by the shell that draws views from the kept lists (#2098)"
        )
    )]
    pub(crate) fn get(&self, part: &str) -> Option<view_list::Read> {
        lock(&self.lists).get(part).cloned()
    }

    /// One answer of the ask. A read list is kept and its left-out views
    /// said. A part that stops serving its list, or whose list fails to
    /// read whole, loses its views at once: the spec's rule that a list
    /// that fails to read leaves that part's views out. A transport
    /// failure keeps the last good list, as the fragment poll does.
    fn apply(&self, part: &str, ask: Ask) {
        match ask {
            Ask::Read(read) => {
                self.say(part, &read.left_out);
                lock(&self.lists).insert(part.to_owned(), read);
                self.fault(part, None);
            }
            Ask::NotServed => {
                lock(&self.lists).remove(part);
                self.fault(part, Some("not served".to_owned()));
            }
            Ask::Refused(why) => {
                lock(&self.lists).remove(part);
                self.fault(part, Some(why));
            }
            Ask::Failed(kind) => self.fault(part, Some(kind)),
        }
    }

    /// Logs a failed ask by its kind only, and only when the kind changes.
    fn fault(&self, part: &str, fault: Option<String>) {
        let mut faults = lock(&self.faults);
        match fault {
            Some(kind) if faults.get(part) != Some(&kind) => {
                eprintln!("industry-workshop: {part}'s view list: {kind}");
                faults.insert(part.to_owned(), kind);
            }
            Some(_) => {}
            None => {
                if faults.remove(part).is_some() {
                    eprintln!("industry-workshop: {part}'s view list is read again");
                }
            }
        }
    }

    /// Logs the views this read left out, when they are not the set left
    /// out last time.
    fn say(&self, part: &str, left_out: &[String]) {
        let mut said = lock(&self.said);
        if said.get(part).is_some_and(|was| was == left_out) {
            return;
        }
        for line in left_out {
            eprintln!("{}", said_line(part, line));
        }
        said.insert(part.to_owned(), left_out.to_vec());
    }
}

/// The longest a left-out view is said at, in characters of the line the
/// reader made. An id and a message from a bad list are not trusted to be
/// short.
const LINE_MAX: usize = 200;

/// One left-out line as it is logged. A bad view names itself, so nothing
/// but plain printable text passes: line and paragraph separators, bidi
/// controls and other format characters are escaped with the controls, and
/// the line is capped at exactly [`LINE_MAX`] characters. The log keeps its
/// promise of one line per view, whatever a part answers.
fn said_line(part: &str, line: &str) -> String {
    let mut kept = String::new();
    for ch in line.chars() {
        let plain = matches!(ch, ' '..='~') || {
            // Everything above ASCII passes except what can break a line,
            // hide text or end a format run: U+2028 and U+2029 are
            // printable but break lines in the languages of logs and
            // JSON readers, and the format controls are not printable.
            ch > '\u{7f}'
                && !ch.is_whitespace()
                && !ch.is_control()
                && !matches!(
                    ch,
                    '\u{2028}'..='\u{2029}'
                        | '\u{200b}'..='\u{200f}'
                        | '\u{202a}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{ad}'
                        | '\u{feff}'
                )
        };
        if plain {
            kept.push(ch);
        } else {
            kept.push_str(&format!("\\u({})", ch as u32));
        }
    }
    if kept.chars().count() > LINE_MAX {
        kept = kept.chars().take(LINE_MAX - 1).collect();
        kept.push('…');
    }
    format!("industry-workshop: {part}'s view list leaves out {kept}")
}

enum Ask {
    /// A list that read: kept, with its left-out views said.
    Read(view_list::Read),
    /// The part answers 404: it serves no list, so its views go.
    NotServed,
    /// The whole body refused by the reader, typed: its views go and the
    /// fault names the kind, `version <n>` or `malformed`.
    Refused(String),
    /// The ask itself failed: `timeout`, `refused`, `status <n>`,
    /// `malformed` or `no door`. The last good list stays.
    Failed(String),
}

impl App {
    /// Asks each part for its view list now, and every [`view_list::POLL`]
    /// after, for as long as the workshop runs. Without Obeya's access it
    /// returns at once, as [`App::keep_fragments`] does.
    pub async fn keep_view_lists(self: Arc<Self>) {
        if self.obeya.get().is_none() {
            return;
        }
        let client: Asker = Client::builder(TokioExecutor::new()).build(net::https());
        loop {
            self.view_lists_round(&client).await;
            tokio::time::sleep(view_list::POLL).await;
        }
    }

    async fn view_lists_round(&self, client: &Asker) {
        let Some(o) = self.obeya.get() else {
            return;
        };
        let ask = ask_view_list(client, o).await;
        self.view_lists.apply(PART, ask);
    }
}

async fn ask_view_list(client: &Asker, o: &workshop_sync::obeya::ObeyaAccess) -> Ask {
    let failed = |kind: &str| Ask::Failed(kind.to_owned());
    // Told no door, nothing is asked, as the fragment poll guards.
    let Some(door) = o.door() else {
        return failed("no door");
    };
    let Ok(req) = Request::get(format!("http://{door}/view-list"))
        .header(header::HOST, o.authority())
        .body(Full::new(Bytes::new()))
    else {
        return failed("malformed");
    };
    let answer = async {
        let Ok(resp) = client.request(req).await else {
            return Err("refused");
        };
        let status = resp.status();
        let body = Limited::new(resp.into_body(), view_list::BODY_MAX)
            .collect()
            .await
            .map_err(|_| "malformed")?
            .to_bytes();
        Ok((status, body))
    };
    match tokio::time::timeout(view_list::TIMEOUT, answer).await {
        Err(_) => failed("timeout"),
        Ok(Err(kind)) => failed(kind),
        Ok(Ok((StatusCode::OK, body))) => match view_list::read(&body) {
            Ok(read) => Ask::Read(read),
            // The fault names the kind only, never the body, as the
            // fragment poll logs its kind only: a body that changes each
            // poll says the same thing once.
            Err(view_list::Refused::Version(v)) => Ask::Refused(format!("version {v}")),
            Err(view_list::Refused::Malformed(_)) => Ask::Refused("malformed".to_owned()),
        },
        Ok(Ok((StatusCode::NOT_FOUND, _))) => Ask::NotServed,
        Ok(Ok((status, _))) => Ask::Failed(format!("status {}", status.as_u16())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper_util::rt::TokioIo;
    use std::net::SocketAddr;
    use tokio::net::TcpListener;

    const SAMPLE: &str = include_str!("../../../../api/view-list.sample.json");

    /// What the fake Obeya answers, changed as a test goes on.
    #[derive(Clone)]
    struct Says {
        status: u16,
        body: Option<String>,
        delay: std::time::Duration,
    }

    impl Default for Says {
        fn default() -> Self {
            Says {
                status: 200,
                body: Some(SAMPLE.to_owned()),
                delay: std::time::Duration::ZERO,
            }
        }
    }

    /// A fake Obeya at the returned door, answering `/view-list` with what
    /// `says` holds; anything else it answers 404.
    async fn fake_obeya() -> (SocketAddr, Arc<Mutex<Says>>) {
        let says = Arc::new(Mutex::new(Says::default()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        let s = Arc::clone(&says);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let s = Arc::clone(&s);
                tokio::spawn(async move {
                    let service =
                        hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                            let s = Arc::clone(&s);
                            async move {
                                let says = s.lock().unwrap().clone();
                                tokio::time::sleep(says.delay).await;
                                let asked = req.uri().path() == "/view-list";
                                let (status, body) = if asked {
                                    (says.status, says.body.unwrap_or_default())
                                } else {
                                    (404, String::new())
                                };
                                Ok::<_, std::convert::Infallible>(
                                    hyper::Response::builder()
                                        .status(status)
                                        .body(Full::new(Bytes::from(body)))
                                        .unwrap(),
                                )
                            }
                        });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        (door, says)
    }

    fn access(door: SocketAddr) -> workshop_sync::obeya::ObeyaAccess {
        workshop_sync::obeya::ObeyaAccess::new(
            "https://obeya.example.org".to_owned(),
            "test-key".to_owned(),
        )
        .with_door(door)
    }

    fn asker() -> Asker {
        Client::builder(TokioExecutor::new()).build(net::https())
    }

    #[tokio::test]
    async fn a_good_list_is_kept() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        let read = kept.get("obeya").expect("the sample list is kept");
        assert_eq!(read.list.part, "obeya");
        assert_eq!(read.list.views.len(), 1);
        assert!(read.left_out.is_empty());
    }

    #[tokio::test]
    async fn a_part_that_stops_serving_its_list_loses_it() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        assert!(kept.get("obeya").is_some());
        *says.lock().unwrap() = Says {
            status: 404,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        assert!(
            kept.get("obeya").is_none(),
            "a part that serves no list keeps one"
        );
    }

    /// A transport failure keeps the last good list: a part that is down
    /// or answers in error keeps its views, as the fragment poll keeps a
    /// fragment.
    #[tokio::test]
    async fn a_failed_ask_keeps_the_last_good_list() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        let good = kept.get("obeya").expect("the sample list is kept");
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        assert_eq!(
            kept.get("obeya").expect("the last good list"),
            good,
            "a 500 replaced it"
        );
    }

    /// The spec's rule 3 of the list: a list that fails to read whole
    /// leaves that part's views out, not keeps them stale. A body that is
    /// not a list, and a list of another version, each clear the kept
    /// list, whatever the last good one held.
    #[tokio::test]
    async fn a_list_that_fails_to_read_loses_its_views() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        assert!(kept.get("obeya").is_some());
        let refused_bodies = [
            "not json",
            "{\"list\": 2, \"part\": \"obeya\", \"version\": \"1\", \"views\": []}",
        ];
        for body in refused_bodies {
            *says.lock().unwrap() = Says {
                status: 200,
                body: Some(body.to_owned()),
                delay: std::time::Duration::ZERO,
            };
            kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
            assert!(kept.get("obeya").is_none(), "{body} left a stale list kept");
        }
    }

    #[tokio::test]
    async fn a_slow_answer_keeps_the_last_good_list() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        let good = kept.get("obeya").expect("the sample list is kept");
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(SAMPLE.to_owned()),
            delay: view_list::TIMEOUT * 3,
        };
        let started = std::time::Instant::now();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        assert!(
            started.elapsed() < view_list::TIMEOUT * 2,
            "the ask outlived its timeout"
        );
        assert_eq!(kept.get("obeya").expect("the last good list"), good);
    }

    #[tokio::test]
    async fn no_door_is_said_and_nothing_is_asked() {
        let kept = Kept::default();
        let o = workshop_sync::obeya::ObeyaAccess::new(
            "https://obeya.example.org".to_owned(),
            "test-key".to_owned(),
        );
        kept.apply(PART, ask_view_list(&asker(), &o).await);
        assert!(kept.get("obeya").is_none());
    }

    /// A view this reader does not know is left out and said, and the
    /// poller keeps the list the rest makes.
    #[tokio::test]
    async fn a_list_with_a_bad_view_is_kept_with_the_rest() {
        let (door, says) = fake_obeya().await;
        let mut v: serde_json::Value = serde_json::from_str(SAMPLE).expect("sample");
        let good = v["views"][0].clone();
        let mut bad = good.clone();
        bad["id"] = "bad".into();
        bad["for"] = "everyone signed in".into();
        v["views"] = serde_json::json!([bad, good]);
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(v.to_string()),
            delay: std::time::Duration::ZERO,
        };
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), &access(door)).await);
        let read = kept.get("obeya").expect("the list is kept");
        assert_eq!(read.list.views.len(), 1);
        assert_eq!(read.list.views[0].id, "room");
        assert_eq!(read.left_out.len(), 1);
        assert!(read.left_out[0].starts_with("bad"), "{}", read.left_out[0]);
    }

    /// An id and a message come from a bad list and are said as they
    /// came, so only plain printable text passes the escaper: a newline,
    /// a control, a line or paragraph separator and a bidi control are
    /// each escaped, and the capped line is exactly as long as the cap.
    #[test]
    fn a_said_line_is_escaped_and_capped() {
        let sneaky = format!("a\nb\u{7}\u{2028}\u{202e}{}", "x".repeat(LINE_MAX * 2));
        let line = said_line("obeya", &sneaky);
        assert!(!line.contains('\n'), "the said line broke into two");
        for (what, ch) in [
            ("newline", '\n'),
            ("bell", '\u{7}'),
            ("separator", '\u{2028}'),
            ("bidi", '\u{202e}'),
        ] {
            assert!(!line.contains(ch), "a {what} reached the log");
            assert!(
                line.contains(&format!("\\u({})", ch as u32)),
                "the {what} was not escaped: {line}"
            );
        }
        let said = line
            .strip_prefix("industry-workshop: obeya's view list leaves out ")
            .expect("the said line lost its head");
        assert_eq!(said.chars().count(), LINE_MAX, "the cap: {said}");
        assert!(said.ends_with('…'), "the capped line: {said}");
    }
}
