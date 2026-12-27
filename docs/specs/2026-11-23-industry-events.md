# Industry's events

Status: partly built, 2026-11-23. Step I11 of
`docs/plans/2026-11-21-coding-standard-v2.md`. The first pull request
builds the dispatcher and the events industry raises from its polls. The
second carries them to Obeya's pages on the `/obeya` stream
(tehas-obeya#102).

## What this is

Industry runs many factories. It learns what each one did by polling the
factory API. This page says which of those facts industry raises as
events, how it knows each one, and what waits for tehas.

The design is tehas's, in tehas's `docs/specs/2026-11-22-events.md`. Since
I4's events pull request the types are tehas's own too: `wire::events`
re-exports `tehas_ports::events` (names, payloads, keys, the envelope,
`rfc3339`), vendored with the ports at `vendor/tehas/console/ports/`, so
each has one owner. Industry keeps the witness and the raise points, and
a small dispatcher that raises an envelope with its `source` until
tehas-ports' own takes one (`Dispatcher::raise_envelope`, asked of tehas).
A cycle is keyed on its cycle id alone: a line or a running cycle that
prints none, no `how` or no end word raises nothing, since tehas 2.0
prints them all (`cycle-ids`). What industry raises is held to tehas's
event schemas (`vendor/tehas/api/event-*.schema.json`) by wire's tests.

## The words

Industry uses tehas's words.

| Word | Meaning |
| --- | --- |
| event | A fact, recorded once, named and typed |
| notify event | The `after` side: raised after the fact; nothing waits on it |
| gate | The `before` side: the act waits for an answer. Industry raises none |
| payload | The event's typed data, one type per name |
| envelope | `api`, `event`, `when`, `key`, `at`, the payload as `data`, and `source` |
| key | The event's identity within its name, made from the fact |
| witness | The read that shows the fact after it happened |
| listener | A function registered for one name, or every name, with a priority |
| stop | A listener's answer that the later listeners are not called |
| cycle id | `<blueprint>-<attempt>`, such as `12-3` |
| end | The closed word a cycle ended with |
| store | The id of a factory's state store |
| source | The name of the factory an event is from |

## Names

A name is `<subject>.<what-happened>`: lower case, words joined by `-`,
past tense, in the ports' words. Never a supplier's word.

Each name is written as a string in tehas-ports alone (`Name::as_str`
and the reading of `Event`), which `wire::events` re-exports. The check
`event-names` in `architecture.toml` holds industry's code to 0: its
pattern holds every name of tehas's `api/events.txt`, the four industry
raises today (`cycle.started`, `cycle.parked`, `cycle.ended`,
`factory.limit-changed`) and the five it does not yet. wire's test
`the_event_names_check_holds_every_name_tehas_lists` fails when tehas
lists a name the pattern does not hold. Code names `Name::CycleEnded`.

## The envelope

```json
{"api": 1, "source": "tehas-tehas", "event": "cycle.ended", "when": "after",
 "key": "12@2025-10-17T11:20:00Z", "at": "2025-10-17T11:21:00Z",
 "data": {"blueprint": 12, "started": "2025-10-17T11:20:00Z",
          "ended": "2025-10-17T11:21:00Z", "outcome": "failed",
          "status": 10, "parked": true}}
```

- `api` is 1.
- `when` is `after`. Industry raises no gate.
- `at` is when the fact happened, never when industry raised it.
- A key joins its parts with `@`. It holds no white space and is at most
  200 characters.
- `source` is the factory's name. Industry sets it on every envelope it
  raises.
- Times are RFC 3339 strings, whole seconds, UTC.
- A field with no value is left out, never null. So is a `false` the
  witness leaves out.

## The dispatcher

It is in `wire::events`, beside the names and the payloads. It is shared:
industry-loop raises from the tick, the industry binary builds the
dispatcher, and the workshop reads the envelopes for its stream. wire is
the shared crate below all three.

- `Builder::on` listens to one name, `Builder::on_any` to every name.
  Each takes an id and an `i16` priority. Higher runs first; equal
  priorities run in the order registered.
- The log listener runs first, at `i16::MAX`, which no other listener
  gets. One line per event: `<factory>: event <name> <key> at <at>`.
- The status listener (`industry_loop::status::Recent`) runs next, at
  `i16::MAX - 1`, registered before any other at that priority, so no
  later listener's stop hides an event from the pages. It keeps the
  newest 64 envelopes for the status snapshot (below).
- `Heard::Stop` calls no later listener. It never undoes the fact.
- `Heard::Failed` and a caught panic are a `Fault`. The next listener
  runs. The loop logs each fault as one WARN line.
- There is no global dispatcher. The loop builds one in `run_loop`.
- No raise inside a raise. A listener has no handle on the dispatcher,
  and a raise made inside one is refused as a fault.

## The events industry raises

All notify, from the loop's polls. The loop raises them after the turn,
once its limits are set and its refresh asks sent, so a slow history read
or a slow listener holds back no limit and no refresh ask.

| Event | Key today | Witness |
| --- | --- | --- |
| `cycle.started` | `<issue>@<started>` | a cycle first seen in `running` of `tehas status --json`, or first seen on a work line of `tehas history --json` |
| `cycle.parked` | `<issue>@<started>` | a new work line with `parked: true` |
| `cycle.ended` | `<issue>@<started>` | a new work line |
| `factory.limit-changed` | the time industry saw it | `tehas limit --json` (or the limit in `status --json`) differs from the last limit known, or the limit industry set differs from it |

`question.asked` is named and typed, and not raised yet (below).

### How industry knows each one

- **Pull first.** Every event comes from a read of the factory API.
- **Status.** Each turn reads `status --json`. A running cycle not seen
  before is a `cycle.started`. A stale status raises nothing.
- **History.** The loop reads `history --json --after <cursor>`
  (factory-api's `Factory::history_read`) when a cycle it saw running is
  gone, and at least every five minutes. A read that fails, does not read
  or has a refused cursor is said once in the log until history reads
  again, and the limit's events go on meanwhile. Each new
  work line raises `cycle.started` (if not seen), `cycle.parked` (if it
  parked) and `cycle.ended`. A plan line raises nothing yet.
- **The first read.** The first time the loop reads a factory's history
  it reads all of it and keeps the newest cursor. What ended before
  industry watched is not news, so that read raises nothing. Whether the
  first read is done is kept apart from the cursor: a first read that finds
  no line leaves no cursor, and the lines of the next read are news.
- **Once.** The loop keeps a seen set per factory: (name, key). A pair
  seen is dropped. It keeps the newest 512 pairs by `at`. The cursor keeps
  a line from being read twice.
- **The store.** A new `store` empties the seen set, the cursor and the
  running cycles, since a new store numbers its cycles again. The loop asks for
  it before it reads a history and before it raises a start. A factory that
  names none this time, or names one for the first time, has no new store. What
  is raised while it names none stays seen when another one is named then, so a
  start of the new store is raised once.
- **Order.** By `at`, then within a cycle: started, parked, asked, ended.
- **Gaps.** The last part of a history cursor is the line's place in the
  order the store wrote it (`factory_api::cursor_seq`). A number missing between the kept cursor and a
  line read is a line trimmed before industry read it. The loop logs the
  gap and raises nothing for it.
- **The limit is compared.** Industry keeps the last limit it knows: the
  one a read showed or the one it set. A change of whether there is a limit
  (none, unreadable, one), of `cycles`, of `plan` or of `reason` is an
  event. The known states are factory-api's `KnownLimitState`, the list
  the loop's `limit_known` asks too; a limit in a state industry does not
  know is passed over. `until` is not compared, so a renewal is no event, and nor is an
  expiry. `status --json` gives no reason, so a reason is compared only
  when both sides say one. The first limit known raises nothing.
- **How.** factory-api reads history's `how`, with 1.x's `label` and
  `fixer` as `approved` and `millwright`. The payload's `How` has 2.0's
  words only and converts from factory-api's. No event carries it yet
  (below).
- **What it keeps.** The cursor, whether history was read once, the seen set, the running cycles and the
  last limit are kept in `loop.json`, so a restart neither misses the lines
  written meanwhile nor raises an event twice.

### Push equals pull

For each raise point, a test raises the event through a recording
listener, then reads the witness again through the factory API and finds
the same name, key and values (`crates/industry-loop/tests/it/events.rs`).
A cycle's start from status and the start its history line shows are the
same event: same key, same fields.

## What tehas's 2.0 output gave

Vendored at tehas 2a942d131, the factory API prints what the events need,
and industry fills every field tehas's schemas require (wire's
`what_industry_raises_fits_tehas_s_event_schemas`):

- **The cycle id** on `running` and on history's work lines: a cycle is
  keyed on it alone, and a line or running cycle without one raises
  nothing.
- **`store`** in `tehas api --json`: a new store empties the seen set.
- **`running[].how` and `running[].by`**: `cycle.started` carries both,
  from status and from history alike.
- **`end`, `change`, `signalled` and `recorded`** on a work line, which
  `cycle.ended` and `cycle.parked` carry. A parked line whose end does not
  stop for a person raises no `cycle.parked`.
- **The limit's change**: one industry set is keyed on its `set`, the time
  industry ran `tehas limit set`; one a poll sees is keyed on `observed`,
  the poll's time, as tehas's payload says a consumer keys it.

Still to take, each in a pull request of its own:

- **`question.asked`** from `tehas question --json --after <id>` (T11.6,
  feature `questions`). Industry raises none yet.
- **`change.offered`**, which industry does not raise yet.
- **tehas-ports' `Dispatcher::raise_envelope`** (tehas#2945), which takes
  the place of wire's own dispatcher.
- **tehas's own raisers** (T11.8, T11.9, feature `events`) run in the
  factory's process; industry reads the factory API, and its witness stays
  the record it raises from, as tehas's `history` and `question --after`
  are the authoritative record.

## Not yet in industry

- **`change.offered`**, with the T11 fields above.
- **`ticket.acted`, `ticket.closed` and `change.merged`.** Their payloads
  are the ports' types, so they follow I4.
- **Other listeners.** The log and the status listener only.

## The `/obeya` stream

Agreed with Obeya in tehas-obeya#102, for its step O8. In 2.0 the stream
of `/obeya/f/<f>/events` carries the envelope of every event industry
raises about `f`. A page raises each as a `CustomEvent` named
`tehas:<event>` whose `detail` is the envelope, by the rule of tehas's
spec, "The front end".

- **Step 1** (this spec's second pull request): `cycle.started`,
  `cycle.parked`, `cycle.ended`, `factory.limit-changed`, and
  `question.asked` once it is raised.
- **Step 2**, after I4: `ticket.acted`, `ticket.closed`, `change.offered`
  and `change.merged`, with an Obeya issue first.

### How an envelope reaches the workshop

The loop raises in industry-loop's process; the workshop serves the
stream from its container, and reaches the host only through the gate
(`industry millwright-gate` over SSH). The envelopes go the way the
liveness check's alerts already go:

1. The status listener keeps the newest 64 envelopes the loop raised, in
   memory, oldest first (`industry_loop::status::Recent`).
2. The loop writes them in its snapshot, `events` of `status.json`, the
   same turn, after it raised them.
3. `industry status --json`, which the gate's `status --json` prints,
   carries them as `events` (`api/status.schema.json`, `$defs/event`).
4. The workshop reads the status every 30 seconds already
   (`keep_status`). Each read, it takes the envelopes the read before did
   not hold (`wire::status::View::news`, by their id) and hands each to
   the factory's open streams once (`Change::Event`).

Why this way: the loop is the one owner of the events, as of the witness
that decides them; the workshop decides nothing and keeps no witness of
its own, so a key, which for a limit is the time industry saw it, is never
made twice in two ways. No new seam: no new file the workshop reads, no
new gate verb, no network. The cost is the delay: an event reaches the
stream up to one loop turn and one status read after the poll that saw
it, about a minute at most.

### The stream's messages

```
id: <source> <name> <key>
event: <name>
data: <envelope>
```

- `source` is always set, to the factory's name, and the stream of `f`
  carries only envelopes whose `source` is `f`. The stream's access rules
  hold: Obeya's key, the person's session, a factory Obeya is on for, and
  a person who can read the factory's repository.
- The id is the relayed event's identity, (`source`, name, key), as
  tehas's spec writes a stream of many factories.
- **No replay.** `Last-Event-ID` is ignored. A page that reconnects gets
  the queue at once, as before, and only the events raised after; it reads
  the tickets and the ticket again for what it missed. An event raised
  while the workshop was down, or before its first status read, is not
  sent: what was raised before the workshop watched is not news.
- More than 64 events between two status reads would lose the oldest. The
  loop raises a few a turn, so this does not happen in practice; a page
  reads the witnesses again either way.
- The sample is `crates/workshop/tests/samples/obeya/events.envelopes.sse`.
  A test checks each envelope's fields, required fields and fixed values
  against tehas's vendored `api/event-page.schema.json`, and its payload's
  against the vendored schema of its name. It reads no patterns from them:
  it checks the envelope's key and `at`, and the payload's `started`,
  `ended`, `at`, `until` and `set`, by hand.

### Obeya raises only what tehas's page schema takes

Decided with Obeya in tehas-obeya#102 (2026-11-23). tehas's page schema,
`api/event-page.schema.json`, stays strict: it takes no older key, and no
compatibility is added for one. Obeya raises `tehas:<event>` only for an
envelope that validates against it, and maps a kind it does not know to
Other.

As tehas's spec writes that schema, it asks for a cycle id as the key of a
`cycle.*` event and for `cycle`, `how` and `end`, and its `cycle.parked`
has no `started`; a limit's change is keyed on its `set`. Industry's
envelopes before a T11 build of tehas key a cycle `<issue>@<started>`,
leave those fields out, carry `started` on `cycle.parked` for the key, and
key a limit's change on the time industry saw it (above, "What waits for
tehas"). So until the pull request that brings T11's fields (the cycle id,
`how` and `by`, `end`, the limit's `set`), none of industry's envelopes
validate, and Obeya raises none of them. The stream carries them all the
same, so Obeya's client and its tests read the shape now.

## Plugins

Plugin delivery and grants are specified, not delivered, in
`docs/specs/2026-11-24-plugin-delivery.md`, after tehas's events spec. The
grant word is `hook:<when>:<event>`: `hook:after:<event>` for a notify
event, `hook:before:<event>=<policy>` for a gate. Plugins are off in 2.0.0,
and industry delivers no event to a plugin.
