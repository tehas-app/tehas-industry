### Changes

- `factory park-evidence` and `factory decisions` over SSH end a read of the factory's host that brings no line for 5 minutes; before, they waited without end. The lines that came stay. `park-evidence` says NOT READ TO THE END under the section and exits 2, also when `ssh` does not reach the host; `decisions` says it and exits 1. Control characters in these lines are shown as spaces.
