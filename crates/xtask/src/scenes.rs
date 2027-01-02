//! `cargo xtask scenes <folder>`: the table of scenes ([`testing::read_scenes`]) played by
//! the factory's own programs, `console` and `tehas-read` of a build of the commit that the
//! table names. Each scene has a home of its own, brought into its state as a person or a
//! fault would do it. A line that they do not bear out is red. The stand-in plays the same
//! table in the tests of `testing`, so it is held to these programs.
//!
//! Nothing here speaks to a read server: `docker` is a script that says that it was asked
//! to run the container, which is as far as a start goes.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use testing::{
    READ_COMMANDS, READ_STATES, ReadScene, ReadSeenScene, TestDir, read_changes, read_commit,
    read_played, read_scene, read_scenes, read_signs, read_stand_in, read_table, read_table_lacks,
    read_then, read_unfit,
};

/// How many scenes are played at once. Most of their time is the wait for a lock.
const AT_ONCE: usize = 16;
/// Longer than any command takes that ends: it waits up to 10 s for the lock.
const ENDS_WITHIN: Duration = Duration::from_secs(60);
/// How long a start is looked at that waits for the clock.
const WAITS_FOR: Duration = Duration::from_secs(6);
/// How the name of a scene's folder begins.
const HOME: &str = "read-scene";
/// The most bytes that the path of a socket has.
const SOCKET_MOST: usize = 107;
/// The longest path of a socket in a scene's home: the one that a server is asked by.
const SOCKET: &str = "tehas/run/read-front/front.sock";
/// The most that a home on a full disk has.
const DISK: &str = "size=256k";

pub fn run(args: &[&str]) -> Result<(), String> {
    let text = read_scenes();
    let table = read_table(&text)?;
    let (folder, prints) = match args {
        [folder] => (folder, false),
        [folder, "--print"] => (folder, true),
        _ => {
            return Err(format!(
                "SKIPPED: no scene was played, and nothing is known of the stand-in. Name the \
                 folder with the programs console and tehas-read of a debug build of \
                 tehas-app/tehas-factory@{}",
                read_commit()
            ));
        }
    };
    let folder = fs::canonicalize(folder).map_err(|e| format!("{folder}: {e}"))?;
    for program in ["console", "tehas-read"] {
        if !folder.join(program).is_file() {
            return Err(format!("no program {program} in {}", folder.display()));
        }
    }
    has_room_for_a_socket(&std::env::temp_dir())?;
    let mut wrong = match prints {
        true => Vec::new(),
        false => read_table_lacks(&table),
    };
    let scenes = to_play(&table);
    let left_out = READ_COMMANDS.len() * READ_STATES.len() - scenes.len();
    let next = AtomicUsize::new(0);
    let played = Mutex::new(vec![None; scenes.len()]);
    std::thread::scope(|threads| {
        for _ in 0..AT_ONCE {
            threads.spawn(|| {
                while let Some((n, (command, state, _))) = {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    scenes.get(n).map(|scene| (n, scene))
                } {
                    let seen = Scene::play(&folder, command, state);
                    played.lock().unwrap()[n] = Some(seen);
                }
            });
        }
    });
    let played = played.into_inner().unwrap();
    for ((command, state, line), seen) in scenes.iter().zip(played) {
        let (seen, unfit) = match seen.unwrap() {
            Ok(seen) => seen,
            Err(why) => {
                wrong.push(format!("{command}, {state}: not played: {why}"));
                continue;
            }
        };
        if prints {
            let ReadSeenScene { exit, answer, then } = &seen;
            println!("{command}\t{state}\t{exit}\t{answer}\t{then}\tyes");
        }
        wrong.extend(
            unfit
                .iter()
                .map(|e| format!("{command}, {state}: its schema: {e}")),
        );
        // The table stands between them, and the two are held to each other too.
        let (stand_in, _) = read_stand_in(command, state);
        if !prints && stand_in != seen && line.is_some_and(|line| !line.is_later) {
            wrong.push(format!(
                "{command}, {state}: the stand-in gives {stand_in:?}, the factory {seen:?}"
            ));
        }
        if let Some(line) = line
            && line.seen != seen
        {
            wrong.push(format!(
                "{command}, {state}: the table says {:?}, the factory {seen:?}",
                line.seen
            ));
        }
    }
    println!(
        "scenes: {} played by the programs of {}, {left_out} left out by their lines. Which commit \
         those programs are of is not known here. The kit is of tehas-app/tehas-factory@{}: where \
         they are too and none differs, the table names that one as played by, now {}",
        scenes.len(),
        folder.display(),
        read_commit(),
        read_played(&text).unwrap_or("by any")
    );
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(format!("{} differ:\n{}", wrong.len(), wrong.join("\n"))),
    }
}

/// Each command in each state that the table does not leave out, with its line.
fn to_play(table: &[ReadScene]) -> Vec<(&'static str, &'static str, Option<&ReadScene>)> {
    let mut scenes = Vec::new();
    for command in READ_COMMANDS {
        for state in READ_STATES {
            let line = read_scene(table, command, state);
            match line {
                Some(line) if line.left_out.is_some() => {}
                // No program is silent by itself.
                None if state == "silent" => {}
                line => scenes.push((command, state, line)),
            }
        }
    }
    scenes
}

/// Err where a scene's home in the folder `temp` would have a socket with too long a path:
/// each server ends then, and no scene of a start says why.
fn has_room_for_a_socket(temp: &Path) -> Result<(), String> {
    // A name as [`TestDir`] makes it, with the most digits that it can have here.
    let home = format!("{HOME}-{}-{}", u32::MAX, u16::MAX);
    let long = temp.join(home).join(SOCKET).as_os_str().len();
    match long <= SOCKET_MOST {
        true => Ok(()),
        false => Err(format!(
            "SKIPPED: no scene was played. The path of a socket in {} would have {long} bytes, and \
             {SOCKET_MOST} is the most: set TMPDIR to a folder with a shorter name",
            temp.display()
        )),
    }
}

/// One home with its programs.
struct Scene {
    dir: TestDir,
    programs: PathBuf,
    /// The loopback address that its server would open its port at, no other scene's.
    at: String,
}

/// How a command ended, by the table's words, and what it printed.
type Ran = (String, String);

impl Scene {
    fn play(
        programs: &Path,
        command: &str,
        state: &str,
    ) -> Result<(ReadSeenScene, Vec<String>), String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let scene = Scene {
            dir: TestDir::new(HOME),
            programs: programs.to_owned(),
            at: format!(
                "127.{}.{}.{}",
                64 + std::process::id() % 64,
                n / 250,
                1 + n % 250
            ),
        };
        let ids = scene.prepare(state)?;
        let id = ids.first().map_or("0a0a0a0a", String::as_str);
        let line = match command {
            "a bad argument" => "read-key list --odd".to_owned(),
            "start" => command.to_owned(),
            command => command.replace("ID", id).replace("NONE", "0dd0dd00"),
        };
        let is_json = command.starts_with("read-");
        let line = if is_json {
            format!("{line} --json")
        } else {
            line
        };
        let looks = ["read-cert show --json", "read-key list --json"];
        let mut lines = vec![line.as_str()];
        if read_changes(command) {
            lines.extend(looks);
        }
        let ran = match state.split('+').any(|part| part == "full") {
            true => scene.on_a_full_disk(&lines)?,
            false => scene.one_by_one(&lines, state)?,
        };
        let (exit, printed) = &ran[0];
        let mut unfit = match is_json {
            true => read_unfit(command, printed),
            false => Vec::new(),
        };
        let answer = match exit.as_str() {
            "0" if is_json => read_signs(command, printed),
            _ => "-".to_owned(),
        };
        let then = match &ran[1..] {
            [show, list] => {
                unfit.extend(read_unfit("read-cert show", &show.1));
                unfit.extend(read_unfit("read-key list", &list.1));
                read_then((&show.0, &show.1), (&list.0, &list.1))
            }
            _ => "-".to_owned(),
        };
        let exit = exit.clone();
        Ok((ReadSeenScene { exit, answer, then }, unfit))
    }

    fn home(&self) -> PathBuf {
        self.dir.join("tehas")
    }

    fn file(&self, name: &str) -> PathBuf {
        self.home().join(name)
    }

    /// Whether a start came as far as the container.
    fn asked(&self) -> PathBuf {
        self.dir.join("docker-ran")
    }

    /// `line`, as the factory's user types it, or its unit for `start`.
    fn command(&self, line: &str) -> Command {
        let mut command = Command::new(self.programs.join("console"));
        match line {
            "start" => command.args(["tehasbot", "read", "serve"]),
            line => command.arg("tehas").args(line.split(' ')),
        };
        let path = format!("{}:/usr/bin:/bin", self.dir.join("bin").display());
        command
            .env_clear()
            .env("PATH", path)
            .env("HOME", &*self.dir)
            .env("TEHAS_HOME", self.home())
            .env("TEHAS_INSTANCE_DIR", self.dir.join("instance"))
            // As the load of the settings hands it on.
            .env("TEHAS_READ_SERVER", "1")
            .env("TEHAS_HOST_ADDR", &self.at)
            // The interface is still being built there, and a debug build takes this.
            .env("TEHAS_TEST_FEATURES", "read-interface")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped());
        command
    }

    /// Runs `command` to its end, or for `within`.
    fn ends(&self, mut command: Command, within: Duration) -> Result<Ran, String> {
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let from = Instant::now();
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => {
                    let out = child.wait_with_output().map_err(|e| e.to_string())?;
                    let exit = status.code().map_or("signal".to_owned(), |s| s.to_string());
                    let printed = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
                    return Ok((exit, printed));
                }
                None if from.elapsed() > within => {
                    child.kill().map_err(|e| e.to_string())?;
                    child.wait().map_err(|e| e.to_string())?;
                    return Ok(("waits".to_owned(), String::new()));
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    fn done(&self, line: &str) -> Result<String, String> {
        match self.ends(self.command(line), ENDS_WITHIN)? {
            (exit, printed) if exit == "0" => Ok(printed),
            (exit, _) => Err(format!("{line} ended with {exit}")),
        }
    }

    fn script(&self, name: &str, text: &str) -> Result<(), String> {
        let folder = self.dir.join("bin");
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let mode = fs::Permissions::from_mode(0o755);
        testing::write_exe(&folder.join(name), text);
        fs::set_permissions(folder.join(name), mode).map_err(|e| e.to_string())
    }

    /// Makes the home, brings it into `state` and gives the ids of its keys.
    fn prepare(&self, state: &str) -> Result<Vec<String>, String> {
        let io = |e: std::io::Error| e.to_string();
        let (dir, clock) = (self.dir.display(), self.dir.join("clock-off"));
        let clock_says = format!(
            "#!/bin/sh\n[ -e '{}' ] && echo no || echo yes\n",
            clock.display()
        );
        self.script("timedatectl", &clock_says)?;
        let docker = format!(
            "#!/bin/sh\ncase $1 in info) echo 4;; run) : > '{dir}/docker-ran'; exit 1;; esac\n"
        );
        self.script("docker", &docker)?;
        fs::create_dir_all(self.file("libexec")).map_err(io)?;
        fs::create_dir_all(self.dir.join("instance")).map_err(io)?;
        let front = self.programs.join("tehas-read");
        std::os::unix::fs::symlink(front, self.file("libexec/tehas-read")).map_err(io)?;
        let digest = format!("CADDY_DIGEST=sha256:{}\n", "0a".repeat(32));
        fs::write(self.file("versions.env"), digest).map_err(io)?;
        if state == "new" {
            return Ok(Vec::new());
        }

        self.done("read-cert make --json")?;
        let key = || {
            let made = self.done("read-key make --name industry-watch --rights status --json")?;
            let made: serde_json::Value = serde_json::from_str(&made).map_err(|e| e.to_string())?;
            let id = made["id"].as_str().ok_or("a key without an id")?;
            Ok::<String, String>(id.to_owned())
        };
        let (list, log) = (self.file("read/keys.json"), self.file("read-log/keys.log"));
        let (current, next) = (self.file("read/current.pem"), self.file("read/next.pem"));
        let alive = self.file("read/alive");
        let mut ids = vec![key()?];
        let short = fs::read(&list).map_err(io)?;
        ids.push(key()?);
        for part in state.split('+') {
            match part {
                "ready" | "full" | "locked" | "no-home" | "no-setting" => {}
                "list-lost" => fs::remove_file(&list).map_err(io)?,
                "log-lost" => fs::remove_file(&log).map_err(io)?,
                "both-lost" => {
                    fs::remove_file(&list).map_err(io)?;
                    fs::remove_file(&log).map_err(io)?;
                }
                "list-short" => fs::write(&list, &short).map_err(io)?,
                "list-broken" => fs::write(&list, "{").map_err(io)?,
                "log-broken" => fs::write(&log, "no line of it\n").map_err(io)?,
                "closed" => {
                    fs::remove_file(&log).map_err(io)?;
                    self.done("read-key list --json")?;
                }
                "no-keys" => drop(self.done("read-key remove --all --json")?),
                "key-ended" => edit(&list, "ends", &format!("{:?}", time(-3600).trim()))?,
                "key-unknown" => edit(&list, "rights", r#"["odd"]"#)?,
                "key-back" => {
                    let before = fs::read(&list).map_err(io)?;
                    self.done(&format!("read-key remove {} --json", ids[0]))?;
                    fs::write(&list, before).map_err(io)?;
                }
                "cert-none" => fs::remove_file(&current).map_err(io)?,
                "cert-broken" => fs::write(&current, "no certificate\n").map_err(io)?,
                "cert-old" => self.ends_in(&current, 3)?,
                "cert-ended" => self.ends_in(&current, -1)?,
                "cert-waits" => drop(self.done("read-cert make --json")?),
                "cert-waits-alone" => {
                    self.done("read-cert make --json")?;
                    fs::remove_file(&current).map_err(io)?;
                }
                "cert-waits-no-key" => {
                    self.done("read-key remove --all --json")?;
                    self.done("read-cert make --json")?;
                }
                "next-broken-alone" => {
                    fs::rename(&current, &next).map_err(io)?;
                    fs::write(&next, "no certificate\n").map_err(io)?;
                }
                "old" => fs::write(&alive, time(-2 * 3600)).map_err(io)?,
                "ahead" => fs::write(&alive, time(3600)).map_err(io)?,
                "missing" => fs::remove_file(&alive).map_err(io)?,
                "time-broken" => fs::write(&alive, "no time\n").map_err(io)?,
                "clock" => fs::write(&clock, "").map_err(io)?,
                "refused" => {
                    let none = fs::Permissions::from_mode(0o000);
                    fs::set_permissions(self.file("read"), none).map_err(io)?;
                }
                other => return Err(format!("nobody knows how to make the state {other}")),
            }
        }
        Ok(ids)
    }

    /// Puts a certificate that ends in `days` in the place of `current`. The factory makes
    /// none for so short a time, and reads the times of one from the file alone.
    fn ends_in(&self, current: &Path, days: i64) -> Result<(), String> {
        let at = |days: i64| {
            let at = chrono::Utc::now() + chrono::TimeDelta::days(days);
            at.format("%Y%m%d%H%M%SZ").to_string()
        };
        let (key, cert) = (self.dir.join("old-key.pem"), self.dir.join("old-cert.pem"));
        let mut openssl = Command::new("openssl");
        openssl
            .args(["req", "-x509", "-newkey", "ec", "-nodes"])
            .args(["-pkeyopt", "ec_paramgen_curve:P-256"])
            .args(["-subj", "/CN=tehas-read"])
            .args(["-not_before", &at(days - 90), "-not_after", &at(days)])
            .arg("-keyout")
            .arg(&key)
            .arg("-out")
            .arg(&cert);
        let out = openssl.output().map_err(|e| format!("openssl: {e}"))?;
        if !out.status.success() {
            return Err(format!("openssl: {}", String::from_utf8_lossy(&out.stderr)));
        }
        let mut file = fs::read(key).map_err(|e| e.to_string())?;
        file.extend(fs::read(cert).map_err(|e| e.to_string())?);
        fs::write(current, file).map_err(|e| e.to_string())
    }

    /// The first of `lines` in the state, and the others, which look after it, by somebody
    /// who has a home and meets no lock.
    fn one_by_one(&self, lines: &[&str], state: &str) -> Result<Vec<Ran>, String> {
        let mut first = self.command(lines[0]);
        if state == "no-home" {
            first.env_remove("HOME").env_remove("TEHAS_HOME");
        }
        if state == "no-setting" {
            first.env_remove("TEHAS_READ_SERVER");
        }
        let held = match state {
            "locked" => Some(self.locked()?),
            _ => None,
        };
        let within = match state == "clock" && lines[0] == "start" {
            true => WAITS_FOR,
            false => ENDS_WITHIN,
        };
        let mut ran = vec![self.ends(first, within)?];
        if self.asked().exists() {
            ran[0].0 = "opens".to_owned();
        }
        drop(held);
        for line in &lines[1..] {
            ran.push(self.ends(self.command(line), ENDS_WITHIN)?);
        }
        if state == "refused" {
            let own = fs::Permissions::from_mode(0o700);
            fs::set_permissions(self.file("read"), own).map_err(|e| e.to_string())?;
        }
        Ok(ran)
    }

    /// The factory's lock, held by another program until this goes.
    fn locked(&self) -> Result<Held, String> {
        let is_held = self.dir.join("held");
        let mut flock = Command::new("flock");
        // One process, so that the lock goes with it.
        flock.arg("--no-fork");
        flock.arg(self.file("read-log/lock")).args(["sh", "-c"]);
        flock.arg(format!(": > '{}'; exec sleep 120", is_held.display()));
        let held = Held(flock.spawn().map_err(|e| e.to_string())?);
        let from = Instant::now();
        while !is_held.exists() {
            if from.elapsed() > ENDS_WITHIN {
                return Err("the lock was not had".to_owned());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(held)
    }

    /// Runs `lines` where the home is a small disk of its own with no room left, in a
    /// namespace of its own.
    fn on_a_full_disk(&self, lines: &[&str]) -> Result<Vec<Ran>, String> {
        let (home, dir) = (self.home(), self.dir.display().to_string());
        let mut script = format!(
            "set -e; cp -a '{0}' '{dir}/kept'; mount -t tmpfs -o {DISK},mode=755 none '{0}'; \
             cp -a '{dir}/kept/.' '{0}'; set +e; cat /dev/zero > '{0}/fill' 2>/dev/null; ",
            home.display()
        );
        for (n, line) in lines.iter().enumerate() {
            let command = self.command(line);
            let words: Vec<String> = std::iter::once(command.get_program())
                .chain(command.get_args())
                .map(|word| format!("'{}'", word.to_string_lossy()))
                .collect();
            script.push_str(&format!(
                "{} > '{dir}/out{n}'; echo $? > '{dir}/exit{n}'; ",
                words.join(" ")
            ));
        }
        let own = self.command("start");
        let mut unshare = Command::new("unshare");
        unshare
            .args(["--user", "--map-root-user", "--mount", "sh", "-c", &script])
            .env_clear()
            .envs(
                own.get_envs()
                    .filter_map(|(name, value)| Some((name, value?))),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.ends(unshare, ENDS_WITHIN)?;
        let read =
            |name: String| fs::read_to_string(self.dir.join(name)).map_err(|e| e.to_string());
        let mut ran = Vec::new();
        for n in 0..lines.len() {
            ran.push((
                read(format!("exit{n}"))?.trim().to_owned(),
                read(format!("out{n}"))?,
            ));
        }
        if self.asked().exists() {
            ran[0].0 = "opens".to_owned();
        }
        Ok(ran)
    }
}

struct Held(std::process::Child);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Puts `to`, as JSON has it, for the field `name` of the first key in the file `list`.
fn edit(list: &Path, name: &str, to: &str) -> Result<(), String> {
    let text = fs::read(list).map_err(|e| e.to_string())?;
    let mut all: serde_json::Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
    let field = all["keys"][0].get_mut(name);
    let field = field.ok_or_else(|| format!("the first key of the list has no {name}"))?;
    *field = serde_json::from_str(to).map_err(|e| e.to_string())?;
    fs::write(list, all.to_string()).map_err(|e| e.to_string())
}

/// The time in `seconds`, as the factory writes it.
fn time(seconds: i64) -> String {
    let at = chrono::Utc::now() + chrono::TimeDelta::seconds(seconds);
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true) + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scene is passed over only by its own line: a run that plays none would be green and
    /// say nothing of the factory's programs.
    #[test]
    fn every_scene_is_played_that_its_line_does_not_leave_out() {
        let table = read_scenes();
        let table = read_table(&table).unwrap();
        let scenes = to_play(&table);
        for command in READ_COMMANDS {
            for state in READ_STATES {
                let line = read_scene(&table, command, state);
                let is_left_out = match line {
                    Some(line) => line.left_out.is_some(),
                    None => state == "silent",
                };
                let is_played = scenes.iter().any(|(c, s, _)| (*c, *s) == (command, state));
                assert_eq!(is_played, !is_left_out, "{command}, {state}");
            }
        }
        assert!(!scenes.is_empty() && scenes.len() < READ_COMMANDS.len() * READ_STATES.len());
    }

    /// In a folder with a long name no server could make its socket: that is one line,
    /// before any scene is played.
    #[test]
    fn a_long_folder_for_temporary_files_is_told_in_one_line() {
        assert_eq!(has_room_for_a_socket(Path::new("/tmp")), Ok(()));
        let long = format!("/{}", "a".repeat(80));
        let why = has_room_for_a_socket(Path::new(&long)).unwrap_err();
        assert!(
            why.starts_with("SKIPPED") && why.contains("TMPDIR"),
            "{why}"
        );
        assert!(!why.contains('\n') && why.contains(&long), "{why}");
    }
}
