//! The one-prompt client against a fake gateway on 127.0.0.1: what it sends,
//! and what it makes of the answer.

#[path = "../../concierge/tests/fake/mod.rs"]
mod fake;

use std::time::Duration;

use model_client::{Gateway, Prompt, Reply};
use serde_json::{Value, json};

const PATH: &str = "/main/v1/chat/completions";
const KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";

fn gateway(fake: &fake::Fake, model: &str) -> Gateway {
    Gateway::new(&format!("{}/", fake.url), "main", KEY.to_owned(), model)
}

#[tokio::test]
async fn it_asks_the_pool_under_its_key_with_the_schema() {
    let fake = fake::start();
    fake.set(
        PATH,
        200,
        &json!({
            "choices": [{"message": {"content": "{\"verdicts\": [\"supported\"]}"}}],
            "usage": {"total_tokens": 321},
        }),
    );
    let gw = gateway(&fake, "checker-1");
    assert_eq!(gw.name(), "checker-1");
    let schema = json!({"type": "object"});
    let a = gw.ask("Check this.", Some(&schema)).await.unwrap();
    assert_eq!(
        a,
        Reply {
            text: "{\"verdicts\": [\"supported\"]}".to_owned(),
            tokens: 321
        }
    );
    let seen = fake.seen();
    assert_eq!(seen[0].path, PATH);
    assert_eq!(seen[0].headers["authorization"], format!("Bearer {KEY}"));
    let body: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["model"], "checker-1");
    assert_eq!(body["temperature"], 0);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], "Check this.");
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
}

#[tokio::test]
async fn without_a_schema_the_answer_is_free_text() {
    let fake = fake::start();
    fake.set(
        PATH,
        200,
        &json!({"choices": [{"message": {"content": "Sure: {\"a\": 1}"}}]}),
    );
    let a = gateway(&fake, "mw-1").ask("Decide.", None).await.unwrap();
    assert_eq!(a.text, "Sure: {\"a\": 1}");
    let body: Value = serde_json::from_str(&fake.seen()[0].body).unwrap();
    assert!(body.get("response_format").is_none());
    assert!(body.get("tools").is_none());
}

#[tokio::test]
async fn an_answer_without_usage_is_counted_from_its_length() {
    let fake = fake::start();
    fake.set(
        PATH,
        200,
        &json!({"choices": [{"message": {"content": "12345678"}}]}),
    );
    let a = gateway(&fake, "arex-2")
        .ask("abcdefgh", Some(&json!({})))
        .await
        .unwrap();
    assert_eq!(a.tokens, 4);
}

#[tokio::test]
async fn a_failing_gateway_is_an_error_without_the_key_or_its_words() {
    let fake = fake::start();
    fake.set_raw(PATH, 502, "traceback at the server", &[]);
    let err = gateway(&fake, "arex-2")
        .ask("Score this.", None)
        .await
        .unwrap_err();
    assert_eq!(err, "the gateway answered 502 for arex-2");

    fake.set(PATH, 200, &json!({"choices": []}));
    let err = gateway(&fake, "arex-2")
        .ask("Score this.", None)
        .await
        .unwrap_err();
    assert!(err.contains("no message"), "{err}");
    assert!(!err.contains(KEY));

    fake.set_raw(PATH, 200, "<html>not json</html>", &[]);
    let err = gateway(&fake, "arex-2")
        .ask("Score this.", None)
        .await
        .unwrap_err();
    assert_eq!(err, "the gateway's answer is not JSON");
}

#[tokio::test]
async fn an_answer_past_its_bound_is_an_error() {
    let fake = fake::start();
    fake.set(
        PATH,
        200,
        &json!({"choices": [{"message": {"content": "x".repeat(200)}}]}),
    );
    let err = gateway(&fake, "mw-1")
        .answer_max(100)
        .ask("Decide.", None)
        .await
        .unwrap_err();
    assert_eq!(err, "the gateway's answer is too long or broke off");
}

#[tokio::test]
async fn a_server_that_says_nothing_times_out() {
    // Accepted by the kernel and never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let err = Gateway::new(&url, "main", KEY.to_owned(), "mw-1")
        .timeout(Duration::from_secs(1))
        .ask("Decide.", None)
        .await
        .unwrap_err();
    assert_eq!(err, "mw-1 gave no answer in 1 s");
}
