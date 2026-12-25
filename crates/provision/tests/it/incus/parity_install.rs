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
// installer, bootstrap.sh, install.sh and setup 2 h; and a limit in the
// machine a little under it, kept by `timeout` there (1710 s and 7110 s), so
// the machine ends the run before the host stops waiting. A run given an
// input keeps its step's bound, where it was asked within 25 s. Otherwise
// the lines, inputs and words are as at c22f742a. And a push, which rode
// the runner's flat bound, is ended at its own, PUSH_BOUND, which keeps
// that bound's 30 min. And the installer run carries TMPDIR of this run's
// release directory, so the installer's own mktemp staging lands root's
// alone (tehas-app/tehas-industry#2796).
const S_RUN: &str = "run_env_within 1800s";
const PUSH_RUN: &str = "run_env_within 1800s";
const L_RUN: &str = "run_env_within 7200s";
const LAST_RUN: &str = "run_last_error_within 7200s";

const IDS: Ids = Ids {
    uid: 1001,
    gid: 1002,
};
const HOME: &str = "/home/tehas";
const PLATFORM: &str = "/home/tehas/tehas/platform";
const CURRENT: &str = "/home/tehas/tehas/current";
const CONFIG: &str = "/home/tehas/.config/tehas";

/// A command as the factory's user in `cwd`, as create's `as_user` wrote it.
fn user(cwd: &str, cmd: &str) -> String {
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

/// Words for the shell, each quoted.
fn quoted(line: &str) -> String {
    line.split(' ')
        .map(|w| format!("'{w}'"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A file of the factory's user, written as that user, mode 0600.
fn pushed(from: &str, to: &str) -> String {
    format!(
        "bash -c exec incus {} '{}' {} < '{from}'",
        quoted("exec a --cwd / -- /usr/sbin/runuser -u tehas -- sh -c"),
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
        assert_eq!(done.unwrap_err(), format!("{what}: exit 1: {BOOM}"));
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
        "incus exec a --env TMPDIR={STAGE} -- timeout --kill-after=30s 7110 sh \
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
                "incus exec a --env TMPDIR=/var/lib/tehas-stage.t7Hq2Nxv4P -- timeout --kill-after=30s 7110 sh",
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
        env: Path::new("/tmp/x/env"),
        app_key: Some(app_key()),
        upstream: provision::create::UpstreamClient::Closed,
        mcp,
    }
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

/// The app's key written at `to` as the factory's user, mode 0600: the line
/// tells its length, and the key is on standard input alone.
fn key_put(to: &str) -> String {
    format!(
        "incus exec a --cwd / -- /usr/sbin/runuser -u tehas -- sh -c {} put {to} 0600 {}",
        provision::PUT_AS_USER_SH,
        APP_KEY.len()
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
        "timeout --kill-after=30s 1710 install -d -m 700 -- /home/tehas/.config \
         /home/tehas/.config/tehas /home/tehas/.config/tehas/instance",
    )
}

fn make_tehas() -> String {
    user(
        HOME,
        "timeout --kill-after=30s 1710 install -d -- /home/tehas/tehas",
    )
}
const START_UNITS: &str = "bash -c systemctl --user list-unit-files --state=enabled --plain \
                           --no-legend 'tehas-*.timer' 'tehas-*.path' | cut -d' ' -f1 \
                           | xargs -r systemctl --user start";
const START_ROUTER: &str = "bash -c systemctl --user is-enabled -q tehas-preview.timer || exit 0; \
                            . /home/tehas/tehas/env.sh && \
                            docker compose -f /home/tehas/tehas/edge/router.compose.yaml up -d";
const FOLLOW_UPS: &str = "timeout --kill-after=30s 7110 bash -c . /home/tehas/tehas/env.sh; \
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
        (PUSH_RUN, pushed("/tmp/x/env", &format!("{CONFIG}/env"))),
        (PUT_RUN, key_put(key_to)),
    ]
}

/// Lines as asked; the one an install gives an input is the app's key.
fn owned(lines: &[(&str, String)]) -> Vec<Asked> {
    lines
        .iter()
        .map(|(how, l)| {
            let input = (*how == PUT_RUN).then(|| APP_KEY.as_bytes().to_vec());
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
            "incus exec a --cwd /home/tehas/tehas/platform -- timeout --kill-after=30s 7110 ./bootstrap.sh root tehas".to_owned(),
        ),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 7110 ./bootstrap.sh user")),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 7110 ./bootstrap.sh check")),
        (LAST_RUN, user(PLATFORM, "timeout --kill-after=30s 7110 ./install.sh")),
        (
            S_RUN,
            user(HOME, "timeout --kill-after=30s 1710 systemctl --user enable tehas-clean.timer"),
        ),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_UNITS}"))),
        (S_RUN, user(HOME, &format!("timeout --kill-after=30s 1710 {START_ROUTER}"))),
        (LAST_RUN, user(HOME, FOLLOW_UPS)),
        (L_RUN, user(PLATFORM, "timeout --kill-after=30s 7110 ./install.sh --check")),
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
            (
                &pushed("/tmp/x/env", &format!("{CONFIG}/env")),
                "push the tokens",
            ),
            (
                &key_put(&format!("{CONFIG}/github-app.pem")),
                "push the app's key",
            ),
            (
                "incus exec a --cwd /home/tehas/tehas/platform --",
                "bootstrap.sh root",
            ),
            (
                &user(PLATFORM, "timeout --kill-after=30s 7110 ./install.sh"),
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
        "timeout --kill-after=30s 7110 ./install.sh --check",
    );
    let r = Rec::default();
    let said = run_parts(&r, &parts);
    let mut want = vec![(S_RUN, make_config())];
    want.extend(the_pushes(&format!("{CONFIG}/github-app.pem.setup")));
    want.extend([
        (LAST_RUN, user(HOME, &format!("timeout --kill-after=30s 7110 {SETUP}"))),
        (
            S_RUN,
            user(
                HOME,
                "timeout --kill-after=30s 1710 rm -f -- /home/tehas/.config/tehas/github-app.pem.setup",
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
                user(CURRENT, "timeout --kill-after=30s 7110 ./bootstrap.sh user")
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
                &user(HOME, &format!("timeout --kill-after=30s 7110 {SETUP}")),
                "tehas setup",
            ),
            (&user(HOME, FOLLOW_UPS), create::FOLLOW_UPS),
            (
                &user(HOME, "timeout --kill-after=30s 1710 rm -f"),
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
        &user(HOME, &format!("timeout --kill-after=30s 7110 {SETUP}")),
        78,
        "",
        "TEHAS_REPO: refused",
    );
    let (done, _) = run_saying(&refused, &all);
    assert_eq!(
        done.unwrap_err(),
        "tehas setup: exit 78: TEHAS_REPO: refused"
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
                    &format!("timeout --kill-after=30s 1710 mkdir -m 700 -- {KEPT}")
                )
            ),
            (
                S_RUN,
                user(
                    HOME,
                    &format!(
                        "timeout --kill-after=30s 1710 cp -a -- {CONFIG}/instance {CONFIG}/env {KEPT}/"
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
    let rm = format!(
        "timeout --kill-after=30s 1710 rm -rf -- {CONFIG}/instance {CONFIG}/env {CONFIG}/instance-dir \
         {CONFIG}/github-app.pem {CONFIG}/github-app.pem.setup \
         {CONFIG}/.github-app.pem.new {CONFIG}/.github-app.pem.setup.new"
    );
    assert_eq!(
        r.take(),
        owned(&[
            (S_RUN, user(HOME, &rm)),
            (
                S_RUN,
                user(
                    HOME,
                    &format!(
                        "timeout --kill-after=30s 1710 mv -t {CONFIG} -- {KEPT}/instance {KEPT}/env"
                    )
                )
            ),
            (
                S_RUN,
                user(
                    HOME,
                    &format!("timeout --kill-after=30s 1710 rmdir -- {KEPT}")
                )
            ),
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
    assert_eq!(r.take(), owned(&[(S_RUN, user(HOME, &rm))]));
    assert_eq!(said, ["remove the files this run pushed"]);

    let (done, said) = run_saying(&r, &create::forget_steps(&m(), IDS, &kept).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        owned(&[(
            S_RUN,
            user(
                HOME,
                &format!("timeout --kill-after=30s 1710 rm -rf -- {KEPT}")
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
            &user(HOME, "timeout --kill-after=30s 1710 mv"),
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
        format!("list the factory's files: exit 1: {BOOM}")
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
            "{KEPT} on a holds the files a create kept and did not put back: put them \
             back in {CONFIG} or remove {KEPT}, then create again"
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
        format!("ask whether ~/.config/tehas is there: exit 2: {BOOM}")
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
            S_RUN,
            user(
                HOME,
                &format!("timeout --kill-after=30s 1710 rm -rf -- {CONFIG}")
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
        format!("list ~/.config after the removal: exit 1: {BOOM}")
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
        "tehas v1.0.0 refuses: TEHAS_REPO: expected owner/name"
    );
    for (line, what) in [
        (rules.as_str(), "ask tehas for its settings rules"),
        (valid, "check instance.env with tehas's rules"),
    ] {
        let failed = fine().with(line, 1, "", BOOM);
        assert_eq!(
            check(&failed).0.unwrap_err(),
            format!("{what}: exit 1: {BOOM}")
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
        format!("ask its uid: exit 3: {BOOM}")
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
    let setup = user(HOME, &format!("timeout --kill-after=30s 7110 {SETUP}"));
    let r = Rec::default().failing(&setup, io::ErrorKind::TimedOut, "incus: no answer in 7200s");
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
    assert_eq!(done.unwrap_err(), "tehas setup: incus: no answer in 7200s");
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
        key: Path::new("/tmp/x/client.key"),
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
            "incus exec a -- timeout --kill-after=30s 1710 sh -c {} sh /etc/tehas /etc/tehas/upstream",
            crate::create::PARENTS_SH
        ),
    );
    let dir = at(
        S_RUN,
        "incus exec a -- timeout --kill-after=30s 1710 install -d -m 700 -o root -g root /etc/tehas/upstream/tehas",
    );
    let cert = at(
        PUSH_RUN,
        "incus file push /tmp/x/client.pem a/etc/tehas/upstream/tehas/client.pem --uid 0 --gid 0 --mode 0644",
    );
    let key = at(
        PUSH_RUN,
        "incus file push /tmp/x/client.key a/etc/tehas/upstream/tehas/client.key --uid 0 --gid 0 --mode 0600",
    );
    let env = at(PUSH_RUN, &pushed("/tmp/x/env", &format!("{CONFIG}/env")));
    assert!(
        parents < dir && dir < env && env < cert && cert < key,
        "{asked:#?}"
    );
    assert_eq!(
        asked
            .iter()
            .filter(|(_, l)| l.contains("/etc/tehas/upstream") && !l.contains("bootstrap.sh"))
            .count(),
        4,
        "{asked:#?}"
    );
    // bootstrap.sh root is given the four values after the user (the line
    // shows the two pins, one argument, unquoted); user and check are
    // given none.
    let pins = format!("{} {}", "11".repeat(32), "22".repeat(32));
    at(
        L_RUN,
        &format!(
            "incus exec a --cwd /home/tehas/tehas/platform -- timeout --kill-after=30s 7110 \
             ./bootstrap.sh root tehas --upstream https://gw.example.org:8481 \
             --upstream-spki {pins} --upstream-cert /etc/tehas/upstream/tehas/client.pem \
             --upstream-cert-key /etc/tehas/upstream/tehas/client.key"
        ),
    );
    at(
        L_RUN,
        &user(
            PLATFORM,
            "timeout --kill-after=30s 7110 ./bootstrap.sh user",
        ),
    );
    at(
        L_RUN,
        &user(
            PLATFORM,
            "timeout --kill-after=30s 7110 ./bootstrap.sh check",
        ),
    );
}
