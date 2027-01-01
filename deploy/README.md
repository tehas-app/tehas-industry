# Running industry on one machine

`industry init` sets a host up: Incus 7.7 or newer, the `industry` user, the
settings checkout, the secrets and the system units below. Industry's settings
are not in this repository. They are in a repository of their own, with the layout of
`example/` here. The host keeps a checkout of it at the merged default
branch, so a merged change to the settings reaches the loop within five
minutes and no branch someone works on does.

The host is a machine or a virtual machine, not a system container such as LXC
or Incus makes: the image of such a container may take the secrets from every
service. Where it does, `industry doctor` names each service and the file that
takes them.

```
sudo apt-get install -y curl minisign
root=https://idfq4.upcloudobjects.com/tehas-releases/tehas-industry
tag=$(curl -fsS "$root/latest")
curl -fsSO "$root/$tag/install" -fsSO "$root/$tag/install.minisig"
minisign -Vm install -P RWTyiIpr7n8pMvilZm9foZBFAh1WzqZhuKSmHvN55msS4+pNfml9KMw1 |
  grep -qx "Trusted comment: industry $tag install" &&
  sudo sh install --version "$tag"
sudo industry init
```

`latest` names the newest stable release, never a beta or a release
candidate. To try a pre-release on a test host, write its tag in the `tag=`
line, for example `tag=v2.2.0-beta.5`, and run the rest as it stands.

The installer runs only once its signature holds with industry's release
key (`deploy/minisign.pub`) and its trusted comment names the tag it was
downloaded as; `install` then checks the release's tarball the same way.
The published installer carries its own tag written in by the release
workflow and installs that release alone, with or without `--version`; it
asks the bucket for no newest release, and a copy with no tag written in,
such as the one in the tree, stops and installs nothing.

Each release from the rule's first new tag on is published as two packages
of one staged build: the old flat `industry-<tag>-linux-<arch>.tar.gz`,
which readers that predate the rule still take, and the new
`tehas-industry-<tag>-linux-<arch>.tar.gz`, which holds everything under
the one top folder `tehas-industry-<tag>/`: the programs in `bin/`, the
workshop's skills, the adapter host's files in `adapter/`, and `VERSION`,
`COMMIT` and `LICENSE` at the top. The rule of the tag
(`crates/provision/src/layout/release.rs`) answers which package a tag
names; `scripts/pack-release.sh` packs the pair and refuses when the two
do not hold the same programs, kinds, modes and bytes, so the two names
never drift apart. `install` takes the one its own tag names, and each
package is signed with the comment its shape names: `tehas-industry <tag>
<file>` for the new one and `industry <tag> <file>` for the old, so no
file of one shape passes as the other.

Industry's releases download with no credential (tehas-industry#1824): the
release workflow copies each one to object storage that reads publicly and
lists nothing, and `install`, `industry upgrade` and `industry bootstrap`
read them there. The installer goes up last, after the packages it asks for. Who
may download does not keep a release whole; its signature does, checked with the
key each of them carries. So no
industry's App is installed on tehas-industry, which would give it write
access to industry's own source.

The bucket keeps no versions and has no object lock, so the workflow's key,
which may only put objects, can also replace a release's files. That does
not reach a host: a replaced file fails its signature, and a signed file of
another release or another file fails its trusted comment. What the key can
do is point `latest` at an older signed release. `industry upgrade` refuses
one that is not newer than the host's. A first install reads `latest` only
to choose which folder to fetch the installer from: the installer itself
names its own tag, `--version` must name that same tag, and no file of
another release passes its comment, so pointing `latest` elsewhere changes
nothing a published installer puts down. The code host's release of
each tag holds the same files, signed, to put back. Versioning would keep
old copies but stop no overwrite, and object lock is set only when a bucket
is made, so neither is on.

The release key and its password are two repository secrets
(`INDUSTRY_MINISIGN_SECRET_KEY`, `INDUSTRY_MINISIGN_PASSWORD`), as are the
bucket's keys. github.com's plan for the organisation has no environment secrets
for a private repository, so nothing narrows them to the release workflow:
anyone who can push a branch to tehas-industry can reach the repository's
secrets from a pull request's run.

or, from a laptop, `industry bootstrap root@<host>`, which
brings the programs over ssh and runs `init` there. `init` asks for the
settings repository, makes a deploy key for it, sets up the adapter's
app (see "The adapter's app") and waits for the pull request that adds
its `[adapter] app_id`, asks for each token the settings name,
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
4. `sudo industry factory create <project>`. A factory with a `size` needs at
   least 11 GiB of `memory_gib` for tehas's own defaults. With less, `create`
   makes the machine and stops at the end, at `tehas setup`.

Nothing of the adapter upstream is needed before that first `create`:
the factory uses its App key. The listener's settings are only for
someone who tries the path that is still being built. While the vendored
kit's feature words list `adapter-upstream`, `[gateway]` in
`industry.toml` names the listener: `adapter_listen`, `adapter_name`,
`adapter_cert` and `adapter_cert_key`, and each factory that asks for the
path names its own client certificate and key, `adapter_client_cert` and
`adapter_client_key`, in its `factory.toml` (see "The adapter upstream's
client files" below, and `example/industry.toml` and
`example/factories/acme-web/factory.toml`, which leave these lines
commented out). `factory create` and `factory upgrade` stop with 78 while
the factory asked and the listener is not named or its certificate does
not read, whatever the factory's tag, and nothing falls back to the App
key for a factory that asked. The pair in the factory's `factory.toml` is
the ask: a factory that names neither `adapter_client_cert` nor
`adapter_client_key` keeps the App key path as it did on 2.0, and a
factory that has to work names neither. The client pair is asked of a
factory that named it, on tehas v2.2.0 or later: its
create and upgrade stop with 78 while the other half of the pair is not
named, a file does not read, or the certificate's key is none of the
factory's `adapter_spki` pins.

Where the certificate lives: a certificate named by a path inside the
settings checkout is read from each reader's own copy of that checkout.
Track the listener's certificate in the settings repository and name
`adapter_cert`, and `adapter_cert_next` when set, by paths inside the
checkout: the workshop's own clone, the host's checkout and every other
reader then read the certificate they hold, with nothing to copy into a
container by hand and nothing lost when a clone is refreshed. A name that
leaves the checkout is refused. An absolute path is still taken, read
from the host's filesystem alone, so a certificate kept outside the
checkout serves the host's gateway and nothing else. The key,
`adapter_cert_key`, is named by an absolute path alone: a private key
never enters a container, a clone or the settings repository, and the
load reads no key.

The workshop and millwright are refused by the settings while their pool
has no servers.

With the answer `names` (a suffix such as `tehas`), each factory has a name
on the tailnet: `<project>.tehas` is its dashboard and any name under it its
edge router (previews). The bridge's dnsmasq answers the suffix
with the bridge's address and Caddy there picks the factory by name. The
tailnet needs a split-DNS rule sending the suffix to the bridge's address,
and the host must advertise the bridge's subnet route; both are the
machine's, not `init`'s.

With `[workshop]`, Caddy's site for `chat.<suffix>` and `industry.<suffix>`
answers 403 to a client whose address Caddy sees on the bridge, other than
the bridge's own address (spec `2026-11-01-chat-messages.md`, "The door"):
no factory, cycle or the workshop's container reaches the chat site or the
landing page. The refused range is the bridge's own `/24`, from `[gateway]
listen`. A tailnet client that connects to the bridge's own address, where
Caddy answers, arrives through the subnet route as its own address, so it is
not on that range and is answered as before. That holds for the bridge's
address alone: a client that connects to a container's address may arrive
there from the bridge's address, as Tailscale does it by default. The rule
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

### How Caddy names a visitor

Caddy tells the workshop, and the Interface's program where that answers
people, the address each request came from, in a header it
writes itself (`x-industry-caller`). Beside it Caddy sends a word that it
shares with the workshop, and the workshop reads the address only with that
word and from the bridge's own address. The word is in
`/etc/caddy/industry-workshop.word`, which root and Caddy alone read, and in
the workshop's secrets. The Caddyfile has a `log` of its own, with a workshop or
without: of a request, what Caddy writes to the journal at its usual level has the
host and the method, no address behind the host and no header. Beside them stand
the time, the caller's address, the status, the upstream and what went wrong,
which quotes a part of an answer that is not HTTP. A global `log` that somebody
writes into the Caddyfile beside it has the headers, the word among them, and the
whole address, unless it has the same `format filter`; it goes when industry next
writes the file. A `log` of a site has them too where it has an `output` or a
`format` of its own. `industry doctor` looks at none of a site, and does not
follow an `import` in the block of global options.
What `caddy adapt` prints has the word too.

`workshop create` makes the word. It keeps one whose file in `/etc/caddy` begins
with the line that says Caddy's log leaves it out, and gives the workshop its
file again where that is lost. In every other case it makes a new word: at the
first upgrade to this release, where Caddy's file is lost, and where somebody
wrote it. `init` writes Caddy's file where it is lost, with the word the
workshop has, and `sudo industry doctor` then says that the word is to be made
new. If you delete Caddy's file by hand, Caddy does not start again until one of
the two has written it. While `workshop create` gives the workshop a new word,
and the answer `names` and `[workshop] url` have different suffixes, the pages
opened under `names` read 404 until the workshop has it. The word helps to count
sign-ins, and tells the workshop that a request came by a name Caddy serves. It
gives no right to anything. The program has the word from the workshop each time
it starts, and writes it nowhere.

To change the word, delete Caddy's file and make a new one:

```sh
sudo rm /etc/caddy/industry-workshop.word
sudo industry workshop create
```

This starts the workshop again, so it signs everybody out. What else it does on a
host with Obeya, "Obeya's key" says.

`sudo industry doctor` says when Caddy and the workshop do not have one word,
when Caddy's file does not send it or has a log for all sites that does not leave
out every header and the address behind the host, and when there is no record
that the two started with the files that stand there. It compares files and
records: neither can be asked which word it goes by. On a host with names and no
workshop, and where the workshop's container does not run, it looks at the log
alone.

When Caddy failed to start after its file changed, the next run of `init` or
`workshop create` starts it again. `/etc/industry/caddy-started` is the digest
of what Caddy last started with, its files and the word. Where it is not there,
or is of something else, Caddy is started once more, which drops the connections
open through it. `sudo industry upgrade` does that where the workshop stands. On
a host with names and no workshop `init --units-only` does it, which every upgrade
and every pull of the settings run: only where the log of industry's Caddyfile has
more than it is to have, or where there is no record that Caddy started. It writes
all names, from the settings as they are then. For a change of the names alone run
`sudo industry init` there. A Caddy that does not start stops the run: `sudo
journalctl -u caddy` says why. Until it starts, each pull has the new settings and
units but ends as failed, and what runs after `init --units-only` waits.

By industry's drop-in for its unit Caddy has 5 seconds to end, unless a drop-in
of your own with a later name, such as `override.conf`, says otherwise: nobody
new gets in meanwhile, and what is still open then is cut. A page whose press
was cut says that it is not known whether it was done.

In a site of your own in Caddy's files, never import
`industry-workshop.word` under a name with a wildcard: with the word the
workshop takes the name of a request as one that Caddy has checked whole.

The sign-ins under way at once hold a share for each address. An address
whose share is taken reads `The sign-in did not finish. Try again.` for one
more, and loading that page again finishes the sign-in once a place is free.

With a proxy of your own before Caddy on another machine, everyone who comes
through it has that machine's address, and all of them together have one
share. There is no setting for it. A proxy in a container with a network of
its own counts as another machine too. One that runs on the host itself, in
the host's network, is known by the bridge's address, and there is no share
then: the bound for all holds alone.
Such a proxy has to go through Caddy: everyone who comes through one that
goes straight to the workshop's container has the share of one address between
them. One that does so all the same has to send the `Host` of `[workshop]
url`, or `chat.` or a host site under the same domain: any other name reads
404 there. Where the Interface's program answers people, that holds for a factory's
own site and an annex's view site too.

Where the program answers people, `sudo industry doctor` has a line with the words
`past industry's proxy` when the program wrote in the last day that a request
came which it did not know as the proxy's. The line gives the program's words,
and a few of the names that were asked for. Such a request came without Caddy, or
while Caddy and the program did not have one word, as during `workshop create`:
the program cannot tell the two apart. `doctor` says so when it could not read
the program's log.

### Obeya and the annexes at Caddy's door

With `[annex.obeya]` the door has one exception. Obeya's container, at its
fixed address on the bridge (the third of the bridge's top addresses,
pinned and filtered by `industry annex apply obeya`), may reach the routes
under `/annex/obeya/`, matched with case, on this site and nothing else.
The workshop answers them only with the `INDUSTRY_ANNEX_OBEYA_KEY` in the
header `x-industry-annex-key`, beside `x-industry-annex: obeya`, and
refuses with 400 any path that holds a `.` or `..` segment or an encoded
`/`, `.` or `%`. `chat.<suffix>` and `industry.<suffix>` are one Caddy site
with one door, so the exception holds on both names; the workshop serves
Obeya's routes on the landing site's name only. Every other site, the
landing page's other paths, the dashboards, the previews, each factory's
`/mcp` and the gateway's, answers Obeya's address with 403. The check:

```sh
# from Obeya's container (install curl in it first if its image has none):
# expect anything but 403, then 403
incus exec obeya -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/annex/obeya/who
incus exec obeya -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/
# from a cycle's container or a factory: expect 403
incus exec <project> -- curl -s -o /dev/null -w '%{http_code}\n' http://industry.<suffix>/annex/obeya/who
```

An annex the settings register gets the same from its entry: a site,
`<annex>.<suffix>`, an address on the bridge from its `slot`, and an exception
for that address on `/annex/<annex>/` alone. Every other site answers the
address with 403, whichever machine has it, another annex's site too, and with
the header `proxy-status`, by which an annex tells it from a 403 of the
workshop's. Each time `init` or another command writes the names, it asks the
host: the exception is written only when the annex's container runs, has that
address, and is isolated, pinned and filtered there. Where it is not so, the
exception is left out, or taken out, and that is said. Nothing asks between
those runs: after removing such a container by hand, run `init`. The rule is
about an address; what an annex may do at the workshop, its key decides.
Industry does not run such an annex yet (tehas-app/tehas-industry#3224).

Each factory of `[workshop]` has the same door on `/host/*` of its own name,
`<project>.<suffix>`: that path goes to the workshop, which serves the host
bridge there and sends ticket links on to the host site, with no session
(spec `2026-11-08-host-bridge.md`). With `[workshop]` the pages of every
factory and its previews have that door too, under each name of the suffix:
they are for people on the tailnet. A program on the bridge reads two paths of
a factory of `[workshop]`: `/mcp`, with a key, and `GET /health`. So a run
opens its own product where it serves it, not by its tailnet name, and a proxy
or a tailnet router of yours that passes people on runs on the host, not in a
container on the bridge. There is no setting that lets one address through:
people have to come from the host's own address.

Each factory of `[workshop]` also has a host site,
`<project>-host.<suffix>` (see "Ticket pages on a host site"), that
goes to the workshop whole behind the same door.

Each annex with a release pinned has a view site, `<annex>-view.<suffix>`
(`obeya-view` for Obeya), that goes to the workshop whole behind the same
door; for an annex on for at least one factory it serves the annex's
plugin files read only, with no session, and otherwise answers 404. It
serves a copy only while the tag `annex apply` vouched it at is the one
the workshop's settings clone pins now, read at serve time: once the pin
moves the old copy is not served. The apply that swaps in the new copy
pulls that clone and then reads the tag it pins: when it is the run's
tag the new copy is served at once with no workshop restart; when the
clone's merged settings pin another, the run says "the workshop's
settings clone pins <x>, not <tag>: its view site serves nothing until
it pins <tag>" and stops with 1, and the copy is served once the clone
pins that tag. A clone whose `industry.toml` cannot be read or parsed
serves nothing. Each plugin's files are served under a version,
`/_v/<version>/plugin/<name>/`, that changes whenever the plugin's bytes
do, and a browser keeps a file that is not a page under it for good. So
a room left open across an apply that changed a plugin goes on with the
files it already holds, and a file it asks for after the apply, under
the old version, is refused with a 404, never the new release's bytes
beside the old code. A reload of the room loads the new version whole.
Its DNS and TLS are as for the other sites.

The host bridge is for the tailnet names only. A proxy that publishes a
dashboard under a public name must keep pointing at the factory's port 8080 and never at its tailnet name. On 8080
tehas answers 404 under `/host/`, so a public page links its tickets to
the code host and no ticket page is put in front of the internet.
The dashboard has no sign-in, and whoever opens it reads the titles of the
issues, who started a cycle and the reason of a pause, also of a private
repository: do not publish it unless all of that is for everybody.

## Units

System units, run as `industry` with the `incus-admin` group, but for the two
of the factories' reads, whose rows say who runs them. Their sources
are `deploy/system/`; the program carries them, and `init` and `upgrade`
write them.

| Unit | What it does |
| --- | --- |
| `industry-gateway.service` | The model gateway, from the settings' `[gateway]` |
| `industry-loop.service` | The loop: every factory's limit, every 30 seconds |
| `industry-pull.timer` | `industry settings pull` every five minutes: fetches the merged commit of the settings, checks it on a copy as `industry settings check` does, and fast-forwards the checkout to it only when it passes, then `industry init --units-only`. A commit the check refuses stays out and the last good one stays live: the run fails with 78, and `journalctl -u industry-pull` lists every problem once per refused commit, then one line on each later run. `sudo industry status` on the host lists every problem too. The loop shows the part `settings pull` failing until a commit that passes is merged; a factory's page and chat, and the workshop, say only that it fails |
| `industry-disk.timer` | `industry disk guard --once`, every minute: reads the disk that holds the Incus pool and what each running cycle writes (`tehas disk --cycles --json` as the factory's user when its `tehas api` names a factory industry manages; industry makes no Docker call inside a factory), and writes the finding to `/var/lib/industry/state/disk/disk.json`. When the prune step is on, at most once an hour, it runs each factory's own cleaner, `tehasbot clean`, as the factory's user when industry manages it: the factory prunes its build cache and keeps its two newest sandbox images by its own rules. While its hold step is on, the disk cannot be read, or the finding is more than five minutes old (the guard may have stopped), the loop reads the finding and gives every factory a limit of 0, whose reason says which of the three it is: running cycles go on and no new one starts, until the guard reads the disk back under the hold's undo line and reports again. On a low disk the factory's own stop acts: tehas ends the cycle whose scratch is the largest at the cap `disk` (`TEHAS_CYCLE_STOP_FREE`, `TEHAS_SCRATCH_MAX`) and starts none under `TEHAS_CYCLE_MIN_FREE`. Each turn the guard reads what ended since the last one (`tehas history --json --after <cursor>`), and a factory that stopped a cycle at the cap `disk` runs its cleaner on that turn, whatever the prune step says; a run that fails is tried again an hour later. The guard freezes nothing (#828) |
| `industry-millwright.timer` | One run of millwright, every hour, when the settings have `[millwright]` |
| `industry-archive@<project>.timer` | `industry factory archive <project>`, once a day at a random time in the first four hours after midnight. A template: every host has it and `init` enables no instance. See "Archiving a factory's history" |
| `industry-om.timer` | `industry om intake` every five minutes: files tehas-om's field reports for each factory with `[om]`. Every host has it and `init` does not enable it. See "Field reports from tehas-om" |
| `industry-read-forward.service` | The way from the workshop's container to the factories' read ports over HTTPS: it listens on the bridge at port 8483, for that container alone, and passes each connection on, unopened, to the factory that its TLS hello names. Its list is `/var/lib/industry-read/factories`. `industry workshop create` writes it, and it starts with the first `industry read on`. It has a user of its own and no rights |
| `industry-read-pass.timer` | `industry read pass` every hour, as root: compares each factory that is read over HTTPS with its record, renews its certificate and its readers' keys when they are due, and writes that list. It asks each factory that is read by MCP for keys of this host's that were left there, and removes them. Every host has it, and it starts with the first `industry read on`. A pass ends with 1 where a person has to act, and `industry doctor` says what that is, with the next step. That a factory read by MCP did not say whether it has such a key stands in the pass's own log alone |

`sudo industry init --units-only` writes the units from this program and
the current settings, and has systemd read them when one changed, or when a run
before ended between the two. On a host with names and no workshop it may write
Caddy's names too ("How Caddy names a
visitor"). Each pull
runs it, so a factory added to or removed from `[millwright] factories`
changes millwright's credential lines within five minutes. Settings that
do not load write nothing and fail the pull's run. `industry doctor`
reports a millwright unit whose lines differ from the settings, and a last
millwright run that failed while its timer is still active. `init` and
`upgrade` say a failed last run but do not fail on it: that run came before
them, and systemd keeps its result until the timer starts the next one.

`journalctl -u industry-loop` and the like show what each did.
`industry status --state /var/lib/industry/state/loop` shows what the loop
decided on its last turn, and the parts' view lists the workshop's list
poll keeps: the poll writes them inside the workshop's own state, and the
command reads that file read-only through the machine port. `--repo DIR`
names the settings to read the lists against, the same files the other
commands take; none named, the host's own settings answer. A host whose
settings name no `[workshop]` says no lists and asks nothing of any
container.
`industry queue check <factory> --repo DIR` says what holds that factory's
queue: that the factory is paused; what the factory itself says holds its
starts, such as the limit of 0 cycles that `tehas drain` sets; the issues
that wait behind another one because both may change the same files; each issue that
only a person can free and that holds others, with those; for issues that wait on each other, a circle and
the one link that a person has to cut; and the links that the workshop takes
back by itself. An issue that waits for a person and holds no other is no dead
end, and neither a pause nor what holds the starts is one, so 0 does not mean that an issue can start. It reads the report that
the last sync left in the workshop's container and changes nothing. It ends
with 0 where the queue has no dead end, 1 where it has, and 2 where it was not
read.

### Docker on the host

Docker's FORWARD chain drops traffic it does not know, and that includes the
factories' bridge, `incusbr0`. Without an exception the factories cannot
reach the code host or the gateway. When Docker is installed, `init` writes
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
| `/usr/local/bin/industry`, `industry-gateway`, `industry-workshop`, `industry-mcp`, `industry-millwright`, `industry-interface` | The programs, from the release; `.prev` beside each after an upgrade. `industry-interface` is the Interface's program (tehas-app/tehas-interface). `workshop create` puts it into the workshop's container, where it answers people |
| `/usr/local/share/industry/skills` | The skills `industry workshop create` puts in the workshop's container, from the release and from the `[[skills]]` repositories; `skills.prev` beside it after an upgrade |
| `/usr/local/share/industry/skills/REPOS` | Which `[[skills]]` repository put which skills there, at which commit; written by `industry upgrade` |
| `/var/lib/industry` | The `industry` user's home, with the settings deploy key in `.ssh/` |
| `/var/lib/industry/settings` | The settings checkout |
| `/var/lib/industry-upgrade` | `industry upgrade`'s work folder: the release downloaded and unpacked in `release/`, and the settings copied for the release's check in `settings/`; root's, mode 700. It is outside the `industry` user's home, so root runs no program from a path that user could rename or replace. The settings are copied with no symbolic link followed: a link in the checkout stops the upgrade with its path. Every other command root runs on the settings copies them too, into `settings-read-<process>-<n>` here, loads that copy and takes it away when it is done; only the commands that edit the settings (`factory add`, `factory set`, `pool set`, `factory upgrade --tag`) and `workshop create`'s look at the checkout's origin read the checkout itself |
| `/var/lib/industry-obeya/<tag>` | Obeya's release of that tag, as downloaded and checked by `industry annex apply`, and its program unpacked in `bin/`; root's, mode 700. It is outside the `industry` user's home for the same reason |
| `/var/lib/industry-annexes` | One empty file for each annex beside Obeya whose container was launched here, by its name; it goes when the settings no longer run the annex and its container is stopped, with its network card taken out. Root's |
| `/var/lib/industry-plugins` | Which plugin versions their repositories confirmed to this host, `confirmed.json`, and its `lock`. Root's: `industry settings check` run as root writes it, and anyone reads it, since a push runs as the `industry` user. The settings check and a push go by it when a repository gives no answer; without it they refuse such an entry until its repository answers |
| `/var/lib/industry-gate` | The home of `industry-gate`, the workshop's gate user, with only the gate's key in `.ssh/`; root's |
| `/etc/sudoers.d/industry-gate` | Lets `industry-gate` run the gate as `industry`, and nothing else |
| `/var/lib/industry/state/{loop,millwright,gateway}` | The loop's lock and snapshot, millwright's lock, the gateway's records, `live.json` (requests in flight and the tokens of the last 300 seconds, rewritten every second) and `usage.db`, the long-term token totals built from the records |
| `/var/lib/industry/state/fleet` | Only on a host that ran 2.3 or before: the folder of `industry-fleet`, which 2.4 does not have. Nothing reads it and no upgrade changes it. Delete it by hand once the host does not go back to 2.3 |
| The `[archive] dir` of `industry.toml` | Where `industry factory archive` copies a factory's history: `history/<project>/cycles`, with `history/<project>/cursor`, `history/<project>/store` and `history/<project>/archive.lock` beside it, and an earlier store's in `history/<project>.until-<cursor>`; and each factory's analytics copies, `analytics/copies/<project>-<time>.db`. Nothing prunes the history: it grows with the factories. The analytics copies have a bound, see "Archiving a factory's history" |
| `/etc/credstore.encrypted/` | The secrets, encrypted with `systemd-creds` |
| `/etc/industry/init.toml` | The answers `init` was given; no secret is in it |

## Secrets

Each layer is one encrypted credential: `industry.env` for every factory,
`<project>.env` over it for one factory, `millwright.env` for millwright. A
unit gets the layers it needs from systemd, decrypted for it alone, and
nothing else on the host reads them in plain text.

```
sudo industry secrets set INDUSTRY_ADAPTER_CLIENT_SECRET < secret-file
sudo industry secrets set ANOTHER_NAME --factory acme-web < value-file
sudo industry secrets unset GH_CYCLE_TOKEN
sudo industry secrets list
sudo industry secrets unset --line 7
```

`sudo industry secrets renew acme-web` sets a new MCP key for a factory of the
chat and shows it nowhere. The factory goes by the old one until its next
`industry factory upgrade`, also one to the tag it runs, and its chat stands
still from there to the next `industry workshop create`. Until that create has
run, `sudo industry doctor` ends with 1 and says, for each factory whose chat
does not have the new key, `its new MCP key is installed, and its chat does not
have it`, with that command. Where it says `whether the chat of <factory> has
its factory's MCP key is not known`, the container or the factory did not tell:
the line ends with which, and fails nothing. Where it is the factory, start its
machine and run doctor again. Where it is the container and it runs, a link, a folder or an empty file may
stand in the place of a copy of the key, at the places in the table below. Take
that away in the container and run the create. On a host that comes from 2.1, or
that went back to it and up again, `industry doctor` may name no factory whose
key is to be renewed: renew the key of every factory of the chat all the same.

`secrets set` reads the value on standard input and restarts the units that
load that layer, so a changed gateway key does not leave factories with 401s.
For `industry.env` those are the gateway and the loop: systemd gives a unit
its credentials once, when it starts, and the loop reads the App's key there
to count pull requests awaiting review. `init` restarts the loop too when it
writes that layer. A unit that systemd refuses to start because it started
too often in a short time (its start limit) is cleared with `systemctl
reset-failed` and tried once more. A unit that is not installed yet, as before
the first `init`, is passed over and named: `init` starts it with the secrets
as they are. The value is kept and the command exits 0. A unit that is there
and does not start again is an error.

A command that changes a layer keeps the layer of before beside it, encrypted,
as `/etc/credstore.encrypted/<layer>.previous`, so that you can go back. There
is one such copy for each layer, and it stays until a later change of the layer
puts a newer one in its place. After an `unset`, or a `set` over an old value,
the copy still holds the old value. The command names whose value that is, never
the value, and prints the line that takes the copy away. Run it once the units
run and you do not want to go back:

```
sudo rm -- '/etc/credstore.encrypted/industry.env.previous'
```

After a leak, also replace or revoke the value where it is accepted. The new key
that `workshop create` makes for Obeya ("Obeya's key") leaves no such copy.

A factory whose gateway key is missing, shorter than 32 characters or not one
word does not keep the gateway from starting: the gateway serves the others,
refuses that factory's model calls with 401 and names the factory and the key
in its journal. `industry doctor` names them too, with what to run. The same
holds for millwright's key, which the workshop and Obeya share, and for a
person's. A model server's token that is not set still stops the gateway.

The same holds for callers that have one key between them, for example because
a line of the secrets was copied for a second factory: the gateway cannot tell
whose the key is, refuses each of them and serves the others. Its journal and
`industry doctor` name them. Each of them gets a new key, and none keeps the
old one: until its own create has run, or the person has put the new key into
their tool, a machine still holds the old key, and if another had kept that
key its calls would be served and counted as that other's. So unset all of the
shared ones, then run `init` once, then give each its key:

```
sudo industry secrets unset <NAME> <NAME>
sudo industry init
```

- for a factory, `sudo industry factory create <name>`; when it runs,
  `sudo industry factory drain <name>` first, wait until no cycle runs, and
  `sudo industry factory undrain <name>` after it;
- for millwright, the workshop and Obeya, `sudo industry workshop create` and
  `sudo industry annex apply obeya`;
- for a person, `sudo industry developer key <name>`, which also makes the key.

The doctor names the keys and says these commands. It does not fail where
people alone share a key.

`industry doctor` names each of these secrets that is not set, with the
command that sets it and never a value, and exits 1:

- with `[adapter]`, the key of industry's App, and with `[workshop]` too the
  ID and the secret of its sign-in client;
- the token of each model server that has a `token_env`;
- for a factory with an App of its own, `INDUSTRY_FACTORY_APP_KEY` in that
  factory's layer.

A layer that it cannot decrypt, `millwright.env` and each factory's among
them, is told as that, and it exits 1 too. The check that `init` and
`upgrade` end with says the same lines and does not fail on them. The key of a
program in `[workshop.senders]` is not among them: `industry workshop create`
names it when it is missing.

`secrets unset NAME...` removes one or more names from a layer, writes the
layer once and restarts the same units once. Each name is checked as `set`
checks it, and a name the layer does not set is an error that names the
layer (for the workshop's secrets see below). Every name is checked first: when one fails, nothing is written and
the command exits 1. Add `--factory PROJECT` for names in that factory's
layer. It is meant for the names industry no longer uses (see "Names that are
no longer used"); the upgrade names the command when it leaves
`INDUSTRY_GITHUB_APP_ID` in a layer. Give several names in one call rather
than one call each: each call restarts the units, and several restarts in a
row can hit systemd's start limit.

The workshop's container holds copies of the secrets it is given. When
`secrets unset` takes one of them out of `industry.env` or `millwright.env`,
the two layers the workshop reads, it takes the copies out of the container
too, whether the container runs or is stopped, and restarts the program that
read the secret when it started. It takes every file that industry wrote at
the places below; it does not search the container for others. A restart of
`industry-workshop` signs everyone out and ends the agent's sessions:

| Secret | What goes in the container | Restarted |
| --- | --- | --- |
| The app's key and client ID, `INDUSTRY_ADAPTER_APP_KEY` and `INDUSTRY_ADAPTER_CLIENT_ID`, or the older `INDUSTRY_GITHUB_*` names | Its files in `/var/lib/industry-workshop-keys`, under both of its names, whichever is unset | `industry-workshop` |
| A factory's MCP key, `INDUSTRY_MCP_KEY_<PROJECT>` | Its file in `/var/lib/industry-workshop/secrets`, and that factory's sessions' own copy in `/var/lib/industry-mills/<id>/keys`, where `<id>` is the factory's ("Workshop") | `industry-workshop` |
| A sender's key, `INDUSTRY_WORKSHOP_SENDER_<NAME>` | Its file in `/var/lib/industry-workshop/secrets` | `industry-workshop` |
| Obeya's key, `INDUSTRY_ANNEX_OBEYA_KEY` | Its file in `/var/lib/industry-workshop/secrets` | `industry-workshop` |
| The gateway key, `INDUSTRY_GATEWAY_KEY_MILLWRIGHT` | The relay's `/var/lib/industry-workshop-relay/gateway-key` | `industry-workshop-relay` |
| What only an earlier release gave the workshop: the app's client secret, `INDUSTRY_GITHUB_CLIENT_SECRET` or `INDUSTRY_ADAPTER_CLIENT_SECRET`, and 2.0's `INDUSTRY_OBEYA_KEY` and `INDUSTRY_WIZARD_KEY` | Its file in `/var/lib/industry-workshop-keys` or `/var/lib/industry-workshop/secrets` | `industry-workshop` |

With each file goes what a write that was cut left beside it, and a copy of
the same name that an earlier release left in
`/var/lib/industry-workshop/secrets`. The record of what `workshop create`
applied goes too, so the next `sudo industry workshop create` writes what the
secrets hold then. The workshop does not start
without a secret its settings ask for, and the relay not without the gateway
key, and `workshop create` stops with 78: set the new value and run `workshop
create`, or take the factory, the sender or the annex out of the settings
first. An unset of any other secret does not touch the container. The word
that Caddy shares with the workshop is no secret of these layers: industry
makes it, `secrets unset` does not take it, and it stands in the workshop's
secrets beside these files.

- When there is no copy to take, nothing is restarted. The one exception is
  after an unset that did not finish, or that was made while the container
  was stopped: until the next `workshop create` the restart is then made
  again, since the program may hold the old value.
  When you removed a file by hand, restart the program yourself: the command
  prints how.
- One of the app's secrets may stand under both its names. An unset of one
  name takes the copies under both and names each. When the other name is
  still set, the command says so: the next `workshop create` gives the
  workshop that one, and the command says how to unset it too.
- A copy that cannot be taken away, or a program that does not restart, is an
  error: the command exits 1, names each secret that may still be held, and
  says what to run once that is mended. An unset of a name that the layer no
  longer sets takes away what is left in the workshop all the same. It exits 0
  when it found a copy of every name. It exits 1 with "is not set" when no
  file stands at those places, as for a name that was never set. The same
  command clears a host where an earlier release left copies of a secret that
  was unset. Give such names in a call of their own: beside a name that is
  set, the command changes nothing and exits 1.
- On a host with no workshop container the command says that nothing was
  taken out of one. It looks in the Incus project that root's client has
  selected (`sudo incus project list` marks it), so check that when the
  workshop is in another.
- `workshop create` takes the files of the table's last row out by itself, on
  every run, and names each secret it took: 2.1 wrote the app's client secret
  there, also on a host that went back to it for a while. After a way
  back, the older release's `workshop create` writes its own files again from
  the secrets. What it cannot take out, such as a folder that holds something, it
  names with the command that removes it, and goes on. `secrets unset` of
  that name exits 1 until the path is gone.
- On a host that ran a version before 2.2, replace each secret of this table
  that was set there then. `sudo industry secrets set <NAME>` takes the new
  value on standard input. Where `sudo industry secrets list --factory
  millwright` shows the name, set it there too, with `--factory millwright`.
  `openssl rand -hex 32` makes a value that fits every key below but the
  app's two:
  - The app's key: follow "The app's key from 2.1" with a new key from the
    app's page, also when the key stands under its new name already; then
    leave out the unset. Put the new key into each factory on the app key's
    path by hand, as that part says, before you delete the old one on the
    app's page and before you give that factory a new MCP key.
  - The app's client secret: make a new one on the app's page and set it under
    the name that `sudo industry secrets list` shows. Once a sign-in to the
    workshop works, delete the old one on the app's page. The client ID is no
    secret and stays.
  - A factory's MCP key: at least 32 characters of `A-Za-z0-9_-`. Set it, then
    run `sudo industry factory drain <project>`, `sudo industry factory create
    <project>` and `sudo industry factory undrain <project>` for that factory.
    Until then the factory takes the old key alone, and the workshop with the
    new one cannot read it.
  - A sender's key: set it, and give the sender's program the same value (see
    "Senders").
  - Obeya's key and the gateway key: at least 32 characters. Set them. Where
    Obeya is used, run `sudo industry annex apply obeya` after the `workshop
    create` below, since Obeya holds both.
  - 2.0's `INDUSTRY_OBEYA_KEY` and `INDUSTRY_WIZARD_KEY`: unset them. Nothing
    reads them.

  At the end run `sudo industry workshop create` once, for all of them. It
  restarts the workshop, which signs everyone out. Do it all in one go: until
  this create the workshop cannot reach the models with a new gateway key, nor
  read a factory whose key is new.
- When both layers set the name, the copy goes too, and the command says
  which layer still sets it: the next `workshop create` gives the workshop
  that value.
- `secrets set` of a new value does not change the container, and says so.
  The workshop keeps the old value, in its files and in memory, until `sudo
  industry workshop create` has run. A create, an upgrade or an `annex apply`
  that is at work may have read the old value already: run `workshop create`
  after it has ended. After a leak, do it at once.
- An unset of a name in `industry.env` or `millwright.env` has the workshop's
  container to itself. While a `workshop create`, an `industry upgrade` or an
  `annex apply` is at work it ends with 1, names that run and its process, and
  changes nothing: the key stands in the secrets and is good at the gateway
  until the unset has gone through. Run it again when that run has ended. A
  `workshop create` or an `annex apply` that starts after an unset never writes
  what it took: it reads the secrets once it has the container
  (tehas-app/tehas-industry#3287). A run that was killed may have left one write
  on its way, so the unset looks at the files a second time; a write that lands
  even after that stays until the next `workshop create`. A gateway
  key that is unset is no longer good at the gateway from then on.
- Only the workshop's container is cleared. Obeya's container holds
  `INDUSTRY_ANNEX_OBEYA_KEY` and `INDUSTRY_GATEWAY_KEY_MILLWRIGHT` until
  `sudo industry annex apply obeya` writes new ones
  (tehas-app/tehas-industry#3286), and a factory holds its MCP key until
  industry pushes to it again. A key that leaked has to be
  replaced or revoked where it is accepted as well.

`secrets list` tells some lines by their number and a reason, and not by a
name: a line the grammar refuses, and one that may be a value with no name:
a name followed by `==` or `=#`, or by `=` and then nothing but more `=`,
blanks or a comment, unless the name is written as programs name their
variables. A value in quotes keeps the line listed. What looks like the name
of such a line may be a part of a secret, for instance base64 that was
stored with no name. Do not type it: a command line stays in the shell's
history and in sudo's log. Take the line out by its number:

```
sudo industry secrets list --factory acme-web
sudo industry secrets unset --line 7 --factory acme-web
```

Leave `--factory` out for `industry.env`, and write `--factory millwright`
for `millwright.env`. The command says the number alone. It takes one line a
call, and refuses the number of a line that has a name of its own, which goes
by that name, unless that line may be a value with no name, as `secrets list`
notes it. The lines below move up by one, so run `secrets list` again
before the next. The readers restart, and the previous layer is kept, as for
a name: delete the kept copy with the `rm` line the command prints, since it
still holds the secret. Then store the value under its name with `secrets
set`. A line of `industry.env` that may be a value with no name goes on
to every factory, and a factory keeps its copy until the next `industry
factory upgrade`.

A factory's client certificate and key for the gateway's adapter upstream
are not a layer: they are two files the operator keeps on the host, named
by `adapter_client_cert` and `adapter_client_key` in the factory's
`factory.toml`, and pushed to the factory's machine only (see "The adapter
upstream's client files" under "Factories"). The key file must be readable
by its owner alone.

### A key that changed while a factory was created or upgraded

End a key that has leaked where it was given out first, before any step here:
the app's key on the app's page, a token at the site that made it.

A create or an upgrade hands out the keys as they were when it began. When one
changed since, the command names it at its end, never with its value: a new key
is not at work in the factory yet, and an old one, or one that was taken out,
may still open what it opened. Follow these steps from the top, whatever
changed, and leave out those that do not fit. `<project>` is the factory.

1. If a key was taken out that the factory needs, give it a new one now, since
   no create goes on without it:
   - the gateway key, `INDUSTRY_GATEWAY_KEY_<PROJECT>`: `sudo industry init`
     makes one;
   - the MCP key, `INDUSTRY_MCP_KEY_<PROJECT>`: `sudo industry secrets renew
     <project>` makes one;
   - the app's key: make a new one on the app's page, which gives a `.pem` file,
     and set it with the first of these, or with the second for an app of the
     factory's own:

     ```
     base64 -w0 app.pem | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY
     base64 -w0 app.pem | sudo industry secrets set INDUSTRY_FACTORY_APP_KEY --factory <project>
     ```
2. If the create or the upgrade failed, do what it said and run it again until
   it ends well. When it stops because the app's key on the machine is another
   one, do step 3 up to its undrain, leave the factory drained, and do this step
   again.
3. If you changed or took out the app's key, put the new one on the machine by
   hand, as no command replaces the copy there. "The app's key from 2.1" has the
   commands, from the drain to the undrain; for an app of the factory's own take
   the `.pem` file of that app. A factory that holds no key needs none of this.
   The old key opens the site until you delete it on the app's page, and that
   part says when it may go.
4. If you changed or took out the gateway key, look which file you changed. The
   gateway takes the old one as long as `industry.env` holds it, and reads no
   other file. After a change in `<project>.env`, set the new key in
   `industry.env` too, or take the old one out there: without a key in
   `industry.env` the gateway refuses the factory's calls. Step 6 gives the
   factory the new one.
5. If you changed or took out the MCP key, run these one right after the other,
   without the first if you ran it in step 1. `<its tag>` is the tag that the
   factory runs: without it a newer release may come. The upgrade ends the old
   key, and the chat of the factory stands still until the last command has
   ended:

   ```
   sudo industry secrets renew <project>
   sudo industry factory upgrade <project> --tag <its tag>
   sudo industry workshop create
   ```

   Where another file sets this key over `industry.env`, `renew` changes nothing
   and names the file and the command that takes it out there: run that, then
   these three.
6. For a line with no name, look first at what `sudo industry secrets list`
   says of it, with `--factory <project>` for the factory's own file: when it is
   a value, take it out by its number and set it under its name.

   If you changed or took out the gateway key or any other name, wait after the
   first of these until no cycle runs. The create writes the factory's keys
   anew, and one that is no longer set is gone from the machine:

   ```
   sudo industry factory drain <project>
   sudo industry factory create <project>
   sudo industry factory undrain <project>
   ```
7. At the end, if you or a step above drained the factory and it was not
   undrained since: `sudo industry factory undrain <project>`.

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
fix: `[gateway] url`, each model server that has a `token_env`, and the MCP
URL of each factory the workshop reads
(`MW_MCP_URL`, or `http://<TEHAS_DOMAIN>/mcp`). A factory
whose `TEHAS_DOMAIN` is a public name sets `MW_MCP_URL` to its local name.
Every program that holds a key checks again where it connects: plain http
goes out only to a local address, after the name is looked up, so a local
name the DNS points elsewhere sends nothing. A model server with no
`token_env` is sent no key, and the gateway takes it in plain http to any
host.

A factory's client key for the adapter upstream goes to one place only,
that factory's own machine, as a file pushed through Incus: never over the
network, and never in a command's arguments, an environment, a log line or
`instance.env`, which names its path alone.

## Factories

`sudo industry factory create <project>` (and `upgrade`, `drain` and the
others) runs as `industry` through `systemd-run`, with that factory's
credentials, so a person never handles the tokens. `init` prints the `create`
line of each factory in the settings that has no machine yet.

The factory's dashboard must listen on every address of its machine, or
the host's Caddy cannot reach it and the workshop gets 502 from the
factory. Industry sees to it: when a factory's
`factories/<project>/instance.env` sets no `TEHAS_HOST_ADDR`, `create` and
`upgrade` put `TEHAS_HOST_ADDR=0.0.0.0` into the copy they push into the
machine. A value the file sets by hand goes in as it is, and industry adds
nothing beside it. The settings file itself is not changed. A factory that
an industry before 2.1.2 made without the line gets it at its next
`sudo industry factory upgrade <project>`.

`create` makes a factory from the signed tehas release at the factory's tag
(the settings' `[backend]`): it asks the release for its tarball, the
tarball's `.sha256` and its `.minisig`, checks the tarball against the
vendored tehas key before anything is touched, takes the installer out of
the checked tarball, and pushes it with the files into the machine. Root
runs the installer there (which prepares the machine and places the
release). `create` then pushes the instance directory and the tokens,
and runs `tehas setup` as the factory's user with the values of
`instance.env`, then `tehas update --pending`, which runs the follow-ups
the install recorded, and `install.sh --check`.
Before it starts the enabled timers and paths, it enables
`tehas-clean.timer`, which tehas installs and leaves off. The cleaner runs
every hour and makes the state store's daily backup in `state/backup/`.

Before the push, `create` copies the factory's current instance directory,
tokens and app key, under each name it has, aside, as the factory's user, into
`~/.config/tehas/industry-kept` on the machine. tehas reads the instance on
every command, so a file it refuses would stop the factory's dispatcher. When anything from the push through `tehas setup` fails, `create`
removes what it pushed, puts the copies back and says so; its error quotes
the line tehas printed, such as `TEHAS_REPO is not valid`. On a
first create there is nothing to put back: the files pushed are removed, so
nothing half-made is left. Once setup has taken the files the copies are
removed. A failure after that, such as `install.sh --check`, leaves the new
files, since tehas has accepted them. A copy left by a `create` or an `upgrade`
that was killed, or that could not put the files back, stops the next `create`
before it changes the files. An `upgrade` stops at it only at its install, when
it has drained the factory, pushed new files and moved it: see to the folder
before you run an upgrade. Where the run that left it said to put the files
back, or where they are not all in place, put them back from the copy, which may
hold the only key of the factory; else compare the two first. Then remove the
folder and run the command again. Of a factory behind the gateway, `sudo
industry doctor` names a key of the adapter's app in that folder.

`industry factory upgrade` is
`tehas update --to <tag>` on the machine, then the same install again. A tag
older than v2.0.0-alpha.1, the lowest tehas industry manages (every v2.0.0
prerelease and every later release is in range), is refused with 78
before any machine is touched. A tag newer than the tehas industry carries is
refused with 78 too, with `factory.toml` as it was: upgrade industry first, then
its factories (`sudo industry upgrade`, then the same command again). A later
patch of the final that industry carries is taken all the same, unless its
package brings other plugin lists or needs a later industry: the line then says
which, and nothing is changed either. Without
`--tag` the same holds for the newest release that is out. Where the factory
runs an older release than industry carries, the line names the `--tag` that
goes to that one; where it runs that one or a newer, the `--tag` that finishes
an install there. `create` refuses such a tag as well. A factory that runs the
tag already is not moved, and both commands go on. From a release, the upgrade pushes the instance files and the
factory's tokens, as `create` makes them, before `tehas update`, which
reads both: tokens left by an older industry can hold a name the new tag
refuses, such as `GH_CYCLE_TOKEN`. Tokens it cannot make stop
the upgrade before the drain.

With `[archive]` in `industry.toml`, the upgrade runs the archive job (see
"Archiving a factory's history") after the drain and before `tehas update`,
also with `--no-drain`. A run that fails, at the export, the copy or the
fetch of the analytics, stops the upgrade there: the factory stays drained
and is not moved, so a release that starts an empty analytics file cannot
lose what was not copied. The upgrade holds the project's
`archive.lock` from before the drain to its end, and an archive that holds it
already stops the upgrade before the drain. A missing archive directory
stops it before anything is written. Without
`[archive]` the upgrade says that nothing is archived and goes on.

Without `--tag`, an upgrade from a release first asks the code host for the newest
release of `release_repo`, with no token, so that repository must be public.
When it is newer than the tag in `factory.toml`, and industry takes a factory to
it, the upgrade writes it into the file as `--tag` would, and you
commit that change. A tag in the file
that is the same or newer, such as a release candidate, is kept. When the code host
cannot be asked, the upgrade stops before it touches the machine: pass
`--tag`. A factory from a checkout still follows its file.

A release candidate of tehas, `vX.Y.Z-rc.N`, is a tag like any other here:
name it in `factory.toml` or with `--tag`. tehas publishes a candidate as a
prerelease, which a plain `tehas update` passes over, so only a factory whose
file names one runs it. Moving on to the next candidate or to the release is
another `upgrade --tag`.

Update industry first, then the factories behind its gateway; a patch of the
tehas that industry carries needs no other industry where its package fits, and
the upgrade looks. The gateway
passes on the stored queries of the release its own adapter is of, and
answers one it does not know with `403` and `unknown-query`, so a factory
that is ahead of its industry is refused what is new in its release until
`sudo industry upgrade` has run. The answer that tells a factory what the
adapter's app may do names that release. On the way back the order is the
other one: the factories first, then industry.

A dev session on a person's own login in a factory behind the gateway works on
that person's token, on the factory's own project alone. It can read the
project's facts, a commit's checks and a pull request's reviews, open an issue
and comment on one, put labels on and take them off (one with a backslash, a
`?`, a `#`, a `%` or a `;` in its name is taken off in the browser), open a pull
request, change its title and text, and comment on it. Changing a pull request's
title and text needs a token that may write pull requests: one that may write
issues alone is not enough here. A session behind industry merges in the
browser: the gateway does not serve the merge. The methods that read an issue or
a pull request whole, that search, and that change an issue's text are not
served either; open these in the browser. A session's branch reaches the code
host by `git push`.

The upgrade drains first and undrains after. `--no-drain` skips both: no
`tehas drain`, `undrain` or `limit clear` is sent, and a limit the factory
holds, a person's or a drain, is left alone. It runs only the archive job
(with `[archive]`) and `tehas update --to <tag>`, and checks the tag the
factory then reports. It does not run the
install again, because `tehas setup` under running cycles is not proven safe,
so a change to the instance or the tokens needs `industry factory create`.
Use it only for a release that updates without a drain, and only for a factory
installed from a release. A failed upgrade adds no drain. While the vendored
kit's feature words list `adapter-upstream`, `--no-drain` is refused with 64
before anything is asked or touched (see the adapter upstream's client files
below). The vendored v2.1.0 kit lists the word, so an upgrade on the
path takes no `--no-drain`: run it without the flag, and it drains the
factory and undrains it again on its own.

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
`tehas-*.timer` and `tehas-*.path` units and `tehas-mcp.service`. It does
not stop a cycle, so a running cycle stays active and `unpack` refuses with
its name. Then it runs one pipe: `tehas state pack -`
on the source over `ssh -o BatchMode=yes` into `tehas state unpack -` on the
machine as the factory's user. The remote command first sources
`~/tehas/env.sh`, as a non-interactive ssh must. The source must be
stopped. The machine's tehas must be one industry manages, listing every
feature industry needs in `tehas api --json` (`state-move` among them), and
it must list `state-check` too. The checks of tag, schema and active units
are `pack`'s and `unpack`'s. A `--from` that is not `user@host` exits 78
before anything runs.

Once the state has arrived, `adopt`:

1. runs `tehas state check --json` on both sides and prints one line:
   integrity, rows, and that they are the source's. A store that differs stops it here, with the
   state in place;
2. runs `bootstrap.sh user`, which brings pi-rukas and the tools level with
   the clones that came over;
3. recreates the docs server, because `live/` is a bind mount;
4. enables the units the source had enabled, and `tehas-clean.timer` when
   the source did not have it. `tehas-mcp.service` is left out, since
   `[workshop]` decides it and holds its key.

The timers and paths stay stopped. `sudo industry factory create <project>`
again starts every enabled timer and path, and
the edge router where `tehas-preview.timer` is enabled. The limit travels in `state/`: a source drained before it stopped
brings its drain, so the factory arrives held until `industry factory undrain
<project>`, and a drain set on the machine is lost at the swap. Both are safe.
`industry status --state /var/lib/industry/state/loop` then shows it among the
loop's factories.

The product's clone comes as the source left it. On a factory that runs tehas
from a release, `create` fast-forwards it through `tehas setup`, which runs
the gates after. A clone `tehas setup` cannot fast-forward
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
with the cursor at 600. What a run brings there belongs to the owner of the
folder it stands in, also when root runs it, as here and in an upgrade with
`--repo`: the timer's runs, which are `industry`'s, work on with it. Where a run
of root's by an earlier release left folders of its own, and a run stops with
"Permission denied" or "Operation not permitted", `sudo chown -R
industry:industry <dir>` gives them back.

Industry 2.2 and before kept three more files in that directory for the
workshop's achievements panel: `lines.jsonl`, the factory's finished cycles
of the last eight days, `lines.cursor` and `history.lock`. Since 2.3 the
panel is gone and no command reads, moves or deletes them. Delete the
three by hand only when 2.2 will not come back to the host: a return to it
reads them again. `cursor`, `store`, `archive.lock` and `cycles` beside them
are the archive's own and stay.

What it does, in order:

1. takes `archive.lock` in the project's history directory, so only one run
   of a project copies its history at a time; a run that finds it held exits
   75 and is worth running again later;
2. asks which Incus client the host has, and stops there with exit 1 when it
   is older than 7.7 or does not say: nothing is asked of the machine and the
   cursor stays (see "Upgrading Incus"). Then it reads the cursor from
   `<dir>/history/<project>/cursor`, or the start of the history when there is no
   file (the value is `FIRST_CURSOR` in `crates/provision/src/archive.rs`, and
   the command refuses a line that is not a cursor); then asks the machine for
   its ids, so a factory that is not up is said before anything is written
   here;
3. removes what runs that were cut left on the machine: the factory user's
   own directories `industry-archive.<ten letters or digits>` in `/var/tmp`
   and `/tmp` that are older than 2 hours. Then it makes a new one under
   `/var/tmp`, on the machine's disk, with `mktemp -d` as that user, and runs
   `tehas export --json --after <cursor> <tmp>` as that user, having said that
   it may take up to 2 hours. `tehas export` writes nothing under the
   factory's home, so the machine keeps nothing of the export once the copy
   is down;
4. pulls `<tmp>/cycles/` down with `incus file pull --recursive` into a new
   folder of the run's own, `<dir>/history/<project>/.cycles.new.<pid>`, at
   mode 700, checks it, moves it by renames into
   `<dir>/history/<project>/cycles/`, and removes `<tmp>` from the machine;
5. writes the export's `next` as the new cursor, only after the copy is in
   place and on the disk, and by a temporary file of the run's own renamed
   over the name. Each file and folder of this run's copy is synced by itself,
   and no other of the history but the folders that took one: seconds for ten
   thousand files on an NVMe drive, minutes on a spinning disk, and mostly
   in a factory's first run, which brings all it has;
6. when the factory's `tehas api --json` names `analytics`, runs `tehas
   analytics copy --to <tmp>/analytics.db --json` before `<tmp>` is removed and
   pulls the file to `<dir>/analytics/copies/<project>-<time>.db`, `<time>`
   being ten digits of Unix seconds. Exit 78 from tehas with "analytics is
   off" on standard error (`TEHAS_ANALYTICS=off`) is said, not a failure.
   Any other 78 (settings missing or malformed) and any other failure of
   the fetch fails the run, after the cursor has moved.

Before any of this it moves the copies that an industry before 2.4 left
waiting for this factory in `<dir>/analytics/pending/` to
`<dir>/analytics/copies/`. It writes over none. The move is a rename and takes no
more room. Where `copies` is on another file system it does not go: the run says
so, the copies stay in `pending/`, and a person moves them. So do those of a
project that is no longer in the settings; each run names the folder for them.

Industry sends the copies nowhere. After a good fetch the job deletes each copy
of the factory that is older than 14 days and not the last one of its month, in
UTC. So it keeps every copy of the last 14 days, the last one of each month, and
always the newest. The copies of a project that is no longer in the settings are
held to the same rule by the run of any factory. A run that has just moved copies
from `pending/` deletes none, so that their reader finds each of them. Only a
plain file with a copy's exact name in that folder is deleted, and the
journal names each one. One that cannot be deleted is said and does not fail the
run. A copy that would leave the archive's disk under 10 GiB free, or under half
of the free room where that is less than 20 GiB, is not begun: it fails the run,
and stops an upgrade. A program that wants the numbers reads the files
there (`docs/contract.md`, "The analytics copies stay in the archive"). Give it
that folder alone, read only: the folder's group is that of `[archive] dir`, and
may read it.

The loop shows under a factory on `industry status` a last copy older than
seven days. The run needs no secret, and `--secrets` does nothing for it.

So a run that fails at the export or the copy leaves the cursor where it was
and those cycles are copied again next time; it never skips a cycle. What a
pull that died partway brought goes with the run's own folder, and a folder
that a cut run left is cleared by the next one. A run cut during the move
leaves the cycles moved so far, and the next run copies them again over
those. An export that found nothing new prints no `next` and leaves the
cursor as it was. A directory `rm` cannot take off the machine is said and
not fatal: the copy has arrived and the cursor has moved.

Before 2.3 a factory's first archive left out its first cycle, and a store
brought back from an older copy can give out places from before the archive's
cursor. So a run that goes on from a cursor compares the cycles the factory
holds with those in `cycles/`. Where the archive lacks one, whichever it is,
the run exports the history once more under `<tmp>` and copies down those that
are lacking alone; the copies that are there and the cursor stay as they are.
That export of the whole history takes its time and its room on the machine's
disk once, and is begun only with 10 GiB free there. Where such a cycle does
not come, the run says which and why, ends without "nothing new", and the next
run tries again. So a cycle's folder that you take out of `cycles/` by hand
comes back as long as the factory holds that cycle. A cycle that the factory
cleaned away asks for nothing; that its first one is gone is said. So before
`industry factory destroy`, run `industry factory archive` once with 2.3 and
read what it says.

Nothing tells beforehand how much an export writes, so its room is looked at
about each second while it runs, and where `df` is slow with up to some seven
seconds between two looks. It is ended when the disk that holds the
machine's `/var/tmp` has less than 10 GiB free, the least with which tehas
starts a cycle, or less than half of what was free at the start where that was
under 20 GiB: a cycle may then find less room than it needs while the export
runs, and wait or stop for it. The run then fails with exit 1, says how much was
written and how much was free, removes the export and leaves the cursor and the
copies as they were: make room on that disk, or give the machine a larger one.
An upgrade stops there too, says that the factory stays drained, and what to
do; to upgrade without an archive, take `[archive]` out of `industry.toml`,
and put it back after the upgrade. `industry.toml` is the
whole host's: while `[archive]` is out, no factory of the host is archived, and
each run of a timer that is on fails with 78. The factory keeps the lines of
its history and a later archive copies them, but tehas removes the logs of its
cycles after seven days, so archive again before that. An export is also ended
when `df` gives no answer ten times in a row, and it goes when the watch is
killed. No export of new cycles is refused beforehand. Only the second export,
for older cycles that the archive lacks, is, with less than 10 GiB free. That
export never fails the run or an upgrade, also when it is ended for room or its
copy is refused: the run says so, the cursor moves on, and the next run tries
again.

The copy of an export needs its size again, on the host's disk that holds
`<dir>`, and by default that is the same disk as the machine's. So before each
copy the run compares the size with what is free there, and begins none that
would leave less than those 10 GiB, or less than half where under 20 GiB are
free. It then fails with exit 1 and both sizes, removes the export and leaves
the cursor and the copies as they were. When it is the copy of the analytics
that is refused, the cycles have been copied already and the cursor has moved:
the run fails for the analytics alone, and the next run fetches them. When
others fill that disk while a copy runs, the copy fails, and nothing of it is
kept.

A factory made again under its name has a new state store, which numbers its
cycles from 1 again, so the old cursor says nothing of it. The archive keeps
the id of its store in `history/<project>/store`, and each run with an archive
compares it with the one `tehas api --json` names. It also reads `tehas history
--json` and compares the cursors: one number under two cursors is of two
stores, as after a store was brought back from an older copy, or in an archive
made before the id was kept. A history of another store is moved aside whole,
never deleted: `cycles`, `cursor`, `store` and the `.cycles.new.<pid>` of a run
that was cut, which may be the only copy of its cycles, go to
`<dir>/history/<project>.until-<its last cursor>` (with `.2`, `.3` and so on
where that name is taken), the run says so, and this store's history is copied
from its first cycle. A move that was cut is ended by the next run. Lines that
tehas cleaned away are no other store, and the archive goes on from its cursor.
A store brought back from an older copy may be shorter than the archive: the
run says so and keeps what is there, until the store gives a number out again.

One case cannot be told: an archive with no id on record, as before its first
run with 2.3, whose factory was made again since, where the new store is longer
than the old one and has cleaned away every place that the archive holds. The
archive then goes on as one history and holds cycles of both. Where you know
that a factory was made again, move `cycles` and `cursor` out of
`history/<project>` to a place of your own before that first run. The analytics
copies tell no stores apart at all: those of the old and of the new factory
are there under the one project name.

Where the history cannot be read, two ids that are known are enough: the run goes
on, or moves the old history aside. With no id on record yet, or none from tehas,
the run stops with exit 1 and nothing is changed. Then see why `tehas history
--json` does not answer, or move `cycles` and `cursor` out of
`history/<project>` to a place of your own: the next run copies the whole
history.

The history takes folders and plain files. A copy that holds anything else
fails the run, which names it, and none of that copy is kept. In the history a cycle's folder is joined by
a later copy of the same cycle, and a later file takes the place of the earlier
one. When something else stands at a name the copy needs (a file where a folder
goes, say), the run fails, names it and leaves it as it is: put it somewhere
else and run the archive again. `cycles` itself is a folder too, on the same
file system as the folder it stands in. Industry 2.1 left the first copy of a
factory in `cycles` and all later ones in `cycles/cycles`: the next run moves
those up into `cycles` and says so, and where both hold the same file the later
one stays.

The export is not given the 20 seconds a factory API command has, because a
factory's history takes longer than a command. An export that has not finished in 2 hours is ended,
in the machine too, and a pull that has not finished in 4 hours is ended; the
cursor stays where it was. `industry factory upgrade` waits for both with the
factory drained, and holds the archive's lock until it ends. The daily run holds
the lock as long as it works: an upgrade started meanwhile stops before it
drains and names the lock, and is run again later.

One run of a factory is one export of everything the cursor has not seen, so
the first run of a factory with a long history is the whole history: one
export, one pull, and that is what the archive then holds. The history has no
retention of its own: nothing prunes or compresses what has accumulated, so
`<dir>` grows with the factories and is worth watching, since the same
filesystem holds the gateway's `usage.db` and the loop's snapshot. An export
says how many cycles it wrote and the run says the cursor it moved to.

`industry factory upgrade` runs it too, before it moves the factory. With
`[archive]` set it asks for Incus 7.7, and whether `cycles` is a folder that
takes a copy, before it writes the tag or drains the factory, so it stops
there with nothing changed when either is not so.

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
settings path as the other units. It reads no secret. Type the project's name
as it is: the unit passes the instance name (`%i`) to the command as written.

Read its last run and when the next one is due:

```
systemctl list-timers 'industry-archive@*'
systemctl status industry-archive@acme-web.service
journalctl -u industry-archive@acme-web.service -n 50
```

The journal holds the job's lines: how many cycles the export wrote, the
cursor it moved to, and each analytics copy that it fetched or deleted. A run
that found `archive.lock` held (a run by hand or an upgrade of that factory)
exits 75 and counts as a success: the other run does the same work. A
missing `[archive]` (78), an Incus older than 7.7 or a failed export or copy
(1) leaves the service failed until the next run. `industry status` shows a
last copy older than seven days, as above, so a timer that stopped running is
seen there too.

`sudo industry doctor` names each factory whose last archive failed, with the
time of its last good one, where that is on record, and exits 1 for it. A good
run by hand after the failure ends that. systemd forgets a failure when the
host starts again, so doctor also exits 1 when the last good archive is older
than two days, whatever systemd says. After the host was off, the timer brings
the run it slept through within four hours: until then doctor only says so,
unless a run after the last good one had failed already.

A factory that never had a good archive counts from its first try. The run
itself keeps that time once, as it begins, in `<dir>/analytics/<project>.json`
beside the time of the last good one. A restart, an update of industry and a
factory made again under its name leave it as it is. Until the two days are
over doctor only says that no good archive is on record. Releases before 2.3
kept neither time, so after the update from one, and where a timer is new,
doctor says that no archive is on record yet and when the timer brings the
next, and exits 0 for it. If it still says so the day after, the run ended
before it began to archive: its journal says why. A time on record that is
still to come is said, and hides nothing.

It also exits 1 for a timer that is not on the host, for one that is enabled
and does not run, for a masked service, and for a timer that is on for a
project the settings do not have. It only says a timer that nobody enabled or
that is masked, and then no failed run, and what a run that did not fail left
undone, such as a missing cycle with too little room for it. Where `[archive]`
is not set and a factory's timer is on, as when nobody put `[archive]` back
after an upgrade, it names the timers and exits 1. It starts nothing.

Stop it for a factory with `sudo systemctl disable --now
industry-archive@acme-web.timer`. A factory removed from the settings
keeps its timer until then, each run of it fails with 78, and doctor names it.

By hand, at any time; a run holds the same lock as the timer's:

```
sudo -u industry industry factory archive acme-web --repo /var/lib/industry/settings
```

### Field reports from tehas-om

tehas-om, Operation and Maintenance after the factory gate, reads a live
product's failures from the client's monitoring and leaves ticket drafts in
an outbox. Where it runs beside the industry, name its outbox in the
factory's `factory.toml`:

```toml
[om]
outbox = "/var/lib/tehas-om/shop/outbox"
```

Give the user `industry` read access to the directory (tehas-om's group, or
an ACL); industry never writes there. Then enable the intake:

```sh
sudo systemctl enable --now industry-om.timer
```

Each pass files a new draft as an issue labelled `om` and `om:p1`, `om:p2`
or `om:p3`, as the industry's App, after the neutral pass, with no `tehas:`
label: a person approves it as any ticket. An elevation comments on the
same issue and adds its priority label. `journalctl -u industry-om` says
what was filed. A factory with its own `[adapter]` app is skipped in this
version. Spec: `docs/specs/2026-11-21-om-intake.md`.

Where the answer to a write was lost, the intake looks for what it wrote before
it writes that draft again, and waits until the first write can no longer land,
three minutes for GitHub. Until then it says so with the time, and that run ends
with 1.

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

The release is downloaded with no account where its repository is public, as
tehas's own is, else with a token of the industry's app, and `tehas
update --to` inside the factory downloads as the app. So the app's installation
must reach the release repository while it is private, besides the product.

### The adapter's app

The industry has one app, the adapter's app. Every factory, the millwright, the workshop
(including its sign-in), `industry upgrade`, the settings clone
and the skills fetch act as it, so the code host shows one `<slug>[bot]`. No user
token is used. A factory may act as an app of its own instead (see "A
factory's own app" below); everything else stays on industry's. The settings
name it:

```toml
[adapter]
app_id = 5452597
```

The secrets are the app's private key and, for the workshop's sign-in, its
client ID and secret:

| Secret | Value |
| --- | --- |
| `INDUSTRY_ADAPTER_APP_KEY`, or the older `INDUSTRY_GITHUB_APP_KEY`, still read | the base64 of the `.pem` file github.com gave |
| `INDUSTRY_ADAPTER_CLIENT_ID`, or the older `INDUSTRY_GITHUB_CLIENT_ID`, still read | the app's client ID |
| `INDUSTRY_ADAPTER_CLIENT_SECRET`, or the older `INDUSTRY_GITHUB_CLIENT_SECRET`, still read | a client secret made on the app's page |

Nothing else is configured. Industry looks up the login (`GET /app`), the
installation of each repository (`GET /repos/{owner}/{repo}/installation`) and
the bot's user id for the git identity. Hosts that run LLM agents (the chat
millwright, the batch millwright) give them a token scoped to the
factory's repositories with issues and pull requests write and contents read;
a write to the settings repository uses a token scoped to that repository. The
workshop's settings clone is made and pulled with a token of its own that only
reads the settings repository, kept apart from the chat millwright's. Unscoped tokens
are used only by `factory create`, `industry upgrade` and the skills fetch.

`industry init` runs the wizard, or run it by hand:

```
sudo industry github setup                       # make a new app
sudo industry github setup --owner acme --name acme-industry
sudo industry github setup --existing --app-id 5452597 --app-key-file ~/app.pem
sudo industry github check
```

With `--existing` and the app that the settings name, the command replaces the
app's key and restarts the gateway and the loop. With another app the command
restarts nothing: once the merge has reached the host, run what it prints.

The wizard asks the code host through the adapter's own program, started for that
moment as the `industry` user, never as root. The installer lays its files; on
a host without them the command stops with 78 and names `sudo industry init
--units-only`. It stops the same way where that program is of a tehas release
too old to answer for the app, v2.2.0-alpha.16 or older, and names the release.

A new app is made with GitHub's manifest flow: the wizard prints one link, you
open it in a browser, click Create, and paste the code GitHub shows. The
wizard stores the key, the client ID and the client secret, prints the
`[adapter]` lines with the app's ID and the install link, waits for the
installation for ten minutes and checks that it reaches every repository the
settings name. The app's name is at most 34 letters and digits, with single
spaces or `-` between them.

Where `[workshop] url` is set, the new app also knows the two callback URLs of
the sign-in, the landing site's and the chat's, on `http` or `https` as the
`url` has it. Where it is not set yet, the wizard says which two to add. It
never changes an app that stands already: with `--existing`, on a run that only
checks, or after a change of `url`, add them by hand on the app's page (see
"Workshop").

github.com gives a new app's key once. So the wizard asks all that can refuse
before it trades the code: that no key stands in the secrets yet, that they can
be written, and that the adapter's program answers. When it stops before the
trade it says that the code is not spent: run it again within the hour and
paste the code alone. When the key cannot be kept after the trade, it names the
app, its ID and the page where you make it a new key, which `--existing` then
takes.

The ID is kept nowhere else, so on a first run:

1. Add the lines to `industry.toml` in a pull request on the settings
   repository, and merge it.
2. Once the merge has reached the host (`sudo systemctl start
   industry-pull`), run `sudo industry init` again. Until then `init` says
   `waiting for [adapter] app_id in industry.toml`, and nothing acts as the
   app.

Run again before that merge, the wizard stops and says it waits for the
pull request; it never makes a second app over the stored key. Run again on
a configured host, it only checks.

With `--existing` it takes the app's ID and key file. github.com gives the client
ID and secret only on the app's page, so when the settings have `[workshop]`
the wizard asks for `INDUSTRY_ADAPTER_CLIENT_ID` and
`INDUSTRY_ADAPTER_CLIENT_SECRET` when the secrets hold them under neither name.
When it cannot ask, it prints the `industry secrets set` line to run. Without
`[workshop]` it asks for neither. The wizard writes the `INDUSTRY_ADAPTER_*`
names, and the older names of the table above are still read.

`industry github check` mints one token and reports the login, the permissions
and the reach of each repository as `ok` or what is missing. It never prints
the token. It asks the code host directly with the app's key, so it does not show that
calls get through the gateway. Repositories under a second owner need the app
installed there too; the check lists them with the install link.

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

#### A person's own token

A sandbox, a person's own session on a factory's line, acts as
that person, with a user access token of this app that can do only what
both the person and the app may. Nothing asks for one yet: this is what
the app needs before the sandbox is let in. Industry gets the token with
github.com's device flow: the person is shown a code and github.com's address, and
approves the app there once. Industry keeps the token's refresh token,
sealed, and makes a fresh token from it before the old one runs out;
github.com's refresh tokens last about six months, and one that is revoked or
past its time asks the person again. It is never the token of the person's
own `gh` or SSH agent.

Two settings on the app's page are a person's to change, once:

- "Enable Device Flow", under "Identifying and authorizing users", is on.
  With it off, industry reads the refusal and asks nobody.
- "Expire user authorization tokens", under "Optional features", stays on,
  as github.com sets it for a new app. With it off, github.com's tokens never
  expire and come with no refresh token, and industry refuses them.

The refresh tokens are sealed with a key of industry's own,
`INDUSTRY_SANDBOX_TOKENS_KEY`, 32 random bytes as hex. `sudo industry init`
generates it into `industry.env`, which only root reads, once industry.toml
has `[sandbox]`, and says `generated INDUSTRY_SANDBOX_TOKENS_KEY`. A later
init keeps it: a new key would open none of the tokens kept, and every
person would approve the app again.

Every tehas industry manages (v2.0.0-alpha.1 or later) takes the app's ID and key in
`tehas setup` and finds the rest itself. `factory create` hands them over, and
`create` and `upgrade` stop with 78 on an older tag. The batch millwright skips
a factory on an older tag with one line naming it and its tag. `industry upgrade`, `industry bootstrap` and `deploy/install` download
industry's release with no credential, so they take no App and no token.

#### What the app spends

The factories, the workshop and industry's loop share the app's installation
on an owner, and github.com gives that installation one budget an hour for each of
REST, GraphQL and search (5,000 points each for most installations).

Each kind of token has a budget of its own, as github.com counts it: the
app's installation, and a signed-in person's own budget, which writes made
for them (a press, a move, a filing) spend. A person's budget is theirs
across every program that uses their account, so their own use elsewhere
spends it too.

The workshop's reads of whether a repository is public spend the app's REST
budget: about 15 calls an hour for a factory with a public repository and 4 for
one with a private repository, whether anybody looks or not. An hour in which
the reads of a factory fail costs at most 23. A repository that
was renamed costs twice that until the settings hold its new name.

A budget that runs out holds the requests on it until the reset, as the
lines "GitHub's rate limit for this app is spent" and "... is renewed" say.

#### A factory's own app

All factories on one app share one installation, and so one rate budget of
github.com's: a busy factory can spend what the workshop and the other factories
need. A factory may act as an app of its own, with its own budget and a key
that reaches only its own repositories. It is optional: a factory without one
acts as industry's app, and an industry may run on one app alone.

| | Industry's app (`[adapter]` in `industry.toml`) | A factory's own app (`[adapter]` in its `factory.toml`) |
| --- | --- | --- |
| Acts for | sign-in (workshop, chat, Obeya), the millwright, `industry github check`, every other host task | the factory's cycles, pull requests, labels, comments and CI reads |
| Installed on | every factory's repositories, the settings and tehas's release repository while it is private; never tehas-industry, whose releases need no credential | the factory's repositories alone |
| Key | `INDUSTRY_ADAPTER_APP_KEY` in `industry.env`, or the older `INDUSTRY_GITHUB_APP_KEY` | `INDUSTRY_FACTORY_APP_KEY` in `<factory>.env` |

Sign-in stays on industry's app: adding a factory app never touches the
client ID, the client secret or the callback URLs. The millwright still acts
as industry's app on the factory's repositories, so `factory create` writes
`TEHAS_MILLWRIGHT_APP=<industry's login>` into the factory's `instance.env`
beside the factory's own app ID, and the factory takes the
millwright's labels and answers from industry's app. Every tehas industry
manages reads it. A `TEHAS_MILLWRIGHT_APP` line in the
factory's own copy of `instance.env` is dropped; industry writes it. The
settings refuse one on a line that sets another name too.

The app ID goes in under the name the factory's tag reads:
`TEHAS_ADAPTER_APP_ID` from tehas v2.2.0-alpha.10, and `TEHAS_GITHUB_APP_ID`
before it, the only name tehas 2.1 reads. tehas 2.2 and later still read the
old name, with a warning on every call; a later release ends that and says so
one release ahead. The copy an upgrade pushes before
`tehas update` is read by both releases, so it keeps the old name unless both
read the new one; the install after the update writes the name of the tag it
moved to. A line of the factory's own copy that sets either name is dropped
as the millwright's line is, and refused on a line that sets another name too.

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
[adapter]
app_id = 77
slug = "acme-web"
```

The slug is the app's name in `https://github.com/apps/<slug>`. It is written
down because the workshop's chat, which holds no key of the factory's, tells
the factory's pull requests by it; the batch millwright and the mcp verbs read
it too. `factory create` and `factory upgrade` ask the adapter, with the key in the
factory's secrets, which app it belongs to, before they change anything. They
stop when it is another app than the settings name, and name both; when the adapter
does not take the key for that ID at all; and when the question gets no answer,
which they say as that. They stop as well when the ID or the key is the industry
app's own. The question needs the adapter host that this release brings.
`industry factory set acme-web --repo DIR --app-id 77
--app-slug acme-web` writes the table, and `--no-app` takes it out. Merge them, then `sudo industry factory create
acme-web`. Industry's app stays installed on the factory's repositories:
the millwright and the sign-in still need it there.

`industry github check` checks industry's app as before, then each factory
with an adapter's app of its own on that factory's repositories alone;
`industry github check --factory acme-web` checks one.

#### Names that are no longer used

Industry acts as the one app of `[adapter]`, never as a user: `GH_TOKEN` in
`industry.env` or a factory's layer is refused with 78, so a host stops
before it touches a machine.

`GH_CYCLE_TOKEN`, which an older industry put in a factory's layer, is not
read: `industry upgrade` unsets it, and `factory create` never pushes it to
a factory (tehas v0.27.0 refuses it there). `INDUSTRY_GITHUB_APP_ID`, where 1.0's wizard kept the app's ID
until `[github] app_id` (read as `[adapter] app_id` from 2.2) was merged, is
not read. The move into `[adapter]
app_id` and the unset run only when 2.0 or later runs `industry upgrade`.
The jump from 1.0.x is run by the 1.0.x program: first merge
`[github] app_id` (read today under `[adapter] app_id`), and the secret stays until the next
upgrade or `industry secrets unset INDUSTRY_GITHUB_APP_ID [--factory <name>]`
(docs/upgrade-2.0.md). A factory's
`instance.env` must not set `TEHAS_CYCLE_LOGIN`: tehas v0.27.0 refuses it.

2.0's `industry upgrade` unsets the secrets of the per-role apps
before the one app, and `INDUSTRY_MILLWRIGHT_TOKEN`, from every layer that
still holds one, and drops millwright's settings under its name before the
rename from a factory's `instance.env`. The per-role apps' settings in
`industry.toml` are unknown keys, refused with 78.

Millwright's unit also still loads each of its factories' layers, which the
previous release's upgrade check expects; that is dropped in the next
release.

Every factory's `instance.env` sets what tehas requires of an instance:
`TEHAS_REPO`, `TEHAS_ALLOWED_LABELERS`,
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
model that a factory, millwright, the workshop or Obeya
runs on when no server of its pool takes it. A change reaches a
factory with `sudo industry factory create <project>` and the gateway with
`sudo systemctl restart industry-gateway`.

A model server that takes pictures can be told which hosts it may fetch them
from. For vLLM, name them with `--allowed-media-domains` and set
`VLLM_MEDIA_URL_ALLOW_REDIRECTS=0` in its environment. Only a call that links
to a picture needs its host there; a cycle sends the picture itself.

The gateway keeps up to 1536 connections open at once, 384 of them from one
address: a factory's machine, the workshop's container, or the host itself,
which is where the calls of every person with a key come from. That is room
for the 64 cycles a factory may have, with six streams each. The unit asks for
the descriptors this needs with `LimitNOFILE=8192`. With a lower limit it
takes fewer connections, and half of them at most for one address: about 190
and 95 with two model servers at systemd's default of 1024, which a gateway
started by hand or by an older unit has. A factory with more than about 23
cycles of four streams then has calls refused, so give such a gateway more
descriptors. It never takes fewer than 16. When it takes fewer than 1536, it
says so once at its start, with both numbers and the descriptors it has.

A caller past a limit reads a 503, or finds its connection closed with no
answer, and may send its request again; `journalctl -u industry-gateway` names
the address, at most once a minute. A connection kept open with no request for
150 seconds is closed. So is one whose caller does not read its answer, after
a few minutes.

A product whose gates need a tool the sandbox image lacks puts it in
`factories/<project>/sandbox.Dockerfile`, which tehas builds on top of its
image (tehas `host/docs/new-project.md`). `create` and `upgrade` push it into
the instance with the other files, mode 600. It is the only file of its build
that reaches the machine, so a `COPY` of a file beside it finds nothing.

`industry factory add`, `factory set`, `pool set`, `plugin enable`,
`plugin update` and `plugin disable` write into a settings checkout. Commit
the change there and open a pull request on the settings repository.

### The adapter upstream's client files

This is building: the path is still being built, it is asked for by the
pair in the factory's `factory.toml`, everything else keeps the App key,
and a factory that has to work names neither. The vendored
v2.1.0 kit lists `adapter-upstream`, so what is written below
happens to a factory that asked: a create or an upgrade of a factory on
the path pushes the client files and writes the four lines. A factory on
the adapter upstream's path (the word listed, the
factory's release tehas v2.2.0 or later, the first that runs on it in
the machine industry makes,
and the factory's `factory.toml` naming its client pair; a
factory on tehas 2.0 stays on the App key path, one on 2.1 that names the
pair is refused, and every factory that names neither part of the pair
keeps the App key, then and after it)
reaches the gateway's
adapter listener with mutual TLS, and needs a client certificate and its
key. The operator makes them and keeps them on the industry host; industry
makes none and holds no CA:

```toml
# factories/acme-web/factory.toml
adapter_spki = ["<sha256 of the certificate's key, 64 lower case hex digits>"]
adapter_client_cert = "/etc/industry/upstream/acme-web/client.pem"
adapter_client_key = "/etc/industry/upstream/acme-web/client.key"
```

Before `create` or `upgrade` touches anything, industry reads both files
and checks them: each setting is set to an absolute path, each file is
a regular file (a link is not one), the key file gives its group and
others no permission at all (`chmod 600`), the certificate reads as PEM and the sha256 of its
key is one of the factory's `adapter_spki` pins, and the key file holds a
key section labelled as one of the three names the adapter host reads:
PKCS#8, SEC1 and PKCS#1, the labels `PRIVATE KEY`, `EC PRIVATE KEY` and
`RSA PRIVATE KEY`. Any other label, an encrypted one, an OpenSSH one and
a DSA one among them, is refused. Only the labels are read: the key is
never decoded. Each read stops one byte past the bound the adapter host
reads that file at, 16384 bytes for the key and 65536 for the
certificate, and a longer file is refused naming the bound too; a file
of exactly the bound is taken. A refusal stops the command with 78,
naming the setting and the path, never a byte of either file.

Who reads the two files depends on the command:

| The command | Reads as | Takes files of |
| --- | --- | --- |
| `sudo industry factory create <project>` and `upgrade`, without `--repo` | `industry` | any owner, when `industry` can read them |
| the same commands run as root with `--repo` | root | root or `industry` |

One layout serves both: the two files are the user `industry`'s, in
folders that are root's. Make the folders and place the files, from the
folder that holds them:

```
sudo install -d -o root -g root -m 755 /etc/industry/upstream /etc/industry/upstream/<factory>
sudo install -o industry -g industry -m 600 client.pem client.key /etc/industry/upstream/<factory>/
```

Where the files are already there as root's, in folders that were always
root's, change them in place, the key's mode first:

```
sudo chmod 600 /etc/industry/upstream/<factory>/client.key
sudo chown industry:industry /etc/industry/upstream/<factory>/client.pem /etc/industry/upstream/<factory>/client.key
sudo chmod 755 /etc/industry/upstream /etc/industry/upstream/<factory>
```

Do not do that in a folder that another user ever owned or could write:
`chmod` and `chown` follow a link that somebody left there, and would
change the file it points at. Move such a folder away, and make it anew
with the two `install` commands above, from your own copies of the files
and not from that folder.

An older layout, with files that only root can read, still works for a
command run as root with `--repo`, and for that one alone: without
`--repo` the command stops with 78 and "permission denied" before it
touches anything. Keep the folders root's: who owns a folder can put
another file in the place of yours, so a run as root refuses a folder that
is `industry`'s.

When the command runs as root (with an explicit `--repo`), the two files
sit under the factory's own folder,
`/etc/industry/upstream/<factory>/`, the one the example above uses: the
open walks the path one part at a time from `/`, follows no link, and
takes the file only when the path stays under that folder, every folder
on the way, `/` included, is owned by root, the file is owned by root or
by the user `industry`, and none of them is writable by group or others.
The file must be root's where `/etc/passwd` cannot be read, does not name
the user `industry`, or gives it the uid or the group 0. A file of a third
user is refused, naming its owner and the owners that are taken. The path
is held to that folder by its own text, split on `/` and normalised
nowhere: the value must begin `/`, and after it every part must be UTF-8
text and plain (not empty, not `.` nor `..`), so a
path outside the folder, one holding a `.` or a `..` part, one holding
a doubled slash, and one ending in a slash or in `/.` are each refused
before anything opens, naming the setting, the value as written and the
expected folder; nothing of the filesystem is touched before that
refusal, so it answers the same whether such a path is missing, a
folder or a link. The walk opens each folder with no link followed and
refuses one that is not root's, or that its group or others can write,
before it opens anything below it; a link found on the way is refused
by name, and a fifo, a device, a socket or a folder put in the file's
place is refused as not a regular file before it opens. A refusal stops
the command with 78 and never names a byte of either file. A process that
is not root, which is every test and the settings check run by a user,
walks the path the same way, one part at a time from `/` with no link
followed, so a link anywhere on the way is refused by name with the same
words: the part that is a link is named. The two rules that answer only
for root stay root's: the folder rule above, and the rule of who owns
the file and every folder on the way, and who can write them. A
process that is not root has no owner rule, and none is added: it reads
files under folders of its own, and keeps the checks of the paragraph
above. The paths
the files go to on the machine hold the backend's user, and a user that
would make a path the factory refuses stops the command with 78 too.

The bytes checked are the bytes pushed. An upgrade reads and checks the
files again in its install, after `tehas update`, and that read's bytes are
the ones pushed: a file changed between the reads is pushed as it is then,
and one that fails its check then stops the upgrade with its error, the
factory left drained. A key file that is not UTF-8 text is refused, naming
the setting and the path. The install writes the certificate to a new file
in its own directory, which only its owner reads, and pushes it from there.
The key goes from memory through a pipe: no file of the host's temporary
folder holds it. Both are written as root to a directory of root's alone:

| On the factory's machine | Owner | Mode | Who can read it |
| --- | --- | --- | --- |
| `/etc/tehas/upstream/<user>/` | root:root | 0700 | root |
| `/etc/tehas/upstream/<user>/client.pem` | root:root | 0644 | root (the directory) |
| `/etc/tehas/upstream/<user>/client.key` | root:root | 0600 | root |

`/etc/tehas` and `/etc/tehas/upstream` must be root's and written by root
alone. The install makes each, root's and 0755, when it is not there, and
stops when one is there and is not a directory of root's that only root
can write: it changes the owner and mode of no directory it did not make,
so fix such a directory by hand, then run the command again.

The factory's user cannot read either: the factory's units are to read them
as systemd credentials (tehas-app/tehas-factory#4677). `instance.env` names the two paths in
`TEHAS_ADAPTER_UPSTREAM_CERT` and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`, beside
`TEHAS_ADAPTER_UPSTREAM` and `TEHAS_ADAPTER_UPSTREAM_SPKI`, and the same
four values go to `bootstrap.sh root` from a checkout, or to the release's
installer, as `--upstream`, `--upstream-spki`, `--upstream-cert` and
`--upstream-cert-key`. From a release the files are pushed before the
installer runs, since it refuses a credential file that is not there; from
a checkout they are pushed before `bootstrap.sh root`. Before the push,
root copies the directory aside to `/etc/tehas/upstream-kept`, and puts it
back when the installer or the apply fails; with nothing there before, the
files pushed are removed. With the word listed, a create or an upgrade
whose release does not take the upstream removes both files, as root, if
they are there, and does so for a factory never on the path too: it checks
or makes `/etc/tehas` and `/etc/tehas/upstream` as above, so one that is
not root's or that its group or others can write stops the command, and
makes `/etc/tehas/upstream/<user>` root's with mode 0700.

With the word listed, every upgrade from a release runs the root step,
below, and only after this run's own `tehas update` of the tag exited 0:
a resumed upgrade runs that update again first, and an upgrade whose own
update failed stops there, drained and named by the update, running no
step of the release. A create always runs the release's installer, and
then the root step too for a factory on the path, and for every factory of
tehas v2.2.0-alpha.9 or later, which reaches the code host through its adapter
host alone. Off the path take v2.2.0-alpha.16 or later: it is the first
whose root step also writes the drop ins that lead the factory's units to
that host, and an earlier one leaves them out, so its factory starts
nothing. What `~/tehas/current` points at decides nothing of what root
runs: the link is under the factory's own home, and the update its tehas
runs tells only when root runs the checked step. Nothing a login user
can write decides what root runs. This holds whether the factory is on
the path, moves onto it, changes its address, pins or client paths,
leaves it, or was never on it. With the word listed `factory upgrade
--no-drain` is refused with 64 before anything is asked or touched, since
it runs `tehas update` alone and so no root step: run the upgrade without
`--no-drain`, which drains and undrains on its own. On the path a
create puts on the client files, runs the installer with the four
options, then writes the new four lines. Off the path
it runs the installer plain, then pushes `instance.env` with none
of the four lines, then removes the client files if they are there. The
root step of a create, where it has one, comes after these and before
`tehas setup`: the part looks for the instance, which is not there before
the push. The factory user's systemd manager is restarted after it when
it runs without the group of the factory's instance, which the step puts
the user in and which alone may reach the adapter host. A create that is
run again finds the group there and restarts nothing. That restart would
end the cycles that run. An upgrade drains the factory first. A create that
will need it, on a machine whose instance is there, stops before it touches
the machine unless the factory is drained and no cycle runs. For a poll of the
drained factory that still runs it waits ten minutes at most, as `factory stop`
does. When it stops for a factory that is not drained, it says to drain it with
`sudo industry factory drain <project>`, which waits for its cycles, create it,
then undrain it with `sudo industry factory undrain <project>`. A factory held
by a limit a person set until cleared, or by one in a state industry does not
know, is never drained by the create: it stops as `factory drain` does, and the
limit stays. A create that restarts nothing, and a machine with no instance yet,
are not asked about a drain. A machine that is stopped cannot say whether its
factory is drained, so the create starts it and asks then, before it installs
anything. After `sudo industry factory stop` the drain still stands and the
create goes on. After `incus stop` with no drain it stops there and says that
the machine runs now, and its factory with it: drain it, create it and undrain
it, as above.
`factory upgrade --no-drain` runs no root step, and so restarts no manager. An upgrade from a release
runs in this order:

1. The push before `tehas update` carries the four lines the factory's
   `instance.env` holds now, unchanged, so the units it runs keep agreeing
   with them. A factory not on the path gets none. These lines are read
   for this push alone: whether root runs the root step is never decided
   by that file, which the factory's user can write.
2. `tehas update`.
3. The client files, kept aside first as above.
4. The root step, below, then a restart of the factory user's systemd
   manager when it runs without the group of the factory's instance: on
   the path, and off it from tehas v2.2.0-alpha.9 on.
5. The new four lines in `instance.env`, or none when the factory leaves
   the path.
6. The install's check and restart, as before.

`tehas update` runs as the factory's user and does not render the unit
root owns, so the root step does. On this route industry downloads the
release of the tag the machine will follow, as `factory create` does,
and checks its tarball's sha256 and signature against the vendored
tehas key before the bump and the drain, so a refused release leaves
the factory running and undrained; the install after `tehas update`
works from those bytes and downloads no release of its own. An upgrade
from a checkout asks its App logins in its install, as it did before
these pre-bump asks existed.
Root makes a fresh directory with `mktemp` under `/root`, checks that it
is root's with mode 0700 and that `/root` and `/` are root's and written
by root alone, takes the tarball into it as root's, unpacks it there with
`tar --no-same-owner` after refusing any entry outside `tehas-<tag>/` or with
`..`, and runs that release's `bootstrap.sh plugins <user>`, each argument
its own. On the path the call is given `--upstream`, `--upstream-spki`,
`--upstream-cert` and `--upstream-cert-key`, and a factory off the path at
a release that takes the upstream is given `--upstream direct`. A
2.1 release before v2.1.0-beta.3 refuses those options with 64, so a
factory off the path at one, whether it leaves the path or was never on
it, gets the plain `bootstrap.sh plugins <user>`. A 2.0 release has no
`plugins` part, so a move to one runs no root step: the units, users and
folders the part of a 2.1 release made stay on the machine, 2.0 reads
none of them, and a later move to 2.1 takes them up again. With the word
closed there is no root step. When `mktemp` answers with something other than a
directory its template makes, the step stops before anything is pushed,
and root removes any directory of the template's shape the answer names.
The directory is removed whether the step succeeds or not. A failed step
puts the previous client files back, leaves `instance.env`'s previous four
lines and stops the command with the step's error, an upgrade leaving the
factory drained. When only the directory's removal fails, after a plugins
call that succeeded, the error says too that the root's unit keeps what
the new release rendered. A factory that leaves the path has its client files
removed only after the step. A step that fails after the root step
succeeded, and before `tehas setup` has taken the new files, puts back the
client files and the lines too, but the root's unit keeps what the new
release rendered, and the error says so. Once setup has taken them, the
kept copies are dropped, so a later failure (the slice check, or starting
the units and the router) leaves the new client files and lines in place,
beside the unit the new release rendered, and the error says so too. In
both cases run the command again, which puts it right. An upgrade runs
no installer of the release: what root runs of it is the root step,
working from the tarball this run fetched and checked before its bump
and drain, and pushed into its work directory under root's own home.

No 2.1 release of tehas runs behind the gateway in the machine industry makes.
Before a factory goes to one, take its settings out, in this order:

- If the factory runs behind the gateway: take `adapter_client_cert` and
  `adapter_client_key` out, commit that, run the upgrade, and only then take
  `adapter_spki` out and commit that. Until the upgrade the factory reaches the
  code host with that key.
- If it does not: take all three out in one commit.

"Taking a factory off the gateway" has the steps, and says how to see which.

`factory create` and `factory upgrade` stop with 78 for such a tag while one of
the first two is named, before they touch anything. A 2.0 release has no way through the gateway either: an upgrade
that takes a factory from a later release down to one stops the same way. A
factory that runs a 2.0 release already is moved within 2.0 with the settings
named.

When the two settings stop being named, the factory's next upgrade brings
it whole back from the path: the App key is pushed again, where the
install gives it, before `tehas update` reads the machine on the App key
path, and is given to setup; the four lines and the client's files are
gone, and the plugins call runs once with the direct upstream and the
factory's repository, so the adapter host's unit names no upstream. From
tehas v2.2.0-alpha.16 on the factory keeps its drop ins and socket file,
since its calls go through that host with an upstream or without; an
older release takes them out. A factory that still runs tehas
v2.1.0-rc.1 or older needs one thing more: that release does its own update
and asks the code host to write commit statuses, which an App made by industry's
setup may not do. For this one upgrade give the App `Commit statuses: Read
and write` and accept it on the installation, or destroy the factory and
create it again. Nothing of the path is taken
away from a factory that never asked: its App key stays, and no line,
file or setting of the path reaches its machine. The plugins call is the
one step of the path that does run there: from a release that takes the
upstream it goes with the direct word and the factory's repository, and
it carries no pin, client file or upstream line of the path with it.

To rotate a client certificate: add the new key's pin to `adapter_spki` beside
the old one (at most two) and wait for the settings pull. Then point the two
settings at the new files, which belong to `industry`, the key with mode 600,
wait for the pull, push the factory again, and drop the old pin. The gateway
takes a changed `adapter_spki` a few seconds after each pull that ends well,
with no restart. While it cannot read the settings it keeps the pins it read
last and tries again every ten seconds; `journalctl -u industry-gateway` says
so once, with the reason, and once more when it is over. To push the factory,
run `sudo industry factory upgrade <project>` when its tag moves. At the tag it
runs an upgrade pushes nothing once its install is on record as done, so drain
it, wait until no cycle runs, run `sudo industry factory create <project>`, then
undrain it. Industry does not push the files again on its own when they change.

### Taking a factory off the gateway

A factory leaves the gateway for the app's key in this order. Its three
settings are `adapter_client_cert`, `adapter_client_key` and `adapter_spki`.

1. Take `adapter_client_cert` and `adapter_client_key` out of its
   `factory.toml`, commit that, and wait for a settings pull that ends well.
   One comes every five minutes: `journalctl -u industry-pull`. Leave
   `adapter_spki` for step 3: until step 2 is done the factory still reaches
   the code host with that key.
2. Bring the factory onto the app's key. When its tag moves, `sudo industry
   factory upgrade <project>` does it. At the tag it runs, an upgrade does
   nothing once its install is on record as done: drain it with `sudo industry
   factory drain <project>`, wait until no cycle runs, run `sudo industry
   factory create <project>`, and undrain it with `sudo industry factory
   undrain <project>`. Do not leave out the drain: create does not always stop
   for a factory at work.
3. Take `adapter_spki` out too and wait for one more pull that ends well. A few
   seconds later the gateway no longer takes the old key for a new request. A
   request that it forwarded already runs to its end. Look at `journalctl -u
   industry-gateway`: where its last line on the settings says that the
   factories' pins stay, the gateway could not read them. See "The gateway
   cannot read the settings" below.

To be sure at once that the old key is out, do this in this order:

1. See that the settings are right and that a pull ended well: `systemctl
   status industry-pull.service` shows no failure. This has to print nothing:

   ```
   sudo grep -rn <old pin> /var/lib/industry/settings/factories /etc/industry/adapter/rows.json
   ```

2. Run `sudo systemctl restart industry-gateway`. The gateway reads the
   settings when it starts. The restart ends the requests that are open. Do not
   do it while the settings do not load: the gateway then does not start, and
   every factory and every model call waits until they do.
3. The command's own result does not say whether the gateway started. Look for
   a new line `adapter listener: <name> on <address>` in `journalctl -u
   industry-gateway`.
4. Whoever still has the old pair can prove it:

   ```
   sudo curl -k --cert <old client.pem> --key <old client.key> https://<that address>/
   ```

   `access denied` says that the key is out. Any HTTP status says that it is
   still taken. No connection proves nothing.

A factory that does not run behind the gateway yet has nothing to lose: take
all three out in one commit.

To see which factory goes through the gateway, read
`/var/lib/industry/state/gateway/adapter.jsonl`. The gateway writes a line there
for each request, with the time and the project in `factory`. A factory with no
new line while it works does not go through the gateway.

If all three are out already and the factory was neither upgraded nor created
since, it still goes through the gateway. Do step 2 before you upgrade industry
to v2.2.2 or later: that upgrade cuts the factory off from the code host. It
says so once it has, and step 2 then brings the factory back.

The two files stay in `/etc/industry/upstream/<project>/`. Industry never
changes or deletes a file there; `sudo industry doctor` names each folder no
setting names. Remove the files yourself when you need them no more. Before
you take the host back to a release before v2.2.2, move them to a safe place:
an older release can replace or delete them. `sudo industry upgrade` names the
folders and the command. For a factory on tehas v2.2 or later without an app of
its own, that way back stops before it changes anything, until the folder is
moved away, in two cases: `adapter_spki` still names the key of the files, on
which a release from v2.2.0-alpha.10 on would fail its check; or `adapter_spki`
is still set and the key cannot be read, since the older release can write over
the files.

To keep a factory behind the gateway, change its key instead, as above.

### The gateway cannot read the settings

The gateway reads the settings as the user `industry`. That user has to be able
to read each file and folder of the checkout, and the certificates that
`industry.toml` names in `adapter_cert` and `adapter_cert_next`. Root can close
one of them, for example by a `sudo git` in the checkout or a copy made with
umask 077. Root still reads the settings then, but the gateway does not, and a
key you took out of them is still taken.

You see it in two places. `industry-pull.service` fails at each run, since its
last step reads the settings as `industry` too: `journalctl -u industry-pull`
names the file. `journalctl -u industry-gateway` says once that the factories'
pins stay, with the reason.

It takes root on the host to mend it. These list what `industry` cannot read.
Run them from `/`, since `find` also needs to read the folder it starts in:

```
cd /
sudo -u industry test -x /var/lib/industry/settings || echo "industry cannot get to the checkout"
sudo -u industry find /var/lib/industry/settings ! -readable
```

Where `industry` cannot get to the checkout, a folder above it may be closed:
`namei -l /var/lib/industry/settings` shows the owner and mode of each. Open
that folder first. The `chown` below does not reach it.

Then give the checkout back with `sudo chown -R industry:industry
/var/lib/industry/settings`, and where a file is still listed, let its owner
read it with `chmod u+r` (`u+rx` for a folder). Try a certificate outside the
checkout with `sudo -u industry cat <file> > /dev/null`. The gateway reads the
settings again within some fifteen seconds and says so. If you cannot mend it
now, do not restart the gateway: it does not start on settings it cannot read.

The gateway also looks into `/etc/industry/adapter`. Each settings pull sets
that folder back to root's, mode 0755, and touches no file in it. A key you
keep there needs a mode of its own that closes it. Where the gateway cannot
look into the folder, for example because `/etc/industry` above it is closed,
its journal says that the rows file cannot be looked at. Until it can, a key
that left the settings is refused and a new one waits.

## Upgrading Incus

Industry needs Incus 7.7 or newer, and 7.8 or newer is advised.
`incus --version` says which one a host has. With an older one `industry init` stops, `industry doctor` names it, and
`industry factory archive`, its timer, and `industry factory upgrade` of a
factory whose history is copied stop before they copy anything. Upgrade Incus
before industry.

On Debian 12 and 13 and Ubuntu 22.04, 24.04 and 26.04 the newest comes from
Zabbly's stable packages, which `init` sets up on a host without Incus:

```
P=<project>
sudo systemctl stop industry-loop.service industry-archive@$P.timer &&
sudo industry factory drain $P &&
sudo industry factory stop $P &&
sudo apt-get update &&
sudo apt-get install --only-upgrade incus &&
sudo industry factory start $P &&
sudo industry factory undrain $P &&
sudo systemctl start industry-loop.service industry-archive@$P.timer
```

If a step fails, the steps after it do not run, and the factory stays stopped.
Run the lines after the two `apt-get` lines by hand then, the last one above
all: it starts the loop and the timer again.

Do this only while no command of industry runs: the upgrade cuts every command
that works in a machine at that moment, an upgrade, a create or an archive of a
factory among them. With more than one factory, do the steps before and after
the two `apt-get` lines for each. Where you do not use the archive timer, leave
its name out of the last line. apt names the packages and asks once. Incus
itself is away for a few seconds and comes back by itself; the host needs no
restart. There is no way back: an older Incus does not start on what a newer
one has stored.

A command that was cut is run again. `industry factory upgrade` leaves the
factory drained and says where it stopped, and the same command goes on from
there. An archive keeps its cursor, and the next run copies those cycles again.

Ctrl-C ends a factory command and its work, as a `kill` of the command does.
A create or an upgrade first puts back, or finishes, what must not stay half
done (the factory's files that it had pushed, the timers of an upgrade), so the
end can take up to 15 minutes, and the command waits for it. A create that is
cut once `tehas setup` has begun leaves its timers as they are, and says how to
see them. Any other factory
command is cut where it stands and nothing is put back: after a `drain`
the factory may stand drained, and `sudo industry factory undrain <project>`
lets it go on. After a `stop` it is still drained and its machine may be
stopped: `sudo industry factory start <project>`, then `sudo industry factory
undrain <project>`, lets it go on. A work that has not
ended by then is killed, and the command says that what it had begun may not
be put back. A second Ctrl-C ends only the wait: the command names the systemd
unit, in which the work is still ending. Where the work cannot be ended, the
command says so and names the unit it goes on in. A terminal that is lost, as
when an ssh connection closes, ends only the command: the work goes on in its
unit, `systemctl list-units 'industry-factory-*'` shows it, and
`journalctl -t industry-factory` says how a create, drain, undrain or upgrade
ended.

A second create or upgrade of the same factory does not start while the first
runs: it changes nothing, names the unit of the first and exits 75. A `drain` or
an `undrain` is refused in the same way, also through the chat's gate. While one
of these two begins, a create or an upgrade exits 75 too: run it again. The lock
is a file of `/run/industry-factory`, free again when the work ends in any way:
there is nothing to delete. To end the first where the unit it names begins with
`industry-factory-`, `sudo systemctl stop <unit>`, and run the command again. Do
not stop a unit of another name, which may be a person's login: wait and run the
command again. `sudo industry secrets renew`, and a `sudo industry init` that
makes a factory's MCP key, hold the lock for a moment too. Where no unit is
named, `sudo fuser -v /run/industry-factory/<project>.lock` shows the process.
`destroy`, `stop` and the other factory commands do not take the lock: do not
run them on a factory while it is created or upgraded.

A `tehas setup` at work holds a lock on `/home` in the factory's machine; the
factory's own user can hold it too, and a create or upgrade is refused as long
as it is held.

That repository has no Incus for Ubuntu 25.10: move the host to 26.04 first.

When `incus --version` still says an older one, the host takes Incus from its
distribution or from Zabbly's `lts` packages. Add Zabbly's stable repository
as https://github.com/zabbly/incus says under "Stable repository", and run
the steps again. On any other system take Incus from the system's own packages, or
as https://linuxcontainers.org/incus/docs/main/installing/ says for it.

## Upgrading industry

A host that runs 2.0 or 2.1 goes to v2.2.3 first. From 2.2 a host with a workshop
goes to the newest 2.3, and from there to this release: on 2.2 the upgrade to this
release stops before it changes anything and names the command. For the step to v2.2.3
follow "From an older release" on the page of
[v2.2.3](https://github.com/tehas-app/tehas-industry/releases/tag/v2.2.3) from its
first step, and do not run `industry upgrade` before it: without a version that
command takes the newest stable release, which can be a later one than v2.2.3.

An upgrade starts from 1.0.x: `docs/upgrade-2.0.md` is the guide from 1.0.x
to 2.0, with the order to run it in. A host on an older release moves to the
newest 1.0.x first. Industry is upgraded before the factories behind it, as
"Factories" above says.

`sudo industry upgrade [--version vX.Y.Z]`, when a person runs it. It stops
before it downloads or changes anything where a timer that it needs is enabled
and does not run, and names the command that starts it. It checks the release's
signature, refuses a downgrade without `--force` and a release that refuses the
current settings, keeps the programs and the workshop's skills as `.prev`, puts
the release's in place, writes the units, restarts them and
checks them, and puts `.prev` back when the check fails. The release's
programs are the ones this program knows and every other `industry-*` program
the release carries (not `industry-fleet`, a laptop's program that releases
before 2.4 carry, nor the stub `industry-wizard`), so a program a release adds is put in place by the first upgrade to it. A program or the
skills the host did not have before are taken away again. On the way back to an
older release, a program that release does not have is left out, and taken off
the host once the check has passed, or, where the upgrade stopped the workshop
("The workshop on the way back to 2.2"), once that release's `workshop create`
has ended. It moves to no
release older than v1.0.0, back or forward. 2.1 does not read the table
`[adapter]`, which 2.2 writes for the app: before the way back rename it to
`[github]` in `industry.toml` and in each `factories/<project>/factory.toml`
that has it, taking out an old `[github]` table that still stands beside it,
merge, and wait for the settings pull. 2.2 and later read `[github]` too, so the
host goes on as it is until then. A way back asked for before that names each such
file and changes nothing. On the way back to 2.1, 2.1's own
`workshop create` installs `gh` in the workshop's container again, and its
workshop writes the agent's login anew. A release before 2.2 reads the
adapter's app's key, client id and client secret under the old names
alone (`INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID`,
`INDUSTRY_GITHUB_CLIENT_SECRET`). On the way back to one, before anything
else changes, the upgrade writes each one `industry.env` sets under its
new name (`INDUSTRY_ADAPTER_...`) under the old name too, with the value
2.2 acts with, and says each name it wrote, never a value. Where it cannot
write them, it stops with nothing changed and names the steps: each old
name set again with `sudo industry secrets set`, the value on standard
input, as "The app's key from 2.1" below shows for the key. Back on 2.2 the old names may stay:
the new names win. It never touches a factory. When
the workshop's container is there, it then runs `workshop create`, which gives the workshop the new
programs and skills; when that fails, run `sudo industry workshop create` by hand.
The same command tells the gateway the certificates of the container. A
container that you delete and do not make again loses them at the next
pull of the settings that succeeds (`industry-pull.timer`, every five
minutes). While the pulls fail they stay good: see
`journalctl -u industry-pull`.

`workshop create`, `annex apply`, `industry upgrade` and `secrets unset` of a
secret the workshop may have change its container one at a time. One that meets
another ends with 1, before it changes anything, and names the command and the
process that is at work. Run it again when the first has ended. An `annex
apply` has the container for all of its run, a long download too, since it
writes the keys it read at its start. The lock is
`/run/industry-workshop.lock`, free again when the run ends in any way: there
is nothing to delete. Changes of the secrets' files wait for each other, up to a
minute; the setup of an app waits until its turn comes.

`industry init` takes the same lock while it writes Caddy's names, on a host
that has names, so that they go by who answers people when the run at work has
ended. It waits for that run, 30 minutes at most, and says for which one. After
that it ends with 1, and has not started the host's units yet: run it again when
that run has ended. `init --units-only` does so only where it writes the names, on
a host without a workshop ("How Caddy names a visitor").

One `industry upgrade` runs at a time. A second one, to whatever version, ends
with 1 before it changes anything, and names the process of the first. The
locks are `/run/industry-upgrade.lock` and `/run/industry-upgrade-folder.lock`,
free again when the first has ended in any way, and there is nothing to delete
here either. Where the new release's program finishes the upgrade, a second one
is refused until that program has ended too. The program of 2.2 and of the
first alphas of 2.3 knows no such lock: when the upgrade that started it is
killed, it goes on and nothing refuses a second one, so start none until `pgrep
-af 'upgrade --continue'` prints nothing. A 2.2 release takes neither, so start
no upgrade with the program of 2.2 while another is at work.

The `workshop create` that an upgrade starts takes the lock itself, right after
the upgrade lets go of it. When another run gets in between, that create waits
for it, says for which one, and goes on with the secrets as they are then. It
waits 30 minutes at most, as long as one step of a run may take. After that the
upgrade ends with an error: the host has the new release and the container may
not, and `sudo industry workshop create` brings it up to date.

A 2.2 release takes no such lock. On a way back to one, the upgrade keeps the
lock until that release's `workshop create` has ended. An upgrade that is
killed or runs out of its time before that lets go of the lock, and the
`workshop create` it started may go on without one and write a key that is
unset meanwhile. Run `sudo systemctl stop industry-upgrade-workshop.service`
first, and only then a `secrets unset` or anything else named here. During an
upgrade from 2.2 run no `workshop create`, `annex apply` or `secrets unset` of
2.2 beside it, and after a way back to 2.2 none beside another. A command that
industry prints for you to run by hand in the container takes no lock either:
run it while none of these is at work.

`workshop create`, `annex apply`, `secrets unset` of such a secret, `industry
upgrade`, and `industry init` on a host with names end with 1 when `/run` on the
host is full, since the locks are files there.

2.1 does not use the adapter hosts of 2.2 (`industry-adapter@<row>.service`,
on the host and in the workshop's container), and knows nothing of them. On
the way back to 2.1 the program of 2.2 that runs the upgrade stops and
disables them: those on the host once 2.1's units have passed the check, and
those in the container once 2.1's own `workshop create` has taken it. A way
back that fails its check puts 2.2 back with its adapter hosts running.
Their unit files, certificates and rows stay, so the way up to 2.2 again
starts them. When one does not stop, when the container's `workshop create`
fails, or when the upgrade cannot tell whether the container is there, the
upgrade ends with an error that names each one left and the command that
stops it. When the container's own rows cannot be read, the workshop's rows
in the host's rows file name its adapter hosts; when those name none, the
error gives the command below that stops every one in the container. A
host that went back to 2.1 before v2.2.0-beta.5 still runs them: stop them by hand, on the host

```sh
for u in /etc/systemd/system/industry-adapter@*.service; do
  [ -f "$u" ] && sudo systemctl disable --now "$(basename "$u")"
done
```

and in the workshop's container

```sh
sudo incus exec workshop -- sh -c 'for u in /etc/systemd/system/industry-adapter@*.service; do [ -f "$u" ] && systemctl disable --now "$(basename "$u")"; done'
```

On a host whose workshop lives in an Incus project, put `--project <name>`
after `incus`, as the upgrade's own error does.

The check needs api.github.com and github.com reachable from a container
on the host's bridge, as `init` and `doctor` do: api.github.com for the
adapter's app, github.com for git. A host without them fails the check
and is put back on the version it had, which needs the same hosts, so its
units may not come back either. The upgrade says so before it puts the
host back, and names the hosts it cannot reach; when the bridge's traffic
out is dropped, that is both: "the check needs api.github.com and
github.com reachable from a container on the host's bridge, and they are
not". Open both, not one: a host that reaches only one is put back again.
Open first the host's firewall for the bridge's traffic out: with Docker on
the host, `systemctl status industry-forward` and `iptables -S
DOCKER-USER` ("Docker on the host"). Then run the upgrade again.

The check of an upgrade is run by the program already on the host, so an
upgrade from 2.1 is checked by 2.1's program, which asks a container on the
bridge only for https://github.com. A 2.1 host whose bridge reaches
github.com but not api.github.com passes that check and is upgraded, not
put back, and says nothing of api.github.com. Before you upgrade from 2.1,
open both from the bridge as above; after the upgrade, run `sudo industry
doctor`, which says "a container on the bridge cannot reach api.github.com"
while that host is still closed. From v2.2.0-beta.2 on, the check asks for
both and puts the host back without them, and its error names each host
the bridge cannot reach. An upgrade run by this release or a later one also
says the line quoted above.

When this program cannot read the settings and the release's own check
passes on them, as when a release renames a setting, this program hands
the rest of the upgrade to the release's program it checked and ran for
the check (`industry upgrade --continue vX.Y.Z`, the version the host
ran, which nobody runs by hand: it is refused anywhere but the upgrade's
work folder). That program reads the settings and does the rest, with the
same rollback. The release it puts back cannot read those settings, so
after a failed check its units do not come back: put the settings
checkout back to what that release read and run `sudo industry init
--units-only`, or fix what failed and run the upgrade again. The
`--project` given to the upgrade is handed over with it.

Root runs the release's program only from `/var/lib/industry-upgrade`,
and only once it has seen that the program and every folder above it is
root's, is not a link, and is written by nobody else; otherwise the
upgrade stops with nothing changed. It reads the settings checkout, which
the `industry` user can change, only by copying it: into
`/var/lib/industry-upgrade/settings` for the rewrite and the release's
check, and, as every command root runs on the settings does, into a copy
it loads and takes away when it is done (`init --units-only` at its end
among them). The copy follows no symbolic link: a link anywhere in the
checkout, the checkout itself as a link, or a link in any folder on the
way to the settings that another than root can change (the folders
`settings_dir` names among them) stops the upgrade with its path and
nothing changed, and stops each other command root runs on the settings
before it acts on them. Put the file or the folder itself in its place;
for a link to a file or a folder outside the repository, copy what it
names into the repository and commit it, and keep a secret out of it
(`sudo industry secrets set` takes one). A file with a second name (a
hard link) stops it too: put a copy of the file in its place. The rewrite is written back
through the folders as the copy opened them, so a folder or a file put
in another's place since the copy stops the write with nothing written.
A written-back file keeps the owner and the group of the file it
replaces, and loses the write bit of its group and of others. `industry
settings check` and `cargo xtask config-check` copy the settings they are
given the same way; run as root, `industry settings check` copies them
into `/var/lib/industry-upgrade`. The
release's program has at most
4 hours to finish what it was handed. When it is ended at that bound,
the host may be half swapped: some programs in `/usr/local/bin` may be
the new release's and others the old one's, with the programs before kept
as `.prev`, and the units may be stopped. To finish, wait for
`industry-upgrade-workshop.service` or stop it if it is still running,
then run `sudo industry upgrade --version vX.Y.Z --force` with the same
version, which finishes the upgrade from whichever program is in place,
and `sudo industry doctor` to see what runs.

An upgrade that is cut (Ctrl-C, a lost connection, a restart of the host)
goes on when you run the same command again. Where the new `industry` was
already in place, it is that program that goes on. From 2.2.3 on an
upgrade writes `/var/lib/industry-upgrade/cut` before it replaces the first
program, and takes the file away once its check has passed or the release
before is back whole. On a way back from 2.3 to 2.2 that stopped the workshop it
takes the file away once that release's `workshop create` has ended, well or
not. While the file stands no run writes over the `.prev`
copies, whatever version you ask for, so a check that fails puts the
release before the cut back. An upgrade that 2.2.1 or 2.2.2 began left no
such file: there 2.2.3 knows the cut by the release still unpacked in the
work folder, and writes the file itself. Until the upgrade is finished
`sudo industry doctor` names it, the programs still as before it and the
command, and ends with 1, and each adapter host
(`industry-adapter@<row>.service`) stays on the program it runs.

A cut upgrade is not known when the program in place is another build, or
when `industry.prev` was written or changed after the file, as by a restore
of the host from a backup. The upgrade then asks for `--force`, and with it
writes over the `.prev` copies: copy them away first if you want the
release before. Where only `industry.prev` was changed and another program
is still the old one, `sudo industry doctor` says that the upgrade may not
have finished, and ends with 1. Where another build of the same version is put in
by hand after a cut, doctor says `all is well`. A way back to 2.2.2 that is cut needs `--force` as well and
writes over them, since that release knows nothing of the file. An upgrade
that v2.4.0-alpha.5 or an older release began writes each program straight to its
place: when the power goes as it does so, or shortly after, `industry` itself can be
left empty, and does not run. `sudo cp -p /usr/local/bin/industry.prev /usr/local/bin/industry`,
then the upgrade again. Without `-p` the file keeps the mode that the cut left,
and still does not run.

A host that runs Obeya on 2.0, or whose settings still hold `[obeya]` or an
`obeya` line under `[workshop]`, takes those names out before the upgrade to
2.1 and writes them back in 2.1's names after it. With them in place the
upgrade is refused and nothing changes. "Obeya from 2.0" gives the steps.

### The app's key from 2.1

Industry 2.1 reads the app's key under `INDUSTRY_GITHUB_APP_KEY` alone.
2.2 and later read it under `INDUSTRY_ADAPTER_APP_KEY`, and under the old
name too, as they do with the client ID and the client secret of the table in
"The adapter's app". The old names are still read, each with a notice.
Rename them now: a later release ends them and says so one release ahead. The
upgrade renames no secret: a host from 2.1 keeps its key under the old
name and runs as before until you make the move below. While the key
stands under the old name, each run that reads it says this notice
once: the gateway in `journalctl -u industry-gateway`, a command such as
`sudo industry factory create` on the terminal, and the workshop in `sudo
incus exec workshop -- journalctl -u industry-workshop`:

```
variable `INDUSTRY_GITHUB_APP_KEY` is deprecated since 2.2: use `INDUSTRY_ADAPTER_APP_KEY`. The old name is still read; a later release ends that and says so one release ahead.
```

The move needs the app's key as a `.pem` file, called `app.pem` here. A
host whose app was made by `industry init` or `sudo industry github setup`
never had that file: setup stored the key it was sent, and industry has no
command that prints a secret. Without the file, make a new key: on the
app's page on GitHub, under "Private keys", "Generate a private key"
downloads a new `.pem` file. Then set the key under the new name, with
the unset of the old name after `&&`, so the old name goes only once the
new one is stored:

```
base64 -w0 app.pem | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY && sudo industry secrets unset INDUSTRY_GITHUB_APP_KEY
```

The key goes on standard input, never on the command line. A missing or
empty `app.pem` gives `set` an empty value, which it refuses, and the old
name stays. Each command restarts the gateway and the loop, which read
`industry.env`. With a workshop, the unset takes the copies under both names
out of the workshop's container and restarts the workshop: everyone is signed
out, and the workshop is down until `sudo industry workshop create` gives it
the key under the new name. So run that at once, as the next command. From
then on no part says the notice. Keep `app.pem` for the way back below.

With a new key, keep the old one on the app's page until the end of this part
says that it may go. Each factory on the app key's path holds a copy of its
own.
`sudo industry factory drain <project>`, then
`sudo industry factory create <project>`, then
`sudo industry factory undrain <project>` do not replace that copy: the create
stops, because the key on the machine differs, and the factory keeps the old
key. Nor does `sudo industry factory upgrade <project>` in every case: one that
moves the tag brings the new key only where the factory has `github-app.pem`
alone, as after a move from 2.1. Where it has `adapter-app.pem`, the upgrade
stops and the factory stays drained, and with `--no-drain` it brings no key. So
in every case put the new file there yourself first, for each such factory,
while it is drained, and only then run a create or an upgrade of it. A factory
behind the gateway needs none of this: `sudo industry factory create <project>`,
and an upgrade that moves it to another tag, take the key away there under both
its names. Where `sudo industry doctor` names a key file of such a factory, do
what its line says: drain the factory, run that create, and undrain it. No
command takes a key away that stands in `~/.config/tehas/industry-kept`: there
the line says what to look at before you remove that folder. A key that the
factory's own `instance.env` names in another place is yours to remove. A
factory with an app of its own that is not behind the gateway keeps its own key.
`<user>` is `user` under `[backend]` in `industry.toml`.
`<file>` is `github-app.pem` on tehas 2.1, whatever else stands there. On tehas
2.2 it is `adapter-app.pem`, or `github-app.pem` where the second command does
not show the first name. If `adapter-app.pem` stands there on tehas 2.1, put
the new file there too, with the same command: tehas 2.2 reads it after the
next upgrade. When it shows neither, the factory holds no key: leave it as it
is.

Type the third command whole. It replaces the key in the factory, and typed
short it empties the file or shows the key on the screen. If that happens, run
it again whole; do not undrain before the check is right.

```
sudo industry factory drain <project>
sudo incus exec <project> -- ls /home/<user>/.config/tehas
test -s app.pem && sudo incus exec <project> -- tee /home/<user>/.config/tehas/<file> < app.pem > /dev/null
sudo incus exec <project> -- rm -f /home/<user>/tehas/state/github/token /home/<user>/tehas/state/github/token.expires
sudo incus exec <project> -- runuser -l <user> -c '. ~/tehas/env.sh && tehas adapter check'
```

The check must say `installed here on` and the repository. On tehas 2.1 it is
`tehas github check`, which says that it reaches the repository. When the check
says anything else, leave the factory drained: see that `<file>` is the name
that the second command showed, put the file there again and repeat the check.
For up to an hour a factory may still use a token made with the old key, so its
first cycle does not prove the new one either.

The check says that a key works, not that it is the new one. So compare the
files before the undrain. Both commands must print the same long number, and
where the second shows two files, the one that counts is `adapter-app.pem` on
tehas 2.2 and `github-app.pem` on tehas 2.1:

```
sha256sum app.pem
sudo incus exec <project> -- runuser -l <user> -c 'sha256sum ~/.config/tehas/*-app.pem'
```

If the factory gets a new MCP key too, run its create after that and before the
undrain. At the end, undrain it:

```
sudo industry factory undrain <project>
```

Before you delete anything, see that `app.pem` is the new key:

```
openssl pkey -in app.pem -pubout -outform DER | openssl sha256 -binary | openssl base64
```

It prints the fingerprint that the app's page on GitHub shows beside the new
key. `47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=` is the fingerprint of
nothing: the file is empty or no key. Delete the old key on the app's page only
when three things are done: every factory has passed the check with the same
number, on a host with a workshop `sudo industry workshop create` has ended
well after the new key was set, and every other host that uses the same app has
the new key. Only the deletion ends the old key, and it cannot be undone.

`sudo industry doctor` takes the key under either name, so it says the
same before the move and after it: nothing of the key, and `all is well`
when the rest of the host is. It names the key only when neither name
holds it:

```
INDUSTRY_ADAPTER_APP_KEY is not set: printf '%s' "$VALUE" | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY
```

The notice, not the doctor, tells a key that still stands under the old
name.

A host that has moved the key goes back to 2.1 with no step of its own
first. Before anything else changes, the way back writes the key under
the old name, which 2.1 reads alone, with the value 2.2 acts with, and
says so on the terminal, never the value:

```
sudo industry upgrade --version <the 2.1 tag> --force
```

```
INDUSTRY_GITHUB_APP_KEY set in industry.env with the value of INDUSTRY_ADAPTER_APP_KEY: <the 2.1 tag> reads the old name alone
```

Where the old name held another value, the line says `replaced` in place
of `set`. The client ID and secret set under their new names are written
and said the same way. A host that has not moved the key, or whose old
name holds the same value, has nothing written and sees no such line.
Both names may stay set: 2.1 reads the old one, and 2.2 the new one,
with no notice, once the host runs 2.2 again. Where it cannot write
`industry.env`, the upgrade stops with nothing changed and names each
old name to set; with the `app.pem` of the move, or another new key from
the app's page, set the key and run the upgrade again:

```
base64 -w0 app.pem | sudo industry secrets set INDUSTRY_GITHUB_APP_KEY
```

### The millwright's memory on the way back

2.1 reads the memory as it stood at the first upgrade to 2.2. To give it what
was recorded on 2.2, do this once the industry is back on 2.1 and before you
use the millwright there. Do it while no `industry upgrade` or `workshop create`
runs.

```
sudo incus exec workshop -- systemctl stop industry-workshop.service
sudo incus exec workshop -- bash -c 'set -eu -o pipefail; cd /; from=/var/lib/industry-workshop-agent/memory; to=/home/millwright/.local/share/millwright; a() { runuser -u workshop-agent -- "$@"; }; m() { runuser -u millwright -- "$@"; }; no() { echo "$1: nothing changed" >&2; exit 1; }; a sh -c "cd $from && test -f memory.db && test ! -L memory.db" || no "no plain memory.db there"; a sh -c "cd $from && test ! -e memory.db-journal" || no "a write was cut, memory.db-journal stands there"; m sh -c "mkdir -p $to && cd $to && test ! -e memory.db.before && test ! -L memory.db.before" || no "memory.db.before stands already, or its folder cannot be made"; a cat $from/memory.db | m sh -c "cd $to && rm -f memory.db.new && umask 022 && cat > memory.db.new" || { m rm -f $to/memory.db.new; no "memory.db was not copied"; }; m sh -c "cd $to && if test -e memory.db-journal; then mv -T memory.db-journal memory.db.before-journal; fi && if test -e memory.db; then mv -T memory.db memory.db.before; fi && mv -T memory.db.new memory.db"'
sudo incus exec workshop -- systemctl start industry-workshop.service
```

Each file is copied by its own user. Where the command says `nothing changed`,
the memory is as it was: start the service all the same. With
`memory.db-journal` there, leave the memory as it is. Where the command was cut,
run it again. Only where `memory.db` is missing and both `memory.db.before` and
`memory.db.new` are there, rename `memory.db.new` first:

```
sudo incus exec workshop -- runuser -u millwright -- mv -nT /home/millwright/.local/share/millwright/memory.db.new /home/millwright/.local/share/millwright/memory.db
```

The old file stays beside it as `memory.db.before`. This takes the place of
what 2.1 had recorded, and it goes one way: what 2.1 records from then on does
not reach 2.2 when you come up again. On a second way back, move
`memory.db.before` away first. Approvals are not in this file and have to be
given again.

### Holds on the way back to 2.2

From 2.3 on each factory's sessions have a memory of their own, and 2.2 reads
the one they shared, as it stood at the upgrade. Before the way back takes
anything out it prints each hold that stands, by its factory. Set those that
are still needed again in that factory's chat on 2.2. When you come up again,
the holds that were set on 2.2 meanwhile are added to each factory's memory;
what else 2.2 recorded stays in the shared one. A hold that you set again on
2.2 then stands twice, since the factory's own memory still has the first: lift
each of the two.

A factory that joins `[workshop] factories` later begins with its part of the
shared memory too. A hold on `all` that stood there at the upgrade holds it,
also where every other chat has lifted that hold since: lift it in the new
factory's chat, once the owner agrees.

What sessions left in the scratch and the home that they shared,
`/var/lib/industry-workshop-agent/tmp` and `/var/lib/industry-workshop-agent/home`,
goes to no factory. It stays where it is, and no session reads it.

### The workshop on the way back to 2.2

On every way back to 2.2 or an older release, `industry upgrade` stops the
workshop and takes out of its container what 2.3 or later made for each factory's
sessions, before the first program of that release is in place. People are
refused from then until that release's own `workshop create` ends, the last step
of the upgrade: half a minute to some minutes. The chat's sessions end. Run no
`workshop create` meanwhile. The upgrade's own check says nothing of who answers
people in that time.

Where the older release fails its check, the release that the host came from is put
back and its `workshop create` starts the workshop again; where that fails too, the
error says so, and `sudo industry workshop create` starts it. Where the container
cannot be asked, or where the release that the host runs cannot read the settings
while the container is there, also in the
Incus project that `[backend] project` names, the upgrade changes nothing on the
host: correct what it names and run it again. Where the container cannot be
asked at the end, the older release is in place, the workshop is stopped, and
the upgrade ends with 1 and names `sudo industry workshop create`. An upgrade
that meets another `workshop create` ends with 1 before it changes anything: run
it again when that one has ended.

Where the way back was cut, the older release's `workshop create` may still be at
work in a unit of its own: first `sudo systemctl stop
industry-upgrade-workshop.service`. Then run the same command again, which `sudo
industry doctor` names. `sudo industry workshop create` alone starts the workshop too,
but leaves the mark of the cut upgrade: an upgrade forward whose check fails
later then puts back the release from before the way back. The doctor of 2.2.2 and
older names no cut upgrade: there `sudo industry workshop create` starts the
workshop, and the same upgrade command with `--force` finishes the upgrade. The
upgrade says which of the two holds when it stops the workshop. Where the host
was started again in between, some sign-ins may be refused until that command
has ended: try again then.

Only where 2.3.0 or a prerelease of it began the way back and it was cut, take
what 2.3 made there out by hand, also where a second run ended with 0 and doctor
says `all is well`. Do it while no `industry upgrade` or `workshop create` runs,
and then run `sudo industry workshop create`, which starts the workshop again:

```
sudo incus exec workshop -- sh -c 'set -eu; cd -- "$1"; any=; for f in industry-workshop.service.d/interface.conf industry-interface.socket industry-workshop-ui.socket industry-workshop-annex.socket industry-interface.service industry-interface.service.d/zzzz-interface.conf industry-workshop.service.d/mills.conf industry-workshop-mill-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket sockets.target.wants/industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]@.service.d/*.conf industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]@.service "$2"; do if [ -e "$f" ] || [ -L "$f" ]; then any=1; fi; done; if [ -z "$any" ]; then exit 0; fi; rm -f -- "$3"; for u in industry-interface.socket industry-interface.service industry-workshop.service industry-workshop-ui.socket industry-workshop-mill-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket industry-workshop-annex.socket industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket; do if [ -e "$u" ]; then systemctl stop "$u"; fi; done; systemctl stop '\''industry-agent-*@*.service'\''; for d in "$5"/*/agent; do if [ -d "$d" ] && [ ! -L "$d" ]; then chmod 0711 -- "$d"; fi; done; rm -f -- "$4/industry-interface.service.d/zzzz-waits.conf"; d=$(dirname -- "$4/industry-interface.service.d/zzzz-waits.conf"); if [ -d "$d" ]; then rmdir --ignore-fail-on-non-empty -- "$d"; fi; for f in industry-workshop.service.d/interface.conf industry-interface.socket industry-workshop-ui.socket industry-workshop-annex.socket industry-interface.service industry-interface.service.d/zzzz-interface.conf industry-workshop.service.d/mills.conf industry-workshop-mill-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket sockets.target.wants/industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f].socket industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]@.service.d/*.conf industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]@.service; do d=$(dirname -- "$f"); if [ "$d" = . ] || [ ! -L "$d" ]; then rm -f -- "$f"; elif [ -e "$f" ] || [ -L "$f" ]; then rm -f -- "$d"; fi; done; rm -f -- "$2"; for d in industry-interface.service.d industry-workshop.service.d industry-agent-[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]@.service.d; do if [ -d "$d" ] && [ ! -L "$d" ]; then rmdir --ignore-fail-on-non-empty -- "$d"; fi; done; systemctl --quiet daemon-reload' take-down /etc/systemd/system /usr/local/bin/industry-interface /var/lib/industry-workshop.applied /run/systemd/system /var/lib/tehas
```

### Where the Interface's program answers people

The Interface's program answers people at `[workshop] listen`, in the workshop's
container. systemd holds that address and hands the workshop its sockets.
`industry workshop create` writes the units for it. A workshop that is not
handed its sockets answers nobody: it ends with 78, systemd starts it again
every 30 seconds, and its log says `systemd handed no socket: this workshop
answers nobody. On industry's host run: sudo industry workshop create`. That
command puts it right, and `sudo industry doctor` names it too. Chats, the queue
and the store are not touched meanwhile.

A `workshop create` that finds a workshop without its sockets, one of an older
release or one that a run left on the way, stops it before anything else and says
that nobody is answered until the command has gone through. When it ends before
that, run it again.

On the way back to an older release, `industry upgrade` also takes the program
out of the container and lets go of the people's address, as an older release
does not know how to take over an address that is held ("The workshop on the way
back to 2.2" says how long people are refused). From then on nobody is answered
until the older release's `workshop create` has put that release's workshop in
place, and a boot does not change that: when that run ends early, run `sudo
industry workshop create`.

### Keys to the read ports on the way back

Where a factory was read over HTTPS, the way back leads its reads to MCP and
removes this host's keys to its read port at the factory. When a factory does not
answer or refuses, the upgrade prints a line `factory <name>: its keys to the read
port may be left there`. Look for that line. No reader of this host uses such a key
any more, and it ends by itself within 90 days, but until then it is good. It can
be ended at once.

To see whether one is left, run as the factory's user in its machine:

```
tehas read-key list
```

This host's keys are those whose name begins as the printed line says,
`industry-` and a mark of this host. End each with `tehas read-key remove ID`.
Another beginning is another host's, whose readers may need the key.

The way back also stops the hourly pass, which looks for such keys, and an
upgrade to a release with the read interface does not start it again by itself:
the next `sudo industry read on` does. So look once by hand after that upgrade:

```
sudo systemctl start industry-read-pass.service
```

It asks each factory of the settings that can be asked, and removes the keys of this
host that no record names. `journalctl -u industry-read-pass.service` says what stood
in the way at another: no answer, or, at one read over HTTPS, its certificate, its
port or a clock. Mend that and run it again.

### A copied host and the keys to the read ports

Industry knows its keys at a factory by a mark made from the host's id in
`/etc/machine-id`. A host that was copied, id and all, has the same mark. That matters
where the two hosts reach the same Incus, for instance as members of one cluster: the
hourly pass of each then removes the other's keys to the read ports. Where the copy has an
Incus of its own, with copies of the factories in it, neither host reaches the keys of the
other. In the first case give the copy an id of its own before industry runs on it. On the
copy:

```
sudo rm /etc/machine-id
sudo systemd-machine-id-setup
cat /etc/machine-id
```

The last line must not be what the first host's file says. When it is, the old id
came back from the copy's own `/var/lib/dbus/machine-id`, where that is a file and
no link, or from the UUID of a virtual machine that was copied with it. Remove that
file, or give the machine a UUID of its own, and run the three again. Then restart
the copy.

### Skills from other repositories

One `[[skills]]` table per repository in `industry.toml` (see
`example/industry.toml`) installs that repository's skills beside the
release's, for the workshop's millwright. `ref` is a tag or a full
40-character commit, never a branch. `sudo industry upgrade` fetches each
repository at its ref through the child host of the asking: as a stranger
where the repository is shown to one, else on the child that holds the one
files token minted for that repository alone, and the checks still refuse
before anything on the host changes: a skill named as one of the release's or
another repository's, a repository the machine cannot read, or a path with no
skill stops it and names the repository. The commit of a public repository's
tag is asked with the host's `git`, with no account and none of the host's git
settings; an annotated tag leads to its commit. The skills go into the same directory as
the release's, with `REPOS` beside them, and are kept and put back with them.
A change of `[[skills]]` takes effect on the next upgrade, which goes ahead to
the release in place, without `--force`, when only the skills repositories
changed. Name that release: `sudo industry upgrade --version <the tag the host
runs>`, the tag that `industry version` prints. The same tag is put in place
again with the skills, its units are restarted, and `workshop create` gives
them to the workshop's container. Without `--version` the command goes to the
newest stable release. On a pre-release after it, the command ends with `is
not newer`, installs no skills and offers `--force`, which would move the host
down to the stable one.

`industry bootstrap` installs the release's skills alone, as the host has no
settings yet: `init` says when the repositories still wait for an upgrade.
`industry status` lists each repository with the commit in place. In the
workshop's container these skills are root's and read only.

A repository that is not public is read as the adapter's app of industry, so
the app must be installed on it. That holds for a `[[skills]]` repository, for
the repository that `[backend] release_repo` names, for an annex's, and for a
plugin's where the plugin is on for a factory. The host has an
adapter host for each of them, and over it the gateway gives a token that reads
the files of that one repository. It is held in memory alone and goes with the
run. `init` makes the adapter host, and so does the pull of the settings within
five minutes of the merge; `sudo industry init --units-only` does it at once.
The gateway reads which repositories these are while it runs, again when a
settings file changed, so a change of them needs no restart: one taken out is
refused the token. While the settings do not load it gives the token for the
settings repository alone, and `journalctl -u industry-gateway` says why. It
gives one such token a minute for each repository. A command that asks for
another within that minute is refused, and says that the site is down or does
not answer in time: a run started again, or `industry factory create` or
`upgrade` of a second factory from the same private `release_repo`. Run it
again after the minute.

`industry factory upgrade` without `--tag` asks for the newest release with no
token, so it still needs a public `release_repo`: with a private one, give
`--tag`.

Two upgrades start from a release that cannot give the token, and stop at a
private `[[skills]]` repository before they change anything: one from a 2.2
release before v2.2.0-beta.2, and one from 2.1 that says the new release's own
program finishes the upgrade. Take the entry out of `industry.toml`, upgrade,
put it back, and once the settings are pulled run `sudo industry upgrade
--version <the tag the host runs>`. Any other upgrade from 2.1 reads the
repository as before. An upgrade from a 2.2 release before v2.2.0-beta.2 stops
at a public `[[skills]]` repository pinned by a tag too: for that one upgrade
pin the full commit, or leave the entry out, until the host runs the new
release.

## When something goes wrong

**A command says that a tehas is newer than the newest release this industry
knows.** Nothing was changed: a factory at work goes on, and one that was
drained stays drained. Run `sudo industry upgrade`, then the same command again.
Until then the line names what goes on without it: the upgrade with the `--tag`
of the release that industry carries or that the factory runs, which also
finishes an install that did not end, and the undrain where an upgrade that
failed left the drain. Once a later minor of tehas is out, an upgrade without
`--tag` finds that one: name a patch of the minor that industry carries with
`--tag vX.Y.N`. A factory that runs a newer tehas than industry carries
keeps its commands: `create` and `upgrade --tag` at the tag it runs, `drain`,
`undrain`, `stop` and `start`. When its machine is stopped, the line may ask you
to start it first.

**A factory upgrade failed.** The factory stays drained, and so does one that
was drained before the upgrade. `industry status` shows it held until
cleared. Read the output, fix the cause, and run `sudo industry factory
upgrade <project>` again. When a newer tehas than industry carries is out by
then, that names the `--tag` to run it with. A factory that reached the new tag
before it failed (a `tehas setup` that stopped) is set up again by that run, which
then undrains it. A drain of your own stays: clear it with `sudo industry
factory undrain <project>` once the upgrade is done.

Industry keeps on the factory's machine whether its last install ended
(`user.industry.install`), whoever drained the factory, so an upgrade that
stopped is finished by the next run even when you drained or undrained the
factory in between. `sudo industry factory undrain <project>` starts the
factory as it is, and says when an install did not finish.

Such a run is a whole install at the release the factory runs. End your
development sessions on the factory first. It pushes the settings as they
are now, so an edit made by hand on the machine is lost, restarts the
factory's MCP server and starts its enabled timers.

An industry before v2.2.2 kept no such record. A factory it left half way
under a drain of your own is at the new tag and drained: run `sudo industry
factory upgrade <project> --tag <its tag>` once more. It does the install at
the same release, as above, and leaves the drain. It does so once too for a
drained factory whose install was done. Without `--tag` the command takes a
newer release when one is out. Where you have undrained the factory since, the
command says `already at <tag>` and that industry keeps no record of the end
of its install: drain it with `sudo industry factory drain <project>`, run the
upgrade, then undrain it.

**A factory's way back to an older release stopped.** Read what `sudo industry
factory upgrade <project> --tag <its older tag>` said last.

The ordinary stop is that the older release cannot read the store of the newer
one: 2.1 not that of 2.2, and 2.2 not that of tehas v2.3.0-beta.1 or later. The
factory's own `tehas update` then switches nothing and names the copy of the store
in `state/backup` that an update made before it changed the store. What the factory
recorded after that copy is not in it. Where it says that there is no copy that
the older release reads, there is no way back to that release.

First, with `[archive]` in `industry.toml`, run `sudo industry factory archive
<project>`. Then take `[archive]`, and `[warehouse]` where it is there, out of
the settings repository until the factory is on the older release, and wait
until that change has reached the host: else the upgrade stops at its archive.
Before you put `[archive]` back, and while no archive of that factory runs, move
the folder `<dir>/history/<project>` out of `<dir>/history`, where `<dir>` is
`[archive] dir` in `industry.toml`. Otherwise industry v2.2.3 can leave out the
factory's next cycles and does not say so. Keep the folder: it has cycles that
the new history does not get.

As the factory's user, stop its units and put the copy back as "Backups and
restore" in the factory's manual says, as far as `tehas state check`, and leave
the units stopped. On the way from 2.3 to 2.2, then take away what the manual
names under "Going back from 2.3 to a 2.2". On the way to 2.1 tehas prints steps
for root too: do them first as well. Commit the changed tag in the factory's `factory.toml`, then run
the same command of industry again, in place of the `tehas update --to` that
tehas names. It starts the factory's timers, and the MCP server of a factory in
`[workshop] factories`. On any other that uses the server, start
`tehas-mcp.service` after it.

On the way to 2.1 it stops before its drain when one of its two reads of the code
host fails. Before it writes the tag, it asks for a token with the key of the
adapter's app that the factory is about to get, and lets the factory read the
list of the releases with its own `tehas update --check`. The command says why
and that it changed nothing, and the factory is as it was. Take the cause away,
then run the command again.

When it stopped later, the tag stands in the factory's `factory.toml` and the
factory is drained. The factory's own `tehas update` reads the code host once
more after the drain, so this can still happen when the code host stops
answering in between. Leave the factory drained: on the way to 2.1 the settings of
one that ran behind the gateway no longer name it by then, and undrained it would
start work it cannot do. Commit the changed tag, then run the same command again,
with the same `--tag`: without it the command may take the newest release,
which is the way up again.

To stay on the newer release instead, while the factory still runs it and before
you put a copy of the store back, put the `tag` in its `factory.toml` back to the
release it runs, commit that, and wait for a settings pull that ends well. Then
run `sudo industry factory upgrade <project> --tag <that release>`: the factory
comes up again on it, and the drain that the way back left is cleared. A factory
that you had drained yourself before stays drained: `sudo industry factory
undrain <project>` clears that. If you
took `adapter_client_cert` and `adapter_client_key` out for the way back to 2.1,
leave them out: the factory then comes up on the key of the adapter's app. Go on
with step 3 of "Taking a factory off the gateway". Where the upgrade says
`already at` and the release, do step 2 there first.

When a wrong setting in the factory's `instance.env` stopped it, put the line
right in the settings first. The next run brings it to the machine if tehas
accepts the wrong value and only fails with it, as with a
`TEHAS_RELEASE_REPO` that is not there. A value that tehas refuses stops the
next run at its first question, with `tehas api: exit 78`, before it pushes
anything. Then put the same line right on the machine too, in the copy that
the stopped run left, and run the same command again. `tehas` is the `user`
of `[backend]` here:

```
sudo incus exec <project> -- runuser -u tehas -- sed -i 's|^<NAME>=.*|<NAME>=<right value>|' /home/tehas/.config/tehas/instance/instance.env
```

In the value, write `\&`, `\|` and `\\` for the signs `&`, `|` and `\`, and
look at the line afterwards, since `sed` also ends 0 when it changed nothing,
as where the line is not there or begins with `export`:

```
sudo incus exec <project> -- runuser -u tehas -- grep -E '^(export +)?<NAME>=' /home/tehas/.config/tehas/instance/instance.env
```

On the way to 2.1 it stops with 78 while the factory's `instance.env` says
`TEHAS_UPDATE_FROM=git`: such a factory updates from its platform checkout
and takes no release. Take the line out and commit that.

**A `drain`, `stop` or `destroy` says that the machine holds no tehas
program.** The factory's instance is there, but not its `~/tehas/bin/tehas`.
A first create that was cut before `tehas setup` leaves a machine like that,
and so does a program that was lost later. Industry then looks on the machine
which cycles run, as root and of every user. When none does, the drain
says so, and the stop and the destroy go on. When one runs they name it and
change nothing: run the command again once it has ended. They change nothing
either when the machine gives no answer: run it again, or put the program
back with `sudo industry factory create <project>`. Where both fail and the
machine is to go, stop it with `sudo incus stop <project>` (with `--project`
where `[backend] project` is set), which ends any cycle it runs, then run `sudo
industry factory destroy <project> --delete-disk`. They look so too where the
factory says that it never came up.

**A `drain`, `stop` or `destroy` says that the machine has no user of the name
in `[backend] user`.** Either the name in `industry.toml` is wrong: put it right and
run the command again. Or a create was cut before it made the user. Where that
machine is to go, stop it with `sudo incus stop <project>` (with `--project`
where `[backend] project` is set), which ends any cycle it runs, then run `sudo
industry factory destroy <project> --delete-disk`.

**The upgrade stops on a component that `install.sh --check` reports as
DIFFERS and that follows a branch, not the tag (pi-rukas).** Only tehas's
bootstrap moves it. As the factory's user, in the machine:

```
~/tehas/current/bootstrap.sh user && . ~/tehas/env.sh && tehas update
```

Then `industry factory undrain <project>`. Industry never patches a
factory's files itself.

**`install.sh --check` reports `Follow-ups: NOT DONE` after `create`.**
`create` runs `tehas update --pending` as the factory's user before that
check, and stops at that step when a follow-up fails: the lines tehas printed
name it. Fix that and run `create` again. Industry v2.1.0-rc.2 and older do
not run the follow-ups, so the first `create` of a factory stops at the check
there: run `tehas update --pending` as the factory's user, then `create`
again.

The step's exit says which. 78 is a refusal to fix first, such as a token the
adapter host refused to mint, and running `create` again before it is fixed
stops the same way. 75 asks to be run again, as when no adapter host answers
yet: run `create` again once it answers. A factory before tehas 2.2.1 ends 75
for a refused mint too, with the same last line, so the line does not tell
which it is. `create` shows the last line alone: to see what stopped it, run
`tehas update --pending` as the factory's user and read the lines above the
last.

**A `create` or an `upgrade` of a factory waits at its first reads.** Before it
touches the factory's machine, `sudo industry factory create <project>` asks the
code host about the adapter's app and reads the factory's release. When one of
these reads fails for a cause that passes, such as `upstream busy`, it says the
cause, waits and asks again: `trying again in 30s (2 of 4)`. The waits are 30,
60 and 90 seconds, shared by all these reads. When the last try fails too, it
stops with the cause: run the command again later. A refusal the adapter host
names as one is not asked again. It cannot name every refusal: one that it calls
`upstream error` is asked again like any other. Nothing is asked again after the
first change on the machine.

`sudo industry factory upgrade <project>` asks again in the same way whose key
the factory holds, the gateway's check, the release and, on a way back, the
token; the waits are shared, three minutes in all, and are over before it writes
the tag and drains the factory. It asks two other reads once: the factory's own
`tehas update --check` on a way back, and the tags of the plugins by git. A
factory that was drained already stays drained meanwhile, and a drain or an
undrain is refused until the upgrade has ended.

**A `create` or `upgrade` stops on the code host's budget.** Industry reads
the release of a public tehas repository without a token, so the read draws
on the code host's budget for reads without a token from the host's address
(60 an hour on the public one), which every other program on that address
shares. When it is spent, `sudo industry factory create <project>` and
`sudo industry factory upgrade <project>` stop before anything is touched,
naming that budget and the time it comes back. Nothing was changed: run the
command again after that time. Where the budget runs out in the middle of the
download, the command may say `this actor may not do this` instead. Nothing was
changed then either: wait for the end of the hour and run it again.

**A factory gave back a slot, and another factory waits a turn or more
for it.** A slot a factory gives back is given in the same turn when the
factory takes the lower limit and had nothing waiting. Otherwise the log
says `<name>: limit held at N:` and why, and the wait keeps the pool under
its ceiling:

- `<other>'s reduction not yet shown`: `<other>` took a lower limit
  while it had issues waiting, so it may have started one on its old
  limit before the new one landed. The slot is given in the next turn,
  once its status shows the new limit and what it runs.
- `<other>'s reduction not confirmed` or `<other>'s limit not yet
  expired`: `<other>` still shows a higher limit. The slot is given in
  the first turn its status shows a lower one, or once that limit
  expires.
- `<other>'s status not read`: the loop cannot see `<other>`, so it
  counts it at the highest limit it sent it whose send returned in the
  last two minutes (the `--for` and one loop period), or what it last
  ran. The slot is given
  once `<other>` is read again or those limits are older.
- `<other>'s status not read since the loop started`: for two minutes
  after the loop starts, no factory in a pool is given more while a
  factory of that pool cannot be read.

When you lower a pool's ceiling and a factory's lower limit does not
arrive (`limit not set` in the log), another factory whose limit was sent
less than a minute ago keeps it, and the pool can run over the new ceiling
for up to a minute (#2213). Limits sent after that are cut to what the
factories run until the failed one is taken or expires.

The loop counts limits on the host's clock, which its factories share. A
step of the clock between turns moves both, so it changes nothing. A
forward step of more than 30 seconds inside one turn can free a slot early,
and the pool can run over its ceiling until that limit expires, at most 90
seconds (#2225).

**A factory is `under a limit industry did not set`.** Somebody set a limit
with an end time on the factory, with `tehas limit set ... --for` or
`--until`. The loop leaves it until that time, which the line names, and sends
its own limit in its first turn after it, within about half a minute. Between
the end and that turn the factory starts nothing. To end it before, run `tehas limit clear` as
the factory's user. While it stands, the factory's `wip`, a token budget and
the disk guard's hold do not lower it, and the other factories of the pool get only the room that
the factory cannot use under it. A limit counts as industry's own only when
its reason is one that industry writes, so give yours a reason in your own
words. Only the loop leaves it alone: `industry factory drain`, and an upgrade,
which drains first, replace it with the drain, and an undrain does not bring it
back. Before they do, they say its cycles, its end and its reason, and give the
`tehas limit set` line that sets it again: keep that line, as `industry factory
undrain` does not say it.

**A factory `cannot read its limit file`.** It starts nothing until the limit
is cleared or set again, and the loop leaves the file alone. Look at what
damaged `state/limit.json` first, then run `tehas limit clear` as the
factory's user. The loop sends its limit in the next turn.

**The loop's log says a factory's `own limit not read`.** The status of a
factory holds a copy of its limit from its last poll. The loop also reads
the limit itself with `tehas limit --json` and goes by that, so a drain or
an undrain counts from the loop's next turn. `<name>: its own limit not
read: <why>; going by its status's copy` says that a factory whose status is
stale or held until cleared did not answer that read within 10 seconds, or
that the read failed. Until `<name>: its own limit read again`, a drain or a
hold made since the factory's last poll can be replaced by the loop's limit
when the status is stale: check it with `tehas limit` on the factory, and set
it again if it is gone.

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
space there; the gateway tries the records it holds again every 5 seconds.
The loop keeps the hold in its own state (`loop.json`), from when the
failure began, or from the last time `live.json` was written. The hold lifts
on the loop's next turn once the same gateway has written its records and
every line of `gaps.jsonl`, or once `gaps.jsonl` holds a gap that began
by the time the hold began. A gap that began later, as a new failure of a
restarted gateway, lifts nothing. A gateway that is stopped holds the
budgets the same way. When the loop saw `live.json` old, the hold begins
at the last time `live.json` was written. A gap the next gateway closes
for the old one begins later than that, so it never lifts such a hold:
it stays until a person reconciles it (next entry), with the gateway
running again.

**The loop says `the gateway's records may miss requests from <time>, and
gaps.jsonl holds no gap for it`.** The loop saw the gateway's records fail,
or `live.json` go old, and the gateway that runs now did not write a gap
for that time: it was restarted, or it is an older gateway. A gap the
old gateway held in memory, as on a full disk, may have been lost with it.
Find what ran in that time (Token use shows the hours around it, and the
gateway's journal says when it stopped), and reconcile it with `--from`
set to the time the message names, as below. With nothing lost, as after a
planned stop, the tokens are 0.

**The loop says `records lost from <time> to <time> (<n>): the budget is
held until the gap is reconciled`.** The gateway could not write records it
had answered: it held them, up to 1024, and lost the rest, or it stopped or
crashed while it held some. Their tokens were spent and no record counts
them. The gateway keeps each such gap in `gaps.jsonl` beside its records,
past a restart: it opens the gap with the first record it holds and closes
it once every held record is written. A gap closed with none lost holds
nothing. One a stop or a crash left open is closed when the gateway starts
again, and the message says `(those held when the gateway stopped)`, or
`(<n> and those held when the gateway stopped)` when it had counted some
lost: how many were lost is not known. The gateway makes `gaps.jsonl`,
with the mode its umask gives, and its lock file `gaps.jsonl.lock`, 0600,
when it starts, and does not start
when it cannot (`records: cannot make ...`, exit 78), so a first gap only
appends. Only the gateway makes the lock file: the loop and `usage
reconcile` open it read only, so a reconcile run as root leaves none the
gateway cannot open. A lock that is there and held by another makes them
fail, and the budgets hold; with no lock file there is nothing to hold,
and they read and write the file as it stands, making nothing. The loop reads
`gaps.jsonl` itself, and `live.json` names the gaps too. The loop also
keeps each closed gap it has seen waiting in its own state (`loop.json`),
until the file shows it reconciled: a gap the file loses, deleted or mended
away, still holds the budgets. A `gaps.jsonl` missing after the gateway
started holds every budget too, and the loop says `gaps.jsonl beside <dir>
is missing`: restart the gateway, which makes it again, empty. The gaps
the loop has seen still hold until they are reconciled.

A full disk can lose a gap: a gateway whose records are failing may not be
able to write the gap's line either, and keeps it in memory until it can.
The loop holds the budgets for that time all the same (the entry above),
so a restart before the disk is freed loses no hold. The loop keeps that
hold in `loop.json`, on the same disk by default: a reboot of the host
while the disk is still full can lose both. Free the disk before you
reboot. A gap that reaches into this month holds
every factory's and pool's budget, the day budgets too, until a person says
what it cost. Estimate the tokens from the gap's length and the mesh's
usual rate (Token use shows the hours around it), then run, as the
gateway's user:

```
sudo -u industry industry usage reconcile --from <time> --tokens <n> \
  --repo /var/lib/industry/settings --state /var/lib/industry/state/loop
```

`--from` is the gap's first time, as the message names it. Where
`gaps.jsonl` has no gap that begins then but the loop holds one in its own
state (`loop.json`), as a gap the gateway could not write or one the file
lost, the command writes that gap, closed and stopped, with its reconcile.
The gateway makes `gaps.jsonl` when it starts: with the file missing the
command exits 1, and you start the gateway first. Such a gap is not
written while `live.json` says the records fail or is old: it exits 75.
Two gaps may
begin in the same second, as across a restart: `--from` then names the
oldest still waiting, and running it again reconciles the next. The
command appends a line with the tokens, who ran it and when. Who is a
note, not a check: it is `INDUSTRY_BY`, then `SUDO_USER`, then `USER`,
which under `sudo -u industry` is the administrator who ran it. The
command holds the lock file from its read to its append, so of two run at
once the second finds the gap reconciled and exits 64. The command and
the loop try the lock of `gaps.jsonl` for at most 2 seconds: the command
exits 1 when it cannot take it, and the loop holds the budgets. The
gateway tries it once, never waits on it, keeps the gap in memory and in
`live.json`, and tries its line again every 5 seconds. The tokens count against
every factory's and pool's budget on the day the gap began, or on the
month's first day for a gap that began before the month, since a lost
record names no one. The hold lifts within a few seconds, on the loop's
next turn. A gap that ended before this month holds nothing. Nothing is
written unless it exits 0. Its exit statuses:

- 78: the settings are malformed, or name no records file the loop reads.
- 64: `--from` is not a time, `--tokens` is not a count of 0 or more, or
  `--from` begins no closed gap waiting to be reconciled (one already
  reconciled, or one closed with none lost, included) and none the loop
  holds.
- 75: the gap is still open, as the gateway is still losing records; or
  the gap is one only the loop holds, and `live.json` says the gateway's
  records fail or is old, so that gateway may still write the gap itself
  and its tokens would count twice. Free the disk, start the gateway if it
  is stopped, and try again once it writes again.
- 1: `gaps.jsonl` cannot be read or written, is missing where the loop
  holds the gap, or its lock was held by another for over 2 seconds.

**The loop says `.../gaps.jsonl line <n>: ...: the budget is held until
the gaps file reads`.** A line of the gaps file does not read, most often
one cut off when the gateway crashed or the disk filled as it wrote. Every
budget is held, and `usage reconcile` exits 1, until it reads. The gateway
says `cannot read the gaps` in its journal when it tries to read the file,
when that begins or changes and every 10 minutes while it lasts. (Said of
`gaps.jsonl.lock` instead, the lock was held by another for over 2
seconds, as by a reconcile that hangs: it clears when that ends.)

A gateway closes every gap left open in the file that is not its own,
its loss not known, and that gap waits to be reconciled: when it starts,
and, while it runs, when it next reads the file. It never takes such a gap
for its own. Still mend the file with the gateway stopped, so it does not
append while you edit. To recover:

1. If the gateway's records are failing too (`records: cannot write ...`),
   free the disk first and wait until it writes again, so it can write
   the gaps it holds in memory (see the full disk above).
2. `sudo systemctl stop industry-gateway`, then, as the gateway's user, copy
   the file aside: `cp gaps.jsonl gaps.jsonl.broken` in
   `/var/lib/industry/state/gateway`.
3. Mend the line named as the kind it was, never as another kind:
   - the start of an `opened` line: a gap began then. Complete it as
     `{"event":"opened","from":"<time>","lost":0}`, with the `from` the cut
     line shows, or the failure's start from the gateway's journal, so the
     gap is kept.
   - the start of a `closed` line: delete it. The gap's own `opened` line is
     still there, so the gap stays open; an `opened` line in its place
     would make a second gap of the same time.
   - the start of a `reconciled` line: delete it, and run `usage reconcile`
     again once the gateway is back.
4. Save the file with a newline at its end, and `sudo systemctl start
   industry-gateway`. It closes each gap left open, and the gap waits to be
   reconciled.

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

**`industry doctor` says an upgrade did not finish.** It was cut after the
new `industry` was in place. Run the command the line names, `sudo industry
upgrade --version vX.Y.Z`: it does the whole upgrade again and checks it.

**A settings merge has not arrived.** Read `journalctl -u industry-pull`.
Look at the checkout as its owner, with `sudo -u industry git -C
/var/lib/industry/settings log -1`. As root, git refuses it for dubious
ownership. Do not add a `safe.directory` exception.

When it says `the settings at <commit> are refused, so the checkout stays at
<commit>`, the check does not take what was merged. The lines below it name
every problem, and so does `sudo industry status --state
/var/lib/industry/state/loop`; a later run says only that the commit is still
refused. The host goes on with the last settings that passed. Put
it right in the settings repository and merge: the next pull checks the new commit
as a whole.

A plugin's line there can say that its version was never confirmed to this host:
its repository did not answer. The commit waits, with all else it brings, until
the repository answers; each pull asks again. To ask at once, check that commit
in a clone of the settings repository on the host:

```
sudo industry settings check --repo <the settings' folder in the clone>
```

An upgrade writes a factory's new tag into the checkout, and leaves it there for
you to merge from a clone of your own. Once the merged file is the same as the one
on the host, the pull passes over it and says `the settings checkout is at
<commit>, checked, and brought forward`: there is nothing to do.

When it says `the settings checkout is left as it is` and names a file, that
file holds a change that is not the one that was merged: another tag, or a line
more on one of the two sides. Look at it against what the settings repository
has:

```
sudo -u industry git -C /var/lib/industry/settings diff @{upstream} -- factories/<project>/factory.toml
```

Merge what is missing there, or, when nothing of the host's file is still
wanted, take the file back and pull:

```
sudo -u industry git -C /var/lib/industry/settings checkout HEAD -- factories/<project>/factory.toml
sudo systemctl start industry-pull.service
```

Do not take back a tag that is not merged yet: an upgrade that runs again reads
it.

When it says that a file has a conflict that is not settled, a `git stash pop`
or another git command there stopped at it. Put the file right and `git add` it.
The pull touches nothing until then.

When it says that the repository does not have the branch any more, the branch
was renamed or deleted, and nothing that is merged arrives. Bring it back, or
follow the one in its place:

```
sudo -u industry git -C /var/lib/industry/settings fetch origin
sudo -u industry git -C /var/lib/industry/settings branch --set-upstream-to=origin/<branch>
```

When it says that the checkout holds a commit that the repository does not, one
was made on the host, or the repository's history was written anew. Merge the
host's commit in the repository. When nothing of it is wanted, take the checkout
back to the last commit that both have; the next pull checks what is merged and
goes on from there:

```
sudo -u industry sh -c 'cd /var/lib/industry/settings && git reset --keep $(git merge-base HEAD @{upstream})'
```

When it says `another git is at work in it` at each run and names the file
`index.lock`, or names another file that ends in `.lock`, a git command there was
killed and left it. Remove the file once no git runs there. A pull that was killed
itself needs no hand: the next one brings it to its end. After a way back to a
release that has no `industry settings pull`, remove the `index.lock` that such a
pull left. A pull that is killed again and again within a few seconds starts ten
times, and then waits for the timer.

When it says that a file or folder `cannot be moved away`, the commit takes it
away or puts something else in its place, and the user `industry` may not write
it or the folder it is in, as when root made that folder. Nothing that is merged
arrives until it may. `<folder>` is the folder that the named one is in, or the
named one itself where it stands at the top of the checkout:

```
sudo chown -R industry: /var/lib/industry/settings/<folder>
sudo -u industry chmod -R u+rwX /var/lib/industry/settings/<folder>
```

The pull runs none of the hooks that git runs for a merge, such as `post-merge`.

`industry doctor` checks everything again and changes nothing.

## Millwright

Off until the settings' `industry.toml` has `[millwright]` (see
`crates/settings`). To turn it on for a factory:

1. Millwright has no account of its own: it acts as the industry's app (see
   "The adapter's app"), which needs write access to the product
   repository so its labels and comments go through.
2. In a pull request: `[millwright]` in `industry.toml`. Millwright acts as the
   industry's app, so no login is set.
3. After the merge: `sudo industry init` generates millwright's gateway key, writes and enables
   its timer and restarts the gateway. Then `sudo industry factory create
   <project>` puts the new `instance.env` on the factory.

`journalctl -u industry-millwright` shows each run: one line per factory, how
many issues waited, what the model was given and decided, and why the others
were skipped. Of the comments of its own account and of the factory's bot it
goes by the words that account wrote. Where another account than its writer may
have edited one that says how the issue stopped, or an account that may not
start an issue one that may have said that it was started, millwright starts
nothing on that issue by itself: a person's `tehas:ready` does, and in the first
case a person's answer to its question too. The first run reads every issue and comment of the
repository into the tickets index; later runs read only what changed.

## Workshop

A millwright per factory, always on, as a chat beside its queue, and the
landing page (spec `docs/specs/2026-10-29-millwright-chat.md`; the name is
`docs/plans/2026-11-07-workshop-rename.md`). The workshop is where the
millwrights work: it keeps a session on each factory and serves the chat and
the landing page. It runs in one Incus system
container, `workshop`, beside the factories. Off until `industry.toml` has
`[workshop]` (see `crates/settings`). The chat itself stays at `chat.<suffix>`.

1. The workshop acts as the industry's app (see "The adapter's app"),
   installed on each factory's repository and on the settings repository. The
   container clones the settings with a token scoped to that repository.
2. In a pull request to the settings: `[workshop]`, and for each of its
   factories `millwright.env` and `millwright.md`. Not `TEHAS_MCP` or `TEHAS_MCP_KEYS`: industry sets them, and the check
   refuses them there. The workshop reads every factory's settings from its
   clone of the settings only when `industry-workshop` starts, so a change to
   `MW_MCP_URL` in `millwright.env` takes a restart once the container's
   clone has pulled it, up to five minutes after the merge: `incus exec
   workshop -- systemctl restart industry-workshop`. Or run `sudo industry workshop create` after the host's
   checkout has pulled the merge: it pulls the container's clone and restarts
   the workshop when the settings it starts with changed. The tag on the landing page needs no restart: it comes
   from `industry status --json`.
3. After the merge, `sudo industry init` runs the wizard if the app's key is
   not stored, and generates each factory's MCP key (`INDUSTRY_MCP_KEY_ACME_WEB`)
   and millwright's gateway key, which the workshop shares. Or set the app's
   key yourself:

   ```
   base64 -w0 app.pem | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY
   ```

   A key set under the older `INDUSTRY_GITHUB_APP_KEY` is still read too
   ("The app's key from 2.1").

   A page of a factory follows that factory's repository: a page of a public
   repository can be read without signing in, and a page of a private one
   needs a sign-in and read access to that repository. The chat always needs a
   sign-in and read access, also when the repository is public. Everybody who can
   sign in to the workshop then reads the chat of a public repository. Who can
   sign in is GitHub's rule for industry's App: for a private App, as the setup
   makes it, the members of the organization that owns it; for a public App,
   every GitHub account. GitHub does not say it for an App that a personal
   account owns: there, count on every GitHub account. So write nothing private
   in the chat of a public repository. What is not a page of one repository
   stays behind the sign-in. The
   landing page, its usage, the chat's list and the menu show a person the
   factories they may read. The pages of a factory whose repository the workshop does not
   know, one that `[workshop] factories` does not name, answer the people on
   its `TEHAS_ALLOWED_LABELERS`. The sign-in needs two
   callback URLs on the App: `<url>/auth/callback` and the
   same on the chat's name (`http://industry.tehas` gives
   `http://industry.tehas/auth/callback` and
   `http://chat.tehas/auth/callback`). `<url>` is `[workshop] url`, which is now
   required. An App that `industry github setup` made while `url` was set has
   both. An App that stood before, or was made before `url` was set, does not:
   add the two in its settings on GitHub. An App that an earlier release made
   has the chat's alone, so add the landing site's. Each site signs in for itself with a cookie of its own; once a
   person has allowed the App, the second site passes through the code host without
   a question. The wizard stores the app's client ID and secret, or set them
   yourself:

   ```
   sudo industry secrets set INDUSTRY_ADAPTER_CLIENT_ID
   sudo industry secrets set INDUSTRY_ADAPTER_CLIENT_SECRET
   ```

   Who can sign in is GitHub's rule for the App, as said above. Reading a page
   of a private factory needs read access to the factory's repository, the same way the Obeya room
   checks: a person whose account cannot read it is refused the page. The page of a
   factory without a chat answers that factory's labellers alone ("A factory's
   token use"). What a
   person can change is still the factory's rule (its allowed labellers),
   applied to their own account. A restart of the workshop signs everyone
   out. The releases view and its JSON follow the repository too: public for
   a public repository, its readers only for a private one.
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
  which skill files it read, transcripts, shift records and the clone.
  The millwright has no login of the code host there: it reads and writes
  with the verbs of `industry-millwright`;
- the tools the skills need (git, jq, sqlite3, ssh) from the image's
  packages; node from nodejs.org and bun from its releases on github.com, each
  checked by its sha256, and pi and pi-rukas, all at the versions the
  vendored tehas release pins in `vendor/tehas/host/versions.env`, without
  pi-rukas's sandbox image. pi-rukas is taken at the commit that release
  pins (`PI_RUKAS_FOLLOW=commit:<sha>`, from tehas v1.1.0), with no tag
  lookup, or at the newest tag of the line an older release names
  (`release:<line>`). A value of another shape stops `workshop create` with
  78. pi-rukas installs with bun, as on the factories. `workshop create`
  stops before pi-rukas's installer when that pi-rukas asks for a newer
  bun, or when the pinned commit cannot be checked out;
- `industry-workshop`, `industry-mcp` and `industry-millwright` from
  `/usr/local/bin`, each pushed beside the one in the container and
  renamed over it, and the skills from `/usr/local/share/industry/skills`
  (or `--skills DIR`), all but release, which stays in the owner's own
  sessions; improve's review runs on the workshop's schedule;
- the secrets as files of mode 600 in `/var/lib/industry-workshop/secrets`,
  each given on standard input, never on a command line, all but two kinds.
  The App's key, client ID and client secret go to
  `/var/lib/industry-workshop-keys`, a folder of root's with mode 700: the
  service starts as root, reads them, and then runs as the workshop's user.
  The gateway key goes to `/var/lib/industry-workshop-relay`, readable only by
  the relay's user `workshop-relay`. Copies of either kind in the workshop's
  secrets are deleted;
- a read-only clone of the settings, made with a token that reads that one
  repository, which git gets from tehas's `tehas-git-credential` and from
  nothing else. A clone that fails stops `workshop create`, and so does a
  folder there that is no whole checkout, as a clone that was cut leaves it:
  the command names it and leaves it for a person to move aside. A checkout
  that is there is kept, and pulled when the host's is at another commit. When
  that pull fails the command says so, and the next run pulls again and
  restarts the workshop. In the container `industry-workshop-pull.timer` pulls
  it every five minutes, with a token the workshop keeps fresh, which needs the
  adapter host of tehas v2.2.0-beta.1 or later. The gateway gives the
  workshop that token for the settings repository and nothing else there. It
  knows that repository by the origin of the host's settings checkout, which it
  reads when it starts: run `sudo systemctl restart industry-gateway` when the
  origin changes. It serves the workshop the repositories of the factories
  that `[workshop] factories` names, and the one that takes the workshop's
  reports. It looks at the settings files with each request of the workshop
  and reads them again when one changed, so a factory taken out of the list is
  refused, and one added to it is served once `sudo industry workshop create`
  has run. While the settings do not load or name no factory, the gateway gives
  the workshop the files of the settings repository and nothing else;
  `journalctl -u industry-gateway` and `sudo industry doctor` say why and what
  to do. While git writes the checkout the gateway keeps what it read before. A
  git lock there, `.git/index.lock`, that is more than a minute old counts as
  settings that do not load once a settings file has changed, or where the
  gateway has not read them since its start. The factory's own certificate does
  not depend on any of this;
- pi's `models.json`, pointed at the relay for the gateway's `[workshop] pool`.
  pi holds no key: `industry-workshop-relay.service` adds it (spec
  `2026-10-29-millwright-chat.md`, "Models");
- for each factory the skill's local settings,
  `~/.config/millwright/<project>.env`: the factory's folder in the clone,
  `MW_REACH=mcp` and its own MCP key file,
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
  is taken out. A later run keeps the pair;
  `industry workshop create --new-gate-key` takes the old pair away, ends the
  old key on the host, and then makes and lets in a new one. Where nothing else
  is to be applied it does not start the workshop again, so nobody is signed
  out. Where it stops before the old key's end it says so: that key opens the
  gate until the command is run again;
- a user for the sessions of each factory that `[workshop] factories` names,
  `mill-<id>`, in no group but its own, and its folders in
  `/var/lib/industry-mills/<id>`: its home, its scratch, and `keys`, with a
  copy of that factory's MCP key, mode 600, the one secret a session is given,
  and its own `models.json`. `<id>` is the first eight digits of `printf %s
  mill/<factory> | sha256sum`; two factories with one are refused.
  `industry-agent-<id>.socket`, which only the workshop's user may open, starts
  `industry-agent-<id>@.service` for each session of the factory that the
  workshop asks for, as that user, with
  `NoNewPrivileges=yes`, `ProtectProc=invisible` and
  `RestrictNamespaces=yes` said again in its drop-in `zzzz-agent.conf`. The
  agent first looks whether it sees the processes of other users: where it does,
  or cannot tell, it starts nothing, ends with 77, and the chat, its journal and
  `sudo industry doctor` say so. Run `sudo industry workshop create`; where that
  does not help, the container needs systemd 247 and a kernel 5.8, or later. The
  agent also tries to make a user namespace before it starts pi, and where it can
  it starts none and says so in the journal and in the chat, with the `systemctl
  cat` that shows each file that sets the line, of which the last counts. While
  `sudo industry workshop create` says "already applied", it leaves a unit or a
  drop-in changed by hand as it is. To have both written again, remove
  `/var/lib/industry-workshop.applied` in the container and run it once more; it
  restarts the workshop, and a drop-in of another name stays. Until you run it,
  `sudo industry doctor` says that there is no record of one. Where a
  copy of a factory's MCP key in the container is gone or is another key, a run
  names the factory and applies all again by itself. A session reaches the
  projects through the `agent.sock` of each project's adapter host, at the scope
  `agent` for
  writes and `read` for reads, and opens of the workshop's sockets only the one for its own factory's queue.
  Its unit hides `/home/millwright` (`ProtectHome=tmpfs`) and shows of it
  pi's skills and extensions alone, read only, with the pi-rukas checkout
  they point into, and in `settings`, read only, the folder of its own factory
  from the `factories` of the settings folder in the clone (the clone itself,
  or its subfolder where `industry.toml` is), and of no other. A factory that
  is added to `[workshop] factories` has a chat after `sudo industry workshop
  create`. One that is taken out keeps its user and folders: its sessions are
  ended, and the network fence lets that user reach nothing. A user is never
  deleted, so its number goes to nobody else. The same holds for
  `workshop-agent`, as whom every session ran before 2.3. The sessions' own
  `.config/millwright/<factory>.env`, mode 600, names those settings, the
  factory's key and no gate: a session holds none. The millwright's memory of
  a factory is `memory/memory.db` in its folder, `/var/lib/industry-mills/<id>`,
  in a folder of its user's whose group is the workshop's (2750): the sessions
  write it and the workshop reads it for the landing page. It begins with the
  factory's part of the memory that 2.2 kept in
  `/var/lib/industry-workshop-agent`, which stays there, closed. The approvals'
  records sit beside it in `memory/approvals`, and the pseudonyms' table
  and salt in the session's home, `.local/share/millwright/pseudonyms.tsv`
  and `.config/millwright/pseudonym.salt`. The first run carries what 2.1's
  sessions kept in `/home/millwright` there once, with the workshop stopped
  for the copy: the memory (`.local/share/millwright/memory.db`), the
  approvals' records (`.local/share/millwright/approvals`) and the
  pseudonyms' table and salt (`.local/share/millwright/pseudonyms.tsv`,
  `.config/millwright/pseudonym.salt`), so the first digest still sees
  which bodies changed and a product keeps its pseudonym. The workshop's
  user hands them over in `carry` (its own, read by the agent's group),
  the agent's user takes them, never over a file it has, and root writes in
  neither folder; only plain files with no other name are carried, not a
  link. Root then marks it done in `carried`, which the agent can not take
  away. The old files stay in place;
- the network fence, `/etc/industry-fence.nft`, which `industry-fence.service`
  loads at each start of the container ("The network fence");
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
outcome: `journalctl -t industry-millwright-gate`. A create, drain, undrain or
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

**What a drain waits for.** `industry factory drain`, and the drain of an
upgrade, wait until the factory names no cycle that runs and its machine shows
none, for half an hour at most. `industry factory stop` asks both and
does not wait. The machine shows the cycles that are units `tehas-cycle@`: one
that a person typed in a shell shows to the factory's own `tehas drain` alone.
None of them waits for a planning turn: a stop or an upgrade can
end one that is under way. `planning` in the factory's `tehas status --json`
names the turns in flight.

The chat's site and the landing page are for the tailnet: Caddy refuses the
bridge there, as the names say near the top, and only a tailnet client is
answered. On the factories' sites the bridge reads `/mcp` and `GET /health`,
since the workshop reads each factory's MCP server over it, and no page.

### The network fence

The chat's sessions reach the model, the queue and the factories' records
alone. nftables in the workshop's container holds that, by user, address and
port: each factory's `mill-<id>` reaches the relay on the container's own
loopback, and Caddy on port 80 of the bridge's address, while its queue is on a
unix socket that no other user may open; the
user of each adapter host, `tehas-ad-<id>`, reaches the gateway's adapter
listener. All else is refused, over IPv6 too. The workshop's own user is not
fenced. None of the fenced users listens for connections: the relay, the queue
and the adapter hosts' unix sockets are how they are reached. A program that
did would have its answers refused too.

A session asks no DNS either: `workshop create` writes the names of the
factories' records to the container's `/etc/hosts`, in a block of its own. A
factory whose MCP URL is not `http` on port 80 of the bridge's address is out
of its session's reach, and the fence stays shut for it: `workshop create`
warns, the chat says so when the session starts, and `sudo industry doctor`
names the factory. Set `MW_MCP_URL` in its `millwright.env` to its name on this
host, `http://<project>.<suffix>/mcp`, and run `sudo industry workshop create`
once the settings are pulled. The bridge's bare address does not do: Caddy
knows a factory by its name. A host that was set up without `names` has no such
name and gets it first, before `workshop create`, from `sudo industry init
--preseed FILE`, where FILE is what `init --dump` prints with `names` added; or
take the factory out of `[workshop] factories`.

So a session reads no web page, and an audit or a remanufacture, which needs a
clone, runs on a machine of yours. A session says so when it is asked.

A session and an adapter host start only where the fence holds. Each asks it
first, as its own user, with `industry-workshop fence`: it sends one packet
that the fence must refuse. Where it is not refused no session starts, and the
chat says why; an adapter host says why in its journal, and tries again every
ten seconds until the fence is there. A session that already runs is not asked
again.

nftables.service, which comes with the package and which nothing here turns
on, empties every table when it is started, stopped or reloaded, and the fence
goes with them: what runs then runs without it. `sudo industry workshop create`
brings it back, and so does a restart of the container.

`sudo industry doctor` asks the same for each of these users, where the
workshop runs. `the workshop's network fence does not hold ... for` some of
them means that nothing starts behind it. `the workshop's network fence is not
set up yet, so the chat is not fenced` is what an upgrade leaves whose last
step, the workshop's own, failed, where no earlier release's fence holds
either; where one does, the line says only that this release's is not set up
yet, and the chat runs on as before. Where only adapter hosts, `tehas-ad-<id>`, are
named as not set up yet, `workshop create` has not made them so far, and the
chat is fenced. For all of these, the steps below;
`cannot be asked without a network` means that the container has no way out,
and no session starts until it has one again.

1. Run `sudo industry workshop create`. It loads the fence again, also where
   nothing else changed, and starts the sessions after it.
2. If that stops at `the workshop was not changed`, it could not install or
   use nftables in the container: the line before says why, such as a package
   source that does not answer. The workshop is as it was. Put that right and
   run it again.
3. If the fence still does not hold, `incus exec workshop -- journalctl -u
   industry-fence` says what nft refused.

`the chat of <factory> cannot start` with a sentence on `ProtectProc=` behind it
is what that factory's agent answered: the sentence says what to do. With only
the command behind it, nothing listens for that factory's sessions: a
`workshop create` stopped between the fence and the sockets, or the socket was
stopped later. Run it again: where all else is applied, it starts that socket
alone.

Where `workshop create` stops each time at `take its part of the memory of
before`, the lines before say which `memory.db` does not read. On the first run
no chat starts until a run goes through; on a later one the chats that could
start still do. Put that file aside, which keeps it in a folder beside it named
by the time, and run it again. Do it while no `industry upgrade` or `workshop
create` runs.

```
sudo incus exec workshop -- runuser -u workshop-agent -- sh -c 'cd /var/lib/industry-workshop-agent/memory && d=aside-$(date +%s) && mkdir $d && mv memory.db* $d/'
```

For a factory's own memory it is

```
sudo incus exec workshop -- runuser -u mill-<id> -- sh -c 'cd /var/lib/industry-mills/<id>/memory && d=aside-$(date +%s) && mkdir $d && mv memory.db* $d/'
```

Run each as the user it names and never as root: the folder is that user's, and
a session of it may be at work there. The chats then begin without what is in
that file, the holds in it too: set those that are still needed again.

An upgrade looks first. Before it replaces a program the workshop's container
fetches the package nftables, where it has none, and installs nothing. When it
clearly cannot get it, the upgrade stops with the host as it was and says why.
When that is not clear in 12 seconds, as from a slow package source, the
upgrade goes on, and the workshop's own step at its end installs it or says
why not. A workshop that is stopped is not asked. An upgrade run by a release
that has the fence also installs the package before it replaces a program.
`industry settings check` run by hand does none of this.

An upgrade run by a release that has the fence also stops when nft in the
container does not take the fence's rules, even where the release to come would
put that right. Then stop the container first, `sudo incus stop workshop`, which
ends the chat's sessions, and run the upgrade again: a stopped workshop is not
asked. The upgrade's last step starts the container and loads the fence. When
that step stops at nft too, the new release stays on the host, and the workshop
runs with the programs it had: `sudo industry doctor` says whether its fence
holds. Put right what nft said and run `sudo industry workshop create`.

On the way back to v2.2.2 the fence stays and the workshop works behind it.
That release does not write it again, so an address changed there is not let
through, and a factory added there has no name in the container's `/etc/hosts`:
its session does not read its records. If you need either, take the fence away
with `incus exec workshop -- sh -c 'systemctl disable --now
industry-fence; nft delete table inet industry_fence'`. The chat then reaches
the network and the host again. The next `workshop create` of a release with
the fence brings it back.

### A public repository beside a private one

Where a public repository and a private one share the workshop, as projects,
backlogs or components, the chat opens, edits, comments on and closes nothing on the
public one: it gives you the text, and you post it yourself. It reads there
and sets labels as elsewhere. Your own presses in the workshop, the factories'
runs and the private repositories are as before. `industry doctor` and
`industry workshop create` name the repositories.

| | |
|---|---|
| To let the chat write there all the same | `public_text = true` under `[workshop]` in `industry.toml`. `industry doctor` says so while it is set |
| Before a way back to 2.2.2 or older | Take that line out: those releases refuse it. `industry upgrade --version` names it and changes nothing |
| When a repository changes its visibility | The gateway keeps what GitHub said of it for 50 minutes. After a repository is made public, the chat may write there for up to an hour more. |

### Senders

A sender is a program that may message a factory's session with a key of its
own (spec `docs/specs/2026-11-01-chat-messages.md`). It posts to
`POST /api/<factory>/messages` on the chat's site with
`Authorization: Bearer <key>` and `{"text": "..."}`, and gets 202 and the
message's id. The route needs no sign-in: the key is its check. No key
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
`{"state": "answered", "answer": "..."}` with the millwright's reply. When the
workshop started again before the answer it is `{"state": "not-answered", "why":
"..."}`: the session does not take the message up again by itself, so look in the
chat before you send it again. A sender reads only its own messages: another's id
is 404.

A program that may have to post a message again, after a connection that broke
or an answer that did not come, gives it a key: `{"key": "<key>", "message":
"..."}`, with the text in `message`. Posted again under the same key within 7
days, the message is in the chat once, and the answer has the first one's id
and `"repeated": true`. The same key with another text is 409. Each message has
a key of its own, 1 to 128 letters, digits, `-`, `_`, `.` or `:`, such as
`openssl rand -hex 16` gives (`docs/contract.md`, "A sender's message has a
key"). `industry-mcp chat-send` does all of this.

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
after the merge, once the container's clone has pulled it (up to five
minutes), unset its key:

```
sudo industry secrets unset INDUSTRY_WORKSHOP_SENDER_WORK_SESSION
```

This takes the key out of industry's secrets and out of the workshop's
container, and restarts the workshop. To stop a sender at once, unset the key
first: the workshop then stays down until the section is out of the settings.
Set a new key before listing the name again.

### A factory's token use

The landing site has a page for each factory of the settings,
`/factory/<project>`, with that factory's requests in flight, tokens per minute
and graphs, and nothing of any other factory (spec
`docs/specs/2026-11-01-factory-token-view.md`). Each factory's row on the landing
page links to it. It shows what goes through the gateway, so a factory with its
own `models.json` that points straight at a server has no rows.

The page is for the tailnet only. It follows the factory's repository: a page
of a public repository answers without a sign-in, and a page of a private one
needs a sign-in and read access to that repository. The chat always needs a
sign-in and read access, also when the repository is public. The page of a factory
that `[workshop] factories` does not name needs a sign-in too, and answers the
people on that factory's `TEHAS_ALLOWED_LABELERS`. No page of the site
may be framed.

A factory that `[workshop] factories` does not name has no chat, and the workshop
does not reach its repository. Its page, and the files and the stream the page
loads, answer the factory's labellers alone: the accounts that
`TEHAS_ALLOWED_LABELERS` of its `instance.env` names, in any case, once they are
signed in. Everybody else who is signed in reads "Only this factory's labellers
may see its page here: ask one of them.", also when the repository is public or
they can read it. The workshop reads the list again every minute from its clone
of the settings, which it pulls every five minutes. So a person put on the list
or taken off it gains or loses the page some minutes after the change is merged,
with no restart. The change counts once the workshop's clone has pulled it: while
that pull fails, the old list counts on. Take a login off the list when its
person leaves or changes their login.

To shut somebody out at once, merge the change and pull it; within a minute the
page is shut to them:

```sh
sudo incus exec workshop -- systemctl start industry-workshop-pull.service
```

When that pull fails, take the name out by hand in the container, in
`/var/lib/industry-workshop/settings/factories/<project>/instance.env`: that
counts within a minute too. Git then refuses a pull that changes this file, so
once the clone can be pulled again, undo the edit and pull as above:

```sh
sudo incus exec workshop -- runuser -u millwright -- git -C /var/lib/industry-workshop/settings checkout -- factories/<project>/instance.env
```

A list that names nobody shuts the page to everybody. While the file does not
read, the last list counts for 5 minutes, and then the page is shut.
Either way `journalctl -u industry-workshop` in the container says so once. To
give its page to all who can read its repository, name the factory in
`[workshop] factories` and run `sudo industry workshop create`; that gives it a
chat too.

For its own pages the workshop reads by itself whether each factory's repository
is public: every 4 minutes for a public one, every 15 minutes for a private one.
For some seconds after a start the pages of a public repository show the sign-in
too. Once a repository is made private, a page asked for without a sign-in shows
the sign-in within 5 minutes, not counting time in which the host was suspended;
once it is made public, such a page opens within about 15 minutes. A read that
fails has a second try 30 seconds after it began. If that fails too, the pages
of that factory show the sign-in from 5 minutes after the last good read, and
the workshop asks once a minute until it is answered, and after ten failures in
a row every 4 minutes, or every 15 for a private one. So after a long outage a
public page may open up to 4 minutes later. When the app's budget at the code
host is used up, they show it until the budget is renewed. Signed-in readers
need no such read. A factory added to the settings is read from the next start
of the workshop on.

A chat, ticket or factory page that stays open is live for as long as the page
itself would answer. Its stream ends within 15 seconds of a sign-out or of the
end of a sign-in, and a person who may no longer read the repository loses it
within about 5 minutes. While the code host cannot be reached, it goes on for up
to 15 minutes after the last answer about that person, and a factory page
opened without a sign-in for up to 5 after the last good read of the repository.
The chat then says that it is not live, and asks again by itself: every 30
seconds after a refusal, every 3 while nothing answers. After an outage of the code host it may take about a
minute and a half to be live. A ticket page that is refused says so in a line
and keeps what is typed. It and a factory page are to be loaded again then. After
a new sign-in too a ticket page has to be loaded again; the chat goes on once it
is opened again in that browser. After an outage a ticket page goes on by
itself, and a factory page that was not loaded again moves its numbers every 30
seconds and not every second. The page of a factory without a chat goes by the
list of its labellers and not by the repository.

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

It is an origin, and its first label must be `industry`. The landing page,
the chat and the host sites answer under its whole domain alone, and under the
answer `names` when the request comes through industry's Caddy; under any other
name they read 404. So look for a second name before you upgrade to the release
that brings this: in DNS records, in a proxy or a tunnel in front of the host, in
bookmarks and scripts. Move them to the name in `[workshop] url`, or put the name
people use there. The workshop's log names one that is still in use:

```sh
sudo incus exec workshop -- journalctl -u industry-workshop | grep 'not under'
```

A request whose body rests for 30 seconds, or takes longer than 10 minutes in
all, is given up: the answer says that nothing was done and to send it again.

`workshop create` restarts the workshop when `url` changes, after pulling the
settings into its clone. The gateway reads it when it starts, so when it changes between `http` and
`https`, also run `sudo systemctl restart industry-gateway`, and change the two
callback URLs of the App.

On plain `http` the code of a sign-in and the cookie of the session cross the
network open: who can read the traffic can act as the person. Use it only on a
network you trust, and `https` on any other.

### Ticket pages on a host site

A factory's ticket pages and their session are on a host site of their own,
`<project>-host.<suffix>`, where neither the dashboard nor a pull-request
preview can reach the session's cookie (spec
`docs/specs/2026-11-08-host-bridge.md`, "The host site"). Every factory of
`[workshop]` has one once `url` is set:

```toml
[workshop]
url = "http://industry.tehas"   # ticket pages at http://<project>-host.tehas
```

The settings refuse a host site that would take a factory's name, and `url`
when it is `http` under a suffix of more than one label: there a preview
could set a cookie the host site is sent. Use https there.

The factory's own name keeps `/host/bridge.json`, and sends
`/host/ticket/<n>` on to the ticket's page in the shell,
`/f/<factory>/t/<n>` on the landing site; nothing else of the workshop's
is there, and no session. The dashboard's ticket links keep working
through that. The host site's own `/ticket/<n>` keeps its page, and a
person signs in there once, through the same hand-off from the landing
site.

The name was a setting, `[workshop] host_label`, up to 0.37.x, which needs
it whenever `url` is set (tehas-industry#1401). Industry 1.0 takes the key
only as `"-host"`, with a note to take it out, so that one settings tree
serves both releases during the upgrade. Any other value is refused with
78. Industry 2.0 ignores the key with a note, whatever its value, through
2.x, and `industry upgrade` leaves it in the tree (docs/upgrade-2.0.md,
"What 2.0 ignores").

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
# milestones = "hand"     # a person keeps them on the code host; industry only reads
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
Milestones view, or close it on the code host once its tickets are elsewhere.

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

`roll = "prepare"` in the same table lets a finished release roll forward on
its own: once every issue of the next release is closed and in, or current
holds fixes and nothing open, industry opens the version bump as the app. A
person still merges it, with Release in Obeya or on the code host. Without `roll`,
or with `roll = "off"`, a person presses for each release. Any other value
stops the command with 78 and says how to fix it.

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

The retraction cannot be held off. To keep a link the app wrote, add it
again as a person: then it is the person's, and it stands.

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
the base URL `http://gateway.<suffix>/<pool>/v1`, with no slash at its end,
and that key, nothing else.
Running the command again replaces the key. Every call needs a key: being on
the tailnet is not enough.

What they use shows on the landing page and on the project's page, said apart
as local work. On the landing page the person is named to those who may read
the repository of the factory the work was on. It counts against no budget, the factory's or the pool's. With
`[workshop] url`, the landing page lists the endpoints and their models, at the bottom.

`industry doctor` says when a person has no key yet or one that cannot be a
key, such as one shorter than 32 characters, when another caller has the same
key, when a
`INDUSTRY_GATEWAY_KEY_DEV_*` key belongs to no one in the settings, and when
the host has no `names`, so the gateway has no name on the tailnet. Removing a
person from the settings and restarting the gateway ends their key.

## The ticket wizard from 2.0

Industry 2.1 has no ticket wizard (#2745), and nothing takes its place yet:
Obeya's chat, which is to file tickets, cannot be reached in 2.1 (see
"Obeya"). File tickets on the code host. No limit takes the place of
`[wizard.limits]`. A host that ran the wizard on
2.0 upgrades as any other, and then:

1. Its settings repository still loads with `[wizard]`, `[wizard.limits]`
   and `[workshop] wizard`, in `industry.toml` or a factory's
   `factory.toml`: each is ignored, nothing in it is checked, and every
   command that loads the settings says so once, `industry.toml: [wizard]
   is ignored, since 2.1 has no ticket wizard; take it out of the settings
   repository once no host that shares it runs industry 2.0.x`. Take them
   out then. Deprecated: from v3.0 they are refused as unknown keys.
2. `INDUSTRY_WIZARD_KEY` is read nowhere. Unset it by hand:
   `sudo industry secrets unset INDUSTRY_WIZARD_KEY`. Where the workshop
   still holds a copy, this restarts it, which signs everyone out and ends
   the agent's sessions.
3. The container `wizard` is no longer made, started or answered: the
   workshop serves no `/wizard/` route, and the bridge offers no "New
   ticket". Stop and delete it by hand: `sudo incus stop wizard; sudo
   incus delete wizard`. No factory may be named `wizard` while a host may still hold
   it.
4. The upgrade's `init --units-only` takes away
   `/usr/local/bin/industry-wizard`. Its `.prev` goes with the first pull of
   the settings after the upgrade, since a check that fails needs it to put
   2.0 back. The `industry-wizard` in a release of 2.1 is a stub that says the
   wizard is gone: the upgrade of 2.0 installs that name.

`industry wizard create` answers `wizard create: the ticket wizard was
removed in industry 2.1, and there is nothing to create; file tickets
as issues of the product repository (deploy/README.md, "The ticket wizard
from 2.0")` and exits 1, so
a script of a 2.0 host that still runs it stops. Deprecated: from v3.0 it
is no command.

## Obeya

From industry 2.1.1 Obeya's room works on 2.1: the shell relays the calls
of the room's framed view to Obeya (tehas-app/tehas-industry#3016). Run
Obeya v2.0.0 or later, the release that pairs with industry 2.1.1. A host
whose people use Obeya on 2.0 takes the steps of "Obeya from 2.0" below,
and the chats are kept.

Obeya is annex `obeya`: its settings are its `[annex.obeya]` entry and the
entry's plant table. With the entry and `annexes = ["obeya"]` under
`[workshop]` (or a factory's own `annexes` in its `factory.toml`), the
workshop shows Obeya's room in its bar to a person who is signed in. The
factory's dashboard gets no Obeya item in its menu: Obeya sends none since
v2.0.0-rc.2. It needs `[workshop]` with `url`, the
landing site Obeya signs people in through, and `[gateway]`: Obeya shares
millwright's pool and gateway key, as the workshop does. The plugins the
pinned release embeds are listed by `industry status` beside it; an
embedded plugin comes with the release and has no setting of its own, and
a `[[plugin]]` entry naming one is refused with 78 by `annex apply`, before
the release's set is kept, and by the settings check once a set is kept.

```toml
[workshop]
# ...
annexes = ["obeya"]

[annex.obeya]
url = "http://obeya.tehas"       # an origin, not on any dashboard's host
listen = "0.0.0.0:8493"          # where Obeya listens in its container
grants = ["person", "tickets.read", "tickets.write", "releases.read", "releases.write", "events"]

[annex.obeya.plant]              # Obeya's own settings, written into its config.json
model = "qwen3.8-flash-next"     # a model of industry's models.json
pool = "main"                    # millwright's pool
attachments = false              # optional, this is the default
memory = "local"                 # optional, "local" (the default); "vipune" is refused (below)

[annex.obeya.limits]             # optional, each one; these are the defaults
messages_per_10_minutes = 30
tokens_per_person_per_day = 2000000
```

`grants` is what the annex may ask of industry under its door,
`/annex/obeya/...`; none by default. Each route asks one grant, and a
route the grants do not hold is refused with 403 and `The annex holds no
grant for this route.`, the same sentence for every annex:

- `person`: act for a signed-in person: `take`, `who`, `signout`, and
  under a factory the chat's `skills` and the debug `report`. Every route
  under a factory with a person's session asks it beside its own grant.
- `tickets.read`: `tickets`, `activity`, a `ticket/<n>`, its `entry/<id>`,
  `debug` and `session`.
- `tickets.write`: a ticket's `act`, `comment`, `withdraw`, `change` and
  `text`, and `file`.
- `queue.read` and `queue.write`: `GET` and `POST` `queue`.
- `releases.read`: `GET releases`. `releases.write`: `releases/plan`,
  `prepare`, `move`, `apply` and `release`.
- `events`: the factory's event stream, per person.
- `factory.read`: `tickets`, `activity`, `queue` and `releases` asked by
  the annex as itself, with no person's session, for each factory it is on
  for; each also asks its own grant. Read only.

`GET /annex/obeya/serves` asks the key alone. The grants above are the
ones Obeya calls; it asks no queue route and reads nothing as itself, so
it needs neither `queue` grant nor `factory.read`.

Industry 2.0 wrote these as `[obeya]` and `[workshop] obeya`. 2.1 reads
neither: the settings check refuses each with 78 and the sentence that says
what to write, and an upgrade from 2.0 stops on it with nothing changed.
Each 2.0 name has its 2.1 name:

- `[obeya]` is `[annex.obeya]`, with `url` and `listen` kept in it.
- `model`, `pool`, `attachments` and `memory` are in the
  `[annex.obeya.plant]` table.
- `[obeya.limits]` and `[obeya.release]` are `[annex.obeya.limits]` and
  `[annex.obeya.release]`.
- In `[workshop]`, in `industry.toml` and in a `factory.toml`,
  `obeya = true` is `annexes = ["obeya"]` and `obeya = false` is
  `annexes = []`.

A host on 2.0 takes 2.0's names out of its settings before the upgrade and
writes them in 2.1's names after it, not before, since 2.0 refuses 2.1's
names: "Obeya from 2.0" below gives the steps. A host whose settings hold
neither 2.0 name upgrades as before.

Obeya is released from its own repository, `tehas-app/tehas-annex-obeya`, signed
with its own minisign key, not industry's. Industry runs the release the
settings pin and checks it against the public key the settings hold. Both are
the owner's steps, done once and again for each new Obeya release:

1. Put Obeya's public key in the settings repository, for example as
   `obeya-minisign.pub`. It is the file `minisign -G` wrote beside the secret
   key Obeya's releases are signed with: an untrusted comment line and the
   key. Commit it. Industry never holds Obeya's secret key.
2. Pin the release in `industry.toml`, and commit it:

   ```toml
   [annex.obeya.release]
   tag = "v2.0.0"                # the release of tehas-obeya to run: one whose
                                 # declaration fits this industry
   key = "obeya-minisign.pub"    # the file of step 1, in this repository
   ```

   `key` is a path inside the settings repository, with no `..`. The
   settings check refuses a tag that is not `vX.Y.Z`, a tag older than
   `v1.1.0-beta.1` (the lowest Obeya industry 2.1 runs, the first with the
   annex door), and a file that is not there; `annex apply` refuses a file
   that holds no public key. Industry names no Obeya release: each release
   declares the industry APIs and versions it needs in a signed file beside
   its tarball, `tehas-obeya-<tag>-requires.json`, and `annex apply` checks
   it with the same key and refuses with 78, before any machine, a release
   that declares nothing or needs an API this industry does not serve at
   that major and at least that minor, naming the API and both versions
   (tehas-industry#2105; the end-to-end repository's manifest records the
   sets tested together). `annex apply` keeps a vouched set of the release
   beside it, naming the plugins it embeds with their package digests;
   `industry status` lists them beside the pinned tag (#2527).
3. Run it:

   ```
   sudo industry init          # generates INDUSTRY_ANNEX_OBEYA_KEY into industry.env
   sudo industry workshop create
   sudo industry annex apply obeya
   ```

   `industry annex apply` with no name applies every annex industry
   knows. It runs Obeya alone, so with another annex registered in the
   settings it refuses the run and says so; name `obeya` then. A name it does
   not know is refused with 78. 2.0's `industry obeya create` is no command since 2.1.

The release is the tarball `tehas-obeya-<tag>-linux-<arch>.tar.gz` with its
`.sha256` and `.minisig`. The tarball holds the program `tehas-obeya` and,
under `plugin/`, the annex's embedded plugins: the room plugin, from Obeya
v2.0.0-rc.3. Its signature's trusted comment is `tehas-obeya <tag> <file>`, so
industry's own files, and Obeya's of another tag or architecture, are
refused. `annex apply` downloads the three files once into
`/var/lib/industry-obeya/<tag>/` (root's, mode 700, outside the `industry`
user's home), with a read-only token of
industry's app when the repository is private, as for industry's own
releases. On every run it checks the tarball twice, each check on its own:
its SHA-256 is the one the `.sha256` names, which must be the one line
`sha256sum` writes (`<64 lowercase hex>  <file>`), and the signature holds.
It downloads again when the kept files no longer pass, and unpacks the
program from the checked tarball each time. The unpack takes the program
once, as a regular file at the path `tehas-obeya` of at most 256 MiB, and
besides it only regular files and folders under `plugin/`, within their
caps: at most 1024 entries and 64 MiB of bytes under `plugin/` in all.
Each folder directly under `plugin/` is a plugin folder, holding its
manifest and its index, and its index names every other file of the folder
with the digest of its bytes; folders inside a plugin folder are plain
folders. Anything else is refused before anything is written, and leaves
nothing behind, among it: a second program, an entry outside `plugin/`, a
file directly under `plugin/`, a link of any kind, a device or a fifo, an
absolute path, a `.` or `..` part, a path held by two entries, entries or
bytes past the caps, and a plugin folder whose manifest or index does not
agree. `annex apply` keeps the vouched set the checked package earns beside
the release, as step 2 says. Right before the program is installed,
`annex apply` sees
that it and every folder above it is root's, is not a link and is written
by nobody else, and that its bytes are the program of the tarball it just
checked; otherwise it stops before any container is touched. A release
kept in `/var/lib/industry/obeya/` by an earlier release is no longer
read, and may be removed. A release that is missing its `.sha256`, has one that does
not match, is not signed as Obeya's, or holds anything besides its program
and its plugins under `plugin/`, within the caps, stops the run before any
container is touched.

A release that has `tehas-annex-obeya-<tag>-requires.json` in place of
`tehas-obeya-<tag>-requires.json` is read in the form of the plugin standard,
§11a: each file is named and signed for `tehas-annex-obeya`, and the tarball has
one top folder with `VERSION`, `COMMIT`, `LICENSE`, `bin/tehas-obeya` and
`plugin/`. The checks and the caps above hold for it too. A release that has both
declarations is read in the older form.

On a host with names, `[workshop] url` must be on `industry.<suffix>` and
`[annex.obeya] url` on `obeya.<suffix>`, the names Caddy gives them: `annex
apply` refuses anything else before it touches a machine.

`init` generates `INDUSTRY_ANNEX_OBEYA_KEY`, and writes Obeya's name,
`obeya.<suffix>`, and its door into the workshop (see "The door").
`workshop create` gives the workshop the key. `annex apply obeya`, run as root
with millwright's layer, makes the container `obeya`:

- one CPU and 1 GiB, port isolated, no nesting, no setuid file left outside
  Obeya's own state, at its fixed address on the bridge (the third of the
  bridge's top addresses), pinned and filtered;
- its trusted roots and nothing else: Obeya keeps no checkout;
- `tehas-obeya` from the pinned release, its `config.json` and its one secret
  file, `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`, root's and of mode 640 under
  `/etc/tehas-obeya`, read through its group;
- `INDUSTRY_ANNEX_OBEYA_KEY` in `/etc/tehas-obeya/key.env`, which only root reads,
  for the unit's environment;
- `tehas-obeya.service`, running `tehas-obeya serve` under its sandbox
  (NoNewPrivs, and no capability held or to be had), which `annex apply`
  checks on the running process. Its state is
  `/var/lib/tehas-obeya`.

The workshop asks Obeya for each factory's part of the host bridge (its
ticket notes) every 30 seconds, through Caddy on the bridge's
own address, port 80, with `Host` set to `[annex.obeya] url`'s name and
`INDUSTRY_ANNEX_OBEYA_KEY` in `x-industry-annex-key`. The workshop's container and Obeya's are port
isolated, and isolated ports on the bridge cannot reach each other, so the
workshop never asks at Obeya's own address. The request stays on the host's
bridge: the key never goes over the network. A failed ask is logged in the
workshop's journal by its kind (`timeout`, `refused`, `status <n>`,
`malformed`), once each time the kind changes. To check it from the
workshop's container:

```
sudo incus exec workshop -- curl -s -o /dev/null -w '%{http_code}\n' http://obeya.<suffix>/bridge/<project>.json
# expect 401 without the key
```

`config.json` holds Obeya's settings without `[annex.obeya.release]`, the gateway's URL,
the workshop as Obeya reaches it, industry's version, and each factory Obeya
is on for with the one dashboard origin that may frame its pages. No secret
is in it. A second run that would write the same files and program into a
running unit writes nothing.

`annex apply` starts Obeya and asks for its answer for about 30 seconds. When
none has come by then, it goes by the process it started:

- It still runs, under its sandbox: Obeya is still starting. The command writes
  Obeya's name, takes away the secrets the settings dropped, and puts Obeya's
  view into the workshop, as it does for an Obeya that answers. It ends with 1
  and says that people see no Obeya yet. Obeya opens by itself as soon as it
  answers. Do not run the command again meanwhile: it has recorded nothing as
  applied, so it would start Obeya from the beginning. Obeya's log has no line
  for its first answer, so ask its port on the host, with the command that the
  last line names; any number but `000` is an answer:

  ```
  curl -sS -m 5 -o /dev/null -w '%{http_code}\n' http://<Obeya's address>:<port>/
  ```

- It has ended, also when systemd has started it again since: the view stays out
  of the workshop and people have no Obeya. When no process of it runs by then,
  its unit is turned off, and does not start at boot either. The command ends
  with 1 and says so. Look at the log, then run the command again:

  ```
  sudo incus exec obeya -- journalctl -u tehas-obeya.service
  ```

`annex apply` asks the running workshop which
factories it serves Obeya for (`GET /annex/obeya/serves`, with Obeya's name
and key), names
a factory turned on since the workshop started, and exits 1. Restart the
workshop when a sign-out suits people, then run `annex apply` again. With
Obeya off for every factory, a running container's unit is turned off and its
record of what was applied is removed. A container that is stopped or gone is
left as it is.

Obeya never holds the App's key or a tracker token. It acts as each person
through the workshop's `/annex/obeya/*` routes.

### Obeya's key

On a host with `names`, `workshop create`, and with it an upgrade, makes
`INDUSTRY_ANNEX_OBEYA_KEY` anew where the second line of
`/etc/caddy/industry-workshop.word` is not the mark
`# Obeya's key: made anew by 2.3.`. It does so once, where the settings have
`[annex.obeya]` and Obeya's container is there, also for a key that somebody set
by hand, and says so by the key's name:

1. Caddy has started with the files of this release.
2. The new key is written into industry's secrets, in `industry.env` and in
   `millwright.env`, each where it was set, and the workshop starts with it.
3. The mark is written. From then on no run makes another key.
4. Obeya gets the key and is started again, where it runs and answers.

If you delete that file, the next `workshop create` makes the key anew as well.

Obeya that is stopped, or still in its first start, is left as it is. Until it has
the key it and the workshop refuse each other, each `workshop create` tries again
and exits 1, and `sudo industry doctor` says it too. This gives it the key:

```sh
sudo industry annex apply obeya
```

`/etc/industry/obeya-key` is a digest of the key that Obeya last started with.
Until it has started with another, the word `anew` stands there from the moment
a `workshop create` makes that one, or `giving` from the moment a run, `annex
apply obeya` too, begins to give it. On a host without `names` neither
`workshop create` nor `doctor` looks at the key, but where `anew` stands there,
as when the `names` were taken out before Obeya had its new key. After a run
that ended in between, the next `workshop create` starts Obeya again with the
key. Where nothing says which key it started with, `doctor` says that this is
not known, with the same command. With Obeya on for no factory no run fails for
its key: while its process still runs, the run and `doctor` say that `annex
apply obeya` turns it off.

If you keep industry's secrets in a store of your own, take the new key into
it: an old copy laid back brings the old key back, and so does the
`<layer>.previous` that an earlier change of the secrets left beside a layer,
which may hold it. A `workshop create` with `--secrets` of a folder of your own
changes no key there, and says so. Do not run `secrets set` of this key beside
a `workshop create`: the last to write wins, and the next `workshop create`
gives that key to both.

### vipune and its model

`memory = "vipune"` is refused until an Obeya that builds it
(tehas-app/tehas-annex-obeya#571): no Obeya release starts with it yet.
`industry settings check` and `annex apply` refuse it with 78 before
anything is placed, with one sentence, and `annex apply` downloads and
installs nothing of vipune or its model. Set `memory = "local"`, or leave
it out.

### What a run prints

On a public repository everybody who signs in can read the console and the
debug output of a run. tehas strikes out the tokens and keys that its settings
name and what looks like a token of a known kind. That is a net for accidents,
not a wall: a secret of another form, a short one, or one that is encoded is
shown. So print no secrets in a run.

### Obeya from 2.0

From industry 2.1.1 Obeya's room works on 2.1 (tehas-app/tehas-industry#3016),
so a host whose people use Obeya takes the steps below to industry 2.1.1
or later, with Obeya v2.0.0 or later. The chats are kept.

A host that upgrades without reading this is safe: while its settings hold
`[obeya]` or an `obeya` line under `[workshop]`, the upgrade is refused
before anything changes, and 2.0 and Obeya go on as they were.

Industry 2.0 writes Obeya's settings as `[obeya]` and `[workshop] obeya`;
2.1 writes them as `[annex.obeya]` and `[workshop] annexes`. Neither reads
the other's. The upgrade from 2.0 is run by the 2.0 program, which asks 2.1
to check the settings first: 2.1 refuses settings that still hold 2.0's
names for Obeya, and nothing changes. So 2.0's names come out before the
upgrade, and 2.1's go in after it.

Nothing takes them out for you on the way from 2.0: 2.0's upgrade does
not take `[obeya]` and the `obeya` line under `[workshop]` out of the
settings, and the 2.1 release it upgrades to refuses settings that still
hold one, with one sentence for each name in each file, naming the file
and this section, and nothing changes. The steps below are the whole way,
by hand. (Industry v2.1.0 itself is the one release whose upgrade does take
them out: see "A host that already runs 2.1" below.)

Which steps a host takes:

- Nobody on the host uses Obeya: step 1, which takes 2.0's names out and
  upgrades, and step 6 when it suits if Obeya was ever on there: 2.0
  made `INDUSTRY_OBEYA_KEY` only on such a host, and `secrets unset` stops
  with "is not set" where it never did. 2.1 then runs without Obeya. Steps 2
  to 5 are for the day the host is to run Obeya on 2.1, and follow in
  their order then. Obeya's container `obeya` and its state stay where
  they are: nothing in these steps removes them.
- People use Obeya on the host: take steps 1 to 5 in one go, pinning
  Obeya v2.0.0 or later in step 2, and step 6 when it suits.

Obeya is down until `annex apply` in step 5 has ended, so do steps 1 to 5
in one go. Its own state, `/var/lib/tehas-obeya` in the container `obeya`,
is kept throughout.

Steps 1 and 2 each change the settings with a merge into the settings
repository. After each merge, have the host pull it now, and see that the
last commit is yours:

```
sudo systemctl start industry-pull.service
sudo -u industry git -C /var/lib/industry/settings log -1 --oneline
```

1. Take 2.0's names out, then upgrade.

   In your clone of the settings repository, take out all of these in one
   change, and keep what you take out, since step 2 needs it:

   - `[obeya]`, `[obeya.limits]` and `[obeya.release]` in `industry.toml`;
   - the `obeya` line under `[workshop]`, `true` or `false`, in
     `industry.toml` and in each `factory.toml`.

   They go together: 2.0 refuses `obeya = true` without `[obeya]`, and the
   upgrade refuses an `obeya = false` that is left. An empty `[workshop]`
   may stay, and so does the file of Obeya's public key. Do not write
   `[annex.obeya]` or `annexes` yet: 2.0 refuses both.

   Look for a line that was missed. 2.0's own settings check does not name
   an `obeya = false` that is left, so search for it:

   ```
   grep -rn --include='*.toml' obeya <your clone>
   # no table of Obeya and no obeya setting may be left
   ```

   Merge, and have the host pull it now, with the two commands above. Then
   upgrade:

   ```
   sudo industry upgrade --version v2.1.1
   ```

   If it says that v2.1.1 refuses the settings, nothing was changed, and
   each refusal names its file. Take out what it names, merge, pull and
   upgrade again. The refusal also gives 2.1's form of the name: that is
   for step 2, not for now. If 2.1 fails its check after the swap, 2.0 is
   put back, and it reads these settings.

2. Write Obeya's settings in 2.1's names, from what you took out in step 1
   ("Obeya" above lists each name's place): `[annex.obeya]` with
   `url`, `listen` and the `grants` shown there, which 2.0 did not have;
   `[annex.obeya.plant]` with `model`, `pool`, `attachments` and
   `memory`; `[annex.obeya.limits]`; `[annex.obeya.release]` with the
   release that step 2 of "Obeya" above shows, not 2.0's tag, which 2.1's
   check refuses as below its floor, and the same key file, still in the
   repository. Under `[workshop]`, write `annexes = ["obeya"]`
   in each file whose `obeya` was `true`. In a `factory.toml` whose
   `obeya` was `false`, write `annexes = []`: a factory with no list of its
   own takes `industry.toml`'s, so leaving the line out would turn Obeya on
   there. In `industry.toml`, a `false` needs no line.
   Check your clone with 2.1's program, then merge, and pull as in step 1.
   The host runs 2.1's program now, so the check runs there. On the host,
   in a clone of the settings repository, run:

   ```
   industry settings check --repo <your clone>
   ```

   To go back to 2.0 after this step, first put the settings back as
   step 1 left them, with no name of Obeya: 2.0 refuses `annexes` and
   `[annex.obeya]`, so a downgrade with them stops before anything changes.

3. Write Obeya's name and its door into the workshop again. 2.1 reads
   Obeya's key from `INDUSTRY_ANNEX_OBEYA_KEY` alone, which this generates
   and says so; the `INDUSTRY_OBEYA_KEY` that 2.0 generated is read no more
   and stays until step 6:

   ```
   sudo industry init
   ```

4. Give the workshop Obeya again. It restarts the workshop, which signs
   people out:

   ```
   sudo industry workshop create
   ```

5. Copy Obeya's state first. Obeya makes no copy of it, and neither does
   industry. Stop Obeya, so that nothing is written meanwhile, and copy the
   whole folder, not `obeya.db` alone: each person's chats and files are
   in folders beside it. This keeps the copy on the host, in root's home:

   ```
   sudo incus exec obeya -- systemctl stop tehas-obeya
   sudo sh -c 'umask 077; incus exec obeya -- tar -czf - -C /var/lib/tehas-obeya . > /root/tehas-obeya-1.x.tar.gz'
   sudo tar -tzf /root/tehas-obeya-1.x.tar.gz
   # expect ./obeya.db, and ./people/ once a person has used Obeya
   ```

   Then start Obeya again, with its release, its key and its
   `config.json`, by 2.1's command, which takes the place of 2.0's
   `obeya create`:

   ```
   sudo industry annex apply obeya
   ```

   It must end with 0. If it says that Obeya is still starting, do not run it
   again before Obeya answers: its last line says how to see that. If it says
   that the workshop could not be asked,
   Obeya is installed but the workshop is not running: read
   `sudo incus exec workshop -- journalctl -u industry-workshop`, fix what
   it says, and run this command again.

6. Unset 2.0's key, which 2.1 reads nowhere, and remove the copy
   of it that 2.0's `workshop create` left in the workshop's container. The
   workshop reads `INDUSTRY_ANNEX_OBEYA_KEY` alone. The second command is for
   a release before v2.2.3, whose `workshop create` and `secrets unset` leave
   the copy where it is:

   ```
   sudo industry secrets unset INDUSTRY_OBEYA_KEY
   sudo incus exec workshop -- rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_OBEYA_KEY
   ```

   `secrets unset` restarts the units that read the shared layer:
   `industry-gateway.service` and `industry-loop.service`, so run it when
   that suits, as for any secret change. From v2.2.3 it restarts a running
   workshop too where that still holds a copy, which signs everyone out and
   ends the agent's sessions. Obeya does not restart.
   `secrets unset` keeps the previous copy of the shared layer at
   `/etc/credstore.encrypted/industry.env.previous`, which still holds
   `INDUSTRY_OBEYA_KEY`: delete it with
   `sudo rm /etc/credstore.encrypted/industry.env.previous` once the units
   run.

To check, as in "Obeya" above, that Obeya answers the workshop's ask. Step 5
must have ended with 0 as well: the Obeya of 2.0 also answers 401, so this
check alone does not show that the new one runs.

```
sudo incus exec workshop -- curl -s -o /dev/null -w '%{http_code}\n' http://obeya.<suffix>/bridge/<project>.json
# expect 401 without the key
```

**Going back to 2.0.** A host that goes back to 2.0 after step 1 or step 2,
and then gets Obeya's 2.0 settings back, starts Obeya again when 2.0 has
kept its pinned release: 2.0 keeps its releases under
`/var/lib/industry/obeya`, and its start reads a kept release before it asks
the code host, so no download is needed. Neither 2.0's off path nor 2.1 removes
that folder, and 2.1 keeps an annex's releases elsewhere, under
`/var/lib/industry-obeya`. A tag 2.0 has not kept needs the download, which
fails: 2.0 asks Obeya's releases of the name the repository had before it
moved, and the code host answers that name with a redirect alone. Then Obeya stays
off on 2.0 until the host moves to 2.1 again, or the operator places a
release's files by hand.

2.0 leaves the folder `/var/lib/industry-workshop-keys`, which 2.1 made, in
the workshop's container. Remove it if you stay on 2.0:

```
sudo incus exec workshop -- rm -rf -- /var/lib/industry-workshop-keys
```

**A host that already runs 2.1.** 2.1 loads no settings that hold one of
2.0's names for Obeya, so its settings hold none. If one comes back, by a
merge into the settings repository, 2.1 refuses the settings with the same
sentences. What its upgrade to a later release does then depends on the
release that runs it, because the running program drives the upgrade:

- A host on industry v2.1.0 still takes the names out by itself. Its
  upgrade checks a copy of the settings with the names already taken out,
  so the new release's check passes; once the upgrade's gates pass, v2.1.0
  takes `[obeya]` and the `obeya` line under `[workshop]` out of the
  checkout, says "settings rewritten" for each, and says that the checkout
  now differs from its repository. Make the same change in the settings
  repository in a pull request, and put the files back with `git checkout`
  once it is merged, or industry-pull cannot move the checkout. If the
  host is to run Obeya, write 2.1's names as step 2 says.
- A host on a later 2.1 release takes nothing out: its upgrade stops before
  anything changes, as from 2.0.

To keep Obeya's settings either way, write them in 2.1's names as step 2
says, in place of 2.0's, in one change before you upgrade: 2.1 reads 2.1's
names, so there is nothing to take out first. Check your clone with
`industry settings check --repo <your clone>`, merge, pull as in step 1,
and upgrade.

The settings of each state are in this repository, under
`crates/settings/tests/fixtures/obeya-from-2.0`: `on-2.0` before step 1,
`out` with 2.0's names taken out, `on-2.1` after step 2,
and `off` a 2.0 host with Obeya turned off everywhere and `[obeya]` kept.
The tests hold 2.1 to them, and the gate holds the released 2.0 program
to them.
