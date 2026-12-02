//! What the industry would run for a limit or a host message, asked through
//! the factory handle as the loop asks it (`Factory::limit_set`,
//! `Factory::host_message_set`): None when tehas would refuse it, and then
//! nothing runs.

use std::io;
use std::sync::Mutex;

use factory_api::factory::{Asked, Backend, Factory, Output};
use factory_api::{HostMessageSet, LimitSet};

/// A backend that keeps the arguments of the one command it runs.
#[derive(Default)]
struct Kept(Mutex<Option<Vec<String>>>);

impl Backend for Kept {
    async fn run(&self, _factory: &str, args: &[String]) -> io::Result<Output> {
        *self.0.lock().unwrap() = Some(args.to_vec());
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}

/// Runs `asked` and gives back the arguments `kept` was handed.
fn ran(asked: Asked<'_, Kept>, kept: &Kept) -> Vec<String> {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(asked.run())
        .unwrap();
    kept.0.lock().unwrap().take().unwrap()
}

/// The arguments the loop would run for `limit`.
pub fn limit_args(limit: &LimitSet) -> Option<Vec<String>> {
    let kept = Kept::default();
    let asked = Factory::new(&kept, "acme").limit_set(limit)?;
    Some(ran(asked, &kept))
}

/// The arguments the loop would run for `message`.
pub fn message_args(message: &HostMessageSet) -> Option<Vec<String>> {
    let kept = Kept::default();
    let asked = Factory::new(&kept, "acme").host_message_set(message)?;
    Some(ran(asked, &kept))
}
