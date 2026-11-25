# MCP in industry

Industry is a client of each factory's own read-only MCP server (tehas
`host/docs/mcp-server.md`, "How an agent connects"): Streamable HTTP, POST
only, a bearer key, no `Origin` header, and the `initialize` handshake of
revision 2025-11-25. It serves no MCP endpoint of its own.

## The client

`crates/mcp` holds the client and the command built on it.

- `mcp::Client` shakes hands, lists the factory's tools and calls them. The
  factory's reads are named methods beside it (`crates/mcp/src/reads.rs`):
  `status`, `sessions`, `session_lines`, `session`, `log`, `events`,
  `decisions`, `decisions_text` and `park_text`, each answering in
  factory-api's types and failing as `McpError`. Each tool's name is
  written once, in `FactoryTool`. `call(tool, Value)` stays for
  `industry-mcp call`.
- `industry-mcp` is the command millwright and the skills run. It takes
  the factory's URL from `MW_MCP_URL` and its key from the file
  `MW_MCP_KEY_FILE`, never from the command line (AGENTS.md rule 5). Its
  usage lists its verbs.
- `mcp::records` shapes millwright's own records for the
  `millwright-decisions` and `millwright-inbox` verbs. They read
  millwright's tickets index and ask no factory.
- `mcp::scores` reads the engineer's store for `failing-scores`.

## The keys

Industry reads a factory with the key in `INDUSTRY_MCP_KEY_<PROJECT>`
(`settings::mcp_key_env`), which `industry init` generates for each factory
the workshop reads. The concierge reads with its own dashboard key,
`INDUSTRY_CONCIERGE_MCP_KEY_<PROJECT>`. Factory create gives each to the
factory, and industry sets the factory's MCP settings itself: a factory the
workshop or the concierge reads may not set `TEHAS_MCP`, and no factory
sets `TEHAS_MCP_KEYS` or `TEHAS_MCP_DASHBOARD_KEYS`.

## Industry's own server is gone

1.0 carried a building industry MCP server: one endpoint over several
factories behind a caller key of its own, set in `[mcp]` with
`INDUSTRY_GATEWAY_KEY_MCP_CALLER`. No release started it. The owner decided
to drop it, and 2.0 removes it (`docs/contract.md`, "Changed in 2.0").
2.0 ignores `[mcp]` in `industry.toml` with a note, through 2.x, and
`industry upgrade` leaves it there and unsets
`INDUSTRY_GATEWAY_KEY_MCP_CALLER` from every layer, and says so
(`docs/upgrade-2.0.md`, "What 2.0 ignores").
