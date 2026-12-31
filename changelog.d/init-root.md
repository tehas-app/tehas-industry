### Changes

- `sudo industry init` works from any folder. Started in a folder below a private home it ended with 78 and said that the settings repository does not answer and that its URL may be wrong. Industry's own user could not look into that folder. A path to the settings repository that does not begin at the root, such as `./settings`, is refused with its own words now.

### Adopter action

- A script that gives `sudo industry init` a path to the settings repository such as `./settings` gives the whole path now.
