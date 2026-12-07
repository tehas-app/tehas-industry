# A live line of tokens per second

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Date: 2026-11-03. Builds on `2026-11-01-token-dashboard.md`.

## What the owner asked for

The Token use panel shows three things on one row: requests in flight,
tokens per second over the last 5 minutes, and tokens per minute over the last
5 minutes. Tokens per second is a line with one point a second, and it moves
every second.

Today tokens per second is a bar chart of six minutes under the row, drawn
from `usage --json`, which foreman reads every 30 seconds. A record is counted
in the minute its answer ended, so a long answer is one tall bar. Neither a
30-second read nor a minute bucket can give a point a second.

## The path

```
gateway ──── live.json, every 1 s: in flight, and the last 300 seconds
                 │
gate: `live --json`   reads live.json once a second and prints it as a line,
                 │    for as long as the reader stays, at most an hour
foreman ──── one SSH stream, kept open, the last line kept
                 │
landing page ─ GET live, an event stream: the block of tokens per second
               each time a line comes
```

`usage --json` and the 30-second redraw of the panel stay as they are.

### Gateway: the last 300 seconds

When an answer ends with counted usage, its output tokens are spread evenly over the seconds from its headers (`time`) to its end (`ended`):
each second gets its share of the time, and the rounding goes to the last
second so the sum is the record's. An answer shorter than a millisecond lands
in its end second. Only the last 300 whole seconds are kept, in memory, by
caller, project, pool and model, as in flight is.

Output only, since 0.8.6. Each request sends its whole context again, and
nearly all of it is read from the cache: on one host, 5 minutes held 44.9M
input tokens, 98.6% cached, and 55k output. Counting input buried what the
models made under what they were sent.

A long answer adds to seconds already drawn when it ends, so the last tens of
seconds of the line rise as answers finish. That is the price of a line that
shows when the tokens were made rather than when they were counted.

`live.json` is written every second, not 5, and gains `seconds`:

```json
{"at":"2026-11-03T12:00:05Z","in_flight":[],
 "seconds":{"end":"2026-11-03T12:00:04Z",
  "rows":[{"caller":"acme-web","pool":"main","model":"m","tokens":[0,0,812,...]}]}}
```

`end` is the last whole second. Each `tokens` has 300 numbers, the last for
`end`. A row with no tokens in any of them is left out.

It also carries how the records writer is doing (issue #1257):
`"records":{"written":"2026-11-03T12:00:04Z","lost":0}` while records are
written, and `failing`, `since`, `held` and `lost` while they are not. A
record that cannot be written is held, up to 1024 of them, and tried again
with the next record or every 5 seconds, so a failure clears once its cause
does, even with no traffic; past that bound the oldest is lost. The loop's
token budgets hold while `records` says `failing`, and while `live.json` is
more than 30 seconds from its clock: a gateway that cannot write beside its
records, as on a full disk, cannot write this file either.

Records held or lost leave a gap (issue #2170). The first record held
opens it, from the failure's `since`, and the line is written then, so a
gateway that stops or crashes with records held leaves the gap open. The
write of the last record held closes it, with the records lost past the
bound. A gap closed with none lost holds nothing: every record was written
in the end. Each event is a line of `gaps.jsonl` beside the records,
written whole in one write and synced. Every read and append holds the
lock file `gaps.jsonl.lock` beside it (0600), shared to read and alone to
append. Only the gateway makes the lock file; every other reader opens it
read only and never makes it: with no lock file there is nothing to hold,
and the file reads and writes as it stands, so none, root among them,
leaves one the gateway cannot open. The loop and `usage reconcile` try it for at most 2 seconds
(`LOCK_WAIT`); the gateway, whose writer runs among its requests, tries it
once and tries again at its next tend, every 5 seconds. A lock not won is
a failure, never a wait without end. The gateway makes both files before it
listens and does not start when it cannot (exit 78), so a gap only
appends. A line cut off, as by a crash mid-write, is ended before the next
line, and does not read. The gateway reads the file when it starts, and
closes a gap left open with `"stopped":true` (and, while it runs, any gap
open in the file that it did not open itself, as a person's mend): what it lost after its last
line is not known, so it waits for a person whatever its `lost`. A file
that does not read there, or whose lock is not won, is said, and read
again each 5 seconds until it does; nothing is appended to it meanwhile.
One that stops reading later is said too, when that begins or changes and
each 10 minutes while it lasts, and the gaps known are kept. A line the
gateway cannot append, for the disk or the lock, waits in memory and in
`live.json` and is written later; a gateway stopped before then loses it.
The loop holds the budgets for that time in its own state until it sees
the gap in the file, or a person reconciles it (issue #2211). `records` carries every gap waiting to be
reconciled as `"gaps":[{"from":...,"to":...,"lost":n}]`, with no `to`
while it is open and `"stopped":true` for one a stop left open; `failing`,
`held` and `lost` keep their meaning and clear when writing works again.
`records` also says when this gateway's writer started (`started`) and,
while any wait, how many lines of `gaps.jsonl` it has noted and not yet
written (`unsaved`). An older gateway writes neither. The loop reads them
to tell a gateway that wrote every gap line from one that started since
(issue #2211).

A gap that reaches into the period a budget is read for holds it, the day
budgets of the month too, until a person reconciles it with `industry usage
reconcile --from <time> --tokens <n>`. That appends a line naming the gap,
the tokens, who ran it and when. It holds the file's lock from its read to
its append, so of two at once the second finds the gap reconciled; a
lock not won within the bound exits 1. Two
gaps may begin in the same second, as across a restart: both are kept, and
`--from` names the oldest of them still waiting, so each is reconciled in
turn. The gateway reads the file again each 5 seconds while a gap waits,
under traffic too, and lets a reconciled gap go from `live.json` then. The
loop reads the gaps waiting from `gaps.jsonl` itself as well as from
`live.json`, so a missing or old `live.json` hides none, and a
`gaps.jsonl` that does not read, or whose lock is not won, holds every
budget as a gap would, until it reads. The reconciled tokens count against every budget, on the day the gap
began, or on the month's first day for a gap that began before the month.
A gap that ended before the period holds nothing.

### Gate: `live --json`

A new exact request. It prints one JSON line a second, flushed, until its
output closes or an hour has passed, so a reader that went away without
closing cannot keep it running. Each line:

```json
{"at":"2026-11-03T12:00:05Z","live_at":"2026-11-03T12:00:05Z",
 "seconds":{"end":"2026-11-03T12:00:04Z",
  "rows":[{"factory":"acme-web","person":"-","pool":"main","model":"m","tokens":[...]}]}}
```

`seconds` is null when `live.json` is missing, does not read, has no
`seconds` (an older gateway), or is more than 30 seconds from the gate's clock,
as for `in_flight`. Caller and project become factory and person as in
`usage --json`.

### Foreman

`keep_live` holds one `live --json` stream open and keeps the last line read.
When the stream ends or fails it waits 5 seconds and opens another. A gate
that refuses the verb (exit 77, an older gate) is asked again after 10
minutes, so the log does not fill. A stream with no line for 20 seconds is
closed and opened again. A line older than 30 seconds by foreman's clock is
not drawn.

`GET live` beside the page, on the landing page and on a factory's page, is an
event stream. It sends `event: second` with `{"html": "..."}`, the block of
tokens per second drawn by the server, at once and each time a line comes,
narrowed to the factory on a factory's page. A page that has not taken the
last one yet skips a second rather than queueing them. With no line for 15
seconds it sends a comment, so a proxy does not close a quiet stream. The page
swaps the block, apart from the 30-second redraw of the rest of the panel, and
the browser reconnects on its own when the stream drops. With no script, the
block shows as it was when the page was drawn.

### The row

Since 0.8.7: Requests in flight in the left third, and the graph in the
right two thirds. The graph has two figures beside the line, each with a
small `t/s`: the rate now, big, moving every second, with how many requests
are in flight under it, and the 5-minute average, lighter grey, which the
page moves only every 10 seconds so it does not read as noise. The rate now
is the in-flight estimate below, added up over the models. The gate's
`live --json` line carries `in_flight` too, as `usage --json` does, so the
count, the rates and the rate now move every second; with an older gate they
move with the 30-second answer. The live stream's event carries both blocks,
`{"flight": "...", "html": "..."}`. The 60 minutes are a slim row of their
own under the two. The list below is how 0.8.6 drew the same figures.

Three blocks on one row, one column at phone width (0.8.6):

1. **Requests in flight**: the count, and by model the count and about how
   many output tokens a second they make, `≈ 116 tok/s`, on the model's row:
   its requests in flight times its mean speed a request over the last 5
   minutes, or else 24 hours. An estimate, because the line's last seconds
   are short while answers still stream. A model with no known speed has no
   rate, not a 0.
2. **Output tokens per second, 5-minute average**: the mean over the 300
   seconds as the figure, the line under it with the peak named, and the
   split by model. With no fresh seconds (an older gateway or gate, or a
   stream that stopped) the mean comes from `usage --json`'s last five
   minutes of output, and the block says there is no line.
3. **Tokens, last 60 minutes**: input and output in the last 60 whole
   minutes, by model, with the share of input from the cache, the mean speed
   of a request and the requests of unknown usage. The minute in progress is
   left out, so the total moves once a minute. `usage --json` gains
   `last_60m` for it, narrowed per factory like `last_5m`; with an older gate
   the block says it needs a newer one.

The bar chart of minutes under the row goes. The line is the total of all
models, so it reads at a glance; the split names the models.

## Left out

- Tabs by factory on the landing page's panel: a separate change.
- Counting tokens while an answer streams: the gateway reads usage only at
  the end.
