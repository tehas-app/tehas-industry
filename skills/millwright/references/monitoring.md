# Watching a factory between passes

`scripts/factory follow` prints one line per event the adapter thinks a
person would act on, until the stream ends. It only reads.

## In the chat

Do not run it. The chat reads the factory's events itself and brings each one
to you as a message, and a watch left in the background outlives you at every
shift change. With `MW_WATCHED` set, as the chat sets it, `factory follow`
exits 69. The table below still says what to do with an event.

## Running it

Any harness but the chat: start it in the background and read its output
between passes.

- With a monitor tool that turns each line into a notification: run
  `MW_FACTORY=<f> skills/millwright/scripts/factory follow` with the longest
  timeout allowed and restart it on expiry.
- Without one: `nohup env MW_FACTORY=<f> .../factory follow >> ~/.local/state/millwright/<f>.events 2>&1 &`
  and read new lines each pass.

The tehas adapter's `follow` keeps the time of the last line it printed in
`<config dir>/<factory>.follow`, and a new watch replays what the logs gained
since then, so a restart after a watch expires loses nothing.

The stream ends when the connection drops. "the event stream ended" on
standard error is that, not an event: restart it.

## What to do with an event

| Event | Means | Do |
| --- | --- | --- |
| A run started | A slot was taken | Nothing; check the line next pass |
| A run ended with a pull request | Work is in review | Leave the case open: an open pull request is "in review", not an outcome. The `pr=` of a `status=handoff` end line is an open pull request too, not a merge. Close it as `shipped` only when `gh pr view <n> --json state,mergedAt` says it merged; where that read did not answer, say the merge was not read and do not name the outcome either way |
| A run ended without one (a park) | It needs you | Unstick it now, not at the next pass |
| A conflict count above the usual | A merge left open work behind | Check that industry asked for each refresh and the factory took it; report one it declined |
| A refresh declined, with a reason | Refresh will not fix that one | Report the reason once; industry asks again when the head or labels change, and every 10 minutes |
| One ERROR from a remote call | Usually a passing blip | Note it; report if it repeats on consecutive polls |
| The scheduler failing on every poll | The factory is down | "When the factory is down" in SKILL.md |

Report a repeating event once, then only when it changes. The tehas
adapter's `follow` prints a repeated line once per stream (a restart prints
it again), except `ERROR` and `failed` lines, which it always prints. The watch exists
so a stop or an outage is seen in minutes, not so every poll reaches a
person.

## Noise to filter

Each adapter filters its own routine lines (the tehas adapter drops the
"lane keeps 1" line every poll prints). When an event turns out to be noise
twice, filter it in the adapter's `follow` and say why in a comment.
