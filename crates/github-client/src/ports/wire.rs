//! One request out, and its answer: live, live and recorded, or played back
//! from a recording. Every request here is bounded by its pass's deadline:
//! past it, nothing goes out and the answer is `Fault::Past`.
//!
//! A live request is driven through the runtime `Handle` captured when the
//! site was built, from the blocking thread `ports::blocking` runs a pass
//! on, so no second runtime starts and a connection never outlives the
//! runtime it was made on (#1673). Called on a runtime thread, it would
//! block that thread or panic as a nested runtime; a debug assertion says
//! so first.
//!
//! A download (a release file, a tarball) follows GitHub's redirect to its
//! storage, the one kind of request here that does (`hop`). The credential
//! goes only to the origin the download started at, the site's own: a hop
//! to another host goes with none, and an `https` download is never led to
//! `http`. At most `REDIRECTS_MAX` hops.

use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;

use tehas_ports::Secret;
use tokio::runtime::Handle;
use zeroize::{Zeroize, Zeroizing};

use super::code_host_writes::upload_root;
use super::replay::{Hook, Player, Recorder};
use crate::{Answer, Bytes, Full, Http, Method, Request, header};

/// Why a request got no whole answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Fault {
    /// The pass's deadline came before it went out: nothing was sent.
    Past,
    /// No connection was made (refused, or no address): nothing was sent.
    NotSent,
    /// The credential cannot be written in a header, as one that ends in
    /// a newline: nothing was sent.
    BadToken,
    /// The request could not be built here, as a path that is no URI:
    /// nothing was sent.
    Unbuilt,
    /// The connection failed after the request may have gone out.
    Lost,
    /// No whole answer in time, after it went out.
    Late,
    /// The answer broke off, or ran past its bound.
    BrokeOff,
    /// A played-back request the recording does not hold next.
    Unrecorded,
    /// A download's answer ran past its limit: the rest was not read.
    TooLarge,
}

/// One request, before it goes out. The token is never recorded.
pub(crate) struct Ask {
    pub(crate) method: Method,
    /// The path under the API root, with its query; or, for a release
    /// file's upload alone, the whole URL of GitHub's upload host, which
    /// the code host's writes build from the API root (`upload_root`).
    pub(crate) path: String,
    /// The JSON body, as text. For bytes sent raw, a line that names them
    /// (their length and sum), as a recording keeps and matches them.
    pub(crate) body: Option<String>,
    /// Bytes sent as they are, as a release file's upload sends them, in
    /// place of `body`.
    pub(crate) raw: Option<Bytes>,
    /// The bearer credential.
    pub(crate) token: Option<Secret>,
    /// The `If-None-Match` of a read asked again.
    pub(crate) tag: Option<String>,
    /// The media type asked for, when not GitHub's JSON: a release file's
    /// bytes.
    pub(crate) accept: Option<&'static str>,
    /// The most bytes of a download's file, a 2xx answer's body, that are
    /// read; past it the answer is `Fault::TooLarge`. A redirect's or a
    /// refusal's body, and an API answer's (None), are held to the
    /// client's own bound.
    pub(crate) limit: Option<u64>,
}

// A body may hold a secret, such as a refresh token or the client's secret
// (#1846): it is wiped before its memory is freed.
impl Drop for Ask {
    fn drop(&mut self) {
        if let Some(body) = &mut self.body {
            body.zeroize();
        }
    }
}

impl Ask {
    pub(crate) fn new(method: Method, path: impl Into<String>) -> Ask {
        Ask {
            method,
            path: path.into(),
            body: None,
            raw: None,
            token: None,
            tag: None,
            accept: None,
            limit: None,
        }
    }
}

/// How a site's requests go out.
pub(crate) enum Wire {
    /// To GitHub.
    Live(Live),
    /// To GitHub, each request and answer recorded, scrubbed.
    Record(Live, Arc<Recorder>),
    /// From a recording: nothing goes out.
    Play(Arc<Player>),
}

/// The transport of a live site: the HTTPS client, the API root, and the
/// runtime it drives requests on.
pub(crate) struct Live {
    pub(crate) http: Http,
    pub(crate) api: String,
    pub(crate) rt: Handle,
}

thread_local! {
    /// Set while `ports::blocking` runs a pass on this thread.
    static IN_PASS: Cell<bool> = const { Cell::new(false) };
}

/// Marks this thread as running a pass until dropped.
pub(crate) struct InPass(bool);

impl InPass {
    pub(crate) fn enter() -> InPass {
        InPass(IN_PASS.with(|p| p.replace(true)))
    }
}

impl Drop for InPass {
    fn drop(&mut self) {
        let was = self.0;
        IN_PASS.with(|p| p.set(was));
    }
}

/// Whether this thread runs a runtime's tasks and no pass: a handle called
/// here would block the runtime, or panic as a runtime started in one. A
/// thread with no runtime at all, as a plain test's, may call a handle.
pub(crate) fn on_runtime_thread() -> bool {
    !IN_PASS.with(Cell::get) && Handle::try_current().is_ok()
}

impl Wire {
    /// Sends `ask`, unless `deadline` has passed.
    pub(crate) fn send(&self, ask: &Ask, deadline: Instant) -> Result<Answer, Fault> {
        debug_assert!(
            !on_runtime_thread(),
            "a ports handle was called on a runtime thread: call it through ports::blocking"
        );
        let Some(within) = deadline.checked_duration_since(Instant::now()) else {
            return Err(Fault::Past);
        };
        if within.is_zero() {
            return Err(Fault::Past);
        }
        // Every question a test of this crate sends fits GitHub's schema,
        // one no list names yet among them.
        #[cfg(test)]
        super::tests::questions::fits_the_schema(ask);
        let answer = match self {
            Wire::Live(live) => live.send(ask, within),
            Wire::Record(live, recorder) => {
                let answer = live.send(ask, within);
                recorder.record(ask, &answer);
                answer
            }
            Wire::Play(player) => player.answer(ask),
        }?;
        // A live answer stopped at the limit already; a played one is held
        // to it here, by the same rule.
        let Some(most) = ask.limit else {
            return Ok(answer);
        };
        let status = hyper::StatusCode::from_u16(answer.status).map_err(|_| Fault::BrokeOff)?;
        if answer.body.len() as u64 > crate::body_most(status, most) {
            return Err(Fault::TooLarge);
        }
        Ok(answer)
    }

    /// A secret a recording scrubs wherever it shows, such as a sign-in's
    /// code or a person's token it was just handed, and a played-back
    /// request is matched without. Nothing to do live.
    pub(crate) fn secret(&self, secret: &str) {
        match self {
            Wire::Record(_, recorder) => recorder.secret(secret),
            Wire::Play(player) => player.secret(secret),
            Wire::Live(_) => {}
        }
    }

    /// A hook the fixture runs, such as a push: run live, run and marked in
    /// a recording, and only marked as reached when played back.
    pub(crate) fn hook(
        &self,
        hook: Hook,
        live: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        match self {
            Wire::Live(_) => live(),
            Wire::Record(_, recorder) => {
                live()?;
                recorder.hook(hook);
                Ok(())
            }
            Wire::Play(player) => player.hook(hook),
        }
    }
}

/// The URL `path` names for a site at API root `api`: a path under the
/// root, a whole URL under the root's upload host (`upload_root`), as a
/// release file's upload names, or a whole URL on the root's own origin,
/// as a download's hop can lead. Any other whole URL is `Unbuilt`, so the
/// credential goes to the site's own hosts alone; a download's hop to
/// another host goes out with none (`Live::send`).
pub(crate) fn whole_url(api: &str, path: &str) -> Result<String, Fault> {
    if path.starts_with('/') {
        return Ok(format!("{api}{path}"));
    }
    let uploads = format!("{}/", upload_root(api));
    let home = origin(api);
    if path.starts_with(&uploads) || (home.is_some() && origin(path) == home) {
        Ok(path.to_owned())
    } else {
        Err(Fault::Unbuilt)
    }
}

/// The most redirects a download follows. GitHub gives one.
pub(crate) const REDIRECTS_MAX: usize = 5;

/// The scheme and authority of a whole `http` or `https` URL: the part a
/// credential is for. The port is part of it.
pub(crate) fn origin(url: &str) -> Option<(String, String)> {
    let uri: hyper::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?;
    if scheme != "https" && scheme != "http" {
        return None;
    }
    Some((
        scheme.to_owned(),
        uri.authority()?.as_str().to_ascii_lowercase(),
    ))
}

/// Where a download's redirect leads, and whether the credential goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hop {
    /// The whole URL to ask next.
    pub(crate) url: String,
    /// It is on the origin the download started at: the credential goes.
    pub(crate) credential: bool,
}

/// The hop a download at `from` takes when told `location`, `start` being
/// the URL it started at. A path is on `from`'s origin. None for a hop not
/// followed: from `https` to anything but `https`, to a scheme that is
/// not `http` or `https`, to a protocol-relative `//` or a bad address.
pub(crate) fn hop(start: &str, from: &str, location: &str) -> Option<Hop> {
    let (scheme, authority) = origin(from)?;
    let url = if location.starts_with('/') && !location.starts_with("//") {
        format!("{scheme}://{authority}{location}")
    } else {
        location.to_owned()
    };
    let to = origin(&url)?;
    if scheme == "https" && to.0 != "https" {
        return None;
    }
    Some(Hop {
        credential: origin(start).is_some_and(|home| home == to),
        url,
    })
}

impl Live {
    fn send(&self, ask: &Ask, within: std::time::Duration) -> Result<Answer, Fault> {
        let (url, ours) = match whole_url(&self.api, &ask.path) {
            Ok(url) => (url, true),
            // A download's hop to another host, as `hop` allows: no
            // credential goes there.
            Err(_) if ask.token.is_none() && origin(&ask.path).is_some() => {
                (ask.path.clone(), false)
            }
            Err(f) => return Err(f),
        };
        let accept = ask.accept.unwrap_or("application/vnd.github+json");
        let mut req = self.http.request(ask.method.clone(), &url, accept);
        if ours {
            req = req.header("x-github-api-version", "2022-11-28");
        }
        if let Some(token) = &ask.token {
            let mut auth = header::HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                .map_err(|_| Fault::BadToken)?;
            auth.set_sensitive(true);
            req = req.header(header::AUTHORIZATION, auth);
        }
        if ask.raw.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/octet-stream");
        } else if ask.body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        if let Some(tag) = &ask.tag {
            req = req.header(header::IF_NONE_MATCH, tag.as_str());
        }
        let req: Request<Full<Bytes>> = req
            .body(Full::new(match &ask.raw {
                Some(raw) => raw.clone(),
                // The copy that goes out is wiped once the request is done
                // with it, as the ask's own is.
                None => Bytes::from_owner(Zeroizing::new(
                    ask.body.clone().unwrap_or_default().into_bytes(),
                )),
            }))
            .map_err(|_| Fault::Unbuilt)?;
        match ask.limit {
            Some(most) => self
                .rt
                .block_on(self.http.exchange_up_to(req, within, most)),
            None => self.rt.block_on(self.http.exchange_within(req, within)),
        }
    }
}
