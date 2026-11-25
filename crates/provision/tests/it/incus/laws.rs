//! The port's laws on the Incus adapter, each scene answered by its samples
//! in `tests/samples/incus/laws/`. A line with no sample fails the law.

use provision::{IncusMachines, Replay};

use crate::machine_laws::{Arm, Scene, keeps_the_laws};

impl Arm for IncusMachines<Replay> {
    fn arm(scene: Scene) -> IncusMachines<Replay> {
        let file = match scene {
            Scene::Unknown => "unknown",
            Scene::Running => "running",
            Scene::Stopped => "stopped",
            Scene::NoteWriteTimesOut => "note-write-times-out",
            Scene::Unreachable => "unreachable",
        };
        IncusMachines::new(Replay::new(&super::samples(&format!("laws/{file}.json"))))
    }

    fn untouched(&self) -> bool {
        let asked = self.transport().asked();
        !asked.iter().any(|(argv, _)| argv[1] == "launch")
    }

    fn never_holds(&self, needle: &[u8]) -> bool {
        let needle = String::from_utf8_lossy(needle).into_owned();
        self.transport()
            .asked()
            .iter()
            .all(|(argv, _)| !argv.iter().any(|w| w.contains(&needle)))
    }
}

#[test]
fn the_adapter_keeps_the_laws() {
    keeps_the_laws::<IncusMachines<Replay>>();
}

/// Each law asks only lines its scene has samples for.
#[test]
fn the_laws_ask_no_line_without_a_sample() {
    let m = IncusMachines::<Replay>::arm(Scene::Running);
    let _ =
        provision::Machines::launch(&m, &crate::machine_laws::a(), &crate::machine_laws::spec());
    assert!(
        m.transport().missed().is_empty(),
        "{:?}",
        m.transport().missed()
    );
}
