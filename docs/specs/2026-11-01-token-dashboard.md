# Token use on the landing page

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

2026-11-01. Status: built (#242, epic #240), and shipped in industry 0.6.0.

## Why

The owner wants to look at industry's landing page and see how busy the model
servers are right now, and how many tokens have gone through over the last 24
hours and 30 days, as a graph split by model. The gateway already counts this
per request, but only `industry status --records` shows it, as a table, for
the current day and hour.

This is the private page the industry spec names ("Counting": totals "on a
private page of industry's own"). The landing page has no login. The tailnet is
what keeps it private, and token use by factory is fine to show there.

## Goals

- **Busy now:** requests in flight, by model, and tokens per minute over the
  last five minutes.
- **24 hours:** a graph with one bar per hour, stacked by model.
- **30 days:** a graph with one bar per day, stacked by model.
- **Ready to split by factory:** every number is kept and carried by factory,
  pool and model at every step, from the database to the page's JSON. The first
  page shows the split by model only. A view by factory later needs a change
  to the page and to nothing behind it.
- **Long-term totals:** daily totals are kept for ever in a database, not just
  the 30 days the graph shows.

## Non-goals

- **Power.** It comes from viiwork's `/v1/cluster`, not from the gateway, and
  is the next piece of work. So is viiwork's own busy-slot count.
- A view by factory on the page, for now.
- Budgets or limits on tokens (industry spec, "Limits, later").
- Counting traffic that does not pass through the gateway. A factory with its
  own `models.json` pointing straight at a server is not counted, and the page
  says only "through the gateway".

## Anti-goals

These make it a failure even if the graph looks right:

- The gateway forwards differently, or a request is slowed or fails, because of
  anything here. Everything in `What it must not change` in the industry spec
  stands.
- A request whose usage could not be read counts as zero. Unknown stays apart.
- Stale numbers read as fresh, or a broken read reads as an idle mesh.
- A usage failure takes the factories panel down with it.
- A prompt or an answer reaches a file or the page. Counts only.

## How it works

```
gateway ── records.jsonl (as today)
   └────── live.json (in flight, every 1 s; see 2026-11-03-live-token-line.md)
                 │
gate: `usage --json`  reads both, keeps usage.db, prints the totals
                 │  every 30 s
industry-chat ── keeps the last answer and when it was read
                 │
landing page ─── GET /usage.json, redrawn without a reload
```

### Gateway: what is in flight

The gateway counts its open requests in memory, by caller, pool and model. A
request is open from when its caller is known until its answer ends or breaks
off, the same moment its record is sent (`Metered`'s drop, and the failure
paths that call `Proxy::record`). `/v1/cluster` reads are not counted, as they
are not recorded.

Every second (5 before `2026-11-03-live-token-line.md`) it writes `live.json` beside the records file, to a temporary
file and then a rename, so a reader never sees half of one:

```json
{"at":"2026-11-01T12:00:05Z","in_flight":[{"caller":"acme-web","pool":"main","model":"m","requests":3}]}
```

A write that fails is reported on standard error and changes nothing else.
Writing runs on its own task, so it cannot delay a request.

The path comes from the records path. There is no new setting.

### Gate: the `usage --json` verb

A new exact request beside `status --json`. It is separate from `status` so
that a problem with the records cannot touch the factories panel, and the
existing contract of `status --json` does not change.

The records file grows with every request, so reading all of it every 30
seconds gets slower for ever. The gate keeps the
totals in a SQLite database, `usage.db`, in the gateway's state directory, using
`rusqlite` as the chat and millwright do. It is the long-term home of the
totals: the graphs read it today, and a later view of months or years, or by
factory, reads the same tables. The records file stays the source it is built
from.

```sql
CREATE TABLE totals (
  span TEXT NOT NULL,     -- minute, hour or day, all UTC
  at TEXT NOT NULL,       -- 2026-11-01T12:05, 2026-11-01T12 or 2026-11-01
  factory TEXT NOT NULL,  -- the caller: a factory, or millwright
  pool TEXT NOT NULL,
  model TEXT NOT NULL,    -- "-" when the record has none, as in usage::Group
  requests INTEGER NOT NULL,
  unknown INTEGER NOT NULL,
  input INTEGER NOT NULL,
  output INTEGER NOT NULL,
  cached INTEGER NOT NULL,
  timed INTEGER NOT NULL DEFAULT 0,     -- requests with a speed
  rate_sum INTEGER NOT NULL DEFAULT 0,  -- their speeds added up
  PRIMARY KEY (span, at, factory, pool, model)
);
CREATE TABLE kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

A request's speed is its output tokens per second from the answer's headers
(`time`) to its end (`ended`), in thousandths so it stays an integer. Only a
streamed, counted answer with output and an end after its headers has one: a
whole answer's headers come with its end. The rows keep the sum and the count,
not a quotient, so the page can show the mean of requests, where tokens over
the hour would let one long request stand for many. Moving a database to
version 3 keeps every total and leaves the rows already there with no speed.

`kv` holds how many bytes of the records file have been read, how many lines
did not read and what the first said. The schema has a version in
`PRAGMA user_version`, so a later change can migrate it.

**What is kept:** minutes for a day, hours for 400 days, and days for ever.

Each call reads only the new bytes and only whole lines, so a line the gateway
is still writing waits for the next call. The new rows and the new offset go in
one immediate transaction, so a record is counted once, even if two calls run
at once or one dies halfway. A call waits up to 15 seconds for another to
commit, and a caller that calls again at once leaves the lock free for a moment
first, so a waiting call takes its turn rather than waiting out the 15 seconds
behind a loop. The database uses WAL, as the chat's does.

**Catching up.** The first read of a large file, or a rebuild, could outlast the
chat's 20-second timeout, and a killed read that saved nothing would start again
for ever. So each call reads at most 32 MiB, commits it, and answers. The answer
carries `behind_bytes`, what is left to read, and the page says the totals are
incomplete until it is 0.

**Rotation.** Past 64 MiB the gateway renames `records.jsonl` to
`records-<UTC stamp>.jsonl`, stamped to the millisecond, and starts a new one.
It writes only whole lines, so no line is split. `kv` keeps the first 64 bytes
of the file the offset is in, which a rename keeps. Every record starts with
its own time to the nanosecond, so two files never start alike; an inode would
not do, as a file system can give a new file the inode of one just removed.
When `records.jsonl` starts otherwise, the gate finds the rotated file that
starts with the stored bytes, reads it to its end, and goes on with the next
rotated file by name, then `records.jsonl`. So
any number of rotations between two reads skip nothing. `behind_bytes` counts
the files after the one being read. Bytes left at the end of a rotated file are
a line the gateway never finished, counted as one that did not read. Nothing
deletes a rotated file; once the gate has read past it, the owner can compress
or delete it, but `usage.db` can then only be rebuilt from what is left.

**Which time counts.** A record's `time` is when the answer's headers arrived,
and the record is written when the answer ends. Bucketing on `time` would file a
long stream under its start, too late for the last five minutes. The gateway
therefore adds an optional `ended` to a record, the moment the answer ended or
broke off, and the totals are bucketed on `ended`, or on `time` for a line
without one. This changes what a record holds, not what is forwarded. `time`
keeps its meaning, and `industry status` keeps using it.

**Where the records are.** The gate takes the path from `[gateway] records`, or
else uses `gateway/records.jsonl` under industry's state directory, the path the
gateway's unit names.
No `[gateway]`, a state directory for the gateway that is missing, or a database
that does not open is a failure: exit 78, nothing printed. Only a state directory
that exists with no records file in it is the empty answer of a gateway that has
written nothing yet. So a broken setup can never read as an idle mesh.

The gateway's `--records` flag wins over `[gateway] records`, so the two can
differ on a host `init` made. If both files exist and are not the same file, the
gate exits 78 rather than read the one the gateway does not write.

If the records file is shorter than the offset, or the file being read is gone
before it was read to its end and no rotated file starts as it did, it was
replaced, and adding to the totals could count the same requests twice or lose
them. The gate keeps the totals, adds nothing and reports it in `first_error`.
That state is stored, so it holds even if the new file later grows past the
offset. The owner decides: delete `usage.db` and it is rebuilt from the files
there are. The same goes for
a database that does not open. The gate never deletes it on its own, since it
can hold days the records file no longer does.

The gate runs as `industry`, which owns the gateway's state directory, so no
permissions change.

Turning a record into the rows it adds to and building the answer from rows are
pure functions with their own tests, in `crates/industry/src/usage.rs` beside
the totals that are there. They take the clock as an argument. The database
code is a thin layer around them.

A caller is a factory or millwright. Millwright's tokens are kept as its own
row and shown in the graph with the rest of the traffic for their model.

The answer, printed as JSON:

```json
{
  "at": "2026-11-01T12:00:07Z",
  "live_at": "2026-11-01T12:00:05Z",
  "behind_bytes": 0,
  "in_flight": [{"factory": "acme-web", "pool": "main", "model": "m", "requests": 3}],
  "last_5m": [{"factory": "acme-web", "pool": "main", "model": "m", "requests": 9, "unknown": 0, "input": 1200, "output": 300, "cached": 800, "timed": 8, "rate_sum": 360000}],
  "minutes": [{"at": "2026-11-01T11:58", "factory": "acme-web", "pool": "main", "model": "m", "requests": 9, "unknown": 0, "input": 1200, "output": 300, "cached": 800}],
  "hours": [{"at": "2026-11-01T11", "factory": "acme-web", "pool": "main", "model": "m", "requests": 9, "unknown": 0, "input": 1200, "output": 300, "cached": 800}],
  "days": [{"at": "2026-11-01", "factory": "acme-web", "pool": "main", "model": "m", "requests": 9, "unknown": 0, "input": 1200, "output": 300, "cached": 800}],
  "unreadable": 0,
  "first_error": null
}
```

`hours` covers the last 24 hours, including the one in progress. `days` covers
the last 30 UTC days, including today. A bucket with nothing in it is left out.
`in_flight` is null, not empty, when it is not known: there is no `live.json`,
it does not read, or `at` minus `live_at` is more than 30 seconds. The gate
decides this, in its own frame, so the page cannot flicker with the poll. An
in-flight number can be about a minute old, which the page's age shows.
`last_5m` is the last five whole minutes plus the one in progress, added up.
`last_60m` (0.8.6) is the last 60 whole minutes, leaving out the one in
progress, added up the same way. `minutes` is the rows of `last_5m` one by
one.

### Chat

`keep_usage` runs beside `keep_status`, on the same 30 seconds, asks the gate
for `usage --json`, and keeps the last answer with the time it was read. A
failed read keeps the last answer. `GET /usage.json` on the landing site answers
with it, with `age_seconds` added: how long ago the chat read it, by the server's
clock, so a wrong clock in the browser changes nothing. The page shows that age.
The answer also carries `panel`, the panel's HTML drawn by the server, which the
script swaps in, so one place in Rust adds up, words the states and escapes.

What `/usage.json` answers is narrowed (#1132, before rc.1). It needs a live
session of the landing site, as every route there does: without one it is
401. Its fields are `at`, `live_at`, `behind_bytes` and `unreadable` of the
gate's answer, `age_seconds` and `panel`. It carries none of the gate's rows
(`in_flight`, `last_5m`, `last_60m`, `minutes`, `hours`, `days`,
`by_issue`) and no `first_error`: the rows name every factory and each person
whose local work went through the gateway, and the error is text from the
records. A program that needs the rows reads them on the host with
`industry status --records` or the gate's `usage --json`, as the operator.
A factory's `/factory/<name>/usage.json` already answers the panel alone.

`crates/chat/src/pages.rs` renders the panel in the first page, so it shows
with no script. The page then polls `/usage.json` every 30 seconds and redraws.
The drawing is inline SVG, with no library.

### The panel

Above the factories, on the landing page:

- **Now:** requests in flight and tokens per minute, each with its model split.
  Under the requests in flight, about how many tokens a second they make: each
  model's requests times its mean speed a request, from the last five minutes
  or else the last 24 hours, and nothing when no model in flight has a speed.
- **Last minutes:** tokens per second in each of the last five whole minutes
  and the one in progress, stacked by model, from the answer's `minutes`. A
  minute's tokens are over its 60 seconds, or the seconds the one in progress
  has run. Tokens count when an answer ended, so this is a meter, not a
  measure. An older gate sends no `minutes`, and then there is no chart.
- **Graph:** a 24 hours / 30 days switch over stacked bars. The height is
  tokens, input plus output, with `cached` shown as part of input and not added
  again. Times are UTC and the page says so. A bar's detail shows its input,
  output, cached and requests by model.
- **Cache and speed:** the share of input that came from the cache, and the
  mean output speed of a streamed request, beside each span's total and under
  the last five minutes. Each span has a table by model: requests, input and
  output a request, cache hits and tokens per second a request. An average a
  request leaves out the requests whose usage is unknown. With no timed
  request, as from an older gate, no speed is shown.
- **No zeros:** an entry with no tokens is shown nowhere: not as a bar, a
  legend entry, a line of a bar's detail, a table row or a model in a split.
  Its requests are still in the span's total and its unknown ones in the note.
- **Unknown:** the number of requests whose usage could not be read in the span
  shown, beside the total, when it is not zero.

The six biggest models in the span get their own colour and the rest are
`other`. A model's colour stays the same across the switch and across redraws,
so the six colours are shared by all spans and kept in the chat's store. With
more than six models in total, a model can be `other` even in its span's top six.

How it reads when something is wrong:

| State | The page says |
| --- | --- |
| No answer yet | Token use has not been read yet. |
| The gate cannot answer or refuses | Token use is not available. |
| `age_seconds` over 120 | The last numbers, marked with their age. |
| `in_flight` null | In flight: not known. Never 0. |
| `behind_bytes` over 0 | The numbers, marked: still catching up, incomplete. |
| Lines that did not read | The count and `first_error`, escaped. |
| Less than the span of history | The bars there are; empty ones stay empty. |

Model and factory names come from the records file and are escaped wherever
they reach the page.

## Delivery

Three pull requests, each from `origin/main`, with tests first and none stacked
on another: the gateway's in-flight file; the record's `ended`, `usage.db` and
the gate's verb; the chat and the panel. They meet only at the file and JSON
shapes in this document. The verb reaches the host with a release: `sudo
industry upgrade`. A chat that is newer
than its gate has `usage --json` refused, and the page says token use is not
available. Docs to update: `deploy/README.md` (`live.json` and `usage.db` in the
gateway's state directory), the chat spec's list of what the gate allows.

## Left to the builder

- Where the 5-second writer and the in-flight map live in the gateway.
- The exact colours, using the page's `theme.css` tokens, and the layout at
  phone width.
