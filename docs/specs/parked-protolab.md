# Parked: the Protolab

What industry did with tehas's Protolab, taken out by #1577 (2026-11-22)
because tehas 2.0 removes it (tehas step T14, tehas#2826, the owner's
decision of 2026-11-22). The owner means to bring it back later. This page
records what industry had, so it can return as it was or better. Obeya's
side is tehas-obeya's `docs/specs/parked-prototype-stage.md`
(tehas-obeya#80, #81).

The last commit that had all of it is #1577's base,
`refactor/coding-standard-v2` at 235fb31a (2026-11-22, #1572). `git show
235fb31a:<path>` gives each file below as it was.

## What a person saw

Up to #1577, a ticket's progress line had six stages: Prototype, In line,
Blueprint, Production, Review, Shipped. Prototype came first.

- With no Protolab page, the stage was drawn dashed, with "none" under it
  (the mark `skip`), and the line went on from In line.
- A ticket not yet assigned with a page had Prototype current, "in the lab"
  under it, and the box said "A prototype is up", a link "open it in the
  lab" and when the page was built.
- Once the ticket moved on, Prototype stayed done.

From #1577 the first stage is Idea (the owner, 2026-11-22): current, with
the box on it, while the ticket is open and not yet in line, and done once
it has gone in line. Nothing is called Prototype, and there is no `skip`
mark.

## Where it lived

- **The status field** (`crates/factory-api/src/lib.rs`): `Status` read
  `prototypes` from `tehas status --json`, from tehas v0.25.0, as
  `Vec<Prototype>`, an item that did not read left out as `planning`'s are.
  `Prototype` had `issue` and `built_at` (when its page was last built,
  none when tehas could not say). Public names removed from
  `api/surface-1.0.txt`: `factory-api field Status::prototypes`,
  `factory-api struct Prototype`, `factory-api field Prototype::issue`,
  `factory-api field Prototype::built_at`. Tests:
  `crates/factory-api/src/tests/factory_api.rs` and `tehas_samples.rs`,
  against tehas's `status.busy.json`.
- **The label** (`crates/queue/src/ticket.rs`): `label::PROTOTYPE`,
  `tehas:prototype`, "at the prototype stage, published in the Protolab; a
  person applies it", in `label::ALL` in the order of tehas's
  `host/labels.tsv`. Industry never wrote it. Until tehas's T14 is
  vendored, `label::DROPPED_UPSTREAM` names it, so the labels test passes
  on a `labels.tsv` that still lists it.
- **The Prototype stage** (`crates/workshop/src/progress.rs`): `STAGES`
  began with `("proto", "Prototype")`, at `PROTO = 0`. #1577 keeps the
  stage and renames it Idea (`("idea", "Idea")`, the owner, 2026-11-22):
  current, with the box on it, until the ticket is in line, done after. What
  went is the Protolab's part of it. `Lab { url, built_at }` and
  `Facts::prototype` carried the page; `Read::proto_mark` drew the stage done or `Mark::Skip` with
  "none"; `not_assigned` drew the lab's box, with `Part::Link` and
  `Part::Ago` ("built ... ago"). The renderer
  (`crates/workshop/src/ticket_parts.rs`) had `proto` in `STAGE_KEYS` and
  `TONES`, `skip` in `MARKS`, and the part kind `ago`. `ticket.css` had
  `.tk-c-proto` beside `.tk-c-plan`, and `.tk-m-skip` dashed and faint.
  The colour, `--stage-proto`, is tehas's theme token and stays. Tests:
  `crates/workshop/tests/it/progress.rs`, `ticket_parts.rs`,
  `ticket_page.rs` and `assets/ticket.test.html`; the Obeya samples with a
  progress line carried the stage.
- **`lab_url`** (`crates/workshop/src/progress.rs`): the address of ticket
  `n`'s Protolab page under the factory's dashboard origin,
  `<scheme>://lab-<n>.<host>/`. `web.rs` built the `Lab` from
  `Status::prototypes` and `settings::dashboard_origin`.
- **The edge router's timer gate** (`crates/provision/src/create.rs`,
  `install_steps`): "start the edge router where it is wanted" ran
  `systemctl --user is-enabled -q tehas-protolab.timer tehas-preview.timer
  || exit 0` before it started the router, since the router served the
  Protolab and the previews. Test:
  `the_edge_router_starts_only_where_its_timers_are_enabled` in
  `crates/provision/tests/it/create.rs`. `deploy/README.md` said the same.

## Bringing it back

1. tehas brings back the Protolab, with its status field, its label and
   its timer, and industry vendors that release.
2. Delete the parked entries in `retired.names` first (the block under
   #1577). They hold the names out of the code while the Protolab is
   parked, and the gate fails on each one that comes back.
3. Start from this page and the files at 235fb31a. A returning Protolab
   shows inside Idea's box (the page's link and when it was built), never
   as a Prototype stage or a `skip` mark. The status field, `Lab`,
   `lab_url` and the router's timer gate can come back as they were.
4. What Idea's box shows reaches Obeya through its samples, by an Obeya
   issue, under the rules of `docs/contract.md`, "Obeya's answers".
5. A new public name goes on `api/surface-1.0.txt` with `cargo xtask
   surface`.
