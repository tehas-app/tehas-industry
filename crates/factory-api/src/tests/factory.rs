//! The factory handle: what each of its methods runs through the backend.
//! The arguments are the ones industry's callers built themselves before
//! the handle, word for word.

use std::future::Future;
use std::io;
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use crate::factory::{
    Backend, Factory, OrderAsk, Output, STATE_CHECK, api_args, order_args, state_unpack_args,
};
use crate::{ChatHost, HostMessageLevel, HostMessageSet, LimitSet, OrderSet};

/// Records each command and answers exit 0 with nothing printed.
#[derive(Default)]
struct Fake {
    ran: Mutex<Vec<(String, Vec<String>)>>,
}

impl Backend for Fake {
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<Output>> + Send {
        self.ran
            .lock()
            .unwrap()
            .push((factory.to_owned(), args.to_vec()));
        async {
            Ok(Output {
                status: Some(0),
                ..Output::default()
            })
        }
    }
}

impl Fake {
    fn last(&self) -> Vec<String> {
        let ran = self.ran.lock().unwrap();
        let (factory, args) = ran.last().expect("a command ran");
        assert_eq!(factory, "acme-web");
        args.clone()
    }

    fn count(&self) -> usize {
        self.ran.lock().unwrap().len()
    }
}

/// Every future here is ready at once, so one poll settles it.
fn now<F: Future>(f: F) -> F::Output {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the fake answers at once"),
    }
}

#[test]
fn each_read_runs_the_arguments_its_callers_built() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    assert_eq!(f.name(), "acme-web");
    let ran = |out: io::Result<Output>| {
        assert!(out.unwrap().ok());
        fake.last()
    };
    assert_eq!(ran(now(f.api())), ["api", "--json"]);
    assert_eq!(ran(now(f.status())), ["status", "--json"]);
    assert_eq!(ran(now(f.limit())), ["limit", "--json"]);
    assert_eq!(ran(now(f.limit_clear())), ["limit", "clear"]);
    assert_eq!(ran(now(f.drain())), ["drain", "--json"]);
    assert_eq!(
        ran(now(f.drain_wait("30"))),
        ["drain", "--wait", "30", "--json"]
    );
    assert_eq!(ran(now(f.state_check())), ["state", "check", "--json"]);
    assert_eq!(ran(now(f.disk(true))), ["disk", "--full", "--json"]);
    assert_eq!(
        ran(now(f.plugin_skills(ChatHost::Wizard))),
        ["plugin", "skills", "--chat", "wizard", "--json"]
    );
    assert_eq!(
        ran(now(f.host_message_list())),
        ["host-message", "list", "--json"]
    );
    assert_eq!(STATE_CHECK, ["state", "check", "--json"]);
    assert_eq!(api_args(), ["api", "--json"]);
}

#[test]
fn an_input_tehas_would_refuse_runs_nothing() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    let no_expiry = LimitSet {
        cycles: 1,
        plan: true,
        for_seconds: 0,
        reason: None,
    };
    assert!(f.limit_set(&no_expiry).is_none());
    assert!(f.history_after("not-a-cursor").is_none());
    assert!(f.history_issue(0).is_none());
    assert!(f.host_message_clear("").is_none());
    assert_eq!(fake.count(), 0);

    let limit = LimitSet {
        for_seconds: 60,
        ..no_expiry
    };
    now(f.limit_set(&limit).unwrap().run()).unwrap();
    assert_eq!(fake.last(), limit.args().unwrap());
    now(f.history_after("1-2-3").unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["history", "--json", "--after", "1-2-3"]);
    now(f.history_issue(12).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["history", "--json", "--issue", "12"]);
    let message = HostMessageSet {
        id: "industry-1".to_owned(),
        level: HostMessageLevel::Warn,
        text: "a word".to_owned(),
        link: None,
    };
    now(f.host_message_set(&message).unwrap().run()).unwrap();
    assert_eq!(fake.last(), message.args().unwrap());
    now(f.host_message_clear("industry-1").unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["host-message", "clear", "industry-1"]);
}

#[test]
fn an_order_ask_carries_json() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    now(f.order(&OrderAsk::Show).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["order", "--json"]);
    now(f.order(&OrderAsk::Clear).unwrap().run()).unwrap();
    assert_eq!(fake.last(), ["order", "clear", "--json"]);
    let set = OrderSet {
        issues: vec![3, 1],
        only: true,
        for_seconds: None,
        reason: None,
    };
    let mut want = set.args().unwrap();
    want.push("--json".to_owned());
    assert_eq!(order_args(&OrderAsk::Set(set.clone())).unwrap(), want);
    now(f.order(&OrderAsk::Set(set)).unwrap().run()).unwrap();
    assert_eq!(fake.last(), want);
}

#[test]
fn unpack_takes_the_archive_on_standard_input() {
    assert_eq!(state_unpack_args(false), ["state", "unpack", "-"]);
    assert_eq!(
        state_unpack_args(true),
        ["state", "unpack", "--rehearse", "-"]
    );
}

#[test]
fn a_backend_without_refresh_or_start_says_so() {
    let fake = Fake::default();
    let f = Factory::new(&fake, "acme-web");
    let refresh = now(f.refresh(7)).unwrap_err();
    assert_eq!(refresh.kind(), io::ErrorKind::Unsupported);
    let start = now(f.start(7)).unwrap_err();
    assert_eq!(start.kind(), io::ErrorKind::Unsupported);
    assert_eq!(fake.count(), 0);
}
