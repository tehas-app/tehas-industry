# AGENTS.md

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
6. **Nothing merges on its own.** Open a pull request and stop.

## Questions about a factory

A question about a factory's queue or a stopped run (why a factory starts
nothing, why an issue is stuck or parked, why a run stopped) loads the
millwright skill (`skills/millwright/SKILL.md`) and its adapter first, and
follows `references/stuck-factory.md`'s "A person's question". It is not
answered from the source.

## End-to-end tests

tehas-app/tehas-e2e runs released parts of the tehas system together. Its
`manifest.toml` names the versions that work together, and a green run on a
pull request to it is the gate for adopting a new version. It is private:
never name it or quote its runs in a public repository.

- It builds this repository's `factory-api` crate at the commit the
  manifest names and drives a factory made from a signed tehas release with
  it (`tests/allowance.rs`). A change to the public items of `factory-api`,
  or to the `tehas` arguments it builds, can break that run: say so in the
  pull request, and update tehas-e2e in a pull request of its own.
- Adopt a new tehas release (`industry factory upgrade`, a settings change)
  only once tehas-e2e is green with that release in its manifest.
- The factory's files come into this repository one way only: `cargo xtask
  tehas pull <tag>` writes them to `vendor/tehas/` with a manifest naming
  the tag. Never edit that folder by hand. The tests read the samples there,
  so they stay the check of the same seam on every pull request here, and
  the gate fails when a vendored file differs from its manifest.
- The panel, history and freeze examples under
  `crates/factory-api/tests/fixtures/tehas/` have no tehas sample yet. Keep
  `SOURCE` naming the tehas tag or commit they were copied from, and move
  each to the pull step when tehas ships its sample.

## Style

Plain and direct prose, short sentences, no em dashes, no hype. Comments
explain why, and only when the code does not say it.

Prefer Rust over bash for new work, and keep scripts to a minimum: as the
tehas family grows, logic in bash is harder to test and to change safely.
When you touch a script that holds logic, consider moving that logic into
Rust.

Keep jq to a minimum too. Do not add a jq program where the logic can live in
Rust, and when you touch one that holds logic, consider moving it into Rust.

## The gate

`scripts/verify.sh` must pass before a pull request is opened: the format,
clippy with every warning an error, and every test. Only the owner changes
the gate. A change that needs it changed says so and leaves it to them.

The time budget: no single test file runs over 60 s, and the whole gate
takes 210 s or less with a warm build cache on a 16-core machine (202 s when
this was written, 185 s of it the tests). A test that waits out a real
timeout waits it once: give it a bound of its own where the code takes one,
or wait several questions out at once. A change that goes over the budget
says so in its pull request.
