//! The probe host's `blueprint-writes` resource: each method of the
//! world's, asked of the site's blueprints write handle.

use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{BlueprintWrites, CommentId, Marker, Revision};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::{arg, got, Ctx, HeldBlueprintWrites, Host};

type Handles = Box<dyn BlueprintWrites + Send>;
type H = Resource<HeldBlueprintWrites>;

fn writes<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    s.data_mut().handle::<Handles>(h.rep())
}

/// Links the `blueprint-writes` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "blueprint-writes",
        ResourceType::host::<HeldBlueprintWrites>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]blueprint-writes.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened = s.data_mut().open::<HeldBlueprintWrites, Handles>(
                by,
                caller,
                |site, by, caller| site.blueprint_writes(by, caller),
            )?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = writes(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.open-blueprint",
        |mut s: Ctx<'_>, (h, new): (H, w::NewBlueprint)| {
            let new = arg(from::new_blueprint(new))?;
            let answer = writes(&mut s, &h)?.open(&new);
            Ok(got(answer, |p| to::posted_blueprint_no(&p)))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.edit",
        |mut s: Ctx<'_>,
         (h, no, title, body, markers, since): (
            H,
            String,
            Option<String>,
            Option<String>,
            w::MarkerEdit,
            String,
        )| {
            let no = arg(from::blueprint_no(&no))?;
            let markers = arg(from::marker_edit(markers))?;
            let since = Revision::new(since);
            let answer =
                writes(&mut s, &h)?.edit(no, title.as_deref(), body.as_deref(), &markers, &since);
            Ok(got(answer, |l| l.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.comment",
        |mut s: Ctx<'_>, (h, no, body, markers): (H, String, String, Vec<w::Marker>)| {
            let no = arg(from::blueprint_no(&no))?;
            let markers: Vec<Marker> = arg(from::list(markers, from::marker))?;
            let answer = writes(&mut s, &h)?.comment(no, &body, &markers);
            Ok(got(answer, |p| to::posted_comment_id(&p)))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.edit-comment",
        |mut s: Ctx<'_>,
         (h, id, body, markers, since): (H, String, String, w::MarkerEdit, String)| {
            let markers = arg(from::marker_edit(markers))?;
            let since = Revision::new(since);
            let answer =
                writes(&mut s, &h)?.edit_comment(&CommentId::new(id), &body, &markers, &since);
            Ok(got(answer, |l| l.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]blueprint-writes.close",
        |mut s: Ctx<'_>, (h, no, done): (H, String, bool)| {
            let no = arg(from::blueprint_no(&no))?;
            let answer = writes(&mut s, &h)?.close(no, done);
            Ok(got(answer, |()| ()))
        },
    )?;
    Ok(())
}
