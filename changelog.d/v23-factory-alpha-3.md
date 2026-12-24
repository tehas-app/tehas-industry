### Changes

- Industry carries the kit, the adapter host and the front of tehas v2.3.0-alpha.3 (tehas-app/tehas-industry#3182).
- A field that industry does not know in a factory's plugin row no longer makes the factory's adapter show as unreadable (tehas-app/tehas-industry#3360).

### Known issues

- A factory whose `instance.env` sets `TEHAS_PLUGIN_COMPONENT_MAX` to another number than the default cannot be upgraded by industry past tehas v2.3.0-alpha.3: leave the line out (tehas-app/tehas-industry#3380).
