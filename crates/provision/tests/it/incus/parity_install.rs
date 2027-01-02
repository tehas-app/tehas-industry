//! create's install part as it asked and said at c22f742a, before IND-G1
//! slice 5b moved it onto the port: each line, the runner method it went
//! through, its input, each line said and each error, written out, so the
//! caller is held to them whichever way it asks.

use std::io;
use std::path::Path;

use super::parity::{Asked, BOOM, Rec, by, m, run_saying};
use provision::Machines;
use provision::create::{self, From, Ids, Setup, Sources, Step};

// IND-G1 slice 5b gives each run on the machine a bound: the steps of a
// few files and units STEP_BOUND, apt APT_BOUND (both 30 min), the
// installer, bootstrap.sh, install.sh and setup 3 h; and a limit in the
// machine a little under it, kept by `timeout` there (1710 s and 10710 s), so
// the machine ends the run before the host stops waiting. A run given an
// input keeps its step's bound, where it was asked within 25 s. Otherwise
// the lines, inputs and words are as at c22f742a. And a push, which rode
// the runner's flat bound, is ended at its own, PUSH_BOUND, which keeps
// that bound's 30 min. And the installer run carries TMPDIR of this run's
// release directory, so the installer's own mktemp staging lands root's
// alone (tehas-app/tehas-industry#2796).
const S_RUN: &str = "run_env_within 1800s";
const PUSH_RUN: &str = "run_env_within 1800s";
const L_RUN: &str = "run_env_within 10800s";
const LAST_RUN: &str = "run_last_error_within 10800s";

const IDS: Ids = Ids {
    uid: 1001,
    gid: 1002,
};
const HOME: &str = "/home/tehas";
const PLATFORM: &str = "/home/tehas/tehas/platform";
const CURRENT: &str = "/home/tehas/tehas/current";
const CONFIG: &str = "/home/tehas/.config/tehas";

/// A command as the factory's user in `cwd`, as create's `as_user` wrote it.
pub fn user(cwd: &str, cmd: &str) -> String {
    // A limit in the machine comes first, the user's environment after it.
    let (limit, cmd) = match cmd.strip_prefix("timeout ") {
        Some(rest) => {
            let mut w = rest.splitn(3, ' ');
            let (kill, secs) = (w.next().unwrap(), w.next().unwrap());
            (format!("timeout {kill} {secs} "), w.next().unwrap())
        }
        None => (String::new(), cmd),
    };
    format!(
        "incus exec a --cwd {cwd} -- /usr/sbin/runuser -u tehas -- {limit}/usr/bin/env \
         XDG_RUNTIME_DIR=/run/user/1001 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus \
         PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
         /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin {cmd}"
    )
}

/// `cmd`, whose limit in the machine comes first, as one that runs alone among
/// the user's, whose home is `home`.
fn alone(home: &str, cmd: &str) -> String {
    let mut w = cmd.splitn(4, ' ');
    let [timeout, kill, secs, cmd] = std::array::from_fn(|_| w.next().unwrap());
    format!(
        "{timeout} {kill} {secs} sh -c {} alone {home} {} {cmd}",
        provision::ALONE_SH,
        secs.parse::<u64>().unwrap() - 10
    )
}

/// The words in front of a command that a `tehas setup` at work keeps out.
fn after_setup() -> String {
    format!("sh -c {} setup /home", provision::AFTER_SETUP_SH)
}

/// The words in front of `tehas setup`.
fn is_setup() -> String {
    format!("sh -c {} setup /home", provision::SETUP_SH)
}

/// Words for the shell, each quoted.
fn quoted(line: &str) -> String {
    line.split(' ')
        .map(|w| format!("'{w}'"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A file of the factory's user, written as that user, mode 0600: the line
/// tells how many bytes the host's file has.
fn pushed(from: &str, to: &str) -> String {
    format!(
        "bash -c exec < '{from}' && exec incus {} '{}' {} '{}' {} \"$(stat -c %s -)\"",
        quoted(
            "exec a --cwd / -- /usr/sbin/runuser -u tehas -- timeout --kill-after=30s 1710 sh -c"
        ),
        provision::ALONE_SH,
        quoted(&format!("alone {HOME} 1700 sh -c")),
        provision::PUT_AS_USER_SH,
        quoted(&format!("put {to} 0600"))
    )
}

/// A checkout put in `to` as the factory's user.
fn pushed_tree(to: &str) -> String {
    format!(
        "bash -c set -o pipefail; tar -cf - -C '/tmp/x' -- 'platform' | incus {}",
        quoted(&format!(
            "exec a --cwd / -- /usr/sbin/runuser -u tehas -- tar -xpf - -C {to}"
        ))
    )
}

/// Lines with what each was given on its standard input.
fn with_input(lines: &[(&str, &str, Option<&str>)]) -> Vec<Asked> {
    lines
        .iter()
        .map(|(how, l, i)| {
            (
                (*how).to_owned(),
                (*l).to_owned(),
                i.map(|i| i.as_bytes().to_vec()),
            )
        })
        .collect()
}

/// Each line of `fails` failing, by its start, stops `steps` in the words of
/// its step `what`, and nothing after it is asked; so does each breaking.
fn each_fails_in_its_words(steps: &[Step], base: impl Fn() -> Rec, fails: &[(&str, &str)]) {
    for (line, what) in fails {
        let failed = base().with(line, 1, "", BOOM);
        let (done, _) = run_saying(&failed, steps);
        // A push is a command on the host.
        let who = if what.starts_with("push ") {
            "it"
        } else {
            "the machine"
        };
        assert_eq!(
            done.unwrap_err(),
            format!("{what}: exit 1: {who} said \"{BOOM}\"")
        );
        let asked = failed.take();
        assert!(
            asked.last().unwrap().1.starts_with(line),
            "{line}: {asked:?}"
        );
        let broken = base().failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
        let (done, _) = run_saying(&broken, steps);
        assert_eq!(done.unwrap_err(), format!("{what}: incus: broken"));
    }
}

/// The fresh release directory the check step guards: a name of the
/// template's shape, as `release_install` hands it.
const WORK: &str = "/root/tehas-release.t7Hq2Nxv4P";

/// The fresh staging directory the installer's own `mktemp` makes under
/// the `TMPDIR` the run gives it: a name of the staging template's shape,
/// root's open to the machine (tehas-app/tehas-industry#2796).
const STAGE: &str = "/var/lib/tehas-stage.t7Hq2Nxv4P";

fn release_steps() -> Vec<Step> {
    create::release_steps(&m(), Path::new("/tmp/release"), "v1.0.0", None, WORK, STAGE).unwrap()
}

#[test]
fn the_release_steps_ask_and_say_as_at_c22f742a() {
    let r = Rec::default();
    let (done, said) = run_saying(&r, &release_steps());
    done.unwrap();
    let folder = format!("{WORK}/release");
    let check = format!(
        "incus exec a -- timeout --kill-after=30s 1710 sh -c {} sh {WORK} /root /",
        crate::create::WORK_SH
    );
    let open = format!("incus exec a -- timeout --kill-after=30s 1710 chmod 755 -- {STAGE}");
    let stage_check = format!(
        "incus exec a -- timeout --kill-after=30s 1710 sh -c {} sh {STAGE} /var/lib /var /",
        crate::create::STAGE_SH
    );
    let install = format!(
        "incus exec a --env TMPDIR={STAGE} -- timeout --kill-after=30s 10710 sh \
         {folder}/install --version v1.0.0 --from {folder} tehas"
    );
    assert_eq!(
        r.take(),
        by(&[
            (S_RUN, check.as_str()),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 apt-get update -q"
            ),
            (
                PUSH_RUN,
                &format!("incus file push --recursive /tmp/release a{WORK}/")
            ),
            (S_RUN, open.as_str()),
            (S_RUN, stage_check.as_str()),
            (L_RUN, install.as_str()),
        ])
    );
    assert_eq!(
        said,
        [
            "check the release directory and its parents are root's alone",
            "refresh the package index",
            "push the release",
            "open the staging directory to the machine",
            "check the staging directory is root's open to the machine",
            "install tehas v1.0.0",
        ]
    );
    each_fails_in_its_words(
        &release_steps(),
        Rec::default,
        &[
            (
                "incus exec a -- timeout --kill-after=30s 1710 sh -c w=$1",
                "check the release directory and its parents are root's alone",
            ),
            (
                "incus exec a -- timeout --kill-after=30s 1710 apt-get",
                "refresh the package index",
            ),
            ("incus file push", "push the release"),
            (
                "incus exec a -- timeout --kill-after=30s 1710 chmod",
                "open the staging directory to the machine",
            ),
            (
                "incus exec a -- timeout --kill-after=30s 1710 sh -c w=$1; shift; [ -n \"$(find \"$w\" -maxdepth 0 -type d -user 0 -group 0 -perm 755)",
                "check the staging directory is root's open to the machine",
            ),
            (
                "incus exec a --env TMPDIR=/var/lib/tehas-stage.t7Hq2Nxv4P -- timeout --kill-after=30s 10710 sh",
                "install tehas v1.0.0",
            ),
        ],
    );
}

fn sources<'a>(from: From<'a>, files: &'a [String], mcp: bool) -> Sources<'a> {
    Sources {
        from,
        instance: Path::new("/repo/factories/a"),
        instance_files: files,
        instance_env: Path::new("/tmp/x/instance.env"),
        models: Some(Path::new("/tmp/x/models.json")),
        instance_dir: Path::new("/tmp/x/instance-dir"),
        env: tokens(),
        app_key: Some(app_key()),
        upstream: provision::create::UpstreamClient::Closed,
        mcp,
    }
}

const TOKENS: &str = "TEHAS_MODEL_KEY_MAIN=m\n";

fn tokens() -> &'static provision::Secret {
    static TEXT: std::sync::LazyLock<provision::Secret> =
        std::sync::LazyLock::new(|| provision::Secret::new(TOKENS));
    &TEXT
}

const APP_KEY: &str = include_str!("../../../fixtures/test-app-key.pem");

fn app_key() -> &'static provision::Secret {
    static KEY: std::sync::LazyLock<provision::Secret> =
        std::sync::LazyLock::new(|| provision::Secret::new(APP_KEY));
    &KEY
}

/// A run given its input, within its step's bound.
const FED_RUN: &str = "input_within 1800s";
/// A put of a user's file, within its own.
const PUT_RUN: &str = "input_within 120s";

/// The app's key written at `to` as the factory's user.
fn key_put(to: &str) -> String {
    put_of(APP_KEY, to)
}

/// The tokens written where tehas reads them, as the factory's user.
fn tokens_put() -> String {
    put_of(TOKENS, &format!("{CONFIG}/env"))
}

/// `body` written at `to` as the factory's user, mode 0600: the line tells its
/// length, and the body is on standard input alone.
fn put_of(body: &str, to: &str) -> String {
    format!(
        "incus exec a --cwd / -- /usr/sbin/runuser -u tehas -- {} {} put {to} 0600 {}",
        alone(HOME, "timeout --kill-after=30s 30 sh -c"),
        provision::PUT_AS_USER_SH,
        body.len()
    )
}

fn files() -> Vec<String> {
    vec!["instance.env".to_owned(), "models.json".to_owned()]
}

/// Runs the parts in turn, as `apply` does when nothing fails.
fn run_parts(r: &Rec, parts: &create::Parts) -> Vec<String> {
    let mut said = Vec::new();
    for part in [&parts.prepare, &parts.apply, &parts.setup, &parts.finish] {
        let (done, s) = run_saying(r, part);
        done.unwrap();
        said.extend(s);
    }
    said
}

const NO_CHECKOUT: &str = "incus exec a -- test -d /home/tehas/tehas/platform/.git";

/// The folders of the instance, made by the factory's user.
fn make_config() -> String {
    user(
        HOME,
        &alone(
            HOME,
            "timeout --kill-after=30s 1710 install -d -m 700 -- /home/tehas/.config \
             /home/tehas/.config/tehas /home/tehas/.config/tehas/instance",
        ),
    )
}

fn make_tehas() -> String {
    user(
        HOME,
        &format!(
            "timeout --kill-after=30s 1710 {} install -d -- /home/tehas/tehas",
            after_setup()
        ),
    )
}
const START_UNITS: &str = "bash -c systemctl --user list-unit-files --state=enabled --plain \
                           --no-legend 'tehas-*.timer' 'tehas-*.path' | cut -d' ' -f1 \
                           | xargs -r systemctl --user start";
const START_ROUTER: &str = "bash -c systemctl --user is-enabled -q tehas-preview.timer || exit 0; \
                            . /home/tehas/tehas/env.sh && \
                            docker compose -f /home/tehas/tehas/edge/router.compose.yaml up -d";
const FOLLOW_UPS: &str = "timeout --kill-after=30s 10710 bash -c . /home/tehas/tehas/env.sh; \
                          exec /home/tehas/tehas/bin/tehas update --pending";
const RESTART_MCP: &str = "sh -c systemctl --user is-active --quiet tehas-mcp.service || exit 0; \
                           exec systemctl --user try-restart tehas-mcp.service";

/// The pushes every install makes, in order, with the app's key `to`.
fn the_pushes(key_to: &str) -> Vec<(&'static str, String)> {
    let instance = format!("{CONFIG}/instance");
    vec![
        (
            PUSH_RUN,
            pushed("/tmp/x/instance.env", &format!("{instance}/instance.env")),
        ),
        (
            PUSH_RUN,
            pushed("/tmp/x/models.json", &format!("{instance}/models.json")),
        ),
        (
            PUSH_RUN,
            pushed("/tmp/x/instance-dir", &format!("{CONFIG}/instance-dir")),
        ),
        (PUT_RUN, tokens_put()),
        (PUT_RUN, key_put(key_to)),
    ]
}

/// Lines as asked; the two an install gives an input are the tokens and the
/// app's key.
fn owned(lines: &[(&str, String)]) -> Vec<Asked> {
    lines
        .iter()
        .map(|(how, l)| {
            let body = if *l == tokens_put() { TOKENS } else { APP_KEY };
            let input = (*how == PUT_RUN).then(|| body.as_bytes().to_vec());
            ((*how).to_owned(), l.clone(), input)
        })
        .collect()
}

#[test]
fn the_install_from_a_checkout_asks_and_says_as_at_c22f742a() {
    let files = files();
    let parts = create::install_parts(
        &m(),
        IDS,
        &sources(
            From::Checkout {
                platform: Path::new("/tmp/x/platform"),
                replace: false,
            },
            &files,
            false,
        ),
    )
    .unwrap();
    let r = Rec::answering(&[(NO_CHECKOUT, 1, "")]);
    let said = run_parts(&r, &parts);
    let mut want = vec![
        (S_RUN, make_tehas()),
        ("ask", NO_CHECKOUT.to_owned()),
        (PUSH_RUN, pushed_tree("/home/tehas/tehas/")),
        (S_RUN, make_config()),
    ];
    want.extend(the_pushes(&format!("{CONFIG}/github-app.pem")));
    want.extend([
        (
            L_RUN,
            "incus exec a --cwd /home/tehas/tehas/platform -- timeout --kill-after=30s 10710 ./bootstrap.sh root tehas".to_owned(),
        ),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 10710 ./bootstrap.sh user")),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 10710 ./bootstrap.sh check")),
        (LAST_RUN, user(PLATFORM, "timeout --kill-after=30s 10710 ./install.sh")),
        (
            S_RUN,
            user(HOME, "timeout --kill-after=30s 1710 systemctl --user enable tehas-clean.timer"),
        ),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_UNITS}"))),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_ROUTER}"))),
        (LAST_RUN, user(HOME, FOLLOW_UPS)),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 10710 ./install.sh --check")),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {RESTART_MCP}"))),
    ]);
    assert_eq!(r.take(), owned(&want));
    assert_eq!(
        said,
        [
            "make ~/tehas",
            "push the platform checkout",
            "make ~/.config/tehas",
            "push instance.env",
            "push models.json",
            "point tehas at the instance",
            "push the tokens",
            "push the app's key",
            "bootstrap.sh root",
            "bootstrap.sh user",
            "bootstrap.sh check",
            "install.sh",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            create::FOLLOW_UPS,
            "install.sh --check",
            "restart a running MCP server on the new env",
        ]
    );
    // A checkout that is there is kept.
    let r = Rec::default();
    let (done, said) = run_saying(&r, &parts.prepare);
    done.unwrap();
    assert_eq!(said[1], "push the platform checkout: already done");
    assert!(r.take().iter().all(|(_, l, _)| !l.contains("platform' |")));

    let all = [parts.prepare, parts.apply, parts.setup, parts.finish].concat();
    let base = || Rec::answering(&[(NO_CHECKOUT, 1, "")]);
    each_fails_in_its_words(
        &all,
        base,
        &[
            (&make_tehas(), "make ~/tehas"),
            ("bash -c set -o pipefail; tar", "push the platform checkout"),
            (&make_config(), "make ~/.config/tehas"),
            (&tokens_put(), "push the tokens"),
            (
                &key_put(&format!("{CONFIG}/github-app.pem")),
                "push the app's key",
            ),
            (
                "incus exec a --cwd /home/tehas/tehas/platform --",
                "bootstrap.sh root",
            ),
            (
                &user(PLATFORM, "timeout --kill-after=30s 10710 ./install.sh"),
                "install.sh",
            ),
            (
                &user(
                    HOME,
                    &format!("timeout --kill-after=30s 1710 {RESTART_MCP}"),
                ),
                "restart a running MCP server on the new env",
            ),
        ],
    );
}

#[test]
fn an_upgrade_from_a_checkout_stages_it_as_at_c22f742a() {
    let files = files();
    let parts = create::install_parts(
        &m(),
        IDS,
        &sources(
            From::Checkout {
                platform: Path::new("/tmp/x/platform"),
                replace: true,
            },
            &files,
            false,
        ),
    )
    .unwrap();
    let r = Rec::default();
    let (done, said) = run_saying(&r, &parts.prepare);
    done.unwrap();
    let step = |cmd: &str| user(HOME, &format!("timeout --kill-after=30s 1710 {cmd}"));
    assert_eq!(
        r.take(),
        owned(&[
            (S_RUN, make_tehas()),
            (
                S_RUN,
                format!(
                    "incus exec a -- timeout --kill-after=30s 1710 sh -c {} clear /home/tehas tehas-upgrade",
                    create::CLEAR_SH
                )
            ),
            (S_RUN, step("install -d -- /home/tehas/tehas-upgrade")),
            (PUSH_RUN, pushed_tree("/home/tehas/tehas-upgrade/")),
            (
                S_RUN,
                step("mv -T /home/tehas/tehas/platform /home/tehas/tehas-upgrade/old")
            ),
            (
                S_RUN,
                step("mv -T /home/tehas/tehas-upgrade/platform /home/tehas/tehas/platform")
            ),
            (S_RUN, make_config()),
        ])
    );
    assert_eq!(
        said,
        [
            "make ~/tehas",
            "clear the staging directory",
            "make the staging directory",
            "push the new platform checkout",
            "set the old checkout aside",
            "put the new checkout in place",
            "make ~/.config/tehas",
        ]
    );
}

fn setup_values() -> Setup {
    Setup {
        instance: settings::Instance {
            repo: "acme/web".to_owned(),
            control: "1".to_owned(),
            labellers: vec!["alice".to_owned(), "bob".to_owned()],
            provider: "local".to_owned(),
            model: "small-model".to_owned(),
        },
        endpoint: "https://models.example/v1".to_owned(),
        app_key: Some(format!("{CONFIG}/github-app.pem.setup")),
        app_id: Some(7),
    }
}

const SETUP: &str = "/home/tehas/tehas/current/bin/tehas setup --repo acme/web \
                     --labelers alice bob --provider local \
                     --model small-model --endpoint https://models.example/v1 \
                     --app-id 7 --app-key-file /home/tehas/.config/tehas/github-app.pem.setup";

#[test]
fn the_install_from_a_release_asks_and_says_as_at_c22f742a() {
    let files = files();
    let setup = setup_values();
    let parts = create::install_parts(
        &m(),
        IDS,
        &sources(From::Release { setup: &setup }, &files, true),
    )
    .unwrap();
    let check = user(CURRENT, "./install.sh --check");
    let checked = user(
        CURRENT,
        "timeout --kill-after=30s 10710 ./install.sh --check",
    );
    let r = Rec::default();
    let said = run_parts(&r, &parts);
    let mut want = vec![(S_RUN, make_config())];
    want.extend(the_pushes(&format!("{CONFIG}/github-app.pem.setup")));
    want.extend([
        (
            LAST_RUN,
            user(HOME, &format!("timeout --kill-after=30s 10710 {} {SETUP}", is_setup())),
        ),
        (
            S_RUN,
            user(
                HOME,
                &alone(HOME, "timeout --kill-after=30s 1710 rm -f -- /home/tehas/.config/tehas/github-app.pem.setup"),
            ),
        ),
        (
            S_RUN,
            user(HOME, "timeout --kill-after=30s 1710 systemctl --user enable tehas-clean.timer"),
        ),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_UNITS}"))),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_ROUTER}"))),
        ("ask", check.clone()),
        (LAST_RUN, user(HOME, FOLLOW_UPS)),
        (L_RUN, checked.clone()),
        (
            S_RUN,
            user(HOME, "timeout --kill-after=30s 1710 systemctl --user enable tehas-mcp.service"),
        ),
        (
            S_RUN,
            user(HOME, "timeout --kill-after=30s 1710 systemctl --user restart tehas-mcp.service"),
        ),
    ]);
    assert_eq!(r.take(), owned(&want));
    assert_eq!(
        said,
        [
            "make ~/.config/tehas",
            "push instance.env",
            "push models.json",
            "point tehas at the instance",
            "push the tokens",
            "push the app's key",
            "tehas setup",
            "remove the app key setup was given",
            "enable the cleaner's timer",
            "start the enabled timers and paths",
            "start the edge router where it is wanted",
            "bring the tools level with the release (bootstrap.sh user): already done",
            create::FOLLOW_UPS,
            "install.sh --check",
            "switch the MCP server on",
            "start the MCP server with the key",
        ]
    );

    // Tools behind the release's pins are brought level, then checked.
    let r = Rec::answering(&[(&check, 1, ""), (&checked, 1, "")]);
    let (done, said) = run_saying(&r, &parts.finish);
    assert_eq!(done.unwrap_err(), "install.sh --check: exit 1");
    assert_eq!(
        said[4..],
        [
            "bring the tools level with the release (bootstrap.sh user)",
            create::FOLLOW_UPS,
            "install.sh --check"
        ]
    );
    assert_eq!(
        r.take()[4..],
        owned(&[
            ("ask", check.clone()),
            (
                L_RUN,
                user(
                    CURRENT,
                    "timeout --kill-after=30s 10710 ./bootstrap.sh user"
                )
            ),
            (LAST_RUN, user(HOME, FOLLOW_UPS)),
            (L_RUN, checked),
        ])
    );

    let all = [parts.prepare, parts.apply, parts.setup, parts.finish].concat();
    each_fails_in_its_words(
        &all,
        Rec::default,
        &[
            (
                &user(
                    HOME,
                    &format!("timeout --kill-after=30s 10710 {} {SETUP}", is_setup()),
                ),
                "tehas setup",
            ),
            (&user(HOME, FOLLOW_UPS), create::FOLLOW_UPS),
            (
                &user(HOME, &alone(HOME, "timeout --kill-after=30s 1710 rm -f")),
                "remove the app key setup was given",
            ),
            (
                &user(
                    HOME,
                    "timeout --kill-after=30s 1710 systemctl --user restart tehas-mcp.service",
                ),
                "start the MCP server with the key",
            ),
        ],
    );
    // The last line setup said on standard error is its failure.
    let refused = Rec::default().with(
        &user(
            HOME,
            &format!("timeout --kill-after=30s 10710 {} {SETUP}", is_setup()),
        ),
        78,
        "",
        "TEHAS_REPO: refused",
    );
    let (done, _) = run_saying(&refused, &all);
    assert_eq!(
        done.unwrap_err(),
        "tehas setup: exit 78: the machine said \"TEHAS_REPO: refused\""
    );
}

#[test]
fn the_machine_table_asks_and_says_as_at_c22f742a() {
    let extra = settings::FactoryMachine {
        packages: vec!["sqlite3".to_owned()],
        ssh_keys: vec!["ssh-ed25519 AAAA k".to_owned()],
    };
    let steps = create::machine_extra_steps(&m(), IDS, &extra).unwrap();
    let dpkg = "incus exec a -- dpkg -s sqlite3 openssh-server";
    let r = Rec::answering(&[(dpkg, 1, "")]);
    let (done, said) = run_saying(&r, &steps);
    done.unwrap();
    let rules = "PasswordAuthentication no\nKbdInteractiveAuthentication no\n\
                 PermitRootLogin no\nAllowUsers tehas\n";
    let keys_to = user(
        HOME,
        "timeout --kill-after=30s 1710 tee -- /home/tehas/.ssh/authorized_keys",
    );
    assert_eq!(
        r.take(),
        with_input(&[
            ("ask", dpkg, None),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 apt-get update -q",
                None
            ),
            ("ask", dpkg, None),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 env DEBIAN_FRONTEND=noninteractive apt-get install -y -q \
                 -- sqlite3 openssh-server",
                None
            ),
            (
                FED_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 tee /etc/ssh/sshd_config.d/10-industry.conf",
                Some(rules)
            ),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 sshd -t",
                None
            ),
            (
                S_RUN,
                &user(
                    HOME,
                    "timeout --kill-after=30s 1710 install -d -m 700 -- /home/tehas/.ssh"
                ),
                None
            ),
            (FED_RUN, &keys_to, Some("ssh-ed25519 AAAA k\n")),
            (
                S_RUN,
                &user(
                    HOME,
                    "timeout --kill-after=30s 1710 chmod 600 -- /home/tehas/.ssh/authorized_keys"
                ),
                None
            ),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 systemctl enable --now ssh",
                None
            ),
            (
                S_RUN,
                "incus exec a -- timeout --kill-after=30s 1710 systemctl restart ssh",
                None
            ),
        ])
    );
    assert_eq!(
        said,
        [
            "refresh the package index",
            "install the factory's packages",
            "write sshd's rules",
            "check sshd's rules",
            "make ~/.ssh",
            "write the keys that may log in",
            "close the keys file",
            "offer SSH",
            "start sshd with its rules",
        ]
    );
    // Packages that are there are left alone.
    let r = Rec::default();
    let (done, said) = run_saying(&r, &steps[..2]);
    done.unwrap();
    assert_eq!(
        said,
        [
            "refresh the package index: already done",
            "install the factory's packages: already done"
        ]
    );
    assert_eq!(r.take(), by(&[("ask", dpkg), ("ask", dpkg)]));
    each_fails_in_its_words(
        &steps,
        || Rec::answering(&[(dpkg, 1, "")]),
        &[
            (
                "incus exec a -- timeout --kill-after=30s 1710 tee",
                "write sshd's rules",
            ),
            (
                "incus exec a -- timeout --kill-after=30s 1710 sshd",
                "check sshd's rules",
            ),
            (&keys_to, "write the keys that may log in"),
            (
                "incus exec a -- timeout --kill-after=30s 1710 systemctl restart",
                "start sshd with its rules",
            ),
        ],
    );
}

const KEPT: &str = "/home/tehas/.config/tehas/industry-kept";

#[test]
fn keep_restore_and_forget_ask_and_say_as_at_c22f742a() {
    let kept = ["instance".to_owned(), "env".to_owned()];
    let r = Rec::default();
    let (done, said) = run_saying(&r, &create::keep_steps(&m(), IDS, &kept).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        owned(&[
            (
                S_RUN,
                user(
                    HOME,
                    &alone(
                        HOME,
                        &format!("timeout --kill-after=30s 1710 mkdir -m 700 -- {KEPT}")
                    )
                )
            ),
            (
                S_RUN,
                user(
                    HOME,
                    &alone(
                        HOME,
                        &format!(
                            "timeout --kill-after=30s 1710 cp -a -- {CONFIG}/instance {CONFIG}/env {KEPT}/"
                        )
                    )
                )
            ),
        ])
    );
    assert_eq!(
        said,
        [
            "make the place for the previous files",
            "keep the previous files"
        ]
    );

    let (done, said) = run_saying(&r, &create::restore_steps(&m(), IDS, &kept).unwrap());
    done.unwrap();
    let back = |cmd: &str| {
        let cmd = alone(HOME, &format!("timeout --kill-after=30s 150 {cmd}"));
        ("run_last_error_within 240s", user(HOME, &cmd))
    };
    let rm = format!(
        "rm -rf -- {CONFIG}/instance {CONFIG}/env {CONFIG}/instance-dir \
         {CONFIG}/github-app.pem {CONFIG}/adapter-app.pem {CONFIG}/github-app.pem.setup \
         {CONFIG}/.github-app.pem.new {CONFIG}/.github-app.pem.setup.new \
         {CONFIG}/.env.new {CONFIG}/.instance-dir.new"
    );
    assert_eq!(
        r.take(),
        owned(&[
            back(&rm),
            back(&format!(
                "sh -c {} back {KEPT} {CONFIG} instance env",
                create::MOVE_BACK_SH
            )),
            back(&format!("sh -c {} empty {KEPT}", create::EMPTY_GONE_SH)),
        ])
    );
    assert_eq!(
        said,
        [
            "remove the files this run pushed",
            "put the previous files back",
            "remove the empty place they were kept",
        ]
    );
    // A first create's files are removed, and nothing is put back.
    let (done, said) = run_saying(&r, &create::restore_steps(&m(), IDS, &[]).unwrap());
    done.unwrap();
    assert_eq!(r.take(), owned(&[back(&rm)]));
    assert_eq!(said, ["remove the files this run pushed"]);

    let (done, said) = run_saying(&r, &create::forget_steps(&m(), IDS, &kept).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        owned(&[(
            S_RUN,
            user(
                HOME,
                &alone(
                    HOME,
                    &format!("timeout --kill-after=30s 1710 rm -rf -- {KEPT}")
                )
            )
        )])
    );
    assert_eq!(said, ["remove the copies of the previous files"]);
    assert!(create::keep_steps(&m(), IDS, &[]).unwrap().is_empty());
    assert!(create::forget_steps(&m(), IDS, &[]).unwrap().is_empty());

    each_fails_in_its_words(
        &create::keep_steps(&m(), IDS, &kept).unwrap(),
        Rec::default,
        &[("incus exec a", "make the place for the previous files")],
    );
    each_fails_in_its_words(
        &create::restore_steps(&m(), IDS, &kept).unwrap(),
        Rec::default,
        &[(
            &user(
                HOME,
                &alone(
                    HOME,
                    &format!(
                        "timeout --kill-after=30s 150 sh -c {}",
                        create::MOVE_BACK_SH
                    ),
                ),
            ),
            "put the previous files back",
        )],
    );
}

#[test]
fn the_previous_files_are_listed_as_at_c22f742a() {
    let find = user(
        HOME,
        "find /home/tehas/.config/tehas -mindepth 1 -maxdepth 2 -printf %P\n",
    );
    let r = Rec::answering(&[(
        &find,
        0,
        "instance\ninstance/instance.env\nenv\ninstance-dir\n",
    )]);
    assert_eq!(
        create::previous(&r, &m(), IDS).unwrap(),
        ["instance", "env", "instance-dir"]
    );
    assert_eq!(r.take(), owned(&[("ask", find.clone())]));
    // An empty instance directory is the one this run made.
    let r = Rec::answering(&[(&find, 0, "instance\nenv\n")]);
    assert_eq!(create::previous(&r, &m(), IDS).unwrap(), ["env"]);

    let failed = Rec::default().with(&find, 1, "", BOOM);
    assert_eq!(
        create::previous(&failed, &m(), IDS).unwrap_err(),
        format!("list the factory's files: exit 1: the machine said \"{BOOM}\"")
    );
    let broken = Rec::default().failing(&find, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(
        create::previous(&broken, &m(), IDS).unwrap_err(),
        "list the factory's files: incus: broken"
    );
    let left = Rec::answering(&[(&find, 0, "env\nindustry-kept\nindustry-kept/env\n")]);
    assert_eq!(
        create::previous(&left, &m(), IDS).unwrap_err(),
        format!(
            "{KEPT} on a holds previous files that a create or an upgrade kept and did not take \
             away. Where that run said to put them back, put them back in {CONFIG}; where it said \
                 nothing, as one that was killed, compare them with the files in place first. Then \
                 remove {KEPT}, and run the same command again"
        )
    );
}

/// The instance home a create made goes with its rollback, after the
/// question asked before it was made (tehas-app/tehas-industry#2797). These
/// lines are newer than c22f742a: they are held here beside the rest.
#[test]
fn the_instance_home_is_asked_for_removed_and_listed() {
    let ask = "incus exec a -- test -e /home/tehas/.config/tehas".to_owned();
    let there = Rec::answering(&[(&ask, 0, "")]);
    assert!(create::home_there(&there, &m()).unwrap());
    assert_eq!(there.take(), owned(&[("ask", ask.clone())]));
    let gone = Rec::default().with(&ask, 1, "", "");
    assert!(!create::home_there(&gone, &m()).unwrap());
    let odd = Rec::default().with(&ask, 2, "", BOOM);
    assert_eq!(
        create::home_there(&odd, &m()).unwrap_err(),
        format!("ask whether ~/.config/tehas is there: exit 2: the machine said \"{BOOM}\"")
    );

    assert!(
        create::home_removal_steps(&m(), IDS, false)
            .unwrap()
            .is_empty()
    );
    let r = Rec::default();
    let (done, said) = run_saying(&r, &create::home_removal_steps(&m(), IDS, true).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        owned(&[(
            "run_last_error_within 240s",
            user(
                HOME,
                &alone(
                    HOME,
                    &format!("timeout --kill-after=30s 150 rm -rf -- {CONFIG}")
                )
            )
        )])
    );
    assert_eq!(said, ["remove ~/.config/tehas, which this run made"]);

    let list = user(
        HOME,
        "find /home/tehas/.config -mindepth 1 -maxdepth 1 -printf %P\n",
    );
    let r = Rec::answering(&[(&list, 0, "systemd\n")]);
    create::home_gone(&r, &m(), IDS).unwrap();
    assert_eq!(r.take(), owned(&[("ask", list.clone())]));
    let left = Rec::answering(&[(&list, 0, "systemd\ntehas\n")]);
    assert_eq!(
        create::home_gone(&left, &m(), IDS).unwrap_err(),
        format!("{CONFIG} on a is still there after its removal")
    );
    let failed = Rec::default().with(&list, 1, "", BOOM);
    assert_eq!(
        create::home_gone(&failed, &m(), IDS).unwrap_err(),
        format!("list ~/.config after the removal: exit 1: the machine said \"{BOOM}\"")
    );
}

const RULES: &str = r#"{"api":1,"required":["TEHAS_REPO","TEHAS_CONTROL_ISSUE"],"roles":["DEVELOPER"],"settings":[
{"name":"TEHAS_REPO","rule":"repo","when":"required","default":null,"reason":"expected owner/name"}]}"#;

#[test]
fn the_settings_check_asks_and_says_as_at_c22f742a() {
    let rules = user(
        HOME,
        "/home/tehas/tehas/current/libexec/console settings rules --json",
    );
    let valid = "incus exec a --cwd /home/tehas -- /usr/sbin/runuser -u tehas -- /usr/bin/env \
                 XDG_RUNTIME_DIR=/run/user/1001 \
                 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1001/bus \
                 PATH=/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
                 /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
                 TEHAS_HOME=/home/tehas/tehas \
                 TEHAS_INSTANCE_DIR=/home/tehas/.config/tehas/instance \
                 TEHAS_WORK_REPO=/home/tehas/tehas/repos/web \
                 /home/tehas/tehas/current/libexec/console settings valid";
    let pushed = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\n";
    let check = |r: &Rec| {
        let mut said = Vec::new();
        let done =
            create::factory_settings_check(r, &m(), IDS, "v1.0.0", pushed, &mut |l: &str| {
                said.push(l.to_owned())
            });
        (done, said)
    };
    let fine = || Rec::answering(&[(&rules, 0, RULES), (valid, 0, "0\0\0\x30\0\0")]);
    let r = fine();
    let (done, said) = check(&r);
    done.unwrap();
    assert_eq!(said, ["tehas v1.0.0 takes instance.env"]);
    assert_eq!(
        r.take(),
        with_input(&[
            ("ask", &rules, None),
            (
                "input",
                valid,
                Some("TEHAS_CONTROL_ISSUE\0\x31\0TEHAS_REPO\0acme/web\0")
            ),
        ])
    );
    let refused = Rec::answering(&[
        (&rules, 0, RULES),
        (valid, 0, "0\0\0\x31\0expected owner/name\0"),
    ]);
    assert_eq!(
        check(&refused).0.unwrap_err(),
        "tehas v1.0.0 refuses: TEHAS_REPO: \"expected owner/name\""
    );
    for (line, what) in [
        (rules.as_str(), "ask tehas for its settings rules"),
        (valid, "check instance.env with tehas's rules"),
    ] {
        let failed = fine().with(line, 1, "", BOOM);
        assert_eq!(
            check(&failed).0.unwrap_err(),
            format!("{what}: exit 1: the machine said \"{BOOM}\"")
        );
        let broken = fine().failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
        assert_eq!(
            check(&broken).0.unwrap_err(),
            format!("{what}: incus: broken")
        );
    }
}

/// The pushed copy is read as the shell reads it: a required setting only a
/// line of a here document names is not set.
#[test]
fn the_settings_check_reads_the_pushed_copy_as_the_shell_does() {
    let rules = user(
        HOME,
        &format!("{CURRENT}/libexec/console settings rules --json"),
    );
    let valid = user(HOME, &format!("{CURRENT}/libexec/console settings valid")).replace(
        &format!(" {CURRENT}/"),
        &format!(
            " TEHAS_HOME={HOME}/tehas TEHAS_INSTANCE_DIR={CONFIG}/instance \
             TEHAS_WORK_REPO={HOME}/tehas/repos/web {CURRENT}/"
        ),
    );
    let pushed = "TEHAS_REPO=acme/web\ncat >/dev/null <<EOF\nTEHAS_CONTROL_ISSUE=1\nEOF\n";
    let r = Rec::answering(&[(&rules, 0, RULES), (&valid, 0, "0\0\0")]);
    let e = create::factory_settings_check(&r, &m(), IDS, "v1.0.0", pushed, &mut |_: &str| {})
        .unwrap_err();
    assert!(e.contains("TEHAS_CONTROL_ISSUE is not set"), "{e}");
}

#[test]
fn a_question_as_the_user_asks_and_fails_as_at_c22f742a() {
    let line = user("/", "id -u");
    let r = Rec::answering(&[(&line, 0, "{}\n")]);
    let out = create::ask_as_user(&r, &m(), IDS, "/", "ask its uid", &["id", "-u"]).unwrap();
    assert_eq!(out, b"{}\n");
    assert_eq!(r.take(), owned(&[("ask", line.clone())]));
    let failed = Rec::default().with(&line, 3, "", BOOM);
    assert_eq!(
        create::ask_as_user(&failed, &m(), IDS, "/", "ask its uid", &["id", "-u"]).unwrap_err(),
        format!("ask its uid: exit 3: the machine said \"{BOOM}\"")
    );
    let broken = Rec::default().failing(&line, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(
        create::ask_as_user(&broken, &m(), IDS, "/", "ask its uid", &["id", "-u"]).unwrap_err(),
        "ask its uid: incus: broken"
    );
    // The line adopt and archive run themselves.
    let l = create::as_user_line(&m(), IDS, "/", &["id", "-u"], None).unwrap();
    assert_eq!(format!("{} {}", l.program, l.args.join(" ")), line);
}

/// A run on the host itself as a named user: the one line the adapter
/// writes when `HostRunner::ask_as` is asked who and what (IND-G3 host
/// rows S2). No login, the command's first word its program.
#[test]
fn a_host_run_as_a_user_takes_the_adapter_line() {
    let cmd: Vec<String> = ["git", "clone", "--quiet", "u", "d"]
        .iter()
        .map(|w| (*w).to_owned())
        .collect();
    let l = provision::host_as_user("industry", &cmd);
    assert_eq!(l.program, "runuser");
    let words: Vec<&str> = l.args.iter().map(String::as_str).collect();
    assert_eq!(
        words,
        ["-u", "industry", "--", "git", "clone", "--quiet", "u", "d"]
    );
}

/// A run that outlives its bound got no answer, and what it was to change
/// may have happened: the port says so, and the step fails in its words.
#[test]
fn a_run_past_its_bound_may_have_happened() {
    let setup = user(
        HOME,
        &format!("timeout --kill-after=30s 10710 {} {SETUP}", is_setup()),
    );
    let r = Rec::default().failing(
        &setup,
        io::ErrorKind::TimedOut,
        "incus: no answer in 10800s",
    );
    let files = files();
    let s = setup_values();
    let parts = create::install_parts(
        &m(),
        IDS,
        &sources(From::Release { setup: &s }, &files, false),
    )
    .unwrap();
    // As the install runs it: the files applied, setup past its bound, then
    // the previous files put back, and nothing of the rest.
    let (done, _) = run_saying(&r, &parts.apply);
    done.unwrap();
    let step = parts.setup.last().unwrap();
    let (done, _) = run_saying(&r, &parts.setup);
    assert_eq!(
        done.unwrap_err(),
        "tehas setup: incus: no answer in 10800s; a step may still be at work in the machine"
    );
    let kept = ["env".to_owned()];
    let (done, said) = run_saying(&r, &create::restore_steps(&m(), IDS, &kept).unwrap());
    done.unwrap();
    assert_eq!(said[0], "remove the files this run pushed");
    let asked: Vec<String> = r.take().into_iter().map(|(_, l, _)| l).collect();
    let at = asked.iter().position(|l| l == &setup).unwrap();
    assert!(
        asked[at + 1].contains("rm -rf -- /home/tehas/.config/tehas/instance"),
        "{asked:#?}"
    );
    assert!(
        !asked
            .iter()
            .any(|l| l.contains("install.sh --check") || l.contains("tehas-clean.timer"))
    );
    let provision::create::Act::Machine {
        act: provision::create::MachineAct::Exec(run),
        ..
    } = &step.act
    else {
        panic!("a run on the machine");
    };
    match provision::over_runner(&r).exec(
        &provision::Target::Factory(provision::MachineName::new("a").unwrap()),
        run,
    ) {
        Err(provision::Fault::NoAnswer { bound, sent, .. }) => {
            assert_eq!(bound, provision::SETUP_BOUND);
            assert_eq!(sent, provision::Sent::Maybe);
        }
        other => panic!("{other:?}"),
    }
}

/// On the adapter upstream's path (#2634) the install leaves the parents
/// of root's directory for the client's files root's, written by root
/// alone, makes the directory in its prepare steps and pushes both
/// files to it as root's, the certificate 0644 and the key 0600, after the
/// instance's pushes.
#[test]
fn on_the_upstream_path_the_client_files_go_to_root_s_directory_as_root_s() {
    let (_files, up) = crate::common::example_upstream();
    let files = files();
    let mut src = sources(
        From::Checkout {
            platform: Path::new("/tmp/x/platform"),
            replace: false,
        },
        &files,
        false,
    );
    src.app_key = None;
    src.upstream = create::UpstreamClient::On {
        upstream: &up,
        cert: Path::new("/tmp/x/client.pem"),
    };
    let parts = create::install_parts(&m(), IDS, &src).unwrap();
    let r = Rec::answering(&[(NO_CHECKOUT, 1, "")]);
    run_parts(&r, &parts);
    let asked: Vec<(String, String)> = r.take().into_iter().map(|(h, l, _)| (h, l)).collect();
    let at = |how: &str, line: &str| {
        asked
            .iter()
            .position(|(h, l)| h == how && l == line)
            .unwrap_or_else(|| panic!("{line} not in {asked:#?}"))
    };
    let parents = at(
        S_RUN,
        &format!(
            "incus exec a -- timeout --kill-after=30s 1710 {} sh -c {} sh /etc/tehas /etc/tehas/upstream",
            after_setup(),
            crate::create::PARENTS_SH
        ),
    );
    let dir = at(
        S_RUN,
        &format!(
            "incus exec a -- {}",
            alone(
                "/root",
                "timeout --kill-after=30s 1710 install -d -m 700 -o root -g root /etc/tehas/upstream/tehas"
            )
        ),
    );
    let cert = at(
        PUSH_RUN,
        "incus file push /tmp/x/client.pem a/etc/tehas/upstream/tehas/client.pem --uid 0 --gid 0 --mode 0644",
    );
    let key = at(
        PUT_RUN,
        &format!(
            "incus exec a -- {} {} put /etc/tehas/upstream/tehas/client.key root:root 0600 {}",
            alone("/root", "timeout --kill-after=30s 30 sh -c"),
            provision::PUT_SH,
            crate::common::CLIENT_KEY_PEM.len()
        ),
    );
    let env = at(PUT_RUN, &tokens_put());
    assert!(
        parents < dir && dir < env && env < cert && cert < key,
        "{asked:#?}"
    );
    assert_eq!(
        asked
            .iter()
            .filter(|(_, l)| l.contains("/etc/tehas/upstream") && !l.contains("bootstrap.sh"))
            .count(),
        5,
        "{asked:#?}"
    );
    // bootstrap.sh root is given the four values after the user (the line
    // shows the two pins, one argument, unquoted); user and check are
    // given none.
    let pins = format!("{} {}", "11".repeat(32), "22".repeat(32));
    at(
        L_RUN,
        &format!(
            "incus exec a --cwd /home/tehas/tehas/platform -- timeout --kill-after=30s 10710 \
             ./bootstrap.sh root tehas --upstream https://gw.example.org:8481 \
             --upstream-spki {pins} --upstream-cert /etc/tehas/upstream/tehas/client.pem \
             --upstream-cert-key /etc/tehas/upstream/tehas/client.key"
        ),
    );
    at(
        L_RUN,
        &user(
            PLATFORM,
            "timeout --kill-after=30s 10710 ./bootstrap.sh user",
        ),
    );
    at(
        L_RUN,
        &user(
            PLATFORM,
            "timeout --kill-after=30s 10710 ./bootstrap.sh check",
        ),
    );
}

/// A host whose machine is a folder here: what a line writes there from its
/// input is written for real, by the shell, from an input that lost its last
/// byte. Every other line is kept, and works.
struct Cut {
    machine: testing::TestDir,
    asked: std::cell::RefCell<Vec<String>>,
}

impl create::Runner for Cut {
    fn machines(&self) -> impl Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<provision::Output> {
        self.run(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<provision::Output> {
        let line = format!("{program} {}", args.join(" "));
        self.asked.borrow_mut().push(line);
        Ok(provision::Output {
            status: Some(0),
            ..Default::default()
        })
    }

    fn input(&self, _: &str, args: &[String], stdin: &[u8]) -> io::Result<provision::Output> {
        use std::io::Write as _;
        use std::os::unix::fs::MetadataExt as _;
        let me = self.machine.path().metadata()?;
        let sh = args.iter().position(|a| a == "sh").unwrap();
        let mut child = std::process::Command::new("sh")
            .args(args[sh + 1..].iter().map(|a| match a.as_str() {
                at if at.starts_with('/') => format!("{}{at}", self.machine.path().display()),
                "root:root" => format!("{}:{}", me.uid(), me.gid()),
                a => a.to_owned(),
            }))
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(&stdin[..stdin.len() - 1])?;
        drop(pipe);
        let out = child.wait_with_output()?;
        Ok(provision::Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            ..Default::default()
        })
    }
}

/// A pipe that breaks while the tokens or the client's key go to the machine
/// stops the install there: the file on the machine is the one it had, with
/// nothing beside it, no later step runs, and the words name the step, the
/// file and the length, and show nothing of what was sent.
#[test]
fn a_pipe_that_breaks_stops_the_install_and_leaves_the_file_that_was_there() {
    let (_files, up) = crate::common::example_upstream();
    let files = files();
    let from = From::Checkout {
        platform: Path::new("/tmp/x/platform"),
        replace: false,
    };
    let mut src = sources(from, &files, false);
    src.app_key = None;
    src.upstream = create::UpstreamClient::On {
        upstream: &up,
        cert: Path::new("/tmp/x/client.pem"),
    };
    let steps = create::install_steps(&m(), IDS, &src).unwrap();
    let key = crate::common::CLIENT_KEY_PEM;
    for (what, at, body) in [
        ("push the tokens", "/home/tehas/.config/tehas/env", TOKENS),
        (
            "push the adapter upstream's client key",
            "/etc/tehas/upstream/tehas/client.key",
            key,
        ),
    ] {
        let first = steps.iter().position(|s| s.what == what).unwrap();
        assert!(first + 1 < steps.len(), "{what} is the last step");
        let r = Cut {
            machine: testing::TestDir::new("industry-cut-pipe"),
            asked: Default::default(),
        };
        let there = Path::new(&format!("{}{at}", r.machine.path().display())).to_owned();
        let folder = there.parent().unwrap();
        std::fs::create_dir_all(folder).unwrap();
        std::fs::create_dir_all(r.machine.join("root")).unwrap();
        std::fs::write(&there, "what it had\n").unwrap();
        let e = create::run_steps(&r, &steps[first..], &mut |_: &str| {}).unwrap_err();
        assert!(e.starts_with(&format!("{what}: ")), "{e}");
        let why = format!("{at}: not the {} bytes expected", body.len());
        assert!(e.contains(&why), "{e}");
        assert!(body.lines().all(|l| !e.contains(l)), "{what}: it is shown");
        assert_eq!(std::fs::read_to_string(&there).unwrap(), "what it had\n");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1, "{what}");
        assert!(r.asked.borrow().is_empty(), "{what}: {:#?}", r.asked);
    }
}

/// The command a person is given to look at the places where previous files
/// are kept, with the project the machine lives in.
#[test]
fn a_person_is_shown_the_kept_places_by_one_command() {
    assert_eq!(
        provision::look_in(None, "a", &["/x"]),
        "sudo incus exec a -- ls -lA /x"
    );
    assert_eq!(
        provision::look_in(Some("p"), "a", &["/x", "/y"]),
        "sudo incus --project=p exec a -- ls -lA /x /y"
    );
}

/// The commands a person is given to see the steps at work in a machine and the
/// units of its factory.
#[test]
fn a_person_is_shown_what_is_at_work_by_one_command() {
    for (project, flag) in [(None, ""), (Some("p"), "--project=p ")] {
        assert_eq!(
            provision::at_work_in(project, "a"),
            format!(
                "sudo incus {flag}exec a -- sh -c \"grep -lszx -e '--kill-[a]fter=30s' \
                 /proc/[0-9]*/cmdline\""
            )
        );
        assert_eq!(
            provision::units_in(project, "a", "u"),
            format!(
                "sudo incus {flag}exec a -- systemctl --user list-units --machine=u@ 'tehas-*'"
            )
        );
    }
}

/// A step on a factory's files that ends as one kept waiting does is told by
/// the machine's name, whichever way it goes there; one that does not wait for
/// others has its own exit.
#[test]
fn a_step_kept_waiting_is_told_by_its_machine() {
    let files = files();
    let from = From::Checkout {
        platform: Path::new("/tmp/x/platform"),
        replace: false,
    };
    let steps = create::install_steps(&m(), IDS, &sources(from, &files, false)).unwrap();
    for (what, waits) in [
        ("make ~/.config/tehas", true),
        ("push instance.env", true),
        ("push the tokens", true),
        ("make ~/tehas", false),
    ] {
        let step = steps.iter().find(|s| s.what == what).unwrap();
        let r = Rec::answering(&[("", 75, "")]);
        let said = create::run_steps(&r, std::slice::from_ref(step), &mut |_: &str| {});
        let why = if waits {
            "another step on these files has not ended on a: wait for its end, then run the \
             command again"
        } else {
            "exit 75"
        };
        assert_eq!(said.unwrap_err(), format!("{what}: {why}"));
    }
}

/// A write that the machine ended says so.
#[test]
fn a_write_that_its_machine_ended_says_so() {
    let files = files();
    let from = From::Checkout {
        platform: Path::new("/tmp/x/platform"),
        replace: false,
    };
    let steps = create::install_steps(&m(), IDS, &sources(from, &files, false)).unwrap();
    for what in ["push instance.env", "push the tokens"] {
        let step = steps.iter().find(|s| s.what == what).unwrap();
        for code in [124, 137] {
            let r = Rec::answering(&[("", code, "")]);
            let e = create::run_steps(&r, std::slice::from_ref(step), &mut |_: &str| {});
            assert_eq!(e.unwrap_err(), format!("{what}: ended by its limit"));
        }
    }
}

/// A `tehas setup` at work is told by its machine, whichever way the step goes
/// there, with the ways on in the project of the run.
#[test]
fn a_step_that_a_setup_keeps_out_says_how_to_go_on() {
    let step = |what: &str| {
        let files = files();
        let from = From::Checkout {
            platform: Path::new("/tmp/x/platform"),
            replace: false,
        };
        let steps = create::install_steps(&m(), IDS, &sources(from, &files, false)).unwrap();
        steps.into_iter().find(|s| s.what == what).unwrap()
    };
    let mut pushed = step("push instance.env");
    if let create::Act::Machine {
        act: create::MachineAct::Push { to, .. },
        ..
    } = &mut pushed.act
    {
        to.after_setup = true;
    }
    let run = |step: &Step, code| {
        let r = Rec::answering(&[("", code, "")]).in_project("fleet");
        let said = create::run_steps(&r, std::slice::from_ref(step), &mut |_: &str| {});
        (said.unwrap_err(), r.take().remove(0).1)
    };
    for step in [step("make ~/tehas"), pushed.clone()] {
        let (e, line) = run(&step, 113);
        assert!(line.contains("flock -n -s -E 113"), "{line}");
        assert_eq!(
            e,
            format!(
                "{}: a `tehas setup` that an earlier run began is still at work in a. `sudo incus \
                 --project=fleet exec a -- flock -n /home echo ended` says ended once it has \
                 ended, and nothing before. One that never ends goes with `sudo incus \
                 --project=fleet restart a --force`, which starts the machine anew and ends every \
                 cycle that runs there; a drain stays. Next: wait until the setup has ended, then \
                 run the same command again",
                step.what
            )
        );
    }
    let (e, _) = run(&step("push the tokens"), 113);
    assert_eq!(e, "push the tokens: exit 113", "it is no first step");
}
