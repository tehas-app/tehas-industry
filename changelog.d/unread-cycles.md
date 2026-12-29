### Changes

- A factory of tehas 2.4 that could not read all of its running cycles is no longer taken for an idle one. Until it reads them all, industry counts the last number it knows, or those listed when they are more, lets the factory run no more than that, and gives that room to no other factory. No cycle is told as ended by such a list. The same holds for a status that is stale, from any factory: it took cycles out of the count before.
- The draft that `tehas finish` opens from `finish/issue-<n>` counts as the factory's own pull request: against its `wip`, for its state label, and among the stuck and the stale. An issue number that begins with a zero is not read from a branch.
- Under a limit that a person set at a factory, the pool keeps room for what the limit leaves beside all of its running cycles, also where the factory lists only some of them. It kept too much, and another factory got less.
- `industry-mcp status` and `industry-mcp status-sweep` call the factory stale where they read its health page in place of its MCP server and the page could not read the running cycles, as the server does.

### Adopter action

- A factory near its `wip` can start fewer cycles than before, since the drafts of `tehas finish` count against it now. Merge or close such drafts, or raise `wip` in the settings.
