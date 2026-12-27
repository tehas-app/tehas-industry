//! The public addresses of the workshop that are asked elsewhere than at the
//! people's address, once the Interface's program has that: the ones the
//! program passes on as it stands in front of them on the people's sites (its
//! design, section 2.5; [`passes`]), and the ones of the annexes and the
//! senders, on their own port ([`asked_with_a_key`]). The answer is the
//! people's address's own.

use super::*;

/// Whether the call `method` of `path` on `site` is one of the public
/// routes the program passes on: a factory's host bridge, which is for
/// everybody (`docs/contract.md`, "What is public"). It does not read the
/// workshop's session cookie.
fn passes(site: &Site, method: &Method, path: &str) -> bool {
    matches!(site, Site::Factory(_)) && *method == Method::GET && path.starts_with("/host/")
}

/// Whether the call `method` of `path` on `site` is one that a program asks
/// with a key of its own: an annex's door on the landing site, and the
/// senders' messages on the chat's. This is the whole list of what the port
/// for the annexes and the senders answers, and each checks its key. None
/// reads the workshop's session cookie, so whatever wants a person signed in
/// to the workshop is not among them.
fn asked_with_a_key(site: &Site, method: &Method, path: &str) -> bool {
    match site {
        Site::Industry => annex_path(path).is_some(),
        Site::Chat => match (method, site::segments(path).as_slice()) {
            (&Method::POST, ["api", f, "messages"]) => !f.is_empty(),
            (&Method::GET, ["api", f, "messages", id]) => !f.is_empty() && !id.is_empty(),
            _ => false,
        },
        Site::Factory(_) | Site::Host(_) | Site::AnnexView(_) => false,
    }
}

/// Whether the call `method` of `rest`, a path under an annex's door, is the
/// one whose answer stays open: a factory's events.
fn is_a_stream(method: &Method, rest: &str) -> bool {
    let rest: Vec<&str> = rest.split('/').collect();
    *method == Method::GET && matches!(rest.as_slice(), ["f", _, "events"])
}

/// Who asks on the port for the annexes and the senders, by a good key.
#[derive(Clone, Copy)]
pub(crate) enum Asks<'a> {
    /// The annex of this name, for its event stream or for any other call.
    Annex { name: &'a str, stream: bool },
    /// The sender of this name.
    Sender { name: &'a str },
}

impl App {
    /// The answer of `req`, a call the program passes on, by the same door
    /// as at the people's address. None when its `Host` and its path name
    /// none of the routes above: nothing else is asked then.
    ///
    /// The request comes with no [`Peer`], so nobody is taken for the
    /// millwright of this machine.
    pub(crate) async fn passed_on(self: Arc<Self>, req: AxumRequest) -> Option<Response<Out>> {
        self.if_listed(passes, req).await
    }

    /// The answer of `req`, a call on the port for the annexes and the
    /// senders, as [`App::passed_on`] gives one: by the same door as at the
    /// people's address, with nobody taken for millwright, and None when it is
    /// not one of theirs.
    pub(crate) async fn keyed(self: Arc<Self>, req: AxumRequest) -> Option<Response<Out>> {
        self.if_listed(asked_with_a_key, req).await
    }

    /// Who asks `req` with a good key, by the same site, list and keys as
    /// [`App::keyed`]'s answer. None for anything else.
    pub(crate) fn asks<'a>(&'a self, req: &'a AxumRequest) -> Option<Asks<'a>> {
        let host = req.headers().get(header::HOST)?.to_str().ok()?;
        let path = req.uri().path();
        if !asked_with_a_key(
            &self.site_of(host, caller::came(req.extensions()))?,
            req.method(),
            path,
        ) {
            return None;
        }
        match annex_path(path) {
            Some((name, rest)) => self.key_opens(name, req.headers()).map(|_| Asks::Annex {
                name,
                stream: is_a_stream(req.method(), rest),
            }),
            None => self.sender_of(req).map(|s| Asks::Sender { name: &s.name }),
        }
    }

    async fn if_listed(
        self: Arc<Self>,
        listed: fn(&Site, &Method, &str) -> bool,
        req: AxumRequest,
    ) -> Option<Response<Out>> {
        let host = req.headers().get(header::HOST)?.to_str().ok()?;
        let site = self.site_of(host, caller::came(req.extensions()))?;
        if !listed(&site, req.method(), req.uri().path()) {
            return None;
        }
        Some(self.ask_door(req).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two lists, on every kind of site: what one site has, no other has,
    /// an annex's view site and a host site nothing.
    #[test]
    fn each_list_is_of_its_own_site() {
        let factory = || "acme-web".to_owned();
        let sites = [
            Site::Industry,
            Site::Chat,
            Site::Factory(factory()),
            Site::Host(factory()),
            Site::AnnexView("memo".to_owned()),
        ];
        let (get, post) = (&Method::GET, &Method::POST);
        for (method, path, keyed, passed) in [
            (get, "/annex/obeya/serves", Some(0), None),
            (post, "/annex/memo/take", Some(0), None),
            (get, "/api/acme-web/messages/1", Some(1), None),
            (post, "/api/acme-web/messages", Some(1), None),
            (get, "/host/bridge.json", None, Some(2)),
            (post, "/host/bridge.json", None, None),
            (post, "/api/acme-web/messages/1", None, None),
            (get, "/api/acme-web/messages", None, None),
            (get, "/api/acme-web/queue", None, None),
            (get, "/index.html", None, None),
            (get, "/", None, None),
        ] {
            for (n, site) in sites.iter().enumerate() {
                let is = asked_with_a_key(site, method, path);
                assert_eq!(is, keyed == Some(n), "{method} {path}: {n}");
                let is = passes(site, method, path);
                assert_eq!(is, passed == Some(n), "{method} {path}: {n}: passed");
            }
        }
    }
}
