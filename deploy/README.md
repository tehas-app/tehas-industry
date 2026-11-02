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

A new industry has no model endpoints. `[pool.main]` in the example ships with
`servers = []`, and the gateway starts with a pool like that and answers 503
to every call. `industry factory create` stops on a factory that uses
industry's models until its pool has a server, so fill them in first:

1. In a pull request on the settings repository, set `servers` under
   `[pool.main]` to the two entries the comment there shows: the main endpoint,
   then the backup. The gateway tries them in that order. A factory calls the
   gateway, never the endpoints.
2. Once the merge has reached the host, `sudo industry init` asks for each
   token the servers name.
3. `sudo systemctl restart industry-gateway`. The gateway reads its servers
   only when it starts.
4. `sudo industry factory create <project>`.

The chat, millwright and the concierge are refused by the settings while their
pool has no servers.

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
| `/usr/local/bin/industry`, `industry-gateway`, `industry-chat`, `industry-mcp`, `industry-millwright` | The programs, from the release; `.prev` beside each after an upgrade |
| `/usr/local/share/industry/skills` | The skills `industry chat create` puts in the chat's container, from the release; `skills.prev` beside it after an upgrade |
| `/var/lib/industry` | The `industry` user's home, with the settings deploy key in `.ssh/` |
| `/var/lib/industry/settings` | The settings checkout |
| `/var/lib/industry-gate` | The home of `industry-gate`, the chat gate's user, with only the gate's key in `.ssh/`; root's |
| `/etc/sudoers.d/industry-gate` | Lets `industry-gate` run the gate as `industry`, and nothing else |
| `/var/lib/industry/state/{loop,millwright,gateway}` | The loop's lock and snapshot, millwright's lock, the gateway's records, `live.json` (requests in flight, rewritten every 5 seconds) and `usage.db`, the long-term token totals built from the records |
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
to give the chat the new programs and skills.

After a host upgrade `industry status` may refuse for about 30 seconds. It
only reads the loop's snapshot in `/var/lib/industry/state/loop`, and this
version needs a field the snapshot on disk does not have: `tag`, what
`factory.toml` held when the loop last read the settings. The loop writes a
new snapshot on its next turn and the command works again; nothing is to fix.
`industry-chat` is unaffected: it reads the status as untyped JSON, keeps its
last read while a poll fails, and shows nothing for a field it cannot find.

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

**Every call fails with 503 and says the pool has no model server
configured.** The pool's `servers` are empty, or the gateway has not been
restarted since they were filled in. See the steps at the top.

**Token use reports that the records file was replaced.** The records file
was shorter than what `usage.db` had read from it, so adding to the totals could
count requests twice or lose them. The gate keeps the totals and adds nothing,
and goes on saying so after the new file has grown back. You decide: `usage.db`
can hold days the records file no longer does. To rebuild from the file there
is, delete `usage.db`, `usage.db-wal` and `usage.db-shm` in
`/var/lib/industry/state/gateway`. The same goes for a `usage.db` that does not
open. The gate never deletes it.

**Token use is not available, and the gate's log says `[gateway] records`
names another file.** The gateway's unit passes `--records`, which beats the
setting, so the setting names a file that nobody writes. Reading it would show
an idle mesh. Remove `records` from `[gateway]`, or set it to
`/var/lib/industry/state/gateway/records.jsonl`.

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
   when `industry-chat` starts and tells the session as `MW_FEED`. What a
   settings change needs, to reach a running chat or to reach its clone
   first, is under "What a settings change needs" below, after step 6.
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

### What a settings change needs

`industry-chat.service` reads the settings once, when it starts, and keeps
what it read: `industry.toml`, the factories of `[chat]`, each factory's
`instance.env` and `millwright.env`, each factory's `tag` from its
`factory.toml`, and the Tokens panels derived from them. A change to any of
them reaches the running chat only through a restart of it:

```
incus exec millwright -- systemctl restart industry-chat
```

The restart reads the container's clone, so first the merged value has to be
in it: `industry-chat-pull.timer` pulls the clone every five minutes, and
`industry chat create` runs the same pull (`industry-chat-pull.service`) and
restarts the chat after it, but only when something it writes changed, which
a settings merge is not. So restart after the pull has landed. A pull that
fails leaves the clone behind, and `chat create` starts the pull without
stopping when it fails. A change to the panels is the one settings change
`industry chat create` restarts the chat for on its own.

A value the chat reads at start is not read again until then.
`MW_MCP_URL` is such a value: `industry-chat` takes it from
`millwright.env` of the factory in the clone, and `TEHAS_DOMAIN` of
`instance.env` gives the URL when no `MW_MCP_URL` is set. Both belong in the
settings pull request, beside the other settings of that factory. Of the two,
`MW_MCP_URL` is the one value the chat cannot check before it starts: only
http or https with a host is accepted, and a URL with a user, a query or a
fragment is not refused here, the way the `mcp_url` of `factory.toml` is. The
chat still stops with 78, but on the line that names the factory, not the one
that names the file. The next paragraph shows how a local `MW_MCP_URL` can
hide this one.

Three readers do not wait for a restart. The skill's own scripts read
`millwright.env` of the clone afresh on every run, from the folder
`chat create` points them at with `MW_SETTINGS_DIR`; it never reads
`instance.env`. The factory's local
`~/.config/millwright/<project>.env` is sourced last, so a value there wins
over the clone: `MW_MCP_URL` is one of its settings, as the adapter's
README shows, and a value there hides the clone's. `chat create` rewrites
that file, so a value set there lasts only to the next `chat create`. The
two millwright verbs of `industry-mcp` reach the clone only through that same
`MW_SETTINGS_DIR`, which the chat passes in its own environment; a run
without it reads no clone at all, and a local `MW_SETTINGS_DIR` reaches only
them, not the chat, whose `MW_MCP_URL` comes from the clone alone. `industry
millwright` reads `instance.env` on each run. Keep `MW_RESERVED` short: the
loader expands every range once per script, and a range of ten thousand
numbers is ten thousand `seq` runs.

`MW_FEED` and `MW_WATCHED` belong in neither file: the chat passes them to
its sessions. So do `MW_MCP_URL` and `MW_MCP_KEY_FILE`, taken from the clone
and not from the local file. `MW_PASS_MINUTES`, `MW_IMPROVE_HOURS` and
`MW_TRIAGE_HOURS` are the chat's too: the scripts do not read them.

An MCP key is not read from the clone at all. `industry secrets set` puts it
in industry's secrets and restarts no unit of the container; `industry chat
create` writes it as a file of mode 600 into the chat's secret directory and
restarts the chat. So a rotated key needs `chat create`, and not a pull.

`industry settings check --repo /var/lib/industry/settings` reads the
schedule settings the same way the chat does, so run it on the checkout
before opening the pull request. A malformed value stops the chat at start, with 78 and one line per
problem, each naming `factories/<project>/<file>`. The unit is
`Restart=always` with a 30-second pause, so `journalctl -u industry-chat`
repeats the same lines, and a fix that arrives with the next pull is picked
up on its own. Three settings are silent in this path:
`TEHAS_MILLWRIGHT_FEED`, which leaves `MW_FEED` at `0`, with no line, when
the file is missing, unreadable, or sets anything but `1`; the Tokens panel
of a factory whose `instance.env` cannot be read, which simply does not
appear; and `MW_FACTORY_LOGIN`, unset by the same unreadable file, which
leaves the verbs that need it to stop with 78 at run time.

`chat create` stops with 78, before it touches anything, when `[chat]` or a
secret it needs is missing. It is safe to run again, and it is how the
container gets a new industry release or a changed secret:

- the container, isolated from the factories, 2 CPUs and 4 GiB, no nesting;
- its user `millwright` and the state in `/var/lib/industry-chat`, kept
  across runs: the chat's database, with which skills commit each shift ran and
  which skill files it read, transcripts, shift records, gh's token
  and the clone;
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
  each given on standard input, never on a command line, all but the gateway
  key, which goes to `/var/lib/industry-chat-relay`, readable only by the
  relay's user `chat-relay`. A key an earlier release left in the chat's
  secrets is deleted;
- a read-only clone of the settings, pulled every five minutes by
  `industry-chat-pull.timer` in the container, and read by
  `industry-chat.service` only when it starts;
- pi's `models.json`, pointed at the relay for the gateway's `[chat] pool`.
  pi holds no key: `industry-chat-relay.service` adds it (spec
  `2026-10-29-millwright-chat.md`, "Models");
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
- `industry-chat-relay.service` and `industry-chat.service` in the
  container, restarted when any of the above changed. A run that changed
  nothing restarts nothing.

On an install that ran an older release, an agent may have printed the
gateway key, and it then stays in the old transcripts in
`/var/lib/industry-chat/transcripts`. Rotate it after the upgrade.

`incus exec millwright -- journalctl -u industry-chat` shows the chat, and
`journalctl _COMM=sshd` on the host the gate's logins.

### A factory's token use

The landing site has a page for each factory of the settings,
`/factory/<project>`, with that factory's requests in flight, tokens per minute
and graphs, and nothing of any other factory (spec
`docs/specs/2026-11-01-factory-token-view.md`). Each factory's row on the landing
page links to it. It shows what goes through the gateway, so a factory with its
own `models.json` that points straight at a server has no rows.

To also open the page from the factory's dashboard, as a **Tokens** item, set
where a browser reaches the landing site and run `chat create`:

```toml
[chat]
url = "http://industry.tehas"
```

It is an origin, and its first label must be `industry`. A factory's dashboard
origin is that URL with `industry` replaced by the factory's name, which is what
`names` gives every factory. Only a factory whose `TEHAS_DOMAIN` is that host,
`acme-web.tehas` here, gets the item, and only that origin may frame its page.
Every other page of the site refuses any frame.

The page is for the tailnet only. It has no login, and the tailnet is what keeps
strangers out. So a factory whose dashboard is on a public name gets no item,
since a public page would have a menu item that opens nothing for most who see
it. Its page still opens from the landing page.

`chat create` restarts the chat when the URL changes, after pulling the settings
into its clone, and then runs `tehas panel set tokens --label Tokens --url
<url>/factory/<project>` on each factory that qualifies. The URL is public, as
all of a factory's `live/` is, and holds no secret. A set that fails is said in
the output and changes nothing else, neither the exit nor the other factories.
A tehas without panels (tehas#1145) fails this way.

A factory added later, or one that first gains panels from an upgrade, has the
item after the next `chat create`, and the chat, which reads the settings when it
starts, answers 404 for a new factory until then. Removing the setting leaves the
item on the dashboard until a person runs `tehas panel clear tokens`.
