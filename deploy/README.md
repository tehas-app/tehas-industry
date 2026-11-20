# Running industry on one machine

`industry init` sets a host up: Incus, the `industry` user, the settings
checkout, the secrets and the system units below. Industry's settings are not
in this repository. They are in a repository of their own, with the layout of
`example/` here. The host keeps a checkout of it at the merged default
branch, so a merged change to the settings reaches the loop within five
minutes and no branch someone works on does.

```
gh release download -R tehas-app/tehas-industry -p install
sudo sh install --app-id 5452597 --app-key-file ~/app.pem   # the industry's GitHub App
sudo industry init
```

`install` reads the private release repository as the industry's GitHub App
(`--app-id`, and the app's `.pem` file), the app industry acts as from then
on. `--token-file ~/token` (a file only you can read; never the token itself)
is for the first download of a host that has no app yet, and is the only
use industry makes of a user's token: it keeps none.

or, from a laptop with `gh` signed in, `industry bootstrap root@<host>`, which
brings the programs over ssh and runs `init` there. `init` asks for the
settings repository, makes a deploy key for it, sets up the industry's GitHub
App (see "The industry's GitHub App"), asks for each token the settings name,
generates each factory's gateway key, starts the units and checks them. A
second run changes nothing that is right. `init --preseed FILE` takes the
answers from a file (`init --dump` prints one) and asks nothing: it finishes
what needs no person and says what it waits for.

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

The workshop, millwright and the concierge are refused by the settings while their
pool has no servers.

With the answer `names` (a suffix such as `tehas`), each factory has a name
on the tailnet: `<project>.tehas` is its dashboard and any name under it its
edge router (previews, prototypes). The bridge's dnsmasq answers the suffix
with the bridge's address and Caddy there picks the factory by name. The
tailnet needs a split-DNS rule sending the suffix to the bridge's address,
and the host must advertise the bridge's subnet route; both are the
machine's, not `init`'s.

With `[workshop]`, Caddy's site for `chat.<suffix>` and `industry.<suffix>`
answers 403 to a client whose address Caddy sees on the bridge, other than
the bridge's own address (spec `2026-11-01-chat-messages.md`, "The door"):
no factory, cycle or the workshop's container reaches the chat site or the
landing page. The refused range is the bridge's own `/24`, from `[gateway]
listen`. A tailnet client arrives through the subnet route as its own
address, so it is not on that range and is answered as before. The rule
refuses an address, not a client: the senders of `[chat.senders]` stay the
real gate. `init` writes it; the check is:

```sh
# from a cycle's container or a factory: expect 403
incus exec <project> -- curl -s -o /dev/null -w '%{http_code}\n' http://chat.<suffix>/
# from a tailnet client: expect anything but 403
curl -s -o /dev/null -w '%{http_code}\n' http://chat.<suffix>/
```

The `403` case needs the container to resolve the name through the bridge's
dnsmasq.

With `[wizard]` the door has one exception. The wizard's container, at its
fixed address on the bridge (the one below the concierge's, pinned and
filtered by `industry wizard create`), may reach paths that start with
`/wizard/`, matched with case, on this site and nothing else. The workshop
answers those routes only with the wizard's key, and refuses with 400 any
path that holds a `.` or `..` segment or an encoded `/`, `.` or `%`.
`chat.<suffix>` and `industry.<suffix>` are one Caddy site with one door, so
the exception holds on both names; the workshop serves the wizard's routes
on the landing site's name only. Every other site, the landing page's other
paths, the dashboards, the previews, each factory's `/mcp`, the concierge's
and the gateway's, answers the wizard's address with 403. The check:

```sh
# from the wizard's container (install curl in it first if its image has none):
# expect anything but 403, then 403
incus exec wizard -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/wizard/who
incus exec wizard -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/
# from a cycle's container or a factory: expect 403
incus exec <project> -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/wizard/who
```

With `[obeya]` the door has one more exception of the same kind. Obeya's
container, at its fixed address on the bridge (the one below the wizard's),
may reach paths that start with `/obeya/`, matched with case, on this site
and nothing else, and the workshop answers them only with
`INDUSTRY_OBEYA_KEY`. Every other site, the wizard's among them, answers
Obeya's address with 403, and Obeya's site answers the wizard's with 403.
The same check holds with `obeya` and `/obeya/who` in place of `wizard` and
`/wizard/who`.

Each factory of `[workshop]` has the same door on `/host/*` of its own name,
`<project>.<suffix>`: that path goes to the workshop, which serves the host
bridge there and sends ticket links on to the host site, with no session
(spec `2026-11-08-host-bridge.md`). The factory's own pages and `/mcp` on
that name stay as they were. A factory only under `[concierge]` gets no
`/host/*`. Each such factory also has a host site,
`<project><host_label>.<suffix>` (see "Ticket pages on a host site"), that
goes to the workshop whole behind the same door.

The host bridge is for the tailnet names only. A proxy that publishes a
dashboard under a public name must keep pointing at the factory's port 8080 and never at its tailnet name. On 8080
tehas answers 404 under `/host/`, so a public page links its tickets to
GitHub and no ticket page is put in front of the internet.

## Units

System units, run as `industry` with the `incus-admin` group. Their sources
are `deploy/system/`; the program carries them, and `init` and `upgrade`
write them.

| Unit | What it does |
| --- | --- |
| `industry-gateway.service` | The model gateway, from the settings' `[gateway]` |
| `industry-loop.service` | The loop: every factory's limit, every 30 seconds |
| `industry-pull.timer` | `git pull --ff-only` in the settings checkout, every five minutes, then `industry init --units-only` |
| `industry-disk.timer` | `industry disk guard --once`, every minute: reads the disk that holds the Incus pool and what each running cycle writes (`tehas disk --cycles --json` as the factory's user when its `tehas api` lists `cycle-writes`; industry makes no Docker call inside a factory), and writes the finding to `/var/lib/industry/state/disk/disk.json`. When the prune step is on, at most once an hour, it runs each factory's own cleaner, `tehasbot clean`, as the factory's user when its `tehas api` lists `clean`: the factory prunes its build cache and keeps its two newest sandbox images by its own rules. While its hold step is on, the disk cannot be read, or the finding is more than five minutes old (the guard may have stopped), the loop reads the finding and gives every factory a limit of 0: running cycles go on and no new one starts, until the guard reads the disk back under the hold's undo line and reports again. On a low disk the factory's own stop acts: tehas ends the cycle whose scratch is the largest at the cap `disk` (`TEHAS_CYCLE_STOP_FREE`, `TEHAS_SCRATCH_MAX`) and starts none under `TEHAS_CYCLE_MIN_FREE`. Each turn the guard reads what ended since the last one (`tehas history --json --after <cursor>`), and a factory that stopped a cycle at the cap `disk` runs its cleaner on that turn, whatever the prune step says; a run that fails is tried again an hour later. The guard freezes nothing (#828). A cycle an earlier guard froze is thawed with `tehas thaw` on the first turn, and `industry status` and the workshop's Disk panel show it until then |
| `industry-millwright.timer` | One run of millwright, every hour, when the settings have `[millwright]` |
| `industry-archive@<project>.timer` | `industry factory archive <project>`, once a day at a random time in the first four hours after midnight. A template: every host has it and `init` enables no instance. See "Archiving a factory's history" |

`sudo industry init --units-only` writes the units from this program and
the current settings, and has systemd read them when one changed. Each pull
runs it, so a factory added to or removed from `[millwright] factories`
changes millwright's credential lines within five minutes. Settings that
do not load write nothing and fail the pull's run. `industry doctor`
reports a millwright unit whose lines differ from the settings, and a last
millwright run that failed while its timer is still active. `init` and
`upgrade` say a failed last run but do not fail on it: that run came before
them, and systemd keeps its result until the timer starts the next one.

`journalctl -u industry-loop` and the like show what each did.
`industry status --state /var/lib/industry/state/loop` shows what the loop
decided on its last turn.

### Docker on the host

Docker's FORWARD chain drops traffic it does not know, and that includes the
factories' bridge, `incusbr0`. Without an exception the factories cannot
reach GitHub or the gateway. When Docker is installed, `init` writes
`industry-forward.service` and enables it with `--now`. It is a oneshot unit
that runs after `docker.service` and is wanted by it, so it puts the rules
back after every reboot and every Docker restart. Each rule is inserted into
`DOCKER-USER` only when `iptables -C` does not find it:

| Rule | Why |
| --- | --- |
| `-o incusbr0 -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT` | Replies reach the factories |
| `-i incusbr0 -j ACCEPT` | The factories reach out |
| `-i incusbr0 -o br-+ -j RETURN`, `-i incusbr0 -o docker0 -j RETURN` | Traffic into Docker's own bridges stays under Docker's rules, so a factory cannot reach unpublished ports of the host's containers |

The unit does not restart Docker or edit `daemon.json`. `init --units-only`
does not write it; a full `init` does, and puts it back if it is missing.
`systemctl status industry-forward` and `iptables -S DOCKER-USER` show it.

## Paths

| Path | What |
| --- | --- |
| `/usr/local/bin/industry`, `industry-gateway`, `industry-workshop`, `industry-mcp`, `industry-millwright`, `industry-concierge`, `industry-wizard`, `industry-patrol` | The programs, from the release; `.prev` beside each after an upgrade. `industry-patrol` is the night guard's, pushed into the workshop's container |
| `/usr/local/share/industry/skills` | The skills `industry workshop create` puts in the workshop's container, from the release and from the `[[skills]]` repositories; `skills.prev` beside it after an upgrade |
| `/usr/local/share/industry/skills/REPOS` | Which `[[skills]]` repository put which skills there, at which commit; written by `industry upgrade` |
| `/var/lib/industry` | The `industry` user's home, with the settings deploy key in `.ssh/` |
| `/var/lib/industry/settings` | The settings checkout |
| `/var/lib/industry/obeya/<tag>` | Obeya's release of that tag, as downloaded and checked by `industry obeya create`, and its program unpacked in `bin/`; root's, mode 700 |
| `/var/lib/industry-gate` | The home of `industry-gate`, the workshop's gate user, with only the gate's key in `.ssh/`; root's |
| `/etc/sudoers.d/industry-gate` | Lets `industry-gate` run the gate as `industry`, and nothing else |
| `/var/lib/industry/state/{loop,millwright,gateway}` | The loop's lock and snapshot, millwright's lock, the gateway's records, `live.json` (requests in flight and the tokens of the last 300 seconds, rewritten every second) and `usage.db`, the long-term token totals built from the records |
| `/var/lib/industry/state/fleet` | `industry-fleet`'s rollout lock, `fleet.lock`, held by the one rollout unit running, the plan file a person is asked about, and `plan.void`, the plan an unlock voided. `industry fleet unlock|status` reads and writes here, as industry, and nowhere else |
| The `[archive] dir` of `industry.toml` | Where `industry factory archive` copies a factory's history: `history/<project>/cycles`, with `history/<project>/cursor` and `history/<project>/archive.lock` beside it. Nothing prunes it: it grows with the factories |
| `/etc/credstore.encrypted/` | The secrets, encrypted with `systemd-creds` |
| `/etc/industry/init.toml` | The answers `init` was given; no secret is in it |

## Secrets

Each layer is one encrypted credential: `industry.env` for every factory,
`<project>.env` over it for one factory, `millwright.env` for millwright. A
unit gets the layers it needs from systemd, decrypted for it alone, and
nothing else on the host reads them in plain text.

```
sudo industry secrets set INDUSTRY_GITHUB_CLIENT_SECRET < secret-file
sudo industry secrets set ANOTHER_NAME --factory acme-web < value-file
sudo industry secrets unset GH_CYCLE_TOKEN INDUSTRY_GITHUB_APP_INSTALLATION
sudo industry secrets list
```

`secrets set` reads the value on standard input and restarts the units that
load that layer, so a changed gateway key does not leave factories with 401s.
For `industry.env` those are the gateway and the loop: systemd gives a unit
its credentials once, when it starts, and the loop reads the App's key there
to count pull requests awaiting review. `init` restarts the loop too when it
writes that layer. A unit that systemd refuses to start because it started
too often in a short time (its start limit) is cleared with `systemctl
reset-failed` and tried once more.

`secrets unset NAME...` removes one or more names from a layer, writes the
layer once and restarts the same units once. Each name is checked as `set`
checks it, and a name the layer does not set is an error that names the
layer. Every name is checked first: when one fails, nothing is written and
the command exits 1. Add `--factory PROJECT` for names in that factory's
layer. It is meant for the names industry no longer uses (see "Names that are
no longer used"), whose warnings name the command; with two or more of them,
the last warning names them all in one call. Give them in one call rather
than one call each: each call restarts the units, and several restarts in a
row can hit systemd's start limit.
It changes the layer only: a copy that `workshop create` put in the
workshop's container stays there.

### Where a key may go

Industry sends a key or a token over `https://` to any host, and over plain
`http://` only to a local address: a loopback address or `localhost`, a
private address (the RFC 1918 ranges, where the bridge is, the shared range
of RFC 6598 a tailnet uses, and IPv6 unique local addresses), an address of
a documentation range, which no network routes, or a name under the landing
site's suffix when `[workshop] url` is `http://industry.<suffix>`. The
host's Caddy serves those names in plain http on the bridge, and the
factories' MCP servers are read there. A link-local address and a name under
a public domain are not local.

`industry settings check` holds each URL a key goes to to this rule, and a
settings change that breaks it is refused with 78 and a line that names the
fix: `[gateway] url`, each model server that has a `token_env`, `[warehouse]
url`, each `[concierge.factory.*] mcp_url` (or the one made from
`TEHAS_DOMAIN`), and the MCP URL of each factory the workshop or the
engineer reads (`MW_MCP_URL`, or `http://<TEHAS_DOMAIN>/mcp`). A factory
whose `TEHAS_DOMAIN` is a public name sets `MW_MCP_URL` to its local name.
Every program that holds a key checks again where it connects: plain http
goes out only to a local address, after the name is looked up, so a local
name the DNS points elsewhere sends nothing. A model server with no
`token_env` is sent no key, and the gateway takes it in plain http to any
host.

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
Before it starts the enabled timers and paths, it enables
`tehas-clean.timer`, which tehas installs and leaves off. The cleaner runs
every hour and makes the state store's daily backup in `state/backup/`.

Before the push, `create` copies the factory's current instance directory,
tokens and app key aside, as the factory's user, into
`~/.config/tehas/industry-kept` on the machine. tehas reads the instance on
every command, so a file it refuses would stop the factory's dispatcher and
Protolab. When anything from the push through `tehas setup` fails, `create`
removes what it pushed, puts the copies back and says so; its error quotes
the line tehas printed, such as `TEHAS_REPO is not valid`. On a
first create there is nothing to put back: the files pushed are removed, so
nothing half-made is left. Once setup has taken the files the copies are
removed. A failure after that, such as `install.sh --check`, leaves the new
files, since tehas has accepted them. A copy left by a `create` that was
killed stops the next one before it touches anything: put the files back
from it, or remove it, then run `create` again.

`industry factory upgrade` is
`tehas update --to <tag>` on the machine, then the same install again. A tag
older than v0.10.0 has no installer and is refused before any machine is
touched. From a release, the upgrade pushes the instance files and the
factory's tokens, as `create` makes them, before `tehas update`, which
reads both: tokens left by an older industry can hold a name the new tag
refuses, such as `GH_CYCLE_TOKEN` for v0.27.0. Tokens it cannot make stop
the upgrade before the drain.

With `[archive]` in `industry.toml`, the upgrade runs the archive job (see
"Archiving a factory's history") after the drain and before `tehas update`,
also with `--no-drain`. A run that fails, at the export, the copy or the
fetch of the analytics, stops the upgrade there: the factory stays drained
and is not moved, so a release that starts an empty analytics file cannot
lose what was not copied. A warehouse that does not take the copy does not
stop it: the copy waits in the archive. The upgrade holds the project's
`archive.lock` from before the drain to its end, and an archive that holds it
already stops the upgrade before the drain. A missing archive directory, or
`[warehouse]` with no key, stops it before anything is written. Without
`[archive]` the upgrade says that nothing is archived and goes on.

Without `--tag`, an upgrade from a release first asks GitHub for the newest
release of `release_repo`, with no token, so that repository must be public.
When it is newer than the tag in `factory.toml`, the upgrade writes it into
the file as `--tag` would, and you commit that change. A tag in the file
that is the same or newer, such as a release candidate, is kept. When GitHub
cannot be asked, the upgrade stops before it touches the machine: pass
`--tag`. A factory from a checkout still follows its file.

A release candidate of tehas, `vX.Y.Z-rc.N`, is a tag like any other here:
name it in `factory.toml` or with `--tag`. tehas publishes a candidate as a
prerelease, which a plain `tehas update` passes over, so only a factory whose
file names one runs it. Moving on to the next candidate or to the release is
another `upgrade --tag`.

The upgrade drains first and undrains after. `--no-drain` skips both: no
`tehas drain`, `undrain` or `limit clear` is sent, and a limit the factory
holds, a person's or a drain, is left alone. It runs only the archive job
(with `[archive]`) and `tehas update --to <tag>`, and checks the tag the
factory then reports. It does not run the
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
4. enables the units the source had enabled, and `tehas-clean.timer` when
   the source did not have it. `tehas-mcp.service` is left out, since
   `[workshop]` decides it and holds its key.

The timers and paths stay stopped. `sudo industry factory create <project>`
again starts every enabled timer and path, the energy and top services, and
the edge router where `tehas-protolab.timer` or `tehas-preview.timer` is
enabled. The limit travels in `state/`: a source drained before it stopped
brings its drain, so the factory arrives held until `industry factory undrain
<project>`, and a drain set on the machine is lost at the swap. Both are safe.
`industry status --state /var/lib/industry/state/loop` then shows it among the
loop's factories.

The product's clone comes as the source left it. On a factory that runs tehas
v0.25.0 or later from a release, `create` fast-forwards it through `tehas
setup`, which runs the gates after. A clone `tehas setup` cannot fast-forward
(local changes, its own commits, a detached HEAD, a fetch that fails) is left
as it is, and `tehas setup` prints a line that names it and goes on to the
gates.

On an older release, or a factory built from a tehas checkout, the step is
still by hand. When `create` stops at the gates on a clone that is behind, run
this as the factory's user and `create` again:

```
git -C ~/tehas/repos/<name> fetch origin
git -C ~/tehas/repos/<name> merge --ff-only origin/main
```

`--rehearse` passes `--rehearse` to both `pack` and `unpack`, which refuses a
rehearsal archive without it. It reports the machine's store and does none of
the steps after it. A rehearsal leaves the machine with an inconsistent copy.
Do not start it on that copy: run `industry factory destroy <project>
--delete-disk` and `create` again.

### Archiving a factory's history

`sudo industry factory archive <project> --repo <settings>` copies a
factory's cycle history into the archive and keeps its cursor, so each cycle
is copied once. `<settings>` is `/var/lib/industry/settings`, with the
answers' `settings_dir` after it when the settings are in a directory of
their checkout. It needs `[archive]` in `industry.toml`:

```toml
[archive]
dir = "/var/lib/industry/archive"
```

Make the directory first and give it to `industry` (`install -d -o industry
-g industry /var/lib/industry/archive`). Without the section, or with a
`dir` that is not a directory, the command exits 78 before it touches the
machine. The command makes `<dir>/history/<project>/` itself, at mode 750,
with the cursor at 600.

The workshop's achievements panel reads each factory's history through the
gate's `factory history <project>`, which needs `[archive]` as well. Without
the section the workshop does not ask for it: it says once as it starts that
achievements history is off, and the panel says history is not set up in
place of hours, throughput and success.

What it does, in order:

1. takes `archive.lock` in the project's history directory, so only one run
   of a project copies its history at a time; a run that finds it held exits
   75 and is worth running again later;
2. reads the cursor from `<dir>/history/<project>/cursor`, or tehas's own
   start when there is no file (the value is `FIRST_CURSOR` in
   `crates/industry/src/archive.rs`, and the command refuses a line that is
   not a cursor); then asks the machine for its ids, so a factory that is not
   up is said before anything is written here;
3. makes a directory under `/tmp` on the machine with `mktemp -d`, as the
   factory's user, and runs `tehas export --json --after <cursor> <tmp>`
   there as that user. `tehas export` writes nothing under the factory's
   home, so the machine keeps nothing of the factory once the copy is down;
4. pulls `<tmp>/cycles/` down with `incus file pull --recursive` into
   `<dir>/history/<project>/cycles/`, and removes `<tmp>` from the machine;
5. writes the export's `next` as the new cursor, only after the copy is in
   place, and by a temporary file of the run's own renamed over the name;
6. when the factory's `tehas api --json` names `analytics`, runs `tehas
   analytics export <tmp>/analytics.db --json` before `<tmp>` is removed and
   pulls the file to `<dir>/analytics/pending/<project>-<time>.db`, `<time>`
   being ten digits of Unix seconds. Exit 69 from tehas is analytics off and
   is said, not a failure; any other failure of the fetch fails the run,
   after the cursor has moved;
7. posts every waiting copy of the project, oldest first, to `[warehouse]
   url`'s `/v1/analytics/<project>` with `INDUSTRY_WAREHOUSE_ARCHIVE_KEY`
   from the secrets' `industry.env`, and deletes each one the warehouse
   answers 200. A warehouse that does not answer or answers 5xx leaves the
   rest waiting for the next run; a 4xx (422: an unknown schema version)
   leaves that copy and keeps the reason for `industry status`. Neither fails
   the run. Without `[warehouse]` the copies wait and the run says so.

The loop shows under a factory on `industry status` a last copy older than
seven days, copies that waited longer than seven days, copies no
`[warehouse]` takes, and the warehouse's last refusal while its copy waits.
With `[warehouse]`, the run reads the key from `industry.env` in `--secrets
DIR` or in the unit's credentials (`CREDENTIALS_DIRECTORY`), and exits 78
before it touches the machine when there is none.

So a run that fails at the export or the copy leaves the cursor where it was
and those cycles are copied again next time; it never skips a cycle. What a
pull that died partway leaves under `cycles` is not claimed to be whole: the
next run copies those cycles again over it. An export that found nothing new
prints no `next` and leaves the cursor as it was. A directory `rm` cannot
take off the machine is said and not fatal: the copy has arrived and the
cursor has moved.

The export is not given the 20 seconds a factory API command has: it runs
with no time bound, as `tehas update` does during an upgrade, because a
factory's history takes longer than a command. The copy down is bounded: a
pull that has not finished in 4 hours is ended, its cursor left where it was.

One run of a factory is one export of everything the cursor has not seen, so
the first run of a factory with a long history is the whole history: one
export, one pull, and that is what the archive then holds. The archive has no
retention of its own: nothing prunes or compresses what has accumulated, so
`<dir>` grows with the factories and is worth watching, since the same
filesystem holds the gateway's `usage.db` and the loop's snapshot. An export
says how many cycles it wrote and the run says the cursor it moved to.

`industry factory upgrade` runs it too, before it moves the factory.

#### On a timer

`industry-archive@.timer` runs it once a day for one project, the instance
name, at a random time in the first four hours after midnight, so the
factories of a host do not export at once. A day the host was down runs
once when it is back. `init` writes the template on every host and enables
no instance: enable one per factory whose history you keep, once `[archive]`
is in `industry.toml` and its directory exists.

```
sudo systemctl enable --now industry-archive@acme-web.timer
```

The service runs as `industry` with the `incus-admin` group, with the same
settings path as the other units and the secrets of `industry.env` as its
credentials, for `[warehouse]`'s key. Type the project's name as it is: the
unit passes the instance name (`%i`) to the command as written.

Read its last run and when the next one is due:

```
systemctl list-timers 'industry-archive@*'
systemctl status industry-archive@acme-web.service
journalctl -u industry-archive@acme-web.service -n 50
```

The journal holds the job's lines: how many cycles the export wrote, the
cursor it moved to, and each analytics copy posted or left waiting. A run
that found `archive.lock` held (a run by hand or an upgrade of that factory)
exits 75 and counts as a success: the other run does the same work. A
missing `[archive]` (78) or a failed export or copy (1) leaves the service
failed until the next run. `industry status` shows a last copy older than
seven days, as above, so a timer that stopped running is seen there too.

Stop it for a factory with `sudo systemctl disable --now
industry-archive@acme-web.timer`. A factory removed from the settings
keeps its timer until then, and each run of it fails with 78.

By hand, at any time; a run holds the same lock as the timer's:

```
sudo -u industry industry factory archive acme-web --repo /var/lib/industry/settings
```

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

The release is downloaded with a token of the industry's app, and `tehas
update --to` inside the factory downloads as the app. So the app's installation
must reach the release repository while it is private, besides the product.

### The industry's GitHub App

The industry has one GitHub App. Every factory, the millwright, the workshop
(including its sign-in), the engineer, `industry upgrade`, the settings clone
and the skills fetch act as it, so GitHub shows one `<slug>[bot]`. No user
token is used. A factory may act as an app of its own instead (see "A
factory's own app" below); everything else stays on industry's. The settings
name it:

```toml
[github]
app_id = 5452597
```

The secrets are the app's private key and, for the workshop's sign-in, its
client ID and secret:

| Secret | Value |
| --- | --- |
| `INDUSTRY_GITHUB_APP_KEY` | the base64 of the `.pem` file GitHub gave |
| `INDUSTRY_GITHUB_CLIENT_ID` | the app's client ID |
| `INDUSTRY_GITHUB_CLIENT_SECRET` | a client secret made on the app's page |

Nothing else is configured. Industry looks up the login (`GET /app`), the
installation of each repository (`GET /repos/{owner}/{repo}/installation`) and
the bot's user id for the git identity. Hosts that run LLM agents (the chat
millwright, the engineer, the batch millwright) give them a token scoped to the
factory's repositories with issues and pull requests write and contents read;
a write to the settings repository uses a token scoped to that repository. The
workshop's settings clone is pulled with a token of its own that only reads
the settings repository, kept apart from the chat millwright's. Unscoped tokens
are used only by `factory create`, `industry upgrade` and the skills fetch.

`industry init` runs the wizard, or run it by hand:

```
sudo industry github setup                       # make a new app
sudo industry github setup --owner acme --name acme-industry
sudo industry github setup --existing --app-id 5452597 --app-key-file ~/app.pem
sudo industry github check
```

A new app is made with GitHub's manifest flow: the wizard prints one link, you
open it in a browser, click Create, and paste the code GitHub shows. The
wizard stores the key, the client ID and the client secret, prints the install
link, waits for the installation and checks that it reaches every repository
the settings name. Until `[github] app_id` is merged, it also stores the ID as
`INDUSTRY_GITHUB_APP_ID`; add the setting by pull request. Run again on a
configured host, it checks reach and offers repairs; it never makes a second
app.

With `--existing` it takes the app's ID and key file. GitHub gives the client
ID and secret only on the app's page, so when the settings have `[workshop]`
the wizard asks for each of the two that the secrets hold under neither its
`INDUSTRY_GITHUB_*` name nor its old `INDUSTRY_WORKSHOP_*` name. When it cannot
ask, it prints the `industry secrets set` line to run. Without `[workshop]` it
asks for neither.

`industry github check` mints one token and reports the login, the permissions
and the reach of each repository as `ok` or what is missing. It never prints
the token. Repositories under a second owner need the app installed there too;
the check lists them with the install link.

The app's repository permissions:

| Permission | Access |
| --- | --- |
| Contents | Read and write |
| Issues | Read and write |
| Pull requests | Read and write |
| Metadata | Read-only |
| Actions | Read-only |
| Checks | Read-only |
| Commit statuses | Read-only |

Workflows, Administration, organisation permissions and events are off, and so
is "Request user authorization (OAuth) during installation". Sign-in uses the
client ID and secret, with the callback URLs given under the workshop below.

A factory needs tehas v0.27.0 or later, whose `tehas setup` takes the app's ID
and key and finds the rest itself. `factory create` hands them over, and
`create` and `upgrade` stop with 78 on an older tag. The batch millwright skips
a factory on an older tag with one line naming it and its tag: there its
cycles hold a token of the same app, so the app's comments are not
millwright's to trust. `install` and `deploy/install` download as the app with
`--app-id` and `--app-key-file`; `--token-file` serves only the first download
of a host with no app yet.

#### What the app spends

The factories, the workshop and industry's loop share the app's installation
on an owner, and GitHub gives that installation one budget an hour for each of
REST, GraphQL and search (5,000 points each for most installations). Each
program counts what its own requests cost, by owner, budget and the name of the
request. A GraphQL query asks GitHub what it cost; a mutation counts 1, and so
does a REST request. The count lives in memory and starts again when the
program does. No token or request text is logged.

Once a window ends (GitHub's reset passes), or an hour has gone by, the next
request logs one summary line for the window just ended. A window is one
budget as GitHub names it by its reset, so two apps installed on one owner, each
with a budget of its own, keep a window each:

```
tehas-industry-workshop: github budget: acme graphql as the app, window to 14:05 UTC: this process spent 1210 points in 240 calls, 31 hits; GitHub counted 4830 of 5000 with 170 left, 3620 by others; top: issues query 720 points (240 calls, 0 hits), ...
```

The program's user agent comes first: `tehas-industry-workshop` for the workshop,
`industry` for industry's loop. "this process" is
what the program spent; "hits" are reads it served without a cost: from
what it kept a short time (the workshop keeps the open epics from the
sync's last read, the organisation's issue types and the fields pass's
last read), or a REST list GitHub answered 304 to because it had not
changed. "GitHub
counted" is GitHub's own count at the window's last answer, and "by others" is
that count less this program's: the other programs on the same installation
(the factories, industry's loop or the workshop) and whatever ran before this
program started in the window. "top" names the five requests that spent the
most, with their points, calls and hits. A request without a name of its own
is named by its method and the kinds of its path, such as `GET
/repos/:repo/milestones`.

Each kind of token is counted in a window of its own, as GitHub counts it:
"as the app" is the app's installation, and "as a person" is a signed-in
person's own budget, which writes made for them (a press, a move, a filing)
spend. A person's budget is theirs across every program that uses their
account, so its "by others" holds their own use elsewhere too. No line holds a
token or names the person.

The first time in a window that less than 10% of the budget is left, one more
line says so, with the same top requests:

```
tehas-industry-workshop: github budget low: acme graphql as the app: 480 of 5000 left until 14:05 UTC; this process spent 1100 points of the 4520 counted, 3420 by others; top: ...
```

Read the line of each program on the host (the workshop and `industry-loop`)
to see who spends the budget. A budget that runs out holds the requests on it
until the reset, as the lines "GitHub's rate limit for this app is spent" and
"... is renewed" say.

#### A factory's own app

All factories on one app share one installation, and so one rate budget of
GitHub's: a busy factory can spend what the workshop and the other factories
need. A factory may act as an app of its own, with its own budget and a key
that reaches only its own repositories. It is optional: a factory without one
acts as industry's app, and an industry may run on one app alone.

| | Industry's app (`[github]` in `industry.toml`) | A factory's own app (`[github]` in its `factory.toml`) |
| --- | --- | --- |
| Acts for | sign-in (workshop, chat, wizard), the millwright, `industry github check`, every other host task | the factory's cycles, pull requests, labels, comments and CI reads |
| Installed on | every factory's repositories, the settings and the release repositories | the factory's repositories alone |
| Key | `INDUSTRY_GITHUB_APP_KEY` in `industry.env` | `INDUSTRY_FACTORY_APP_KEY` in `<factory>.env` |

Sign-in stays on industry's app: adding a factory app never touches the
client ID, the client secret or the callback URLs. The millwright still acts
as industry's app on the factory's repositories, so `factory create` writes
`TEHAS_MILLWRIGHT_APP=<industry's login>` into the factory's `instance.env`
beside the factory's own `TEHAS_GITHUB_APP_ID`, and the factory takes the
millwright's labels and answers from industry's app. That needs tehas
v0.30.0 or later: `factory create` and `factory upgrade` stop on an older
tag of a factory with its own app. A `TEHAS_MILLWRIGHT_APP` line in the
factory's own copy of `instance.env` is dropped; industry writes it.

To give a factory its own app, one factory at a time:

```
sudo industry github setup --factory acme-web    # make it: one link, one code
sudo industry github setup --factory acme-web --existing --app-id 77 --app-key-file ~/acme-web.pem
```

The wizard is the one above with the factory's name as the app's default
name and no sign-in callback. It stores the key in the factory's layer
(never `industry.env`: `factory create` refuses `INDUSTRY_FACTORY_APP_KEY`
there), prints the install link with the factory's repositories to pick
under "Only select repositories", waits for the installation, checks the
app on those repositories and prints the lines to add to the factory's
`factory.toml`:

```toml
[github]
app_id = 77
slug = "acme-web"
```

The slug is the app's name in `https://github.com/apps/<slug>`. It is written
down because the workshop's chat, which holds no key of the factory's, tells
the factory's pull requests by it; the batch millwright and the mcp verbs read
it too. `factory create` checks it against the app GitHub knows the key by and
stops when they differ. `industry factory set acme-web --repo DIR --app-id 77
--app-slug acme-web` writes the table, and `--no-app` takes it out. Merge them, then `sudo industry factory create
acme-web`. Industry's app stays installed on the factory's repositories:
the millwright and the sign-in still need it there.

`industry github check` checks industry's app as before, then each factory
with an app of its own on that factory's repositories alone;
`industry github check --factory acme-web` checks one.

#### Names that are no longer used

This release warns once for each of these and ignores it, with the text
`<name> is no longer used: industry acts as the app in [github]`. For a
secret the line goes on with `; remove it with industry secrets unset
<name>`:
`INDUSTRY_GITHUB_APP_ID` and `INDUSTRY_GITHUB_APP_INSTALLATION` (once
`[github] app_id` is set), `TEHAS_GITHUB_APP_INSTALLATION`, `TEHAS_BOT_LOGIN`
and `TEHAS_MILLWRIGHT_LOGIN` in a factory's `instance.env`, `[workshop]
app_id`, `installation` and `login`, `[concierge] app_id`, `installation` and
`login`, `INDUSTRY_CONCIERGE_APP_KEY`, `[millwright] login`, `[front]
client_id`, `INDUSTRY_OAUTH_CLIENT_SECRET`, and `GH_CYCLE_TOKEN`, which
`factory create` no longer puts in a factory's tokens (tehas v0.27.0 refuses
it there). A factory's `instance.env` must not set `TEHAS_CYCLE_LOGIN`: tehas
v0.27.0 refuses it.

Some are warned of and still read. `INDUSTRY_WORKSHOP_APP_KEY`,
`INDUSTRY_WORKSHOP_CLIENT_ID` and `INDUSTRY_WORKSHOP_CLIENT_SECRET` stand in
when the `INDUSTRY_GITHUB_*` name is absent; the new name wins when both are
set. While the new name is absent the warning says to set it first, then
remove the old one with `industry secrets unset`. `[foreman]` is still read as `[workshop]`, and an `INDUSTRY_FOREMAN_*`
secret, a sender's key among them, is still read where its
`INDUSTRY_WORKSHOP_*` name is absent (see "From foreman to the workshop").
Settings with no `[github]` are warned of, and `INDUSTRY_GITHUB_APP_ID` stands
in until the setting is merged.

These are refused: `INDUSTRY_MILLWRIGHT_TOKEN`, and `GH_TOKEN` in
`industry.env` or a factory's layer. A later release turns the warnings into
refusals.

`factory upgrade` from a tehas older than v0.27.0 writes
`TEHAS_GITHUB_APP_INSTALLATION` and `TEHAS_BOT_LOGIN` (looked up) beside
`TEHAS_GITHUB_APP_ID` in the copy of `instance.env` it pushes before `tehas
update`, so the factory's older tehas can run `tehas update` to the new tag.
`factory create`, and the install at the end of an upgrade, write neither for
a factory whose tag is v0.27.0 or later, and the copy they push replaces one
that still has them: tehas v0.27.0 warns of each on every command. A tag that
is no release, such as a branch of a checkout, still gets both. Millwright's
unit also still loads each of its factories' layers, which the previous
release's upgrade check expects; that is dropped in the next release.

#### Moving an existing industry

1. Run `sudo industry upgrade` to this release. It reads the release as the
   app named by the old `INDUSTRY_GITHUB_APP_ID`, and the `workshop create`
   it runs hands the workshop that ID beside the key, so the workshop starts
   and keeps its settings clone pulled before the settings change. Until step
   4, factories keep running on their tehas, and the batch millwright skips
   each factory still on a tehas older than v0.27.0 with one line.
2. Run `sudo industry github setup --existing --app-id <id> --app-key-file
   <pem>` with the app the factories use today. It stores the key. If the
   workshop signs users in, open the app's settings page on GitHub, generate a
   client secret, and give it and the client ID to the wizard when it asks
   (values under the old `INDUSTRY_WORKSHOP_*` names are accepted as they are).
3. In a pull request to the settings, add `[github] app_id = <id>` and remove
   the names listed above from `industry.toml` and from each
   `factories/*/instance.env`.
4. After the merge reaches the host (`sudo systemctl start industry-pull`),
   move each factory to tehas v0.27.0 or later with `sudo industry factory
   upgrade <project>`, which drains it and waits for running cycles to end,
   or recreate it with `sudo industry factory create <project>` once
   `industry status` shows none running. Then run `sudo industry workshop
   create`.
5. `sudo industry github check` reports `ok` for each line. Uninstall and
   delete the separate millwright or workshop apps that the industry no longer
   uses.

Every factory's `instance.env` sets what tehas requires of an instance:
`TEHAS_REPO`, `TEHAS_CONTROL_ISSUE`, `TEHAS_ALLOWED_LABELERS`,
`PI_ENSEMBLE_SUBAGENT_PROVIDER` and `PI_ENSEMBLE_SUBAGENT_MODEL`. The settings
refuse one that does not, unless `[models]` gives the model.

#### A model for each role

pi-rukas runs each role on the subagent model unless the role has its own.
`[models]` in `industry.toml` sets them for every factory on industry's
models, and `[models]` in a factory's `factory.toml` wins key by key:

```toml
# industry.toml
[models]
default = "qwen3.8-flash-next"   # PI_ENSEMBLE_SUBAGENT_MODEL
developer = "coder"              # PI_ENSEMBLE_MODEL_DEVELOPER

# factories/acme-web/factory.toml
[models]
code_review_specialist = "arex-2"
```

The keys are `default`, `developer`, `ops`, `explore`,
`adversarial_developer` and `code_review_specialist`. Each value is a model of
`models.json` that one provider offers; industry writes the model and that
provider into the `instance.env` it pushes. A factory's own `instance.env`
must not set a variable that `[models]` sets. A factory with a `models.json`
of its own takes only the keys of its own `factory.toml`, found in its file.

When the roles' models are on different endpoints, say which models each
server takes:

```toml
[pool.main]
servers = [
  { url = "https://big.example/v1", token_env = "INDUSTRY_MODEL_TOKEN_BIG", models = ["coder"] },
  { url = "https://fleet.example/v1", token_env = "INDUSTRY_MODEL_TOKEN_FLEET" },
]
```

The gateway sends a call only to the servers that take its model, in order,
and answers `GET models` with what each server takes. The settings refuse a
model that a factory, millwright, the workshop, the wizard, the concierge or
the engineer runs on when no server of its pool takes it. A change reaches a
factory with `sudo industry factory create <project>` and the gateway with
`sudo systemctl restart industry-gateway`.

A product whose gates need a tool the sandbox image lacks puts it in
`factories/<project>/sandbox.Dockerfile`, which tehas builds on top of its
image (tehas `host/docs/new-project.md`). `create` and `upgrade` push it into
the instance with the other files, mode 600. It is the only file of its build
that reaches the machine, so a `COPY` of a file beside it finds nothing.

`industry factory add`, `factory set` and `pool set` write into a settings
checkout. Commit the change there and open a pull request on the settings
repository.

## Upgrading industry

`sudo industry upgrade [--version vX.Y.Z]`, when a person runs it. It checks
the release's signature, refuses a downgrade without `--force` and a release
that refuses the current settings, keeps the programs and the workshop's skills
as `.prev`, puts the release's in place, writes the units, restarts them and
checks them, and puts `.prev` back when the check fails. The release's
programs are the ones this program knows and every other `industry-*` program
the release carries (not `industry-fleet`, the laptop's), so a program a
release adds is put in place by the first upgrade to it. A release from before
v0.19.2 has no such rule: an upgrade from it to a release that adds a program
leaves that program out, and `sudo industry upgrade --force --version <the
same tag>` puts it in place. A program or the
skills the host did not have before are taken away again. It never touches a
factory. When the workshop's container is there, under its new name or its
old one, it then runs `workshop create`, which gives the workshop the new
programs and skills; when that fails, run `sudo industry workshop create` by hand.

After a host upgrade `industry status` may refuse for about 30 seconds. It
only reads the loop's snapshot in `/var/lib/industry/state/loop`, and this
version needs a field the snapshot on disk does not have: `tag`, what
`factory.toml` held when the loop last read the settings. The loop writes a
new snapshot on its next turn and the command works again; nothing is to fix.
`industry-workshop` is unaffected: it reads the status as untyped JSON, keeps its
last read while a poll fails, and shows nothing for a field it cannot find.

### Skills from other repositories

One `[[skills]]` table per repository in `industry.toml` (see
`example/industry.toml`) installs that repository's skills beside the
release's, for the workshop's millwright. `ref` is a tag or a full
40-character commit, never a branch. `sudo industry upgrade` fetches each
repository at its ref as the industry's app, with a token of its installation
on the repository's owner in `gh`'s environment, and checks them before
anything on the host changes: a skill named as one of the release's or another
repository's, a repository the token cannot read, or a path with no skill
stops it and names the repository. The skills go into the same directory as
the release's, with `REPOS` beside them, and are kept and put back with them.
A change of `[[skills]]` takes effect on the next upgrade, which goes ahead to
the release in place, without `--force`, when only the skills repositories
changed. `industry bootstrap` installs the release's skills alone, as the host
has no settings yet: `init` says when the repositories still wait for an
upgrade. `industry status` lists each repository with the commit in place. In
the workshop's container these skills are root's and read only.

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
and goes on saying so after the new file has grown back. Every factory and pool
with a token budget is held until then. You decide: `usage.db`
can hold days the records file no longer does. To rebuild from the file there
is, delete `usage.db`, `usage.db-wal` and `usage.db-shm` in
`/var/lib/industry/state/gateway`. The same goes for a `usage.db` that does not
open. The gate never deletes it.

**The loop says the gateway cannot write its records, or that `live.json` is
old, and every factory and pool with a token budget is held.** The gateway
answered requests that no record holds, so the budgets cannot know what was
spent. Its journal says why (`records: cannot write ...`) when it begins and
every 10 minutes while it lasts, with the records it holds and has lost so
far. Most often the disk of `/var/lib/industry/state/gateway` is full. Free
space there; the gateway tries the records it holds again every 5 seconds,
and the hold lifts on the loop's next turn after they are written. A
gateway that is stopped holds the budgets the same way until it starts.

**The gateway's records files.** Past 64 MiB the gateway renames
`records.jsonl` to `records-<UTC stamp>.jsonl` beside it and starts a new one.
A file that cannot be renamed keeps taking records up to 128 MiB, and past
that the gateway holds them, up to 1024, says so, and loses the rest,
counted, rather than fill the disk.
Nothing deletes the rotated files. While Token use does not say it is catching
up, the gate has read them all, and you can compress or delete old ones.
Keep what you may want back: deleting `usage.db` rebuilds it, and the budgets,
only from the files still there. Do not rename or truncate `records.jsonl`
yourself: the gate takes that as a replaced file, and the budgets hold.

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

1. Millwright has no account of its own: it acts as the industry's app (see
   "The industry's GitHub App"), which needs write access to the product
   repository so its labels and comments go through.
2. In a pull request: `[millwright]` in `industry.toml`. Millwright acts as the
   industry's app, so no login is set. A `change`
   reaches a cycle only where the instance sets `TEHAS_WORK_IMAGES=1` or
   `TEHAS_WORK_FILES=1`; without them millwright can retry, ask or leave to a
   person, not change.
3. After the merge: `sudo industry init` generates millwright's gateway key, writes and enables
   its timer and restarts the gateway. Then `sudo industry factory create
   <project>` puts the new `instance.env` on the factory.

`journalctl -u industry-millwright` shows each run: one line per factory, how
many issues waited, what the model was given and decided, and why the others
were skipped. The first run reads every issue and comment of the repository
into the tickets index; later runs read only what changed.

## Workshop

A millwright per factory, always on, as a chat beside its queue, and the
landing page (spec `docs/specs/2026-10-29-millwright-chat.md`; the name is
`docs/plans/2026-11-07-workshop-rename.md`). The workshop is where the
millwrights work: it keeps a session on each factory and serves the chat and
the landing page. It runs in one Incus system
container, `workshop`, beside the factories. Off until `industry.toml` has
`[workshop]` (see `crates/settings`). The chat itself stays at `chat.<suffix>`.

1. The workshop acts as the industry's app (see "The industry's GitHub App"),
   installed on each factory's repository and on the settings repository. The
   container clones the settings with a token scoped to that repository.
2. In a pull request to the settings: `[workshop]`, and for each of its
   factories `millwright.env` and `millwright.md`. Not `TEHAS_MCP` or `TEHAS_MCP_KEYS`: industry sets them, and the check
   refuses them there. Optional, on tehas v0.18.0 or later:
   `TEHAS_MILLWRIGHT_FEED=1` lets millwright give the first `tehas:ready` to
   an issue a person wrote. The workshop reads it from its clone of the settings
   when `industry-workshop` starts and tells the session as `MW_FEED`. So a
   change takes a restart once the container's clone has pulled it, up to
   five minutes after the merge: `incus exec workshop -- systemctl restart
   industry-workshop`, after the `factory create` that puts it on the factory.
   The workshop reads every factory's settings this way, only when it
   starts, so `MW_MCP_URL` in `millwright.env` takes the same restart once the
   clone has pulled it. Or run `sudo industry workshop create` after the host's
   checkout has pulled the merge: it pulls the container's clone and restarts
   the workshop when the settings it starts with changed. The tag on the landing page needs no restart: it comes
   from `industry status --json`.
3. After the merge, `sudo industry init` runs the wizard if the app's key is
   not stored, and generates each factory's MCP key (`INDUSTRY_MCP_KEY_ACME_WEB`)
   and millwright's gateway key, which the workshop shares. Or set the app's
   key yourself:

   ```
   base64 -w0 app.pem | sudo industry secrets set INDUSTRY_GITHUB_APP_KEY
   ```

   Nothing of the workshop is served without a GitHub sign-in. In the App's
   settings on GitHub, add two callback URLs: `<url>/auth/callback` and the
   same on the chat's name (`http://industry.tehas` gives
   `http://industry.tehas/auth/callback` and
   `http://chat.tehas/auth/callback`). `<url>` is `[workshop] url`, which is now
   required. Each site signs in for itself with a cookie of its own; once a
   person has allowed the App, the second site passes through GitHub without
   a question. The wizard stores the app's client ID and secret, or set them
   yourself:

   ```
   sudo industry secrets set INDUSTRY_GITHUB_CLIENT_ID
   sudo industry secrets set INDUSTRY_GITHUB_CLIENT_SECRET
   ```

   Any GitHub account may sign in. What a person can change is still the
   factory's rule (its allowed labellers), applied to their own account. A
   restart of the workshop signs everyone out.
4. The workshop's programs and skills come with the release: `install`,
   `bootstrap` and `upgrade` put `industry-workshop`, `industry-mcp` and
   `industry-millwright` in `/usr/local/bin` and the skills in
   `/usr/local/share/industry/skills`. On a host installed from an older
   release, `sudo industry upgrade` runs that release's program, which puts
   only the programs it knew in place: `industry` and `industry-gateway`
   before the workshop, and not `industry-millwright` before the release that
   ships it. Run it a
   second time, now with the new program, to bring the rest: `sudo
   industry upgrade --force --version <the same tag>`. Or run
   `deploy/install` again. `workshop create` stops with 1, before it touches
   anything, while one of them is missing.
5. `sudo industry init` again on a host set up before the workshop: it makes
   the user `industry-gate`, which the gate's key logs in as. sshd runs a
   forced command through the user's login shell, and `industry` is in
   `incus-admin`, which is root on the host, so `industry` keeps `nologin`
   and the gate gets a user of its own with `/bin/sh`: no password, no
   group but its own, a home that is root's. `workshop create` lets it run the
   gate as `industry` through sudo, and nothing else. Public key login to
   it needs sshd's `UsePAM yes`, Ubuntu's default. `workshop create` stops with
   78 while that user is missing, has no shell or is in another group.
6. `sudo industry factory create <project>` for each factory, so it runs
   its MCP server: create writes `TEHAS_MCP=1` and
   the factory's key into its `~/.config/tehas/env` and switches
   `tehas-mcp.service` on as the factory's user. Then `sudo industry workshop
   create`.

`workshop create` stops with 78, before it touches anything, when `[workshop]` or a
secret it needs is missing. It is safe to run again, and it is how the
container gets a new industry release or a changed secret:

- the container, isolated from the factories, 2 CPUs and 4 GiB, no nesting;
- its user `millwright` and the state in `/var/lib/industry-workshop`, kept
  across runs: the chat's database, with which skills commit each shift ran and
  which skill files it read, transcripts, shift records, gh's token
  and the clone;
- the tools the skills need (git, gh, jq, sqlite3, ssh) from the image's
  packages; node from nodejs.org and bun from its GitHub releases, each
  checked by its sha256, and pi and pi-rukas, all at the versions
  `crates/industry/src/workshop.rs` pins, without pi-rukas's sandbox image.
  pi-rukas installs with bun, as on the factories. `workshop create` stops
  before pi-rukas's installer when the pinned pi-rukas asks for a newer
  bun;
- `industry-workshop`, `industry-mcp` and `industry-millwright` from
  `/usr/local/bin`, each pushed beside the one in the container and
  renamed over it, and the skills from `/usr/local/share/industry/skills`
  (or `--skills DIR`), all but release, which stays in the owner's own
  sessions; improve's review runs on the workshop's schedule;
- the secrets as files of mode 600 in `/var/lib/industry-workshop/secrets`,
  each given on standard input, never on a command line, all but the gateway
  key, which goes to `/var/lib/industry-workshop-relay`, readable only by the
  relay's user `workshop-relay`. A key an earlier release left in the workshop's
  secrets is deleted;
- a read-only clone of the settings, pulled every five minutes by
  `industry-workshop-pull.timer` in the container;
- pi's `models.json`, pointed at the relay for the gateway's `[workshop] pool`.
  pi holds no key: `industry-workshop-relay.service` adds it (spec
  `2026-10-29-millwright-chat.md`, "Models");
- for each factory the skill's local settings,
  `~/.config/millwright/<project>.env`: the factory's folder in the clone,
  `MW_REACH=mcp`, `MW_GRANT=millwright` and its own MCP key file,
  `MW_MCP_KEY_FILE`, so the sweep and a session started for another factory
  read it with its own key;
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
- `industry-workshop-relay.service` and `industry-workshop.service` in the
  container, restarted when any of the above changed, or any setting the
  workshop reads when it starts: `industry.toml`, and each factory's
  `factory.toml`, `instance.env` and `millwright.env`. The container's clone
  is pulled first, so the workshop starts with them. A run that changed
  nothing restarts nothing.

On an install that ran an older release, an agent may have printed the
gateway key, and it then stays in the old transcripts in
`/var/lib/industry-workshop/transcripts`. Rotate it after the upgrade.

`incus exec workshop -- journalctl -u industry-workshop` shows the workshop, and
`journalctl _COMM=sshd` on the host the gate's logins.

**Who drained a factory.** Each request through the gate leaves one line in
the host's journal, with its UTC time, the request, the factory and the
outcome: `journalctl -t industry-millwright-gate`. A drain, undrain or
upgrade run on the host with `industry factory` leaves the same kind of line
under `journalctl -t industry-factory`, and sudo's own lines name who ran
it. A drain, undrain or upgrade writes a `started` line before it waits for a
running cycle, so a request cut off while it waits is still there. Neither industry's loop nor tehas drains a factory on its own, so these
two tags hold every drain: a drain with no line in either came from
`tehas drain` run on the factory itself.

**A factory held on purpose.** `industry factory drain <project> --reason
"..."` and `industry factory stop <project> --reason "..."` keep a hold
note on the factory: since when, who asked, and why. `industry status` shows
it under the factory, and the millwright's sweep prints the factory as
`held` with the note and leaves it alone, instead of probing it and asking
for a restart. `industry factory undrain <project>` clears it.

The chat's site and the landing page are for the tailnet: Caddy refuses the
bridge there, as the names say near the top, and only a tailnet client is
answered. The sites of the factories answer as they always did, since
the workshop reads each factory's MCP server over the bridge.

### Senders

A sender is a program that may message a factory's session with a key of its
own (spec `docs/specs/2026-11-01-chat-messages.md`). It posts to
`POST /api/<factory>/messages` on the chat's site with
`Authorization: Bearer <key>` and `{"text": "..."}`, and gets 202 and the
message's id. The route needs no GitHub sign-in: the key is its check. No key
or a wrong one is 401, a factory the sender is not listed for is 403, a text
over 8 KiB is 413, and more than 10 messages an hour to one factory is 429.
The session gets the message framed as a program's, never the
administrator's, and the chat shows it with the sender's name. Whoever holds
control of the chat keeps it.

Keep the key off the command line, in a header file curl reads:

```
(umask 077; printf 'Authorization: Bearer %s\n' "$(cat sender-key)" > sender-header)
curl -sS -H @sender-header -H 'content-type: application/json' \
  -d '{"text": "hold #12 until the release"}' \
  https://chat.<domain>/api/tehas/messages
```

The answer to it is read with the same key, by the id:

```
curl -sS -H @sender-header https://chat.<domain>/api/tehas/messages/412
```

It is `{"state": "waiting"}` until the turn that took the message ends, then
`{"state": "answered", "answer": "..."}` with the millwright's reply. A sender
reads only its own messages: another's id is 404.

To add one:

1. Make its key and set it in industry's secrets, by the sender's name in
   capitals with `-` as `_`:

   ```
   openssl rand -hex 32 > sender-key
   sudo industry secrets set INDUSTRY_WORKSHOP_SENDER_WORK_SESSION < sender-key
   ```

   Give the program the same file, never on a command line. No `INDUSTRY_*`
   secret reaches a factory.
2. A pull request on the settings that names the sender and the factories of
   `[workshop]` it may reach:

   ```toml
   [workshop.senders.work-session]
   factories = ["acme-web"]
   ```

   A name is lowercase letters, digits and single `-` inside, a letter
   first, at most 32. A factory outside `[workshop] factories` is refused.
3. After the merge, once the container's clone has pulled it (up to five
   minutes), `sudo industry workshop create`. It puts the key in
   `/var/lib/industry-workshop/secrets` with mode 600 and restarts the workshop,
   which then knows the sender.

The workshop refuses to start while a sender it lists has no key file, or one
anyone but its owner can read, and `workshop create` stops with 78 while
industry's secrets lack it. Nothing it prints holds a key.

To revoke one, take its section out of the settings in a pull request, and
after the merge remove its file and restart the workshop:

```
incus exec workshop -- rm /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_SENDER_WORK_SESSION
incus exec workshop -- systemctl restart industry-workshop
```

The old value stays in industry's secrets but goes nowhere while no sender of
that name is listed. Set a new key there before listing the name again.

### From foreman to the workshop

Up to industry 0.13.x, the workshop was called foreman: the program
`industry-foreman`, the command `industry foreman create`, the section
`[foreman]`, the container `foreman`, the state in `/var/lib/industry-foreman`
and `/var/lib/industry-foreman-relay`, the relay's user `foreman-relay`, the
units `industry-foreman*.service` and `industry-foreman-pull.timer`, and the
secrets `INDUSTRY_FOREMAN_*` (plan `docs/plans/2026-11-07-workshop-rename.md`).
This release reads both names, so a host upgrades first and its settings
change after.

This release no longer reads the chat names. A host still under them is
refused. Any of these marks one:

- `[chat]` in its settings;
- a container `millwright` and no `foreman` or `workshop`;
- a secret named `INDUSTRY_CHAT_*` in industry's secrets, which v0.13.1's
  `init` moves;
- a line ending in `industry-chat-gate` in industry's
  `~/.ssh/authorized_keys`;
- in the container, `/var/lib/industry-chat`, `/var/lib/industry-chat-relay`,
  `/usr/local/bin/industry-chat` or the user `chat-relay`.

Upgrade such a host to v0.13.1 first and finish its foreman migration, as
"From the chat to foreman" below says, `sudo industry init` included. Then
come back here. Check for these before the first `sudo industry upgrade`:
that run is v0.13.1's program, which only asks this release whether it takes
the settings. It swaps the programs, and this release's `workshop create`
then refuses the host. From there `sudo industry upgrade --force --version
v0.13.1` puts v0.13.1 back. From the second run on, this release refuses
such a host before anything is touched.

A factory may not be called `workshop` or `foreman` while the settings have
the workshop: a factory's machine is the Incus container of its name.

1. `sudo industry upgrade`, then once more with the new program:
   `sudo industry upgrade --force --version <the same tag>`. The first run is
   the old release's program; it puts only the names it knows in place, and
   the release carries the program as `industry-foreman` as well for it. The
   second run puts `industry-workshop` in place and runs `workshop create`,
   which renames the container. In the `foreman` container, started for it
   if it is stopped, it checks that nothing of the chat era is left. Then it
   stops foreman's units, stops the container and renames it `workshop`.
   Caddy's names are written again on this run and every later one. Inside
   the container it takes out the old units first, so nothing runs from
   what moves. Then it moves `/var/lib/industry-foreman` and
   `/var/lib/industry-foreman-relay`, renames the relay's user to
   `workshop-relay`, renames the gate's key to `INDUSTRY_WORKSHOP_GATE_KEY`,
   takes out `/usr/local/bin/industry-foreman` and deletes the container's
   secret files named `INDUSTRY_FOREMAN_*`. Last it writes the new units and
   starts the workshop. Each step is skipped when it is done. The sessions
   stop mid-pass, as on any restart, and pick up from GitHub. No factory is
   touched.
2. `sudo industry init`, which moves `INDUSTRY_FOREMAN_APP_KEY`,
   `INDUSTRY_FOREMAN_CLIENT_ID` and `INDUSTRY_FOREMAN_CLIENT_SECRET` in the
   secrets to their `INDUSTRY_WORKSHOP_*` names. Every other
   `INDUSTRY_FOREMAN_*` secret, a sender's key among them, is still read under
   its old name, with a warning, until it is set under its
   `INDUSTRY_WORKSHOP_*` name with `industry secrets set`. Both names set to
   different values is refused.
3. A pull request on the settings that renames `[foreman]` to `[workshop]`,
   and `[foreman.senders.<name>]` to `[workshop.senders.<name>]`. `industry
   settings check` says so while the old name is there. Both at once is
   refused, whatever they hold.

`workshop create` stops when a host has two of the `millwright`, `foreman`
and `workshop` containers, or a new state directory beside an old one: a
person says which is real.

To go back to the release before, undo by hand what the steps above did,
before `sudo industry upgrade --force --version <that tag>`. The old
program knows only the foreman names, and its `foreman create` would make a
new `foreman` container beside `workshop`, so the upgrade refuses while a
`workshop` container is here.

- The container: `incus stop workshop && incus rename workshop foreman`.
  In it, move `/var/lib/industry-workshop` and
  `/var/lib/industry-workshop-relay` back, rename the user `workshop-relay`
  back to `foreman-relay`, and rename the gate's key files in the secrets
  back to `INDUSTRY_FOREMAN_GATE_KEY` and `INDUSTRY_FOREMAN_GATE_KEY.pub`. The
  other secret files under `INDUSTRY_FOREMAN_*` names are gone; the old
  release's `foreman create` writes them again from the host's secrets.
- After step 2, the host's secrets: set `INDUSTRY_FOREMAN_APP_KEY`,
  `INDUSTRY_FOREMAN_CLIENT_ID` and `INDUSTRY_FOREMAN_CLIENT_SECRET` again
  with `industry secrets set`, from their `INDUSTRY_WORKSHOP_*` values, and
  any other secret you moved to an `INDUSTRY_WORKSHOP_*` name.
- After step 3, the settings: a pull request that renames `[workshop]` back
  to `[foreman]`.

The upgrade then puts the old release's `industry-foreman` in place, and
its `sudo industry foreman create` brings the container up to date. The
next release reads only the workshop names.

### From the chat to foreman

Up to industry 0.7.x, foreman was called the chat: the program `industry-chat`, the
command `industry chat create`, the section `[chat]`, the container
`millwright` and the secret `INDUSTRY_CHAT_APP_KEY`. This release reads both
names, so a host upgrades first and its settings change after:

1. `sudo industry upgrade`, then once more with the new program:
   `sudo industry upgrade --force --version <the same tag>`. The first run is
   the old release's program; it puts only the names it knows in place, and
   the release carries `industry-chat` as well for it. The second run puts
   `industry-foreman` in place and runs `foreman create`, which renames the
   container: it stops the chat, stops the container, renames it `foreman`,
   then moves `/var/lib/industry-chat` and `/var/lib/industry-chat-relay`,
   the relay's user, the gate's key and the units to the new names, writes
   Caddy's names again, and starts foreman. The sessions stop mid-pass, as
   on any restart, and pick up from GitHub. No factory is touched.
2. `sudo industry init`, which moves `INDUSTRY_CHAT_APP_KEY` in the secrets
   to `INDUSTRY_FOREMAN_APP_KEY`. Until then foreman reads the old name.
3. A pull request on the settings that renames `[chat]` to `[foreman]`.
   `industry settings check` says so while the old name is there. Both at
   once is refused.

`foreman create` stops when a host has both a `millwright` and a `foreman`
container, or a new state directory beside an old one: a person says which
is real. To go back to the release before, rename the container back by
hand first (`incus stop foreman && incus rename foreman millwright`) and
move its state back: the old program's `chat create` knows only the old
names, and would make a new container. The next release reads only the new
names.

### A factory's token use

The landing site has a page for each factory of the settings,
`/factory/<project>`, with that factory's requests in flight, tokens per minute
and graphs, and nothing of any other factory (spec
`docs/specs/2026-11-01-factory-token-view.md`). Each factory's row on the landing
page links to it. It shows what goes through the gateway, so a factory with its
own `models.json` that points straight at a server has no rows.

The page is for the tailnet only, and like every page of the workshop it needs a
GitHub sign-in. No page of the site may be framed.

There is no **Tokens** item in a factory's dashboard any more: tehas has no
`panel` command (tehas#1145 was never released), and over http a session
cannot be held inside a frame on another name. A factory's page opens from its
row on the landing page. A factory that was given the item by hand keeps it
until a person runs `tehas panel clear tokens` there.

`[workshop] url`, where a browser reaches the landing site, is required for the
sign-in:

```toml
[workshop]
url = "http://industry.tehas"
```

It is an origin, and its first label must be `industry`. `workshop create`
restarts the workshop when it changes, after pulling the settings into its clone.

### Ticket pages on a host site

A factory's ticket pages and their session are on a host site of their own,
named by `[workshop] host_label`, where neither the dashboard nor a
pull-request preview can reach the session's cookie (spec
`docs/specs/2026-11-08-host-bridge.md`, "The host site"). The label is
required whenever `url` is set:

```toml
[workshop]
url = "http://industry.tehas"
host_label = "-host"   # ticket pages at http://<project>-host.tehas
```

The label starts with `-`, then lowercase letters, digits and `-`. The
settings refuse `url` without it, and refuse it when a host site would take a factory's
name, or when `url` is `http` under a suffix of more than one label: there a
preview could set a cookie the host site is sent. Use https there.

The factory's own name keeps `/host/bridge.json` and the terminal's
`/host/cli/*`, and sends `/host/ticket/<n>` on to the host site; nothing else
of the workshop's is there, and no session. The dashboard's ticket links keep
working through that.

A host that does not have the label yet sets it before it upgrades past the
release that made it required (tehas-industry#816), in this order:

1. Add `host_label = "-host"` under `[workshop]` in the settings.
2. Run `sudo industry workshop create`, which writes Caddy's names again and
   restarts the workshop. No DNS change is needed: every name under the
   suffix already reaches Caddy.
3. Then run `sudo industry upgrade`.

An upgrade run first stops at its settings check with "[workshop] host_label
is needed" and changes nothing, so the host keeps its current release. A
person signs in on the host site once, through the same hand-off from the
landing site.

### Ticket chat from a terminal (experimental)

`[workshop] terminal_chat = true` lets a person ssh'd into a factory chat
about one of its tickets with `tehas chat <n>`: the same chat as the
ticket page, with the choices that come up in it offered as a list (spec
`docs/specs/2026-11-11-terminal-chat.md`). It is off by default and may be
removed in a later release if it is not useful.

```toml
[workshop]
terminal_chat = true
```

The factory's tehas needs a release with `tehas chat`; without one nothing
changes. On the first `tehas chat`, the terminal prints a link and a code.
The person opens the link in a browser where they are signed in, types the
code, and the terminal chats as them from then on. The terminal's sign-in
is kept in memory like a browser's: it ends when that browser signs out,
after 12 hours without use, or when the workshop restarts. Only approve a
code from your own terminal: whoever holds it presses as you.

To set it: add it to the settings, then `sudo industry workshop create`.

### Milestones

A factory whose tickets industry manages (`[workshop] tickets = "managed"`) gets
a Milestones view at `<url>/factory/<name>/milestones`, linked from its token
page (spec `docs/specs/2026-11-05-ticket-state.md`, "Milestones"). The workshop keeps
three milestones, named from the project's latest `vX.Y.Z` tag: current, the
latest release's minor, which takes the patches; next, the minor worked toward,
which holds at most ten open tickets; and the backlog, the last open one, where
every open ticket in no milestone goes. Closed bugs and chores join current. A
person pulls epics into any open milestone or moves them between milestones, and
presses for a release, which opens a version-bump pull request as them. Once a
person merges it, the workshop tags the merge commit as the App. After a minor
release the old next is current, the backlog moves one minor up under its name,
and a fresh next is made. Industry never makes a major: a person designs one.

Who keeps the milestones is one key in the factory's `factory.toml` (spec
`docs/specs/2026-11-12-release-target.md`, "Who keeps the milestones"):

```toml
[workshop]
milestones = "industry"   # the default with managed tickets
# milestones = "hand"     # a person keeps them on GitHub; industry only reads
# milestones = "none"     # no releases: the factory is a queue
```

Left out, it is `"industry"` for a factory with managed tickets and `"none"` for
one with tickets by labels, as before the key. `"industry"` needs managed
tickets. Kept by hand, an open milestone counts when its title starts with a
version (`1.2`, `v1.2.0`, `1.2 Ripeä Ilves`) and ranks by it; one with no version
ranks after them, by its due date, then its number. Industry never makes,
retitles or closes one of them.

On the way to 1.0, a factory may hold more open industry milestones than three:
later ones a person planned, or the fourth Obeya planned with. Each one between
next and the backlog is left alone: nothing closes, retitles or empties it, it
becomes next in turn, and `industry doctor` names it. Drop an empty one in the
Milestones view, or close it on GitHub once its tickets are elsewhere.

The factory works toward the releases in order (spec
`docs/specs/2026-11-12-release-target.md`): after the Priority pins, the queue
takes the work in the earliest open milestone first, then each one after it in
order, then the work in none. Within a milestone the queue's own order holds.
Other work fills any lane release work leaves free. Only the milestones that count
for the factory's mode count, so a project's own milestones beside industry's
change nothing.

With a sign-in, the factory's dashboard gets a "Releases" menu item through
the host bridge. It opens `<url>/factory/<name>/releases` in the dashboard's
dock: a read-only view of the releases, served without a sign-in and framed by
that dashboard alone, with a link to the full view.

The release buttons need a `[release]` in the factory's `factory.toml`: the
files that carry the version, and the one line in each that holds it.

```toml
[release]
files = ["Cargo.toml"]
pattern = 'version = "{version}"'
```

Each file must have exactly one line that is the pattern with a version in
place of `{version}`, or the press is refused and nothing is opened. The industry's
app needs the write permissions in its table on the repository: the bump's branch
is made as the person, through the app, and the tag as the app.

### "Blocked by" links

On a managed factory the workshop writes a "blocked by" link, as the app, for
each open issue a ticket's blocked marker names (spec
`docs/specs/2026-11-05-ticket-state.md`, "Relationships"). An epic's order
is no link: its parts run side by side unless their paths overlap, and a part
that needs an earlier part's code carries a marker naming it.

A link the app wrote that no marker names any more is retracted. A person's
link, and one whose author the workshop cannot see, is never touched. A link
that would close a cycle is not written; the workshop log names the cycle
once, and a person cuts one of its links.

To hold the retraction off for one factory, such as until a person has
looked at its links, set in its `factory.toml`:

```toml
[workshop]
retract_links = false
```

### Local work through the gateway

A person on the tailnet can call industry's models from their own machine, and
what they use counts toward one project (spec
`docs/specs/2026-11-02-developer-callers.md`). In a pull request on the
settings:

```toml
[[developer]]
name = "alice"
project = "acme-web"   # a factory of factories/
pool = "main"
```

Once it has reached the host, `sudo industry init` adds `gateway.<suffix>` to
the tailnet names, and

```
sudo industry developer key alice
```

makes the person's key, stores it as `INDUSTRY_GATEWAY_KEY_DEV_ALICE`, restarts
the gateway and prints the key once. Give it to the person. Their tool takes
the base URL `http://gateway.<suffix>/<pool>/v1` and that key, nothing else.
Running the command again replaces the key. Every call needs a key: being on
the tailnet is not enough.

What they use shows on the landing page and on the project's page, said apart
as local work. It counts against no budget, the factory's or the pool's. With
`[workshop] url`, the landing page lists the endpoints and their models, at the bottom.

`industry doctor` says when a person has no key yet, when a
`INDUSTRY_GATEWAY_KEY_DEV_*` key belongs to no one in the settings, and when
the host has no `names`, so the gateway has no name on the tailnet. Removing a
person from the settings and restarting the gateway ends their key.

## The ticket wizard

With `[wizard]` and `[workshop] wizard = true` (or a factory's own
`[workshop] wizard` in its `factory.toml`), each factory's dashboard gets a
"New ticket" item in its menu that opens the ticket wizard (spec
`docs/specs/2026-11-06-ticket-wizard.md`). It needs `[workshop]` with `url`,
the landing site the wizard signs people in through.

```
sudo industry init          # generates INDUSTRY_WIZARD_KEY into industry.env
sudo industry workshop create
sudo industry wizard create
```

On a host with names, `[workshop] url` must be on `industry.<suffix>` and
`[wizard] url` on `wizard.<suffix>`, the names Caddy gives them: `wizard
create` refuses anything else before it touches a machine.

`init` generates `INDUSTRY_WIZARD_KEY`, and writes the wizard's name,
`wizard.<suffix>`, and its door into the workshop (see "The door").
`workshop create` gives the workshop the key. `wizard create`, run as root
with millwright's layer, makes the container `wizard`:

- one CPU and 1 GiB, port isolated, no nesting, no setuid file left in it, at
  its fixed address on the bridge, pinned and filtered;
- git and its trusted roots, for the read-only checkouts of each factory's
  repository, under `/var/lib/industry-wizard`;
- `industry-wizard` from `/usr/local/bin`, its `config.json` and its one
  secret file, `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`, root's and of mode 640
  under `/etc/industry-wizard`, read through its group;
- `INDUSTRY_WIZARD_KEY` in `/etc/industry-wizard/key.env`, which only root
  reads, for the unit's environment;
- `industry-wizard.service`, under the same sandbox as the concierge's, which
  `wizard create` checks on the running process.

The workshop reads which factories the wizard is on for when it starts.
`wizard create` asks the running workshop (`GET /wizard/serves`, with the
wizard's key). Only a factory it serves gets "New ticket": the workshop puts
it in the menu through the host bridge. `wizard create` does not restart the
workshop, as a restart signs everyone out. A factory turned on since the
workshop started is named ("the workshop does not serve the wizard for
<factory> yet"), has no "New ticket", and the run exits 1. Then restart the
workshop, when a sign-out suits people:

```
sudo incus exec workshop -- systemctl restart industry-workshop.service
sudo industry wizard create
```

`wizard create` runs nothing as a factory's user: the link to the wizard is
the host bridge's, not a `tehas panel`. With the wizard off for every
factory, a running container's unit is turned off and its record of what was
applied is removed, so turning the wizard on again starts it. A container
that is stopped or gone is left as it is.

A host that ran `wizard create` before v0.20.0 set a `ticket` panel on each
factory. Every `wizard create` from v0.20.0 until #813 cleared it; nothing in
industry clears it now. If one is left,
clear it as the factory's user with `tehas panel clear ticket`.

The wizard never holds the App's key. It reads repositories with
short-lived tokens that the workshop mints for it, one factory's repository
each, read only (`contents`, `issues`, `metadata`), kept in memory and asked
again 5 minutes before they expire. A key an earlier release put in the wizard's
container is removed on the next `wizard create`.

The wizard reads no `vipune` store yet: none is installed in its container,
and its memory search is empty by design. It matches ideas with the code, the
docs and the issues. A read-only snapshot of the team's store comes later, as
its own pull request.

With `[concierge]`, the concierge's "Open the ticket wizard" card links to the
wizard of the same factory, for each factory the wizard is on for. Run
`concierge create` after turning the wizard on or off, so its links follow.

## Obeya

With `[obeya]` and `[workshop] obeya = true` (or a factory's own
`[workshop] obeya` in its `factory.toml`), each factory's dashboard gets an
Obeya item in its menu (tehas-obeya's spec `docs/specs/2026-11-18-obeya.md`).
It needs `[workshop]` with `url`, the landing site Obeya signs people in
through, and `[gateway]`: Obeya shares millwright's pool and gateway key, as
the wizard does.

Obeya is released from its own repository, `tehas-app/tehas-obeya`, signed
with its own minisign key, not industry's. Industry runs the release the
settings pin and checks it against the public key the settings hold. Both are
the owner's steps, done once and again for each new Obeya release:

1. Put Obeya's public key in the settings repository, for example as
   `obeya-minisign.pub`. It is the file `minisign -G` wrote beside the secret
   key Obeya's releases are signed with: an untrusted comment line and the
   key. Commit it. Industry never holds Obeya's secret key.
2. Pin the release in `industry.toml`, and commit it:

   ```toml
   [obeya.release]
   tag = "v0.1.0"               # the release of tehas-obeya to run
   key = "obeya-minisign.pub"   # the file of step 1, in this repository
   ```

   `key` is a path inside the settings repository, with no `..`. The
   settings check refuses a tag that is not `vX.Y.Z` and a file that is not
   there; `obeya create` refuses a file that holds no public key.
3. Run it:

   ```
   sudo industry init          # generates INDUSTRY_OBEYA_KEY into industry.env
   sudo industry workshop create
   sudo industry obeya create
   ```

The release is the tarball `tehas-obeya-<tag>-linux-<arch>.tar.gz` with its
`.sha256` and `.minisig`, and the tarball holds the program `tehas-obeya`.
Its signature's trusted comment is `tehas-obeya <tag> <file>`, so industry's
own files, and Obeya's of another tag or architecture, are refused.
`obeya create` downloads the three files once into
`/var/lib/industry/obeya/<tag>/` (mode 700), with a read-only token of
industry's app when the repository is private, as for industry's own
releases. It checks the signature on every run, downloads again when the kept
tarball no longer holds it, and unpacks the program from the checked tarball
each time. A release that is not signed as Obeya's stops the run before any
container is touched.

On a host with names, `[workshop] url` must be on `industry.<suffix>` and
`[obeya] url` on `obeya.<suffix>`, the names Caddy gives them: `obeya
create` refuses anything else before it touches a machine.

`init` generates `INDUSTRY_OBEYA_KEY`, and writes Obeya's name,
`obeya.<suffix>`, and its door into the workshop (see "The door").
`workshop create` gives the workshop the key. `obeya create`, run as root
with millwright's layer, makes the container `obeya`:

- one CPU and 1 GiB, port isolated, no nesting, no setuid file left in it, at
  its fixed address on the bridge (the one below the wizard's), pinned and
  filtered;
- its trusted roots and nothing else: Obeya keeps no checkout;
- `tehas-obeya` from the pinned release, its `config.json` and its one secret
  file, `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`, root's and of mode 640 under
  `/etc/tehas-obeya`, read through its group;
- `INDUSTRY_OBEYA_KEY` in `/etc/tehas-obeya/key.env`, which only root reads,
  for the unit's environment;
- `tehas-obeya.service`, running `tehas-obeya serve` under the wizard's
  sandbox, which `obeya create` checks on the running process. Its state is
  `/var/lib/tehas-obeya`.

The workshop asks Obeya for each factory's part of the host bridge (its
menu item and ticket notes) every 30 seconds, through Caddy on the bridge's
own address, port 80, with `Host` set to `[obeya] url`'s name and
`INDUSTRY_OBEYA_KEY`. The workshop's container and Obeya's are port
isolated, and isolated ports on the bridge cannot reach each other, so the
workshop never asks at Obeya's own address. The request stays on the host's
bridge: the key never goes over the network. A failed ask is logged in the
workshop's journal by its kind (`timeout`, `refused`, `status <n>`,
`malformed`), once each time the kind changes. To check it from the
workshop's container:

```
incus exec workshop -- curl -s -o /dev/null -w '%{http_code}\n' http://obeya.<suffix>/bridge/<project>.json
# expect 401 without the key
```

`config.json` holds `[obeya]` without `[obeya.release]`, the gateway's URL,
the workshop as Obeya reaches it, industry's version, and each factory Obeya
is on for with the one dashboard origin that may frame its pages. No secret
is in it. A second run that would write the same files and program into a
running unit writes nothing.

As with the wizard, `obeya create` asks the running workshop which
factories it serves Obeya for (`GET /obeya/serves`, with Obeya's key), names
a factory turned on since the workshop started, and exits 1. Restart the
workshop when a sign-out suits people, then run `obeya create` again. With
Obeya off for every factory, a running container's unit is turned off and its
record of what was applied is removed. A container that is stopped or gone is
left as it is.

Obeya never holds the App's key or a tracker token. It acts as each person
through the workshop's `/obeya/*` routes. `memory = "vipune"` is not built in
Obeya yet, and no `vipune` is installed in its container.

## Concierge

A customer service bot for visitors nobody knows: it reads a factory through
its MCP server with a dashboard key, explains why a ticket waits, and offers
the ticket wizard's card (spec `docs/specs/2026-10-30-concierge.md`). It runs
in one Incus system container, `concierge`, beside the factories, and shows on
a factory's dashboard as a panel that a person sets there. Off until `industry.toml` has
`[concierge]`; `example/industry.toml` shows every field. It serves only
factories whose repository is public.

A factory under `[concierge]` that is in `factories/` is managed: industry
gives it its key. One that is not, a standalone factory, names its
`mcp_url`, and a person gives it its key on that host. Industry sets no
factory's panel, managed or not: the bridge menu carries the team's links,
and the concierge's panel is set by hand (decision 7 of
`docs/plans/2026-11-09-refactoring.md`). A panel set before stays and keeps
working; industry never clears it.

### The secrets

In industry's secrets, all of them made by `sudo industry init` when they are
missing:

| Variable | For |
| --- | --- |
| `INDUSTRY_GATEWAY_KEY_CONCIERGE` | The concierge's calls to the gateway |
| `INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>` | Each factory's dashboard key, `INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB` for `acme-web` |

`concierge create` checks them and hands them to the container on standard
input, as files of mode 640 the service cannot write. The concierge has no GitHub App of its own. The
industry's app in `[github]` is the only one; `app_id`, `installation` and
`login` under `[concierge]`, and `INDUSTRY_CONCIERGE_APP_KEY`, are ignored with
a warning.

For a factory that is not managed, the dashboard key must be the same on both
sides. Make one, keep it in industry's secrets, and put the same value in that
factory's `~/.config/tehas/env` as `TEHAS_MCP_DASHBOARD_KEYS`:

```
key="$(openssl rand -hex 32)"
printf '%s' "$key" | sudo industry secrets set INDUSTRY_CONCIERGE_MCP_KEY_ACME_SITE
```

### In order

1. The host runs a release with `industry-concierge` in `/usr/local/bin`
   before `[concierge]` reaches it. The settings arrive by the settings pull,
   and an older binary refuses an unknown table, so `industry upgrade` first.
2. Each factory's tehas reports `mcp-dashboard-keys` in `tehas api --json`,
   and `panels` for its panel. `concierge create` refuses a managed factory
   without `mcp-dashboard-keys` before it touches anything.
3. In a pull request to the settings: `[concierge]`, with `[gateway]` and a
   pool with servers. Not `TEHAS_MCP` in a managed factory's `instance.env`,
   and not `TEHAS_MCP_DASHBOARD_KEYS` in any: the check refuses both.
4. Once the merge has reached the host:

   ```
   sudo industry init                        # the keys, then a gateway restart
   sudo industry factory create acme-web     # each managed factory: its dashboard key
   sudo industry concierge create
   ```

   The gateway reads its callers only when it starts. One restarted after the
   settings landed and before `init` starts without the concierge and says
   so in its log; `init` brings it in.
5. Try it on the tailnet: `http://concierge.<suffix>/f/<project>`.
6. For each factory, managed or not, as its user on its host, the line
   `concierge create` prints for it:

   ```
   tehas panel set concierge --label 'Ask the concierge' --url <url>/f/<project>
   ```

   A factory that already has the panel needs nothing. One made again or
   adopted has lost it: run the line there again.

`concierge create` does, for each factory: the feature and public repository
checks, the container at its fixed address on the bridge, the secrets and
`config.json`, the program and the unit, and a restart and the service's
answer on `/health`. It runs nothing on a factory for its panel, and prints
each factory's `tehas panel set concierge` line last. A run that fails on the
way leaves the old secrets in place, and the next run does it all again. Run
it again after `industry upgrade`, which does not touch the concierge's
container. For the wizard's card, see "The ticket wizard" above.

### Watching it

```
sudo industry concierge status
```

prints each factory's counts for today and yesterday as JSON: conversations,
messages, tokens, drafts, filed, refusals by word, and the gate's state. The
gateway counts `concierge` as a caller of its own, so its spend shows on
`industry status` too.

### Stopping it

There is no `concierge stop` or `remove` command.

- For every visitor at once: `sudo incus stop concierge`. The panel then shows
  a failed frame, until `tehas panel clear concierge` as each factory's user.
- For one factory: take it out of `[concierge]` in a pull request, then once
  the merge has reached the host, `sudo industry factory create <project>`
  and `sudo industry concierge create`. The first writes the factory's env with
  no dashboard key and restarts its running MCP server, so the old key stops
  working at once. A factory in neither `[concierge]` nor `[workshop]` keeps
  its MCP server stopped after that, unless its own env switches it on. Then
  `tehas panel clear concierge` as the factory's user.
- For a factory that is not managed: remove the key from its
  `TEHAS_MCP_DASHBOARD_KEYS`, restart its MCP server, and clear the panel.

### The owner's steps

No pull request does these:

1. Choose the first factory. It needs a public repository.
2. Move that factory to a tehas release whose `tehas api --json` lists
   `mcp-dashboard-keys`, and `panels` for its panel.
3. Add `[concierge]` to the settings by a pull request, after the host runs
   the release with `industry-concierge`.
4. Run `industry init`, `factory create` if managed, then `concierge create`.
5. Try it on the tailnet name.
6. Give the public name its way in, in the machine repository: something
   public that ends TLS at `url`'s name, forwards to the container's port, and
   sets `address_header` itself on every request, overwriting what the client
   sent. A Cloudflare tunnel or a proxy on a public machine both do.
7. `tehas panel set` as each factory's user, as `concierge create` printed
   it. Watch `concierge status`.
