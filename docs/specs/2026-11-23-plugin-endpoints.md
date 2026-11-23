# Plugin endpoints: providers industry registers for its factories

Status: draft, 2026-11-23. Nothing is built. Built after tehas 2.0.0 and
industry 2.0.0, with the rest of plugins.

The plugin side is tehas's revision 1.7.0, `docs/specs/2026-11-23-plugins-endpoints.md`
on tehas's `refactor/coding-standard-v2` (tehas pull request TEHAS_PR). This
page says what industry does with it: how an endpoint plugin is reviewed and
approved, how its providers reach the `models.json` industry writes, how the
gateway reaches them, and what industry needs from tehas.

## What this is

A plugin granted `model:<tokens>` on a factory gets a socket that sends its
requests to a provider of the factory's `models.json`. Until 1.7.0 that was
always the provider of the cycle's main role. From 1.7.0:

- a grant may name the provider, `model:2000000@claude`;
- an **endpoint plugin** adds one to four providers and nothing else: a
  hosted API (OpenAI's, Anthropic's or any other with one of the two
  shapes) or a model the plugin serves itself;
- a provider's `api` may be `openai-completions` or `anthropic-messages`.

An endpoint plugin is never pinned in a factory. Industry registers it, for
the factories the owner names, in the `models.json` it writes for them.
Their plugins then select it by name in a grant, and their cycles by
`[models]`, as for any provider.

## The owner's decisions

1. A plugin can select a specific endpoint, by the grant. Only the grant
   decides. Keys stay out of the plugin.
2. A plugin can add an endpoint to industry. Industry registers it as a
   provider after the owner approves. The key lives in industry's secrets,
   never in the plugin's repository or files, never in logs, command lines
   or pages.
3. Both API shapes count: OpenAI chat completions and Anthropic Messages.

## The settings

One table per approved endpoint, in `industry.toml`, keyed by the
endpoint's id in the plugin's manifest:

```toml
[endpoint.claude]
plugin = "https://github.com/tehas-app/tehas-endpoint-example"
commit = "0123456789abcdef0123456789abcdef01234567"
token_env = "INDUSTRY_MODEL_TOKEN_CLAUDE"   # a hosted endpoint's key, in industry's secrets
factories = ["acme-web", "acme-api"]       # who gets the provider

[endpoint.claude.budget]                   # optional: none by default
tokens_per_day = 2000000

[endpoint.local]                           # an endpoint the plugin serves
plugin = "https://github.com/tehas-app/tehas-endpoint-example"
commit = "0123456789abcdef0123456789abcdef01234567"
factories = ["acme-web"]
memory_gib = 16
cpus = 8
```

| Key | Rule |
| --- | --- |
| The table's name | The endpoint's `id`: a provider name by tehas's rule (1 to 32 of `a-z`, `0-9` and `-`, a letter first, not ending in `-`). Not the name of a pool, and not a provider of industry's `models.json` or of a named factory's own |
| `plugin` | `https://`, no user, password, query or fragment, as tehas's `TEHAS_PLUGINS` |
| `commit` | 40 lower-case hex. The approval is for this commit only |
| `token_env` | A hosted endpoint only, and then required: a name starting `INDUSTRY_MODEL_TOKEN_`, as a pool server's. The secret is in industry's secrets file, never here |
| `factories` | Required. 1 or more factory names, each a factory of this industry, unique. No wildcard: each factory is named by the owner |
| `memory_gib`, `cpus` | A served endpoint only, and then required. 1 to 512 and 1 to 256 |
| `budget` | Optional. `tokens_per_day` or `tokens_per_month`, one of the two, as a pool's budget |

- A served endpoint also needs `[endpoints] tehas = "<tag>"`: the tehas
  release industry builds it with (see "A served endpoint"). A tag by
  tehas's rule; no default.
- `[endpoint.*]` needs `[gateway]`. The key stays in industry, so a factory
  reaches an endpoint only through the gateway.
- The settings load reads only the file. It fetches nothing. Whether the
  manifest at `commit` has that id, and what it says, is read from the
  cache below.
- A malformed table stops every command before it touches a machine, a
  cluster or GitHub (rule 2), with the table and key named, never a value.

**Approval is the settings repository's pull request**, as for a
factory's plugin lines. The owner merges it. A new commit is a new
approval: both `commit` and the review change in one pull request.

## Review: `industry endpoint review`

```
industry endpoint review <plugin url> <commit> [--json]
```

- Fetches the commit into `endpoints/<name>/repo.git` under industry's
  state, with tehas's fetch rules: `https` only, no redirects, no
  submodules, no LFS. A private repository needs industry's app installed
  on it.
- Reads `tehas-plugin.json` with `git cat-file blob`, never a checkout,
  and checks it with tehas's rules (below).
- Prints, for a person: the plugin's name, label and licence; each
  endpoint's id, label, API, the origin of its `baseUrl` or "served by the
  plugin", and its models; for a served one, its base images; what
  changed since the commit already approved; and the `[endpoint.<id>]`
  table to write, with `token_env` named and no value.
- Keeps the checked manifest in `endpoints/<name>/<commit>.json` for the
  push to read. Writes nothing else.
- Exits 0; 1 the fetch or read failed; 3 refused, with why; 64; 78.

`--json` prints `{"api": 1, ...}` with a schema in `api/`, written by
`cargo xtask surface` with the other public names.

**The check is tehas's.** A hosted endpoint is checked against tehas's
`api/plugin-manifest.schema.json`, vendored with `cargo xtask tehas pull`,
and the two rules tehas keeps outside the schema: ids unique in the plugin
and model ids unique in an endpoint. tehas's samples
`plugin-manifest.endpoint*.json`, the refused ones included, are the test:
industry's check agrees with each. A served endpoint is also checked and
built by tehas's own commands (see "A served endpoint"). Industry writes no
rule of its own about a manifest.

## The provider in `models.json`

Industry writes each approved endpoint into the `models.json` of every
factory its table names, in both forms the push has:

- a factory on industry's models (`settings::view::push::models`, the
  gateway copy), and
- a factory with a `models.json` of its own. Its file is pushed with the
  endpoint's providers added and nothing else changed. Today that file is
  pushed as it is.

The provider industry writes:

```json
"claude": {
  "api": "anthropic-messages",
  "baseUrl": "https://models.example.org/endpoint/claude",
  "apiKey": "$TEHAS_MODEL_KEY_CLAUDE",
  "compat": {"supportsDeveloperRole": false, "supportsReasoningEffort": false},
  "models": [
    {"id": "claude-sonnet-4-5", "name": "claude-sonnet-4-5", "reasoning": false,
     "input": ["text", "image"], "contextWindow": 200000, "maxTokens": 64000,
     "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0}}
  ]
}
```

- `api` and `models` come from the manifest at the approved commit. What
  the manifest leaves out is filled as tehas's `install.sh` fills it.
  `compat` and `cost` are industry's, never the plugin's: tehas's schema
  refuses them in a manifest.
- `baseUrl` is the gateway's: `<gateway>/endpoint/<id>/v1` for
  `openai-completions`, `<gateway>/endpoint/<id>` for `anthropic-messages`,
  as that API's clients add `/v1/messages`. Never the endpoint's own
  address.
- `apiKey` is `$TEHAS_MODEL_KEY_<ID>` (`settings::model_key_env`). The
  factory's tokens file gets its own gateway key under that name, as for
  every provider on the gateway. The factory never holds the endpoint's
  key.
- `cargo xtask config-check --render` writes the same, so tehas's own
  config check runs on it.

**Selecting it.** A factory's plugins name the provider in a grant, in
the factory's own `instance.env`:

```
TEHAS_PLUGIN_GRANTS_FLOORPLAN="<commit> view product model:15000000@claude action:refresh"
TEHAS_PLUGIN_MODEL_DAY_PROVIDERS="claude=2000000"
```

Its cycles name a model of the provider in `[models]`, as any model of
industry's `models.json`. A model offered by two providers is named with
its provider, as today.

**Checked before it is pushed.** The settings check refuses:

- a grant `model:<n>@<p>` in a factory's `instance.env` when `p` is
  neither a provider of the `models.json` the factory gets nor an endpoint
  approved for it;
- a `[models]` key that names a model only an endpoint offers, in a
  factory the endpoint's table does not name.

tehas checks the same at `tehas update` and refuses the plugin. Industry's
check stops it earlier, in the settings repository's pull request.

## The gateway

The gateway answers `/endpoint/<id>/...` for each approved endpoint, beside
its pools.

- **Who may call.** A caller whose factory the table names. Any other
  caller is 403, as a caller of another pool is.
- **What it forwards.** For `openai-completions`, `POST
  /v1/chat/completions` and `GET /v1/models`; for `anthropic-messages`,
  `POST /v1/messages`. Anything else is 404. The body and, for Anthropic,
  `anthropic-version` and `anthropic-beta` go on. No other header of the
  caller, no caller's name, no gateway key.
- **The key.** A hosted endpoint's token from `token_env`, as
  `Authorization: Bearer` for `openai-completions` and `x-api-key` for
  `anthropic-messages`, over `https://` only. A served endpoint is sent no
  key.
- **Streaming** stays streaming, for both shapes, as today.
- **Counting.** Every request is a record, as a pool's: time, caller,
  cycle when it can be told, endpoint, model, tokens. For Anthropic the
  tokens are read from `usage` (`input_tokens`, `output_tokens` and the two
  cache counts), and when streamed from the `message_start` and
  `message_delta` events. A request whose usage cannot be read counts as
  `usage::UNKNOWN_REQUEST_TOKENS`, as today.
- **Busy answers pass through**, a 429 or 503 unchanged, as for a pool.
  The gateway does not queue or retry.
- It logs no prompts or answers. Counts, not content.

**Budgets.** `[endpoint.<id>.budget]` is counted from the records as a
pool's is. At it, a factory whose roles' models are on the endpoint
starts no new cycle, and the loop says why. A factory's plugins on the
endpoint are bounded by their own `TEHAS_PLUGIN_MODEL_DAY_PROVIDERS` line,
which tehas enforces per request. The gateway does not refuse requests at
the budget, as it does not for a pool.

## A served endpoint

A model the plugin runs itself runs on industry's host, behind the gateway.
It is never on a factory, and no factory's container reaches it but
through the gateway.

- **The build.** Industry fetches the commit as for a review, writes `git
  archive <commit>` to a scratch folder, and runs tehas's `tehas plugin
  check <dir> --json` and `tehas plugin build <dir> --tag
  industry-endpoint-<name>:<commit> --slice industry-endpoints.slice`. The
  `tehas` is a signed tehas release industry unpacks on its host for this
  alone, the tag in `[endpoints] tehas`, verified as `factory create`
  verifies a factory's. It runs with no settings and touches no factory.
- **The container.** `industry-endpoint@<name>.service`, started by
  service-containers with tehas's argument list for a served endpoint
  (tehas `test/fixtures/argv/plugin-endpoint`): `--network none`,
  read-only, no capabilities, `--log-driver none`, no mount but the
  socket's directory, `memory_gib` and `cpus` from the table. A test in
  service-containers builds the list and compares it with the vendored
  file. A change there is a security change.
- **The socket.** The image listens on `/run/tehas/serve/http.sock`, in
  `endpoints/<name>/serve/`, mode 2770 with the group the gateway runs in.
  The gateway is its only client. It asks the manifest's `health` path
  every 30 seconds; while it does not answer 200, the endpoint's requests
  are 503.
- **Nothing kept.** No volume, no log. A restart loses everything it was
  sent.

## Fail closed

| What | When | What happens |
| --- | --- | --- |
| A table that breaks a rule, or `[endpoint.*]` without `[gateway]` | Settings load | Every command stops, naming the table and key |
| A grant or a `[models]` key naming a provider the factory does not get | Settings check | Refused, naming the factory and the grant |
| No checked manifest in the cache for the table's commit, the id not in it, or a check that fails | `factory create`, `factory upgrade`, the render | That factory's push stops before it touches the machine, naming the endpoint and "run `industry endpoint review`" |
| A hosted endpoint's `token_env` not set | The gateway's start | The gateway stops before it listens, as for a pool server's token |
| A served endpoint's build refused or failed | `industry endpoint review`, the build | No image, no unit; the endpoint's requests are 503 and the factories' pushes stop as above |
| A served endpoint not healthy | Each request | 503 |

A factory is never given a wider set of providers than its tables name.

## Privacy

- The gateway sends an endpoint the request and its own key, nothing of
  the caller: no factory name, no person, no gateway key.
- Records hold counts, never prompts or answers, for endpoints as for
  pools.
- An endpoint's token is read from industry's secrets by its variable. It
  is never in the settings repository, a factory's files, a log, a command
  line, `review`'s output, the render or a page.
- Endpoint ids, labels and model names are names an operator approved.
  The token views may show them per factory. Nothing personal.

## What industry needs from tehas

All of it is tehas's revision 1.7.0 (tehas pull request TEHAS_PR). Nothing
here is built before tehas releases it and industry takes the files with
`cargo xtask tehas pull`.

1. The grant `model:<tokens>@<provider>` and
   `TEHAS_PLUGIN_MODEL_DAY_PROVIDERS`, checked by tehas at load and at
   `tehas update`.
2. The socket's translation for an `anthropic-messages` provider, so a
   factory's plugin works with any provider industry registers.
3. `kind: "endpoint"` in `api/plugin-manifest.schema.json`, with its
   samples, good and refused, which industry vendors and tests against.
4. `tehas plugin check --json` printing endpoints, and the settings-free
   `tehas plugin build`, for a served endpoint.
5. The served endpoint's argument list, `test/fixtures/argv/plugin-endpoint`,
   in the files `cargo xtask tehas pull` takes.
6. tehas's `models.json` reader taking a provider whose `api` is
   `anthropic-messages` as it takes any other, for the cycles.

## Tests

Each a module of its crate's `tests/it/`, or a unit test beside the code.

| What | Where |
| --- | --- |
| The table's rules, `[gateway]` needed, a clash with a pool or provider | `crates/settings`, unit tests in `src/tests.rs` |
| The provider added to both forms of `models.json`, the key's variable, nothing else changed | `crates/settings`, beside `view/push.rs` |
| A grant or `[models]` key naming a provider the factory does not get | `crates/settings`, the check's tests |
| The manifest check agrees with every vendored tehas sample | `crates/xtask/tests/it/vendored.rs` |
| `industry endpoint review`: fetch rules, a refused manifest, no secret in the output | `crates/industry/tests/it/endpoint.rs` |
| The gateway: the routes, 403 for an unnamed factory, the headers sent, the key per shape, Anthropic usage whole and streamed | `crates/gateway/tests/it/endpoint.rs` |
| The served endpoint's arguments against `plugin-endpoint` | `crates/service-containers/tests/it/endpoint.rs` |
| The push stops on a missing or failed manifest | `crates/provision/tests/it/endpoint.rs` |

## Work

In order. Each is a pull request.

1. **Hosted endpoints.** The settings, the check, `industry endpoint
   review` and its cache, the providers in both forms of `models.json`, the
   gateway's routes for both shapes, the records and budgets. `cargo xtask
   surface` for the new names.
2. **Served endpoints.** The tehas release on the host, the build, the
   unit, the socket and health, the argument list's test. A security
   change.

## Open points

1. **tehas on industry's host.** A served endpoint is built by tehas's
   own commands from a tehas release industry unpacks for that alone. The
   other way is a crate of tehas's rules that industry depends on, which
   the seam rule (the factory API and the vendored files) does not allow
   today. The owner may prefer to leave served endpoints until that is
   settled; hosted endpoints do not need it.
2. **A budget that refuses.** An endpoint's budget holds new cycles and
   does not refuse requests, as a pool's. A paid API may want a hard stop
   in the gateway; that would change "Busy answers pass through" and is the
   owner's call.
3. **Factories off the gateway.** A factory industry does not reach
   through `[gateway]` cannot get an endpoint, since its key would have to
   reach the factory. That is by design; it is written here so it is not
   read as a gap.
