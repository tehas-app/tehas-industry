# The factory's own `bootstrap.sh` as test data

The two files are the factory repository's (tehas-app/tehas-factory)
own `bootstrap.sh`, byte for byte, kept as test data for the law
`off_the_path_the_real_probes_under_real_bash_pick_the_root_step` in
`crates/provision/tests/it/create.rs`: the tree question of the direct
option is asked of these files under real bash there. The law copies
them into its folders; it reads neither the factory clone nor the
network. The same provenance stands in that law's rustdoc.

- `part-e/bootstrap.sh`: factory main after part E landed
  (tehas-app/tehas-factory#4724, "bootstrap renders the adapter host's
  upstream on its unit", 2026-12-11). 89085 bytes; sha256
  2ed03c460be6f303ffd3b398589ee0e67b8e7be67c1d48b8565387edc4e68e3e.
- `pre-part-e/bootstrap.sh`: factory main before part E, at
  "Bootstrap gives the callers of the adapter host its socket
  directory" (tehas-app/tehas-factory#4699, 2026-12-11); the later main
  of that same day, "A release publishes one signed tarball per
  architecture" (tehas-app/tehas-factory#4722), carries the same bytes.
  79967 bytes; sha256
  a60afa9e86ada92577b96a98a6721b130cefd0004c488727c16eba0f1b93c723.

Take the two files again from those commits, never by hand: an edit
here would silently change which tree the create is asked about.

`released-parts.tsv` says what the `bootstrap.sh` of each released tehas
takes, one line a release: its tag, the sha256 of the script as it stands in
the release's signed tarball, the parts its last `case` names, and the
options its `plugins` part reads (`-` where it has none). The fake machine
of `crates/provision/tests/it/lifecycle.rs` refuses with 64 what the release
refuses, and `create.rs` holds its first tags to the table. A release with
no files (v2.1.0-alpha.4) has no line. Add a line from the published
tarball, never from a checkout.
