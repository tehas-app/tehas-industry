### Changes

- Industry carries the kit, the adapter host and the front of tehas v2.3.0-alpha.4 (tehas-app/tehas-industry#3182).
- An update of a factory to tehas v2.3.0-alpha.4 builds its sandbox image again, so it takes longer than one that keeps the image (tehas-app/tehas-industry#3182).
- The App needs read on Actions, Checks and Commit statuses for a factory's calls through the gateway, as before. `industry github check` names each permission that it lacks (tehas-app/tehas-industry#3182).
- A field that industry does not know in a factory's plugin row no longer makes the factory's adapter show as unreadable (tehas-app/tehas-industry#3360).

### Known issues

- A factory whose `instance.env` sets `TEHAS_PLUGIN_COMPONENT_MAX` to another number than 33554432 is refused at a create and an upgrade to tehas v2.3.0-alpha.3 or later, before anything of it is touched. Take the line out. If `bootstrap.sh plugins` was run on the machine with `--component-max`, run it there again first, with `--component-max 33554432` (tehas-app/tehas-industry#3380).
