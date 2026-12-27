### Changes

- `sudo industry factory upgrade <project>` asks the code host and the gateway again where a read before its drain fails for a cause that passes, such as a gateway that is busy or a site that cannot be reached: up to three times, after 30, 60 and 90 seconds, each said on a line, as `sudo industry factory create <project>` does. The tag is written and the factory is drained only after that. Where the gateway stays busy, both commands say so.
- `sudo industry upgrade`, to a newer or an older release, stops before it downloads or changes anything where a timer that it needs, such as `industry-pull.timer`, is enabled and does not run. It names the timer and the command that starts it.
