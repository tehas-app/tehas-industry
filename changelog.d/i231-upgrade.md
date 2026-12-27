### Changes

- `sudo industry factory upgrade <project>` asks the code host and the gateway again where a read before its drain fails for a cause that passes, such as a gateway that is busy or a site that cannot be reached: up to three times, after 30, 60 and 90 seconds, each said on a line, as `sudo industry factory create <project>` does. The tag is written and the factory is drained only after that. Where the gateway stays busy, both commands say so.
