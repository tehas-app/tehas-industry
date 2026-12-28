//! Each way back and a destroy, cut off anywhere, and the run after it too.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use factory_api::factory::{Backend, Output};
use provision::create::Runner;
use provision::layout::READ_FORWARD;

use super::leaving::*;
use super::*;
use crate::read::{gone, leave, moved_back};

/// Counts the steps, and ends the run at the one it is set to.
#[derive(Clone)]
struct Steps(Arc<(AtomicUsize, AtomicUsize)>);

impl Steps {
    fn new() -> Steps {
        Steps(Arc::new((
            AtomicUsize::new(0),
            AtomicUsize::new(usize::MAX),
        )))
    }

    fn step(&self) {
        if self.0.0.fetch_add(1, SeqCst) + 1 == self.0.1.load(SeqCst) {
            resume_unwind(Box::new("cut"));
        }
    }

    /// `work` as far as the step `cut`: None where it was cut off.
    fn run<T>(&self, cut: usize, work: impl Future<Output = T>) -> Option<T> {
        self.0.0.store(0, SeqCst);
        self.0.1.store(cut, SeqCst);
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        let runtime = runtime.enable_all().build().unwrap();
        catch_unwind(AssertUnwindSafe(|| runtime.block_on(work))).ok()
    }
}

struct Cut<'a, T>(&'a T, Steps);

impl Runner for Cut<'_, Host> {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.1.step();
        self.0.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.1.step();
        self.0.run(program, args)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.0.machines
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.0.machines
    }
}

impl Backend for Cut<'_, Factories> {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        self.1.step();
        self.0.run(factory, args).await
    }
}

fn set(l: &Layout, steps: &Steps) -> Host {
    let host = Host::new(l);
    let own = steps.clone();
    host.machines.guest(move |_, _, _, _| {
        own.step();
        None
    });
    host
}

/// A record is sound at every cut, and where it says HTTPS the way there is
/// whole: a forwarder that goes before the records say MCP leaves the readers
/// with nothing.
fn each_reader_has_its_way(host: &Host, l: &Layout, when: &str) {
    for name in ["acme", "beta", "gamma"] {
        if road(l, name).unwrap() == Road::Mcp {
            continue;
        }
        let off = format!("systemctl disable --now {READ_FORWARD}");
        assert!(!host.done.borrow().contains(&off), "{when}: {name}");
        assert!(host.fence().1.contains("8483"), "{when}");
        assert!(list(l).contains(&format!("{name}.incus")), "{when}");
        let keys = host.keys.lock().unwrap();
        assert!(keys.iter().any(|k| k.starts_with(name)), "{when}");
    }
}

#[test]
fn a_way_back_of_industry_that_is_cut_twice_is_ended_by_the_next() {
    let run = |host: &Host, l: &Layout, steps: &Steps, cut| {
        let factories = Factories::with(Some(r#","read-interface""#));
        let (r, f) = (Cut(host, steps.clone()), Cut(&factories, steps.clone()));
        let own = mark();
        let (m, mut say) = (&host.machines, |_: &str| ());
        steps.run(cut, leave(&r, m, l, true, &f, Some(&own), &mut say))
    };
    let mut pairs = 0;
    for one in 1.. {
        for two in 1.. {
            let (_dir, l) = self::host();
            let steps = Steps::new();
            let host = set(&l, &steps);
            if run(&host, &l, &steps, one).is_some() {
                assert!(one > 20 && pairs > 200, "{one} {pairs}");
                return;
            }
            each_reader_has_its_way(&host, &l, &format!("{one}"));
            let through = run(&host, &l, &steps, two);
            each_reader_has_its_way(&host, &l, &format!("{one} {two}"));
            if through.is_none() {
                let last = run(&host, &l, &steps, usize::MAX);
                assert_eq!(last, Some(Ok(())), "{one} {two}");
            }
            is_out(&host, &l, &format!("{one} {two}"));
            pairs += 1;
            if through.is_some() {
                break;
            }
        }
    }
}

#[test]
fn a_way_back_of_a_factory_and_a_destroy_that_are_cut_are_ended_by_the_next() {
    for destroy in [false, true] {
        for one in 1.. {
            let (_dir, l) = self::host();
            let steps = Steps::new();
            let host = set(&l, &steps);
            let factories = Factories::with(Some(""));
            let f = Cut(&factories, steps.clone());
            let run = |cut| {
                steps.run(cut, async {
                    match destroy {
                        true => gone(&l, &host.machines, "acme").await,
                        false => moved_back(&l, &host.machines, &f, "acme").await,
                    }
                })
            };
            let through = run(one).is_some();
            run(usize::MAX).unwrap().unwrap();
            let keys = host.keys.lock().unwrap().clone();
            assert!(!keys.iter().any(|k| k.starts_with("acme")), "{one}");
            assert_eq!(list(&l), "beta.incus 192.0.2.22:8083\n", "{one}");
            let want = match destroy {
                true => Err(RecordError::Missing),
                false => Ok(Road::Mcp),
            };
            assert_eq!(road(&l, "acme"), want, "{one}");
            if through {
                assert!(one > 3, "{one}");
                break;
            }
        }
    }
}

/// The record goes before the name. The other way round a run that was cut off
/// between leaves a record that no destroy looks for, and a factory of that name
/// is taken for one that was read.
#[tokio::test]
async fn a_destroy_forgets_the_name_last() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let open = |mode| {
        fs::set_permissions(l.read_records(), fs::Permissions::from_mode(mode)).unwrap();
    };
    // Nothing goes out of the folder of the records.
    open(0o555);
    let said = gone(&l, &host.machines, "acme").await;
    open(0o755);
    said.unwrap_err();
    let names = || fs::read_to_string(l.read_known()).unwrap();
    assert_eq!(names(), "acme\nbeta\ngamma\n");
    gone(&l, &host.machines, "acme").await.unwrap();
    assert_eq!(names(), "beta\ngamma\n");
    assert!(!l.read_records().join("acme").exists());
}
