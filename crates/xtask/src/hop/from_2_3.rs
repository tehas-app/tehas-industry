//! The hop from 2.3: the released 2.3 programs run the made-up host of the hop from
//! 2.2 ([`super::from_2_2`]) as people meet it there, with the workshop's sockets
//! handed over and the release's own Interface program in front, and this tree's
//! programs take their place, go back to them, and take it again.
//!
//! The settings are those of the hop from 2.2, since a host comes to 2.3 with them.
//! Both releases write the same things by the same ways
//! ([`Walk::behind_the_program`]), so each reads what the other wrote: the lines of
//! each factory's chat, the pin, the presses on a ticket, the senders' answers, a
//! message that a kill left without one, and the holds in each factory's memory.
//! The sockets are made once and stay for the whole hop, as an upgrade leaves them on a
//! host: who asks while neither release runs waits there, and is answered by the next.
//!
//! After each part every program that ran in it is the one that has to: [`Host::ran`].
//!
//! Not covered: what the head of the hop from 2.2 names, but for the parting of the
//! memory, which 2.3 has done. Not the sockets' own unit files and what `workshop
//! create` does with them. A sign-in ends with its workshop on both releases, so a
//! person signs in anew at each start, in the browser with the cookies of before.

use std::path::Path;

use super::from_2_2::{FACTORIES, NEW_LINES, On, on_a_host, settings_read};
#[cfg(doc)]
use super::host::Host;
use super::host::{Programs, Said, Tree};

/// The hop, one line for each thing that held; Err names the first that did
/// not, since what comes after stands on it.
pub(super) fn run(
    root: &Path,
    tag: &str,
    tarball: &[u8],
    scratch: &Path,
    tree: &Tree,
    said: &Said,
) -> Result<(), String> {
    let old = Programs::unpacked(tag, tarball, &scratch.join("old"), true)?;
    let new = tree.programs(root)?;
    on_a_host(root, On::V2_3, &old, scratch, said, async |w, memory| {
        let host = w.host;
        new.differ_from(&old)?;
        said.line("     A, on 2.3:");
        settings_read(host, &old, &new, &NEW_LINES[..1])?;
        let looped = host.loop_wrote(&old, FACTORIES[0].name)?;
        w.behind_the_program(&old, On::V2_3, "said on 2.3").await?;
        let none = FACTORIES.map(|_| Vec::new());
        let holds = memory.goes_on(&old, &none, "set on 2.3")?;
        host.ran(&old, &new)?;

        said.line("     B, this tree goes on:");
        host.loop_read(&new, "2.3", &looped)?;
        let looped = host.turn(&new)?;
        w.behind_the_program(&new, On::Tree, "said on this tree")
            .await?;
        let holds = memory.goes_on(&new, &holds, "set on this tree")?;
        host.ran(&new, &old)?;

        said.line("     C, back on 2.3:");
        host.loop_read(&old, "this tree", &looped)?;
        let looped = host.turn(&old)?;
        w.behind_the_program(&old, On::V2_3, "said on the way back")
            .await?;
        let holds = memory.goes_on(&old, &holds, "set on the way back")?;
        host.ran(&old, &new)?;

        said.line("     D, this tree again:");
        host.loop_read(&new, "2.3 on the way back", &looped)?;
        w.behind_the_program(&new, On::Tree, "said forward again")
            .await?;
        memory.goes_on(&new, &holds, "set forward again")?;
        host.ran(&new, &old)
    })
}
