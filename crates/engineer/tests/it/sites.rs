//! tehas's fake site, as the engineer's tests build it: a `World` of one
//! project, its changes merged at given times, and the `Site` over it the
//! engineer reads through.

use std::num::NonZeroU32;
use std::sync::Arc;

use engineer::ACTOR;
use tehas_ports::fake::{ChangeSpec, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Bound, Caller, ChangeNo, ChangeState, CommitId, Site};

/// The fixture project.
pub const PROJECT: &str = "acme/web";

/// The factory's own account in these tests, as `TEHAS_BOT_LOGIN` names it.
pub const BOT: &str = "tehas-bot[bot]";

/// A world of the fixture project, its clock at `now`.
pub fn world(now: i64) -> World {
    let w = World::new().named(PROJECT);
    w.set_now(tehas_ports::At::new(now));
    w
}

/// `world` with change `n`, from `head`, opened by `author`, merged at
/// `at`, shaped further by `f`.
pub fn merged(
    world: World,
    n: u64,
    head: &str,
    author: &str,
    at: i64,
    f: impl FnOnce(ChangeSpec) -> ChangeSpec,
) -> World {
    let commit = CommitId::new(format!("{:07x}", 0xabc_0000 + n)).unwrap();
    world.change(n, head, |c| {
        f(c.author(author).state(ChangeState::Merged {
            at: tehas_ports::At::new(at),
            by: None,
            commit: Some(commit),
        }))
    })
}

/// A cycle's change: from issue `issue`'s branch, by the factory.
pub fn cycle(world: World, n: u64, issue: u64, at: i64) -> World {
    merged(
        world,
        n,
        &format!("feature/issue-{issue}-words"),
        BOT,
        at,
        |c| c,
    )
}

/// The site over `world`.
pub fn site(world: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(world))
}

/// The site over `world`, answering every call of `op` with `fault`.
pub fn faulty(world: &World, op: Op, fault: Fault) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(world)).on(op, fault))
}

/// Where a person opens change `n` of `world`, as its site gives it.
pub fn link(world: &World, n: u64) -> String {
    let mut code = FakeSite::new(world)
        .code_host(&ACTOR, Caller::new("test"))
        .unwrap();
    let bound = Bound::from(NonZeroU32::new(10).unwrap());
    let change = code.change(ChangeNo::new(n).unwrap(), bound).unwrap();
    change.digest.link.as_str().to_owned()
}
