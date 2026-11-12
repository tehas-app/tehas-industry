#!/usr/bin/env bash
# The tehas adapter is industry-millwright's (crates/millwright/src/factory),
# run through scripts/factory, which loads the settings. mw-env.sh looks for
# this file to know the adapter is there.
exec industry-millwright factory "$@"
