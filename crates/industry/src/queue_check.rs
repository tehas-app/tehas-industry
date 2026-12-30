//! `industry queue check`: why a factory's queue stands still (#1410). It
//! prints the report that the workshop's last sync left in its container, and
//! asks the factory and the code host nothing.

use industry_loop::Probe;
use queue::Report;
use serde::Serialize;

/// The version of the JSON, `api/queue-check.schema.json`.
pub const API: u32 = 1;

/// The report on `factory`, one of `[workshop]`, at `now`. A container that
/// cannot be asked and a file that is not there are a queue that was not
/// read, as any report is that [`queue::checked`] does not trust.
pub async fn read<P: Probe>(probe: &P, factory: &str, now: i64) -> Report {
    let path = format!("{}/{}", probe.state(), queue::report_file(factory));
    match industry_loop::workshop_file(probe, path).await {
        Ok(text) => queue::checked(factory, Some(&text), now),
        Err(why) => {
            let why = format!(
                "there is no report: no sync has ended yet, or the workshop is an older one, \
                 or it does not run ({why})"
            );
            queue::report(factory, now, &Default::default(), Err(why))
        }
    }
}

/// `report` for a program, one line.
pub fn json(report: &Report) -> Result<String, serde_json::Error> {
    #[derive(Serialize)]
    struct Printed<'a> {
        api: u32,
        #[serde(flatten)]
        report: &'a Report,
    }
    serde_json::to_string(&Printed { api: API, report })
}
