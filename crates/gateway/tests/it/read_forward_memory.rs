//! What `read-forward` and the kernel hold for it while its sides are hostile,
//! under the memory that its unit has. The tests are run by hand, since they
//! need a systemd of the user's own:
//!
//! `cargo nextest run -p gateway -E 'test(read_forward_memory)' --run-ignored only --no-capture`

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

/// The connections to one factory at once.
const EACH: usize = 12;

/// The program in a scope with the unit's memory, and factories beside it.
struct Runs {
    child: Child,
    at: SocketAddr,
    group: PathBuf,
    _dir: testing::TestDir,
}

impl Drop for Runs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Runs {
    /// With `count` factories, `f0.incus` and on, that do `each` with what they
    /// are sent, and `good.incus`, which answers.
    fn start(count: u8, each: fn(TcpStream)) -> Runs {
        let dir = testing::TestDir::new("read-forward-memory");
        let list = dir.path().join("factories");
        let mut text = String::new();
        let mut factory = |name: &str, n: u8, does: fn(TcpStream)| {
            let listener = TcpListener::bind((Ipv4Addr::new(127, 0, 0, 11 + n), 0)).unwrap();
            text += &format!("{name}.incus {}\n", listener.local_addr().unwrap());
            spawn(move || listener.incoming().for_each(|s| does(s.unwrap())));
        };
        for n in 0..count {
            factory(&format!("f{n}"), n, each);
        }
        factory("good", count, |mut stream| {
            let _ = stream.read(&mut [0; 999]);
            let _ = stream.write_all(b"answer");
        });
        std::fs::write(&list, text).unwrap();
        let unit = include_str!("../../../../deploy/system/industry-read-forward.service");
        let memory = unit.lines().find(|line| line.starts_with("MemoryMax="));
        let mut child = Command::new("systemd-run")
            .args(["--user", "--scope", "--quiet", "-p", memory.unwrap()])
            .args(["-p", "MemorySwapMax=0"])
            .arg(env!("CARGO_BIN_EXE_industry-gateway"))
            .args(["read-forward", "--listen", "127.0.0.1:0"])
            .args(["--workshop", "127.0.0.2", "--factories"])
            .arg(&list)
            .env("TOKIO_WORKER_THREADS", "2")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        log.read_line(&mut line).unwrap();
        spawn(move || log.lines().map_while(Result::ok).for_each(drop));
        let group = std::fs::read_to_string(format!("/proc/{}/cgroup", child.id())).unwrap();
        let group = group.trim().trim_start_matches("0::/");
        Runs {
            child,
            at: line.trim_end().rsplit(' ').next().unwrap().parse().unwrap(),
            group: PathBuf::from("/sys/fs/cgroup").join(group),
            _dir: dir,
        }
    }

    /// A connection of the workshop's that asked for `name`.
    fn ask(&self, name: &str) -> TcpStream {
        // The standard library binds no caller, so tokio does.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut stream = runtime.block_on(async {
            let socket = tokio::net::TcpSocket::new_v4().unwrap();
            let workshop = Ipv4Addr::new(127, 0, 0, 2);
            socket.bind((workshop, 0).into()).unwrap();
            socket.connect(self.at).await.unwrap().into_std().unwrap()
        });
        stream.set_nonblocking(false).unwrap();
        let _ = stream.write_all(&hello(name));
        stream
    }

    /// That the program lives and another factory's reader is answered; and
    /// the memory of now is printed.
    fn holds(&mut self, what: &str) {
        let ended = self.child.try_wait().unwrap();
        assert!(ended.is_none(), "{what}: the program was killed: {ended:?}");
        let began = Instant::now();
        let mut got = Vec::new();
        let _ = self.ask("good.incus").read_to_end(&mut got);
        let read = |name: &str| std::fs::read_to_string(self.group.join(name)).unwrap();
        let sock = read("memory.stat");
        let sock = sock.lines().find_map(|l| l.strip_prefix("sock ")).unwrap();
        println!(
            "{what}: {} bytes, {sock} of them the sockets', most {}; a reader had {} bytes in {:?}",
            read("memory.current").trim(),
            read("memory.peak").trim(),
            got.len(),
            began.elapsed(),
        );
        assert_eq!(got, b"answer", "{what}");
    }
}

/// A hello for `name`, written out.
fn hello(name: &str) -> Vec<u8> {
    let sized = |b: &[u8]| [&u16::try_from(b.len()).unwrap().to_be_bytes()[..], b].concat();
    let entry = [vec![0], sized(name.as_bytes())].concat();
    let names = [vec![0, 0], sized(&sized(&entry))].concat();
    let schemes = [vec![0, 13], sized(&sized(&[4, 3]))].concat();
    let body = [
        vec![3, 3],
        vec![7; 32],
        vec![0, 0, 2, 0x13, 1, 1, 0],
        sized(&[names, schemes].concat()),
    ]
    .concat();
    let message = [vec![1, 0], sized(&body)].concat();
    [vec![22, 3, 1], sized(&message)].concat()
}

/// Takes all for 4 s, so that every buffer grows as far as it may, and sends
/// without an end.
fn floods(mut to: TcpStream) {
    let mut from = to.try_clone().unwrap();
    spawn(move || {
        let end = Instant::now() + Duration::from_secs(4);
        let mut buffer = vec![0; 1 << 18];
        while Instant::now() < end && matches!(from.read(&mut buffer), Ok(1..)) {}
        sleep(Duration::from_secs(100));
    });
    spawn(move || while to.write_all(&[7; 1 << 16]).is_ok() {});
}

/// Both sides are hostile, at one factory, at three and at nineteen, which
/// leaves places for the reader.
#[test]
#[ignore = "needs a systemd of the user's own"]
fn floods_from_both_sides_stay_within_the_units_memory() {
    for count in [1, 3, 19] {
        let mut runs = Runs::start(count, floods);
        for n in 0..count {
            for _ in 0..EACH {
                floods(runs.ask(&format!("f{n}.incus")));
            }
        }
        for second in [3, 6, 9] {
            sleep(Duration::from_secs(3));
            runs.holds(&format!("floods, {count} factories, {second} s"));
        }
    }
}

/// The workshop's program alone is hostile: it asks true factories for 6 MiB,
/// takes the first 2 and then nothing, or nothing at all; and its end after
/// the question gives no place back before the bytes are gone.
#[test]
#[ignore = "needs a systemd of the user's own"]
fn answers_that_nobody_takes_stay_within_the_units_memory() {
    fn answers(mut stream: TcpStream) {
        spawn(move || {
            let _ = stream.read(&mut [0; 999]);
            let _ = stream.write_all(&vec![7; 6 << 20]);
            let _ = stream.read(&mut [0; 999]);
        });
    }
    for (first, ends) in [(2 << 20, false), (0, false), (0, true)] {
        let mut runs = Runs::start(19, answers);
        let mut callers = Vec::new();
        for n in 0..19 {
            for _ in 0..EACH {
                let mut caller = runs.ask(&format!("f{n}.incus"));
                if ends {
                    caller.shutdown(std::net::Shutdown::Write).unwrap();
                }
                caller.read_exact(&mut vec![0; first]).unwrap();
                callers.push(caller);
            }
        }
        sleep(Duration::from_secs(4));
        runs.holds(&format!("{first} bytes taken, the caller ended: {ends}"));
    }
}

/// Short answers that nobody takes, one after another at a factory that ends
/// each at once: what the kernel keeps of the old ones is bounded too.
#[test]
#[ignore = "needs a systemd of the user's own"]
fn answers_left_behind_do_not_pile_up() {
    fn answers(mut stream: TcpStream) {
        let _ = stream.read(&mut [0; 999]);
        let _ = stream.write_all(&[7; 200 << 10]);
    }
    let mut runs = Runs::start(8, |stream| {
        spawn(move || answers(stream));
    });
    let began = Instant::now();
    let mut callers = Vec::new();
    while began.elapsed() < Duration::from_secs(45) {
        for n in 0..8 {
            let caller = runs.ask(&format!("f{n}.incus"));
            caller.shutdown(std::net::Shutdown::Write).unwrap();
            callers.push(caller);
        }
        sleep(Duration::from_millis(100));
    }
    runs.holds(&format!("{} callers that took nothing", callers.len()));
}
