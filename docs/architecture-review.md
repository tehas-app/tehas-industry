# Architecture review

The questions every pull request is reviewed against, once the
repository's `.tehas/tehas.toml` says `[standard] version = "v3"`, one per rule
of the architecture method (tehas-docs,
wiki/decisions/architecture-method.md, section 9.1). The same in every
repository; this repository's own departures are in
`docs/architecture.md` once it has one.

The architecture test (`scripts/architecture.py`, CI job `architecture`)
answers what is mechanical, and its summary on the pull request shows
each count against its limit. Do not check by hand what it already holds.
The questions below are for what it cannot see.

A "yes" to a question is either fixed in the pull request, or answered in
it with a reason. A reason that holds becomes a raised `max` with its
`why` in `.tehas/architecture.toml`, or a line in `docs/architecture.md`.

| Rule | The question |
| --- | --- |
| R1 One owner | Does a piece of knowledge this change touches now live in more than one module? |
| R2 Ports in our terms | Does code outside an adapter now name a supplier's path, field, header or command? |
| R3 Pure core | Does a decision now read the clock, the network, a file or the environment? |
| R4 Typed seams | Does untyped data (`Value`, an object of unknown shape, argv) now cross a seam? |
| R5 Deep modules | Did a module's public surface grow more than what it hides? Is there a new pass-through? |
| R6 Failures in the adapter | Does a supplier's failure now reach a caller as a raw status, or an error the caller must interpret? |
| R7 Tests at the interface | Does a new test pin a supplier's call shape outside the adapter's own tests? Does a move come with its tests first? |
| R8 Inward dependencies | Does the core now depend on the shell or an adapter? |
| R9 Expand, then contract | Does a contract term change or go without its parallel step and the release that allows it? |
| R10 Small steps | Does the change keep behaviour where it says it does, and is it small enough to review on its own? |
| R11 The kit | Does a page or view now draw without the kit, or load a library that is not a verified vendor library? |
| R12 Typed sources | Does new code skip the checker, or add an escape hatch? |
| R13 Pure models | Does a model now read the DOM, the clock, the network or storage? |
| R14 Host surfaces | Does a plugin now make its own copy of a surface the host offers? |
| R15 The oracle | Where the repository keeps the oracle: does the interface change here without the prototype and its scenario changing first, or do the prototype and the build disagree at merge? |
| R16 Front ends | Does a page or a view add code the repository or the kit already has, use a script, an older pattern or a library where the browser has a native feature, or change without the Modern Web Guidance 1.x guides for the features it touches being read? |
| A7 Pages | Does a part other than the industry now serve a new page, or add a feature that only a page reaches? |
| A8 One program, one task | Does a program now take a command for a second task, copy or vendor another program's code, depend on another repository by path or unpinned reference, or read another program's files? |
| C10 The command line | Does a command now print its help, version, wrong usage, errors, prompts or files other than the common way, or use an exit status outside the table? |

The code style is not reviewed here; it stays as `AGENTS.md` says.
