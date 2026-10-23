# Running industry on one machine

Three user services and two timers. Industry's settings are not in this
repository. They are in a repository of their own, with the layout of
`example/` here, and the units read a checkout of it, kept at the merged
`main`, so a merged change to the settings reaches the loop within five
minutes and no branch someone works on does. The checkout's path is
`INDUSTRY_SETTINGS`, set in each unit.

| Unit | What it does |
| --- | --- |
| `industry-gateway.service` | The model gateway, from the settings' `[gateway]` |
| `industry-loop.service` | The loop: every factory's limit, every 30 seconds |
| `industry-pull.timer` | `git pull --ff-only` in the settings checkout, every five minutes |
| `industry-millwright.timer` | One run of millwright, every hour, when the settings have `[millwright]` |

## Paths

| Path | What |
| --- | --- |
| `~/.local/share/industry/src` | The checkout of this repository, the programs' source |
| `~/.local/share/industry/settings` | The checkout of the settings repository, on `main` (`INDUSTRY_SETTINGS`) |
| `~/.config/industry/secrets/industry.env` | The tokens, mode 600 (`crates/industry`, `--secrets`) |
| `~/.local/state/industry/loop` | The loop's lock, held clocks and status snapshot |
| `~/.local/state/industry/millwright` | Millwright's lock |
| `~/.local/bin/industry`, `~/.local/bin/industry-gateway` | The two programs |

## What the machine needs

The host of a one-machine industry:

| On the host | For |
| --- | --- |
| Incus, with a bridge the factories' machines reach the gateway on (`[gateway] listen`), and the industry user in `incus-admin` | Each factory is an Incus system container |
| `gh` | `industry factory create` downloads a factory's tehas release with it. It runs with the bot's `GH_TOKEN` from industry's secrets, so a private release repository is reachable without a login on the host |
| `minisign` | `create` checks the release installer's signature against tehas's release key before it runs it |
| Rust, with the toolchain `rust-toolchain.toml` names | `cargo install` of the two programs below, run inside the checkout: elsewhere rustup has no toolchain to choose |

Nothing of tehas is on the host: no checkout, no `cargo` for tehas's programs.
The release installer and `tehas setup` run inside each factory's machine.

## Install

```
git clone <this repository> ~/.local/share/industry/src
git clone <the settings repository> ~/.local/share/industry/settings
cd ~/.local/share/industry/src
cargo install --locked --root ~/.local --path crates/industry
cargo install --locked --root ~/.local --path crates/gateway
cd
mkdir -p ~/.local/state/industry/loop ~/.config/systemd/user
cp ~/.local/share/industry/src/deploy/*.service ~/.local/share/industry/src/deploy/*.timer ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now industry-gateway.service industry-loop.service industry-pull.timer
loginctl enable-linger "$USER"
```

The programs are installed again by hand after a change to the code: the
timer moves the settings, not the binaries.

The settings directory is a subdirectory of the checkout when the
repository holds more than the settings. Point the units at it with one
drop-in. systemd (246 or later) applies an `industry-.service.d` drop-in to
every `industry-*.service`:

```
# ~/.config/systemd/user/industry-.service.d/settings.conf
[Service]
Environment=INDUSTRY_SETTINGS=%h/.local/share/industry/settings/industry
```

`industry-pull.service` pulls the path it is given, which must be inside the
checkout; git finds the repository above it.

`industry factory add`, `factory set` and `pool set` write into the settings
checkout. Commit the change there and open a pull request on the settings
repository.

## Factories come from releases

`industry factory create <project>` makes a factory from the signed tehas
release at the factory's tag (the settings' `[backend]`): it downloads the
release and its installer, checks the installer's signature, pushes the files
into the machine, runs the installer as root (which prepares the machine and
places the release), pushes the instance directory and the tokens, then runs
`tehas setup` as the factory's user with the values of `instance.env` and
`install.sh --check`. `industry factory upgrade` is `tehas update --to <tag>`
on the machine, then the same install again. A tag older than v0.10.0 has no
installer and is refused before any machine is touched.

The release is downloaded with the factory's own `GH_TOKEN` (the merged
tokens: `<project>.env` over `industry.env`), and `tehas update --to` inside
the factory downloads with the same token. So each factory's bot needs read
access to the release repository until it is public, besides push on its
product. A factory with a bot of its own, has it in `<project>.env`.

Every factory's `instance.env` therefore sets what tehas requires of an
instance: `TEHAS_REPO`, `TEHAS_CONTROL_ISSUE`, `TEHAS_ALLOWED_LABELERS`,
`PI_ENSEMBLE_SUBAGENT_PROVIDER` and `PI_ENSEMBLE_SUBAGENT_MODEL`. The settings
refuse one that does not.

A factory made from a checkout cannot be upgraded by
`tehas update --to`, which a checkout host refuses. On the industry's host it is
made again from a release: drain and destroy the old machine, raise the tag
in `factory.toml` to a release with an installer, and `create`. tehas's manual
(`host/docs/host.md`, "Move a checkout host to releases") says how a host that
must keep its disk moves instead.

The loop runs Incus commands, so the user manager needs the `incus-admin`
group. A manager started before the user joined the group does not have it
until it starts again (the next boot, or every session of the user closing).
Until then a drop-in can run the loop through `sg`:

```
# ~/.config/systemd/user/industry-loop.service.d/sg.conf
[Service]
ExecStart=
ExecStart=/usr/bin/sg incus-admin -c "exec %h/.local/bin/industry loop --repo ${INDUSTRY_SETTINGS} --state %h/.local/state/industry/loop"
```

`industry status --state ~/.local/state/industry/loop` shows what the loop
decided on its last turn. After `industry factory create`, the factory
should show there without a problem line.

## Changing a token

`industry-gateway` reads `~/.config/industry/secrets/industry.env` only when
it starts (systemd's `EnvironmentFile`). After changing a token there, run
`systemctl --user restart industry-gateway`. `industry factory create` and
`upgrade` read the secrets files each time they run, so they need no
restart. The loop does not read them.

## Millwright

Off until the settings' `industry.toml` has `[millwright]` (see
`crates/settings`). To turn it on for a factory:

1. Make a GitHub account of its own for millwright: never the factory's bot,
   never one of `TEHAS_ALLOWED_LABELERS`. Give it write access to the
   product repository, so its labels and comments go through.
2. Put its token in `~/.config/industry/secrets/industry.env` as
   `INDUSTRY_MILLWRIGHT_TOKEN`, and a gateway key of 32 characters or more as
   `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`. Industry's names never reach a factory.
3. In a pull request: `[millwright]` in `industry.toml`, and in the factory's
   `instance.env` `TEHAS_FIXER_LOGIN` set to millwright's login. A `change`
   reaches a cycle only where the instance sets `TEHAS_WORK_IMAGES=1` or
   `TEHAS_WORK_FILES=1`; without them millwright can retry, ask or leave to a
   person, not change.
4. After the merge: `industry factory create <project>` to put the new
   `instance.env` on the factory, restart `industry-gateway.service` so it
   takes millwright's key, and enable the timer:

```
systemctl --user enable --now industry-millwright.timer
journalctl --user -u industry-millwright.service
```

Each run writes one line per factory: how many issues waited, what the
model was given and decided, and why the others were skipped. The first
run reads every issue and comment of the repository into the tickets index;
later runs read only what changed.
