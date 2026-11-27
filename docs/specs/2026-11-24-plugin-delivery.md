# How an event reaches a plugin

Status: **specified, not delivered**, 2026-11-24. Step I11 of
`docs/plans/2026-11-21-coding-standard-v2.md`, its last part: "Plugin
events are specified, not delivered." Nothing here is built, and nothing
here is a promise. Plugins stay off in 2.0.0 (tehas's events spec,
Decided 12), and the owner has not promised any plugin surface yet. So
this page names no command, setting, field, schema or grant word that
industry 2.0 holds to. It writes down how delivery works, so that the
release that builds it starts from one design.

It copies tehas's design and adds only industry's part. The sources, on
tehas's `refactor/coding-standard-v2`:

- tehas's events spec, `docs/specs/2026-11-22-events.md`: "Gates",
  "Schemas", "Plugins" and "Versions";
- tehas's contract, `host/docs/contract.md`: the row "Events" of what is
  frozen, "The rules for 2.x", and "plugins" under "Features still being
  built";
- tehas's ports spec, `docs/specs/2026-11-22-ports.md`, Decided 81 and
  123: the events module closes with the plugin tuning, and its gate types
  are `#[non_exhaustive]`;
- the plugin specification v2 draft,
  `docs/specs/2026-11-24-plugins-2.0.0-embedded-runtime.md` (revision 2,
  not validated, not handed over), and the plugins lead's five decisions
  for the 2.0 freeze (2026-11-24), with their "Later answers" to this page
  (`plugins-v2-five-decisions-2026-11-24.md`).

Where these differ, the stricter reading is taken and listed under "Open".
The hook and grant shapes here follow tehas's plugin specification for 2.1
once it exists. The values on this page (an `after` hook's 60 to 600
seconds, a `before` hook's 30 to 300) are 1.x's, as tehas#3166 left them.
Industry's events themselves are in `docs/specs/2026-11-23-industry-events.md`.

## The words

The words of tehas's events spec, as industry's events spec copies them:
event, notify event, gate, payload, envelope, key, witness, listener, stop,
source. Two more:

| Word | Meaning |
| --- | --- |
| grant | What a person gives one plugin, for one commit, on one factory: here a `hook:` word |
| delivery | An event handed to a plugin's run, as the run's input |

## Who delivers

- **The factory delivers its own events to its own plugins.** A plugin
  runs on the factory's host, in the factory's plugin runner (the
  operator, in plugin spec v2), with the factory's grants. The event is
  raised in the factory's process, where the fact is recorded, and handed
  to the plugin there. This is tehas's work, in tehas's 2.1.
- **Industry delivers no event to a plugin.** Industry raises events from
  its polls (`docs/specs/2026-11-23-industry-events.md`) for its own
  listeners: the log, the status view and the `/obeya` stream. None of them
  runs plugin code, and industry runs no plugin.
- **Industry's own events reach no plugin.** An envelope industry raises,
  with its `source`, is a copy of a fact the factory delivers itself. Giving
  a plugin industry's copy, or the events of other factories, would be a new
  plugin surface. It is asked of the plugins lead as a surface request
  (plugin spec v2, part 1.1) before anything is built, and it then follows
  this page.
- **Industry's pages send no event to a plugin's frame.** tehas 2.1 sends
  `{"type": "tehas:event", "event": <envelope>}` to the frame of a plugin
  granted `hook:after:<event>`, on the factory's own dashboard. Industry's
  pages raise `tehas:<event>` for their own scripts only (the kit's rule),
  and frame no plugin view.

## The JSON

- **The envelope.** A plugin gets the event as tehas's envelope: `api`,
  `event`, `when`, `key`, `at` and the payload as `data`, with no `source`
  (the plugin runs on one factory). It is held to tehas's
  `api/event.schema.json`, and its `data` to the name's
  `api/event-<name>.schema.json`. A gate's payload has its own schema,
  `api/event-<name>-before.schema.json`, such as
  `event-cycle-started-before.schema.json` (`StartAsk`).
- **Where.** In the run's context, as `event`: `/run/context.json` of
  kind `hook` in 1.x (`api/plugin-context.schema.json`), `ctx.event` in
  plugin spec v2's `run(ctx)`. A person's run of a hook by hand is not an
  event and has no `event`.
- **One owner.** The schemas are tehas's, in tehas's `api/`. Industry has
  them only as vendored files (`vendor/tehas/api/event*.schema.json`,
  `gate-answer.schema.json`) and writes no schema of its own for them. Its
  own `api/` holds no plugin schema.
- **Names** are only those in tehas's `api/events.txt`. A plugin is never
  granted a name tehas does not list, and a consumer's own events (with a
  subject of its own) are not delivered.
- **Versions** follow tehas's: a new name, a new gate or a new optional
  field is an addition; a plugin ignores a field it does not know.

## Notify: after the fact

- **The grant** is `hook:after:<event>`, and the manifest's hook says
  `"at": "after:<event>"`.
- **When.** After the fact is recorded, the factory's listener for plugins
  (in tehas's spec, `plugin-hooks`, an `on_any` listener at priority 0)
  keeps the events a plugin is granted and starts its run. It does not
  wait for the run: the raise returns, as for every notify listener.
- **The time limit** is the manifest's, held by the runner, never by the
  dispatcher. The run past it is ended and recorded with its reason. A
  hook's run is an operator run, so it is capped as every run is (plugin
  spec v2, part 1.4): 600 seconds at most. tehas's events spec's 60 to
  1,800 seconds is the outer range for any listener; a plugin's is the
  narrower 60 to 600 seconds (see "Decided").
- **What it cannot do.** A notify run never undoes the fact and never
  fails the act. Its failure is the run's (plugin spec v2, part 1.2).
- **In 2.0** tehas takes one notify grant, `hook:after:change.offered`
  (1.x's `hook:after:work` is refused with no alias), and the plugins
  feature is off, so no plugin is run.

## Gate: before the act, may stop the step

- **The grant** is `hook:before:<event>=<policy>`, and the manifest's hook
  says `"at": "before:<event>"`. The first gate is
  `hook:before:cycle.started`, in tehas 2.1: asked after a start is
  decided and before the cycle's container starts. Every other point is a
  notify point until tehas's spec names its gate.
- **The ask.** The plugin gets the gate's envelope, `when` `before`, and
  answers `{"api": 1, "answer": "allow" | "refuse", "why": "..."}`
  (tehas's `api/gate-answer.schema.json`). A refusal needs a `why`, 1 to
  140 characters with no control character. The first refusal ends the
  round: the step does not happen, and the refusal is a hold, in `held` of
  `tehas status --json` with why `gate` and the plugin's reason.
- **The answer's values are only added to** (V21): a later tehas may give
  `answer` a value it has not now, and tehas holds the act on a value it
  does not know, as on a refusal. Industry reads no gate answer's values
  as a closed list.
- **The time limit** is the manifest's, 30 to 300 seconds for a `before`
  hook. Each gate listener has its own and they run one after another, so a
  gate waits at most their sum. `tehas plugin review` shows each and the
  sum.
- **No answer is never `allow`.** A time out, a failed run, an answer that
  does not read, or a runner that is down is no answer. The grant's policy
  then decides at once: `hold` holds the step ("no answer in N seconds",
  or "plugin <name> unavailable"), `pass` lets it go and logs it once. A
  `before` grant with no policy is refused with 78: there is no default
  (the five decisions, 1).
- **An answer word the factory does not know holds.** `Verdict` is
  `#[non_exhaustive]` with no unknown variant (ports Decided 123), so a
  word a later release adds does not read in an older one, and the step
  holds.
- **What no gate removes.** A person's approval and the merge stay a
  person's (tehas's hard rule 5). A gate may hold a step, never approve
  one.
- **Gates never reach a page**, and industry raises no gate of its own.

## The grant a person reviews

Each event a plugin hears is a grant of its own: one `hook:` word per
event and side. A plugin hears nothing it was not granted.

- **Asked, then given.** The manifest asks for the hook. A person gives
  the grant, for the plugin's commit, on that factory. A grant written for
  another commit grants nothing.
- **Reviewed.** `tehas plugin review <name> --json` lists each hook grant
  the commit asks, with its time limit, and for a gate its policy and the
  sum of the gate's limits. That is what the person reads before giving it.
- **Checked again** on every install, every enable and every move of the
  pin, as every grant is. A commit that asks a hook the factory has not
  granted does not run with it: the factory keeps the last commit that
  fits and asks the admin (plugin spec v2, part 4, "Growth waits for the
  admin"). A commit that asks fewer runs at once.
- **Our own plugins.** In plugin spec v2, turning one of our vetted plugins
  on gives it its vetted grants in the same click (decision 28): that click
  is the person's review. It never gives a grant that holds or acts on a
  person's path: `hook:before:<event>=<policy>` (the policy is the admin's
  choice), `phase:<id>` and `answer:<kind>`. Each of these needs the admin's
  own grant, and `tehas plugin review` and industry's plugin page list them
  apart, as "needs your grant" (see "Decided").
- **Through industry.** Industry writes a factory's plugin settings only as
  the settings repository says (`docs/specs/2026-11-21-tehas-plugins-v1.md`).
  The settings pull request that adds a `hook:` word, or moves a pin and
  writes the grants for the new commit, is the person's review on
  industry's side. Industry never writes a grant on its own, never widens
  one when it moves a pin, and keeps no copy of the factory's rules: the
  factory checks the grant at load and at each of the three moments above.

## What industry 2.0 promises

Nothing of this. It is listed in `docs/contract.md`, "What is building",
as specified, not delivered:

- no command, flag, setting, route, field, label or schema of industry
  names a plugin's event or grant, and `api/surface-2.0.txt` holds none;
- the `hook:` words, the context's `event`, the gate's answer and the time
  limits are tehas's, outside tehas's frozen surface while its plugins
  feature is building;
- what this page writes may change with plugin spec v2 and the plugins
  lead's decisions, without a major version of industry.

What industry 2.0 does promise about events is in its contract's "Industry
raises events from its polls": the envelopes on the `/obeya` stream and in
`industry status --json`. Those are not plugin deliveries.

## Decided

By the plugins lead, 2026-11-24 (the five decisions, "Later answers").
Neither is a 2.0 change.

- **An `after` hook's time limit is 600 seconds at most.** A hook's run is
  an operator run, capped by plugin spec v2's part 1.4: the manifest's
  `timeout`, at most 600 seconds. tehas's events spec's 60 to 1,800 seconds
  is the outer range for any listener; a plugin's is narrower.
- **Turning a plugin on never gives a gate grant.** Decision 28's click
  gives the vetted grants except `hook:before:<event>=<policy>`,
  `phase:<id>` and `answer:<kind>`, which each need the admin's own grant
  and are listed apart as "needs your grant". This narrows decision 28 and
  widens nothing.

## Open

- **The gate's answer under the operator.** tehas's events spec no longer
  names a place for the answer: tehas#3166 dropped
  `/out/_tehas/answer.json`, and 2.1's plugin specification will say where
  a listener writes it. The shape (`gate-answer.schema.json`) holds either
  way; where the runner reads it is tehas's.
- **Industry's events to plugins.** Not specified. A surface request first.
