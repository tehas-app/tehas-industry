//! The public addresses that the workshop answers itself: the ones the
//! program passes on as it stands in front of them on the people's sites (its
//! design, section 2.5; [`passes`]), and the ones of the annexes and the
//! senders, on their own port ([`asked_with_a_key`]). Each is answered here,
//! by the site and the path alone ([`App::answered`]): no page, no sign-in and
//! no session of a browser stands on this way.

use super::*;

/// Whether the call `method` of `path` on `site` is one of the public
/// routes the program passes on: a factory's host bridge, which is for
/// everybody (`docs/contract.md`, "What is public"). It reads no cookie.
fn passes(site: &Site, method: &Method, path: &str) -> bool {
    matches!(site, Site::Factory(_)) && *method == Method::GET && path.starts_with("/host/")
}

/// Whether the call `method` of `path` on `site` is one that a program asks
/// with a key of its own: an annex's door on the landing site, and the
/// senders' messages on the chat's. This is the whole list of what the port
/// for the annexes and the senders answers, and each checks its key. None
/// reads a cookie, so whatever wants a person signed in to the workshop is not
/// among them.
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
    /// The answer of `req`, a call the program passes on. None when its `Host`
    /// and its path name none of the routes above: nothing else is asked then.
    pub(crate) async fn passed_on(self: Arc<Self>, req: AxumRequest) -> Option<Response<Out>> {
        self.if_listed(passes, req).await
    }

    /// The answer of `req`, a call on the port for the annexes and the
    /// senders, as [`App::passed_on`] gives one: with nobody taken for
    /// millwright, and None when it is not one of theirs.
    pub(crate) async fn keyed(self: Arc<Self>, req: AxumRequest) -> Option<Response<Out>> {
        self.if_listed(asked_with_a_key, req).await
    }

    /// Who asks `req` with a good key, by the same site, list and keys as
    /// [`App::keyed`]'s answer. None for anything else.
    pub(crate) fn asks<'a>(&'a self, req: &'a AxumRequest) -> Option<Asks<'a>> {
        let host = req.headers().get(header::HOST)?.to_str().ok()?;
        let path = req.uri().path();
        if !asked_with_a_key(&self.site_of(host)?, req.method(), path) {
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
        let site = self.site_of(host)?;
        if !listed(&site, req.method(), req.uri().path()) {
            return None;
        }
        // In a box: an annex's route is large, and a connection keeps room for the
        // largest of its calls as long as it is open.
        Some(Box::pin(self.answered(site, req)).await)
    }

    /// The answer of `req`, a call of one of the two lists above, on `site`.
    /// Each of them asks for its own key or for none, so nothing is asked here
    /// but whether the path is a plain one.
    async fn answered(self: Arc<Self>, site: Site, req: AxumRequest) -> Response<Out> {
        #[cfg(test)]
        lock(&self.heard).push(req.headers().keys().map(ToString::to_string).collect());
        let path = req.uri().path().to_owned();
        let method = req.method().clone();
        if !plain_path(&path) {
            return error(StatusCode::BAD_REQUEST, "the path is not a plain one");
        }
        let answer = match (&site, site::segments(&path).as_slice()) {
            (Site::Factory(f), _) => self.factory_site(f, &method, &path),
            (Site::Industry, _) => self.obeya_route(&method, &path, req).await,
            (Site::Chat, ["api", f, "messages"]) => self.post_message(f, req).await,
            (Site::Chat, ["api", f, "messages", id]) => self.message_answer(f, id, &req),
            (Site::Chat | Site::Host(_) | Site::AnnexView(_), _) => not_found(),
        };
        match call_path(&path) {
            true => as_problem(answer),
            false => answer,
        }
    }
}

#[cfg(test)]
mod tests {
    use workshop_sync::Store;

    use super::*;

    /// A session that hears nothing.
    struct Still;

    impl workshop_sessions::Sink for Still {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// Each kind of call on both lists is answered: an annex's door with no key, a
    /// sender's message with none and with a good one, and its answer with a good
    /// one. An open connection keeps little room for one.
    #[tokio::test]
    async fn each_kind_of_call_is_answered() {
        let dir = testing::TestDir::new("passed-on-alone");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let tab: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), tab)]);
        let origin = "http://industry.example.org".to_owned();
        app.sign_in_with(Sites::new(origin).with_factories(["acme-web".to_owned()]));
        app.senders_with(vec![Sender {
            name: "ci".to_owned(),
            key: redact::Secret::new("5ecre7"),
            factories: ["acme-web".to_owned()].into(),
        }]);
        let (site, landing, chat) = (
            "acme-web.example.org",
            "industry.example.org",
            "chat.example.org",
        );
        let messages = "/api/acme-web/messages";
        let sent = r#"{"text":"The build is green."}"#;
        for (passed, method, host, path, key, body, status) in [
            (true, "GET", site, "/host/bridge.json", "", "", 200),
            (true, "GET", site, "/host/ticket/x", "", "", 404),
            (true, "GET", site, "/host/%2e%2e/x", "", "", 400),
            (false, "GET", landing, "/annex/obeya/serves", "", "", 401),
            (false, "POST", chat, messages, "", sent, 401),
            (false, "POST", chat, messages, "5ecre7", sent, 202),
            (
                false,
                "GET",
                chat,
                "/api/acme-web/messages/1",
                "5ecre7",
                "",
                200,
            ),
        ] {
            let req = Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, host)
                .header(header::AUTHORIZATION, format!("Bearer {key}"))
                .body(axum::body::Body::from(body))
                .unwrap();
            let app = Arc::clone(&app);
            let answer = match passed {
                true => app.passed_on(req).await,
                false => app.keyed(req).await,
            };
            let got = answer.map(|a| a.status().as_u16());
            assert_eq!(got, Some(status), "{method} {path}");
        }
        let nothing = AxumRequest::new(axum::body::Body::empty());
        assert!(size_of_val(&app.keyed(nothing)) < 2048);
    }

    /// A site where people sign in goes by its whole name, under the suffix of
    /// the settings. A factory's own site holds no session, and goes by any.
    #[test]
    fn a_site_with_a_session_goes_by_its_whole_name() {
        let dir = testing::TestDir::new("passed-on-names");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let tab: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), tab)]);
        let origin = "http://industry.example.org".to_owned();
        app.sign_in_with(Sites::new(origin).with_factories(["acme-web".to_owned()]));
        for (name, own, elsewhere) in [
            ("industry", true, false),
            ("chat", true, false),
            ("acme-web", true, true),
        ] {
            let is = |suffix: &str| app.site_of(&format!("{name}.{suffix}")).is_some();
            assert_eq!(
                (is("example.org"), is("example.net")),
                (own, elsewhere),
                "{name}"
            );
        }
    }

    /// Without its sites a workshop answers on no name, not even one that it
    /// would know with them.
    #[test]
    fn a_workshop_without_its_sites_answers_on_no_name() {
        let dir = testing::TestDir::new("passed-on-no-sites");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let tab: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), tab)]);
        let names = [
            "industry.example.org",
            "chat.example.org",
            "acme-web.example.org",
        ];
        assert!(names.iter().all(|name| app.site_of(name).is_none()));
        app.sign_in_with(Sites::new("http://industry.example.org".to_owned()));
        assert!(names.iter().all(|name| app.site_of(name).is_some()));
    }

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
