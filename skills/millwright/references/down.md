# When the factory is down

Part of the millwright pass, moved out of `SKILL.md` so a pass reads it
only when its step has work (see `SKILL.md`, "Reading this skill"). Its
rules bind as if they were in `SKILL.md`. Paths are from the skill's folder.

## When the factory is down

A factory that stopped polling is the first job. Read its own health line and
error, then its settings as loaded (the adapter says how). Do not change host
settings, restart services or pause anything yourself: write the exact
command, say what it does and what it checks, and ask the owner to run it.
Then confirm the factory polls again.

A failed connection to a factory's MCP URL is not a factory that is down.
Name the URL and the error, with any credential in the URL left out, and say
only that this URL did not answer: the host and the factory can both be up
while the URL is wrong.

A refused read is not a factory that is down either. A 401, 403 or 502 from
`/mcp` while `/health` answers 200 is a broken read path: the key, its scope
or the proxy in front of the server. The adapter's sweep then reads the
health page and says so on a first line, `source health-page (mcp refused:
<status>)`; `industry status` marks that factory `stops not read`, and a
factory with no status at all `unreadable`, and exits 1 when it read none.
Read the stops from the adapter, and say in the report what was not read and why.
Do not take a quiet sweep for an industry with nothing to do.

## Watching between passes

`factory follow` streams events. Run it in the background through whatever
your harness offers (a monitor, a background job, `nohup ... > file`) and
read new lines between passes. `references/monitoring.md` says which lines
matter and which are noise. Restart it when it ends. In the chat, do not run
it: the chat keeps the watch, and with `MW_WATCHED` set it exits 69.
