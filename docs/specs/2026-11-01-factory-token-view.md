# A factory's token use on its dashboard

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

2026-11-01. Status: built, as one pull request. The panel waits for tehas#1145.
It follows `2026-11-01-token-dashboard.md` (epic #240).

## Why

The landing page shows token use for the whole of industry. The owner also wants
to see one factory's share from where that factory is looked at: its own
dashboard, through tehas's panels (tehas#1145), the dashboard extension view the
concierge also uses.

## Goals

- A page for one factory: requests in flight, tokens per minute, and the 24 hour
  and 30 day graphs by model.
- The page opens from a **Tokens** item on that factory's dashboard, and from
  that factory's row on the landing page.
- It works on any factory with no per-factory code or setting.

## Non-goals

- Reaching the page from outside the tailnet. This is the owner's decision. A
  factory whose dashboard is on a public name gets no panel, so a public page
  has no dead menu item. Its page still opens from the landing page.
- A login, or any rule about who on the tailnet may see which factory.
- Power, which remains the next piece of work for the whole of industry.
- Any change to tehas's own Energy use section and meter. A bare tehas keeps
  reading viiwork directly. A factory under industry leaves `TEHAS_ENERGY` as it
  is for now, so until this page shows power, tokens appear in both places, and
  the two can differ: tehas counts the mesh's tokens for the factory's models,
  this page counts the factory's own requests. Setting `TEHAS_ENERGY=off` on
  hosted factories is a later step, taken once this page shows power.
  Retired in 2.0: energy use left tehas core (tehas#2864), and `industry
  upgrade` drops the `TEHAS_ENERGY*` settings from a factory's `instance.env`.
- A wider plugin system. A panel is a page in a frame, as the concierge design
  and tehas#1145 set out.
- Any change to the gateway, the records, `usage.db` or `usage --json`. The data
  is already kept by factory.
- Patching a factory's install. Industry uses the factory API only (AGENTS
  rule 1).

## Anti-goals

- A factory's page names another factory, or shows its traffic.
- A page for one factory can be framed by another factory's dashboard.
- A secret in a panel URL. The URL is published in the factory's `live/`.
- A panel that fails stops anything else. It is a view, not a duty.
- A factory that is not in the settings gets a page because its name is in the
  usage rows.

## Prerequisites

1. #241, #243 and #242 merged. This reuses #242's panel.
2. tehas#1145 built in tehas, and released. It is proposed there and is not in
   tehas yet.

The page needs only the first, and can ship and be reached from the landing page
before tehas has panels.

## How it works

```
landing site (tailnet, industry-chat)
  /factory/<name>             the page
  /factory/<name>/usage.json  what it polls: {"panel": <html>}
        ▲
        │ sandboxed frame, opened on the first press
factory dashboard ── /live/panels.json ◄── `tehas panel set`, run by `chat create`
```

### The page

`crates/chat` adds two routes to the landing site, and each factory's row on the
landing page links to the first.

`<name>` must be a factory of the settings (`Known`). Any other name is a 404,
the same answer whether it has usage rows or not.

A pure function narrows the kept answer to one factory: `in_flight`, `last_5m`,
`hours` and `days` keep only rows where `factory` is `<name>`, and `first_error`
goes, because its text can come from any line of the records. The count in
`unreadable` stays. `in_flight` null stays null, so "not known" is never read as
0. It works on the JSON value, since a drawn row has no `factory`, and the result
goes through the same `Usage::read` as the landing page. It runs before anything
is drawn or sent, so a mistake in drawing cannot leak a row.

The drawing is #242's, unchanged. `/factory/<name>/usage.json` answers only
`{"panel": ...}`, which is all the page's script reads, so no rows leave the
server. The script takes its path from the page.

Colours come from a copy of the landing page's colours, passed through the same
`keep_colours` on the narrowed answer. A model keeps the colour it has on the
landing page, a factory with few models never gets `other`, and nothing new is
stored. A model that has no colour on the landing page can change colour between
reads.

The words are "through the gateway", as #242's are, because:

- A factory with its own `models.json` that points straight at a server has no
  rows, and the page must not read as idle.
- The rows are by caller. Millwright and the concierge are callers of their own,
  so what they use while working on a factory is not in that factory's numbers.

The page has no links to other factories and no chat link, and it reads well from
320 px, the width of the dock.

### One setting, and which factories get a panel

```toml
# industry.toml
[chat]
url = "http://industry.tehas"   # the landing site as a browser reaches it
```

It is optional, and checked by `is_origin`. Its first label must be `industry`,
since the site is chosen by that name. It is needed because the tailnet's suffix
is held only on the host, and `chat create` has no request to read a name from.

A factory's dashboard origin is derived: `[chat] url` with `industry` replaced by
the factory's name. `init` already gives every factory `<name>.<suffix>`, and
`industry.<suffix>` the landing site, both over plain HTTP. A factory gets a panel
only when its `TEHAS_DOMAIN` is that derived host. Any other factory keeps its
page, with no frame.

Deriving it means a factory cannot be framed on its own origin, by the wrong
scheme, or by an origin that disagrees with the settings, so none of that needs a
check.

### Framing

The site's pages say `frame-ancestors 'none'`. The page of a factory that gets a
panel says `frame-ancestors <its dashboard origin>`. Every other page stays
`'none'`.

### The panel

`crates/factory-api` gains `panel_set`, the shape of `tehas panel set` in
tehas#1145, for the concierge to use too. At its end, for each factory that gets a
panel, `chat create` runs:

```
tehas panel set tokens --label Tokens --url <[chat] url>/factory/<name>
```

Setting is safe to repeat. A set that fails, including on a tehas with no
`panel`, is said in the output and changes nothing else: not the exit, and not the
other factories. `[chat] url` joins what `chat create` digests, so changing it
restarts the chat.

To switch it on or change it, a person sets `[chat] url` and runs `chat create`.
A factory added later, or one that first gains `panel` from an upgrade, has it
after the next `chat create`. Until then its dashboard has no item, and the chat,
which reads the settings once at start, answers 404 for a new factory.

Removing the setting leaves the item on the dashboard until a person runs `tehas
panel clear tokens`, as the concierge's stop does.

`industry doctor`, `check::run`, the priority decision and the loop do not know
about panels.

## Delivery

Two pull requests from `origin/main`, once #242 is merged, not stacked:

1. The page, the narrowing, framing and the landing link (`crates/chat`), and
   `[chat] url` (`crates/settings`).
2. `panel_set` and the step in `chat create` (`crates/factory-api`,
   `crates/industry`), with `deploy/README.md` and `example/`. It is tested
   against a fake factory, and for real once a tehas release has panels.

**tehas#1145 is done in tehas**, as its own work. Nothing in this repository
patches it.

## Tests

- The narrowing: a fixture with two factories, where no answer or page for one
  contains the other's name, and `first_error` text never appears.
- `/factory/<name>/usage.json` holds nothing but `panel`.
- 404 for an unknown name, including one that has rows.
- The exact `frame-ancestors` of a factory with a panel and one without, and that
  every other page stays `'none'`.
- `[chat] url` refused when it is no origin or its first label is not `industry`.
- With a fake factory: a set for a matching `TEHAS_DOMAIN`, none for another, and
  a failed set that leaves the exit and the next factory alone.
- In headless Chrome: a stub dashboard on the factory's origin frames the page with
  the sandbox from tehas#1145, a stub on another origin is refused, and the page
  redraws in the frame with no horizontal scroll at 320 px.
