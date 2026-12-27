# Local work through the gateway

> **Names as of the spec's date.** The chat (`industry-chat`, `[chat]`, `crates/chat`) became foreman (`industry-foreman`, `[foreman]`, `crates/foreman`) on 2026-11-03, and foreman is the workshop now (`industry-workshop`, `[workshop]`, `crates/workshop`). Read the old names as the workshop's.

2026-11-02. Status: built. It builds on `2026-11-01-token-dashboard.md`
(epic #240) and `2026-11-01-factory-token-view.md`.

## Why

A person who works on a project on their own machine uses models too. The owner
wants those tokens counted toward the project, beside the factory's own, and
wants the person to find the endpoints to point their tools at. Today the
gateway listens on the bridge for the factories' machines, and only factories,
millwright and the concierge have keys.

## Goals

- A person on the tailnet calls industry's models from their own machine, with a
  key of their own, through any client that takes a base URL and an API key.
- What they use is counted toward one project, and kept apart from that
  factory's own use.
- The landing page lists the endpoints: each pool's base URL and its models.
- The factory's token page shows the project's local work beside the factory's.

## Non-goals

- Reaching the gateway from outside the tailnet.
- A login on the endpoint list. The tailnet is the login for pages, as it is for
  the rest of the landing site.
- Counting calls that do not go through the gateway, such as a tool that talks
  to a provider directly.
- Budgets for people. Their use does not count against the factory's budget
  (see "Budgets").
- One key for several projects. See "Later".
- Any change to tehas. Industry does not touch a factory to do this.

## Anti-goals

- A call without a key, or with a key the gateway does not know, gets an answer
  from a model. The tailnet is not enough to call one.
- A key in a URL, a query string, a command line, a log, a page or the settings.
- A caller names its own project. A header or a parameter that says "count this
  toward X" is a claim anyone can make. The key alone decides.
- A person's traffic counts against the factory's budget, so a busy afternoon
  on a laptop stops the factory's cycles.
- A missing or malformed person entry stops the gateway for the factories.

## Why a key, and not a header or a parameter

The gateway already finds the caller from `Authorization: Bearer <key>`, the one
header every OpenAI-style client sends. Many tools (pi, aider, opencode, editor
plugins) only let you set a base URL and an API key, and support custom headers
unevenly or not at all. A query string on a base URL is mangled by clients that
add `/chat/completions` to it, and it lands in shell history and proxy logs
(AGENTS rule 5). And either one, without a key, is only the caller's claim.

So each person gets a key per project, and the key tells the gateway who is
calling and where the tokens count. The client needs a base URL and a key,
nothing else.

## How it works

```
laptop on the tailnet
  base URL http://gateway.<suffix>/<pool>/v1, API key <the person's key>
        │
        ▼
Caddy on the bridge address ── gateway.<suffix> ──► industry-gateway ([gateway] listen)
                                                       │ key → caller jules, project tehas-tehas
                                                       ▼
                                                  the pool's servers
                                                       │
                                     records.jsonl ◄───┘  caller jules, project tehas-tehas
                                          │
                                     usage.db ── landing page, /factory/tehas-tehas
```

### Settings

```toml
# industry.toml
[[developer]]
name = "jules"            # a name, as a factory's is
project = "tehas-tehas"   # a factory of factories/; its numbers get these tokens
pool = "main"             # the gateway pool the calls go through
```

The settings refuse, with every problem listed:

- a `name` that is not a name, or appears twice;
- a `name` that is a factory, `millwright`, `concierge`, `chat`, `industry` or
  `gateway`, so a record's caller always names one thing;
- a `project` that is not a factory of `factories/`;
- a `pool` that is not a pool.

A pool with no servers is allowed, as it is for factories, and its calls get
503.

`gateway` joins the names no factory may take, since it becomes a name under
the suffix.

### Keys

Each person's key is `INDUSTRY_GATEWAY_KEY_DEV_<NAME>` in `industry.env`, with
the same 32-character minimum as every gateway key. `DEV_` keeps the names
apart from the factories' keys even if a person and a factory later share a
name in another industry.

```
sudo industry developer key jules
```

makes a new random key, stores it with `secrets set`, restarts the gateway, and
prints the key once on standard output for the person to put in their tool. It
is never on a command line. Nothing else is on standard output. What the key is
for stands after it on standard error, and the key is in none of these lines:

```
industry: base address for the pool main: http://gateway.tehas/main/v1
industry: to list its models, run the next line by itself in bash or zsh. It waits and shows nothing: paste the key then, and press Enter
(read -rs KEY && printf 'Authorization: Bearer %s' "$KEY" | curl -sS -H @- http://gateway.tehas/main/v1/models)
```

The last line has no `industry: ` before it, so it can be copied whole. The key
is read without an echo, on standard input and into a subshell, so it is not in
the history, on a command line or in the shell afterwards.

A person has one pool, the `pool` of their `[[developer]]`, so it is the one
named. On a host with no answer `names` the gateway has no name, and the
command says so in place of the address:

```
industry: the key is for the pool main. The gateway has no name on the network, so there is no address for it. To give it one, set `names` in /etc/industry/init.toml, or in the file of --preseed, and run sudo industry init
```

Where the gateway does not restart after the key is stored, or the key cannot be
printed, the command ends with 1 and says that a new key was made, is stored and
was not shown.

Running it again replaces the key, and the old one stops working when the
gateway restarts. A person whose key is not set is left out, as the concierge is: the gateway starts, `industry doctor` names the
person, and their calls get 401.

Removing a person from the settings and restarting the gateway ends their key.
`industry doctor` lists a `INDUSTRY_GATEWAY_KEY_DEV_*` that no person names, so
it can be removed with `secrets`.

### On the tailnet

With the answer `names`, `init` adds one site to the Caddyfile:

```
http://gateway.<suffix> {
    reverse_proxy <[gateway] listen> {
    }
}
```

Caddy sends a stream of events on as it comes, and ends the call to the gateway
when the caller leaves before the answer has begun. Caddy binds the bridge's
address only, as it does for every name, so the site is reached over the tailnet
through the host's advertised route and from nowhere else. Plain HTTP, as for
the dashboards: no authority signs a name under a made-up suffix, and the
tailnet carries it encrypted. The key travels in that tunnel only.

Without `names` there is no site. `init` and `doctor` say that the people in the
settings cannot reach the gateway, and change nothing else.

The gateway's `[gateway] listen` does not change. The factories keep calling it
on the bridge address, as `[gateway] url` says. Every call there needs a key
too, so a tailnet user who reaches the bridge address directly through the
route gains nothing over the name.

### The gateway

`Config::from_settings` adds a caller for each person. A person with no
usable key yet is left out, as any caller is, and the others are served.
`Caller` gains `project: Option<String>`, `None` for the callers there are
today.

A record gains an optional `project`, written only for a person's calls:

```json
{"time":"...","caller":"jules","project":"tehas-tehas","pool":"main","model":"m","status":200,...}
```

An old line has no `project` and reads as before. What is forwarded does not
change: the key is swapped for the server's token as for any caller.

`live.json` gains the same optional `project` on each `in_flight` row.

### Totals

`usage.db` gains a column, through `PRAGMA user_version` 2:

```sql
person TEXT NOT NULL DEFAULT '-'   -- the person, or "-" for the factory's own
```

and it joins the primary key. For a person's record, `factory` is the record's
`project` and `person` its `caller`. For every other record, `factory` is the
caller and `person` is `-`, so the rows there are now keep their meaning.

The migration adds the column with its default, rebuilds the primary key, and
changes no total. A database at version 2 read by an older gate is refused, as
any unknown version is.

Turning a record into rows stays a pure function with its own tests, and the
new cases go there: a person's record, an old record, a record with a `project`
and no person in the settings (it counts as written, the settings are not read
there).

### Budgets

The loop's budgets read records by caller. A person's records have their own
caller, so they count against no factory's budget and no pool's. This is
deliberate: a factory must not stop because someone worked on a laptop. The
owner can change this later; until then, the page shows the use, and nothing
limits it except the servers.

### The endpoint list

With `[chat] url`, the landing page gains an **Endpoints** section, derived the
way a factory's dashboard origin is: `[chat] url` with `industry` replaced by
`gateway`.

For each pool that has a server:

```
main   http://gateway.tehas/main/v1
       qwen3.8-flash-next, qwen3.8-coder
```

The models are those of industry's `models.json` for that pool. The section
shows no key and no person, and says how a key is made: "Ask the owner for a
key: `sudo industry developer key <name>` on the host." Without `[chat] url` or
without `names` the section is not drawn, so the page never shows a URL that
does not answer.

### The factory's page

`/factory/<name>` reads the same narrowed answer, which now has rows with a
`person`. The graphs keep one series per model, with local work in its model's
bar. Under each span the total says how much of it was local work, so local
work never reads as the factory's. A person's name shows only in a bar's
detail, as "of which local work, alice: 70 tokens". The landing page draws the
same, so its graphs add local work to each model's total, as they add
millwright.

A first plan stacked "this factory" and "local work" as two series inside each
model. It would double the colours the theme can tell apart, so the split is
said in words instead.

## Testing

- Settings: each refusal above, a valid person, a person named like a factory,
  `gateway` refused as a factory name.
- Gateway: a person's key gets in and is recorded with `project`; an unknown key
  gets 401 with no record of a person; a person with no key set is left out and
  the gateway still starts; a factory's record has no `project`.
- Totals: the pure function's new cases, and the migration from version 1 with
  rows in it, keeping every total.
- Caddyfile: the site is there with `names` and a person, and absent without
  either. With a real Caddy, a stream's events arrive one by one, and a caller
  that leaves before the answer begins ends the call to the gateway.
- Page: the endpoint list from settings with and without `[chat] url`; the
  factory page splits the factory's and local work and names no other factory.
- On a host, from a laptop on the tailnet: a streamed call through
  `gateway.<suffix>` arrives as it is made, and shows in the factory's page
  within a minute.

## Later

- One key for a person across projects, with the project in the path
  (`/<pool>/<project>/v1`) and the gateway checking that the person may use it.
  A path segment survives every client, since it lives in the base URL. Worth it
  only once someone switches projects often.
- A budget per person, if local use grows enough to matter.
- Power for local work, once the viiwork poller exists.

## Questions for the owner

1. Should a person's use count against the factory's budget? This spec says no.
2. Is `developer` the right word in the settings and the command, or `person`?
