//! The output schemas of the industry MCP server's tools, in `api/mcp/`:
//! each sample is valid under its tool's schema, `tools/list` gives each
//! schema as the tool's `outputSchema`, and what the server answers in a
//! test is valid under it (docs/mcp.md, "Output schemas"). What the
//! scheduler's and the gateway's real readers answer through the server is
//! held to the same schemas in the industry crate's `mcp_records` tests,
//! which is where those readers live.

use std::sync::Arc;

use mcp::server::{Reader, Records, TOOLS, Tool};
use serde_json::{Value, json};
use testing::fake_mcp as fake;
use testing::schema::check;

use super::server::{API, WEB, ask, call, rpc, server_with};

/// A file of `api/mcp/`, read from the tree, not from the build.
fn api_mcp(name: &str) -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/mcp/");
    let text = std::fs::read_to_string(format!("{path}{name}"))
        .unwrap_or_else(|e| panic!("api/mcp/{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("api/mcp/{name}: {e}"))
}

fn schema(tool: &str) -> Value {
    api_mcp(&format!("{tool}.schema.json"))
}

fn sample(tool: &str) -> Value {
    api_mcp(&format!("{tool}.sample.json"))
}

fn valid(tool: &str, value: &Value) {
    let errors = check(&schema(tool), value);
    assert!(errors.is_empty(), "{tool}: {errors:#?}\n{value:#}");
}

fn invalid(tool: &str, value: &Value, why: &str) {
    assert!(
        !check(&schema(tool), value).is_empty(),
        "{tool}: {why} passed: {value:#}"
    );
}

/// `value` without the keys `keys`: what a reader or a factory gives before
/// the server adds its own.
fn without(mut value: Value, keys: &[&str]) -> Value {
    for key in keys {
        value.as_object_mut().unwrap().remove(*key);
    }
    value
}

#[test]
fn every_tool_has_a_schema_and_a_sample_that_is_valid_under_it() {
    for tool in TOOLS {
        let s = schema(tool);
        assert_eq!(s["type"], "object", "{tool}: MCP takes an object schema");
        assert_eq!(*Tool::of(tool).unwrap().output_schema(), s, "{tool}");
        valid(tool, &sample(tool));
    }
}

#[test]
fn the_schemas_refuse_what_they_do_not_describe() {
    for tool in TOOLS {
        invalid(tool, &without(sample(tool), &["factory"]), "no factory");
    }
    // industry's own answers carry their version, and only version 1.
    for tool in ["industry_status", "industry_schedule", "industry_spend"] {
        invalid(tool, &without(sample(tool), &["api"]), "no api");
        let mut two = sample(tool);
        two["api"] = json!(2);
        invalid(tool, &two, "api 2");
    }
    let mut other = sample("industry_status");
    other["factory"] = json!(WEB);
    invalid("industry_status", &other, "a factory's name");
    // The scheduler's and the gateway's answers are closed: a field industry
    // adds is added to the schema too.
    for tool in ["industry_schedule", "industry_spend"] {
        let mut extra = sample(tool);
        extra["new"] = json!(1);
        invalid(tool, &extra, "a field it does not name");
    }
    let mut row = sample("industry_schedule");
    row["row"]["priority"] = json!("urgent");
    invalid("industry_schedule", &row, "a priority it does not name");
    let mut spend = sample("industry_spend");
    spend["hours"][0]["input"] = json!(-1);
    invalid("industry_spend", &spend, "a negative count");
    spend = sample("industry_spend");
    spend["by_issue"] = json!({WEB: {"101": {"input": 1200, "output": 300}}});
    valid("industry_spend", &spend);
    spend["by_issue"] = json!({WEB: {"101": {"input": 1200}}});
    invalid("industry_spend", &spend, "an issue with no output");
    // A forwarded answer is the factory's own, so past what industry reads
    // it is open, and a field a newer tehas adds still passes.
    for tool in ["factory_status", "factory_sessions"] {
        let mut newer = sample(tool);
        newer["addedByTehas"] = json!({"any": "shape"});
        valid(tool, &newer);
    }
    let mut paged = sample("factory_sessions");
    paged["sessions"][0]["issue"] = json!("101");
    invalid("factory_sessions", &paged, "an issue that is not a number");
}

/// The filters of `factory_sessions` narrow a page and do not change its
/// shape: a page with no runs, the last page with no `next`, and the page a
/// factory gives for `before` are each valid, and `next` is the cursor the
/// caller passes on as `before`.
#[test]
fn a_filtered_or_last_page_of_sessions_is_valid() {
    let mut empty = sample("factory_sessions");
    empty["sessions"] = json!([]);
    empty.as_object_mut().unwrap().remove("next");
    valid("factory_sessions", &empty);
    let mut last = sample("factory_sessions");
    last["next"] = Value::Null;
    valid("factory_sessions", &last);
    let s = schema("factory_sessions");
    assert!(s["properties"]["next"].is_object());
    assert!(s["description"].as_str().unwrap().contains("before"));
}

/// Readers of industry's records that answer each tool's sample as the
/// reader gives it, before the server adds `api` and `factory`.
fn records() -> Records {
    let gives = |tool: &str| -> Reader {
        let answer = without(sample(tool), &["api", "factory"]);
        Arc::new(move |_: &str| Ok(answer.clone()))
    };
    Records {
        schedule: gives("industry_schedule"),
        spend: gives("industry_spend"),
    }
}

/// Two stub factories that answer the forwarded samples as a factory gives
/// them, before the server adds `factory`.
fn factories() -> Vec<(String, fake::Fake)> {
    [WEB, API]
        .into_iter()
        .map(|name| {
            let mut script = fake::Script::default();
            for tool in ["factory_status", "factory_sessions"] {
                script = script.tool(tool, without(sample(tool), &["factory"]));
            }
            (name.to_owned(), fake::start(script))
        })
        .collect()
}

#[tokio::test]
async fn tools_list_gives_each_tool_its_schema_as_its_output_schema() {
    let pairs = factories();
    let addr = server_with(
        &pairs,
        super::server::CALLER,
        |_| fake::KEY.to_owned(),
        records(),
    )
    .await;
    let (status, json) = ask(addr, rpc(2, "tools/list", json!({}))).await;
    assert_eq!(status, 200, "{json}");
    let tools = json["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), TOOLS.len());
    for t in tools {
        let name = t["name"].as_str().unwrap();
        assert_eq!(t["outputSchema"], schema(name), "{name}");
    }
}

/// Every tool's answer through the server is valid under its schema, is the
/// sample, and comes as `structuredContent` and as the same JSON in one text
/// block, as MCP 2025-06-18 asks of a tool that declares an `outputSchema`.
#[tokio::test]
async fn every_answer_is_valid_under_its_schema_and_comes_as_text_too() {
    let pairs = factories();
    let addr = server_with(
        &pairs,
        super::server::CALLER,
        |_| fake::KEY.to_owned(),
        records(),
    )
    .await;
    for tool in TOOLS {
        let args = if tool == "industry_status" {
            json!({})
        } else {
            json!({"factory": WEB})
        };
        let (status, json) = ask(addr, call(2, tool, args)).await;
        assert_eq!(status, 200, "{tool}: {json}");
        let result = &json["result"];
        assert_eq!(result["isError"], Value::Null, "{tool}: {json}");
        let content = &result["structuredContent"];
        valid(tool, content);
        assert_eq!(*content, sample(tool), "{tool}");
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(result["content"][0]["type"], "text", "{tool}");
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            *content,
            "{tool}"
        );
    }
}

/// `industry_schedule`'s row is a row of `industry status --json`, so its
/// definitions are copies of `api/status.schema.json`'s. The real answer in
/// the industry crate's tests has no hold, versions or alerts, so a change
/// to those in one file and not the other would pass there: it fails here.
#[test]
fn the_schedule_s_row_is_the_status_schema_s_factory() {
    let status = api_mcp("../status.schema.json");
    let schedule = schema("industry_schedule");
    let defs = schedule["$defs"].as_object().unwrap();
    for (name, def) in defs {
        let theirs = if name == "row" { "factory" } else { name };
        assert_eq!(
            *def, status["$defs"][theirs],
            "industry_schedule $defs/{name} is not status $defs/{theirs}"
        );
    }
}
