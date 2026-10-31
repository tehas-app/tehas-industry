//! A fake `Facts`: it answers what the test gives it and counts what it was
//! asked.

#![allow(dead_code)]

use std::sync::Mutex;

use concierge::gate::State;
use concierge::reach::{Facts, Gated};
use serde_json::{Value, json};

pub struct FakeFacts {
    pub asked: Mutex<Vec<String>>,
    pub answer: Result<Value, String>,
    pub closed: Mutex<Vec<String>>,
}

impl Default for FakeFacts {
    fn default() -> FakeFacts {
        FakeFacts::answering(json!({"state": "open", "source": "test", "untrusted": true}))
    }
}

impl FakeFacts {
    pub fn answering(v: Value) -> FakeFacts {
        FakeFacts {
            asked: Mutex::new(Vec::new()),
            answer: Ok(v),
            closed: Mutex::new(Vec::new()),
        }
    }

    pub fn failing(words: &str) -> FakeFacts {
        FakeFacts {
            asked: Mutex::new(Vec::new()),
            answer: Err(words.to_owned()),
            closed: Mutex::new(Vec::new()),
        }
    }

    /// Closes `factory`'s gate. Every factory here starts open.
    pub fn close(&self, factory: &str) {
        self.closed.lock().unwrap().push(factory.to_owned());
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn give(&self, what: String) -> Result<Value, String> {
        self.asked.lock().unwrap().push(what);
        self.answer.clone()
    }
}

impl Facts for FakeFacts {
    async fn overview(&self, factory: &str) -> Result<Value, String> {
        self.give(format!("overview {factory}"))
    }

    async fn issue(&self, factory: &str, number: u64) -> Result<Value, String> {
        self.give(format!("issue {factory} {number}"))
    }

    async fn search(&self, factory: &str, words: &str) -> Result<Value, String> {
        self.give(format!("search {factory} {words}"))
    }
}

impl Gated for FakeFacts {
    fn state(&self, factory: &str) -> State {
        if self.closed.lock().unwrap().iter().any(|f| f == factory) {
            State::Closed {
                why: "test".to_owned(),
                since: 0,
            }
        } else {
            State::Open { checked: 0 }
        }
    }

    async fn recheck(&self, factory: &str, _now: i64) -> State {
        Gated::state(self, factory)
    }
}
