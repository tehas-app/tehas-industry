### Changes

- A factory of tehas 2.4 that could not read all of its running cycles is no longer taken for an idle one. Industry counts the last ones it knows beside those listed, lets the factory start nothing more, gives its room to no other factory, and tells no cycle as ended by it.
- The draft that `tehas finish` opens from `finish/issue-<n>` counts as the factory's own pull request: against its `wip`, for its state label, and among the stuck and the stale. An issue number that begins with a zero is not read from a branch.

### Adopter action

- A factory near its `wip` can start fewer cycles than before, since the drafts of `tehas finish` count against it now. Merge or close such drafts, or raise `wip` in the settings.
