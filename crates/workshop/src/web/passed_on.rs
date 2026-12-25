//! The public addresses of the workshop that the Interface's program passes
//! on, as it stands in front of them on the people's sites (its design,
//! section 2.5): which they are ([`passes`]), and their answer, which is the
//! people's address's own.

use super::*;

/// Whether the call `method` of `path` on `site` is one of the public
/// routes the program passes on: a factory's host bridge, an annex's door
/// and the senders' messages (`docs/contract.md`, "What is public"). The
/// host bridge is for everybody, and the others check their own key. None
/// reads the workshop's session cookie, so whatever wants a person signed
/// in to the workshop is not among them.
fn passes(site: &Site, method: &Method, path: &str) -> bool {
    match site {
        Site::Factory(_) => *method == Method::GET && path.starts_with("/host/"),
        Site::Industry => annex_path(path).is_some(),
        Site::Chat => match (method, site::segments(path).as_slice()) {
            (&Method::POST, ["api", f, "messages"]) => !f.is_empty(),
            (&Method::GET, ["api", f, "messages", id]) => !f.is_empty() && !id.is_empty(),
            _ => false,
        },
        Site::Host(_) | Site::AnnexView(_) => false,
    }
}

impl App {
    /// The answer of `req`, a call the program passes on, by the same door
    /// as at the people's address. None when its `Host` and its path name
    /// none of the routes above: nothing else is asked then.
    ///
    /// The request comes with no [`Peer`], so nobody is taken for the
    /// millwright of this machine.
    pub(crate) async fn passed_on(self: Arc<Self>, req: AxumRequest) -> Option<Response<Out>> {
        let host = req.headers().get(header::HOST)?.to_str().ok()?;
        let site = self.site_of(host, caller::came(req.extensions()))?;
        if !passes(&site, req.method(), req.uri().path()) {
            return None;
        }
        Some(self.ask_door(req).await)
    }
}
