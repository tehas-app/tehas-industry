# Changelog

Industry's changes, one section per release, newest first. Industry 1.x kept no changelog; the notes of its releases are on the repository's [releases page](https://github.com/tehas-app/tehas-industry/releases).

## Unreleased

- A plant that answers the request for its view list with an error status
  and a large body no longer drops the list industry had kept: the ask now
  reads the status before the body, so an error page of any size keeps the
  list, as the same status with a small body always did.
  (tehas-app/tehas-industry#2866)
- The annex view site now sends `form-action 'none'` and `base-uri 'none'`
  in its content security policy. Those two do not fall back to
  `default-src`, so a view opened on its own answered forms and a base
  until now. (tehas-app/tehas-industry#2865)
- The A2UI reader comes from the Interface (`tehas-interface-a2ui` at its tag v2.3.0-alpha.5) and `crates/a2ui` is deleted. The code is the same; its own tests and the upstream cases run in the Interface's gate. It is the first crate industry takes from a git repository: the first build fetches tehas-app/tehas-interface from GitHub beside the crates of crates.io. No program of industry links it. (tehas-app/tehas-interface#21)
- The pages come from the Interface (`tehas-interface-site`, `-pages` and `-model` at the same tag, v2.3.0-alpha.5) and industry's copy is deleted: the workshop's page templates, panels, scripts and styles, the theme and the Markdown renderer. `industry-workshop` links the new crates, and every page and every file a page loads is the same, byte for byte. Two scripts are served that were not, `features.pure.js` and `flags.pure.js`, the Interface's own for its feature flags; no page loads them and no flag is set. The web server, the sign-in, the view lists, the gate and the annex routes stay industry's. The pages' own tests, the property tests at their larger numbers among them, run in the Interface's gate. (tehas-app/tehas-interface#22)
- The developer tools follow the pages: `cargo xtask oracle-fixture` says where the Interface's scripts are and the oracle's built run uses them, and the steps that named the pages' files, typed their scripts and ran their test pages in a browser are deleted here. `docs/pages.md` says how to change a page across the two repositories. No program of industry changes. (tehas-app/tehas-interface#23)
- `cargo xtask hop` has a second hop, from 2.1: the signed 2.1 release writes a made-up host's state on 2.1's settings, and this tree's `industry` and `industry-workshop` go on from it. The settings check says nothing new, `status` and the loop read the loop's state, the chat and the queue's pin are there, the same addresses answer, and the pages come with the Interface's files; no settings file or secret changes. It runs against v2.1.0, for its settings and state alone, and its two sums are the release's own tarballs'. `cargo xtask hop 2.0` and `cargo xtask hop 2.1` run one hop each. No program of industry changes. (tehas-app/tehas-interface#24)

## v2.3.0-alpha.1 (2026-12-14)

Tagged first as v2.2.0-alpha.1: v2.2.0 became the release that takes GitHub out of the cores, and this work moved to 2.3.

The first alpha of the line, cut from v2.1.0-beta.5: it carries the 2.1 line as at v2.1.0-beta.5 and only these two changes, and is brought up to date with v2.1.0 when that final is out. Like a beta, it goes on a test host only, named by its tag.

- The repository follows tehas-standard std5 (`.tehas/tehas.toml`, `version = "std5"`) with std5's architecture script; std5's three checks join `.tehas/architecture.toml`: `kit-dom-outside-render` at 44 (four workshop pages draw by hand; tehas-app/tehas-industry#2374 moves them), `model-imports` and `model-property-test` at 0.
- The repository keeps jigs (tehas-standard std5 repository.md §10): `.tehas/jigs/jigs.toml` names the standard's jigs, binary, contract, feature, record, port and jig, and `tehas-jig check` (tehas-jig 0.4.0) holds what they write to their specs. No product code changes. (tehas-app/tehas-industry#2761)

## v2.2.0-rc.1 (<date>)

The first release candidate of the 2.2 line. Industry runs no `gh` any more: the adapter plugin that comes with tehas reads and writes the code host for it, in an adapter host beside each part, and the gateway mints each row's token, which does no more than that row needs. Each agent session of the workshop runs as a user of its own, fenced from the workshop's secrets and its own way to the projects, and reaches each project at a scope that writes no code and merges and tags nothing. The workshop's rows reach a factory's backlog and components in repositories of their own, and private release and annex repositories are read again. Your settings and the commands work as in 2.1, but for `[[skills]]` (Known issues). The workshop's millwright does less in an agent session (Known issues). It holds the change of v2.1.9 too. A host on v2.1.9 or on a beta of 2.2 takes it with `sudo industry upgrade --version v2.2.0-rc.1`. A host on an older 2.1 updates to v2.1.9 first, with a plain `sudo industry upgrade`: the latest release is still v2.1.9. These versions belong together: industry v2.2.0-rc.1 and tehas v2.2.0-rc.1. For hosts that may test it on real work: it is what 2.2.0 will be unless a host finds something wrong. Keep a host on 2.1 where a stop would hurt, a host that reaches GitHub through a proxy alone, and until the next candidate a host whose `industry.toml` names a `[[skills]]` repository (see Known issues).

### Upgrading

From v2.1.9 (a host on an older 2.1 runs `sudo industry upgrade` to v2.1.9 first):

1. A host that reaches GitHub through a proxy alone stays on 2.1, and until the next candidate so does a host whose `industry.toml` names a `[[skills]]` repository: on 2.2 each `sudo industry upgrade` stops at those skills, the next candidate's too (Known issues below).
2. Upgrade Incus first where `incus --version` says older than 7.7; 7.8 or newer is advised ("Upgrading Incus" in `deploy/README.md`).
3. Open api.github.com and github.com from the host's bridge before you upgrade: 2.2 needs both, api.github.com for the adapter's app and github.com for git. The upgrade from 2.1 is checked by 2.1's program, which asks only for github.com, so a host that reaches github.com alone is upgraded and not put back. With Docker on the host, look at `systemctl status industry-forward` and `iptables -S DOCKER-USER` ("Upgrading industry" and "Docker on the host").
4. Run `sudo industry upgrade --version v2.2.0-rc.1`. Where the workshop stands, the upgrade runs `sudo industry workshop create` itself; when that fails, run it by hand ("Upgrading industry").
5. With a workshop, add the landing site's callback URL to the app before you sign in (Adopter action). Run `sudo industry doctor`. It says "a container on the bridge cannot reach api.github.com" while that host is still closed, and names each secret that is not set, with the command that sets it ("Upgrading industry", "Secrets").
6. The app's key and client keep their 2.1 names: the upgrade renames no secret, and 2.2 reads `INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` until 2.3, with a notice for each old name it reads. The 2.2 names are `INDUSTRY_ADAPTER_APP_KEY`, `INDUSTRY_ADAPTER_CLIENT_ID` and `INDUSTRY_ADAPTER_CLIENT_SECRET`. Moving them can wait until 2.3; the guide gives the steps for the key ("The app's key from 2.1") and both names of each secret ("The adapter's app").
7. Before you move a factory, do the Adopter action's steps for factories below, and move any alert or log filter of yours on industry's old words for GitHub (the notes of v2.2.0-beta.6). Then the factories, one after the other: set the tag of tehas v2.2.0-rc.1 in the factory's `factory.toml`, merge that, and run `sudo industry factory upgrade <project>`, which drains the factory first and undrains it after. Read the notes of tehas v2.2.0-rc.1 before you move a factory from 2.1. Where a factory needs `sudo industry factory create <project>`, as after a new key, drain it first with `sudo industry factory drain <project>` and undrain it after with `sudo industry factory undrain <project>` ("Factories", "The app's key from 2.1").
8. The way back is `sudo industry upgrade --version <the 2.1 tag> --force`. Where the host set the app's key, client ID and client secret under the new names, it first writes each under its old name, with the value 2.2 acts with, and says each name it wrote, never a value. It stops and disables the adapter hosts of 2.2, and never touches a factory. [S15: the rc.1 release run picks this sentence] A factory goes back to its 2.1 tag of tehas while the industry still runs this release, in the three steps of tehas's notes (tehas-app/tehas-factory#5088), never one `sudo industry factory upgrade <project> --tag <its 2.1 tag>`: take `adapter_client_cert` and `adapter_client_key` out of its `factory.toml`, commit, and run that command, which stops with 78, names the store's copy to go back on and prints root's lines; on the factory's machine root runs those lines one by one, and that copy goes back by hand with the units stopped, as tehas's "Backups and restore" says (what was recorded after it is lost); then commit the tag change and run the command again. Then the industry ("Upgrading industry", "The app's key from 2.1").

From v2.2.0-beta.7, v2.2.0-beta.6 or v2.2.0-beta.5: run `sudo industry upgrade --version v2.2.0-rc.1`, then `sudo industry doctor`, and move each factory to tehas v2.2.0-rc.1 as in step 7. A host on an earlier beta does the adopter action of each beta it skips, in their sections below; from v2.2.0-beta.5 that is beta.6's: move any alert or log filter of yours on industry's old words for GitHub.

### Changes since v2.2.0-beta.7

v2.2.0-beta.1 to beta.7 below give the rest of 2.2.

- The vendored tehas kit, the adapter host and the front door move to the factory's signed v2.2.0-rc.1 release.
- `sudo industry factory stop <project>` right after `sudo industry factory drain <project>` no longer refuses with `not drained` until the factory's next poll: it reads the limit the factory holds now (tehas-app/tehas-industry#3174)
- A factory that industry makes or upgrades on the adapter upstream's path (its factory.toml names adapter_client_cert and adapter_client_key) now pins its labels, so a person's `tehas:ready` starts work: `sudo industry factory create <project>` and `sudo industry factory upgrade <project>` run the factory's `tehas labels` as its user once they have made the labels, and stop, saying what to run, when the labels are not pinned (tehas-app/tehas-industry#3185, tehas-app/tehas-factory#5715)

### Known issues

- [S11g: the rc.1 release run picks this line, or none]
- [S11b: the rc.1 release run picks this line, or none]
- A factory behind the gateway cannot read a file or a picture of an issue in a private project: GitHub gives such a file only to a request with a token, and the gateway sends none there. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle, and a comment on it says so. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory to work from the text alone. This is planned for 2.3 (tehas-app/tehas-industry#3092)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3147)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1. The cure comes in 3.1 (tehas-app/tehas-industry#3148, tehas-app/tehas-factory#5659)
- After `sudo industry secrets unset` of the app's key or client ID, the workshop's container keeps its copy of that secret in `/var/lib/industry-workshop-keys`, and a running workshop keeps signing in with it. To take it out, stop the workshop (`sudo incus exec workshop -- systemctl stop industry-workshop.service`), delete the file there, and run `sudo industry workshop create` (tehas-app/tehas-industry#3162)
- An agent session of the workshop holds no gate to industry's host, since the gate acts above the session's scope. The millwright in the chat no longer drains or undrains a factory, frees or reads its disk (`factory disk` and `factory clean`), reads whether a person drained or stopped it, takes over a pull request that waits on a refresh (`factory stale`), or writes the titles of pull requests from the factory's features (`factory titles`). The `factory disk`, `clean`, `stale` and `titles` verbs and the status read say so when they run. The session is told that draining, undraining and freeing a factory's disk are a person's, on the host, and gives the administrator the command, `sudo industry factory drain <project>` or `sudo industry factory undrain <project>` (tehas-app/tehas-industry#3165)
- In an agent session of the workshop, `mw-mem stats --by-skills` leaves out the chat's shifts per skills commit, and does not say so: the chat's store is the workshop's own, and the session's user cannot read it (tehas-app/tehas-industry#3165)
- On a row of the workshop the agent's `open-change`, `edit-change` and `close-change` are refused: these writes of tehas go by the pull requests' routes, which the scope `agent` no longer writes. So the agent does not open, retitle or close a pull request by these three verbs. In an agent session `factory titles` and `factory stale` stop before that, at the gate, as the line on the gate says. So `industry-millwright titles` and `stale` cannot retitle a pull request (tehas-app/tehas-factory#5661)
- The workshop does not read which issues a blocked issue waits on from its blocked marker (`<!-- tehas:blocked by=N -->` in a comment): the GitHub adapter gives the issue's comments where the workshop does not look for them. Such an issue is still held and does not start, but the queue says that no comment names its blockers, and the app links no "blocked by" relationship for it. It is fixed in the adapter plugin, not yet released (tehas-app/tehas-plugin-github#335)
- An industry whose `industry.toml` names a `[[skills]]` repository cannot install or upgrade those skills on 2.2: the code host's adapter asks for the repository's source archive in a form GitHub refuses, and the command says `the source of <repository> at <commit>: the answer does not read`. `sudo industry upgrade` then stops and leaves the host on the release it runs. Keep such a host on 2.1, or take the `[[skills]]` entries out of `industry.toml` first; when a release pins the adapter plugin with the cure, put them back and run `sudo industry upgrade --version <the tag the host runs>`. It is fixed in the adapter plugin, not yet released (tehas-app/tehas-plugin-github#336)
- The way back to 2.1 is refused while `industry.toml` or a `factory.toml` names the app under `[adapter]`, which 2.1 does not read: it says that v2.1.9 refuses the settings, and nothing is changed. Before you go back, rename `[adapter]` to `[github]` in `industry.toml` and in every `factory.toml`, merge, and wait for the settings pull (`systemctl status industry-pull.service`) (tehas-app/tehas-industry#3180)
- A factory whose `sudo industry factory create <project>` stopped during the install (no tehas in the factory's home yet) can be neither stopped nor destroyed by industry. Stop its machine with `sudo incus stop --force <project>`, then run `sudo industry factory destroy <project> --delete-disk`, and create it again (tehas-app/tehas-industry#3179)

### Adopter action

For a host that comes from 2.1, in this order. A host on v2.2.0-beta.7, v2.2.0-beta.6 or v2.2.0-beta.5 upgrades and moves its factories as Upgrading says:

- A host that reaches GitHub through a proxy alone stays on 2.1 (tehas-app/tehas-industry#3148)
- Move any alert, log filter or script of yours that matches industry's words for GitHub: many messages, the millwright's among them, say the code host, the adapter or the adapter's app since v2.2.0-beta.6, for example `GitHub not read` is now `the adapter was not read` (the notes of v2.2.0-beta.6) (tehas-app/tehas-industry#2935)
- Industry needs Incus 7.7 or newer, and 7.8 or newer is advised, above all to copy a factory's history: upgrade Incus before industry, while no command of industry runs. There is no way back to an older Incus after it ("Upgrading Incus" in `deploy/README.md`)
- Only if a command or the gateway's log has told you `line N: <text>: ...` about a secrets file, under 2.1.5 or earlier: put that line right before you upgrade. If a bare value stood there, change that secret: a part of it stands in the journal (the notes of v2.1.6)
- Open api.github.com and github.com from the host's bridge, then run `sudo industry upgrade --version v2.2.0-rc.1`, then `sudo industry doctor` ("Upgrading industry", "Docker on the host") (tehas-app/tehas-industry#3137)
- With a workshop: the sign-in needs two callback URLs on the app, `<url>/auth/callback` on the landing site's name and on the chat's. An app that an earlier release made has the chat's alone: add the landing site's in the app's settings on GitHub ("Workshop")
- The app's key may stay under `INDUSTRY_GITHUB_APP_KEY`, and the client ID and secret under their old names, until 2.3. To move the key now, follow "The app's key from 2.1": it needs the key's `.pem` file, or a new key from the app's page, then `sudo industry workshop create` with a workshop, and with a new key a drain, create and undrain of each factory on the app key's path. Keep the old key on the app's page until each of them has had one; a `sudo industry factory upgrade <project> --no-drain` pushes no key
- Before you move a factory, look for `PI_RUKAS_FOLLOW` in its `instance.env`: tehas 2.2 refuses `release`, `release:1` and every line from `release:1.1` on. Write `PI_RUKAS_FOLLOW=release:1.0`, or take the line out to follow the version that tehas names (the notes of v2.2.0-beta.1) (tehas-app/tehas-industry#2903)
- With `[archive]`, also before you move a factory: `<dir>/history/<project>/cycles` is a plain folder on the file system of the history; where yours is set up in another way, put the folder itself in its place before the next run. Where a run stops with "Permission denied" or "Operation not permitted", give the archive back with `sudo chown -R industry:industry <dir>` ("Archiving a factory's history") (tehas-app/tehas-industry#3113)
- A factory of a private project with `TEHAS_WORK_IMAGES=on` starts no cycle on an issue with a file or a picture: set `TEHAS_WORK_IMAGES=off` in its `instance.env` before you move it (tehas-app/tehas-industry#3092)
- Then move the factories one after the other: read the notes of tehas v2.2.0-rc.1 first, set `tag = "v2.2.0-rc.1"` in the factory's `factory.toml`, merge, and run `sudo industry factory upgrade <project>` ("Factories")
- Drain a factory before each `sudo industry factory create <project>`, and undrain it after (tehas-app/tehas-industry#3147)
- Run `sudo industry workshop create` after you add a repository to `MW_BACKLOG` or `MW_COMPONENTS`, or take a factory out of `[workshop]`; then see that it ends well. The app of your industry must be installed on each repository those settings name. To take the last factory out, take the whole `[workshop]` section out with what needs it, such as `[annex.obeya]`, let `industry settings check` pass before you merge, then run `sudo systemctl start industry-pull.service` and see in `systemctl status industry-pull.service` that it ended well (the notes of v2.2.0-beta.1 and v2.2.0-beta.5) (tehas-app/tehas-industry#3113, tehas-app/tehas-industry#3131)
- Ask the millwright in the chat no longer to drain or undrain a factory: these are a person's, on the host. Drain or undrain it there with `sudo industry factory drain|undrain <project>` (tehas-app/tehas-industry#3165)

## v2.2.0-beta.7 (2026-12-21)

The seventh beta of the 2.2 line: v2.2.0-beta.6 with one fix, so that tehas-om's field reports reach the code host. A host on v2.2.0-beta.6, v2.2.0-beta.5 or v2.1.9 takes it with `sudo industry upgrade --version v2.2.0-beta.7`: the latest release is still of 2.1, so a plain `sudo industry upgrade` takes v2.1.9, and a host on an older 2.1 goes to v2.1.9 that way first. A host on 2.1 or on an earlier beta does the adopter action of each beta it skips, in their sections below. These versions belong together: industry v2.2.0-beta.7 and tehas v2.2.0-beta.5. For test hosts only.

### Changes

- Field reports from tehas-om are filed on the code host again: `industry om intake` sent each report with a line break at its end, which GitHub's adapter refused beside the report's marker (`open the issue: refused: an input is not valid`), so no report was filed or raised (tehas-app/tehas-industry#3168)

### Known issues

- A factory behind the gateway cannot read a file or a picture of an issue in a private project: GitHub gives such a file only to a request with a token, and the gateway sends none there. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle, and a comment on it says so. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory to work from the text alone. This is planned for 2.3 (tehas-app/tehas-industry#3092)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3147)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1. The cure comes in 3.1 (tehas-app/tehas-industry#3148, tehas-app/tehas-factory#5659)
- After `sudo industry secrets unset` of the app's key or client ID, the workshop's container keeps its copy of that secret in `/var/lib/industry-workshop-keys`, and a running workshop keeps signing in with it. To take it out, stop the workshop (`sudo incus exec workshop -- systemctl stop industry-workshop.service`), delete the file there, and run `sudo industry workshop create` (tehas-app/tehas-industry#3162)
- An agent session of the workshop holds no gate to industry's host, since the gate acts above the session's scope. The millwright in the chat no longer drains or undrains a factory, frees or reads its disk (`factory disk` and `factory clean`), reads whether a person drained or stopped it, takes over a pull request that waits on a refresh (`factory stale`), or writes the titles of pull requests from the factory's features (`factory titles`). The `factory disk`, `clean`, `stale` and `titles` verbs and the status read say so when they run. The session is told that draining, undraining and freeing a factory's disk are a person's, on the host, and gives the administrator the command, `sudo industry factory drain <project>` or `sudo industry factory undrain <project>` (tehas-app/tehas-industry#3165)
- In an agent session of the workshop, `mw-mem stats --by-skills` leaves out the chat's shifts per skills commit, and does not say so: the chat's store is the workshop's own, and the session's user cannot read it (tehas-app/tehas-industry#3165)
- On a row of the workshop the agent's `open-change`, `edit-change` and `close-change` are refused: these writes of tehas go by the pull requests' routes, which the scope `agent` no longer writes. So the agent does not open, retitle or close a pull request by these three verbs. In an agent session `factory titles` and `factory stale` stop before that, at the gate, as the line on the gate says. So `industry-millwright titles` and `stale` cannot retitle a pull request (tehas-app/tehas-factory#5661)

## v2.2.0-beta.6 (2026-12-21)

The sixth beta of the 2.2 line. It holds the code of the coming v2.2.0-rc.1 with the adapter host, the front door and the vendored kit of the factory's published v2.2.0-beta.5, so that the rc.1 runs can serve and record every adapter call against a published, signed factory release. A host on v2.2.0-beta.5, or on v2.1.9, takes it with `sudo industry upgrade --version v2.2.0-beta.6`: the latest release is still of 2.1, so a plain `sudo industry upgrade` takes v2.1.9, and a host on an older 2.1 goes to v2.1.9 that way first. A host on 2.1 or on an earlier beta does the adopter action of each beta it skips, in their sections below. These versions belong together: industry v2.2.0-beta.6 and tehas v2.2.0-beta.5. For test hosts only.

### Changes

- The guide (deploy/README.md) follows v2.2.0-beta.5. "The app's key from 2.1" no longer asks a host that moved the key to set it under `INDUSTRY_GITHUB_APP_KEY` again before it goes back to 2.1: the way back writes the old name itself and says `INDUSTRY_GITHUB_APP_KEY set in industry.env with the value of INDUSTRY_ADAPTER_APP_KEY: <the 2.1 tag> reads the old name alone`, and both names may stay set. The secrets table and the workshop's steps give the client ID and secret as `INDUSTRY_ADAPTER_CLIENT_ID` and `INDUSTRY_ADAPTER_CLIENT_SECRET`, with the older `INDUSTRY_GITHUB_*` names read until 2.3. A host that went back to 2.1 before v2.2.0-beta.5, not v2.2.0-rc.1, still runs the adapter hosts of 2.2, and the pre-release example is `tag=v2.2.0-beta.5`.
- The vendored tehas kit, the adapter host and the front door move to the factory's signed v2.2.0-beta.5 release.
- Many of industry's messages, the millwright's among them, say the code host, the adapter or the adapter's app where they said GitHub or the App. The workshop's lines on GitHub's rate limit and the loop's "who the App is" still say GitHub and the App. Exit codes and the names of settings, secrets and flags are unchanged (tehas-app/tehas-industry#2935)

### Known issues

- A factory behind the gateway cannot read a file or a picture of an issue in a private project: GitHub gives such a file only to a request with a token, and the gateway sends none there. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle, and a comment on it says so. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory to work from the text alone. This is planned for 2.3 (tehas-app/tehas-industry#3092)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3147)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1. The cure comes in 3.1 (tehas-app/tehas-industry#3148, tehas-app/tehas-factory#5659)
- After `sudo industry secrets unset` of the app's key or client ID, the workshop's container keeps its copy of that secret in `/var/lib/industry-workshop-keys`, and a running workshop keeps signing in with it. To take it out, stop the workshop (`sudo incus exec workshop -- systemctl stop industry-workshop.service`), delete the file there, and run `sudo industry workshop create` (tehas-app/tehas-industry#3162)
- An agent session of the workshop holds no gate to industry's host, since the gate acts above the session's scope. The millwright in the chat no longer drains or undrains a factory, frees or reads its disk (`factory disk` and `factory clean`), reads whether a person drained or stopped it, takes over a pull request that waits on a refresh (`factory stale`), or writes the titles of pull requests from the factory's features (`factory titles`). The `factory disk`, `clean`, `stale` and `titles` verbs and the status read say so when they run. The session is told that draining, undraining and freeing a factory's disk are a person's, on the host, and gives the administrator the command, `sudo industry factory drain <project>` or `sudo industry factory undrain <project>` (tehas-app/tehas-industry#3165)
- In an agent session of the workshop, `mw-mem stats --by-skills` leaves out the chat's shifts per skills commit, and does not say so: the chat's store is the workshop's own, and the session's user cannot read it (tehas-app/tehas-industry#3165)
- On a row of the workshop the agent's `open-change`, `edit-change` and `close-change` are refused: these writes of tehas go by the pull requests' routes, which the scope `agent` no longer writes. So the agent does not open, retitle or close a pull request by these three verbs. In an agent session `factory titles` and `factory stale` stop before that, at the gate, as the line on the gate says. So `industry-millwright titles` and `stale` cannot retitle a pull request (tehas-app/tehas-factory#5661)

### Adopter action

- Move any alert or log filter of yours that matches industry's old words for GitHub: for example "GitHub not read" is now "the adapter was not read" (tehas-app/tehas-industry#2935)

## v2.2.0-beta.5 (2026-12-21)

The fifth beta of the 2.2 line. Each agent session of the workshop runs as a user of its own and reaches GitHub only through its own socket, at a scope that writes no code and merges and tags nothing. The workshop reaches a backlog or components in a repository of their own. The way back to 2.1 stops 2.2's adapter hosts and keeps the app's secrets readable by 2.1. It holds the change of v2.1.9 too. A host on v2.2.0-beta.4, or on 2.1, takes it with `sudo industry upgrade --version v2.2.0-beta.5`: the latest release is still of 2.1, so a plain `sudo industry upgrade` takes v2.1.9. These versions belong together: industry v2.2.0-beta.5 and tehas v2.2.0-beta.3. For test hosts only.

### Changes

- The workshop asks the adapter which project the origin of the settings clone names, where it read the remote itself. While the adapter names no project of it, as when the adapter is not up yet at the host's start, the settings pull has no token: the workshop asks again every minute, gives the token once the adapter names the project, and the log says why it waits, once: `the settings pull has no token until the adapter names the project: <clone>: the adapter names no project of origin` (tehas-app/tehas-industry#2889)
- An agent session of the workshop runs as a user of its own, `workshop-agent`, in a unit of its own: the workshop asks for each session on a socket that only its own user may open, and systemd starts the session there. The session's user is in no group of the workshop's, so a program it starts can not use the workshop's own way to the projects, read the workshop's secrets or look into its processes. The chat's verbs reach each project through that project's adapter host, on a socket for agent sessions alone, with the scope `agent` for writes and `read` for reads: they read, and write issues, comments and labels, and can not write code, merge or tag. `sudo industry workshop create` makes the user, the units and the session's own copy of each factory's MCP key (tehas-app/tehas-industry#2924)
- An agent session reads its own fence before it starts pi: where its process may still gain privileges or holds a capability, as when an image's drop-in undoes the unit's `NoNewPrivileges=yes`, it says which, ends with 78 and starts nothing (tehas-app/tehas-industry#2924)
- The session's unit hides the workshop's home: of it a session sees pi's skills and extensions alone, read only, and the factories' settings from the settings folder in the workshop's clone, read only, also when the settings sit in a subfolder of their repository. The millwright skill's scripts read a settings file of the session's own for each factory, which names its own key and no gate (tehas-app/tehas-industry#2924)
- The millwright's memory, with its holds, lessons, asks and actions, moves to `/var/lib/industry-workshop-agent/memory/memory.db`, which the sessions write and the workshop reads for the landing page's activity; the approvals' records move beside it, and the pseudonyms' table and salt to the session's home. `sudo industry workshop create` carries 2.1's memory, approvals' records and pseudonyms' table and salt there once, with the workshop stopped for the copy, says each file it does not carry because it is a link or has a second name, and leaves the old files where they were: the first digest after the upgrade still says which issues' bodies changed since they were listed, and each product keeps the pseudonym its public tickets had (tehas-app/tehas-industry#2924)
- The workshop's refusal to a person who is not one of a factory's allowed labellers asks to add the person's login to `TEHAS_ALLOWED_LABELERS`, where it said their GitHub login. The sign-in button, the pages' texts that send a person to their tickets, and the answers to a person's press name the provider by the label of the adapter plugin the release carries, which is GitHub in this release (tehas-app/tehas-industry#2929)
- `industry workshop create` gives the workshop's container an adapter host for each repository that `MW_BACKLOG` and `MW_COMPONENTS` name in the `millwright.env` of a factory that the workshop shows. The chat's verbs reach such a repository on it: `industry-millwright file-issue`, a search of the backlog, and each verb that names one, which ended with "no row names" before. Two factories that name one repository share its host, and a factory's own repository or the settings repository gets no second. The gateway gives such a host the scopes `agent` and `read` alone, which the agent session's verbs ask (tehas-app/tehas-industry#2924): they read, and write issues, comments and labels, and can not write code there, nor open, merge or approve a pull request. Every other ask of that host is refused. The app of your industry must be installed on the repository. A repository that no setting names is refused as before (tehas-app/tehas-industry#3131)
- Run `sudo industry workshop create` after you add a repository to either setting. When the last setting that names a repository goes, the gateway refuses its host once the host's settings checkout has the change, with no restart, and the next `sudo industry workshop create` takes the host away. A value that is not of the setting's shape names no repository, and `industry workshop create` and `sudo industry doctor` name its file (tehas-app/tehas-industry#3131)
- The known issue of v2.2.0-beta.2 that a backlog or a component in a repository of its own has no adapter host in the workshop's container is cured (tehas-app/tehas-industry#3131)
- The gateway's scope `agent` reads pull requests and no longer writes them by the pull requests' routes, on every row of the workshop. It still writes issues, their comments and their labels. The issues' routes take a pull request's number too, so on a pull request a token of it can still comment, label, retitle, change the body, close and reopen. It can not open a pull request, change its base, merge, review or approve one, push or tag (tehas-app/tehas-industry#3131)
- The way back from 2.2 to a 2.1 release (`sudo industry upgrade --version v2.1.x --force`) stops and disables the adapter hosts of 2.2, which 2.1 does not use: on the host once 2.1's units have passed the check, and in the workshop's container once 2.1's own `workshop create` has taken it. A way back that fails leaves 2.2 whole, its adapter hosts running. Their unit files stay, so the way up again starts them. An adapter host that does not stop is named, with the command that stops it (tehas-app/tehas-industry#3136)
- The gateway passes GitHub's own `Date` header back to a factory and to the workshop's rows. A factory ends a pause GitHub asks for at that date plus its `Retry-After`; before, the gateway's own clock stood in for GitHub's, so the pause ended early or late by the gap between the two clocks (tehas-app/tehas-industry#3146)
- `sudo industry upgrade --version <tag> --force` back to a release before 2.2 writes the adapter's app's key, client id and client secret under their old names (`INDUSTRY_GITHUB_APP_KEY`, `INDUSTRY_GITHUB_CLIENT_ID`, `INDUSTRY_GITHUB_CLIENT_SECRET`) before anything else changes, from the new names a 2.2 host may set alone, and says each name it wrote, never a value. Before, a host with only the new names went back with its workshop's container left on 2.2. Where the names cannot be written, the upgrade stops with nothing changed and names the `sudo industry secrets set` line for each, the value on standard input.

### Known issues

- A factory behind the gateway cannot read a file or a picture of an issue in a private project: GitHub gives such a file only to a request with a token, and the gateway sends none there. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle, and a comment on it says so. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory to work from the text alone. This is planned for 2.3 (tehas-app/tehas-industry#3092)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3147)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1. The cure comes in 3.1 (tehas-app/tehas-industry#3148, tehas-app/tehas-factory#5659)
- After `sudo industry secrets unset` of the app's key or client ID, the workshop's container keeps its copy of that secret in `/var/lib/industry-workshop-keys`, and a running workshop keeps signing in with it. To take it out, stop the workshop (`sudo incus exec workshop -- systemctl stop industry-workshop.service`), delete the file there, and run `sudo industry workshop create`
- An agent session of the workshop holds no gate to industry's host, since the gate acts above the session's scope. The millwright in the chat no longer drains or undrains a factory, frees its disk (`factory disk` and `factory clean`), reads whether a person drained or stopped it, takes over a pull request that waits on a refresh (`factory stale`), or writes the titles of pull requests from the factory's features (`factory titles`). Each of these verbs says so when it runs, and the millwright asks the administrator to drain or undrain with `sudo industry factory drain|undrain <project>` on the host, and to free the disk there (tehas-app/tehas-industry#2924)
- An agent session of the workshop does not read the chat's earlier lines with the millwright's memory verbs, as the chat's store is the workshop's own and its user can not read it. The size of the session's scratch is not in the workshop's warning about memory either (tehas-app/tehas-industry#2924)
- On a row of the workshop the agent's `open-change`, `edit-change` and `close-change` are refused: these writes of tehas go by the pull requests' routes. So `industry-millwright titles` and `stale` cannot retitle a pull request, and no verb opens or closes one over the agent (tehas-app/tehas-factory#5661)

### Adopter action

- A host that went back from 2.2 to 2.1 before this release still runs the adapter hosts of 2.2. Stop them as `deploy/README.md` says under "Upgrading industry" (tehas-app/tehas-industry#3136)
- Before you upgrade from 2.1, open api.github.com and github.com from the host's bridge: 2.2 needs both reachable from a container on the bridge, api.github.com for the adapter's app and github.com for git. The upgrade's check is run by the program already on the host, and 2.1's check asks only for https://github.com. A 2.1 host whose bridge reaches github.com but not api.github.com passes that check and is upgraded, not put back, and then runs 2.2 without api.github.com. Open first the host's firewall for the bridge's traffic out (with Docker on the host, `systemctl status industry-forward` and `iptables -S DOCKER-USER`), then upgrade, then run `sudo industry doctor`: it says "a container on the bridge cannot reach api.github.com" while that host is still closed. A host on v2.2.0-beta.2 or a later beta checks both: a host without them fails the check and is put back on the version it had, and the error names each host the bridge cannot reach. Open both, not one: a host that reaches only one is put back again. An upgrade run by this release or a later one also says so before it puts the host back: "the check needs api.github.com and github.com reachable from a container on the host's bridge, and they are not" (tehas-app/tehas-industry#3137)
- A host from 2.1 keeps the app's key under `INDUSTRY_GITHUB_APP_KEY`: the upgrade renames no secret, and 2.2 reads the key under `INDUSTRY_ADAPTER_APP_KEY` and still under the older name until 2.3, with a notice. Moving it can wait until 2.3; the guide gives the steps (deploy/README.md, "The app's key from 2.1"). The move needs the key's `.pem` file, which a host set up by `industry init` or `sudo industry github setup` never had; without it, make a new key with "Generate a private key" on the app's page on GitHub. Then run `base64 -w0 app.pem | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY && sudo industry secrets unset INDUSTRY_GITHUB_APP_KEY`, and with a workshop `sudo industry workshop create`. With a new key, keep the old one on the app's page until every factory on the app key's path has taken the new one: a factory holds its own copy of the key until industry pushes to it again. A `sudo industry factory upgrade <project>` that moves the factory's tag pushes it, but one with `--no-drain` pushes no key; at the tag it runs, an upgrade does nothing, so run `sudo industry factory drain <project>`, then `sudo industry factory create <project>`, then `sudo industry factory undrain <project>`. `sudo industry doctor` says the same before the move and after it. A host that has moved the key and goes back to 2.1, which reads `INDUSTRY_GITHUB_APP_KEY` alone, sets the key under that name again first: without it, 2.1's gateway mints no token and its `workshop create` stops. The secrets table and the workshop's steps now give the new name first.

## v2.1.9 (2026-12-21)

Take this release soon. It has one change: industry hides a secret in more of what it says about a settings file it cannot read.

These versions belong together: industry v2.1.9, tehas v2.1.3 to v2.1.6, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0, as in v2.1.8, so a factory may run any 2.1 release.

### Changes

- What industry says about a settings file it cannot read goes through its mask, as its logs do: `industry settings check`, the check an upgrade runs, `industry doctor` and the other commands that read the settings. The file and the number of the line are still named.

## v2.2.0-beta.4 (2026-12-21)

The fourth beta of the 2.2 line. Industry hides a secret in more of the forms that a program's output can give it, and the guide names the line that takes a pre-release's tag and says which lines `industry secrets list` tells by their number. A host on v2.2.0-beta.3 takes it with `sudo industry upgrade --version v2.2.0-beta.4`. These versions belong together: industry v2.2.0-beta.4 and tehas v2.2.0-beta.3. For test hosts only.

### Changes

- The vendored tehas kit, and the adapter host and front door industry runs, move to the factory's signed v2.2.0-beta.3 release
- The guide names the `tag=` line as the one to change when you install a pre-release
- Industry hides a secret in more of the forms that a program's output can give it, in its logs and answers and in the workshop's console. A long line is still read in time that grows with its length
- The guide and the contract say which lines of a secrets file `industry secrets list` tells by their number as the list itself decides, on the raw line: a name followed by `==` or `=#`, or by `=` and then nothing but more `=`, blanks or a comment, unless the name is written as programs name their variables; a value in quotes keeps the line listed (tehas-app/tehas-industry#3112)

### Known issues

- The known issues of v2.2.0-beta.2, in its section below, hold for this release too.

## v2.1.8 (2026-12-21)

Take this release soon. It has one change: industry hides a secret in more of the forms that a program's output can give it.

These versions belong together: industry v2.1.8, tehas v2.1.3, v2.1.4 or v2.1.5, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0, as in v2.1.7, so a factory may run any 2.1 release.

### Changes

- Industry hides a secret in more of the forms that a program's output can give it, in its logs and answers and in the workshop's console. A long line is still read in time that grows with its length.

## v2.2.0-beta.3 (2026-12-21)

v2.2.0-beta.2 was tagged but never released: its release run stopped on a test of the workshop that assumed an order the program does not keep. This release carries all of v2.2.0-beta.2, as its section below says, and nothing else: the test now holds its own order. Read the notes of v2.2.0-beta.2 as this release's, its adopter action too. These versions belong together: industry v2.2.0-beta.3 and tehas v2.2.0-beta.1. For test hosts only.

## v2.2.0-beta.2 (2026-12-20)

The second beta of the 2.2 line. Private repositories are read again: a private `[[skills]]` repository, a private release repository and a private annex. The millwright in the workshop's chat works through `industry-millwright` with no login of GitHub, and the gateway gives the workshop's sessions a narrower token. The Release press of a managed factory merges and tags only the version's own bump. The workshop knows the App's own account again, a filed problem gets its label, and the public files and pictures of an issue reach a factory again. `industry secrets list` shows no part of a value with no name, and `industry secrets unset --line` takes such a line out. These versions belong together: industry v2.2.0-beta.2 and tehas v2.2.0-beta.1. For test hosts only. What has not been tried on a real host yet: a person signing in to the workshop, `industry github setup` making the App, and `industry factory create` against GitHub.

### Changes

- A refusal that finds a token of the code host now says `HostToken`, where it said `GithubToken` or `GithubFineGrained` (tehas-app/tehas-industry#2827)
- A private `[[skills]]` repository, a private release repository named by `[backend] release_repo`, and a private annex are read again, as in 2.1. Industry asks for each as a reader with no account first. Where that shows nothing it takes a token that reads the files of that one repository, held in memory for the run alone. The app of your industry must be installed on the repository. A host gets an adapter host for each of these repositories, which `industry init` and the pull of the settings make. The gateway gives one such token a minute for each repository: a second factory made or upgraded from the same private `release_repo` within that minute is refused, and the command says that the site is down or does not answer in time. Run it again after the minute (tehas-app/tehas-industry#2905)
- The gateway gives that token to the host's row of each of these repositories, beside the settings repository's rows, which had it alone. Every other row, and every factory, is refused it as before. It reads which repositories these are while it runs, so a change of them needs no restart of the gateway. While the settings do not load, it gives the host the files of the settings repository alone, and its log says why (tehas-app/tehas-industry#2905)
- The gateway mints a token for the scope word `agent`, which the adapter hosts of the workshop's projects may ask and no other certificate. It reads code, actions, checks and statuses, and writes issues, comments, labels and pull requests' titles. It can not write code, merge or tag, and it is never handed out raw. Nothing of the workshop asks for it yet (tehas-app/tehas-industry#2924)
- A release of a managed factory is merged and tagged only when its pull request is the version bump that industry opened: from the branch `release-vX.Y.Z` of the repository itself, not of a fork, into the default branch. Any other pull request is neither merged by the Release press nor tagged, the pending release is dropped, and the factory's chat says why and what to do next (tehas-app/tehas-industry#2924)
- The gateway serves the workshop's certificates for the factories that `[workshop] factories` names, for the repository that takes the workshop's reports, and for the pull of the settings. A factory's own certificate is served whether the workshop shows the factory or not. The gateway reads the list while it runs: a factory taken out of it is refused to the workshop once the host's settings checkout has the change, and a factory added to it is served once you have run `sudo industry workshop create`. While the settings do not load or name no factory, the gateway gives the workshop the files of the settings repository and nothing else. Its log and `sudo industry doctor` say so, with the reason and what to do. One broken file of any factory holds the chat of the whole workshop back, and the log and `sudo industry doctor` name the file (tehas-app/tehas-industry#2924)
- `industry` reads a clone's remote in GitHub's SSH over HTTPS form for the inventory too, and the workshop takes a settings remote that ends in a slash (tehas-app/tehas-industry#2927)
- A field report that links to any page of another repository shows the link as code. Before, it did so for issues, pull requests, discussions and commits alone (tehas-app/tehas-industry#2927)
- `industry init` installs no `gh` on the host and adds no package source of GitHub's for it: nothing of industry runs it there any more. A `gh` that is installed already stays, and so does its source, since they may be a person's own (tehas-app/tehas-industry#2932)
- The check that `industry init`, `industry upgrade` and `industry doctor` end with asks from a container on the bridge whether each host that the code host's plugin names answers on port 443, and names the one that does not. It asked for GitHub's home page alone before. `api.github.com`, which takes the calls, and `github.com`, which git clones from, fail the check. The others serve files: one that a firewall closes is said, and the check passes (tehas-app/tehas-industry#2932)
- The millwright in the workshop's chat has no login of GitHub any more, and the workshop keeps no token for it. It reads and writes the factory's repository with the verbs of `industry-millwright` in place of `gh`: `change`, `changes`, `issue`, `branch`, `epics`, `list` and `search` read, and `edit`, `comment`, `mark`, `open` and `close` write. `change` tells whether a pull request is merged, whether it conflicts, the verdict of its reviews in one word and whether its checks pass. `issue <n> --comments` is new: it gives an issue's newest 100 comments. What the chat could do with `gh` in 2.1 and has no verb for: the comments of a pull request and the text of its reviews, the text of its diff, the log of a workflow run, the files of a private repository and a clone or fetch of one, and any other search or API call. Do those on GitHub. The `industry workshop create` that `industry upgrade` runs takes the old login away, and the one that 2.1 kept for its pull of the settings (tehas-app/tehas-industry#2932)
- `industry workshop create` installs no `gh` in the workshop's container. In a container that has it, `gh` stays, with no login (tehas-app/tehas-industry#2932)
- A factory behind the gateway reads the public files and pictures that an issue links to again, as it did in 2.1. The gateway refused them, since GitHub serves them from a host that takes no credential. It now passes such a read on when it is on one of the exact rows for these files, and adds no token to it. Every other request to that host is refused as before (tehas-app/tehas-industry#3092)
- The gateway of a host without its secrets names each one it wants and the command that sets it, where it said only that `industry.env` is not there. `industry doctor` names each of these that is not set, with its command, and exits 1: the key of industry's App, the ID and the secret of its sign-in client, the token of each model server, the warehouse's archive key, and the key of a factory's own App. A layer of the secrets that it cannot decrypt, `millwright.env` and each factory's among them, is told as that, and it exits 1 too. The check that `industry init` and `industry upgrade` end with says the same and does not fail on it. No value is shown (tehas-app/tehas-industry#3112)
- A line of a secrets file with no value after its name but `=` or a comment glued to it may be a value with no name. `industry secrets list` tells it by its number and not by its name, and `industry settings check` and `industry doctor` say it and pass. The note says that the line stays in use, for `industry.env` that it goes on to every factory, and what can be done. Nothing is said where the name is in upper case with a `_` or ends in `_proxy`, or where the value is an empty one in quotes (tehas-app/tehas-industry#3112)
- `industry secrets unset --line N` takes out a line that `industry secrets list` tells by its number, and shows nothing of it. Use it for these lines and do not type what looks like their name: it may be a part of a secret, and a command line stays in the shell's history. `deploy/README.md`, "Secrets", has the steps (tehas-app/tehas-industry#3112)
- A line of a secrets file whose name is followed by `==`, or by `=` and a `#` with no blank between, is taken as a value with no name, and `industry secrets list` tells it by its number (tehas-app/tehas-industry#3112)
- The workshop knows the App's own account from its first read again. The 2.2 pre-releases said at every start that it could not be read, and took the App's own labels, comments and links for somebody else's (tehas-app/tehas-industry#3114)
- `industry millwright` and `industry om intake` know the App's own account again too. In the 2.2 pre-releases the batch millwright did not count its own decisions, so its limit of starts for an approval did not hold and it asked the same question again, and a field report whose filing was not seen to end could be filed twice (tehas-app/tehas-industry#3114)
- When the workshop cannot read the App's account as it starts, the first sync that reads it gives the App's id and login to everything that asks for them, with no restart. A millwright session that started before that read ends its shift as soon as it is idle, and the next one is told the login (tehas-app/tehas-industry#3114)
- On a host that ran a 2.2 pre-release, the decisions that were recorded there as another bot's stay recorded so (tehas-app/tehas-industry#3114)
- In the chat `industry-millwright stuck`, `titles` and `stale` find the pull requests again of a factory that works with the industry's own App, and `stale` no longer counts the Millwright's own touches as work on a pull request, for any factory. They were given no login, or the App's login without its `[bot]` (tehas-app/tehas-industry#3114)
- A ticket that a person files as a problem in Obeya gets the label `bug` and its release again. The app sets the label, since the adapter host lets no person set one, and only for a person who may triage the repository, as GitHub held it before. The release is still set as the person, and GitHub sets it only for one who may triage: for anybody else the ticket is filed with neither, and Obeya says both in one answer. What GitHub says of a person is kept for five minutes, so a right just given or taken counts after that. The workshop's journal names the person, the ticket and the factory of each label it set (tehas-app/tehas-industry#3115)
- `industry upgrade` reads a public `[[skills]]` repository that your settings pin by a tag again, as in 2.1. The commit of the tag is asked with `git`, with no account, and an annotated tag leads to its commit. The 2.2 releases before this one stopped there, so a full commit was needed (tehas-app/tehas-industry#3116)
- The gateway forgets a token of its own that GitHub answers with 401, for example because somebody revoked it, and the next request gets a new one. No restart of `industry-gateway` is needed for that. The request that was refused goes back as GitHub answered it and is not sent again. Any other refusal, such as 403, keeps the token, and where GitHub takes no token at all the gateway makes at most one new one a minute for each factory and kind of access (tehas-app/tehas-industry#3124)
- `industry factory create` and `industry factory upgrade` ask GitHub which App the key in a factory's secrets belongs to, when the factory acts as an App of its own. They stop before they change anything when it is another App than `factory.toml` names, and name both; when GitHub does not take the key for that ID; and when the question gets no answer. The question needs the adapter host of tehas v2.2.0-beta.1 or later, which this release brings (tehas-app/tehas-industry#3125)
- The guide says how to install a beta or a release candidate: `latest` names the newest stable release, so name the tag of the pre-release
- `industry upgrade` can run the programs of the release it unpacks again, so the check of the settings before the swap works and an upgrade, or the way back, goes ahead. The upgrade that v2.2.0-alpha.12 or v2.2.0-beta.1 runs stops before it changes anything, with `Permission denied`
- A workshop with no Obeya set up starts again. After the upgrade to v2.2.0-beta.1 it ended at once and restarted for ever, saying that no row names Obeya's repository. Obeya's pages stay shut on such a host

### Adopter action

- If you took a private `[[skills]]` repository out of `industry.toml` for an earlier 2.2 release, put it back once the host runs this one, and once the settings are pulled run `sudo industry upgrade --version <the tag the host runs>`. The same tag is put in place again with the skills. On a pre-release, name the tag: without `--version` the command takes the newest stable release, ends with `is not newer`, installs no skills and offers `--force`, which would move the host down. To upgrade to this release from an earlier 2.2, leave it out until then: the upgrade is run by the old release, which cannot read it (tehas-app/tehas-industry#2905)
- An upgrade to this release from an earlier 2.2 whose own `industry upgrade` still runs is run by the old program, and still stops at a public `[[skills]]` repository pinned by a tag. For that one upgrade pin the full commit, or leave the entry out, until the host runs this release (tehas-app/tehas-industry#3116)
- From v2.2.0-alpha.12 or v2.2.0-beta.1, `sudo industry upgrade` cannot install this release, as the program of the release you have runs that upgrade. Run the installer of this release with its tag named, as deploy/README.md says, then `sudo industry init`. Where your settings name a workshop, run `sudo industry workshop create` after it: init leaves the workshop's container as it is, and the workshop of v2.2.0-beta.1 does not start there without Obeya

### Known issues

- The millwright in the chat reaches the repositories of the workshop's factories. A backlog (`MW_BACKLOG`) or a component (`MW_COMPONENTS`) in a repository of its own has no adapter host in the container, so a verb that names one ends with "no row names" and that repository. Work on those from GitHub until it has one (tehas-app/tehas-industry#2932)
- A factory behind the gateway cannot read a file or a picture of an issue in a private project: GitHub gives such a file only to a request with a token, and the gateway sends none there. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle, and a comment on it says so. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory to work from the text alone. This is planned for 2.3 (tehas-app/tehas-industry#3092)
- An agent session in the workshop may still do more on GitHub than in 2.1. It runs as the same user as the workshop, so a program that it starts can use the workshop's own way to GitHub, which may also write code, merge and tag in the projects that the workshop shows. This release narrows it: the millwright in the chat has no login of GitHub, and the gateway has a scope for the sessions that cannot write code, merge or tag, which nothing asks for yet. The cure, the chat's verbs over a socket of their own, comes before the first release candidate. Until then run this release only on projects where that is acceptable, and protect the branches and tags that matter on GitHub (tehas-app/tehas-industry#2924)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3121)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1.

## v2.1.7 (2026-12-20)

Take this release soon. It has three changes: the Release press of a managed factory merges and tags only the version's own bump, and `industry secrets list` shows no part of a line of a secrets file that it refuses or that may be a value with no name.

These versions belong together: industry v2.1.7, tehas v2.1.3 or v2.1.4, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0, as in v2.1.6, so a factory may run any 2.1 release.

### Adopter action

Only if `industry secrets list` has ever shown you a name that you did not write, or that looks like a piece of a key:

- That line is a value with no name. After the upgrade, `sudo industry secrets list` tells it by its number on standard error and shows none of it.
- Change that secret: a part of it was shown, and may stand in a terminal's scrollback or a log.
- Store the new value under a name: `sudo industry secrets set NAME`, the value on standard input. Then take the old line out without putting the word on a command line, which stays in the shell's history: `read -rs w && sudo industry secrets unset "$w"`, and paste the word at the silent prompt. The command says the word back once, as it says each name it removes.

### Changes

- A release of a managed factory is merged and tagged only when its pull request is the version bump that industry opened: from the branch `release-vX.Y.Z` of the repository itself, not of a fork, into the default branch. Any other pull request is neither merged by the Release press nor tagged, the pending release is dropped, and the factory's chat says why and what to do next.
- `industry secrets list` tells a line of a secrets file that it refuses by its number and the reason alone, on standard error, and lists the names of the other lines as before.
- `industry secrets list` does not list a line that may be a value with no name: one with nothing after its name's `=` but more `=` or what begins with `=` or `#`, unless the name is written as programs name their variables. It tells such a line by its number on standard error, and the line stays in use.

## v2.2.0-beta.1 (2026-12-20)

The first beta of the 2.2 line. Industry no longer talks to GitHub itself: the GitHub plugin that comes with tehas does, through the gateway and an adapter host of its own beside industry. The commands, the workshop and your settings work as in 2.1. These versions belong together: industry v2.2.0-beta.1 and tehas v2.2.0-beta.1. For test hosts only. What has not been tried on a real host yet: a person signing in to the workshop, `industry github setup` making the App, and `industry factory create` against GitHub.

### Changes

- The gateway gives industry's own repositories less: each is served by version 2 of the protocol alone, the host is handed a token of its own for reading only, and the workshop is handed none (tehas-app/tehas-industry#3113)
- `industry factory create` stands the adapter host of every new factory on tehas v2.2.0-alpha.9 or later, also of one that uses its App key and not the gateway. Such a factory started nothing after its creation, because each of its calls to GitHub goes through that host. Off the gateway take tehas v2.2.0-alpha.16 or later: it is the first release that also tells the factory's own units where the host is, and an earlier one still starts nothing. `industry factory create` and `industry factory upgrade` then restart the factory user's systemd manager where it lacks the group that may reach the host. They never do so while a cycle runs: the command stops and says to drain the factory first. A factory of an older release is created and upgraded as before (tehas-app/tehas-industry#3121)
- A factory on a beta or a release candidate of tehas 2.2 is taken for one of 2.2: `industry init` and `industry upgrade` make its client pair, which only a factory on the final got. The line starts at tehas v2.2.0-alpha.9, the first without the built-in GitHub client. A factory whose `factory.toml` names a client pair of its own keeps the files in `/etc/industry/upstream/<factory>/`; they were removed when industry had made a pair for that factory before
- The check that `industry init`, `industry upgrade` and `industry doctor` end with says nothing of the App's key on the machine of a factory off the gateway, which a create and an upgrade give it. It failed for such a factory on the final of tehas 2.2, and `industry upgrade` then put itself back. A factory on the gateway that still holds the key fails the check from tehas v2.2.0-alpha.9 on, and the check names the way out (tehas-app/tehas-industry#3121)
- `industry factory upgrade` stops before it changes the settings or drains the factory when the App's login has a shape a factory refuses, as in 2.1.3. It stopped after the drain and left the factory drained. A factory on the gateway that still runs tehas v2.1.0-beta.3 is no longer given the login's line before its update, which that release stops on
- The gateway knows the workshop. Nothing the workshop sent to a project got through on a 2.2 host, since nobody told the gateway the certificates of its container: now `sudo industry workshop create` does, and `industry upgrade` runs it where the workshop stands. When `workshop create` finds the container gone, it takes the old certificates out before it makes a new one. The certificates of a container that was deleted and not made again go at the next pull of the settings that succeeds, which is tried every five minutes. `industry doctor` names each project whose certificate the gateway does not know. `workshop create` stops when the gateway does not listen for the adapter hosts at the bridge's address: set `adapter_listen` to that address. It stops too when it cannot read a certificate of the container, and changes nothing the gateway knows. The workshop still reaches the settings repository with nothing (tehas-app/tehas-industry#3113)
- `industry github setup` and `industry github check` are back: they make the App of the industry or of one factory, or take one that exists, and check that it reaches every repository. They ask GitHub through the adapter's own program, which must be of a tehas newer than v2.2.0-alpha.16; with an older one they stop before anything is made and name its release. The wait for the installation lasts its ten minutes within GitHub's limit on questions with no credential, and the `[adapter]` lines are printed before it. An App's name with `_` or `.` is refused before the page (tehas-app/tehas-industry#2930)
- Industry's programs name the scope of their calls to the adapter host: the reads on the reading socket, the whole of what the App may do on the other. The host sent nothing before, so no read and no write of industry's own reached GitHub through the gateway
- The gateway names the project of a token it hands out as the adapter host reads it: the id as text, and the name as `owner/name`. The host refused every such token before, so a factory behind the gateway started no cycle, and `industry factory create` and `upgrade` stopped at their first question
- The gateway counts the minute between two tokens it hands out for each factory and scope. It counted one minute for all of them together, so two factories that started or renewed in the same minute stood in each other's way
- The gateway takes a stored query of the adapter host, which names no content type, for the JSON it is. It refused every one of them before. Any other type is refused as it was, and so is a body in a coding, and what the body holds is judged as strictly as before
- The gateway hands out a token that reads the files of the settings repository and does nothing else, to the adapter host of that repository alone. It takes the repository's name from the origin of the settings checkout, and says so on its log when the checkout names none. The adapter host that asks for it comes with the next release of the factory
- This release carries the adapter host and the `tehas` command of tehas v2.2.0-beta.1. The alpha before it carried those of tehas v2.2.0-alpha.16. `industry init` and `industry upgrade` put them on the host, and `industry workshop create` puts the adapter host into the workshop (tehas-app/tehas-industry#2903)
- The sweep names the stopped issues of a factory again, and `factory stale` and `factory overlap` of the millwright answer again. Each asks for the open issues with a given label, and in the 2.2 alphas the adapter host sent nothing for that question (tehas-app/tehas-industry#2903)
- The files of a release can be downloaded through the gateway. The alphas did not let the host go to the store where GitHub keeps them (tehas-app/tehas-industry#2903)
- Industry's programs wait for the adapter host as long as it may work on a question, about half a minute. They gave up after 5 seconds, so a read of many pages ended as a timeout while its answer was on the way (tehas-app/tehas-industry#2903)
- Two commands that ask GitHub at the same moment, such as `industry github check` and `industry factory create`, no longer disturb each other. The one that ended first could take away the folder of the other, which then said that the site could not be reached (tehas-app/tehas-industry#2903)
- `industry github setup` and `industry github check` take a repository whose owner and name are long together. The adapter host of the alphas did not start for one (tehas-app/tehas-industry#2903)
- A text that holds a marker of tehas or industry is no longer sent to GitHub, as in 2.1.3. Such a marker steers a factory, so a copy of it in another text could hold an issue or let it go. This goes for `file-issue` of the millwright and for the field reports of `industry om intake`. The adapter host says what a marker is, and it is asked before anything is searched or written. `file-issue` ends with exit 65 and says whether the text holds a marker, the host could not be asked, or the text is too long (tehas-app/tehas-industry#2920)
- A field report that quotes an older report with its marker is skipped, and the log names the file once. It went out with the older report's mark on it, and that older report could then be taken for filed and never reach GitHub. When the adapter host does not answer, no report is filed, the log says so, and the next pass tries again (tehas-app/tehas-industry#2920)
- `industry workshop create` makes the workshop's checkout of the settings again. On a fresh machine it made none and said nothing, so no new workshop started. It clones with git's own credential helper and a token that reads the settings repository alone, which needs the adapter host of tehas v2.2.0-beta.1, for a public settings repository too. This release brings it. A clone that fails stops the command and says why, and one that is cut never counts as a checkout: a folder there with no commit or no `industry.toml` stops the command, which names it and leaves it. A checkout that 2.1 made is kept, and a run brings it forward when the host's checkout is at another commit. When it cannot, the workshop goes on with the settings it has, the command says so, and the next run that can restarts the workshop on the new ones (tehas-app/tehas-industry#2923)
- The workshop pulls a private settings repository again, every five minutes, with the same helper in place of `gh` and a token that it keeps fresh. That needs the same adapter host. A workshop made by 2.1 is moved over by the `workshop create` that `industry upgrade` runs, and needs no step of yours. The gateway gives the workshop's certificate for the settings repository that one token and refuses it all else, also as a signed-in person (tehas-app/tehas-industry#2923)
- `deploy/install` on a host that runs already marks the gateway, and the `industry init` after it restarts it. Before, the old gateway went on until somebody restarted it (tehas-app/tehas-industry#2923)
- A person signs in again to a workshop on plain http, as the guide sets one up with `url = "http://industry.tehas"`. The alphas of 2.2 named GitHub an https address that is not registered for the App, so GitHub refused the sign-in. The gateway reads `[workshop] url` when it starts: restart it when the address changes between http and https. It needs the adapter host of tehas v2.2.0-beta.1, which this release brings (tehas-app/tehas-industry#2926)
- `industry github setup` registers both callback URLs of the workshop's sign-in on the App it makes, the landing site's and the chat's, on `http` or `https` as `[workshop] url` has it. Before, it registered the chat's alone, and a person could not sign in on the landing site until the other was added by hand. An App that stands already is not changed: add what it lacks in its settings on GitHub (tehas-app/tehas-industry#2926)
- What a signed-in person presses in the workshop gets through the gateway, with that person's own token and for the project of the workshop's row alone: the project's facts, a ticket filed, edited, moved or given a part, a milestone edited, and a change proposed or merged. The project's own address is read and never changed, and no search and no stored query goes out as a person. A factory and the host's own rows reach nothing more as a person than before. It needs the adapter host of tehas v2.2.0-beta.1, which this release brings: the one of v2.2.0-alpha.16 sends nothing as a person (tehas-app/tehas-industry#3113)
- `industry workshop create` starts an adapter host of the workshop that should run and does not, also when no file changed. One that runs and is unchanged is told nothing (tehas-app/tehas-industry#3113)
- The certificate of each adapter host of the workshop carries the name of the host's user. The first `industry workshop create` of this release makes each one anew, with a new key, tells the gateway its pin and restarts the adapter host, with no step by hand. Later runs keep it (tehas-app/tehas-industry#3113)
- `industry init` and `industry workshop create` make a certificate of industry's again when the key beside it is not its own, as after a run that was cut. Such a pair stayed as it was (tehas-app/tehas-industry#3113)
- While pull requests are refreshed, the workshop again reads which files each of them changes, and holds back only the tickets that name one of those files. In the 2.2 alphas the adapter host sent nothing for that read, so every ticket that names a file waited until the refreshes were over, and the log said that the files could not be read. A pull request of more than 100 files, or one whose files cannot be read, still holds every ticket that names a file (tehas-app/tehas-industry#3113)
- `industry factory archive` keeps every cycle of a factory in one folder, `<dir>/history/<project>/cycles`. Until now the first copy stood there and all later ones in `cycles/cycles`: the next run moves those up and says so, and where both hold the same file the later one stays. A copy comes down into a folder of the run's own and moves into the history once it is whole, so a pull that dies on its way leaves nothing there. The cursor is written once the copy is on the disk. What a run brings belongs to the owner of the archive, also when root runs it with `--repo`, so the timer's next run works on with it. The history takes folders and plain files: a copy that holds anything else fails the run, which names it, and the cursor stays (tehas-app/tehas-industry#3113)
- `industry-millwright search` asks for the first 100 hits, the most that GitHub gives in one answer, and says on stderr when there are more. The alphas of 2.2 asked for 200, and GitHub refused the search (tehas-app/tehas-industry#3117)
- A line of a secrets file that Industry refuses is told by its number and the reason alone, as in v2.1.6
- Industry hides a token also where it stands right behind a written escape, as in raw JSON
- Industry hides a token of a GitHub App whole, also in the form GitHub gives them since October 2026: the App's number and a signed part with two dots. What files a ticket for a person or a program, and the check of the settings, read that form the same way
- `industry secrets list` tells a line of a secrets file that it refuses by its number and the reason alone, on standard error, and lists the names of the other lines as before

### Adopter action

- Upgrade the industry first, then its factories of 2.2, one after the other: set `tag = "v2.2.0-beta.1"` in the `factory.toml` of the factory, merge that, and run `sudo industry factory upgrade <project>`. A factory on tehas v2.2.0-alpha.16 starts no work, because it cannot read its queue. Read the notes of tehas v2.2.0-beta.1 before you move a factory from 2.1 (tehas-app/tehas-industry#2903)
- Before that upgrade, look for `PI_RUKAS_FOLLOW` in the `instance.env` of each factory in your settings. tehas v2.2.0-beta.1 refuses `release`, `release:1` and every line from `release:1.1` on. Write `PI_RUKAS_FOLLOW=release:1.0`, or take the line out to follow the version that tehas names (tehas-app/tehas-industry#2903)
- After you take a factory out of `[workshop]`, run `sudo industry workshop create` and see that it ends well. An empty list is refused, and settings that are refused change nothing on the host: to take the last factory out, take the whole `[workshop]` section out with what needs it, such as `[annex.obeya]`, and let `industry settings check` pass before you merge. Then run `sudo systemctl start industry-pull.service` and see in `systemctl status industry-pull.service` that it ended well (tehas-app/tehas-industry#3113)
- `<dir>/history/<project>/cycles` is a plain folder on the file system of the history: where yours is set up in another way, put the folder itself in its place before the next run. A run stops when something else stands at a name it needs, and names it, and `industry factory upgrade` asks it of `cycles` and `cycles/cycles` before it writes the tag or drains the factory (tehas-app/tehas-industry#3113)
- Industry needs Incus 7.7 or newer, and 7.8 or newer is advised, above all to copy a factory's history: upgrade Incus before industry. `incus --version` says which one a host has. On Debian and Ubuntu, with Zabbly's stable packages, which `industry init` installs: `sudo apt-get update && sudo apt-get install --only-upgrade incus`, while no command of industry runs: it cuts every command that works in a machine, so stop the loop and the archive timers, and drain and stop each factory first ("Upgrading Incus" in `deploy/README.md`). There is no way back to an older Incus after it. Where Incus comes from the distribution or from Zabbly's `lts` packages, add Zabbly's stable repository first (https://github.com/zabbly/incus). On any other system take it from the system's own packages or as https://linuxcontainers.org/incus/docs/main/installing/ says. On an older Incus `industry factory archive`, its timer, and `industry factory upgrade` with `[archive]` set stop before they copy anything and say so, `industry init` stops, and `industry doctor` names it (tehas-app/tehas-industry#3113)
- Where a run of root's by an earlier release left folders of its own in the archive, and a run stops with "Permission denied" or "Operation not permitted", give them back: `sudo chown -R industry:industry <dir>`, the `dir` of `[archive]` (tehas-app/tehas-industry#3113)
- Only if a command or the gateway's log has told you `line N: <text>: ...` about a secrets file, under 2.1.5 or earlier or a 2.2 alpha: put that line right before you upgrade. If a bare value stood there, change that secret: a part of it stands in the journal.

### Known issues

- An agent session in the workshop may do more on GitHub than in 2.1. It runs as the same user as the workshop, so a program that it starts can use the workshop's own way to GitHub, which may also write code, merge and tag in the projects that the workshop shows. In 2.1 the session's token could write issues and pull requests alone. The sessions are told not to do it, but nothing stops them. The cure comes before the first release candidate. Until then run this release only on projects where that is acceptable, and protect the branches and tags that matter on GitHub (tehas-app/tehas-industry#2924)
- A factory that reaches GitHub through the industry does not get the files and pictures of an issue, also not those of a public project. With `TEHAS_WORK_IMAGES=on` such an issue starts no cycle. Set `TEHAS_WORK_IMAGES=off` in the `instance.env` of the factory until a later 2.2 release; the cycle then works from the text of the issue alone (tehas-app/tehas-industry#3092)
- A ticket that a person files as a problem in Obeya is filed, but Obeya then says that it could not be marked as a problem, and the ticket gets neither the label `bug` nor its release. Industry 2.1 did both. Put the label and the milestone on it on GitHub (tehas-app/tehas-industry#3113)
- In the workshop's chat the Millwright's `stuck`, `titles` and `stale` stop and ask for `MW_FACTORY_LOGIN` for a factory that works with the industry's own App, so they find none of its pull requests. In 2.1 they did. Look at the pull requests on GitHub. For a factory with an App of its own they answer, but `stale` counts the Millwright's own touches as work on a pull request, which 2.1 did not, so such a pull request can stay off the list of stale ones (tehas-app/tehas-industry#3114)
- `industry factory create` on a factory that is at work and not drained may end a cycle. Where the create has to restart the systemd manager of the factory's user, it stops when a cycle runs, but a cycle that starts right after it looked is ended by the restart. So drain the factory first with `sudo industry factory drain <project>`, which waits for its cycles, then create it and undrain it (tehas-app/tehas-industry#3121)
- A host that reaches GitHub through a proxy alone cannot take this release. The adapter host speaks to GitHub directly and reads no proxy setting, where 2.1 went through `gh`, which does. Keep such a host on 2.1.
- `industry secrets list` can show a line of a secrets file that is a bare value with no name, such as a key that ends in `=`, as if it were a name. Write each line of a secrets file as `NAME=value`.

## v2.1.6 (2026-12-20)

Take this release soon. It has two changes, in what Industry writes to its logs and answers.

These versions belong together: industry v2.1.6, tehas v2.1.3 or v2.1.4, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0, as in v2.1.5, so a factory may run any 2.1 release.

### Adopter action

Only if a command or the gateway's log has told you `line N: <text>: ...` about a secrets file:

- Put that line right before you upgrade. The upgrade stops on it, and the version you have says its text once more.
- If you had put a bare value there, change that secret: a part of it stands in the journal.

### Changes

- Industry hides a token also where it stands right behind a written escape, as in raw JSON. What files a ticket and the check of the settings read it the same way, so a settings file with such a token is refused, with a line that names the place.
- A line of a secrets file that Industry refuses is told by its number and the reason alone.

## v2.1.5 (2026-12-20)

Take this release soon. It has one change, in how Industry hides tokens.

These versions belong together: industry v2.1.5, tehas v2.1.3 or v2.1.4, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0, as in v2.1.4, so a factory may run any 2.1 release.

### Adopter action

None.

### Changes

- Industry hides a token of a GitHub App whole, also in the form GitHub gives them since October 2026: the App's number and a signed part with two dots. What files a ticket for a person or a program, and the check of the settings, read that form the same way.

## v2.1.4 (2026-12-20)

Take this release soon. A host that copies the history of its factories (`[archive]` in `industry.toml`) needs Incus 7.7 or newer for that copy, and 7.8 or newer is advised. With an older Incus `industry factory archive`, its timer, and `industry factory upgrade` stop until Incus is upgraded, and say so. A host without `[archive]` needs nothing new.

These versions belong together: industry v2.1.4, tehas v2.1.3 or v2.1.4, and Obeya v2.0.0. The factory's files industry carries stay those of tehas v2.1.0: neither tehas v2.1.3 nor v2.1.4 changes any of its API or kit files, so a factory may run any 2.1 release.

### Adopter action

- With `[archive]`, look at `incus --version` before you upgrade a factory. Older than 7.7: upgrade Incus while no command of industry runs, because the upgrade cuts every command that works in a machine. There is no way back to an older Incus after it. Where you do not use the archive timer, leave its name out of the last line; with more than one factory, do the steps before and after the `apt-get` line for each.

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

- Zabbly's stable packages, which `industry init` sets up, have it for Debian 12 and 13 and for Ubuntu 22.04, 24.04 and 26.04. They have none for Ubuntu 25.10: move that host to 26.04 first. "[Upgrading Incus](https://github.com/tehas-app/tehas-industry/blob/v2.1.4/deploy/README.md#upgrading-incus)" has the rest.

### Changes

- `industry factory archive` keeps every cycle of a factory in one folder, `<dir>/history/<project>/cycles`. Releases up to 2.1.3 left the first copy there and all later ones in `cycles/cycles`: the next run moves those up and says so, and where both hold the same file the later one stays. A copy comes down into a folder of the run's own and moves into the history once it is whole. The history takes folders and plain files: a copy that holds anything else fails the run, which names it, and the cursor stays. A run also stops when something else stands at a name it needs, and names it: put that somewhere else, then run it again.
- The first `sudo industry workshop create` after the update, which `sudo industry upgrade` runs by itself, applies all of the workshop's files, programs, skills and units once and restarts the workshop, also when nothing in the settings changed. A run after it applies them only when something changed, as before.

## v2.2.0-alpha.12 (2026-12-20)

The twelfth alpha of the 2.2 line. A host that takes this release by its installer gets its adapter programs, and from here on `industry upgrade` goes from one 2.2 release to the next. It puts the `tehas` command of v2.2.0-alpha.16 on its host by itself, and its adapter hosts run on the files of the same release. Some things that are built do not work on a host yet, see below. This alpha is for looking, not for use: a factory behind a 2.2 industry does no work yet, and neither the workshop nor the millwright reads or writes anything on GitHub. Take it on a test host that carries no work. Its installation was tried in tests with the real adapter program and the real release of tehas, and not yet as root on a real host.

### Changes

- `industry init` finds the adapter programs that the installer brought. Before, a host that had no factory files from earlier ended init with an error, and nothing could reach GitHub (tehas-app/tehas-industry#2906)
- `industry upgrade` reads the new release package, with its programs, skills and adapter files. The sum and the signature of the package are checked before it is unpacked, and the adapter files are held to their pin as well. When the check after an upgrade fails, the old adapter files come back with the old programs (tehas-app/tehas-industry#2906)
- The industry's own adapter hosts, on the machine and in the workshop, refused the certificate of their own gateway, so none of their calls to GitHub came through. They now know it by the right pin, and the certificate carries the name or the address of the gateway. A certificate that the industry made is made again from the same key at the upgrade, so the pin your factories hold stays valid. The gateway and the adapter hosts start again once (tehas-app/tehas-industry#3109)
- `industry factory upgrade` does not move a running factory that holds an App key on its machine over to the gateway. If its settings name the certificate and the key for the gateway, the upgrade stops before it changes anything and says to take `adapter_client_cert` and `adapter_client_key` out (tehas-app/tehas-industry#2907)
- Creating and upgrading a factory read the App key again, also for a factory with an App of its own. A key that is no RSA key, or that is the industry's own key, stops the run before anything is touched (tehas-app/tehas-industry#2905)
- The gateway answers whether the App is installed on a project and what it may do there. Creating or upgrading a factory that reads GitHub through the gateway asks it first, and a refusal names what is missing (tehas-app/tehas-industry#3100)
- The workshop no longer asks for the client secret of the App, and holds none: the gateway keeps it (tehas-app/tehas-industry#2926)
- `industry upgrade` stops before it changes anything when the key of the App stands under no name that this release reads, and says which name to set. Before, it took an old name away even where that was the only one (tehas-app/tehas-industry#3119)
- The gateway takes the hosts that a request may reach from the plugin's vetted entry, where `factory.toml` writes no `adapter_origins`. A list that is written is held to as before, and an empty one closes the factory. A download follows the signed address of a file store (tehas-app/tehas-industry#3113)
- `industry init` and the upgrade read the adapter files of the release that runs before a file that an older release left in the programs folder. Such an old file stopped them (tehas-app/tehas-industry#2906)
- An account whose group is root is refused for the adapter child, as one with the user id of root was already. The refusal names the account file (tehas-app/tehas-industry#3103)
- The release of a factory, a public skills repository that your settings name by a full commit, and a public add-on are downloaded again, as a reader with no account (tehas-app/tehas-factory#5588, tehas-app/tehas-industry#2905)
- One `industry init` puts `tehas` on a new host, also when it ends waiting for a secret or the deploy key, and an upgrade that moves to another tehas puts the new one there. It comes from the signed release of tehas and is held to its pin. A `tehas` that somebody else put there is left alone, and only x86-64 gets one (tehas-app/tehas-industry#3101)
- `industry check` says when the `tehas` command is missing or is not the one this release names, and passes all the same (tehas-app/tehas-industry#3101, tehas-app/tehas-industry#3106)
- The old credential host, which nothing called any more, is stopped and taken away at the upgrade. Its user stays (tehas-app/tehas-industry#3109)

### Adopter action

- Use a test host only, and name the version, since `latest` never points at a pre-release. From a 2.1 release, or from v2.2.0-alpha.1 to v2.2.0-alpha.4: `sudo industry upgrade --version v2.2.0-alpha.12`.
- If your settings name a `[[skills]]` repository that is not public, take the entry out before you upgrade. This release cannot read it yet, and its own next upgrade would stop.
- A host on v2.2.0-alpha.8 to v2.2.0-alpha.11 cannot come here by `industry upgrade`: its program does not read the new release package. It stops before it changes anything, with a line that ends in "nothing was changed". Run the installer of this release once as root: `curl -fsSL https://idfq4.upcloudobjects.com/tehas-releases/tehas-industry/v2.2.0-alpha.12/install | sudo sh`. Go on only when it says `installed industry v2.2.0-alpha.12`. Then `sudo industry init`. Where your settings name a workshop, run `sudo industry workshop create` with the same options as when you made it, which brings the new programs into its container. Then restart what runs, for the installer restarts nothing: `sudo systemctl try-restart industry-gateway industry-loop 'industry-adapter@*'` (tehas-app/tehas-industry#2906)
- From this alpha on, `sudo industry upgrade --version <tag>` takes a test host from one 2.2 release to the next.
- If you bring your own certificate for the gateway's adapter listener (`adapter_cert` under `[gateway]`), it must name the host or address of `adapter_name` as a subject alternative name, written out in full: a wildcard is not taken. One without it is refused, with a line that names the file: `industry init` then ends with an error, and an upgrade puts the old release back. Your file is not touched.

### Known in this alpha

- No call to GitHub gets through the gateway of this release. So the queue, the ticket pages and the releases page stay empty, the millwright and the field reports read and file nothing, and a 2.2 factory behind this industry starts no work. A factory of 2.1 goes on as it did (tehas-app/tehas-industry#3113)
- Creating and upgrading a factory that reads GitHub through the gateway still stop before anything is made: the gateway's answer to the ask for a token is not understood (tehas-app/tehas-industry#3113).
- A new factory of 2.2 that does not go through the gateway gets no adapter host, so it starts no work. Until that is mended, run the line that its setup names, `sudo <root-owned copy>/bootstrap.sh plugins <user> --repo <owner/name>`, in the machine of the factory, and then its setup again. This was found by reading the code and not tried on a host (tehas-app/tehas-industry#3121).
- A factory of tehas v2.2.0-alpha.16 starts no work: it cannot read its queue through the adapter host yet (tehas-app/tehas-factory#5608, tehas-app/tehas-factory#5604).
- A skills repository or an add-on that is not public cannot be read yet: the gateway gives no token for it. Nor can a public skills repository that is named by a tag or a branch, so name the full commit. Such an entry under `[[skills]]` stops an upgrade from this alpha before it changes anything (tehas-app/tehas-industry#2905).
- Nobody can sign in to the workshop yet, and nothing can be pressed or filed as a person. The releases page answers that you have to sign in first (tehas-app/tehas-industry#2926, tehas-app/tehas-industry#3093).
- The workshop gets no token from the gateway yet: `gh` in its agent holds none, and the workshop does not pull the settings by itself (tehas-app/tehas-industry#2904, tehas-app/tehas-industry#2925).
- `industry workshop create` makes no checkout of the settings on a new machine, so a new workshop does not start. One that stood before keeps its checkout (tehas-app/tehas-industry#2923).
- The review loop reads no open pull requests, and the checks for stale and for overlapping ones stop: `industry status` and the log say that the code host refused the read (tehas-app/tehas-plugin-github#145).
- The workshop does not tell the touches of the industry's own App from those of others. A sync does not mend it.
- If an upgrade dies between making the certificate again and starting the gateway again, the gateway keeps serving the old one. Restart the gateway by hand (tehas-app/tehas-industry#3109).
- A secret that a script sets before the first `industry init` is kept, but the command ends with an error, because the programs that read it do not run yet. Run init first (tehas-app/tehas-industry#3111).
- `industry init` asks for the key of the App. When it gets no answer it says which secret it waits for, starts nothing, and still ends without an error. Set the secret, then run `sudo industry init` again. If the secrets of a host that already runs are gone, the gateway starts again for ever, and `industry doctor` does not say which one is missing (tehas-app/tehas-industry#3112).
- `industry github setup` and `industry github check` are not in the 2.2 alphas. Make the App on GitHub by hand, and name its ID as `app_id` under `[adapter]` in `industry.toml` of your settings repository. When that is merged, run `sudo systemctl start industry-pull`, set the private key with `base64 -w0 <file> | sudo industry secrets set INDUSTRY_ADAPTER_APP_KEY`, and run `sudo industry init` again. With a workshop, init also waits for `INDUSTRY_ADAPTER_CLIENT_ID` and `INDUSTRY_ADAPTER_CLIENT_SECRET`. A host whose App is set up already needs none of this (tehas-app/tehas-industry#2930).

## v2.2.0-alpha.11 (2026-12-19)

The eleventh alpha of the 2.2 line, on the factory files of tehas v2.2.0-alpha.14. Much of the way back to creating and upgrading a factory is in, but not yet all of it, see below. For test hosts only: interfaces may still change between alphas.

### Changes

- `industry factory create` and `industry factory upgrade` read the release of the factory again, as a reader with no account: no token and no key goes with it. The size, the checksum and the signature are checked before anything is unpacked, and a download that fails leaves nothing behind. The download itself does not go through yet, see below (tehas-app/tehas-industry#2905)
- An upgrade fetches the new release before it changes the settings or stops the factory. A release that cannot be had leaves the factory running as it was (tehas-app/tehas-industry#2905)
- A factory that reads GitHub through the industry is checked first: is the App installed on the project, and may it do what the factory needs. The answer comes before anything is made, and a refusal names what is missing (tehas-app/tehas-industry#2904)
- tehas's labels are made again in the project of such a factory, at its creation and at each upgrade (tehas-app/tehas-industry#2904)
- When a busy project cuts the list of open changes short, the factory's list, the check for stale changes and the check for overlapping ones ask again for less, and say so when that is cut too. A short list is never taken for the whole one, and a change counts as closing an issue only when GitHub says so, not because its branch has the number in its name (tehas-app/tehas-industry#3097)
- The flags `--github-api` and `--github-web` of the workshop are read with a notice and go in 2.3 without a new name. `docs/contract.md` lists every name that 2.2 renames, with the release that stops reading the old one (tehas-app/tehas-industry#2908)
- The files of the factory are those of tehas v2.2.0-alpha.14 (tehas-app/tehas-industry#2903)

### Adopter action

- Upgrade a test host only, and name the version: `sudo industry upgrade --version v2.2.0-alpha.11`, since `latest` never points at a pre-release. Factories of 2.1 and of older 2.2 alphas go on behind this industry as they did.
- Nothing has to be renamed before 2.3.

### Known in this alpha

- Creating a factory from a release and upgrading one still stop. The adapter host of tehas v2.2.0-alpha.14 does not send the download of a release for a reader with no account (tehas-app/tehas-factory#5588), and the gateway does not answer the question about the App yet (tehas-app/tehas-industry#3100). Both stop before anything is made.
- Nobody can sign in to the workshop, and nothing can be pressed or filed as a person (tehas-app/tehas-factory#5591).
- A host that has no factory gets no `tehas` command (tehas-app/tehas-industry#3101).
- The review loop reads no open pull requests, and the checks for stale and for overlapping ones stop: `industry status` and the log say that the code host refused the read. It needs the plugin of a later factory release (tehas-app/tehas-plugin-github#145).
- The workshop does not know the touches of the industry's own App by its login. It tells them from others only after a sync has read the account.

## v2.2.0-alpha.10 (2026-12-19)

The tenth alpha of the 2.2 line. A factory that runs tehas v2.2.0-alpha.13 can read GitHub behind an industry: the gateway lets its calls through, makes its tokens and passes its board reads. For test hosts only: interfaces may still change between alphas.

### Changes

- The gateway decides each call of a factory by the plugin's vetted entry: the factory's own project is open to it with its own narrowed token, and every other project, account and site is refused. It had no table before, so it refused every adapter request of a factory of the eleventh alpha or later (tehas-app/tehas-industry#3094)
- A factory's board reads go through. The gateway passes the released queries of the plugin alone, held to the factory's own project, and refuses any other text (tehas-app/tehas-industry#3096)
- The gateway reads the key of the App and its sign in client under their new names. In the ninth alpha it read the old names alone, so a host that had renamed its secrets, or was set up new, got no tokens and no word of the cause (tehas-app/tehas-industry#2908)
- When `[adapter]` names the App and its key is missing, the gateway starts, serves the models, says which secret is missing, and gives that cause to every call that asks for a token (tehas-app/tehas-industry#2908)
- The gateway makes the tokens of the factories again, narrowed to one repository and to the permissions asked (tehas-app/tehas-industry#3090)
- Every industry listens for adapter connections, each with a client certificate of its own (tehas-app/tehas-industry#3091)
- The files of the factory are those of tehas-factory v2.2.0-alpha.13 (tehas-app/tehas-industry#3094)

### Adopter action

- Upgrade a test host only, and name the version: `sudo industry upgrade --version v2.2.0-alpha.10`, since `latest` never points at a pre-release. Upgrade the industry first. `industry factory upgrade` stops in this alpha, see below; a factory that runs tehas v2.2.0-alpha.13 already needs nothing more. Factories of 2.1 and of older 2.2 alphas go on behind this industry as they did.
- If you renamed the secrets with the ninth alpha and its factories got no tokens since, the upgrade is the cure. Nothing has to be renamed back.

### Known in this alpha

- Creating, installing and upgrading a factory stop on a host that has a GitHub App set up, whichever name its key has. The industry cannot read the key until the credential work is in (tehas-app/tehas-factory#5533).
- Nobody can sign in to the workshop, and nothing can be pressed or filed as a person. Both wait for the same work.
- The workshop does not know the touches of the industry's own App by its login. It tells them from others only after a sync has read the account.
- The review loop reads no open pull requests, and the checks for stale and for overlapping ones stop: `industry status` and the log say that the code host refused the read. It needs a later alpha of the plugin (tehas-app/tehas-plugin-github#145).

## v2.2.0-alpha.9 (2026-12-18)

The ninth alpha of the 2.2 line brings its new public names. For test hosts only: interfaces may still change between alphas.

### Changes

- The table `[github]` in `industry.toml` and `factory.toml` is now `[adapter]`, and the five `INDUSTRY_GITHUB_` secrets of the App and of signing in are now `INDUSTRY_ADAPTER_` secrets (tehas-app/tehas-industry#2908)
- Every old name is still read until 2.3. Where both names stand, the new one wins. The program names each old one once, with the name that replaced it, and never shows a value (tehas-app/tehas-industry#2909)
- A new host is asked for the new names alone. An edit of industry.toml keeps the table name the file has, and the upgrade renames nothing. Setting or removing the App of a factory writes factory.toml under the new name (tehas-app/tehas-industry#2908, tehas-app/tehas-industry#2909)
- `api/surface-2.2.txt` lists the public names of 2.2 (tehas-app/tehas-industry#2910)

### Adopter action

- Nothing has to change now. Rename `[github]` to `[adapter]` and the five secrets when it suits you, before 2.3.
- Upgrade a test host only, and name the version: `sudo industry upgrade --version v2.2.0-alpha.9`, since `latest` never points at a pre-release.

### Known in this alpha

- Creating, installing and upgrading a factory stop at the App key.
- Signing in and every other credential call wait for the credential port work.
- The App touch de-duplication by login has stopped.

## v2.2.0-alpha.8 (2026-12-18)

The eighth alpha of the 2.2 line, and the first with packages since v2.2.0-alpha.4: the fifth, the sixth and the seventh published none, so it carries their changes too. The release now packs the adapter's pinned files and nothing else of the factory package beside them. For test hosts only: interfaces may still change between alphas. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.8`), since `latest` never points at a pre-release.

### Changes since v2.2.0-alpha.7

- The release packs only the pinned files of the adapter: the pack filled the adapter folder with the whole libexec of the factory package, which holds programs of its own, and the release of the seventh alpha failed at it (tehas-app/tehas-industry#3086).
- A page of a private repository answers only a person who may read that repository, as in 2.1; the earlier alphas of 2.2 lacked this check (tehas-app/tehas-industry#3083)
- A failed factory create removes the instance home it made (tehas-app/tehas-industry#3049)
- The workshop says a few of a view list's left out views and a count, at most once in ten minutes (tehas-app/tehas-industry#3042)
- The view site refuses a file larger than 16 MiB and never reads one whole (tehas-app/tehas-industry#3041)
- The built-in GitHub client is gone from the industry (tehas-app/tehas-industry#3080)

### Known in this alpha

- Creating, installing and upgrading a factory stop at the App key.
- Signing in and every other credential call wait for the credential port work.
- The App touch de-duplication by login has stopped.

## v2.2.0-alpha.7 (2026-12-18)

The seventh alpha of the 2.2 line. It published no packages: its release stopped at the pack, and its changes come with the eighth alpha. The pages of a private repository are read again only by people who may read that repository, and the fixes of 2.1.3 are in. For test hosts only: interfaces may still change between alphas.

### Changes since v2.2.0-alpha.6

- A page of a private repository answers only a person who may read that repository, as in 2.1; the earlier alphas of 2.2 lacked this check (tehas-app/tehas-industry#3083)
- A failed factory create removes the instance home it made (tehas-app/tehas-industry#3049)
- The workshop says a few of a view list's left out views and a count, at most once in ten minutes (tehas-app/tehas-industry#3042)
- The view site refuses a file larger than 16 MiB and never reads one whole (tehas-app/tehas-industry#3041)
- The built-in GitHub client is gone from the industry (tehas-app/tehas-industry#3080)

### Known in this alpha

- Creating, installing and upgrading a factory stop at the App key.
- Signing in and every other credential call wait for the credential port work.
- The App touch de-duplication by login has stopped.

## v2.2.0-alpha.6 (2026-12-18)

The sixth alpha of the 2.2 line: the millwright gains the verbs its skills were missing, the gateway adapter lays down its mint and its sign-in exchange until the credential port returns, the gate tests read the factory api through the factory api crate itself, the release path stops when its own checks fail, the release pack reads the pinned factory package by the folder it holds so the release runs publish again, and the last uses of the GitHub client outside the gateway are ended. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.6`), since `latest` never points at a pre-release.

### Changes since v2.2.0-alpha.5

- The millwright gains the verbs its skills were missing (tehas-app/tehas-industry#3066)
- The gateway adapter lays down its mint and its sign-in exchange until the credential port returns (tehas-app/tehas-industry#3067)
- The gate tests read the factory api through the factory api crate, and the release path stops when its own checks fail (tehas-app/tehas-industry#3070)
- The release pack reads the pinned factory package by the folder it holds, so the release runs publish again (tehas-app/tehas-industry#3073)
- The last uses of the GitHub client outside the gateway are ended (tehas-app/tehas-industry#3076)

### Known in this alpha

- No credential runs under an industry until the sign-in and the open calls return with the credential port work.
- Factory create, install and upgrade stop at the App key.
- The App touch de-duplication by login has stopped.
- v2.2.0-alpha.5 published no release.

## v2.2.0-alpha.5 (2026-12-17)

The fifth alpha of the 2.2 line: the millwright's last fixture readers ride the ports and its ten neutral verbs arrive, its skills name those verbs for every plain code host line, the hold fixtures ride the fake's marker objects, the adapter hosts of a machine and of the workshop's container stand up, and the release ships as one package with a single top folder. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.5`), since `latest` never points at a pre-release.

### Changes since v2.2.0-alpha.4

- The last fixture readers of the millwright ride the ports (tehas-app/tehas-industry#3031)
- The hold fixtures ride the fake's marker objects (tehas-app/tehas-industry#3033)
- The millwright's ten neutral verbs (tehas-app/tehas-industry#3036)
- The adapter hosts of an industry machine (tehas-app/tehas-industry#3039)
- The adapter hosts of the workshop's container (tehas-app/tehas-industry#3044)
- The industry release gains a package with one top folder (tehas-app/tehas-industry#3047)
- The plain code host lines of the millwright skills ride its ten neutral verbs (tehas-app/tehas-industry#3051)
- The machine's adapter host and the workshop's container call one shared copy of their rules in the provision crate (tehas-app/tehas-industry#3043)
- The release packing and the installer proofs tighten, with new laws over the shape they name and the signature check reading the fixed string (tehas-app/tehas-industry#3045)

### Known in this alpha

- The workshop sign in answers with one plain refusal until it returns with the credential host's exchange.
- The cut red list stands until its cures land: the person's credential cut leaves the obeya routes red, the millwright's marker rules wait for the marker text read of DS5, and the two om laws wait for their cure (tehas-app/tehas-industry#3019); count only.

## v2.2.0-alpha.4 (2026-12-16)

The fourth alpha of the 2.2 line: the seam crate holds its rows, its sites and a host for tests, the caller half is vendored with the adapter pinned, the release fetches leave the host and the provision side, and the package token minting leaves the industry end onto the seam. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.4`), since `latest` never points at a pre-release.

### Changes since v2.2.0-alpha.3

- The caller half vendored, the adapter pinned (tehas-app/tehas-industry#3006)
- The retired working branch name goes out of current prose (tehas-app/tehas-industry#3007)
- The host and the provision side stop fetching releases (tehas-app/tehas-industry#2985)
- The provision manifest tests read the pin in both its forms (tehas-app/tehas-industry#3010)
- The seam crate gains its rows, its sites and a host for tests, and the folder check skips the recipe copy the vendored adapter writes (tehas-app/tehas-industry#3013)
- The code host reads move onto the seam for the workshop, the file issue and the loop (tehas-app/tehas-industry#3017, tehas-app/tehas-industry#3018, tehas-app/tehas-industry#3020, tehas-app/tehas-industry#3021)
- The om and millwright reads ride the seam, the package token minting leaving the industry end (tehas-app/tehas-industry#3024)

### Known in this alpha

- Two om laws stand red on the red list of the line under the cut comment, the marker refusal returning with tehas-app/tehas-industry#2920; the release-read laws named by tehas-app/tehas-industry#2985 stand red until their units bring them onto the seam's test host.

## v2.2.0-alpha.3 (2026-12-16)

The third alpha of the 2.2 line: the GitHub work keeps leaving the core and lives in the GitHub plugin instead. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.3`), since `latest` never points at a pre-release.

## v2.2.0-alpha.2 (2026-12-16)

The second alpha of the 2.2 line: the GitHub work keeps leaving the core and lives in the GitHub plugin instead. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.2`), since `latest` never points at a pre-release.

## v2.2.0-alpha.1 (2026-12-16)

The first alpha of the 2.2 line: the GitHub work starts leaving the core and lives in the GitHub plugin instead. Upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.2.0-alpha.1`), since `latest` never points at a pre-release.

## v2.1.0 (2026-12-15)

Industry 2.1 takes the ticket wizard away, makes the create and the upgrade of a factory end well by themselves, and makes the settings ready for annexes, of which Obeya is the first. GitHub works as in 2.0: a factory keeps its App key.

**If people use Obeya on your host, stay on industry 2.0 for now.** In 2.1 Obeya's room opens without data (tehas-app/tehas-industry#2586). The chats are kept, and Obeya follows in a later release. An upgrade of a host whose settings hold `[obeya]` is refused before anything changes.

These versions belong together: industry v2.1.0, tehas v2.1.0 and the GitHub plugin v1.0.0, which comes with tehas.

### Changes

What 2.1 changes from 2.0.x:

- Obeya's settings move from `[obeya]` to `[annex.obeya]`, and from `obeya = true` to `annexes = ["obeya"]` under `[workshop]`. `sudo industry annex apply obeya` takes the place of `industry obeya create`, and Obeya's key is now `INDUSTRY_ANNEX_OBEYA_KEY` (tehas-app/tehas-industry#2263).
- The settings name the Obeya release to run. A release that does not fit this industry is refused before anything changes (tehas-app/tehas-industry#2105).
- The ticket wizard is removed, with its command, its program and its settings (tehas-app/tehas-industry#2745).
- A host on 2.0.x upgrades to 2.1 with `sudo industry upgrade --version v2.1.0` (tehas-app/tehas-industry#2868).
- The first `industry factory create` of a factory ends well by itself. You no longer run `tehas update --pending` and create it again (tehas-app/tehas-industry#2872).
- The workshop reads a factory's tickets again. GitHub had refused its question (tehas-app/tehas-industry#2879).
- A factory can move to a tehas 2.0 release again, back from 2.1 or from 2.0.0 to 2.0.1 (tehas-app/tehas-industry#2880).

### Known issues

- Obeya's room shows no data: no chat, no tickets and no releases (tehas-app/tehas-industry#2586). Its release v2.0.0-rc.4 is a pre-release for a test host. With the wizard gone too, file tickets on GitHub.
- The path of a factory through the gateway is still being built: a factory on it finds no work. A factory that has to work names no `adapter_client_cert` and no `adapter_client_key` in its `factory.toml` (tehas-app/tehas-factory#5102, tehas-app/tehas-factory#5103, tehas-app/tehas-factory#5104).
- The first build of a sandbox image takes long. On a test host, an upgrade that had to build one took 18 minutes. Let it run.
- `industry factory upgrade --no-drain` is refused. Run it without the flag: it drains the factory and undrains it by itself.
- Industry asks GitHub for a factory's release without signing in, and GitHub allows 60 such requests an hour for one address. When they are spent, a create or an upgrade stops until the hour is over (tehas-app/tehas-industry#2798).

### Adopter action

Before the upgrade:

- If people use Obeya on the host, do not upgrade yet.
- If the settings hold `[obeya]` and nobody uses Obeya, take `[obeya]`, `[obeya.limits]`, `[obeya.release]` and every `obeya` line under `[workshop]` out of `industry.toml` and each `factory.toml`, in one change. The upgrade refuses the old names. Step 1 of "[Obeya from 2.0](https://github.com/tehas-app/tehas-industry/blob/v2.1.0/deploy/README.md#obeya-from-20)" shows how (tehas-app/tehas-industry#2335).

After the upgrade:

- Move each factory to tehas v2.1.0: `sudo industry factory upgrade <project> --tag v2.1.0`. `industry upgrade` does not touch a factory. The command drains the factory, undrains it again, and writes the tag into its `factory.toml`: commit that change.
- Put `TEHAS_HOST_ADDR=0.0.0.0` into the `instance.env` of each factory that does not have it. Without it the workshop cannot reach the factory and gets 502. "[Factories](https://github.com/tehas-app/tehas-industry/blob/v2.1.0/deploy/README.md#factories)" says how to bring it to a running factory.
- If the host ran the wizard, follow "[The ticket wizard from 2.0](https://github.com/tehas-app/tehas-industry/blob/v2.1.0/deploy/README.md#the-ticket-wizard-from-20)": take its settings out, unset its key and delete its container.
- If the host ran a 2.1 pre-release, take `adapter_client_cert` and `adapter_client_key` out of each `factory.toml` and upgrade the factory to tehas v2.1.0. If it runs tehas v2.1.0-rc.1 or an older 2.1 pre-release, first give the App "Commit statuses: Read and write" for this one upgrade (tehas-app/tehas-industry#2834, tehas-app/tehas-factory#5113).

To go back to 2.0 on a host that tried Obeya 2.0, take Obeya's new names out of the settings first: 2.0 refuses them and stops before anything changes.

## v2.1.0-rc.4 (2026-12-15)

The fourth release candidate of the 2.1 line: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-rc.4`), since `latest` never points at a pre-release. It forms one set with tehas v2.1.0-rc.3, Obeya v2.0.0-rc.4 and the GitHub plugin v1.0.0-rc.10. The vendored tehas kit stays the one of tehas v2.1.0-rc.3.

- The workshop reads a factory's tickets again. Its question to GitHub asked for a bot among an issue's assignees, where GitHub keeps only users, and GitHub refused the whole question, so no open or closed ticket was read. Every question industry sends to GitHub's GraphQL is now held to GitHub's published schema in the tests, and the fake GitHub of the tests refuses what GitHub would refuse. Adopter action: none beside the upgrade (tehas-app/tehas-industry#2879).
- A factory can move to a tehas 2.0 release again: back from 2.1, and from 2.0.0 to 2.0.1. `industry factory upgrade` ran the release's `bootstrap.sh plugins`, a part that tehas has only since v2.1.0-alpha.1, so the upgrade stopped with exit 64 after `tehas update` had moved the machine, and the factory stayed drained. It now runs no such step for a release without the part. What that part of a 2.1 release made on the machine stays, and 2.0 reads none of it. Adopter action: for a factory that industry v2.1.0-beta.2 to v2.1.0-rc.3 left drained this way, commit the new tag that the first run wrote into its `factory.toml`, then run the same command again with its `--tag`, which finishes it. Until the tag is committed the second run stops with 78, and without `--tag` it can move the factory to the newest final release instead. A factory whose `factory.toml` names a client pair cannot go to 2.0: take the pair out first.
- What a factory's release takes is now told by the first tehas release that takes it, not by the tag of the vendored kit, which moves with every release of industry. The upgrade gives the App key back before `tehas update` to every factory that runs tehas v2.1.0-beta.3 or newer and names no client pair. The first notes of v2.1.0-rc.2 and v2.1.0-rc.3 below promise this, and there it held only for a factory on the kit's own release or a newer one: tehas v2.1.0-beta.6 for industry v2.1.0-rc.2, tehas v2.1.0-rc.3 for industry v2.1.0-rc.3 (tehas-app/tehas-industry#2841).

## v2.1.0-rc.3 (2026-12-15)

The third release candidate of the 2.1 line: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-rc.3`), since `latest` never points at a pre-release. It forms one set with tehas v2.1.0-rc.3, whose signed kit it is built on, and Obeya v2.0.0-rc.4. It carries everything on the v2.1 line since v2.1.0-rc.2. The path of a factory through the gateway's adapter listener is still being built and does no work in this release: a factory that has to work names no client pair.

- `industry factory upgrade` writes the App key file decoded, as the install does, so `openssl` can read it (tehas-app/tehas-industry#2859, tehas-app/tehas-industry#2857). Adopter action: do not use industry v2.1.0-rc.2 to upgrade a factory that runs tehas v2.1.0-beta.6 or newer. A factory that such an upgrade left drained comes back with an upgrade by this release: the secrets still hold its key.
- A host on industry 2.0.x can upgrade to 2.1 again. The upgrade is driven by 2.0's own program, which installs the ticket wizard's program by name, and v2.1.0-beta.3 to v2.1.0-rc.2 did not carry it: the upgrade stopped there and put 2.0 back. The release now carries a stub of that name, which no host keeps, and a check that fails after the swap puts the old programs and skills back. Tests cover it; the upgrade itself is run on a machine with this candidate (tehas-app/tehas-industry#2868, tehas-app/tehas-industry#2870).
- The first `industry factory create` of a factory no longer stops at `Follow-ups: NOT DONE`: it runs `tehas update --pending` before its last check (tehas-app/tehas-industry#2872, tehas-app/tehas-industry#2873).
- The workshop's sign-in files, the App's key, client ID and client secret, stand in a folder of root's in the container, `/var/lib/industry-workshop-keys`. The service starts as root, reads them, and then runs as the workshop's user. `industry upgrade` does this with its `workshop create` step; when that step fails, run `sudo industry workshop create` by hand (tehas-app/tehas-industry#2860).
- The vendored tehas kit moves from v2.1.0-beta.6 to the factory's signed tehas v2.1.0-rc.3 release (tehas-app/tehas-industry#2858 and this release's own commit). A factory that names no client pair keeps its App key on create and upgrade, as before.

## v2.1.0-rc.2 (2026-12-15)

The second release candidate of the 2.1 line, the code reduction and cleanup one: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-rc.2`), since `latest` never points at a pre-release. An rc carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.6 kit, and it carries everything on the v2.1 line since v2.1.0-rc.1. The path of a factory through the gateway's adapter listener is still being built and does no work in this release: a factory on it finds no work. The notes below on that path are for a host that tries it.

- A factory is put on the gateway only where its `factory.toml` names the client pair, `adapter_client_cert` and `adapter_client_key`. Every other factory keeps its App key on create and upgrade, as on 2.0. v2.1.0-rc.1 moved every factory on a 2.1 release onto the gateway and took its App key away; such a factory comes back with its next upgrade once the pair is out of its settings: the upgrade puts the App key back on the machine before `tehas update` needs it, and a run that stopped half way can be run again. The example settings no longer name the pair or the listener (tehas-app/tehas-industry#2834, tehas-app/tehas-industry#2841).
- Adopter action for a host that ran v2.1.0-rc.1 or an earlier 2.1 pre-release: take `adapter_client_cert` and `adapter_client_key` out of the `factory.toml` of every factory that has to work, a copy of the old example names both, and upgrade the factory to tehas v2.1.0-rc.2 or newer. The tehas the factory runs now does that update, and up to v2.1.0-rc.1 it asks GitHub to write commit statuses, which an App made by industry's setup may not do: for this one upgrade give the App "Commit statuses: Read and write" and accept it on the installation, or destroy the factory and create it again. This way back is covered by tests and has not been run on a host yet (tehas-app/tehas-industry#2834, tehas-app/tehas-industry#2841, tehas-app/tehas-factory#5113).
- Adopter action for every factory on a 2.1 release: give it tehas v2.1.0-rc.2 or newer. With v2.1.0-beta.6 to v2.1.0-rc.1 a factory on its App key can lose GitHub when its plugins part runs, and a second create of it can stop (tehas-app/tehas-factory#5099, tehas-app/tehas-factory#5101).
- The adapter listener's certificates may be named from inside the settings checkout: a path inside the checkout is read from each reader's own copy of that checkout, so a host that names the listener starts its workshop from its own clone with no certificate copied by hand, and stays so across a refresh of the clone. An absolute path keeps its meaning for the host's readers. The key stays an absolute host path, and no settings checkout holds a private key (tehas-app/tehas-industry#2793).
- The create's install of a release stages the installer's unpack in a fresh directory under `/var/lib`: root opens it at mode exactly 0755, every parent is root's and written by root alone, and it is removed when the install ends either way, so the staged bootstrap can run its user's part as the factory's login user and a factory install of a release reaches the machine (tehas-app/tehas-industry#2796).
- The create of a factory whose settings name the adapter upstream runs the release's plugins part itself before `tehas setup`, from a root's own copy of the checked release, so the adapter host and the operator stand when the setup mints its token and the first create completes (tehas-app/tehas-industry#2803).
- The create's plugins call carries the instance's repository read from the HOST's settings of the factory, never from the machine's own record the factory's user can write, and a factory whose settings name none is refused with its name before anything reaches the machine (tehas-app/tehas-industry#2803).
- The upgrade's plugins call carries the repository the same way, since an instance that comes from 2.0 has no adapter host unit to read it from either; the option is given only to a factory release that takes it (tehas-app/tehas-industry#2803).
- Adopter action for a host that names its adapter listener by an absolute path: move the certificate into the settings repository and name `adapter_cert` and `adapter_cert_next` by paths inside the checkout, or the workshop does not start: it loads the settings from its own clone, where the host's path names nothing (tehas-app/tehas-industry#2793).
- Known limit: `industry factory upgrade --no-drain` is refused for every factory, on the gateway or not, since the upgrade has a step that root runs in the drained install. Run it without the flag: it drains the factory and undrains it on its own.
- Known limit: a create that stopped in `tehas setup` on the gateway's path cannot be run again: the next one is refused, since the instance it recorded on the machine is gone. Delete the half made machine and create it again (tehas-app/tehas-industry#2831).
- Known limit: `industry factory create` reads and downloads the factory's release without credentials, spending the anonymous budget for the host's outgoing address while the host holds its App's far larger one; a host starved by neighbours sharing that address cannot create or upgrade a factory until the hour rolls, and the reading that spends the App's budget follows (tehas-app/tehas-industry#2798).

## v2.1.0-rc.1 (2026-12-14)

The first release candidate of the 2.1 line, the code reduction and cleanup one: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-rc.1`), since `latest` never points at a pre-release. An rc carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.6 kit, and it carries everything on the v2.1 line since v2.1.0-beta.6.

- The workspace lints name the verifier's build flag as expected, so the lint gates pass with the control module's proof harnesses on the line (tehas-app/tehas-industry#2765).
- A host that runs Obeya on 2.0 upgrades to this candidate by the deploy guide's manual path: take 2.0's Obeya names out of the settings by hand, upgrade, then write them back in 2.1's names. The automatic carry of those names is in the code but does not yet run when a 2.0 program drives the upgrade; it follows in a later candidate (tehas-app/tehas-industry#2335).
- The repository stops linking three of its own skills for one agent tool (tehas-app/tehas-industry#2770).
- The three scheduler laws are proved over plain values: each decision moved into a function over booleans, one small count and a choice, and the verifier reasons about every shape of those arguments (tehas-app/tehas-industry#2773).
- Two trims shed code nothing read: the GitHub testing fake lost a pair of hands no one turned, and a wire status row the question no one asked (tehas-app/tehas-industry#2774, tehas-app/tehas-industry#2775).

## v2.1.0-beta.6 (2026-12-14)

The sixth 2.1 beta, the feature complete one: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.6`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.6 kit, and it carries everything on the v2.1 line since v2.1.0-beta.5.

- The vendored tehas kit moves to the factory's signed tehas v2.1.0-beta.6 release (tehas-app/tehas-industry#2764), whose feature words still list `adapter-upstream`: a create or an upgrade of a factory on 2.1 writes the upstream pair and no App key, and a factory below the kit's tag stays on the App key path, each proven on the kit's own words. The deploy guide and the contract name the factory release a host needs on the path before the client file rules.

## v2.1.0-beta.5 (2026-12-14)

The fifth 2.1 beta: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.5`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.5 kit, and it carries everything on the v2.1 line since v2.1.0-beta.4.

- The vendored tehas kit moves to the factory's signed tehas v2.1.0-beta.5 release (tehas-app/tehas-industry#2633), whose feature words open the adapter upstream's path: a create or an upgrade of a factory on 2.1 writes the upstream pair and no App key, and a factory below the kit's tag stays on the App key path, each proven on the kit's own words. The deploy guide names the factory release a host needs on the path before the client file rules.

## v2.1.0-beta.4 (2026-12-14)

The fourth 2.1 beta: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.4`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.4 kit, and it carries everything on the v2.1 line since v2.1.0-beta.3.

## v2.1.0-beta.3 (2026-12-13)

The third 2.1 beta: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.3`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.4 kit, and it carries everything on the v2.1 line since v2.1.0-beta.2.

- The ticket wizard is removed (tehas-app/tehas-industry#2745), an abandoned feature dropped in 2.1 under a one off exception to the add only rule of the 2.x surface: Obeya files tickets with its own chat and holds its own per person limits in `[annex.obeya.limits]`. Gone are the `wizard` crate and its program `industry-wizard`, the `industry wizard create` command with its `--repo` and `--secrets` flags, the `x-industry-wizard` header, the routes `GET /wizard/serves` and `/wizard/who` and `POST /wizard/change`, `/wizard/file`, `/wizard/take`, `/wizard/token` and `/wizard/withdraw`, the secret `INDUSTRY_WIZARD_KEY`, the settings `[wizard]`, `[wizard.limits]` and `[workshop] wizard`, the bridge's "New ticket" menu item and the shell's (whose number 700 the `view-list` 2.0 record keeps held, undrawn, deprecated for removal in v3.0), and the ticket page's frame form and its Withdraw and "Change it"; no limit takes the place of `[wizard.limits]`. Each removed name has its line in `api/surface-2.1-departures.txt` and its entry in `docs/contract.md`, "The ticket wizard is removed". Two leftovers stay, each deprecated for removal in v3.0: `industry wizard create` answers that the wizard was removed in 2.1 and exits 1, and a 2.0 `[wizard]`, `[wizard.limits]` or `[workshop] wizard` loads ignored with a note, so a host upgraded from 2.0 starts with its settings as they were. Adopter actions, for a host that ran the wizard: take those settings out once no host that shares the settings repository runs 2.0, unset `INDUSTRY_WIZARD_KEY`, and stop and delete the `wizard` container; the upgrade takes `/usr/local/bin/industry-wizard` away itself (`deploy/README.md`, "The ticket wizard from 2.0").

- The five page models have property tests (tehas-app/tehas-industry#2438). fast-check 4.11.0 and pure-rand 8.4.2 are vendored byte equal under `crates/workshop/tests/vendor/`, with a `VERSIONS` file naming the npm tarballs by their integrity lines and a test pinning every file's sha256 and refusing any file beside the pinned ones. A helper prints the seed at the start of every run, runs one hundred cases of each property on a pull request, and runs each property's larger number when the release gate sets `INDUSTRY_PROPERTY_RUNS=release`; `INDUSTRY_PROPERTY_SEED` replays a printed seed. The files run on every pull request through the islands' Node test, and `crates/workshop/tests/it/islands.rs` holds the one list of them, which the gate's own step reads and runs at the larger numbers, so every property's larger number runs before a release: the packer refuses a release candidate and a final while the gate holds no such step. The R13 departure of `docs/architecture.md` is struck.

- A plain origin is now a string the browser keeps as it is (`isOrigin`, the ticket page and the wizard): the property tests found that the old shape test took a default port (`http://a.test:80`), a shorthand host (`http://0`) and an empty port as plain origins, although the browser writes each as something else, so a framed page could have taken its session from an address the person did not mean. A string passes only when it is an http or https origin and the URL parser's origin equals it, byte for byte; a URL of another scheme is refused even where the parser gives it an origin, as ftp does, and the wizard's sign-in refuses what it used to take (#2438).

- A plugin phase with no name is one of the states this page does not know: `stateOf` drew a run pill with no word on it for `{ Phase: "" }`, and it now says `Phase`, by the key name (#2438).

- An epic part whose Phase is the empty string reads the same way: its pill was a run pill carrying the number and no phase word, and now shows `Phase` with the number and the quiet kind (#2438).

- A state whose only key is the empty string reads as `unknown`, the answer for a state this page has no name for (#2438).

- A held issue's hint comes from the reasons table or not at all (tehas-app/tehas-industry#2438): an `Unnamed` reason named after a member every plain object carries, `__proto__` among them, gave the pill the prototype object as its hint; hints are words from the table or nothing.

- The queue's lists read only what the view holds as its own (tehas-app/tehas-industry#2438): an order naming `__proto__` drew a row for an issue the view never held, and an own key that is not a number crashed the run list; the lists, the pins and what runs now skip anything the view does not hold itself.

- The drop check reads the loose view by its own keys too: a dragged number spelled like a member every plain object carries, `__proto__` among them, opened a drop through the prototype although the lists drew no such row (#2438).

- A draft kind spelled like a member of `Object.prototype` reads as itself (tehas-app/tehas-industry#2438): the wizard's kind words and first question were read out of plain objects, so a kind named `__proto__` handed the dock the prototype object as a block's text; the two tables hold no members of their own and an unknown kind keeps its own words.

## v2.1.0-beta.2 (2026-12-13)

The second 2.1 beta: upgrade a test host only, and name its tag (`sudo industry upgrade --version v2.1.0-beta.2`), since `latest` never points at a pre-release. A beta carries no upgrade path and no compatibility with 2.0 hosts or earlier pre-releases, so it does not go on a running host. It is built on the factory's signed tehas v2.1.0-beta.4 kit, and it carries everything on the v2.1 line since v2.1.0-beta.1.

Adopter actions, in short: upgrade a test host by name (`sudo industry upgrade --version v2.1.0-beta.2`). Before taking this industry, name the gateway's adapter listener in `industry.toml` (`adapter_listen`, `adapter_name`, `adapter_cert`, `adapter_cert_key`), else every `factory create` and `factory upgrade` stops with 78 while a name is unset or a file does not read; name each factory's client certificate and key in its `factory.toml` too, and take any line or comment that holds `TEHAS_ADAPTER_UPSTREAM` or `TEHAS_BOT_LOGIN` out of a factory's `instance.env`. Beyond naming the tag and those nothing needs doing for this section: each entry below says its own.

- `industry factory upgrade --tag` on a host no longer stops at its check of the settings checkout (#2710): the check asked runuser of the machine for every caller, and util-linux's runuser refuses every caller that is not root, its own user among them, so the elevated run of the command, which is the industry user, stopped there. As the industry user the check runs git itself, root still checks through runuser and is decided before any question to the host, and any other user is refused by name, told who it runs as, who the user is, its uid where the host answers it, and to run the command with sudo or as that user.

- An x86_64 host with no tehas now gets the tehas front v2.1.0-beta.2 as `/usr/local/bin/tehas` (was v2.0.0), put in place by `init` and every upgrade, so a fresh host has a `tehas` to type; a host on another architecture still gets none, and init says tehas has no front for it (#2594).

- A press on a busy machine waits for the workshop store instead of failing with database is locked, and pages keep answering while it waits (#2699).

- The racing store test no longer hangs when a racer's claim fails (#2698). The racers of the aged key test met at a barrier that a failed racer could not leave, and the whole test waited there for ever: the meeting now breaks when any racer fails or panics, when the main thread's fresh claim of a step goes wrong or no longer answers Claimed, or when the main thread unwinds, and every waiter leaves it. A broken meeting ends the race: the main thread makes no fresh claim once it has seen the break and turns loose no further step, the racers claim nothing beyond the steps already turned loose, and the race ends with the first failure in time named. A law makes one racer fail on purpose and shows the race ends at once, with a few claims after the break; another makes two fail and shows the earlier one is the one named.

- The read back of the factory's labels after `prepare` agrees with the port on the case of a label name (#2696). A repository that already held `Epic` where tehas's table says `epic` passed `prepare`, which keeps the case the project's label has and puts right only its colour and its text where they differ, because the site finds a label by its name whatever the case, and then stopped the create, or the upgrade with the factory left drained, naming `epic`: the read back had compared the table's names exactly, so a rerun changed nothing. The read back now compares a name ignoring ASCII case, as the site and the port's own checks compare one, so a create and an upgrade on such a repository stand. The cycles' reads know such a label for tehas's own: the adapter's reads of a ticket, of a timeline event and of a change hold a label that equals a row of the table ignoring ASCII case as that row's mark, as the port's fake holds them, and a name no row names stays a project's mark by its own name. A row whose name differs in more than case still stops the pass, named, as it did. The cycles' marks put on and taken off such a label work: the ticket's mark writes compare a label name ignoring ASCII case as the adapter's reads and the code host's own mark writes do, an unmark deletes the label by the name the repository holds, and a mark the read names held is done with nothing sent.

- The create and the upgrade no longer ask the machine what `~/tehas/current` points at (#2664, #2667): that link lives under the factory's own home, which its login user can write, so nothing a login user can write decides what root runs. The create always installs the release: it pushes the tarball, its `.sha256`, its `.minisig` and the installer taken out of the checked tarball into a fresh directory that `mktemp` makes under `/root` from the template `/root/tehas-release.XXXXXXXXXX`, refuses an answer that names anything else, has root check that the directory and its parents are root's alone, runs the release's installer there as root from that folder, and removes the directory when the install ends, succeeded or failed. The upgrade installs nothing of its own: the root step of the release runs only after this run's own `tehas update` of the tag exited 0, never a literal and never an earlier run's word, so a resumed upgrade runs that update again before any root step and stops, drained and named by the failed update, when it fails again; an install asked to run the step otherwise refuses by name. On the release route the upgrade also fetches and checks the release of the tag the machine will follow before its bump and its drain, into a folder of this run's own, and the install after `tehas update` works from those bytes and downloads no release of its own; a release whose sum, signature or installer is refused stops the upgrade with `factory.toml` byte for byte as it was and the factory undrained. On that route both App logins, the factory's own and industry's, are asked once before the bump and carried to both pushes, so the push before `tehas update` and the install after it ask GitHub nothing, and a login GitHub will not answer for the factory's own App stops the upgrade before the bump too; an upgrade from a checkout asks its logins in the install, as before.

- The factory's labels are industry's to make on the adapter upstream's path: `factory create` makes them on the factory's own repository through industry's own App, from a release after its installer and before `tehas setup` runs and from a checkout before the install, and the upgrade does the same once after the install that follows `tehas update` and before the undrain, so a factory whose settings name an upstream never runs a cycle against a repository that lacks a label of tehas's table. The pass is tehas's own `prepare`, asked of the factory's repository as the App of `[github] app_id`, with no new setting and no token from the environment: it makes or puts back only what differs, so a second run sends nothing. Once it answers, industry reads the repository's labels over the same port and stops with a named cause when a row of the table is absent: the create before `tehas setup` ever runs, and the upgrade with the factory left drained, naming `industry factory undrain <factory>` as its other failures after the drain do. The direct path asks nothing of the labels: there the factory makes them with the App key it is given, industry's own when it has no App of its own, as tehas always did. (#2685)

- `factory create` and the install after `tehas update` restart the factory user's systemd manager on the adapter upstream's path, after the release's installer on a create and after the root step on the drained install. The installer of a create, and the root step of the drained install, put the factory's user in the instance group `tehas-<id>`, which alone may open the adapter host's sockets of the instance, but the factory's long running parts (the dispatcher, the cycles, the MCP server and the plugin gate) are user units of the user's own systemd manager, which keeps the groups it had when it started: a manager that started before that step left every one of them outside the group, unable to reach the adapter host, and the first cycle failed. On the path only, a create now asks the machine whether `user@<uid>.service` is active (`systemctl is-active`) and restarts it when it is, linger on or off alike; a manager that does not run is left alone, as a unit takes its groups when it starts. The drained install after `tehas update` reads the manager's main pid (`systemctl show -p MainPID --value`), reads the groups of that process from its `/proc/<pid>/status`, and restarts the manager only when it runs and its `Groups:` line lacks the gid of the factory's own instance group, the one the machine records at the factory's instance path: its id is the name under `/etc/tehas/instances` of the file whose line is that path, the records read as root one file each, and a machine where none names the path, or two do, stops the command naming them. The gid comes with `getent group tehas-<id>`: a machine with no such group stops the command naming the group, and a `getent` that answers nothing stops with the machine's words. The group of another instance never asks for a restart; a manager that holds its own group, and one that does not run, are left alone. Each command is the machine runner's, every argument its own word, nothing built from a shell string, and the uid is the one the install already reads for the user. A factory with no upstream named gets no such step on either path. A restart that fails stops the command with the machine's words, naming the unit; the upgrade leaves the factory drained as its other failures after the drain do, naming `industry factory undrain <factory>` (#2682).

- `factory create` and the install after `tehas update` take tehas from the release tarball alone (#2679). A release is now asked for three files: the tarball, its `.sha256` and its `.minisig`. The loose `install` and `install.minisig` are asked for no more, and no `minisign` of a loose installer runs: industry checks the tarball itself, in process, over the bytes as they were downloaded, holding that its sum is the one its `.sha256` names and that the vendored tehas key signs them as that tarball of that tag, the trusted comment naming the file. The installer root runs is the member `host/release/install` of that checked tarball: industry takes it out, writes it as `install` beside the downloaded files (0644) and pushes it with them, so the bytes root runs are bytes of the checked archive, never bytes of a second file a release could pack differently. A release lacking one of the three files, a tarball whose sum does not match, one signed by another key, one whose trusted comment names another tag or another file, and one whose checked tarball holds no installer member each stop `factory create` before any machine is touched and before anything is pushed, naming what was refused. The upgrade asks the same of the release before its bump and its drain, so a refusal leaves the factory running, undrained and with `factory.toml` as it was; the install after `tehas update` works from the bytes that check made and downloads no release of its own. The vendored key stays the only key that holds in every shipped build: a build made with the test feature also trusts a seeded fixture key beside it, and such a build never ships. The check is given the key from the binary itself, and never a key file and never a key from the download.

- A law of the settings tests no longer leaves a folder it could not remove in the temporary folder on every run (#2684). The law gave its fixture folder a mode without the owner's list permission and never restored it, and `testing::TestDir` removes its folder with `remove_dir_all`, which cannot list such a folder. The fixture now carries a guard that sets the folder back to a removable mode when it drops, so the mode comes back even when a check inside the law fails, and a law says the fixture leaves nothing behind.

- The read of a client file by a process that is not root walks the path as root's read does (#2668). Before, that read opened the whole path at once with `O_NOFOLLOW`, which refuses a link only in the last part: a link in a parent folder was followed, and the file behind it was read. Now the read opens one part at a time from `/`, each folder `O_PATH | O_DIRECTORY | O_NOFOLLOW`, which asks nothing of the folder so a folder the user may pass but not list is still walked, and each part inside the folder already held, so a link anywhere on the way is refused by name, naming the part that is a link, and nothing behind it is read. A fifo, a device, a socket or a folder put in the file's place is refused as not a regular file before it opens, and a missing part is refused with the walk's own words, the same as root's walk. What is root's stays root's: the rule that the file and every folder on the way be owned by root and not group or other writable, and the rule that the two files sit under this factory's own folder `/etc/industry/upstream/<factory>/`. A process that is not root has no owner rule, and none is added: it reads files under folders of its own. The checks after the open stay as they were, the key's rule against any group or other permission among them, and the one open that followed parent links is retired. The read also refuses, by name and before any opens, a path with a `.` part, a `..` part or a doubled slash, which such a read took before, and a trailing slash, which never read: the load holds the two settings only to be absolute paths, so these paths load, and the refusal names the path as written and what is wrong with the part (an empty part, a `.` part, a `..` part, a part that is not UTF-8 text), never calling an absolute path non absolute; the fix is to write the plain absolute path (#2668).

- A hand written `TEHAS_BOT_LOGIN` is refused by name, as the four adapter upstream names are (#2668). The login the gateway's minted tokens act as is the fifth line of the adapter upstream's block, and industry writes it beside the four once the kit opens the word that loads it, so it is industry's to write, never a factory's own: take it out. A factory's own `instance.env` whose text holds the name, once quotes, backslash newlines and carriage returns are taken out, is refused with 78, naming only the name it matched, never its value or the text after it: an assignment, an `export` with or without quotes, and a comment holding the name alike, read the same plain way the four are read. The load refuses the factory for it and so does the push, as with the four, so `factory create`, `factory upgrade` and the config check all stop before anything is pushed or any machine is touched; the upgrade asks this of the factory's own text before the bump and the drain, beside the checks its other reads ask there. The refusal reads the factory's own text alone: the fifth line industry writes itself, under the comment that names the login, is written unchanged. A 2.0 tree that holds the line now fails to load with 78, naming it, until the line is taken out by hand: the refusal asks the load, and a tree older than the login word is refused by it like any other. No command, flag, setting or route changes (#2668).

- On the adapter upstream's path the push gives a factory its client certificate and key, building (#2634). A factory's `factory.toml` names the two files on industry's host, `adapter_client_cert` and `adapter_client_key`, absolute paths; the operator makes them, and industry makes none and holds no CA. The vendored v2.1.0-beta.4 kit lists `adapter-upstream`, so this release pushes the client files and writes the four lines for a factory that runs a release that takes them, the upstream being the listener the host's `[gateway]` names: a factory names no upstream of its own. A create or an upgrade of a factory whose release takes the upstream reads both files, before anything is touched, and stops with 78, naming the setting and the path and never a byte of either file, when a setting is not set, a file is not a regular file (a link is not one, and the open itself refuses one) or does not read, the key file gives its group or others any permission (read, write or run), the certificate does not read as PEM or the sha256 of its key is none of the factory's `adapter_spki`, or the key file holds no key section labelled as one of the three names the adapter host reads of a key: PKCS#8, SEC1 and PKCS#1, the labels `PRIVATE KEY`, `EC PRIVATE KEY` and `RSA PRIVATE KEY` (an OpenSSH label, a DSA label and an encrypted one among them are not taken; the refusal names the three, and quotes no label the file itself carries); a key file holding a line that opens a section and does not read, its trailer of dashes other than exactly five, is refused too, saying that the opening line does not read, because the host's own reader stops on such a line before the section after it; and a key section holding a line that begins `-----END ` and does not close it is refused too, saying that the section in it holds an END line that does not close it, because the host's reader takes such a line for body and refuses the file; only the labels are read, and the key is never decoded. Each read stops one byte past the bound the adapter host reads that file at, 16384 bytes for the key and 65536 for the certificate (its `KEY_MAX` and `CERT_MAX`): a longer file is refused naming the setting, the path and the bound, and a file of exactly the bound is taken. When the command runs as root, each file opens only through root's folders: the open walks the path one part at a time from `/`, follows no link, opens each folder `O_DIRECTORY | O_NOFOLLOW` and the file `O_NOFOLLOW | O_NONBLOCK | O_NOCTTY`, each part relative to the folder already open, and requires the file and every folder on the way, `/` included, to be owned by root and not group or other writable, refusing a `..` part; and the two files are taken only from under this factory's own folder `/etc/industry/upstream/<factory>/`, the one the guide's example uses: the setting's path is held to that folder by its parts first, before anything opens and before anything of the filesystem is touched, the name itself checked against the name grammar (not empty, no slash, not `.` nor `..`) before it joins the folder; the path is read from the setting's own text, split on `/` and normalised nowhere: the value must begin `/`, every part after it must be plain (not empty, not `.` nor `..`) and UTF-8 text, and the parts must begin `etc`, `industry`, `upstream` and the factory's name, followed by at least the file's name; a path outside the folder, one holding a `.` or a `..` part, one holding a doubled slash and one ending in a slash or in `/.` are each refused there naming the setting, the value as written and the expected folder, with the same words whether that path is missing, a folder or a link; a link found on the way is refused by the walk, which names the part that is a link, and a fifo, a device, a socket or a folder put in the file's place is refused as not a regular file before it opens, seen through the folder held above it with no link followed, its type read from the opened file as well; each refusal names the setting, the path part refused and why, or the path and the expected folder, never a byte of the file, and a process whose effective uid cannot be read takes this stricter rule too. A process that is not root keeps the checks after the open exactly as they were, and its read walks the path from `/` as root's does, so a link anywhere on the way is refused by name (the #2668 entry below). An upgrade reads and checks them again in its install, after `tehas update`, and pushes that read's bytes; a file that fails its check then stops the upgrade with its error. An upgrade that is to write the fifth line asks the login of the line once, with its other checks before the bump, and its install after `tehas update` writes that answer and asks for it no more: a login it cannot read stops the upgrade before the bump, the drain, every push and `tehas update`, with `factory.toml` as it was. A factory with an App of its own on the release route is asked its App's login and industry's once, with the line's ask, before the bump, and both pushes take the answers from it and ask GitHub their logins no more; an upgrade from a checkout asks both logins in its install, as it always did. The bytes checked are pushed, as root's, to `/etc/tehas/upstream/<user>/client.pem` (0644) and `client.key` (0600), in a directory of root's alone (0700), never through the factory's home, and `instance.env` gets four lines in place of the pair: `TEHAS_ADAPTER_UPSTREAM`, `TEHAS_ADAPTER_UPSTREAM_SPKI`, `TEHAS_ADAPTER_UPSTREAM_CERT` and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`, the last two naming those paths, all four double quoted under one comment, or none. A factory whose kit also lists the word `adapter-upstream-login` gets a fifth line beside them, `TEHAS_BOT_LOGIN="<login>"`, the login the gateway's minted tokens act as and the factory's pushes therefore carry, quoted as the four are, under a comment that names it. The vendored v2.1.0-beta.4 kit lists that word and loads a file that holds the line, so this release writes the fifth line beside the four and asks the login. Where the word stands closed, on an older kit's words, the block stays the four lines, byte for byte, and no login is asked. The login is always industry's own App's login, the factory's millwright line naming that same login when the factory has an app of its own, asked of GitHub before anything is touched, as the other reads of the command are; one that is not `<slug>[bot]`, the shape a mint answers, stops the push naming it, and with no four lines there is no fifth whatever the login holds. A backend user whose paths the factory's path rule refuses stops the command with 78 before anything is pushed. The same four values go to `bootstrap.sh root` after the user from a checkout, and to the release's installer before the user, as `--upstream`, `--upstream-spki`, `--upstream-cert` and `--upstream-cert-key`, each value one argument; `bootstrap.sh user` and `check` get none, and with the word closed every argument list is as it was. Off the path the checkout's direct root step runs only when the machine's own `bootstrap.sh` names the upstream options in root's usage, read at most 1 MiB with its last part refused as a link, and then runs `bootstrap.sh root <user> --upstream direct`, which that bootstrap reads as no upstream on the unit; otherwise the plain step `bootstrap.sh root <user>` runs, and a `bootstrap.sh` that names none of the options refuses any of them with 64. A link, a longer file, a missing file and any failed read give the plain call, and a question that cannot run runs the direct step first: on a part E tree it renders the unit with no upstream and the plain step runs after it and changes nothing, and on a tree before part E its bootstrap.sh exits 64, the command stops there, the kept client files are put back, and the plain step does not run. An upgrade from a release pushes the files after `tehas update`, never before it, and its push before the update carries the four lines the factory's `instance.env` holds then, unchanged, so the units it runs keep agreeing with them. With the word listed, after the client files and before the new lines, every upgrade from a release runs a root step, an upgrade after `tehas update`, resumed or not, when this very run saw its own `tehas update` of the tag exit 0: industry downloads the release of the tag the machine will follow, as `factory create` does, and checks its tarball's sha256 and signature against the vendored tehas key before the bump and the drain, the install after `tehas update` working from those bytes and downloading no release of its own, root makes a fresh directory of its own with `mktemp` under `/root` and checks it and its parents are root's alone, takes the tarball into it as root's, unpacks it with `tar --no-same-owner` after refusing any entry outside `tehas-<tag>/` or with `..`, runs that release's `bootstrap.sh plugins <user>`, and removes the directory whether the step succeeds or not. The plugins call gets the four options on the path, `--upstream direct` off the path at a release that takes the upstream, and no option off the path at a release before the vendored kit's tag, whose plugins slice refuses them with 64, whether the factory leaves the path or was never on it. Whether root runs is never read from the machine's `instance.env`, which its login user can write, and what root runs never comes from `~/tehas/current`, a link under the factory's own home: the update its tehas runs tells only when root runs the step, never what it runs; the four lines are read only for the push before the update, and a create always runs the installer, which renders the unit itself, so a create runs no root step. With the word closed there is no root step. A `mktemp` answer that is not a directory of its template stops the step, and root removes any directory of the template's shape the answer names. A failed root step puts the previous client files back and leaves the previous four lines, and a factory leaving the path has its client files removed only after the step. A step that fails after the root step succeeded, a failure to remove the work directory after a plugins call that succeeded among them, says that the root's unit keeps what the new release rendered until the command is run again, which puts it right. With the word listed, `factory upgrade --no-drain` is refused with 64 before anything is asked or touched, naming the upgrade without `--no-drain`: only the install after a drain runs the root step, and `--no-drain` runs `tehas update` alone. From a release the files are pushed before the release's installer runs, which refuses a credential file that is not there; from a checkout, before `bootstrap.sh root`. Root keeps a copy of the directory before the push and puts it back when the installer or the apply fails, or removes the files pushed when there were none. The install makes `/etc/tehas` and `/etc/tehas/upstream` root's and 0755 when they are missing, and stops when one is there and is not a directory of root's that only root can write, changing the owner and mode of nothing it did not make. With the word listed, a create or an upgrade whose release does not take the upstream removes both files as root if they are there, for a factory never on the path too, and so checks or makes `/etc/tehas` and `/etc/tehas/upstream` as above and makes `/etc/tehas/upstream/<user>` root's with mode 0700. On the checkout route that removal runs after its root step, so no unit loads a file that is gone while it still names it, and a root step that fails before the removal puts the kept files back. The config check's render writes the same four lines, and the same fifth line under the login's comment when the words open it, writing a stand-in for the login provision asks GitHub for, which the render cannot ask; it takes `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`, a path industry writes, for no secret. The two settings stay off the 2.1 surface as building. A client certificate is rotated by hand: add the new pin, point the settings at the new files, push the factory again, then drop the old pin; a push on rotation by itself is left for 2.1.1 (#2657).

- An annex's view site serves each plugin's files under a version as well, `/_v/<version>/plugin/<name>/<path>`, the scheme the factory's plugin gate takes in tehas-app/tehas-factory#4617, so an annex's view is served one way on both hosts. The version is the first 16 hex digits of the plugin's package digest in the set beside the copy, and changes whenever the plugin's bytes do. A file that is not a page, under the set's version, goes out `Cache-Control: public, max-age=31536000, immutable`; a page and a file served on a plain path go out `no-store`, a refusal keeps `no-cache`, and no answer carries an `ETag`. A version that is not the one installed is a 404 with the site's one refusal body, never the bytes of the copy installed now: a room left open across an apply that changed a plugin fails where it shows, and a reload gets the new version whole. A navigation (`Sec-Fetch-Mode: navigate`) to a plain path is a `303` to the same path and query under the version; a plain path that is not a navigation is still served, uncached. `.wasm` is served as `application/wasm`, checked against the index as every file is, and a plugin whose vouched manifest declares view modules (`view_wasm`) may compile WebAssembly (`'wasm-unsafe-eval'`); no other may. The shell frames each view at its versioned entry, `<annex>-view.<suffix>/_v/<version>/plugin/<name>/<entry>`, and a page's `frame-src` names `/_v/<version>/plugin/<name>/` in place of `/plugin/<name>/`, read from the set at each render. For annex authors: name a view's own files by relative URL (`./app.js`, `../main.js`), never from the root, so they resolve under the version; there is no build step, no hashed name and no manifest of names. The site and the framing stay building (#2582).

- `industry status` names each factory's adapter row, in its text and under `--json` and the gate's `status --json`: the loop asks `tehas plugin --json` beside the api question, on the api question's own cadence (every five minutes for a managed factory on its tag, every turn for one that is not), and keeps what the factory reports of its adapter in `adapter` of the factory's row (`api/status.schema.json`, `api/status.sample.json`, `api/status.records.json`): `row` with the tag, pin, digests and state the factory named, `none` when it named none, `unreadable` with the reason when the command did not answer or the answer did not read (one line of at most 200 characters, each control character shown as its escape), and `not_asked` for a snapshot written before this field. The read is only ever a read: industry pushes no plugin line and turns nothing on with it, and today every released factory refuses the command under the plugins hold, which its row says as `unreadable`, the true answer until the tehas release that ships the row. `adapter` is written always and a reader of the view may ignore it; the reading items of `factory-api` (`AdapterRow`, `AdapterState`, `plugin_args`, `Factory::plugin_read`) are building with the plugins, in the generator's `NOT_PUBLIC`. No command, flag, setting or route changes (#2506).

- The gateway's adapter listener names its own refusals: each `400` it answers itself, a request not of the protocol's form, carries `Tehas-Upstream-Error: protocol`. These are the refusals of its gate, a request body it does not take (over the cap, an encoding other than gzip or identity, gzip that does not inflate, a transfer coding other than chunked, a body that did not come whole), a request it cannot build again toward the supplier's host, and a request line too long or too slow. A `400` the HTTP parser sends by itself for a broken head carries no word, a supplier's `400` comes back without it and a `Tehas-Upstream-Error` a supplier sets is never passed back. `Tehas-Permissions` is read by its grammar on every route that carries it: one or more `name:level` pairs by single spaces, each name of `a` to `z` and `_` and at most once, each level `read` or `write`, at most 16 names; any other value is that `400`, before anything is minted or sent upstream. The listener stays building and off unless set (#1773).

- The gateway's adapter listener mints for the `adapter` class: a request to GitHub's API goes with an installation token the gateway mints as industry's App (`[github]` with `INDUSTRY_GITHUB_APP_KEY` in industry's secrets), narrowed to the factory's one repository and to exactly the permissions `Tehas-Permissions` names, which are GitHub's repository permissions alone. An organisation's or an account's permission name, a name the installation does not grant, or a level above its own, is refused with 403 and `Tehas-Upstream-Error: permissions` before anything is minted. Only a path that is the factory's repository or under it, read percent decoded once and compared in any case, is forwarded, and two routes off a repository. `POST /graphql`, GitHub's GraphQL endpoint, written exactly so with no query string, is forwarded with the minted token, narrowed to the one repository and the named permissions: GitHub refuses a write outside the one repository or beyond the named permissions, and a read of any private repository other than the factory's own, while a write inside them goes through. A GraphQL document can still read public repositories, public organisation, user and account data, and GraphQL's own search across them, as industry's App, on its rate limit, which the REST fence refuses; nothing parses the document. `GET` of GitHub's issue search is forwarded only when its query string holds no raw `;`, its keys are `q` once and `page`, `per_page`, `sort` and `order` alone, each of those four with a value of ASCII letters and digits, and its `q`, with `+` as a space and percent decoded once, is UTF-8 with no `%` left and is these words, each after one space: `repo:<owner>/<repo>` first, `repo:` in lower case and the owner and name of the factory's own repository compared in any case; then only `is:` or `in:` qualifiers whose values are lower case ASCII letters and commas, and words in quotes. A quoted word holds one or more of the characters the factory's blueprint search sends inside quotes: visible ASCII and non ASCII letters and digits, less a quote, a backslash, a colon, `;`, `=` and `&`, so no white space, no control character and no non ASCII character but a letter or a digit. Every other path, a repository by its id, an organisation's, GitHub's own, any other method on `/graphql` or the issue search, an escaped spelling of either or a word after it, a query string on `/graphql` and any other search among them, and every other query, a raw `;`, another or a second `repo`, `org`, `user` or `owner` qualifier in any case, quoted, negated, in a group or after other white space, a boolean word, a second `q` before or after the first, a word in quotes outside that class or one that does not read among them, is refused with 403 and `repository`, with nothing minted or forwarded, and a body that says the request is not a path of the factory's own repository, a search of it alone or the GraphQL endpoint written exactly so. GitHub's refusal or failure of a mint, an answer that does not say the token is narrowed to the one repository and those permissions, or one in a content coding other than identity, is 502 with `mint`, with nothing sent upstream and GitHub's request id kept in the record; the deadline cuts a mint as it cuts a forward. A token is kept in memory per factory and exact permission set until ten minutes before it expires, and never written to an answer or a record. With no App, or to a host that is not GitHub's API, `adapter` is answered 503 `not-served`, and a factory with an App of its own is answered 503 `own-app`. A key in the secrets that is not an App's stops the gateway with 78. The listener stays building and off unless set (#1773).

- The gateway's adapter listener serves `POST /v1/mint/cycle`: it answers the cycle's push credential as a JSON object of exactly four keys, in this order: `token`, the installation token as GitHub gave it; `expires_at`, its expiry as GitHub wrote it; `permissions`, the token's permissions exactly as GitHub answered them, the cycle's asked permissions with GitHub's `metadata` at `read` among them; and `repositories`, an array of exactly one object of exactly three keys, `id`, `name` and `full_name`, the factory's repository as GitHub named it (`full_name` being `<owner>/<name>`). Nothing else of GitHub's answer passes on, neither `repository_selection` nor `installation`. It answers with `Cache-Control: no-store` and GitHub's request id as `X-GitHub-Request-Id`, minted for the factory's one repository and no wider than `Tehas-Permissions` and the cycle's bound (`contents` and `pull_requests` write, `issues` read; more is 403 `permissions`). It is minted for each request and never kept, and its record carries GitHub's request id beside `Tehas-Request-Id` (#1773). A GitHub answer whose token and expiry cannot be read, or that does not give exactly that one repository with its `id`, `name` and `full_name` of the factory's repository, is 502 `mint`, and nothing is answered in its place; the `adapter` class keeps its narrowing alone and answers the token (#2657).

- The gateway's adapter listener serves `POST /v1/signin/exchange`: a body of the spec's form, `application/json` of exactly `code` and `redirect_uri` (an `https` URL, its scheme in lower case, with no port or a port from 1 to 65535 and no fragment), is exchanged for the person's user token with the App's sign-in client, `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` in industry's secrets beside the App's key, at GitHub's web root alone, the code and the redirect URI as given, by `Tehas-Deadline`. It answers `{"token": ..., "expires_at": ...}` with `Cache-Control: no-store`. A code GitHub refuses in an answer of success by its word for a code wrong, past its time or used, `bad_verification_code`, is 502 `code`. A deadline that cuts the exchange is 504 `deadline`, or 503 `deadline` when no time is left to make it, and the upstream's own bound 504 `timeout`. Every other failure is 502 `signin`: a status not of success, read before any error word; GitHub's refusal of the gateway's own client (`incorrect_client_credentials`), of the redirect URI (`redirect_uri_mismatch`) or any other error word; an answer that does not read; and a token that never expires. Any other body is 400 `protocol`, and with no sign-in client a body of the form is 503 `not-served`. The record of each exchange, good, refused or failed, carries GitHub's request id, of 1 to 128 visible bytes as on the other routes, beside `Tehas-Request-Id`; the record of an exchange cut before GitHub answered has no request id. With `[gateway] adapter_listen` and `[github]` both set, one of `INDUSTRY_GITHUB_CLIENT_ID` and `INDUSTRY_GITHUB_CLIENT_SECRET` without the other stops the gateway with 78; without either setting the gateway does not read them, and one alone stops nothing. With both settings, `industry init` marks the gateway stale, so it starts again, when the App's key or either of the two changes. The client secret, the code and the token are never recorded (#1773).

- The gateway's adapter listener gets a name and a next certificate, building: `[gateway]` `adapter_name`, the host name factories reach it by, and `adapter_cert_next`, the certificate of the next rotation, read at load, as `adapter_cert` is, for its name, its key type and its pin, with no key of either file ever decoded. A name that is not a lower case host name or is an IP address in any spelling, a name without `adapter_listen` or a listener port of `0` with a name, a next certificate without a name or of the current key, and a certificate that does not hold the name exactly, or holds a wildcard over it, stop the command with 78 at load. So do a certificate whose key is not one the load takes (RSA of 2048, 3072 or 4096 bits with an odd public exponent of 65537 to 2^33 - 1, ECDSA P-256 or P-384 with an uncompressed point, or Ed25519; the load checks the key type, curve, RSA modulus size and exponent the certificate shows, and cannot see how an RSA key was made, so one the listener still refuses, such as one of more than two primes, is taken: for `adapter_cert` it is found when the gateway starts, and for `adapter_cert_next`, whose key the gateway does not load, only when the gateway is moved onto it as `adapter_cert`, after factories already hold its pin), a certificate section of either file that does not read, and a section of either file with no END line or begun inside another. `industry settings check` then says the two lines a factory is given, `TEHAS_ADAPTER_UPSTREAM=https://<name>[:<port>]` and `TEHAS_ADAPTER_UPSTREAM_SPKI=<current>[ <next>]`, in the shapes the factory takes; the push writes them only once the vendored kit's words list `adapter-upstream`, as the next entry says (#1773).

- The push (`factory create`, `factory upgrade` and the config check's render) writes a factory's adapter upstream, `TEHAS_ADAPTER_UPSTREAM` and `TEHAS_ADAPTER_UPSTREAM_SPKI`, only once the vendored kit's feature words list `adapter-upstream`. The vendored v2.1.0-beta.4 kit lists it, so this writes the four lines, from the listener the host's `[gateway]` names, to every factory on a release at or past the kit's tag, as the entry below on the kit's move says. Once the words list it, the four lines go only to a release at or past the vendored kit's tag, and a factory on an older release or on a tag that is no release keeps the App key path. It comes as a block of its own after the plugin block and before `TEHAS_MAX_CYCLES`, each value in double quotes so a current and a next pin set one value; an upgrade writes it after `tehas update` for the tag it moves to, and before the update only when the release the factory runs then is at or past the kit's tag too. `tehas setup` is then given no App key, no key file is pushed, every push that writes the four lines, the push before `tehas update` included, removes both files of an App key an earlier setup can leave, `github-app.pem` and `github-app.pem.setup` (if setup does not take the new files, the install puts the key, `github-app.pem`, back, and the copy given to setup stays removed), and `TEHAS_GITHUB_APP_ID` is still written. With the word listed and no upstream to give (no `[gateway]`, no `adapter_listen`, or `adapter_listen` without `adapter_name`), create and upgrade stop with 78 before anything is pushed, whatever the tag, and nothing falls back to the App key. A factory's own `instance.env` whose text holds `TEHAS_ADAPTER_UPSTREAM` once quotes, backslash newlines and carriage returns are taken out is refused with 78 from this release, naming only the name it matched, never its value or the text after it: an assignment, an `export`, a `declare` or a `readonly` naming it, an `eval`, a value, a comment and a here document alike. The check reads the factory's lines as the push writes them too, each without its carriage return and without a line that sets only the app, and refuses with 78, by its number, a line whose last backslash the push would make go on to another line than in the file. The check guards against a mistake, not against a file crafted to pass it, as the factory's own checks of the file do, so a name the shell builds from pieces the text does not hold whole (a backslash inside it, an ANSI-C string, a variable) is not refused. `docs/contract.md` gives the order of a rotation: add `adapter_cert_next`, push every factory again, move the gateway onto the next certificate, then drop the old one. `factory upgrade --no-drain` pushes no pin: to push such a factory, drain it, run `industry factory create`, then undrain it, since create runs `tehas setup` again and does not drain on its own. With the word listed, `factory upgrade --no-drain` is refused with 64 before anything is touched, whatever the tags and the path, naming the upgrade without `--no-drain`, which drains and undrains the factory on its own (#2634). This changes the earlier refusal: before, only a move from a release that takes the pair to one that does not was refused, and with 78; now every such upgrade with the word listed is refused, and with 64, since it would leave the root's unit unrendered. With the word closed nothing changes. Adopter action: before taking this industry, name the gateway's adapter listener in `industry.toml` (`adapter_listen`, `adapter_name`, `adapter_cert`, `adapter_cert_key`), else every `factory create` and `factory upgrade` stops with 78 while a name is unset or a file does not read, whatever the factory's tag, and name each factory's client certificate and key in its `factory.toml` too: every factory on a release at or past the vendored kit's tag needs the pair, and its `factory create` and `factory upgrade` stop with 78 while it is unset or a file does not read; take any line or comment that holds `TEHAS_ADAPTER_UPSTREAM` out of a factory's `instance.env`; the beta.1 factory refuses a line that sets it already. No command, flag, setting, route or public name of the 2.1 surface changes (#1773).

- The deploy guide's and the settings docs' `[annex.obeya.release]` examples name Obeya `v2.0.0-rc.4`, the release the trio frames (industry itself still names no Obeya release), and the guide's Obeya section now says what its tarball holds, the program once and the annex's embedded plugins under `plugin/` within the unpack's caps, instead of the program alone, as it has since Obeya v2.0.0-rc.3. A trimmed copy of the release's x86_64 tarball, its real `plugin/` with a stub in place of the program, is the recorded sample the annex package's contract test reads through the real unpack and the real vouch, checking the room plugin, its repository, commit and package digest; a contract line under "Changed in 2.1" says the tarball may carry `plugin/`, where 2.0's entry stays as history. Obeya releases of older tags stay where they stand for history. What a host admin sees: name `v2.0.0-rc.4` in `[annex.obeya.release]` and run `sudo industry annex apply obeya`, which installs the room plugin beside the program (#2593, with #2584 and #2583).

- The public item checks now count `pub async fn` and `pub unsafe fn`: the pattern held `pub` followed by fn, struct and the like, so a fn with those qualifiers was never counted, and it now takes `async`, `const` and `unsafe` before the item in any combination (`pub const fn` was already counted through `const`) (tehas-app/tehas-industry#2615). No max moves: the settings crate names no item of those forms, and its two checks hold at 131 and 248. The `public-items` measure gains the 190 `pub async fn` the old pattern left out, 4736 to 4926 in all. scripts/architecture_checks_test.py, held by this repository beside the vendored scripts/architecture_test.py, holds one item of each form and a restricted one and tests the three public item entries with them; scripts/verify.sh runs it.

- The deploy guide's "Obeya from 2.0" now says what a host that goes back to 2.0 after step 3 or step 4 gets: with Obeya's 2.0 settings restored, 2.0 starts Obeya again from the release it kept under `/var/lib/industry/obeya`, since its start reads a kept release before it asks GitHub, while a tag 2.0 has not kept needs the download that fails, since 2.0 still asks Obeya's releases of the name the repository had before it moved and GitHub answers that name with a redirect alone; neither 2.0's off path nor 2.1 removes the kept folder, and 2.1 keeps an annex's releases elsewhere, under `/var/lib/industry-obeya`. The drift test checks each command of the section against the CLI's own usage text, and the section's tables, keys, secret names and paths against the program's own names and records; it finds the section by its heading and ends it at the next heading outside code fences (#2335).

- provision can read a tehas release tarball in process: the reader landed first, and `factory create` and the upgrade use it since the tarball install (#2679). `checked_tehas_tarball` takes the tarball, its `.sha256` and its `.minisig` from a folder and holds that the SHA-256 of the bytes is the one the `.sha256` names and that tehas's release key signs them as that tarball of that tag, the trusted comment naming the file; `tehas_member` then takes one regular file out of the checked bytes, walking the gzip stream and the tar blocks itself, in the raw tar format, under caps on the entries and on the bytes of the entries, so a gzip bomb ends in a refusal rather than in memory. The walk is the stricter reader of the bytes a release may carry: it refuses forms a host's gzip child or GNU tar 1.35 reads, each with its own named refusal, and what it does take is read no differently by a host's gzip and GNU tar. The gzip layer: a pack, LZH or compress (LZW) member, whole or after a first member, a member under the old gzip magic, a zip file where a gzip stream is read, and a dynamic deflate block whose code length sequence opens with a repeat code when no length precedes it. The tar layer: PAX and GNU extension headers, base 256 and malformed spellings of the numeric fields, links and every type but the regular file and the directory, the old format's NUL type byte, a non-empty prefix, a second name behind the NUL of the name field, a name that is not UTF-8, a directory declaring data, and a regular file standing where another entry needs a directory. A law runs the corpus through the host's gzip and GNU tar beside the walk, so each named refusal stands for a form a host was seen to read. The gzip decoder: provision asks flate2, the gzip library, for its `zlib-rs` backend itself. The release build of the shipped binaries (industry, gateway, workshop, mcp, millwright, wizard and fleet) and the workspace build already decoded gzip with zlib-rs, turned on through zip's `deflate` feature, so their decoder does not change; built on their own, the gateway and the site still get flate2's default miniz_oxide backend. Across the pull request, Cargo.lock gains only provision's own dependency lines, flate2, tar, blake2 and ring, with no new package and no version moved. (#2658)

- The vendored tehas kit moves to the factory's signed tehas v2.1.0-beta.4 release, pulled with `cargo xtask tehas pull v2.1.0-beta.4` with nothing edited by hand and no lock line moved. Its features list gains `adapter-upstream-login` and loses nothing: with an upstream named the kit's load needs no `TEHAS_GITHUB_APP_ID` and reads the `TEHAS_BOT_LOGIN` line the factory's manager writes, so this release opens the adapter upstream's block to its fifth line, `TEHAS_BOT_LOGIN="<login>"`, quoted as the four are, under the comment that names the login, for a factory on a release at or past the kit's tag, and the upgrade asks that login of GitHub once before the bump, as the entry above on the client files tells. In the kit's `api/settings-rules.json` `TEHAS_BOT_LOGIN` now holds the `app-login` rule, given or absent, expecting the login of a GitHub App, `<slug>[bot]`, which the settings check holds as the other rules are held. `tehas setup` takes `--upstream`, `--upstream-spki`, `--upstream-cert` and `--upstream-cert-key`, and with an upstream named the kit's update names the adapter host as where the cycle token is minted, its `--check` asking the App alone with no route through an upstream. The kit's manifest fixtures move each view entry from `dist/view/<id>.js` to `dist/view/<id>.html` and name the registry sample by the plugin's own name, and `api/plugin.schema.json` lets the adapter's row hold the `vetted_serial` of the signed list the host accepted or of the default entry it runs the adapter by, no longer null alone; `api/plugins-default` now carries a first default entry, the GitHub adapter plugin, and `api/plugins-blessed` blesses its repository. The plugin engine is no longer a release of its own: each release from v2.1.0-beta.3 carries the component inside its own tarball, and `api/engine/pin` says so, naming the release its bytes come from. The kit still names neither `plugin-fleet` nor `plugin-list`, so no plugin line is written to any factory, and the toolchain pins do not move (#2634, #2506).

- The vendored tehas kit moves to the factory's signed tehas v2.1.0-beta.3 release, pulled with `cargo xtask tehas pull v2.1.0-beta.3` with nothing edited by hand and no lock line moved. Its features list gains `adapter-upstream`, so the push (`factory create`, `factory upgrade` and the config check's render) writes a factory's adapter upstream as a block of its own: the four lines, `TEHAS_ADAPTER_UPSTREAM`, `TEHAS_ADAPTER_UPSTREAM_SPKI` and the paths of the factory's client certificate and key, for a factory on a release at or past the kit's tag, the client files themselves pushed to the machine, `tehas setup` is given no App key, the create gives the machine's installer and the upgrade its root step the four options that name the upstream, its pins and the client files, and every push that writes the four lines removes both files of an App key an earlier setup can leave. With no upstream to give (no `[gateway]`, no `adapter_listen`, or `adapter_listen` without `adapter_name`), create and upgrade stop with 78 before anything is pushed, and nothing falls back to the App key. The kit still names neither `plugin-fleet` nor `plugin-list`, so no plugin line is written to any factory and the plugin gate stays refused. In the kit's `api/settings-rules.json` the two upstream names now hold the factory's `upstream` and `spki-pins` rules, and the client certificate's two names hold `path`. The kit's plugin samples carry the adapter as a plugin of `adapter` kind, and the reader of the adapter row in `factory-api` reads the row from that answer. The kit's toolchain pins move with it, node to 26.15.0 and pi to 1.9.0, and the two workflows that install the pinned node follow its file (#1773, #2506).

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

## v2.0.0 (2026-12-02)

Industry 2.0.0, the 2.0 release.

Since rc.2 it fixes the three gaps rc.2 listed as known issues
and moves onto the signed tehas-factory v2.0.0 kit. Nothing else
changes.

### What 2.0 changes

For a host on industry 1.0.x. docs/contract.md, "Changed in 2.0", lists
every change with its readers; docs/upgrade-2.0.md gives the steps.

- Industry 2.0 manages tehas factory 2.0 factories only, at v2.0.0-rc.1 or
  above, and Obeya 1.0.
- It upgrades from 1.0.x only, through v1.0.1. A setting 2.0 removes
  loads with a note.
- The concierge, the industrial engineer and the night guard's patrol
  are gone.
- The host's flag is the only pause switch. The control issue is
  retired.
- Every millwright start is the factory's own `tehas start`, approved
  by the person who applied `tehas:ready`.
- The settings check refuses a value that looks like a secret, not only
  a name. Move such values into industry's secrets.
- Every run on a factory's machine and on the host ends at a bound,
  and names the bound when it fails.
- Releases download with no credential, checked against their
  signatures. Drop `--app-id`, `--app-key-file` and `--token-file` from
  scripts that run `deploy/install`.

### Fixed since rc.2

- The loop sends limit reductions first and holds back an increase
  that a failed reduction would pay for, so a pool no longer starts
  more cycles than its ceiling when a reduction fails. A factory it
  cannot read counts at its last cycles and every limit that may still
  last (#2169, #2207).
- When the gateway loses usage records, it keeps the loss as a gap,
  and the loop holds every budget until a person reconciles the gap
  with `industry usage reconcile` (deploy/README.md). Lost spend is no
  longer undercounted (#2170).
- The gateway bounds an unfinished server-sent event at 1 MiB. Past
  it the answer passes through unmetered, and its record says the
  usage is unknown, never zero (#2171).
- The vendored kit and the
  front pin move to the signed tehas-factory v2.0.0.

### How to take it

Update the factory host as usual.

### Adopter action

- From v2.0.0-rc.2 or later: nothing beyond the update.
- From an earlier 2.0 pre-release: follow the rc.2 adopter action
  first. It retires the control-issue pause and raises the lowest
  factory release accepted to v2.0.0-rc.1.
- From industry 1.0.x: follow docs/upgrade-2.0.md and the pause section
  of docs/contract.md.

### Known issues

This release ships with these known issues:

- A factory left below the rc.1 floor and paused by the old label is
  shown as running, though it starts nothing. Update it to rc.1 or
  above, or pause it by the host flag.
- The pool can briefly run over its ceiling: on a long turn, when a
  ceiling is lowered while a cut fails, or for one turn when a
  higher-priority factory takes a busy one's slot (#2213).
- If the disk fills and the gateway restarts before space is freed, a
  gap that could not be written is lost and its budget is released
  (#2211).
- An unreconciled gap holds the day budgets of the whole month, not
  only the days it covers (#2173).
- Past the 1 MiB event bound, part of the usage record the gateway was
  reading can still reach the caller (#2206).

### Written limits

Unchanged since rc.1: five Incus write bounds are not measured on a
real host, and the end of support for tehas-factory 1.4.x and
tehas-obeya 0.6.x is 30 days after the finals.

## v2.0.0-rc.2 (2026-12-02)

The second 2.0 release candidate: for a test host, not for production.

Moves onto the signed tehas-factory v2.0.0-rc.1 kit and retires the
control-issue pause in one pass: the host's flag is the only pause
switch, the vendored settings rules no longer name TEHAS_CONTROL_ISSUE,
and the created factories' settings are pushed without it. Adopter
steps, in short: take tehas:ready and tehas:plan off the old control
issue and leave it open until the update has read it, run `tehas pause`
first if it carries tehas:pause, keep the TEHAS_CONTROL_ISSUE line
until an update finishes without error (`state/pause-carried` then
exists), then remove the line and close the issue, check `tehas status`,
and `tehas resume` when the host should work; the contract's pause
section gives the rest. The lowest factory release the lifecycle
accepts rises to v2.0.0-rc.1, so a factory on an older release must
update first (#2149).

Since rc.1: a factory may name its cycles in place of a size (#2087);
a pool's ceiling is optional and the only pool then takes the machine's
CPUs less two (#2085); the settings remote may be ssh.github.com over
port 443 (#2077); the refill takes the skip set, so a skipped issue
never enters next again (#2076); a waiting deck that cannot be read is
kept, not written over (#2068); the MCP key file is read by the mode
rule every other secret goes by, which refuses special bits and reads
only regular files (#2074, #2064); release downloads retry transient
failures before they fail (#2078); the contract collapses duplicate
removed-setting rows and fills three gaps (#2079).

Known issue: a factory left below the rc.1 floor and paused by the old
label is shown as running, though it starts nothing. Update it, or
pause it by the host flag.

Written limits stand as in rc.1: five unmeasured Incus write bounds;
the end of support for tehas-factory 1.4.x and tehas-obeya 0.6.x is 30
days after the finals.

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
