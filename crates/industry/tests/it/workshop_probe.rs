//! The probe the loop's liveness check and line read are given: the
//! workshop's container on Incus, and the state its workshop keeps there.

use industry::WorkshopProbe;
use industry_loop::liveness::Probe;
use provision::backend::Incus;

#[test]
fn the_probe_runs_in_the_workshop_s_container_and_reads_its_state() {
    let incus = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    assert_eq!(WorkshopProbe(&incus).state(), "/var/lib/industry-workshop");
    assert_eq!(
        Incus::exec_in_args(service_containers::workshop::CONTAINER, &["cat".to_owned()]),
        ["exec", "workshop", "--", "cat"]
    );
}
