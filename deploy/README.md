# Running industry on one machine

`industry init` sets a host up: Incus, the `industry` user, the settings
checkout, the secrets and the system units below. Industry's settings are not
in this repository. They are in a repository of their own, with the layout of
`example/` here. The host keeps a checkout of it at the merged default
branch, so a merged change to the settings reaches the loop within five
minutes and no branch someone works on does.

```
gh release download -R tehas-app/tehas-industry -p install
sudo sh install --token-file ~/token    # a file only you can read; never the token itself
sudo industry init
```

or, from a laptop with `gh` signed in, `industry bootstrap root@<host>`,
which brings the programs over ssh and runs `init` there. `init` asks for the
settings repository, makes a deploy key for it, asks for each token the
settings name, generates each factory's gateway key, starts the units and
checks them. A second run changes nothing that is right. `init --preseed
FILE` takes the answers from a file (`init --dump` prints one) and asks
nothing: it finishes what needs no person and says what it waits for.

`industry doctor` runs the same checks and changes nothing.

With the answer `names` (a suffix such as `tehas`), each factory has a name
on the tailnet: `<project>.tehas` is its dashboard and any name under it its
edge router (previews, prototypes). The bridge's dnsmasq answers the suffix
with the bridge's address and Caddy there picks the factory by name. The
tailnet needs a split-DNS rule sending the suffix to the bridge's address,
and the host must advertise the bridge's subnet route; both are the
machine's, not `init`'s.

## Units

System units, run as `industry` with the `incus-admin` group. Their sources
are `deploy/system/`; the program carries them, and `init` and `upgrade`
write them.

| Unit | What it does |
| --- | --- |
| `industry-gateway.service` | The model gateway, from the settings' `[gateway]` |
| `industry-loop.service` | The loop: every factory's limit, every 30 seconds |
| `industry-pull.timer` | `git pull --ff-only` in the settings checkout, every five minutes |
| `industry-millwright.timer` | One run of millwright, every hour, when the settings have `[millwright]` |

`journalctl -u industry-loop` and the like show what each did.
`industry status --state /var/lib/industry/state/loop` shows what the loop
decided on its last turn.

## Paths

| Path | What |
| --- | --- |
| `/usr/local/bin/industry`, `industry-gateway`, `industry-chat`, `industry-mcp`, `industry-millwright`, `industry-concierge` | The programs, from the release; `.prev` beside each after an upgrade |
| `/usr/local/share/industry/skills` | The skills `industry chat create` puts in the chat's container, from the release; `skills.prev` beside it after an upgrade |
| `/var/lib/industry` | The `industry` user's home, with the settings deploy key in `.ssh/` |
| `/var/lib/industry/settings` | The settings checkout |
| `/var/lib/industry-gate` | The home of `industry-gate`, the chat gate's user, with only the gate's key in `.ssh/`; root's |
| `/etc/sudoers.d/industry-gate` | Lets `industry-gate` run the gate as `industry`, and nothing else |
| `/var/lib/industry/state/{loop,millwright,gateway}` | The loop's lock and snapshot, millwright's lock, the gateway's records |
| `/etc/credstore.encrypted/` | The secrets, encrypted with `systemd-creds` |
| `/etc/industry/init.toml` | The answers `init` was given; no secret is in it |

## Secrets

Each layer is one encrypted credential: `industry.env` for every factory,
`<project>.env` over it for one factory, `millwright.env` for millwright. A
unit gets the layers it needs from systemd, decrypted for it alone, and
nothing else on the host reads them in plain text.

```
printf '%s' "$TOKEN" | sudo industry secrets set GH_TOKEN
sudo industry secrets set GH_TOKEN --factory acme-web < token-file
sudo industry secrets list
```

`secrets set` reads the value on standard input and restarts the units that
load that layer, so a changed gateway key does not leave factories with 401s.

## Factories

`sudo industry factory create <project>` (and `upgrade`, `drain` and the
others) runs as `industry` through `systemd-run`, with that factory's
credentials, so a person never handles the tokens. `init` prints the `create`
line of each factory in the settings that has no machine yet.

`create` makes a factory from the signed tehas release at the factory's tag
(the settings' `[backend]`): it downloads the release and its installer,
checks the installer's signature, pushes the files into the machine, runs the
installer as root (which prepares the machine and places the release), pushes
the instance directory and the tokens, then runs `tehas setup` as the
factory's user with the values of `instance.env` and `install.sh --check`.

Before the push, `create` copies the factory's current instance directory,
tokens and app key aside, as the factory's user, into
`~/.config/tehas/industry-kept` on the machine. tehas reads the instance on
every command, so a file it refuses would stop the factory's dispatcher and
Protolab. When anything from the push through `tehas setup` fails, `create`
removes what it pushed, puts the copies back and says so; its error quotes
the line tehas printed, such as `TEHAS_MILLWRIGHT_LOGIN is not valid`. On a
first create there is nothing to put back: the files pushed are removed, so
nothing half-made is left. Once setup has taken the files the copies are
removed. A failure after that, such as `install.sh --check`, leaves the new
files, since tehas has accepted them. A copy left by a `create` that was
killed stops the next one before it touches anything: put the files back
from it, or remove it, then run `create` again.

`industry factory upgrade` is
`tehas update --to <tag>` on the machine, then the same install again. A tag
older than v0.10.0 has no installer and is refused before any machine is
touched.

The upgrade drains first and undrains after. `--no-drain` skips both: no
`tehas drain`, `undrain` or `limit clear` is sent, and a limit the factory
holds, a person's or a drain, is left alone. It runs only `tehas update --to
<tag>` and checks the tag the factory then reports. It does not run the
install again, because `tehas setup` under running cycles is not proven safe,
so a change to the instance or the tokens needs `industry factory create`.
Use it only for a release that updates without a drain, and only for a factory
installed from a release. A failed upgrade adds no drain.

### Moving a standalone factory in

`sudo industry factory adopt <project> --repo <settings> --from <user@host>
[--rehearse]` moves a tehas factory that runs on its own host into the machine
`create` made for it. `<settings>` is `/var/lib/industry/settings`, with the
answers' `settings_dir` after it when the settings are in a directory of their
checkout. It runs as root with an explicit `--repo`, needs no secrets, and is
not one of the commands `industry` wraps. Root's ssh key must be in the source's
`authorized_keys`, and the source in root's `known_hosts`, because `BatchMode`
refuses an unknown host.

The machine should have no work. Create it on a repository nobody is
labelling, and run `industry factory drain <project>` straight after `create`.
Run `create` at the same tag the source runs. `adopt` reads the units the
source has enabled, and stops there if it cannot. It stops the machine's
`tehas-*.timer` and `tehas-*.path` units, `tehas-energy.service` and
`tehas-mcp.service`. It does not stop a cycle, so a running cycle stays active
and `unpack` refuses with its name. Then it runs one pipe: `tehas state pack -`
on the source over `ssh -o BatchMode=yes` into `tehas state unpack -` on the
machine as the factory's user. The remote command first sources
`~/tehas/env.sh`, as a non-interactive ssh must. The source must be stopped,
and the machine's tehas must list `state-move` in `tehas api --json`. The
checks of tag, schema and active units are `pack`'s and `unpack`'s. A `--from`
that is not `user@host` exits 78 before anything runs.

Once the state has arrived, `adopt`:

1. runs `store check` on both sides and prints one line: integrity, rows, and
   that they are the source's. A store that differs stops it here, with the
   state in place;
2. runs `bootstrap.sh user`, which brings pi-rukas and the tools level with
   the clones that came over;
3. recreates the docs server, because `live/` is a bind mount;
4. enables the units the source had enabled. `tehas-mcp.service` is left out,
   since `[chat]` decides it and holds its key.

The timers and paths stay stopped. `sudo industry factory create <project>`
again starts every enabled timer and path, the energy and top services, and
the edge router where `tehas-protolab.timer` or `tehas-preview.timer` is
enabled. The limit travels in `state/`: a source drained before it stopped
brings its drain, so the factory arrives held until `industry factory undrain
<project>`, and a drain set on the machine is lost at the swap. Both are safe.
`industry status --state /var/lib/industry/state/loop` then shows it among the
loop's factories.

One step is still by hand. The product's clone comes as the source left it,
and `tehas setup` runs the gates on it. When `create` stops at the gates on a
clone that is behind, run this as the factory's user and `create` again:

```
git -C ~/tehas/repos/<name> fetch origin
git -C ~/tehas/repos/<name> merge --ff-only origin/main
```

That belongs to `tehas setup`, and tehas#1184 asks for it there.

`--rehearse` passes `--rehearse` to both `pack` and `unpack`, which refuses a
rehearsal archive without it. It reports the machine's store and does none of
the steps after it. A rehearsal leaves the machine with an inconsistent copy.
Do not start it on that copy: run `industry factory destroy <project>
--delete-disk` and `create` again.

### What the image lacks

A factory's machine is a minimal image, and a rebuilt machine has only what
the settings say. `[machine]` in `factory.toml` says it:

```toml
[machine]
packages = ["sqlite3", "zstd", "tmux"]
ssh_keys = ["ssh-ed25519 AAAA... millwright"]
```

`create` and `upgrade` install the packages that are missing, and upgrade none,
so a run changes nothing under a cycle. A key makes the machine offer SSH:
`openssh-server`, keys only, the factory's user only, no root. The keys listed
are all of that user's `authorized_keys`, so a key added by hand goes at the
next `create`. A machine with none offers no SSH and is left alone, and `adopt`
says so, because a login that reached the source does not reach it. These are
public keys, so they belong in the settings; a private key never does.

The release is downloaded with the factory's own `GH_TOKEN` (the merged
tokens: `<project>.env` over `industry.env`), and `tehas update --to` inside
the factory downloads with the same token. So each factory's bot needs read
access to the release repository while it is private, besides push on its
product.

### A factory as a GitHub App

A factory can act as a GitHub App instead of a user's token (tehas
`host/docs/github-app.md`, where making one is described). Several factories
can share one app, or each have its own.

- The factory's `instance.env` names the app with `TEHAS_GITHUB_APP_ID`,
  `TEHAS_GITHUB_APP_INSTALLATION` and `TEHAS_BOT_LOGIN` (`<slug>[bot]`). All
  three or none; the settings refuse one or two.
- The app's private key is a secret, `INDUSTRY_GITHUB_APP_KEY`: the base64
  of the `.pem` file GitHub gave. In `industry.env` it is the key of the app
  every factory shares; in `<project>.env` the key of that factory's own.

```
base64 -w0 app.pem | sudo industry secrets set INDUSTRY_GITHUB_APP_KEY
base64 -w0 own.pem | sudo industry secrets set INDUSTRY_GITHUB_APP_KEY --factory acme-web
```

For such a factory, `create` downloads the release with a token of the app's
installation, gives the factory no `GH_TOKEN`, and hands the key and the IDs
to `tehas setup`, which checks them and installs the key on the machine.
`tehas update --to` inside the factory then downloads as the app. The
factory's tag must be a tehas release whose `tehas setup` takes an app.

Industry can read its own releases as an app too. With
`INDUSTRY_GITHUB_APP_ID` and `INDUSTRY_GITHUB_APP_INSTALLATION` in
`industry.env`, beside the key there, `industry upgrade` downloads with a token
of that installation, and `init` asks for the key instead of `GH_TOKEN`. The
installation must reach industry's release repository while it is private.
The first install (`deploy/install`) still takes a token, since industry is
not there yet to make one.

```
printf 123456 | sudo industry secrets set INDUSTRY_GITHUB_APP_ID
printf 7890123 | sudo industry secrets set INDUSTRY_GITHUB_APP_INSTALLATION
```

To move a running factory from a user's token to an app, set the three
settings and the key, then `industry factory upgrade` it to such a tag. The
upgrade's `tehas update` still runs as the factory's old token, so do it
while that token works, or move the factory by hand first.

Every factory's `instance.env` sets what tehas requires of an instance:
`TEHAS_REPO`, `TEHAS_CONTROL_ISSUE`, `TEHAS_ALLOWED_LABELERS`,
`PI_ENSEMBLE_SUBAGENT_PROVIDER` and `PI_ENSEMBLE_SUBAGENT_MODEL`. The settings
refuse one that does not.

`industry factory add`, `factory set` and `pool set` write into a settings
checkout. Commit the change there and open a pull request on the settings
repository.

## Upgrading industry

`sudo industry upgrade [--version vX.Y.Z]`, when a person runs it. It checks
the release's signature, refuses a downgrade without `--force` and a release
that refuses the current settings, keeps the programs and the chat's skills
as `.prev`, puts the release's in place, writes the units, restarts them and
checks them, and puts `.prev` back when the check fails. A program or the
skills the host did not have before are taken away again. It never touches a
factory, nor the chat's container: run `sudo industry chat create` after it
to give the chat the new programs and skills. Do that before you merge a setting
the chat's old program does not know: it refuses such settings at its next
start.

## When something goes wrong

**A factory upgrade failed.** The factory stays drained, and so does one that
was drained before the upgrade. `industry status` shows it held until
cleared. Read the output, fix the cause, and run `industry factory upgrade
<project>` again. If the factory is right as it is, run `industry factory
undrain <project>`.

**The upgrade stops on a component that `install.sh --check` reports as
DIFFERS and that follows a branch, not the tag (pi-rukas).** Only tehas's
bootstrap moves it. As the factory's user, in the machine:

```
~/tehas/current/bootstrap.sh user && . ~/tehas/env.sh && tehas update
```

Then `industry factory undrain <project>`. Industry never patches a
factory's files itself.

**`install.sh --check` reports `Follow-ups: NOT DONE` after `create`.** Run
`tehas update --pending` as the factory's user, then `create` again.

**Every call from a factory fails with 401.** The gateway passes a server's
401 on without trying the next server, so one wrong server key fails every
call of the pool. Set the key right with `industry secrets set`.

**A change to `[pool.*] servers` has no effect.** The gateway reads its
servers only when it starts. Run `sudo systemctl restart industry-gateway`.

**`industry upgrade` failed its check.** It has already put the `.prev`
programs and skills back and restarted the units. `journalctl -u
industry-gateway -u industry-loop` shows why it failed.

**A settings merge has not arrived.** Read `journalctl -u industry-pull`.
Look at the checkout as its owner, with `sudo -u industry git -C
/var/lib/industry/settings log -1`. As root, git refuses it for dubious
ownership. Do not add a `safe.directory` exception.

`industry doctor` checks everything again and changes nothing.

## Millwright

Off until the settings' `industry.toml` has `[millwright]` (see
`crates/settings`). To turn it on for a factory:

1. Make a GitHub account of its own for millwright: never the factory's bot,
   never one of `TEHAS_ALLOWED_LABELERS`. Give it write access to the
   product repository, so its labels and comments go through.
2. In a pull request: `[millwright]` in `industry.toml`, and in the factory's
   `instance.env` `TEHAS_MILLWRIGHT_LOGIN` set to millwright's login. A `change`
   reaches a cycle only where the instance sets `TEHAS_WORK_IMAGES=1` or
   `TEHAS_WORK_FILES=1`; without them millwright can retry, ask or leave to a
   person, not change.
3. After the merge: `sudo industry init` asks for millwright's token
   (`INDUSTRY_MILLWRIGHT_TOKEN`), generates its gateway key, writes and enables
   its timer and restarts the gateway. Then `sudo industry factory create
   <project>` puts the new `instance.env` on the factory.

`journalctl -u industry-millwright` shows each run: one line per factory, how
many issues waited, what the model was given and decided, and why the others
were skipped. The first run reads every issue and comment of the repository
into the tickets index; later runs read only what changed.

## The chat

A millwright per factory, always on, as a chat beside its queue (spec
`docs/specs/2026-10-29-millwright-chat.md`). It runs in one Incus system
container, `millwright`, beside the factories. Off until `industry.toml`
has `[chat]` (see `crates/settings`).

1. Make the chat's GitHub App and install it on each factory's repository
   and on the settings repository (permissions in the spec, "First
   deployment"). The container clones the settings with the App's token.
2. In a pull request to the settings: `[chat]`, and for each of its
   factories `millwright.env`, `millwright.md`, and
   `TEHAS_MILLWRIGHT_LOGIN=<app-slug>[bot]` in `instance.env`. Not
   `TEHAS_MCP` or `TEHAS_MCP_KEYS`: industry sets them, and the check
   refuses them there. Optional, on tehas v0.18.0 or later:
   `TEHAS_MILLWRIGHT_FEED=1` lets millwright give the first `tehas:ready` to
   an issue a person wrote. The chat reads it from its clone of the settings
   when `industry-chat` starts and tells the session as `MW_FEED`. So a
   change takes a restart once the container's clone has pulled it, up to
   five minutes after the merge: `incus exec millwright -- systemctl restart
   industry-chat`, after the `factory create` that puts it on the factory.
3. After the merge, `sudo industry init` asks for the App's key, and
   generates each factory's MCP key (`INDUSTRY_MCP_KEY_ACME_WEB`) and
   millwright's gateway key, which the chat shares. Or set the App's key
   yourself:

   ```
   base64 -w0 app.pem | sudo industry secrets set INDUSTRY_CHAT_APP_KEY
   ```
4. The chat's programs and skills come with the release: `install`,
   `bootstrap` and `upgrade` put `industry-chat`, `industry-mcp` and
   `industry-millwright` in `/usr/local/bin` and the skills in
   `/usr/local/share/industry/skills`. On a host installed from an older
   release, `sudo industry upgrade` runs that release's program, which puts
   only the programs it knew in place: `industry` and `industry-gateway`
   before the chat, and not `industry-millwright` before the release that
   ships it. Run it a
   second time, now with the new program, to bring the rest: `sudo
   industry upgrade --force --version <the same tag>`. Or run
   `deploy/install` again. `chat create` stops with 1, before it touches
   anything, while one of them is missing.
5. `sudo industry init` again on a host set up before the chat: it makes
   the user `industry-gate`, which the gate's key logs in as. sshd runs a
   forced command through the user's login shell, and `industry` is in
   `incus-admin`, which is root on the host, so `industry` keeps `nologin`
   and the gate gets a user of its own with `/bin/sh`: no password, no
   group but its own, a home that is root's. `chat create` lets it run the
   gate as `industry` through sudo, and nothing else. Public key login to
   it needs sshd's `UsePAM yes`, Ubuntu's default. `chat create` stops with
   78 while that user is missing, has no shell or is in another group.
6. `sudo industry factory create <project>` for each factory, so it knows
   the App's login and runs its MCP server: create writes `TEHAS_MCP=1` and
   the factory's key into its `~/.config/tehas/env` and switches
   `tehas-mcp.service` on as the factory's user. Then `sudo industry chat
   create`.

`chat create` stops with 78, before it touches anything, when `[chat]` or a
secret it needs is missing. It is safe to run again, and it is how the
container gets a new industry release or a changed secret:

- the container, isolated from the factories, 2 CPUs and 4 GiB, no nesting;
- its user `millwright` and the state in `/var/lib/industry-chat`, kept
  across runs: the chat's database, transcripts, gh's token and the clone;
- the tools the skills need (git, gh, jq, sqlite3, ssh) from the image's
  packages; node from nodejs.org and bun from its GitHub releases, each
  checked by its sha256, and pi and pi-rukas, all at the versions
  `crates/industry/src/chat.rs` pins, without pi-rukas's sandbox image.
  pi-rukas installs with bun, as on the factories. `chat create` stops
  before pi-rukas's installer when the pinned pi-rukas asks for a newer
  bun;
- `industry-chat`, `industry-mcp` and `industry-millwright` from
  `/usr/local/bin`, each pushed beside the one in the container and
  renamed over it, and the skills from `/usr/local/share/industry/skills`
  (or `--skills DIR`), all but release, which stays in the owner's own
  sessions; improve's review runs on the chat's schedule;
- the secrets as files of mode 600 in `/var/lib/industry-chat/secrets`,
  each given on standard input, never on a command line;
- a read-only clone of the settings, pulled every five minutes by
  `industry-chat-pull.timer` in the container;
- pi's `models.json`, pointed at the gateway's `[chat] pool`, with the key
  in pi's environment, not in the file;
- for each factory the skill's local settings,
  `~/.config/millwright/<project>.env`: the factory's folder in the clone,
  `MW_REACH=mcp` and `MW_GRANT=millwright`;
- the gate: a key pair made in the container; its public key as the only
  line of `/var/lib/industry-gate/.ssh/authorized_keys`, root's and mode
  644, `restrict` with the forced command `sudo -n -u industry
  /usr/local/bin/industry millwright-gate --repo <settings> --state
  /var/lib/industry/state/loop`; `/etc/sudoers.d/industry-gate`, mode 440,
  which lets `industry-gate` run exactly that command as `industry`
  without a password and keeps only `SSH_ORIGINAL_COMMAND`, checked with
  `visudo -cf` beside the one in use before it is renamed into place; and
  the container's `ssh gate` as `industry-gate`, pointed at the host's
  address on the bridge, `[gateway] listen`, with the host's key pinned.
  A gate key an earlier build put in `/var/lib/industry/.ssh/authorized_keys`
  is taken out;
- `industry-chat.service` in the container, restarted when any of the
  above changed. A run that changed nothing restarts nothing.

`incus exec millwright -- journalctl -u industry-chat` shows the chat, and
`journalctl _COMM=sshd` on the host the gate's logins.

## The concierge

A customer service bot on a factory's dashboard, for anonymous visitors. It
explains why a ticket is stuck and helps shape a request into an issue. The
design is `docs/specs/2026-10-30-concierge.md`. It runs in a container of its
own, shares nothing with the chat, has no shell tool, and only serves a factory
whose repository anyone can read. A factory on a private repository stays
closed.

Two words are used below. A **managed** factory has a folder in `factories/`
of the settings, so industry runs it. An **unmanaged** factory has none: it
runs on a host of its own, and a person types the commands there.

### What it waits for

The concierge cannot be turned on until one tehas release has both of these.
`tehas api --json` lists them under `features`.

| Feature | tehas issue | What it gives |
| --- | --- | --- |
| `panels` | tehas #1145 | a page on the dashboard that shows the concierge |
| `mcp-dashboard-keys` | tehas #1146 | a key that reads only what the dashboard shows |

On 2026-11-01 no release has both. v0.19.2, the latest, has neither. #1146 is
merged and waits for a release. #1145 is still open.

Until a release has both, stop at step 1 below and do not merge `[concierge]`:

- `concierge create` refuses a managed factory without them, with exit 78,
  before it touches anything.
- An unmanaged factory has no list to put the key in and no panel to show the
  page. A full key is no way round that: the concierge closes a factory whose
  key sees more than the dashboard does.
- Once `[concierge]` is merged, `factory create` and `factory upgrade` write a
  dashboard key to a managed factory. An older tehas does not read it. A factory
  with no chat then has no key at all, and `tehas-mcp.service` will not start.
  The command fails, and a failed upgrade leaves the factory drained.

### Turning it on

Do these in this order. Some steps ask for a command as a factory's user. On a
managed factory, open a shell in its machine. `tehas` here is the `user` of the
settings' `[backend]`:

```
incus exec <project> -- su -l tehas
. ~/tehas/env.sh
```

`exit` leaves that shell. On an unmanaged factory, log in to its host as its
user.

1. Choose the first factory, and move it to a tehas release with both features.
   - Managed: change `tag` in `factories/<project>/factory.toml` by a pull
     request. Wait up to five minutes for the host to pull it, then run `sudo
     industry factory upgrade <project>`.
   - Unmanaged: run `tehas update --to <tag>` on its host.

   Then run `tehas api --json` as the factory's user. Go on only when
   `features` lists `panels` and `mcp-dashboard-keys`.
2. `sudo industry upgrade`, to a release that has the concierge. A host on a
   release from before the concierge needs the second run with `--force` that
   the first run asks for. On a host with `[chat]`, then run `sudo industry chat
   create`, and go on only when it has finished. Do both before step 3: an older
   program refuses the table `[concierge]`, and `upgrade` leaves the chat on the
   program it had. "The chat and step 3" says why.
3. Add `[concierge]` to `industry.toml` by a pull request. `example/industry.toml`
   has the block, and `industry settings check` lists every problem. Leave out
   `app_id` until step 8. Put nothing else in this pull request, above all no
   new factory. "The gateway and steps 3 and 4" says why.
4. After the merge, wait up to five minutes for the host to pull it, then run
   `sudo industry init`. It does three things:
   - It generates `INDUSTRY_GATEWAY_KEY_CONCIERGE` and one
     `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>` for each factory, managed or not.
     `<PROJECT>` is the name in capitals with `-` as `_`.
   - It adds the name `concierge.<domain>`, where `<domain>` is your answer to
     `names`, and shuts every other site in Caddy to the concierge's address.
   - It restarts the gateway, once, at its end, so the gateway reads the new
     key. Do not restart the gateway yourself.

   If `init` stops to wait for something, do what it says and run it again. The
   restart comes with the run that finishes.

   Then run `sudo industry secrets list`. It must show those names. If it does
   not, `init` ran before the pull: wait and run it again.
5. Give each factory its key, then make the container.

   For a managed factory, `factory create` puts the key in its
   `~/.config/tehas/env` and starts `tehas-mcp.service`. A `factory upgrade`
   does not do this for a factory already at its tag. Drain it first, because
   `tehas setup` under running cycles is not proven safe. The drain waits for
   running cycles and stops none:

   ```
   sudo industry factory drain <project>
   sudo industry factory create <project>
   sudo industry factory undrain <project>
   ```

   For an unmanaged factory, a person carries the key across:

   1. On industry's host, read the key `init` made. `industry secrets` shows
      names only, so this asks systemd. Change the name to your project's:

      ```
      sudo systemd-creds decrypt /etc/credstore.encrypted/industry.env - \
        | sed -n 's/^INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE=//p'
      ```

      It prints the one key. Without the `sed` it prints every shared secret.
      Copy the key to the next step and nowhere else: not into a chat, an issue,
      a command line or the settings repository.
   2. On the factory's host, as its user, open `~/.config/tehas/env` in an editor
      and add these lines. If `TEHAS_MCP_DASHBOARD_KEYS` is there already, add
      the key to it after a space. Leave `TEHAS_MCP_KEYS` as it is, and never
      put the same key in both. These lines never go in `instance.env`.

      ```
      TEHAS_MCP=1
      TEHAS_MCP_DASHBOARD_KEYS="<the key>"
      ```
   3. Still as its user, start the server on that file:

      ```
      systemctl --user enable tehas-mcp.service
      systemctl --user restart tehas-mcp.service
      ```
   4. The factory's `/mcp` must answer at the `mcp_url` you gave in `[concierge]`.
      tehas's `host/docs/mcp-server.md`, "Switching it on", step 4, shows the
      route.

   Then, for either kind, run `sudo industry concierge create`. See "When
   `concierge create` stops" if it does.

   On a managed factory this also sets the panel. Until step 7 the panel shows a
   failed frame to everyone who opens the dashboard. To hide it, run `tehas panel
   clear concierge` as the factory's user. The next `concierge create` sets it
   again.
6. Open `http://concierge.<domain>/f/<project>` on the tailnet and try it. The
   first check of the gate runs at start, and the page says so while it is
   closed. See "When a factory is closed".
7. Give `url`'s name a way in from the internet, in the machine repository.
   Whatever does it must end TLS, forward to the container's port, and set
   the header `address_header` names on every request, overwriting what the
   client sent. Without that, a visitor can choose their own address and the
   limits per address hold nobody. Keep the container's port off the
   internet any other way.

   Then, on an unmanaged factory, set the panel as its user, with `label` and
   `url` from `[concierge]`:

   ```
   tehas panel set concierge --label <label> --url <url>/f/<project>
   ```

   On a managed factory whose panel you cleared, run `sudo industry concierge
   create`. Watch `sudo industry concierge status` for a week.
8. Later, for filing: make a GitHub App with Issues read and write, Metadata
   read and nothing else. Install it on the public repositories it serves,
   and only those. Set `INDUSTRY_CONCIERGE_APP_KEY` to the base64 of its
   `.pem` and `app_id`, `installation` and `login` in `[concierge]`. Run
   `sudo industry concierge create`. Do not set `app_id` before the release
   that has filing. The `File it` button follows that setting.

### The gateway and steps 3 and 4

The merge reaches the host by itself, and `init` is a person's step, so there
is a gap between them. The gateway reads its callers only when it starts.

During the gap the running gateway goes on as before. If it restarts in the gap
(a reboot, a crash, `industry upgrade`, `industry secrets set`), it starts
without the concierge as a caller, and its log says `caller concierge:
INDUSTRY_GATEWAY_KEY_CONCIERGE is not set`. The factories keep their models. No
concierge is running yet, so nothing is lost. `init` then makes the key and
restarts the gateway, and the concierge can call.

The concierge is the only caller that may wait like this. These stop the
gateway, and with it the models of every factory, with exit 78 and a new try
every 10 seconds:

- a new factory, `[chat]` or `[millwright]` whose key is not there yet;
- a concierge key that is there but malformed, shorter than 32 characters or
  the same as another caller's.

So keep the pull request of step 3 to `[concierge]`, and run `init` soon after
it. `journalctl -u industry-gateway` names the variable. `sudo industry init`
makes a missing key. To replace a bad one:

```
openssl rand -hex 24 | sudo industry secrets set INDUSTRY_GATEWAY_KEY_CONCIERGE
```

That restarts the gateway. Run `sudo industry concierge create` after it, so the
container gets the new key.

### The chat and step 3

The chat reads the settings too, from the clone in its container, with its own
`industry-chat`. `industry upgrade` changes neither, and that clone pulls a merge
within five minutes.

A chat on a program older than `[concierge]` keeps running after the pull. At its
next start (a reboot, a crash, a restart) it reads `unknown field concierge`,
exits 78 and tries again every 30 seconds, and it stays down until it gets the
new program. So step 2 gives it that program before the merge.

If the merge came first, run `sudo industry chat create`. The settings need no
change.

### When `concierge create` stops

It stops with 78, before it touches anything, when a setting or secret is
missing, a repository is not public, or a managed factory lacks a feature. It
says which. A missing key means step 4 has not run.

Past that point a failure says which step failed. Fix the cause and run it
again. A run that stopped halfway does all its work again.

- **`wait for the boot to end` fails.** The container did not finish booting in
  180 seconds. `incus exec concierge -- systemctl list-jobs` shows what it waits
  for. Do not turn on nesting to get past this: see below.
- **`the concierge's container is not at <address>`.** Something else holds that
  address on the bridge. Free it, run `incus restart concierge`, and run `concierge
  create` again.
- **`see the concierge answer` fails.** The service did not answer on its port in
  30 seconds. `incus exec concierge -- journalctl -u industry-concierge` says why.
  The sandbox is asked even so, and a service that stopped has no process left to
  ask, so the next line follows it. Fix the cause and run `concierge create` again.
- **`the concierge did not run under its sandbox`.** The service is stopped and
  will not start at boot. Do not start it by hand. Look for what changed in the
  image, see below, and run `concierge create` again.

`concierge create` is safe to run again, and it is how the container gets a new
release or a changed setting.

### The container and its sandbox

`concierge create` sets all of this. Leave it as it is: each line is there
because a hole in the service must find nothing to use.

- **No nesting.** `security.nesting` stays off. Nesting would boot the container
  too, but it gives far more than the service needs.
- **Two AppArmor rules.** `raw.apparmor` allows `signal (send) peer=**` and
  `ptrace (read) peer=**`. Without them `images:ubuntu/26.04` never finishes
  booting on a host with `kernel.apparmor_restrict_unprivileged_userns=1`. They
  reach no further than the container's own processes.
- **One CPU, 512 MiB, port isolated.** Other containers cannot reach it.
- **A fixed address.** It is the last address of the bridge's prefix, pinned and
  filtered, so nothing else can take it. Caddy answers that address with 403 on
  the chat and on every dashboard, and lets it reach `/mcp` only for its own
  factories.
- **No setuid file.** Each run removes the setuid and setgid bits from every file
  in the container.
- **Its user has no login shell.** The user `concierge` writes only
  `/var/lib/industry-concierge`. Its config and secrets are root's, under
  `/etc/industry-concierge`, and it reads them through its group, mode 640.
- **The unit's sandbox.** `deploy/concierge/industry-concierge.service` makes the
  system read only but for that one directory. `/tmp` and `/var/tmp` are private
  to the service. `/run/lock`, `/dev/shm` and `/dev/mqueue` are read only. It has
  no capabilities and a filter on system calls.
- **A drop-in that has the last word.** The image's generator writes a drop-in
  with `NoNewPrivileges=no` and `ProtectProc=default` for every service.
  `zzzz-sandbox.conf` sorts after it and says both lines again.
- **A check of the running process.** After each restart `concierge create` reads
  the process itself. Without `NoNewPrivs`, or with any capability, it stops the
  service, turns it off at boot and records nothing.

To see that check by hand:

```
incus exec concierge -- sh -c 'grep -E "NoNewPrivs|CapEff|CapBnd" \
  /proc/$(systemctl show -p MainPID --value industry-concierge)/status'
```

`NoNewPrivs` must be 1, and `CapEff` and `CapBnd` all zeros.

### Running it

`sudo industry concierge status` prints each factory's counts for today and
yesterday, and the state of its gate: conversations, messages, tokens, drafts,
filed, refusals by word. Counts only. Spend also shows in `industry status`,
under the caller `concierge`.

The container's state is `concierge.db` in `/var/lib/industry-concierge`.
Operators can read the chats there. They go 30 days after their last message.
Logs hold no text and no address.

**To stop it for every visitor at once:** `incus stop concierge`. The panel
then shows a failed frame, so also run `tehas panel clear concierge` as each
factory's user. `incus start concierge` brings it back, and the chats with it.
A factory taken out of `[concierge]` keeps its panel until that clear.

**When a factory is closed:** the page loads and says so, and every call
answers 403. `concierge status` shows why. A repository that went private
closes at once. A key that sees more than the dashboard does closes it. So does
GitHub being unreadable for 30 minutes. It opens by itself once the next check,
every 10 minutes, finds all of it right.

**Limits:** `[concierge.limits]` sets tokens, chats and filings per factory per
UTC day, and messages per chat. A hit stops the answers and says so. The
anonymous allowance from GitHub is 60 calls an hour for the whole service, and
visitors' lookups stop short of it so the gate can still ask. So lookups fail
for the rest of an hour on a busy day. The gate takes 6 calls an hour for each
factory, so from about 9 factories on one address visitors get no lookups.
