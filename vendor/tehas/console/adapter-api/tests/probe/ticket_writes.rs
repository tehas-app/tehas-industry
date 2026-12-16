//! The probe host's `ticket-writes` resource: each method of the world's,
//! asked of the site's tickets write handle.

use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{AccountId, At, Item, Kind, Marker, Revision, TargetId, TicketWrites};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::{arg, got, Ctx, HeldTicketWrites, Host};

type Handles = Box<dyn TicketWrites + Send>;
type H = Resource<HeldTicketWrites>;

fn writes<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    s.data_mut().handle::<Handles>(h.rep())
}

/// Links the `ticket-writes` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "ticket-writes",
        ResourceType::host::<HeldTicketWrites>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]ticket-writes.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened = s.data_mut().open::<HeldTicketWrites, Handles>(
                by,
                caller,
                |site, by, caller| site.ticket_writes(by, caller),
            )?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = writes(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.apply",
        |mut s: Ctx<'_>, (h, key, step): (H, w::TicketKey, w::Step)| {
            let key = arg(from::ticket_key(key))?;
            let step = arg(from::step(step))?;
            let (applied, posted) = writes(&mut s, &h)?.apply(&key, &step);
            Ok(((
                to::applied_step_part(&applied),
                posted.as_ref().map(to::posted_comment_id),
            ),))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.prepare",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let answer = writes(&mut s, &h)?.prepare();
            Ok((answer.map_err(|u| to::unprepared(&u)),))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.prepare-one",
        |mut s: Ctx<'_>, (h, mark): (H, w::Mark)| {
            let mark = arg(from::mark(mark))?;
            let answer = writes(&mut s, &h)?.prepare_one(&mark);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.ensure-mark",
        |mut s: Ctx<'_>, (h, spec): (H, w::MarkSpec)| {
            let spec = arg(from::mark_spec(spec))?;
            let answer = writes(&mut s, &h)?.ensure_mark(&spec);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.mark",
        |mut s: Ctx<'_>, (h, key, mark): (H, w::TicketKey, w::Mark)| {
            let key = arg(from::ticket_key(key))?;
            let mark = arg(from::mark(mark))?;
            let answer = writes(&mut s, &h)?.mark(&key, &mark);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.unmark",
        |mut s: Ctx<'_>, (h, key, mark): (H, w::TicketKey, w::Mark)| {
            let key = arg(from::ticket_key(key))?;
            let mark = arg(from::mark(mark))?;
            let answer = writes(&mut s, &h)?.unmark(&key, &mark);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.close",
        |mut s: Ctx<'_>, (h, key, reason): (H, w::TicketKey, w::CloseReason)| {
            let key = arg(from::ticket_key(key))?;
            let reason = arg(from::close_reason(reason))?;
            let answer = writes(&mut s, &h)?.close(&key, &reason);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.close-at",
        |mut s: Ctx<'_>, (h, key, reason): (H, w::TicketKey, w::CloseReason)| {
            let key = arg(from::ticket_key(key))?;
            let reason = arg(from::close_reason(reason))?;
            let answer = writes(&mut s, &h)?.close_at(&key, &reason);
            Ok(got(answer, |at| at.map(|a| a.secs())))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.note",
        |mut s: Ctx<'_>, (h, key, body, markers): (H, w::TicketKey, String, Vec<w::Marker>)| {
            let key = arg(from::ticket_key(key))?;
            let markers: Vec<Marker> = arg(from::list(markers, from::marker))?;
            let answer = writes(&mut s, &h)?.note(&key, &body, &markers);
            Ok(got(answer, |p| to::posted_comment_id(&p)))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.file",
        |mut s: Ctx<'_>, (h, new): (H, w::NewTicket)| {
            let new = arg(from::new_ticket(new))?;
            let answer = writes(&mut s, &h)?.file(&new);
            Ok(got(answer, |p| to::posted_ticket_key(&p)))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.edit",
        |mut s: Ctx<'_>,
         (h, key, title, text, markers, since): (
            H,
            w::TicketKey,
            Option<String>,
            Option<String>,
            w::MarkerEdit,
            String,
        )| {
            let key = arg(from::ticket_key(key))?;
            let markers = arg(from::marker_edit(markers))?;
            let since = Revision::new(since);
            let answer =
                writes(&mut s, &h)?.edit(&key, title.as_deref(), text.as_deref(), &markers, &since);
            Ok(got(answer, |l| l.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.reopen",
        |mut s: Ctx<'_>, (h, key): (H, w::TicketKey)| {
            let key = arg(from::ticket_key(key))?;
            let answer = writes(&mut s, &h)?.reopen(&key);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.set-kind",
        |mut s: Ctx<'_>, (h, key, kind): (H, w::TicketKey, Option<w::Kind>)| {
            let key = arg(from::ticket_key(key))?;
            let kind: Option<Kind> = arg(kind.map(from::kind).transpose())?;
            let answer = writes(&mut s, &h)?.set_kind(&key, kind.as_ref());
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.set-priority",
        |mut s: Ctx<'_>, (h, key, p): (H, w::TicketKey, w::Priority)| {
            let key = arg(from::ticket_key(key))?;
            let p = arg(from::priority(p))?;
            let answer = writes(&mut s, &h)?.set_priority(&key, p);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.wait-on",
        |mut s: Ctx<'_>, (h, key, on): (H, w::TicketKey, w::Item)| {
            let key = arg(from::ticket_key(key))?;
            let on: Item = arg(from::item(on))?;
            let answer = writes(&mut s, &h)?.wait_on(&key, &on);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.stop-waiting",
        |mut s: Ctx<'_>, (h, key, on): (H, w::TicketKey, w::Item)| {
            let key = arg(from::ticket_key(key))?;
            let on: Item = arg(from::item(on))?;
            let answer = writes(&mut s, &h)?.stop_waiting(&key, &on);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.assign",
        |mut s: Ctx<'_>, (h, key, who): (H, w::TicketKey, String)| {
            let key = arg(from::ticket_key(key))?;
            let answer = writes(&mut s, &h)?.assign(&key, &AccountId::new(who));
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.add-part",
        |mut s: Ctx<'_>, (h, parent, child): (H, w::TicketKey, w::TicketKey)| {
            let parent = arg(from::ticket_key(parent))?;
            let child = arg(from::ticket_key(child))?;
            let answer = writes(&mut s, &h)?.add_part(&parent, &child);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.remove-part",
        |mut s: Ctx<'_>, (h, parent, child): (H, w::TicketKey, w::TicketKey)| {
            let parent = arg(from::ticket_key(parent))?;
            let child = arg(from::ticket_key(child))?;
            let answer = writes(&mut s, &h)?.remove_part(&parent, &child);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.new-target",
        |mut s: Ctx<'_>, (h, title, due): (H, String, Option<i64>)| {
            let due = due.map(At::new);
            let answer = writes(&mut s, &h)?.new_target(&title, due);
            Ok(got(answer, |t| t.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.edit-target",
        |mut s: Ctx<'_>, (h, id, edit): (H, String, w::TargetEdit)| {
            let edit = arg(from::target_edit(edit))?;
            let answer = writes(&mut s, &h)?.edit_target(&TargetId::new(id), &edit);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]ticket-writes.set-target",
        |mut s: Ctx<'_>, (h, key, target): (H, w::TicketKey, Option<String>)| {
            let key = arg(from::ticket_key(key))?;
            let target = target.map(TargetId::new);
            let answer = writes(&mut s, &h)?.set_target(&key, target.as_ref());
            Ok(got(answer, |()| ()))
        },
    )?;
    Ok(())
}
