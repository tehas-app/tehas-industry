//! The recorder and the player: a recording holds no credential, plays back
//! with nothing sent, and keeps its hooks in their place.

use std::sync::Arc;

use crate::fake;
use tehas_ports::{Actor, Outcome, PersonKey, Scope, Secret, Unread};

use super::super::bridge::{Pass, blocking};
use super::super::replay::{Hook, Player, Recorder, Recording, SCRUBBED, scrub, scrub_shapes};
use super::super::site::{GitHub, Options};
use super::super::tokens::Tokens;
use super::{C, REPO, app, keyring, rig};

const FIXTURE: &str = "acme/web on the shared fake: the App installed as 77";

/// What the fixture asks: the factory's token and who a person is, with a
/// push between. The factory's own `me` reads its bot account, which the
/// shared fake does not hold: `ours.rs` plays it back.
fn questions(h: &Pass) -> tehas_ports::Got<Vec<String>> {
    let mut ours = h.identity(&Actor::Ours(Scope::Full))?;
    let token = ours.token(Scope::Full)?;
    h.hook(Hook::Push, || Ok(()))
        .map_err(|_| Outcome::Unread(Unread::Inconsistent))?;
    let person = h.identity(&Actor::Person(PersonKey::new("s1")))?.me()?;
    Ok(vec![
        token.secret.expose().to_owned(),
        person.login.as_str().to_owned(),
    ])
}

async fn recorded() -> (Recording, Vec<String>) {
    let recorder = Arc::new(Recorder::new());
    let r = rig(|o| o.record = Some(Arc::clone(&recorder)));
    r.keyring.person(
        PersonKey::new("s1"),
        fake::LOGIN,
        Secret::new(fake::USER_TOKEN),
    );
    let live = blocking(&r.site, C, questions)
        .await
        .expect("the live answers");
    (recorder.recording(FIXTURE), live)
}

fn player_site(recording: Recording) -> (Arc<GitHub>, Arc<Player>) {
    let player = Arc::new(Player::new(recording));
    let (keyring, _) = keyring();
    keyring.person(
        PersonKey::new("s1"),
        fake::LOGIN,
        Secret::new("gho_another"),
    );
    let mut options = Options::new("industry-test", REPO, keyring);
    options.app = Some(app());
    options.tokens = Arc::new(Tokens::new());
    options.play = Some(Arc::clone(&player));
    (GitHub::new(options).expect("a playing site"), player)
}

#[tokio::test]
async fn a_recording_holds_no_credential() {
    let (recording, live) = recorded().await;
    assert_eq!(live[0], fake::TOKEN);
    let text = serde_json::to_string_pretty(&recording).unwrap();
    for secret in [fake::TOKEN, fake::USER_TOKEN, "Bearer", "eyJ"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    assert!(text.contains(SCRUBBED), "{text}");
    let back: Recording = serde_json::from_str(&text).unwrap();
    assert_eq!(back, recording);
}

#[tokio::test]
async fn a_recording_plays_back_with_nothing_sent() {
    let (recording, live) = recorded().await;
    let steps = recording.steps.len();
    let (site, player) = player_site(recording);
    let played = blocking(&site, C, questions)
        .await
        .expect("the played answers");
    // The token itself was never kept.
    assert_eq!(played[0], SCRUBBED);
    assert_eq!(played[1..], live[1..]);
    assert!(player.misses().is_empty(), "{:?}", player.misses());
    assert_eq!(player.left(), 0, "of {steps} steps");
}

#[tokio::test]
async fn a_request_past_a_hook_not_reached_is_not_in_the_recording() {
    let (recording, _) = recorded().await;
    let (site, player) = player_site(recording);
    let skipped = blocking(&site, C, |h| {
        let mut ours = h.identity(&Actor::Ours(Scope::Full))?;
        ours.token(Scope::Full)?;
        // The push is skipped: the person's read is past it.
        let early = h.identity(&Actor::Person(PersonKey::new("s1")))?.me();
        h.hook(Hook::Push, || Ok(()))
            .map_err(|_| Outcome::Unread(Unread::Inconsistent))?;
        let late = h.identity(&Actor::Person(PersonKey::new("s1")))?.me();
        Ok((early.map(|_| ()), late.map(|a| a.login)))
    })
    .await
    .expect("the pass");
    assert_eq!(skipped.0, Err(Outcome::Unread(Unread::Inconsistent)));
    assert_eq!(
        skipped.1.expect("read after the push").as_str(),
        fake::LOGIN
    );
    assert_eq!(player.misses().len(), 1);
    assert_eq!(player.left(), 0);
}

#[test]
fn every_credential_is_scrubbed() {
    let table = [
        (
            r#"{"token":"v1.abc","expires_at":"2099-01-01T00:00:00Z"}"#,
            r#"{"token":"<scrubbed>","expires_at":"2099-01-01T00:00:00Z"}"#,
        ),
        (
            r#"{"access_token": "gho_x1", "token_type":"bearer"}"#,
            r#"{"access_token": "<scrubbed>", "token_type":"bearer"}"#,
        ),
        (
            r#"{"client_secret":"a\"b"}"#,
            r#"{"client_secret":"<scrubbed>"}"#,
        ),
        ("see ghs_AbC123 and ghp_x", "see <scrubbed> and <scrubbed>"),
        ("github_pat_11AA_bb here", "<scrubbed> here"),
        (
            "/login?access_token=abc&x=1",
            "/login?access_token=<scrubbed>&x=1",
        ),
        // A word that only holds a prefix is no token.
        ("theghs_word", "theghs_word"),
        (
            r#"{"tokens":3,"token":null}"#,
            r#"{"tokens":3,"token":null}"#,
        ),
    ];
    for (text, want) in table {
        assert_eq!(scrub(text, &[]), want, "{text}");
    }
    assert_eq!(
        scrub("a s3cret-value b", &["s3cret-value".to_owned()]),
        "a <scrubbed> b"
    );
}

/// An App's token that holds a JWT goes whole, bare in a text and where a
/// name or a scheme stands before it, and the full stop after it stays.
#[test]
fn an_app_token_with_a_jwt_in_it_is_scrubbed_whole() {
    let token = format!(
        "{}1234567_eyJ{}.eyJ{}.{}",
        redact::GITHUB_PREFIXES[3],
        "MadeUpHead0".repeat(3),
        "MadeUpClaims".repeat(3),
        "Made_Up-5ignature".repeat(3)
    );
    for around in ["see {} here", "see {}.", "{} and {}", "the token: {}"] {
        assert_eq!(
            scrub(&around.replace("{}", &token), &[]),
            around.replace("{}", SCRUBBED),
            "{around}"
        );
    }
}

/// The recordings take GitHub's prefixes from redact and keep their own
/// rule after them: any length goes, where redact's finder takes 16 or
/// more, and a token ends at `-`, where redact's runs on.
#[test]
fn github_tokens_are_scrubbed_by_redacts_prefixes_with_any_length() {
    for prefix in redact::GITHUB_PREFIXES {
        let short = format!("see {prefix}x1 here");
        assert!(redact::find(&short).is_empty(), "{short}");
        assert_eq!(scrub(&short, &[]), "see <scrubbed> here", "{short}");
        let long = format!("{prefix}{}-tail", "Ab1".repeat(8));
        assert_eq!(scrub(&long, &[]), "<scrubbed>-tail", "{long}");
    }
    let github = [redact::Shape::GithubToken, redact::Shape::GithubFineGrained];
    for sample in redact::secret_samples() {
        if github.contains(&sample.shape) {
            let kept = scrub(&sample.text, &[]);
            assert!(!kept.contains(&sample.value), "{kept}");
            assert!(kept.contains(SCRUBBED), "{kept}");
        }
    }
}

/// From G10 A4 (#2012) a recording takes redact's finder too: after
/// replay's own rules, every sample of every shape loses its value and
/// keeps the sentinel, and nothing redact can find stands in what was
/// scrubbed.
#[test]
fn the_whole_corpus_scrubs_through_a_recording() {
    for sample in redact::secret_samples() {
        let kept = scrub(&sample.text, &[]);
        assert!(!kept.contains(&sample.value), "{:?}: {kept}", sample.shape);
        assert!(kept.contains(SCRUBBED), "{:?}: {kept}", sample.shape);
    }
}

/// The plain lines of the same corpus are no secrets: the redact pass
/// touches none of them. (Replay's own rules stay stricter than redact
/// where they always were, and their own test holds that.)
#[test]
fn plain_lines_survive_the_redact_pass() {
    for line in redact::plain_lines() {
        assert!(redact::find(&line).is_empty(), "{line}");
        assert_eq!(
            scrub_shapes(&line),
            line,
            "the redact pass took a plain line"
        );
    }
}

/// The names the issue lists, each alone in a body: none survives on
/// its own into a recording. (The key `"pem"` is not among them: redact
/// does not know that name yet, which is a gap in its own rules, not in
/// this wiring.)
#[test]
fn every_shape_the_issue_names_scrubs_to_the_sentinel() {
    let mut values: Vec<String> = [
        "sk-MadeUp0ModelKey01234567",
        "glpat-MadeUp0Gitlab0Tok1",
        "xoxb-MadeUp0Slack0Bot0",
        "xoxp-MadeUp0Slack0User0",
        "AKIAMadeUp0Aws0Key01",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJNYWRlVXAifQ.MadeUp0Signature01",
        "https://user:Passw0rdMadeUp@objects.example/file",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    // The key's BEGIN line is joined when the test runs, the way
    // redact's own corpus holds its samples: no file writes it whole.
    values.push(format!(
        "-----{begin} PRIVATE KEY-----\nTWFkZVVwMHByaXZhdGUwa2V5bWFkZXVwMA==\n-----{end} PRIVATE KEY-----",
        begin = "BEGIN",
        end = "END"
    ));
    for value in &values {
        let body = format!(r#"{{"note": "here it is: {value}"}}"#);
        let kept = scrub(&body, &[]);
        assert!(!kept.contains(value), "the value survived: {kept}");
        assert!(kept.contains(SCRUBBED), "no sentinel: {kept}");
    }
    // Bearer and Authorization values, and the keys that name a secret
    // though replay's five do not.
    let named = [
        (
            "Authorization: Bearer MadeUp0Tok3nValue01",
            "MadeUp0Tok3nValue01",
        ),
        (
            "Authorization: Basic TUFERVVQMHZhbHVlMDE=",
            "TUFERVVQMHZhbHVlMDE=",
        ),
        (r#"{"key": "Ab12Cd34Ef56MadeUp"}"#, "Ab12Cd34Ef56MadeUp"),
        (
            r#"{"webhook_secret": "Wh07Secr3tMadeUp01"}"#,
            "Wh07Secr3tMadeUp01",
        ),
    ];
    for (text, value) in named {
        let kept = scrub(text, &[]);
        assert!(!kept.contains(value), "{text}: {kept}");
        assert!(kept.contains(SCRUBBED), "{text}: {kept}");
    }
}

/// A moved project's `Location` is kept, for the code host's facts to
/// follow it in a replay; its query is not, since a redirect to a download
/// can carry a signed one.
#[test]
fn a_location_is_kept_with_no_query_no_user_and_scrubbed() {
    use super::super::replay::{Heard, Step};
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let recorder = Recorder::new();
    for (location, kept) in [
        (
            "https://api.github.com/repositories/42",
            "https://api.github.com/repositories/42",
        ),
        (
            "https://objects.example/file?X-Signature=abc&token=def",
            "https://objects.example/file?<scrubbed>",
        ),
        (
            "https://user:ghs_inauserinfo@objects.example/file",
            "https://objects.example/file",
        ),
        (
            "https://objects.example/ghs_inapathsegment/file",
            "https://objects.example/<scrubbed>/file",
        ),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert("location", HeaderValue::from_static(location));
        headers.insert("set-cookie", HeaderValue::from_static("session=abc"));
        let answer = Answer {
            status: 301,
            headers,
            body: Bytes::new(),
        };
        recorder.record(&Ask::new(Method::GET, super::REPO_PATH), &Ok(answer));
        let recording = recorder.recording(FIXTURE);
        let Some(Step::Asked(ex)) = recording.steps.last() else {
            panic!("no step");
        };
        let Heard::Answer { headers, .. } = &ex.answer else {
            panic!("no answer");
        };
        assert_eq!(headers, &vec![("location".to_owned(), kept.to_owned())]);
    }
}

/// A kept `Link` takes the location answer's cuts and scrub on every URL,
/// and keeps the query the location cuts: the follow-up request comes
/// from it whole (G10, #2303).
#[test]
fn a_link_is_kept_with_no_user_and_scrubbed_and_keeps_its_query() {
    use super::super::replay::{Heard, Step};
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let issues = format!("api.github.com{}/issues", super::REPO_PATH);
    let link = format!(
        "<https://user:ghs_secret@{issues}?access_token=gho_SECRET&page=2>; \
         rel=\"next\", <https://{issues}?page=3>; rel=\"last\", \
         <https://objects.example/ghu_tokenish/file?per_page=100>; rel=\"prev\""
    );
    let kept = format!(
        "<https://{issues}?access_token=<scrubbed>&page=2>; rel=\"next\",\
         <https://{issues}?page=3>; rel=\"last\",\
         <https://objects.example/<scrubbed>/file?per_page=100>; rel=\"prev\""
    );
    let recorder = Recorder::new();
    let mut headers = HeaderMap::new();
    headers.insert("link", HeaderValue::from_str(&link).unwrap());
    recorder.record(
        &Ask::new(Method::GET, super::REPO_PATH),
        &Ok(Answer {
            status: 200,
            headers,
            body: Bytes::from_static(b"[]"),
        }),
    );
    let recording = recorder.recording(FIXTURE);
    let Some(Step::Asked(ex)) = recording.steps.last() else {
        panic!("no step");
    };
    let Heard::Answer { headers, .. } = &ex.answer else {
        panic!("no answer");
    };
    assert_eq!(headers, &vec![("link".to_owned(), kept)]);
}

/// The one written difference, pinned: the same URL kept as a location
/// loses its query to the sentinel; kept inside a link it stays, with
/// the credential-shaped value inside it still scrubbed.
#[test]
fn the_link_keeps_the_query_the_location_answer_cuts() {
    use super::super::replay::{Heard, Step};
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let url = "https://objects.example/download?token=abc&page=2";
    let recorder = Recorder::new();
    let mut headers = HeaderMap::new();
    headers.insert("location", HeaderValue::from_str(url).unwrap());
    headers.insert(
        "link",
        HeaderValue::from_str(&format!("<{url}>; rel=\"next\"")).unwrap(),
    );
    recorder.record(
        &Ask::new(Method::GET, super::REPO_PATH),
        &Ok(Answer {
            status: 302,
            headers,
            body: Bytes::new(),
        }),
    );
    let recording = recorder.recording(FIXTURE);
    let Some(Step::Asked(ex)) = recording.steps.last() else {
        panic!("no step");
    };
    let Heard::Answer { headers, .. } = &ex.answer else {
        panic!("no answer");
    };
    assert_eq!(
        headers,
        &vec![
            (
                "link".to_owned(),
                "<https://objects.example/download?token=<scrubbed>&page=2>; rel=\"next\""
                    .to_owned()
            ),
            (
                "location".to_owned(),
                "https://objects.example/download?<scrubbed>".to_owned()
            ),
        ]
    );
}

/// A kept link value is stable under a further scrub: what the recording
/// keeps, the player's matching reads again unchanged, the round-trip
/// property the committed-recordings guard leans on.
#[test]
fn a_link_value_survives_a_second_scrub() {
    use super::super::replay::{Heard, Step};
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let recorder = Recorder::new();
    let mut headers = HeaderMap::new();
    headers.insert(
        "link",
        HeaderValue::from_static(
            "<https://user:ghs_a@api.github.com/x?token=gho_b&page=2>; rel=\"next\", <plain part>",
        ),
    );
    recorder.record(
        &Ask::new(Method::GET, super::REPO_PATH),
        &Ok(Answer {
            status: 200,
            headers,
            body: Bytes::from_static(b"[]"),
        }),
    );
    let recording = recorder.recording(FIXTURE);
    let Step::Asked(ex) = recording.steps.last().expect("a step") else {
        panic!("no step");
    };
    let Heard::Answer { headers, .. } = &ex.answer else {
        panic!("no answer");
    };
    let (_, kept) = &headers[0];
    assert_eq!(
        &scrub(kept, &[]),
        kept,
        "a kept link value moved under a second scrub"
    );
}

/// The dispatch by name: the two URL headers take the shared cuts, and
/// every other kept header goes byte-identical, which is why the rest
/// of the list holds only numbers and fixed words.
#[test]
fn kept_headers_treats_the_two_url_headers_by_name() {
    use super::super::replay::{Heard, Step};
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let recorder = Recorder::new();
    let mut headers = HeaderMap::new();
    headers.insert(
        "location",
        HeaderValue::from_static("https://api.github.com/repositories/42"),
    );
    headers.insert(
        "link",
        HeaderValue::from_static("<https://api.github.com/x?b=2>; rel=\"next\""),
    );
    headers.insert(
        "content-type",
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        "etag",
        HeaderValue::from_static("0123456789abcdef0123456789abcdef"),
    );
    headers.insert("retry-after", HeaderValue::from_static("1"));
    headers.insert("x-ratelimit-remaining", HeaderValue::from_static("99"));
    recorder.record(
        &Ask::new(Method::GET, super::REPO_PATH),
        &Ok(Answer {
            status: 200,
            headers,
            body: Bytes::from_static(b"{}"),
        }),
    );
    let recording = recorder.recording(FIXTURE);
    let Step::Asked(ex) = recording.steps.last().expect("a step") else {
        panic!("no step");
    };
    let Heard::Answer { headers, .. } = &ex.answer else {
        panic!("no answer");
    };
    assert_eq!(
        headers,
        &vec![
            (
                "content-type".to_owned(),
                "application/json; charset=utf-8".to_owned()
            ),
            (
                "etag".to_owned(),
                "0123456789abcdef0123456789abcdef".to_owned()
            ),
            (
                "link".to_owned(),
                "<https://api.github.com/x?b=2>; rel=\"next\"".to_owned()
            ),
            (
                "location".to_owned(),
                "https://api.github.com/repositories/42".to_owned()
            ),
            ("retry-after".to_owned(), "1".to_owned()),
            ("x-ratelimit-remaining".to_owned(), "99".to_owned()),
        ]
    );
}

/// The round-trip the query-kept difference is for: a page whose kept
/// link names the next page, played through the same player, has its
/// follow-up read from the kept link's URL and matches the recorded
/// step with no miss (G10, #2303).
#[test]
fn a_pagination_link_round_trip_matches_its_recorded_follow_up() {
    use super::super::wire::Ask;
    use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};
    let recorder = Recorder::new();
    let issues = format!("{}/issues", super::REPO_PATH);
    let first = Ask::new(Method::GET, format!("{issues}?state=open"));
    let mut headers = HeaderMap::new();
    headers.insert(
        "link",
        HeaderValue::from_str(&format!(
            "<https://api.github.com{issues}?state=open&page=2>; rel=\"next\""
        ))
        .unwrap(),
    );
    recorder.record(
        &first,
        &Ok(Answer {
            status: 200,
            headers,
            body: Bytes::from_static(b"[]"),
        }),
    );
    let follow = Ask::new(Method::GET, format!("{issues}?state=open&page=2"));
    recorder.record(
        &follow,
        &Ok(Answer {
            status: 200,
            headers: HeaderMap::new(),
            body: Bytes::from_static(b"[]"),
        }),
    );
    let player = Player::new(recorder.recording(FIXTURE));
    let answer = player.answer(&first).expect("the first page plays");
    // The follow-up as next_page takes it: the kept link's next URL, the
    // API root cut away, handed to the request kept_path matches.
    let link = answer
        .headers
        .get("link")
        .expect("the kept link")
        .to_str()
        .unwrap();
    let url = link
        .split(',')
        .find_map(|part| {
            let (url, rel) = part.split_once(';')?;
            rel.contains("rel=\"next\"")
                .then(|| url.trim().trim_start_matches('<').trim_end_matches('>'))
        })
        .expect("a next rel");
    let path = url
        .strip_prefix("https://api.github.com")
        .expect("a path under the root");
    player
        .answer(&Ask::new(Method::GET, path))
        .expect("the kept link's path matches the recorded follow-up");
    assert!(player.misses().is_empty(), "{:?}", player.misses());
    assert_eq!(player.left(), 0, "steps not played");
}
