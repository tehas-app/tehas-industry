# Achievements

Withdrawn by the owner's decision of 2026-12-20. The panel was removed in 2.3
(tehas-app/tehas-industry#3128). Nothing below is built any more; it stays as
the record.

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

Date: 2026-11-03. A new panel on foreman's landing page, beside Token use and
millwright's activity.

## What the owner asked for

A panel, Achievements, that shows what the factories finished in the last 7
days: the epics and the single tickets, side by side. It has the same tabs as
millwright's activity panel: All, then one per factory (today tehas-industry,
tehas-lab and tehas-tehas). Each finished piece of work is a card, four on a
row, with its title, a short description, the active hours worked on it, its
throughput, its success rate with a gold, silver or bronze mark, and its total
tokens when they are recorded.

## What counts

The window is the 7 days up to the moment the panel is drawn, by the time an
issue was closed.

- **Work time** is at least one cycle (a history line of a cycle kind) for
  the issue that ended in the window with seconds above 0. Planning turns
  alone are not work time. Only issues with work time are credited to the
  factory: an issue closed by a person, another session or a merge outside the
  factory has no cycle behind it, and is no card.
- **An epic** is an issue with the `epic` label, closed as completed in the
  window. Its parts are read by `github::parts`, the rule the queue already
  uses. Its card counts only the parts with work time: their hours, their
  cycles, their tokens and the parts done. An epic with no part with work time
  (and none of its own) gets no card.
- **A ticket** is any other issue closed as completed in the window that has
  work time. A part of an epic is a ticket too: it shows in both places, as a
  card of its own and in its epic's sums.
- An issue closed as not planned, or reopened since, is left out.
- The head counts only the credited epics and tickets, and says how many
  closed issues were left out for having no work time, so the number is seen
  and not silent.
- A factory whose history could not be read cannot say what has work time.
  Its closed issues are all drawn, with no hours, as before: a read that did
  not answer drops no card and is not shown as a week of no work.

## Where the numbers come from

Everything a card shows is read from two places, both already reached by
foreman or industry:

1. **GitHub**, through foreman's App, as `github.rs` reads the queue: the
   factory's issues closed since 8 days ago, with `closedAt`, `stateReason`,
   title, body, labels, sub-issues, and the merged pull requests that closed
   them with their `additions` and `deletions`. One GraphQL query a factory,
   paged.
2. **The factory's history**, `tehas history --json` (factory API, feature
   `history`): each cycle and planning turn with its issue, `started`, `ended`,
   `outcome`, `parked`, `parkReason` and `failureKind`.

### Gate: `factory history <p>`

A new exact request in `industry/src/gate.rs`, for one of foreman's factories.
Industry runs `tehas history --json --after <cursor>` as the factory's user,
appends the new lines to `<dir>/history/<p>/lines.jsonl`, keeps the cursor it
printed as `next` in `<dir>/history/<p>/lines.cursor`, written only after the
lines are in place, and drops lines that ended more than 8 days ago. It prints
`{"api":1,"lines":[...]}` with what is kept. The first call, with no cursor,
starts at `archive::FIRST_CURSOR` and reads the whole history once.

A factory without the `history` feature, or whose history does not answer,
prints `{"api":1,"lines":null}` and an exit status of 1: the panel then says
it has no history for that factory, never 0 hours.

This builds a `tehas` argument list in `factory-api`, so the pull request says
so and the end-to-end repository gets its own pull request.

### Tokens

The gateway does not record which issue a request was for: a record names its
caller (the factory), pool and model, not the cycle. So a ticket's tokens are
not recorded today, and the card shows no tokens line rather than a guess or a
0. Spreading a factory's tokens over the cycles that ran at the same time would
be a guess dressed as a number, so it is left out.

To make them recorded:

1. **tehas** (a proposal filed in the tehas repository, not a change here):
   a cycle and a planning turn send `X-Tehas-Issue: <n>` on every model
   request they make.
2. **Gateway**: a record keeps the header's number as `issue`, absent when
   there was none and in lines an older gateway wrote. The header is taken
   only from a factory's key, never from a person's.
3. **Gate**: `usage --json` gains `by_issue`, the input and output tokens of
   the last 8 days by factory and issue. `usage.db` keeps the issue as a
   column of its key (version 4); a row of no issue says `-` there, because
   NULL never conflicts and a row read twice would stand twice. Moving a
   database to 4 keeps every total and leaves the rows already there with no
   issue.

The verb answers for one factory's settings only, so it names the project it
is asked about (`usage --json <project>`) and prints no row of another. A
factory's card reads its own factory's `by_issue`.

Once `by_issue` has rows for a ticket, its card shows them. The panel's head
shows each tab's total tokens for the 7 days already, from the records by
caller, which are recorded today.

## The card

The rules that turn issues and history into cards are a pure function,
`achievements::cards(issues, lines, tokens, now) -> Cards`, in its own module
with its own tests: no network, clock or files. Drawing is a second function.

| Line | Ticket | Epic |
| --- | --- | --- |
| Title | The issue's title, linked, with `#n` | The same, with `epic` and the number of parts done with work time of all its parts, `7 of 7 parts` |
| Description | The first paragraph of the body with markdown stripped, cut at 140 characters on a word; the whole in the card's title attribute. An empty body shows nothing | The same |
| Active hours | The sum of `ended - started` of its cycles and planning turns, in hours with one decimal (`3.4 h`) | Its own planning turns plus the hours of every part with work time |
| Throughput | Changed lines of its merged pull requests per active hour, `420 lines/h`; the lines and hours under it | Parts done per active day, `2.1 parts/day`, and the changed lines per active hour |
| Success | The share of its cycles that went through, as a percent and a mark | The same over the cycles of its parts with work time together |
| Tokens | Input and output, when `by_issue` has them; otherwise no line | The sum over its parts with work time, only when every one has them; otherwise no line |
| Factory | On the All tab only, a chip naming it | The same |

Below 6 minutes of active time, throughput is not shown: a few lines in a few
seconds is not a rate.

### Success and the marks

A cycle went through when it ended with no `failureKind` and was either not
parked or parked waiting on a person to merge (`parkReason` `merge`). Any
other park, a failure or an interrupted cycle is a try that did not go
through. Planning turns do not count toward success: a refine is part of the
work, not a failure of it.

| Mark | Rule |
| --- | --- |
| Gold | Every cycle went through: done on the first try |
| Silver | At least 2 in 3 went through |
| Bronze | At least 1 in 3 went through |
| None | Fewer, or no cycle at all (only planning turns); the percent shows alone |

The mark is a medal shape with its word beside it (`Gold`, `Silver`,
`Bronze`), so it does not rest on color alone, and each color meets contrast in
both themes.

## The panel

`<section id="achievements">` with `<h2>Achievements</h2>`, so `pages::tabs`
puts it in the menu. It comes after millwright's activity and before the
endpoints.

- **Tabs** as in `activity_panel.rs`: radio inputs, All checked, then each of
  foreman's factories in its order. With no script every tab's content is in
  the page and the radios switch it with CSS, as the activity panel does.
- **Head of each tab**, one line: epics done, tickets done, active hours,
  tokens for the 7 days (output and input), and the share of cycles that went
  through. A factory with no history says so in place of hours and success.
  When closed issues were left out for no work time, a second sentence says
  how many: `2 closed issues had no work time and are not counted.`
- **Body**: two groups in one view, Epics then Tickets, each with its own
  heading and count, each a grid of cards four on a row, newest close first.
  At tablet width two on a row, at phone width one.
- **Many cards**: each group shows at most 24 cards, then a line, `and 9 more
  tickets`. A group with none says `No epics finished in the last 7 days.`
- **A factory's page** shows the panel narrowed to that factory, with no tabs.

Foreman reads GitHub and the history every 10 minutes, not every 30 seconds:
closed issues change slowly and each read is a GraphQL query a factory. The
panel says how long ago it was read. A factory whose read failed keeps its
last cards and says the read failed, and when.

## Left out

- Cards for work closed as not planned, and for open epics with parts done:
  this panel is what finished.
- Ranking factories against each other: each tab stands alone.
- Tokens by time overlap, as above.
- A window other than 7 days.
