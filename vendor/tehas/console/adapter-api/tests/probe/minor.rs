//! The probe host's side of what the world's minor 3.1.0 added: the
//! tickets' `parts-since` and `label-names`, the board's `work-items`, the
//! `untold` of the blueprints and the code host, the code host's `diff` and
//! `merge-ways`, its writes' `set-draft` and `merge-as`, and the `runs`
//! resource. Only the probe of `Kind::Forward` reaches it:
//! its exports forward each call here. The probe of `Kind::Older` imports
//! none of it, as a component built for 3.0.0 does not. The methods of
//! resources 3.0.0 had are asked of the site's handles, as every method of 3.0.0 is. The
//! runs handle is the site's too: the probe host opens it and asks it each
//! method, as it does the handles of 3.0.0.

use tehas_adapter_api::bindings::tehas::adapter::http::Outbound;
use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{
    Blueprints, Board, Branch, ChangeNo, CodeHost, CodeHostWrites, CommitId, Got, Runs, TicketKey,
    Tickets,
};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::tickets::bound;
use super::{
    arg, got, Ctx, HeldBlueprints, HeldBoard, HeldCodeHost, HeldCodeHostWrites, HeldTickets, Host,
    Lie,
};

/// The host's runs handle, as the probe holds it.
pub(crate) struct HeldRuns;

type Handles = Box<dyn Runs + Send>;

/// Links what 3.1.0 added into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    reads(i)?;
    code_host(i)?;
    code_host_writes(i)?;
    runs(i)
}

/// The reads 3.1.0 added to the tickets, the blueprints, the code host and
/// the board, each asked of the site's own handle.
fn reads(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.func_wrap(
        "[method]tickets.parts-since",
        |mut s: Ctx<'_>, (h, keys): (Resource<HeldTickets>, Vec<w::TicketKey>)| {
            let keys = arg(from::list(keys, from::ticket_key))?;
            let host = s.data_mut();
            let answer = host
                .handle::<Box<dyn Tickets + Send>>(h.rep())?
                .parts_since(&keys);
            let mut rows = each(answer, to::part_since);
            twice(host.lie(), &mut rows);
            Ok((rows,))
        },
    )?;
    i.func_wrap(
        "[method]tickets.label-names",
        |mut s: Ctx<'_>, (h, n): (Resource<HeldTickets>, u32)| {
            let host = s.data_mut();
            let answer = host
                .handle::<Box<dyn Tickets + Send>>(h.rep())?
                .label_names(bound(n)?);
            Ok(got(answer, |l| to::label_names(&l)))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.untold",
        |mut s: Ctx<'_>, (h,): (Resource<HeldBlueprints>,)| {
            let host = s.data_mut();
            let said = host.handle::<Box<dyn Blueprints + Send>>(h.rep())?.untold();
            Ok((said.into_iter().map(to::untold).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]code-host.untold",
        |mut s: Ctx<'_>, (h,): (Resource<HeldCodeHost>,)| {
            let host = s.data_mut();
            let said = host.handle::<Box<dyn CodeHost + Send>>(h.rep())?.untold();
            Ok((said.into_iter().map(to::untold).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]board.work-items",
        |mut s: Ctx<'_>, (h, keys, ask): (Resource<HeldBoard>, Vec<w::TicketKey>, w::BoardAsk)| {
            let keys = arg(from::list(keys, from::ticket_key))?;
            let ask = arg(from::board_ask(ask))?;
            let host = s.data_mut();
            let lie = host.lie().clone();
            let answer = host
                .handle::<Box<dyn Board + Send>>(h.rep())?
                .work_items(&keys, &ask);
            let answer = super::board::work_items(&lie, &ask, answer);
            let mut rows = each(answer, to::work_item);
            twice(&lie, &mut rows);
            if matches!(lie, Lie::RowOfAnother) && rows.len() > 1 {
                rows[0].1 = rows[1].1.clone();
            }
            Ok((rows,))
        },
    )
}

/// The rows as `Lie::RowTwice` gives them.
fn twice<W: Clone>(lie: &Lie, rows: &mut [(w::TicketKey, W)]) {
    if matches!(lie, Lie::RowTwice) && rows.len() > 1 {
        rows[1].0 = rows[0].0.clone();
    }
}

/// Each key's answer as the world writes it.
fn each<P, W>(
    answer: Vec<(TicketKey, Got<P>)>,
    to: impl Fn(&P) -> W,
) -> Vec<(w::TicketKey, Result<W, w::Outcome>)> {
    answer
        .into_iter()
        .map(|(k, a)| (to::ticket_key(&k), got(a, |a| to(&a)).0))
        .collect()
}

/// The request the probe host answers for a change's diff: what the shim
/// must send back, unchanged, to have the bytes.
pub fn diff(no: &str, limit: &str) -> Outbound {
    Outbound {
        origin: "api".into(),
        method: "GET".into(),
        path: "/diff/{no}".into(),
        args: vec![("no".into(), no.into())],
        query: vec![("limit".into(), limit.into())],
        headers: vec![("accept".into(), "text/x-diff".into())],
        body: None,
    }
}

fn no(text: &str) -> wasmtime::Result<ChangeNo> {
    arg(from::nonzero(text).map(ChangeNo::from))
}

fn code<'a>(
    s: &'a mut Ctx<'_>,
    h: &Resource<HeldCodeHost>,
) -> wasmtime::Result<&'a mut Box<dyn CodeHost + Send>> {
    super::peek(s.data_mut())?;
    s.data_mut().handle::<Box<dyn CodeHost + Send>>(h.rep())
}

fn writes<'a>(
    s: &'a mut Ctx<'_>,
    h: &Resource<HeldCodeHostWrites>,
) -> wasmtime::Result<&'a mut Box<dyn CodeHostWrites + Send>> {
    super::peek(s.data_mut())?;
    s.data_mut()
        .handle::<Box<dyn CodeHostWrites + Send>>(h.rep())
}

/// The code host's reads 3.1.0 added, asked of the site's code host
/// handle. `diff` is a sink, as `download` is: the host's method reads
/// the diff from the fake, keeps its bytes against the request it
/// answers, and the probe host's `http` gives them back when the shim
/// sends that request.
fn code_host(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.func_wrap(
        "[method]code-host.diff",
        |mut s: Ctx<'_>, (h, change, limit): (Resource<HeldCodeHost>, String, String)| {
            let most = arg(from::decimal(&limit))?;
            let change_no = no(&change)?;
            let mut bytes = Vec::new();
            let answer = code(&mut s, &h)?.diff(change_no, most, &mut bytes);
            let answer = answer.map(|()| {
                let req = diff(&change, &limit);
                s.data_mut().sunk.push((req.clone(), bytes));
                req
            });
            Ok(got(answer, |req| req))
        },
    )?;
    i.func_wrap(
        "[method]code-host.merge-ways",
        |mut s: Ctx<'_>, (h,): (Resource<HeldCodeHost>,)| {
            let answer = code(&mut s, &h)?.merge_ways();
            Ok(got(answer, to::merge_ways))
        },
    )?;
    Ok(())
}

/// The code host's writes 3.1.0 added, asked of the site's code host
/// write handle. Where the host lies with `Lie::Left`, a merge made names
/// that text as its branch.
fn code_host_writes(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.func_wrap(
        "[method]code-host-writes.set-draft",
        |mut s: Ctx<'_>, (h, change, draft): (Resource<HeldCodeHostWrites>, String, bool)| {
            let change_no = no(&change)?;
            let answer = writes(&mut s, &h)?.set_draft(change_no, draft);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.merge-as",
        |mut s: Ctx<'_>,
         (h, change, head, base, how, subject, drop_head): (
            Resource<HeldCodeHostWrites>,
            String,
            String,
            String,
            w::MergeHow,
            Option<String>,
            bool,
        )| {
            let change_no = no(&change)?;
            let head = arg(CommitId::new(head).map_err(|_| from::MALFORMED))?;
            let base = arg(Branch::new(base).map_err(|_| from::MALFORMED))?;
            let answer = writes(&mut s, &h)?.merge_as(
                change_no,
                &head,
                &base,
                from::merge_how(how),
                subject.as_deref(),
                drop_head,
            );
            let lie = match s.data().lie() {
                Lie::Left(named) => Some(named.clone()),
                _ => None,
            };
            Ok(got(answer, |left| {
                lie.or(left.map(|b| b.as_str().to_string()))
            }))
        },
    )?;
    Ok(())
}

/// The runs resource 3.1.0 added, each method asked of the site's runs
/// handle. Where the host lies with `Lie::Runs`, a list answers those
/// runs whatever was asked.
fn runs(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "runs",
        ResourceType::host::<HeldRuns>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]runs.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened =
                s.data_mut()
                    .open::<HeldRuns, Handles>(by, caller, |site, by, caller| {
                        site.runs(by, caller)
                    })?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]runs.take-reports",
        |mut s: Ctx<'_>, (h,): (Resource<HeldRuns>,)| {
            let held = s.data_mut().handle::<Handles>(h.rep())?;
            let reports = held.take_reports().unwrap_or_default();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]runs.recent",
        |mut s: Ctx<'_>, (h, filter, first): (Resource<HeldRuns>, w::RunFilter, u32)| {
            let filter = arg(from::run_filter(filter))?;
            let first = std::num::NonZeroU32::new(first)
                .ok_or_else(|| wasmtime::format_err!("the probe was asked a page of none"))?;
            let host = s.data_mut();
            if let Lie::Runs(lie) = host.lie().clone() {
                return Ok((Ok(w::TookRun {
                    items: lie,
                    more: false,
                }),));
            }
            let answer = host.handle::<Handles>(h.rep())?.recent(&filter, first);
            Ok(got(answer, |t| to::took_run(&t)))
        },
    )?;
    i.func_wrap(
        "[method]runs.run",
        |mut s: Ctx<'_>, (h, id): (Resource<HeldRuns>, String)| {
            let id = arg(from::run_id(&id))?;
            let answer = s.data_mut().handle::<Handles>(h.rep())?.run(id);
            Ok(got(answer, |r| to::run(&r)))
        },
    )?;
    Ok(())
}
