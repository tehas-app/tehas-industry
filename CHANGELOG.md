# Changelog

Industry's changes, one section per release, newest first. Industry 1.x kept no changelog; the notes of its releases are on the repository's [releases page](https://github.com/tehas-app/tehas-industry/releases).

## Unreleased

- `industry status` names each factory's adapter row, in its text and under `--json` and the gate's `status --json`: the loop asks `tehas plugin --json` beside the api question, on the api question's own cadence (every five minutes for a managed factory on its tag, every turn for one that is not), and keeps what the factory reports of its adapter in `adapter` of the factory's row (`api/status.schema.json`, `api/status.sample.json`, `api/status.records.json`): `row` with the tag, pin, digests and state the factory named, `none` when it named none, `unreadable` with the reason when the command did not answer or the answer did not read (one line of at most 200 characters, each control character shown as its escape), and `not_asked` for a snapshot written before this field. The read is only ever a read: industry pushes no plugin line and turns nothing on with it, and today every released factory refuses the command under the plugins hold, which its row says as `unreadable`, the true answer until the tehas release that ships the row. `adapter` is written always and a reader of the view may ignore it; the reading items of `factory-api` (`AdapterRow`, `AdapterState`, `plugin_args`, `Factory::plugin_read`) are building with the plugins, in the generator's `NOT_PUBLIC`. No command, flag, setting or route changes (#2506).

- The gateway's adapter listener names its own refusals: each `400` it answers itself, a request not of the protocol's form, carries `Tehas-Upstream-Error: protocol`. These are the refusals of its gate, a request body it does not take (over the cap, an encoding other than gzip or identity, gzip that does not inflate, a transfer coding other than chunked, a body that did not come whole), a request it cannot build again toward the supplier's host, and a request line too long or too slow. A `400` the HTTP parser sends by itself for a broken head carries no word, a supplier's `400` comes back without it and a `Tehas-Upstream-Error` a supplier sets is never passed back. `Tehas-Permissions` is read by its grammar on every route that carries it: one or more `name:level` pairs by single spaces, each name of `a` to `z` and `_` and at most once, each level `read` or `write`, at most 16 names; any other value is that `400`, before anything is minted or sent upstream. The listener stays building and off unless set (#1773).

- The gateway's adapter listener mints for the `adapter` class: a request to GitHub's API goes with an installation token the gateway mints as industry's App (`[github]` with `INDUSTRY_GITHUB_APP_KEY` in industry's secrets), narrowed to the factory's one repository and to exactly the permissions `Tehas-Permissions` names, which are GitHub's repository permissions alone. An organisation's or an account's permission name, a name the installation does not grant, or a level above its own, is refused with 403 and `Tehas-Upstream-Error: permissions` before anything is minted. Only a path that is the factory's repository or under it, read percent decoded once and compared in any case, is forwarded, and two routes off a repository. `POST /graphql`, GitHub's GraphQL endpoint, written exactly so with no query string, is forwarded with the minted token, narrowed to the one repository and the named permissions: GitHub refuses a write outside the one repository or beyond the named permissions, and a read of any private repository other than the factory's own, while a write inside them goes through. A GraphQL document can still read public repositories, public organisation, user and account data, and GraphQL's own search across them, as industry's App, on its rate limit, which the REST fence refuses; nothing parses the document. `GET` of GitHub's issue search is forwarded only when its query string holds no raw `;`, its keys are `q` once and `page`, `per_page`, `sort` and `order` alone, each of those four with a value of ASCII letters and digits, and its `q`, with `+` as a space and percent decoded once, is UTF-8 with no `%` left and is these words, each after one space: `repo:<owner>/<repo>` first, `repo:` in lower case and the owner and name of the factory's own repository compared in any case; then only `is:` or `in:` qualifiers whose values are lower case ASCII letters and commas, and words in quotes. A quoted word holds one or more of the characters the factory's blueprint search sends inside quotes: visible ASCII and non ASCII letters and digits, less a quote, a backslash, a colon, `;`, `=` and `&`, so no white space, no control character and no non ASCII character but a letter or a digit. Every other path, a repository by its id, an organisation's, GitHub's own, any other method on `/graphql` or the issue search, an escaped spelling of either or a word after it, a query string on `/graphql` and any other search among them, and every other query, a raw `;`, another or a second `repo`, `org`, `user` or `owner` qualifier in any case, quoted, negated, in a group or after other white space, a boolean word, a second `q` before or after the first, a word in quotes outside that class or one that does not read among them, is refused with 403 and `repository`, with nothing minted or forwarded, and a body that says the request is not a path of the factory's own repository, a search of it alone or the GraphQL endpoint written exactly so. GitHub's refusal or failure of a mint, an answer that does not say the token is narrowed to the one repository and those permissions, or one in a content coding other than identity, is 502 with `mint`, with nothing sent upstream and GitHub's request id kept in the record; the deadline cuts a mint as it cuts a forward. A token is kept in memory per factory and exact permission set until ten minutes before it expires, and never written to an answer or a record. With no App, or to a host that is not GitHub's API, `adapter` is answered 503 `not-served`, and a factory with an App of its own is answered 503 `own-app`. A key in the secrets that is not an App's stops the gateway with 78. The listener stays building and off unless set (#1773).

- The gateway's adapter listener serves `POST /v1/mint/cycle`: it answers the cycle's push credential, `{"token": ..., "expires_at": ...}` with `Cache-Control: no-store` and GitHub's request id as `X-GitHub-Request-Id`, minted for the factory's one repository and no wider than `Tehas-Permissions` and the cycle's bound (`contents` and `pull_requests` write, `issues` read; more is 403 `permissions`). It is minted for each request and never kept, and its record carries GitHub's request id beside `Tehas-Request-Id` (#1773).

- The gateway's adapter listener serves `POST /v1/signin/exchange`: a body of the spec's form, `application/json` of exactly `code` and `redirect_uri` (an `https` URL, its scheme in lower case, with no port or a port from 1 to 65535 and no fragment), is exchanged for the person's user token with the App's sign-in client, `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` in industry's secrets beside the App's key, at GitHub's web root alone, the code and the redirect URI as given, by `Tehas-Deadline`. It answers `{"token": ..., "expires_at": ...}` with `Cache-Control: no-store`. A code GitHub refuses in an answer of success by its word for a code wrong, past its time or used, `bad_verification_code`, is 502 `code`. A deadline that cuts the exchange is 504 `deadline`, or 503 `deadline` when no time is left to make it, and the upstream's own bound 504 `timeout`. Every other failure is 502 `signin`: a status not of success, read before any error word; GitHub's refusal of the gateway's own client (`incorrect_client_credentials`), of the redirect URI (`redirect_uri_mismatch`) or any other error word; an answer that does not read; and a token that never expires. Any other body is 400 `protocol`, and with no sign-in client a body of the form is 503 `not-served`. The record of each exchange, good, refused or failed, carries GitHub's request id, of 1 to 128 visible bytes as on the other routes, beside `Tehas-Request-Id`; the record of an exchange cut before GitHub answered has no request id. With `[gateway] adapter_listen` and `[github]` both set, one of `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` without the other stops the gateway with 78; without either setting the gateway does not read them, and one alone stops nothing. With both settings, `industry init` marks the gateway stale, so it starts again, when the App's key or either of the two changes. The client secret, the code and the token are never recorded (#1773).

- The gateway's adapter listener gets a name and a next certificate, building: `[gateway]` `adapter_name`, the host name factories reach it by, and `adapter_cert_next`, the certificate of the next rotation, read at load, as `adapter_cert` is, for its name, its key type and its pin, with no key of either file ever decoded. A name that is not a lower case host name or is an IP address in any spelling, a name without `adapter_listen` or a listener port of `0` with a name, a next certificate without a name or of the current key, and a certificate that does not hold the name exactly, or holds a wildcard over it, stop the command with 78 at load. So do a certificate whose key is not one the load takes (RSA of 2048, 3072 or 4096 bits with an odd public exponent of 65537 to 2^33 - 1, ECDSA P-256 or P-384 with an uncompressed point, or Ed25519; the load checks the key type, curve, RSA modulus size and exponent the certificate shows, and cannot see how an RSA key was made, so one the listener still refuses, such as one of more than two primes, is taken: for `adapter_cert` it is found when the gateway starts, and for `adapter_cert_next`, whose key the gateway does not load, only when the gateway is moved onto it as `adapter_cert`, after factories already hold its pin), a certificate section of either file that does not read, and a section of either file with no END line or begun inside another. `industry settings check` then says the two lines a factory is given, `TEHAS_ADAPTER_UPSTREAM=https://<name>[:<port>]` and `TEHAS_ADAPTER_UPSTREAM_SPKI=<current>[ <next>]`, in the shapes the factory takes; the push writes them only once the vendored kit's words list `adapter-upstream`, as the next entry says (#1773).

- The push (`factory create`, `factory upgrade` and the config check's render) writes a factory's adapter upstream, `TEHAS_ADAPTER_UPSTREAM` and `TEHAS_ADAPTER_UPSTREAM_SPKI`, only once the vendored kit's feature words list `adapter-upstream`. The signed v2.1.0-beta.1 kit's do not, so this writes neither line to any factory, and every factory keeps the App key path as before. Once the words list it, the pair goes only to a release at or past the vendored kit's tag, and a factory on an older release or on a tag that is no release keeps the App key path. It comes as a block of its own after the plugin block and before `TEHAS_MAX_CYCLES`, each value in double quotes so a current and a next pin set one value; an upgrade writes it after `tehas update` for the tag it moves to, and before the update only when the release the factory runs then is at or past the kit's tag too. `tehas setup` is then given no App key, no key file is pushed, every push that writes the pair, the push before `tehas update` included, removes both files of an App key an earlier setup can leave, `github-app.pem` and `github-app.pem.setup` (if setup does not take the new files, the install puts the key, `github-app.pem`, back, and the copy given to setup stays removed), and `TEHAS_GITHUB_APP_ID` is still written. With the word listed and no upstream to give (no `[gateway]`, no `adapter_listen`, or `adapter_listen` without `adapter_name`), create and upgrade stop with 78 before anything is pushed, whatever the tag, and nothing falls back to the App key. A factory's own `instance.env` whose text holds `TEHAS_ADAPTER_UPSTREAM` once quotes, backslash newlines and carriage returns are taken out is refused with 78 from this release, naming only the name it matched, never its value or the text after it: an assignment, an `export`, a `declare` or a `readonly` naming it, an `eval`, a value, a comment and a here document alike. The check reads the factory's lines as the push writes them too, each without its carriage return and without a line that sets only the app, and refuses with 78, by its number, a line whose last backslash the push would make go on to another line than in the file. The check guards against a mistake, not against a file crafted to pass it, as the factory's own checks of the file do, so a name the shell builds from pieces the text does not hold whole (a backslash inside it, an ANSI-C string, a variable) is not refused. `docs/contract.md` gives the order of a rotation: add `adapter_cert_next`, push every factory again, move the gateway onto the next certificate, then drop the old one. `factory upgrade --no-drain` pushes no pin: to push such a factory, drain it, run `industry factory create`, then undrain it, since create runs `tehas setup` again and does not drain on its own. With the word listed, `factory upgrade --no-drain` from a release that takes the pair to one that does not is refused with 78 before anything is touched, naming the upgrade without `--no-drain`, which drains and undrains the factory on its own. Adopter action: take any line or comment that holds `TEHAS_ADAPTER_UPSTREAM` out of a factory's `instance.env`; the beta.1 factory refuses a line that sets it already. No command, flag, setting, route or public name of the 2.1 surface changes (#1773).

## v2.1.0-beta.1 (2026-12-11)

The first 2.1 beta: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.1`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.1 kit, and it carries everything on the v2.1 line since v2.1.0-alpha.5. The two 2.1 beta sections of 2026-12-04 below never got a tag, so this is the first 2.1 beta that is one.

Adopter actions, in short: upgrade a test host by name (`sudo industry upgrade --version v2.1.0-beta.1`). In a factory's `instance.env`, take out any hand written `TEHAS_PLUGINS_OFF` line, since the settings check refuses it from this release beside the three plugin lines it refused already. Beyond naming the tag nothing needs doing for this section: the plugin list is building, the vendored kit's words do not list `plugin-fleet` so this release writes no plugin line to any factory, and the gate's `factory plugin-approve` is refused for every factory while the factory's approval command is built, so nothing turns on by itself. Each entry below says its own.

- The pages' UI oracle is set to disabled for this release (`prototype/oracle/enforcement`, tehas standard std4 R15): it may run and report, and it never fails a gate. Enforcement comes in a later release.

- The vendored tehas kit moves to the factory's signed tehas v2.1.0-beta.1 release, pulled with `cargo xtask tehas pull v2.1.0-beta.1` with nothing edited by hand and no lock line moved. Its features list gains `plugins` and `adapter` and loses nothing, and the settings tests read its `settings-rules.json` rows. (#1760)

- The settings push (the install, the upgrade and the config check) writes the plugin lines only once the vendored kit's `api/features.txt` lists `plugin-fleet`: `TEHAS_PLUGINS` with the whole `[[plugin]]` list, each entry `<name>=<url>@<commit>`, `TEHAS_PLUGINS_OFF` with the list minus what the factory turns on, and `TEHAS_PLUGIN_GRANTS_<NAME>` and `TEHAS_PLUGIN_ORIGINS_<NAME>` for each plugin the plugin record holds them for, each written quoted in a block before the size's line; an empty list writes nothing, and until the plugin page writes records every listed plugin goes off and ungranted. The signed v2.1.0-beta.1 kit does not list `plugin-fleet`, so this release writes no plugin line to any factory. `plugin-fleet` and `plugin-list` are needed nowhere: `NEEDED` stays at 16 words, the two are a list of their own, and a factory without them is managed as before, with no plugin line, no approval and no list. The push's reader of the record follows the record's move rule, so a yes left at a commit the pin moved away from counts for nothing when the pin comes back, until a newer yes answers the return. (#1760)

- `industry settings check` refuses three plugin things before anything is pushed: an `[[plugin]]` list longer than the factory's `TEHAS_PLUGINS_MAX` (the factory's own `count` rule, default 42), an entry the factory's own `plugins` rule would refuse at its load, and a plugin line set by hand in a factory's `instance.env`, `TEHAS_PLUGINS_OFF` among them: the three lines it refused already are refused with the fourth from this release. Adopter action: take any hand written `TEHAS_PLUGINS_OFF` line out of a factory's `instance.env`. (#1760)

- The gate takes a new word, `factory plugin-approve <p> <name> <commit>`, and refuses it everywhere for now: a factory whose tehas api lacks `plugin-fleet` is managed and takes no plugin approval, and every other factory is refused while the factory's approval command is being built (tehas-app/tehas-factory#3301); the gate parses the word and says the refusal. (#1760)

## v2.1.0-alpha.5 (2026-12-09)

The fifth 2.1 alpha: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-alpha.5`), since `latest` never points at a pre-release. An alpha carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It carries everything on the v2.1 line since v2.1.0-alpha.4.

Adopter actions, in short: upgrade a test host by name (`sudo industry upgrade --version v2.1.0-alpha.5`). A factory named like an annex's view site, `obeya-view` for Obeya, is refused now as one of industry's own names, so rename it before the upgrade. If the `[[plugin]]` list has an entry naming a plugin that comes with an annex's release, take that entry out, since the settings check and `annex apply` refuse it with 78. The gateway forwards the `none` and `person` classes only once a factory's `factory.toml` lists `[[adapter_origins]]` of its own, so nothing turns on by itself. Nothing else needs doing for this section. Each entry below says its own.

- The shell's menu frames each view of an annex's embedded plugin, read from the manifest in the copy industry vouched for, with tehas's vendored `<tehas-plugin-view>` on the annex's view site under the same message limits and confirms as a factory plugin's view, read only (every press is refused), for a person signed in; a page names in its `frame-src` only the path `/plugin/<name>/` on the view site of each plugin its menu frames, and nothing while it frames none, a plant's own list keeps its surfaces only, and a plugin view a plant lists that the vouched set lacks is left out and said

- Each annex with a release pinned gets a view site, `<annex>-view.<suffix>` (`obeya-view` for Obeya), where the workshop serves, for an annex on for at least one factory, the annex's embedded plugin files read only from the copy industry vouched for, a copy of root's that the workshop's user cannot change, checking each file against the digests industry wrote beside it on every serve, serving it only while the tag industry wrote beside it is the one the workshop's settings clone pins now, read from the clone's `industry.toml` at serve time, so once the pin moves the old copy is not served, `annex apply` pulls that clone after it swaps the new copy in and then reads the tag the clone pins: when it is the run's tag the new copy is served at once with no workshop restart, and when it is another the run says "the workshop's settings clone pins <x>, not <tag>: its view site serves nothing until it pins <tag>" and stops with 1, and a clone whose `industry.toml` cannot be read or parsed serves nothing, and answering 404 for anything else; a refused `annex apply` takes the old copy away first, whether the workshop runs or is stopped, and when that clear itself fails the run stops with 1 and says so, and the old copy is served only while its set still names the tag the settings pin; nothing frames them yet, and no factory may take that name.

- The gateway's adapter listener forwards the `none` and `person` classes, still building and off unless set: a factory's factory.toml takes `[[adapter_origins]]`, the interim list of the origins its requests may reach, each an `origin = "https://<host>"` with its `credential` flag. `person` reaches only an origin whose `credential` is true and forwards the factory's `Authorization` untouched, `none` only one whose `credential` is false and attaches nothing, and any other host is refused with 403 and `Tehas-Upstream-Error: destination` in every class, `adapter` among them; an empty or absent list refuses everything. An entry that is not `https://` and a host name alone, one written twice, or one without its `credential` flag stops the command with 78. The gateway runs 10.3's address checks on every address it connects to, trusts the webpki roots alone, follows no redirect, takes `gzip` or `identity` only and counts a body after it is inflated, honours `Tehas-Deadline`, and answers each failure of its own with 502, 503 or 504 and `Tehas-Upstream-Error`. Each forwarded request keeps its one line in `adapter.jsonl`, with `Tehas-Request-Id` beside the supplier's request id, even when the factory closes its connection first. `adapter` and the core-only routes still answer 503 `not-served`. None of it is on the 2.1 surface (#1773).

- The annex claim in an embedded plugin's manifest (`requires.annex.<annex>`) and the release industry's package reader passes on are now the pinned tag's `<major>.<minor>`: a plugin claiming `2.0` fits the tag `v2.0.0-rc.2`, and a three part claim, one written as the tag, a bare major and a wildcard are each refused. `vouched.json` gains `annex_release`, the `<major>.<minor>` that goes on to the factory, beside the tag it already keeps; the tag stays with the kept files. A pinned tag of another shape is refused with 78, as the settings check already refuses one. No command, flag, setting, route or other public name changes (#2527).

- `industry status` lists each annex's embedded plugins beside its release by name, and with `--json` each with its package's digest as the kept vouched set of the pinned tag carries it, never recomputed, with `delivered` false for all of them until a release says what the factories were given. An embedded plugin comes with its annex's release and has no setting of its own: a `[[plugin]]` entry naming one is refused with 78 with `<name> comes with annex <a>; it has no entry of its own`, by `annex apply` against the set it vouches for, before that set is written and before any machine, and by `industry settings check` against the kept set. A kept set that is there and does not read is said with its named fault: the status lists no plugins for that annex and shows the fault beside it (`plugins_fault` in `--json`). `industry settings check` (and so `industry upgrade`'s check) and `annex apply` refuse such a set with 78, naming the annex and the fault, only when the `[[plugin]]` list has an entry, which a set that does not read cannot rule out; with no entry the check passes and the fault stays in the status (#2527).

- The deploy guide's `[annex.obeya.release]` example now names Obeya `v2.0.0-beta.1`, whose signed declaration fits this industry: the tests hold the release's own declaration, `tehas-obeya-v2.0.0-beta.1-requires.json`, byte for byte, against the APIs industry serves, and the settings docs' example names it too. Obeya `v2.0.0-alpha.3` stays refused with 78, since it carries no declaration.

## v2.1.0-alpha.4 (2026-12-08)

The fourth 2.1 alpha: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-alpha.4`), since `latest` never points at a pre-release. An alpha carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It carries everything on the v2.1 line since v2.1.0-beta.2, the tag published as v2.1.0-alpha.2, and so everything v2.1.0-alpha.3 carried too.

Adopter actions, in short: upgrade a test host by name (`sudo industry upgrade --version v2.1.0-alpha.4`). Obeya v2.0.0-alpha.3 is refused by this industry with 78 because it carries no declaration, so set `[annex.obeya.release] tag` to v2.0.0-alpha.4 or later in the same settings change as the upgrade. Where `[annex.obeya.plant] memory = "vipune"` is set, set `memory = "local"` or take the line out. In a factory's `instance.env`, take out any hand written `TEHAS_PLUGINS`, `TEHAS_PLUGIN_GRANTS_<NAME>` or `TEHAS_PLUGIN_ORIGINS_<NAME>` line, and give `TEHAS_GITHUB_APP_ID` and `TEHAS_MILLWRIGHT_APP` each a line of its own. A caller of industry's routes reads a refusal's sentence from its `title`. Nothing to do for the sandbox work, since nothing calls it yet and no host changes, and keep any `[sandbox]` settings you hold, they are checked and let no one in yet, exactly as in beta.2. Each entry below says its own.

- 2026-12-05: Obeya's repository renames to `tehas-app/tehas-annex-obeya` at the owner's press. `provision::layout::OBEYA_REPO` reads the new slug, and the download, the reachability check and the debug filing follow it through the constant; the contract tests, the recorded samples, the route snapshots, the room page, the workshop prototype links, the contract rows, the deploy notes and the ui-layer spec name the new repository, and the filed-issue sentence says your account cannot open issues in it. The old address stays redirected while no repository is created under the old name, so a host on a released tag keeps downloading and filing. The product's name does not move: `OBEYA_PROGRAM` and the tarball keep the `tehas-obeya` spelling until the release-contract change.

- `industry factory add`, `industry factory set`, `industry pool set` and `industry factory upgrade --tag` follow no link into the settings checkout. A person runs these four as root on a host, and the checkout is the `industry` user's to change, so a link in it could lead a root read, or a root write, out of the settings and into any file on the host. Each command now reads and writes only the settings' own: the way to the checkout is walked as the settings' copy walks it, every folder and file below it is seen without following a link and opened as it was seen, and each write is staged beside the file and renamed over it, so a link is never followed and a name put in the file's place after the look is refused rather than written. What is not the settings' own stops the command with its path and exit 78, before a byte is read or a file is changed: a link, a folder or file another user owns, one anyone outside it can write, or a file with a second name (a hard link). The command's own read of the settings, before the change and after it, reads a copy of the reader's own, as root's loads read the checkout only from a copy, so a link anywhere in the tree stops the edit with its path. A written file keeps its owner, its group and its mode. A file copied from a tehas instance directory is taken only as a plain file, so a link among them is left out, not copied. Adopter action: the settings repository may hold no link and no file with a second name, as the settings' copy already asked; put the file or the folder itself in place of any of them. No command, flag, setting, route or other public name changes. The other parts of the issue, the workshop's git run as root, the tag bump's `git status`, the reads given the copy's folder by argument, and copies left under `/var/lib/industry-upgrade` by a killed command, are open (#2357).

- A sandbox's way to act on GitHub as the person is built, and nothing calls it yet, so nothing changes on a host: the industry's App gets a user access token for the person by GitHub's device flow, once, and makes a fresh one from its refresh token before the old one runs out. The person is shown a code and GitHub's address and approves the App there; the token can do only what both the person and the App may, on the repositories the App is installed on, and never comes from the person's own tools. The token must be of the person's own account, the login they connect with in any case of its letters, or nothing of it is kept. The refresh token is the one thing written: sealed per login with AES-256-GCM under a key the caller holds, in a folder that is the owner's alone, one file per login. A refresh token GitHub no longer takes, revoked or past its six months, is forgotten, and the person is asked again. An App whose user tokens never expire is refused, since such a token would outlive every sandbox. A poll keeps the longer interval GitHub asks for after a `slow_down` for the rest of the flow. An access token is renewed once it has ten minutes or less left, as the factory's own tokens are. Tokens never go on a command line, into an environment, into a log line or into a recording of GitHub's answers, and the buffers this code holds alone, the requests it builds, the sealed file opened, the token in clear and the key's bytes, are wiped before their memory is freed; GitHub's answers are wiped where nothing else holds them. With `[sandbox]` in industry.toml, `industry init` generates the sealing key, `INDUSTRY_SANDBOX_TOKENS_KEY`, into `industry.env`, once; it is building with the sandbox. No command, setting or route changes. deploy/README.md, "A person's own token", says what the App needs: its device flow switched on and its user tokens expiring (#1846).
- A sandbox is placed as a cycle is placed, and saved and removed when idle, and nothing calls either yet, so nothing changes on a host but one count: the loop counts each factory's sandboxes against its pool's ceiling, one place each, as it counts cycles, and gives cycles only the room they leave. A factory lists its sandboxes in `tehas status --json` only once its tehas ships `tehas session`, so today the count is 0. A sandbox is never a cycle of its factory's limit. Asked for a sandbox for a person on a factory, the industry reads every factory of the pool and starts one with `tehas session start` only where the pool has a place free; a full pool is a wait with a line that says what fills it, and so is a factory whose own machine is full or whose last sandbox for the person is being saved. The person's own sandbox, when it runs, needs no new place and takes the new token. A factory of the pool that does not answer places nothing. The one rule for a sandbox's life: it lives while it is used, typing or output in any pane or an agent at work or blocked, detached or not; after `[sandbox] idle` with none of that it is saved, its work pushed as the person to `sandbox/<login>/<date>`, and removed, and the person's next sandbox names the rescue branch once. A save that fails, an expired token among others, leaves the sandbox as it was for the next try. The person's token goes to the factory on standard input and nowhere else. Building with the sandbox (docs/contract.md, "What is building"); no command, setting or route changes (#1848, #1849).

- Who may enter a factory's sandbox is decided, by a rule nothing calls yet, so nothing lets a person in: a GitHub login enters only a factory whose sandbox is on, and only when GitHub says, asked at that connection as the factory's acting App on its product repository, with reads only, that the login's own account is a person's with write permission or more on the factory's product repository. Read-only and triage access, an App's account, a login GitHub has no account of, and any answer that cannot be read, a time out among them, are refused. Nothing is kept from one connection to the next, so a person taken off the repository is out at their next one. A person who is refused reads one line whatever the reason, except when GitHub did not answer; the reason is for the industry's log. The decision is a pure function in a new crate, `sandbox`, and no command, setting or route changes. (#1845)

- The vendored tehas kit moves to the factory's signed v2.1.0-rc.1 release, and then to its v2.1.0-alpha.2, which names the same commit, so the second move changes only the kit's pin and its manifest's tag and release lines. With the first move the GitHub ports industry reads take a filter on the issues closed since a time and share one code host handle; nothing a host sees changes.

- docs/contract.md carries a dated amendment of 2026-12-07: for the 2.1 pre-releases, a working upgrade path to the release candidate set takes the place of the add only public surface rule, the rule that unknown settings are ignored, and the frozen ports. The upgrade to that set migrates the settings, data, stores and pins, and nothing serves an old shape after it; add only binds again within 2.1.x after the 2.1.0 final. An alpha or a beta carries no upgrade path and no compatibility with 2.0 hosts, earlier pre-releases or older peers, so none goes on a running host.

- `serde_json` is locked at 1.0.157, the release that fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650. Only its version and checksum move; its dependencies are the same.

- The wizard's and the workshop's ticket links no longer fall back to the GitHub issue: with no landing origin they draw no link, and the shell's ticket page is the one address they build. Every reader of a release tag, the vendoring's tag guard, the remanufacture's newest tag, the millwright's title version and `industry upgrade`, reads it by one rule, so a tag whose number is written with a leading zero is a release tag nowhere (#1950, #1982).

- The GitHub adapter follows tehas-ports beta.2: its read of the issues closed since a time gives each issue's newest close, its part count and the pull requests that closed it, merged pull requests fill in each closer, and the health watch asks the ports for the ledger rule where it kept its own copy (#2024).

- The millwright names a precedent as `#<issue>` alone, with or without a comment of it, and builds no github.com address for it (#1950).

- The millwright's batch run reads the gateway key from its secrets file with the settings' one reader, so a comment after the value, and `export` followed by a tab, read as the shell reads them; an empty value is still refused (#2029).

- Industry reads a factory's `instance.env` by the grammar tehas sources it with, the shell's, everywhere: a line inside a here document sets nothing, and each assignment of a line with several counts. A file with no arrays, here documents or several assignments on a line reads as before. A factory whose `instance.env` sets `TEHAS_GITHUB_APP_ID` or `TEHAS_MILLWRIGHT_APP` on a line that sets another name too is refused, since industry drops only a line that sets one of them alone. A line inside a here document that read like a `TEHAS_*_REPO` assignment no longer adds a repository to the GitHub setup, a low security fix. Adopter action: give each of the two names a line of its own, or take it out (#2029).

- Industry versions the APIs it serves: `obeya`, `view-list`, `a2ui` and `gateway`, each `2.0`, in `api/versions.toml`. `industry status --json` lists them under `apis`, and every answer under `/annex/obeya/*`, a refusal at the door and the event stream included, carries them in the `x-industry-apis` header, for example `obeya=2.0,view-list=2.0,a2ui=2.0,gateway=2.0`. Within a major a change only adds; `cargo xtask api-versions` writes one record per version under `api/versions/`, and the tests hold the code to them (#2226).

- `cargo xtask api-versions`, with or without `--rewrite`, refuses to write again a record that a release candidate or release tag carries, or a missing record that `api/versions.lock` still names, and writes nothing; it says to move the API's version in `api/versions.toml` instead. An alpha or a beta tag locks no record. Where the tags cannot be read it is refused too, and says to run `git fetch --tags` (#2459, #2467).

- The shell's bar draws the views of every annex's view list, where it drew Obeya's alone, with the core's own items, in one order: by number, a tie by part and then by id. The core's items have their numbers: Industry 100, Sign in 200, Chat 300, the factories 400 and Room 500. A part's view that copies a core item is dropped, so a part never moves one. The `view-list` record holds the core's numbers, so moving one is a change of its major (#2098, #2227, #2460).

- The shell's menu draws Releases at 600 and New ticket at 700, after Room, for each factory that offers them: Releases where the factory has milestones, leading to that factory's releases page, and New ticket where the ticket wizard serves the factory, leading to its wizard page. With several factories each item names its factory. The host bridge keeps its own two items while the factory's dashboard is legacy (#2104).

- Every refusal of the wizard, of the workshop's call routes and of `/annex/obeya/*` is an RFC 9457 problem, `application/problem+json`, with `type`, `title` and `status`. The sentence is the `title`, byte for byte, and `type` names its kind: sign-in, forbidden, not-found, conflict, too-large, too-many, bad-gateway, unavailable, internal or bad-request by the status, the wizard's stale draft `stale`, and Obeya's own key-refused, not-a-reader, no-releases, not-on and grant-refused. A refusal's own members, such as the wizard's `sign_in` or the millwright's `ask`, stand beside the named ones. A call route that names nothing answers the problem `There is nothing here by that name.`; a page's 404 keeps its plain `Not found.` (#2093).

- A refusal says its sentence once, in its `title`: the `error` member that said it again beside the title is gone, and industry's own readers read the `title` alone. What is not a refusal keeps its `error`: the data of a stream's events, the 200 of `releases.unread.json` and the answers under a pool's `/v1`. Adopter action: a caller of industry's routes reads a refusal's `title` (#2187, #2465).

- `industry settings check` and `annex apply obeya` refuse `[annex.obeya.plant] memory = "vipune"` with 78 before anything is placed, since no Obeya builds the vipune memory yet; Obeya with it would not start. `annex apply obeya` installs nothing of vipune or its model, and a container that holds them from an earlier run keeps them and runs nothing of them. With `memory = "local"`, or no `memory`, nothing changes and no host applies Obeya again for this. Adopter action: set `memory = "local"` or take the line out (#2479).

- The Obeya pin, `industry::COMPATIBLE_OBEYA`, moved from v1.1.0-beta.2 to v2.0.0-alpha.2, the first Obeya that reads a refusal's sentence from its title alone, and then to v2.0.0-alpha.3, which reads the millwright's ask beside the title. The declaration below takes the place of the pin.

- industry.toml takes a `[[plugin]]` list, the plugins industry offers: each entry names the plugin (`name`), its repository (`repo`, an `https://` address with no user, password, query or fragment), its full commit (`commit`) and its `ceiling`, the most it may be granted. A malformed entry stops every command and is said with its place in the list and its key, never its value. Nothing reads the list yet; it is building (docs/contract.md, "What is building"). A factory's `instance.env` may not set `TEHAS_PLUGINS`, `TEHAS_PLUGIN_GRANTS_<NAME>` or `TEHAS_PLUGIN_ORIGINS_<NAME>`, since industry is to write those lines itself, so a hand written one is refused. Adopter action: take any such line out of a factory's `instance.env` (#1758).

- A path under `/annex/obeya/` that is not plain, a dot segment or an encoded slash, answers its 400 with the `x-industry-apis` header, as every other answer of the annex door does. docs/contract.md lists the annex grant's sentence, `The annex holds no grant for this route.`, as the fifth of Obeya's sentences, of kind `grant-refused`, and says industry 2.1 raises the 2.0 events `cycle.started`, `cycle.parked`, `cycle.ended` and `factory.limit-changed` and none of the 2.1 names `phase.*`, `question.answered` and `plugin.verdict`, which a later 2.x may add (#2457, #2471).

- The gateway takes the factories' adapter traffic on a listener of its own, building and off unless set: `[gateway] adapter_listen`, `adapter_cert` and `adapter_cert_key` in industry.toml, and `adapter_spki` in a factory's factory.toml, one or two sha256 pins of the factory's client key, the current one and the next. An address without its certificate and key, or the other way round, an empty list, more than two pins, a pin twice, a pin not in lower case hex, or a pin two factories share stop the command with 78. The listener speaks TLS 1.3, or 1.2 with AEAD suites alone, asks a client certificate whose key is one factory's pin, and takes one request per connection. It gates each request by version 1 of the upstream protocol and refuses what the protocol refuses with 400; nothing is forwarded yet, so a request that passes is answered 503 with `Tehas-Upstream-Error: not-served`. Each request is one line in `adapter.jsonl` beside the records file, never a header value, a credential or a body. None of it is on the 2.1 surface (#1773).

- The vendored tehas kit moves to v2.1.0-alpha.3, written from the signed release. A 2.1 factory's `status --json` names its harness version `versions.harness`, where 2.0 said `versions.rukas`, and adds `versions.manager`; factory-api reads either key into the same `rukas` value, so a 2.0 and a 2.1 factory both read, and a status that gives both keys is refused. Industry's own `status --json` keeps `rukas` until #2498. The kit also adds the adapter, remote, work order and plugin context, view and test schemas, the settings rules TEHAS_WORK_ORDERS, TEHAS_REMOTE_RUNNER, TEHAS_PLACEMENT, TEHAS_REMOTE_ROOM, TEHAS_LOCAL_SLOTS, TEHAS_REMOTE_CHECKIN_S and PI_ENSEMBLE_CHILD_EXTENSION_LOAD, and new tool pins, with pi-rukas on its 0.16 line; it drops the settings rules TEHAS_PLUGIN_LIMITS and TEHAS_PLUGIN_MODEL_DAY, `bases`, `image`, `status_unwritten` and the state `building` from `plugin --json`, and `bases` and `build` from the plugin review answer; and `console --json` now always gives `next`. Its command list drops `plugin call`, `plugin hook`, `plugin log --hook` and `plugin run`, and adds `plugin test`, the eight `remote` commands and `console --after`; the api flags gain `work-orders` and `remote-runner`; the status gains `title`, `queueTime` and `workOrder`, with `workOrder` also in the cycle, change and question events, the history, the export and the plugin context; and `versions.harness` gives the harness name, commit and image. Industry reads none of these, so nothing else changes on a host.

- `annex apply` reads the signed declaration an Obeya release carries, `tehas-obeya-<tag>-requires.json`, and checks it with Obeya's key as it checks the tarball. A release that carries no declaration, or whose declaration does not fit the APIs industry serves, is refused with 78 before any machine is touched, naming each API and both versions. A declared version fits when its major is the one served and its minor is no newer. Industry names no Obeya release any more: `industry::COMPATIBLE_OBEYA` and the 78 on another release go, and Obeya's `config.json` names the APIs industry serves as `industry_apis`. Obeya v2.0.0-alpha.3 is refused by this industry with 78 because it carries no declaration. Adopter action: set `[annex.obeya.release] tag` to v2.0.0-alpha.4 or later in the same settings change as the upgrade (#2105).

## v2.1.0-beta.2, never tagged (2026-12-04)

The second 2.1 pre-release: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.2`), since `latest` never points at a pre-release. It lists every change since v2.1.0-beta.1 that a host, an admin or a caller of industry can see. The Obeya this industry runs is tehas-obeya v1.1.0-beta.2 (`industry::COMPATIBLE_OBEYA`), the first whose vipune memory works, so the known limit of v2.1.0-beta.1, that a host keeps `memory = "local"`, is lifted, and with `memory = "vipune"` `industry annex apply obeya` installs vipune and its model itself. The settings take `[sandbox]` and check it; they are building and let no one in yet.

Adopter actions, in short: set `[annex.obeya.release] tag = "v1.1.0-beta.2"` in the same settings change as the upgrade; a host with `memory = "vipune"` lets its first `annex apply` after the upgrade reach GitHub's release downloads and `huggingface.co` (about 140 MB); and a factory named `sandbox` is renamed before the upgrade. Each entry below says its own.

- The settings take `[sandbox]`, a person's own session on a factory's line, and check it; nothing reads it yet, and nothing lets a person in. In industry.toml, `[sandbox] idle` is how long a sandbox may go with no screen activity before it is saved and removed: a span as `[alerts]` writes one (1m to 30d, in s, m, h or d), `"8h"` when not written, and never `"off"`. With the section there every factory may have a sandbox; a factory's own `[sandbox] enabled = false` in its factory.toml turns it off for that factory, and `enabled = true` where industry.toml has no `[sandbox]` is refused with 78. Any other key in either table is refused with 78. The settings are building (docs/contract.md, "What is building"), so they may change until the release that lets a person in. Adopter action: no factory may be named `sandbox` any more, the front door's `sandbox.<domain>`, whether or not `[sandbox]` is there; a settings repository with a factory of that name is refused with 78, so move it to another name before the upgrade (#1844).
- The Obeya this industry runs is tehas-obeya v1.1.0-beta.2, where it was v1.1.0-beta.1: `industry::COMPATIBLE_OBEYA` names it, and `annex apply` stops any other `[annex.obeya.release] tag` with 78, naming both versions, as before. The settings check's floor stays v1.1.0-beta.1. Obeya v1.1.0-beta.2 is the first whose `memory = "vipune"` works: v1.1.0-beta.1 kept every line as "-" and found nothing. So the known limit of v2.1.0-beta.1, that a host keeps `memory = "local"`, is lifted. With `memory = "vipune"`, `annex apply obeya` installs vipune and places the model Obeya reads (the next entry). Adopter action: in the same settings change as the upgrade, set `[annex.obeya.release] tag = "v1.1.0-beta.2"`. A host that ran `memory = "vipune"` with v1.1.0-beta.1 also stops Obeya and creates an empty file `/var/lib/tehas-obeya/shared/changing` in the container, so the next start rebuilds the shared store from `items.json`. With `memory = "local"`, nothing changes. deploy/README.md, "Obeya", gives the steps (#2363).
- With `[annex.obeya.plant] memory = "vipune"`, `annex apply obeya` now installs `vipune` 0.20.3 in Obeya's container, as `/usr/local/bin/vipune` with `libstdc++6`, the C++ runtime it is linked with, and places the embedding model Obeya v1.1.0-beta.2 reads, `BAAI/bge-small-en-v1.5` at the revision tehas-obeya's `crates/obeya/tests/vipune-samples/MANIFEST` names, read only, under `/var/lib/tehas-obeya/vipune-models/` with its ref file holding the revision and no newline. With `memory = "local"`, the default, nothing of vipune is downloaded or installed, and the apply is as before. Turning `memory = "vipune"` on is still a settings change alone: it changes Obeya's config, so the next `annex apply` downloads and places both. Industry pins the vipune release, the model's revision and the SHA-256 of every file it takes (vipune's tarball for each architecture, the program in it, and each model file), as strictly as it pins Obeya's release: vipune's releases carry no signature, so the pinned sums hold them. The files are kept in `/var/lib/industry-obeya/` (root's, mode 700), downloaded only when they are not kept with their sums, and seen to be root's alone with those sums right before they are installed; in the container the program is checked in place and the model is checked with `sha256sum` before it is moved where Obeya reads it. A placed model is kept only when all of it is root's, written by no group and no other user, and plain files and folders, seen before any of it is read, and its files have their pinned sums; anything else is replaced. The folder the model is put together in is removed on every run. A file whose sum is not the pinned one stops `annex apply` with exit 1 before any container is touched, naming the file and both sums. The host's `xz` unpacks vipune's tarball. Adopter action: a host with `memory = "vipune"` reaches GitHub's release downloads and `huggingface.co` on its first `annex apply` after the upgrade (about 140 MB), which applies Obeya again once; a `vipune` put in the container by hand is replaced with the pinned one, and so is a model placed by hand unless it is root's alone and checks out. A host with `memory = "local"` needs neither site. deploy/README.md, "vipune and its model", gives the details (#2364).

## v2.1.0-beta.1, never tagged (2026-12-04)

The first 2.1 pre-release: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.1`), since `latest` never points at a pre-release. It lists every change on the 2.1 line since v2.0.0-rc.1 that a host, an admin or a caller of industry can see: 2.1's own first, then the changes of the 2.0 line since rc.1 that 2.1 carries ("From the 2.0 line"). Industry is licensed under Apache-2.0, as the 2.0 line is since 2.0.2. Industry 2.1 makes Obeya the first annex: its settings move to `[annex.obeya]`, it is served at its annex door `/annex/obeya/` with the annex key alone, `industry annex apply` takes the place of `industry obeya create`, and each route under an annex's door asks a grant the admin writes for it. The Obeya this industry runs is tehas-obeya v1.1.0-beta.1 (`industry::COMPATIBLE_OBEYA`). Root reads Obeya's release, and the settings for every command that does not edit them, only from copies of its own. Each change that leaves a 2.0 name says its readers in [docs/contract.md, "Changed in 2.1"](docs/contract.md#changed-in-21).

Adopter actions, in short: a host that runs Obeya on 2.0 follows deploy/README.md, "Obeya from 2.0", before `industry upgrade`, and writes Obeya's grants in `[annex.obeya] grants`; scripts that run `industry obeya create` run `industry annex apply obeya`; a link or a file with a second name in the settings repository is replaced by the file itself; a factory below tehas v2.0.0-rc.1 moves to rc.1 or later first; and, since the settings value check and the secret shapes refuse more than 2.0's, the new release's `industry settings check --repo <your clone>` runs on a clone of the settings before the upgrade. Each entry below says its own.

- Industry is licensed under Apache-2.0, as the 2.0 line is since 2.0.2, where it said "All rights reserved": `LICENSE` is the Apache-2.0 text, the new `NOTICE` names the product and its two copyright holders, the workspace's `license` field is `Apache-2.0` where it was `UNLICENSED`, and the README's License section says the same (#2283).
- Root loads the settings and reads Obeya's release only from copies of its own. Every command that acts on the settings loads the settings checkout, which the `industry` user can change, through one function of the host's layout: run as root, it copies the checkout into a folder of its own in `/var/lib/industry-upgrade`, loads the copy, reads from it what the command reads of a factory's folder (its `instance.env`, its models, the files the workshop starts with, Obeya's release key) and takes it away when the command is done; run as another user, it loads the checkout itself, as before. So `init`, `init --units-only` (after every pull and at the end of every upgrade), `upgrade`, `settings check`, `doctor`, `github setup`, `github check`, `developer key`, every `factory` command, `workshop create`, `wizard create`, `annex apply` and every other command that takes `--repo` load only root's copy when root runs them, but the commands that edit the settings. Root still reads the checkout itself where a command edits it, as before: `factory add`, `factory set` and `pool set` write the settings in the checkout they are given and load it there before and after the edit (commands for a person's own checkout, not the host's), and `factory upgrade --tag` writes the new tag into the factory's `factory.toml` there the same way; and `workshop create` asks git for the checkout's origin and the folder of the settings in it. `industry upgrade` copies the checkout into `/var/lib/industry-upgrade/settings` and works out the rewrite from that copy. Every copy follows no symbolic link, so a link anywhere in the checkout, the checkout itself as a link, or a link in any folder on the way to the settings that another than root can change (the folders `settings_dir` names inside the checkout among them) stops the load with its path: a command stops before it acts on the settings (`doctor` names it among its problems), and the upgrade with nothing changed; each folder from `/` down is opened without following a link, and links in root's own folders, such as `/bin`, are followed. Every open in the copy follows no link and waits on nothing, and what it opened must be a file or a folder before a byte is read, so a pipe or a device put in a file's place is refused at once. A file with a second name (a hard link) is refused too, and a copied file keeps no write bit for others. The rewrite is written back into the checkout through the folders as they are opened, each seen to be the one the copy read, so a folder or a file put in another's place, a link or not, stops the write with nothing written. A written-back file keeps the owner and the group of the file it replaces, and its read and run bits and its owner's write bit, but no longer the write bit of its group or of others (nor a set-user or set-group bit). `industry settings check` and `cargo xtask config-check` copy the same way and refuse the same tree; run as root, `industry settings check` makes its copy in `/var/lib/industry-upgrade`, where it used the temporary folder. Adopter action: put the file or the folder itself in place of any link in the settings repository; for a link to a file or a folder outside the repository, copy what it names into the repository and commit it (a secret goes in with `sudo industry secrets set`, never in the repository); and put a copy in place of any file with a second name. `industry annex apply` keeps Obeya's release in `/var/lib/industry-obeya/<tag>`, root's, mode 700, where it used `/var/lib/industry/obeya/<tag>` in the `industry` user's home, and right before it installs the program it sees that the program and every folder above it is root's, is not a link and is written by nobody else, and that its bytes are the program of the tarball it just checked. The next run downloads the release once more; the old folder is no longer read and may be removed (#2359).
- `industry status` lists each registered annex under `annexes:`, one line each: the factories it is on for, the release industry runs of it, whether it answered the workshop's last ask for its view list, and how old that list is; an annex whose door answers 502, 503 or 504 for it did not answer. `industry status --json` carries the same as `annexes`, one object per annex with `name`, `factories`, `release`, `reachable`, `view_list_at` and `fault`, null where it is not known (api/status.schema.json). The workshop's Liveness panel on the landing page shows a row per annex after the parts, and an annex that did not answer counts as failing. Settings that register no annex list none, and nothing else in the view changed (#2272).
- `industry annex apply [NAME] --repo DIR --secrets DIR` takes the place of `industry obeya create`, with no alias period: with `obeya` it makes Obeya's container or brings it up to date, step for step as `obeya create` did, with the same flags and exits; with no name it applies every annex industry knows, which is Obeya alone; a name the registry does not hold exits 78 with `annex <name> is not an annex industry knows; the registry holds obeya`. `industry obeya create` and `industry obeya` are no command and exit 64 with the usage. On a host, `sudo industry annex apply obeya` runs it as root with millwright's layer, as before. The Obeya this industry runs is v1.1.0-beta.1, the first with the annex door (tehas-obeya#473): `industry::COMPATIBLE_OBEYA` names it, `annex apply` stops any other `[annex.obeya.release] tag` with 78, and the settings check refuses a tag below it with 78, naming both versions (the floor was v1.0.0-alpha.1). deploy/README.md, "Obeya", writes Obeya's grants as tehas-obeya lists them (`person`, `tickets.read`, `tickets.write`, `releases.read`, `releases.write` and `events`; no `queue.read` or `queue.write`), and "Obeya from 2.0" pins the new release in step 4 and runs the new verb in step 7. The surface's four 2.0 names of the verb are in the departures file, which holds all 51 of the change's names (#2115, #2263).
- Each route under an annex's door, `/annex/<name>/...`, now asks a grant the admin writes for that annex in `[annex.<name>] grants`: `person` for `take`, `who`, `signout` and a person's session, `tickets.read`, `tickets.write`, `queue.read`, `queue.write`, `releases.read`, `releases.write`, `events`, and the new `factory.read`, with which `GET` `tickets`, `activity`, `queue` and `releases` of a factory the annex is on for answer the annex as itself, with no person. A route the grants do not hold is refused with 403 and `The annex holds no grant for this route.`, the same sentence for every annex, after the key and before the rest of the request is read. `grants` stays empty unless written, and an entry with none reaches only `GET /annex/<name>/serves`: a host that runs Obeya writes `grants = ["person", "tickets.read", "tickets.write", "releases.read", "releases.write", "events"]` in `[annex.obeya]` (deploy/README.md, "Obeya"; docs/contract.md, "An annex's routes ask its grants") (#2271).
- The workshop has a shell. Every page draws the shell's foot, the version line, and every page that is not a frame draws its top bar too: landing, sign-in, chat, ticket, a factory's page and milestones (the Releases view is always framed by the factory's dashboard, so it draws no bar). The bar holds Industry, Sign in while no one is signed in, Chat and one entry per factory once someone is signed in, then, for a person signed in, the menu views of the kept view lists, then the room. A view is drawn only at an address on the site itself, so a list cannot put a link to another site in the bar. The landing site serves a factory's ticket page inside the shell at `GET /f/<factory>/t/<n>`, with the checks of the host site's `/ticket/<n>`: signed out it is the sign-in, which comes back to the page; a factory with no ticket pages answers 404, and a number that is not an issue's answers 400. A workshop with no sign-in has no such page. The page reads and presses through `/api/<factory>/ticket/<n>` on the landing site, with the chat site's answers and person checks, and a press without the landing site's own `Origin` is refused with 403. `/api/factories` names `tickets` for each factory, the shell's ticket address without the number, or null without a sign-in or ticket pages; the chat's queue links an issue there, and to GitHub when it is null. A factory's `/host/ticket/<n>` still answers 303, now to `<landing origin>/f/<factory>/t/<n>`, where it led to the host site's own `/ticket/<n>`, which keeps working. On the landing site, `/chat` and `/chat/<factory>` lead to the chat site (with no sign-in set up there is none, and they answer not found), and `/room` is a stub page that says the room is not available here yet. The chat tabs are addresses: a tab pressed adds `/chat/<factory>` to the history, and back walks them (#2098, #2313).
- Industry's pages link a ticket straight to its new page in the shell (the entry above), `/f/<factory>/t/<n>` on the landing site, as the chat's queue does: the milestones and the Releases view, the Millwright activity and Achievements panels, and the wizard's offer of an open issue. They linked `/host/ticket/<n>` on the factory's own site, which redirects there and keeps doing so for the dashboard. A factory with no ticket pages has its issues linked to GitHub in the milestones, where the old link answered 404 (#2098).
- Obeya is served at its annex door with the annex key alone, with no alias period: its 28 routes answer under `/annex/obeya/` (`GET /annex/obeya/serves`, `POST /annex/obeya/take` and the rest, unchanged in method, body and answer) and not under `/obeya/`, where a person signed in is answered 404; its key rides in `x-industry-annex-key`, beside `x-industry-annex: obeya`, both on Obeya's calls and on the workshop's asks of Obeya, and the key in `x-industry-obeya` is refused with 401; the key is `INDUSTRY_ANNEX_OBEYA_KEY` alone, which `industry init` generates, `workshop create` gives the workshop and `annex apply obeya` writes for Obeya's unit, and a workshop holding only 2.0's `INDUSTRY_OBEYA_KEY` does not start (78, naming the new variable). Caddy lets Obeya's address reach `/annex/obeya/` alone. A host coming from 2.0 unsets the old key at the end of deploy/README.md, "Obeya from 2.0". tehas-obeya follows in #473; the 30 departures are in docs/contract.md, "Changed in 2.1" (#2263, #2311).
- github-client's `ports::text` is private to `ports`, and its items are named through `github_client::ports` with the same names and behaviour: `mark_of`, `label_of`, `markers_of`, `read`, `blocked` and `write`. A reader of `github_client::ports::text`, the end-to-end tests among them, names `github_client::ports` instead (#1985).
- `industry upgrade` no longer stops when the new release's settings check passes on settings this release cannot read: it hands the rest of the upgrade to the new release's own program, the one it checked by its `.sha256` and signature and ran for the check, as `industry upgrade --continue vX.Y.Z` (the version the host ran). That program reads the settings and finishes the upgrade with the same rollback, so a later release can rename a setting without a hop. The entry is refused, with nothing changed, anywhere but the upgrade's work folder. A rollback after the hand-over puts back a release that cannot read the settings: the error says its units did not come back and what to do. The `--project` given to the upgrade is handed over too. A hand-over ended at its 4 hour bound says the host may be half swapped and how to finish. The upgrade now downloads and unpacks the release, and copies the settings for its check, in `/var/lib/industry-upgrade`, root's alone, where it used `/var/lib/industry`, the `industry` user's home; root runs the release's program only once it has seen that the program and every folder above it is root's, is not a link and is written by nobody else (#2337).
- `vendor/tehas` is the signed tehas-factory v2.0.0, pulled by `cargo xtask tehas pull v2.0.0`, and the front pin is v2.0.0 (`cargo xtask tehas front v2.0.0`): the copy 2.0.0 to 2.0.2 ship. With it the pause is the host flag alone, as in 2.0 since rc.2: a `tehas:pause` label on a control issue stops nothing, the pause alert names `tehas pause` and `tehas resume` only, and a new factory's `instance.env` has no `TEHAS_CONTROL_ISSUE` line. Adopter action: `factory_api::LOWEST` rises from v2.0.0-alpha.1 to v2.0.0-rc.1, as in 2.0, so `industry settings check`, `factory create` and `factory upgrade` refuse a factory below rc.1 with 78; move it to rc.1 or later first, and follow the pause steps of docs/contract.md, "The pause is the host flag alone" (#2161, #2250).
- A host that runs Obeya on 2.0 now has a path to 2.1: deploy/README.md, "Obeya from 2.0", before `industry upgrade`. On 2.0, Obeya is turned off and 2.0's names for it are taken out; the signed upgrade runs as it is, and a rollback puts 2.0 back on settings 2.0 reads; on 2.1, Obeya's entry is written and Obeya started again. Obeya is down from the first step to the last, and its state is kept. The settings check's sentences for 2.0's `[obeya]` and `[workshop] obeya` name that section, and say that a factory's `obeya = false` is `annexes = []`, since a factory with no list takes industry.toml's. The gate checks the guide's settings with the signed v2.0.0 release as well as with 2.1 (#2335).
- Obeya's settings are its annex entry, with no alias period: `[annex.obeya]` holds its `url` and `listen`, the new `[annex.obeya.plant]` table holds its `model`, `pool`, `attachments` and `memory`, its limits and its pin are `[annex.obeya.limits]` and `[annex.obeya.release]`, and `annexes = ["obeya"]` under `[workshop]`, in industry.toml or a factory.toml, turns it on where `obeya = true` did. 2.0's `[obeya]` and `[workshop] obeya` are not read since 2.1, not even as a fallback: the settings check refuses each with 78 and one sentence that says what to write, so `industry upgrade` stops on them with nothing changed. Nothing rewrites the files. The `config.json` industry writes for Obeya is the same, byte for byte. `api/surface-2.1.txt` is now the list `cargo xtask surface` writes, `api/surface-2.0.txt` is 2.0's list as released and never written again, and `api/surface-2.1-departures.txt` names each 2.0 name 2.1 removes; docs/contract.md, "Changed in 2.1", lists them with their readers (#2263).
- The settings value check reads more of what it passed before. A word glued to an expansion after an `@`, a `:` or a `/`, as in `NOTE="--password ${TEHAS_X}@MadeUpPassw0rd"` in `instance.env` or `millwright.env`, is the file's own and is refused, unless it is written as a part of an address: a host name, a port or a path word, in lower case. What follows the `@` that ends a URL's userinfo is the URL's host, port and path however it is written, so `https://user:${TEHAS_PASS}@github.com/MyOrg/repo.git` and `redis://:${TEHAS_PASS}@redis-01:6379/0` still pass. Elsewhere a word with a capital letter, or with a run of six or more letters and digits mixed and no dot, is refused: write it in lower case, or move it out of the file. A key written twice in a committed JSON file (`models.json`, `settings.json`) is now read at each value it was given, where only its last value was read, so `{"note": "ghp_...", "note": "x"}` is refused naming `note` (#2009).
- The wizard's children (git, vipune) are now given `ALL_PROXY` and `all_proxy` when the wizard has them, whole, as they are given the other proxy names: git reads the all-purpose proxy name through curl, so a host routed by it alone lost its proxy for the wizard's checkout. A proxy name outside the list, such as `FTP_PROXY`, still reaches no child (#2295).
- The wizard's memory search now asks the installed `vipune` its version once (`vipune version --json`) and searches only with the version the vendored factory pins (`VIPUNE_VERSION` in versions.env, which also fixes the embedding model). A vipune of another version, or one that does not say its version, turns memory off: the wizard logs both versions once, and the `search_memory` tool answers no results with an `off` sentence that says why, where it used to read whatever that vipune found. A vipune that is not installed reads as empty, as before (#2292).
- `industry-workshop` now asks each registered annex for its view list at the `url` of its `[annex.<name>]` entry, where it asked Obeya under `[obeya] url`: each annex is asked through the bridge's own door under its own site's name, and its list is kept, aged and said under its own name, so one annex that fails leaves the others' views as they are. With `[annex.obeya]` written the views shown do not change. Obeya run from `[obeya]` alone, with no `[annex.obeya]` entry, has no registered url: its entry says no views and `unreadable` until the entry is written (#2262).
- The workshop's landing page and `/usage.json` keep the count of record lines that did not read and no longer show their error text: that text can come from any line of the records file, and the landing page serves it to anyone. Nothing on the gate side changed, so `industry usage` still prints the text (#1133).
- `POST /obeya/f/<factory>/ticket/<n>/comment` now takes an optional `key` in its body, Obeya's own id for one press: a repeat of the same person, ticket and key answers the first post's url and posts nothing more, a repeat whose first post has no end yet posts nothing and is told the comment is on its way, and the same key on another ticket or from another person is its own entry; a call with no `key` presses as before, so an older Obeya is unchanged (#2223).
- `industry-millwright` now reads the whole environment through the one reader before a verb runs: a variable whose name starts with `MW_` and whose name or value is not UTF-8 stops every verb with exit 78, naming it and never printing its value. Before, the verbs that read their settings one at a time (`reserved`, `pseudonym`, `mem`, `file-issue`, `audit-agent`'s own reads, and the site verbs' API root) read such a setting as unset and ran on. `file-issue` in an audit's agent with such a `MW_AUDIT` now stops with 78, where the audit read as unset and the write was filed; with `MW_AUDIT` set it refuses the write with 77 as before (IND-G10 A7, #2013).
- The gateway config refuses a model server URL a request cannot be made with (a path holding `<`, `>` or a backtick), with exit 78 and a why; `handle` answers the 400 `cannot forward this request` and records it, where the connection task used to panic, and a `GET models` call goes on past a server with such a URL, as past one that does not answer (#2119, #2126).
- `industry-workshop` with Obeya set now asks it for its view list (`GET /view-list` under `[obeya] url`) every 30 seconds: a part that is down or slow keeps the views of its last good list until 120 seconds past that read, a list that is refused (a version the reader does not know, a body that is not a list, or text that hides words behind invisible characters) or comes bigger than the cap leaves that part's views out, a body that breaks mid-read keeps the last good list until it ages out, and a failed ask is said once per kind. A field the typed view shape does not name is not the shape: that view is left out and said, the rest kept. The poll writes what it keeps to `view-lists.json` under the workshop's own state, and `industry status` now says the kept lists, in the text and under `--json`, reading that file on the host read-only through the machine port: one entry per part with its views, the second of its last good read and the kind of its last failed ask; a part whose list was refused shows no views and its fault, an absent file is the empty list, and a file that does not read says so with one `unreadable` entry. `--repo DIR` names the settings the lists are read against, none named the host's own; settings with no `[workshop]` say no lists and ask nothing of any container. Nothing draws views from the kept lists yet (#2097).
- `industry-millwright` now reads the process environment once per run: the `factory` verb's settings map is the same scan every other verb reads, where the factory verb scanned once for itself and again for the verb it hands over to. The audit agent still reads the environment raw for its child, as a forbidden path can hide in a variable that is not UTF-8, which the one scan leaves out (#2131).
- The one error shape (RFC 9457) answers calls, part 1 (#2093): a call to the gateway on a path that is no pool's `/v1` path is refused with 404 as `application/problem+json`, `{"type": "urn:tehas:industry:not-a-pool-path", "title": "not a pool's /v1 path", "status": 404}`, the sentence kept under `error` too while the readers move to `title`. The gateway's answers under a pool's `/v1` keep the shape model clients and SDKs read, and a model server's answer still passes as it came. The workshop's loopback relay to pi now says `text/plain; charset=utf-8` on its own refusals, which it sent with no content type at all.
- The external routes have a document: `api/openapi.yaml` (OpenAPI 3.1) lists every route the public route table answers, with the `api/` schema documents named in it, and a test fails when the document and the router list different routes either way, each way named, or when a sample in `api/` does not pass the schema the document names (#2092).
- `industry-gateway` now says the step that failed and exits 1 when its serving could not start or stopped: `gateway: socket hand-off: ...` and a failed exit, where one printed `accept:` line and exit 0 hid a gateway that had never answered, so the unit's `Restart=on-failure` never came. An upgrade ask from a caller answers as the same request answers without it, as it did: the serving takes the connection's upgrade road and no arm answers an upgrade, so nothing a caller sees changed (#2182).
- `industry-gateway` now exits failed, with `gateway: serving returned`, in the case its serving ever returns: `axum::serve` is handed no shutdown and its run answers never, so the arm that answered success could only hide a gateway that had stopped answering without an error to name. A stopped serving keeps its words and exit 1 as before, and the unit's `Restart=on-failure` takes the returned serving the same way (#2191).
- The settings value check and the gate's secret shapes refuse more than before, so a value that passed on 2.0 can now stop `industry settings check` and with it `industry upgrade`, with nothing changed. A name's value of five or more characters with a digit and a letter, a name whose last word is capitals after a lower case prefix (`config.API_KEY=abc`), and a value written quoted now read as a secret; the same reading holds for millwright's `file-issue` and the wizard. Three shapes still pass, as nothing tells them from prose: a lower case name with a value with no digit, a `Bearer` word with no digit, and an `Authorization` value with no scheme and no digit. Redact masks a whole PGP block, the encryption headers of an old PEM key and a key body cut under a log prefix, and reads a dotted host name as a host where it took it for a JWT. Adopter action: run the new release's `industry settings check --repo <your clone>` on a clone of the settings before the upgrade, and move a value it refuses into industry's secrets (#2007).
- The wizard's children, `git` and `vipune`, now start from an empty environment and are given only the names of a written list the wizard has: `PATH`, `HOME`, `LANG`, the proxy names, `SSL_CERT_FILE`, `SSL_CERT_DIR` and `GIT_SSL_CAINFO`. They were given the wizard's whole environment less the names known to hold a secret, so a name off the list no longer reaches them (#2011).
- The host's read of a file in a factory's machine now caps the command's standard error as it capped its standard output: a guest command that keeps writing to standard error is ended one byte past the cap of one megabyte and the read is refused, naming standard error whether its first line or a later one ran past. The host kept what it wrote until the command's time limit ended it (#2175, #2194).
- One press of a ticket's comment from Obeya posts the comment once. Two repeats of one unfinished press could post it twice: now one posts, the other posts nothing and is answered 409, and the next repeat of the key gets the posted comment's url. A press with no key is its own press, as before (#2279).
- Smaller changes to the tools and the dependencies: `cargo xtask`'s release fetch makes its temporary file new and private (mode 0600), refusing a file or a link already at the name, retries into that file instead of adding to a partial one, and keeps the release workflow's TLS floor, TLS 1.2 or newer over https (#2080, #2296); a recording of GitHub's answers scrubs every shape redact finds (#2012), and a kept `Link` header takes the cuts a `Location` answer gets (#2303); the lockfile takes the patched calamine of RUSTSEC-2026-0628 and an unyanked pin-project-lite (#2315), and the dependency advisories are triaged on one page beside the checks (#2287).

### From the 2.0 line

The 2.0 line's changes since rc.1 come to 2.1 as they landed there, so a reader of this file from rc.1 meets each of them here. The 2.0 line's own sections and release notes say each in full.

- As in 2.0.0-rc.2: a factory may name its cycles in place of a size, and a larger size is given to a running machine after the pull (#2087); a pool's ceiling is optional, and the only pool then takes the machine's CPUs less two (#2085); the settings remote may be ssh.github.com over port 443 (#2077); the refill takes the skip set, so a skipped issue never enters next again (#2076); a waiting deck that cannot be read is kept, not written over (#2068); the secrets' mode rule refuses special bits and reads only a regular file, and the MCP key file is read by that same rule (#2064, #2074); release downloads retry transient failures before they fail (#2078); a factory's status is read without the pause label, and provision, millwright and the milestones stop using the control issue (#2061, #2062); the contract collapses duplicate removed-setting rows and fills three gaps (#2079). The rest of the control issue's retirement, and the rise of the lowest factory release to v2.0.0-rc.1, come with the signed tehas-factory v2.0.0 above (#2161).
- The loop sends limit reductions first and holds back an increase that a failed reduction would pay for, so a pool no longer starts more cycles than its ceiling when a reduction fails. A factory it cannot read counts at its last cycles and every limit sent to it that may still last, and for two minutes after the loop starts no increase goes into a pool while one of its factories cannot be read: the log says `<name>: limit held at N:` and why (#2169, #2207). Three more cases stay under the ceiling: a factory lowered while issues wait counts at its old limit until a read shows the reduction, and the log says `<name>'s reduction not yet shown`; a limit sent counts from when its send returned, not from the start of the turn; and a ceiling lowered while another factory's reduction fails cuts a limit being sent down to what the factory runs (#2213). As in 2.0.0 and 2.0.1.
- When the gateway loses usage records, it keeps the loss as a gap in `gaps.jsonl`, and the loop holds every budget, the day budgets too, until a person reconciles the gap with `industry usage reconcile --from <time> --tokens <n> --repo DIR --state DIR` (deploy/README.md), so lost spend is no longer undercounted (#2170). The loop keeps the gaps it has seen in `loop.json` and holds a gap's budgets across a gateway restart, so deleting or mending `gaps.jsonl` no longer releases a hold, and only the gateway makes the gaps lock file: a read or a reconcile never makes it (#2211). As in 2.0.0 and 2.0.1.
- The gateway bounds an unfinished server-sent event at 1 MiB. Past it the answer passes through unmetered, and its record says the usage is unknown, `too_big`, never zero (#2171). The whole events of the read that crosses the bound are still read and stripped, so the usage chunk the gateway asked for no longer reaches the caller there (#2206). As in 2.0.0 and 2.0.1.
- `industry upgrade` no longer panics when it fetches its downloads (`Cannot start a runtime from within a runtime`), which kept a host from upgrading itself: the fetch runs on a thread and a runtime of its own (#2297). As in 2.0.2.

## v2.0.0-rc.1 (2026-11-30)

2.0.0 release candidate 1, since v2.0.0-beta.6. It is a candidate for the 2.0.0 release, for a test host only: name its tag to upgrade one, since `latest` never points at a pre-release. It closes the secret exits (IND-G10): a new crate, redact, is the one owner of what a secret looks like, and the settings check, file-issue, the workshop's exits and chat, Obeya's routes and the millwright's helper ask it. It vendors tehas v2.0.0-beta.2. It ships with two written limits, below: five Incus write bounds that are not measured on a real host, and the end of support for tehas-factory 1.4.x and tehas-obeya 0.6.x 30 days after the finals. The merge trains #1974, #1989, #1991, #1993, #1998, #2002, #2005, #2018 and #2022 carried the pull requests named here. #2041 carried the candidate's fix-before-tag list (#2026) in one batch.

### Written limits

- Five of the Incus write bounds that came with v2.0.0-beta.6 (#1963) are not measured on a real host: `RESIZE_BOUND` (a resize), `NIC_BOUND` (a change of a machine's network device) and `PROGRAM_MOVE_BOUND` (a program's move into place) at 2 min, and `PROBE_LAUNCH_BOUND` (the bridge probe's launch) and `PROGRAM_PUSH_BOUND` (a program's push into a machine) at 5 min, in provision/src/machines/call_bounds.rs. Each is sized from what its write does. A write that takes longer than its bound fails closed: the step stops, its line names the bound it ran past, such as `incus: no answer in 120s, the bound on a resize`, and the write counts as one that may have happened. docs/contract.md says so where it describes the bounds.

### Support

- tehas-factory 1.4.x and tehas-obeya 0.6.x get security fixes only for 30 days after the finals of the 2.0 trio. Then their support ends (OD 28). docs/contract.md says so in "Changed in 2.0".

### Settings

- `industry settings check`, and every command that loads the settings, now checks values as well as names. A value that looks like a secret, in industry.toml, the top `models.json`, or a factory's `factory.toml`, `instance.env`, `millwright.env`, `models.json` or `settings.json`, stops the load. Before, only a name that looked secret did, so `NOTE=ghp_...` in `instance.env` or a token in a `settings.json` string under a plain key passed. The shapes are redact's: GitHub's, GitLab's, Slack's and AWS's tokens, a model key's `sk-`, a private key block, a JWT, `Bearer`, an `Authorization` value, a password in a URL and the value of a name that names a secret. A key that looks like a secret counts too. The refusal names the file, the key (or the line, for a token in a comment or outside any variable's value; for a key that looks secret, the key it stands in) and the shape, never the value, and the load stops there, before any check that prints a value. A host whose settings repository holds such a value now stops at check: move the value into industry's secrets. That includes a commented-out line such as `# GH_TOKEN=...` with a value after the `=`. In `instance.env` and `millwright.env`, a span that looks secret is taken as read from elsewhere when the file runs, and is not a secret, when it holds `$NAME` or `${NAME}` and, with each taken out, only quotes, spaces and `Bearer`, `Basic` or `token` are left, as in `Bearer ${NAME}` or `--token ${NAME}`. That holds inside single quotes too, where the shell does not expand it. After an expansion, a span is read on through the characters a credential word holds, letters, digits and `_-.+=~`, so a word written straight after it counts, as in `--password ${NAME}word`, and punctuation after it does not, as in `https://user:${NAME}@host`, `{"apiKey":"${NAME}"}`, `"Bearer ${NAME}";` or `${NAME}/path`. Any other word in the span counts too, as in `password=MadeUp${NAME}` or `Authorization: Bearer MadeUp ${NAME}`. A word before the span, such as `apiKey:` or `Authorization:`, is not part of it. A name that redact takes for a secret, as in `$ghp_...`, is no expansion, and the default or alternative of an expansion, as in `${NAME:-ghp_...}`, is checked on its own. An ssh public key is not a secret either: `sk-ecdsa-sha2-nistp256@openssh.com` names a key type, not a model key, and only a word that starts `sk-` gives way before `@openssh.com`. A URL with a password, or with a key in its query, was refused before with the URL in the message; the message now names the key and not the URL. A TOML file that does not parse has what looks secret in its parser's message hidden, and a JSON file that does not parse is refused, industry's own `models.json` among them, which was not read without a `[gateway]` (G10 N7.2 X13, slice S6, #2006).
- The value check also refuses a token joined to a word before it, as redact's gate refuses it: a GitHub token's or a model key's prefix inside a word with 20 or more letters, digits, `_` or `-` after it, as in `NOTE=abc_ghp_...` or `NOTE=x-sk-...` in `instance.env` or `millwright.env`, in a comment there too. These passed the check before, while the same text in a TOML or JSON value was refused. A hyphenated word with `sk-` inside, such as `task-` and 20 or more after it, is refused as well, as it is in a TOML value: write it in other words, or move it out of the file. A prefix followed by an expansion, as in `abc_ghp_${NAME}`, still passes (G10 audit A1, #2014).

### The disk guard, the history read and adopt

- The disk guard, the gate's `factory history` and `factory adopt` now check a factory's `tehas api` the way the loop does, with `Api::check_manageable`, where each checked one word of its own: `cycle-writes` and `history` for the guard's reads, `clean` for its cleaner, `history` for the gate and `state-move` for adopt. Every tehas industry manages lists all of them, so no supported factory sees a change. A factory that lacks any word industry needs is asked nothing more: the guard says `<factory>: not managed: the factory lacks "<word>", so it was not asked` once, no longer twice when it also lacked `history`, and names no writer there; its cleaner is not run, with the same reason; the gate prints no lines and exits 1 as before, and logs `not managed: the factory lacks "<word>"`; adopt refuses before anything stops, with `not managed: the factory lacks "<word>"; move the machine to a release industry manages first`. A history read that tehas refuses with `the factory lacks "history"` is now logged as any other refusal, with what tehas said; the gate's output and exit status do not change. A `disk.json` written by 1.0 for a factory without `cycle-writes`, which holds `"via": "feature"`, no longer reads: the loop holds until the guard's next turn, which writes a finding that reads with its steps counted as unknown, so a hold step between its undo line and its line stays on until the disk is back under the undo line (I12, #2020).

### Adopt and the cleaner ask the factory API

- `industry factory adopt` compares the store on the machine with the source's through `tehas state check --json` on each side, where it ran the store's own `libexec/store check` in the factory's tree. A machine whose `tehas api` does not list `state-check` is refused before anything stops: `the machine's tehas lacks "state-check"; move the machine to a release industry manages first`. Every tehas industry manages lists it. A store that fails its check stops the adopt with `the state is on the machine, but tehas state check --json on the machine: exit 1: <tehas's words>` (or `on the source`), where it read a report out of the store's own answer (#2041).
- The millwright's `factory clean` runs the factory API's `tehasbot clean` with its arguments from factory-api. The cleaner's standard error now comes on whole, and the last 60 lines printed are its standard output alone, where both were folded into the 60. The exit is the cleaner's, as before (#2041).

### The wizard's limits fail closed

- The wizard counts a message before it is kept and a filing before the workshop is asked. When it cannot write the count, it refuses with 503: `The wizard cannot count this just now, so it did not go through. Try again soon. Your draft is kept.` Before, a failed count was dropped and the message or the filing went through, so the per-person limits failed open. A filing the workshop answers with 400, 401, 403, 404 or 422 made nothing, and its count is given back. Any other answer keeps it counted, since the issue may exist: a timeout, a 5xx, a 409, or a 200 or 201 without a number. A filing whose count was kept that way can meet the daily limit on a retry until the next UTC day; #2039 keys the count to its draft in 2.1 (G10 E1, #2041).

### Time limits

- The workshop's relay to the gateway gives up when the gateway's answer has not started within 120 s, with a 502, `the gateway did not answer in time`. A body that has started is not cut. The gateway bounds each model server's head at 30 s, so this is reached when the gateway itself hangs, or on a model list when two servers hang (#2041).
- Each of `industry remanufacture`'s git reads stops after 10 minutes. A git that does not answer is a failure, exit 1, not the refusal of a clone that is not one (exit 78). The `git cat-file --batch` stream has no limit yet, #2034 (#2041).

### Other refusals and words

- The workshop's setup refuses a settings-pull token that is empty or not one word, before it writes gh's `config.yml` and `hosts.yml` for its clone of the settings repository, as workshop-sync's gh files already did (#2041).
- `industry factory archive` takes an answer of `tehas export` only when it says `api` 1 and names its `next`, as every tehas 2.0 prints it. A non-UTF-8 answer reads `tehas export: not UTF-8` (#2041).
- github-client's errors about an App's private key say `the app's private key`, where they named `INDUSTRY_GITHUB_APP_KEY`, which a factory's own key is not (#2041).

### Secrets

- `industry init`, `industry upgrade`, `industry github setup`, `industry github check`, `industry factory create` and `industry factory upgrade` no longer warn that `GH_CYCLE_TOKEN` is no longer used. `industry upgrade` unsets it from every layer and says so, and `factory create` never pushes it to a factory, so the warning only repeated what those do. `settings::obsolete` is gone (I12, #2021).

### The millwright's helper

- `industry-millwright factory`, `industry-millwright industry` and `industry-millwright audit-agent` no longer panic on an environment variable whose name or value is not UTF-8. The panic printed that name or value on standard error, where a pass's transcript keeps it. A setting of the millwright's, a variable whose name starts with `MW_`, that is not UTF-8 now stops the verb with exit 78 and a message that names the variable and never prints its value: read as unset, a key such as `MW_SSH_KEY` would have let ssh run without it. Any other such variable is left out, unsaid, as if it were unset; the UTF-8 ones are read as before. `audit-agent` still covers over a path that a variable of its kind names, UTF-8 or not, and still passes only UTF-8 variables to the agent. The other verbs, `reserved`, `pseudonym`, `mem`, `file-issue`, `approvals`, `release`, `stuck`, `stale`, `titles`, `overlap` and `held` when not run through `factory`, and `audit-agent`'s own reads of its settings, still read such an `MW_` setting as unset, with no panic; #2013 takes them to the same stop in 2.1 (IND-G10 N8-1, #1992; the other verbs' gap, #2017).
- `file-issue` refuses more, with exit 65 as before. It asks redact's gate, where it matched its own pattern. `new` now refuses a title that looks like it holds a secret, where it checked only the body, and `search` refuses such words before any search, where it sent them to GitHub. The body of `new` and `comment` and the title and words now refuse every shape redact knows: GitHub's tokens, a GitLab or Slack token, a model key, an AWS key id, a private key block, a JWT and a password in an address. A name's value (`TOKEN=...`), a `Bearer` word and an `Authorization` value are refused when they look like a credential (six or more long with a digit, a name in capitals, quoted or a `--` flag, or a scheme such as `Basic` first), so prose such as "the primary key: id" is still filed. What it refused before it refuses still: a GitHub token's or a model key's prefix inside a word with 20 or more after it. The refusal names the place and the shape, never the value. `audit-agent`'s check of a clone's git configuration is as before, with GitHub's prefixes from redact (IND-G10 N7.3 slice 3, #2003).

### The workshop's masks

- Three exits of the workshop now also hide a private key block and a JWT, where they hid named values, `Authorization` and `Bearer` values, a password in an address and the token shapes before: an issue filed from a debug output (its title and body), a factory's console as the ticket page shows it, and every text of the debug route's answer. A private key block is hidden from its BEGIN line to its END line, a BEGIN line alone too; a JWT is `eyJ` and two more base64url parts with dots. The console is masked one read at a time, so a block is hidden only in the read that holds its BEGIN line: when a live read ends inside a block, or a page's first read starts inside one, the key's lines after that point show as before. They mask with `redact::mask`, where they used `workshop_sessions::scrub::mask_secrets`. That function is gone with workshop-sessions' scrub module; the chat's known secrets are `redact::Known`, as they were under scrub's name, and are taken out as before (IND-G10 N7.3 slice 2, #1999).

### Secrets at the exits

- The millwright's decision comment now hides what looks like a secret in the model's text, the reason, the note, the question and each answer, with `redact::mask`: a token or key of a known shape, a private key block, a JWT, a named value, an `Authorization` or `Bearer` value and a password in an address each read `[hidden]`. The model reads the factory's logs, and the comment goes on the factory's issue, which may be public. Before, only mentions and HTML comments were broken. A question is known as asked before by its masked words, as the comment shows it, so one that holds a secret still goes to a person when it is asked again (IND-G10 N7.2 X9, #2004).
- `industry om intake` now refuses a tehas-om draft whose title or body holds what looks like a secret, by `redact::holds_secret`, both as written and after the neutral pass, which drops hidden characters and so could join a value split by a zero-width space. It is said once in the pass as `<file>: skipped: the body holds what looks like a secret (<shape>)`, naming the shape and never the value, and that version of the file is never filed, as for any refused draft; the draft stays in the outbox. A refusal, not a mask: a draft quotes the live product's logs, and a report with a hole in it is worth less than one a person looks at first. Before, a draft went to the factory's issue with only the neutral pass (IND-G10 N7.2 X10, #2004).
- The workshop's `/wizard/file` now answers 422 to a draft whose title or body holds what looks like a secret, by `redact::holds_secret`, before it asks GitHub anything or files. The error names the shape and never the value (`the body holds what looks like a secret (GithubToken): take it out and file again`), and the ticket wizard shows it to the person as it shows the workshop's other refusals. An Obeya filing is refused the same way, and every one of its tickets is checked before the first is filed, so a secret in a later sub-ticket files none. A refusal, not a mask: the person wrote the draft with a model and can take the value out. `/wizard/change` is not checked yet (IND-G10 N7.2 X11, #2004).
- The workshop's chat now hides what looks like a secret in each line it keeps and shows, and in the answer a sender takes away over the senders API, with `Known::clean_and_mask`: the known secrets are taken out first, as before, then `redact::mask` hides every shape of secret. pi runs commands with gh, ssh and the MCP key, and a token it reads that the workshop was never told of, a person's token in a file or a model key a tool printed, was shown and stored before. The transcript, the shift record and the handover still take out the known secrets only (IND-G10 N7.2 X4, X5, #2004).
- Obeya's "Add to the ticket" now answers 422 to a point that holds what looks like a secret, by `redact::holds_secret`, both as it was sent and as it is added on one line, before it reads the ticket or writes anything. The error names the shape and never the value (`the point holds what looks like a secret (GithubToken): take it out and add it again`). A refusal, not a mask, as for an Obeya filing: the person wrote the point and can take the value out. Before, the point went to the ticket's text as the person, unchecked (IND-G10 A5, #2015).
- The workshop's achievements panel now hides what looks like a secret in the reason a read of a factory's closed issues or history failed, with `Known::clean_and_mask`, on the panel and on standard error. Before, only the known secrets were taken out. The closed issues' reasons are fixed words, so this changes the history's reasons only, such as a gate program that cannot start, whose message names its path (IND-G10 A3, X7, #2015).
- `industry-millwright factory` now hides what looks like a secret in what a read's child says on standard error before it passes it on, with `redact::mask`: ssh to the factory or the gate and `industry-mcp`, wherever the verb reads the child's output itself. A pass's transcript keeps that stderr, and a remote error can print a value. Bytes that are not UTF-8 pass on as U+FFFD. A verb that hands the child the terminal as it is, such as `status` over MCP or `park-evidence` with its failing checks, is not masked yet. The children still inherit the environment, since the scripts read their `MW_` settings from it (IND-G10 N8-5, #2004).
- `industry-millwright factory status` and `status --json` over SSH, and `status --sweep` over MCP, now hide what looks like a secret in what they print on standard output, with `redact::mask`, as standard error is: the factory's object or text as tehas printed it, and the sweep's own lines and the hold note as `industry-mcp` and the gate gave them. A pass's transcript keeps that output too. The whole output is masked at once, so a private key block is seen whole. A value that looks secret reads `[hidden]` inside the JSON object too, but not always cleanly: a private key whose END line is cut off is hidden with the string's closing quote, and an `Authorization` value inside an escaped quote takes the quote's backslash, so the object is then not valid JSON. A `--password value` flag inside a JSON string is not hidden (IND-G10 A8, #2016).
- The model gateway now marks the `Authorization` header that carries a pool server's token as sensitive, as industry's other clients do, so a printed request does not show it and HTTP/2 does not index it. A token that cannot be a header value no longer goes to the server as a call without a key: the call stops with 502 `the model server's token cannot be sent`, and is recorded, and `GET models` does not ask that server. The gateway says which server on standard error, by its URL, never the token. The settings already refuse such a token when the gateway starts, so this is the second line (IND-G10 A9, #2016).

### redact

- A new crate, redact, with std alone, is the one owner of what a secret looks like: the token prefixes and rules the workshop's scrub held, a private key block and a JWT, with `find`, `holds_secret` and `mask`; `Known`, the workshop's known secrets, moved whole; `GITHUB_PREFIXES`; `Secret`, whose Debug prints `Secret(..)`, with no Display and no serializer; and one corpus of made-up samples with a test for each shape. The architecture check `token-shapes` opened at 24 with it (G10 S1, #1994), fell to 8 when the workshop took redact's mask (#1999), to 2 when github-client's replay took redact's GitHub prefixes (G10 S4, #2000) and to 0 with file-issue (#2003), its max with it each time.
- github-client's recordings scrub reads redact's GitHub prefixes in place of its own list, and keeps its own rule after the prefix, so the committed recordings scrub as before and none is recorded again (G10 S4, #2000).
- The read tokens and keys that industry held in types of its own hold `redact::Secret`: the wizard's read token and the workshop's wizard token, the model client's gateway key, the workshop's sign-in token, wizard access key, MCP key, client secret and sender keys, Obeya's access key and the wizard's gateway and workshop keys. gateway, wizard and provision take redact's `Secret` in place of their own. No wire or file format changes, and every value leaves through `expose()`. provision's `Secret` now prints `Secret(..)` in its Debug, where it printed its length. `Secret::text`, `len`, `is_empty` and `bytes` go on `retired.names` (G10 N8-2, N8-3, #2001).

### GitHub setup

- `industry github check` tells an owner the App is not installed on by a named outcome, `Installation::Missing`, where it read `(404)` at the end of a reason. The check's words are as before, and tests pin them. `github-error-text` falls from 1 to 0, its max with it (#1972).

### The issue bound

- The wizard's tools, the ticket assistant, the ticket pages, the ticket API and Obeya's notes read `factory_api::ISSUE_MAX` where each restated 999999999, and the three refusals that name it build their words from it, the same words as before. workshop-sync's `ticket_chat::ISSUE_MAX` goes. `issue-max` falls from 6 to 0, its max with it (#1973).

### The workshop

- The repository a debug output is filed in, `report::REPO`, reads `provision::layout::release::OBEYA_REPO` where it spelled `tehas-app/tehas-obeya` itself. The refusal and the route samples are unchanged. `repo-names` falls from 4 to 3, all floors (#1995).

### Vendored files

- `vendor/tehas` is tehas v2.0.0-beta.2, pulled by `cargo xtask tehas pull v2.0.0-beta.2` at acc86614. Its samples hold a no-reset rate limit for a minute, the ports crate owns the rule of `observe`, `WithCloser` gains `merged`, and four laws are new. Industry builds and passes on the new files with no change, and factory-api is unchanged (#2023).

### Docs

- docs/contract.md keeps the dated list of 2.0's contract changes, "Contract changes by date", which lived outside the repository and stopped at #1825, with a row for each later pull request that changed the contract, the surface or an answer a reader sees (OD 16, #1990). "Changed in 2.0" says every change that list had marked as not said yet: four rows for Incus's machine port, adopt's and the loop's changed lines, and new sections for the host runner's 30 min bound, the three `--project` flags and millwright's exit 78 (#1997). It gains a section for the secret exits, and the list rows through #2006 (G10 A6, G4, #2017).
- architecture.toml and docs/architecture.md give every count once labelled open for a beta one label: 0, a floor the owner accepted on 2026-11-29, or a written departure past 2.0 with its 2.1 issue (#1975 to #1986). No max moves (T4, #1988). docs/architecture.md's token-shapes row says 0 and writes down two departures to 2.1, the replay's GitHub-only scrub (#2012) and the wizard's denylist for its children (#2011) (G10 A6, #2017), and its fork values table matches a fresh measure, six cells and a token-shapes row (#2019).

### Tests

- The settings check takes an `[obeya.release]` release candidate tag and refuses a malformed one, as before, now pinned by three tests (#1970).
- Six loop turn tests through the ledger's fake kill the six budget mutants that changed behaviour and that the ledger tests missed (IND T8, #1971).
- Five tests check that the live `/obeya/*` routes send each field Obeya's D33 requires, with its type, and the 404's words "This factory plans no releases." (#1987).
- The millwright's industry sweep tests answer every question of their fake GitHub the same way, where they picked the list out by its query text. `tests-graphql-text` falls from 1 to 0, its max with it (#1996).

## v2.0.0-beta.6 (2026-11-30)

The sixth beta, since v2.0.0-beta.5. The release where rules came apart from their effects (IND-G10): the loop's budgets, the wizard's round, the gateway's records, the workshop's sessions and sign-in, the liveness mark and the upgrade's clock each decide on what they are given, and the effects stay at the edge. Every Incus write ends at a bound of its own, the checks fold by workflow and event as Decided 129 is amended, and a downloaded release is checked against its sum. It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release.

### Factory machines

- Each `incus` write that ended only at the host runner's 30 min bound has a bound of its own (IND-G1 B1). A launch and a push keep 30 min. These now end sooner: a resize and each change of a machine's network device at 2 min, a program's push into a machine at 5 min and its move into place at 2 min, and the bridge probe's launch at 5 min. A write that outlives its bound fails as before, as a change that may have happened. Its line names its own bound and the write the bound is for, such as `incus: no answer in 120s, the bound on a resize`, where it said `incus: no answer in 1800s`; a launch and a push still say `1800s`, now with `, the bound on a launch` or `, the bound on a push` after it. The short figures are reasoned from what each write does, not measured, and IND-B1 measures them. `incus-unbounded` falls from 10 to 0, its max with it (#1963).

### Checks

- github-client's checks fold holds the newest run of each App, workflow, event and name where GitHub's workflow runs place the suite, as Decided 129's amendment (tehas#3251) says, the newest by its start and then the larger id, one not started the newest. A run waits when its status is not completed or in progress, and a run that waits and names no start is not started. Where any run of one App, workflow, event and name that does not wait names no start, those runs are ordered by id alone, since ids rise with creation, so a newer failure with no start is never read as older. A newer run of one workflow and event, such as a scheduled run or a re-run, supersedes the older, so a failed older run no longer fails a change whose newer run passed. A re-run keeps its workflow run's id and GitHub lists it once, at its latest attempt, so each earlier attempt's suite is read from the run's attempts and placed too. Two workflows' jobs of one name stay apart, and a suite no workflow run places keeps the fold by App, suite and name. The workflow runs are read only where one App has two runs of one name, in one suite or several, at most 20 requests with the attempts; a read of them that is refused is `Forbidden`, one that cannot place the suites or goes past 20 requests `Unread`, and an outage, a spent budget or a sign-out stays what any read gives. Two readers' answers can change. `stuck` can now say `checks=unreadable` where it answered before, and no longer says `failing` where a newer run of the same workflow and event passed. The workshop's version bump (workshop-sync's milestones, through `reach.rs`), both its Release gate and `release.can` on `/obeya/f/<f>/releases`, can now refuse with `Whether the version bump can be merged is not known yet.` where it decided before, and a bump whose failed job passed in a newer run of the same workflow and event, a re-run in a new suite among them, now counts as passed where nothing else failed. Two limits of the amended law as this adapter reads it, which the port does not name: a check run's writer sets its start, so a run that says it started in the far future stays the newest of its workflow and event wherever every run of it that does not wait names a start; and the key has no branch, so a later pass of the same workflow and event on the same commit, from another branch or pull request, supersedes a failure; on a public repository a fork's pull request of the same commit can do that from outside. The R2 departure for it is gone (#1966).

### Release downloads

- `industry upgrade` and `industry bootstrap` check a downloaded tarball against its `.sha256`, as `sha256sum` writes it, before the signature is checked or anything is unpacked. A sum that does not match or is not `sha256sum`'s line stops the command; the signature check is as it was (#1955, for #1802).

### The usage totals

- A call to `usage.db` that waits for the lock takes its turn behind a caller that calls again at once, such as the loop's catch-up of the budgets. It could wait out its 15 seconds there and fail with "database is locked", which a busy host showed in the store's test (#1954, fixes #1796).

### The gate's help

- `industry`'s help names `answer` and `question` among the forms `millwright-gate` takes, and lists the words an answer's `<choice>` can be: `retry`, `retry-text`, `park`, `update`, `end` and `option:<k>`, with `<k>` from 1 to 20 and no leading zero. The gate itself takes what it did before (#1924).

### Rules apart from their effects

- The loop's turn asks a ledger port for the budgets' totals, at most once a turn and only when a factory or pool has a budget, where it read the gateway's SQLite inside the decision. The fail-closed mapping is a pure function over the typed totals, and a store that cannot be read still fails closed, now pinned by a test. More tests hold the ledger to at most one ask a turn: two budgets, day and month budgets over five turns, and a month budget alone. Spend numbers, log lines and exits are as before (IND-G10 S1, #1923 #1942).
- The wizard's round is plan, ask, apply. The plan opens no store, clock or network; the ledger is still read at the head of every round, and nine tests pin the order the turn kept before (IND-G10 S2, #1926).
- workshop-sync's liveness mark reads and writes its file in the watch shell, and liveness keeps the pure read alone (IND-G10 S3, #1925).
- The gateway's records writer takes its clock and its taken-name probe from the caller. Names, stamps and contents are as before (IND-G10 S4, #1928).
- The workshop reads `HOME`, `PATH`, `USER` and `LANG` once when it starts and passes them to the session code, which reads no environment. A change to the workshop's environment while it runs no longer reaches a later pi; nothing in this repository makes one (IND-G10 S7, #1929).
- The workshop's sign-in rules take their states, nonces, codes and session ids from a port. The workshop draws its ids as before (IND-G10 S8, #1930).
- The upgrade takes the caller's clock and reads it at most once, for the archive job, just before the archive, as before; the drain's wait times itself with a monotonic clock. milestones' extra text and a record's text are pure halves with unit tests, and the usage read finds and opens its files apart from reading them (IND-G10 S9, #1934).

### Fleet

- fleet's push and report entry points, which no command called, are gone, with fleet's github module, their 41 tests and the factory-api and queue dependencies. The fleet binary runs init-keys, unlock and status as before. retired.names gets 14 names, and four counts go down: gh-token, tests-github-paths, tehas-reads-untyped and tests-reach (#1932).

### The workshop

- The unread-queue refusals of obeya_move, order_as and unfrozen come from one helper that gives the synced queue view or its 409 (#1940).

### factory-api

- The doc of `LOWEST` and docs/contract.md say the v2.0.0 prereleases order by stage, then number, as provision orders them, so `LOWEST`, v2.0.0-alpha.1, takes every one from alpha.1 on. A test walks them in order. No code outside the tests changes (#1947).

### Docs

- docs/architecture.md gives the five checks added after the fork their values at the fork, and the map's counts match the tip (#1920).
- docs/architecture.md and architecture.toml's why lines write down the owner's floors and departures of 2026-11-29: the floors, each departure past 2.0 with its issue for 2.1, and R5's ordered plan for 2.1. Text only: no code and no max changes (#1964).
- AGENTS.md names `api/surface-2.0.txt`, the file `cargo xtask surface` writes (#1921), links the standard's v2 tag, and names the 2.0 freeze, v2.0.0-beta.1 (#1945).

### Tests

- Shared helpers where test files each kept their own: the queue's items, views and versions (#1931), one pass for the workshop's port wrappers (#1922), and one create fixture for the wizard's and Obeya's service-container suites (#1933). No assertion changes.
- The upgrade takes v2.0.0-beta.1 and refuses v1.0.0 with 78, changing nothing (#1938).
- The workshop's stream envelopes are checked against tehas's vendored event-page schema, where a hand-written copy stood (#1939).

### Vendored files

- `cargo xtask tehas pull` also takes tehas's `LICENSE` (Apache-2.0) and `NOTICE` from the root of its source, and refuses a source without them. `vendor/tehas` carries both, pulled again at v2.0.0-beta.1 (#1965).

## v2.0.0-beta.5 (2026-11-28)

The fifth beta, since v2.0.0-beta.4. The release where the factory port came typed: no caller reads a factory's answer as words any more, a host run as the factory's user is a run on the machine port, and the two machine-word owners took back the words their callers spelled. Nothing changes for a reader of the bytes: the same answers, said by typed mouths. It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release.

### A factory's answer, read as its type

- provision, millwright, fleet, industry and industry-loop read the factory's api, status, limit, drain, history, disk, rules and host messages through factory-api's readers, where they decoded stdout, called a parse helper by hand, or wrote the failure line themselves. The check that counts those hand reads is new this release: it opened at 93 and stands at 35, and the check's why names every left line as the caller's own bytes or the caller's own words (#1909 #1910 #1911 #1912). Three reachable failure lines gained the command's name from the readers' `command: reason` reasons, pinned in their tests.

### The fakes answer as the owner speaks

- provision's test fakes stopped restating the update and api words factory-api owns: 29 pins ask the owner's builders for their words, and the archive api probe builds its ask from `api_args` like its neighbours. A wrong word in an owner's builder turns the owner's own vendored-help test and five lifecycle tests red, so the fakes still bite (#1913).

### The machine's words, one owner

- The four host-local runs of the settings phase ask the machine port who and what instead of spelling `runuser -u industry`: the one runuser line of that kind is the adapter's, and the install-layout count stands at 21 (#1915).
- The nineteen systemctl spellings of industry-host come from the systemd argv owner now, the unitless verbs through its new `argv_no_unit`; industry-host spells the word no more, and the check holds 16 in the crates its why names (#1916 #1917).

### Docs

- The host port rows of docs/architecture.md cite the lines that stand at this tip, and the service-container recipe row points at #1908, which takes its owner for 2.1 (#1914).

## v2.0.0-beta.4 (2026-11-27)

The fourth beta, since v2.0.0-beta.3. The pages' shapes and Obeya's answers gain typed forms beside the bytes they answer, a schema-less question to the model is asked by name, and git's argv comes further under its one owner. Nothing changes for a reader of the bytes: the answered bodies stay as they were, pinned by the samples. It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release.

### The pages and Obeya's answers

- Where the workshop's, the wizard's and the sync's pages parse JSON, the shape answers in a typed form beside the loose field it read, and malformed shapes are refused typed while the loose bytes pass by as before (#1881 #1885 #1886 #1887 #1888 #1889 #1899 #1900). The wizard's visibility word has one owner: the route writes it and the client reads it through the same pair of words (#1900).

### The model's prompt

- A question that expects no JSON shape is asked with `ask_text`, and its request never carries a `response_format` key; the fake model answers it in free text, the way the gateway does (#1898).

### The machine's words, one owner

- git's argv: every call that runs git now asks `crates/provision/src/git.rs` for its words. The counted places outside the owner that spell the word are 15, and the check's why names them one by one: two apt package names and one ssh username, which a reviewer ruled no command words, four crates with no path to the owner, and the build tool that runs git on this repository itself (#1902 #1903 #1904).

### Tests

- The workshop's tests share one support module for the helpers, stubs and constants they each carried (#1901), and the counts in docs/architecture.md match the toml again (#1890).

## v2.0.0-beta.3 (2026-11-27)

The third beta, since v2.0.0-beta.2. Incus projects come to the machine port here (#1869): industry reads and runs its machines in a named project of its own, and a host whose client selected another says so. The bounded run has one owner too (#1872). It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release.

### Factory machines

- A machine is read as missing only on Incus's own absence lines. An `Error: Project not found` answer faults the state read now, naming the question and quoting Incus's line, where it reported every machine as `Missing`: on a host whose selected Incus project is the wrong one, the fleet report, the destroy question and the resize check say so. The hold read and the upgrade's removal fault too where silence meant gone. #1869
- The bounded rule (start a program, feed it, wait to a bound, end it the way the caller says, keep what came out) is one crate now, where millwright and provision each kept a copy (#1872). Nothing changes for its readers: `<name>: ended by its limit: <line>` and `<name>: no answer in <bound>` say the same bytes. It converged two copies in passing: a millwright group run honours the terminal rule now, a reap no longer lets a reused pid be killed as a group, and a millwright capture timeout takes the readers' 1 s grace as provision's always did.

### The host

- Whether a machine or container is there, where `industry doctor` reads the sizes and slices and `industry upgrade` brings up the workshop's container, is the machine port's strict read's answer. A host that cannot answer says so: the doctor fails with `<factory>: <why>` where a broken read passed the factory as one not made yet and skipped its size and slice checks, and the upgrade says `cannot tell whether the workshop container is here: <why>; workshop create brings it up` where it said `no workshop container here`. #1869
- `industry doctor` and `industry init` warn when the host's incus client has selected another project than the one industry uses: `the incus client's selected project is "lab", not "default": switch it back with incus project switch default`, and with `[backend] project` set, `... not industry's "tehas-lab" ([backend] project): switch to it with incus project switch tehas-lab`; a run's `--project` says so in its own words. A warning only: such a host keeps working today, so it stops nothing, and a host that cannot show its selected project is taken to be on no foreign one. #1869
- `industry.toml` takes `[backend] project = "tehas-lab"`: the Incus project industry's machines live in. The machine lines of the factory commands, the gate, the disk guard, the loop's holds and the host's doctor and upgrade then carry `--project=tehas-lab`, so a host whose root client selected another project still reads and makes industry's machines; unset, the lines are the ones of today and the client's own selection answers. A name that is not a name (lowercase letters, digits and `-`) stops the settings, and a `--project` flag too, before anything runs. `industry factory create`, `industry doctor` and `industry upgrade` take `--project <name>` for one run, over the setting. The fleet ssh report, the workshop, wizard and obeya creates and `init` ask no project yet, and the host's own questions (the version, the selected project, the storage, the bridge) never do. #1869

## v2.0.0-beta.2 (2026-11-29)

The second beta, since v2.0.0-beta.1. G1 is complete here: every run on a factory's machine ends at a bound, and G7a brings the host's own commands under bounds too. It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release.

### Factory machines

- Each run on the machine of `industry factory create` and of an upgrade's install has a bound (IND-G1 slice 5b): 2 h for tehas's installer, `install.sh` and its check, `bootstrap.sh`, `tehas setup` and `tehas update`, 30 min for `apt-get` and every other run. They ran with no bound before. The pushes and the questions that skip a step stay as they were until IND-B1. The machine ends a run 90 s before its bound (`timeout` in it), and the step fails with `tehas setup: ended by its limit: <its last line>`; a run the host stops waiting for fails with `tehas setup: incus: no answer in 7200s`, followed by its last line when it said one. Either way the install puts the factory's previous files back, as for any failure there. A run given an input, such as the SSH rules, keeps its step's bound, where it was a question of 25 s. The figures are provisional: IND-B1 measures them again. #1850
- The disk guard's read of a factory's cycles, `tehas disk --cycles --json`, is ended in the machine at 75 s, and its call at 120 s, where it was 90 s on the host alone (IND-G1 slice 7). A factory command the guard could not run is said `<command>: incus: no answer in <bound>`, where it said `incus: incus: …`. archive's removal of its export directory on the machine ends after 30 min, where it had no bound. A machine state whose disk figure does not read is said, `<factory>: its machine's state: <why>`, where the guard said nothing, as for a state with no figure. #1854
- A command the host runner starts with no bound of its own, such as the `incus` call of a launch, a push or a resize, or one that keeps its last line, ends after 30 min with `<program>: no answer in 1800s`, where it had no bound. `industry factory adopt`'s move of the state over ssh ends after 2 h. #1836
- A command ended at its bound, when industry runs with no terminal, as its services do, ends what it started in its process group with it: a `timeout`'s `incus` and an `sh -c` child's program ran on past the bound before. On a terminal the command stays in industry's group, so it can ask there, for a host key or a password, and hears Ctrl-C; its bound ends it alone. What runs outside the group does not end with it: for `incus exec` only the client ends, not what it runs in the machine. #1836

### The host

- `industry upgrade` brings the workshop's container up to date in a unit of its own, `industry-upgrade-workshop.service`, which systemd ends after 7110 s, and waits for it 2 h, where `systemd-run --wait` had no bound. A bring-up that runs out its bound is told to stop, and says so as the write it may be: `bring the workshop's container up to date: systemd-run: no answer in 7200s: it may still be running or done; industry-upgrade-workshop.service was told to stop`. Any failure of the bring-up then says `if industry-upgrade-workshop.service is still running, wait for it or systemctl stop it first; then sudo industry workshop create brings it up to date again`: the step is safe to repeat. #1836

### Tests

- industry's tests no longer write to the user's pi settings. Check `~/.pi/agent/settings.json` for a `shellPath` pointing at a cargo target, which an older test run may have left, and remove that line if one is there. (#1873)

## v2.0.0-beta.1 (2026-11-27)

This is the 2.0 freeze. From this release industry's public names (`api/surface-2.0.txt`) are only added to in 2.x. Three features leave 2.0 here: the concierge, the industrial engineer and the night guard's patrol (IND-B60, IND-B61, IND-B62). It is a pre-release: upgrade a test host only, and name it, since `latest` never points at a pre-release. Each change below says its readers in [docs/contract.md, "Changed in 2.0"](docs/contract.md#changed-in-20).

### Removed

- The concierge is gone. A 1.0.x `[concierge]` is ignored with a note, and `industry upgrade` unsets its secrets. #1805, #1774
- The industrial engineer, cycle scoring and rubrics are gone, and the cross-project hold and label with them. `industry engineer` exits 64, and a 1.0.x `[engineer]` is ignored with a note. #1775, #1778
- The night guard's patrol is gone. A 1.0.x `[patrol]` is ignored with a note, and `mw-mem audit start <owner/name> patrol` exits 64. #1776
- A setting that 2.0 removes is ignored with a note, not refused. `cargo xtask config-check` says each one as a `note` line. #1772

### tehas

- `vendor/tehas` is tehas v2.0.0-beta.1, signed. #1852 (IND-B16)

### Releases

- Releases download with no credential, from public object storage. `industry upgrade`, `industry bootstrap` and `deploy/install` check each signature as before. #1825
  - What to do: drop `--app-id`, `--app-key-file` and `--token-file` from scripts that run `deploy/install`, which now exits 64 on them. Once every host runs this release, uninstall the industry's App from tehas-app/tehas-industry.

### Obeya

- The tickets and releases answers name the open tickets a sync could not read, in `left_out`. #1781
- A milestones read that changes the releases hints `releases` on the stream, and a sync that reads a ticket's acts or logbook hints that ticket. #1789, #1798
- A refusal's status is its class: only the four obeya-sentences are read as text. #1788, #1792
- A change is refused while its ticket or epic is being built. #1816
- Obeya's install fails closed: its `.sha256` is compared, and its tarball holds the program alone. #1801
- The settings check refuses an Obeya pin below v1.0.0-alpha.1. #1794

### Factory machines

- `industry factory create`, a factory's start, stop and destroy, the hold note and fleet's state reads go through the machine port. #1779, #1804, #1815, #1823
- Create's start is bounded at 25 s, a failure quotes Incus's own words, and a limit Incus would not take stops the create. #1823
- A memory limit is said in its largest whole unit (`4GiB`, not `4096MiB`). #1823
- Incus's not-found words and an unknown disk usage are read as they are. #1821

### The contract and the Rust API

- Public names may be deleted until beta.1, not rc.1. #1787
- factory-api's host-step builders, its old twins, `LimitSet::args` and `HostMessageSet::args` are internal. Machine setup and `Shaping` are building. #1783, #1785, #1790, #1795
- A list in a factory's answer is read whole or not at all. #1784
- `/auth/frame` and the gateway's pass-through are contract, and the surface lists `[release] roll`'s values. #1786, #1793
- The contract names `retired.names`'s exceptions, and says a tehas factory runs without industry. #1851

## v2.0.0-alpha.1 (2026-11-25)

This is an alpha, a pre-release for testing industry 2.0 with tehas 2.0 and Obeya. It is not for production: upgrade a test host only. It is published as a pre-release, never as the latest, so `industry upgrade` moves a host to it only when it is named. Industry 2.0 is the coding standard v2 refactor of industry: it adopts tehas 2.0's ports for its GitHub reads and writes (the concierge's and the ticket wizard's stranger reads stay outside them until 2.1, see Known gaps), and it manages tehas 2.0 factories only. It upgrades from 1.0.x only. Every change a reader of industry sees is listed, with its readers, in [docs/contract.md, "Changed in 2.0"](docs/contract.md#changed-in-20); the steps to move a host are in [docs/upgrade-2.0.md](docs/upgrade-2.0.md).

### Changes

#### Factories and the tehas range

- Industry 2.0 manages tehas 2.0 factories only. `factory_api::LOWEST` is v2.0.0-alpha.1, not v1.0.0: a prerelease orders before its release, so v2.0.0 would refuse every alpha and beta of 2.0. A factory below it is refused with 78 by `industry settings check`, `factory create` and `factory upgrade`, the batch millwright skips it, and `cargo xtask config-check` fails its instance with a line naming it. `factory_api::NEEDED` holds 16 feature words, `answer` and `question` among them, and `analytics` alone is optional; a factory that lacks a needed word is not managed, and the workshop's sync refuses it whole, naming the word. #1751 ([contract](docs/contract.md#tehas-20-is-the-lowest-release-industry-manages))
- `vendor/tehas` is tehas's signed v2.0.0-alpha.1, and the tehas front industry installs on a host with no tehas is v2.0.0-alpha.1. #1751
- tehas's repository is `tehas-app/tehas-factory` everywhere in industry's code. An `industry.toml` whose `[backend] release_repo` names `tehas-app/tehas` is refused; other settings that name the old repository still load, each with a note. #1711 ([contract](docs/contract.md#tehass-repository-is-tehas-apptehas-factory))
- Every millwright start is the factory's own `tehas start`, on the approval of the allowed person who applied `tehas:ready`; the marker action `change` is gone. #1585 ([contract](docs/contract.md#every-millwright-start-is-tehas-start))
- The millwright's grant is gone, with `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and `TEHAS_MILLWRIGHT_MAX_RETRIES`; the millwright's start limit is its own, 2. #1627 ([contract](docs/contract.md#the-millwrights-grant-is-gone))
- The millwright reaches a factory one way, through factory-api's `Factory` handle. #1725 ([contract](docs/contract.md#the-millwright-reaches-a-factory-through-factory-apis-handle))
- A pull request's refresh runs `tehas refresh --pr N --json`, not `tehasbot refresh --pr N`. #1662 ([contract](docs/contract.md#the-refresh-ask-is-tehas-refresh---pr-n---json))
- `Factory::state_check` is gone; adopt checks the store with the store's own check, as before. #1591 ([contract](docs/contract.md#the-state-check-is-gone))
- Plugin skills are a building feature, outside the frozen surface, as tehas's are; `GET /wizard/skills` is building, and `GET /obeya/f/<factory>/skills` stays public. #1631, #1740 ([contract](docs/contract.md#plugin-skills-are-building))

#### What tehas 2.0 drops

- The Protolab is gone (tehas parked it), and the ticket's first stage is Idea; there are still six stages. #1577, #1603, #1627 ([contract](docs/contract.md#the-protolab-is-gone))
- The old answer press and the box labels are gone: an answer goes by `tehas answer` in the choice's words, and the ticket's view carries `question.answers` and `stop`. #1570, #1576, #1580 ([contract](docs/contract.md#the-old-answer-press-and-box-labels-are-gone))
- An answer press to a factory whose tehas lacks a needed word is a 503 naming the word ("This factory's tehas lacks "<word>", so industry does not manage it."), not a 409. #1751 ([contract](docs/contract.md#tehas-20-is-the-lowest-release-industry-manages))
- Industry's box parser and the tick wording are gone. #1596 ([contract](docs/contract.md#the-box-parser-is-gone))
- All hands is gone, with `all_hands` of a factory's row in `industry status --json`. #1584, #1610 ([contract](docs/contract.md#all-hands-is-gone))
- The gateway's cluster route is gone with tehas's energy use. #1597 ([contract](docs/contract.md#the-cluster-route-is-gone))
- Text files, zips, comment links and the review loop leave tehas core, and so does outsource; `industry upgrade` drops their lines from each factory's `instance.env`. #1601, #1609 ([contract](docs/contract.md#text-files-zips-comment-links-and-the-review-loop-leave-tehas-core), [contract](docs/contract.md#outsource-leaves-tehas-core))
- The concierge is an item of each factory's bridge menu, opened in the dashboard's dock, not a panel: `industry concierge create` no longer prints a `tehas panel set` line. #1635 ([contract](docs/contract.md#the-concierge-is-gone))
- A question of a kind industry does not know reads by its text. #1709 ([contract](docs/contract.md#a-question-of-a-kind-industry-does-not-know-reads-by-its-text))

#### GitHub through tehas's ports

Every GitHub read and write goes through tehas's ports and one GitHub adapter, except the concierge's and the ticket wizard's stranger reads (Known gaps). A failed read or write is said in industry's words (`GitHub could not be reached`, a spent budget's `until`), never GitHub's status text.

- The engineer reads merged changes, queued cycles' pull requests and its backlog through the ports; past 1000 changes merged since its cursor the cursor moves to now. #1690, #1697, #1700 ([contract](docs/contract.md#the-engineer-reads-github-through-tehass-ports))
- The loop reads the pull requests awaiting review through the ports. #1702 ([contract](docs/contract.md#the-loop-reads-the-pull-requests-awaiting-review-through-tehass-ports))
- `file-issue` and the cycle findings file through the ports. #1704 ([contract](docs/contract.md#file-issue-and-the-cycle-findings-file-through-tehass-ports))
- The millwright's batch run, its index and `held` go through the ports; the escalation makes its label before it marks, and a refused setup never blocks it. #1708, #1737 ([contract](docs/contract.md#the-millwrights-batch-run-its-index-and-held-go-through-tehass-ports))
- The release tracker and an ask's subjects go through the ports. #1713 ([contract](docs/contract.md#the-release-tracker-and-an-asks-subjects-go-through-tehass-ports))
- om's field reports file through the ports. #1714 ([contract](docs/contract.md#oms-field-reports-file-through-tehass-ports))
- The batch millwright reads the App's login through the ports. #1717 ([contract](docs/contract.md#the-batch-millwright-reads-the-apps-login-through-tehass-ports))
- The millwright's skill verbs go through the ports: `stale` counts every kind of a pull request's timeline as a touch, `stuck` reads a check end it does not know as `checks=unreadable`, and `history <n>` and `park-evidence <n>` past 999999999 exit 64. #1718, #1735 ([contract](docs/contract.md#the-millwrights-skill-verbs-go-through-tehass-ports))
- The host reads releases, tags and tarballs through the ports, and a public release or skills repository with no credential. #1724 ([contract](docs/contract.md#the-hosts-releases-tags-and-tarballs-are-read-through-tehass-ports))
- The concierge's setup and the fleet's GitHub go through the ports. #1724, #1741 ([contract](docs/contract.md#the-concierge-is-gone))
- The ticket page reads and presses through the ports. #1715 ([contract](docs/contract.md#the-ticket-page-reads-and-presses-through-tehass-ports))
- The workshop's queue, fields and achievements read through the ports. A ticket whose read fails fails alone, where in 1.x any failure paused the queue; more than five open pull requests closing one ticket make that ticket unread; a label no mark can have is shown by its name. #1736, #1744, #1746, #1747 ([contract](docs/contract.md#the-queue-the-fields-and-the-achievements-read-through-tehass-ports))
- The milestones, the bump, the merge and the tag go through the ports. #1744 ([contract](docs/contract.md#the-milestones-and-the-release-go-through-tehass-ports))
- The ticket wizard's and Obeya's writes and the debug report go through the ports; a change or an added point made while the ticket changed is refused. #1747 ([contract](docs/contract.md#the-wizards-and-obeyas-writes-and-the-debug-report-go-through-tehass-ports))
- The sign-in and the workshop's tokens go through the ports. The ticket wizard's read token also reads pull requests on the same repository, and a workshop with no watched factory answers a sign-in with 503. #1734 ([contract](docs/contract.md#the-sign-in-and-the-workshops-tokens-go-through-tehass-ports))
- The workshop's loops say a repeated outage once while it stands, and `<what>: it works again` when a pass works. #1749 ([contract](docs/contract.md#an-outage-the-workshops-loops-meet-again-is-said-once))

#### Events

- Industry raises events from its polls, in tehas's events spec's words: `cycle.started`, `cycle.parked`, `cycle.ended` and `factory.limit-changed` on each factory's `/obeya/f/<f>/events` stream, and the newest 64 envelopes in `events` of `industry status --json`. A cycle's key is its cycle id, `<blueprint>-<attempt>`. #1604, #1608, #1646 ([contract](docs/contract.md#industry-raises-events-from-its-polls))

#### Status view and exit statuses

- `industry status --json` is `"api": 2`: it drops `disk.frozen`, `disk.freezes`, a factory row's `all_hands` and a line record's `feed`, and adds `events`. A reader that knows only version 1 refuses the view. #1629, #1584, #1627, #1608 ([contract](docs/contract.md#the-disk-guards-thaw-is-gone))
- The disk guard's thaw is gone, with factory-api's `Freeze` and the feature word `freeze`. #1629 ([contract](docs/contract.md#the-disk-guards-thaw-is-gone))
- `millwright-gate`'s exit 69 for a factory without `disk` is gone: such a factory fails with exit 1, and the reason goes to the gate's journal. #1751 ([contract](docs/contract.md#tehas-20-is-the-lowest-release-industry-manages))

#### Settings and secrets

- `industry upgrade` rewrites a 1.0.x configuration to the 2.0 form and says what changed, and `cargo xtask config-check` shows the same rewrite on a settings checkout; `--render` writes each factory's pushed files and an `env.redacted` naming its secrets. #1581, #1588, #1607, #1647
- The app's ID is `[github] app_id` alone; `INDUSTRY_GITHUB_APP_ID` is no longer read, and `industry github setup` no longer writes it. #1675 ([contract](docs/contract.md#the-apps-id-is-github-app_id-alone))
- The per-role apps' refusals are gone: their keys are refused with 78 as unknown keys, with no fix hint. #1598 ([contract](docs/contract.md#the-per-role-apps-refusals-are-gone))
- 2.0 no longer parses `[disk] pause_*` or `[workshop] host_label`: a tree that still sets them is refused at load, and `industry upgrade` takes them out of a 1.0.x tree. #1723
- `[workshop] retract_links` is gone: the workshop always retracts the "blocked by" links the App wrote that no marker names. #1622 ([contract](docs/contract.md#the-retraction-of-blocked-by-links-cannot-be-held-off))
- `TEHAS_TICKET_CONCURRENCY` and `MW_MEM_SCRIPT` are gone. #1587, #1586

#### Removed

- Industry's own MCP server, which no release started, is gone with `[mcp]` and `INDUSTRY_GATEWAY_KEY_MCP_CALLER`. The `industry-mcp` command and `INDUSTRY_MCP_KEY_<PROJECT>` stay. #1605 ([contract](docs/contract.md#industrys-own-mcp-server-is-gone))
- Epic #415's deploy settings, every `[[app]]` and `INDUSTRY_DEPLOY_TOKEN`, are gone; no command read them. #1668 ([contract](docs/contract.md#epic-415s-deploy-settings-are-gone))
- The terminal chat is gone, with `[workshop] terminal_chat` and the `/host/cli/*` routes, which now answer 404. #1671 ([contract](docs/contract.md#the-terminal-chat-is-gone))
- The concierge's filing limit, `[concierge.limits] filed_per_day`, is gone: the ticket wizard files issues. A 1.0.x store's draft cards become lines of their chats. #1619, #1656 ([contract](docs/contract.md#the-concierge-is-gone))
- factory-api's pre-1.0 aliases (`runs`, `time`, and the step under progress only) are gone, and so are the foreman-era and chat-era refusals. #1630, #1592

#### Upgrade and stores

- Industry 2.0 upgrades from 1.0.x only: `industry upgrade` moves to no release older than v1.0.0, back or forward. #1600 ([contract](docs/contract.md#the-upgrade-floor-is-10x))
- Every store migration stays, so what 1.0.0 left on disk opens under 2.0. #1658
- The two credential writers keep a `.previous` copy. #1728
- The loop asks no refresh for a pull request whose issue has closed. #1726

#### Public surface and the Rust API

- The public surface is `api/surface-2.0.txt`, 1,391 names, written by `cargo xtask surface`; `retired.names` holds the names 2.0 removed. #1740, #1751 ([contract](docs/contract.md#changed-in-20))
- github-client's public surface is the ports, the App's setup and the stranger's reader. `github_client::legacy` is `github_client::ports::text` (`markers` is `markers_of`), `testing::fake_github` is `github_client::fake` behind the `fake` feature, and the App's 1.x `Client` and its modules are gone. #1748 ([contract](docs/contract.md#github-clients-surface-is-the-ports-the-apps-setup-and-the-strangers-reader))
- `industry` and `factory-api` are version 2.0.0-alpha.1, and `.tehas/coding-standard` is v2, so the architecture test enforces `architecture.toml`. #1752

### Adopter action

For a host, in this order (the full guide is [docs/upgrade-2.0.md](docs/upgrade-2.0.md)):

0. Put the host on the newest 1.0.x; 2.0 upgrades from 1.0.x only. v1.0.1 is out: take it. It lets a 1.0.x host take a 2.0 release that no longer ships `industry-patrol`. This alpha still ships it, so a 1.0.0 host can take it.
1. From a checkout of industry at v2.0.0-alpha.1, run `cargo xtask config-check --settings <path>` on a checkout of the settings repository (add `--render <out>` to see each factory's files, and run tehas's own config check on them).
2. Make each `changed` line's change in a pull request on the settings repository and merge it; 1.0.x reads the 2.0 form, so running hosts keep running. Add `[github] app_id` when `industry.toml` has no `[github]`, change a `[backend] release_repo` that names tehas's old repository to `tehas-app/tehas-factory`, and take out `[disk] pause_*` and `[workshop] host_label`. Take out every `TEHAS_FIXER_<name>` line from each factory's `instance.env` too: 1.0.x reads nothing of them, tehas 2.0 refuses them, and the factories reach tehas 2.0 under industry 1.0.x, which rewrites nothing. Move `[obeya.release] tag` to an Obeya 1.0 release (floor `v1.0.0-alpha.1`) in the same settings change that takes the host to industry 2.0, and no sooner: `industry obeya create` then installs Obeya 1.0 with the upgrade. Run the check again until no `changed` line is left; a `fail` line naming a factory's tehas is cleared by step 4.
3. Before the moves: stop the workshop inside its container (`sudo incus exec workshop -- systemctl stop industry-workshop.service`), disable the loop and the millwright (`sudo systemctl disable --now industry-loop.service industry-millwright.timer`; disable, not stop, since 1.0.x try-restarts an enabled unit), and drain each factory by hand (`sudo industry factory drain <factory> --reason "2.0 upgrade"`, no `--repo`: through the host the hold note names the person): `factory upgrade` ends with an undrain that clears the limit it set.
4. Under industry 1.0.x, move each factory below tehas v1.4.0 to v1.4.1 (`sudo industry factory upgrade <factory> --tag v1.4.1`): tehas updates to 2.0 from 1.4.x only. Then move each factory to the tehas 2.0 tag its settings pin names (`... --tag <the pinned 2.0 tag>`); `v2.0.0-alpha.1` is the floor industry 2.0 refuses a factory below. Commit each bump to the settings repository. The move needs neither the loop nor the workshop, and a hand drain stays held through it. From the first factory moved until the host is upgraded, answers go in words: on GitHub or with `tehas answer`. The stopped workshop and Obeya refuse a press with an error, but a box ticked by hand on GitHub is lost, since tehas 2.0 reads no tick of before 2.0.
5. Bring the merge and the bumps to the host (`sudo systemctl start industry-pull`), and check each machine reports its tag: run `sudo industry factory upgrade <factory>` again, with no `--tag`: it must report the factory already at the tag of step 4. Without `--tag`, 1.0.1 moves a factory that is behind, so a run that starts a move means that factory was behind: finish step 4 for it and check again. Do not go on while one is short: 2.0 cannot finish it.
6. Upgrade the host by naming the pre-release: `sudo industry upgrade --version v2.0.0-alpha.1`. It runs the new release's settings check first and stops with nothing changed when the check fails. It enables and starts the loop and the millwright timer, and restarts the workshop. The drains kept at step 3 avoid one repeated `cycle.started` per running cycle.
7. Check: `sudo industry doctor` is clean, and `industry status` shows every factory. Then `sudo industry factory undrain <factory>` for each, with 2.0, and start the workshop inside its container if it is still down.
8. Unset the secrets 2.0 no longer reads, or let 2.0's next `industry upgrade` do it; `INDUSTRY_DEPLOY_TOKEN` in an app's own layer is unset by hand (`sudo industry secrets unset INDUSTRY_DEPLOY_TOKEN --factory <app>`). The list is in docs/upgrade-2.0.md, "What the upgrade removes".

To go back: `sudo industry upgrade --version v1.0.1 --force`; the 2.0 settings form loads in 1.0.x. Keep step 3 in force while any factory runs tehas 2.0.

For programs that read industry:

- Readers of `industry status --json` read `"api": 2`, without `disk.frozen`, `disk.freezes`, `all_hands` and `feed`, and may read `events`.
- Obeya sends the answer press in words and reads `question.answers` and `stop`; it reads a 503, not a 409, for a factory that lacks a needed word; it reads the first stage as Idea; and it reads the events' envelopes in tehas's events spec's shape, keyed by the cycle id.
- A `tehas chat` client, the MCP tools of industry's own endpoint and `GET /wizard/skills` as a stable route have no 2.0 form.
- The end-to-end tests pin tehas at v2.0.0-alpha.1 or later, since they call `Api::check_manageable`; they read `github_client::legacy::{read, mark_of}` as `github_client::ports::text::{read, mark_of}`, and `testing::fake_github` as `github_client::fake`, with the `fake` feature of their github-client dependency.
- The millwright adapter's `disk` verb sees exit 1, not 69, from the gate for a factory without `disk`.

### Known gaps

- The code is at alpha grade. The grade at the end of I4 (2026-11-25, confirmed by the owner) is adopting: R3 met; R8, R9 and R10 mostly; R1, R2 and R4 to R7 partial ([docs/architecture.md, "Grades"](docs/architecture.md#grades)).
- github-client's checks fold keeps the newest run of each App, check suite and name, not of each workflow and event, until the beta: a re-run of a workflow in a new suite is held beside its older run, so a failed older run can still fail a change whose newer run passed. The fold errs toward a failure, never toward a pass.
- Between the first factory's move to tehas 2.0 and the host's upgrade, a box ticked by hand on GitHub is lost, since tehas 2.0 reads no tick of before 2.0: answers go in words (Adopter action). The workshop and Obeya are stopped through the window, so a press there gets an error, not a silent "answered". The documented order stands through the beta: 1.0.x's own `factory upgrade` moves each factory under 1.0.x, then the host upgrades.
- The concierge and the ticket wizard read GitHub as a stranger through `github_client::anonymous::Anonymous` until 2.1, since GitHub's GraphQL takes no anonymous reader.
- The ticket wizard's read token also reads pull requests on the same repository until 2.1: tehas's ports have no narrower scope.
- The tests that write 1.x's GitHub texts into tehas's fake World read them through `github_client::ports::text` until 2.1.
- The architecture test holds written floors, among them `untyped-signatures` 293, `untyped-fields` 47 and `untyped-defaults` 45, each by group with why it stays; the counts marked "open, beta work" in [docs/architecture.md, "Floors"](docs/architecture.md#floors) and "Departures" are the beta's.

### Not in this alpha

Planned for the first beta, not in alpha.1:

- The concierge, the industrial engineer and the patrol leave industry. All three are still in this alpha, and its release still ships `industry-concierge` and `industry-patrol`.
- About 57 names of the concierge, the engineer and rubrics, the patrol and remanufacture leave the 2.0 surface (remanufacture itself stays).

Planned later, not in alpha.1 and not yet set for a release:

- `ticket.*` and `change.*` events on the stream.
- The tightened architecture checks.

After them the beta stabilizes 2.0, lowers the floors and pays down the departures.

### Every pull request

177 pull requests since v1.0.0, one squashed commit each, grouped by the step of the plan `docs/plans/2026-11-21-coding-standard-v2.md`, oldest first within a group.

#### I0. The test, the rules, the map

- #1544 CI runs the architecture test on pull requests into the 2.0 branch.
- #1543 The architecture test, its checks, the knowledge map and the rubric.
- #1552 The checks made as wide as their rules; Obeya's answers made public.

#### I1. Fakes and tests at the ports

No pull request names this step.

#### I2. One vocabulary for ticket states

- #1547 One vocabulary for ticket states, filled from the queue's label words.

#### I3. The pure crates stay pure

- #1545 The pure crates stay pure: rubrics takes its files from its caller.

#### I4. Adopt tehas's ports, with the GitHub adapter

- #1546 What industry needs of the ports written down; I4 adopts tehas's ports.
- #1643 tehas vendored at T11.6 with tehas-ports; readers move to tehas 2.0's fields.
- #1646 Events: wire's events are tehas-ports' own; the envelopes fit tehas's schemas.
- #1648 Events are raised through tehas-ports' raise_envelope; the fork values are recorded.
- #1672 tehas vendored at P1, c7d77d66a (the ports freeze rule).
- #1673 The bridge between the sync ports and async industry, decided first.
- #1674 Slice 1: host/markers.tsv vendored; the adapter's words table.
- #1679 tehas vendored at P2, 5368f0a8c (T4.5 and T4.6).
- #1677 Slice 3: the adapter's file Ledger, its Notices and health.
- #1682 Slice 3D: one owner for the file lock and the atomic write (the new shared crate files).
- #1683 Slice 2: the adapter foundation (Site, bridge, outcomes, pools, tokens), on P2.
- #1685 Slice 6: the queue core on Mark and Marker; labels.tsv has one production owner.
- #1686 tehas vendored at P3, de8108d38 (the last ports batch before the freeze).
- #1687 Slice 4: the adapter's Identity and CodeHost reads, on P3.
- #1689 Slice 5: the adapter's Tickets and Blueprints reads, on P3.
- #1690 Slice 7: the engineer reads GitHub through tehas's ports.
- #1692 Wiring 1: the code host from the Site, the Ours rule, marker_text and live recordings.
- #1691 Slice 5b: industry's own 1.0 markers are read behind the adapter's reader.
- #1693 tehas vendored at df2e51929 (checks fold statuses and keep every App).
- #1694 Wiring 2: tickets and blueprints from the Site, the health deadline law, the final standing rule.
- #1695 Slice 9: the board and the queue-read cache behind the port.
- #1696 Slice 8: the adapter's TicketWrites and BlueprintWrites (the smaller cut) and the writer of markers, on P3.
- #1697 Slice 4b: the code host reads a change and its body; the engineer reads through the adapter; Interim goes.
- #1699 Routes: the board and the writes from the Site, one cache per site.
- #1698 Slice 8b: the remaining ticket and blueprint writes of the GitHub adapter.
- #1700 tehas vendored at 62ce2d2b (a merged change may have no merge commit; event payloads are non_exhaustive).
- #1701 tehas vendored at 196e14d2 (a made ticket or target is Ok).
- #1703 Slice 10: the adapter's CodeHostWrites.
- #1706 Board reads open changes' files and closers in the list's pages.
- #1702 Slice 13: the loop's reviews read through Board, on a Program's ledger and notices.
- #1704 Slice 12: file-issue and the engineer's findings file through tehas's ports.
- #1705 Reader sync: tehas's marker reader of da5c55804, the comrak oracle, restraints and the in-place edit.
- #1707 Slice 22a: the adapter's release, tag, download and archive reads.
- #1708 Slice 14: the millwright's batch run, its markers and its index's deltas on tehas's ports.
- #1714 Slice 21: industry om on the ports, find_marked and the handoff in the adapter, and the concierge's departure.
- #1713 Slice 15: millwright 2, the release tracker and an ask's subjects on tehas's ports.
- #1715 Slice 17: the workshop's ticket page, its press and SignedOut on tehas's ports.
- #1731 tehas vendored at 422328ba6 (Decided 116 to 129); prepare_one in the adapter.
- #1718 Slice 16: millwright 3, stale, approvals, pulls, overlap, checks and the sweep on tehas's ports.
- #1724 Slices 22b and 22c: the host, provision, service-containers and the fleet on the ports; the App fake goes.
- #1717 Slice 21: the millwright glue reads the App's login through Identity::me.
- #1735 The code host's activity gives every kind of a pull request's timeline; an undated item takes its neighbour's time.
- #1739 Slice 23 preparation: the ledger's twins of tests/it/limit.rs, beside the ports.
- #1741 Slice 23 preparation: fleet's unused GitHub calls go.
- #1737 The millwright's escalation sets up its label alone, then marks; a refused setup never blocks it (Decided 127).
- #1734 Slice 20a: the workshop's sign-in and tokens on tehas's identity port.
- #1736 Slice 18: the workshop's queue, fields and achievements read through tehas's ports.
- #1744 Slice 19: the workshop's milestones, bump, merge and tag go through tehas's ports.
- #1746 Obeya's rows and the workshop's pages show labels no mark can have again; slice 18's labels departure ends.
- #1747 Slice 20b: the wizard's and Obeya's remaining writes, and the debug report, go through tehas's ports.
- #1748 Slice 23a: github-client's surface narrows to the ports.
- #1749 Slice 23b: I4's done tests, I8's untyped floors written, and outages and holds said once each.

#### I5. settings owns its files

- #1549 settings owns its files: the settings edits move into settings.

#### I6. One factory client

- #1550 First part: one factory client, a Factory handle with named methods.
- #1553 Second part: fleet reaches a factory over Backend; gate-client is typed.
- #1725 The millwright reaches a factory one way.

#### I7. Carve the god crates by knowledge

- #1554 The carve, its order and its checks, as the owner chose.
- #1556 github-app folds into github_client::app.
- #1557 The net crate takes web-kit's connector.
- #1559 settings::secrets takes the secret readers; the name rules move to queue.
- #1558 Step 6, first part: the store keeps typed records; mask_secrets moves into scrub.
- #1560 Step 6, second part: the Keep trait and the App's board.
- #1561 Step 6, third part: the panels' read and HTML halves are split.
- #1564 The site crate takes what was left of web-kit; web-kit is gone.
- #1565 Step 10, first part: industry's version is passed in; status::view and the reviews reader come from main.
- #1567 Step 10, second part: mcp.rs deleted, remanufacture::factory, the layout module.
- #1569 Step 11: crates/control becomes industry-loop.
- #1566 Step 7: the workshop-sessions crate.
- #1568 Step 7, tests: the session's tests run on the in-memory Keep fake.
- #1571 Step 8: the workshop-auth crate, with the SignIn seam.
- #1572 Step 12: the provision crate.
- #1578 Step 9: the workshop-sync crate, with ports.rs.
- #1583 Step 13: the service-containers crate.
- #1590 Step 14: industry-loop takes the loop modules.
- #1595 Step 15: the industry-host crate.
- #1606 Step 16: settings views for the engineer and industry-fleet.
- #1611 Step 16: settings' items that no other crate names become private.
- #1620 Step 16: a settings view for service-containers' Obeya container.
- #1640 Step 16: provision's views of [disk], [archive] and [warehouse].
- #1652 Step 17: tests-reach goes back to its fork value, 265 (232 at this release).
- #1649 Step 17: fleet's tests reach 5 modules.
- #1650 Step 17: patrol's tests reach 5 modules.
- #1651 Step 17: the wizard's tests reach 5 modules.
- #1661 Step 16: with_lines and model_key_env go to the pushed form's view, is_industry_env to secrets.
- #1663 Step 16: service-containers' names go to settings::view::names; release_parse goes.
- #1664 Step 16: industry-host is done with no view.
- #1665 Step 16: the workshop's view, settings::view::workshop.
- #1666 Step 16: the small consumers are done with no view.
- #1667 Settings::patrolled: one owner of what a patrol may scan; the workshop's token narrows to it.
- #1669 Step 16 closes: Settings' engineer, fleet and obeya fields become pub(crate).
- #1680 settings-items: its rises since the fork, named as permanent.

#### I8. Typed seams

- #1599 First part: the factory's MCP reads are named and typed in the mcp crate.
- #1602 Second part: the other MCP callers and gate-client's industry reads are named and typed.

#### I9. The contract for 2.0

- #1570 The answer press moves onto tehas answer, beside the old one (issue #1562).
- #1576 Answers go only through tehas answer; a factory without it is refused (issue #1562).
- #1577 The Protolab is dropped; the ticket's first stage becomes Idea.
- #1580 Answers use tehas question's words; the tick path and the old answer press go (issue #1562).
- #1582 What tehas 2.0 removes, moves to plugins or renames, in the plan.
- #1584 All hands is dropped from industry, ahead of tehas 2.0.
- #1585 Every millwright start goes through tehas start.
- #1589 tehas vendored at 8f5678e5, the tip of its v2 branch.
- #1593 tehas vendored at 12a04bed; the product wiki leaves tehas core.
- #1597 tehas vendored at 107e6007; energy use leaves tehas core and the gateway's cluster route goes.
- #1601 tehas vendored at 219cb823; text files, zips, comment links and the review loop leave tehas core.
- #1603 tehas vendored at 6625b5f2; the Protolab is parked and its settings leave instance.env.
- #1609 tehas vendored at 2c892c20; outsource, its proxy and its contractors leave instance.env.
- #1610 tehas vendored at bf6a70d3; All hands leaves industry's fixtures, DROPPED_UPSTREAM and tests.
- #1627 tehas vendored at 40ee4124; the millwright's grant and tehas:prototype leave industry.
- #1631 factory-api's plugin-skills wrappers are building, as tehas's command is.
- #1632 tehas vendored at 6b5b81a8; the host panel's unit and TEHAS_TOP leave industry.
- #1634 The skills routes stay public under one 2.x rule; factory-api passes on fields tehas adds.
- #1635 Panels: the concierge is an item of the host bridge's menu, not a panel line.
- #1644 Contract: a chat item always carries text; blocks is reserved.
- #1645 Answers: a plugin's answer is read, and is never a person's act.
- #1709 Prep: a question of a kind industry does not know is read by its text.
- #1719 Part: the 2.x contract's title, opening rules and U6.
- #1738 The plugin-delivery spec follows tehas's 2.1 plugin spec; tehas#3166 dropped the /out answer path.
- #1742 tehas vendored at ae1e5baae; add_part refuses a part of another parent as Invalid, and the new laws run.
- #1745 tehas vendored at 491a63264; the ticket digest carries the site's label names (Decided 130), and its law runs.
- #1740 The public surface is `api/surface-2.0.txt` (1,393 names; 1,391 after #1751); GET /wizard/skills leaves the stable surface and is marked building; the contract's first-view row says what the code does since slice 18.
- #1751 tehas's signed v2.0.0-alpha.1 vendored, with its front; `factory_api::LOWEST` is v2.0.0-alpha.1 and the features every tehas 2.0 lists are needed (also I12 item 17).

#### I10. The rename

- #1711 Industry moves to tehas-app/tehas-factory, tehas's new repository name.

#### I11. Events

- #1604 First pull request: the events dispatcher, and the events the loop raises from its polls.
- #1608 Second pull request: the /obeya stream carries the event envelopes industry raises.
- #1638 Spec: plugin endpoints, the providers industry registers for its factories.
- #1720 The plugin-delivery spec (specified, not delivered) and the event-names check.

#### I12. Clean house

- #1579 Clean house written into the plan.
- #1581 PR 1: industry upgrade rewrites a 1.0.x config, and cargo xtask config-check.
- #1587 PR 7: TEHAS_TICKET_CONCURRENCY goes.
- #1588 config-check prints a pass line for each factory it loaded.
- #1586 PR 2: test-only helpers and MW_MEM_SCRIPT go.
- #1591 PR 3: Factory::state_check and factory adopt's store_schema go.
- #1592 PR 4: the foreman-era and chat-era refusals go.
- #1596 Step 21: industry's box parser and the tick wording go.
- #1598 PR 5: the per-role app refusals go.
- #1600 PR 6: industry upgrade's floor is 1.0.x.
- #1605 Industry's own MCP server goes, by the owner's decision.
- #1607 config-check --render writes each factory's pushed form, from the one function provision pushes with.
- #1619 PR 13: the concierge's filing limit and its filing remnants go.
- #1622 PR 15: [workshop] retract_links goes; the workshop always retracts.
- #1630 PR 10: factory-api's pre-1.0 aliases go: runs, time, and the step under progress only.
- #1629 PR 9: the disk guard's thaw and factory-api's Freeze go; the industry status view is api 2.
- #1647 config-check --render writes env.redacted, naming the secrets.
- #1656 PR 14: the concierge's draft cards go; a 1.0.x store's drafts become its lines.
- #1658 Item 8: every store migration stays; what 1.0.0 left on disk opens under 2.0.
- #1662 Item 11: a refresh runs tehas refresh --pr N --json.
- #1668 Epic #415's deploy code goes; industry upgrade drops [[app]] and the deploy token.
- #1671 The workshop's terminal chat goes; industry upgrade drops [workshop] terminal_chat.
- #1675 The App's ID is [github] app_id alone; the first-run legacy paths go.
- #1723 Annex items 12 and 20: settings stops parsing [disk] pause_* and [workshop] host_label; Why::Old goes.
- #1722 Annex item 19: the docs sweep outside I9's contract.

#### Docs

- #1541 The plan adds the trio, the adapters and the rename to v2.0.0.
- #1551 The owner's decisions of 2026-11-22 in the plan, the rubric and the ports needs.
- #1633 docs/contributing.md: one build directory per worktree, and when a pull request merges (issue #1594).
- #1743 The plan: alpha grade and beta grade work.

#### Vendor (tehas)

- #1563 cargo xtask tehas pull can vendor tehas from one commit on its v2 branch.

#### Other

- #1636 Four flaky tests wait for a signal or take a bound of their own.
- #1637 Tickets: a plugin's phase is kept and shown by its label's name.
- #1641 Tickets: one order for a plugin's phase, its name typed for Obeya.
- #1660 Fleet: the key file's functions say they are the key's; one unit name; no hex hop.
- #1659 Gateway: the connect-bound test holds under load.
- #1676 github-client tests: longer windows that hold under load (cache write delay 3 s, limit resets 6 s); replaced by #1678.
- #1678 github-client tests: three timing tests made event-driven, with no windows (replaces #1676's).
- #1710 testing: a failing page's panic ends with its failed checks.
- #1712 workshop: the ticket page's file checks wait for the post, never a fixed time.
- #1716 Release: alpha pre-releases (vX.Y.Z-alpha.N).
- #1727 Concierge serve tests wait for what the service says (issue #1628).
- #1726 industry-loop: no refresh for a pull request whose issue has closed (issue #1486).
- #1730 The audit agent test holds with any TMPDIR (issue #1729).
- #1732 The wizard's timing tests wait for what they check (issue #1488).
- #1728 The two credential writers keep a .previous copy (issue #1462).

#### The release

- #1752 Industry 2.0.0-alpha.1: the version, and `.tehas/coding-standard` is v2.
