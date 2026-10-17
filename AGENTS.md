# AGENTS.md

Rules for agents working in this repository.

## What this is

tehas-industry runs several tehas factories, one per project, and decides
priority between them. tehas is a separate product in its own repository.

## Hard rules

1. **tehas stays a single-project appliance.** Industry talks to a factory
   only through the contract in tehas's `docs/specs/2026-10-17-factories.md`:
   it reads `live/dispatch.json` and writes `state/allowance.json`. If
   industry needs more from tehas, propose it in the tehas repository; never
   patch a factory's install from here.
2. **Fail closed.** A missing or malformed setting stops a command before it
   touches a machine, a cluster or GitHub. A factory whose allowance cannot
   be written is left to expire, not given a wider one.
3. **Never stop a running cycle** to make room. Drain: allowance 0, then wait.
4. **The priority decision is a pure function** with its own tests. No
   network, clock or files inside it.
5. **No secrets in the repository**, no tokens in command lines, logs or
   resources other than Secrets.
6. **Nothing merges on its own.** Open a pull request and stop.

## Style

Plain and direct prose, short sentences, no em dashes, no hype. Comments
explain why, and only when the code does not say it.
