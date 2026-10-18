# Running industry on one machine

Three user services and a timer. They read a checkout of this repository
of their own, kept at the merged `main`, so a merged change to the settings
reaches the loop within five minutes and no branch someone works on does.

| Unit | What it does |
| --- | --- |
| `industry-gateway.service` | The model gateway, from `industry.toml`'s `[gateway]` |
| `industry-loop.service` | The loop: every factory's limit, every 30 seconds |
| `industry-pull.timer` | `git pull --ff-only` in the deployed checkout, every five minutes |

## Paths

| Path | What |
| --- | --- |
| `~/.local/share/industry/repo` | The deployed checkout of this repository, on `main` |
| `~/.config/industry/secrets/industry.env` | The tokens, mode 600 (`crates/industry`, `--secrets`) |
| `~/.local/state/industry/loop` | The loop's lock, held clocks and status snapshot |
| `~/.local/bin/industry`, `~/.local/bin/industry-gateway` | The two programs |

## Install

```
git clone <this repository> ~/.local/share/industry/repo
cargo install --locked --root ~/.local --path ~/.local/share/industry/repo/crates/industry
cargo install --locked --root ~/.local --path ~/.local/share/industry/repo/crates/gateway
mkdir -p ~/.local/state/industry/loop ~/.config/systemd/user
cp ~/.local/share/industry/repo/deploy/*.service ~/.local/share/industry/repo/deploy/*.timer ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now industry-gateway.service industry-loop.service industry-pull.timer
loginctl enable-linger "$USER"
```

The programs are installed again by hand after a change to the code: the
timer moves the settings, not the binaries.

The loop runs Incus commands, so the user manager needs the `incus-admin`
group. A manager started before the user joined the group does not have it
until it starts again (the next boot, or every session of the user closing).
Until then a drop-in can run the loop through `sg`:

```
# ~/.config/systemd/user/industry-loop.service.d/sg.conf
[Service]
ExecStart=
ExecStart=/usr/bin/sg incus-admin -c "exec %h/.local/bin/industry loop --repo %h/.local/share/industry/repo --state %h/.local/state/industry/loop"
```

`industry status --state ~/.local/state/industry/loop` shows what the loop
decided on its last turn.
