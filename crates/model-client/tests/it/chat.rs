//! The chat client against a fake gateway on 127.0.0.1: what it sends, and
//! what it makes of the answer.

use testing::fake_http as fake;

use std::time::Duration;

use model_client::{
    Answer, CALLS_KEPT, Call, Failure, Gateway, Message, Model, Part, TIMEOUT, Tool, USAGE_MISSING,
};
use serde_json::{Value, json};

const PATH: &str = "/main/v1/chat/completions";
const KEY: &str = "gateway-key-of-the-test";

fn gateway(fake: &fake::Fake) -> Gateway {
    Gateway::new(&fake.url, "main", KEY.to_owned(), "a-model")
}

fn usage() -> Value {
    json!({"prompt_tokens": 100, "completion_tokens": 23, "total_tokens": 123})
}

fn said(text: &str) -> Value {
    json!({
        "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": text}}],
        "usage": usage(),
    })
}

/// An answer as the probe of the pool's model saw it: `content` null beside
/// the calls, `arguments` a JSON string.
fn called(calls: Value) -> Value {
    json!({
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {"role": "assistant", "content": null, "tool_calls": calls},
        }],
        "usage": usage(),
    })
}

fn call(id: &str, name: &str, arguments: Value) -> Value {
    json!({"id": id, "type": "function", "function": {"name": name, "arguments": arguments}})
}

async fn asked(body: Value) -> Answer {
    let fake = fake::start();
    fake.set(PATH, 200, &body);
    gateway(&fake).ask(&[], &[]).await.unwrap()
}

/// A turn with every kind of message, so one request pins the wire shape of
/// all of them.
fn hello() -> Vec<Message> {
    vec![
        Message::System("rules".to_owned()),
        Message::User("hello".to_owned()),
        Message::UserContent(vec![
            Part::Text("what is in it?".to_owned()),
            Part::ImageUrl("data:image/png;base64,AAA".to_owned()),
        ]),
        Message::Assistant {
            text: Some("one moment.".to_owned()),
            calls: vec![Call {
                id: "a".to_owned(),
                name: "issue".to_owned(),
                args: json!({"number": 12}),
            }],
        },
        Message::ToolResult {
            id: "a".to_owned(),
            content: "{\"exists\": true}".to_owned(),
        },
        // An assistant turn with no calls: the wire carries no `tool_calls`,
        // as some upstreams refuse an empty list there.
        Message::Assistant {
            text: Some("nothing to add.".to_owned()),
            calls: vec![],
        },
        // An assistant turn with neither text nor calls: `content` is null
        // and `tool_calls` is absent.
        Message::Assistant {
            text: None,
            calls: vec![],
        },
    ]
}

/// `hello()` as the chat-completions wire: what the request must hold.
fn hello_on_the_wire() -> Value {
    json!([
        {"role": "system", "content": "rules"},
        {"role": "user", "content": "hello"},
        {"role": "user", "content": [
            {"type": "text", "text": "what is in it?"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAA"}},
        ]},
        {"role": "assistant", "content": "one moment.", "tool_calls": [{
            "id": "a",
            "type": "function",
            "function": {"name": "issue", "arguments": "{\"number\":12}"},
        }]},
        {"role": "tool", "tool_call_id": "a", "content": "{\"exists\": true}"},
        {"role": "assistant", "content": "nothing to add."},
        {"role": "assistant", "content": null},
    ])
}

fn a_tool() -> Vec<Tool> {
    vec![Tool::new(
        "issue",
        "One issue of this project.",
        json!({"type": "object", "properties": {}, "required": []}),
    )]
}

/// `a_tool()` as the chat-completions wire.
fn a_tool_on_the_wire() -> Value {
    json!([{
        "type": "function",
        "function": {
            "name": "issue",
            "description": "One issue of this project.",
            "parameters": {"type": "object", "properties": {}, "required": []},
        },
    }])
}

#[tokio::test]
async fn text_answer() {
    let a = asked(said("Hello there.")).await;
    assert_eq!(a.text.as_deref(), Some("Hello there."));
    assert!(a.calls.is_empty());
    assert_eq!(a.tokens, 123);
}

fn stopped_by(reason: Value) -> Value {
    let mut body = said("Tests matter because");
    body["choices"][0]["finish_reason"] = reason;
    body
}

#[tokio::test]
async fn a_whole_answer_is_not_cut() {
    assert!(!asked(said("Hello.")).await.cut);
    let calls = called(json!([call("a", "issue", json!("{}"))]));
    assert!(!asked(calls).await.cut);
}

#[tokio::test]
async fn only_a_reason_that_says_whole_is_whole() {
    for reason in [
        json!("length"),
        json!("content_filter"),
        json!("anything else"),
        Value::Null,
        json!(7),
    ] {
        assert!(asked(stopped_by(reason.clone())).await.cut, "{reason}");
    }
}

#[tokio::test]
async fn a_cut_call_is_cut() {
    let mut body = called(json!([call(
        "a",
        "propose_issue",
        json!("{\"title\": \"A")
    )]));
    body["choices"][0]["finish_reason"] = json!("length");
    assert!(asked(body).await.cut);
}

#[tokio::test]
async fn an_answer_with_nothing_in_it_is_empty_and_not_cut() {
    for body in [json!({}), json!({"choices": []})] {
        assert!(!asked(body).await.cut);
    }
}

#[tokio::test]
async fn the_request_is_the_spec_s() {
    let fake = fake::start();
    fake.set(PATH, 200, &said("ok"));
    gateway(&fake).ask(&hello(), &a_tool()).await.unwrap();
    let seen = fake.seen();
    assert_eq!(seen.len(), 1);
    let body: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "model": "a-model",
            "stream": false,
            "max_tokens": 3000,
            "temperature": 0.2,
            "messages": hello_on_the_wire(),
            "tools": a_tool_on_the_wire(),
        })
    );
}

#[tokio::test]
async fn tool_calls_are_parsed() {
    let a = asked(called(json!([
        call("a", "issue", json!("{\"number\": 12}")),
        call("b", "factory_overview", json!("{}")),
    ])))
    .await;
    assert_eq!(a.text, None);
    assert_eq!(
        a.calls,
        vec![
            Call {
                id: "a".to_owned(),
                name: "issue".to_owned(),
                args: json!({"number": 12}),
            },
            Call {
                id: "b".to_owned(),
                name: "factory_overview".to_owned(),
                args: json!({}),
            },
        ]
    );
    assert_eq!(a.tokens, 123);
}

#[tokio::test]
async fn arguments_as_a_string_are_parsed() {
    let a = asked(called(json!([call(
        "a",
        "issue",
        json!("{\"number\":12}")
    )])))
    .await;
    assert_eq!(a.calls[0].args, json!({"number": 12}));
}

#[tokio::test]
async fn arguments_as_an_object_are_taken() {
    let a = asked(called(json!([call("a", "issue", json!({"number": 12}))]))).await;
    assert_eq!(a.calls[0].args, json!({"number": 12}));
}

#[tokio::test]
async fn arguments_not_json_become_empty_object_and_the_call_stays() {
    for arguments in [
        json!("not json"),
        json!("12"),
        json!("[1]"),
        json!(7),
        Value::Null,
    ] {
        let a = asked(called(json!([call("a", "issue", arguments)]))).await;
        assert_eq!(a.calls.len(), 1);
        assert_eq!(a.calls[0].name, "issue");
        assert_eq!(a.calls[0].args, json!({}));
    }
}

#[tokio::test]
async fn huge_arguments_are_dropped_and_the_call_stays() {
    let huge = json!({"body": "x".repeat(40_000)}).to_string();
    let a = asked(called(json!([call("a", "propose_issue", json!(huge))]))).await;
    assert_eq!(a.calls[0].name, "propose_issue");
    assert_eq!(a.calls[0].args, json!({}));
}

#[tokio::test]
async fn a_long_name_is_no_tool_s_name() {
    let a = asked(called(json!([call("a", &"x".repeat(5000), json!("{}"))]))).await;
    assert_eq!(a.calls.len(), 1);
    assert_eq!(a.calls[0].name, "");
}

#[tokio::test]
async fn a_call_without_a_good_id_gets_one() {
    let long = "i".repeat(5000);
    let a = asked(called(json!([
        {"type": "function", "function": {"name": "issue", "arguments": "{}"}},
        call(&long, "issue", json!("{}")),
        "not an object",
    ])))
    .await;
    assert_eq!(a.calls.len(), 3);
    let ids: Vec<&str> = a.calls.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["call-0", "call-1", "call-2"]);
    assert_eq!(a.calls[2].name, "");
}

#[tokio::test]
async fn calls_are_kept_to_a_small_number() {
    let many: Vec<Value> = (0..500)
        .map(|i| call(&format!("c{i}"), "issue", json!("{}")))
        .collect();
    let a = asked(called(json!(many))).await;
    assert_eq!(a.calls.len(), CALLS_KEPT);
}

#[tokio::test]
async fn missing_usage_counts_4000() {
    assert_eq!(USAGE_MISSING, 4000);
    let plain = json!({"choices": [{"message": {"content": "hi"}}]});
    assert_eq!(asked(plain).await.tokens, 4000);
}

#[tokio::test]
async fn usage_that_cannot_be_read_counts_4000() {
    for usage in [
        json!({}),
        json!({"totalTokens": 50}),
        json!({"total_tokens": "50"}),
        json!({"total_tokens": 0}),
        json!({"total_tokens": -1}),
        json!({"total_tokens": 1.5}),
        Value::Null,
    ] {
        let body = json!({"choices": [{"message": {"content": "hi"}}], "usage": usage});
        assert_eq!(asked(body).await.tokens, 4000, "{usage}");
    }
}

#[tokio::test]
async fn an_answer_that_cannot_be_read_still_costs() {
    let fake = fake::start();
    fake.set_raw(PATH, 200, "<html>not json</html>", &[]);
    let a = gateway(&fake).ask(&[], &[]).await.unwrap();
    assert_eq!((a.text, a.calls.len(), a.tokens), (None, 0, 4000));
}

#[tokio::test]
async fn an_answer_past_the_limit_is_not_read_and_still_costs() {
    let fake = fake::start();
    let huge = said(&"x".repeat((1 << 20) + 1));
    fake.set(PATH, 200, &huge);
    let a = gateway(&fake).ask(&[], &[]).await.unwrap();
    assert_eq!((a.text, a.calls.len(), a.tokens), (None, 0, 4000));
}

#[tokio::test]
async fn an_answer_of_no_shape_has_nothing_in_it() {
    for body in [json!({}), json!({"choices": []}), json!([1, 2])] {
        let a = asked(body).await;
        assert_eq!((a.text, a.calls.len()), (None, 0));
    }
}

#[tokio::test]
async fn busy_statuses_are_busy() {
    for status in [429, 503] {
        let fake = fake::start();
        fake.set_raw(PATH, status, "slow down", &[]);
        assert_eq!(gateway(&fake).ask(&[], &[]).await, Err(Failure::Busy));
    }
}

#[tokio::test]
async fn other_failure_says_nothing_of_the_server() {
    let fake = fake::start();
    let secret_of_the_server = "traceback at http://model.example.org:8000/internal";
    for status in [400, 401, 404, 500, 502] {
        fake.set_raw(PATH, status, secret_of_the_server, &[]);
        let got = gateway(&fake).ask(&[], &[]).await;
        assert_eq!(got, Err(Failure::Other));
        assert!(!format!("{got:?}").contains("traceback"));
    }
}

#[tokio::test]
async fn nobody_listening_is_a_failure() {
    let g = Gateway::new("http://127.0.0.1:9", "main", KEY.to_owned(), "a-model");
    assert_eq!(g.ask(&[], &[]).await, Err(Failure::Other));
}

#[tokio::test]
async fn a_server_that_says_nothing_times_out() {
    assert_eq!(TIMEOUT, Duration::from_secs(120));
    // Accepted by the kernel and never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let g =
        Gateway::new(&url, "main", KEY.to_owned(), "a-model").timeout(Duration::from_millis(50));
    assert_eq!(g.ask(&[], &[]).await, Err(Failure::Other));
}

#[tokio::test]
async fn no_tools_key_when_none_given() {
    let fake = fake::start();
    fake.set(PATH, 200, &said("ok"));
    gateway(&fake).ask(&hello(), &[]).await.unwrap();
    let body: Value = serde_json::from_str(&fake.seen()[0].body).unwrap();
    assert!(body.get("tools").is_none());
    assert!(body.get("tool_choice").is_none());
}

#[tokio::test]
async fn key_is_sent_as_bearer_and_not_logged() {
    let fake = fake::start();
    fake.set(PATH, 200, &said("ok"));
    gateway(&fake).ask(&[], &[]).await.unwrap();
    let seen = fake.seen();
    assert_eq!(seen[0].headers["authorization"], format!("Bearer {KEY}"));
    assert!(!seen[0].body.contains(KEY));
    for source in [
        include_str!("../../src/lib.rs"),
        include_str!("../../src/chat.rs"),
        include_str!("../../src/prompt.rs"),
    ] {
        for word in ["println!", "eprintln!", "dbg!"] {
            assert!(!source.contains(word), "{word}");
        }
    }
}
