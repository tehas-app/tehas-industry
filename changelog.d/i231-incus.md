### Changes

- With Incus 7.8, a command that industry runs in a machine that is stopped or not there is read as Incus's own refusal: industry says that the machine is not running or not found, and does not take Incus's exit 255 for the answer of the command. A command in the machine that ends with 255 itself is still read as its own answer.
