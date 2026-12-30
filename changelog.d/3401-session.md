### Changes

- Where a factory is read over HTTPS, the sessions of its chat read it that way too, with a key of their own: its status, its runs, its events, its decisions and why a run stopped. A session sees the record and the key of its own factory alone (tehas-app/tehas-industry#3401).
- A sweep that meets a list of runs which is old or has gaps says of a stopped issue that its run was not read. It took an older run for the last one.
