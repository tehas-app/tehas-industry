//! `industry obeya create` (tehas-obeya's spec `2026-11-18-obeya.md`, "How
//! industry runs it"): the Incus system container `obeya` that runs
//! `tehas-obeya`. The Obeya item in each factory's menu comes from the host
//! bridge, which the workshop answers for each factory it serves Obeya for,
//! so no factory is touched here. This is `wizard create` with Obeya's names,
//! and one difference: Obeya is released from its own repository, so its
//! program comes from the release `[obeya.release]` pins, checked against
//! the public key that names, not from industry's tarball.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings, the secrets and the release key. Then:
//!
//! 1. With Obeya on for any factory: the pinned release, downloaded once
//!    into industry's home and checked on every run against its `.sha256`
//!    and Obeya's key, and its program unpacked from it, the one file it may
//!    hold ([`unpack`]); [`container_steps`], the container at
//!    its fixed address on the bridge, which Caddy lets reach the workshop's
//!    `/obeya/*` and nothing else; then [`steps`] and [`start_steps`] unless
//!    the container says it has applied exactly them (a digest); Caddy's
//!    names. With Obeya on for no factory, a container that is there is
//!    turned off.
//! 2. The workshop is asked which factories it serves Obeya for. One it does
//!    not serve yet is named, so the workshop is restarted.
//!
//! Every secret reaches the container on a command's standard input, never
//! on its command line (AGENTS.md rule 5).

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde_json::json;
use settings::Settings;
use settings::envfile::value_of;
use settings::view::obeya::{Obeya, Release};
use sha2::{Digest, Sha256};

use crate::workshop::{
    PUT_SH, Put, Stop, asked, dir_in, exec_in, incus, isolated_steps, push_program, put_in,
    strings, unless, word,
};
use provision::create::{self, Runner, Step, run_steps};
use provision::layout::Layout;
use settings::bridge::obeya_address;

/// The container, and the user that runs the service in it.
pub const CONTAINER: &str = settings::view::obeya::NAME;
pub const USER: &str = "obeya";
/// The service's state: the shared store and each person's.
pub const STATE: &str = "/var/lib/tehas-obeya";
/// What the service reads and cannot write: root's, read through its group.
const SETTINGS: &str = "/etc/tehas-obeya";
/// What `tehas-obeya serve` reads.
pub const CONFIG: &str = "/etc/tehas-obeya/config.json";
/// The secrets the service reads, as files of mode 640 named by their
/// variables.
pub const SECRETS: &str = "/etc/tehas-obeya/secrets";
/// `INDUSTRY_OBEYA_KEY` for the unit's environment, which systemd reads as
/// root before the service starts. Only root reads the file.
pub const KEY_FILE: &str = "/etc/tehas-obeya/key.env";
/// The digest of what the last run wrote, last of all.
const APPLIED: &str = "/var/lib/tehas-obeya.applied";
/// The program, from Obeya's release.
pub const PROGRAM: &str = provision::layout::release::OBEYA_PROGRAM;
const UNIT: &str = "tehas-obeya.service";
/// The filter that keeps the container at its address: Caddy trusts it.
const FILTERED: &str = "security.ipv4_filtering=true";
const DROP_INS: &str = "/etc/systemd/system/tehas-obeya.service.d";
/// See `concierge::BOOTS`: the same container without nesting needs the same
/// two rules to boot.
const BOOTS: &str = "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,";
const BOOTED_SH: &str = "until s=\"$(systemctl is-system-running 2>/dev/null)\"; \
    [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done";
const BOOT_WAIT: &str = "180";
const STATUS_SH: &str = "cat /proc/$(systemctl show -p MainPID --value tehas-obeya.service)/status";
/// Obeya keeps no checkout: its trusted roots are all it needs.
const PACKAGES: [&str; 1] = ["ca-certificates"];
const HAS_ROOTS: &str = "test -s /etc/ssl/certs/ca-certificates.crt";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct ObeyaMachine<'a> {
    pub image: &'a str,
    /// The directory that holds the program.
    pub bin: &'a Path,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
}

/// A directory only root writes and the service's group reads.
fn root_dir(path: &str, group: &str, mode: &str) -> Step {
    unless(
        incus(
            &format!("make {path}"),
            exec_in(
                CONTAINER,
                &["install", "-d", "-m", mode, "-o", "root", "-g", group, path],
            ),
        ),
        exec_in(CONTAINER, &["test", "-d", path]),
    )
}

/// The container, its trusted roots, its user and its directories. As the
/// wizard's: no shell for its user, and no setuid file left.
pub fn container_steps(image: &str, address: Ipv4Addr) -> Vec<Step> {
    let pinned = format!("ipv4.address={address}");
    let mut steps = isolated_steps(
        CONTAINER,
        image,
        &["limits.cpu=1", "limits.memory=1GiB", BOOTS],
        &[pinned.clone(), FILTERED.to_owned()],
    );
    // Both, on every run: a filter turned off by hand would let the
    // container take another address, and Caddy trusts this one.
    let at_address = format!(
        "test \"$(incus config device get {CONTAINER} eth0 ipv4.address)\" = {address} && \
         test \"$(incus config device get {CONTAINER} eth0 security.ipv4_filtering)\" = true"
    );
    let mut install = strings(&[
        "exec",
        CONTAINER,
        "--env",
        "DEBIAN_FRONTEND=noninteractive",
        "--",
        "apt-get",
        "install",
        "-y",
        "-q",
        "--no-install-recommends",
    ]);
    install.extend(strings(&PACKAGES));
    let has_roots = exec_in(CONTAINER, &["sh", "-c", HAS_ROOTS]);
    steps.extend([
        incus(
            "fix its address on the bridge",
            strings(&[
                "config", "device", "set", CONTAINER, "eth0", &pinned, FILTERED,
            ]),
        )
        .unless_cmd("sh", &["-c", &at_address]),
        incus(
            "wait for the boot to end",
            exec_in(CONTAINER, &["timeout", BOOT_WAIT, "sh", "-c", BOOTED_SH]),
        ),
        unless(
            incus(
                "refresh the package index",
                exec_in(CONTAINER, &["apt-get", "update", "-q"]),
            ),
            has_roots.clone(),
        ),
        unless(incus("install the trusted roots", install), has_roots),
        incus(
            "leave no setuid file in the container",
            exec_in(
                CONTAINER,
                &[
                    "find", "/", "-xdev", "-type", "f", "-perm", "/6000", "-exec", "chmod", "ug-s",
                    "{}", "+",
                ],
            ),
        ),
        unless(
            incus(
                "make Obeya's user",
                exec_in(
                    CONTAINER,
                    &[
                        "useradd",
                        "--system",
                        "--home-dir",
                        STATE,
                        "--no-create-home",
                        "--shell",
                        "/usr/sbin/nologin",
                        USER,
                    ],
                ),
            ),
            exec_in(CONTAINER, &["id", "-u", USER]),
        ),
        // Obeya keeps its state 0700 itself; the directory is its own.
        dir_in(CONTAINER, USER, STATE, "0700"),
        root_dir(SETTINGS, USER, "0750"),
        root_dir(SECRETS, USER, "0750"),
    ]);
    steps
}

/// `p`, root's, read through the service's group, or root's alone when its
/// mode says so.
fn put_read(p: &Put) -> Step {
    let owner = format!("{}:{USER}", p.owner);
    incus(
        &format!("write {}", p.path),
        exec_in(
            CONTAINER,
            &["sh", "-c", PUT_SH, "put", &p.path, &owner, p.mode],
        ),
    )
    .input(p.text.clone())
}

fn secret_name(path: &str) -> Option<&str> {
    path.strip_prefix(SECRETS)?.strip_prefix('/')
}

/// `find` over the secrets, leaving those in `puts`.
fn drop_old_secrets(puts: &[Put]) -> Step {
    let mut cmd = vec!["find", SECRETS, "-mindepth", "1", "-maxdepth", "1"];
    for name in puts.iter().filter_map(|p| secret_name(&p.path)) {
        cmd.extend(["!", "-name", name]);
    }
    cmd.push("-delete");
    incus(
        "remove the secrets the settings dropped",
        exec_in(CONTAINER, &cmd),
    )
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub fn steps(c: &ObeyaMachine<'_>) -> Vec<Step> {
    let mut steps = vec![incus(
        "forget what the last run applied",
        exec_in(CONTAINER, &["rm", "-f", APPLIED]),
    )];
    let (units, files): (Vec<&Put>, Vec<&Put>) = c
        .puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    steps.extend(files.into_iter().map(put_read));
    steps.extend(push_program(CONTAINER, c.bin, PROGRAM));
    steps.push(root_dir(DROP_INS, "root", "0755"));
    steps.extend(units.into_iter().map(|p| put_in(CONTAINER, p)));
    steps.push(incus(
        "systemd: read the unit",
        exec_in(CONTAINER, &["systemctl", "daemon-reload"]),
    ));
    steps
}

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub fn start_steps(c: &ObeyaMachine<'_>, address: Ipv4Addr, port: u16) -> Vec<Step> {
    let url = format!("http://{address}:{port}/");
    // Any status is an answer: the service is up and serving.
    let answers = format!(
        "test \"$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 \
         -o /dev/null -w '%{{http_code}}' {url})\" != 000"
    );
    vec![
        incus(
            "start Obeya at boot",
            exec_in(CONTAINER, &["systemctl", "enable", UNIT]),
        ),
        incus(
            "start Obeya with what was written",
            exec_in(CONTAINER, &["systemctl", "restart", UNIT]),
        ),
        Step::new("see Obeya answer", "sh", strings(&["-c", &answers])),
        drop_old_secrets(&c.puts),
    ]
}

/// Obeya's page of `factory`, which its menu item opens.
pub fn page(o: &Obeya, factory: &str) -> String {
    format!("{}/f/{factory}", o.section.url)
}

/// `config.json`: what `tehas-obeya serve` reads, for the factories Obeya is
/// on for (the spec's section 2). No secret is in it, and nothing of
/// `[obeya.release]`, which is industry's. Each factory's dashboard is the
/// one origin that may frame its pages. The workshop is reached through Caddy
/// on the bridge, as the landing site. `industry_version` is the release
/// industry runs, the binary's, passed in.
pub fn config_json(o: &Obeya, industry_version: &str) -> Result<String, Stop> {
    let setting = |e: &str| Stop::Settings(e.to_owned());
    let f = o
        .workshop
        .as_ref()
        .ok_or_else(|| setting("industry.toml: [obeya] needs a [workshop]"))?;
    let landing = f.url.as_deref().ok_or_else(|| {
        setting(
            "industry.toml: [workshop] url is needed for Obeya: it is the landing site \
             Obeya signs people in through",
        )
    })?;
    let g = o
        .gateway
        .as_ref()
        .ok_or_else(|| setting("industry.toml has no [gateway]"))?;
    let bridge = o.bridge().map_err(Stop::Settings)?;
    let factories: serde_json::Map<String, serde_json::Value> = o
        .factories
        .iter()
        .map(|name| {
            // None frames no page: Obeya then serves the factory in a full
            // page alone.
            let dashboard = settings::dashboard_origin(landing, name);
            (name.clone(), json!({ "dashboard": dashboard }))
        })
        .collect();
    let v = json!({
        "obeya": o.section,
        "gateway_url": g.url,
        "workshop": {"url": format!("http://{bridge}"), "landing": landing},
        "industry_version": industry_version,
        "factories": factories,
    });
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| Stop::Failed(format!("config.json: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// The host of an origin, without its scheme and port.
fn host_of(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

/// What is wrong with the names, on a host whose Caddy serves `suffix`:
/// Obeya sends the workshop's site the landing site's host, so `[workshop]
/// url` must be `industry.<suffix>`, the name Caddy's door is written for,
/// and `[obeya] url` must be `obeya.<suffix>`, the name its site has.
pub fn names_problems(o: &Obeya, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let want = format!("{}.{suffix}", settings::INDUSTRY_NAME);
    match o.workshop.as_ref().and_then(|f| f.url.as_deref()) {
        Some(url) if host_of(url) == want => {}
        Some(url) => out.push(format!(
            "industry.toml: [workshop] url {url:?} is not on {want}, the name Caddy gives \
             the workshop here: Obeya's calls would not reach it"
        )),
        None => out.push("industry.toml: [workshop] url is needed for Obeya".to_owned()),
    }
    let want = format!("{}.{suffix}", settings::view::obeya::NAME);
    if host_of(&o.section.url) != want {
        out.push(format!(
            "industry.toml: obeya url {:?} is not on {want}, the name Caddy gives Obeya here",
            o.section.url
        ));
    }
    out
}

/// The shortest key the workshop takes from Obeya.
pub const KEY_MIN: usize = 32;

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: Obeya acts as each person, through the workshop.
fn service_secrets(tokens: &str) -> Result<(Vec<(String, String)>, String), Stop> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
    match value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    let key = match value_of(tokens, settings::OBEYA_KEY) {
        None => {
            problems.push(missing(settings::OBEYA_KEY));
            String::new()
        }
        Some(k) if k.len() < KEY_MIN || !word(&k) => {
            problems.push(format!(
                "{}: Obeya's key is at least {KEY_MIN} characters with no spaces",
                settings::OBEYA_KEY
            ));
            String::new()
        }
        Some(k) => k,
    };
    if problems.is_empty() {
        Ok((out, key))
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// The release `[obeya.release]` pins, and the public key its file holds,
/// read from the settings repository `repo` and checked to be a key.
fn release_key<'a>(o: &'a Obeya, repo: &Path) -> Result<(&'a Release, String), Stop> {
    let r = o.section.release.as_ref().ok_or_else(|| {
        Stop::Settings(
            "industry.toml: [obeya.release] is needed for obeya create: the tag of tehas-obeya \
             to run and the file of its public key (deploy/README.md, \"Obeya\")"
                .to_owned(),
        )
    })?;
    let path = repo.join(&r.key);
    let key = std::fs::read_to_string(&path)
        .map_err(|e| Stop::Settings(format!("{}: {e}", path.display())))?;
    if !provision::layout::release::is_key(&key) {
        return Err(Stop::Settings(format!(
            "{}: not a minisign public key; it is the public half of the key Obeya's \
             releases are signed with",
            path.display()
        )));
    }
    Ok((r, key))
}

/// Where Obeya's releases are kept on the host, a directory per tag.
pub fn releases(l: &Layout) -> PathBuf {
    l.home().join("obeya")
}

/// The tarball of `tag` for `arch` in `dir`, once two checks hold, each on
/// its own: its SHA-256 is the one its `.sha256` names, and it is signed with
/// Obeya's `key`. Its bytes are what is unpacked, so what is unpacked is what
/// was checked.
fn checked(dir: &Path, key: &str, tag: &str, arch: &str) -> Result<Vec<u8>, String> {
    let [tarball, sum, sig] = provision::layout::release::obeya_files(tag, arch);
    let data = std::fs::read(dir.join(&tarball)).map_err(|e| format!("{tarball}: {e}"))?;
    let line = std::fs::read(dir.join(&sum)).map_err(|e| format!("{sum}: {e}"))?;
    provision::layout::release::sum_matches(&line, &tarball, &data)?;
    let signature = std::fs::read_to_string(dir.join(&sig)).map_err(|e| format!("{sig}: {e}"))?;
    provision::layout::release::verify_obeya(key, &data, &signature, tag, &tarball)?;
    Ok(data)
}

/// Who Obeya's releases are read as: a stranger when its repository is
/// public, so no App is needed, else industry's App, by the reader's rule
/// (a token that reads code over that one repository alone), as for
/// industry's own.
fn release_reach<R: Runner>(
    r: &R,
    o: &Obeya,
    tokens: &str,
) -> Result<provision::github::Reach, String> {
    if provision::github::is_public(r, provision::layout::release::OBEYA_REPO) {
        return Ok(provision::github::Reach::Anonymous);
    }
    let app = github_client::app::App::from(o.app_id()?, &settings::app_key(tokens)?)?;
    Ok(provision::github::Reach::App(app))
}

/// The program of the pinned release, unpacked into a directory of its own
/// from a tarball that is signed with Obeya's key and has the hash its
/// `.sha256` names. The tarball is downloaded only when it is not there, or
/// not as checked; it is checked on every run.
fn program<R: Runner>(
    r: &R,
    l: &Layout,
    o: &Obeya,
    tokens: &str,
    rel: &Release,
    key: &str,
    say: &mut impl FnMut(&str),
) -> Result<PathBuf, Stop> {
    let failed = |e: String| Stop::Failed(format!("Obeya {}: {e}", rel.tag));
    let machine = asked(r, "uname", &strings(&["-m"])).unwrap_or_default();
    let arch = provision::layout::release::arch(&machine).map_err(failed)?;
    let dir = releases(l).join(&rel.tag);
    let data = if let Ok(data) = checked(&dir, key, &rel.tag, arch) {
        data
    } else {
        // A file left from a broken download, or one changed since, goes.
        clear(&dir).map_err(failed)?;
        make_private(&dir).map_err(failed)?;
        let reach = release_reach(r, o, tokens).map_err(failed)?;
        say(&format!("download Obeya {} for {arch}", rel.tag));
        provision::github::download_release(
            r,
            provision::layout::release::OBEYA_REPO,
            &rel.tag,
            &provision::layout::release::obeya_files(&rel.tag, arch),
            &dir,
            &reach,
        )
        .map_err(failed)?;
        checked(&dir, key, &rel.tag, arch).map_err(failed)?
    };
    let tarball = provision::layout::release::obeya_tarball(&rel.tag, arch);
    say(&format!(
        "{tarball}: signed with Obeya's key, and the hash its .sha256 names"
    ));
    // Unpacked again on every run, from the bytes just checked.
    let bin = dir.join("bin");
    clear(&bin).map_err(failed)?;
    say("unpack Obeya's program");
    unpack(&data, &tarball, &bin).map_err(failed)?;
    Ok(bin)
}

/// Obeya's program from its release tarball `data`, named `name`, written
/// to `bin`, a directory made here, private, that must not be there yet.
/// Every entry is read and checked before anything is written, and the
/// tarball must hold exactly one: a regular file whose path is exactly
/// `tehas-obeya`, as Obeya's release packs it. So no other member, no
/// directory (none is needed for one file at the top, and the release has
/// none), no link of either kind, no device or fifo, and no path but the
/// program's bare name: none with a `/`, so no `./`, `../` or absolute form
/// of it. Nothing may follow the tar's end but zeros, in any gzip member,
/// and the program is at most [`PROGRAM_MAX`]. A refusal leaves no `bin`.
pub(crate) fn unpack(data: &[u8], name: &str, bin: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    let program = program_in(data, name, PROGRAM_MAX)?;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(bin)
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    let written = write_program(bin, &program);
    if written.is_err() {
        let _ = std::fs::remove_dir_all(bin);
    }
    written
}

/// The largest program [`unpack`] takes. tehas-obeya is one static binary
/// of tens of MiB, so this leaves it room to grow; it is read whole before
/// anything is written, so a tarball that inflates without end must stop
/// short of filling memory.
const PROGRAM_MAX: u64 = 256 * 1024 * 1024;

/// The most bytes taken after the tar's end, all zeros: GNU tar pads an
/// archive with zeros to its record, 10 KiB by default, which a release
/// packed by tehas-obeya's `scripts/pack-release.sh` has.
const PADDING_MAX: u64 = 1024 * 1024;

/// The bytes of the one entry `data` may hold, [`unpack`]'s rules checked
/// for every entry, the program at most `max` bytes. Nothing is written.
/// The path checked is `path_bytes`, the one the tar crate itself would
/// write to: a GNU long name or a PAX `path` over the header's name.
fn program_in(data: &[u8], name: &str, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let unreadable = |e: std::io::Error| format!("{name} does not read as a tarball: {e}");
    // Every gzip member, so nothing can hide in a second one.
    let mut archive = tar::Archive::new(flate2::read::MultiGzDecoder::new(data));
    let mut program = None;
    for entry in archive.entries().map_err(unreadable)? {
        let mut entry = entry.map_err(unreadable)?;
        let path = entry.path_bytes();
        let shown = String::from_utf8_lossy(&path).into_owned();
        let named = *path == *PROGRAM.as_bytes();
        if program.is_some() {
            return Err(format!("{name} holds more than {PROGRAM}: {shown:?} too"));
        }
        let kind = entry.header().entry_type();
        if kind != tar::EntryType::Regular {
            return Err(format!(
                "{name}: {shown:?} is {}, not a regular file",
                kind_of(kind)
            ));
        }
        if !named {
            return Err(format!(
                "{name} holds {shown:?}: its one file is {PROGRAM}, at its top"
            ));
        }
        let too_big = || format!("{name}: {PROGRAM} is more than the {max} bytes a program may be");
        if entry.size() > max {
            return Err(too_big());
        }
        // Read past the size too, so a size that lies is caught.
        let mut bytes = Vec::new();
        (&mut entry)
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(unreadable)?;
        if bytes.len() as u64 > max {
            return Err(too_big());
        }
        program = Some(bytes);
    }
    let program = program.ok_or_else(|| format!("{name} holds no {PROGRAM}"))?;
    // After the tar's end: zeros only, and not without end.
    let mut rest = archive.into_inner().take(PADDING_MAX + 1);
    let mut block = [0u8; 8192];
    let mut padding = 0u64;
    loop {
        let n = rest.read(&mut block).map_err(unreadable)?;
        if n == 0 {
            break;
        }
        if block[..n].iter().any(|b| *b != 0) {
            return Err(format!("{name} holds data after the end of its tar"));
        }
        padding += n as u64;
    }
    if padding > PADDING_MAX {
        return Err(format!(
            "{name} holds more than {PADDING_MAX} bytes of padding after the end of its tar"
        ));
    }
    Ok(program)
}

/// What an entry that is not a regular file is, for a refusal.
fn kind_of(kind: tar::EntryType) -> String {
    match kind {
        tar::EntryType::Directory => "a directory".to_owned(),
        tar::EntryType::Symlink => "a symbolic link".to_owned(),
        tar::EntryType::Link => "a hard link".to_owned(),
        tar::EntryType::Char => "a character device".to_owned(),
        tar::EntryType::Block => "a block device".to_owned(),
        tar::EntryType::Fifo => "a fifo".to_owned(),
        other => format!("an entry of type {:?}", char::from(other.as_byte())),
    }
}

/// `bin/tehas-obeya`, 0755, by a rename from a file made new, which goes
/// again when the write fails.
fn write_program(bin: &Path, program: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let at = bin.join(PROGRAM);
    let new = bin.join(format!(".{PROGRAM}.new"));
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o755)
        .open(&new)
        .and_then(|mut f| f.write_all(program).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, &at));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", at.display())
    })
}

/// Nothing at `path`, whatever was there: a directory goes whole, and a
/// file or a symbolic link goes itself, never what it points at. A dangling
/// link is something too, which `exists` would not see.
fn clear(path: &Path) -> Result<(), String> {
    let gone = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => Err(e),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
    };
    gone.map_err(|e| format!("{}: {e}", path.display()))
}

/// `dir` and its parents, `dir` itself readable by its owner alone.
fn make_private(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// The files the container gets, in the order they are written.
fn puts(config: String, secrets: Vec<(String, String)>, key: &str) -> Vec<Put> {
    let mut out: Vec<Put> = secrets
        .into_iter()
        .map(|(name, value)| Put {
            path: format!("{SECRETS}/{name}"),
            owner: "root",
            mode: "0640",
            text: format!("{}\n", value.trim_end()),
        })
        .collect();
    out.push(Put {
        path: KEY_FILE.to_owned(),
        owner: "root",
        mode: "0600",
        text: format!("{}={key}\n", settings::OBEYA_KEY),
    });
    out.push(Put {
        path: CONFIG.to_owned(),
        owner: "root",
        mode: "0640",
        text: config,
    });
    out.extend(obeya_units().into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root",
        mode: "0644",
        text,
    }));
    out
}

/// The digest of everything [`steps`] writes: the files and the program.
pub fn digest(c: &ObeyaMachine<'_>) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in &c.puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    let path = c.bin.join(PROGRAM);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    part(PROGRAM, &bytes);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Refused unless the container is at `address`, filtered there: Caddy lets
/// that one into the workshop's `/obeya/*`.
fn check_address<R: Runner>(r: &R, address: Ipv4Addr) -> Result<(), Stop> {
    let filtered = asked(
        r,
        "incus",
        &strings(&[
            "config",
            "device",
            "get",
            CONTAINER,
            "eth0",
            "security.ipv4_filtering",
        ]),
    );
    if filtered.as_deref() != Some("true") {
        return Err(Stop::Failed(format!(
            "Obeya's container has no address filter on its network device \
             (security.ipv4_filtering), so it could take another address than the \
             one Caddy lets into the workshop. Set it with incus config device set \
             {CONTAINER} eth0 {FILTERED} and run this again"
        )));
    }
    let has = asked(r, "incus", &exec_in(CONTAINER, &["hostname", "-I"]));
    let want = address.to_string();
    if has
        .as_deref()
        .is_some_and(|h| h.split_whitespace().any(|a| a == want))
    {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "Obeya's container is not at {want}, the address Caddy knows it by. \
         Nothing else on the bridge may hold it: then restart it with incus restart \
         {CONTAINER} and run this again"
    )))
}

fn turn_off() -> Step {
    incus(
        "turn Obeya off",
        exec_in(CONTAINER, &["systemctl", "disable", "--now", UNIT]),
    )
}

/// Obeya off for good: the unit off, and the digest gone with it, so the run
/// that turns Obeya on again applies and starts it whatever the files say.
fn off_steps() -> [Step; 2] {
    [
        incus(
            "forget what the last run applied",
            exec_in(CONTAINER, &["rm", "-f", APPLIED]),
        ),
        turn_off(),
    ]
}

/// Whether the unit is on at boot and running now. A digest that matches is
/// not enough to skip the apply without both.
fn running<R: Runner>(r: &R) -> bool {
    ["is-enabled", "is-active"].iter().all(|q| {
        r.ask(
            "incus",
            &exec_in(CONTAINER, &["systemctl", q, "--quiet", UNIT]),
        )
        .is_ok_and(|o| o.ok())
    })
}

/// Refused unless the running service has the sandbox the unit asks for, as
/// the wizard's is. One that does not hold is stopped and kept off.
fn check_sandbox<R: Runner>(r: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let status = asked(r, "incus", &exec_in(CONTAINER, &["sh", "-c", STATUS_SH]));
    if status.as_deref().is_some_and(crate::wizard::sandbox_holds) {
        return Ok(());
    }
    run_steps(r, &[turn_off()], say)?;
    Err(
        "Obeya did not run under its sandbox (NoNewPrivs and no capabilities), \
         so it is stopped, will not start at boot, and nothing is recorded as applied"
            .to_owned(),
    )
}

/// Obeya's container up to date: its files, its program, its unit started
/// under its sandbox, and Caddy's names.
#[allow(clippy::too_many_arguments)]
fn bring_up<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    o: &Obeya,
    address: Ipv4Addr,
    files: Vec<Put>,
    bin: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let machine = ObeyaMachine {
        image: &o.image,
        bin,
        puts: files,
    };
    let digest = digest(&machine).map_err(Stop::Failed)?;
    run_steps(r, &container_steps(&o.image, address), say).map_err(Stop::Failed)?;
    check_address(r, address)?;
    let applied = asked(r, "incus", &exec_in(CONTAINER, &["cat", APPLIED]));
    if applied.as_deref() == Some(digest.as_str()) && running(r) {
        say("Obeya's files and program: already applied");
    } else {
        run_steps(r, &steps(&machine), say).map_err(Stop::Failed)?;
        let started = run_steps(
            r,
            &start_steps(&machine, address, o.section.listen.port()),
            say,
        );
        let sandbox = check_sandbox(r, say);
        let failed: Vec<String> = [started, sandbox]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        if !failed.is_empty() {
            return Err(Stop::Failed(failed.join("; ")));
        }
        let done = Put {
            path: APPLIED.to_owned(),
            owner: "root",
            mode: "0600",
            text: format!("{digest}\n"),
        };
        run_steps(r, &[put_in(CONTAINER, &done)], say).map_err(Stop::Failed)?;
    }
    crate::workshop::names_again(r, l, s, say)
}

/// The factories the running workshop serves Obeya for, asked in its
/// container on its own port as the landing site, with Obeya's key on curl's
/// standard input. The workshop reads them when it starts, so a factory
/// turned on since is not among them until it restarts.
fn ask_served<R: Runner>(
    r: &R,
    o: &Obeya,
    key: &str,
) -> Result<std::collections::BTreeSet<String>, String> {
    let w = o.workshop.as_ref().ok_or("no [workshop]")?;
    let landing = w.url.as_deref().ok_or("no [workshop] url")?;
    let authority = landing.split_once("://").map_or(landing, |(_, a)| a);
    let url = format!("http://127.0.0.1:{}/obeya/serves", w.port);
    let args = exec_in(
        crate::workshop::CONTAINER,
        &[
            "curl",
            "-q",
            "-sS",
            "--max-time",
            "30",
            "-H",
            "@-",
            "-w",
            "\n%{http_code}",
            &url,
        ],
    );
    let headers = format!("Host: {authority}\nx-industry-obeya: {key}\n");
    let out = r
        .input("incus", &args, headers.as_bytes())
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!(
            "curl in the workshop's container: {}",
            out.failure()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    if status.trim() != "200" {
        return Err(format!("the workshop answered {}", status.trim()));
    }
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "the workshop's answer does not read")?;
    v["factories"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| "the workshop's answer names no factories".to_owned())
}

/// Make Obeya's container or bring it up to date. `repo` is the settings
/// directory, `secrets` industry's secrets (the shared layer with
/// millwright's over it). No factory is touched: the Obeya item reaches each
/// dashboard through the host bridge, which the workshop answers.
/// `industry_version` goes into its `config.json` ([`config_json`]).
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    repo: &Path,
    secrets: &Path,
    industry_version: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    // `s` itself only for Caddy's names, which every container writes.
    let obeya = Obeya::of(s);
    // Everything the settings, the secrets and the release key can refuse,
    // before any machine and any download.
    let container = match &obeya {
        Some(o) if !o.factories.is_empty() => {
            let config = config_json(o, industry_version)?;
            let answers = provision::layout::answers::load(l).map_err(Stop::Settings)?;
            if let Some(suffix) = answers.and_then(|a| a.names) {
                let problems = names_problems(o, &suffix);
                if !problems.is_empty() {
                    return Err(Stop::Settings(problems.join("\n")));
                }
            }
            let (rel, release_key) = release_key(o, repo)?;
            let tokens =
                create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
            let (secret_files, key) = service_secrets(&tokens)?;
            let bridge = o.bridge().map_err(Stop::Settings)?;
            let bin = program(r, l, o, &tokens, rel, &release_key, say)?;
            Some((
                o,
                obeya_address(bridge),
                puts(config, secret_files, &key),
                bin,
                key,
            ))
        }
        _ => None,
    };

    let mut problems = Vec::new();
    match container {
        Some((o, address, files, bin, key)) => {
            bring_up(r, l, s, o, address, files, &bin, say)?;
            // The workshop puts Obeya in the menu only of a factory it serves
            // Obeya for, which it reads when it starts.
            match ask_served(r, o, &key) {
                Ok(served) => problems.extend(
                    o.factories
                        .iter()
                        .filter(|name| !served.contains(*name))
                        .map(|name| {
                            format!(
                                "the workshop does not serve Obeya for {name} yet: restart \
                                 the workshop, then run this again"
                            )
                        }),
                ),
                Err(e) => problems.push(format!(
                    "the workshop could not be asked which factories it serves Obeya \
                     for ({e}), so whether Obeya is in their menus is not known"
                )),
            }
        }
        // A container that is not there, or not running, is off already: its
        // unit cannot run, and the next run that turns Obeya on starts it and
        // applies again, as the digest is then asked with the unit's state.
        None => {
            if r.ask("incus", &exec_in(CONTAINER, &["true"]))
                .is_ok_and(|o| o.ok())
            {
                say("Obeya is on for no factory");
                if let Err(e) = run_steps(r, &off_steps(), say) {
                    problems.push(e);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Failed(problems.join("; ")))
    }
}

const OBEYA: [(&str, &str); 2] = [
    (
        "tehas-obeya.service",
        include_str!("../../../deploy/obeya/tehas-obeya.service"),
    ),
    (
        "tehas-obeya.service.d/zzzz-sandbox.conf",
        include_str!("../../../deploy/obeya/zzzz-sandbox.conf"),
    ),
];

/// The units inside Obeya's container, from `deploy/obeya/`, as (file name
/// under `/etc/systemd/system`, contents).
pub fn obeya_units() -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@STATE@", STATE)
            .replace("@CONFIG@", CONFIG)
            .replace("@SECRETS@", SECRETS)
            .replace("@KEY_FILE@", KEY_FILE)
    };
    OBEYA
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

#[cfg(test)]
mod unpack_tests;
