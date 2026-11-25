# Taking tehas's ports into industry

Status: settled with tehas's session, 2026-11-23. tehas's ports spec
(`docs/specs/2026-11-22-ports.md`) says the same in its section "How a
consumer takes tehas-ports". This is industry's side of it, for the plan's
I4.

## What tehas-ports is

The crate `tehas-ports`, at `console/ports/` in tehas, holds the shared
ports: the data types (ids, marks, markers, words), the traits of the
ticket, blueprint, code host and identity ports with Board, Site, Links and
Write, the ledger and health, and the laws and the fakes. Its manifest is
std and serde (derive) alone, with no features.

## How industry takes it

1. `cargo xtask tehas pull` takes `console/ports/` whole, manifest, `src/`
   and `tests/`, into `vendor/tehas/console/ports/`, listed in the
   vendored manifest with the rest. Nobody edits it by hand, and the gate
   fails when a file differs from the manifest, as for every vendored file.
   A pull of a tehas commit or tag without the crate is refused.
2. Industry's workspace builds it as a path crate,
   `tehas-ports = { path = "vendor/tehas/console/ports" }`, and excludes it
   from the workspace's members. Industry's gate builds it and runs no
   tests of its own; industry runs tehas's laws from its adapter's tests.
3. The laws (`laws`) and the fakes (`fake`) are public in the crate's
   `src/`. A crate depends on tehas-ports as a normal dependency, since its
   release code needs the traits, and its tests call the laws and fakes.
   A fake a release build does not use is not in the binary.
4. The version is the vendored commit, and at the trio the signed tag. It
   is never published, and promises nothing beyond tehas's contract.

## What industry builds on it

Industry's GitHub adapter implements the traits and passes the laws in its
own tests, over recorded answers. The consumer crates move onto the ports
one at a time: engineer, millwright, the workshop, then industry. The plan's
I4 has the steps and the done line; `docs/specs/2026-11-21-ports-needs.md`
has what each caller needs.
