# Architecture review

The questions every pull request is reviewed against, copied from the
standard at the tag it follows, section 5 of
[std5/repository.md](https://github.com/tehas-app/tehas-standard/tree/std5/std5/repository.md).
The same in every repository; this repository's own departures are in
`docs/architecture.md`.

The architecture test (`scripts/architecture.py`, CI job `architecture`)
answers what is mechanical, and its summary on the pull request shows
each count against its limit. Do not check by hand what it already holds.
The questions below are for what it cannot see.

A "yes" to a question is either fixed in the pull request, or answered in
it with a reason. A reason that holds becomes a raised `max` with its
`why` in `.tehas/architecture.toml`, or a line in `docs/architecture.md`.

| Rule | The question |
| --- | --- |
| R1 | Does a piece of knowledge this change touches now live in more than one module? |
| R2 | Does code outside an adapter now name a supplier's path, field, header or command? |
| R3 | Does a decision now read the clock, the network, a file or the environment? |
| R4 | Does untyped data now cross a seam? |
| R5 | Did a module's public surface grow more than what it hides? Is there a new pass-through? |
| R6 | Does a supplier's failure now reach a caller as a raw status? |
| R7 | Does a new test pin a supplier's call shape outside the adapter's own tests? Does a move come with its tests first? |
| R8 | Does the core now depend on the shell or an adapter? |
| R9 | Does a contract term change or go without its parallel step and the release that allows it? |
| R10 | Does the change keep behaviour where it says it does, and is it small enough to review alone? |
| R11 | Does a page or view now draw without the kit, or load a library that is not verified? |
| R12 | Does new code skip the checker, or add an escape hatch? |
| R13 | Does a model or a plugin's core now read the DOM, clock, network or the host API? Does a new or changed model or pure driver module go without its property test? |
| R14 | Does a plugin now make its own copy of a surface the host offers? |
| R15 | Where the repository keeps the oracle: does the interface change here without the prototype and its scenario changing first, or do the prototype and the build disagree at merge? With the oracle `enforced`, a disagreement at merge is a finding; with `disabled`, the oracle's report is in the pull request, its numbers in the description. |
| R16 | Does a page or a view add code the repository or the kit already has, use a script, an older pattern or a library where the browser has a native feature, or change without the Modern Web Guidance 1.x guides for the features it touches being read? |
| §7 proofs | Does the change add or change a decision with weight (a permission, a record's state transition, money-like arithmetic, a limit) in JavaScript or TypeScript, where Rust with proofs, in the serving program or a plugin's WebAssembly module, would hold it? Does it move code into WebAssembly whose boundary costs more than the proof buys? Does Rust that makes such a decision change without its proofs? |
| C1-C9 | Does an external API change without its document, schema, surface line or "Changed in" entry? Does a private one change without its readers' version pins and the manifest's new set? |
| A7 | Does any program other than the Interface's `industry-interface` now serve a new page, or does a part add a feature that only a page reaches? |
| A8 | Does a program now take a command for a second task, copy or vendor another program's code, depend on another repository by path or unpinned reference, or read another program's files? |
| C10 | Does a command now print its help, version, wrong usage, errors, prompts or files other than the common way, or use an exit status outside the table? |
| §2.2, §2.3 | Does a new or changed page under `docs/` lack its `Kind:` line? Does the change rename, move or delete a dated record, or leave a plan's, spec's or decision record's status line saying what is no longer so? |
| C11 | Does a feature now turn on or off other than by its flag in the record, is a flag read outside the shell or tested at more than one place, does a building or experimental feature pass its `retire-by` without a reason, is a feature on by default while it has a flag, or does a shipped feature's branch for "off" stay in the code? |
| §10 | Does the change edit a file a jig writes other than through its spec or the jig? (`check` answers it for generated files and regions; review asks it for a scaffold copied by hand.) |

R15: the pages, their prototype and its oracle are the Interface's
(tehas-app/tehas-interface), whose gate runs the oracle. Ask it of a change
there.

The code style is not reviewed here; it stays as `AGENTS.md` says.
