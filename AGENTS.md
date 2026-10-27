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

## Style

Plain and direct prose, short sentences, no em dashes, no hype. Comments
explain why, and only when the code does not say it.

Prefer Rust over bash for new work, and keep scripts to a minimum: as the
tehas family grows, logic in bash is harder to test and to change safely.
When you touch a script that holds logic, consider moving that logic into
Rust.

Keep jq to a minimum too. Do not add a jq program where the logic can live in
Rust, and when you touch one that holds logic, consider moving it into Rust.
jq is not the same version everywhere: until one jq is pinned on hosts, in the
sandbox image and in CI (tehas-app/tehas#860), a jq program must also run on
jq 1.7, the sandbox image's.

## The gate

`scripts/verify.sh` must pass before a pull request is opened: the format,
clippy with every warning an error, and every test. Only the owner changes
the gate. A change that needs it changed says so and leaves it to them.
