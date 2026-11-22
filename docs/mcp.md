# The industry MCP server

The industry MCP server is one read-only MCP endpoint that answers for the
factories of an industry. A caller presents one key of its own and reads the
factories that key names. It is the same protocol a factory's own server
speaks (tehas `host/docs/mcp-server.md`, "How an agent connects"): Streamable
HTTP, POST only, a bearer key, no `Origin` header, and the `initialize`
handshake of revision 2025-11-25.

The server is `crates/mcp/src/server.rs`. The `industry-mcp` command of the
same crate is its opposite: a client of one factory's server. Nothing here is
shipped yet: no release program starts the server, and no route of the host's
Caddy file reaches it (issue #112, "Later parts").

## What the server answers

Five tools, and nothing else. The list is the server's own, held in one
constant in `crates/mcp/src/server.rs`, and a call naming any other tool is
refused. The factory's `factory_issues` is not among them: industry reads
which tickets are where from GitHub, not from a factory's ticket lists
(#826).

| Tool | What comes back |
| --- | --- |
| `factory_status` | One factory's `factory_status`, as the factory gave it, with `factory` added |
| `factory_sessions` | One factory's `factory_sessions`, as the factory gave it, with `factory` added |
| `industry_status` | Industry's own state, with `factory` set to `industry` |
| `industry_schedule` | One factory's place in the scheduler's last turn, with `factory` added |
| `industry_spend` | One factory's gateway token totals, with `factory` added |

The two factory tools forward the whole structured content of the factory's
answer and add one key of their own, `factory`, naming the factory that gave
it. A factory's arguments go on as the caller gave them. A factory's own error
text is forwarded only for a factory the caller may read.

`industry_status` is answered by industry itself, for its own settings. It
does not fan out across the factories: that is the next part.

## Output schemas

Each tool declares an `outputSchema` in its `tools/list` entry, as MCP
2025-06-18 allows, and answers with `structuredContent` valid under it and
the same JSON in one text block, the way tehas's own server answers. The
schemas are files, one per tool, with a sample beside each:
`api/mcp/<tool>.schema.json` and `api/mcp/<tool>.sample.json`. `tools/list`
gives each file as it is, so the published schema and what a caller is told
are one text.

- The three tools of industry's own carry `"api": 1`, the version of their
  answer. Within version 1 a field is only added. `industry_schedule` and
  `industry_spend` are closed: every field is named, so a field industry
  adds to the scheduler's or the gateway's answer fails the tests until the
  schema names it too. `industry_status` is open past `api` and `factory`
  until the fan-out settles what it answers.
- The two factory tools are open. They name the fields industry reads, such
  as the runs of `factory_sessions` with their `id` and `issue` and the
  `next` cursor a caller passes back as `before`, and leave the rest to the
  factory: its own `tools/list` carries tehas's schema for the whole answer.
  `api` there is the factory's version, not industry's. The sessions filters
  narrow a page and do not change its shape.

`crates/mcp/tests/it/output.rs` holds each sample to its schema, `tools/list`
to the files, and each answer of the server in its tests to its schema.
`crates/industry/tests/it/mcp_records.rs` runs the server with readers
made of industry's own parts for the scheduler and the gateway, and holds
their answers to the schemas and to the samples, so those two samples are
answers and not hand-written.

## The scheduler and the gateway

`industry_schedule` and `industry_spend` answer what only industry knows
about a factory: why it did not start a cycle, who holds the slots, and what
it spends. Each takes `factory`, the one argument it declares, and is refused
for a factory the key does not name the same way the factory tools are. Each
answers from records industry already keeps and asks no factory anything.
The server holds no paths and no clock for them: `Config::from_options` takes
the two readers as `Records`. Nothing starts the server yet; the test above
makes the two it is meant to be given.

`industry_schedule` is `industry::status::schedule`: the factory's row of the
snapshot the loop writes each turn (`status.json`, the file `industry status`
reads), its pool, and what follows from the two.

| Key | What it is |
| --- | --- |
| `at`, `age` | The turn the snapshot was written at, and its age in seconds |
| `stopped` | The snapshot is older than three periods: the loop may have stopped, and its limits have expired |
| `pool` | `name`, `ceiling`, `max_wait`, and `running`: the cycles running across the pool |
| `api`, `factory` | The answer's version, 1, and the factory's name |
| `row` | The factory's row as `industry status --json` shows it: `priority`, `running`, `waiting`, `all_hands`, `held`, `passed_over`, the allowance `cycles` and `plan`, `why`, `stuck`, `problem`, `limit_at`, the person's `hold`, `versions` and `refreshes` (the asks, those the overlap hold keeps back and why, and the factory's refresh hold) |
| `held_since` | When the held clock started, while it holds anything |
| `limit_until` | When the last limit set runs out: `limit_at` plus `control::LIMIT_FOR` |
| `limit_expired` | The last limit set has run out |

`why` is the reason the decision gave, in the words of `industry status`:
given, given after the waiting limit, held for priority, another factory is
all-hands, the pool is full, and the rest of `decision::Why`. `passed_over`
is how two factories of one priority take turns: a slot this one could use
went to another since its last start. `waiting` and `all_hands` are what the
factory said of itself on the turn the decision read it, and are null when it
did not answer. `versions` is the `versions` block of the same status read,
as tehas prints it (`platform` with `release`, `latest` and `behind`, `rukas`
with `version`, `latest` and `behind`). It is null when the factory did not
answer, answered stale or runs a tehas before v0.25.1, and each value in it is
null when the factory does not know it.

`industry_spend` is `industry::usage_db::answer_at`: the answer of `usage --json`, the
same reader the workshop's Token use panel is built from (#57), for the one
factory. `hours` holds the last 24 hours and `days` the last 30, one row per
pool, model, person and issue. A request whose usage the gateway could not read is
counted in a row's `unknown` and never as zero tokens, and lines of the
records file that did not read are counted in `unreadable`.

A snapshot that is not there, a factory it does not hold yet, and a records
file that does not read are each a tool error, never an empty answer or a
total of zero. The caller is told only that industry's records for the
factory could not be read; the reason, which names paths on the host, goes to
the operator's log. Nothing over MCP changes a priority or a limit.

A factory's MCP URL is what the caller of the server supplies, not something
the `[mcp]` section holds: the settings own the URL of a factory's server
already, as `ConciergeFactory::mcp_url` shows, and the step that wires this
server to a `TcpListener` reads it from there rather than teaching this crate
to resolve a URL of its own.

## Refusals

A factory the caller's key does not name, a factory name that is nowhere in
the settings, and a `factory` argument that `settings::is_name` rejects are
answered the same way, by industry, before any request leaves: one tool error
that says only that there is no such factory for this key. An answer that
differed would say whether a factory exists.

The request itself is refused at the transport, as tehas refuses it:

- anything but POST is 405;
- no bearer, or one the server does not hold, is 401;
- an `Origin` header is 403;
- a request after `initialize` without `mcp-protocol-version: 2025-11-25` is a
  JSON-RPC error of code -32022, the number tehas uses.

The server holds two size limits of its own, each a named constant: an answer
of at most 32 MiB (`ANSWER_MAX`, the client's bound on a factory's answer) and
a request body of at most 64 MiB (`BODY_MAX`, the gateway's bound on a body it
forwards).

## The `[mcp]` section

The server reads its settings from `[mcp]` in `industry.toml`, through
`settings`. Like every other section it fails closed: an unknown key is
refused, and a malformed section gives nothing back.

```toml
[mcp]
listen = "127.0.0.1:8492"                     # the address and port it serves
key_env = "INDUSTRY_GATEWAY_KEY_MCP_CALLER"   # the variable that holds the caller's key
factories = ["acme-web", "acme-api"]           # the factories that key may read
```

| Key | What it is |
| --- | --- |
| `listen` | The address and port the server binds, with a port of its own: `:0` is refused, as every other listener's is. One address, as `[workshop]` and `[concierge]` each hold one. The example binds the loopback, which is where it stays until the owner adds the Caddy route. `Config::listen` hands the address back as a `SocketAddr`, and whoever binds it does so through the same helper the workshop uses at its bind (`workshop::config::loopback`), which is what makes "the loopback is where it stays" a rule of the code and not of the example. There is no listener yet, so that is the step that owns it |
| `key_env` | The name of the variable in industry's secrets that holds the caller's key. It must be an `INDUSTRY_` variable, so nothing named so is ever pushed to a factory. It must not name a key with another use (`settings::other_key_of`): a factory's MCP key (`INDUSTRY_MCP_KEY_...`), the concierge's (`INDUSTRY_CONCIERGE_MCP_KEY_...`), any gateway caller's key but this one, the workshop's secrets, the apps' and the services' keys, the warehouse's archive key, a deploy token, a name no longer used, or a model server's token. One variable cannot open this server and open or read anything else with it. `settings::mcp_caller_key_env` is the name it wants |
| `factories` | The factories the caller key may read. Each must be one of `factories/`. The list is never empty |

Without the section there is no server, and nothing else changes.

## The keys

Two kinds of key are involved, and one never becomes the other.

**The caller's key** is the secret `key_env` names. The server holds it and
compares a presented bearer by its SHA-256 digest, the way the gateway looks
a caller up, so the cost of a wrong key does not depend on which part of it
matched. It is at least 32 characters of `A-Za-z0-9_-`, the shape tehas takes
for an MCP key, so a key industry gives a caller is one tehas would take. The
server refuses to start on a shorter one, and holds every presented bearer to
the same rule before it compares: a weak bearer gets the 401 an absent one
gets.

```
printf '%s' "$KEY" | sudo industry secrets set INDUSTRY_GATEWAY_KEY_MCP_CALLER
```

The variable is not one of the `INDUSTRY_MCP_KEY_...` names below: those hold
the key industry uses to *read* a factory, and one value that both opened this
server and read a factory would give a caller handed it both. The section
refuses such a name, and every other name industry gives a key, by the names
industry makes rather than by their shape (`settings::other_key_of`). A
factory named `mcp-caller` would have this very name as its gateway key, so
the section refuses the name while that factory is there.
`settings::mcp_caller_key_env` is the name it wants.

**Each factory's key** is what industry already holds to read that factory:
the variable `settings::mcp_key_env` names, `INDUSTRY_MCP_KEY_<PROJECT>`, the
same one the workshop reads with. `industry init` generates it. For a factory the
caller may read, the request to that factory carries this key and never the
caller's, the way the gateway swaps a caller's key for a model server's token.

Neither key is ever printed: a `Config` holds its caller's key only as a
SHA-256 digest and a `Factory` holds its key as a `Secret` that has no
`Debug`, no problem names a value, and nothing reads a key from a command
line. A factory's URL is behind an accessor rather than a public field for the
same reason: a log line of a server's settings names factories, not hosts.

What the server forwards is also bounded. Only the arguments a tool declares
go on to a factory; anything else the caller put in its `arguments` is left
behind, so a value the caller holds on to is never written into a factory's
request body. The declared arguments are what `tools/list` shows:

| Tool | Arguments it takes |
| --- | --- |
| `factory_status` | `factory` |
| `factory_sessions` | `factory`; `issue` (an integer), `kind`, `limit` (an integer, 1 to 200) and `before`, the filters and the page of the factory's own tool; and `cursor` |
| `industry_status` | none |
| `industry_schedule` | `factory` |
| `industry_spend` | `factory` |

A filter the server did not pass on would answer a narrower question with the
factory's whole list, so the sessions tool declares every key the factory's
own tool takes (#1165). The values go on as the caller gave them, and the
factory refuses one it does not take.

## What is not here

- No release program, no systemd unit, no Caddy route, and no `[mcp]` entry in
  the factory settings of tehas-settings. Those are the owner's steps in issue
  #112, "Later parts". Nothing constructs a `Server` yet either, so the bind of
  `Config::listen()` and its exit code for an address already in use belong to
  that step, as they do for the gateway's records file.
- No `factory_events`, `factory_decisions` or `factory_park`: tehas does not
  serve them yet.
- No millwright tools, and no fan-out of `industry_status` across
  factories.
- Nothing constructs the two readers of `Records` from the settings yet:
  that is the same step that constructs the `Server`.

## The tests

`crates/mcp/tests/server.rs` starts the server against stub factories: what a
caller gets back, what a stub records as its bearer, that no request carries a
key of industry's, that every refusal of a factory is one indistinguishable
answer, that a factory's client is kept across calls, and that a factory which
is slow, silent or wide is a tool error and not a hung connection. It binds
`Config::listen()` rather than an address of its own, so the address the
section gives is the one the server actually answers on.
The two tools of industry's records are pinned there against readers of the
test's own, and `crates/industry/tests/mcp_records.rs` pins those readers
against a snapshot and a records file on disk.
`crates/mcp/tests/settings_mcp.rs` holds the `[mcp]` section's own
fail-closed cases.
