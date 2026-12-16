//! The probe host's `blueprints` resource: each method of the world's,
//! asked of the site's blueprints handle. `fetch` is a sink: the host's
//! method fetches the attachment from the fake, keeps its bytes against the
//! request it answers, and the probe host's `http` gives them back when
//! the shim sends that request, so the bytes reach the caller only by the
//! request the component answered.

use tehas_adapter_api::bindings::tehas::adapter::http::Outbound;
use tehas_adapter_api::bindings::tehas::adapter::outcome as w;
use tehas_adapter_api::cross::{from, to};
use tehas_ports::{AttachmentId, Blueprints, ChangeToken, CommentId, Cursor, Got, Whole};
use wasmtime::component::{LinkerInstance, Resource, ResourceType};

use super::tickets::{bound, first, whole};
use super::{arg, got, twice_took, twice_whole, Ctx, HeldBlueprints, Host, Lie};

type Handles = Box<dyn Blueprints + Send>;
type H = Resource<HeldBlueprints>;

fn blueprints<'a>(s: &'a mut Ctx<'_>, h: &H) -> wasmtime::Result<&'a mut Handles> {
    s.data_mut().handle::<Handles>(h.rep())
}

/// Each item's edits as the world writes them.
fn edits_each<K>(
    answer: Vec<(K, Got<Whole<tehas_ports::Edit>>)>,
    key: impl Fn(&K) -> String,
) -> Vec<(String, Result<Vec<w::Edit>, w::Outcome>)> {
    answer
        .into_iter()
        .map(|(k, e)| (key(&k), whole(e, to::edit).0))
        .collect()
}

/// The request the probe host answers for an attachment: what the shim
/// must send back, unchanged, to have the bytes.
pub fn request(id: &str, limit: &str) -> Outbound {
    Outbound {
        origin: "files".into(),
        method: "GET".into(),
        path: "/attachments/{attachment}".into(),
        args: vec![("attachment".into(), id.into())],
        query: vec![("limit".into(), limit.into())],
        headers: vec![("accept".into(), "application/octet-stream".into())],
        body: None,
    }
}

/// Links the `blueprints` resource of the world into `i`.
pub fn link(i: &mut LinkerInstance<'_, Host>) -> wasmtime::Result<()> {
    i.resource(
        "blueprints",
        ResourceType::host::<HeldBlueprints>(),
        |mut s: Ctx<'_>, rep| s.data_mut().drop_handle::<Handles>(rep),
    )?;
    i.func_wrap(
        "[static]blueprints.open",
        |mut s: Ctx<'_>, (by, caller): (w::Actor, String)| {
            let opened =
                s.data_mut()
                    .open::<HeldBlueprints, Handles>(by, caller, |site, by, caller| {
                        site.blueprints(by, caller)
                    })?;
            Ok((opened,))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.take-reports",
        |mut s: Ctx<'_>, (h,): (H,)| {
            let reports = blueprints(&mut s, &h)?.take_reports();
            Ok((reports.iter().map(to::report).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.cite",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((text,));
            }
            Ok((blueprints(&mut s, &h)?.cite(&what),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.link",
        |mut s: Ctx<'_>, (h, what): (H, w::Cite)| {
            let lie = s.data().lie().clone();
            let what = arg(from::cite(what))?;
            if let Lie::Cite(text) = lie {
                return Ok((Some(text),));
            }
            let link = blueprints(&mut s, &h)?.link(&what);
            Ok((link.map(|l| l.as_str().to_string()),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.blueprint",
        |mut s: Ctx<'_>, (h, no, depth): (H, String, w::Depth)| {
            let no = arg(from::blueprint_no(&no))?;
            let depth = arg(from::depth(depth))?;
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.blueprint(no, depth);
            let answer = answer.map(|mut b| {
                b.comments = twice_took(&lie, Ok(b.comments)).unwrap_or_default();
                b
            });
            Ok(got(answer, |b| to::blueprint(&b)))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.several",
        |mut s: Ctx<'_>, (h, nos, depth): (H, Vec<String>, w::Depth)| {
            let nos = arg(from::list(nos, |n| from::blueprint_no(&n)))?;
            let depth = arg(from::depth(depth))?;
            let answer = blueprints(&mut s, &h)?.several(&nos, depth);
            let answer: Vec<(String, Result<w::Blueprint, w::Outcome>)> = answer
                .into_iter()
                .map(|(n, b)| (to::blueprint_no(n), got(b, |b| to::blueprint(&b)).0))
                .collect();
            Ok((answer,))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.comments",
        |mut s: Ctx<'_>, (h, no, b): (H, String, u32)| {
            let no = arg(from::blueprint_no(&no))?;
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.comments(no, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::comment))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.comments-by-id",
        |mut s: Ctx<'_>, (h, ids): (H, Vec<String>)| {
            let ids: Vec<CommentId> = ids.into_iter().map(CommentId::new).collect();
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.comments_by_id(&ids);
            let mut answer: Vec<(String, Result<w::Comment, w::Outcome>)> = answer
                .into_iter()
                .map(|(id, c)| (id.as_str().to_string(), got(c, |c| to::comment(&c)).0))
                .collect();
            if let (Lie::Ours, Some((_, Ok(c)))) = (&lie, answer.first_mut()) {
                super::ours(&mut c.author);
            }
            if matches!(lie, Lie::NoAuthor) {
                answer
                    .iter_mut()
                    .flat_map(|(_, c)| c)
                    .for_each(|c| c.author = None);
            }
            Ok((answer,))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.body-edits",
        |mut s: Ctx<'_>, (h, no, b): (H, String, u32)| {
            let no = arg(from::blueprint_no(&no))?;
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.body_edits(no, bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::edit))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.comment-edits",
        |mut s: Ctx<'_>, (h, id, b): (H, String, u32)| {
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.comment_edits(&CommentId::new(id), bound(b)?);
            Ok(whole(twice_whole(&lie, answer), to::edit))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.body-edits-of",
        |mut s: Ctx<'_>, (h, nos, b): (H, Vec<String>, u32)| {
            let nos = arg(from::list(nos, |n| from::blueprint_no(&n)))?;
            let answer = blueprints(&mut s, &h)?.body_edits_of(&nos, bound(b)?);
            Ok((edits_each(answer, |n| to::blueprint_no(*n)),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.body-edits-together",
        |mut s: Ctx<'_>, (h, nos, b): (H, Vec<String>, u32)| {
            let nos = arg(from::list(nos, |n| from::blueprint_no(&n)))?;
            let answer = blueprints(&mut s, &h)?.body_edits_together(&nos, bound(b)?);
            Ok(got(answer, |each| {
                edits_each(each, |n| to::blueprint_no(*n))
            }))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.comment-edits-of",
        |mut s: Ctx<'_>, (h, ids, b): (H, Vec<String>, u32)| {
            let ids: Vec<CommentId> = ids.into_iter().map(CommentId::new).collect();
            let answer = blueprints(&mut s, &h)?.comment_edits_of(&ids, bound(b)?);
            Ok((edits_each(answer, |id| id.as_str().to_string()),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.search",
        |mut s: Ctx<'_>, (h, words, within, open, n): (H, String, w::Within, Option<bool>, u32)| {
            let within = arg(from::within(within))?;
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.search(&words, within, open, first(n)?);
            Ok(got(twice_took(&lie, answer), |t| {
                to::took_blueprint_hit(&t)
            }))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.attachments",
        |mut s: Ctx<'_>, (h, no): (H, String)| {
            let no = arg(from::blueprint_no(&no))?;
            let answer = blueprints(&mut s, &h)?.attachments(no);
            Ok(whole(answer, to::attachment))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.attachments-in",
        |mut s: Ctx<'_>, (h, text): (H, String)| {
            let found = blueprints(&mut s, &h)?.attachments_in(&text);
            Ok((found.iter().map(to::attachment).collect::<Vec<_>>(),))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.fetch",
        |mut s: Ctx<'_>, (h, a, limit): (H, String, String)| {
            let most = arg(from::decimal(&limit))?;
            let mut bytes = Vec::new();
            let answer =
                blueprints(&mut s, &h)?.fetch(&AttachmentId::new(a.clone()), most, &mut bytes);
            let answer = answer.map(|()| {
                let req = request(&a, &limit);
                s.data_mut().sunk.push((req.clone(), bytes));
                req
            });
            Ok(got(answer, |req| req))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.changed",
        |mut s: Ctx<'_>, (h, since): (H, Option<String>)| {
            let since = since.map(ChangeToken::new);
            let answer = blueprints(&mut s, &h)?.changed(since.as_ref());
            Ok(got(answer, |(c, t)| (c, t.as_str().to_string())))
        },
    )?;
    i.func_wrap(
        "[method]blueprints.delta",
        |mut s: Ctx<'_>, (h, cursor, b): (H, Option<String>, u32)| {
            let cursor = cursor.map(Cursor::new);
            let lie = s.data().lie().clone();
            let answer = blueprints(&mut s, &h)?.delta(cursor.as_ref(), bound(b)?);
            let answer = answer.map(|mut d| {
                // Each list the fake gave any of, its first again and
                // again.
                if let Lie::Page([items, comments]) = lie {
                    if let Some(first) = d.blueprints.first().cloned() {
                        d.blueprints = vec![first; items];
                    }
                    if let Some(first) = d.comments.first().cloned() {
                        d.comments = vec![first; comments];
                    }
                }
                d
            });
            Ok(got(answer, |d| to::blueprint_delta(&d)))
        },
    )?;
    Ok(())
}
