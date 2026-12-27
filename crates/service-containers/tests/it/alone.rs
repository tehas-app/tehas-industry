//! One run at a time over the workshop's container.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use provision::layout::Layout;
use service_containers::workshop::{Alone, ServedBy, Stop, alone, in_turn};

use crate::program::run_served_by;
use crate::workshop::{World, fake, fix_repo_answers, fresh, full_world};

fn lock_of(w: &World) -> PathBuf {
    w.l.root.join("run/industry-workshop.lock")
}

/// What refuses a run of `create` now, and whether that run asked anything of
/// the container or the host.
fn refused(by: ServedBy, w: &World) -> String {
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, w);
    let Err(Stop::Failed(why)) = run_served_by(by, &f, w) else {
        panic!("two runs at once");
    };
    let ran = f.ran();
    assert!(ran.is_empty(), "{ran:#?}");
    why
}

/// From its first step to its last a run has the container alone, whichever
/// of them gives the people's address to the program and whichever takes it
/// away. The other is told who has it, and goes through once that has ended.
#[test]
fn a_run_of_create_has_the_container_alone_to_its_end() {
    use ServedBy::{Program, Workshop};
    for (first, second) in [
        (Program, Workshop),
        (Workshop, Program),
        (Workshop, Workshop),
    ] {
        let w = full_world();
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        let mut asked = 0;
        crate::program::run_saying(first, &f, &w, &mut |line| {
            asked += 1;
            let why = refused(second, &w);
            let named = format!(
                "another run is at work on the workshop's container: industry workshop create, \
                 process {}. This one changed nothing there: run it again when that one has \
                 ended",
                std::process::id()
            );
            assert!(why.starts_with(&named), "at {line}: {why}");
        })
        .unwrap();
        assert!(asked > 9, "{asked}");
        let mode = std::fs::metadata(lock_of(&w)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        run_served_by(second, &f, &w).unwrap();
    }
}

/// A run that fails lets go as one that goes through does.
#[test]
fn a_run_that_fails_leaves_the_container_free() {
    let w = full_world();
    let f = fake();
    fresh(&f);
    // The settings checkout gives no answer.
    assert!(run_served_by(ServedBy::Workshop, &f, &w).is_err());
    assert!(lock_of(&w).is_file());
    assert!(alone(&w.l, "upgrade").is_ok());
}

/// Where [`a_killed_run_leaves_the_container_free`]'s child holds it.
const CHILD: &str = "INDUSTRY_TEST_ALONE_CHILD";

/// A run killed with SIGKILL leaves the lock's file, and the next has nobody
/// to wait for. The child is this test again.
#[test]
fn a_killed_run_leaves_the_container_free() {
    if let Some(root) = std::env::var_os(CHILD) {
        let l = Layout::under(std::path::Path::new(&root));
        let _alone = alone(&l, "workshop create").unwrap_or_else(|_| panic!("not free"));
        std::fs::write(l.root.join("said"), "").unwrap();
        loop {
            std::thread::park();
        }
    }
    let w = full_world();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "alone::a_killed_run_leaves_the_container_free"])
        .env(CHILD, &w.l.root)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while !w.l.root.join("said").exists()
        && child.try_wait().unwrap().is_none()
        && std::time::Instant::now() < until
    {
        std::thread::sleep(Duration::from_millis(10));
    }
    let held = alone(&w.l, "upgrade");
    let pid = child.id();
    child.kill().unwrap();
    child.wait().unwrap();
    let Err(Stop::Failed(why)) = held else {
        panic!("the child never had it");
    };
    assert!(why.contains(&format!("create, process {pid}.")), "{why}");
    assert!(lock_of(&w).is_file(), "its file stays");
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, &w);
    run_served_by(ServedBy::Workshop, &f, &w).unwrap();
}

fn why(refused: Result<Alone, Stop>) -> String {
    match refused {
        Err(Stop::Failed(why)) => why,
        Err(Stop::Settings(why)) => panic!("a setting: {why}"),
        Ok(_) => panic!("not refused"),
    }
}

/// What `run` gives, or a panic where it takes longer than any run that does not
/// wait.
fn at_once<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || tell.send(run()));
    let waited = "it waits, and nobody told it to";
    told.recv_timeout(Duration::from_secs(20)).expect(waited)
}

/// A run that has no turn to wait for is refused at once.
#[test]
fn a_second_run_is_refused_and_does_not_wait() {
    let w = full_world();
    let _held = alone(&w.l, "upgrade").unwrap();
    let l = w.l.clone();
    let refused = at_once(move || why(alone(&l, "workshop create")));
    let named = format!("industry upgrade, process {}.", std::process::id());
    assert!(refused.contains(&named), "{refused}");
}

/// A link at the lock's place is not followed: whoever could put one there
/// would have two runs hold two files.
#[test]
fn the_lock_follows_no_link() {
    let w = full_world();
    let at = lock_of(&w);
    let other = w.l.root.join("other");
    std::fs::write(&other, "").unwrap();
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&other, &at).unwrap();
    let refused = why(alone(&w.l, "upgrade"));
    assert!(refused.contains("not a file"), "{refused}");
    let refused = why(in_turn(&w.l, "upgrade", Duration::ZERO, &mut |_| {}));
    assert!(refused.contains("not a file"), "{refused}");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "");
}

/// A run in its turn says at once for whom it waits and how long at most, has
/// the container once that one has ended, and is refused when the time is over.
/// With nobody at work it takes the lock as any other run.
#[test]
fn a_run_in_its_turn_waits_for_the_one_at_work() {
    let w = full_world();
    let long = Duration::from_secs(2 * 60);
    let quiet = &mut |line: &str| panic!("{line}");
    let first = in_turn(&w.l, "upgrade", long, quiet).unwrap();
    why(alone(&w.l, "workshop create"));

    let mut said = Vec::new();
    let mut held = Some(first);
    let second = in_turn(&w.l, "workshop create", long, &mut |line| {
        said.push(line.to_owned());
        held = None;
    })
    .unwrap();
    let pid = std::process::id();
    assert_eq!(
        said,
        [format!(
            "waiting for the run at work on the workshop's container: industry upgrade, process \
             {pid}, 2 minutes at most"
        )]
    );
    why(alone(&w.l, "secrets unset"));

    let refused = why(in_turn(&w.l, "upgrade", Duration::ZERO, &mut |_| {}));
    let named = format!("industry workshop create, process {pid}. This one changed nothing");
    assert!(refused.contains(&named), "{refused}");
    drop(second);
}

/// `create` takes the lock of the proxy's names while it has the container's,
/// and never the other way round.
#[test]
fn create_takes_the_names_after_the_container() {
    use ServedBy::{Program, Workshop};
    for by in [Program, Workshop] {
        let w = full_world();
        let answers = provision::layout::Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names: Some("example".to_owned()),
        };
        provision::layout::save(&w.l, &answers).unwrap();
        std::fs::create_dir_all(w.l.names_lock().parent().unwrap()).unwrap();
        let mut names = Some(files::Lock::new().take(&w.l.names_lock()).unwrap());
        let f = fake();
        fresh(&f);
        fix_repo_answers(&f, &w);
        crate::program::run_saying(by, &f, &w, &mut |line| {
            if line.contains("waiting for it") {
                why(alone(&w.l, "secrets unset"));
                names = None;
            }
        })
        .unwrap();
        assert!(names.is_none(), "it never asked for the names");
    }
}
