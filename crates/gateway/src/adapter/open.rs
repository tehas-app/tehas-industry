//! The calls under way: the gateway's own bookkeeping for the rows a call
//! has already been sent. A credential call is made of rows of the reach;
//! the gateway sends each of them once, and no row twice.
//!
//! A call under way is held, in memory alone, for [`OPEN_LIFE`] at most
//! and [`OPEN_MAX`] at a time: an identifier of sixteen fresh random
//! bytes, the method its rows ask ([`Open::call`]), what its rows may
//! carry ([`Values`]), whether it has been taken, the rows sent, and the
//! instant it dies at. A call not asked of again by then dies, and an
//! identifier that is not a call is answered like one that died: `403`
//! and `Tehas-Upstream-Error: open`. Past [`OPEN_MAX`] calls a new one is
//! refused `503` and `busy`: a call is never squeezed in beside the rest,
//! and none is dropped to make room. The call is removed as its call
//! ends.
//!
//! What a row may be is the reach's, and only the reach's, to say
//! ([`tehas_ports::reach::Reach`]): the row's class is the request's, the
//! method the row asks is the method of the call, the variables the
//! instance fills name the factory's one repository, and the path an open
//! request carries is the path the gateway rendered for the row, equal
//! byte for byte: a path that differs is refused, never forwarded under
//! another's name. The open route looks among the rows of its call's
//! method alone. A row of a `credentials.*` method is reached by an open
//! call alone, never by a plain class; a row that the reach says is of
//! the person's or of none is no row of a credential call.
//!
//! The values travel typed and never print: a code is the person's and
//! passes no `Debug`. The taking and the rendering of a row, the proofs
//! of them, live in tehas's reach edge; what reaches them from here is
//! this table alone.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tehas_ports::{Asked, Class, Fit, Reach};

/// The most calls under way at once. Past it a new one is refused.
pub(crate) const OPEN_MAX: usize = 8;
/// How long a call under way lives: a call no one asks of again by then
/// is gone, and its rows with it.
pub(crate) const OPEN_LIFE: Duration = Duration::from_secs(60);

/// What a call may carry, read by its rows alone. No `Debug`: a code is
/// the person's.
#[derive(Clone)]
pub(crate) struct Values {
    /// The repository the call is for, `owner/name`.
    pub(crate) project: String,
    /// The scope the call asked.
    pub(crate) scope: String,
    /// A sign-in's code, when the call carries one.
    pub(crate) code: Option<String>,
    /// A sign-in's back, the redirect URI, when the call carries one.
    pub(crate) back: Option<String>,
}

impl std::fmt::Debug for Values {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Values")
            .field("project", &self.project)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// One call under way.
struct Open {
    /// The method its rows ask, as the reach spells it: the open route
    /// looks among the rows of this method alone.
    call: String,
    values: Values,
    /// Whether the call has been taken: a taken call carries no second
    /// taking.
    taken: bool,
    /// The rows of the call already sent, by their place in the reach.
    sent: BTreeSet<usize>,
    /// The instant the call dies at.
    until: Instant,
}

/// Why an open request is refused, in the listener's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No call of that identifier, or one that died.
    Absent,
    /// No row of the call's method and the request's class fits that
    /// request.
    NoRow,
    /// The row was sent already: a row is sent once.
    Twice,
}

/// The table of calls under way.
pub(crate) struct OpenCalls {
    inner: Mutex<HashMap<[u8; 16], Open>>,
}

impl Default for OpenCalls {
    fn default() -> Self {
        OpenCalls::new()
    }
}

impl OpenCalls {
    pub(crate) fn new() -> OpenCalls {
        OpenCalls {
            inner: Mutex::new(HashMap::new()),
        }
    }

    /// The calls under way, after the dead are gone.
    pub(crate) fn len(&self) -> usize {
        let mut held = self.inner.lock().unwrap();
        sweep(&mut held);
        held.len()
    }

    /// Begin a call for rows of method `call`, carrying `values`: its
    /// identifier, or None when the table is full, in which case nothing
    /// is begun. The call lives [`OPEN_LIFE`] from now.
    pub(crate) fn begin(&self, call: &str, values: Values) -> Option<[u8; 16]> {
        let id = fresh_id()?;
        let mut held = self.inner.lock().unwrap();
        sweep(&mut held);
        if held.len() >= OPEN_MAX {
            return None;
        }
        held.insert(
            id,
            Open {
                call: call.to_owned(),
                values,
                taken: false,
                sent: BTreeSet::new(),
                until: Instant::now() + OPEN_LIFE,
            },
        );
        Some(id)
    }

    /// Take the call `id`: its values, once. None when there is no such
    /// call, or it died, or it is taken already.
    pub(crate) fn claim(&self, id: &[u8; 16]) -> Option<Values> {
        let mut held = self.inner.lock().unwrap();
        sweep(&mut held);
        let open = held.get_mut(id)?;
        if open.taken {
            return None;
        }
        open.taken = true;
        Some(open.values.clone())
    }

    /// Whether the row of `reach` for the call `id` on the instance's
    /// `repo` may go now, asked as `asked` and rendered as `path`: a row
    /// of the call's method and the factory's class, a path equal to the
    /// row's template on the instance, and a row not sent yet. On the
    /// first yes the row is marked sent, and is never sent again for this
    /// call. The identifier of the call is the request id the gateway
    /// gave it, sixteen bytes of fresh randomness, said in hex.
    pub(crate) fn admit(
        &self,
        id: &[u8; 16],
        reach: &Reach,
        repo: &str,
        asked: &Asked<'_>,
        path: &str,
    ) -> Result<usize, Refused> {
        let mut held = self.inner.lock().unwrap();
        sweep(&mut held);
        let open = held.get_mut(id).ok_or(Refused::Absent)?;
        // The open route looks among the rows of its call's method alone:
        // a request of another method has no row under this call, whatever
        // the reach else holds.
        if asked.method != open.call {
            return Err(Refused::NoRow);
        }
        let row = reach
            .filled(repo, Class::Factory, asked)
            .into_iter()
            .enumerate()
            .find(|(_, fit)| match fit {
                Fit::Exact(row) => {
                    row.origin == asked.origin
                        && row.method == open.call
                        && !super::credentials(row)
                        && row_path_equals(row.path.as_str(), path)
                }
                _ => false,
            })
            .map(|(n, _)| n)
            .ok_or(Refused::NoRow)?;
        if open.sent.contains(&row) {
            return Err(Refused::Twice);
        }
        open.sent.insert(row);
        Ok(row)
    }

    /// The call `id` is answered: it is gone from the table, and its row
    /// may go again under a new call.
    pub(crate) fn finish(&self, id: &[u8; 16]) {
        let mut held = self.inner.lock().unwrap();
        held.remove(id);
    }
}

/// Take the dead out of `held`.
fn sweep(held: &mut HashMap<[u8; 16], Open>) {
    let now = Instant::now();
    held.retain(|_, open| open.until > now);
}

/// Sixteen fresh random bytes, from the system's randomness. None only
/// when the system's randomness fails, which is no hour to mint in.
fn fresh_id() -> Option<[u8; 16]> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut id = [0u8; 16];
    SystemRandom::new().fill(&mut id).ok().map(|()| id)
}

/// Whether the path an open request carries is the path the row renders:
/// the row's template with its variables bound, which the gateway itself
/// rendered and the request must repeat byte for byte. A row's template
/// and an equal concrete path come together segment by segment, the
/// braces of the template bound by any word; a path with a brace, an
/// escape or a dot segment is no path the gateway rendered.
fn row_path_equals(template: &str, path: &str) -> bool {
    // Whole segments, no filtering: an added or dropped slash is a path
    // that differs, and is refused.
    let t: Vec<&str> = template.split('/').collect();
    let p: Vec<&str> = path.split('/').collect();
    if t.len() != p.len() {
        return false;
    }
    t.iter().zip(p.iter()).all(|(t, p)| {
        let (t, p) = (*t, *p);
        if t.starts_with('{') && t.ends_with('}') {
            !p.is_empty()
                && !p.contains('{')
                && !p.contains('}')
                && !p.contains('%')
                && p != "."
                && p != ".."
        } else {
            t == p
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub's paths are written by the adapter's own naming, never
    /// here: `installation_path` gives a repository's root, and a caller
    /// joins its own tail and names at run time. The row form keeps the
    /// entry's own brace words.
    fn repo(who: &str, name: &str, tail: &str) -> String {
        let root = crate::adapter::app::installation_path("acme/web")
            .expect("two names make a repository")
            .replace("acme/web", &format!("{who}/{name}"))
            .replace("/installation", "");
        if tail.is_empty() {
            root
        } else {
            format!("{root}/{}", tail.trim_start_matches('/'))
        }
    }

    fn row(tail: &str) -> String {
        repo("{owner}", "{name}", tail)
    }

    fn values() -> Values {
        Values {
            project: "acme/web".to_owned(),
            scope: "read".to_owned(),
            code: Some("c0de".to_owned()),
            back: Some("https://factory.test/again".to_owned()),
        }
    }

    fn reach() -> Reach {
        // A reach of one exact row the factory may ask, one of the
        // person's alone, the write of the same path, and the mint pair
        // of a credentials method as the shipped entry spells it: the
        // method and the class decide which fits, the credential rows
        // answer no forwarded class, and the check holds beside them
        // the assertion, the grants and the needs a mint must name.
        let text = r#"{
            "roots": [{"origin": "github", "path": "@repo@", "barred": []}],
            "exact": [
                {"origin": "github", "method": "GET", "path": "@repo@/issues",
                 "vars": {"owner": {"ty": "word", "source": "instance"},
                          "name": {"ty": "word", "source": "instance"}},
                 "keys": {}, "credential": "factory", "methods": ["issues.list"]},
                {"origin": "github", "method": "GET", "path": "@repo@/pulls",
                 "vars": {"owner": {"ty": "word", "source": "instance"},
                          "name": {"ty": "word", "source": "instance"}},
                 "keys": {}, "credential": "person", "methods": ["pulls.list"]},
                {"origin": "github", "method": "POST", "path": "@repo@/issues",
                 "vars": {"owner": {"ty": "word", "source": "instance"},
                          "name": {"ty": "word", "source": "instance"}},
                 "keys": {}, "credential": "factory", "methods": ["issues.create"]},
                {"origin": "github", "method": "GET", "path": "@repo@/token",
                 "vars": {"owner": {"ty": "word", "source": "instance"},
                          "name": {"ty": "word", "source": "instance"}},
                 "keys": {}, "credential": "app", "methods": ["credentials.mint"],
                 "answer": {"take": {"granted": ["permissions"]}},
                 "app": {"assertion": "jwt-rs256",
                         "levels": ["read", "write", "admin"],
                         "beside": {"metadata": "read"}},
                 "grants": {"full": {"issues": "read", "metadata": "read"}},
                 "needs": {"issues": "read"}},
                {"origin": "github", "method": "POST", "path": "@repo@/token",
                 "vars": {"owner": {"ty": "word", "source": "instance"},
                          "name": {"ty": "word", "source": "instance"}},
                 "keys": {}, "credential": "app", "methods": ["credentials.mint"],
                 "answer": {"take": {"token": ["token"],
                                     "project": ["repository", "full_name"],
                                     "project-id": ["repository", "id"],
                                     "permissions": ["permissions"],
                                     "until": ["expires_at"]},
                            "show": ["expires_at"]},
                 "app": {"assertion": "jwt-rs256",
                         "levels": ["read", "write", "admin"],
                         "beside": {"metadata": "read"}},
                 "grants": {"full": {"issues": "read", "metadata": "read"}},
                 "needs": {"issues": "read"}}
            ]
        }"#;
        let text = text.replace("@repo@", &row(""));
        let reach: Reach = serde_json::from_str(&text).unwrap();
        reach.check().unwrap();
        reach
    }

    fn asked<'a>(path: &'a str, query: Option<&'a str>, method: &'a str) -> Asked<'a> {
        Asked {
            origin: "github",
            method,
            path,
            query,
        }
    }

    #[test]
    fn a_call_begins_is_taken_and_finishes() {
        let table = OpenCalls::new();
        let id = table.begin("GET", values()).unwrap();
        assert_eq!(table.len(), 1);
        let values = table.claim(&id).unwrap();
        assert_eq!(values.project, "acme/web");
        assert_eq!(values.code.as_deref(), Some("c0de"));
        assert_eq!(
            values.back.as_deref(),
            Some("https://factory.test/again"),
            "the redirect comes back with the call"
        );
        assert!(table.claim(&id).is_none(), "taken once");
        table.finish(&id);
        assert_eq!(table.len(), 0);
        assert_eq!(
            table.admit(
                &id,
                &reach(),
                "acme/web",
                &asked(&repo("acme", "web", "issues"), None, "GET"),
                &repo("acme", "web", "issues")
            ),
            Err(Refused::Absent),
            "gone with its call"
        );
    }

    #[test]
    fn eight_at_most_and_past_them_busy() {
        let table = OpenCalls::new();
        let mut ids = Vec::new();
        for _ in 0..OPEN_MAX {
            ids.push(table.begin("GET", values()).unwrap());
        }
        assert_eq!(table.len(), OPEN_MAX);
        assert!(
            table.begin("GET", values()).is_none(),
            "nine is one too many"
        );
        table.finish(&ids[0]);
        assert!(
            table.begin("GET", values()).is_some(),
            "a finished call leaves room"
        );
    }

    #[test]
    fn a_dead_call_is_no_call() {
        let table = OpenCalls::new();
        let id = table.begin("GET", values()).unwrap();
        {
            let mut held = table.inner.lock().unwrap();
            held.get_mut(&id).unwrap().until = Instant::now() - Duration::from_millis(1);
        }
        assert!(table.claim(&id).is_none(), "its time is up");
        assert_eq!(
            table.admit(
                &id,
                &reach(),
                "acme/web",
                &asked(&repo("acme", "web", "issues"), None, "GET"),
                &repo("acme", "web", "issues")
            ),
            Err(Refused::Absent)
        );
        assert_eq!(table.len(), 0, "and it is swept");
    }

    #[test]
    fn a_row_is_of_the_calls_method_and_class_alone() {
        let table = OpenCalls::new();
        let reach = reach();
        // The factory's GET row admits.
        let id = table.begin("GET", values()).unwrap();
        table.claim(&id);
        assert!(
            table
                .admit(
                    &id,
                    &reach,
                    "acme/web",
                    &asked(&repo("acme", "web", "issues"), None, "GET"),
                    &repo("acme", "web", "issues")
                )
                .is_ok()
        );
        // The same call asked as another method is among the rows of its
        // own method alone: the POST row is not looked at.
        assert_eq!(
            table.admit(
                &id,
                &reach,
                "acme/web",
                &asked(&repo("acme", "web", "issues"), None, "POST"),
                &repo("acme", "web", "issues")
            ),
            Err(Refused::NoRow)
        );
        // Another repository fits nothing.
        let id = table.begin("GET", values()).unwrap();
        assert_eq!(
            table.admit(
                &id,
                &reach,
                "beta/web",
                &asked(&repo("acme", "web", "issues"), None, "GET"),
                &repo("acme", "web", "issues")
            ),
            Err(Refused::NoRow),
            "the instance fills the row alone"
        );
        // A path that differs from the rendered one is refused: the row
        // it might be answers it under another's name.
        let id = table.begin("GET", values()).unwrap();
        assert_eq!(
            table.admit(
                &id,
                &reach,
                "acme/web",
                &asked(&repo("acme", "web", "labels"), None, "GET"),
                &repo("acme", "web", "labels")
            ),
            Err(Refused::NoRow)
        );
        // A row of a credentials method is reached by no class: it is no
        // row of a credential call of the repository's reach either, and
        // the reach keeps it out.
        let id = table.begin("POST", values()).unwrap();
        assert_eq!(
            table.admit(
                &id,
                &Reach {
                    exact: reach
                        .exact
                        .iter()
                        .filter(|r| r.path != row("token"))
                        .cloned()
                        .collect(),
                    ..reach.clone()
                },
                "acme/web",
                &asked(&repo("acme", "web", "token"), None, "POST"),
                &repo("acme", "web", "token")
            ),
            Err(Refused::NoRow)
        );
    }

    #[test]
    fn a_row_is_sent_once() {
        let table = OpenCalls::new();
        let reach = reach();
        let id = table.begin("GET", values()).unwrap();
        let path = repo("acme", "web", "issues");
        table
            .admit(&id, &reach, "acme/web", &asked(&path, None, "GET"), &path)
            .unwrap();
        assert_eq!(
            table.admit(&id, &reach, "acme/web", &asked(&path, None, "GET"), &path),
            Err(Refused::Twice),
            "the same row of the same call, never twice"
        );
        table.finish(&id);
        let id = table.begin("GET", values()).unwrap();
        assert!(
            table
                .admit(&id, &reach, "acme/web", &asked(&path, None, "GET"), &path)
                .is_ok()
        );
    }

    #[test]
    fn an_identifier_is_fresh_bytes() {
        let table = OpenCalls::new();
        let a = table.begin("GET", values()).unwrap();
        let b = table.begin("GET", values()).unwrap();
        assert_ne!(a, b, "one identifier is not another's");
    }

    #[test]
    fn values_never_print_a_code() {
        let text = format!("{:?}", values());
        assert!(text.contains("acme/web") && text.contains("read"));
        assert!(!text.contains("c0de"), "the code passes no Debug");
    }

    #[test]
    fn a_rendered_path_comes_back_equal() {
        assert!(row_path_equals(
            &row("issues"),
            &repo("acme", "web", "issues")
        ));
        for wrong in [
            repo("acme", "web", "issues/"),
            repo("acme", "web", "other"),
            repo("{acme}", "{web}", "issues"),
            repo(".", "web", "issues"),
            repo("acme", "web", "issues?x=1"),
            repo("acme", "%77eb", "issues"),
            repo("acme", "web", ""),
        ] {
            assert!(!row_path_equals(&row("issues"), &wrong), "{wrong}");
        }
    }
}
