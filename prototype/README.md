# The industry's prototype

`index.html` is the industry's prototype, as coding standard std4 rule R15
asks: step 1 brings it up to the build. It shows today's industry pages as
the build draws them (the landing page, sign-in, the chat, a ticket, a
factory, its milestones and its releases) under Obeya's
shell: its tokens, base, top bar, foot and addresses. The views' styles are
the build's own files, inlined as they are.

The room is Obeya's. Where a page leads into it, the prototype shows a stub
that links to Obeya's prototype
(<https://github.com/tehas-app/tehas-annex-obeya/blob/main/prototype/index.html>).

## Open it

Open `index.html` in a browser, or serve this folder with any static
server. Each view has an address after the `#`, such as
`index.html#/factory/acme-web/milestones`. A sample world is chosen with
`?sample=<name>`: `default`, `signed-out`, `empty-chat`, `unread`,
`part-350` (a second part's menu view at 350, #2227) or `not-a-reader` (a
person who may not read acme-api's repository, #2943).

## The oracle

```
cd prototype/oracle && npm ci && npm test
```

runs the scenarios in `oracle/scenarios.js` on the prototype, headless, in
jsdom. `npm run test:built` runs them on the pages industry serves:
`cargo xtask oracle-fixture` serves the workshop's own router with a sample
world, and the scripts it runs are the Interface's, from the folder of the
crate that fixture was built with (`docs/pages.md`). `npm run test:both`
runs them on both.

CI now enforces the oracle on every pull request (`oracle/enforcement`): a
scenario that fails, or differs between the prototype and the pages, fails
the `verify` job. The way out is to cure the page. For a change of design,
change the prototype and the pages together, or name the scenario with
`designed(name, reason, fn)`, which runs on the prototype only and needs its
reason.

`oracle/kit/` is the oracle kit, vendored byte for byte from
tehas-standard's `tools/oracle` at
[a main commit](https://github.com/tehas-app/tehas-standard/tree/b7a2243a5cf1e71e0737d651f4a3a91aadbefd61/tools/oracle)
(the kit has no tag yet), and `oracle/kit.sha256` is its hash list, taken
with it. The repository is not on `.tehas/` yet, so the copy is made by
hand; after the move (#2047), `dot_tehas.py sync` takes the kit and pins it. Each run checks the kit against that list first and refuses
a kit file that differs. The workshop's tests run the same check
(`crates/workshop/tests/it/prototype_kit.rs`), so a hand edit fails the gate
too. Take a new kit and its list together; do not edit either here.
