//! The laws of what the workshop's chat writes on a public repository while
//! the workshop also holds a private one: it reads there and sets marks of
//! industry's own, and nothing else goes out. Client a is the factory
//! acme-web, c the workshop's row of acme/web, d its row of the component
//! acme/parts and e its row of beta/web.

use super::mint_laws::{
    Goes, adapter_v2, add_factory, forwarded, github, industry_toml, own_project, request_v2,
    send_as, shipped_api, show, start_shipped_saying,
};
use super::rows_laws::{Placed, place};
use super::*;
use port_site::entry::SHIPPED_LIST;
use queue::ticket::{self, NEEDS_PERSON, PAUSE, READY};

const WEB: Placed = ("c", "workshop", "0000beef", "acme/web");
const PARTS: Placed = ("d", "workshop", "0000feed", "acme/parts");
const BETA: Placed = ("e", "workshop", "0000cafe", "beta/web");

/// What the code host says of the repositories of a law: the ones it calls
/// public, the ones it calls private, and whether its answer to a mint
/// carries it. It says nothing of any other.
struct Says {
    public: &'static [&'static str],
    private: &'static [&'static str],
    minted: bool,
}

impl Says {
    fn of(&self, repo: &str) -> Option<bool> {
        if self.public.contains(&repo) {
            return Some(false);
        }
        self.private.contains(&repo).then_some(true)
    }
}

/// Obeya's own repository, which the workshop has a row of.
fn annex() -> &'static str {
    use settings::view::annex;
    annex::spec(annex::NAME).expect("the annex").repo
}

/// The fake of the mint laws, with what `says` has of each repository.
fn code_host(says: Says) -> super::Script {
    let super::Script::Route(plain) = github(Goes::Minted) else {
        panic!("the fake answers by a route");
    };
    // The fake's App stands on acme and beta alone: Obeya's repository is
    // asked of it as one of acme's.
    let (_, annex_name) = annex().split_once('/').unwrap();
    super::Script::Route(Arc::new(move |got: &Got| {
        let mut to_fake = got.clone();
        to_fake.target = got.target.replace(annex(), "acme/depot");
        let mut answer = plain(&to_fake);
        let api = own_project();
        let root = api.strip_suffix("acme/web").unwrap();
        let asked = got.target.strip_prefix(root).unwrap_or_default();
        if got.method == "GET" && asked.split('/').count() == 2 && !asked.contains('?') {
            match says.of(asked) {
                Some(private) => {
                    let body = serde_json::json!({"full_name": asked, "private": private});
                    answer.2 = body.to_string().into_bytes();
                }
                None => answer.0 = 404,
            }
        }
        let Ok(mut body) = serde_json::from_slice::<serde_json::Value>(&answer.2) else {
            return answer;
        };
        if let Some(only) = body.pointer_mut("/repositories/0") {
            let mut repo = only["full_name"].as_str().unwrap().to_owned();
            if repo.ends_with(annex_name) {
                repo = annex().to_owned();
            }
            let only = only.as_object_mut().unwrap();
            only.remove("private");
            if let Some(private) = says.of(&repo).filter(|_| says.minted) {
                only.insert("private".to_owned(), private.into());
            }
            answer.2 = body.to_string().into_bytes();
        }
        answer
    }))
}

/// The settings of the laws: acme-web and beta-web on one workshop, and
/// `millwright` in acme-web's `millwright.env`.
fn both(conf: &std::path::Path, millwright: &str) {
    add_factory(conf, "beta-web", "beta/web");
    show(conf, &["acme-web", "beta-web"]);
    let at = conf.join("factories/acme-web/millwright.env");
    std::fs::write(at, format!("MW_FACTORY=acme-web\n{millwright}")).unwrap();
}

/// A gateway of those settings before a code host that says `says`.
async fn start(says: Says, millwright: &str) -> (Fake, Running) {
    start_with(code_host(says), millwright).await
}

/// The same before a code host of the script `host`.
async fn start_with(host: super::Script, millwright: &str) -> (Fake, Running) {
    let sup = fake("supplier", host).await;
    let run = start_shipped_saying(sup.addr, None, SHIPPED_LIST, None, &[], None, |conf| {
        both(conf, millwright)
    })
    .await;
    place(&run, &[WEB, PARTS, BETA]);
    (sup, run)
}

/// `method` on `path` of `repo` as the chat asks it, by the port's `port`.
fn chat(repo: &str, method: &str, path: &str, port: &str, body: &str) -> String {
    let own = own_project().replace("acme/web", repo);
    request_v2(
        method,
        "adapter",
        &format!("{}{own}{path}", shipped_api()),
        &format!("Tehas-Scope: agent\r\n{port}Content-Type: application/json\r\n"),
        body,
        FAR,
    )
}

fn port(method: &str) -> String {
    format!("Tehas-Port-Method: {method}\r\n")
}

/// Every write the chat's verbs and the plugin behind them send that is no
/// mark, and writes that are none of its own.
fn writes(repo: &str) -> Vec<String> {
    let text = r#"{"body":"words"}"#;
    let mark = r#"{"labels":["urgent"]}"#;
    let to = |method, path, name: &str, body| chat(repo, method, path, &port(name), body);
    vec![
        to(
            "POST",
            "/issues",
            "blueprint-writes.open",
            r#"{"title":"t"}"#,
        ),
        to("POST", "/issues", "ticket-writes.file", r#"{"title":"t"}"#),
        to(
            "POST",
            "/issues/7/comments",
            "blueprint-writes.comment",
            text,
        ),
        to("PATCH", "/issues/7", "blueprint-writes.edit", text),
        to(
            "PATCH",
            "/issues/7",
            "ticket-writes.close",
            r#"{"state":"closed"}"#,
        ),
        to(
            "POST",
            "/labels",
            "ticket-writes.ensure-mark",
            r#"{"name":"urgent"}"#,
        ),
        // A mark's request by another method of the ports, by none, and by
        // a word that is no method.
        to("POST", "/issues/7/labels", "ticket-writes.note", mark),
        chat(repo, "POST", "/issues/7/labels", "", mark),
        to("POST", "/issues/7/labels", "mark", mark),
        // A mark's method on another request.
        to("POST", "/issues/7/comments", "ticket-writes.mark", text),
    ]
}

/// The requests that went out to the code host and are no read.
fn written(sup: &Fake) -> usize {
    forwarded(sup).iter().filter(|g| g.method != "GET").count()
}

/// Each of [`writes`] on `repo` by the row `letter` is refused as a word the
/// adapter host reads as a plain no, and none of them goes out.
async fn shut(sup: &Fake, run: &Running, letter: &str, repo: &str, why: &str) {
    for ask in writes(repo) {
        let got = send_as(run, letter, &ask).await;
        assert_eq!(status_of(&got), 403, "{why}: {ask}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some("scope"),
            "{why}: {got}"
        );
    }
    assert_eq!(written(sup), 0, "{why}: a write went out");
}

/// A comment on `repo` by the row `letter` goes out.
async fn open(run: &Running, letter: &str, repo: &str, why: &str) {
    let ask = chat(
        repo,
        "POST",
        "/issues/7/comments",
        &port("blueprint-writes.comment"),
        r#"{"body":"words"}"#,
    );
    let got = send_as(run, letter, &ask).await;
    assert_eq!(status_of(&got), 200, "{why}: {got}");
}

/// A public project beside a private project, a private backlog or a private
/// component: each is enough, and the chat reads the public one still. The
/// record's line names the cause.
#[tokio::test]
async fn a_public_repository_beside_a_private_one_takes_no_text() {
    for (private, public, millwright) in [
        (
            &["beta/web"][..],
            &["acme/web", "acme/backlog"][..],
            "MW_BACKLOG=acme/backlog\n",
        ),
        (
            &["acme/backlog"],
            &["acme/web", "beta/web"],
            "MW_BACKLOG=acme/backlog\n",
        ),
        (
            &["acme/parts"],
            &["acme/web", "beta/web"],
            "MW_COMPONENTS=parts=acme/parts\n",
        ),
    ] {
        let says = Says {
            public,
            private,
            minted: true,
        };
        let (sup, run) = start(says, millwright).await;
        shut(&sup, &run, "c", "acme/web", &format!("{private:?}")).await;
        let causes = lines(&run.records, 1).await;
        assert!(format!("{causes:?}").contains("public-text"), "{causes:?}");
        let issues = format!("{}{}/issues", shipped_api(), own_project());
        for word in ["agent", "read"] {
            let got = send_as(&run, "c", &adapter_v2(&issues, word, FAR)).await;
            assert_eq!(status_of(&got), 200, "a read by {word}: {got}");
        }
    }
}

/// A component's repository that is public is held as a project is.
#[tokio::test]
async fn a_public_component_beside_a_private_project_takes_no_text() {
    let says = Says {
        public: &["acme/parts", "beta/web"],
        private: &["acme/web"],
        minted: true,
    };
    let (sup, run) = start(says, "MW_COMPONENTS=parts=acme/parts\n").await;
    shut(&sup, &run, "d", "acme/parts", "a component").await;
    open(&run, "c", "acme/web", "the private project").await;
}

/// Where no repository of the workshop is private, and on a private one
/// beside a public one, the chat writes as ever: each write of the list goes
/// out.
#[tokio::test]
async fn with_no_private_one_or_on_a_private_one_the_chat_writes() {
    let public = Says {
        public: &["acme/web", "beta/web"],
        private: &[],
        minted: true,
    };
    let private = Says {
        public: &["beta/web"],
        private: &["acme/web"],
        minted: true,
    };
    for (says, why) in [(public, "all public"), (private, "the private one")] {
        let (sup, run) = start(says, "").await;
        for ask in writes("acme/web") {
            let got = send_as(&run, "c", &ask).await;
            assert_eq!(status_of(&got), 200, "{why}: {ask}: {got}");
        }
        assert_eq!(written(&sup), writes("acme/web").len(), "{why}");
    }
}

/// Marks of industry's own go on and come off where text is shut: tehas's
/// labels, industry's, the four severities and the components the settings
/// name. A name that is none of them does not, beside one that is or alone,
/// and neither does a body or a path of another shape.
#[tokio::test]
async fn only_marks_of_ours_go_on_and_come_off_a_shut_repository() {
    let says = Says {
        public: &["acme/web"],
        private: &["beta/web"],
        minted: true,
    };
    let (sup, run) = start(says, "MW_COMPONENTS=\"web=acme/web host=-\"\n").await;
    let ours = [
        READY,
        PAUSE,
        NEEDS_PERSON,
        "epic",
        "om",
        "bug",
        "urgent",
        "security",
        "untriaged",
        "from:millwright",
        "severity:high",
        "component:web",
        "component:host",
    ];
    let put =
        |name: &str, body: &str| chat("acme/web", "POST", "/issues/7/labels", &port(name), body);
    let off = |name: &str, label: &str| {
        let label = label.replace(':', "%3A").replace(' ', "%20");
        chat(
            "acme/web",
            "DELETE",
            &format!("/issues/7/labels/{label}"),
            &port(name),
            "",
        )
    };
    let mut went = 0;
    for label in ours {
        let body = serde_json::json!({"labels": [label]}).to_string();
        for ask in [
            put("ticket-writes.mark", &body),
            put("code-host-writes.mark-change", &body),
            put("code_host_writes.mark_change", &body),
            off("ticket-writes.unmark", label),
            off("code-host-writes.unmark-change", label),
        ] {
            let got = send_as(&run, "c", &ask).await;
            assert_eq!(status_of(&got), 200, "{label}: {ask}: {got}");
            went += 1;
        }
    }
    assert_eq!(written(&sup), went, "each mark went out once");
    let sent = forwarded(&sup);
    let sent = sent.iter().find(|g| g.method == "POST").expect("a mark");
    assert_eq!(
        sent.body,
        format!(r#"{{"labels":["{}"]}}"#, READY).as_bytes(),
        "as it came"
    );
    let mut no = Vec::new();
    for label in [
        "some words",
        &format!("{}-words", READY),
        &format!("{}some-words", ticket::PHASE),
        "severity:words",
        "om:words",
        "component:words",
        "component:",
        "Urgent",
        "urgent ",
    ] {
        no.push(put(
            "ticket-writes.mark",
            &serde_json::json!({"labels": [label]}).to_string(),
        ));
        no.push(put(
            "ticket-writes.mark",
            &serde_json::json!({"labels": ["bug", label]}).to_string(),
        ));
        no.push(off("ticket-writes.unmark", label));
    }
    for body in [
        "",
        "{}",
        "[]",
        r#"["bug"]"#,
        r#"{"labels":[]}"#,
        r#"{"labels":"bug"}"#,
        r#"{"labels":[{"name":"bug"}]}"#,
        r#"{"labels":["bug"],"body":"words"}"#,
        r#"{"labels":["words"],"labels":["bug"]}"#,
    ] {
        no.push(put("ticket-writes.mark", body));
    }
    no.push(chat(
        "acme/web",
        "DELETE",
        "/issues/7/labels/bug",
        &port("ticket-writes.mark"),
        "",
    ));
    no.push(chat(
        "acme/web",
        "DELETE",
        "/issues/7/labels/bug",
        &port("ticket-writes.unmark"),
        "words",
    ));
    // A query on a mark, and a number that is none.
    for path in [
        "/issues/7/labels?words=words",
        "/issues/words/labels",
        "/issues/7a/labels",
    ] {
        let body = r#"{"labels":["bug"]}"#;
        no.push(chat(
            "acme/web",
            "POST",
            path,
            &port("ticket-writes.mark"),
            body,
        ));
        let off = path.replacen("/labels", "/labels/bug", 1);
        no.push(chat(
            "acme/web",
            "DELETE",
            &off,
            &port("ticket-writes.unmark"),
            "",
        ));
    }
    no.push(chat(
        "acme/web",
        "DELETE",
        "/issues/7/labels",
        &port("ticket-writes.unmark"),
        "",
    ));
    for ask in no {
        let got = send_as(&run, "c", &ask).await;
        assert_eq!(status_of(&got), 403, "{ask}: {got}");
    }
    assert_eq!(written(&sup), went, "no other name went out");
}

/// What the code host does not say of the repository written to counts as
/// public, and what it does not say of another counts as private.
#[tokio::test]
async fn what_is_not_said_is_public_here_and_private_elsewhere() {
    for minted in [true, false] {
        let target = Says {
            public: &[],
            private: &["beta/web"],
            minted,
        };
        let (sup, run) = start(target, "").await;
        shut(&sup, &run, "c", "acme/web", "the target is not said").await;
        let other = Says {
            public: &["acme/web"],
            private: &[],
            minted,
        };
        let (sup, run) = start(other, "").await;
        shut(&sup, &run, "c", "acme/web", "the other is not said").await;
    }
}

/// An answer that is not `200` says nothing, whatever its body holds.
#[tokio::test]
async fn an_answer_that_is_not_200_says_nothing() {
    for status in [203, 301, 403, 500] {
        let super::Script::Route(plain) = code_host(Says {
            public: &["acme/web", "beta/web"],
            private: &[],
            minted: false,
        }) else {
            panic!("the fake answers by a route");
        };
        let host = super::Script::Route(Arc::new(move |got: &Got| {
            let mut answer = plain(got);
            if got.method == "GET" && got.target.ends_with("/beta/web") {
                answer.0 = status;
            }
            answer
        }));
        let (sup, run) = start_with(host, "").await;
        shut(&sup, &run, "c", "acme/web", &status.to_string()).await;
    }
}

/// Where the answer to the mint does not say it, the gateway asks for the
/// repository itself, and asks each once for all the writes that follow.
#[tokio::test]
async fn the_repository_is_asked_where_the_mint_does_not_say() {
    for (minted, asks) in [(true, 1), (false, 2)] {
        let says = Says {
            public: &["acme/web", "beta/web"],
            private: &[],
            minted,
        };
        let (sup, run) = start(says, "").await;
        for _ in 0..3 {
            open(&run, "c", "acme/web", "all public").await;
        }
        let reads = forwarded(&sup).len() - written(&sup);
        assert_eq!(reads, asks, "the mint says it: {minted}");
        let says = Says {
            public: &["beta/web"],
            private: &["acme/web"],
            minted,
        };
        let (_sup, run) = start(says, "").await;
        open(&run, "c", "acme/web", "the private one").await;
    }
}

/// `millwright.env` of a shape that does not read may name a private one.
#[tokio::test]
async fn a_millwright_env_that_does_not_read_counts_as_private() {
    let says = Says {
        public: &["acme/web", "beta/web"],
        private: &[],
        minted: true,
    };
    let (sup, run) = start(says, "MW_BACKLOG=backlog\n").await;
    shut(&sup, &run, "c", "acme/web", "a value of another shape").await;
}

/// `[workshop] public_text = true` lifts it while the gateway runs, and
/// taken out it holds again; `false` is as good as none.
#[tokio::test]
async fn the_setting_lifts_it_and_goes_with_its_line() {
    let says = Says {
        public: &["acme/web"],
        private: &["beta/web"],
        minted: true,
    };
    let (sup, run) = start(says, "").await;
    let toml = industry_toml(&run.dir.join("settings"));
    let plain = std::fs::read_to_string(&toml).unwrap();
    let with = |line: &str| {
        let text = plain.replacen("\n[workshop]\n", &format!("\n[workshop]\n{line}"), 1);
        std::fs::write(&toml, text).unwrap();
    };
    shut(&sup, &run, "c", "acme/web", "no line").await;
    with("public_text = false\n");
    shut(&sup, &run, "c", "acme/web", "false").await;
    with("public_text = true\n");
    open(&run, "c", "acme/web", "true").await;
    sup.got.lock().unwrap().clear();
    with("");
    shut(&sup, &run, "c", "acme/web", "taken out").await;
}

/// The factory's own runs, the workshop's own writes and a person's press go
/// out on the same public repository.
#[tokio::test]
async fn others_than_the_chat_write_as_ever() {
    let says = Says {
        public: &["acme/web"],
        private: &["beta/web"],
        minted: true,
    };
    let (_sup, run) = start(says, "").await;
    let comment = chat(
        "acme/web",
        "POST",
        "/issues/7/comments",
        &port("ticket-writes.apply"),
        r#"{"body":"words"}"#,
    );
    let full = comment.replace("Tehas-Scope: agent", "Tehas-Scope: full");
    for letter in ["a", "c"] {
        let got = send_as(&run, letter, &full).await;
        assert_eq!(status_of(&got), 200, "{letter}: {got}");
    }
    let press = comment.replace("/v2/adapter/", "/v2/person/").replace(
        "Tehas-Scope: agent",
        &format!("Authorization: {PERSON_TOKEN}"),
    );
    let got = send_as(&run, "c", &press).await;
    assert_eq!(status_of(&got), 200, "a person: {got}");
}

/// Obeya's own repository is held as any other where the chat writes to it,
/// and is none of those that hold another: what is not said of it shuts no
/// public one.
#[tokio::test]
async fn obeyas_repository_is_held_and_holds_no_other() {
    let obeya: Placed = ("e", "workshop", "0000cafe", annex());
    let to = |says: Says| async {
        let (sup, run) = start(says, "").await;
        place(&run, &[WEB, obeya]);
        (sup, run)
    };
    let all: &[&str] = Box::leak(Box::new(["acme/web", "beta/web", annex()]));
    let one: &[&str] = Box::leak(Box::new([annex()]));
    let both = &["acme/web", "beta/web"];
    let mixed = &["beta/web"];
    let says = |public, private| Says {
        public,
        private,
        minted: true,
    };
    for (public, why) in [(one, "it is public"), (&[][..], "it is not said")] {
        let (sup, run) = to(says(public, mixed)).await;
        shut(&sup, &run, "e", annex(), why).await;
    }
    for (public, private, why) in [
        (all, &[][..], "none is private"),
        (both, one, "it is private"),
    ] {
        let (_sup, run) = to(says(public, private)).await;
        open(&run, "e", annex(), why).await;
    }
    for (private, why) in [(one, "it is private"), (&[][..], "it is not said")] {
        let (_sup, run) = to(says(both, private)).await;
        open(&run, "c", "acme/web", why).await;
    }
}

/// The chat changes and deletes no comment, on a private repository and with
/// `[workshop] public_text` too, however the path is spelled: it is refused
/// before a token is minted, and the record's line names the cause. A comment
/// on code and a review are held so too, a new comment on code with them. It reads
/// a comment, writes a new one and edits an issue, and the factory's own runs
/// change a comment.
#[tokio::test]
async fn the_chat_changes_and_deletes_no_comment() {
    let says = Says {
        public: &["acme/web"],
        private: &["acme/parts", "beta/web"],
        minted: true,
    };
    let (sup, run) = start(says, "MW_COMPONENTS=parts=acme/parts\n").await;
    let toml = industry_toml(&run.dir.join("settings"));
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replacen("\n[workshop]\n", "\n[workshop]\npublic_text = true\n", 1);
    std::fs::write(&toml, text).unwrap();
    let edits = port("blueprint-writes.edit_comment");
    let ask = |repo: &str, method: &str, path: &str| {
        chat(repo, method, path, &edits, r#"{"body":"words"}"#)
    };
    let mut asked = 0;
    for (letter, repo) in [("c", "acme/web"), ("d", "acme/parts")] {
        for (method, path) in [
            ("PATCH", "/issues/comments/9"),
            ("DELETE", "/issues/comments/9"),
            ("PATCH", "/Issues/Comments/9"),
            ("DELETE", "/issues/%63omments/9"),
            ("PATCH", "/%49ssues/comments/9"),
            ("POST", "/issues/comments/9/reactions"),
            ("PUT", "/issues/comments/9/words"),
            ("PATCH", "/comments/9"),
            ("DELETE", "/Comments/9"),
            ("POST", "/%63omments/9/reactions"),
            ("POST", "/commits/0a1b2c/comments"),
            ("POST", "/Commits/0a1b2c/%43omments"),
            ("POST", "/commits/heads/main/comments"),
            ("PATCH", "/pulls/comments/9"),
            ("DELETE", "/pulls/%63omments/9"),
            ("POST", "/Pulls/Comments/9/replies"),
            ("POST", "/pulls/comments/9/reactions"),
            ("POST", "/pulls/7/comments"),
            ("POST", "/pulls/7/reviews"),
            ("PUT", "/pulls/7/reviews/9"),
            ("DELETE", "/pulls/7/Reviews/9"),
            ("PUT", "/%70ulls/7/reviews/9/dismissals"),
            ("POST", "/pulls/7/reviews/9/events"),
        ] {
            let got = send_as(&run, letter, &ask(repo, method, path)).await;
            assert_eq!(status_of(&got), 403, "{method} {path}: {got}");
            assert!(
                got.contains("changes and deletes no comment"),
                "{letter} {method} {path}: {got}"
            );
            assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("scope"), "{got}");
            asked += 1;
        }
    }
    assert!(sup.got.lock().unwrap().is_empty(), "no mint and no write");
    let seen = lines(&run.records, asked).await;
    for (line, text) in &seen {
        assert_eq!(line.cause.as_deref(), Some("comment"), "{text}");
    }
    // An encoded slash breaks the path rules, for a read too.
    for method in ["POST", "GET"] {
        let slash = ask("acme/web", method, "/commits/heads%2Fmain/comments");
        let got = send_as(&run, "c", &slash).await;
        assert_eq!(status_of(&got), 400, "{method}: {got}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing was sent");
    for (letter, repo) in [("c", "acme/web"), ("d", "acme/parts")] {
        for (method, path) in [
            ("GET", "/issues/comments/9"),
            ("GET", "/comments/9"),
            ("GET", "/commits/0a1b2c/comments"),
            ("GET", "/commits/heads/main/comments"),
            ("GET", "/commits/heads/comments/words"),
            ("GET", "/pulls/7/comments"),
            ("GET", "/pulls/7/reviews"),
            ("GET", "/pulls/7/reviews/9"),
            ("POST", "/issues/7/comments"),
            ("PATCH", "/issues/7"),
        ] {
            let got = send_as(&run, letter, &ask(repo, method, path)).await;
            assert_eq!(status_of(&got), 200, "{method} {path}: {got}");
        }
    }
    let full = ask("acme/web", "PATCH", "/issues/comments/9")
        .replace("Tehas-Scope: agent", "Tehas-Scope: full");
    let got = send_as(&run, "a", &full).await;
    assert_eq!(status_of(&got), 200, "the factory: {got}");
}

/// The record's line of a write of the chat says where the gateway has from
/// whether the repository is public: the mint's answer, a question of its
/// own, or nowhere. A read's line says nothing of it, and no line names
/// another repository.
#[tokio::test]
async fn the_record_says_where_the_visibility_came_from() {
    for (public, minted, word) in [
        (&["acme/web"][..], true, "mint"),
        (&["acme/web"], false, "asked"),
        (&[], false, "unknown"),
    ] {
        let private = &["beta/web"];
        let (sup, run) = start(
            Says {
                public,
                private,
                minted,
            },
            "",
        )
        .await;
        shut(&sup, &run, "c", "acme/web", word).await;
        let writes = writes("acme/web").len();
        let issues = format!("{}{}/issues", shipped_api(), own_project());
        send_as(&run, "c", &adapter_v2(&issues, "agent", FAR)).await;
        let seen = lines(&run.records, writes + 1).await;
        for (i, (line, text)) in seen.iter().enumerate() {
            let said = (i < writes).then_some(word);
            assert_eq!(line.visibility.as_deref(), said, "{text}");
            assert!(!text.contains("beta"), "{text}");
        }
    }
}
