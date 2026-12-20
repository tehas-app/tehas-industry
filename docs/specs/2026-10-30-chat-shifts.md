# Chat shifts

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

The chat's agent works in shifts. At the end of a shift it writes a handover
and a fresh agent takes over. The improve review retires stale lessons, so
what survives a shift stays bounded too. The owner should notice neither.

## Why

The chat runs one pi per factory for days and weeks. Passes run every 10
minutes by default, so tool output and finished work pile up.

pi's compaction keeps the context below the model's window, and it works
under `--no-session`. That was tested on the pinned pi 1.3.0 against a fake
model: threshold and overflow compaction both ran, and the system prompt
survived. It does not solve the problem:

- It starts late. With a 262,144 window the context climbs from about 25k to
  about 245k and back, and each step of a pass sends all of it.
- It summarises the skill away. pi reads `SKILL.md` as a tool result, as pi's
  own docs say, so after a compaction the steps survive only as a summary.
  `system.md` still says the skill is loaded. This has not been seen in
  production.
- Its summary is generic. It knows nothing of "say a thing once" or "since
  your last report".

The owner's concern is clutter over days and weeks, not only the size of one
context. Whatever survives a shift can gather clutter too, so what survives
is bounded as well.

The chat is meant to be autonomous, and speaks only when something is urgent.

## Goals

- A fresh agent every `shift_hours`, or sooner once the context reaches
  `shift_context_tokens`.
- The change is invisible in the chat when it works.
- The fresh agent carries on without repeating what was said or losing what
  was in progress.
- The handover and the fresh agent's starting size stay bounded, and that
  size can be watched over weeks.
- Stale lessons are retired without a person asking.
- Shifts are not specific to the millwright: another long-lived agent can use
  them by giving its own prompts and settings.

## Non-goals

- The concierge, the customer service bot on factory dashboards. It is its own
  project: it runs in industry, is shown at factory level, and knows only that
  factory's project. Its conversations are short and per visitor, so it may
  not need shifts at all.
- Changing what an auto restart gives the new agent. A crash still gets the
  last 30 chat lines. The one addition: a pi that stops before it settles its
  first prompt leaves that prompt for the next pi.
- A handover when the service stops. `industry-chat` has no stop hook, and a
  service start gives the last chat lines as it does today.
- Showing pi's compaction. It comes far above the limit, so a shift is already
  due. Its records stay in the transcript.
- Folding lessons into the skill. That stays in the owner's manual sessions,
  through a reviewed pull request.
- Rotating transcripts. They grow without limit today, and that is a disk
  matter for a separate change.

## Anti-goals

This fails, even if it works technically, if:

- a shift change cuts into a pass or a turn, or loses an administrator's
  message;
- routine shift changes show up in the chat;
- agents change shift over and over because a fresh one starts near the
  limit;
- the handover becomes a growing log copied from shift to shift;
- a failed handover stops the chat. The chat always carries on, with less.

## Decided by the owner

- Shifts with a handover, not timed restarts without one.
- `shift_hours` defaults to 8 and `shift_context_tokens` to 56000, both
  configurable.
- Auto restart stays as crash recovery.

## The design

Everything in this section is the author's call unless listed above, and open
to change in review.

### Settings

In `[chat]` of `industry.toml`, beside `pass_minutes`:

```toml
shift_hours = 8                # optional, default; 1 to 24
shift_context_tokens = 56000   # optional, default; 16000 up
```

They are checked in the settings crate, so `industry settings check` finds a
problem before an upgrade can stop the chat. A value out of range refuses
(AGENTS rule 2). So does a `shift_context_tokens` that is not below
`chat.model`'s `contextWindow` less 16384, pi's default `reserveTokens`: pi
would compact before the shift ever came. A `chat.model` with no
`contextWindow` in `models.json` refuses too, so an upgrade may need that field
added.

So does a `contextWindow` below 49491. That is pi's defaults added up: a
compaction leaves `keepRecentTokens`, 20000, and a summary of up to 0.8 of
`reserveTokens`, 13107, and that must fit under pi's threshold, the window less
16384. Below it compaction frees nothing, and pi sends `max_tokens` of 1 until
the shift ends, with no reply and no note. In real runs on an idle stand-in
factory a window of 32768 and one of 36400 stuck that way, and 49152 compacted
normally. The sum comes from reading pi 1.3.0's code, so a pi upgrade should
check it.

The settings apply to every chat factory. Per-factory overrides are not part
of this change.

These are constants, not settings. Nothing about them needs tuning per install:

| Constant | Value | What it is |
| --- | --- | --- |
| `SHIFT_FLOOR_SECONDS` | 30 minutes | the least a shift runs before the context can end it |
| `SHIFT_SHORT_SECONDS` | 60 minutes | a shift ended by the context under this length counts as short |
| `HANDOVER_SECONDS` | 10 minutes | the longest a hold lasts |
| `HANDOVER_MAX` | 8000 characters | the longest handover kept |
| `STOP_GRACE_SECONDS` | 5 seconds | how long pi gets to exit once its stdin is closed |
| `RESTART_WAIT` | 60 seconds | a stop this soon after a restart waits this long for the next one |

### When a shift ends

A shift is due when either holds:

- it has run `shift_hours`;
- the context has reached `shift_context_tokens` and the shift has run at
  least the floor.

A shift starts at the first tick after a new pi is up. A crash recovery starts
a new shift too, because it is a fresh agent.

The context is read from each assistant `message_end`, by pi's own rule:
`usage.totalTokens`, else the sum of `input`, `output`, `cacheRead` and
`cacheWrite`. A record with `stopReason` `error` or `aborted`, or with a sum of
zero, is skipped and the last reading stands. pi 1.3.0 reports a total of zero
on both a failed reply and a reply from a server that sends no usage, so taking
the latest record as it comes would reset the reading.

Three things could confuse that number. None does:

- A compaction leaves the reading high until the next reply. It is at most
  one reading, and a threshold compaction only comes above the limit, so the
  answer is the same.
- A subagent runs as a child process with its own stdout, so its records never
  reach this stream. Its report reaches the agent's context, which is right.
- Output tokens count towards the total, so the number includes the last
  reply. It is the number pi compacts on.

A shift changes only when the pacer is idle: pi up, not running, no subagent
reports owed. It is checked at every settle as well as on the tick, before what
waited is sent. Otherwise a steady run of events could keep the pacer busy on
every tick, and a busy factory is where the shift matters most. The clock at a
settle is the last tick's.

When the report and the shift are both due, the report goes first. A shift goes
before a pass or a slower job, so that job runs in the fresh agent.

pi's compaction stays on, at its default, as the safety net for one long pass
that runs past the limit.

### The change

The pacer is pure and decides; the keeper carries it out (AGENTS rule 4).

1. The pacer enters the hold and sends `HANDOVER_PROMPT`. The keeper takes that
   turn's reply as the handover, not as chat lines. It adds no `Line` for that
   turn, including no Working line. The whole turn is in the transcript as
   usual.
2. When that turn settles with no reports owed, the pacer ends the hold.
3. The keeper stops pi and starts a new process. To stop it, the keeper closes
   its stdin, waits up to the grace, then kills it. It does not use pi's
   `new_session`: a new process also clears pi-rukas and node's heap, and the
   restart path is already tested.
4. The new pi gets one first prompt: the handover, then the same last chat
   lines an auto restart gets, then any messages held, each under a label of
   its own. This goes the way `Input::Resumed` does.

`stop()` sends SIGKILL today. That skips pi's shutdown, and with it pi-rukas's
`session_shutdown` hook, which kills subagents still running. Shifts would
stop pi several times a day, so a killed pi could leave orphans behind. pi's
docs give closing stdin as the orderly way, and pi 1.3.0 exits at once that
way, during a run too.

Every planned change gives this first prompt, even with no handover to put in
it. It tells the new agent that the last lines have been dealt with and are not
answered again, to give each held message a real answer, and otherwise to reply
`NOTHING_NEW` unless something it read is urgent. That turn is otherwise a
normal one, so an urgent reply is not hidden. Its Working line is the same as
any pass's and says nothing of a shift.

A held message has `HELD_LABEL` before it. Bare text after the last lines reads
as more of the record, and models answered `NOTHING_NEW` to plain statements
there. If the first prompt held messages and settles with no text or with
`NOTHING_NEW`, the keeper asks once more, with the same messages under
`UNANSWERED_PROMPT`. It asks once, so a model that will not answer cannot hold
the chat in a loop. It cannot tell whether a real reply covered each message:
that rests on the prompt. The ask goes before events that waited, and the
messages stay in `unsettled` until it settles. A stop or a shift change before
that hands them to the next agent under their label.

While the hold lasts, the administrator's messages are not steered to the
outgoing agent, whose words on them would be lost. The keeper keeps them in
`unsettled`, where it keeps every message it has handed on, and the pacer sends
nothing. Events and queue notes wait as they do today.

A steer sent before the hold began may still be unread, or may be read in the
handover turn, which shows nothing. So nothing is settled during the hold, and
at the planned stop everything in `unsettled` goes to the new agent. Its stored
lines are left out of the last chat lines, so it reads each message once. A
message may rarely be acted on twice. It is never lost. A planned stop is not a
stop on a message. Nor is a stop of a pi that took nothing since it last
settled: pi acknowledges each prompt and steer it takes, so a pi that dies
before that read none of it. Only a message that two pis stopped on after
taking it is not sent a third time, as today, and the chat says so. Two
messages with the same words count apart, so one stop is a first stop on each.
A pi that keeps dying before it reads is bounded by the five stops.

The prompts tell the agent to start no subagents. If reports are owed at a
settle anyway, the hold goes on until `jobs` reads zero, and the last non-empty
reply of those runs is the handover, except that a `NOTHING_NEW` does not replace
a real one: a later run answers a report, not the handover prompt. None of it
reaches the chat.

The pacer's `last_pass` and `last_report` carry over the change, so the report
keeps its hour and a pass is not run early. A planned change does not touch
`stops`, so it never counts toward the five restarts in an hour.

### What can happen during a hold

| Event | What happens |
| --- | --- |
| The hold reaches `HANDOVER_SECONDS` | The hold ends. The last reply so far is the handover, if there is one. A reply that settled comes first; with none, what the turn still running had said counts, even if it was cut off. pi gets the grace to write its last records, so the whole turn is in the transcript. |
| pi refuses the prompt, or settles with no text | A failed handover. The refused-message note is not shown. |
| The reply is `NOTHING_NEW` | Not a failure: there is nothing to hand over. No note, and the first prompt says so. |
| pi exits | As any exit: a stop counts, the restart note shows, the next agent gets the last chat lines. No shift record. |
| The pacer gives up on that exit | As today. Nothing is left to time out, because a pacer that gave up ignores ticks. |
| A new pi will not start | As any stop: `Down`, a stop counts, and it tries again. A stop within a minute of a restart waits a minute for the next one, so what passes in a moment does not use all five. The handover is kept until a pi takes it. A pi takes it by settling the first prompt, so one that execs and dies leaves it for the next, and a later crash does not give it again. |
| pi refuses the first prompt | No run read it, so nothing in it counts as read, and the handover is kept. A note shows once a shift. The whole prompt goes again on each tick until pi takes it, or pi stops and the next pi gets it. Nothing goes first, and a message typed meanwhile joins it. |
| The service stops | Nothing is kept. The next start is a normal service start, and the stored lines include any message typed. |
| A report falls due | It waits. The new agent writes it after its first prompt settles, from the handover's "since the last report". |
| Events arrive | They wait, and go to the new agent after its first prompt. |

### The handover

`HANDOVER_PROMPT` asks for what the memory and GitHub do not already hold:

- what is in progress, what the agent is waiting for, and what it meant to do
  next;
- what the administrator has been told or asked and has not answered, so it
  is not said again;
- what the administrator told the agent to do or not to do that still holds;
- what happened since the last hourly report.

The owner's own handovers show the two additions are needed. They hold
deferred work ("Still to file") and live orders ("ask before resuming
takeovers"), and neither would survive 30 chat lines.

It asks the agent to write from the state of things now, not from the handover
it was given, to leave out anything finished, and to put what matters most
first. It tells the agent to record anything lasting in the memory first, and
that its reply is read only by the next agent, so the rules on how to talk do
not apply. Lasting facts in the handover are a mistake: they belong in the
memory.

The handover is cut at `HANDOVER_MAX`, on a character boundary. The prompt
states the cap. The owner's notes are 8.4k to 9.7k characters, and setup that
the system prompt, skill and settings cover here is 3.2k to 4k of that. Their
state and waiting lists are 2.5k at most. So 8000 is a ceiling that a good
handover does not reach, about 2k tokens at worst.

### When a handover fails

A handover fails when the turn gives no text, or when the hold times out with
no reply so far. The first prompt then holds the last chat lines alone, and the
chat gets one note: "Millwright changed shift without a handover."

### Shifts that come too soon

A fresh agent may start close to the limit, because the system prompt, the
skill and what it reads on a first pass all count. The first estimate from the
files alone was 15k to 30k. That was far too low. In real runs `start_size` was
29378 to 67650 across 10 runs, about 42k at the median, and in 4 of them the
peak passed 56000 within the first shift. So at the default limit there may be
no room at all, a single pass can reach it, and a change every 30 minutes with
the note below could be the normal case.

Those numbers came from an idle stand-in factory with a puzzling queue, which
likely made the agent read more than it would on a real one, so they need
measuring on a real factory. The default stays 56000 until the owner decides;
the `start_size` of a real factory's records is what to decide from.

The floor limits the rate to two changes an hour. It does not cure the cause,
and that is deliberate. A rule based on growth since the start has no limit on
the rate. A floor that doubles after each short shift would let the context run
far past the limit in a busy spell, which is what the owner set out to stop. The
cure is a higher limit, and that is a setting.

So the owner is told. When three shifts in a row end by the context in under
`SHIFT_SHORT_SECONDS`, the chat gets one note, once per service run: "Shifts are
ending early. The context limit may be too low." The shifts carry on.

### Watching for growth

Each planned change appends one JSON record to
`<state>/shifts/<factory>.jsonl`, mode 600:

```json
{"ended": 1793281522, "minutes": 480, "why": "hours", "peak": 54210,
 "start_size": 19450, "first_size": 15200,
 "first_tools": [{"tool": "bash", "head": "factory status --json", "bytes": 41000}],
 "handover": "...", "skills": "0123...cdef"}
```

`skills` is the commit in `~/.pi/agent/skills/COMMIT` when this pi started, or
`null` when no full commit is there. `chat.db` holds the same in `shifts`, one row
per pi, so a crash shows as a row with no `ended`, and `skill_reads` counts each
skill file a shift opened with pi's read tool. A file read through the shell does
not count. See `2026-11-01-skills-evolve.md`.

`why` is `hours`, `context`, or `login` when pi was started before the App's
login was read: that shift ends once pi is idle, and the next pi is told it. `handover` is the text kept, or `null` when there
was none, with the secrets the chat knows taken out before it is cut to its
limit, so the next pi gets no secret from it either. `peak` is the highest reading of the shift. A `peak` of 0 means the
model sends no usage, so only the hours can end a shift.

`start_size` is the reading when that agent's first pass settles, not its first
run: the first run is only the handover, and the pass is what reads the skill
and the memory. It is `null` if no pass ran. A rising `start_size` over the
weeks means something persistent is growing. It is a file to read for now, not
shown on the page. A failure to write it goes to stderr and changes nothing
else.

`first_size` is the reading when the new agent's first prompt settles, before
any pass: what the handover and the last lines cost. It is `null` when the agent
got no first prompt. `start_size` less `first_size` is what the first pass read.
`first_tools` names the largest tool results from the agent's start until its
first pass settled (the whole shift if none did), largest first, at most five:
pi's tool name, the start of the command or the path read (80 characters at
most, a command's leading `cd <dir> &&` left out, as every script runs from the
skill's folder), and the bytes of text that reached the context. Together they say what
to cut from the first pass.

This one file replaces a directory of handovers and a limit on it. The handover
is small, and it is in the transcript anyway.

### The prompts

Prompts live in a `Shift` value handed to `Session::start`: the handover prompt,
the first prompt, and the two numbers from the settings. The keeper and the
pacer know nothing of the millwright. There is one such value today, and no
trait or role system is built for a second one.

`system.md` gains two lines: if you no longer hold the skill's steps, read the
skill again before a pass; and a message that begins with a handover is from
your predecessor. The opening line "The millwright skill is loaded" is reworded
to match.

### Stale lessons

The improve review runs on its own clock (`MW_IMPROVE_HOURS`, 3 by default) and
already retires lessons. It gains one step in its "In the chat" section. Nothing
in the keeper or the pacer changes, and no setting is added.

The step runs `mw-mem lesson stale 14`. For each lesson listed:

- Retire it only when it can name the evidence that its cause is gone: a fix
  merged, a version moved on. That is `mw-mem lesson set <id> retired`, then
  `mw-mem act 0 lesson-retired "#<id>: <the evidence>"`.
- Otherwise `mw-mem lesson keep <id>`. When unsure, keep.

It does not delete, and does not edit the skill. What it retires goes in the
next hourly report, as any change does.

`lesson stale <days>` is new in `scripts/mw-mem`: lessons with `scope =
'factory'` of the current factory only, never global, industry or trait ones,
so one factory cannot retire a lesson another relies on. It lists those not
retired, with `last_seen` and the new `reviewed_at` both older than that many
days, oldest first, at most 20. `lesson keep <id>` sets `reviewed_at`, a new
column added the way `mw-mem` brings older memories up to date, so undecided
lessons do not block younger ones, and refuses a lesson of another factory.
Adopted lessons are included: one is already in the skill, so retiring it takes
it out of recall and loses nothing.

This is safe to leave unattended. `references/learning.md` already lets every
pass retire a lesson, so no new authority is given. A retired lesson stays in
the memory, and `lesson set <id> candidate` brings it back. The worst case is a
lesson missing from recall until it is learned again, and the action log says
which and why. After the first run the 14-day filter leaves little to read, so
running it with each review costs almost nothing.

## Constraints

- AGENTS rule 4: the pacer stays pure and tested without a clock or files.
  `Input::Tick` already gives it the time.
- AGENTS rule 3 and the idle rule: no shift change stops a run.
- AGENTS rule 2: bad settings refuse before anything starts.
- The system prompt's rules hold in every shift. They are not in the handover.
- The chat's container pins pi 1.3.0. The records used here were confirmed
  against 1.3.0, and pi-rukas's child processes and shutdown hook against the
  pinned commit. A pi upgrade should repeat the check in "Left to the builder".
- `scripts/verify.sh` must pass. `skills/millwright/scripts/test.sh` covers
  `mw-mem`.

## Tests

- Pacer: each trigger; waits while running or owing reports; report before
  shift before pass; the floor holds the context trigger but not the hours one;
  a shift due at a settle goes before what waited; the timeout; a change adds no
  stop; an exit during the hold; the clocks carry over; `start_size`; the short
  shifts' note, once; the wait after a stop soon after a restart; the labels.
- `rpc`: the reading, with zero, error and aborted records skipped, and the sum
  when `totalTokens` is absent.
- Session, with `fake-pi`: a whole change with no line in the store; the
  handover reaches the new pi's first prompt; an empty reply, a refusal, an exit
  and a timeout; `NOTHING_NEW` gives no note; a message typed in the hold
  reaches the new agent once, under its label, and is asked about once more
  after a quiet reply, before what waited; such a message survives a stop or a
  shift change before the ask has settled; two messages with the same words on
  one stop both reach the next pi; a steer unread at the planned stop reaches
  the new agent;
  a new pi that dies at its start leaves the handover and the messages for the
  next; pi is stopped through its stdin, and killed if it does not go; the
  record is written with mode 600.
- Settings: each range, the limit against the model's window, a missing
  `contextWindow`, a window pi cannot compact in.
- `mw-mem lesson stale` and `lesson keep`: other scopes left out, age, retired
  left out, the cap, a kept lesson not listed again until it ages, an older
  memory migrated.

## Left to the builder

- The exact wording of the prompts, within what is said above.
- The names of the pacer's new states and inputs.
- How a pi upgrade repeats the 1.3.0 check: a fake model and an isolated
  `PI_CODING_AGENT_DIR`, as the check that produced this design did.
