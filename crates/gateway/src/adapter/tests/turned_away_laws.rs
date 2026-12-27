//! The laws of a kept token that GitHub turns away
//! (tehas-app/tehas-industry#3124): a `401` to a request that carried it
//! forgets that token and no other, so the next request mints anew. Every
//! other refusal keeps it, nothing is sent a second time, and a supplier
//! that takes no token at all is not minted for at every request. The fake
//! is the minting one ([`github`]), which hears each forwarded request
//! before it answers.

use std::sync::atomic::{AtomicBool, Ordering};

use super::mint_laws::{
    API, Goes, MINTED, adapter_v2, app, as_app, forwarded, github, holds_no_secret,
    key_went_nowhere, mints, send_as, start_minting, user_path, written,
};
use super::*;
use crate::adapter::app::installation_path;

/// The table's `read` and `session` lists whole.
const READS: &str = "contents:read issues:read pull_requests:read";
const WRITES: &str = "contents:write issues:read pull_requests:write";

/// What the fake answers a forwarded request with, when it is not the
/// supplier's `200`: a status, and one more header.
type Says = dyn Fn(&Got) -> Option<(u16, Option<(&'static str, String)>)> + Send + Sync;

/// The minting fake whose supplier answers as `says` does, and whose mints
/// take `mint` long.
async fn refusing(mint: Duration, says: Arc<Says>) -> Fake {
    let Script::Route(github) = github(Goes::Minted) else {
        unreachable!("the minting fake routes")
    };
    let route = move |got: &Got| {
        if as_app(got) {
            let (status, headers, body, _) = github(got);
            let late = if got.method == "POST" {
                mint
            } else {
                Duration::ZERO
            };
            return (status, headers, body, late);
        }
        let Some((status, more)) = says(got) else {
            return github(got);
        };
        let mut headers = vec![
            ("content-type", "application/json".to_owned()),
            ("x-github-request-id", "AWAY:1".to_owned()),
        ];
        headers.extend(more);
        let body = b"{\"message\":\"Bad credentials\"}".to_vec();
        (status, headers, body, Duration::ZERO)
    };
    fake("supplier", Script::Route(Arc::new(route))).await
}

/// GitHub takes every token but the `n`th it minted.
fn all_but(n: usize) -> Arc<Says> {
    let gone = minted(n);
    Arc::new(move |got| (got.header("authorization") == Some(&gone)).then_some((401, None)))
}

/// The `Authorization` of the `n`th token the fake mints.
fn minted(n: usize) -> Vec<u8> {
    format!("Bearer {MINTED}{n}").into_bytes()
}

/// The tokens the forwarded requests carried, in order.
fn carried(sup: &Fake) -> Vec<Vec<u8>> {
    let auth = |g: &Got| g.header("authorization").map(<[u8]>::to_vec);
    forwarded(sup).iter().filter_map(auth).collect()
}

/// A request of the factory on its issues, its bound `permissions`.
fn issues(method: &str, repo: &str, permissions: &str, body: &str) -> String {
    let path = installation_path(repo)
        .unwrap()
        .replace("/installation", "/issues");
    let extra = format!("Tehas-Permissions: {permissions}\r\n");
    request(
        method,
        "adapter",
        &format!("{API}{path}"),
        &extra,
        body,
        FAR,
    )
}

fn read() -> String {
    issues("GET", "acme/web", READS, "")
}

#[tokio::test]
async fn a_token_github_turns_away_is_forgotten_and_the_next_request_mints_anew() {
    // A plain read, and a call whose answer would ride on as a stream.
    let streamed = read().replace("issues.list", "sink.download");
    for text in [read(), streamed] {
        let sup = refusing(Duration::ZERO, all_but(1)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 401, "GitHub's answer goes back: {got}");
        assert_eq!(body_of(&got), "{\"message\":\"Bad credentials\"}");
        assert_eq!(carried(&sup), [minted(1)], "and is not asked again");
        for _ in 0..2 {
            let got = send_a(&run, &text).await;
            assert_eq!(status_of(&got), 200, "{got}");
        }
        assert_eq!(carried(&sup), [minted(1), minted(2), minted(2)]);
        assert_eq!(mints(&sup).len(), 2, "one new token, which is kept");
        let seen = lines(&run.records, 3).await;
        assert_eq!(seen[0].0.status, 401);
        assert_eq!(seen[0].0.supplier_request_id.as_deref(), Some("AWAY:1"));
        holds_no_secret("the answer", &got, true);
        holds_no_secret("the records' folder", &written(&run), true);
        key_went_nowhere(&sup, &run);
    }
}

/// The token is turned away by the head of the answer: an answer that then
/// cannot be handed on leaves it forgotten all the same.
#[tokio::test]
async fn a_401_whose_body_cannot_be_read_forgets_the_token_too() {
    let gone = minted(1);
    let says = move |got: &Got| {
        (got.header("authorization") == Some(&gone))
            .then(|| (401, Some(("content-encoding", "br".to_owned()))))
    };
    let sup = refusing(Duration::ZERO, Arc::new(says)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &read()).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("encoding"));
    let got = send_a(&run, &read()).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(carried(&sup), [minted(1), minted(2)]);
}

#[tokio::test]
async fn a_refusal_of_another_kind_keeps_the_token() {
    for status in [400, 403, 404, 422, 429, 500, 502, 503] {
        let says = move |_: &Got| Some((status, None));
        let sup = refusing(Duration::ZERO, Arc::new(says)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        for _ in 0..2 {
            let got = send_a(&run, &read()).await;
            assert_eq!(status_of(&got), status, "{got}");
        }
        assert_eq!(carried(&sup), [minted(1), minted(1)], "{status}");
        assert_eq!(mints(&sup).len(), 1, "{status} keeps the token");
    }
}

#[tokio::test]
async fn a_write_that_is_turned_away_is_not_sent_a_second_time() {
    let sup = refusing(Duration::ZERO, all_but(1)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let write = |title: &str| {
        let body = format!("{{\"title\":\"{title}\"}}");
        issues("POST", "acme/web", WRITES, &body)
    };
    let got = send_a(&run, &write("first")).await;
    assert_eq!(status_of(&got), 401, "{got}");
    let sent = |sup: &Fake| -> Vec<Vec<u8>> {
        let posts = forwarded(sup).into_iter().filter(|g| g.method == "POST");
        posts.map(|g| g.body).collect()
    };
    assert_eq!(sent(&sup), [b"{\"title\":\"first\"}".to_vec()]);
    // Nor with the next request, which is another write, on a new token.
    let got = send_a(&run, &write("second")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(
        sent(&sup),
        [
            b"{\"title\":\"first\"}".to_vec(),
            b"{\"title\":\"second\"}".to_vec()
        ]
    );
    assert_eq!(carried(&sup), [minted(1), minted(2)]);
}

/// The other scope of the factory and the other factory keep theirs, and a
/// person's own token that GitHub turns away is no minted one.
#[tokio::test]
async fn a_401_forgets_the_token_it_answers_and_no_other() {
    let gone = minted(1);
    let says = move |got: &Got| {
        let person = got.header("authorization") == Some(PERSON_TOKEN.as_bytes());
        (person || got.header("authorization") == Some(&gone)).then_some((401, None))
    };
    let sup = refusing(Duration::ZERO, Arc::new(says)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let wide = issues("GET", "acme/web", WRITES, "");
    let beta = issues("GET", "beta/web", READS, "");
    // Kept first: the other scope's token would otherwise be the first one.
    let got = send_a(&run, &read()).await;
    assert_eq!(status_of(&got), 401, "{got}");
    for (letter, text) in [("a", &wide), ("b", &beta), ("a", &read())] {
        let got = send_as(&run, letter, text).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 4);
    let person = person_get(&format!("{API}{}", user_path()));
    let got = send_a(&run, &person).await;
    assert_eq!(status_of(&got), 401, "{got}");
    for (letter, text) in [("a", &wide), ("b", &beta), ("a", &read())] {
        let got = send_as(&run, letter, text).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 4, "each kept its own");
    assert_eq!(carried(&sup)[5..], [minted(2), minted(3), minted(4)]);
}

/// Each word of a factory's supervisor forgets its own token alone: all four
/// are kept when GitHub turns one away, and the other three stay.
#[tokio::test]
async fn a_401_to_a_supervisors_word_forgets_that_words_token_alone() {
    let words = ["session", "full", "cycle-lend", "cycle-issues"];
    let path = installation_path("acme/web").unwrap();
    let target = format!("{API}{}", path.replace("/installation", "/issues"));
    for away in [2, 3] {
        let (gone, turned) = (minted(away + 1), Arc::new(AtomicBool::new(false)));
        let now = Arc::clone(&turned);
        let says = move |got: &Got| {
            let hit = got.header("authorization") == Some(&gone);
            (hit && now.load(Ordering::SeqCst)).then_some((401, None))
        };
        let sup = refusing(Duration::ZERO, Arc::new(says)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let ask = async |word: &str| {
            let got = send_a(&run, &adapter_v2(&target, word, FAR)).await;
            status_of(&got)
        };
        for word in words {
            assert_eq!(ask(word).await, 200, "{word}");
        }
        turned.store(true, Ordering::SeqCst);
        assert_eq!(ask(words[away]).await, 401, "{}", words[away]);
        for word in words {
            assert_eq!(ask(word).await, 200, "{word} after {}", words[away]);
        }
        let mut want: Vec<Vec<u8>> = (1..=4).map(minted).collect();
        want[away] = minted(5);
        assert_eq!(carried(&sup)[5..], want, "{} alone is new", words[away]);
        assert_eq!(mints(&sup).len(), 5, "{}", words[away]);
    }
}

/// The requests that find no token together wait for one mint.
#[tokio::test]
async fn requests_that_come_together_after_a_401_make_one_mint() {
    let sup = refusing(Duration::from_secs(1), all_but(1)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &read()).await;
    assert_eq!(status_of(&got), 401, "{got}");
    let text = read();
    let (a, b, c) = tokio::join!(
        send_a(&run, &text),
        send_a(&run, &text),
        send_a(&run, &text)
    );
    for got in [a, b, c] {
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(carried(&sup), [minted(1), minted(2), minted(2), minted(2)]);
    assert_eq!(mints(&sup).len(), 2);
}

/// One new token a minute is the bound, whatever the requests are.
#[tokio::test]
async fn a_supplier_that_turns_every_token_away_is_not_minted_for_at_every_request() {
    let sup = refusing(Duration::ZERO, Arc::new(|_: &Got| Some((401, None)))).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for _ in 0..6 {
        let got = send_a(&run, &read()).await;
        assert_eq!(status_of(&got), 401, "{got}");
    }
    assert_eq!(mints(&sup).len(), 2, "the first, and one in its place");
    assert_eq!(forwarded(&sup).len(), 6, "each request is sent once");
}
