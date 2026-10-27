# tehas: versions and releases

The eras, and how a tehas release is tagged and deployed. Read by `millwright-improve` (eras) and `millwright-release`.

## Versions

`factory eras` groups cycles by the pi-rukas image live at their start. It
keeps the image boundaries it has seen in `~/.config/millwright/<factory>.eras`
because the host prunes images. Map a new tag to its pi-rukas commit with
`docker image inspect -f '{{index .Config.Labels "tehas.rukas"}}'` on the
host. Eras differ in which issues they ran: compare caps, not just rates,
and do not call a version better on rates alone. Run `factory eras` before
removing old images: an image pruned before eras saw it leaves no boundary,
and its runs fold into the era before (v0.14.21, 2026-10-26).

## Releases

What a patch may not carry: a store schema change (`SCHEMA_VERSION` in
`console/store/src/db.rs` moves) or an "Adopter action" an adopter must take
by hand. Either goes to the next minor.

Tag from any checkout: `scripts/tag-release.sh --patch` or `--minor`
(`--dry-run` first). It runs the gate on the remote's head, needs an
"### Adopter action" heading in `CHANGELOG.md`, and may open a polyfill
pull request instead of tagging. Deploy on the host, in order:
`tehas drain --wait 3600`, `tehas update`, `tehas limit clear`,
`~/tehas/current/install.sh --check`. A drain can take hours: a cycle runs
rounds of up to 90 minutes each, and #795 ran 222 minutes in all. Wait in
chunks (`tehas drain --wait 3600`, which exits 1 while one runs), tell a
working cycle from a stuck one by the last write of its newest
`logs/work-<n>-*.jsonl`, and never stop it to save time. Check the time on
the host (`date -u`) before calling a poll late. Before the drain, check that the host's
settings checkout is not behind (`git -C ~/tehas/settings status -sb` after a
fetch): a setting fixed in the settings repository but never pulled still
loads its old value, and a release that refuses it stops every command with
78 (v0.14.2's `TEHAS_IMPROVE_REPO`, 19 commits behind). After tagging what
is on the default branch, `release shipped <tracker> <tag> <next>` moves the
done parts under "Shipped in <tag>" and renames the tracker. A drain that answers drained while a poll is
still starting cycles is #795: until it ships, read `factory decisions` after
the drain for a `start` line before updating.

A retry on a handed-off issue whose pull request is still open starts a
fresh cycle that stops at plan on `existing-pr-detected` (#745, 25 minutes
and 52M tokens for nothing). The pull request needs the refresh or a review
fix, not a retry.
