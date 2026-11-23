# Ticket chat from a terminal (experimental)

Withdrawn by the owner's decision of 2026-11-22 ("Industry 2.0 drops: GitHub
first-run legacy paths, epic #415 deploy code, industry-mcp, workshop
terminal chat; keeps fleet."), removed in #PRNUM. Nothing below is built
any more; it stays as the record.

## Why

The ticket page (on the factory's host site, spec `2026-11-05-ticket-state.md`) has
a chat about one ticket that a person can leave and come back to. The owner
wants the same chat from a terminal: ssh into the factory, type
`tehas chat 123`, and carry on the thread there, or later in the browser.
It is a personal preference for kicking things off quickly. It does not
need to beat the browser, only to be at home in a terminal. Later, herdr
may open more chats from the first one as tabs.

This is experimental. It may be removed in a later release if it is not
useful.

## Goals

- `tehas chat <n>` on a factory opens the person's own chat about ticket
  `n`: the same rows as the ticket page, the same assistant.
- `tehas chat <n> "message"` sends one message, prints the answer and exits.
- The choices that come up in the chat are offered as a list to pick from:
  what the assistant proposed since the person last wrote, a waiting
  question's answers, and saving a proposed new title and text.
- `tehas chat` comes from tehas, and only does anything when a host offers
  it. A factory without a host says so and exits.

## Non-goals

- The page's fixed row of buttons (ready, hold and the rest). The owner
  wants only the choices that come up in the chat.
- The logbook.
- herdr tabs. Later.
- A local agent with files and a shell. The owner opens pi on a ticket for
  that.

## Anti-goals

- A terminal that can do what the page would not offer. A pick names a
  choice of the view read afresh at the pick, never a press the terminal
  sends.
- A token on disk on the host, or in a log or a command line (AGENTS.md
  rule 5).
- A change to tehas made from here (rule 1). tehas gets a ticket.

## Who you are

The ssh login is the factory's shared user, so the terminal has to learn
which person it chats as. It signs in once, with a code:

1. `tehas chat` posts to `signIn` and gets a code, `ABCD-EFGH`, and a link.
2. It prints both. The person opens the link in a browser where they are
   signed in and types the code. The link never holds the code, so a link
   someone else sends approves nothing by itself.
3. The terminal asks after its sign-in every 2 seconds and gets a token
   once the code is approved, once. A sign-in waits 10 minutes.
4. The token is a session like a browser's, in the workshop's memory only.
   It belongs to the browser session that approved it: signing out there
   ends it. It ends after 12 hours without use, and when the workshop
   restarts. A browser's session id is no token, and a token no cookie.

Anyone who can ssh in as the factory user could use a token kept there.
That login can already do anything to the factory, so this is accepted.

## The contract

Industry's side is built here. tehas's side is a tehas ticket. tehas's
public docs describe only the bare contract, as for the host bridge.

### The bridge

`/host/bridge.json` gains `chat` when `[workshop] terminal_chat` is on and
the factory has ticket pages:

```json
{"chat": {"signIn": "/host/cli/sign-in", "ticket": "/host/cli/ticket/{n}"}}
```

Absent: no host chat. `tehas chat` says so and exits.

### Sign-in

`POST {signIn}`, no body:

```json
{"code": "ABCD-EFGH", "url": "http://acme-host.tehas/cli/approve", "poll": "/host/cli/sign-in/<id>", "interval": 2, "expires": 600}
```

`GET {poll}`: 202 `{"waiting": true}`; 200 `{"token": "..."}` once; 410
when it waits for nothing (taken, too old, or unknown).

### The chat

Every request sends `Authorization: Bearer <token>`. 401 means sign in
again.

- `GET {ticket}`: the view.
- `POST {ticket}/say` with `{"text": "..."}`: the view after it. The
  assistant answers in the background; `busy` is true while it does.
- `POST {ticket}/choose` with `{"choice": "<id>"}`: the view after the
  press. 409 with `{"error": "..."}` when the choice is not open or may not
  be picked, in the page's own words.

The view:

```json
{
  "terminal": 1,
  "issue": 123,
  "title": "...",
  "url": "https://github.com/...",
  "state": "Ready",
  "busy": false,
  "rows": [{"key": "c41", "who": "you", "text": "..."}],
  "choices": [{"id": "p42", "label": "Plan it", "enabled": true, "why": null}]
}
```

- `rows` are in order. `who` is `you`, `assistant`, `note` (a press or a
  line of the ticket's history) or another login. `key` is the same on
  every read, so a terminal prints each row once.
- `choices` are open now. A disabled one says why.
- Unknown fields are ignored.

### What tehas does (the ticket)

- Finds the host from the factory's own name (`TEHAS_DOMAIN`, or a setting
  tehas picks), asks `/host/bridge.json`, and reads `chat`.
- Keeps the token in a file only the factory user reads, never on a
  command line (curl reads the header from stdin).
- Prints rows as plain lines that scroll like a shell session, with light
  Markdown. Choices come up as a list moved through with the arrow keys and
  picked with Enter; Esc skips and keeps typing. Not a terminal: a numbered
  list.
- Ctrl-D or `/quit` leaves. The thread lives on the host.
- Says it is experimental in `tehas help`.

## Industry's side

- `[workshop] terminal_chat`, false by default.
- `auth.rs`: terminal sign-ins and sessions, beside the frame's.
- `terminal.rs`: the view and the pick, pure, with tests.
- `web.rs`: `/host/cli/*` on each factory site, outside the gate, also with
  host sites; the approve page on the site of the person's session, the
  host site's `/cli/approve` (the factory's own `/host/cli/approve` was
  retired by #816); the say, press and save checks shared with the page.
