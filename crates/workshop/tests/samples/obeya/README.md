# Obeya's samples

What industry hands tehas-obeya, as the tests make it:

- Each `*.json` named after a route is `{"status", "body"}` of one answer of
  `/annex/obeya/*` on the landing site, from
  `crates/workshop/tests/it/obeya_routes.rs`
  (`the_samples_are_what_the_routes_answer`; the release presses,
  `prepare*.json`, `release*.json` and `releases.prepared.json`, from
  `the_release_samples_are_what_the_routes_answer`; `release.gained.json`
  from `release_is_refused_and_the_bump_closed_when_next_gained_a_ticket`;
  `releases.rolling.json`, a factory with `[release] roll = "prepare"`,
  from `the_rolling_sample_is_what_the_route_answers`; `debug.json`, a
  ticket's flow for its debug output, from
  `a_tickets_debug_output_is_its_flow_in_order`; `report.can.json` (`can`
  true) and `report.json` from
  `a_debug_output_is_filed_in_obeya_as_the_person`; `report.can.false.json`
  (`can` false) and `report.refused.json` from
  `a_person_without_access_cannot_file`; `releases.unplanned.json` and
  `skills.missing.json` from
  `obeya_s_sentences_are_sent_where_it_matches_them`). The answer press
  of 2.0, `act.answer.recorded.json`, `act.answer.words.json` (an answer
  in words), `act.answer.not-allowed.json`,
  `act.answer.nothing-waits.json` and `act.answer.not-yours.json`, and
  `ticket.stopped.json`, a stopped ticket with its stop's answers,
  `ticket.changes-unread.json`, a ticket closed by more open pull requests
  than its view reads (none drawn, `changes_unread` true),
  `ticket.phase.json` and `tickets.phase.json`, a ticket and a row in a
  plugin's phase (kind `phase`, its label's name in `state.phase`), and
  `tickets.left-out.json` and `releases.left-out.json`, two open tickets
  the last sync could not read, listed in `left_out`, and
  `queue.unsure.json`, a queue that shows no next start for a stale
  status and says so in `unsure`, come
  from `the_samples_are_what_the_routes_answer` too, with the factory's
  `tehas answer` and `tehas question` answering as tehas's own samples. Read times, ages,
  the frame session and the person's own chat times are made steady.
- `skills.missing.json` is the one 404 the skills route sends: for a
  factory Obeya is not on for. For a factory it serves, the route answers
  200, or 503 when the factory's skills cannot be read.
- `samples::ALL` names every file here. A sample no test writes any more
  fails `samples::the_directory_holds_every_sample_and_no_other`.
- `events.sse` is the stream of `/annex/obeya/f/<factory>/events`, event by
  event as it was written.
- `events.envelopes.sse` is the same stream with the events industry
  raises: each one `id: <source> <name> <key>`, `event: <name>` and the
  envelope as `data`, from `obeya_routes.rs`
  (`the_stream_relays_the_events_of_its_factory_once`). Public from 2.0.0
  (tehas-obeya#102); `the_stream_s_envelopes_have_the_shape_of_tehas_s_events_spec`
  holds it to tehas's events spec.
- `fragment.json` is a bridge fragment the workshop takes whole
  (`crates/workshop/tests/it/fragment.rs`).
- `config.json` and `install.json` are what `industry annex apply obeya` writes
  and where it puts the secrets, the key and the program
  (`crates/service-containers/tests/it/obeya.rs`). `industry_version` is steadied to
  `0.0.0`, and `industry_apis` is the served table as `api/versions.toml`
  holds it.

A test fails when what it makes differs from the file here. When the change
is meant, write them again and copy them into tehas-obeya, where its tests
parse each one through Obeya's own client:

```
UPDATE_OBEYA_SAMPLES=1 cargo test -p workshop --test it -- obeya_routes::the_samples obeya_routes::the_release_samples obeya_routes::the_rolling_sample obeya_routes::release_is_refused obeya_routes::a_tickets_debug_output obeya_routes::a_debug_output_is_filed obeya_routes::a_person_without_access_cannot_file obeya_routes::obeya_s_sentences obeya_routes::the_stream_relays fragment::the_sample
UPDATE_OBEYA_SAMPLES=1 cargo test -p service-containers --test it -- obeya::the_samples
```

The gateway's answers are kept beside the gateway's tests, in
`crates/gateway/tests/samples/` (its README says which is which).

In tehas-obeya, `crates/obeya/tests/industry-samples/refresh.sh` copies
them and records this repository's commit and each file's SHA-256.
