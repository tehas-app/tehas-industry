# Obeya's samples

What industry hands tehas-obeya, as the tests make it:

- Each `*.json` named after a route is `{"status", "body"}` of one answer of
  `/obeya/*` on the landing site, from
  `crates/workshop/tests/it/obeya_routes.rs`
  (`the_samples_are_what_the_routes_answer`; the release presses,
  `prepare*.json`, `release*.json` and `releases.prepared.json`, from
  `the_release_samples_are_what_the_routes_answer`). Read times, ages, the frame
  session and the person's own chat times are made steady.
- `events.sse` is the stream of `/obeya/f/<factory>/events`, event by
  event as it was written.
- `fragment.json` is a bridge fragment the workshop takes whole
  (`crates/workshop/tests/it/fragment.rs`).
- `config.json` and `install.json` are what `industry obeya create` writes
  and where it puts the secrets, the key and the program
  (`crates/industry/tests/it/obeya.rs`). `industry_version` is steadied to
  `0.0.0`.

A test fails when what it makes differs from the file here. When the change
is meant, write them again and copy them into tehas-obeya, where its tests
parse each one through Obeya's own client:

```
UPDATE_OBEYA_SAMPLES=1 cargo test -p workshop --test it -- obeya_routes::the_samples obeya_routes::the_release_samples fragment::the_sample
UPDATE_OBEYA_SAMPLES=1 cargo test -p industry --test it -- obeya::the_samples
```

In tehas-obeya, `crates/obeya/tests/industry-samples/refresh.sh` copies
them and records this repository's commit and each file's SHA-256.
