//! The probe host's `code-host-writes` resource: each method of the
//! world's, asked of the site's code host write handle. `propose` and
//! `upload` take no files: the host's method reads them as an adapter
//! does, through the store's `blobs` by the sums the call names, a piece
//! at a time (`super::given`), and gives the fake only what it read there.
//! Where the host lies so, each first counts the request an eager adapter
//! would send (`super::eager`).

use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{ChangeNo, CodeHostWrites, CommitId, FileName, Marker, ReleaseId};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::{arg, got, Ctx, HeldCodeHostWrites, Host};

type Handles = Box<dyn CodeHostWrites + Send>;
type H = Resource<HeldCodeHostWrites>;

/// The write handle of a call given no files: where the host lies so, it
/// first tries a file it was never given (`super::peek`).
fn writes<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    super::peek(s.data_mut())?;
    s.data_mut().handle::<Handles>(h.rep())
}

fn no(text: &str) -> wasmtime::Result<ChangeNo> {
    arg(from::nonzero(text).map(ChangeNo::from))
}

fn commit(text: String) -> wasmtime::Result<CommitId> {
    arg(CommitId::new(text).map_err(|_| from::MALFORMED))
}

/// Links the `code-host-writes` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "code-host-writes",
        ResourceType::host::<HeldCodeHostWrites>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]code-host-writes.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened = s.data_mut().open::<HeldCodeHostWrites, Handles>(
                by,
                caller,
                |site, by, caller| site.code_host_writes(by, caller),
            )?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = writes(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.open-change",
        |mut s: Ctx<'_>, (h, new): (H, w::NewChange)| {
            let new = arg(from::new_change(new))?;
            let answer = writes(&mut s, &h)?.open_change(&new);
            Ok(got(answer, |p| to::posted_change_no(&p)))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.edit-change",
        |mut s: Ctx<'_>,
         (h, n, title, body, markers): (
            H,
            String,
            Option<String>,
            Option<String>,
            w::MarkerEdit,
        )| {
            let n = no(&n)?;
            let markers = arg(from::marker_edit(markers))?;
            let answer =
                writes(&mut s, &h)?.edit_change(n, title.as_deref(), body.as_deref(), &markers);
            Ok(got(answer, |l| l.as_str().to_string()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.mark-change",
        |mut s: Ctx<'_>, (h, n, mark): (H, String, w::Mark)| {
            let n = no(&n)?;
            let mark = arg(from::mark(mark))?;
            let answer = writes(&mut s, &h)?.mark_change(n, &mark);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.unmark-change",
        |mut s: Ctx<'_>, (h, n, mark): (H, String, w::Mark)| {
            let n = no(&n)?;
            let mark = arg(from::mark(mark))?;
            let answer = writes(&mut s, &h)?.unmark_change(n, &mark);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.comment-change",
        |mut s: Ctx<'_>, (h, n, body, markers): (H, String, String, Vec<w::Marker>)| {
            let n = no(&n)?;
            let markers: Vec<Marker> = arg(from::list(markers, from::marker))?;
            let answer = writes(&mut s, &h)?.comment_change(n, &body, &markers);
            Ok(got(answer, |p| to::posted_comment_id(&p)))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.close-change",
        |mut s: Ctx<'_>, (h, n): (H, String)| {
            let n = no(&n)?;
            let answer = writes(&mut s, &h)?.close_change(n);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.merge",
        |mut s: Ctx<'_>, (h, n, head, how): (H, String, String, w::MergeHow)| {
            let n = no(&n)?;
            let head = commit(head)?;
            let answer = writes(&mut s, &h)?.merge(n, &head, from::merge_how(how));
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.propose",
        |mut s: Ctx<'_>, (h, p): (H, w::Proposal)| {
            let p = arg(from::proposal(p))?;
            let sums: Vec<_> = p.files.iter().map(|(_, sum)| sum.clone()).collect();
            super::eager(s.data());
            let files = super::given(s.data_mut(), &sums)?;
            let answer = s.data_mut().handle::<Handles>(h.rep())?.propose(&p, &files);
            Ok((answer
                .map(|p| to::proposed(&p))
                .map_err(|a| to::applied_proposal_part(&a)),))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.tag",
        |mut s: Ctx<'_>, (h, name, at): (H, String, String)| {
            let name = arg(tehas_ports::TagName::new(name).map_err(|_| from::MALFORMED))?;
            let at = commit(at)?;
            let answer = writes(&mut s, &h)?.tag(&name, &at);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.set-status",
        |mut s: Ctx<'_>, (h, at, status): (H, String, w::Status)| {
            let at = commit(at)?;
            let status = arg(from::status(status))?;
            let answer = writes(&mut s, &h)?.set_status(&at, &status);
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.new-release",
        |mut s: Ctx<'_>, (h, new): (H, w::NewRelease)| {
            let new = arg(from::new_release(new))?;
            let answer = writes(&mut s, &h)?.new_release(&new);
            Ok(got(answer, |p| to::posted_release_id(&p)))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.upload",
        |mut s: Ctx<'_>, (h, release, name, file): (H, String, String, w::Sum)| {
            let name = arg(FileName::new(name).map_err(|_| from::MALFORMED))?;
            let file = arg(from::sum(file))?;
            super::eager(s.data());
            let files = super::given(s.data_mut(), std::slice::from_ref(&file))?;
            let answer = s.data_mut().handle::<Handles>(h.rep())?.upload(
                &ReleaseId::new(release),
                &name,
                &file,
                &files,
            );
            Ok(got(answer, |()| ()))
        },
    )?;
    i.func_wrap(
        "[method]code-host-writes.publish-release",
        |mut s: Ctx<'_>, (h, release): (H, String)| {
            let answer = writes(&mut s, &h)?.publish_release(&ReleaseId::new(release));
            Ok(got(answer, |()| ()))
        },
    )?;
    Ok(())
}
