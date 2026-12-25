### Changes

- The commands that change the settings (`industry factory add` and `set`, `pool set`, `plugin enable`, `update` and `disable`), `industry settings check` run as another user than root, and `industry bootstrap` remove the temporary folders that an earlier run left, and name them in a line. `industry factory upgrade --tag` does so for the copy of the settings it makes when it writes the tag. The folder of a run that still goes on stays, and one that cannot be removed is named and stops nothing.
