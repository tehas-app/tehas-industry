//! The ticket chat as a terminal sees it (spec
//! `docs/specs/2026-11-11-terminal-chat.md`, experimental): `tehas chat <n>`
//! on a factory shows the person's own chat about a ticket, the same one the
//! ticket page shows, and offers the choices that came up in it as a list to
//! pick from. The page's fixed row of buttons is not offered.
//!
//! Both functions here work on the ticket page's own view
//! (`ticket_chat::view`, with `walk` where the wizard is on), with no
//! network, clock or store (AGENTS.md rule 4). A pick names a choice of the
//! view read afresh at the pick, never a press the terminal sends, so a
//! terminal can do nothing the page would not offer it.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The version of the terminal's answer.
pub const VERSION: u64 = 1;

/// What the choice that saves a proposed change says.
pub const SAVE_EDIT: &str = "Save the new title and text to GitHub";

/// The parts of the view that offer answers: a question's and a stop's.
const ANSWERED_BY: [&str; 2] = ["question", "stop"];

/// What a pick does, once [`pick`] found it may be made.
#[derive(Debug, PartialEq)]
pub enum Pick {
    /// A press, as the ticket page's `act` takes it.
    Act(Value),
    /// Saves the change the assistant proposed in the chat row of this id.
    Change(i64),
}

/// The terminal's answer for the ticket page's view `v`: the ticket, its
/// rows in order, whether the assistant is answering, and the choices open
/// now.
pub fn view(v: &Value) -> Value {
    let you = v["you"].as_str().unwrap_or("");
    let chat = v["chat"].as_array().map(Vec::as_slice).unwrap_or_default();
    let rows: Vec<Value> = chat.iter().map(|r| row(r, you)).collect();
    json!({
        "terminal": VERSION,
        "issue": v["issue"],
        "title": v["title"],
        "url": v["url"],
        "state": v["state"]["says"],
        "busy": v["assistant"]["thinking"].as_bool().unwrap_or(false),
        "rows": rows,
        "choices": choices(v),
    })
}

/// One row of the chat as the terminal prints it: who, the text, and a key
/// that stays the same on every read, so a terminal prints each row once.
fn row(r: &Value, you: &str) -> Value {
    let text = r["text"].as_str().unwrap_or("");
    let own = |who: &str| {
        if who == you {
            "you".to_owned()
        } else {
            who.to_owned()
        }
    };
    let (who, text) = match r["kind"].as_str().unwrap_or("") {
        "say" => (own(r["who"].as_str().unwrap_or("")), text.to_owned()),
        "assistant" => ("assistant".to_owned(), text.to_owned()),
        "propose" => ("assistant".to_owned(), format!("Proposed: {text}")),
        "edit" => {
            let title = r["title"].as_str().unwrap_or("");
            let body = r["body"]
                .as_str()
                .filter(|b| !b.is_empty())
                .unwrap_or("(no text)");
            let saved = if r["saved"].as_bool() == Some(true) {
                "\n\n(Saved to GitHub.)"
            } else {
                ""
            };
            // As the card says it, so a change plugin skills shaped names
            // them here too.
            let labels: Vec<&str> = r["shaped_with"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let shaped = if labels.is_empty() {
                String::new()
            } else {
                format!(" · Shaped with {}", labels.join(", "))
            };
            (
                "assistant".to_owned(),
                format!("Proposed a new title and text{shaped}:\n\n{title}\n\n{body}{saved}"),
            )
        }
        // A press and a line of the ticket's history are notes.
        _ => ("note".to_owned(), text.to_owned()),
    };
    let key = match r["id"].as_i64() {
        Some(id) => format!("c{id}"),
        None => {
            let digest = Sha256::digest(format!("{}\n{text}", r["at"]).as_bytes());
            format!("l{}-{}", r["at"], settings::secrets::hex(&digest[..6]))
        }
    };
    json!({"key": key, "who": who, "text": text})
}

/// The choices open in `v`: the answers of the question or the stop that
/// waits, and what
/// the assistant proposed since the person last wrote. Each has an id a pick
/// names, its label, and why it may not be picked now, if it may not.
fn choices(v: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    // The answers of the question or the stop that waits, in order.
    for q in ANSWERED_BY.iter().filter_map(|b| v[*b].as_object()) {
        let why = q.get("why").filter(|w| !w.is_null());
        for a in q
            .get("answers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = format!("a{}", out.len());
            out.push(choice(&id, a["label"].as_str().unwrap_or(""), why));
        }
    }
    let chat = v["chat"].as_array().map(Vec::as_slice).unwrap_or_default();
    let you = v["you"].as_str().unwrap_or("");
    let since = chat
        .iter()
        .rposition(|r| r["kind"] == "say" && r["who"] == you)
        .map_or(0, |i| i + 1);
    let may_change = v["walk"]["may_change"].as_bool() == Some(true);
    for r in &chat[since..] {
        let Some(id) = r["id"].as_i64() else {
            continue;
        };
        match r["kind"].as_str() {
            Some("propose") => {
                let why = r.get("why").filter(|w| !w.is_null());
                out.push(choice(
                    &format!("p{id}"),
                    r["text"].as_str().unwrap_or(""),
                    why,
                ));
            }
            Some("edit") if r["saved"].as_bool() != Some(true) => {
                let why =
                    (!may_change).then(|| json!("This ticket cannot be changed from here now."));
                out.push(choice(&format!("e{id}"), SAVE_EDIT, why.as_ref()));
            }
            _ => {}
        }
    }
    out
}

fn choice(id: &str, label: &str, why: Option<&Value>) -> Value {
    json!({"id": id, "label": label, "enabled": why.is_none(), "why": why})
}

/// What picking `id` does in the view `v`, read afresh: the press or the
/// save it stands for, or why it may not be made.
pub fn pick(v: &Value, id: &str) -> Result<Pick, String> {
    let open = choices(v);
    let Some(c) = open.iter().find(|c| c["id"] == id) else {
        return Err("That is not one of the choices open now.".to_owned());
    };
    if c["enabled"] != true {
        return Err(c["why"]
            .as_str()
            .unwrap_or("That cannot be picked now.")
            .to_owned());
    }
    let (kind, rest) = id.split_at(1);
    match kind {
        // The answer press of the choice's word, as the person.
        "a" => {
            let i: usize = rest
                .parse()
                .map_err(|_| "That is not one of the choices open now.".to_owned())?;
            let a = ANSWERED_BY
                .iter()
                .filter_map(|b| v[*b]["answers"].as_array())
                .flatten()
                .nth(i)
                .ok_or_else(|| "That is not one of the choices open now.".to_owned())?;
            Ok(Pick::Act(
                json!({"issue": v["issue"], "choice": a["choice"], "by": v["you"]}),
            ))
        }
        "p" | "e" => {
            let n: i64 = rest
                .parse()
                .map_err(|_| "That is not one of the choices open now.".to_owned())?;
            if kind == "e" {
                return Ok(Pick::Change(n));
            }
            v["chat"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["id"].as_i64() == Some(n))
                .map(|r| Pick::Act(r["press"].clone()))
                .ok_or_else(|| "That is not one of the choices open now.".to_owned())
        }
        _ => Err("That is not one of the choices open now.".to_owned()),
    }
}
