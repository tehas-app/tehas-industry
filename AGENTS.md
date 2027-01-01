# AGENTS.md

This repository follows tehas-standard std6 (`.tehas/tehas.toml`):
https://github.com/tehas-app/tehas-standard/tree/std6/std6

Rules for agents working in this repository.

## What this is

tehas-industry runs several tehas factories, one per project, and decides
priority between them. tehas is a separate product in its own repository.

## Hard rules

1. **tehas stays a single-project appliance.** Industry talks to a factory
   only through the factory API (tehas's `docs/specs/2026-10-17-factories.md`
   and `host/docs/api.md`): commands run as the factory's user, never its
   files. If industry needs more from tehas, propose it in the tehas
   repository; never patch a factory's install from here.
2. **Fail closed.** A missing or malformed setting stops a command before it
   touches a machine, a cluster or GitHub. A factory whose limit cannot be
   set is left to expire, not given a wider one.
3. **Never stop a running cycle** to make room. Drain with `tehas drain`, then wait.
4. **The priority decision is a pure function** with its own tests. No
   network, clock or files inside it.
5. **No secrets in the repository**, no tokens in command lines, logs or
   resources other than Secrets.
6. **Nothing merges on its own.** Open a pull request and stop. Tags and
   host upgrades are the owner's too: see "Releasing industry".

## Releasing industry

A release of industry is a tag `vX.Y.Z` on a commit of main. An alpha or a beta
may be on a commit of its minor's branch, `vX.Y`, and so may the candidate and
the final of a patch, once main holds a tag of a later minor, an alpha too, and
the patch holds the last published final of its own. Keep the branch until
the release is out: without it the tag is refused. An admin of the repository
pushes the tag, which runs `.github/workflows/release.yml`: its job `gate` runs the checks, `build`
builds the programs and packs them, and `release` signs the packs and publishes
them. The release is built on one machine and signed and published on another.
`millwright-release` is about a factory's product, not this. The steps, in
order:

1. **Bump pull request.** Change the version in `crates/industry/Cargo.toml`
   and `Cargo.lock`, run `scripts/verify.sh`, open the pull request and wait
   for CI to go green.
2. **Stop. The owner merges.** An agent never runs `gh pr merge`.
3. **Check again just before tagging.** Run `git ls-remote --tags origin
   'v*'` and `gh run list --workflow release.yml --limit 3`. Other sessions
   release too: if a tag or a release run appeared since the bump pull
   request was opened, stop and ask the owner. Tag only the bump's merge
   commit, once main is green on it, with an annotated tag. On that commit
   run `cargo xtask pins` first: it fails when something industry pins lacks
   the newest published patch of the line before it, or when it cannot find
   that out. Then no tag is made. Run `cargo xtask pairs check` too: it fails
   when a part that moved to the Interface is offered by both or by neither, by
   the `.tehas/features.toml` of the two, and when it finds no such part. A
   release run that fails with `cargo: command not found`, or a job with no
   steps, is the runner, not the code: rerun it once. The tag of a candidate or a
   final runs the Kani proofs first, and nothing is published without them.
   Every tag, an alpha's too, runs the upgrades from the released versions in the
   job `hops`, and nothing is published without them either.
   When a proof is red, cure the code and tag the next candidate; a tag is
   never moved. When the job waits or runs out of time, look at its runner,
   then rerun the failed job. Rerun `release` by itself: it takes the packs of
   the same build, which are kept for seven days. Once files of a tag stand in
   the storage, the packs of a new build are refused there: after the seven
   days a person takes the files of a tag that was never published out of the
   storage, or the next version is tagged. A publication that failed can
   leave a draft on GitHub's page: delete it, then rerun `release`. Each job
   checks that it works on the tagged commit, and `release` asks GitHub for the
   tag's commit again before it publishes. When the tag names another commit by
   then, files in the storage or a draft can be left, and the run says so. For a
   final, `latest` in the storage names the tag before GitHub's page does, so
   finish such a release and do not leave it.
   **Before you tag a beta, a candidate or a final**, run
   `scripts/ignored-tests.sh` on the commit to be tagged. It runs the tests
   marked `#[ignore]` that need neither the network, nor root, nor a host, and
   no other run does. When it is red, no tag is made. Then read the lines
   `hand` of `scripts/ignored-tests.tsv`: each says who runs that test, when,
   and what it needs. See that each one due for this release was run.
   **Before you approve a release run**, look yourself; green jobs do not show this:
   the run is of the workflow `release`; its commit is the one meant to be tagged;
   in your own clone, after a fetch, that commit is on `origin/main`, or on
   `origin/vX.Y` for an alpha, a beta or a patch of an older minor;
   `.github/workflows/release.yml` of that commit is the one you know; you read
   `git log <last final>..<commit>`, and every commit in it came by a pull request
   you know; the attempt is 1, or you know why not.

   Before you approve a patch from `vX.Y`: the branch and the `v*` tags are
   protected, and you read `git log <last final>..<commit>`; every commit in it
   came by a pull request you know.
4. **Host upgrades are the owner's.** An agent never runs `industry upgrade`
   or `industry factory upgrade` on a host.
5. **Re-read the pull request before every push.** After any long local step
   (a gate, a rebuild), run `gh pr view <n> --json state,headRefOid`. Never
   push to the head branch of a pull request that has merged or closed:
   that recreates its deleted branch. Start a new branch from main instead.

The owner can lift steps 2 to 4 for a session or a run, by saying so in
writing. Without that, the steps hold.

Every pull request passes `scripts/verify.sh` before it opens, including a
version bump and one that changes only documentation. The gate also checks
names and vendored files, which a docs-only change can break.

## The changelog

A change people notice gets an entry, but not in `CHANGELOG.md`, where two
open pull requests conflict. Add
`changelog.d/<issue>.md`, or with no issue the branch's name with each `/`
a `-`, under `### Changes` or `### Known issues`,
or `### Adopter action` when a host's owner has something to do, as in tehas-factory.
The pull request that opens a release runs `python3 -I
scripts/collect_changelog.py`, which moves the entries under
`## Unreleased` and removes their files.

## Questions about a factory

A question about a factory's queue or a stopped run (why a factory starts
nothing, why an issue is stuck or parked, why a run stopped) loads the
millwright skill (`skills/millwright/SKILL.md`) and its adapter first, and
follows `references/stuck-factory.md`'s "A person's question". It is not
answered from the source.

## End-to-end tests

The private end-to-end repository runs released parts of the tehas system together. Its
`manifest.toml` names the versions that work together, and a green run on a
pull request to it is the gate for adopting a new version. It is private:
never name it or quote its runs in a public repository.

- It builds this repository's `factory-api` crate at a release tag
  and drives a factory made from a signed tehas release with
  it (`tests/allowance.rs`). A change to the public items of `factory-api`,
  or to the `tehas` arguments it builds, can break that run: say so in the
  pull request, and update the end-to-end repository in a pull request of its own. A public
  item is deleted only once nothing there uses it; one it does not use goes
  with no change there, since it pins `factory-api` by release tag and
  takes the deletion with its next tag.
- Adopt a new tehas release (`industry factory upgrade`, a settings change)
  only once the end-to-end repository is green with that release in its manifest.
- The factory's files come into this repository one way only: `cargo xtask
  tehas pull` writes them to `vendor/tehas/` with a manifest naming where
  they are from. `pull <tag>` takes a signed tehas release. `pull --commit
  <sha>` takes one commit on tehas's `v22_riphub`, unsigned, by its full
  sha, and is for industry's `v22_riphub` only, while nothing is tagged
  from those branches: the vendored job (`check --base`) takes it only on
  a pull request into that branch, and is red on a pull request into main or a
  push to main while the folder is a commit pin. At the trio the pin moves
  to tehas's signed v2.0.0 tag before the merge into main. Never edit that
  folder by hand. The tests read the samples there,
  so they stay the check of the same seam on every pull request here, and
  the gate fails when a vendored file differs from its manifest.

## Style

Plain and direct prose, short sentences, no em dashes, no hype. Comments
explain why, and only when the code does not say it.

Prefer Rust over bash for new work, and keep scripts to a minimum: as the
tehas family grows, logic in bash is harder to test and to change safely.
When you touch a script that holds logic, consider moving that logic into
Rust.

Keep jq to a minimum too. Do not add a jq program where the logic can live in
Rust, and when you touch one that holds logic, consider moving it into Rust.

## Coding standard

`.tehas/tehas.toml`'s `[standard] version` says which standard this repository
follows (`std6` since 2.6; `std5` since 2.3; `std4` since 2.1; `v3` since the
2.1 beta; `v2` since 2.0.0-alpha.1; see `docs/plans/2026-11-21-coding-standard-v2.md`): the
architecture method (tehas-standard's
`std6/coding.md`). std6 is about where knowledge lives, how a view gets onto
a page and who owns what a program holds while it runs, not the code style, which stays as "Style"
says. It keeps the rules v3 adds for what a
browser runs, and it is "v3 with stronger proof: property tests for every
model (R13), the Rust proofs before a release candidate as well as a
final, and decisions with weight made in proved Rust". The rules in short:

- R1 one owner for each piece of knowledge: a supplier's paths, fields and
  documents, a file's layout, a set of state words;
- R2 outside systems behind ports in industry's terms, the adapter alone
  knowing the supplier;
- R3 a pure core, effects at the edge;
- R4 typed seams, no `serde_json::Value` across one;
- R5 deep modules, no pass-throughs or god crates; width counts what crosses
  the interface: data shapes, callbacks, what a caller must keep alive or
  close, and the order of calls;
- R6 failures, retries, time limits and the GitHub budget in the adapter;
- R7 tests at the interface, on the ports' fakes;
- R8 dependencies point inward;
- R9 expand, then contract;
- R10 small steps that keep behaviour;
- R11 a page or a view draws on the tehas kit, nothing else, and takes
  third-party code only as a verified vendor library;
- R12 every module a person writes is type-checked by one pinned checker
  in strict mode, escape hatches counted and ratcheting down;
- R13 the front end keeps a pure model too: no DOM, clock, network or
  storage inside one, and each model has tests "and property tests,
  pinned, with a small number of cases on each pull request and a larger
  number in the release gate";
- R14 a plugin uses the host's surfaces, never its own copies;
- R15 the prototype is the oracle (a SHOULD): the pages, their prototype and
  its oracle are the Interface's (tehas-app/tehas-interface,
  `prototype/oracle/`);
- R16 a front end searches the existing code first, uses what the browser
  offers natively, and reviews Modern Web Guidance 1.x for the features
  it touches (a MUST from std6);
- R17 one authority for each changing fact: the module that decides each
  change to it, keeps its invariants and owns its lifetime; others keep
  derived views only;
- R18 an operation states its contract: what must hold before, which kind
  of success, what each failure leaves, and what happens to work in flight;
- R19 fail fast on a broken invariant: no fallback, invented default or
  older code path for a state the code's own invariants rule out; the work
  stops and it is reported once, and a fallback kept for a known defect
  names its defect and issue.

R17 and R19 keep two lists in `docs/architecture.md`: the authority of each
changing fact that crosses a seam, and every fallback still kept.

The architecture test, `python3 -I scripts/architecture.py`, holds the
counts in `.tehas/architecture.toml`, with its own tests in
`scripts/architecture_test.py`. The script is the same file in every
tehas repository: a change to it is made in all of them together, never in
this copy alone. A count may not rise, the pull request that lowers one
lowers its `max`, and a `max` above 0 says `why`. Without `--force` it
enforces at `v2` and above and skips at `v1`; on a pull request run it with
`--base origin/<base>`. The pointer follows the `std6` line: each run
resolves the line's latest stamp, and the check libraries and the toolchain
pins are read from it. Following is not conformance. The map of who knows
what, the contract and the grades are in `docs/architecture.md`. Review
every pull request into the branch, and every one from `v2` on, against
the questions in `docs/architecture-review.md`, and answer them in the
pull request. The script counts known patterns only: a reviewer also holds
the change against the standard's rules R1 to R19.

## The gate

`scripts/verify.sh` must pass before a pull request is opened: the
architecture test against the merge base, the format, clippy with every
warning an error, and every test. While you work, run
`python3 -I scripts/architecture.py --base origin/HEAD` beside the format,
lints and tests; it reads tracked files, so `git add` new ones first.
Only the owner changes the gate. A change that needs it changed says so and leaves it to them.
Lean takes back any edit of the protected files (`lean.protectedPaths` in
`.pi/work.json`): when an issue asks for a change of one, change nothing
there and say in the reply that a person makes that change.

Two more jobs check every pull request, and `scripts/verify.sh` does not run
them. Before you open one, run `tehas-jig check`, and the last two steps of the
workflow `types.yml`, one command each (mypy and shellcheck), all three from the
root and with the programs at the versions that `jigs.yml` and `types.yml` pin.

While a change is being made, check it with `cargo xtask quick`: the format,
clippy, the gate's build of every test, and a run of only the tests of the
crates changed since the branch left origin/main (every test when a change
is outside one crate, none when it is only docs). Do not build a crate's
tests alone with `cargo test -p` to save time: it resolves other features
than the workspace build and compiles most of it again. Run the full gate once, before the pull request, not after every
edit.

A crate's integration tests are one binary, `tests/it/main.rs`, and each file
beside it is a module: a binary per file would link every dependency into
each. Add a test file as a module there, not as a new `tests/*.rs`. Run one
file's tests with `cargo test -p <crate> --test it <file>::`.

No test starts the real `incus`, `docker` or `systemctl` of the machine that
runs it, but for those that say so by name and run by hand. A test's names, as
`acme-web` or `workshop`, can be those of a true container there. A test of a
function brings `provision::FakeMachines`; one of a program puts a stand-in of
its own first on the `PATH`, or gives an empty `PATH`. `/usr/bin:/bin` alone is
no such `PATH`: it finds the real ones. Nor is a `PATH` that is taken away, as
`env_clear` does: the default one counts then.

A pull request that deletes a name (a setting, a route, a function, a label)
adds it to `retired.names`, and `crates/xtask/tests/it/retired.rs` fails when it
comes back anywhere but tests and docs. The list's header names the files it
reads.

`api/surface-2.4.txt` lists every public name, written by `cargo xtask
surface` from the code; `docs/contract.md` says what is public.
`api/surface-2.0.txt` is 2.0's list as released, never written again.
`crates/xtask/tests/it/surface.rs` fails when a name of the 2.0 list is gone
from the code without its line in `api/surface-2.1-departures.txt` or
`api/surface-2.3-departures.txt`, when a
departure is still in the code, and when the 2.4 list is stale. A change
that adds a command, flag, setting, route, label or other public name runs
`cargo xtask surface` and commits the file. One that deletes a public name
does the same and adds the name to `retired.names`, and only before the
freeze that `docs/contract.md` names (v2.0.0-beta.1 for 2.0), or by the
owner's decision with its line in the departures file.

The time budget: no single test file (a module of `tests/it/`) runs over
60 s, and the whole gate takes 210 s or less with a warm build cache on a 16-core machine (202 s when
this was written, 185 s of it the tests). A test that waits out a real
timeout waits it once: give it a bound of its own where the code takes one,
or wait several questions out at once. A change that goes over the budget
says so in its pull request.

Working by hand, run only the tests of what you change between edits, and
open the pull request with those runs quoted: the CI run on it is the gate,
so do not run the whole gate yourself first (tehas-standard std6,
repository.md §8).

The pages, their scripts and their styles are the Interface's
(tehas-app/tehas-interface), pinned by one tag in `Cargo.toml`. Change and
test them there, try them here, then move the pin: `docs/pages.md` has the
steps. In what industry ships, only `crates/workshop/src/ui.rs`,
`crates/site` and `crates/interface`, the Interface's program, name its
crates; xtask's tests read A2UI with one more, which nothing ships.
